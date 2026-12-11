//! Compile bounded groups of already-lowered functions without sharing a module.
use super::function_cache::FunctionCache;
use cranelift_codegen::{
    CompiledCode, Context, control::ControlPlane, ir::Function, isa::TargetIsa,
};
use cranelift_module::{FuncId, Module, ModuleReloc};
use std::borrow::Cow;
use std::cell::RefCell;
use std::sync::{
    Arc,
    atomic::{AtomicU32, Ordering::Relaxed},
    mpsc,
};
use std::time::Duration;

const MAX_WORKERS: usize = 4;
const MIN_FUNCTIONS: usize = 32;
const FUNCTIONS_PER_WORKER: usize = 16;
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;
const FRAME_INTERVAL: Duration = Duration::from_millis(50);

#[derive(Clone, Copy)]
pub struct WorkerProgress {
    pub function: u32,
    pub completed: u32,
    pub cache_hits: u32,
}

#[derive(Default)]
#[repr(align(64))]
struct WorkerSlot {
    function: AtomicU32,
    completed: AtomicU32,
    cache_hits: AtomicU32,
}

impl WorkerSlot {
    fn snapshot(&self) -> WorkerProgress {
        WorkerProgress {
            function: self.function.load(Relaxed),
            completed: self.completed.load(Relaxed),
            cache_hits: self.cache_hits.load(Relaxed),
        }
    }
}

type WorkerUpdate = dyn Fn(&[WorkerProgress], bool) + Send + Sync;

#[derive(Clone)]
struct Observer {
    live: bool,
    update: Arc<WorkerUpdate>,
}

thread_local! {
    static OBSERVER: RefCell<Option<Observer>> = const { RefCell::new(None) };
}

/// Observe native function batches on this thread for the lifetime of one build.
pub fn with_worker_progress<T>(
    live: bool,
    observe: impl Fn(&[WorkerProgress], bool) + Send + Sync + 'static,
    build: impl FnOnce() -> T,
) -> T {
    struct Restore(Option<Observer>);
    impl Drop for Restore {
        fn drop(&mut self) {
            OBSERVER.replace(self.0.take());
        }
    }

    let _restore = Restore(OBSERVER.replace(Some(Observer {
        live,
        update: Arc::new(observe),
    })));
    build()
}

pub(super) fn record_serial_function(cache_hit: bool) {
    OBSERVER.with(|observer| {
        if let Some(observer) = observer.borrow().as_ref() {
            (observer.update)(
                &[WorkerProgress {
                    function: 0,
                    completed: 1,
                    cache_hits: u32::from(cache_hit),
                }],
                true,
            );
        }
    });
}

pub(super) struct Batch<'a> {
    workers: usize,
    jobs: Vec<Job<'a>>,
    cache: FunctionCache,
}

struct Job<'a> {
    id: FuncId,
    name: Cow<'a, str>,
    function: Function,
}

struct Definition {
    code: CompiledCode,
    relocs: Vec<ModuleReloc>,
}

thread_local! {
    static COMPILING_PACKAGE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn worker_count() -> usize {
    if COMPILING_PACKAGE.get() {
        return 1;
    }
    let available = std::thread::available_parallelism().map_or(1, usize::from);
    let requested = std::env::var("VESPER_NATIVE_CODEGEN_THREADS")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(available);
    requested.clamp(1, available.min(MAX_WORKERS))
}

/// Compile independent packages in input order within the native worker limit.
/// Process- or thread-specific codegen hooks retain their calling thread.
pub fn compile_packages<T: Sync, U: Send>(
    inputs: &[T],
    compile: impl Fn(&T) -> Result<Option<U>, String> + Sync,
) -> Result<Option<Vec<U>>, String> {
    let workers = worker_count().min(inputs.len());
    if workers <= 1 || crate::codegen_swap::installed().any() {
        return inputs.iter().map(compile).collect();
    }
    std::thread::scope(|scope| {
        let compile = &compile;
        let mut jobs = Vec::with_capacity(workers);
        for chunk in inputs.chunks(inputs.len().div_ceil(workers)) {
            jobs.push(
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, move || {
                        COMPILING_PACKAGE.set(true);
                        chunk
                            .iter()
                            .map(compile)
                            .collect::<Result<Option<Vec<_>>, _>>()
                    })
                    .map_err(|error| format!("could not start a native package worker: {error}"))?,
            );
        }
        let mut objects = Vec::with_capacity(inputs.len());
        for job in jobs {
            let Some(batch) = job
                .join()
                .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?
            else {
                return Ok(None);
            };
            objects.extend(batch);
        }
        Ok(Some(objects))
    })
}

impl<'a> Batch<'a> {
    pub(super) fn new(functions: usize) -> Option<Self> {
        let workers = worker_count();
        (workers > 1 && functions >= MIN_FUNCTIONS).then(|| Self {
            workers,
            jobs: Vec::with_capacity(workers * FUNCTIONS_PER_WORKER),
            cache: FunctionCache::default(),
        })
    }

    pub(super) fn push(
        &mut self,
        module: &mut impl Module,
        id: FuncId,
        name: impl Into<Cow<'a, str>>,
        function: Function,
    ) -> Result<(), String> {
        self.jobs.push(Job {
            id,
            name: name.into(),
            function,
        });
        if self.jobs.len() == self.workers * FUNCTIONS_PER_WORKER {
            self.flush(module)?;
        }
        Ok(())
    }

    pub(super) fn flush(&mut self, module: &mut impl Module) -> Result<(), String> {
        if self.jobs.is_empty() {
            return Ok(());
        }
        let defs = compile(module.isa(), &mut self.jobs, self.workers, &self.cache)?;
        for (job, def) in self.jobs.drain(..).zip(defs) {
            let buffer = &def.code.buffer;
            module
                .define_function_bytes(
                    job.id,
                    u64::from(buffer.alignment),
                    buffer.data(),
                    &def.relocs,
                )
                .map_err(|error| format!("native codegen '{}': {error}", job.name))?;
        }
        Ok(())
    }
}

fn compile(
    isa: &dyn TargetIsa,
    jobs: &mut [Job<'_>],
    workers: usize,
    cache: &FunctionCache,
) -> Result<Vec<Definition>, String> {
    let Some(observer) = OBSERVER.with(|observer| observer.borrow().clone()) else {
        return compile_workers(isa, jobs, workers, cache, None);
    };
    let slots: [WorkerSlot; MAX_WORKERS] = std::array::from_fn(|_| WorkerSlot::default());
    let result = if observer.live {
        std::thread::scope(|scope| {
            let (stop, ticker) = mpsc::channel::<()>();
            let slots = &slots;
            let update = &observer.update;
            let tick = std::thread::Builder::new().spawn_scoped(scope, move || {
                let mut painted = false;
                while ticker.recv_timeout(FRAME_INTERVAL) == Err(mpsc::RecvTimeoutError::Timeout) {
                    let snapshot = slots.each_ref().map(WorkerSlot::snapshot);
                    update(&snapshot, false);
                    painted = true;
                }
                if painted {
                    update(&[], false);
                }
            });
            let result = compile_workers(isa, jobs, workers, cache, Some(slots));
            drop(stop);
            if let Ok(tick) = tick {
                let _ = tick.join();
            }
            result
        })
    } else {
        compile_workers(isa, jobs, workers, cache, Some(&slots))
    };
    let snapshot = slots.each_ref().map(WorkerSlot::snapshot);
    (observer.update)(&snapshot, true);
    result
}

fn compile_workers(
    isa: &dyn TargetIsa,
    jobs: &mut [Job<'_>],
    workers: usize,
    cache: &FunctionCache,
    slots: Option<&[WorkerSlot; MAX_WORKERS]>,
) -> Result<Vec<Definition>, String> {
    std::thread::scope(|scope| {
        let mut chunks = jobs.chunks_mut(jobs.len().div_ceil(workers));
        let local = chunks.next().expect("a batch has jobs");
        let other = chunks
            .enumerate()
            .map(|(index, chunk)| {
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, move || {
                        compile_chunk(isa, chunk, cache, slots.map(|slots| &slots[index + 1]))
                    })
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("could not start a native codegen worker: {error}"))?;
        let mut defs = compile_chunk(isa, local, cache, slots.map(|slots| &slots[0]))?;
        for worker in other {
            defs.extend(
                worker
                    .join()
                    .unwrap_or_else(|error| std::panic::resume_unwind(error))?,
            );
        }
        Ok(defs)
    })
}

fn compile_chunk(
    isa: &dyn TargetIsa,
    jobs: &mut [Job<'_>],
    cache: &FunctionCache,
    slot: Option<&WorkerSlot>,
) -> Result<Vec<Definition>, String> {
    let mut context = Context::new();
    let mut defs = Vec::with_capacity(jobs.len());
    for (index, job) in jobs.iter_mut().enumerate() {
        if let Some(slot) = slot {
            slot.function
                .store(u32::try_from(index + 1).unwrap_or(u32::MAX), Relaxed);
        }
        context.func = std::mem::replace(&mut job.function, Function::new());
        let hit = cache.compile(isa, &mut context, &mut ControlPlane::default());
        if let Some(slot) = slot {
            if let Ok(hit) = hit.as_ref() {
                slot.completed.fetch_add(1, Relaxed);
                slot.cache_hits.fetch_add(u32::from(*hit), Relaxed);
            }
            slot.function.store(0, Relaxed);
        }
        hit.map_err(|error| format!("native codegen '{}': {error}", job.name))?;
        let code = context.take_compiled_code().expect("function was compiled");
        let relocs = code
            .buffer
            .relocs()
            .iter()
            .map(|reloc| ModuleReloc::from_mach_reloc(reloc, &context.func, job.id))
            .collect();
        defs.push(Definition { code, relocs });
        context.clear();
    }
    Ok(defs)
}
