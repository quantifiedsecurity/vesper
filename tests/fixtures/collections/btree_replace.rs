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
