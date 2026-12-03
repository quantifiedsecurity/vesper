//! Replay one arbitrary iteration of stable::merge on its lowered package
//! CFG. At entry lo <= mid <= hi and both slices cover hi. The unread
//! intervals are [left, mid) and [right, hi). At every back edge the
//! destination cursor has advanced once per consumed element. Thus a live
//! head is in bounds, and every output index (including the bulk tail) fits.
//! The allowed tests below depend only on interval exhaustion and lt(b,a).
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Effects, Literal, Pass, Pattern, PatternKind, Type},
    ir::{Argument, FunctionIr, Op, Program, Terminator, ValueId},
    seq::SeqOp,
};

#[path = "stable_schedule.rs"]
mod stable_schedule;

const MERGE: &str = "vesper_2std__sort__stable__merge$mono$";
const WRITE_NEXT: &str = "vesper_2std__sort__stable__write_1next";
const LESS: &str = "vesper_2std__sort__unstable__lt$mono$";

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Side {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Value {
    Src,
    Dst,
    Lo,
    Mid,
    Hi,
    Out,
    NextOut,
    One,
    Unit,
    Cursor(Side),
    Advanced(Side),
    Head(Side),
    SomeHead(Side),
    Remainder(Side),
    Bool(bool),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Action {
    Emit(Side),
    Copy(Side),
}

struct Case {
    left: bool,
    right: bool,
    take_right: bool,
}

fn receiver(arg: &Argument, param: &str, pass: Pass) {
    let place = arg.place.as_ref().expect("slice receiver needs a place");
    assert_eq!(place.root, param);
    assert!(place.path.is_empty());
    assert_eq!(arg.pass, pass);
}

fn some_payload(p: &Pattern) -> Option<&str> {
    let PatternKind::Constructor {
        name,
        fields,
        named: false,
    } = &p.kind
    else {
        return None;
    };
    let [(field, pat)] = fields.as_slice() else {
        return None;
    };
    if name != "Option::Some" || field != "0" {
        return None;
    }
    match &pat.kind {
        PatternKind::Bind(n) => Some(n),
        _ => None,
    }
}

fn replay(f: &FunctionIr, case: &Case, less: &str) {
    use Side::{Left, Right};
    use Value::*;
    let [src, dst, lo, mid, hi] = f.params.as_slice() else {
        panic!("merge signature changed")
    };
    assert_eq!((src.pass, dst.pass), (Pass::In, Pass::Inout));
    assert_eq!(src.ty.name(), "Slice");
    assert_eq!(src.ty, dst.ty);
    assert!(
        [lo, mid, hi]
            .iter()
            .all(|p| p.pass == Pass::In && p.ty == Type::named("u64"))
    );
    assert_eq!(f.result, Type::unit());
    assert_eq!(f.effects, Effects::default());
    assert!(f.external_captures.is_empty());

    // The IR suffix keeps the original lexical binder. Read and write these
    // exact slots, checking their initialization before generalizing them.
    let cursor = |suffix: &str| {
        let names: Vec<_> = f.locals.keys().filter(|k| k.ends_with(suffix)).collect();
        let [name] = names.as_slice() else {
            panic!("ambiguous cursor {suffix}")
        };
        name.as_str()
    };
    let (l, r, o) = (cursor("_left"), cursor("_right"), cursor("_out"));
    let slots0 = [
        (src.name.as_str(), Src),
        (&dst.name, Dst),
        (&lo.name, Lo),
        (&mid.name, Mid),
        (&hi.name, Hi),
    ];
    let mut slots = BTreeMap::from(slots0);
    let mut values = BTreeMap::<ValueId, Value>::new();
    let mut seen = BTreeSet::new();
    let mut header = None;
    let mut actions = vec![];
    let mut pc = 0;
    loop {
        let b = &f.blocks[pc];
        if header == Some(pc) {
            assert!(case.left && case.right);
            let side = if case.take_right { Right } else { Left };
            assert_eq!(actions, [Action::Emit(side)]);
            assert_eq!(
                slots[l],
                if side == Left {
                    Advanced(Left)
                } else {
                    Cursor(Left)
                }
            );
            assert_eq!(
                slots[r],
                if side == Right {
                    Advanced(Right)
                } else {
                    Cursor(Right)
                }
            );
            assert_eq!(slots[o], NextOut);
            return;
        }
        assert!(seen.insert(pc), "unexpected cycle in merge");
        for ins in &b.instructions {
            assert!(!ins.fallible);
            let v = match &ins.op {
                Op::Loop => {
                    assert!(matches!(b.instructions[0].op, Op::Loop));
                    assert_eq!(header.replace(pc), None);
                    assert_eq!((slots[l], slots[r], slots[o]), (Lo, Mid, Lo));
                    assert!(actions.is_empty());
                    // Re-enter with only the induction invariant. A temporary
                    // from the preheader need not have the same value here.
                    values.clear();
                    slots = BTreeMap::from(slots0);
                    slots.extend([(l, Cursor(Left)), (r, Cursor(Right)), (o, Out)]);
                    Unit
                }
                Op::Unit => Unit,
                Op::Constant(Literal::Bool(b)) => Bool(*b),
                Op::Constant(Literal::Int(1)) => One,
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => slots[root.as_str()],
                Op::Bind { pattern, value } => {
                    match (&pattern.kind, values[value]) {
                        (PatternKind::Wild, _) => (),
                        (PatternKind::Bind(slot), value) => {
                            assert!(slots.insert(slot, value).is_none());
                        }
                        (_, SomeHead(s)) => {
                            assert!(
                                slots
                                    .insert(some_payload(pattern).unwrap(), Head(s))
                                    .is_none()
                            );
                        }
                        _ => panic!("unexpected bind"),
                    }
                    Unit
                }
                Op::Write { place, op, value }
                    if op == "=" && [l, r, o].contains(&place.as_str()) =>
                {
                    slots.insert(place, values[value]);
                    Unit
                }
                Op::Binary(op, a, b) => match (op.as_str(), values[a], values[b]) {
                    (">=", Cursor(Left), Mid) => Bool(!case.left),
                    (">=", Cursor(Right), Hi) => Bool(!case.right),
                    ("<", Cursor(Left), Mid) => Bool(case.left),
                    ("<", Cursor(Right), Hi) => Bool(case.right),
                    ("wrapping_add", Cursor(s), One) => Advanced(s),
                    x => panic!("unexpected index operation {x:?}"),
                },
                Op::Seq { op, args } => {
                    let inputs: Vec<_> = args.iter().map(|a| values[&a.value]).collect();
                    match (op, inputs.as_slice()) {
                        (SeqOp::TryGet, [Src, Cursor(s)]) => {
                            receiver(&args[0], &src.name, Pass::In);
                            assert!(match s {
                                Left => case.left,
                                Right => case.right,
                            });
                            SomeHead(*s)
                        }
                        (SeqOp::SubSlice, [Src, Cursor(Left), Mid]) => Remainder(Left),
                        (SeqOp::SubSlice, [Src, Cursor(Right), Hi]) => Remainder(Right),
                        (SeqOp::CopyFrom { total: true }, [Dst, Out, Remainder(s)]) => {
                            receiver(&args[0], &dst.name, Pass::Inout);
                            actions.push(Action::Copy(*s));
                            Bool(true)
                        }
                        _ => panic!("unexpected sequence operation {op:?} on {inputs:?}"),
                    }
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let inputs: Vec<_> = args.iter().map(|a| values[&a.value]).collect();
                    match (callee.as_str(), inputs.as_slice()) {
                        (n, [Head(Right), Head(Left)]) if n == less => {
                            assert!(args.iter().all(|a| a.pass == Pass::In));
                            Bool(case.take_right)
                        }
                        (WRITE_NEXT, [Dst, Out, Head(s)]) => {
                            receiver(&args[0], &dst.name, Pass::Inout);
                            assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                            actions.push(Action::Emit(*s));
                            NextOut
                        }
                        _ => panic!("unexpected call {callee} on {inputs:?}"),
                    }
                }
                op => panic!("unexpected merge instruction {op:?}"),
            };
            values.insert(ins.dest, v);
        }
        pc = match &b.terminator {
            Terminator::Return(v) if values[v] == Unit => {
                assert!(header.is_some());
                assert_eq!(
                    (slots[l], slots[r], slots[o]),
                    (Cursor(Left), Cursor(Right), Out)
                );
                match (case.left, case.right) {
                    (true, false) => assert_eq!(actions, [Action::Copy(Left)]),
                    (false, true) => assert_eq!(actions, [Action::Copy(Right)]),
                    (false, false) => assert!(actions.is_empty()),
                    (true, true) => panic!("early return with two live heads"),
                }
                return;
            }
            Terminator::Branch { condition, yes, no } => match values[condition] {
                Bool(true) => *yes,
                Bool(false) => *no,
                _ => panic!("unknown branch"),
            },
            Terminator::Jump { block, args } => {
                let ps = &f.blocks[*block].params;
                assert_eq!(ps.len(), args.len());
                let sent: Vec<_> = args.iter().map(|a| values[a]).collect();
                values.extend(ps.iter().copied().zip(sent));
                *block
            }
            Terminator::Match { value, arms } => {
                assert!(matches!(values[value], SomeHead(_)));
                let (p, dest) = arms.first().unwrap();
                assert!(some_payload(p).is_some() || matches!(p.kind, PatternKind::Wild));
                *dest
            }
            t => panic!("unexpected merge terminator {t:?}"),
        };
    }
}

pub(super) fn check(program: &Program) {
    let mut count = 0;
    for (name, f) in &program.functions {
        let Some(instance) = name.strip_prefix(MERGE) else {
            continue;
        };
        let less = format!("{LESS}{instance}");
        assert!(program.functions.contains_key(&less));
        stable_schedule::check(program, instance);
        for left in [false, true] {
            for right in [false, true] {
                for take_right in [false, true] {
                    replay(
                        f,
                        &Case {
                            left,
                            right,
                            take_right,
                        },
                        &less,
                    );
                }
            }
        }
        count += 1;
    }
    assert!(count > 0, "no instantiated merge helper in sort package");
}
