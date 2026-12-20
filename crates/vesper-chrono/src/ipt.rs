//! Intel Processor Trace packet decoder (§31.1 item 3).
//!
//! Decodes the packet layer of the Intel PT format (Intel SDM Vol. 3C,
//! chapter "Intel Processor Trace", packet definitions) into a typed packet
//! stream: PSB, PSBEND, short and long TNT, TIP / TIP.PGE / TIP.PGD / FUP with
//! all IP-compression modes, PIP, MODE.Exec / MODE.TSX, CBR, TSC, MTC, CYC,
//! TMA, OVF, TraceStop and PAD.
//!
//! Decoding starts at a PSB (`PtDecoder::new` requires one at offset 0 after
//! padding; `PtDecoder::sync` searches for the first). The "last IP" used by
//! IP compression is reset to zero at every PSB, as the format specifies.
//! Unknown, reserved, malformed or truncated packets are typed errors and end
//! the stream; the decoder never panics on untrusted bytes.
//!
//! The decoder has only been exercised on streams produced by the test
//! encoder in `tests/ipt.rs`, written independently from the SDM tables. No
//! trace from real hardware has been decoded (the development host has no
//! `intel_pt` PMU).

use std::fmt;

/// A PSB is `02 82` repeated eight times.
pub const PSB_BYTES: [u8; 16] = [
    0x02, 0x82, 0x02, 0x82, 0x02, 0x82, 0x02, 0x82, 0x02, 0x82, 0x02, 0x82, 0x02, 0x82, 0x02, 0x82,
];

// Packet header bytes (Intel SDM Vol. 3C, "Intel Processor Trace", packet
// definitions).
/// PAD.
const PT_PAD: u8 = 0x00;
/// The escape of the extended (two-byte) opcodes.
const PT_EXT: u8 = 0x02;
const PT_TSC: u8 = 0x19;
const PT_MTC: u8 = 0x59;
const PT_MODE: u8 = 0x99;
/// Bit 0 of a short TNT header is 0.
const SHORT_TNT_MASK: u8 = 0b1;
/// A CYC header has bits 1:0 set.
const CYC_MASK: u8 = 0b11;
/// The Exp bit of a CYC header: another CYC byte follows.
const CYC_EXP: u8 = 0b100;
/// Where the cycle count starts in a CYC header.
const CYC_HEADER_SHIFT: u32 = 3;
/// Cycle-count bits in a CYC header.
const CYC_HEADER_BITS: u32 = 5;
/// Cycle-count bits in each further CYC byte (bits 7:1).
const CYC_CHUNK_BITS: u32 = 7;
/// Bit 0 of a further CYC byte: another byte follows.
const CYC_MORE: u8 = 1;

/// The opcode bits of an IP packet header (bits 4:0).
const IP_OPCODE_MASK: u8 = 0x1f;
/// IPBytes, bits 7:5 of an IP packet header.
const IP_BYTES_SHIFT: u32 = 5;
const PT_TIP: u8 = 0x0d;
const PT_TIP_PGE: u8 = 0x11;
const PT_TIP_PGD: u8 = 0x01;
const PT_FUP: u8 = 0x1d;

// Extended opcodes (the byte after [`PT_EXT`]).
const EXT_PSB: u8 = 0x82;
const EXT_PSBEND: u8 = 0x23;
const EXT_OVF: u8 = 0xf3;
const EXT_TRACE_STOP: u8 = 0x83;
const EXT_LONG_TNT: u8 = 0xa3;
const EXT_PIP: u8 = 0x43;
const EXT_CBR: u8 = 0x03;
const EXT_TMA: u8 = 0x73;

// Packet lengths in bytes.
const TSC_LEN: usize = 8;
const MTC_LEN: usize = 2;
const MODE_LEN: usize = 2;
/// An extended packet's two opcode bytes, the whole of PSBEND, OVF and
/// TraceStop.
const EXT_LEN: usize = 2;
const LONG_TNT_LEN: usize = 8;
const PIP_LEN: usize = 8;
const CBR_LEN: usize = 4;
const TMA_LEN: usize = 7;

/// The header of a packet without an extended opcode; its payload follows.
const HEADER_LEN: usize = 1;
/// The byte of an extended packet that holds its opcode.
const EXT_OPCODE_BYTE: usize = 1;
/// The leaf of a MODE packet, bits 7:5 of its payload.
const MODE_LEAF_SHIFT: u32 = 5;
const MODE_LEAF_EXEC: u8 = 0b000;
const MODE_LEAF_TSX: u8 = 0b001;
/// Reserved bits 4:2 of a MODE.Exec or MODE.TSX payload.
const MODE_RESERVED: u8 = 0b1_1100;
/// MODE.Exec CS.L and CS.D; MODE.TSX InTX and TXAbort.
const MODE_CS_L: u8 = 1 << 0;
const MODE_CS_D: u8 = 1 << 1;
const MODE_IN_TX: u8 = 1 << 0;
const MODE_TX_ABORT: u8 = 1 << 1;
/// The NR (non-root) bit of a PIP payload; bits 47:1 are CR3\[51:5\].
const PIP_NR: u64 = 1;
const PIP_CR3_SHIFT: u32 = 4;
/// CBR: the core:bus ratio byte and the reserved byte after it.
const CBR_RATIO: usize = 2;
const CBR_RESERVED: usize = 3;
/// TMA: CTC\[15:0\], a reserved byte, then the fast counter's low byte and
/// its bit 8.
const TMA_CTC_LO: usize = 2;
const TMA_CTC_HI: usize = 3;
const TMA_RESERVED: usize = 4;
const TMA_FC_LO: usize = 5;
const TMA_FC_HI: usize = 6;
/// The fast counter's bit 8, bit 0 of [`TMA_FC_HI`]; the rest is reserved.
const TMA_FC_BIT8: u8 = 1;

/// The most branches a long TNT carries.
const MAX_LONG_TNT_BITS: usize = 47;
/// The IP bits a 48-bit IP payload carries.
const IP48_MASK: u64 = 0xffff_ffff_ffff;
/// Sign-extends a 48-bit IP to 64 bits.
const SEXT48_SHIFT: u32 = 16;

/// Which IP-carrying packet a [`PtPacket::Ip`] is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpPacketKind {
    /// Target of an indirect branch, return or far transfer.
    Tip,
    /// Tracing enabled (packet generation enable) at this IP.
    TipPge,
    /// Tracing disabled; the IP, when present, is the branch target.
    TipPgd,
    /// Flow update: source IP of an asynchronous event, or the current IP
    /// inside PSB+.
    Fup,
}

/// How the IP of an IP packet was compressed (the IPBytes field).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum IpCompression {
    /// `000`: IP suppressed (out of context).
    Suppressed,
    /// `001`: IP\[15:0\], upper bits from the last IP.
    Update16,
    /// `010`: IP\[31:0\], upper bits from the last IP.
    Update32,
    /// `011`: IP\[47:0\], sign-extended from bit 47.
    Sext48,
    /// `100`: IP\[47:0\], upper 16 bits from the last IP.
    Update48,
    /// `110`: the full 64-bit IP.
    Full,
}

impl IpCompression {
    pub fn from_ip_bytes(bits: u8) -> Option<Self> {
        Some(match bits {
            0b000 => Self::Suppressed,
            0b001 => Self::Update16,
            0b010 => Self::Update32,
            0b011 => Self::Sext48,
            0b100 => Self::Update48,
            0b110 => Self::Full,
            _ => return None,
        })
    }
    pub fn ip_bytes(self) -> u8 {
        match self {
            Self::Suppressed => 0b000,
            Self::Update16 => 0b001,
            Self::Update32 => 0b010,
            Self::Sext48 => 0b011,
            Self::Update48 => 0b100,
            Self::Full => 0b110,
        }
    }
    /// Payload bytes following the header.
    pub fn payload_len(self) -> usize {
        match self {
            Self::Suppressed => 0,
            Self::Update16 => 2,
            Self::Update32 => 4,
            Self::Sext48 | Self::Update48 => 6,
            Self::Full => 8,
        }
    }
    /// Reconstruct the IP from the payload and the last IP.
    pub fn apply(self, payload: u64, last_ip: u64) -> Option<u64> {
        Some(match self {
            Self::Suppressed => return None,
            Self::Update16 => (last_ip & !u64::from(u16::MAX)) | (payload & u64::from(u16::MAX)),
            Self::Update32 => (last_ip & !u64::from(u32::MAX)) | (payload & u64::from(u32::MAX)),
            Self::Sext48 => (((payload << SEXT48_SHIFT) as i64) >> SEXT48_SHIFT) as u64,
            Self::Update48 => (last_ip & !IP48_MASK) | (payload & IP48_MASK),
            Self::Full => payload,
        })
    }
}

/// Taken / not-taken bits of a TNT packet, oldest first.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Tnt {
    /// Bit `count - 1` is the oldest branch, bit 0 the youngest.
    pub bits: u64,
    pub count: u8,
}

impl Tnt {
    /// Iterate the branches oldest first (`true` = taken).
    pub fn iter(self) -> impl Iterator<Item = bool> {
        (0..self.count)
            .rev()
            .map(move |i| (self.bits >> i) & 1 == 1)
    }
    pub fn from_bools(taken: &[bool]) -> Option<Self> {
        if taken.is_empty() || taken.len() > MAX_LONG_TNT_BITS {
            return None;
        }
        let bits = taken.iter().fold(0u64, |acc, t| (acc << 1) | u64::from(*t));
        Some(Self {
            bits,
            count: taken.len() as u8,
        })
    }
}

/// One decoded packet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PtPacket {
    Pad,
    Psb,
    PsbEnd,
    /// Short (1..=6 bits) or long (1..=47 bits) TNT.
    Tnt {
        tnt: Tnt,
        long: bool,
    },
    /// TIP, TIP.PGE, TIP.PGD or FUP. `ip` is `None` when suppressed.
    Ip {
        kind: IpPacketKind,
        compression: IpCompression,
        ip: Option<u64>,
    },
    /// Paging information: CR3 and the non-root (VMX) bit.
    Pip {
        cr3: u64,
        non_root: bool,
    },
    /// MODE.Exec: `cs_l` (64-bit) and `cs_d` (32-bit default size).
    ModeExec {
        cs_l: bool,
        cs_d: bool,
    },
    /// MODE.TSX.
    ModeTsx {
        in_tx: bool,
        tx_abort: bool,
    },
    /// Core:bus ratio.
    Cbr {
        ratio: u8,
    },
    /// Low 56 bits of the time-stamp counter.
    Tsc {
        tsc: u64,
    },
    /// Low 8 bits of the crystal clock (CTC) counter.
    Mtc {
        ctc: u8,
    },
    /// Cycle count since the last CYC.
    Cyc {
        cycles: u64,
    },
    /// TSC/MTC alignment: CTC\[15:0\] and the 9-bit fast counter.
    Tma {
        ctc: u16,
        fast_counter: u16,
    },
    /// Internal buffer overflow: packets were lost.
    Ovf,
    TraceStop,
}

impl PtPacket {
    /// Timing and padding packets that do not affect control flow.
    pub fn is_timing(&self) -> bool {
        matches!(
            self,
            Self::Pad
                | Self::Cbr { .. }
                | Self::Tsc { .. }
                | Self::Mtc { .. }
                | Self::Cyc { .. }
                | Self::Tma { .. }
        )
    }
}

/// A packet and the byte offset of its first byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PtPacketAt {
    pub offset: usize,
    pub len: usize,
    pub packet: PtPacket,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PtError {
    /// The packet at `offset` needs `needed` bytes; only `available` remain.
    Truncated {
        offset: usize,
        needed: usize,
        available: usize,
    },
    /// The first packet (after padding) is not a PSB.
    NotSynchronized { offset: usize },
    /// No PSB anywhere in the buffer.
    NoPsb,
    /// A header byte that is reserved or not a supported packet.
    UnknownPacket { offset: usize, byte: u8 },
    /// `02 xx` with an unsupported extended opcode.
    UnknownExtended { offset: usize, opcode: u8 },
    /// A PSB whose sixteen bytes are not `02 82` repeated.
    MalformedPsb { offset: usize },
    /// An IP packet with a reserved IPBytes value (`101` or `111`).
    ReservedIpBytes { offset: usize, ip_bytes: u8 },
    /// A long TNT whose payload has no stop bit.
    EmptyTnt { offset: usize },
    /// A MODE packet with a reserved leaf.
    ReservedMode { offset: usize, leaf: u8 },
    /// A CYC packet whose count does not fit in 64 bits.
    CycOverflow { offset: usize },
    /// A non-zero reserved field.
    ReservedBits { offset: usize },
}

impl fmt::Display for PtError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "intel pt: {self:?}")
    }
}
impl std::error::Error for PtError {}

/// Streaming packet decoder. Iteration stops after the first error.
#[derive(Debug, Clone)]
pub struct PtDecoder<'a> {
    bytes: &'a [u8],
    pos: usize,
    last_ip: u64,
    synced: bool,
    failed: bool,
}

impl<'a> PtDecoder<'a> {
    /// Decode from offset 0; the first non-PAD packet must be a PSB.
    pub fn new(bytes: &'a [u8]) -> Self {
        Self {
            bytes,
            pos: 0,
            last_ip: 0,
            synced: false,
            failed: false,
        }
    }

    /// Start at the first PSB in `bytes`.
    pub fn sync(bytes: &'a [u8]) -> Result<Self, PtError> {
        let at = bytes
            .windows(PSB_BYTES.len())
            .position(|w| w == PSB_BYTES)
            .ok_or(PtError::NoPsb)?;
        Ok(Self {
            bytes,
            pos: at,
            last_ip: 0,
            synced: false,
            failed: false,
        })
    }

    /// Byte offset of the next packet.
    pub fn offset(&self) -> usize {
        self.pos
    }

    /// The last IP used for IP compression.
    pub fn last_ip(&self) -> u64 {
        self.last_ip
    }

    fn need(&self, offset: usize, needed: usize) -> Result<&'a [u8], PtError> {
        let available = self.bytes.len() - offset;
        if available < needed {
            return Err(PtError::Truncated {
                offset,
                needed,
                available,
            });
        }
        Ok(&self.bytes[offset..offset + needed])
    }

    fn le(bytes: &[u8]) -> u64 {
        bytes
            .iter()
            .rev()
            .fold(0u64, |acc, b| (acc << u8::BITS) | u64::from(*b))
    }

    fn decode_one(&mut self) -> Result<PtPacketAt, PtError> {
        let offset = self.pos;
        let b0 = self.bytes[offset];
        let (packet, len) = match b0 {
            PT_PAD => (PtPacket::Pad, 1),
            PT_EXT => self.decode_extended(offset)?,
            b if b & SHORT_TNT_MASK == 0 => {
                // Short TNT: payload bits [7:1], stop bit is the highest set
                // bit; `b != 0x02` and `b != 0` leave at least one TNT bit.
                let payload = b >> 1;
                let stop = (u8::BITS - 1) as u8 - payload.leading_zeros() as u8; // bit index in payload
                if stop == 0 {
                    return Err(PtError::UnknownPacket { offset, byte: b });
                }
                let tnt = Tnt {
                    bits: u64::from(payload) & ((1u64 << stop) - 1),
                    count: stop,
                };
                (PtPacket::Tnt { tnt, long: false }, 1)
            }
            b if b & CYC_MASK == CYC_MASK => self.decode_cyc(offset)?,
            PT_TSC => {
                let p = self.need(offset, TSC_LEN)?;
                (
                    PtPacket::Tsc {
                        tsc: Self::le(&p[HEADER_LEN..TSC_LEN]),
                    },
                    TSC_LEN,
                )
            }
            PT_MTC => {
                let p = self.need(offset, MTC_LEN)?;
                (PtPacket::Mtc { ctc: p[HEADER_LEN] }, MTC_LEN)
            }
            PT_MODE => {
                let p = self.need(offset, MODE_LEN)?;
                let mode = p[HEADER_LEN];
                let leaf = mode >> MODE_LEAF_SHIFT;
                let packet = match leaf {
                    MODE_LEAF_EXEC => {
                        if mode & MODE_RESERVED != 0 {
                            return Err(PtError::ReservedBits { offset });
                        }
                        PtPacket::ModeExec {
                            cs_l: mode & MODE_CS_L == MODE_CS_L,
                            cs_d: mode & MODE_CS_D == MODE_CS_D,
                        }
                    }
                    MODE_LEAF_TSX => {
                        if mode & MODE_RESERVED != 0 {
                            return Err(PtError::ReservedBits { offset });
                        }
                        PtPacket::ModeTsx {
                            in_tx: mode & MODE_IN_TX == MODE_IN_TX,
                            tx_abort: mode & MODE_TX_ABORT == MODE_TX_ABORT,
                        }
                    }
                    leaf => return Err(PtError::ReservedMode { offset, leaf }),
                };
                (packet, MODE_LEN)
            }
            b => {
                let kind = match b & IP_OPCODE_MASK {
                    PT_TIP => IpPacketKind::Tip,
                    PT_TIP_PGE => IpPacketKind::TipPge,
                    PT_TIP_PGD => IpPacketKind::TipPgd,
                    PT_FUP => IpPacketKind::Fup,
                    _ => return Err(PtError::UnknownPacket { offset, byte: b }),
                };
                let ip_bytes = b >> IP_BYTES_SHIFT;
                let compression = IpCompression::from_ip_bytes(ip_bytes)
                    .ok_or(PtError::ReservedIpBytes { offset, ip_bytes })?;
                let n = compression.payload_len();
                let p = self.need(offset, HEADER_LEN + n)?;
                let ip = compression.apply(Self::le(&p[HEADER_LEN..]), self.last_ip);
                if let Some(ip) = ip {
                    self.last_ip = ip;
                }
                (
                    PtPacket::Ip {
                        kind,
                        compression,
                        ip,
                    },
                    HEADER_LEN + n,
                )
            }
        };
        Ok(PtPacketAt {
            offset,
            len,
            packet,
        })
    }

    fn decode_extended(&mut self, offset: usize) -> Result<(PtPacket, usize), PtError> {
        let p = self.need(offset, EXT_LEN)?;
        Ok(match p[EXT_OPCODE_BYTE] {
            EXT_PSB => {
                let p = self.need(offset, PSB_BYTES.len())?;
                if p != PSB_BYTES {
                    return Err(PtError::MalformedPsb { offset });
                }
                self.last_ip = 0;
                (PtPacket::Psb, PSB_BYTES.len())
            }
            EXT_PSBEND => (PtPacket::PsbEnd, EXT_LEN),
            EXT_OVF => (PtPacket::Ovf, EXT_LEN),
            EXT_TRACE_STOP => (PtPacket::TraceStop, EXT_LEN),
            EXT_LONG_TNT => {
                let p = self.need(offset, LONG_TNT_LEN)?;
                let payload = Self::le(&p[EXT_LEN..LONG_TNT_LEN]);
                if payload == 0 {
                    return Err(PtError::EmptyTnt { offset });
                }
                let stop = (u64::BITS - 1) as u8 - payload.leading_zeros() as u8;
                if stop == 0 {
                    return Err(PtError::EmptyTnt { offset });
                }
                let tnt = Tnt {
                    bits: payload & ((1u64 << stop) - 1),
                    count: stop,
                };
                (PtPacket::Tnt { tnt, long: true }, LONG_TNT_LEN)
            }
            EXT_PIP => {
                let p = self.need(offset, PIP_LEN)?;
                let payload = Self::le(&p[EXT_LEN..PIP_LEN]);
                (
                    PtPacket::Pip {
                        cr3: (payload & !PIP_NR) << PIP_CR3_SHIFT,
                        non_root: payload & PIP_NR == PIP_NR,
                    },
                    PIP_LEN,
                )
            }
            EXT_CBR => {
                let p = self.need(offset, CBR_LEN)?;
                if p[CBR_RESERVED] != 0 {
                    return Err(PtError::ReservedBits { offset });
                }
                (
                    PtPacket::Cbr {
                        ratio: p[CBR_RATIO],
                    },
                    CBR_LEN,
                )
            }
            EXT_TMA => {
                let p = self.need(offset, TMA_LEN)?;
                if p[TMA_RESERVED] != 0 || p[TMA_FC_HI] & !TMA_FC_BIT8 != 0 {
                    return Err(PtError::ReservedBits { offset });
                }
                (
                    PtPacket::Tma {
                        ctc: u16::from_le_bytes([p[TMA_CTC_LO], p[TMA_CTC_HI]]),
                        fast_counter: u16::from(p[TMA_FC_LO])
                            | (u16::from(p[TMA_FC_HI] & TMA_FC_BIT8) << u8::BITS),
                    },
                    TMA_LEN,
                )
            }
            opcode => return Err(PtError::UnknownExtended { offset, opcode }),
        })
    }

    fn decode_cyc(&self, offset: usize) -> Result<(PtPacket, usize), PtError> {
        let b0 = self.bytes[offset];
        let mut cycles = u64::from(b0 >> CYC_HEADER_SHIFT);
        let mut shift = CYC_HEADER_BITS;
        let mut len = 1usize;
        let mut more = b0 & CYC_EXP != 0;
        while more {
            let p = self.need(offset, len + 1)?;
            let b = p[len];
            let chunk = u64::from(b >> 1);
            if shift >= u64::BITS
                || (shift > u64::BITS - CYC_CHUNK_BITS && chunk >> (u64::BITS - shift) != 0)
            {
                return Err(PtError::CycOverflow { offset });
            }
            cycles |= chunk << shift;
            shift += CYC_CHUNK_BITS;
            len += 1;
            more = b & CYC_MORE == CYC_MORE;
        }
        Ok((PtPacket::Cyc { cycles }, len))
    }
}

impl Iterator for PtDecoder<'_> {
    type Item = Result<PtPacketAt, PtError>;

    fn next(&mut self) -> Option<Self::Item> {
        if self.failed || self.pos >= self.bytes.len() {
            return None;
        }
        let result = self.decode_one();
        match &result {
            Ok(p) => {
                if !self.synced {
                    match p.packet {
                        PtPacket::Pad => {}
                        PtPacket::Psb => self.synced = true,
                        _ => {
                            self.failed = true;
                            return Some(Err(PtError::NotSynchronized { offset: p.offset }));
                        }
                    }
                }
                self.pos += p.len;
            }
            Err(_) => self.failed = true,
        }
        Some(result)
    }
}

/// Decode a whole buffer that starts at a PSB.
pub fn decode_packets(bytes: &[u8]) -> Result<Vec<PtPacketAt>, PtError> {
    #[cfg(vesper_port)]
    {
        crate::trace::decode_packets(bytes, false)
    }
    #[cfg(not(vesper_port))]
    PtDecoder::new(bytes).collect()
}
