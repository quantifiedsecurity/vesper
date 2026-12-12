//! Fuel-metered Preview 1 commands for in-memory compiler tools. This
//! intentionally has a smaller interface than the component step host.
//! Source and products only cross the boundary via bounded memory pipes.

use super::{Limiter, MAX_WASM_STACK_BYTES, apply_determinism, classify_trap, host_err};
use crate::{Determinism, ResourceLimits, SandboxError};
use wasmtime::{Config, Engine, InstancePre, Linker, Module, Store};
use wasmtime_wasi::p1::{self, WasiP1Ctx};
use wasmtime_wasi::p2::pipe::{MemoryInputPipe, MemoryOutputPipe};
use wasmtime_wasi::{I32Exit, WasiCtxBuilder};

const WASI: &str = "wasi_snapshot_preview1";
const START: &str = "_start";
// No path, socket, poll, thread or filesystem mutation imports. Even a
// malicious guest cannot block the caller on external events between ticks.
const IMPORTS: &[&str] = &[
    "args_get",
    "args_sizes_get",
    "environ_get",
    "environ_sizes_get",
    "clock_time_get",
    "proc_exit",
    "fd_close",
    "fd_fdstat_get",
    "fd_read",
    "fd_write",
    "fd_seek",
];

struct State {
    ctx: WasiP1Ctx,
    limiter: Limiter,
}

/// Compiled once and instantiated in a fresh store for every request.
pub struct CompilerGuest(InstancePre<State>);

pub struct Output {
    pub status: i32,
    pub bytes: Vec<u8>,
    pub diagnostics: Vec<u8>,
    pub fuel_consumed: u64,
}

impl CompilerGuest {
    pub fn new(wasm: &[u8]) -> Result<Self, SandboxError> {
        let mut config = Config::new();
        config
            .consume_fuel(true)
            .wasm_exceptions(true)
            .cranelift_nan_canonicalization(true)
            .relaxed_simd_deterministic(true)
            .max_wasm_stack(MAX_WASM_STACK_BYTES);
        let engine = Engine::new(&config).map_err(host_err)?;
        let module = Module::from_binary(&engine, wasm).map_err(|e| SandboxError::Compile {
            message: format!("{e:#}"),
        })?;
        for import in module.imports() {
            if import.module() != WASI || !IMPORTS.contains(&import.name()) {
                return Err(SandboxError::Link {
                    message: format!(
                        "compiler import denied: {}::{}",
                        import.module(),
                        import.name()
                    ),
                });
            }
        }
        let mut linker = Linker::new(&engine);
        p1::add_to_linker_sync(&mut linker, |state: &mut State| &mut state.ctx)
            .map_err(host_err)?;
        Ok(Self(linker.instantiate_pre(&module).map_err(|e| {
            SandboxError::Link {
                message: format!("{e:#}"),
            }
        })?))
    }

    pub fn run(
        &self,
        args: &[&str],
        input: &[u8],
        limits: &ResourceLimits,
    ) -> Result<Output, SandboxError> {
        if input.len() > limits.max_stdio_bytes {
            return Err(host_err("compiler input exceeds stdio limit"));
        }
        let stdout = MemoryOutputPipe::new(limits.max_stdio_bytes);
        let stderr = MemoryOutputPipe::new(limits.max_stdio_bytes);
        let mut wasi = WasiCtxBuilder::new();
        wasi.args(args)
            .stdin(MemoryInputPipe::new(input.to_owned()))
            .stdout(stdout.clone())
            .stderr(stderr.clone())
            .allow_tcp(false)
            .allow_udp(false)
            .allow_ip_name_lookup(false);
        apply_determinism(&mut wasi, &Determinism::default());
        let mut store = Store::new(
            self.0.module().engine(),
            State {
                ctx: wasi.build_p1(),
                limiter: Limiter::new(limits),
            },
        );
        store.limiter(|s| &mut s.limiter);
        store.set_fuel(limits.fuel).map_err(host_err)?;
        let instance = self
            .0
            .instantiate(&mut store)
            .map_err(|e| classify_trap(&e, limits, &store.data().limiter))?;
        let start = instance
            .get_typed_func::<(), ()>(&mut store, START)
            .map_err(host_err)?;
        let result = start.call(&mut store, ());
        let limiter = &store.data().limiter;
        if let Some(error) = limiter.denial() {
            return Err(error);
        }
        let status = match result {
            Ok(()) => 0,
            Err(e) => match e.downcast_ref::<I32Exit>() {
                Some(exit) => exit.0,
                None => return Err(classify_trap(&e, limits, limiter)),
            },
        };
        Ok(Output {
            status,
            bytes: stdout.contents().to_vec(),
            diagnostics: stderr.contents().to_vec(),
            fuel_consumed: limits.fuel - store.get_fuel().map_err(host_err)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiler_has_no_files_or_network_and_loops_exhaust_fuel() {
        for name in ["path_open", "sock_accept", "poll_oneoff"] {
            let wasm =
                wat::parse_str(format!(r#"(module (import "{WASI}" "{name}" (func)))"#)).unwrap();
            assert!(matches!(
                CompilerGuest::new(&wasm),
                Err(SandboxError::Link { .. })
            ));
        }
        let wasm = wat::parse_str(r#"(module (func (export "_start") (loop br 0)))"#).unwrap();
        let guest = CompilerGuest::new(&wasm).unwrap();
        let limits = ResourceLimits {
            fuel: 100,
            ..Default::default()
        };
        assert!(matches!(
            guest.run(&[], &[], &limits),
            Err(SandboxError::FuelExhausted { .. })
        ));
    }
}
