//! The input calls the Vesper session runner makes through libc on Unix, for
//! Windows (#8316). The runner reads a session's input with `dup`,
//! `read`, `pread` and `poll`; `vesper/input-windows.vsys` binds those names
//! to these functions, which hold the handles in a table and number them like
//! descriptors. A failure sets the thread's last error to the Win32 code, which
//! the runner reads as an errno the way a libc call's is read.
use std::{
    cell::{Cell, RefCell},
    fs::File,
    io::{self, Read},
    os::windows::fs::FileExt,
};

thread_local! {
    static FILES: RefCell<Vec<Option<File>>> = const { RefCell::new(Vec::new()) };
    /// The number of the handle the runner last duplicated its input from.
    static SOURCE: Cell<Option<i64>> = const { Cell::new(None) };
}

/// Failure return of every call here.
const FAILED: i64 = -1;
/// The code a call on a handle nobody holds sets (`ERROR_INVALID_HANDLE`).
const INVALID_HANDLE: u32 = 6;
/// What `poll` reports: a Windows pipe read blocks, so nothing waits.
const NOT_SUPPORTED: u32 = 50;

unsafe extern "system" {
    fn SetLastError(code: u32);
}

fn fail(code: u32) -> i64 {
    // SAFETY: sets the calling thread's last-error value.
    unsafe { SetLastError(code) };
    FAILED
}

fn fail_io(e: &io::Error) -> i64 {
    fail(e.raw_os_error().map_or(INVALID_HANDLE, |c| c as u32))
}

/// Hold `file` and return its number: the lowest vacant slot, so a thread that
/// runs many sessions keeps a small table.
pub(crate) fn register(file: File) -> i64 {
    FILES.with(|f| {
        let mut files = f.borrow_mut();
        if let Some(i) = files.iter().position(Option::is_none) {
            files[i] = Some(file);
            return i as i64;
        }
        files.push(Some(file));
        (files.len() - 1) as i64
    })
}

/// Hold `file` as the handle the runner duplicates its input from, closing
/// the one a previous session left: a thread holds one source at a time.
pub(crate) fn register_source(file: File) -> i64 {
    if let Some(previous) = SOURCE.with(Cell::take) {
        pulse_rt_win_close(previous as i32);
    }
    let fd = register(file);
    SOURCE.with(|s| s.set(Some(fd)));
    fd
}

fn with_file<R>(fd: i32, call: impl FnOnce(&File) -> R) -> Option<R> {
    FILES.with(|f| {
        usize::try_from(fd)
            .ok()
            .and_then(|i| f.borrow().get(i).and_then(Option::as_ref).map(call))
    })
}

/// The `len` bytes at `ptr`. An empty native sequence has a null pointer,
/// which a slice may not have even when empty.
///
/// # Safety
/// `ptr` holds `len` writable bytes when `len` is not 0.
unsafe fn writable<'a>(ptr: *mut u8, len: usize) -> &'a mut [u8] {
    if len == 0 {
        return &mut [];
    }
    // SAFETY: by the contract above.
    unsafe { std::slice::from_raw_parts_mut(ptr, len) }
}

/// `fcntl(fd, F_DUPFD_CLOEXEC, 0)`: a second number for the same handle.
#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_win_dup(fd: i32, _cmd: i32, _arg: i64) -> i32 {
    match with_file(fd, File::try_clone) {
        Some(Ok(file)) => register(file) as i32,
        Some(Err(e)) => fail_io(&e) as i32,
        None => fail(INVALID_HANDLE) as i32,
    }
}

#[unsafe(no_mangle)]
pub extern "C" fn pulse_rt_win_close(fd: i32) -> i32 {
    let closed = FILES.with(|f| {
        usize::try_from(fd)
            .ok()
            .and_then(|i| f.borrow_mut().get_mut(i).and_then(Option::take))
    });
    if closed.is_some() {
        0
    } else {
        fail(INVALID_HANDLE) as i32
    }
}

/// # Safety
/// `buf` holds `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_win_read(fd: i32, buf: *mut u8, len: usize) -> i64 {
    // SAFETY: by the contract above.
    let buf = unsafe { writable(buf, len) };
    match with_file(fd, |f| (&*f).read(buf)) {
        Some(Ok(n)) => n as i64,
        Some(Err(e)) => fail_io(&e),
        None => fail(INVALID_HANDLE),
    }
}

/// # Safety
/// `buf` holds `len` writable bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_win_pread(fd: i32, buf: *mut u8, len: usize, offset: i64) -> i64 {
    // SAFETY: by the contract above.
    let buf = unsafe { writable(buf, len) };
    match with_file(fd, |f| f.seek_read(buf, offset as u64)) {
        Some(Ok(n)) => n as i64,
        Some(Err(e)) => fail_io(&e),
        None => fail(INVALID_HANDLE),
    }
}

/// Whether `fd` is a regular file.
pub(crate) fn is_file(fd: i32) -> bool {
    with_file(fd, |f| f.metadata().is_ok_and(|m| m.is_file())).unwrap_or(false)
}

/// `poll` has nothing to wait for here.
///
/// # Safety
/// Nothing is dereferenced.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pulse_rt_win_poll(_fds: *mut u8, _count: u64, _timeout: i32) -> i32 {
    fail(NOT_SUPPORTED) as i32
}
