//! The Stage 2 port builder, judged without the Rust compiler (S5 of #6801;
//! it began as bootstrap switch slice 3, lane E, #2666). Every library a port
//! crate links (tests/self_host_codegen_export/ports.rs), and the machine
//! encoders of packages/vesper-native-backend ([`NATIVE_BACKEND_LIBRARY`]), is built by
//! `vesper-port-builder.wasm` under the pinned wasmtime CLI, as the harness
//! builds it. The test compiles no Rust and runs no Rust compiler.
//!
//! What it proves instead of "byte-equal to Rust":
//!
//! - **Reproducibility.** Each library is built twice, in different scratch
//!   directories: by the composed component ([`stage2::BUILDER_ENV`]) and
//!   by the precompiled one ([`PRECOMPILED_BUILDER_ENV`], what
//!   tools/bazel/vesper_port.bzl builds with; without it, the component
//!   again). The interface, binding and object of the two builds must be
//!   byte-identical, and both builds must agree on whether they decline.
//! - **The committed binding.** The binding the builder writes is exactly the
//!   Rust module committed next to the crate (`crates/<crate>/port/*.rs`, the
//!   fifth field of a [`Port`]), which each port's build script checks too.
//! - **Frozen objects.** The small, rarely changing pilot libraries
//!   ([`FROZEN_CRATE`]) have their object digests recorded in
//!   [`GOLDEN_FILE`]; the Stage 2 object must match. A change to the
//!   compiler that changes those bytes is a reviewed bless
//!   (`VESPER_GOLDEN_BLESS=1`), the same as any other golden.
//!
//! [`BACKEND_ENV`] (`VESPER_STAGE2_BACKEND=sh7`, the SH7 switch gate, #6826)
//! says the builder emits machine code with the Vesper backend. Its objects
//! differ from the Cranelift ones by design, so the recorded digests are not
//! checked; everything else is, and the per-library outcome (built, or
//! declined with its first refusal line, and the object size) goes to the
//! report [`COVERAGE_REPORT_ENV`] names. The SH7 path has no per-function
//! Cranelift fallback, so every listed library must build there. Check each
//! object's executable symbols against both the interface and the independent
//! committed binding before counting the build.
//!
//! [`MIN_EXPORTS`] libraries must write an interface and binding. Both lists
//! in crates/vesper-port-harness/stage2_objects.bzl determine the required objects, which
//! tools/bazel/vesper_port.bzl builds with the builder by default (#2834):
//! every listed library must build, and the test prints the buildable
//! libraries the list leaves out, to add there. [`ONLY_ENV`]
//! (`VESPER_PORT_ONLY`, or the older `STAGE2_BUILDER_PORTS`) limits the run to
//! a comma-separated list of library names, and [`SKIP_ENV`]
//! (`VESPER_PORT_SKIP`) leaves some out.
//!
//! To fit a ~15 GB container, each library's scratch directory is deleted as
//! soon as it is judged.
//!
//! Under Bazel the test runs in shards (`TEST_SHARD_INDEX` of
//! `TEST_TOTAL_SHARDS`): library `i` of the list belongs to shard
//! `i % total`, so the large libraries spread over the shards. A shard
//! checks every library it owns exactly as the unsharded run does. The
//! export count is checked per shard as a share of the misses it allows.
//! SH7 qualification requires a complete, unfiltered run.
#[allow(dead_code)]
#[path = "../../../tests/common/corpus_shard.rs"]
mod corpus_shard;
#[path = "stage2_executable/foreign_object.rs"]
mod foreign_object;
#[path = "stage2_builder/port_object.rs"]
mod port_object;
#[allow(dead_code)]
#[path = "../../../tests/self_host_codegen_export/ports.rs"]
mod ports;

use corpus_shard::Shard;
use ports::{PORTS, Port, port_input};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use vesper_port_harness::stage2;
use vesper_port_harness::stage2::backend::{BACKEND_ENV, Backend, COVERAGE_REPORT_ENV, Coverage};

/// Libraries whose interface and binding must be written.
const MIN_EXPORTS: usize = 48;
/// Limits the run to a comma-separated list of library names.
const ONLY_ENV: &str = "VESPER_PORT_ONLY";
/// The older name of [`ONLY_ENV`].
const ONLY_ENV_LEGACY: &str = "STAGE2_BUILDER_PORTS";
/// Leaves the libraries of a comma-separated list out of the run. The
/// hosted "Stage 2 builder differentials" check skips the libraries whose two
/// builds together outgrow the hour (none are left since `hybrid_driver` went
/// with the hybrid, #6798).
const SKIP_ENV: &str = "VESPER_PORT_SKIP";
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
/// The one library that is not a port crate's: the machine encoders
/// (packages/vesper-native-backend) that crates/vesper-native-encoder-tests
/// links, with its committed binding. The name keeps the `hybrid_` prefix of
/// the hybrid modules it was built as (the binding's symbols carry it, #6798).
const NATIVE_BACKEND_CRATE: &str = "vesper-native-encoder-tests";
const NATIVE_BACKEND_LIBRARY: &str = "hybrid_native_backend";
const NATIVE_BACKEND_PACKAGE: &str = "../../packages/vesper-native-backend";
const NATIVE_BACKEND_BINDING: &str = "src/binding.rs";
/// Why @vesper/port-builder declines the object (`OBJECT_*`).
const OBJECT_DECLINES: &[&str] = &[
    "",
    "Stage 2's front end made no calls input",
    "native-lib answered with an error",
    "the interface was declined",
    "the object step trapped",
];
/// The directory of every crate's Vesper packages and bindings.
const CRATES_DIR: &str = "crates";
/// The crate whose libraries have their object digests recorded: the export
/// ABI pilot's packages are small, and change only when the boundary does.
const FROZEN_CRATE: &str = "vesper-port-pilot";
/// The recorded object digests, relative to the repository: one
/// `<library><TAB><digest>` row per library of [`FROZEN_CRATE`], sorted, with
/// `#` comment lines.
const GOLDEN_FILE: &str = "crates/vesper-port-harness/goldens/stage2_builder_objects.tsv";
/// Set to `1` to rewrite [`GOLDEN_FILE`]'s rows for the libraries the run
/// builds, instead of failing on a digest that differs or is missing.
const BLESS_ENV: &str = "VESPER_GOLDEN_BLESS";
/// The precompiled port builder (`//:vesper-port-builder.cwasm`), which
/// tools/bazel/vesper_port.bzl builds every listed library with.
const PRECOMPILED_BUILDER_ENV: &str = "VESPER_PORT_PRECOMPILED_BUILDER";
/// The prefix and separators of a digest row.
const DIGEST_PREFIX: &str = "blake3:";
const DIGEST_SEPARATOR: char = ':';
const ROW_SEPARATOR: char = '\t';
const COMMENT: char = '#';
/// The coverage report's reference size column, which the Rust compiler's
/// objects filled before S5 of #6801 (the SH7 gate drops the column).
const NO_REFERENCE_BYTES: u64 = 0;
/// The scratch directories of the two builds of one library.
const FIRST_BUILD: &str = "first";
const SECOND_BUILD: &str = "second";
/// The small listed library [`precompiled_builder_builds_a_listed_port`]
/// builds.
const PRECOMPILED_PROBE: &str = "semver";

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

/// Every library a port crate links, then the native backend's.
fn all_ports(_repo: &Path) -> Vec<Port> {
    let mut all: Vec<Port> = PORTS.to_vec();
    if !all.iter().any(|p| p.1 == NATIVE_BACKEND_LIBRARY) {
        all.push((
            NATIVE_BACKEND_CRATE,
            NATIVE_BACKEND_LIBRARY,
            ports::Source::Path(NATIVE_BACKEND_PACKAGE),
            None,
            NATIVE_BACKEND_BINDING,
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

fn bazel() -> bool {
    std::env::var_os("TEST_SRCDIR").is_some()
}

/// A path from the environment, absolute (Bazel gives runfiles paths).
fn env_path(name: &str) -> Option<PathBuf> {
    let path = PathBuf::from(std::env::var_os(name).filter(|v| !v.is_empty())?);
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

/// The libraries whose two builds were byte-identical for an output, those
/// whose builds differed, and those the builder declined, with why.
#[derive(Default)]
struct Tally {
    same: usize,
    identical: Vec<&'static str>,
    differ: Vec<&'static str>,
    declined: BTreeMap<&'static str, Vec<&'static str>>,
}

impl Tally {
    /// Counts `library` as reproducible when both builds wrote the same bytes.
    fn compare(&mut self, library: &'static str, first: &Path, second: &Path) -> bool {
        if let (Ok(a), Ok(b)) = (std::fs::read(first), std::fs::read(second))
            && !a.is_empty()
            && a == b
        {
            self.same += 1;
            self.identical.push(library);
            true
        } else {
            self.differ.push(library);
            false
        }
    }

    fn decline(&mut self, library: &'static str, why: &'static str) {
        self.declined.entry(why).or_default().push(library);
    }

    fn report(&self, what: &str, total: usize) {
        eprintln!(
            "stage2 port builder {what}: {} reproducible, {} differ, {} declined of {total}",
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

#[test]
fn two_absent_or_empty_outputs_are_not_reproducible() {
    let dir = tempfile::tempdir().unwrap();
    let first = dir.path().join(FIRST_BUILD);
    let second = dir.path().join(SECOND_BUILD);
    let mut tally = Tally::default();
    tally.compare("absent", &first, &second);
    std::fs::write(&first, []).unwrap();
    std::fs::write(&second, []).unwrap();
    tally.compare("empty", &first, &second);
    assert_eq!(tally.differ, ["absent", "empty"]);
    assert_eq!(tally.same, 0);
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

/// `blake3:<hex>:<length>` of a file's bytes.
fn digest(path: &Path) -> String {
    let bytes = std::fs::read(path).unwrap_or_default();
    format!(
        "{DIGEST_PREFIX}{}{DIGEST_SEPARATOR}{}",
        blake3::hash(&bytes).to_hex(),
        bytes.len()
    )
}

/// [`GOLDEN_FILE`]'s rows by library.
fn read_goldens(repo: &Path) -> BTreeMap<String, String> {
    let path = repo.join(GOLDEN_FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with(COMMENT))
        .map(|l| {
            let (library, recorded) = l
                .split_once(ROW_SEPARATOR)
                .unwrap_or_else(|| panic!("{}: not `library<TAB>digest`: {l:?}", path.display()));
            (library.to_string(), recorded.to_string())
        })
        .collect()
}

/// Rewrites [`GOLDEN_FILE`] with `rows` in place of the rows of the same
/// libraries, keeping the comment lines.
fn write_goldens(repo: &Path, rows: &BTreeMap<String, String>) {
    let path = repo.join(GOLDEN_FILE);
    let text = std::fs::read_to_string(&path).unwrap_or_default();
    let mut all = read_goldens_text(&text);
    all.extend(rows.iter().map(|(k, v)| (k.clone(), v.clone())));
    let mut out: String = text
        .lines()
        .filter(|l| l.starts_with(COMMENT))
        .map(|l| format!("{l}\n"))
        .collect();
    for (library, recorded) in &all {
        out.push_str(&format!("{library}{ROW_SEPARATOR}{recorded}\n"));
    }
    std::fs::write(&path, out).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
}

fn read_goldens_text(text: &str) -> BTreeMap<String, String> {
    text.lines()
        .filter(|l| !l.is_empty() && !l.starts_with(COMMENT))
        .filter_map(|l| l.split_once(ROW_SEPARATOR))
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .collect()
}

/// A request for one build of `port` into `out`, with its own scratch.
fn request<'a>(
    builder: &'a Path,
    wasmtime: &'a Path,
    input: &'a Path,
    port: &'a Port,
    out: &'a Outputs,
    scratch: &'a Path,
) -> stage2::Request<'a> {
    let (_, library, _, rust_types, _) = *port;
    stage2::Request {
        builder,
        wasmtime,
        package: input,
        library,
        target: TRIPLE,
        object: &out.object,
        interface: &out.interface,
        binding: &out.binding,
        rust_types,
        scratch,
    }
}

/// What the builder did with one build: its outcome, or why it did not run.
type Built = Result<stage2::Outcome, String>;

/// Preserve progress even if a later compiler-sized library exhausts the host.
/// Only a completed differential emits the receipt consumed by the flip gate.
fn write_coverage(repo: &Path, coverage: &Coverage) {
    if let Some(path) = std::env::var_os(COVERAGE_REPORT_ENV).filter(|p| !p.is_empty()) {
        let path = repo.join(path);
        std::fs::write(&path, coverage.report())
            .unwrap_or_else(|e| panic!("{COVERAGE_REPORT_ENV}: {e}"));
    }
}

#[test]
fn stage2_port_builder_is_reproducible() {
    let backend = Backend::from_environment().unwrap();
    let Some(builder) = env_path(stage2::BUILDER_ENV) else {
        assert!(
            !bazel() && backend != Backend::Sh7,
            "missing {}",
            stage2::BUILDER_ENV
        );
        eprintln!(
            "{} is not set; the Stage 2 port builder gate did not run",
            stage2::BUILDER_ENV
        );
        return;
    };
    // The second build uses the precompiled builder when there is one.
    let precompiled = env_path(PRECOMPILED_BUILDER_ENV);
    if backend == Backend::Sh7 {
        assert!(
            precompiled.is_none(),
            "SH7 must verify both builds from the raw component"
        );
        backend.verify_builder(&builder).unwrap();
    } else if bazel() {
        assert!(
            precompiled.is_some(),
            "Bazel must pass {PRECOMPILED_BUILDER_ENV}"
        );
    }
    let wasmtime = stage2::builder_host().unwrap();
    let wasmtime = std::fs::canonicalize(&wasmtime).unwrap_or(wasmtime);
    let repo = repo();
    let scratch =
        std::env::temp_dir().join(format!("vesper-stage2-builder-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);
    let (mut interface, mut binding, mut object) =
        (Tally::default(), Tally::default(), Tally::default());
    let all = all_ports(&repo);
    let listed = required_objects(&all);
    let shard = Shard::from_environment();
    let ports: Vec<&Port> = all
        .iter()
        .enumerate()
        .filter(|(i, p)| selected(p.1) && i % shard.total == shard.index)
        .map(|(_, p)| p)
        .collect();
    if backend == Backend::Sh7 {
        assert_eq!(shard.total, 1, "SH7 requires an unsharded coverage report");
        assert_eq!(ports.len(), all.len(), "SH7 requires every port");
    }
    // What the builder did with each object, for the coverage report.
    let mut coverage = Coverage::default();
    let goldens = read_goldens(&repo);
    let bless = std::env::var(BLESS_ENV).as_deref() == Ok("1");
    let mut blessed: BTreeMap<String, String> = BTreeMap::new();
    // Each declined object's first error line, so each refusal can go to
    // the lane that owns it.
    let mut refusals: Vec<(&'static str, String)> = Vec::new();
    // Libraries whose inputs could not be made, whose two builds disagreed
    // about declining, or whose binding or frozen digest does not match what
    // is committed. They are skipped, so one failure cannot hide the others;
    // the test fails at the end listing every one.
    let mut failed: Vec<(&'static str, String)> = Vec::new();
    // Libraries whose object was written, for the listed-library check.
    let mut built_objects: Vec<&'static str> = Vec::new();
    for port in &ports {
        let (krate, library, _, _, committed) = **port;
        if backend == Backend::Sh7 {
            write_coverage(&repo, &coverage);
            eprintln!("SH7: compiling {library}");
        }
        let dir = scratch.join(library);
        std::fs::create_dir_all(dir.join("input")).unwrap();
        let input = match port_input(port, &repo, &dir.join("input")) {
            Ok(input) => input,
            Err(e) => {
                coverage.record_declined(library, &format!("input: {e}"));
                failed.push((library, format!("input: {e}")));
                continue;
            }
        };
        let first = Outputs::under(&dir.join(FIRST_BUILD), library);
        let second = Outputs::under(&dir.join(SECOND_BUILD), library);
        for d in [dir.join(FIRST_BUILD), dir.join(SECOND_BUILD)] {
            std::fs::create_dir_all(d).unwrap();
        }
        let first_scratch = dir.join("scratch-first");
        let second_scratch = dir.join("scratch-second");
        let one: Built = stage2::build(&request(
            &builder,
            &wasmtime,
            &input,
            port,
            &first,
            &first_scratch,
        ));
        // A builder that did not run (Stage 2's heap ran out in the front
        // end of a large closure, which traps before any status) is a
        // decline, and so is its second run.
        let outcome = match one {
            Ok(outcome) => outcome,
            Err(e) => {
                interface.decline(library, BUILDER_DID_NOT_RUN);
                binding.decline(library, BUILDER_DID_NOT_RUN);
                object.decline(library, BUILDER_DID_NOT_RUN);
                coverage.record_declined(library, BUILDER_DID_NOT_RUN);
                refusals.push((library, e.lines().next().unwrap_or("").to_string()));
                let _ = std::fs::remove_dir_all(&dir);
                continue;
            }
        };
        let request = request(
            precompiled.as_deref().unwrap_or(&builder),
            &wasmtime,
            &input,
            port,
            &second,
            &second_scratch,
        );
        let again: Built = if precompiled.is_some() {
            stage2::build_precompiled(&request)
        } else {
            stage2::build(&request)
        };
        if !matches!(&again, Ok(o) if *o == outcome) {
            coverage.record_declined(library, "second build did not reproduce the first status");
            failed.push((
                library,
                format!(
                    "the second build answered {again:?}, the first {outcome:?}: \
                     the builder is not reproducible"
                ),
            ));
            let _ = std::fs::remove_dir_all(&dir);
            continue;
        }
        if outcome.export == 0 {
            interface.compare(library, &first.interface, &second.interface);
            binding.compare(library, &first.binding, &second.binding);
            // The committed binding is what the compiler generates.
            let path = repo.join(CRATES_DIR).join(krate).join(committed);
            let text = std::fs::read_to_string(&first.binding).unwrap_or_default();
            if (path.is_file() || backend == Backend::Sh7)
                && let Err(e) = vesper_port_harness::check_binding(&path, &text)
            {
                failed.push((library, e));
            }
        } else {
            let why = reason(EXPORT_DECLINES, outcome.export);
            interface.decline(library, why);
            binding.decline(library, why);
        }
        if outcome.object == 0 {
            let reproduced = object.compare(library, &first.object, &second.object);
            if reproduced && backend == Backend::Sh7 {
                let binding = repo.join(CRATES_DIR).join(krate).join(committed);
                if let Err(e) = port_object::verify(&first, &binding, library) {
                    let why = format!("invalid port object: {e}");
                    coverage.record_declined(library, &why);
                    failed.push((library, why));
                    let _ = std::fs::remove_dir_all(&dir);
                    continue;
                }
            }
            // The sizes of the reference objects are gone with the Rust
            // compiler: only this object's size is recorded.
            let size = std::fs::metadata(&first.object).map_or(0, |m| m.len());
            if reproduced {
                built_objects.push(library);
                coverage.record_built(library, NO_REFERENCE_BYTES, size);
            } else {
                coverage.record_declined(library, "missing, empty or different object");
            }
            // Only Cranelift's bytes are the recorded ones.
            if krate == FROZEN_CRATE && backend == Backend::Cranelift {
                let actual = digest(&first.object);
                if bless {
                    blessed.insert(library.to_string(), actual);
                } else {
                    match goldens.get(library) {
                        Some(recorded) if *recorded == actual => {}
                        Some(recorded) => failed.push((
                            library,
                            format!(
                                "the object is {actual}, {GOLDEN_FILE} records {recorded}; \
                                 review the change and run with {BLESS_ENV}=1 to record it"
                            ),
                        )),
                        None => failed.push((
                            library,
                            format!(
                                "{GOLDEN_FILE} has no row for {library} ({actual}); \
                                 run with {BLESS_ENV}=1 to record it"
                            ),
                        )),
                    }
                }
            }
        } else {
            object.decline(library, reason(OBJECT_DECLINES, outcome.object));
            let first_line = outcome.first_refusal(&first.object, &first_scratch, library);
            let why = if first_line.is_empty() {
                reason(OBJECT_DECLINES, outcome.object)
            } else {
                first_line.as_str()
            };
            coverage.record_declined(library, why);
            if !first_line.is_empty() {
                refusals.push((library, first_line));
            }
        }
        // Free this library's scratch (inputs, requests, outputs) now.
        let _ = std::fs::remove_dir_all(&dir);
    }
    let _ = std::fs::remove_dir_all(&scratch);
    if bless {
        write_goldens(&repo, &blessed);
        eprintln!(
            "{BLESS_ENV}: recorded {} rows in {GOLDEN_FILE}",
            blessed.len()
        );
    }
    interface.report("interfaces", ports.len());
    binding.report("bindings", ports.len());
    object.report("objects", ports.len());
    write_coverage(&repo, &coverage);
    for (library, error) in &refusals {
        eprintln!("  {library}: {error}");
    }
    for (library, error) in &failed {
        eprintln!("  {library} FAILED: {error}");
    }
    assert!(
        failed.is_empty(),
        "{} libraries failed: {:?}",
        failed.len(),
        failed
            .iter()
            .map(|(library, _)| *library)
            .collect::<Vec<_>>()
    );
    assert!(
        interface.differ.is_empty() && binding.differ.is_empty() && object.differ.is_empty(),
        "the port builder is not reproducible: two builds of the same input wrote different bytes"
    );
    let unlisted: Vec<_> = object
        .identical
        .iter()
        .filter(|l| !listed.contains(l))
        .collect();
    if !unlisted.is_empty() {
        eprintln!("  reproducible objects not in stage2_objects.bzl yet: {unlisted:?}");
    }
    let required: Vec<_> = ports
        .iter()
        .map(|p| p.1)
        .filter(|l| listed.contains(l))
        .collect();
    let lost: Vec<_> = required
        .iter()
        .filter(|l| !built_objects.contains(l))
        .collect();
    assert!(
        lost.is_empty(),
        "stage2_objects.bzl lists libraries whose Stage 2 object no longer builds \
         ({BACKEND_ENV}={}; Bazel builds them with the Stage 2 port builder by default): {lost:?}",
        backend.name()
    );
    if ports.len() == all.len() {
        let exports = interface.same.min(binding.same);
        assert!(
            exports >= MIN_EXPORTS,
            "only {exports} interfaces and bindings written"
        );
        assert!(
            object.same >= listed.len(),
            "only {} objects written",
            object.same
        );
    } else if shard.total > 1 {
        // One shard sees only its libraries, so it can only hold itself to
        // the misses the whole list allows: more of them in one shard than
        // in the whole run fails the same run unsharded.
        let export_misses = ports.len() - interface.same.min(binding.same);
        assert!(
            export_misses <= all.len().saturating_sub(MIN_EXPORTS),
            "{export_misses} of this shard's {} libraries wrote no interface or binding; \
             the whole list allows {}",
            ports.len(),
            all.len().saturating_sub(MIN_EXPORTS)
        );
    }
    if backend == Backend::Sh7 {
        for library in &listed {
            assert!(
                interface.identical.contains(library) && binding.identical.contains(library),
                "SH7 did not reproduce the interface and binding for {library}"
            );
        }
        println!(
            "flip-gate differential differences=0 cases={}",
            listed.len()
        );
    }
}

/// tools/bazel/vesper_port.bzl builds each listed library with the
/// precompiled builder (`stage2::build_precompiled`), and
/// `vesper-port-build` answers any failure there with the Rust compiler. So
/// a precompiled builder that cannot run at all (#6493: a `.cwasm` compiled
/// with other Wasmtime options than it runs with) leaves every listed port
/// on Rust while a gate that only runs the raw component stays green. Build
/// one listed library with each and require the same bytes (#6549). Only the
/// first shard runs it. SH7 runs the same raw probe and requires that
/// invoking the precompiled path fail before it can run a component.
#[test]
fn precompiled_builder_builds_a_listed_port() {
    let builder = env_path(stage2::BUILDER_ENV);
    let precompiled = env_path(PRECOMPILED_BUILDER_ENV);
    let sh7 = Backend::from_environment().unwrap() == Backend::Sh7;
    if sh7 {
        assert!(builder.is_some(), "SH7 requires {}", stage2::BUILDER_ENV);
        assert!(
            precompiled.is_none(),
            "SH7 forbids {PRECOMPILED_BUILDER_ENV}"
        );
        assert_eq!(
            Shard::from_environment().total,
            1,
            "SH7 requires the complete probe"
        );
    }
    if builder.is_none() || (!sh7 && precompiled.is_none()) {
        assert!(
            !bazel(),
            "Bazel must pass {} and {PRECOMPILED_BUILDER_ENV}",
            stage2::BUILDER_ENV
        );
        eprintln!(
            "{} or {PRECOMPILED_BUILDER_ENV} is not set; the precompiled builder check did not run",
            stage2::BUILDER_ENV
        );
        return;
    }
    let builder = builder.unwrap();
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
    let (_, library, _, _, _) = *port;
    let wasmtime = stage2::builder_host().unwrap();
    let wasmtime = std::fs::canonicalize(&wasmtime).unwrap_or(wasmtime);
    let dir =
        std::env::temp_dir().join(format!("vesper-stage2-precompiled-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("input")).unwrap();
    let input = port_input(port, &repo, &dir.join("input")).unwrap();
    let raw = Outputs::under(&dir.join("raw"), library);
    let fast = Outputs::under(&dir.join("precompiled"), library);
    for d in [dir.join("raw"), dir.join("precompiled")] {
        std::fs::create_dir_all(d).unwrap();
    }
    let expected = stage2::build(&request(
        &builder,
        &wasmtime,
        &input,
        port,
        &raw,
        &dir.join("scratch-raw"),
    ))
    .unwrap_or_else(|e| panic!("the port builder did not run: {e}"));
    assert!(
        expected.built(),
        "the port builder declined {library}: {expected:?}"
    );
    let outcome = stage2::build_precompiled(&request(
        precompiled.as_deref().unwrap_or(&builder),
        &wasmtime,
        &input,
        port,
        &fast,
        &dir.join("scratch-precompiled"),
    ));
    if sh7 {
        let error = outcome.unwrap_err();
        assert!(error.contains("requires the raw port builder"), "{error}");
        assert!(!fast.object.exists());
        std::fs::remove_dir_all(&dir).unwrap();
        return;
    }
    let outcome = outcome.unwrap_or_else(|e| {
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
        ("object", &raw.object, &fast.object),
        ("interface", &raw.interface, &fast.interface),
        ("binding", &raw.binding, &fast.binding),
    ] {
        assert!(
            std::fs::read(a).unwrap() == std::fs::read(b).unwrap(),
            "the precompiled port builder's {what} of {library} differs from the component's"
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every library tools/bazel/vesper_port.bzl builds with the builder by
/// default is a port library or the native backend, so a typo cannot leave a
/// port on Rust.
fn required_objects(all: &[Port]) -> Vec<&'static str> {
    let mut listed = Vec::new();
    for library in stage2::default_objects()
        .into_iter()
        .chain(stage2::scheduled_objects())
    {
        assert!(
            !listed.contains(&library),
            "duplicate required object {library}"
        );
        assert!(
            all.iter().filter(|p| p.1 == library).count() == 1,
            "stage2_objects.bzl must name exactly one port for {library}"
        );
        listed.push(library);
    }
    assert!(!listed.is_empty(), "no required Stage 2 objects");
    listed
}

#[test]
fn default_objects_are_port_libraries() {
    required_objects(&all_ports(&repo()));
}

/// Every library of [`FROZEN_CRATE`] has a recorded digest, so a new pilot
/// library cannot dodge the golden.
#[test]
fn frozen_libraries_have_recorded_objects() {
    let repo = repo();
    let goldens = read_goldens(&repo);
    for port in all_ports(&repo).iter().filter(|p| p.0 == FROZEN_CRATE) {
        assert!(
            goldens.contains_key(port.1),
            "{GOLDEN_FILE} has no row for {}; build it with {BLESS_ENV}=1",
            port.1
        );
    }
    for library in goldens.keys() {
        assert!(
            all_ports(&repo)
                .iter()
                .any(|p| p.0 == FROZEN_CRATE && p.1 == library),
            "{GOLDEN_FILE} records {library}, which {FROZEN_CRATE} does not link"
        );
    }
}
