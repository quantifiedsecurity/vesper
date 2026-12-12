//! A scheduler frame is live only between the two switches. Copy it while
//! parking, before the resumer can reuse its stack. Kernel copies avoid
//! creating Rust references to live frames, padding or guard pages.
use super::StackImage;
use std::cell::Cell;

const MAX_SCHEDULER_BYTES: usize = 256 * 1024;

thread_local! {
    static ACTIVE: Cell<Capture> = const { Cell::new(Capture { fiber_top: None, image: None }) };
}

// pthread reports the original thread stack even when the scheduler is
// itself a fiber. Bound nested copies by the outer fiber's real stack top.
#[derive(Default)]
pub(crate) struct Capture {
    fiber_top: Option<u64>,
    image: Option<Box<StackImage>>,
}

pub(crate) fn begin(enabled: bool, fiber_top: u64) -> Capture {
    ACTIVE
        .try_with(|active| {
            let previous = active.take();
            let image = enabled.then(|| {
                Box::new(StackImage {
                    saved_sp: 0,
                    top: previous.fiber_top.unwrap_or_else(stack_top),
                    bytes: Vec::new(),
                })
            });
            active.set(Capture {
                fiber_top: Some(fiber_top),
                image,
            });
            previous
        })
        .unwrap_or_default()
}

impl Capture {
    pub(crate) fn finish(self) -> Option<Box<StackImage>> {
        ACTIVE
            .try_with(|active| active.replace(self).image)
            .ok()
            .flatten()
            .filter(|s| !s.bytes.is_empty())
    }
}

pub(crate) fn capture_on_park(sp: u64) {
    // A thread-local destructor can run a fiber's cancellation path after
    // ACTIVE was destroyed. Skipping the optional capture is safe there.
    let _ = ACTIVE.try_with(|active| {
        let mut current = active.take();
        if let Some(image) = &mut current.image {
            let len = image.top.saturating_sub(sp).min(MAX_SCHEDULER_BYTES as u64) as usize;
            if len >= super::SWITCH_FRAME_BYTES {
                image.bytes.resize(len, 0);
                let copied = copy_stack(sp, &mut image.bytes);
                if copied >= super::SWITCH_FRAME_BYTES {
                    image.bytes.truncate(copied);
                    image.saved_sp = sp;
                    image.top = sp + copied as u64;
                } else {
                    image.bytes.clear();
                }
            }
        }
        active.set(current);
    });
}

#[cfg(target_os = "linux")]
fn stack_top() -> u64 {
    let mut attr = std::mem::MaybeUninit::uninit();
    let mut base = std::ptr::null_mut();
    let mut len = 0;
    // SAFETY: pthread initializes attr on success, then getstack writes the
    // bounds and destroy releases the attribute object.
    unsafe {
        if libc::pthread_getattr_np(libc::pthread_self(), attr.as_mut_ptr()) != 0 {
            return 0;
        }
        let ok = libc::pthread_attr_getstack(attr.as_ptr(), &mut base, &mut len);
        libc::pthread_attr_destroy(attr.as_mut_ptr());
        if ok != 0 {
            return 0;
        }
    }
    (base as u64).saturating_add(len as u64)
}

#[cfg(target_os = "linux")]
fn copy_stack(sp: u64, dest: &mut [u8]) -> usize {
    let local = libc::iovec {
        iov_base: dest.as_mut_ptr().cast(),
        iov_len: dest.len(),
    };
    let remote = libc::iovec {
        iov_base: sp as *mut _,
        iov_len: dest.len(),
    };
    // SAFETY: one initialized iovec per side. The kernel checks the source
    // range and writes no more than the destination slice's length.
    let n = unsafe { libc::process_vm_readv(libc::getpid(), &local, 1, &remote, 1, 0) };
    if n < 0 && std::io::Error::last_os_error().raw_os_error() == Some(libc::ENOSYS) {
        // Some Linux implementations provide procfs but no process_vm_readv.
        use std::os::unix::fs::FileExt;
        return std::fs::File::open("/proc/self/mem")
            .and_then(|me| me.read_at(dest, sp))
            .unwrap_or(0);
    }
    n.max(0) as usize
}

#[cfg(target_os = "macos")]
fn stack_top() -> u64 {
    // SAFETY: the thread is current.
    unsafe { libc::pthread_get_stackaddr_np(libc::pthread_self()) as u64 }
}

#[cfg(target_os = "macos")]
fn copy_stack(sp: u64, dest: &mut [u8]) -> usize {
    unsafe extern "C" {
        static mach_task_self_: libc::mach_port_t;
        fn mach_vm_read_overwrite(
            task: libc::mach_port_t,
            addr: u64,
            len: u64,
            data: u64,
            out: *mut u64,
        ) -> i32;
    }
    let mut n = 0;
    // SAFETY: Mach checks the source and the destination has len bytes.
    unsafe {
        mach_vm_read_overwrite(
            mach_task_self_,
            sp,
            dest.len() as u64,
            dest.as_mut_ptr() as u64,
            &mut n,
        )
    };
    n as usize
}

#[cfg(windows)]
fn stack_top() -> u64 {
    const TIB_STACK_BASE: usize = 8;
    let top: u64;
    // SAFETY: NT_TIB::StackBase is the active stack top before the switch.
    unsafe {
        std::arch::asm!("mov {}, gs:[{}]",out(reg) top,const TIB_STACK_BASE,options(nostack,preserves_flags,readonly))
    };
    top
}

#[cfg(windows)]
fn copy_stack(sp: u64, dest: &mut [u8]) -> usize {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    const CURRENT_PROCESS: isize = -1;
    let mut n = 0;
    // SAFETY: the system verifies the source, dest is writable for len bytes.
    unsafe {
        ReadProcessMemory(
            CURRENT_PROCESS as *mut _,
            sp as *const _,
            dest.as_mut_ptr().cast(),
            dest.len(),
            &mut n,
        )
    };
    n
}
