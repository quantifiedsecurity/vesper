//! Locked secret pages: page-aligned memory that is `mlock`ed, kept out of
//! core dumps and wiped with volatile writes before it is unlocked and
//! freed.
//!
//! This is the one place the repository maps secret memory. Vault's
//! `SecretSlot` (`crates/vesper-vault`) holds a [`Pages`] and Vesper code
//! reaches the same mapping through the `vcr_pages_*` calls, so a secret
//! never needs a Rust owner to cross into Vesper source.
//!
//! Page allocation and `mlock`/`VirtualLock` come from the `region` crate;
//! `madvise(MADV_DONTDUMP)` comes from `libc` on Linux and Android. Every
//! `unsafe` block below states the invariant it relies on.
//!
//! C ABI (declared in `packages/vesper-crypto/sys/crypto.vsys`):
//! - [`vcr_pages_new`] maps `len` bytes. On failure it returns null and
//!   writes a [`PAGES_FAIL_LEN`]-byte record into `fail`: a little-endian
//!   `u32` [`FAIL_KIND_MAP`], [`FAIL_KIND_MLOCK`] or [`FAIL_KIND_ZERO_SIZE`]
//!   followed by a little-endian `i32` OS error ([`NO_OS_ERROR_WORD`] when
//!   the OS gave none).
//! - [`vcr_pages_info`] reads one [`INFO_MLOCK`]..[`INFO_LEN`] field.
//! - [`vcr_pages_read`] and [`vcr_pages_write`] copy between the pages and a
//!   caller buffer, bounds-checked against the requested length.
//! - [`vcr_pages_wipe`], [`vcr_pages_all_zero`] and [`vcr_pages_free`]
//!   zero-fill, read back and release the mapping.

use std::sync::atomic::{Ordering, fence};

use zeroize::Zeroize;

use crate::{LENGTH, OK, guard, slice, slice_mut};

/// Whether a platform protection was applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Protection {
    /// The protection is in force for this allocation.
    Applied,
    /// The platform call was made and failed (for example `RLIMIT_MEMLOCK`).
    Failed {
        /// OS error code, when the OS reported one.
        os_error: Option<i32>,
    },
    /// This platform has no such protection, so none was attempted.
    Unavailable,
}

impl Protection {
    /// Is the protection in force?
    pub fn is_applied(self) -> bool {
        matches!(self, Protection::Applied)
    }

    /// The `INFO_*` word for this protection.
    fn code(self) -> u64 {
        match self {
            Protection::Applied => PROTECTION_APPLIED,
            Protection::Failed { .. } => PROTECTION_FAILED,
            Protection::Unavailable => PROTECTION_UNAVAILABLE,
        }
    }

    /// The OS error behind a failure, as an `INFO_*` word.
    fn os_error_word(self) -> u64 {
        match self {
            Protection::Failed {
                os_error: Some(code),
            } => u64::from(code as u32),
            _ => NO_OS_ERROR_WORD,
        }
    }
}

/// `vcr_pages_info` answers for a protection: in force.
pub const PROTECTION_APPLIED: u64 = 0;
/// The platform call was made and failed.
pub const PROTECTION_FAILED: u64 = 1;
/// The platform has no such protection.
pub const PROTECTION_UNAVAILABLE: u64 = 2;
/// The OS error word when the OS gave none.
pub const NO_OS_ERROR_WORD: u64 = u64::MAX;

/// `vcr_pages_info` field: the `mlock` protection (`PROTECTION_*`).
pub const INFO_MLOCK: u32 = 0;
/// `vcr_pages_info` field: the `mlock` OS error word.
pub const INFO_MLOCK_OS_ERROR: u32 = 1;
/// `vcr_pages_info` field: the `MADV_DONTDUMP` protection (`PROTECTION_*`).
pub const INFO_DONTDUMP: u32 = 2;
/// `vcr_pages_info` field: the `MADV_DONTDUMP` OS error word.
pub const INFO_DONTDUMP_OS_ERROR: u32 = 3;
/// `vcr_pages_info` field: bytes mapped (a whole number of pages).
pub const INFO_MAPPED_LEN: u32 = 4;
/// `vcr_pages_info` field: 1 when the mapping starts on a page boundary.
pub const INFO_PAGE_ALIGNED: u32 = 5;
/// `vcr_pages_info` field: the requested length.
pub const INFO_LEN: u32 = 6;

/// `vcr_pages_new` failure kinds.
pub const FAIL_KIND_MAP: u32 = 1;
/// `mlock` failed and the caller required it.
pub const FAIL_KIND_MLOCK: u32 = 2;
/// A zero-length request.
pub const FAIL_KIND_ZERO_SIZE: u32 = 3;
/// Bytes of the `vcr_pages_new` failure record: a `u32` kind and an `i32`
/// OS error.
pub const PAGES_FAIL_LEN: usize = 8;
/// Bytes of the kind word in the failure record (the OS error follows it).
pub const FAIL_KIND_BYTES: usize = 4;
/// The OS error word of a failure that has none, as the record's `i32`.
const NO_OS_ERROR_RECORD: i32 = -1;

/// Why [`Pages::new`] failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PagesError {
    /// A zero-length request.
    ZeroSize,
    /// The OS refused the mapping.
    MapFailed {
        /// OS error code, when the OS reported one.
        os_error: Option<i32>,
    },
}

fn os_error(e: &region::Error) -> Option<i32> {
    match e {
        region::Error::SystemCall(io) => io.raw_os_error(),
        _ => None,
    }
}

/// Page-aligned read-write memory, optionally locked and excluded from core
/// dumps, wiped with volatile writes before it is unlocked and freed.
pub struct Pages {
    // Field order matters for the implicit drops after `Drop::drop` runs:
    // unlock (guard) before free (alloc).
    guard: Option<region::LockGuard>,
    alloc: region::Allocation,
    len: usize,
    mlock: Protection,
    dontdump: Protection,
}

// SAFETY: `region::Allocation` is `!Send`/`!Sync` only because it holds a raw
// pointer. `Pages` uniquely owns its mapping, hands out references only
// through `&self`/`&mut self` borrows, and the OS calls it makes (munlock,
// munmap / VirtualUnlock, VirtualFree) are valid from any thread.
unsafe impl Send for Pages {}
// SAFETY: shared access only yields `&[u8]`, which is `Sync`.
unsafe impl Sync for Pages {}

impl Pages {
    /// Map at least `len` bytes (rounded up to whole pages), zero-filled by
    /// the OS, and try to lock them. `len` must be non-zero.
    pub fn new(len: usize) -> Result<Self, PagesError> {
        if len == 0 {
            return Err(PagesError::ZeroSize);
        }
        let alloc = region::alloc(len, region::Protection::READ_WRITE).map_err(|e| {
            PagesError::MapFailed {
                os_error: os_error(&e),
            }
        })?;
        let (guard, mlock) = match region::lock(alloc.as_ptr::<u8>(), alloc.len()) {
            Ok(g) => (Some(g), Protection::Applied),
            Err(e) => (
                None,
                Protection::Failed {
                    os_error: os_error(&e),
                },
            ),
        };
        let dontdump = dontdump(&alloc);
        Ok(Self {
            guard,
            alloc,
            len,
            mlock,
            dontdump,
        })
    }

    /// The requested length (not the page-rounded mapping).
    pub fn len(&self) -> usize {
        self.len
    }

    /// Is the requested length zero? Never: [`Pages::new`] refuses it.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The first `len` bytes.
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: `alloc` is a live READ_WRITE mapping of `alloc.len() >= len`
        // bytes owned by `self`; the returned borrow is tied to `&self`, so no
        // `&mut` alias can exist at the same time.
        unsafe { std::slice::from_raw_parts(self.alloc.as_ptr::<u8>(), self.len) }
    }

    /// The first `len` bytes, mutably.
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as in `bytes`, and `&mut self` guarantees exclusivity.
        unsafe { std::slice::from_raw_parts_mut(self.alloc.as_mut_ptr::<u8>(), self.len) }
    }

    /// Volatile zero-fill of the whole mapping (not only `len`), followed by
    /// a compiler fence (inside `zeroize`) and a hardware fence.
    pub fn wipe(&mut self) {
        let whole = self.alloc.len();
        // SAFETY: the whole mapping is READ_WRITE and exclusively borrowed.
        let all = unsafe { std::slice::from_raw_parts_mut(self.alloc.as_mut_ptr::<u8>(), whole) };
        all.zeroize();
        fence(Ordering::SeqCst);
    }

    /// Volatile read-back used to confirm a wipe.
    pub fn all_zero(&self) -> bool {
        let base = self.alloc.as_ptr::<u8>();
        let mut acc = 0u8;
        for i in 0..self.alloc.len() {
            // SAFETY: `i < alloc.len()`, inside the live mapping; volatile so
            // the read-back is not elided after the volatile wipe.
            acc |= unsafe { std::ptr::read_volatile(base.add(i)) };
        }
        acc == 0
    }

    /// Bytes mapped (a whole number of pages).
    pub fn mapped_len(&self) -> usize {
        self.alloc.len()
    }

    /// Does the mapping start on a page boundary?
    pub fn is_page_aligned(&self) -> bool {
        (self.alloc.as_ptr::<u8>() as usize).is_multiple_of(region::page::size())
    }

    /// The `mlock`/`VirtualLock` protection.
    pub fn mlock(&self) -> Protection {
        self.mlock
    }

    /// The `MADV_DONTDUMP` protection.
    pub fn dontdump(&self) -> Protection {
        self.dontdump
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // Always wipe before unlocking and unmapping, whatever path led here.
        self.wipe();
        drop(self.guard.take());
    }
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn dontdump(alloc: &region::Allocation) -> Protection {
    // SAFETY: the range is exactly a live, page-aligned mapping we own;
    // MADV_DONTDUMP changes only core-dump inclusion, not its contents.
    let rc = unsafe {
        libc::madvise(
            alloc.as_ptr::<u8>() as *mut libc::c_void,
            alloc.len(),
            libc::MADV_DONTDUMP,
        )
    };
    if rc == 0 {
        Protection::Applied
    } else {
        Protection::Failed {
            os_error: std::io::Error::last_os_error().raw_os_error(),
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
fn dontdump(_alloc: &region::Allocation) -> Protection {
    Protection::Unavailable
}

// ---------------------------------------------------------------------------
// C ABI.

/// Writes the failure record of `kind` and `os_error` into `fail`, when it
/// has room for one.
fn write_failure(fail: &mut [u8], kind: u32, os_error: Option<i32>) {
    if fail.len() >= PAGES_FAIL_LEN {
        fail[..FAIL_KIND_BYTES].copy_from_slice(&kind.to_le_bytes());
        fail[FAIL_KIND_BYTES..PAGES_FAIL_LEN]
            .copy_from_slice(&os_error.unwrap_or(NO_OS_ERROR_RECORD).to_le_bytes());
    }
}

/// Maps `len` bytes of locked secret pages. Returns null on failure and
/// writes the failure record into `fail` (see the module docs). When
/// `require_lock` is non-zero, a failed `mlock` is a failure
/// ([`FAIL_KIND_MLOCK`]); the pages are wiped and freed before the call
/// returns.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_new(
    len: u64,
    require_lock: u32,
    fail: *mut u8,
    fail_len: usize,
) -> *mut Pages {
    // SAFETY: the `.vsys` contract.
    let fail = unsafe { slice_mut(fail, fail_len) };
    let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let len = usize::try_from(len).map_err(|_| PagesError::MapFailed { os_error: None })?;
        Pages::new(len)
    }));
    match made {
        Ok(Ok(pages)) => {
            if require_lock != 0
                && let Protection::Failed { os_error } = pages.mlock
            {
                // `pages` is wiped and freed here; it never held a secret.
                write_failure(fail, FAIL_KIND_MLOCK, os_error);
                return std::ptr::null_mut();
            }
            crate::born(crate::HandleKind::Pages, pages)
        }
        Ok(Err(PagesError::ZeroSize)) => {
            write_failure(fail, FAIL_KIND_ZERO_SIZE, None);
            std::ptr::null_mut()
        }
        Ok(Err(PagesError::MapFailed { os_error })) => {
            write_failure(fail, FAIL_KIND_MAP, os_error);
            std::ptr::null_mut()
        }
        Err(_) => {
            write_failure(fail, FAIL_KIND_MAP, None);
            std::ptr::null_mut()
        }
    }
}

/// One `INFO_*` field of `p`; 0 for an unknown field.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_info(p: *const Pages, field: u32) -> u64 {
    // SAFETY: the `.vsys` contract: `p` is live.
    let p = unsafe { &*p };
    match field {
        INFO_MLOCK => p.mlock.code(),
        INFO_MLOCK_OS_ERROR => p.mlock.os_error_word(),
        INFO_DONTDUMP => p.dontdump.code(),
        INFO_DONTDUMP_OS_ERROR => p.dontdump.os_error_word(),
        INFO_MAPPED_LEN => p.mapped_len() as u64,
        INFO_PAGE_ALIGNED => u64::from(p.is_page_aligned()),
        INFO_LEN => p.len as u64,
        _ => 0,
    }
}

/// Copies `out_len` bytes starting at `off` out of the pages. [`LENGTH`]
/// (nothing written) when the range is not inside the requested length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_read(
    p: *const Pages,
    off: u64,
    out: *mut u8,
    out_len: usize,
) -> u32 {
    // SAFETY: the `.vsys` contract: `p` is live, `(out, out_len)` writable.
    let (p, out) = unsafe { (&*p, slice_mut(out, out_len)) };
    guard(|| match range(p.len, off, out.len()) {
        Some(at) => {
            out.copy_from_slice(&p.bytes()[at..at + out.len()]);
            OK
        }
        None => LENGTH,
    })
}

/// Copies `src_len` bytes into the pages at `off`. [`LENGTH`] (nothing
/// written) when the range is not inside the requested length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_write(
    p: *mut Pages,
    off: u64,
    src: *const u8,
    src_len: usize,
) -> u32 {
    // SAFETY: the `.vsys` contract: `p` is live and exclusive, `(src,
    // src_len)` readable.
    let (p, src) = unsafe { (&mut *p, slice(src, src_len)) };
    guard(|| match range(p.len, off, src.len()) {
        Some(at) => {
            p.bytes_mut()[at..at + src.len()].copy_from_slice(src);
            OK
        }
        None => LENGTH,
    })
}

/// `off` as an index when `off .. off + n` lies inside `len` bytes.
fn range(len: usize, off: u64, n: usize) -> Option<usize> {
    let at = usize::try_from(off).ok()?;
    let end = at.checked_add(n)?;
    (end <= len).then_some(at)
}

/// Volatile zero-fill of the whole mapping.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_wipe(p: *mut Pages) -> u32 {
    // SAFETY: the `.vsys` contract: `p` is live and exclusive.
    let p = unsafe { &mut *p };
    guard(|| {
        p.wipe();
        OK
    })
}

/// The `vcr_pages_all_zero` answer when the read-back could not run.
const NOT_ZERO: u32 = 0;

/// 1 when a volatile read-back finds every mapped byte zero, else 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_all_zero(p: *const Pages) -> u32 {
    // SAFETY: the `.vsys` contract: `p` is live.
    let p = unsafe { &*p };
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| u32::from(p.all_zero())))
        .unwrap_or(NOT_ZERO)
}

/// Wipes, unlocks and unmaps the pages. Null is a no-op.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcr_pages_free(p: *mut Pages) {
    // SAFETY: the sink import consumes the handle exactly once.
    unsafe { crate::die(crate::HandleKind::Pages, p) };
}
