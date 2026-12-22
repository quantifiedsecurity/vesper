//! Build-script helper of the Warp and Cranelift oracle crates, which link
//! Vesper libraries into Rust.
//!
//! A crate's `build.rs` calls [`Port::build`]. It runs the `vesper`
//! executable that [`COMPILER_ENV`] names as `vesper build --lib`, archives
//! the object into a static library, tells Cargo to link it, sets
//! `cfg(vesper_port)` on the crate, and checks that the committed Rust
//! binding is exactly what the compiler generates for the current source.
//! The archive also holds the C, assembly and object files that the package
//! closure names in `[package] objects` (manuscript §16.3), compiled with
//! `cc` for the target.
//!
//! The port is a Loom package directory (`Loom.toml` plus `src/**/*.ves`,
//! with path dependencies) or a single `.ves` file.
//!
//! Under `cargo clippy`, or with [`CHECK_ONLY_ENV`] set to `1`, no object
//! is built (nothing links one) and no binding is checked; the crate still
//! gets [`CFG`], so the same code is linted and type-checked.
//!
//! In `build.rs`:
//!
//! ```no_run
//! vesper_port_harness::Port::new("pilot", "vesper/pilot.ves")
//!     .binding("port/binding.rs")
//!     .rust_types("crate")
//!     .build();
//! ```
use std::path::{Path, PathBuf};
use std::process::Command;

/// Set to `1` to rewrite a stale committed binding instead of failing.
pub const BLESS_ENV: &str = "VESPER_PORT_BLESS";
/// Path of a `vesper` executable to compile ports with.
pub const COMPILER_ENV: &str = "VESPER_PORT_COMPILER";
/// The cfg [`Port::build`] sets on the crate being built.
pub const CFG: &str = "vesper_port";
/// Set to `1` for a check-only build (`cargo check`): no port is compiled,
/// archived or linked, and no binding is checked. [`Port::build`] still
/// sets [`CFG`], so the crate type-checks as it builds. `cargo clippy`
/// gets the same without it (see [`CLIPPY_ENV`]).
pub const CHECK_ONLY_ENV: &str = "VESPER_PORT_CHECK_ONLY";
/// Set by `cargo clippy` for the whole build, build scripts included.
/// Clippy links nothing, so a port object would go unused; skipping the
/// compile keeps `cargo clippy` on a crate with many ports within a cloud
/// session's time. Bazel's clippy targets get prebuilt objects and are
/// unaffected, and every `cargo build` or `cargo test` still compiles the
/// ports and checks the bindings.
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

/// One Vesper library linked into the crate being built.
#[derive(Debug, Clone)]
pub struct Port {
    library: String,
    source: PathBuf,
    binding: Option<PathBuf>,
    types_path: Option<String>,
    edits: Vec<(String, String)>,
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
        }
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
        for name in [BLESS_ENV, COMPILER_ENV, CHECK_ONLY_ENV, CLIPPY_ENV] {
            // Including CLIPPY_ENV, so a `cargo build` after `cargo clippy`
            // reruns this script and compiles the ports a clippy run skipped.
            println!("cargo:rerun-if-env-changed={name}");
        }
        let check_only = check_only_build();
        println!("cargo:rustc-check-cfg=cfg({CFG})");
        println!("cargo:rustc-cfg={CFG}");
        let source = dir.join(&self.source);
        match inputs(&source) {
            Ok(found) => {
                for input in found {
                    println!("cargo:rerun-if-changed={}", input.display());
                }
            }
            // The inputs only drive `rerun-if-changed`, and a build that
            // compiles no port needs no source directory.
            Err(_) if check_only => {}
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
        let input = prepare_source(&source, &out.join("edited"), &self.edits)?;
        let binding = out.join(format!("vesper_{}_binding.rs", self.library));
        let interface = out.join(format!("vesper_{}.json", self.library));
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
        // The CPU features the Rust half is compiled for (baseline by
        // default, every host feature under `-C target-cpu=native`): the
        // port's object uses the same. x86-64's baseline list adds nothing,
        // so a default build runs the same command without the flag.
        if let Ok(features) = std::env::var("CARGO_CFG_TARGET_FEATURE")
            && features
                .split(',')
                .any(|f| !matches!(f, "" | "fxsr" | "sse" | "sse2" | "x87"))
        {
            command.arg("--target-features").arg(features);
        }
        run(&mut command, &compiler)?;
        self.finish(&dir, &source, &target, &object, &binding)
    }

    /// Check the binding and archive the object.
    fn finish(
        &self,
        dir: &Path,
        source: &Path,
        target: &str,
        object: &Path,
        generated: &Path,
    ) -> Result<(), String> {
        if let Some(binding) = &self.binding {
            let path = dir.join(binding);
            println!("cargo:rerun-if-changed={}", path.display());
            let expected = std::fs::read_to_string(generated)
                .map_err(|e| format!("{}: {e}", generated.display()))?;
            check_binding(&path, &expected)?;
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
        for file in closure_objects(source, target)? {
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
/// A `.ves` file source has none. The compiler checks the entries
/// themselves when it loads the packages.
fn closure_objects(source: &Path, target: &str) -> Result<Vec<PathBuf>, String> {
    if !is_package(source) {
        return Ok(Vec::new());
    }
    let packages = package_closure(source)?;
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

type ClosureCopy = (PathBuf, Vec<PathBuf>, Vec<PathBuf>);

/// A copy of the package at `source` and its path dependencies, with their
/// relative layout, under `scratch`, made of regular files (symlinks
/// followed): the copy's root package, and its `.ves` files.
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
        // The same C source can be named for several targets and also
        // reached by the data-directory walk. Bazel's divergent packages
        // have read-only inputs and fs::copy preserves that mode.
        let mut objects = std::collections::BTreeSet::new();
        for entry in manifest_objects(package)? {
            for t in TARGETS {
                let file = package.join(expand(&entry, t));
                if file.is_file() && objects.insert(file.clone()) {
                    copy_file(&file, &copy.join(expand(&entry, t)))?;
                }
            }
        }
        let mut files = Vec::new();
        if package.join("src").is_dir() {
            walk(&package.join("src"), &mut files)?;
        }
        // And the text its sources `include_str` from beside `src/`, such
        // as @vesper/preludes' `preludes/`.
        for dir in data_dirs(package)? {
            walk(&dir, &mut files)?;
        }
        for file in files {
            if objects.contains(&file) {
                continue;
            }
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

fn common_ancestor(paths: &[PathBuf]) -> PathBuf {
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

fn write(path: &Path, text: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("{}: {e}", parent.display()))?;
    }
    std::fs::write(path, text).map_err(|e| format!("{}: {e}", path.display()))
}

/// The `vesper` executable ports are compiled with: [`COMPILER_ENV`].
fn compiler() -> Result<PathBuf, String> {
    let Some(path) = std::env::var_os(COMPILER_ENV) else {
        return Err(format!(
            "{COMPILER_ENV} is not set: a port needs a `vesper` to build it, and the Rust \
             compiler that `cargo build -p vesper` built is gone (tag \
             `rust-compiler-final`). Build the shipped compiler with \
             `bazel build //:vesper_shipped` and set {COMPILER_ENV} to its `vesper`, or set \
             {CHECK_ONLY_ENV}=1 to type-check without building ports."
        ));
    };
    let path = PathBuf::from(path);
    if !path.is_file() {
        return Err(format!(
            "{COMPILER_ENV}={} is not a file; build it with `bazel build //:vesper_shipped`",
            path.display()
        ));
    }
    println!("cargo:rerun-if-changed={}", path.display());
    Ok(path)
}

fn run(command: &mut Command, program: &Path) -> Result<(), String> {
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
    use super::{check_only, vsys_target};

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
