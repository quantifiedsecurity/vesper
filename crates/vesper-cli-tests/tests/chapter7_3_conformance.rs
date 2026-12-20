//! Chapter 7.3 end-to-end compiler conformance tests (§7.3 Coherence, Scoped
//! Named Models, Type-Branded Collections `[T-ModelBrand]`, Existential
//! Polymorphism, and Lean 4 Class/Instance Extraction).

#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;
use std::fs;

const DIAG_TYPE_MISMATCH: &str = "E0200";
const DIAG_COHERENCE: &str = "E0605";
const NEEDLE_ORPHAN: &str = "PACT0101";
const NEEDLE_OVERLAP: &str = "PACT0102";
const EXPECTED_42: &str = "42";
const WASM_TARGET: &str = "wasm32-wasip2";

const MODEL_BRAND_PROGRAM: &str = r#"pub struct MiniTree[K, V, M = Canonical[Ord, K]] {
    key: K,
    val: V,
}

pub model ReverseOrd: Ord for u64 {
    fn cmp(in self, in other: u64) -> Ordering {
        other.cmp(self)
    }
}

fn read_canonical(in t: MiniTree[u64, u64, Canonical[Ord, u64]]) -> u64 {
    t.val
}

fn read_defaulted(in t: MiniTree[u64, u64]) -> u64 {
    read_canonical(in t)
}

fn read_reverse(in t: MiniTree[u64, u64, ReverseOrd]) -> u64 {
    t.val
}

fn compare_with_ord[T: Ord](in a: T, in b: T) -> bool {
    a.cmp(in b) == Ordering::Less
}

fn main() -> u64 {
    let canon: MiniTree[u64, u64] = MiniTree { key: 1, val: 20 };
    let rev: MiniTree[u64, u64, ReverseOrd] = MiniTree { key: 1, val: 21 };
    let asc = compare_with_ord(in 1, in 2);
    let desc = {
        use model ReverseOrd;
        compare_with_ord(in 2, in 1)
    };
    let bonus = if asc && desc { 1 } else { 0 };
    read_defaulted(in canon) +% read_reverse(in rev) +% bonus
}
"#;

const EXISTENTIAL_POLYMORPHISM_PROGRAM: &str = r#"pub trait Accumulator {
    fn peek(in self) -> u64;
    fn add(inout self, delta: u64);
    fn finish(sink self) -> u64;
}

copy struct Counter {
    value: u64,
}

impl Accumulator for Counter {
    fn peek(in self) -> u64 {
        self.value
    }

    fn add(inout self, delta: u64) {
        self.value = self.value +% delta;
    }

    fn finish(sink self) -> u64 {
        self.value
    }
}

fn read_borrowed(in acc: dyn Accumulator) -> u64 {
    acc.peek()
}

fn bump_borrowed(inout acc: dyn Accumulator, delta: u64) {
    acc.add(delta);
}

fn consume_borrowed(sink acc: dyn Accumulator) -> u64 {
    acc.finish()
}

fn consume_boxed(sink boxed: Box[dyn Accumulator]) -> u64 {
    let inner = Box::into_inner(sink boxed);
    inner.finish()
}

fn apply_fn(in f: dyn Fn(u64) -> u64, x: u64) -> u64 {
    f(x)
}

fn main() -> u64 {
    let mut c = Counter { value: 10 };
    bump_borrowed(inout c, 5);
    let seen = read_borrowed(in c);
    let from_sink = consume_borrowed(sink c);
    let boxed: Box[dyn Accumulator] = Box::new(Counter { value: 7 });
    let from_box = consume_boxed(sink boxed);
    let base: u64 = 5;
    let via_fn = apply_fn(|v: u64| v +% base, 0);
    seen +% from_sink +% from_box +% via_fn
}
"#;

#[test]
fn tier1_model_brand_equivalence_and_scoped_use_model_runs() {
    assert_accepted("ch7_3_model_brand", MODEL_BRAND_PROGRAM);
    assert_run_prints("ch7_3_model_brand_run", MODEL_BRAND_PROGRAM, EXPECTED_42);
}

#[test]
fn tier1_second_class_dyn_boxed_dyn_and_dyn_fn_runs() {
    assert_accepted("ch7_3_existentials", EXISTENTIAL_POLYMORPHISM_PROGRAM);
    assert_run_prints(
        "ch7_3_existentials_run",
        EXISTENTIAL_POLYMORPHISM_PROGRAM,
        EXPECTED_42,
    );
}

#[test]
fn tier2_brand_mismatch_and_coherence_violations_are_rejected() {
    assert_rejected(
        "ch7_3_brand_mismatch",
        r#"pub struct MiniTree[K, V, M = Canonical[Ord, K]] {
    key: K,
    val: V,
}

pub model ReverseOrd: Ord for u64 {
    fn cmp(in self, in other: u64) -> Ordering {
        other.cmp(self)
    }
}

fn takes_canonical(in t: MiniTree[u64, u64]) -> u64 {
    t.val
}

fn main() -> u64 {
    let rev: MiniTree[u64, u64, ReverseOrd] = MiniTree { key: 1, val: 2 };
    takes_canonical(in rev)
}
"#,
        DIAG_TYPE_MISMATCH,
        "",
    );

    assert_rejected(
        "ch7_3_canonical_overlap",
        r#"pub trait Tag {
    fn tag(in self) -> u64;
}

copy struct BoxedVal[T] {
    inner: T,
}

impl[T] Tag for BoxedVal[T] {
    fn tag(in self) -> u64 { 1 }
}

impl Tag for BoxedVal[u64] {
    fn tag(in self) -> u64 { 2 }
}

fn main() -> u64 { 0 }
"#,
        DIAG_COHERENCE,
        NEEDLE_OVERLAP,
    );
}

#[test]
fn tier2_multipackage_covered_first_orphan_rule_rejects_impl_and_allows_model() {
    let scratch = Scratch::new("ch7_3_orphan");
    let up_a = scratch.0.join("pkg_trait");
    let up_b = scratch.0.join("pkg_type");
    let orphan_pkg = scratch.0.join("pkg_orphan");
    let model_pkg = scratch.0.join("pkg_model");
    for d in [&up_a, &up_b, &orphan_pkg, &model_pkg] {
        fs::create_dir_all(d.join("src")).unwrap();
    }
    fs::write(
        up_a.join("Loom.toml"),
        "[package]\nname = \"@test/pkg-trait\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        up_a.join("src/lib.ves"),
        "pub trait ForeignMetric {\n    fn score(in self) -> u64;\n}\n",
    )
    .unwrap();

    fs::write(
        up_b.join("Loom.toml"),
        "[package]\nname = \"@test/pkg-type\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    fs::write(
        up_b.join("src/lib.ves"),
        "pub copy struct ForeignPoint {\n    pub x: u64,\n}\n",
    )
    .unwrap();

    let downstream_deps = "[dependencies]\n\"@test/pkg-trait\" = { version = \"^0.1\", path = \"../pkg_trait\" }\n\"@test/pkg-type\" = { version = \"^0.1\", path = \"../pkg_type\" }\n";

    fs::write(
        orphan_pkg.join("Loom.toml"),
        format!(
            "[package]\nname = \"@test/pkg-orphan\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n{downstream_deps}"
        ),
    )
    .unwrap();
    fs::write(
        orphan_pkg.join("src/lib.ves"),
        "use @test/pkg-trait::{ForeignMetric};\nuse @test/pkg-type::{ForeignPoint};\n\nimpl ForeignMetric for ForeignPoint {\n    fn score(in self) -> u64 { self.x }\n}\n\nfn main() -> u64 { 0 }\n",
    )
    .unwrap();

    let orphan_out = support::vesper()
        .arg("build")
        .arg(&orphan_pkg)
        .arg("--target")
        .arg(WASM_TARGET)
        .arg("-o")
        .arg(scratch.0.join("orphan.wasm"))
        .output()
        .unwrap();
    let orphan_diag = format!(
        "{}{}",
        String::from_utf8_lossy(&orphan_out.stdout),
        String::from_utf8_lossy(&orphan_out.stderr)
    );
    assert!(
        !orphan_out.status.success()
            && orphan_diag.contains(DIAG_COHERENCE)
            && orphan_diag.contains(NEEDLE_ORPHAN),
        "expected E0605 / PACT0101 on orphan canonical impl, got:\n{orphan_diag}"
    );

    fs::write(
        model_pkg.join("Loom.toml"),
        format!(
            "[package]\nname = \"@test/pkg-model\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n{downstream_deps}"
        ),
    )
    .unwrap();
    fs::write(
        model_pkg.join("src/lib.ves"),
        "use @test/pkg-trait::{ForeignMetric};\nuse @test/pkg-type::{ForeignPoint};\n\npub model LocalPointMetric: ForeignMetric for ForeignPoint {\n    fn score(in self) -> u64 { self.x }\n}\n\nfn eval_metric[T: ForeignMetric](in v: T) -> u64 {\n    v.score()\n}\n\nfn main() -> u64 {\n    use model LocalPointMetric;\n    eval_metric(in ForeignPoint { x: 42 })\n}\n",
    )
    .unwrap();

    let model_out = support::vesper()
        .arg("run")
        .arg(&model_pkg)
        .output()
        .unwrap();
    assert!(
        model_out.status.success(),
        "named model in downstream package failed:\n{}",
        String::from_utf8_lossy(&model_out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&model_out.stdout).trim(),
        EXPECTED_42
    );
}

#[test]
fn tier3_chapter7_3_wasm_builds_succeed() {
    assert_build_ok("ch7_3_model_brand_wasm", MODEL_BRAND_PROGRAM, WASM_TARGET);
    assert_build_ok(
        "ch7_3_existentials_wasm",
        EXISTENTIAL_POLYMORPHISM_PROGRAM,
        WASM_TARGET,
    );
    assert_build_ok(
        "ch7_3_static_trait_fn_wasm",
        STATIC_TRAIT_FN_PROGRAM,
        WASM_TARGET,
    );
}

const STATIC_TRAIT_FN_PROGRAM: &str = r#"pub trait WireCodec {
    type Wire: mod copy;
    fn encode(in self) -> Self::Wire;
    fn decode(w: Self::Wire) -> Self;
    fn magic() -> u64;
}

copy struct Uuid {
    bits: u64,
}

impl WireCodec for Uuid {
    type Wire = u64;
    fn encode(in self) -> u64 { self.bits }
    fn decode(w: u64) -> Self { Uuid { bits: w +% Self::magic() } }
    fn magic() -> u64 { 3 }
}

pub model BigEndianUuidCodec: WireCodec for Uuid {
    type Wire = u64;
    fn encode(in self) -> u64 { self.bits }
    fn decode(w: u64) -> Self { Uuid { bits: w +% Self::magic() } }
    fn magic() -> u64 { 8 }
}

fn round_trip[T: WireCodec](in x: T) -> T {
    let _ = T::magic();
    T::decode(x.encode())
}

fn main() -> u64 {
    let a = Uuid::decode(1);
    let b = {
        use model BigEndianUuidCodec;
        Uuid::decode(2)
    };
    let c = BigEndianUuidCodec::decode(1);
    let d = round_trip(in Uuid { bits: 2 });
    let e = WireCodec::decode[Uuid](3);
    let f: Uuid = WireCodec::decode(5);
    a.bits +% b.bits +% c.bits +% d.bits +% e.bits +% f.bits
}
"#;

#[test]
fn tier1_receiverless_static_trait_functions_run() {
    assert_accepted("ch7_3_static_trait_fns", STATIC_TRAIT_FN_PROGRAM);
    assert_run_prints(
        "ch7_3_static_trait_fns_run",
        STATIC_TRAIT_FN_PROGRAM,
        EXPECTED_42,
    );
}

#[test]
fn tier2_static_trait_function_diagnostics_are_enforced() {
    assert_rejected(
        "ch7_3_static_self_mismatch",
        r#"pub trait Zero {
    fn zero() -> Self;
}
copy struct S { x: u64 }
impl Zero for S {
    fn zero(in self) -> S { self }
}
fn main() -> u64 { 0 }
"#,
        "E0602",
        "",
    );

    assert_rejected(
        "ch7_3_static_unconstrained_self",
        r#"pub trait Tag {
    fn tag() -> u64;
}
copy struct S { x: u64 }
impl Tag for S {
    fn tag() -> u64 { 1 }
}
fn main() -> u64 { Tag::tag() }
"#,
        "E0607",
        "",
    );

    assert_rejected(
        "ch7_3_static_dot_call",
        r#"pub trait WireCodec {
    fn decode(w: u64) -> Self;
}
copy struct Uuid { bits: u64 }
impl WireCodec for Uuid {
    fn decode(w: u64) -> Self { Uuid { bits: w } }
}
fn main() -> u64 {
    let u = Uuid { bits: 1 };
    let v = u.decode(2);
    v.bits
}
"#,
        "E0608",
        "",
    );

    assert_rejected(
        "ch7_3_static_dyn_object_safety",
        r#"pub trait WireCodec {
    fn encode(in self) -> u64;
    fn decode(w: u64) -> Self;
}
fn bad(in x: dyn WireCodec) -> u64 { 0 }
fn main() -> u64 { 0 }
"#,
        "E0630",
        "",
    );
}
