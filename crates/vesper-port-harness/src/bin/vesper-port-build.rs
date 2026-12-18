//! `vesper-port-build`: one port's `vesper build --lib`, by the Stage 2
//! port builder first and the Rust compiler where it declines
//! (bootstrap switch slice 3, lane E, #2666). tools/bazel/vesper_port.bzl
//! runs it under `--config=stage2-ports`; build scripts get the same from
//! [`vesper_port_harness::stage2::BUILDER_ENV`].
//!
//! ```text
//! vesper-port-build --builder <wasm> --wasmtime <cli> [--vesper <compiler>]
//!     --library <name> [--target <triple>] --input <package or .ves>
//!     --object <out> --interface <out> --binding <out>
//!     [--rust-types <path>]
//! ```
//!
//! Bazel supplies `--precompiled-builder` instead of `--builder` when it
//! has already compiled the component with the same pinned Wasmtime CLI.
//!
//! The Bazel Stage 2 build and shipping actions (`--stage2-build`,
//! `--stage2-build-precompiled`, `--stage2-exe`) are packages/vesper-stage2-driver
//! now (#7783); CI runs the exe builder with `.aspect/lib/stage2_exe_builder.axl`.
//!
//! Without `--target` the Rust compiler builds the port for the host,
//! except during SH7 qualification, which requires the raw builder.
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use vesper_port_harness::stage2;
use vesper_port_harness::stage2::backend::{BACKEND_ENV, Backend};

/// The scratch directory beside the object, for the status file.
const SCRATCH_SUFFIX: &str = "stage2";
const PRECOMPILED_BUILDER: &str = "--precompiled-builder";
#[derive(Default)]
struct Args {
    builder: Option<PathBuf>,
    precompiled: bool,
    wasmtime: Option<PathBuf>,
    vesper: Option<PathBuf>,
    library: Option<String>,
    target: Option<String>,
    input: Option<PathBuf>,
    object: Option<PathBuf>,
    interface: Option<PathBuf>,
    binding: Option<PathBuf>,
    rust_types: Option<String>,
}

fn parse() -> Result<Args, String> {
    let mut a = Args::default();
    let mut it = std::env::args().skip(1);
    while let Some(flag) = it.next() {
        let value = it
            .next()
            .ok_or_else(|| format!("{flag} requires a value"))?;
        match flag.as_str() {
            "--builder" | PRECOMPILED_BUILDER => {
                a.builder = Some(value.into());
                a.precompiled = flag == PRECOMPILED_BUILDER;
            }
            "--wasmtime" => a.wasmtime = Some(value.into()),
            "--vesper" => a.vesper = Some(value.into()),
            "--library" => a.library = Some(value),
            "--target" => a.target = Some(value).filter(|t| !t.is_empty()),
            "--input" => a.input = Some(value.into()),
            "--object" => a.object = Some(value.into()),
            "--interface" => a.interface = Some(value.into()),
            "--binding" => a.binding = Some(value.into()),
            "--rust-types" => a.rust_types = Some(value),
            _ => return Err(format!("unknown option '{flag}'")),
        }
    }
    Ok(a)
}

fn need<T>(value: Option<T>, flag: &str) -> Result<T, String> {
    value.ok_or_else(|| format!("{flag} is required"))
}

fn scratch(object: &Path) -> PathBuf {
    let mut name = object.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(SCRATCH_SUFFIX);
    object.with_file_name(name)
}

fn main_inner() -> Result<(), String> {
    build_port(parse()?, Backend::from_environment()?)
}

fn build_port(a: Args, backend: Backend) -> Result<(), String> {
    let library = need(a.library, "--library")?;
    let input = need(a.input, "--input")?;
    let object = need(a.object, "--object")?;
    let interface = need(a.interface, "--interface")?;
    let binding = need(a.binding, "--binding")?;
    if let (Some(builder), Some(wasmtime), Some(target)) = (&a.builder, &a.wasmtime, &a.target) {
        let request = stage2::Request {
            builder,
            wasmtime,
            package: &input,
            library: &library,
            target,
            object: &object,
            interface: &interface,
            binding: &binding,
            rust_types: a.rust_types.as_deref(),
            scratch: &scratch(&object),
        };
        let outcome = if a.precompiled {
            stage2::build_precompiled(&request)
        } else {
            stage2::build(&request)
        };
        if backend.forbids_fallback() {
            return outcome.and_then(|o| o.require_built(&request)).map(|_| ()).map_err(|e| {
                format!("the Stage 2 port builder did not build {library}, and {BACKEND_ENV} forbids fallback: {e}")
            });
        }
        match outcome {
            Ok(o) if o.built() => return Ok(()),
            outcome => {
                // A listed library always says so: its object should be
                // Stage 2's, and a builder that cannot run at all would
                // otherwise leave every listed port on Rust unnoticed (#6549).
                if stage2::default_objects().contains(&library.as_str()) {
                    eprintln!(
                        "vesper-port-build: warning: {library} is in STAGE2_OBJECTS \
                         (crates/vesper-port-harness/stage2_objects.bzl), but the Stage 2 \
                         port builder did not build it, so the Rust compiler does: {outcome:?}"
                    );
                } else if std::env::var(stage2::VERBOSE_ENV).as_deref() == Ok("1") {
                    eprintln!(
                        "vesper-port-build: {library} left to the Rust compiler: {outcome:?}"
                    );
                }
            }
        }
    } else if backend.forbids_fallback() {
        return Err(format!(
            "{BACKEND_ENV}={} requires --builder, --wasmtime and --target for {library}",
            backend.name()
        ));
    }
    let vesper = need(a.vesper, "--vesper")?;
    let mut command = Command::new(&vesper);
    command.args(["build", "--lib", "--lib-name", &library]);
    if let Some(target) = &a.target {
        command.args(["--target", target]);
    }
    command
        .arg(&input)
        .arg("-o")
        .arg(&object)
        .arg("--interface")
        .arg(&interface)
        .arg("--rust-binding")
        .arg(&binding);
    if let Some(types) = &a.rust_types {
        command.args(["--rust-types", types]);
    }
    let status = command
        .status()
        .map_err(|e| format!("{}: {e}", vesper.display()))?;
    if status.success() {
        Ok(())
    } else {
        Err(format!("{} failed ({status})", vesper.display()))
    }
}

fn main() -> ExitCode {
    match main_inner() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("vesper-port-build: {e}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod shipping_tests {
    use super::*;

    #[test]
    fn sh7_rejects_incomplete_port_requests_before_invoking_the_reference() {
        for missing in ["--builder", "--wasmtime", "--target"] {
            let args = Args {
                builder: (missing != "--builder").then(|| "builder.wasm".into()),
                wasmtime: (missing != "--wasmtime").then(|| "wasmtime".into()),
                target: (missing != "--target").then(|| "x86_64-unknown-linux-gnu".into()),
                library: Some("unlisted".into()),
                vesper: Some("unavailable-reference".into()),
                input: Some("sample".into()),
                object: Some("sample.o".into()),
                interface: Some("sample.json".into()),
                binding: Some("sample.rs".into()),
                ..Args::default()
            };
            let error = build_port(args, Backend::Sh7).unwrap_err();
            assert!(
                error.contains(BACKEND_ENV) && error.contains(missing),
                "{error}"
            );
        }
    }
}
