//! Symbolically execute the package's unspecialized swap CFG. Indices have
//! no operations except indexing the one slice, and elements are opaque.
//! Consequently equality of the indices and presence at each index cover
//! all possible executions, regardless of length or element type. Any new
//! instruction that could distinguish two cases must be handled explicitly.
use std::collections::{BTreeMap, BTreeSet};

use vesper::{
    ast::{Effects, Literal, Mode, Pass, Pattern, PatternKind, Type, pattern_names},
    ir::{Argument, FunctionIr, Op, Program, Terminator, ValueId},
    seq::SeqOp,
};

const MODULE: &str = "vesper_2std__sort__unstable__";
const SWAP: &str = "vesper_2std__sort__unstable__swap_1at";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Value {
    Slice,
    Index(usize),
    Element(usize),
    Read(Option<usize>),
    Bool(bool),
    Order(std::cmp::Ordering),
    Unit,
}

fn payload(pattern: &Pattern) -> Option<&str> {
    let PatternKind::Constructor {
        name,
        fields,
        named: false,
    } = &pattern.kind
    else {
        return None;
    };
    let [(field, pattern)] = fields.as_slice() else {
        return None;
    };
    if name != "Option::Some" || field != "0" {
        return None;
    }
    match &pattern.kind {
        PatternKind::Bind(n) => Some(n),
        _ => None,
    }
}

fn receiver(arg: &Argument, root: &str, pass: Pass) {
    let place = arg.place.as_ref().expect("slice argument must be a place");
    assert_eq!(place.root, root);
    assert!(place.path.is_empty());
    assert_eq!(arg.pass, pass);
}

// Storage is a map from the two index equivalence classes to arbitrary input
// origins. Every other position is framed: the accepted instructions can
// only write using one of those two original index operands.
struct Comparisons<'a> {
    program: &'a Program,
    comparator: &'a str,
    less: String,
    less_at: String,
    ranks: [usize; 3],
}

fn matches_value(p: &Pattern, v: Value) -> bool {
    match (&p.kind, v) {
        (PatternKind::Wild | PatternKind::Bind(_), _) => true,
        (_, Value::Read(opt)) => {
            payload(p).expect("unsupported option pattern");
            opt.is_some()
        }
        (
            PatternKind::Constructor {
                name,
                fields,
                named: false,
            },
            Value::Order(value),
        ) if fields.is_empty() && name == "Less" => value.is_lt(),
        _ => panic!("unsupported match on {v:?}"),
    }
}

fn evaluate(
    f: &FunctionIr,
    actuals: &[Value],
    storage: &mut [Option<usize>],
    comparisons: Option<&Comparisons<'_>>,
    ancestors: &mut BTreeSet<String>,
) -> Value {
    assert_eq!(f.params.len(), actuals.len());
    assert!(ancestors.insert(f.name.clone()), "unexpected recursion");
    let mut slots: BTreeMap<_, _> = f
        .params
        .iter()
        .zip(actuals)
        .map(|(p, v)| (p.name.as_str(), *v))
        .collect();
    let mut values: BTreeMap<ValueId, Value> = BTreeMap::new();
    let mut block = 0;
    for _ in &f.blocks {
        let b = &f.blocks[block];
        for ins in &b.instructions {
            assert!(!ins.fallible);
            let result = match &ins.op {
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => slots[root.as_str()],
                Op::Bind { pattern, value } => {
                    let v = values[value];
                    match (&pattern.kind, v) {
                        (PatternKind::Wild, _) => {}
                        (PatternKind::Bind(slot), _) => {
                            slots.insert(slot, v);
                        }
                        (_, Value::Read(Some(origin))) => {
                            slots.insert(
                                payload(pattern).expect("expected Some pattern"),
                                Value::Element(origin),
                            );
                        }
                        (_, Value::Order(_)) => assert!(matches_value(pattern, v)),
                        _ => panic!("unhandled binding"),
                    }
                    Value::Unit
                }
                Op::Seq {
                    op: SeqOp::TryGet,
                    args,
                } => {
                    let [base, index] = args.as_slice() else {
                        panic!("TryGet arity")
                    };
                    receiver(base, &f.params[0].name, Pass::In);
                    assert_eq!(values[&base.value], Value::Slice);
                    let Value::Index(k) = values[&index.value] else {
                        panic!("unknown index")
                    };
                    Value::Read(storage[k])
                }
                Op::Seq {
                    op: SeqOp::TrySet,
                    args,
                } => {
                    let [base, index, item] = args.as_slice() else {
                        panic!("TrySet arity")
                    };
                    receiver(base, &f.params[0].name, Pass::Inout);
                    assert_eq!(values[&base.value], Value::Slice);
                    let Value::Index(k) = values[&index.value] else {
                        panic!("unknown index")
                    };
                    let Value::Element(origin) = values[&item.value] else {
                        panic!("unknown payload")
                    };
                    if let Some(slot) = &mut storage[k] {
                        *slot = origin;
                    }
                    Value::Bool(storage[k].is_some())
                }
                Op::Unit => Value::Unit,
                Op::Constant(Literal::Bool(b)) => Value::Bool(*b),
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let m = comparisons.expect("unhandled call in swap");
                    let input: Vec<_> = args.iter().map(|a| values[&a.value]).collect();
                    if callee == m.comparator {
                        let [Value::Element(a), Value::Element(b)] = input.as_slice() else {
                            panic!("unexpected comparison operands")
                        };
                        Value::Order(m.ranks[*a].cmp(&m.ranks[*b]))
                    } else {
                        assert!(callee == SWAP || callee == &m.less || callee == &m.less_at);
                        evaluate(
                            &m.program.functions[callee],
                            &input,
                            storage,
                            comparisons,
                            ancestors,
                        )
                    }
                }
                Op::Exit { value, owner } if owner == &f.name => {
                    ancestors.remove(&f.name);
                    return values[value];
                }
                op => panic!("unhandled swap instruction {op:?}"),
            };
            values.insert(ins.dest, result);
        }
        match &b.terminator {
            Terminator::Return(v) => {
                ancestors.remove(&f.name);
                return values[v];
            }
            Terminator::Branch { condition, yes, no } => {
                let Value::Bool(b) = values[condition] else {
                    panic!("non-Boolean branch")
                };
                block = if b { *yes } else { *no };
            }
            Terminator::Jump { block: dest, args } => {
                let params = &f.blocks[*dest].params;
                assert_eq!(params.len(), args.len());
                let transferred: Vec<_> = args.iter().map(|v| values[v]).collect();
                values.extend(params.iter().copied().zip(transferred));
                block = *dest;
            }
            Terminator::Match { value, arms } => {
                block = arms
                    .iter()
                    .find_map(|(p, b)| matches_value(p, values[value]).then_some(*b))
                    .expect("non-exhaustive match");
            }
            x => panic!("unhandled swap terminator {x:?}"),
        }
    }
    panic!("swap did not terminate in its acyclic CFG");
}

fn replay(f: &FunctionIr, second: usize, storage: &mut [Option<usize>; 2]) {
    let args = [Value::Slice, Value::Index(0), Value::Index(second)];
    assert_eq!(
        evaluate(f, &args, storage, None, &mut BTreeSet::new()),
        Value::Unit
    );
}

// Every triple of inputs to a total preorder has at most three distinct
// ranks. Comparisons use only these ranks; writes move the entire opaque
// payload. This universally covers tied ranks with distinct payloads.
fn pivot_order(program: &Program, specialized: &str, comparator: &str) {
    let order = &program.functions[comparator];
    assert_eq!(order.effects, Effects::default());
    assert!(order.external_captures.is_empty());
    assert_eq!(order.result, Type::named("Ordering"));
    let [left, right] = order.params.as_slice() else {
        panic!("unexpected comparator arity")
    };
    assert_eq!(left.ty, right.ty);
    assert!(
        order
            .params
            .iter()
            .all(|p| p.pass == Pass::In && p.projections.is_empty())
    );
    let f = &program.functions[&format!("{MODULE}median3$mono${specialized}")];
    let args = [
        Value::Slice,
        Value::Index(0),
        Value::Index(1),
        Value::Index(2),
    ];
    let mut m = Comparisons {
        program,
        comparator,
        less: format!("{MODULE}lt$mono${specialized}"),
        less_at: format!("{MODULE}lt_1at$mono${specialized}"),
        ranks: [0; 3],
    };
    let ranks = 0..m.ranks.len();
    for a in ranks.clone() {
        for b in ranks.clone() {
            for c in ranks.clone() {
                m.ranks = [a, b, c];
                let mut storage = [Some(0), Some(1), Some(2)];
                assert_eq!(
                    evaluate(f, &args, &mut storage, Some(&m), &mut BTreeSet::new()),
                    Value::Unit
                );
                let mut origins = storage.map(Option::unwrap);
                assert!(
                    origins.map(|i| m.ranks[i]).is_sorted(),
                    "median partition pivot order"
                );
                origins.sort_unstable();
                assert_eq!(origins, [0, 1, 2], "lost a tagged payload");
            }
        }
    }
}

fn transposition(f: &FunctionIr) {
    assert_eq!(f.effects, Effects::default());
    assert_eq!(f.bounds, BTreeMap::from([("T".to_owned(), Mode::Copy)]));
    assert!(f.external_captures.is_empty());
    assert_eq!(f.result, Type::unit());
    let [s, i, j] = f.params.as_slice() else {
        panic!("unexpected swap signature")
    };
    assert_eq!(s.pass, Pass::Inout);
    assert_eq!(
        s.ty,
        Type::Named("Slice".to_owned(), vec![Type::named("T")])
    );
    for index in [i, j] {
        assert_eq!(index.pass, Pass::In);
        assert_eq!(index.ty, Type::named("u64"));
    }

    for second in [0, 1] {
        for first_present in [false, true] {
            for second_present in [false, true] {
                let before = [first_present.then_some(0), second_present.then_some(1)];
                let mut after = before;
                replay(f, second, &mut after);
                let mut expected = before;
                if before[0].is_some() && before[second].is_some() {
                    expected.swap(0, second);
                }
                assert_eq!(after, expected);
            }
        }
    }
}

// For these helpers a permutation is inductive across every CFG edge:
// scalar instructions have no slice effect, and the only mutable calls
// apply already-proved permutations to the same slice. This covers every
// iteration of the loops without a bound on their trip counts.
fn composes_swaps(f: &FunctionIr, program: &Program, proved: &BTreeSet<String>) {
    let slice = &f.params[0].name;
    assert_eq!(f.params[0].pass, Pass::Inout);
    assert_eq!(f.params[0].ty.name(), "Slice");
    assert!(
        f.params[1..]
            .iter()
            .all(|p| p.ty == Type::named("u64") && p.pass == Pass::In)
    );
    assert!(f.effects == Effects::default() && f.external_captures.is_empty());
    for b in &f.blocks {
        for ins in &b.instructions {
            match &ins.op {
                Op::Constant(_)
                | Op::Unit
                | Op::Loop
                | Op::Unary(..)
                | Op::Binary(..)
                | Op::Read { .. } => (),
                Op::Bind { pattern, .. } if !pattern_names(pattern).contains(slice) => (),
                Op::Write { place, .. } if f.locals.get(place) == Some(&Type::named("u64")) => (),
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let callee_type = &program.functions[callee];
                    assert_eq!(callee_type.effects, Effects::default());
                    assert!(callee_type.external_captures.is_empty());
                    assert_eq!(args.len(), callee_type.params.len());
                    if proved.contains(callee) {
                        receiver(&args[0], slice, Pass::Inout);
                    }
                    for (index, (arg, param)) in args.iter().zip(&callee_type.params).enumerate() {
                        if proved.contains(callee) && index == 0 {
                            continue;
                        }
                        assert_eq!(arg.pass, Pass::In);
                        assert_eq!(param.pass, Pass::In);
                    }
                }
                op => panic!("unproved slice effect in {}: {op:?}", f.name),
            }
        }
    }
}

pub(super) fn check(program: &Program) {
    pivot_order(program, "u32", "impl$Ord.u32$cmp");
    pivot_order(
        program,
        "f64$vesper_2std__sort__floats__TotalOrderF64",
        "model$vesper_2std__sort__floats__TotalOrderF64$cmp",
    );
    let swap = &program.functions[SWAP];
    transposition(swap);
    // A lost write can preserve length and even pass equal-payload examples.
    // In the distinguishing model the two origins are always different.
    let mut mutant = swap.clone();
    let mut writes = mutant
        .blocks
        .iter_mut()
        .flat_map(|block| &mut block.instructions)
        .filter_map(|ins| match &mut ins.op {
            Op::Seq {
                op: SeqOp::TrySet,
                args,
            } => Some(args),
            _ => None,
        });
    let first_payload = writes.next().expect("first swap write")[2].clone();
    writes.next().expect("second swap write")[2] = first_payload;
    let mut origins = [Some(0), Some(1)];
    replay(&mutant, 1, &mut origins);
    assert_eq!(origins, [Some(1), Some(1)]);
    let mut proved = BTreeSet::from([SWAP.to_owned()]);
    for helper in ["median3", "sift", "heapsort"] {
        let prefix = format!("{MODULE}{helper}$mono$");
        let instances: Vec<_> = program
            .functions
            .values()
            .filter(|f| f.name.starts_with(&prefix))
            .collect();
        assert!(
            !instances.is_empty(),
            "missing package instantiations of {helper}"
        );
        for f in instances {
            composes_swaps(f, program, &proved);
            proved.insert(f.name.clone());
        }
    }
}
