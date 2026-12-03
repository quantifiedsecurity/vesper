//! Symbolically replay FlatTable probe and rebuild steps. The current
//! slot/entry are arbitrary at a loop header. Case splits only supply
//! occupancy, equality, or loop bounds, never a selected concrete table.
//! Dense edits and capacity selection are summarized by their extraction
//! proofs. Sequence reads and writes use their in-bounds semantics after
//! interpreting the checked control flow under FlatTable's index invariant.
use std::collections::{BTreeMap, BTreeSet};
use vesper::{
    ast::{Effects, Literal, Pass, PatternKind},
    ir::{Argument, FunctionIr, Op, Program, Terminator, ValueId},
    seq::SeqOp,
};

const MODULE: &str = "vesper_2std__collections__flat_1table__";
const METHODS: &str = "vesper_2std__collections__flat_1table__FlatTable::";
const MAX_WORD: i128 = u64::MAX as i128;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum V {
    Unit,
    Word(i128),
    Bool(bool),
    Table,
    Slots,
    Hashes,
    Keys,
    Tombs,
    Mask,
    SlotSlice,
    HashSlice,
    H,
    Key,
    Target,
    Initial,
    I,
    Plus,
    Next,
    Entry,
    Encoded,
    Cell,
    CachedHash,
    SomeKey,
    StoredKey,
    NoneId,
    LessTombs,
    Capacity,
    NewMask,
    E,
    NextEntry,
    DenseLength,
    Val,
    Vals,
    RawHash,
    FoundSlot,
    EncodedFound,
    Grown,
    Last,
    LastEncoded,
    LastHash,
    LastSlot,
    MoreTombs,
    Prior,
    Absent,
    GenericSlice,
    Fallback,
    NoKey,
}
use V::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Method {
    Find,
    Slot,
    Place,
    Rebuild,
    Insert,
    Remove,
    At,
    None,
    Position,
}

#[derive(Clone, Copy)]
enum CellKind {
    Empty,
    Tomb,
    Live,
}

#[derive(Clone, Copy)]
struct Case {
    cell: CellKind,
    query_hash: bool,
    key_equal: bool,
    target: bool,
    slots_done: bool,
    entries_done: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Event {
    ReadSlot,
    ReadHash,
    ReadKey,
    Compare,
    Clear,
    Push,
    Place,
    DecrementTombs,
    SetMask,
    ResetTombs,
    WriteSlot,
    Hash,
    Mix,
    Find,
    ReadFoundSlot,
    RebuildCapacity,
    Rebuild,
    AppendKey,
    AppendHash,
    AppendVal,
    Replace,
    MarkTombstone,
    IncrementTombs,
    ReadLastHash,
    FindLastSlot,
    RedirectSlot,
    RewriteHash,
    MoveKey,
    PopHash,
    Remove,
}

struct State<'a> {
    f: &'a FunctionIr,
    method: Method,
    case: Case,
    slots: BTreeMap<&'a str, V>,
    values: BTreeMap<ValueId, V>,
    events: Vec<Event>,
    headers: Vec<usize>,
}

fn place(arg: &Argument, path: &[&str], pass: Pass) {
    let place = arg.place.as_ref().unwrap();
    assert_eq!(place.root, "self");
    assert_eq!(place.path, path);
    assert_eq!(arg.pass, pass);
}

impl<'a> State<'a> {
    fn local(&self, suffix: &str) -> &'a str {
        let mut names = self.f.locals.keys().filter(|n| n.ends_with(suffix));
        let name = names.next().unwrap();
        assert!(names.next().is_none());
        name
    }

    fn header(&mut self, pc: usize) {
        match (self.method, self.headers.len()) {
            (Method::Rebuild, 0) => {
                assert_eq!(self.events, [Event::Clear]);
                assert_eq!(self.slots.insert(self.local("_i"), I), Some(Word(0)));
            }
            (Method::Rebuild, 1) => {
                assert!(self.case.slots_done);
                assert_eq!(self.events, [Event::SetMask, Event::ResetTombs]);
                assert_eq!(self.slots.insert(self.local("_e"), E), Some(Word(0)));
            }
            (_, 0) => {
                assert!(self.events.is_empty());
                assert_eq!(self.slots.insert(self.local("_i"), I), Some(Initial));
            }
            _ => panic!("unexpected extra loop"),
        }
        self.headers.push(pc);
        self.events.clear();
        self.values.clear();
    }

    fn continue_at(&self, pc: usize) {
        let events: &[Event] = match self.method {
            Method::Rebuild if self.headers[0] == pc => {
                assert!(!self.case.slots_done);
                assert_eq!(self.slots[self.local("_i")], Plus);
                &[Event::Push]
            }
            Method::Rebuild => {
                assert!(self.case.slots_done && !self.case.entries_done);
                assert_eq!(self.slots[self.local("_e")], NextEntry);
                &[Event::ReadHash, Event::Place]
            }
            Method::Find => {
                assert_eq!(self.slots[self.local("_i")], Next);
                assert!(!matches!(self.case.cell, CellKind::Empty));
                if matches!(self.case.cell, CellKind::Tomb) {
                    &[Event::ReadSlot]
                } else if !self.case.query_hash {
                    &[Event::ReadSlot, Event::ReadHash]
                } else {
                    assert!(!self.case.key_equal);
                    &[
                        Event::ReadSlot,
                        Event::ReadHash,
                        Event::ReadKey,
                        Event::Compare,
                    ]
                }
            }
            Method::Slot | Method::Place => {
                assert_eq!(self.slots[self.local("_i")], Next);
                assert!(!matches!(self.case.cell, CellKind::Empty));
                if self.method == Method::Slot {
                    assert!(!self.case.target);
                } else {
                    assert!(matches!(self.case.cell, CellKind::Live));
                }
                &[Event::ReadSlot]
            }
            _ => panic!("unexpected driver loop"),
        };
        assert_eq!(self.events, events);
    }

    fn result(&self, value: V) {
        use Event as Ev;
        if self.method == Method::Position {
            let mut expected = vec![Ev::Hash, Ev::Mix, Ev::Find];
            if self.case.target {
                expected.push(Ev::ReadFoundSlot);
                assert_eq!(value, Entry);
            } else {
                assert_eq!(value, NoneId);
            }
            assert_eq!(self.events, expected);
            return;
        }
        if matches!(self.method, Method::Insert | Method::Remove) {
            assert!(self.headers.is_empty());
            let mut expected = vec![Ev::Hash, Ev::Mix, Ev::Find];
            if self.method == Method::Insert {
                if self.case.target {
                    expected.extend([Ev::ReadFoundSlot, Ev::Replace]);
                    assert_eq!(value, Prior);
                } else {
                    expected.push(Ev::RebuildCapacity);
                    if self.case.slots_done {
                        expected.push(Ev::Rebuild);
                    }
                    expected.extend([Ev::AppendKey, Ev::AppendVal, Ev::AppendHash, Ev::Place]);
                    assert_eq!(value, Absent);
                }
            } else if self.case.target {
                expected.extend([Ev::ReadFoundSlot, Ev::MarkTombstone, Ev::IncrementTombs]);
                if !self.case.entries_done {
                    expected.extend([
                        Ev::ReadLastHash,
                        Ev::FindLastSlot,
                        Ev::RedirectSlot,
                        Ev::RewriteHash,
                    ]);
                }
                expected.extend([Ev::MoveKey, Ev::PopHash, Ev::Remove]);
                assert_eq!(value, Prior);
            } else {
                assert_eq!(value, Absent);
            }
            assert_eq!(self.events, expected);
            return;
        }
        if matches!(self.method, Method::At | Method::None) {
            assert!(self.headers.is_empty());
            if self.method == Method::At {
                assert_eq!(self.events, [Ev::ReadKey]);
                assert_eq!(
                    value,
                    if self.case.target {
                        StoredKey
                    } else {
                        Fallback
                    }
                );
            } else {
                assert!(self.events.is_empty());
                assert_eq!(value, Word(MAX_WORD));
            }
            return;
        }
        assert!(!self.headers.is_empty());
        let events: &[Event] = match self.method {
            Method::Find if matches!(self.case.cell, CellKind::Empty) => {
                assert_eq!(value, NoneId);
                &[Event::ReadSlot]
            }
            Method::Find => {
                assert!(
                    matches!(self.case.cell, CellKind::Live)
                        && self.case.query_hash
                        && self.case.key_equal
                );
                assert_eq!(value, I);
                &[
                    Event::ReadSlot,
                    Event::ReadHash,
                    Event::ReadKey,
                    Event::Compare,
                ]
            }
            Method::Slot => {
                assert!(self.case.target || matches!(self.case.cell, CellKind::Empty));
                assert_eq!(value, I);
                &[Event::ReadSlot]
            }
            Method::Place => {
                assert_eq!(value, Unit);
                match self.case.cell {
                    CellKind::Empty => &[Event::ReadSlot, Event::WriteSlot],
                    CellKind::Tomb => &[Event::ReadSlot, Event::DecrementTombs, Event::WriteSlot],
                    CellKind::Live => panic!("place overwrote live slot"),
                }
            }
            Method::Rebuild => {
                assert_eq!(self.headers.len(), 2);
                assert!(self.case.slots_done && self.case.entries_done);
                assert_eq!(value, Unit);
                &[]
            }
            _ => unreachable!(),
        };
        assert_eq!(self.events, events);
    }

    fn binary(&self, op: &str, a: V, b: V) -> V {
        match (op, a, b) {
            ("&", H, Mask) => Initial,
            ("wrapping_add", I, Word(1)) => Plus,
            ("&", Plus, Mask) => Next,
            ("wrapping_sub", Cell, Word(1)) if matches!(self.case.cell, CellKind::Live) => Entry,
            ("wrapping_add", E, Word(1)) if self.method == Method::Rebuild => NextEntry,
            ("wrapping_add", E, Word(1)) if self.method == Method::Place => Encoded,
            ("wrapping_sub", Tombs, Word(1)) => LessTombs,
            ("wrapping_sub", Capacity, Word(1)) => NewMask,
            ("wrapping_add", Mask, Word(1)) => Capacity,
            ("wrapping_sub", DenseLength, Word(1)) => Last,
            ("wrapping_sub", EncodedFound, Word(1)) => Entry,
            ("wrapping_add", Entry, Word(1)) => Encoded,
            ("wrapping_add", Last, Word(1)) => LastEncoded,
            ("wrapping_add", Tombs, Word(1)) => MoreTombs,
            ("!=", Grown, Word(0)) => Bool(self.case.slots_done),
            ("!=", Entry, Last) => Bool(!self.case.entries_done),
            ("!=", FoundSlot, NoneId) => Bool(self.case.target),
            ("==", FoundSlot, NoneId) => Bool(!self.case.target),
            ("==", Cell, Word(0)) => Bool(matches!(self.case.cell, CellKind::Empty)),
            ("==", Cell, NoneId) => Bool(matches!(self.case.cell, CellKind::Tomb)),
            ("!=", Cell, NoneId) => Bool(!matches!(self.case.cell, CellKind::Tomb)),
            ("==", CachedHash, H) => Bool(self.case.query_hash),
            ("==", Cell, Target) => Bool(self.case.target),
            (">=", I, Capacity) => Bool(self.case.slots_done),
            (">=", E, DenseLength) => Bool(self.case.entries_done),
            other => panic!("unexpected probe arithmetic {other:?}"),
        }
    }

    fn sequence(&mut self, op: &SeqOp, args: &[Argument], values: &[V]) -> V {
        use Event as Ev;
        match (op, values) {
            (SeqOp::AsSlice, [Slots]) => {
                place(&args[0], &["slots"], Pass::In);
                SlotSlice
            }
            (SeqOp::AsSlice, [Hashes]) => {
                place(&args[0], &["hashes"], Pass::In);
                HashSlice
            }
            (SeqOp::Len, [Keys]) => {
                place(&args[0], &["keys"], Pass::In);
                DenseLength
            }
            (SeqOp::TryGet, [Keys, Entry]) => {
                place(&args[0], &["keys"], Pass::In);
                self.events.push(Event::ReadKey);
                SomeKey
            }
            (SeqOp::TryGet, [GenericSlice, I]) => {
                assert_eq!(args[0].pass, Pass::In);
                self.events.push(Ev::ReadKey);
                if self.case.target { SomeKey } else { NoKey }
            }
            (SeqOp::TrySet, [Slots, FoundSlot, NoneId]) => {
                place(&args[0], &["slots"], Pass::Inout);
                self.events.push(Ev::MarkTombstone);
                Bool(true)
            }
            (SeqOp::TrySet, [Slots, LastSlot, Encoded]) => {
                place(&args[0], &["slots"], Pass::Inout);
                self.events.push(Ev::RedirectSlot);
                Bool(true)
            }
            (SeqOp::TrySet, [Hashes, Entry, LastHash]) => {
                place(&args[0], &["hashes"], Pass::Inout);
                self.events.push(Ev::RewriteHash);
                Bool(true)
            }
            (SeqOp::Pop, [Hashes]) => {
                place(&args[0], &["hashes"], Pass::Inout);
                self.events.push(Ev::PopHash);
                Unit
            }
            (SeqOp::TrySet, [Slots, I, Encoded]) => {
                place(&args[0], &["slots"], Pass::Inout);
                self.events.push(Event::WriteSlot);
                Bool(true)
            }
            (SeqOp::Clear, [Slots]) => {
                place(&args[0], &["slots"], Pass::Inout);
                self.events.push(Event::Clear);
                Unit
            }
            (SeqOp::Push, [Slots, Word(0)]) => {
                place(&args[0], &["slots"], Pass::Inout);
                self.events.push(Event::Push);
                Unit
            }
            (SeqOp::Push, [Keys, Key]) => {
                place(&args[0], &["keys"], Pass::Inout);
                self.events.push(Ev::AppendKey);
                Unit
            }
            (SeqOp::Push, [Hashes, H]) => {
                place(&args[0], &["hashes"], Pass::Inout);
                self.events.push(Ev::AppendHash);
                Unit
            }
            (SeqOp::Push, [Vals, Val]) => {
                place(&args[0], &["vals"], Pass::Inout);
                assert_eq!(args[1].pass, Pass::Sink);
                self.events.push(Ev::AppendVal);
                Unit
            }
            other => panic!("unexpected probe primitive {other:?}"),
        }
    }

    fn call(&mut self, callee: &str, args: &[Argument], values: &[V]) -> V {
        use Event as Ev;
        match (callee.strip_prefix(MODULE), values) {
            (Some("none_1id"), []) => NoneId,
            (Some("at"), [SlotSlice, I, Word(0)]) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Event::ReadSlot);
                Cell
            }
            (Some("at"), [HashSlice, Entry | E, Word(0)]) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Event::ReadHash);
                CachedHash
            }
            (Some("at"), [SlotSlice, FoundSlot, Word(1)]) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::ReadFoundSlot);
                EncodedFound
            }
            (Some("at"), [HashSlice, Last, Word(0)]) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::ReadLastHash);
                LastHash
            }
            (_, [Key]) if callee == "impl$Hash.u64$hash" => {
                assert_eq!(args[0].pass, Pass::In);
                self.events.push(Ev::Hash);
                RawHash
            }
            (Some("mix"), [RawHash]) => {
                assert_eq!(args[0].pass, Pass::In);
                self.events.push(Ev::Mix);
                H
            }
            (Some("FlatTable::find_slot$mono$u64.u64"), [Table, Key, H]) => {
                place(&args[0], &[], Pass::In);
                assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::Find);
                FoundSlot
            }
            (Some("FlatTable::slot_of$mono$u64.u64"), [Table, LastHash, LastEncoded]) => {
                place(&args[0], &[], Pass::In);
                assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::FindLastSlot);
                LastSlot
            }
            (Some("FlatTable::rebuild$mono$u64.u64"), [Table, Grown]) => {
                place(&args[0], &[], Pass::Inout);
                assert_eq!(args[1].pass, Pass::In);
                self.events.push(Ev::Rebuild);
                Unit
            }
            (Some("rebuild_1capacity"), [Capacity, DenseLength, Tombs]) => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::RebuildCapacity);
                Grown
            }
            (Some("replace_1binding"), [Vals, Entry, Val]) => {
                place(&args[0], &["vals"], Pass::Inout);
                assert_eq!((args[1].pass, args[2].pass), (Pass::In, Pass::Sink));
                self.events.push(Ev::Replace);
                Prior
            }
            (Some("remove_1binding"), [Vals, Entry, Last]) => {
                place(&args[0], &["vals"], Pass::Inout);
                assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::Remove);
                Prior
            }
            (Some("move_1last_1key"), [Keys, Entry, Last]) => {
                place(&args[0], &["keys"], Pass::Inout);
                assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                self.events.push(Ev::MoveKey);
                Unit
            }
            (_, [StoredKey, Key]) if callee == "impl$Eq.u64$eq" => {
                assert!(args.iter().all(|a| a.pass == Pass::In));
                self.events.push(Event::Compare);
                Bool(self.case.key_equal)
            }
            (
                Some("FlatTable::place$mono$u64.u64"),
                [Table, CachedHash, E] | [Table, H, DenseLength],
            ) => {
                place(&args[0], &[], Pass::Inout);
                assert!(args[1..].iter().all(|a| a.pass == Pass::In));
                self.events.push(Event::Place);
                Unit
            }
            other => panic!("unexpected probe call {other:?}"),
        }
    }
}

fn option_pattern(pattern: &PatternKind) -> (Option<bool>, Option<&str>) {
    match pattern {
        PatternKind::Constructor {
            name,
            fields,
            named: false,
        } => match (name.as_str(), fields.as_slice()) {
            ("Option::Some", [(field, payload)]) if field == "0" => {
                let PatternKind::Bind(slot) = &payload.kind else {
                    panic!("unexpected Option payload")
                };
                (Some(true), Some(slot))
            }
            ("Option::None", []) => (Some(false), None),
            _ => panic!("unexpected Option constructor"),
        },
        PatternKind::Wild => (None, None),
        _ => panic!("unexpected Option pattern"),
    }
}

fn replay(f: &FunctionIr, method: Method, case: Case) {
    assert_eq!(f.effects, Effects::default());
    assert!(f.external_captures.is_empty());
    let params: &[(&str, Pass, V)] = match method {
        Method::Find => &[
            ("self", Pass::In, Table),
            ("k", Pass::In, Key),
            ("h", Pass::In, H),
        ],
        Method::Slot => &[
            ("self", Pass::In, Table),
            ("h", Pass::In, H),
            ("value", Pass::In, Target),
        ],
        Method::Place => &[
            ("self", Pass::Inout, Table),
            ("h", Pass::In, H),
            ("e", Pass::In, E),
        ],
        Method::Rebuild => &[
            ("self", Pass::Inout, Table),
            ("capacity", Pass::In, Capacity),
        ],
        Method::Insert => &[
            ("self", Pass::Inout, Table),
            ("k", Pass::In, Key),
            ("v", Pass::Sink, Val),
        ],
        Method::Remove => &[("self", Pass::Inout, Table), ("k", Pass::In, Key)],
        Method::At => &[
            ("s", Pass::In, GenericSlice),
            ("i", Pass::In, I),
            ("fallback", Pass::In, Fallback),
        ],
        Method::None => &[],
        Method::Position => &[("self", Pass::In, Table), ("k", Pass::In, Key)],
    };
    assert_eq!(params.len(), f.params.len());
    for ((name, pass, _), p) in params.iter().zip(&f.params) {
        assert_eq!((*name, *pass), (p.name.as_str(), p.pass));
    }
    let mut s = State {
        f,
        method,
        case,
        slots: params.iter().map(|(n, _, v)| (*n, *v)).collect(),
        values: BTreeMap::new(),
        events: vec![],
        headers: vec![],
    };
    let mut pc = 0;
    let mut seen = BTreeSet::new();
    loop {
        if s.headers.contains(&pc) {
            s.continue_at(pc);
            return;
        }
        assert!(seen.insert(pc), "unexpected probe loop");
        let block = &f.blocks[pc];
        for ins in &block.instructions {
            assert!(!ins.fallible);
            let value = match &ins.op {
                Op::Loop => {
                    assert!(matches!(block.instructions[0].op, Op::Loop));
                    s.header(pc);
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
                } if projections.is_empty() => match path.as_slice() {
                    [] => s.slots[root.as_str()],
                    [field] if root == "self" => match field.as_str() {
                        "mask" => Mask,
                        "slots" => Slots,
                        "keys" => Keys,
                        "vals" => Vals,
                        "hashes" => Hashes,
                        "tombs" => Tombs,
                        _ => panic!("unexpected FlatTable field {field}"),
                    },
                    _ => panic!("unexpected probe read"),
                },
                Op::Bind { pattern, value } => {
                    match &pattern.kind {
                        PatternKind::Bind(slot) => {
                            assert!(s.slots.insert(slot, s.values[value]).is_none());
                        }
                        _ => {
                            assert!(matches!(s.values[value], SomeKey | NoKey));
                            let (matched, slot) = option_pattern(&pattern.kind);
                            assert!(matched.is_none_or(|b| b == (s.values[value] == SomeKey)));
                            if let Some(slot) = slot {
                                assert!(s.slots.insert(slot, StoredKey).is_none());
                            }
                        }
                    }
                    Unit
                }
                Op::Write { place, op, value } if op == "=" => {
                    let value = s.values[value];
                    match (place.as_str(), value) {
                        ("self.tombs", LessTombs) => s.events.push(Event::DecrementTombs),
                        ("self.tombs", MoreTombs) => s.events.push(Event::IncrementTombs),
                        ("self.mask", NewMask) => s.events.push(Event::SetMask),
                        ("self.tombs", Word(0)) => s.events.push(Event::ResetTombs),
                        (slot, Next | Plus | NextEntry) => {
                            assert!(s.slots.insert(slot, value).is_some());
                        }
                        other => panic!("unexpected probe write {other:?}"),
                    }
                    Unit
                }
                Op::Binary(op, a, b) => s.binary(op, s.values[a], s.values[b]),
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
                Op::Data(name, fields) if name == "Option::None" && fields.is_empty() => Absent,
                Op::Exit { value, owner } if owner == &f.name => {
                    assert!(matches!(block.terminator, Terminator::Unreachable));
                    s.result(s.values[value]);
                    return;
                }
                op => panic!("unexpected probe instruction {op:?}"),
            };
            s.values.insert(ins.dest, value);
        }
        pc = match &block.terminator {
            Terminator::Return(value) => {
                s.result(s.values[value]);
                return;
            }
            Terminator::Branch { condition, yes, no } => match s.values[condition] {
                Bool(true) => *yes,
                Bool(false) => *no,
                _ => panic!("unknown probe test"),
            },
            Terminator::Jump { block, args } => {
                let params = &f.blocks[*block].params;
                assert_eq!(params.len(), args.len());
                let values: Vec<_> = args.iter().map(|arg| s.values[arg]).collect();
                s.values.extend(params.iter().copied().zip(values));
                *block
            }
            Terminator::Match { value, arms } => {
                assert!(matches!(s.values[value], SomeKey | NoKey));
                arms.iter()
                    .find_map(|(pat, block)| {
                        option_pattern(&pat.kind)
                            .0
                            .is_none_or(|present| present == (s.values[value] == SomeKey))
                            .then_some(*block)
                    })
                    .unwrap()
            }
            other => panic!("unexpected probe terminator {other:?}"),
        };
    }
}

fn check(program: &Program) {
    const INSTANCE: &str = "$mono$u64.u64";
    for (name, method) in [
        (format!("{METHODS}find_slot{INSTANCE}"), Method::Find),
        (format!("{METHODS}slot_of{INSTANCE}"), Method::Slot),
        (format!("{METHODS}place{INSTANCE}"), Method::Place),
        (format!("{METHODS}rebuild{INSTANCE}"), Method::Rebuild),
        (format!("{METHODS}insert{INSTANCE}"), Method::Insert),
        (format!("{METHODS}remove{INSTANCE}"), Method::Remove),
        (format!("{METHODS}position{INSTANCE}"), Method::Position),
        (format!("{MODULE}at"), Method::At),
        (format!("{MODULE}none_1id"), Method::None),
    ] {
        let f = &program.functions[&name];
        for cell in [CellKind::Empty, CellKind::Tomb, CellKind::Live] {
            const BRANCH_COUNT: usize = 5;
            for bits in 0..1 << BRANCH_COUNT {
                let [query_hash, key_equal, target, slots_done, entries_done]: [bool;
                    BRANCH_COUNT] = std::array::from_fn(|i| bits & (1 << i) != 0);
                replay(
                    f,
                    method,
                    Case {
                        cell,
                        query_hash,
                        key_equal,
                        target,
                        slots_done,
                        entries_done,
                    },
                );
            }
        }
    }
}

#[test]
fn flat_table_probe_and_rebuild_steps() {
    let package = super::driver(
        "use @vesper-std/collections::flat_table::flat_table_new;\n\
         pub fn main() -> u64 {\n\
             let mut table = flat_table_new[u64, u64]();\n\
             table.insert(3, 5);\n\
             let index = table.position(3);\n\
             index ^ table.remove(3).unwrap_or(0)\n\
         }\n",
    );
    check(&vesper::ir::lower(&super::load(&package.0)));
}
