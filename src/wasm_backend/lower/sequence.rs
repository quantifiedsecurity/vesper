//! Owned buffers in the same uniform representation as the Vesper backend.
//! An eight-byte header packs length in the low word and capacity in the high
//! word. Byte elements occupy one byte, and other values occupy one slot.

use super::{BlockType, Emit, HEAP_ALIGN, I, Lowerer, ValType, layout, mem};
use crate::{
    ast::{Mode, Pass, Type},
    ir::{Argument, ValueId},
    seq::{self, SeqOp},
    wasm_backend::{Unsupported, WasmError},
};
use std::collections::BTreeMap;

const HEADER_BYTES: i64 = layout::SLOT_BYTES_I64;
const CAPACITY_SHIFT: i64 = u32::BITS as i64;
const LENGTH_MASK: i64 = u32::MAX as i64;
const ADDRESS_SPACE_BYTES: i64 = 1 << u32::BITS;
const START_CAPACITY: i64 = 4;
const RESERVE_HELPER: &str = "$seq_reserve";

impl Lowerer<'_> {
    /// Ensure room without changing length. A buffer at the heap's top can
    /// grow in place, while any other buffer must move to a fresh allocation.
    fn sequence_reserve(&mut self) -> u32 {
        if let Some(&helper) = self.helpers.get(RESERVE_HELPER) {
            return helper;
        }
        let helper = self
            .b
            .declare(RESERVE_HELPER, &[ValType::I64; 3], &[ValType::I64]);
        self.helpers.insert(RESERVE_HELPER, helper);
        let (buffer, need, stride) = (0, 1, 2);
        let (cap, len, grown, limit, bytes, old_bytes, result) = (3, 4, 5, 6, 7, 8, 9);
        let rounded_size = |size| {
            [
                I::LocalGet(size),
                I::LocalGet(stride),
                I::I64Mul,
                I::I64Const(HEADER_BYTES + HEAP_ALIGN - 1),
                I::I64Add,
                I::I64Const(-HEAP_ALIGN),
                I::I64And,
            ]
        };
        let mut body = vec![
            I::LocalGet(buffer),
            I::I32WrapI64,
            I::I64Load(mem(0)),
            I::LocalTee(len),
            I::I64Const(CAPACITY_SHIFT),
            I::I64ShrU,
            I::LocalSet(cap),
            I::LocalGet(need),
            I::LocalGet(cap),
            I::I64LeU,
            I::If(BlockType::Empty),
            I::LocalGet(buffer),
            I::Return,
            I::End,
            I::LocalGet(len),
            I::I64Const(LENGTH_MASK),
            I::I64And,
            I::LocalSet(len),
            I::I64Const(ADDRESS_SPACE_BYTES - HEADER_BYTES),
            I::LocalGet(stride),
            I::I64DivU,
            I::LocalTee(limit),
            I::LocalGet(need),
            I::I64LtU,
            I::If(BlockType::Empty),
            I::Unreachable,
            I::End,
            I::LocalGet(cap),
            I::I64Const(1),
            I::I64Shl,
            I::LocalSet(grown),
        ];
        for (bound, outside) in [(need, I::I64LtU), (limit, I::I64GtU)] {
            body.extend([
                I::LocalGet(grown),
                I::LocalGet(bound),
                outside,
                I::If(BlockType::Empty),
                I::LocalGet(bound),
                I::LocalSet(grown),
                I::End,
            ]);
        }
        // Both supported strides admit at least START_CAPACITY elements.
        body.extend([
            I::LocalGet(grown),
            I::I64Const(START_CAPACITY),
            I::I64LtU,
            I::If(BlockType::Empty),
            I::I64Const(START_CAPACITY),
            I::LocalSet(grown),
            I::End,
        ]);
        body.extend(rounded_size(cap));
        body.push(I::LocalSet(old_bytes));
        body.extend(rounded_size(grown));
        body.extend([
            I::LocalSet(bytes),
            I::LocalGet(buffer),
            I::LocalGet(old_bytes),
            I::I64Add,
            I::GlobalGet(self.heap),
            I::I64Eq,
            I::If(BlockType::Empty),
            I::LocalGet(bytes),
            I::LocalGet(old_bytes),
            I::I64Sub,
            I::Call(self.alloc),
            I::Drop,
            I::LocalGet(buffer),
            I::LocalSet(result),
            I::Else,
            I::LocalGet(bytes),
            I::Call(self.alloc),
            I::LocalTee(result),
            I::I64Const(HEADER_BYTES),
            I::I64Add,
            I::I32WrapI64,
            I::LocalGet(buffer),
            I::I64Const(HEADER_BYTES),
            I::I64Add,
            I::I32WrapI64,
            I::LocalGet(len),
            I::LocalGet(stride),
            I::I64Mul,
            I::I32WrapI64,
            I::MemoryCopy {
                src_mem: 0,
                dst_mem: 0,
            },
            I::End,
            I::LocalGet(result),
            I::I32WrapI64,
            I::LocalGet(grown),
            I::I64Const(CAPACITY_SHIFT),
            I::I64Shl,
            I::LocalGet(len),
            I::I64Or,
            I::I64Store(mem(0)),
            I::LocalGet(result),
            I::End,
        ]);
        self.b
            .define(helper, Self::finish_fn(body, vec![ValType::I64; 7]));
        helper
    }
}

impl Emit<'_, '_> {
    pub(super) fn sequence(
        &mut self,
        op: SeqOp,
        args: &[Argument],
        result_ty: &Type,
        dest: ValueId,
    ) -> Result<(), WasmError> {
        match (op, args) {
            (SeqOp::New, []) => {
                let stride = self.copy_sequence_stride(result_ty)?;
                let cap = self.sequence_constant(0);
                self.new_sequence(cap, stride, dest);
            }
            (SeqOp::WithCapacity, [cap]) => {
                let stride = self.copy_sequence_stride(result_ty)?;
                let cap = self.value(cap.value)?;
                self.new_sequence(cap, stride, dest);
            }
            (SeqOp::Len, [receiver]) => {
                self.copy_sequence_stride(&self.vty(receiver.value))?;
                let buffer = self.value(receiver.value)?;
                let len = self.sequence_len(buffer);
                self.values.insert(dest, len);
            }
            (SeqOp::Push | SeqOp::Reserve, [receiver, arg]) => {
                let stride = self.copy_sequence_stride(&self.vty(receiver.value))?;
                let buffer = self.value(receiver.value)?;
                let len = self.sequence_len(buffer);
                let arg = self.value(arg.value)?;
                let additional = if op == SeqOp::Push {
                    self.sequence_constant(1)
                } else {
                    self.check_sequence_capacity(arg, stride);
                    arg
                };
                let need = self.local();
                self.code.extend([
                    I::LocalGet(len),
                    I::LocalGet(additional),
                    I::I64Add,
                    I::LocalSet(need),
                ]);
                let grown = self.reserve_sequence(receiver, buffer, need, stride)?;
                if op == SeqOp::Push {
                    self.sequence_address(grown, len, stride);
                    self.get(arg);
                    self.push(if stride == 1 {
                        I::I64Store8(byte_mem())
                    } else {
                        I::I64Store(mem(0))
                    });
                    // Need is length + 1 and cannot spill into the capacity.
                    self.code.extend([I::LocalGet(grown), I::I32WrapI64]);
                    self.load(grown, 0);
                    self.code
                        .extend([I::I64Const(1), I::I64Add, I::I64Store(mem(0))]);
                }
                let unit = self.sequence_constant(0);
                self.values.insert(dest, unit);
            }
            (SeqOp::TryGet, [receiver, index]) if receiver.pass != Pass::Inout => {
                let stride = self.copy_sequence_stride(&self.vty(receiver.value))?;
                let buffer = self.value(receiver.value)?;
                let len = self.sequence_len(buffer);
                let index = self.value(index.value)?;
                let dest = self.dest(dest);
                let some = option_variant(self, result_ty, "Option::Some")?;
                let none = option_variant(self, result_ty, "Option::None")?;
                self.code.extend([
                    I::LocalGet(index),
                    I::LocalGet(len),
                    I::I64LtU,
                    I::If(BlockType::Empty),
                ]);
                self.sequence_address(buffer, index, stride);
                let value = self.local();
                self.push(if stride == 1 {
                    I::I64Load8U(byte_mem())
                } else {
                    I::I64Load(mem(0))
                });
                self.push(I::LocalSet(value));
                self.sequence_option(dest, some, Some(value));
                self.push(I::Else);
                self.sequence_option(dest, none, None);
                self.push(I::End);
            }
            _ => {
                return Err(self.err(
                    Unsupported::Operation,
                    "IR operation unknown to the Wasm backend",
                ));
            }
        }
        Ok(())
    }

    fn copy_sequence_stride(&self, ty: &Type) -> Result<i64, WasmError> {
        let Some(elem) = seq::elem(ty).filter(|_| seq::is_seq_type(ty)) else {
            return Err(self.err(
                Unsupported::Operation,
                format!("owned sequence operation on {ty} requires ChunkSeq"),
            ));
        };
        if self.l.world.mode(elem, &BTreeMap::new()) != Mode::Copy {
            return Err(self.err(
                Unsupported::Operation,
                format!("owned ChunkSeq operation on {elem} requires copy elements"),
            ));
        }
        match layout::shape(self.l.world, elem)? {
            layout::Shape::Scalar(layout::Scalar::U8) => Ok(1),
            _ => Ok(layout::SLOT_BYTES_I64),
        }
    }

    fn check_sequence_capacity(&mut self, capacity: u32, stride: i64) {
        self.code.extend([
            I::LocalGet(capacity),
            I::I64Const((ADDRESS_SPACE_BYTES - HEADER_BYTES) / stride),
            I::I64GtU,
            I::If(BlockType::Empty),
            I::Unreachable,
            I::End,
        ]);
    }

    fn new_sequence(&mut self, capacity: u32, stride: i64, dest: ValueId) {
        self.check_sequence_capacity(capacity, stride);
        let buffer = self.dest(dest);
        self.code.extend([
            I::LocalGet(capacity),
            I::I64Const(stride),
            I::I64Mul,
            I::I64Const(HEADER_BYTES),
            I::I64Add,
            I::Call(self.l.alloc),
            I::LocalTee(buffer),
            I::I32WrapI64,
            I::LocalGet(capacity),
            I::I64Const(CAPACITY_SHIFT),
            I::I64Shl,
            I::I64Store(mem(0)),
        ]);
    }

    fn reserve_sequence(
        &mut self,
        receiver: &Argument,
        buffer: u32,
        need: u32,
        stride: i64,
    ) -> Result<u32, WasmError> {
        let place = receiver
            .place
            .as_ref()
            .ok_or_else(|| WasmError::Invalid("sequence growth requires a mutable place".into()))?;
        let grown = self.local();
        let helper = self.l.sequence_reserve();
        self.code.extend([
            I::LocalGet(buffer),
            I::LocalGet(need),
            I::I64Const(stride),
            I::Call(helper),
            I::LocalTee(grown),
            I::LocalGet(buffer),
            I::I64Ne,
            I::If(BlockType::Empty),
        ]);
        self.write_place(&place.root, &place.path, grown)?;
        self.push(I::End);
        Ok(grown)
    }

    fn sequence_len(&mut self, buffer: u32) -> u32 {
        let len = self.local();
        self.load(buffer, 0);
        self.code
            .extend([I::I64Const(LENGTH_MASK), I::I64And, I::LocalSet(len)]);
        len
    }

    fn sequence_address(&mut self, buffer: u32, index: u32, stride: i64) {
        self.code.extend([
            I::LocalGet(buffer),
            I::I64Const(HEADER_BYTES),
            I::I64Add,
            I::LocalGet(index),
            I::I64Const(stride),
            I::I64Mul,
            I::I64Add,
            I::I32WrapI64,
        ]);
    }

    fn sequence_constant(&mut self, value: i64) -> u32 {
        let local = self.local();
        self.code.extend([I::I64Const(value), I::LocalSet(local)]);
        local
    }

    fn sequence_option(&mut self, dest: u32, variant: i64, payload: Option<u32>) {
        let slots = 1 + u64::from(payload.is_some());
        let result = self.alloc(layout::SLOT_BYTES * slots);
        let tag = self.sequence_constant(variant);
        self.store(result, 0, tag);
        if let Some(value) = payload {
            self.store(result, layout::ENUM_PAYLOAD_OFFSET, value);
        }
        self.code.extend([I::LocalGet(result), I::LocalSet(dest)]);
    }
}

fn option_variant(emit: &Emit<'_, '_>, ty: &Type, name: &str) -> Result<i64, WasmError> {
    let (index, _, _) = layout::variant(emit.l.world, ty, name).map_err(|e| e.at(&emit.name))?;
    Ok(index as i64)
}

fn byte_mem() -> wasm_encoder::MemArg {
    wasm_encoder::MemArg { align: 0, ..mem(0) }
}
