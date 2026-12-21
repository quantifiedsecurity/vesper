//! The Stage 2 port builder.
//!
//! `vesper-port-builder.wasm` (`//:vesper-port-builder.wasm`) is
//! packages/vesper-port-builder built by Stage 2 and composed with the
//! Cranelift component, so the pinned wasmtime CLI runs it with nothing
//! else. It writes `vesper build --lib`'s three outputs for a port package,
//! or declines some of them; a declined port is built by the fallback
//! compiler instead, so the outputs never mix the two compilers.
//!
//! [`BUILDER_ENV`] turns it on for [`crate::Port::build`];
//! the `--port-object` mode of packages/vesper-stage2-driver (Vesper, #7783)
//! does the same for tools/bazel/vesper_port.bzl. The Vesper
//! backend gate (`VESPER_STAGE2_BACKEND=sh7`) rejects declines instead of
//! falling back.
use backend::Backend;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Path of `vesper-port-builder.wasm`: try it before the fallback compiler.
pub const BUILDER_ENV: &str = "VESPER_PORT_BUILDER";
/// The wasmtime CLI that runs the builder ([`WASMTIME_FALLBACK_ENV`], then
/// `wasmtime` on `PATH`, when unset).
pub const WASMTIME_ENV: &str = "VESPER_PORT_WASMTIME";
/// The variable the Stage 2 tasks and tests already name the CLI by.
pub const WASMTIME_FALLBACK_ENV: &str = "WASMTIME_BIN";
/// Interpreter for raw SH7 builders only. Composed commands still need Wasmtime.
pub const SERIAL_ENV: &str = "VESPER_STAGE2_SERIAL";
const SERIAL_VERSION: &str = "vesper-stage2-serial 0.1.0";
/// Set to `1` to print, as a Cargo warning, why the builder declined.
pub const VERBOSE_ENV: &str = "VESPER_PORT_BUILDER_VERBOSE";

/// crates/vesper-port-harness/stage2_objects.bzl: the libraries whose Stage 2
/// object reproduces, which tools/bazel/vesper_port.bzl builds with the
/// builder by default.
const DEFAULT_OBJECTS_FILE: &str = include_str!("../stage2_objects.bzl");
/// The line that opens the list in [`DEFAULT_OBJECTS_FILE`].
const DEFAULT_OBJECTS_OPEN: &str = "STAGE2_OBJECTS = [";
/// The line that closes it.
const DEFAULT_OBJECTS_CLOSE: &str = "]";

/// The line that opens the scheduled list in [`DEFAULT_OBJECTS_FILE`].
const SCHEDULED_OBJECTS_OPEN: &str = "STAGE2_SCHEDULED_OBJECTS = [";

/// The libraries tools/bazel/vesper_port.bzl builds with the Stage 2 port
/// builder by default (`STAGE2_OBJECTS`), in file order. Panics if the
/// file is not one quoted name per line.
pub fn default_objects() -> Vec<&'static str> {
    objects_listed_under(DEFAULT_OBJECTS_OPEN)
}

/// The libraries whose Stage 2 object is identical but is only checked on a
/// schedule (`STAGE2_SCHEDULED_OBJECTS`): Bazel builds them with the shipped
/// compiler.
pub fn scheduled_objects() -> Vec<&'static str> {
    objects_listed_under(SCHEDULED_OBJECTS_OPEN)
}

fn objects_listed_under(open: &str) -> Vec<&'static str> {
    let mut lines = DEFAULT_OBJECTS_FILE
        .lines()
        .skip_while(|l| l.trim() != open)
        .skip(1);
    let mut names = Vec::new();
    for line in lines.by_ref() {
        let line = line.trim();
        if line == DEFAULT_OBJECTS_CLOSE {
            return names;
        }
        let name = line
            .strip_suffix(',')
            .and_then(|l| l.strip_prefix('"'))
            .and_then(|l| l.strip_suffix('"'))
            .unwrap_or_else(|| {
                panic!("stage2_objects.bzl: not one quoted name per line: {line:?}")
            });
        names.push(name);
    }
    panic!("stage2_objects.bzl: no `{open}` ... `{DEFAULT_OBJECTS_CLOSE}` list")
}

/// The guest directory the builder sees the shared ancestor of its inputs
/// and outputs at.
const GUEST_ROOT: &str = "/w";
/// The status file's tags (packages/vesper-port-builder/src/lib.ves).
const TAG_EXPORT: &str = "export";
const TAG_OBJECT: &str = "object";
/// @vesper/port-builder leaves these two diagnostics in the object file.
const OBJECT_NO_CALLS: u64 = 1;
const OBJECT_NATIVE_LIB_ERROR: u64 = 2;
/// The object reason of a run that trapped in native-lib
/// (`OBJECT_TRAPPED` of @vesper/port-builder).
pub const OBJECT_TRAPPED: u64 = 4;
/// The object reason of a run that stopped before the object's phase
/// (`OBJECT_PHASES_PENDING` of @vesper/port-builder): the second process
/// builds the object.
const OBJECT_PHASES_PENDING: u64 = 5;
/// The builder's flags that split the object step across two processes.
const FLAG_STOP_BEFORE_OBJECT: &str = "--stop-before-object";
const FLAG_OBJECT_ONLY: &str = "--object-only";
/// A decline reason of 0: the files were written.
const BUILT: u64 = 0;

/// The Wasmtime `-O` option that sizes each linear memory's address-space
/// reservation.
const MEMORY_RESERVATION_OPTION: &str = "memory-reservation";
/// The address space Wasmtime reserves for each linear memory of the port
/// builder and precompiled tools. Reserving it commits no RAM. Under Wasmtime's
/// smaller default, a 64-bit heap that grows past its reservation moves:
/// Wasmtime copies the whole accessible heap into a new mapping, so both are
/// resident for a moment and the copy commits every page: an 8 GiB heap can
/// peak at about 13 GB that way.
pub const MEMORY_RESERVATION_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// The Wasmtime options that reserve [`MEMORY_RESERVATION_BYTES`] for each
/// linear memory, on a 64-bit host (none on a 32-bit one, whose address
/// space cannot hold it). A precompiled component must be compiled with the
/// same options it runs with: Wasmtime refuses to load it otherwise.
pub fn memory_reservation_args() -> Vec<String> {
    if cfg!(target_pointer_width = "64") {
        vec![
            "-O".to_string(),
            format!("{MEMORY_RESERVATION_OPTION}={MEMORY_RESERVATION_BYTES}"),
        ]
    } else {
        Vec::new()
    }
}

/// What the builder did with one port.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Outcome {
    /// `@vesper/export-build`'s decline reason (`DECLINE_*`), 0 when the
    /// interface and binding were written.
    pub export: u64,
    /// The object's (`OBJECT_*` of @vesper/port-builder), 0 when written.
    pub object: u64,
}

impl Outcome {
    /// Every output was written.
    pub fn built(&self) -> bool {
        self.export == BUILT && self.object == BUILT
    }

    /// Read the refusal before the temporary build directory disappears.
    /// A frontend rejection and a native-lib error leave details where the
    /// object would have gone. A trap leaves them beside the status instead.
    pub fn first_refusal(&self, object: &Path, scratch: &Path, library: &str) -> String {
        match self.object {
            OBJECT_NO_CALLS | OBJECT_NATIVE_LIB_ERROR => {
                let bytes = std::fs::read(object).unwrap_or_default();
                String::from_utf8_lossy(&bytes)
                    .lines()
                    .next()
                    .unwrap_or_default()
                    .trim()
                    .to_owned()
            }
            OBJECT_TRAPPED => trap_message(scratch, library).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// A mandatory build must report any refusal before discarding scratch.
    pub fn require_built(self, request: &Request<'_>) -> Result<Self, String> {
        if self.built() {
            Ok(self)
        } else {
            let why = self.first_refusal(request.object, request.scratch, request.library);
            Err(format!("{} declined ({self:?}) {why}", request.library))
        }
    }
}

/// One `vesper build --lib` the builder runs.
#[derive(Debug, Clone)]
pub struct Request<'a> {
    pub builder: &'a Path,
    pub wasmtime: &'a Path,
    /// A Loom package directory (a `.ves` file is wrapped in one first).
    pub package: &'a Path,
    pub library: &'a str,
    pub target: &'a str,
    pub object: &'a Path,
    pub interface: &'a Path,
    pub binding: &'a Path,
    pub rust_types: Option<&'a str>,
    /// Scratch space for the status file and a wrapped `.ves` file.
    pub scratch: &'a Path,
}

/// The wasmtime CLI: [`WASMTIME_ENV`], [`WASMTIME_FALLBACK_ENV`], or
/// `wasmtime` on `PATH`.
pub fn wasmtime() -> PathBuf {
    std::env::var_os(WASMTIME_ENV)
        .or_else(|| std::env::var_os(WASMTIME_FALLBACK_ENV))
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("wasmtime"))
}

fn serial_path(backend: Backend) -> Option<PathBuf> {
    if backend == Backend::Sh7 {
        std::env::var_os(SERIAL_ENV).map(PathBuf::from)
    } else {
        None
    }
}

/// Select the host for builder requests separately from the composed CLI.
pub fn builder_host() -> Result<PathBuf, String> {
    Ok(serial_path(Backend::from_environment()?).unwrap_or_else(wasmtime))
}

fn check_serial_version(version: &[u8]) -> Result<(), String> {
    let text = String::from_utf8_lossy(version);
    if text.trim() != SERIAL_VERSION {
        return Err(format!("expected {SERIAL_VERSION}, got {text:?}"));
    }
    Ok(())
}

/// Start each raw builder phase on the selected host. An explicit serial
/// selection must never run another engine, even for an explicit Request.
pub fn builder_command(runtime: &Path, backend: Backend) -> Result<Command, String> {
    if let Some(serial) = serial_path(backend) {
        let canonical = |path: &Path| {
            path.canonicalize()
                .map_err(|e| format!("{}: {e}", path.display()))
        };
        let runtime = canonical(runtime)?;
        if runtime != canonical(&serial)? {
            return Err(format!(
                "{}: expected {SERIAL_ENV}={}",
                runtime.display(),
                serial.display()
            ));
        }
        let version = Command::new(&runtime)
            .arg("--version")
            .output()
            .map_err(|e| format!("{}: {e}", runtime.display()))?;
        if !version.status.success() {
            return Err(format!(
                "{} --version failed ({})",
                runtime.display(),
                version.status
            ));
        }
        check_serial_version(&version.stdout)?;
        let mut command = Command::new(runtime);
        command.arg("run");
        return Ok(command);
    }
    // Keep Wasmtime's reservation identical across compilation and execution.
    let mut command = Command::new(runtime);
    command.arg("run").args(memory_reservation_args());
    Ok(command)
}

/// Run the builder on one port. `Ok` holds what it built or declined; an
/// `Err` is a failure to run it at all (missing CLI, trap, unreadable
/// status), which callers also answer with the fallback compiler.
pub fn build(r: &Request<'_>) -> Result<Outcome, String> {
    let backend = Backend::from_environment()?;
    backend.verify_builder(r.builder)?;
    build_port(r, false, backend)
}

/// Run the port builder from a trusted artifact built by the same Wasmtime
/// for this execution platform. Wasmtime loads precompiled artifacts as native code.
pub fn build_precompiled(r: &Request<'_>) -> Result<Outcome, String> {
    let backend = Backend::from_environment()?;
    if backend.forbids_fallback() {
        return Err(
            "SH7 qualification requires the raw port builder, not a precompiled artifact".into(),
        );
    }
    build_port(r, true, backend)
}

fn prepare_package(r: &Request<'_>, input: &Path) -> Result<PathBuf, String> {
    // Regular files only: the builder reads its input through a WASI
    // preopen, which refuses absolute symlinks (Bazel's sandbox inputs).
    if crate::is_package(r.package) {
        let copy = crate::copy_package(r.package, input)?;
        std::fs::canonicalize(&copy).map_err(|e| format!("{}: {e}", copy.display()))
    } else {
        wrap_file(r.package, r.library, input)
    }
}

fn build_port(r: &Request<'_>, precompiled: bool, backend: Backend) -> Result<Outcome, String> {
    std::fs::create_dir_all(r.scratch).map_err(|e| format!("{}: {e}", r.scratch.display()))?;
    let input = r.scratch.join(if crate::is_package(r.package) {
        "input"
    } else {
        "wrapped"
    });
    let package = prepare_package(r, &input)?;
    run_prepared(r, precompiled, &package, backend)
}

fn discard_previous(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

fn require_output(path: &Path) -> Result<(), String> {
    let info = path
        .symlink_metadata()
        .map_err(|e| format!("{}: {e}", path.display()))?;
    if !info.is_file() || info.len() == 0 {
        return Err(format!(
            "SH7 builder did not produce a nonempty file at {}",
            path.display()
        ));
    }
    Ok(())
}

fn run_prepared(
    r: &Request<'_>,
    precompiled: bool,
    package: &Path,
    backend: Backend,
) -> Result<Outcome, String> {
    let status = r.scratch.join(format!("vesper_{}.status", r.library));
    let trap = trap_path(r.scratch, r.library);
    discard_previous(&status)?;
    discard_previous(&trap)?;
    let products = [r.object, r.interface, r.binding];
    for out in products {
        // A successful status alone cannot certify files from a prior build.
        if backend == Backend::Sh7 {
            discard_previous(out)?;
        }
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
        }
    }
    let outputs = [r.object, r.interface, r.binding, status.as_path()]
        .into_iter()
        .map(absolute)
        .collect::<Result<Vec<_>, _>>()?;
    let mut dirs = crate::package_closure(package)?;
    dirs.extend(
        outputs
            .iter()
            .filter_map(|p| p.parent().map(Path::to_path_buf)),
    );
    let base = crate::common_ancestor(&dirs);
    let guest = |p: &Path| guest_path(&base, p);
    let command_with = |flag: &str| -> Result<Command, String> {
        let mut command = builder_command(r.wasmtime, backend)?;
        if precompiled {
            command.args(["-C", "cache=n", "--allow-precompiled"]);
        }
        command
            .arg("--dir")
            .arg(format!("{}::{GUEST_ROOT}", base.display()))
            .args(["--argv0", "port-builder"])
            .arg(r.builder)
            .arg(guest(package)?)
            .arg(r.library)
            .arg(r.target);
        for out in &outputs {
            command.arg(guest(out)?);
        }
        if let Some(types) = r.rust_types {
            command.args(["--rust-types", types]);
        }
        command.arg(flag);
        Ok(command)
    };
    // A request big enough to run as phases builds its object in a second
    // process: the first one's memory (the front ends' heap) is gone
    // before the object phase's Cranelift component grows.
    let first = run_builder(
        command_with(FLAG_STOP_BEFORE_OBJECT)?,
        r.wasmtime,
        &status,
        &trap,
    )?;
    let outcome = if first.object == OBJECT_PHASES_PENDING && first.export == BUILT {
        run_builder(command_with(FLAG_OBJECT_ONLY)?, r.wasmtime, &status, &trap)?
    } else {
        first
    };
    if outcome.built() && backend == Backend::Sh7 {
        for out in products {
            require_output(out)?;
        }
    }
    Ok(outcome)
}

/// Runs one builder process and reads the status it left.
fn run_builder(
    mut command: Command,
    wasmtime: &Path,
    status: &Path,
    trap: &Path,
) -> Result<Outcome, String> {
    let ran = crate::run(&mut command, wasmtime);
    let text = std::fs::read_to_string(status);
    match (ran, text) {
        (Ok(()), Ok(text)) => parse_status(&text)
            .ok_or_else(|| format!("{}: malformed status {text:?}", status.display())),
        (Ok(()), Err(e)) => Err(format!("{}: {e}", status.display())),
        // A trap in the object step leaves a status naming that: the
        // exports stand, and the object is declined.
        (Err(e), Ok(text)) => parse_status(&text)
            .filter(|o| o.object == OBJECT_TRAPPED)
            .ok_or(e.clone())
            .inspect(|_| {
                // Keep why it trapped: a panic in native-lib's Cranelift
                // component is not Stage 2 running out of memory.
                let _ = std::fs::write(trap, trap_reason(&e));
            }),
        (Err(e), Err(_)) => Err(e),
    }
}

/// Where [`run_prepared`] keeps why a run trapped while building the object.
fn trap_path(scratch: &Path, library: &str) -> PathBuf {
    scratch.join(format!("vesper_{library}.trap"))
}

/// The marker of a Rust panic in the builder's output.
const PANIC_MARKER: &str = "panicked at";
/// The marker of a wasm trap in the builder's output.
const TRAP_MARKER: &str = "wasm trap:";

/// The line of a failed run that says why it trapped: a Rust panic and its
/// message (the next line), else the wasm trap.
fn trap_reason(error: &str) -> String {
    let mut lines = error.lines();
    while let Some(line) = lines.next() {
        if line.contains(PANIC_MARKER) {
            let message = lines.next().unwrap_or("").trim();
            return format!("panic: {message}");
        }
    }
    error
        .lines()
        .find(|l| l.contains(TRAP_MARKER))
        .map(|l| l.trim().to_string())
        .unwrap_or_default()
}

/// Why the builder's last run of `library` trapped in the object step, from
/// the run that left `scratch`, when it did.
pub fn trap_message(scratch: &Path, library: &str) -> Option<String> {
    let text = std::fs::read_to_string(trap_path(scratch, library)).ok()?;
    Some(text).filter(|t| !t.is_empty())
}

pub mod backend;
mod cache;
pub(crate) use cache::build_cached;

/// The status file's two reasons.
pub fn parse_status(text: &str) -> Option<Outcome> {
    let mut export = None;
    let mut object = None;
    for line in text.lines() {
        let (tag, reason) = line.split_once(' ')?;
        let reason = reason.parse().ok()?;
        match tag {
            TAG_EXPORT if export.is_none() => export = Some(reason),
            TAG_OBJECT if object.is_none() => object = Some(reason),
            _ => return None,
        }
    }
    Some(Outcome {
        export: export?,
        object: object?,
    })
}

fn absolute(path: &Path) -> Result<PathBuf, String> {
    let parent = match path.parent() {
        Some(p) if !p.as_os_str().is_empty() => p,
        _ => Path::new("."),
    };
    let parent = std::fs::canonicalize(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    Ok(parent.join(path.file_name().ok_or("an output path has no file name")?))
}

/// `path` under [`GUEST_ROOT`], with `/` separators.
fn guest_path(base: &Path, path: &Path) -> Result<String, String> {
    let rel = path
        .strip_prefix(base)
        .map_err(|_| format!("{} is not under {}", path.display(), base.display()))?;
    let mut out = String::from(GUEST_ROOT);
    for part in rel.components() {
        out.push('/');
        out.push_str(
            part.as_os_str()
                .to_str()
                .ok_or_else(|| format!("{}: not UTF-8", path.display()))?,
        );
    }
    Ok(out)
}

/// A single-file port as a package whose `src/lib.ves` is the file, as
/// the Stage 2 export builder (@vesper/export-build) is given it.
fn wrap_file(file: &Path, library: &str, dir: &Path) -> Result<PathBuf, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
    let manifest = format!(
        "[package]\nname = \"@port/{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        library.replace('_', "-")
    );
    crate::write(&dir.join("Loom.toml"), &manifest)?;
    crate::write(&dir.join("src").join("lib.ves"), &text)?;
    std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn serial_builder_requires_the_exact_interpreter() {
        check_serial_version(format!("{SERIAL_VERSION}\n").as_bytes()).unwrap();
        for bad in [
            "",
            "wasmtime 51.0.1",
            "vesper-stage2-serial 9.0.0",
            "vesper-stage2-serial 0.1.0 extra",
        ] {
            assert!(check_serial_version(bad.as_bytes()).is_err());
        }
    }

    #[test]
    fn reference_builder_keeps_its_memory_reservation() {
        let cmd = builder_command(Path::new("wasmtime"), Backend::Cranelift).unwrap();
        let mut args = cmd.get_args();
        assert_eq!(args.next(), Some(std::ffi::OsStr::new("run")));
        let reservation = memory_reservation_args();
        assert!(args.eq(reservation.iter().map(std::ffi::OsStr::new)));
    }

    #[test]
    fn a_retry_discards_previous_status_and_trap() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path().canonicalize().unwrap();
        let status = dir.join("vesper_example.status");
        std::fs::write(dir.join("Loom.toml"), "[package]\nname = \"example\"\n").unwrap();
        std::fs::write(&status, "export 0\nobject 4\n").unwrap();
        std::fs::write(trap_path(&dir, "example"), "panic: previous run").unwrap();
        let missing_runtime = dir.join("missing-runtime");
        let request = Request {
            builder: &dir.join("builder.wasm"),
            wasmtime: &missing_runtime,
            package: &dir,
            library: "example",
            target: "x86_64-unknown-linux-gnu",
            object: &dir.join("example.o"),
            interface: &dir.join("example.json"),
            binding: &dir.join("example.rs"),
            rust_types: None,
            scratch: &dir,
        };
        for path in [request.object, request.interface, request.binding] {
            std::fs::write(path, "previous build").unwrap();
        }
        let error = run_prepared(&request, false, &dir, Backend::Sh7).unwrap_err();
        assert!(
            error.starts_with(&format!("{}: ", missing_runtime.display())),
            "{error}"
        );
        assert!(!status.exists());
        assert_eq!(trap_message(&dir, "example"), None);
        for path in [request.object, request.interface, request.binding] {
            assert!(!path.exists());
            assert!(require_output(path).is_err());
            std::fs::write(path, "").unwrap();
            assert!(require_output(path).is_err());
            std::fs::write(path, "new build").unwrap();
            require_output(path).unwrap();
        }
    }

    #[test]
    fn a_trap_names_its_panic_or_its_wasm_trap() {
        let panic = "thread '<unnamed>' (1) panicked at frontend.rs:504:21:\n\
                     declared type of variable var63 doesn't match type of value v159\nnote: x";
        assert_eq!(
            trap_reason(panic),
            "panic: declared type of variable var63 doesn't match type of value v159"
        );
        let bare = "Caused by:\n    2: wasm trap: wasm `unreachable` instruction executed\n";
        assert_eq!(
            trap_reason(bare),
            "2: wasm trap: wasm `unreachable` instruction executed"
        );
        assert_eq!(trap_reason("no trap"), "");
    }

    #[test]
    fn status_lines_parse() {
        assert_eq!(
            parse_status("export 0\nobject 1\n"),
            Some(Outcome {
                export: 0,
                object: 1
            })
        );
        assert!(parse_status("export 0\nobject 0\n").unwrap().built());
        assert_eq!(parse_status("export 0\n"), None);
        assert_eq!(parse_status("export x\nobject 0\n"), None);
        assert_eq!(parse_status("other 0\nobject 0\n"), None);
        assert_eq!(parse_status("export 0\nobject 1\nobject 0\n"), None);
        assert_eq!(parse_status("export 1\nexport 0\nobject 0\n"), None);
    }

    #[test]
    fn default_objects_parse() {
        let names = default_objects();
        let mut sorted = names.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), names.len(), "a library is listed twice");
        for scheduled in scheduled_objects() {
            assert!(
                !names.contains(&scheduled),
                "{scheduled} is in both lists of stage2_objects.bzl"
            );
        }
    }

    #[test]
    fn guest_paths_use_forward_slashes() {
        let base = Path::new("/a/b");
        assert_eq!(
            guest_path(base, &base.join("c").join("d.o")).unwrap(),
            "/w/c/d.o"
        );
        assert!(guest_path(base, Path::new("/x")).is_err());
    }
}
