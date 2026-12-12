//! Running a core module: thread 0, `wasi:thread-spawn` workers, and the
//! trap protocol.
//!
//! Each thread is its own `Store` and its own instance of the module. The
//! instances share the memories the module imports (the world and slab
//! `SharedMemory`s); a module-local memory is fresh per instance, which gives
//! each worker lock-free scratch. The module must keep its start function
//! idempotent (or use none) and use passive data segments for the shared
//! memories, because every thread instantiates it again.

use crate::ctl::{CTL_EPOCH, CTL_POOL_STOP, CTL_SHUTDOWN, WASM_PAGE_BYTES};
use crate::shared::{
    ABORT_NUDGE_MS, DECOMMIT_IMPORT, DEFAULT_MAX_THREADS, ENV_MODULE, EPOCH_TRAP_TICKS,
    FIRST_WORKER_TID, MEM_SINGLE, MEM_SLABS, MEM_WORLD, POOL_STOP_EXPORT, SHUTDOWN_GRACE_MS,
    SPAWN_FAILED, SharedEnv, THREAD_SPAWN_IMPORT, THREAD_SPAWN_MODULE, THREAD_STACK_BYTES,
    THREAD_START_EXPORT, shared_memory_for,
};
use crate::wasi::WasiHost;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use wasmtime::{Caller, Config, Engine, Extern, Linker, Module, Store, Val};

/// The per-`Store` state.
pub struct HostState {
    /// `None` only in the scratch store `Linker::define` wants.
    pub rt_opt: Option<Arc<Runtime>>,
    pub tid: i32,
    pub wasi: Arc<WasiHost>,
    /// The instance's exported memory, once looked up.
    pub memory: std::cell::OnceCell<Extern>,
}

impl HostState {
    pub fn rt(&self) -> &Arc<Runtime> {
        self.rt_opt.as_ref().expect("a store of a running thread")
    }
}

/// What every thread of a run needs: the shared state and the linker.
pub struct Runtime {
    pub shared: Arc<SharedEnv>,
    pub linker: Linker<HostState>,
    pub wasi: Arc<WasiHost>,
}

/// What a run is asked to do.
#[derive(Clone, Debug)]
pub struct RunOptions {
    /// The export thread 0 calls (`wasi:cli/run@0.2.0#run` of a component's
    /// core module).
    pub entry: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    /// (host directory, guest name)
    pub dirs: Vec<(PathBuf, String)>,
    /// The most threads `thread-spawn` starts besides thread 0.
    pub max_threads: i32,
    /// Wasmtime's `memory-reservation`, in bytes, when set.
    pub memory_reservation: Option<u64>,
    /// The wasm stack of each thread, in bytes, when set.
    pub max_wasm_stack: Option<usize>,
    /// Whether a module that spawns threads is compiled with epoch checks,
    /// which is how a trap stops the threads still running. The checks cost
    /// about a fifth of a compiler's speed (ebpf's port build: 31.4 s with
    /// them, 26.7 s without), so a trusted build may turn them off: after a
    /// trap the other threads then end only when their current job does.
    pub epoch_interrupts: bool,
}

impl Default for RunOptions {
    fn default() -> Self {
        RunOptions {
            entry: "wasi:cli/run@0.2.0#run".to_string(),
            args: Vec::new(),
            env: Vec::new(),
            cwd: None,
            dirs: Vec::new(),
            max_threads: DEFAULT_MAX_THREADS,
            memory_reservation: None,
            max_wasm_stack: None,
            epoch_interrupts: true,
        }
    }
}

/// What a finished run reports.
#[derive(Debug)]
pub struct RunReport {
    /// The first result of the entry (0 for a unit result).
    pub exit: i64,
    /// Workers `thread-spawn` started.
    pub threads_started: i32,
    /// The process's peak resident set so far, in KiB (0 where unknown).
    pub peak_rss_kib: u64,
    pub elapsed: Duration,
}

/// The engine every run uses: threads, shared memory, multi-memory and the
/// epoch interrupt the trap protocol needs.
pub fn build_engine(opts: &RunOptions, threaded: bool) -> wasmtime::Result<Engine> {
    let mut cfg = Config::new();
    cfg.wasm_threads(true);
    cfg.shared_memory(true);
    cfg.wasm_multi_memory(true);
    cfg.wasm_tail_call(true);
    cfg.wasm_gc(true);
    // The epoch interrupt is the trap protocol's stop for running threads: a
    // module that never spawns one needs no epoch checks, which cost speed in
    // every loop and call.
    cfg.epoch_interruption(threaded);
    cfg.parallel_compilation(true);
    if let Some(bytes) = opts.memory_reservation {
        cfg.memory_reservation(bytes);
    }
    if let Some(bytes) = opts.max_wasm_stack {
        cfg.max_wasm_stack(bytes);
    }
    Engine::new(&cfg)
}

/// Runs `module_bytes` (a core module, or text) to completion.
pub fn run(module_bytes: &[u8], opts: &RunOptions) -> Result<RunReport, String> {
    let started = Instant::now();
    let threaded = spawns_threads(module_bytes) && opts.epoch_interrupts;
    let engine = build_engine(opts, threaded).map_err(|e| format!("engine: {e:?}"))?;
    let module = Module::new(&engine, module_bytes).map_err(|e| format!("module: {e:?}"))?;
    let mem_world = match shared_memory_for(&engine, &module, MEM_WORLD) {
        Ok(None) => shared_memory_for(&engine, &module, MEM_SINGLE),
        other => other,
    }
    .map_err(|e| format!("{e:?}"))?;
    let mem_slabs = shared_memory_for(&engine, &module, MEM_SLABS).map_err(|e| format!("{e:?}"))?;
    let shared = Arc::new(SharedEnv {
        engine: engine.clone(),
        module: module.clone(),
        mem_world: mem_world.clone(),
        mem_slabs: mem_slabs.clone(),
        protected_world_bytes: AtomicU32::new(0),
        threaded,
        max_threads: opts.max_threads,
        next_tid: AtomicI32::new(FIRST_WORKER_TID),
        aborted: AtomicBool::new(false),
        first_trap: Mutex::new(None),
        workers: Mutex::new(Vec::new()),
    });
    let wasi = Arc::new(WasiHost::new(
        opts.args.clone(),
        opts.env.clone(),
        opts.cwd.clone(),
        opts.dirs.clone(),
    ));
    let linker = build_linker(&engine, &shared, &wasi).map_err(|e| format!("linker: {e:?}"))?;
    let rt = Arc::new(Runtime {
        shared: shared.clone(),
        linker,
        wasi,
    });
    let entry = opts.entry.clone();
    let main = {
        let rt = rt.clone();
        let handle = std::thread::Builder::new()
            .stack_size(THREAD_STACK_BYTES)
            .spawn(move || run_thread(&rt, 0, Entry::Main(&entry)))
            .map_err(|e| format!("spawn thread 0: {e}"))?;
        // Once a thread has trapped, thread 0 may be about to park: a notify
        // or an epoch bump that landed just before it parked is lost, so
        // repeat both until it returns.
        while !handle.is_finished() {
            if shared.aborted.load(Ordering::SeqCst) {
                shared.wake_all();
                shared.engine.increment_epoch();
            }
            std::thread::sleep(Duration::from_millis(ABORT_NUDGE_MS));
        }
        handle.join().map_err(|_| "thread 0 panicked".to_string())?
    };
    shutdown_workers(&shared);
    if let Some(trap) = shared.first_trap.lock().unwrap().clone() {
        return Err(trap);
    }
    Ok(RunReport {
        exit: main?,
        threads_started: shared.next_tid.load(Ordering::SeqCst) - FIRST_WORKER_TID,
        peak_rss_kib: peak_rss_kib(),
        elapsed: started.elapsed(),
    })
}

fn build_linker(
    engine: &Engine,
    shared: &Arc<SharedEnv>,
    wasi: &Arc<WasiHost>,
) -> wasmtime::Result<Linker<HostState>> {
    let mut linker = Linker::<HostState>::new(engine);
    crate::wasi::add_to_linker(&mut linker)?;
    #[cfg(feature = "vcl-host")]
    crate::vcl::add_to_linker(&mut linker)?;
    let mut scratch = Store::new(
        engine,
        HostState {
            rt_opt: None,
            tid: -1,
            wasi: wasi.clone(),
            memory: Default::default(),
        },
    );
    for (name, mem) in [
        (MEM_WORLD, &shared.mem_world),
        (MEM_SINGLE, &shared.mem_world),
        (MEM_SLABS, &shared.mem_slabs),
    ] {
        if let Some(m) = mem {
            linker.define(
                &mut scratch,
                ENV_MODULE,
                name,
                Extern::SharedMemory(m.clone()),
            )?;
        }
    }
    linker.func_wrap(
        ENV_MODULE,
        DECOMMIT_IMPORT,
        |c: Caller<'_, HostState>, which: i32, offset: i32, len: i32| -> wasmtime::Result<()> {
            c.data()
                .rt()
                .shared
                .decommit(which, offset as u32, len as u32)
                .map_err(|e| wasmtime::format_err!("{e}"))
        },
    )?;
    linker.func_wrap(
        THREAD_SPAWN_MODULE,
        THREAD_SPAWN_IMPORT,
        |c: Caller<'_, HostState>, start_arg: i32| -> i32 {
            spawn_worker(c.data().rt(), start_arg)
        },
    )?;
    Ok(linker)
}

enum Entry<'a> {
    Main(&'a str),
    Worker { start_arg: i32 },
}

/// Runs one thread to its end. Any failure aborts the whole run.
fn run_thread(rt: &Arc<Runtime>, tid: i32, entry: Entry<'_>) -> Result<i64, String> {
    let shared = &rt.shared;
    let result = (|| -> wasmtime::Result<i64> {
        let mut store = Store::new(
            &shared.engine,
            HostState {
                rt_opt: Some(rt.clone()),
                tid,
                wasi: rt.wasi.clone(),
                memory: Default::default(),
            },
        );
        if shared.threaded {
            store.set_epoch_deadline(EPOCH_TRAP_TICKS);
        }
        let instance = rt.linker.instantiate(&mut store, &shared.module)?;
        match entry {
            Entry::Main(name) => {
                let func = instance
                    .get_func(&mut store, name)
                    .ok_or_else(|| wasmtime::format_err!("the module exports no `{name}`"))?;
                let mut results: Vec<Val> =
                    func.ty(&store).results().map(|_| Val::I32(0)).collect();
                func.call(&mut store, &[], &mut results)?;
                // A module with its own worker pool stops it before the
                // host shuts the threads down.
                if let Some(stop) = instance.get_func(&mut store, POOL_STOP_EXPORT) {
                    stop.call(&mut store, &[], &mut [])?;
                }
                Ok(match results.first() {
                    Some(Val::I32(v)) => i64::from(*v),
                    Some(Val::I64(v)) => *v,
                    _ => 0,
                })
            }
            Entry::Worker { start_arg } => {
                let start =
                    instance.get_typed_func::<(i32, i32), ()>(&mut store, THREAD_START_EXPORT)?;
                start.call(&mut store, (tid, start_arg))?;
                Ok(0)
            }
        }
    })();
    match result {
        Ok(v) => Ok(v),
        Err(e) => {
            // After an abort every thread traps on the epoch; only the first
            // failure is the cause.
            let message = format!("thread {tid} trapped: {e:?}");
            shared.abort(message.clone());
            Err(message)
        }
    }
}

/// `wasi:thread-spawn`: starts a worker, or returns [`SPAWN_FAILED`].
fn spawn_worker(rt: &Arc<Runtime>, start_arg: i32) -> i32 {
    let shared = &rt.shared;
    if shared.aborted.load(Ordering::SeqCst) {
        return SPAWN_FAILED;
    }
    let tid = shared.next_tid.fetch_add(1, Ordering::SeqCst);
    if tid - FIRST_WORKER_TID >= shared.max_threads {
        shared.next_tid.fetch_sub(1, Ordering::SeqCst);
        return SPAWN_FAILED;
    }
    let rt2 = rt.clone();
    let spawned = std::thread::Builder::new()
        .stack_size(THREAD_STACK_BYTES)
        .spawn(move || {
            // The builders a worker edits are parked by thread 0's next
            // `vcl_builder_new`, not by a list of this thread's.
            #[cfg(feature = "vcl-host")]
            vesper_cranelift_sys::mark_worker_thread();
            let _ = run_thread(&rt2, tid, Entry::Worker { start_arg });
        });
    match spawned {
        Ok(handle) => {
            shared.workers.lock().unwrap().push(handle);
            tid
        }
        Err(_) => {
            shared.next_tid.fetch_sub(1, Ordering::SeqCst);
            SPAWN_FAILED
        }
    }
}

/// After thread 0 returns: asks parked workers to return, gives them
/// [`SHUTDOWN_GRACE_MS`], then interrupts any still running, and joins all.
fn shutdown_workers(shared: &Arc<SharedEnv>) {
    if let Some(flag) = shared.ctl_word(CTL_SHUTDOWN) {
        flag.store(1, Ordering::SeqCst);
    }
    // What the wasm backend's `vesper_pool_stop` does, for a run whose thread 0
    // trapped before it could call it: the pool's workers wait on the epoch
    // word and leave only when it changes with the stop word set. Without
    // epoch checks nothing else would ever stop them.
    if let Some(stop) = shared.ctl_word(CTL_POOL_STOP) {
        stop.store(1, Ordering::SeqCst);
    }
    if let Some(epoch) = shared.ctl_word(CTL_EPOCH) {
        epoch.fetch_add(1, Ordering::SeqCst);
    }
    shared.wake_all();
    let deadline = Instant::now() + Duration::from_millis(SHUTDOWN_GRACE_MS);
    loop {
        let handle = shared.workers.lock().unwrap().pop();
        let Some(handle) = handle else { break };
        while !handle.is_finished() {
            if Instant::now() >= deadline && !shared.aborted.load(Ordering::SeqCst) {
                // A worker that ignored the flag: interrupt it. The message
                // is not an error of the run.
                shared.aborted.store(true, Ordering::SeqCst);
                shared.engine.increment_epoch();
                shared.wake_all();
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        let _ = handle.join();
    }
}

/// The peak resident set of this process in KiB.
pub fn peak_rss_kib() -> u64 {
    #[cfg(unix)]
    {
        // SAFETY: getrusage fills the struct it is given.
        let mut u: libc::rusage = unsafe { std::mem::zeroed() };
        if unsafe { libc::getrusage(libc::RUSAGE_SELF, &mut u) } == 0 {
            // Linux reports KiB, macOS bytes.
            #[cfg(target_os = "macos")]
            return u.ru_maxrss as u64 / 1024;
            #[cfg(not(target_os = "macos"))]
            return u.ru_maxrss as u64;
        }
    }
    0
}

/// The resident set right now in KiB (Linux only; 0 elsewhere).
pub fn current_rss_kib() -> u64 {
    std::fs::read_to_string("/proc/self/statm")
        .ok()
        .and_then(|s| {
            s.split_whitespace()
                .nth(1)
                .and_then(|p| p.parse::<u64>().ok())
        })
        .map(|pages| pages * 4)
        .unwrap_or(0)
}

/// One wasm page, for tests that size memories.
pub const PAGE: usize = WASM_PAGE_BYTES;

/// Whether the module imports `wasi.thread-spawn`. Text modules are taken to
/// be threaded (the scan reads the binary format).
pub fn spawns_threads(module: &[u8]) -> bool {
    for payload in wasmparser::Parser::new(0).parse_all(module) {
        match payload {
            Ok(wasmparser::Payload::ImportSection(imports)) => {
                for import in imports.into_imports().flatten() {
                    if import.module == THREAD_SPAWN_MODULE && import.name == THREAD_SPAWN_IMPORT {
                        return true;
                    }
                }
                return false;
            }
            Ok(_) => {}
            Err(_) => return true,
        }
    }
    false
}
