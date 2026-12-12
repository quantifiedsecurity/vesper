//! Interpret serial Stage 2 core modules. This host does not register VCL
//! imports, spawn workers, or dispatch to another engine on failure.

mod component;
mod engine;
#[path = "../../vesper-stage2-runner/src/wasi.rs"]
mod wasi;

use std::time::Instant;
pub use wasi::WasiHost;
use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};

pub const RUN_EXPORT: &str = "wasi:cli/run@0.2.0#run";
const MONOTONIC_CLOCK: &str = "wasi:clocks/monotonic-clock@0.2.0";
const NOW: &str = "now";

// Large generated Stage 2 functions can exhaust Wasmi's default value
// stack when compiling the native backend. Match the Stage 2 gate's stack
// budget, independently of guest linear memory limits.
const STAGE2_STACK_BYTES: usize = 16 * 1024 * 1024;

/// The Stage 2 seed wraps its main module in a WASI 0.2 component.
/// The lowered imports of that module also work with bare serial builders.
pub fn run(bytes: &[u8], host: WasiHost) -> Result<i32, String> {
    run_with_limit(bytes, host, None)
}

/// Limit each guest linear memory, including its initial allocation.
pub fn run_with_limit(
    bytes: &[u8],
    host: WasiHost,
    max_memory: Option<usize>,
) -> Result<i32, String> {
    let core = component::command_module(bytes)?;
    let mut config = Config::default();
    config.set_max_stack_height(STAGE2_STACK_BYTES);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, core).map_err(|e| format!("module: {e}"))?;
    for import in module.imports() {
        if !component::is_wasi_function(import.module(), import.name()) {
            return Err(format!(
                "unsupported import {}#{}",
                import.module(),
                import.name()
            ));
        }
    }
    let mut linker = Linker::new(&engine);
    wasi::add_to_linker(&mut linker).map_err(|e| format!("WASI imports: {e}"))?;
    // The WASI instant is an unsigned nanosecond count from an arbitrary
    // origin. As in the component host, each command gets its own origin.
    let origin = Instant::now();
    linker
        .func_wrap(MONOTONIC_CLOCK, NOW, move || {
            u64::try_from(origin.elapsed().as_nanos()).unwrap_or(u64::MAX)
        })
        .map_err(|e| format!("WASI clock: {e}"))?;
    let mut limits = StoreLimitsBuilder::new();
    if let Some(bytes) = max_memory {
        limits = limits.memory_size(bytes);
    }
    let mut store = Store::new(
        &engine,
        engine::HostState {
            wasi: host.into(),
            memory: Default::default(),
            limits: limits.build(),
        },
    );
    store.limiter(|state| &mut state.limits);
    let instance = linker
        .instantiate_and_start(&mut store, &module)
        .map_err(|e| format!("instantiate: {e}"))?;
    let entry = instance
        .get_typed_func::<(), i32>(&store, RUN_EXPORT)
        .map_err(|e| format!("export {RUN_EXPORT}: {e}"))?;
    entry.call(&mut store, ()).map_err(|e| format!("run: {e}"))
}
