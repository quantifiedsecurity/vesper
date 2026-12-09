//! The words of a function `@vesper/cranelift-native` built
//! (packages/vesper-cranelift-native/src/words.ves), rebuilt as a Cranelift
//! function with the data-flow graph's own calls, so it prints with
//! Cranelift's writer and compares with the function the shim built from
//! the same calls (SH7 slice 6, #2216).
//!
//! Every entity is made in the order of its number: signatures, external
//! functions, global values, stack slots, constants, immediates and jump
//! tables first; then each value in turn (an instruction's results when
//! its first result's turn comes, a block parameter or a parameter that
//! became an alias in its own turn); then the instructions without
//! results; then the aliases; then the layout.
#![allow(dead_code)]

use vesper_cranelift_sys::codes;
use vesper_cranelift_sys::cranelift_codegen::ir::{
    self, AbiParam, ArgumentExtension, AtomicRmwOp, BlockArg, ConstantData, ExtFuncData,
    ExternalName, Function, GlobalValueData, InstBuilder, InstructionData, JumpTableData, LibCall,
    MemFlags, Opcode, Signature, SourceLoc, StackSlotData, StackSlotKind, UserExternalName,
    UserFuncName, immediates::Imm64,
};
use vesper_cranelift_sys::cranelift_codegen::isa::CallConv;

/// The replay's answers (packages/vesper-cranelift-native/src/replay.ves).
pub const REPLAYED: u64 = 0;
pub const DIVERGED: u64 = 1;
pub const REFUSED: u64 = 2;
pub const MALFORMED: u64 = 3;

const VERSION: u64 = 1;
const NONE: u64 = u32::MAX as u64;

/// `func.ves`'s value kinds.
const V_RESULT: u64 = 0;
const V_PARAM: u64 = 1;
const V_ALIAS: u64 = 2;

/// `func.ves`'s instruction shapes (`Cat`).
mod cat {
    pub const ICONST: u64 = 1;
    pub const F32CONST: u64 = 2;
    pub const F64CONST: u64 = 3;
    pub const BINARY: u64 = 4;
    pub const BINARY_IMM: u64 = 5;
    pub const UNARY: u64 = 6;
    pub const CONVERT: u64 = 7;
    pub const TERNARY: u64 = 8;
    pub const OVERFLOW: u64 = 9;
    pub const ICMP: u64 = 10;
    pub const ICMP_IMM: u64 = 11;
    pub const FCMP: u64 = 12;
    pub const LOAD: u64 = 13;
    pub const STORE: u64 = 14;
    pub const STACK_ADDR: u64 = 15;
    pub const STACK_LOAD: u64 = 16;
    pub const STACK_STORE: u64 = 17;
    pub const EXTRACTLANE: u64 = 18;
    pub const INSERTLANE: u64 = 19;
    pub const VCONST: u64 = 20;
    pub const SHUFFLE: u64 = 21;
    pub const ATOMIC_RMW: u64 = 22;
    pub const ATOMIC_LOAD: u64 = 23;
    pub const ATOMIC_STORE: u64 = 24;
    pub const ATOMIC_CAS: u64 = 25;
    pub const ISPLIT: u64 = 26;
    pub const ICONCAT: u64 = 27;
    pub const FUNC_ADDR: u64 = 28;
    pub const SYMBOL_VALUE: u64 = 29;
    pub const GLOBAL_VALUE: u64 = 30;
    pub const GET_STACK_POINTER: u64 = 31;
    pub const CALL: u64 = 32;
    pub const CALL_INDIRECT: u64 = 33;
    pub const RETURN_CALL: u64 = 34;
    pub const JUMP: u64 = 35;
    pub const BRIF: u64 = 36;
    pub const BR_TABLE: u64 = 37;
    pub const RETURN: u64 = 38;
    pub const TRAP: u64 = 39;
    pub const TRAPZ: u64 = 40;
    pub const TRAPNZ: u64 = 41;
}

/// `func.ves`'s name kinds and libcalls.
const NAME_USER: u64 = 0;
const LIBCALL_MEMSET: u64 = 1;
const LIBCALL_MEMMOVE: u64 = 2;

struct Reader<'a> {
    words: &'a [u64],
    at: usize,
}

impl Reader<'_> {
    fn next(&mut self) -> Result<u64, String> {
        let w = *self
            .words
            .get(self.at)
            .ok_or_else(|| format!("the words end at {}", self.at))?;
        self.at += 1;
        Ok(w)
    }
    fn n(&mut self) -> Result<usize, String> {
        Ok(self.next()? as usize)
    }
    fn u32(&mut self) -> Result<u32, String> {
        Ok(self.next()? as u32)
    }
}

fn call_conv(code: u64) -> Result<CallConv, String> {
    Ok(match code {
        1 => CallConv::SystemV,
        2 => CallConv::WindowsFastcall,
        3 => CallConv::AppleAarch64,
        4 => CallConv::Tail,
        5 => CallConv::Fast,
        6 => CallConv::Cold,
        _ => return Err(format!("unknown call convention {code}")),
    })
}

fn ty(code: u64) -> Result<ir::Type, String> {
    codes::ty(code as u32).ok_or_else(|| format!("unknown type {code}"))
}

fn abi(r: &mut Reader<'_>) -> Result<AbiParam, String> {
    let t = ty(r.next()?)?;
    let ext = match r.next()? {
        0 => ArgumentExtension::None,
        1 => ArgumentExtension::Uext,
        2 => ArgumentExtension::Sext,
        e => return Err(format!("unknown extension {e}")),
    };
    Ok(AbiParam::new(t).with_extension_hack(ext))
}

trait WithExtension {
    fn with_extension_hack(self, ext: ArgumentExtension) -> Self;
}
impl WithExtension for AbiParam {
    fn with_extension_hack(mut self, ext: ArgumentExtension) -> Self {
        self.extension = ext;
        self
    }
}

fn signature(r: &mut Reader<'_>) -> Result<Signature, String> {
    let mut s = Signature::new(call_conv(r.next()?)?);
    for _ in 0..r.n()? {
        s.params.push(abi(r)?);
    }
    for _ in 0..r.n()? {
        s.returns.push(abi(r)?);
    }
    Ok(s)
}

fn bytes(r: &mut Reader<'_>) -> Result<Vec<u8>, String> {
    let n = r.n()?;
    (0..n).map(|_| Ok(r.next()? as u8)).collect()
}

struct Dest {
    block: u32,
    args: Vec<u32>,
}

fn dest(r: &mut Reader<'_>) -> Result<Dest, String> {
    let block = r.u32()?;
    let n = r.n()?;
    let args = (0..n).map(|_| r.u32()).collect::<Result<_, _>>()?;
    Ok(Dest { block, args })
}

struct Inst {
    cat: u64,
    op: u64,
    ty: u64,
    imm: u64,
    offset: u64,
    flags: u64,
    ent: u64,
    srcloc: u64,
    args: Vec<u32>,
    results: Vec<u32>,
    dests: Vec<Dest>,
}

fn value(v: u32) -> ir::Value {
    ir::Value::from_u32(v)
}

fn block_args(args: &[u32]) -> Vec<BlockArg> {
    args.iter().map(|&v| BlockArg::Value(value(v))).collect()
}

fn unknown(what: &str, op: u64) -> String {
    format!("unknown {what} opcode {op}")
}

fn mem(bits: u64) -> Result<MemFlags, String> {
    codes::mem_flags(bits as u32).ok_or_else(|| format!("bad memory flags {bits:#x}"))
}

/// Sets instruction `inst` to `i` with the builder calls the shim makes.
fn place(func: &mut Function, inst: ir::Inst, i: &Inst) -> Result<(), String> {
    let a = |k: usize| -> Result<ir::Value, String> {
        i.args
            .get(k)
            .map(|&v| value(v))
            .ok_or_else(|| format!("instruction has no argument {k}"))
    };
    let offset = i.offset as i64 as i32;
    let b = func.dfg.replace(inst);
    match i.cat {
        cat::ICONST => {
            b.iconst(ty(i.ty)?, i.imm as i64);
        }
        cat::F32CONST => {
            b.f32const(ir::immediates::Ieee32::with_bits(i.imm as u32));
        }
        cat::F64CONST => {
            b.f64const(ir::immediates::Ieee64::with_bits(i.imm));
        }
        cat::BINARY => {
            let (x, y) = (a(0)?, a(1)?);
            match i.op {
                1 => b.iadd(x, y),
                2 => b.isub(x, y),
                3 => b.imul(x, y),
                4 => b.udiv(x, y),
                5 => b.sdiv(x, y),
                6 => b.urem(x, y),
                7 => b.srem(x, y),
                8 => b.umulhi(x, y),
                9 => b.smulhi(x, y),
                10 => b.band(x, y),
                11 => b.bor(x, y),
                12 => b.bxor(x, y),
                13 => b.band_not(x, y),
                14 => b.bor_not(x, y),
                15 => b.bxor_not(x, y),
                16 => b.ishl(x, y),
                17 => b.ushr(x, y),
                18 => b.sshr(x, y),
                19 => b.rotl(x, y),
                20 => b.rotr(x, y),
                21 => b.umin(x, y),
                22 => b.umax(x, y),
                23 => b.smin(x, y),
                24 => b.smax(x, y),
                25 => b.fadd(x, y),
                26 => b.fsub(x, y),
                27 => b.fmul(x, y),
                28 => b.fdiv(x, y),
                29 => b.fmin(x, y),
                30 => b.fmax(x, y),
                31 => b.fcopysign(x, y),
                32 => b.swizzle(x, y),
                33 => b.iadd_pairwise(x, y),
                34 => b.avg_round(x, y),
                35 => b.uadd_sat(x, y),
                36 => b.sadd_sat(x, y),
                37 => b.usub_sat(x, y),
                38 => b.ssub_sat(x, y),
                op => return Err(unknown("binary", op)),
            };
        }
        cat::BINARY_IMM => {
            let (x, imm) = (a(0)?, i.imm as i64);
            match i.op {
                1 => b.iadd_imm(x, imm),
                2 => b.imul_imm(x, imm),
                3 => b.udiv_imm(x, imm),
                4 => b.sdiv_imm(x, imm),
                5 => b.urem_imm(x, imm),
                6 => b.srem_imm(x, imm),
                7 => b.irsub_imm(x, imm),
                10 => b.band_imm(x, imm),
                11 => b.bor_imm(x, imm),
                12 => b.bxor_imm(x, imm),
                16 => b.ishl_imm(x, imm),
                17 => b.ushr_imm(x, imm),
                18 => b.sshr_imm(x, imm),
                19 => b.rotl_imm(x, imm),
                20 => b.rotr_imm(x, imm),
                op => return Err(unknown("binary_imm", op)),
            };
        }
        cat::UNARY => {
            let x = a(0)?;
            match i.op {
                1 => b.ineg(x),
                2 => b.bnot(x),
                3 => b.clz(x),
                4 => b.ctz(x),
                5 => b.popcnt(x),
                6 => b.bswap(x),
                7 => b.bitrev(x),
                8 => b.cls(x),
                9 => b.iabs(x),
                10 => b.fneg(x),
                11 => b.fabs(x),
                12 => b.sqrt(x),
                13 => b.ceil(x),
                14 => b.floor(x),
                15 => b.trunc(x),
                16 => b.nearest(x),
                18 => b.vany_true(x),
                19 => b.vall_true(x),
                20 => b.fvpromote_low(x),
                21 => b.fvdemote(x),
                op => return Err(unknown("unary", op)),
            };
        }
        cat::CONVERT => {
            let (t, x) = (ty(i.ty)?, a(0)?);
            match i.op {
                1 => b.uextend(t, x),
                2 => b.sextend(t, x),
                3 => b.ireduce(t, x),
                4 => b.bitcast(t, MemFlags::new(), x),
                5 => b.fpromote(t, x),
                6 => b.fdemote(t, x),
                7 => b.fcvt_to_uint(t, x),
                8 => b.fcvt_to_sint(t, x),
                9 => b.fcvt_to_uint_sat(t, x),
                10 => b.fcvt_to_sint_sat(t, x),
                11 => b.fcvt_from_uint(t, x),
                12 => b.fcvt_from_sint(t, x),
                13 => b.splat(t, x),
                14 => b.vhigh_bits(t, x),
                15 => {
                    let mut f = MemFlags::new();
                    f.set_endianness(ir::Endianness::Little);
                    b.bitcast(t, f, x)
                }
                op => return Err(unknown("convert", op)),
            };
        }
        cat::TERNARY => {
            let (x, y, z) = (a(0)?, a(1)?, a(2)?);
            match i.op {
                1 => b.select(x, y, z),
                2 => b.bitselect(x, y, z),
                3 => b.fma(x, y, z),
                4 => b.select_spectre_guard(x, y, z),
                op => return Err(unknown("ternary", op)),
            };
        }
        cat::OVERFLOW => {
            let (x, y) = (a(0)?, a(1)?);
            match i.op {
                1 => b.uadd_overflow(x, y),
                2 => b.sadd_overflow(x, y),
                3 => b.usub_overflow(x, y),
                4 => b.ssub_overflow(x, y),
                5 => b.umul_overflow(x, y),
                6 => b.smul_overflow(x, y),
                op => return Err(unknown("overflow", op)),
            };
        }
        cat::ICMP => {
            let cc = codes::intcc(i.flags as u32).ok_or("unknown IntCC")?;
            b.icmp(cc, a(0)?, a(1)?);
        }
        cat::ICMP_IMM => {
            let cc = codes::intcc(i.flags as u32).ok_or("unknown IntCC")?;
            b.icmp_imm(cc, a(0)?, i.imm as i64);
        }
        cat::FCMP => {
            let cc = codes::floatcc(i.flags as u32).ok_or("unknown FloatCC")?;
            b.fcmp(cc, a(0)?, a(1)?);
        }
        cat::LOAD => {
            let (t, f, p) = (ty(i.ty)?, mem(i.flags)?, a(0)?);
            match i.op {
                1 => b.load(t, f, p, offset),
                2 => b.uload8(t, f, p, offset),
                3 => b.sload8(t, f, p, offset),
                4 => b.uload16(t, f, p, offset),
                5 => b.sload16(t, f, p, offset),
                6 => b.uload32(f, p, offset),
                7 => b.sload32(f, p, offset),
                op => return Err(unknown("load", op)),
            };
        }
        cat::STORE => {
            let (f, x, p) = (mem(i.flags)?, a(0)?, a(1)?);
            match i.op {
                1 => b.store(f, x, p, offset),
                2 => b.istore8(f, x, p, offset),
                3 => b.istore16(f, x, p, offset),
                4 => b.istore32(f, x, p, offset),
                op => return Err(unknown("store", op)),
            };
        }
        cat::STACK_ADDR => {
            b.stack_addr(ty(i.ty)?, ir::StackSlot::from_u32(i.ent as u32), offset);
        }
        cat::STACK_LOAD => {
            b.stack_load(ty(i.ty)?, ir::StackSlot::from_u32(i.ent as u32), offset);
        }
        cat::STACK_STORE => {
            b.stack_store(a(0)?, ir::StackSlot::from_u32(i.ent as u32), offset);
        }
        cat::EXTRACTLANE => {
            b.extractlane(a(0)?, i.imm as u8);
        }
        cat::INSERTLANE => {
            b.insertlane(a(0)?, a(1)?, i.imm as u8);
        }
        cat::VCONST => {
            b.vconst(ty(i.ty)?, ir::Constant::from_u32(i.ent as u32));
        }
        cat::SHUFFLE => {
            b.shuffle(a(0)?, a(1)?, ir::Immediate::from_u32(i.ent as u32));
        }
        cat::ATOMIC_RMW => {
            let op = match i.op {
                1 => AtomicRmwOp::Add,
                2 => AtomicRmwOp::Sub,
                3 => AtomicRmwOp::And,
                4 => AtomicRmwOp::Nand,
                5 => AtomicRmwOp::Or,
                6 => AtomicRmwOp::Xor,
                7 => AtomicRmwOp::Xchg,
                8 => AtomicRmwOp::Umin,
                9 => AtomicRmwOp::Umax,
                10 => AtomicRmwOp::Smin,
                11 => AtomicRmwOp::Smax,
                op => return Err(unknown("atomic_rmw", op)),
            };
            b.atomic_rmw(ty(i.ty)?, mem(i.flags)?, op, a(0)?, a(1)?);
        }
        cat::ATOMIC_LOAD => {
            b.atomic_load(ty(i.ty)?, mem(i.flags)?, a(0)?);
        }
        cat::ATOMIC_STORE => {
            b.atomic_store(mem(i.flags)?, a(0)?, a(1)?);
        }
        cat::ATOMIC_CAS => {
            b.atomic_cas(mem(i.flags)?, a(0)?, a(1)?, a(2)?);
        }
        cat::ISPLIT => {
            b.isplit(a(0)?);
        }
        cat::ICONCAT => {
            b.iconcat(a(0)?, a(1)?);
        }
        cat::FUNC_ADDR => {
            b.func_addr(ty(i.ty)?, ir::FuncRef::from_u32(i.ent as u32));
        }
        cat::SYMBOL_VALUE => {
            b.symbol_value(ty(i.ty)?, ir::GlobalValue::from_u32(i.ent as u32));
        }
        cat::GLOBAL_VALUE => {
            b.global_value(ty(i.ty)?, ir::GlobalValue::from_u32(i.ent as u32));
        }
        cat::GET_STACK_POINTER => {
            b.get_stack_pointer(ty(i.ty)?);
        }
        cat::CALL => {
            let args: Vec<ir::Value> = i.args.iter().map(|&v| value(v)).collect();
            b.call(ir::FuncRef::from_u32(i.ent as u32), &args);
        }
        cat::CALL_INDIRECT => {
            let args: Vec<ir::Value> = i.args[1..].iter().map(|&v| value(v)).collect();
            b.call_indirect(ir::SigRef::from_u32(i.ent as u32), a(0)?, &args);
        }
        cat::RETURN_CALL => {
            let args: Vec<ir::Value> = i.args.iter().map(|&v| value(v)).collect();
            b.return_call(ir::FuncRef::from_u32(i.ent as u32), &args);
        }
        cat::JUMP => {
            let d = i.dests.first().ok_or("a jump without a destination")?;
            b.jump(ir::Block::from_u32(d.block), &block_args(&d.args));
        }
        cat::BRIF => {
            let (t, e) = (&i.dests[0], &i.dests[1]);
            b.brif(
                a(0)?,
                ir::Block::from_u32(t.block),
                &block_args(&t.args),
                ir::Block::from_u32(e.block),
                &block_args(&e.args),
            );
        }
        cat::BR_TABLE => {
            b.br_table(a(0)?, ir::JumpTable::from_u32(i.ent as u32));
        }
        cat::RETURN => {
            let args: Vec<ir::Value> = i.args.iter().map(|&v| value(v)).collect();
            b.return_(&args);
        }
        cat::TRAP => {
            b.trap(codes::trap(i.imm as u32).ok_or("unknown trap code")?);
        }
        cat::TRAPZ => {
            b.trapz(a(0)?, codes::trap(i.imm as u32).ok_or("unknown trap code")?);
        }
        cat::TRAPNZ => {
            b.trapnz(a(0)?, codes::trap(i.imm as u32).ok_or("unknown trap code")?);
        }
        c => return Err(format!("unknown instruction shape {c}")),
    }
    if i.srcloc != NONE {
        func.set_srcloc(inst, SourceLoc::new(i.srcloc as u32));
    }
    Ok(())
}

/// The function of `words` (the replay's answer after its status word).
pub fn rebuild(words: &[u64]) -> Result<Function, String> {
    let mut r = Reader { words, at: 0 };
    if r.next()? != VERSION {
        return Err("unknown function words version".into());
    }
    let (ns, index) = (r.next()?, r.next()?);
    let sig = signature(&mut r)?;
    let mut func = Function::with_name_signature(UserFuncName::default(), sig);
    if ns != NONE {
        func.name = UserFuncName::user(ns as u32, index as u32);
    }
    // The user names first, in the order the function declared them, so
    // each import's name keeps its number.
    for _ in 0..r.n()? {
        let (namespace, index) = (r.u32()?, r.u32()?);
        func.declare_imported_user_function(UserExternalName { namespace, index });
    }
    let mut sigs = Vec::new();
    for _ in 0..r.n()? {
        sigs.push(func.import_signature(signature(&mut r)?));
    }
    for _ in 0..r.n()? {
        let (kind, ns, index, s, colocated) =
            (r.next()?, r.u32()?, r.u32()?, r.n()?, r.next()? != 0);
        let name = if kind == NAME_USER {
            ExternalName::user(func.declare_imported_user_function(UserExternalName {
                namespace: ns,
                index,
            }))
        } else {
            ExternalName::LibCall(match u64::from(index) {
                LIBCALL_MEMSET => LibCall::Memset,
                LIBCALL_MEMMOVE => LibCall::Memmove,
                l => return Err(format!("unknown libcall {l}")),
            })
        };
        let signature = *sigs.get(s).ok_or("an import of an unknown signature")?;
        func.import_function(ExtFuncData {
            name,
            signature,
            colocated,
        });
    }
    for _ in 0..r.n()? {
        let (ns, index, offset, colocated, tls) = (
            r.u32()?,
            r.u32()?,
            r.next()?,
            r.next()? != 0,
            r.next()? != 0,
        );
        let name = ExternalName::user(func.declare_imported_user_function(UserExternalName {
            namespace: ns,
            index,
        }));
        func.create_global_value(GlobalValueData::Symbol {
            name,
            offset: Imm64::new(offset as i64),
            colocated,
            tls,
        });
    }
    for _ in 0..r.n()? {
        let (size, shift) = (r.u32()?, r.u32()?);
        func.create_sized_stack_slot(StackSlotData::new(
            StackSlotKind::ExplicitSlot,
            size,
            shift as u8,
        ));
    }
    for _ in 0..r.n()? {
        let data = bytes(&mut r)?;
        func.dfg.constants.insert(ConstantData::from(data));
    }
    for _ in 0..r.n()? {
        let data = bytes(&mut r)?;
        func.dfg.immediates.push(ConstantData::from(data));
    }
    // The jump tables need their blocks, so they wait for them.
    let mut tables = Vec::new();
    for _ in 0..r.n()? {
        let n = r.n()?;
        let ds = (0..n)
            .map(|_| dest(&mut r))
            .collect::<Result<Vec<_>, _>>()?;
        tables.push(ds);
    }
    let nblocks = r.n()?;
    for _ in 0..nblocks {
        func.dfg.make_block();
    }
    for ds in tables {
        let (first, rest) = ds.split_first().ok_or("an empty jump table")?;
        let def = func
            .dfg
            .block_call(ir::Block::from_u32(first.block), &block_args(&first.args));
        let calls: Vec<_> = rest
            .iter()
            .map(|d| {
                func.dfg
                    .block_call(ir::Block::from_u32(d.block), &block_args(&d.args))
            })
            .collect();
        func.create_jump_table(JumpTableData::new(def, &calls));
    }
    let nvalues = r.n()?;
    let mut vals = Vec::with_capacity(nvalues);
    for _ in 0..nvalues {
        vals.push((r.next()?, r.next()?, r.next()?, r.next()?));
    }
    let ninsts = r.n()?;
    let mut insts = Vec::with_capacity(ninsts);
    for _ in 0..ninsts {
        let (cat, op, ty_code, imm, offset, flags, ent, srcloc) = (
            r.next()?,
            r.next()?,
            r.next()?,
            r.next()?,
            r.next()?,
            r.next()?,
            r.next()?,
            r.next()?,
        );
        let na = r.n()?;
        let args = (0..na).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let nr = r.n()?;
        let results = (0..nr).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let nd = r.n()?;
        let dests = (0..nd).map(|_| dest(&mut r)).collect::<Result<_, _>>()?;
        insts.push(Inst {
            cat,
            op,
            ty: ty_code,
            imm,
            offset,
            flags,
            ent,
            srcloc,
            args,
            results,
            dests,
        });
        func.dfg.make_inst(InstructionData::NullAry {
            opcode: Opcode::Nop,
        });
    }
    let mut placed = vec![false; ninsts];
    for (v, &(kind, a, b, t)) in vals.iter().enumerate() {
        // A value made in its own turn must come next; a later result of
        // an instruction was made with its first.
        let own_turn = kind != V_RESULT || b == 0;
        if own_turn && func.dfg.num_values() != v {
            return Err(format!(
                "value {v}: {} values made before its turn",
                func.dfg.num_values()
            ));
        }
        match kind {
            V_RESULT => {
                if b == 0 {
                    let i = a as usize;
                    let inst = insts.get(i).ok_or("a result of an unknown instruction")?;
                    place(&mut func, ir::Inst::from_u32(a as u32), inst)?;
                    placed[i] = true;
                }
            }
            V_PARAM => {
                func.dfg
                    .append_block_param(ir::Block::from_u32(a as u32), ty(t)?);
            }
            V_ALIAS => {
                func.dfg
                    .append_block_param(ir::Block::from_u32(b as u32), ty(t)?);
            }
            k => return Err(format!("value {v} has unknown kind {k}")),
        }
        // An instruction makes all its results at its first one's turn.
        if func.dfg.num_values() < v + 1 {
            return Err(format!(
                "value {v}: rebuilding made {} values",
                func.dfg.num_values()
            ));
        }
    }
    for (i, inst) in insts.iter().enumerate() {
        if !placed[i] {
            place(&mut func, ir::Inst::from_u32(i as u32), inst)?;
        }
        let got: Vec<u32> = func
            .dfg
            .inst_results(ir::Inst::from_u32(i as u32))
            .iter()
            .map(|v| v.as_u32())
            .collect();
        if got != inst.results {
            return Err(format!(
                "inst{i}: results {got:?}, the words say {:?}",
                inst.results
            ));
        }
    }
    // `change_to_alias` resolves its source when it runs, and the builder
    // made each alias while its target was still a live value: apply an
    // alias before the alias it points at, so each keeps the target the
    // words name.
    let alias_depth = |mut v: usize| {
        let mut depth = 0;
        while let Some(&(V_ALIAS, a, _, _)) = vals.get(v) {
            depth += 1;
            v = a as usize;
            if depth > vals.len() {
                break;
            }
        }
        depth
    };
    let mut aliases: Vec<usize> = (0..vals.len()).filter(|&v| vals[v].0 == V_ALIAS).collect();
    aliases.sort_by_key(|&v| std::cmp::Reverse(alias_depth(v)));
    for v in aliases {
        func.dfg.remove_block_param(value(v as u32));
        func.dfg
            .change_to_alias(value(v as u32), value(vals[v].1 as u32));
    }
    let nlayout = r.n()?;
    for _ in 0..nlayout {
        let block = ir::Block::from_u32(r.u32()?);
        let cold = r.next()? != 0;
        func.layout.append_block(block);
        if cold {
            func.layout.set_cold(block);
        }
        let np = r.n()?;
        let params: Vec<u32> = (0..np).map(|_| r.u32()).collect::<Result<_, _>>()?;
        let got: Vec<u32> = func
            .dfg
            .block_params(block)
            .iter()
            .map(|v| v.as_u32())
            .collect();
        if got != params {
            return Err(format!(
                "{block}: parameters {got:?}, the words say {params:?}"
            ));
        }
        for _ in 0..r.n()? {
            func.layout.append_inst(ir::Inst::from_u32(r.u32()?), block);
        }
    }
    Ok(func)
}

/// The instruction shapes, in `func.ves`'s numbering: every `Cat`.
pub const CATS: std::ops::RangeInclusive<u64> = cat::ICONST..=cat::TRAPNZ;

/// The `(shape, op)` pairs the builder can make: each shape with its op
/// table (`codes::BINARY` and the others), or op 0 for a shape without one.
/// The tables come from the shim's code tables, not from the Vesper builder.
pub fn shape_ops() -> Vec<(u64, u64)> {
    let tables: [(u64, &[(u32, &str)]); 9] = [
        (cat::BINARY, codes::BINARY),
        (cat::BINARY_IMM, codes::BINARY_IMM),
        (cat::UNARY, codes::UNARY),
        (cat::CONVERT, codes::CONVERT),
        (cat::TERNARY, codes::TERNARY),
        (cat::OVERFLOW, codes::OVERFLOW),
        (cat::LOAD, codes::LOAD),
        (cat::STORE, codes::STORE),
        (cat::ATOMIC_RMW, codes::ATOMIC_RMW),
    ];
    let mut pairs = Vec::new();
    for c in CATS {
        match tables.iter().find(|(t, _)| *t == c) {
            Some((_, table)) => pairs.extend(table.iter().map(|(op, _)| (c, u64::from(*op)))),
            None => pairs.push((c, 0)),
        }
    }
    pairs
}

/// A function holding one instruction of shape `c` and op `op`, made with
/// the builder calls `rebuild` makes, over entities every shape can name:
/// signature 0 and function 0 (`i64 -> i64`), global value 0, stack slot 0,
/// constant 0, immediate 0 and jump table 0. Its values 0 to 3 are `i64`
/// block parameters. The instruction is not in the layout.
pub fn single_instruction(c: u64, op: u64) -> Result<(Function, ir::Inst), String> {
    use vesper_cranelift_sys::cranelift_codegen::ir::types;
    const VECTOR_BYTES: usize = 16;
    const ARGS: u32 = 4;
    let mut sig = Signature::new(CallConv::SystemV);
    sig.params.push(AbiParam::new(types::I64));
    sig.returns.push(AbiParam::new(types::I64));
    let mut func = Function::with_name_signature(UserFuncName::default(), sig.clone());
    let sig_ref = func.import_signature(sig);
    let name = ExternalName::user(func.declare_imported_user_function(UserExternalName {
        namespace: 0,
        index: 1,
    }));
    func.import_function(ExtFuncData {
        name,
        signature: sig_ref,
        colocated: false,
    });
    let global = ExternalName::user(func.declare_imported_user_function(UserExternalName {
        namespace: 0,
        index: 2,
    }));
    func.create_global_value(GlobalValueData::Symbol {
        name: global,
        offset: Imm64::new(0),
        colocated: false,
        tls: false,
    });
    func.create_sized_stack_slot(StackSlotData::new(StackSlotKind::ExplicitSlot, 8, 0));
    func.dfg
        .constants
        .insert(ConstantData::from(vec![0u8; VECTOR_BYTES]));
    func.dfg
        .immediates
        .push(ConstantData::from(vec![0u8; VECTOR_BYTES]));
    let entry = func.dfg.make_block();
    let target = func.dfg.make_block();
    for _ in 0..ARGS {
        func.dfg.append_block_param(entry, types::I64);
    }
    let table_default = func.dfg.block_call(target, &[]);
    func.create_jump_table(JumpTableData::new(table_default, &[]));
    let inst = func.dfg.make_inst(InstructionData::NullAry {
        opcode: Opcode::Nop,
    });
    let args: Vec<u32> = match c {
        cat::ICONST
        | cat::F32CONST
        | cat::F64CONST
        | cat::VCONST
        | cat::STACK_ADDR
        | cat::STACK_LOAD
        | cat::FUNC_ADDR
        | cat::SYMBOL_VALUE
        | cat::GLOBAL_VALUE
        | cat::GET_STACK_POINTER
        | cat::JUMP
        | cat::TRAP
        | cat::RETURN => vec![],
        cat::BINARY
        | cat::OVERFLOW
        | cat::ICMP
        | cat::FCMP
        | cat::STORE
        | cat::INSERTLANE
        | cat::SHUFFLE
        | cat::ATOMIC_RMW
        | cat::ATOMIC_STORE
        | cat::ICONCAT => vec![0, 1],
        cat::TERNARY | cat::ATOMIC_CAS => vec![0, 1, 2],
        // The callee, then the one argument of signature 0.
        cat::CALL_INDIRECT => vec![0, 1],
        cat::CALL | cat::RETURN_CALL => vec![0],
        _ => vec![0],
    };
    let dests = if c == cat::JUMP {
        vec![Dest {
            block: target.as_u32(),
            args: vec![],
        }]
    } else if c == cat::BRIF {
        vec![
            Dest {
                block: target.as_u32(),
                args: vec![],
            },
            Dest {
                block: target.as_u32(),
                args: vec![],
            },
        ]
    } else {
        vec![]
    };
    // The condition code 0 is `eq` for both comparisons; memory flags 0.
    let i = Inst {
        cat: c,
        op,
        ty: u64::from(codes::ty_code(types::I64)),
        // A trap needs a trap code in its immediate.
        imm: if matches!(c, cat::TRAP | cat::TRAPZ | cat::TRAPNZ) {
            u64::from(codes::trap::STACK_OVERFLOW)
        } else {
            0
        },
        offset: 0,
        flags: 0,
        ent: 0,
        srcloc: NONE,
        args,
        results: vec![],
        dests,
    };
    place(&mut func, inst, &i)?;
    Ok((func, inst))
}
