//! Chapter 3 opaque-box end-to-end tests for `vesper-syntax` (§3.1–§3.4).
//!
//! Organized into four tiers exercising the public parser and normative LL(2)
//! grammar verification APIs:
//! - Tier 1: Isolated happy-path syntax & LL(2) grammar tests (32 tests across 6 features)
//! - Tier 2: Malformed & boundary syntax tests (27 tests across 5 features; graceful errors, lossless CST, zero panics)
//! - Tier 3: Pairwise syntax combination tests (6 tests)
//! - Tier 4: Realistic multi-feature Chapter 3 Vesper programs (5 end-to-end programs)

use rowan::SyntaxKind;
use vesper_syntax::ast::{Item, Mode};
use vesper_syntax::ll2_grammar::{LOOKAHEAD_K, START_SYMBOL, Symbol, normative_ll2_grammar};
use vesper_syntax::parser::{
    DECL_MODE_SPEC, GENERIC_MODE_AXIS, GHOST_ARG_MODIFIER, GHOST_DECL_MODIFIER, GHOST_EXPRESSION,
    GHOST_INDEX_ARGUMENT, GHOST_INDEX_BINDER, GHOST_LET_MODIFIER, GHOST_MEASURE,
    GHOST_TYPE_MODIFIER, Parse, TYPE_MODE_SPEC, parse, parse_for_tests,
};

const EXPECTED_LL2_LOOKAHEAD: usize = 2;
const EXPECTED_MODE_AXIS_TERMINALS: [&str; 9] = [
    "copy",
    "affine",
    "linear",
    "portable",
    "pinned",
    "uncontended",
    "contended",
    "unordered",
    "lifo",
];
const INTEGRATED_PROGRAM_ITEMS: usize = 9;

fn assert_parses_clean(source: &str) -> Parse {
    let parsed = parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "expected clean parse for:\n{source}\ngot diagnostics: {:#?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch"
    );
    parsed
}

fn assert_parses_clean_with_tests(source: &str) -> Parse {
    let parsed = parse_for_tests(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "expected clean test parse for:\n{source}\ngot diagnostics: {:#?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch"
    );
    parsed
}

fn assert_parse_errors_gracefully(source: &str) -> Parse {
    let parsed = parse(source);
    assert!(
        !parsed.diagnostics.is_empty(),
        "expected parse diagnostics for malformed source:\n{source}"
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST preservation failed on malformed input"
    );
    parsed
}

fn has_cst_kind(parsed: &Parse, kind: SyntaxKind) -> bool {
    parsed.syntax().descendants().any(|n| n.kind() == kind)
}

// ============================================================================
// Tier 1: Isolated Happy-Path Tests (32 tests across 6 features)
// ============================================================================

// --- Feature A: 4-Axis Leading Qualifiers (6 tests) ---

#[test]
fn t1_qualifiers_linear_lifo_struct() {
    let parsed = assert_parses_clean("linear + lifo struct IrqGuard { saved_psr: u64 }");
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt)) if adt.name == "IrqGuard" && adt.mode == Mode::Linear
    ));
}

#[test]
fn t1_qualifiers_pinned_uncontended_struct() {
    let parsed = assert_parses_clean("pinned + uncontended struct SlotArena { root: u64 }");
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt)) if adt.name == "SlotArena"
    ));
}

#[test]
fn t1_qualifiers_all_four_axes_copy_struct() {
    let parsed = assert_parses_clean(
        "copy + portable + uncontended + unordered struct ScalarPod { v: u64 }",
    );
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt)) if adt.name == "ScalarPod" && adt.mode == Mode::Copy
    ));
}

#[test]
fn t1_qualifiers_all_four_axes_affine_enum() {
    let parsed = assert_parses_clean(
        "affine + pinned + contended + unordered enum SharedState { Idle, Active(u64) }",
    );
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt)) if adt.name == "SharedState" && adt.mode == Mode::Affine
    ));
}

#[test]
fn t1_qualifiers_pub_copy_enum_and_linear_struct() {
    let parsed = assert_parses_clean(
        "pub copy enum Option[T] { None, Some(T) }\nlinear struct WriteTxn { id: u64 }",
    );
    assert_eq!(parsed.module.items.len(), 2);
}

#[test]
fn t1_qualifiers_four_axis_effect_decl() {
    let parsed = assert_parses_clean("pinned + contended effect ShardIo { fn ping() -> u64; }");
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
}

// --- Feature B: Field @@ Overrides (5 tests) ---

#[test]
fn t1_field_override_single_axis_copy() {
    let parsed = assert_parses_clean("struct WrapCopy { ticket: Ticket @@ copy }");
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt))
            if adt.name == "WrapCopy"
                && adt
                    .variants
                    .first()
                    .and_then(|v| v.fields.first())
                    .and_then(|f| f.modality)
                    == Some(Mode::Copy)
    ));
}

#[test]
fn t1_field_override_multi_axis_linear_portable() {
    let parsed = assert_parses_clean("struct WrapMulti { ticket: Ticket @@ linear + portable }");
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
}

#[test]
fn t1_field_override_affine_pinned() {
    let parsed = assert_parses_clean("struct WrapPinned { data: u64 @@ affine + pinned }");
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
}

#[test]
fn t1_field_override_all_four_axes() {
    let parsed = assert_parses_clean(
        "struct WrapAllFour { slot: u64 @@ linear + portable + uncontended + unordered }",
    );
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
}

#[test]
fn t1_field_override_mixed_leading_and_at_at_fields() {
    let parsed = assert_parses_clean(
        "struct MixedFields { pub hot copy count: u64, ticket: Ticket @@ linear + contended, pub ghost perm: DmaSlotPerm }",
    );
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
}

// --- Feature C: Generic Modal Bounds (5 tests) ---

#[test]
fn t1_generic_bound_mod_copy() {
    let parsed = assert_parses_clean("struct BoxCopy[T: mod copy] { val: T }");
    assert!(matches!(
        parsed.module.items.first(),
        Some(Item::Adt(adt))
            if adt.name == "BoxCopy"
                && adt.generics.first().map(|g| g.bound) == Some(Mode::Copy)
    ));
}

#[test]
fn t1_generic_bound_mod_portable_uncontended() {
    let parsed =
        assert_parses_clean("struct BoxPortable[T: mod portable + uncontended] { val: T }");
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

#[test]
fn t1_generic_bound_mod_linear_unordered() {
    let parsed = assert_parses_clean("struct BoxLinear[T: mod linear + unordered] { val: T }");
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

#[test]
fn t1_generic_bound_fn_portable_uncontended() {
    let parsed =
        assert_parses_clean("fn transfer[T: portable + uncontended](sink x: T) -> T { x }");
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

#[test]
fn t1_generic_bound_mixed_modal_and_trait_bounds() {
    let parsed = assert_parses_clean(
        "fn ordered_eq[T: copy + Ord + portable](in a: T, in b: T) -> bool { true }",
    );
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

// --- Feature D: Capsule[T] Type, Capsule::seal, Capsule::open (5 tests) ---

#[test]
fn t1_capsule_seal_fn() {
    let _parsed = assert_parses_clean(
        "fn seal_arena(sink a: SlotArena) -> Capsule[SlotArena] { Capsule::seal(sink a) }",
    );
}

#[test]
fn t1_capsule_open_fn() {
    let _parsed = assert_parses_clean(
        "fn open_arena(sink c: Capsule[SlotArena]) -> SlotArena { Capsule::open(sink c) }",
    );
}

#[test]
fn t1_capsule_as_struct_field() {
    let _parsed = assert_parses_clean("struct WorkerMsg { payload: Capsule[SlotArena], tag: u64 }");
}

#[test]
fn t1_capsule_generic_seal_helper() {
    let _parsed = assert_parses_clean(
        "fn generic_capsule[T: pinned + uncontended](sink x: T) -> Capsule[T] { Capsule::seal(sink x) }",
    );
}

#[test]
fn t1_capsule_seal_and_open_roundtrip() {
    let _parsed = assert_parses_clean(
        "fn roundtrip(sink a: SlotArena) -> SlotArena { let c: Capsule[SlotArena] = Capsule::seal(sink a); Capsule::open(sink c) }",
    );
}

// --- Feature E: @0 & ghost Syntax + Refinement Indices (6 tests) ---

#[test]
fn t1_ghost_linear_struct_with_index_binder() {
    let parsed = assert_parses_clean("ghost linear struct DmaSlotPerm[@slot: u32] {}");
    assert!(has_cst_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
}

#[test]
fn t1_zero_presence_linear_struct_decl() {
    let parsed = assert_parses_clean("@0 linear struct ZeroPerm[@idx: u64] {}");
    assert!(has_cst_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
}

#[test]
fn t1_ghost_and_zero_lets_params_and_return_type() {
    let parsed = assert_parses_clean(
        "fn slice_len[@len: u64](in s: Slice[u8, @len], ghost p: DmaSlotPerm[@0]) -> @0 u64 { let ghost x = @0 0; let @0 y: u64 = ghost 1; @0 x }",
    );
    assert!(has_cst_kind(&parsed, GHOST_TYPE_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_EXPRESSION));
}

#[test]
fn t1_ghost_and_zero_call_arguments() {
    let parsed =
        assert_parses_clean("fn pass_ghost(ghost p: DmaSlotPerm[@0]) { consume(ghost p, @0 p); }");
    assert!(has_cst_kind(&parsed, GHOST_ARG_MODIFIER));
}

#[test]
fn t1_ghost_refinement_index_expression_arg() {
    let parsed =
        assert_parses_clean("fn expr_index[@n: u64](in s: Slice[u8, @(n + 1)]) -> u64 { 0 }");
    assert!(has_cst_kind(&parsed, GHOST_INDEX_ARGUMENT));
}

#[test]
fn t1_ghost_proof_fn_and_ghost_measure() {
    let parsed = assert_parses_clean(
        "@proof fn pure_lemma(in x: u64) -> u64 { x }\nghost measure depth(in t: Tree) -> u64 { 0 }",
    );
    assert!(has_cst_kind(&parsed, GHOST_MEASURE));
}

// --- Feature F: Normative LL(2) Grammar Verification (5 tests) ---

#[test]
fn t1_ll2_normative_grammar_is_valid_with_zero_conflicts() {
    assert_eq!(LOOKAHEAD_K, EXPECTED_LL2_LOOKAHEAD);
    let grammar = normative_ll2_grammar();
    assert_eq!(grammar.start, START_SYMBOL);
    let report = grammar.verify_ll2();
    assert!(
        report.is_valid_ll2(),
        "normative LL(2) grammar must have 0 conflicts and 0 unreachable/undefined/unproductive symbols: {report:#?}"
    );
    assert!(report.undefined_nonterminals.is_empty());
    assert!(report.unreachable_nonterminals.is_empty());
    assert!(report.unproductive_nonterminals.is_empty());
    assert!(report.conflicts.is_empty());
}

#[test]
fn t1_ll2_mode_axis_contains_all_nine_chapter3_terminals() {
    let grammar = normative_ll2_grammar();
    let mut terminals = Vec::new();
    for prod in &grammar.productions {
        if prod.lhs == "ModeAxis" || prod.lhs == "UsageMode" {
            for sym in &prod.rhs {
                if let Symbol::Terminal(term) = sym {
                    terminals.push(*term);
                }
            }
        }
    }
    for expected in EXPECTED_MODE_AXIS_TERMINALS {
        assert!(
            terminals.contains(&expected),
            "missing Chapter 3 mode terminal `{expected}` in ModeAxis/UsageMode"
        );
    }
}

#[test]
fn t1_ll2_mode_spec_supports_plus_separated_axes() {
    let grammar = normative_ll2_grammar();
    let has_mode_spec = grammar.productions.iter().any(|p| {
        p.lhs == "ModeSpec"
            && p.rhs
                == vec![
                    Symbol::NonTerminal("ModeAxis"),
                    Symbol::NonTerminal("ModeSpecTail"),
                ]
    });
    let has_plus_tail = grammar.productions.iter().any(|p| {
        p.lhs == "ModeSpecTail"
            && p.rhs
                == vec![
                    Symbol::Terminal("+"),
                    Symbol::NonTerminal("ModeAxis"),
                    Symbol::NonTerminal("ModeSpecTail"),
                ]
    });
    assert!(has_mode_spec);
    assert!(has_plus_tail);
}

#[test]
fn t1_ll2_grammar_contains_param_bound_and_at_at_and_refinement_binders() {
    let grammar = normative_ll2_grammar();
    let has_mod_bound = grammar
        .productions
        .iter()
        .any(|p| p.lhs == "ParamBound" && p.rhs.first() == Some(&Symbol::Terminal("mod")));
    let has_at_at = grammar
        .productions
        .iter()
        .any(|p| p.lhs == "AtAtModeOpt" && p.rhs.first() == Some(&Symbol::Terminal("@@")));
    let has_refinement_param = grammar
        .productions
        .iter()
        .any(|p| p.lhs == "TypeParam" && p.rhs.first() == Some(&Symbol::Terminal("@")));
    assert!(has_mod_bound);
    assert!(has_at_at);
    assert!(has_refinement_param);
}

#[test]
fn t1_ll2_grammar_contains_ghost_item_and_let_ghost_productions() {
    let grammar = normative_ll2_grammar();
    let nts = grammar.nonterminals();
    assert!(nts.contains("GhostItem"));
    assert!(nts.contains("GhostOpt"));
    assert!(nts.contains("LetStmt"));

    let has_ghost_struct = grammar
        .productions
        .iter()
        .any(|p| p.lhs == "GhostItem" && p.rhs.first() == Some(&Symbol::Terminal("struct")));
    let has_ghost_measure = grammar
        .productions
        .iter()
        .any(|p| p.lhs == "GhostItem" && p.rhs.first() == Some(&Symbol::Terminal("measure")));
    let has_let_ghost = grammar.productions.iter().any(|p| {
        p.lhs == "LetStmt"
            && p.rhs.len() >= 2
            && p.rhs[0] == Symbol::Terminal("let")
            && p.rhs[1] == Symbol::NonTerminal("GhostOpt")
    });
    assert!(has_ghost_struct);
    assert!(has_ghost_measure);
    assert!(has_let_ghost);
}

// ============================================================================
// Tier 2: Boundary & Malformed Syntax Tests (27 tests across 5 features)
// ============================================================================

// --- Feature A: 4-Axis Leading Qualifiers (5 negative tests) ---

#[test]
fn t2_qualifiers_duplicate_axis_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("linear + linear struct Dup {}");
}

#[test]
fn t2_qualifiers_trailing_plus_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("linear + struct TrailingPlus {}");
}

#[test]
fn t2_qualifiers_unknown_axis_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("linear + bogus struct UnknownAxis {}");
}

#[test]
fn t2_qualifiers_eof_inside_struct_body_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("linear + lifo struct Unclosed { x: u64");
}

#[test]
fn t2_qualifiers_leading_plus_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("+ linear struct LeadingPlus {}");
}

// --- Feature B: Field @@ Overrides (5 negative tests) ---

#[test]
fn t2_field_override_missing_mode_after_at_at() {
    let _ = assert_parse_errors_gracefully("struct S { x: u64 @@ }");
}

#[test]
fn t2_field_override_trailing_plus_in_at_at() {
    let _ = assert_parse_errors_gracefully("struct S { x: u64 @@ linear + }");
}

#[test]
fn t2_field_override_conflicting_leading_and_at_at() {
    let _ = assert_parse_errors_gracefully("struct S { linear x: u64 @@ copy }");
}

#[test]
fn t2_field_override_duplicate_axis_in_at_at() {
    let _ = assert_parse_errors_gracefully("struct S { x: u64 @@ copy + copy }");
}

#[test]
fn t2_field_override_triple_at_errors_gracefully() {
    let _ = assert_parse_errors_gracefully("struct S { x: u64 @@@ linear }");
}

// --- Feature C: Generic Modal Bounds (5 negative tests) ---

#[test]
fn t2_generic_bound_duplicate_usage_axis() {
    let _ = assert_parse_errors_gracefully("struct S[T: copy + linear] { x: T }");
}

#[test]
fn t2_generic_bound_missing_mode_after_mod() {
    let _ = assert_parse_errors_gracefully("struct S[T: mod] { x: T }");
}

#[test]
fn t2_generic_bound_trailing_plus_after_mod_axis() {
    let _ = assert_parse_errors_gracefully("struct S[T: mod copy +] { x: T }");
}

#[test]
fn t2_generic_bound_empty_bound_list() {
    let _ = assert_parse_errors_gracefully("struct S[T: ] { x: T }");
}

#[test]
fn t2_generic_bound_numeric_literal_after_mod() {
    let _ = assert_parse_errors_gracefully("struct S[T: mod 123] { x: T }");
}

// --- Feature D: Capsule[T] & seal/open (5 negative tests) ---

#[test]
fn t2_capsule_unclosed_type_arg_bracket() {
    let _ = assert_parse_errors_gracefully("fn f(x: Capsule[SlotArena) {}");
}

#[test]
fn t2_capsule_malformed_type_arg_list() {
    let _ = assert_parse_errors_gracefully("fn f(x: Capsule[SlotArena, ,]) {}");
}

#[test]
fn t2_capsule_missing_method_name_after_path_sep() {
    let _ = assert_parse_errors_gracefully("fn f(sink a: SlotArena) { Capsule::(sink a); }");
}

#[test]
fn t2_capsule_missing_operand_after_sink() {
    let _ = assert_parse_errors_gracefully("fn f(sink a: SlotArena) { Capsule::seal(sink ); }");
}

#[test]
fn t2_capsule_malformed_call_argument_list() {
    let _ = assert_parse_errors_gracefully("fn f(sink a: SlotArena) { Capsule::open(a, ,); }");
}

// --- Feature E: @0 & ghost Syntax (7 negative tests) ---

#[test]
fn t2_ghost_wrong_keyword_order_ghost_let() {
    let _ = assert_parse_errors_gracefully("fn f() { ghost let x = 1; }");
}

#[test]
fn t2_ghost_non_primitive_refinement_index_type() {
    let parsed = assert_parse_errors_gracefully("struct Bad[@n: CustomType] {}");
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.message.contains("primitive refinement index type")),
        "unexpected diagnostics: {:#?}",
        parsed.diagnostics
    );
}

#[test]
fn t2_ghost_missing_refinement_index_name() {
    let _ = assert_parse_errors_gracefully("struct Bad[@: u64] {}");
}

#[test]
fn t2_ghost_unclosed_index_expr_arg() {
    let _ = assert_parse_errors_gracefully("fn f(in s: Slice[u8, @(]) {}");
}

#[test]
fn t2_ghost_eof_after_ghost_struct() {
    let _ = assert_parse_errors_gracefully("ghost struct");
}

#[test]
fn t2_ghost_missing_pattern_after_let_zero() {
    let _ = assert_parse_errors_gracefully("fn f() { let @0 = 1; }");
}

#[test]
fn t2_ghost_measure_missing_in_param() {
    let parsed = assert_parse_errors_gracefully("ghost measure bad(x: u64) -> u64 { 0 }");
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.message.contains("'in' parameter")),
        "unexpected diagnostics: {:#?}",
        parsed.diagnostics
    );
}

// ============================================================================
// Tier 3: Pairwise Syntax Combinations (6 tests)
// ============================================================================

#[test]
fn t3_combo_ghost_four_axis_struct_with_index_binder() {
    let parsed = assert_parses_clean(
        "pub ghost linear + lifo struct DmaGuard[@slot: u32] { ghost id: u32 }",
    );
    assert!(has_cst_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
}

#[test]
fn t3_combo_four_axis_struct_with_modal_bound_and_at_at_field() {
    let parsed = assert_parses_clean(
        "pinned + uncontended struct ArenaBox[T: mod portable + uncontended] { inner: T @@ linear + portable }",
    );
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
}

#[test]
fn t3_combo_capsule_seal_with_pinned_struct_and_let_annotation() {
    let _parsed = assert_parses_clean(
        "pinned + uncontended struct SlotArena { root: u64 }\nfn handoff(sink a: SlotArena) -> Capsule[SlotArena] { let cap: Capsule[SlotArena] = Capsule::seal(sink a); cap }",
    );
}

#[test]
fn t3_combo_ghost_lets_and_refinement_slice_indices() {
    let parsed = assert_parses_clean(
        "fn split_buf[@len: u64](in buf: Slice[u8, @(len + 1)], @0 perm: DmaSlotPerm[@0]) -> ghost u64 { let @0 next: u64 = @0 (1 + 2); ghost next }",
    );
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_ARGUMENT));
    assert!(has_cst_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_EXPRESSION));
}

#[test]
fn t3_combo_post_type_mode_spec_with_effects_and_ghost_param() {
    let parsed = assert_parses_clean(
        "fn run[T: mod linear + unordered](ghost p: DmaSlotPerm[@0], sink x: T @ linear + portable) -> T @ linear + portable eff [Fail[u32]] { x }",
    );
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GHOST_TYPE_MODIFIER));
}

#[test]
fn t3_combo_copy_enum_mode_crossing_match_with_ghost_witness() {
    let parsed = assert_parses_clean(
        "pub copy enum Option[T] { None, Some(T) }\nlinear struct WriteTxn { id: u64 }\nfn unwrap_or_zero(sink opt: Option[WriteTxn], @0 witness: u64) -> u64 { let ghost w = @0 witness; match opt { Option::Some(txn) => txn.id, Option::None => 0 } }",
    );
    assert!(has_cst_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_EXPRESSION));
}

// ============================================================================
// Tier 4: Realistic Multi-Feature Chapter 3 Vesper Programs (5 programs)
// ============================================================================

#[test]
fn t4_program_hardware_irq_guard_and_nested_watermark_lifo_driver() {
    let source = r#"linear + lifo struct IrqGuard { saved_psr: u64 }
linear + lifo struct Watermark { offset: u64 }

fn release_watermark(sink w: Watermark) -> u64 {
    let Watermark { offset } = w;
    offset
}

fn release_irq(sink g: IrqGuard) -> u64 {
    let IrqGuard { saved_psr } = g;
    saved_psr
}

fn critical_section() -> u64 {
    let irq = IrqGuard { saved_psr: 1 };
    let mark = Watermark { offset: 2 };
    let a = release_watermark(sink mark);
    let b = release_irq(sink irq);
    a +% b
}

test {
    fn test_critical_section_lifo() -> bool {
        let result = critical_section();
        result == 3
    }
}
"#;
    let parsed = assert_parses_clean_with_tests(source);
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
}

#[test]
fn t4_program_cyclic_slot_arena_and_capsule_cross_shard_handoff() {
    let source = r#"pinned + uncontended struct SlotArena {
    root: u64,
    count: u64,
}

struct SlotHandle {
    index: u64,
}

fn seal_and_send[T: mod portable + uncontended](sink payload: T) -> T {
    payload
}

fn handoff_arena(sink arena: SlotArena) -> Capsule[SlotArena] {
    let cap: Capsule[SlotArena] = Capsule::seal(sink arena);
    seal_and_send(sink cap)
}

fn receive_and_open(sink cap: Capsule[SlotArena]) -> u64 {
    let arena = Capsule::open(sink cap);
    arena.root
}
"#;
    let parsed = assert_parses_clean(source);
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

#[test]
fn t4_program_polymorphic_mode_crossing_container_suite() {
    let source = r#"pub copy enum Option[T] {
    None,
    Some(T),
}

affine struct BufferPoolSlice {
    ptr: u64,
    len: u64,
}

linear struct WriteTxn {
    id: u64,
}

struct TicketBox {
    ticket: WriteTxn @@ linear + portable,
}

fn dup_copy[T: mod copy](x: T) -> T {
    x
}

fn forward_portable[T: mod portable + uncontended](sink x: T) -> T {
    x
}

fn consume_linear[T: mod linear + unordered](sink x: T) -> T {
    x
}
"#;
    let parsed = assert_parses_clean(source);
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
}

#[test]
fn t4_program_dma_ring_buffer_with_ghost_capability_witnesses() {
    let source = r#"pub ghost linear struct DmaSlotPerm[@slot: u32] {}

struct Slice[T, @len: u64] {
    ptr: u64,
}

@proof fn valid_slot(in idx: u32) -> bool {
    true
}

ghost measure ring_depth(in x: u64) -> u64 {
    x
}

fn discharge(ghost perm: DmaSlotPerm[@0]) {}

fn submit_dma[@len: u64](in buf: Slice[u8, @len], ghost perm: DmaSlotPerm[@0]) -> u64 {
    let ghost tag: u64 = @0 1;
    let @0 checked: u64 = ghost 2;
    discharge(ghost perm);
    buf.ptr
}
"#;
    let parsed = assert_parses_clean(source);
    assert!(has_cst_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
    assert!(has_cst_kind(&parsed, GHOST_MEASURE));
    assert!(has_cst_kind(&parsed, GHOST_TYPE_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_ARG_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_EXPRESSION));
}

#[test]
fn t4_program_full_chapter3_integrated_kernel_subsystem() {
    let source = r#"pub copy enum Option[T] {
    None,
    Some(T),
}

pinned + uncontended struct SlotArena {
    root: u64,
}

linear + lifo struct IrqGuard {
    saved_psr: u64,
}

struct TicketWrap {
    id: u64 @@ linear + portable,
}

pub ghost linear struct DmaSlotPerm[@slot: u32] {}

struct Slice[T, @len: u64] {
    ptr: u64,
}

fn send_portable[T: mod portable + uncontended](sink x: T) -> T {
    x
}

fn release_irq(sink g: IrqGuard) -> u64 {
    let IrqGuard { saved_psr } = g;
    saved_psr
}

fn kernel_step[@len: u64](
    in buf: Slice[u8, @len],
    sink arena: SlotArena,
    ghost perm: DmaSlotPerm[@0],
) -> u64 {
    let irq = IrqGuard { saved_psr: 42 };
    let cap: Capsule[SlotArena] = Capsule::seal(sink arena);
    let moved = send_portable(sink cap);
    let opened = Capsule::open(sink moved);
    let ghost p_ref = @0 0;
    let _ = release_irq(sink irq);
    opened.root +% buf.ptr
}
"#;
    let parsed = assert_parses_clean(source);
    assert_eq!(parsed.module.items.len(), INTEGRATED_PROGRAM_ITEMS);
    assert!(has_cst_kind(&parsed, DECL_MODE_SPEC));
    assert!(has_cst_kind(&parsed, TYPE_MODE_SPEC));
    assert!(has_cst_kind(&parsed, GENERIC_MODE_AXIS));
    assert!(has_cst_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_INDEX_BINDER));
    assert!(has_cst_kind(&parsed, GHOST_TYPE_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_cst_kind(&parsed, GHOST_EXPRESSION));
}
