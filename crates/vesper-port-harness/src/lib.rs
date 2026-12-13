//! Build-script helper for Rust crates with a Vesper port (port wave P0
//! lane 6, #878; build modes and the seed-copy rule from port wave P1
//! lane 2, #899; recipe in `docs/maintenance/porting-a-crate.md`).
//!
//! A crate's `build.rs` calls [`Port::build`]. It gets a C-ABI object for
//! the crate's Vesper reimplementation, archives it into a static library,
//! tells Cargo to link it, sets `cfg(vesper_port)` on the crate, and checks
//! that the committed Rust binding is exactly what the compiler generates
//! for the current source. The crate's public functions then forward to
//! the binding and its unchanged tests run against the Vesper build. The
//! archive also holds the C, assembly and object files that the package
//! closure names in `[package] objects` (manuscript §16.3), compiled with
//! `cc` for the target, so a port that calls a static `.vsys` library a
//! package provides links without a Rust crate for it.
//!
//! The port is a Loom package directory (`Loom.toml` plus `src/**/*.ves`,
//! with path dependencies) or a single `.ves` file. This crate does not
//! link the `vesper` library, so a crate the compiler itself depends on can
//! use it without a Cargo dependency cycle. The object comes from, in
//! order:
//!
//! 1. [`OBJECT_ENV`]: a prebuilt object (Bazel builds it with
//!    `vesper_port_object` and passes it, with the generated binding in
//!    [`GENERATED_BINDING_ENV`], through `build_script_env`). A crate with
//!    several libraries passes one per library, with the library's name in
//!    upper case appended (`VESPER_PORT_OBJECT_DECODER`).
//! 2. [`COMPILER_ENV`]: a `vesper` executable, run as `vesper build --lib`.
//!    CI builds `vesper` once and passes it here.
//!    With [`stage2::BUILDER_ENV`] set, the Stage 2 port builder runs
//!    first, and the compiler only builds the ports it declines.
//! 3. Otherwise the in-tree compiler, built by a nested
//!    `cargo build -p vesper --bin vesper --profile port-compiler` into
//!    `<target dir>/vesper-port-compiler`, so a plain
//!    `cargo test -p <crate>` works with nothing installed.
//!
//! With [`stage2::backend::BACKEND_ENV`] set to `sh7` for qualification,
//! the builder is required and prebuilt, skipped and fallback builds fail.
//!
//! Under `cargo clippy`, or with [`CHECK_ONLY_ENV`] set to `1`, no object
//! is built (nothing links one) and no binding is checked; the crate still
//! gets [`CFG`], so the same code is linted and type-checked.
//!
//! In `build.rs` (under `#[cfg(feature = "vesper-port")]` for a crate whose
//! port is optional):
//!
//! ```no_run
//! vesper_port_harness::Port::new("pilot", "vesper/pilot.ves")
//!     .binding("port/binding.rs")
//!     .rust_types("crate")
//!     .build();
//! ```
use stage2::backend::{BACKEND_ENV, Backend};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::process::Command;

mod nested_build;
pub mod stage2;

/// Set to `1` to rewrite a stale committed binding instead of failing.
pub const BLESS_ENV: &str = "VESPER_PORT_BLESS";
/// Path of a `vesper` executable to compile ports with.
pub const COMPILER_ENV: &str = "VESPER_PORT_COMPILER";
/// Path of a prebuilt port object; no compiler runs.
pub const OBJECT_ENV: &str = "VESPER_PORT_OBJECT";
/// With [`OBJECT_ENV`]: the binding generated for that object, to check.
pub const GENERATED_BINDING_ENV: &str = "VESPER_PORT_GENERATED_BINDING";
/// The `Loom.toml` files (absolute, joined like `PATH`) of packages whose
/// `[package] objects` the port links, for builds where its path
/// dependencies are not beside the crate (Bazel passes execpaths). They add
/// to the package closure found from the source.
pub const OBJECT_PACKAGES_ENV: &str = "VESPER_PORT_OBJECT_PACKAGES";
/// Set on the nested compiler build. A port build script that sees it is
/// inside the compiler's own dependency closure, which the seed-copy rule
/// forbids, and fails instead of recursing.
pub const IN_COMPILER_BUILD_ENV: &str = "VESPER_PORT_IN_COMPILER_BUILD";
/// The cfg [`Port::build`] sets on the crate being built.
pub const CFG: &str = "vesper_port";
/// Set to `1` for a check-only build (`cargo check`): no port is compiled,
/// archived or linked, and no binding is checked. [`Port::build`] still
/// sets [`CFG`], so the crate type-checks as it builds. `cargo clippy`
/// gets the same without it (see [`CLIPPY_ENV`]).
pub const CHECK_ONLY_ENV: &str = "VESPER_PORT_CHECK_ONLY";
/// Set by `cargo clippy` for the whole build, build scripts included.
/// Clippy links nothing, so a port object would go unused; skipping the
/// compile keeps `cargo clippy` on a crate with many ports (vesper-hybrid
/// has one per swapped module) within a cloud session's time. Bazel's
/// clippy targets get prebuilt objects and are unaffected, and every
/// `cargo build` or `cargo test` still compiles the ports and checks the
/// bindings.
pub const CLIPPY_ENV: &str = "CLIPPY_ARGS";
/// The [`CHECK_ONLY_ENV`] value that turns check-only builds on.
const CHECK_ONLY_ON: &str = "1";

/// Whether a build script should skip compiling ports: under
/// `cargo clippy` (`clippy` is [`CLIPPY_ENV`]) or with [`CHECK_ONLY_ENV`]
/// (`check_only`) set to `1`.
pub fn check_only(clippy: Option<&std::ffi::OsStr>, check_only: Option<&str>) -> bool {
    clippy.is_some() || check_only == Some(CHECK_ONLY_ON)
}

/// [`check_only`] for the environment of the running build script.
fn check_only_build() -> bool {
    check_only(
        std::env::var_os(CLIPPY_ENV).as_deref(),
        std::env::var(CHECK_ONLY_ENV).ok().as_deref(),
    )
}

/// Decide whether Cargo will run a Stage 2 builder before resolving any
/// reference compiler, prebuilt library, or check-only shortcut.
fn port_builder(
    backend: Backend,
    library: &str,
    configured: Option<OsString>,
    check_only: bool,
    prebuilt: bool,
) -> Result<Option<PathBuf>, String> {
    let builder = configured.filter(|s| !s.is_empty()).map(PathBuf::from);
    if backend.forbids_fallback() {
        let why = if check_only {
            Some(format!(
                "unset {CHECK_ONLY_ENV} and {CLIPPY_ENV} to compile ports"
            ))
        } else if prebuilt {
            Some("cannot qualify a prebuilt port object".to_owned())
        } else if builder.is_none() {
            Some(format!("set {} to a raw builder", stage2::BUILDER_ENV))
        } else {
            None
        };
        if let Some(why) = why {
            return Err(format!(
                "{BACKEND_ENV}={} for {library}: {why}",
                backend.name()
            ));
        }
    }
    Ok(builder)
}

/// One Vesper library linked into the crate being built.
#[derive(Debug, Clone)]
pub struct Port {
    library: String,
    source: PathBuf,
    binding: Option<PathBuf>,
    types_path: Option<String>,
    edits: Vec<(String, String)>,
    prebuilt: Option<Prebuilt>,
}

/// The prebuilt inputs of one port, given by the build script instead of
/// read from [`OBJECT_ENV`], [`GENERATED_BINDING_ENV`] and
/// [`OBJECT_PACKAGES_ENV`]. A crate with several ports passes each its own,
/// so its build script can build the ports on several threads without
/// setting process-wide environment variables between them.
#[derive(Debug, Clone, Default)]
pub struct Prebuilt {
    /// The object to link instead of compiling the port ([`OBJECT_ENV`]).
    pub object: Option<OsString>,
    /// The binding generated with `object` ([`GENERATED_BINDING_ENV`]).
    pub binding: Option<OsString>,
    /// Extra `Loom.toml` paths whose `[package] objects` are linked
    /// ([`OBJECT_PACKAGES_ENV`]).
    pub object_packages: Option<OsString>,
}

impl Port {
    /// `library` prefixes every symbol (`vesper_<library>_<fn>`); `source`
    /// is the Loom package directory or the `.ves` file, relative to the
    /// crate directory.
    pub fn new(library: &str, source: impl AsRef<Path>) -> Self {
        Self {
            library: library.into(),
            source: source.as_ref().into(),
            binding: None,
            types_path: None,
            edits: Vec::new(),
            prebuilt: None,
        }
    }

    /// Take the prebuilt inputs from `prebuilt` instead of the environment
    /// (a `None` field means none, whatever the environment says).
    pub fn prebuilt(mut self, prebuilt: Prebuilt) -> Self {
        self.prebuilt = Some(prebuilt);
        self
    }

    /// The committed binding module to check (relative to the crate).
    pub fn binding(mut self, path: impl AsRef<Path>) -> Self {
        self.binding = Some(path.as_ref().into());
        self
    }

    /// Implement `Abi` for the crate's own types at `path` (for example
    /// `crate`) instead of declaring binding-local types.
    pub fn rust_types(mut self, path: &str) -> Self {
        self.types_path = Some(path.into());
        self
    }

    /// Replace `from`, which must occur exactly once in the source (for a
    /// package: once across the root package's `.ves` files), with `to`
    /// before compiling. Divergence checks use this to build a deliberately
    /// wrong port from the real source.
    pub fn edit(mut self, from: &str, to: &str) -> Self {
        self.edits.push((from.into(), to.into()));
        self
    }

    /// Build, archive and link the library, and check the binding. Panics
    /// with the compiler's message on any failure, as build scripts do.
    pub fn build(self) {
        if let Err(e) = self.try_build() {
            panic!("vesper-port: {e}");
        }
    }

    /// [`Port::build`] returning the error instead of panicking.
    pub fn try_build(&self) -> Result<(), String> {
        let dir = PathBuf::from(env("CARGO_MANIFEST_DIR")?);
        let out = PathBuf::from(env("OUT_DIR")?);
        let target = env("TARGET")?;
        // A crate with several libraries names each prebuilt object by
        // library: `VESPER_PORT_OBJECT_<LIBRARY>`, then the shared name.
        let suffix = self.library.to_ascii_uppercase().replace('-', "_");
        let object_env = format!("{OBJECT_ENV}_{suffix}");
        let binding_env = format!("{GENERATED_BINDING_ENV}_{suffix}");
        for name in [
            BLESS_ENV,
            COMPILER_ENV,
            OBJECT_ENV,
            GENERATED_BINDING_ENV,
            IN_COMPILER_BUILD_ENV,
            CHECK_ONLY_ENV,
            // So a `cargo build` after `cargo clippy` reruns this script
            // and compiles the ports a clippy run skipped.
            CLIPPY_ENV,
            OBJECT_PACKAGES_ENV,
            stage2::BUILDER_ENV,
            stage2::WASMTIME_ENV,
            stage2::WASMTIME_FALLBACK_ENV,
            stage2::SERIAL_ENV,
            stage2::VERBOSE_ENV,
            BACKEND_ENV,
            &object_env,
            &binding_env,
        ] {
            println!("cargo:rerun-if-env-changed={name}");
        }
        let prebuilt_env = |own: &str, shared: &str| match &self.prebuilt {
            Some(given) if shared == OBJECT_ENV => given.object.clone(),
            Some(given) if shared == GENERATED_BINDING_ENV => given.binding.clone(),
            Some(_) => None,
            None => std::env::var_os(own).or_else(|| std::env::var_os(shared)),
        };
        let backend = Backend::from_environment()?;
        let prebuilt_object = prebuilt_env(&object_env, OBJECT_ENV);
        let check_only = check_only_build();
        let builder = port_builder(
            backend,
            &self.library,
            std::env::var_os(stage2::BUILDER_ENV),
            check_only,
            prebuilt_object.is_some(),
        )?;
        if std::env::var_os(IN_COMPILER_BUILD_ENV).is_some() {
            return Err(format!(
                "{} is port-backed but is being built inside the vesper compiler's own \
                 dependency closure. Crates inside `cargo tree -p vesper -e normal,build` must \
                 depend on the frozen seed package instead (see \"Crates the compiler links\" \
                 in docs/maintenance/porting-a-crate.md).",
                std::env::var("CARGO_PKG_NAME").unwrap_or_default()
            ));
        }
        println!("cargo:rustc-check-cfg=cfg({CFG})");
        println!("cargo:rustc-cfg={CFG}");
        let source = dir.join(&self.source);
        match inputs(&source) {
            Ok(found) => {
                for input in found {
                    println!("cargo:rerun-if-changed={}", input.display());
                }
            }
            // The inputs only drive `rerun-if-changed`. A build that links a
            // prebuilt object or compiles no port needs no source directory,
            // and Bazel's build-script directory has no package beside the
            // crate (a hybrid module that lives in packages/, #6811).
            Err(_) if check_only || prebuilt_object.is_some() => {}
            Err(e) => return Err(e),
        }
        if check_only {
            return Ok(());
        }
        let extension = if target.contains("windows") {
            "obj"
        } else {
            "o"
        };
        let object = out.join(format!("vesper_{}.{extension}", self.library));
        let generated = match prebuilt_object {
            Some(prebuilt) => {
                if !self.edits.is_empty() {
                    return Err(format!(
                        "{OBJECT_ENV} names a prebuilt object, so source edits cannot apply; \
                         build the divergent object with `vesper_port_object(edits = ...)`"
                    ));
                }
                let prebuilt = PathBuf::from(prebuilt);
                println!("cargo:rerun-if-changed={}", prebuilt.display());
                std::fs::copy(&prebuilt, &object)
                    .map_err(|e| format!("{}: {e}", prebuilt.display()))?;
                let generated =
                    prebuilt_env(&binding_env, GENERATED_BINDING_ENV).map(PathBuf::from);
                if let Some(path) = &generated {
                    println!("cargo:rerun-if-changed={}", path.display());
                }
                generated
            }
            None => {
                let input = prepare_source(&source, &out.join("edited"), &self.edits)?;
                let binding = out.join(format!("vesper_{}_binding.rs", self.library));
                let interface = out.join(format!("vesper_{}.json", self.library));
                if let Some(builder) = builder {
                    println!("cargo:rerun-if-changed={}", builder.display());
                    let host = stage2::builder_host()?;
                    if backend == Backend::Sh7 && std::env::var_os(stage2::SERIAL_ENV).is_some() {
                        println!("cargo:rerun-if-changed={}", host.display());
                    }
                    let request = stage2::Request {
                        builder: &builder,
                        wasmtime: &host,
                        package: &input,
                        library: &self.library,
                        target: &target,
                        object: &object,
                        interface: &interface,
                        binding: &binding,
                        rust_types: self.types_path.as_deref(),
                        scratch: &out.join("stage2"),
                    };
                    if self.stage2_built(&request, &out, backend)? {
                        return self.finish(&dir, &source, &target, &object, Some(binding));
                    }
                }
                let compiler = compiler()?;
                let mut command = Command::new(&compiler);
                command
                    .args(["build", "--lib", "--lib-name", &self.library, "--target"])
                    .arg(&target)
                    .arg(&input)
                    .arg("-o")
                    .arg(&object)
                    .arg("--interface")
                    .arg(&interface)
                    .arg("--rust-binding")
                    .arg(&binding);
                if let Some(types) = &self.types_path {
                    command.args(["--rust-types", types]);
                }
                // The CPU features the Rust half is compiled for (baseline
                // by default, every host feature under
                // `-C target-cpu=native`): the port's object uses the same.
                // x86-64's baseline list adds nothing, so a default build
                // runs the same command as before.
                if let Ok(features) = std::env::var("CARGO_CFG_TARGET_FEATURE")
                    && features
                        .split(',')
                        .any(|f| !matches!(f, "" | "fxsr" | "sse" | "sse2" | "x87"))
                {
                    command.arg("--target-features").arg(features);
                }
                run(&mut command, &compiler)?;
                Some(binding)
            }
        };
        self.finish(&dir, &source, &target, &object, generated)
    }

    /// False only when the selected backend allows a fallback.
    fn stage2_built(
        &self,
        request: &stage2::Request<'_>,
        out: &Path,
        backend: Backend,
    ) -> Result<bool, String> {
        let outcome = stage2::build_cached(request, &out.join("vesper-port-cas"), backend);
        let built = matches!(outcome, Ok(o) if o.built());
        if !built && backend.forbids_fallback() {
            return Err(format!(
                "the Stage 2 port builder did not build {} and {} forbids leaving it to the \
                 Rust compiler: {outcome:?}",
                self.library, BACKEND_ENV
            ));
        }
        if !built && std::env::var(stage2::VERBOSE_ENV).as_deref() == Ok("1") {
            println!(
                "cargo:warning=vesper-port: the Stage 2 port builder left {} to the Rust compiler: {outcome:?}",
                self.library
            );
        }
        Ok(built)
    }

    /// Check the binding and archive the object (the steps after either
    /// compiler).
    fn finish(
        &self,
        dir: &Path,
        source: &Path,
        target: &str,
        object: &Path,
        generated: Option<PathBuf>,
    ) -> Result<(), String> {
        if let Some(binding) = &self.binding {
            let path = dir.join(binding);
            println!("cargo:rerun-if-changed={}", path.display());
            match generated {
                Some(generated) => {
                    let expected = std::fs::read_to_string(&generated)
                        .map_err(|e| format!("{}: {e}", generated.display()))?;
                    check_binding(&path, &expected)?;
                }
                None => println!(
                    "cargo:warning={} was not checked: {OBJECT_ENV} is set without {GENERATED_BINDING_ENV}",
                    path.display()
                ),
            }
        }
        // The port object and the C, assembly and object files the
        // closure's packages name in `[package] objects` (manuscript
        // §16.3), which provide the static `.vsys` libraries it calls: one
        // archive, so the linker finds them after the port's references.
        let mut build = cc::Build::new();
        build
            .object(object)
            .cargo_metadata(true)
            .opt_level(2)
            .warnings(false);
        let object_packages = match &self.prebuilt {
            Some(given) => given.object_packages.clone(),
            None => std::env::var_os(OBJECT_PACKAGES_ENV),
        };
        for file in closure_objects(source, target, object_packages.unwrap_or_default())? {
            println!("cargo:rerun-if-changed={}", file.display());
            // MSVC `cl.exe` rejects `\\?\` verbatim prefixes from `canonicalize`.
            let cc_file = strip_verbatim_prefix(&file);
            if cc_file.extension().is_some_and(|e| e == "o" || e == "obj") {
                build.object(&cc_file);
            } else {
                build.file(&cc_file);
            }
        }
        build
            .try_compile(&format!("vesper_{}", self.library))
            .map_err(|e| e.to_string())?;
        Ok(())
    }
}

fn strip_verbatim_prefix(path: &Path) -> PathBuf {
    #[cfg(windows)]
    if let Some(stripped) = path.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        return PathBuf::from(stripped);
    }
    path.to_path_buf()
}

/// The `.vsys` targets (`@TARGET@`, `@OS@`, `@ARCH@` in a per-target
/// manifest path, as in `vesper::packages::VSYS_TARGETS`).
const TARGETS: [(&str, &str, &str); 5] = [
    ("x86_64-unknown-linux-gnu", "linux", "x86_64"),
    ("aarch64-unknown-linux-gnu", "linux", "aarch64"),
    ("aarch64-apple-darwin", "macos", "aarch64"),
    ("x86_64-pc-windows-msvc", "windows", "x86_64"),
    ("riscv64gc-unknown-linux-gnu", "linux", "riscv64"),
];

/// The `.vsys` target of a Rust target triple, by architecture and
/// operating system as `vesper::packages::vsys_target` picks it, so
/// `x86_64-unknown-linux-musl` builds the `x86_64-unknown-linux-gnu` files.
fn vsys_target(target: &str) -> Option<(&'static str, &'static str, &'static str)> {
    let arch = target.split('-').next()?;
    let os = if target.contains("-linux") {
        "linux"
    } else if target.contains("-apple-darwin") || target.contains("-apple-macos") {
        "macos"
    } else if target.contains("-windows") {
        "windows"
    } else {
        return None;
    };
    let arch = match arch {
        "x86_64" => "x86_64",
        "aarch64" | "arm64" => "aarch64",
        "riscv64gc" | "riscv64" => "riscv64",
        _ => return None,
    };
    TARGETS.iter().copied().find(|t| t.1 == os && t.2 == arch)
}

/// The `[package] objects` entries of the package at `dir`, as written.
fn manifest_objects(dir: &Path) -> Result<Vec<String>, String> {
    let manifest = dir.join("Loom.toml");
    let text =
        std::fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let value: toml::Table =
        toml::from_str(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;
    Ok(value
        .get("package")
        .and_then(|p| p.get("objects"))
        .and_then(|o| o.as_array())
        .map(|a| {
            a.iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default())
}

fn expand(entry: &str, (triple, os, arch): (&str, &str, &str)) -> String {
    entry
        .replace("@TARGET@", triple)
        .replace("@OS@", os)
        .replace("@ARCH@", arch)
}

/// The files the `[package] objects` of the port's package closure name
/// for the Rust `target`, in closure order: a per-target entry
/// (`@TARGET@`, `@OS@`, `@ARCH@`) gives the target's file when it has one.
/// A `.ves` file source has none. The packages whose manifests
/// [`OBJECT_PACKAGES_ENV`] names come after the closure. The compiler
/// checks the entries themselves when it loads the packages.
pub fn package_objects(source: &Path, target: &str) -> Result<Vec<PathBuf>, String> {
    closure_objects(
        source,
        target,
        std::env::var_os(OBJECT_PACKAGES_ENV).unwrap_or_default(),
    )
}

/// [`package_objects`] with the [`OBJECT_PACKAGES_ENV`] value given.
fn closure_objects(
    source: &Path,
    target: &str,
    object_packages: OsString,
) -> Result<Vec<PathBuf>, String> {
    if !is_package(source) {
        return Ok(Vec::new());
    }
    let mut packages = package_closure(source)?;
    for manifest in std::env::split_paths(&object_packages) {
        // An empty value (or entry) names nothing.
        if manifest.as_os_str().is_empty() {
            continue;
        }
        let dir = manifest.parent().ok_or_else(|| {
            format!(
                "{OBJECT_PACKAGES_ENV}: {} is not a Loom.toml",
                manifest.display()
            )
        })?;
        let dir = std::fs::canonicalize(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        println!("cargo:rerun-if-changed={}", dir.display());
        if !packages.contains(&dir) {
            packages.push(dir);
        }
    }
    let mut out = Vec::new();
    for package in packages {
        let entries = manifest_objects(&package)?;
        if entries.is_empty() {
            continue;
        }
        let Some(t) = vsys_target(target) else {
            return Err(format!(
                "{}: `[package] objects` have no target for {target}",
                package.display()
            ));
        };
        for entry in entries {
            let file = package.join(expand(&entry, t));
            if file.is_file() {
                out.push(file);
            } else if expand(&entry, ("", "", "")) == entry {
                return Err(format!("{}: no such object file", file.display()));
            }
        }
    }
    Ok(out)
}

/// Compare a committed binding with the generated text (line endings
/// normalized, so a CRLF checkout still matches). With [`BLESS_ENV`] set
/// to `1`, a stale file is rewritten instead.
pub fn check_binding(path: &Path, expected: &str) -> Result<(), String> {
    let current = std::fs::read_to_string(path).unwrap_or_default();
    let expected = expected.replace("\r\n", "\n");
    if current.replace("\r\n", "\n") == expected {
        return Ok(());
    }
    if std::env::var(BLESS_ENV).as_deref() == Ok("1") {
        if Backend::from_environment()? == Backend::Sh7 {
            return Err(format!(
                "cannot rewrite {} during SH7 qualification",
                path.display()
            ));
        }
        return std::fs::write(path, expected).map_err(|e| format!("{}: {e}", path.display()));
    }
    Err(format!(
        "{} is stale: it differs from the binding the compiler generates for the current Vesper source. \
         Rerun the build with {BLESS_ENV}=1 to rewrite it, then review the diff.",
        path.display()
    ))
}

/// True when `path` is a Loom package directory.
pub fn is_package(path: &Path) -> bool {
    path.is_dir() && path.join("Loom.toml").is_file()
}

/// The directory of a package's Stage 2 override modules
/// (packages/vesper-stage2/src/loader.ves `OVERRIDE_DIR`).
const STAGE2_OVERRIDE_DIR: &str = "stage2-override";

/// Appends to `deps` the package directories `dir`'s Loom.toml depends on
/// by path.
fn manifest_deps(dir: &Path, deps: &mut Vec<PathBuf>) -> Result<(), String> {
    let manifest = dir.join("Loom.toml");
    let text =
        std::fs::read_to_string(&manifest).map_err(|e| format!("{}: {e}", manifest.display()))?;
    let value: toml::Table =
        toml::from_str(&text).map_err(|e| format!("{}: {e}", manifest.display()))?;
    if let Some(table) = value.get("dependencies").and_then(|d| d.as_table()) {
        for spec in table.values() {
            if let Some(path) = spec.get("path").and_then(|p| p.as_str()) {
                let dep = dir.join(path);
                if dep.join("Loom.toml").is_file() {
                    deps.push(dep);
                }
            }
        }
    }
    Ok(())
}

/// The directories under `root` (a package's override directory) that hold
/// a Loom.toml, in path order.
fn override_dirs(root: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out = Vec::new();
    let mut todo = vec![root.to_path_buf()];
    while let Some(dir) = todo.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        if dir.join("Loom.toml").is_file() {
            out.push(dir.clone());
        }
        for entry in entries {
            let path = entry.map_err(|e| format!("{}: {e}", dir.display()))?.path();
            if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) {
                todo.push(path);
            }
        }
    }
    out.sort();
    Ok(out)
}

/// The package at `dir` and its path-dependency closure, as canonical
/// directories, root first. Dependencies without a `path` and path
/// dependencies that do not exist (optional ones) are skipped; the compiler
/// reports them if they matter.
pub fn package_closure(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let mut out: Vec<PathBuf> = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    while let Some(next) = todo.pop() {
        let canonical =
            std::fs::canonicalize(&next).map_err(|e| format!("{}: {e}", next.display()))?;
        if out.contains(&canonical) {
            continue;
        }
        let mut deps = Vec::new();
        manifest_deps(&canonical, &mut deps)?;
        // A Stage 2 override directory's manifest adds the packages its
        // modules use (packages/vesper-stage2/src/loader.ves `override_deps`).
        for dir in override_dirs(&canonical.join(STAGE2_OVERRIDE_DIR))? {
            manifest_deps(&dir, &mut deps)?;
        }
        out.push(canonical);
        // Reverse, so dependencies are visited in manifest order.
        todo.extend(deps.into_iter().rev());
    }
    Ok(out)
}

/// The paths a port build reads, for `cargo:rerun-if-changed`: the file
/// itself, or every package directory in the closure (Cargo rescans a
/// directory, so new modules are noticed too).
pub fn inputs(source: &Path) -> Result<Vec<PathBuf>, String> {
    if is_package(source) {
        package_closure(source)
    } else if source.is_file() {
        Ok(vec![source.to_path_buf()])
    } else {
        Err(format!(
            "{}: not a .ves file or a directory with a Loom.toml",
            source.display()
        ))
    }
}

/// The compiler input with `edits` applied. Without edits it is `source`
/// unchanged. With edits, `source` (a file, or a package and its path
/// dependencies with their relative layout) is copied under `scratch`,
/// each edit is applied where it occurs exactly once (in the file, or
/// across the root package's `.ves` files, or when none of those holds it,
/// across its path dependencies' `.ves` files), and the copy is returned.
pub fn prepare_source(
    source: &Path,
    scratch: &Path,
    edits: &[(String, String)],
) -> Result<PathBuf, String> {
    if edits.is_empty() {
        return Ok(source.to_path_buf());
    }
    if scratch.exists() {
        std::fs::remove_dir_all(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    }
    if !is_package(source) {
        let mut text =
            std::fs::read_to_string(source).map_err(|e| format!("{}: {e}", source.display()))?;
        for (from, to) in edits {
            if text.matches(from.as_str()).count() != 1 {
                return Err(format!(
                    "edit '{from}' must occur exactly once in {}",
                    source.display()
                ));
            }
            text = text.replacen(from.as_str(), to, 1);
        }
        let name = source.file_name().ok_or("source has no file name")?;
        let copy = scratch.join(name);
        write(&copy, &text)?;
        return Ok(copy);
    }
    let (root, root_files, dependency_files) = copy_closure(source, scratch)?;
    for (from, to) in edits {
        let mut hits = edit_hits(&root_files, from)?;
        if hits.is_empty() {
            hits = edit_hits(&dependency_files, from)?;
        }
        match hits.as_slice() {
            [(file, text, 1)] => write(file, &text.replacen(from.as_str(), to, 1))?,
            _ => {
                return Err(format!(
                    "edit '{from}' must occur exactly once in the .ves files of {}",
                    source.display()
                ));
            }
        }
    }
    Ok(root)
}

/// The files of `files` that contain `from`, each with its text and the
/// number of occurrences.
fn edit_hits(files: &[PathBuf], from: &str) -> Result<Vec<(PathBuf, String, usize)>, String> {
    let mut hits = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(file).map_err(|e| format!("{}: {e}", file.display()))?;
        let n = text.matches(from).count();
        if n > 0 {
            hits.push((file.clone(), text, n));
        }
    }
    Ok(hits)
}

/// A copy of the package at `source` and its path dependencies, with their
/// relative layout, under `scratch`, made of regular files (symlinks
/// followed): the copy's root package, and its `.ves` files. The Stage 2
/// port builder reads its input through a WASI preopen, which refuses the
/// absolute symlinks of Bazel's sandboxes and runfiles.
pub fn copy_package(source: &Path, scratch: &Path) -> Result<PathBuf, String> {
    if scratch.exists() {
        std::fs::remove_dir_all(scratch).map_err(|e| format!("{}: {e}", scratch.display()))?;
    }
    Ok(copy_closure(source, scratch)?.0)
}

type ClosureCopy = (PathBuf, Vec<PathBuf>, Vec<PathBuf>);

fn copy_closure(source: &Path, scratch: &Path) -> Result<ClosureCopy, String> {
    let closure = package_closure(source)?;
    let base = common_ancestor(&closure);
    let mut root_files = Vec::new();
    let mut dependency_files = Vec::new();
    for (i, package) in closure.iter().enumerate() {
        let rel = package.strip_prefix(&base).unwrap_or(package);
        let copy = scratch.join(rel);
        copy_file(&package.join("Loom.toml"), &copy.join("Loom.toml"))?;
        // The `.vsys` files a manifest names (`[package] vsys`) sit beside it.
        for entry in
            std::fs::read_dir(package).map_err(|e| format!("{}: {e}", package.display()))?
        {
            let path = entry
                .map_err(|e| format!("{}: {e}", package.display()))?
                .path();
            if path.is_file() && path.extension().is_some_and(|e| e == "vsys") {
                copy_file(&path, &copy.join(path.file_name().unwrap_or_default()))?;
            }
        }
        // So are the files its `[package] objects` name, for every target.
        for entry in manifest_objects(package)? {
            for t in TARGETS {
                let file = package.join(expand(&entry, t));
                if file.is_file() {
                    copy_file(&file, &copy.join(expand(&entry, t)))?;
                }
            }
        }
        let mut files = Vec::new();
        if package.join("src").is_dir() {
            walk(&package.join("src"), &mut files)?;
        }
        // And the text its sources `include_str` from beside `src/`, such
        // as @vesper/preludes' `preludes/` (#2285).
        for dir in data_dirs(package)? {
            walk(&dir, &mut files)?;
        }
        for file in files {
            let target = copy.join(file.strip_prefix(package).unwrap_or(&file));
            copy_file(&file, &target)?;
            if file.extension().is_some_and(|e| e == "ves") {
                if i == 0 {
                    root_files.push(target);
                } else {
                    dependency_files.push(target);
                }
            }
        }
    }
    let root = closure[0].strip_prefix(&base).unwrap_or(&closure[0]);
    Ok((scratch.join(root), root_files, dependency_files))
}

/// The directories of `package` besides `src/` that `include_str` may read:
/// every one that is not hidden, not a build output and not a package of its
/// own.
fn data_dirs(package: &Path) -> Result<Vec<PathBuf>, String> {
    let mut dirs = Vec::new();
    for entry in std::fs::read_dir(package).map_err(|e| format!("{}: {e}", package.display()))? {
        let path = entry
            .map_err(|e| format!("{}: {e}", package.display()))?
            .path();
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with('.') || name == "src" || name == "target" {
            continue;
        }
        // `metadata` follows symlinks (Bazel runfiles are symlink trees).
        if std::fs::metadata(&path).is_ok_and(|m| m.is_dir()) && !path.join("Loom.toml").exists() {
            dirs.push(path);
        }
    }
    dirs.sort();
    Ok(dirs)
}

pub(crate) fn common_ancestor(paths: &[PathBuf]) -> PathBuf {
    let mut base = paths[0].clone();
    while !paths.iter().all(|p| p.starts_with(&base)) {
        if !base.pop() {
            break;
        }
    }
    base
}

fn walk(dir: &Path, out: &mut Vec<PathBuf>) -> Result<(), String> {
    let mut entries: Vec<_> = std::fs::read_dir(dir)
        .map_err(|e| format!("{}: {e}", dir.display()))?
        .collect::<Result<_, _>>()
        .map_err(|e| format!("{}: {e}", dir.display()))?;
    entries.sort_by_key(|e| e.file_name());
    for entry in entries {
        let path = entry.path();
        // `metadata` follows symlinks (Bazel runfiles are symlink trees).
        let kind = std::fs::metadata(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        if kind.is_dir() {
            walk(&path, out)?;
        } else if kind.is_file() {
            out.push(path);
        }
    }
    Ok(())
}

fn copy_file(from: &Path, to: &Path) -> Result<(), String> {
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::copy(from, to)
        .map(|_| ())
        .map_err(|e| format!("{}: {e}", from.display()))
}

pub(crate) fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The workspace root: the nearest ancestor of the crate being built whose
/// `Cargo.toml` declares `[workspace]`. Found at run time, because compiled
/// code must not embed build paths (`env!("CARGO_MANIFEST_DIR")`).
fn repository() -> Result<PathBuf, String> {
    let crate_dir = std::fs::canonicalize(env("CARGO_MANIFEST_DIR")?)
        .map_err(|e| format!("CARGO_MANIFEST_DIR: {e}"))?;
    crate_dir
        .ancestors()
        .find(|dir| {
            std::fs::read_to_string(dir.join("Cargo.toml"))
                .is_ok_and(|text| text.lines().any(|l| l.trim() == "[workspace]"))
        })
        .map(Path::to_path_buf)
        .ok_or_else(|| format!("no [workspace] Cargo.toml above {}", crate_dir.display()))
}

/// The `vesper` executable: [`COMPILER_ENV`], or the in-tree compiler built
/// by a nested Cargo build (see the crate documentation).
/// The `vesper` executable ports are compiled with: [`COMPILER_ENV`], else
/// the one built from this repository (a no-op build when fresh). Crates
/// that also run it, such as `vesper-sim-session`, call this from build.rs.
pub fn compiler() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(COMPILER_ENV) {
        let path = PathBuf::from(path);
        if !path.is_file() {
            return Err(format!(
                "{COMPILER_ENV}={} is not a file; build it with `cargo build --bin vesper`",
                path.display()
            ));
        }
        println!("cargo:rerun-if-changed={}", path.display());
        return Ok(path);
    }
    let root = repository()?;
    let target_dir = match std::env::var_os("CARGO_TARGET_DIR") {
        Some(dir) => root.join(dir),
        None => root.join("target"),
    }
    .join("vesper-port-compiler");
    // Rebuild when the host tool or its local dependency closure changes.
    for input in [
        "src",
        "Cargo.lock",
        "packages/vesper-preludes/preludes",
        "lean/RewriteWitness.lean",
        "lean/StylusAndLintSafety.lean",
        "tools/proof-audit/Audit.lean",
    ] {
        println!("cargo:rerun-if-changed={}", root.join(input).display());
    }
    watch_compiler_dependencies(&root)?;
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    // An explicit host triple: the compiler runs here, whatever target the
    // outer build (or CARGO_BUILD_TARGET) selects, and its path is then
    // always `<target dir>/<host>/<profile>`.
    const PROFILE: &str = "port-compiler";
    let host = env("HOST")?;
    let mut command = Command::new(&cargo);
    command
        .current_dir(&root)
        .args(["build", "--locked", "-p", "vesper", "--bin", "vesper"])
        .args(["--profile", PROFILE, "--target", &host])
        .arg("--target-dir")
        .arg(&target_dir)
        .env(IN_COMPILER_BUILD_ENV, "1")
        // Flags the outer build chose for its own target, not this host tool.
        .env_remove("CARGO_ENCODED_RUSTFLAGS")
        .env_remove("CARGO_TARGET_DIR");
    if std::env::var_os("CLIPPY_ARGS").is_some() {
        // The host compiler is a build dependency of the linted package.
        command
            .env_remove("CLIPPY_ARGS")
            .env_remove("RUSTC_WORKSPACE_WRAPPER");
    }
    nested_build::run_alone(&mut command, Path::new(&cargo), &target_dir)?;
    let exe = format!("vesper{}", std::env::consts::EXE_SUFFIX);
    Ok(target_dir.join(host).join(PROFILE).join(exe))
}

/// Cargo resolves registry dependencies from the lockfile. Watch the local
/// packages reached by normal or build dependencies, including target-specific
/// and inherited workspace dependencies. Dev dependencies do not build the
/// host compiler.
fn watch_compiler_dependencies(root: &Path) -> Result<(), String> {
    use std::collections::BTreeSet;

    fn read_manifest(path: &Path) -> Result<toml::Table, String> {
        let source =
            std::fs::read_to_string(path).map_err(|e| format!("{}: {e}", path.display()))?;
        toml::from_str(&source).map_err(|e| format!("{}: {e}", path.display()))
    }

    let root = root
        .canonicalize()
        .map_err(|e| format!("{}: {e}", root.display()))?;
    let manifest = root.join("Cargo.toml");
    println!("cargo:rerun-if-changed={}", manifest.display());
    let workspace = read_manifest(&manifest)?;
    let inherited = workspace
        .get("workspace")
        .and_then(|w| w.get("dependencies"));
    let mut paths = vec![root.clone()];
    let mut seen = BTreeSet::new();
    while let Some(dir) = paths.pop() {
        if !seen.insert(dir.clone()) {
            continue;
        }
        let member = if dir == root {
            &workspace
        } else {
            println!("cargo:rerun-if-changed={}", dir.display());
            &read_manifest(&dir.join("Cargo.toml"))?
        };
        let targets = member.get("target").and_then(toml::Value::as_table);
        let tables = std::iter::once(member).chain(
            targets
                .into_iter()
                .flat_map(|t| t.values().filter_map(toml::Value::as_table)),
        );
        for table in tables {
            for key in ["dependencies", "build-dependencies"] {
                let Some(deps) = table.get(key).and_then(toml::Value::as_table) else {
                    continue;
                };
                for (name, spec) in deps {
                    let (spec, base) =
                        if spec.get("workspace").and_then(toml::Value::as_bool) == Some(true) {
                            (inherited.and_then(|d| d.get(name)), &root)
                        } else {
                            (Some(spec), &dir)
                        };
                    if let Some(path) = spec
                        .and_then(|d| d.get("path"))
                        .and_then(toml::Value::as_str)
                    {
                        let path = base.join(path);
                        paths.push(
                            path.canonicalize()
                                .map_err(|e| format!("{}: {e}", path.display()))?,
                        );
                    }
                }
            }
        }
    }
    Ok(())
}

pub(crate) fn run(command: &mut Command, program: &Path) -> Result<(), String> {
    let output = command
        .output()
        .map_err(|e| format!("{}: {e}", program.display()))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "{:?} failed ({}):\n{}{}",
        command,
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    ))
}

fn env(name: &str) -> Result<String, String> {
    std::env::var(name).map_err(|_| format!("{name} is not set; call Port::build from build.rs"))
}

#[cfg(test)]
mod tests {
    use super::{Backend, check_only, port_builder, vsys_target};

    #[test]
    fn sh7_requires_a_builder_for_every_port_including_unlisted_ones() {
        let builder = || Some("builder.wasm".into());
        for library in ["pilot", "unlisted"] {
            for (configured, check_only, prebuilt) in [
                (None, false, false),
                (Some("".into()), false, false),
                (builder(), true, false),
                (builder(), false, true),
            ] {
                let error = port_builder(
                    Backend::Sh7,
                    library,
                    configured.clone(),
                    check_only,
                    prebuilt,
                )
                .unwrap_err();
                assert!(error.contains(library), "{error}");
                port_builder(
                    Backend::Cranelift,
                    library,
                    configured,
                    check_only,
                    prebuilt,
                )
                .unwrap();
            }
            assert!(
                port_builder(Backend::Sh7, library, builder(), false, false)
                    .unwrap()
                    .is_some()
            );
        }
    }

    #[test]
    fn clippy_and_the_check_only_flag_skip_port_builds() {
        let clippy = std::ffi::OsStr::new("[]");
        assert!(check_only(Some(clippy), None));
        assert!(check_only(Some(clippy), Some("0")));
        assert!(check_only(None, Some("1")));
        assert!(!check_only(None, None));
        assert!(!check_only(None, Some("0")));
        assert!(!check_only(None, Some("")));
    }

    #[test]
    fn rust_targets_map_to_vsys_targets_by_arch_and_os() {
        for (rust, vsys) in [
            ("x86_64-unknown-linux-gnu", Some("x86_64-unknown-linux-gnu")),
            (
                "x86_64-unknown-linux-musl",
                Some("x86_64-unknown-linux-gnu"),
            ),
            (
                "aarch64-unknown-linux-musl",
                Some("aarch64-unknown-linux-gnu"),
            ),
            ("aarch64-apple-darwin", Some("aarch64-apple-darwin")),
            ("x86_64-pc-windows-msvc", Some("x86_64-pc-windows-msvc")),
            ("x86_64-apple-darwin", None),
            (
                "riscv64gc-unknown-linux-gnu",
                Some("riscv64gc-unknown-linux-gnu"),
            ),
            ("riscv64gc-unknown-none-elf", None),
        ] {
            assert_eq!(vsys_target(rust).map(|t| t.0), vsys, "{rust}");
        }
    }
}
