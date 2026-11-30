//! Two-lane vectorization of counted element loops (#1474).
//!
//! Each program runs in the evaluator (optimized and not), the JIT
//! (optimized and not), and builds as x86-64 and AArch64 objects; every
//! backend must agree with the evaluator. The optimized CLIF must hold the
//! `i64x2` prologue where the loop qualifies.
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper::{check, ir, ir_opt, native, parser, runtime::Runtime};

static NEXT: AtomicU64 = AtomicU64::new(0);

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-vectorize-{}-{}",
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

/// The optimized CLIF of `source` (`vesper emit --emit clif`).
fn clif(name: &str, source: &str) -> String {
    let temp = Temp::new();
    let file = temp.0.join(format!("{name}.ves"));
    fs::write(&file, source).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .args(["emit", file.to_str().unwrap(), "--emit", "clif"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{name}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).into_owned()
}

/// Runs `main` everywhere, checks that every backend agrees with the
/// evaluator, and returns the optimized CLIF.
fn differential(name: &str, source: &str) -> String {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{name}: {:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{name}: {:?}", c.diagnostics);
    let expected = Runtime::new(&c.world)
        .run("main", vec![])
        .unwrap_or_else(|e| panic!("{name}: evaluator failed: {e}"))
        .to_string();
    for optimize in [true, false] {
        let mut runtime = Runtime::new(&c.world);
        runtime.optimize = optimize;
        let value = runtime.run("main", vec![]).unwrap().to_string();
        assert_eq!(value, expected, "{name}: evaluator (optimize {optimize})");
        let jit = native::jit_with_options(&c.world, "main", optimize)
            .unwrap_or_else(|e| panic!("{name}: JIT (optimize {optimize}) failed: {e}"))
            .to_string();
        assert_eq!(jit, expected, "{name}: JIT (optimize {optimize})");
    }
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        native::object_for_target(&c.world, "main", Some(target))
            .unwrap_or_else(|e| panic!("{name}: {target} object failed: {e}"));
    }
    clif(name, source)
}

/// A `main` that fills a 300-element sequence with a pattern, runs
/// `kernels` (statements over `d`), and folds the sequence to one value.
fn program(helpers: &str, kernels: &str) -> String {
    format!(
        "{helpers}
fn main() -> u64 {{
    let mut d: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..300 {{ d.push(wrapping_add(wrapping_mul(i, 2654435761), 7)); }}
    {kernels}
    let mut h: u64 = 0;
    for i in 0..300 {{
        let x = match d.try_get(i) {{ Option::Some(x) => x, Option::None => 0 }};
        h = wrapping_add(wrapping_mul(h, 31), x);
    }}
    h
}}"
    )
}

fn vectorized(clif: &str) -> bool {
    clif.contains("i64x2")
}

/// Bench's subset-sum step, a descending loop, for rank 0, 1 and large
/// ranks, where `dist[s + rank]` for `s = max - j` may be the element the
/// next iteration reads (rank 1) or the same one (rank 0).
#[test]
fn descending_add_rank_matches_every_backend() {
    let helpers = "fn add_rank(inout dist: ChunkSeq[u64], max_sum: u64, rank: u64) {
    for j in 0..=max_sum {
        let s = wrapping_sub(max_sum, j);
        let v = match dist.try_get(s) { Option::Some(x) => x, Option::None => 0 };
        let t = wrapping_add(s, rank);
        let w = match dist.try_get(t) { Option::Some(x) => x, Option::None => 0 };
        dist.try_set(t, wrapping_add(w, v));
    }
}";
    for (max, rank) in [
        (0, 0),
        (1, 0),
        (2, 1),
        (3, 1),
        (5, 2),
        (40, 0),
        (40, 1),
        (100, 7),
        (200, 99),
        (150, 150),
    ] {
        let kernels = format!("add_rank(inout d, {max}, {rank});");
        let clif = differential(&format!("rank_{max}_{rank}"), &program(helpers, &kernels));
        assert!(
            vectorized(&clif),
            "add_rank({max}, {rank}) is not vectorized:\n{clif}"
        );
    }
    // Many ranks in a row, as Bench runs them.
    let kernels = "let mut m: u64 = 0;
    for k in 0..20 { add_rank(inout d, m, k); m = wrapping_add(m, k); }";
    differential("ranks", &program(helpers, kernels));
}

/// Ascending loops, exclusive and inclusive, with every trip count from 0
/// to 3 and a long one, and an invariant operand.
#[test]
fn ascending_loops_and_short_trip_counts() {
    let helpers = "fn mix(inout d: ChunkSeq[u64], lo: u64, n: u64, k: u64) {
    for j in lo..n {
        let a = match d.try_get(j) { Option::Some(x) => x, Option::None => 0 };
        let b = match d.try_get(wrapping_add(j, 50)) { Option::Some(x) => x, Option::None => 0 };
        d.try_set(j, wrapping_sub(wrapping_add(a, b) ^ k, b & k));
    }
}
fn mix_to(inout d: ChunkSeq[u64], lo: u64, n: u64, k: u64) {
    for j in lo..=n {
        let a = match d.try_get(j) { Option::Some(x) => x, Option::None => 0 };
        d.try_set(j, a | k);
    }
}";
    for n in [0, 1, 2, 3, 4, 5, 249] {
        let kernels =
            format!("mix(inout d, 0, {n}, 12345); mix(inout d, 7, wrapping_add(7, {n}), 99);");
        let clif = differential(&format!("mix_{n}"), &program(helpers, &kernels));
        assert!(vectorized(&clif), "mix is not vectorized:\n{clif}");
        let kernels = format!("mix_to(inout d, 3, wrapping_add(2, {n}), 4096);");
        differential(&format!("mix_to_{n}"), &program(helpers, &kernels));
    }
}

/// A recurrence: iteration `j` stores the element iteration `j + 1` loads,
/// so every pair must fall back to the scalar loop.
#[test]
fn a_store_feeding_the_next_load_falls_back() {
    let helpers = "fn scan(inout d: ChunkSeq[u64], n: u64) {
    for j in 0..n {
        let a = match d.try_get(j) { Option::Some(x) => x, Option::None => 0 };
        let b = match d.try_get(wrapping_add(j, 1)) { Option::Some(x) => x, Option::None => 0 };
        d.try_set(wrapping_add(j, 1), wrapping_add(a, b));
    }
}
fn scan_down(inout d: ChunkSeq[u64], top: u64) {
    for j in 0..top {
        let s = wrapping_sub(top, j);
        let a = match d.try_get(s) { Option::Some(x) => x, Option::None => 0 };
        let b = match d.try_get(wrapping_sub(s, 1)) { Option::Some(x) => x, Option::None => 0 };
        d.try_set(wrapping_sub(s, 1), wrapping_add(a, b));
    }
}";
    for n in [0, 1, 2, 3, 100, 299] {
        let kernels = format!("scan(inout d, {n}); scan_down(inout d, {n});");
        differential(&format!("scan_{n}"), &program(helpers, &kernels));
    }
}

/// Two stores of one iteration where the later one writes what the next
/// iteration's earlier one does: the lanes would run both iterations' first
/// store before the second, so the prologue must fall back (Codex review on
/// #1535).
#[test]
fn stores_that_overlap_across_iterations_fall_back() {
    let helpers = "fn pairs(inout d: ChunkSeq[u64], n: u64, k: u64) {
    for j in 0..n {
        d.try_set(j, k);
        d.try_set(wrapping_add(j, 1), wrapping_add(k, 1));
    }
}
fn pairs_apart(inout d: ChunkSeq[u64], n: u64, k: u64) {
    for j in 0..n {
        d.try_set(j, k);
        d.try_set(wrapping_add(j, 100), wrapping_add(k, 1));
    }
}";
    for n in [0, 1, 2, 3, 4, 7, 150] {
        let kernels = format!("pairs(inout d, {n}, 5); pairs_apart(inout d, {n}, 9);");
        differential(&format!("pairs_{n}"), &program(helpers, &kernels));
    }
}

/// A range that ends at `u64::MAX`: the lane loop's test for two more
/// iterations must not wrap past it (Codex review on #1535).
#[test]
fn a_range_ending_at_u64_max_stops_in_bounds() {
    let helpers = "fn top(inout d: ChunkSeq[u64], lo: u64) {
    for j in lo..18446744073709551615 {
        let i = wrapping_sub(j, lo);
        let a = match d.try_get(i) { Option::Some(x) => x, Option::None => 0 };
        d.try_set(i, wrapping_add(a, 3));
    }
}";
    for n in [1, 2, 3, 8, 9, 200] {
        let kernels = format!("top(inout d, wrapping_sub(18446744073709551615, {n}));");
        differential(&format!("top_{n}"), &program(helpers, &kernels));
    }
}

/// Count-down loops, as Bench writes its subset-sum step
/// (`crates/vesper-bench/vesper/src/util.ves`): bounds hoisting versions
/// them and the fast copy gets two lanes. A decrement after the accesses
/// and one that skips are left scalar, and every form gives the
/// evaluator's answer.
#[test]
fn count_down_loops_are_hoisted_and_vectorized() {
    let helpers = "fn cu(in s: ChunkSeq[u64], i: u64) -> u64 { match s.try_get(i) { Option::Some(x) => x, Option::None => 0 } }
fn inc(a: u64) -> u64 { wrapping_add(a, 1) }
fn dec(a: u64) -> u64 { wrapping_sub(a, 1) }
fn add(a: u64, b: u64) -> u64 { wrapping_add(a, b) }
fn add_rank(inout dist: ChunkSeq[u64], max_sum: u64, rank: u64) {
    let mut sum = inc(max_sum);
    loop {
        if sum == 0 {
            break;
        }
        sum = dec(sum);
        let v = cu(in dist, sum);
        let t = add(sum, rank);
        dist.try_set(t, add(cu(in dist, t), v));
    }
}
fn late(inout d: ChunkSeq[u64], n: u64) {
    let mut s = n;
    loop {
        if s == 0 {
            break;
        }
        let v = cu(in d, s);
        d.try_set(s, add(v, 1));
        s = dec(s);
    }
}
fn skips(inout d: ChunkSeq[u64], n: u64) {
    let mut s = n;
    loop {
        if s == 0 {
            break;
        }
        s = wrapping_sub(s, 2);
        let v = cu(in d, s);
        d.try_set(s, add(v, 1));
    }
}";
    for (max, rank) in [(0, 1), (1, 1), (2, 2), (3, 1), (40, 0), (40, 1), (150, 99)] {
        let kernels = format!("add_rank(inout d, {max}, {rank});");
        let clif = differential(&format!("down_{max}_{rank}"), &program(helpers, &kernels));
        let add_rank = clif.split("; add_rank").nth(1).unwrap_or_default();
        let add_rank = add_rank.split("\n; ").next().unwrap_or_default();
        assert!(
            vectorized(add_rank),
            "add_rank is not vectorized:\n{add_rank}"
        );
    }
    // The first destination is respectively the last element, one past it,
    // or wraps to a low index. The final cases also start the read past len.
    for (max, rank) in [(2, 297), (2, 298), (2, u64::MAX), (299, 1), (300, 1)] {
        let kernels = format!("add_rank(inout d, {max}, {rank});");
        differential(
            &format!("down_edge_{max}_{rank}"),
            &program(helpers, &kernels),
        );
    }
    let kernels = "let mut m: u64 = 0;
    for k in 1..20 { add_rank(inout d, m, k); m = wrapping_add(m, k); }";
    differential("down_ranks", &program(helpers, kernels));
    for n in [0, 1, 2, 5, 100, 299] {
        let kernels = format!("late(inout d, {n});");
        differential(&format!("down_other_{n}"), &program(helpers, &kernels));
    }
    // `skips` steps by 2 from an even start, so it stops at 0.
    for n in [0, 2, 4, 100, 298] {
        let kernels = format!("skips(inout d, {n});");
        differential(&format!("down_skips_{n}"), &program(helpers, &kernels));
    }
}

/// How many loops bounds hoisting versions in `function` of `source`, on the
/// optimized Place IR.
fn versioned(source: &str, function: &str) -> usize {
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    let mut program = ir::lower_world(&c.world);
    ir_opt::optimize(&c.world, &mut program).unwrap();
    vesper::fip::elaborate_non_fip_drops(&c.world, &mut program);
    let f = program.functions.get_mut(function).unwrap();
    vesper::bounds_hoist::hoist_function(f)
}

/// A call that takes a count-down loop's index `inout` may move it past the
/// range the one decrement keeps it in, so the loop keeps its checks. The
/// same loop with the call taking the index `in` is versioned.
#[test]
fn a_call_that_borrows_the_count_down_index_keeps_its_checks() {
    let source = |pass: &str| {
        format!(
            "fn bump({pass} s: u64, inout once: bool) {{
    if once {{
        once = false;
    }}
}}
fn bumped(inout d: ChunkSeq[u64], n: u64) {{
    let mut s = n;
    let mut once = true;
    loop {{
        if s == 0 {{
            break;
        }}
        s = wrapping_sub(s, 1);
        bump({pass} s, inout once);
        let v = match d.try_get(s) {{ Option::Some(x) => x, Option::None => 0 }};
        d.try_set(s, wrapping_add(v, 1));
    }}
}}
fn main() -> u64 {{
    let mut d: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..300 {{ d.push(i); }}
    bumped(inout d, 50);
    0
}}"
        )
    };
    assert_eq!(versioned(&source("in"), "bumped"), 1);
    assert_eq!(versioned(&source("inout"), "bumped"), 0);
}

/// An inlined helper's hoisted ChunkSeq bounds-check header reads reuse
/// the caller's pre-hoisted header words even across cyclic local definitions,
/// enabling i64x2 SLP/loop vectorization and agreeing with the evaluator.
#[test]
fn inlined_add_rank_hoists_header_and_vectorizes() {
    let source = "fn add_rank(inout d: ChunkSeq[u64], n: u64) {
    for i in 0..n {
        let cur = match d.try_get(i) { Option::Some(v) => v, Option::None => 0 };
        d.try_set(i, wrapping_add(cur, 1));
    }
}
fn main() -> u64 {
    let mut d: ChunkSeq[u64] = ChunkSeq::new[u64]();
    for i in 0..500 { d.push(i); }
    add_rank(inout d, 200);
    let mut sum: u64 = 0;
    for i in 0..500 {
        let v = match d.try_get(i) { Option::Some(x) => x, Option::None => 0 };
        sum = wrapping_add(sum, v);
    }
    sum
}";
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let (_, clif) =
            vesper::native::object_with_options(&c.world, "main", Some(target), true).unwrap();
        let main_start = clif.find("; main\n").expect("missing main in CLIF");
        let main_clif = &clif[main_start..];
        let header_loads = main_clif.matches("+16").count();
        assert!(
            header_loads <= 4,
            "{target}: expected inlined add_rank to reuse hoisted +16 header words (saw {header_loads}):\n{main_clif}"
        );
    }
    let eval = vesper::runtime::Runtime::new(&c.world)
        .run("main", vec![])
        .unwrap();
    let jit = vesper::native::jit_with_options(&c.world, "main", true).unwrap();
    assert_eq!(eval.to_string(), jit.to_string());
}

#[test]
fn widens_i8_bytes_to_scaled_f32_and_matches_every_backend() {
    let source = "fn dequant(in block: Slice[u8], inout r#out: Slice[u32], scale: f32) eff [Fail[ArithOverflow], Fail[RuntimeError]] {
    for i in 0..32 {
        let q = wrapping_i8(block[2 + i]);
        r#out.set(i, to_bits_f32(widen_f32(q) * scale));
    }
}

fn main() -> u64 {
    let mut b = ChunkSeq::new[u8]();
    let mut r#out = ChunkSeq::new[u32]();
    for i in 0..34 {
        b.push(wrapping_u8(wrapping_add(i, 240)));
    }
    for _ in 0..32 {
        r#out.push(0);
    }
    handle Fail[ArithOverflow] in {
        handle Fail[RuntimeError] in {
            dequant(in b.as_slice(), inout r#out.as_slice_mut(), 0.25);
            let mut sum: u64 = 0;
            for i in 0..32 {
                let w = match r#out.try_get(i) { Option::Some(x) => x, Option::None => 0 };
                sum = wrapping_add(sum, widen_u64(w));
            }
            sum
        } with {
            return x => x,
            raise(_, _) => 998,
        }
    } with {
        return x => x,
        raise(_, _) => 997,
    }
}";
    let p = parser::parse(source);
    assert!(p.diagnostics.is_empty(), "{:?}", p.diagnostics);
    let c = check::check(&p.module);
    assert!(c.diagnostics.is_empty(), "{:#?}", c.diagnostics);
    for target in ["x86_64-unknown-linux-gnu", "aarch64-unknown-linux-gnu"] {
        let (_, clif) =
            vesper::native::object_with_options(&c.world, "main", Some(target), true).unwrap();
        assert!(
            clif.contains("fcvt_from_sint.f32x4"),
            "{target}: expected 4-lane i8->f32 widening vectorization:\n{clif}"
        );
    }
    let eval = vesper::runtime::Runtime::new(&c.world)
        .run("main", vec![])
        .unwrap();
    let jit = vesper::native::jit_with_options(&c.world, "main", true).unwrap();
    assert_eq!(eval.to_string(), jit.to_string());
}
