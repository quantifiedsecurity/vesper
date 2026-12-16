//! Chapter 3 opaque-box end-to-end tests for `vesper-core` (§3.1–§3.4).
//!
//! Organized into four tiers exercising only the public API of `vesper_core`:
//! - Tier 1: Isolated happy-path tests (25 tests, 5 per feature)
//! - Tier 2: Boundary, corner, and negative tests (25 tests, 5 per feature)
//! - Tier 3: Pairwise cross-feature combination tests (8 tests)
//! - Tier 4: Realistic multi-feature end-user scenarios (6 scenarios)

use std::collections::BTreeMap;
use std::mem::size_of;

use vesper_core::capsule::{self, IsolationError, Node};
use vesper_core::ghost::{
    Binding, BindingId as GhostId, Context as GhostContext, GhostError, PlaceKind,
    Presence as GhostPresence, RuntimeUseKind, SplitChoice,
};
use vesper_core::lifo::{AcquireError, BindingId as LifoId, LifoState, ReleaseError};
use vesper_core::modal_kind::{self, FieldKind, InvalidFieldKind};
use vesper_core::mode_cross::{
    self, AdtFieldKind, KindEnv, KindType, ModeJudgmentError, PlaceOwnership,
    Presence as CrossPresence, PrimKind, VarContextEntry,
};
use vesper_core::mode_vec::{CapsuleEvidence, Contention, ModeVec, Order, Portability, Usage};

const MODE_VEC_BYTE_SIZE: usize = 1;
const VALID_MODE_COUNT: usize = 24;
const MODE_BIT_SPACE: u8 = 32;
const USAGE_MASK: u8 = 0b11;
const UNUSED_USAGE_BITS: u8 = 0b11;
const FIRST_RESERVED_BIT: u8 = 1 << 5;
const LIFO_CAPACITY_ZERO: usize = 0;
const LIFO_CAPACITY_SMALL: usize = 2;
const LIFO_CAPACITY_DEEP: usize = 4;
const OUT_OF_BOUNDS_NODE: usize = 99;
const OUT_OF_BOUNDS_EDGE: usize = 77;

fn all_valid_modes() -> Vec<ModeVec> {
    (0..MODE_BIT_SPACE).filter_map(ModeVec::from_bits).collect()
}

fn clean_capsule_evidence() -> CapsuleEvidence {
    CapsuleEvidence {
        uniquely_owned: true,
        external_aliases: 0,
        free_outer_caps: 0,
        thread_affine_handles: 0,
    }
}

fn option_adt(elem: KindType) -> KindType {
    KindType::Adt {
        name: "Option".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec!["T".to_string()],
        fields: vec![AdtFieldKind {
            name: "value".to_string(),
            ty: KindType::Var("T".to_string()),
            override_mode: None,
        }],
        type_args: vec![elem],
    }
}

fn result_adt(ok: KindType, err: KindType) -> KindType {
    KindType::Adt {
        name: "Result".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec!["T".to_string(), "E".to_string()],
        fields: vec![
            AdtFieldKind {
                name: "ok".to_string(),
                ty: KindType::Var("T".to_string()),
                override_mode: None,
            },
            AdtFieldKind {
                name: "err".to_string(),
                ty: KindType::Var("E".to_string()),
                override_mode: None,
            },
        ],
        type_args: vec![ok, err],
    }
}

fn pinned_linear_mode() -> ModeVec {
    ModeVec::new(
        Usage::Linear,
        Portability::Pinned,
        Contention::Uncontended,
        Order::Unordered,
    )
}

fn pinned_affine_mode() -> ModeVec {
    ModeVec::new(
        Usage::Affine,
        Portability::Pinned,
        Contention::Uncontended,
        Order::Unordered,
    )
}

fn pinned_copy_mode() -> ModeVec {
    ModeVec::new(
        Usage::Copy,
        Portability::Pinned,
        Contention::Uncontended,
        Order::Unordered,
    )
}

fn portable_linear_mode() -> ModeVec {
    ModeVec::new(
        Usage::Linear,
        Portability::Portable,
        Contention::Uncontended,
        Order::Unordered,
    )
}

fn irq_guard_mode() -> ModeVec {
    ModeVec::new(
        Usage::Linear,
        Portability::Pinned,
        Contention::Uncontended,
        Order::Lifo,
    )
}

// ============================================================================
// Tier 1: Isolated Happy-Path Tests (25 tests, 5 per feature)
// ============================================================================

// --- Feature A: 4-Axis ModeVec Lattice ---

#[test]
fn t1_mode_vec_size_and_all_24_valid_states_roundtrip() {
    assert_eq!(size_of::<ModeVec>(), MODE_VEC_BYTE_SIZE);
    let modes = all_valid_modes();
    assert_eq!(modes.len(), VALID_MODE_COUNT);

    for m in modes {
        let reconstructed = ModeVec::new(m.usage(), m.portability(), m.contention(), m.order());
        assert_eq!(reconstructed, m);
        assert_eq!(ModeVec::from_bits(m.bits()), Some(m));
    }
}

#[test]
fn t1_mode_vec_canonical_constants_and_predicates() {
    assert_eq!(ModeVec::BOTTOM.usage(), Usage::Copy);
    assert_eq!(ModeVec::BOTTOM.portability(), Portability::Portable);
    assert_eq!(ModeVec::BOTTOM.contention(), Contention::Uncontended);
    assert_eq!(ModeVec::BOTTOM.order(), Order::Unordered);
    assert!(ModeVec::BOTTOM.is_portable());
    assert!(!ModeVec::BOTTOM.is_contended());
    assert!(!ModeVec::BOTTOM.is_lifo());

    assert_eq!(ModeVec::NOMINAL_DEFAULT.usage(), Usage::Affine);
    assert!(ModeVec::NOMINAL_DEFAULT.is_portable());
    assert!(!ModeVec::NOMINAL_DEFAULT.is_contended());
    assert!(!ModeVec::NOMINAL_DEFAULT.is_lifo());

    assert_eq!(ModeVec::TOP.usage(), Usage::Linear);
    assert_eq!(ModeVec::TOP.portability(), Portability::Pinned);
    assert_eq!(ModeVec::TOP.contention(), Contention::Contended);
    assert_eq!(ModeVec::TOP.order(), Order::Lifo);
    assert!(!ModeVec::TOP.is_portable());
    assert!(ModeVec::TOP.is_contended());
    assert!(ModeVec::TOP.is_lifo());

    for m in all_valid_modes() {
        assert_eq!(m.is_portable(), m.portability() == Portability::Portable);
        assert_eq!(m.is_contended(), m.contention() == Contention::Contended);
        assert_eq!(m.is_lifo(), m.order() == Order::Lifo);
    }
}

#[test]
fn t1_mode_vec_lattice_laws_join_meet_leq() {
    let modes = all_valid_modes();
    for &a in &modes {
        assert!(a.leq(a));
        assert!(ModeVec::BOTTOM.leq(a));
        assert!(a.leq(ModeVec::TOP));
        assert_eq!(a.join(a), a);
        assert_eq!(a.meet(a), a);

        for &b in &modes {
            if a.leq(b) && b.leq(a) {
                assert_eq!(a, b);
            }
            assert_eq!(a.join(b), b.join(a));
            assert_eq!(a.meet(b), b.meet(a));
            assert_eq!(a.join(a.meet(b)), a);
            assert_eq!(a.meet(a.join(b)), a);
            assert!(a.leq(a.join(b)));
            assert!(b.leq(a.join(b)));
            assert!(a.meet(b).leq(a));
            assert!(a.meet(b).leq(b));
        }
    }

    // Spot-check transitivity and associativity across representative triples.
    let triples = [
        (ModeVec::BOTTOM, ModeVec::NOMINAL_DEFAULT, ModeVec::TOP),
        (
            pinned_copy_mode(),
            pinned_affine_mode(),
            pinned_linear_mode(),
        ),
        (
            portable_linear_mode(),
            pinned_linear_mode(),
            irq_guard_mode(),
        ),
    ];
    for (a, b, c) in triples {
        if a.leq(b) && b.leq(c) {
            assert!(a.leq(c));
        }
        assert_eq!(a.join(b).join(c), a.join(b.join(c)));
        assert_eq!(a.meet(b).meet(c), a.meet(b.meet(c)));
    }
}

#[test]
fn t1_mode_vec_as_contended_monotone_and_idempotent() {
    for m in all_valid_modes() {
        let contended = m.as_contended();
        assert_eq!(contended.usage(), m.usage());
        assert_eq!(contended.portability(), m.portability());
        assert_eq!(contended.order(), m.order());
        assert_eq!(contended.contention(), Contention::Contended);
        assert!(m.leq(contended));
        assert_eq!(contended.as_contended(), contended);
    }
}

#[test]
fn t1_mode_vec_try_seal_capsule_succeeds_for_all_unordered_uncontended_modes() {
    let evidence = clean_capsule_evidence();
    let usages = [Usage::Copy, Usage::Affine, Usage::Linear];
    let portabilities = [Portability::Portable, Portability::Pinned];

    for usage in usages {
        for portability in portabilities {
            let m = ModeVec::new(
                usage,
                portability,
                Contention::Uncontended,
                Order::Unordered,
            );
            let sealed = m
                .try_seal_capsule(evidence)
                .expect("unordered uncontended mode should seal");
            assert_eq!(sealed.usage(), usage);
            assert_eq!(sealed.portability(), Portability::Portable);
            assert_eq!(sealed.contention(), Contention::Uncontended);
            assert_eq!(sealed.order(), Order::Unordered);
        }
    }
}

// --- Feature B: Modal Kinding & Mode Crossing ---

#[test]
fn t1_kinding_k_prim_all_scalars_are_bottom() {
    let delta = KindEnv::default();
    let all_prims = [
        PrimKind::Bool,
        PrimKind::U8,
        PrimKind::U16,
        PrimKind::U32,
        PrimKind::U64,
        PrimKind::Usize,
        PrimKind::I8,
        PrimKind::I16,
        PrimKind::I32,
        PrimKind::I64,
        PrimKind::Isize,
        PrimKind::F32,
        PrimKind::F64,
        PrimKind::Unit,
        PrimKind::Never,
    ];
    for prim in all_prims {
        assert_eq!(
            mode_cross::infer_modal_kind(&delta, &KindType::Prim(prim)),
            Ok(ModeVec::BOTTOM)
        );
    }
}

#[test]
fn t1_kinding_k_var_and_k_fn_preserve_declared_modes() {
    let mut delta = KindEnv::default();
    let custom_bound = ModeVec::new(
        Usage::Affine,
        Portability::Pinned,
        Contention::Contended,
        Order::Unordered,
    );
    delta.bind_var("T", custom_bound);
    assert_eq!(delta.lookup("T"), Some(custom_bound));
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &KindType::Var("T".to_string())),
        Ok(custom_bound)
    );

    for fn_mode in all_valid_modes() {
        assert_eq!(
            mode_cross::infer_modal_kind(&delta, &KindType::Fn { fn_mode }),
            Ok(fn_mode)
        );
    }
}

#[test]
fn t1_kinding_k_adt_polymorphic_mode_crossing_option_and_result() {
    let mut delta = KindEnv::default();
    delta.bind_var("Buf", ModeVec::NOMINAL_DEFAULT);
    delta.bind_var("Txn", portable_linear_mode());
    delta.bind_var("Arena", pinned_affine_mode());

    let opt_u64 = option_adt(KindType::Prim(PrimKind::U64));
    let opt_buf = option_adt(KindType::Var("Buf".to_string()));
    let opt_txn = option_adt(KindType::Var("Txn".to_string()));
    let res_arena_err = result_adt(
        KindType::Var("Arena".to_string()),
        KindType::Prim(PrimKind::U32),
    );

    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_u64),
        Ok(ModeVec::BOTTOM)
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_buf),
        Ok(ModeVec::NOMINAL_DEFAULT)
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_txn),
        Ok(portable_linear_mode())
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &res_arena_err),
        Ok(pinned_affine_mode())
    );

    // Concrete modal_kind::adt_kind agrees.
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: pinned_affine_mode(),
                cap: None,
            }]
        ),
        Ok(pinned_affine_mode())
    );

    // Mode crossing strengthens Option[u64] back from TOP to BOTTOM.
    assert_eq!(
        mode_cross::mode_cross(&delta, &opt_u64, ModeVec::TOP),
        Ok(ModeVec::BOTTOM)
    );
    assert_eq!(
        mode_cross::mode_cross(&delta, &opt_txn, ModeVec::TOP),
        Ok(portable_linear_mode())
    );
}

#[test]
fn t1_kinding_field_override_strengthening_and_nominal_lifo_struct() {
    // u64 @@ linear raises aggregate floor to Linear.
    let fields = [FieldKind {
        intrinsic: ModeVec::BOTTOM,
        cap: Some(portable_linear_mode()),
    }];
    assert_eq!(
        modal_kind::adt_kind(ModeVec::BOTTOM, &fields),
        Ok(portable_linear_mode())
    );

    let delta = KindEnv::default();
    let adt_with_floor = KindType::Adt {
        name: "Ticket".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec![],
        fields: vec![AdtFieldKind {
            name: "id".to_string(),
            ty: KindType::Prim(PrimKind::U64),
            override_mode: Some(portable_linear_mode()),
        }],
        type_args: vec![],
    };
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &adt_with_floor),
        Ok(portable_linear_mode())
    );

    // Nominally linear + pinned + lifo struct with unordered scalar fields succeeds.
    let guard_fields = [FieldKind {
        intrinsic: ModeVec::BOTTOM,
        cap: None,
    }];
    assert_eq!(
        modal_kind::adt_kind(irq_guard_mode(), &guard_fields),
        Ok(irq_guard_mode())
    );
}

#[test]
fn t1_sub_mode_covariant_weakening_and_t_var_happy_path() {
    assert_eq!(
        mode_cross::sub_mode(
            mode_cross::usage_mode(Usage::Copy),
            mode_cross::usage_mode(Usage::Affine)
        ),
        Ok(mode_cross::usage_mode(Usage::Affine))
    );
    assert_eq!(
        mode_cross::sub_mode(
            mode_cross::usage_mode(Usage::Affine),
            mode_cross::usage_mode(Usage::Linear)
        ),
        Ok(mode_cross::usage_mode(Usage::Linear))
    );
    assert_eq!(
        mode_cross::sub_mode(portable_linear_mode(), pinned_linear_mode()),
        Ok(pinned_linear_mode())
    );

    let gamma = [
        VarContextEntry {
            name: "x".to_string(),
            presence: CrossPresence::Runtime,
            mode: portable_linear_mode(),
            ownership: PlaceOwnership::Own,
            initialized: true,
        },
        VarContextEntry {
            name: "buf".to_string(),
            presence: CrossPresence::Runtime,
            mode: ModeVec::NOMINAL_DEFAULT,
            ownership: PlaceOwnership::Own,
            initialized: true,
        },
        VarContextEntry {
            name: "guard_ref".to_string(),
            presence: CrossPresence::Runtime,
            mode: irq_guard_mode(),
            ownership: PlaceOwnership::SharedBorrow,
            initialized: true,
        },
    ];
    assert!(gamma[1].is_discardable());
    assert!(gamma[2].is_discardable());
    assert!(gamma[2].is_contractible());
    assert_eq!(
        mode_cross::check_var_use(&gamma, CrossPresence::Runtime, "x"),
        Ok((CrossPresence::Runtime, portable_linear_mode()))
    );
}

// --- Feature C: Capsule[T] Heap-Graph Sealing ---

#[test]
fn t1_capsule_seals_cyclic_pinned_affine_arena() {
    let heap = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![1, 1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![2],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![0],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&heap, 0, true, &[]),
        Ok(ModeVec::NOMINAL_DEFAULT)
    );
}

#[test]
fn t1_capsule_seals_uniquely_owned_copy_pinned_graph() {
    let heap = [Node {
        mode: pinned_copy_mode(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(capsule::seal(&heap, 0, true, &[]), Ok(ModeVec::BOTTOM));
}

#[test]
fn t1_capsule_seals_linear_pinned_graph_preserving_linearity() {
    let heap = [Node {
        mode: pinned_linear_mode(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&heap, 0, true, &[]),
        Ok(portable_linear_mode())
    );
}

#[test]
fn t1_capsule_joins_mixed_usage_nodes_across_reachable_subgraph() {
    let heap = [
        Node {
            mode: ModeVec::BOTTOM,
            edges: vec![1, 2],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_linear_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&heap, 0, true, &[]),
        Ok(portable_linear_mode())
    );
}

#[test]
fn t1_capsule_ignores_unreachable_hazardous_nodes_and_other_roots() {
    let heap = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: ModeVec::TOP,
            edges: vec![],
            outer_capability: true,
            thread_affine: true,
        },
    ];
    assert_eq!(
        capsule::seal(&heap, 0, true, &[1]),
        Ok(ModeVec::NOMINAL_DEFAULT)
    );
}

// --- Feature D: Order::Lifo Stack Discipline ---

#[test]
fn t1_lifo_single_acquire_and_release_returns_empty() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    let g0 = LifoId(10);
    assert_eq!(state.acquire(g0), Ok(()));
    assert_eq!(state.active(), &[g0]);
    assert_eq!(state.release(g0), Ok(()));
    assert!(state.active().is_empty());
}

#[test]
fn t1_lifo_deep_nested_stack_order_and_active_slice() {
    let mut state = LifoState::new(LIFO_CAPACITY_DEEP);
    let guards = [LifoId(1), LifoId(2), LifoId(3), LifoId(4)];
    for &g in &guards {
        assert_eq!(state.acquire(g), Ok(()));
    }
    assert_eq!(state.active(), &guards);
    for &g in guards.iter().rev() {
        assert_eq!(state.release(g), Ok(()));
    }
    assert!(state.active().is_empty());
}

#[test]
fn t1_lifo_reacquire_after_release_reuses_binding_id() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    let g = LifoId(7);
    assert_eq!(state.acquire(g), Ok(()));
    assert_eq!(state.release(g), Ok(()));
    assert_eq!(state.acquire(g), Ok(()));
    assert_eq!(state.active(), &[g]);
    assert_eq!(state.release(g), Ok(()));
}

#[test]
fn t1_lifo_branch_clone_and_identical_join() {
    let mut base = LifoState::new(LIFO_CAPACITY_DEEP);
    let outer = LifoId(1);
    assert_eq!(base.acquire(outer), Ok(()));

    let mut left = base.clone();
    let mut right = base.clone();

    assert_eq!(left.acquire(LifoId(2)), Ok(()));
    assert_eq!(left.release(LifoId(2)), Ok(()));

    assert_eq!(right.acquire(LifoId(3)), Ok(()));
    assert_eq!(right.acquire(LifoId(4)), Ok(()));
    assert_eq!(right.release(LifoId(4)), Ok(()));
    assert_eq!(right.release(LifoId(3)), Ok(()));

    assert!(left.can_join(&right));
    assert_eq!(left.release(outer), Ok(()));
    assert!(left.active().is_empty());
}

#[test]
fn t1_lifo_exact_capacity_boundary_succeeds() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    let g0 = LifoId(100);
    let g1 = LifoId(101);
    assert_eq!(state.acquire(g0), Ok(()));
    assert_eq!(state.acquire(g1), Ok(()));
    assert_eq!(state.active().len(), LIFO_CAPACITY_SMALL);
    assert_eq!(state.release(g1), Ok(()));
    assert_eq!(state.release(g0), Ok(()));
    assert!(state.active().is_empty());
}

// --- Feature E: Quantitative @0 Ghost Linearity & Erasure ---

#[test]
fn t1_ghost_linear_witness_lifecycle_and_erasure() {
    let mut ctx = GhostContext::new();
    let witness_id = GhostId(1);
    let handle_id = GhostId(2);
    let witness = Binding {
        mode: portable_linear_mode(),
        presence: GhostPresence::Ghost,
        kind: PlaceKind::Own,
    };
    let handle = Binding {
        mode: portable_linear_mode(),
        presence: GhostPresence::Runtime,
        kind: PlaceKind::Own,
    };

    assert_eq!(ctx.insert(witness_id, witness), Ok(()));
    assert_eq!(ctx.insert(handle_id, handle), Ok(()));
    assert_eq!(
        ctx.check_use(
            witness_id,
            GhostPresence::Ghost,
            RuntimeUseKind::ReturnValue
        ),
        Ok(witness)
    );
    assert_eq!(
        ctx.take_owned(witness_id, GhostPresence::Ghost),
        Ok(witness)
    );

    let erased = ctx.erase_ghosts().expect("erasure should succeed");
    assert_eq!(erased.bindings().len(), 1);
    assert_eq!(erased.bindings().get(&handle_id), Some(&handle));
}

#[test]
fn t1_ghost_read_only_view_of_runtime_binding() {
    let mut ctx = GhostContext::new();
    let rt_id = GhostId(10);
    let rt_binding = Binding {
        mode: portable_linear_mode(),
        presence: GhostPresence::Runtime,
        kind: PlaceKind::Own,
    };
    assert_eq!(ctx.insert(rt_id, rt_binding), Ok(()));

    let observed = ctx
        .check_use(rt_id, GhostPresence::Ghost, RuntimeUseKind::ReturnValue)
        .expect("ghost read-only view of runtime binding should succeed");
    assert_eq!(observed.presence, GhostPresence::Ghost);
    assert_eq!(observed.kind, PlaceKind::Shr);
    assert_eq!(observed.mode, portable_linear_mode());

    let pred_ctx = ctx.scale_zero_for_predicate();
    let scaled = pred_ctx
        .bindings()
        .get(&rt_id)
        .expect("runtime binding demoted to ghost shared view");
    assert_eq!(scaled.presence, GhostPresence::Ghost);
    assert_eq!(scaled.kind, PlaceKind::Shr);
    assert_eq!(scaled.mode, portable_linear_mode());

    // Demoted view can be contracted and discarded without consuming the @1 owner.
    let (left, right) = pred_ctx
        .split(|_, _| SplitChoice::Both)
        .expect("shared view is contractible");
    assert_eq!(left.is_discardable(), Ok(()));
    assert_eq!(right.is_discardable(), Ok(()));
    assert!(ctx.bindings().contains_key(&rt_id));
}

#[test]
fn t1_ghost_context_splitting_copy_affine_linear_and_shared() {
    let mut ctx = GhostContext::new();
    let copy_id = GhostId(1);
    let affine_id = GhostId(2);
    let linear_id = GhostId(3);
    let shr_id = GhostId(4);

    assert_eq!(
        ctx.insert(
            copy_id,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            affine_id,
            Binding {
                mode: ModeVec::NOMINAL_DEFAULT,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            linear_id,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            shr_id,
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Shr,
            }
        ),
        Ok(())
    );

    let (left, right) = ctx
        .split(|id, _| match id {
            id if id == copy_id || id == shr_id => SplitChoice::Both,
            id if id == linear_id => SplitChoice::Left,
            _ => SplitChoice::Omit,
        })
        .expect("valid split");

    assert!(left.bindings().contains_key(&copy_id));
    assert!(right.bindings().contains_key(&copy_id));
    assert!(left.bindings().contains_key(&shr_id));
    assert!(right.bindings().contains_key(&shr_id));
    assert!(left.bindings().contains_key(&linear_id));
    assert!(!right.bindings().contains_key(&linear_id));
    assert!(!left.bindings().contains_key(&affine_id));
    assert!(!right.bindings().contains_key(&affine_id));
}

#[test]
fn t1_ghost_closure_capture_respects_mode_and_presence() {
    let mut rt_ctx = GhostContext::new();
    assert_eq!(
        rt_ctx.insert(
            GhostId(1),
            Binding {
                mode: ModeVec::NOMINAL_DEFAULT,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        rt_ctx.check_closure_capture(portable_linear_mode(), GhostPresence::Runtime),
        Ok(())
    );

    let mut ghost_ctx = GhostContext::new();
    assert_eq!(
        ghost_ctx.insert(
            GhostId(2),
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ghost_ctx.check_closure_capture(ModeVec::NOMINAL_DEFAULT, GhostPresence::Ghost),
        Ok(())
    );
}

#[test]
fn t1_ghost_discardable_ghosts_erase_without_explicit_take() {
    let mut ctx = GhostContext::new();
    assert_eq!(
        ctx.insert(
            GhostId(1),
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            GhostId(2),
            Binding {
                mode: pinned_affine_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            GhostId(3),
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Shr,
            }
        ),
        Ok(())
    );
    let erased = ctx
        .erase_ghosts()
        .expect("discardable ghosts erase cleanly");
    assert!(erased.bindings().is_empty());
}

// ============================================================================
// Tier 2: Boundary, Corner & Negative Tests (25 tests, 5 per feature)
// ============================================================================

// --- Feature A: 4-Axis ModeVec Lattice ---

#[test]
fn t2_mode_vec_rejects_unused_usage_bits_and_reserved_high_bits() {
    for bits in 0..=u8::MAX {
        let invalid_usage = (bits & USAGE_MASK) == UNUSED_USAGE_BITS;
        let has_reserved = bits >= FIRST_RESERVED_BIT;
        if invalid_usage || has_reserved {
            assert_eq!(ModeVec::from_bits(bits), None, "bits={bits:#010b}");
        } else {
            assert!(ModeVec::from_bits(bits).is_some(), "bits={bits:#010b}");
        }
    }
}

#[test]
fn t2_mode_vec_incomparable_modes_violate_numeric_order() {
    let pairs = [
        (ModeVec::NOMINAL_DEFAULT, pinned_copy_mode()),
        (pinned_copy_mode(), ModeVec::BOTTOM.as_contended()),
        (
            ModeVec::BOTTOM.as_contended(),
            ModeVec::new(
                Usage::Copy,
                Portability::Portable,
                Contention::Uncontended,
                Order::Lifo,
            ),
        ),
    ];
    for (a, b) in pairs {
        assert!(a.bits() < b.bits());
        assert!(!a.leq(b));
        assert!(!b.leq(a));
    }
}

#[test]
fn t2_mode_vec_try_seal_rejects_each_invalid_evidence_field() {
    let mode = pinned_affine_mode();
    let bad_evidences = [
        CapsuleEvidence {
            uniquely_owned: false,
            ..clean_capsule_evidence()
        },
        CapsuleEvidence {
            external_aliases: 1,
            ..clean_capsule_evidence()
        },
        CapsuleEvidence {
            free_outer_caps: 1,
            ..clean_capsule_evidence()
        },
        CapsuleEvidence {
            thread_affine_handles: 1,
            ..clean_capsule_evidence()
        },
    ];
    for ev in bad_evidences {
        assert_eq!(mode.try_seal_capsule(ev), None);
    }
}

#[test]
fn t2_mode_vec_try_seal_rejects_contended_and_lifo_roots() {
    let ev = clean_capsule_evidence();
    for m in all_valid_modes() {
        if m.is_contended() || m.is_lifo() {
            assert_eq!(m.try_seal_capsule(ev), None);
        }
    }
}

#[test]
fn t2_mode_vec_join_and_meet_with_incomparable_axes() {
    let a = ModeVec::new(
        Usage::Linear,
        Portability::Portable,
        Contention::Contended,
        Order::Unordered,
    );
    let b = ModeVec::new(
        Usage::Copy,
        Portability::Pinned,
        Contention::Uncontended,
        Order::Lifo,
    );
    assert_eq!(a.join(b), ModeVec::TOP);
    assert_eq!(a.meet(b), ModeVec::BOTTOM);
}

// --- Feature B: Modal Kinding & Mode Crossing ---

#[test]
fn t2_kinding_e0105_field_weakening_on_all_axes() {
    let cases = [
        (portable_linear_mode(), ModeVec::NOMINAL_DEFAULT),
        (portable_linear_mode(), ModeVec::BOTTOM),
        (pinned_affine_mode(), ModeVec::NOMINAL_DEFAULT),
        (ModeVec::BOTTOM.as_contended(), ModeVec::BOTTOM),
        // Lifo -> Unordered must trigger WeakenedCap before OrderedField.
        (irq_guard_mode(), pinned_linear_mode()),
    ];

    for (intrinsic, weakened) in cases {
        assert_eq!(
            modal_kind::adt_kind(
                ModeVec::BOTTOM,
                &[FieldKind {
                    intrinsic,
                    cap: Some(weakened),
                }]
            ),
            Err(InvalidFieldKind::WeakenedCap {
                field_index: 0,
                intrinsic,
                cap: weakened,
            })
        );

        let mut delta = KindEnv::default();
        delta.bind_var("X", intrinsic);
        let adt = KindType::Adt {
            name: "Bad".to_string(),
            decl_mode: ModeVec::BOTTOM,
            params: vec![],
            fields: vec![AdtFieldKind {
                name: "f".to_string(),
                ty: KindType::Var("X".to_string()),
                override_mode: Some(weakened),
            }],
            type_args: vec![],
        };
        assert_eq!(
            mode_cross::infer_modal_kind(&delta, &adt),
            Err(ModeJudgmentError::FieldModalityViolation {
                adt: "Bad".to_string(),
                field: "f".to_string(),
                component_kind: intrinsic,
                override_mode: weakened,
            })
        );
    }
}

#[test]
fn t2_kinding_rejects_lifo_fields_intrinsic_and_override() {
    // Intrinsic LIFO field.
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: irq_guard_mode(),
                cap: None,
            }]
        ),
        Err(InvalidFieldKind::OrderedField {
            field_index: 0,
            effective: irq_guard_mode(),
        })
    );

    // Explicit @@ lifo override on a scalar field.
    let lifo_override = ModeVec::new(
        Usage::Copy,
        Portability::Portable,
        Contention::Uncontended,
        Order::Lifo,
    );
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: ModeVec::BOTTOM,
                cap: Some(lifo_override),
            }]
        ),
        Err(InvalidFieldKind::OrderedField {
            field_index: 0,
            effective: lifo_override,
        })
    );

    // Same rejection in mode_cross::infer_modal_kind.
    let mut delta = KindEnv::default();
    delta.bind_var("Guard", irq_guard_mode());
    let adt_intrinsic = option_adt(KindType::Var("Guard".to_string()));
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &adt_intrinsic),
        Err(ModeJudgmentError::OrderedField {
            adt: "Option".to_string(),
            field: "value".to_string(),
        })
    );

    let adt_override = KindType::Adt {
        name: "Wrap".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec![],
        fields: vec![AdtFieldKind {
            name: "slot".to_string(),
            ty: KindType::Prim(PrimKind::U64),
            override_mode: Some(lifo_override),
        }],
        type_args: vec![],
    };
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &adt_override),
        Err(ModeJudgmentError::OrderedField {
            adt: "Wrap".to_string(),
            field: "slot".to_string(),
        })
    );
}

#[test]
fn t2_kinding_unbound_var_and_arity_mismatch() {
    let delta = KindEnv::default();
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &KindType::Var("Missing".to_string())),
        Err(ModeJudgmentError::UnboundKindVar {
            name: "Missing".to_string(),
        })
    );

    let bad_arity = KindType::Adt {
        name: "Pair".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec!["A".to_string(), "B".to_string()],
        fields: vec![],
        type_args: vec![KindType::Prim(PrimKind::U64)],
    };
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &bad_arity),
        Err(ModeJudgmentError::ArityMismatch {
            adt: "Pair".to_string(),
            expected: 2,
            actual: 1,
        })
    );
}

#[test]
fn t2_mode_cross_and_sub_mode_reject_unsound_relaxation() {
    assert_eq!(
        mode_cross::sub_mode(portable_linear_mode(), ModeVec::NOMINAL_DEFAULT),
        Err(ModeJudgmentError::ModeOrderViolation {
            actual: portable_linear_mode(),
            required: ModeVec::NOMINAL_DEFAULT,
        })
    );
    assert_eq!(
        mode_cross::sub_mode(pinned_affine_mode(), ModeVec::NOMINAL_DEFAULT),
        Err(ModeJudgmentError::ModeOrderViolation {
            actual: pinned_affine_mode(),
            required: ModeVec::NOMINAL_DEFAULT,
        })
    );

    let mut delta = KindEnv::default();
    delta.bind_var("Txn", portable_linear_mode());
    let opt_txn = option_adt(KindType::Var("Txn".to_string()));
    assert_eq!(
        mode_cross::mode_cross(&delta, &opt_txn, ModeVec::NOMINAL_DEFAULT),
        Err(ModeJudgmentError::ModeOrderViolation {
            actual: portable_linear_mode(),
            required: ModeVec::NOMINAL_DEFAULT,
        })
    );
}

#[test]
fn t2_t_var_rejects_ghost_in_runtime_uninit_out_ordered_owner_and_linear_residual() {
    let gamma_ghost = [VarContextEntry {
        name: "g".to_string(),
        presence: CrossPresence::Ghost,
        mode: ModeVec::BOTTOM,
        ownership: PlaceOwnership::Own,
        initialized: true,
    }];
    assert_eq!(
        mode_cross::check_var_use(&gamma_ghost, CrossPresence::Runtime, "g"),
        Err(ModeJudgmentError::PresenceViolation {
            name: "g".to_string(),
            ctx_presence: CrossPresence::Runtime,
            binding_presence: CrossPresence::Ghost,
        })
    );

    let gamma_uninit = [VarContextEntry {
        name: "out_slot".to_string(),
        presence: CrossPresence::Runtime,
        mode: ModeVec::BOTTOM,
        ownership: PlaceOwnership::OutSlot,
        initialized: false,
    }];
    assert_eq!(
        mode_cross::check_var_use(&gamma_uninit, CrossPresence::Runtime, "out_slot"),
        Err(ModeJudgmentError::UninitializedVar {
            name: "out_slot".to_string(),
        })
    );

    let gamma_lifo = [VarContextEntry {
        name: "guard".to_string(),
        presence: CrossPresence::Runtime,
        mode: irq_guard_mode(),
        ownership: PlaceOwnership::Own,
        initialized: true,
    }];
    assert_eq!(
        mode_cross::check_var_use(&gamma_lifo, CrossPresence::Runtime, "guard"),
        Err(ModeJudgmentError::OrderedBindingRequiresStack {
            name: "guard".to_string(),
        })
    );

    let gamma_residual = [
        VarContextEntry {
            name: "x".to_string(),
            presence: CrossPresence::Runtime,
            mode: ModeVec::BOTTOM,
            ownership: PlaceOwnership::Own,
            initialized: true,
        },
        VarContextEntry {
            name: "txn".to_string(),
            presence: CrossPresence::Runtime,
            mode: portable_linear_mode(),
            ownership: PlaceOwnership::Own,
            initialized: true,
        },
    ];
    assert_eq!(
        mode_cross::check_var_use(&gamma_residual, CrossPresence::Runtime, "x"),
        Err(ModeJudgmentError::ResidualNotDiscardable {
            name: "txn".to_string(),
        })
    );

    assert_eq!(
        mode_cross::check_var_use(&[], CrossPresence::Runtime, "unknown"),
        Err(ModeJudgmentError::UnboundVar {
            name: "unknown".to_string(),
        })
    );
}

// --- Feature C: Capsule[T] Heap-Graph Sealing ---

#[test]
fn t2_capsule_rejects_missing_owner_even_with_out_of_bounds_root() {
    assert_eq!(
        capsule::seal(&[], OUT_OF_BOUNDS_NODE, false, &[]),
        Err(IsolationError::MissingOwner)
    );
    assert_eq!(
        capsule::seal(&[], 0, true, &[]),
        Err(IsolationError::InvalidNode(0))
    );
}

#[test]
fn t2_capsule_rejects_external_alias_via_other_root_and_unreachable_edge() {
    let heap_other_root = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&heap_other_root, 0, true, &[1]),
        Err(IsolationError::ExternalAlias)
    );

    let heap_incoming_edge = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: ModeVec::BOTTOM,
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&heap_incoming_edge, 0, true, &[]),
        Err(IsolationError::ExternalAlias)
    );
}

#[test]
fn t2_capsule_rejects_outer_cap_and_thread_affine_on_deep_reachable_node() {
    let deep_outer_cap = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![2],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![3],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: ModeVec::BOTTOM,
            edges: vec![],
            outer_capability: true,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&deep_outer_cap, 0, true, &[]),
        Err(IsolationError::OuterCapability)
    );

    let mut deep_thread_affine = deep_outer_cap;
    deep_thread_affine[3].outer_capability = false;
    deep_thread_affine[3].thread_affine = true;
    assert_eq!(
        capsule::seal(&deep_thread_affine, 0, true, &[]),
        Err(IsolationError::ThreadAffine)
    );
}

#[test]
fn t2_capsule_rejects_contended_and_lifo_reachable_nodes() {
    let contended_heap = [Node {
        mode: pinned_affine_mode().as_contended(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&contended_heap, 0, true, &[]),
        Err(IsolationError::Contended)
    );

    let lifo_heap = [Node {
        mode: irq_guard_mode(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&lifo_heap, 0, true, &[]),
        Err(IsolationError::Ordered)
    );

    // When both Contended and Ordered are present, Ordered takes precedence.
    let both_heap = [Node {
        mode: ModeVec::TOP,
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&both_heap, 0, true, &[]),
        Err(IsolationError::Ordered)
    );
}

#[test]
fn t2_capsule_rejects_invalid_node_in_other_roots_or_unreachable_edges() {
    let valid_root = [Node {
        mode: pinned_affine_mode(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&valid_root, 0, true, &[OUT_OF_BOUNDS_NODE]),
        Err(IsolationError::InvalidNode(OUT_OF_BOUNDS_NODE))
    );

    let bad_unreachable_edge = [
        Node {
            mode: pinned_affine_mode(),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: ModeVec::BOTTOM,
            edges: vec![OUT_OF_BOUNDS_EDGE],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    assert_eq!(
        capsule::seal(&bad_unreachable_edge, 0, true, &[]),
        Err(IsolationError::InvalidNode(OUT_OF_BOUNDS_EDGE))
    );
}

// --- Feature D: Order::Lifo Stack Discipline ---

#[test]
fn t2_lifo_out_of_order_release_preserves_state() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    let outer = LifoId(1);
    let inner = LifoId(2);
    assert_eq!(state.acquire(outer), Ok(()));
    assert_eq!(state.acquire(inner), Ok(()));

    let snapshot = state.clone();
    assert_eq!(
        state.release(outer),
        Err(ReleaseError::OutOfOrder {
            requested: outer,
            expected: inner,
        })
    );
    assert_eq!(state, snapshot);
}

#[test]
fn t2_lifo_duplicate_acquire_and_not_active_release_preserve_state() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    let g0 = LifoId(1);
    let g1 = LifoId(2);
    assert_eq!(state.acquire(g0), Ok(()));
    assert_eq!(state.acquire(g1), Ok(()));

    // At full capacity, duplicate acquire must report AlreadyActive before Limit.
    let snapshot = state.clone();
    assert_eq!(state.acquire(g0), Err(AcquireError::AlreadyActive(g0)));
    assert_eq!(state, snapshot);

    let unknown = LifoId(99);
    assert_eq!(
        state.release(unknown),
        Err(ReleaseError::NotActive(unknown))
    );
    assert_eq!(state, snapshot);

    assert_eq!(state.release(g1), Ok(()));
    assert_eq!(state.release(g1), Err(ReleaseError::NotActive(g1)));
}

#[test]
fn t2_lifo_zero_and_full_capacity_limits() {
    let mut zero = LifoState::new(LIFO_CAPACITY_ZERO);
    assert_eq!(
        zero.acquire(LifoId(1)),
        Err(AcquireError::Limit {
            max: LIFO_CAPACITY_ZERO,
        })
    );
    assert!(zero.active().is_empty());

    let mut small = LifoState::new(LIFO_CAPACITY_SMALL);
    assert_eq!(small.acquire(LifoId(1)), Ok(()));
    assert_eq!(small.acquire(LifoId(2)), Ok(()));
    assert_eq!(
        small.acquire(LifoId(3)),
        Err(AcquireError::Limit {
            max: LIFO_CAPACITY_SMALL,
        })
    );
    assert_eq!(small.active(), &[LifoId(1), LifoId(2)]);
}

#[test]
fn t2_lifo_join_rejects_depth_mismatch_swapped_order_and_different_limits() {
    let mut a = LifoState::new(LIFO_CAPACITY_SMALL);
    let mut b = LifoState::new(LIFO_CAPACITY_SMALL);
    assert_eq!(a.acquire(LifoId(1)), Ok(()));
    assert_eq!(a.acquire(LifoId(2)), Ok(()));
    assert_eq!(b.acquire(LifoId(1)), Ok(()));
    assert!(!a.can_join(&b));

    let mut swapped = LifoState::new(LIFO_CAPACITY_SMALL);
    assert_eq!(swapped.acquire(LifoId(2)), Ok(()));
    assert_eq!(swapped.acquire(LifoId(1)), Ok(()));
    assert!(!a.can_join(&swapped));

    let mut bigger_cap = LifoState::new(LIFO_CAPACITY_DEEP);
    assert_eq!(bigger_cap.acquire(LifoId(1)), Ok(()));
    assert_eq!(bigger_cap.acquire(LifoId(2)), Ok(()));
    assert!(!a.can_join(&bigger_cap));
}

#[test]
fn t2_lifo_non_empty_return_invariant() {
    let mut state = LifoState::new(LIFO_CAPACITY_SMALL);
    assert_eq!(state.acquire(LifoId(1)), Ok(()));
    assert_eq!(state.acquire(LifoId(2)), Ok(()));
    assert_eq!(state.release(LifoId(2)), Ok(()));
    assert!(!state.active().is_empty());
    assert_eq!(state.active(), &[LifoId(1)]);
}

// --- Feature E: Quantitative @0 Ghost Linearity & Erasure ---

#[test]
fn t2_ghost_non_interference_all_runtime_use_kinds() {
    let mut ctx = GhostContext::new();
    let ghost_id = GhostId(1);
    assert_eq!(
        ctx.insert(
            ghost_id,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );

    let all_kinds = [
        RuntimeUseKind::ReturnValue,
        RuntimeUseKind::ControlFlowBranch,
        RuntimeUseKind::PointerIndex,
        RuntimeUseKind::EffectIo,
    ];
    for use_kind in all_kinds {
        assert_eq!(
            ctx.check_use(ghost_id, GhostPresence::Runtime, use_kind),
            Err(GhostError::GhostUsedInRuntime {
                id: ghost_id,
                use_kind,
            })
        );
    }
}

#[test]
fn t2_ghost_rejects_effectful_ghost_use_and_uninitialized_out() {
    let mut ctx = GhostContext::new();
    let val_id = GhostId(1);
    let out_id = GhostId(2);
    assert_eq!(
        ctx.insert(
            val_id,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            out_id,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Out,
            }
        ),
        Ok(())
    );

    assert_eq!(
        ctx.check_use(val_id, GhostPresence::Ghost, RuntimeUseKind::EffectIo),
        Err(GhostError::EffectfulGhostUse { id: val_id })
    );
    assert_eq!(
        ctx.check_use(out_id, GhostPresence::Ghost, RuntimeUseKind::ReturnValue),
        Err(GhostError::UninitializedObservation { id: out_id })
    );
    assert_eq!(
        ctx.check_use(out_id, GhostPresence::Runtime, RuntimeUseKind::ReturnValue),
        Err(GhostError::UninitializedObservation { id: out_id })
    );

    let pred = ctx.scale_zero_for_predicate();
    assert!(!pred.bindings().contains_key(&out_id));
}

#[test]
fn t2_ghost_rejects_erasure_with_live_linear_or_mut_or_out_ghost() {
    let residual_cases = [
        (
            GhostId(1),
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            },
        ),
        (
            GhostId(2),
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Mut,
            },
        ),
        (
            GhostId(3),
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Out,
            },
        ),
    ];

    for (id, binding) in residual_cases {
        let mut ctx = GhostContext::new();
        assert_eq!(ctx.insert(id, binding), Ok(()));
        assert_eq!(
            ctx.erase_ghosts(),
            Err(GhostError::NonDiscardableResidual {
                id,
                mode: binding.mode,
                kind: binding.kind,
            })
        );
    }

    // take_owned rejects presence mismatch and non-Own kinds.
    let mut ctx = GhostContext::new();
    let g_own = GhostId(10);
    let g_shr = GhostId(11);
    assert_eq!(
        ctx.insert(
            g_own,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            g_shr,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Shr,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.take_owned(g_own, GhostPresence::Runtime),
        Err(GhostError::InvalidOwnedUse { id: g_own })
    );
    assert_eq!(
        ctx.take_owned(g_shr, GhostPresence::Ghost),
        Err(GhostError::InvalidOwnedUse { id: g_shr })
    );
}

#[test]
fn t2_ghost_rejects_ordered_owner_and_duplicate_insert() {
    let mut ctx = GhostContext::new();
    let g_lifo = GhostId(1);
    let rt_lifo = GhostId(2);
    let shr_lifo = GhostId(3);

    assert_eq!(
        ctx.insert(
            g_lifo,
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Err(GhostError::OrderedOwnerRequiresStack { id: g_lifo })
    );
    assert_eq!(
        ctx.insert(
            rt_lifo,
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Err(GhostError::OrderedOwnerRequiresStack { id: rt_lifo })
    );

    // Shr + Lifo is allowed, and duplicate insert is rejected.
    let shr_binding = Binding {
        mode: irq_guard_mode(),
        presence: GhostPresence::Runtime,
        kind: PlaceKind::Shr,
    };
    assert_eq!(ctx.insert(shr_lifo, shr_binding), Ok(()));
    assert_eq!(
        ctx.insert(shr_lifo, shr_binding),
        Err(GhostError::DuplicateBinding { id: shr_lifo })
    );
}

#[test]
fn t2_ghost_split_and_closure_capture_negative_matrix() {
    // Nonlinear duplicate in split.
    let mut ctx_dup = GhostContext::new();
    let lin_id = GhostId(1);
    assert_eq!(
        ctx_dup.insert(
            lin_id,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx_dup.split(|_, _| SplitChoice::Both),
        Err(GhostError::NonlinearDuplicateInSplit { id: lin_id })
    );
    assert_eq!(
        ctx_dup.split(|_, _| SplitChoice::Omit),
        Err(GhostError::UnconsumedLinearInSplit { id: lin_id })
    );

    // NonOwnedSplit for Mut/Out with Both or Omit.
    for kind in [PlaceKind::Mut, PlaceKind::Out] {
        let mut ctx_non_own = GhostContext::new();
        let id = GhostId(2);
        assert_eq!(
            ctx_non_own.insert(
                id,
                Binding {
                    mode: ModeVec::BOTTOM,
                    presence: GhostPresence::Runtime,
                    kind,
                }
            ),
            Ok(())
        );
        assert_eq!(
            ctx_non_own.split(|_, _| SplitChoice::Both),
            Err(GhostError::NonOwnedSplit { id, kind })
        );
        assert_eq!(
            ctx_non_own.split(|_, _| SplitChoice::Omit),
            Err(GhostError::NonOwnedSplit { id, kind })
        );
        assert_eq!(
            ctx_non_own.check_closure_capture(ModeVec::TOP, GhostPresence::Runtime),
            Err(GhostError::BorrowedOrOutCapturedInClosure { id, kind })
        );
    }

    // ClosureModeExceeded and cross-presence capture.
    let mut ctx_cap = GhostContext::new();
    let pin_id = GhostId(3);
    assert_eq!(
        ctx_cap.insert(
            pin_id,
            Binding {
                mode: pinned_affine_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx_cap.check_closure_capture(ModeVec::NOMINAL_DEFAULT, GhostPresence::Runtime),
        Err(GhostError::ClosureModeExceeded {
            id: pin_id,
            captured: pinned_affine_mode(),
            fn_mode: ModeVec::NOMINAL_DEFAULT,
        })
    );
    assert_eq!(
        ctx_cap.check_closure_capture(ModeVec::TOP, GhostPresence::Ghost),
        Err(GhostError::InvalidOwnedUse { id: pin_id })
    );
}

// ============================================================================
// Tier 3: Pairwise Cross-Feature Combinations (8 tests)
// ============================================================================

#[test]
fn t3_mode_vec_x_modal_kind_and_mode_cross_parity() {
    for m in all_valid_modes() {
        let concrete = modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: m,
                cap: None,
            }],
        );
        let mut delta = KindEnv::default();
        delta.bind_var("T", m);
        let opt_t = option_adt(KindType::Var("T".to_string()));
        let generic = mode_cross::infer_modal_kind(&delta, &opt_t);

        if m.is_lifo() {
            assert_eq!(
                concrete,
                Err(InvalidFieldKind::OrderedField {
                    field_index: 0,
                    effective: m,
                })
            );
            assert_eq!(
                generic,
                Err(ModeJudgmentError::OrderedField {
                    adt: "Option".to_string(),
                    field: "value".to_string(),
                })
            );
        } else {
            assert_eq!(concrete, Ok(m));
            assert_eq!(generic, Ok(m));
            assert_eq!(mode_cross::mode_cross(&delta, &opt_t, ModeVec::TOP), Ok(m));
        }
    }
}

#[test]
fn t3_capsule_x_mode_vec_seal_then_kinding_and_sub_mode() {
    let arena_heap = [
        Node {
            mode: pinned_linear_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![0],
            outer_capability: false,
            thread_affine: false,
        },
    ];
    let sealed_mode = capsule::seal(&arena_heap, 0, true, &[]).expect("arena seals");
    assert_eq!(sealed_mode, portable_linear_mode());

    let container_mode = modal_kind::adt_kind(
        ModeVec::BOTTOM,
        &[FieldKind {
            intrinsic: sealed_mode,
            cap: None,
        }],
    )
    .expect("sealed capsule fits in portable ADT");
    assert!(container_mode.is_portable());
    assert_eq!(
        mode_cross::sub_mode(container_mode, portable_linear_mode()),
        Ok(portable_linear_mode())
    );
}

#[test]
fn t3_capsule_x_lifo_guard_cannot_escape_into_capsule_or_adt() {
    let guard = irq_guard_mode();

    // Rejected by capsule::seal.
    let heap = [Node {
        mode: guard,
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&heap, 0, true, &[]),
        Err(IsolationError::Ordered)
    );

    // Rejected by modal_kind::adt_kind.
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: guard,
                cap: None,
            }]
        ),
        Err(InvalidFieldKind::OrderedField {
            field_index: 0,
            effective: guard,
        })
    );

    // Rejected by mode_cross::infer_modal_kind.
    let mut delta = KindEnv::default();
    delta.bind_var("G", guard);
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &option_adt(KindType::Var("G".to_string()))),
        Err(ModeJudgmentError::OrderedField {
            adt: "Option".to_string(),
            field: "value".to_string(),
        })
    );

    // Rejected by mode_cross::check_var_use.
    let gamma = [VarContextEntry {
        name: "g".to_string(),
        presence: CrossPresence::Runtime,
        mode: guard,
        ownership: PlaceOwnership::Own,
        initialized: true,
    }];
    assert_eq!(
        mode_cross::check_var_use(&gamma, CrossPresence::Runtime, "g"),
        Err(ModeJudgmentError::OrderedBindingRequiresStack {
            name: "g".to_string(),
        })
    );

    // Rejected by ghost::Context::insert.
    let mut gctx = GhostContext::new();
    let gid = GhostId(1);
    assert_eq!(
        gctx.insert(
            gid,
            Binding {
                mode: guard,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Err(GhostError::OrderedOwnerRequiresStack { id: gid })
    );

    // Properly tracked by LifoState.
    let mut lifo = LifoState::new(LIFO_CAPACITY_SMALL);
    assert_eq!(lifo.acquire(LifoId(1)), Ok(()));
    assert_eq!(lifo.release(LifoId(1)), Ok(()));
}

#[test]
fn t3_ghost_x_mode_cross_presence_and_discardability_agreement() {
    // @0 ghost in @1 runtime is rejected by both models.
    let mut gctx = GhostContext::new();
    let gid = GhostId(1);
    assert_eq!(
        gctx.insert(
            gid,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        gctx.check_use(gid, GhostPresence::Runtime, RuntimeUseKind::ReturnValue),
        Err(GhostError::GhostUsedInRuntime {
            id: gid,
            use_kind: RuntimeUseKind::ReturnValue,
        })
    );
    let gamma_ghost = [VarContextEntry {
        name: "g".to_string(),
        presence: CrossPresence::Ghost,
        mode: ModeVec::BOTTOM,
        ownership: PlaceOwnership::Own,
        initialized: true,
    }];
    assert_eq!(
        mode_cross::check_var_use(&gamma_ghost, CrossPresence::Runtime, "g"),
        Err(ModeJudgmentError::PresenceViolation {
            name: "g".to_string(),
            ctx_presence: CrossPresence::Runtime,
            binding_presence: CrossPresence::Ghost,
        })
    );

    // Shr borrow of linear + lifo is discardable in both models.
    let mut shr_ctx = GhostContext::new();
    assert_eq!(
        shr_ctx.insert(
            GhostId(2),
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Shr,
            }
        ),
        Ok(())
    );
    assert_eq!(shr_ctx.is_discardable(), Ok(()));

    let shr_entry = VarContextEntry {
        name: "g_ref".to_string(),
        presence: CrossPresence::Runtime,
        mode: irq_guard_mode(),
        ownership: PlaceOwnership::SharedBorrow,
        initialized: true,
    };
    assert!(shr_entry.is_discardable());
}

#[test]
fn t3_ghost_x_capsule_sealed_mode_in_closure_capture() {
    let heap = [Node {
        mode: pinned_affine_mode(),
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    let sealed = capsule::seal(&heap, 0, true, &[]).expect("seals to portable affine");
    assert_eq!(sealed, ModeVec::NOMINAL_DEFAULT);

    // Unsealed pinned binding cannot enter a portable closure.
    let mut unsealed_ctx = GhostContext::new();
    let id = GhostId(1);
    assert_eq!(
        unsealed_ctx.insert(
            id,
            Binding {
                mode: pinned_affine_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        unsealed_ctx.check_closure_capture(ModeVec::NOMINAL_DEFAULT, GhostPresence::Runtime),
        Err(GhostError::ClosureModeExceeded {
            id,
            captured: pinned_affine_mode(),
            fn_mode: ModeVec::NOMINAL_DEFAULT,
        })
    );

    // Sealed capsule binding can enter the same portable closure.
    let mut sealed_ctx = GhostContext::new();
    assert_eq!(
        sealed_ctx.insert(
            id,
            Binding {
                mode: sealed,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        sealed_ctx.check_closure_capture(ModeVec::NOMINAL_DEFAULT, GhostPresence::Runtime),
        Ok(())
    );
}

#[test]
fn t3_mode_cross_nested_capture_avoiding_substitution_with_field_floors() {
    // Outer[U] { inner: Inner[T] { payload: T @@ linear + pinned } },
    // substituting T -> Var("U") must avoid capturing the inner binder U.
    let inner = KindType::Adt {
        name: "Inner".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec!["T".to_string()],
        fields: vec![AdtFieldKind {
            name: "payload".to_string(),
            ty: KindType::Var("T".to_string()),
            override_mode: Some(pinned_linear_mode()),
        }],
        type_args: vec![KindType::Var("T".to_string())],
    };
    let outer = KindType::Adt {
        name: "Outer".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec!["U".to_string()],
        fields: vec![AdtFieldKind {
            name: "inner".to_string(),
            ty: inner,
            override_mode: None,
        }],
        type_args: vec![KindType::Prim(PrimKind::U64)],
    };

    let mut subst = BTreeMap::new();
    subst.insert("T".to_string(), KindType::Var("U".to_string()));
    let substituted = outer.substitute(&subst);

    let mut delta = KindEnv::default();
    delta.bind_var("U", ModeVec::BOTTOM);
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &substituted),
        Ok(pinned_linear_mode())
    );
    assert_eq!(
        mode_cross::mode_cross(&delta, &substituted, ModeVec::TOP),
        Ok(pinned_linear_mode())
    );
}

#[test]
fn t3_ghost_x_lifo_shared_view_of_active_lifo_guard() {
    let mut lifo = LifoState::new(LIFO_CAPACITY_SMALL);
    let g_lifo = LifoId(1);
    assert_eq!(lifo.acquire(g_lifo), Ok(()));

    let mut ctx = GhostContext::new();
    let g_ref = GhostId(1);
    assert_eq!(
        ctx.insert(
            g_ref,
            Binding {
                mode: irq_guard_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Shr,
            }
        ),
        Ok(())
    );

    let pred = ctx.scale_zero_for_predicate();
    let (left, right) = pred
        .split(|_, _| SplitChoice::Both)
        .expect("split shr view");
    assert_eq!(left.is_discardable(), Ok(()));
    assert_eq!(right.is_discardable(), Ok(()));
    assert_eq!(ctx.is_discardable(), Ok(()));

    assert_eq!(lifo.release(g_lifo), Ok(()));
    assert!(lifo.active().is_empty());
}

#[test]
fn t3_ghost_split_then_independent_erasure_across_branches() {
    let mut ctx = GhostContext::new();
    let g_lin = GhostId(1);
    let g_copy = GhostId(2);
    let rt_lin = GhostId(3);
    let rt_copy = GhostId(4);

    assert_eq!(
        ctx.insert(
            g_lin,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            g_copy,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            rt_lin,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            rt_copy,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );

    let (mut left, right) = ctx
        .split(|id, _| {
            if id == g_lin || id == rt_lin {
                SplitChoice::Left
            } else {
                SplitChoice::Both
            }
        })
        .expect("split succeeds");

    // Left discharges its @0 linear witness; right has no @0 linear obligation.
    assert!(left.take_owned(g_lin, GhostPresence::Ghost).is_ok());

    let left_erased = left.erase_ghosts().expect("left erases cleanly");
    let right_erased = right.erase_ghosts().expect("right erases cleanly");

    assert_eq!(left_erased.bindings().len(), 2);
    assert!(left_erased.bindings().contains_key(&rt_lin));
    assert!(left_erased.bindings().contains_key(&rt_copy));

    assert_eq!(right_erased.bindings().len(), 1);
    assert!(right_erased.bindings().contains_key(&rt_copy));
}

// ============================================================================
// Tier 4: Realistic Multi-Feature End-User Scenarios (6 scenarios)
// ============================================================================

#[test]
fn t4_scenario_dma_ring_buffer_lifo_guard_with_ghost_slot_permit() {
    // 1. Acquire IrqGuard and arena Watermark on the LIFO stack.
    let mut lifo = LifoState::new(LIFO_CAPACITY_SMALL);
    let irq_guard = LifoId(1);
    let watermark = LifoId(2);
    assert_eq!(lifo.acquire(irq_guard), Ok(()));
    assert_eq!(lifo.acquire(watermark), Ok(()));

    // 2. Track @0 linear DmaSlotPerm, @1 copy Slice, and @1 out DmaStatus.
    let mut ctx = GhostContext::new();
    let slot_perm = GhostId(10);
    let slice_buf = GhostId(11);
    let dma_status = GhostId(12);

    assert_eq!(
        ctx.insert(
            slot_perm,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            slice_buf,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            dma_status,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Out,
            }
        ),
        Ok(())
    );

    // 3. Uninitialized DmaStatus cannot be observed by @0 predicate.
    assert_eq!(
        ctx.check_use(
            dma_status,
            GhostPresence::Ghost,
            RuntimeUseKind::ReturnValue
        ),
        Err(GhostError::UninitializedObservation { id: dma_status })
    );
    assert!(
        !ctx.scale_zero_for_predicate()
            .bindings()
            .contains_key(&dma_status)
    );

    // 4. @0 DmaSlotPerm cannot steer runtime control flow or pointer indexing.
    assert_eq!(
        ctx.check_use(
            slot_perm,
            GhostPresence::Runtime,
            RuntimeUseKind::ControlFlowBranch
        ),
        Err(GhostError::GhostUsedInRuntime {
            id: slot_perm,
            use_kind: RuntimeUseKind::ControlFlowBranch,
        })
    );
    assert_eq!(
        ctx.check_use(
            slot_perm,
            GhostPresence::Runtime,
            RuntimeUseKind::PointerIndex
        ),
        Err(GhostError::GhostUsedInRuntime {
            id: slot_perm,
            use_kind: RuntimeUseKind::PointerIndex,
        })
    );

    // 5. Premature erasure fails while @0 linear DmaSlotPerm is live.
    assert!(matches!(
        ctx.erase_ghosts(),
        Err(GhostError::NonDiscardableResidual { id, .. }) if id == slot_perm
    ));

    // 6. Discharge @0 DmaSlotPerm and verify zero runtime footprint after erasure.
    assert!(ctx.take_owned(slot_perm, GhostPresence::Ghost).is_ok());
    let erased = ctx
        .erase_ghosts()
        .expect("erasure succeeds after discharge");
    assert!(!erased.bindings().contains_key(&slot_perm));
    assert!(erased.bindings().contains_key(&slice_buf));
    assert!(erased.bindings().contains_key(&dma_status));

    // 7. Release Watermark then IrqGuard in strict LIFO order.
    assert_eq!(lifo.release(watermark), Ok(()));
    assert_eq!(lifo.release(irq_guard), Ok(()));
    assert!(lifo.active().is_empty());
}

#[test]
fn t4_scenario_thread_local_cyclic_slot_arena_sealed_into_portable_capsule() {
    let mut arena = vec![
        Node {
            mode: pinned_linear_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![0, 2],
            outer_capability: false,
            thread_affine: false,
        },
        Node {
            mode: pinned_affine_mode(),
            edges: vec![1],
            outer_capability: false,
            thread_affine: false,
        },
    ];

    // Active external borrow into interior node 1 blocks sealing.
    assert_eq!(
        capsule::seal(&arena, 0, true, &[1]),
        Err(IsolationError::ExternalAlias)
    );

    // Attaching a thread-affine UI handle blocks sealing.
    arena[2].thread_affine = true;
    assert_eq!(
        capsule::seal(&arena, 0, true, &[]),
        Err(IsolationError::ThreadAffine)
    );

    // After dropping external borrow and detaching UI handle, arena seals cleanly.
    arena[2].thread_affine = false;
    let sealed_arena = capsule::seal(&arena, 0, true, &[]).expect("cyclic arena seals");
    assert_eq!(sealed_arena, portable_linear_mode());

    // Wrap sealed Capsule[SlotArena] in Option[Capsule[SlotArena]] via infer_modal_kind.
    let mut delta = KindEnv::default();
    delta.bind_var("CapsuleArena", sealed_arena);
    let opt_cap = option_adt(KindType::Var("CapsuleArena".to_string()));
    let opt_cap_kind =
        mode_cross::infer_modal_kind(&delta, &opt_cap).expect("Option[Capsule[SlotArena]]");
    assert_eq!(opt_cap_kind, portable_linear_mode());

    // Worker closure with portable + linear bound admits capturing Option[Capsule[SlotArena]].
    let mut worker_ctx = GhostContext::new();
    assert_eq!(
        worker_ctx.insert(
            GhostId(1),
            Binding {
                mode: opt_cap_kind,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        worker_ctx.check_closure_capture(portable_linear_mode(), GhostPresence::Runtime),
        Ok(())
    );
}

#[test]
fn t4_scenario_polymorphic_option_and_result_mode_crossing_pipeline() {
    let mut delta = KindEnv::default();
    delta.bind_var("BufferPoolSlice", ModeVec::NOMINAL_DEFAULT);
    delta.bind_var("WriteTxn", portable_linear_mode());
    delta.bind_var("IrqGuard", irq_guard_mode());

    let opt_u64 = option_adt(KindType::Prim(PrimKind::U64));
    let opt_buf = option_adt(KindType::Var("BufferPoolSlice".to_string()));
    let opt_txn = option_adt(KindType::Var("WriteTxn".to_string()));
    let res_txn = result_adt(
        KindType::Var("WriteTxn".to_string()),
        KindType::Prim(PrimKind::U32),
    );

    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_u64),
        Ok(ModeVec::BOTTOM)
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_buf),
        Ok(ModeVec::NOMINAL_DEFAULT)
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &opt_txn),
        Ok(portable_linear_mode())
    );
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &res_txn),
        Ok(portable_linear_mode())
    );

    // Generic helper weakens Option[u64] to Linear, then mode_cross recovers Copy.
    assert_eq!(
        mode_cross::sub_mode(ModeVec::BOTTOM, portable_linear_mode()),
        Ok(portable_linear_mode())
    );
    assert_eq!(
        mode_cross::mode_cross(&delta, &opt_u64, portable_linear_mode()),
        Ok(ModeVec::BOTTOM)
    );

    // Option[WriteTxn] stays Linear and refuses crossing to Affine.
    assert_eq!(
        mode_cross::mode_cross(&delta, &opt_txn, ModeVec::NOMINAL_DEFAULT),
        Err(ModeJudgmentError::ModeOrderViolation {
            actual: portable_linear_mode(),
            required: ModeVec::NOMINAL_DEFAULT,
        })
    );

    // Option[IrqGuard] is rejected as OrderedField.
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &option_adt(KindType::Var("IrqGuard".to_string()))),
        Err(ModeJudgmentError::OrderedField {
            adt: "Option".to_string(),
            field: "value".to_string(),
        })
    );

    // Result[u64 @@ linear, u64] raises floor to Linear; Result[WriteTxn @@ copy, u64] fails E0105.
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[
                FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: Some(portable_linear_mode()),
                },
                FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: None,
                },
            ]
        ),
        Ok(portable_linear_mode())
    );
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[
                FieldKind {
                    intrinsic: portable_linear_mode(),
                    cap: Some(ModeVec::BOTTOM),
                },
                FieldKind {
                    intrinsic: ModeVec::BOTTOM,
                    cap: None,
                },
            ]
        ),
        Err(InvalidFieldKind::WeakenedCap {
            field_index: 0,
            intrinsic: portable_linear_mode(),
            cap: ModeVec::BOTTOM,
        })
    );
}

#[test]
fn t4_scenario_proof_carrying_linear_protocol_with_readonly_runtime_views() {
    let mut ctx = GhostContext::new();
    let write_txn = GhostId(1);
    let commit_proof = GhostId(2);
    let len_index = GhostId(3);

    assert_eq!(
        ctx.insert(
            write_txn,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            commit_proof,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        ctx.insert(
            len_index,
            Binding {
                mode: ModeVec::BOTTOM,
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );

    // Pure predicate view inspects @1 WriteTxn as (Ghost, Shr) and rejects EffectIo.
    let mut pred = ctx.scale_zero_for_predicate();
    assert_eq!(
        pred.check_use(write_txn, GhostPresence::Ghost, RuntimeUseKind::ReturnValue)
            .map(|b| (b.presence, b.kind)),
        Ok((GhostPresence::Ghost, PlaceKind::Shr))
    );
    assert_eq!(
        pred.check_use(write_txn, GhostPresence::Ghost, RuntimeUseKind::EffectIo),
        Err(GhostError::EffectfulGhostUse { id: write_txn })
    );
    assert_eq!(
        pred.take_owned(write_txn, GhostPresence::Ghost),
        Err(GhostError::InvalidOwnedUse { id: write_txn })
    );

    // Discharge CommitProof in ghost context, then erase ghosts.
    assert!(ctx.take_owned(commit_proof, GhostPresence::Ghost).is_ok());
    let mut runtime_ctx = ctx.erase_ghosts().expect("erasure succeeds");
    assert_eq!(runtime_ctx.bindings().len(), 1);
    assert!(runtime_ctx.bindings().contains_key(&write_txn));

    // @1 WriteTxn remains non-discardable until consumed at runtime.
    assert!(matches!(
        runtime_ctx.is_discardable(),
        Err(GhostError::NonDiscardableResidual { id, .. }) if id == write_txn
    ));
    assert!(
        runtime_ctx
            .take_owned(write_txn, GhostPresence::Runtime)
            .is_ok()
    );
    assert_eq!(runtime_ctx.is_discardable(), Ok(()));
}

#[test]
fn t4_scenario_branched_control_flow_lifo_and_ghost_reconvergence() {
    let mut base_lifo = LifoState::new(LIFO_CAPACITY_DEEP);
    let irq_guard = LifoId(1);
    assert_eq!(base_lifo.acquire(irq_guard), Ok(()));

    let mut base_ghost = GhostContext::new();
    let witness = GhostId(1);
    let buffer = GhostId(2);
    assert_eq!(
        base_ghost.insert(
            witness,
            Binding {
                mode: portable_linear_mode(),
                presence: GhostPresence::Ghost,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );
    assert_eq!(
        base_ghost.insert(
            buffer,
            Binding {
                mode: ModeVec::NOMINAL_DEFAULT,
                presence: GhostPresence::Runtime,
                kind: PlaceKind::Own,
            }
        ),
        Ok(())
    );

    // Left branch: acquire/release watermark 2, discharge witness, drop affine buffer.
    let mut left_lifo = base_lifo.clone();
    assert_eq!(left_lifo.acquire(LifoId(2)), Ok(()));
    assert_eq!(left_lifo.release(LifoId(2)), Ok(()));
    let mut left_ghost = base_ghost.clone();
    assert!(left_ghost.take_owned(witness, GhostPresence::Ghost).is_ok());
    assert!(
        left_ghost
            .take_owned(buffer, GhostPresence::Runtime)
            .is_ok()
    );

    // Right branch: forgets to release watermark 3 -> can_join fails.
    let mut right_lifo = base_lifo.clone();
    assert_eq!(right_lifo.acquire(LifoId(3)), Ok(()));
    assert!(!left_lifo.can_join(&right_lifo));

    // Fix right branch: release watermark 3, discharge witness, keep affine buffer.
    assert_eq!(right_lifo.release(LifoId(3)), Ok(()));
    assert!(left_lifo.can_join(&right_lifo));

    let mut right_ghost = base_ghost;
    assert!(
        right_ghost
            .take_owned(witness, GhostPresence::Ghost)
            .is_ok()
    );

    let left_rt = left_ghost.erase_ghosts().expect("left erases");
    let right_rt = right_ghost.erase_ghosts().expect("right erases");
    assert_eq!(left_rt.is_discardable(), Ok(()));
    assert_eq!(right_rt.is_discardable(), Ok(()));

    // Unwind outer IrqGuard after reconvergence.
    assert_eq!(left_lifo.release(irq_guard), Ok(()));
    assert!(left_lifo.active().is_empty());
}

#[test]
fn t4_scenario_contended_shared_transfer_vs_uncontended_capsule_boundary() {
    let buffer_mode = pinned_affine_mode();
    let contended_buffer = buffer_mode.as_contended();

    // Sharing via as_contended preserves usage/portability/order but blocks Capsule sealing.
    assert_eq!(contended_buffer.usage(), Usage::Affine);
    assert_eq!(contended_buffer.portability(), Portability::Pinned);
    assert_eq!(contended_buffer.order(), Order::Unordered);
    assert_eq!(
        contended_buffer.try_seal_capsule(clean_capsule_evidence()),
        None
    );

    let contended_heap = [Node {
        mode: contended_buffer,
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&contended_heap, 0, true, &[]),
        Err(IsolationError::Contended)
    );

    // Uncontended pinned SlotArena seals into a portable Capsule.
    let uncontended_heap = [Node {
        mode: buffer_mode,
        edges: vec![],
        outer_capability: false,
        thread_affine: false,
    }];
    assert_eq!(
        capsule::seal(&uncontended_heap, 0, true, &[]),
        Ok(ModeVec::NOMINAL_DEFAULT)
    );

    // Contended field in an ADT cannot be weakened back to Uncontended.
    assert_eq!(
        modal_kind::adt_kind(
            ModeVec::BOTTOM,
            &[FieldKind {
                intrinsic: contended_buffer,
                cap: Some(buffer_mode),
            }]
        ),
        Err(InvalidFieldKind::WeakenedCap {
            field_index: 0,
            intrinsic: contended_buffer,
            cap: buffer_mode,
        })
    );

    let mut delta = KindEnv::default();
    delta.bind_var("SharedBuf", contended_buffer);
    let bad_adt = KindType::Adt {
        name: "UnsharedWrap".to_string(),
        decl_mode: ModeVec::BOTTOM,
        params: vec![],
        fields: vec![AdtFieldKind {
            name: "buf".to_string(),
            ty: KindType::Var("SharedBuf".to_string()),
            override_mode: Some(buffer_mode),
        }],
        type_args: vec![],
    };
    assert_eq!(
        mode_cross::infer_modal_kind(&delta, &bad_adt),
        Err(ModeJudgmentError::FieldModalityViolation {
            adt: "UnsharedWrap".to_string(),
            field: "buf".to_string(),
            component_kind: contended_buffer,
            override_mode: buffer_mode,
        })
    );
}
