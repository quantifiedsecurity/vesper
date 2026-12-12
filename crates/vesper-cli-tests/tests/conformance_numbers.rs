//! Numeric conformance cases that moved off the Rust library
//! (tests/numeric.rs, integer_totality.rs, floats.rs, integer_widths.rs,
//! checked_arithmetic.rs, checked_arith_builtins.rs, bit_builtins.rs, bit_builtin_mut.rs and
//! wide_integers.rs, S6 of #6801) and that `vesper test` (tests/vesper/<same
//! names>) cannot carry: errors the test runner cannot check on one function,
//! diagnostic spans, library builds, executables and the Lean and Wasm
//! refusals.
#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

const REJECTED: &[Rejected] = &[
    Rejected {
        name: "reserved_checked_name",
        code: "E0100",
        needle: "",
        source: "fn checked_add_u8(a: u8, b: u8) -> Option[u8] { Option::None } fn main() -> u64 { 0 }",
    },
    Rejected {
        name: "checked_operand_kind",
        code: "E0200",
        needle: "",
        source: "fn main() -> u64 { let a: u64 = 1; match checked_add_u8(a, 1) { Option::Some(_) => 1, Option::None => 0 } }",
    },
    Rejected {
        name: r#"capability_effects_cover_f32_1"#,
        code: r#"E0730"#,
        needle: r#""#,
        source: r#"fn f(a: f32, b: f32) -> f32 eff [DetFloat] { a % b }"#,
    },
    Rejected {
        name: r#"capability_effects_cover_f32_2"#,
        code: r#"E0700"#,
        needle: r#""#,
        source: r#"fn exp_f64(x: f64) -> f64 { x % 2.0 }
fn f(x: f64) -> f64 eff [DetFloat] { exp_f64(x) }"#,
    },
    Rejected {
        name: r#"invalid_uses_are_rejected_1"#,
        code: r#"E0703"#,
        needle: r#""#,
        source: r#"copy struct Secret[T] { value: T } fn f(s: Secret[u64]) -> Unit eff [ConstTime, Fail[ArithOverflow]] { let Secret { value } = s; let x = narrow_u8(value); }"#,
    },
    Rejected {
        name: r#"wrapping_intrinsics_reject_invalid_uses_1"#,
        code: r#"E0100"#,
        needle: r#""#,
        source: r#"fn wrapping_add(a: i64, b: i64) -> i64 { a } fn main() -> i64 { 0 }"#,
    },
    Rejected {
        name: r#"wrapping_intrinsics_reject_invalid_uses_2"#,
        code: r#"E0100"#,
        needle: r#""#,
        source: r#"copy struct ArithOverflow {} fn main() -> i64 { 0 }"#,
    },
    Rejected {
        name: r#"the_names_are_reserved_and_typed_1"#,
        code: r#"E0100"#,
        needle: r#""#,
        source: r#"fn count_ones_u32(x: u32) -> u32 { x } fn main() -> u32 { count_ones_u32(3) }"#,
    },
    Rejected {
        name: r#"the_names_are_reserved_and_typed_2"#,
        code: r#"E0200"#,
        needle: r#""#,
        source: r#"fn main() -> u32 { let x: u64 = 3; leading_zeros_u32(x) }"#,
    },
    Rejected {
        name: r#"the_names_are_reserved_and_typed_3"#,
        code: r#"E0200"#,
        needle: r#""#,
        source: r#"fn main() -> u64 { leading_zeros_u64(3) }"#,
    },
    Rejected {
        name: r#"isolated_checking_rejects_integer_boolean_negation_1"#,
        code: r#"E0200"#,
        needle: r#""#,
        source: r#"fn invert(x: u64) -> u64 { !x }"#,
    },
];

const REJECTED_AT: &[RejectedAt] = &[
    RejectedAt {
        name: r#"shift_needs_fail_2"#,
        code: r#"E0401"#,
        at: r#"w >> (i * 8)"#,
        source: r#"fn f(w: u64, i: u64, j: i64) -> u64 { if i < 9 { w >> (i * 8) } else { 0 } }
fn main() -> u64 { 0 }"#,
    },
    RejectedAt {
        name: r#"shift_needs_fail_4"#,
        code: r#"E0401"#,
        at: r#"w >> (j * 8)"#,
        source: r#"fn f(w: u64, i: u64, j: i64) -> u64 { if j < 8 { w >> (j * 8) } else { 0 } }
fn main() -> u64 { 0 }"#,
    },
    RejectedAt {
        name: r#"division_needs_fail_2"#,
        code: r#"E0401"#,
        at: r#"w / (i - 1)"#,
        source: r#"fn f(w: u64, i: u64) -> u64 { if i > 0 { w / (i - 1) } else { 0 } }
fn main() -> u64 { 0 }"#,
    },
    RejectedAt {
        name: r#"division_needs_fail_4"#,
        code: r#"E0401"#,
        at: r#"w % (i & 15)"#,
        source: r#"fn f(w: u64, i: u64) -> u64 { w % (i & 15) }
fn main() -> u64 { 0 }"#,
    },
    RejectedAt {
        name: r#"negation_of_float"#,
        code: r#"E0200"#,
        at: r#"!x"#,
        source: r#"fn f(x: f64) -> f64 { !x }
fn main() -> f64 { f(1.0) }"#,
    },
];

/// Programs whose error is in a signature, a declaration or the whole
/// program, or that need the isolated check, are rejected with their code.
#[test]
fn numeric_misuse_is_rejected() {
    assert_all_rejected(REJECTED);
}

/// The unproven shifts and divisions, and the boolean negation of a float,
/// are rejected where the Rust checker pointed (a span that stops before the
/// closing parenthesis also counts).
#[test]
fn rejected_numeric_operations_point_at_the_operation() {
    assert_all_rejected_at(REJECTED_AT);
}

/// The bitwise complement is `~`: `!` is the boolean negation.
#[test]
fn bitwise_complement_is_accepted() {
    assert_accepted("invert", "fn invert(x: u64) -> u64 { ~x }");
}

const BIT_BUILTIN_ANSWERS: &[(&str, u64)] = &[
    ("bits_i16", 10597372607715159229),
    ("bits_i32", 16901154655216060127),
    ("bits_i64", 7066783732495056836),
    ("bits_i8", 12176063216160049308),
    ("bits_isize", 7066783732495056836),
    ("bits_u16", 7399919621157884011),
    ("bits_u32", 13246406355580163),
    ("bits_u64", 3839451960446903290),
    ("bits_u8", 7420640055321809206),
    ("bits_usize", 3839451960446903290),
];

/// Each bit-builtin program (tests/vesper/bit_builtins) is an executable
/// that exits with the low byte of its answer.
#[test]
fn bit_builtin_executables_exit_with_their_answers() {
    for (name, expected) in BIT_BUILTIN_ANSWERS {
        let source = repo_file(&format!("tests/vesper/bit_builtins/{name}.ves"));
        assert_executable_exits(name, &source, *expected);
    }
}

const BIT_BUILTIN_MUT_ANSWERS: &[(&str, u64)] = &[
    ("bits_mut_i16", 11984675044316156982),
    ("bits_mut_i32", 3180232786784019844),
    ("bits_mut_i64", 13198719821259461523),
    ("bits_mut_i8", 4265727104077867854),
    ("bits_mut_isize", 13198719821259461523),
    ("bits_mut_u16", 6249165286001728828),
    ("bits_mut_u32", 11559220961119912194),
    ("bits_mut_u64", 17084910133158444908),
    ("bits_mut_u8", 5987231609444081705),
    ("bits_mut_usize", 17084910133158444908),
];

/// The mutable-local programs (tests/vesper/bit_builtin_mut) build as
/// libraries and as executables with the same answer.
#[test]
fn bit_builtins_on_mutable_locals_build_as_libraries_and_executables() {
    for (name, expected) in BIT_BUILTIN_MUT_ANSWERS {
        let source = repo_file(&format!("tests/vesper/bit_builtin_mut/{name}.ves"));
        assert_library_builds(name, &source);
        assert_executable_exits(name, &source, *expected);
    }
}

/// The two repros from the Kinetic and Prism H3 port reports build as libraries.
#[test]
fn the_port_repros_build_as_libraries() {
    assert_library_builds(
        "repros",
        &repo_file("tests/vesper/bit_builtin_mut/port_repros.ves"),
    );
}

/// 128-bit integers cross the export ABI by pointer, so these build as libraries.
#[test]
fn wide_integers_build_as_libraries() {
    for (name, source) in [
        (
            "narrow_wide",
            "pub fn f(a: i128) -> u64 { wrapping_u64(a) }",
        ),
        ("widen_wide", "pub fn f(a: u64) -> u128 { widen_u128(a) }"),
    ] {
        assert_library_builds(name, source);
    }
}

/// The digest of every 128-bit operator (tests/vesper/wide_integers) as an
/// executable: its exit status is the digest's low seven bits.
#[test]
fn wide_integer_executable_agrees_with_the_evaluator() {
    let digest = repo_file("tests/vesper/wide_integers/digest_of_every_operator.ves");
    let source = format!(
        "{}\nfn main() -> i64 {{
    handle Fail[RuntimeError] in {{
        handle Fail[ArithOverflow] in {{ wrapping_i64(digest(300) >> 57) & 127 }} with {{ return v => v, raise(e, k) => 126, }}
    }} with {{ return v => v, raise(e, k) => 125, }}
}}",
        digest.split("\ntest {").next().unwrap().replace("fn g()", "fn unused_g()"),
    );
    assert_executable_exits("digest", &source, WIDE_DIGEST_STATUS);
}

/// `digest(300) >> 57` masked to seven bits, recomputed outside the compiler.
const WIDE_DIGEST_STATUS: u64 = 93;

const TRANSCENDENTAL_HASHES: &[(&str, u64)] = &[
    ("transcendental_cos_f32", 18252182892429962605),
    ("transcendental_cos_f64", 1415196418848827438),
    ("transcendental_exp_f32", 15846579099443231843),
    ("transcendental_exp_f64", 11621868869382690393),
    ("transcendental_ln_f32", 9753573007247749700),
    ("transcendental_ln_f64", 7965117083091256643),
    ("transcendental_sin_f32", 8681492132212024001),
    ("transcendental_sin_f64", 8297962352368776107),
];

/// The transcendental programs (tests/vesper/floats) as executables: the
/// hash of exp, ln, sin and cos over the shared inputs, in both widths, has
/// the same bits natively.
#[test]
fn transcendental_executables_compute_the_same_bits() {
    for (name, expected) in TRANSCENDENTAL_HASHES {
        let source = repo_file(&format!("tests/vesper/floats/{name}.ves"));
        assert_executable_exits(name, &source, *expected);
    }
}

/// Lean models the checked contract, every integer kind and f32 arithmetic.
#[test]
fn lean_extraction_models_the_numeric_kinds() {
    let contract = emit("contract", "fn main() -> i64 { 0 }", "lean");
    assert!(contract.contains("vesper.arith.checked/1"), "{contract}");
    let kinds = emit(
        "kinds",
        &repo_file("tests/fixtures/integer_widths/kinds.ves"),
        "lean",
    );
    for lean_type in ["UInt16", "Int8", "Int16", "Int32"] {
        assert!(kinds.contains(lean_type), "{lean_type}");
    }
    let widening = emit(
        "widening",
        "fn main() -> u64 { let x: u8 = 3; widen_u64(x) }",
        "lean",
    );
    assert!(widening.contains("Vesper"), "{widening}");
    let floats = emit(
        "basic",
        &repo_file("tests/fixtures/floats/basic.ves"),
        "lean",
    );
    assert!(floats.contains("Float32"), "{floats}");
}

/// Lean refuses the operators and float intrinsics it does not model.
#[test]
fn lean_extraction_refuses_unmodelled_operators() {
    assert_emit_refused(
        "bit_and",
        "fn main() -> u8 { let x: u8 = 3; x & 1 }",
        "lean",
        "&",
    );
    for (name, source) in [
        ("sqrt", "fn main() -> f32 { let x: f32 = 2.0; sqrt(x) }"),
        ("fma", "fn main() -> f64 { fma(1.0, 2.0, 3.0) }"),
        ("to_bits", "fn main() -> u64 { to_bits_f64(1.0) }"),
        ("exp", "fn main() -> f64 { exp_f64(1.0) }"),
    ] {
        assert_emit_refused(name, source, "lean", "float intrinsic");
    }
}

/// Wasm builds narrow integers and binary32 values.
#[test]
fn wasm_builds_narrow_integers_and_binary32() {
    assert_build_ok("narrow", "fn main() -> i16 { 7 }", "wasm32-wasip2");
    assert_build_ok("binary32", "fn main() -> f32 { 1.5 }", "wasm32-wasip2");
}

/// The CLIF of function `name`: from its `; name` line to the next function's.
fn function_section<'a>(clif: &'a str, name: &str) -> &'a str {
    let marker = format!("; {name}\n");
    let start = if clif.starts_with(&marker) {
        0
    } else {
        clif.find(&format!("\n{marker}")).map(|at| at + 1).unwrap()
    };
    let rest = &clif[start + marker.len()..];
    &rest[..rest.find("\n; ").unwrap_or(rest.len())]
}

/// The bit builtins lower to one instruction each and call nothing. The
/// unoptimized variant (`--no-opt` CLIF) stays in the Rust test
/// `tests/bit_builtins.rs` until the Rust-free vesper emits it (its
/// `emit_native_checked` refuses `--no-opt` for CLIF).
#[test]
fn native_code_uses_single_instructions_for_bit_builtins() {
    let source = "fn f(x: u64, y: i32, n: u32) -> u64 {
    let a = widen_u64(leading_zeros_u64(x));
    let b = widen_u64(trailing_zeros_i32(y));
    let c = widen_u64(count_ones_u64(x));
    let d = wrapping_shl_u64(x, n);
    let e = wrapping_u64(wrapping_shr_i32(y, n));
    a ^ b ^ c ^ d ^ e
}
fn main() -> u64 { f(12345, -77, 70) }";
    let clif = emit_with("bits", source, "clif", &[]);
    let f = function_section(&clif, "f");
    for instruction in [" clz ", " ctz ", " popcnt ", " ishl ", " sshr "] {
        assert!(f.contains(instruction), "no{instruction}in\n{f}");
    }
    assert!(!f.contains("call "), "a call remains\n{f}");
}
