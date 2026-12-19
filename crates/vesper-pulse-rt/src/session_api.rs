//! The calls the Vesper session runner makes into the fiber ABI (#8316).
//!
//! `vesper-fiber-abi` stays Rust: switching stacks is assembly. The runner
//! that decides what each park means (yield, read, an operation nobody
//! handles), reads the session's input and reports its exit is Vesper
//! (`vesper/src/lib.ves`); it holds a [`Session`] by an opaque handle and
//! drives the fiber through these functions only. The Rust side makes the
//! session, owns it for the whole run and drops it afterwards.
#[cfg(test)]
use std::fs::File;
use std::{
    cell::RefCell,
    io::{self, Write},
    panic::{AssertUnwindSafe, catch_unwind},
    rc::Rc,
};
use vesper_fiber_abi::{
    Fiber, FiberConfig, Parked, Resumption,
    evidence::{EvidenceRegistry, EvidenceVector, Installation},
    fiber::{EntryFn, Exit, Outcome},
};
use vesper_pulse::driver::DriverKind;

/// Slots of the readiness driver started to check `VESPER_PULSE_DRIVER`.
const DRIVER_ENTRIES: u32 = 64;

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
const WORD_PANICKED: u64 = 9;

const EFAULT: u64 = 14;
const EINVAL: u64 = 22;

enum State {
    Fresh(Fiber),
    Parked(Parked),
    Exited(Exit),
    Gone,
}

/// One session's fiber and the text of the last fault. The runner reads the
/// session's input itself.
pub(crate) struct Session {
    state: State,
    error: String,
    /// A call panicked; the session ends silently with a runtime error.
    panicked: bool,
}

impl Session {
    pub(crate) fn new(fiber: Fiber) -> Self {
        Self {
            state: State::Fresh(fiber),
            error: String::new(),
            panicked: false,
        }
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
    guarded(s, |s| match std::mem::replace(&mut s.state, State::Gone) {
        State::Fresh(fiber) => {
            let outcome = fiber.start();
            s.settle(outcome)
        }
        other => {
            s.state = other;
            s.fault("native session started twice".into())
        }
    })
}

/// Run `call`, turning a panic into a fault the runner reports as a silent
/// runtime error (a panic must not unwind through the C caller).
fn guarded(s: &mut Session, call: impl FnOnce(&mut Session) -> u64) -> u64 {
    match catch_unwind(AssertUnwindSafe(|| call(&mut *s))) {
        Ok(kind) => kind,
        Err(_) => {
            s.panicked = true;
            KIND_FAULT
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
    guarded(s, |s| {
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
    })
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
        WORD_PANICKED => u64::from(s.panicked),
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

/// Copy the `len` bytes at `bytes` into the data frame at `dest`. Returns 0,
/// or the errno of a destination outside the frame.
///
/// # Safety
/// `handle` is a live session handle; `bytes` holds `len` readable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_deliver(
    handle: u64,
    dest: u64,
    bytes: *const u8,
    len: usize,
) -> u64 {
    // SAFETY: the caller's contract.
    let s = unsafe { session(handle) };
    let State::Parked(k) = &mut s.state else {
        return EINVAL;
    };
    let Ok(dest) = usize::try_from(dest) else {
        return EFAULT;
    };
    let Some(end) = dest.checked_add(len) else {
        return EFAULT;
    };
    let Some(frame) = k.data_mut().get_mut(dest..end) else {
        return EFAULT;
    };
    if len != 0 {
        // SAFETY: by the contract above.
        frame.copy_from_slice(unsafe { std::slice::from_raw_parts(bytes, len) });
    }
    0
}

thread_local! {
    /// Why the last open or write failed; empty when a call panicked.
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

/// What a test runs a session against instead of the process's stdin,
/// stdout and stderr.
#[cfg(test)]
#[derive(Default)]
pub(crate) struct Capture {
    pub(crate) input: Option<File>,
    pub(crate) stdout: Vec<u8>,
    pub(crate) stderr: Vec<u8>,
}

#[cfg(test)]
thread_local! {
    pub(crate) static CAPTURE: RefCell<Option<Capture>> = const { RefCell::new(None) };
}

fn fail(text: String) -> u64 {
    LAST_ERROR.with(|e| *e.borrow_mut() = text);
    0
}

/// The descriptor the runner duplicates for the session's input: the
/// process's stdin, or -1 when a test gives the session no input.
///
/// On Windows this registers a handle for `input_windows`' stand-ins, which
/// number the handles they hold and keep one such source per thread.
#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_input_fd() -> i64 {
    #[cfg(test)]
    if let Some(fd) = CAPTURE.with(|c| {
        c.borrow().as_ref().map(|c| match &c.input {
            Some(file) => descriptor_of(file),
            None => NO_INPUT,
        })
    }) {
        return fd;
    }
    stdin_descriptor()
}

/// 1 when `fd` (a descriptor `pulse_rt_input_fd` led to) is a regular file,
/// which the runner reads at an offset; anything else is read in order.
#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_input_is_file(fd: i32) -> u64 {
    #[cfg(unix)]
    {
        use std::{mem::ManuallyDrop, os::fd::FromRawFd};
        // SAFETY: the runner passes a descriptor it holds open; the `File` is
        // never dropped, so the descriptor stays open.
        let file = ManuallyDrop::new(unsafe { std::fs::File::from_raw_fd(fd) });
        u64::from(file.metadata().is_ok_and(|m| m.is_file()))
    }
    #[cfg(windows)]
    {
        u64::from(crate::input_windows::is_file(fd))
    }
}

/// What `pulse_rt_input_fd` returns for no input.
#[cfg(any(test, windows))]
const NO_INPUT: i64 = -1;

#[cfg(unix)]
fn stdin_descriptor() -> i64 {
    use std::os::fd::AsRawFd;
    i64::from(io::stdin().as_raw_fd())
}

#[cfg(windows)]
fn stdin_descriptor() -> i64 {
    use std::os::windows::io::AsHandle;
    io::stdin()
        .as_handle()
        .try_clone_to_owned()
        .map_or(NO_INPUT, |h| {
            crate::input_windows::register_source(std::fs::File::from(h))
        })
}

#[cfg(all(test, unix))]
fn descriptor_of(file: &File) -> i64 {
    use std::os::fd::AsRawFd;
    i64::from(file.as_raw_fd())
}

#[cfg(all(test, windows))]
fn descriptor_of(file: &File) -> i64 {
    file.try_clone()
        .map_or(NO_INPUT, crate::input_windows::register_source)
}

/// `pulse_rt_driver_env` flags above the 32 bits of text length.
const DRIVER_ENV_NOT_UNICODE: u64 = 1 << 32;
const DRIVER_ENV_UNSET: u64 = 1 << 33;

#[cfg(test)]
thread_local! {
    /// What a test sets `VESPER_PULSE_DRIVER` to for the session it runs
    /// (`Some(None)` is unset); the process's environment is shared.
    pub(crate) static DRIVER_OVERRIDE: RefCell<Option<Option<std::ffi::OsString>>> =
        const { RefCell::new(None) };
}

fn driver_env_value() -> Option<std::ffi::OsString> {
    #[cfg(test)]
    if let Some(value) = DRIVER_OVERRIDE.with(|o| o.borrow().clone()) {
        return value;
    }
    std::env::var_os(vesper_pulse::select::DRIVER_ENV)
}

/// Copy `VESPER_PULSE_DRIVER` out as `exit_data` does. A value that is text
/// comes back trimmed; one that is not is lossy and flagged
/// `DRIVER_ENV_NOT_UNICODE`; a variable that is not set returns
/// `DRIVER_ENV_UNSET`.
///
/// # Safety
/// `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_driver_env(buf: *mut u8, cap: usize) -> u64 {
    match driver_env_value().map(std::ffi::OsString::into_string) {
        None => DRIVER_ENV_UNSET,
        Some(Ok(text)) => copy_out(text.trim().as_bytes(), buf, cap),
        Some(Err(raw)) => {
            copy_out(raw.to_string_lossy().as_bytes(), buf, cap) | DRIVER_ENV_NOT_UNICODE
        }
    }
}

/// Copy `text` out as Rust's `{:?}` writes a string, quotes included.
///
/// # Safety
/// `text` holds `text_len` bytes of UTF-8 and `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_debug_quote(
    text: *const u8,
    text_len: usize,
    buf: *mut u8,
    cap: usize,
) -> u64 {
    let bytes: &[u8] = if text_len == 0 {
        &[]
    } else {
        // SAFETY: by the contract above.
        unsafe { std::slice::from_raw_parts(text, text_len) }
    };
    copy_out(
        format!("{:?}", String::from_utf8_lossy(bytes)).as_bytes(),
        buf,
        cap,
    )
}

/// The `index`th driver the host tries in order, as a code 1 to 4 (the
/// order of `DriverKind::ALL`), or 0 past the last.
#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_host_driver(index: u64) -> u64 {
    usize::try_from(index)
        .ok()
        .and_then(|i| vesper_pulse::select::host_order().get(i))
        .and_then(|kind| DriverKind::ALL.iter().position(|k| k == kind))
        .map_or(0, |at| at as u64 + 1)
}

/// What `pulse_rt_driver_start` returns.
const DRIVER_STARTED: u64 = 0;
const DRIVER_NOT_COMPILED: u64 = 1;
const DRIVER_FAILED: u64 = 2;

/// Start the driver with code `kind` and drop it. A failure's text is in
/// `pulse_rt_last_error`.
#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_driver_start(kind: u64) -> u64 {
    use vesper_pulse::select::{AnyDriver, SelectError};
    let Some(kind) = usize::try_from(kind)
        .ok()
        .and_then(|k| k.checked_sub(1))
        .and_then(|k| DriverKind::ALL.get(k).copied())
    else {
        fail("unknown pulse driver code".into());
        return DRIVER_FAILED;
    };
    match catch_unwind(|| AnyDriver::<()>::start(kind, DRIVER_ENTRIES).map(drop)) {
        Ok(Ok(())) => DRIVER_STARTED,
        Ok(Err(SelectError::NotCompiled(_))) => DRIVER_NOT_COMPILED,
        Ok(Err(SelectError::Unavailable(skipped))) => {
            fail(skipped.error.to_string());
            DRIVER_FAILED
        }
        Ok(Err(other)) => {
            fail(other.to_string());
            DRIVER_FAILED
        }
        Err(_) => {
            fail("starting the driver panicked".into());
            DRIVER_FAILED
        }
    }
}

/// Make a session: install `effects` parking handlers and make the fiber. Returns its handle, or 0 with the reason in `pulse_rt_last_error`.
///
/// # Safety
/// `entry` must remain mapped and obey the fiber ABI v2 contract; the sizes
/// must match its checked data layout and evidence depths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_open(entry: u64, frame_bytes: u64, effects: u64) -> u64 {
    let open = || -> Result<Box<Session>, String> {
        let handlers: Vec<_> = (1..=effects as u32).map(Installation::parking).collect();
        let evidence = EvidenceVector::install(&mut EvidenceRegistry::new(), &handlers)
            .map_err(|e| e.to_string())?;
        let config = FiberConfig {
            data_bytes: frame_bytes as usize,
            ..Default::default()
        };
        // SAFETY: by this function's contract.
        let entry: EntryFn = unsafe { std::mem::transmute::<usize, EntryFn>(entry as usize) };
        // SAFETY: the linker owns the entry for the entire process. The
        // generated main takes both sizes from the same plan as the entry.
        let fiber = unsafe { Fiber::new(entry, 0, Rc::new(evidence), Rc::new(()), config) }
            .map_err(|e| e.to_string())?;
        Ok(Box::new(Session::new(fiber)))
    };
    match catch_unwind(open) {
        Ok(Ok(session)) => Box::into_raw(session) as usize as u64,
        Ok(Err(reason)) => fail(reason),
        Err(_) => fail(String::new()),
    }
}

/// Drop a session made by `pulse_rt_session_open`.
///
/// # Safety
/// `handle` came from `pulse_rt_session_open` and is not used afterwards.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_session_close(handle: u64) {
    // SAFETY: by the contract above.
    drop(unsafe { Box::from_raw(handle as usize as *mut Session) });
}

/// Copy the text of the last open or write failure, as `exit_data` does.
///
/// # Safety
/// `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_last_error(buf: *mut u8, cap: usize) -> u64 {
    LAST_ERROR.with(|e| copy_out(e.borrow().as_bytes(), buf, cap))
}

/// Write `len` bytes of `bytes` and a newline to stdout (`stream` 1) or
/// stderr (anything else). Returns 0, or 1 with the reason in
/// `pulse_rt_last_error`.
///
/// # Safety
/// `bytes` holds `len` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_write_line(stream: u64, bytes: *const u8, len: usize) -> u64 {
    let text: &[u8] = if len == 0 {
        &[]
    } else {
        // SAFETY: by the contract above.
        unsafe { std::slice::from_raw_parts(bytes, len) }
    };
    #[cfg(test)]
    {
        let captured = CAPTURE.with(|c| {
            c.borrow_mut().as_mut().map(|c| {
                let sink = if stream == STDOUT {
                    &mut c.stdout
                } else {
                    &mut c.stderr
                };
                sink.extend_from_slice(text);
                sink.push(b'\n');
            })
        });
        if captured.is_some() {
            return 0;
        }
    }
    let written = if stream == STDOUT {
        let mut out = io::stdout().lock();
        out.write_all(text).and_then(|()| out.write_all(b"\n"))
    } else {
        let mut err = io::stderr().lock();
        err.write_all(text).and_then(|()| err.write_all(b"\n"))
    };
    match written {
        Ok(()) => 0,
        Err(e) => {
            fail(e.to_string());
            1
        }
    }
}

/// `pulse_rt_write_line` streams.
const STDOUT: u64 = 1;

/// Copy `len` bytes at `ptr` (the compiler's descriptor) into `buf`.
///
/// # Safety
/// `ptr` holds `len` readable bytes and `buf` holds `cap` bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_copy_bytes(ptr: u64, len: u64, buf: *mut u8, cap: usize) -> u64 {
    if len as usize <= cap && len != 0 {
        // SAFETY: by the contract above.
        unsafe { std::ptr::copy_nonoverlapping(ptr as usize as *const u8, buf, len as usize) };
    }
    len
}
