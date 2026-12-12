use std::path::PathBuf;
use vesper_stage2_serial::{WasiHost, run_with_limit};

const USAGE: &str = "usage: vesper-stage2-serial [run] [--dir HOST::GUEST] [--env KEY=VALUE] [--argv0 NAME] [-W max-memory-size=BYTES] <module.wasm> [args...]";
const HOST_ERROR: i32 = 2;
const MEMORY_LIMIT: &str = "max-memory-size=";
const VERSION: &str = concat!(env!("CARGO_PKG_NAME"), " ", env!("CARGO_PKG_VERSION"));

fn main() {
    std::process::exit(execute().unwrap_or_else(|error| {
        eprintln!("vesper-stage2-serial: {error}");
        HOST_ERROR
    }));
}

fn execute() -> Result<i32, String> {
    let mut args = std::env::args().skip(1).peekable();
    if args.next_if(|arg| arg == "--version").is_some() {
        if args.next().is_some() {
            return Err(USAGE.to_owned());
        }
        println!("{VERSION}");
        return Ok(0);
    }
    args.next_if(|arg| arg == "run");
    let mut dirs = Vec::new();
    let mut env = Vec::new();
    let mut argv0 = None;
    let mut limit = None;
    let module = loop {
        let arg = args.next().ok_or(USAGE)?;
        match arg.as_str() {
            "--dir" => {
                let value = args.next().ok_or(USAGE)?;
                let (host, guest) = value
                    .split_once("::")
                    .or_else(|| value.split_once('='))
                    .ok_or(USAGE)?;
                dirs.push((PathBuf::from(host), guest.to_owned()));
            }
            "--env" => {
                let value = args.next().ok_or(USAGE)?;
                let (key, val) = value.split_once('=').ok_or(USAGE)?;
                env.push((key.to_owned(), val.to_owned()));
            }
            "--argv0" => argv0 = Some(args.next().ok_or(USAGE)?),
            "-W" => {
                let option = args.next().ok_or(USAGE)?;
                let bytes = option.strip_prefix(MEMORY_LIMIT).ok_or(USAGE)?;
                limit = Some(bytes.parse().map_err(|_| USAGE)?);
            }
            _ if arg.starts_with('-') => return Err(USAGE.to_owned()),
            _ => break arg,
        }
    };
    let bytes = std::fs::read(&module).map_err(|e| format!("{module}: {e}"))?;
    let mut argv = vec![argv0.unwrap_or(module)];
    argv.extend(args);
    run_with_limit(&bytes, WasiHost::new(argv, env, None, dirs), limit)
}
