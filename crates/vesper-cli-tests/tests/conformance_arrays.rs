//! Array conformance cases that moved off the Rust library (tests/arrays.rs,
//! S6 of #6801) and that `vesper test` (tests/vesper/arrays) cannot carry:
//! errors in a signature or in a constant's use, whose function the test
//! runner cannot check alone; sources that do not parse; a package; the
//! formatter; and the bounds checks in the CLIF of an index the compiler
//! proves in range.
#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

const PARSE_ERRORS: &[(&str, &str)] = &[
    (
        "repeat_count_is_a_literal",
        "fn f() -> u64 { let a = [0; n]; 0 }",
    ),
    (
        "type_length_is_bounded",
        "fn f(in a: [u64; 99999999]) -> u64 { 0 }",
    ),
    (
        "nested_types_share_one_budget",
        "fn f(a: [[u64; 65536]; 65536]) {}",
    ),
    (
        "nested_literals_share_one_budget",
        "fn f() -> u64 { let a = [[0; 65536]; 65536]; 0 }",
    ),
];

/// Repeated values need literal counts and type lengths are bounded.
#[test]
fn oversized_and_variable_array_lengths_do_not_parse() {
    for (name, source) in PARSE_ERRORS {
        assert_parse_error(name, source);
    }
}

const SIZE_PACKAGE: &[(&str, &str)] = &[
    (
        "Loom.toml",
        "[package]\nname = \"@test/array-bounds\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = []\n",
    ),
    (
        "src/main.ves",
        "enum Size: u64 { Width = 2 }
fn main() -> u64 {
    let row: [u64; Size::Width] = [20, 22];
    let (a, b) = row;
    a +% b
}
",
    ),
];

/// The answer of the package program.
const SIZE_PACKAGE_ANSWER: &str = "42";

#[test]
fn package_array_types_resolve_local_value_enum_members() {
    assert_package_run_prints("array-bounds", SIZE_PACKAGE, SIZE_PACKAGE_ANSWER);
}

#[test]
fn array_source_formats_on_one_line() {
    assert_formatted(
        "array_format",
        "struct S {\n    a: [u64; 4],\n}\n\nfn f(in a: [u64; 4]) -> [u8; 2] {\n    let b = [0; 2];\n    b\n}\n",
    );
}

/// A bounds check in the CLIF of a masked index, to be absent.
const BOUNDS_TRAP: &str = "trap user2";

/// A bounds comparison in the CLIF of an index the mask does not bound.
const BOUNDS_COMPARE: &str = "icmp_imm ult";

/// An index whose own instructions bound it (a mask, a constant, a
/// remainder) gets no bounds check in native code, on reads and writes
/// (lane 7 of SH6, #1402, gap 1); an index they do not bound keeps it.
#[test]
fn masked_and_constant_indices_need_no_native_check() {
    let masked = "fn run(rank: u64, top: u64) -> u64 {
    let mut dist: [u64; 2048] = [0; 2048];
    dist[0] = 1;
    let mut sum = wrapping_add(top, 1);
    loop {
        if sum == 0 { break; }
        sum = wrapping_sub(sum, 1);
        let t = wrapping_add(sum, rank);
        dist[t & 2047] = wrapping_add(dist[t & 2047], dist[sum & 2047]);
    }
    wrapping_add(dist[top & 2047], dist[top % 2048])
}
fn main() -> u64 { run(3, 3) }";
    let code = emit("masked", masked, "clif");
    assert!(
        !code.contains(BOUNDS_TRAP),
        "a masked index kept its bounds check:\n{code}"
    );
    // A mask wider than the array is checked.
    let wide = "fn get(i: u64) -> u64 eff [Fail[RuntimeError]] {
    let a: [u64; 4] = [1, 2, 3, 4];
    a[i & 7]
}
fn main() -> u64 {
    handle Fail[RuntimeError] in { wrapping_add(get(2), get(5)) } with { return x => x, raise(e, k) => 9, }
}";
    assert!(
        emit("wide", wide, "clif").contains(BOUNDS_COMPARE),
        "a mask wider than the array lost its bounds check"
    );
}
