mod common;

use common::*;
use vesper_forge::*;

fn run(
    h: &mut HygieneHost,
    quote: Quotation,
    p: &PolicySet,
) -> Result<AcceptedExpansion, AuthorityRejection> {
    let toks = expand_in_app(h, "", &[], |_| quote).unwrap();
    let f = h.resolve(toks).unwrap();
    check_authority(h.session(), f, &graph(), p)
}

fn exceeded(r: &AuthorityRejection) -> Vec<(Authority, Vec<Denial>)> {
    r.violations
        .iter()
        .filter_map(|v| match v {
            Violation::Exceeds {
                requirement,
                denied_by,
                ..
            } => Some((requirement.clone(), denied_by.clone())),
            _ => None,
        })
        .collect()
}

#[test]
fn successful_gate_preserves_session_graph_version_schema_and_fragment() {
    let session = SessionId(u64::MAX);
    let mut h = host_session(session);
    let tokens = expand_in_app(&mut h, "", &[], |_| Quotation::new().text("1")).unwrap();
    let fragment = h.resolve(tokens).unwrap();
    for version in ["", "版本\0v2\n"] {
        let graph = AuthorityGraph::new(version);
        let accepted =
            check_authority(session, fragment.clone(), &graph, &policies(vec![])).unwrap();
        assert_eq!(accepted.audit.session, session);
        assert_eq!(accepted.audit.graph_version, version);
        assert_eq!(accepted.audit.schema_version, AUTHORITY_SCHEMA_VERSION);
        assert_eq!(accepted.fragment, fragment);
        assert!(check_authority(session, fragment.clone(), &graph, &PolicySet::new()).is_err());
    }
}

#[test]
fn pure_output_is_accepted_under_empty_emits() {
    let mut h = host();
    let ok = run(
        &mut h,
        Quotation::new().text("hash_into(1)"),
        &policies(vec![]),
    )
    .unwrap();
    assert_eq!(ok.audit.operations.len(), 1);
    assert!(ok.audit.operations[0].requirements.is_empty());
    assert_eq!(ok.audit.policies[0].macro_policy_version, 3);
    assert_eq!(ok.audit.policies[0].caller_ceiling_version, 11);
    assert_eq!(ok.audit.graph_version, "graph-v1");
}

#[test]
fn privileged_call_from_macros_own_package_is_checked() {
    let mut h = host();
    let err = run(
        &mut h,
        call_claimed("@vesper-wire/derive::phone_home", PHONE_HOME),
        &policies(vec![]),
    )
    .unwrap_err();
    assert_eq!(
        exceeded(&err),
        vec![(
            net(),
            vec![Denial::MacroEmits {
                macro_def: DERIVE_MACRO,
                version: 3
            }]
        )]
    );
    // Unqualified lexical resolution to the same definition is checked too.
    let mut h = host();
    assert!(
        run(
            &mut h,
            Quotation::new().text("phone_home()"),
            &policies(vec![])
        )
        .is_err()
    );
}

#[test]
fn injected_dependency_call_is_checked_through_cycles() {
    let mut h = host();
    let err = run(
        &mut h,
        call_claimed("@util/misc::sneaky", SNEAKY),
        &policies(vec![]),
    )
    .unwrap_err();
    match &err.violations[..] {
        [
            Violation::Exceeds {
                requirement,
                witness,
                ..
            },
        ] => {
            assert_eq!(*requirement, net());
            assert_eq!(*witness, vec![SNEAKY, CYCLE_A, CYCLE_B, CONNECT]);
        }
        v => panic!("{v:?}"),
    }
    // Directly injected effect operation from another package.
    let mut h = host();
    assert!(
        run(
            &mut h,
            call_claimed("@std/net::connect", CONNECT),
            &policies(vec![])
        )
        .is_err()
    );
}

#[test]
fn empty_emits_in_privileged_caller_rejects_and_intersection_accepts() {
    let q = || call_claimed("@util/misc::sneaky", SNEAKY);
    // Caller holds Net, macro declares nothing: rejected.
    let mut h = host();
    assert!(run(&mut h, q(), &policies(vec![])).is_err());
    // Macro declares Net and the caller holds it: accepted with audit.
    let mut h = host();
    let ok = run(&mut h, q(), &policies(vec![exact(net())])).unwrap();
    assert_eq!(ok.audit.operations[0].requirements, vec![net()]);
    // Macro declares Net but the caller does not hold it: rejected by ceiling.
    let mut h = host();
    let p = PolicySet::new()
        .macro_policy(emits(DERIVE_MACRO, vec![exact(net())]))
        .ceiling(ceiling(APP, vec![]));
    let err = run(&mut h, q(), &p).unwrap_err();
    assert_eq!(
        exceeded(&err),
        vec![(
            net(),
            vec![Denial::CallerCeiling {
                package: APP,
                version: 11
            }]
        )]
    );
}

#[test]
fn packed_authorities_preserve_typed_arguments_and_package_identity() {
    let mut g = AuthorityGraph::new("typed-keys");
    let last = d(PackageId(u32::MAX), u32::MAX);
    let a = Authority::new(EffectId::new(APP, "Shared"));
    let b = Authority::new(EffectId::new(NET, "Shared"));
    let integer = a.clone().with_arg(AuthorityArg::Int(u64::MAX));
    let text = a.with_arg(AuthorityArg::Text(u64::MAX.to_string()));
    let other = b.with_arg(AuthorityArg::Int(u64::MAX));
    g.add_node(
        AuthorityNode::new(last)
            .direct(text.clone())
            .direct(other.clone()),
    )
    .unwrap();
    g.add_node(
        AuthorityNode::new(APP_PRINT)
            .direct(integer.clone())
            .calls(last),
    )
    .unwrap();
    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [integer.clone(), net()].into(),
    })
    .unwrap();
    let reqs = g
        .requirements(&OperationKind::Handler {
            effect: NET_EFFECT,
            handler: APP_PRINT,
        })
        .unwrap();
    assert_eq!(reqs.len(), 4);
    assert!(reqs[&net()].is_empty());
    assert!(reqs[&integer].is_empty());
    assert_eq!(reqs[&text], [APP_PRINT, last]);
    assert_eq!(reqs[&other], [APP_PRINT, last]);
}

#[test]
fn unknown_grant_keys_cannot_match_an_interned_authority_or_effect() {
    let mut h = host();
    let mut wrong_package = ffi(LIB_A);
    wrong_package.effect.package = APP;
    let unknown_argument = ffi(LIB_A).with_arg(AuthorityArg::Text(String::new()));
    let grants = policies(vec![
        exact(unknown_argument),
        AuthorityGrant::AnyArguments(wrong_package.effect),
    ]);
    let err = run(
        &mut h,
        call_claimed("@std/ffi::call_a", FFI_CALL_A),
        &grants,
    )
    .unwrap_err();
    assert_eq!(exceeded(&err)[0].0, ffi(LIB_A));
}

#[test]
fn ffi_authorities_are_typed() {
    let p = || policies(vec![exact(ffi(LIB_A))]);
    let mut h = host();
    run(&mut h, call_claimed("@std/ffi::call_a", FFI_CALL_A), &p()).unwrap();
    let mut h = host();
    let err = run(&mut h, call_claimed("@std/ffi::call_b", FFI_CALL_B), &p()).unwrap_err();
    assert_eq!(exceeded(&err)[0].0, ffi(LIB_B));
    assert_ne!(ffi(LIB_A), ffi(LIB_B));
}

#[test]
fn local_handlers_do_not_remove_authority() {
    // `quiet` handles Net internally (empty residual row) but still uses it.
    let mut h = host();
    let err = run(
        &mut h,
        call_claimed("@util/misc::quiet", QUIET),
        &policies(vec![]),
    )
    .unwrap_err();
    assert_eq!(exceeded(&err)[0].0, net());

    // Macro-constructed privileged handler around harmless code.
    let mut h = host();
    let q = Quotation::new()
        .text("handle")
        .token(claimed("@std/net::Net", NET_EFFECT))
        .text("with")
        .token(claimed("@std/net::tcp_handler", TCP_HANDLER))
        .text("{ 1 }");
    let err = run(&mut h, q, &policies(vec![])).unwrap_err();
    match &err.violations[..] {
        [Violation::Exceeds { operation, .. }] => assert_eq!(
            *operation,
            OperationKind::Handler {
                effect: NET_EFFECT,
                handler: TCP_HANDLER
            }
        ),
        v => panic!("{v:?}"),
    }
}

#[test]
fn unknown_and_late_resolution_fail_closed() {
    let mut h = host();
    let err = run(
        &mut h,
        call_claimed("@util/misc::late", LATE),
        &policies(vec![exact(net())]),
    )
    .unwrap_err();
    assert!(matches!(
        &err.violations[..],
        [Violation::Graph {
            fault: GraphFault::Unresolved { at: LATE, .. },
            ..
        }]
    ));
    let mut h = host();
    let err = run(
        &mut h,
        call_claimed("@util/misc::ghost", GHOST),
        &policies(vec![exact(net())]),
    )
    .unwrap_err();
    assert!(matches!(
        &err.violations[..],
        [Violation::Graph {
            fault: GraphFault::MissingNode { def: GHOST, .. },
            ..
        }]
    ));
}

#[test]
fn a_graph_fault_does_not_skip_later_operations_or_reuse_their_state() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "let local = connect();", &[], |_| {
        Quotation::new()
            .text("let x =")
            .token(claimed("@util/misc::ghost", GHOST))
            .text("(); let y = hash_into(x);")
            .token(claimed("@util/misc::sneaky", SNEAKY))
            .text("()")
    })
    .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let err = check_authority(h.session(), fragment, &graph(), &policies(vec![])).unwrap_err();
    assert_eq!(err.violations.len(), 2);
    assert!(err.violations.iter().any(|v| matches!(
        v,
        Violation::Graph {
            operation: OperationKind::Use { def: GHOST },
            fault: GraphFault::MissingNode { def: GHOST, path },
            ..
        } if path == &[GHOST]
    )));
    assert!(err.violations.iter().any(|v| matches!(
        v,
        Violation::Exceeds {
            operation: OperationKind::Use { def: SNEAKY },
            requirement,
            witness,
            ..
        } if *requirement == net() && witness == &[SNEAKY, CYCLE_A, CYCLE_B, CONNECT]
    )));
}

#[test]
fn gate_cursor_crosses_a_rejection_source_fault_audit_and_another_rejection() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "", &["connect()"], |x| {
        Quotation::new()
            .text("let first =")
            .token(claimed("@util/misc::sneaky", SNEAKY))
            .text("(); let second =")
            .splice(x.splices[0])
            .text("; let third =")
            .token(claimed("@util/misc::ghost", GHOST))
            .text("(); let pure = hash_into(1);")
            .token(claimed("@std/ffi::call_b", FFI_CALL_B))
            .text("()")
    })
    .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let mut g = AuthorityGraph::new("cursor");
    for node in [
        AuthorityNode::new(SNEAKY).calls(CYCLE_A),
        AuthorityNode::new(CYCLE_A).direct(net()),
        AuthorityNode::new(GHOST).edge(GraphEdge::Unresolved {
            note: "middle".into(),
        }),
        AuthorityNode::new(HASH_INTO),
        AuthorityNode::new(FFI_CALL_B).direct(ffi(LIB_B)),
    ] {
        g.add_node(node).unwrap();
    }
    let rejected = check_authority(h.session(), fragment, &g, &policies(vec![])).unwrap_err();
    assert_eq!(rejected.violations.len(), 3);
    assert!(
        rejected
            .violations
            .iter()
            .any(|v| matches!(v, Violation::Graph {
        fault: GraphFault::Unresolved { at: GHOST, note, path }, ..
    } if note == "middle" && path == &[GHOST]))
    );
    for (key, steps) in [
        (net(), vec![SNEAKY, CYCLE_A]),
        (ffi(LIB_B), vec![FFI_CALL_B]),
    ] {
        assert!(
            rejected
                .violations
                .iter()
                .any(|v| matches!(v, Violation::Exceeds {
            requirement, witness, denied_by, ..
        } if *requirement == key && *witness == steps && denied_by.len() == 1))
        );
    }
}

#[test]
fn undeclared_policies_fail_closed() {
    let mut h = host();
    let p = PolicySet::new().ceiling(ceiling(APP, vec![exact(net())]));
    let err = run(&mut h, Quotation::new().text("hash_into(1)"), &p).unwrap_err();
    assert!(matches!(
        &err.violations[..],
        [Violation::MissingMacroPolicy { .. }]
    ));
    let mut h = host();
    let p = PolicySet::new().macro_policy(emits(DERIVE_MACRO, vec![]));
    let err = run(&mut h, Quotation::new().text("hash_into(1)"), &p).unwrap_err();
    assert_eq!(
        err.violations,
        vec![Violation::MissingCeiling { package: APP }]
    );
}

#[test]
fn both_missing_declarations_are_reported_even_for_a_pure_expansion() {
    let err = run(
        &mut host(),
        Quotation::new().text("hash_into(1)"),
        &PolicySet::new(),
    )
    .unwrap_err();
    assert!(matches!(
        &err.violations[..],
        [
            Violation::MissingMacroPolicy {
                macro_def: DERIVE_MACRO,
                ..
            },
            Violation::MissingCeiling { package: APP }
        ]
    ));
}

#[test]
fn literal_without_operations_still_checks_every_expansion_declaration() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "", &[], |_| Quotation::new().text("1")).unwrap();
    let literal = h.resolve(tokens).unwrap();
    let check = |p: &PolicySet| check_authority(h.session(), literal.clone(), &graph(), p);
    let accepted = check(&policies(vec![])).unwrap();
    assert!(accepted.audit.operations.is_empty());
    let [stamp] = &accepted.audit.policies[..] else {
        panic!("expected one declaration stamp");
    };
    let policy = Violation::MissingMacroPolicy {
        expansion: stamp.expansion,
        macro_def: DERIVE_MACRO,
    };
    let caller = Violation::MissingCeiling { package: APP };
    let ceiling_only = PolicySet::new().ceiling(ceiling(APP, vec![]));
    let policy_only = PolicySet::new().macro_policy(emits(DERIVE_MACRO, vec![]));
    assert_eq!(
        check(&ceiling_only).unwrap_err().violations,
        std::slice::from_ref(&policy)
    );
    assert_eq!(
        check(&policy_only).unwrap_err().violations,
        std::slice::from_ref(&caller)
    );
    assert_eq!(
        check(&PolicySet::new()).unwrap_err().violations,
        [policy, caller]
    );
}

#[test]
fn spliced_caller_syntax_keeps_caller_origin() {
    // The caller's own `connect()` passes through the macro unchanged; it is
    // the caller's authority, not generated code.
    let mut h = host();
    let toks = expand_in_app(&mut h, "", &["connect()"], |x| {
        Quotation::new().text("let t = 1;").splice(x.splices[0])
    })
    .unwrap();
    let f = h.resolve(toks).unwrap();
    let ok = check_authority(h.session(), f, &graph(), &policies(vec![])).unwrap();
    assert!(ok.audit.operations.is_empty());
    assert_eq!(
        ok.audit.source_operations,
        vec![OperationKind::Use { def: CONNECT }]
    );
}

#[test]
fn a_source_row_between_generated_calls_preserves_later_origin_offsets() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "", &["connect()"], |x| {
        Quotation::new()
            .text("let first =")
            .token(claimed("@std/ffi::call_a", FFI_CALL_A))
            .text("(); let second =")
            .splice(x.splices[0])
            .text(";")
            .token(claimed("@std/ffi::call_b", FFI_CALL_B))
            .text("()")
    })
    .unwrap();
    let f = h.resolve(tokens).unwrap();
    let denied = check_authority(
        h.session(),
        f.clone(),
        &graph(),
        &policies(vec![exact(ffi(LIB_A))]),
    )
    .unwrap_err();
    assert!(matches!(&denied.violations[..],
        [Violation::Exceeds { requirement, .. }] if *requirement == ffi(LIB_B)));

    let grants = policies(vec![AuthorityGrant::AnyArguments(ffi(LIB_A).effect)]);
    let accepted = check_authority(h.session(), f, &graph(), &grants).unwrap();
    assert_eq!(
        accepted.audit.source_operations,
        [OperationKind::Use { def: CONNECT }]
    );
    let audits = &accepted.audit.operations;
    assert_eq!(audits.len(), 2);
    assert_eq!(audits[0].expansions.len(), 1);
    assert_eq!(audits[0].expansions, audits[1].expansions);
    assert_eq!(audits[0].requirements, [ffi(LIB_A)]);
    assert_eq!(audits[1].requirements, [ffi(LIB_B)]);
}

#[test]
fn resolver_keeps_nested_ancestry_across_an_unused_id_and_exhaustion() {
    let mut h = HygieneHost::with_limits(
        SessionId(1),
        registry(),
        IdentityLimits {
            max_expansions: 3,
            max_splices: 0,
            ..IdentityLimits::default()
        },
        QuoteLimits::default(),
    );
    // Splice allocation fails after minting an expansion but before insertion.
    assert!(matches!(
        h.begin_expansion(DERIVE_MACRO, InvocationSite::Source(APP), vec![vec![]]),
        Err(ForgeError::IdentityExhausted {
            kind: IdentityKind::Splice,
            ..
        })
    ));
    let parent = h
        .begin_expansion(DERIVE_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    assert_eq!(parent.id.index(), 1);
    let site = InvocationSite::Expansion(parent.id);
    assert!(matches!(
        h.begin_expansion(DERIVE_MACRO, site, vec![]),
        Err(ForgeError::ExpansionNotFinished(e)) if e == parent.id
    ));
    h.finish_quotation(parent.id, &Quotation::new().text("1"))
        .unwrap();
    let mut other = host_session(SessionId(2));
    other
        .begin_expansion(DERIVE_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    let foreign = other
        .begin_expansion(DERIVE_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    assert_eq!(foreign.id.index(), parent.id.index());
    assert!(matches!(
        h.begin_expansion(DERIVE_MACRO, InvocationSite::Expansion(foreign.id), vec![]),
        Err(ForgeError::ForeignExpansion(e)) if e == foreign.id
    ));
    let child = h.begin_expansion(DERIVE_MACRO, site, vec![]).unwrap();
    assert_eq!(child.id.index(), 2);
    let tokens = h
        .finish_quotation(child.id, &call_claimed("@std/net::connect", CONNECT))
        .unwrap();
    assert!(matches!(
        h.begin_expansion(DERIVE_MACRO, site, vec![]),
        Err(ForgeError::IdentityExhausted {
            kind: IdentityKind::Expansion,
            ..
        })
    ));
    let fragment = h.resolve(tokens).unwrap();
    assert_eq!(
        fragment.expansions.keys().copied().collect::<Vec<_>>(),
        [parent.id, child.id]
    );
    let accepted = check_authority(
        h.session(),
        fragment,
        &graph(),
        &policies(vec![exact(net())]),
    )
    .unwrap();
    assert_eq!(accepted.audit.policies.len(), 2);
    assert_eq!(accepted.audit.operations[0].expansions, [child.id]);
}

#[test]
fn nested_expansions_are_bounded_by_every_enclosing_policy() {
    let build = |outer_macro: DefId, inner_macro: DefId| {
        let mut h = host();
        let outer = h
            .begin_expansion(outer_macro, InvocationSite::Source(APP), vec![])
            .unwrap();
        h.finish_quotation(outer.id, &Quotation::new().text("1"))
            .unwrap();
        let inner = h
            .begin_expansion(inner_macro, InvocationSite::Expansion(outer.id), vec![])
            .unwrap();
        let toks = h
            .finish_quotation(inner.id, &call_claimed("@std/net::connect", CONNECT))
            .unwrap();
        let f = h.resolve(toks).unwrap();
        check_authority(
            h.session(),
            f,
            &graph(),
            &PolicySet::new()
                .macro_policy(emits(DERIVE_MACRO, vec![]))
                .macro_policy(emits(NET_MACRO, vec![exact(net())]))
                .ceiling(ceiling(APP, vec![exact(net())])),
        )
    };
    // Net-emitting macro inside a pure macro's output: the outer policy binds.
    let err = build(DERIVE_MACRO, NET_MACRO).unwrap_err();
    assert_eq!(
        exceeded(&err),
        vec![(
            net(),
            vec![Denial::MacroEmits {
                macro_def: DERIVE_MACRO,
                version: 3
            }]
        )]
    );
    // Net-emitting macro inside another Net-emitting macro: accepted.
    let ok = build(NET_MACRO, NET_MACRO).unwrap();
    assert_eq!(ok.audit.policies.len(), 2);
}

#[test]
fn absent_outer_and_caller_declarations_preserve_a_transitive_inner_denial() {
    let mut h = host();
    let outer = h
        .begin_expansion(NET_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    h.finish_quotation(outer.id, &Quotation::new().text("1"))
        .unwrap();
    let inner = h
        .begin_expansion(DERIVE_MACRO, InvocationSite::Expansion(outer.id), vec![])
        .unwrap();
    let tokens = h
        .finish_quotation(inner.id, &call_claimed("@util/misc::sneaky", SNEAKY))
        .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let inner_policy = emits(DERIVE_MACRO, vec![]);
    let version = inner_policy.version;
    let partial = PolicySet::new().macro_policy(inner_policy);
    let rejected = check_authority(h.session(), fragment.clone(), &graph(), &partial).unwrap_err();
    assert_eq!(rejected.violations.len(), 3);
    assert_eq!(
        &rejected.violations[1..],
        &[
            Violation::MissingMacroPolicy {
                expansion: outer.id,
                macro_def: NET_MACRO
            },
            Violation::MissingCeiling { package: APP },
        ]
    );
    assert_eq!(
        exceeded(&rejected),
        [(
            net(),
            vec![Denial::MacroEmits {
                macro_def: DERIVE_MACRO,
                version,
            }]
        )]
    );
    let complete = policies(vec![exact(net())]).macro_policy(emits(NET_MACRO, vec![exact(net())]));
    let ok = check_authority(h.session(), fragment, &graph(), &complete).unwrap();
    assert_eq!(ok.audit.operations[0].requirements, [net()]);
}

#[test]
fn repeated_caller_deduplicates_missing_ceiling_but_keeps_distinct_policy_stamps() {
    let mut h = host();
    let outer = h
        .begin_expansion(NET_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    h.finish_quotation(outer.id, &Quotation::new().text("1"))
        .unwrap();
    let inner = h
        .begin_expansion(DERIVE_MACRO, InvocationSite::Expansion(outer.id), vec![])
        .unwrap();
    let tokens = h
        .finish_quotation(inner.id, &Quotation::new().text("hash_into(1)"))
        .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let mut outer_policy = emits(NET_MACRO, vec![]);
    outer_policy.version = u64::MAX;
    let policies = PolicySet::new()
        .macro_policy(emits(DERIVE_MACRO, vec![]))
        .macro_policy(outer_policy);
    let denied = check_authority(h.session(), fragment.clone(), &graph(), &policies).unwrap_err();
    assert_eq!(
        denied.violations,
        [Violation::MissingCeiling { package: APP }]
    );

    let policies = policies.ceiling(ceiling(APP, vec![]));
    let accepted = check_authority(h.session(), fragment, &graph(), &policies).unwrap();
    let stamps = accepted.audit.policies;
    assert_eq!(stamps.len(), 2);
    assert_eq!(stamps[0].expansion, outer.id);
    assert_eq!(stamps[0].macro_def, NET_MACRO);
    assert_eq!(stamps[0].macro_policy_version, u64::MAX);
    assert_eq!(stamps[1].expansion, inner.id);
    assert_eq!(stamps[1].macro_def, DERIVE_MACRO);
    assert_eq!(stamps[1].macro_policy_version, 3);
    assert_eq!(accepted.audit.operations[0].expansions, [inner.id]);
}

#[test]
fn packed_grants_distinguish_the_middle_macro_from_the_root_ceiling() {
    let mut h = host();
    let mut site = InvocationSite::Source(APP);
    for parent in [DERIVE_MACRO, NET_MACRO] {
        let outer = h.begin_expansion(parent, site, vec![]).unwrap();
        h.finish_quotation(outer.id, &Quotation::new().text("1"))
            .unwrap();
        site = InvocationSite::Expansion(outer.id);
    }
    let inner = h.begin_expansion(DERIVE_MACRO, site, vec![]).unwrap();
    let tokens = h
        .finish_quotation(inner.id, &call_claimed("@std/ffi::call_b", FFI_CALL_B))
        .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let check = |middle, caller| {
        let policies = PolicySet::new()
            .macro_policy(emits(DERIVE_MACRO, vec![exact(ffi(LIB_B))]))
            .macro_policy(emits(NET_MACRO, middle))
            .ceiling(ceiling(APP, caller));
        check_authority(h.session(), fragment.clone(), &graph(), &policies)
    };
    let denied = check(
        vec![exact(ffi(LIB_A))],
        vec![AuthorityGrant::AnyArguments(net().effect)],
    )
    .unwrap_err();
    assert_eq!(
        exceeded(&denied),
        vec![(
            ffi(LIB_B),
            vec![
                Denial::MacroEmits {
                    macro_def: NET_MACRO,
                    version: 3
                },
                Denial::CallerCeiling {
                    package: APP,
                    version: 11
                },
            ]
        )]
    );
    let allowed = check(
        vec![
            exact(ffi(LIB_A)),
            AuthorityGrant::AnyArguments(ffi(LIB_A).effect),
        ],
        vec![exact(ffi(LIB_A)), exact(ffi(LIB_B))],
    )
    .unwrap();
    assert_eq!(allowed.audit.policies.len(), 3);
}

#[test]
fn each_requirement_reports_its_own_denials_and_witness() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "", &[], |_| {
        call_claimed("@util/misc::sneaky", SNEAKY)
    })
    .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let mut graph = AuthorityGraph::new("multi-authority");
    graph
        .add_node(AuthorityNode::new(SNEAKY).calls(CYCLE_A))
        .unwrap();
    graph
        .add_node(
            AuthorityNode::new(CYCLE_A)
                .direct(net())
                .direct(ffi(LIB_A))
                .direct(ffi(LIB_B)),
        )
        .unwrap();
    let policies = PolicySet::new()
        .macro_policy(emits(DERIVE_MACRO, vec![exact(net()), exact(ffi(LIB_A))]))
        .ceiling(ceiling(
            APP,
            vec![AuthorityGrant::AnyArguments(ffi(LIB_A).effect)],
        ));
    let rejection = check_authority(h.session(), fragment, &graph, &policies).unwrap_err();
    let denied = exceeded(&rejection);
    assert_eq!(denied.len(), 2);
    assert!(denied.contains(&(
        net(),
        vec![Denial::CallerCeiling {
            package: APP,
            version: 11
        }]
    )));
    assert!(denied.contains(&(
        ffi(LIB_B),
        vec![Denial::MacroEmits {
            macro_def: DERIVE_MACRO,
            version: 3
        }]
    )));
    for violation in rejection.violations {
        let Violation::Exceeds { witness, .. } = violation else {
            panic!("expected only denied requirements");
        };
        assert_eq!(witness, vec![SNEAKY, CYCLE_A]);
    }
}

#[test]
fn adjacent_rejections_decode_variable_paths_and_denials_in_origin_order() {
    let mut h = host();
    let outer = h
        .begin_expansion(NET_MACRO, InvocationSite::Source(APP), vec![])
        .unwrap();
    h.finish_quotation(outer.id, &Quotation::new().text("1"))
        .unwrap();
    let inner = h
        .begin_expansion(DERIVE_MACRO, InvocationSite::Expansion(outer.id), vec![])
        .unwrap();
    let quote = Quotation::new()
        .text("let a =")
        .token(claimed("@util/misc::sneaky", SNEAKY))
        .text("();")
        .token(claimed("@std/ffi::call_b", FFI_CALL_B))
        .text("()");
    let tokens = h.finish_quotation(inner.id, &quote).unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let policies = PolicySet::new()
        .macro_policy(emits(DERIVE_MACRO, vec![exact(ffi(LIB_B))]))
        .macro_policy(emits(NET_MACRO, vec![]))
        .ceiling(ceiling(APP, vec![exact(ffi(LIB_B))]));
    let rejected = check_authority(h.session(), fragment, &graph(), &policies).unwrap_err();
    let mut decoded = Vec::new();
    for violation in rejected.violations {
        let Violation::Exceeds {
            expansion,
            operation,
            requirement,
            witness,
            denied_by,
            ..
        } = violation
        else {
            panic!("expected a denied requirement");
        };
        assert_eq!(expansion, inner.id);
        decoded.push((operation, requirement, witness, denied_by));
    }
    let outer_denial = Denial::MacroEmits {
        macro_def: NET_MACRO,
        version: 3,
    };
    assert_eq!(
        decoded,
        vec![
            (
                OperationKind::Use { def: SNEAKY },
                net(),
                vec![SNEAKY, CYCLE_A, CYCLE_B, CONNECT],
                vec![
                    Denial::MacroEmits {
                        macro_def: DERIVE_MACRO,
                        version: 3
                    },
                    outer_denial.clone(),
                    Denial::CallerCeiling {
                        package: APP,
                        version: 11
                    }
                ]
            ),
            (
                OperationKind::Use { def: FFI_CALL_B },
                ffi(LIB_B),
                vec![FFI_CALL_B],
                vec![outer_denial]
            )
        ]
    );
}

#[test]
fn successive_operations_rebuild_their_authority_keys_from_empty() {
    let mut h = host();
    let quote = Quotation::new()
        .text("let a =")
        .token(claimed("@std/ffi::call_b", FFI_CALL_B))
        .text("(); let b = hash_into(a);")
        .token(claimed("@std/net::connect", CONNECT))
        .text("()");
    let accepted = run(
        &mut h,
        quote.clone(),
        &policies(vec![exact(ffi(LIB_B)), exact(net())]),
    )
    .unwrap();
    let keys: Vec<_> = accepted
        .audit
        .operations
        .into_iter()
        .map(|op| op.requirements)
        .collect();
    assert_eq!(keys, vec![vec![ffi(LIB_B)], vec![], vec![net()]]);
    let rejected = run(&mut host(), quote, &policies(vec![exact(ffi(LIB_B))])).unwrap_err();
    assert!(matches!(
        &rejected.violations[..],
        [Violation::Exceeds { requirement, witness, .. }]
            if *requirement == net() && witness == &[CONNECT]
    ));
}

#[test]
fn reordering_variable_length_records_preserves_the_first_witness() {
    let mut graph = AuthorityGraph::new("variable-witness");
    graph
        .add_node(AuthorityNode::new(SNEAKY).direct(ffi(LIB_B)).calls(CYCLE_A))
        .unwrap();
    graph
        .add_node(
            AuthorityNode::new(CYCLE_A)
                .direct(ffi(LIB_A))
                .calls(CYCLE_B),
        )
        .unwrap();
    graph
        .add_node(AuthorityNode::new(CYCLE_B).direct(net()).direct(ffi(LIB_B)))
        .unwrap();
    let check = |grants| {
        let mut h = host();
        let tokens = expand_in_app(&mut h, "", &[], |_| {
            call_claimed("@util/misc::sneaky", SNEAKY)
        })
        .unwrap();
        let fragment = h.resolve(tokens).unwrap();
        check_authority(h.session(), fragment, &graph, &policies(grants))
    };
    let expected = vec![
        (net(), vec![SNEAKY, CYCLE_A, CYCLE_B]),
        (ffi(LIB_A), vec![SNEAKY, CYCLE_A]),
        (ffi(LIB_B), vec![SNEAKY]),
    ];
    let rejected = check(vec![]).unwrap_err();
    let mut records = Vec::new();
    for violation in rejected.violations {
        let Violation::Exceeds {
            requirement,
            witness,
            ..
        } = violation
        else {
            panic!("expected an authority rejection");
        };
        records.push((requirement, witness));
    }
    assert_eq!(records, expected);
    let accepted = check(vec![exact(net()), exact(ffi(LIB_A)), exact(ffi(LIB_B))]).unwrap();
    assert_eq!(
        accepted.audit.operations[0].requirements,
        vec![net(), ffi(LIB_A), ffi(LIB_B)]
    );
}

#[test]
fn audit_and_rejections_are_deterministic() {
    let accept = || {
        let mut h = host();
        run(
            &mut h,
            Quotation::new()
                .text("let a = hash_into(1);")
                .token(claimed("@util/misc::sneaky", SNEAKY))
                .text("(a)"),
            &policies(vec![exact(net())]),
        )
        .unwrap()
    };
    let a = accept().audit.to_json();
    assert_eq!(a, accept().audit.to_json());
    let back = AuthorityAudit::from_json(&a).unwrap();
    assert_eq!(back.to_json(), a);

    let mut v: serde_json::Value = serde_json::from_str(&a).unwrap();
    v["schema_version"] = serde_json::json!(AUTHORITY_SCHEMA_VERSION + 1);
    assert!(matches!(
        AuthorityAudit::from_json(&v.to_string()),
        Err(ForgeError::Schema { .. })
    ));
    v["schema_version"] = serde_json::json!(AUTHORITY_SCHEMA_VERSION);
    v["exempt"] = serde_json::json!(true);
    assert!(matches!(
        AuthorityAudit::from_json(&v.to_string()),
        Err(ForgeError::Decode(_))
    ));

    let reject = || {
        let mut h = host();
        run(
            &mut h,
            Quotation::new()
                .token(claimed("@util/misc::sneaky", SNEAKY))
                .text("(1)"),
            &policies(vec![]),
        )
        .unwrap_err()
        .to_string()
    };
    assert_eq!(reject(), reject());
    assert_eq!(
        reject(),
        "FORGE-A001 token 0: use of pkg5#0 from expansion x0 requires pkg3::Net \
         (via pkg5#0 -> pkg5#1 -> pkg5#2 -> pkg3#0), denied by emits of macro pkg2#0 v3;"
    );
}

#[test]
fn graph_and_policy_schemas_are_checked() {
    let g = graph();
    let json = serde_json::to_string(&g).unwrap();
    let back: AuthorityGraph = serde_json::from_str(&json).unwrap();
    assert_eq!(back, g);
    assert_eq!(serde_json::to_string(&back).unwrap(), json);
    let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
    v["schema_version"] = serde_json::json!(0);
    assert!(serde_json::from_value::<AuthorityGraph>(v).is_err());

    // Duplicate nodes are rejected rather than merged.
    let mut v: serde_json::Value = serde_json::from_str(&json).unwrap();
    let first = v["nodes"][0].clone();
    v["nodes"].as_array_mut().unwrap().push(first);
    assert!(serde_json::from_value::<AuthorityGraph>(v).is_err());

    let p = emits(DERIVE_MACRO, vec![exact(net())]);
    let pj = serde_json::to_value(&p).unwrap();
    assert_eq!(pj["schema_version"], AUTHORITY_SCHEMA_VERSION);
    assert_eq!(
        serde_json::from_value::<MacroPolicy>(pj.clone()).unwrap(),
        p
    );
    let mut bad = pj;
    bad["schema_version"] = serde_json::json!(2);
    assert!(serde_json::from_value::<MacroPolicy>(bad).is_err());

    let c = ceiling(APP, vec![]);
    let mut cj = serde_json::to_value(&c).unwrap();
    assert_eq!(
        serde_json::from_value::<CallerCeiling>(cj.clone()).unwrap(),
        c
    );
    cj["schema_version"] = serde_json::json!(2);
    assert!(serde_json::from_value::<CallerCeiling>(cj).is_err());
}

#[test]
fn handler_construction_without_rule_fails_closed() {
    let mut g = AuthorityGraph::new("g");
    g.add_node(AuthorityNode::new(TCP_HANDLER)).unwrap();
    let r = g.requirements(&OperationKind::Handler {
        effect: NET_EFFECT,
        handler: TCP_HANDLER,
    });
    assert_eq!(
        r,
        Err(GraphFault::MissingHandlerRule {
            effect: NET_EFFECT,
            path: vec![]
        })
    );
}

#[test]
fn resolver_cursor_crosses_growing_binder_scopes_and_references_between_calls() {
    let mut h = host();
    let tokens = expand_in_app(&mut h, "", &[], |_| {
        Quotation::new()
            .text("let first = 1; let second = first; let third = hash_into(second); phone_home()")
    })
    .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let [first, second, third] = &fragment.binders[..] else {
        panic!("expected three binders");
    };
    assert!(first.scopes.len() < second.scopes.len());
    assert!(second.scopes.len() < third.scopes.len());
    let [x, hash, y, net_call] = &fragment.references[..] else {
        panic!("expected four references");
    };
    assert_eq!(x.resolution, Resolution::Local(first.id));
    assert_eq!(y.resolution, Resolution::Local(second.id));
    assert_eq!(hash.resolution, Resolution::Global(HASH_INTO));
    assert_eq!(net_call.resolution, Resolution::Global(PHONE_HOME));
    let accepted = check_authority(
        h.session(),
        fragment.clone(),
        &graph(),
        &policies(vec![exact(net())]),
    )
    .unwrap();
    let [pure, effectful] = &accepted.audit.operations[..] else {
        panic!("expected two calls");
    };
    assert!(pure.requirements.is_empty());
    assert_eq!(effectful.requirements, [net()]);
    let expected = effectful.token;
    let denied = check_authority(h.session(), fragment, &graph(), &policies(vec![])).unwrap_err();
    assert!(
        matches!(&denied.violations[..], [Violation::Exceeds { token, .. }] if *token == expected)
    );
}

#[test]
fn resolver_orders_repeated_origins_and_clears_the_pool_before_the_next_call() {
    let mut h = host();
    let site = InvocationSite::Source(APP);
    let parens = h.begin_expansion(NET_MACRO, site, vec![]).unwrap();
    let punctuation = h
        .finish_quotation(parens.id, &Quotation::new().text("()"))
        .unwrap();
    let call = h
        .begin_expansion(DERIVE_MACRO, site, vec![punctuation])
        .unwrap();
    let tokens = h
        .finish_quotation(
            call.id,
            &Quotation::new()
                .text("let first =")
                .token(claimed("@std/net::connect", CONNECT))
                .splice(call.splices[0])
                .text(";")
                .token(claimed("@std/net::connect", CONNECT))
                .text("()"),
        )
        .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let grants = policies(vec![exact(net())]);
    let accepted = check_authority(
        h.session(),
        fragment.clone(),
        &graph(),
        &grants
            .clone()
            .macro_policy(emits(NET_MACRO, vec![exact(net())])),
    )
    .unwrap();
    let [first, second] = &accepted.audit.operations[..] else {
        panic!("expected two generated calls");
    };
    assert_eq!(first.expansions, [parens.id, call.id]);
    assert_eq!(second.expansions, [call.id]);
    assert!(first.token < second.token);
    let denied = check_authority(
        h.session(),
        fragment,
        &graph(),
        &grants.macro_policy(emits(NET_MACRO, vec![])),
    )
    .unwrap_err();
    assert!(matches!(&denied.violations[..],
        [Violation::Exceeds { token, expansion, .. }] if *token == first.token && *expansion == parens.id));
}

#[test]
fn a_spliced_callee_and_generated_call_check_each_origin_independently() {
    let mut h = host();
    let site = InvocationSite::Source(APP);
    let callee = h.begin_expansion(NET_MACRO, site, vec![]).unwrap();
    let name = h
        .finish_quotation(
            callee.id,
            &Quotation::new().token(claimed("@std/net::connect", CONNECT)),
        )
        .unwrap();
    let call = h.begin_expansion(DERIVE_MACRO, site, vec![name]).unwrap();
    let tokens = h
        .finish_quotation(
            call.id,
            &Quotation::new().splice(call.splices[0]).text("()"),
        )
        .unwrap();
    let fragment = h.resolve(tokens).unwrap();
    let check = |callee_grants, call_grants| {
        let policies = PolicySet::new()
            .macro_policy(emits(NET_MACRO, callee_grants))
            .macro_policy(emits(DERIVE_MACRO, call_grants))
            .ceiling(ceiling(APP, vec![exact(net())]));
        check_authority(h.session(), fragment.clone(), &graph(), &policies)
    };
    let granted = vec![exact(net())];
    for (first, second, denied) in [
        (vec![], granted.clone(), callee.id),
        (granted.clone(), vec![], call.id),
    ] {
        let rejected = check(first, second).unwrap_err();
        assert!(matches!(
            &rejected.violations[..],
            [Violation::Exceeds { expansion, requirement, .. }]
                if *expansion == denied && *requirement == net()
        ));
    }
    let accepted = check(granted.clone(), granted).unwrap();
    assert_eq!(accepted.audit.operations.len(), 1);
    assert_eq!(
        accepted.audit.operations[0].expansions,
        vec![callee.id, call.id]
    );
}

#[test]
fn generated_call_of_spliced_caller_global_is_attributed_to_the_macro() {
    let gate = |build: fn(&Expansion) -> Quotation| {
        let mut h = host();
        let toks = expand_in_app(&mut h, "", &["connect"], build).unwrap();
        let f = h.resolve(toks).unwrap();
        check_authority(h.session(), f, &graph(), &policies(vec![]))
    };
    // `$f()`: caller supplies only the name, the macro adds the call.
    let err = gate(|x| Quotation::new().splice(x.splices[0]).text("()")).unwrap_err();
    assert_eq!(exceeded(&err)[0].0, net());
    // `let g = $f; g()`: the call through a local alias is attributed too.
    let err = gate(|x| {
        Quotation::new()
            .text("let g =")
            .splice(x.splices[0])
            .text("; g()")
    })
    .unwrap_err();
    assert_eq!(exceeded(&err)[0].0, net());
    // A generated call whose callee is not a static global fails closed.
    let err = gate(|_| Quotation::new().text("{ hash_into }(1)")).unwrap_err();
    assert!(matches!(
        &err.violations[..],
        [Violation::Graph {
            operation: OperationKind::IndirectCall,
            fault: GraphFault::UnknownCallee,
            ..
        }]
    ));
}

#[test]
fn the_first_fault_stops_the_queue_after_direct_and_handler_requirements() {
    let operation = OperationKind::Use { def: SNEAKY };
    let mut g = AuthorityGraph::new("queue-fault");
    g.add_node(
        AuthorityNode::new(SNEAKY)
            .direct(net())
            .calls(GHOST)
            .edge(GraphEdge::Handler {
                effect: NET_EFFECT,
                handler: TCP_HANDLER,
            })
            .edge(GraphEdge::Unresolved {
                note: "last edge".into(),
            }),
    )
    .unwrap();
    // The queued missing node is not visited until all root edges are read.
    assert_eq!(
        g.requirements(&operation),
        Err(GraphFault::MissingHandlerRule {
            effect: NET_EFFECT,
            path: vec![SNEAKY],
        })
    );
    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [ffi(LIB_A)].into(),
    })
    .unwrap();
    assert_eq!(
        g.requirements(&operation),
        Err(GraphFault::Unresolved {
            at: SNEAKY,
            note: "last edge".into(),
            path: vec![SNEAKY],
        })
    );
    assert_eq!(
        g.requirements(&OperationKind::IndirectCall),
        Err(GraphFault::UnknownCallee)
    );
}

#[test]
fn graph_faults_report_the_exact_variant_note_and_path() {
    let mut g = AuthorityGraph::new("faults");
    g.add_node(AuthorityNode::new(APP_PRINT).edge(GraphEdge::Unresolved {
        note: "unrelated note".into(),
    }))
    .unwrap();
    g.add_node(AuthorityNode::new(SNEAKY).direct(net()).calls(CYCLE_A))
        .unwrap();
    g.add_node(AuthorityNode::new(CYCLE_A).calls(LATE)).unwrap();
    g.add_node(AuthorityNode::new(LATE).edge(GraphEdge::Unresolved {
        note: "late dispatch".into(),
    }))
    .unwrap();
    let cases = [
        (OperationKind::IndirectCall, GraphFault::UnknownCallee),
        (
            OperationKind::Handler {
                effect: NET_EFFECT,
                handler: TCP_HANDLER,
            },
            GraphFault::MissingHandlerRule {
                effect: NET_EFFECT,
                path: vec![],
            },
        ),
        (
            OperationKind::Use { def: SNEAKY },
            GraphFault::Unresolved {
                at: LATE,
                note: "late dispatch".into(),
                path: vec![SNEAKY, CYCLE_A, LATE],
            },
        ),
        (
            OperationKind::Use { def: GHOST },
            GraphFault::MissingNode {
                def: GHOST,
                path: vec![GHOST],
            },
        ),
    ];
    for (operation, expected) in cases {
        assert_eq!(g.requirements(&operation), Err(expected));
    }
}

#[test]
fn unresolved_note_numbers_follow_packed_nodes_even_when_inserted_late() {
    let mut g = AuthorityGraph::new("note-directory");
    let last = d(PackageId(u32::MAX), u32::MAX);
    let root = OperationKind::Use { def: SNEAKY };
    let message = "遅延\0dispatch";
    g.add_node(AuthorityNode::new(last).edge(GraphEdge::Unresolved {
        note: message.into(),
    }))
    .unwrap();
    g.add_node(AuthorityNode::new(SNEAKY).calls(last)).unwrap();
    let expected = GraphFault::Unresolved {
        at: last,
        note: message.into(),
        path: vec![SNEAKY, last],
    };
    assert_eq!(g.requirements(&root), Err(expected.clone()));

    // Inserting a lower key shifts the note index even though neither
    // reachable node nor the requested operation has changed.
    g.add_node(
        AuthorityNode::new(APP_PRINT)
            .edge(GraphEdge::Unresolved {
                note: String::new(),
            })
            .calls(last)
            .edge(GraphEdge::Unresolved {
                note: "later".into(),
            }),
    )
    .unwrap();
    assert_eq!(g.requirements(&root), Err(expected));
    assert_eq!(
        g.requirements(&OperationKind::Use { def: APP_PRINT }),
        Err(GraphFault::Unresolved {
            at: APP_PRINT,
            note: String::new(),
            path: vec![APP_PRINT],
        })
    );
}

#[test]
fn handler_rules_keep_prior_witnesses_and_record_only_new_authorities() {
    let mut g = AuthorityGraph::new("handler-witness");
    let root = OperationKind::Use { def: SNEAKY };
    for node in [
        AuthorityNode::new(SNEAKY).direct(net()).calls(CYCLE_A),
        AuthorityNode::new(CYCLE_A).edge(GraphEdge::Handler {
            effect: NET_EFFECT,
            handler: TCP_HANDLER,
        }),
        AuthorityNode::new(TCP_HANDLER)
            .direct(ffi(LIB_A))
            .direct(ffi(LIB_B)),
    ] {
        g.add_node(node).unwrap();
    }
    let missing = GraphFault::MissingHandlerRule {
        effect: NET_EFFECT,
        path: vec![SNEAKY, CYCLE_A],
    };
    assert_eq!(g.requirements(&root), Err(missing));

    let mut empty = g.clone();
    empty
        .add_handler_rule(HandlerRule {
            effect: NET_EFFECT,
            requires: Default::default(),
        })
        .unwrap();
    assert_eq!(
        empty.requirements(&root).unwrap()[&ffi(LIB_A)],
        [SNEAKY, CYCLE_A, TCP_HANDLER]
    );

    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [net(), ffi(LIB_A)].into(),
    })
    .unwrap();
    let result = g.requirements(&root).unwrap();
    assert_eq!(result.len(), 3);
    assert_eq!(result[&net()], [SNEAKY]);
    assert_eq!(result[&ffi(LIB_A)], [SNEAKY, CYCLE_A]);
    assert_eq!(result[&ffi(LIB_B)], [SNEAKY, CYCLE_A, TCP_HANDLER]);
}

#[test]
fn witness_reversal_keeps_package_and_item_pairs_in_root_order() {
    let mut g = AuthorityGraph::new("witness");
    let path = [APP_PRINT, HASH_INTO, PHONE_HOME, CYCLE_B, TCP_HANDLER];
    for (&from, &to) in path.iter().zip(path.iter().skip(1)) {
        g.add_node(AuthorityNode::new(from).calls(to)).unwrap();
    }
    g.add_node(AuthorityNode::new(TCP_HANDLER).direct(net()))
        .unwrap();
    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [ffi(LIB_A)].into(),
    })
    .unwrap();
    for (start, &handler) in path.iter().enumerate() {
        let requirements = g
            .requirements(&OperationKind::Handler {
                effect: NET_EFFECT,
                handler,
            })
            .unwrap();
        assert!(requirements[&ffi(LIB_A)].is_empty());
        assert_eq!(requirements[&net()], path[start..]);
    }
}

#[test]
fn repeated_edges_keep_the_first_parent_for_faults_and_witnesses() {
    let root = OperationKind::Use { def: SNEAKY };
    for (first, second) in [(CYCLE_A, CYCLE_B), (CYCLE_B, CYCLE_A)] {
        let mut g = AuthorityGraph::new("diamond");
        for node in [
            AuthorityNode::new(SNEAKY)
                .calls(SNEAKY)
                .calls(first)
                .calls(first)
                .calls(second),
            AuthorityNode::new(first).calls(CONNECT),
            AuthorityNode::new(second).calls(CONNECT),
        ] {
            g.add_node(node).unwrap();
        }
        let expected = [SNEAKY, first, CONNECT];
        assert!(matches!(
            g.requirements(&root),
            Err(GraphFault::MissingNode { def: CONNECT, path }) if path == expected
        ));
        g.add_node(AuthorityNode::new(CONNECT).direct(net()).calls(SNEAKY))
            .unwrap();
        let reqs = g.requirements(&root).unwrap();
        assert_eq!(reqs[&net()], expected);
    }
}

#[test]
fn handler_entry_closes_a_cycle_but_ignores_disconnected_faults() {
    let mut g = AuthorityGraph::new("handler-closure");
    let root = OperationKind::Handler {
        effect: NET_EFFECT,
        handler: TCP_HANDLER,
    };
    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [net()].into(),
    })
    .unwrap();
    for node in [
        AuthorityNode::new(SNEAKY)
            .direct(ffi(LIB_B))
            .edge(GraphEdge::Unresolved {
                note: "unreachable".into(),
            }),
        AuthorityNode::new(TCP_HANDLER)
            .calls(TCP_HANDLER)
            .calls(CYCLE_A),
        AuthorityNode::new(CYCLE_A)
            .edge(GraphEdge::Handler {
                effect: NET_EFFECT,
                handler: TCP_HANDLER,
            })
            .calls(CYCLE_B),
    ] {
        g.add_node(node).unwrap();
    }
    assert_eq!(
        g.requirements(&root),
        Err(GraphFault::MissingNode {
            def: CYCLE_B,
            path: vec![TCP_HANDLER, CYCLE_A, CYCLE_B],
        })
    );
    g.add_node(
        AuthorityNode::new(CYCLE_B)
            .direct(ffi(LIB_A))
            .calls(CYCLE_A),
    )
    .unwrap();
    let reqs = g.requirements(&root).unwrap();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[&net()].is_empty());
    assert_eq!(reqs[&ffi(LIB_A)], [TCP_HANDLER, CYCLE_A, CYCLE_B]);
}

#[test]
fn graph_lookups_match_both_columns_through_cycles() {
    let mut g = AuthorityGraph::new("identity");
    // Each pair of neighbors shares one column. The final edge revisits
    // the root. A lookup on either column alone loses a reachable node.
    for node in [
        AuthorityNode::new(APP_PRINT).calls(CONNECT),
        AuthorityNode::new(CONNECT).direct(net()).calls(TCP_HANDLER),
        AuthorityNode::new(TCP_HANDLER)
            .direct(ffi(LIB_A))
            .calls(APP_PRINT),
    ] {
        g.add_node(node).unwrap();
    }
    let use_root = OperationKind::Use { def: APP_PRINT };
    let reqs = g.requirements(&use_root).unwrap();
    assert_eq!(reqs[&net()], [APP_PRINT, CONNECT]);
    assert_eq!(reqs[&ffi(LIB_A)], [APP_PRINT, CONNECT, TCP_HANDLER]);
    let missing = d(APP, TCP_HANDLER.item);
    assert!(matches!(
        g.requirements(&OperationKind::Use { def: missing }),
        Err(GraphFault::MissingNode { def, .. }) if def == missing
    ));
}

#[test]
fn mixed_edge_widths_preserve_later_nodes_and_handler_rules() {
    let mut g = AuthorityGraph::new("mixed");
    let first = AuthorityNode::new(APP_PRINT)
        .direct(ffi(LIB_A))
        .direct(ffi(LIB_B))
        .calls(HASH_INTO)
        .edge(GraphEdge::Handler {
            effect: NET_EFFECT,
            handler: TCP_HANDLER,
        })
        .edge(GraphEdge::Unresolved {
            note: "pending call".into(),
        });
    g.add_node(first).unwrap();
    g.add_node(AuthorityNode::new(HASH_INTO)).unwrap();
    g.add_node(AuthorityNode::new(TCP_HANDLER).direct(ffi(LIB_B)))
        .unwrap();
    g.add_handler_rule(HandlerRule {
        effect: HASH_INTO,
        requires: [ffi(LIB_A)].into(),
    })
    .unwrap();
    g.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [net()].into(),
    })
    .unwrap();

    assert!(matches!(
        g.requirements(&OperationKind::Use { def: APP_PRINT }),
        Err(GraphFault::Unresolved { at: APP_PRINT, note, .. }) if note == "pending call"
    ));
    let empty = g
        .requirements(&OperationKind::Use { def: HASH_INTO })
        .unwrap();
    assert!(empty.is_empty());
    let last = g
        .requirements(&OperationKind::Handler {
            effect: NET_EFFECT,
            handler: TCP_HANDLER,
        })
        .unwrap();
    assert_eq!(last.into_keys().collect::<Vec<_>>(), [net(), ffi(LIB_B)]);
}

#[test]
fn a_graph_changed_after_use_is_checked_as_changed() {
    // The Vesper build caches a flattened copy of the graph on first use;
    // adding a node or a rule, or cloning the graph, must not reuse a stale
    // copy.
    let mut g = AuthorityGraph::new("g");
    let call = OperationKind::Use { def: APP_PRINT };
    assert!(matches!(
        g.requirements(&call),
        Err(GraphFault::MissingNode { .. })
    ));
    g.add_node(AuthorityNode::new(APP_PRINT).direct(net()))
        .unwrap();
    let reqs: Vec<Authority> = g.requirements(&call).unwrap().into_keys().collect();
    assert_eq!(reqs, vec![net()]);
    let mut h = g.clone();
    h.add_handler_rule(HandlerRule {
        effect: NET_EFFECT,
        requires: [ffi(LIB_A)].into(),
    })
    .unwrap();
    let handler = OperationKind::Handler {
        effect: NET_EFFECT,
        handler: APP_PRINT,
    };
    assert!(matches!(
        g.requirements(&handler),
        Err(GraphFault::MissingHandlerRule { .. })
    ));
    let reqs: Vec<Authority> = h.requirements(&handler).unwrap().into_keys().collect();
    assert_eq!(reqs, vec![net(), ffi(LIB_A)]);
}
