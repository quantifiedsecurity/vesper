//! `@vesper-std/arena`, `graph`, `intern` and `sort` at the sizes the
//! evaluator cannot run (moved from the root tests std_arena, std_graph,
//! std_intern and std_sort, #6846), and every std package checked on its own.
//!
//! The programs are the Vesper modules packages/vesper-std/tests/src/*_model.ves,
//! whose `@case` tests run the small sizes on the evaluator
//! (`vesper test packages/vesper-std/tests`, imported_source_tests.rs). Here
//! each module becomes the `main.ves` of a temporary driver package, with a
//! `main` that runs the large sizes and compares them with the value the Rust
//! model computed (arena: a recursive evaluation; graph: petgraph; intern: a
//! `HashMap`; sort: `sort_unstable`, `sort_by_key`, `total_cmp`); `vesper
//! build` links it into an executable whose exit status is 0 when every
//! value matches, else the number of the first that does not. The models are
//! not in the tree; the values were recorded from them at commit 72f569d
//! (tests/std_*.rs), and the evaluator tests hold the small sizes' values.
//! The Strata conformance traces too heavy for the evaluator replay here.
mod support;

use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The std packages under packages/vesper-std that must check alone.
const STD_PACKAGES: [&str; 8] = [
    "core",
    "collections",
    "bytes",
    "fmt",
    "arena",
    "graph",
    "intern",
    "sort",
];

/// Capabilities a std package's ceiling may name.
const STD_CEILING: [&str; 2] = ["Fail", "Alloc"];

/// The tree size of the large arena run.
const ARENA_NODES: u64 = 100_000;
/// The model's value of the tree of `ARENA_NODES` nodes grown from seed 12345.
const ARENA_TREE: u64 = 14_723_545_346_206_203_904;
/// The model's fold of the checked-access results.
const ARENA_CHECKED: u64 = 27_320_971_840_032;
/// The model's fold over the large graph sizes.
const GRAPH_RANDOM: u64 = 1_626_083_037_471_725_544;
/// The model's value of the 100,000-node cycle graph.
const GRAPH_DEEP: u64 = 4_157_905_494_064_639_174;
/// The names interned by the large intern run, and how many are distinct.
const INTERN_COUNT: u64 = 60_000;
const INTERN_DISTINCT: u64 = 9_000;
/// The model's fold of that run.
const INTERN_FOLD: u64 = 12_308_791_995_450_032_908;
/// The model's fold over the large sort lengths.
const SORT_FOLD: u64 = 10_130_387_136_403_195_081;
/// The model's fold of the saturating and constant-time helpers.
const SORT_HELPERS: u64 = 11_640_522_255_910_037_753;

/// The exit status of a driver whose values all match.
const ALL_MATCH: i32 = 0;

/// The Strata conformance traces of #847 (crates/vesper-alloc/tests/fixtures/
/// strata/) the evaluator is too slow to replay: the trace file's stem, the
/// arguments of `map_trace(seed, ops, space, mode)` or `seq_trace(seed, ops)`,
/// and the FNV-1a 64 hash of the trace without its `#` lines.
const MAP_TRACES: [(&str, [u64; 4], u64); 4] = [
    (
        "cache_btree_dense_churn",
        [2, 6000, 700, 0],
        6_161_699_746_893_147_770,
    ),
    (
        "cache_btree_wide",
        [3, 8000, 1_099_511_627_776, 0],
        4_255_307_386_707_842_289,
    ),
    (
        "cache_btree_ascending",
        [4, 3000, 0, 1],
        4_294_072_897_348_008_804,
    ),
    (
        "cache_btree_descending",
        [5, 3000, 0, 2],
        12_800_393_925_184_698_949,
    ),
];
const SEQ_TRACES: [(&str, [u64; 2], u64); 1] =
    [("chunk_seq_deep", [12, 12_000], 4_010_242_617_019_847_645)];
/// The traces the evaluator replays in packages/vesper-std/tests/src/main.ves.
const EVALUATOR_TRACES: [(&str, u64); 2] = [
    ("cache_btree_small_churn", 3_431_401_513_533_381_049),
    ("chunk_seq_small", 2_412_578_275_259_813_095),
];

/// FNV-1a 64 offset basis and prime.
const FNV_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

struct Temp(PathBuf);

impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-std-models-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn links_executables() -> bool {
    cfg!(unix)
        && Command::new("cc")
            .arg("--version")
            .output()
            .is_ok_and(|o| o.status.success())
}

/// The text of a module of the std tests package.
fn model(name: &str) -> String {
    let path = support::repo_root()
        .join("packages/vesper-std/tests/src")
        .join(format!("{name}_model.ves"));
    fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// A temporary package `@local/model-driver` whose `main.ves` is `source`,
/// depending on the std packages `deps` (directories under packages/vesper-std).
fn driver(source: &str, deps: &[&str]) -> Temp {
    let temp = Temp::new();
    let std = support::repo_root().join("packages/vesper-std");
    let mut manifest = String::from(
        "[package]\nname = \"@local/model-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Fail\", \"Alloc\"]\n\n[dependencies]\n",
    );
    for dep in deps {
        manifest.push_str(&format!(
            "\"@vesper-std/{dep}\" = {{ version = \"^0.1\", path = \"{}\" }}\n",
            std.join(dep).display().to_string().replace('\\', "/")
        ));
    }
    fs::write(temp.0.join("Loom.toml"), manifest).unwrap();
    fs::create_dir_all(temp.0.join("src")).unwrap();
    fs::write(temp.0.join("src/main.ves"), source).unwrap();
    temp
}

/// Builds the driver and runs it; its exit status must be `ALL_MATCH`.
fn assert_executable_matches(dir: &Temp) {
    if !links_executables() {
        return;
    }
    let exe = dir.0.join("driver");
    let built = support::vesper()
        .arg("build")
        .arg(&dir.0)
        .arg("-o")
        .arg(&exe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build failed\n{}{}",
        String::from_utf8_lossy(&built.stdout),
        String::from_utf8_lossy(&built.stderr)
    );
    let ran = Command::new(&exe).output().unwrap();
    assert_eq!(
        ran.status.code(),
        Some(ALL_MATCH),
        "the executable's exit status numbers the first value that differs from the model"
    );
}

/// `main`: 0 when each `(call, expected)` holds, else the 1-based number of
/// the first that does not.
fn main_comparing(checks: &[(String, u64)]) -> String {
    let mut body = String::new();
    for (n, (call, expected)) in checks.iter().enumerate() {
        body.push_str(&format!(
            "    if {call} != {expected} {{\n        return {};\n    }}\n",
            n + 1
        ));
    }
    format!("\nfn main() -> u64 {{\n{body}    0\n}}\n")
}

#[test]
fn both_tree_shapes_match_the_model_as_an_executable() {
    let checks = [
        (format!("tree_box({ARENA_NODES})"), ARENA_TREE),
        (format!("tree_arena({ARENA_NODES})"), ARENA_TREE),
        (format!("tree_forward({ARENA_NODES})"), ARENA_TREE),
        ("checked()".to_string(), ARENA_CHECKED),
    ];
    let dir = driver(&(model("arena") + &main_comparing(&checks)), &["arena"]);
    assert_executable_matches(&dir);
}

#[test]
fn graph_algorithms_match_petgraph_as_an_executable() {
    let checks = [
        ("random(true)".to_string(), GRAPH_RANDOM),
        ("deep()".to_string(), GRAPH_DEEP),
    ];
    let dir = driver(&(model("graph") + &main_comparing(&checks)), &["graph"]);
    assert_executable_matches(&dir);
}

#[test]
fn interning_matches_the_model_as_an_executable() {
    let checks = [(
        format!("run({INTERN_COUNT}, {INTERN_DISTINCT})"),
        INTERN_FOLD,
    )];
    let dir = driver(&(model("intern") + &main_comparing(&checks)), &["intern"]);
    assert_executable_matches(&dir);
}

#[test]
fn sorts_match_the_model_as_an_executable() {
    let checks = [("sorts(true)".to_string(), SORT_FOLD)];
    let dir = driver(&(model("sort") + &main_comparing(&checks)), &["sort"]);
    assert_executable_matches(&dir);
}

#[test]
fn sort_helpers_match_the_model_as_an_executable() {
    let checks = [("helpers()".to_string(), SORT_HELPERS)];
    let dir = driver(
        &(model("sort_helpers") + &main_comparing(&checks)),
        &["core", "bytes"],
    );
    assert_executable_matches(&dir);
}

/// FNV-1a 64 of a Strata trace file's non-comment lines, newlines included.
fn trace_hash(stem: &str) -> u64 {
    let path = support::repo_root()
        .join("crates/vesper-alloc/tests/fixtures/strata")
        .join(format!("{stem}.trace"));
    let text = fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("{}: {e}", path.display()))
        .replace("\r\n", "\n");
    let mut h = FNV_BASIS;
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        for b in line.bytes().chain(*b"\n") {
            h = (h ^ u64::from(b)).wrapping_mul(FNV_PRIME);
        }
    }
    h
}

/// The hashes written into the tests are those of the checked-in traces.
#[test]
fn the_recorded_trace_hashes_are_those_of_the_checked_in_traces() {
    for (stem, _, hash) in MAP_TRACES {
        assert_eq!(trace_hash(stem), hash, "{stem}");
    }
    for (stem, _, hash) in SEQ_TRACES {
        assert_eq!(trace_hash(stem), hash, "{stem}");
    }
    for (stem, hash) in EVALUATOR_TRACES {
        assert_eq!(trace_hash(stem), hash, "{stem}");
    }
}

/// The Vesper `CacheBTree` and `RadixSeq` regenerate the large traces byte
/// for byte (the trace generators return the hash of the text they produce).
#[test]
fn conformance_traces_replay_identically_as_an_executable() {
    // packages/vesper-std/tests/src/traces.ves is one `test { ... }` block;
    // the driver takes its body as top-level items.
    let traces =
        fs::read_to_string(support::repo_root().join("packages/vesper-std/tests/src/traces.ves"))
            .unwrap();
    let open = traces.find("test {").unwrap() + "test {".len();
    let close = traces.rfind('}').unwrap();
    let body = &traces[open..close];
    let mut checks = Vec::new();
    for (_, [seed, ops, space, mode], hash) in MAP_TRACES {
        checks.push((format!("map_trace({seed}, {ops}, {space}, {mode})"), hash));
    }
    for (_, [seed, ops], hash) in SEQ_TRACES {
        checks.push((format!("seq_trace({seed}, {ops})"), hash));
    }
    let source = format!("{body}{}", main_comparing(&checks));
    let dir = driver(&source, &["core", "collections", "fmt"]);
    assert_executable_matches(&dir);
}

/// Every std package checks on its own, within a capability ceiling of at
/// most `Fail` and `Alloc`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn every_std_package_checks_on_its_own_within_the_ceiling() {
    let std = support::repo_root().join("packages/vesper-std");
    for name in STD_PACKAGES {
        let dir = std.join(name);
        let out = support::vesper().arg("check").arg(&dir).output().unwrap();
        assert!(
            out.status.success(),
            "{name}: {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        let manifest = fs::read_to_string(dir.join("Loom.toml")).unwrap();
        assert!(
            manifest.contains(&format!("name = \"@vesper-std/{name}\"")),
            "{name}"
        );
        let ceiling = manifest
            .lines()
            .find_map(|l| l.strip_prefix("capability_ceiling = "))
            .unwrap_or_else(|| panic!("{name}: no capability_ceiling"));
        for cap in ceiling.trim_matches(['[', ']']).split(',') {
            let cap = cap.trim().trim_matches('"');
            assert!(
                cap.is_empty() || STD_CEILING.contains(&cap),
                "{name}: capability {cap} is above the std ceiling"
            );
        }
    }
}
