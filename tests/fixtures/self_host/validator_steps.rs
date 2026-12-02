//! Relate one normally returning step of each recursive source traversal to
//! its induction rule in lean/CompilerDeclarationTraversal.lean. Each branch
//! decision is a symbolic observation on the original arguments. Enumerate
//! its Boolean outcomes (including inconsistent interpretations of ordering),
//! independently of the size of the source and the number of recursive calls.
use super::{AbstractValue as V, Facts, Trace, normal_returns, normal_returns_under};
use std::collections::BTreeMap;
use vesper::ast::Pass;
use vesper::ir::{Program, lower_world};

fn var(name: &str) -> V {
    V::Param(name.to_owned())
}

fn call<const N: usize>(name: &str, args: [V; N]) -> V {
    V::Call(name.to_owned(), Vec::from(args))
}

fn compare(op: &str, left: V, right: V) -> V {
    V::Binary(op.to_owned(), Box::new(left), Box::new(right))
}

struct Step {
    result: V,
    events: Vec<V>,
}

fn returns(result: V) -> Option<Step> {
    Some(Step {
        result,
        events: vec![],
    })
}

// Each predicate is an opaque observation. The actual CFG must produce
// the claimed result on every path consistent with a valuation. When the
// model requires an error there must be no normal path for that valuation.
fn check_steps(
    actual: &[Trace],
    predicates: &[V],
    observed_calls: &[&str],
    model: impl Fn(&Facts) -> Option<Step>,
) {
    for bits in 0..1_usize
        .checked_shl(predicates.len().try_into().unwrap())
        .unwrap()
    {
        let facts: Facts = predicates
            .iter()
            .enumerate()
            .map(|(i, key)| (key.clone(), (bits >> i) & 1 != 0))
            .collect();
        let expected = model(&facts);
        let paths = actual.iter().filter(|t| {
            t.conditions
                .iter()
                .all(|(guard, b)| facts.get(guard).expect("unmodeled IR branch") == b)
        });
        let mut reached = false;
        for path in paths {
            let expected = expected.as_ref().expect("failure case returned normally");
            reached = true;
            assert_eq!(path.result, expected.result, "branch valuation {facts:?}");
            let events: Vec<_> = path
                .calls
                .iter()
                .filter(|(callee, _)| observed_calls.contains(&callee.as_str()))
                .map(|(callee, args)| V::Call(callee.clone(), args.clone()))
                .collect();
            assert_eq!(events, expected.events, "branch valuation {facts:?}");
        }
        assert_eq!(reached, expected.is_some(), "branch valuation {facts:?}");
    }
}

// A completed opaque call can be represented by a term when it can only
// observe immutable inputs and the source; failures have no normal value.
fn steps(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>, name: &str) -> Vec<Trace> {
    let traces = normal_returns(&program.functions[name], summaries);
    for trace in &traces {
        for (callee, _) in &trace.calls {
            let f = &program.functions[callee];
            assert!(
                f.params
                    .iter()
                    .all(|p| p.pass != Pass::Inout && !p.projection_passes.contains(&Pass::Inout))
            );
            assert!(f.effects.tail.is_none());
            assert!(f.effects.instances.iter().all(|e| e.name == "Fail"));
        }
    }
    traces
}

fn lookup_and_selection(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>) {
    let at = var("at");
    let query = var("kind");
    let d = call("c_decl", [at.clone()]);
    let k = d.clone().field("kind");
    let end = d.clone().field("end");
    let start = d.clone().field("start");
    let name = d.field("name");
    let eof = compare("==", call("c_kind", [at]), call("eof_kind", []));
    let same_kind = compare("==", k.clone(), query.clone());
    let any_adt = compare("==", query.clone(), call("c_any_adt_kind", []));
    let is_struct = compare("==", k.clone(), call("struct_kind", []));
    let is_enum = compare("==", k, call("enum_kind", []));
    let shared = [
        eof.clone(),
        same_kind.clone(),
        any_adt.clone(),
        is_struct.clone(),
        is_enum.clone(),
    ];
    let eligible = |f: &Facts| f[&same_kind] || f[&any_adt] && (f[&is_struct] || f[&is_enum]);

    let eq_name = call("c_name", [name.clone(), var("name")]);
    let mut predicates = shared.to_vec();
    predicates.push(eq_name.clone());
    check_steps(
        &steps(program, summaries, "c_find"),
        &predicates,
        &["c_name", "c_find"],
        |f| {
            if f[&eof] {
                return returns(V::Int(-1));
            }
            let mut events = Vec::new();
            if eligible(f) {
                events.push(eq_name.clone());
            }
            let result = if eligible(f) && f[&eq_name] {
                start.clone()
            } else {
                let next = call("c_find", [var("name"), query.clone(), end.clone()]);
                events.push(next.clone());
                next
            };
            Some(Step { result, events })
        },
    );

    let last = var("last");
    let best = var("best");
    let initial = compare("==", last.clone().field("kind"), call("eof_kind", []));
    let later = call("c_less", [last.clone(), name.clone()]);
    let no_best = compare("<", best.clone(), V::Int(0));
    let smaller = call(
        "c_less",
        [name, call("c_decl", [best.clone()]).field("name")],
    );
    let mut predicates = shared.to_vec();
    predicates.extend([
        initial.clone(),
        later.clone(),
        no_best.clone(),
        smaller.clone(),
    ]);
    check_steps(
        &steps(program, summaries, "c_next_decl"),
        &predicates,
        &[],
        |f| {
            if f[&eof] {
                return returns(best.clone());
            }
            let replace = eligible(f) && (f[&initial] || f[&later]) && (f[&no_best] || f[&smaller]);
            let next = if replace { start.clone() } else { best.clone() };
            returns(call(
                "c_next_decl",
                [last.clone(), query.clone(), end.clone(), next],
            ))
        },
    );
}

fn reservation(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>) {
    let at = var("at");
    let eof = compare("==", call("c_kind", [at.clone()]), call("eof_kind", []));
    let d = call("c_decl", [at]);
    let k = d.clone().field("kind");
    let is_struct = compare("==", k.clone(), call("struct_kind", []));
    let is_enum = compare("==", k.clone(), call("enum_kind", []));
    let end = d.clone().field("end");
    let lookup = |kind| call("c_find", [d.clone().field("name"), kind, end.clone()]);
    let duplicate = |kind| compare(">=", lookup(kind), V::Int(0));
    let adts = call("c_any_adt_kind", []);
    let guards = [
        eof.clone(),
        is_struct.clone(),
        is_enum.clone(),
        duplicate(adts.clone()),
        duplicate(k.clone()),
    ];
    check_steps(
        &steps(program, summaries, "c_validate_decls"),
        &guards,
        &["c_reserved_decl", "c_find", "c_validate_decls"],
        |f| {
            if f[&eof] {
                return returns(V::Int(0));
            }
            let kind = if f[&is_struct] || f[&is_enum] {
                adts.clone()
            } else {
                k.clone()
            };
            if f[&duplicate(kind.clone())] {
                return None;
            }
            let tail = call("c_validate_decls", [end.clone()]);
            Some(Step {
                result: tail.clone(),
                events: vec![call("c_reserved_decl", [d.clone()]), lookup(kind), tail],
            })
        },
    );
}

// Check the actual recursion used by c_name and c_less against the span
// recurrences in the Lean model. Checked arithmetic may fail; whenever it
// returns, +1 and -1 have the mathematical signed result.
fn byte_comparators(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>) {
    let a = var("a");
    let b = var("b");
    let ae = var("ae");
    let be = var("be");
    let n = var("n");
    let left = call("source_byte", [a.clone()]);
    let right = call("source_byte", [b.clone()]);
    let inc = |v| compare("+", v, V::Int(1));
    let empty = compare("==", n.clone(), V::Int(0));
    let differ = compare("!=", left.clone(), right.clone());
    check_steps(
        &steps(program, summaries, "c_equal_bytes"),
        &[empty.clone(), differ.clone()],
        &[],
        |f| {
            returns(if f[&empty] {
                V::Bool(true)
            } else if f[&differ] {
                V::Bool(false)
            } else {
                call(
                    "c_equal_bytes",
                    [
                        inc(a.clone()),
                        inc(b.clone()),
                        compare("-", n.clone(), V::Int(1)),
                    ],
                )
            })
        },
    );
    let a_end = compare("==", a.clone(), ae.clone());
    let b_end = compare("==", b.clone(), be.clone());
    let same = compare("==", left.clone(), right.clone());
    check_steps(
        &steps(program, summaries, "c_less_bytes"),
        &[a_end.clone(), b_end.clone(), same.clone()],
        &[],
        |f| {
            returns(if f[&a_end] {
                compare("!=", b.clone(), be.clone())
            } else if f[&b_end] {
                V::Bool(false)
            } else if f[&same] {
                call(
                    "c_less_bytes",
                    [inc(a.clone()), ae.clone(), inc(b.clone()), be.clone()],
                )
            } else {
                compare("<", left.clone(), right.clone())
            })
        },
    );
    let length = |t: &V| compare("-", t.clone().field("end"), t.clone().field("start"));
    let same_len = compare("==", length(&a), length(&b));
    check_steps(
        &steps(program, summaries, "c_name"),
        std::slice::from_ref(&same_len),
        &[],
        |f| {
            returns(if f[&same_len] {
                call(
                    "c_equal_bytes",
                    [
                        a.clone().field("start"),
                        b.clone().field("start"),
                        length(&a),
                    ],
                )
            } else {
                V::Bool(false)
            })
        },
    );
    check_steps(&steps(program, summaries, "c_less"), &[], &[], |_| {
        returns(call(
            "c_less_bytes",
            [
                a.clone().field("start"),
                a.clone().field("end"),
                b.clone().field("start"),
                b.clone().field("end"),
            ],
        ))
    });
}

// Once the first significant token is known, the result and path decisions
// of c_decl must be independent of the offset in leading trivia. This is a
// dataflow property, so harmless changes to how the tail is decoded are fine.
fn depends_only_on_token(value: &V, head: &V) -> bool {
    if value == head {
        return true;
    }
    match value {
        V::Param(_) => false,
        V::Int(_) | V::Bool(_) => true,
        V::Field(v, _) => depends_only_on_token(v, head),
        V::Data(_, fields) => fields.iter().all(|(_, v)| depends_only_on_token(v, head)),
        V::Call(_, args) => args.iter().all(|v| depends_only_on_token(v, head)),
        V::Binary(_, a, b) => depends_only_on_token(a, head) && depends_only_on_token(b, head),
    }
}

fn decoder(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>) {
    // The injected source reader returns -1 outside the input. At any such
    // address lex_at must produce EOF. Therefore the origin of a non-EOF
    // declaration is a nonnegative address, disjoint from the miss sentinel.
    let outside = compare("==", call("source_byte", [var("i")]), V::Int(-1));
    let eof_returns = normal_returns_under(
        &program.functions["lex_at"],
        summaries,
        Facts::from([(outside, true)]),
    );
    assert!(!eof_returns.is_empty());
    for trace in eof_returns {
        assert_eq!(
            trace.result,
            call("tok", [call("eof_kind", []), var("i"), var("i")])
        );
    }
    check_steps(&steps(program, summaries, "tok"), &[], &[], |_| {
        returns(V::Data(
            "Tok".into(),
            vec![
                ("kind".into(), var("kind")),
                ("start".into(), var("start")),
                ("end".into(), var("end")),
            ],
        ))
    });
    let token = call("lex_at", [var("i")]);
    let trivia = call("is_trivia", [token.clone().field("kind")]);
    check_steps(
        &steps(program, summaries, "next_sig"),
        std::slice::from_ref(&trivia),
        &[],
        |f| {
            returns(if f[&trivia] {
                call("next_sig", [token.clone().field("end")])
            } else {
                token.clone()
            })
        },
    );
    let head = call("c_token", [var("at")]);
    let start = head.clone().field("start");
    for (helper, expected) in [
        ("c_token", call("next_sig", [var("at")])),
        ("c_kind", head.clone().field("kind")),
        ("c_next", head.clone().field("end")),
    ] {
        check_steps(&steps(program, summaries, helper), &[], &[], |_| {
            returns(expected.clone())
        });
    }
    let paths = steps(program, summaries, "c_decl");
    assert!(!paths.is_empty());
    for p in paths {
        let V::Data(tag, fields) = &p.result else {
            panic!("expected decoded CDecl")
        };
        assert_eq!(tag, "CDecl");
        let field = |key| &fields.iter().find(|(name, _)| name == key).unwrap().1;
        assert_eq!(field("start"), &start);
        assert!(["fn_kind", "struct_kind", "enum_kind"].iter().any(|kind| {
            p.conditions
                .get(&compare("==", field("kind").clone(), call(kind, [])))
                == Some(&true)
        }));
        assert!(depends_only_on_token(&p.result, &head));
        assert!(p.conditions.keys().all(|c| depends_only_on_token(c, &head)));
        assert!(
            p.calls
                .into_iter()
                .all(|(op, args)| depends_only_on_token(&V::Call(op, args), &head))
        );
    }
    let mut tags = std::collections::BTreeSet::new();
    for kind in [
        "fn_kind",
        "struct_kind",
        "enum_kind",
        "c_any_adt_kind",
        "eof_kind",
    ] {
        let paths = steps(program, summaries, kind);
        let [
            Trace {
                result: V::Int(tag),
                ..
            },
        ] = paths.as_slice()
        else {
            panic!("expected token constant")
        };
        assert!(tags.insert(*tag), "overlapping declaration namespace tags");
    }
}

fn validation(program: &Program, summaries: &BTreeMap<&str, Vec<Trace>>, adts: bool) {
    let (function, kind) = if adts {
        ("c_validate_adts", "c_any_adt_kind")
    } else {
        ("c_functions", "fn_kind")
    };
    let chosen = call(
        "c_next_decl",
        [var("last"), call(kind, []), V::Int(0), V::Int(-1)],
    );
    let none = compare("<", chosen.clone(), V::Int(0));
    let d = call("c_decl", [chosen]);
    let is_struct = compare("==", d.clone().field("kind"), call("struct_kind", []));
    let tail = call(function, [d.clone().field("name")]);
    let fields = call("c_next", [d.clone().field("body")]);
    let guards = [none.clone(), is_struct.clone()];
    check_steps(
        &steps(program, summaries, function),
        &guards,
        &[
            "c_validate_fields",
            "c_validate_variants",
            "c_function",
            function,
        ],
        |f| {
            if f[&none] {
                return returns(V::Int(0));
            }
            let visit = if !adts {
                call("c_function", [d.clone()])
            } else if f[&is_struct] {
                call(
                    "c_validate_fields",
                    [fields.clone(), V::Bool(true), d.clone()],
                )
            } else {
                call("c_validate_variants", [fields.clone(), d.clone()])
            };
            Some(Step {
                result: tail.clone(),
                events: vec![visit, tail.clone()],
            })
        },
    );
}

#[test]
fn declaration_steps_refine_the_traversal_model() {
    super::super::on_stack(|| {
        let source = super::super::checker();
        let program = lower_world(&super::super::world(&source, ""));
        let mut summaries = BTreeMap::new();
        let error = normal_returns(&program.functions["c_error"], &summaries);
        assert!(error.is_empty(), "a duplicate declaration must abort");
        summaries.insert("c_error", error);
        let unsupported = normal_returns(&program.functions["c_unsupported"], &summaries);
        assert!(unsupported.is_empty());
        summaries.insert("c_unsupported", unsupported);
        decoder(&program, &summaries);
        byte_comparators(&program, &summaries);
        lookup_and_selection(&program, &summaries);
        reservation(&program, &summaries);
        validation(&program, &summaries, true);
        validation(&program, &summaries, false);
    });
}
