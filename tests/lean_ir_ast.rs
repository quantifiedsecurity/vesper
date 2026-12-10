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
    if let Some(stdout) = check_lean(&rendered) {
        assert_eq!(
            stdout.trim().lines().last(),
            Some(expected.as_str()),
            "{rendered}"
        );
    }
    expected
}

fn check_lean(rendered: &str) -> Option<String> {
    let compiler = std::env::var("VESPER_LEAN").unwrap_or_else(|_| "lean".into());
    if Command::new(&compiler).arg("--version").output().is_err() {
        assert!(
            std::env::var_os("VESPER_LEAN").is_none(),
            "configured Lean compiler is missing"
        );
        eprintln!("Lean validation skipped: install the pinned toolchain or set VESPER_LEAN");
        return None;
    }
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let path = std::env::temp_dir().join(format!(
        "vesper-lean-ir-ast-{}-{}.lean",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::write(&path, rendered).unwrap();
    let output = Command::new(compiler).arg(&path).output().unwrap();
    let _ = fs::remove_file(&path);
    assert!(
        output.status.success(),
        "{}\n{}\n{rendered}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    Some(String::from_utf8(output.stdout).unwrap())
}

#[test]
fn linear_generator_corresponds_for_arbitrary_effect_handlers() {
    let source_semantics =
        include_str!("../lean/GeneratorSource.lean").replace("import GeneratorPollTrace\n", "");
    let verify = |source: &str, extra_proofs: &str| {
        let parsed = parser::parse(source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let rendered = lean::extract(&checked.world).unwrap();
        let owned_input = serde_json::to_string(source).unwrap();
        let proof = format!(
            "import Lean\n{rendered}\n{}\n{source_semantics}\n{}\n\
             namespace Vesper.OwnedEffectProof\ndef ownedInput : String := {owned_input}\n\
             end Vesper.OwnedEffectProof\n{}\n{extra_proofs}",
            include_str!("../lean/GeneratorPollTrace.lean"),
            include_str!("../lean/GeneratorEffectTrace.lean"),
            include_str!("fixtures/lean_extract/owned_effect_trace.proofs.lean"),
        );
        check_lean(&proof);
    };
    verify(
        include_str!("fixtures/lean_extract/owned_effect_trace.ves"),
        include_str!("fixtures/lean_extract/owned_effect_abort.proofs.lean"),
    );
    verify(
        include_str!("fixtures/lean_extract/owned_effect_nested.ves"),
        "",
    );
    verify(
        include_str!("fixtures/lean_extract/owned_effect_branch.ves"),
        "",
    );
    if let Some(path) = std::env::var_os("VESPER_GENERATOR_TICKET_SOURCE") {
        verify(&fs::read_to_string(path).unwrap(), "");
    }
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
fn generator_open_row_forwards_the_residual_monad_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_open_row.ves"),
            &[include_str!(
                "fixtures/lean_extract/generator_open_row.proofs.lean"
            )]
        ),
        "42"
    );
}

#[test]
fn generator_trait_helper_runs_the_instantiated_residual_effect() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_residual_helper.ves"),
            &[include_str!(
                "fixtures/lean_extract/generator_residual_helper.proofs.lean"
            )]
        ),
        "42"
    );
}

#[test]
fn scoped_generator_row_conformances_receive_their_lexical_dictionaries() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/bounded_generics/generator_scoped_rows.ves"),
            &[include_str!(
                "fixtures/bounded_generics/generator_scoped_rows.proofs.lean"
            )]
        ),
        "42"
    );
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/bounded_generics/generator_scoped_shadow.ves"),
            &[]
        ),
        "42"
    );
}

#[test]
fn suspended_callback_uses_each_polls_effect_handler() {
    for source in [
        include_str!("fixtures/lean_extract/generator_residual_callback.ves"),
        include_str!("fixtures/lean_extract/generator_captured_callback.ves"),
    ] {
        assert_eq!(
            agrees_with_proofs(
                source,
                &[include_str!(
                    "fixtures/lean_extract/generator_residual_callback.rust.proofs.lean"
                )]
            ),
            "42"
        );
    }
}

#[test]
fn suspended_callback_rejects_unknown_function_values() {
    let source = include_str!("fixtures/lean_extract/generator_residual_callback.ves").replace(
        "let mut cursor = readings[eff [Offset]](supplied);",
        "let cb: copy fn() -> i64 eff [Offset] = supplied; let mut cursor = readings[eff [Offset]](cb);",
    );
    let parsed = parser::parse(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(
        lean::extract(&checked.world)
            .unwrap_err()
            .contains("statically named callback")
    );
}

#[test]
fn suspended_callback_rejects_writes_to_captured_locals() {
    let source = include_str!("fixtures/lean_extract/generator_captured_callback.ves").replace(
        "wrapping_add(Offset::offset(), wrapping_sub(delta, adjustment))",
        "{ delta = wrapping_add(delta, 1); wrapping_add(Offset::offset(), wrapping_sub(delta, adjustment)) }",
    );
    let parsed = parser::parse(&source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let checked = check::check(&parsed.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert!(
        lean::extract(&checked.world)
            .unwrap_err()
            .contains("immutable Copy closure")
    );
}

#[test]
fn generator_labeled_row_forwards_each_dictionary_in_lean() {
    assert_eq!(
        agrees_with_proofs(
            include_str!("fixtures/lean_extract/generator_labeled_row.ves"),
            &[include_str!(
                "fixtures/lean_extract/generator_labeled_row.proofs.lean"
            )]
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

#[test]
fn owned_delegation_corresponds_to_the_checked_place_ir() {
    let (declarations, _) = include_str!("fixtures/lean_extract/linear_generator.ves")
        .split_once("fn main()")
        .expect("linear generator declarations before the test driver");
    let modules = [
        include_str!("../lean/GeneratorStateSafety.lean"),
        include_str!("../lean/GeneratorPollTrace.lean"),
        include_str!("../lean/GeneratorSource.lean"),
        include_str!("../lean/GeneratorIntake.lean"),
        include_str!("../lean/GeneratorEffectTrace.lean"),
        include_str!("../lean/GeneratorOwnedPlaceIR.lean"),
    ]
    .into_iter()
    .flat_map(str::lines)
    .filter(|line| !line.starts_with("import "))
    .collect::<Vec<_>>()
    .join("\n");
    for source in [
        declarations.to_owned(),
        declarations.replace(
            "yield Ticket { amount: 20 };",
            "yield Ticket { amount: 9 }; yield Ticket { amount: 22 }; yield Ticket { amount: 11 };",
        ),
    ] {
        let parsed = parser::parse(&source);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let raw = serde_json::to_string(&vesper::ir::lower(&checked)).unwrap();
        let program = serde_json::to_string(&raw).unwrap();
        let original = serde_json::to_string(&source).unwrap();
        let keep = r#"["tickets", "delegated", "_generator_frame_tickets::next",
            "_generator_frame_tickets::$generator_exhaust", "_generator_frame_delegated::next",
            "_generator_frame_delegated::$generator_exhaust"]"#;
        let proof = format!(
            r#"import Lean
{modules}
noncomputable section
open Vesper.Generator Vesper.Generator.OwnedIR
set_option maxRecDepth 100000
set_option cbv.maxSteps 20000000
set_option maxHeartbeats 0
private def freshTickets : List UInt64 := ownedTicket% {original}
private def ownedProgram : Program := ownedPlaceIR% {program} {keep}
private def rawProgram : Intake.J := placeIRJSON% {program}
private def original := {original}
private def letters : List Char := ownedSourceChars% {original}
private def rawSourceYields := Source.tokenize original >>= decodeDelegation
private def rawCompiled := OwnedIR.decodeProgram ticketPatternDepth {keep} rawProgram
private theorem sourceChecked : rawSourceYields = .ok freshTickets := by
  change (Source.tokenize original >>= decodeDelegation) = _
  have raw : original = String.ofList letters := rfl
  rw [raw, Source.tokenize, String.toList_ofList]
  rfl
private theorem programChecked : rawCompiled = .ok ownedProgram := rfl
{correspondence}"#,
            correspondence =
                include_str!("fixtures/lean_extract/owned_delegation_trace.proofs.lean"),
        );
        check_lean(&proof);
    }
}
