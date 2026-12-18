//! Chapter 3 end-to-end compiler conformance tests (§3.1–§3.4).
//!
//! Opaque-box CLI suite exercising `vesper check`, `vesper run`, `vesper build`,
//! and `vesper emit` across four tiers:
//! - Tier 1: Isolated positive conformance (6 tests across §3.1–§3.4, incl. M1 `Capsule::seal` `copy` policy)
//! - Tier 2: Negative conformance with exact diagnostic codes (`E0105`, `E1596`, `E0315`, `E1597`, `E0302`, `E0303`)
//! - Tier 3: Multi-backend native/Wasm compilation, CLIF erasure, and Lean 4 witness retention
//! - Tier 4: Realistic multi-feature end-user Chapter 3 Vesper programs (5 scenarios)

#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;

const DIAG_FIELD_MODE: &str = "E0105";
const DIAG_MODE_OR_CAPSULE: &str = "E1596";
const DIAG_LIFO_ORDER: &str = "E0315";
const DIAG_GHOST_VIOLATION: &str = "E1597";
const DIAG_UNCONSUMED_LINEAR: &str = "E0302";
const DIAG_REUSED_LINEAR: &str = "E0303";

const NEEDLE_MODE_MISMATCH: &str = "incompatible portability, contention or order mode";
const NEEDLE_CAPSULE: &str = "Capsule requires a uniquely owned, isolated transferable graph";
const NEEDLE_GHOST_LEAK: &str = "runtime code cannot observe a ghost value";
const NEEDLE_GHOST_EFFECT: &str = "ghost code must terminate and cannot change runtime state";

const EXPECTED_42: &str = "42";
const EXPECTED_42_EXIT: u64 = 42;
const EXPECTED_3: &str = "3";
const EXPECTED_10: &str = "10";
const WASM_TARGET: &str = "wasm32-wasip2";
const EMIT_CLIF: &str = "clif";
const EMIT_LEAN: &str = "lean";

const CAPSULE_PINNED_PROGRAM: &str = r#"pinned + uncontended struct LocalGraph {
    val: u64,
}

fn transfer[T: mod portable](sink x: T) -> T {
    x
}

fn main() -> u64 {
    let g = LocalGraph { val: 42 };
    let cap: Capsule[LocalGraph] = Capsule::seal(sink g);
    let moved = transfer(sink cap);
    let opened = Capsule::open(sink moved);
    opened.val
}
"#;

const GHOST_WITNESS_PROGRAM: &str = r#"ghost linear struct Witness {
    tag: u64,
}

@proof fn release_witness(sink w: Witness) {
    let Witness { tag } = w;
}

fn step(x: u64) -> u64 {
    let @0 _obs = wrapping_add(x, 1);
    ghost {
        let w = Witness { tag: 1 };
        release_witness(sink w);
    };
    x
}

fn main() -> u64 {
    step(42)
}
"#;

// ============================================================================
// Tier 1: Isolated Positive Conformance (6 tests across §3.1–§3.4)
// ============================================================================

#[test]
fn tier1_four_axis_declarations_and_submoding_accepted() {
    let source = r#"copy struct Pod { v: u64 }
affine struct Buf { v: u64 }
linear struct Txn { v: u64 }
pinned + uncontended struct LocalArena { v: u64 }
contended struct SharedCfg { v: u64 }
linear + lifo struct Guard { id: u64 }

fn send_portable[T: mod portable](sink x: T) -> T {
    x
}

fn dup_copy[T: mod copy](x: T) -> T {
    x
}

fn consume_txn(sink t: Txn) -> u64 {
    let Txn { v } = t;
    v
}

fn main() -> u64 {
    let p = Pod { v: 20 };
    let p2 = dup_copy(p);
    let p3 = send_portable(sink p2);
    let t = Txn { v: 22 };
    p3.v +% consume_txn(sink t)
}
"#;
    assert_accepted("ch3_t1_four_axis_decl", source);
    assert_run_prints("ch3_t1_four_axis_run", source, EXPECTED_42);
}

#[test]
fn tier1_polymorphic_option_mode_crossing_accepted() {
    let source = r#"fn send_portable[T: mod portable](sink x: T) -> T {
    x
}

fn dup_copy[T: mod copy](x: T) -> T {
    x
}

fn main() -> u64 {
    let opt: Option[u64] = Option::Some(42);
    let opt2 = dup_copy(opt);
    let moved = send_portable(sink opt2);
    match moved {
        Option::Some(v) => v,
        Option::None => 0,
    }
}
"#;
    assert_accepted("ch3_t1_option_mode_cross", source);
    assert_run_prints("ch3_t1_option_mode_cross_run", source, EXPECTED_42);
}

#[test]
fn tier1_capsule_seal_and_open_pinned_graph_runs() {
    assert_accepted("ch3_t1_capsule_pinned", CAPSULE_PINNED_PROGRAM);
    assert_run_prints(
        "ch3_t1_capsule_pinned_run",
        CAPSULE_PINNED_PROGRAM,
        EXPECTED_42,
    );
}

#[test]
fn tier1_capsule_seal_and_open_copy_value_runs() {
    // M1 policy alignment: uniquely owned `copy` values may be sealed into `Capsule[T]`.
    let source = r#"fn main() -> u64 {
    let x: u64 = 42;
    let c: Capsule[u64] = Capsule::seal(sink x);
    Capsule::open(sink c)
}
"#;
    assert_accepted("ch3_t1_capsule_copy", source);
    assert_run_prints("ch3_t1_capsule_copy_run", source, EXPECTED_42);
}

#[test]
fn tier1_lifo_nested_reverse_order_release_runs() {
    let source = r#"linear + lifo struct Guard {
    id: u64,
}

fn release(sink g: Guard) -> u64 {
    let Guard { id } = g;
    id
}

fn main() -> u64 {
    let g1 = Guard { id: 1 };
    let g2 = Guard { id: 2 };
    let a = release(sink g2);
    let b = release(sink g1);
    a +% b
}
"#;
    assert_accepted("ch3_t1_lifo_nested", source);
    assert_run_prints("ch3_t1_lifo_nested_run", source, EXPECTED_3);
}

#[test]
fn tier1_ghost_linear_witness_and_readonly_observation_runs() {
    assert_accepted("ch3_t1_ghost_witness", GHOST_WITNESS_PROGRAM);
    assert_run_prints(
        "ch3_t1_ghost_witness_run",
        GHOST_WITNESS_PROGRAM,
        EXPECTED_42,
    );
}

// ============================================================================
// Tier 2: Negative Conformance (Exact Diagnostic Codes)
// ============================================================================

const FIELD_MODALITY_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "field_usage_weakening_single_axis",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "linear struct Ticket { id: u64 }\nlinear struct Bad { t: Ticket @@ copy }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "field_usage_weakening_multiaxis_m1_regression",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "linear struct Ticket { id: u64 }\nlinear struct Bad { t: Ticket @@ copy + portable }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "field_usage_weakening_linear_to_affine_multiaxis",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "linear struct Ticket { id: u64 }\nlinear struct BadAffine { t: Ticket @@ affine + portable }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "field_portability_weakening_struct",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "pinned struct Pin { x: u64 }\nportable struct BadPort { p: Pin }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "field_portability_weakening_at_at",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "pinned struct Pin { x: u64 }\nstruct BadPort { p: Pin @@ portable }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "k_adt_lifo_field_rejected",
        code: DIAG_FIELD_MODE,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nlinear struct BadWrap { g: Guard }\nfn main() -> u64 { 0 }",
    },
];

#[test]
fn tier2_field_modality_and_multiaxis_at_at_rejections() {
    assert_all_rejected(FIELD_MODALITY_REJECTIONS);
}

const MODE_MISMATCH_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "pinned_passed_to_portable_bound",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_MODE_MISMATCH,
        source: "pinned struct Pin { x: u64 }\nfn send[T: mod portable](sink x: T) -> T { x }\nfn main() -> u64 { let p = Pin { x: 1 }; let q = send(sink p); q.x }",
    },
    Rejected {
        name: "option_pinned_passed_to_portable_bound",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_MODE_MISMATCH,
        source: "pinned struct Pin { x: u64 }\nfn send[T: mod portable](sink x: T) -> T { x }\nfn main() -> u64 { let p: Option[Pin] = Option::Some(Pin { x: 1 }); let _ = send(sink p); 0 }",
    },
    Rejected {
        name: "inout_param_on_contended_struct",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_MODE_MISMATCH,
        source: "contended struct Shared { x: u64 }\nfn mutate(inout s: Shared) { s.x = 2; }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "inout_arg_on_contended_struct",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_MODE_MISMATCH,
        source: "contended struct Shared { x: u64 }\nfn touch[T](inout x: T) {}\nfn main() -> u64 { let mut s = Shared { x: 1 }; touch(inout s); 0 }",
    },
    Rejected {
        name: "contended_passed_to_uncontended_bound",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_MODE_MISMATCH,
        source: "contended struct Shared { x: u64 }\nfn unique_only[T: mod uncontended](sink x: T) -> T { x }\nfn main() -> u64 { let s = Shared { x: 1 }; let r = unique_only(sink s); r.x }",
    },
];

#[test]
fn tier2_four_axis_mode_mismatch_rejections() {
    assert_all_rejected(MODE_MISMATCH_REJECTIONS);
}

const CAPSULE_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "capsule_seal_non_sink_pass",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "pinned struct Local { x: u64 }\nfn main() -> u64 { let l = Local { x: 1 }; let _ = Capsule::seal(in l); 0 }",
    },
    Rejected {
        name: "capsule_seal_lifo_guard",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "linear + lifo struct Guard { id: u64 }\nfn main() -> u64 { let g = Guard { id: 1 }; let c = Capsule::seal(sink g); let g2 = Capsule::open(sink c); let Guard { id } = g2; id }",
    },
    Rejected {
        name: "capsule_seal_contended_struct",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "contended struct Shared { x: u64 }\nfn main() -> u64 { let s = Shared { x: 1 }; let c = Capsule::seal(sink s); let r = Capsule::open(sink c); r.x }",
    },
    Rejected {
        name: "capsule_seal_opaque_empty_pinned_leaf",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "pinned struct Opaque {}\nfn main() -> u64 { let o = Opaque {}; let c = Capsule::seal(sink o); let _ = Capsule::open(sink c); 0 }",
    },
    Rejected {
        name: "capsule_seal_borrowed_param",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "pinned struct Local { x: u64 }\nfn bad(in l: Local) -> u64 { let _ = Capsule::seal(sink l); 0 }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "capsule_seal_uncalled_bare_reference",
        code: DIAG_MODE_OR_CAPSULE,
        needle: NEEDLE_CAPSULE,
        source: "fn main() -> u64 { let _ = Capsule::seal; 0 }",
    },
];

#[test]
fn tier2_capsule_seal_rejections() {
    assert_all_rejected(CAPSULE_REJECTIONS);
}

const LIFO_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "lifo_out_of_order_release",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn release(sink g: Guard) -> u64 { let Guard { id } = g; id }\nfn main() -> u64 { let g1 = Guard { id: 1 }; let g2 = Guard { id: 2 }; let a = release(sink g1); let b = release(sink g2); a +% b }",
    },
    Rejected {
        name: "lifo_unreleased_at_function_exit",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn main() -> u64 { let _g = Guard { id: 1 }; 0 }",
    },
    Rejected {
        name: "lifo_branch_depth_mismatch",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn release(sink g: Guard) { let Guard { id } = g; }\nfn f(cond: bool) -> u64 { let g1 = Guard { id: 1 }; let g2 = Guard { id: 2 }; if cond { release(sink g2); } else { }; release(sink g1); 0 }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "lifo_early_return_with_live_guard",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn release(sink g: Guard) { let Guard { id } = g; }\nfn f(cond: bool) -> u64 { let g = Guard { id: 1 }; if cond { return 1; }; release(sink g); 0 }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "lifo_inout_param_rejected",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn bad(inout g: Guard) {}\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "lifo_closure_capturing_owned_guard",
        code: DIAG_LIFO_ORDER,
        needle: "",
        source: "linear + lifo struct Guard { id: u64 }\nfn release(sink g: Guard) -> u64 { let Guard { id } = g; id }\nfn main() -> u64 { let g = Guard { id: 1 }; let f = || release(sink g); f() }",
    },
];

#[test]
fn tier2_lifo_stack_discipline_rejections() {
    assert_all_rejected(LIFO_REJECTIONS);
}

const GHOST_REJECTIONS: &[Rejected] = &[
    Rejected {
        name: "ghost_return_zero_param_to_runtime",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_LEAK,
        source: "fn leak(@0 x: u64) -> u64 { x }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "ghost_read_ghost_local_in_runtime",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_LEAK,
        source: "fn main() -> u64 { let @0 x: u64 = @0 7; x }",
    },
    Rejected {
        name: "ghost_runtime_param_of_ghost_struct_without_zero",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_LEAK,
        source: "ghost struct Token {}\nfn bad(t: Token) -> u64 { 0 }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "ghost_loop_inside_ghost_block",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_EFFECT,
        source: "fn main() -> u64 { ghost { loop { break; }; }; 0 }",
    },
    Rejected {
        name: "ghost_mutates_runtime_local_via_inout",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_EFFECT,
        source: "fn bump(inout x: u64) { x = wrapping_add(x, 1); }\nfn main() -> u64 { let mut x: u64 = 0; ghost { bump(inout x); }; x }",
    },
    Rejected {
        name: "ghost_calls_effectful_function",
        code: DIAG_GHOST_VIOLATION,
        needle: NEEDLE_GHOST_EFFECT,
        source: "fn checked_inc(x: u64) -> u64 eff [Fail[ArithOverflow]] { x + 1 }\nfn main() -> u64 { ghost { let _ = checked_inc(1); }; 0 }",
    },
    Rejected {
        name: "ghost_unconsumed_linear_witness",
        code: DIAG_UNCONSUMED_LINEAR,
        needle: "",
        source: "ghost linear struct Witness {}\nfn f(@0 sink w: Witness) {}\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "ghost_double_consumed_linear_witness",
        code: DIAG_REUSED_LINEAR,
        needle: "",
        source: "ghost linear struct Witness {}\n@proof fn drop_w(sink w: Witness) { let Witness {} = w; }\nfn f(@0 sink w: Witness) { ghost { drop_w(sink w); drop_w(sink w); }; }\nfn main() -> u64 { 0 }",
    },
    Rejected {
        name: "multiaxis_at_at_linear_floor_unconsumed_m1_regression",
        code: DIAG_UNCONSUMED_LINEAR,
        needle: "",
        source: "struct FloorTicket { x: u64 @@ linear + portable }\nfn main() -> u64 { let _t = FloorTicket { x: 1 }; 0 }",
    },
];

#[test]
fn tier2_ghost_noninterference_purity_and_linearity_rejections() {
    assert_all_rejected(GHOST_REJECTIONS);
}

// ============================================================================
// Tier 3: Multi-Backend Compilation, Erasure & Lean 4 Retention
// ============================================================================

#[test]
#[ignore = "#2922: single-file build and emit --emit clif are not in the Rust-free vesper (#8421)"]
fn tier3_capsule_and_ghost_zero_cost_native_executable() {
    assert_executable_exits(
        "ch3_t3_capsule_exe",
        CAPSULE_PINNED_PROGRAM,
        EXPECTED_42_EXIT,
    );
    assert_executable_exits("ch3_t3_ghost_exe", GHOST_WITNESS_PROGRAM, EXPECTED_42_EXIT);
}

#[test]
fn tier3_capsule_and_ghost_wasm_build() {
    assert_build_ok("ch3_t3_capsule_wasm", CAPSULE_PINNED_PROGRAM, WASM_TARGET);
    assert_build_ok("ch3_t3_ghost_wasm", GHOST_WITNESS_PROGRAM, WASM_TARGET);
}

#[test]
#[ignore = "#2922: single-file build and emit --emit clif are not in the Rust-free vesper (#8421)"]
fn tier3_capsule_and_ghost_clif_erasure() {
    let capsule_clif = emit("ch3_t3_capsule_clif", CAPSULE_PINNED_PROGRAM, EMIT_CLIF);
    assert!(
        !capsule_clif.contains("Capsule::seal") && !capsule_clif.contains("Capsule::open"),
        "Capsule::seal/open must be erased before CLIF emission:\n{capsule_clif}"
    );

    let ghost_clif = emit("ch3_t3_ghost_clif", GHOST_WITNESS_PROGRAM, EMIT_CLIF);
    assert!(
        !ghost_clif.contains("release_witness") && !ghost_clif.contains("Witness"),
        "ghost declarations and proof helpers must be erased before CLIF emission:\n{ghost_clif}"
    );
}

#[test]
fn tier3_ghost_lean_witness_retention() {
    let lean = emit("ch3_t3_ghost_lean", GHOST_WITNESS_PROGRAM, EMIT_LEAN);
    assert!(!lean.trim().is_empty(), "Lean emission must be non-empty");
    assert!(
        lean.contains("Witness"),
        "Lean proof projection must retain ghost witness definition:\n{lean}"
    );
}

// ============================================================================
// Tier 4: Realistic Multi-Feature End-User Scenarios (5 scenarios)
// ============================================================================

#[test]
#[ignore = "the Stage 2 checker rejects this valid program (#8421)"]
fn tier4_combined_capsule_lifo_and_ghost_pipeline() {
    let source = r#"pinned + uncontended struct SlotArena {
    root: u64,
}

linear + lifo struct IrqGuard {
    saved_psr: u64,
}

linear + lifo struct Watermark {
    mark: u64,
}

ghost linear struct SlotProof {
    slot: u64,
}

@proof fn discharge_proof(sink p: SlotProof) {
    let SlotProof { slot } = p;
}

fn send_portable[T: mod portable](sink x: T) -> T {
    x
}

fn release_mark(sink w: Watermark) -> u64 {
    let Watermark { mark } = w;
    mark
}

fn release_irq(sink g: IrqGuard) -> u64 {
    let IrqGuard { saved_psr } = g;
    saved_psr
}

fn main() -> u64 {
    let irq = IrqGuard { saved_psr: 2 };
    let mark = Watermark { mark: 10 };
    let arena = SlotArena { root: 30 };
    let cap: Capsule[SlotArena] = Capsule::seal(sink arena);
    let moved = send_portable(sink cap);
    let opened = Capsule::open(sink moved);
    ghost {
        let proof = SlotProof { slot: 0 };
        discharge_proof(sink proof);
    };
    let a = release_mark(sink mark);
    let b = release_irq(sink irq);
    opened.root +% a +% b
}
"#;
    assert_accepted("ch3_t4_combined_pipeline", source);
    assert_run_prints("ch3_t4_combined_pipeline_run", source, EXPECTED_42);
}

#[test]
#[ignore = "the Stage 2 checker rejects this valid program (#8421)"]
fn tier4_enum_variant_modal_join_and_generic_crossing() {
    let rejected_source = r#"pinned struct LocalNode {
    id: u64,
}

enum Msg {
    Empty,
    Local(LocalNode),
}

fn send[T: mod portable](sink x: T) -> T {
    x
}

fn main() -> u64 {
    let m = Msg::Local(LocalNode { id: 42 });
    let _ = send(sink m);
    0
}
"#;
    assert_rejected(
        "ch3_t4_enum_pinned_rejected",
        rejected_source,
        DIAG_MODE_OR_CAPSULE,
        NEEDLE_MODE_MISMATCH,
    );

    let accepted_source = r#"pinned + uncontended struct LocalNode {
    id: u64,
}

enum Msg {
    Empty,
    Local(LocalNode),
}

fn send[T: mod portable](sink x: T) -> T {
    x
}

fn main() -> u64 {
    let m = Msg::Local(LocalNode { id: 42 });
    let cap: Capsule[Msg] = Capsule::seal(sink m);
    let moved = send(sink cap);
    let opened = Capsule::open(sink moved);
    match opened {
        Msg::Local(node) => node.id,
        Msg::Empty => 0,
    }
}
"#;
    assert_accepted("ch3_t4_enum_sealed_accepted", accepted_source);
    assert_run_prints("ch3_t4_enum_sealed_run", accepted_source, EXPECTED_42);
}

#[test]
fn tier4_lifo_both_branches_balanced_release_accepted() {
    let source = r#"linear + lifo struct Guard {
    id: u64,
}

fn release(sink g: Guard) -> u64 {
    let Guard { id } = g;
    id
}

fn run_branch(flag: bool) -> u64 {
    let g1 = Guard { id: 4 };
    let g2 = Guard { id: 6 };
    if flag {
        let a = release(sink g2);
        let b = release(sink g1);
        a +% b
    } else {
        let a = release(sink g2);
        let b = release(sink g1);
        a +% b
    }
}

fn main() -> u64 {
    run_branch(true)
}
"#;
    assert_accepted("ch3_t4_lifo_balanced_branches", source);
    assert_run_prints("ch3_t4_lifo_balanced_branches_run", source, EXPECTED_10);
}

#[test]
fn tier4_dma_slot_permit_and_irq_guard_protocol() {
    let source = r#"linear + lifo struct IrqGuard {
    saved_psr: u64,
}

ghost linear struct DmaSlotPerm[@slot: u32] {}

@proof fn retire_slot(sink perm: DmaSlotPerm[@0]) {
    let DmaSlotPerm {} = perm;
}

fn unlock_irq(sink g: IrqGuard) -> u64 {
    let IrqGuard { saved_psr } = g;
    saved_psr
}

fn submit_dma(payload: u64) -> u64 {
    let guard = IrqGuard { saved_psr: 2 };
    ghost {
        let perm: DmaSlotPerm[@0] = DmaSlotPerm {};
        retire_slot(sink perm);
    };
    let psr = unlock_irq(sink guard);
    payload +% psr
}

fn main() -> u64 {
    submit_dma(40)
}
"#;
    assert_accepted("ch3_t4_dma_protocol", source);
    assert_run_prints("ch3_t4_dma_protocol_run", source, EXPECTED_42);
}

#[test]
#[ignore = "the Stage 2 checker rejects this valid program (#8421)"]
fn tier4_sealed_arena_handoff_through_generic_worker() {
    let source = r#"pinned + uncontended struct SlotArena {
    head: u64,
    tail: u64,
}

fn worker_handoff[T: mod portable + uncontended](sink payload: T) -> T {
    payload
}

fn main() -> u64 {
    let arena = SlotArena { head: 20, tail: 22 };
    let sealed: Capsule[SlotArena] = Capsule::seal(sink arena);
    let delivered = worker_handoff(sink sealed);
    let reopened = Capsule::open(sink delivered);
    reopened.head +% reopened.tail
}
"#;
    assert_accepted("ch3_t4_arena_worker_handoff", source);
    assert_run_prints("ch3_t4_arena_worker_handoff_run", source, EXPECTED_42);
}
