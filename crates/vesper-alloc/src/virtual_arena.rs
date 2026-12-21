//! VirtualArena: one contiguous reserved address range with a bump cursor
//! (§15.3, Tier 2).
//!
//! On Linux and macOS (outside Miri) the reservation is an anonymous private
//! `mmap` (`MAP_NORESERVE` on Linux), so physical pages are only faulted in
//! when first written. [`VirtualArena::reset`] returns the touched pages with
//! `madvise(MADV_FREE)` (falling back to `MADV_DONTNEED` where `MADV_FREE` is
//! refused). On Windows the range is reserved with
//! `VirtualAlloc(MEM_RESERVE)`, committed in 64 KiB steps as the cursor
//! advances, and decommitted on reset. Elsewhere, and under Miri, the range
//! comes from the global allocator, which commits it eagerly;
//! [`VirtualArena::backing_kind`] says which path is in use.
//!
//! [`VirtualArenaConfig::huge_page_hint`] aligns the reservation to 2 MiB and,
//! on Linux, advises transparent huge pages (`madvise(MADV_HUGEPAGE)`);
//! [`VirtualArena::huge_pages`] reports what the host accepted. The hint never
//! changes semantics, only page size.
//!
//! [`VirtualChunkBacking`] carves [`crate::Region`] chunks out of one such
//! reservation, so a region's chunks are address-contiguous and released
//! tails go back to the operating system.
//!
//! Because the range never moves, the allocation at the tip can grow in place:
//! [`VirtualArena::extend`] and [`VirtualVec`] never copy existing bytes. A
//! collection that is not at the tip cannot grow ([`VirtualArenaError::NotTip`]);
//! there is no relocation fallback.
//!
//! Every allocation is zeroed when it is handed out (pages released by
//! `MADV_FREE` may still hold old data until written). Handles carry the arena
//! identity and a never-reused serial; rewind, reset and drop make covered
//! handles stale.
use std::alloc::Layout;
use std::fmt;
use std::marker::PhantomData;
use std::mem::{align_of, size_of};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicU64, Ordering};

mod os;
pub use os::HUGE_PAGE;
use os::Reservation;

/// Alignment of the reservation base and the largest allocation alignment.
pub const VIRTUAL_PAGE: usize = 4096;

static NEXT_ARENA: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VirtualArenaConfig {
    /// Bytes of address space to reserve (rounded up to [`VIRTUAL_PAGE`]).
    pub reserve_bytes: usize,
    pub max_allocations: usize,
    pub max_checkpoints: usize,
    /// Align the reservation to [`HUGE_PAGE`] (2 MiB) and advise transparent
    /// huge pages where the host supports it.
    pub huge_pages: bool,
    /// Reserve an inaccessible trailing OS guard page (`PROT_NONE` on Unix,
    /// `PAGE_NOACCESS` on Windows) so out-of-bounds writes trap immediately.
    pub guard_pages: bool,
}

impl VirtualArenaConfig {
    pub fn reserve(reserve_bytes: usize) -> Self {
        Self {
            reserve_bytes,
            max_allocations: 1 << 20,
            max_checkpoints: 1024,
            huge_pages: false,
            guard_pages: false,
        }
    }

    /// The same configuration with the 2 MiB page hint.
    pub fn huge_page_hint(self) -> Self {
        Self {
            huge_pages: true,
            ..self
        }
    }

    /// Enable or disable the trailing OS guard page.
    pub fn with_guard_pages(mut self, enabled: bool) -> Self {
        self.guard_pages = enabled;
        self
    }
}

/// What became of the 2 MiB page hint.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HugePageStatus {
    #[default]
    NotRequested,
    /// 2 MiB aligned and `madvise(MADV_HUGEPAGE)` accepted (Linux). Whether
    /// the kernel actually backs pages with huge pages depends on the
    /// transparent-huge-page settings; see [`VirtualArena::resident_huge_bytes`].
    Advised,
    /// 2 MiB aligned without a page-size request (macOS and Windows).
    /// Windows large pages would require privilege and eager commitment.
    AlignedOnly,
    /// `madvise(MADV_HUGEPAGE)` failed (for example THP compiled out).
    Refused { errno: i32 },
    /// Not attempted on the global-allocator path.
    Unsupported,
}

/// How the address range was obtained.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualBackingKind {
    /// Anonymous `mmap`; pages fault in lazily and are released on reset.
    Mmap,
    /// `VirtualAlloc(MEM_RESERVE)`; pages are committed as the cursor
    /// advances and decommitted on reset.
    VirtualAlloc,
    /// Global allocator (`alloc_zeroed`); no lazy reservation guarantee.
    GlobalAllocator,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualArenaError {
    InvalidConfig(&'static str),
    ReserveFailed,
    InvalidAlignment {
        align: usize,
    },
    SizeOverflow,
    Exhausted {
        requested: usize,
        available: usize,
    },
    TooManyAllocations {
        limit: usize,
    },
    TooManyCheckpoints {
        limit: usize,
    },
    CrossArena,
    Stale,
    /// The platform refused to commit pages up to `bytes` (Windows).
    CommitFailed {
        bytes: usize,
    },
    /// Only the newest allocation can grow in place.
    NotTip,
    /// The allocation predates the newest checkpoint; bytes added now would be
    /// discarded by a rewind while the allocation survives it.
    ProtectedByWatermark,
}

impl fmt::Display for VirtualArenaError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for VirtualArenaError {}

/// Failed push: the value is returned.
#[derive(Debug, PartialEq, Eq)]
pub struct VirtualPushError<T> {
    pub value: T,
    pub error: VirtualArenaError,
}

/// Counters for one arena.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VirtualArenaStats {
    pub reserved_bytes: usize,
    pub used_bytes: usize,
    /// High-water mark of bytes written since the last reset.
    pub touched_bytes: usize,
    pub allocations: usize,
    pub resets: u64,
    pub in_place_growths: u64,
    /// Bytes currently usable without a new commit (Windows: committed pages;
    /// mmap: touched high-water rounded to pages; global allocator: all).
    pub committed_bytes: usize,
    pub huge_pages: HugePageStatus,
}

/// Copyable checked handle to a zeroed byte range in a [`VirtualArena`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VirtualBytes {
    arena: u64,
    index: u32,
    serial: u64,
}

/// Linear checkpoint token of a [`VirtualArena`].
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a checkpoint must be rewound or committed"]
pub struct VirtualMark {
    arena: u64,
    serial: u64,
}

/// A contiguous `Copy` vector at the tip of a [`VirtualArena`]. Unique owner;
/// growth extends its byte range in place and never copies elements.
/// Elements must be `Send + Sync`, because the arena is `Send + Sync` and
/// hands out element views through `&VirtualArena`:
///
/// ```compile_fail
/// use std::cell::Cell;
/// use vesper_alloc::{VirtualArena, VirtualArenaConfig};
/// let mut a = VirtualArena::new(VirtualArenaConfig::reserve(4096)).unwrap();
/// let cell: &'static Cell<usize> = Box::leak(Box::new(Cell::new(0)));
/// let mut v = a.vec_with_capacity::<&'static Cell<usize>>(1).unwrap();
/// ```
#[must_use = "dropping the owner does not free arena bytes"]
pub struct VirtualVec<T: Copy + Send + Sync + 'static> {
    bytes: VirtualBytes,
    len: usize,
    cap: usize,
    _elem: PhantomData<fn(T) -> T>,
}

impl<T: Copy + Send + Sync + 'static> fmt::Debug for VirtualVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualVec")
            .field("len", &self.len)
            .field("cap", &self.cap)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy)]
struct Alloc {
    start: usize,
    len: usize,
    serial: u64,
}

struct Mark {
    serial: u64,
    cursor: usize,
    allocs: usize,
}

pub struct VirtualArena {
    id: u64,
    base: NonNull<u8>,
    reserved: usize,
    res: Reservation,
    cursor: usize,
    touched: usize,
    allocs: Vec<Alloc>,
    marks: Vec<Mark>,
    next_serial: u64,
    config: VirtualArenaConfig,
    resets: u64,
    growths: u64,
}

// SAFETY: the arena uniquely owns its reservation; all access to the bytes
// goes through `&self`/`&mut self`.
unsafe impl Send for VirtualArena {}
// SAFETY: `&VirtualArena` only exposes shared byte slices.
unsafe impl Sync for VirtualArena {}

impl fmt::Debug for VirtualArena {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualArena")
            .field("id", &self.id)
            .field("kind", &self.res.kind())
            .field("reserved", &self.reserved)
            .field("cursor", &self.cursor)
            .finish_non_exhaustive()
    }
}

const VA_INIT_OK: u32 = 0;
const VA_INIT_ZERO_RESERVE: u32 = 1;
const VA_INIT_BAD_MAX_ALLOCS: u32 = 2;

const VA_ALLOC_OK: u32 = 0;
const VA_ALLOC_INVALID_ALIGN: u32 = 1;
const VA_ALLOC_TOO_MANY_ALLOCS: u32 = 2;
const VA_ALLOC_SIZE_OVERFLOW: u32 = 3;

const VA_RESOLVE_CROSS_ARENA: u32 = 1;
const VA_RESOLVE_STALE: u32 = 2;

const VA_EXTEND_OK: u32 = 0;
const VA_EXTEND_NOT_TIP: u32 = 1;
const VA_EXTEND_PROTECTED: u32 = 2;
const VA_EXTEND_SIZE_OVERFLOW: u32 = 3;

const HOLE_NOOP: u32 = 0;
const HOLE_MERGE_BOTH: u32 = 1;
const HOLE_MERGE_PREV: u32 = 2;
const HOLE_MERGE_NEXT: u32 = 3;

impl VirtualArena {
    pub fn new(config: VirtualArenaConfig) -> Result<Self, VirtualArenaError> {
        let init = crate::port_binding::virtual_arena_config_validate(
            config.reserve_bytes as u64,
            config.max_allocations as u64,
            isize::MAX as u64,
        );
        let reserved = match init.status {
            VA_INIT_OK => init.reserved as usize,
            VA_INIT_ZERO_RESERVE => {
                return Err(VirtualArenaError::InvalidConfig(
                    "reserve_bytes must be nonzero",
                ));
            }
            VA_INIT_BAD_MAX_ALLOCS => {
                return Err(VirtualArenaError::InvalidConfig(
                    "max_allocations must be 1..=u32::MAX",
                ));
            }
            _ => return Err(VirtualArenaError::SizeOverflow),
        };
        let id = {
            let mut id = NEXT_ARENA.load(Ordering::Relaxed);
            loop {
                let next = id.checked_add(1).ok_or(VirtualArenaError::InvalidConfig(
                    "arena identities exhausted",
                ))?;
                match NEXT_ARENA.compare_exchange_weak(
                    id,
                    next,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break id,
                    Err(current) => id = current,
                }
            }
        };
        let res = Reservation::new(reserved, config.huge_pages, config.guard_pages)?;
        Ok(Self {
            id,
            base: res.base(),
            reserved,
            res,
            cursor: 0,
            touched: 0,
            allocs: Vec::new(),
            marks: Vec::new(),
            next_serial: 1,
            config,
            resets: 0,
            growths: 0,
        })
    }

    pub fn backing_kind(&self) -> VirtualBackingKind {
        self.res.kind()
    }

    /// Outcome of the 2 MiB page hint.
    pub fn huge_pages(&self) -> HugePageStatus {
        self.res.huge()
    }

    /// Whether a trailing OS guard page is active at the end of the mapping.
    pub fn has_guard_page(&self) -> bool {
        self.res.has_guard_page()
    }

    /// Base address of the reservation. Inspect only.
    pub fn base_addr(&self) -> usize {
        self.base.as_ptr() as usize
    }

    /// Bytes of the reservation resident in transparent huge pages, from
    /// `/proc/self/smaps` (Linux only).
    pub fn resident_huge_bytes(&self) -> Option<usize> {
        self.res.resident_huge_bytes()
    }

    pub fn reserved_bytes(&self) -> usize {
        self.reserved
    }

    pub fn stats(&self) -> VirtualArenaStats {
        VirtualArenaStats {
            reserved_bytes: self.reserved,
            used_bytes: self.cursor,
            touched_bytes: self.touched,
            allocations: self.allocs.len(),
            resets: self.resets,
            in_place_growths: self.growths,
            committed_bytes: self.res.committed(),
            huge_pages: self.res.huge(),
        }
    }

    fn next_serial(&mut self) -> Result<u64, VirtualArenaError> {
        let s = self.next_serial;
        self.next_serial = crate::port_binding::arena_successor(s)
            .ok_or(VirtualArenaError::InvalidConfig("serials exhausted"))?;
        Ok(s)
    }

    /// Commits and zeroes `[start, end)` and records the high-water mark.
    fn zero(&mut self, start: usize, end: usize) -> Result<(), VirtualArenaError> {
        debug_assert!(start <= end && end <= self.reserved);
        if !self.res.commit(end) {
            return Err(VirtualArenaError::CommitFailed { bytes: end });
        }
        // SAFETY: inside the committed reservation; no handle can borrow these
        // bytes while `&mut self` is held.
        unsafe { self.base.as_ptr().add(start).write_bytes(0, end - start) };
        self.touched = self.touched.max(end);
        Ok(())
    }

    /// Allocates `len` zeroed bytes aligned to `align` (at most a page).
    pub fn alloc_bytes(
        &mut self,
        len: usize,
        align: usize,
    ) -> Result<VirtualBytes, VirtualArenaError> {
        let plan = crate::port_binding::virtual_arena_plan_alloc(
            self.cursor as u64,
            self.reserved as u64,
            len as u64,
            align as u64,
            self.allocs.len() as u64,
            self.config.max_allocations as u64,
        );
        let (start, end) = match plan.status {
            VA_ALLOC_OK => (plan.start as usize, plan.end as usize),
            VA_ALLOC_INVALID_ALIGN => return Err(VirtualArenaError::InvalidAlignment { align }),
            VA_ALLOC_TOO_MANY_ALLOCS => {
                return Err(VirtualArenaError::TooManyAllocations {
                    limit: self.config.max_allocations,
                });
            }
            VA_ALLOC_SIZE_OVERFLOW => return Err(VirtualArenaError::SizeOverflow),
            _ => {
                return Err(VirtualArenaError::Exhausted {
                    requested: len,
                    available: plan.available as usize,
                });
            }
        };
        self.allocs
            .try_reserve(1)
            .map_err(|_| VirtualArenaError::Exhausted {
                requested: len,
                available: 0,
            })?;
        self.zero(start, end)?;
        let serial = self.next_serial()?;
        let index = self.allocs.len() as u32;
        self.allocs.push(Alloc { start, len, serial });
        self.cursor = end;
        Ok(VirtualBytes {
            arena: self.id,
            index,
            serial,
        })
    }

    fn resolve(&self, h: &VirtualBytes) -> Result<Alloc, VirtualArenaError> {
        let slot = self.allocs.get(h.index as usize).copied();
        let slot_serial = slot.map_or(0, |a| a.serial);
        match crate::port_binding::virtual_arena_resolve(
            h.arena,
            self.id,
            h.index as u64,
            self.allocs.len() as u64,
            slot_serial,
            h.serial,
        ) {
            VA_RESOLVE_CROSS_ARENA => Err(VirtualArenaError::CrossArena),
            VA_RESOLVE_STALE => Err(VirtualArenaError::Stale),
            _ => Ok(slot.expect("validated live slot")),
        }
    }

    pub fn len(&self, h: &VirtualBytes) -> Result<usize, VirtualArenaError> {
        Ok(self.resolve(h)?.len)
    }

    pub fn bytes(&self, h: &VirtualBytes) -> Result<&[u8], VirtualArenaError> {
        let a = self.resolve(h)?;
        // SAFETY: a live allocation inside the reservation; zeroed or written.
        Ok(unsafe { std::slice::from_raw_parts(self.base.as_ptr().add(a.start), a.len) })
    }

    pub fn bytes_mut(&mut self, h: &VirtualBytes) -> Result<&mut [u8], VirtualArenaError> {
        let a = self.resolve(h)?;
        // SAFETY: as above, exclusive through `&mut self`.
        Ok(unsafe { std::slice::from_raw_parts_mut(self.base.as_ptr().add(a.start), a.len) })
    }

    /// Address of an allocation, for in-place growth checks. Inspect only.
    pub fn bytes_addr(&self, h: &VirtualBytes) -> Result<usize, VirtualArenaError> {
        let a = self.resolve(h)?;
        Ok(self.base.as_ptr() as usize + a.start)
    }

    /// Grows the newest allocation in place by `additional` zeroed bytes.
    pub fn extend(&mut self, h: &VirtualBytes, additional: usize) -> Result<(), VirtualArenaError> {
        let a = self.resolve(h)?;
        let (has_mark, mark_allocs) = match self.marks.last() {
            Some(m) => (true, m.allocs as u64),
            None => (false, 0),
        };
        let plan = crate::port_binding::virtual_arena_plan_extend(
            h.index as u64,
            self.allocs.len() as u64,
            has_mark,
            mark_allocs,
            a.start as u64,
            a.len as u64,
            additional as u64,
            self.reserved as u64,
        );
        let (end, new_end) = match plan.status {
            VA_EXTEND_OK => (plan.end as usize, plan.new_end as usize),
            VA_EXTEND_NOT_TIP => return Err(VirtualArenaError::NotTip),
            VA_EXTEND_PROTECTED => return Err(VirtualArenaError::ProtectedByWatermark),
            VA_EXTEND_SIZE_OVERFLOW => return Err(VirtualArenaError::SizeOverflow),
            _ => {
                return Err(VirtualArenaError::Exhausted {
                    requested: additional,
                    available: plan.available as usize,
                });
            }
        };
        self.zero(end, new_end)?;
        self.allocs[h.index as usize].len += additional;
        self.cursor = new_end;
        self.growths += 1;
        Ok(())
    }

    pub fn checkpoint(&mut self) -> Result<VirtualMark, VirtualArenaError> {
        if !crate::port_binding::virtual_arena_can_checkpoint(
            self.marks.len() as u64,
            self.config.max_checkpoints as u64,
        ) {
            return Err(VirtualArenaError::TooManyCheckpoints {
                limit: self.config.max_checkpoints,
            });
        }
        self.marks
            .try_reserve(1)
            .map_err(|_| VirtualArenaError::TooManyCheckpoints {
                limit: self.marks.len(),
            })?;
        let serial = self.next_serial()?;
        self.marks.push(Mark {
            serial,
            cursor: self.cursor,
            allocs: self.allocs.len(),
        });
        Ok(VirtualMark {
            arena: self.id,
            serial,
        })
    }

    fn find_mark(&self, mark: &VirtualMark) -> Result<usize, VirtualArenaError> {
        if mark.arena != self.id {
            return Err(VirtualArenaError::CrossArena);
        }
        self.marks
            .iter()
            .position(|m| m.serial == mark.serial)
            .ok_or(VirtualArenaError::Stale)
    }

    /// O(1) bump reset to the checkpoint; newer handles and marks go stale.
    pub fn rewind(&mut self, mark: VirtualMark) -> Result<(), VirtualArenaError> {
        let i = self.find_mark(&mark)?;
        let m = &self.marks[i];
        self.cursor = m.cursor;
        self.allocs.truncate(m.allocs);
        self.marks.truncate(i);
        Ok(())
    }

    /// Discards the checkpoint and keeps everything allocated since.
    pub fn commit(&mut self, mark: VirtualMark) -> Result<(), VirtualArenaError> {
        let i = self.find_mark(&mark)?;
        self.marks.remove(i);
        Ok(())
    }

    /// Invalidates every handle and mark and returns touched pages to the OS
    /// (mmap path). The reservation is kept.
    pub fn reset(&mut self) {
        self.allocs.clear();
        self.marks.clear();
        self.cursor = 0;
        // SAFETY: no handle can borrow bytes because every allocation was just
        // invalidated under `&mut self`.
        unsafe { self.res.release_tail(0) };
        self.touched = 0;
        self.resets += 1;
    }

    /// Fast cursor reset to 0 without unmapping the reservation or advising
    /// touched pages back to the OS. Invalidates every existing handle and
    /// checkpoint while keeping the mapping hot for reuse across test frames.
    pub fn reset_cursor(&mut self) {
        self.allocs.clear();
        self.marks.clear();
        self.cursor = 0;
        self.resets += 1;
    }

    // ----- VirtualVec ------------------------------------------------------

    fn elem_layout<T>() -> Result<(), VirtualArenaError> {
        if !crate::port_binding::virtual_elem_layout_valid(
            size_of::<T>() as u64,
            align_of::<T>() as u64,
        ) {
            if size_of::<T>() == 0 {
                return Err(VirtualArenaError::InvalidConfig(
                    "zero-sized VirtualVec elements are unsupported",
                ));
            }
            return Err(VirtualArenaError::InvalidAlignment {
                align: align_of::<T>(),
            });
        }
        Ok(())
    }

    /// New vector with room for `cap` elements, allocated at the tip.
    pub fn vec_with_capacity<T: Copy + Send + Sync + 'static>(
        &mut self,
        cap: usize,
    ) -> Result<VirtualVec<T>, VirtualArenaError> {
        Self::elem_layout::<T>()?;
        let bytes = crate::port_binding::virtual_vec_alloc_bytes(cap as u64, size_of::<T>() as u64)
            .ok_or(VirtualArenaError::SizeOverflow)? as usize;
        let h = self.alloc_bytes(bytes, align_of::<T>())?;
        Ok(VirtualVec {
            bytes: h,
            len: 0,
            cap,
            _elem: PhantomData,
        })
    }

    pub fn vec_len<T: Copy + Send + Sync + 'static>(
        &self,
        v: &VirtualVec<T>,
    ) -> Result<usize, VirtualArenaError> {
        self.resolve(&v.bytes)?;
        Ok(v.len)
    }

    pub fn vec_capacity<T: Copy + Send + Sync + 'static>(
        &self,
        v: &VirtualVec<T>,
    ) -> Result<usize, VirtualArenaError> {
        self.resolve(&v.bytes)?;
        Ok(v.cap)
    }

    /// Address of element 0; constant across in-place growth. Inspect only.
    pub fn vec_addr<T: Copy + Send + Sync + 'static>(
        &self,
        v: &VirtualVec<T>,
    ) -> Result<usize, VirtualArenaError> {
        self.bytes_addr(&v.bytes)
    }

    pub fn vec_as_slice<T: Copy + Send + Sync + 'static>(
        &self,
        v: &VirtualVec<T>,
    ) -> Result<&[T], VirtualArenaError> {
        let a = self.resolve(&v.bytes)?;
        debug_assert!(v.len * size_of::<T>() <= a.len);
        // SAFETY: the range is aligned for T (allocated with align_of::<T>())
        // and its first `len` elements were written by `vec_push`.
        Ok(unsafe { std::slice::from_raw_parts(self.base.as_ptr().add(a.start).cast(), v.len) })
    }

    pub fn vec_as_mut_slice<T: Copy + Send + Sync + 'static>(
        &mut self,
        v: &VirtualVec<T>,
    ) -> Result<&mut [T], VirtualArenaError> {
        let a = self.resolve(&v.bytes)?;
        // SAFETY: as in `vec_as_slice`, exclusive through `&mut self`.
        Ok(
            unsafe {
                std::slice::from_raw_parts_mut(self.base.as_ptr().add(a.start).cast(), v.len)
            },
        )
    }

    /// Appends, doubling capacity in place when full. Never copies elements.
    pub fn vec_push<T: Copy + Send + Sync + 'static>(
        &mut self,
        v: &mut VirtualVec<T>,
        value: T,
    ) -> Result<(), VirtualPushError<T>> {
        let fail = |error| VirtualPushError { value, error };
        let a = self.resolve(&v.bytes).map_err(fail)?;
        if v.len == v.cap {
            let growth =
                crate::port_binding::virtual_vec_growth_plan(v.cap as u64, size_of::<T>() as u64);
            if !growth.ok {
                return Err(fail(VirtualArenaError::SizeOverflow));
            }
            self.extend(&v.bytes, growth.add_bytes as usize)
                .map_err(fail)?;
            v.cap = growth.new_cap as usize;
        }
        // SAFETY: `len < cap` and the range holds `cap` aligned T slots.
        unsafe {
            self.base
                .as_ptr()
                .add(a.start)
                .cast::<T>()
                .add(v.len)
                .write(value)
        };
        v.len += 1;
        Ok(())
    }

    pub fn vec_pop<T: Copy + Send + Sync + 'static>(
        &mut self,
        v: &mut VirtualVec<T>,
    ) -> Result<Option<T>, VirtualArenaError> {
        let s = self.vec_as_slice(v)?;
        let out = s.last().copied();
        if out.is_some() {
            v.len -= 1;
        }
        Ok(out)
    }
}

// ----- Region chunks over one reservation ----------------------------------

/// Counters of a [`VirtualChunkBacking`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct VirtualChunkStats {
    pub reserved_bytes: usize,
    /// Bump cursor: end of the highest chunk handed out.
    pub cursor_bytes: usize,
    pub committed_bytes: usize,
    pub live_chunks: usize,
    /// Free gaps below the cursor (returned non-tip chunks, alignment padding).
    pub hole_bytes: usize,
    pub chunks_allocated: u64,
    /// Times a returned tail moved the cursor down and released its pages.
    pub tail_releases: u64,
    pub huge_pages: HugePageStatus,
}

/// A [`crate::ChunkBacking`] that carves [`crate::Region`] chunks out of one
/// contiguous reservation (the same platform path as [`VirtualArena`]): chunks
/// are bump-allocated in address order, so a growing region's chunks are
/// adjacent. A chunk returned at the tip moves the cursor down and its pages
/// go back to the operating system (`MADV_FREE` / `MEM_DECOMMIT`); a chunk
/// returned below the tip becomes a hole that later chunks reuse first-fit.
pub struct VirtualChunkBacking {
    res: Reservation,
    cursor: usize,
    /// Sorted, coalesced `(start, len)` gaps below `cursor`.
    holes: Vec<(usize, usize)>,
    live: usize,
    allocated: u64,
    tail_releases: u64,
}

impl fmt::Debug for VirtualChunkBacking {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VirtualChunkBacking")
            .field("stats", &self.stats())
            .finish_non_exhaustive()
    }
}

/// Failure to build a VirtualArena-backed region.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VirtualRegionError {
    Config(crate::ConfigError),
    Reserve(VirtualArenaError),
}

impl fmt::Display for VirtualRegionError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for VirtualRegionError {}

impl VirtualChunkBacking {
    /// Reserves `reserve_bytes` of address space (rounded up to a page, or to
    /// 2 MiB with the hint).
    pub fn new(reserve_bytes: usize, huge_pages: bool) -> Result<Self, VirtualArenaError> {
        let init = crate::port_binding::virtual_chunk_config_validate(
            reserve_bytes as u64,
            huge_pages,
            isize::MAX as u64,
        );
        let len = match init.status {
            VA_INIT_OK => init.reserved as usize,
            VA_INIT_ZERO_RESERVE => {
                return Err(VirtualArenaError::InvalidConfig(
                    "reserve_bytes must be nonzero",
                ));
            }
            _ => return Err(VirtualArenaError::SizeOverflow),
        };
        Ok(Self {
            res: Reservation::new(len, huge_pages, false)?,
            cursor: 0,
            holes: Vec::new(),
            live: 0,
            allocated: 0,
            tail_releases: 0,
        })
    }

    /// Address space a region with `config` can need at once: a region may
    /// obtain a replacement chunk before it returns its spares, so twice its
    /// reservation bound, plus alignment slack for 64 chunks.
    pub fn reservation_for(config: &crate::RegionConfig) -> Option<usize> {
        crate::port_binding::virtual_chunk_reservation_for(
            config.max_reserved_bytes as u64,
            crate::CHUNK_ALIGN as u64,
            config.max_align as u64,
        )
        .map(|v| v as usize)
    }

    pub fn stats(&self) -> VirtualChunkStats {
        VirtualChunkStats {
            reserved_bytes: self.res.len(),
            cursor_bytes: self.cursor,
            committed_bytes: self.res.committed(),
            live_chunks: self.live,
            hole_bytes: self.holes.iter().map(|h| h.1).sum(),
            chunks_allocated: self.allocated,
            tail_releases: self.tail_releases,
            huge_pages: self.res.huge(),
        }
    }

    pub fn backing_kind(&self) -> VirtualBackingKind {
        self.res.kind()
    }

    pub fn huge_pages(&self) -> HugePageStatus {
        self.res.huge()
    }

    /// Base address of the reservation. Inspect only.
    pub fn base_addr(&self) -> usize {
        self.res.base().as_ptr() as usize
    }

    /// Bytes resident in transparent huge pages (Linux only).
    pub fn resident_huge_bytes(&self) -> Option<usize> {
        self.res.resident_huge_bytes()
    }

    /// Records the gap `[start, start+len)` (sorted, coalesced). Returns
    /// `false` if bookkeeping memory is unavailable; the gap is then only lost
    /// address space until the cursor passes below it.
    fn add_hole(&mut self, start: usize, len: usize) -> bool {
        let i = self.holes.partition_point(|h| h.0 < start);
        let (has_prev, prev_start, prev_len) = if i > 0 {
            (true, self.holes[i - 1].0 as u64, self.holes[i - 1].1 as u64)
        } else {
            (false, 0, 0)
        };
        let (has_next, next_start) = if i < self.holes.len() {
            (true, self.holes[i].0 as u64)
        } else {
            (false, 0)
        };
        match crate::port_binding::virtual_chunk_hole_action(
            start as u64,
            len as u64,
            has_prev,
            prev_start,
            prev_len,
            has_next,
            next_start,
        ) {
            HOLE_NOOP => {}
            HOLE_MERGE_BOTH => {
                let next = self.holes.remove(i);
                self.holes[i - 1].1 += len + next.1;
            }
            HOLE_MERGE_PREV => self.holes[i - 1].1 += len,
            HOLE_MERGE_NEXT => {
                self.holes[i].0 = start;
                self.holes[i].1 += len;
            }
            _ => {
                if self.holes.try_reserve(1).is_err() {
                    return false;
                }
                self.holes.insert(i, (start, len));
            }
        }
        true
    }

    /// Smallest offset `>= offset` whose absolute address is `align`-aligned.
    /// The base itself may be less aligned than `align` (page-aligned mmap,
    /// 64 KiB-aligned `VirtualAlloc`).
    fn align_offset(&self, offset: usize, align: usize) -> Option<usize> {
        let base = self.res.base().as_ptr() as usize;
        crate::port_binding::virtual_align_offset(base as u64, offset as u64, align as u64)
            .map(|v| v as usize)
    }

    fn take_hole(&mut self, size: usize, align: usize) -> Option<usize> {
        let base = self.res.base().as_ptr() as u64;
        let (i, split) = self.holes.iter().enumerate().find_map(|(i, &(s, l))| {
            let split = crate::port_binding::virtual_chunk_take_hole(
                s as u64,
                l as u64,
                base,
                size as u64,
                align as u64,
            );
            split.fits.then_some((i, split))
        })?;
        // Splitting may need one more entry; reserve before mutating.
        self.holes.try_reserve(1).ok()?;
        self.holes.remove(i);
        let suffix = (split.suffix_start as usize, split.suffix_len as usize);
        let prefix = (split.prefix_start as usize, split.prefix_len as usize);
        for h in [suffix, prefix] {
            if h.1 > 0 {
                self.holes.insert(i, h);
            }
        }
        Some(split.at as usize)
    }
}

// SAFETY: every returned pointer is `layout.size()` bytes inside the committed
// part of our reservation, aligned to `layout.align()`, and not handed out
// again until `deallocate` returns it (bump cursor plus disjoint holes).
unsafe impl crate::ChunkBacking for VirtualChunkBacking {
    fn allocate(&mut self, layout: Layout) -> Option<NonNull<u8>> {
        let size = layout.size();
        let align = layout.align();
        if size == 0 || align > HUGE_PAGE {
            return None;
        }
        let start = match self.take_hole(size, align) {
            Some(at) => at,
            None => {
                let at = self.align_offset(self.cursor, align)?;
                let end = at.checked_add(size)?;
                if end > self.res.len() || !self.res.commit(end) {
                    return None;
                }
                let pad = at - self.cursor;
                if !self.add_hole(self.cursor, pad) {
                    return None;
                }
                self.cursor = end;
                at
            }
        };
        self.live += 1;
        self.allocated += 1;
        // SAFETY: `start + size <= len`, inside the reservation.
        Some(unsafe { NonNull::new_unchecked(self.res.base().as_ptr().add(start)) })
    }

    unsafe fn deallocate(&mut self, ptr: NonNull<u8>, layout: Layout) {
        let start = ptr.as_ptr() as usize - self.res.base().as_ptr() as usize;
        let end = start + layout.size();
        debug_assert!(end <= self.cursor);
        self.live -= 1;
        if end == self.cursor {
            self.cursor = start;
            while let Some(&(s, l)) = self.holes.last()
                && s + l == self.cursor
            {
                self.cursor = s;
                self.holes.pop();
            }
            // SAFETY: the caller returned the tip chunk; everything at or above
            // the new cursor is free, so nothing borrows it.
            unsafe { self.res.release_tail(self.cursor) };
            self.tail_releases += 1;
        } else {
            let _ = self.add_hole(start, end - start);
        }
    }
}

impl crate::Region<VirtualChunkBacking> {
    /// A region whose chunks come from one contiguous reservation sized by
    /// [`VirtualChunkBacking::reservation_for`], optionally 2 MiB aligned with
    /// the transparent-huge-page hint.
    pub fn new_virtual(
        config: crate::RegionConfig,
        huge_pages: bool,
    ) -> Result<Self, VirtualRegionError> {
        config.validate().map_err(VirtualRegionError::Config)?;
        let bytes = VirtualChunkBacking::reservation_for(&config)
            .ok_or(VirtualRegionError::Reserve(VirtualArenaError::SizeOverflow))?;
        let backing =
            VirtualChunkBacking::new(bytes, huge_pages).map_err(VirtualRegionError::Reserve)?;
        Self::with_backing(config, backing).map_err(VirtualRegionError::Config)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn guard_pages_default_false_and_opt_in_enabled() {
        let plain_cfg = VirtualArenaConfig::reserve(VIRTUAL_PAGE);
        assert!(!plain_cfg.guard_pages);
        let plain = VirtualArena::new(plain_cfg).unwrap();
        assert!(!plain.has_guard_page());

        let guarded_cfg = VirtualArenaConfig::reserve(VIRTUAL_PAGE).with_guard_pages(true);
        assert!(guarded_cfg.guard_pages);
        let mut guarded = VirtualArena::new(guarded_cfg).unwrap();
        assert_eq!(guarded.reserved_bytes(), VIRTUAL_PAGE);
        if matches!(
            guarded.backing_kind(),
            VirtualBackingKind::Mmap | VirtualBackingKind::VirtualAlloc
        ) {
            assert!(guarded.has_guard_page());
        }

        // Full usable capacity can be allocated and written without hitting the guard page.
        let handle = guarded.alloc_bytes(VIRTUAL_PAGE, VIRTUAL_PAGE).unwrap();
        guarded.bytes_mut(&handle).unwrap().fill(0x5A);
        assert!(guarded.bytes(&handle).unwrap().iter().all(|&b| b == 0x5A));
        assert!(matches!(
            guarded.alloc_bytes(1, 1),
            Err(VirtualArenaError::Exhausted { .. })
        ));
    }

    #[test]
    fn guard_pages_with_huge_page_hint_succeeds() {
        let cfg = VirtualArenaConfig::reserve(HUGE_PAGE)
            .huge_page_hint()
            .with_guard_pages(true);
        let mut arena = VirtualArena::new(cfg).unwrap();
        if matches!(
            arena.backing_kind(),
            VirtualBackingKind::Mmap | VirtualBackingKind::VirtualAlloc
        ) {
            assert!(arena.has_guard_page());
        }
        let h = arena.alloc_bytes(4096, 64).unwrap();
        arena.bytes_mut(&h).unwrap()[0] = 42;
        assert_eq!(arena.bytes(&h).unwrap()[0], 42);
    }

    #[test]
    fn reset_cursor_reuses_reservation_and_invalidates_handles() {
        let mut arena =
            VirtualArena::new(VirtualArenaConfig::reserve(64 * 1024).with_guard_pages(true))
                .unwrap();
        let base_before = arena.base_addr();
        let h1 = arena.alloc_bytes(4096, 8).unwrap();
        arena.bytes_mut(&h1).unwrap().fill(0xCD);
        let mark = arena.checkpoint().unwrap();
        let touched_before = arena.stats().touched_bytes;
        assert!(touched_before >= 4096);

        arena.reset_cursor();

        // Reservation stays mapped at the same base address; cursor resets to 0.
        assert_eq!(arena.base_addr(), base_before);
        let st = arena.stats();
        assert_eq!(st.used_bytes, 0);
        assert_eq!(st.allocations, 0);
        assert_eq!(st.resets, 1);
        assert_eq!(st.touched_bytes, touched_before);

        // Previous handles and checkpoints are invalidated.
        assert_eq!(arena.bytes(&h1).unwrap_err(), VirtualArenaError::Stale);
        assert_eq!(arena.rewind(mark).unwrap_err(), VirtualArenaError::Stale);

        // Fresh allocation starts back at the base and is zeroed.
        let h2 = arena.alloc_bytes(4096, 8).unwrap();
        assert_ne!(h1, h2);
        assert_eq!(arena.bytes_addr(&h2).unwrap(), base_before);
        assert!(arena.bytes(&h2).unwrap().iter().all(|&b| b == 0));
    }

    #[test]
    fn vesper_virtual_arena_math_matches_reference() {
        for reserve in [
            0usize,
            1,
            4095,
            4096,
            4097,
            isize::MAX as usize - 4095,
            isize::MAX as usize,
            usize::MAX,
        ] {
            for max_allocs in [0usize, 1, u32::MAX as usize, u32::MAX as usize + 1] {
                let got = crate::port_binding::virtual_arena_config_validate(
                    reserve as u64,
                    max_allocs as u64,
                    isize::MAX as u64,
                );
                let expected = if reserve == 0 {
                    (VA_INIT_ZERO_RESERVE, 0)
                } else if max_allocs == 0 || max_allocs > u32::MAX as usize {
                    (VA_INIT_BAD_MAX_ALLOCS, 0)
                } else if let Some(n) = reserve
                    .checked_next_multiple_of(VIRTUAL_PAGE)
                    .filter(|n| *n <= isize::MAX as usize)
                {
                    (VA_INIT_OK, n as u64)
                } else {
                    (3, 0)
                };
                assert_eq!(
                    (got.status, got.reserved),
                    expected,
                    "{reserve} {max_allocs}"
                );
            }
        }

        for cursor in [0usize, 1, 7, 4095, 4096, usize::MAX - 3] {
            for len in [0usize, 1, 16, 4096, 8192, usize::MAX] {
                for align in [0usize, 1, 3, 8, 4096, 8192] {
                    let got = crate::port_binding::virtual_arena_plan_alloc(
                        cursor as u64,
                        8192,
                        len as u64,
                        align as u64,
                        2,
                        4,
                    );
                    let expected = if !align.is_power_of_two() || align > VIRTUAL_PAGE {
                        (VA_ALLOC_INVALID_ALIGN, 0, 0, 0)
                    } else if let Some(start) = cursor.checked_next_multiple_of(align) {
                        if let Some(end) = start.checked_add(len) {
                            let available = 8192usize.saturating_sub(start) as u64;
                            if end > 8192 {
                                (4, start as u64, end as u64, available)
                            } else {
                                (VA_ALLOC_OK, start as u64, end as u64, available)
                            }
                        } else {
                            (VA_ALLOC_SIZE_OVERFLOW, 0, 0, 0)
                        }
                    } else {
                        (VA_ALLOC_SIZE_OVERFLOW, 0, 0, 0)
                    };
                    assert_eq!(
                        (got.status, got.start, got.end, got.available),
                        expected,
                        "c={cursor} l={len} a={align}"
                    );
                }
            }
        }
        let full = crate::port_binding::virtual_arena_plan_alloc(0, 8192, 16, 8, 4, 4);
        assert_eq!(full.status, VA_ALLOC_TOO_MANY_ALLOCS);
    }

    #[test]
    fn vesper_virtual_bookkeeping_matches_reference() {
        const VA_RESOLVE_OK: u32 = 0;
        const VA_EXTEND_EXHAUSTED: u32 = 4;
        const VA_INIT_SIZE_OVERFLOW: u32 = 3;
        const HOLE_INSERT: u32 = 4;

        // virtual_arena_resolve
        for handle_arena in [1u64, 2] {
            for arena_id in [1u64] {
                for handle_index in [0u64, 1, 2] {
                    for allocs_len in [0u64, 2] {
                        for (slot_serial, handle_serial) in [(1, 1), (1, 2)] {
                            let got = crate::port_binding::virtual_arena_resolve(
                                handle_arena,
                                arena_id,
                                handle_index,
                                allocs_len,
                                slot_serial,
                                handle_serial,
                            );
                            let expected = if handle_arena != arena_id {
                                VA_RESOLVE_CROSS_ARENA
                            } else if handle_index >= allocs_len || slot_serial != handle_serial {
                                VA_RESOLVE_STALE
                            } else {
                                VA_RESOLVE_OK
                            };
                            assert_eq!(got, expected);
                        }
                    }
                }
            }
        }

        // virtual_arena_plan_extend
        for (idx, len_allocs) in [(0usize, 1usize), (0, 2)] {
            for (has_mark, mark_allocs) in [(false, 0usize), (true, 0), (true, 1)] {
                for additional in [0usize, 16, 8192, usize::MAX] {
                    let start = 0usize;
                    let len = 64usize;
                    let reserved = 4096usize;
                    let got = crate::port_binding::virtual_arena_plan_extend(
                        idx as u64,
                        len_allocs as u64,
                        has_mark,
                        mark_allocs as u64,
                        start as u64,
                        len as u64,
                        additional as u64,
                        reserved as u64,
                    );
                    let expected = if idx + 1 != len_allocs {
                        (VA_EXTEND_NOT_TIP, 0, 0, 0)
                    } else if has_mark && mark_allocs > idx {
                        (VA_EXTEND_PROTECTED, 0, 0, 0)
                    } else {
                        let end = start + len;
                        match end.checked_add(additional) {
                            None => (VA_EXTEND_SIZE_OVERFLOW, end as u64, 0, 0),
                            Some(new_end) if new_end > reserved => (
                                VA_EXTEND_EXHAUSTED,
                                end as u64,
                                new_end as u64,
                                reserved.saturating_sub(end) as u64,
                            ),
                            Some(new_end) => (
                                VA_EXTEND_OK,
                                end as u64,
                                new_end as u64,
                                (reserved - end) as u64,
                            ),
                        }
                    };
                    assert_eq!(
                        (got.status, got.end, got.new_end, got.available),
                        expected,
                        "idx={idx} la={len_allocs} hm={has_mark} ma={mark_allocs} add={additional}"
                    );
                }
            }
        }

        // virtual_arena_can_checkpoint & virtual_elem_layout_valid
        for marks in [0u64, 1, 4] {
            for max_cp in [0u64, 1, 4] {
                assert_eq!(
                    crate::port_binding::virtual_arena_can_checkpoint(marks, max_cp),
                    marks < max_cp
                );
            }
        }
        for es in [0u64, 1, 8, 4096] {
            for ea in [1u64, 8, 4096, 8192] {
                assert_eq!(
                    crate::port_binding::virtual_elem_layout_valid(es, ea),
                    es != 0 && ea <= VIRTUAL_PAGE as u64
                );
            }
        }

        // virtual_vec_growth_plan
        for cap in [0usize, 1, 3, 4, 8, usize::MAX / 2 + 1, usize::MAX] {
            for elem_size in [1usize, 8, 64] {
                let got =
                    crate::port_binding::virtual_vec_growth_plan(cap as u64, elem_size as u64);
                let add = cap.max(4);
                let expected = add
                    .checked_mul(elem_size)
                    .and_then(|bytes| cap.checked_add(add).map(|nc| (add, bytes, nc)));
                assert_eq!(
                    got.ok.then_some((
                        got.add as usize,
                        got.add_bytes as usize,
                        got.new_cap as usize
                    )),
                    expected,
                    "cap={cap} es={elem_size}"
                );
            }
        }

        // virtual_chunk_config_validate
        for reserve in [0usize, 1, 4096, 4097, HUGE_PAGE, HUGE_PAGE + 1, usize::MAX] {
            for huge in [false, true] {
                let got = crate::port_binding::virtual_chunk_config_validate(
                    reserve as u64,
                    huge,
                    isize::MAX as u64,
                );
                let unit = if huge { HUGE_PAGE } else { VIRTUAL_PAGE };
                let expected = if reserve == 0 {
                    (VA_INIT_ZERO_RESERVE, 0)
                } else if let Some(n) = reserve
                    .checked_next_multiple_of(unit)
                    .filter(|n| *n <= isize::MAX as usize)
                {
                    (VA_INIT_OK, n as u64)
                } else {
                    (VA_INIT_SIZE_OVERFLOW, 0)
                };
                assert_eq!(
                    (got.status, got.reserved),
                    expected,
                    "reserve={reserve} huge={huge}"
                );
            }
        }

        // virtual_chunk_reservation_for
        for max_res in [0usize, 1024, usize::MAX / 2, usize::MAX] {
            for max_align in [8usize, crate::CHUNK_ALIGN, 4096, usize::MAX] {
                let got = crate::port_binding::virtual_chunk_reservation_for(
                    max_res as u64,
                    crate::CHUNK_ALIGN as u64,
                    max_align as u64,
                )
                .map(|v| v as usize);
                let align = crate::CHUNK_ALIGN.max(max_align);
                let expected = max_res
                    .checked_mul(2)
                    .and_then(|d| align.checked_mul(64).and_then(|s| d.checked_add(s)));
                assert_eq!(got, expected, "mr={max_res} ma={max_align}");
            }
        }

        // virtual_align_offset & virtual_chunk_hole_action & virtual_chunk_take_hole
        for base in [0usize, 16, 4096, usize::MAX - 4] {
            for offset in [0usize, 1, 7, 16, 4095] {
                for align in [1usize, 8, 64, 4096] {
                    let got = crate::port_binding::virtual_align_offset(
                        base as u64,
                        offset as u64,
                        align as u64,
                    )
                    .map(|v| v as usize);
                    let expected = base
                        .checked_add(offset)
                        .and_then(|abs| abs.checked_next_multiple_of(align))
                        .map(|abs| abs - base);
                    assert_eq!(got, expected, "b={base} o={offset} a={align}");
                }
            }
        }

        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(10, 0, false, 0, 0, false, 0),
            HOLE_NOOP
        );
        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(10, 5, true, 0, 10, true, 15),
            HOLE_MERGE_BOTH
        );
        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(10, 5, true, 0, 10, true, 20),
            HOLE_MERGE_PREV
        );
        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(10, 5, true, 0, 5, true, 15),
            HOLE_MERGE_NEXT
        );
        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(10, 5, true, 0, 5, true, 20),
            HOLE_INSERT
        );

        let split = crate::port_binding::virtual_chunk_take_hole(10, 100, 0, 16, 16);
        assert!(split.fits);
        assert_eq!(
            (
                split.at,
                split.prefix_start,
                split.prefix_len,
                split.suffix_start,
                split.suffix_len
            ),
            (16, 10, 6, 32, 78)
        );
        let no_fit = crate::port_binding::virtual_chunk_take_hole(10, 10, 0, 16, 16);
        assert!(!no_fit.fits);

        // virtual_vec_alloc_bytes
        for cap in [0u64, 1, 16, u64::MAX / 2, u64::MAX] {
            for elem_size in [0u64, 1, 8, 64, u64::MAX] {
                assert_eq!(
                    crate::port_binding::virtual_vec_alloc_bytes(cap, elem_size),
                    cap.checked_mul(elem_size),
                    "cap={cap} elem_size={elem_size}"
                );
            }
        }

        // Near-u64::MAX hardening guards in arena.ves
        let wrap_tip =
            crate::port_binding::virtual_arena_plan_extend(u64::MAX, 0, false, 0, 0, 0, 1, 100);
        assert_eq!(wrap_tip.status, VA_EXTEND_NOT_TIP);

        let wrap_end = crate::port_binding::virtual_arena_plan_extend(
            0,
            1,
            false,
            0,
            u64::MAX - 4,
            8,
            1,
            u64::MAX,
        );
        assert_eq!(wrap_end.status, VA_EXTEND_SIZE_OVERFLOW);

        assert_eq!(
            crate::port_binding::virtual_chunk_hole_action(
                5,
                u64::MAX - 2,
                true,
                u64::MAX - 4,
                9,
                true,
                3
            ),
            HOLE_INSERT
        );

        let wrap_hole = crate::port_binding::virtual_chunk_take_hole(u64::MAX - 4, 16, 0, 4, 1);
        assert!(!wrap_hole.fits);
    }
}
