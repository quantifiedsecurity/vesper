//! Check the first two c_check clauses against its unoptimized Place IR.
//! Unknown calls can return an arbitrary value or fail. Only their normal
//! returns contribute to a normal caller trace. Explore both branch edges;
//! the check therefore covers all inputs to the injected source provider.
use std::collections::BTreeMap;
use vesper::{
    ast::{Literal, Pass, PatternKind},
    ir::{FunctionIr, Op, Terminator, ValueId, lower_world},
};

#[derive(Clone, Debug, PartialEq, Eq)]
enum AbstractValue {
    Unknown,
    Int(i128),
    Data(String, Vec<(String, AbstractValue)>),
}

type Call = (String, Vec<AbstractValue>);
type Trace = (AbstractValue, Vec<Call>);

#[derive(Clone, Default)]
struct Path {
    block: usize,
    visited: Vec<usize>,
    values: BTreeMap<ValueId, AbstractValue>,
    slots: BTreeMap<String, AbstractValue>,
    calls: Vec<Call>,
}

// Summaries are computed from callees' own IR. An empty set of returns
// means a callee cannot return normally. All other calls remain opaque.
fn normal_returns(function: &FunctionIr, summaries: &BTreeMap<&str, Vec<Trace>>) -> Vec<Trace> {
    let mut paths = vec![Path::default()];
    let mut returns = Vec::new();
    'path: while let Some(mut path) = paths.pop() {
        assert!(!path.visited.contains(&path.block), "unsupported cycle");
        path.visited.push(path.block);
        let block = &function.blocks[path.block];
        for instr in &block.instructions {
            let value = match &instr.op {
                Op::Constant(Literal::Int(n)) => AbstractValue::Int(*n),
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
                } if fields.is_empty() && projections.is_empty() => path
                    .slots
                    .get(root)
                    .cloned()
                    .unwrap_or(AbstractValue::Unknown),
                Op::Bind { pattern, value } => {
                    let PatternKind::Bind(slot) = &pattern.kind else {
                        panic!("unsupported pattern")
                    };
                    path.slots.insert(slot.clone(), path.values[value].clone());
                    AbstractValue::Unknown
                }
                Op::Call {
                    callee,
                    args,
                    capability: None,
                    ..
                } => {
                    assert!(args.iter().all(|arg| arg.pass != Pass::Inout));
                    let value = match summaries.get(callee.as_str()).map(Vec::as_slice) {
                        Some([]) => continue 'path,
                        Some([(value, calls)]) if calls.is_empty() => value.clone(),
                        None => AbstractValue::Unknown,
                        _ => panic!("unsupported summary for {callee}"),
                    };
                    path.calls.push((
                        callee.clone(),
                        args.iter().map(|a| path.values[&a.value].clone()).collect(),
                    ));
                    value
                }
                Op::Try(id) => {
                    let AbstractValue::Data(tag, _) = &path.values[id] else {
                        panic!("unsupported Try operand")
                    };
                    assert_eq!(tag, "Err");
                    continue 'path;
                }
                Op::Binary(_, _, _) => AbstractValue::Unknown,
                op => panic!("unsupported instruction {op:?}"),
            };
            path.values.insert(instr.dest, value);
        }
        match &block.terminator {
            Terminator::Branch { yes, no, .. } => {
                paths.push(Path {
                    block: *yes,
                    ..path.clone()
                });
                paths.push(Path { block: *no, ..path });
            }
            Terminator::Jump { block, args } => {
                let params = &function.blocks[*block].params;
                assert_eq!(params.len(), args.len());
                let values: Vec<_> = args.iter().map(|a| path.values[a].clone()).collect();
                path.values.extend(params.iter().copied().zip(values));
                path.block = *block;
                paths.push(path);
            }
            Terminator::Return(id) => returns.push((path.values[id].clone(), path.calls)),
            term => panic!("unsupported terminator {term:?}"),
        }
    }
    returns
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
        let [(kind @ AbstractValue::Int(_), _)] = eof.as_slice() else {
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
        for (result, calls) in returns {
            assert_eq!(result, zero);
            let validators: Vec<_> = calls
                .into_iter()
                .filter(|(f, _)| expected.iter().any(|(v, _)| f == v))
                .collect();
            assert_eq!(validators, expected);
        }
    });
}
