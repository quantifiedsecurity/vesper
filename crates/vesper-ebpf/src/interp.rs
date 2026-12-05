//! A concrete userspace eBPF interpreter for XDP, tc (`sched_cls`),
//! tracepoint and kprobe programs ([`Input`]), used to execute verified
//! programs over fixtures and to check the verifier: every
//! value carries its provenance, and any access outside the region a
//! pointer was derived from, any read of uninitialised stack, any use of a
//! released reference and any reference still held at exit is an
//! [`InterpError`]. An accepted program that faults here is a verifier bug.
//!
//! Contexts are modelled as the kernel lays them out: `struct xdp_md`,
//! `struct __sk_buff` built from [`SkbMeta`] (what `BPF_PROG_TEST_RUN`
//! derives from a packet on `lo`), a tracepoint record (common fields
//! unreadable) and `pt_regs`. Tail calls run installed targets
//! ([`Env::install_tail_call`]) with the kernel's 33-call limit; the
//! generic kfuncs of [`crate::helpers::KFUNCS`] (RCU and irq-flag regions,
//! `bpf_iter_num_*`) run with kernel semantics.
//!
//! Single-CPU model: per-CPU maps hold the value of CPU [`Env::cpu`].
//! No real clock is read; `bpf_ktime_get_ns` returns [`Env::now_ns`].

#![cfg_attr(vesper_port, allow(dead_code, unused_imports))]

use crate::helpers as h;
use crate::insn::{
    AluOp, AtomicOp, CallTarget, Endian, Imm64, Insn, JmpOp, MAX_BPF_REG, Operand, Reg, Size,
    decode_all,
};
use crate::program::{MapDef, MapKind, Program, ProgramType};
use crate::scalar::sext_const;
use crate::verifier::{
    BPF_REG_SIZE, MAX_CALL_FRAMES, PERF_MAX_TRACE_SIZE, PT_REGS_SIZE, SK_BUFF_SIZE, SKB_DATA,
    SKB_DATA_END, SKB_WRITE, TRACE_COMMON_SIZE, XDP_MD_SIZE, skb, xdp_md,
};
use crate::wire::ETH_ALEN;
use std::collections::HashMap;
use std::fmt;
use std::sync::Arc;

/// Concrete ALU semantics (RFC 9669 §4.1) on 64-bit register values; for
/// 32-bit ops the operands are truncated and the result zero-extended.
pub fn alu_concrete(op: AluOp, wide: bool, a: u64, b: u64) -> u64 {
    crate::port::ffi::interp_alu_concrete(op, wide, a, b)
}

/// Concrete conditional-jump semantics.
pub fn cmp_concrete(op: JmpOp, wide: bool, a: u64, b: u64) -> bool {
    crate::port::ffi::interp_cmp_concrete(op, wide, a, b)
}

/// Concrete `BPF_END` semantics on a little-endian target.
pub fn endian(kind: Endian, bits: u8, v: u64) -> u64 {
    crate::port::ffi::interp_endian(kind, bits, v)
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum InterpError {
    Decode(String),
    /// The input does not fit the program type (wrong variant, record or
    /// `pt_regs` of the wrong size).
    BadInput(String),
    UninitRegister {
        pc: usize,
        reg: u8,
    },
    InvalidAccess {
        pc: usize,
        detail: String,
    },
    UninitStackRead {
        pc: usize,
        off: i64,
    },
    BadHelperArg {
        pc: usize,
        detail: String,
    },
    UnsupportedInsn {
        pc: usize,
    },
    ReferenceLeak {
        pc: usize,
        count: usize,
    },
    InsnBudget,
    CallDepth {
        pc: usize,
    },
    PcOutOfRange {
        pc: usize,
    },
}

impl fmt::Display for InterpError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for InterpError {}

type RegionId = u32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Value {
    v: u64,
    prov: Option<RegionId>,
}

impl Value {
    fn scalar(v: u64) -> Value {
        Value { v, prov: None }
    }
}

#[derive(Clone, Debug)]
enum Kind {
    Ctx,
    Packet,
    Stack,
    MapValue,
    Ring {
        map: usize,
        data_off: usize,
        hdr_off: usize,
    },
    Socket,
}

#[derive(Clone, Debug)]
struct Region {
    kind: Kind,
    base: u64,
    bytes: Vec<u8>,
    init: Vec<bool>,
    /// Provenance of pointers spilled at aligned offsets.
    spills: HashMap<usize, RegionId>,
    live: bool,
}

/// A listening TCP socket `bpf_sk_lookup_tcp` can find (IPv4 tuple, all
/// fields in network byte order as they appear in `struct bpf_sock_tuple`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListeningSocket {
    pub daddr: [u8; 4],
    pub dport: [u8; 2],
}

/// Concrete state of one map.
#[derive(Clone, Debug)]
pub enum MapState {
    Kv {
        def: MapDef,
        entries: HashMap<Vec<u8>, RegionId>,
    },
    Ring(RingBuf),
}

/// The kernel BPF ring buffer byte layout (`kernel/bpf/ringbuf.c`): each
/// record is an 8-byte header (`len` with `BUSY`/`DISCARD` bits, then the
/// page offset) followed by the payload, padded to 8 bytes.
#[derive(Clone, Debug)]
pub struct RingBuf {
    pub data: Vec<u8>,
    pub producer: u64,
    pub consumer: u64,
}

pub const RINGBUF_BUSY_BIT: u32 = 1 << 31;
pub const RINGBUF_DISCARD_BIT: u32 = 1 << 30;
pub const RINGBUF_HDR_SZ: usize = 8;
/// The record header's first word: the length with the busy and discard
/// bits (the page offset follows it).
const RINGBUF_LEN_SZ: usize = size_of::<u32>();
/// Records (header and payload) are padded to this alignment.
const RINGBUF_RECORD_ALIGN: usize = 8;

impl RingBuf {
    pub fn new(size: usize) -> Self {
        Self {
            data: vec![0; size],
            producer: 0,
            consumer: 0,
        }
    }

    fn mask(&self) -> u64 {
        self.data.len() as u64 - 1
    }

    /// Reserve `len` payload bytes; `None` when full.
    fn reserve(&mut self, len: usize) -> Option<(usize, usize)> {
        let total = (len + RINGBUF_HDR_SZ).div_ceil(RINGBUF_RECORD_ALIGN) * RINGBUF_RECORD_ALIGN;
        if len > self.data.len() - RINGBUF_HDR_SZ {
            return None;
        }
        // the kernel keeps the producer at most `size - 1` bytes ahead of
        // the consumer (`new_prod_pos - cons_pos > rb->mask` fails)
        let new_prod = self.producer + total as u64;
        if new_prod - self.consumer > self.mask() {
            return None;
        }
        // headers are 8-byte aligned in a power-of-two area, so a header
        // never wraps; the payload may, as in the kernel's double mapping
        let hdr = (self.producer & self.mask()) as usize;
        let hlen = (len as u32) | RINGBUF_BUSY_BIT;
        self.data[hdr..hdr + RINGBUF_LEN_SZ].copy_from_slice(&hlen.to_le_bytes());
        self.data[hdr + RINGBUF_LEN_SZ..hdr + RINGBUF_HDR_SZ].copy_from_slice(&0u32.to_le_bytes());
        self.producer = new_prod;
        Some((hdr, (hdr + RINGBUF_HDR_SZ) & self.mask() as usize))
    }

    /// Copy a payload into the data area starting at `at`, wrapping at the
    /// end as the kernel's second mapping of the data pages does.
    fn write_payload(&mut self, at: usize, bytes: &[u8]) {
        let n = self.data.len();
        for (i, b) in bytes.iter().enumerate() {
            self.data[(at + i) % n] = *b;
        }
    }

    fn commit(&mut self, hdr: usize, discard: bool) {
        let len = hdr..hdr + RINGBUF_LEN_SZ;
        let mut l = u32::from_le_bytes(self.data[len.clone()].try_into().expect("4 bytes"));
        l &= !RINGBUF_BUSY_BIT;
        if discard {
            l |= RINGBUF_DISCARD_BIT;
        }
        self.data[len].copy_from_slice(&l.to_le_bytes());
    }
}

/// Error from [`RingBufReader`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RingReadError {
    /// The data area length is not a power of two.
    BadSize,
    /// Positions are inconsistent (consumer ahead of producer, or a record
    /// longer than the data area).
    Corrupt,
}

/// A consumer over the ring's data area: the same code reads this
/// crate's interpreter ring and a kernel ring buffer mapped into memory.
pub struct RingBufReader<'a> {
    data: &'a [u8],
    producer: u64,
    consumer: u64,
}

impl<'a> RingBufReader<'a> {
    pub fn new(data: &'a [u8], consumer: u64, producer: u64) -> Result<Self, RingReadError> {
        #[cfg(vesper_port)]
        {
            const CHECK_OK: u64 = 0;
            const CHECK_BAD_SIZE: u64 = 1;
            match crate::port_binding::interp_ringbuf_reader_check(
                data.len() as u64,
                consumer,
                producer,
            ) {
                CHECK_OK => Ok(Self {
                    data,
                    producer,
                    consumer,
                }),
                CHECK_BAD_SIZE => Err(RingReadError::BadSize),
                _ => Err(RingReadError::Corrupt),
            }
        }
        #[cfg(not(vesper_port))]
        {
            Self::new_reference(data, consumer, producer)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn new_reference(
        data: &'a [u8],
        consumer: u64,
        producer: u64,
    ) -> Result<Self, RingReadError> {
        if data.is_empty() || !data.len().is_power_of_two() {
            return Err(RingReadError::BadSize);
        }
        if consumer > producer || producer - consumer > data.len() as u64 {
            return Err(RingReadError::Corrupt);
        }
        Ok(Self {
            data,
            producer,
            consumer,
        })
    }

    pub fn consumer(&self) -> u64 {
        self.consumer
    }

    /// Next committed record payload, skipping discarded ones. Stops at a
    /// busy (not yet committed) record.
    pub fn next_record(&mut self) -> Result<Option<Vec<u8>>, RingReadError> {
        #[cfg(vesper_port)]
        {
            const STATUS_NONE: u64 = 0;
            const STATUS_SOME: u64 = 1;
            let mut status = 0u64;
            let payload = crate::port_binding::interp_ringbuf_next_record(
                self.data,
                &mut self.consumer,
                self.producer,
                &mut status,
            );
            match status {
                STATUS_NONE => Ok(None),
                STATUS_SOME => Ok(Some(payload)),
                _ => Err(RingReadError::Corrupt),
            }
        }
        #[cfg(not(vesper_port))]
        {
            self.next_record_reference()
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn next_record_reference(&mut self) -> Result<Option<Vec<u8>>, RingReadError> {
        let mask = self.data.len() as u64 - 1;
        while self.consumer < self.producer {
            let at = (self.consumer & mask) as usize;
            let mut h = [0u8; RINGBUF_LEN_SZ];
            for (i, b) in h.iter_mut().enumerate() {
                *b = self.data[(at + i) & mask as usize];
            }
            let hl = u32::from_le_bytes(h);
            if hl & RINGBUF_BUSY_BIT != 0 {
                return Ok(None);
            }
            let len = (hl & !(RINGBUF_BUSY_BIT | RINGBUF_DISCARD_BIT)) as usize;
            let total =
                (len + RINGBUF_HDR_SZ).div_ceil(RINGBUF_RECORD_ALIGN) * RINGBUF_RECORD_ALIGN;
            if total as u64 > self.producer - self.consumer {
                return Err(RingReadError::Corrupt);
            }
            let payload: Vec<u8> = (0..len)
                .map(|i| self.data[(at + RINGBUF_HDR_SZ + i) & mask as usize])
                .collect();
            self.consumer += total as u64;
            if hl & RINGBUF_DISCARD_BIT == 0 {
                return Ok(Some(payload));
            }
        }
        Ok(None)
    }
}

/// The calling task as the tracing helpers (`bpf_get_current_pid_tgid`,
/// `bpf_get_current_uid_gid`, `bpf_get_current_comm`) see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Task {
    pub pid: u32,
    pub tgid: u32,
    pub uid: u32,
    pub gid: u32,
    /// `task->comm`: NUL-terminated within its [`TASK_COMM_LEN`] bytes.
    pub comm: [u8; TASK_COMM_LEN],
}

/// `TASK_COMM_LEN`: `task->comm` bytes, including the NUL.
pub const TASK_COMM_LEN: usize = 16;

impl Task {
    /// A task named `comm` (truncated to 15 bytes).
    pub fn named(comm: &str, pid: u32, tgid: u32) -> Task {
        #[cfg(vesper_port)]
        {
            let mut c = [0u8; TASK_COMM_LEN];
            crate::port_binding::interp_task_comm(comm.as_bytes(), &mut c);
            Task {
                pid,
                tgid,
                uid: 0,
                gid: 0,
                comm: c,
            }
        }
        #[cfg(not(vesper_port))]
        {
            Self::named_reference(comm, pid, tgid)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn named_reference(comm: &str, pid: u32, tgid: u32) -> Task {
        let mut c = [0u8; TASK_COMM_LEN];
        for (d, s) in c.iter_mut().zip(comm.bytes().take(TASK_COMM_LEN - 1)) {
            *d = s;
        }
        Task {
            pid,
            tgid,
            uid: 0,
            gid: 0,
            comm: c,
        }
    }
}

/// The name and the pid and tgid of the default task.
const DEFAULT_TASK_COMM: &str = "vesper";
const DEFAULT_TASK_PID: u32 = 1000;

impl Default for Task {
    fn default() -> Self {
        Task::named(DEFAULT_TASK_COMM, DEFAULT_TASK_PID, DEFAULT_TASK_PID)
    }
}

/// The `struct __sk_buff` fields of a tc (`BPF_PROG_TYPE_SCHED_CLS`)
/// context that are not derived from the packet itself. `len`, `data` and
/// `data_end` come from the packet.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SkbMeta {
    pub pkt_type: u32,
    pub mark: u32,
    pub queue_mapping: u32,
    /// `skb->protocol` as the 16-bit network-order value (`0x0800` for
    /// IPv4); the context field holds its two bytes as they are in memory.
    pub protocol: u16,
    pub vlan_tci: u32,
    pub vlan_proto: u32,
    pub priority: u32,
    pub ingress_ifindex: u32,
    pub ifindex: u32,
    pub tc_index: u32,
    pub cb: [u32; 5],
    pub hash: u32,
    pub tc_classid: u32,
}

/// `PACKET_HOST` .. `PACKET_OTHERHOST` (`linux/if_packet.h`).
pub const PACKET_HOST: u32 = 0;
pub const PACKET_BROADCAST: u32 = 1;
pub const PACKET_MULTICAST: u32 = 2;
pub const PACKET_OTHERHOST: u32 = 3;
/// Interface index of `lo`, the device `BPF_PROG_TEST_RUN` uses.
pub const LOOPBACK_IFINDEX: u32 = 1;

/// Ethernet framing (`include/uapi/linux/if_ether.h`): address and header
/// lengths, the EtherType offset, the smallest EtherType (below it the field
/// is an 802.3 length) and the protocols such frames get.
const ETH_HLEN: usize = 14;
const ETH_TYPE_OFF: usize = 2 * ETH_ALEN;
const ETH_P_802_3_MIN: u16 = 0x0600;
const ETH_P_802_3: u16 = 0x0001;
const ETH_P_802_2: u16 = 0x0004;
/// The group bit of a MAC address (in its first byte): multicast.
const ETH_MULTICAST_BIT: u8 = 1;
/// How a raw 802.3 frame (Novell's IPX) starts after its header.
const RAW_802_3_MARK: [u8; 2] = [0xff, 0xff];

impl SkbMeta {
    /// What `BPF_PROG_TEST_RUN` derives for `packet` on the loopback
    /// device (`bpf_prog_test_run_skb`, `eth_type_trans`): the packet type
    /// from the destination MAC against lo's all-zero address (never
    /// [`PACKET_BROADCAST`]: lo has no broadcast address), the
    /// protocol from the EtherType (802.3 length fields become
    /// `ETH_P_802_3` or `ETH_P_802_2`), `ifindex` of lo, everything else
    /// zero. `ctx_in` fields (mark, priority, cb) are set by the caller.
    pub fn test_run(packet: &[u8]) -> SkbMeta {
        #[cfg(vesper_port)]
        {
            const CLASS_PROTOCOL_SHIFT: u32 = 8;
            const CLASS_PKT_TYPE_MASK: u64 = 0xff;
            let mut m = SkbMeta {
                ifindex: LOOPBACK_IFINDEX,
                ..SkbMeta::default()
            };
            let class = crate::port_binding::interp_skb_test_run_class(packet);
            m.pkt_type = (class & CLASS_PKT_TYPE_MASK) as u32;
            m.protocol = (class >> CLASS_PROTOCOL_SHIFT) as u16;
            m
        }
        #[cfg(not(vesper_port))]
        {
            Self::test_run_reference(packet)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn test_run_reference(packet: &[u8]) -> SkbMeta {
        let mut m = SkbMeta {
            ifindex: LOOPBACK_IFINDEX,
            ..SkbMeta::default()
        };
        if packet.len() < ETH_HLEN {
            return m;
        }
        let dst = &packet[..ETH_ALEN];
        // lo has no broadcast address (`dev->broadcast` is all zero, which
        // is not a multicast address), so ff:ff:ff:ff:ff:ff is multicast
        // there: checked against Linux 6.18
        m.pkt_type = if dst[0] & ETH_MULTICAST_BIT != 0 {
            PACKET_MULTICAST
        } else if dst.iter().any(|&b| b != 0) {
            PACKET_OTHERHOST
        } else {
            PACKET_HOST
        };
        let ty = u16::from_be_bytes([packet[ETH_TYPE_OFF], packet[ETH_TYPE_OFF + 1]]);
        m.protocol = if ty >= ETH_P_802_3_MIN {
            ty
        } else if packet[ETH_HLEN..].starts_with(&RAW_802_3_MARK) {
            // A raw 802.3 frame (Novell's IPX) starts with 0xffff.
            ETH_P_802_3
        } else {
            ETH_P_802_2
        };
        m
    }

    /// The 192-byte `struct __sk_buff` for a packet of `len` bytes, with
    /// the pointer fields (`data`, `data_end`, ...) zero.
    pub fn to_ctx(&self, len: u32) -> Vec<u8> {
        #[cfg(vesper_port)]
        {
            let mut c = vec![0u8; SK_BUFF_SIZE as usize];
            let fields = [
                u64::from(len),
                u64::from(self.pkt_type),
                u64::from(self.mark),
                u64::from(self.queue_mapping),
                u64::from(self.protocol),
                u64::from(self.vlan_tci),
                u64::from(self.vlan_proto),
                u64::from(self.priority),
                u64::from(self.ingress_ifindex),
                u64::from(self.ifindex),
                u64::from(self.tc_index),
                u64::from(self.cb[0]),
                u64::from(self.cb[1]),
                u64::from(self.cb[2]),
                u64::from(self.cb[3]),
                u64::from(self.cb[4]),
                u64::from(self.hash),
                u64::from(self.tc_classid),
            ];
            crate::port_binding::interp_skb_to_ctx(&fields, &mut c);
            c
        }
        #[cfg(not(vesper_port))]
        {
            self.to_ctx_reference(len)
        }
    }

    #[cfg(any(test, not(vesper_port)))]
    pub fn to_ctx_reference(&self, len: u32) -> Vec<u8> {
        let mut c = vec![0u8; SK_BUFF_SIZE as usize];
        let mut put = |at: i32, v: u32| {
            let at = at as usize;
            c[at..at + size_of::<u32>()].copy_from_slice(&v.to_le_bytes())
        };
        put(skb::LEN, len);
        put(skb::PKT_TYPE, self.pkt_type);
        put(skb::MARK, self.mark);
        put(skb::QUEUE_MAPPING, self.queue_mapping);
        put(
            skb::PROTOCOL,
            u16::from_ne_bytes(self.protocol.to_be_bytes()) as u32,
        );
        put(skb::VLAN_TCI, self.vlan_tci);
        put(skb::VLAN_PROTO, self.vlan_proto);
        put(skb::PRIORITY, self.priority);
        put(skb::INGRESS_IFINDEX, self.ingress_ifindex);
        put(skb::IFINDEX, self.ifindex);
        put(skb::TC_INDEX, self.tc_index);
        for (i, v) in self.cb.iter().enumerate() {
            put(skb::CB + skb::CB_STRIDE * i as i32, *v);
        }
        put(skb::HASH, self.hash);
        put(skb::TC_CLASSID, self.tc_classid);
        c
    }
}

/// The context a run starts from, one variant per [`ProgramType`].
#[derive(Clone, Debug)]
pub enum Input<'a> {
    /// XDP: the packet (`struct xdp_md` is synthesised, with 256 bytes of
    /// headroom for `bpf_xdp_adjust_head`).
    Xdp(&'a [u8]),
    /// tc: the packet from its Ethernet header, and the `__sk_buff`
    /// metadata.
    Skb { packet: &'a [u8], meta: SkbMeta },
    /// Tracepoint: the raw record, common fields (8 bytes) first, at most
    /// `PERF_MAX_TRACE_SIZE` bytes. The kernel lets a program read up to
    /// that size whatever the record's length; in this model the bytes
    /// past the record read as zero.
    Tracepoint(&'a [u8]),
    /// Kprobe: the `struct pt_regs` bytes of the host architecture
    /// (exactly `PT_REGS_SIZE`).
    Kprobe(&'a [u8]),
}

impl Input<'_> {
    pub fn prog_type(&self) -> ProgramType {
        match self {
            Input::Xdp(_) => ProgramType::Xdp,
            Input::Skb { .. } => ProgramType::SchedCls,
            Input::Tracepoint(_) => ProgramType::Tracepoint,
            Input::Kprobe(_) => ProgramType::Kprobe,
        }
    }
}

/// Why a tail-call target cannot be installed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TailCallError {
    /// The map is not a `BPF_MAP_TYPE_PROG_ARRAY` of this environment.
    NotProgArray {
        map: usize,
    },
    IndexOutOfRange {
        index: u32,
        max_entries: u32,
    },
    /// The kernel only accepts targets of the owner's program type.
    TypeMismatch {
        owner: ProgramType,
        target: ProgramType,
    },
    /// The target references a map this environment does not have (maps
    /// are matched by their full definition, name included).
    MissingMap {
        name: String,
    },
    Decode(String),
}

impl fmt::Display for TailCallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}

impl std::error::Error for TailCallError {}

/// Decoded instructions of one program, with its map indices translated to
/// the environment's.
#[derive(Debug)]
struct Code {
    prog_type: ProgramType,
    insns: Vec<Option<Insn>>,
    kfuncs: Vec<(usize, String)>,
    maps: Vec<usize>,
}

impl Code {
    fn new(prog: &Program, maps: Vec<usize>) -> Result<Code, String> {
        Ok(Code {
            prog_type: prog.prog_type,
            insns: decode_all(&prog.insns).map_err(|e| e.to_string())?,
            kfuncs: prog
                .kfuncs
                .iter()
                .map(|k| (k.slot, k.name.clone()))
                .collect(),
            maps,
        })
    }
}

/// `MAX_TAIL_CALL_CNT`.
pub const MAX_TAIL_CALL_CNT: u32 = 33;

/// Everything outside the program: maps, the CPU, the virtual clock, the
/// calling task, the sockets `bpf_sk_lookup_tcp` can find and the programs
/// installed in program arrays.
#[derive(Clone, Debug)]
pub struct Env {
    pub maps: Vec<MapState>,
    pub cpu: u32,
    pub now_ns: u64,
    pub prandom_state: u64,
    pub sockets: Vec<ListeningSocket>,
    pub task: Task,
    pub insn_budget: u64,
    defs: Vec<MapDef>,
    prog_type: ProgramType,
    tail: HashMap<(usize, u32), Arc<Code>>,
    regions: Vec<Region>,
    next_base: u64,
    persistent: usize,
    /// Map values deleted during the current run. The kernel frees them
    /// after an RCU grace period, so pointers the program already holds
    /// stay readable until the run ends.
    deferred: Vec<RegionId>,
    /// Offset of `data` inside the packet region (headroom before it).
    pkt_start: usize,
    /// The port build's state: map values, entries and spills in the
    /// port's words (the Rust fields above stay empty there).
    port: crate::port::InterpState,
    /// The port build's installed targets.
    targets: std::collections::BTreeMap<(usize, u32), PortTarget>,
}

/// A tail-call target in the port build: its program type, slots, map
/// indices in the environment and kfunc codes.
#[derive(Clone, Debug)]
struct PortTarget {
    prog_type: ProgramType,
    slots: Vec<crate::insn::RawInsn>,
    maps: Vec<usize>,
    kfuncs: Vec<u64>,
}

/// The name this environment had when it ran XDP programs only.
pub type XdpEnv = Env;

/// The `bpf_get_prandom_u32` state a fresh environment starts from.
const PRANDOM_SEED: u64 = 0x5eed;
/// The xorshift64* output multiplier and shifts (Vigna 2016).
const XORSHIFT64_STAR_MUL: u64 = 0x2545_f491_4f6c_dd1d;
const XORSHIFT64_A: u32 = 12;
const XORSHIFT64_B: u32 = 25;
const XORSHIFT64_C: u32 = 27;
/// Instructions a run may execute before it stops.
const DEFAULT_INSN_BUDGET: u64 = 1_000_000;
/// The address of the first region; regions are page aligned and a guard
/// page apart, so stray pointers never land in another region.
const FIRST_REGION_BASE: u64 = 0x1000_0000;
const PAGE_SIZE: u64 = 0x1000;

impl Env {
    pub fn new(prog: &Program) -> Self {
        let mut env = Env {
            maps: Vec::new(),
            cpu: 0,
            now_ns: 0,
            prandom_state: PRANDOM_SEED,
            sockets: Vec::new(),
            task: Task::default(),
            insn_budget: DEFAULT_INSN_BUDGET,
            defs: prog.maps.clone(),
            prog_type: prog.prog_type,
            tail: HashMap::new(),
            regions: Vec::new(),
            next_base: FIRST_REGION_BASE,
            persistent: 0,
            deferred: Vec::new(),
            pkt_start: 0,
            port: Default::default(),
            targets: Default::default(),
        };
        for def in &prog.maps {
            let st = match def.kind {
                MapKind::RingBuf => MapState::Ring(RingBuf::new(def.max_entries as usize)),
                _ => MapState::Kv {
                    def: def.clone(),
                    entries: HashMap::new(),
                },
            };
            env.maps.push(st);
        }
        {
            env.port = crate::port::interp_new_env(&port::map_words(&env));
            return env;
        }
        #[allow(unreachable_code)]
        for m in 0..env.maps.len() {
            let MapState::Kv { def, .. } = &env.maps[m] else {
                continue;
            };
            // program arrays hold programs, installed with
            // `install_tail_call`, not values
            if def.kind.is_array() && def.kind != MapKind::ProgArray {
                let (n, vs) = (def.max_entries, def.value_size as usize);
                for k in 0..n {
                    let rid = env.alloc(Kind::MapValue, vec![0; vs], true);
                    if let MapState::Kv { entries, .. } = &mut env.maps[m] {
                        entries.insert(k.to_le_bytes().to_vec(), rid);
                    }
                }
            }
        }
        env.persistent = env.regions.len();
        env
    }

    /// Install `target` at `index` of program array `map`, as a loader's
    /// `bpf_map_update_elem(prog_array, &index, &prog_fd)` does. The
    /// target shares this environment's maps: each map it references must
    /// be defined identically (name included) in the program the
    /// environment was made for.
    pub fn install_tail_call(
        &mut self,
        map: usize,
        index: u32,
        target: &Program,
    ) -> Result<(), TailCallError> {
        let Some(def) = self.defs.get(map).filter(|d| d.kind == MapKind::ProgArray) else {
            return Err(TailCallError::NotProgArray { map });
        };
        if index >= def.max_entries {
            return Err(TailCallError::IndexOutOfRange {
                index,
                max_entries: def.max_entries,
            });
        }
        if target.prog_type != self.prog_type {
            return Err(TailCallError::TypeMismatch {
                owner: self.prog_type,
                target: target.prog_type,
            });
        }
        let mut maps = Vec::new();
        for d in &target.maps {
            let Some(i) = self.defs.iter().position(|e| e == d) else {
                return Err(TailCallError::MissingMap {
                    name: d.name.clone(),
                });
            };
            maps.push(i);
        }
        let code = Code::new(target, maps).map_err(TailCallError::Decode)?;
        {
            self.targets.insert(
                (map, index),
                PortTarget {
                    prog_type: target.prog_type,
                    slots: target.insns.clone(),
                    maps: code.maps,
                    kfuncs: port::kfunc_words(&target.kfuncs),
                },
            );
            return Ok(());
        }
        #[allow(unreachable_code)]
        {
            self.tail.insert((map, index), Arc::new(code));
            Ok(())
        }
    }

    /// Empty slot `index` of program array `map` (`bpf_map_delete_elem`).
    pub fn remove_tail_call(&mut self, map: usize, index: u32) -> bool {
        {
            return self.targets.remove(&(map, index)).is_some();
        }
        #[allow(unreachable_code)]
        self.tail.remove(&(map, index)).is_some()
    }

    fn alloc(&mut self, kind: Kind, bytes: Vec<u8>, init: bool) -> RegionId {
        let base = self.next_base;
        self.next_base +=
            (bytes.len() as u64 + PAGE_SIZE).div_ceil(PAGE_SIZE) * PAGE_SIZE + PAGE_SIZE;
        let n = bytes.len();
        self.regions.push(Region {
            kind,
            base,
            bytes,
            init: vec![init; n],
            spills: HashMap::new(),
            live: true,
        });
        (self.regions.len() - 1) as RegionId
    }

    /// Value bytes stored under `key` in a hash or array map.
    pub fn map_get(&self, map: usize, key: &[u8]) -> Option<Vec<u8>> {
        if let MapState::Kv { .. } = &self.maps[map] {
            return self.port.map_get(map, key);
        }
        match &self.maps[map] {
            MapState::Kv { entries, .. } => entries
                .get(key)
                .map(|&r| self.regions[r as usize].bytes.clone()),
            MapState::Ring(_) => None,
        }
    }

    /// The keys stored in a hash or array map, sorted (empty for a ring
    /// buffer).
    pub fn map_keys(&self, map: usize) -> Vec<Vec<u8>> {
        if let MapState::Kv { .. } = &self.maps[map] {
            return self.port.map_keys(map);
        }
        let mut keys: Vec<Vec<u8>> = match &self.maps[map] {
            MapState::Kv { entries, .. } => entries.keys().cloned().collect(),
            MapState::Ring(_) => Vec::new(),
        };
        keys.sort();
        keys
    }

    pub fn ring(&self, map: usize) -> Option<&RingBuf> {
        match &self.maps[map] {
            MapState::Ring(r) => Some(r),
            _ => None,
        }
    }

    pub fn ring_mut(&mut self, map: usize) -> Option<&mut RingBuf> {
        match &mut self.maps[map] {
            MapState::Ring(r) => Some(r),
            _ => None,
        }
    }

    fn reset_transient(&mut self) {
        // map values allocated by updates stay; everything a run allocated
        // since `persistent` is released (regions before it were released
        // by earlier runs or are map values)
        for r in &mut self.regions[self.persistent..] {
            if !matches!(r.kind, Kind::MapValue) {
                r.live = false;
                r.bytes = Vec::new();
                r.init = Vec::new();
            }
        }
        self.persistent = self.regions.len();
        for r in std::mem::take(&mut self.deferred) {
            let r = &mut self.regions[r as usize];
            r.live = false;
            r.bytes = Vec::new();
            r.init = Vec::new();
        }
    }
}

/// Result of one program run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RunResult {
    pub ret: u64,
    pub insns: u64,
    /// The packet after the run (programs may write it); empty for
    /// tracing programs.
    pub packet: Vec<u8>,
    /// The context bytes after the run: a tc program's writes to `mark`,
    /// `priority`, `cb[]`, ... (pointer fields read as zero).
    pub ctx: Vec<u8>,
    /// Tail calls taken.
    pub tail_calls: u32,
}

struct Frame {
    saved: [Value; 4],
    fp: Value,
    ret_pc: usize,
    /// Set when the frame runs a `bpf_loop` callback.
    lp: Option<LoopFrame>,
}

#[derive(Clone, Copy)]
struct LoopFrame {
    entry: usize,
    i: u64,
    n: u64,
    arg: Value,
}

/// `BPF_MAX_LOOPS`.
const BPF_MAX_LOOPS: u64 = 1 << 23;

/// Error numbers helpers return negated (`include/uapi/asm-generic/errno-base.h`).
const ENOENT: u64 = 2;
const E2BIG: u64 = 7;
const EAGAIN: u64 = 11;
const EEXIST: u64 = 17;

/// The callee-saved registers R6..=R9.
const CALLEE_SAVED: std::ops::RangeInclusive<usize> = 6..=9;
/// `MAX_BPF_STACK`: bytes of each frame's stack.
const STACK_BYTES: usize = crate::verifier::BPF_MAX_STACK_BYTES as usize;

const HEADROOM: usize = 256;

/// Execute an XDP program over `packet`.
pub fn run_xdp(prog: &Program, env: &mut Env, packet: &[u8]) -> Result<RunResult, InterpError> {
    run(prog, env, Input::Xdp(packet))
}

/// Execute a tc program over `packet` with `__sk_buff` metadata `meta`.
pub fn run_skb(
    prog: &Program,
    env: &mut Env,
    packet: &[u8],
    meta: SkbMeta,
) -> Result<RunResult, InterpError> {
    run(prog, env, Input::Skb { packet, meta })
}

/// Execute `prog` once from `input`, which must match its program type.
pub fn run(prog: &Program, env: &mut Env, input: Input<'_>) -> Result<RunResult, InterpError> {
    if input.prog_type() != prog.prog_type {
        return Err(InterpError::BadInput(format!(
            "a {:?} program cannot run on {:?} input",
            prog.prog_type,
            input.prog_type()
        )));
    }
    port::run(prog, env, input)
}

/// The value `bpf_local_irq_save` stores in its flag word here (x86
/// `EFLAGS` with `IF` set); the program cannot read it.
const IRQ_FLAGS: u64 = 0x246;
const EINVAL: u64 = 22;
/// The stack slot a kfunc keeps its object in: the irq flag word, or
/// `struct bpf_iter_num_kern { int cur; int end; }`.
const KFUNC_SLOT_SIZE: usize = size_of::<u64>();
const ITER_NUM_END_AT: usize = size_of::<i32>();

/// The modelled kfuncs. Preemption, RCU read-side and irq-disabled
/// regions have no observable effect on one simulated CPU; `bpf_iter_num`
/// keeps `struct bpf_iter_num_kern { int cur; int end; }` in its stack
/// slot exactly as `kernel/bpf/bpf_iter.c` does.
fn call_kfunc(
    env: &mut Env,
    pc: usize,
    name: &str,
    a: &[Value; 3],
    init: &[bool; MAX_BPF_REG],
) -> Result<Option<Value>, InterpError> {
    // argument `i` is in R1 + i
    let arg = |i: usize| -> Result<Value, InterpError> {
        if init[Reg::R1.index() + i] {
            Ok(a[i])
        } else {
            Err(InterpError::UninitRegister {
                pc,
                reg: Reg::R1.num() + i as u8,
            })
        }
    };
    let slot = |env: &Env| -> Result<(RegionId, usize), InterpError> {
        let p = arg(0)?;
        let (rid, at) = resolve(env, pc, p, 0, KFUNC_SLOT_SIZE)?;
        if !matches!(env.regions[rid as usize].kind, Kind::Stack) {
            return Err(InterpError::BadHelperArg {
                pc,
                detail: format!("{name}: arg #0 is not on the stack"),
            });
        }
        Ok((rid, at))
    };
    let write = |env: &mut Env, rid: RegionId, at: usize, v: u64| {
        let r = &mut env.regions[rid as usize];
        r.bytes[at..at + KFUNC_SLOT_SIZE].copy_from_slice(&v.to_le_bytes());
        r.init[at..at + KFUNC_SLOT_SIZE].fill(true);
        r.spills.remove(&at);
    };
    let iter = |env: &Env, rid: RegionId, at: usize| {
        let b = &env.regions[rid as usize].bytes[at..at + KFUNC_SLOT_SIZE];
        (
            i32::from_le_bytes(b[..ITER_NUM_END_AT].try_into().expect("4 bytes")),
            i32::from_le_bytes(b[ITER_NUM_END_AT..].try_into().expect("4 bytes")),
        )
    };
    let pack = |cur: i32, end: i32| (cur as u32 as u64) | ((end as u32 as u64) << u32::BITS);
    Ok(match name {
        "bpf_local_irq_save" => {
            let (rid, at) = slot(env)?;
            write(env, rid, at, IRQ_FLAGS);
            None
        }
        "bpf_local_irq_restore" => {
            slot(env)?;
            None
        }
        "bpf_iter_num_new" => {
            let (rid, at) = slot(env)?;
            let start = arg(1)?.v as i32;
            let end = arg(2)?.v as i32;
            let (state, ret) = if start > end {
                (pack(0, 0), EINVAL.wrapping_neg())
            } else if end as i64 - start as i64 > BPF_MAX_LOOPS as i64 {
                (pack(0, 0), E2BIG.wrapping_neg())
            } else {
                (pack(start.wrapping_sub(1), end), 0)
            };
            write(env, rid, at, state);
            Some(Value::scalar(ret as u32 as u64))
        }
        "bpf_iter_num_next" => {
            let (rid, at) = slot(env)?;
            let (cur, end) = iter(env, rid, at);
            if cur as i64 + 1 >= end as i64 {
                write(env, rid, at, pack(0, 0));
                Some(Value::scalar(0))
            } else {
                write(env, rid, at, pack(cur + 1, end));
                let r = &env.regions[rid as usize];
                Some(Value {
                    v: r.base + at as u64,
                    prov: Some(rid),
                })
            }
        }
        "bpf_iter_num_destroy" => {
            let (rid, at) = slot(env)?;
            write(env, rid, at, pack(0, 0));
            None
        }
        _ => None,
    })
}

/// A context load: `Some` for the pointer fields, `None` for a plain field
/// read from the context bytes; offsets the program type does not expose
/// are faults.
fn ctx_read(
    env: &Env,
    pc: usize,
    t: ProgramType,
    pkt: Option<RegionId>,
    data_off: usize,
    at: usize,
    n: usize,
) -> Result<Option<Value>, InterpError> {
    let bad = || InterpError::InvalidAccess {
        pc,
        detail: format!("{t:?} ctx field {at} size {n}"),
    };
    let packet_ptr = |end: bool| {
        let p = pkt.expect("packet program");
        let pr = &env.regions[p as usize];
        Value {
            v: pr.base
                + if end {
                    pr.bytes.len() as u64
                } else {
                    data_off as u64
                },
            prov: Some(p),
        }
    };
    match t {
        // xdp_md: data, data_end, data_meta, ifindex, rxq, egress
        ProgramType::Xdp => match at {
            xdp_md::DATA => Ok(Some(packet_ptr(false))),
            xdp_md::DATA_END => Ok(Some(packet_ptr(true))),
            xdp_md::INGRESS_IFINDEX => Ok(Some(Value::scalar(LOOPBACK_IFINDEX as u64))),
            xdp_md::RX_QUEUE_INDEX => Ok(Some(Value::scalar(0))),
            _ => Err(bad()),
        },
        ProgramType::SchedCls => match at as i32 {
            SKB_DATA if n == size_of::<u32>() => Ok(Some(packet_ptr(false))),
            SKB_DATA_END if n == size_of::<u32>() => Ok(Some(packet_ptr(true))),
            o if o < SKB_DATA => Ok(None),
            _ => Err(bad()),
        },
        // the first bytes are the common fields, not readable
        ProgramType::Tracepoint if at < TRACE_COMMON_SIZE as usize => Err(bad()),
        ProgramType::Tracepoint | ProgramType::Kprobe => Ok(None),
    }
}

use crate::helpers::{BPF_EXIST, BPF_NOEXIST};

/// Byte offsets of `daddr` and `dport` in `struct bpf_sock_tuple.ipv4`.
const SOCK_TUPLE_IPV4_DADDR: usize = 4;
const SOCK_TUPLE_IPV4_DPORT: usize = 10;
/// The bytes of the region standing for a socket (its fields are not
/// readable).
const SOCKET_SIZE: usize = 8;

const MAP_TAG: u64 = 0xbbf0_0000_0000_0000;
const FUNC_TAG: u64 = 0xbbf1_0000_0000_0000;
/// A tagged value: the tag in the high 32 bits, the index in the low.
const TAG_MASK: u64 = 0xffff_ffff_0000_0000;
const TAG_INDEX_MASK: u64 = u32::MAX as u64;

fn resolve(
    env: &Env,
    pc: usize,
    p: Value,
    off: i16,
    n: usize,
) -> Result<(RegionId, usize), InterpError> {
    let Some(rid) = p.prov else {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: format!("dereference of scalar {:#x}", p.v),
        });
    };
    let r = &env.regions[rid as usize];
    if !r.live {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: "use of released or dead memory".into(),
        });
    }
    let addr = p.v.wrapping_add(off as i64 as u64);
    let at = addr.wrapping_sub(r.base);
    if at > r.bytes.len() as u64 || at + n as u64 > r.bytes.len() as u64 {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: format!(
                "access at {at} size {n} outside region of {} bytes",
                r.bytes.len()
            ),
        });
    }
    if matches!(r.kind, Kind::Packet) && (at as usize) < env.pkt_start {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: "packet access before data".into(),
        });
    }
    if matches!(r.kind, Kind::Socket) {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: "socket fields".into(),
        });
    }
    Ok((rid, at as usize))
}

#[allow(clippy::too_many_arguments)]
fn store(
    env: &mut Env,
    pc: usize,
    t: ProgramType,
    p: Value,
    off: i16,
    size: Size,
    v: Value,
) -> Result<(), InterpError> {
    let n = size.bytes() as usize;
    let (rid, at) = resolve(env, pc, p, off, n)?;
    let r = &mut env.regions[rid as usize];
    if matches!(r.kind, Kind::Ctx) {
        // tc programs may write a few u32 `__sk_buff` fields (scalars)
        let writable = t == ProgramType::SchedCls
            && n == size_of::<u32>()
            && SKB_WRITE.contains(&(at as i32))
            && v.prov.is_none();
        if !writable {
            return Err(InterpError::InvalidAccess {
                pc,
                detail: format!("{t:?} ctx write at {at} size {n}"),
            });
        }
    }
    r.bytes[at..at + n].copy_from_slice(&v.v.to_le_bytes()[..n]);
    for b in &mut r.init[at..at + n] {
        *b = true;
    }
    r.spills.remove(&(at & !(BPF_REG_SIZE - 1)));
    if n == BPF_REG_SIZE && at.is_multiple_of(BPF_REG_SIZE) {
        if let Some(pr) = v.prov {
            r.spills.insert(at, pr);
        }
    } else if v.prov.is_some() {
        return Err(InterpError::InvalidAccess {
            pc,
            detail: "partial pointer store".into(),
        });
    }
    Ok(())
}

fn read_mem(env: &Env, pc: usize, p: Value, n: usize) -> Result<Vec<u8>, InterpError> {
    let (rid, at) = resolve(env, pc, p, 0, n)?;
    let r = &env.regions[rid as usize];
    if r.init[at..at + n].iter().any(|b| !b) {
        return Err(InterpError::UninitStackRead { pc, off: at as i64 });
    }
    Ok(r.bytes[at..at + n].to_vec())
}

fn map_of(env: &Env, pc: usize, v: Value) -> Result<usize, InterpError> {
    if v.prov.is_none() && v.v & TAG_MASK == MAP_TAG {
        let i = (v.v & TAG_INDEX_MASK) as usize;
        if i < env.maps.len() {
            return Ok(i);
        }
    }
    Err(InterpError::BadHelperArg {
        pc,
        detail: "not a map".into(),
    })
}

#[allow(clippy::too_many_arguments)]
fn call_helper(
    env: &mut Env,
    pc: usize,
    id: i32,
    a: &[Value; 5],
    pkt: Option<RegionId>,
    data_off: &mut usize,
    held: &mut Vec<RegionId>,
) -> Result<Value, InterpError> {
    let bad = |d: &str| InterpError::BadHelperArg {
        pc,
        detail: d.to_owned(),
    };
    match id {
        h::MAP_LOOKUP_ELEM | h::MAP_UPDATE_ELEM | h::MAP_DELETE_ELEM => {
            let m = map_of(env, pc, a[0])?;
            let MapState::Kv { def, .. } = &env.maps[m] else {
                return Err(bad("ringbuf map"));
            };
            let def = def.clone();
            let key = read_mem(env, pc, a[1], def.key_size as usize)?;
            match id {
                h::MAP_LOOKUP_ELEM => {
                    let MapState::Kv { entries, .. } = &env.maps[m] else {
                        unreachable!()
                    };
                    Ok(match entries.get(&key) {
                        Some(&r) => Value {
                            v: env.regions[r as usize].base,
                            prov: Some(r),
                        },
                        None => Value::scalar(0),
                    })
                }
                h::MAP_UPDATE_ELEM => {
                    let val = read_mem(env, pc, a[2], def.value_size as usize)?;
                    let exists = matches!(&env.maps[m], MapState::Kv { entries, .. } if entries.contains_key(&key));
                    // flags: BPF_ANY 0, BPF_NOEXIST 1, BPF_EXIST 2; anything
                    // else (including BPF_F_LOCK without a spin lock) is -EINVAL
                    let flags = a[3].v;
                    if flags > BPF_EXIST {
                        return Ok(Value::scalar(EINVAL.wrapping_neg())); // -EINVAL
                    }
                    if def.kind.is_array() {
                        if !exists {
                            return Ok(Value::scalar(E2BIG.wrapping_neg())); // -E2BIG
                        }
                        if flags == BPF_NOEXIST {
                            return Ok(Value::scalar(EEXIST.wrapping_neg())); // -EEXIST
                        }
                    } else if flags == BPF_NOEXIST && exists {
                        return Ok(Value::scalar(EEXIST.wrapping_neg())); // -EEXIST
                    } else if flags == BPF_EXIST && !exists {
                        return Ok(Value::scalar(ENOENT.wrapping_neg())); // -ENOENT
                    }
                    let len = matches!(&env.maps[m], MapState::Kv { entries, .. } if entries.len() >= def.max_entries as usize);
                    if !exists && len {
                        return Ok(Value::scalar(E2BIG.wrapping_neg()));
                    }
                    if let MapState::Kv { entries, .. } = &env.maps[m]
                        && let Some(&r) = entries.get(&key)
                    {
                        env.regions[r as usize].bytes.copy_from_slice(&val);
                        return Ok(Value::scalar(0));
                    }
                    let r = env.alloc(Kind::MapValue, val, true);
                    if let MapState::Kv { entries, .. } = &mut env.maps[m] {
                        entries.insert(key, r);
                    }
                    Ok(Value::scalar(0))
                }
                _ => {
                    if let MapState::Kv { entries, .. } = &mut env.maps[m]
                        && let Some(r) = entries.remove(&key)
                    {
                        // reclaimed when the run ends (RCU), not now
                        env.deferred.push(r);
                        return Ok(Value::scalar(0));
                    }
                    Ok(Value::scalar(ENOENT.wrapping_neg())) // -ENOENT
                }
            }
        }
        h::KTIME_GET_NS => Ok(Value::scalar(env.now_ns)),
        h::GET_PRANDOM_U32 => {
            // xorshift64*, deterministic per environment
            let mut x = env.prandom_state;
            x ^= x >> XORSHIFT64_A;
            x ^= x << XORSHIFT64_B;
            x ^= x >> XORSHIFT64_C;
            env.prandom_state = x;
            Ok(Value::scalar(
                (x.wrapping_mul(XORSHIFT64_STAR_MUL) >> u32::BITS) as u32 as u64,
            ))
        }
        h::GET_SMP_PROCESSOR_ID => Ok(Value::scalar(env.cpu as u64)),
        h::XDP_ADJUST_HEAD => {
            let delta = a[1].v as i64 as i32 as i64;
            let pkt = pkt.ok_or_else(|| bad("no packet"))?;
            let len = env.regions[pkt as usize].bytes.len() as i64;
            let new = *data_off as i64 + delta;
            // keep at least an Ethernet header, as the kernel does
            if new < 0 || len - new < ETH_HLEN as i64 {
                return Ok(Value::scalar(EINVAL.wrapping_neg())); // -EINVAL
            }
            *data_off = new as usize;
            env.pkt_start = new as usize;
            Ok(Value::scalar(0))
        }
        h::RINGBUF_RESERVE => {
            let m = map_of(env, pc, a[0])?;
            let size = a[1].v as usize;
            let Some(ring) = env.ring_mut(m) else {
                return Err(bad("not a ringbuf"));
            };
            match ring.reserve(size) {
                Some((hdr, data)) => {
                    let r = env.alloc(
                        Kind::Ring {
                            map: m,
                            data_off: data,
                            hdr_off: hdr,
                        },
                        vec![0; size],
                        true,
                    );
                    held.push(r);
                    Ok(Value {
                        v: env.regions[r as usize].base,
                        prov: Some(r),
                    })
                }
                None => Ok(Value::scalar(0)),
            }
        }
        h::RINGBUF_SUBMIT | h::RINGBUF_DISCARD => {
            let Some(r) = a[0].prov else {
                return Err(bad("not a ringbuf record"));
            };
            let Some(pos) = held.iter().position(|x| *x == r) else {
                return Err(bad("record not held"));
            };
            if a[0].v != env.regions[r as usize].base {
                return Err(bad("record pointer with offset"));
            }
            held.remove(pos);
            let reg = env.regions[r as usize].clone();
            let Kind::Ring {
                map,
                data_off,
                hdr_off,
            } = reg.kind
            else {
                return Err(bad("not a ringbuf record"));
            };
            let ring = env.ring_mut(map).ok_or_else(|| bad("ring"))?;
            ring.write_payload(data_off, &reg.bytes);
            ring.commit(hdr_off, id == h::RINGBUF_DISCARD);
            env.regions[r as usize].live = false;
            Ok(Value::scalar(0))
        }
        h::RINGBUF_OUTPUT => {
            let m = map_of(env, pc, a[0])?;
            let size = a[2].v as usize;
            let bytes = read_mem(env, pc, a[1], size)?;
            let ring = env.ring_mut(m).ok_or_else(|| bad("ring"))?;
            match ring.reserve(size) {
                Some((hdr, data)) => {
                    ring.write_payload(data, &bytes);
                    ring.commit(hdr, false);
                    Ok(Value::scalar(0))
                }
                None => Ok(Value::scalar(EAGAIN.wrapping_neg())), // -EAGAIN
            }
        }
        h::SK_LOOKUP_TCP => {
            let size = a[2].v as usize;
            let tuple = read_mem(env, pc, a[1], size)?;
            if size != h::SOCK_TUPLE_IPV4 as usize {
                return Ok(Value::scalar(0));
            }
            let daddr = &tuple[SOCK_TUPLE_IPV4_DADDR..SOCK_TUPLE_IPV4_DADDR + size_of::<u32>()];
            let dport = &tuple[SOCK_TUPLE_IPV4_DPORT..SOCK_TUPLE_IPV4_DPORT + size_of::<u16>()];
            let hit = env
                .sockets
                .iter()
                .any(|s| daddr == s.daddr && dport == s.dport);
            if !hit {
                return Ok(Value::scalar(0));
            }
            let r = env.alloc(Kind::Socket, vec![0; SOCKET_SIZE], true);
            held.push(r);
            Ok(Value {
                v: env.regions[r as usize].base,
                prov: Some(r),
            })
        }
        h::SK_RELEASE => {
            let Some(r) = a[0].prov else {
                return Err(bad("not a socket"));
            };
            let Some(pos) = held.iter().position(|x| *x == r) else {
                return Err(bad("socket not held"));
            };
            held.remove(pos);
            env.regions[r as usize].live = false;
            Ok(Value::scalar(0))
        }
        h::GET_CURRENT_PID_TGID => Ok(Value::scalar(
            (env.task.tgid as u64) << u32::BITS | env.task.pid as u64,
        )),
        h::GET_CURRENT_UID_GID => Ok(Value::scalar(
            (env.task.gid as u64) << u32::BITS | env.task.uid as u64,
        )),
        h::GET_CURRENT_COMM => {
            // `strscpy_pad(buf, task->comm, size)`: at most size - 1 bytes
            // of the name, then NUL padding; the helper returns 0
            let size = a[1].v as usize;
            if size == 0 {
                return Err(bad("bpf_get_current_comm with size 0"));
            }
            let (rid, at) = resolve(env, pc, a[0], 0, size)?;
            let name_len = env
                .task
                .comm
                .iter()
                .position(|&b| b == 0)
                .unwrap_or(TASK_COMM_LEN);
            let keep = name_len.min(size - 1);
            let mut out = vec![0u8; size];
            out[..keep].copy_from_slice(&env.task.comm[..keep]);
            let r = &mut env.regions[rid as usize];
            // stack, map value or a live ring-buffer record (`resolve`
            // rejects released and dead memory)
            if !matches!(r.kind, Kind::Stack | Kind::MapValue | Kind::Ring { .. }) {
                return Err(bad("bpf_get_current_comm buffer"));
            }
            r.bytes[at..at + size].copy_from_slice(&out);
            r.init[at..at + size].fill(true);
            r.spills
                .retain(|&s, _| s + BPF_REG_SIZE <= at || s >= at + size);
            Ok(Value::scalar(0))
        }
        _ => Err(bad("unsupported helper")),
    }
}

/// The port build's side of `run`: the environment and the input as the
/// port's words (the header of `vesper/src/interp.ves`), and the results,
/// faults and ring writes back.
mod port {
    use super::*;
    use crate::port::{RESULT_DECODE_ERR, RESULT_ERR};
    use crate::program::KfuncRef;

    /// The kfunc code of a name not in `helpers::KFUNCS`.
    const UNKNOWN_KFUNC: u64 = 9;
    /// Words per (slot, code) kfunc pair.
    const KFUNC_WORDS: usize = 2;
    /// Words per map (see [`map_words`]).
    const MAP_WORDS: usize = 7;
    /// `run`'s status word for an input that does not fit the program
    /// type (after it, the reason and the offending size).
    const RUN_BAD_INPUT: u64 = 3;

    /// The words of a `run` result: the status, a fault's kind, pc, detail
    /// code and its three operands, the return value, instructions run,
    /// tail calls taken, packet and context lengths, the prandom state and
    /// the map count, then each map's ring producer, then the count of
    /// ring writes and one `RING_WRITE_WORDS`-word write (map, position,
    /// length, offset in the result bytes) each.
    mod run_word {
        pub(super) const FAULT: usize = 1;
        pub(super) const FAULT_PC: usize = 2;
        pub(super) const FAULT_DETAIL: usize = 3;
        pub(super) const FAULT_A: usize = 4;
        pub(super) const FAULT_B: usize = 5;
        pub(super) const FAULT_C: usize = 6;
        pub(super) const BAD_INPUT: usize = 1;
        pub(super) const BAD_INPUT_SIZE: usize = 2;
        pub(super) const DECODE_VARIANT: usize = 1;
        pub(super) const DECODE_AT: usize = 2;
        pub(super) const DECODE_DETAIL: usize = 3;
        pub(super) const RET: usize = 7;
        pub(super) const INSNS: usize = 8;
        pub(super) const TAIL_CALLS: usize = 9;
        pub(super) const PACKET_LEN: usize = 10;
        pub(super) const CTX_LEN: usize = 11;
        pub(super) const PRANDOM: usize = 12;
        pub(super) const MAPS: usize = 13;
        pub(super) const PRODUCERS_AT: usize = 14;
        pub(super) const RING_WRITE_WORDS: usize = 4;
    }

    fn ptype_word(t: ProgramType) -> u64 {
        match t {
            ProgramType::Xdp => 0,
            ProgramType::SchedCls => 1,
            ProgramType::Tracepoint => 2,
            ProgramType::Kprobe => 3,
        }
    }

    fn ptype_of(w: u64) -> ProgramType {
        match w {
            0 => ProgramType::Xdp,
            1 => ProgramType::SchedCls,
            2 => ProgramType::Tracepoint,
            _ => ProgramType::Kprobe,
        }
    }

    /// (slot, code) pairs: the code is the name's index in
    /// `helpers::KFUNCS`, `UNKNOWN_KFUNC` for another name.
    pub(super) fn kfunc_words(kfuncs: &[KfuncRef]) -> Vec<u64> {
        let mut w = Vec::with_capacity(kfuncs.len() * KFUNC_WORDS);
        for k in kfuncs {
            let code = h::KFUNCS
                .iter()
                .position(|n| *n == k.name)
                .map_or(UNKNOWN_KFUNC, |i| i as u64);
            w.extend([k.slot as u64, code]);
        }
        w
    }

    /// `MAP_WORDS` words per map: kernel type, key size, value size, max
    /// entries, and for a ring buffer its size, producer and consumer.
    pub(super) fn map_words(env: &Env) -> Vec<u64> {
        let mut w = Vec::with_capacity(env.defs.len() * MAP_WORDS);
        for (d, st) in env.defs.iter().zip(&env.maps) {
            w.extend([
                u64::from(d.kind.kernel_type()),
                u64::from(d.key_size),
                u64::from(d.value_size),
                u64::from(d.max_entries),
            ]);
            match st {
                MapState::Ring(r) => w.extend([r.data.len() as u64, r.producer, r.consumer]),
                MapState::Kv { .. } => w.extend([0, 0, 0]),
            }
        }
        w
    }

    fn cfg_words(env: &Env) -> Vec<u64> {
        let c = &env.task.comm;
        let mut w = vec![
            u64::from(env.cpu),
            env.now_ns,
            env.prandom_state,
            env.insn_budget,
            u64::from(env.task.pid),
            u64::from(env.task.tgid),
            u64::from(env.task.uid),
            u64::from(env.task.gid),
            // `comm` as two little-endian words
            u64::from_le_bytes(c[..size_of::<u64>()].try_into().expect("8 bytes")),
            u64::from_le_bytes(c[size_of::<u64>()..].try_into().expect("8 bytes")),
            PT_REGS_SIZE as u64,
            env.sockets.len() as u64,
        ];
        for s in &env.sockets {
            w.push(u64::from(u32::from_le_bytes(s.daddr)));
            w.push(u64::from(u16::from_le_bytes(s.dport)));
        }
        w
    }

    fn tail_words(env: &Env) -> (Vec<u64>, Vec<crate::insn::RawInsn>, Vec<u64>) {
        let mut w = vec![env.targets.len() as u64];
        let mut slots = Vec::new();
        let mut aux = Vec::new();
        for (&(m, index), t) in &env.targets {
            w.extend([
                m as u64,
                u64::from(index),
                ptype_word(t.prog_type),
                slots.len() as u64,
                t.slots.len() as u64,
                aux.len() as u64,
                t.maps.len() as u64,
            ]);
            slots.extend_from_slice(&t.slots);
            aux.extend(t.maps.iter().map(|&m| m as u64));
            w.extend([aux.len() as u64, (t.kfuncs.len() / KFUNC_WORDS) as u64]);
            aux.extend_from_slice(&t.kfuncs);
        }
        (w, slots, aux)
    }

    fn access(d: u64, a: u64, b: u64, c: u64, t: ProgramType) -> String {
        match d {
            1 => format!("dereference of scalar {a:#x}"),
            2 => "use of released or dead memory".into(),
            3 => format!("access at {a} size {b} outside region of {c} bytes"),
            4 => "packet access before data".into(),
            5 => "socket fields".into(),
            6 => format!("{t:?} ctx field {a} size {b}"),
            7 => format!("{t:?} ctx write at {a} size {b}"),
            8 => "partial pointer store".into(),
            _ => "atomic on the context or packet".into(),
        }
    }

    fn helper_arg(d: u64, a: u64, b: u64) -> String {
        match d {
            1 => return format!("map index {} out of range", a as i32),
            5 => return format!("helper {} is not available to {:?}", a as i32, ptype_of(b)),
            6 => return format!("{}: arg #0 is not on the stack", h::KFUNCS[a as usize]),
            2 => "bpf_loop callback is not a function",
            3 => "bpf_tail_call needs a program array",
            4 => "tail call from a subprogram or callback",
            7 => "not a map",
            8 => "ringbuf map",
            9 => "no packet",
            10 => "not a ringbuf",
            11 => "not a ringbuf record",
            12 => "record not held",
            13 => "record pointer with offset",
            14 => "ring",
            15 => "not a socket",
            16 => "socket not held",
            17 => "bpf_get_current_comm with size 0",
            18 => "bpf_get_current_comm buffer",
            _ => "unsupported helper",
        }
        .into()
    }

    fn fault(w: &[u64], t: ProgramType) -> InterpError {
        let (pc, d, a, b, c) = (
            w[run_word::FAULT_PC] as usize,
            w[run_word::FAULT_DETAIL],
            w[run_word::FAULT_A],
            w[run_word::FAULT_B],
            w[run_word::FAULT_C],
        );
        match w[run_word::FAULT] {
            1 => InterpError::UninitRegister { pc, reg: a as u8 },
            2 => InterpError::InvalidAccess {
                pc,
                detail: access(d, a, b, c, t),
            },
            3 => InterpError::UninitStackRead { pc, off: a as i64 },
            4 => InterpError::BadHelperArg {
                pc,
                detail: helper_arg(d, a, b),
            },
            5 => InterpError::UnsupportedInsn { pc },
            6 => InterpError::ReferenceLeak {
                pc,
                count: a as usize,
            },
            7 => InterpError::InsnBudget,
            8 => InterpError::CallDepth { pc },
            _ => InterpError::PcOutOfRange { pc },
        }
    }

    pub(super) fn run(
        prog: &Program,
        env: &mut Env,
        input: Input<'_>,
    ) -> Result<RunResult, InterpError> {
        let skb_ctx;
        // the input's kind is its program type's word
        let kind = ptype_word(input.prog_type());
        let (pkt, ctx): (&[u8], &[u8]) = match input {
            Input::Xdp(p) => (p, &[]),
            Input::Skb { packet, meta } => {
                skb_ctx = meta.to_ctx(packet.len() as u32);
                (packet, &skb_ctx)
            }
            Input::Tracepoint(rec) => (&[], rec),
            Input::Kprobe(regs) => (&[], regs),
        };
        let tails = tail_words(env);
        let (cfg, maps) = (cfg_words(env), map_words(env));
        let (w, bytes) = crate::port::interp_run(
            &prog.insns,
            &kfunc_words(&prog.kfuncs),
            ptype_word(prog.prog_type),
            kind,
            pkt,
            ctx,
            &cfg,
            &maps,
            prog.maps.len() as u64,
            (&tails.0, &tails.1, &tails.2),
            &mut env.port,
        );
        match w[0] {
            RESULT_DECODE_ERR => {
                return Err(InterpError::Decode(
                    crate::port::decode_error(
                        w[run_word::DECODE_VARIANT],
                        w[run_word::DECODE_AT],
                        w[run_word::DECODE_DETAIL],
                    )
                    .to_string(),
                ));
            }
            RUN_BAD_INPUT => {
                return Err(InterpError::BadInput(match w[run_word::BAD_INPUT] {
                    1 => format!(
                        "tracepoint record of {} bytes exceeds {PERF_MAX_TRACE_SIZE}",
                        w[run_word::BAD_INPUT_SIZE]
                    ),
                    2 => format!(
                        "pt_regs must be {PT_REGS_SIZE} bytes on this architecture, got {}",
                        w[run_word::BAD_INPUT_SIZE]
                    ),
                    _ => "packet too long".into(),
                }));
            }
            _ => {}
        }
        env.prandom_state = w[run_word::PRANDOM];
        let nmaps = w[run_word::MAPS] as usize;
        let producers = run_word::PRODUCERS_AT..run_word::PRODUCERS_AT + nmaps;
        for (m, &prod) in w[producers.clone()].iter().enumerate() {
            if let MapState::Ring(r) = &mut env.maps[m] {
                r.producer = prod;
            }
        }
        let lb = producers.end;
        let writes = lb + 1..lb + 1 + run_word::RING_WRITE_WORDS * w[lb] as usize;
        for &[map, at, len, off] in w[writes].as_chunks::<{ run_word::RING_WRITE_WORDS }>().0 {
            let (at, len, off) = (at as usize, len as usize, off as usize);
            if let MapState::Ring(r) = &mut env.maps[map as usize] {
                let n = r.data.len();
                for (k, &b) in bytes[off..off + len].iter().enumerate() {
                    r.data[(at + k) % n] = b;
                }
            }
        }
        if w[0] == RESULT_ERR {
            return Err(fault(&w, prog.prog_type));
        }
        let (plen, clen) = (
            w[run_word::PACKET_LEN] as usize,
            w[run_word::CTX_LEN] as usize,
        );
        Ok(RunResult {
            ret: w[run_word::RET],
            insns: w[run_word::INSNS],
            packet: bytes[..plen].to_vec(),
            ctx: bytes[plen..plen + clen].to_vec(),
            tail_calls: w[run_word::TAIL_CALLS] as u32,
        })
    }
}

#[cfg(test)]
mod task_named_differential {
    use super::*;

    #[test]
    fn vesper_task_named_matches_reference() {
        for comm in [
            "",
            "a",
            "vesper",
            "exactly_fifteen",
            "sixteen_bytes_16",
            "very_long_task_name_exceeding_limit",
        ] {
            assert_eq!(
                Task::named(comm, 123, 456),
                Task::named_reference(comm, 123, 456),
                "comm={comm}"
            );
        }
    }

    #[test]
    #[ignore]
    fn abba_task_named() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let comms = [
            "",
            "vesper",
            "sixteen_bytes_16",
            "very_long_task_name_exceeding_limit",
        ];
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            for c in comms {
                let _ = std::hint::black_box(Task::named(c, 1000, 1000));
            }
        };
        let rust = || {
            for c in comms {
                let _ = std::hint::black_box(Task::named_reference(c, 1000, 1000));
            }
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "interp::Task::named port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod skb_to_ctx_differential {
    use super::*;

    fn sample_metas() -> Vec<SkbMeta> {
        vec![
            SkbMeta::default(),
            SkbMeta::test_run(&[0u8; ETH_HLEN]),
            SkbMeta {
                pkt_type: PACKET_MULTICAST,
                mark: 0x1234_5678,
                queue_mapping: 3,
                protocol: 0x0800,
                vlan_tci: 0x002a,
                vlan_proto: 0x8100,
                priority: 7,
                ingress_ifindex: 4,
                ifindex: 9,
                tc_index: 11,
                cb: [1, 2, 3, 4, 5],
                hash: 0xdead_beef,
                tc_classid: 0x0001_0010,
            },
            SkbMeta {
                pkt_type: PACKET_OTHERHOST,
                mark: u32::MAX,
                queue_mapping: u32::MAX,
                protocol: 0x86dd,
                vlan_tci: u32::MAX,
                vlan_proto: u32::MAX,
                priority: u32::MAX,
                ingress_ifindex: u32::MAX,
                ifindex: u32::MAX,
                tc_index: u32::MAX,
                cb: [u32::MAX; 5],
                hash: u32::MAX,
                tc_classid: u32::MAX,
            },
        ]
    }

    #[test]
    fn vesper_skb_to_ctx_matches_reference() {
        for m in sample_metas() {
            for len in [0u32, 14, 64, 1500, u32::MAX] {
                assert_eq!(m.to_ctx(len), m.to_ctx_reference(len));
            }
        }
    }

    #[test]
    #[ignore]
    fn abba_skb_to_ctx() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let metas = sample_metas();
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            for m in &metas {
                let _ = std::hint::black_box(m.to_ctx(64));
            }
        };
        let rust = || {
            for m in &metas {
                let _ = std::hint::black_box(m.to_ctx_reference(64));
            }
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "interp::SkbMeta::to_ctx port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod skb_test_run_differential {
    use super::*;

    fn frame(dst0: u8, dst_rest: u8, ty: [u8; 2], payload: &[u8]) -> Vec<u8> {
        let mut p = vec![dst_rest; ETH_ALEN];
        p[0] = dst0;
        p.extend_from_slice(&[0u8; ETH_ALEN]);
        p.extend_from_slice(&ty);
        p.extend_from_slice(payload);
        p
    }

    fn cases() -> Vec<Vec<u8>> {
        vec![
            vec![],
            vec![0u8; ETH_HLEN - 1],
            frame(0, 0, [0x08, 0x00], &[]),
            frame(0, 1, [0x08, 0x00], &[]),
            frame(1, 0, [0x86, 0xdd], &[]),
            frame(0xff, 0xff, [0x08, 0x06], &[]),
            frame(0, 0, [0x00, 0x2e], &RAW_802_3_MARK),
            frame(0, 0, [0x00, 0x2e], &[0xaa, 0xaa]),
            frame(0, 0, [0x05, 0xff], &[]),
            frame(0, 0, [0x06, 0x00], &[]),
            frame(2, 0, [0x00, 0x10], &[0xff]),
        ]
    }

    #[test]
    fn vesper_skb_test_run_matches_reference() {
        for p in cases() {
            assert_eq!(SkbMeta::test_run(&p), SkbMeta::test_run_reference(&p));
        }
    }

    #[test]
    #[ignore]
    fn abba_skb_test_run() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let all = cases();
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            for p in &all {
                let _ = std::hint::black_box(SkbMeta::test_run(p));
            }
        };
        let rust = || {
            for p in &all {
                let _ = std::hint::black_box(SkbMeta::test_run_reference(p));
            }
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "interp::SkbMeta::test_run port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod ringbuf_reader_differential {
    use super::*;

    fn write_rec(buf: &mut [u8], at: usize, hdr_word: u32, payload: &[u8]) -> usize {
        let mask = buf.len() - 1;
        for (i, &b) in hdr_word.to_le_bytes().iter().enumerate() {
            buf[(at + i) & mask] = b;
        }
        for (i, &b) in payload.iter().enumerate() {
            buf[(at + RINGBUF_HDR_SZ + i) & mask] = b;
        }
        (payload.len() + RINGBUF_HDR_SZ).div_ceil(RINGBUF_RECORD_ALIGN) * RINGBUF_RECORD_ALIGN
    }

    #[test]
    fn vesper_ringbuf_reader_matches_reference() {
        assert_eq!(
            RingBufReader::new(&[], 0, 0).err(),
            RingBufReader::new_reference(&[], 0, 0).err()
        );
        assert_eq!(
            RingBufReader::new(&[0u8; 30], 0, 0).err(),
            RingBufReader::new_reference(&[0u8; 30], 0, 0).err()
        );
        assert_eq!(
            RingBufReader::new(&[0u8; 64], 10, 5).err(),
            RingBufReader::new_reference(&[0u8; 64], 10, 5).err()
        );
        assert_eq!(
            RingBufReader::new(&[0u8; 64], 0, 65).err(),
            RingBufReader::new_reference(&[0u8; 64], 0, 65).err()
        );

        let mut buf = [0u8; 64];
        let mut pos = 56usize;
        let t1 = write_rec(&mut buf, pos, RINGBUF_DISCARD_BIT | 3, b"old");
        pos += t1;
        let t2 = write_rec(&mut buf, pos, 5, b"hello");
        pos += t2;
        let t3 = write_rec(&mut buf, pos, RINGBUF_BUSY_BIT | 4, b"wait");
        let producer = (pos + t3) as u64;

        let mut r_port = RingBufReader::new(&buf, 56, producer).unwrap();
        let mut r_rust = RingBufReader::new_reference(&buf, 56, producer).unwrap();
        for _ in 0..3 {
            assert_eq!(r_port.next_record(), r_rust.next_record_reference());
            assert_eq!(r_port.consumer(), r_rust.consumer());
        }

        // Corrupt length past producer
        let mut bad = [0u8; 64];
        write_rec(&mut bad, 0, 100, &[]);
        let mut rp = RingBufReader::new(&bad, 0, 16).unwrap();
        let mut rr = RingBufReader::new_reference(&bad, 0, 16).unwrap();
        assert_eq!(rp.next_record(), rr.next_record_reference());
    }

    #[test]
    #[ignore]
    fn abba_ringbuf_reader() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let mut buf = [0u8; 64];
        let t1 = write_rec(&mut buf, 0, 5, b"hello");
        let producer = t1 as u64;
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let mut r = RingBufReader::new(&buf, 0, producer).unwrap();
            let _ = std::hint::black_box(r.next_record());
        };
        let rust = || {
            let mut r = RingBufReader::new_reference(&buf, 0, producer).unwrap();
            let _ = std::hint::black_box(r.next_record_reference());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "interp::RingBufReader port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
