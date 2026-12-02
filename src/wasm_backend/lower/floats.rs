//! Binary32 values occupy the low half of a uniform Wasm word.

use super::{Emit, FloatKind, I, Scalar, Unsupported, WasmError};

pub(super) const F32_FROM_WORD: [I<'static>; 2] = [I::I32WrapI64, I::F32ReinterpretI32];
const F32_TO_WORD: [I<'static>; 2] = [I::I32ReinterpretF32, I::I64ExtendI32U];
pub(super) const F32_SIGN_MASK: i64 = 1 << (u32::BITS - 1);

pub(super) fn push_f32(code: &mut Vec<I<'static>>, value: u32) {
    code.push(I::LocalGet(value));
    code.extend(F32_FROM_WORD);
}

impl Emit<'_, '_> {
    pub(super) fn f32_binary(&mut self, op: &str, x: u32, y: u32) -> Result<u32, WasmError> {
        let result = self.local();
        if op == "%" {
            // Widening the operands and taking an exact remainder preserves the
            // binary32 remainder, including the sign of an exact zero.
            let fmod = self.l.fmod();
            for operand in [x, y] {
                push_f32(&mut self.code, operand);
                self.code.extend([I::F64PromoteF32, I::I64ReinterpretF64]);
            }
            self.code
                .extend([I::Call(fmod), I::F64ReinterpretI64, I::F32DemoteF64]);
            self.code.extend(F32_TO_WORD);
        } else {
            let (instruction, compare) = match op {
                "+" => (I::F32Add, false),
                "-" => (I::F32Sub, false),
                "*" => (I::F32Mul, false),
                "/" => (I::F32Div, false),
                "==" => (I::F32Eq, true),
                "!=" => (I::F32Ne, true),
                "<" => (I::F32Lt, true),
                "<=" => (I::F32Le, true),
                ">" => (I::F32Gt, true),
                ">=" => (I::F32Ge, true),
                _ => return Err(self.err(Unsupported::Operation, format!("f32 '{op}'"))),
            };
            push_f32(&mut self.code, x);
            push_f32(&mut self.code, y);
            self.push(instruction);
            if compare {
                self.push(I::I64ExtendI32U);
            } else {
                self.code.extend(F32_TO_WORD);
            }
        }
        self.push(I::LocalSet(result));
        Ok(result)
    }

    pub(super) fn float_conversion(
        &mut self,
        value: u32,
        from: Scalar,
        to: FloatKind,
    ) -> Result<(), WasmError> {
        match from {
            Scalar::F32 => {
                push_f32(&mut self.code, value);
                if to == FloatKind::F64 {
                    self.push(I::F64PromoteF32);
                }
            }
            Scalar::F64 => {
                self.code.extend([I::LocalGet(value), I::F64ReinterpretI64]);
                if to == FloatKind::F32 {
                    self.push(I::F32DemoteF64);
                }
            }
            scalar => {
                let kind = scalar.integer_kind().ok_or_else(|| {
                    self.err(
                        Unsupported::Operation,
                        format!("float conversion from {from:?}"),
                    )
                })?;
                let instruction = match (to, kind.signed()) {
                    (FloatKind::F32, true) => I::F32ConvertI64S,
                    (FloatKind::F32, false) => I::F32ConvertI64U,
                    (FloatKind::F64, true) => I::F64ConvertI64S,
                    (FloatKind::F64, false) => I::F64ConvertI64U,
                };
                self.code.extend([I::LocalGet(value), instruction]);
            }
        }
        match to {
            FloatKind::F32 => self.code.extend(F32_TO_WORD),
            FloatKind::F64 => self.push(I::I64ReinterpretF64),
        }
        Ok(())
    }

    pub(super) fn float_trunc_sat(&mut self, value: u32, from: Scalar, signed: bool) {
        if from == Scalar::F32 {
            push_f32(&mut self.code, value);
            self.push(if signed {
                I::I64TruncSatF32S
            } else {
                I::I64TruncSatF32U
            });
        } else {
            self.code.extend([I::LocalGet(value), I::F64ReinterpretI64]);
            self.push(if signed {
                I::I64TruncSatF64S
            } else {
                I::I64TruncSatF64U
            });
        }
    }
}
