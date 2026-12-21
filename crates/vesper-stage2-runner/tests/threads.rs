//! Worker threads, shared memories, the trap protocol and decommit, on
//! modules assembled here: the runner is tested before the wasm backend
//! (slice 3 of #6872) emits modules for it.
use std::sync::mpsc;
use std::time::Duration;
use vesper_stage2_runner::ctl::{
    CTL_ACTIVE_WORKERS, CTL_EPOCH, CTL_POOL_STOP, CTL_TRAP_FLAG, WASM_PAGE_BYTES,
};
use vesper_stage2_runner::{RunOptions, run};
use wasm_encoder::{
    BlockType, CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
    ImportSection, Instruction, MemArg, MemoryType, Module, TypeSection, ValType,
};

/// Where the workers add up their thread ids.
const COUNTER: u64 = 1024;
const WORLD_MIN_PAGES: u64 = 1;
const WORLD_MAX_PAGES: u64 = 4;
const SLAB_MIN_PAGES: u64 = 64;
const SLAB_MAX_PAGES: u64 = 128;
const WORKERS: i32 = 3;
/// 1 + 2 + 3, the thread ids of the workers.
const TID_SUM: i32 = 6;
/// How long a test waits before it calls a hang a failure.
const HANG_SECS: u64 = 30;
/// A write the decommit test makes and expects to be gone.
const MARK: i32 = 7;

const WORLD: u32 = 0;
const SLABS: u32 = 1;
/// The module-local, non-shared scratch memory.
const SCRATCH: u32 = 2;
const THREAD_SPAWN: u32 = 0;
const DECOMMIT: u32 = 1;

/// The runner serves no `vesper:cranelift/vcl` import: a module that still
/// imports one fails to link, even if it never calls it.
#[test]
fn a_module_importing_vcl_does_not_link() {
    const VCL: &str = "vesper:cranelift/vcl@0.1.0";
    const NEW_DATA: &str = "vcl-data-new";
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I64]);
    let mut imports = ImportSection::new();
    imports.import(VCL, NEW_DATA, EntityType::Function(0));
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 1);
    let mut code = CodeSection::new();
    let mut entry = Function::new([]);
    entry.instruction(&Instruction::I64Const(0));
    entry.instruction(&Instruction::End);
    code.function(&entry);
    let mut module = Module::new();
    module.section(&types).section(&imports).section(&funcs);
    module.section(&exports).section(&code);
    let result = run_with_timeout(module.finish(), options());
    let err = result.unwrap_err();
    assert!(err.contains(VCL) && err.contains(NEW_DATA), "{err}");
}

fn mem(memory_index: u32) -> MemArg {
    MemArg {
        offset: 0,
        align: 2,
        memory_index,
    }
}

/// What the workers do after adding their tid to the counter.
#[derive(Clone, Copy)]
enum Worker {
    /// Count down the barrier and notify it.
    Barrier,
    /// Trap before counting down.
    Trap,
    /// Park on the job futex forever, as an idle pool worker does.
    ParkOnEpoch,
    /// Serve the epoch word as the wasm backend's pool workers do: wait for it
    /// to change, and return when it has with the stop word set.
    PoolLike,
}

/// What thread 0 does.
#[derive(Clone, Copy)]
enum Main {
    /// Spawn the workers and park on the barrier until they count down.
    WaitBarrier,
    /// Spawn the workers and return at once.
    SpawnThenReturn,
    /// Spawn the workers and trap.
    SpawnThenTrap,
    /// Write a mark to the slab memory, decommit its page, read it back.
    Decommit,
}

fn module(worker: Worker, main: Main) -> Vec<u8> {
    let mut types = TypeSection::new();
    types.ty().function([ValType::I32], [ValType::I32]); // 0 thread-spawn
    types
        .ty()
        .function([ValType::I32, ValType::I32, ValType::I32], []); // 1 decommit
    types.ty().function([], [ValType::I32]); // 2 run
    types.ty().function([ValType::I32, ValType::I32], []); // 3 wasi_thread_start
    let mut imports = ImportSection::new();
    imports.import("wasi", "thread-spawn", EntityType::Function(0));
    imports.import("env", "vesper_mem_decommit", EntityType::Function(1));
    let shared = |min, max| {
        EntityType::Memory(MemoryType {
            minimum: min,
            maximum: Some(max),
            memory64: false,
            shared: true,
            page_size_log2: None,
        })
    };
    imports.import("env", "mem_world", shared(WORLD_MIN_PAGES, WORLD_MAX_PAGES));
    imports.import("env", "mem_slabs", shared(SLAB_MIN_PAGES, SLAB_MAX_PAGES));
    let mut funcs = FunctionSection::new();
    funcs.function(2);
    funcs.function(3);
    let mut memories = wasm_encoder::MemorySection::new();
    memories.memory(MemoryType {
        minimum: 1,
        maximum: Some(1),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 2);
    exports.export("wasi_thread_start", ExportKind::Func, 3);
    let mut code = CodeSection::new();
    code.function(&run_function(main));
    code.function(&start_function(worker));
    let mut m = Module::new();
    m.section(&types)
        .section(&imports)
        .section(&funcs)
        .section(&memories);
    m.section(&exports).section(&code);
    m.finish()
}

fn decommit_function() -> Function {
    let mut f = Function::new([]);
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::I32Const(MARK));
    f.instruction(&Instruction::I32Store(mem(SLABS)));
    f.instruction(&Instruction::I32Const(SLABS as i32));
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::I32Const(WASM_PAGE_BYTES as i32));
    f.instruction(&Instruction::Call(DECOMMIT));
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::I32Load(mem(SLABS)));
    f.instruction(&Instruction::End);
    f
}

fn run_function(main: Main) -> Function {
    if matches!(main, Main::Decommit) {
        return decommit_function();
    }
    let mut f = Function::new([(1, ValType::I32)]);
    f.instruction(&Instruction::I32Const(CTL_ACTIVE_WORKERS as i32));
    f.instruction(&Instruction::I32Const(WORKERS));
    f.instruction(&Instruction::I32AtomicStore(mem(WORLD)));
    for _ in 0..WORKERS {
        f.instruction(&Instruction::I32Const(0));
        f.instruction(&Instruction::Call(THREAD_SPAWN));
        f.instruction(&Instruction::Drop);
    }
    if matches!(main, Main::SpawnThenTrap) {
        f.instruction(&Instruction::Unreachable);
    }
    if matches!(main, Main::WaitBarrier) {
        // while (active != 0) { if trap flag { unreachable }; wait32(active, seen, forever) }
        // (the wasm backend's pool code polls the flag the same way)
        f.instruction(&Instruction::Block(BlockType::Empty));
        f.instruction(&Instruction::Loop(BlockType::Empty));
        f.instruction(&Instruction::I32Const(CTL_TRAP_FLAG as i32));
        f.instruction(&Instruction::I32AtomicLoad(mem(WORLD)));
        f.instruction(&Instruction::If(BlockType::Empty));
        f.instruction(&Instruction::Unreachable);
        f.instruction(&Instruction::End);
        f.instruction(&Instruction::I32Const(CTL_ACTIVE_WORKERS as i32));
        f.instruction(&Instruction::I32AtomicLoad(mem(WORLD)));
        f.instruction(&Instruction::LocalSet(0));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I32Eqz);
        f.instruction(&Instruction::BrIf(1));
        f.instruction(&Instruction::I32Const(CTL_ACTIVE_WORKERS as i32));
        f.instruction(&Instruction::LocalGet(0));
        f.instruction(&Instruction::I64Const(-1));
        f.instruction(&Instruction::MemoryAtomicWait32(mem(WORLD)));
        f.instruction(&Instruction::Drop);
        f.instruction(&Instruction::Br(0));
        f.instruction(&Instruction::End);
        f.instruction(&Instruction::End);
    }
    // counter + (1000 if this thread's scratch memory was touched)
    f.instruction(&Instruction::I32Const(COUNTER as i32));
    f.instruction(&Instruction::I32AtomicLoad(mem(WORLD)));
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::I32Load(mem(SCRATCH)));
    f.instruction(&Instruction::I32Const(1000));
    f.instruction(&Instruction::I32Mul);
    f.instruction(&Instruction::I32Add);
    f.instruction(&Instruction::End);
    f
}

fn start_function(worker: Worker) -> Function {
    // Locals 2 and 3: the epoch last served and the epoch just read.
    let mut f = Function::new([(2, ValType::I32)]);
    // scratch[0] = tid
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::LocalGet(0));
    f.instruction(&Instruction::I32Store(mem(SCRATCH)));
    // counter += scratch[0]
    f.instruction(&Instruction::I32Const(COUNTER as i32));
    f.instruction(&Instruction::I32Const(0));
    f.instruction(&Instruction::I32Load(mem(SCRATCH)));
    f.instruction(&Instruction::I32AtomicRmwAdd(mem(WORLD)));
    f.instruction(&Instruction::Drop);
    match worker {
        Worker::Trap => {
            f.instruction(&Instruction::Unreachable);
        }
        Worker::ParkOnEpoch => {
            f.instruction(&Instruction::I32Const(CTL_EPOCH as i32));
            f.instruction(&Instruction::I32Const(0));
            f.instruction(&Instruction::I64Const(-1));
            f.instruction(&Instruction::MemoryAtomicWait32(mem(WORLD)));
            f.instruction(&Instruction::Drop);
        }
        Worker::PoolLike => {
            f.instruction(&Instruction::Block(BlockType::Empty));
            f.instruction(&Instruction::Loop(BlockType::Empty));
            f.instruction(&Instruction::I32Const(CTL_EPOCH as i32));
            f.instruction(&Instruction::LocalGet(2));
            f.instruction(&Instruction::I64Const(-1));
            f.instruction(&Instruction::MemoryAtomicWait32(mem(WORLD)));
            f.instruction(&Instruction::Drop);
            f.instruction(&Instruction::I32Const(CTL_EPOCH as i32));
            f.instruction(&Instruction::I32AtomicLoad(mem(WORLD)));
            f.instruction(&Instruction::LocalTee(3));
            f.instruction(&Instruction::LocalGet(2));
            f.instruction(&Instruction::I32Eq);
            f.instruction(&Instruction::BrIf(0));
            f.instruction(&Instruction::LocalGet(3));
            f.instruction(&Instruction::LocalSet(2));
            f.instruction(&Instruction::I32Const(CTL_POOL_STOP as i32));
            f.instruction(&Instruction::I32AtomicLoad(mem(WORLD)));
            f.instruction(&Instruction::BrIf(1));
            f.instruction(&Instruction::Br(0));
            f.instruction(&Instruction::End);
            f.instruction(&Instruction::End);
        }
        Worker::Barrier => {
            f.instruction(&Instruction::I32Const(CTL_ACTIVE_WORKERS as i32));
            f.instruction(&Instruction::I32Const(1));
            f.instruction(&Instruction::I32AtomicRmwSub(mem(WORLD)));
            f.instruction(&Instruction::Drop);
            f.instruction(&Instruction::I32Const(CTL_ACTIVE_WORKERS as i32));
            f.instruction(&Instruction::I32Const(-1));
            f.instruction(&Instruction::MemoryAtomicNotify(mem(WORLD)));
            f.instruction(&Instruction::Drop);
        }
    }
    f.instruction(&Instruction::End);
    f
}

fn options() -> RunOptions {
    RunOptions {
        entry: "run".into(),
        ..RunOptions::default()
    }
}

/// Runs on a thread so a hang fails the test instead of the suite.
fn run_with_timeout(
    bytes: Vec<u8>,
    opts: RunOptions,
) -> Result<vesper_stage2_runner::RunReport, String> {
    let (tx, rx) = mpsc::channel();
    std::thread::spawn(move || {
        let _ = tx.send(run(&bytes, &opts));
    });
    rx.recv_timeout(Duration::from_secs(HANG_SECS))
        .expect("the run hung")
}

#[test]
fn workers_share_the_world_memory_and_keep_their_own_scratch() {
    let r = run_with_timeout(module(Worker::Barrier, Main::WaitBarrier), options()).unwrap();
    // Each worker added its tid; thread 0's own scratch memory stayed zero.
    assert_eq!(r.exit, i64::from(TID_SUM));
    assert_eq!(r.threads_started, WORKERS);
}

#[test]
fn cached_code_reuses_compilation_but_starts_a_fresh_pool() {
    let directory =
        std::env::temp_dir().join(format!("vesper-stage2-runner-{}-cache", std::process::id()));
    std::fs::create_dir(&directory).unwrap();
    let mut config = wasmtime::CacheConfig::new();
    config.with_directory(&directory);
    let cache = wasmtime::Cache::new(config).unwrap();
    let opts = RunOptions {
        cache: Some(cache.clone()),
        ..options()
    };
    let bytes = module(Worker::Barrier, Main::WaitBarrier);
    for _ in 0..2 {
        let r = run_with_timeout(bytes.clone(), opts.clone()).unwrap();
        assert_eq!(r.exit, i64::from(TID_SUM));
        assert_eq!(r.threads_started, WORKERS);
    }
    assert_eq!(cache.cache_misses(), 1);
    assert_eq!(cache.cache_hits(), 1);
    drop(opts);
    drop(cache);
    std::fs::remove_dir_all(directory).unwrap();
}

#[test]
fn a_reused_module_has_fresh_shared_memory_and_thread_ids() {
    use vesper_stage2_runner::threads::PreparedRun;

    let bytes = module(Worker::Barrier, Main::WaitBarrier);
    let mut prepared = PreparedRun::new(&bytes, options()).unwrap();
    for pass in 0..2 {
        let mut previous = (Duration::ZERO, Duration::ZERO);
        let r = prepared
            .run_sampled(Duration::ZERO, |elapsed, cpu, _rss| {
                assert!(elapsed >= previous.0);
                assert!(cpu >= previous.1);
                previous = (elapsed, cpu);
            })
            .unwrap();
        assert_eq!(r.exit, i64::from(TID_SUM));
        assert_eq!(r.threads_started, WORKERS);
        assert!(r.elapsed >= r.compile_elapsed + previous.0);
        assert!(r.execution_cpu >= previous.1);
        if pass != 0 {
            assert_eq!(r.compile_elapsed, Duration::ZERO);
            assert_eq!(r.compile_cpu, Duration::ZERO);
        }
    }
}

#[test]
fn workers_run_in_a_module_compiled_without_epoch_checks() {
    let opts = RunOptions {
        epoch_interrupts: false,
        ..options()
    };
    let r = run_with_timeout(module(Worker::Barrier, Main::WaitBarrier), opts).unwrap();
    assert_eq!(r.exit, i64::from(TID_SUM));
    assert_eq!(r.threads_started, WORKERS);
}

#[test]
fn a_worker_trap_still_fails_the_run_without_epoch_checks() {
    let opts = RunOptions {
        epoch_interrupts: false,
        ..options()
    };
    let e = run_with_timeout(module(Worker::Trap, Main::WaitBarrier), opts).unwrap_err();
    assert!(e.contains("unreachable"), "{e}");
}

#[test]
fn a_trap_in_thread_zero_stops_pool_workers_without_epoch_checks() {
    // The workers wait on the epoch word like the backend's pool and leave
    // only when it changes with the stop word set, which `vesper_pool_stop`
    // does and a trapped thread 0 never reaches.
    let opts = RunOptions {
        epoch_interrupts: false,
        ..options()
    };
    let e = run_with_timeout(module(Worker::PoolLike, Main::SpawnThenTrap), opts).unwrap_err();
    assert!(e.contains("unreachable"), "{e}");
}

#[test]
fn a_worker_trap_wakes_thread_zero_instead_of_deadlocking_it() {
    let e = run_with_timeout(module(Worker::Trap, Main::WaitBarrier), options()).unwrap_err();
    assert!(e.contains("trapped"), "{e}");
    // The first failure is the cause: a worker's unreachable, not the epoch
    // interrupt that then stopped thread 0.
    assert!(e.contains("unreachable"), "{e}");
}

#[test]
fn parked_workers_are_released_when_thread_zero_returns() {
    // Thread 0 returns at once; the workers sit in wait32 on the job futex.
    // Without the shutdown flag and wake the run would never end.
    let r = run_with_timeout(
        module(Worker::ParkOnEpoch, Main::SpawnThenReturn),
        options(),
    );
    assert!(r.is_ok() || r.unwrap_err().contains("interrupt"));
}

#[test]
fn spawn_past_the_thread_limit_fails() {
    let opts = RunOptions {
        max_threads: 1,
        ..options()
    };
    // The second spawn returns -1, which the module drops; the barrier then
    // never reaches zero, so the run must be stopped by the epoch instead.
    let (tx, rx) = mpsc::channel();
    let bytes = module(Worker::Barrier, Main::SpawnThenReturn);
    std::thread::spawn(move || {
        let _ = tx.send(run(&bytes, &opts));
    });
    let r = rx
        .recv_timeout(Duration::from_secs(HANG_SECS))
        .expect("the run hung")
        .unwrap();
    assert_eq!(r.threads_started, 1);
}

#[test]
fn a_guest_can_decommit_its_slab_pages() {
    let r = run_with_timeout(module(Worker::Barrier, Main::Decommit), options()).unwrap();
    assert_eq!(r.exit, 0, "the page still held the mark");
}

#[test]
fn decommit_zeroes_pages_and_returns_them() {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32};
    use vesper_stage2_runner::shared::{DECOMMIT_SLABS, SharedEnv};
    const FILL_PAGES: usize = 1024; // 64 MiB
    let engine = vesper_stage2_runner::threads::build_engine(&options(), true).unwrap();
    let slabs = wasmtime::SharedMemory::new(
        &engine,
        wasmtime::MemoryType::shared(FILL_PAGES as u32, FILL_PAGES as u32 * 2).unwrap(),
    )
    .unwrap();
    let env = SharedEnv {
        engine: engine.clone(),
        module: wasmtime::Module::new(&engine, Module::new().finish()).unwrap(),
        mem_world: None,
        mem_slabs: Some(slabs.clone()),
        protected_world_bytes: AtomicU32::new(0),
        threaded: true,
        max_threads: 0,
        next_tid: AtomicI32::new(1),
        aborted: AtomicBool::new(false),
        first_trap: Mutex::new(None),
        workers: Mutex::new(Vec::new()),
    };
    let data = slabs.data();
    for page in 0..FILL_PAGES {
        // SAFETY: in bounds; no other thread touches the memory.
        unsafe {
            std::ptr::write_bytes(
                data[page * WASM_PAGE_BYTES].get(),
                MARK as u8,
                WASM_PAGE_BYTES,
            )
        };
    }
    let full = vesper_stage2_runner::threads::current_rss_kib();
    env.decommit(DECOMMIT_SLABS, 0, (FILL_PAGES * WASM_PAGE_BYTES) as u32)
        .unwrap();
    let after = vesper_stage2_runner::threads::current_rss_kib();
    // SAFETY: as above.
    assert!((0..FILL_PAGES).all(|p| unsafe { *data[p * WASM_PAGE_BYTES].get() } == 0));
    if full > 0 {
        // 64 MiB came back (allow slack for the rest of the process).
        assert!(full - after >= 48 * 1024, "rss {full} KiB -> {after} KiB");
    }
    // Misaligned and out-of-range requests are refused.
    assert!(
        env.decommit(DECOMMIT_SLABS, 1, WASM_PAGE_BYTES as u32)
            .is_err()
    );
    assert!(env.decommit(DECOMMIT_SLABS, 0, u32::MAX - 0xffff).is_err());
    assert!(env.decommit(7, 0, 0).is_err());
}

/// A module with one imported shared memory named `memory` and a pool-stop
/// export that traps, so the test can see that thread 0 calls it.
fn single_memory_module() -> Vec<u8> {
    let mut types = TypeSection::new();
    types.ty().function([], [ValType::I32]);
    types.ty().function([], []);
    let mut imports = ImportSection::new();
    imports.import(
        "env",
        "memory",
        EntityType::Memory(MemoryType {
            minimum: WORLD_MIN_PAGES,
            maximum: Some(WORLD_MAX_PAGES),
            memory64: false,
            shared: true,
            page_size_log2: None,
        }),
    );
    let mut funcs = FunctionSection::new();
    funcs.function(0);
    funcs.function(1);
    let mut exports = ExportSection::new();
    exports.export("run", ExportKind::Func, 0);
    exports.export("vesper_pool_stop", ExportKind::Func, 1);
    let mut code = CodeSection::new();
    let mut run = Function::new([]);
    run.instruction(&Instruction::I32Const(0));
    run.instruction(&Instruction::I32Const(MARK));
    run.instruction(&Instruction::I32Store(mem(WORLD)));
    run.instruction(&Instruction::I32Const(0));
    run.instruction(&Instruction::I32Load(mem(WORLD)));
    run.instruction(&Instruction::End);
    code.function(&run);
    let mut stop = Function::new([]);
    stop.instruction(&Instruction::Unreachable);
    stop.instruction(&Instruction::End);
    code.function(&stop);
    let mut m = Module::new();
    m.section(&types).section(&imports).section(&funcs);
    m.section(&exports).section(&code);
    m.finish()
}

#[test]
fn a_single_shared_memory_is_the_world_and_the_pool_is_stopped() {
    let e = run_with_timeout(single_memory_module(), options()).unwrap_err();
    // `run` got past the shared-memory store and load; the trap is the
    // pool-stop export the host called after it.
    assert!(e.contains("unreachable"), "{e}");
}
