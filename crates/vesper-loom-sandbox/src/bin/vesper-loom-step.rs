//! Runs one build-script step component in the Loom sandbox.
//!
//! ```text
//! vesper-loom-step --component FILE --entry NAME --out DIR \
//!     [--input GUEST=HOST]... [--fuel N] [--max-output-bytes N] [-- ARG...]
//! ```
//!
//! The step runs with the declared inputs read-only and a fresh output
//! directory. Its files are published to `--out` only when the guest
//! succeeds, so a rejected request leaves nothing behind. There is no
//! derivation cache here: every run executes the step.
use std::path::{Path, PathBuf};
use std::{env, fs, process};

use vesper_loom_sandbox::{Invocation, SandboxHost, StepConfig, StepKind};

/// Separates the tool's flags from the step's own arguments.
const ARGS_SEPARATOR: &str = "--";
const COMPONENT_FLAG: &str = "--component";
const ENTRY_FLAG: &str = "--entry";
const OUT_FLAG: &str = "--out";
const INPUT_FLAG: &str = "--input";
const FUEL_FLAG: &str = "--fuel";
const MAX_OUTPUT_BYTES_FLAG: &str = "--max-output-bytes";
/// Joins a guest path to its host directory in an `--input` value.
const INPUT_SEPARATOR: char = '=';
/// Suffix of the scratch directory the step writes into.
const STAGING_SUFFIX: &str = ".staging";
/// Printed before the guest's error diagnostics.
const GUEST_FAILED: &str = "GuestFailed";
/// Exit status of a step that failed or could not run.
const EXIT_FAILED: i32 = 1;
/// Exit status of a malformed command line.
const EXIT_USAGE: i32 = 2;
const USAGE: &str = "usage: vesper-loom-step --component FILE --entry NAME --out DIR \
[--input GUEST=HOST]... [--fuel N] [--max-output-bytes N] [-- ARG...]";

struct Request {
    component: PathBuf,
    entry: String,
    out: PathBuf,
    inputs: Vec<(String, PathBuf)>,
    fuel: Option<u64>,
    max_output_bytes: Option<u64>,
    args: Vec<String>,
}

fn value(args: &mut impl Iterator<Item = String>, flag: &str) -> Result<String, String> {
    args.next().ok_or_else(|| format!("{flag} needs a value"))
}

fn number(text: String, flag: &str) -> Result<u64, String> {
    text.parse()
        .map_err(|_| format!("{flag} needs a number, found `{text}`"))
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Request, String> {
    let mut component = None;
    let mut entry = None;
    let mut out = None;
    let mut request = Request {
        component: PathBuf::new(),
        entry: String::new(),
        out: PathBuf::new(),
        inputs: Vec::new(),
        fuel: None,
        max_output_bytes: None,
        args: Vec::new(),
    };
    while let Some(flag) = args.next() {
        match flag.as_str() {
            COMPONENT_FLAG => component = Some(PathBuf::from(value(&mut args, &flag)?)),
            ENTRY_FLAG => entry = Some(value(&mut args, &flag)?),
            OUT_FLAG => out = Some(PathBuf::from(value(&mut args, &flag)?)),
            INPUT_FLAG => {
                let text = value(&mut args, &flag)?;
                let (guest, host) = text
                    .split_once(INPUT_SEPARATOR)
                    .ok_or_else(|| format!("{INPUT_FLAG} needs GUEST=HOST, found `{text}`"))?;
                request
                    .inputs
                    .push((guest.to_string(), PathBuf::from(host)));
            }
            FUEL_FLAG => request.fuel = Some(number(value(&mut args, &flag)?, &flag)?),
            MAX_OUTPUT_BYTES_FLAG => {
                request.max_output_bytes = Some(number(value(&mut args, &flag)?, &flag)?)
            }
            ARGS_SEPARATOR => {
                request.args = args.by_ref().collect();
            }
            _ => return Err(format!("unknown argument `{flag}`\n{USAGE}")),
        }
    }
    request.component = component.ok_or(USAGE)?;
    request.entry = entry.ok_or(USAGE)?;
    request.out = out.ok_or(USAGE)?;
    Ok(request)
}

fn staging(out: &Path) -> PathBuf {
    let mut name = out.as_os_str().to_owned();
    name.push(STAGING_SUFFIX);
    PathBuf::from(name)
}

fn run(request: &Request) -> Result<(), String> {
    let bytes = fs::read(&request.component)
        .map_err(|e| format!("{}: {e}", request.component.display()))?;
    let host = SandboxHost::new().map_err(|e| format!("{e:?}"))?;
    let step = host.compile(&bytes).map_err(|e| format!("{e:?}"))?;
    let scratch = staging(&request.out);
    for path in [&request.out, &scratch] {
        if path.exists() {
            return Err(format!("{} already exists", path.display()));
        }
    }
    fs::create_dir_all(&scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    let mut config = StepConfig::new(&scratch);
    for (guest, host_path) in &request.inputs {
        config = config.input(host_path, guest.clone());
    }
    if let Some(fuel) = request.fuel {
        config.limits.fuel = fuel;
    }
    if let Some(bytes) = request.max_output_bytes {
        config.limits.max_output_bytes = bytes;
    }
    let invocation = Invocation::new(StepKind::BuildScript, request.entry.clone())
        .with_args(request.args.iter().cloned());
    let result = host.run(&step, &config, &invocation);
    let outcome = match result {
        Ok(report) => match report.result {
            Ok(_) => Ok(()),
            Err(diagnostics) => {
                let messages: Vec<_> = diagnostics.iter().map(|d| d.message.as_str()).collect();
                Err(format!("{GUEST_FAILED}: {}", messages.join("; ")))
            }
        },
        Err(error) => Err(format!("{error:?}")),
    };
    match outcome {
        Ok(()) => fs::rename(&scratch, &request.out)
            .map_err(|e| format!("{}: {e}", request.out.display())),
        Err(message) => {
            let _ = fs::remove_dir_all(&scratch);
            Err(message)
        }
    }
}

fn main() {
    let request = match parse(env::args().skip(1)) {
        Ok(request) => request,
        Err(message) => {
            eprintln!("vesper-loom-step: {message}");
            process::exit(EXIT_USAGE);
        }
    };
    if let Err(message) = run(&request) {
        eprintln!("vesper-loom-step: {message}");
        process::exit(EXIT_FAILED);
    }
}
