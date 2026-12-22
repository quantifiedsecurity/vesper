//! Chapter 8 end-to-end compiler conformance tests (§8.1 Five-Stage Compilation
//! and Dual-Backend Pipeline, §8.2 Self-Hosted Workspace, §8.3 Substructural HIR,
//! Field Trees, and Lexical Effects, §8.4 Four-Axis `ModeVec`, `LifoState`,
//! `OutSliceCover`, and Resource Grades, §8.5 `PlaceIr` and Place Capability Graph
//! Solver, and §8.6 Stackless Generator Lowering).

#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;
use std::path::{Path, PathBuf};

const EXPECTED_42: &str = "42";
const DIAG_FIELD_FLOOR_RELAX: &str = "E0105";
const DIAG_PCG_OVERLAP: &str = "E0301";
const DIAG_LINEAR_UNCONSUMED: &str = "E0302";
const DIAG_LINEAR_BRANCH_JOIN: &str = "E0309";
const DIAG_LIFO_ORDER: &str = "E0315";
const DIAG_ABORT_LIVE_LINEAR: &str = "E0402";
const DIAG_OUT_UNINITIALIZED: &str = "E1595";
const DIAG_GHOST_LEAK: &str = "E1597";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path);
        } else {
            std::fs::copy(entry.path(), dst_path).unwrap();
        }
    }
}

fn stage_stream_workspace(label: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new(label);
    let root = repo_root();
    let deps_dir = scratch.0.join("deps");
    copy_dir_recursive(
        &root.join("packages/vesper-std/stream"),
        &deps_dir.join("stream"),
    );
    let app_dir = scratch.0.join("app");
    std::fs::create_dir_all(app_dir.join("src")).unwrap();
    std::fs::write(
        app_dir.join("Loom.toml"),
        "[package]\nname = \"@test/ch8-stream\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[dependencies]\n\"@vesper-std/stream\" = { version = \"^0.1\", path = \"../deps/stream\" }\n",
    )
    .unwrap();
    (scratch, app_dir)
}

#[test]
fn tier1_five_stage_pipeline_cst_hir_ir_and_lean_emission_succeeds() {
    let program = r#"const STEP_BONUS: u64 = 2;
const START_BASE: u64 = 19;

fn simplify_step(x: u64, y: u64) -> u64 {
    ((x +% y) -% y) +% (y *% 0)
}

fn write_scaled(out slot: u64, seed: u64) {
    slot = (seed *% STEP_BONUS) +% STEP_BONUS;
}

gen fn pair_items(base: u64) -> u64 {
    yield simplify_step(base, 7);
    yield STEP_BONUS +% 1;
}

pub fn main() -> u64 {
    let mut base_slot: u64;
    write_scaled(out base_slot, START_BASE);
    let mut acc: u64 = 0;
    for item in pair_items(base_slot -% 1) {
        acc = acc +% item;
    }
    acc
}
"#;
    assert_accepted("ch8_1_pipeline_check", program);
    assert_run_prints("ch8_1_pipeline_run", program, EXPECTED_42);

    let scratch = Scratch::new("ch8_1_emit");
    let file = scratch.source("pipeline", program);
    for stage in ["cst", "hir", "ir", "lean"] {
        let out = support::vesper()
            .args(["emit", "--emit", stage])
            .arg(&file)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "vesper emit --emit {stage} failed:\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert!(
            !String::from_utf8_lossy(&out.stdout).trim().is_empty(),
            "vesper emit --emit {stage} produced empty output"
        );
    }
}

#[test]
fn tier1_field_tree_disjoint_projections_and_linear_effect_floor_runs() {
    let field_tree_src = std::fs::read_to_string(
        repo_root()
            .join("tests/wasm-probes/breadth/pipeline-8/stage3-field-tree-and-effect-floor.probe"),
    )
    .unwrap();
    assert_accepted("ch8_3_field_tree_check", &field_tree_src);
    assert_run_prints("ch8_3_field_tree_run", &field_tree_src, EXPECTED_42);

    let pcg_program = r#"const LEFT_TICKET: u64 = 15;
const RIGHT_TICKET: u64 = 17;
const BONUS_BASE: u64 = 8;
const BONUS_STEP: u64 = 2;

linear struct Ticket {
    code: u64,
}

impl Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket { code } = self;
        code
    }
}

linear struct PairVault {
    left: Ticket,
    right: Ticket,
}

fn fill_bonus(out dest: u64, base: u64) {
    dest = base +% BONUS_STEP;
}

fn settle_vault(sink vault: PairVault, choose_left_first: bool) -> u64 {
    let PairVault { left, right } = vault;
    if choose_left_first {
        let a = left.redeem();
        let b = right.redeem();
        a +% b
    } else {
        let b = right.redeem();
        let a = left.redeem();
        a +% b
    }
}

pub fn main() -> u64 {
    let vault = PairVault {
        left: Ticket { code: LEFT_TICKET },
        right: Ticket { code: RIGHT_TICKET },
    };
    let settled = settle_vault(sink vault, true);
    let mut bonus: u64;
    fill_bonus(out bonus, BONUS_BASE);
    settled +% bonus
}
"#;
    assert_accepted("ch8_5_pcg_vault_check", pcg_program);
    assert_run_prints("ch8_5_pcg_vault_run", pcg_program, EXPECTED_42);
}

#[test]
fn tier1_stackless_generators_over_generic_linear_affine_adts_and_dyn_stream_run() {
    let gen_adt_src = std::fs::read_to_string(repo_root().join(
        "tests/wasm-probes/breadth/pipeline-8/stage2-generator-generic-adts-and-delegation.probe",
    ))
    .unwrap();
    assert_accepted("ch8_6_generator_generic_adts_check", &gen_adt_src);
    assert_run_prints(
        "ch8_6_generator_generic_adts_run",
        &gen_adt_src,
        EXPECTED_42,
    );

    let (_scratch, app_dir) = stage_stream_workspace("ch8_6_dyn_stream_shells");
    let dyn_shell_program = r#"use @vesper-std/stream::Stream;

const SEED_CONCRETE: u64 = 10;
const SEED_BOXED: u64 = 8;
const SEED_EFFECT: u64 = 5;
const PAIR_SCALE: u64 = 2;

gen fn deferred_pairs(seed: u64) -> u64 {
    let (base, factor) = (seed, PAIR_SCALE);
    yield base *% factor;
}

gen fn deferred_effect(seed: u64) -> u64 eff [Fail[u64]] {
    yield seed +% 1;
}

fn first_from_dyn(inout s: dyn Stream[u64]) -> u64 {
    for v in inout s {
        return v;
    }
    0
}

fn boxed_stream(seed: u64) -> Box[dyn Stream[u64]] {
    Box::new(deferred_pairs(seed))
}

pub fn main() -> u64 {
    let mut concrete = deferred_pairs(SEED_CONCRETE);
    let mut total = first_from_dyn(inout concrete);
    for v in boxed_stream(SEED_BOXED) {
        total = total +% v;
    }
    let eff_part = handle Fail[u64] in {
        let mut acc: u64 = 0;
        for v in deferred_effect(SEED_EFFECT) {
            acc = acc +% v;
        }
        acc
    } with {
        return v => v,
        raise(e, k) => e,
    };
    total +% eff_part
}
"#;
    std::fs::write(app_dir.join("src/main.ves"), dyn_shell_program).unwrap();
    let check_out = support::vesper()
        .arg("check")
        .arg(&app_dir)
        .output()
        .unwrap();
    assert!(
        check_out.status.success(),
        "ch8_6_dyn_stream_shells check failed:\n{}",
        String::from_utf8_lossy(&check_out.stderr)
    );
    let run_out = support::vesper().arg("run").arg(&app_dir).output().unwrap();
    assert!(
        run_out.status.success(),
        "ch8_6_dyn_stream_shells run failed:\n{}",
        String::from_utf8_lossy(&run_out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run_out.stdout).trim(), EXPECTED_42);
}

#[test]
fn tier2_chapter8_pcg_modevec_lifo_outslice_and_ghost_diagnostics_are_rejected() {
    let cases = [
        Rejected {
            name: "ch8_3_field_tree_overlap",
            code: DIAG_PCG_OVERLAP,
            needle: "",
            source: r#"copy struct Config { scale: u64 }
copy struct Broker { config: Config, total: u64 }
fn mutate_whole(inout broker: Broker, in cfg: Config) {
    broker.total = broker.total +% cfg.scale;
}
pub fn main() -> u64 {
    let mut broker = Broker { config: Config { scale: 2 }, total: 40 };
    mutate_whole(inout broker, in broker.config);
    broker.total
}
"#,
        },
        Rejected {
            name: "ch8_4_k_adt_field_floor_relax",
            code: DIAG_FIELD_FLOOR_RELAX,
            needle: "",
            source: r#"linear struct Ticket { id: u64 }
copy struct Smuggled { inner: Ticket @@ copy }
pub fn main() -> u64 { 0 }
"#,
        },
        Rejected {
            name: "ch8_4_lifo_reverse_order_violation",
            code: DIAG_LIFO_ORDER,
            needle: "",
            source: r#"linear + lifo struct IrqGuard { mask: u64 }
fn close_guard(sink g: IrqGuard) {
    let IrqGuard { mask } = g;
    let _ = mask;
}
pub fn main() -> u64 {
    let first = IrqGuard { mask: 1 };
    let second = IrqGuard { mask: 2 };
    close_guard(sink first);
    close_guard(sink second);
    0
}
"#,
        },
        Rejected {
            name: "ch8_4_out_destination_uninitialized",
            code: DIAG_OUT_UNINITIALIZED,
            needle: "",
            source: r#"fn leave_uninit(out slot: u64) {}
pub fn main() -> u64 { 0 }
"#,
        },
        Rejected {
            name: "ch8_4_ghost_leak_to_runtime",
            code: DIAG_GHOST_LEAK,
            needle: "",
            source: r#"fn leak_ghost(ghost token: u64) -> u64 { token }
pub fn main() -> u64 { 0 }
"#,
        },
        Rejected {
            name: "ch8_5_unconsumed_linear_binding",
            code: DIAG_LINEAR_UNCONSUMED,
            needle: "",
            source: r#"linear struct Ticket { code: u64 }
pub fn main() -> u64 {
    let unused = Ticket { code: 42 };
    0
}
"#,
        },
        Rejected {
            name: "ch8_5_asymmetric_linear_branch_join",
            code: DIAG_LINEAR_BRANCH_JOIN,
            needle: "",
            source: r#"linear struct Ticket { code: u64 }
impl Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket { code } = self;
        code
    }
}
fn uneven(flag: bool) -> u64 {
    let ticket = Ticket { code: 42 };
    if flag { ticket.redeem() } else { 0 }
}
pub fn main() -> u64 { uneven(true) }
"#,
        },
        Rejected {
            name: "ch8_5_live_linear_across_aborting_fail",
            code: DIAG_ABORT_LIVE_LINEAR,
            needle: "",
            source: r#"linear struct Ticket { code: u64 }
impl Ticket {
    fn redeem(sink self) -> u64 {
        let Ticket { code } = self;
        code
    }
}
fn might_abort(flag: bool) -> u64 eff [Fail[u64]] {
    if flag { Fail::raise(99) } else { 2 }
}
fn leaky_call(flag: bool) -> u64 eff [Fail[u64]] {
    let live = Ticket { code: 40 };
    let extra = might_abort(flag);
    live.redeem() +% extra
}
pub fn main() -> u64 {
    handle Fail[u64] in { leaky_call(false) } with {
        return v => v,
        raise(e, k) => e,
    }
}
"#,
        },
    ];
    assert_all_rejected(&cases);
}
