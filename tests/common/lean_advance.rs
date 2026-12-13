//! Encode the checked Place IR for Lean. Only fixed constructors and numeric
//! operands enter the proof. Reject unknown operations and calling conventions.
use vesper::{
    ast::{Literal, Pass},
    ir::{FunctionIr, Op, Terminator},
};

const EQUAL: &str = "==";
const ADD: &str = "wrapping_add";
const SUB: &str = "wrapping_sub";

pub fn wrong_increment(function: &mut FunctionIr) {
    let mut changed = false;
    for instruction in function.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
        if let Op::Binary(op, _, _) = &mut instruction.op
            && op == ADD
        {
            assert!(!changed);
            *op = SUB.to_owned();
            changed = true;
        }
    }
    assert!(changed);
}

pub fn blocks(function: &FunctionIr) -> String {
    let [count, acc] = function.params.as_slice() else {
        panic!("expected two arguments")
    };
    assert_eq!(count.pass, Pass::In);
    assert_eq!(acc.pass, Pass::In);
    let mut blocks = Vec::new();
    for block in &function.blocks {
        let mut instructions = Vec::new();
        for i in &block.instructions {
            assert!(!i.fallible);
            let d = i.dest;
            let op = match &i.op {
                Op::Read {
                    root,
                    path,
                    projections,
                    ..
                } if path.is_empty() && projections.is_empty() => {
                    if root == &count.name {
                        format!(".counter {d}")
                    } else {
                        assert_eq!(root, &acc.name);
                        format!(".accumulator {d}")
                    }
                }
                Op::Constant(Literal::Int(value)) => {
                    let word = u64::try_from(*value).unwrap();
                    format!(".literal {d} {word}")
                }
                Op::Binary(op, l, r) => {
                    let name = match op.as_str() {
                        EQUAL => "equal",
                        ADD => "add",
                        SUB => "sub",
                        _ => panic!("unknown operation {op}"),
                    };
                    format!(".{name} {d} {l} {r}")
                }
                Op::Call {
                    callee,
                    args,
                    types,
                    capability,
                } => {
                    assert_eq!(callee, &function.name);
                    assert!(types.is_empty() && capability.is_none());
                    let [n, a] = args.as_slice() else {
                        panic!("expected two call arguments")
                    };
                    for arg in args {
                        assert_eq!(arg.pass, Pass::In);
                        assert!(arg.place.is_none());
                    }
                    format!(".recur {d} {} {}", n.value, a.value)
                }
                other => panic!("unknown instruction {other:?}"),
            };
            instructions.push(op);
        }
        let term = match &block.terminator {
            Terminator::Branch { condition, yes, no } => format!(".branch {condition} {yes} {no}"),
            Terminator::Return(id) => format!(".ret {id}"),
            Terminator::Jump { block, args } => format!(".jump {block} {args:?}"),
            other => panic!("unknown terminator {other:?}"),
        };
        blocks.push(format!(
            "⟨{:?}, [{}], {term}⟩",
            block.params,
            instructions.join(", ")
        ));
    }
    format!("[{}]", blocks.join(",\n"))
}
