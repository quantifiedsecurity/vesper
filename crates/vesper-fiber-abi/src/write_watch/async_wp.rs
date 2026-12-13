//! Linux 6.7+ asynchronous write protection. The kernel resolves faults
//! without a service thread. Read the written ranges while all writers
//! are quiescent, then re-arm in one operation after a successful scan.
use super::TrackedRegion;
use linux_raw_sys::general as sys;
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, FromRawFd, OwnedFd},
};

const WP_MODE: u64 = 1;
const SCAN_NR: u32 = 16;
const SCAN_BATCH: usize = 64;
const REQUIRED: u64 = (sys::UFFD_FEATURE_WP_UNPOPULATED | sys::UFFD_FEATURE_WP_ASYNC) as u64;
const WRITTEN: u64 = sys::PAGE_IS_WRITTEN as u64;
const PAGEMAP: &str = "/proc/self/pagemap";

pub(super) struct Watch {
    fd: OwnedFd,
    map: File,
    range: sys::uffdio_range,
    page: usize,
}

impl Watch {
    pub(super) fn new(region: &TrackedRegion) -> io::Result<Self> {
        Self::register(region.base as u64, region.len as u64, region.page)
    }

    /// Register `len` bytes at `start`, both multiples of `page`. The
    /// caller keeps the range mapped while it needs the dirty set; WP_ASYNC
    /// never blocks a writer, so the registration cannot stall the owner.
    pub(super) fn register(start: u64, len: u64, page: usize) -> io::Result<Self> {
        let flags = libc::O_CLOEXEC | libc::O_NONBLOCK | sys::UFFD_USER_MODE_ONLY as i32;
        // SAFETY: no pointers. Successful syscall returns a fresh fd.
        let fd = unsafe { libc::syscall(libc::SYS_userfaultfd, flags) };
        if fd < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: this is the sole owner of the new descriptor.
        let fd = unsafe { OwnedFd::from_raw_fd(fd as i32) };
        let mut api = sys::uffdio_api {
            api: sys::UFFD_API.into(),
            features: REQUIRED,
            ioctls: 0,
        };
        let negotiate = libc::_IOWR::<sys::uffdio_api>(sys::UFFDIO, sys::_UFFDIO_API);
        // SAFETY: ioctl argument matches the kernel layout.
        if unsafe { libc::ioctl(fd.as_raw_fd(), negotiate, &mut api) } < 0 {
            return Err(io::Error::last_os_error());
        }
        if api.features & REQUIRED != REQUIRED {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "missing asynchronous userfaultfd WP",
            ));
        }
        let range = sys::uffdio_range { start, len };
        let mut reg = sys::uffdio_register {
            range,
            mode: sys::UFFDIO_REGISTER_MODE_WP.into(),
            ioctls: 0,
        };
        let register = libc::_IOWR::<sys::uffdio_register>(sys::UFFDIO, sys::_UFFDIO_REGISTER);
        // SAFETY: the kernel validates the page-aligned range against the
        // live mappings. Only write-protection events are requested, and in
        // WP_ASYNC mode the kernel resolves them without a reader.
        if unsafe { libc::ioctl(fd.as_raw_fd(), register, &mut reg) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            fd,
            map: File::open(PAGEMAP)?,
            range,
            page,
        })
    }

    pub(super) fn protect(&self, on: bool) -> io::Result<()> {
        let mut arg = sys::uffdio_writeprotect {
            range: self.range,
            mode: if on { WP_MODE } else { 0 },
        };
        let cmd = libc::_IOWR::<sys::uffdio_writeprotect>(sys::UFFDIO, sys::_UFFDIO_WRITEPROTECT);
        // SAFETY: the registered range and ioctl structure are both live.
        if unsafe { libc::ioctl(self.fd.as_raw_fd(), cmd, &mut arg) } < 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    pub(super) fn collect(&self, rearm: bool) -> io::Result<Vec<usize>> {
        let mut ranges = [sys::page_region {
            start: 0,
            end: 0,
            categories: 0,
        }; SCAN_BATCH];
        let end = self.range.start + self.range.len;
        let mut start = self.range.start;
        let mut dirty = vec![];
        while start < end {
            let mut scan = sys::pm_scan_arg {
                size: size_of::<sys::pm_scan_arg>() as u64,
                flags: sys::PM_SCAN_CHECK_WPASYNC.into(),
                start,
                end,
                walk_end: 0,
                vec: ranges.as_mut_ptr() as u64,
                vec_len: SCAN_BATCH as u64,
                max_pages: 0,
                category_inverted: 0,
                category_mask: WRITTEN,
                category_anyof_mask: 0,
                return_mask: WRITTEN,
            };
            let cmd = libc::_IOWR::<sys::pm_scan_arg>(sys::PROCFS_IOCTL_MAGIC as u32, SCAN_NR);
            // SAFETY: the ioctl writes at most vec_len records, with no
            // references to them outstanding. It never touches page data.
            let n = unsafe { libc::ioctl(self.map.as_raw_fd(), cmd, &mut scan) };
            if n < 0 {
                return Err(io::Error::last_os_error());
            }
            if scan.walk_end <= start || scan.walk_end > end || n as usize > SCAN_BATCH {
                return Err(io::Error::other("invalid PAGEMAP_SCAN progress"));
            }
            for range in &ranges[..n as usize] {
                if range.start < start || range.end > scan.walk_end || range.end <= range.start {
                    return Err(io::Error::other("invalid PAGEMAP_SCAN range"));
                }
                let index = |address| (address - self.range.start) as usize / self.page;
                dirty.extend(index(range.start)..index(range.end));
            }
            start = scan.walk_end;
        }
        self.protect(rearm)?;
        Ok(dirty)
    }
}
