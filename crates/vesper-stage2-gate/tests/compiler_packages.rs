//! Stage 2 (stage A: today's sources built by the committed seed) builds
//! every compiler package's probe and runs it, builds and runs a few
//! lowering smokes (#1397, #2671), and checks that it refuses misused linear `.vsys`
//! handles (#2701). Also checks that every directory under
//! `packages/` is listed in the gate's tables.
mod support;

use support::packages::*;
use support::*;

/// A package with no dependencies, named `@vesper-test/<stem>`.
fn smoke_manifest(stem: &str) -> String {
    format!("[package]\nname = \"@vesper-test/{stem}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n")
}

/// Fixed-array writes, on-demand `Result` ADTs, integer intrinsics and
/// conversions, and `usize`/`isize`.
const LOWERING_SMOKE: &str = "\
fn res_val(flag: bool) -> u64 {
    let r: Result[u64, u64] = if flag {
        Result::Ok(10)
    } else {
        Result::Err(3)
    };
    match r {
        Result::Ok(x) => x,
        Result::Err(e) => e,
    }
}

pub fn main() -> u64 {
    let mut arr: [u32; 4] = [1, 2, 3, 4];
    let idx: u64 = 2;
    arr[1] = 20;
    arr[idx] += 10;
    let (lo, hi) = mul_wide(3, 5);
    let sh = wrapping_shl_u8(1, 3);
    let zero64: i64 = 0;
    let w32: i32 = wrapping_i32(wrapping_sub(zero64, 5));
    let neg_adj: u64 = wrapping_u64(wrapping_add(w32, 7));
    let u: usize = 4;
    let i: isize = 5;
    let us_sum: u64 = wrapping_add(wrapping_u64(u), wrapping_u64(i));
    let arr_sum: u64 = widen_u64(wrapping_add(arr[1], arr[2]));
    wrapping_add(
        wrapping_add(wrapping_add(arr_sum, neg_adj), wrapping_add(widen_u64(sh), us_sum)),
        wrapping_add(wrapping_add(res_val(true), res_val(false)), wrapping_add(lo, hi))
    )
}
";
const LOWERING_SMOKE_ANSWER: u64 = 80;

/// An unresolved call: the WErr diagnostic names the symbol (`werr_syms`).
const WERR_SYMS_SMOKE: &str = "pub fn main() -> u64 { unknown_host_fn() }\n";

/// Unsuffixed integer literals on the left take their type from the right,
/// in binary operators and same-integer builtins (`wrapping_sub(0, i128)`).
const LHS_LITERAL_SMOKE: &str = "\
fn neg_i128(x: i128) -> u64 {
    let n = wrapping_sub(0, x);
    let shifted = 10 + n;
    let bonus = if 0 < shifted { 1 } else { 0 };
    wrapping_add(wrapping_u64(shifted), bonus)
}
pub fn main() -> u64 {
    let neg: i128 = -5;
    let wide: u128 = 20;
    let sum = 2 + wide;
    wrapping_add(neg_i128(neg), wrapping_u64(sum))
}
";
const LHS_LITERAL_SMOKE_ANSWER: u64 = 38;

/// `for` over array literals (of integers, narrowed by their use, and of
/// text), a fixed array, `ChunkSeq` places and temporaries and a `Slice`,
/// with `continue` and `break` (#2703: these loops ran zero times).
const FOR_SEQUENCES_SMOKE: &str = "\
fn digits(in xs: Slice[u64]) -> u64 {
    let mut s: u64 = 0;
    for x in xs {
        if x == 3 {
            continue;
        }
        if x == 9 {
            break;
        }
        s = s * 10 + x;
    }
    s
}

fn pair() -> ChunkSeq[u64] {
    let mut xs: ChunkSeq[u64] = ChunkSeq::new[u64]();
    xs.push(2);
    xs.push(4);
    xs
}

pub fn main() -> u64 {
    let mut s: u64 = 0;
    for w in [1, 2, 3] {
        s = s * 10 + w;
    }
    let mut narrow: u32 = 0;
    for w in [4, 5] {
        narrow = narrow * 10 + w;
    }
    let fixed: [u64; 3] = [6, 7, 8];
    let mut seq: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for x in fixed {
        seq.push(x);
    }
    let mut from_seq: u64 = 0;
    for x in seq {
        from_seq = from_seq * 10 + x;
    }
    let mut cut: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for x in [1, 3, 2, 9, 5] {
        cut.push(x);
    }
    let mut nested: u64 = 0;
    for x in pair() {
        for y in [1, 2] {
            nested = nested * 10 + x * y;
        }
    }
    let mut text: u64 = 0;
    for t in [\"ab\", \"cde\"] {
        text = text * 10 + t.len();
    }
    let mut r#out = s * 100 + widen_u64(narrow);
    r#out = r#out * 1000 + from_seq;
    r#out = r#out * 100 + digits(in cut.as_slice());
    r#out = r#out * 10000 + nested;
    r#out * 100 + text
}
";
const FOR_SEQUENCES_SMOKE_ANSWER: u64 = 1_234_567_812_244_823;

/// What the evaluator answers for [`STAGE2_FLOAT_SMOKE`] (checked against
/// it while the Rust evaluator existed, tests/wasm_seed_package_io.rs).
const FLOAT_SMOKE_ANSWER: u64 = 3_732_379_685_888_365_023;

/// Builds `lib_src` as a package in `<dir>/wrap` with `compiler`.
fn build(
    compiler: &Compiler,
    dir: &std::path::Path,
    manifest: &str,
    lib_src: &str,
) -> Result<Vec<u8>, String> {
    write_probe(&dir.join("wrap"), manifest, lib_src);
    build_compiler_package_probe(compiler, dir)
}

// Exercise the source prover directly so the enumerating fallback cannot
// conceal a symbolic failure. Shadowed calls must also decline on fallback.
#[test]
fn stage2_symbolic_calls_and_while_invariants() {
    const STEM: &str = "symbolic-source-contracts";
    // This component parses and proves eleven modules, including replaying
    // solver certificates. Each proof retains the production checker limits.
    const PROBE_FUEL: u64 = 100_000_000_000;
    const PROBE: &str = r#"
use @vesper/ast::lower::{lower_source};
use @vesper/check-diagnostics::source_proof::{prove_module};
use @vesper/check-diagnostics::source_contracts::{Decision, verify_contracts};

fn verified(in source: Str) -> bool {
    let l = lower_source(in source);
    if l.p.d.code.len() != 0 || l.desync != 0 {
        return false;
    }
    match prove_module(in l.ast) {
        Decision::ContractVerified => true,
        _ => false,
    }
}

fn failed(in source: Str) -> bool {
    let l = lower_source(in source);
    if l.p.d.code.len() != 0 || l.desync != 0 {
        return false;
    }
    match prove_module(in l.ast) {
        Decision::FailedProof(_, _, _) => true,
        _ => false,
    }
}

fn declined(in source: Str) -> bool {
    let l = lower_source(in source);
    if l.p.d.code.len() != 0 || l.desync != 0 {
        return false;
    }
    match prove_module(in l.ast) {
        Decision::ContractUnsupported => {},
        _ => return false,
    }
    let mut erased = lower_source(in source).ast;
    match verify_contracts(in l.ast, inout erased) {
        Decision::ContractUnsupported => true,
        _ => false,
    }
}

pub fn main() -> u64 {
    if !verified(in "fn mix(x: u32) -> u32 { if x == 0 { 1 } else { ~x } } fn f(x: u32) -> { v: bool | v } { mix(x) == mix(x) }") {
        return 1;
    }
    if !failed(in "fn step(inout x: u32) -> u32 { x = x +% 1; x } fn f(inout x: u32) -> { v: bool | v } { step(inout x) == step(inout x) }") {
        return 2;
    }
    if !declined(in "fn mix(x: u8) -> { n: u8 | n == 0 } { 0 } fn f(mix: u8) -> { n: u8 | n == 0 } { mix(3) }") {
        return 3;
    }
    if !declined(in "fn f(x: u8) -> { n: u8 | n == x } { let wrapping_add: u8 = 0; wrapping_add(x, 0) }") {
        return 4;
    }
    if !verified(in "fn count(n: u8) -> { v: u8 | v == n } { let mut i: u8 = 0; while i < n { i = i +% 1; } i }") {
        return 5;
    }
    if !failed(in "fn count(n: u8) -> { v: u8 | v == n } { let mut i: u8 = 0; while i < n { i = i +% 2; } i }") {
        return 6;
    }
    if !failed(in "fn count(n: u8) -> { v: u8 | v == 0 } { let mut i: u8 = 0; while i < n { i = i +% 1; } i }") {
        return 7;
    }
    if !verified(in "fn count() -> { v: u8 | v == 7 } { let mut i: u8 = 0; while i < 7 { i = i +% 1; } i }") {
        return 8;
    }
    if !verified(in "fn count() -> { v: u8 | v == 0 } { let mut i: u8 = 0; while false { i = i +% 1; } i }") {
        return 9;
    }
    if !declined(in "fn count() -> { v: u8 | v == 0 } { let mut i: u8 = 0; while true { break; } i }") {
        return 10;
    }
    if !declined(in "fn count(a: u64, b: u64, c: u64, d: u64, e: u64) -> { v: u64 | v == a } { while false {} a }") {
        return 11;
    }
    0
}
"#;
    with_large_stack(|| {
        let manifest = programs::manifest(STEM, &[], &["ast", "check-diagnostics"]);
        let bytes = programs::build(STEM, &manifest, PROBE).expect("build symbolic source probe");
        let ctx = Ctx {
            fuel: Some(PROBE_FUEL),
            ..Ctx::default()
        };
        assert_eq!(run(&bytes, &ctx).unwrap(), 0, "failed probe case");
    });
}

// Compile each interface in its own dependency graph. Quorum and the
// layout runner's benchmark library both define InvalidThreshold.
#[test]
fn stage2_build_support_packages() {
    const CALLS: &str = r#"
use @vesper/codegen-calls::data::{Task, empty_calls, put_calls, read_calls};
use @vesper/check-data::input::{Reader, ctx_new};
const WORD_BYTES: u64 = 8;
pub fn main() -> u64 {
    let mut ctx = ctx_new();
    ctx.nmap.push(0);
    ctx.nmap.push(1);
    let mut calls = empty_calls();
    calls.tasks.push(Task { entry: 0, optimize: true, trace_host: false, library: false, more_roots: false, emit: true });
    calls.tasks.push(Task { entry: 1, optimize: false, trace_host: false, library: false, more_roots: true, emit: false });
    let mut words = ChunkSeq::new[u64]();
    put_calls(in calls, in ctx.types, inout words);
    let end = words.len() *% WORD_BYTES;
    let mut bytes = ChunkSeq::new[u8]();
    bytes.resize(end +% WORD_BYTES, 0);
    for i in 0..words.len() {
        if !bytes.try_write_u64_le(i *% WORD_BYTES, words.try_get(i).unwrap_or(0)) { return 1; }
    }
    let mut reader = Reader { pos: 0 };
    let decoded = read_calls(inout reader, in bytes.as_slice(), in ctx);
    if reader.pos != end || decoded.tasks.len() != 2 { return 2; }
    let first = decoded.task(0);
    let second = decoded.task(1);
    if !first.emit || !first.optimize || first.entry != 0 { return 3; }
    if second.emit || !second.more_roots || second.entry != 1 { return 4; }
    0
}
"#;
    const BTREE: &str = r#"
use @vesper/loom-btree::{LoomTable, new_store, put, commit, snapshot_bytes, open_store, generation, get};
pub fn main() -> u64 {
    let mut store = new_store();
    if !put(inout store, LoomTable::Derivations, in "drv".as_bytes(), in "out".as_bytes()) {
        return 1;
    }
    let committed = commit(inout store);
    let snapshot = snapshot_bytes(in store);
    let loaded = match open_store(in snapshot.as_slice()) {
        Option::Some(s) => s,
        Option::None => return 2,
    };
    if generation(in loaded) != committed { return 3; }
    match get(in loaded, LoomTable::Derivations, in "drv".as_bytes()) {
        Option::Some(value) => if value.as_slice().eq(in "out".as_bytes()) { 0 } else { 4 },
        Option::None => 5,
    }
}
"#;
    const QUORUM: &str = r#"
use @vesper/loom-quorum::{new_registry, active_operator_count, register_operator, revoke_operator, RegisterResult, RegisterError};
pub fn main() -> u64 {
    let mut reg = new_registry();
    match register_operator(inout reg, in "builder", in "key", in "group") {
        RegisterResult::Ok => {},
        _ => return 1,
    }
    match register_operator(inout reg, in "builder", in "other", in "group") {
        RegisterResult::Err(RegisterError::DuplicateOperatorId) => {},
        _ => return 2,
    }
    if active_operator_count(in reg) != 1 || !revoke_operator(inout reg, in "builder")
        || active_operator_count(in reg) != 0 { return 3; }
    0
}
"#;
    const LAYOUT: &str = r#"
use @vesper/layout-runner::report::prefix;
pub fn main() -> u64 {
    let mut msg = ChunkSeq::new[u8]();
    prefix(inout msg, 12);
    if msg.as_slice().eq(in "layout run 12: ".as_bytes()) { 0 } else { 1 }
}
"#;
    const PROOF_PACKAGE: &str = "packages/vesper-tool-proof";
    with_large_stack(|| {
        let dir = fresh("build-support");
        let compiler = stage_a(&dir);
        let manifest = programs::manifest("build-support", &[], &["codegen-calls", "check-data"]);
        let bytes = build(&compiler, &dir, &manifest, CALLS).expect("build call table probe");
        assert_eq!(run(&bytes, &Ctx::default()).unwrap(), 0, "task flags");
        for (package, source) in [
            ("loom-btree", BTREE),
            ("loom-quorum", QUORUM),
            ("layout-runner", LAYOUT),
        ] {
            let manifest = programs::manifest("build-support", &[], &[package]);
            let bytes = build(&compiler, &dir, &manifest, source)
                .unwrap_or_else(|e| panic!("building {package}: {e}"));
            let result =
                run(&bytes, &Ctx::default()).unwrap_or_else(|e| panic!("running {package}: {e}"));
            assert_eq!(result, 0, "{package}");
        }
        // WASI has no write_all by handle, so even an empty response must
        // report an I/O error. source_contracts_cli runs the native stream.
        const IO_ERROR: u64 = 2;
        let proof = compiler
            .build(
                &dir,
                &[PROOF_PACKAGE, "/out/proof.wasm"],
                &dir.join("proof.wasm"),
            )
            .expect("build checked erasure tool");
        assert_eq!(
            run(&proof, &Ctx::default()).unwrap(),
            IO_ERROR,
            "WASI output"
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn stage2_compiles_compiler_packages() {
    with_large_stack(|| {
        let dir = fresh("compiler-packages");
        let a = stage_a(&dir);
        let mut failures = Vec::new();
        for (stem, pkg_name, pkg_rel, expr, exec_check) in COMPILER_PACKAGES.iter() {
            let (manifest, lib_src) = compiler_package_probe(stem, pkg_name, pkg_rel, expr);
            let bytes = build(&a, &dir, &manifest, &lib_src)
                .unwrap_or_else(|e| panic!("Stage 2 on {stem}: {e}"));
            match (exec_check, run(&bytes, &Ctx::default())) {
                (CompilerExecCheck::Exact(want), Ok(got)) if got == *want => {}
                (CompilerExecCheck::NonZero, Ok(got)) if got > 0 => {}
                (CompilerExecCheck::Exact(want), Ok(got)) => {
                    failures.push(format!("{stem}: expected {want}, got {got}"))
                }
                (CompilerExecCheck::NonZero, Ok(got)) => {
                    failures.push(format!("{stem}: expected > 0, got {got}"))
                }
                (_, Err(e)) => failures.push(format!("{stem}: trap {e}")),
            }
        }
        assert!(
            failures.is_empty(),
            "unexpected compiler package execution results:\n{}",
            failures.join("\n")
        );

        for (stem, src, want) in [
            (
                "stage2-lowering-smoke",
                LOWERING_SMOKE,
                LOWERING_SMOKE_ANSWER,
            ),
            (
                "stage2-lhs-int-lit",
                LHS_LITERAL_SMOKE,
                LHS_LITERAL_SMOKE_ANSWER,
            ),
            ("stage2-floats", STAGE2_FLOAT_SMOKE, FLOAT_SMOKE_ANSWER),
            (
                "stage2-for-sequences",
                FOR_SEQUENCES_SMOKE,
                FOR_SEQUENCES_SMOKE_ANSWER,
            ),
        ] {
            let bytes = build(&a, &dir, &smoke_manifest(stem), src)
                .unwrap_or_else(|e| panic!("Stage 2 on {stem}: {e}"));
            let got = run(&bytes, &Ctx::default()).unwrap_or_else(|e| panic!("run {stem}: {e}"));
            assert_eq!(got, want, "{stem}");
        }

        let err = build(
            &a,
            &dir,
            &smoke_manifest("stage2-werr-syms"),
            WERR_SYMS_SMOKE,
        )
        .expect_err("an unresolved call must fail");
        assert!(
            err.contains("ExternalFunction")
                && err.contains("sym=")
                && err.contains("unknown_host_fn"),
            "expected werr_syms symbol details in the diagnostic, got:\n{err}"
        );

        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// A `.vsys` import taking a `Pinned[u8]` (#5959): Stage 2 declares the
/// generated `Pinned[T]` and its `address` method as Rust's `ffi_lowering`
/// does, so a program that builds, reads and releases one checks and lowers.
const PINNED_VSYS: &str = r#"sys library Pin (
    target = "@TARGET@", abi = "@ABI@", link = "static", name = "pin",
    artifact = "blake3:0000000000000000000000000000000000000000000000000000000000000000"
) {
    fn pin_fill(inout buf: Pinned[u8], byte: u8) -> ForeignVal[u64];
}
"#;
/// The stage that refuses the program, and the effect it names.
const WASM_BACKEND_STAGE: &str = "stage=wasm_backend";
const PINNED_FOREIGN_EFFECT: &str = "sym=Ffi$Pin";
const PINNED_SOURCE: &str = "\
pub fn main() -> u64 eff [Ffi[Pin]] {
    let mut data: ChunkSeq[u8] = ChunkSeq::with_capacity[u8](16);
    data.resize(16, 0);
    let mut pinned = Pinned { data: data };
    let at = pinned.address();
    let filled = Pin::pin_fill(inout pinned, 7);
    let Pinned { data: released } = pinned;
    wrapping_add(wrapping_add(at, filled), released.len())
}
";

#[test]
fn stage2_declares_pinned_buffers() {
    with_large_stack(|| {
        let dir = fresh("pinned-buffers");
        let a = stage_a(&dir);
        let manifest = format!("{}vsys = [\"pin.vsys\"]\n", smoke_manifest("stage2-pinned"));
        let wrap = dir.join("wrap");
        write_probe(&wrap, &manifest, PINNED_SOURCE);
        std::fs::write(wrap.join("pin.vsys"), PINNED_VSYS).unwrap();
        // The wasm backend has no host for a `.vsys` library of its own: the
        // refusal of `main`'s `Ffi[Pin]` effect, after the front end and
        // lowering accepted the program, is the answer (any earlier stage
        // means `Pinned` was not declared).
        let err = build_compiler_package_probe(&a, &dir)
            .expect_err("the wasm backend refuses a foreign library");
        assert!(
            err.contains(WASM_BACKEND_STAGE) && err.contains(PINNED_FOREIGN_EFFECT),
            "expected the wasm backend's refusal of the foreign effect, got:\n{err}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn stage2_fixed_point_lists_every_package() {
    let mut listed: Vec<String> = COMPILER_PACKAGES
        .iter()
        .map(|(_, _, rel, _, _)| *rel)
        .chain(STAGE2_PACKAGE_GAPS.iter().map(|(_, _, rel, _, _)| *rel))
        .chain(STAGE2_CRANELIFT_PACKAGES.iter().map(|(_, _, rel, _)| *rel))
        .chain(STAGE2_HOST_PACKAGES.iter().map(|(_, _, rel, _, _)| *rel))
        .map(|rel| rel.trim_start_matches("packages/").to_string())
        .chain(
            STAGE2_PACKAGES_COVERED_ELSEWHERE
                .iter()
                .map(|(d, _)| d.to_string()),
        )
        .collect();
    let n = listed.len();
    listed.sort();
    listed.dedup();
    assert_eq!(n, listed.len(), "a package is listed twice");
    let mut on_disk: Vec<String> = std::fs::read_dir(repo().join("packages"))
        .expect("read packages/")
        .filter_map(|e| {
            let e = e.ok()?;
            (e.file_type().ok()?.is_dir() && e.path().join("Loom.toml").is_file()
                || e.file_name() == "vesper-std")
                .then(|| e.file_name().to_string_lossy().into_owned())
        })
        .collect();
    on_disk.sort();
    assert_eq!(
        listed, on_disk,
        "every directory under packages/ must be in COMPILER_PACKAGES, STAGE2_CRANELIFT_PACKAGES, STAGE2_HOST_PACKAGES, STAGE2_PACKAGE_GAPS or STAGE2_PACKAGES_COVERED_ELSEWHERE (crates/vesper-stage2-gate/tests/support/packages.rs)"
    );
}

/// @vesper/cli's replacement for @vesper/driver-engines' engines module
/// (#2919), which its Stage 2 build reads instead of that module (#2990).
const CLI_ENGINES_OVERRIDE: &str =
    "packages/vesper-cli/stage2-override/@vesper/driver-engines/engines.ves";
/// The module it replaces.
const DRIVER_ENGINES_MODULE: &str = "packages/vesper-driver-engines/src/engines.ves";
/// Where a public function's signature starts.
const PUB_FN: &str = "pub fn ";
/// Where a flattened signature's effect row starts.
const EFFECT_ROW: &str = "eff[";
/// The only kind of effect the override may add to a row: the foreign
/// libraries its own Stage 2 body calls.
const FFI_EFFECT: &str = "Ffi[";

/// The public function signatures of a Vesper module, each from `pub fn`
/// to its body's `{`, with whitespace removed and the `_` that marks an
/// unused parameter dropped, so a refusing body and a working one compare
/// equal.
fn pub_signatures(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .match_indices(PUB_FN)
        .filter_map(|(at, _)| {
            let sig = &text[at..at + text[at..].find('{')?];
            let flat: String = sig.split_whitespace().collect::<Vec<_>>().join(" ");
            Some(flat.replace("(_", "(").replace(" _", " ").replace(' ', ""))
        })
        .collect();
    out.sort();
    out
}

/// A flattened signature split into everything before its effect row and
/// the row's effects (none when it has no row).
fn split_row(sig: &str) -> (String, Vec<String>) {
    let Some(at) = sig.find(EFFECT_ROW) else {
        return (sig.to_string(), Vec::new());
    };
    let row = &sig[at + EFFECT_ROW.len()..sig.rfind(']').unwrap_or(sig.len())];
    let mut effects = Vec::new();
    let (mut depth, mut start) = (0usize, 0usize);
    for (i, ch) in row.char_indices() {
        match ch {
            '[' => depth += 1,
            ']' => depth -= 1,
            ',' if depth == 0 => {
                effects.push(row[start..i].to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    if start < row.len() {
        effects.push(row[start..].to_string());
    }
    (sig[..at].to_string(), effects)
}

/// The override declares every public function of the module it replaces,
/// with the same parameters, result and row, so @vesper/driver-engines'
/// lib.ves (`pub use self::engines::{..}`) and its callers build against
/// either one. Its row may also name the foreign libraries its own body
/// calls (`Ffi[RunHost]` for `test_run`), which @vesper/driver-engines does
/// not import and so cannot declare.
#[test]
fn cli_engines_override_matches_the_engines_module() {
    let read = |rel: &str| {
        std::fs::read_to_string(repo().join(rel)).unwrap_or_else(|e| panic!("{rel}: {e}"))
    };
    let rows = |rel: &str| {
        let mut sigs: Vec<_> = pub_signatures(&read(rel))
            .iter()
            .map(|s| split_row(s))
            .collect();
        sigs.sort();
        sigs
    };
    let ours = rows(CLI_ENGINES_OVERRIDE);
    let theirs = rows(DRIVER_ENGINES_MODULE);
    assert!(
        !theirs.is_empty(),
        "{DRIVER_ENGINES_MODULE} has no public functions"
    );
    let heads =
        |sigs: &[(String, Vec<String>)]| sigs.iter().map(|s| s.0.clone()).collect::<Vec<_>>();
    assert_eq!(
        heads(&ours),
        heads(&theirs),
        "{CLI_ENGINES_OVERRIDE} must declare {DRIVER_ENGINES_MODULE}'s public functions"
    );
    for ((head, our_row), (_, their_row)) in ours.iter().zip(&theirs) {
        for effect in their_row {
            assert!(
                our_row.contains(effect),
                "{CLI_ENGINES_OVERRIDE}: {head} drops {effect} from its row"
            );
        }
        for effect in our_row {
            assert!(
                their_row.contains(effect) || effect.starts_with(FFI_EFFECT),
                "{CLI_ENGINES_OVERRIDE}: {head} adds {effect}, which is not a foreign library"
            );
        }
    }
}

#[test]
fn doc_formats_multi_digit_parser_diagnostic_code() {
    with_large_stack(|| {
        let dir = fresh("doc-parser-code");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        let probe = dir.join("bad_yield.ves");
        std::fs::write(&probe, "fn main() -> i64 { yield 1; 0 }\n").unwrap();
        let args = vec![
            String::from("vesper"),
            String::from("doc"),
            String::from("--json"),
            String::from("bad_yield.ves"),
        ];
        let ans = cli.prepared.answer(&args, &dir).unwrap();
        assert_ne!(ans.code, 0, "expected doc on invalid syntax to fail");
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert!(
            stderr.contains("E0222"),
            "expected multi-digit parser code E0222 without declining, got:\n{stderr}"
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn doc_admits_empty_and_comment_only_modules() {
    with_large_stack(|| {
        let dir = fresh("doc-admit-empty");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));
        for (file, source) in [
            ("empty.ves", ""),
            ("docs_only.ves", "/// Module documentation.\n"),
        ] {
            std::fs::write(dir.join(file), source).unwrap();
            let args = vec![
                String::from("vesper"),
                String::from("doc"),
                String::from("--json"),
                String::from(file),
            ];
            let ans = cli.prepared.answer(&args, &dir).unwrap();
            let stdout = String::from_utf8_lossy(&ans.stdout);
            let stderr = String::from_utf8_lossy(&ans.stderr);
            assert_eq!(
                ans.code, 0,
                "expected doc --json on {file} to succeed, stderr:\n{stderr}\nstdout:\n{stdout}"
            );
            assert!(
                stdout.contains("\"status\": \"valid\"") && stdout.contains("\"document\": {"),
                "expected valid doc --json output for {file}, got:\n{stdout}"
            );
        }
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn cli_script_cli_lowering_matches_rust() {
    with_large_stack(|| {
        let dir = fresh("cli-script-cli");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let cases: &[(&str, &str)] = &[
            (
                "duplicate_attr",
                "@cli\nstruct A { x: i64 }\n@cli\nstruct B { y: i64 }\nfn main(in a: A) -> i64 { 0 }\n",
            ),
            ("not_before_struct", "@cli\nfn main() -> i64 { 0 }\n"),
            (
                "repeated_field",
                "@cli\nstruct Args { port: u16, port: u16 }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_range",
                "@cli\nstruct Args { port: u16 is 10..=2 }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_field_name",
                "@cli\nstruct Args { help: bool }\nfn main(in a: Args) -> i64 { 0 }\n",
            ),
            (
                "bad_main_sig",
                "@cli\nstruct Args { verbose: bool }\nfn main() -> i64 { 0 }\n",
            ),
        ];

        let mut wrong = Vec::new();
        for (name, source) in cases {
            let rel = format!("{name}.ves");
            let path = dir.join(&rel);
            std::fs::write(&path, source).unwrap();
            let argv = vec!["vesper".to_string(), rel];
            let answer = cli
                .prepared
                .answer(&argv, &dir)
                .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
            let stderr = String::from_utf8_lossy(&answer.stderr);
            if answer.code == 0
                || !stderr.contains("E0117")
                || stderr.contains("not yet in the Rust-free vesper")
            {
                wrong.push(format!(
                    "{name} unexpected answer: code={} stderr={stderr}",
                    answer.code
                ));
            }
        }

        // Valid @cli scripts lower before command-literal lowering (`E0116`),
        // proving `lower_cli` succeeds on valid `@cli` structs (range, doc,
        // switch, Option, OsStr, Unit return) and hands off to `lower_commands`.
        let valid_cases: &[(&str, &str)] = &[
            (
                "valid_cli_cmd",
                "@cli\nstruct Args {\n    /// Port\n    port: u16 is 1..=65535,\n    verbose: bool,\n}\nfn main(in args: Args) -> i64 {\n    let _ = cmd\"tool *{args.port}suffix\";\n    0\n}\n",
            ),
            (
                "valid_cli_os_opt",
                "@cli\nstruct Config {\n    label: Option[String],\n    target: OsStr,\n}\nfn main(config: Config) {\n    let _ = cmd\"tool *{config.target}suffix\";\n}\n",
            ),
        ];
        for (name, source) in valid_cases {
            let valid_rel = format!("{name}.ves");
            let valid_path = dir.join(&valid_rel);
            std::fs::write(&valid_path, source).unwrap();
            let argv_cmd = vec!["vesper".to_string(), valid_rel];
            let answer_cmd = cli
                .prepared
                .answer(&argv_cmd, &dir)
                .unwrap_or_else(|e| panic!("vesper {argv_cmd:?} trapped: {e}"));
            let stderr_cmd = String::from_utf8_lossy(&answer_cmd.stderr);
            if answer_cmd.code == 0
                || !stderr_cmd.contains("E0116")
                || stderr_cmd.contains("not yet in the Rust-free vesper")
            {
                wrong.push(format!(
                    "{name} unexpected: code={} stderr={stderr_cmd}",
                    answer_cmd.code
                ));
            }
        }

        let _ = std::fs::remove_dir_all(&dir);
        assert!(wrong.is_empty(), "{}", wrong.join("\n"));
    });
}

#[test]
fn cli_build_tee_package_checks_vsys_before_park() {
    with_large_stack(|| {
        let dir = fresh("cli-build-tee-vsys");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        // 1. Failing package WITHOUT .vsys imports + --tee reports its check error,
        //    not `NOT_YET_TEE_PACKAGE`.
        let plain_dir = dir.join("plain_pkg");
        std::fs::create_dir_all(plain_dir.join("src")).unwrap();
        std::fs::write(
            plain_dir.join("Loom.toml"),
            "[package]\nname = \"@test/plain_tee\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(
            plain_dir.join("src/main.ves"),
            "fn main() -> i64 { missing_symbol }\n",
        )
        .unwrap();
        let argv_plain = vec![
            "vesper".to_string(),
            "build".to_string(),
            "plain_pkg".to_string(),
            "--tee".to_string(),
            "--target".to_string(),
            "x86_64-unknown-linux-gnu".to_string(),
            "-o".to_string(),
            "plain.out".to_string(),
        ];
        let ans_plain = cli
            .prepared
            .answer(&argv_plain, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv_plain:?} trapped: {e}"));
        let err_plain = String::from_utf8_lossy(&ans_plain.stderr);
        assert_ne!(ans_plain.code, 0);
        assert!(
            !err_plain.contains("not yet in the Rust-free vesper"),
            "plain_pkg should not decline: {err_plain}"
        );
        assert!(
            err_plain.contains("missing_symbol"),
            "plain_pkg should report check error: {err_plain}"
        );

        // 2. Package WITH .vsys imports + --tee reports VSYS_EXCLUSIVE,
        //    not `NOT_YET_TEE_PACKAGE`.
        let repo = repo();
        let argv_vsys = vec![
            "vesper".to_string(),
            "build".to_string(),
            "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout".to_string(),
            "--tee".to_string(),
            "--target".to_string(),
            "x86_64-unknown-linux-gnu".to_string(),
            "-o".to_string(),
            "crates/vesper-port-harness/tests/stage2_executable/vsys_stdout/vsys.out".to_string(),
        ];
        let ans_vsys = cli
            .prepared
            .answer(&argv_vsys, &repo)
            .unwrap_or_else(|e| panic!("vesper {argv_vsys:?} trapped: {e}"));
        let err_vsys = String::from_utf8_lossy(&ans_vsys.stderr);
        assert_ne!(ans_vsys.code, 0);
        assert!(
            err_vsys.contains("do not apply to packages with .vsys imports yet"),
            "vsys_stdout should report VSYS_EXCLUSIVE: {err_vsys}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn cli_migrate_call_modes_package_lookup() {
    with_large_stack(|| {
        let dir = fresh("cli-migrate-call-modes");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let pkg_dir = dir.join("pkg");
        std::fs::create_dir_all(pkg_dir.join("src")).unwrap();
        std::fs::write(
            pkg_dir.join("Loom.toml"),
            "[package]\nname = \"@test/migrate_pkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(
            pkg_dir.join("src/helper.ves"),
            "pub fn bump(inout n: u64) { n = n +% 1; }\n",
        )
        .unwrap();
        std::fs::write(
            pkg_dir.join("src/main.ves"),
            "use self::helper::bump;\nfn main() -> u64 { let mut n = 0u64; bump(n); n }\n",
        )
        .unwrap();

        let argv = vec![
            "vesper".to_string(),
            "migrate".to_string(),
            "--call-modes".to_string(),
            "pkg/src/main.ves".to_string(),
        ];
        let ans = cli
            .prepared
            .answer(&argv, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
        let stdout = String::from_utf8_lossy(&ans.stdout);
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert_eq!(ans.code, 0, "stderr={stderr}");
        assert!(
            stdout.contains("bump(inout n)"),
            "expected rewritten call mode in stdout: {stdout}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}

#[test]
fn cli_script_cmd_syntax_error_reports_diagnostics() {
    with_large_stack(|| {
        let dir = fresh("cli-script-cmd-syntax");
        let b = stage_a(&dir).next(&dir, "stage2_b.wasm", "stage B (built by A)");
        let out = dir.join("vesper-cli.wasm");
        let bytes = b
            .build_wide(&dir, &["packages/vesper-cli", "/out/vesper-cli.wasm"], &out)
            .unwrap_or_else(|e| panic!("building packages/vesper-cli:\n{e}"));
        let cli = Compiler::new("vesper-cli", bytes, Some(sidecar_path(&out, ".syms")));

        let path = dir.join("broken_cmd.ves");
        std::fs::write(&path, "fn main() -> i64 { let _ = cmd\"echo hi\"; 1 + }\n").unwrap();

        let argv = vec!["vesper".to_string(), "broken_cmd.ves".to_string()];
        let ans = cli
            .prepared
            .answer(&argv, &dir)
            .unwrap_or_else(|e| panic!("vesper {argv:?} trapped: {e}"));
        let stderr = String::from_utf8_lossy(&ans.stderr);
        assert_ne!(ans.code, 0);
        assert!(
            !stderr.contains("not yet in the Rust-free vesper"),
            "should not decline: {stderr}"
        );
        assert!(
            stderr.contains("E0002") && stderr.contains("script package failed to load"),
            "expected E0002 syntax diagnostic in stderr: {stderr}"
        );

        let _ = std::fs::remove_dir_all(&dir);
    });
}
