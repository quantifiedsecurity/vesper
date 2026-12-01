//! The port build's side of the boundary (`cfg(vesper_port)`): the names the
//! generated binding (`port/binding.rs`) uses for the Vesper types, and the
//! conversions between the crate's public types and the port's.
//!
//! Most Vesper types have the crate's own layout and field names, so they
//! are the crate's types under the binding's names. Four differ: the port
//! numbers registers with a plain `u8` where the crate has [`Reg`]
//! (`PortInsn`, `PortOperand`), names the reserved field of a
//! `DecodeError` by number (`PortDecodeError`), holds a MAC address as
//! the low 48 bits of a word (`PortEthWire`), and renames `MapKind::Array`
//! (`PortMapKind`).

#![allow(non_camel_case_types)]

pub(crate) use crate::port_binding as ffi;

/// The first word of most port results: success, an error (the words
/// after it say which), or a decode error of the program (variant,
/// position, field).
pub(crate) const RESULT_OK: u64 = 0;
pub(crate) const RESULT_ERR: u64 = 1;
pub(crate) const RESULT_DECODE_ERR: u64 = 2;
/// Where a result's payload starts, after its status word.
pub(crate) const RESULT_PAYLOAD_AT: usize = 1;

use crate::insn::{self, AluOp, AtomicOp, CallTarget, Endian, Imm64, JmpOp, RawInsn, Reg, Size};
use crate::program::MapKind;
use crate::wire::{EthIpv4TcpWire, WireError};

pub use crate::insn::{
    AluOp as vesper__ebpf__insn__AluOp, AtomicOp as vesper__ebpf__insn__AtomicOp,
    CallTarget as vesper__ebpf__insn__CallTarget, Endian as vesper__ebpf__insn__Endian,
    Imm64 as vesper__ebpf__insn__Imm64, JmpOp as vesper__ebpf__insn__JmpOp,
    RawInsn as vesper__ebpf__insn__RawInsn, Size as vesper__ebpf__insn__Size,
};
pub use crate::program::ProgramType as vesper__ebpf__program__ProgramType;
pub use crate::scalar::{
    Scalar as vesper__ebpf__scalar__Scalar, Tnum as vesper__ebpf__scalar__Tnum,
};
pub use crate::wire::{
    SynDropAlertWire as vesper__ebpf__wire__SynDropAlertWire,
    WireError as vesper__ebpf__wire__WireError,
};
pub use PortDecision as vesper__ebpf__mitigator__Decision;
pub use PortDecodeError as vesper__ebpf__insn__DecodeError;
pub use PortEncoded as vesper__ebpf__insn__Encoded;
pub use PortEthWire as vesper__ebpf__wire__EthIpv4TcpWire;
pub use PortInsn as vesper__ebpf__insn__Insn;
pub use PortMapKind as vesper__ebpf__program__MapKind;
pub use PortOperand as vesper__ebpf__insn__Operand;
pub use PortVerifierWord as vesper__ebpf__verifier__R;

/// The port verifier's register or stack-slot word: Rust only holds these
/// inside the reused verifier pools and never reads them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortVerifierWord {
    pub tag: u64,
    pub x: u64,
    pub y: u64,
    pub z: u64,
    pub off: i64,
    pub var: crate::scalar::Scalar,
}

/// `program::MapKind` with `ArrayMap` for `Array`: Vesper enum variants
/// share one namespace in a package world, and `@vesper/serde::Kind` has an
/// `Array` too (#2074).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortMapKind {
    Hash,
    ArrayMap,
    PerCpuHash,
    PerCpuArray,
    LruHash,
    RingBuf,
    ProgArray,
}

impl From<MapKind> for PortMapKind {
    fn from(k: MapKind) -> Self {
        match k {
            MapKind::Hash => PortMapKind::Hash,
            MapKind::Array => PortMapKind::ArrayMap,
            MapKind::PerCpuHash => PortMapKind::PerCpuHash,
            MapKind::PerCpuArray => PortMapKind::PerCpuArray,
            MapKind::LruHash => PortMapKind::LruHash,
            MapKind::RingBuf => PortMapKind::RingBuf,
            MapKind::ProgArray => PortMapKind::ProgArray,
        }
    }
}

impl From<PortMapKind> for MapKind {
    fn from(k: PortMapKind) -> Self {
        match k {
            PortMapKind::Hash => MapKind::Hash,
            PortMapKind::ArrayMap => MapKind::Array,
            PortMapKind::PerCpuHash => MapKind::PerCpuHash,
            PortMapKind::PerCpuArray => MapKind::PerCpuArray,
            PortMapKind::LruHash => MapKind::LruHash,
            PortMapKind::RingBuf => MapKind::RingBuf,
            PortMapKind::ProgArray => MapKind::ProgArray,
        }
    }
}

/// `insn::Operand` with a register number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortOperand {
    Reg(u8),
    Imm(i32),
}

/// `insn::Insn` with register numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortInsn {
    Alu {
        wide: bool,
        op: AluOp,
        dst: u8,
        src: PortOperand,
    },
    Endian {
        kind: Endian,
        bits: u8,
        dst: u8,
    },
    Ja {
        off: i32,
    },
    Jcond {
        wide: bool,
        op: JmpOp,
        dst: u8,
        src: PortOperand,
        off: i16,
    },
    Call(CallTarget),
    Exit,
    LdImm64 {
        dst: u8,
        imm: Imm64,
    },
    Ldx {
        size: Size,
        dst: u8,
        src: u8,
        off: i16,
        sign_extend: bool,
    },
    St {
        size: Size,
        dst: u8,
        off: i16,
        imm: i32,
    },
    Stx {
        size: Size,
        dst: u8,
        src: u8,
        off: i16,
    },
    Atomic {
        size: Size,
        op: AtomicOp,
        dst: u8,
        src: u8,
        off: i16,
    },
    LdLegacy {
        size: Size,
        indirect: bool,
        src: u8,
        imm: i32,
    },
}

/// `insn::DecodeError` with the reserved field by number (0 dst, 1 src,
/// 2 off, 3 imm).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PortDecodeError {
    TruncatedProgram { len: usize },
    BadRegister { pc: usize, reg: u8 },
    InvalidOpcode { pc: usize, code: u8 },
    ReservedFieldSet { pc: usize, field: u8 },
    BrokenLdImm64 { pc: usize },
}

/// One or two encoded slots.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortEncoded {
    pub n: u64,
    pub lo: RawInsn,
    pub hi: RawInsn,
}

/// The reference model's decision (`mitigator::reference_decision`): the
/// `XdpAction` code, and the source's new counter when the packet counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortDecision {
    pub action: u64,
    pub counted: bool,
    pub count: u64,
}

/// `wire::EthIpv4TcpWire` with each MAC address in the low 48 bits of a
/// word, first byte most significant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PortEthWire {
    pub dst_mac: u64,
    pub src_mac: u64,
    pub ether_type: u16,
    pub ver_ihl: u8,
    pub tos: u8,
    pub total_len: u16,
    pub ident: u16,
    pub frag_off: u16,
    pub ttl: u8,
    pub proto: u8,
    pub ip_checksum: u16,
    pub src_ipv4: u32,
    pub dst_ipv4: u32,
    pub src_port: u16,
    pub dst_port: u16,
    pub seq_num: u32,
    pub ack_num: u32,
    pub data_offset_flags: u16,
    pub window_size: u16,
    pub tcp_checksum: u16,
    pub urgent_ptr: u16,
}

// The port checks every register number it decodes, and the crate's
// registers are in range by construction.
fn reg(n: u8) -> Reg {
    Reg::new(n).expect("the port decodes registers 0..=10 only")
}

fn operand(o: PortOperand) -> insn::Operand {
    match o {
        PortOperand::Reg(r) => insn::Operand::Reg(reg(r)),
        PortOperand::Imm(i) => insn::Operand::Imm(i),
    }
}

fn port_operand(o: insn::Operand) -> PortOperand {
    match o {
        insn::Operand::Reg(r) => PortOperand::Reg(r.num()),
        insn::Operand::Imm(i) => PortOperand::Imm(i),
    }
}

impl From<PortInsn> for insn::Insn {
    fn from(i: PortInsn) -> Self {
        use insn::Insn as I;
        match i {
            PortInsn::Alu { wide, op, dst, src } => I::Alu {
                wide,
                op,
                dst: reg(dst),
                src: operand(src),
            },
            PortInsn::Endian { kind, bits, dst } => I::Endian {
                kind,
                bits,
                dst: reg(dst),
            },
            PortInsn::Ja { off } => I::Ja { off },
            PortInsn::Jcond {
                wide,
                op,
                dst,
                src,
                off,
            } => I::Jcond {
                wide,
                op,
                dst: reg(dst),
                src: operand(src),
                off,
            },
            PortInsn::Call(t) => I::Call(t),
            PortInsn::Exit => I::Exit,
            PortInsn::LdImm64 { dst, imm } => I::LdImm64 { dst: reg(dst), imm },
            PortInsn::Ldx {
                size,
                dst,
                src,
                off,
                sign_extend,
            } => I::Ldx {
                size,
                dst: reg(dst),
                src: reg(src),
                off,
                sign_extend,
            },
            PortInsn::St {
                size,
                dst,
                off,
                imm,
            } => I::St {
                size,
                dst: reg(dst),
                off,
                imm,
            },
            PortInsn::Stx {
                size,
                dst,
                src,
                off,
            } => I::Stx {
                size,
                dst: reg(dst),
                src: reg(src),
                off,
            },
            PortInsn::Atomic {
                size,
                op,
                dst,
                src,
                off,
            } => I::Atomic {
                size,
                op,
                dst: reg(dst),
                src: reg(src),
                off,
            },
            PortInsn::LdLegacy {
                size,
                indirect,
                src,
                imm,
            } => I::LdLegacy {
                size,
                indirect,
                src: reg(src),
                imm,
            },
        }
    }
}

impl From<&insn::Insn> for PortInsn {
    fn from(i: &insn::Insn) -> Self {
        use insn::Insn as I;
        match *i {
            I::Alu { wide, op, dst, src } => PortInsn::Alu {
                wide,
                op,
                dst: dst.num(),
                src: port_operand(src),
            },
            I::Endian { kind, bits, dst } => PortInsn::Endian {
                kind,
                bits,
                dst: dst.num(),
            },
            I::Ja { off } => PortInsn::Ja { off },
            I::Jcond {
                wide,
                op,
                dst,
                src,
                off,
            } => PortInsn::Jcond {
                wide,
                op,
                dst: dst.num(),
                src: port_operand(src),
                off,
            },
            I::Call(t) => PortInsn::Call(t),
            I::Exit => PortInsn::Exit,
            I::LdImm64 { dst, imm } => PortInsn::LdImm64 {
                dst: dst.num(),
                imm,
            },
            I::Ldx {
                size,
                dst,
                src,
                off,
                sign_extend,
            } => PortInsn::Ldx {
                size,
                dst: dst.num(),
                src: src.num(),
                off,
                sign_extend,
            },
            I::St {
                size,
                dst,
                off,
                imm,
            } => PortInsn::St {
                size,
                dst: dst.num(),
                off,
                imm,
            },
            I::Stx {
                size,
                dst,
                src,
                off,
            } => PortInsn::Stx {
                size,
                dst: dst.num(),
                src: src.num(),
                off,
            },
            I::Atomic {
                size,
                op,
                dst,
                src,
                off,
            } => PortInsn::Atomic {
                size,
                op,
                dst: dst.num(),
                src: src.num(),
                off,
            },
            I::LdLegacy {
                size,
                indirect,
                src,
                imm,
            } => PortInsn::LdLegacy {
                size,
                indirect,
                src: src.num(),
                imm,
            },
        }
    }
}

impl PortDecodeError {
    /// The port verifier's decode error words: variant (as declared), the
    /// position or length, and the register, code or field number.
    fn from_words(variant: u64, a: usize, b: u8) -> Self {
        match variant {
            0 => PortDecodeError::TruncatedProgram { len: a },
            1 => PortDecodeError::BadRegister { pc: a, reg: b },
            2 => PortDecodeError::InvalidOpcode { pc: a, code: b },
            3 => PortDecodeError::ReservedFieldSet { pc: a, field: b },
            _ => PortDecodeError::BrokenLdImm64 { pc: a },
        }
    }
}

/// The reserved fields of a slot, by the port's field number.
const RESERVED_FIELDS: [&str; 4] = ["dst", "src", "off", "imm"];

impl From<PortDecodeError> for insn::DecodeError {
    fn from(e: PortDecodeError) -> Self {
        use insn::DecodeError as D;
        match e {
            PortDecodeError::TruncatedProgram { len } => D::TruncatedProgram { len },
            PortDecodeError::BadRegister { pc, reg } => D::BadRegister { pc, reg },
            PortDecodeError::InvalidOpcode { pc, code } => D::InvalidOpcode { pc, code },
            PortDecodeError::ReservedFieldSet { pc, field } => D::ReservedFieldSet {
                pc,
                field: RESERVED_FIELDS[usize::from(field) % RESERVED_FIELDS.len()],
            },
            PortDecodeError::BrokenLdImm64 { pc } => D::BrokenLdImm64 { pc },
        }
    }
}

// insn.rs

pub(crate) fn decode(slots: &[RawInsn], pc: usize) -> Result<insn::Insn, insn::DecodeError> {
    let at = |i: usize| slots.get(i).copied().unwrap_or_default();
    let hi = pc.checked_add(1).map_or(RawInsn::default(), at);
    ffi::insn_decode(pc, slots.len(), at(pc), hi)
        .map(insn::Insn::from)
        .map_err(insn::DecodeError::from)
}

pub(crate) fn decode_all(slots: &[RawInsn]) -> Result<Vec<Option<insn::Insn>>, insn::DecodeError> {
    let decoded = ffi::insn_decode_all(slots).map_err(insn::DecodeError::from)?;
    let mut out = Vec::with_capacity(slots.len());
    for i in decoded {
        let wide = matches!(i, PortInsn::LdImm64 { .. });
        out.push(Some(insn::Insn::from(i)));
        if wide {
            out.push(None);
        }
    }
    Ok(out)
}

pub(crate) fn encode(i: &insn::Insn) -> Vec<RawInsn> {
    let e = ffi::insn_encode(PortInsn::from(i));
    if e.n == insn::LD_IMM64_SLOTS as u64 {
        vec![e.lo, e.hi]
    } else {
        vec![e.lo]
    }
}

pub(crate) fn slots_from_bytes(bytes: &[u8]) -> Result<Vec<RawInsn>, insn::DecodeError> {
    ffi::insn_slots_from_bytes(bytes).map_err(insn::DecodeError::from)
}

// wire.rs

use crate::wire::ETH_ALEN;

fn mac_word(m: [u8; ETH_ALEN]) -> u64 {
    m.iter().fold(0, |w, &b| (w << u8::BITS) | u64::from(b))
}

fn mac_bytes(w: u64) -> [u8; ETH_ALEN] {
    let b = w.to_be_bytes();
    b[b.len() - ETH_ALEN..]
        .try_into()
        .expect("a MAC address is the low bytes of a word")
}

pub(crate) fn eth_encode(w: &EthIpv4TcpWire) -> Vec<u8> {
    use crate::wire::WireFrame;
    let mut out = [0; EthIpv4TcpWire::SIZE];
    let w = PortEthWire {
        dst_mac: mac_word(w.dst_mac),
        src_mac: mac_word(w.src_mac),
        ether_type: w.ether_type,
        ver_ihl: w.ver_ihl,
        tos: w.tos,
        total_len: w.total_len,
        ident: w.ident,
        frag_off: w.frag_off,
        ttl: w.ttl,
        proto: w.proto,
        ip_checksum: w.ip_checksum,
        src_ipv4: w.src_ipv4,
        dst_ipv4: w.dst_ipv4,
        src_port: w.src_port,
        dst_port: w.dst_port,
        seq_num: w.seq_num,
        ack_num: w.ack_num,
        data_offset_flags: w.data_offset_flags,
        window_size: w.window_size,
        tcp_checksum: w.tcp_checksum,
        urgent_ptr: w.urgent_ptr,
    };
    ffi::wire_eth_encode_into(w, &mut out);
    out.to_vec()
}

pub(crate) fn eth_decode(b: &[u8]) -> Result<EthIpv4TcpWire, WireError> {
    let w = ffi::wire_eth_decode(b)?;
    Ok(EthIpv4TcpWire {
        dst_mac: mac_bytes(w.dst_mac),
        src_mac: mac_bytes(w.src_mac),
        ether_type: w.ether_type,
        ver_ihl: w.ver_ihl,
        tos: w.tos,
        total_len: w.total_len,
        ident: w.ident,
        frag_off: w.frag_off,
        ttl: w.ttl,
        proto: w.proto,
        ip_checksum: w.ip_checksum,
        src_ipv4: w.src_ipv4,
        dst_ipv4: w.dst_ipv4,
        src_port: w.src_port,
        dst_port: w.dst_port,
        seq_num: w.seq_num,
        ack_num: w.ack_num,
        data_offset_flags: w.data_offset_flags,
        window_size: w.window_size,
        tcp_checksum: w.tcp_checksum,
        urgent_ptr: w.urgent_ptr,
    })
}

// program.rs

/// `MapDef::validate`'s message for the port's rule number.
pub(crate) fn map_validate(def: &crate::program::MapDef) -> Result<(), String> {
    let rule = ffi::program_map_validate(
        &def.name,
        def.kind.into(),
        def.key_size,
        def.value_size,
        def.max_entries,
    );
    Err(match rule {
        RESULT_OK => return Ok(()),
        1 => format!("map name {:?} must be 1..=15 ASCII bytes", def.name),
        2 => "ringbuf key and value size must be 0".into(),
        3 => "ringbuf size must be a power of two >= 4096".into(),
        4 => "max_entries and value_size must be nonzero".into(),
        5 => "array maps have 4-byte keys".into(),
        6 => "program arrays have 4-byte values".into(),
        7 => "key size must be 1..=512".into(),
        _ => "value size too large".into(),
    })
}

// callgraph.rs

pub(crate) fn check_stack(
    g: &crate::callgraph::CallGraph,
    root: crate::callgraph::FnId,
    limit: u32,
    max_frames: usize,
) -> Result<u32, crate::callgraph::StackError> {
    use crate::callgraph::{FnId, StackError};
    let ids: Vec<u64> = g.functions.iter().map(|n| u64::from(n.id.0)).collect();
    let frames: Vec<u32> = g.functions.iter().map(|n| n.frame_bytes).collect();
    let calls: Vec<u64> = g
        .calls
        .iter()
        .flat_map(|(a, b)| [u64::from(a.0), u64::from(b.0)])
        .collect();
    let indirect: Vec<u64> = g.indirect.iter().map(|f| u64::from(f.0)).collect();
    let out = ffi::callgraph_check_stack(
        &ids,
        &frames,
        &calls,
        &indirect,
        u64::from(root.0),
        limit,
        max_frames as u64,
    );
    // The outcome, then the byte count or function id, then the path.
    const VALUE_AT: usize = 1;
    const PATH_AT: usize = 2;
    // Every id and byte count the port returns came from a u32.
    let id = |w: u64| FnId(w as u32);
    let path = || out[PATH_AT..].iter().map(|&w| id(w)).collect::<Vec<_>>();
    match out[0] {
        RESULT_OK => Ok(out[VALUE_AT] as u32),
        1 => Err(StackError::Exceeded {
            bytes: out[VALUE_AT] as u32,
            path: path(),
        }),
        2 => Err(StackError::Recursion { path: path() }),
        3 => Err(StackError::TooDeep { path: path() }),
        4 => Err(StackError::UnknownFunction(id(out[VALUE_AT]))),
        _ => Err(StackError::IndirectCall(id(out[VALUE_AT]))),
    }
}

/// Every rule the verifier reports, so the port's rule text maps back to
/// the crate's `&'static str`.
const RULES: &[&str] = &[
    "alu.div_by_zero",
    "alu.invalid_shift",
    "alu.packet_var_too_large",
    "alu.pointer_arith",
    "alu.pointer_offset",
    "alu.stack_var_offset",
    "atomic.invalid_target",
    "atomic.misaligned",
    "atomic.pointer_operand",
    "call.arg_type",
    "call.depth",
    "call.graph",
    "call.helper_not_allowed",
    "call.kfunc_unknown",
    "call.kfunc_unsupported",
    "call.recursion",
    "call.tail_call_ref",
    "call.tail_call_subprogs",
    "call.unknown_helper",
    "cfg.cross_subprog_jump",
    "cfg.empty",
    "cfg.fallthrough",
    "cfg.jump_into_ld_imm64",
    "cfg.jump_out_of_range",
    "cfg.too_large",
    "cfg.unreachable",
    "complexity.limit",
    "decode.invalid",
    "exit.callback_ret",
    "exit.r0_not_scalar",
    "exit.stack_ptr_escape",
    "insn.unsupported",
    "internal.no_successor",
    "jmp.pointer_compare",
    "kfunc.arg_type",
    "kfunc.irq_order",
    "kfunc.license",
    "kfunc.preempt_region",
    "kfunc.rcu_nested",
    "kfunc.region",
    "kfunc.slot_in_use",
    "kfunc.unbalanced",
    "ld_imm64.bad_func",
    "ld_imm64.bad_map",
    "loop.unbounded",
    "loop.widened_precise",
    "map.invalid",
    "mem.ctx_invalid_access",
    "mem.ctx_st_imm",
    "mem.ctx_write",
    "mem.invalid_pointer",
    "mem.kfunc_object",
    "mem.map_value_out_of_bounds",
    "mem.null_arith",
    "mem.null_deref",
    "mem.packet_out_of_range",
    "mem.pointer_leak",
    "mem.pointer_partial_fill",
    "mem.pointer_partial_spill",
    "mem.rdonly_out_of_bounds",
    "mem.rdonly_write",
    "mem.ringbuf_out_of_bounds",
    "mem.stack_misaligned",
    "mem.stack_out_of_bounds",
    "mem.uninit_stack_read",
    "mem.unsupported_target",
    "prog.unsupported_type",
    "ref.leak",
    "ref.release_invalid",
    "ref.release_offset",
    "reg.uninit_read",
    "reg.write_fp",
    "stack.limit",
];

/// The kfuncs the verifier models, by the code the port matches on.
const VERIFIER_KFUNCS: &[&str] = &[
    "bpf_preempt_disable",
    "bpf_preempt_enable",
    "bpf_rcu_read_lock",
    "bpf_rcu_read_unlock",
    "bpf_local_irq_save",
    "bpf_local_irq_restore",
    "bpf_iter_num_new",
    "bpf_iter_num_next",
    "bpf_iter_num_destroy",
];

fn rule(text: &[u8]) -> &'static str {
    RULES
        .iter()
        .copied()
        .find(|r| r.as_bytes() == text)
        .unwrap_or_else(|| {
            panic!(
                "verifier rule {:?} is not in RULES",
                String::from_utf8_lossy(text)
            )
        })
}

/// Words per map (kernel type, key size, value size, max entries, name
/// offset and length) and per kfunc reference (slot, code, name offset
/// and length) in the port verifier's input.
const VERIFY_MAP_WORDS: usize = 6;
const VERIFY_KFUNC_WORDS: usize = 4;

/// The port verifier's result words after the status: for an error the
/// instruction (or [`verify::NO_INSN`]); for a decode error its variant,
/// position and detail; for an accepted program its counters, the
/// subprogram count, then (entry slot, stack depth) per subprogram and
/// the call-graph edges as (caller, callee) index pairs.
mod verify {
    pub(super) const INSN: usize = 1;
    pub(super) const NO_INSN: u64 = u64::MAX;
    pub(super) const DECODE_VARIANT: usize = 1;
    pub(super) const DECODE_AT: usize = 2;
    pub(super) const DECODE_DETAIL: usize = 3;
    pub(super) const INSNS_PROCESSED: usize = 1;
    pub(super) const STATES_STORED: usize = 2;
    pub(super) const PATHS_COMPLETED: usize = 3;
    pub(super) const PRUNED: usize = 4;
    pub(super) const WIDENINGS: usize = 5;
    pub(super) const WORST_STACK: usize = 6;
    pub(super) const SUBPROGS: usize = 7;
    pub(super) const SUBPROG_STACK_AT: usize = 8;
    /// Words per (entry slot, stack depth) and per call-graph edge.
    pub(super) const PAIR_WORDS: usize = 2;
}

/// `verifier::verify`: the program-type and map checks of `Verifier::new`
/// here, the rest in the port. The program crosses as its slots plus words
/// for the maps (kernel type, key, value, max entries, name range) and
/// kfunc references (slot, code, name range) over one text pool.
pub(crate) fn verify(
    prog: &crate::program::Program,
    policy: &crate::verifier::VerifierPolicy,
) -> Result<crate::verifier::VerifyReport, crate::verifier::VerifyError> {
    use crate::callgraph::{CallGraph, FnId, FnNode};
    use crate::verifier::{PT_REGS_SIZE, VerifyError, VerifyReport};

    if prog.prog_type == crate::program::ProgramType::Kprobe && PT_REGS_SIZE == 0 {
        return Err(VerifyError {
            insn: None,
            rule: "prog.unsupported_type",
            message: "kprobe programs: the pt_regs layout of this architecture is unknown".into(),
        });
    }
    for m in &prog.maps {
        m.validate().map_err(|e| VerifyError {
            insn: None,
            rule: "map.invalid",
            message: format!("map {}: {e}", m.name),
        })?;
    }
    let mut text = Vec::new();
    let mut maps = Vec::with_capacity(prog.maps.len() * VERIFY_MAP_WORDS);
    for m in &prog.maps {
        maps.extend([
            u64::from(m.kind.kernel_type()),
            u64::from(m.key_size),
            u64::from(m.value_size),
            u64::from(m.max_entries),
            text.len() as u64,
            m.name.len() as u64,
        ]);
        text.extend_from_slice(m.name.as_bytes());
    }
    let mut kfuncs = Vec::with_capacity(prog.kfuncs.len() * VERIFY_KFUNC_WORDS);
    for k in &prog.kfuncs {
        let code = VERIFIER_KFUNCS
            .iter()
            .position(|n| *n == k.name)
            .unwrap_or(VERIFIER_KFUNCS.len());
        kfuncs.extend([
            k.slot as u64,
            code as u64,
            text.len() as u64,
            k.name.len() as u64,
        ]);
        text.extend_from_slice(k.name.as_bytes());
    }
    thread_local! {
        // The verifier's record pools, reused between runs on this thread.
        static POOLS: std::cell::RefCell<Option<ffi::vesper__ebpf__verifier__Pools>> =
            const { std::cell::RefCell::new(None) };
    }
    let mut pools = POOLS
        .with(|p| p.borrow_mut().take())
        .unwrap_or_else(ffi::verifier_new_pools);
    let out = ffi::verifier_verify(
        &prog.insns,
        prog.prog_type,
        i64::from(PT_REGS_SIZE),
        crate::helpers::gpl_compatible(&prog.license),
        &maps,
        &kfuncs,
        &text,
        policy.max_insns_processed,
        policy.max_states_per_insn as u64,
        policy.widen_loops,
        &mut pools,
    );
    POOLS.with(|p| *p.borrow_mut() = Some(pools));
    let out = out.as_ref();
    let w = out.words().to_vec();
    match w[0] {
        RESULT_ERR => Err(VerifyError {
            insn: (w[verify::INSN] != verify::NO_INSN).then_some(w[verify::INSN] as usize),
            rule: rule(&out.rule().to_vec()),
            message: String::from_utf8(out.msg().to_vec()).expect("ASCII message"),
        }),
        RESULT_DECODE_ERR => {
            let e = PortDecodeError::from_words(
                w[verify::DECODE_VARIANT],
                w[verify::DECODE_AT] as usize,
                w[verify::DECODE_DETAIL] as u8,
            );
            let pc = match e {
                PortDecodeError::TruncatedProgram { .. } => None,
                PortDecodeError::BadRegister { pc, .. }
                | PortDecodeError::InvalidOpcode { pc, .. }
                | PortDecodeError::ReservedFieldSet { pc, .. }
                | PortDecodeError::BrokenLdImm64 { pc } => Some(pc),
            };
            Err(VerifyError {
                insn: pc,
                rule: "decode.invalid",
                message: insn::DecodeError::from(e).to_string(),
            })
        }
        _ => {
            let nsub = w[verify::SUBPROGS] as usize;
            let stack_end = verify::SUBPROG_STACK_AT + verify::PAIR_WORDS * nsub;
            let subprog_stack: Vec<(usize, u32)> = w[verify::SUBPROG_STACK_AT..stack_end]
                .as_chunks::<{ verify::PAIR_WORDS }>()
                .0
                .iter()
                .map(|&[start, depth]| (start as usize, depth as u32))
                .collect();
            let mut graph = CallGraph::default();
            for (i, &(start, depth)) in subprog_stack.iter().enumerate() {
                let name = prog
                    .functions
                    .iter()
                    .find(|(_, e)| *e == start)
                    .map(|(n, _)| n.clone())
                    .unwrap_or_else(|| {
                        if i == 0 {
                            prog.name.clone()
                        } else {
                            format!("subprog_{start}")
                        }
                    });
                graph.functions.push(FnNode {
                    id: FnId(i as u32),
                    name,
                    frame_bytes: crate::verifier::round_stack(depth),
                });
            }
            for &[from, to] in w[stack_end..].as_chunks::<{ verify::PAIR_WORDS }>().0 {
                graph.calls.push((FnId(from as u32), FnId(to as u32)));
            }
            Ok(VerifyReport {
                insns_processed: w[verify::INSNS_PROCESSED],
                states_stored: w[verify::STATES_STORED] as usize,
                paths_completed: w[verify::PATHS_COMPLETED],
                pruned: w[verify::PRUNED],
                subprog_stack,
                worst_stack: w[verify::WORST_STACK] as u32,
                call_graph: graph,
                widenings: w[verify::WIDENINGS],
            })
        }
    }
}

/// The interpreter's persistent state in the port's layout (the header of
/// `vesper/src/interp.ves`), held in the port's `Mach` handle between runs
/// with the main program's decoded code: a run changes it in place, and a
/// run of the same slots reuses the code without passing or decoding them.
pub(crate) struct InterpState {
    mach: ffi::vesper__ebpf__interp__Mach,
    /// The slots whose decoded code the handle holds (`Mach.cached`).
    code: Vec<RawInsn>,
}

impl InterpState {
    /// `Env::map_get` of a hash or array map.
    pub(crate) fn map_get(&self, map: usize, key: &[u8]) -> Option<Vec<u8>> {
        ffi::interp_map_has(&self.mach, map as u64, key)
            .then(|| ffi::interp_map_value(&self.mach, map as u64, key))
    }

    /// `Env::map_keys` of a hash or array map, sorted.
    pub(crate) fn map_keys(&self, map: usize) -> Vec<Vec<u8>> {
        let spans = ffi::interp_map_key_spans(&self.mach, map as u64);
        let m = self.mach.as_ref();
        let keys = m.i().keys().as_slice();
        let mut out: Vec<Vec<u8>> = spans
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[at, len]| keys[at as usize..(at + len) as usize].to_vec())
            .collect();
        out.sort();
        out
    }
}

impl Clone for InterpState {
    fn clone(&self) -> Self {
        InterpState {
            mach: ffi::interp_clone(&self.mach),
            code: self.code.clone(),
        }
    }
}

impl Default for InterpState {
    fn default() -> Self {
        interp_new_env(&[])
    }
}

impl std::fmt::Debug for InterpState {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let m = self.mach.as_ref();
        // words per region and per map entry in the port's tables
        const REGION_WORDS: usize = 8;
        const ENTRY_WORDS: usize = 4;
        f.debug_struct("InterpState")
            .field("regions", &(m.i().rt().as_slice().len() / REGION_WORDS))
            .field("entries", &(m.i().ent().as_slice().len() / ENTRY_WORDS))
            .field("bytes", &m.i().mem().as_slice().len())
            .finish()
    }
}

/// `interp::Env::new`: the state for maps of 7 words each.
pub(crate) fn interp_new_env(maps: &[u64]) -> InterpState {
    InterpState {
        mach: ffi::interp_new_env(maps),
        code: Vec::new(),
    }
}

/// One `interp::run` in the port: the result words and bytes. A decode
/// error or a bad input leaves the state as it was.
#[allow(clippy::too_many_arguments)]
pub(crate) fn interp_run(
    slots: &[RawInsn],
    kfuncs: &[u64],
    ptype: u64,
    input: u64,
    pkt: &[u8],
    ctx: &[u8],
    cfg: &[u64],
    maps: &[u64],
    nmain: u64,
    tails: (&[u64], &[RawInsn], &[u64]),
    state: &mut InterpState,
) -> (Vec<u64>, Vec<u8>) {
    let reuse = state.mach.as_ref().cached() && state.code == slots;
    ffi::interp_run(
        if reuse { &[] } else { slots },
        kfuncs,
        ptype,
        input,
        pkt,
        ctx,
        cfg,
        maps,
        nmain,
        tails.0,
        tails.1,
        tails.2,
        reuse,
        &mut state.mach,
    );
    let out = state.mach.as_ref();
    if !reuse && out.cached() {
        state.code = slots.to_vec();
    }
    (out.words().to_vec(), out.bytes().to_vec())
}

/// The decode error of the port's words (variant, position, field).
pub(crate) fn decode_error(variant: u64, a: u64, b: u64) -> insn::DecodeError {
    insn::DecodeError::from(PortDecodeError::from_words(variant, a as usize, b as u8))
}
