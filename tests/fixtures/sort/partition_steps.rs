//! Link one step of each introsort partition loop to the scan and exchange
//! rules in lean/IntrosortPartition.lean. Cursor and payload symbols stand
//! for arbitrary values at the cut points.
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Effects, Literal, Pass, PatternKind, Type},
    ir::{FunctionIr, Op, Program, Terminator},
    seq::SeqOp,
};

#[path = "heap_steps.rs"]
mod heap_steps;

const PARTITION: &str = "vesper_2std__sort__unstable__partition_1at$mono$";
const LESS: &str = "vesper_2std__sort__unstable__lt$mono$";
const UNSTABLE: &str = "vesper_2std__sort__unstable__";
const SHORT_RANGE: i128 = 16;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Value {
    Slice,
    Lo,
    Hi,
    Last,
    I,
    J,
    NextI,
    NextJ,
    Pivot,
    Xi,
    Xj,
    LeftPayload,
    RightPayload,
    ReadLeft,
    ReadRight,
    One,
    Unit,
    Bool(bool),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Event {
    Read(Value),
    Less(Value, Value),
    Set(Value, Value),
}

#[derive(Clone, Copy, Debug)]
enum Case {
    Entry,
    Left { limit: bool, less: bool },
    Right { less: bool },
    Exchange { cross: bool },
}

fn step(f: &FunctionIr, less: &str, case: Case, headers: &[usize]) {
    use Value::*;
    let [s, lo, hi, p] = f.params.as_slice() else {
        panic!("partition signature changed");
    };
    let [outer, left, right] = headers else {
        panic!("partition must have an outer loop and two scans");
    };
    let Terminator::Branch {
        yes: right_stop, ..
    } = f.blocks[*right].terminator
    else {
        panic!("right scan must branch at its cutoff");
    };
    let slot = |name: &str| {
        let suffix = format!("_{name}");
        let mut names = f.locals.keys().filter(|k| k.ends_with(&suffix));
        let name = names.next().expect("missing partition slot");
        assert!(names.next().is_none());
        name.as_str()
    };
    let [last, i, j, xi, xj] = ["last", "i", "j", "xi", "xj"].map(slot);
    let mut locals = BTreeMap::from([
        (s.name.as_str(), Slice),
        (&lo.name, Lo),
        (&hi.name, Hi),
        (&p.name, Pivot),
    ]);
    let mut pc = if matches!(case, Case::Entry) {
        0
    } else {
        locals.extend([(last, Last), (i, I), (j, J), (xi, Xi), (xj, Xj)]);
        match case {
            Case::Left { .. } => *left,
            Case::Right { .. } => *right,
            Case::Exchange { .. } => right_stop,
            Case::Entry => unreachable!(),
        }
    };
    let mut values = BTreeMap::new();
    let mut events = Vec::new();
    let mut seen = BTreeSet::new();
    let mut returned = None;
    loop {
        if !seen.is_empty() && (headers.contains(&pc) || pc == right_stop) {
            break;
        }
        assert!(seen.insert(pc), "partition cycle escaped its cut point");
        let block = &f.blocks[pc];
        for ins in &block.instructions {
            assert!(!ins.fallible);
            let value = match &ins.op {
                Op::Unit | Op::Loop => Unit,
                Op::Constant(Literal::Int(1)) => One,
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => locals[root.as_str()],
                Op::Bind { pattern, value } => {
                    let PatternKind::Bind(slot) = &pattern.kind else {
                        panic!("unexpected partition binding");
                    };
                    assert!(locals.insert(slot, values[value]).is_none());
                    Unit
                }
                Op::Write { place, op, value }
                    if op == "=" && [i, j, xi, xj].contains(&place.as_str()) =>
                {
                    locals.insert(place, values[value]);
                    Unit
                }
                Op::Binary(op, a, b) => match (op.as_str(), values[a], values[b], case) {
                    ("wrapping_sub", Hi, One, Case::Entry) => Last,
                    ("wrapping_add", I, One, Case::Left { .. }) => NextI,
                    ("wrapping_sub", J, One, Case::Right { .. }) => NextJ,
                    (">=", NextI, Last, Case::Left { limit, .. }) => Bool(limit),
                    (">=", I, J, Case::Exchange { cross }) => Bool(cross),
                    x => panic!("unexpected cursor operation {x:?}"),
                },
                Op::Unary(op, value) if op == "!" => {
                    let Bool(b) = values[value] else {
                        panic!("unexpected negation")
                    };
                    Bool(!b)
                }
                Op::Seq { op, args } => {
                    let inputs: Vec<_> = args.iter().map(|a| values[&a.value]).collect();
                    let place = args[0]
                        .place
                        .as_ref()
                        .expect("sequence receiver is a place");
                    assert_eq!(place.root, s.name);
                    assert!(place.path.is_empty());
                    match (op, inputs.as_slice()) {
                        (SeqOp::TryGet, [Slice, index @ (NextI | NextJ)]) => {
                            assert_eq!(args[0].pass, Pass::In);
                            events.push(Event::Read(*index));
                            if *index == NextI { ReadLeft } else { ReadRight }
                        }
                        (SeqOp::TrySet, [Slice, index, item]) => {
                            assert_eq!(args[0].pass, Pass::Inout);
                            events.push(Event::Set(*index, *item));
                            Bool(true)
                        }
                        _ => panic!("unexpected partition slice operation {op:?} {inputs:?}"),
                    }
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let inputs: Vec<_> = args.iter().map(|a| values[&a.value]).collect();
                    assert!(args.iter().all(|a| a.pass == Pass::In));
                    // Under the scan bounds every read is present.
                    match (callee.as_str(), inputs.as_slice(), case) {
                        ("Option::unwrap_or", [ReadLeft, Pivot], Case::Left { .. }) => LeftPayload,
                        ("Option::unwrap_or", [ReadRight, Pivot], Case::Right { .. }) => {
                            RightPayload
                        }
                        (name, [LeftPayload, Pivot], Case::Left { less: b, .. })
                            if name == less =>
                        {
                            events.push(Event::Less(LeftPayload, Pivot));
                            Bool(b)
                        }
                        (name, [Pivot, RightPayload], Case::Right { less: b }) if name == less => {
                            events.push(Event::Less(Pivot, RightPayload));
                            Bool(b)
                        }
                        _ => panic!("unexpected partition call {callee} {inputs:?}"),
                    }
                }
                op => panic!("unhandled partition instruction {op:?}"),
            };
            values.insert(ins.dest, value);
        }
        match &block.terminator {
            Terminator::Return(v) => {
                returned = Some(values[v]);
                break;
            }
            Terminator::Branch { condition, yes, no } => {
                let Bool(b) = values[condition] else {
                    panic!("unexpected branch condition")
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
            op => panic!("unhandled partition terminator {op:?}"),
        }
    }
    let unchanged_except = |changed: &[&str]| {
        assert_eq!(locals[last], Last);
        for (slot, value) in [(i, I), (j, J), (xi, Xi), (xj, Xj)] {
            if !changed.contains(&slot) {
                assert_eq!(locals[slot], value);
            }
        }
    };
    match case {
        Case::Entry => {
            assert!(events.is_empty());
            assert_eq!((pc, returned), (*outer, None));
            assert_eq!(
                (locals[last], locals[i], locals[j], locals[xi], locals[xj]),
                (Last, Lo, Hi, Pivot, Pivot)
            );
            // The outer header performs no work before the first left step.
            let block = &f.blocks[*outer];
            assert_eq!(block.instructions.len(), 1);
            assert!(matches!(block.instructions[0].op, Op::Loop));
            assert!(matches!(&block.terminator,
                Terminator::Jump { block, args } if block == left && args.is_empty()));
        }
        Case::Left { limit, less } => {
            assert_eq!(locals[i], NextI);
            unchanged_except(&[i, xi]);
            assert_eq!(returned, None);
            if limit {
                assert!(events.is_empty());
                assert_eq!(locals[xi], Xi);
            } else {
                assert_eq!(locals[xi], LeftPayload);
                assert_eq!(
                    events,
                    [Event::Read(NextI), Event::Less(LeftPayload, Pivot)]
                );
            }
            assert_eq!(pc, if !limit && less { *left } else { *right });
        }
        Case::Right { less } => {
            assert_eq!(locals[j], NextJ);
            unchanged_except(&[j, xj]);
            assert_eq!(locals[xj], RightPayload);
            assert_eq!(
                (pc, returned),
                (if less { *right } else { right_stop }, None)
            );
            assert_eq!(
                events,
                [Event::Read(NextJ), Event::Less(Pivot, RightPayload)]
            );
        }
        Case::Exchange { cross } => {
            unchanged_except(&[]);
            if cross {
                assert_eq!(returned, Some(J));
                assert_eq!(events, [Event::Set(Lo, Xj), Event::Set(J, Pivot)]);
            } else {
                assert_eq!((pc, returned), (*outer, None));
                assert_eq!(events, [Event::Set(I, Xj), Event::Set(J, Xi)]);
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Schedule {
    Entry { call_quick: bool },
    Insertion,
    Heap,
    LeftFirst,
    RightFirst,
}

fn quick_step(f: &FunctionIr, specialization: &str, mode: Schedule) {
    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Term {
        Slice,
        Lo0,
        Hi0,
        Limit0,
        Lo,
        Hi,
        Limit,
        Descend,
        Last,
        Length,
        Half,
        Mid,
        One,
        Zero,
        Threshold,
        Two,
        Fuel,
        PivotRead,
        Payload,
        Pivot,
        After,
        LeftLen,
        RightLen,
        Bool(bool),
        Unit,
    }
    use Term::*;
    let s = &f.params[0];
    let entry = matches!(mode, Schedule::Entry { .. });
    assert_eq!(f.params.len(), if entry { 1 } else { 4 });
    assert_eq!(s.pass, Pass::Inout);
    assert_eq!(s.ty.name(), "Slice");
    assert!(
        f.params[1..]
            .iter()
            .all(|p| p.ty == Type::named("u64") && p.pass == Pass::In)
    );
    assert_eq!(f.effects, Effects::default());
    assert!(f.external_captures.is_empty());
    let slots = ["_lo", "_hi", "_limit"].map(|suffix| {
        let mut names = f.locals.keys().filter(|name| name.ends_with(suffix));
        let name = if entry {
            return "";
        } else {
            names.next().expect("missing quick scheduling slot")
        };
        assert!(names.next().is_none());
        name.as_str()
    });
    let [lo, hi, limit] = slots;
    let args: BTreeMap<_, _> = f
        .params
        .iter()
        .map(|p| p.name.as_str())
        .zip([Slice, Lo0, Hi0, Limit0])
        .collect();
    let mut locals = args.clone();
    let mut values = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let mut calls = Vec::new();
    let mut header = None;
    let mut pc = 0;
    loop {
        if header == Some(pc) {
            let next = match mode {
                Schedule::LeftFirst => (After, Hi),
                Schedule::RightFirst => (Lo, Pivot),
                _ => panic!("fallback did not terminate its range"),
            };
            assert_eq!(
                (locals[lo], locals[hi], locals[limit]),
                (next.0, next.1, Descend)
            );
            assert_eq!(&calls[..3], ["median3", "swap_1at", "partition_1at"]);
            assert_eq!(calls.len(), 4);
            assert_eq!(calls[3], "quick");
            return;
        }
        assert!(seen.insert(pc), "unexpected cycle in quick");
        let b = &f.blocks[pc];
        for ins in &b.instructions {
            assert!(!ins.fallible);
            let value = match &ins.op {
                Op::Loop => {
                    assert!(matches!(b.instructions[0].op, Op::Loop));
                    assert_eq!(header.replace(pc), None);
                    assert_eq!((locals[lo], locals[hi], locals[limit]), (Lo0, Hi0, Limit0));
                    assert!(calls.is_empty());
                    values.clear();
                    locals = args.clone();
                    locals.extend([(lo, Lo), (hi, Hi), (limit, Limit)]);
                    Unit
                }
                Op::Unit => Unit,
                Op::Constant(Literal::Int(0)) => Zero,
                Op::Constant(Literal::Int(1)) => One,
                Op::Constant(Literal::Int(2)) => Two,
                Op::Constant(Literal::Int(SHORT_RANGE)) => Threshold,
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => locals[root.as_str()],
                Op::Bind { pattern, value } => {
                    let v = values[value];
                    let (slot, v) = match (&pattern.kind, v) {
                        (PatternKind::Bind(slot), _) => (slot, v),
                        (
                            PatternKind::Constructor {
                                name,
                                fields,
                                named: false,
                            },
                            PivotRead,
                        ) if name == "Option::Some" => {
                            let [(field, item)] = fields.as_slice() else {
                                panic!("invalid pivot pattern")
                            };
                            assert_eq!(field, "0");
                            let PatternKind::Bind(slot) = &item.kind else {
                                panic!("missing pivot binder")
                            };
                            (slot, Payload)
                        }
                        _ => panic!("unhandled quick binding"),
                    };
                    assert!(locals.insert(slot, v).is_none());
                    Unit
                }
                Op::Write { place, op, value } if op == "=" && slots.contains(&place.as_str()) => {
                    locals.insert(place, values[value]);
                    Unit
                }
                Op::Binary(op, a, b) => match (op.as_str(), values[a], values[b]) {
                    ("wrapping_sub", Hi, Lo) => Length,
                    (">=", Length, Two) => match mode {
                        Schedule::Entry { call_quick } => Bool(call_quick),
                        _ => panic!("unexpected quick length guard"),
                    },
                    ("<=", Length, Threshold) => Bool(matches!(mode, Schedule::Insertion)),
                    ("==", Limit, Zero) => Bool(matches!(mode, Schedule::Heap)),
                    ("wrapping_sub", Limit, One) => Descend,
                    ("wrapping_sub", Hi, One) => Last,
                    (">>", Length, One) => Half,
                    ("wrapping_add", Lo, Half) => Mid,
                    ("wrapping_add", Pivot, One) => After,
                    ("wrapping_sub", Pivot, Lo) => LeftLen,
                    ("wrapping_sub", Hi, After) => RightLen,
                    ("<", LeftLen, RightLen) => Bool(matches!(mode, Schedule::LeftFirst)),
                    x => panic!("unhandled quick cursor operation {x:?}"),
                },
                Op::Seq {
                    op: SeqOp::TryGet,
                    args,
                } => {
                    let [base, pos] = args.as_slice() else {
                        panic!("invalid pivot read")
                    };
                    let place = base
                        .place
                        .as_ref()
                        .expect("pivot read must address the working slice");
                    assert_eq!(place.root, s.name);
                    assert!(place.path.is_empty());
                    assert_eq!(
                        (base.pass, values[&base.value], values[&pos.value]),
                        (Pass::In, Slice, Lo)
                    );
                    PivotRead
                }
                Op::Seq {
                    op: SeqOp::SliceLen,
                    args,
                } if entry => {
                    let [base] = args.as_slice() else {
                        panic!("invalid sort size read")
                    };
                    let place = base
                        .place
                        .as_ref()
                        .expect("size read must address the working slice");
                    assert_eq!(place.root, s.name);
                    assert!(place.path.is_empty());
                    assert_eq!((base.pass, values[&base.value]), (Pass::In, Slice));
                    Length
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } if entry && callee.strip_prefix(UNSTABLE) == Some("depth_1limit") => {
                    let [a] = args.as_slice() else {
                        panic!("invalid depth limit call")
                    };
                    assert_eq!((a.pass, values[&a.value]), (Pass::In, Length));
                    Fuel
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let base = &args[0];
                    let place = base
                        .place
                        .as_ref()
                        .expect("quick call must pass the working slice");
                    assert_eq!(place.root, s.name);
                    assert!(place.path.is_empty());
                    assert_eq!((base.pass, values[&base.value]), (Pass::Inout, Slice));
                    assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                    let inputs: Vec<_> = args[1..].iter().map(|a| values[&a.value]).collect();
                    let name = callee
                        .strip_prefix(UNSTABLE)
                        .expect("unexpected call in quick");
                    let name = if name == "swap_1at" {
                        name
                    } else {
                        let (helper, instance) = name
                            .split_once("$mono$")
                            .expect("expected specialized call");
                        assert_eq!(instance, specialization);
                        helper
                    };
                    calls.push(name);
                    match (name, inputs.as_slice(), mode) {
                        ("insertion", [Lo, Hi], Schedule::Insertion)
                        | ("heapsort", [Lo, Hi], Schedule::Heap)
                        | ("median3", [Lo, Mid, Last], _)
                        | ("swap_1at", [Lo, Mid], _)
                        | ("quick", [Lo, Pivot, Descend], Schedule::LeftFirst)
                        | ("quick", [Zero, Length, Fuel], Schedule::Entry { call_quick: true })
                        | ("quick", [After, Hi, Descend], Schedule::RightFirst) => Unit,
                        ("partition_1at", [Lo, Hi, Payload], _) => Pivot,
                        _ => panic!("invalid quick call {callee} {inputs:?}"),
                    }
                }
                op => panic!("unhandled quick instruction {op:?}"),
            };
            values.insert(ins.dest, value);
        }
        match &b.terminator {
            Terminator::Return(v) => {
                assert_eq!(values[v], Unit);
                let helper = match mode {
                    Schedule::Entry { call_quick } => {
                        assert_eq!(calls, if call_quick { &["quick"][..] } else { &[][..] });
                        return;
                    }
                    Schedule::Insertion => "insertion",
                    Schedule::Heap => "heapsort",
                    _ => panic!("quick partition lost a range"),
                };
                assert_eq!(calls, [helper]);
                return;
            }
            Terminator::Branch { condition, yes, no } => {
                let Bool(b) = values[condition] else {
                    panic!("invalid quick branch")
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
            Terminator::Match { value, arms } => {
                assert_eq!(values[value], PivotRead);
                let mut present = arms.iter().filter_map(|(pat, block)| match &pat.kind {
                    PatternKind::Constructor {
                        name,
                        fields,
                        named: false,
                    } if name == "Option::None" && fields.is_empty() => None,
                    PatternKind::Constructor { name, .. } if name == "Option::Some" => Some(block),
                    _ => panic!("unexpected pivot pattern"),
                });
                pc = *present.next().expect("missing in-bounds pivot");
                assert!(present.next().is_none());
            }
            op => panic!("unhandled quick terminator {op:?}"),
        }
    }
}

pub(super) fn check(program: &Program) {
    let mut checked = 0;
    for f in program.functions.values() {
        let Some(specialization) = f.name.strip_prefix(PARTITION) else {
            continue;
        };
        let [s, lo, hi, p] = f.params.as_slice() else {
            panic!("partition arity changed")
        };
        assert_eq!(s.pass, Pass::Inout);
        assert_eq!(s.ty.name(), "Slice");
        assert!(p.pass == Pass::In && lo.pass == Pass::In && hi.pass == Pass::In);
        assert_eq!(lo.ty, Type::named("u64"));
        assert_eq!(hi.ty, lo.ty);
        assert_eq!(f.result, lo.ty);
        assert_eq!(f.effects, Effects::default());
        assert!(f.external_captures.is_empty());
        let headers: Vec<_> = f
            .blocks
            .iter()
            .enumerate()
            .filter_map(|(i, b)| {
                b.instructions
                    .first()
                    .is_some_and(|ins| matches!(ins.op, Op::Loop))
                    .then_some(i)
            })
            .collect();
        let less = format!("{LESS}{specialization}");
        step(f, &less, Case::Entry, &headers);
        for b in [false, true] {
            step(
                f,
                &less,
                Case::Left {
                    limit: true,
                    less: b,
                },
                &headers,
            );
            step(
                f,
                &less,
                Case::Left {
                    limit: false,
                    less: b,
                },
                &headers,
            );
            step(f, &less, Case::Right { less: b }, &headers);
            step(f, &less, Case::Exchange { cross: b }, &headers);
        }
        // Duplicate the first carried payload in the continuing exchange.
        // This retains both write indices while losing one original item.
        let mut mutant = f.clone();
        let mut exchange = mutant.blocks.iter_mut().filter_map(|block| {
            let [first, second] = block
                .instructions
                .iter_mut()
                .filter_map(|inst| match &mut inst.op {
                    Op::Seq {
                        op: SeqOp::TrySet,
                        args,
                    } => Some(args),
                    _ => None,
                })
                .collect::<Vec<_>>()
                .try_into()
                .ok()?;
            matches!(block.terminator, Terminator::Jump { .. }).then_some((first, second))
        });
        let (first, second) = exchange.next().expect("continuing exchange block");
        second[2] = first[2].clone();
        assert!(exchange.next().is_none());
        assert!(
            std::panic::catch_unwind(|| {
                step(&mutant, &less, Case::Exchange { cross: false }, &headers);
            })
            .is_err()
        );
        let quick = format!("{UNSTABLE}quick$mono${specialization}");
        let sort = format!("{UNSTABLE}sort$mono${specialization}");
        for call_quick in [false, true] {
            quick_step(
                &program.functions[&sort],
                specialization,
                Schedule::Entry { call_quick },
            );
        }
        for mode in [
            Schedule::Insertion,
            Schedule::Heap,
            Schedule::LeftFirst,
            Schedule::RightFirst,
        ] {
            quick_step(&program.functions[&quick], specialization, mode);
        }
        heap_steps::check(program, specialization);
        checked += 1;
    }
    assert!(checked > 0, "missing production partition specializations");
}
