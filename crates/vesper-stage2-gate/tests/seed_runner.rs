//! The bootstrap seed's C wasm runner (`bootstrap/seed/runner/vwasm.c`,
//! frozen, SH6 lane 2, #1397) against Wasmtime on what Stage 2 builds, with
//! no Rust compiler: stage A (today's `@vesper/stage2`, built by the
//! committed seed) builds every program. Moved from the root package's
//! tests/stage2_seed_runner.rs, whose programs the Rust wasm backend built
//! (#2861).
//!
//! - Every single-file program of the corpus (`tests/fixtures`, `examples`)
//!   with a parameterless `main` that stage A builds runs twice, on the
//!   component's core module: in Wasmtime's core-module API and in vwasm,
//!   with the same WASI 0.2 imports. The two must agree on trap versus
//!   return, the flat results (bit patterns), the bytes written to stdout
//!   and a digest of the whole linear memory after the call.
//! - The Stage 1 front end (packages/vesper-compiler), built by stage A and
//!   run by vwasm, computes every result bootstrap/stage1.lock records.
//! - Canonical ABI reentry with an allocator that grows memory on every
//!   call keeps live values.
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use std::process::Command;
use support::packages::{build_compiler_package_probe, write_probe};
use support::{Compiler, fresh, repo, with_large_stack};
use vwasm::{Outcome, build_runner, entry_export, vwasm_run};

// Compile the same checkout once for this test process. Only the immutable
// compiler and its symbol map are shared. PreparedComponent::run creates a
// new store, guest instance and WASI context for each individual build.
fn shared_stage_a() -> std::sync::Arc<Compiler> {
    use std::sync::{Arc, OnceLock};
    static STAGE: OnceLock<Arc<Compiler>> = OnceLock::new();
    Arc::clone(STAGE.get_or_init(|| Arc::new(support::stage_a(&fresh("seed-runner-stage-a")))))
}

/// Wasmtime fuel of one corpus program.
const FUEL: u64 = 20_000_000;
/// The corpus directories, relative to the repository.
const CORPUS_DIRS: [&str; 2] = ["tests/fixtures", "examples"];
/// The largest corpus source stage A is asked to build.
const MAX_CORPUS_BYTES: u64 = 1 << 20;
/// The fewest corpus programs that must be compared.
const MIN_COMPARED: usize = 50;
/// Region fixtures accepted by the Rust Wasm backend. Keep their compilation
/// mandatory even though the runner differential skips other Stage 2 refusals.
const REGION_FIXTURES: &[&str] = &[
    "accounting.ves",
    "aggregates.ves",
    "commit_reclaim.ves",
    "fault_bound.ves",
    "fault_sequence.ves",
    "linear_take.ves",
    "nested_functions.ves",
    "recursion.ves",
    "sequence.ves",
];

// Keep this fixture local to the gate. Adding it to the shared corpus
// changes the programs selected by other tests' positional sampling.
const REGION_CLOSURES: &str = r#"
// A closure can use a region from inside its scope, or open its own region.
fn main() -> i64 {
    let read = region outside {
        || region inner {
            let p = inner.box(20);
            inner.get(p)
        }
    };
    region r {
        let p = r.box(22);
        let local = || r.get(p);
        wrapping_add(read(), local())
    }
}
"#;

/// A package named `@vesper-test/<stem>` with no dependencies.
fn manifest(stem: &str) -> String {
    format!("[package]\nname = \"@vesper-test/{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n")
}

/// Builds `src` as the whole `src/lib.ves` of a package in `<dir>/wrap`.
fn build(compiler: &Compiler, dir: &Path, stem: &str, src: &str) -> Result<Vec<u8>, String> {
    write_probe(&dir.join("wrap"), &manifest(stem), src);
    build_compiler_package_probe(compiler, dir)
}

/// Every `.ves` file under the corpus directories, sorted, skipping
/// packages (a directory with a Loom.toml) and build output.
fn corpus_files() -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                let name = p.file_name().unwrap_or_default().to_string_lossy();
                if !(name == "target" || name.starts_with('.') || p.join("Loom.toml").exists()) {
                    walk(&p, out);
                }
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for d in CORPUS_DIRS {
        walk(&repo().join(d), &mut out);
    }
    out
}

/// Whether `src` declares a parameterless `main` that returns.
fn eligible(src: &str) -> bool {
    src.contains("fn main() ") && !src.contains("fn main() -> Never")
}

#[test]
fn stage2_reads_aggregate_constants_from_static_data() {
    with_large_stack(|| {
        let dir = fresh("static-aggregate-constants");
        let compiler = shared_stage_a();
        let source = r#"
copy struct Board { row: [u64; 2], low: i64 }
const ALIAS: Board = SOURCE;
const SOURCE: Board = {
    let row = ROW;
    let low: i64 = -4;
    Board { row, low }
};
const ROW: [u64; 2] = {
    let row = ORIGINAL.row;
    let word = row[1];
    let first = word;
    let word = SECOND;
    [first, word]
};
const SECOND: u64 = ORIGINAL.row[0];
const ORIGINAL: Board = Board {
    row: [0xfedc_ba98_7654_323bu64, 0x0123_4567_89ab_cdefu64],
    low: 0
};
fn main() -> u64 {
    let mut local = ALIAS;
    local.row[0] = 0;
    if local.row[0] == 0 && ALIAS.low == -4i64 {
        ALIAS.row[0] +% ALIAS.row[1]
    } else {
        0
    }
}
"#;
        let component = build(&compiler, &dir, "nested-static-tables", source).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let words = [
            0x0123_4567_89ab_cdefu64.to_le_bytes(),
            0xfedc_ba98_7654_323bu64.to_le_bytes(),
        ]
        .concat();
        assert!(core.windows(words.len()).any(|bytes| bytes == words));
        let wide = r#"
copy struct WideTable { first: u128, second: i128 }
const FIRST: u128 = 0x1133557799bbddff0123456789abc001u128 +% 41u128;
const SECOND: i128 = -0x00112233445566778899aabbccddeeffi128 -% 22i128;
const TABLE: WideTable = WideTable { first: FIRST, second: SECOND };
fn main() -> u64 {
    let mut local = TABLE;
    local.first = 0;
    if local.first == 0u128 && TABLE.first == 0x1133557799bbddff0123456789abc02au128
        && TABLE.second == -0x00112233445566778899aabbccddef15i128
    { 42 } else { 0 }
}
"#;
        let component = build(&compiler, &dir, "wide-static-tables", wide).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        for value in [
            0x1133_5577_99bb_ddff_0123_4567_89ab_c02au128.to_le_bytes(),
            (-0x0011_2233_4455_6677_8899_aabb_ccdd_ef15i128).to_le_bytes(),
        ] {
            assert!(core.windows(value.len()).any(|bytes| bytes == value));
        }
        let enums = r#"
copy enum Reading { Missing, Sample(u128, f32) }
const READING: Reading = Reading::Sample(340282366920938463463374607431768211455, -1.5);
const MISSING: Reading = Reading::Missing;
const OPT: Option[u64] = Option::Some(42);
fn main() -> u64 {
    match (READING, MISSING, OPT) {
        (Reading::Sample(n, x), Reading::Missing, Option::Some(value)) =>
            if n == 340282366920938463463374607431768211455 && x == -1.5f32 { value } else { 0 },
        _ => 0,
    }
}
"#;
        let component = build(&compiler, &dir, "static-enum-tables", enums).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let payload = u64::from((-1.5f32).to_bits()).to_le_bytes();
        assert!(core.windows(payload.len()).any(|bytes| bytes == payload));
        let scalars = r#"
const FLAT: f32 = (16_777_216.0 + 1.0) - 16_777_216.0;
const NEGATIVE_ZERO: f32 = -0.0;
const NAN: f64 = 0.0 / 0.0;
const NEGATIVE_NAN: f64 = -NAN;
const INF: f32 = 1.0 / 0.0;
const TOTAL: f64 = 40.5 + 1.5;
const NUMBERS: [f64; 2] = [TOTAL, TOTAL / 2.0];
const NAME: Str = LABEL;
const LABEL: Str = "ok";
const WORDS: [u64; 2] = {
    let value: u64 = 0x1234_5678_9abc_def0;
    [value +% 1, ~value]
};
const TRUTH: bool = {
    let x: bool = true;
    !x || x
};
const SIGNED: [i64; 2] = {
    let value: i64 = 37_014_234_111;
    [-value, value]
};
fn main() -> u64 {
    if FLAT == 0.0f32 && NEGATIVE_ZERO.to_bits() == 0x8000_0000u32
        && NAN.to_bits() == 0x7ff8_0000_0000_0000u64
        && NEGATIVE_NAN.to_bits() == 0xfff8_0000_0000_0000u64 && INF.to_bits() == 0x7f80_0000u32
        && NUMBERS[0] == 42.0 && NUMBERS[1] == 21.0 && NAME.len() == 2
        && TRUTH && WORDS[0] +% WORDS[1] == 0 && SIGNED[0] == -37_014_234_111i64 {
        42
    } else {
        0
    }
}
"#;
        let component = build(&compiler, &dir, "checked-scalar-tables", scalars).unwrap();
        assert_eq!(
            support::run(&component, &support::Ctx::default()).unwrap(),
            42
        );
        let core = vwasm::first_core_module(&component).expect("core module");
        let values = [42.0f64.to_le_bytes(), 21.0f64.to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
        let word = 0x1234_5678_9abc_def0u64;
        let values = [(word + 1).to_le_bytes(), (!word).to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
        let word = 37_014_234_111i64;
        let values = [(-word).to_le_bytes(), word.to_le_bytes()].concat();
        assert!(core.windows(values.len()).any(|bytes| bytes == values));
    });
}

#[test]
fn vwasm_matches_wasmtime_on_the_corpus() {
    with_large_stack(|| {
        let dir = fresh("vwasm-corpus");
        let runner = build_runner(&dir);
        let a = shared_stage_a();
        let engine = vwasm::core_engine();
        let export = entry_export();
        let region_dir = repo().join("tests/fixtures/regions");
        let (mut compared, mut traps, mut fuel_skips, mut refused, mut imports) =
            (0usize, 0usize, 0usize, 0usize, 0usize);
        let mut diffs = vec![];
        for (tag, path) in corpus_files().into_iter().enumerate() {
            if std::fs::metadata(&path).map_or(true, |m| m.len() > MAX_CORPUS_BYTES) {
                continue;
            }
            let Ok(src) = std::fs::read_to_string(&path) else {
                continue;
            };
            if !eligible(&src) {
                continue;
            }
            let name = path
                .strip_prefix(repo())
                .unwrap_or(&path)
                .display()
                .to_string();
            let region_fixture = path
                .parent()
                .filter(|parent| *parent == region_dir)
                .and_then(|_| path.file_name())
                .and_then(|file| file.to_str());
            let result = build(&a, &dir, &format!("corpus-{tag}"), &src);
            let region_error = match region_fixture {
                Some("reject_escape_closure.ves") => {
                    Some("E0791: a reference into region 'r' escapes its block as fn() -> i64")
                }
                Some("reject_cross_region.ves") => Some("E0792: this box belongs to region@"),
                Some("reject_escape_struct.ves") => {
                    Some("E0791: a reference into region 'r' escapes its block as")
                }
                Some("reject_signature.ves") => Some(
                    "E0797: the first argument of RegionBox must name a region capability in scope, found r",
                ),
                Some("reject_use_after_rewind.ves" | "fault_stale.ves") => {
                    Some("E0796: region box 'b' is used after a rewind discarded its allocation")
                }
                _ => None,
            };
            if let Some(expected) = region_error {
                match result {
                    Err(error) if error.contains(expected) => {}
                    Err(error) => diffs.push(format!("{name}: expected {expected}, got {error}")),
                    Ok(_) => diffs.push(format!("{name}: Stage 2 compiled a rejected fixture")),
                }
                continue;
            }
            let component = match result {
                Ok(component) => component,
                Err(error) => {
                    refused += 1;
                    if region_fixture.is_some_and(|file| REGION_FIXTURES.contains(&file)) {
                        diffs.push(format!("{name}: Stage 2 refused a region fixture: {error}"));
                    }
                    continue;
                }
            };
            let Some(core) = vwasm::first_core_module(&component) else {
                diffs.push(format!("{name}: the component holds no core module"));
                continue;
            };
            if !vwasm::imports_served(&engine, core) {
                imports += 1;
                continue;
            }
            let Some(expected) = vwasm::wasmtime_run(&engine, core, &export, FUEL) else {
                fuel_skips += 1;
                continue;
            };
            if let Some(value) = match region_fixture {
                Some("accounting.ves") => Some(56),
                Some("aggregates.ves") => Some(39),
                Some("commit_reclaim.ves") => Some(17),
                Some("linear_take.ves") => Some(8),
                Some("nested_functions.ves") => Some(32),
                Some("recursion.ves") => Some(165),
                _ => None,
            } && !matches!(&expected, Outcome::Ok { results, .. } if results == &[value])
            {
                diffs.push(format!("{name}: expected {value}, got {expected:?}"));
            }
            if matches!(region_fixture, Some("fault_bound.ves")) && expected != Outcome::Trap {
                diffs.push(format!("{name}: expected a region fault, got {expected:?}"));
            }
            let got = vwasm_run(&runner, &dir, &component, &export, tag);
            if expected == Outcome::Trap {
                traps += 1;
            }
            compared += 1;
            if got != expected {
                diffs.push(format!("{name}: wasmtime {expected:?}, vwasm {got:?}"));
            }
        }
        for (tag, (name, src, scalar)) in [
            ("region-closures", REGION_CLOSURES, Some(42)),
            (
                "region-scalar",
                "fn main() -> i64 { region r { 42 } }",
                Some(42),
            ),
            (
                "region-named-capacity",
                "fn main() -> i64 { region r(cap = 16) { 42 } }",
                Some(42),
            ),
        ]
        .into_iter()
        .enumerate()
        {
            let component = build(&a, &dir, name, src).expect("Stage 2 compiles lexical regions");
            let core = vwasm::first_core_module(&component).expect("region core module");
            let expected = vwasm::wasmtime_run(&engine, core, &export, FUEL)
                .expect("region program completes within fuel limit");
            let got = vwasm_run(&runner, &dir, &component, &export, usize::MAX - tag);
            assert_eq!(got, expected, "{name} execution");
            if let Some(value) = scalar {
                assert!(
                    matches!(got, Outcome::Ok { results, .. } if results == [value]),
                    "{name} returns {value}"
                );
            }
        }

        // A diagnostic found in a callee must survive until the result is
        // rendered, even when the checker normally rewinds its scratch heap.
        let wrong_capability = "
            fn get(in box: RegionBox[a, i64]) -> i64 eff [a: Region, b: Region] {
                b.get(box)
            }
            fn main() -> i64 {
                region a {
                    region b {
                        get(a.box(1))
                    }
                }
            }
        ";
        let linear_get = "
            linear struct T { v: i64 }
            fn main() -> i64 {
                region r {
                    let b = r.box(T { v: 1 });
                    let T { v } = r.get(b);
                    v
                }
            }
        ";
        let copy_take = "fn main() -> i64 { region r { let b = r.box(1); r.take(sink b) } }";
        for (name, src, expected) in [
            (
                "region-brands",
                wrong_capability,
                "E0792: this box belongs to region of get",
            ),
            (
                "region-linear-get",
                linear_get,
                "E0793: 'get' needs a copy payload, but T is Linear",
            ),
            (
                "region-copy-take",
                copy_take,
                "E0794: 'take' moves out of a unique box, but i64 is copy and its box may be aliased",
            ),
            (
                "region-record-field",
                "struct Holder { b: RegionBox[r, i64] } fn main() -> i64 { 0 }",
                "E0797: the first argument of RegionBox must name a region capability in scope, found r",
            ),
            (
                "region-reserved",
                "effect Region { fn x(); } fn main() -> i64 { region r { 0 } }",
                "E0797: 'Region' is the built-in Strata region effect",
            ),
            (
                "region-manual-handler",
                "fn main() -> i64 { handle r: Region in { 1 } with { return x => x, } }",
                "E0797: the built-in Region effect cannot be handled by hand",
            ),
            (
                "region-direct-operation",
                "fn main() -> i64 { region r { Region::box(1); 0 } }",
                "E0790: region operations are called through their capability, as in `r.box(value)`",
            ),
            (
                "region-unknown-operation",
                "fn main() -> i64 { region r { r.frob(1); 0 } }",
                "E0790: unknown region operation 'frob'",
            ),
            (
                "region-operation-arity",
                "fn main() -> i64 { region r { r.box(1, 2); 0 } }",
                "E0790: region operation 'box' expects 1 argument, found 2",
            ),
            (
                "region-out-of-scope",
                "fn main() -> i64 { let x = region r { 1 }; region q { r.box(1); 0 } }",
                "E0201: unknown binding 'r'",
            ),
            (
                "region-unhandled-call",
                "fn f() -> i64 eff [r: Region] { r.get(r.box(1)) } fn main() -> i64 { f() }",
                "E0401: unhandled effect 'Region' at 'r'",
            ),
            (
                "region-argument-identity",
                "fn read(b: RegionBox[r, i64]) -> i64 eff [r: Region] { r.get(b) }
                 fn main() -> i64 { region a { region r { let x = a.box(1); read(x) } } }",
                "E0792: expected RegionBox",
            ),
            (
                "region-affine-move",
                "affine struct A { v: i64 }
                 fn main() -> i64 { region r {
                     let b = r.box(A { v: 1 }); let c = b; let A { v } = r.take(sink b); v
                 } }",
                "E0303: use of moved place 'b'",
            ),
            (
                "region-linear-rewind",
                "linear struct T { v: i64 }
                 fn main() -> i64 { region r {
                     let b = r.box(T { v: 1 }); let m = r.checkpoint();
                     r.rewind(sink m); let T { v } = r.take(sink b); v
                 } }",
                "E0795: cannot rewind while the linear region payload 'b' is live",
            ),
            (
                "region-watermark-leak",
                "fn main() -> i64 { region r { let m = r.checkpoint(); 1 } }",
                "E0302: linear value 'm' must be consumed exactly once",
            ),
        ] {
            let error = build(&a, &dir, name, src).expect_err("Stage 2 rejects the region program");
            assert!(error.contains(expected), "{name}: {error}");
        }
        eprintln!(
            "vwasm differential: {compared} runs compared ({traps} traps), {fuel_skips} over the fuel limit, {imports} with other imports, {refused} not built by stage A, {} differ",
            diffs.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
        assert!(diffs.is_empty(), "{}", diffs.join("\n"));
        assert!(
            compared >= MIN_COMPARED,
            "too few programs compared: {compared}"
        );
    });
}

// ---- the Stage 1 front end, built to wasm, under the C runner ------------

/// The Stage 1 front-end sources, in packages/vesper-stage1-runner's order.
const FRONTEND: [&str; 5] = [
    "packages/vesper-compiler/src/lexer.ves",
    "packages/vesper-compiler/src/cursor.ves",
    "packages/vesper-compiler/src/types_items.ves",
    "packages/vesper-compiler/src/expressions.ves",
    "packages/vesper-compiler/src/driver.ves",
];

/// The programs bootstrap/stage1.lock records.
const STAGE1_PROGRAMS: usize = 11;
/// The lock entry of the lexer's byte-class checksum (the others are CST
/// digests of bootstrap/corpus programs).
const BYTE_CLASSES: &str = "lexer-byte-classes";

/// packages/vesper-stage1-runner's `source_module`: the input as `source_len()` and
/// `source_byte(i)`, in 64-byte leaves under eight-way nodes.
fn source_module(bytes: &[u8]) -> String {
    const EFFECTS: &str = "eff [Fail[RuntimeError], Fail[ArithOverflow]]";
    const LEAF: usize = 64;
    const FAN_OUT: usize = 8;
    fn tree(group: &[(String, usize)]) -> String {
        if group.len() == 1 {
            return format!("{}(i)", group[0].0);
        }
        let mid = group.len() / 2;
        format!(
            "if i < {} {{ {} }} else {{ {} }}",
            group[mid].1,
            tree(&group[..mid]),
            tree(&group[mid..])
        )
    }
    let mut out = String::from("\n");
    let mut nodes = Vec::new();
    for (k, chunk) in bytes.chunks(LEAF).enumerate() {
        let mut values: Vec<_> = chunk.iter().map(u8::to_string).collect();
        values.resize(LEAF, "0".into());
        let name = format!("source_leaf_{k}");
        out.push_str(&format!(
            "fn {name}(i: i64) -> i64 {EFFECTS} {{ ({})[i - {}] }}\n",
            values.join(","),
            k * LEAF
        ));
        nodes.push((name, k * LEAF));
    }
    let mut level = 0;
    while nodes.len() > 1 {
        let mut next = Vec::new();
        for (i, group) in nodes.chunks(FAN_OUT).enumerate() {
            let name = format!("source_node_{level}_{i}");
            out.push_str(&format!(
                "fn {name}(i: i64) -> i64 {EFFECTS} {{ {} }}\n",
                tree(group)
            ));
            next.push((name, group[0].1));
        }
        nodes = next;
        level += 1;
    }
    let top = nodes
        .first()
        .map_or_else(|| "-1".into(), |n| format!("{}(i)", n.0));
    let n = bytes.len();
    out.push_str(&format!(
        "fn source_len() -> i64 {{ {n} }}\n\
         fn source_byte(i: i64) -> i64 {{ if i < 0 || i >= {n} {{ -1 }} else {{ \
         handle Fail[ArithOverflow] in {{ handle Fail[RuntimeError] in {{ {top} }} with {{ \
         return v => v, raise(e, r) => -1, }} }} with {{ return v => v, raise(e, r) => -1, }} }} }}\n"
    ));
    out
}

/// `(name, result)` of every program in bootstrap/stage1.lock.
fn stage1_results() -> Vec<(String, i64)> {
    let lock = std::fs::read_to_string(repo().join("bootstrap/stage1.lock")).unwrap();
    let mut out = vec![];
    let mut name = None;
    for line in lock.lines() {
        if let Some(v) = line.strip_prefix("name = ") {
            name = Some(v.trim_matches('"').to_owned());
        } else if let Some(v) = line.strip_prefix("result = ") {
            out.push((name.take().unwrap(), v.parse().unwrap()));
        }
    }
    out
}

/// The Stage 1 front end (packages/vesper-compiler), built by stage A and
/// run by the C runner, computes every result that bootstrap/stage1.lock
/// records for the Cranelift build: the CST digest of each bootstrap corpus
/// program and the lexer's byte-class checksum. Stage 2's entry is `main`,
/// so each program gets one that returns its entry's `i64` as bits.
#[test]
fn stage1_front_end_runs_under_vwasm() {
    with_large_stack(|| {
        let root = repo();
        let dir = fresh("vwasm-stage1");
        let runner = build_runner(&dir);
        let a = shared_stage_a();
        let read_lf = |p: &std::path::Path| -> String {
            std::fs::read_to_string(p).unwrap().replace("\r\n", "\n")
        };
        let frontend: Vec<String> = FRONTEND.iter().map(|p| read_lf(&root.join(p))).collect();
        let frontend = frontend.join("\n");
        let expected = stage1_results();
        assert_eq!(expected.len(), STAGE1_PROGRAMS, "stage1.lock programs");
        let mut failures = vec![];
        for (tag, (name, result)) in expected.iter().enumerate() {
            let (body, entry) = if name == BYTE_CLASSES {
                let probe = read_lf(&root.join("bootstrap/byte-class-probe.ves"));
                (
                    format!("{frontend}{}{probe}", source_module(&[])),
                    "byte_class_probe",
                )
            } else {
                let source = read_lf(&root.join(format!("bootstrap/corpus/{name}.ves")));
                (
                    format!("{frontend}{}", source_module(source.as_bytes())),
                    "parse_main",
                )
            };
            let text = format!("{body}\npub fn main() -> u64 {{ wrapping_u64({entry}()) }}\n");
            let component = match build(&a, &dir, &format!("stage1-{tag}"), &text) {
                Ok(c) => c,
                Err(e) => {
                    failures.push(format!("{name}: stage A refused the front end: {e}"));
                    continue;
                }
            };
            match vwasm_run(&runner, &dir, &component, &entry_export(), tag) {
                Outcome::Ok { results, .. } if results == vec![*result as u64] => {}
                Outcome::Ok { results, .. } => {
                    failures.push(format!("{name}: vwasm {results:?}, stage1.lock {result}"))
                }
                Outcome::Trap => {
                    failures.push(format!("{name}: the front end trapped under vwasm"))
                }
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
        assert!(failures.is_empty(), "{}", failures.join("\n"));
    });
}

/// Exercise canonical ABI reentry with an allocator that grows memory on
/// every call. A live local and operand must survive each host callback.
#[test]
fn wasi_arguments_survive_guest_memory_growth() {
    use wasm_encoder::{
        CodeSection, EntityType, ExportKind, ExportSection, Function, FunctionSection,
        ImportSection, Instruction as I, MemArg, MemorySection, MemoryType, Module, TypeSection,
        ValType::I32,
    };
    /// What `main` returns: 7 + 13 + b'a' + 2 (the argument list's count).
    const EXPECTED: &str = "119";
    /// vwasm's exit status for a usage or load error.
    const LOAD_ERROR: i32 = 2;

    let dir = fresh("vwasm-arguments");
    let runner = build_runner(&dir);
    let mut types = TypeSection::new();
    types.ty().function([I32], []);
    types.ty().function([I32; 4], [I32]);
    types.ty().function([], [I32]);

    let mut imports = ImportSection::new();
    imports.import(
        "wasi:cli/environment@0.2.0",
        "get-arguments",
        EntityType::Function(0),
    );
    let mut funcs = FunctionSection::new();
    funcs.function(1).function(2);
    let mut memory = MemorySection::new();
    memory.memory(MemoryType {
        minimum: 1,
        maximum: Some(4),
        memory64: false,
        shared: false,
        page_size_log2: None,
    });
    let mut exports = ExportSection::new();
    exports.export("cabi_realloc", ExportKind::Func, 1);
    exports.export("main", ExportKind::Func, 2);
    let mut alloc = Function::new([]);
    for op in [
        I::I32Const(1),
        I::MemoryGrow(0),
        I::I32Const(16),
        I::I32Shl,
        I::End,
    ] {
        alloc.instruction(&op);
    }
    let mut main = Function::new([(1, I32)]);
    let addr = MemArg {
        offset: 0,
        align: 0,
        memory_index: 0,
    };
    for op in [
        I::I32Const(7),
        I::LocalSet(0),
        I::I32Const(13),
        I::I32Const(0),
        I::Call(0),
        // Load the first byte of the first argument and add its list count.
        I::I32Const(0),
        I::I32Load(addr),
        I::I32Load(addr),
        I::I32Load8U(addr),
        I::I32Add,
        I::I32Const(4),
        I::I32Load(addr),
        I::I32Add,
        I::LocalGet(0),
        I::I32Add,
        I::End,
    ] {
        main.instruction(&op);
    }
    let mut code = CodeSection::new();
    code.function(&alloc).function(&main);
    let mut module = Module::new();
    module
        .section(&types)
        .section(&imports)
        .section(&funcs)
        .section(&memory)
        .section(&exports)
        .section(&code);
    let path = dir.join("arguments.wasm");
    std::fs::write(&path, module.finish()).unwrap();
    let result = Command::new(&runner)
        .args(["--arg", "a", "--arg", "", "--print"])
        .arg(&path)
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), EXPECTED);

    // An import with the right name and the wrong type must fail at load.
    let mut invalid = Module::new();
    let mut types = TypeSection::new();
    types.ty().function([], []);
    invalid.section(&types).section(&imports);
    std::fs::write(&path, invalid.finish()).unwrap();
    let result = Command::new(runner)
        .arg("--dump")
        .arg(&path)
        .output()
        .unwrap();
    assert_eq!(result.status.code(), Some(LOAD_ERROR));
    assert!(String::from_utf8_lossy(&result.stderr).contains("incorrect signature"));
    std::fs::remove_dir_all(dir).unwrap();
}
