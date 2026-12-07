//! The §27.5 pre-flight abstract verifier.
//!
//! It models the parts of Linux `kernel/bpf/verifier.c` that decide whether
//! the programs this crate emits are safe, for privileged (`CAP_BPF`) XDP,
//! tc (`sched_cls`), tracepoint and kprobe programs:
//!
//! * a CFG pass: decodable instructions, in-range jumps that stay inside
//!   their subprogram and never land in the second slot of `LD_IMM64`, no
//!   unreachable instructions, no fall-through off a subprogram;
//! * per-register abstract types ([`RegType`]): scalars as tnum + unsigned
//!   and signed intervals, the XDP context, packet pointers whose accessible
//!   range is established only by comparisons against `data_end`, stack
//!   pointers, map pointers and map values (maybe-null until checked),
//!   ringbuf records and socket references;
//! * the 512-byte stack: per-byte initialisation, register spills and
//!   fills, and the worst-case sum of frame sizes over the call graph;
//! * acquired references (`bpf_ringbuf_reserve`, `bpf_sk_lookup_tcp`) that
//!   must be released on every path before the program exits;
//! * path exploration with state pruning against fully explored states
//!   and rejection of loops that revisit an in-progress state unchanged.
//! * per-type context layouts and helper sets; tail calls through program
//!   arrays; `bpf_loop` callbacks, explored once per iteration until their
//!   entry state repeats; the generic kfuncs (`bpf_preempt_*`,
//!   `bpf_rcu_read_*` and `bpf_local_irq_*` regions that must be closed
//!   in order before exit or a call that leaves the program, and the
//!   open-coded `bpf_iter_num_*` iterator in its stack slot);
//! * loop widening as the kernel's `widen_imprecise_scalars`: at a
//!   bounded back edge (an active iterator or a `bpf_loop` callback) a
//!   scalar that changed is widened to unknown; a widened value that later
//!   decides a branch, a pointer offset or a helper argument aborts the
//!   pass (`loop.widened_precise`) and the program is explored again
//!   without widening, as the kernel's precision tracking would;
//! * scalar ids: a 64-bit `mov` links two scalar registers, and a bound
//!   learnt for one by a comparison applies to both.
//!
//! The direction that matters is soundness: a program this verifier accepts
//! must be one the kernel accepts and one that cannot fault. Where the
//! kernel is more permissive the verifier rejects (for example variable
//! stack offsets, pointer comparisons other than packet/`data_end` and null
//! checks, and every unsupported helper or instruction).
//!
//! The port build (`cfg(vesper_port)`) runs `verify` in the Vesper port
//! (`vesper/src/verifier.ves`, port wave P3a lane 6, #1041); the Rust
//! exploration below is then unused but still compiled, so both builds
//! type-check the same model.
#![cfg_attr(vesper_port, allow(dead_code, unused_imports))]

use crate::callgraph::{CallGraph, FnId, FnNode, StackError, check_stack};
use crate::helpers as h;
use crate::insn::{
    AluOp, AtomicOp, CallTarget, DecodeError, Endian, Imm64, Insn, JmpOp, MAX_BPF_REG, Operand,
    Reg, Size, decode_all,
};
use crate::program::{MapKind, Program, ProgramType};
use crate::scalar::Scalar;
use std::collections::HashMap;
use std::fmt;
use std::ops::RangeInclusive;

pub const BPF_MAX_STACK_BYTES: u32 = 512;
/// `MAX_CALL_FRAMES`.
pub const MAX_CALL_FRAMES: usize = 8;
/// `MAX_PACKET_OFF`.
pub const MAX_PACKET_OFF: u64 = 0xffff;
const MAX_VAR_OFF: u64 = 1 << 29;
/// `BPF_REG_SIZE`: the bytes in a register and in one stack slot.
pub(crate) const BPF_REG_SIZE: usize = size_of::<u64>();
/// [`BPF_REG_SIZE`] as a stack offset.
const BPF_REG_SIZE_OFF: i32 = BPF_REG_SIZE as i32;
const STACK_SLOTS: usize = BPF_MAX_STACK_BYTES as usize / BPF_REG_SIZE;
/// A [`Slot::Bytes`] mask with every byte of the slot initialized.
const SLOT_INIT_ALL: u8 = u8::MAX;
/// The granule a subprogram's stack depth is rounded up to.
const STACK_DEPTH_ALIGN: u32 = 32;
/// `BPF_COMPLEXITY_LIMIT_INSNS`.
const BPF_COMPLEXITY_LIMIT_INSNS: u64 = 1_000_000;
/// r1-r5: the argument registers, clobbered by a call.
const ARG_REGS: RangeInclusive<usize> = Reg::R1.index()..=Reg::R5.index();
/// r0-r5: the caller-saved registers.
const CALLER_SAVED: RangeInclusive<usize> = Reg::R0.index()..=Reg::R5.index();
/// The bit of r0 in a register mask.
const R0_MASK: u16 = 1 << Reg::R0.index();
/// The bits of [`ARG_REGS`] in a register mask.
const ARG_REGS_MASK: u16 = 0b11_1110;
/// The bits of [`CALLER_SAVED`] in a register mask.
const CALLER_SAVED_MASK: u16 = 0b11_1111;
/// The bytes of the common fields that start a tracepoint record.
pub(crate) const TRACE_COMMON_SIZE: i32 = 8;
/// A ringbuf record may take at most this fraction (1/n) of the ring.
const RINGBUF_MAX_RECORD_SHARE: u64 = 2;

/// `sizeof(struct xdp_md)`.
pub const XDP_MD_SIZE: i32 = 24;
/// Every `struct xdp_md` field is a `u32`.
const XDP_MD_FIELD_SIZE: i32 = size_of::<u32>() as i32;
// The `xdp_md` offsets as context offsets, for patterns.
const XDP_DATA: i32 = xdp_md::DATA as i32;
const XDP_DATA_END: i32 = xdp_md::DATA_END as i32;
const XDP_INGRESS_IFINDEX: i32 = xdp_md::INGRESS_IFINDEX as i32;
const XDP_RX_QUEUE_INDEX: i32 = xdp_md::RX_QUEUE_INDEX as i32;

/// Field offsets in `struct xdp_md` (include/uapi/linux/bpf.h).
pub mod xdp_md {
    pub const DATA: usize = 0;
    pub const DATA_END: usize = 4;
    pub const DATA_META: usize = 8;
    pub const INGRESS_IFINDEX: usize = 12;
    pub const RX_QUEUE_INDEX: usize = 16;
}

/// `sizeof(struct __sk_buff)`.
pub const SK_BUFF_SIZE: i32 = 192;
/// `PERF_MAX_TRACE_SIZE`: the largest tracepoint record.
pub const PERF_MAX_TRACE_SIZE: i32 = 2048;
/// `sizeof(bpf_user_pt_regs_t)` on the host architecture (the kprobe
/// context); 0 where this crate does not know the layout, so every kprobe
/// context access is rejected there.
pub const PT_REGS_SIZE: i32 = if cfg!(target_arch = "x86_64") {
    168
} else if cfg!(target_arch = "aarch64") {
    272
} else {
    0
};
/// `struct __sk_buff` field offsets (`include/uapi/linux/bpf.h`).
pub mod skb {
    pub const LEN: i32 = 0;
    pub const PKT_TYPE: i32 = 4;
    pub const MARK: i32 = 8;
    pub const QUEUE_MAPPING: i32 = 12;
    pub const PROTOCOL: i32 = 16;
    pub const VLAN_TCI: i32 = 24;
    pub const VLAN_PROTO: i32 = 28;
    pub const PRIORITY: i32 = 32;
    pub const INGRESS_IFINDEX: i32 = 36;
    pub const IFINDEX: i32 = 40;
    pub const TC_INDEX: i32 = 44;
    /// `cb[0..5]`, five `u32`s.
    pub const CB: i32 = 48;
    pub const CB_LEN: usize = 5;
    /// The bytes of one `cb` word.
    pub(crate) const CB_STRIDE: i32 = size_of::<u32>() as i32;
    pub const HASH: i32 = 68;
    pub const TC_CLASSID: i32 = 72;
    pub const DATA: i32 = 76;
    pub const DATA_END: i32 = 80;
}
/// `struct __sk_buff` offsets of `data` and `data_end`.
pub const SKB_DATA: i32 = skb::DATA;
pub const SKB_DATA_END: i32 = skb::DATA_END;
/// `struct __sk_buff` fields a tc program may read (all `u32`; narrower
/// loads are rejected here although the kernel allows some).
pub(crate) const SKB_READ: &[i32] = &[
    skb::LEN,
    skb::PKT_TYPE,
    skb::MARK,
    skb::QUEUE_MAPPING,
    skb::PROTOCOL,
    skb::VLAN_TCI,
    skb::VLAN_PROTO,
    skb::PRIORITY,
    skb::INGRESS_IFINDEX,
    skb::IFINDEX,
    skb::TC_INDEX,
    skb::CB,
    skb::CB + skb::CB_STRIDE,
    skb::CB + 2 * skb::CB_STRIDE,
    skb::CB + 3 * skb::CB_STRIDE,
    skb::CB + 4 * skb::CB_STRIDE,
    skb::HASH,
    skb::TC_CLASSID,
];
/// Fields a tc program may write (`tc_cls_act_is_valid_access`, minus
/// `queue_mapping` and `tstamp`).
pub(crate) const SKB_WRITE: &[i32] = &[
    skb::MARK,
    skb::PRIORITY,
    skb::TC_INDEX,
    skb::CB,
    skb::CB + skb::CB_STRIDE,
    skb::CB + 2 * skb::CB_STRIDE,
    skb::CB + 3 * skb::CB_STRIDE,
    skb::CB + 4 * skb::CB_STRIDE,
    skb::TC_CLASSID,
];
/// `bpf_loop`'s callback must return 0 (continue) or 1 (stop).
const LOOP_CALLBACK_MAX_RET: u64 = 1;

/// Tunable limits (the kernel's are fixed; tests lower them).
#[derive(Clone, Debug)]
pub struct VerifierPolicy {
    /// `BPF_COMPLEXITY_LIMIT_INSNS`.
    pub max_insns_processed: u64,
    /// Explored states kept per instruction for pruning.
    pub max_states_per_insn: usize,
    /// Widen loop states (see [`verify`]); off, loops converge only when
    /// a state repeats exactly.
    pub widen_loops: bool,
}

impl Default for VerifierPolicy {
    fn default() -> Self {
        Self {
            max_insns_processed: BPF_COMPLEXITY_LIMIT_INSNS,
            max_states_per_insn: 64,
            widen_loops: true,
        }
    }
}

/// A rejection.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyError {
    /// Slot index of the offending instruction, when there is one.
    pub insn: Option<usize>,
    /// Stable rule identifier, e.g. `"mem.packet_out_of_range"`.
    pub rule: &'static str,
    pub message: String,
}

impl fmt::Display for VerifyError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.insn {
            Some(i) => write!(f, "insn {i}: [{}] {}", self.rule, self.message),
            None => write!(f, "[{}] {}", self.rule, self.message),
        }
    }
}

impl std::error::Error for VerifyError {}

/// Contract-shaped finding (wave-five shared vocabulary).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifierFinding {
    pub function: String,
    pub inst: Option<u32>,
    pub rule: &'static str,
    pub message: String,
}

/// Summary of an accepted program.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifyReport {
    pub insns_processed: u64,
    pub states_stored: usize,
    pub paths_completed: u64,
    pub pruned: u64,
    /// Per-subprogram (entry slot, max stack bytes touched).
    pub subprog_stack: Vec<(usize, u32)>,
    /// Worst-case total stack over the call graph (kernel rounding).
    pub worst_stack: u32,
    pub call_graph: CallGraph,
    /// Loop states widened (`bpf_loop` callback re-entries and
    /// `bpf_iter_num_next` revisits whose scalars changed).
    pub widenings: u64,
}

fn err(insn: usize, rule: &'static str, message: impl Into<String>) -> VerifyError {
    VerifyError {
        insn: Some(insn),
        rule,
        message: message.into(),
    }
}

/// Abstract value of one register or spilled stack slot.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RegType {
    NotInit,
    Scalar(Scalar),
    /// `PTR_TO_CTX` (the program type's context), offset always zero.
    Ctx,
    /// `PTR_TO_FUNC`: address of the subprogram starting at `entry`
    /// (`LD_IMM64` with `BPF_PSEUDO_FUNC`), a `bpf_loop` callback.
    Func {
        entry: u32,
    },
    /// `PTR_TO_PACKET`: `data + var + off`. Pointers that share `id` share
    /// `var`; the accessible range of an id lives in the state.
    Packet {
        id: u32,
        off: i32,
        var: Scalar,
    },
    /// `PTR_TO_PACKET_END`.
    PacketEnd,
    /// `PTR_TO_STACK` into frame `frame` at constant offset `off` (< 0).
    Stack {
        frame: u8,
        off: i32,
    },
    /// `CONST_PTR_TO_MAP`.
    MapPtr {
        map: u32,
    },
    /// `PTR_TO_MAP_VALUE`.
    MapValue {
        map: u32,
        off: i32,
        var: Scalar,
    },
    /// `PTR_TO_MAP_VALUE_OR_NULL`.
    MapValueOrNull {
        map: u32,
        id: u32,
    },
    /// `PTR_TO_MEM | MEM_RINGBUF` holding acquired reference `ref_id`.
    Mem {
        size: u32,
        off: i32,
        ref_id: u32,
    },
    MemOrNull {
        size: u32,
        id: u32,
        ref_id: u32,
    },
    /// `PTR_TO_MEM | MEM_RDONLY` of `size` bytes: the `int *` that
    /// `bpf_iter_num_next` returns on its non-NULL path.
    RdonlyMem {
        size: u32,
        off: i32,
        /// The iterator (its [`Slot::Iter`] id) whose state it points
        /// into: destroying the iterator invalidates the pointer.
        iter: u32,
    },
    /// `PTR_TO_SOCKET` holding acquired reference `ref_id`.
    Socket {
        ref_id: u32,
    },
    SocketOrNull {
        id: u32,
        ref_id: u32,
    },
}

impl RegType {
    fn is_pointer(&self) -> bool {
        !matches!(self, RegType::NotInit | RegType::Scalar(_))
    }

    fn name(&self) -> &'static str {
        match self {
            RegType::NotInit => "not initialized",
            RegType::Scalar(_) => "scalar",
            RegType::Ctx => "ctx",
            RegType::Func { .. } => "func",
            RegType::Packet { .. } => "pkt",
            RegType::PacketEnd => "pkt_end",
            RegType::Stack { .. } => "fp",
            RegType::MapPtr { .. } => "map_ptr",
            RegType::MapValue { .. } => "map_value",
            RegType::MapValueOrNull { .. } => "map_value_or_null",
            RegType::Mem { .. } => "ringbuf_mem",
            RegType::MemOrNull { .. } => "ringbuf_mem_or_null",
            RegType::RdonlyMem { .. } => "rdonly_mem",
            RegType::Socket { .. } => "sock",
            RegType::SocketOrNull { .. } => "sock_or_null",
        }
    }

    fn ref_id(&self) -> Option<u32> {
        match *self {
            RegType::Mem { ref_id, .. }
            | RegType::MemOrNull { ref_id, .. }
            | RegType::Socket { ref_id }
            | RegType::SocketOrNull { ref_id, .. } => Some(ref_id),
            _ => None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Slot {
    /// Bit `i` set: byte `i` of the slot is initialised (unknown value).
    Bytes(u8),
    /// An 8-byte aligned register spill.
    Spill(RegType),
    /// A `struct bpf_iter_num` (8 bytes) set up by `bpf_iter_num_new`;
    /// `drained` once `bpf_iter_num_next` returned NULL on this path.
    /// `depth` counts the non-NULL `next` calls on this path; it is not
    /// part of state inclusion, only of infinite-loop detection (the
    /// kernel's `iter.depth`).
    Iter { id: u32, drained: bool, depth: u32 },
    /// The flag word of a `bpf_local_irq_save`.
    Irq { id: u32 },
}

impl Slot {
    fn is_kfunc_object(&self) -> bool {
        matches!(self, Slot::Iter { .. } | Slot::Irq { .. })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct Frame {
    regs: [RegType; MAX_BPF_REG],
    stack: Vec<Slot>,
    subprog: usize,
    return_pc: Option<usize>,
    /// Set when the frame is a `bpf_loop` callback invocation.
    callback: Option<Callback>,
    /// Scalar ids (index = register): registers with the same non-zero id
    /// hold the same value (copied by `mov`), so a bound learnt for one
    /// holds for all. Any write gives the register id 0.
    links: [u32; MAX_BPF_REG],
    /// Widening taint (bit = register, or 8-byte stack slot): the value
    /// derives from a scalar widened at a loop head. The kernel widens
    /// only scalars it never needed precisely; a tainted value reaching a
    /// use the kernel tracks precisely ends the widened exploration (see
    /// [`verify`]). Not part of state inclusion.
    wide_regs: u16,
    wide_slots: u64,
}

/// A `bpf_loop` callback frame: the call site and the context argument
/// (`r3` of the call), passed again on every iteration.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Callback {
    call_pc: usize,
    arg: RegType,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum RefKind {
    Ringbuf,
    Socket,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct RefEntry {
    id: u32,
    kind: RefKind,
    acquired_at: usize,
    frame: u8,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
struct State {
    frames: Vec<Frame>,
    refs: Vec<RefEntry>,
    /// Accessible bytes per packet-pointer id.
    pkt_ranges: Vec<(u32, u32)>,
    next_id: u32,
    /// `bpf_preempt_disable` nesting depth.
    preempt: u32,
    /// Inside `bpf_rcu_read_lock` (non-sleepable programs cannot nest it).
    rcu: bool,
    /// Ids of the live `bpf_local_irq_save` flags, oldest first: they must
    /// be restored in reverse order.
    irq: Vec<u32>,
    /// Set by a `bpf_loop` callback (re-)entry, cleared by the first
    /// instruction: only such an arrival at the callback's entry is a new
    /// iteration; a back-edge inside the callback to its entry is not.
    cb_entry: bool,
}

impl State {
    fn cur(&self) -> &Frame {
        self.frames.last().expect("at least one frame")
    }

    fn cur_mut(&mut self) -> &mut Frame {
        self.frames.last_mut().expect("at least one frame")
    }

    fn reg(&self, r: Reg) -> RegType {
        self.cur().regs[r.index()]
    }

    fn set(&mut self, r: Reg, v: RegType) {
        let f = self.cur_mut();
        f.regs[r.index()] = v;
        f.links[r.index()] = 0;
        f.wide_regs &= !(1 << r.index());
    }

    fn tainted(&self, r: Reg) -> bool {
        self.cur().wide_regs & (1 << r.index()) != 0
    }

    fn set_taint(&mut self, r: Reg, t: bool) {
        let f = self.cur_mut();
        if t {
            f.wide_regs |= 1 << r.index();
        } else {
            f.wide_regs &= !(1 << r.index());
        }
    }

    /// `dst = src` for a scalar: both registers share a link id.
    fn copy_linked(&mut self, dst: Reg, src: Reg) {
        let mut id = self.cur().links[src.index()];
        if id == 0 {
            id = self.fresh_id();
        }
        let f = self.cur_mut();
        f.regs[dst.index()] = f.regs[src.index()];
        f.links[src.index()] = id;
        f.links[dst.index()] = id;
        let t = f.wide_regs & (1 << src.index()) != 0;
        self.set_taint(dst, t);
    }

    /// Narrow `r` to `v` and every register linked to it as well.
    fn set_narrowed(&mut self, r: Reg, v: Scalar) {
        let f = self.cur_mut();
        let id = f.links[r.index()];
        f.regs[r.index()] = RegType::Scalar(v);
        if id != 0 {
            for i in 0..MAX_BPF_REG {
                if f.links[i] == id
                    && let RegType::Scalar(old) = f.regs[i]
                {
                    // `old` and `v` describe the same value; keep `v` when
                    // the intersection is not representable
                    f.regs[i] = RegType::Scalar(Scalar::meet(old, v).unwrap_or(v));
                }
            }
        }
    }

    fn fresh_id(&mut self) -> u32 {
        self.next_id += 1;
        self.next_id
    }

    fn range(&self, id: u32) -> u32 {
        self.pkt_ranges
            .iter()
            .find(|(i, _)| *i == id)
            .map(|(_, r)| *r)
            .unwrap_or(0)
    }

    fn set_range(&mut self, id: u32, r: u32) {
        if let Some(e) = self.pkt_ranges.iter_mut().find(|(i, _)| *i == id) {
            e.1 = e.1.max(r);
        } else {
            self.pkt_ranges.push((id, r));
            self.pkt_ranges.sort_unstable();
        }
    }

    /// Apply `f` to every register and spilled register in every frame.
    fn for_each_value(&mut self, mut f: impl FnMut(&mut RegType)) {
        for fr in &mut self.frames {
            for r in fr.regs.iter_mut() {
                f(r);
            }
            for s in fr.stack.iter_mut() {
                if let Slot::Spill(r) = s {
                    f(r);
                    if matches!(r, RegType::NotInit) {
                        // an invalidated spill reads back as unknown bytes
                        *s = Slot::Bytes(SLOT_INIT_ALL);
                    }
                }
            }
        }
    }
}

fn new_frame(subprog: usize, return_pc: Option<usize>, frame_no: u8) -> Frame {
    let mut regs = [RegType::NotInit; MAX_BPF_REG];
    regs[Reg::R10.index()] = RegType::Stack {
        frame: frame_no,
        off: 0,
    };
    Frame {
        regs,
        stack: vec![Slot::Bytes(0); STACK_SLOTS],
        subprog,
        return_pc,
        callback: None,
        links: [0; MAX_BPF_REG],
        wide_regs: 0,
        wide_slots: 0,
    }
}

/// Bijection between ids of an explored state and the current state.
#[derive(Default)]
struct IdMap {
    fwd: HashMap<u32, u32>,
    rev: HashMap<u32, u32>,
}

impl IdMap {
    fn check(&mut self, old: u32, cur: u32) -> bool {
        if old == 0 || cur == 0 {
            return old == cur;
        }
        match (self.fwd.get(&old), self.rev.get(&cur)) {
            (Some(&c), _) => c == cur,
            (None, Some(_)) => false,
            (None, None) => {
                self.fwd.insert(old, cur);
                self.rev.insert(cur, old);
                true
            }
        }
    }
}

fn reg_includes(old: &RegType, cur: &RegType, so: &State, sc: &State, ids: &mut IdMap) -> bool {
    use RegType::*;
    match (*old, *cur) {
        (NotInit, _) => true,
        (Scalar(o), Scalar(c)) => o.includes(&c),
        (Ctx, Ctx) | (PacketEnd, PacketEnd) => true,
        (Func { entry: a }, Func { entry: b }) => a == b,
        (
            Packet {
                id: io,
                off: oo,
                var: vo,
            },
            Packet {
                id: ic,
                off: oc,
                var: vc,
            },
        ) => {
            oo == oc
                && vo.includes(&vc)
                && vc.includes(&vo)
                && ids.check(io, ic)
                && so.range(io) <= sc.range(ic)
        }
        (Stack { frame: fo, off: oo }, Stack { frame: fc, off: oc }) => fo == fc && oo == oc,
        (MapPtr { map: a }, MapPtr { map: b }) => a == b,
        (
            MapValue {
                map: mo,
                off: oo,
                var: vo,
            },
            MapValue {
                map: mc,
                off: oc,
                var: vc,
            },
        ) => mo == mc && oo == oc && vo.includes(&vc),
        (MapValueOrNull { map: mo, id: io }, MapValueOrNull { map: mc, id: ic }) => {
            mo == mc && ids.check(io, ic)
        }
        (
            Mem {
                size: zo,
                off: oo,
                ref_id: ro,
            },
            Mem {
                size: zc,
                off: oc,
                ref_id: rc,
            },
        ) => zo == zc && oo == oc && ids.check(ro, rc),
        (
            MemOrNull {
                size: zo,
                id: io,
                ref_id: ro,
            },
            MemOrNull {
                size: zc,
                id: ic,
                ref_id: rc,
            },
        ) => zo == zc && ids.check(io, ic) && ids.check(ro, rc),
        (Socket { ref_id: ro }, Socket { ref_id: rc }) => ids.check(ro, rc),
        (
            RdonlyMem {
                size: zo,
                off: oo,
                iter: io,
            },
            RdonlyMem {
                size: zc,
                off: oc,
                iter: ic,
            },
        ) => zo == zc && oo == oc && ids.check(io, ic),
        (SocketOrNull { id: io, ref_id: ro }, SocketOrNull { id: ic, ref_id: rc }) => {
            ids.check(io, ic) && ids.check(ro, rc)
        }
        _ => false,
    }
}

/// `cur` ⊆ `old`: every behaviour of `cur` was covered by exploring `old`.
fn state_includes(old: &State, cur: &State) -> bool {
    if old.frames.len() != cur.frames.len()
        || old.refs.len() != cur.refs.len()
        || old.preempt != cur.preempt
        || old.rcu != cur.rcu
        || old.irq.len() != cur.irq.len()
    {
        return false;
    }
    // Id 0 is `ctx->data` itself: a later load from the context yields it
    // again with the range established on this path, even when no register
    // holds it at the prune point.
    if old.range(0) > cur.range(0) {
        return false;
    }
    let mut ids = IdMap::default();
    for (fo, fc) in old.frames.iter().zip(&cur.frames) {
        if fo.subprog != fc.subprog || fo.return_pc != fc.return_pc {
            return false;
        }
        match (&fo.callback, &fc.callback) {
            (None, None) => {}
            (Some(a), Some(b))
                if a.call_pc == b.call_pc && reg_includes(&a.arg, &b.arg, old, cur, &mut ids) => {}
            _ => return false,
        }
        // registers linked in `old` were narrowed together on its
        // continuation; that is only valid for `cur` if they are linked
        // in `cur` as well (`check_ids`)
        for i in 0..MAX_BPF_REG {
            for j in i + 1..MAX_BPF_REG {
                let lo = fo.links[i] != 0 && fo.links[i] == fo.links[j];
                let lc = fc.links[i] != 0 && fc.links[i] == fc.links[j];
                if lo && !lc {
                    return false;
                }
            }
        }
        for (ro, rc) in fo.regs.iter().zip(&fc.regs) {
            if !reg_includes(ro, rc, old, cur, &mut ids) {
                return false;
            }
        }
        for (so, sc) in fo.stack.iter().zip(&fc.stack) {
            let ok = match (so, sc) {
                // iterators and irq flags must match exactly: the
                // explored continuation used (or destroyed) exactly these
                (
                    Slot::Iter {
                        id: a, drained: da, ..
                    },
                    Slot::Iter {
                        id: b, drained: db, ..
                    },
                ) => da == db && ids.check(*a, *b),
                (Slot::Irq { id: a }, Slot::Irq { id: b }) => ids.check(*a, *b),
                (o, c) if o.is_kfunc_object() || c.is_kfunc_object() => false,
                (Slot::Bytes(0), _) => true,
                (Slot::Bytes(mo), Slot::Bytes(mc)) => mo & !mc == 0,
                (Slot::Bytes(_), Slot::Spill(RegType::Scalar(_))) => true,
                (Slot::Spill(ro), Slot::Spill(rc)) => reg_includes(ro, rc, old, cur, &mut ids),
                _ => false,
            };
            if !ok {
                return false;
            }
        }
    }
    // irq flags are restored in order: the same order on both sides
    for (a, b) in old.irq.iter().zip(&cur.irq) {
        if ids.fwd.get(a) != Some(b) {
            return false;
        }
    }
    // Every live reference of the explored state must correspond to a live
    // reference of the current state (same kind).
    for ro in &old.refs {
        let Some(&c) = ids.fwd.get(&ro.id) else {
            return false;
        };
        match cur.refs.iter().find(|r| r.id == c) {
            Some(rc) if rc.kind == ro.kind => {}
            _ => return false,
        }
    }
    true
}

/// Whether some iterator present in both states advanced between them
/// (`iter_active_depths_differ`).
fn iter_depths_differ(old: &State, cur: &State) -> bool {
    old.frames.iter().zip(&cur.frames).any(|(fo, fc)| {
        fo.stack.iter().zip(&fc.stack).any(|(a, b)| {
            matches!((a, b), (Slot::Iter { depth: x, .. }, Slot::Iter { depth: y, .. }) if x != y)
        })
    })
}

/// The widening step of a loop head: every scalar register or spilled
/// scalar of `cur` that differs from the same location in `prev` (the
/// previous visit) becomes unknown, and loses its links. Returns whether
/// anything changed. The result includes `cur`, so exploring it instead is
/// sound.
fn widen_scalars(prev: &State, cur: &mut State) -> bool {
    if prev.frames.len() != cur.frames.len() {
        return false;
    }
    let mut changed = false;
    for (fp, fc) in prev.frames.iter().zip(cur.frames.iter_mut()) {
        if fp.subprog != fc.subprog {
            return changed;
        }
        for i in 0..MAX_BPF_REG {
            if let (RegType::Scalar(a), RegType::Scalar(b)) = (fp.regs[i], fc.regs[i])
                && a != b
                && b != Scalar::UNKNOWN
            {
                fc.regs[i] = RegType::Scalar(Scalar::UNKNOWN);
                fc.links[i] = 0;
                fc.wide_regs |= 1 << i;
                changed = true;
            }
        }
        for (k, (sp, sc)) in fp.stack.iter().zip(fc.stack.iter_mut()).enumerate() {
            if let (Slot::Spill(RegType::Scalar(a)), Slot::Spill(RegType::Scalar(b))) = (sp, &*sc)
                && a != b
                && *b != Scalar::UNKNOWN
            {
                *sc = Slot::Spill(RegType::Scalar(Scalar::UNKNOWN));
                fc.wide_slots |= 1 << k;
                changed = true;
            }
        }
    }
    changed
}

#[derive(Clone, Copy, Debug)]
struct Subprog {
    start: usize,
    end: usize,
}

struct Record {
    state: State,
    branches: u32,
    parent: Option<usize>,
}

struct Path {
    pc: usize,
    state: State,
    parent: Option<usize>,
}

enum Step {
    Next(usize),
    Fork { taken: (usize, State), fall: usize },
    Jump(usize),
    Done,
}

/// Run the verifier on `prog`.
///
/// Loops through `bpf_loop` callbacks and `bpf_iter_num` iterators are
/// first explored with widening: when a callback is re-entered, or an
/// iterator's `next` revisited, with scalars that differ from the
/// in-progress previous visit, those scalars become unknown, so the loop
/// state converges (the kernel's `widen_imprecise_scalars`). The kernel
/// widens only scalars that never needed precision; this verifier does not
/// track precision, so when the widened exploration fails it explores
/// again without widening and accepts if either succeeds (both are sound
/// over-approximations). A rejection reports the exact exploration's
/// reason unless that one only ran out of budget.
pub fn verify(prog: &Program, policy: &VerifierPolicy) -> Result<VerifyReport, VerifyError> {
    crate::port::verify(prog, policy)
}

/// Run the verifier and return contract-shaped findings (empty = accepted).
pub fn findings(prog: &Program, policy: &VerifierPolicy) -> Vec<VerifierFinding> {
    match verify(prog, policy) {
        Ok(_) => Vec::new(),
        Err(e) => vec![VerifierFinding {
            function: prog.name.clone(),
            inst: e.insn.map(|i| i as u32),
            rule: e.rule,
            message: e.message,
        }],
    }
}

struct Verifier<'a> {
    prog: &'a Program,
    policy: &'a VerifierPolicy,
    insns: Vec<Option<Insn>>,
    subprogs: Vec<Subprog>,
    /// Entry slots of `bpf_loop` callbacks (targets of `BPF_PSEUDO_FUNC`).
    callback_entry: Vec<bool>,
    /// (slot of the `LD_IMM64 BPF_PSEUDO_FUNC`, callback entry).
    func_refs: Vec<(usize, usize)>,
    prune_point: Vec<bool>,
    /// Slots of `bpf_iter_num_next` calls.
    iter_next: Vec<bool>,
    /// Widen loop states (see [`verify`]).
    widen: bool,
    widenings: u64,
    explored: HashMap<usize, Vec<usize>>,
    records: Vec<Record>,
    stack_depth: Vec<u32>,
    processed: u64,
    paths: u64,
    pruned: u64,
}

impl<'a> Verifier<'a> {
    fn new(prog: &'a Program, policy: &'a VerifierPolicy) -> Result<Self, VerifyError> {
        if prog.prog_type == ProgramType::Kprobe && PT_REGS_SIZE == 0 {
            return Err(VerifyError {
                insn: None,
                rule: "prog.unsupported_type",
                message: "kprobe programs: the pt_regs layout of this architecture is unknown"
                    .into(),
            });
        }
        for m in &prog.maps {
            m.validate().map_err(|e| VerifyError {
                insn: None,
                rule: "map.invalid",
                message: format!("map {}: {e}", m.name),
            })?;
        }
        let insns = decode_all(&prog.insns).map_err(|e| {
            let pc = match e {
                DecodeError::BadRegister { pc, .. }
                | DecodeError::InvalidOpcode { pc, .. }
                | DecodeError::ReservedFieldSet { pc, .. }
                | DecodeError::BrokenLdImm64 { pc } => Some(pc),
                DecodeError::TruncatedProgram { .. } => None,
            };
            VerifyError {
                insn: pc,
                rule: "decode.invalid",
                message: e.to_string(),
            }
        })?;
        if insns.is_empty() {
            return Err(VerifyError {
                insn: None,
                rule: "cfg.empty",
                message: "empty program".into(),
            });
        }
        if insns.len() as u64 > BPF_COMPLEXITY_LIMIT_INSNS {
            return Err(VerifyError {
                insn: None,
                rule: "cfg.too_large",
                message: "program exceeds 1M instructions".into(),
            });
        }
        let mut v = Verifier {
            prog,
            policy,
            prune_point: vec![false; insns.len()],
            iter_next: vec![false; insns.len()],
            widen: false,
            widenings: 0,
            callback_entry: vec![false; insns.len()],
            func_refs: Vec::new(),
            insns,
            subprogs: Vec::new(),
            explored: HashMap::new(),
            records: Vec::new(),
            stack_depth: Vec::new(),
            processed: 0,
            paths: 0,
            pruned: 0,
        };
        v.check_cfg()?;
        for k in &prog.kfuncs {
            if k.name == "bpf_iter_num_next" && k.slot < v.insns.len() {
                v.iter_next[k.slot] = true;
                v.prune_point[k.slot] = true;
            }
        }
        Ok(v)
    }

    fn target(&self, pc: usize, off: i64) -> Result<usize, VerifyError> {
        let t = pc as i64 + 1 + off;
        if t < 0 || t >= self.insns.len() as i64 {
            return Err(err(
                pc,
                "cfg.jump_out_of_range",
                format!("jump to {t} out of range"),
            ));
        }
        let t = t as usize;
        if self.insns[t].is_none() {
            return Err(err(
                pc,
                "cfg.jump_into_ld_imm64",
                format!("jump to {t}, the middle of ld_imm64"),
            ));
        }
        Ok(t)
    }

    fn subprog_of(&self, pc: usize) -> usize {
        self.subprogs
            .iter()
            .rposition(|s| s.start <= pc)
            .unwrap_or(0)
    }

    fn check_cfg(&mut self) -> Result<(), VerifyError> {
        let n = self.insns.len();
        let mut starts = vec![0usize];
        for pc in 0..n {
            match self.insns[pc] {
                Some(Insn::Call(CallTarget::Local(off))) => {
                    let t = self.target(pc, off as i64)?;
                    starts.push(t);
                }
                Some(Insn::LdImm64 {
                    imm:
                        Imm64::Pseudo {
                            src: crate::insn::pseudo::FUNC,
                            imm_lo,
                            imm_hi,
                        },
                    ..
                }) => {
                    if imm_hi != 0 {
                        return Err(err(
                            pc,
                            "ld_imm64.bad_func",
                            "BPF_PSEUDO_FUNC with a non-zero upper immediate",
                        ));
                    }
                    let t = self.target(pc, imm_lo as i64)?;
                    if t == 0 {
                        return Err(err(
                            pc,
                            "ld_imm64.bad_func",
                            "the main program cannot be a callback",
                        ));
                    }
                    self.callback_entry[t] = true;
                    self.func_refs.push((pc, t));
                    starts.push(t);
                }
                _ => {}
            }
        }
        starts.sort_unstable();
        starts.dedup();
        self.subprogs = starts
            .iter()
            .enumerate()
            .map(|(i, &s)| Subprog {
                start: s,
                end: starts.get(i + 1).copied().unwrap_or(n),
            })
            .collect();
        self.stack_depth = vec![0; self.subprogs.len()];
        for (si, sp) in self.subprogs.clone().iter().enumerate() {
            // last instruction must not fall through
            let mut last = sp.end - 1;
            if self.insns[last].is_none() {
                last -= 1;
            }
            match self.insns[last] {
                Some(Insn::Exit) | Some(Insn::Ja { .. }) => {}
                _ => {
                    return Err(err(
                        last,
                        "cfg.fallthrough",
                        format!("last insn of subprog {si} is not exit or jmp"),
                    ));
                }
            }
            for pc in sp.start..sp.end {
                let succ: Vec<i64> = match self.insns[pc] {
                    Some(Insn::Ja { off }) => vec![off as i64],
                    Some(Insn::Jcond { off, .. }) => vec![off as i64],
                    _ => vec![],
                };
                for off in succ {
                    let t = self.target(pc, off)?;
                    if t < sp.start || t >= sp.end {
                        return Err(err(
                            pc,
                            "cfg.cross_subprog_jump",
                            format!("jump from subprog {si} to {t} leaves it"),
                        ));
                    }
                    self.prune_point[t] = true;
                    if matches!(self.insns[pc], Some(Insn::Jcond { .. })) && pc + 1 < n {
                        self.prune_point[pc + 1] = true;
                    }
                }
                if let Some(Insn::Call(_)) = self.insns[pc]
                    && pc + 1 < n
                {
                    self.prune_point[pc + 1] = true;
                }
            }
            self.prune_point[sp.start] = true;
        }
        // reachability from every subprogram entry
        let mut seen = vec![false; n];
        let mut stack: Vec<usize> = self.subprogs.iter().map(|s| s.start).collect();
        while let Some(pc) = stack.pop() {
            if seen[pc] {
                continue;
            }
            seen[pc] = true;
            let insn = self.insns[pc].expect("instruction start");
            let next = pc + insn.slots();
            match insn {
                Insn::Exit => {}
                Insn::Ja { off } => stack.push(self.target(pc, off as i64)?),
                Insn::Jcond { off, .. } => {
                    stack.push(self.target(pc, off as i64)?);
                    if next < n {
                        stack.push(next);
                    }
                }
                _ => {
                    if next < n {
                        stack.push(next);
                    }
                }
            }
        }
        for (pc, seen) in seen.iter().enumerate() {
            if self.insns[pc].is_some() && !seen {
                return Err(err(pc, "cfg.unreachable", "unreachable insn"));
            }
        }
        Ok(())
    }

    fn initial_state(&self) -> State {
        let mut f = new_frame(0, None, 0);
        f.regs[Reg::R1.index()] = RegType::Ctx;
        State {
            frames: vec![f],
            refs: Vec::new(),
            pkt_ranges: Vec::new(),
            next_id: 0,
            preempt: 0,
            rcu: false,
            irq: Vec::new(),
            cb_entry: false,
        }
    }

    fn is_ancestor(&self, rec: usize, mut cur: Option<usize>) -> bool {
        while let Some(c) = cur {
            if c == rec {
                return true;
            }
            cur = self.records[c].parent;
        }
        false
    }

    fn finish_path(&mut self, mut cur: Option<usize>) {
        self.paths += 1;
        while let Some(c) = cur {
            let r = &mut self.records[c];
            r.branches -= 1;
            if r.branches > 0 {
                break;
            }
            cur = r.parent;
        }
    }

    /// Whether `st`, at a loop head (callback entry or `bpf_iter_num_next`
    /// call), is an iteration whose count the kernel bounds at run time.
    fn bounded_iteration(&self, pc: usize, old: &State, st: &State) -> bool {
        if self.callback_entry[pc] && st.cb_entry && st.cur().callback.is_some() {
            return true;
        }
        if !self.iter_next[pc] {
            return false;
        }
        // only an active iterator: next() of a drained one is NULL every
        // time, so looping on it is a real infinite loop
        match st.cur().regs[Reg::R1.index()] {
            RegType::Stack { frame, off }
                if frame as usize + 1 == st.frames.len()
                    && off % BPF_REG_SIZE_OFF == 0
                    && (-(BPF_MAX_STACK_BYTES as i32)..0).contains(&off) =>
            {
                let at = ((off + BPF_MAX_STACK_BYTES as i32) / BPF_REG_SIZE_OFF) as usize;
                // and the same iterator instance that the earlier visit
                // used: one destroyed and created again restarts its count,
                // so the revisit is not progress
                match (st.cur().stack[at], old.cur().stack.get(at)) {
                    (
                        Slot::Iter {
                            id, drained: false, ..
                        },
                        Some(Slot::Iter { id: old_id, .. }),
                    ) => id == *old_id,
                    _ => false,
                }
            }
            _ => false,
        }
    }

    /// Returns `true` when the path is pruned.
    fn checkpoint(&mut self, path: &mut Path) -> Result<bool, VerifyError> {
        let pc = path.pc;
        let mut widen_from = None;
        if let Some(list) = self.explored.get(&pc) {
            for &rid in list {
                let rec = &self.records[rid];
                if rec.branches == 0 {
                    if state_includes(&rec.state, &path.state) {
                        return Ok(true);
                    }
                } else if self.is_ancestor(rid, path.parent)
                    && state_includes(&rec.state, &path.state)
                {
                    // A `bpf_loop` callback re-entered (or an active
                    // iterator's next() revisited) with a state its own
                    // in-progress earlier visit covers: the iterations from
                    // here are a subset of what that visit explores (the
                    // kernel bounds the iteration count at run time).
                    if self.bounded_iteration(pc, &rec.state, &path.state) {
                        return Ok(true);
                    }
                    // the same state again, but an iterator advanced in
                    // between: a bounded loop, not an infinite one
                    if !state_includes(&path.state, &rec.state)
                        || iter_depths_differ(&rec.state, &path.state)
                    {
                        continue;
                    }
                    return Err(err(
                        pc,
                        "loop.unbounded",
                        "infinite loop detected: back-edge reaches an identical state",
                    ));
                } else if self.widen
                    && rec.branches > 0
                    && self.is_ancestor(rid, path.parent)
                    && self.bounded_iteration(pc, &rec.state, &path.state)
                {
                    widen_from = Some(rid);
                }
            }
        }
        if let Some(rid) = widen_from
            && widen_scalars(&self.records[rid].state, &mut path.state)
        {
            self.widenings += 1;
            if let Some(list) = self.explored.get(&pc) {
                for &rid in list {
                    let rec = &self.records[rid];
                    if rec.branches > 0
                        && self.is_ancestor(rid, path.parent)
                        && state_includes(&rec.state, &path.state)
                    {
                        return Ok(true);
                    }
                }
            }
        }
        let list_len = self.explored.get(&pc).map_or(0, Vec::len);
        if list_len < self.policy.max_states_per_insn {
            self.records.push(Record {
                state: path.state.clone(),
                branches: 1,
                parent: path.parent,
            });
            let id = self.records.len() - 1;
            self.explored.entry(pc).or_default().push(id);
            path.parent = Some(id);
        }
        Ok(false)
    }

    fn run(&mut self) -> Result<VerifyReport, VerifyError> {
        let mut work = vec![Path {
            pc: 0,
            state: self.initial_state(),
            parent: None,
        }];
        while let Some(mut path) = work.pop() {
            loop {
                if self.prune_point[path.pc] && self.checkpoint(&mut path)? {
                    self.pruned += 1;
                    self.finish_path(path.parent);
                    break;
                }
                path.state.cb_entry = false;
                self.processed += 1;
                if self.processed > self.policy.max_insns_processed {
                    return Err(err(
                        path.pc,
                        "complexity.limit",
                        format!(
                            "processed more than {} insns (unbounded loop or path explosion)",
                            self.policy.max_insns_processed
                        ),
                    ));
                }
                match self.step(path.pc, &mut path.state)? {
                    Step::Next(n) | Step::Jump(n) => path.pc = n,
                    Step::Fork { taken, fall } => {
                        if let Some(p) = path.parent {
                            self.records[p].branches += 1;
                        }
                        work.push(Path {
                            pc: taken.0,
                            state: taken.1,
                            parent: path.parent,
                        });
                        path.pc = fall;
                    }
                    Step::Done => {
                        self.finish_path(path.parent);
                        break;
                    }
                }
            }
        }
        // static stack check over the call graph
        let mut graph = CallGraph::default();
        for (i, sp) in self.subprogs.iter().enumerate() {
            let name = self
                .prog
                .functions
                .iter()
                .find(|(_, e)| *e == sp.start)
                .map(|(n, _)| n.clone())
                .unwrap_or_else(|| {
                    if i == 0 {
                        self.prog.name.clone()
                    } else {
                        format!("subprog_{}", sp.start)
                    }
                });
            graph.functions.push(FnNode {
                id: FnId(i as u32),
                name,
                frame_bytes: round_stack(self.stack_depth[i]),
            });
        }
        for pc in 0..self.insns.len() {
            if let Some(Insn::Call(CallTarget::Local(off))) = self.insns[pc] {
                let t = (pc as i64 + 1 + off as i64) as usize;
                let from = self.subprog_of(pc);
                let to = self.subprog_of(t);
                graph.calls.push((FnId(from as u32), FnId(to as u32)));
            }
        }
        // a callback runs on top of the frame that passes it to bpf_loop
        for &(at, entry) in &self.func_refs {
            let from = self.subprog_of(at);
            let to = self.subprog_of(entry);
            graph.calls.push((FnId(from as u32), FnId(to as u32)));
        }
        let worst = check_stack(&graph, FnId(0), BPF_MAX_STACK_BYTES, MAX_CALL_FRAMES).map_err(
            |e| match e {
                StackError::Exceeded { bytes, path } => VerifyError {
                    insn: None,
                    rule: "stack.limit",
                    message: format!(
                        "combined stack {bytes} bytes over call path {path:?} exceeds {BPF_MAX_STACK_BYTES}"
                    ),
                },
                StackError::Recursion { path } => VerifyError {
                    insn: None,
                    rule: "call.recursion",
                    message: format!("recursive call path {path:?}"),
                },
                StackError::TooDeep { path } => VerifyError {
                    insn: None,
                    rule: "call.depth",
                    message: format!("call path {path:?} exceeds {MAX_CALL_FRAMES} frames"),
                },
                StackError::UnknownFunction(f) | StackError::IndirectCall(f) => VerifyError {
                    insn: None,
                    rule: "call.graph",
                    message: format!("bad call graph node {f:?}"),
                },
            },
        )?;
        Ok(VerifyReport {
            insns_processed: self.processed,
            states_stored: self.records.len(),
            paths_completed: self.paths,
            pruned: self.pruned,
            subprog_stack: self
                .subprogs
                .iter()
                .zip(&self.stack_depth)
                .map(|(s, d)| (s.start, *d))
                .collect(),
            worst_stack: worst,
            call_graph: graph,
            widenings: self.widenings,
        })
    }

    fn read(&self, pc: usize, st: &State, r: Reg) -> Result<RegType, VerifyError> {
        let v = st.reg(r);
        if matches!(v, RegType::NotInit) {
            return Err(err(pc, "reg.uninit_read", format!("{r} !read_ok")));
        }
        Ok(v)
    }

    fn write_check(&self, pc: usize, r: Reg) -> Result<(), VerifyError> {
        if r == Reg::R10 {
            return Err(err(pc, "reg.write_fp", "frame pointer is read only"));
        }
        Ok(())
    }

    fn step(&mut self, pc: usize, st: &mut State) -> Result<Step, VerifyError> {
        let insn = self.insns[pc].expect("instruction start");
        let next = pc + insn.slots();
        match insn {
            Insn::Alu { wide, op, dst, src } => {
                self.alu(pc, st, wide, op, dst, src)?;
                Ok(Step::Next(next))
            }
            Insn::Endian { kind, bits, dst } => {
                self.write_check(pc, dst)?;
                let RegType::Scalar(s) = self.read(pc, st, dst)? else {
                    return Err(err(
                        pc,
                        "alu.pointer_arith",
                        format!("byte swap on pointer {dst}"),
                    ));
                };
                let r = match s.as_const() {
                    Some(c) => Scalar::konst(crate::interp::endian(kind, bits, c)),
                    None => match kind {
                        Endian::ToLe => Scalar::truncate(s, bits as u32),
                        Endian::ToBe | Endian::Swap => Scalar::unknown_bits(bits as u32),
                    },
                };
                st.set(dst, RegType::Scalar(r));
                Ok(Step::Next(next))
            }
            Insn::Ja { off } => Ok(Step::Jump(self.target(pc, off as i64)?)),
            Insn::Jcond {
                wide,
                op,
                dst,
                src,
                off,
            } => {
                let target = self.target(pc, off as i64)?;
                self.cond(pc, st, wide, op, dst, src, target, next)
            }
            Insn::Call(CallTarget::Helper(id)) => {
                if !h::allowed(self.prog.prog_type, id) {
                    return Err(match h::name(id) {
                        Some(n) => err(
                            pc,
                            "call.helper_not_allowed",
                            format!("{n} is not allowed in {:?} programs", self.prog.prog_type),
                        ),
                        None => err(
                            pc,
                            "call.unknown_helper",
                            format!("helper {id} is not supported"),
                        ),
                    });
                }
                if id == h::LOOP {
                    return self.bpf_loop(pc, st, next);
                }
                self.helper(pc, st, id)?;
                Ok(Step::Next(next))
            }
            Insn::Call(CallTarget::Local(off)) => {
                let t = self.target(pc, off as i64)?;
                if st.frames.len() >= MAX_CALL_FRAMES {
                    return Err(err(
                        pc,
                        "call.depth",
                        "the call stack of 8 frames is too deep",
                    ));
                }
                let sp = self.subprog_of(t);
                if st.frames.iter().any(|f| f.subprog == sp) {
                    return Err(err(pc, "call.recursion", "recursive call"));
                }
                let frame_no = st.frames.len() as u8;
                let mut f = new_frame(sp, Some(next), frame_no);
                f.regs[ARG_REGS].copy_from_slice(&st.cur().regs[ARG_REGS]);
                f.wide_regs = st.cur().wide_regs & ARG_REGS_MASK;
                st.frames.push(f);
                Ok(Step::Jump(t))
            }
            Insn::Call(CallTarget::Kfunc(_)) => self.kfunc(pc, st, next),
            Insn::Exit => self.exit(pc, st),
            Insn::LdImm64 { dst, imm } => {
                self.write_check(pc, dst)?;
                let v = match imm {
                    Imm64::Value(v) => RegType::Scalar(Scalar::konst(v)),
                    Imm64::MapFd(i) => {
                        if i < 0 || i as usize >= self.prog.maps.len() {
                            return Err(err(pc, "ld_imm64.bad_map", format!("no map {i}")));
                        }
                        RegType::MapPtr { map: i as u32 }
                    }
                    Imm64::Pseudo {
                        src: crate::insn::pseudo::FUNC,
                        imm_lo,
                        ..
                    } => RegType::Func {
                        entry: (pc as i64 + 1 + imm_lo as i64) as u32,
                    },
                    Imm64::Pseudo { src, .. } => {
                        return Err(err(
                            pc,
                            "insn.unsupported",
                            format!("ld_imm64 pseudo source {src} is not supported"),
                        ));
                    }
                };
                st.set(dst, v);
                Ok(Step::Next(next))
            }
            Insn::Ldx {
                size,
                dst,
                src,
                off,
                sign_extend,
            } => {
                self.write_check(pc, dst)?;
                let p = self.read(pc, st, src)?;
                let mut v = self.load(pc, st, p, off, size)?;
                if matches!(p, RegType::Ctx)
                    && let RegType::Packet { off, var, .. } = v
                {
                    // like the kernel, a fresh `ctx->data` has no range yet
                    v = RegType::Packet {
                        id: st.fresh_id(),
                        off,
                        var,
                    };
                }
                if sign_extend {
                    match v {
                        RegType::Scalar(s) => {
                            v = RegType::Scalar(Scalar::sext(s, size.bytes() * u8::BITS));
                        }
                        _ => {
                            return Err(err(
                                pc,
                                "mem.pointer_partial_fill",
                                "sign-extending load of a spilled pointer",
                            ));
                        }
                    }
                }
                st.set(dst, v);
                if let RegType::Stack { frame, off: so } = p {
                    let at = (so as i64 + off as i64 + BPF_MAX_STACK_BYTES as i64) as usize
                        / BPF_REG_SIZE;
                    let t = st.frames[frame as usize].wide_slots & (1 << at) != 0;
                    st.set_taint(dst, t);
                }
                Ok(Step::Next(next))
            }
            Insn::St {
                size,
                dst,
                off,
                imm,
            } => {
                let p = self.read(pc, st, dst)?;
                if matches!(p, RegType::Ctx) && self.prog.prog_type == ProgramType::SchedCls {
                    return Err(err(
                        pc,
                        "mem.ctx_st_imm",
                        "BPF_ST stores into the context are not allowed",
                    ));
                }
                let v = RegType::Scalar(Scalar::konst(imm as i64 as u64));
                self.store(pc, st, p, off, size, v)?;
                self.taint_slot(st, p, off, size, false);
                Ok(Step::Next(next))
            }
            Insn::Stx {
                size,
                dst,
                src,
                off,
            } => {
                let p = self.read(pc, st, dst)?;
                let v = self.read(pc, st, src)?;
                self.store(pc, st, p, off, size, v)?;
                let t = st.tainted(src);
                self.taint_slot(st, p, off, size, t);
                Ok(Step::Next(next))
            }
            Insn::Atomic {
                size,
                op,
                dst,
                src,
                off,
            } => {
                self.atomic(pc, st, size, op, dst, src, off)?;
                Ok(Step::Next(next))
            }
            Insn::LdLegacy { .. } => Err(err(
                pc,
                "insn.unsupported",
                "BPF_LD_ABS/BPF_LD_IND are not supported",
            )),
        }
    }

    /// The taint of a stack slot after a store of `size` bytes: a full
    /// store replaces it, a partial one adds to it.
    fn taint_slot(&self, st: &mut State, p: RegType, off: i16, size: Size, t: bool) {
        if let RegType::Stack { frame, off: so } = p {
            let at = (so as i64 + off as i64 + BPF_MAX_STACK_BYTES as i64) as usize / BPF_REG_SIZE;
            let f = &mut st.frames[frame as usize];
            if t {
                f.wide_slots |= 1 << at;
            } else if size == Size::DW {
                f.wide_slots &= !(1 << at);
            }
        }
    }

    fn operand(
        &self,
        pc: usize,
        st: &State,
        wide: bool,
        src: Operand,
    ) -> Result<RegType, VerifyError> {
        Ok(match src {
            Operand::Imm(i) => RegType::Scalar(Scalar::konst(if wide {
                i as i64 as u64
            } else {
                i as u32 as u64
            })),
            Operand::Reg(r) => self.read(pc, st, r)?,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn alu(
        &mut self,
        pc: usize,
        st: &mut State,
        wide: bool,
        op: AluOp,
        dst: Reg,
        src: Operand,
    ) -> Result<(), VerifyError> {
        let ts = matches!(src, Operand::Reg(r) if st.tainted(r));
        let t = match op {
            AluOp::Mov | AluOp::MovSx(_) => ts,
            _ => ts || st.tainted(dst),
        };
        if t && matches!(op, AluOp::Add | AluOp::Sub)
            && wide
            && (st.cur().regs[dst.index()].is_pointer()
                || matches!(src, Operand::Reg(r) if st.cur().regs[r.index()].is_pointer()))
        {
            // pointer arithmetic: the kernel marks the scalar precise
            return Err(err(
                pc,
                "loop.widened_precise",
                "a widened loop scalar is used as a pointer offset",
            ));
        }
        self.alu_inner(pc, st, wide, op, dst, src)?;
        if t && matches!(st.cur().regs[dst.index()], RegType::Scalar(_)) {
            st.set_taint(dst, true);
        }
        Ok(())
    }

    fn alu_inner(
        &mut self,
        pc: usize,
        st: &mut State,
        wide: bool,
        op: AluOp,
        dst: Reg,
        src: Operand,
    ) -> Result<(), VerifyError> {
        self.write_check(pc, dst)?;
        let bits = (if wide { u64::BITS } else { u32::BITS }) as i32;
        let finish = |s: Scalar| {
            if wide { s } else { Scalar::zext32(s) }
        };
        match op {
            AluOp::Mov => {
                let v = self.operand(pc, st, wide, src)?;
                let v = match v {
                    RegType::Scalar(s) => RegType::Scalar(finish(if wide {
                        s
                    } else {
                        Scalar::truncate(s, u32::BITS)
                    })),
                    p if wide => p,
                    p => {
                        return Err(err(
                            pc,
                            "alu.pointer_arith",
                            format!("32-bit move of pointer ({})", p.name()),
                        ));
                    }
                };
                match src {
                    Operand::Reg(r) if wide && r != dst && matches!(v, RegType::Scalar(_)) => {
                        st.copy_linked(dst, r);
                    }
                    _ => st.set(dst, v),
                }
                return Ok(());
            }
            AluOp::MovSx(from) => {
                let RegType::Scalar(s) = self.operand(pc, st, wide, src)? else {
                    return Err(err(
                        pc,
                        "alu.pointer_arith",
                        "sign-extending move of pointer",
                    ));
                };
                let s = if wide {
                    Scalar::sext(s, from as u32)
                } else {
                    Scalar::zext32(Scalar::sext(Scalar::truncate(s, u32::BITS), from as u32))
                };
                st.set(dst, RegType::Scalar(finish(s)));
                return Ok(());
            }
            AluOp::Neg => {
                let RegType::Scalar(s) = self.read(pc, st, dst)? else {
                    return Err(err(pc, "alu.pointer_arith", "negation of pointer"));
                };
                let r = match s.as_const() {
                    Some(c) => Scalar::konst(c.wrapping_neg()),
                    None => Scalar::UNKNOWN,
                };
                st.set(dst, RegType::Scalar(finish(r)));
                return Ok(());
            }
            _ => {}
        }
        let d = self.read(pc, st, dst)?;
        let s = self.operand(pc, st, wide, src)?;
        if let Operand::Imm(i) = src {
            if matches!(op, AluOp::Div | AluOp::Mod | AluOp::SDiv | AluOp::SMod) && i == 0 {
                return Err(err(pc, "alu.div_by_zero", "division by zero immediate"));
            }
            if matches!(op, AluOp::Lsh | AluOp::Rsh | AluOp::Arsh) && (i < 0 || i >= bits) {
                return Err(err(pc, "alu.invalid_shift", format!("invalid shift {i}")));
            }
        }
        match (d, s) {
            (RegType::Scalar(a), RegType::Scalar(b)) => {
                let (a, b) = if wide {
                    (a, b)
                } else {
                    (
                        Scalar::truncate(a, u32::BITS),
                        Scalar::truncate(b, u32::BITS),
                    )
                };
                // `is_safe_to_compute_dst_reg_range`: for these the kernel
                // marks the whole 64-bit register unknown, even for 32-bit
                // ops; doing the same keeps accepts kernel-compatible.
                let shift = matches!(op, AluOp::Lsh | AluOp::Rsh | AluOp::Arsh);
                let untracked = matches!(op, AluOp::Div | AluOp::Mod | AluOp::SDiv | AluOp::SMod)
                    || (shift && !b.as_const().is_some_and(|c| c < bits as u64));
                if untracked {
                    st.set(dst, RegType::Scalar(Scalar::UNKNOWN));
                    return Ok(());
                }
                let r = scalar_alu(op, wide, a, b);
                st.set(dst, RegType::Scalar(finish(r)));
                Ok(())
            }
            (p, RegType::Scalar(b)) if p.is_pointer() => {
                if !wide {
                    return Err(err(pc, "alu.pointer_arith", "32-bit pointer arithmetic"));
                }
                let neg = match op {
                    AluOp::Add => false,
                    AluOp::Sub => true,
                    _ => {
                        return Err(err(
                            pc,
                            "alu.pointer_arith",
                            format!("{op:?} on pointer ({}) prohibited", p.name()),
                        ));
                    }
                };
                let r = self.ptr_add(pc, st, p, b, neg)?;
                st.set(dst, r);
                Ok(())
            }
            (RegType::Scalar(a), p) if p.is_pointer() && op == AluOp::Add && wide => {
                let r = self.ptr_add(pc, st, p, a, false)?;
                st.set(dst, r);
                Ok(())
            }
            (RegType::Packet { .. }, RegType::Packet { .. }) if op == AluOp::Sub && wide => {
                st.set(dst, RegType::Scalar(Scalar::UNKNOWN));
                Ok(())
            }
            (d, s) => Err(err(
                pc,
                "alu.pointer_arith",
                format!("{op:?} between {} and {} prohibited", d.name(), s.name()),
            )),
        }
    }

    fn ptr_add(
        &mut self,
        pc: usize,
        st: &mut State,
        p: RegType,
        b: Scalar,
        neg: bool,
    ) -> Result<RegType, VerifyError> {
        let konst = b.as_const().map(|c| c as i64);
        let add_off = |off: i32, c: i64| -> Option<i32> {
            let c = if neg { c.checked_neg()? } else { c };
            let r = (off as i64).checked_add(c)?;
            (r.unsigned_abs() < MAX_VAR_OFF).then_some(r as i32)
        };
        let bad_off = || err(pc, "alu.pointer_offset", "pointer offset out of range");
        match p {
            RegType::Stack { frame, off } => {
                let Some(c) = konst else {
                    return Err(err(
                        pc,
                        "alu.stack_var_offset",
                        "variable offset stack pointers are not supported",
                    ));
                };
                Ok(RegType::Stack {
                    frame,
                    off: add_off(off, c).ok_or_else(bad_off)?,
                })
            }
            RegType::Mem { size, off, ref_id } => {
                let Some(c) = konst else {
                    return Err(err(
                        pc,
                        "alu.pointer_arith",
                        "variable offset into ringbuf memory is not supported",
                    ));
                };
                Ok(RegType::Mem {
                    size,
                    off: add_off(off, c).ok_or_else(bad_off)?,
                    ref_id,
                })
            }
            RegType::Packet { id, off, var } => match konst {
                Some(c) => Ok(RegType::Packet {
                    id,
                    off: add_off(off, c).ok_or_else(bad_off)?,
                    var,
                }),
                None => {
                    if neg {
                        return Err(err(
                            pc,
                            "alu.pointer_arith",
                            "subtracting a variable from a packet pointer",
                        ));
                    }
                    if b.umax > MAX_PACKET_OFF || b.smin < 0 {
                        return Err(err(
                            pc,
                            "alu.packet_var_too_large",
                            format!("variable packet offset up to {} exceeds 0xffff", b.umax),
                        ));
                    }
                    let nvar = Scalar::add(var, b);
                    if nvar.umax > MAX_PACKET_OFF {
                        return Err(err(
                            pc,
                            "alu.packet_var_too_large",
                            "accumulated variable packet offset exceeds 0xffff",
                        ));
                    }
                    Ok(RegType::Packet {
                        id: st.fresh_id(),
                        off,
                        var: nvar,
                    })
                }
            },
            RegType::MapValue { map, off, var } => match konst {
                Some(c) => Ok(RegType::MapValue {
                    map,
                    off: add_off(off, c).ok_or_else(bad_off)?,
                    var,
                }),
                None => {
                    if neg || b.umax >= MAX_VAR_OFF || b.smin < 0 {
                        return Err(err(
                            pc,
                            "alu.pointer_arith",
                            "unbounded or negative variable map value offset",
                        ));
                    }
                    Ok(RegType::MapValue {
                        map,
                        off,
                        var: Scalar::add(var, b),
                    })
                }
            },
            RegType::MapValueOrNull { .. }
            | RegType::MemOrNull { .. }
            | RegType::SocketOrNull { .. } => Err(err(
                pc,
                "mem.null_arith",
                format!("arithmetic on {} before null check", p.name()),
            )),
            other => Err(err(
                pc,
                "alu.pointer_arith",
                format!("arithmetic on {} prohibited", other.name()),
            )),
        }
    }

    /// Validate an access of `size` bytes at `p + off`; returns the kind of
    /// target for loads and stores.
    fn access(
        &mut self,
        pc: usize,
        st: &State,
        p: RegType,
        off: i16,
        size: Size,
        write: bool,
    ) -> Result<Target, VerifyError> {
        let n = size.bytes() as i64;
        match p {
            RegType::Ctx if self.prog.prog_type != ProgramType::Xdp => {
                self.ctx_access(pc, off as i32, size, write)
            }
            RegType::Ctx => {
                if write {
                    return Err(err(pc, "mem.ctx_write", "cannot write into xdp_md"));
                }
                let o = off as i32;
                if !(0..XDP_MD_SIZE).contains(&o) || o as i64 % n != 0 {
                    return Err(err(
                        pc,
                        "mem.ctx_invalid_access",
                        format!("invalid xdp_md access off={o} size={n}"),
                    ));
                }
                let field = o & !(XDP_MD_FIELD_SIZE - 1);
                match field {
                    XDP_DATA if size == Size::W => Ok(Target::CtxData),
                    XDP_DATA_END if size == Size::W => Ok(Target::CtxDataEnd),
                    // `__is_valid_xdp_access`: every field is a full u32
                    XDP_INGRESS_IFINDEX | XDP_RX_QUEUE_INDEX if size == Size::W => {
                        Ok(Target::Scalar(size))
                    }
                    _ => Err(err(
                        pc,
                        "mem.ctx_invalid_access",
                        format!("invalid xdp_md access off={o} size={n}"),
                    )),
                }
            }
            RegType::Packet { id, off: po, var } => {
                let total = po as i64 + off as i64;
                let range = st.range(id) as i64;
                if var.smin < 0 || total < 0 || total + n > range {
                    return Err(err(
                        pc,
                        "mem.packet_out_of_range",
                        format!(
                            "invalid access to packet, off={total} size={n}, R range={range} (check against data_end first)"
                        ),
                    ));
                }
                Ok(Target::Scalar(size))
            }
            RegType::Stack { frame, off: so } => {
                let total = so as i64 + off as i64;
                if total < -(BPF_MAX_STACK_BYTES as i64) || total + n > 0 {
                    return Err(err(
                        pc,
                        "mem.stack_out_of_bounds",
                        format!("invalid stack off={total} size={n}"),
                    ));
                }
                if total % n != 0 {
                    return Err(err(
                        pc,
                        "mem.stack_misaligned",
                        format!("misaligned stack access off={total} size={n}"),
                    ));
                }
                let sp = st.frames[frame as usize].subprog;
                let depth = (-total) as u32;
                self.stack_depth[sp] = self.stack_depth[sp].max(depth);
                Ok(Target::Stack {
                    frame,
                    at: (total + BPF_MAX_STACK_BYTES as i64) as usize,
                })
            }
            RegType::MapValue { map, off: mo, var } => {
                let def = &self.prog.maps[map as usize];
                let lo = mo as i64 + off as i64;
                let hi = lo + var.umax as i64 + n;
                if var.smin < 0 || lo < 0 || hi > def.value_size as i64 {
                    return Err(err(
                        pc,
                        "mem.map_value_out_of_bounds",
                        format!(
                            "invalid access to map value, value_size={} off={lo} size={n}",
                            def.value_size
                        ),
                    ));
                }
                Ok(Target::Scalar(size))
            }
            RegType::Mem {
                size: msz, off: mo, ..
            } => {
                let lo = mo as i64 + off as i64;
                if lo < 0 || lo + n > msz as i64 {
                    return Err(err(
                        pc,
                        "mem.ringbuf_out_of_bounds",
                        format!(
                            "invalid access to ringbuf record of {msz} bytes, off={lo} size={n}"
                        ),
                    ));
                }
                Ok(Target::Scalar(size))
            }
            RegType::RdonlyMem {
                size: msz, off: mo, ..
            } => {
                if write {
                    return Err(err(pc, "mem.rdonly_write", "write into read-only memory"));
                }
                let lo = mo as i64 + off as i64;
                if lo < 0 || lo + n > msz as i64 {
                    return Err(err(
                        pc,
                        "mem.rdonly_out_of_bounds",
                        format!("invalid access to {msz}-byte read-only memory, off={lo} size={n}"),
                    ));
                }
                Ok(Target::Scalar(size))
            }
            RegType::MapValueOrNull { .. }
            | RegType::MemOrNull { .. }
            | RegType::SocketOrNull { .. } => Err(err(
                pc,
                "mem.null_deref",
                format!("dereference of {} before null check", p.name()),
            )),
            RegType::Socket { .. } => Err(err(
                pc,
                "mem.unsupported_target",
                "access to bpf_sock fields is not supported",
            )),
            RegType::NotInit => Err(err(pc, "reg.uninit_read", "uninitialized base")),
            other => Err(err(
                pc,
                "mem.invalid_pointer",
                format!("invalid mem access through {}", other.name()),
            )),
        }
    }

    fn load(
        &mut self,
        pc: usize,
        st: &State,
        p: RegType,
        off: i16,
        size: Size,
    ) -> Result<RegType, VerifyError> {
        match self.access(pc, st, p, off, size, false)? {
            Target::CtxData => Ok(RegType::Packet {
                id: 0,
                off: 0,
                var: Scalar::konst(0),
            }),
            Target::CtxDataEnd => Ok(RegType::PacketEnd),
            Target::Scalar(sz) => Ok(RegType::Scalar(Scalar::unknown_bits(sz.bytes() * u8::BITS))),
            Target::Stack { frame, at } => {
                let slot = st.frames[frame as usize].stack[at / BPF_REG_SIZE];
                let n = size.bytes() as usize;
                let first = at % BPF_REG_SIZE;
                match slot {
                    Slot::Spill(r) if n == BPF_REG_SIZE => Ok(r),
                    Slot::Spill(RegType::Scalar(_)) => {
                        Ok(RegType::Scalar(Scalar::unknown_bits(n as u32 * u8::BITS)))
                    }
                    Slot::Spill(_) => Err(err(
                        pc,
                        "mem.pointer_partial_fill",
                        "partial read of a spilled pointer",
                    )),
                    Slot::Iter { .. } | Slot::Irq { .. } => Err(err(
                        pc,
                        "mem.kfunc_object",
                        "direct read of an iterator or irq flag on the stack",
                    )),
                    Slot::Bytes(mask) => {
                        let need = byte_mask(first, n);
                        if mask & need != need {
                            return Err(err(
                                pc,
                                "mem.uninit_stack_read",
                                format!(
                                    "invalid read from stack off={} size={n}",
                                    at as i64 - BPF_MAX_STACK_BYTES as i64
                                ),
                            ));
                        }
                        Ok(RegType::Scalar(Scalar::unknown_bits(n as u32 * u8::BITS)))
                    }
                }
            }
        }
    }

    fn store(
        &mut self,
        pc: usize,
        st: &mut State,
        p: RegType,
        off: i16,
        size: Size,
        v: RegType,
    ) -> Result<(), VerifyError> {
        match self.access(pc, st, p, off, size, true)? {
            Target::Stack { frame, at } => {
                let n = size.bytes() as usize;
                let slot = &mut st.frames[frame as usize].stack[at / BPF_REG_SIZE];
                if slot.is_kfunc_object() {
                    return Err(err(
                        pc,
                        "mem.kfunc_object",
                        "overwriting an iterator or irq flag on the stack",
                    ));
                }
                if n == BPF_REG_SIZE {
                    *slot = Slot::Spill(v);
                } else {
                    if v.is_pointer() {
                        return Err(err(
                            pc,
                            "mem.pointer_partial_spill",
                            "partial spill of a pointer",
                        ));
                    }
                    let mask = match *slot {
                        Slot::Bytes(m) => m,
                        _ => SLOT_INIT_ALL,
                    };
                    *slot = Slot::Bytes(mask | byte_mask(at % BPF_REG_SIZE, n));
                }
                Ok(())
            }
            Target::Scalar(_) => {
                if v.is_pointer() {
                    return Err(err(
                        pc,
                        "mem.pointer_leak",
                        format!("storing {} into memory other than the stack", v.name()),
                    ));
                }
                Ok(())
            }
            Target::CtxData | Target::CtxDataEnd => {
                unreachable!("ctx pointer fields are read only in access")
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn atomic(
        &mut self,
        pc: usize,
        st: &mut State,
        size: Size,
        op: AtomicOp,
        dst: Reg,
        src: Reg,
        off: i16,
    ) -> Result<(), VerifyError> {
        let p = self.read(pc, st, dst)?;
        let v = self.read(pc, st, src)?;
        if v.is_pointer() {
            return Err(err(
                pc,
                "atomic.pointer_operand",
                "atomic operand must be a scalar",
            ));
        }
        if op == AtomicOp::CmpXchg {
            let r0 = self.read(pc, st, Reg::R0)?;
            if r0.is_pointer() {
                return Err(err(
                    pc,
                    "atomic.pointer_operand",
                    "cmpxchg R0 must be a scalar",
                ));
            }
        }
        if !matches!(size, Size::W | Size::DW) {
            return Err(err(
                pc,
                "atomic.invalid_target",
                "BPF_ATOMIC needs a 4- or 8-byte operand",
            ));
        }
        let n = size.bytes() as i64;
        match p {
            RegType::Stack { .. } => {}
            RegType::MapValue { off: mo, var, .. } => {
                // atomics are always strictly aligned (`check_ptr_alignment`)
                let low = (var.var.value | var.var.mask) & (n as u64 - 1);
                if (mo as i64 + off as i64).rem_euclid(n) != 0 || low != 0 {
                    return Err(err(
                        pc,
                        "atomic.misaligned",
                        format!("misaligned atomic access to map value, size {n}"),
                    ));
                }
            }
            other => {
                return Err(err(
                    pc,
                    "atomic.invalid_target",
                    format!("BPF_ATOMIC into {} is not allowed", other.name()),
                ));
            }
        }
        // an atomic both reads and writes its target, which must hold a
        // scalar (an atomic on a spilled pointer would leak or forge it)
        if self.load(pc, st, p, off, size)?.is_pointer() {
            return Err(err(
                pc,
                "atomic.pointer_operand",
                "atomic on a spilled pointer",
            ));
        }
        self.store(pc, st, p, off, size, RegType::Scalar(Scalar::UNKNOWN))?;
        if let Target::Stack { frame, at } = self.access(pc, st, p, off, size, true)? {
            // the spill (if any) is now an unknown value
            let slot = &mut st.frames[frame as usize].stack[at / BPF_REG_SIZE];
            if let Slot::Spill(_) = slot {
                *slot = Slot::Bytes(0);
            }
        }
        let fetched = RegType::Scalar(if size == Size::W {
            Scalar::unknown_bits(u32::BITS)
        } else {
            Scalar::UNKNOWN
        });
        if op == AtomicOp::CmpXchg {
            st.set(Reg::R0, fetched);
        } else if op.fetches() {
            self.write_check(pc, src)?;
            st.set(src, fetched);
        }
        Ok(())
    }

    /// Bytes `[p, p + n)` must be readable (helper memory arguments).
    fn check_mem_read(
        &mut self,
        pc: usize,
        st: &State,
        p: RegType,
        n: u32,
        what: &str,
    ) -> Result<(), VerifyError> {
        if n == 0 {
            return Err(err(
                pc,
                "call.arg_type",
                format!("{what}: zero-sized memory"),
            ));
        }
        match p {
            RegType::Stack { frame, off } => {
                let lo = off as i64;
                let hi = lo + n as i64;
                if lo < -(BPF_MAX_STACK_BYTES as i64) || hi > 0 {
                    return Err(err(
                        pc,
                        "mem.stack_out_of_bounds",
                        format!("{what}: invalid indirect stack access off={lo} size={n}"),
                    ));
                }
                let sp = st.frames[frame as usize].subprog;
                self.stack_depth[sp] = self.stack_depth[sp].max((-lo) as u32);
                let fr = &st.frames[frame as usize];
                for b in lo..hi {
                    let at = (b + BPF_MAX_STACK_BYTES as i64) as usize;
                    let ok = match fr.stack[at / BPF_REG_SIZE] {
                        Slot::Spill(RegType::Scalar(_)) => true,
                        Slot::Spill(_) | Slot::Iter { .. } | Slot::Irq { .. } => false,
                        Slot::Bytes(m) => m & (1 << (at % BPF_REG_SIZE)) != 0,
                    };
                    if !ok {
                        return Err(err(
                            pc,
                            "mem.uninit_stack_read",
                            format!("{what}: invalid indirect read from stack off={b}"),
                        ));
                    }
                }
                Ok(())
            }
            RegType::Packet { .. }
            | RegType::MapValue { .. }
            | RegType::Mem { .. }
            | RegType::RdonlyMem { .. } => {
                // check the first and last byte with the ordinary rules
                let n = n as i64;
                let last =
                    i16::try_from(n - 1).map_err(|_| err(pc, "call.arg_type", "size too large"))?;
                self.access(pc, st, p, 0, Size::B, false)?;
                self.access(pc, st, p, last, Size::B, false)?;
                Ok(())
            }
            other => Err(err(
                pc,
                "call.arg_type",
                format!("{what}: expected pointer to memory, got {}", other.name()),
            )),
        }
    }

    fn arg(&self, pc: usize, st: &State, i: usize) -> Result<RegType, VerifyError> {
        let v = st.cur().regs[i];
        if matches!(v, RegType::NotInit) {
            return Err(err(
                pc,
                "reg.uninit_read",
                format!("helper argument r{i} !read_ok"),
            ));
        }
        Ok(v)
    }

    fn map_arg(&self, pc: usize, st: &State, i: usize) -> Result<u32, VerifyError> {
        match self.arg(pc, st, i)? {
            RegType::MapPtr { map } => Ok(map),
            other => Err(err(
                pc,
                "call.arg_type",
                format!("r{i}: expected map pointer, got {}", other.name()),
            )),
        }
    }

    fn scalar_arg(&self, pc: usize, st: &State, i: usize) -> Result<Scalar, VerifyError> {
        match self.arg(pc, st, i)? {
            RegType::Scalar(s) => Ok(s),
            other => Err(err(
                pc,
                "call.arg_type",
                format!("r{i}: expected scalar, got {}", other.name()),
            )),
        }
    }

    fn const_arg(&self, pc: usize, st: &State, i: usize) -> Result<u64, VerifyError> {
        if st.cur().wide_regs & (1 << i) != 0 {
            return Err(err(
                pc,
                "loop.widened_precise",
                "a widened loop scalar is used as a constant helper argument",
            ));
        }
        self.scalar_arg(pc, st, i)?.as_const().ok_or_else(|| {
            err(
                pc,
                "call.arg_type",
                format!("r{i}: expected a known constant"),
            )
        })
    }

    fn release(&self, pc: usize, st: &mut State, ref_id: u32) -> Result<(), VerifyError> {
        let Some(pos) = st.refs.iter().position(|r| r.id == ref_id) else {
            return Err(err(
                pc,
                "ref.release_invalid",
                "release of a reference that is not held",
            ));
        };
        st.refs.remove(pos);
        st.for_each_value(|r| {
            if r.ref_id() == Some(ref_id) {
                *r = RegType::NotInit;
            }
        });
        Ok(())
    }

    /// Context access for the non-XDP program types.
    fn ctx_access(
        &self,
        pc: usize,
        o: i32,
        size: Size,
        write: bool,
    ) -> Result<Target, VerifyError> {
        let n = size.bytes() as i32;
        let t = self.prog.prog_type;
        let bad = |why: &str| {
            err(
                pc,
                "mem.ctx_invalid_access",
                format!("invalid {t:?} context access off={o} size={n}: {why}"),
            )
        };
        if o < 0 || o % n != 0 {
            return Err(bad("negative or misaligned"));
        }
        match t {
            ProgramType::SchedCls => {
                if o >= SK_BUFF_SIZE || size != Size::W {
                    return Err(bad("only u32 fields of __sk_buff are supported"));
                }
                if write {
                    if !SKB_WRITE.contains(&o) {
                        return Err(err(
                            pc,
                            "mem.ctx_write",
                            format!("__sk_buff field at {o} is not writable"),
                        ));
                    }
                    return Ok(Target::Scalar(size));
                }
                match o {
                    SKB_DATA => Ok(Target::CtxData),
                    SKB_DATA_END => Ok(Target::CtxDataEnd),
                    _ if SKB_READ.contains(&o) => Ok(Target::Scalar(size)),
                    _ => Err(bad("field not supported")),
                }
            }
            ProgramType::Tracepoint | ProgramType::Kprobe => {
                if write {
                    return Err(err(
                        pc,
                        "mem.ctx_write",
                        format!("the {t:?} context is read only"),
                    ));
                }
                // `tp_prog_is_valid_access` / `kprobe_prog_is_valid_access`
                let (lo, hi) = if t == ProgramType::Tracepoint {
                    // the first bytes are the common fields
                    (TRACE_COMMON_SIZE, PERF_MAX_TRACE_SIZE)
                } else {
                    (0, PT_REGS_SIZE)
                };
                if o < lo || o + n > hi {
                    return Err(bad("outside the record"));
                }
                Ok(Target::Scalar(size))
            }
            ProgramType::Xdp => unreachable!("xdp_md is handled by access"),
        }
    }

    /// Bytes `[p, p + n)` are written by a helper (`ARG_PTR_TO_UNINIT_MEM`).
    fn check_mem_write(
        &mut self,
        pc: usize,
        st: &mut State,
        p: RegType,
        n: u32,
        what: &str,
    ) -> Result<(), VerifyError> {
        if n == 0 {
            return Err(err(
                pc,
                "call.arg_type",
                format!("{what}: zero-sized memory"),
            ));
        }
        match p {
            RegType::Stack { frame, off } => {
                let lo = off as i64;
                let hi = lo + n as i64;
                if lo < -(BPF_MAX_STACK_BYTES as i64) || hi > 0 {
                    return Err(err(
                        pc,
                        "mem.stack_out_of_bounds",
                        format!("{what}: invalid indirect stack access off={lo} size={n}"),
                    ));
                }
                let sp = st.frames[frame as usize].subprog;
                self.stack_depth[sp] = self.stack_depth[sp].max((-lo) as u32);
                let fr = &mut st.frames[frame as usize];
                for b in lo..hi {
                    let at = (b + BPF_MAX_STACK_BYTES as i64) as usize;
                    let slot = &mut fr.stack[at / BPF_REG_SIZE];
                    let mask = match *slot {
                        // an overwritten spill becomes unknown bytes
                        Slot::Spill(_) => SLOT_INIT_ALL,
                        Slot::Bytes(m) => m | (1 << (at % BPF_REG_SIZE)),
                        Slot::Iter { .. } | Slot::Irq { .. } => {
                            return Err(err(
                                pc,
                                "mem.kfunc_object",
                                format!("{what}: overwriting an iterator or irq flag"),
                            ));
                        }
                    };
                    *slot = Slot::Bytes(mask);
                }
                Ok(())
            }
            RegType::MapValue { .. } | RegType::Mem { .. } => {
                let last =
                    i16::try_from(n - 1).map_err(|_| err(pc, "call.arg_type", "size too large"))?;
                self.access(pc, st, p, 0, Size::B, true)?;
                self.access(pc, st, p, last, Size::B, true)?;
                Ok(())
            }
            other => Err(err(
                pc,
                "call.arg_type",
                format!(
                    "{what}: expected pointer to writable memory, got {}",
                    other.name()
                ),
            )),
        }
    }

    /// `bpf_loop(nr_loops, callback, callback_ctx, flags)`: the callback is
    /// explored as a call from this site, and again from its own exit
    /// (another iteration) until its entry state repeats; the path where
    /// it never runs (`nr_loops == 0`) is explored too.
    fn bpf_loop(&mut self, pc: usize, st: &mut State, next: usize) -> Result<Step, VerifyError> {
        self.scalar_arg(pc, st, 1)?;
        let entry = match self.arg(pc, st, 2)? {
            RegType::Func { entry } => entry as usize,
            other => {
                return Err(err(
                    pc,
                    "call.arg_type",
                    format!(
                        "r2: expected a callback (BPF_PSEUDO_FUNC), got {}",
                        other.name()
                    ),
                ));
            }
        };
        let arg = match self.arg(pc, st, 3)? {
            s @ RegType::Stack { .. } => s,
            RegType::Scalar(z) if z.as_const() == Some(0) => RegType::Scalar(z),
            other => {
                return Err(err(
                    pc,
                    "call.arg_type",
                    format!("r3: expected a stack pointer or NULL, got {}", other.name()),
                ));
            }
        };
        if self.const_arg(pc, st, 4)? != 0 {
            return Err(err(pc, "call.arg_type", "bpf_loop flags must be 0"));
        }
        if st.preempt > 0 {
            return Err(err(
                pc,
                "kfunc.preempt_region",
                "bpf_loop inside a bpf_preempt_disable region is not supported",
            ));
        }
        if let Some(why) = Self::kfunc_region(st, st.frames.len()) {
            return Err(err(
                pc,
                "kfunc.region",
                format!("bpf_loop inside a {why} is not supported"),
            ));
        }
        let mut skip = st.clone();
        skip.cur_mut().regs[ARG_REGS].fill(RegType::NotInit);
        skip.cur_mut().links[ARG_REGS].fill(0);
        skip.set(Reg::R0, RegType::Scalar(Scalar::UNKNOWN));
        self.enter_callback(pc, st, entry, next, Callback { call_pc: pc, arg })?;
        Ok(Step::Fork {
            taken: (next, skip),
            fall: entry,
        })
    }

    fn enter_callback(
        &self,
        pc: usize,
        st: &mut State,
        entry: usize,
        ret_pc: usize,
        cb: Callback,
    ) -> Result<(), VerifyError> {
        if st.frames.len() >= MAX_CALL_FRAMES {
            return Err(err(
                pc,
                "call.depth",
                "the call stack of 8 frames is too deep",
            ));
        }
        let sp = self.subprog_of(entry);
        if st.frames.iter().any(|f| f.subprog == sp) {
            return Err(err(pc, "call.recursion", "recursive callback"));
        }
        let frame_no = st.frames.len() as u8;
        let mut f = new_frame(sp, Some(ret_pc), frame_no);
        // r1: the iteration index, r2: the context argument
        f.regs[Reg::R1.index()] = RegType::Scalar(Scalar::UNKNOWN);
        f.regs[Reg::R2.index()] = cb.arg;
        f.callback = Some(cb);
        st.frames.push(f);
        st.cb_entry = true;
        Ok(())
    }

    /// A kfunc call (`CALL` with `src = 2`), named by [`Program::kfuncs`].
    fn kfunc(&mut self, pc: usize, st: &mut State, next: usize) -> Result<Step, VerifyError> {
        let Some(k) = self.prog.kfuncs.iter().find(|k| k.slot == pc) else {
            return Err(err(
                pc,
                "call.kfunc_unknown",
                "kfunc call without a name (Program::kfuncs)",
            ));
        };
        if !h::gpl_compatible(&self.prog.license) {
            return Err(err(
                pc,
                "kfunc.license",
                "kernel functions need a GPL-compatible license",
            ));
        }
        let mut ret = RegType::NotInit;
        match k.name.as_str() {
            "bpf_preempt_disable" => {
                st.preempt = st.preempt.checked_add(1).ok_or_else(|| {
                    err(
                        pc,
                        "kfunc.unbalanced",
                        "bpf_preempt_disable nesting overflow",
                    )
                })?;
            }
            "bpf_preempt_enable" => {
                if st.preempt == 0 {
                    return Err(err(
                        pc,
                        "kfunc.unbalanced",
                        "unmatched attempt to enable preemption (bpf_preempt_enable without bpf_preempt_disable)",
                    ));
                }
                st.preempt -= 1;
            }
            "bpf_rcu_read_lock" => {
                if st.rcu {
                    return Err(err(
                        pc,
                        "kfunc.rcu_nested",
                        "nested rcu read lock (kernel function bpf_rcu_read_lock)",
                    ));
                }
                st.rcu = true;
            }
            "bpf_rcu_read_unlock" => {
                if !st.rcu {
                    return Err(err(
                        pc,
                        "kfunc.unbalanced",
                        "unmatched rcu read unlock (kernel function bpf_rcu_read_unlock)",
                    ));
                }
                st.rcu = false;
            }
            "bpf_local_irq_save" => {
                let (frame, at) = self.kfunc_slot(pc, st, "bpf_local_irq_save")?;
                let id = st.fresh_id();
                st.frames[frame].stack[at] = Slot::Irq { id };
                st.irq.push(id);
            }
            "bpf_local_irq_restore" => {
                let (frame, at) = self.kfunc_slot(pc, st, "bpf_local_irq_restore")?;
                let Slot::Irq { id } = st.frames[frame].stack[at] else {
                    return Err(err(
                        pc,
                        "kfunc.arg_type",
                        "expected an irq flag saved by bpf_local_irq_save",
                    ));
                };
                if st.irq.last() != Some(&id) {
                    return Err(err(
                        pc,
                        "kfunc.irq_order",
                        "cannot restore irq state out of order",
                    ));
                }
                st.irq.pop();
                st.frames[frame].stack[at] = Slot::Bytes(0);
            }
            "bpf_iter_num_new" => {
                let (frame, at) = self.kfunc_slot(pc, st, "bpf_iter_num_new")?;
                self.scalar_arg(pc, st, 2)?;
                self.scalar_arg(pc, st, 3)?;
                let id = st.fresh_id();
                st.frames[frame].stack[at] = Slot::Iter {
                    id,
                    drained: false,
                    depth: 0,
                };
                // 0, -EINVAL or -E2BIG; the iterator is usable either way
                ret = RegType::Scalar(Scalar::UNKNOWN);
            }
            "bpf_iter_num_next" => {
                let (frame, at) = self.kfunc_slot(pc, st, "bpf_iter_num_next")?;
                let Slot::Iter { id, drained, depth } = st.frames[frame].stack[at] else {
                    return Err(err(
                        pc,
                        "kfunc.arg_type",
                        "expected an initialized iter_num as arg #0",
                    ));
                };
                // NULL and the iterator drained, or (while active) the
                // current value; a drained iterator stays drained
                let mut done = st.clone();
                done.frames[frame].stack[at] = Slot::Iter {
                    id,
                    drained: true,
                    depth,
                };
                self.clobber_call(&mut done, RegType::Scalar(Scalar::konst(0)));
                if drained {
                    *st = done;
                    return Ok(Step::Next(next));
                }
                st.frames[frame].stack[at] = Slot::Iter {
                    id,
                    drained: false,
                    depth: depth.saturating_add(1),
                };
                self.clobber_call(
                    st,
                    RegType::RdonlyMem {
                        size: size_of::<i32>() as u32,
                        off: 0,
                        iter: id,
                    },
                );
                return Ok(Step::Fork {
                    taken: (next, done),
                    fall: next,
                });
            }
            "bpf_iter_num_destroy" => {
                let (frame, at) = self.kfunc_slot(pc, st, "bpf_iter_num_destroy")?;
                let Slot::Iter { id, .. } = st.frames[frame].stack[at] else {
                    return Err(err(
                        pc,
                        "kfunc.arg_type",
                        "expected an initialized iter_num as arg #0",
                    ));
                };
                st.frames[frame].stack[at] = Slot::Bytes(0);
                // pointers into the destroyed iterator's state die with it
                let dead =
                    |r: &RegType| matches!(r, RegType::RdonlyMem { iter, .. } if *iter == id);
                for f in &mut st.frames {
                    for (i, r) in f.regs.iter_mut().enumerate() {
                        if dead(r) {
                            *r = RegType::NotInit;
                            f.links[i] = 0;
                        }
                    }
                    for slot in &mut f.stack {
                        if matches!(slot, Slot::Spill(r) if dead(r)) {
                            *slot = Slot::Bytes(0);
                        }
                    }
                }
            }
            other => {
                return Err(err(
                    pc,
                    "call.kfunc_unsupported",
                    format!("kfunc {other} is not supported"),
                ));
            }
        }
        self.clobber_call(st, ret);
        Ok(Step::Next(next))
    }

    /// r1-r5 are clobbered by a call, r0 is its result.
    fn clobber_call(&self, st: &mut State, r0: RegType) {
        st.cur_mut().regs[ARG_REGS].fill(RegType::NotInit);
        st.cur_mut().links[ARG_REGS].fill(0);
        st.set(Reg::R0, r0);
    }

    /// r1 of an iterator or irq-flag kfunc: an 8-byte aligned slot of the
    /// current frame's stack. Returns (frame, slot index). A new object may
    /// replace plain data but not a live iterator or flag.
    fn kfunc_slot(
        &mut self,
        pc: usize,
        st: &State,
        what: &str,
    ) -> Result<(usize, usize), VerifyError> {
        let RegType::Stack { frame, off } = self.arg(pc, st, 1)? else {
            return Err(err(
                pc,
                "kfunc.arg_type",
                format!("{what}: arg #0 must be a pointer to the stack"),
            ));
        };
        if frame as usize + 1 != st.frames.len()
            || off % BPF_REG_SIZE_OFF != 0
            || off < -(BPF_MAX_STACK_BYTES as i32)
            || off > -BPF_REG_SIZE_OFF
        {
            return Err(err(
                pc,
                "kfunc.arg_type",
                format!(
                    "{what}: arg #0 must be an aligned 8-byte slot of the current frame, got fp{off}"
                ),
            ));
        }
        let sp = st.frames[frame as usize].subprog;
        self.stack_depth[sp] = self.stack_depth[sp].max((-off) as u32);
        let at = ((off + BPF_MAX_STACK_BYTES as i32) / BPF_REG_SIZE_OFF) as usize;
        let creates = matches!(what, "bpf_local_irq_save" | "bpf_iter_num_new");
        if creates && st.frames[frame as usize].stack[at].is_kfunc_object() {
            return Err(err(
                pc,
                "kfunc.slot_in_use",
                format!("{what}: the slot already holds a live iterator or irq flag"),
            ));
        }
        Ok((frame as usize, at))
    }

    /// Why `st` cannot leave the program or the current function here, if
    /// it cannot: a held kfunc region or a live kfunc object on the stack
    /// of frames `from..`.
    fn kfunc_region(st: &State, from: usize) -> Option<&'static str> {
        if st.preempt > 0 {
            return Some("bpf_preempt_disable-ed region");
        }
        if st.rcu {
            return Some("bpf_rcu_read_lock-ed region");
        }
        let live =
            |pred: fn(&Slot) -> bool| st.frames[from..].iter().any(|f| f.stack.iter().any(pred));
        if !st.irq.is_empty() || live(|s| matches!(s, Slot::Irq { .. })) {
            return Some("bpf_local_irq_save-ed region");
        }
        if live(|s| matches!(s, Slot::Iter { .. })) {
            return Some("live bpf_iter_num (not destroyed)");
        }
        None
    }

    fn helper(&mut self, pc: usize, st: &mut State, id: i32) -> Result<(), VerifyError> {
        let ret = match id {
            h::MAP_LOOKUP_ELEM | h::MAP_UPDATE_ELEM | h::MAP_DELETE_ELEM => {
                let map = self.map_arg(pc, st, 1)?;
                let def = self.prog.maps[map as usize].clone();
                if def.kind == MapKind::RingBuf {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        format!("helper {id} cannot be used with ringbuf map {}", def.name),
                    ));
                }
                if def.kind == MapKind::ProgArray {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        format!(
                            "program array {} is only usable with bpf_tail_call",
                            def.name
                        ),
                    ));
                }
                let key = self.arg(pc, st, 2)?;
                self.check_mem_read(pc, st, key, def.key_size, "map key")?;
                match id {
                    h::MAP_LOOKUP_ELEM => RegType::MapValueOrNull {
                        map,
                        id: st.fresh_id(),
                    },
                    h::MAP_UPDATE_ELEM => {
                        let val = self.arg(pc, st, 3)?;
                        self.check_mem_read(pc, st, val, def.value_size, "map value")?;
                        self.scalar_arg(pc, st, 4)?;
                        RegType::Scalar(Scalar::UNKNOWN)
                    }
                    _ => {
                        if def.kind.is_array() {
                            return Err(err(
                                pc,
                                "call.arg_type",
                                "bpf_map_delete_elem on an array map",
                            ));
                        }
                        RegType::Scalar(Scalar::UNKNOWN)
                    }
                }
            }
            h::KTIME_GET_NS | h::GET_CURRENT_PID_TGID | h::GET_CURRENT_UID_GID => {
                RegType::Scalar(Scalar::UNKNOWN)
            }
            h::GET_CURRENT_COMM => {
                let size = self.const_arg(pc, st, 2)?;
                let size32 = u32::try_from(size)
                    .map_err(|_| err(pc, "call.arg_type", "comm buffer size too large"))?;
                let buf = self.arg(pc, st, 1)?;
                self.check_mem_write(pc, st, buf, size32, "comm buffer")?;
                RegType::Scalar(Scalar::UNKNOWN)
            }
            h::TAIL_CALL => {
                if !matches!(self.arg(pc, st, 1)?, RegType::Ctx) {
                    return Err(err(pc, "call.arg_type", "r1 must be the context"));
                }
                let map = self.map_arg(pc, st, 2)?;
                if self.prog.maps[map as usize].kind != MapKind::ProgArray {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        "bpf_tail_call needs a program array",
                    ));
                }
                self.scalar_arg(pc, st, 3)?;
                if let Some(r) = st.refs.first() {
                    return Err(err(
                        pc,
                        "call.tail_call_ref",
                        format!(
                            "tail_call would lead to reference leak (id={} acquired at insn {})",
                            r.id, r.acquired_at
                        ),
                    ));
                }
                if st.preempt > 0 {
                    return Err(err(
                        pc,
                        "kfunc.preempt_region",
                        "tail_call cannot be used inside a bpf_preempt_disable region",
                    ));
                }
                if let Some(why) = Self::kfunc_region(st, 0) {
                    return Err(err(
                        pc,
                        "kfunc.region",
                        format!("tail_call cannot be used with a {why}"),
                    ));
                }
                if self.subprogs.len() > 1 {
                    return Err(err(
                        pc,
                        "call.tail_call_subprogs",
                        "tail calls in programs with subprograms or callbacks are not supported",
                    ));
                }
                // on success control never returns; on failure execution
                // continues with r0 unreadable (RET_VOID)
                RegType::NotInit
            }
            h::GET_PRANDOM_U32 | h::GET_SMP_PROCESSOR_ID => {
                RegType::Scalar(Scalar::unknown_bits(u32::BITS))
            }
            h::XDP_ADJUST_HEAD => {
                if !matches!(self.arg(pc, st, 1)?, RegType::Ctx) {
                    return Err(err(pc, "call.arg_type", "r1 must be the xdp_md context"));
                }
                self.scalar_arg(pc, st, 2)?;
                // every packet pointer is invalidated (`clear_all_pkt_pointers`)
                st.for_each_value(|r| {
                    if matches!(r, RegType::Packet { .. } | RegType::PacketEnd) {
                        *r = RegType::NotInit;
                    }
                });
                st.pkt_ranges.clear();
                RegType::Scalar(Scalar::UNKNOWN)
            }
            h::RINGBUF_RESERVE => {
                let map = self.map_arg(pc, st, 1)?;
                let def = &self.prog.maps[map as usize];
                if def.kind != MapKind::RingBuf {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        "bpf_ringbuf_reserve needs a ringbuf map",
                    ));
                }
                let size = self.const_arg(pc, st, 2)?;
                if size == 0 || size > def.max_entries as u64 / RINGBUF_MAX_RECORD_SHARE {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        format!("invalid ringbuf record size {size}"),
                    ));
                }
                if self.const_arg(pc, st, 3)? != 0 {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        "bpf_ringbuf_reserve flags must be 0",
                    ));
                }
                let ref_id = st.fresh_id();
                let frame = (st.frames.len() - 1) as u8;
                st.refs.push(RefEntry {
                    id: ref_id,
                    kind: RefKind::Ringbuf,
                    acquired_at: pc,
                    frame,
                });
                RegType::MemOrNull {
                    size: size as u32,
                    id: st.fresh_id(),
                    ref_id,
                }
            }
            h::RINGBUF_SUBMIT | h::RINGBUF_DISCARD => {
                let p = self.arg(pc, st, 1)?;
                let RegType::Mem { off, ref_id, .. } = p else {
                    return Err(err(
                        pc,
                        "ref.release_invalid",
                        format!("r1 must be a reserved ringbuf record, got {}", p.name()),
                    ));
                };
                if off != 0 {
                    return Err(err(
                        pc,
                        "ref.release_offset",
                        "r1 must have zero offset when passed to release func",
                    ));
                }
                self.scalar_arg(pc, st, 2)?;
                self.release(pc, st, ref_id)?;
                RegType::NotInit
            }
            h::RINGBUF_OUTPUT => {
                let map = self.map_arg(pc, st, 1)?;
                if self.prog.maps[map as usize].kind != MapKind::RingBuf {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        "bpf_ringbuf_output needs a ringbuf map",
                    ));
                }
                let size = self.const_arg(pc, st, 3)?;
                let data = self.arg(pc, st, 2)?;
                let size32 = u32::try_from(size)
                    .map_err(|_| err(pc, "call.arg_type", "ringbuf output size too large"))?;
                self.check_mem_read(pc, st, data, size32, "ringbuf output data")?;
                self.scalar_arg(pc, st, 4)?;
                RegType::Scalar(Scalar::UNKNOWN)
            }
            h::SK_LOOKUP_TCP => {
                if !matches!(self.arg(pc, st, 1)?, RegType::Ctx) {
                    return Err(err(pc, "call.arg_type", "r1 must be the xdp_md context"));
                }
                let size = self.const_arg(pc, st, 3)?;
                if size != h::SOCK_TUPLE_IPV4 as u64 && size != h::SOCK_TUPLE_IPV6 as u64 {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        format!("invalid tuple size {size}"),
                    ));
                }
                let tuple = self.arg(pc, st, 2)?;
                self.check_mem_read(pc, st, tuple, size as u32, "socket tuple")?;
                self.scalar_arg(pc, st, 4)?;
                if self.const_arg(pc, st, 5)? != 0 {
                    return Err(err(
                        pc,
                        "call.arg_type",
                        "bpf_sk_lookup_tcp flags must be 0",
                    ));
                }
                let ref_id = st.fresh_id();
                let frame = (st.frames.len() - 1) as u8;
                st.refs.push(RefEntry {
                    id: ref_id,
                    kind: RefKind::Socket,
                    acquired_at: pc,
                    frame,
                });
                RegType::SocketOrNull {
                    id: st.fresh_id(),
                    ref_id,
                }
            }
            h::SK_RELEASE => {
                let p = self.arg(pc, st, 1)?;
                let RegType::Socket { ref_id } = p else {
                    return Err(err(
                        pc,
                        "ref.release_invalid",
                        format!("r1 must be an acquired socket, got {}", p.name()),
                    ));
                };
                self.release(pc, st, ref_id)?;
                RegType::Scalar(Scalar::UNKNOWN)
            }
            other => {
                return Err(err(
                    pc,
                    "call.unknown_helper",
                    format!("helper {other} is not supported"),
                ));
            }
        };
        st.cur_mut().regs[ARG_REGS].fill(RegType::NotInit);
        st.cur_mut().links[ARG_REGS].fill(0);
        // void helpers (ringbuf submit/discard) leave r0 unreadable, as the
        // kernel's RET_VOID does
        st.set(Reg::R0, ret);
        Ok(())
    }

    fn exit(&mut self, pc: usize, st: &mut State) -> Result<Step, VerifyError> {
        let r0 = self.read(pc, st, Reg::R0)?;
        let depth = st.frames.len() - 1;
        if depth == 0 {
            if !matches!(r0, RegType::Scalar(_)) {
                return Err(err(
                    pc,
                    "exit.r0_not_scalar",
                    format!("R0 at program exit is {}, not a scalar", r0.name()),
                ));
            }
            if let Some(r) = st.refs.first() {
                return Err(err(
                    pc,
                    "ref.leak",
                    format!(
                        "Unreleased reference id={} ({:?}) acquired at insn {}",
                        r.id, r.kind, r.acquired_at
                    ),
                ));
            }
            if st.preempt > 0 {
                return Err(err(
                    pc,
                    "kfunc.preempt_region",
                    "BPF_EXIT instruction in main prog cannot be used inside bpf_preempt_disable-ed region",
                ));
            }
            if let Some(why) = Self::kfunc_region(st, 0) {
                return Err(err(
                    pc,
                    "kfunc.region",
                    format!("BPF_EXIT instruction in main prog cannot be used with a {why}"),
                ));
            }
            return Ok(Step::Done);
        }
        if st.preempt > 0 {
            return Err(err(
                pc,
                "kfunc.preempt_region",
                "returning from a subprogram inside a bpf_preempt_disable region is not supported",
            ));
        }
        if let Some(why) = Self::kfunc_region(st, depth) {
            return Err(err(
                pc,
                "kfunc.region",
                format!("returning from a subprogram with a {why} is not supported"),
            ));
        }
        if let Some(r) = st.refs.iter().find(|r| r.frame as usize == depth) {
            return Err(err(
                pc,
                "ref.leak",
                format!(
                    "reference id={} acquired at insn {} is still held when its subprogram returns",
                    r.id, r.acquired_at
                ),
            ));
        }
        // nothing may keep pointing into the dying frame
        let dying = depth as u8;
        let points_into =
            |r: &RegType| matches!(r, RegType::Stack { frame, .. } if *frame == dying);
        if points_into(&r0) {
            return Err(err(
                pc,
                "exit.stack_ptr_escape",
                "returning a pointer to the callee stack",
            ));
        }
        for f in &st.frames[..depth] {
            let bad = f.regs.iter().any(points_into)
                || f.stack
                    .iter()
                    .any(|s| matches!(s, Slot::Spill(r) if points_into(r)));
            if bad {
                return Err(err(
                    pc,
                    "exit.stack_ptr_escape",
                    "a caller holds a pointer to the callee stack",
                ));
            }
        }
        let callee = st.frames.pop().expect("callee frame");
        let ret_pc = callee.return_pc.expect("callee has a return pc");
        if let Some(cb) = callee.callback {
            if callee.wide_regs & R0_MASK != 0 {
                return Err(err(
                    pc,
                    "loop.widened_precise",
                    "a widened loop scalar is a callback's return value",
                ));
            }
            match r0 {
                RegType::Scalar(s) if s.umax <= LOOP_CALLBACK_MAX_RET => {}
                other => {
                    return Err(err(
                        pc,
                        "exit.callback_ret",
                        format!(
                            "bpf_loop callback must return 0 or 1, R0 is {}",
                            match other {
                                RegType::Scalar(s) => format!("in [{}, {}]", s.umin, s.umax),
                                p => p.name().to_owned(),
                            }
                        ),
                    ));
                }
            }
            // another iteration, or back to the caller with r0 = the
            // iteration count
            let mut again = st.clone();
            let entry = self.subprogs[callee.subprog].start;
            self.enter_callback(pc, &mut again, entry, ret_pc, cb)?;
            let caller = st.cur_mut();
            caller.regs[Reg::R0.index()] = RegType::Scalar(Scalar::UNKNOWN);
            caller.regs[ARG_REGS].fill(RegType::NotInit);
            caller.links[CALLER_SAVED].fill(0);
            return Ok(Step::Fork {
                taken: (entry, again),
                fall: ret_pc,
            });
        }
        let caller = st.cur_mut();
        caller.regs[Reg::R0.index()] = r0;
        caller.regs[ARG_REGS].fill(RegType::NotInit);
        caller.links[CALLER_SAVED].fill(0);
        caller.wide_regs = (caller.wide_regs & !CALLER_SAVED_MASK) | (callee.wide_regs & R0_MASK);
        Ok(Step::Jump(ret_pc))
    }

    #[allow(clippy::too_many_arguments)]
    fn cond(
        &mut self,
        pc: usize,
        st: &mut State,
        wide: bool,
        op: JmpOp,
        dst: Reg,
        src: Operand,
        target: usize,
        fall: usize,
    ) -> Result<Step, VerifyError> {
        let a = self.read(pc, st, dst)?;
        let b = self.operand(pc, st, wide, src)?;
        let src_reg = match src {
            Operand::Reg(r) => Some(r),
            Operand::Imm(_) => None,
        };
        let tainted = st.tainted(dst) || src_reg.is_some_and(|r| st.tainted(r));
        let (taken, fallen): (Option<State>, Option<State>) = match (a, b) {
            (RegType::Scalar(x), RegType::Scalar(y)) => {
                let mut t = None;
                let mut f = None;
                if let Some((x1, y1)) = refine_jmp(op, wide, x, y, true) {
                    let mut s = st.clone();
                    s.set_narrowed(dst, x1);
                    if let Some(r) = src_reg {
                        s.set_narrowed(r, y1);
                    }
                    t = Some(s);
                }
                if let Some((x1, y1)) = refine_jmp(op, wide, x, y, false) {
                    let mut s = st.clone();
                    s.set_narrowed(dst, x1);
                    if let Some(r) = src_reg {
                        s.set_narrowed(r, y1);
                    }
                    f = Some(s);
                }
                // a decided branch makes the kernel mark both operands
                // precise (`is_branch_taken`)
                if tainted && (t.is_none() || f.is_none()) {
                    return Err(err(
                        pc,
                        "loop.widened_precise",
                        "a widened loop scalar decides a branch",
                    ));
                }
                (t, f)
            }
            (p, RegType::Scalar(z)) | (RegType::Scalar(z), p)
                if is_or_null(&p)
                    && z.as_const() == Some(0)
                    && matches!(op, JmpOp::Eq | JmpOp::Ne) =>
            {
                if !wide {
                    return Err(err(
                        pc,
                        "jmp.pointer_compare",
                        "32-bit null check of a pointer",
                    ));
                }
                let mut null = st.clone();
                let mut nonnull = st.clone();
                mark_null(pc, self, &mut null, &p, true)?;
                mark_null(pc, self, &mut nonnull, &p, false)?;
                if op == JmpOp::Eq {
                    (Some(null), Some(nonnull))
                } else {
                    (Some(nonnull), Some(null))
                }
            }
            // a pointer known to be non-NULL compared with 0: the branch
            // is decided (`is_branch_taken`)
            (RegType::RdonlyMem { .. }, RegType::Scalar(z))
            | (RegType::Scalar(z), RegType::RdonlyMem { .. })
                if wide && z.as_const() == Some(0) && matches!(op, JmpOp::Eq | JmpOp::Ne) =>
            {
                if op == JmpOp::Eq {
                    (None, Some(st.clone()))
                } else {
                    (Some(st.clone()), None)
                }
            }
            (RegType::Packet { id, off, var }, RegType::PacketEnd)
            | (RegType::PacketEnd, RegType::Packet { id, off, var }) => {
                if !wide {
                    return Err(err(
                        pc,
                        "jmp.pointer_compare",
                        "32-bit packet pointer comparison",
                    ));
                }
                let op = if matches!(a, RegType::PacketEnd) {
                    op.swap()
                } else {
                    op
                };
                // `op` now reads `pkt op pkt_end`
                let mut t = st.clone();
                let mut f = st.clone();
                // `find_good_pkt_pointers`: no range unless the whole
                // variable plus constant offset stays within MAX_PACKET_OFF
                let good = (0..=MAX_PACKET_OFF as i32).contains(&off)
                    && var.umax <= MAX_PACKET_OFF
                    && var.umax + off as u64 <= MAX_PACKET_OFF;
                match op {
                    JmpOp::Gt | JmpOp::Ge => {
                        if good {
                            f.set_range(id, off as u32);
                        }
                    }
                    JmpOp::Lt | JmpOp::Le => {
                        if good {
                            t.set_range(id, off as u32);
                        }
                    }
                    JmpOp::Eq | JmpOp::Ne => {}
                    _ => {
                        return Err(err(
                            pc,
                            "jmp.pointer_compare",
                            "signed or bit-test comparison of packet pointers",
                        ));
                    }
                }
                (Some(t), Some(f))
            }
            (x, y) => {
                return Err(err(
                    pc,
                    "jmp.pointer_compare",
                    format!(
                        "comparison between {} and {} prohibited",
                        x.name(),
                        y.name()
                    ),
                ));
            }
        };
        match (taken, fallen) {
            (Some(t), Some(f)) => {
                *st = f;
                Ok(Step::Fork {
                    taken: (target, t),
                    fall,
                })
            }
            (Some(t), None) => {
                *st = t;
                Ok(Step::Jump(target))
            }
            (None, Some(f)) => {
                *st = f;
                Ok(Step::Next(fall))
            }
            (None, None) => Err(err(pc, "internal.no_successor", "both branches infeasible")),
        }
    }
}

enum Target {
    CtxData,
    CtxDataEnd,
    Scalar(Size),
    Stack { frame: u8, at: usize },
}

#[cfg(vesper_port)]
#[allow(dead_code)]
fn byte_mask(first: usize, n: usize) -> u8 {
    crate::port::ffi::verifier_byte_mask(first as u64, n as u64) as u8
}

#[cfg(not(vesper_port))]
#[allow(dead_code)]
fn byte_mask(first: usize, n: usize) -> u8 {
    byte_mask_reference(first, n)
}

#[cfg(any(test, not(vesper_port)))]
#[allow(dead_code)]
fn byte_mask_reference(first: usize, n: usize) -> u8 {
    let m: u16 = ((1u16 << n) - 1) << first;
    m as u8
}

/// The kernel's rounding of a subprogram's stack depth (at least one
/// granule of `STACK_DEPTH_ALIGN` bytes).
#[cfg(vesper_port)]
pub(crate) fn round_stack(d: u32) -> u32 {
    crate::port::ffi::verifier_round_stack(d as u64) as u32
}

#[cfg(not(vesper_port))]
pub(crate) fn round_stack(d: u32) -> u32 {
    round_stack_reference(d)
}

#[cfg(any(test, not(vesper_port)))]
pub(crate) fn round_stack_reference(d: u32) -> u32 {
    // Wraps like the kernel's u32 `round_up` (and the port), so the largest depths
    // do not trip overflow checks.
    d.max(1)
        .div_ceil(STACK_DEPTH_ALIGN)
        .wrapping_mul(STACK_DEPTH_ALIGN)
}

#[cfg(vesper_port)]
fn reg_or_null_tag_and_id(p: &RegType) -> (u64, u64) {
    const T_OTHER: u64 = 0;
    const T_MAP_VALUE_OR_NULL: u64 = 9;
    const T_MEM_OR_NULL: u64 = 11;
    const T_SOCKET_OR_NULL: u64 = 14;
    match *p {
        RegType::MapValueOrNull { id, .. } => (T_MAP_VALUE_OR_NULL, u64::from(id)),
        RegType::MemOrNull { id, .. } => (T_MEM_OR_NULL, u64::from(id)),
        RegType::SocketOrNull { id, .. } => (T_SOCKET_OR_NULL, u64::from(id)),
        _ => (T_OTHER, 0),
    }
}

#[cfg(vesper_port)]
#[allow(dead_code)]
fn is_or_null(p: &RegType) -> bool {
    let (tag, _) = reg_or_null_tag_and_id(p);
    crate::port::ffi::verifier_reg_is_or_null(tag)
}

#[cfg(not(vesper_port))]
#[allow(dead_code)]
fn is_or_null(p: &RegType) -> bool {
    is_or_null_reference(p)
}

#[cfg(any(test, not(vesper_port)))]
#[allow(dead_code)]
fn is_or_null_reference(p: &RegType) -> bool {
    matches!(
        p,
        RegType::MapValueOrNull { .. } | RegType::MemOrNull { .. } | RegType::SocketOrNull { .. }
    )
}

#[cfg(vesper_port)]
#[allow(dead_code)]
fn null_id(p: &RegType) -> u32 {
    let (tag, id) = reg_or_null_tag_and_id(p);
    crate::port::ffi::verifier_reg_null_id(tag, id) as u32
}

#[cfg(not(vesper_port))]
#[allow(dead_code)]
fn null_id(p: &RegType) -> u32 {
    null_id_reference(p)
}

#[cfg(any(test, not(vesper_port)))]
#[allow(dead_code)]
fn null_id_reference(p: &RegType) -> u32 {
    match *p {
        RegType::MapValueOrNull { id, .. }
        | RegType::MemOrNull { id, .. }
        | RegType::SocketOrNull { id, .. } => id,
        _ => 0,
    }
}

/// Resolve every copy of a maybe-null pointer (same id) on one branch.
fn mark_null(
    pc: usize,
    v: &Verifier<'_>,
    st: &mut State,
    p: &RegType,
    is_null: bool,
) -> Result<(), VerifyError> {
    let id = null_id(p);
    let _ = (pc, v);
    st.for_each_value(|r| {
        if null_id(r) == id && is_or_null(r) {
            *r = if is_null {
                RegType::Scalar(Scalar::konst(0))
            } else {
                match *r {
                    RegType::MapValueOrNull { map, .. } => RegType::MapValue {
                        map,
                        off: 0,
                        var: Scalar::konst(0),
                    },
                    RegType::MemOrNull { size, ref_id, .. } => RegType::Mem {
                        size,
                        off: 0,
                        ref_id,
                    },
                    RegType::SocketOrNull { ref_id, .. } => RegType::Socket { ref_id },
                    other => other,
                }
            };
        }
    });
    if is_null && let Some(rid) = p.ref_id() {
        // a failed acquire holds nothing (`release_reference_state`)
        st.refs.retain(|r| r.id != rid);
    }
    Ok(())
}

/// The abstract result of a scalar ALU op on already-truncated operands.
pub fn scalar_alu(op: AluOp, wide: bool, a: Scalar, b: Scalar) -> Scalar {
    crate::port::ffi::verifier_scalar_alu(op, wide, a, b)
}

/// Refine `(a, b)` assuming `a op b` holds (`holds = true`) or does not.
/// `None` means that outcome is impossible.
pub fn refine_jmp(
    op: JmpOp,
    wide: bool,
    a: Scalar,
    b: Scalar,
    holds: bool,
) -> Option<(Scalar, Scalar)> {
    crate::port::ffi::verifier_refine_jmp(op, wide, a, b, holds)
}

/// Used by tests: the abstract value of a constant.
pub fn sext_imm(imm: i32, bits: u32) -> u64 {
    crate::port::ffi::verifier_sext_imm(imm, bits)
}

#[cfg(all(test, vesper_port))]
mod round_stack_differential {
    use super::*;

    #[test]
    fn vesper_round_stack_matches_reference() {
        for d in [
            0u32,
            1,
            2,
            31,
            32,
            33,
            63,
            64,
            65,
            512,
            513,
            u32::MAX - 32,
            u32::MAX - 31,
            u32::MAX,
        ] {
            assert_eq!(round_stack(d), round_stack_reference(d), "d={d}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_round_stack() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ = std::hint::black_box(round_stack(129));
        };
        let mut rust = || {
            let _ = std::hint::black_box(round_stack_reference(129));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "verifier::round_stack port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod byte_mask_differential {
    use super::*;

    #[test]
    fn vesper_byte_mask_matches_reference() {
        for first in 0usize..=8 {
            for n in 0usize..=8 {
                assert_eq!(
                    byte_mask(first, n),
                    byte_mask_reference(first, n),
                    "first={first}, n={n}"
                );
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_byte_mask() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ = std::hint::black_box(byte_mask(2, 4));
        };
        let mut rust = || {
            let _ = std::hint::black_box(byte_mask_reference(2, 4));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "verifier::byte_mask port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(all(test, vesper_port))]
mod or_null_differential {
    use super::*;

    #[test]
    fn vesper_is_or_null_and_null_id_match_reference() {
        let cases = [
            RegType::NotInit,
            RegType::Scalar(Scalar::konst(42)),
            RegType::MapValueOrNull { map: 0, id: 7 },
            RegType::MemOrNull {
                size: 16,
                id: 11,
                ref_id: 3,
            },
            RegType::SocketOrNull { id: 19, ref_id: 5 },
            RegType::Socket { ref_id: 5 },
        ];
        for r in &cases {
            assert_eq!(is_or_null(r), is_or_null_reference(r), "r={r:?}");
            assert_eq!(null_id(r), null_id_reference(r), "r={r:?}");
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_or_null() {
        const WARMUP: usize = 200;
        const ITERS: usize = 50_000;
        const EPOCHS: usize = 7;
        let r = RegType::MemOrNull {
            size: 16,
            id: 11,
            ref_id: 3,
        };
        let time = |f: &mut dyn FnMut()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let mut port = || {
            let _ = std::hint::black_box((is_or_null(&r), null_id(&r)));
        };
        let mut rust = || {
            let _ = std::hint::black_box((is_or_null_reference(&r), null_id_reference(&r)));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (
                time(&mut port),
                time(&mut rust),
                time(&mut rust),
                time(&mut port),
            );
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "verifier::or_null port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
