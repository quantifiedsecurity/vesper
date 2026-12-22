//! `vesper test` (packages/vesper-cli, whose `@vesper/test-engine` runs the
//! unit tests of a standalone file on the Vesper evaluator) against the
//! answers of the reference compiler (the Rust compiler at the
//! `rust-compiler-final` tag), recorded in
//! crates/vesper-stage2-gate/goldens/cli_test_engine/.
//!
//! Stage B builds `@vesper/cli` into a component that runs in process under
//! Wasmtime, as in `cli_front.rs`. Each case runs with the same arguments in
//! a scratch directory. An answer that says `vesper test` is not in `vesper`
//! yet is a decline; every other answer must equal the recorded one byte for
//! byte: exit status, stdout and stderr. One exception applies to the
//! recorded answers: `vesper` has no JIT, so it reports every test on the
//! `evaluator` engine with no `fallback_reason`; the recorded answers have
//! the reference compiler's `jit` engine and its fallback reasons rewritten
//! the same way ([`without_jit`]).
//!
//! To re-record from the reference compiler, run
//! `record_cli_test_engine_goldens` with `VESPER_GOLDEN_RECORD=<its vesper>`
//! and `VESPER_GOLDEN_PROVENANCE`; to accept a deliberate change of the
//! answers, run the main test with `VESPER_GOLDEN_BLESS=1`
//! (tests/support/goldens.rs).
//!
//! The cases are the sources of [`SOURCES`] with their options, every
//! standalone source of tests/vesper, and the usage and error cases of the
//! option layer.
#[path = "support/goldens.rs"]
mod goldens;
mod support;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use support::cli::Answer;
use support::*;

/// The suite and the family of its answers file.
const GOLDEN_SUITE: &str = "cli_test_engine";
const GOLDEN_FAMILY: &str = "test";
/// Runs only the cases whose label contains this text (development).
const ONLY_ENV: &str = "VESPER_TEST_ENGINE_ONLY";
/// The Anvil package, whose tests all run under the engine.
const ANVIL_PACKAGE: &str = "packages/vesper-anvil";
/// The `VESPER_TEST_ENGINE_ONLY` value that runs just that case.
const ANVIL_PACKAGE_SELECTOR: &str = "anvil_package";
const ANVIL_PACKAGE_SUMMARY: &str = "tests: 27 passed, 0 failed (0 file error(s))\n";
const ANVIL_PACKAGE_FUEL: u64 = 400_000_000_000;
/// Prints the answers of `vesper` without comparing them (development).
const SHOW_ENV: &str = "VESPER_TEST_ENGINE_SHOW";
/// The rest of the engine refusal after `vesper test`.
const TEST_REFUSED: &str = "vesper: `vesper test` is not available in the Rust-free vesper yet: its engine is still the Rust compiler's (#1996)\n";
/// The directory of the Vesper test suite, relative to the repository.
const SUITE_ROOT: &str = "tests/vesper";
/// Exercise both the built-in capability and an ordinary user effect named Region.
const REQUIRED_REGION_TESTS: &[&str] = &[
    "tests/vesper/regions/allocation_needs_row.ves",
    "tests/vesper/regions/own_region_effect.ves",
];
/// Cases whose answers are shown when they differ.
const MAX_SHOWN: usize = 8;
/// The fewest answered (not declined) cases the gate accepts: the
/// slice-1 sources under their options.
const MIN_ANSWERED: usize = 20;
/// The engine the reference compiler reports for a test its JIT runs, and the
/// one `vesper` reports for every test.
const JIT_ENGINE: &str = "jit";
const EVALUATOR_ENGINE: &str = "evaluator";
const FALLBACK_KEY: &str = ",\"fallback_reason\":\"";

/// Properties over `Arbitrary` values and a `ChoiceTape` (manuscript §22.2),
/// which the reference compiler does not have: each source with the arguments
/// after `vesper test`, the files it is written to, and the exit status, stdout
/// and stderr of `vesper test`. A failing property reports its shrunk
/// counterexample.
const ARBITRARY_CASES: &[ArbitraryCase] = &[
    ArbitraryCase {
        target: "arbitrary_properties.ves",
        files: &[(
            "arbitrary_properties.ves",
            r#"@derive(Arbitrary)
struct Order {
    qty: u8,
    note: String,
    tags: (i64, Option[bool]),
}

@derive(Arbitrary)
struct Batch {
    orders: ChunkSeq[Order],
}

@derive(Arbitrary)
enum Shape {
    Dot,
    Line(u64),
    Named { width: u16 },
}

test {
    @test
    fn small_total(in b: Batch) -> bool {
        let mut total: u64 = 0;
        for i in 0..b.orders.len() {
            total = total +% match b.orders.try_get(i) {
                Option::Some(o) => widen_u64(o.qty),
                Option::None => 0,
            };
        }
        total < 300
    }

    @test
    fn short_line(s: Shape) -> bool {
        match s {
            Shape::Dot => true,
            Shape::Line(n) => n < 50,
            Shape::Named { width } => width < 50,
        }
    }

    @test
    fn ordered(in xs: ChunkSeq[u64]) -> Result[bool, u64] {
        for i in 1..xs.len() {
            if xs.try_get(i -% 1).unwrap_or(0) > xs.try_get(i).unwrap_or(0) {
                return Result::Err(i);
            }
        }
        Result::Ok(true)
    }

    @test
    fn signed(x: i64, o: Option[i32]) -> bool {
        match o {
            Option::Some(v) => x > -100 || v == 0,
            Option::None => true,
        }
    }

    @fuzz_prop(cases = 20)
    fn drawn() -> bool eff [FuzzSource] {
        let n = FuzzSource::draw_u64_bounded(100);
        FuzzSource::assume_guard(n > 3);
        n > 3 && n < 101 && FuzzSource::draw_schedule(5) < 6
    }
}
"#,
        )],
        stdout: "arbitrary_properties.ves:21:5: FAIL small_total (property 'small_total' returned false; counterexample=(Batch { orders: [Order { note: \"\", qty: 210, tags: (0, None) }, Order { note: \"\", qty: 90, tags: (0, None) }] })) [crucible]\n  replay capsule: target/anvil/small_total.vchrono\narbitrary_properties.ves:33:5: FAIL short_line (property 'short_line' returned false; counterexample=(Line(50))) [crucible]\n  replay capsule: target/anvil/short_line.vchrono\narbitrary_properties.ves:42:5: FAIL ordered (property 'ordered' returned Err(1); counterexample=([1, 0])) [crucible]\n  replay capsule: target/anvil/ordered.vchrono\narbitrary_properties.ves:52:5: FAIL signed (property 'signed' returned false; counterexample=(-100, Some(-1))) [crucible]\n  replay capsule: target/anvil/signed.vchrono\narbitrary_properties.ves:60:5: PASS drawn (ok (20 case(s))) [crucible]\ntests: 1 passed, 4 failed (0 file error(s))\n",
        stderr: "vesper: 4 test(s) failed (0 file error(s))\n",
    },
    ArbitraryCase {
        target: "arbitrary_package",
        files: &[
            (
                "arbitrary_package/Loom.toml",
                r#"[package]
name = "@probe/arbitrary-package"
version = "0.1.0"
edition = "2026"
license = "MIT"
capability_ceiling = ["Fail"]
"#,
            ),
            (
                "arbitrary_package/src/lib.ves",
                r#"@derive(Arbitrary)
pub enum Shape {
    Dot,
    Line(u64),
}

pub fn length(in s: Shape) -> u64 {
    match s {
        Shape::Dot => 0,
        Shape::Line(n) => n,
    }
}

test {
    @test
    fn short(in s: Shape) -> bool {
        length(in s) < 70
    }

    @test
    fn known() -> bool {
        length(Shape::Line(3)) == 3
    }
}
"#,
            ),
        ],
        stdout: "src/lib.ves:15:5: FAIL short (property 'short' returned false; counterexample=(Line(70))) [crucible]\n  replay capsule: arbitrary_package/target/anvil/src_lib_ves__short.vchrono\nsrc/lib.ves:20:5: PASS known (ok) [evaluator]\ntests: 1 passed, 1 failed (0 file error(s))\n",
        stderr: "vesper: 1 test(s) failed (0 file error(s))\n",
    },
    // A legacy `test_*` property, a parameter only a derived type mentions, a
    // failure that takes no choices, an explicitly borrowed scalar, and a
    // returned `Err` without a draw.
    ArbitraryCase {
        target: "arbitrary_edges.ves",
        files: &[(
            "arbitrary_edges.ves",
            r#"@derive(Arbitrary)
struct Marker[T] {
    flag: bool,
}

struct Opaque {
    value: u64,
}

@derive(Arbitrary)
struct Tagged {
    marker: Marker[Opaque],
}

fn test_draws() -> bool eff [FuzzSource] {
    false
}

test {
    @test
    fn marked(in t: Tagged) -> bool {
        !t.marker.flag
    }

    @test(cases = 1)
    fn fails() -> bool {
        false
    }

    @test_case(0)
    fn borrowed(in x: u64) -> bool {
        x == x
    }

    @fuzz_prop
    fn rejects() -> Result[bool, u64] {
        Result::Err(1)
    }
}
"#,
        )],
        stdout: "arbitrary_edges.ves:15:1: FAIL test_draws (property 'test_draws' returned false; choices=[]) [crucible]\n  replay capsule: target/anvil/test_draws.vchrono\narbitrary_edges.ves:20:5: FAIL marked (property 'marked' returned false; counterexample=(Tagged { marker: Marker { flag: true } })) [crucible]\n  replay capsule: target/anvil/marked.vchrono\narbitrary_edges.ves:25:5: FAIL fails (property 'fails' returned false; counterexample=()) [crucible]\n  pin regression: @test_case()\n  replay capsule: target/anvil/fails.vchrono\narbitrary_edges.ves:30:5: PASS borrowed (ok (64 case(s))) [crucible]\narbitrary_edges.ves:35:5: FAIL rejects (property 'rejects' returned Err(1); counterexample=()) [crucible]\n  pin regression: @test_case()\n  replay capsule: target/anvil/rejects.vchrono\ntests: 1 passed, 4 failed (0 file error(s))\n",
        stderr: "vesper: 4 test(s) failed (0 file error(s))\n",
    },
    // A tape longer than the recorder's default payload still leaves a capsule.
    ArbitraryCase {
        target: "arbitrary_wide.ves",
        files: &[(
            "arbitrary_wide.ves",
            r#"test {
    @test(cases = 1)
    fn wide() -> bool eff [FuzzSource] {
        let mut drawn: u64 = 0;
        while drawn < 130 {
            let _ = FuzzSource::draw_u64_bounded(0);
            drawn = drawn +% 1;
        }
        false
    }
}
"#,
        )],
        stdout: "arbitrary_wide.ves:2:5: FAIL wide (property 'wide' returned false; choices=[0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]) [crucible]\n  replay capsule: target/anvil/wide.vchrono\ntests: 0 passed, 1 failed (0 file error(s))\n",
        stderr: "vesper: 1 test(s) failed (0 file error(s))\n",
    },
    ArbitraryCase {
        target: "arbitrary_rejected.ves",
        files: &[(
            "arbitrary_rejected.ves",
            r#"struct Id {
    value: u64,
}

@derive(Arbitrary)
struct Order {
    id: Id,
}

test {
    @test
    fn always(o: Order) -> bool {
        true
    }
}
"#,
        )],
        stdout: "arbitrary_rejected.ves: FAIL: 1 semantic error(s); first: E0616 cannot derive Arbitrary for 'Order': field 'id' of type Id does not conform to Arbitrary (derive or write Arbitrary for it first)\ntests: 0 passed, 0 failed (1 file error(s))\n",
        stderr: "vesper: 0 test(s) failed (1 file error(s))\n",
    },
];
/// The `VESPER_TEST_ENGINE_ONLY` value that runs just [`ARBITRARY_CASES`].
const ARBITRARY_SELECTOR: &str = "arbitrary";
/// The exit status of each of [`ARBITRARY_CASES`]: one test or file fails.
const ARBITRARY_EXIT: u64 = 1;

struct ArbitraryCase {
    target: &'static str,
    files: &'static [(&'static str, &'static str)],
    stdout: &'static str,
    stderr: &'static str,
}

/// Sources whose answers are not the reference compiler's, which has the bug each
/// one covers (so they have no recorded answer): the source's name, its text
/// and the stdout `vesper test` prints for it (all tests pass).
const FIXED_SOURCES: &[(&str, &str, &str)] = &[
    // 128-bit parameters and results: the reference compiler's JIT panics on
    // them; `vesper` runs them on the evaluator.
    (
        "wide.ves",
        r#"
fn widen(x: i128) -> i128 {
    wrapping_add(x, x)
}

fn ident(x: u128) -> u128 {
    x
}

test {
    @test
    fn test_widen() -> bool {
        widen(21) == 42
    }

    @test
    fn test_ident() -> bool {
        ident(7) == 7
    }
}
"#,
        "wide.ves:11:5: PASS test_widen (ok) [evaluator]\nwide.ves:16:5: PASS test_ident (ok) [evaluator]\ntests: 2 passed, 0 failed (0 file error(s))\n",
    ),
    // The annotated local retains its unsigned kind at run time.
    (
        "tuple_local.ves",
        r#"fn pair() -> (u64, u64) {
    let a: u64 = 21;
    (a, 3)
}
test {
    @test
    fn returned_pair() -> bool {
        let p: (u64, u64) = (21, 3);
        pair() == (21, 3) && pair() == (21u64, 3u64) && pair() == p && pair() != (20, 3)
    }
}
"#,
        "tuple_local.ves:6:5: PASS returned_pair (ok) [evaluator]\ntests: 1 passed, 0 failed (0 file error(s))\n",
    ),
    // A tuple literal beside a typed tuple takes its element types: the
    // reference compiler compares `(u8, u8)` with `(i64, i64)` and says false.
    (
        "tuple_bytes.ves",
        r#"
fn pair(x: u8) -> (u8, u8) {
    (x, wrapping_add(x, 1))
}

fn wide(x: i64) -> (i64, i64) {
    (x, wrapping_add(x, 1))
}

test {
    @test
    fn test_pair() -> bool {
        pair(1) == (1, 2)
    }

    @test
    fn test_pair_differs() -> bool {
        pair(1) != (1, 3)
    }

    @test
    fn test_annotated() -> bool {
        let t: (u8, u8) = (1, 2);
        pair(1) == t
    }

    @test
    fn test_suffixed() -> bool {
        pair(1) == (1u8, 2u8)
    }

    @test
    fn test_destructured() -> bool {
        let (a, b) = pair(1);
        a == 1 && b == 2
    }

    @test
    fn test_left_literal() -> bool {
        (1, 2) == pair(1)
    }

    @test
    fn test_wide_tuple() -> bool {
        wide(1) == (1, 2)
    }
}
"#,
        "tuple_bytes.ves:11:5: PASS test_pair (ok) [evaluator]\ntuple_bytes.ves:16:5: PASS test_pair_differs (ok) [evaluator]\ntuple_bytes.ves:21:5: PASS test_annotated (ok) [evaluator]\ntuple_bytes.ves:27:5: PASS test_suffixed (ok) [evaluator]\ntuple_bytes.ves:32:5: PASS test_destructured (ok) [evaluator]\ntuple_bytes.ves:38:5: PASS test_left_literal (ok) [evaluator]\ntuple_bytes.ves:43:5: PASS test_wide_tuple (ok) [evaluator]\ntests: 7 passed, 0 failed (0 file error(s))\n",
    ),
    // A method whose receiver is lent through projections: the checker kept
    // no type for the receiver, so lowering called a field of it.
    (
        "projected_receiver.ves",
        r#"
struct Pair {
    left: u64,
    right: u64,
}

impl Pair {
    fn bump(inout self.{left}) {
        self.left = self.left +% 1;
    }

    fn total(in self.{left, right}) -> u64 {
        self.left +% self.right
    }

    fn bump_twice(inout self) {
        self.bump();
        self.bump();
    }
}

test {
    @test
    fn test_projected_receiver() -> bool {
        let mut p = Pair { left: 1, right: 10 };
        p.bump();
        p.bump_twice();
        p.total() == 14
    }
}
"#,
        "projected_receiver.ves:23:5: PASS test_projected_receiver (ok) [evaluator]\ntests: 1 passed, 0 failed (0 file error(s))\n",
    ),
];

/// A package-free source and its name.
const SOURCES: &[(&str, &str)] = &[
    (
        "suite.ves",
        r#"
copy enum Outcome {
    Ok(i64),
    Err(i64),
}

fn clamp_nonneg(x: i64, upper: i64) -> i64 {
    if x < 0 {
        0
    } else if x > upper {
        upper
    } else {
        x
    }
}

fn is_within_limit(x: i64, limit: i64) -> bool {
    x >= 0 && x <= limit
}

fn test_clamp_scalar_jit() -> bool {
    clamp_nonneg(-5, 10) == 0 && clamp_nonneg(25, 10) == 10 && clamp_nonneg(4, 10) == 4
}

fn test_limit_bounds() -> bool {
    is_within_limit(0, 5)
        && is_within_limit(5, 5)
        && !is_within_limit(-1, 5)
        && !is_within_limit(6, 5)
}

// @test regression: synthetic regression case
fn regression_outcome_ok() -> Outcome {
    Outcome::Ok(clamp_nonneg(7, 10))
}

fn test_unit_pass() {
    let _v = clamp_nonneg(3, 10);
}
"#,
    ),
    (
        "fails.ves",
        r#"
copy enum Outcome {
    Ok(i64),
    Err(i64),
}

fn test_false_fails() -> bool {
    1 == 2
}

fn test_err_fails() -> Outcome {
    Outcome::Err(99)
}

fn test_passing() -> bool {
    true
}
"#,
    ),
    (
        "number.ves",
        "fn test_value() -> i64 { wrapping_add(40, 2) }\n",
    ),
    (
        // Bounded generics: the module the checker typed after pass 2 runs.
        "bounded.ves",
        "trait Shape {\n    fn area(in self) -> i64;\n}\n\nstruct Sq {\n    s: i64,\n}\n\nstruct Rc {\n    w: i64,\n    h: i64,\n}\n\nimpl Shape for Sq {\n    fn area(in self) -> i64 {\n        wrapping_mul(self.s, self.s)\n    }\n}\n\nimpl Shape for Rc {\n    fn area(in self) -> i64 {\n        wrapping_mul(self.w, self.h)\n    }\n}\n\nfn total[T: Shape](in a: T, in b: T) -> i64 {\n    wrapping_add(a.area(), b.area())\n}\n\nfn main() -> i64 {\n    wrapping_add(total(in Sq { s: 2 }, in Sq { s: 3 }), total(in Rc { w: 2, h: 5 }, in Rc { w: 1, h: 1 }))\n}\n\ntest {\n    @test\n    fn test_bounded_total() -> bool {\n        main() == 24\n    }\n\n    @test\n    fn test_bounded_wrong() -> bool {\n        main() == 25\n    }\n}\n",
    ),
    (
        // A `Box` world runs on its unoptimized IR (the optimizer's `@fip`
        // facts come from the session).
        "boxed.ves",
        "struct N {\n    v: i64,\n}\n\nfn make(v: i64) -> Box[N] {\n    Box::new(N { v: v })\n}\n\nfn open(sink b: Box[N]) -> i64 {\n    match b {\n        Box(n) => n.v,\n    }\n}\n\nfn main() -> i64 {\n    wrapping_add(open(sink make(40)), open(sink make(2)))\n}\n\ntest {\n    @test\n    fn test_box_sum() -> bool {\n        main() == 42\n    }\n\n    @test\n    fn test_box_wrong() -> bool {\n        main() == 41\n    }\n}\n",
    ),
    (
        "block.ves",
        "fn main() -> i64 { 7 }\n\ntest {\n    @test\n    fn seven() -> bool {\n        main() == 7\n    }\n}\n",
    ),
    (
        "empty.ves",
        "fn helper(x: i64) -> i64 { wrapping_add(x, 1) }\n",
    ),
    (
        "syntax.ves",
        "fn test_ok() -> bool { true }\nfn broken( {\n",
    ),
    (
        "semantic.ves",
        "fn test_ok() -> bool { true }\nfn test_bad() -> bool { missing() }\n",
    ),
    (
        "generic.ves",
        "fn test_generic[T](in x: T) -> bool { true }\n",
    ),
    ("params.ves", "fn test_args(x: i64) -> bool { true }\n"),
    (
        "overflow.ves",
        "fn test_overflow() -> bool eff [Fail[ArithOverflow]] { 9223372036854775807 + 1 == 0 }\n",
    ),
    (
        "loop.ves",
        "fn test_spin() -> bool { loop { } }\nfn test_after() -> bool { true }\n",
    ),
];

/// The options each source runs under.
const OPTIONS: &[&[&str]] = &[
    &[],
    &["--json"],
    &["--filter", "pass"],
    &["--filter", "nonexistent"],
    &["--filter", "nonexistent", "--json"],
    &["--no-cache"],
    &["--fuel", "50000"],
    &["--fuel", "50000", "--json"],
];

/// Package fixtures: files written under the work directory, and the
/// source modules of them that are tested.
const PACKAGE_FILES: &[(&str, &str)] = &[
    (
        "pkg/Loom.toml",
        "[package]\nname = \"@gate/pkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ),
    (
        "pkg/src/lib.ves",
        "use self::util::{triple};\n\nfn double(n: i64) -> i64 {\n    wrapping_add(n, n)\n}\n\ntest {\n    @test\n    fn test_double() -> bool {\n        double(2) == 4\n    }\n\n    @test\n    fn test_broken() -> bool {\n        double(2) == 5\n    }\n\n    @test\n    fn test_uses_util() -> bool {\n        triple(1) == 3\n    }\n}\n",
    ),
    (
        "bad/Loom.toml",
        "[package]\nname = \"@gate/bad\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ),
    (
        "bad/src/lib.ves",
        "fn wrong() -> i64 {\n    true\n}\n\ntest {\n    @test\n    fn test_wrong() -> bool {\n        wrong() == 1\n    }\n}\n",
    ),
    (
        "pkg/src/util.ves",
        "pub fn triple(n: i64) -> i64 {\n    wrapping_add(n, wrapping_add(n, n))\n}\n\ntest {\n    @test\n    fn test_triple() -> bool {\n        triple(2) == 6\n    }\n}\n",
    ),
];
/// A package whose root and `util` modules hold `@case` rows beside plain
/// tests, and whose root imports `util` with a local sugar import.
const CASE_PACKAGE_FILES: &[(&str, &str)] = &[
    (
        "casepkg/Loom.toml",
        "[package]\nname = \"@gate/casepkg\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    ),
    (
        "casepkg/src/lib.ves",
        "use self::util::{triple};\n\nfn double(n: i64) -> i64 {\n    wrapping_add(n, n)\n}\n\ntest {\n    // @case two(2, 4)\n    // @case three(3, 6)\n    fn test_double(n: i64, want: i64) -> bool {\n        double(n) == want\n    }\n\n    @test\n    fn test_plain() -> bool {\n        triple(1) == 3\n    }\n}\n",
    ),
    (
        "casepkg/src/util.ves",
        "pub fn triple(n: i64) -> i64 {\n    wrapping_add(n, wrapping_add(n, n))\n}\n\ntest {\n    // @case one(1, 3)\n    // @case wrong(2, 7)\n    fn test_triple(n: i64, want: i64) -> bool {\n        triple(n) == want\n    }\n}\n",
    ),
];

const PACKAGE_TARGETS: &[&str] = &[
    "pkg/src/lib.ves",
    "pkg/src/util.ves",
    "bad/src/lib.ves",
    // Whole packages and their source directories.
    "pkg",
    "pkg/src",
    "bad",
];

/// Usage and error cases with no file or a missing one.
const OPTION_CASES: &[&[&str]] = &[
    &["test"],
    &["test", "missing.ves"],
    &["test", "missing.ves", "--json"],
    &["test", "--help"],
    &["test", "x.ves", "--bogus"],
    &["test", "x.ves", "--bogus", "--json"],
    &["test", "x.ves", "--filter"],
    &["test", "x.ves", "--fuel", "0"],
    &["test", "x.ves", "--max-mutants", "3"],
    &["test", "x.ves", "--no-opt"],
    &["test", "x.ves", "--engines", "all", "--mutate"],
];

fn reference(exe: &Path, args: &[String], cwd: &Path) -> Answer {
    let out = Command::new(exe)
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("run {}: {e}", exe.display()));
    Answer {
        code: out.status.code().map_or(u64::MAX, |c| c as u64),
        stdout: out.stdout,
        stderr: out.stderr,
    }
}

/// The reference's answer as `vesper` gives it: tests on the
/// `evaluator` engine, no fallback reasons.
fn without_jit(answer: Answer) -> Answer {
    let Ok(text) = String::from_utf8(answer.stdout.clone()) else {
        return answer;
    };
    let text = text
        .replace(
            &format!(" [{JIT_ENGINE}]\n"),
            &format!(" [{EVALUATOR_ENGINE}]\n"),
        )
        .replace(
            &format!("\"engine\":\"{JIT_ENGINE}\""),
            &format!("\"engine\":\"{EVALUATOR_ENGINE}\""),
        );
    let mut rest = text.as_str();
    let mut out = String::with_capacity(text.len());
    while let Some(at) = rest.find(FALLBACK_KEY) {
        out.push_str(&rest[..at]);
        let value = &rest[at + FALLBACK_KEY.len()..];
        // The reason is a JSON string: end at the first unescaped quote.
        let mut end = 0;
        let bytes = value.as_bytes();
        while end < bytes.len() && bytes[end] != b'"' {
            end += if bytes[end] == b'\\' { 2 } else { 1 };
        }
        rest = &value[(end + 1).min(value.len())..];
    }
    out.push_str(rest);
    Answer {
        stdout: out.into_bytes(),
        ..answer
    }
}

fn show(answer: &Answer) -> String {
    format!(
        "exit {}\n--- stdout\n{}--- stderr\n{}",
        answer.code,
        String::from_utf8_lossy(&answer.stdout),
        String::from_utf8_lossy(&answer.stderr)
    )
}

/// `vesper` declined `vesper test`.
fn is_decline(answer: &Answer) -> bool {
    answer.code == 1 && answer.stdout.is_empty() && answer.stderr == TEST_REFUSED.as_bytes()
}

#[test]
fn distinguishes_refusals_from_test_failures() {
    let answer = |stderr: &str| Answer {
        code: 1,
        stdout: Vec::new(),
        stderr: stderr.as_bytes().to_vec(),
    };
    assert!(is_decline(&answer(TEST_REFUSED)));
    assert!(!is_decline(&answer(
        "vesper: 1 test(s) failed (0 file error(s))\n"
    )));
}

#[test]
fn rewrites_the_jit_engine_like_the_rust_free_vesper() {
    let answer = Answer {
        code: 0,
        stdout: b"suite.ves:1:1: PASS a (ok) [jit]\n{\"engine\":\"jit\",\"fallback_reason\":\"a \\\"q\\\" b\",\"line\":1}\n".to_vec(),
        stderr: Vec::new(),
    };
    assert_eq!(
        String::from_utf8(without_jit(answer).stdout).unwrap(),
        "suite.ves:1:1: PASS a (ok) [evaluator]\n{\"engine\":\"evaluator\",\"line\":1}\n"
    );
}

/// Every standalone source under the suite root, relative to `repo`.
fn suite(repo: &Path) -> Vec<String> {
    let mut files = Vec::new();
    let mut dirs = vec![repo.join(SUITE_ROOT)];
    while let Some(dir) = dirs.pop() {
        for entry in std::fs::read_dir(&dir)
            .unwrap_or_else(|e| panic!("read {}: {e}", dir.display()))
            .map(|e| e.unwrap().path())
        {
            if entry.is_dir() {
                dirs.push(entry);
            } else if entry.extension().is_some_and(|x| x == "ves") {
                files.push(
                    entry
                        .strip_prefix(repo)
                        .unwrap()
                        .to_string_lossy()
                        .replace('\\', "/"),
                );
            }
        }
    }
    files.sort();
    files
}

/// Writes the sources and package files the cases name under `work`, and
/// lists the cases with the directory each runs in.
fn cases(repo: &Path, work: &Path) -> Vec<(PathBuf, Vec<String>)> {
    std::fs::create_dir_all(work).unwrap();
    for (name, source) in SOURCES {
        std::fs::write(work.join(name), source).unwrap();
    }
    for (name, text) in PACKAGE_FILES {
        let path = work.join(name);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let mut cases: Vec<(PathBuf, Vec<String>)> = Vec::new();
    let s = |v: &[&str]| -> Vec<String> { v.iter().map(|a| a.to_string()).collect() };
    for (name, _) in SOURCES {
        for options in OPTIONS {
            let mut args = s(&["test", name]);
            args.extend(options.iter().map(|a| a.to_string()));
            cases.push((work.to_path_buf(), args));
        }
    }
    for target in PACKAGE_TARGETS {
        for options in [&[][..], &["--json"][..], &["--filter", "triple"][..]] {
            let mut args = s(&["test", target]);
            args.extend(options.iter().map(|a| a.to_string()));
            cases.push((work.to_path_buf(), args));
        }
    }
    for source in suite(repo) {
        for options in [&["--no-cache"][..], &["--no-cache", "--json"][..]] {
            let mut args = s(&["test", &source]);
            args.extend(options.iter().map(|a| a.to_string()));
            cases.push((repo.to_path_buf(), args));
        }
    }
    for args in OPTION_CASES {
        cases.push((work.to_path_buf(), s(args)));
    }
    cases
}

/// The key of a case in the answers file.
fn label(args: &[String]) -> String {
    args.join(" ")
}

/// Estimated resident memory per concurrent `vesper test` worker (MiB).
const TEST_ENGINE_CASE_MIB: u64 = 1024;

#[test]
fn cli_test_engine_answers_as_recorded() {
    if std::env::var_os(goldens::RECORD_ENV).is_some() {
        eprintln!("skipped: recording");
        return;
    }
    with_large_stack(|| {
        let show_only = std::env::var_os(SHOW_ENV).is_some();
        let repo = repo();
        let dir = fresh("cli-test-engine");
        let (cli, _) = build_cli_compiler(&dir, false);

        let work = dir.join("work");
        let only = std::env::var(ONLY_ENV).ok();
        let mut goldens = goldens::Goldens::open(GOLDEN_SUITE, GOLDEN_FAMILY);
        let (mut answered, mut declined, mut mismatches) = (0usize, 0usize, 0usize);
        let mut shown = Vec::new();
        let mut by_label: BTreeMap<String, (usize, usize)> = BTreeMap::new();
        let selected: Vec<(PathBuf, Vec<String>, String)> = cases(&repo, &work)
            .into_iter()
            .filter_map(|(cwd, args)| {
                let lbl = label(&args);
                if only
                    .as_ref()
                    .is_some_and(|only| !lbl.contains(only.as_str()))
                {
                    None
                } else {
                    Some((cwd, args, lbl))
                }
            })
            .collect();
        let workers = gate_worker_count(TEST_ENGINE_CASE_MIB);
        let answers = run_parallel(&selected, workers, |_, (cwd, args, _)| {
            let mut argv = vec!["vesper".to_string()];
            argv.extend(args.iter().cloned());
            cli.prepared
                .answer(&argv, cwd)
                .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"))
        });
        for ((_, args, label), ours) in selected.into_iter().zip(answers) {
            let row = by_label.entry(label.clone()).or_default();
            if is_decline(&ours) {
                assert!(
                    !args
                        .iter()
                        .any(|arg| REQUIRED_REGION_TESTS.contains(&arg.as_str())),
                    "the test engine must answer {label}"
                );
                declined += 1;
                row.1 += 1;
                goldens.declined(&label);
                continue;
            }
            answered += 1;
            row.0 += 1;
            if show_only {
                eprintln!("vesper {label}\n{}", show(&ours));
                continue;
            }
            if let Some(report) = goldens.expect(&label, &ours) {
                mismatches += 1;
                if shown.len() < MAX_SHOWN {
                    shown.push(format!("vesper {report}\n=== ours\n{}", show(&ours)));
                }
            }
        }
        let fixed_selected: Vec<(&str, &str, &str)> = FIXED_SOURCES
            .iter()
            .copied()
            .filter(|(name, _, _)| {
                only.as_ref()
                    .is_none_or(|only| name.contains(only.as_str()))
            })
            .collect();
        for (name, source, _) in &fixed_selected {
            std::fs::write(work.join(name), source).unwrap();
        }
        let fixed_answers = run_parallel(&fixed_selected, workers, |_, (name, _, _)| {
            let argv = ["vesper", "test", *name].map(String::from).to_vec();
            cli.prepared
                .answer(&argv, &work)
                .unwrap_or_else(|e| panic!("vesper test {name} trapped: {e}"))
        });
        for ((name, _, stdout), ours) in fixed_selected.into_iter().zip(fixed_answers) {
            assert!(
                ours.code == 0 && ours.stdout == stdout.as_bytes() && ours.stderr.is_empty(),
                "vesper test {name} answered:\n{}\nexpected stdout:\n{stdout}",
                show(&ours)
            );
        }
        if only.is_none() || only.as_deref() == Some(ARBITRARY_SELECTOR) {
            for case in ARBITRARY_CASES {
                for (name, text) in case.files {
                    let path = work.join(name);
                    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                    std::fs::write(path, text).unwrap();
                }
                let argv = ["vesper", "test", case.target, "--no-cache"]
                    .map(String::from)
                    .to_vec();
                let ours = cli
                    .prepared
                    .answer(&argv, &work)
                    .unwrap_or_else(|e| panic!("vesper test {} trapped: {e}", case.target));
                assert!(
                    ours.code == ARBITRARY_EXIT
                        && ours.stdout == case.stdout.as_bytes()
                        && ours.stderr == case.stderr.as_bytes(),
                    "vesper test {} answered:\n{}\nexpected stdout:\n{}",
                    case.target,
                    show(&ours),
                    case.stdout
                );
            }
        }
        if only.is_none() || only.as_deref() == Some("budget_gate") {
            let budget_source = r#"
test {
    @test(max_stack = 1024, zero_alloc = true)
    fn gate_pass() -> bool {
        true
    }

    @test
    fn ct_gate() -> bool eff [ConstTime] {
        true
    }

    @test(max_cycles = 500)
    fn gate_fail() -> bool {
        false
    }
}
"#;
            std::fs::write(work.join("budget_gate.ves"), budget_source).unwrap();
            let text_argv = ["vesper", "test", "budget_gate.ves", "--no-cache"]
                .map(String::from)
                .to_vec();
            let text_ans = cli
                .prepared
                .answer(&text_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test budget_gate.ves trapped: {e}"));
            let expected_text = "budget_gate.ves:3:5: FAIL gate_pass (budget gate not enforced: this harness cannot yet check max_stack, zero_alloc (the unit run passed)) [evaluator]\nbudget_gate.ves:8:5: FAIL ct_gate (budget gate not enforced: this harness cannot yet check its budget (the unit run passed)) [evaluator]\nbudget_gate.ves:13:5: FAIL gate_fail (assertion failed: test returned false) [evaluator]\ntests: 0 passed, 3 failed (0 file error(s))\n";
            assert!(
                text_ans.code == 1
                    && text_ans.stdout == expected_text.as_bytes()
                    && text_ans.stderr == b"vesper: 3 test(s) failed (0 file error(s))\n",
                "vesper test budget_gate.ves answered:\n{}",
                show(&text_ans)
            );
            let json_argv = ["vesper", "test", "budget_gate.ves", "--no-cache", "--json"]
                .map(String::from)
                .to_vec();
            let json_ans = cli
                .prepared
                .answer(&json_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test budget_gate.ves --json trapped: {e}"));
            let expected_json = concat!(
                "{\"failed\":3,\"files\":[{\"file\":\"budget_gate.ves\",\"passed\":false,\"tests\":[",
                "{\"anvil_mode\":\"BudgetGate\",\"column\":5,\"engine\":\"evaluator\",\"line\":3,\"message\":\"budget gate not enforced: this harness cannot yet check max_stack, zero_alloc (the unit run passed)\",\"name\":\"gate_pass\",\"passed\":false,\"result\":\"true\"},",
                "{\"anvil_mode\":\"BudgetGate\",\"column\":5,\"engine\":\"evaluator\",\"line\":8,\"message\":\"budget gate not enforced: this harness cannot yet check its budget (the unit run passed)\",\"name\":\"ct_gate\",\"passed\":false,\"result\":\"true\"},",
                "{\"anvil_mode\":\"BudgetGate\",\"column\":5,\"engine\":\"evaluator\",\"line\":13,\"message\":\"assertion failed: test returned false\",\"name\":\"gate_fail\",\"passed\":false,\"result\":\"false\"}",
                "]}],\"mode\":\"unit\",\"passed\":false,\"total\":3}\n"
            );
            assert!(
                json_ans.code == 1
                    && json_ans.stdout == expected_json.as_bytes()
                    && json_ans.stderr == b"vesper: 3 test(s) failed (0 file error(s))\n",
                "vesper test budget_gate.ves --json answered:\n{}",
                show(&json_ans)
            );
        }
        if only.is_none() || only.as_deref() == Some("case_package") {
            for (name, text) in CASE_PACKAGE_FILES {
                let path = work.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, text).unwrap();
            }
            // A case's wrapper joins the module of its function, so the
            // program the tests run in holds it: in the root module and in
            // a module below it, whole package or one file.
            let expected_whole = concat!(
                "src/lib.ves:8:5: PASS test_double::two (ok) [evaluator]\n",
                "src/lib.ves:9:5: PASS test_double::three (ok) [evaluator]\n",
                "src/lib.ves:14:5: PASS test_plain (ok) [evaluator]\n",
                "src/util.ves:6:5: PASS test_triple::one (ok) [evaluator]\n",
                "src/util.ves:7:5: FAIL test_triple::wrong (assertion failed: test returned false) [evaluator]\n",
                "tests: 4 passed, 1 failed (0 file error(s))\n",
            );
            let expected_util = concat!(
                "src/util.ves:6:5: PASS test_triple::one (ok) [evaluator]\n",
                "src/util.ves:7:5: FAIL test_triple::wrong (assertion failed: test returned false) [evaluator]\n",
                "tests: 1 passed, 1 failed (0 file error(s))\n",
            );
            for (args, expected) in [
                (&["test", "casepkg", "--no-cache"][..], expected_whole),
                (
                    &["test", "casepkg/src/util.ves", "--no-cache"][..],
                    expected_util,
                ),
            ] {
                let mut argv = vec!["vesper".to_string()];
                argv.extend(args.iter().map(|a| a.to_string()));
                let ours = cli
                    .prepared
                    .answer(&argv, &work)
                    .unwrap_or_else(|e| panic!("vesper {args:?} trapped: {e}"));
                assert!(
                    ours.code == 1
                        && ours.stdout == expected.as_bytes()
                        && ours.stderr == b"vesper: 1 test(s) failed (0 file error(s))\n",
                    "vesper {args:?} answered:\n{}\nexpected stdout:\n{expected}",
                    show(&ours)
                );
            }
        }
        if only.is_none() || only.as_deref() == Some(ANVIL_PACKAGE_SELECTOR) {
            // The Anvil package's own unit tests: its manifest depends on
            // @vesper/sim-session, loaded from the repository.
            let argv = ["vesper", "test", ANVIL_PACKAGE, "--no-cache"]
                .map(String::from)
                .to_vec();
            let ours = cli
                .prepared
                .answer_with_budget(&argv, &repo, &[], ANVIL_PACKAGE_FUEL)
                .unwrap_or_else(|e| panic!("vesper test {ANVIL_PACKAGE} trapped: {e}"));
            let text = String::from_utf8_lossy(&ours.stdout).to_string();
            assert!(
                ours.code == 0
                    && ours.stderr.is_empty()
                    && text.ends_with(ANVIL_PACKAGE_SUMMARY)
                    && text.lines().all(|line| !line.contains(" FAIL ")),
                "vesper test {ANVIL_PACKAGE} answered:\n{}",
                show(&ours)
            );
        }
        if only.is_none() || only.as_deref() == Some("property") {
            let prop_source = r#"
test {
    @test(cases = 16)
    fn prop_comm(a: i64, b: i64) -> bool {
        (a == b) == (b == a)
    }

    @test(cases = 16)
    fn prop_bound(x: u32) -> bool {
        x < 10
    }
}
"#;
            std::fs::write(work.join("property.ves"), prop_source).unwrap();
            let text_argv = ["vesper", "test", "property.ves", "--no-cache"]
                .map(String::from)
                .to_vec();
            let text_ans = cli
                .prepared
                .answer(&text_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test property.ves trapped: {e}"));
            let expected_text = "property.ves:3:5: PASS prop_comm (ok (16 case(s))) [crucible]\nproperty.ves:8:5: FAIL prop_bound (property 'prop_bound' returned false; counterexample=(10)) [crucible]\n  pin regression: @test_case(10)\n  replay capsule: target/anvil/prop_bound.vchrono\ntests: 1 passed, 1 failed (0 file error(s))\n";
            assert!(
                text_ans.code == 1
                    && text_ans.stdout == expected_text.as_bytes()
                    && text_ans.stderr == b"vesper: 1 test(s) failed (0 file error(s))\n",
                "vesper test property.ves answered:\n{}",
                show(&text_ans)
            );
            let json_argv = ["vesper", "test", "property.ves", "--no-cache", "--json"]
                .map(String::from)
                .to_vec();
            let json_ans = cli
                .prepared
                .answer(&json_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test property.ves --json trapped: {e}"));
            let expected_json = concat!(
                "{\"failed\":1,\"files\":[{\"file\":\"property.ves\",\"passed\":false,\"tests\":[",
                "{\"anvil_mode\":\"Property\",\"cached\":false,\"column\":5,\"engine\":\"crucible\",\"line\":3,\"message\":\"ok (16 case(s))\",\"name\":\"prop_comm\",\"passed\":true},",
                "{\"anvil_mode\":\"Property\",\"cached\":false,\"column\":5,\"engine\":\"crucible\",\"line\":8,\"message\":\"property 'prop_bound' returned false; counterexample=(10)\",\"name\":\"prop_bound\",\"passed\":false,\"test_case_pin\":\"@test_case(10)\",\"vchrono_capsule\":\"target/anvil/prop_bound.vchrono\"}",
                "]}],\"mode\":\"unit\",\"passed\":false,\"total\":2}\n"
            );
            assert!(
                json_ans.code == 1
                    && json_ans.stdout == expected_json.as_bytes()
                    && json_ans.stderr == b"vesper: 1 test(s) failed (0 file error(s))\n",
                "vesper test property.ves --json answered:\n{}",
                show(&json_ans)
            );
        }
        // Parameterized SimPulse + DPOR fault-profile tests (`TestMode::SimPulse`).
        {
            let work = dir.join("simpulse-check");
            std::fs::create_dir_all(&work).unwrap();
            let src = work.join("simpulse.ves");
            std::fs::write(
                &src,
                "    @test(mode = SimPulse, sim_schedules = 4, fault_profile = TornWalSector, seed = 42)\n    fn sim_ok(injected: bool) -> bool {\n        injected || !injected\n    }\n    @test(mode = SimPulse, sim_schedules = 4, fault_profile = None, seed = 7)\n    fn sim_none(seed: u64) -> bool {\n        seed == 7 || seed != 7\n    }\n    @test(mode = SimPulse, sim_schedules = 4, fault_profile = ClockSkew, seed = 100)\n    fn sim_skew(seed: u64, skew: u64) -> bool {\n        skew == 0 || skew >= 1000000\n    }\n    @test(mode = SimPulse, sim_schedules = 4, fault_profile = NetPartition, seed = 99)\n    fn sim_breaks(injected: bool) -> bool {\n        !injected\n    }\n",
            )
            .unwrap();
            let text_argv = ["vesper", "test", "simpulse.ves", "--no-cache"]
                .map(String::from)
                .to_vec();
            let text_ans = cli
                .prepared
                .answer(&text_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test simpulse.ves trapped: {e}"));
            let expected_text = concat!(
                "simpulse.ves:1:5: PASS sim_ok (ok (4 schedule(s), 12 DPOR exec(s))) [sim_pulse]\n",
                "simpulse.ves:5:5: PASS sim_none (ok (4 schedule(s), 4 DPOR exec(s))) [sim_pulse]\n",
                "simpulse.ves:9:5: PASS sim_skew (ok (4 schedule(s), 12 DPOR exec(s))) [sim_pulse]\n",
                "simpulse.ves:13:5: FAIL sim_breaks (SimPulse test 'sim_breaks' returned false under NetPartition (injected=true)) [sim_pulse]\n",
                "tests: 3 passed, 1 failed (0 file error(s))\n",
            );
            assert!(
                text_ans.code == 1
                    && text_ans.stdout == expected_text.as_bytes()
                    && text_ans.stderr == b"vesper: 1 test(s) failed (0 file error(s))\n",
                "vesper test simpulse.ves answered:\n{}",
                show(&text_ans)
            );
            let json_argv = ["vesper", "test", "simpulse.ves", "--no-cache", "--json"]
                .map(String::from)
                .to_vec();
            let json_ans = cli
                .prepared
                .answer(&json_argv, &work)
                .unwrap_or_else(|e| panic!("vesper test simpulse.ves --json trapped: {e}"));
            let expected_json = concat!(
                "{\"failed\":1,\"files\":[{\"file\":\"simpulse.ves\",\"passed\":false,\"tests\":[",
                "{\"anvil_mode\":\"SimPulse\",\"cached\":false,\"column\":5,\"engine\":\"sim_pulse\",\"line\":1,\"message\":\"ok (4 schedule(s), 12 DPOR exec(s))\",\"name\":\"sim_ok\",\"passed\":true},",
                "{\"anvil_mode\":\"SimPulse\",\"cached\":false,\"column\":5,\"engine\":\"sim_pulse\",\"line\":5,\"message\":\"ok (4 schedule(s), 4 DPOR exec(s))\",\"name\":\"sim_none\",\"passed\":true},",
                "{\"anvil_mode\":\"SimPulse\",\"cached\":false,\"column\":5,\"engine\":\"sim_pulse\",\"line\":9,\"message\":\"ok (4 schedule(s), 12 DPOR exec(s))\",\"name\":\"sim_skew\",\"passed\":true},",
                "{\"anvil_mode\":\"SimPulse\",\"cached\":false,\"column\":5,\"engine\":\"sim_pulse\",\"line\":13,\"message\":\"SimPulse test 'sim_breaks' returned false under NetPartition (injected=true)\",\"name\":\"sim_breaks\",\"passed\":false}",
                "]}],\"mode\":\"unit\",\"passed\":false,\"total\":4}\n"
            );
            assert!(
                json_ans.code == 1
                    && json_ans.stdout == expected_json.as_bytes()
                    && json_ans.stderr == b"vesper: 1 test(s) failed (0 file error(s))\n",
                "vesper test simpulse.ves --json answered:\n{}",
                show(&json_ans)
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
        for (label, (yes, no)) in &by_label {
            eprintln!("{label}: {yes} answered, {no} declined");
        }
        eprintln!("{answered} answered ({mismatches} differ), {declined} declined");
        assert!(
            mismatches == 0,
            "{mismatches} answers differ from the recorded ones:\n{}",
            shown.join("\n")
        );
        if only.is_none() && !show_only {
            goldens.finish();
            assert!(
                answered >= MIN_ANSWERED,
                "{answered} cases answered, fewer than {MIN_ANSWERED}"
            );
        }
    });
}

/// Records the reference compiler's answers to every case (answered or declined
/// by `vesper`): `VESPER_GOLDEN_RECORD=<its vesper>` and
/// `VESPER_GOLDEN_PROVENANCE`. Runs the cases a second time in another
/// scratch directory and requires the same answers, so no recorded answer
/// holds a path or a time. Does nothing without the variable.
#[test]
fn record_cli_test_engine_goldens() {
    let Some(exe) = std::env::var_os(goldens::RECORD_ENV).map(PathBuf::from) else {
        eprintln!("skipped: set {} to record", goldens::RECORD_ENV);
        return;
    };
    let exe = std::path::absolute(&exe).unwrap();
    let repo = repo();
    let mut goldens = goldens::Goldens::open(GOLDEN_SUITE, GOLDEN_FAMILY);
    assert_eq!(goldens.mode(), goldens::Mode::Record);
    for round in 0..2 {
        let work = fresh("cli-test-engine-record").join("work");
        for (cwd, args) in cases(&repo, &work) {
            let answer = without_jit(reference(&exe, &args, &cwd));
            let label = label(&args);
            if round == 0 {
                goldens.record(&label, &answer);
            } else if let Some(report) = goldens.expect(&label, &answer) {
                panic!("the answer is not repeatable: {report}");
            }
        }
    }
    goldens.finish();
}
