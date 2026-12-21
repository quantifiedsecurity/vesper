//! `vesper-stage2-runner [options] <module.wasm> [args...]`: runs a Stage 2
//! core module (or the first core module of a component) with shared
//! memories and WASI threads.
//!
//! Options: `--dir HOST=GUEST` (repeatable), `--env KEY=VALUE`,
//! `--max-threads N`, `--entry EXPORT`, `--memory-reservation BYTES`,
//! `--no-epoch-interrupts` (no epoch checks: about 20% faster for a threaded
//! module, but a trap no longer stops the threads still running),
//! `--cache` (use Wasmtime's local compilation cache),
//! `--huge-pages` (ask Linux for transparent huge pages on the shared heap),
//! `--report` (print peak RSS and time to stderr), `--sample-ms N`
//! (print cumulative execution wall time, CPU time and current RSS).
//! `--rebuild HOST_MODULE GUEST_OUTPUT` checks a compiler self-build against
//! its input, then runs it again without repeating Wasmtime compilation.
//! `--next-stage HOST_MODULE GUEST_OUTPUT` also accepts changed compiler
//! sources. When the bytes differ it compiles and runs the new module.
use std::path::PathBuf;
use std::time::Duration;
use vesper_stage2_runner::{RunOptions, component::first_core_module, threads::PreparedRun};

const USAGE: &str = "usage: vesper-stage2-runner [--dir HOST=GUEST] [--env K=V] [--max-threads N] [--entry EXPORT] [--memory-reservation BYTES] [--no-epoch-interrupts] [--cache] [--huge-pages] [--report] [--sample-ms N] [--rebuild|--next-stage HOST_MODULE GUEST_OUTPUT] <module.wasm> [args...]";

const REBUILD: &str = "--rebuild";
const NEXT_STAGE: &str = "--next-stage";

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
    let mut rebuild = None;
    let mut interval = Duration::MAX;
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
            "--cache" => match wasmtime::Cache::from_file(None) {
                Ok(cache) => opts.cache = Some(cache),
                Err(error) => eprintln!("vesper-stage2-runner: cache unavailable: {error}"),
            },
            "--huge-pages" => opts.huge_pages = true,
            "--report" => report = true,
            REBUILD | NEXT_STAGE if rebuild.is_none() => {
                rebuild = Some((a, it.next().ok_or(USAGE)?, it.next().ok_or(USAGE)?));
            }
            REBUILD | NEXT_STAGE => return Err(USAGE.to_string()),
            "--sample-ms" => {
                let ms = it.next().ok_or(USAGE)?.parse().map_err(|_| USAGE)?;
                if ms == 0 {
                    return Err(USAGE.to_string());
                }
                interval = Duration::from_millis(ms);
            }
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
    let next = if let Some((mode, host_module, guest_output)) = rebuild {
        let [_, package, _, entry] = opts.args.as_slice() else {
            return Err(format!(
                "{mode} needs PACKAGE OUTPUT ENTRY after the module"
            ));
        };
        Some((
            mode,
            vec![host_module, package.clone(), guest_output, entry.clone()],
        ))
    } else {
        None
    };
    let mut prepared = PreparedRun::new(core, opts.clone())?;
    let first = execute(&mut prepared, interval, report)?;
    let Some((mode, args)) = next else {
        return Ok(first);
    };
    if first != 0 {
        return Ok(first);
    }
    // Reuse only executable code. Compare the entire file, including any
    // component wrapper, before starting a second run with fresh guest state.
    let rebuilt = std::fs::read(&args[0]).map_err(|e| format!("{}: {e}", args[0]))?;
    if bytes == rebuilt {
        prepared.set_args(args);
    } else if mode == NEXT_STAGE {
        drop(prepared);
        let core = first_core_module(&rebuilt).ok_or("no core module in the rebuilt compiler")?;
        opts.args = args;
        prepared = PreparedRun::new(core, opts)?;
    } else {
        return Err(format!(
            "fixed-point mismatch between {path} and {}",
            args[0]
        ));
    }
    execute(&mut prepared, interval, report)
}

fn execute(prepared: &mut PreparedRun, interval: Duration, report: bool) -> Result<i32, String> {
    let r = prepared.run_sampled(interval, |wall, cpu, rss| {
        eprintln!(
            "vesper-stage2-runner: sample elapsed_ms {} cpu_ms {} rss_kib {rss}",
            wall.as_millis(),
            cpu.as_millis()
        );
    })?;
    if report {
        eprintln!(
            "vesper-stage2-runner: exit {} threads {} peak_rss_kib {} elapsed_ms {} compile_ms {} execution_cpu_ms {} compile_cpu_ms {}",
            r.exit,
            r.threads_started,
            r.peak_rss_kib,
            r.elapsed.as_millis(),
            r.compile_elapsed.as_millis(),
            r.execution_cpu.as_millis(),
            r.compile_cpu.as_millis()
        );
    }
    Ok(r.exit as i32)
}
