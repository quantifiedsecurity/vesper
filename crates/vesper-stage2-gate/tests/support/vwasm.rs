//! The bootstrap seed's C wasm runner (`bootstrap/seed/runner/vwasm.c`,
//! frozen) driven from the gate: built from source with the host C
//! compiler, as a seed user builds it, and run on Stage 2's components
//! (moved from the root package's tests/stage2_seed_runner.rs, #2861).
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::process::Command;

/// The runner's source.
pub const RUNNER_SOURCE: &str = "bootstrap/seed/runner/vwasm.c";

/// The core export of `main` in the entry interface, as wit-component
/// names it.
pub fn entry_export() -> String {
    format!("{}#main", crate::support::ENTRY_INTERFACE)
}

/// Build the runner with the host C compiler (`$CC`, else `cc`; MSVC's
/// `cl.exe` on Windows).
pub fn build_runner(dir: &Path) -> PathBuf {
    let src = crate::support::repo().join(RUNNER_SOURCE);
    let exe = dir.join(if cfg!(windows) { "vwasm.exe" } else { "vwasm" });
    let status = if cfg!(windows) && std::env::var_os("CC").is_none() {
        let target = if cfg!(target_arch = "aarch64") {
            "aarch64-pc-windows-msvc"
        } else {
            "x86_64-pc-windows-msvc"
        };
        let mut cmd = find_cl(target);
        cmd.arg("/nologo")
            .arg("/O2")
            .arg("/std:c11")
            .arg(format!("/Fo{}\\", dir.display()))
            .arg(format!("/Fe{}", exe.display()))
            .arg(&src)
            .status()
    } else {
        let cc = std::env::var("CC").unwrap_or_else(|_| "cc".into());
        Command::new(cc)
            .args(["-std=c11", "-O2", "-o"])
            .arg(&exe)
            .arg(&src)
            .arg("-lm")
            .status()
    };
    let status = status.unwrap_or_else(|e| panic!("run the C compiler for {RUNNER_SOURCE}: {e}"));
    assert!(status.success(), "building vwasm failed: {status}");
    exe
}

#[cfg(windows)]
fn find_cl(target: &str) -> Command {
    find_msvc_tools::find_tool(target, "cl.exe")
        .expect("cl.exe (Visual Studio C compiler)")
        .to_command()
}
#[cfg(not(windows))]
fn find_cl(_: &str) -> Command {
    unreachable!("cl.exe is only looked up on Windows")
}

/// How one call ended.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Trap,
    Ok {
        /// The flat results, as bit patterns.
        results: Vec<u64>,
        /// Linear memory pages after the call.
        pages: u64,
        /// [`fnv`] of the whole linear memory after the call.
        memory: u64,
        stdout: Vec<u8>,
    },
}

/// The bytes of one wasm page.
const WASM_PAGE: usize = 65536;

/// FNV-1a 64 offset basis and prime.
const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

/// FNV-1a 64, the digest vwasm's `--report` prints for memory.
pub fn fnv(bytes: &[u8]) -> u64 {
    let mut h = FNV_OFFSET;
    for b in bytes {
        h = (h ^ u64::from(*b)).wrapping_mul(FNV_PRIME);
    }
    h
}

/// The component section id of a core module.
const CORE_MODULE_SECTION: u8 = 1;
/// The component preamble (magic and layer/version).
const PREAMBLE_BYTES: usize = 8;

/// The first core module of a component, which wit-component places first
/// and vwasm runs.
pub fn first_core_module(component: &[u8]) -> Option<&[u8]> {
    let mut at = PREAMBLE_BYTES;
    while at < component.len() {
        let id = component[at];
        at += 1;
        let (size, used) = leb_u32(&component[at..])?;
        at += used;
        let end = at.checked_add(size as usize)?;
        if end > component.len() {
            return None;
        }
        if id == CORE_MODULE_SECTION {
            return Some(&component[at..end]);
        }
        at = end;
    }
    None
}

/// An unsigned LEB128 `u32` and its length in bytes.
fn leb_u32(bytes: &[u8]) -> Option<(u32, usize)> {
    const LEB_BITS: u32 = 7;
    const LEB_MORE: u8 = 0x80;
    const LEB_VALUE: u8 = 0x7f;
    const MAX_BYTES: usize = 5;
    let mut value = 0u32;
    for (i, b) in bytes.iter().take(MAX_BYTES).enumerate() {
        value |= u32::from(b & LEB_VALUE) << (LEB_BITS * i as u32);
        if b & LEB_MORE == 0 {
            return Some((value, i + 1));
        }
    }
    None
}

/// The WASI imports [`wasmtime_run`] serves: a program importing anything
/// else is not compared.
pub const SERVED_IMPORTS: &[(&str, &str)] = &[
    ("wasi:cli/stdout@0.2.0", "get-stdout"),
    (
        "wasi:io/streams@0.2.0",
        "[method]output-stream.blocking-write-and-flush",
    ),
    ("wasi:io/streams@0.2.0", "[resource-drop]output-stream"),
];

/// Whether every import of `core` is one [`wasmtime_run`] serves.
pub fn imports_served(engine: &wasmtime::Engine, core: &[u8]) -> bool {
    let Ok(module) = wasmtime::Module::new(engine, core) else {
        return false;
    };
    module.imports().all(|i| {
        SERVED_IMPORTS
            .iter()
            .any(|(m, n)| *m == i.module() && *n == i.name())
    })
}

/// A Wasmtime engine for core modules, with fuel and tail calls.
pub fn core_engine() -> wasmtime::Engine {
    let mut config = wasmtime::Config::new();
    config.consume_fuel(true);
    config.wasm_tail_call(true);
    wasmtime::Engine::new(&config).expect("core engine")
}

/// The stream result record `blocking-write-and-flush` stores (an `ok`
/// result with padding).
const STREAM_RESULT_BYTES: usize = 12;

/// Run `export` of `core` in Wasmtime's core-module API with the WASI
/// imports of [`SERVED_IMPORTS`]; `None` when it runs out of `fuel`.
pub fn wasmtime_run(
    engine: &wasmtime::Engine,
    core: &[u8],
    export: &str,
    fuel: u64,
) -> Option<Outcome> {
    use wasmtime::{Caller, Linker, Module, Store, Val};
    let module = Module::new(engine, core).expect("core module");
    let mut linker = Linker::<Vec<u8>>::new(engine);
    linker
        .func_wrap(SERVED_IMPORTS[0].0, SERVED_IMPORTS[0].1, || 1i32)
        .unwrap();
    linker
        .func_wrap(
            SERVED_IMPORTS[1].0,
            SERVED_IMPORTS[1].1,
            |mut c: Caller<'_, Vec<u8>>, _this: i32, ptr: i32, len: i32, ret: i32| {
                let mem = c.get_export("memory").unwrap().into_memory().unwrap();
                let mut buf = vec![0; len as u32 as usize];
                mem.read(&c, ptr as u32 as usize, &mut buf).unwrap();
                c.data_mut().extend_from_slice(&buf);
                mem.write(&mut c, ret as u32 as usize, &[0; STREAM_RESULT_BYTES])
                    .unwrap();
            },
        )
        .unwrap();
    linker
        .func_wrap(SERVED_IMPORTS[2].0, SERVED_IMPORTS[2].1, |_: i32| {})
        .unwrap();
    let mut store = Store::new(engine, Vec::new());
    store.set_fuel(fuel).unwrap();
    let instance = linker.instantiate(&mut store, &module).ok()?;
    let func = instance.get_func(&mut store, export).expect("entry export");
    let ty = func.ty(&store);
    let mut results: Vec<Val> = ty.results().map(|_| Val::I32(0)).collect();
    if let Err(e) = func.call(&mut store, &[], &mut results) {
        if matches!(
            e.downcast_ref::<wasmtime::Trap>(),
            Some(wasmtime::Trap::OutOfFuel)
        ) {
            return None;
        }
        return Some(Outcome::Trap);
    }
    let mem = instance.get_memory(&mut store, "memory").unwrap();
    let data = mem.data(&store);
    let results = results
        .iter()
        .map(|v| match v {
            Val::I32(x) => u64::from(*x as u32),
            Val::I64(x) => *x as u64,
            Val::F32(x) => u64::from(*x),
            Val::F64(x) => *x,
            other => panic!("unexpected result {other:?}"),
        })
        .collect();
    Some(Outcome::Ok {
        results,
        pages: (data.len() / WASM_PAGE) as u64,
        memory: fnv(data),
        stdout: store.into_data(),
    })
}

/// Run `export` of `wasm` (a module or a component) in vwasm, through its
/// `--report` file.
pub fn vwasm_run(runner: &Path, dir: &Path, wasm: &[u8], export: &str, tag: usize) -> Outcome {
    let module = dir.join(format!("case{tag}.wasm"));
    let report = dir.join(format!("case{tag}.report"));
    std::fs::write(&module, wasm).unwrap();
    let _ = std::fs::remove_file(&report);
    let out = Command::new(runner)
        .arg("--invoke")
        .arg(export)
        .arg("--report")
        .arg(&report)
        .arg(&module)
        .output()
        .unwrap();
    let text = std::fs::read_to_string(&report).unwrap_or_else(|_| {
        panic!(
            "vwasm wrote no report (status {}): {}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let mut lines = text.lines();
    match lines.next() {
        Some("trap") => Outcome::Trap,
        Some("ok") => {
            let mut results = vec![];
            let mut pages = 0;
            let mut memory = 0;
            for l in lines {
                if let Some(rest) = l.strip_prefix("memory ") {
                    let (p, h) = rest.split_once(' ').unwrap();
                    pages = p.parse().unwrap();
                    memory = u64::from_str_radix(h, 16).unwrap();
                } else {
                    results.push(u64::from_str_radix(l, 16).unwrap());
                }
            }
            Outcome::Ok {
                results,
                pages,
                memory,
                stdout: out.stdout,
            }
        }
        other => panic!("bad vwasm report {other:?}: {text}"),
    }
}
