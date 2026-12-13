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
//! Without `--target` the Rust compiler builds the port for the host,
//! except during SH7 qualification, which requires the raw builder.
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use vesper_port_harness::stage2;
use vesper_port_harness::stage2::backend::{BACKEND_ENV, Backend};

/// The scratch directory beside the object, for the status file.
const SCRATCH_SUFFIX: &str = "stage2";
const PRECOMPILED_BUILDER: &str = "--precompiled-builder";
const STAGE2_BUILD: &str = "--stage2-build";
const STAGE2_BUILD_PRECOMPILED: &str = "--stage2-build-precompiled";
const STAGE2_ERROR_SUFFIX: &str = ".err.txt";
const STAGE2_SIDECARS: &[&str] = &[STAGE2_ERROR_SUFFIX, ".stage", ".syms"];
// Stage 2's heap size for the program it builds (packages/vesper-stage2).
const HEAP_PAGES_ENV: &str = "VESPER_STAGE2_HEAP_PAGES";
// Stage 2's worker thread count for the program it builds: a threaded core
// module for crates/vesper-stage2-runner instead of a component (#6984).
const THREADS_ENV: &str = "VESPER_STAGE2_THREADS";
// The trailing option of `--stage2-build` that sets `THREADS_ENV`.
const THREADS_OPTION: &str = "--threads=";
const STAGE2_PRECOMPILE: &str = "--stage2-precompile";
// `STAGE2_PRECOMPILE` for the composed port builder: compiled with the
// memory reservation `stage2::build_precompiled` runs it with.
const STAGE2_PRECOMPILE_BUILDER: &str = "--stage2-precompile-builder";
const STAGE2_EXE: &str = "--stage2-exe";
// The exe builder's object for any target, and its link plan, with no link
// (`vesper-windows-cli` in CI: the Windows linker runs on a Windows host).
const STAGE2_OBJECT: &str = "--stage2-object";
// The link of such an object and plan into an executable on a Unix host
// (`macos-vesper-cli` in CI: the Mach-O link runs on a Mac).
const STAGE2_LINK: &str = "--stage2-link";
const OBJECT_SCRATCH_DIR: &str = "scratch";
// The package copy the exe builder reads, inside its scratch directory.
const OBJECT_INPUT_DIR: &str = "input";
const PLAN_LIBRARY: &str = "lib";
const PLAN_OBJECT: &str = "obj";
const PLAN_STATIC: &str = "s";
const PLAN_DYNAMIC: &str = "d";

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

fn host_target() -> Result<String, String> {
    let vendor_os = match std::env::consts::OS {
        "linux" => "unknown-linux-gnu",
        "macos" => "apple-darwin",
        "windows" => "pc-windows-msvc",
        os => return Err(format!("no pinned Wasmtime target for {os}")),
    };
    Ok(format!("{}-{vendor_os}", std::env::consts::ARCH))
}

// `options` are Wasmtime options the component will also run with.
fn stage2_precompile(args: &[std::ffi::OsString], options: &[String]) -> Result<(), String> {
    let [wasmtime, component, output] = args else {
        return Err(format!(
            "{STAGE2_PRECOMPILE} needs Wasmtime, a component and an output"
        ));
    };
    // An explicit target keeps Wasmtime from enabling CPU features from the
    // current worker. Bazel can reuse the result on other workers of this
    // execution platform.
    let target = host_target()?;
    let output = Path::new(output);
    let name = output
        .file_name()
        .ok_or("a precompiled output needs a file name")?;
    let parent = output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let scratch = tempfile::tempdir_in(parent).map_err(|e| format!("{}: {e}", output.display()))?;
    let produced = scratch.path().join(name);
    let status = Command::new(wasmtime)
        .args(["compile", "-C", "cache=n", "--target", &target])
        .args(options)
        .arg("-o")
        .arg(&produced)
        .arg(component)
        .status()
        .map_err(|e| format!("{}: {e}", Path::new(wasmtime).display()))?;
    if !status.success() {
        return Err(format!(
            "Wasmtime could not precompile {} ({status})",
            Path::new(component).display()
        ));
    }
    if !produced.is_file() {
        return Err(format!("Wasmtime did not produce {}", output.display()));
    }
    persist_output(produced, output)
}

// Copy the files a tab-separated source list (`<path>\t<short path>`) names
// into `stage` as regular files, at their short paths.
fn materialize(sources: &Path, stage: &Path) -> Result<(), String> {
    use std::path::Component;

    let names =
        std::fs::read_to_string(sources).map_err(|e| format!("{}: {e}", sources.display()))?;
    for line in names.lines() {
        let (source, relative) = line
            .split_once('\t')
            .ok_or("invalid Stage 2 source entry")?;
        let relative = Path::new(relative);
        // Some Loom dependencies, such as the formatter, live under crates/.
        if !(relative.starts_with("packages") || relative.starts_with("crates"))
            || relative
                .components()
                .any(|part| !matches!(part, Component::Normal(_)))
        {
            return Err(format!(
                "invalid Stage 2 source path {}",
                relative.display()
            ));
        }
        let destination = stage.join(relative);
        if let Some(parent) = destination.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
        std::fs::copy(source, &destination)
            .map_err(|e| format!("{source} -> {}: {e}", destination.display()))?;
    }
    Ok(())
}

fn persist_output(staged: PathBuf, output: &Path) -> Result<(), String> {
    tempfile::TempPath::try_from_path(staged)
        .map_err(|e| format!("{}: {e}", output.display()))?
        .persist(output)
        .map_err(|e| format!("{}: {e}", output.display()))
}

// Bazel's per-file symlinks cannot be followed from a WASI preopen.
// Materialize precisely the action inputs as regular files in its sandbox.
fn stage2_build(args: &[std::ffi::OsString], precompiled: bool) -> Result<(), String> {
    // An optional `--threads=N` after everything else asks for a threaded
    // core module with N workers (`VESPER_STAGE2_THREADS`).
    let (args, threads) = match args.split_last() {
        Some((last, rest)) if last.to_str().is_some_and(|l| l.starts_with(THREADS_OPTION)) => {
            let count = last
                .to_str()
                .and_then(|l| l.strip_prefix(THREADS_OPTION))
                .filter(|c| !c.is_empty() && c.bytes().all(|b| b.is_ascii_digit()))
                .ok_or("Stage 2 worker threads must be a decimal number")?;
            (rest, Some(count.to_string()))
        }
        _ => (args, None),
    };
    // An optional last argument sets the built program's heap pages
    // (`VESPER_STAGE2_HEAP_PAGES`; above 65536 a 64-bit heap, #3008).
    let (wasmtime, compiler, package, output, sources, heap_pages) = match args {
        [wasmtime, compiler, package, output, sources] => {
            (wasmtime, compiler, package, output, sources, None)
        }
        [wasmtime, compiler, package, output, sources, pages] => {
            (wasmtime, compiler, package, output, sources, Some(pages))
        }
        _ => {
            return Err(
                "Stage 2 build needs Wasmtime, a compiler, a package, an output and a source list"
                    .into(),
            );
        }
    };
    let output = Path::new(output);
    let file = output
        .file_name()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or("Stage 2 output must have a UTF-8 file name")?;
    let stage = scratch(output);
    std::fs::create_dir(&stage).map_err(|e| format!("{}: {e}", stage.display()))?;
    let result = (|| {
        materialize(Path::new(sources), &stage)?;
        let staged_dir = stage.join("output");
        std::fs::create_dir(&staged_dir).map_err(|e| format!("{}: {e}", staged_dir.display()))?;
        let mut command = Command::new(wasmtime);
        // Bazel's sandbox cannot write to Wasmtime's per-user cache.
        command.args(["run", "-C", "cache=n"]);
        // Match the SH7 bootstrap and precompile settings. Reallocating
        // the wide CLI heap can briefly make two copies resident.
        if Backend::from_environment()? == Backend::Sh7 {
            command.args(stage2::memory_reservation_args());
        }
        if precompiled {
            command.arg("--allow-precompiled");
        }
        if let Some(pages) = heap_pages {
            let pages = pages
                .to_str()
                .filter(|p| p.bytes().all(|b| b.is_ascii_digit()))
                .ok_or("Stage 2 heap pages must be a decimal number")?;
            command
                .arg("--env")
                .arg(format!("{HEAP_PAGES_ENV}={pages}"));
        }
        if let Some(count) = &threads {
            command.arg("--env").arg(format!("{THREADS_ENV}={count}"));
        }
        let status = command
            .arg("--dir")
            .arg(format!("{}::.", stage.display()))
            .arg("--dir")
            .arg(format!("{}::/out", staged_dir.display()))
            .args(["--argv0", "stage2"])
            .arg(compiler)
            .arg(package)
            .arg(format!("/out/{file}"))
            .arg("main")
            .status()
            .map_err(|e| format!("{}: {e}", Path::new(wasmtime).display()))?;
        let produced = staged_dir.join(file);
        let succeeded = status.success() && produced.is_file();
        let diagnostic = (!succeeded).then(|| {
            std::fs::read_to_string(staged_dir.join(format!("{file}{STAGE2_ERROR_SUFFIX}")))
                .unwrap_or_default()
        });
        for suffix in STAGE2_SIDECARS {
            let name = format!("{file}{suffix}");
            let staged = staged_dir.join(&name);
            if staged.is_file() {
                let _ = persist_output(staged, &output.with_file_name(name));
            }
        }
        if let Some(diagnostic) = diagnostic {
            let mut message = format!("Stage 2 did not produce {} ({status})", output.display());
            if !diagnostic.is_empty() {
                message.push('\n');
                message.push_str(&diagnostic);
            }
            return Err(message);
        }
        persist_output(produced, output)
    })();
    let _ = std::fs::remove_dir_all(stage);
    result
}

// `//:vesper_shipped_stage2`: the exe builder builds the package's object
// (phased, #2931) from the declared sources, and the host linker links it.
fn stage2_exe(args: &[std::ffi::OsString]) -> Result<(), String> {
    let [wasmtime, builder, package, output, sources] = args else {
        return Err(format!(
            "{STAGE2_EXE} needs Wasmtime, the exe builder, a package, an output and a source list"
        ));
    };
    let output = absolute(output)?;
    let parent = output
        .parent()
        .ok_or("shipping needs an output directory")?;
    let name = output
        .file_name()
        .ok_or("shipping needs an output file name")?;
    let stage = tempfile::tempdir_in(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let root = stage.path().join("root");
    materialize(Path::new(sources), &root)?;
    let work = stage.path().join("work");
    std::fs::create_dir(&work).map_err(|e| format!("{}: {e}", work.display()))?;
    let linked_dir = stage.path().join("linked");
    std::fs::create_dir(&linked_dir).map_err(|e| format!("{}: {e}", linked_dir.display()))?;
    let linked = linked_dir.join(name);
    stage2::build_shipped(
        &absolute(builder)?,
        &absolute(wasmtime)?,
        &root.join(package),
        &host_target()?,
        &linked,
        &work,
    )?;
    persist_output(linked, &output)
}

// Build `package`'s object for `target` and write its link plan: `lib <name>
// <s|d>` lines and `obj <path>` lines whose paths are relative to the
// workspace the package was copied from, so another machine can find them.
fn stage2_object(args: &[std::ffi::OsString]) -> Result<(), String> {
    let [wasmtime, builder, package, target, object, plan] = args else {
        return Err(format!(
            "{STAGE2_OBJECT} needs Wasmtime, the exe builder, a package, a target, an object and a plan"
        ));
    };
    let target = target.to_str().ok_or("the target is not UTF-8")?;
    let object = absolute(object)?;
    let parent = object.parent().ok_or("an object needs a directory")?;
    std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    let scratch = parent.join(OBJECT_SCRATCH_DIR);
    let built = stage2::build_executable(&stage2::ExeRequest {
        builder: &absolute(builder)?,
        wasmtime: &absolute(wasmtime)?,
        package: &absolute(package)?,
        target,
        object: &object,
        scratch: &scratch,
    })?;
    if built.object != 0 {
        return Err(format!(
            "the exe builder declined {} (object reason {}): {}",
            Path::new(package).display(),
            built.object,
            built.error
        ));
    }
    let copy = std::fs::canonicalize(scratch.join(OBJECT_INPUT_DIR))
        .map_err(|e| format!("{}: {e}", scratch.display()))?;
    let mut text = String::new();
    for input in &built.link {
        match input {
            stage2::ExeLinkInput::Library { name, statically } => {
                let mode = if *statically {
                    PLAN_STATIC
                } else {
                    PLAN_DYNAMIC
                };
                text.push_str(&format!("{PLAN_LIBRARY} {name} {mode}\n"));
            }
            stage2::ExeLinkInput::Object(path) => {
                let relative = path
                    .strip_prefix(&copy)
                    .map_err(|_| format!("{} is outside {}", path.display(), copy.display()))?;
                let parts: Vec<_> = relative.iter().map(|p| p.to_string_lossy()).collect();
                text.push_str(&format!("{PLAN_OBJECT} {}\n", parts.join("/")));
            }
        }
    }
    std::fs::write(Path::new(plan), text)
        .map_err(|e| format!("{}: {e}", Path::new(plan).display()))?;
    let _ = std::fs::remove_dir_all(&scratch);
    Ok(())
}

// Link the object `STAGE2_OBJECT` wrote and its plan into `exe` with the host
// linker, as `vesper build` does (`stage2::link_executable`): the plan's
// package objects are found under `workspace`, its static libraries in the
// directories of `LIBRARY_PATH`.
#[cfg(not(windows))]
fn stage2_link(args: &[std::ffi::OsString]) -> Result<(), String> {
    let [workspace, object, plan, exe] = args else {
        return Err(format!(
            "{STAGE2_LINK} needs a workspace, an object, a plan and an executable"
        ));
    };
    let plan_path = Path::new(plan);
    let text =
        std::fs::read_to_string(plan_path).map_err(|e| format!("{}: {e}", plan_path.display()))?;
    let inputs = stage2::parse_workspace_link_plan(&text, &absolute(workspace)?)
        .map_err(|e| format!("{}: {e}", plan_path.display()))?;
    let scratch = tempfile::tempdir().map_err(|e| format!("a link scratch directory: {e}"))?;
    stage2::link_executable(&absolute(object)?, &inputs, scratch.path(), &absolute(exe)?)
}

#[cfg(windows)]
fn stage2_link(_args: &[std::ffi::OsString]) -> Result<(), String> {
    Err(format!(
        "{STAGE2_LINK} links on Unix hosts; Windows uses scripts/windows/link-vesper-exe.ps1"
    ))
}

fn absolute(path: &std::ffi::OsStr) -> Result<PathBuf, String> {
    std::path::absolute(path).map_err(|e| format!("{}: {e}", Path::new(path).display()))
}

fn main_inner() -> Result<(), String> {
    let mut args = std::env::args_os().skip(1);
    match args.next().as_deref().and_then(std::ffi::OsStr::to_str) {
        Some(STAGE2_BUILD) => return stage2_build(&args.collect::<Vec<_>>(), false),
        Some(STAGE2_BUILD_PRECOMPILED) => return stage2_build(&args.collect::<Vec<_>>(), true),
        Some(STAGE2_EXE) => return stage2_exe(&args.collect::<Vec<_>>()),
        Some(STAGE2_OBJECT) => return stage2_object(&args.collect::<Vec<_>>()),
        Some(STAGE2_LINK) => return stage2_link(&args.collect::<Vec<_>>()),
        Some(STAGE2_PRECOMPILE) => return stage2_precompile(&args.collect::<Vec<_>>(), &[]),
        Some(STAGE2_PRECOMPILE_BUILDER) => {
            return stage2_precompile(
                &args.collect::<Vec<_>>(),
                &stage2::memory_reservation_args(),
            );
        }
        _ => (),
    }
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

    #[test]
    fn interrupted_shipping_scratch_does_not_block_the_next_request() {
        let dir = tempfile::tempdir().unwrap();
        let output = dir.path().join("vesper");
        std::fs::write(&output, b"previous executable").unwrap();
        let abandoned = scratch(&output);
        std::fs::create_dir(&abandoned).unwrap();
        let manifest = dir.path().join("Loom.toml");
        std::fs::write(&manifest, "[package]\nname = \"retry\"\n").unwrap();
        let source = dir.path().join("main.ves");
        std::fs::write(&source, "pub fn main() -> i32 { 0 }").unwrap();
        let sources = dir.path().join("sources");
        std::fs::write(
            &sources,
            format!(
                "{}\tpackages/retry/Loom.toml\n{}\tpackages/retry/src/main.ves\n",
                manifest.display(),
                source.display()
            ),
        )
        .unwrap();
        let missing_runtime = dir.path().join("missing-wasmtime");
        let builder = dir.path().join("builder.wasm");
        let command = wat::parse_str(
            r#"(component
                (core module (func (export "wasi:cli/run@0.2.0#run")))
                (instance (export "wasi:cli/run@0.2.0")))"#,
        )
        .unwrap();
        std::fs::write(&builder, command).unwrap();

        let error = stage2_exe(&[
            missing_runtime.clone().into_os_string(),
            builder.into_os_string(),
            "packages/retry".into(),
            output.as_os_str().into(),
            sources.into_os_string(),
        ])
        .unwrap_err();

        assert!(
            error.starts_with(&format!("{}: ", missing_runtime.display())),
            "{error}"
        );
        assert!(abandoned.is_dir());
        assert_eq!(std::fs::read(output).unwrap(), b"previous executable");
    }
}
