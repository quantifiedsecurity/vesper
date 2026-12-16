//! A Wasmtime command host for `wasm32-wasip2` Vesper components that call
//! native libraries (#8174, part of #7767).
//!
//! It takes the flags of `wasmtime run` and `wasmtime compile` that the
//! Vesper gates pass (`--dir`, `--env`, `--argv0`, `--allow-precompiled`), so
//! a gate swaps one binary, and it provides `vesper:run/foreign@0.1.0`
//! (wit/run-foreign/run-foreign.wit) on top of WASI 0.2. The interface is a denial unless
//! the command line says `--allow-native-libraries`.
use std::{env, ffi::OsString, path::PathBuf, process};
use vesper_loom_sandbox::foreign::{EXCHANGE, ForeignHost, INTERFACE, NEXT};
use wasmtime::{
    Config, Engine, Store,
    component::{Component, Linker, ResourceTable},
};
use wasmtime_wasi::p2::bindings::sync::Command;
use wasmtime_wasi::{FsPerms, I32Exit, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

const VERSION: &str = concat!("vesper-wasi-host ", env!("CARGO_PKG_VERSION"));
const USAGE: &str = "usage: vesper-wasi-host run [--dir HOST::GUEST]... [--env KEY=VALUE]... [--argv0 NAME] [--allow-precompiled] [--allow-native-libraries] [--stub-receipt-kernel] COMPONENT [ARGUMENT]...\n       vesper-wasi-host compile COMPONENT -o OUTPUT\n       vesper-wasi-host --version";
/// Separates a directory's host path from its guest path.
const DIR_SEPARATOR: &str = "::";
/// What `wasmtime` exits with after a trap on Unix (128 + SIGABRT).
const TRAP_EXIT: i32 = 134;
/// What it exits with for any other failure.
const FAILURE_EXIT: i32 = 1;
const USAGE_EXIT: i32 = 2;
/// The receipt kernel interface `--stub-receipt-kernel` answers.
const RECEIPT_INTERFACE: &str = "vesper:certificate/kernel@0.1.0";

struct Host {
    ctx: WasiCtx,
    table: ResourceTable,
    foreign: ForeignHost,
}

impl WasiView for Host {
    fn ctx(&mut self) -> WasiCtxView<'_> {
        WasiCtxView {
            ctx: &mut self.ctx,
            table: &mut self.table,
        }
    }
}

fn main() {
    match run() {
        Ok(code) => process::exit(code),
        Err(error) => {
            eprintln!("Error: {error}");
            process::exit(FAILURE_EXIT);
        }
    }
}

fn utf8(value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_| "argument is not UTF-8".to_owned())
}

fn engine() -> Result<Engine, String> {
    Engine::new(&Config::new()).map_err(|error| format!("{error:#}"))
}

fn run() -> Result<i32, String> {
    let mut args = env::args_os().skip(1);
    match args.next().map(utf8).transpose()?.as_deref() {
        Some("--version") => {
            println!("{VERSION}");
            Ok(0)
        }
        Some("compile") => compile(args.map(utf8).collect::<Result<Vec<_>, _>>()?),
        Some("run") => run_component(args),
        _ => {
            eprintln!("{USAGE}");
            Ok(USAGE_EXIT)
        }
    }
}

fn compile(args: Vec<String>) -> Result<i32, String> {
    let [source, flag, output] = args.as_slice() else {
        return Err(USAGE.to_owned());
    };
    if flag != "-o" {
        return Err(USAGE.to_owned());
    }
    let bytes = std::fs::read(source).map_err(|error| format!("{source}: {error}"))?;
    let compiled = engine()?
        .precompile_component(&bytes)
        .map_err(|error| format!("{error:#}"))?;
    std::fs::write(output, compiled).map_err(|error| format!("{output}: {error}"))?;
    Ok(0)
}

fn run_component(mut args: impl Iterator<Item = OsString>) -> Result<i32, String> {
    let mut wasi = WasiCtxBuilder::new();
    wasi.inherit_stdin().inherit_stdout().inherit_stderr();
    let mut precompiled = false;
    let mut allowed = false;
    let mut stub_kernel = false;
    let mut mappings = Vec::new();
    let mut argv0 = None;
    let component = loop {
        let arg = args.next().ok_or(USAGE)?;
        let flag = utf8(arg.clone())?;
        match flag.as_str() {
            "--dir" => {
                let value = utf8(args.next().ok_or("--dir requires a value")?)?;
                let (host, guest) = value.split_once(DIR_SEPARATOR).unwrap_or((&value, &value));
                wasi.preopened_dir(host, guest, FsPerms::ReadWrite)
                    .map_err(|error| format!("{host}: {error}"))?;
                mappings.push((guest.to_owned(), host.to_owned()));
            }
            "--env" => {
                let value = utf8(args.next().ok_or("--env requires a value")?)?;
                let (key, value) = value.split_once('=').unwrap_or((&value, ""));
                wasi.env(key, value);
            }
            "--argv0" => argv0 = Some(utf8(args.next().ok_or("--argv0 requires a value")?)?),
            "--allow-precompiled" => precompiled = true,
            "--allow-native-libraries" => allowed = true,
            // A CLI built without its plugged receipt checker still imports
            // the kernel; this stub rejects every receipt.
            "--stub-receipt-kernel" => stub_kernel = true,
            other if other.starts_with('-') => return Err(format!("unknown option {other}")),
            _ => break PathBuf::from(arg),
        }
    };
    let mut guest_args = vec![argv0.unwrap_or_else(|| component.display().to_string())];
    for arg in args {
        guest_args.push(utf8(arg)?);
    }
    wasi.args(&guest_args);
    let engine = engine()?;
    let loaded = if precompiled {
        // SAFETY: the caller promises the file came from `compile` of this
        // build, as `wasmtime run --allow-precompiled` does.
        unsafe { Component::deserialize_file(&engine, &component) }
    } else {
        Component::from_file(&engine, &component)
    }
    .map_err(|error| format!("{error:#}"))?;
    let mut linker = Linker::<Host>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|error| format!("{error:#}"))?;
    let mut foreign = linker
        .instance(INTERFACE)
        .map_err(|error| format!("{error:#}"))?;
    foreign
        .func_wrap(
            EXCHANGE,
            |mut store: wasmtime::StoreContextMut<'_, Host>, (request,): (Vec<u8>,)| {
                Ok((store.data_mut().foreign.exchange_pending(&request),))
            },
        )
        .map_err(|error| format!("{error:#}"))?;
    foreign
        .func_wrap(
            NEXT,
            |mut store: wasmtime::StoreContextMut<'_, Host>, (): ()| {
                Ok((store.data_mut().foreign.next_word(),))
            },
        )
        .map_err(|error| format!("{error:#}"))?;
    if stub_kernel {
        linker
            .instance(RECEIPT_INTERFACE)
            .and_then(|mut instance| {
                instance.func_wrap(
                    "check",
                    |_: wasmtime::StoreContextMut<'_, Host>, _: (Vec<u8>, Vec<u8>, Vec<u8>)| {
                        Ok((false,))
                    },
                )
            })
            .map_err(|error| format!("{error:#}"))?;
    }
    let mut store = Store::new(
        &engine,
        Host {
            ctx: wasi.build(),
            table: ResourceTable::new(),
            foreign: ForeignHost::with_mappings(allowed, mappings),
        },
    );
    let result = Command::instantiate(&mut store, &loaded, &linker)
        .and_then(|command| command.wasi_cli_run().call_run(&mut store));
    match result {
        Ok(Ok(())) => Ok(0),
        Ok(Err(())) => Ok(FAILURE_EXIT),
        Err(error) => match error.downcast_ref::<I32Exit>() {
            Some(exit) => Ok(exit.0),
            None => {
                eprintln!("Error: {error:?}");
                Ok(TRAP_EXIT)
            }
        },
    }
}
