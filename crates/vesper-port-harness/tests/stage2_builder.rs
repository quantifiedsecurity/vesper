//! The Stage 2 port builder against `vesper build --lib` (bootstrap switch
//! slice 3, lane E, #2666): every library a port crate links
//! (tests/self_host_codegen_export/ports.rs), and every hybrid module
//! (crates/vesper-hybrid/modules/*, slice 4d, #2902, and the two that moved
//! to packages, #6811), is built by the Rust compiler
//! and by `vesper-port-builder.wasm` under the pinned wasmtime CLI, as the
//! harness builds it, and the test counts, per output, the libraries whose
//! file is byte-identical, differs, or was declined (with why).
//!
//! An output the builder writes must never differ. The interface and
//! binding of [`MIN_EXPORTS`] libraries must come out identical. The port
//! builder makes @vesper/native-lib's request itself (slice 3g of #2659,
//! #2733); [`MIN_OBJECTS`] is the progress meter for the objects: raise it
//! as more of them come out identical. Every library in
//! [`stage2::default_objects`] (crates/vesper-port-harness/stage2_objects.bzl,
//! which tools/bazel/vesper_port.bzl builds with the builder by default,
//! #2834) must have an identical object; the test prints the identical
//! libraries the list leaves out, to add there.
//!
//! Inputs: [`stage2::BUILDER_ENV`] (the composed component, from
//! `//:vesper-port-builder.wasm`), the wasmtime CLI ([`stage2::wasmtime`])
//! and [`vesper_port_harness::COMPILER_ENV`] (the Rust compiler). Bazel
//! passes all three. Without the builder or the compiler, the test says so
//! and passes, unless it runs under Bazel. [`ONLY_ENV`] (`VESPER_PORT_ONLY`,
//! or the older `STAGE2_BUILDER_PORTS`) limits it to a comma-separated list
//! of library names, and [`SKIP_ENV`] (`VESPER_PORT_SKIP`) leaves some out.
//!
//! To fit a ~15 GB container, each library's scratch directory is deleted as
//! soon as it is compared, and the Rust compiler's three outputs are cached
//! ([`CACHE_ENV`], by default `target/stage2-builder-reference`; off under
//! Bazel) under a key of the compiler binary, every file under `packages/`,
//! the input and the build flags, so a rerun only builds with the Stage 2
//! builder.
//!
//! Under Bazel the test runs in shards (`TEST_SHARD_INDEX` of
//! `TEST_TOTAL_SHARDS`): library `i` of the list belongs to shard
//! `i % total`, so the large hybrid modules spread over the shards. A shard
//! checks every library it owns exactly as the unsharded run does. The
//! counts that span the whole list ([`MIN_EXPORTS`], [`MIN_OBJECTS`]) are
//! checked per shard as a share of the misses they allow; `MIN_OBJECTS` is
//! also the size of both lists of stage2_objects.bzl, so the listed-library
//! check of each shard covers it exactly (the hosted check skips the
//! scheduled `hybrid_driver`, which stage2-builder-scheduled.yml checks).
//!
//! [`BACKEND_ENV`] (`VESPER_STAGE2_BACKEND=sh7`, the SH7 switch gate, #6826)
//! says the builder emits machine code with the Vesper backend, whose
//! objects can never equal Cranelift's. The interface and binding are
//! still compared byte for byte (the backend does not touch them), and the
//! object is judged by coverage instead: every library of the list that
//! the run covers must build, since the SH7 path has no per-function
//! Cranelift fallback, and a library the builder declines fails the test.
//! The objects' behaviour is checked where they run: the port crates' tests
//! and `stage2_executable` (scripts/ci/flip-gate/sh7-backend.json). The
//! sizes against the Cranelift objects and the declines are recorded in
//! the report [`COVERAGE_REPORT_ENV`] names.
#[allow(dead_code)]
#[path = "../../../tests/common/corpus_shard.rs"]
mod corpus_shard;
#[allow(dead_code)]
#[path = "../../../tests/self_host_codegen_export/ports.rs"]
mod ports;

use corpus_shard::Shard;
use ports::{PORTS, Port, port_input};
use std::collections::BTreeMap;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_port_harness::stage2;
use vesper_port_harness::stage2::backend::{BACKEND_ENV, Backend, COVERAGE_REPORT_ENV, Coverage};

/// Libraries whose interface and binding must be identical.
const MIN_EXPORTS: usize = 87;
/// Libraries whose object must be identical: `STAGE2_OBJECTS` and
/// `STAGE2_SCHEDULED_OBJECTS` together.
const MIN_OBJECTS: usize = 87;
/// Limits the run to a comma-separated list of library names.
const ONLY_ENV: &str = "VESPER_PORT_ONLY";
/// The older name of [`ONLY_ENV`].
const ONLY_ENV_LEGACY: &str = "STAGE2_BUILDER_PORTS";
/// Leaves the libraries of a comma-separated list out of the run. The
/// hosted "Stage 2 builder differentials" check skips `hybrid_driver`, whose
/// two builds together outgrow the hour; .github/workflows/
/// stage2-builder-scheduled.yml runs it nightly with [`ONLY_ENV`].
const SKIP_ENV: &str = "VESPER_PORT_SKIP";
/// A directory for the Rust compiler's cached outputs; `off` disables it.
const CACHE_ENV: &str = "VESPER_PORT_REFERENCE_CACHE";
const CACHE_OFF: &str = "off";
/// The cache directory under the repository when [`CACHE_ENV`] is unset.
const CACHE_DEFAULT: &str = "target/stage2-builder-reference";
/// The tree every package a port depends on lives in.
const PACKAGES_DIR: &str = "packages";
/// The tree holding the other crates' Vesper packages.
const CRATES_DIR: &str = "crates";
/// The extensions of a package's inputs under [`CRATES_DIR`].
const SOURCE_EXTENSIONS: &[&str] = &["ves", "toml", "vsys"];
/// The `.vsys` target every library is built for (an explicit triple with
/// no extra CPU features, so objects do not depend on the machine).
const TRIPLE: &str = "x86_64-unknown-linux-gnu";
/// Why @vesper/export-build declines (`DECLINE_*`), by reason.
const EXPORT_DECLINES: &[&str] = &[
    "",
    "the package graph does not load in Stage 2",
    "a .vsys library does not read or scan",
    "directives Stage 2 cannot follow",
    "a Box type Stage 2 does not declare",
    "fip functions",
    "the planner refused it",
    "syntax or assembly errors",
    "a target without .vsys support",
];
/// `OBJECT_DECLINES`' no calls input, whose reason the object path holds.
const OBJECT_NO_CALLS: u64 = 1;
/// `OBJECT_DECLINES`' native-lib error, whose text the object path holds.
const OBJECT_NATIVE_LIB_ERROR: u64 = 2;
/// `OBJECT_DECLINES`' trapped object step, whose reason the scratch directory
/// holds ([`stage2::trap_message`]).
const OBJECT_TRAPPED: u64 = stage2::OBJECT_TRAPPED;
/// The hybrid crate, its module directory, and its committed bindings, as
/// crates/vesper-hybrid/build.rs's `modules()` and tools/bazel/vesper_hybrid.bzl
/// name them (library `hybrid_<dir>`).
const HYBRID_CRATE: &str = "vesper-hybrid";
const HYBRID_MODULES: &str = "modules";
const HYBRID_BINDINGS: &str = "port";
const HYBRID_PREFIX: &str = "hybrid_";
/// The hybrid modules that live in packages (crates/vesper-hybrid/build.rs's
/// EXTERNAL_MODULES, #6811): module name and package directory, relative to
/// the hybrid crate. Their bindings are `port/<name>.rs` like the others.
const HYBRID_EXTERNAL_MODULES: &[(&str, &str)] = &[
    ("native_backend", "../../packages/vesper-native-backend"),
    ("parse", "../../packages/vesper-parse-words"),
];
const MANIFEST: &str = "Loom.toml";
/// Why @vesper/port-builder declines the object (`OBJECT_*`).
const OBJECT_DECLINES: &[&str] = &[
    "",
    "Stage 2's front end made no calls input",
    "native-lib answered with an error",
    "the interface was declined",
    "the object step trapped",
];

fn repo() -> PathBuf {
    // Cargo runs tests in the crate directory; Bazel in the package's
    // runfiles directory, whose parent holds the other packages.
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("../.."),
    ] {
        if base.join("packages/vesper-port-builder/Loom.toml").exists() {
            return std::fs::canonicalize(base).unwrap();
        }
    }
    panic!("no repository root above the test")
}

/// Every library a port crate links, then each hybrid module that
/// [`PORTS`] does not list (in directory order).
fn all_ports(repo: &Path) -> Vec<Port> {
    let mut all: Vec<Port> = PORTS.to_vec();
    let modules = repo.join("crates").join(HYBRID_CRATE).join(HYBRID_MODULES);
    let mut dirs: Vec<String> = std::fs::read_dir(&modules)
        .unwrap_or_else(|e| panic!("{}: {e}", modules.display()))
        .filter_map(|e| e.ok())
        .filter(|e| e.path().join(MANIFEST).exists())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    dirs.sort();
    let mut modules: Vec<(String, String)> = dirs
        .into_iter()
        .map(|dir| (dir.clone(), format!("{HYBRID_MODULES}/{dir}")))
        .collect();
    modules.extend(
        HYBRID_EXTERNAL_MODULES
            .iter()
            .map(|(name, package)| (name.to_string(), package.to_string())),
    );
    modules.sort();
    for (dir, package) in modules {
        let library = format!("{HYBRID_PREFIX}{dir}");
        if all.iter().any(|p| p.1 == library) {
            continue;
        }
        let leak = |s: String| -> &'static str { Box::leak(s.into_boxed_str()) };
        all.push((
            HYBRID_CRATE,
            leak(library),
            ports::Source::Path(leak(package)),
            None,
            leak(format!("{HYBRID_BINDINGS}/{dir}.rs")),
        ));
    }
    all
}

fn selected(library: &str) -> bool {
    if let Ok(list) = std::env::var(SKIP_ENV)
        && list.split(',').any(|l| l.trim() == library)
    {
        return false;
    }
    for name in [ONLY_ENV, ONLY_ENV_LEGACY] {
        if let Ok(list) = std::env::var(name)
            && !list.is_empty()
        {
            return list.split(',').any(|l| l.trim() == library);
        }
    }
    true
}

/// Where the Rust compiler's outputs are cached, if they are.
fn cache_dir(repo: &Path) -> Option<PathBuf> {
    match std::env::var_os(CACHE_ENV) {
        Some(v) if v == CACHE_OFF => None,
        Some(v) if !v.is_empty() => Some(PathBuf::from(v)),
        _ if bazel() => None,
        _ => Some(repo.join(CACHE_DEFAULT)),
    }
}

/// Feeds a file's name and bytes, or a directory's files in name order,
/// to `hasher`. With `only`, files whose extension is not listed are skipped.
fn hash_tree(hasher: &mut blake3::Hasher, path: &Path, only: Option<&[&str]>) {
    if path.is_dir() {
        let mut entries: Vec<_> = std::fs::read_dir(path)
            .map(|d| d.filter_map(|e| e.ok()).map(|e| e.path()).collect())
            .unwrap_or_default();
        entries.sort();
        for entry in entries {
            hasher.update(entry.file_name().unwrap_or_default().as_encoded_bytes());
            hash_tree(hasher, &entry, only);
        }
    } else if only.is_some_and(|exts| {
        !exts
            .iter()
            .any(|e| path.extension().is_some_and(|x| x == *e))
    }) {
    } else if let Ok(mut file) = std::fs::File::open(path) {
        let mut chunk = vec![0u8; HASH_CHUNK];
        while let Ok(n) = file.read(&mut chunk) {
            if n == 0 {
                break;
            }
            hasher.update(&chunk[..n]);
        }
    }
}

/// Bytes read per step when hashing a file.
const HASH_CHUNK: usize = 1 << 20;

/// Copies `from` into a temporary directory next to `entry`'s, then renames
/// it into place, so a copy cut short (a full disk) never leaves a partial
/// entry that a later run would take for a hit.
fn publish_cache(from: &Outputs, entry: &Outputs, library: &str) -> std::io::Result<()> {
    let final_dir = entry.object.parent().unwrap();
    let temp = final_dir.with_extension(format!("tmp{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&temp);
    let result = std::fs::create_dir_all(&temp)
        .and_then(|()| copy_outputs(from, &Outputs::under(&temp, library)))
        .and_then(|()| std::fs::rename(&temp, final_dir));
    if result.is_err() {
        let _ = std::fs::remove_dir_all(&temp);
    }
    result
}

/// Copies the three outputs of `from` to `to` (both under a library).
fn copy_outputs(from: &Outputs, to: &Outputs) -> std::io::Result<()> {
    for (a, b) in [
        (&from.object, &to.object),
        (&from.interface, &to.interface),
        (&from.binding, &to.binding),
    ] {
        std::fs::copy(a, b)?;
    }
    Ok(())
}

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

/// A path from the environment, absolute (Bazel gives runfiles paths).
fn env_path(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(name)?);
    Some(std::fs::canonicalize(&path).unwrap_or(path))
}

/// The three outputs of one build.
struct Outputs {
    object: PathBuf,
    interface: PathBuf,
    binding: PathBuf,
}

impl Outputs {
    fn under(dir: &Path, library: &str) -> Self {
        Self {
            object: dir.join(format!("{library}.o")),
            interface: dir.join(format!("{library}.json")),
            binding: dir.join(format!("{library}_binding.rs")),
        }
    }
}

fn rust_build(compiler: &Path, port: &Port, input: &Path, out: &Outputs) -> Result<(), String> {
    let (_, library, _, rust_types, _) = *port;
    let mut command = Command::new(compiler);
    command
        .args(["build", "--lib", "--lib-name", library, "--target", TRIPLE])
        .arg(input)
        .arg("-o")
        .arg(&out.object)
        .arg("--interface")
        .arg(&out.interface)
        .arg("--rust-binding")
        .arg(&out.binding);
    if let Some(types) = rust_types {
        command.args(["--rust-types", types]);
    }
    let output = command.output().map_err(|e| e.to_string())?;
    if output.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&output.stderr).into_owned())
    }
}

/// Identical, differing and declined counts of one output.
#[derive(Default)]
struct Tally {
    same: usize,
    identical: Vec<&'static str>,
    differ: Vec<&'static str>,
    declined: BTreeMap<&'static str, Vec<&'static str>>,
}

impl Tally {
    fn compare(&mut self, library: &'static str, rust: &Path, stage2: &Path) {
        if std::fs::read(rust).ok() == std::fs::read(stage2).ok() {
            self.same += 1;
            self.identical.push(library);
        } else {
            self.differ.push(library);
        }
    }

    fn decline(&mut self, library: &'static str, why: &'static str) {
        self.declined.entry(why).or_default().push(library);
    }

    fn report(&self, what: &str, total: usize) {
        eprintln!(
            "stage2 port builder {what}: {} identical, {} differ, {} declined of {total}",
            self.same,
            self.differ.len(),
            self.declined.values().map(Vec::len).sum::<usize>()
        );
        for (why, libraries) in &self.declined {
            eprintln!("  {} declined: {why}: {libraries:?}", libraries.len());
        }
        if !self.differ.is_empty() {
            eprintln!("  differ: {:?}", self.differ);
        }
    }
}

// The decline reason of a builder run that ended without a status.
const BUILDER_DID_NOT_RUN: &str = "the port builder did not run";

fn reason(table: &[&'static str], code: u64) -> &'static str {
    usize::try_from(code)
        .ok()
        .and_then(|i| table.get(i))
        .copied()
        .unwrap_or("an unknown reason")
}

#[test]
fn stage2_port_builder_matches_rust() {
    let builder = env_path(stage2::BUILDER_ENV);
    let compiler = env_path(vesper_port_harness::COMPILER_ENV);
    let (Some(builder), Some(compiler)) = (builder, compiler) else {
        assert!(
            !bazel(),
            "Bazel must pass {} and {}",
            stage2::BUILDER_ENV,
            vesper_port_harness::COMPILER_ENV
        );
        eprintln!(
            "{} or {} is not set; the Stage 2 port builder differential did not run",
            stage2::BUILDER_ENV,
            vesper_port_harness::COMPILER_ENV
        );
        return;
    };
    let backend = Backend::from_environment().unwrap_or_else(|e| panic!("{e}"));
    let wasmtime = stage2::wasmtime();
    let wasmtime = std::fs::canonicalize(&wasmtime).unwrap_or(wasmtime);
    let repo = repo();
    let scratch =
        std::env::temp_dir().join(format!("vesper-stage2-builder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (mut interface, mut binding, mut object) =
        (Tally::default(), Tally::default(), Tally::default());
    // What the builder did with each object, for a backend whose objects
    // are not compared byte for byte.
    let mut coverage = Coverage::default();
    let cache = cache_dir(&repo);
    // The part of the cache key every library shares.
    let shared_key = cache.as_ref().map(|_| {
        let mut hasher = blake3::Hasher::new();
        hash_tree(&mut hasher, &compiler, None);
        hash_tree(&mut hasher, &repo.join(PACKAGES_DIR), None);
        // A port's dependencies can live in other crates' Vesper sources.
        hash_tree(&mut hasher, &repo.join(CRATES_DIR), Some(SOURCE_EXTENSIONS));
        hasher
    });
    let all = all_ports(&repo);
    let shard = Shard::from_environment();
    let ports: Vec<&Port> = all
        .iter()
        .enumerate()
        .filter(|(i, p)| selected(p.1) && i % shard.total == shard.index)
        .map(|(_, p)| p)
        .collect();
    // Each declined object's first error line, so each refusal can go to
    // the lane that owns it.
    let mut refusals: Vec<(&'static str, String)> = Vec::new();
    // Libraries whose Rust-side inputs or build failed. They are skipped,
    // so one failure cannot hide the comparisons of the other libraries;
    // the test fails at the end listing every one.
    let mut failed: Vec<(&'static str, String)> = Vec::new();
    for port in &ports {
        let (_, library, _, rust_types, _) = **port;
        let dir = scratch.join(library);
        std::fs::create_dir_all(dir.join("input")).unwrap();
        let input = match port_input(port, &repo, &dir.join("input")) {
            Ok(input) => input,
            Err(e) => {
                failed.push((library, format!("input: {e}")));
                continue;
            }
        };
        let rust = Outputs::under(&dir.join("rust"), library);
        let ours = Outputs::under(&dir.join("stage2"), library);
        for d in [dir.join("rust"), dir.join("stage2")] {
            std::fs::create_dir_all(d).unwrap();
        }
        let cached = cache
            .as_ref()
            .zip(shared_key.as_ref())
            .map(|(root, shared)| {
                let mut hasher = shared.clone();
                hasher.update(library.as_bytes());
                hasher.update(TRIPLE.as_bytes());
                hasher.update(rust_types.unwrap_or("").as_bytes());
                hash_tree(&mut hasher, &input, None);
                Outputs::under(&root.join(hasher.finalize().to_hex().as_str()), library)
            });
        let hit = cached
            .as_ref()
            .is_some_and(|c| copy_outputs(c, &rust).is_ok());
        if !hit {
            if let Err(e) = rust_build(&compiler, port, &input, &rust) {
                failed.push((library, format!("the Rust compiler failed: {e}")));
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
            if let Some(c) = &cached {
                // A cache that cannot be written only costs a rebuild.
                let _ = publish_cache(&rust, c, library);
            }
        }
        let request = stage2::Request {
            builder: &builder,
            wasmtime: &wasmtime,
            package: &input,
            library,
            target: TRIPLE,
            object: &ours.object,
            interface: &ours.interface,
            binding: &ours.binding,
            rust_types,
            scratch: &dir.join("scratch"),
        };
        // A builder that did not run (Stage 2's heap ran out in the front
        // end of a large closure, which traps before any status) is a
        // decline: `stage2::build` documents that its callers answer an
        // `Err` with the Rust compiler.
        let outcome = match stage2::build(&request) {
            Ok(outcome) => outcome,
            Err(e) => {
                interface.decline(library, BUILDER_DID_NOT_RUN);
                binding.decline(library, BUILDER_DID_NOT_RUN);
                object.decline(library, BUILDER_DID_NOT_RUN);
                coverage.record_declined(library, BUILDER_DID_NOT_RUN);
                refusals.push((library, e.lines().next().unwrap_or("").to_string()));
                continue;
            }
        };
        if outcome.export == 0 {
            interface.compare(library, &rust.interface, &ours.interface);
            binding.compare(library, &rust.binding, &ours.binding);
        } else {
            let why = reason(EXPORT_DECLINES, outcome.export);
            interface.decline(library, why);
            binding.decline(library, why);
        }
        if outcome.object == 0 {
            if backend.objects_equal_rust() {
                object.compare(library, &rust.object, &ours.object);
            } else {
                // Not byte-comparable: the sizes are recorded, and the
                // object counts as covered.
                let size = |p: &Path| std::fs::metadata(p).map_or(0, |m| m.len());
                coverage.record_built(library, size(&rust.object), size(&ours.object));
            }
        } else {
            object.decline(library, reason(OBJECT_DECLINES, outcome.object));
            // A refused object's path holds native-lib's error, or why
            // Stage 2's front end made no calls input.
            let error =
                if outcome.object == OBJECT_NATIVE_LIB_ERROR || outcome.object == OBJECT_NO_CALLS {
                    std::fs::read(&ours.object).unwrap_or_default()
                } else {
                    Vec::new()
                };
            let error = String::from_utf8_lossy(&error);
            // A trapped object step leaves why in the scratch directory: a
            // Rust panic in native-lib is not Stage 2 running out of memory,
            // and a bare wasm trap (`unreachable`) is its heap running out.
            let trapped = (outcome.object == OBJECT_TRAPPED)
                .then(|| stage2::trap_message(&dir.join("scratch"), library))
                .flatten();
            let first = trapped
                .as_deref()
                .unwrap_or_else(|| error.lines().next().unwrap_or(""))
                .trim();
            if !first.is_empty() {
                refusals.push((library, first.to_string()));
            }
            let why = if first.is_empty() {
                reason(OBJECT_DECLINES, outcome.object)
            } else {
                first
            };
            coverage.record_declined(library, why);
        }
        // Free this library's scratch (inputs, requests, outputs) now.
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::remove_dir_all(&scratch);
    interface.report("interfaces", ports.len());
    binding.report("bindings", ports.len());
    if backend.objects_equal_rust() {
        object.report("objects", ports.len());
    } else {
        eprintln!(
            "stage2 port builder objects ({} backend): {} built, {} declined of {}",
            backend.name(),
            coverage.built(),
            coverage.declined().len(),
            ports.len()
        );
        for (reason, count) in coverage.reasons() {
            eprintln!("  {count} declined: {reason}");
        }
        if let Some(path) = std::env::var_os(COVERAGE_REPORT_ENV).filter(|p| !p.is_empty()) {
            std::fs::write(&path, coverage.report())
                .unwrap_or_else(|e| panic!("{COVERAGE_REPORT_ENV}: {e}"));
        }
    }
    for (library, error) in &refusals {
        eprintln!("  {library}: {error}");
    }
    for (library, error) in &failed {
        eprintln!("  {library} FAILED: {error}");
    }
    assert!(
        failed.is_empty(),
        "{} libraries failed before they could be compared: {:?}",
        failed.len(),
        failed
            .iter()
            .map(|(library, _)| *library)
            .collect::<Vec<_>>()
    );
    assert!(
        interface.differ.is_empty() && binding.differ.is_empty() && object.differ.is_empty(),
        "the port builder wrote outputs that differ from the Rust compiler's"
    );
    // The scheduled objects must stay identical too, though Bazel builds
    // them with the Rust compiler.
    let mut listed = stage2::default_objects();
    listed.extend(stage2::scheduled_objects());
    if !backend.objects_equal_rust() {
        // The Vesper backend has no per-function Cranelift fallback: the
        // listed libraries are the compiler's own objects, and each must
        // build. (A library outside the list may decline; it is reported.)
        let unbuilt = coverage.unbuilt(&listed);
        assert!(
            unbuilt.is_empty(),
            "{BACKEND_ENV}={}: {} listed libraries did not build (no Cranelift fallback \
             on this path): {unbuilt:?}",
            backend.name(),
            unbuilt.len()
        );
        if ports.len() == all.len() {
            let exports = interface.same.min(binding.same);
            assert!(
                exports >= MIN_EXPORTS,
                "only {exports} interfaces and bindings identical"
            );
            assert!(
                coverage.built() >= MIN_OBJECTS,
                "only {} of {MIN_OBJECTS} objects built",
                coverage.built()
            );
        } else if shard.total > 1 {
            let export_misses = ports.len() - interface.same.min(binding.same);
            assert!(
                export_misses <= all.len().saturating_sub(MIN_EXPORTS),
                "{export_misses} of this shard's {} libraries lack an identical interface or binding",
                ports.len()
            );
        }
        return;
    }
    let unlisted: Vec<_> = object
        .identical
        .iter()
        .filter(|l| !listed.contains(l))
        .collect();
    if !unlisted.is_empty() {
        eprintln!("  identical objects not in stage2_objects.bzl yet: {unlisted:?}");
    }
    let lost: Vec<_> = ports
        .iter()
        .map(|p| p.1)
        .filter(|l| listed.contains(l) && !object.identical.contains(l))
        .collect();
    assert!(
        lost.is_empty(),
        "stage2_objects.bzl lists libraries whose Stage 2 object is no longer identical \
         (Bazel builds them with the Stage 2 port builder by default): {lost:?}"
    );
    if ports.len() == all.len() {
        let exports = interface.same.min(binding.same);
        assert!(
            exports >= MIN_EXPORTS,
            "only {exports} interfaces and bindings identical"
        );
        assert!(
            object.same >= MIN_OBJECTS,
            "only {} objects identical",
            object.same
        );
    } else if shard.total > 1 {
        // One shard sees only its libraries, so it can only hold itself to
        // the misses the whole list allows: more of them in one shard than
        // in the whole run fails the same run unsharded.
        let export_misses = ports.len() - interface.same.min(binding.same);
        assert!(
            export_misses <= all.len().saturating_sub(MIN_EXPORTS),
            "{export_misses} of this shard's {} libraries lack an identical interface or binding; \
             the whole list allows {}",
            ports.len(),
            all.len().saturating_sub(MIN_EXPORTS)
        );
    }
}

/// The precompiled port builder (`//:vesper-port-builder.cwasm`), which
/// tools/bazel/vesper_port.bzl builds every listed library with.
const PRECOMPILED_BUILDER_ENV: &str = "VESPER_PORT_PRECOMPILED_BUILDER";
/// The small listed library [`precompiled_builder_builds_a_listed_port`]
/// builds.
const PRECOMPILED_PROBE: &str = "semver";

/// tools/bazel/vesper_port.bzl builds each listed library with the
/// precompiled builder (`stage2::build_precompiled`), and
/// `vesper-port-build` answers any failure there with the Rust compiler. So
/// a precompiled builder that cannot run at all (#6493: a `.cwasm` compiled
/// with other Wasmtime options than it runs with) leaves every listed port
/// on Rust while the differential above, which runs the raw component, stays
/// green. Build one listed library that way and require Stage 2's outputs,
/// identical with the Rust compiler's (#6549). Only the first shard runs it.
#[test]
fn precompiled_builder_builds_a_listed_port() {
    let builder = env_path(PRECOMPILED_BUILDER_ENV);
    let compiler = env_path(vesper_port_harness::COMPILER_ENV);
    let (Some(builder), Some(compiler)) = (builder, compiler) else {
        assert!(
            !bazel(),
            "Bazel must pass {PRECOMPILED_BUILDER_ENV} and {}",
            vesper_port_harness::COMPILER_ENV
        );
        eprintln!(
            "{PRECOMPILED_BUILDER_ENV} or {} is not set; the precompiled builder check did not run",
            vesper_port_harness::COMPILER_ENV
        );
        return;
    };
    if Shard::from_environment().index != 0 {
        return;
    }
    assert!(
        stage2::default_objects().contains(&PRECOMPILED_PROBE),
        "{PRECOMPILED_PROBE} is no longer in STAGE2_OBJECTS; probe a listed library"
    );
    let repo = repo();
    let all = all_ports(&repo);
    let port = all
        .iter()
        .find(|p| p.1 == PRECOMPILED_PROBE)
        .unwrap_or_else(|| panic!("no port links {PRECOMPILED_PROBE}"));
    let (_, library, _, rust_types, _) = *port;
    let wasmtime = stage2::wasmtime();
    let wasmtime = std::fs::canonicalize(&wasmtime).unwrap_or(wasmtime);
    let dir =
        std::env::temp_dir().join(format!("vesper-stage2-precompiled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input")).unwrap();
    let input = port_input(port, &repo, &dir.join("input")).unwrap();
    let rust = Outputs::under(&dir.join("rust"), library);
    let ours = Outputs::under(&dir.join("stage2"), library);
    for d in [dir.join("rust"), dir.join("stage2")] {
        std::fs::create_dir_all(d).unwrap();
    }
    rust_build(&compiler, port, &input, &rust).unwrap();
    let request = stage2::Request {
        builder: &builder,
        wasmtime: &wasmtime,
        package: &input,
        library,
        target: TRIPLE,
        object: &ours.object,
        interface: &ours.interface,
        binding: &ours.binding,
        rust_types,
        scratch: &dir.join("scratch"),
    };
    let outcome = stage2::build_precompiled(&request).unwrap_or_else(|e| {
        panic!(
            "the precompiled port builder did not run, so vesper-port-build builds every \
             listed library with the Rust compiler: {e}"
        )
    });
    assert!(
        outcome.built(),
        "the precompiled port builder declined {library}: {outcome:?}"
    );
    for (what, a, b) in [
        ("object", &rust.object, &ours.object),
        ("interface", &rust.interface, &ours.interface),
        ("binding", &rust.binding, &ours.binding),
    ] {
        assert!(
            std::fs::read(a).unwrap() == std::fs::read(b).unwrap(),
            "the precompiled port builder's {what} of {library} differs from the Rust compiler's"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every library tools/bazel/vesper_port.bzl builds with the builder by
/// default is a port library or a hybrid module, so a typo cannot leave a
/// port on Rust.
#[test]
fn default_objects_are_port_libraries() {
    let all = all_ports(&repo());
    for library in stage2::default_objects()
        .into_iter()
        .chain(stage2::scheduled_objects())
    {
        assert!(
            all.iter().any(|p| p.1 == library),
            "stage2_objects.bzl lists {library}, which no port links"
        );
    }
}
