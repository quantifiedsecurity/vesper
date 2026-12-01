//! Wasmtime command host for the compiler's single-file scripting CLI.
use std::{env, ffi::OsString, path::PathBuf, process};
use wasmtime::{
    Config, Engine, Store, StoreLimits, StoreLimitsBuilder,
    component::{Component, Linker, ResourceTable, Val},
};
use wasmtime_wasi::{FsPerms, WasiCtx, WasiCtxBuilder, WasiCtxView, WasiView};

const ENTRY_INTERFACE: &str = "vesper:program/entry@0.1.0";
const MAX_MEMORY_BYTES: usize = 64 * 1024 * 1024;
const MAX_TABLE_ELEMENTS: usize = 100_000;
const MAX_INSTANCES: usize = 16;
/// Separates sandbox flags from the script's own arguments.
const ARGS_SEPARATOR: &str = "--";
const ALLOW_READ_FLAG: &str = "--allow-read";
const ALLOW_WRITE_FLAG: &str = "--allow-write";
const ALLOW_ENV_FLAG: &str = "--allow-env";
/// Function exported by [`ENTRY_INTERFACE`] that runs the script.
const ENTRY_MAIN_EXPORT: &str = "main";

struct Host {
    ctx: WasiCtx,
    table: ResourceTable,
    limits: StoreLimits,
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
            eprintln!("vesper: script sandbox: {error}");
            process::exit(1);
        }
    }
}

fn utf8(value: OsString) -> Result<String, String> {
    value
        .into_string()
        .map_err(|_| "WASI argument or environment value is not UTF-8".into())
}

fn run() -> Result<i32, String> {
    let mut args = env::args_os().skip(1);
    let component = PathBuf::from(args.next().ok_or("missing component")?);
    let fuel = utf8(args.next().ok_or("missing fuel budget")?)?
        .parse()
        .map_err(|_| "invalid fuel budget")?;
    let mut wasi = WasiCtxBuilder::new();
    wasi.inherit_stdout()
        .inherit_stderr()
        .allow_tcp(false)
        .allow_udp(false)
        .allow_ip_name_lookup(false);
    let mut mounts = std::collections::BTreeMap::new();
    loop {
        let flag = args.next().ok_or("missing -- before script arguments")?;
        if flag == ARGS_SEPARATOR {
            break;
        }
        let value = args
            .next()
            .ok_or_else(|| format!("{} requires a value", flag.to_string_lossy()))?;
        match flag.to_str() {
            Some(ALLOW_READ_FLAG | ALLOW_WRITE_FLAG) => {
                let host_path = PathBuf::from(value);
                let guest = host_path
                    .to_str()
                    .ok_or("WASI preopen path is not UTF-8")?
                    .to_owned();
                let write = mounts.entry(guest).or_insert(false);
                *write |= flag == ALLOW_WRITE_FLAG;
            }
            Some(ALLOW_ENV_FLAG) => {
                let key = utf8(value)?;
                if key.is_empty() || key.contains(['=', '\0']) {
                    return Err("invalid environment name".into());
                }
                if let Some(value) = env::var_os(&key) {
                    wasi.env(key, utf8(value)?);
                }
            }
            _ => return Err(format!("unknown sandbox flag {}", flag.to_string_lossy())),
        }
    }
    let args = args.map(utf8).collect::<Result<Vec<_>, _>>()?;
    wasi.args(&args);
    for (path, write) in mounts {
        let perms = if write {
            FsPerms::ReadWrite
        } else {
            FsPerms::ReadOnly
        };
        wasi.preopened_dir(&path, &path, perms)
            .map_err(|error| format!("{path}: {error}"))?;
    }
    let mut config = Config::new();
    config.consume_fuel(true);
    let engine = Engine::new(&config).map_err(|error| error.to_string())?;
    let component = Component::from_file(&engine, &component).map_err(|error| error.to_string())?;
    let mut linker = Linker::<Host>::new(&engine);
    wasmtime_wasi::p2::add_to_linker_sync(&mut linker).map_err(|error| error.to_string())?;
    let mut store = Store::new(
        &engine,
        Host {
            ctx: wasi.build(),
            table: ResourceTable::new(),
            limits: StoreLimitsBuilder::new()
                .memory_size(MAX_MEMORY_BYTES)
                .table_elements(MAX_TABLE_ELEMENTS)
                .instances(MAX_INSTANCES)
                .build(),
        },
    );
    store.limiter(|host| &mut host.limits);
    store.set_fuel(fuel).map_err(|error| error.to_string())?;
    let instance = linker
        .instantiate(&mut store, &component)
        .map_err(|error| format!("{error:#}"))?;
    let interface = instance
        .get_export_index(&mut store, None, ENTRY_INTERFACE)
        .ok_or("missing Vesper entry interface")?;
    let func = instance
        .get_export_index(&mut store, Some(&interface), ENTRY_MAIN_EXPORT)
        .and_then(|main| instance.get_func(&mut store, main))
        .ok_or("missing script main export")?;
    let mut results = vec![Val::Bool(false); func.ty(&store).results().len()];
    func.call(&mut store, &[], &mut results)
        .map_err(|error| format!("{error:#}"))?;
    match results.as_slice() {
        [] => Ok(0),
        [Val::S8(n)] => Ok(i32::from(*n)),
        [Val::U8(n)] => Ok(i32::from(*n)),
        [Val::S16(n)] => Ok(i32::from(*n)),
        [Val::U16(n)] => Ok(i32::from(*n)),
        [Val::S32(n)] => Ok(*n),
        [Val::U32(n)] => Ok(*n as i32),
        [Val::S64(n)] => Ok(*n as i32),
        [Val::U64(n)] => Ok(*n as i32),
        _ => Err("invalid script exit value".into()),
    }
}
