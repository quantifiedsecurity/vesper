//! String and byte conformance cases that moved off the Rust library
//! (tests/strings.rs, string_copy.rs, string_views.rs and byte_loop_facts.rs,
//! S6 of #6801) and that `vesper test` (tests/vesper/strings, string_copy,
//! string_views and byte_loop_facts) cannot carry: errors whose function the
//! test runner cannot check alone, runtime faults and their exit status,
//! executables, returned strings, the Lean refusal, and the block copy in the
//! emitted code.
#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

const REJECTED: &[Rejected] = &[
    Rejected {
        name: r#"views_are_second_class_1"#,
        code: r#"E1530"#,
        needle: r#"inout"#,
        source: r#"fn f(inout s: Str) -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_are_second_class_2"#,
        code: r#"E1530"#,
        needle: r#"sink"#,
        source: r#"fn f(sink s: Str) -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_are_second_class_3"#,
        code: r#"E1530"#,
        needle: r#"result"#,
        source: r#"fn f(in s: String) -> Str { s }"#,
    },
    Rejected {
        name: r#"views_are_second_class_4"#,
        code: r#"E1530"#,
        needle: r#"field"#,
        source: r#"struct Holder { s: Str }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_5"#,
        code: r#"E1531"#,
        needle: r#"while the view 'v'"#,
        source: r#"fn take(sink s: String) -> u64 { s.len() }
fn f() -> u64 { let mut o = String::new(); o.push_str("ab"); let s = o; let v = s.as_bytes(); let k = take(s); wrapping_add(k, v.len()) }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_6"#,
        code: r#"E1531"#,
        needle: r#"while the view 'v'"#,
        source: r#"fn take(sink s: String) -> u64 { s.len() }
fn f() -> u64 { let s = String::new(); let v = s.as_bytes(); { let v = 0; take(s); }; v.len() }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_7"#,
        code: r#"E1531"#,
        needle: r#"while the view 'v'"#,
        source: r#"fn take(sink s: String) -> u64 { s.len() }
fn f() -> u64 { let s = String::new(); let v = s.as_bytes(); let mut n = 0; for v in 0..1 { n = take(s); } wrapping_add(n, v.len()) }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_8"#,
        code: r#"E1531"#,
        needle: r#"while the view 'v'"#,
        source: r#"fn f() -> u64 { let mut s = String::new(); let v = s.as_bytes(); s.push_str("x"); v.len() }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_9"#,
        code: r#"E0313"#,
        needle: r#""#,
        source: r#"fn f() -> u64 { let s = String::new(); let v = s.as_bytes(); s.push_str("x"); v.len() }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"views_of_changing_or_moved_sources_are_refused_10"#,
        code: r#"E1530"#,
        needle: r#""#,
        source: r#"fn f() -> Str { let s = String::new(); let v = s.as_str(); v }
fn main() -> u64 { 0 }"#,
    },
    Rejected {
        name: r#"guards_around_loops_reach_their_bodies_11"#,
        code: r#"E0401"#,
        needle: r#""#,
        source: r#"fn f(x: u64, n: u64) -> u64 {
    let mut m = n;
    let mut acc: u64 = 0;
    if m > 0 {
        for i in 0..4 {
            acc = wrapping_add(acc, x % m);
            m = wrapping_sub(m, 1);
        }
    }
    acc
}
fn main() -> u64 { f(9, 2) }
"#,
    },
];

/// Second-class views, views of changing or moved sources, and the divisor
/// that a loop writes.
#[test]
fn string_misuse_is_rejected() {
    assert_all_rejected(REJECTED);
}

/// A bound view freezes its own source only: a local that shadows the
/// source's name and a read of the viewed place beside a write of a disjoint
/// field are no write of the source (#7274).
#[test]
fn bound_views_freeze_only_their_own_source() {
    assert_accepted(
        "shadowing_local",
        r#"fn f() -> u64 { let mut t = String::new(); let b = t.as_bytes(); { let mut t = String::new(); t.push_str(in "x"); }; b.len() }
fn main() -> u64 { 0 }"#,
    );
    assert_accepted(
        "disjoint_field_write",
        r#"struct L { s: String, n: u64 }
fn g(inout l: L) -> u64 { let b = l.s.as_bytes(); l.n = l.s.len(); b.len() }
fn main() -> u64 { 0 }"#,
    );
}

fn fixture(name: &str) -> String {
    repo_file(&format!("tests/fixtures/strings/{name}.ves"))
}

/// The fixtures' answers: `text` mixes ASCII and multi-byte text, orders and
/// joins them; `utf8` validates twenty byte strings. Both were computed by an
/// independent model of Rust's `str` (RFC 3629 for `utf8`).
const FIXTURES: &[(&str, u64)] = &[
    ("text", 2897490260376405825),
    ("utf8", 11033801829638017038),
];

/// The evaluator gives each fixture's answer; they stand here because the JIT
/// engine of `vesper test` leaves strings for teardown on them.
#[test]
fn fixtures_print_their_answers() {
    for (name, expected) in FIXTURES {
        assert_run_prints(name, &fixture(name), &expected.to_string());
    }
}

/// Executables run the fixtures and exit with the low byte of the answer
/// (on Windows they link with the MSVC toolchain).
#[test]
fn executables_run_strings() {
    for (name, expected) in FIXTURES {
        assert_executable_exits(name, &fixture(name), *expected);
    }
}

/// A view whose interval is off a char boundary, or past the end, and what
/// the fault says.
const VIEW_FAULTS: &[(&str, &str, &str)] = &[
    ("boundary_fault", "1..2", "char boundaries"),
    ("range_fault", "1..9", "out of bounds"),
];

#[test]
fn view_intervals_off_char_boundaries_are_faults() {
    for (name, interval, needle) in VIEW_FAULTS {
        let source = format!(
            "fn total(in s: Str) -> u64 {{ s.len() }}\nfn main() -> u64 {{ let s = \"a\u{e9}b\"; total(s[{interval}]) }}"
        );
        assert_run_faults(name, &source, needle);
        assert_executable_faults(name, &source, needle);
    }
}

/// A string built in a loop returns whole.
#[test]
fn grown_strings_return_whole() {
    assert_run_prints(
        "grown",
        "fn main() -> String {
    let mut s = String::new();
    for i in 0..3 {
        s.push_str(\"ab\");
        s.push_char(955);
    }
    s.push_str(\"!\");
    s
}",
        "\"ab\u{3bb}ab\u{3bb}ab\u{3bb}!\"",
    );
    let unit = "abcdefghijklmnopqrstuvwxyz-";
    assert_run_prints(
        "appended",
        "fn main() -> String {
    let mut s = String::with_capacity(4);
    for i in 0..100 {
        s.push_str(in \"abcdefghijklmnopqrstuvwxyz\");
        s.push_str(in \"-\");
    }
    s
}",
        &format!("\"{}\"", unit.repeat(100)),
    );
}

/// Lean models no string operation and says so.
#[test]
fn lean_extraction_refuses_string_operations() {
    assert_emit_refused(
        "string_len",
        "fn main() -> u64 { let s = \"abc\"; s.len() }",
        "lean",
        "string operation 'len'",
    );
}

/// The emitted code of `push_str` calls `memmove` for the long run instead of
/// only walking the bytes, with and without the optimizer.
#[test]
fn push_str_lowers_to_a_block_copy() {
    let source = "fn append(inout s: String, in t: Str) {
    s.push_str(in t);
}
fn main() -> u64 {
    let mut s = String::new();
    append(inout s, in \"a literal longer than the short-copy cutoff\");
    s.len()
}";
    for flags in [&[][..], &["--no-opt"][..]] {
        let clif = emit_with("append", source, "clif", flags);
        assert!(
            clif.to_ascii_lowercase().contains("memmove"),
            "{flags:?}: push_str does not call memmove\n{clif}"
        );
    }
}
