//! Bootstrap reader for the same decision DAG as x86.ves. The compiler
//! links the seed before it can build any Vesper library. Only the seed
//! and differential tests need this reader.
use super::{FLOWS, Flow, Insn};

#[allow(clippy::large_const_arrays)]
mod tables {
    include!("../vesper/src/x86_tables.ves");
}
use tables::{CHILDREN, D3NOW, NODES, OUTCOMES, ROOTS};

// Variables of the decision DAG.
const V_OPCODE: usize = 0;
const V_P66: usize = 1;
const V_REP: usize = 2;
const V_W: usize = 3;
const V_LOCK: usize = 4;
const V_P67: usize = 5;
const V_REXR: usize = 6;
const V_PP: usize = 7;
const V_L: usize = 8;
const V_LL: usize = 9;
const V_VVVV0: usize = 10;
const V_B: usize = 11;
const V_Z: usize = 12;
const V_AAA0: usize = 13;
const V_VP: usize = 14;
const V_MODREG: usize = 15;
const V_REG: usize = 16;
const V_RM: usize = 17;
const V_REXX: usize = 18;
const V_REXB: usize = 19;
const V_RP: usize = 20;
const NVARS: usize = V_RP + 1;

// Root kinds.
const K_LEG0: usize = 0; // 0..3 legacy maps
const K_VEX: usize = 4; // 4..6 vex maps 1..3
const K_XOP: usize = 7; // 7..9 xop maps 8..10
const K_EVEX: usize = 10; // 10..16 evex maps 1..7
const NKINDS: usize = 17;
const BITNESS: [u32; 3] = [16, 32, 64];

// Outcome packing.
const O_VALID: u64 = 1;
const O_FLOW_SHIFT: u32 = 1; // 4 bits
const O_FAR: u64 = 1 << 5;
const O_MODRM_SHIFT: u32 = 6; // 3 bits
const O_IMM_SHIFT: u32 = 9; // 4 bits
const O_REL_SHIFT: u32 = 13; // 3 bits: 0 none, 1 => 1 byte, 2 => 2, 3 => 4
const O_MASK_SHIFT: u32 = 16; // 2 bits: 0 => 64, 1 => 32, 2 => 16
const O_D3NOW: u64 = 1 << 18;
const O_DRV: u64 = 1 << 19;
const O_DVM: u64 = 1 << 20;
const O_DRM: u64 = 1 << 21;

const MAX_INSN_LEN: usize = 15;
const LONG_MODE: u32 = 64;
const OPERAND_SIZE: u8 = 0x66;
const ADDRESS_SIZE: u8 = 0x67;
const LOCK: u8 = 0xf0;
const REPNE: u8 = 0xf2;
const REP: u8 = 0xf3;
const SEGMENTS: [u8; 6] = [0x26, 0x2e, 0x36, 0x3e, 0x64, 0x65];
const REX: std::ops::RangeInclusive<u8> = 0x40..=0x4f;
const ESC: u8 = 0x0f;
const ESC_38: u8 = 0x38;
const ESC_3A: u8 = 0x3a;
const MAP_0F: usize = 1;
const MAP_38: usize = 2;
const MAP_3A: usize = 3;
const VEX2: u8 = 0xc5;
const VEX3: u8 = 0xc4;
const EVEX: u8 = 0x62;
const XOP: u8 = 0x8f;
const XOP_FIRST: u8 = 8;
const XOP_LAST: u8 = 10;
const VEX_LAST: u8 = 3;
const EVEX_P1_FIXED: u8 = 4;
const EVEX_P0_RESERVED: u8 = 8;
const MAP_MASK: u8 = 31;
const REGISTER: u8 = 7;
const NIBBLE: u8 = 15;
const PAIR: u8 = 3;
const MOD_REGISTER: u8 = 3;
const MOD_DISP8: u8 = 1;
const SIB: u8 = 4;
const DISP32: u8 = 5;
const DISP16: u8 = 6;
const MODRM_NONE: u64 = 0;
const MODRM_BYTE_ONLY: u64 = 2;
const LEAF: usize = 1 << 15;
const EXTENSION: u8 = 8;
const HIGH_EXTENSION: u8 = 16;
const REG_SHIFT: u32 = 3;
const MOD_SHIFT: u32 = 6;
const LOW_BYTE: u64 = u8::MAX as u64;
const REP_NE_CODE: u8 = 2;
const VVVV_HIGH: u8 = 2;
const MASK_32: u64 = 1;
const MASK_16: u64 = 2;
const REL8: u64 = 1;
const REL16: u64 = 2;
const REL32: u64 = 3;

type Fields = [u8; NVARS];

fn entry(words: &[u64], index: usize) -> usize {
    const PER_WORD: usize = (u64::BITS / u16::BITS) as usize;
    let shift = index % PER_WORD * u16::BITS as usize;
    (words[index / PER_WORD] >> shift) as u16 as usize
}

fn walk(root: usize, f: &Fields, has_modrm: bool) -> u64 {
    let mut node = entry(&ROOTS, root);
    while node & LEAF == 0 {
        let word = NODES[node];
        let field = (word & LOW_BYTE) as usize;
        if !has_modrm && matches!(field, V_MODREG | V_REG | V_RM) {
            return 0;
        }
        node = entry(
            &CHILDREN,
            (word >> u8::BITS) as usize + usize::from(f[field]),
        );
    }
    OUTCOMES[node ^ LEAF]
}

fn extensions(f: &mut Fields, bits: u8) {
    const R_SHIFT: u32 = 2;
    f[V_REXR] = (bits >> R_SHIFT) & 1;
    f[V_REXX] = (bits >> 1) & 1;
    f[V_REXB] = bits & 1;
}

fn modrm_len(m: u8, sib: u8, addr16: bool) -> usize {
    let mode = m >> MOD_SHIFT;
    let rm = m & REGISTER;
    if mode == MOD_REGISTER {
        return 1;
    }
    let has_sib = !addr16 && rm == SIB;
    let disp = if mode == MOD_DISP8 {
        1
    } else if addr16 {
        usize::from(mode != 0 || rm == DISP16) * size_of::<u16>()
    } else {
        usize::from(mode != 0 || rm == DISP32 || (has_sib && sib & REGISTER == DISP32))
            * size_of::<u32>()
    };
    1 + usize::from(has_sib) + disp
}

fn vector_map(
    op: u8,
    bytes: &mut std::slice::Iter<'_, u8>,
    long: bool,
    f: &mut Fields,
) -> Option<(usize, u8)> {
    const EXT_SHIFT: u32 = 5;
    const W_SHIFT: u32 = 7;
    const L_SHIFT: u32 = 2;
    const EVEX_LL_SHIFT: u32 = 5;
    const EVEX_B_SHIFT: u32 = 4;
    const EVEX_RP_SHIFT: u32 = 4;
    const EVEX_VP_SHIFT: u32 = 3;
    const VVVV_SHIFT: u32 = 3;
    let prefix = *bytes.next()?;
    let payload = if op == VEX2 { prefix } else { *bytes.next()? };
    if long {
        if op == VEX2 {
            f[V_REXR] = !prefix >> W_SHIFT;
        } else {
            extensions(f, !prefix >> EXT_SHIFT);
            f[V_W] = payload >> W_SHIFT;
        }
    } else if op != VEX2 {
        f[V_W] = payload >> W_SHIFT;
    }
    let map = prefix & MAP_MASK;
    let kind = match op {
        VEX2 => K_VEX,
        VEX3 if (1..=VEX_LAST).contains(&map) => K_VEX + usize::from(map - 1),
        XOP if (XOP_FIRST..=XOP_LAST).contains(&map) => K_XOP + usize::from(map - XOP_FIRST),
        EVEX if map & REGISTER != 0
            && prefix & EVEX_P0_RESERVED == 0
            && payload & EVEX_P1_FIXED != 0 =>
        {
            let tail = *bytes.next()?;
            if long {
                f[V_RP] = (!prefix >> EVEX_RP_SHIFT) & 1;
            }
            f[V_Z] = tail >> W_SHIFT;
            f[V_LL] = (tail >> EVEX_LL_SHIFT) & PAIR;
            f[V_B] = (tail >> EVEX_B_SHIFT) & 1;
            f[V_VP] = (tail >> EVEX_VP_SHIFT) & 1;
            f[V_AAA0] = u8::from(tail & REGISTER == 0);
            K_EVEX + usize::from((map & REGISTER) - 1)
        }
        _ => return None,
    };
    if op != EVEX {
        f[V_L] = (payload >> L_SHIFT) & 1;
    }
    f[V_PP] = payload & PAIR;
    let v = (!payload >> VVVV_SHIFT) & NIBBLE;
    f[V_VVVV0] = if v >= EXTENSION {
        VVVV_HIGH
    } else {
        u8::from(v != 0)
    };
    Some((kind, v))
}

pub(crate) fn decode_reference(bitness: u32, input: &[u8], ip: u64) -> Option<Insn> {
    let input = &input[..input.len().min(MAX_INSN_LEN)];
    let mode = BITNESS.iter().position(|&b| b == bitness)?;
    let long = bitness == LONG_MODE;
    let mut bytes = input.iter();
    let mut f = [0; NVARS];
    let mut rex = 0;
    let op = loop {
        match *bytes.next()? {
            OPERAND_SIZE => f[V_P66] = 1,
            ADDRESS_SIZE => f[V_P67] = 1,
            LOCK => f[V_LOCK] = 1,
            REPNE => f[V_REP] = REP_NE_CODE,
            REP => f[V_REP] = 1,
            b if SEGMENTS.contains(&b) => {}
            b if long && REX.contains(&b) => {
                rex = b;
                continue;
            }
            b => break b,
        }
        rex = 0;
    };
    let vector = match op {
        VEX2 | VEX3 | EVEX => long || (*bytes.as_slice().first()? >> MOD_SHIFT) == MOD_REGISTER,
        XOP => *bytes.as_slice().first()? & MAP_MASK >= XOP_FIRST,
        _ => false,
    };
    let (kind, v) = if vector {
        if rex | f[V_P66] | f[V_REP] | f[V_LOCK] != 0 {
            return None;
        }
        let header = vector_map(op, &mut bytes, long, &mut f)?;
        f[V_OPCODE] = *bytes.next()?;
        header
    } else {
        extensions(&mut f, rex);
        f[V_W] = (rex >> REG_SHIFT) & 1;
        let (map, opcode) = if op == ESC {
            match *bytes.next()? {
                ESC_38 => (MAP_38, *bytes.next()?),
                ESC_3A => (MAP_3A, *bytes.next()?),
                b => (MAP_0F, b),
            }
        } else {
            (K_LEG0, op)
        };
        f[V_OPCODE] = opcode;
        (map, 0)
    };
    let tail = bytes.as_slice();
    // The DAG rejects a missing ModRM when a decision needs it.
    // The length check also rejects truncated addressing bytes.
    let m = tail.first().copied().unwrap_or_default();
    let sib = tail.get(1).copied().unwrap_or_default();
    f[V_MODREG] = u8::from(m >> MOD_SHIFT == MOD_REGISTER);
    f[V_REG] = (m >> REG_SHIFT) & REGISTER;
    f[V_RM] = m & REGISTER;
    let word = walk(mode * NKINDS + kind, &f, !tail.is_empty());
    if word & O_VALID == 0 {
        return None;
    }
    let addr16 = !long && (bitness == u16::BITS) != (f[V_P67] != 0);
    let extra = match (word >> O_MODRM_SHIFT) & u64::from(REGISTER) {
        MODRM_NONE => 0,
        MODRM_BYTE_ONLY => 1,
        _ => modrm_len(m, sib, addr16),
    };
    let imm = (word >> O_IMM_SHIFT) as u8 & NIBBLE;
    let len = input.len() - tail.len() + extra + usize::from(imm);
    let insn = input.get(..len)?;
    if word & O_D3NOW != 0 {
        let suffix = u32::from(*insn.last()?);
        if f[V_LOCK] != 0 || D3NOW[(suffix / u64::BITS) as usize] & (1 << (suffix % u64::BITS)) == 0
        {
            return None;
        }
    }
    if word & (O_DRV | O_DVM | O_DRM) != 0 {
        let evex = kind >= K_EVEX;
        let mask = if long { MAP_MASK } else { REGISTER };
        let reg = (f[V_REG] + EXTENSION * f[V_REXR] + HIGH_EXTENSION * f[V_RP]) & mask;
        let upper = HIGH_EXTENSION * u8::from(evex && long && f[V_VP] == 0);
        let vv = (v + upper) & mask;
        let rm = if f[V_MODREG] != 0 {
            f[V_RM] + EXTENSION * f[V_REXB] + HIGH_EXTENSION * f[V_REXX] * u8::from(evex)
        } else {
            let index = if addr16 {
                0
            } else {
                (sib >> REG_SHIFT) & REGISTER
            };
            index + EXTENSION * f[V_REXX] + upper
        } & mask;
        if (word & O_DRV != 0 && reg == vv)
            || (word & O_DVM != 0 && vv == rm)
            || (word & O_DRM != 0 && reg == rm)
        {
            return None;
        }
    }
    let flow = FLOWS[usize::from((word >> O_FLOW_SHIFT) as u8 & NIBBLE)];
    let far = word & O_FAR != 0;
    let mut target = 0;
    let rel = (word >> O_REL_SHIFT) & u64::from(REGISTER);
    if rel != 0
        && !far
        && matches!(
            flow,
            Flow::UnconditionalBranch | Flow::ConditionalBranch | Flow::Call
        )
    {
        let displacement = match rel {
            REL8 => i64::from(*insn.last()? as i8),
            REL16 => i64::from(i16::from_le_bytes(insn.last_chunk().copied()?)),
            REL32 => i64::from(i32::from_le_bytes(insn.last_chunk().copied()?)),
            _ => return None,
        };
        let mask = match (word >> O_MASK_SHIFT) & u64::from(PAIR) {
            MASK_16 => u64::from(u16::MAX),
            MASK_32 => u64::from(u32::MAX),
            _ => u64::MAX,
        };
        target = ip
            .wrapping_add(len as u64)
            .wrapping_add_signed(displacement)
            & mask;
    }
    Some(Insn {
        len: len as u8,
        flow,
        far,
        target,
    })
}
