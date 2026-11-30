//! Compile bounded groups of already-lowered functions without sharing a module.
use super::function_cache::FunctionCache;
use cranelift_codegen::{
    CompiledCode, Context, control::ControlPlane, ir::Function, isa::TargetIsa,
};
use cranelift_module::{FuncId, Module, ModuleReloc};
use std::borrow::Cow;

const MAX_WORKERS: usize = 4;
const MIN_FUNCTIONS: usize = 32;
const FUNCTIONS_PER_WORKER: usize = 16;
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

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
    std::thread::scope(|scope| {
        let mut chunks = jobs.chunks_mut(jobs.len().div_ceil(workers));
        let local = chunks.next().expect("a batch has jobs");
        let other = chunks
            .map(|chunk| {
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK_BYTES)
                    .spawn_scoped(scope, || compile_chunk(isa, chunk, cache))
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| format!("could not start a native codegen worker: {error}"))?;
        let mut defs = compile_chunk(isa, local, cache)?;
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
) -> Result<Vec<Definition>, String> {
    let mut context = Context::new();
    let mut defs = Vec::with_capacity(jobs.len());
    for job in jobs {
        context.func = std::mem::replace(&mut job.function, Function::new());
        cache
            .compile(isa, &mut context, &mut ControlPlane::default())
            .map_err(|error| format!("native codegen '{}': {error}", job.name))?;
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
