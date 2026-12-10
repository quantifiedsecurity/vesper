//! The macro programs of the root forge tests (tests/forge_authority.rs,
//! forge_lower.rs, forge_tuples.rs, #7079), as `vesper forge` cases.
//!
//! Those tests called the Rust compiler's `forge_frontend` library with a
//! program and asserted on the Rust structures it returned, so they leave
//! with the Rust compiler. What they decided about each program is visible in
//! the shipped command's answer: the stage that refused it (`check`'s
//! `rejected` JSON names it), the diagnostic codes and messages, the
//! expanded source and its source map. `cli_front` runs `forge check`,
//! `expand`, `lean` and `migrate` over each program (and each grant policy)
//! and compares the Rust-free `vesper` with the answers recorded from the
//! Rust compiler (goldens/cli_front/helper-forge-programs.answers).
//!
//! Each constant below names the Rust test it came from. A grant `(label,
//! macro, effects, ceiling)` is the policy file
//! `{"macro_emits":[{"name":macro,"effects":effects}],"caller_ceiling":ceiling}`:
//! the Rust tests built the same `MacroPolicy` and `CallerCeiling` by hand.

/// One grant policy: what a macro may emit and what its callers may hold.
pub struct Grant {
    pub label: &'static str,
    pub macro_name: &'static str,
    pub emits: &'static [&'static str],
    pub ceiling: &'static [&'static str],
}

/// A program and the grants it also runs under (besides the default policy).
pub struct Program {
    pub name: &'static str,
    pub source: &'static str,
    pub grants: &'static [Grant],
}

const fn plain(name: &'static str, source: &'static str) -> Program {
    Program {
        name,
        source,
        grants: &[],
    }
}

const fn granted(name: &'static str, source: &'static str, grants: &'static [Grant]) -> Program {
    Program {
        name,
        source,
        grants,
    }
}

/// `Log` is emitted by the macro and held by the caller.
const LOG_ALLOWED: Grant = Grant {
    label: "log_allowed",
    macro_name: "make",
    emits: &["Log"],
    ceiling: &["Log"],
};
/// `Log` is held by the caller but the macro may emit nothing.
const LOG_NOT_EMITTED: Grant = Grant {
    label: "log_not_emitted",
    macro_name: "make",
    emits: &[],
    ceiling: &["Log"],
};
const FAIL_ALLOWED: Grant = Grant {
    label: "fail_allowed",
    macro_name: "make",
    emits: &["Fail"],
    ceiling: &["Fail"],
};
const FAIL_NOT_EMITTED: Grant = Grant {
    label: "fail_not_emitted",
    macro_name: "make",
    emits: &[],
    ceiling: &["Fail"],
};
const WRAP_FAIL_ALLOWED: Grant = Grant {
    label: "fail_allowed",
    macro_name: "wrap",
    emits: &["Fail"],
    ceiling: &["Fail"],
};
const WRAP_FAIL_NOT_EMITTED: Grant = Grant {
    label: "fail_not_emitted",
    macro_name: "wrap",
    emits: &[],
    ceiling: &["Fail"],
};
const EVENT_LOG_ALLOWED: Grant = Grant {
    label: "log_allowed",
    macro_name: "event",
    emits: &["Log"],
    ceiling: &["Log"],
};

pub const PROGRAMS: &[Program] = &[
    // forge_authority: `pair(support, body, result, effects)` is
    // `{support} macro make()->expr{quote{body}} fn main()->result effects {make!()}`.
    //
    // syntax_binding_is_identity_only_and_candidate_mapping_must_match_actual_world
    plain(
        "authority_binding",
        "fn helper()->u64{42} macro make()->expr{quote{helper()}} fn main()->u64 {make!()}\n",
    ),
    // compiler_derived_transitive_smuggling_fails_empty_emits_even_in_privileged_caller
    granted(
        "authority_transitive",
        "effect Log{fn event();} fn hidden()->u64 eff[Log]{Log::event();42} fn middle()->u64 eff[Log]{hidden()} macro make()->expr{quote{middle()}} fn main()->u64 eff[Log] {make!()}\n",
        &[LOG_ALLOWED, LOG_NOT_EMITTED],
    ),
    // both_implicit_failure_sets_are_independent_and_total_wrapping_helpers_are_pure
    granted(
        "authority_both_failures",
        "fn both(in x:i64,in y:i64)->i64 eff[Fail[RuntimeError],Fail[ArithOverflow]]{x/y+1} macro make()->expr{quote{both(41,1)}} fn main()->i64 eff[Fail[RuntimeError],Fail[ArithOverflow]] {make!()}\n",
        &[FAIL_ALLOWED, FAIL_NOT_EMITTED],
    ),
    plain(
        "authority_safe_plus",
        "fn safe()->u64{1+1} macro make()->expr{quote{safe()}} fn main()->u64 {make!()}\n",
    ),
    plain(
        "authority_safe_wrapping",
        "fn safe()->u64{wrapping_add(1,1)} macro make()->expr{quote{safe()}} fn main()->u64 {make!()}\n",
    ),
    // generic_effect_instances_in_helpers_are_concrete_distinct_and_never_global_union_nodes
    plain(
        "authority_generic_effects",
        "copy struct A{} copy struct B{} effect Use[T:mod copy]{fn touch(in x:T);} fn a(in x:A) eff[Use[A]]{Use::touch(in x);} fn b(in x:B) eff[Use[B]]{Use::touch(in x);} macro make()->expr{quote{0}} fn main()->u64 {make!()}\n",
    ),
    // body_changes_with_equal_headers_never_reuse_old_graph_or_source_identity
    granted(
        "authority_body_quiet",
        "effect Log{fn event();} fn helper()->u64 eff[Log]{42} macro make()->expr{quote{helper()}} fn main()->u64 eff[Log] {make!()}\n",
        &[LOG_ALLOWED, LOG_NOT_EMITTED],
    ),
    granted(
        "authority_body_logs",
        "effect Log{fn event();} fn helper()->u64 eff[Log]{Log::event();42} macro make()->expr{quote{helper()}} fn main()->u64 eff[Log] {make!()}\n",
        &[LOG_ALLOWED, LOG_NOT_EMITTED],
    ),
    // recursion_static_ir_edges_are_bounded_and_not_inferred_from_world_calls_values
    granted(
        "authority_recursion",
        "effect Log{fn event();} fn looped(in n:u64)->u64 eff[Log]{if n==0{Log::event();0}else{looped(wrapping_sub(n,1))}} macro make()->expr{quote{looped(1)}} fn main()->u64 eff[Log] {make!()}\n",
        &[LOG_ALLOWED, LOG_NOT_EMITTED],
    ),
    // unsupported_higher_order_generics_and_function_aliases_refuse_before_graph_publication
    plain(
        "authority_unsupported_generic",
        "fn helper[T:mod copy](in x:T)->T{x} macro make()->expr{quote{0}} fn main()->u64 {make!()}\n",
    ),
    plain(
        "authority_unsupported_fn_param",
        "fn helper(sink f:fn()->u64)->u64{f()} macro make()->expr{quote{0}} fn main()->u64 {make!()}\n",
    ),
    plain(
        "authority_unsupported_fn_result",
        "fn helper()->fn()->u64{||42} macro make()->expr{quote{0}} fn main()->u64 {make!()}\n",
    ),
    plain(
        "authority_unsupported_alias",
        "fn helper()->u64{let alias=other;alias()} fn other()->u64{42} macro make()->expr{quote{0}} fn main()->u64 {make!()}\n",
    ),
    // source_and_postcheck_limits_fail_without_partial_bundle_and_stage_budget_is_shared
    // (the same program the limits were tried on; the limits themselves are
    // the Rust library's)
    plain(
        "authority_limits_program",
        "fn helper()->u64{42} macro make()->expr{quote{helper()}} fn main()->u64 {make!()}\n",
    ),
    // forge_lower: each source is the program of one test.
    //
    // generated_and_caller_locals_are_alpha_renamed_by_distinct_binder_identity
    plain(
        "lower_alpha_rename",
        "macro keep($x:expr)->expr{quote{{let tmp=0;$x}}} fn main()->i64{let tmp=42;keep!(tmp)}\n",
    ),
    // global_defid_is_not_captured_by_callers_same_spelling
    plain(
        "lower_global_not_captured",
        "macro answer()->expr{quote{helper()}} fn helper()->i64{42} fn main()->i64{let helper=0;answer!()}\n",
    ),
    // own_initializer_uses_outer_identity_and_fresh_names_avoid_all_source_globals
    plain(
        "lower_fresh_names",
        "macro keep($x:expr)->expr{quote{{let x=$x;x}}} fn __forge_local_0()->i64{99} fn main()->i64{let __forge_local_1=42;let x=__forge_local_1;keep!(x)}\n",
    ),
    // trailing_semicolon_and_empty_block_unit_semantics_are_preserved
    plain(
        "lower_unit_semicolon",
        "macro unit()->expr{quote{{42;}}} fn main(){unit!()}\n",
    ),
    plain(
        "lower_unit_empty_block",
        "macro unit()->expr{quote{{}}} fn main(){unit!()}\n",
    ),
    plain(
        "lower_unit_argument_block",
        "macro keep($x:expr)->expr{quote{$x}} fn main(){keep!({42;});}\n",
    ),
    plain(
        "lower_block_value",
        "macro answer()->expr{quote{{42}}} fn main()->i64{answer!()}\n",
    ),
    // integer_bool_and_string_values_come_from_actual_ast_literals
    plain(
        "lower_literal_hex",
        "macro literal()->expr{quote{0x2_a}} fn main()->i64{literal!()}\n",
    ),
    plain(
        "lower_literal_bool",
        "macro literal()->expr{quote{true}} fn main()->bool{literal!()}\n",
    ),
    plain(
        "lower_literal_string",
        "macro literal()->expr{quote{\"é\\n\\u{1F600}\"}} fn main()->String{literal!()}\n",
    ),
    // repeated_source_argument_has_unique_real_positions_and_shared_original_origin
    plain(
        "lower_repeated_linear_argument",
        "macro twice($x:expr)->expr{quote{{consume($x);consume($x);}}} linear struct Tx{} fn make()->Tx{Tx{}} fn consume(sink tx:Tx){let Tx{}=tx;} fn main(){let tx=make();twice!(tx)}\n",
    ),
    // foreign_host_source_and_resource_failures_return_no_partial_lowered_body,
    // shape_comparison_ignores_positions_but_rejects_semantic_changes and
    // reported_work_is_exact_and_can_be_shared_across_body_calls
    plain(
        "lower_keep_value",
        "macro keep($x:expr)->expr{quote{{let value=$x;value}}} fn main()->i64{keep!(42)}\n",
    ),
    plain(
        "lower_keep_other_value",
        "macro keep($x:expr)->expr{quote{{let value=$x;value}}} fn main()->i64{keep!(43)}\n",
    ),
    plain(
        "lower_shape_local_helper",
        "macro keep($x:expr)->expr{quote{{let local=$x;helper(local)}}} fn helper(in value:i64)->i64{value} fn main()->i64{keep!(42)}\n",
    ),
    // qualified_effect_defid_preserves_the_actual_core_operation_path
    granted(
        "lower_qualified_effect",
        "effect Log{fn event();} macro event()->expr{quote{Log::event()}} fn main() eff[Log]{event!()}\n",
        &[EVENT_LOG_ALLOWED],
    ),
    // forge_tuples
    //
    // unit_group_singleton_multiple_and_nested_tuples_have_actual_distinct_asts
    plain(
        "tuples_unit",
        "macro value()->expr{quote{()}} fn target()->(){value!()}\n",
    ),
    plain(
        "tuples_group",
        "macro value()->expr{quote{(42)}} fn target()->i64{value!()}\n",
    ),
    plain(
        "tuples_singleton",
        "macro value()->expr{quote{(42,)}} fn target()->(i64,){value!()}\n",
    ),
    plain(
        "tuples_pair",
        "macro value()->expr{quote{(1,42,)}} fn target()->(i64,i64){value!()}\n",
    ),
    plain(
        "tuples_nested_string",
        "macro value()->expr{quote{((),(42,),\"comma, (λ)\")}} fn target()->((),(i64,),String){value!()}\n",
    ),
    // tuple_slots_and_plain_parameter_identities_survive_repeated_splicing
    plain(
        "tuples_repeat_slots",
        "// 🦀 λ\nmacro repeat($x:expr)->expr{quote{($x,$x)}} fn target(in n:i64)->((i64,i64),(i64,i64)){repeat!((n,42))}\n",
    ),
    // tuple_elements_keep_definition_globals_and_separate_block_scopes
    plain(
        "tuples_definition_globals",
        "macro values()->expr{quote{({let helper=0;helper},helper())}} fn helper()->i64{42} fn target(in helper:i64)->(i64,i64){values!()}\n",
    ),
    plain(
        "tuples_escaped_block_local",
        "macro keep($x:expr)->expr{quote{$x}} fn target()->(i64,i64){keep!(({let hidden=1;hidden},hidden))}\n",
    ),
    // generated_calls_inside_nested_tuples_cannot_hide_current_effects
    granted(
        "tuples_nested_effect_wrapping",
        "macro wrap($x:expr)->expr{quote{((helper($x),),())}} fn helper(in n:u64)->u64 eff[Fail[ArithOverflow]]{wrapping_add(n,1)} fn target(in n:u64)->((u64,),()) eff[Fail[ArithOverflow]]{wrap!(n)}\n",
        &[WRAP_FAIL_ALLOWED, WRAP_FAIL_NOT_EMITTED],
    ),
    granted(
        "tuples_nested_effect_overflow",
        "macro wrap($x:expr)->expr{quote{((helper($x),),())}} fn helper(in n:u64)->u64 eff[Fail[ArithOverflow]]{n+1} fn target(in n:u64)->((u64,),()) eff[Fail[ArithOverflow]]{wrap!(n)}\n",
        &[WRAP_FAIL_ALLOWED, WRAP_FAIL_NOT_EMITTED],
    ),
    // effectful_caller_tuple_slots_keep_source_origin_instead_of_macro_authority
    granted(
        "tuples_caller_effect_slot",
        "macro wrap($x:expr)->expr{quote{($x,)}} fn helper(in n:u64)->u64 eff[Fail[ArithOverflow]]{n+1} fn target(in n:u64)->(u64,) eff[Fail[ArithOverflow]]{wrap!(helper(n))}\n",
        &[WRAP_FAIL_ALLOWED, WRAP_FAIL_NOT_EMITTED],
    ),
    // real_checker_preserves_linear_tuple_product_modes_and_field_types
    plain(
        "tuples_linear_product",
        "linear struct Ticket{} macro build($x:expr)->expr{quote{($x,42)}} fn target(sink ticket:Ticket)->(Ticket,i64){build!(ticket)} fn consume(sink pair:(Ticket,i64))->i64{let (ticket,n)=pair;let Ticket{}=ticket;n} fn main()->i64{consume(target(Ticket{}))}\n",
    ),
    plain(
        "tuples_linear_twice",
        "linear struct Ticket{} macro twice($x:expr)->expr{quote{($x,$x)}} fn target(sink ticket:Ticket)->(Ticket,Ticket){twice!(ticket)}\n",
    ),
    plain(
        "tuples_linear_discard",
        "linear struct Ticket{} macro discard($x:expr)->expr{quote{()}} fn target(sink ticket:Ticket)->(){discard!(ticket)}\n",
    ),
    plain(
        "tuples_field_type_mismatch",
        "macro bad()->expr{quote{(true,42)}} fn target()->(i64,i64){bad!()}\n",
    ),
    // tuple_arity_is_not_the_macro_parameter_limit
    plain(
        "tuples_arity_ten",
        "macro values()->expr{quote{(0,1,2,3,4,5,6,7,8,42)}} fn target()->(i64,i64,i64,i64,i64,i64,i64,i64,i64,i64){values!()}\n",
    ),
    // malformed_deep_and_tight_output_tuples_never_return_partial_artifacts
    plain(
        "tuples_malformed_empty_comma",
        "macro value()->expr{quote{(,)}} fn target(){value!()}\n",
    ),
    plain(
        "tuples_malformed_double_comma",
        "macro value()->expr{quote{(1,,2)}} fn target(){value!()}\n",
    ),
    plain(
        "tuples_malformed_bracket",
        "macro value()->expr{quote{(1,2]}} fn target(){value!()}\n",
    ),
    plain(
        "tuples_malformed_missing_comma",
        "macro value()->expr{quote{(1 2)}} fn target(){value!()}\n",
    ),
    plain(
        "tuples_nested_pair_of_singletons",
        "macro value()->expr{quote{((42,),())}} fn target()->((i64,),()){value!()}\n",
    ),
    // sealed_tuple_lowering_prepays_child_depth_vector_output_and_work_limits
    // and actual_sealed_lowering_reparses_and_matches_real_tuple_checker_asts
    plain(
        "tuples_nested_pairs",
        "macro v()->expr{quote{((1,2),())}} fn target()->((i64,i64),()){v!()}\n",
    ),
    plain(
        "tuples_sealed_repeat",
        "macro v($x:expr)->expr{quote{($x,$x)}} fn target(in x:i64)->(i64,i64){v!(x)}\n",
    ),
    plain(
        "tuples_sealed_tuple_slot",
        "macro v($x:expr)->expr{quote{($x,)}} fn target(in x:(i64,i64))->((i64,i64),){v!(x)}\n",
    ),
];

/// The 100-deep nested tuple of
/// `malformed_deep_and_tight_output_tuples_never_return_partial_artifacts`.
pub const DEEP_NESTING: usize = 100;

/// That test's deep program: `(((…(42,),…),),)` nested [`DEEP_NESTING`] times.
pub fn deep_program() -> String {
    let nested = format!(
        "{}42{}",
        "(".repeat(DEEP_NESTING),
        ",)".repeat(DEEP_NESTING)
    );
    format!("macro value()->expr{{quote{{{nested}}}}} fn target(){{value!()}}\n")
}

/// A grant's policy file.
pub fn policy_text(grant: &Grant) -> String {
    let names = |names: &[&str]| {
        names
            .iter()
            .map(|n| format!("\"{n}\""))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"schema\":\"vesper.forge.policy/1\",\"macro_emits\":[{{\"name\":\"{}\",\"effects\":[{}]}}],\"caller_ceiling\":[{}]}}",
        grant.macro_name,
        names(grant.emits),
        names(grant.ceiling)
    )
}
