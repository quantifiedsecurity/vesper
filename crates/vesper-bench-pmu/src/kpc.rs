//! macOS AArch64 fixed thread counters through the private kperf framework.
//!
//! The framework is loaded with `dlopen` and its `kpc_*` symbols resolved
//! before anything else, so a missing library is reported as
//! [`UnavailableReason::LibraryMissing`]. Counting requires root: a non-root
//! process gets [`UnavailableReason::PermissionDenied`] before any kpc state
//! is changed. With root, the fixed counter class is enabled for counting and
//! thread counting; Apple Silicon fixed counter 0 is core cycles and 1 is
//! retired instructions.
//!
//! `kpc_set_counting` and `kpc_set_thread_counting` change system-wide kernel
//! state, not just this thread's. So at most one `KpcCounters` exists per
//! process (a second open is `InvalidState`), the previous counting classes
//! are saved on open, and Drop restores exactly those. Another process that
//! changes kpc configuration while counters are open is not detected.
use crate::{COUNTER_PAIR, CounterDelta, Provider, Unavailable, UnavailableReason, checked_delta};
use std::{
    ffi::{CStr, c_int, c_void},
    marker::PhantomData,
    rc::Rc,
    time::Instant,
};
use vesper_bench::{Invocation, WindowCompletion, WindowObserver};

const KPERF: &CStr = c"/System/Library/PrivateFrameworks/kperf.framework/kperf";
const KPC_CLASS_FIXED_MASK: u32 = 1;
const MAX_COUNTERS: usize = 32;
/// Apple Silicon fixed counters: 0 counts core cycles, 1 retired instructions.
const FIXED_CORE_CYCLES: usize = 0;
const FIXED_INSTRUCTIONS: usize = 1;
/// `kpc_get_thread_counters` thread ID 0 is the calling thread.
const CURRENT_THREAD: u32 = 0;
/// Effective user ID of root.
const ROOT_UID: libc::uid_t = 0;

type GetCount = unsafe extern "C" fn(u32) -> u32;
type GetClasses = unsafe extern "C" fn() -> u32;
type SetClasses = unsafe extern "C" fn(u32) -> c_int;
type GetThreadCounters = unsafe extern "C" fn(u32, u32, *mut u64) -> c_int;

struct Symbols {
    handle: *mut c_void,
    get_counter_count: GetCount,
    get_counting: GetClasses,
    get_thread_counting: GetClasses,
    set_counting: SetClasses,
    set_thread_counting: SetClasses,
    get_thread_counters: GetThreadCounters,
}
impl Drop for Symbols {
    fn drop(&mut self) {
        // SAFETY: handle came from a successful dlopen and is closed once.
        unsafe {
            libc::dlclose(self.handle);
        }
    }
}
fn load() -> Result<Symbols, Unavailable> {
    // SAFETY: KPERF is a NUL-terminated path; dlopen has no other inputs.
    let handle = unsafe { libc::dlopen(KPERF.as_ptr(), libc::RTLD_LAZY) };
    if handle.is_null() {
        return Err(Unavailable::new(
            UnavailableReason::LibraryMissing,
            "dlopen kperf",
        ));
    }
    let symbol = |name: &CStr| {
        // SAFETY: live handle and NUL-terminated symbol name.
        let p = unsafe { libc::dlsym(handle, name.as_ptr()) };
        if p.is_null() {
            Err(Unavailable::new(
                UnavailableReason::LibraryMissing,
                "dlsym kpc",
            ))
        } else {
            Ok(p)
        }
    };
    let resolved = (|| {
        Ok::<_, Unavailable>((
            symbol(c"kpc_get_counter_count")?,
            symbol(c"kpc_get_counting")?,
            symbol(c"kpc_get_thread_counting")?,
            symbol(c"kpc_set_counting")?,
            symbol(c"kpc_set_thread_counting")?,
            symbol(c"kpc_get_thread_counters")?,
        ))
    })();
    let (count, get_counting, get_thread_counting, counting, thread_counting, thread_counters) =
        match resolved {
            Ok(s) => s,
            Err(e) => {
                // SAFETY: close the handle opened above on the failure path.
                unsafe {
                    libc::dlclose(handle);
                }
                return Err(e);
            }
        };
    // SAFETY: these are the documented C signatures of the kperf exports
    // (used by Apple's own tools and xnu tests); pointers are nonnull.
    unsafe {
        Ok(Symbols {
            handle,
            get_counter_count: std::mem::transmute::<*mut c_void, GetCount>(count),
            get_counting: std::mem::transmute::<*mut c_void, GetClasses>(get_counting),
            get_thread_counting: std::mem::transmute::<*mut c_void, GetClasses>(
                get_thread_counting,
            ),
            set_counting: std::mem::transmute::<*mut c_void, SetClasses>(counting),
            set_thread_counting: std::mem::transmute::<*mut c_void, SetClasses>(thread_counting),
            get_thread_counters: std::mem::transmute::<*mut c_void, GetThreadCounters>(
                thread_counters,
            ),
        })
    }
}

/// Current-thread fixed counters. Not Send/Sync.
pub struct KpcCounters {
    symbols: Symbols,
    fixed: u32,
    previous_counting: u32,
    previous_thread_counting: u32,
    origin: u64,
    generation: u64,
    active: Option<u64>,
    thread: u64,
    // Released after Drop has restored the saved classes.
    _ownership: Ownership,
    _thread_bound: PhantomData<Rc<()>>,
}
pub struct KpcSnapshot {
    origin: u64,
    generation: u64,
    counts: [u64; COUNTER_PAIR],
    start: Instant,
    _thread_bound: PhantomData<Rc<()>>,
}

fn thread_id() -> u64 {
    let mut id = 0u64;
    // SAFETY: null thread means the calling thread; id is a valid output.
    unsafe {
        libc::pthread_threadid_np(0 as libc::pthread_t, &mut id);
    }
    id
}

static NEXT_ORIGIN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
/// The process-wide kpc configuration has one owner at a time.
static OWNED: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
struct Ownership;
impl Ownership {
    fn acquire() -> Result<Self, Unavailable> {
        OWNED
            .compare_exchange(
                false,
                true,
                std::sync::atomic::Ordering::AcqRel,
                std::sync::atomic::Ordering::Acquire,
            )
            .map(|_| Ownership)
            .map_err(|_| Unavailable::new(UnavailableReason::InvalidState, "kpc already owned"))
    }
}
impl Drop for Ownership {
    fn drop(&mut self) {
        OWNED.store(false, std::sync::atomic::Ordering::Release);
    }
}

impl KpcCounters {
    pub fn open() -> Result<Self, Unavailable> {
        let symbols = load()?;
        // SAFETY: geteuid has no arguments.
        if unsafe { libc::geteuid() } != ROOT_UID {
            return Err(Unavailable::new(
                UnavailableReason::PermissionDenied,
                "kpc requires root",
            ));
        }
        let ownership = Ownership::acquire()?;
        // SAFETY: resolved kperf functions with plain integer arguments.
        let fixed = unsafe { (symbols.get_counter_count)(KPC_CLASS_FIXED_MASK) };
        if !(COUNTER_PAIR as u32..=MAX_COUNTERS as u32).contains(&fixed) {
            return Err(Unavailable::new(
                UnavailableReason::InvalidMetadata,
                "kpc fixed counter count",
            ));
        }
        // SAFETY: as above; the getters take no arguments.
        let (previous_counting, previous_thread_counting) =
            unsafe { ((symbols.get_counting)(), (symbols.get_thread_counting)()) };
        let origin = NEXT_ORIGIN.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        // From here on Drop restores the saved classes, on every path.
        let counters = Self {
            symbols,
            fixed,
            previous_counting,
            previous_thread_counting,
            _ownership: ownership,
            origin,
            generation: 0,
            active: None,
            thread: thread_id(),
            _thread_bound: PhantomData,
        };
        // Add the fixed class to whatever was already counting.
        // SAFETY: as above.
        if unsafe { (counters.symbols.set_counting)(previous_counting | KPC_CLASS_FIXED_MASK) } != 0
        {
            return Err(Unavailable::new(
                UnavailableReason::PermissionDenied,
                "kpc_set_counting",
            ));
        }
        // SAFETY: as above.
        if unsafe {
            (counters.symbols.set_thread_counting)(previous_thread_counting | KPC_CLASS_FIXED_MASK)
        } != 0
        {
            return Err(Unavailable::new(
                UnavailableReason::PermissionDenied,
                "kpc_set_thread_counting",
            ));
        }
        counters.read()?;
        Ok(counters)
    }
    fn read(&self) -> Result<[u64; COUNTER_PAIR], Unavailable> {
        let mut buffer = [0u64; MAX_COUNTERS];
        // SAFETY: buffer holds MAX_COUNTERS >= fixed entries; tid 0 is the
        // calling thread.
        let status = unsafe {
            (self.symbols.get_thread_counters)(CURRENT_THREAD, self.fixed, buffer.as_mut_ptr())
        };
        if status != 0 {
            return Err(Unavailable::new(
                UnavailableReason::OsError,
                "kpc_get_thread_counters",
            ));
        }
        Ok([buffer[FIXED_CORE_CYCLES], buffer[FIXED_INSTRUCTIONS]])
    }
}
impl Drop for KpcCounters {
    fn drop(&mut self) {
        // Restore exactly the classes that were counting before open.
        // SAFETY: resolved functions with plain integer arguments.
        unsafe {
            (self.symbols.set_thread_counting)(self.previous_thread_counting);
            (self.symbols.set_counting)(self.previous_counting);
        }
    }
}
impl WindowObserver for KpcCounters {
    type Token = KpcSnapshot;
    type Observation = CounterDelta;
    type Error = Unavailable;
    fn before_window(&mut self, _: Invocation, _: usize) -> Result<KpcSnapshot, Unavailable> {
        if thread_id() != self.thread {
            return Err(Unavailable::new(
                UnavailableReason::WrongProcessOrThread,
                "owning thread",
            ));
        }
        if self.active.is_some() {
            return Err(Unavailable::new(
                UnavailableReason::InvalidState,
                "before_window",
            ));
        }
        let generation = self
            .generation
            .checked_add(1)
            .ok_or_else(|| Unavailable::new(UnavailableReason::Exhausted, "window generation"))?;
        let start = Instant::now();
        let counts = self.read()?;
        self.generation = generation;
        self.active = Some(generation);
        Ok(KpcSnapshot {
            origin: self.origin,
            generation,
            counts,
            start,
            _thread_bound: PhantomData,
        })
    }
    fn after_window(
        &mut self,
        token: KpcSnapshot,
        _: WindowCompletion,
    ) -> Result<CounterDelta, Unavailable> {
        if token.origin != self.origin || self.active != Some(token.generation) {
            return Err(Unavailable::new(
                UnavailableReason::ForeignOrStaleToken,
                "after_window",
            ));
        }
        self.active = None;
        let after = self.read()?;
        let nanos = u64::try_from(token.start.elapsed().as_nanos()).unwrap_or(u64::MAX);
        checked_delta(Provider::MacosKpc, token.counts, after, nanos)
    }
}
