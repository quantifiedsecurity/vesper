//! `vesper-stage2-runner [options] <module.wasm> [args...]`: runs a Stage 2
//! core module (or the first core module of a component) with shared
//! memories and WASI threads.
//!
//! Options: `--dir HOST=GUEST` (repeatable), `--env KEY=VALUE`,
//! `--max-threads N`, `--entry EXPORT`, `--memory-reservation BYTES`,
//! `--no-epoch-interrupts` (no epoch checks: about 20% faster for a threaded
//! module, but a trap no longer stops the threads still running),
//! `--report` (print peak RSS and time to stderr).
use std::path::PathBuf;
use vesper_stage2_runner::{RunOptions, component::first_core_module, run};

const USAGE: &str = "usage: vesper-stage2-runner [--dir HOST=GUEST] [--env K=V] [--max-threads N] [--entry EXPORT] [--memory-reservation BYTES] [--no-epoch-interrupts] [--report] <module.wasm> [args...]";

fn main() {
    std::process::exit(match real_main() {
        Ok(code) => code,
        Err(e) => {
            eprintln!("vesper-stage2-runner: {e}");
            2
        }
    });
}

fn real_main() -> Result<i32, String> {
    let mut opts = RunOptions::default();
    let mut report = false;
    let mut it = std::env::args().skip(1);
    let mut module: Option<String> = None;
    while let Some(a) = it.next() {
        match a.as_str() {
            "--dir" => {
                let v = it.next().ok_or(USAGE)?;
                let (h, g) = v.split_once('=').ok_or("--dir wants HOST=GUEST")?;
                opts.dirs.push((PathBuf::from(h), g.to_string()));
            }
            "--env" => {
                let v = it.next().ok_or(USAGE)?;
                let (k, val) = v.split_once('=').ok_or("--env wants KEY=VALUE")?;
                opts.env.push((k.to_string(), val.to_string()));
            }
            "--max-threads" => {
                opts.max_threads = it
                    .next()
                    .ok_or(USAGE)?
                    .parse()
                    .map_err(|e| format!("{e}"))?
            }
            "--entry" => opts.entry = it.next().ok_or(USAGE)?,
            "--memory-reservation" => {
                opts.memory_reservation = Some(
                    it.next()
                        .ok_or(USAGE)?
                        .parse()
                        .map_err(|e| format!("{e}"))?,
                )
            }
            "--no-epoch-interrupts" => opts.epoch_interrupts = false,
            "--report" => report = true,
            _ if module.is_none() => {
                module = Some(a);
                opts.args.push(module.clone().unwrap());
                opts.args.extend(it.by_ref());
            }
            _ => return Err(USAGE.to_string()),
        }
    }
    let path = module.ok_or(USAGE)?;
    let bytes = std::fs::read(&path).map_err(|e| format!("{path}: {e}"))?;
    let core = first_core_module(&bytes).ok_or("no core module in the input")?;
    let r = run(core, &opts)?;
    if report {
        eprintln!(
            "vesper-stage2-runner: exit {} threads {} peak_rss_kib {} elapsed_ms {}",
            r.exit,
            r.threads_started,
            r.peak_rss_kib,
            r.elapsed.as_millis()
        );
    }
    Ok(r.exit as i32)
}
