//! The crate's only unsafe code: userfaultfd and KVM ioctls on Linux.
//!
//! The userfaultfd ABI (structures and ioctl numbers) is the stable Linux UAPI
//! from `<linux/userfaultfd.h>`, declared here because the `userfaultfd` crate's
//! `-sys` crate runs bindgen against kernel headers at build time, which the
//! hermetic Bazel build cannot do. The numbers use the generic `_IOC` encoding
//! shared by x86_64 and AArch64; this module is built only there. KVM goes
//! through `kvm-ioctls` by default, or the Vesper host ABI with `vesper-port`.
//! Every unsafe block states its invariant.
#![allow(unsafe_code)]

#[cfg(all(any(feature = "uffd", feature = "kvm"), feature = "vesper-port", target_arch = "x86_64"))]
#[rustfmt::skip]
#[allow(unsafe_code, missing_docs)]
#[path = "../port/kvm_binding.rs"]
mod host_binding;

// The Vesper host object uses libatomic for byte loads and stores on
// mappings concurrently accessed by the fault server and touchers.
#[cfg(all(
    any(feature = "uffd", feature = "kvm"),
    feature = "vesper-port",
    target_arch = "x86_64"
))]
#[link(name = "atomic")]
unsafe extern "C" {}

#[cfg(all(feature = "uffd", feature = "vesper-port", target_arch = "x86_64"))]
#[path = "port/uffd.rs"]
mod uffd_port;

#[cfg(feature = "uffd")]
pub use uffd::*;
#[cfg(feature = "uffd")]
mod uffd {
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    use crate::host::Unavailable;
    use crate::host::{UffdError, UffdRoute, UffdStats};
    use crate::hotset::{HotSet, PREFETCH_BATCH_PAGES};
    use crate::page_source::PageSource;
    use crate::{Error, PAGE_BYTES};
    use std::marker::PhantomData;
    use std::os::fd::{AsRawFd, FromRawFd, OwnedFd, RawFd};
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    use std::os::unix::fs::FileExt;
    use std::sync::Arc;
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    use std::sync::atomic::AtomicU8;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    const UFFD_FEATURE_MINOR_HUGETLBFS: u64 = 1 << 9;
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    const UFFD_FEATURE_MINOR_SHMEM: u64 = 1 << 10;
    /// One 2 MiB huge page.
    pub const HUGE_PAGE_BYTES: usize = 2 << 20;
    /// 4 KiB pages per 2 MiB huge page.
    pub const PAGES_PER_HUGE_PAGE: usize = HUGE_PAGE_BYTES / PAGE_BYTES;
    /// `/proc/self/pagemap`: one LE u64 per virtual page, the frame number in
    /// bits 0..55 and "present" in bit 63.
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    const PAGEMAP_ENTRY_BYTES: u64 = size_of::<u64>() as u64;
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    const PAGEMAP_PFN_MASK: u64 = (1 << 55) - 1;
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    const PAGEMAP_PRESENT_BIT: u32 = 63;
    /// Every seal a shared snapshot memfd carries.
    pub const SNAPSHOT_SEALS: u32 =
        (libc::F_SEAL_SEAL | libc::F_SEAL_SHRINK | libc::F_SEAL_GROW | libc::F_SEAL_WRITE) as u32;
    /// 1 GiB per lazily restored region.
    pub const MAX_LAZY_PAGES: usize = 1 << 18;

    fn errno() -> i32 {
        std::io::Error::last_os_error().raw_os_error().unwrap_or(0)
    }

    fn adopt(fd: libc::c_long) -> Result<OwnedFd, i32> {
        if fd < 0 {
            return Err(errno());
        }
        let fd = RawFd::try_from(fd).map_err(|_| libc::EBADF)?;
        // SAFETY: the kernel just returned this new descriptor; we own it.
        Ok(unsafe { OwnedFd::from_raw_fd(fd) })
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::{read_fault, wait_faults};
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_uffd::{continue_range, copy_range, register_range, unregister_range, wake_range};

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::{
        continue_range, copy_range, register_range, unregister_range, wake_range, zero_page,
    };
    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    pub use super::uffd_port::{free_huge_pages, probe_userfaultfd};
    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    fn open_ready(features: u64) -> Result<(OwnedFd, UffdRoute), UffdError> {
        let (fd, route) = super::uffd_port::open_ready(features)?;
        let file = adopt(libc::c_long::from(fd)).map_err(|errno| UffdError::Os {
            op: "userfaultfd",
            errno,
        })?;
        Ok((file, route))
    }

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_uffd::open_ready;
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    pub use rust_uffd::{free_huge_pages, probe_userfaultfd};
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    mod rust_uffd {
        use super::{
            AsRawFd, OwnedFd, PAGE_BYTES, RawFd, SNAPSHOT_SEALS, UFFD_FEATURE_MINOR_HUGETLBFS,
            UffdError, UffdRoute, Unavailable, adopt, errno,
        };
        use crate::host::UffdProbe;
        const UFFD_EVENT_PAGEFAULT: u8 = 0x12;
        const UFFD_PAGEFAULT_FLAG_MINOR: u64 = 1 << 2;
        /// `struct uffd_msg`: 8-byte header, then `pagefault.flags`,
        /// `pagefault.address` and the thread-id union.
        #[repr(C)]
        struct UffdMsg {
            event: u8,
            reserved1: u8,
            reserved2: u16,
            reserved3: u32,
            arg: [u64; 3],
        }
        const UFFD_MSG_BYTES: usize = size_of::<UffdMsg>();
        const _: () = assert!(std::mem::size_of::<UffdMsg>() == 32);

        pub(super) fn wait_faults(fd: RawFd, stop_fd: RawFd) -> Result<(bool, bool), UffdError> {
            loop {
                let mut fds = [
                    libc::pollfd {
                        fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                    libc::pollfd {
                        fd: stop_fd,
                        events: libc::POLLIN,
                        revents: 0,
                    },
                ];
                // `ppoll` rather than `poll`: the VMM seccomp profile allows
                // only `ppoll` (x86_64 glibc `poll` issues syscall 7).
                // SAFETY: `fds` is a live array of two pollfd records; a null
                // timeout and signal mask mean block indefinitely, unchanged mask.
                let n = unsafe {
                    libc::ppoll(
                        fds.as_mut_ptr(),
                        fds.len() as libc::nfds_t,
                        std::ptr::null(),
                        std::ptr::null(),
                    )
                };
                if n < 0 {
                    let e = errno();
                    if e == libc::EINTR {
                        continue;
                    }
                    return Err(UffdError::Os {
                        op: "ppoll",
                        errno: e,
                    });
                }
                return Ok((fds[0].revents != 0, fds[1].revents != 0));
            }
        }

        pub(super) fn read_fault(fd: RawFd, minor: bool) -> Result<Option<u64>, UffdError> {
            let mut msg = UffdMsg {
                event: 0,
                reserved1: 0,
                reserved2: 0,
                reserved3: 0,
                arg: [0; 3],
            };
            // SAFETY: reads at most 32 bytes into the live 32-byte `msg`.
            let n = unsafe { libc::read(fd, (&raw mut msg).cast(), UFFD_MSG_BYTES) };
            if n < 0 {
                let e = errno();
                if e == libc::EAGAIN || e == libc::EINTR {
                    return Ok(None);
                }
                return Err(UffdError::Os {
                    op: "read(userfaultfd)",
                    errno: e,
                });
            }
            if n != UFFD_MSG_BYTES as isize {
                return Err(UffdError::Os {
                    op: "short read(userfaultfd)",
                    errno: 0,
                });
            }
            if msg.event != UFFD_EVENT_PAGEFAULT {
                return Err(UffdError::UnexpectedEvent(msg.event));
            }
            // A MINOR region reports only minor faults and vice versa.
            if (msg.arg[0] & UFFD_PAGEFAULT_FLAG_MINOR != 0) != minor {
                return Err(UffdError::UnexpectedEvent(msg.event));
            }
            Ok(Some(msg.arg[1]))
        }

        pub(super) fn allocate_snapshot(len: u64, huge: bool) -> Result<std::fs::File, UffdError> {
            let huge_err = |op: &'static str, errno: i32| {
                UffdError::Unavailable(Unavailable::HugePages {
                    op,
                    errno,
                    free: free_huge_pages(),
                })
            };
            let flags = libc::MFD_CLOEXEC
                | libc::MFD_ALLOW_SEALING
                | if huge {
                    libc::MFD_HUGETLB | libc::MFD_HUGE_2MB
                } else {
                    0
                };
            // SAFETY: a valid NUL-terminated name; returns a new fd or -1.
            let fd = adopt(libc::c_long::from(unsafe {
                libc::memfd_create(c"vesper-aether-snapshot".as_ptr(), flags)
            }))
            .map_err(|errno| {
                if huge {
                    huge_err("memfd_create(MFD_HUGETLB)", errno)
                } else {
                    UffdError::Os {
                        op: "memfd_create",
                        errno,
                    }
                }
            })?;
            let file = std::fs::File::from(fd);
            file.set_len(len).map_err(|e| UffdError::Os {
                op: "ftruncate(memfd)",
                errno: e.raw_os_error().unwrap_or(0),
            })?;
            // Allocate every page so that each one is in the page cache and a
            // first touch is a minor fault (holes would fault in silently).
            // SAFETY: fallocate on our memfd over its own length.
            if unsafe { libc::fallocate(file.as_raw_fd(), 0, 0, len as libc::off_t) } < 0 {
                let e = errno();
                return Err(if huge {
                    huge_err("fallocate(hugetlb memfd)", e)
                } else {
                    UffdError::Os {
                        op: "fallocate(memfd)",
                        errno: e,
                    }
                });
            }
            Ok(file)
        }

        pub(super) fn snapshot_write_page(
            file: &std::fs::File,
            index: usize,
            page: &[u8; PAGE_BYTES],
        ) -> Result<(), UffdError> {
            use std::os::unix::fs::FileExt;
            file.write_all_at(page, (index * PAGE_BYTES) as u64)
                .map_err(|e| UffdError::Os {
                    op: "pwrite(memfd)",
                    errno: e.raw_os_error().unwrap_or(0),
                })
        }

        pub(super) fn snapshot_read_page(
            file: &std::fs::File,
            index: usize,
            page: &mut [u8; PAGE_BYTES],
        ) -> Result<(), UffdError> {
            use std::os::unix::fs::FileExt;
            file.read_exact_at(page, (index * PAGE_BYTES) as u64)
                .map_err(|e| UffdError::Os {
                    op: "pread(memfd)",
                    errno: e.raw_os_error().unwrap_or(0),
                })
        }

        pub(super) fn seal_snapshot(fd: RawFd) -> Result<u32, UffdError> {
            // SAFETY: F_ADD_SEALS on our memfd with a constant seal set.
            if unsafe { libc::fcntl(fd, libc::F_ADD_SEALS, SNAPSHOT_SEALS as libc::c_int) } < 0 {
                return Err(UffdError::Os {
                    op: "F_ADD_SEALS",
                    errno: errno(),
                });
            }
            let seals = snapshot_seals(fd)?;
            if seals & SNAPSHOT_SEALS != SNAPSHOT_SEALS {
                return Err(UffdError::Os {
                    op: "F_GET_SEALS",
                    errno: 0,
                });
            }
            Ok(seals)
        }

        pub(super) fn snapshot_seals(fd: RawFd) -> Result<u32, UffdError> {
            // SAFETY: F_GET_SEALS on our memfd takes no argument.
            let r = unsafe { libc::fcntl(fd, libc::F_GET_SEALS) };
            if r < 0 {
                return Err(UffdError::Os {
                    op: "F_GET_SEALS",
                    errno: errno(),
                });
            }
            Ok(r as u32)
        }

        const UFFDIO_REGISTER: u64 = 0xC020_AA00;
        const UFFDIO_UNREGISTER: u64 = 0x8010_AA01;
        const UFFDIO_WAKE: u64 = crate::seccomp::ioctl::UFFDIO_WAKE as u64;
        const UFFDIO_COPY: u64 = crate::seccomp::ioctl::UFFDIO_COPY as u64;
        const UFFDIO_ZEROPAGE: u64 = crate::seccomp::ioctl::UFFDIO_ZEROPAGE as u64;
        const UFFDIO_CONTINUE: u64 = crate::seccomp::ioctl::UFFDIO_CONTINUE as u64;
        const UFFDIO_REGISTER_MODE_MISSING: u64 = 1;
        const UFFDIO_REGISTER_MODE_MINOR: u64 = 1 << 2;
        const BIT_WAKE: u64 = 1 << 0x02;
        const BIT_COPY: u64 = 1 << 0x03;
        const BIT_ZEROPAGE: u64 = 1 << 0x04;
        const BIT_CONTINUE: u64 = 1 << 0x07;
        #[repr(C)]
        struct UffdioRange {
            start: u64,
            len: u64,
        }
        #[repr(C)]
        struct UffdioRegister {
            range: UffdioRange,
            mode: u64,
            ioctls: u64,
        }
        #[repr(C)]
        struct UffdioCopy {
            dst: u64,
            src: u64,
            len: u64,
            mode: u64,
            copy: i64,
        }
        #[repr(C)]
        struct UffdioZeropage {
            range: UffdioRange,
            mode: u64,
            zeropage: i64,
        }
        #[repr(C)]
        struct UffdioContinue {
            range: UffdioRange,
            mode: u64,
            mapped: i64,
        }
        const _: () = assert!(std::mem::size_of::<UffdioRegister>() == 32);
        const _: () = assert!(std::mem::size_of::<UffdioCopy>() == 40);
        const _: () = assert!(std::mem::size_of::<UffdioZeropage>() == 32);
        const _: () = assert!(std::mem::size_of::<UffdioContinue>() == 32);
        /// # Safety
        /// `arg` must point to a live, writable value of the structure that
        /// `request` names, for the duration of the call.
        unsafe fn ioctl_ptr<T>(fd: RawFd, request: u64, arg: *mut T) -> Result<(), i32> {
            // SAFETY: forwarded caller contract; the kernel reads/writes *arg only.
            let r = unsafe { libc::ioctl(fd, request as _, arg) };
            if r < 0 { Err(errno()) } else { Ok(()) }
        }

        pub(super) fn register_range(
            fd: RawFd,
            start: u64,
            len: u64,
            minor: bool,
        ) -> Result<bool, i32> {
            let (mode, need) = if minor {
                (UFFDIO_REGISTER_MODE_MINOR, BIT_WAKE | BIT_CONTINUE)
            } else {
                (
                    UFFDIO_REGISTER_MODE_MISSING,
                    BIT_WAKE | BIT_COPY | BIT_ZEROPAGE,
                )
            };
            let mut reg = UffdioRegister {
                range: UffdioRange { start, len },
                mode,
                ioctls: 0,
            };
            // SAFETY: a live uffdio_register over the owned mapping.
            unsafe { ioctl_ptr(fd, UFFDIO_REGISTER, &mut reg) }?;
            Ok(reg.ioctls & need == need)
        }

        pub(super) fn copy_range(fd: RawFd, dst: u64, bytes: &[u8]) -> Result<(), i32> {
            let mut c = UffdioCopy {
                dst,
                src: bytes.as_ptr() as u64,
                len: bytes.len() as u64,
                mode: 0,
                copy: 0,
            };
            // SAFETY: the slice lives through the call and describes the
            // full source range. The destination is in our registration.
            unsafe { ioctl_ptr(fd, UFFDIO_COPY, &mut c) }
        }

        pub(super) fn zero_page(fd: RawFd, start: u64) -> Result<(), i32> {
            let mut z = UffdioZeropage {
                range: UffdioRange {
                    start,
                    len: PAGE_BYTES as u64,
                },
                mode: 0,
                zeropage: 0,
            };
            // SAFETY: live uffdio_zeropage over one page of the region.
            unsafe { ioctl_ptr(fd, UFFDIO_ZEROPAGE, &mut z) }
        }

        pub(super) fn continue_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
            let mut c = UffdioContinue {
                range: UffdioRange { start, len },
                mode: 0,
                mapped: 0,
            };
            // SAFETY: live uffdio_continue over pages of a MINOR-registered
            // mapping we own; the kernel maps existing page-cache pages only.
            unsafe { ioctl_ptr(fd, UFFDIO_CONTINUE, &mut c) }
        }

        pub(super) fn wake_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
            let mut range = UffdioRange { start, len };
            // SAFETY: a live uffdio_range over pages of our registration.
            unsafe { ioctl_ptr(fd, UFFDIO_WAKE, &mut range) }
        }

        pub(super) fn unregister_range(fd: RawFd, start: u64, len: u64) -> Result<(), i32> {
            let mut range = UffdioRange { start, len };
            // SAFETY: a live uffdio_range over our complete mapping.
            unsafe { ioctl_ptr(fd, UFFDIO_UNREGISTER, &mut range) }
        }

        const UFFD_API: u64 = 0xAA;
        const UFFDIO_API: u64 = 0xC018_AA3F;
        const USERFAULTFD_IOC_NEW: u64 = 0xAA00;
        const UFFD_USER_MODE_ONLY: libc::c_int = 1;
        const BIT_REGISTER: u64 = 1 << 0x00;
        const BIT_UNREGISTER: u64 = 1 << 0x01;
        const CAP_SYS_PTRACE: u32 = 19;

        #[repr(C)]
        struct UffdioApi {
            api: u64,
            features: u64,
            ioctls: u64,
        }
        const _: () = assert!(std::mem::size_of::<UffdioApi>() == 24);

        fn open_uffd() -> Result<(OwnedFd, UffdRoute), i32> {
            let flags = libc::O_CLOEXEC | libc::O_NONBLOCK;
            // SAFETY: userfaultfd(2) takes one int and returns a descriptor or -1.
            let first = adopt(unsafe { libc::syscall(libc::SYS_userfaultfd, flags) });
            let first_err = match first {
                Ok(fd) => return Ok((fd, UffdRoute::Syscall)),
                Err(e) => e,
            };
            // SAFETY: as above, with UFFD_USER_MODE_ONLY (Linux 5.11+).
            let umo =
                adopt(unsafe { libc::syscall(libc::SYS_userfaultfd, flags | UFFD_USER_MODE_ONLY) });
            if let Ok(fd) = umo {
                return Ok((fd, UffdRoute::SyscallUserModeOnly));
            }
            // SAFETY: a valid NUL-terminated path; open returns a descriptor or -1.
            let dev = adopt(libc::c_long::from(unsafe {
                libc::open(c"/dev/userfaultfd".as_ptr(), libc::O_RDWR | libc::O_CLOEXEC)
            }));
            if let Ok(dev) = dev {
                // SAFETY: USERFAULTFD_IOC_NEW takes the flags as a plain int.
                let fd = unsafe { libc::ioctl(dev.as_raw_fd(), USERFAULTFD_IOC_NEW as _, flags) };
                if let Ok(fd) = adopt(libc::c_long::from(fd)) {
                    return Ok((fd, UffdRoute::DevNode));
                }
            }
            Err(first_err)
        }

        /// `UFFDIO_API` with `features` requested. A kernel without one of them
        /// answers `EINVAL`, reported as the missing feature.
        fn handshake(fd: RawFd, features: u64) -> Result<(), Unavailable> {
            let name = if features & UFFD_FEATURE_MINOR_HUGETLBFS != 0 {
                "UFFD_FEATURE_MINOR_HUGETLBFS"
            } else {
                "UFFD_FEATURE_MINOR_SHMEM"
            };
            let mut api = UffdioApi {
                api: UFFD_API,
                features,
                ioctls: 0,
            };
            // SAFETY: `api` is a live uffdio_api for the call.
            unsafe { ioctl_ptr(fd, UFFDIO_API, &mut api) }.map_err(|errno| {
                if errno == libc::EINVAL && features != 0 {
                    Unavailable::MissingFeature(name)
                } else {
                    Unavailable::KernelRefused {
                        op: "UFFDIO_API",
                        errno,
                    }
                }
            })?;
            if api.ioctls & (BIT_REGISTER | BIT_UNREGISTER) != (BIT_REGISTER | BIT_UNREGISTER) {
                return Err(Unavailable::MissingFeature("UFFDIO_REGISTER"));
            }
            if api.features & features != features {
                return Err(Unavailable::MissingFeature(name));
            }
            Ok(())
        }

        fn cap_sys_ptrace() -> bool {
            let Ok(status) = std::fs::read_to_string("/proc/self/status") else {
                return false;
            };
            status
                .lines()
                .find_map(|l| l.strip_prefix("CapEff:"))
                .and_then(|v| u64::from_str_radix(v.trim(), 16).ok())
                .is_some_and(|caps| caps & (1 << CAP_SYS_PTRACE) != 0)
        }

        /// Reads the sysctl and capability, then actually opens a descriptor and
        /// runs the API handshake; `route` is `Ok` only if both succeeded.
        pub fn probe_userfaultfd() -> UffdProbe {
            let unprivileged_userfaultfd =
                std::fs::read_to_string("/proc/sys/vm/unprivileged_userfaultfd")
                    .ok()
                    .and_then(|s| s.trim().parse().ok());
            let cap_sys_ptrace = cap_sys_ptrace();
            let route = match open_uffd() {
                Ok((fd, route)) => handshake(fd.as_raw_fd(), 0).map(|()| route),
                Err(errno) if errno == libc::ENOSYS => {
                    Err(Unavailable::MissingFeature("userfaultfd(2)"))
                }
                Err(errno) => Err(Unavailable::UserfaultfdDenied {
                    unprivileged_userfaultfd,
                    cap_sys_ptrace,
                    errno,
                }),
            };
            UffdProbe {
                unprivileged_userfaultfd,
                cap_sys_ptrace,
                route,
            }
        }

        /// Opens a descriptor and handshakes with `features`.
        pub(super) fn open_ready(features: u64) -> Result<(OwnedFd, UffdRoute), UffdError> {
            let probe = probe_userfaultfd();
            probe.route?;
            let (fd, route) = open_uffd().map_err(|errno| {
                UffdError::Unavailable(Unavailable::UserfaultfdDenied {
                    unprivileged_userfaultfd: probe.unprivileged_userfaultfd,
                    cap_sys_ptrace: probe.cap_sys_ptrace,
                    errno,
                })
            })?;
            handshake(fd.as_raw_fd(), features)?;
            Ok((fd, route))
        }

        /// Free 2 MiB pages in the host pool (`HugePages_Free`), if readable.
        pub fn free_huge_pages() -> Option<u64> {
            let info = std::fs::read_to_string("/proc/meminfo").ok()?;
            info.lines()
                .find_map(|l| l.strip_prefix("HugePages_Free:"))
                .and_then(|v| v.trim().parse().ok())
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn live_uffd_probes_and_descriptors_match() {
        assert_eq!(probe_userfaultfd(), rust_uffd::probe_userfaultfd());
        let before = rust_uffd::free_huge_pages();
        let reported = free_huge_pages();
        // A running VM may change the shared host pool between reads.
        if before == rust_uffd::free_huge_pages() {
            assert_eq!(reported, before);
        }
        for features in [0, UFFD_FEATURE_MINOR_SHMEM, UFFD_FEATURE_MINOR_HUGETLBFS] {
            assert_eq!(
                open_ready(features).map(|(_, route)| route),
                rust_uffd::open_ready(features).map(|(_, route)| route)
            );
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn uffd_range_errors_match_on_closed_descriptor() {
        let bytes = [0u8; PAGE_BYTES];
        let length = PAGE_BYTES as u64;
        let fd = -1;
        let start = length;
        for minor in [false, true] {
            assert_eq!(
                register_range(fd, start, length, minor),
                rust_uffd::register_range(fd, start, length, minor)
            );
        }
        assert_eq!(
            copy_range(fd, start, &bytes),
            rust_uffd::copy_range(fd, start, &bytes)
        );
        assert_eq!(zero_page(fd, start), rust_uffd::zero_page(fd, start));
        assert_eq!(
            continue_range(fd, start, length),
            rust_uffd::continue_range(fd, start, length)
        );
        assert_eq!(
            wake_range(fd, start, length),
            rust_uffd::wake_range(fd, start, length)
        );
        assert_eq!(
            unregister_range(fd, start, length),
            rust_uffd::unregister_range(fd, start, length)
        );
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn uffd_events_and_stop_notifications_match() {
        use std::os::unix::net::UnixDatagram;
        let (fault, writer) = UnixDatagram::pair().unwrap();
        let (stop, signal) = UnixDatagram::pair().unwrap();
        fault.set_nonblocking(true).unwrap();
        let fd = fault.as_raw_fd();
        let stop_fd = stop.as_raw_fd();
        assert_eq!(read_fault(fd, true), rust_uffd::read_fault(fd, true));
        assert_eq!(read_fault(-1, false), rust_uffd::read_fault(-1, false));

        // Paired datagrams present identical records to both implementations.
        // Keep the second descriptor readable to test simultaneous signals.
        signal.send(&[1]).unwrap();
        assert_eq!(
            wait_faults(fd, stop_fd),
            rust_uffd::wait_faults(fd, stop_fd)
        );
        let mut msg = [0u8; 32];
        msg[0] = 0x12;
        msg[8] = 4;
        msg[16..24].copy_from_slice(&0x1234_5678_9876_5432u64.to_le_bytes());
        let check = |bytes: &[u8], minor: bool| {
            writer.send(bytes).unwrap();
            writer.send(bytes).unwrap();
            assert_eq!(
                wait_faults(fd, stop_fd),
                rust_uffd::wait_faults(fd, stop_fd)
            );
            assert_eq!(read_fault(fd, minor), rust_uffd::read_fault(fd, minor));
        };
        check(&msg, true);
        check(&msg, false);
        check(&msg[..msg.len() - 1], true);
        msg[8] = 0;
        check(&msg, false);
        msg[0] = 0xff;
        check(&msg, false);
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::Mapping;
    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::mmap;
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    #[derive(Clone, Copy)]
    enum Mapping {
        LazyAnonymous,
        SharedWriter,
        PrivateCopy,
        LazyCopy,
    }
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_mmap as mmap;

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_mmap(len: usize, kind: Mapping, fd: RawFd) -> Result<usize, UffdError> {
        let flags = match kind {
            Mapping::LazyAnonymous => libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
            Mapping::SharedWriter => libc::MAP_SHARED,
            Mapping::PrivateCopy => libc::MAP_PRIVATE,
            Mapping::LazyCopy => libc::MAP_PRIVATE | libc::MAP_NORESERVE,
        };
        // SAFETY: a fresh mapping at a kernel-chosen address; no existing
        // memory is affected. `fd` is -1 or a live descriptor we hold.
        let base = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                fd,
                0,
            )
        };
        if base == libc::MAP_FAILED {
            return Err(UffdError::Os {
                op: "mmap",
                errno: errno(),
            });
        }
        Ok(base as usize)
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn guest_mapping_refusals_match() {
        for kind in [
            Mapping::SharedWriter,
            Mapping::PrivateCopy,
            Mapping::LazyCopy,
        ] {
            assert_eq!(
                mmap(PAGE_BYTES, kind, -1).unwrap_err(),
                rust_mmap(PAGE_BYTES, kind, -1).unwrap_err(),
            );
        }
        assert_eq!(
            mmap(0, Mapping::LazyAnonymous, -1).unwrap_err(),
            rust_mmap(0, Mapping::LazyAnonymous, -1).unwrap_err(),
        );
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn minor_registration_failure_leaves_backing_open() {
        // First distinguish an absent MINOR feature from an mmap error.
        let expected = match rust_uffd::open_ready(UFFD_FEATURE_MINOR_SHMEM) {
            Ok(_) => rust_mmap(PAGE_BYTES, Mapping::LazyCopy, -1).unwrap_err(),
            Err(error) => error,
        };
        assert_eq!(
            Registered::new(1, Mapping::LazyCopy, -1).unwrap_err(),
            expected
        );
        if matches!(expected, UffdError::Unavailable(_)) {
            return;
        }
        // A private /dev/zero mapping succeeds but is anonymous. MINOR
        // registration therefore fails after both resources were acquired.
        let backing = std::fs::File::open("/dev/zero").unwrap();
        assert_eq!(
            Registered::new(1, Mapping::LazyCopy, backing.as_raw_fd()).unwrap_err(),
            UffdError::Os {
                op: "UFFDIO_REGISTER",
                errno: libc::EINVAL
            },
        );
        let mut byte = [1u8];
        backing.read_exact_at(&mut byte, 0).unwrap();
        assert_eq!(byte, [0]);
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::frame_of;

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_frame_of as frame_of;

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn pagemap_visibility_matches_kernel() {
        let pages = [0xa5u8; PAGE_BYTES * 2];
        let start = pages.as_ptr() as usize;
        for address in [0, start, start + pages.len() - 1, usize::MAX] {
            assert_eq!(frame_of(address), rust_frame_of(address));
        }
    }

    /// Physical frame number behind a virtual address, from
    /// `/proc/self/pagemap`. `None` if the page is not present or the kernel
    /// hides frame numbers (it does without `CAP_SYS_ADMIN`).
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_frame_of(address: usize) -> Option<u64> {
        let f = std::fs::File::open("/proc/self/pagemap").ok()?;
        let mut e = [0u8; PAGEMAP_ENTRY_BYTES as usize];
        f.read_exact_at(&mut e, (address / PAGE_BYTES) as u64 * PAGEMAP_ENTRY_BYTES)
            .ok()?;
        let entry = u64::from_le_bytes(e);
        let pfn = entry & PAGEMAP_PFN_MASK;
        (entry >> PAGEMAP_PRESENT_BIT == 1 && pfn != 0).then_some(pfn)
    }

    /// The backing storage remains borrowed until the resolver returns.
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    #[derive(Clone, Copy)]
    pub(super) enum FaultPage<'a> {
        Zero,
        Copy(&'a [u8; PAGE_BYTES]),
        Continue(u64),
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::cancel_faults;
    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::resolve_page;

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    fn cancel_faults(fd: RawFd, base: u64, len: u64) {
        let _ = unregister_range(fd, base, len);
        // The kernel does not wake MINOR waiters on unregister.
        let _ = wake_range(fd, base, len);
    }

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_resolve_page(
        fd: RawFd,
        dst: u64,
        page: FaultPage<'_>,
        stats: &mut UffdStats,
    ) -> Result<(), UffdError> {
        let granule = match page {
            FaultPage::Continue(len) => len,
            _ => PAGE_BYTES as u64,
        };
        let result = match page {
            FaultPage::Zero => rust_uffd::zero_page(fd, dst).map(|()| stats.zeroed += 1),
            FaultPage::Copy(bytes) => {
                rust_uffd::copy_range(fd, dst, bytes).map(|()| stats.copied += 1)
            }
            FaultPage::Continue(len) => {
                rust_uffd::continue_range(fd, dst, len).map(|()| stats.continued += 1)
            }
        };
        match result {
            Ok(()) => Ok(()),
            Err(libc::EEXIST) => {
                stats.raced += 1;
                rust_uffd::wake_range(fd, dst, granule).map_err(|errno| UffdError::Os {
                    op: "UFFDIO_WAKE",
                    errno,
                })
            }
            Err(errno) => Err(UffdError::Os {
                op: "UFFDIO_COPY/ZEROPAGE/CONTINUE",
                errno,
            }),
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn demand_fault_resolution_errors_match() {
        let bytes = [0u8; PAGE_BYTES];
        for page in [
            FaultPage::Zero,
            FaultPage::Copy(&bytes),
            FaultPage::Continue(PAGE_BYTES as u64),
            FaultPage::Continue(HUGE_PAGE_BYTES as u64),
        ] {
            let dst = HUGE_PAGE_BYTES as u64;
            let mut actual = UffdStats::default();
            let mut expected = UffdStats::default();
            assert_eq!(
                resolve_page(-1, dst, page, &mut actual),
                rust_resolve_page(-1, dst, page, &mut expected)
            );
            assert_eq!(actual, expected);
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn demand_fault_race_wakes_without_overwriting() {
        let first = match LazyRegion::new(1) {
            Ok(region) => region,
            Err(UffdError::Unavailable(reason))
                if std::env::var_os("VESPER_REQUIRE_UFFD").is_none() =>
            {
                eprintln!("userfaultfd unavailable, demand fault race skipped: {reason:?}");
                return;
            }
            Err(error) => panic!("{error:?}"),
        };
        let second = LazyRegion::new(1).unwrap();
        let mut actual = UffdStats::default();
        let mut expected = UffdStats::default();
        let bytes = [0x5au8; PAGE_BYTES];
        for page in [FaultPage::Copy(&bytes), FaultPage::Zero] {
            resolve_page(
                first.reg.fd.as_raw_fd(),
                first.reg.page_address(0),
                page,
                &mut actual,
            )
            .unwrap();
            rust_resolve_page(
                second.reg.fd.as_raw_fd(),
                second.reg.page_address(0),
                page,
                &mut expected,
            )
            .unwrap();
            assert_eq!(actual, expected);
        }
        assert_eq!(actual.copied, 1);
        assert_eq!(actual.raced, 1);
        cancel_faults(
            first.reg.fd.as_raw_fd(),
            first.reg.base as u64,
            first.reg.len as u64,
        );
        assert_eq!(first.reg.toucher().read_u8(0), Some(bytes[0]));
    }

    // Registration, cancellation and full byte verification are outside
    // the timed window. No vCPU or fault-serving thread is involved.
    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "live userfaultfd benchmark, run in release with --ignored --nocapture"]
    fn abba_uffd_resolution() {
        use vesper_bench::{BenchCase, Invocation};

        const PAGE_PAIRS: usize = 128;
        const PAGES: usize = PAGE_PAIRS * 2;
        const DATA: [u8; PAGE_BYTES] = [0x5a; PAGE_BYTES];
        const ZERO: [u8; PAGE_BYTES] = [0; PAGE_BYTES];

        type Resolver = fn(RawFd, u64, FaultPage<'_>, &mut UffdStats) -> Result<(), UffdError>;
        struct Arm(Resolver);

        impl BenchCase for Arm {
            type Input = LazyRegion;
            type Output = (LazyRegion, UffdStats);
            type Error = UffdError;

            fn setup(&mut self, _: Invocation) -> Result<Self::Input, Self::Error> {
                LazyRegion::new(PAGES)
            }

            fn run(&mut self, region: LazyRegion) -> Result<Self::Output, Self::Error> {
                let mut stats = UffdStats::default();
                let fd = region.reg.fd.as_raw_fd();
                // The second pass attempts the opposite fill. Each EEXIST
                // must wake the range while preserving its original bytes.
                for retry in [false, true] {
                    for index in 0..PAGES {
                        let page = if index.is_multiple_of(2) != retry {
                            FaultPage::Copy(&DATA)
                        } else {
                            FaultPage::Zero
                        };
                        (self.0)(fd, region.reg.page_address(index), page, &mut stats)?;
                    }
                }
                Ok((region, stats))
            }

            fn teardown(&mut self, (region, stats): Self::Output) -> Result<(), Self::Error> {
                assert_eq!(stats.copied, PAGE_PAIRS as u64);
                assert_eq!(stats.zeroed, PAGE_PAIRS as u64);
                assert_eq!(stats.raced, PAGES as u64);
                cancel_faults(
                    region.reg.fd.as_raw_fd(),
                    region.reg.base as u64,
                    region.reg.len as u64,
                );
                let memory = region.reg.toucher();
                for index in 0..PAGES {
                    let expected = if index.is_multiple_of(2) {
                        &DATA
                    } else {
                        &ZERO
                    };
                    assert_eq!(memory.read_page(index).unwrap().as_ref(), expected);
                }
                Ok(())
            }
        }

        if let Err(reason) = probe_userfaultfd().route {
            assert!(
                std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                "userfaultfd required: {reason:?}"
            );
            eprintln!("UFFD resolution ABBA skipped, userfaultfd unavailable: {reason:?}");
            return;
        }
        measure_uffd(
            &format!("UFFD resolution {PAGES} pages plus {PAGES} races"),
            Arm(rust_resolve_page),
            Arm(resolve_page),
        );
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    fn measure_uffd<A: vesper_bench::BenchCase<Error = UffdError>>(
        workload: &str,
        mut baseline: A,
        mut candidate: A,
    ) {
        use vesper_bench::{RunConfig, analyze_pairs, run_abba};
        let config = RunConfig {
            epochs: 30,
            warmup_epochs: 2,
            operations_per_window: 1,
            max_elapsed_nanos: 120_000_000_000,
            ..RunConfig::default()
        };
        let report =
            run_abba(config, &mut baseline, &mut candidate).expect("live userfaultfd ABBA");
        let pairs = report.pairs();
        let mut ratios: Vec<_> = pairs
            .iter()
            .map(|p| p.candidate_total() as f64 / p.baseline_total() as f64)
            .collect();
        ratios.sort_by(f64::total_cmp);
        let interval = analyze_pairs(pairs, 0)
            .expect("ABBA analysis")
            .interval
            .expect("median interval");
        println!(
            "{workload}, Vesper/Rust median {:.3}x, 95% interval [{:.3}x, {:.3}x], n={}",
            ratios[pairs.len() / 2],
            interval.lower.candidate_total() as f64 / interval.lower.baseline_total() as f64,
            interval.upper.candidate_total() as f64 / interval.upper.baseline_total() as f64,
            pairs.len(),
        );
    }

    /// How one fault is resolved.
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    trait Resolve: Sync {
        fn resolve(
            &self,
            fd: RawFd,
            index: usize,
            dst: u64,
            stats: &mut UffdStats,
        ) -> Result<(), UffdError>;
    }

    /// MISSING faults: fill from a page source with UFFDIO_COPY/ZEROPAGE.
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    struct CopyFrom<'s, S>(&'s S);
    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    impl<S: PageSource + Sync> Resolve for CopyFrom<'_, S> {
        fn resolve(
            &self,
            fd: RawFd,
            index: usize,
            dst: u64,
            stats: &mut UffdStats,
        ) -> Result<(), UffdError> {
            let fill = self
                .0
                .fill(index)
                .map_err(|error| UffdError::Source { index, error })?;
            let page = fill.bytes().map_or(FaultPage::Zero, FaultPage::Copy);
            rust_resolve_page(fd, dst, page, stats)
        }
    }

    /// MINOR faults on a shared memfd: map the page-cache page in place, one
    /// granule (4 KiB, or 2 MiB on a huge-page memfd) at a time.
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    struct ContinueShared {
        granule: u64,
    }
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    impl Resolve for ContinueShared {
        fn resolve(
            &self,
            fd: RawFd,
            _index: usize,
            dst: u64,
            stats: &mut UffdStats,
        ) -> Result<(), UffdError> {
            rust_resolve_page(fd, dst, FaultPage::Continue(self.granule), stats)
        }
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::notify_stop;
    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    fn new_stop() -> Result<OwnedFd, UffdError> {
        let fd = super::uffd_port::new_stop()?;
        adopt(libc::c_long::from(fd)).map_err(|errno| UffdError::Os {
            op: "eventfd",
            errno,
        })
    }

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    fn new_stop() -> Result<OwnedFd, UffdError> {
        // SAFETY: eventfd(2) returns a new descriptor or -1.
        adopt(libc::c_long::from(unsafe {
            libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK)
        }))
        .map_err(|errno| UffdError::Os {
            op: "eventfd",
            errno,
        })
    }

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    fn notify_stop(fd: RawFd) -> bool {
        const EVENTFD_WORD_BYTES: usize = size_of::<u64>();
        let one: u64 = 1;
        loop {
            // SAFETY: writes one live u64 to our eventfd.
            let n = unsafe { libc::write(fd, (&raw const one).cast(), EVENTFD_WORD_BYTES) };
            if n < 0 && errno() == libc::EINTR {
                continue;
            }
            return n == EVENTFD_WORD_BYTES as isize;
        }
    }

    #[cfg(test)]
    #[test]
    fn stop_notification_writes_one_nonblocking_event() {
        use std::io::{ErrorKind, Read};
        let mut event = std::fs::File::from(new_stop().unwrap());
        let mut bytes = [0; size_of::<u64>()];
        assert_eq!(
            event.read_exact(&mut bytes).unwrap_err().kind(),
            ErrorKind::WouldBlock
        );
        assert!(notify_stop(event.as_raw_fd()));
        event.read_exact(&mut bytes).unwrap();
        assert_eq!(u64::from_ne_bytes(bytes), 1);
        assert!(!notify_stop(-1));
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::fault_target;

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_fault_target(
        base: usize,
        len: usize,
        granule: usize,
        address: u64,
        served: u64,
        budget: u64,
    ) -> Result<(usize, u64), UffdError> {
        if served >= budget {
            return Err(UffdError::FaultBudget);
        }
        let offset = address
            .checked_sub(base as u64)
            .filter(|o| *o < len as u64)
            .ok_or(UffdError::FaultOutsideRegion { address })?;
        let index = (offset / PAGE_BYTES as u64) as usize;
        let dst = (base + index * PAGE_BYTES) / granule * granule;
        Ok((index, dst as u64))
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn fault_bounds_and_exhausted_budgets_match_for_both_granules() {
        let base = HUGE_PAGE_BYTES;
        let len = 2 * HUGE_PAGE_BYTES;
        for granule in [PAGE_BYTES, HUGE_PAGE_BYTES] {
            for offset in [
                base - 1,
                base,
                base + PAGE_BYTES,
                base + len - 1,
                base + len,
            ] {
                for (served, budget) in [(0, 0), (0, 1), (1, 1), (1, 2)] {
                    assert_eq!(
                        fault_target(base, len, granule, offset as u64, served, budget),
                        rust_fault_target(base, len, granule, offset as u64, served, budget),
                    );
                }
            }
        }
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::prefetch_range;
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_prefetch_range as prefetch_range;

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_prefetch_range(
        fd: RawFd,
        start: u64,
        length: usize,
        granule: usize,
        source: Option<&[u8]>,
    ) -> Result<(u64, u64), i32> {
        let resolve = |offset: usize, len: usize| {
            let dst = start + offset as u64;
            match source {
                Some(bytes) => copy_range(fd, dst, &bytes[offset..offset + len]),
                None => continue_range(fd, dst, len as u64),
            }
        };
        match resolve(0, length) {
            Ok(()) => return Ok(((length / PAGE_BYTES) as u64, 0)),
            Err(libc::EEXIST | libc::EAGAIN) => {}
            Err(errno) => return Err(errno),
        }
        let mut mapped = 0;
        let mut raced = 0;
        for offset in (0..length).step_by(granule) {
            match resolve(offset, granule) {
                Ok(()) => mapped += (granule / PAGE_BYTES) as u64,
                Err(libc::EEXIST) => raced += 1,
                Err(errno) => return Err(errno),
            }
        }
        Ok((mapped, raced))
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn prefetch_range_invalid_descriptor_matches() {
        let page = [0u8; PAGE_BYTES];
        for source in [None, Some(&page[..])] {
            assert_eq!(
                prefetch_range(-1, PAGE_BYTES as u64, PAGE_BYTES, PAGE_BYTES, source),
                rust_prefetch_range(-1, PAGE_BYTES as u64, PAGE_BYTES, PAGE_BYTES, source),
            );
        }
    }

    /// One registered mapping plus its userfaultfd.
    #[derive(Debug)]
    struct Registered {
        fd: OwnedFd,
        base: usize,
        len: usize,
        pages: usize,
        /// Bytes one fault resolves: 4 KiB, or 2 MiB on hugetlbfs.
        granule: usize,
        route: UffdRoute,
        minor: bool,
        unregistered: AtomicBool,
        serving: AtomicBool,
    }

    impl Registered {
        /// Maps and registers anonymous MISSING or file-backed MINOR faults.
        fn new(pages: usize, kind: Mapping, map_fd: RawFd) -> Result<Self, UffdError> {
            if pages == 0 || pages > MAX_LAZY_PAGES {
                return Err(UffdError::InvalidRegion);
            }
            let len = pages * PAGE_BYTES;
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            let (fd, route, base, granule, minor) = {
                let (region, route) = super::uffd_port::register_memory(len, kind, map_fd)?;
                let fd = adopt(libc::c_long::from(region.fd)).map_err(|errno| UffdError::Os {
                    op: "userfaultfd",
                    errno,
                })?;
                (
                    fd,
                    route,
                    region.base as usize,
                    region.granule as usize,
                    region.minor,
                )
            };
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            let (fd, route, base, granule, minor) = {
                let (features, granule) = match kind {
                    Mapping::LazyAnonymous => (0, PAGE_BYTES),
                    Mapping::PrivateCopy => (UFFD_FEATURE_MINOR_HUGETLBFS, HUGE_PAGE_BYTES),
                    Mapping::LazyCopy => (UFFD_FEATURE_MINOR_SHMEM, PAGE_BYTES),
                    Mapping::SharedWriter => return Err(UffdError::InvalidRegion),
                };
                let (fd, route) = open_ready(features)?;
                let base = mmap(len, kind, map_fd)?;
                (fd, route, base, granule, features != 0)
            };
            // From here Drop unmaps the region on every error path.
            let region = Self {
                fd,
                base,
                len,
                pages,
                granule,
                route,
                minor,
                unregistered: AtomicBool::new(false),
                serving: AtomicBool::new(false),
            };
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            {
                let result = register_range(region.fd.as_raw_fd(), base as u64, len as u64, minor);
                let ready = result.map_err(|errno| UffdError::Os {
                    op: "UFFDIO_REGISTER",
                    errno,
                })?;
                if !ready {
                    let need = if minor {
                        "UFFDIO_CONTINUE"
                    } else {
                        "UFFDIO_COPY/UFFDIO_ZEROPAGE"
                    };
                    return Err(UffdError::Unavailable(Unavailable::MissingFeature(need)));
                }
                if base % granule != 0 {
                    return Err(UffdError::InvalidRegion);
                }
            }
            Ok(region)
        }
        fn page_address(&self, index: usize) -> u64 {
            self.base as u64 + (index * PAGE_BYTES) as u64
        }

        fn fail(&self, error: UffdError) -> UffdError {
            if !self.unregistered.swap(true, Ordering::SeqCst) {
                cancel_faults(self.fd.as_raw_fd(), self.base as u64, self.len as u64);
            }
            error
        }

        /// Runs a fault-serving thread while `touch` runs on the calling
        /// thread. Returns `touch`'s result, the counts and the fault order.
        #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
        fn serve<Z, R, F>(
            &self,
            resolver: &Z,
            fault_budget: u64,
            touch: F,
        ) -> Result<(R, UffdStats, Vec<usize>), UffdError>
        where
            Z: Resolve,
            F: FnOnce(&Toucher<'_>) -> R,
        {
            self.scoped_session(touch, |stop| {
                self.rust_server_loop(resolver, fault_budget, stop)
            })
        }

        fn exclusive<R>(
            &self,
            run: impl FnOnce(RawFd) -> Result<R, UffdError>,
        ) -> Result<R, UffdError> {
            if self.unregistered.load(Ordering::SeqCst) {
                return Err(UffdError::InvalidRegion);
            }
            // One session at a time: two servers would share one userfaultfd.
            if self.serving.swap(true, Ordering::SeqCst) {
                return Err(UffdError::Busy);
            }
            struct EndSession<'r>(&'r AtomicBool);
            impl Drop for EndSession<'_> {
                fn drop(&mut self) {
                    self.0.store(false, Ordering::SeqCst);
                }
            }
            let _session = EndSession(&self.serving);
            // A previous session can unregister between the fast-path
            // check and acquisition of exclusive ownership.
            if self.unregistered.load(Ordering::SeqCst) {
                return Err(UffdError::InvalidRegion);
            }
            let stop = new_stop()?;
            run(stop.as_raw_fd())
        }

        fn scoped_session<R, F, S>(
            &self,
            touch: F,
            server_loop: S,
        ) -> Result<(R, UffdStats, Vec<usize>), UffdError>
        where
            F: FnOnce(&Toucher<'_>) -> R,
            S: FnOnce(RawFd) -> Result<(UffdStats, Vec<usize>), UffdError> + Send,
        {
            struct StopOnDrop(RawFd);
            impl Drop for StopOnDrop {
                fn drop(&mut self) {
                    let _ = notify_stop(self.0);
                }
            }
            self.exclusive(|stop_fd| {
                std::thread::scope(|scope| {
                    let server = scope.spawn(|| {
                        // A panicking resolver must still release the toucher:
                        // unregister (waking it) before the panic propagates.
                        let served = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                            server_loop(stop_fd)
                        }));
                        match served {
                            Ok(result) => result,
                            Err(panic) => {
                                self.fail(UffdError::InvalidRegion);
                                std::panic::resume_unwind(panic)
                            }
                        }
                    });
                    let result = {
                        let _stop = StopOnDrop(stop_fd);
                        touch(&self.toucher())
                    };
                    let (stats, order) = match server.join() {
                        Ok(r) => r?,
                        Err(panic) => std::panic::resume_unwind(panic),
                    };
                    Ok((result, stats, order))
                })
            })
        }

        fn toucher(&self) -> Toucher<'_> {
            Toucher {
                base: self.base,
                len: self.len,
                _region: PhantomData,
            }
        }

        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        fn fault_session(&self, stop: RawFd, budget: u64) -> super::uffd_port::FaultSession {
            super::uffd_port::FaultSession {
                fd: self.fd.as_raw_fd(),
                stop,
                minor: self.minor,
                base: self.base as u64,
                capacity: self.len as u64,
                granule: self.granule as u64,
                budget,
            }
        }

        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        fn serve<S, R, F>(
            &self,
            server: S,
            budget: u64,
            touch: F,
        ) -> Result<(R, UffdStats, Vec<usize>), UffdError>
        where
            F: FnOnce(&Toucher<'_>) -> R,
            S: FnOnce(super::uffd_port::FaultSession) -> Result<(UffdStats, Vec<usize>), UffdError>
                + Send,
        {
            self.scoped_session(touch, |stop| {
                server(self.fault_session(stop, budget)).map_err(|error| self.fail(error))
            })
        }

        #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
        fn rust_server_loop<Z: Resolve>(
            &self,
            resolver: &Z,
            budget: u64,
            stop_fd: RawFd,
        ) -> Result<(UffdStats, Vec<usize>), UffdError> {
            let fd = self.fd.as_raw_fd();
            let mut stats = UffdStats::default();
            let mut order = Vec::new();
            loop {
                let (ready, stop) =
                    rust_uffd::wait_faults(fd, stop_fd).map_err(|error| self.fail(error))?;
                if ready {
                    self.drain(resolver, budget, &mut stats, &mut order)
                        .map_err(|e| self.fail(e))?;
                }
                if stop {
                    return Ok((stats, order));
                }
            }
        }

        #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
        fn drain<Z: Resolve>(
            &self,
            resolver: &Z,
            budget: u64,
            stats: &mut UffdStats,
            order: &mut Vec<usize>,
        ) -> Result<(), UffdError> {
            let fd = self.fd.as_raw_fd();
            loop {
                let Some(address) = rust_uffd::read_fault(fd, self.minor)? else {
                    return Ok(());
                };
                let (index, dst) = rust_fault_target(
                    self.base,
                    self.len,
                    self.granule,
                    address,
                    stats.faults,
                    budget,
                )?;
                stats.faults += 1;
                order.push(index);
                resolver.resolve(fd, index, dst, stats)?;
            }
        }
    }

    impl Drop for Registered {
        fn drop(&mut self) {
            // The mapping belongs to this region and no Toucher outlives
            // it. The OwnedFd closes after the mapping is released.
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            let _ = super::host_binding::host_unmap_guest(self.base as u64, self.len as u64);
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            // SAFETY: this is exactly the mapping created in `new`.
            unsafe {
                libc::munmap(self.base as *mut libc::c_void, self.len);
            }
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "live userfaultfd benchmark, run in release with --ignored --nocapture"]
    fn abba_missing_sessions() {
        measure_missing(false);
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "live userfaultfd benchmark, run in release with --ignored --nocapture"]
    fn abba_resident_sessions() {
        measure_missing(true);
    }

    // Include startup, source table creation, fault resolution and join.
    // Mapping and verification are outside the measured section.
    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    fn measure_missing(resident: bool) {
        use crate::page_source::PageFill;
        use vesper_bench::{BenchCase, Invocation};
        const PAGES: usize = 256;
        const BUDGET: u64 = PAGES as u64;
        const BORROWED: [u8; PAGE_BYTES] = [0xa5; PAGE_BYTES];

        #[derive(Clone, Copy)]
        struct Alternating {
            resident: bool,
        }
        impl PageSource for Alternating {
            fn page_count(&self) -> usize {
                PAGES
            }
            fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
                Ok(match index % 4 {
                    1 => PageFill::Borrowed(&BORROWED),
                    3 if self.resident => PageFill::Borrowed(&BORROWED),
                    3 => PageFill::Owned(Box::new([index as u8; PAGE_BYTES])),
                    _ => PageFill::Zero,
                })
            }
            fn resident_pages(&self) -> Option<Vec<Option<&[u8; PAGE_BYTES]>>> {
                self.resident.then(|| {
                    (0..PAGES)
                        .map(|i| (i % 2 == 1).then_some(&BORROWED))
                        .collect()
                })
            }
        }

        enum Arm {
            Rust(Alternating),
            Vesper(Alternating),
        }
        impl BenchCase for Arm {
            type Input = LazyRegion;
            type Output = (LazyRegion, [u8; PAGES], UffdStats, Vec<usize>);
            type Error = UffdError;

            fn setup(&mut self, _: Invocation) -> Result<Self::Input, Self::Error> {
                LazyRegion::new(PAGES)
            }

            fn run(&mut self, region: LazyRegion) -> Result<Self::Output, Self::Error> {
                let touch = |memory: &Toucher<'_>| {
                    std::array::from_fn(|i| memory.read_u8(i * PAGE_BYTES).unwrap())
                };
                let (data, stats, order) = match self {
                    Self::Rust(source) => region.reg.scoped_session(touch, |stop| {
                        region.reg.rust_server_loop(&CopyFrom(source), BUDGET, stop)
                    }),
                    Self::Vesper(source) => region.serve_recording(source, BUDGET, touch),
                }?;
                Ok((region, data, stats, order))
            }

            fn teardown(
                &mut self,
                (_, data, stats, order): Self::Output,
            ) -> Result<(), Self::Error> {
                assert_eq!(
                    stats,
                    UffdStats {
                        faults: BUDGET,
                        copied: BUDGET / 2,
                        zeroed: BUDGET / 2,
                        ..UffdStats::default()
                    }
                );
                assert!(order.into_iter().eq(0..PAGES));
                let (Self::Rust(source) | Self::Vesper(source)) = self;
                for (i, byte) in data.into_iter().enumerate() {
                    assert_eq!(
                        byte,
                        source.fill(i).unwrap().bytes().map_or(0, |page| page[0])
                    );
                }
                Ok(())
            }
        }

        if let Err(UffdError::Unavailable(reason)) = LazyRegion::new(PAGES) {
            assert!(
                std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                "missing faults required: {reason:?}"
            );
            eprintln!("MISSING session ABBA skipped, userfaultfd unavailable: {reason:?}");
            return;
        }
        let source = Alternating { resident };
        let kind = if resident { "resident" } else { "dynamic" };
        measure_uffd(
            &format!("MISSING {kind} session {PAGES} faults"),
            Arm::Rust(source),
            Arm::Vesper(source),
        );
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "live userfaultfd benchmark, run in release with --ignored --nocapture"]
    fn abba_minor_sessions() {
        use vesper_bench::{BenchCase, Invocation};
        const PAGES: usize = 256;
        const BUDGET: u64 = PAGES as u64;

        struct RustContinue;
        impl Resolve for RustContinue {
            fn resolve(
                &self,
                fd: RawFd,
                _: usize,
                dst: u64,
                stats: &mut UffdStats,
            ) -> Result<(), UffdError> {
                rust_resolve_page(fd, dst, FaultPage::Continue(PAGE_BYTES as u64), stats)
            }
        }

        enum Arm<'a> {
            Rust(&'a Arc<SealedMemfd>),
            Vesper(&'a Arc<SealedMemfd>),
        }
        impl BenchCase for Arm<'_> {
            type Input = MinorRegion;
            type Output = (MinorRegion, [u8; PAGES], UffdStats, Vec<usize>);
            type Error = UffdError;

            fn setup(&mut self, _: Invocation) -> Result<Self::Input, Self::Error> {
                let (Self::Rust(file) | Self::Vesper(file)) = self;
                MinorRegion::map_private(file)
            }

            fn run(&mut self, region: MinorRegion) -> Result<Self::Output, Self::Error> {
                let touch = |memory: &Toucher<'_>| {
                    std::array::from_fn(|i| memory.read_u8(i * PAGE_BYTES).unwrap())
                };
                let (data, stats, order) = match self {
                    Self::Rust(_) => region.reg.scoped_session(touch, |stop| {
                        region.reg.rust_server_loop(&RustContinue, BUDGET, stop)
                    }),
                    Self::Vesper(_) => region.serve_recording(BUDGET, touch),
                }?;
                Ok((region, data, stats, order))
            }

            fn teardown(
                &mut self,
                (_, data, stats, order): Self::Output,
            ) -> Result<(), Self::Error> {
                assert_eq!(
                    stats,
                    UffdStats {
                        faults: BUDGET,
                        continued: BUDGET,
                        ..UffdStats::default()
                    }
                );
                assert!(order.into_iter().eq(0..PAGES));
                assert_eq!(data, std::array::from_fn(|i| i as u8));
                Ok(())
            }
        }

        let backing = Arc::new(
            SealedMemfd::build(PAGES, |i, page| {
                page[0] = i as u8;
                Ok(true)
            })
            .unwrap(),
        );
        if let Err(UffdError::Unavailable(reason)) = MinorRegion::map_private(&backing) {
            assert!(
                std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                "minor faults required: {reason:?}"
            );
            eprintln!("MINOR session ABBA skipped, userfaultfd unavailable: {reason:?}");
            return;
        }
        measure_uffd(
            &format!("MINOR session {PAGES} faults"),
            Arm::Rust(&backing),
            Arm::Vesper(&backing),
        );
    }

    #[test]
    fn dropping_one_minor_region_only_unmaps_its_own_view() {
        use std::os::unix::fs::MetadataExt;

        let backing = Arc::new(SealedMemfd::build(2, |_, _| Ok(false)).unwrap());
        let first = match MinorRegion::map_private(&backing) {
            Ok(region) => region,
            Err(UffdError::Unavailable(reason)) => {
                assert!(
                    std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                    "minor faults required: {reason:?}"
                );
                eprintln!("minor mapping teardown skipped: {reason:?}");
                return;
            }
            Err(error) => panic!("map private: {error:?}"),
        };
        let second = MinorRegion::map_private(&backing).unwrap();
        // The file stays open through both drops. Match the inode to
        // distinguish an unrelated mapping that reuses the same address.
        let inode = backing.file.metadata().unwrap().ino().to_string();
        let mapped = |base: usize| {
            const INODE_COLUMN: usize = 4;
            let start = format!("{base:x}-");
            let maps = std::fs::read("/proc/self/maps").unwrap();
            String::from_utf8_lossy(&maps).lines().any(|line| {
                line.starts_with(&start)
                    && line.split_ascii_whitespace().nth(INODE_COLUMN) == Some(inode.as_str())
            })
        };
        let a = first.reg.base;
        let b = second.reg.base;
        assert!(mapped(a) && mapped(b));
        drop(first);
        assert!(!mapped(a) && mapped(b));
        drop(second);
        assert!(!mapped(b));
        assert_eq!(backing.seals().unwrap() & SNAPSHOT_SEALS, SNAPSHOT_SEALS);
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    mod resident_bench {
        use super::*;
        use crate::page_source::PageFill;
        use vesper_bench::{BenchCase, Invocation};

        const PAGES: usize = PREFETCH_BATCH_PAGES;
        const BYTES: usize = PAGES * PAGE_BYTES;
        const DATA: [u8; PAGE_BYTES] = [0x5a; PAGE_BYTES];
        struct Alternating;
        impl PageSource for Alternating {
            fn page_count(&self) -> usize {
                PAGES
            }
            fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
                Ok(if index.is_multiple_of(2) {
                    PageFill::Zero
                } else {
                    PageFill::Borrowed(&DATA)
                })
            }
            fn resident_pages(&self) -> Option<Vec<Option<&[u8; PAGE_BYTES]>>> {
                Some((0..PAGES).map(|i| (i % 2 == 1).then_some(&DATA)).collect())
            }
        }

        enum Snapshot {
            Rust,
            Vesper,
        }
        impl BenchCase for Snapshot {
            type Input = ();
            type Output = SealedMemfd;
            type Error = UffdError;
            fn setup(&mut self, _: Invocation) -> Result<(), UffdError> {
                Ok(())
            }
            fn run(&mut self, _: ()) -> Result<SealedMemfd, UffdError> {
                if matches!(self, Self::Vesper) {
                    return SealedMemfd::from_source(&Alternating);
                }
                let file = rust_uffd::allocate_snapshot(BYTES as u64, false)?;
                for i in 0..PAGES {
                    let fill = Alternating.fill(i).unwrap();
                    if let Some(bytes) = fill.bytes() {
                        rust_uffd::snapshot_write_page(&file, i, bytes)?;
                    }
                }
                rust_uffd::seal_snapshot(file.as_raw_fd())?;
                Ok(SealedMemfd {
                    file,
                    pages: PAGES,
                    huge: false,
                })
            }
            fn teardown(&mut self, file: SealedMemfd) -> Result<(), UffdError> {
                assert_eq!(file.seals()? & SNAPSHOT_SEALS, SNAPSHOT_SEALS);
                for i in 0..PAGES {
                    assert_eq!(
                        file.read_page(i)?.as_ref(),
                        Alternating
                            .fill(i)
                            .unwrap()
                            .bytes()
                            .unwrap_or(&[0; PAGE_BYTES])
                    );
                }
                Ok(())
            }
        }

        #[test]
        #[ignore = "live memfd benchmark, run in release with --ignored --nocapture"]
        fn abba_resident_snapshot() {
            measure_uffd(
                "resident sealed memfd 2 MiB",
                Snapshot::Rust,
                Snapshot::Vesper,
            );
        }

        enum Prefetch<'a> {
            Rust(&'a HotSet),
            Vesper(&'a HotSet),
        }
        impl BenchCase for Prefetch<'_> {
            type Input = LazyRegion;
            type Output = (LazyRegion, UffdStats);
            type Error = UffdError;
            fn setup(&mut self, _: Invocation) -> Result<LazyRegion, UffdError> {
                LazyRegion::new(PAGES)
            }
            fn run(&mut self, region: LazyRegion) -> Result<Self::Output, UffdError> {
                let stats = match self {
                    Self::Vesper(hot) => region.prefetch(&Alternating, hot)?,
                    Self::Rust(hot) => {
                        let mut stats = UffdStats::default();
                        let mut batch = vec![0; BYTES];
                        for run in hot.runs_reference(PREFETCH_BATCH_PAGES).unwrap() {
                            let (dst, len) = rust_prepare_copy(
                                region.reg.base as u64,
                                &Alternating,
                                run,
                                &mut batch,
                            )?;
                            let (mapped, raced) = rust_prefetch_range(
                                region.reg.fd.as_raw_fd(),
                                dst,
                                len,
                                PAGE_BYTES,
                                Some(&batch[..len]),
                            )
                            .unwrap();
                            stats.copied += mapped;
                            stats.prefetched += mapped;
                            stats.raced += raced;
                        }
                        stats
                    }
                };
                Ok((region, stats))
            }
            fn teardown(&mut self, (region, stats): Self::Output) -> Result<(), UffdError> {
                assert_eq!(
                    stats,
                    UffdStats {
                        copied: PAGES as u64,
                        prefetched: PAGES as u64,
                        ..UffdStats::default()
                    }
                );
                region.serve(&Alternating, 0, |memory| {
                    for i in 0..PAGES {
                        let expected = Alternating
                            .fill(i)
                            .unwrap()
                            .bytes()
                            .map_or(0, |page| page[0]);
                        assert_eq!(memory.read_u8(i * PAGE_BYTES), Some(expected));
                    }
                })?;
                Ok(())
            }
        }
        #[test]
        #[ignore = "live userfaultfd benchmark, run in release with --ignored --nocapture"]
        fn abba_resident_prefetch() {
            if let Err(UffdError::Unavailable(reason)) = LazyRegion::new(PAGES) {
                assert!(
                    std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                    "missing faults required: {reason:?}"
                );
                eprintln!("resident prefetch skipped, userfaultfd unavailable: {reason:?}");
                return;
            }
            let hot = HotSet::new(PAGES, &(0..PAGES).collect::<Vec<_>>()).unwrap();
            measure_uffd(
                "resident prefetch 2 MiB",
                Prefetch::Rust(&hot),
                Prefetch::Vesper(&hot),
            );
        }
    }

    /// An anonymous private mapping registered for missing-page faults. Each
    /// page is filled on first touch by [`LazyRegion::serve`].
    #[derive(Debug)]
    pub struct LazyRegion {
        reg: Registered,
    }

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    fn rust_prepare_copy<S: PageSource>(
        base: u64,
        source: &S,
        run: crate::hotset::PageRun,
        batch: &mut [u8],
    ) -> Result<(u64, usize), UffdError> {
        for i in 0..run.pages {
            let index = run.start + i;
            let fill = source
                .fill(index)
                .map_err(|error| UffdError::Source { index, error })?;
            let dst = &mut batch[i * PAGE_BYTES..(i + 1) * PAGE_BYTES];
            match fill.bytes() {
                Some(b) => dst.copy_from_slice(b),
                None => dst.fill(0),
            }
        }
        Ok((
            base + (run.start * PAGE_BYTES) as u64,
            run.pages * PAGE_BYTES,
        ))
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_copy_batch() {
        use crate::hotset::PageRun;
        use crate::page_source::PageFill;
        use std::hint::black_box;

        struct Alternating([u8; PAGE_BYTES]);
        impl PageSource for Alternating {
            fn page_count(&self) -> usize {
                PREFETCH_BATCH_PAGES
            }
            fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
                Ok(if index.is_multiple_of(2) {
                    PageFill::Zero
                } else {
                    PageFill::Borrowed(&self.0)
                })
            }
        }
        let source = Alternating([0x5a; PAGE_BYTES]);
        let run = PageRun {
            start: 0,
            pages: source.page_count(),
        };
        let capacity = run.pages * PAGE_BYTES;
        let base = capacity as u64;
        let mut left = vec![0xff; capacity];
        let mut right = left.clone();
        let rust = |batch: &mut [u8]| rust_prepare_copy(base, &source, run, batch).unwrap();
        let port = |batch: &mut [u8]| {
            super::uffd_port::prepare_copy(base, capacity as u64, &source, run, batch).unwrap()
        };
        assert_eq!(rust(&mut left), port(&mut right));
        assert_eq!(left, right);
        crate::port_abba::gate(
            "copy_batch",
            || {
                let (_, len) = rust(black_box(&mut left));
                black_box(&left);
                len as u64
            },
            || {
                let (_, len) = port(black_box(&mut right));
                black_box(&right);
                len as u64
            },
        );
    }

    impl LazyRegion {
        pub fn new(pages: usize) -> Result<Self, UffdError> {
            Ok(Self {
                reg: Registered::new(pages, Mapping::LazyAnonymous, -1)?,
            })
        }
        pub fn page_count(&self) -> usize {
            self.reg.pages
        }
        pub fn route(&self) -> UffdRoute {
            self.reg.route
        }

        /// Runs a fault-serving thread that fills pages from `source` while
        /// `touch` runs on the calling thread against the region. Returns
        /// `touch`'s result and the session counts. At most `fault_budget`
        /// faults are served; a source error, unexpected event or budget
        /// overrun unregisters the region (releasing the toucher) and fails.
        pub fn serve<S, R, F>(
            &self,
            source: &S,
            fault_budget: u64,
            touch: F,
        ) -> Result<(R, UffdStats), UffdError>
        where
            S: PageSource + Sync,
            F: FnOnce(&Toucher<'_>) -> R,
        {
            self.serve_recording(source, fault_budget, touch)
                .map(|(r, s, _)| (r, s))
        }

        /// [`LazyRegion::serve`], also returning the page index of every
        /// fault in arrival order (the input of a [`HotSet`]).
        pub fn serve_recording<S, R, F>(
            &self,
            source: &S,
            fault_budget: u64,
            touch: F,
        ) -> Result<(R, UffdStats, Vec<usize>), UffdError>
        where
            S: PageSource + Sync,
            F: FnOnce(&Toucher<'_>) -> R,
        {
            if source.page_count() != self.reg.pages {
                return Err(UffdError::InvalidRegion);
            }
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            if let Some(pages) = source.resident_pages() {
                if pages.len() != self.reg.pages {
                    return Err(UffdError::InvalidRegion);
                }
                return self.reg.exclusive(|stop| {
                    super::uffd_port::run_reader(
                        self.reg.fault_session(stop, fault_budget),
                        &self.reg.unregistered,
                        &pages,
                        || touch(&self.reg.toucher()),
                    )
                });
            }
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            let server = |session| super::uffd_port::serve_missing(session, source);
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            let server = &CopyFrom(source);
            self.reg.serve(server, fault_budget, touch)
        }

        /// Resolves the hot set before any touch: one `UFFDIO_COPY` per run of
        /// up to 2 MiB. Pages already present (`EEXIST`) are retried one by
        /// one and counted as raced.
        pub fn prefetch<S: PageSource>(
            &self,
            source: &S,
            hot: &HotSet,
        ) -> Result<UffdStats, UffdError> {
            if source.page_count() != self.reg.pages || hot.page_count() != self.reg.pages {
                return Err(UffdError::InvalidRegion);
            }
            if self.reg.unregistered.load(Ordering::SeqCst) {
                return Err(UffdError::InvalidRegion);
            }
            let fd = self.reg.fd.as_raw_fd();
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            if let Some(pages) = source.resident_pages() {
                if pages.len() != self.reg.pages {
                    return Err(UffdError::InvalidRegion);
                }
                return super::uffd_port::prefetch_resident(
                    fd,
                    self.reg.base,
                    self.reg.len,
                    &pages,
                    hot,
                );
            }
            let mut stats = UffdStats::default();
            let runs = hot
                .runs(PREFETCH_BATCH_PAGES)
                .map_err(|_| UffdError::InvalidRegion)?;
            let mut batch = vec![0u8; PREFETCH_BATCH_PAGES * PAGE_BYTES];
            for run in runs {
                #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
                let (address, len) = super::uffd_port::prepare_copy(
                    self.reg.base as u64,
                    self.reg.len as u64,
                    source,
                    run,
                    &mut batch,
                )?;
                #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
                let (address, len) =
                    rust_prepare_copy(self.reg.base as u64, source, run, &mut batch)?;
                let (mapped, raced) =
                    prefetch_range(fd, address, len, PAGE_BYTES, Some(&batch[..len])).map_err(
                        |errno| UffdError::Os {
                            op: "UFFDIO_COPY (prefetch)",
                            errno,
                        },
                    )?;
                stats.copied += mapped;
                stats.prefetched += mapped;
                stats.raced += raced;
            }
            Ok(stats)
        }

        /// Physical frame of page `index` (see [`MinorRegion::frame_number`]).
        pub fn frame_number(&self, index: usize) -> Option<u64> {
            (index < self.reg.pages).then(|| frame_of(self.reg.page_address(index) as usize))?
        }
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::{
        seal_snapshot, snapshot_read_page, snapshot_seals, snapshot_write_page,
    };
    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    fn allocate_snapshot(len: u64, huge: bool) -> Result<std::fs::File, UffdError> {
        snapshot_file(super::uffd_port::allocate_snapshot(len, huge)?)
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    fn snapshot_file(fd: RawFd) -> Result<std::fs::File, UffdError> {
        adopt(libc::c_long::from(fd))
            .map(std::fs::File::from)
            .map_err(|errno| UffdError::Os {
                op: "memfd_create",
                errno,
            })
    }
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use rust_uffd::{
        allocate_snapshot, seal_snapshot, snapshot_read_page, snapshot_seals, snapshot_write_page,
    };

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn snapshot_creation_seals_and_rejections_match() {
        let len = PAGE_BYTES as u64;
        let file = allocate_snapshot(len, false).unwrap();
        let reference = rust_uffd::allocate_snapshot(len, false).unwrap();
        let fd = file.as_raw_fd();
        let other = reference.as_raw_fd();
        assert_eq!(
            file.metadata().unwrap().len(),
            reference.metadata().unwrap().len()
        );
        assert_eq!(snapshot_seals(fd), rust_uffd::snapshot_seals(other));
        assert_eq!(seal_snapshot(fd), rust_uffd::seal_snapshot(other));
        assert_eq!(snapshot_seals(fd).unwrap() & SNAPSHOT_SEALS, SNAPSHOT_SEALS);
        // F_SEAL_SEAL prevents adding the same seals a second time.
        let error = seal_snapshot(fd).unwrap_err();
        assert_eq!(error, rust_uffd::seal_snapshot(other).unwrap_err());
        assert_eq!(snapshot_seals(-1), rust_uffd::snapshot_seals(-1));
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn snapshot_page_offsets_eof_and_sealed_writes_match() {
        let len = 2 * PAGE_BYTES as u64;
        let file = allocate_snapshot(len, false).unwrap();
        let reference = rust_uffd::allocate_snapshot(len, false).unwrap();
        let mut written = [0u8; PAGE_BYTES];
        written[0] = 0x52;
        written[PAGE_BYTES - 1] = 0xef;
        snapshot_write_page(&file, 1, &written).unwrap();
        rust_uffd::snapshot_write_page(&reference, 1, &written).unwrap();
        seal_snapshot(file.as_raw_fd()).unwrap();
        rust_uffd::seal_snapshot(reference.as_raw_fd()).unwrap();
        let mut actual = [0u8; PAGE_BYTES];
        let mut expected = [0u8; PAGE_BYTES];
        for index in [1, 0] {
            snapshot_read_page(&file, index, &mut actual).unwrap();
            rust_uffd::snapshot_read_page(&reference, index, &mut expected).unwrap();
            assert_eq!(actual, expected);
        }
        assert_eq!(
            snapshot_read_page(&file, 2, &mut actual).unwrap_err(),
            rust_uffd::snapshot_read_page(&reference, 2, &mut expected).unwrap_err(),
        );
        assert_eq!(
            snapshot_write_page(&file, 1, &written).unwrap_err(),
            rust_uffd::snapshot_write_page(&reference, 1, &written).unwrap_err(),
        );
    }

    #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
    use super::uffd_port::SharedWriter;
    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    use RustWriter as SharedWriter;

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    struct RustWriter {
        base: usize,
        len: usize,
    }

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    impl RustWriter {
        fn new(file: &std::fs::File, len: usize) -> Result<Self, UffdError> {
            let base = rust_mmap(len, Mapping::SharedWriter, file.as_raw_fd())?;
            Ok(Self { base, len })
        }

        fn write_page(&mut self, index: usize, page: &[u8; PAGE_BYTES]) -> Result<(), UffdError> {
            if index >= self.len / PAGE_BYTES {
                return Err(UffdError::InvalidRegion);
            }
            // SAFETY: the entire page lies in this exclusive mapping of
            // len bytes. The caller provides a separate source buffer.
            unsafe {
                std::ptr::copy_nonoverlapping(
                    page.as_ptr(),
                    (self.base + index * PAGE_BYTES) as *mut u8,
                    PAGE_BYTES,
                );
            }
            Ok(())
        }
    }

    #[cfg(any(test, not(all(feature = "vesper-port", target_arch = "x86_64"))))]
    impl Drop for RustWriter {
        fn drop(&mut self) {
            // SAFETY: unmaps exactly the mapping made in new.
            unsafe { libc::munmap(self.base as *mut libc::c_void, self.len) };
        }
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    fn mapped_snapshot_respects_page_bounds_and_releases_before_sealing() {
        // Use ordinary shmem here so even hosts with an empty huge-page
        // pool execute both shared writers and compare every byte.
        const PAGES: usize = 3;
        let len = PAGES * PAGE_BYTES;
        let file = allocate_snapshot(len as u64, false).unwrap();
        let reference = rust_uffd::allocate_snapshot(len as u64, false).unwrap();
        {
            let mut writer = SharedWriter::new(&file, len).unwrap();
            let mut other = RustWriter::new(&reference, len).unwrap();
            let page = [0xa7; PAGE_BYTES];
            for index in [PAGES - 1, 0, PAGES, usize::MAX] {
                let result = writer.write_page(index, &page);
                assert_eq!(result, other.write_page(index, &page));
                assert_eq!(result.is_ok(), index < PAGES);
            }
            let error = seal_snapshot(file.as_raw_fd()).unwrap_err();
            assert_eq!(
                error,
                rust_uffd::seal_snapshot(reference.as_raw_fd()).unwrap_err()
            );
        }
        seal_snapshot(file.as_raw_fd()).unwrap();
        rust_uffd::seal_snapshot(reference.as_raw_fd()).unwrap();
        let mut actual = [0; PAGE_BYTES];
        let mut expected = [0; PAGE_BYTES];
        for index in 0..PAGES {
            snapshot_read_page(&file, index, &mut actual).unwrap();
            rust_uffd::snapshot_read_page(&reference, index, &mut expected).unwrap();
            assert_eq!(actual, expected);
            assert_eq!(actual, [if index == 1 { 0 } else { 0xa7 }; PAGE_BYTES]);
        }
    }

    #[test]
    fn preferred_allocation_validates_size_and_never_replays_source_failure() {
        for pages in [0, MAX_LAZY_PAGES + 1, usize::MAX] {
            assert_eq!(
                SealedMemfd::build_preferring_huge(pages, |_, _| unreachable!()).unwrap_err(),
                UffdError::InvalidRegion
            );
        }
        let mut seen = Vec::new();
        let result = SealedMemfd::build_preferring_huge(PAGES_PER_HUGE_PAGE, |page, _| {
            seen.push(page);
            if page == 1 {
                Err(Error::CorruptObject)
            } else {
                Ok(false)
            }
        });
        assert_eq!(
            result.unwrap_err(),
            UffdError::Source {
                index: 1,
                error: Error::CorruptObject
            }
        );
        assert_eq!(seen, [0, 1]);
    }

    /// A memfd holding a frozen snapshot, sealed against writes, growth and
    /// shrinking (and against further sealing). Many [`MinorRegion`]s map it
    /// `MAP_PRIVATE` and share its page-cache pages until they write.
    #[derive(Debug)]
    pub struct SealedMemfd {
        file: std::fs::File,
        pages: usize,
        huge: bool,
    }

    /// Fills page `index`; `false` leaves it zero.
    type PageFill<'a> = dyn FnMut(usize, &mut [u8; PAGE_BYTES]) -> Result<bool, Error> + 'a;

    impl SealedMemfd {
        /// Builds the memfd from `fill(index, page)`, which writes page
        /// `index` into the buffer (zeroed beforehand) or fails.
        pub fn build(
            pages: usize,
            mut fill: impl FnMut(usize, &mut [u8; PAGE_BYTES]) -> Result<bool, Error>,
        ) -> Result<Self, UffdError> {
            Self::build_with(pages, false, &mut fill)
        }

        /// [`SealedMemfd::build`] backed by 2 MiB huge pages
        /// (`MFD_HUGETLB | MFD_HUGE_2MB`): `pages` (4 KiB pages) must be a
        /// whole number of huge pages. Where the kernel has no hugetlbfs or
        /// the pool has too few free pages this is
        /// [`crate::host::Unavailable::HugePages`]; regions over it fault and prefetch 2
        /// MiB at a time.
        pub fn build_huge(
            pages: usize,
            mut fill: impl FnMut(usize, &mut [u8; PAGE_BYTES]) -> Result<bool, Error>,
        ) -> Result<Self, UffdError> {
            Self::build_with(pages, true, &mut fill)
        }

        /// Huge pages where the host allows them (a whole number of 2 MiB
        /// pages and a pool that can hold them), 4 KiB pages otherwise.
        pub fn build_preferring_huge(
            pages: usize,
            mut fill: impl FnMut(usize, &mut [u8; PAGE_BYTES]) -> Result<bool, Error>,
        ) -> Result<Self, UffdError> {
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            {
                let len = pages
                    .checked_mul(PAGE_BYTES)
                    .ok_or(UffdError::InvalidRegion)?;
                let (fd, huge) = super::uffd_port::allocate_preferred(len as u64)?;
                Self::populate(pages, huge, snapshot_file(fd)?, &mut fill)
            }
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            {
                if pages.is_multiple_of(PAGES_PER_HUGE_PAGE) {
                    match Self::build_with(pages, true, &mut fill) {
                        Err(UffdError::Unavailable(Unavailable::HugePages { .. })) => {}
                        other => return other,
                    }
                }
                Self::build_with(pages, false, &mut fill)
            }
        }

        fn build_with(
            pages: usize,
            huge: bool,
            fill: &mut PageFill<'_>,
        ) -> Result<Self, UffdError> {
            if pages == 0
                || pages > MAX_LAZY_PAGES
                || (huge && !pages.is_multiple_of(PAGES_PER_HUGE_PAGE))
            {
                return Err(UffdError::InvalidRegion);
            }
            let len = (pages * PAGE_BYTES) as u64;
            let file = allocate_snapshot(len, huge)?;
            Self::populate(pages, huge, file, fill)
        }

        fn populate(
            pages: usize,
            huge: bool,
            file: std::fs::File,
            fill: &mut PageFill<'_>,
        ) -> Result<Self, UffdError> {
            let mut page = Box::new([0u8; PAGE_BYTES]);
            // hugetlbfs has no write(2). Its writable mapping must
            // be released on every exit and before applying F_SEAL_WRITE.
            let mut writer = if huge {
                Some(SharedWriter::new(&file, pages * PAGE_BYTES)?)
            } else {
                None
            };
            for index in 0..pages {
                page.fill(0);
                let nonzero =
                    fill(index, &mut page).map_err(|error| UffdError::Source { index, error })?;
                if nonzero {
                    if let Some(mapping) = &mut writer {
                        mapping.write_page(index, &page)?;
                    } else {
                        snapshot_write_page(&file, index, &page)?;
                    }
                }
            }
            drop(writer);
            seal_snapshot(file.as_raw_fd())?;
            Ok(Self { file, pages, huge })
        }
        /// Backed by 2 MiB huge pages.
        pub fn is_huge(&self) -> bool {
            self.huge
        }

        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        pub(crate) fn from_resident(
            view: &[Option<&[u8; PAGE_BYTES]>],
            prefer_huge: bool,
        ) -> Result<Self, UffdError> {
            let (fd, huge) = super::uffd_port::snapshot_resident(view, prefer_huge)?;
            Ok(Self {
                file: snapshot_file(fd)?,
                pages: view.len(),
                huge,
            })
        }

        /// A sealed copy of `source` (e.g. a CAS slot).
        pub fn from_source<S: PageSource>(source: &S) -> Result<Self, UffdError> {
            let pages = source.page_count();
            if pages == 0 || pages > MAX_LAZY_PAGES {
                return Err(UffdError::InvalidRegion);
            }
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            if let Some(view) = source.resident_pages() {
                if view.len() != pages {
                    return Err(UffdError::InvalidRegion);
                }
                return Self::from_resident(&view, false);
            }
            Self::build(pages, |i, page| {
                let fill = source.fill(i)?;
                Ok(match fill.bytes() {
                    Some(b) => {
                        page.copy_from_slice(b);
                        true
                    }
                    None => false,
                })
            })
        }
        pub fn page_count(&self) -> usize {
            self.pages
        }
        /// The seals the kernel reports (`F_GET_SEALS`).
        pub fn seals(&self) -> Result<u32, UffdError> {
            snapshot_seals(self.file.as_raw_fd())
        }
        /// Reads page `index` with `pread` (never through a mapping).
        pub fn read_page(&self, index: usize) -> Result<Box<[u8; PAGE_BYTES]>, UffdError> {
            if index >= self.pages {
                return Err(UffdError::InvalidRegion);
            }
            let mut out = Box::new([0u8; PAGE_BYTES]);
            snapshot_read_page(&self.file, index, &mut out)?;
            Ok(out)
        }
        /// Attempts a write to the sealed file; returns the errno it gets
        /// (`EPERM` while sealed). For tests of the seal.
        pub fn try_write(&self) -> Option<i32> {
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            {
                super::uffd_port::snapshot_try_write(self.file.as_raw_fd())
            }
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            {
                self.file
                    .write_at(&[1], 0)
                    .err()
                    .and_then(|e| e.raw_os_error())
            }
        }
        /// Attempts a writable shared mapping; returns the errno (`EPERM`).
        pub fn try_map_shared_writable(&self) -> Option<i32> {
            match SharedWriter::new(&self.file, PAGE_BYTES) {
                Ok(_) => None,
                Err(UffdError::Os { errno, .. }) => Some(errno),
                Err(_) => Some(0),
            }
        }
    }

    /// A `MAP_PRIVATE` mapping of a [`SealedMemfd`] registered for MINOR
    /// faults. A first touch of a page is resolved with `UFFDIO_CONTINUE`,
    /// which maps the memfd's existing page-cache page: no copy, and every
    /// region over the same memfd shares that physical page. A write then
    /// takes an ordinary copy-on-write fault and makes the page private to
    /// this region; the memfd (and every other region) is unchanged.
    #[derive(Debug)]
    pub struct MinorRegion {
        reg: Registered,
        memfd: Arc<SealedMemfd>,
    }

    impl MinorRegion {
        /// On a huge-page memfd the private mapping reserves its
        /// copy-on-write pages up front (no `MAP_NORESERVE`), so an exhausted
        /// pool is an `mmap` error here rather than `SIGBUS` on a later write.
        pub fn map_private(memfd: &Arc<SealedMemfd>) -> Result<Self, UffdError> {
            let kind = if memfd.huge {
                Mapping::PrivateCopy
            } else {
                Mapping::LazyCopy
            };
            let reg = Registered::new(memfd.pages, kind, memfd.file.as_raw_fd())?;
            Ok(Self {
                reg,
                memfd: Arc::clone(memfd),
            })
        }
        pub fn page_count(&self) -> usize {
            self.reg.pages
        }
        pub fn route(&self) -> UffdRoute {
            self.reg.route
        }
        pub fn memfd(&self) -> &Arc<SealedMemfd> {
            &self.memfd
        }
        /// Serves minor faults with `UFFDIO_CONTINUE` while `touch` runs.
        pub fn serve<R, F>(&self, fault_budget: u64, touch: F) -> Result<(R, UffdStats), UffdError>
        where
            F: FnOnce(&Toucher<'_>) -> R,
        {
            self.serve_recording(fault_budget, touch)
                .map(|(r, s, _)| (r, s))
        }
        pub fn serve_recording<R, F>(
            &self,
            fault_budget: u64,
            touch: F,
        ) -> Result<(R, UffdStats, Vec<usize>), UffdError>
        where
            F: FnOnce(&Toucher<'_>) -> R,
        {
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            {
                self.reg.exclusive(|stop| {
                    super::uffd_port::run_reader(
                        self.reg.fault_session(stop, fault_budget),
                        &self.reg.unregistered,
                        &[],
                        || touch(&self.reg.toucher()),
                    )
                })
            }
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            {
                let server = &ContinueShared {
                    granule: self.reg.granule as u64,
                };
                self.reg.serve(server, fault_budget, touch)
            }
        }
        /// Maps each coalesced range with one `UFFDIO_CONTINUE` before any touch.
        /// Already mapped pages are retried one granule at a time. On a
        /// huge-page memfd each run is widened to whole 2 MiB pages, and the
        /// counts are of the 4 KiB pages mapped.
        pub fn prefetch(&self, hot: &HotSet) -> Result<UffdStats, UffdError> {
            if hot.page_count() != self.reg.pages || self.reg.unregistered.load(Ordering::SeqCst) {
                return Err(UffdError::InvalidRegion);
            }
            #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
            {
                super::uffd_port::prefetch_minor(
                    self.reg.fd.as_raw_fd(),
                    self.reg.base,
                    self.reg.len,
                    self.reg.granule,
                    hot,
                )
            }
            #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
            {
                self.rust_prefetch(hot)
            }
        }

        #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
        fn rust_prefetch(&self, hot: &HotSet) -> Result<UffdStats, UffdError> {
            let fd = self.reg.fd.as_raw_fd();
            let per = self.reg.granule / PAGE_BYTES;
            let mut stats = UffdStats::default();
            // Granule-aligned runs (4 KiB granules leave the runs unchanged).
            let mut ranges: Vec<(usize, usize)> = Vec::new();
            for run in hot
                .runs(PREFETCH_BATCH_PAGES)
                .map_err(|_| UffdError::InvalidRegion)?
            {
                let first = run.start / per * per;
                let end = (run.start + run.pages).div_ceil(per) * per;
                match ranges.last_mut() {
                    Some(last) if last.1 >= first => last.1 = last.1.max(end),
                    _ => ranges.push((first, end)),
                }
            }
            for (first, end) in ranges {
                let pages = end - first;
                let start = self.reg.page_address(first);
                let (mapped, raced) =
                    prefetch_range(fd, start, pages * PAGE_BYTES, self.reg.granule, None).map_err(
                        |errno| UffdError::Os {
                            op: "UFFDIO_CONTINUE (prefetch)",
                            errno,
                        },
                    )?;
                stats.continued += mapped;
                stats.prefetched += mapped;
                stats.raced += raced;
            }
            Ok(stats)
        }
        /// Bytes one fault maps (4 KiB, or 2 MiB over a huge-page memfd).
        pub fn fault_granule(&self) -> usize {
            self.reg.granule
        }
        /// Physical frame of page `index`, from `/proc/self/pagemap`. Two
        /// regions report the same frame for a page they share. `None` if the
        /// page is not mapped yet or the kernel hides frame numbers
        /// (unprivileged processes read zeros).
        pub fn frame_number(&self, index: usize) -> Option<u64> {
            (index < self.reg.pages).then(|| frame_of(self.reg.page_address(index) as usize))?
        }
    }

    /// Bounds-checked access to a registered region for the touching thread.
    /// All accesses are atomic byte operations, so a racing fault-serving copy
    /// can never be observed as a torn Rust value.
    #[derive(Debug)]
    pub struct Toucher<'a> {
        base: usize,
        len: usize,
        _region: PhantomData<&'a ()>,
    }
    impl Toucher<'_> {
        pub fn len(&self) -> usize {
            self.len
        }
        pub fn is_empty(&self) -> bool {
            self.len == 0
        }

        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        fn region(&self) -> super::host_binding::TouchRegion {
            // The mapping remains live for 'a. Pass only its address to
            // Vesper, since the server may populate it during any touch.
            super::host_binding::TouchRegion {
                base: self.base as u64,
                capacity: self.len as u64,
            }
        }
        /// First touch of a missing page blocks until the server fills it.
        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        pub fn read_u8(&self, offset: usize) -> Option<u8> {
            let mut byte = [0];
            super::host_binding::host_touch_read(self.region(), offset as u64, &mut byte)
                .then_some(byte[0])
        }
        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        pub fn write_u8(&self, offset: usize, value: u8) -> bool {
            self.write_bytes(offset, &[value])
        }
        /// An out-of-range write returns false and leaves the mapping unchanged.
        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        pub fn write_bytes(&self, offset: usize, bytes: &[u8]) -> bool {
            super::host_binding::host_touch_write(self.region(), offset as u64, bytes)
        }
        #[cfg(all(feature = "vesper-port", target_arch = "x86_64"))]
        pub fn read_page(&self, index: usize) -> Option<Box<[u8; PAGE_BYTES]>> {
            let mut page = Box::new([0; PAGE_BYTES]);
            super::host_binding::host_touch_page(self.region(), index as u64, &mut page[..])
                .then_some(page)
        }
    }

    #[cfg(test)]
    #[test]
    fn atomic_touches_match_individual_bytes_and_reject_whole_invalid_ranges() {
        const LEN: usize = PAGE_BYTES * 2;
        let storage = (0..LEN).map(|i| AtomicU8::new(i as u8)).collect::<Vec<_>>();
        let touch = Toucher {
            base: storage.as_ptr() as usize,
            len: LEN,
            _region: PhantomData,
        };
        let snapshot = || {
            storage
                .iter()
                .map(|b| b.load(Ordering::Acquire))
                .collect::<Vec<_>>()
        };
        let page = touch.read_page(0).unwrap();
        assert_eq!(page[..], snapshot()[..PAGE_BYTES]);
        assert!(touch.write_bytes(PAGE_BYTES - 1, &[0xaa, 0x55]));
        assert_eq!(storage[PAGE_BYTES - 1].load(Ordering::Acquire), 0xaa);
        assert_eq!(storage[PAGE_BYTES].load(Ordering::Acquire), 0x55);
        assert!(touch.write_u8(LEN - 1, 0xf1));
        assert_eq!(storage[LEN - 1].load(Ordering::Acquire), 0xf1);
        storage[LEN - 1].store(0x42, Ordering::Release);
        assert_eq!(touch.read_u8(LEN - 1), Some(0x42));
        let before = snapshot();
        assert_eq!(touch.read_page(1).unwrap()[..], before[PAGE_BYTES..]);
        assert!(touch.write_bytes(LEN, &[]));
        assert!(!touch.write_bytes(LEN - 1, &[1, 2]));
        assert!(!touch.write_bytes(LEN + 1, &[]));
        for offset in [LEN, usize::MAX] {
            assert_eq!(touch.read_u8(offset), None);
            assert!(!touch.write_u8(offset, 1));
            assert!(!touch.write_bytes(offset, &[0, 1]));
        }
        for index in [LEN / PAGE_BYTES, usize::MAX / PAGE_BYTES + 1, usize::MAX] {
            assert!(touch.read_page(index).is_none());
        }
        assert_eq!(snapshot(), before);
    }

    #[cfg(all(test, feature = "vesper-port", target_arch = "x86_64"))]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_atomic_page() {
        use std::hint::black_box;
        let storage = (0..PAGE_BYTES)
            .map(|_| AtomicU8::new(0))
            .collect::<Vec<_>>();
        let touch = Toucher {
            base: storage.as_ptr() as usize,
            len: PAGE_BYTES,
            _region: PhantomData,
        };
        let input = (0..PAGE_BYTES).map(|i| i as u8).collect::<Vec<_>>();
        let baseline = || {
            for (cell, &value) in storage.iter().zip(black_box(&input)) {
                cell.store(value, Ordering::Release);
            }
            let mut page = Box::new([0; PAGE_BYTES]);
            for (value, cell) in page.iter_mut().zip(&storage) {
                *value = cell.load(Ordering::Acquire);
            }
            page
        };
        let candidate = || {
            assert!(touch.write_bytes(0, black_box(&input)));
            touch.read_page(0).unwrap()
        };
        assert_eq!(baseline()[..], input);
        for cell in &storage {
            cell.store(0, Ordering::Release);
        }
        assert_eq!(candidate()[..], input);
        crate::port_abba::gate(
            "atomic_page",
            || u64::from(black_box(baseline())[PAGE_BYTES - 1]),
            || u64::from(black_box(candidate())[PAGE_BYTES - 1]),
        );
    }

    #[cfg(not(all(feature = "vesper-port", target_arch = "x86_64")))]
    impl Toucher<'_> {
        fn byte(&self, offset: usize) -> Option<&AtomicU8> {
            if offset >= self.len {
                return None;
            }
            // SAFETY: in bounds of the live mapping borrowed through 'a; u8 has
            // alignment 1; this module only accesses it atomically.
            Some(unsafe { AtomicU8::from_ptr((self.base + offset) as *mut u8) })
        }
        /// First touch of a missing page blocks until the server fills it.
        pub fn read_u8(&self, offset: usize) -> Option<u8> {
            self.byte(offset).map(|b| b.load(Ordering::Acquire))
        }
        pub fn write_u8(&self, offset: usize, value: u8) -> bool {
            self.byte(offset)
                .map(|b| b.store(value, Ordering::Release))
                .is_some()
        }
        /// Writes `bytes` at `offset`; false (and nothing written) if out of range.
        pub fn write_bytes(&self, offset: usize, bytes: &[u8]) -> bool {
            if offset.checked_add(bytes.len()).is_none_or(|e| e > self.len) {
                return false;
            }
            for (i, &b) in bytes.iter().enumerate() {
                self.write_u8(offset + i, b);
            }
            true
        }
        pub fn read_page(&self, index: usize) -> Option<Box<[u8; PAGE_BYTES]>> {
            let start = index.checked_mul(PAGE_BYTES)?;
            if start.checked_add(PAGE_BYTES)? > self.len {
                return None;
            }
            let mut out = Box::new([0u8; PAGE_BYTES]);
            for (i, slot) in out.iter_mut().enumerate() {
                *slot = self.read_u8(start + i)?;
            }
            Some(out)
        }
    }
}

#[cfg(feature = "seccomp")]
pub use seccomp_install::*;
#[cfg(feature = "seccomp")]
mod seccomp_install {
    use crate::host::Unavailable;
    use crate::seccomp::SockFilter;

    #[repr(C)]
    struct SockFprog {
        len: libc::c_ushort,
        filter: *const SockFilterC,
    }
    #[repr(C)]
    struct SockFilterC {
        code: u16,
        jt: u8,
        jf: u8,
        k: u32,
    }
    const SECCOMP_SET_MODE_FILTER: libc::c_ulong = 1;

    /// Installs `program` on the calling thread (inherited by threads it
    /// creates later) after setting `PR_SET_NO_NEW_PRIVS`. Irreversible for
    /// this thread.
    pub fn install_seccomp(program: &[SockFilter]) -> Result<(), Unavailable> {
        crate::seccomp::validate(program).map_err(|_| Unavailable::KernelRefused {
            op: "seccomp program validation",
            errno: libc::EINVAL,
        })?;
        let raw: Vec<SockFilterC> = program
            .iter()
            .map(|i| SockFilterC {
                code: i.code,
                jt: i.jt,
                jf: i.jf,
                k: i.k,
            })
            .collect();
        let prog = SockFprog {
            len: raw.len() as libc::c_ushort,
            filter: raw.as_ptr(),
        };
        // SAFETY: prctl with integer arguments only.
        if unsafe { libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) } < 0 {
            return Err(Unavailable::KernelRefused {
                op: "PR_SET_NO_NEW_PRIVS",
                errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
            });
        }
        // SAFETY: `prog` points to `raw`, a live array of `len` sock_filter
        // records, for the duration of the call; the kernel copies it.
        let r = unsafe {
            libc::syscall(
                libc::SYS_seccomp,
                SECCOMP_SET_MODE_FILTER,
                0 as libc::c_ulong,
                &raw const prog,
            )
        };
        if r < 0 {
            return Err(Unavailable::KernelRefused {
                op: "seccomp(SECCOMP_SET_MODE_FILTER)",
                errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
            });
        }
        Ok(())
    }

    /// A system call for probing an installed filter.
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum SeccompProbe {
        Getpid,
        /// `socket(AF_INET, SOCK_STREAM, 0)`; a returned descriptor is closed.
        Socket,
        /// `ioctl(-1, request, 0)`: reaches the filter, then fails `EBADF`.
        Ioctl(u32),
    }

    /// Runs `probe` and returns its result or `-errno`.
    pub fn seccomp_probe(probe: SeccompProbe) -> i64 {
        // SAFETY: each call takes plain integers and names no memory; a
        // socket descriptor it creates is closed below.
        let r = unsafe {
            match probe {
                SeccompProbe::Getpid => libc::syscall(libc::SYS_getpid),
                SeccompProbe::Socket => {
                    libc::syscall(libc::SYS_socket, libc::AF_INET, libc::SOCK_STREAM, 0)
                }
                SeccompProbe::Ioctl(request) => {
                    libc::syscall(libc::SYS_ioctl, -1, libc::c_ulong::from(request), 0)
                }
            }
        };
        if r < 0 {
            return -i64::from(std::io::Error::last_os_error().raw_os_error().unwrap_or(0));
        }
        if probe == SeccompProbe::Socket {
            // SAFETY: closes the descriptor socket(2) just returned to us.
            unsafe { libc::close(r as libc::c_int) };
        }
        r
    }
}

/// I/O port the test guest writes to.
#[cfg(all(feature = "kvm", target_arch = "x86_64"))]
pub const GUEST_PORT: u16 = 0x10;
#[cfg(all(feature = "kvm", target_arch = "x86_64"))]
const GUEST_VM_ID: u64 = 1;
#[cfg(all(feature = "kvm", target_arch = "x86_64"))]
const PVH_VM_ID: u64 = 2;

#[cfg(all(feature = "kvm", feature = "vesper-port", target_arch = "x86_64"))]
#[path = "port/kvm.rs"]
mod kvm_port;
#[cfg(all(feature = "kvm", feature = "vesper-port", target_arch = "x86_64"))]
pub use kvm_port::*;

#[cfg(all(feature = "kvm", not(feature = "vesper-port"), target_arch = "x86_64"))]
pub use kvm::*;
#[cfg(all(
    feature = "kvm",
    any(test, not(feature = "vesper-port")),
    target_arch = "x86_64"
))]
mod kvm {
    use super::{GUEST_PORT, GUEST_VM_ID, PVH_VM_ID};
    use crate::host::{GuestRun, KvmError, PvhGuestRun, Unavailable};
    use crate::pvh::{BootCpuState, SegmentState};
    use crate::slot_plan::{KVM_MEM_READONLY, KvmHostLimits, KvmSlotPlan, PlannedRegion};
    use kvm_bindings::kvm_userspace_memory_region;
    use kvm_ioctls::{Cap, Kvm, VcpuExit};

    const CODE_GPA: u64 = 0x1000;
    const DATA_GPA: u64 = 0x2000;
    const EXIT_BUDGET: u32 = 16;
    /// The only `KVM_GET_API_VERSION` answer KVM gives.
    const KVM_API_VERSION: i32 = 12;
    /// Every x86_64 CPU has MAXPHYADDR >= 36.
    const MIN_GUEST_PHYS_BITS: u8 = 36;
    /// The PVH run's RAM (from GPA 0) and its kernel's entry point.
    const PVH_RAM_BYTES: u64 = 2 << 20;
    const PVH_ENTRY_GPA: u32 = 0x10_0000;

    fn open() -> Result<Kvm, Unavailable> {
        if !std::path::Path::new("/dev/kvm").exists() {
            return Err(Unavailable::DeviceAbsent { path: "/dev/kvm" });
        }
        let kvm = Kvm::new().map_err(|e| Unavailable::KernelRefused {
            op: "open /dev/kvm",
            errno: e.errno(),
        })?;
        if kvm.get_api_version() != KVM_API_VERSION {
            return Err(Unavailable::MissingFeature("KVM API version 12"));
        }
        Ok(kvm)
    }
    fn limits(kvm: &Kvm) -> KvmHostLimits {
        KvmHostLimits {
            max_slots: u32::try_from(kvm.get_nr_memslots()).unwrap_or(u32::MAX),
            readonly_mem: kvm.check_extension(Cap::ReadonlyMem),
            guest_phys_bits: MIN_GUEST_PHYS_BITS,
        }
    }

    /// Opens `/dev/kvm` and reads the limits a slot plan is verified against.
    pub fn probe_kvm() -> Result<KvmHostLimits, Unavailable> {
        open().map(|kvm| limits(&kvm))
    }

    struct GuestMem {
        addr: *mut u8,
    }
    impl GuestMem {
        fn page() -> Result<Self, KvmError> {
            // SAFETY: a fresh anonymous mapping; no existing memory is affected.
            let addr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    crate::PAGE_BYTES,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                    -1,
                    0,
                )
            };
            if addr == libc::MAP_FAILED {
                return Err(KvmError::Kvm {
                    op: "mmap",
                    errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
                });
            }
            Ok(Self { addr: addr.cast() })
        }
        fn write(&mut self, bytes: &[u8]) {
            assert!(bytes.len() <= crate::PAGE_BYTES);
            // SAFETY: `addr` is a live, writable, page-sized mapping we own and
            // no guest is running against it yet.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), self.addr, bytes.len()) };
        }
    }
    impl Drop for GuestMem {
        fn drop(&mut self) {
            // SAFETY: unmaps exactly the page mapped in `page`.
            unsafe { libc::munmap(self.addr.cast(), crate::PAGE_BYTES) };
        }
    }

    fn kvm_err(op: &'static str) -> impl Fn(kvm_ioctls::Error) -> KvmError {
        move |e| KvmError::Kvm {
            op,
            errno: e.errno(),
        }
    }

    /// Boots a one-vCPU real-mode guest whose code page is private RAM at GPA
    /// 0x1000 and whose data page is a read-only slot at 0x2000 holding
    /// `value`. The guest runs `mov al, [0x2000]; out 0x10, al; hlt`. The slot
    /// plan is verified against the probed limits before any memory ioctl.
    pub fn run_port_write_guest(value: u8) -> Result<GuestRun, KvmError> {
        // Guest memory is declared first so it outlives the VM and vCPU.
        let mut code = GuestMem::page()?;
        let mut data = GuestMem::page()?;
        let kvm = open()?;
        let host = limits(&kvm);
        if !host.readonly_mem {
            return Err(Unavailable::MissingFeature("KVM_CAP_READONLY_MEM").into());
        }
        // mov al, [DATA_GPA]; out GUEST_PORT, al; hlt (real mode)
        let [data_lo, data_hi] = (DATA_GPA as u16).to_le_bytes();
        code.write(&[0xA0, data_lo, data_hi, 0xE6, GUEST_PORT as u8, 0xF4]);
        data.write(&[value]);
        let plan = KvmSlotPlan::from_regions(
            GUEST_VM_ID,
            vec![
                PlannedRegion {
                    slot: 0,
                    flags: 0,
                    guest_phys_addr: CODE_GPA,
                    memory_size: crate::PAGE_SIZE_4K,
                    userspace_addr: code.addr as u64,
                },
                PlannedRegion {
                    slot: 1,
                    flags: KVM_MEM_READONLY,
                    guest_phys_addr: DATA_GPA,
                    memory_size: crate::PAGE_SIZE_4K,
                    userspace_addr: data.addr as u64,
                },
            ],
        )?
        .verify(&host)?;
        let vm = kvm.create_vm().map_err(kvm_err("KVM_CREATE_VM"))?;
        for r in plan.regions() {
            let region = kvm_userspace_memory_region {
                slot: r.slot,
                flags: r.flags,
                guest_phys_addr: r.guest_phys_addr,
                memory_size: r.memory_size,
                userspace_addr: r.userspace_addr,
            };
            // SAFETY: the verified plan names only `code` and `data`, live
            // page mappings that outlive `vm` (declared before it).
            unsafe { vm.set_user_memory_region(region) }
                .map_err(kvm_err("KVM_SET_USER_MEMORY_REGION"))?;
        }
        let mut vcpu = vm.create_vcpu(0).map_err(kvm_err("KVM_CREATE_VCPU"))?;
        let mut sregs = vcpu.get_sregs().map_err(kvm_err("KVM_GET_SREGS"))?;
        sregs.cs.base = 0;
        sregs.cs.selector = 0;
        sregs.ds.base = 0;
        sregs.ds.selector = 0;
        vcpu.set_sregs(&sregs).map_err(kvm_err("KVM_SET_SREGS"))?;
        let mut regs = vcpu.get_regs().map_err(kvm_err("KVM_GET_REGS"))?;
        regs.rip = CODE_GPA;
        regs.rflags = crate::pvh::RFLAGS_RESERVED;
        vcpu.set_regs(&regs).map_err(kvm_err("KVM_SET_REGS"))?;
        let mut seen: Option<(u16, u8)> = None;
        let mut exits = 0u32;
        loop {
            exits += 1;
            if exits > EXIT_BUDGET {
                return Err(KvmError::ExitBudget);
            }
            match vcpu.run() {
                Ok(VcpuExit::IoOut(port, bytes)) => {
                    let first = *bytes
                        .first()
                        .ok_or_else(|| KvmError::UnexpectedExit("empty IoOut".into()))?;
                    seen = Some((port, first));
                }
                Ok(VcpuExit::Hlt) => break,
                Ok(other) => return Err(KvmError::UnexpectedExit(format!("{other:?}"))),
                Err(e) if e.errno() == libc::EINTR => {}
                Err(e) => {
                    return Err(KvmError::Kvm {
                        op: "KVM_RUN",
                        errno: e.errno(),
                    });
                }
            }
        }
        let (port, value) =
            seen.ok_or_else(|| KvmError::UnexpectedExit("halted without port write".into()))?;
        Ok(GuestRun {
            port,
            value,
            exits,
            plan,
        })
    }

    fn kvm_segment(s: &SegmentState) -> kvm_bindings::kvm_segment {
        kvm_bindings::kvm_segment {
            base: s.base,
            limit: s.limit,
            selector: s.selector,
            type_: s.kind,
            present: u8::from(s.present),
            dpl: s.dpl,
            db: u8::from(s.db),
            s: u8::from(s.s),
            l: u8::from(s.l),
            g: u8::from(s.g),
            avl: 0,
            unusable: 0,
            padding: 0,
        }
    }

    /// Guest RAM for the PVH run: an anonymous mapping of `len` bytes.
    struct GuestRam {
        addr: *mut u8,
        len: usize,
    }
    impl GuestRam {
        fn new(bytes: &[u8]) -> Result<Self, KvmError> {
            let len = bytes.len();
            // SAFETY: a fresh anonymous mapping; no existing memory is affected.
            let addr = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                    -1,
                    0,
                )
            };
            if addr == libc::MAP_FAILED {
                return Err(KvmError::Kvm {
                    op: "mmap",
                    errno: std::io::Error::last_os_error().raw_os_error().unwrap_or(0),
                });
            }
            // SAFETY: `addr` is a live writable mapping of `len` bytes we own;
            // no guest runs against it yet.
            unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), addr.cast(), len) };
            Ok(Self {
                addr: addr.cast(),
                len,
            })
        }
    }
    impl Drop for GuestRam {
        fn drop(&mut self) {
            // SAFETY: unmaps exactly the mapping made in `new`.
            unsafe { libc::munmap(self.addr.cast(), self.len) };
        }
    }

    /// Boots a PVH ELF through [`crate::pvh`] on one vCPU: 2 MiB of RAM at
    /// GPA 0, the entry code at 1 MiB reads `hvm_start_info.magic` and
    /// `.version` through `EBX` and writes their low bytes to port 0x10, then
    /// halts. Every port byte is returned, in order.
    pub fn run_pvh_guest() -> Result<PvhGuestRun, KvmError> {
        let kvm = open()?;
        let host = limits(&kvm);
        let mut memory = crate::guest_mem::GuestMemory::new(&[(0, PVH_RAM_BYTES)])
            .map_err(|e| KvmError::UnexpectedExit(format!("{e:?}")))?;
        // mov eax,[ebx]; out 0x10,al; mov eax,[ebx+4]; out 0x10,al; hlt
        let port = GUEST_PORT as u8;
        let code = [0x8B, 0x03, 0xE6, port, 0x8B, 0x43, 0x04, 0xE6, port, 0xF4];
        let elf = crate::pvh::build_test_pvh_elf(PVH_ENTRY_GPA, &code);
        let image = crate::pvh::parse_pvh_elf(&elf, &memory)
            .map_err(|e| KvmError::UnexpectedExit(format!("{e:?}")))?;
        let boot: BootCpuState = crate::pvh::load_pvh(&image, &elf, &mut memory, "console=none")
            .map_err(|e| KvmError::UnexpectedExit(format!("{e:?}")))?;
        let (gpa, bytes) = memory.region_bytes(0).expect("one region");
        let ram = GuestRam::new(bytes)?;
        let plan = KvmSlotPlan::from_regions(
            PVH_VM_ID,
            vec![PlannedRegion {
                slot: 0,
                flags: 0,
                guest_phys_addr: gpa,
                memory_size: ram.len as u64,
                userspace_addr: ram.addr as u64,
            }],
        )?
        .verify(&host)?;
        let vm = kvm.create_vm().map_err(kvm_err("KVM_CREATE_VM"))?;
        for r in plan.regions() {
            let region = kvm_userspace_memory_region {
                slot: r.slot,
                flags: r.flags,
                guest_phys_addr: r.guest_phys_addr,
                memory_size: r.memory_size,
                userspace_addr: r.userspace_addr,
            };
            // SAFETY: the verified plan names only `ram`, a live mapping that
            // outlives `vm` (declared before it).
            unsafe { vm.set_user_memory_region(region) }
                .map_err(kvm_err("KVM_SET_USER_MEMORY_REGION"))?;
        }
        let mut vcpu = vm.create_vcpu(0).map_err(kvm_err("KVM_CREATE_VCPU"))?;
        let mut sregs = vcpu.get_sregs().map_err(kvm_err("KVM_GET_SREGS"))?;
        sregs.cs = kvm_segment(&boot.cs);
        sregs.ds = kvm_segment(&boot.data);
        sregs.es = kvm_segment(&boot.data);
        sregs.fs = kvm_segment(&boot.data);
        sregs.gs = kvm_segment(&boot.data);
        sregs.ss = kvm_segment(&boot.data);
        sregs.tr = kvm_segment(&boot.tr);
        sregs.gdt.base = boot.gdt_base;
        sregs.gdt.limit = boot.gdt_limit;
        sregs.cr0 = boot.cr0;
        sregs.cr4 = boot.cr4;
        sregs.efer = boot.efer;
        vcpu.set_sregs(&sregs).map_err(kvm_err("KVM_SET_SREGS"))?;
        let mut regs = vcpu.get_regs().map_err(kvm_err("KVM_GET_REGS"))?;
        regs.rip = boot.rip;
        regs.rbx = boot.rbx;
        regs.rflags = boot.rflags;
        vcpu.set_regs(&regs).map_err(kvm_err("KVM_SET_REGS"))?;
        let mut port_bytes = Vec::new();
        let mut exits = 0u32;
        loop {
            exits += 1;
            if exits > EXIT_BUDGET {
                return Err(KvmError::ExitBudget);
            }
            match vcpu.run() {
                Ok(VcpuExit::IoOut(GUEST_PORT, bytes)) => {
                    port_bytes.push(
                        *bytes
                            .first()
                            .ok_or_else(|| KvmError::UnexpectedExit("empty IoOut".into()))?,
                    );
                }
                Ok(VcpuExit::Hlt) => break,
                Ok(other) => return Err(KvmError::UnexpectedExit(format!("{other:?}"))),
                Err(e) if e.errno() == libc::EINTR => {}
                Err(e) => {
                    return Err(KvmError::Kvm {
                        op: "KVM_RUN",
                        errno: e.errno(),
                    });
                }
            }
        }
        drop(vcpu);
        drop(vm);
        drop(ram);
        Ok(PvhGuestRun {
            port_bytes,
            exits,
            plan,
        })
    }
}
