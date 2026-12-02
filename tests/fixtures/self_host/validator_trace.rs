//! Check the first two c_check clauses against its unoptimized Place IR.
//! Unknown calls can return an arbitrary value or fail. Only their normal
//! returns contribute to a normal caller trace. Explore both branch edges;
//! the check therefore covers all inputs to the injected source provider.
use std::collections::BTreeMap;
use vesper::{
    ast::{Literal, Pass, PatternKind},
    ir::{FunctionIr, Op, Terminator, ValueId, lower_world},
};

#[path = "validator_steps.rs"]
mod steps;
#[path = "token_origin.rs"]
mod token_origin;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum AbstractValue {
    Param(String),
    Int(i128),
    Bool(bool),
    Data(String, Vec<(String, AbstractValue)>),
    Field(Box<AbstractValue>, String),
    Call(String, Vec<AbstractValue>),
    Binary(String, Box<AbstractValue>, Box<AbstractValue>),
}

type Call = (String, Vec<AbstractValue>);
type Facts = BTreeMap<AbstractValue, bool>;

#[derive(Clone, Debug)]
struct Trace {
    result: AbstractValue,
    calls: Vec<Call>,
    conditions: Facts,
}

#[derive(Clone, Default)]
struct Path {
    block: usize,
    visited: Vec<usize>,
    values: BTreeMap<ValueId, AbstractValue>,
    slots: BTreeMap<String, AbstractValue>,
    calls: Vec<Call>,
    conditions: Facts,
}

// Summaries are computed from callees' own IR. An empty set of returns
// means a callee cannot return normally. All other calls remain opaque.
fn normal_returns(function: &FunctionIr, summaries: &BTreeMap<&str, Vec<Trace>>) -> Vec<Trace> {
    normal_returns_under(function, summaries, Facts::new())
}

fn normal_returns_under(
    function: &FunctionIr,
    summaries: &BTreeMap<&str, Vec<Trace>>,
    conditions: Facts,
) -> Vec<Trace> {
    let slots = function
        .params
        .iter()
        .map(|p| (p.name.clone(), AbstractValue::Param(p.name.clone())))
        .collect();
    let mut paths = vec![Path {
        slots,
        conditions,
        ..Path::default()
    }];
    let mut returns = Vec::new();
    'path: while let Some(mut path) = paths.pop() {
        assert!(!path.visited.contains(&path.block), "unsupported cycle");
        path.visited.push(path.block);
        let block = &function.blocks[path.block];
        for instr in &block.instructions {
            let value = match &instr.op {
                Op::Constant(Literal::Int(n)) => AbstractValue::Int(*n),
                Op::Constant(Literal::Bool(b)) => AbstractValue::Bool(*b),
                Op::Data(tag, fields) => AbstractValue::Data(
                    tag.clone(),
                    fields
                        .iter()
                        .map(|(f, v)| (f.clone(), path.values[v].clone()))
                        .collect(),
                ),
                Op::Read {
                    root,
                    path: fields,
                    projections,
                    ..
                } if projections.is_empty() => fields
                    .iter()
                    .fold(path.slots[root].clone(), |a, field| a.field(field)),
                Op::Project(id, field) => path.values[id].clone().field(field),
                Op::Bind { pattern, value } => {
                    let PatternKind::Bind(slot) = &pattern.kind else {
                        panic!("unsupported pattern")
                    };
                    path.slots.insert(slot.clone(), path.values[value].clone());
                    AbstractValue::Data("()".into(), vec![])
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    assert!(args.iter().all(|arg| arg.pass != Pass::Inout));
                    let operands: Vec<_> =
                        args.iter().map(|a| path.values[&a.value].clone()).collect();
                    let value = match summaries.get(callee.as_str()).map(Vec::as_slice) {
                        Some([]) => continue 'path,
                        Some([trace]) if trace.calls.is_empty() && trace.conditions.is_empty() => {
                            trace.result.clone()
                        }
                        None => AbstractValue::Call(callee.clone(), operands.clone()),
                        _ => panic!("unsupported summary for {callee}"),
                    };
                    path.calls.push((callee.clone(), operands));
                    value
                }
                Op::Try(id) => {
                    let AbstractValue::Data(tag, _) = &path.values[id] else {
                        panic!("unsupported Try operand")
                    };
                    assert_eq!(tag, "Err");
                    continue 'path;
                }
                Op::Binary(op, a, b) => AbstractValue::Binary(
                    op.clone(),
                    Box::new(path.values[a].clone()),
                    Box::new(path.values[b].clone()),
                ),
                op => panic!("unsupported instruction {op:?}"),
            };
            path.values.insert(instr.dest, value);
        }
        match &block.terminator {
            Terminator::Branch { condition, yes, no } => {
                let guard = &path.values[condition];
                let known = match guard {
                    AbstractValue::Bool(b) => Some(*b),
                    other => path.conditions.get(other).copied(),
                };
                for (target, value) in [(*yes, true), (*no, false)] {
                    if known.is_none_or(|b| b == value) {
                        let mut next = path.clone();
                        next.block = target;
                        if known.is_none() {
                            next.conditions.insert(guard.clone(), value);
                        }
                        paths.push(next);
                    }
                }
            }
            Terminator::Jump { block, args } => {
                let params = &function.blocks[*block].params;
                assert_eq!(params.len(), args.len());
                let values: Vec<_> = args.iter().map(|a| path.values[a].clone()).collect();
                path.values.extend(params.iter().copied().zip(values));
                path.block = *block;
                paths.push(path);
            }
            Terminator::Return(id) => returns.push(Trace {
                result: path.values[id].clone(),
                calls: path.calls,
                conditions: path.conditions,
            }),
            term => panic!("unsupported terminator {term:?}"),
        }
    }
    returns
}

impl AbstractValue {
    fn field(self, field: &str) -> Self {
        Self::Field(Box::new(self), field.to_owned())
    }
}

#[test]
fn every_normal_checker_path_completes_the_validators_in_order() {
    super::on_stack(|| {
        let source = super::checker();
        let program = lower_world(&super::world(&source, ""));
        let mut summaries = BTreeMap::new();
        let limit = normal_returns(&program.functions["c_limit"], &summaries);
        assert!(limit.is_empty());
        summaries.insert("c_limit", limit);
        let eof = normal_returns(&program.functions["eof_kind"], &summaries);
        let [
            Trace {
                result: kind @ AbstractValue::Int(_),
                ..
            },
        ] = eof.as_slice()
        else {
            panic!("expected constant EOF kind")
        };
        let zero = AbstractValue::Int(0);
        let tok = AbstractValue::Data(
            "Tok".into(),
            vec![
                ("kind".into(), kind.clone()),
                ("start".into(), zero.clone()),
                ("end".into(), zero.clone()),
            ],
        );
        summaries.insert("eof_kind", eof);
        let expected = [
            ("c_validate_decls".to_owned(), vec![zero.clone()]),
            ("c_validate_adts".to_owned(), vec![tok.clone()]),
            ("c_functions".to_owned(), vec![tok]),
        ];
        let returns = normal_returns(&program.functions["c_check"], &summaries);
        assert!(!returns.is_empty());
        for trace in returns {
            assert_eq!(trace.result, zero);
            let validators: Vec<_> = trace
                .calls
                .into_iter()
                .filter(|(f, _)| expected.iter().any(|(v, _)| f == v))
                .collect();
            assert_eq!(validators, expected);
        }
    });
}
