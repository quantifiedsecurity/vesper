//! Route process-directed POSIX signals to the script's CLI thread.
use std::{io, mem::MaybeUninit, ptr};

pub(crate) struct SignalMask(libc::sigset_t);

impl SignalMask {
    pub(crate) fn block_exit_signals() -> io::Result<Self> {
        let mut signals = MaybeUninit::zeroed();
        // Some kernels write only the signal words they use.
        let mut previous = MaybeUninit::zeroed();
        // SAFETY: sigemptyset initializes signals. pthread_sigmask writes
        // the caller's previous mask on success.
        unsafe {
            if libc::sigemptyset(signals.as_mut_ptr()) != 0
                || libc::sigaddset(signals.as_mut_ptr(), libc::SIGINT) != 0
                || libc::sigaddset(signals.as_mut_ptr(), libc::SIGTERM) != 0
            {
                return Err(io::Error::last_os_error());
            }
            let error =
                libc::pthread_sigmask(libc::SIG_BLOCK, signals.as_ptr(), previous.as_mut_ptr());
            if error != 0 {
                return Err(io::Error::from_raw_os_error(error));
            }
            Ok(Self(previous.assume_init()))
        }
    }

    pub(crate) fn previous(&self) -> libc::sigset_t {
        self.0
    }

    pub(crate) fn restore(mask: &libc::sigset_t) -> io::Result<()> {
        // SAFETY: mask points to an initialized signal set, and a null
        // old mask pointer requests no previous mask.
        let error = unsafe { libc::pthread_sigmask(libc::SIG_SETMASK, mask, ptr::null_mut()) };
        if error == 0 {
            Ok(())
        } else {
            Err(io::Error::from_raw_os_error(error))
        }
    }
}

impl Drop for SignalMask {
    fn drop(&mut self) {
        let _ = Self::restore(&self.0);
    }
}
