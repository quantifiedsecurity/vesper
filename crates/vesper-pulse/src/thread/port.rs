//! The pool's threads with the pthread calls made from Vesper
//! (`vesper/src-linux/lib.ves`): Vesper creates, joins and names the thread,
//! and Rust boxes what it runs, catches its panic and keeps its result.
//!
//! A thread's closure is boxed and its address is the entry point's argument;
//! the entry point runs it, so no Rust code is on the stack below it but the
//! entry point itself. A scope joins every thread it started before it
//! returns, which is what lets a thread borrow from its caller's stack.
//!
//! Known difference from `std`: the name is the OS thread name (`comm`, what
//! debuggers and `top` show), but Rust cannot adopt a name on a thread it did
//! not start, so `std::thread::current().name()` and the panic hook's
//! "thread '...' panicked" line say `<unnamed>` for these threads. Nothing in
//! the crate reads the Rust name; `ThreadId` works as usual.
#![allow(unsafe_code)]
use crate::port::epoll as port;
use std::{
    ffi::c_void,
    io,
    marker::PhantomData,
    mem,
    panic::{self, AssertUnwindSafe},
    ptr,
    sync::{
        Arc, Mutex, MutexGuard, OnceLock, PoisonError,
        atomic::{AtomicBool, Ordering::SeqCst},
    },
    thread,
};

/// The stack a thread gets when `RUST_MIN_STACK` is not set: `std`'s default.
const STACK_BYTES: u64 = 2 * 1024 * 1024;
/// The environment variable `std` reads for the stack of the threads it starts.
const MIN_STACK_VAR: &str = "RUST_MIN_STACK";
/// The bytes of a thread name the kernel keeps, short of the NUL.
const NAME_BYTES: usize = 15;
/// The bytes of a name's first word.
const WORD_BYTES: usize = 8;

/// The least stack asked of `pthread_attr_setstacksize`, above any platform's
/// `PTHREAD_STACK_MIN`, which refuses less with `EINVAL`.
const MIN_STACK_BYTES: u64 = 64 * 1024;
/// The unit a stack size is rounded up to.
const STACK_ALIGN: u64 = 4096;

/// The stack for a thread when `RUST_MIN_STACK` is `setting`: that number
/// raised to the platform minimum and a page multiple, as `std` does, or
/// `STACK_BYTES` when it is not a number.
pub(super) fn stack_for(setting: Option<&str>) -> u64 {
    let wanted = setting
        .and_then(|text| text.parse::<u64>().ok())
        .unwrap_or(STACK_BYTES);
    wanted.max(MIN_STACK_BYTES).next_multiple_of(STACK_ALIGN)
}

/// The stack for a new thread, from `RUST_MIN_STACK` (read once).
fn stack_bytes() -> u64 {
    static BYTES: OnceLock<u64> = OnceLock::new();
    *BYTES.get_or_init(|| {
        let setting = std::env::var_os(MIN_STACK_VAR);
        stack_for(setting.as_deref().and_then(|value| value.to_str()))
    })
}

type Job = Box<dyn FnOnce() + Send + 'static>;

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What a thread leaves behind: its closure's result, or its panic.
struct Packet<T> {
    result: Mutex<Option<thread::Result<T>>>,
    /// Set when the thread panicked, and cleared when a join takes the panic.
    panicked: Arc<AtomicBool>,
    /// Set as the last thing the thread does, once its result is stored.
    finished: Arc<AtomicBool>,
}

/// The name `name` as the two little-endian words Vesper builds a thread name
/// from: its first `NAME_BYTES` bytes, then zeros.
fn name_words(name: &str) -> (u64, u64) {
    let mut bytes = [0u8; 2 * WORD_BYTES];
    let kept = name.len().min(NAME_BYTES);
    bytes[..kept].copy_from_slice(&name.as_bytes()[..kept]);
    let (lo, hi) = bytes.split_at(WORD_BYTES);
    (
        u64::from_le_bytes(lo.try_into().expect("a word")),
        u64::from_le_bytes(hi.try_into().expect("a word")),
    )
}

/// The thread's entry point: run the boxed closure `arg` points to.
extern "C" fn entry(arg: *mut c_void) -> *mut c_void {
    // SAFETY: `arg` is the `Box<Job>` that `start` leaked for this thread,
    // and only this thread receives it.
    let job = unsafe { Box::from_raw(arg.cast::<Job>()) };
    (*job)();
    ptr::null_mut()
}

/// Start a thread running `f` and return its handle and the packet its result
/// will be in.
///
/// # Safety
/// The caller must join the thread before anything `f` borrows ends, or `f`
/// must be `'static`.
unsafe fn start<'a, F, T>(name: String, f: F) -> io::Result<(u64, Arc<Packet<T>>)>
where
    F: FnOnce() -> T + Send + 'a,
    T: Send + 'a,
{
    let packet = Arc::new(Packet {
        result: Mutex::new(None),
        panicked: Arc::new(AtomicBool::new(false)),
        finished: Arc::new(AtomicBool::new(false)),
    });
    let slot = Arc::clone(&packet);
    let job: Box<dyn FnOnce() + Send + 'a> = Box::new(move || {
        let (lo, hi) = name_words(&name);
        let _ = port::pool_thread_name_self(lo, hi);
        let result = panic::catch_unwind(AssertUnwindSafe(f));
        slot.panicked.store(result.is_err(), SeqCst);
        *lock(&slot.result) = Some(result);
        slot.finished.store(true, SeqCst);
    });
    // SAFETY: the caller joins the thread before `'a` ends.
    let job: Job = unsafe { mem::transmute::<Box<dyn FnOnce() + Send + 'a>, Job>(job) };
    let arg = Box::into_raw(Box::new(job));
    let entry_address = entry as extern "C" fn(*mut c_void) -> *mut c_void as usize as u64;
    let handle = port::pool_thread_spawn(entry_address, arg as usize as u64, stack_bytes());
    if handle & port::pool_thread_failed() != 0 {
        // SAFETY: no thread took `arg`.
        drop(unsafe { Box::from_raw(arg) });
        let errno = handle & u64::from(u32::MAX);
        return Err(io::Error::from_raw_os_error(errno as i32));
    }
    Ok((handle, packet))
}

/// Wait for the thread, then take its result.
fn finish<T>(handle: u64, packet: &Packet<T>) -> thread::Result<T> {
    let errno = port::pool_thread_join(handle);
    assert_eq!(errno, 0, "pthread_join failed with errno {errno}");
    lock(&packet.result)
        .take()
        .expect("a joined thread left no result")
}

/// A thread started in a scope, as the scope tracks it.
struct Started {
    handle: u64,
    /// Taken by whoever joins the thread, its handle or the scope.
    claimed: AtomicBool,
    /// Set when a handle's join took the thread's panic.
    taken: AtomicBool,
    panicked: Arc<AtomicBool>,
    finished: Arc<AtomicBool>,
}

/// Wait until a thread that someone else is joining has finished.
fn await_finished(finished: &AtomicBool) {
    while !finished.load(SeqCst) {
        thread::yield_now();
    }
}

/// A scope: the threads started in it, joined before it ends.
pub(crate) struct Scope<'scope, 'env: 'scope> {
    /// Every thread started in the scope, which a thread may add to until it
    /// finishes.
    started: Mutex<Vec<Arc<Started>>>,
    scope: PhantomData<&'scope mut &'scope ()>,
    env: PhantomData<&'env mut &'env ()>,
}

/// A thread started in a scope.
pub(crate) struct ScopedJoinHandle<'scope, T> {
    started: Arc<Started>,
    packet: Arc<Packet<T>>,
    scope: PhantomData<&'scope ()>,
}

impl<T> ScopedJoinHandle<'_, T> {
    /// Wait for the thread and return what it returned or its panic.
    pub(crate) fn join(self) -> thread::Result<T> {
        let result = if self.started.claimed.swap(true, SeqCst) {
            // The scope is already joining it.
            await_finished(&self.started.finished);
            lock(&self.packet.result)
                .take()
                .expect("a finished thread left no result")
        } else {
            finish(self.started.handle, &self.packet)
        };
        if result.is_err() {
            self.started.taken.store(true, SeqCst);
        }
        result
    }
}

/// Run `f` with a scope whose threads are all joined before this returns.
pub(crate) fn scope<'env, F, T>(f: F) -> T
where
    F: for<'scope> FnOnce(&'scope Scope<'scope, 'env>) -> T,
{
    let scope = Scope {
        started: Mutex::new(Vec::new()),
        scope: PhantomData,
        env: PhantomData,
    };
    let result = panic::catch_unwind(AssertUnwindSafe(|| f(&scope)));
    // A thread can start more threads until it finishes, so take them one at
    // a time until none is left, each one finished first.
    let mut all = Vec::new();
    loop {
        // The lock is not held while joining: the thread may start more.
        let next = lock(&scope.started).pop();
        let Some(thread) = next else { break };
        if thread.claimed.swap(true, SeqCst) {
            // Its handle is joining it.
            await_finished(&thread.finished);
        } else {
            let errno = port::pool_thread_join(thread.handle);
            assert_eq!(errno, 0, "pthread_join failed with errno {errno}");
        }
        all.push(thread);
    }
    // Every thread has finished, so every explicit join has taken its panic or
    // never will.
    let panicked = all
        .iter()
        .any(|thread| thread.panicked.load(SeqCst) && !thread.taken.load(SeqCst));
    match result {
        Err(payload) => panic::resume_unwind(payload),
        Ok(_) if panicked => panic!("a scoped thread panicked"),
        Ok(value) => value,
    }
}

/// Start a named thread in `scope`.
pub(crate) fn spawn_scoped<'scope, 'env, F, T>(
    scope: &'scope Scope<'scope, 'env>,
    name: String,
    f: F,
) -> io::Result<ScopedJoinHandle<'scope, T>>
where
    F: FnOnce() -> T + Send + 'scope,
    T: Send + 'scope,
{
    // SAFETY: `scope` joins every thread it started before it returns, and
    // `'scope` ends no later than that.
    let (handle, packet) = unsafe { start(name, f)? };
    let started = Arc::new(Started {
        handle,
        claimed: AtomicBool::new(false),
        taken: AtomicBool::new(false),
        panicked: Arc::clone(&packet.panicked),
        finished: Arc::clone(&packet.finished),
    });
    lock(&scope.started).push(Arc::clone(&started));
    Ok(ScopedJoinHandle {
        started,
        packet,
        scope: PhantomData,
    })
}

/// A thread that outlives the caller's stack.
pub(crate) struct JoinHandle<T> {
    handle: u64,
    packet: Arc<Packet<T>>,
    joined: bool,
}

impl<T> JoinHandle<T> {
    /// Wait for the thread and return what it returned or its panic.
    pub(crate) fn join(mut self) -> thread::Result<T> {
        self.joined = true;
        finish(self.handle, &self.packet)
    }
}

impl<T> Drop for JoinHandle<T> {
    fn drop(&mut self) {
        // A handle dropped unjoined lets its thread go, as std's does.
        if !self.joined {
            let _ = port::pool_thread_detach(self.handle);
        }
    }
}

/// Start a named thread that outlives the caller's stack.
pub(crate) fn spawn<F, T>(name: String, f: F) -> io::Result<JoinHandle<T>>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    // SAFETY: `f` and its result are `'static`.
    let (handle, packet) = unsafe { start(name, f)? };
    Ok(JoinHandle {
        handle,
        packet,
        joined: false,
    })
}
