//! Intel PT control-flow reconstruction over a code image.
//!
//! Walks the instructions of a caller-provided code image (decoded by
//! [`crate::x86`]), consuming TNT bits at conditional branches and TIP packets at
//! indirect branches, returns and far transfers, to turn a packet stream into
//! an instruction-level branch trace. Supported:
//!
//! * TIP.PGE / TIP.PGD enable and disable, PSB+ FUP synchronisation;
//! * return compression (a taken TNT bit for a `ret` whose target is the top
//!   of the call stack), and uncompressed returns (a TIP);
//! * asynchronous events: a FUP naming the current IP followed by a TIP (the
//!   handler target) or TIP.PGD;
//! * OVF: the call stack is dropped and flow resumes at the next FUP or
//!   TIP.PGE;
//! * MODE.Exec, which selects 16/32/64-bit instruction decoding.
//!
//! Each branch is stamped with the TSC interval it lies in: the last TSC
//! packet before it and the next one after it. TSX (MODE.TSX transactions)
//! and `xbegin`/`xabort`/`xend` are rejected as unsupported. Mismatches
//! between packets and code (a TIP where a TNT bit is needed, an IP outside
//! the image, an undecodable instruction) are typed errors.

use std::borrow::Cow;
use std::collections::VecDeque;
use std::fmt;

use crate::ipt::{IpPacketKind, PtPacket, PtPacketAt};
use crate::x86::{self, Flow, Insn};

/// Longest x86 instruction.
const MAX_INSN_LEN: usize = 15;

/// A contiguous mapped code region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CodeSegment<'a> {
    pub base: u64,
    pub bytes: &'a [u8],
}

/// The code the trace ran through (one or more non-overlapping segments).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CodeImage<'a> {
    segments: Vec<CodeSegment<'a>>,
}

impl<'a> CodeImage<'a> {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn single(base: u64, bytes: &'a [u8]) -> Self {
        Self {
            segments: vec![CodeSegment { base, bytes }],
        }
    }
    #[cfg(vesper_port)]
    pub(crate) fn segments(&self) -> &[CodeSegment<'a>] {
        &self.segments
    }

    /// Add a segment; overlapping or address-overflowing segments are rejected.
    pub fn add(&mut self, base: u64, bytes: &'a [u8]) -> Result<(), FlowError> {
        if !Self::can_add_segment(&self.segments, base, bytes.len() as u64) {
            return Err(FlowError::BadSegment { base });
        }
        self.segments.push(CodeSegment { base, bytes });
        self.segments.sort_by_key(|s| s.base);
        Ok(())
    }

    #[cfg(vesper_port)]
    fn can_add_segment(segments: &[CodeSegment<'_>], base: u64, len: u64) -> bool {
        let mut pairs = Vec::with_capacity(segments.len() * 2);
        for s in segments {
            pairs.push(s.base);
            pairs.push(s.bytes.len() as u64);
        }
        crate::port::vesper::chrono_code_image_can_add(&pairs, base, len) != 0
    }

    #[cfg(any(not(vesper_port), test))]
    fn can_add_segment_rust(segments: &[CodeSegment<'_>], base: u64, len: u64) -> bool {
        let Some(end) = base.checked_add(len) else {
            return false;
        };
        !segments
            .iter()
            .any(|s| base < s.base + s.bytes.len() as u64 && s.base < end)
    }
    /// The bytes from `ip` to the end of its segment, continued into
    /// directly adjacent segments far enough to hold one instruction (at
    /// most 15 bytes on x86).
    pub fn at(&self, ip: u64) -> Option<Cow<'a, [u8]>> {
        let i = Self::locate_segment(&self.segments, ip)?;
        let s = self.segments[i];
        let rest = &s.bytes[(ip - s.base) as usize..];
        if rest.len() >= MAX_INSN_LEN {
            return Some(Cow::Borrowed(rest));
        }
        let mut joined = rest.to_vec();
        let mut end = s.base + s.bytes.len() as u64;
        for next in &self.segments[i + 1..] {
            if next.base != end || joined.len() >= MAX_INSN_LEN {
                break;
            }
            let take = (MAX_INSN_LEN - joined.len()).min(next.bytes.len());
            joined.extend_from_slice(&next.bytes[..take]);
            end += next.bytes.len() as u64;
        }
        Some(Cow::Owned(joined))
    }

    #[cfg(vesper_port)]
    fn locate_segment(segments: &[CodeSegment<'_>], ip: u64) -> Option<usize> {
        let mut pairs = Vec::with_capacity(segments.len() * 2);
        for s in segments {
            pairs.push(s.base);
            pairs.push(s.bytes.len() as u64);
        }
        let pos = crate::port::vesper::chrono_code_image_locate(&pairs, ip);
        if pos == 0 {
            None
        } else {
            Some((pos - 1) as usize)
        }
    }

    #[cfg(any(not(vesper_port), test))]
    fn locate_segment_rust(segments: &[CodeSegment<'_>], ip: u64) -> Option<usize> {
        segments.iter().position(|s| {
            ip.checked_sub(s.base)
                .is_some_and(|off| off < s.bytes.len() as u64)
        })
    }
}

/// What kind of control transfer a [`Branch`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BranchKind {
    /// A conditional branch (TNT bit).
    Conditional {
        taken: bool,
    },
    DirectJump,
    DirectCall,
    IndirectJump,
    IndirectCall,
    /// A return; `compressed` when answered by a TNT bit.
    Return {
        compressed: bool,
    },
    /// Far transfer, software interrupt, system call or exception.
    Far,
    /// Asynchronous event (FUP + TIP).
    Async,
    /// Tracing enabled at `to` (TIP.PGE).
    Enable,
    /// Tracing disabled after `from` (TIP.PGD); `to` is the target if known.
    Disable,
}

/// One reconstructed control transfer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Branch {
    /// Address of the branching instruction (for `Enable`, the enable IP).
    pub from: u64,
    /// Where execution continued; `None` when tracing stopped without a
    /// target.
    pub to: Option<u64>,
    pub kind: BranchKind,
    /// Last TSC packet value before this branch (the branch ran at or after it).
    pub tsc_lo: Option<u64>,
    /// First TSC packet value after this branch (the branch ran before it).
    pub tsc_hi: Option<u64>,
    /// Index of the packet that resolved this branch.
    pub packet_index: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FlowLimits {
    /// Maximum instructions walked (straight-line code included).
    pub max_instructions: u64,
    /// Maximum return-stack depth kept for return compression.
    pub max_call_depth: usize,
}

impl Default for FlowLimits {
    fn default() -> Self {
        Self {
            max_instructions: 10_000_000,
            max_call_depth: 64,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FlowError {
    BadSegment {
        base: u64,
    },
    /// Execution reached an address outside the image.
    IpOutsideImage {
        ip: u64,
        packet_index: usize,
    },
    /// The bytes at `ip` do not decode as an instruction.
    BadInstruction {
        ip: u64,
    },
    /// The instruction at `ip` needs a TNT bit; packet `found` is something else.
    ExpectedTnt {
        ip: u64,
        found: Option<usize>,
    },
    /// The instruction at `ip` needs a TIP; packet `found` is something else.
    ExpectedTip {
        ip: u64,
        found: Option<usize>,
    },
    /// A compressed return (taken TNT bit) with an empty call stack, or a
    /// not-taken bit for a return.
    BadCompressedReturn {
        ip: u64,
    },
    /// A packet that cannot occur in the current state.
    UnexpectedPacket {
        packet_index: usize,
    },
    /// A PSB+ FUP names a different IP than the reconstructed one.
    Desynchronized {
        expected: u64,
        found: u64,
        packet_index: usize,
    },
    /// A TIP carries no IP where a target is needed.
    SuppressedTarget {
        packet_index: usize,
    },
    /// TSX or another feature this reconstructor does not model.
    Unsupported {
        ip: u64,
        what: &'static str,
    },
    InstructionBudget {
        limit: u64,
    },
    /// TNT bits left over at the end of the packets; the code image does not
    /// match the trace.
    UnusedTnt {
        bits: usize,
    },
}

impl fmt::Display for FlowError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "intel pt flow: {self:?}")
    }
}
impl std::error::Error for FlowError {}

/// A reconstructed trace.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FlowTrace {
    pub branches: Vec<Branch>,
    /// Instructions walked (each executed instruction once).
    pub instructions: u64,
    /// Where reconstruction stopped (more packets were needed), if tracing
    /// was still enabled.
    pub stopped_at: Option<u64>,
    /// OVF packets seen (flow before each was lost).
    pub overflows: u32,
}

struct Walker<'p, 'i> {
    packets: &'p [PtPacketAt],
    next: usize,
    image: &'p CodeImage<'i>,
    limits: FlowLimits,
    /// Pending TNT bits: (taken, packet index, TSC when the packet was read).
    tnt: VecDeque<(bool, usize, Option<u64>)>,
    /// TSC in effect when the most recent flow packet was consumed: the
    /// conservative lower bound for branches that emit no packet.
    flow_tsc: Option<u64>,
    calls: Vec<u64>,
    bitness: u32,
    tsc: Option<u64>,
    trace: FlowTrace,
    /// Index into `trace.branches` of the first branch not yet given a
    /// following TSC.
    open_tsc_from: usize,
}

impl Walker<'_, '_> {
    fn note_tsc(&mut self, tsc: u64) {
        for b in &mut self.trace.branches[self.open_tsc_from..] {
            b.tsc_hi = Some(tsc);
        }
        self.open_tsc_from = self.trace.branches.len();
        self.tsc = Some(tsc);
    }

    /// A flow packet was consumed.
    fn consumed(&mut self) {
        self.flow_tsc = self.tsc;
    }

    /// Push a branch resolved by the packet just consumed.
    fn push(&mut self, from: u64, to: Option<u64>, kind: BranchKind, packet_index: usize) {
        let lo = self.tsc;
        self.push_at(from, to, kind, packet_index, lo);
    }

    fn push_at(
        &mut self,
        from: u64,
        to: Option<u64>,
        kind: BranchKind,
        packet_index: usize,
        tsc_lo: Option<u64>,
    ) {
        self.trace.branches.push(Branch {
            from,
            to,
            kind,
            tsc_lo,
            tsc_hi: None,
            packet_index,
        });
    }

    /// Apply packet `i` if it only updates timing, mode or paging state.
    fn bookkeep(&mut self, i: usize) -> Result<bool, FlowError> {
        match self.packets[i].packet {
            PtPacket::Tsc { tsc } => self.note_tsc(tsc),
            PtPacket::ModeExec { cs_l, cs_d } => {
                self.bitness = if cs_l {
                    64
                } else if cs_d {
                    32
                } else {
                    16
                }
            }
            PtPacket::ModeTsx { in_tx, tx_abort } => {
                if in_tx || tx_abort {
                    return Err(FlowError::Unsupported {
                        ip: 0,
                        what: "TSX transactions",
                    });
                }
            }
            PtPacket::Pip { .. } | PtPacket::PsbEnd => {}
            ref t if t.is_timing() => {}
            _ => return Ok(false),
        }
        Ok(true)
    }

    /// Consume bookkeeping packets; return the index of the next
    /// flow-relevant one (without consuming it).
    fn peek_flow(&mut self) -> Result<Option<usize>, FlowError> {
        while self.next < self.packets.len() {
            if !self.bookkeep(self.next)? {
                return Ok(Some(self.next));
            }
            self.next += 1;
        }
        Ok(None)
    }

    /// Next TNT bit, refilling from packets.
    fn take_tnt(&mut self, ip: u64) -> Result<Option<(bool, usize, Option<u64>)>, FlowError> {
        if let Some(bit) = self.tnt.pop_front() {
            return Ok(Some(bit));
        }
        match self.peek_flow()? {
            None => Ok(None),
            Some(i) => match self.packets[i].packet {
                PtPacket::Tnt { tnt, .. } => {
                    self.next += 1;
                    self.consumed();
                    let tsc = self.tsc;
                    self.tnt.extend(tnt.iter().map(|t| (t, i, tsc)));
                    Ok(self.tnt.pop_front())
                }
                _ => Err(FlowError::ExpectedTnt { ip, found: Some(i) }),
            },
        }
    }

    /// Next TIP or TIP.PGD (for indirect transfers).
    fn take_tip(
        &mut self,
        ip: u64,
    ) -> Result<Option<(IpPacketKind, Option<u64>, usize)>, FlowError> {
        if !self.tnt.is_empty() {
            return Err(FlowError::ExpectedTip {
                ip,
                found: Some(self.tnt[0].1),
            });
        }
        match self.peek_flow()? {
            None => Ok(None),
            Some(i) => match self.packets[i].packet {
                PtPacket::Ip {
                    kind: kind @ (IpPacketKind::Tip | IpPacketKind::TipPgd),
                    ip: target,
                    ..
                } => {
                    self.next += 1;
                    self.consumed();
                    Ok(Some((kind, target, i)))
                }
                _ => Err(FlowError::ExpectedTip { ip, found: Some(i) }),
            },
        }
    }

    /// While tracing is disabled or unsynchronised: find where it resumes.
    fn resume_point(&mut self) -> Result<Option<u64>, FlowError> {
        loop {
            let Some(i) = self.peek_flow()? else {
                return Ok(None);
            };
            self.next += 1;
            self.consumed();
            match self.packets[i].packet {
                PtPacket::Psb | PtPacket::Ovf | PtPacket::TraceStop => {
                    if self.packets[i].packet == PtPacket::Ovf {
                        self.trace.overflows += 1;
                        self.calls.clear();
                        self.tnt.clear();
                    }
                }
                PtPacket::Ip {
                    kind: IpPacketKind::TipPge,
                    ip: Some(ip),
                    ..
                } => {
                    self.push(ip, Some(ip), BranchKind::Enable, i);
                    return Ok(Some(ip));
                }
                PtPacket::Ip {
                    kind: IpPacketKind::Fup,
                    ip: Some(ip),
                    ..
                } => {
                    // A PSB+ FUP can name the same first IP as an explicit
                    // TIP.PGE after PSBEND. Let the enable packet own that
                    // transition, without walking the instruction twice.
                    let after_fup = self.next;
                    if let Some(j) = self.peek_flow()?
                        && let PtPacket::Ip {
                            kind: IpPacketKind::TipPge,
                            ip: Some(target),
                            ..
                        } = self.packets[j].packet
                        && target == ip
                        && self.packets[after_fup..j]
                            .iter()
                            .any(|p| p.packet == PtPacket::PsbEnd)
                    {
                        continue;
                    }
                    return Ok(Some(ip));
                }
                // A disable while already disabled carries no flow.
                PtPacket::Ip {
                    kind: IpPacketKind::TipPgd,
                    ..
                } => {}
                _ => return Err(FlowError::UnexpectedPacket { packet_index: i }),
            }
        }
    }

    /// Handle packets that can interrupt straight-line flow at `ip`: PSB+
    /// resynchronisation, asynchronous FUP+TIP, OVF and a TIP.PGD naming
    /// the current IP (tracing filtered out at a branch target). Returns the new IP (or `None` when tracing stopped);
    /// `Ok(Some(ip))` unchanged when nothing applies.
    fn interrupts(&mut self, mut ip: u64) -> Result<Option<u64>, FlowError> {
        if !self.tnt.is_empty() {
            return Ok(Some(ip));
        }
        loop {
            let Some(i) = self.peek_flow()? else {
                return Ok(Some(ip));
            };
            match self.packets[i].packet {
                PtPacket::Psb => {
                    self.next += 1;
                    self.consumed();
                    // PSB+ up to PSBEND: an optional FUP restates the current IP.
                    while let Some(p) = self.packets.get(self.next) {
                        let j = self.next;
                        match p.packet {
                            PtPacket::PsbEnd => {
                                self.next += 1;
                                break;
                            }
                            PtPacket::Ip {
                                kind: IpPacketKind::Fup,
                                ip: found,
                                ..
                            } => {
                                // The PSB may be emitted after straight-line
                                // code that produced no packet: walk it.
                                if let Some(found) = found
                                    && found != ip
                                {
                                    if !self.walk_straight(ip, found)? {
                                        return Err(FlowError::Desynchronized {
                                            expected: ip,
                                            found,
                                            packet_index: j,
                                        });
                                    }
                                    ip = found;
                                }
                            }
                            _ => {
                                if !self.bookkeep(j)? {
                                    return Err(FlowError::UnexpectedPacket { packet_index: j });
                                }
                            }
                        }
                        self.next += 1;
                    }
                }
                PtPacket::Ip {
                    kind: IpPacketKind::Fup,
                    ip: Some(at),
                    ..
                } if at == ip => {
                    self.next += 1;
                    self.consumed();
                    match self.take_tip(ip)? {
                        Some((IpPacketKind::Tip, Some(to), j)) => {
                            self.push(ip, Some(to), BranchKind::Async, j);
                            return Ok(Some(to));
                        }
                        Some((IpPacketKind::TipPgd, to, j)) => {
                            self.push(ip, to, BranchKind::Disable, j);
                            return self.resume_point();
                        }
                        Some((_, None, j)) => {
                            return Err(FlowError::SuppressedTarget { packet_index: j });
                        }
                        Some((_, _, j)) => {
                            return Err(FlowError::UnexpectedPacket { packet_index: j });
                        }
                        None => return Ok(None),
                    }
                }
                PtPacket::Ip {
                    kind: IpPacketKind::TipPgd,
                    ip: to,
                    ..
                } if to == Some(ip) => {
                    self.next += 1;
                    self.consumed();
                    self.push(ip, to, BranchKind::Disable, i);
                    return self.resume_point();
                }
                PtPacket::Ovf => {
                    self.next += 1;
                    self.consumed();
                    self.trace.overflows += 1;
                    self.calls.clear();
                    return self.resume_point();
                }
                _ => return Ok(Some(ip)),
            }
        }
    }

    fn decode(&mut self, ip: u64) -> Result<Insn, FlowError> {
        let bytes = self.image.at(ip).ok_or(FlowError::IpOutsideImage {
            ip,
            packet_index: self.next,
        })?;
        x86::decode(self.bitness, &bytes, ip).ok_or(FlowError::BadInstruction { ip })
    }

    /// Execute from `from` to `to` through instructions that need no packet
    /// (straight-line code, direct jumps and calls). False if a branch that
    /// needs a packet comes first.
    fn walk_straight(&mut self, mut from: u64, to: u64) -> Result<bool, FlowError> {
        while from != to {
            if self.trace.instructions == self.limits.max_instructions {
                return Err(FlowError::InstructionBudget {
                    limit: self.limits.max_instructions,
                });
            }
            let insn = self.decode(from)?;
            self.trace.instructions += 1;
            let lo = self.flow_tsc;
            let next_ip = from.wrapping_add(u64::from(insn.len));
            from = match insn.flow {
                Flow::Next => next_ip,
                Flow::UnconditionalBranch if !insn.far => {
                    let t = insn.target;
                    self.push_at(from, Some(t), BranchKind::DirectJump, self.next, lo);
                    t
                }
                Flow::Call if !insn.far => {
                    let t = insn.target;
                    self.call_push(next_ip);
                    self.push_at(from, Some(t), BranchKind::DirectCall, self.next, lo);
                    t
                }
                _ => {
                    self.trace.instructions -= 1;
                    return Ok(false);
                }
            };
        }
        Ok(true)
    }

    fn transfer(
        &mut self,
        ip: u64,
        kind: BranchKind,
        tip: Option<(IpPacketKind, Option<u64>, usize)>,
    ) -> Result<Option<u64>, FlowError> {
        match tip {
            None => {
                self.trace.stopped_at = Some(ip);
                Ok(None)
            }
            Some((IpPacketKind::Tip, Some(to), i)) => {
                self.push(ip, Some(to), kind, i);
                Ok(Some(to))
            }
            Some((IpPacketKind::Tip, None, i)) => {
                Err(FlowError::SuppressedTarget { packet_index: i })
            }
            Some((_, to, i)) => {
                self.push(ip, to, BranchKind::Disable, i);
                self.resume_point()
            }
        }
    }

    fn call_push(&mut self, ret: u64) {
        if self.limits.max_call_depth == 0 {
            return;
        }
        if self.calls.len() == self.limits.max_call_depth {
            self.calls.remove(0);
        }
        self.calls.push(ret);
    }

    fn run(mut self) -> Result<FlowTrace, FlowError> {
        let mut ip = self.resume_point()?;
        'walk: while let Some(mut cur) = ip {
            // Apply every interruption at this IP (an async event may land
            // where an overflow or another event follows).
            loop {
                match self.interrupts(cur)? {
                    None => break 'walk,
                    Some(next) if next == cur => break,
                    Some(next) => cur = next,
                }
            }
            if self.trace.instructions == self.limits.max_instructions {
                return Err(FlowError::InstructionBudget {
                    limit: self.limits.max_instructions,
                });
            }
            let insn = self.decode(cur)?;
            self.trace.instructions += 1;
            let next_ip = cur.wrapping_add(u64::from(insn.len));
            let far = insn.far;
            ip = if far {
                let tip = self.take_tip(cur)?;
                self.transfer(cur, BranchKind::Far, tip)?
            } else {
                match insn.flow {
                    Flow::Next => Some(next_ip),
                    Flow::UnconditionalBranch => {
                        let to = insn.target;
                        let lo = self.flow_tsc;
                        self.push_at(cur, Some(to), BranchKind::DirectJump, self.next, lo);
                        Some(to)
                    }
                    Flow::Call => {
                        let to = insn.target;
                        self.call_push(next_ip);
                        let lo = self.flow_tsc;
                        self.push_at(cur, Some(to), BranchKind::DirectCall, self.next, lo);
                        Some(to)
                    }
                    Flow::ConditionalBranch => match self.take_tnt(cur)? {
                        None => {
                            self.trace.stopped_at = Some(cur);
                            None
                        }
                        Some((taken, i, lo)) => {
                            let to = if taken { insn.target } else { next_ip };
                            self.push_at(cur, Some(to), BranchKind::Conditional { taken }, i, lo);
                            Some(to)
                        }
                    },
                    Flow::IndirectBranch => {
                        let tip = self.take_tip(cur)?;
                        self.transfer(cur, BranchKind::IndirectJump, tip)?
                    }
                    Flow::IndirectCall => {
                        let tip = self.take_tip(cur)?;
                        if tip.is_some() {
                            self.call_push(next_ip);
                        }
                        self.transfer(cur, BranchKind::IndirectCall, tip)?
                    }
                    Flow::Return => {
                        // A pending or next TNT bit answers a compressed return.
                        let compressed = !self.tnt.is_empty()
                            || matches!(
                                self.peek_flow()?.map(|i| self.packets[i].packet),
                                Some(PtPacket::Tnt { .. })
                            );
                        if compressed {
                            let (taken, i, lo) = self
                                .take_tnt(cur)?
                                .ok_or(FlowError::BadCompressedReturn { ip: cur })?;
                            let to = self.calls.pop();
                            match (taken, to) {
                                (true, Some(to)) => {
                                    self.push_at(
                                        cur,
                                        Some(to),
                                        BranchKind::Return { compressed: true },
                                        i,
                                        lo,
                                    );
                                    Some(to)
                                }
                                _ => return Err(FlowError::BadCompressedReturn { ip: cur }),
                            }
                        } else {
                            let tip = self.take_tip(cur)?;
                            if tip.is_some() {
                                self.calls.pop();
                            }
                            self.transfer(cur, BranchKind::Return { compressed: false }, tip)?
                        }
                    }
                    Flow::Interrupt | Flow::Exception => {
                        let tip = self.take_tip(cur)?;
                        self.transfer(cur, BranchKind::Far, tip)?
                    }
                    Flow::XbeginXabortXend => {
                        return Err(FlowError::Unsupported {
                            ip: cur,
                            what: "xbegin/xabort/xend",
                        });
                    }
                }
            };
        }
        // Drain trailing bookkeeping so a final TSC closes open intervals.
        while self
            .peek_flow()?
            .is_some_and(|i| matches!(self.packets[i].packet, PtPacket::Psb | PtPacket::TraceStop))
        {
            self.next += 1;
        }
        if !self.tnt.is_empty() {
            return Err(FlowError::UnusedTnt {
                bits: self.tnt.len(),
            });
        }
        Ok(self.trace)
    }
}

/// Reconstruct the branch trace of `packets` over `image`.
///
/// Reconstruction starts at the first TIP.PGE or PSB+ FUP and stops when
/// the packets run out at an instruction that needs one.
pub fn reconstruct(
    packets: &[PtPacketAt],
    image: &CodeImage<'_>,
    limits: FlowLimits,
) -> Result<FlowTrace, FlowError> {
    Walker {
        packets,
        next: 0,
        image,
        limits,
        tnt: VecDeque::new(),
        flow_tsc: None,
        calls: Vec::new(),
        bitness: 64,
        tsc: None,
        trace: FlowTrace::default(),
        open_tsc_from: 0,
    }
    .run()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_image_can_add_matches_rust() {
        let b1 = [0u8; 16];
        let b2 = [0u8; 32];
        let existing = [
            CodeSegment {
                base: 0x1000,
                bytes: &b1,
            },
            CodeSegment {
                base: 0x2000,
                bytes: &b2,
            },
        ];
        let cases = [
            (0x0ff0, 16),
            (0x0ff0, 17),
            (0x1010, 8),
            (0x1ff0, 16),
            (0x2010, 4),
            (u64::MAX - 4, 8),
        ];
        for (base, len) in cases {
            assert_eq!(
                CodeImage::can_add_segment(&existing, base, len),
                CodeImage::can_add_segment_rust(&existing, base, len),
                "base={base:#x}, len={len}"
            );
        }
        for ip in [
            0x0fffu64, 0x1000, 0x100f, 0x1010, 0x1fff, 0x2000, 0x201f, 0x2020,
        ] {
            assert_eq!(
                CodeImage::locate_segment(&existing, ip),
                CodeImage::locate_segment_rust(&existing, ip),
                "ip={ip:#x}"
            );
        }
    }

    #[cfg(vesper_port)]
    #[test]
    #[ignore = "ABBA speed benchmark; run with --ignored --nocapture"]
    fn abba_chrono_geometry_and_segment() {
        use crate::tracked_arena::TrackedArena;
        use std::hint::black_box;
        use std::time::Instant;

        const WARMUP_ITERS: usize = 500;
        const BENCH_ITERS: usize = 200_000;
        const ROUNDS: usize = 5;
        const TEST_LEN: usize = 65_536;
        const TEST_SHARD: usize = 4096;
        const TEST_PAGE: usize = 4096;

        let b1 = [0u8; 16];
        let existing = [CodeSegment {
            base: 0x1000,
            bytes: &b1,
        }];

        let run_port = |iters: usize| -> u64 {
            let mut acc = 0u64;
            for _ in 0..iters {
                if let Ok(c) = TrackedArena::shard_count_for(
                    black_box(TEST_LEN),
                    black_box(TEST_SHARD),
                    black_box(TEST_PAGE),
                ) {
                    acc = acc.wrapping_add(c as u64);
                }
                if CodeImage::can_add_segment(&existing, black_box(0x2000), black_box(32)) {
                    acc = acc.wrapping_add(1);
                }
            }
            acc
        };
        let run_rust = |iters: usize| -> u64 {
            let mut acc = 0u64;
            for _ in 0..iters {
                if let Ok(c) = TrackedArena::shard_count_for_rust(
                    black_box(TEST_LEN),
                    black_box(TEST_SHARD),
                    black_box(TEST_PAGE),
                ) {
                    acc = acc.wrapping_add(c as u64);
                }
                if CodeImage::can_add_segment_rust(&existing, black_box(0x2000), black_box(32)) {
                    acc = acc.wrapping_add(1);
                }
            }
            acc
        };

        black_box(run_port(WARMUP_ITERS));
        black_box(run_rust(WARMUP_ITERS));

        let mut ratios = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a1 = t0.elapsed().as_nanos() as f64;

            let t1 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b1 = t1.elapsed().as_nanos() as f64;

            let t2 = Instant::now();
            black_box(run_rust(BENCH_ITERS));
            let b2 = t2.elapsed().as_nanos() as f64;

            let t3 = Instant::now();
            black_box(run_port(BENCH_ITERS));
            let a2 = t3.elapsed().as_nanos() as f64;

            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|x, y| x.total_cmp(y));
        let median = ratios[ROUNDS / 2];
        println!(
            "abba_chrono_geometry_and_segment: median={median:.3}x [{:.3}, {:.3}]",
            ratios[0],
            ratios[ROUNDS - 1]
        );
    }
}
