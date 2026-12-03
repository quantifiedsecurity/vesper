//! Facts about integer operands already present in a function.

use cranelift_codegen::ir::{
    DataFlowGraph, InstructionData as D, Opcode as O, Value, ValueDef, types,
};

/// A nonnegative word constant, through the masks and conversions of an
/// integer coercion. Each intermediate constant must itself be nonnegative.
pub fn nonnegative_word(dfg: &DataFlowGraph, mut v: Value) -> Option<i64> {
    let mut mask = -1i64;
    loop {
        let ValueDef::Result(inst, 0) = dfg.value_def(v) else {
            return None;
        };
        match dfg.insts[inst] {
            D::UnaryImm {
                opcode: O::Iconst,
                imm,
            } => {
                let word = imm.bits();
                return (word >= 0).then_some(word & mask);
            }
            D::BinaryImm64 {
                opcode: O::BandImm,
                arg,
                imm,
            } => {
                mask &= imm.bits();
                v = arg;
            }
            D::Unary {
                opcode: O::Uextend | O::Ireduce,
                arg,
            } => {
                let bits = dfg.value_type(arg).bits().min(dfg.value_type(v).bits());
                if bits < i64::BITS {
                    mask &= (1i64 << bits) - 1;
                }
                v = arg;
            }
            _ => return None,
        }
    }
}

/// The original 64-bit value of a zero-extended 128-bit operand.
pub fn unsigned_low_word(dfg: &DataFlowGraph, v: Value) -> Option<Value> {
    if dfg.value_type(v) != types::I128 {
        return None;
    }
    let ValueDef::Result(inst, 0) = dfg.value_def(v) else {
        return None;
    };
    match dfg.insts[inst] {
        D::Unary {
            opcode: O::Uextend,
            arg,
        } if dfg.value_type(arg) == types::I64 => Some(arg),
        D::Binary {
            opcode: O::Iconcat,
            args: [low, high],
        } if nonnegative_word(dfg, high) == Some(0) => Some(low),
        _ => None,
    }
}
