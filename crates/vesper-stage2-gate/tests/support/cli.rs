//! Runs a Stage 2-built command line program in process, as a shell would:
//! its arguments, a working directory, and its exit status (`main`'s
//! result) with what it printed on stdout and stderr.
use super::{PreparedComponent, WasiHost};
use std::path::PathBuf;

/// The most a run may print on each stream.
const MAX_STREAM_BYTES: usize = 64 * 1024 * 1024;
/// Wasmtime fuel of one command.
const COMMAND_FUEL: u64 = 20_000_000_000;

/// What one run of the program answered.
#[derive(Debug, PartialEq, Eq)]
pub struct Answer {
    pub code: u64,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

/// The import of the Cranelift component that `build` calls.
const CRANELIFT_IMPORT: &str = "vesper:cranelift/";

/// Defines every function of the component's Cranelift import as a trap.
fn stub_cranelift(
    engine: &wasmtime::Engine,
    component: &wasmtime::component::Component,
    linker: &mut wasmtime::component::Linker<WasiHost>,
) -> Result<(), String> {
    use wasmtime::component::types::ComponentItem;
    let ty = component.component_type();
    for (name, item) in ty.imports(engine) {
        let ComponentItem::ComponentInstance(instance) = item.ty else {
            continue;
        };
        if !name.starts_with(CRANELIFT_IMPORT) {
            continue;
        }
        let mut scope = linker.instance(name).map_err(|e| format!("{e:?}"))?;
        for (export, export_item) in instance.exports(engine) {
            if let ComponentItem::ComponentFunc(_) = export_item.ty {
                let what = format!("{name}#{export} is not composed in");
                scope
                    .func_new(export, move |_, _, _, _| {
                        Err(wasmtime::Error::msg(what.clone()))
                    })
                    .map_err(|e| format!("{e:?}"))?;
            }
        }
    }
    Ok(())
}

impl PreparedComponent {
    /// Runs `main` with `args` (the program name first), `cwd` preopened as
    /// `.` and `/` preopened as itself, so relative and absolute paths both
    /// resolve as they do for a native process.
    pub fn answer(&self, args: &[String], cwd: &std::path::Path) -> Result<Answer, String> {
        use wasmtime::component::Val;
        use wasmtime_wasi::p2::pipe::MemoryOutputPipe;
        let stdout = MemoryOutputPipe::new(MAX_STREAM_BYTES);
        let stderr = MemoryOutputPipe::new(MAX_STREAM_BYTES);
        let mut b = wasmtime_wasi::WasiCtxBuilder::new();
        b.args(args);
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
        store.set_fuel(COMMAND_FUEL).unwrap();
        // The Cranelift component (`vesper:cranelift/vcl`, which only
        // `build` reaches) is not composed in: its imports trap.
        let mut linker = wasmtime::component::Linker::<WasiHost>::new(&self.engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|e| format!("{e:?}"))?;
        stub_cranelift(&self.engine, &self.component, &mut linker)?;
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
