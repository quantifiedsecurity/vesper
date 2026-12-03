//! Cutpoint at the comparison inside CacheBTree.insert. The comparison and
//! its Equal arm have no mutating operation other than replacing vals. At
//! an occupied key slot the aligned value-ID slot selects that binding.
use std::collections::BTreeMap;
use vesper::{
    ast::{Pass, PatternKind},
    ir::{Block, FunctionIr, Op, Terminator, ValueId},
    seq::SeqOp,
};

const INSERT: &str = "vesper_2std__collections__btree__CacheBTree::insert$mono$";
const AT: &str = "vesper_2std__collections__btree_1edit__at";
const NONE_ID: &str = "vesper_2std__collections__btree_1edit__none_1id";
const REPLACE: &str = "vesper_2std__collections__btree_1edit__replace_1value";
const CMP: &str = "impl$Ord.u64$cmp";
const OFFSET: &str = "wrapping_add";
const SLICE: &str = "as_slice";

#[derive(Clone, Debug, Eq, PartialEq)]
enum Term {
    Local(String),
    Field(String),
    Apply(String, Vec<Term>),
}

fn apply(op: &str, args: Vec<Term>) -> Term {
    Term::Apply(op.to_owned(), args)
}

#[derive(Default)]
struct Trace {
    values: BTreeMap<ValueId, Term>,
    locals: BTreeMap<String, Term>,
    replacements: usize,
}

impl Trace {
    fn block(&mut self, block: &Block, owner: &str) -> Option<Term> {
        for (index, inst) in block.instructions.iter().enumerate() {
            let term = match &inst.op {
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if projections.is_empty() => match path.as_slice() {
                    [] => self
                        .locals
                        .get(root)
                        .cloned()
                        .unwrap_or_else(|| Term::Local(root.clone())),
                    [field] if root == "self" => Term::Field(field.clone()),
                    _ => panic!("unexpected read"),
                },
                Op::Bind { pattern, value } => {
                    if let PatternKind::Bind(name) = &pattern.kind {
                        self.locals.insert(name.clone(), self.values[value].clone());
                    } else {
                        assert!(
                            matches!(&pattern.kind, PatternKind::Constructor {name, fields, ..}
                            if name == "Equal" && fields.is_empty())
                        );
                    }
                    continue;
                }
                Op::Seq {
                    op: SeqOp::AsSlice,
                    args,
                } => {
                    assert_eq!(args.len(), 1);
                    assert_eq!(args[0].pass, Pass::In);
                    apply(SLICE, vec![self.values[&args[0].value].clone()])
                }
                Op::Binary(op, a, b) if op == OFFSET => {
                    apply(OFFSET, vec![self.values[a].clone(), self.values[b].clone()])
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    match callee.as_str() {
                        AT | CMP | NONE_ID => assert!(args.iter().all(|arg| arg.pass == Pass::In)),
                        REPLACE => {
                            let [arena, slot, value] = args.as_slice() else {
                                panic!("replacement arity")
                            };
                            assert_eq!(
                                (arena.pass, slot.pass, value.pass),
                                (Pass::Inout, Pass::In, Pass::Sink)
                            );
                            let place = arena.place.as_ref().unwrap();
                            assert_eq!(place.root, "self");
                            assert_eq!(place.path, ["vals"]);
                            self.replacements += 1;
                        }
                        other => panic!("unmodeled call {other}"),
                    }
                    apply(
                        callee,
                        args.iter()
                            .map(|arg| self.values[&arg.value].clone())
                            .collect(),
                    )
                }
                Op::Exit {
                    value,
                    owner: target,
                } => {
                    assert_eq!(target, owner);
                    assert_eq!(index + 1, block.instructions.len());
                    assert!(matches!(block.terminator, Terminator::Unreachable));
                    return Some(self.values[value].clone());
                }
                other => panic!("unmodeled instruction {other:?}"),
            };
            self.values.insert(inst.dest, term);
        }
        None
    }
}

fn check(function: &FunctionIr) {
    let matching: Vec<_> = function
        .blocks
        .iter()
        .filter(|block| matches!(&block.terminator, Terminator::Match { .. }))
        .collect();
    let [comparison] = matching.as_slice() else {
        panic!("expected one key comparison")
    };
    let Terminator::Match { value, arms } = &comparison.terminator else {
        unreachable!()
    };
    let [(equal, target), (other, _)] = arms.as_slice() else {
        panic!("ordering arms changed")
    };
    assert!(
        matches!(&equal.kind, PatternKind::Constructor {name, fields, ..} if name == "Equal" && fields.is_empty())
    );
    assert!(matches!(other.kind, PatternKind::Wild));

    let mut trace = Trace::default();
    assert!(trace.block(comparison, &function.name).is_none());
    assert_eq!(trace.replacements, 0);
    let Term::Apply(cmp, args) = &trace.values[value] else {
        panic!("expected comparison")
    };
    let key = Term::Local(function.params[1].name.clone());
    let [Term::Apply(read, lookup), input_key] = args.as_slice() else {
        panic!("expected key read")
    };
    let [row, offset, fallback] = lookup.as_slice() else {
        panic!("key read arity")
    };
    assert_eq!(cmp, CMP);
    assert_eq!(read, AT);
    assert_eq!(input_key, &key);
    assert_eq!(fallback, &key);
    let field_slice = |s: &str| apply(SLICE, vec![Term::Field(s.into())]);
    assert_eq!(*row, field_slice("lkeys"));
    let id = apply(
        AT,
        vec![field_slice("lvids"), offset.clone(), apply(NONE_ID, vec![])],
    );
    let expected = apply(
        REPLACE,
        vec![
            Term::Field("vals".into()),
            id,
            Term::Local(function.params[2].name.clone()),
        ],
    );
    assert_eq!(
        trace.block(&function.blocks[*target], &function.name),
        Some(expected)
    );
    assert_eq!(trace.replacements, 1);
}

#[test]
fn equal_arm_replaces_and_returns_the_matching_binding() {
    let dir = super::driver(super::DRIVER);
    let ir = vesper::ir::lower(&super::load(&dir.0));
    let mut selected = false;
    for function in ir.functions.values().filter(|f| f.name.starts_with(INSERT)) {
        check(function);
        selected = true;
    }
    assert!(selected, "missing production insert");
}

// A parent row has finitely many occupancies and child slots. Its address,
// its data, the fresh row address, the root, the height and the number of
// remaining ancestors stay symbolic in every case.
mod propagation {
    use super::*;
    use vesper::ast::Literal;
    use vesper::ir::Program;

    const CAPACITY: usize = 16;
    const CHILDREN: usize = CAPACITY + 1;
    const PIVOT: usize = CAPACITY / 2;
    const METHODS: &str = "vesper_2std__collections__btree__CacheBTree::";
    const EDIT_HELPERS: &str = "vesper_2std__collections__btree_1edit__";

    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    enum Base {
        Zero,
        Node,
        Fresh,
        Depth,
        Height,
        Root,
        Next,
        Dense,
    }

    // Affine row addresses are identified modulo the u64 machine word. On
    // allocated, padded rows all in-row addresses are representable.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
    struct Index(Base, u64, u64);

    impl Index {
        fn nat(n: usize) -> Self {
            Self(Base::Zero, 0, n as u64)
        }
        fn var(b: Base) -> Self {
            Self(b, 1, 0)
        }
        fn plus(self, n: u64) -> Self {
            Self(self.0, self.1, self.2.wrapping_add(n))
        }
        fn times(self, n: u64) -> Self {
            Self(self.0, self.1.wrapping_mul(n), self.2.wrapping_mul(n))
        }
        fn slot(self, width: usize, pos: usize) -> Self {
            self.times(width as u64).plus(pos as u64)
        }
    }

    #[derive(Clone, Debug, PartialEq, Eq)]
    enum V {
        Unit,
        Tree,
        None,
        Some(Box<V>),
        Pair(Box<(V, V)>),
        Greater,
        Cursor(Index, Index),
        Settled(Index, Index),
        Index(Index),
        Bool(bool),
        Field(String),
        Atom(&'static str, usize),
    }
    impl V {
        fn index(&self) -> Index {
            match self {
                Self::Index(i) => *i,
                _ => panic!("expected an index: {self:?}"),
            }
        }
        fn n(i: usize) -> Self {
            Self::Index(Index::nat(i))
        }
    }

    fn binary(op: &str, left: &V, right: &V) -> V {
        let (a, b) = (left.index(), right.index());
        match op {
            "wrapping_add" | "wrapping_sub" | "wrapping_mul" => {
                assert_eq!(b.0, Base::Zero);
                V::Index(match op {
                    "wrapping_add" => a.plus(b.2),
                    "wrapping_sub" => a.plus(b.2.wrapping_neg()),
                    _ => a.times(b.2),
                })
            }
            // The nonempty frame starts at symbolic depth D + 1.
            "==" if a == Index::var(Base::Depth).plus(1) && b == Index::nat(0) => V::Bool(false),
            "==" if matches!(a.0, Base::Node | Base::Next)
                && b == Index(Base::Zero, 0, u64::MAX) =>
            {
                V::Bool(false)
            }
            "!=" if a == Index::var(Base::Next) && b == Index(Base::Zero, 0, u64::MAX) => {
                V::Bool(true)
            }
            "==" | "!=" | ">" | "<" | "<=" | ">=" => {
                assert_eq!((a.0, b.0), (Base::Zero, Base::Zero));
                V::Bool(match op {
                    "==" => a.2 == b.2,
                    "!=" => a.2 != b.2,
                    "<=" => a.2 <= b.2,
                    ">" => a.2 > b.2,
                    "<" => a.2 < b.2,
                    _ => a.2 >= b.2,
                })
            }
            _ => panic!("unexpected arithmetic {op}"),
        }
    }

    #[derive(Clone, Debug, Default, PartialEq, Eq)]
    struct Memory {
        cells: BTreeMap<(String, Index), V>,
        sizes: BTreeMap<String, Index>,
        scalars: BTreeMap<String, V>,
        lookup: Option<usize>,
        promotion: Option<(V, V)>,
    }
    impl Memory {
        fn put(&mut self, field: &str, index: Index, value: V) {
            self.cells.insert((field.into(), index), value);
        }
        fn get(&self, field: &str, index: Index) -> &V {
            &self.cells[&(field.into(), index)]
        }
        fn seq(&mut self, op: &SeqOp, args: &[V]) -> V {
            let [V::Field(field), rest @ ..] = args else {
                panic!("bad sequence receiver")
            };
            match (op, rest) {
                (SeqOp::AsSlice, []) => V::Field(field.clone()),
                (SeqOp::Len, []) => V::Index(self.sizes[field]),
                (SeqOp::TryGet, [i]) => V::Some(Box::new(self.get(field, i.index()).clone())),
                (SeqOp::Clear, []) if matches!(field.as_str(), "split_keys" | "split_kids") => {
                    self.cells.retain(|(name, _), _| name != field);
                    self.sizes.insert(field.clone(), Index::nat(0));
                    V::Unit
                }
                (SeqOp::Push, [value]) => {
                    let i = self.sizes[field];
                    assert!(
                        self.cells
                            .insert((field.clone(), i), value.clone())
                            .is_none()
                    );
                    self.sizes.insert(field.clone(), i.plus(1));
                    V::Unit
                }
                (SeqOp::TrySet, [i, v]) => {
                    *self
                        .cells
                        .get_mut(&(field.clone(), i.index()))
                        .expect("write outside allocated row") = v.clone();
                    V::Bool(true)
                }
                _ => panic!("unexpected sequence operation {op:?}"),
            }
        }
    }

    enum Outcome {
        Return(V),
        Continue(Vec<V>),
    }

    fn run(ir: &Program, mem: &mut Memory, f: &FunctionIr, args: &[V], outer: bool) -> Outcome {
        execute(ir, mem, f, args, outer, None)
    }

    fn execute(
        ir: &Program,
        mem: &mut Memory,
        f: &FunctionIr,
        call_inputs: &[V],
        outer: bool,
        leaf_entry: Option<(usize, String)>,
    ) -> Outcome {
        let mut locals: BTreeMap<_, _> = f
            .params
            .iter()
            .map(|p| p.name.clone())
            .zip(call_inputs.iter().cloned())
            .collect();
        let mut values = BTreeMap::<ValueId, V>::new();
        let mut block = 0;
        if let Some((pc, node)) = leaf_entry {
            block = pc;
            locals.insert(node, V::Index(Index::var(Base::Node)));
        }
        let mut header = None;
        let mut carry_vars = Vec::new();
        // Detect non-progress without limiting the path height. Each call
        // replays at most one frame and at most seventeen row entries.
        let mut seen = std::collections::BTreeSet::new();
        loop {
            let b = &f.blocks[block];
            if outer && header == Some(block) {
                return Outcome::Continue(
                    carry_vars
                        .iter()
                        .map(|name: &String| locals[name].clone())
                        .collect(),
                );
            }
            assert!(
                seen.insert((block, format!("{locals:?}"))),
                "non-progressing loop"
            );
            for inst in &b.instructions {
                let result = match &inst.op {
                    Op::Unit | Op::Loop => {
                        if outer && matches!(inst.op, Op::Loop) && header.is_none() {
                            header = Some(block);
                        }
                        V::Unit
                    }
                    Op::Constant(Literal::Int(i)) => {
                        V::Index(Index(Base::Zero, 0, u64::try_from(*i).unwrap()))
                    }
                    Op::Read {
                        root,
                        path,
                        projections,
                        ..
                    } if projections.is_empty() => match path.as_slice() {
                        [] => locals[root].clone(),
                        [field] if root == "self" => mem
                            .scalars
                            .get(field)
                            .cloned()
                            .unwrap_or_else(|| V::Field(field.clone())),
                        [field] if matches!(locals[root], V::Cursor(..)) => {
                            let V::Cursor(leaf, pos) = locals[root] else {
                                unreachable!()
                            };
                            V::Index(match field.as_str() {
                                "leaf" => leaf,
                                "pos" => pos,
                                _ => panic!("unknown cursor field"),
                            })
                        }
                        _ => panic!("unexpected read"),
                    },
                    Op::Bind { pattern, .. } if matches!(pattern.kind, PatternKind::Wild) => {
                        V::Unit
                    }
                    Op::Bind { pattern, value } => {
                        if let PatternKind::Constructor { name, fields, .. } = &pattern.kind {
                            let V::Some(inner) = &values[value] else {
                                panic!("expected occupied slot")
                            };
                            assert_eq!(name, "Option::Some");
                            let [(field, pat)] = fields.as_slice() else {
                                panic!("bad option binding")
                            };
                            assert_eq!(field, "0");
                            let PatternKind::Bind(local) = &pat.kind else {
                                panic!("expected key binder")
                            };
                            locals.insert(local.clone(), *inner.clone());
                            continue;
                        }
                        let PatternKind::Bind(name) = &pattern.kind else {
                            panic!("unexpected binding")
                        };
                        locals.insert(name.clone(), values[value].clone());
                        if outer && header.is_none() {
                            carry_vars.push(name.clone());
                        }
                        V::Unit
                    }
                    Op::Write { place, op, value } if op == "=" => {
                        if let Some(field) = place.strip_prefix("self.") {
                            *mem.scalars.get_mut(field).unwrap() = values[value].clone();
                        } else {
                            *locals.get_mut(place).unwrap() = values[value].clone();
                        }
                        V::Unit
                    }
                    Op::Binary(op, a, b) => binary(op, &values[a], &values[b]),
                    Op::Tuple(items) => {
                        let [a, b] = items.as_slice() else {
                            panic!("expected key/slot pair")
                        };
                        V::Pair(Box::new((values[a].clone(), values[b].clone())))
                    }
                    Op::Data(name, fields) if name == "Option::Some" => {
                        let [(field, v)] = fields.as_slice() else {
                            panic!("bad option")
                        };
                        assert_eq!(field, "0");
                        V::Some(Box::new(values[v].clone()))
                    }
                    Op::Data(name, fields) if name == "Option::None" && fields.is_empty() => {
                        V::None
                    }
                    Op::Data(name, fields)
                        if name == "vesper_2std__collections__btree__BTreeCursor" =>
                    {
                        let fields: BTreeMap<_, _> = fields
                            .iter()
                            .map(|(n, v)| (n.as_str(), values[v].index()))
                            .collect();
                        assert_eq!(fields.len(), 2);
                        V::Cursor(fields["leaf"], fields["pos"])
                    }
                    Op::Exit { value, owner } if owner == &f.name => {
                        return Outcome::Return(values[value].clone());
                    }
                    Op::Seq { op, args } => {
                        let recv = &args[0];
                        let mutates = matches!(op, SeqOp::Clear | SeqOp::Push | SeqOp::TrySet);
                        assert_eq!(recv.pass, if mutates { Pass::Inout } else { Pass::In });
                        let place = recv.place.as_ref().unwrap();
                        let target = match place.path.as_slice() {
                            [field] if place.root == "self" => V::Field(field.clone()),
                            [] => locals[&place.root].clone(),
                            _ => panic!("sequence projection changed"),
                        };
                        assert_eq!(values[&recv.value], target);
                        mem.seq(
                            op,
                            &args
                                .iter()
                                .map(|a| values[&a.value].clone())
                                .collect::<Vec<_>>(),
                        )
                    }
                    Op::Call {
                        callee,
                        args,
                        capability: None,
                        ..
                    } => {
                        if let Some(target) = ir.functions.get(callee) {
                            assert_eq!(args.len(), target.params.len());
                            for (arg, param) in args.iter().zip(&target.params) {
                                assert_eq!(arg.pass, param.pass);
                                assert!(!param.projection_passes.contains(&Pass::Inout));
                            }
                        }
                        let argv: Vec<_> = args.iter().map(|a| values[&a.value].clone()).collect();
                        match (callee.as_str(), argv.as_slice()) {
                            (
                                AT
                                | "vesper_2std__collections__btree__at"
                                | "vesper_2std__collections__btree_1cursor__at"
                                | NONE_ID
                                | "vesper_2std__collections__btree__none_1id"
                                | "vesper_2std__collections__btree_1cursor__none_1id",
                                _,
                            ) => {
                                assert!(args.iter().all(|arg| arg.pass == Pass::In));
                                let Outcome::Return(value) =
                                    run(ir, mem, &ir.functions[callee], &argv, false)
                                else {
                                    panic!("array read or sentinel did not return")
                                };
                                value
                            }
                            (target, [V::Tree, V::Cursor(leaf, pos)])
                                if target.starts_with(&format!("{METHODS}settle$mono$")) =>
                            {
                                V::Settled(*leaf, *pos)
                            }
                            (CMP, [V::Atom("old key", pos), V::Atom("new key", 0)]) => {
                                assert_eq!(Some(*pos), mem.lookup);
                                V::Greater
                            }
                            (target, [V::Tree, leaf, V::Atom("new key", 0)])
                                if target.starts_with(&format!("{METHODS}leaf_pos$mono$")) =>
                            {
                                assert_eq!(leaf, &V::Index(Index::var(Base::Node)));
                                V::n(mem.lookup.unwrap())
                            }
                            (target, [V::Tree, key, right])
                                if target.starts_with(&format!("{METHODS}insert_parent$mono$")) =>
                            {
                                assert_eq!(args[0].pass, Pass::Inout);
                                let place = args[0].place.as_ref().unwrap();
                                assert_eq!(place.root, "self");
                                assert!(place.path.is_empty());
                                assert!(
                                    mem.promotion
                                        .replace((key.clone(), right.clone()))
                                        .is_none()
                                );
                                V::Unit
                            }
                            (target, _) if target.starts_with(EDIT_HELPERS) => {
                                // Replay the production helper body, following the
                                // same arena through nested and recursive calls.
                                if target == f.name {
                                    let remaining = |inputs: &[V]| {
                                        let word = |name: &str| {
                                            let at = f
                                                .params
                                                .iter()
                                                .position(|p| p.name == name)
                                                .unwrap();
                                            let Index(Base::Zero, 0, n) = inputs[at].index() else {
                                                panic!("row copy needs a bounded count")
                                            };
                                            n
                                        };
                                        let count = word("count");
                                        assert!(count <= CHILDREN as u64);
                                        if target.strip_prefix(EDIT_HELPERS)
                                            == Some("append_1parent_1row")
                                        {
                                            count.checked_sub(word("i")).unwrap()
                                        } else {
                                            count
                                        }
                                    };
                                    assert!(remaining(&argv) < remaining(call_inputs));
                                }
                                for (arg, value) in args
                                    .iter()
                                    .zip(&argv)
                                    .filter(|(a, _)| a.pass == Pass::Inout)
                                {
                                    let place = arg.place.as_ref().unwrap();
                                    let receiver = match place.path.as_slice() {
                                        [field] if place.root == "self" => V::Field(field.clone()),
                                        [] => locals[&place.root].clone(),
                                        _ => panic!("unexpected arena projection"),
                                    };
                                    assert!(matches!(receiver, V::Field(_)));
                                    assert_eq!(value, &receiver);
                                }
                                let Outcome::Return(value) =
                                    run(ir, mem, &ir.functions[callee], &argv, false)
                                else {
                                    unreachable!()
                                };
                                value
                            }
                            (target, [V::Tree, ..])
                                if [
                                    "new_internal",
                                    "write_internal",
                                    "new_leaf",
                                    "leaf_next",
                                    "leaf_count",
                                    "leaf_insert_at",
                                    "kid",
                                ]
                                .iter()
                                .any(|name| {
                                    target.starts_with(&format!("{METHODS}{name}$mono$"))
                                }) =>
                            {
                                let place = args[0].place.as_ref().unwrap();
                                assert_eq!(args[0].pass, ir.functions[target].params[0].pass);
                                assert_eq!(place.root, "self");
                                assert!(place.path.is_empty());
                                let Outcome::Return(v) =
                                    run(ir, mem, &ir.functions[target], &argv, false)
                                else {
                                    unreachable!()
                                };
                                v
                            }
                            _ => panic!("unexpected call {callee}"),
                        }
                    }
                    op => panic!("unexpected instruction {op:?}"),
                };
                values.insert(inst.dest, result);
            }
            block = match &b.terminator {
                Terminator::Return(v) => return Outcome::Return(values[v].clone()),
                Terminator::Jump { block, args } => {
                    let args: Vec<_> = args.iter().map(|a| values[a].clone()).collect();
                    assert_eq!(args.len(), f.blocks[*block].params.len());
                    values.extend(f.blocks[*block].params.iter().copied().zip(args));
                    *block
                }
                Terminator::Branch { condition, yes, no } => match values[condition] {
                    V::Bool(true) => *yes,
                    V::Bool(false) => *no,
                    _ => panic!("nonboolean branch"),
                },
                Terminator::Match { value, arms } => arms
                    .iter()
                    .find_map(|(pat, block)| match &pat.kind {
                        PatternKind::Wild => Some(*block),
                        PatternKind::Constructor { name, .. }
                            if (name == "Greater" && values[value] == V::Greater)
                                || (name == "Option::Some"
                                    && matches!(values[value], V::Some(_))) =>
                        {
                            Some(*block)
                        }
                        PatternKind::Constructor { .. } => None,
                        _ => panic!("unexpected ordering arm"),
                    })
                    .unwrap(),
                other => panic!("unexpected terminator {other:?}"),
            };
        }
    }

    fn replay(ir: &Program, f: &FunctionIr, frame: Option<(usize, usize)>) {
        let mut mem = Memory::default();
        let (node, fresh, depth, height, root) = (
            Index::var(Base::Node),
            Index::var(Base::Fresh),
            Index::var(Base::Depth),
            Index::var(Base::Height),
            Index::var(Base::Root),
        );
        let (sep, child) = (
            V::Atom("incoming separator", 0),
            V::Atom("incoming child", 0),
        );
        mem.scalars.insert("root".into(), V::Index(root));
        mem.scalars.insert("height".into(), V::Index(height));
        for (field, len) in [
            (
                "path",
                if frame.is_some() {
                    depth.plus(1)
                } else {
                    Index::nat(0)
                },
            ),
            ("ikeys", fresh.times(CAPACITY as u64)),
            ("ikids", fresh.times(CHILDREN as u64)),
            ("icount", fresh),
        ] {
            mem.sizes.insert(field.into(), len);
        }
        if let Some((n, slot)) = frame {
            mem.put("path", depth, V::Index(node));
            mem.put("slots", depth, V::n(slot));
            mem.put("icount", node, V::n(n));
            for pos in 0..CAPACITY {
                mem.put("ikeys", node.slot(CAPACITY, pos), V::Atom("old key", pos));
            }
            for pos in 0..CHILDREN {
                mem.put("ikids", node.slot(CHILDREN, pos), V::Atom("old child", pos));
            }
        }
        let outcome = run(
            ir,
            &mut mem,
            f,
            &[V::Tree, sep.clone(), child.clone()],
            true,
        );
        let row = |id: Index, keys: &[V], kids: &[V]| {
            assert_eq!(mem.get("icount", id), &V::n(keys.len()));
            assert_eq!(kids.len(), keys.len() + 1);
            for (i, k) in keys.iter().enumerate() {
                assert_eq!(mem.get("ikeys", id.slot(CAPACITY, i)), k);
            }
            for (i, c) in kids.iter().enumerate() {
                assert_eq!(mem.get("ikids", id.slot(CHILDREN, i)), c);
            }
        };
        let allocated = match frame {
            None => {
                assert!(matches!(outcome, Outcome::Return(V::Unit)));
                row(fresh, &[sep], &[V::Index(root), child]);
                assert_eq!(mem.scalars["root"], V::Index(fresh));
                assert_eq!(mem.scalars["height"], V::Index(height.plus(1)));
                true
            }
            Some((n, slot)) => {
                assert_eq!(mem.scalars["root"], V::Index(root));
                assert_eq!(mem.scalars["height"], V::Index(height));
                assert_eq!(mem.get("path", depth), &V::Index(node));
                assert_eq!(mem.get("slots", depth), &V::n(slot));
                let mut keys: Vec<_> = (0..n).map(|i| V::Atom("old key", i)).collect();
                let mut kids: Vec<_> = (0..=n).map(|i| V::Atom("old child", i)).collect();
                keys.insert(slot, sep);
                kids.insert(slot + 1, child);
                if n < CAPACITY {
                    assert!(matches!(outcome, Outcome::Return(V::Unit)));
                    row(node, &keys, &kids);
                } else {
                    let Outcome::Continue(args) = outcome else {
                        panic!("full row stopped")
                    };
                    assert_eq!(
                        args,
                        [keys[PIVOT].clone(), V::Index(fresh), V::Index(depth)]
                    );
                    row(node, &keys[..PIVOT], &kids[..=PIVOT]);
                    row(fresh, &keys[PIVOT + 1..], &kids[PIVOT + 1..]);
                }
                n == CAPACITY
            }
        };
        let after = fresh.plus(u64::from(allocated));
        for (field, width) in [("icount", 1), ("ikeys", CAPACITY), ("ikids", CHILDREN)] {
            assert_eq!(mem.sizes[field], after.times(width as u64));
        }
    }

    #[test]
    fn every_parent_row_refines_propagation() {
        let dir = super::super::driver(super::super::DRIVER);
        let ir = vesper::ir::lower(&super::super::load(&dir.0));
        let mut checked = false;
        for f in ir
            .functions
            .values()
            .filter(|f| f.name.starts_with(&format!("{METHODS}insert_parent$mono$")))
        {
            replay(&ir, f, None);
            for count in 0..=CAPACITY {
                for slot in 0..=count {
                    replay(&ir, f, Some((count, slot)));
                }
            }
            checked = true;
        }
        assert!(checked);
    }

    // A sparse heap permits try_set only at an existing cell. Before the
    // call, only an arbitrary distinct old row is materialized. Disjoint
    // unmaterialized rows cannot be read or written on this path. A push
    // appends at the tracked old size, even when its element equals padding.
    fn check_allocation(ir: &Program, allocator: &FunctionIr, leaf: bool) {
        let fresh = Index::var(Base::Fresh);
        let other = Index::var(Base::Node);
        let key = V::Atom("padding key", 0);
        let missing = V::Index(Index(Base::Zero, 0, u64::MAX));
        let columns: &[(&str, usize, &V)] = if leaf {
            &[
                ("lkeys", CAPACITY, &key),
                ("lvids", CAPACITY, &missing),
                ("lcount", 1, &V::n(0)),
                ("lnext", 1, &missing),
                ("lprev", 1, &missing),
            ]
        } else {
            &[
                ("ikeys", CAPACITY, &key),
                ("ikids", CHILDREN, &missing),
                ("icount", 1, &V::n(0)),
            ]
        };
        let mut mem = Memory::default();
        for &(field, width, _) in columns {
            mem.sizes
                .insert(field.to_owned(), fresh.times(width as u64));
            for slot in 0..width {
                mem.put(field, other.slot(width, slot), V::Atom("old cell", slot));
            }
        }
        let mut expected = mem.clone();
        for &(field, width, fill) in columns {
            for slot in 0..width {
                expected.put(field, fresh.slot(width, slot), fill.clone());
            }
            expected
                .sizes
                .insert(field.to_owned(), fresh.plus(1).times(width as u64));
        }
        assert!(
            matches!(run(ir,&mut mem,allocator,&[V::Tree,key.clone()],false),
            Outcome::Return(V::Index(id)) if id == fresh)
        );
        assert_eq!(mem, expected);
    }

    #[test]
    fn fresh_arena_rows_append_exact_padding_and_preserve_existing_cells() {
        let dir = super::super::driver(super::super::DRIVER);
        let ir = vesper::ir::lower(&super::super::load(&dir.0));
        for (name, leaf) in [("new_internal", false), ("new_leaf", true)] {
            let mut checked = false;
            for f in ir
                .functions
                .values()
                .filter(|f| f.name.starts_with(&format!("{METHODS}{name}$mono$")))
            {
                check_allocation(&ir, f, leaf);
                let mut short = ir.clone();
                let allocator = if leaf {
                    "vesper_2std__collections__btree_1edit__allocate_1leaf"
                } else {
                    "vesper_2std__collections__btree_1edit__allocate_1internal"
                };
                let bound = short
                    .functions
                    .get_mut(allocator)
                    .unwrap()
                    .blocks
                    .iter_mut()
                    .flat_map(|b| &mut b.instructions)
                    .find_map(|i| match &mut i.op {
                        Op::Constant(Literal::Int(value)) if *value == CAPACITY as i128 => {
                            Some(value)
                        }
                        _ => None,
                    })
                    .expect("allocator must supply the padded key row width");
                *bound -= 1;
                assert!(std::panic::catch_unwind(|| check_allocation(&short, f, leaf)).is_err());
                checked = true;
            }
            assert!(checked, "missing production {name}");
        }
    }

    // Start immediately after descent. The only incoming local is the
    // selected node. Any attempted access to ancestor storage before the
    // insert_parent call is outside this cutpoint's memory and fails.
    fn insert_leaf(ir: &Program, f: &FunctionIr, n: usize, pos: usize, has_next: bool) {
        let entries: Vec<_>=f.blocks.iter().enumerate().filter(|(_,b)| b.instructions.iter().any(|i|
            matches!(&i.op,Op::Call{callee,..} if callee.starts_with(&format!("{METHODS}leaf_count$mono$"))))).collect();
        let [(pc, entry)] = entries.as_slice() else {
            panic!("missing unique descent exit")
        };
        let Op::Read {
            root: node_local,
            path,
            ..
        } = &entry.instructions[0].op
        else {
            panic!("missing selected leaf")
        };
        assert!(path.is_empty());
        let node = Index::var(Base::Node);
        let fresh = Index::var(Base::Fresh);
        let dense = Index::var(Base::Dense);
        let next = if has_next {
            Index::var(Base::Next)
        } else {
            Index(Base::Zero, 0, u64::MAX)
        };
        let key = V::Atom("new key", 0);
        let v = V::Atom("new value", 0);
        let prev = V::Atom("previous leaf", 0);
        let mut mem = Memory {
            lookup: Some(pos),
            ..Memory::default()
        };
        mem.scalars.insert("len".into(), V::Index(dense));
        for (field, len) in [
            ("lkeys", fresh.times(CAPACITY as u64)),
            ("lvids", fresh.times(CAPACITY as u64)),
            ("lcount", fresh),
            ("lnext", fresh),
            ("lprev", fresh),
            ("vals", dense),
            ("vkeys", dense),
        ] {
            mem.sizes.insert(field.into(), len);
        }
        mem.put("lcount", node, V::n(n));
        mem.put("lnext", node, V::Index(next));
        mem.put("lprev", node, prev.clone());
        if has_next {
            mem.put("lprev", next, V::Index(node));
        }
        for pos in 0..CAPACITY {
            mem.put("lkeys", node.slot(CAPACITY, pos), V::Atom("old key", pos));
            mem.put("lvids", node.slot(CAPACITY, pos), V::Atom("old id", pos));
        }
        let outcome = execute(
            ir,
            &mut mem,
            f,
            &[V::Tree, key.clone(), v.clone()],
            false,
            Some((*pc, node_local.clone())),
        );
        assert!(matches!(outcome, Outcome::Return(V::None)));
        assert_eq!(mem.get("vals", dense), &v);
        assert_eq!(mem.get("vkeys", dense), &key);
        assert_eq!(mem.scalars["len"], V::Index(dense.plus(1)));
        assert_eq!(mem.sizes["vals"], dense.plus(1));
        assert_eq!(mem.sizes["vkeys"], dense.plus(1));
        let mut entries: Vec<_> = (0..n)
            .map(|j| (V::Atom("old key", j), V::Atom("old id", j)))
            .collect();
        entries.insert(pos, (key, V::Index(dense)));
        let left_count = if n == CAPACITY {
            PIVOT + usize::from(pos <= PIVOT)
        } else {
            n + 1
        };
        for (i, (key, id)) in entries.iter().enumerate() {
            let (leaf, slot) = if i < left_count {
                (node, i)
            } else {
                (fresh, i - left_count)
            };
            assert_eq!(mem.get("lkeys", leaf.slot(CAPACITY, slot)), key);
            assert_eq!(mem.get("lvids", leaf.slot(CAPACITY, slot)), id);
        }
        assert_eq!(mem.get("lprev", node), &prev);
        assert_eq!(mem.get("lcount", node), &V::n(left_count));
        if n == CAPACITY {
            assert_eq!(
                mem.promotion,
                Some((entries[left_count].0.clone(), V::Index(fresh)))
            );
            assert_eq!(mem.get("lcount", fresh), &V::n(entries.len() - left_count));
            assert_eq!(mem.get("lnext", node), &V::Index(fresh));
            assert_eq!(mem.get("lprev", fresh), &V::Index(node));
            assert_eq!(mem.get("lnext", fresh), &V::Index(next));
            if has_next {
                assert_eq!(mem.get("lprev", next), &V::Index(fresh));
            }
        } else {
            assert!(mem.promotion.is_none());
            assert_eq!(mem.get("lnext", node), &V::Index(next));
            if has_next {
                assert_eq!(mem.get("lprev", next), &V::Index(node));
            }
        }
        let size = fresh.plus(u64::from(n == CAPACITY));
        for (field, width) in [
            ("lkeys", CAPACITY),
            ("lvids", CAPACITY),
            ("lcount", 1),
            ("lnext", 1),
            ("lprev", 1),
        ] {
            assert_eq!(mem.sizes[field], size.times(width as u64));
        }
    }

    #[test]
    fn leaf_split_promotes_first_right_key_and_links_the_cursor_chain() {
        let dir = super::super::driver(super::super::DRIVER);
        let ir = vesper::ir::lower(&super::super::load(&dir.0));
        let functions: Vec<_> = ir
            .functions
            .values()
            .filter(|f| f.name.starts_with(INSERT))
            .collect();
        assert!(!functions.is_empty());
        // Leave the copied keys in the right row but write their value IDs
        // back to the source. The split must detect the broken pairing.
        let mut mismatched = ir.clone();
        let copy = mismatched
            .functions
            .get_mut(&format!("{EDIT_HELPERS}copy_1leaf_1entries"))
            .unwrap();
        let mut transfers = copy
            .blocks
            .iter_mut()
            .flat_map(|b| &mut b.instructions)
            .filter_map(|inst| match &mut inst.op {
                Op::Call { callee, args, .. }
                    if callee == &format!("{EDIT_HELPERS}copy_1leaf_1range")
                        && args[0]
                            .place
                            .as_ref()
                            .is_some_and(|place| place.root == "ids") =>
                {
                    Some(args)
                }
                _ => None,
            });
        let [_, source, destination, _, _] = transfers.next().unwrap().as_mut_slice() else {
            panic!("unexpected leaf range copy signature")
        };
        *destination = source.clone();
        assert!(transfers.next().is_none());
        for f in functions {
            insert_first_leaf(&ir, f);
            assert!(
                std::panic::catch_unwind(|| insert_leaf(&mismatched, f, CAPACITY, PIVOT, true))
                    .is_err()
            );
            for n in 0..=CAPACITY {
                for pos in 0..=n {
                    for next in [false, true] {
                        insert_leaf(&ir, f, n, pos, next);
                    }
                }
            }
        }
    }

    fn insert_first_leaf(ir: &Program, f: &FunctionIr) {
        let mut mem = Memory::default();
        let none = V::Index(Index(Base::Zero, 0, u64::MAX));
        let fresh = Index::var(Base::Fresh);
        for (name, value) in [
            ("root", none.clone()),
            ("height", V::n(0)),
            ("len", V::n(0)),
        ] {
            mem.scalars.insert(name.into(), value);
        }
        for (name, width) in [
            ("lcount", 1),
            ("lnext", 1),
            ("lprev", 1),
            ("lkeys", CAPACITY),
            ("lvids", CAPACITY),
        ] {
            mem.sizes.insert(name.into(), fresh.times(width as u64));
        }
        for name in ["vals", "vkeys"] {
            mem.sizes.insert(name.into(), Index::nat(0));
        }
        let key = V::Atom("new key", 0);
        let value = V::Atom("new value", 0);
        let outcome = run(
            ir,
            &mut mem,
            f,
            &[V::Tree, key.clone(), value.clone()],
            false,
        );
        assert!(matches!(outcome, Outcome::Return(V::None)));
        assert_eq!(mem.scalars["root"], V::Index(fresh));
        assert_eq!(mem.scalars["height"], V::n(0));
        assert_eq!(mem.scalars["len"], V::n(1));
        assert_eq!(mem.get("lcount", fresh), &V::n(1));
        assert_eq!(mem.get("lkeys", fresh.slot(CAPACITY, 0)), &key);
        assert_eq!(mem.get("lvids", fresh.slot(CAPACITY, 0)), &V::n(0));
        assert_eq!(mem.get("lnext", fresh), &none);
        assert_eq!(mem.get("lprev", fresh), &none);
        assert_eq!(mem.get("vkeys", Index::nat(0)), &key);
        assert_eq!(mem.get("vals", Index::nat(0)), &value);
        for (name, width) in [
            ("lcount", 1),
            ("lnext", 1),
            ("lprev", 1),
            ("lkeys", CAPACITY),
            ("lvids", CAPACITY),
        ] {
            assert_eq!(mem.sizes[name], fresh.plus(1).times(width as u64));
        }
        for name in ["vals", "vkeys"] {
            assert_eq!(mem.sizes[name], Index::nat(1));
        }
        assert!(mem.promotion.is_none());
    }

    #[test]
    fn cursors_follow_first_children_and_visit_occupied_leaf_slots() {
        let dir = super::super::driver(super::super::DRIVER);
        let ir = vesper::ir::lower(&super::super::load(&dir.0));
        let functions: Vec<_> = ir
            .functions
            .values()
            .filter(|f| f.name.starts_with(INSERT))
            .collect();
        assert!(!functions.is_empty());
        let none = Index(Base::Zero, 0, u64::MAX);
        let node = Index::var(Base::Node);
        let next = Index::var(Base::Next);
        let depth = Index::var(Base::Depth);
        let zero = Index::nat(0);
        for f in functions {
            let suffix = f.name.strip_prefix(INSERT).unwrap();
            let method = |name| &ir.functions[&format!("{METHODS}{name}$mono${suffix}")];
            let mut mem = Memory::default();
            let end = V::Cursor(none, zero);
            mem.scalars.insert("root".into(), V::Index(none));
            let first = method("cursor_first");
            assert!(matches!(run(&ir,&mut mem,first,&[V::Tree],true),Outcome::Return(v) if v==end));
            mem.scalars.insert("root".into(), V::Index(node));
            mem.scalars.insert("height".into(), V::n(0));
            assert!(
                matches!(run(&ir,&mut mem,first,&[V::Tree],true),Outcome::Return(V::Settled(n,p)) if (n,p)==(node,zero))
            );
            mem.scalars.insert("height".into(), V::Index(depth.plus(1)));
            mem.put("ikids", node.slot(CHILDREN, 0), V::Index(next));
            assert!(
                matches!(run(&ir,&mut mem,first,&[V::Tree],true),Outcome::Continue(v) if v==[V::Index(next),V::Index(depth)])
            );
            let settle = method("settle");
            let advance = method("advance");
            let entry = method("entry_position");
            assert!(matches!(
                run(&ir, &mut mem, entry, &[V::Tree, end.clone()], false),
                Outcome::Return(V::None)
            ));
            assert!(
                matches!(run(&ir,&mut mem,advance,&[V::Tree,end.clone()],false),Outcome::Return(v) if v==end)
            );
            assert!(
                matches!(run(&ir,&mut mem,settle,&[V::Tree,end.clone()],true),Outcome::Return(v) if v==end)
            );
            for count in 0..=CAPACITY {
                mem.put("lcount", node, V::n(count));
                for pos in 0..=CAPACITY {
                    let cursor = V::Cursor(node, Index::nat(pos));
                    if pos < count {
                        let key = V::Atom("current key", pos);
                        let id = V::Atom("value ID", pos);
                        mem.put("lkeys", node.slot(CAPACITY, pos), key.clone());
                        mem.put("lvids", node.slot(CAPACITY, pos), id.clone());
                        let pair = V::Some(Box::new(V::Pair(Box::new((key, id)))));
                        assert!(
                            matches!(run(&ir,&mut mem,entry,&[V::Tree,cursor.clone()],false),Outcome::Return(v) if v==pair)
                        );
                        assert!(
                            matches!(run(&ir,&mut mem,settle,&[V::Tree,cursor.clone()],true),Outcome::Return(v) if v==cursor)
                        );
                        assert!(
                            matches!(run(&ir,&mut mem,advance,&[V::Tree,cursor],false),Outcome::Return(V::Settled(n,p)) if n==node && p==Index::nat(pos+1))
                        );
                    } else {
                        for successor in [next, none] {
                            mem.put("lnext", node, V::Index(successor));
                            assert!(
                                matches!(run(&ir,&mut mem,settle,&[V::Tree,cursor.clone()],true),Outcome::Continue(v) if v==[V::Index(successor),V::n(0)])
                            );
                        }
                    }
                }
            }
        }
    }
}
