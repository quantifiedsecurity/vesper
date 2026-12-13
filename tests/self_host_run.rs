//! Stage 2 retirement (#1397), claim #2053: `@vesper/run`
//! (packages/vesper-run) against the Rust evaluator `Runtime::run`, the
//! machine behind `vesper run`.
//!
//! Every corpus world with a runnable `main` (no parameters, no effects:
//! the driver's `run` entry checks), and the programs of [`PROGRAMS`], run
//! under each of [`CONFIGS`] (the optimizer on and off, the default fuel
//! and small fuel limits, so fuel exhaustion lands on every kind of step).
//! The Vesper machine must print the same value or fail with the same
//! error as Rust, or decline the program (a feature a later slice ports);
//! `run_matches_rust` fails on any difference and reports what the
//! declined programs lack.
//!
//! `run_cost` (ignored; `CHECK_HARNESS_SPEED=1`): ABBA of the Vesper
//! machine (encoding included) against `Runtime::run` (lowering and
//! optimizing included) on the programs it runs. With `FLIP_GATE` set it
//! prints the `flip-gate pairs run` line `aspect ci flip-gate -- run`
//! reads instead (scripts/ci/flip-gate/run.json).
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[path = "common/run_words.rs"]
mod run_words;

use check_harness::*;
use run_words::{Answer, decode, program, run_input};
use std::collections::BTreeMap;
use std::sync::OnceLock;
use vesper::check::World;

/// Set to run only [`PROGRAMS`], not the corpus (a quick check of a new
/// program).
const PROGRAMS_ONLY_ENV: &str = "VESPER_RUN_PROGRAMS_ONLY";

/// The flip gate's workload name for [`run_cost`]
/// (scripts/ci/flip-gate/run.json).
const GATE_WORKLOAD: &str = "run";

fn package() -> &'static Package {
    static P: OnceLock<Package> = OnceLock::new();
    P.get_or_init(|| Package::load("packages/vesper-run"))
}

fn entry() -> &'static Entry {
    static E: OnceLock<Entry> = OnceLock::new();
    E.get_or_init(|| package().entry("run_str", true))
}

/// (optimize, fuel) of each run.
const CONFIGS: &[(bool, u64)] = &[
    (true, 10_000_000),
    (false, 10_000_000),
    (true, 1),
    (true, 3),
    (true, 17),
    (false, 40),
];

/// Programs for the machine's paths the corpus reaches rarely.
const PROGRAMS: &[(&str, &str)] = &[
    (
        // Element views (§13): `f(inout s[i])`, methods on `s[i]`, `match s.try_get(i)`
        // and `try_get_mut`, `swap` and `replace` lend or bind the element in place.
        "element_views_arguments",
        "struct State { slots: ChunkSeq[u32], n: u64 } \
         fn fresh(n: u64) -> State { State { slots: ChunkSeq::new[u32](), n: n } } \
         impl State { \
           fn bump(inout self, v: u32) { self.slots.push(v); self.n = wrapping_add(self.n, 1); } \
           fn weight(in self) -> u64 { wrapping_add(self.slots.len(), wrapping_mul(self.n, 10)) } } \
         fn add(inout s: State, v: u32) { s.slots.push(v); s.n = wrapping_add(s.n, 100); } \
         fn weigh(in s: State) -> u64 { s.weight() } \
         fn body() -> u64 eff [Fail[RuntimeError]] { \
           let mut states = ChunkSeq::new[State](); \
           states.push(fresh(0)); states.push(fresh(0)); \
           add(inout states[1], 7); add(inout states[1], 8); add(inout states[0], 9); \
           states[1].bump(3); \
           wrapping_add(weigh(in states[0]), wrapping_mul(states[1].weight(), 10000)) } \
         fn main() -> u64 { handle Fail[RuntimeError] in { body() } \
           with { return x => x, raise(e, k) => 999, } }",
    ),
    (
        "element_views_match",
        "struct State { slots: ChunkSeq[u32], n: u64 } \
         fn fresh(n: u64) -> State { State { slots: ChunkSeq::new[u32](), n: n } } \
         fn add(inout s: State, v: u32) { s.slots.push(v); s.n = wrapping_add(s.n, 1); } \
         fn total(in states: ChunkSeq[State]) -> u64 { \
           let mut i: u64 = 0; let mut t: u64 = 0; \
           loop { match states.try_get(i) { \
             Some(s) => { t = wrapping_add(t, wrapping_add(s.slots.len(), wrapping_mul(s.n, 1000))); }, \
             None => { break; }, } \
             i = wrapping_add(i, 1); } t } \
         fn touch(inout xs: Slice[State]) -> bool { \
           match xs.try_get_mut(0) { Some(s) => { add(inout s, 1); true }, None => false } } \
         fn main() -> u64 { \
           let mut states = ChunkSeq::new[State](); \
           states.push(fresh(0)); states.push(fresh(0)); \
           match states.try_get_mut(1) { \
             Some(s) => { add(inout s, 4); add(inout s, 5); s.n = wrapping_add(s.n, 10); s.slots.push(6); }, \
             None => {}, } \
           let missed = match states.try_get_mut(7) { Some(s) => { s.n = 99; 1 }, None => 0 }; \
           let touched = touch(inout states[0..1]); \
           let mut nested = ChunkSeq::new[ChunkSeq[u64]](); nested.push(ChunkSeq::new[u64]()); \
           match nested.try_get_mut(0) { Some(q) => { q.push(3); q.push(4); }, None => {} } \
           let q = match nested.try_get(0) { Some(q) => q.len(), _ => 0 }; \
           let mut words = ChunkSeq::new[u64](); words.push(5); \
           match words.try_get_mut(0) { Some(w) => { w = wrapping_mul(w, 3); }, None => {} } \
           let w = match words.try_get(0) { Some(w) => w, None => 0 }; \
           let r = wrapping_add(total(in states), wrapping_mul(q, 1000000)); \
           let flags = if touched { 10000000 } else { 0 }; \
           wrapping_add(wrapping_add(r, flags), wrapping_add(wrapping_mul(missed, 7), wrapping_mul(w, 100000000))) }",
    ),
    (
        "element_views_swap_replace",
        "struct State { slots: ChunkSeq[u32], n: u64 } \
         fn fresh(n: u64) -> State { State { slots: ChunkSeq::new[u32](), n: n } } \
         fn put[T: mod affine](inout xs: ChunkSeq[T], i: u64, sink v: T) -> T eff [Fail[RuntimeError]] { \
           replace(inout xs[i], sink v) } \
         fn lend[T: mod affine](inout xs: ChunkSeq[T], inout y: T) eff [Fail[RuntimeError]] { \
           swap(inout xs[0], inout y) } \
         fn body() -> u64 eff [Fail[RuntimeError]] { \
           let mut a = ChunkSeq::new[u32](); a.push(1); a.push(2); a.push(3); \
           let old = put(inout a, 1, 7); \
           let mut y: u32 = 40; lend(inout a, inout y); \
           let mut states = ChunkSeq::new[State](); states.push(fresh(5)); \
           let mut other = fresh(6); other.slots.push(1); \
           swap(inout states[0], inout other); \
           let was = replace(inout states[0], fresh(8)); \
           let mut spare = fresh(2); lend(inout states, inout spare); \
           let r = wrapping_add(wrapping_add(was.n, wrapping_mul(other.n, 10)), wrapping_mul(spare.n, 100)); \
           let digits = wrapping_add(wrapping_add(widen_u64(a[0]), wrapping_mul(widen_u64(a[1]), 100)), wrapping_mul(widen_u64(a[2]), 10000)); \
           wrapping_add(wrapping_add(digits, wrapping_mul(widen_u64(old), 1000000)), \
             wrapping_add(wrapping_mul(widen_u64(y), 10000000), wrapping_mul(r, 1000000000))) } \
         fn main() -> u64 { handle Fail[RuntimeError] in { body() } \
           with { return x => x, raise(e, k) => 999, } }",
    ),
    (
        // A source `Pinned[T]` is an ordinary struct (the generated one of a
        // `.vsys` import is not run here).
        "source_pinned_struct",
        "linear struct Pinned[T] { data: ChunkSeq[T] } \
         fn umem() -> Pinned[u8] { \
           let mut b = ChunkSeq::with_capacity[u8](16); b.resize(16, 3); Pinned { data: b } } \
         fn release(sink p: Pinned[u8]) -> u64 { let Pinned { data } = p; data.len() } \
         fn main() -> u64 { let mut p = umem(); p.data.push(9u8); \
           let last = widen_u64(p.data[?16] ?? 0u8); wrapping_add(last, wrapping_mul(release(sink p), 100)) }",
    ),
    (
        // The byte scans: checksum, equality, ordering and searches, on a
        // sequence and on views of it.
        "byte_scans",
        "fn bytes() -> ChunkSeq[u8] { let mut s = ChunkSeq::new[u8](); \
           s.push(1u8); s.push(2u8); s.push(3u8); s.push(250u8); s.push(70u8); s } \
         fn find(in b: Slice[u8]) -> (u64, u64, u64, u64) { \
           (match b.find_byte(250) { Option::Some(i) => i, Option::None => 99 }, \
            match b.find_byte(9) { Option::Some(i) => i, Option::None => 99 }, \
            match b.find_either(3, 70) { Option::Some(i) => i, Option::None => 99 }, \
            match b.find_not_in(14, 0, false) { Option::Some(i) => i, Option::None => 99 }) } \
         fn main() -> (u64, bool, bool, i32, i32, i32, (u64, u64, u64, u64)) { \
           let a = bytes(); let b = bytes(); \
           (a.sum_be16(), a.eq(in b), a[0..3].eq(in b[0..4]), \
            a[0..3].cmp(in b[0..3]), a[0..3].cmp(in b[0..4]), a[1..4].cmp(in b[0..3]), \
            find(in a[0..5])) }",
    ),
    (
        // The interval forms: `copy_within` (overlapping), `fill`, ranges that
        // do not fit, and `extend_from_within`.
        "byte_intervals",
        "fn main() -> (bool, bool, bool, bool, bool, u64, u64) { \
           let mut s = ChunkSeq::new[u8](); \
           s.push(1u8); s.push(2u8); s.push(3u8); s.push(4u8); s.push(5u8); \
           let a = s.try_copy_within(0, 3, 2); \
           let b = s.try_copy_within(3, 9, 0); \
           let c = s.try_fill(1, 3, 7u8); \
           let d = s.try_fill(4, 9, 7u8); \
           let e = s.try_extend_from_within(1, 4); \
           let f = s.try_extend_from_within(5, 99); \
           (a, b, c, d, e && !f, s.sum_be16(), s.len()) }",
    ),
    (
        // The ASCII case scans.
        "byte_case",
        "fn main() -> (bool, bool, bool, u64, u64) { \
           let mut s = ChunkSeq::new[u8](); \
           s.push(72u8); s.push(105u8); s.push(90u8); s.push(64u8); s.push(91u8); \
           let mut t = ChunkSeq::new[u8](); \
           t.push(104u8); t.push(73u8); t.push(122u8); t.push(64u8); t.push(91u8); \
           let same = s.eq_ignore_ascii_case(in t); \
           let a = s.try_make_ascii_lowercase(0, 4); \
           let b = s.try_make_ascii_lowercase(2, 9); \
           let mut u = ChunkSeq::new[u8](); u.extend_ascii_lowercase(in s); u.extend_ascii_lowercase(in t); \
           (same, a, b, s.sum_be16(), u.sum_be16()) }",
    ),
    (
        // Loops whose index accesses the bounds-hoisting pass guards once.
        "byte_guards",
        "fn body() -> (u64, u64, u64, u64) eff [Fail[RuntimeError]] { \
           let mut s = ChunkSeq::new[u64](); \
           for k in 0..40 { s.push(wrapping_mul(k, 3)); } \
           let mut a: u64 = 0; \
           for i in 0..39 { a = wrapping_add(a, wrapping_add(s[i], s[i + 1])); } \
           let mut b: u64 = 0; \
           for i in 0..20 { b = wrapping_add(b, s[wrapping_mul(2, i)]); } \
           let mut c: u64 = 0; \
           for i in 0..10 { c = wrapping_add(c, wrapping_add(s[wrapping_add(i, 5)], s[wrapping_sub(30, i)])); } \
           let t = s.as_slice(); \
           let mut d: u64 = 0; \
           for i in 0..t.len() { d = wrapping_add(d, t[i]); } \
           (a, b, c, d) } \
         fn main() -> (u64, u64, u64, u64) { handle Fail[RuntimeError] in { body() } with { return x => x, raise(e, k) => (0, 0, 0, 0), } }",
    ),
    (
        // Integer lanes: wrapping and saturating arithmetic, shifts, ordered compares, select, shuffle and reductions.
        "vector_lanes",
        "fn kernel() -> (u8, u8, u32, i64, u64, u64, u8) eff [Isa[Baseline128]] { \
         let a = Vec::add(Vec::splat[u8, 16](250), Vec::splat[u8, 16](10)); \
         let s = Vec::saturating_add(Vec::splat[u8, 16](250), Vec::splat[u8, 16](10)); \
         let sh = Vec::shl(Vec::splat[u32, 4](1), 33); \
         let neg = Vec::shr(Vec::splat[i64, 2](-16), 2); \
         let lt = Vec::lt(Vec::from[i64, 2](-1, 5), Vec::from[i64, 2](0, 4)); \
         let ult = Vec::lt(Vec::from[u64, 2](18446744073709551615, 5), Vec::from[u64, 2](0, 6)); \
         let sel = Vec::select(Vec::lt(Vec::from[u32, 4](1, 9, 3, 7), Vec::splat[u32, 4](5)), Vec::splat[u32, 4](100), Vec::from[u32, 4](10, 20, 30, 40)); \
         let sw = Vec::shuffle(Vec::from[u8, 16](0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15), 15, 14, 13, 12, 11, 10, 9, 8, 7, 6, 5, 4, 3, 2, 1, 0); \
         (Vec::extract(a, 0), Vec::extract(s, 3), Vec::extract(sh, 0), Vec::extract(neg, 1), \
         wrapping_add(Mask::bitmask(lt), Mask::bitmask(ult)), wrapping_add(widen_u64(Vec::reduce_add(sel)), widen_u64(Vec::reduce_max(Vec::from[u32, 4](3, 9, 4294967295, 1)))), Vec::extract(sw, 0)) } \
         fn main() -> Option[(u8, u8, u32, i64, u64, u64, u8)] { if Isa::supported[Baseline128]() { Some(kernel()) } else { None } }",
    ),
    (
        // Float lanes: min/max zeros, NaN compares, fused multiply-add, sqrt, bit casts.
        "vector_floats",
        "fn kernel() -> (u64, u64, f64, f32, u64, u64) eff [Isa[Baseline128]] { \
         let mn = Vec::min(Vec::from[f64, 2](0.0, -0.0), Vec::from[f64, 2](-0.0, 0.0)); \
         let mx = Vec::max(Vec::from[f64, 2](0.0, -0.0), Vec::from[f64, 2](-0.0, 0.0)); \
         let nan = Vec::div(Vec::splat[f64, 2](0.0), Vec::splat[f64, 2](0.0)); \
         let f = Vec::mul_add(Vec::from[f32, 4](1.5, 2.0, 3.0, 4.0), Vec::splat[f32, 4](2.0), Vec::splat[f32, 4](0.25)); \
         let r = Vec::sqrt(Vec::from[f64, 2](9.0, 2.0)); \
         let bits = Vec::to_bits(Vec::from[f32, 4](1.0, 2.0, 3.0, 4.0)); \
         (Vec::extract(Vec::to_bits(mn), 0), Vec::extract(Vec::to_bits(mx), 1), \
         Vec::extract(r, 1), Vec::extract(f, 2), \
         wrapping_add(Mask::bitmask(Vec::ne(nan, nan)), wrapping_mul(Mask::bitmask(Vec::eq(nan, nan)), 10)), \
         widen_u64(Vec::reduce_add(bits))) } \
         fn main() -> Option[(u64, u64, f64, f32, u64, u64)] { if Isa::supported[Baseline128]() { Some(kernel()) } else { None } }",
    ),
    (
        // Masked loads of a string, in-bounds and active masks, mask algebra.
        "vector_strings",
        "fn kernel() -> (u8, u8, u64, u64, bool, bool, u64) eff [Isa[Baseline128]] { \
         let v = Vec::load_masked[u8, 16](\"abc\", 1); \
         let m = Mask::active[u8, 16](13, 16); \
         let hay = Vec::eq(Vec::load_masked[u8, 16](\"needle in a haystack\", 2), Vec::splat[u8, 16](97)); \
         let both = Mask::and(Mask::in_bounds[u8, 16](\"abc\", 1), Mask::not(m)); \
         (Vec::extract(v, 1), Vec::extract(v, 2), Mask::count(Mask::in_bounds[u8, 16](\"abc\", 1)), Mask::bitmask(m), \
         Mask::any(m), Mask::all(m), wrapping_add(Mask::count(hay), Mask::bitmask(both))) } \
         fn main() -> Option[(u8, u8, u64, u64, bool, bool, u64)] { if Isa::supported[Baseline128]() { Some(kernel()) } else { None } }",
    ),
    (
        // Slice loads and stores of a byte sequence: plain, and masked past the end.
        "vector_slices",
        "fn kernel() -> (u64, u64, u8, u64) eff [Isa[Baseline128], Fail[RuntimeError]] { \
         let mut s = ChunkSeq::new[u8](); \
         for k in 0..20 { s.push(wrapping_u8(k)); } \
         let v = Vec::load[u8, 16](in s, 2); \
         let w = Vec::add(v, Vec::splat[u8, 16](100)); \
         Vec::store(inout s, 0, w); \
         Vec::store_masked(inout s, 12, Vec::splat[u8, 16](7)); \
         let tail = Vec::load_masked[u8, 16](in s, 10); \
         (wrapping_add(widen_u64(Vec::reduce_add(Vec::load[u8, 16](in s, 0))), 0), Mask::count(Mask::active[u8, 16](4, 10)), \
         Vec::extract(tail, 1), widen_u64(Vec::extract(tail, 15))) } \
         fn main() -> Option[(u64, u64, u8, u64)] { if Isa::supported[Baseline128]() { Some(handle Fail[RuntimeError] in { kernel() } with { return x => x, raise(e, k) => (0, 0, 0, 0), }) } else { None } }",
    ),
    (
        "profile_predicated_slices",
        "fn kernel[P: IsaProfile]() -> (u32, u32) eff [Isa[P]] { \
         let mut s = ChunkSeq::new[u32](); s.push(1); s.push(2); s.push(1); \
         let active = P::active_mask[u32](0, s.len()); \
         let v = VVec::load_masked(in s, 0, active, 9); \
         let m = VVec::eq(v, VVec::splat[P, u32](1)); \
         VVec::store_masked(inout s, 0, m, VVec::splat[P, u32](7)); \
         (VVec::reduce_add(v), VVec::reduce_add(VVec::load_masked(in s, 0, active, 0))) } \
         fn main() -> (u32, u32) { if Isa::supported[Baseline128]() { kernel[Baseline128]() } else { (0, 0) } }",
    ),
    (
        // Lane `sqrt` and `mul_add` on random bit patterns and near-cancelling sums.
        "vector_softfloat",
        "fn step(sink s: u64) -> u64 { \
         let a = s ^ wrapping_shl_u64(s, 13); \
         let b = a ^ wrapping_shr_u64(a, 7); \
         b ^ wrapping_shl_u64(b, 17) \
         } \
         fn near_one(s: u64) -> u64 { \
         let e = wrapping_add(1019, wrapping_shr_u64(s, 60) & 7); \
         (s & 9227875636482146303) | wrapping_shl_u64(e, 52) \
         } \
         fn near_one32(s: u64) -> u32 { \
         let e = wrapping_add(123, wrapping_shr_u64(s, 60) & 7); \
         wrapping_u32((s & 2155872255) | wrapping_shl_u64(e, 23)) \
         } \
         fn fold64(x: f64) -> u64 { if x != x { 0 } else { to_bits_f64(x) } } \
         fn fold32(x: f32) -> u64 { if x != x { 0 } else { widen_u64(to_bits_f32(x)) } } \
         fn kernel() -> (u64, u64, u64, u64) eff [Isa[Baseline128]] { \
         let mut s: u64 = 88172645463325252; \
         let mut fma64: u64 = 0; \
         let mut sqrt64: u64 = 0; \
         let mut fma32: u64 = 0; \
         let mut sqrt32: u64 = 0; \
         for i in 0..1500 { \
         s = step(sink s); \
         let x = if i % 2 == 0 { from_bits_f64(s) } else { from_bits_f64(near_one(s)) }; \
         s = step(sink s); \
         let y = from_bits_f64(near_one(s)); \
         s = step(sink s); \
         let z = if i % 3 == 0 { -(x * y) } else { from_bits_f64(near_one(s)) }; \
         s = step(sink s); \
         let x2 = from_bits_f64(near_one(s)); \
         let r = Vec::mul_add(Vec::from[f64, 2](x, x2), Vec::from[f64, 2](y, y), Vec::from[f64, 2](z, x2)); \
         fma64 = fma64 ^ fold64(Vec::extract(r, 0)) ^ wrapping_shl_u64(fold64(Vec::extract(r, 1)), 1); \
         let q = Vec::sqrt(Vec::from[f64, 2](x, y)); \
         sqrt64 = sqrt64 ^ fold64(Vec::extract(q, 0)) ^ wrapping_shl_u64(fold64(Vec::extract(q, 1)), 1); \
         s = step(sink s); \
         let u = if i % 2 == 0 { from_bits_f32(wrapping_u32(s)) } else { from_bits_f32(near_one32(s)) }; \
         let v = from_bits_f32(near_one32(wrapping_shr_u64(s, 8))); \
         let w = if i % 3 == 0 { -(u * v) } else { from_bits_f32(near_one32(wrapping_shr_u64(s, 16))) }; \
         let r32 = Vec::mul_add(Vec::splat[f32, 4](u), Vec::splat[f32, 4](v), Vec::splat[f32, 4](w)); \
         fma32 = fma32 ^ fold32(Vec::extract(r32, 0)); \
         let q32 = Vec::sqrt(Vec::splat[f32, 4](u)); \
         sqrt32 = sqrt32 ^ fold32(Vec::extract(q32, 3)); \
         } \
         (fma64, sqrt64, fma32, sqrt32) } \
         fn main() -> Option[(u64, u64, u64, u64)] { if Isa::supported[Baseline128]() { Some(kernel()) } else { None } }",
    ),
    (
        // Products far below half the least subnormal round to zero, not to it.
        "vector_underflow",
        "fn main() -> Option[(u64, u64, u64)] { \
         if Isa::supported[Baseline128]() { \
         let t = from_bits_f64(3); \
         let r = Vec::mul_add(Vec::splat[f64, 2](t), Vec::splat[f64, 2](t), Vec::splat[f64, 2](0.0)); \
         let h = from_bits_f64(4503599627370496); \
         let r2 = Vec::mul_add(Vec::splat[f64, 2](h), Vec::splat[f64, 2](h), Vec::splat[f64, 2](h)); \
         let u = from_bits_f32(3u32); \
         let r3 = Vec::mul_add(Vec::splat[f32, 4](u), Vec::splat[f32, 4](u), Vec::splat[f32, 4](0.0f32)); \
         Some((to_bits_f64(Vec::extract(r, 0)), to_bits_f64(Vec::extract(r2, 1)), widen_u64(to_bits_f32(Vec::extract(r3, 2))))) } \
         else { None } }",
    ),
    (
        // The bounds- and alignment-checked atomic loads and stores of a byte
        // sequence, on one element and on little-endian 32- and 64-bit words.
        "byte_atomics",
        "fn main() -> (bool, bool, bool, u32, u64, u8, bool) { \
           let mut s = ChunkSeq::new[u8](); \
           s.push(1u8); s.push(2u8); s.push(3u8); s.push(4u8); s.push(5u8); s.push(6u8); s.push(7u8); s.push(8u8); \
           let a = s.try_atomic_store(0, 9u8, MemoryOrder::Release); \
           let b = s.try_atomic_store_u32(4, 16909060u32, MemoryOrder::Release); \
           let c = s.try_atomic_store_u32(2, 1u32, MemoryOrder::Release); \
           let d = s.try_atomic_store_u64(8, 1u64, MemoryOrder::Release); \
           let w = match s.try_atomic_load_u32(4, MemoryOrder::Acquire) { Option::Some(x) => x, Option::None => 0u32 }; \
           let q = match s.try_atomic_load_u64(0, MemoryOrder::Acquire) { Option::Some(x) => x, Option::None => 0u64 }; \
           let e = match s.try_atomic_load(0, MemoryOrder::Acquire) { Option::Some(x) => x, Option::None => 0u8 }; \
           let f = match s.try_atomic_load_u32(6, MemoryOrder::Acquire) { Option::Some(_) => true, Option::None => false }; \
           (a && b, c, d || f, w, q, e, e == 9u8) }",
    ),
    (
        "arith",
        "fn main() -> i64 { let a: i64 = 7; let b = wrapping_sub(wrapping_mul(a, 6), 2); b }",
    ),
    (
        "kinds",
        "fn main() -> (u8, i8, u16, i32, u64, bool) { \
         let a: u8 = 250; let b: u8 = 10; let c: i8 = -100; let d: i8 = 100; \
         let e: u16 = 65535; let f: i32 = -2147483648; let g: u64 = 18446744073709551615; \
         let h: u8 = 3; let i: u8 = 4; \
         (wrapping_add(a, b), wrapping_sub(c, d), e, f, g, h < i) }",
    ),
    (
        "saturating operators",
        "fn main() -> (u8, i8, u64) { let a: u8 = 250; let b: i8 = -120; let c: u64 = 0; (a +| 10, b *| 2, c -| 1) }",
    ),
    (
        "saturating casts",
        "fn clamp(x: f64) -> u8 { x as| u8 } fn main() -> (u8, i16, u8, u8) { let x: i64 = -3; let y: u64 = 65536; (x as| u8, y as| i16, clamp(300.0), clamp(0.0 / 0.0)) }",
    ),
    (
        "wrapping shifts",
        "fn main() -> (u8, i64) { let x: u8 = 129; let y: i64 = -8; let n: u32 = 65; (x <<% n, y >>% n) }",
    ),
    (
        "bits",
        "fn main() -> (u32, u8, u8, i32, u8, i64) { \
         let one: u32 = 1; let x: u8 = 129; let y: u8 = 1; let z: u8 = 9; let five: i32 = 5; \
         let m: u8 = 12; let n: i64 = -8; \
         (bit_shl(one, 31), rotate_left(x, 1), bit_shl(y, z), ~five, m & 10 | 1 ^ 3, bit_shr(n, 1)) }",
    ),
    (
        "conversions",
        "fn main() -> (u8, i16, u64, u8) { \
         let a: i8 = -3; let b: u32 = 7; let c: i64 = 300; \
         (wrapping_u8(c), widen_i16(a), widen_u64(b), wrapping_u8(-1)) }",
    ),
    (
        "data",
        "enum Shape { Circle(i64), Rect { w: i64, h: i64 }, Dot } \
         fn area(s: Shape) -> i64 { match s { Shape::Circle(r) => wrapping_mul(3, wrapping_mul(r, r)), \
         Shape::Rect { w, h } => wrapping_mul(w, h), Shape::Dot => 0 } } \
         fn main() -> (i64, i64, i64, Shape, Shape, Shape) { \
         (area(Shape::Circle(2)), area(Shape::Rect { w: 3, h: 4 }), area(Shape::Dot), \
         Shape::Rect { w: 1, h: 2 }, Shape::Circle(5), Shape::Dot) }",
    ),
    (
        "struct_fields",
        "struct P { y: i64, x: i64, z: bool } \
         fn main() -> P { let mut p = P { y: 1, x: 2, z: false }; p.x = wrapping_add(p.x, 40); \
         p.z = true; p }",
    ),
    (
        "inout",
        "fn bump(inout n: i64) { n = wrapping_add(n, 1); } \
         struct C { a: i64, b: (i64, i64) } \
         fn main() -> C { let mut c = C { a: 1, b: (2, 3) }; bump(inout c.a); \
         bump(inout c.a); c }",
    ),
    (
        "loops",
        "fn main() -> i64 { let mut s = 0; for i in 0..100 { if bit_and(i, 3) == 0 { continue; } \
         s = wrapping_add(s, i); if s > 2000 { break; } } s }",
    ),
    (
        // A loop body's pattern rebinds each iteration (the environment
        // must stay bounded, as Rust's map does).
        "long_loop",
        "fn main() -> i64 { let mut s = 0; for i in 0..200000 { let j = wrapping_mul(i, 3); \
         s = wrapping_add(s, j); } s }",
    ),
    (
        "handlers",
        "fn d(a: u64, b: u64) -> u64 { handle Fail[RuntimeError] in { a / b } with { \
         return v => wrapping_add(v, 1), raise(e, k) => 0 } } \
         fn o(a: u8) -> u8 { handle Fail[ArithOverflow] in { a + 200 } with { \
         return v => v, raise(e, k) => 7 } } \
         fn main() -> (u64, u64, u8, u8) { (d(7, 2), d(7, 0), o(3), o(100)) }",
    ),
    (
        "nested_handlers",
        "fn inner(a: u64, b: u64) -> u64 eff [Fail[RuntimeError]] { a % b } \
         fn mid(a: u64, b: u64) -> u64 eff [Fail[RuntimeError]] { \
         handle Fail[ArithOverflow] in { let x: u8 = 255; let y = x + 1; wrapping_add(inner(a, b), widen_u64(y)) } \
         with { return v => v, raise(e, k) => 5 } } \
         fn main() -> (u64, u64) { (handle Fail[RuntimeError] in { mid(9, 0) } with { return v => v, raise(e, k) => 3 }, \
         handle Fail[RuntimeError] in { mid(9, 4) } with { return v => v, raise(e, k) => 3 }) }",
    ),
    (
        "try_raise",
        "fn f(x: i64) -> Result[i64, String] { if x > 0 { Result::Ok(x) } else { Result::Err(\"neg\") } } \
         fn g(x: i64) -> i64 eff [Fail[String]] { let v = f(x)?; wrapping_mul(v, 2) } \
         fn h() -> i64 eff [Fail[String]] { Fail::raise(\"boom\") } \
         fn main() -> (i64, i64, i64) { \
         (handle Fail[String] in { g(4) } with { return v => v, raise(e, k) => 99 }, \
         handle Fail[String] in { g(-1) } with { return v => v, raise(e, k) => 99 }, \
         handle Fail[String] in { h() } with { return v => v, raise(e, k) => 98 }) }",
    ),
    (
        // A closure performs to the handler it was made under, a function
        // value to the caller's handler where it is passed, and an open row
        // takes all of the caller's evidence.
        "evidence_binding",
        "effect Ask { fn ask() -> i64; } \
         fn twice(f: fn() -> i64 eff [Ask]) -> i64 eff [Ask] { handle Ask in \
         { wrapping_add(f(), Ask::ask()) } with { return x => x, ask(k) => k(100), } } \
         fn open[e: eff](f: fn() -> i64 eff [e]) -> i64 eff [e] { handle Ask in { f() } \
         with { return x => x, ask(k) => k(1000), } } \
         fn asked() -> i64 eff [Ask] { wrapping_add(Ask::ask(), 1) } \
         fn main() -> (i64, i64, i64, i64, i64) { handle Ask in { \
         let a = twice(|| Ask::ask()); let b = twice(asked); \
         let d = handle Ask in { twice(|| wrapping_mul(Ask::ask(), 2)) } \
         with { return x => x, ask(k) => k(7), }; \
         let e = open(asked); let g = open(|| Ask::ask()); (a, b, d, e, g) } \
         with { return x => x, ask(k) => k(3), } }",
    ),
    (
        // Float display (shortest digits, no exponent, `-0`, `NaN`, `inf`),
        // binary32 rounding, `%`, conversions, bits and literal patterns.
        "float_values",
        "fn kind(x: f64) -> i64 { match x { 0.5 => 1, 2.0 => 2, _ => 3 } } \
         fn kind32(x: f32) -> i64 { match x { 0.1 => 1, _ => 2 } } \
         fn main() -> (f64, f64, f64, f64, f32, f32, f64, f64, f64, (f64, f32, u64, u32, f32), \
         (i64, i64, i64, i64, bool, bool)) { \
         let tenth: f32 = 0.1; let third: f32 = 1.0; let z: f64 = 0.0; \
         (0.1 + 0.2, 1e300, 1.5e-7, -z, tenth * 3.0, third / 3.0, 7.5 % 2.0, z / z, -1.0 / z, \
         (widen_f64(tenth), nearest_f32(16777217.0), to_bits_f64(1.0), to_bits_f32(tenth), \
         from_bits_f32(1)), (kind(0.5), kind(2.0), kind(z), kind32(tenth), z == -z, z / z == z / z)) }",
    ),
    (
        // A labelled operation goes to the handler with its label, past an
        // inner unlabelled one of the same effect.
        "labelled_raise",
        "fn pick(n: u64) -> u64 eff [stop: Fail[u64]] { \
         let inner = handle Fail[u64] in { if n > 5 { stop.raise(n) } else { n } } \
         with { return v => v, raise(e, k) => wrapping_add(e, 100), }; wrapping_add(inner, 1) } \
         fn main() -> (u64, u64) { let a = handle stop: Fail[u64] in { pick(3) } \
         with { return v => v, raise(e, k) => wrapping_mul(e, 10), }; \
         let b = handle stop: Fail[u64] in { pick(7) } \
         with { return v => v, raise(e, k) => wrapping_mul(e, 10), }; (a, b) }",
    ),
    (
        // `Box::new` makes a `Box` data value that `Box(x)` patterns open.
        "box_values",
        "enum T { Leaf, Node { v: i64, next: Box[T] } } \
         fn sum(sink t: T) -> i64 { match t { T::Leaf => 0, \
         T::Node { v, next } => match next { Box(rest) => wrapping_add(v, sum(sink rest)) } } } \
         fn main() -> (i64, Box[i64]) { \
         let t = T::Node { v: 1, next: Box::new(T::Node { v: 2, next: Box::new(T::Leaf) }) }; \
         (sum(sink t), Box::new(5)) }",
    ),
    (
        // `return` in a handled body leaves the function, skipping the
        // return clause and the rest of the caller's body.
        "nested_return",
        "effect Ask { fn ask() -> i64; } \
         fn early(x: i64) -> i64 { let r = handle Ask in { if x > 0 { return wrapping_add(x, 1000); } \
         Ask::ask() } with { return v => wrapping_mul(v, 2), ask(k) => k(5), }; wrapping_add(r, 1) } \
         fn main() -> (i64, i64) { (early(1), early(0)) }",
    ),
    (
        // An effectful function value binds the incoming capability
        // (`bind_callable_evidence`): the outer handler answers.
        "bound_evidence",
        "effect Ask { fn ask() -> i64; } fn ask() -> i64 eff [Ask] { Ask::ask() } \
         fn apply(sink f: fn() -> i64 eff [Ask]) -> i64 eff [Ask] { handle inner: Ask in { f() } \
         with { return x => x, ask(k) => 2, } } \
         fn main() -> i64 { let f = ask; handle outer: Ask in { apply(sink f) } \
         with { return x => x, ask(k) => 1, } }",
    ),
    (
        // A clause writes an `inout` operation argument before aborting.
        "inout_operation",
        "effect Stop { fn stop(inout x: i64) -> i64; } fn main() -> i64 { let mut x = 0; \
         let r = handle Stop in { x += 5; Stop::stop(inout x); x = wrapping_add(x, 100); 1 } \
         with { return v => v, stop(x, k) => { x = wrapping_add(x, 30); 7 }, }; \
         wrapping_add(wrapping_mul(r, 1000), x) }",
    ),
    (
        // The clause writes one field of the caller's record and resumes.
        "inout_operation_field",
        "struct P { a: i64, b: i64 } effect Bump { fn bump(inout x: i64) -> i64; } fn main() -> (i64, i64) { \
         let mut p = P { a: 1, b: 2 }; let r = handle Bump in { Bump::bump(inout p.b); 10 } \
         with { return v => v, bump(x, k) => { x = wrapping_add(x, 40); k(5) }, }; \
         (wrapping_add(r, p.a), p.b) }",
    ),
    (
        // The place is an `inout` parameter of the function that performs.
        "inout_operation_parameter",
        "effect Bump { fn bump(inout x: i64) -> i64; } fn go(inout n: i64) -> i64 eff [Bump] { \
         Bump::bump(inout n) } fn main() -> (i64, i64) { let mut n = 3; \
         let r = handle Bump in { go(inout n) } \
         with { return v => v, bump(x, k) => { x = wrapping_mul(x, 7); k(1) }, }; (r, n) }",
    ),
    (
        // The place is born inside the handled body, which a resume restores.
        "inout_operation_body_local",
        "effect Bump { fn bump(inout x: i64) -> i64; } fn main() -> i64 { \
         handle Bump in { let mut y = 1; Bump::bump(inout y); y } \
         with { return v => v, bump(x, k) => { x = 9; k(0) }, } }",
    ),
    (
        // Non-ASCII text in a result: printable chars stay, Grapheme_Extend and
        // unprintable ones become `\u{..}`.
        "non_ascii_results",
        "fn main() -> (String, String) { (\"caf\\u{e9} \\u{1f600} \\u{4e2d}\\u{6587}\", \
         \"e\\u{301}\\u{a0}\\u{ad}\\u{85}\\u{200d}\\u{feff}\\u{10ffff}\") }",
    ),
    (
        // Every atomic operation on integer and bool cells.
        "atomic_operations",
        "fn main() -> (u8, i8, u64, bool, (u8, i16, bool), Result[u64, u64], Result[u64, u64]) { \
         let a: Atomic[u8] = Atomic::new(250); let b: Atomic[i8] = Atomic::new(-100); \
         let c: Atomic[u64] = Atomic::new(5); let d: Atomic[bool] = Atomic::new(false); \
         let e: Atomic[i16] = Atomic::new(-1); \
         let _ = a.fetch_add(10, MemoryOrder::SeqCst); let _ = b.fetch_sub(100, MemoryOrder::Relaxed); \
         let _ = c.swap(9, MemoryOrder::AcqRel); let _ = c.fetch_xor(3, MemoryOrder::SeqCst); \
         let _ = d.fetch_or(true, MemoryOrder::SeqCst); let _ = d.fetch_and(true, MemoryOrder::SeqCst); \
         let _ = d.fetch_xor(true, MemoryOrder::SeqCst); \
         let _ = e.fetch_and(255, MemoryOrder::SeqCst); e.store(-7, MemoryOrder::Release); \
         let hit = c.compare_exchange(10, 20, MemoryOrder::SeqCst, MemoryOrder::Relaxed); \
         let miss = c.compare_exchange(10, 30, MemoryOrder::SeqCst, MemoryOrder::Relaxed); \
         (a.load(MemoryOrder::SeqCst), b.load(MemoryOrder::SeqCst), c.load(MemoryOrder::Acquire), \
         d.load(MemoryOrder::SeqCst), (a.swap(1, MemoryOrder::SeqCst), e.load(MemoryOrder::SeqCst), \
         d.swap(true, MemoryOrder::SeqCst)), hit, miss) }",
    ),
    (
        // A nested handler's clause performs to the outer handler, then
        // resumes its own continuation (three levels, twice).
        "nested_clause_resumes",
        "linear effect Ask { fn ask() -> i64; } fn main() -> i64 { handle Ask in { handle Ask in { \
         handle Ask in { Ask::ask() } with { return v => wrapping_add(v, 1000), \
         ask(k) => k(Ask::ask()), } } with { return v => wrapping_add(v, 100), \
         ask(k) => k(Ask::ask()), } } with { return v => v, ask(k) => k(7), } }",
    ),
    (
        "aborting_operation",
        "effect Stop { fn stop() -> i64; } fn main() -> i64 { let mut x = 0; \
         let r = handle Stop in { x += 5; Stop::stop(); x += 100; 1 } \
         with { return v => v, stop(k) => 7, }; wrapping_add(wrapping_mul(r, 1000), x) }",
    ),
    (
        "resumed_continuations",
        "effect Ask { fn ask(x: i64) -> i64; } \
         fn f(n: i64) -> i64 eff [Ask] { let mut s = 0; for i in 0..n { s = wrapping_add(s, Ask::ask(i)); } s } \
         fn main() -> (i64, i64) { (handle Ask in { f(10) } with { return v => wrapping_mul(v, 2), \
         ask(x, k) => k(wrapping_mul(x, x)) }, handle Ask in { wrapping_add(Ask::ask(1), 100) } \
         with { return v => v, ask(x, k) => wrapping_add(k(x), 1000) }) }",
    ),
    (
        "aborting_loop",
        "effect Stop { fn stop() -> i64; } fn main() -> i64 { let mut s = 0; for i in 0..2000 { \
         s = wrapping_add(s, handle Stop in { wrapping_add(Stop::stop(), i) } \
         with { return v => v, stop(k) => 2, }); } s }",
    ),
    (
        "state_handlers",
        "linear effect Counter { fn next() -> i64; } \
         fn main() -> (i64, (i64, i64)) { (handle Counter state c = 0 in { \
         wrapping_add(Counter::next(), Counter::next()) } with { \
         return (v, c) => wrapping_add(wrapping_mul(v, 10), c), next(c, k) => k(c, wrapping_add(c, 1)), }, \
         handle Counter state c = 5 in { Counter::next() } with { \
         return p => p, next(c, k) => k(c, wrapping_mul(c, 2)), }) }",
    ),
    (
        "sequences",
        "fn len(in s: Slice[u8]) -> u64 { s.len() } \
         fn run() -> (u64, ChunkSeq[u8], u32, u16, bool, u64) eff [Fail[RuntimeError]] { \
         let mut b: ChunkSeq[u8] = ChunkSeq::new[u8](); for i in 0..40 { b.push(wrapping_u8(i)); } \
         b.write_u32_be(4, 3735928559); let r = b.read_u32_be(4); let w = b.read_u16_le(8); \
         let ok = b.try_write_u64_le(36, 1); let mut c: ChunkSeq[u8] = ChunkSeq::new[u8](); \
         c.extend(in b[2..6]); c.extend(in b[30..33]); let head = match c.pop() { \
         Option::Some(x) => widen_u64(x), Option::None => 99 }; \
         (head, c, r, w, ok, len(in b[10..15])) } \
         fn main() -> (u64, ChunkSeq[u8], u32, u16, bool, u64) { handle Fail[RuntimeError] in { run() } \
         with { return v => v, raise(e, k) => (0, ChunkSeq::new[u8](), 0, 0, false, 0) } }",
    ),
    (
        "sequence_faults",
        "fn get(in s: Slice[u64], i: u64) -> u64 eff [Fail[RuntimeError]] { s[i] } \
         fn main() -> (u64, u64) { let mut s: ChunkSeq[u64] = ChunkSeq::new[u64](); s.push(5); \
         (handle Fail[RuntimeError] in { get(in s.as_slice(), 3) } with { return v => v, raise(e, k) => 77 }, \
         handle Fail[RuntimeError] in { get(in s.as_slice(), 0) } with { return v => v, raise(e, k) => 78 }) }",
    ),
    (
        "closures",
        "fn apply(f: fn(i64) -> i64, x: i64) -> i64 { f(x) } \
         fn adder(n: i64) -> fn(i64) -> i64 { |x: i64| wrapping_add(x, n) } \
         fn main() -> (i64, i64, fn(i64) -> i64) { let k = 10; let mut s = 0; \
         for i in 0..5 { s = wrapping_add(s, apply(|x: i64| wrapping_mul(x, k), i)); } \
         let add3 = adder(3); (s, apply(|x: i64| wrapping_add(x, 1), 4), add3) }",
    ),
    (
        "unhandled_in_clause",
        "fn d(a: u64, b: u64) -> u64 eff [Fail[RuntimeError]] { a / b } \
         fn main() -> u64 { handle Fail[RuntimeError] in { \
         handle Fail[RuntimeError] in { d(1, 0) } with { return v => v, raise(e, k) => d(2, 0) } \
         } with { return v => v, raise(e, k) => 11 } }",
    ),
    (
        "recursion",
        "fn fib(n: i64) -> i64 { if n < 2 { n } else { wrapping_add(fib(wrapping_sub(n, 1)), \
         fib(wrapping_sub(n, 2))) } } fn main() -> i64 { fib(20) }",
    ),
    (
        "strings",
        "fn main() -> (String, bool, bool, bool) { \
         (\"a\\\"b\\\\c\\n\\td\\r\", \"abc\" < \"abd\", \"x\" == \"x\", \"b\" >= \"ab\") }",
    ),
    (
        "string_updates",
        "fn grow(inout s: String) { s.push_str(\"xy\"); let ok = s.push_char(66); } \
         fn pick(t: String) -> i64 { match t { \"xyB\" => 1, _ => 2 } } \
         fn total(in b: Slice[u8]) -> u64 { let mut n: u64 = 0; for i in 0..b.len() { \
         n = wrapping_add(n, match b.try_get(i) { Option::Some(x) => widen_u64(x), \
         Option::None => 0 }); } n } \
         fn main() -> (String, String, u64, u64, bool, bool, i64, i64) { \
         let mut s = String::new(); grow(inout s); let r = \"xyB\"; \
         let mut t = \"q\"; let wide = t.push_char(233); let bad = t.push_char(55296); \
         let mut c = \"zz\"; c.clear(); c.reserve(10); c.push_str(s[1..3]); \
         let b = handle Fail[RuntimeError] in { t.byte_at(9) } with \
         { return v => widen_u64(v), raise(e, k) => 99 }; \
         let n = wrapping_add(t.len(), b); let sum = total(t.as_bytes()); \
         let p = pick(r); let q = pick(\"x\"); (s, c, n, sum, wide, bad, p, q) }",
    ),
    (
        "string_view_bounds",
        "fn v(in s: Str) -> u64 { s.len() } fn main() -> u64 { let s = \"abc\"; v(s[1..5]) }",
    ),
    (
        "string_view_boundary",
        "fn v(in s: Str) -> u64 { s.len() } \
         fn main() -> u64 { let mut s = \"a\"; let ok = s.push_char(233); v(s[0..2]) }",
    ),
    (
        "unit_and_tuples",
        "fn f(t: (i64, (bool, i64))) -> i64 { let (a, (b, c)) = t; if b { a } else { c } } \
         fn main() -> ((), i64, i64, (i64,)) { ((), f((1, (true, 2))), f((1, (false, 2))), (4,)) }",
    ),
    (
        "function_values",
        "fn inc(n: i64) -> i64 { wrapping_add(n, 1) } fn ap(f: fn(i64) -> i64, n: i64) -> i64 { f(n) } \
         fn main() -> (i64, fn(i64) -> i64) { (ap(inc, 41), inc) }",
    ),
    (
        "match_literals",
        "fn name(n: u8) -> i64 { match n { 0 => 10, 1 => 20, 255 => 30, _ => 40 } } \
         fn main() -> (i64, i64, i64, i64) { (name(0), name(1), name(255), name(7)) }",
    ),
    (
        // Spins in a loop, not by recursion: ten million frames of the
        // Rust evaluator's stack took 7 GB, enough to kill the run on a
        // 15 GB host. The small-fuel configs still cut recursion short.
        "unbounded",
        "fn main() -> i64 { let mut n = 0; loop { n = wrapping_add(n, 1); } n }",
    ),
    (
        "options",
        "fn pick(b: bool) -> Option[i64] { if b { Option::Some(3) } else { Option::None } } \
         fn main() -> (Option[i64], Option[i64], bool) { (pick(true), pick(false), pick(true) == pick(true)) }",
    ),
    (
        "region_ops",
        "linear struct T { v: i64 } \
         fn main() -> (bool, bool, u64, u64, i64, u64) { region r { let a = r.box(1); let b = a; \
         let c = r.box(2); let m = r.checkpoint(); let d = r.box(3); r.commit(sink m); let u = r.used(); \
         r.set(c, 5); let t = r.box(T { v: 4 }); let before = r.used(); let T { v } = r.take(sink t); \
         let n = region q(16) { let x = q.box(7); q.used() }; \
         (a == b, a == c, u, before, wrapping_add(wrapping_add(r.get(c), r.get(d)), v), n) } }",
    ),
    (
        // DetFloat canonicalises NaN results program-wide; `eff
        // [ConstDenorm]` code flushes subnormal operands and results, but
        // not bit reinterpretations.
        "float_modes",
        "fn nan(x: f64) -> (u64, u64, u32, f64) eff [DetFloat] { \
         let n = from_bits_f64(9221120237041090561); let m = x * 1.0; \
         (to_bits_f64(n + 1.0), to_bits_f64(m), to_bits_f32(nearest_f32(n)), -n) } \
         fn flush(x: f64, y: f32) -> (f64, f32, f64, u64) eff [ConstDenorm] { \
         let tiny = from_bits_f64(1); (x * 1e-310, y * 1e-40, tiny + 0.0, to_bits_f64(tiny)) } \
         fn main() -> ((u64, u64, u32, f64), (f64, f32, f64, u64), f64) { \
         let raw = from_bits_f64(9221120237041090561); (nan(raw), flush(1.0, 1.0), 1e-310 * 1.0) }",
    ),
    (
        // Inside a generic function the payload's size comes from its value:
        // generic data binds what its fields determine, the rest is a word.
        "region_generic_payloads",
        "copy struct W[T: mod copy] { a: T, b: i64 } \
         fn put[T: mod copy](v: T) -> RegionBox[r, T] eff [r: Region] { r.box(v) } \
         fn main() -> (u64, u64, u64, u64, u64) { region r { let a = put((1, true)); \
         let s0 = r.used(); let b = put(W { a: (2, 3), b: 4 }); let s1 = r.used(); \
         let n: Option[(i64, i64, i64)] = Option::None; let c = put(n); let s2 = r.used(); \
         let x: u8 = 1; let d = put(Option::Some((x, x))); let s3 = r.used(); let e = put(2.5); \
         (s0, s1, s2, s3, r.used()) } }",
    ),
    (
        "region_first_chunk",
        "fn main() -> i64 { region r(8) { let x = r.box((1, 2)); 0 } }",
    ),
    (
        // 128-bit integers: checked arithmetic, its failures and the signed
        // corners, then the total operators.
        "wide_arith",
        "fn w(hi: u64, lo: u64) -> u128 { (widen_u128(hi) << 64) | widen_u128(lo) } \
         fn s(hi: u64, lo: u64) -> i128 { wrapping_i128(w(hi, lo)) } \
         fn add(a: u128, b: u128) -> u128 { handle Fail[ArithOverflow] in { a + b } with { \
         return v => v, raise(e, k) => 7 } } \
         fn mul(a: i128, b: i128) -> i128 { handle Fail[ArithOverflow] in { a * b } with { \
         return v => v, raise(e, k) => 8 } } \
         fn sub(a: u128, b: u128) -> u128 { handle Fail[ArithOverflow] in { a - b } with { \
         return v => v, raise(e, k) => 9 } } \
         fn div(a: i128, b: i128) -> i128 { handle Fail[RuntimeError] in { \
         handle Fail[ArithOverflow] in { a / b } with { return v => v, raise(e, k) => 1 } } \
         with { return v => v, raise(e, k) => 2 } } \
         fn rem(a: i128, b: i128) -> i128 { handle Fail[RuntimeError] in { a % b } with { \
         return v => v, raise(e, k) => 3 } } \
         fn udiv(a: u128, b: u128) -> (u128, u128) { handle Fail[RuntimeError] in { (a / b, a % b) } \
         with { return v => v, raise(e, k) => (4, 4) } } \
         fn main() -> (u128, u128, i128, i128, i128, i128, i128, (u128, u128), (u128, u128), u128, u128, \
         bool, bool, bool, bool) { \
         let max = w(18446744073709551615, 18446744073709551615); \
         let min = s(9223372036854775808, 0); \
         (add(max, 1), add(5, 6), mul(min, -1), mul(s(1, 0), 3), div(min, 3), div(min, -1), div(5, 0), \
         udiv(max, w(0, 10)), udiv(5, 0), sub(0, 1), sub(w(2, 0), w(1, 5)), \
         min < 0, max > w(0, 1), min <= min, max != w(0, 1)) }",
    ),
    (
        "wide_signed_rem",
        "fn rem(a: i128, b: i128) -> i128 { handle Fail[RuntimeError] in { a % b } with { \
         return v => v, raise(e, k) => 3 } } \
         fn main() -> (i128, i128, i128, i128) { \
         let min = wrapping_i128((widen_u128(9223372036854775808) << 64)); \
         let neg: i128 = -7; (rem(min, -1), rem(neg, 3), rem(7, -3), rem(5, 0)) }",
    ),
    (
        "wide_total",
        "fn w(hi: u64, lo: u64) -> u128 { (widen_u128(hi) << 64) | widen_u128(lo) } \
         fn s(hi: u64, lo: u64) -> i128 { wrapping_i128(w(hi, lo)) } \
         fn main() -> (u128, u128, i128, i128, u128, u128, i128, i128, i128, u128, u128, u128) { \
         let max = w(18446744073709551615, 18446744073709551615); \
         let min = s(9223372036854775808, 0); let one: u128 = 1; let top = wrapping_sub(min, 1); \
         (wrapping_add(max, one), wrapping_mul(max, max), top, wrapping_mul(min, -1), max +| 5, \
         w(3, 0) -| w(4, 0), min -| 1, top +| 1, min *| 2, w(1, 0) *| w(1, 0), \
         w(0, 255) & w(3, 15), w(1, 0) ^ (w(0, 5) | w(2, 0))) }",
    ),
    (
        "wide_shifts",
        "fn w(hi: u64, lo: u64) -> u128 { (widen_u128(hi) << 64) | widen_u128(lo) } \
         fn s(hi: u64, lo: u64) -> i128 { wrapping_i128(w(hi, lo)) } \
         fn shl(x: u128, n: u128) -> u128 { handle Fail[ArithOverflow] in { x << n } with { \
         return v => v, raise(e, k) => 5 } } \
         fn shr(x: i128, n: i64) -> i128 { handle Fail[ArithOverflow] in { x >> n } with { \
         return v => v, raise(e, k) => 6 } } \
         fn narrow(x: u8, n: u128) -> u8 { handle Fail[ArithOverflow] in { x << n } with { \
         return v => v, raise(e, k) => 7 } } \
         fn main() -> (u128, u128, u128, i128, i128, i128, u8, u8, u128, u128, u128, i128, i64, i64, u128) { \
         let min = s(9223372036854775808, 0); let big: u128 = 340282366920938463463374607431768211455; \
         (shl(1, 127), shl(1, 128), shl(w(0, 3), 100), shr(min, 127), shr(min, 128), shr(min, -1), \
         narrow(3, 7), narrow(3, 8), rotate_left(w(8, 1), 3), rotate_right(w(8, 1), big), \
         w(1, 3) <<% 130, min >>% 191, rotate_right(5, w(0, 1)), rotate_left(129, big), w(7, 7) >>% 64) }",
    ),
    (
        "wide_shifts_by_wide",
        "fn q(a: u64, n: u128) -> u64 { rotate_right(a, n) } \
         fn t(a: i32, n: u128) -> i32 { handle Fail[ArithOverflow] in { a >> n } with { \
         return v => v, raise(e, k) => 9 } } \
         fn main() -> (u64, u64, i32, i32, i32, u8) { let big: u128 = 340282366920938463463374607431768211455; \
         let n: u128 = 3; let x: u8 = 130; (q(1, 1), q(1, big), t(-64, 2), t(-64, 32), t(-64, big), x <<% n) }",
    ),
    (
        "wide_casts",
        "fn narrow(x: u128) -> u64 { handle Fail[ArithOverflow] in { narrow_u64(x) } with { \
         return v => v, raise(e, k) => 1 } } \
         fn snarrow(x: i128) -> i64 { handle Fail[ArithOverflow] in { narrow_i64(x) } with { \
         return v => v, raise(e, k) => 2 } } \
         fn main() -> (u128, i128, i128, u64, u64, i64, i64, u128, u128, i128, i128, i8, u128, u8, u64) { \
         let a: u64 = 18446744073709551615; let b: i64 = -5; \
         let max: u128 = 340282366920938463463374607431768211455; let m: i128 = -5; \
         (widen_u128(a), widen_i128(b), widen_i128(a), narrow(widen_u128(a)), narrow(max), snarrow(m), \
         snarrow(widen_i128(a)), wrapping_u128(b), wrapping_u128(m), wrapping_i128(max), widen_i128(b), \
         wrapping_i8(max), max as| u128, wrapping_u8(m), wrapping_u64(max)) }",
    ),
    (
        "wide_saturating_casts",
        "fn main() -> (u128, i128, u64, i64, u8, i128, u128, i8) { \
         let max: u128 = 340282366920938463463374607431768211455; let m: i128 = -5; \
         let big: i128 = 170141183460469231731687303715884105727; \
         let a: u64 = 18446744073709551615; \
         (m as| u128, max as| i128, max as| u64, big as| i64, m as| u8, a as| i128, big as| u128, big as| i8) }",
    ),
    (
        "wide_unary",
        "fn neg(x: i128) -> i128 { handle Fail[ArithOverflow] in { -x } with { \
         return v => v, raise(e, k) => 1 } } \
         fn uneg(x: u128) -> u128 { handle Fail[ArithOverflow] in { -x } with { \
         return v => v, raise(e, k) => 2 } } \
         fn main() -> (i128, i128, u128, u128, u128, i128, i128) { \
         let min = wrapping_i128((widen_u128(9223372036854775808) << 64)); \
         let top: u128 = 340282366920938463463374607431768211455; let zero: i128 = 0; \
         (neg(5), neg(min), uneg(0), uneg(1), ~top, ~min, ~zero) }",
    ),
    (
        "wide_patterns",
        "fn name(x: u128) -> i64 { match x { 0 => 1, 18446744073709551616 => 2, \
         340282366920938463463374607431768211455 => 3, 255 => 5, _ => 4 } } \
         fn sign(x: i128) -> i64 { match x { -170141183460469231731687303715884105728 => 1, 0 => 2, \
         -1 => 6, 170141183460469231731687303715884105727 => 7, _ => 3 } } \
         fn main() -> (i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64, i64) { \
         let big: u128 = 18446744073709551616; \
         (name(0), name(big), name(340282366920938463463374607431768211455), name(255), name(7), \
         sign(-170141183460469231731687303715884105728), sign(0), sign(-1), \
         sign(170141183460469231731687303715884105727), sign(9), name(big + 1), \
         match (1, big) { (1, 18446744073709551616) => 8, _ => 9 }) }",
    ),
    (
        "wide_aggregates",
        "enum E { A(u128), B(i128, bool) } \
         fn main() -> ((u128, i128), E, E, bool, bool, Option[u128]) { \
         let x = (340282366920938463463374607431768211455, -170141183460469231731687303715884105728); \
         let (p, q) = x; let y = (wrapping_add(p, 2), q); \
         (y, E::A(18446744073709551616), E::B(-1, true), x == x, x == y, \
         Option::Some(18446744073709551616)) }",
    ),
    (
        "wide_loop",
        "fn mix(h: u128, x: u128) -> u128 { wrapping_mul(h ^ x, 1099511628211) } \
         fn main() -> (u128, i128, u64) { let mut h: u128 = 14695981039346656037; \
         let mut acc: i128 = 0; let mut n: u64 = 0; \
         for i in 0..300 { let a: u128 = (wrapping_u128(i) << 70) | wrapping_u128(i); \
         let b: i128 = wrapping_i128(a) >> 3; h = mix(h, rotate_left(a, wrapping_u128(i))); \
         acc = wrapping_add(acc, b); if wrapping_i128(h) < acc { n = wrapping_add(n, 1); } } \
         (h, acc, n) }",
    ),
    (
        "wide_literals_big",
        "fn main() -> (u128, i128, i128, u128, u128, bool) { \
         let a = 18446744073709551616; let b: i128 = -9223372036854775809; \
         let c: i128 = 9223372036854775807; let d: u128 = 9223372036854775808; \
         (340282366920938463463374607431768211455, a, b, wrapping_add(widen_u128(18446744073709551615), 1), d, \
         c == 9223372036854775807) }",
    ),
    // `dyn` parameters: each call builds the callee's vtable from the
    // argument's type (`in` and `inout`), a callee forwards its own to another
    // `dyn` parameter, and a recursive one forwards to itself.
    (
        "dyn_parameters",
        "struct Circle { r: i64 } struct Rect { w: i64, h: i64 } \
         trait Shape { fn area(in self) -> i64; fn grow(inout self, by: i64); } \
         impl Shape for Circle { fn area(in self) -> i64 { wrapping_mul(wrapping_mul(self.r, self.r), 3) } \
         fn grow(inout self, by: i64) { self.r = wrapping_add(self.r, by); } } \
         impl Shape for Rect { fn area(in self) -> i64 { wrapping_mul(self.w, self.h) } \
         fn grow(inout self, by: i64) { self.w = wrapping_add(self.w, by); } } \
         impl Shape for i64 { fn area(in self) -> i64 { self } \
         fn grow(inout self, by: i64) { self = wrapping_add(self, by); } } \
         fn describe(in s: dyn Shape) -> i64 { wrapping_mul(s.area(), 10) } \
         fn pump(inout s: dyn Shape) { s.grow(1); } \
         fn both(inout s: dyn Shape) -> i64 { pump(inout s); describe(in s) } \
         fn deep(inout s: dyn Shape, n: i64) -> i64 { if n == 0 { s.area() } else { s.grow(2); deep(inout s, wrapping_sub(n, 1)) } } \
         fn main() -> (i64, i64, i64, i64, i64, i64) { let mut c = Circle { r: 2 }; let mut r = Rect { w: 3, h: 5 }; \
         let mut n: i64 = 7; (describe(in c), describe(in r), both(inout c), both(inout r), deep(inout n, 3), c.r) }",
    ),
    // A `sink dyn` parameter that is consumed, and a trait with arguments.
    (
        "dyn_sink_and_trait_arguments",
        "struct Note { tag: u64 } struct Plain { v: u64 } \
         trait Consume { fn size(in self) -> u64; fn finish(sink self) -> u64; } \
         impl Consume for Note { fn size(in self) -> u64 { self.tag } fn finish(sink self) -> u64 { wrapping_add(self.tag, 1000) } } \
         impl Consume for Plain { fn size(in self) -> u64 { self.v } fn finish(sink self) -> u64 { self.v } } \
         fn take(sink x: dyn Consume) -> u64 { x.finish() } \
         fn look(in x: dyn Consume) -> u64 { x.size() } \
         trait Scale[T] { fn scale(in self, k: T) -> T; } \
         impl Scale[i64] for Plain { fn scale(in self, k: i64) -> i64 { wrapping_mul(k, 2) } } \
         impl Scale[i64] for Note { fn scale(in self, k: i64) -> i64 { wrapping_add(k, 5) } } \
         fn apply(in s: dyn Scale[i64], k: i64) -> i64 { s.scale(k) } \
         fn main() -> (u64, u64, u64, i64, i64) { (take(sink Note { tag: 3 }), look(in Plain { v: 9 }), take(sink Plain { v: 4 }), \
         apply(in Plain { v: 1 }, 10), apply(in Note { tag: 0 }, 10)) }",
    ),
    (
        // A tiled sequence returned from `main` prints as `<TiledSeq[Cell] len=N>`.
        "tiled_result_display",
        r#"
tiled(8) copy struct Cell { hot v: u64, cold note: u64 }

fn main() -> (TiledSeq[Cell], u64) {
    let mut s: TiledSeq[Cell] = TiledSeq::new[Cell]();
    s.push(Cell { v: 1, note: 2 });
    s.push(Cell { v: 3, note: 4 });
    (s, 7)
}
"#,
    ),
    (
        // Tiled sequences (§12.5): rows pushed across several tiles, whole-row
        // `get`/`set`, and the `col_get`/`col_set` columns.
        "tiled_core_ops",
        r#"
copy struct Pair { a: u64, b: u64 }

tiled(8) copy struct Particle {
    hot mass: u64,
    hot tag: u32,
    hot active: bool,
    cold payload: Pair,
    cold epoch: u8,
}

fn push_range(inout s: TiledSeq[Particle], count: u64) {
    push_rec(inout s, 0, count);
}

fn push_rec(inout s: TiledSeq[Particle], i: u64, count: u64) {
    if i < count {
        s.push(Particle {
            mass: wrapping_add(i, 10),
            tag: 1,
            active: (i == 0 || i == 2 || i == 4),
            payload: Pair { a: wrapping_mul(i, 2), b: wrapping_add(wrapping_mul(i, 3), 1) },
            epoch: 7,
        });
        push_rec(inout s, wrapping_add(i, 1), count);
    } else {
        ()
    }
}

fn main() -> u64 {
    let mut s: TiledSeq[Particle] = TiledSeq::with_capacity[Particle](4);
    push_range(inout s, 20);
    s.col_set[@mass](17, 50);
    s.col_set[@payload](17, Pair { a: 3, b: 9 });
    let p = s.get(17);
    let mut_row = Particle {
        mass: wrapping_add(p.mass, wrapping_add(p.payload.a, p.payload.b)),
        tag: 2,
        active: false,
        payload: Pair { a: 1, b: 1 },
        epoch: 4,
    };
    s.set(0, mut_row);
    let r0 = s.get(0);
    let active17 = s.col_get[@active](17);
    let bonus: u64 = if active17 { 10 } else { 5 };
    wrapping_add(
        wrapping_add(s.len(), s.tile_count()),
        wrapping_add(r0.mass, wrapping_add(widen_u64(r0.epoch), wrapping_add(s.col_get[@mass](18), bonus))),
    )
}
"#,
    ),
    (
        // A region-bound tiled sequence charges its region for its rows.
        "tiled_with_region",
        r#"
copy struct Pair { a: u64, b: u64 }

tiled(8) copy struct Entry {
    hot key: u64,
    hot hits: u32,
    cold meta: Pair,
}

fn bump_key(inout s.{key}: TiledSeq[Entry, arena], idx: u64, delta: u64) eff [arena: Region] {
    let cur = s.col_get[@key](idx);
    s.col_set[@key](idx, wrapping_add(cur, delta));
}

fn read_hits(in s.{hits}: TiledSeq[Entry, arena], idx: u64) -> u64 eff [arena: Region] {
    wrapping_add(widen_u64(s.col_get[@hits](idx)), wrapping_add(s.len(), s.tile_count()))
}

fn main() -> u64 {
    region arena(4096) {
        let mut s: TiledSeq[Entry, arena] = TiledSeq::with_region[Entry](arena, 12);
        s.push(Entry { key: 10, hits: 3, meta: Pair { a: 100, b: 200 } });
        s.push(Entry { key: 20, hits: 4, meta: Pair { a: 300, b: 400 } });
        bump_key(inout s, 1, 7);
        wrapping_sub(
            wrapping_add(s.col_get[@key](1), wrapping_add(read_hits(in s, 0), s.col_get[@meta](1).a)),
            250
        )
    }
}
"#,
    ),
    (
        // A tiled struct that is not Copy: columns read and write, rows stay put.
        "tiled_non_copy_columns",
        r#"
affine struct Token { v: u64 }
tiled(8) affine struct Slot {
    hot id: u64,
    hot weight: u64,
    cold tok: Option[Token],
}

fn main() -> u64 {
    let mut s: TiledSeq[Slot] = TiledSeq::new[Slot]();
    s.push(Slot { id: 11, weight: 22, tok: Option::None });
    s.col_set[@weight](0, 33);
    wrapping_add(s.col_get[@id](0), s.col_get[@weight](0))
}
"#,
    ),
    (
        // `get` past the end fails the run with the tiled sequence's own text.
        "tiled_get_out_of_bounds",
        r#"
tiled(8) copy struct Cell { hot v: u64, cold note: u64 }

fn main() -> u64 {
    let mut s: TiledSeq[Cell] = TiledSeq::new[Cell]();
    s.push(Cell { v: 1, note: 2 });
    s.get(3).v
}
"#,
    ),
    (
        // `load_tile_vec` of full and partial tiles of integer, float and bool columns.
        "tiled_load_tile_vec",
        r#"
tiled(16) copy struct Bytes { hot bytes: u8, hot lows: u8, cold note: u64 }
tiled(8) copy struct Batch { hot vals: u32, hot weights: f64, hot signed: i64, cold tag: u64 }

fn fill_bytes(inout s: TiledSeq[Bytes], i: u64) {
    if i < 21 {
        s.push(Bytes { bytes: wrapping_u8(wrapping_add(i, 1)), lows: wrapping_u8(i % 3), note: i });
        fill_bytes(inout s, wrapping_add(i, 1));
    } else {
        ()
    }
}

fn fill(inout s: TiledSeq[Batch], i: u64) {
    if i < 11 {
        s.push(Batch {
            vals: wrapping_u32(wrapping_add(i, 1)),
            weights: 1.5,
            signed: wrapping_sub(0, wrapping_i64(i)),
            tag: i,
        });
        fill(inout s, wrapping_add(i, 1));
    } else {
        ()
    }
}

fn byte_sums(in s.{bytes, lows}: TiledSeq[Bytes], tile: u64) -> (u64, u64) eff [Isa[Baseline128]] {
    let v: Vec[u8, 16] = s.load_tile_vec[Baseline128, @bytes](tile);
    let f: Vec[u8, 16] = s.load_tile_vec[Baseline128, @lows](tile);
    (widen_u64(Vec::reduce_add(v)), widen_u64(Vec::reduce_add(f)))
}

fn vals_sum(in s.{vals}: TiledSeq[Batch], tile: u64) -> u64 eff [Isa[Avx2]] {
    let v: Vec[u32, 8] = s.load_tile_vec[Avx2, vals](tile);
    widen_u64(Vec::reduce_add(v))
}

fn wide_sums(in s.{weights, signed}: TiledSeq[Batch], tile: u64) -> (f64, i64) eff [Isa[Avx512]] {
    let w: Vec[f64, 8] = s.load_tile_vec[Avx512, weights](tile);
    let g: Vec[i64, 8] = s.load_tile_vec[Avx512, signed](tile);
    (Vec::reduce_add(w), Vec::reduce_add(g))
}

fn main() -> ((u64, u64), (u64, u64), u64, u64, (f64, i64), (f64, i64)) {
    let mut b: TiledSeq[Bytes] = TiledSeq::new[Bytes]();
    fill_bytes(inout b, 0);
    let mut s: TiledSeq[Batch] = TiledSeq::new[Batch]();
    fill(inout s, 0);
    let a0 = if Isa::supported[Baseline128]() { byte_sums(in b, 0) } else { (0, 0) };
    let a1 = if Isa::supported[Baseline128]() { byte_sums(in b, 1) } else { (0, 0) };
    let v0 = if Isa::supported[Avx2]() { vals_sum(in s, 0) } else { 0 };
    let v1 = if Isa::supported[Avx2]() { vals_sum(in s, 1) } else { 0 };
    let w0 = if Isa::supported[Avx512]() { wide_sums(in s, 0) } else { (0.0, 0) };
    let w1 = if Isa::supported[Avx512]() { wide_sums(in s, 1) } else { (0.0, 0) };
    (a0, a1, v0, v1, w0, w1)
}
"#,
    ),
    (
        // A tile index past the last tile fails with the tiled sequence's text.
        "tiled_load_tile_vec_out_of_bounds",
        r#"
tiled(16) copy struct Cell { hot v: u8, cold note: u64 }

fn load(in s.{v}: TiledSeq[Cell], tile: u64) -> u64 eff [Isa[Baseline128]] {
    let v: Vec[u8, 16] = s.load_tile_vec[Baseline128, v](tile);
    widen_u64(Vec::reduce_add(v))
}

fn main() -> u64 {
    let mut s: TiledSeq[Cell] = TiledSeq::new[Cell]();
    s.push(Cell { v: 1, note: 2 });
    if Isa::supported[Baseline128]() { load(in s, 1) } else { 0 }
}
"#,
    ),
    (
        "tiled_col_get_out_of_bounds",
        r#"
tiled(16) copy struct Cell { hot v: u64, cold note: u64 }

fn main() -> u64 {
    let s: TiledSeq[Cell] = TiledSeq::with_capacity[Cell](2);
    s.col_get[@v](0)
}
"#,
    ),
    (
        "tiled_set_out_of_bounds",
        r#"
tiled(8) copy struct Cell { hot v: u64, cold note: u64 }

fn main() -> u64 {
    let mut s: TiledSeq[Cell] = TiledSeq::new[Cell]();
    s.set(1, Cell { v: 1, note: 2 });
    s.len()
}
"#,
    ),
    (
        "tiled_col_set_out_of_bounds",
        r#"
tiled(8) copy struct Cell { hot v: u64, cold note: u64 }

fn main() -> u64 {
    let mut s: TiledSeq[Cell] = TiledSeq::new[Cell]();
    s.col_set[@v](0, 5);
    s.len()
}
"#,
    ),
    (
        // The region's bound ends the run when the rows no longer fit.
        "tiled_region_exhausted",
        r#"
copy struct Pair { a: u64, b: u64 }

tiled(8) copy struct Entry {
    hot key: u64,
    hot hits: u32,
    cold meta: Pair,
}

fn main() -> u64 {
    region arena(64) {
        let mut s: TiledSeq[Entry, arena] = TiledSeq::with_region[Entry](arena, 0);
        s.push(Entry { key: 1, hits: 1, meta: Pair { a: 1, b: 1 } });
        s.push(Entry { key: 2, hits: 2, meta: Pair { a: 2, b: 2 } });
        s.push(Entry { key: 3, hits: 3, meta: Pair { a: 3, b: 3 } });
        s.len()
    }
}
"#,
    ),
];

/// Whether the driver's `run` entry checks accept `main`
/// (`run_entry_*` in packages/vesper-driver-passes/src/lib.ves).
fn runnable(world: &World) -> bool {
    world.functions.get("main").is_some_and(runnable_signature)
}

/// The worlds of [`PROGRAMS`] that check and are runnable, by name.
fn programs() -> Vec<(String, World)> {
    let mut out = vec![];
    for (name, source) in PROGRAMS {
        let parsed = vesper::parser::parse(source);
        if !parsed.diagnostics.is_empty() {
            eprintln!("program {name} does not parse: {:?}", parsed.diagnostics);
            continue;
        }
        let checked = vesper::check::check(&parsed.module);
        if !checked.diagnostics.is_empty() {
            // A program the checker rejects says nothing about the
            // machine; report it so it gets fixed.
            eprintln!("program {name} does not check: {:?}", checked.diagnostics);
            continue;
        }
        if !runnable(&checked.world) {
            eprintln!("program {name}: main is not runnable");
            continue;
        }
        out.push((format!("program {name}"), checked.world));
    }
    out.extend(foreign_programs());
    out
}

/// Programs over the generated `Pinned[T]` of a `.vsys` import: it behaves as
/// a struct, but its `address` is refused (foreign memory), as `Runtime` does.
const FOREIGN_PROGRAMS: &[(&str, &str)] = &[
    (
        "generated_pinned_struct",
        "fn main() -> u64 { \
           let mut b = ChunkSeq::with_capacity[u8](16); b.resize(16, 3); \
           let p = Pinned { data: b }; \
           let Pinned { data } = p; data.len() }",
    ),
    (
        "generated_pinned_address",
        "fn main() -> u64 { \
           let mut b = ChunkSeq::with_capacity[u8](16); b.resize(16, 3); \
           let mut p = Pinned { data: b }; \
           let a = p.address(); \
           let Pinned { data } = p; wrapping_add(a, data.len()) }",
    ),
];

/// The worlds of [`FOREIGN_PROGRAMS`], checked against a `.vsys` import whose
/// function takes a pinned buffer (which makes the checker declare `Pinned`).
fn foreign_programs() -> Vec<(String, World)> {
    use vesper::ffi_lowering::{Handler, Imports, check_source};
    let zero = "0".repeat(64);
    let library = format!(
        "sys library PinAddr (\n    target = \"x86_64-unknown-linux-gnu\", abi = \"sysv64\",\n    link = \"static\", name = \"pinaddr\", artifact = \"blake3:{zero}\"\n) {{\n    fn check_addr(inout p: Pinned[u8], raw: u64) -> ForeignVal[u64];\n}}\n"
    );
    let mut imports = Imports::new();
    imports
        .add(&library, Handler::Direct)
        .expect("the PinAddr library");
    let mut out = vec![];
    for (name, source) in FOREIGN_PROGRAMS {
        match check_source(source, &imports) {
            Ok(foreign) if runnable(&foreign.checked.world) => {
                out.push((format!("program {name}"), foreign.checked.world));
            }
            Ok(_) => eprintln!("program {name}: main is not runnable"),
            Err(e) => eprintln!("program {name} does not check: {e}"),
        }
    }
    out
}

/// `f(name, world)` of every runnable corpus world, then of
/// [`programs`]. The corpus streams through: each world is dropped once
/// `f` returns, where keeping them all took 12.3 GiB, too much for a
/// Claude cloud session (#3050).
fn for_each_case(mut f: impl FnMut(&str, &World)) {
    if std::env::var_os(PROGRAMS_ONLY_ENV).is_none() {
        for_each_runnable_case(|c| {
            if runnable(&c.world) {
                f(&c.name, &c.world);
            }
        });
    }
    for (name, world) in programs() {
        f(&name, &world);
    }
}

/// The world of every case of [`for_each_case`], kept for the process:
/// for [`run_cost`], which runs them all repeatedly.
fn cases() -> &'static [&'static World] {
    static C: OnceLock<Vec<&'static World>> = OnceLock::new();
    C.get_or_init(|| {
        let mut out: Vec<&'static World> = if std::env::var_os(PROGRAMS_ONLY_ENV).is_some() {
            vec![]
        } else {
            corpus()
                .iter()
                .map(|c| &c.world)
                .filter(|w| runnable(w))
                .collect()
        };
        for (_, world) in programs() {
            out.push(Box::leak(Box::new(world)));
        }
        out
    })
}

fn rust_answer(world: &World, optimize: bool, fuel: u64) -> Answer {
    let mut runtime = vesper::runtime::Runtime::new(world);
    runtime.fuel = fuel;
    runtime.optimize = optimize;
    match runtime.run("main", vec![]) {
        Ok(v) => Answer::Value(v.to_string()),
        Err(e) => Answer::Error(e),
    }
}

fn vesper_answer(world: &World, optimize: bool, fuel: u64) -> Answer {
    let program = match program(world, optimize) {
        Ok(p) => p,
        Err(e) => return Answer::Error(e),
    };
    let Some(input) = run_input(world, &program, "main", fuel) else {
        return Answer::Declined("a type check-data cannot encode".into());
    };
    decode(&entry().words(&input))
}

// These programs must run even if the broader corpus allows a decline.
#[test]
fn region_payloads_match_rust() {
    for (name, source) in [
        ("slots", include_str!("regions/slots.ves")),
        ("cycle", include_str!("regions/cycle.ves")),
        ("unique", include_str!("regions/unique.ves")),
        ("storage", include_str!("regions/storage.ves")),
        ("partial", include_str!("regions/partial.ves")),
        ("first", include_str!("regions/first.ves")),
        ("nested", include_str!("regions/nested.ves")),
        ("captured", include_str!("regions/captured.ves")),
        ("generic_copy", include_str!("regions/generic_copy.ves")),
        ("explicit", include_str!("regions/explicit.ves")),
        ("growth", include_str!("regions/growth.ves")),
        ("consumed", include_str!("regions/consumed.ves")),
        ("nested_take", include_str!("regions/nested_take.ves")),
        ("reuse", include_str!("regions/reuse.ves")),
        ("wide", include_str!("regions/wide.ves")),
        ("churn", include_str!("regions/churn.ves")),
        ("weighted", include_str!("regions/weighted.ves")),
        ("repeated", include_str!("regions/repeated.ves")),
        ("balanced", include_str!("regions/balanced.ves")),
        ("loop_bound", include_str!("regions/loop_bound.ves")),
        ("identity", include_str!("regions/identity.ves")),
        (
            "lexical_evidence",
            include_str!("vesper/regions/lexical_evidence.ves"),
        ),
        (
            "closure_region_annotation",
            include_str!("vesper/regions/closure_region_annotation.ves"),
        ),
        ("stale_key", include_str!("regions/stale_key.ves")),
        ("stale_growth", include_str!("regions/stale_growth.ves")),
        ("stale_capture", include_str!("regions/stale_capture.ves")),
    ] {
        let parsed = vesper::parser::parse(source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{name}: {:?}",
            parsed.diagnostics
        );
        let checked = vesper::check::check(&parsed.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{name}: {:?}",
            checked.diagnostics
        );
        for &(optimize, fuel) in CONFIGS {
            assert_eq!(
                vesper_answer(&checked.world, optimize, fuel),
                rust_answer(&checked.world, optimize, fuel),
                "{name} (optimize {optimize}, fuel {fuel})"
            );
        }
    }
}

#[test]
fn run_matches_rust() {
    // Lowering and evaluation recurse through the same deep expressions
    // as the corpus loader. A debug build can exhaust libtest's stack.
    std::thread::Builder::new()
        .stack_size(LOAD_STACK_BYTES)
        .spawn(compare_runs)
        .expect("spawn evaluator differential")
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic));
}

fn compare_runs() {
    let mut ran = 0usize;
    let mut declined: BTreeMap<String, usize> = BTreeMap::new();
    // One full reason per kind, so the report names an example.
    let mut example: BTreeMap<String, String> = BTreeMap::new();
    let mut programs_ran = 0usize;
    let mut diffs = vec![];
    let mut cases = 0usize;
    for_each_case(|name, world| {
        cases += 1;
        let mut any = false;
        for &(optimize, fuel) in CONFIGS {
            let rust = quietly(|| {
                std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    rust_answer(world, optimize, fuel)
                }))
            });
            let Ok(rust) = rust else {
                continue;
            };
            match vesper_answer(world, optimize, fuel) {
                Answer::Declined(why) => {
                    if fuel == CONFIGS[0].1 && optimize {
                        // Group by the reason's kind, not its function.
                        let kind = why.split(" in ").next().unwrap_or(&why);
                        let kind = kind.split(" of ").next().unwrap_or(kind);
                        *declined.entry(kind.to_string()).or_default() += 1;
                        example
                            .entry(kind.to_string())
                            .or_insert_with(|| format!("{}: {why}", name));
                    }
                }
                ours => {
                    ran += 1;
                    any = true;
                    if ours != rust {
                        diffs.push(format!(
                            "{} (optimize {optimize}, fuel {fuel}):\n  rust:   {rust:?}\n  vesper: {ours:?}",
                            name
                        ));
                    }
                }
            }
        }
        if any {
            programs_ran += 1;
        }
    });
    eprintln!(
        "run: {programs_ran} of {cases} programs ran in Vesper ({ran} runs), {} differences",
        diffs.len()
    );
    let mut reasons: Vec<_> = declined.into_iter().collect();
    reasons.sort_by_key(|r| std::cmp::Reverse(r.1));
    for (why, n) in reasons {
        eprintln!("  declined {n}: {why} (e.g. {})", example[&why]);
    }
    for d in diffs.iter().take(20) {
        eprintln!("{d}");
    }
    println!(
        "flip-gate differential differences={} cases={ran}",
        diffs.len()
    );
    assert!(diffs.is_empty(), "{} differences", diffs.len());
    assert!(programs_ran > 0, "no program ran in Vesper");
}

#[test]
#[ignore]
fn run_cost() {
    if !speed() {
        return;
    }
    let mut ours = vec![];
    for &world in cases() {
        if matches!(
            vesper_answer(world, true, CONFIGS[0].1),
            Answer::Declined(_)
        ) {
            continue;
        }
        ours.push(world);
    }
    let mut rust = || {
        time(|| {
            for &w in &ours {
                std::hint::black_box(rust_answer(w, true, CONFIGS[0].1));
            }
        })
    };
    let mut vesper = || {
        time(|| {
            for &w in &ours {
                std::hint::black_box(vesper_answer(w, true, CONFIGS[0].1));
            }
        })
    };
    if flip_gate::on() {
        flip_gate::pairs(GATE_WORKLOAD, &mut rust, &mut vesper);
        return;
    }
    let label = format!("run over {} programs", ours.len());
    let (_, _, hi) = abba_ci(&label, 15, &mut rust, &mut vesper);
    assert!(hi <= 1.5, "the 95% CI upper bound {hi:.3}x is above 1.50x");
}
