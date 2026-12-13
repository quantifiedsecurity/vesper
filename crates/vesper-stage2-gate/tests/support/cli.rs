//! Runs a Stage 2-built command line program in process, as a shell would:
//! its arguments, a working directory, and its exit status (`main`'s
//! result) with what it printed on stdout and stderr.
use super::{PreparedComponent, WasiHost};
use std::path::PathBuf;

/// The most a run may print on each stream.
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
/// Wasmtime fuel of one command. `check packages/vesper-driver-engines` takes
/// 23 billion since the checker runs over packages that name `Telemetrable`
/// (#6730).
const COMMAND_FUEL: u64 = 40_000_000_000;
/// The build UI variable and the mode that prints plain diagnostics: the
/// recorded answers are plain stderr, as a run with redirected stderr gives
/// when it asks for no visualizer.
pub const BUILD_UI_VARIABLE: &str = "VESPER_BUILD_UI";
pub const PLAIN_BUILD_UI: &str = "simple";

/// What one run of the program answered.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub code: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl PreparedComponent {
    /// Runs `main` with `args` (the program name first), `cwd` preopened as
    /// `.` and `/` preopened as itself, so relative and absolute paths both
    /// resolve as they do for a native process.
    pub fn answer(&self, args: &[String], cwd: &std::path::Path) -> Result<Answer, String> {
        self.answer_with_env(args, cwd, &[])
    }

    /// `answer` with the environment variables `env` set (name, value).
    pub fn answer_with_env(
        &self,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(&str, &str)],
    ) -> Result<Answer, String> {
        self.answer_with_budget(args, cwd, env, COMMAND_FUEL)
    }

    pub fn answer_with_budget(
        &self,
        args: &[String],
        cwd: &std::path::Path,
        env: &[(&str, &str)],
        fuel: u64,
    ) -> Result<Answer, String> {
        use wasmtime::component::Val;
        use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
        let stdout = MemoryOutputPipe::new(MAX_STREAM_BYTES);
        let stderr = MemoryOutputPipe::new(MAX_STREAM_BYTES);
        let mut b = wasmtime_wasi::WasiCtxBuilder::new();
        b.args(args);
        if !env.iter().any(|(name, _)| *name == BUILD_UI_VARIABLE) {
            b.env(BUILD_UI_VARIABLE, PLAIN_BUILD_UI);
        }
        for (name, value) in env {
            b.env(name, value);
        }
        b.stdout(stdout.clone());
        b.stderr(stderr.clone());
        for (host, guest) in [(cwd.to_path_buf(), "."), (PathBuf::from("/"), "/")] {
            b.preopened_dir(host, guest, wasmtime_wasi::FsPerms::ReadWrite)
                .map_err(|e| format!("preopen: {e:?}"))?;
        }
        let mut store = wasmtime::Store::new(
            &self.engine,
            WasiHost {
                ctx: b.build(),
                table: Default::default(),
                limiter: Default::default(),
            },
        );
        store.limiter(|h| &mut h.limiter);
        store.set_fuel(fuel).unwrap();
        // The components `stub_uncomposed_imports` names are not composed
        // in: their imports trap.
        let mut linker = wasmtime::component::Linker::<WasiHost>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:?}"))?;
        super::stub_uncomposed_imports(&self.engine, &self.component, &mut linker)?;
        let instance = linker
            .instantiate(&mut store, &self.component)
            .map_err(|e| format!("instantiate: {e:?}"))?;
        let iface = instance
            .get_export_index(&mut store, None, super::ENTRY_INTERFACE)
            .ok_or("no entry interface")?;
        let main = instance
            .get_export_index(&mut store, Some(&iface), "main")
            .ok_or("no main export")?;
        let func = instance
            .get_func(&mut store, main)
            .ok_or("main is no function")?;
        let mut results = vec![Val::Bool(false)];
        func.call(&mut store, &[], &mut results)
            .map_err(|e| format!("trap: {e:?}"))?;
        drop(store);
        let code = match results.first() {
            Some(Val::U64(x)) => *x,
            other => return Err(format!("result {other:?}")),
        };
        Ok(Answer {
            code,
            stdout: stdout.contents().to_vec(),
            stderr: stderr.contents().to_vec(),
        })
    }
}
