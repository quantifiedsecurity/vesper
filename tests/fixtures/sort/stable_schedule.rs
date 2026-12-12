//! Relate the checked scheduler to the pass and insertion equations in
//! SortRunComposition. Values are symbolic. Only branch outcomes vary,
//! so loop bodies are checked from an arbitrary invariant-satisfying state.
use super::{receiver, some_payload};
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Effects, Literal, Pass, PatternKind},
    ir::{Argument, FunctionIr, Op, Program, Terminator, ValueId},
    seq::SeqOp,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum V {
    Unit,
    Word(i128),
    Bool(bool),
    Slice,
    Scratch,
    ScratchView,
    Length,
    Run,
    InitialWidth,
    Width,
    Doubled,
    Lo,
    Mid,
    Hi,
    InitialIndex,
    Index,
    NextIndex,
    Hole,
    Predecessor,
    First,
    SomeFirst,
    Item,
    SomeItem,
    Previous,
    SomePrevious,
}
use V::*;

#[derive(Debug, PartialEq, Eq)]
enum Event {
    Insert,
    StartMergeRuns,
    Merge,
    PassToScratch,
    PassToSlice,
    CopyBack,
    Allocate,
    Resize,
    Shift,
    FillHole,
}

#[derive(Clone, Copy)]
enum Function {
    Entry,
    Pass,
    MergeRuns,
    Insertion,
}

#[derive(Clone, Copy)]
struct Case {
    trivial: bool,
    small: bool,
    loop_live: bool,
    in_scratch: bool,
    hole_has_predecessor: bool,
    shift: bool,
}

struct State<'a> {
    f: &'a FunctionIr,
    instance: &'a str,
    function: Function,
    case: Case,
    slots: BTreeMap<&'a str, V>,
    values: BTreeMap<ValueId, V>,
    events: Vec<Event>,
    header: Option<usize>,
    inner: Option<usize>,
}

const STABLE: &str = "vesper_2std__sort__stable__";
const UNSTABLE: &str = "vesper_2std__sort__unstable__";
const RUN_END: &str = "vesper_2std__sort__stable__run_1end";
const MIN_U64: &str = "vesper_2std__sort__stable__min_1u64";
const INITIAL_RUN: i128 = 16;

impl State<'_> {
    fn symbol(&self, suffix: &str) -> &str {
        let mut matches = self.f.locals.keys().filter(|key| key.ends_with(suffix));
        let slot = matches.next().unwrap();
        assert!(matches.next().is_none());
        slot
    }

    fn initial(&mut self, block: usize) {
        if self.header.is_some() && matches!(self.function, Function::Insertion) {
            assert!(self.inner.replace(block).is_none());
            let j = self
                .f
                .locals
                .keys()
                .find(|key| key.ends_with("_j"))
                .unwrap();
            assert_eq!(self.slots.insert(j, Hole), Some(Index));
            self.values.clear();
            return;
        }
        assert!(self.header.replace(block).is_none());
        self.values.clear();
        match self.function {
            Function::Entry | Function::Pass => {
                let slot = self
                    .f
                    .locals
                    .keys()
                    .find(|key| key.ends_with("_lo"))
                    .unwrap();
                assert_eq!(self.slots.insert(slot, Lo), Some(Word(0)));
                assert!(self.events.is_empty());
            }
            Function::MergeRuns => {
                let w = self
                    .f
                    .locals
                    .keys()
                    .find(|key| key.ends_with("_width"))
                    .unwrap();
                let side = self
                    .f
                    .locals
                    .keys()
                    .find(|key| key.ends_with("_in_scratch"))
                    .unwrap();
                // The first pass starts at min(run, n). Require the clamp
                // before abstracting to an arbitrary loop-header width.
                assert_eq!(self.slots.insert(w, Width), Some(InitialWidth));
                assert_eq!(
                    self.slots.insert(side, Bool(self.case.in_scratch)),
                    Some(Bool(false))
                );
                assert_eq!(self.events, [Event::Allocate, Event::Resize]);
                self.events.clear();
            }
            Function::Insertion => {
                let i = self
                    .f
                    .locals
                    .keys()
                    .find(|key| key.ends_with("_i"))
                    .unwrap();
                assert_eq!(self.slots.insert(i, Index), Some(InitialIndex));
                assert!(self.events.is_empty());
            }
        }
    }

    fn sequence(&mut self, op: &SeqOp, args: &[Argument], inputs: &[V]) -> V {
        match (op, inputs) {
            (SeqOp::SliceLen, [Slice]) => Length,
            (SeqOp::TryGet, [Slice, Word(0)]) => {
                assert!(!self.case.small && !self.case.trivial);
                SomeFirst
            }
            (SeqOp::TryGet, [Slice, Index]) if self.case.loop_live => SomeItem,
            (SeqOp::TryGet, [Slice, Predecessor]) if self.case.hole_has_predecessor => SomePrevious,
            (SeqOp::TrySet, [Slice, Hole, value @ (Item | Previous)]) => {
                receiver(&args[0], "s", Pass::Inout);
                self.events.push(if *value == Item {
                    Event::FillHole
                } else {
                    Event::Shift
                });
                Bool(true)
            }
            (SeqOp::WithCapacity, [Length]) => {
                self.events.push(Event::Allocate);
                Scratch
            }
            (SeqOp::Resize, [Scratch, Length, First]) => {
                let place = args[0].place.as_ref().unwrap();
                assert_eq!(self.slots[place.root.as_str()], Scratch);
                receiver(&args[0], &place.root, Pass::Inout);
                self.events.push(Event::Resize);
                Unit
            }
            (SeqOp::AsSlice, [Scratch]) => ScratchView,
            (SeqOp::CopyFrom { total: true }, [Slice, Word(0), ScratchView]) => {
                receiver(&args[0], "s", Pass::Inout);
                self.events.push(Event::CopyBack);
                Bool(true)
            }
            _ => panic!("unexpected sequence operation {op:?} on {inputs:?}"),
        }
    }

    fn call(&mut self, name: &str, args: &[Argument], inputs: &[V]) -> V {
        let matches = |prefix: &str, helper: &str| {
            name.strip_prefix(prefix)
                .and_then(|n| n.strip_prefix(helper))
                == Some(self.instance)
        };
        match inputs {
            [Run, Length] if name == MIN_U64 && matches!(self.function, Function::MergeRuns) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                InitialWidth
            }
            [Lo, Word(INITIAL_RUN) | Width, Length] if name == RUN_END => Mid,
            [Mid, Width, Length] if name == RUN_END => Hi,
            [Width, Width, Length] if name == RUN_END => Doubled,
            [SomePrevious, Item] if name == "Option::unwrap_or" => Previous,
            [Item, Previous] if matches(UNSTABLE, "lt$mono$") => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                Bool(self.case.shift)
            }
            [Slice, Lo, Mid] if matches(UNSTABLE, "insertion$mono$") => {
                receiver(&args[0], "s", Pass::Inout);
                self.events.push(Event::Insert);
                Unit
            }
            [Slice, Length, Word(INITIAL_RUN), First] if matches(STABLE, "merge_1runs$mono$") => {
                receiver(&args[0], "s", Pass::Inout);
                self.events.push(Event::StartMergeRuns);
                Unit
            }
            [Slice, Slice, Lo, Mid, Hi] if matches(STABLE, "merge$mono$") => {
                receiver(&args[0], "src", Pass::In);
                receiver(&args[1], "dst", Pass::Inout);
                self.events.push(Event::Merge);
                Unit
            }
            [Slice, ScratchView, Length, Width] if matches(STABLE, "pass$mono$") => {
                assert_eq!((args[0].pass, args[1].pass), (Pass::In, Pass::Inout));
                self.events.push(Event::PassToScratch);
                Unit
            }
            [ScratchView, Slice, Length, Width] if matches(STABLE, "pass$mono$") => {
                assert_eq!((args[0].pass, args[1].pass), (Pass::In, Pass::Inout));
                self.events.push(Event::PassToSlice);
                Unit
            }
            _ => panic!("unexpected scheduler call {name} on {inputs:?}"),
        }
    }

    fn back_edge(&self) {
        assert!(self.case.loop_live);
        match self.function {
            Function::Entry => {
                assert_eq!(self.slots[self.symbol("_lo")], Mid);
                assert_eq!(self.events, [Event::Insert]);
            }
            Function::Pass => {
                assert_eq!(self.slots[self.symbol("_lo")], Hi);
                assert_eq!(self.events, [Event::Merge]);
            }
            Function::MergeRuns => {
                assert_eq!(self.slots[self.symbol("_width")], Doubled);
                assert_eq!(
                    self.slots[self.symbol("_in_scratch")],
                    Bool(!self.case.in_scratch)
                );
                let step = if self.case.in_scratch {
                    Event::PassToSlice
                } else {
                    Event::PassToScratch
                };
                assert_eq!(self.events, [step]);
            }
            Function::Insertion => {
                assert!(self.inner.is_some());
                assert!(!self.case.hole_has_predecessor || !self.case.shift);
                assert_eq!(self.slots[self.symbol("_i")], NextIndex);
                assert_eq!(self.slots[self.symbol("_j")], Hole);
                assert_eq!(self.events, [Event::FillHole]);
            }
        }
    }

    fn shift_edge(&self) {
        assert!(self.case.loop_live && self.case.hole_has_predecessor && self.case.shift);
        assert_eq!(self.slots[self.symbol("_i")], Index);
        assert_eq!(self.slots[self.symbol("_j")], Predecessor);
        assert_eq!(self.events, [Event::Shift]);
    }

    fn exit(&self) {
        if self.case.trivial && matches!(self.function, Function::Entry) {
            assert!(self.header.is_none());
            assert!(self.events.is_empty());
            return;
        }
        assert!(self.header.is_some() && !self.case.loop_live);
        match self.function {
            Function::Entry if !self.case.small => assert_eq!(self.events, [Event::StartMergeRuns]),
            Function::MergeRuns if self.case.in_scratch => {
                assert_eq!(self.events, [Event::CopyBack])
            }
            _ => assert!(self.events.is_empty()),
        }
    }
}

fn replay(f: &FunctionIr, instance: &str, function: Function, case: Case) {
    assert_eq!(f.effects, Effects::default());
    assert!(f.external_captures.is_empty());
    let params: &[(&str, Pass, V)] = match function {
        Function::Entry => &[("s", Pass::Inout, Slice)],
        Function::Pass => &[
            ("src", Pass::In, Slice),
            ("dst", Pass::Inout, Slice),
            ("n", Pass::In, Length),
            ("width", Pass::In, Width),
        ],
        Function::MergeRuns => &[
            ("s", Pass::Inout, Slice),
            ("n", Pass::In, Length),
            ("run", Pass::In, Run),
            ("first", Pass::In, First),
        ],
        Function::Insertion => &[
            ("s", Pass::Inout, Slice),
            ("lo", Pass::In, Lo),
            ("hi", Pass::In, Hi),
        ],
    };
    assert_eq!(params.len(), f.params.len());
    for ((name, pass, _), p) in params.iter().zip(&f.params) {
        assert_eq!((*name, *pass), (p.name.as_str(), p.pass));
    }
    let mut s = State {
        f,
        instance,
        function,
        case,
        slots: params.iter().map(|(n, _, v)| (*n, *v)).collect(),
        values: BTreeMap::new(),
        events: vec![],
        header: None,
        inner: None,
    };
    let mut pc = 0;
    let mut seen = BTreeSet::new();
    loop {
        if s.header == Some(pc) {
            s.back_edge();
            return;
        }
        if s.inner == Some(pc) {
            s.shift_edge();
            return;
        }
        assert!(seen.insert(pc), "unexpected scheduler loop");
        let b = &f.blocks[pc];
        for ins in &b.instructions {
            assert!(!ins.fallible);
            let v = match &ins.op {
                Op::Loop => {
                    assert!(matches!(b.instructions[0].op, Op::Loop));
                    s.initial(pc);
                    Unit
                }
                Op::Unit => Unit,
                Op::Constant(Literal::Int(n)) => Word(*n),
                Op::Constant(Literal::Bool(b)) => Bool(*b),
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => s.slots[root.as_str()],
                Op::Bind { pattern, value } => {
                    match (&pattern.kind, s.values[value]) {
                        (PatternKind::Bind(slot), value) => {
                            assert!(s.slots.insert(slot, value).is_none())
                        }
                        (PatternKind::Wild, _) => (),
                        (_, SomeFirst) => assert!(
                            s.slots
                                .insert(some_payload(pattern).unwrap(), First)
                                .is_none()
                        ),
                        (_, SomeItem) => {
                            assert!(
                                s.slots
                                    .insert(some_payload(pattern).unwrap(), Item)
                                    .is_none()
                            )
                        }
                        _ => panic!("unexpected scheduler bind"),
                    }
                    Unit
                }
                Op::Write { place, op, value } if op == "=" => {
                    assert!(s.slots.contains_key(place.as_str()));
                    assert!(matches!(
                        s.slots[place.as_str()],
                        Lo | Width | Bool(_) | Index | Hole
                    ));
                    s.slots.insert(place, s.values[value]);
                    Unit
                }
                Op::Binary(op, a, b) => match (op.as_str(), s.values[a], s.values[b]) {
                    ("<", Length, Word(2)) => Bool(case.trivial),
                    ("<", Lo, Length) if matches!(function, Function::Entry | Function::Pass) => {
                        Bool(case.loop_live)
                    }
                    ("<", Width, Length) if matches!(function, Function::MergeRuns) => {
                        Bool(case.loop_live)
                    }
                    ("<=", Length, Word(INITIAL_RUN)) => Bool(case.small),
                    ("wrapping_add", Lo, Word(1)) if matches!(function, Function::Insertion) => {
                        InitialIndex
                    }
                    ("wrapping_add", Index, Word(1)) => NextIndex,
                    ("<", Index, Hi) => Bool(case.loop_live),
                    ("<", Lo, Hole) => Bool(case.hole_has_predecessor),
                    ("wrapping_sub", Hole, Word(1)) if case.hole_has_predecessor => Predecessor,
                    other => panic!("unexpected scheduler comparison {other:?}"),
                },
                Op::Unary(op, a) if op == "!" => match s.values[a] {
                    Bool(b) => Bool(!b),
                    _ => panic!("unexpected scheduler negation"),
                },
                Op::Seq { op, args } => {
                    let inputs: Vec<_> = args.iter().map(|a| s.values[&a.value]).collect();
                    s.sequence(op, args, &inputs)
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    let inputs: Vec<_> = args.iter().map(|a| s.values[&a.value]).collect();
                    s.call(callee, args, &inputs)
                }
                Op::Exit { value, owner } if owner == &f.name && s.values[value] == Unit => {
                    assert!(matches!(b.terminator, Terminator::Unreachable));
                    s.exit();
                    return;
                }
                op => panic!("unexpected scheduler instruction {op:?}"),
            };
            s.values.insert(ins.dest, v);
        }
        pc = match &b.terminator {
            Terminator::Return(v) if s.values[v] == Unit => {
                s.exit();
                return;
            }
            Terminator::Branch { condition, yes, no } => match s.values[condition] {
                Bool(true) => *yes,
                Bool(false) => *no,
                _ => panic!("unknown scheduler branch"),
            },
            Terminator::Jump { block, args } => {
                let ps = &f.blocks[*block].params;
                assert_eq!(ps.len(), args.len());
                let sent: Vec<_> = args.iter().map(|a| s.values[a]).collect();
                s.values.extend(ps.iter().copied().zip(sent));
                *block
            }
            Terminator::Match { value, arms } => {
                assert!(matches!(s.values[value], SomeFirst | SomeItem));
                let (pat, dest) = arms.first().unwrap();
                assert!(some_payload(pat).is_some() || matches!(pat.kind, PatternKind::Wild));
                *dest
            }
            t => panic!("unexpected scheduler terminator {t:?}"),
        };
    }
}

pub(super) fn check(program: &Program, instance: &str) {
    for (helper, function) in [
        ("stable_1sort", Function::Entry),
        ("pass", Function::Pass),
        ("merge_1runs", Function::MergeRuns),
    ] {
        let f = &program.functions[&format!("{STABLE}{helper}$mono${instance}")];
        for small in [false, true] {
            for loop_live in [false, true] {
                for in_scratch in [false, true] {
                    replay(
                        f,
                        instance,
                        function,
                        Case {
                            trivial: false,
                            small,
                            loop_live,
                            in_scratch,
                            hole_has_predecessor: false,
                            shift: false,
                        },
                    );
                }
            }
        }
        if matches!(function, Function::Entry) {
            replay(
                f,
                instance,
                function,
                Case {
                    trivial: true,
                    small: true,
                    loop_live: false,
                    in_scratch: false,
                    hole_has_predecessor: false,
                    shift: false,
                },
            );
        }
    }
    let insertion = &program.functions[&format!("{UNSTABLE}insertion$mono${instance}")];
    for loop_live in [false, true] {
        for hole_has_predecessor in [false, true] {
            for shift in [false, true] {
                replay(
                    insertion,
                    instance,
                    Function::Insertion,
                    Case {
                        trivial: false,
                        small: false,
                        in_scratch: false,
                        loop_live,
                        hole_has_predecessor,
                        shift,
                    },
                );
            }
        }
    }
}
