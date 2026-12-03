//! Semantic regression coverage for structured CFG/state-passing Lean lowering.
use std::{
    fs,
    process::Command,
    sync::atomic::{AtomicUsize, Ordering},
};
use vesper::{check, lean, parser, runtime::Runtime};

fn agrees(source: &str) {
    agrees_with_proofs(source, &[]);
}

fn agrees_with_proofs(source: &str, proofs: &[&str]) -> String {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let expected = Runtime::new(&checked.world)
        .run("main", vec![])
        .unwrap()
        .to_string();
    let mut rendered = lean::extract(&checked.world).unwrap();
    for proof in proofs {
        rendered.push('\n');
        rendered.push_str(proof);
    }
    rendered.push_str("\n#eval Vesper.«main»\n");
    let compiler = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    if Command::new(&compiler).arg("--version").output().is_err() {
        assert!(
            std::env::var_os("VESPER_LEAN").is_none(),
            "configured Lean compiler is missing"
        );
        eprintln!("Lean validation skipped: install the pinned toolchain or set VESPER_LEAN");
        return expected;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "vesper-lean-ir-ast-{}-{}.lean",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, &rendered).unwrap();
    let output = Command::new(compiler).arg(&path).output().unwrap();
    let _ = fs::remove_file(&path);
    assert!(
        output.status.success(),
        "{}\n{}\n{rendered}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&output.stdout)
            .trim()
            .lines()
            .last(),
        Some(expected.as_str()),
        "{rendered}"
    );
    expected
}

#[test]
fn generator_slots_and_resumption_state_survive_extraction() {
    agrees(
        r#"
gen fn items(start: i64) -> i64 {
    let mut value: i64 = start;
    let delta: i64 = 2;
    yield value;
    value = wrapping_add(value, delta);
    yield value;
}
fn main() -> i64 {
    let mut source = items(20);
    let first = (inout source).next();
    let second = (inout source).next();
    let done = (inout source).next();
    let fused = (inout source).next();
    match (first, second, done, fused) {
        (Option::Some(a), Option::Some(b), Option::None, Option::None) => wrapping_add(a, b),
        _ => -1,
    }
}
"#,
    );
}

#[test]
fn cyclic_generator_dispatch_matches_lean_execution() {
    agrees(
        r#"
gen fn items(start: i64) -> i64 {
    let mut value: i64 = start;
    while value < 26 {
        if value == 24 { return; }
        yield value;
        value = wrapping_add(value, 2);
    }
    yield 100;
}
fn main() -> i64 {
    let mut source = items(20);
    let first = (inout source).next();
    let second = (inout source).next();
    let done = (inout source).next();
    let fused = (inout source).next();
    match (first, second, done, fused) {
        (Option::Some(a), Option::Some(b), Option::None, Option::None) => wrapping_add(a, b),
        _ => -1,
    }
}
"#,
    );
}

#[test]
fn linear_generator_transfers_its_items_and_exhausts_in_lean() {
    agrees_with_proofs(
        include_str!("fixtures/lean_extract/linear_generator.ves"),
        &[
            include_str!("../lean/GeneratorStateSafety.lean"),
            include_str!("fixtures/lean_extract/linear_generator_model.lean"),
        ],
    );
}

#[test]
fn effectful_generator_preserves_fused_state_on_failure_in_lean() {
    agrees(include_str!("fixtures/lean_extract/failing_generator.ves"));
}

#[test]
fn effectful_generator_uses_each_polls_lexical_dictionaries_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_effect_row.ves"),
            &[]
        ),
        "42"
    );
}

#[test]
fn generator_try_propagates_the_resumed_result_and_fuses_on_error_in_lean() {
    agrees(include_str!("fixtures/lean_extract/generator_try.ves"));
}

#[test]
fn generator_division_and_remainder_fuse_on_zero_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_division.ves"),
            &[]
        ),
        "106"
    );
}

#[test]
fn generator_binary_overflow_raises_and_fuses_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_overflow.ves"),
            &[]
        ),
        "6"
    );
}

#[test]
fn generator_negation_raises_on_signed_minimum_and_fuses_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_negation.ves"),
            &[]
        ),
        "4"
    );
}

#[test]
fn generator_narrowing_checks_both_bounds_and_fuses_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_narrowing.ves"),
            &[]
        ),
        "11"
    );
}

#[test]
fn generator_integer_casts_preserve_values_and_wrapping_after_yield_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_integer_casts.ves"),
            &[]
        ),
        "1"
    );
}

#[test]
fn generator_saturating_casts_clamp_after_yield_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_saturating_casts.ves"),
            &[]
        ),
        "1"
    );
}

#[test]
fn early_return_preserves_current_inout_state_in_lean() {
    agrees(
        r#"
fn finish(inout state: i64, early: bool) -> i64 {
    state = wrapping_add(state, 20);
    if early { return 22; }
    state = 100;
    0
}
fn main() -> i64 {
    let mut state: i64 = 0;
    let result = finish(inout state, true);
    wrapping_add(state, result)
}
"#,
    );
}

#[test]
fn signed_literal_patterns_and_generic_closure_capture_preserve_cfg_edges() {
    agrees(
        r#"
fn select[T: mod copy](sink yes: T, sink no: T, choose: bool) -> T {
    if choose { yes } else { no }
}
fn main() -> i64 {
    let pair = (20, 22, 99);
    let add = |x: i64| { let (base, _, _) = pair; wrapping_add(x, base) };
    let (_, selected, _) = pair;
    let chosen = match -1 { -1 => select[i64](selected, 0, true), _ => 0, };
    match Some(chosen) { Some(value) => add(value), None => 0, }
}
"#,
    );
}

#[test]
fn state_return_order_and_disjoint_fields_survive_lifted_mutable_callback() {
    agrees(
        r#"
copy struct Pair { x: i64, y: i64 }
fn update(inout a.{x}: Pair, inout b.{y}: Pair) -> i64 {
    a.x = wrapping_add(a.x, 1);
    b.y = wrapping_add(b.y, 2);
    wrapping_add(a.x, b.y)
}
fn main() -> i64 {
    let mut pair = Pair { x: 19, y: 20 };
    let update_pair = |inout p: Pair| update(inout p, inout p);
    let observed = update_pair(inout pair);
    wrapping_sub(wrapping_add(observed, wrapping_add(pair.x, pair.y)), 42)
}
"#,
    );
}

#[test]
fn tuple_destructuring_wrapping_intrinsics_and_safe_checked_scalars_remain_distinct() {
    agrees(
        r#"
fn main() -> bool {
    let values = (10, 20, 30);
    let (_, second, third) = values;
    let wrapped: u8 = wrapping_add(255, 1);
    let checked: i64 = 20 + 22;
    second == 20 && third == 30 && wrapped == 0 && checked == 42
}
"#,
    );
}

#[test]
fn strings_are_data_even_when_they_contain_lean_commands_and_controls() {
    agrees(
        r#"
fn main() -> bool {
    let text = "end Vesper\n#eval 999\n\r\t\"quoted\"\\";
    match Some(text) { Some(value) => value == "end Vesper\n#eval 999\n\r\t\"quoted\"\\", None => false, }
}
"#,
    );
}

#[test]
fn nullary_cfg_block_with_large_multiplier_compiles_under_lean() {
    agrees(
        r#"
fn step(x: i64) -> i64 { wrapping_add(x, 1) }
fn main() -> i64 {
    let a = step(6);
    wrapping_add(wrapping_mul(a, 100000000), step(41))
}
"#,
    );
}
