//! The Stage 2 port builder (bootstrap switch slice 3, lane E, #2666).
//!
//! `vesper-port-builder.wasm` (`//:vesper-port-builder.wasm`) is
//! packages/vesper-port-builder built by Stage 2 and composed with the
//! Cranelift component, so the pinned wasmtime CLI runs it with nothing
//! else. It writes `vesper build --lib`'s three outputs for a port package,
//! or declines some of them; a declined port is built by the Rust compiler
//! instead, so the outputs never mix the two compilers.
//!
//! [`BUILDER_ENV`] turns it on for [`crate::Port::build`];
//! the `--port-object` mode of packages/vesper-stage2-driver (Vesper, #7783)
//! does the same for tools/bazel/vesper_port.bzl. The Vesper
//! backend gate (`VESPER_STAGE2_BACKEND=sh7`) rejects declines instead of
//! falling back.
use backend::Backend;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Path of `vesper-port-builder.wasm`: try it before the Rust compiler.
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
/// object is byte-identical with the Rust compiler's, which
/// tools/bazel/vesper_port.bzl builds with the builder by default (#2834).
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
/// schedule (`STAGE2_SCHEDULED_OBJECTS`): Bazel keeps building them with the
/// Rust compiler.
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
/// resident for a moment and the copy commits every page. hybrid_driver's
/// first port-builder process peaked at 13.2 GB that way, for an 8 GiB heap
/// (#6459).
pub const MEMORY_RESERVATION_BYTES: u64 = 16 * 1024 * 1024 * 1024;
/// The raw, single-threaded executable builder has a private 35-bit heap.
const EXE_RESERVATION_BYTES: u64 = 1 << 35;

/// The Wasmtime options that reserve [`MEMORY_RESERVATION_BYTES`] for each
/// linear memory, on a 64-bit host (none on a 32-bit one, whose address
/// space cannot hold it). A precompiled component must be compiled with the
/// same options it runs with: Wasmtime refuses to load it otherwise.
pub fn memory_reservation_args() -> Vec<String> {
    reservation_args(MEMORY_RESERVATION_BYTES)
}

fn reservation_args(bytes: u64) -> Vec<String> {
    if cfg!(target_pointer_width = "64") {
        vec![
            "-O".to_string(),
            format!("{MEMORY_RESERVATION_OPTION}={bytes}"),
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
    builder_with_reservation(runtime, backend, MEMORY_RESERVATION_BYTES)
}

fn builder_with_reservation(
    runtime: &Path,
    backend: Backend,
    bytes: u64,
) -> Result<Command, String> {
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
    command.arg("run").args(reservation_args(bytes));
    Ok(command)
}

/// Run the builder on one port. `Ok` holds what it built or declined; an
/// `Err` is a failure to run it at all (missing CLI, trap, unreadable
/// status), which callers also answer with the Rust compiler.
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

mod cache;
/// What `vesper-link-record` (src/bin/vesper-link-record.rs) writes, and
/// where, for tests that read it back.
pub mod link_record {
    /// The environment variable that names the directory it records under.
    pub const RECORD_DIR_ENV: &str = "VESPER_LINK_RECORD";
    /// One line per compile, its arguments joined by [`ARGUMENT_SEPARATOR`].
    pub const COMPILES_FILE: &str = "compiles.txt";
    /// The link's first argument (the compiler's object), copied.
    pub const LINK_OBJECT_FILE: &str = "link.o";
    /// The link's arguments, one per line.
    pub const LINK_ARGS_FILE: &str = "link.args";
    pub const ARGUMENT_SEPARATOR: &str = "\t";
    /// The C driver's flags the recorder tells a compile from a link by, and
    /// finds its output by.
    pub const COMPILE_FLAG: &str = "-c";
    pub const OUTPUT_FLAG: &str = "-o";
}
/// Object comparison across `.text` sectionings (an executable's per-function
/// sections against one `.text`).
pub mod backend;
pub mod elf_compare;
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

/// Path of `vesper-exe-builder.wasm` (`//:vesper-exe-builder.wasm`):
/// packages/vesper-exe-builder built by Stage 2 and composed with the
/// Cranelift component (Stage 2 retirement slice 4e, #2752).
pub const EXE_BUILDER_ENV: &str = "VESPER_EXE_BUILDER";

/// The object reason of a run that trapped in native-lib
/// (`OBJECT_TRAPPED` of @vesper/exe-builder).
pub const EXE_OBJECT_TRAPPED: u64 = 4;

/// The object reason of a phase that parked its result in a file beside
/// the object (`OBJECT_PARKED` of @vesper/exe-builder).
pub const EXE_OBJECT_PARKED: u64 = 7;
const EXE_REQUEST_PHASE: &str = "request";
const EXE_INLINE_PHASE: &str = "inline";
const EXE_INLINE_APPLY_PHASE: &str = "inline-apply";
const EXE_MAIN_PHASE: &str = "main";
const EXE_OBJECT_PHASE: &str = "object";
const EXE_GENERICS_PHASE: &str = "generics";
const EXE_BATCHED_OBJECT_PHASE: &str = "object-batched";
const EXE_BATCH_PROTOCOL: &str = "generic-batches-v1";
// What a `generics` run reports (`BATCHES_MORE` and `BATCHES_DONE` of
// @vesper/exe-builder).
const EXE_BATCHES_MORE: &str = "generic-batches-more";
const EXE_BATCHES_DONE: &str = "generic-batches-done";
const EXE_INLINE_SUFFIX: &str = ".inline";
const EXE_WORDS_SUFFIX: &str = ".words";
const EXE_FACTS_SUFFIX: &str = ".facts";
const EXE_INSTANCE_CURSOR_SUFFIX: &str = ".instance-cursor";
const EXE_INSTANCES_SUFFIX: &str = ".instances";

/// The exe builder's phases after `request`, in order (#2931): each is one
/// run of the builder that reads the files the phases before it parked
/// beside the object. A package whose whole build outgrows Stage 2's 4 GiB
/// memory in one run is built this way.
pub const EXE_PHASES: [&str; 8] = [
    "walk",
    "inline-input",
    EXE_INLINE_PHASE,
    EXE_INLINE_APPLY_PHASE,
    "hoist",
    "facts",
    EXE_MAIN_PHASE,
    EXE_OBJECT_PHASE,
];

/// The files the phases park beside the object (`<object><suffix>`).
pub const EXE_PHASE_SUFFIXES: [&str; 7] = [
    ".walk",
    EXE_INLINE_SUFFIX,
    EXE_WORDS_SUFFIX,
    EXE_FACTS_SUFFIX,
    ".main",
    EXE_INSTANCE_CURSOR_SUFFIX,
    EXE_INSTANCES_SUFFIX,
];

// Forward this explicitly because Wasmtime does not inherit host variables.
const EXE_MEMORY_PROFILE: &str = "VESPER_STAGE2_MEMORY_PROFILE";
const EXE_MEMORY_PROFILE_ON: &str = "1";

#[cfg(target_os = "linux")]
fn wait_for_profiled_exe(
    mut child: std::process::Child,
) -> std::io::Result<std::process::ExitStatus> {
    const SAMPLE_INTERVAL: std::time::Duration = std::time::Duration::from_millis(250);
    const REPORT_STEP_KIB: u64 = 128 * 1024;
    let proc_status = format!("/proc/{}/status", child.id());
    let elapsed = std::time::Instant::now();
    let mut reported = 0;
    loop {
        if let Ok(status) = std::fs::read_to_string(&proc_status) {
            let peak = status.lines().find_map(|line| {
                line.strip_prefix("VmHWM:")?
                    .split_whitespace()
                    .next()?
                    .parse::<u64>()
                    .ok()
            });
            if let Some(peak) = peak.filter(|peak| *peak >= reported + REPORT_STEP_KIB) {
                eprintln!(
                    "stage2 memory host_peak_rss_kib={peak} elapsed_ms={}",
                    elapsed.elapsed().as_millis()
                );
                reported = peak;
            }
        }
        if let Some(status) = child.try_wait()? {
            return Ok(status);
        }
        std::thread::sleep(SAMPLE_INTERVAL);
    }
}

#[cfg(not(target_os = "linux"))]
fn wait_for_profiled_exe(
    mut child: std::process::Child,
) -> std::io::Result<std::process::ExitStatus> {
    child.wait()
}

/// The native Stage 2 runner (crates/vesper-stage2-runner) for an exe
/// builder built as a threaded core module (#7626). When set, every exe
/// builder run goes to it instead of the wasmtime CLI: the object phase's
/// `parallel_for` then runs on worker threads.
pub const EXE_RUNNER_ENV: &str = "VESPER_STAGE2_RUNNER";
/// The most worker threads the runner may start for the exe builder: the
/// builder's own pool size (`VESPER_STAGE2_THREADS` when Stage 2 built it).
pub const EXE_RUNNER_THREADS_ENV: &str = "VESPER_STAGE2_RUNNER_THREADS";
const RUNNER_DIR: &str = "--dir";
const RUNNER_ENV: &str = "--env";
const RUNNER_MAX_THREADS: &str = "--max-threads";
const RUNNER_MEMORY_RESERVATION: &str = "--memory-reservation";
// The builder is our own compiler, so a trap is a bug to fix rather than
// a guest to contain. Without epoch checks a threaded module runs about a
// fifth faster (#7168); after a trap the runner still sets the trap flag,
// wakes the pool and stops parked workers, and a busy worker ends when its
// function does.
const RUNNER_NO_EPOCH_INTERRUPTS: &str = "--no-epoch-interrupts";

/// What runs the exe builder: the wasmtime CLI for a component, or the
/// native runner for a threaded core module ([`EXE_RUNNER_ENV`]).
#[derive(Debug, Clone, PartialEq, Eq)]
enum ExeHost {
    Wasmtime,
    Runner { path: PathBuf, threads: String },
}

impl ExeHost {
    fn from_environment(backend: Backend) -> Result<Self, String> {
        Self::select(
            std::env::var_os(EXE_RUNNER_ENV),
            std::env::var(EXE_RUNNER_THREADS_ENV).ok(),
            backend,
        )
    }

    fn select(
        runner: Option<std::ffi::OsString>,
        threads: Option<String>,
        backend: Backend,
    ) -> Result<Self, String> {
        let Some(runner) = runner.filter(|r| !r.is_empty()) else {
            return Ok(Self::Wasmtime);
        };
        // The runner links the Cranelift shim; an SH7 build must not.
        if backend == Backend::Sh7 {
            return Err(format!(
                "{EXE_RUNNER_ENV}: an SH7 exe builder runs on the serial host, not the runner"
            ));
        }
        let threads = threads
            .filter(|t| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            .ok_or_else(|| {
                format!("{EXE_RUNNER_ENV} needs {EXE_RUNNER_THREADS_ENV}, a decimal thread count")
            })?;
        Ok(Self::Runner {
            path: PathBuf::from(runner),
            threads,
        })
    }

    /// The program a failed run is reported against.
    fn program<'a>(&'a self, wasmtime: &'a Path) -> &'a Path {
        match self {
            Self::Wasmtime => wasmtime,
            Self::Runner { path, .. } => path,
        }
    }

    /// A command that runs `builder` with `base` preopened as [`GUEST_ROOT`]
    /// and `env` in its environment; the builder's own arguments follow.
    fn command(
        &self,
        wasmtime: &Path,
        backend: Backend,
        base: &Path,
        env: &[(&str, &str)],
        builder: &Path,
    ) -> Result<Command, String> {
        match self {
            Self::Wasmtime => {
                let mut command =
                    builder_with_reservation(wasmtime, backend, EXE_RESERVATION_BYTES)?;
                if is_precompiled(builder) {
                    command
                        .args(WASMTIME_NO_CACHE)
                        .arg(WASMTIME_ALLOW_PRECOMPILED);
                }
                for (key, value) in env {
                    command.arg("--env").arg(format!("{key}={value}"));
                }
                command
                    .arg("--dir")
                    .arg(format!("{}::{GUEST_ROOT}", base.display()))
                    .args(["--argv0", "exe-builder"])
                    .arg(builder);
                Ok(command)
            }
            Self::Runner { path, threads } => {
                // The runner splits `--dir` at its first `=`.
                let host = base
                    .to_str()
                    .filter(|b| !b.contains('='))
                    .ok_or_else(|| format!("{}: not a runner preopen", base.display()))?;
                let mut command = Command::new(path);
                if cfg!(target_pointer_width = "64") {
                    command
                        .arg(RUNNER_MEMORY_RESERVATION)
                        .arg(MEMORY_RESERVATION_BYTES.to_string());
                }
                command
                    .args([RUNNER_MAX_THREADS, threads])
                    .arg(RUNNER_NO_EPOCH_INTERRUPTS);
                for (key, value) in env {
                    command.arg(RUNNER_ENV).arg(format!("{key}={value}"));
                }
                command
                    .arg(RUNNER_DIR)
                    .arg(format!("{host}={GUEST_ROOT}"))
                    .arg(builder);
                Ok(command)
            }
        }
    }
}

/// One executable object the exe builder makes: `vesper build`'s object
/// for the package's `main`, before the link.
#[derive(Debug, Clone)]
pub struct ExeRequest<'a> {
    pub builder: &'a Path,
    pub wasmtime: &'a Path,
    /// A Loom package directory whose root module defines `main`.
    pub package: &'a Path,
    pub target: &'a str,
    pub object: &'a Path,
    /// Scratch space for the status file and the package's copy.
    pub scratch: &'a Path,
}

/// Set to [`EXE_PRECOMPILE_OFF`], this runs every exe builder phase from the
/// raw module, which Wasmtime then JIT-compiles on each run. Otherwise a
/// build compiles the module once ([`precompile_exe_builder`]).
pub const EXE_PRECOMPILE_ENV: &str = "VESPER_STAGE2_EXE_PRECOMPILE";
/// The value of [`EXE_PRECOMPILE_ENV`] that keeps the raw module.
const EXE_PRECOMPILE_OFF: &str = "0";
/// The file extension of a module `wasmtime compile` wrote.
const PRECOMPILED_EXTENSION: &str = "cwasm";
/// The precompiled exe builder's name in a build's scratch directory.
const EXE_PRECOMPILED_NAME: &str = "vesper-exe-builder.cwasm";
/// Wasmtime's flags for a precompiled module: no compilation cache, and the
/// permission to load a module that was not compiled by this run.
const WASMTIME_NO_CACHE: [&str; 2] = ["-C", "cache=n"];
const WASMTIME_ALLOW_PRECOMPILED: &str = "--allow-precompiled";

fn is_precompiled(builder: &Path) -> bool {
    builder
        .extension()
        .is_some_and(|extension| extension == PRECOMPILED_EXTENSION)
}

/// Compile the exe builder once for the whole build, in the scratch
/// directory, with the memory reservation the phases run it with (Wasmtime
/// refuses a module compiled with other options). One build runs the builder
/// ten to twenty times, and each run of the raw module would compile all of
/// it again.
///
/// The caller has already checked the raw module (`Backend::verify_builder`),
/// so the result carries that provenance. `None` keeps the raw module: on the
/// serial SH7 host and the threaded runner, which load their own formats,
/// when [`EXE_PRECOMPILE_ENV`] turns it off, and when the compile fails (the
/// raw module runs the same, only slower).
fn precompile_exe_builder(r: &ExeRequest<'_>, backend: Backend) -> Option<PathBuf> {
    if is_precompiled(r.builder)
        || std::env::var(EXE_PRECOMPILE_ENV).as_deref() == Ok(EXE_PRECOMPILE_OFF)
        || serial_path(backend).is_some()
        || ExeHost::from_environment(backend).ok()? != ExeHost::Wasmtime
    {
        return None;
    }
    let output = r.scratch.join(EXE_PRECOMPILED_NAME);
    let compiled = std::fs::create_dir_all(r.scratch)
        .map_err(|e| format!("{}: {e}", r.scratch.display()))
        .and_then(|()| discard_previous(&output))
        .and_then(|()| {
            let mut command = Command::new(r.wasmtime);
            command
                .arg("compile")
                .args(WASMTIME_NO_CACHE)
                .args(reservation_args(EXE_RESERVATION_BYTES))
                .arg("-o")
                .arg(&output)
                .arg(r.builder);
            crate::run(&mut command, r.wasmtime)
        });
    match compiled {
        Ok(()) => Some(output),
        Err(e) => {
            eprintln!("the exe builder was not precompiled, running it as is: {e}");
            None
        }
    }
}

/// What the exe builder did with one package.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExeOutcome {
    /// `OBJECT_*` of @vesper/exe-builder, 0 when the object was written.
    pub object: u64,
    /// The front end's or @vesper/native-lib's error when it declined.
    pub error: String,
    /// What the executable links besides the object, in link order: the
    /// libraries a program that calls `.vsys` operations names and the
    /// objects of the packages that provide them (the link plan the exe
    /// builder parks beside the object, [`EXE_LINK_SUFFIX`]).
    pub link: Vec<ExeLinkInput>,
}

/// One link input of a program with `.vsys` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ExeLinkInput {
    /// A library by link name (`-l<name>`), linked statically or not.
    Library { name: String, statically: bool },
    /// A package object: a C or assembly source to compile, or an object.
    Object(PathBuf),
}

/// The file beside the object that holds the link plan
/// (`LINK_SUFFIX` of @vesper/exe-builder): `lib <name> <s|d>` and
/// `obj <path>` lines.
pub const EXE_LINK_SUFFIX: &str = ".link";

const LINK_LIBRARY: &str = "lib ";
const LINK_OBJECT: &str = "obj ";
const LINK_STATIC: &str = "s";
const LINK_DYNAMIC: &str = "d";

/// The link plan of the exe builder, with the object paths it names under
/// [`GUEST_ROOT`] mapped back to `base`.
fn parse_link_plan(text: &str, base: &Path) -> Result<Vec<ExeLinkInput>, String> {
    parse_link_plan_with(text, |path| {
        let guest = Path::new(path)
            .strip_prefix(GUEST_ROOT)
            .map_err(|_| format!("link plan object {path} is not under {GUEST_ROOT}"))?;
        Ok(base.join(guest))
    })
}

fn parse_link_plan_with(
    text: &str,
    object_path: impl Fn(&str) -> Result<PathBuf, String>,
) -> Result<Vec<ExeLinkInput>, String> {
    let mut plan = Vec::new();
    for line in text.lines() {
        if let Some(rest) = line.strip_prefix(LINK_LIBRARY) {
            let (name, mode) = rest
                .rsplit_once(' ')
                .ok_or_else(|| format!("malformed link plan line {line:?}"))?;
            let statically = match mode {
                LINK_STATIC => true,
                LINK_DYNAMIC => false,
                _ => return Err(format!("malformed link plan line {line:?}")),
            };
            plan.push(ExeLinkInput::Library {
                name: name.to_string(),
                statically,
            });
        } else if let Some(path) = line.strip_prefix(LINK_OBJECT) {
            plan.push(ExeLinkInput::Object(object_path(path)?));
        } else {
            return Err(format!("malformed link plan line {line:?}"));
        }
    }
    Ok(plan)
}

/// Missing link sidecars are valid for objects with no recorded link inputs.
fn read_link_plan(path: &Path, base: &Path) -> Result<Vec<ExeLinkInput>, String> {
    match std::fs::read_to_string(path) {
        Ok(text) => parse_link_plan(&text, base).map_err(|e| format!("{}: {e}", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

/// Run the exe builder on one package: one run, and when that run traps
/// in native-lib (Stage 2's memory ran out), the phases after the request
/// it parked, one run each (`EXE_PHASES`). An `Err` is a failure to run it
/// at all (missing CLI, a trap before native-lib, unreadable status).
pub fn build_executable(r: &ExeRequest<'_>) -> Result<ExeOutcome, String> {
    let backend = Backend::from_environment()?;
    backend.verify_builder(r.builder)?;
    let precompiled = precompile_exe_builder(r, backend);
    let request = ExeRequest {
        builder: precompiled.as_deref().unwrap_or(r.builder),
        ..r.clone()
    };
    let r = &request;
    // One copy of the package serves the whole run and every phase after it.
    let package = materialize_exe_package(r)?;
    let whole = run_exe_builder_for(r, None, &package)?;
    if whole.object != EXE_OBJECT_TRAPPED {
        return Ok(whole);
    }
    finish_exe_phases(r, &package, whole)
}

/// Run the shipping front end through lowering and persist its native request.
pub fn park_executable_request(r: &ExeRequest<'_>) -> Result<ExeOutcome, String> {
    Backend::from_environment()?.verify_builder(r.builder)?;
    run_exe_builder(r, Some(EXE_REQUEST_PHASE))
}

fn finish_exe_phases(
    r: &ExeRequest<'_>,
    package: &Path,
    outcome: ExeOutcome,
) -> Result<ExeOutcome, String> {
    let result = run_exe_phases(r, package, outcome);
    for suffix in EXE_PHASE_SUFFIXES {
        remove_exe_sidecar(r.object, suffix);
    }
    result
}

fn run_exe_phases(
    r: &ExeRequest<'_>,
    package: &Path,
    mut outcome: ExeOutcome,
) -> Result<ExeOutcome, String> {
    let mut batches = false;
    for phase in EXE_PHASES {
        if phase == EXE_OBJECT_PHASE && batches {
            outcome = run_exe_instance_batches(r, package)?;
            break;
        }
        outcome = run_exe_builder_for(r, Some(phase), package)?;
        if outcome.object != EXE_OBJECT_PARKED {
            break;
        }
        // These inputs can be hundreds of MiB, and may live on tmpfs.
        let consumed = match phase {
            EXE_INLINE_PHASE => Some(EXE_INLINE_SUFFIX),
            EXE_INLINE_APPLY_PHASE => Some(EXE_WORDS_SUFFIX),
            EXE_MAIN_PHASE => Some(EXE_FACTS_SUFFIX),
            _ => None,
        };
        if let Some(suffix) = consumed {
            remove_exe_sidecar(r.object, suffix);
        }
        if phase == EXE_MAIN_PHASE {
            batches = outcome.error.trim() == EXE_BATCH_PROTOCOL;
        }
    }
    if outcome.object == EXE_OBJECT_PARKED {
        return Err(format!(
            "{}: the last phase parked its result",
            r.object.display()
        ));
    }
    Ok(outcome)
}

fn remove_exe_sidecar(object: &Path, suffix: &str) {
    let _ = std::fs::remove_file(exe_sidecar(object, suffix));
}

fn exe_sidecar(object: &Path, suffix: &str) -> PathBuf {
    let mut path = object.as_os_str().to_owned();
    path.push(suffix);
    PathBuf::from(path)
}

// The `generics` phase until it reports the last batch merged into
// `<object>.instances`: the exe builder reads its own cursor, checks each
// batch and appends it (@vesper/exe-builder `generics_phase`), so the host
// only reruns it. The result is the `object-batched` phase's, or the first
// run that did not park.
fn run_exe_instance_batches(r: &ExeRequest<'_>, package: &Path) -> Result<ExeOutcome, String> {
    // A cursor left by an earlier build would resume the middle of this one.
    remove_exe_sidecar(r.object, EXE_INSTANCE_CURSOR_SUFFIX);
    remove_exe_sidecar(r.object, EXE_INSTANCES_SUFFIX);
    loop {
        let outcome = run_exe_builder_for(r, Some(EXE_GENERICS_PHASE), package)?;
        if outcome.object != EXE_OBJECT_PARKED {
            return Ok(outcome);
        }
        match outcome.error.trim() {
            EXE_BATCHES_MORE => {}
            EXE_BATCHES_DONE => {
                return run_exe_builder_for(r, Some(EXE_BATCHED_OBJECT_PHASE), package);
            }
            other => {
                return Err(format!(
                    "{}: the generics phase answered {other:?}",
                    r.object.display()
                ));
            }
        }
    }
}

/// One run of the exe builder: the whole build, or one phase.
fn run_exe_builder(r: &ExeRequest<'_>, phase: Option<&str>) -> Result<ExeOutcome, String> {
    let package = materialize_exe_package(r)?;
    run_exe_builder_for(r, phase, &package)
}

fn materialize_exe_package(r: &ExeRequest<'_>) -> Result<PathBuf, String> {
    std::fs::create_dir_all(r.scratch).map_err(|e| format!("{}: {e}", r.scratch.display()))?;
    // Regular files only, as for the port builder.
    let copy = crate::copy_package(r.package, &r.scratch.join("input"))?;
    std::fs::canonicalize(&copy).map_err(|e| format!("{}: {e}", copy.display()))
}

fn run_exe_builder_for(
    r: &ExeRequest<'_>,
    phase: Option<&str>,
    package: &Path,
) -> Result<ExeOutcome, String> {
    let status = r.scratch.join("vesper_exe.status");
    discard_previous(&status)?;
    let backend = Backend::from_environment()?;
    if matches!(phase, None | Some(EXE_REQUEST_PHASE)) {
        // Preserve the staged request and plan only between phases.
        discard_previous(&exe_sidecar(r.object, EXE_LINK_SUFFIX))?;
        if backend == Backend::Sh7 {
            discard_previous(r.object)?;
        }
    }
    if let Some(parent) = r.object.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    let outputs = [r.object, status.as_path()]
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
    let host = ExeHost::from_environment(backend)?;
    let program = host.program(r.wasmtime);
    let profile = std::env::var(EXE_MEMORY_PROFILE).as_deref() == Ok(EXE_MEMORY_PROFILE_ON);
    let env: &[(&str, &str)] = if profile {
        &[(EXE_MEMORY_PROFILE, EXE_MEMORY_PROFILE_ON)]
    } else {
        &[]
    };
    let mut command = host.command(r.wasmtime, backend, &base, env, r.builder)?;
    command.arg(guest(package)?).arg(r.target);
    for out in &outputs {
        command.arg(guest(out)?);
    }
    command.args(phase);
    let ran = if profile {
        // Stream guest checkpoints rather than collecting them until exit.
        // The parent may be killed along with the guest by a memory guard.
        eprintln!("stage2 memory run={}", phase.unwrap_or("whole"));
        command
            .spawn()
            .and_then(wait_for_profiled_exe)
            .map_err(|e| format!("{}: {e}", program.display()))
            .and_then(|status| {
                status
                    .success()
                    .then_some(())
                    .ok_or_else(|| format!("{command:?} failed ({status})"))
            })
    } else {
        crate::run(&mut command, program)
    };
    let text = std::fs::read_to_string(&status);
    let mut outcome = match (ran, text) {
        (Ok(()), Ok(text)) => parse_exe_status(&text)
            .ok_or_else(|| format!("{}: malformed status {text:?}", status.display()))?,
        (Ok(()), Err(e)) => return Err(format!("{}: {e}", status.display())),
        // A run that trapped in native-lib (Stage 2's memory ran out)
        // leaves a status naming that.
        (Err(e), Ok(text)) => {
            let Some(mut trapped) =
                parse_exe_status(&text).filter(|o| o.object == EXE_OBJECT_TRAPPED)
            else {
                return Err(e);
            };
            trapped.error = e;
            trapped
        }
        (Err(e), Err(_)) => return Err(e),
    };
    // The request run parks the link plan beside the object; a phase after
    // it leaves it as it was.
    let mut plan_path = r.object.as_os_str().to_owned();
    plan_path.push(EXE_LINK_SUFFIX);
    outcome.link = read_link_plan(Path::new(&plan_path), &base)?;
    backend.verify_link_plan(&outcome.link)?;
    if backend == Backend::Sh7 && outcome.object == BUILT {
        require_output(r.object)?;
    }
    Ok(outcome)
}

/// The exe builder's status file: `object <reason>`, then the error text.
pub fn parse_exe_status(text: &str) -> Option<ExeOutcome> {
    let (line, error) = text.split_once('\n')?;
    let reason = line.strip_prefix(TAG_OBJECT)?.strip_prefix(' ')?;
    Some(ExeOutcome {
        object: reason.parse().ok()?,
        error: error.to_string(),
        link: Vec::new(),
    })
}

/// `vesper build`'s linker on the host.
#[cfg(not(windows))]
const LINKER: &str = "cc";
/// The extension of a package object that needs no compiling, and of a C
/// source (`-O2`).
const PREBUILT_OBJECT: &str = "o";
const C_SOURCE: &str = "c";
const ARCHIVE_SEARCH_PATH: &str = "LIBRARY_PATH";

#[cfg(not(windows))]
fn linked(command: &mut Command) -> Result<(), String> {
    crate::run(command, Path::new(LINKER))
}

#[cfg(windows)]
mod windows_link;
#[cfg(windows)]
pub use windows_link::link_executable;

/// `vesper build`'s link of `object` and the exe builder's link plan
/// (`vsys_commands::link_executable`): compile the package objects first,
/// then link them with the libraries named in the plan.
#[cfg(not(windows))]
pub fn link_executable(
    object: &Path,
    plan: &[ExeLinkInput],
    dir: &Path,
    exe: &Path,
) -> Result<(), String> {
    Backend::from_environment()?.verify_link_plan(plan)?;
    let extension = |file: &Path| file.extension().and_then(|e| e.to_str()).map(str::to_owned);
    let mut objects = Vec::new();
    for (index, input) in plan.iter().enumerate() {
        let ExeLinkInput::Object(file) = input else {
            continue;
        };
        if extension(file).as_deref() == Some(PREBUILT_OBJECT) {
            objects.push(file.clone());
            continue;
        }
        let compiled = absolute(&dir.join(format!("package-object-{index}.o")))?;
        let mut command = Command::new(LINKER);
        let source = if extension(file).as_deref() == Some(C_SOURCE) {
            command.arg("-O2");
            // Included C files (notably BLAKE3) use __FILE__ in assertions.
            // Resolve includes from the staged source's directory without
            // embedding a fresh temporary path in each native executable.
            let source = absolute(file)?;
            command.current_dir(source.parent().ok_or("C source has no directory")?);
            Path::new(".").join(source.file_name().ok_or("C source has no name")?)
        } else {
            file.clone()
        };
        linked(command.arg("-c").arg(source).arg("-o").arg(&compiled))?;
        objects.push(compiled);
    }
    let mut command = Command::new(LINKER);
    command.arg(object).args(&objects).arg("-o").arg(exe);
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        command.arg("-Wl,-adhoc_codesign");
    }
    let search = std::env::var_os(ARCHIVE_SEARCH_PATH).unwrap_or_default();
    let dirs: Vec<_> = std::env::split_paths(&search)
        .filter(|p| !p.as_os_str().is_empty())
        .collect();
    unix_libraries(&mut command, plan, &dirs, cfg!(target_os = "macos"));
    linked(command.arg("-lm"))
}

/// The `-L` directories and library arguments `vesper build` gives a native
/// linker for `plan` (before the closing `-lm`); `macos` says the host's
/// linker links a static library as `-l<name>`.
pub fn unix_libraries(
    command: &mut Command,
    plan: &[ExeLinkInput],
    search: &[PathBuf],
    macos: bool,
) {
    for dir in search {
        command.arg("-L").arg(dir);
    }
    let mut libraries = false;
    for input in plan {
        if let ExeLinkInput::Library { name, statically } = input {
            libraries = true;
            if *statically
                && let Some(archive) = search
                    .iter()
                    .map(|dir| dir.join(format!("lib{name}.a")))
                    .find(|archive| archive.is_file())
            {
                command.arg(archive);
            } else if *statically && !macos {
                command.args(["-Wl,-Bstatic", &format!("-l{name}"), "-Wl,-Bdynamic"]);
            } else {
                command.arg(format!("-l{name}"));
            }
        }
    }
    if libraries && !macos {
        command.args(["-lpthread", "-ldl"]);
    }
}

/// Builds `package` (a directory of regular files holding the declared
/// package files and their dependencies) into the native executable `exe`: the exe
/// builder's object (phased, see [`build_executable`]), then
/// [`link_executable`]. `Err` says why no executable was made, including the
/// exe builder's decline (#2931 front-end trap, native-lib refusals, #2918).
pub fn build_shipped(
    builder: &Path,
    wasmtime: &Path,
    package: &Path,
    target: &str,
    exe: &Path,
    scratch: &Path,
) -> Result<(), String> {
    #[cfg(windows)]
    windows_link::check_target(target)?;
    let object = scratch.join("shipped.o");
    let request = ExeRequest {
        builder,
        wasmtime,
        package,
        target,
        object: &object,
        scratch: &scratch.join("scratch"),
    };
    // Resetting the guest heap does not return its committed pages to
    // Wasmtime. Give the shipping front end and each native phase its own
    // process so their resident memory never has to fit together.
    let backend = Backend::from_environment()?;
    backend.verify_builder(request.builder)?;
    let precompiled = precompile_exe_builder(&request, backend);
    let request = ExeRequest {
        builder: precompiled.as_deref().unwrap_or(request.builder),
        ..request
    };
    let staged = materialize_exe_package(&request)?;
    let parked = run_exe_builder_for(&request, Some(EXE_REQUEST_PHASE), &staged)?;
    let built = if parked.object == EXE_OBJECT_PARKED {
        finish_exe_phases(&request, &staged, parked)?
    } else {
        parked
    };
    if built.object != BUILT {
        return Err(format!(
            "the exe builder declined {} (object reason {}): {}",
            package.display(),
            built.object,
            built.error
        ));
    }
    link_executable(&object, &built.link, scratch, exe)
}

#[cfg(test)]
mod host_tests {
    use super::*;

    const RUNNER: &str = "/tools/vesper-stage2-runner";
    const WORKERS: &str = "3";

    fn args(command: &Command) -> Vec<String> {
        command
            .get_args()
            .map(|a| a.to_string_lossy().into_owned())
            .collect()
    }

    #[test]
    fn no_runner_keeps_the_wasmtime_cli() {
        for runner in [None, Some(std::ffi::OsString::new())] {
            let host = ExeHost::select(runner, None, Backend::Cranelift).unwrap();
            assert_eq!(host, ExeHost::Wasmtime);
        }
    }

    #[test]
    fn only_the_raw_executable_builder_reserves_the_larger_heap() {
        let compiler = builder_command(Path::new("wasmtime"), Backend::Cranelift).unwrap();
        let exe = ExeHost::Wasmtime
            .command(
                Path::new("wasmtime"),
                Backend::Cranelift,
                Path::new("/sandbox"),
                &[],
                Path::new("exe-builder.wasm"),
            )
            .unwrap();
        let expected = |bytes| {
            let mut prefix = vec![String::from("run")];
            prefix.extend(reservation_args(bytes));
            prefix
        };
        assert_eq!(args(&compiler), expected(MEMORY_RESERVATION_BYTES));
        assert!(args(&exe).starts_with(&expected(EXE_RESERVATION_BYTES)));
    }

    #[test]
    fn a_precompiled_executable_builder_is_loaded_without_the_cache() {
        let command = |builder: &str| {
            ExeHost::Wasmtime
                .command(
                    Path::new("wasmtime"),
                    Backend::Cranelift,
                    Path::new("/sandbox"),
                    &[],
                    Path::new(builder),
                )
                .unwrap()
        };
        let load = [
            WASMTIME_NO_CACHE[0],
            WASMTIME_NO_CACHE[1],
            WASMTIME_ALLOW_PRECOMPILED,
        ]
        .map(String::from);
        let precompiled = args(&command("exe-builder.cwasm"));
        assert!(precompiled.windows(3).any(|w| w == load), "{precompiled:?}");
        // The reservation it was compiled with is the one it runs with.
        assert!(
            precompiled.starts_with(&[
                String::from("run"),
                String::from("-O"),
                format!("{MEMORY_RESERVATION_OPTION}={EXE_RESERVATION_BYTES}"),
            ]) || !cfg!(target_pointer_width = "64")
        );
        let raw = args(&command("exe-builder.wasm"));
        assert!(
            !raw.iter().any(|a| a == WASMTIME_ALLOW_PRECOMPILED),
            "{raw:?}"
        );
    }

    fn request<'a>(
        dir: &'a Path,
        wasmtime: &'a Path,
        builder: &'a Path,
        scratch: &'a Path,
    ) -> ExeRequest<'a> {
        ExeRequest {
            builder,
            wasmtime,
            package: dir,
            target: "x86_64-unknown-linux-gnu",
            object: dir,
            scratch,
        }
    }

    #[test]
    fn a_builder_that_cannot_be_precompiled_runs_as_it_is() {
        let dir = tempfile::tempdir().unwrap();
        let builder = dir.path().join("exe-builder.wasm");
        let scratch = dir.path().join("scratch");
        let missing = dir.path().join("missing-runtime");
        let r = request(dir.path(), &missing, &builder, &scratch);
        assert_eq!(precompile_exe_builder(&r, Backend::Cranelift), None);
        // Nothing precompiles a module that is one already.
        let cwasm = dir.path().join("exe-builder.cwasm");
        let r = request(dir.path(), &missing, &cwasm, &scratch);
        assert_eq!(precompile_exe_builder(&r, Backend::Cranelift), None);
    }

    #[test]
    fn the_wasmtime_cli_precompiles_the_executable_builder_it_then_runs() {
        // Needs the pinned CLI: the Bazel test supplies it.
        let Some(wasmtime) = std::env::var_os(WASMTIME_ENV).map(PathBuf::from) else {
            return;
        };
        let dir = tempfile::tempdir().unwrap();
        let builder = dir.path().join("exe-builder.wasm");
        std::fs::write(
            &builder,
            wat::parse_str(r#"(module (memory 1) (func (export "_start")))"#).unwrap(),
        )
        .unwrap();
        let scratch = dir.path().join("scratch");
        let r = request(dir.path(), &wasmtime, &builder, &scratch);
        let compiled = precompile_exe_builder(&r, Backend::Cranelift).unwrap();
        assert_eq!(compiled, scratch.join(EXE_PRECOMPILED_NAME));
        let mut command = ExeHost::Wasmtime
            .command(&wasmtime, Backend::Cranelift, dir.path(), &[], &compiled)
            .unwrap();
        crate::run(&mut command, &wasmtime).unwrap();
    }

    #[test]
    fn a_runner_needs_a_thread_count_and_the_reference_backend() {
        let runner = || Some(std::ffi::OsString::from(RUNNER));
        assert!(ExeHost::select(runner(), None, Backend::Cranelift).is_err());
        assert!(ExeHost::select(runner(), Some("three".into()), Backend::Cranelift).is_err());
        assert!(ExeHost::select(runner(), Some(WORKERS.into()), Backend::Sh7).is_err());
        let host = ExeHost::select(runner(), Some(WORKERS.into()), Backend::Cranelift).unwrap();
        assert_eq!(host.program(Path::new("wasmtime")), Path::new(RUNNER));
    }

    #[test]
    fn the_runner_gets_the_preopen_threads_and_environment_before_the_builder() {
        let host = ExeHost::Runner {
            path: PathBuf::from(RUNNER),
            threads: WORKERS.into(),
        };
        let command = host
            .command(
                Path::new("wasmtime"),
                Backend::Cranelift,
                Path::new("/sandbox/stage"),
                &[(EXE_MEMORY_PROFILE, EXE_MEMORY_PROFILE_ON)],
                Path::new("/sandbox/exe-builder.wasm"),
            )
            .unwrap();
        assert_eq!(command.get_program(), RUNNER);
        let args = args(&command);
        let tail = [
            RUNNER_MAX_THREADS,
            WORKERS,
            RUNNER_NO_EPOCH_INTERRUPTS,
            RUNNER_ENV,
            "VESPER_STAGE2_MEMORY_PROFILE=1",
            RUNNER_DIR,
            "/sandbox/stage=/w",
            "/sandbox/exe-builder.wasm",
        ];
        assert!(args.ends_with(&tail.map(String::from)), "{args:?}");
        if cfg!(target_pointer_width = "64") {
            assert_eq!(
                args[..2],
                [
                    RUNNER_MEMORY_RESERVATION.to_string(),
                    MEMORY_RESERVATION_BYTES.to_string()
                ]
            );
        }
    }

    #[test]
    fn a_runner_preopen_cannot_hold_an_equals_sign() {
        let host = ExeHost::Runner {
            path: PathBuf::from(RUNNER),
            threads: WORKERS.into(),
        };
        let built = host.command(
            Path::new("wasmtime"),
            Backend::Cranelift,
            Path::new("/sandbox/a=b"),
            &[],
            Path::new("/sandbox/exe-builder.wasm"),
        );
        assert!(built.is_err());
    }
}

#[cfg(test)]
mod link_tests {
    use super::*;

    #[test]
    fn new_requests_discard_link_plans_and_later_phases_keep_them() {
        let dir = tempfile::tempdir().unwrap();
        let package = dir.path().join("package");
        std::fs::create_dir(&package).unwrap();
        std::fs::write(package.join("Loom.toml"), "[package]\nname = \"example\"\n").unwrap();
        let object = dir.path().join("out.o");
        let link = dir.path().join("out.o.link");
        let request = ExeRequest {
            builder: &dir.path().join("builder.wasm"),
            wasmtime: &dir.path().join("missing-runtime"),
            package: &package,
            target: "x86_64-unknown-linux-gnu",
            object: &object,
            scratch: &dir.path().join("scratch"),
        };
        for (phase, keeps_plan) in [
            (None, false),
            (Some(EXE_REQUEST_PHASE), false),
            (Some(EXE_PHASES[0]), true),
        ] {
            let previous_plan = "lib prior d\n";
            std::fs::write(&link, previous_plan).unwrap();
            let error = run_exe_builder(&request, phase).unwrap_err();
            assert!(
                error.starts_with(&format!("{}: ", request.wasmtime.display())),
                "{error}"
            );
            if keeps_plan {
                assert_eq!(std::fs::read_to_string(&link).unwrap(), previous_plan);
            } else {
                assert!(!link.exists());
            }
        }
    }

    #[test]
    fn unix_link_plans_resolve_archives_and_use_platform_library_options() {
        let temp = tempfile::tempdir().unwrap();
        let search = [temp.path().to_owned()];
        let archive = temp.path().join("libavailable.a");
        std::fs::write(&archive, []).unwrap();
        let plan = parse_link_plan(
            "lib available s\nlib missing s\nlib shared d\n",
            temp.path(),
        )
        .unwrap();
        for (macos, expected) in [
            (true, vec!["-lmissing", "-lshared"]),
            (
                false,
                vec![
                    "-Wl,-Bstatic",
                    "-lmissing",
                    "-Wl,-Bdynamic",
                    "-lshared",
                    "-lpthread",
                    "-ldl",
                ],
            ),
        ] {
            let mut command = Command::new("cc");
            unix_libraries(&mut command, &plan, &search, macos);
            let args: Vec<_> = command.get_args().collect();
            assert_eq!(args[0], "-L");
            assert_eq!(args[1], temp.path().as_os_str());
            assert_eq!(args[2], archive.as_os_str());
            assert_eq!(args[3..], expected);
        }
    }

    #[cfg(windows)]
    #[test]
    fn windows_shipping_rejects_targets_the_linker_cannot_link() {
        windows_link::check_target("x86_64-pc-windows-msvc").unwrap();
        let target = "aarch64-pc-windows-msvc";
        assert!(
            windows_link::check_target(target)
                .unwrap_err()
                .contains(target)
        );
    }

    #[test]
    fn validates_link_plan_library_modes() {
        let base = Path::new(".");
        assert_eq!(
            parse_link_plan("lib alpha s\nlib beta d\n", base).unwrap(),
            [
                ExeLinkInput::Library {
                    name: "alpha".to_string(),
                    statically: true,
                },
                ExeLinkInput::Library {
                    name: "beta".to_string(),
                    statically: false,
                },
            ]
        );
        assert_eq!(
            parse_link_plan("lib alpha x\n", base).unwrap_err(),
            "malformed link plan line \"lib alpha x\""
        );
    }

    #[test]
    fn distinguishes_missing_and_unreadable_link_plans() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("out.o.link");
        assert!(read_link_plan(&path, dir.path()).unwrap().is_empty());
        std::fs::write(&path, [0xff]).unwrap();
        let error = read_link_plan(&path, dir.path()).unwrap_err();
        assert!(error.starts_with(&format!("{}: ", path.display())));
    }

    const MAIN_C: &str = "int answer(void);\nint main(void) { return answer() == 42 ? 0 : 1; }\n";
    const ANSWER_C: &str = "int answer(void) { return 42; }\n";

    #[cfg(not(windows))]
    #[test]
    fn package_c_includes_do_not_embed_the_staging_directory() {
        const CALLER: &str = "void report(void);\nint main(void) { report(); return 0; }\n";
        const WRAPPER: &str = "#include \"implementation.c\"\n";
        const IMPLEMENTATION: &str = "#include <stdio.h>\nvoid report(void) { puts(__FILE__); }\n";
        let build = || {
            let root = tempfile::tempdir().unwrap();
            let dir = root.path();
            let source = dir.join("source");
            std::fs::create_dir(&source).unwrap();
            let main = dir.join("main.c");
            let wrapper = source.join("wrapper.c");
            std::fs::write(&main, CALLER).unwrap();
            std::fs::write(&wrapper, WRAPPER).unwrap();
            std::fs::write(source.join("implementation.c"), IMPLEMENTATION).unwrap();
            let exe = dir.join("program");
            link_executable(&main, &[ExeLinkInput::Object(wrapper)], dir, &exe).unwrap();
            let output = Command::new(exe).output().unwrap();
            assert!(output.status.success());
            let path = String::from_utf8(output.stdout).unwrap();
            assert!(path.trim().ends_with("implementation.c"));
            path
        };
        assert_eq!(build(), build());
    }

    #[test]
    fn links_an_object_with_a_c_package_object() {
        let scratch = tempfile::tempdir().unwrap();
        let dir = scratch.path();
        let (main_c, answer_c) = (dir.join("main.c"), dir.join("answer.c"));
        std::fs::write(&main_c, MAIN_C).unwrap();
        std::fs::write(&answer_c, ANSWER_C).unwrap();
        let object = dir.join("main.o");
        #[cfg(windows)]
        windows_link::assemble(&main_c, &object).unwrap();
        #[cfg(not(windows))]
        let compiled = match Command::new(LINKER)
            .arg("-c")
            .arg(&main_c)
            .arg("-o")
            .arg(&object)
            .output()
        {
            Ok(output) => output,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                eprintln!("skipped: C compiler '{LINKER}' is not available");
                return;
            }
            Err(error) => panic!("could not invoke C compiler '{LINKER}': {error}"),
        };
        #[cfg(not(windows))]
        assert!(
            compiled.status.success(),
            "C compiler '{LINKER}' could not compile the link fixture ({}):\n{}{}",
            compiled.status,
            String::from_utf8_lossy(&compiled.stdout),
            String::from_utf8_lossy(&compiled.stderr),
        );
        let exe = dir.join("exe");
        let staged_source = std::fs::canonicalize(answer_c).unwrap();
        link_executable(&object, &[ExeLinkInput::Object(staged_source)], dir, &exe).unwrap();
        let status = Command::new(&exe).status().unwrap();
        assert!(status.success());
    }
}
