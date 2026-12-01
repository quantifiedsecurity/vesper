//! Generates the decision tables of the Vesper x86 decoder
//! (`crates/vesper-chrono/vesper/src/x86_tables.ves`) from `iced-x86`.
//!
//! ```text
//! cargo run --release -p vesper-oracles --bin x86_tables -- <out-dir>
//! ```
//!
//! `<out-dir>` is `crates/vesper-chrono/vesper/src`. The generator decodes
//! synthetic byte strings with iced-x86 (the pinned reference) over every
//! opcode map, prefix state and ModRM class the decoder distinguishes, and
//! stores the answers as a reduced decision DAG: a node tests one variable
//! (opcode, mandatory prefix, W, VEX/EVEX payload bits, ModRM fields), a leaf
//! is an outcome word (validity, flow class, far flag, ModRM kind, immediate
//! length, relative-branch size and wrap, and the "operands must differ"
//! flags). Identical subtrees are shared and a node whose children agree is
//! dropped, so the result is a few thousand nodes. Prefix scanning, the choice
//! of map, the VEX/XOP/EVEX payload encoding and the length arithmetic stay in
//! `vesper/src/x86.ves`; `crates/vesper-chrono`'s differential test checks the
//! two together against iced-x86. Generation takes several minutes.

#![allow(clippy::needless_range_loop)]

use iced_x86::{Decoder, DecoderOptions, FlowControl, Mnemonic};
use std::collections::HashMap;

const IP0: u64 = 0x1122_3344_5566_7788;
const PAD: [u8; 24] = [
    0x81, 0x92, 0xA3, 0xB4, 0xC5, 0xD6, 0xE7, 0xF8, 0x19, 0x2A, 0x3B, 0x4C, 0x5D, 0x6E, 0x7F, 0x80,
    0x91, 0xA2, 0xB3, 0xC4, 0xD5, 0xE6, 0xF7, 0x18,
];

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
const V_SIBIDX: usize = 21; // probe only
const NVARS: usize = 22;
const DOMAIN: [usize; NVARS] = [
    256, 2, 3, 2, 2, 2, 2, 4, 2, 4, 3, 2, 2, 2, 2, 2, 8, 8, 2, 2, 2, 8,
];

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
const O_VSIB: u64 = 1 << 22;

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
struct NodeRef(u32);
const LEAF_BIT: u32 = 1 << 31;

struct Dag {
    nodes: Vec<(usize, Vec<NodeRef>)>,
    node_ix: HashMap<(usize, Vec<NodeRef>), NodeRef>,
    outcomes: Vec<u64>,
    outcome_ix: HashMap<u64, NodeRef>,
}

impl Dag {
    fn new() -> Self {
        let mut d = Dag {
            nodes: vec![],
            node_ix: HashMap::new(),
            outcomes: vec![],
            outcome_ix: HashMap::new(),
        };
        d.leaf(0); // outcome 0 = invalid
        d
    }
    fn leaf(&mut self, o: u64) -> NodeRef {
        if let Some(r) = self.outcome_ix.get(&o) {
            return *r;
        }
        let r = NodeRef(LEAF_BIT | self.outcomes.len() as u32);
        self.outcomes.push(o);
        self.outcome_ix.insert(o, r);
        r
    }
    fn node(&mut self, var: usize, kids: Vec<NodeRef>) -> NodeRef {
        if kids.iter().all(|k| *k == kids[0]) {
            return kids[0];
        }
        let key = (var, kids);
        if let Some(r) = self.node_ix.get(&key) {
            return *r;
        }
        let r = NodeRef(self.nodes.len() as u32);
        self.nodes.push(key.clone());
        self.node_ix.insert(key, r);
        r
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
struct Raw {
    valid: bool,
    len: usize,
    flow: u8,
    far: bool,
    rel: u8,
    mask: u8,
    vsib: bool,
}

fn flow_code(f: FlowControl) -> u8 {
    match f {
        FlowControl::Next => 0,
        FlowControl::UnconditionalBranch => 1,
        FlowControl::IndirectBranch => 2,
        FlowControl::ConditionalBranch => 3,
        FlowControl::Return => 4,
        FlowControl::Call => 5,
        FlowControl::IndirectCall => 6,
        FlowControl::Interrupt => 7,
        FlowControl::XbeginXabortXend => 8,
        FlowControl::Exception => 9,
    }
}

fn is_far(i: &iced_x86::Instruction) -> bool {
    i.is_jmp_far()
        || i.is_call_far()
        || i.is_jmp_far_indirect()
        || i.is_call_far_indirect()
        || matches!(
            i.mnemonic(),
            Mnemonic::Retf
                | Mnemonic::Iret
                | Mnemonic::Iretd
                | Mnemonic::Iretq
                | Mnemonic::Syscall
                | Mnemonic::Sysret
                | Mnemonic::Sysretq
                | Mnemonic::Sysenter
                | Mnemonic::Sysexit
                | Mnemonic::Sysexitq
        )
}

fn eval(bytes: &[u8], bitness: u32) -> Raw {
    let mut d = Decoder::with_ip(bitness, bytes, IP0, DecoderOptions::NONE);
    let i = d.decode();
    if i.is_invalid() {
        return Raw::default();
    }
    let len = i.len();
    let flow = i.flow_control();
    let far = is_far(&i);
    let mut r = Raw {
        valid: true,
        len,
        flow: flow_code(flow),
        far,
        rel: 0,
        mask: 0,
        vsib: i.is_vsib(),
    };
    let near = i.op_count() > 0
        && matches!(
            i.op0_kind(),
            iced_x86::OpKind::NearBranch16
                | iced_x86::OpKind::NearBranch32
                | iced_x86::OpKind::NearBranch64
        );
    if !far
        && matches!(
            flow,
            FlowControl::UnconditionalBranch | FlowControl::Call | FlowControl::ConditionalBranch
        )
    {
        if !near {
            assert_eq!(i.near_branch_target(), 0);
            return r;
        }
        let t = i.near_branch_target();
        let mut found = None;
        for (rl, code) in [(1usize, 1u8), (2, 2), (4, 3)] {
            if len < rl {
                continue;
            }
            let mut v: u64 = 0;
            for k in 0..rl {
                v |= (bytes[len - rl + k] as u64) << (8 * k);
            }
            let sh = 64 - 8 * rl as u32;
            let rel = (((v << sh) as i64) >> sh) as u64;
            let full = IP0.wrapping_add(len as u64).wrapping_add(rel);
            for (m, mcode) in [(u64::MAX, 0u8), (0xFFFF_FFFF, 1), (0xFFFF, 2)] {
                if full & m == t {
                    found = Some((code, mcode));
                    break;
                }
            }
            if found.is_some() {
                break;
            }
        }
        match found {
            Some((c, m)) => {
                r.rel = c;
                r.mask = m;
            }
            None => panic!(
                "unclassifiable branch target {:02x?} bitness {bitness}",
                &bytes[..len]
            ),
        }
    }
    r
}

fn addr16(bitness: u32, p67: bool) -> bool {
    (bitness == 16 && !p67) || (bitness == 32 && p67)
}

fn modrm_len(modrm: u8, sib: u8, a16: bool) -> usize {
    let md = modrm >> 6;
    let rm = modrm & 7;
    if md == 3 {
        return 1;
    }
    if a16 {
        return 1 + match md {
            0 => {
                if rm == 6 {
                    2
                } else {
                    0
                }
            }
            1 => 1,
            _ => 2,
        };
    }
    let sibn = if rm == 4 { 1 } else { 0 };
    let disp = match md {
        0 => {
            if rm == 5 || (rm == 4 && (sib & 7) == 5) {
                4
            } else {
                0
            }
        }
        1 => 1,
        _ => 4,
    };
    1 + sibn + disp
}

fn legacy_prefix(bitness: u32, a: &[usize; NVARS]) -> Vec<u8> {
    let mut p = vec![];
    if a[V_P67] == 1 {
        p.push(0x67);
    }
    if a[V_P66] == 1 {
        p.push(0x66);
    }
    match a[V_REP] {
        1 => p.push(0xF3),
        2 => p.push(0xF2),
        _ => {}
    }
    if a[V_LOCK] == 1 {
        p.push(0xF0);
    }
    let rex = 0x40
        | ((a[V_W] as u8) << 3)
        | ((a[V_REXR] as u8) << 2)
        | ((a[V_REXX] as u8) << 1)
        | a[V_REXB] as u8;
    if bitness == 64 && rex != 0x40 {
        p.push(rex);
    }
    p
}

// The bytes before the modrm byte, for a root kind and assignment.
fn head(bitness: u32, kind: usize, a: &[usize; NVARS]) -> Vec<u8> {
    let op = a[V_OPCODE] as u8;
    let mut h = vec![];
    if kind < K_VEX {
        h = legacy_prefix(bitness, a);
        match kind - K_LEG0 {
            0 => {}
            1 => h.push(0x0F),
            2 => h.extend([0x0F, 0x38]),
            _ => h.extend([0x0F, 0x3A]),
        }
        h.push(op);
    } else if kind < K_XOP {
        if a[V_P67] == 1 {
            h.push(0x67);
        }
        let map = (kind - K_VEX + 1) as u8;
        let vvvv: u8 = if a[V_VVVV0] >= 3 {
            (a[V_VVVV0] - 3) as u8
        } else {
            [0xF, 0xE, 0x6][a[V_VVVV0]]
        };
        h.extend([
            0xC4,
            ext3(a) | map,
            ((a[V_W] as u8) << 7) | (vvvv << 3) | ((a[V_L] as u8) << 2) | a[V_PP] as u8,
            op,
        ]);
    } else if kind < K_EVEX {
        if a[V_P67] == 1 {
            h.push(0x67);
        }
        let map = (kind - K_XOP + 8) as u8;
        let vvvv: u8 = if a[V_VVVV0] >= 3 {
            (a[V_VVVV0] - 3) as u8
        } else {
            [0xF, 0xE, 0x6][a[V_VVVV0]]
        };
        h.extend([
            0x8F,
            ext3(a) | map,
            ((a[V_W] as u8) << 7) | (vvvv << 3) | ((a[V_L] as u8) << 2) | a[V_PP] as u8,
            op,
        ]);
    } else {
        if a[V_P67] == 1 {
            h.push(0x67);
        }
        let map = (kind - K_EVEX + 1) as u8;
        let vvvv: u8 = if a[V_VVVV0] >= 3 {
            (a[V_VVVV0] - 3) as u8
        } else {
            [0xF, 0xE, 0x6][a[V_VVVV0]]
        };
        let aaa = if a[V_AAA0] == 1 { 0 } else { 1 };
        h.extend([
            0x62,
            ext3(a) | (((a[V_RP] ^ 1) as u8) << 4) | map,
            ((a[V_W] as u8) << 7) | (vvvv << 3) | 0x04 | a[V_PP] as u8,
            ((a[V_Z] as u8) << 7)
                | ((a[V_LL] as u8) << 5)
                | ((a[V_B] as u8) << 4)
                | ((a[V_VP] as u8) << 3)
                | aaa,
            op,
        ]);
    }
    h
}

fn ext3(a: &[usize; NVARS]) -> u8 {
    (((a[V_REXR] ^ 1) as u8) << 7) | (((a[V_REXX] ^ 1) as u8) << 6) | (((a[V_REXB] ^ 1) as u8) << 5)
}

fn modrm_byte(a: &[usize; NVARS]) -> u8 {
    let m = ((a[V_REG] as u8) << 3) | a[V_RM] as u8;
    if a[V_MODREG] == 1 { 0xC0 | m } else { m }
}

fn probe(bitness: u32, kind: usize, a: &[usize; NVARS]) -> (Vec<u8>, usize, u8, u8) {
    let mut b = head(bitness, kind, a);
    let p = b.len();
    let modrm = modrm_byte(a);
    b.push(modrm);
    let a16 = addr16(bitness, a[V_P67] == 1);
    let mut sib = 0u8;
    if modrm >> 6 != 3 && (modrm & 7) == 4 && !a16 {
        sib = ((a[V_SIBIDX] as u8) << 3) | 4;
        b.push(sib);
    }
    b.extend_from_slice(&PAD);
    (b, p, modrm, sib)
}

// Legacy rows that iced does not reach through the table.
fn intercepted(bitness: u32, kind: usize, a: &[usize; NVARS]) -> bool {
    let op = a[V_OPCODE];
    if kind == K_LEG0 + 1 && matches!(op, 0x38 | 0x3A) {
        return true;
    }
    if kind != K_LEG0 {
        return false;
    }
    if matches!(
        op,
        0x0F | 0x26 | 0x2E | 0x36 | 0x3E | 0x64 | 0x65 | 0x66 | 0x67 | 0xF0 | 0xF2 | 0xF3
    ) {
        return true;
    }
    if bitness == 64 && (0x40..=0x4F).contains(&op) {
        return true;
    }
    if matches!(op, 0xC4 | 0xC5 | 0x62) && (bitness == 64 || a[V_MODREG] == 1) {
        return true;
    }
    if op == 0x8F && (modrm_byte(a) & 0x1F) >= 8 {
        return true;
    }
    false
}

fn outcome_of(r: &Raw, kind: u64, imm: usize) -> u64 {
    if !r.valid {
        return 0;
    }
    O_VALID
        | ((r.flow as u64) << O_FLOW_SHIFT)
        | if r.far { O_FAR } else { 0 }
        | (kind << O_MODRM_SHIFT)
        | ((imm as u64) << O_IMM_SHIFT)
        | ((r.rel as u64) << O_REL_SHIFT)
        | ((r.mask as u64) << O_MASK_SHIFT)
}

// Give a probe a vvvv that cannot collide with its other operand registers,
// so that "must differ" checks do not hide the instruction.
fn apply_base_vvvv(bitness: u32, kind: usize, a: &mut [usize; NVARS]) {
    let cls = a[V_VVVV0];
    if kind < K_VEX || cls == 0 || cls >= 3 {
        return;
    }
    let evex = kind >= K_EVEX;
    let reg = a[V_REG] + 8 * a[V_REXR] + if evex { 16 * a[V_RP] } else { 0 };
    let rmi = if a[V_MODREG] == 1 {
        a[V_RM] + 8 * a[V_REXB] + if evex { 16 * a[V_REXX] } else { 0 }
    } else {
        a[V_SIBIDX] + 8 * a[V_REXX]
    };
    let range = if cls == 1 { 1..8 } else { 8..16 };
    let m = if bitness == 64 { 16 } else { 8 };
    let t = range
        .clone()
        .find(|t| t % m != reg % m && t % m != rmi % m)
        .unwrap_or(range.start);
    a[V_VVVV0] = 3 + ((!t) & 15);
}

fn default_sibidx(reg: usize) -> usize {
    if reg == 5 { 6 } else { 5 }
}

fn probe_valid(bitness: u32, kind: usize, a: &[usize; NVARS]) -> bool {
    let (b, _, _, _) = probe(bitness, kind, a);
    eval(&b, bitness).valid
}

fn set_vvvv(bitness: u32, kind: usize, a: &mut [usize; NVARS], t: usize) {
    let raw = ((!t) & 15) as u8;
    // The probe encodes the raw value (3 + raw) instead of a class.
    a[V_VVVV0] = 3 + raw as usize; // raw value + 3, decoded by `head`
    if kind >= K_EVEX && bitness == 64 {
        a[V_VP] = ((t >> 4) & 1) ^ 1;
    }
}

fn dist_flags(bitness: u32, kind: usize, a: &[usize; NVARS], vsib: bool) -> u64 {
    if kind < K_VEX {
        return 0;
    }
    let evex = kind >= K_EVEX;
    let mut f = 0;
    let reg = a[V_REG] + 8 * a[V_REXR] + if evex { 16 * a[V_RP] } else { 0 };
    let mod3 = a[V_MODREG] == 1;
    let rmi = if mod3 {
        a[V_RM] + 8 * a[V_REXB] + if evex { 16 * a[V_REXX] } else { 0 }
    } else {
        a[V_SIBIDX]
            + 8 * a[V_REXX]
            + if evex && bitness == 64 {
                16 * (a[V_VP] ^ 1)
            } else {
                0
            }
    };
    let mask = if bitness == 64 { 31 } else { 7 };
    let plain_mem = !mod3 && !vsib;
    for (flag, t) in [(O_DRV, reg & mask), (O_DVM, rmi & mask)] {
        if plain_mem && flag == O_DVM {
            continue;
        }
        let mut a2 = *a;
        set_vvvv(bitness, kind, &mut a2, t);
        let mut a3 = *a;
        let other = (1..8usize)
            .find(|c| *c != t % 8 && *c != reg % 8 && *c != rmi % 8)
            .unwrap_or(7);
        set_vvvv(bitness, kind, &mut a3, other);
        if probe_valid(bitness, kind, &a3) && !probe_valid(bitness, kind, &a2) {
            f |= flag;
        }
    }
    // reg == rm (mod3) or reg == vsib index
    let mut a2 = *a;
    let mut a3 = *a;
    if mod3 {
        a2[V_RM] = reg & 7;
        a2[V_REXB] = (reg >> 3) & 1;
        if evex {
            a2[V_REXX] = (reg >> 4) & 1;
        }
        a3[V_RM] = (reg + 1) & 7;
    } else {
        a2[V_SIBIDX] = reg & 7;
        a2[V_REXX] = (reg >> 3) & 1;
        if evex && bitness == 64 {
            a2[V_VP] = ((reg >> 4) & 1) ^ 1;
        }
        a3[V_SIBIDX] = default_sibidx(reg & 7);
    }
    if !plain_mem && probe_valid(bitness, kind, &a3) && !probe_valid(bitness, kind, &a2) {
        f |= O_DRM;
    }
    f
}

fn modrm_dag(dag: &mut Dag, bitness: u32, kind: usize, a: &mut [usize; NVARS]) -> NodeRef {
    let mut raws = vec![Raw::default(); 128];
    let mut probes = vec![(0usize, 0u8, 0u8); 128];
    let mut skip = [false; 128];
    for mr in 0..2 {
        for reg in 0..8 {
            for rm in 0..8 {
                a[V_MODREG] = mr;
                a[V_REG] = reg;
                a[V_RM] = rm;
                a[V_SIBIDX] = default_sibidx(reg);
                let cls0 = a[V_VVVV0];
                apply_base_vvvv(bitness, kind, a);
                let ix = (mr * 8 + reg) * 8 + rm;
                if intercepted(bitness, kind, a) {
                    skip[ix] = true;
                    a[V_VVVV0] = cls0;
                    continue;
                }
                let (b, p, modrm, sib) = probe(bitness, kind, a);
                raws[ix] = eval(&b, bitness);
                probes[ix] = (p, modrm, sib);
                a[V_VVVV0] = cls0;
            }
        }
    }
    let a16 = addr16(bitness, a[V_P67] == 1);
    if kind == K_LEG0 + 1 && a[V_OPCODE] == 0x0F {
        return dag.leaf(O_VALID | (1 << O_MODRM_SHIFT) | (1 << O_IMM_SHIFT) | O_D3NOW);
    }
    let valids: Vec<usize> = (0..128).filter(|i| raws[*i].valid).collect();
    if valids.is_empty() {
        return dag.leaf(0);
    }
    let first = raws[valids[0]];
    let nskip = skip.iter().filter(|s| **s).count();
    let same = nskip == 0
        && valids.len() == 128
        && valids.iter().all(|i| {
            let r = raws[*i];
            r.len == first.len
                && r.flow == first.flow
                && r.far == first.far
                && r.rel == first.rel
                && r.mask == first.mask
        });
    let mut mk = 1u64;
    if same {
        mk = 0;
    } else {
        let rm_disp = if a16 { 6 } else { 5 };
        for reg in 0..8 {
            let i0 = reg * 8;
            if raws[i0].valid && raws[i0 + rm_disp].valid {
                let delta = raws[i0 + rm_disp].len as isize - raws[i0].len as isize;
                mk = if delta == 0 { 2 } else { 1 };
                break;
            }
        }
    }
    let mut leaves = vec![NodeRef(0); 128];
    for ix in 0..128 {
        let r = raws[ix];
        if !r.valid {
            leaves[ix] = dag.leaf(0);
            continue;
        }
        let (p, modrm, sib) = probes[ix];
        let ml = match mk {
            0 => 0,
            2 => 1,
            _ => modrm_len(modrm, sib, a16),
        };
        let imm = r.len as isize - p as isize - ml as isize;
        assert!(
            imm >= 0,
            "negative imm: bitness {bitness} kind {kind} a {:?} ix {ix} {:?}",
            a,
            r
        );
        let mut o = outcome_of(&r, mk, imm as usize);
        if r.vsib {
            o |= O_VSIB;
        }
        {
            let mut a2 = *a;
            a2[V_MODREG] = ix / 64;
            a2[V_REG] = (ix / 8) % 8;
            a2[V_RM] = ix % 8;
            a2[V_SIBIDX] = default_sibidx((ix / 8) % 8);
            apply_base_vvvv(bitness, kind, &mut a2);
            o |= dist_flags(bitness, kind, &a2, r.vsib);
        }
        if kind == K_LEG0 + 1 && a[V_OPCODE] == 0x0F {
            o |= O_D3NOW;
        }
        leaves[ix] = dag.leaf(o);
    }
    let mut regs = vec![];
    for mr in 0..2 {
        let mut rs = vec![];
        for reg in 0..8 {
            let kids: Vec<NodeRef> = (0..8).map(|rm| leaves[(mr * 8 + reg) * 8 + rm]).collect();
            rs.push(dag.node(V_RM, kids));
        }
        regs.push(dag.node(V_REG, rs));
    }
    dag.node(V_MODREG, regs)
}

fn build_ctx(
    dag: &mut Dag,
    bitness: u32,
    kind: usize,
    order: &[usize],
    a: &mut [usize; NVARS],
) -> NodeRef {
    if order.is_empty() {
        return modrm_dag(dag, bitness, kind, a);
    }
    let v = order[0];
    let mut kids = vec![];
    for x in 0..DOMAIN[v] {
        a[v] = x;
        kids.push(build_ctx(dag, bitness, kind, &order[1..], a));
    }
    a[v] = 0;
    dag.node(v, kids)
}

fn ctx_order(bitness: u32, kind: usize) -> Vec<usize> {
    if kind < K_VEX {
        let mut o = vec![V_REP, V_P66];
        if bitness == 64 {
            o.extend([V_W, V_REXR, V_REXX, V_REXB]);
        }
        o.push(V_LOCK);
        o.push(V_P67);
        o
    } else if kind < K_EVEX {
        let mut o = vec![V_PP, V_W, V_L, V_VVVV0, V_P67];
        if bitness == 64 {
            o.extend([V_REXR, V_REXX, V_REXB]);
        }
        o
    } else {
        let mut o = vec![V_PP, V_W, V_LL, V_B, V_Z, V_AAA0, V_VVVV0, V_VP];
        if bitness == 64 {
            o.extend([V_REXR, V_REXX, V_REXB, V_RP]);
        }
        o
    }
}

fn build_root(bitness: u32, kind: usize) -> (Dag, NodeRef) {
    let mut dag = Dag::new();
    if kind == K_EVEX + 3 || kind == K_EVEX + 6 {
        let l = dag.leaf(0);
        return (dag, l);
    }
    let order = ctx_order(bitness, kind);
    let mut a = [0usize; NVARS];
    a[V_SIBIDX] = 4;
    let mut kids = vec![];
    for op in 0..256 {
        a[V_OPCODE] = op;
        kids.push(build_ctx(&mut dag, bitness, kind, &order, &mut a));
    }
    let r = dag.node(V_OPCODE, kids);
    (dag, r)
}

fn import(src: &Dag, r: NodeRef, dst: &mut Dag, memo: &mut HashMap<NodeRef, NodeRef>) -> NodeRef {
    if let Some(x) = memo.get(&r) {
        return *x;
    }
    let out = if r.0 & LEAF_BIT != 0 {
        dst.leaf(src.outcomes[(r.0 & !LEAF_BIT) as usize])
    } else {
        let (var, kids) = &src.nodes[r.0 as usize];
        let nk: Vec<NodeRef> = kids.iter().map(|k| import(src, *k, dst, memo)).collect();
        dst.node(*var, nk)
    };
    memo.insert(r, out);
    out
}

fn build() -> (Dag, Vec<NodeRef>) {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let jobs: Vec<(usize, usize)> = (0..3)
        .flat_map(|bi| (0..NKINDS).map(move |k| (bi, k)))
        .collect();
    let next = AtomicUsize::new(0);
    // Longest first: 64-bit EVEX.
    let mut order: Vec<usize> = (0..jobs.len()).collect();
    order.sort_by_key(|i| {
        std::cmp::Reverse(if jobs[*i].1 >= K_EVEX && jobs[*i].0 == 2 {
            3
        } else if jobs[*i].1 >= K_EVEX {
            2
        } else {
            1
        })
    });
    let results: Mutex<Vec<Option<(Dag, NodeRef)>>> =
        Mutex::new((0..jobs.len()).map(|_| None).collect());
    let nthreads = std::thread::available_parallelism().map_or(4, |n| n.get());
    std::thread::scope(|sc| {
        for _ in 0..nthreads {
            sc.spawn(|| {
                loop {
                    let i = next.fetch_add(1, Ordering::SeqCst);
                    if i >= order.len() {
                        break;
                    }
                    let j = order[i];
                    let (bi, kind) = jobs[j];
                    let r = build_root(BITNESS[bi], kind);
                    eprintln!(
                        "done bitness {} kind {kind}: {} nodes",
                        BITNESS[bi],
                        r.0.nodes.len()
                    );
                    results.lock().unwrap()[j] = Some(r);
                }
            });
        }
    });
    let mut dag = Dag::new();
    let mut roots = vec![];
    for r in results.into_inner().unwrap() {
        let (d, root) = r.unwrap();
        let mut memo = HashMap::new();
        roots.push(import(&d, root, &mut dag, &mut memo));
    }
    eprintln!(
        "merged: nodes {} children {} outcomes {}",
        dag.nodes.len(),
        dag.nodes.iter().map(|n| n.1.len()).sum::<usize>(),
        dag.outcomes.len()
    );
    (dag, roots)
}

fn d3now_set() -> [bool; 256] {
    let mut s = [false; 256];
    for x in 0..256 {
        let b = [
            0x0F, 0x0F, 0xC0, x as u8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0,
        ];
        let r = eval(&b, 64);
        s[x] = r.valid;
    }
    s
}

fn emit_array(out: &mut String, name: &str, words: &[u64]) {
    use std::fmt::Write;
    writeln!(out, "const {name}: [u64; {}] = [", words.len()).unwrap();
    let mut line = String::from("   ");
    for w in words {
        let item = format!(" {w},");
        if line.len() + item.len() > 100 {
            writeln!(out, "{line}").unwrap();
            line = String::from("   ");
        }
        line.push_str(&item);
    }
    if line.len() > 3 {
        writeln!(out, "{line}").unwrap();
    }
    writeln!(out, "];").unwrap();
}

fn emit(dag: &Dag, roots: &[NodeRef]) -> String {
    let enc = |r: NodeRef| -> u64 {
        if r.0 & LEAF_BIT != 0 {
            0x8000 | (r.0 & !LEAF_BIT) as u64
        } else {
            assert!(r.0 < 0x8000);
            r.0 as u64
        }
    };
    let mut nodes = vec![];
    let mut children: Vec<u64> = vec![];
    for (var, kids) in &dag.nodes {
        nodes.push(*var as u64 | ((children.len() as u64) << 8));
        for k in kids {
            children.push(enc(*k));
        }
    }
    let pack = |v: &[u64]| -> Vec<u64> {
        v.chunks(4)
            .map(|c| {
                c.iter()
                    .enumerate()
                    .fold(0u64, |a, (i, x)| a | (x << (16 * i)))
            })
            .collect()
    };
    let rootv: Vec<u64> = roots.iter().map(|r| enc(*r)).collect();
    let mut d3 = [0u64; 4];
    let set = d3now_set();
    for x in 0..256 {
        if set[x] {
            d3[x >> 6] |= 1 << (x & 63);
        }
    }
    let mut out = String::new();
    out.push_str("// @generated by crates/vesper-oracles/src/bin/x86_tables.rs; do not edit.\n");
    emit_array(&mut out, "NODES", &nodes);
    emit_array(&mut out, "CHILDREN", &pack(&children));
    emit_array(&mut out, "ROOTS", &pack(&rootv));
    emit_array(&mut out, "OUTCOMES", &dag.outcomes);
    emit_array(&mut out, "D3NOW", &d3);
    use std::fmt::Write;
    let child_words = pack(&children).len();
    let root_words = pack(&rootv).len();
    writeln!(
        out,
        "\n// Node `i`: the tested variable in the low byte, the offset of its children above."
    )
    .unwrap();
    writeln!(
        out,
        "pub fn node_word(i: u64) -> u64 {{\n    if i < {} {{ NODES[i] }} else {{ 0 }}\n}}",
        nodes.len()
    )
    .unwrap();
    writeln!(
        out,
        "\n// Entry `i` of CHILDREN: a node index, or 32768 + an outcome index."
    )
    .unwrap();
    writeln!(out, "pub fn child_entry(i: u64) -> u64 {{\n    let k = i >> 2;\n    let w = if k < {child_words} {{ CHILDREN[k] }} else {{ 0 }};\n    wrapping_shr_u64(w, wrapping_u32(wrapping_mul(i & 3, 16))) & 65535\n}}").unwrap();
    writeln!(
        out,
        "\n// The root entry of a bitness and root kind (index bitness * 17 + kind)."
    )
    .unwrap();
    writeln!(out, "pub fn root_entry(i: u64) -> u64 {{\n    let k = i >> 2;\n    let w = if k < {root_words} {{ ROOTS[k] }} else {{ 0 }};\n    wrapping_shr_u64(w, wrapping_u32(wrapping_mul(i & 3, 16))) & 65535\n}}").unwrap();
    writeln!(
        out,
        "\npub fn outcome_word(i: u64) -> u64 {{\n    if i < {} {{ OUTCOMES[i] }} else {{ 0 }}\n}}",
        dag.outcomes.len()
    )
    .unwrap();
    writeln!(out, "\n// Whether `b` is a valid 3DNow! suffix byte.").unwrap();
    writeln!(out, "pub fn d3now_valid(b: u64) -> bool {{\n    let k = b >> 6;\n    if k < 4 {{\n        (wrapping_shr_u64(D3NOW[k], wrapping_u32(b & 63)) & 1) == 1\n    }} else {{\n        false\n    }}\n}}").unwrap();
    out
}

fn main() {
    let out_dir = std::env::args()
        .nth(1)
        .expect("usage: x86_tables <out-dir>");
    let (dag, roots) = build();
    let path = std::path::Path::new(&out_dir).join("x86_tables.ves");
    std::fs::write(&path, emit(&dag, &roots)).expect("write x86_tables.ves");
    eprintln!("wrote {}", path.display());
}
