//! The integer codes of the C ABI: types, opcodes, condition codes, flags.
//! `include/vesper_cranelift.h` and `packages/vesper-cranelift/src/lib.ves`
//! spell the same numbers; `tests/header.rs` checks the header against
//! these tables.

use cranelift_codegen::binemit::Reloc;
use cranelift_codegen::ir::{
    MemFlags, TrapCode, Type, condcodes::FloatCC, condcodes::IntCC, types,
};
use cranelift_codegen::isa::CallConv;
use cranelift_module::Linkage;

/// A type code is `lane | (log2(lanes) << 8)`: `VCL_I64` is 4, `VCL_I8X16`
/// is `1 | (4 << 8)`.
pub const TYPE_LANES: &[(u32, &str, Type)] = &[
    (1, "I8", types::I8),
    (2, "I16", types::I16),
    (3, "I32", types::I32),
    (4, "I64", types::I64),
    (5, "I128", types::I128),
    (6, "F32", types::F32),
    (7, "F64", types::F64),
];

/// The lane code's bits of a type code (a [`TYPE_LANES`] code).
pub const TYPE_LANE_MASK: u32 = 0xff;
/// Where a type code keeps `log2(lanes)`.
pub const TYPE_LANES_SHIFT: u32 = 8;
/// The `log2(lanes)` field's bits, after [`TYPE_LANES_SHIFT`].
pub const TYPE_LANES_MASK: u32 = 0xff;
/// A type code uses its low 16 bits; the bits above must be clear.
pub const TYPE_CODE_BITS: u32 = 16;
/// The widest vector a type code names: 64 lanes.
pub const MAX_LANES_LOG2: u32 = 6;

pub fn ty(code: u32) -> Option<Type> {
    let lane = TYPE_LANES
        .iter()
        .find(|(c, _, _)| *c == code & TYPE_LANE_MASK)?
        .2;
    match (code >> TYPE_LANES_SHIFT) & TYPE_LANES_MASK {
        0 if code >> TYPE_CODE_BITS == 0 => Some(lane),
        log2 @ 1..=MAX_LANES_LOG2 if code >> TYPE_CODE_BITS == 0 => lane.by(1 << log2),
        _ => None,
    }
}

pub fn ty_code(t: Type) -> u32 {
    let lane = TYPE_LANES
        .iter()
        .find(|(_, _, l)| *l == t.lane_type())
        .map_or(0, |(c, _, _)| *c);
    lane | t.log2_lane_count() << TYPE_LANES_SHIFT
}

/// A code table: a module of named codes (`$module::$konst`) and the table
/// `$name` of each code with its instruction or attribute name.
macro_rules! table {
    (
        $(#[$m:meta])* $name:ident in $module:ident:
        $($code:literal $konst:ident $op:ident),* $(,)?
    ) => {
        #[doc = concat!(
            "The codes of [`", stringify!($name), "`](crate::codes::", stringify!($name), ")."
        )]
        pub mod $module {
            $(pub const $konst: u32 = $code;)*
        }
        $(#[$m])*
        pub const $name: &[(u32, &str)] = &[$(($module::$konst, stringify!($op))),*];
    };
}

table!(
    /// `vcl_binary(b, op, x, y)`: one result of the type of `x`.
    BINARY in binary:
    1 IADD iadd, 2 ISUB isub, 3 IMUL imul, 4 UDIV udiv, 5 SDIV sdiv,
    6 UREM urem, 7 SREM srem, 8 UMULHI umulhi, 9 SMULHI smulhi,
    10 BAND band, 11 BOR bor, 12 BXOR bxor, 13 BAND_NOT band_not,
    14 BOR_NOT bor_not, 15 BXOR_NOT bxor_not, 16 ISHL ishl, 17 USHR ushr,
    18 SSHR sshr, 19 ROTL rotl, 20 ROTR rotr, 21 UMIN umin, 22 UMAX umax,
    23 SMIN smin, 24 SMAX smax, 25 FADD fadd, 26 FSUB fsub, 27 FMUL fmul,
    28 FDIV fdiv, 29 FMIN fmin, 30 FMAX fmax, 31 FCOPYSIGN fcopysign,
    32 SWIZZLE swizzle, 33 IADD_PAIRWISE iadd_pairwise,
    34 AVG_ROUND avg_round, 35 UADD_SAT uadd_sat, 36 SADD_SAT sadd_sat,
    37 USUB_SAT usub_sat, 38 SSUB_SAT ssub_sat,
);
table!(
    /// `vcl_binary_imm(b, op, x, imm)`.
    BINARY_IMM in binary_imm:
    1 IADD_IMM iadd_imm, 2 IMUL_IMM imul_imm, 3 UDIV_IMM udiv_imm,
    4 SDIV_IMM sdiv_imm, 5 UREM_IMM urem_imm, 6 SREM_IMM srem_imm,
    7 IRSUB_IMM irsub_imm, 10 BAND_IMM band_imm, 11 BOR_IMM bor_imm,
    12 BXOR_IMM bxor_imm, 16 ISHL_IMM ishl_imm, 17 USHR_IMM ushr_imm,
    18 SSHR_IMM sshr_imm, 19 ROTL_IMM rotl_imm, 20 ROTR_IMM rotr_imm,
);
table!(
    /// `vcl_unary(b, op, x)`.
    UNARY in unary:
    1 INEG ineg, 2 BNOT bnot, 3 CLZ clz, 4 CTZ ctz, 5 POPCNT popcnt,
    6 BSWAP bswap, 7 BITREV bitrev, 8 CLS cls, 9 IABS iabs, 10 FNEG fneg,
    11 FABS fabs, 12 SQRT sqrt, 13 CEIL ceil, 14 FLOOR floor, 15 TRUNC trunc,
    16 NEAREST nearest, 18 VANY_TRUE vany_true, 19 VALL_TRUE vall_true,
    20 FVPROMOTE_LOW fvpromote_low, 21 FVDEMOTE fvdemote,
);
table!(
    /// `vcl_convert(b, op, ty, x)`: the result type is `ty`.
    CONVERT in convert:
    1 UEXTEND uextend, 2 SEXTEND sextend, 3 IREDUCE ireduce,
    4 BITCAST bitcast, 5 FPROMOTE fpromote, 6 FDEMOTE fdemote,
    7 FCVT_TO_UINT fcvt_to_uint, 8 FCVT_TO_SINT fcvt_to_sint,
    9 FCVT_TO_UINT_SAT fcvt_to_uint_sat, 10 FCVT_TO_SINT_SAT fcvt_to_sint_sat,
    11 FCVT_FROM_UINT fcvt_from_uint, 12 FCVT_FROM_SINT fcvt_from_sint,
    13 SPLAT splat, 14 VHIGH_BITS vhigh_bits, 15 BITCAST_LE bitcast_le,
);
table!(
    /// `vcl_overflow(b, op, x, y)`: two results, the value and the flag
    /// (read the flag with `vcl_inst_result(b, 1)`).
    OVERFLOW in overflow:
    1 UADD_OVERFLOW uadd_overflow, 2 SADD_OVERFLOW sadd_overflow,
    3 USUB_OVERFLOW usub_overflow, 4 SSUB_OVERFLOW ssub_overflow,
    5 UMUL_OVERFLOW umul_overflow, 6 SMUL_OVERFLOW smul_overflow,
);
table!(
    /// `vcl_load(b, op, ty, flags, addr, offset)`.
    LOAD in load:
    1 LOAD load, 2 ULOAD8 uload8, 3 SLOAD8 sload8, 4 ULOAD16 uload16,
    5 SLOAD16 sload16, 6 ULOAD32 uload32, 7 SLOAD32 sload32,
);
table!(
    /// `vcl_store(b, op, flags, x, addr, offset)`.
    STORE in store:
    1 STORE store, 2 ISTORE8 istore8, 3 ISTORE16 istore16, 4 ISTORE32 istore32,
);
table!(
    /// `vcl_ternary(b, op, x, y, z)`.
    TERNARY in ternary:
    1 SELECT select, 2 BITSELECT bitselect, 3 FMA fma,
    4 SELECT_SPECTRE_GUARD select_spectre_guard,
);
table!(
    /// `vcl_icmp(b, cc, x, y)`, `vcl_icmp_imm(b, cc, x, imm)`.
    INTCC in intcc:
    0 EQ eq, 1 NE ne, 2 SLT slt, 3 SGE sge, 4 SGT sgt, 5 SLE sle, 6 ULT ult,
    7 UGE uge, 8 UGT ugt, 9 ULE ule,
);
table!(
    /// `vcl_fcmp(b, cc, x, y)`.
    FLOATCC in floatcc:
    0 ORD ord, 1 UNO uno, 2 EQ eq, 3 NE ne, 4 ONE one, 5 UEQ ueq, 6 LT lt,
    7 LE le, 8 GT gt, 9 GE ge, 10 ULT ult, 11 ULE ule, 12 UGT ugt, 13 UGE uge,
);
table!(
    /// `vcl_declare_function`/`vcl_declare_data` linkage.
    LINKAGE in linkage:
    0 IMPORT import, 1 LOCAL local, 2 PREEMPTIBLE preemptible,
    3 HIDDEN hidden, 4 EXPORT export,
);
table!(
    /// `vcl_sig_new` calling convention; 0 is the target's default.
    CALLCONV in callconv:
    0 DEFAULT default, 1 SYSTEM_V system_v,
    2 WINDOWS_FASTCALL windows_fastcall, 3 APPLE_AARCH64 apple_aarch64,
    4 TAIL tail, 5 FAST fast, 6 COLD cold,
);
table!(
    /// `vcl_trap` codes: 1-4 are Cranelift's reserved codes, 16 + n is
    /// `TrapCode::user(n)`.
    TRAP in trap:
    1 STACK_OVERFLOW stack_overflow, 2 INTEGER_OVERFLOW integer_overflow,
    3 HEAP_OUT_OF_BOUNDS heap_out_of_bounds,
    4 INTEGER_DIVISION_BY_ZERO integer_division_by_zero,
    5 BAD_CONVERSION_TO_INTEGER bad_conversion_to_integer,
);
/// The trap code of `TrapCode::user(0)`: user trap `n` is this plus `n`.
pub const TRAP_USER_BASE: u32 = 16;
/// The trap code of the last user trap, `TrapCode::user(u8::MAX)`.
pub const TRAP_USER_LAST: u32 = TRAP_USER_BASE + u8::MAX as u32;
table!(
    /// Memory flag bits.
    MEMFLAG in memflag:
    1 NOTRAP notrap, 2 ALIGNED aligned, 4 READONLY readonly,
    8 BIG_ENDIAN big_endian, 16 LITTLE_ENDIAN little_endian,
    32 CAN_MOVE can_move,
);
/// Every memory flag bit; any other bit set is an error.
pub const MEMFLAG_ALL: u32 = memflag::NOTRAP
    | memflag::ALIGNED
    | memflag::READONLY
    | memflag::BIG_ENDIAN
    | memflag::LITTLE_ENDIAN
    | memflag::CAN_MOVE;
/// Both endianness bits, which may not be set together.
pub const MEMFLAG_ENDIANNESS: u32 = memflag::BIG_ENDIAN | memflag::LITTLE_ENDIAN;
table!(
    /// The `op` of `vcl_atomic_rmw(b, op, ty, flags, addr, x)`.
    ATOMIC_RMW in atomic_rmw:
    1 ADD add, 2 SUB sub, 3 AND and, 4 NAND nand, 5 OR or, 6 XOR xor,
    7 XCHG xchg, 8 UMIN umin, 9 UMAX umax, 10 SMIN smin, 11 SMAX smax,
);

pub fn intcc(code: u32) -> Option<IntCC> {
    use IntCC::*;
    use intcc as c;
    Some(match code {
        c::EQ => Equal,
        c::NE => NotEqual,
        c::SLT => SignedLessThan,
        c::SGE => SignedGreaterThanOrEqual,
        c::SGT => SignedGreaterThan,
        c::SLE => SignedLessThanOrEqual,
        c::ULT => UnsignedLessThan,
        c::UGE => UnsignedGreaterThanOrEqual,
        c::UGT => UnsignedGreaterThan,
        c::ULE => UnsignedLessThanOrEqual,
        _ => return None,
    })
}

pub fn floatcc(code: u32) -> Option<FloatCC> {
    use FloatCC::*;
    use floatcc as c;
    Some(match code {
        c::ORD => Ordered,
        c::UNO => Unordered,
        c::EQ => Equal,
        c::NE => NotEqual,
        c::ONE => OrderedNotEqual,
        c::UEQ => UnorderedOrEqual,
        c::LT => LessThan,
        c::LE => LessThanOrEqual,
        c::GT => GreaterThan,
        c::GE => GreaterThanOrEqual,
        c::ULT => UnorderedOrLessThan,
        c::ULE => UnorderedOrLessThanOrEqual,
        c::UGT => UnorderedOrGreaterThan,
        c::UGE => UnorderedOrGreaterThanOrEqual,
        _ => return None,
    })
}

pub fn linkage(code: u32) -> Option<Linkage> {
    Some(match code {
        linkage::IMPORT => Linkage::Import,
        linkage::LOCAL => Linkage::Local,
        linkage::PREEMPTIBLE => Linkage::Preemptible,
        linkage::HIDDEN => Linkage::Hidden,
        linkage::EXPORT => Linkage::Export,
        _ => return None,
    })
}

pub fn call_conv(code: u32, default: CallConv) -> Option<CallConv> {
    Some(match code {
        callconv::DEFAULT => default,
        callconv::SYSTEM_V => CallConv::SystemV,
        callconv::WINDOWS_FASTCALL => CallConv::WindowsFastcall,
        callconv::APPLE_AARCH64 => CallConv::AppleAarch64,
        callconv::TAIL => CallConv::Tail,
        callconv::FAST => CallConv::Fast,
        callconv::COLD => CallConv::Cold,
        _ => return None,
    })
}

pub fn trap(code: u32) -> Option<TrapCode> {
    Some(match code {
        trap::STACK_OVERFLOW => TrapCode::STACK_OVERFLOW,
        trap::INTEGER_OVERFLOW => TrapCode::INTEGER_OVERFLOW,
        trap::HEAP_OUT_OF_BOUNDS => TrapCode::HEAP_OUT_OF_BOUNDS,
        trap::INTEGER_DIVISION_BY_ZERO => TrapCode::INTEGER_DIVISION_BY_ZERO,
        trap::BAD_CONVERSION_TO_INTEGER => TrapCode::BAD_CONVERSION_TO_INTEGER,
        TRAP_USER_BASE..=TRAP_USER_LAST => {
            TrapCode::user(u8::try_from(code - TRAP_USER_BASE).ok()?)?
        }
        _ => return None,
    })
}

pub fn mem_flags(bits: u32) -> Option<MemFlags> {
    if bits & !MEMFLAG_ALL != 0 || bits & MEMFLAG_ENDIANNESS == MEMFLAG_ENDIANNESS {
        return None;
    }
    let mut f = MemFlags::new();
    if bits & memflag::NOTRAP != 0 {
        f.set_notrap();
    }
    if bits & memflag::ALIGNED != 0 {
        f.set_aligned();
    }
    if bits & memflag::READONLY != 0 {
        f.set_readonly();
    }
    if bits & memflag::BIG_ENDIAN != 0 {
        f.set_endianness(cranelift_codegen::ir::Endianness::Big);
    }
    if bits & memflag::LITTLE_ENDIAN != 0 {
        f.set_endianness(cranelift_codegen::ir::Endianness::Little);
    }
    if bits & memflag::CAN_MOVE != 0 {
        f.set_can_move();
    }
    Some(f)
}

/// The name of `code` in `table`, for diagnostics.
pub fn name(table: &[(u32, &'static str)], code: u32) -> Option<&'static str> {
    table.iter().find(|(c, _)| *c == code).map(|(_, n)| *n)
}

// ---------------------------------------------------------------------------
// SH5 lane 2 (#1325): parameter extension, relocations and their targets.

table!(
    /// The `ext` argument of `vcl_sig_param_ext` and `vcl_sig_return_ext`.
    EXT in ext:
    0 NONE none, 1 UEXT uext, 2 SEXT sext,
);

/// `AbiParam::new(t)` with extension `ext` ([`EXT`]).
pub fn abi_param(t: Type, ext: u32) -> Option<cranelift_codegen::ir::AbiParam> {
    let p = cranelift_codegen::ir::AbiParam::new(t);
    Some(match ext {
        self::ext::NONE => p,
        self::ext::UEXT => p.uext(),
        self::ext::SEXT => p.sext(),
        _ => return None,
    })
}

/// The linkage code of `l` (the inverse of [`linkage`]).
pub fn linkage_code(l: Linkage) -> u32 {
    match l {
        Linkage::Import => linkage::IMPORT,
        Linkage::Local => linkage::LOCAL,
        Linkage::Preemptible => linkage::PREEMPTIBLE,
        Linkage::Hidden => linkage::HIDDEN,
        Linkage::Export => linkage::EXPORT,
    }
}

/// Relocation kinds, numbered in `cranelift_codegen::binemit::Reloc`'s
/// order from 1.
pub const RELOC: &[(u32, Reloc)] = &[
    (1, Reloc::Abs4),
    (2, Reloc::Abs8),
    (3, Reloc::X86PCRel4),
    (4, Reloc::X86CallPCRel4),
    (5, Reloc::X86CallPLTRel4),
    (6, Reloc::X86GOTPCRel4),
    (7, Reloc::X86SecRel),
    (8, Reloc::Arm32Call),
    (9, Reloc::Arm64Call),
    (10, Reloc::S390xPCRel32Dbl),
    (11, Reloc::S390xPLTRel32Dbl),
    (12, Reloc::MachOAarch64TlsAdrPage21),
    (13, Reloc::MachOAarch64TlsAdrPageOff12),
    (14, Reloc::Aarch64TlsDescAdrPage21),
    (15, Reloc::Aarch64TlsDescLd64Lo12),
    (16, Reloc::Aarch64TlsDescAddLo12),
    (17, Reloc::Aarch64TlsDescCall),
    (18, Reloc::Aarch64AdrGotPage21),
    (19, Reloc::Aarch64AdrPrelPgHi21),
    (20, Reloc::Aarch64AddAbsLo12Nc),
    (21, Reloc::Aarch64Ld64GotLo12Nc),
    (22, Reloc::RiscvCallPlt),
    (23, Reloc::RiscvTlsGdHi20),
    (24, Reloc::RiscvPCRelLo12I),
    (25, Reloc::RiscvGotHi20),
    (26, Reloc::RiscvPCRelHi20),
    (27, Reloc::S390xTlsGd64),
    (28, Reloc::S390xTlsGdCall),
    (29, Reloc::PulleyPcRel),
    (30, Reloc::PulleyCallIndirectHost),
];

pub fn reloc(code: u32) -> Option<Reloc> {
    RELOC.iter().find(|(c, _)| *c == code).map(|(_, r)| *r)
}

/// The code of `r` (0 for a kind newer than this table).
pub fn reloc_code(r: Reloc) -> u32 {
    RELOC.iter().find(|(_, k)| *k == r).map_or(0, |(c, _)| *c)
}

table!(
    /// What a relocation's target word names (its third word).
    RELOC_TARGET in reloc_target:
    0 FUNCTION function, 1 DATA data, 2 LIBCALL libcall,
    3 KNOWN_SYMBOL known_symbol, 4 FUNCTION_OFFSET function_offset,
    5 USER_NAME user_name,
);
