//! Policy-free platform shim over OS virtual-memory syscalls and the Linux
//! `/proc/self/smaps` byte reader.
//!
//! Each wrapper returns a plain `#[repr(C)]` status or mapping struct and
//! captures the OS error code immediately after a failing syscall.

/// Status code indicating a syscall succeeded.
pub const STATUS_OK: i32 = 0;

/// Status code indicating a syscall failed.
pub const STATUS_ERR: i32 = -1;

/// Status code indicating a caller-provided read buffer was too small to hold
/// the full payload (the prefix was copied and `total_bytes` gives the full
/// byte length needed).
pub const STATUS_TRUNCATED: i32 = 1;

/// Error code representing no OS error (or an unavailable raw error code).
pub const ZERO_ERRNO: i32 = 0;

/// Result of a C-ABI buffer read (`vesper_vm_read_proc_self_smaps`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmReadResult {
    /// Number of bytes written into the caller buffer (`0` on error).
    pub bytes_read: usize,
    /// Full byte length of the source payload (`0` on error).
    pub total_bytes: usize,
    /// [`STATUS_OK`] on complete copy, [`STATUS_TRUNCATED`] when `cap < total_bytes`,
    /// or [`STATUS_ERR`] on OS read failure.
    pub code: i32,
    /// OS error code ([`ZERO_ERRNO`] on success or truncation).
    pub errno: i32,
}

/// Result of a mapping or reservation syscall (`mmap` / `VirtualAlloc`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmMapResult {
    /// Mapped or reserved address (`0` on failure).
    pub addr: usize,
    /// Requested length in bytes (`0` on failure).
    pub len: usize,
    /// OS error code ([`ZERO_ERRNO`] on success).
    pub errno: i32,
}

/// Result of a status-returning VM syscall (`munmap`, `madvise`, `mprotect`,
/// `VirtualProtect`, `VirtualFree`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmStatus {
    /// [`STATUS_OK`] on success, non-zero (typically [`STATUS_ERR`]) on failure.
    pub code: i32,
    /// OS error code ([`ZERO_ERRNO`] on success).
    pub errno: i32,
}

/// Result of querying the OS page size (`sysconf(_SC_PAGESIZE)`).
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VmPageSize {
    /// Page size in bytes (`0` on failure).
    pub bytes: usize,
    /// OS error code ([`ZERO_ERRNO`] on success).
    pub errno: i32,
}

#[cfg(any(unix, windows))]
#[inline]
fn last_errno() -> i32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .unwrap_or(ZERO_ERRNO)
}

#[cfg(unix)]
mod unix {
    use super::{STATUS_ERR, STATUS_OK, VmMapResult, VmPageSize, VmStatus, ZERO_ERRNO, last_errno};

    /// Sentinel file descriptor for anonymous `mmap` mappings.
    const ANON_FD: libc::c_int = -1;
    /// Byte offset passed to anonymous `mmap` mappings.
    const ZERO_OFFSET: libc::off_t = 0;

    /// Queries the operating system page size via `sysconf(_SC_PAGESIZE)`.
    pub fn page_size() -> VmPageSize {
        // SAFETY: `sysconf(_SC_PAGESIZE)` has no preconditions.
        let n = unsafe { libc::sysconf(libc::_SC_PAGESIZE) };
        if n <= 0 {
            VmPageSize {
                bytes: 0,
                errno: last_errno(),
            }
        } else {
            VmPageSize {
                bytes: n as usize,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Creates an anonymous private read/write mapping of `len` bytes.
    pub fn mmap_anon_rw(len: usize) -> VmMapResult {
        #[cfg(target_os = "linux")]
        let flags = libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE;
        #[cfg(not(target_os = "linux"))]
        let flags = libc::MAP_PRIVATE | libc::MAP_ANON;
        // SAFETY: anonymous private mapping at a kernel-chosen address.
        let ptr = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                ANON_FD,
                ZERO_OFFSET,
            )
        };
        if ptr == libc::MAP_FAILED {
            VmMapResult {
                addr: 0,
                len: 0,
                errno: last_errno(),
            }
        } else {
            VmMapResult {
                addr: ptr.addr(),
                len,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Unmaps `[addr, addr + len)` via `munmap`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must be an active mapping owned by the caller with
    /// no live references into the range.
    pub unsafe fn munmap(addr: usize, len: usize) -> VmStatus {
        // SAFETY: caller upholds mapping ownership and lifetime invariants.
        let rc = unsafe { libc::munmap(addr as *mut libc::c_void, len) };
        if rc == STATUS_OK {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        } else {
            VmStatus {
                code: rc,
                errno: last_errno(),
            }
        }
    }

    /// Sets `[addr, addr + len)` inaccessible via `mprotect(..., PROT_NONE)`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must be a page-aligned range inside an active
    /// mapping owned by the caller with no live references that will access it.
    pub unsafe fn mprotect_none(addr: usize, len: usize) -> VmStatus {
        // SAFETY: caller upholds alignment, ownership, and aliasing invariants.
        let rc = unsafe { libc::mprotect(addr as *mut libc::c_void, len, libc::PROT_NONE) };
        if rc == STATUS_OK {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        } else {
            VmStatus {
                code: rc,
                errno: last_errno(),
            }
        }
    }

    /// # Safety
    /// `[addr, addr + len)` must lie inside a mapping owned by the caller.
    unsafe fn madvise_raw(addr: usize, len: usize, advice: libc::c_int) -> VmStatus {
        // SAFETY: caller upholds range validity and advice-specific invariants.
        let rc = unsafe { libc::madvise(addr as *mut libc::c_void, len, advice) };
        if rc == STATUS_OK {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        } else {
            VmStatus {
                code: STATUS_ERR,
                errno: last_errno(),
            }
        }
    }

    /// Advises the kernel that `[addr, addr + len)` is no longer needed via
    /// `madvise(..., MADV_DONTNEED)`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside an owned mapping with no live
    /// references expecting its contents to be preserved.
    pub unsafe fn madvise_dontneed(addr: usize, len: usize) -> VmStatus {
        // SAFETY: forwarded from caller contract.
        unsafe { madvise_raw(addr, len, libc::MADV_DONTNEED) }
    }

    /// Advises the kernel that `[addr, addr + len)` may be lazily reclaimed via
    /// `madvise(..., MADV_FREE)`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside an owned mapping with no live
    /// references expecting its contents to be preserved.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    pub unsafe fn madvise_free(addr: usize, len: usize) -> VmStatus {
        // SAFETY: forwarded from caller contract.
        unsafe { madvise_raw(addr, len, libc::MADV_FREE) }
    }

    /// Advises the kernel to back `[addr, addr + len)` with transparent huge
    /// pages via `madvise(..., MADV_HUGEPAGE)`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside an owned mapping.
    #[cfg(target_os = "linux")]
    pub unsafe fn madvise_hugepage(addr: usize, len: usize) -> VmStatus {
        // SAFETY: forwarded from caller contract.
        unsafe { madvise_raw(addr, len, libc::MADV_HUGEPAGE) }
    }
}

#[cfg(unix)]
pub use unix::{madvise_dontneed, mmap_anon_rw, mprotect_none, munmap, page_size};

#[cfg(all(unix, any(target_os = "linux", target_os = "macos")))]
pub use unix::madvise_free;

#[cfg(target_os = "linux")]
pub use unix::madvise_hugepage;

#[cfg(windows)]
mod windows {
    use super::{STATUS_ERR, STATUS_OK, VmMapResult, VmStatus, ZERO_ERRNO, last_errno};
    use std::ffi::c_void;

    /// Win32 `MEM_COMMIT` allocation flag.
    pub const MEM_COMMIT: u32 = 0x1000;
    /// Win32 `MEM_RESERVE` allocation flag.
    pub const MEM_RESERVE: u32 = 0x2000;
    /// Win32 `MEM_DECOMMIT` free flag.
    pub const MEM_DECOMMIT: u32 = 0x4000;
    /// Win32 `MEM_RELEASE` free flag.
    pub const MEM_RELEASE: u32 = 0x8000;
    /// Win32 `MEM_FREE` region state.
    pub const MEM_FREE: u32 = 0x10000;
    /// Win32 `PAGE_NOACCESS` protection constant.
    pub const PAGE_NOACCESS: u32 = 0x01;
    /// Win32 `PAGE_READWRITE` protection constant.
    pub const PAGE_READWRITE: u32 = 0x04;

    /// Required `dwSize` argument for `VirtualFree(..., MEM_RELEASE)`.
    const RELEASE_ALL_SIZE: usize = 0;

    /// Win32 `MEMORY_BASIC_INFORMATION` layout.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct MemoryBasicInfo {
        pub base: usize,
        pub allocation_base: usize,
        pub allocation_protect: u32,
        #[cfg(target_pointer_width = "64")]
        pub partition_id: u16,
        pub region_size: usize,
        pub state: u32,
        pub protect: u32,
        pub kind: u32,
    }

    /// Result of querying a virtual memory range via `VirtualQuery`.
    #[repr(C)]
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct VmQueryResult {
        pub info: MemoryBasicInfo,
        /// Number of bytes written to `info` (`0` on failure).
        pub bytes_written: usize,
        /// OS error code ([`ZERO_ERRNO`] on success).
        pub errno: i32,
    }

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn VirtualAlloc(
            address: *mut c_void,
            size: usize,
            allocation_type: u32,
            protect: u32,
        ) -> *mut c_void;
        fn VirtualProtect(
            address: *mut c_void,
            size: usize,
            new_protect: u32,
            old_protect: *mut u32,
        ) -> i32;
        fn VirtualFree(address: *mut c_void, size: usize, free_type: u32) -> i32;
        fn VirtualQuery(address: *const c_void, info: *mut MemoryBasicInfo, len: usize) -> usize;
    }

    /// Reserves `len` bytes of virtual address space with `MEM_RESERVE` and
    /// `PAGE_NOACCESS`.
    pub fn virtual_reserve(len: usize) -> VmMapResult {
        // SAFETY: reserves fresh address space at a system-chosen address.
        let ptr = unsafe { VirtualAlloc(std::ptr::null_mut(), len, MEM_RESERVE, PAGE_NOACCESS) };
        if ptr.is_null() {
            VmMapResult {
                addr: 0,
                len: 0,
                errno: last_errno(),
            }
        } else {
            VmMapResult {
                addr: ptr.addr(),
                len,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Commits `[addr, addr + len)` with the given Win32 page protection.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside a reservation owned by the caller.
    pub unsafe fn virtual_commit(addr: usize, len: usize, protect: u32) -> VmMapResult {
        // SAFETY: caller guarantees the range belongs to an owned reservation.
        let ptr = unsafe { VirtualAlloc(addr as *mut c_void, len, MEM_COMMIT, protect) };
        if ptr.is_null() {
            VmMapResult {
                addr: 0,
                len: 0,
                errno: last_errno(),
            }
        } else {
            VmMapResult {
                addr: ptr.addr(),
                len,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Changes page protection for `[addr, addr + len)` via `VirtualProtect`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside committed pages owned by the caller
    /// with no live references violating the new protection.
    pub unsafe fn virtual_protect(addr: usize, len: usize, new_protect: u32) -> VmStatus {
        let mut old_protect: u32 = 0;
        // SAFETY: caller upholds range ownership and protection invariants.
        let ok = unsafe { VirtualProtect(addr as *mut c_void, len, new_protect, &mut old_protect) };
        if ok == 0 {
            VmStatus {
                code: STATUS_ERR,
                errno: last_errno(),
            }
        } else {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Decommits `[addr, addr + len)` via `VirtualFree(..., MEM_DECOMMIT)`.
    ///
    /// # Safety
    ///
    /// `[addr, addr + len)` must lie inside a committed reservation owned by
    /// the caller with no live references into the range.
    pub unsafe fn virtual_decommit(addr: usize, len: usize) -> VmStatus {
        // SAFETY: caller upholds ownership and lifetime invariants.
        let ok = unsafe { VirtualFree(addr as *mut c_void, len, MEM_DECOMMIT) };
        if ok == 0 {
            VmStatus {
                code: STATUS_ERR,
                errno: last_errno(),
            }
        } else {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Releases the entire reservation starting at `addr` via
    /// `VirtualFree(addr, 0, MEM_RELEASE)`.
    ///
    /// # Safety
    ///
    /// `addr` must be the exact base returned by [`virtual_reserve`] with no
    /// live references into the reservation.
    pub unsafe fn virtual_release(addr: usize) -> VmStatus {
        // SAFETY: caller guarantees `addr` is an owned reservation base;
        // `MEM_RELEASE` requires `RELEASE_ALL_SIZE` (0).
        let ok = unsafe { VirtualFree(addr as *mut c_void, RELEASE_ALL_SIZE, MEM_RELEASE) };
        if ok == 0 {
            VmStatus {
                code: STATUS_ERR,
                errno: last_errno(),
            }
        } else {
            VmStatus {
                code: STATUS_OK,
                errno: ZERO_ERRNO,
            }
        }
    }

    /// Queries the virtual memory region containing `addr` via `VirtualQuery`.
    pub fn virtual_query(addr: usize) -> VmQueryResult {
        let mut info = MemoryBasicInfo::default();
        let size = size_of::<MemoryBasicInfo>();
        // SAFETY: `VirtualQuery` inspects metadata without reading target memory.
        let bytes_written = unsafe { VirtualQuery(addr as *const c_void, &mut info, size) };
        let errno = if bytes_written == 0 {
            last_errno()
        } else {
            ZERO_ERRNO
        };
        VmQueryResult {
            info,
            bytes_written,
            errno,
        }
    }
}

#[cfg(windows)]
pub use windows::{
    MEM_COMMIT, MEM_DECOMMIT, MEM_FREE, MEM_RELEASE, MEM_RESERVE, MemoryBasicInfo, PAGE_NOACCESS,
    PAGE_READWRITE, VmQueryResult, virtual_commit, virtual_decommit, virtual_protect,
    virtual_query, virtual_release, virtual_reserve,
};

#[cfg(target_os = "linux")]
/// Path to the Linux per-process virtual memory mappings file.
pub const PROC_SELF_SMAPS_PATH: &str = "/proc/self/smaps";

/// Reads the raw bytes of `/proc/self/smaps`.
///
/// On failure returns the raw OS error code (or [`ZERO_ERRNO`] if unavailable).
#[cfg(target_os = "linux")]
pub fn read_proc_self_smaps() -> Result<Vec<u8>, i32> {
    std::fs::read(PROC_SELF_SMAPS_PATH).map_err(|err| err.raw_os_error().unwrap_or(ZERO_ERRNO))
}

/// C-ABI entry point for [`page_size`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "C" fn vesper_vm_page_size() -> VmPageSize {
    page_size()
}

/// C-ABI entry point for [`mmap_anon_rw`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub extern "C" fn vesper_vm_mmap_anon_rw(len: usize) -> VmMapResult {
    mmap_anon_rw(len)
}

/// C-ABI entry point for [`munmap`].
///
/// # Safety
///
/// Same preconditions as [`munmap`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_munmap(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { munmap(addr, len) }
}

/// C-ABI entry point for [`mprotect_none`].
///
/// # Safety
///
/// Same preconditions as [`mprotect_none`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_mprotect_none(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { mprotect_none(addr, len) }
}

/// C-ABI entry point for [`madvise_dontneed`].
///
/// # Safety
///
/// Same preconditions as [`madvise_dontneed`].
#[cfg(unix)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_madvise_dontneed(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { madvise_dontneed(addr, len) }
}

/// C-ABI entry point for [`madvise_free`].
///
/// # Safety
///
/// Same preconditions as [`madvise_free`].
#[cfg(all(unix, any(target_os = "linux", target_os = "macos")))]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_madvise_free(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { madvise_free(addr, len) }
}

/// C-ABI entry point for [`madvise_hugepage`].
///
/// # Safety
///
/// Same preconditions as [`madvise_hugepage`].
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_madvise_hugepage(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { madvise_hugepage(addr, len) }
}

/// C-ABI buffer-based reader for `/proc/self/smaps`.
///
/// Copies up to `cap` bytes into `dst` (when `dst` is non-null and `cap > 0`).
/// Returns [`STATUS_OK`] if the full file fit in `dst`, [`STATUS_TRUNCATED`] if
/// `cap < total_bytes` (so callers can retry with a buffer of at least
/// `total_bytes`), or [`STATUS_ERR`] with the OS `errno` on read failure.
///
/// # Safety
///
/// When `cap > 0`, `dst` must either be null (to query `total_bytes` without
/// copying) or point to `cap` writable bytes owned by the caller.
#[cfg(target_os = "linux")]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_read_proc_self_smaps(dst: *mut u8, cap: usize) -> VmReadResult {
    match read_proc_self_smaps() {
        Ok(bytes) => {
            let total_bytes = bytes.len();
            let copy_len = if dst.is_null() {
                0
            } else {
                total_bytes.min(cap)
            };
            if copy_len > 0 {
                // SAFETY: caller guarantees `dst` is valid for `cap >= copy_len` writable bytes.
                unsafe {
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), dst, copy_len);
                }
            }
            let code = if copy_len == total_bytes {
                STATUS_OK
            } else {
                STATUS_TRUNCATED
            };
            VmReadResult {
                bytes_read: copy_len,
                total_bytes,
                code,
                errno: ZERO_ERRNO,
            }
        }
        Err(errno) => VmReadResult {
            bytes_read: 0,
            total_bytes: 0,
            code: STATUS_ERR,
            errno,
        },
    }
}

/// C-ABI entry point for [`virtual_reserve`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn vesper_vm_virtual_reserve(len: usize) -> VmMapResult {
    virtual_reserve(len)
}

/// C-ABI entry point for [`virtual_commit`].
///
/// # Safety
///
/// Same preconditions as [`virtual_commit`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_virtual_commit(
    addr: usize,
    len: usize,
    protect: u32,
) -> VmMapResult {
    // SAFETY: forwarded from caller contract.
    unsafe { virtual_commit(addr, len, protect) }
}

/// C-ABI entry point for [`virtual_protect`].
///
/// # Safety
///
/// Same preconditions as [`virtual_protect`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_virtual_protect(
    addr: usize,
    len: usize,
    new_protect: u32,
) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { virtual_protect(addr, len, new_protect) }
}

/// C-ABI entry point for [`virtual_decommit`].
///
/// # Safety
///
/// Same preconditions as [`virtual_decommit`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_virtual_decommit(addr: usize, len: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { virtual_decommit(addr, len) }
}

/// C-ABI entry point for [`virtual_release`].
///
/// # Safety
///
/// Same preconditions as [`virtual_release`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_vm_virtual_release(addr: usize) -> VmStatus {
    // SAFETY: forwarded from caller contract.
    unsafe { virtual_release(addr) }
}

/// C-ABI entry point for [`virtual_query`].
#[cfg(windows)]
#[unsafe(no_mangle)]
pub extern "C" fn vesper_vm_virtual_query(addr: usize) -> VmQueryResult {
    virtual_query(addr)
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    #[test]
    fn unix_page_size_is_valid_power_of_two() {
        let page = super::page_size();
        assert_eq!(page.errno, super::ZERO_ERRNO);
        assert!(page.bytes > 0);
        assert!(page.bytes.is_power_of_two());
    }

    #[cfg(unix)]
    #[test]
    fn unix_vm_lifecycle_map_advise_protect_unmap() {
        const SENTINEL_FIRST: u8 = 0x5A;
        const SENTINEL_SECOND: u8 = 0xA5;
        const PAGE_COUNT: usize = 2;

        let page = super::page_size().bytes;
        let total_len = page * PAGE_COUNT;
        let mapped = super::mmap_anon_rw(total_len);
        assert_eq!(mapped.errno, super::ZERO_ERRNO);
        assert_ne!(mapped.addr, 0);
        assert_eq!(mapped.addr % page, 0);
        assert_eq!(mapped.len, total_len);

        // SAFETY: `mapped.addr..mapped.addr + total_len` is our freshly mapped RW region.
        unsafe {
            let base = mapped.addr as *mut u8;
            base.write_volatile(SENTINEL_FIRST);
            base.add(page).write_volatile(SENTINEL_SECOND);
            assert_eq!(base.read_volatile(), SENTINEL_FIRST);
            assert_eq!(base.add(page).read_volatile(), SENTINEL_SECOND);
        }

        #[cfg(any(target_os = "linux", target_os = "macos"))]
        {
            // SAFETY: first page is owned and has no live borrows.
            let freed = unsafe { super::madvise_free(mapped.addr, page) };
            assert_eq!(freed.code, super::STATUS_OK);
            assert_eq!(freed.errno, super::ZERO_ERRNO);
        }

        // SAFETY: first page is owned and has no live borrows.
        let dropped = unsafe { super::madvise_dontneed(mapped.addr, page) };
        assert_eq!(dropped.code, super::STATUS_OK);
        assert_eq!(dropped.errno, super::ZERO_ERRNO);
        #[cfg(target_os = "linux")]
        // SAFETY: reading back the first page after `MADV_DONTNEED` yields zeroes on Linux.
        assert_eq!(unsafe { (mapped.addr as *const u8).read_volatile() }, 0);

        #[cfg(target_os = "linux")]
        {
            // SAFETY: advisory call over our owned mapping.
            let huge = unsafe { super::madvise_hugepage(mapped.addr, total_len) };
            if huge.code == super::STATUS_OK {
                assert_eq!(huge.errno, super::ZERO_ERRNO);
            } else {
                assert_ne!(huge.errno, super::ZERO_ERRNO);
            }
        }

        // SAFETY: trailing page is page-aligned and owned with no live accesses.
        let guarded = unsafe { super::mprotect_none(mapped.addr + page, page) };
        assert_eq!(guarded.code, super::STATUS_OK);
        assert_eq!(guarded.errno, super::ZERO_ERRNO);

        // SAFETY: unmapping the exact range we mapped above.
        let unmapped = unsafe { super::munmap(mapped.addr, total_len) };
        assert_eq!(unmapped.code, super::STATUS_OK);
        assert_eq!(unmapped.errno, super::ZERO_ERRNO);
    }

    #[cfg(unix)]
    #[test]
    fn unix_invalid_args_capture_errno() {
        let map_res = super::mmap_anon_rw(0);
        assert_eq!(map_res.addr, 0);
        assert_eq!(map_res.len, 0);
        assert_ne!(map_res.errno, super::ZERO_ERRNO);

        // SAFETY: intentionally invalid zero-length unmap to verify error capture.
        let unmap_res = unsafe { super::munmap(0, 0) };
        assert_ne!(unmap_res.code, super::STATUS_OK);
        assert_ne!(unmap_res.errno, super::ZERO_ERRNO);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_read_proc_self_smaps_returns_nonempty_bytes() {
        let bytes = super::read_proc_self_smaps().expect("reading /proc/self/smaps succeeds");
        assert!(!bytes.is_empty());
        assert!(
            bytes
                .windows(b"AnonHugePages:".len())
                .any(|w| w == b"AnonHugePages:")
        );
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn linux_c_abi_entry_points_round_trip() {
        const SMALL_CAP: usize = 16;
        const EXTRA_SLACK: usize = 65536;

        let page = super::vesper_vm_page_size();
        assert_eq!(page.errno, super::ZERO_ERRNO);
        assert!(page.bytes > 0);

        let mapped = super::vesper_vm_mmap_anon_rw(page.bytes);
        assert_eq!(mapped.errno, super::ZERO_ERRNO);
        assert_ne!(mapped.addr, 0);
        // SAFETY: unmapping the exact page mapped via `vesper_vm_mmap_anon_rw`.
        let unmapped = unsafe { super::vesper_vm_munmap(mapped.addr, page.bytes) };
        assert_eq!(unmapped.code, super::STATUS_OK);

        // SAFETY: null destination queries total byte length without writing.
        let probed = unsafe { super::vesper_vm_read_proc_self_smaps(std::ptr::null_mut(), 0) };
        assert_eq!(probed.code, super::STATUS_TRUNCATED);
        assert_eq!(probed.bytes_read, 0);
        assert!(probed.total_bytes > SMALL_CAP);

        let mut small = [0u8; SMALL_CAP];
        // SAFETY: `small` provides `SMALL_CAP` writable bytes.
        let trunc = unsafe { super::vesper_vm_read_proc_self_smaps(small.as_mut_ptr(), SMALL_CAP) };
        assert_eq!(trunc.code, super::STATUS_TRUNCATED);
        assert_eq!(trunc.bytes_read, SMALL_CAP);
        assert!(trunc.total_bytes > SMALL_CAP);

        let mut full = vec![0u8; probed.total_bytes + EXTRA_SLACK];
        // SAFETY: `full` provides `full.len()` writable bytes.
        let ok = unsafe { super::vesper_vm_read_proc_self_smaps(full.as_mut_ptr(), full.len()) };
        assert_eq!(ok.code, super::STATUS_OK);
        assert_eq!(ok.errno, super::ZERO_ERRNO);
        assert_eq!(ok.bytes_read, ok.total_bytes);
        assert!(
            full[..ok.bytes_read]
                .windows(b"AnonHugePages:".len())
                .any(|w| w == b"AnonHugePages:")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_vm_lifecycle_and_invalid_reserve() {
        const PAGE_BYTES: usize = 4096;
        const RESERVE_BYTES: usize = 2 * 64 * 1024;
        const GUARD_SENTINEL: u8 = 0x42;

        let invalid = super::virtual_reserve(0);
        assert_eq!(invalid.addr, 0);
        assert_ne!(invalid.errno, super::ZERO_ERRNO);

        let reserved = super::virtual_reserve(RESERVE_BYTES);
        assert_eq!(reserved.errno, super::ZERO_ERRNO);
        assert_ne!(reserved.addr, 0);

        let q_reserved = super::virtual_query(reserved.addr);
        assert_eq!(q_reserved.errno, super::ZERO_ERRNO);
        assert_eq!(
            q_reserved.bytes_written,
            size_of::<super::MemoryBasicInfo>()
        );
        assert_eq!(q_reserved.info.state, super::MEM_RESERVE);

        // SAFETY: `[reserved.addr, reserved.addr + PAGE_BYTES)` lies inside our reservation.
        let committed =
            unsafe { super::virtual_commit(reserved.addr, PAGE_BYTES, super::PAGE_READWRITE) };
        assert_eq!(committed.errno, super::ZERO_ERRNO);
        // SAFETY: freshly committed read/write page.
        unsafe {
            let ptr = reserved.addr as *mut u8;
            ptr.write_volatile(GUARD_SENTINEL);
            assert_eq!(ptr.read_volatile(), GUARD_SENTINEL);
        }

        // SAFETY: marking committed page inaccessible with no live borrows.
        let protected =
            unsafe { super::virtual_protect(reserved.addr, PAGE_BYTES, super::PAGE_NOACCESS) };
        assert_eq!(protected.code, super::STATUS_OK);
        assert_eq!(protected.errno, super::ZERO_ERRNO);

        // SAFETY: decommitting committed page inside our reservation.
        let decommitted = unsafe { super::virtual_decommit(reserved.addr, PAGE_BYTES) };
        assert_eq!(decommitted.code, super::STATUS_OK);
        assert_eq!(decommitted.errno, super::ZERO_ERRNO);

        let q_decommitted = super::virtual_query(reserved.addr);
        assert_eq!(q_decommitted.errno, super::ZERO_ERRNO);
        assert_eq!(q_decommitted.info.state, super::MEM_RESERVE);

        // SAFETY: releasing the exact reservation base.
        let released = unsafe { super::virtual_release(reserved.addr) };
        assert_eq!(released.code, super::STATUS_OK);
        assert_eq!(released.errno, super::ZERO_ERRNO);
    }
}
