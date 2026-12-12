//! Sequence and slice conformance cases that moved off the Rust library
//! in S6 of #6801 (tests/seq.rs, tests/seq_bulk.rs, tests/for_sequences.rs
//! tests/str_literals.rs and tests/slice_values.rs). They cover whole-module
//! checks, runtime faults and exit statuses, executables and backend refusals.
#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

// These cases exercise whole-module checking. The original assertions
// require acceptance without executing the program.
#[test]
fn a_shadowing_binding_is_not_frozen() {
    assert_accepted(
        "a_shadowing_binding_is_not_frozen",
        r#"fn f() -> u64 { let mut xs: ChunkSeq[u8] = ChunkSeq::new(); let v = xs.as_slice(); let n = { let mut xs: u64 = 0; xs = 1; xs }; wrapping_add(n, v.len()) }
fn main() -> u64 { f() }"#,
    );
}

#[test]
fn generator_canonical_conformance_survives_prelude_shadowing() {
    assert_accepted(
        "generator_canonical_conformance_survives_prelude_shadowing",
        r#"
trait Stream[T] { fn other(in self) -> T; }
trait EffStream[T, r: eff] { fn other(in self) -> T; }
gen fn items() -> u64 { yield 42; }
fn main() -> u64 {
    let mut items = items();
    (inout items).next().unwrap_or(0)
}
"#,
    );
}

const REJECTED: &[Rejected] = &[
    Rejected {
        name: r#"slices_are_second_class_1"#,
        code: r#"E1520"#,
        needle: r#"result"#,
        source: r#"fn f(in x: Slice[u64]) -> Slice[u64] { x }"#,
    },
    Rejected {
        name: r#"slices_are_second_class_2"#,
        code: r#"E1520"#,
        needle: r#"field"#,
        source: r#"struct Holder { view: Slice[u64] }"#,
    },
    Rejected {
        name: r#"slices_are_second_class_3"#,
        code: r#"E1520"#,
        needle: r#"sink"#,
        source: r#"fn f(sink x: Slice[u64]) { () }"#,
    },
    Rejected {
        name: r#"slices_are_second_class_4"#,
        code: r#"E1520"#,
        needle: r#"parameter"#,
        source: r#"fn f(x: (Slice[u64], u64)) { () }"#,
    },
    Rejected {
        name: r#"review_findings_are_rejected_5"#,
        code: r#"E0801"#,
        needle: r#"ChunkSeq::new"#,
        source: r#"@fip fn make() -> u64 { let mut s: ChunkSeq[u64] = ChunkSeq::new[u64](); 0 }"#,
    },
    Rejected {
        name: r#"a_bound_view_freezes_overlapping_places_6"#,
        code: r#"E1531"#,
        needle: r#"cannot write or lend 'inout' 't'"#,
        source: r#"struct L { words: ChunkSeq[u64], n: u64 }
fn take(inout l: L) { }
fn touch(inout xs: ChunkSeq[u64]) { }
fn f() -> u64 { let mut t = String::new(); let b = t.as_str(); t.push_str(in "x"); b.len() }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"a_bound_view_freezes_overlapping_places_7"#,
        code: r#"E1520"#,
        needle: r#""#,
        source: r#"struct L { words: ChunkSeq[u64], n: u64 }
fn take(inout l: L) { }
fn touch(inout xs: ChunkSeq[u64]) { }
fn f() -> Slice[u64] { let mut xs: ChunkSeq[u64] = ChunkSeq::new(); let s = xs.as_slice(); s }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"implicit_views_are_shared_for_the_call_8"#,
        code: r#"E0301"#,
        needle: r#"sequence it writes"#,
        source: r#"fn g(inout s: ChunkSeq[u8]) { s.extend(s); }
fn main() -> u64 { 0 }"#,
    },
];

/// From tests/sh5_check_gaps.rs. last copies its element out.
#[test]
fn last_refuses_non_copy_elements() {
    assert_rejected(
        "last_non_copy",
        r#"fn f(in s: ChunkSeq[String]) -> u64 {
    match s.last() {
        Option::Some(x) => 1,
        Option::None => 0,
    }
}
fn main() -> u64 { 0 }"#,
        "E1522",
        "cannot copy 'String' out of a sequence",
    );
}

/// Second-class slices, element modes, bound views and the review findings.
#[test]
fn sequence_and_slice_misuse_is_rejected() {
    assert_all_rejected(REJECTED);
}

#[test]
fn only_static_text_may_be_returned_as_str() {
    // A parameter view, a bound view and run-time text are not static.
    for (index, source) in [
        "fn f(in s: Str) -> Str { s } fn main() -> u64 { 0 }",
        "fn f(in s: String) -> Str { let v = s.as_str(); v } fn main() -> u64 { 0 }",
        "fn f(k: u8) -> Str { if k == 0 { \"a\" } else { let s = \"b\"; s } } fn main() -> u64 { 0 }",
        "fn f(in s: Str) -> Str { return s; } fn main() -> u64 { 0 }",
        "fn f() -> Option[Str] { Option::None } fn main() -> u64 { 0 }",
    ].into_iter().enumerate() {
        assert_rejected(&format!("non_static_text_{index}"), source, "E1530", "");
    }
    // A view of a mutable local freezes it while the view is in scope.
    assert_rejected(
        "borrowed_text_freezes_source",
        "fn main() -> u64 { let mut s = String::new(); let v = s.as_bytes(); s.push_str(\"x\"); v.len() }",
        "E1531",
        "",
    );
}

#[test]
fn bound_views_cannot_transfer_ownership() {
    let text = &["E0305", "E1530"][..];
    let slice = &["E0305", "E1520"][..];
    let repeated = &["E0305", "E0303", "E0305", "E1530"][..];
    for (index, (source, expected)) in [
        ("fn f(in s: String) -> Str { let v = s.as_str(); v }", text),
        (
            "fn f(in s: String) -> Str { let v = s.as_str(); return v; }",
            text,
        ),
        (
            "fn f() -> Str { let s = String::new(); let v = s.as_str(); v }",
            text,
        ),
        (
            "fn f(inout s: String) -> Str { let v = s.as_str(); v }",
            text,
        ),
        (
            "fn f(in s: String) -> Str { let v = s.as_str(); let y = v; y }",
            text,
        ),
        (
            "fn f(in s: String) -> Str { let v = s.as_str(); let y = v; v }",
            repeated,
        ),
        (
            "fn f(in s: String) -> Slice[u8] { let v = s.as_bytes(); v }",
            slice,
        ),
        (
            "fn f(in s: ChunkSeq[u8]) -> Slice[u8] { let v = s.as_slice(); v }",
            slice,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        let (accepted, rows) = check(&format!("bound_view_move_{index}"), source);
        assert!(!accepted, "{source}");
        let codes: Vec<_> = rows.iter().map(|row| row.code.as_str()).collect();
        assert_eq!(codes, expected, "{source}");
        assert_eq!(rows[0].at, "v");
        assert_eq!(
            rows[0].message,
            "cannot move 'v' through a borrowed parameter"
        );
    }
    assert_accepted(
        "read_bound_view",
        "fn f(in s: String) -> u64 { let v = s.as_str(); v.len() }",
    );
}

/// The fixture programs of tests/fixtures/seq and what `main` returns.
const FIXTURES: &[(&str, u64)] = &[
    ("growth", 16250),
    ("disjoint_slices", 9750),
    // Pop order 3, 2, 1 gives 321, plus 40.
    ("linear_elements", 361),
    // The handler answers 100 for the failing read and 30 for the failing write.
    ("out_of_bounds", 6 + 100 + 30),
];

fn fixture(name: &str) -> String {
    repo_file(&format!("tests/fixtures/seq/{name}.ves"))
}

/// The evaluator gives each fixture's answer; `out_of_bounds` also stands
/// here because its fault path is the one the JIT engine of `vesper test`
/// leaves sequences for teardown on.
#[test]
fn fixtures_print_their_answers() {
    for (name, expected) in FIXTURES {
        assert_run_prints(name, &fixture(name), &expected.to_string());
    }
}

/// Executables run the fixtures and exit with the low byte of the answer
/// (on Windows they link with the MSVC toolchain).
#[test]
fn executables_run_sequences() {
    for (name, expected) in FIXTURES {
        assert_executable_exits(name, &fixture(name), *expected);
    }
}

/// The negative half of the byte comparison test in tests/str_literals.rs,
/// plus related scans and a wide access through a slice.
#[test]
fn byte_methods_reject_non_byte_elements() {
    for (index, source) in [
        "fn main() -> i32 { let mut s: ChunkSeq[u64] = ChunkSeq::new(); s.cmp(in s.as_slice()) }",
        "fn f(in s: Slice[u16]) -> i32 { s.cmp(in s) }",
        "fn f(in s: Slice[u32]) -> bool { s.eq(in s) }",
        "fn f(in s: Slice[u32]) -> u64 { s.sum_be16() }",
        "fn f(in s: Slice[u16]) -> Option[u32] { s.try_read_u32_le(0) }",
    ]
    .into_iter()
    .enumerate()
    {
        assert_rejected(
            &format!("non_byte_method_{index}"),
            source,
            "E1525",
            "reads and writes bytes",
        );
    }
    assert_accepted("byte_cmp", "fn f(in s: Slice[u8]) -> i32 { s.cmp(in s) }");
}

/// An interval past the end of a sequence.
const INTERVAL_FAULT: &str = "fn total(in x: Slice[u64]) -> u64 { x.len() }
fn main() -> u64 { let mut s: ChunkSeq[u64] = ChunkSeq::new[u64](); s.push(1); s.push(2); total(in s[1..5]) }";

#[test]
fn interval_faults_stop_the_program() {
    assert_run_faults("interval_fault", INTERVAL_FAULT, "out of bounds");
    assert_executable_faults("interval_fault", INTERVAL_FAULT, "out of bounds");
}

/// Lean models `inout` slices as nothing and says so.
#[test]
fn lean_refuses_inout_slices() {
    assert_emit_refused(
        "disjoint_slices",
        &fixture("disjoint_slices"),
        "lean",
        "inout Slice",
    );
}

/// The eBPF backend refuses sequences and names the type.
#[test]
fn ebpf_refuses_sequences() {
    assert_build_refused(
        "xdp_sequence",
        "copy enum XdpAction { Aborted, Drop, Pass, Tx, Redirect }
fn main() -> XdpAction {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(1);
    XdpAction::Pass
}",
        "bpf",
        &["ChunkSeq"],
    );
}
