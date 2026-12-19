//! The calls the Vesper session runner makes into the fiber ABI (#8316).
//!
//! `vesper-fiber-abi` stays Rust: switching stacks is assembly. The runner
//! that decides what each park means (yield, read, an operation nobody
//! handles), reads the session's input and reports its exit is Vesper
//! (`vesper/src/lib.ves`); it holds a [`Session`] by an opaque handle and
//! drives the fiber through these functions only. The Rust side makes the
//! session, owns it for the whole run and drops it afterwards.
use crate::pulse::MAX_READ;
use std::{fs::File, io};
use vesper_fiber_abi::{
    Fiber, Parked, Resumption,
    fiber::{Exit, Outcome},
};

/// What a start or a resume reports.
pub(crate) const KIND_PARKED: u64 = 1;
pub(crate) const KIND_EXITED: u64 = 2;
pub(crate) const KIND_FAULT: u64 = 3;

/// `pulse_rt_session_resume` kinds, the fiber ABI's own numbers.
const RESUME_VALUE: u64 = 0;
const RESUME_ERROR: u64 = 1;

/// `pulse_rt_session_word` indices.
const WORD_OP: u64 = 0;
const WORD_ARG0: u64 = 1;
const WORD_ARG1: u64 = 2;
const WORD_DATA_LEN: u64 = 3;
const WORD_STATUS: u64 = 4;
const WORD_RESULT: u64 = 5;
const WORD_FIBER_ID: u64 = 6;
const WORD_EXIT_LEN: u64 = 7;
const WORD_ERROR_LEN: u64 = 8;
const WORD_STREAM: u64 = 9;
const WORD_HAS_FILE: u64 = 10;

/// The `errno` a read that could not run reports for an unreadable input.
const EIO: u64 = 5;
const EINTR: i32 = 4;
const EFAULT: u64 = 14;
const EINVAL: u64 = 22;

enum State {
    Fresh(Fiber),
    Parked(Parked),
    Exited(Exit),
    Gone,
}

/// One session's fiber, its input and the text of the last fault.
pub(crate) struct Session {
    state: State,
    file: Option<File>,
    /// A readiness driver rejects positional reads on a pipe or terminal; a
    /// regular file is read at an offset the runner keeps.
    stream: bool,
    buffer: Vec<u8>,
    error: String,
}

impl Session {
    pub(crate) fn new(fiber: Fiber, file: Option<File>) -> Self {
        let stream = file
            .as_ref()
            .is_some_and(|f| !f.metadata().is_ok_and(|m| m.is_file()));
        Self {
            state: State::Fresh(fiber),
            file,
            stream,
            buffer: Vec::new(),
            error: String::new(),
        }
    }

    pub(crate) fn handle(&mut self) -> u64 {
        std::ptr::from_mut(self) as usize as u64
    }

    fn settle(&mut self, outcome: Outcome) -> u64 {
        match outcome {
            Outcome::Parked(k) => {
                self.state = State::Parked(k);
                KIND_PARKED
            }
            Outcome::Exited(e) => {
                self.state = State::Exited(e);
                KIND_EXITED
            }
        }
    }

    fn fault(&mut self, reason: String) -> u64 {
        self.error = reason;
        KIND_FAULT
    }
}

/// # Safety
/// `handle` came from `Session::handle` and the session is alive and not
/// borrowed elsewhere; the runner calls from one thread.
unsafe fn session<'a>(handle: u64) -> &'a mut Session {
    // SAFETY: by the contract above.
    unsafe { &mut *(handle as usize as *mut Session) }
}

/// Start the fiber.
///
/// # Safety
/// `handle` is a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_start(handle: u64) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    match std::mem::replace(&mut s.state, State::Gone) {
        State::Fresh(fiber) => {
            let outcome = fiber.start();
            s.settle(outcome)
        }
        other => {
            s.state = other;
            s.fault("native session started twice".into())
        }
    }
}

/// Resume the parked fiber with a value or an errno.
///
/// # Safety
/// `handle` is a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_resume(handle: u64, kind: u64, word: u64) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    let State::Parked(k) = std::mem::replace(&mut s.state, State::Gone) else {
        return s.fault("native session resumed while not parked".into());
    };
    let evidence = k.request().evidence;
    let resumption = if kind == RESUME_ERROR {
        Resumption::error(evidence, word)
    } else {
        debug_assert_eq!(kind, RESUME_VALUE);
        Resumption::value(evidence, word)
    };
    match k.resume(resumption) {
        Ok(outcome) => s.settle(outcome),
        Err(rejected) => {
            let reason = format!("native resume rejected: {}", rejected.error);
            s.state = State::Parked(rejected.continuation);
            s.fault(reason)
        }
    }
}

/// One number about the session; see the `WORD_*` indices.
///
/// # Safety
/// `handle` is a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_word(handle: u64, which: u64) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    let request = match &s.state {
        State::Parked(k) => Some((k.request(), k.data().len() as u64)),
        _ => None,
    };
    let exit = match &s.state {
        State::Exited(e) => Some(e),
        _ => None,
    };
    match which {
        WORD_OP => request.map_or(0, |(r, _)| u64::from(r.op)),
        WORD_ARG0 => request.map_or(0, |(r, _)| r.arg0),
        WORD_ARG1 => request.map_or(0, |(r, _)| r.arg1),
        WORD_DATA_LEN => request.map_or(0, |(_, len)| len),
        WORD_STATUS => exit.map_or(0, |e| e.status),
        WORD_RESULT => exit.map_or(0, |e| e.result),
        WORD_FIBER_ID => match (&s.state, exit) {
            (_, Some(e)) => e.fiber_id,
            (State::Parked(k), None) => k.fiber_id(),
            (State::Fresh(f), None) => f.id(),
            _ => 0,
        },
        WORD_EXIT_LEN => exit.map_or(0, |e| e.data.len() as u64),
        WORD_ERROR_LEN => s.error.len() as u64,
        WORD_STREAM => u64::from(s.stream),
        WORD_HAS_FILE => u64::from(s.file.is_some()),
        _ => 0,
    }
}

fn copy_out(bytes: &[u8], buf: *mut u8, cap: usize) -> u64 {
    if bytes.len() <= cap && !bytes.is_empty() {
        // SAFETY: the caller's buffer holds `cap` bytes.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf, bytes.len()) };
    }
    bytes.len() as u64
}

/// Copy the exited fiber's data frame image out. Returns its length and
/// copies only when the buffer holds it all.
///
/// # Safety
/// `handle` is a live session handle; `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_exit_data(handle: u64, buf: *mut u8, cap: usize) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    match &s.state {
        State::Exited(e) => copy_out(&e.data, buf, cap),
        _ => 0,
    }
}

/// Copy the text of the last fault out, as `exit_data` does.
///
/// # Safety
/// `handle` is a live session handle; `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_error(handle: u64, buf: *mut u8, cap: usize) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    copy_out(s.error.as_bytes(), buf, cap)
}

/// Read up to `len` bytes of the session's input into its buffer, at
/// `offset` when `positional`. Returns the byte count, or `-errno`.
///
/// # Safety
/// `handle` is a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_read(
    handle: u64,
    offset: u64,
    positional: u64,
    len: u64,
) -> i64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    let Some(file) = s.file.as_ref() else {
        return -(EIO as i64);
    };
    debug_assert!(len <= MAX_READ);
    s.buffer.clear();
    s.buffer.resize(len as usize, 0);
    loop {
        let read = if positional != 0 {
            read_at(file, &mut s.buffer, offset)
        } else {
            io::Read::read(&mut &*file, &mut s.buffer)
        };
        match read {
            Ok(n) => return n as i64,
            Err(e) if e.raw_os_error() == Some(EINTR) => {}
            // An inherited nonblocking descriptor has nothing yet: wait for
            // it as the readiness drivers did, then read again.
            Err(e) if e.kind() == io::ErrorKind::WouldBlock && wait_readable(file) => {}
            Err(e) => return -e.raw_os_error().map_or(EIO as i64, i64::from),
        }
    }
}

/// `struct pollfd` and the `poll(2)` flag the wait needs.
#[cfg(unix)]
#[repr(C)]
struct PollFd {
    fd: i32,
    events: i16,
    revents: i16,
}

#[cfg(unix)]
const POLLIN: i16 = 1;
#[cfg(unix)]
const POLL_FOREVER: i32 = -1;

#[cfg(all(unix, target_vendor = "apple"))]
type PollCount = std::ffi::c_uint;
#[cfg(all(unix, not(target_vendor = "apple")))]
type PollCount = std::ffi::c_ulong;

#[cfg(unix)]
unsafe extern "C" {
    fn poll(fds: *mut PollFd, count: PollCount, timeout: i32) -> i32;
}

/// Block until `file` is readable (or hung up or in error, which the next read
/// reports). Returns false when waiting is not possible.
#[cfg(unix)]
fn wait_readable(file: &File) -> bool {
    use std::os::fd::AsRawFd;
    let mut fds = PollFd {
        fd: file.as_raw_fd(),
        events: POLLIN,
        revents: 0,
    };
    loop {
        // SAFETY: `fds` is one live `pollfd`.
        let ready = unsafe { poll(&raw mut fds, 1, POLL_FOREVER) };
        if ready >= 0 {
            return true;
        }
        if io::Error::last_os_error().raw_os_error() != Some(EINTR) {
            return false;
        }
    }
}

/// A Windows pipe read blocks; it never reports `WouldBlock`.
#[cfg(not(unix))]
fn wait_readable(_: &File) -> bool {
    false
}

#[cfg(unix)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::unix::fs::FileExt::read_at(file, buf, offset)
}

#[cfg(windows)]
fn read_at(file: &File, buf: &mut [u8], offset: u64) -> io::Result<usize> {
    std::os::windows::fs::FileExt::seek_read(file, buf, offset)
}

/// Copy `n` bytes of the last read into the data frame at `dest`. Returns 0,
/// or the errno of a destination outside the frame.
///
/// # Safety
/// `handle` is a live session handle.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_deliver(handle: u64, dest: u64, n: u64) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    let State::Parked(k) = &mut s.state else {
        return EINVAL;
    };
    let (Ok(dest), Ok(n)) = (usize::try_from(dest), usize::try_from(n)) else {
        return EFAULT;
    };
    let Some(end) = dest.checked_add(n) else {
        return EFAULT;
    };
    let (Some(bytes), Some(frame)) = (s.buffer.get(..n), k.data_mut().get_mut(dest..end)) else {
        return EFAULT;
    };
    frame.copy_from_slice(bytes);
    0
}
