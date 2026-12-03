//! Check the package CFG against the heap construction, child promotion and
//! extraction rules in lean/IntrosortPartition.lean. The programs run against
//! symbolic indices, with every comparison outcome at an arbitrary header.
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Effects, Literal, Pass, PatternKind, Type},
    ir::{FunctionIr, Op, Program, Terminator},
};

const UNSTABLE: &str = "vesper_2std__sort__unstable__";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Index {
    Start,
    Root,
    TwiceRoot,
    Left,
    Right,
    Build,
    PrevBuild,
    End,
    PrevEnd,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Slice,
    Lo,
    Hi,
    N,
    Half,
    Position(Index),
    Absolute(Index),
    Zero,
    One,
    Two,
    Unit,
    Bool(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Less(Index, Index),
    Swap(Value, Value),
    Sift(Value, Value),
}

#[derive(Clone, Copy, Debug)]
enum Scan {
    Sift {
        leaf: bool,
        right: bool,
        prefer_right: bool,
        promote: bool,
    },
    Build,
    Drain {
        done: bool,
    },
}

fn replay(f: &FunctionIr, specialization: &str, scan: Scan) {
    use Index as I;
    use Value::*;
    assert_eq!(f.result, Type::unit());
    assert_eq!(f.effects, Effects::default());
    assert!(f.external_captures.is_empty());
    let s = &f.params[0];
    assert_eq!(s.pass, Pass::Inout);
    assert_eq!(s.ty.name(), "Slice");
    assert!(
        f.params[1..]
            .iter()
            .all(|p| p.pass == Pass::In && p.ty == Type::named("u64"))
    );
    let arg_names = f.params.iter().map(|p| p.name.as_str());
    let inputs: &[Value] = match scan {
        Scan::Sift { .. } => &[Slice, Lo, Position(I::Start), N],
        _ => &[Slice, Lo, Hi],
    };
    assert_eq!(f.params.len(), inputs.len());
    let slot = |suffix: &str| {
        let mut names = f.locals.keys().filter(|k| k.ends_with(suffix));
        let name = names.next().expect("missing heap induction slot");
        assert!(names.next().is_none());
        name.as_str()
    };
    let arg_map: BTreeMap<_, _> = arg_names.zip(inputs.iter().copied()).collect();
    let mut locals = arg_map.clone();
    let mut values = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut events = Vec::new();
    let mut header = None;
    let mut pc = 0;
    let selected = match scan {
        Scan::Sift {
            right: true,
            prefer_right: true,
            ..
        } => I::Right,
        _ => I::Left,
    };
    loop {
        if header == Some(pc) {
            match scan {
                Scan::Sift {
                    leaf: false,
                    promote: true,
                    right,
                    ..
                } => {
                    assert_eq!(locals[slot("_root")], Position(selected));
                    let mut expected = vec![];
                    if right {
                        expected.push(Event::Less(I::Left, I::Right));
                    }
                    expected.extend([
                        Event::Less(I::Root, selected),
                        Event::Swap(Absolute(I::Root), Absolute(selected)),
                    ]);
                    assert_eq!(events, expected);
                }
                Scan::Build => {
                    assert_eq!(locals[slot("_i")], Position(I::PrevBuild));
                    assert_eq!(events, [Event::Sift(Position(I::PrevBuild), N)]);
                }
                Scan::Drain { done: false } => {
                    assert_eq!(locals[slot("_end")], Position(I::PrevEnd));
                    assert_eq!(
                        events,
                        [
                            Event::Swap(Lo, Absolute(I::PrevEnd)),
                            Event::Sift(Zero, Position(I::PrevEnd))
                        ]
                    );
                }
                _ => panic!("heap exit case looped"),
            }
            return;
        }
        assert!(seen.insert(pc), "unmodeled heap loop");
        let b = &f.blocks[pc];
        for ins in &b.instructions {
            assert!(!ins.fallible);
            let value = match &ins.op {
                Op::Loop => {
                    assert!(matches!(b.instructions[0].op, Op::Loop));
                    assert!(events.is_empty());
                    match scan {
                        Scan::Sift { .. } => {
                            assert_eq!(header.replace(pc), None);
                            let root = slot("_root");
                            assert_eq!(locals[root], Position(I::Start));
                            values.clear();
                            locals = arg_map.clone();
                            locals.insert(root, Position(I::Root));
                        }
                        _ => {
                            let n = slot("_n");
                            let i = slot("_i");
                            assert_eq!(locals[n], N);
                            if let Some(end) = f.locals.keys().find(|name| {
                                name.ends_with("_end") && locals.contains_key(name.as_str())
                            }) {
                                assert_eq!(locals[end.as_str()], N);
                                assert_eq!(header.replace(pc), None);
                                values.clear();
                                locals = arg_map.clone();
                                locals.insert(n, N);
                                locals.insert(end, Position(I::End));
                            } else {
                                assert_eq!(locals[i], Half);
                                values.clear();
                                locals = arg_map.clone();
                                locals.insert(n, N);
                                let build = matches!(scan, Scan::Build);
                                if build {
                                    assert_eq!(header.replace(pc), None);
                                }
                                locals.insert(i, if build { Position(I::Build) } else { Zero });
                            }
                        }
                    }
                    Unit
                }
                Op::Unit => Unit,
                Op::Constant(Literal::Int(0)) => Zero,
                Op::Constant(Literal::Int(1)) => One,
                Op::Constant(Literal::Int(2)) => Two,
                Op::Constant(Literal::Bool(v)) => Bool(*v),
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => locals[root.as_str()],
                Op::Bind { pattern, value } => {
                    let PatternKind::Bind(slot) = &pattern.kind else {
                        panic!("unhandled heap binding")
                    };
                    assert!(locals.insert(slot, values[value]).is_none());
                    Unit
                }
                Op::Write { place, op, value }
                    if op == "=" && locals.contains_key(place.as_str()) =>
                {
                    assert!(
                        ["_root", "_child", "_i", "_end"]
                            .iter()
                            .any(|suffix| place.ends_with(suffix))
                    );
                    locals.insert(place, values[value]);
                    Unit
                }
                Op::Binary(op, a, b) => match (op.as_str(), values[a], values[b], scan) {
                    ("wrapping_sub", Hi, Lo, _) => N,
                    (">>", N, One, _) => Half,
                    (">=", Position(I::Root), Half, Scan::Sift { leaf, .. }) => Bool(leaf),
                    ("wrapping_mul", Position(I::Root), Two, Scan::Sift { leaf: false, .. }) => {
                        Position(I::TwiceRoot)
                    }
                    ("wrapping_add", Position(I::TwiceRoot), One, _) => Position(I::Left),
                    ("wrapping_add", Position(I::Left), One, _) => Position(I::Right),
                    ("<", Position(I::Right), N, Scan::Sift { right, .. }) => Bool(right),
                    ("wrapping_add", Lo, Position(i), _) => Absolute(i),
                    ("==", i @ (Zero | Position(I::Build)), Zero, _) => Bool(i == Zero),
                    ("wrapping_sub", Position(I::Build), One, Scan::Build) => {
                        Position(I::PrevBuild)
                    }
                    ("<", Position(I::End), Two, Scan::Drain { done }) => Bool(done),
                    ("wrapping_sub", Position(I::End), One, Scan::Drain { done: false }) => {
                        Position(I::PrevEnd)
                    }
                    x => panic!("unmodeled heap cursor arithmetic {x:?}"),
                },
                Op::Unary(op, v) if op == "!" => {
                    let Bool(b) = values[v] else {
                        panic!("heap comparison expected Boolean")
                    };
                    Bool(!b)
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let place = args[0]
                        .place
                        .as_ref()
                        .expect("heap call lost the working slice");
                    assert_eq!(place.root, s.name);
                    assert!(place.path.is_empty());
                    assert_eq!(values[&args[0].value], Slice);
                    assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                    let rest: Vec<_> = args[1..].iter().map(|a| values[&a.value]).collect();
                    let less = format!("{UNSTABLE}lt_1at$mono${specialization}");
                    let sift = format!("{UNSTABLE}sift$mono${specialization}");
                    match (callee.as_str(), rest.as_slice(), scan) {
                        (
                            name,
                            [Absolute(a), Absolute(b)],
                            Scan::Sift {
                                prefer_right,
                                promote,
                                ..
                            },
                        ) if name == less => {
                            assert_eq!(args[0].pass, Pass::In);
                            events.push(Event::Less(*a, *b));
                            match (*a, *b) {
                                (I::Left, I::Right) => Bool(prefer_right),
                                (I::Root, child) if child == selected => Bool(promote),
                                _ => panic!("incorrect heap comparator operands"),
                            }
                        }
                        (name, [a, b], _) if name.strip_prefix(UNSTABLE) == Some("swap_1at") => {
                            assert_eq!(args[0].pass, Pass::Inout);
                            events.push(Event::Swap(*a, *b));
                            Unit
                        }
                        (name, [Lo, a, b], _) if name == sift => {
                            assert_eq!(args[0].pass, Pass::Inout);
                            events.push(Event::Sift(*a, *b));
                            Unit
                        }
                        _ => panic!("unmodeled heap call {callee} {rest:?}"),
                    }
                }
                op => panic!("unmodeled heap instruction {op:?}"),
            };
            values.insert(ins.dest, value);
        }
        match &b.terminator {
            Terminator::Return(v) => {
                assert_eq!(values[v], Unit);
                assert!(header.is_some());
                let mut expected = Vec::new();
                match scan {
                    Scan::Sift { leaf: true, .. } | Scan::Drain { done: true } => {}
                    Scan::Sift {
                        leaf: false,
                        right,
                        promote: false,
                        ..
                    } => {
                        if right {
                            expected.push(Event::Less(I::Left, I::Right));
                        }
                        expected.push(Event::Less(I::Root, selected));
                    }
                    _ => panic!("heap step terminated before its back edge"),
                }
                assert_eq!(events, expected);
                return;
            }
            Terminator::Branch { condition, yes, no } => {
                let Bool(b) = values[condition] else {
                    panic!("unmodeled heap branch")
                };
                pc = if b { *yes } else { *no };
            }
            Terminator::Jump { block, args } => {
                let params = &f.blocks[*block].params;
                assert_eq!(params.len(), args.len());
                let transferred: Vec<_> = args.iter().map(|v| values[v]).collect();
                values.extend(params.iter().copied().zip(transferred));
                pc = *block;
            }
            op => panic!("unmodeled heap terminator {op:?}"),
        }
    }
}

pub(super) fn check(program: &Program, instance: &str) {
    let sift = &program.functions[&format!("{UNSTABLE}sift$mono${instance}")];
    replay(
        sift,
        instance,
        Scan::Sift {
            leaf: true,
            right: false,
            prefer_right: false,
            promote: false,
        },
    );
    for promote in [false, true] {
        for (right, prefer_right) in [(false, false), (true, false), (true, true)] {
            replay(
                sift,
                instance,
                Scan::Sift {
                    leaf: false,
                    right,
                    prefer_right,
                    promote,
                },
            );
        }
    }
    let heap = &program.functions[&format!("{UNSTABLE}heapsort$mono${instance}")];
    replay(heap, instance, Scan::Build);
    replay(heap, instance, Scan::Drain { done: false });
    replay(heap, instance, Scan::Drain { done: true });
}
