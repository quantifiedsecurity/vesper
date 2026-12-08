//! A linker that records what it is asked to link, for tests that compare a
//! build for another target (one the host's `cc` cannot link) with the
//! Rust-free `vesper`'s.
//!
//! `vesper build --linker vesper-link-record` runs it twice over: once per
//! package object to compile (`-c <file> -o <object>`) and once for the link
//! (`<object> <package objects> -o <exe> <libraries>`). Each run writes the
//! file `-o` names, empty, so the caller finds its output, and records the
//! run under the directory named by `RECORD_DIR_ENV`:
//!
//! * a compile appends its arguments, one line, to `COMPILES_FILE`;
//! * the link copies its first argument (the Rust compiler's object) to
//!   `LINK_OBJECT_FILE` and writes its arguments, one per line, to
//!   `LINK_ARGS_FILE`.

use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::ExitCode,
};
use vesper_port_harness::stage2::link_record::{
    ARGUMENT_SEPARATOR, COMPILE_FLAG, COMPILES_FILE, LINK_ARGS_FILE, LINK_OBJECT_FILE, OUTPUT_FLAG,
    RECORD_DIR_ENV,
};

fn main() -> ExitCode {
    match record() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("vesper-link-record: {error}");
            ExitCode::FAILURE
        }
    }
}

fn record() -> Result<(), String> {
    let dir = PathBuf::from(env::var_os(RECORD_DIR_ENV).ok_or(format!("{RECORD_DIR_ENV} unset"))?);
    let args: Vec<String> = env::args().skip(1).collect();
    let output = args
        .iter()
        .position(|a| a == OUTPUT_FLAG)
        .and_then(|at| args.get(at + 1))
        .ok_or("no -o")?;
    fs::write(output, []).map_err(|e| format!("{output}: {e}"))?;
    if args.iter().any(|a| a == COMPILE_FLAG) {
        let mut file = fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(dir.join(COMPILES_FILE))
            .map_err(|e| e.to_string())?;
        writeln!(file, "{}", args.join(ARGUMENT_SEPARATOR)).map_err(|e| e.to_string())?;
        return Ok(());
    }
    let object = args.first().ok_or("no object")?;
    fs::copy(Path::new(object), dir.join(LINK_OBJECT_FILE))
        .map_err(|e| format!("{object}: {e}"))?;
    fs::write(dir.join(LINK_ARGS_FILE), args.join("\n")).map_err(|e| e.to_string())
}
