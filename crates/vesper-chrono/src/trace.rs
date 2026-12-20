//! Batch decoders and optional control flow reconstruction backed by Vesper.
//! A resynchronizing decode starts at the first PSB (PT) or A-Sync (ETE)
//! and retains offsets into the input.
//! These adapters only translate the generated ABI into Chrono's public types.

use crate::ete::{EteContext, EteElement, EteElementAt, EteError, InstructionSet};
use crate::ete_flow::{A64Flow, EteFlowError};
use crate::ipt::{IpCompression, IpPacketKind, PtError, PtPacket, PtPacketAt, Tnt};
use crate::ipt_flow::{Branch, BranchKind, CodeImage, FlowError, FlowLimits, FlowTrace};
use crate::port::vesper::{
    FlowSummary, chrono_classify_a64, chrono_decode_ete, chrono_decode_pt, chrono_reconstruct_ete,
    chrono_reconstruct_pt, vesper__chrono__ete__EteContext as Context,
    vesper__chrono__ete__EteElement as Element, vesper__chrono__ete__EteElementAt as ElementAt,
    vesper__chrono__ete__EteError as EteFault, vesper__chrono__ete__InstructionSet as Isa,
    vesper__chrono__ete_1flow__A64Flow as A64, vesper__chrono__ete_1flow__Branch as Transfer,
    vesper__chrono__ete_1flow__BranchKind as BranchTag,
    vesper__chrono__ete_1flow__EteFlowError as EteFlowFault,
    vesper__chrono__ipt__IpCompression as Compression, vesper__chrono__ipt__IpPacketKind as Kind,
    vesper__chrono__ipt__PtError as PtFault, vesper__chrono__ipt__PtPacket as Packet,
    vesper__chrono__ipt__PtPacketAt as PacketAt, vesper__chrono__ipt__Tnt as EncodedTnt,
    vesper__chrono__ipt_1flow__PtFlowError as PtFlowFault,
};

/// Width advertised by TRCIDR2.VMIDSIZE for a source recording VMIDs.
pub use crate::port::vesper::vesper__chrono__ete__VmidWidth as VmidWidth;

/// Decode Intel PT packets with the Vesper decoder.
pub fn decode_packets(bytes: &[u8], resync: bool) -> Result<Vec<PtPacketAt>, PtError> {
    let mut decoded = Vec::new();
    if let Some(error) = chrono_decode_pt(bytes, resync, &mut decoded) {
        return Err(match error {
            PtFault::PtTruncated {
                offset,
                needed,
                available,
            } => PtError::Truncated {
                offset: offset as usize,
                needed: needed as usize,
                available: available as usize,
            },
            PtFault::PtNotSynchronized { offset } => PtError::NotSynchronized {
                offset: offset as usize,
            },
            PtFault::NoPsb => PtError::NoPsb,
            PtFault::UnknownPacket { offset, byte } => PtError::UnknownPacket {
                offset: offset as usize,
                byte,
            },
            PtFault::UnknownExtended { offset, opcode } => PtError::UnknownExtended {
                offset: offset as usize,
                opcode,
            },
            PtFault::MalformedPsb { offset } => PtError::MalformedPsb {
                offset: offset as usize,
            },
            PtFault::ReservedIpBytes { offset, ip_bytes } => PtError::ReservedIpBytes {
                offset: offset as usize,
                ip_bytes,
            },
            PtFault::EmptyTnt { offset } => PtError::EmptyTnt {
                offset: offset as usize,
            },
            PtFault::ReservedMode { offset, leaf } => PtError::ReservedMode {
                offset: offset as usize,
                leaf,
            },
            PtFault::CycOverflow { offset } => PtError::CycOverflow {
                offset: offset as usize,
            },
            PtFault::ReservedBits { offset } => PtError::ReservedBits {
                offset: offset as usize,
            },
        });
    }
    Ok(decoded
        .into_iter()
        .map(|item| PtPacketAt {
            offset: item.offset as usize,
            len: item.len as usize,
            packet: match item.packet {
                Packet::Pad => PtPacket::Pad,
                Packet::Psb => PtPacket::Psb,
                Packet::PsbEnd => PtPacket::PsbEnd,
                Packet::Tnt { tnt, long } => PtPacket::Tnt {
                    tnt: Tnt {
                        bits: tnt.bits,
                        count: tnt.count,
                    },
                    long,
                },
                Packet::Ip {
                    kind,
                    compression,
                    ip,
                } => PtPacket::Ip {
                    kind: match kind {
                        Kind::Tip => IpPacketKind::Tip,
                        Kind::TipPge => IpPacketKind::TipPge,
                        Kind::TipPgd => IpPacketKind::TipPgd,
                        Kind::Fup => IpPacketKind::Fup,
                    },
                    compression: match compression {
                        Compression::Suppressed => IpCompression::Suppressed,
                        Compression::Update16 => IpCompression::Update16,
                        Compression::Update32 => IpCompression::Update32,
                        Compression::Sext48 => IpCompression::Sext48,
                        Compression::Update48 => IpCompression::Update48,
                        Compression::Full => IpCompression::Full,
                    },
                    ip,
                },
                Packet::Pip { cr3, non_root } => PtPacket::Pip { cr3, non_root },
                Packet::ModeExec { cs_l, cs_d } => PtPacket::ModeExec { cs_l, cs_d },
                Packet::ModeTsx { in_tx, tx_abort } => PtPacket::ModeTsx { in_tx, tx_abort },
                Packet::Cbr { ratio } => PtPacket::Cbr { ratio },
                Packet::Tsc { tsc } => PtPacket::Tsc { tsc },
                Packet::Mtc { ctc } => PtPacket::Mtc { ctc },
                Packet::Cyc { cycles } => PtPacket::Cyc { cycles },
                Packet::Tma { ctc, fast_counter } => PtPacket::Tma { ctc, fast_counter },
                Packet::Ovf => PtPacket::Ovf,
                Packet::TraceStop => PtPacket::TraceStop,
            },
        })
        .collect())
}

fn isa(value: Isa) -> InstructionSet {
    match value {
        Isa::Is0 => InstructionSet::Is0,
        Isa::Is1 => InstructionSet::Is1,
    }
}

/// Decode Arm CoreSight ETE or ETMv4 elements with the Vesper decoder.
pub fn decode_elements(bytes: &[u8], resync: bool) -> Result<Vec<EteElementAt>, EteError> {
    decode_elements_with_vmid(bytes, resync, VmidWidth::Bits8)
}

/// Decode a source configured to include 8, 16 or 32 VMID bits.
pub fn decode_elements_with_vmid(
    bytes: &[u8],
    resync: bool,
    width: VmidWidth,
) -> Result<Vec<EteElementAt>, EteError> {
    let mut decoded = Vec::new();
    if let Some(error) = chrono_decode_ete(bytes, resync, width, &mut decoded) {
        return Err(match error {
            EteFault::Truncated {
                offset,
                needed,
                available,
            } => EteError::Truncated {
                offset: offset as usize,
                needed: needed as usize,
                available: available as usize,
            },
            EteFault::NotSynchronized { offset } => EteError::NotSynchronized {
                offset: offset as usize,
            },
            EteFault::NoSync => EteError::NoSync,
            EteFault::MalformedExtension { offset } => EteError::MalformedExtension {
                offset: offset as usize,
            },
            EteFault::Unsupported { offset, header } => EteError::Unsupported {
                offset: offset as usize,
                header,
            },
            EteFault::Reserved { offset, header } => EteError::Reserved {
                offset: offset as usize,
                header,
            },
            EteFault::FieldTooLong { offset } => EteError::FieldTooLong {
                offset: offset as usize,
            },
            EteFault::ExceptionWithoutAddress { offset } => EteError::ExceptionWithoutAddress {
                offset: offset as usize,
            },
            EteFault::EmptyAddressHistory { offset } => EteError::EmptyAddressHistory {
                offset: offset as usize,
            },
        });
    }
    Ok(decoded
        .into_iter()
        .map(|item| EteElementAt {
            offset: item.offset as usize,
            element: match item.element {
                Element::Sync => EteElement::Sync,
                Element::TraceInfo {
                    info,
                    key,
                    spec,
                    cyct,
                } => EteElement::TraceInfo {
                    info,
                    key,
                    spec,
                    cyct,
                },
                Element::TraceOn => EteElement::TraceOn,
                Element::Timestamp {
                    timestamp,
                    cycle_count,
                } => EteElement::Timestamp {
                    timestamp,
                    cycle_count,
                },
                Element::Context(context) => EteElement::Context(EteContext {
                    el: context.el,
                    sixty_four: context.sixty_four,
                    non_secure: context.non_secure,
                    vmid: context.vmid,
                    context_id: context.context_id,
                }),
                Element::Address { address, isa: mode } => EteElement::Address {
                    address,
                    isa: isa(mode),
                },
                Element::Atom { executed } => EteElement::Atom { executed },
                Element::Exception {
                    exception_type,
                    preferred_return,
                    isa: mode,
                } => EteElement::Exception {
                    exception_type,
                    preferred_return,
                    isa: isa(mode),
                },
                Element::ExceptionReturn => EteElement::ExceptionReturn,
                Element::Event { mask } => EteElement::Event { mask },
                Element::StreamOverflow => EteElement::Overflow,
                Element::Discard => EteElement::Discard,
            },
        })
        .collect())
}

/// Classify an AArch64 instruction using the Vesper flow decoder.
pub fn classify_a64(pc: u64, insn: u32) -> Option<A64Flow> {
    Some(match chrono_classify_a64(pc, insn)? {
        A64::Sequential => A64Flow::Sequential,
        A64::Direct { target, call } => A64Flow::Direct { target, call },
        A64::Conditional { target } => A64Flow::Conditional { target },
        A64::Indirect { call } => A64Flow::Indirect { call },
        A64::A64Return => A64Flow::Return,
        A64::A64ExceptionReturn => A64Flow::ExceptionReturn,
    })
}

fn encode_isa(value: InstructionSet) -> Isa {
    match value {
        InstructionSet::Is0 => Isa::Is0,
        InstructionSet::Is1 => Isa::Is1,
    }
}

fn encode_element(item: &EteElementAt) -> ElementAt {
    ElementAt {
        offset: item.offset as u64,
        element: match item.element {
            EteElement::Sync => Element::Sync,
            EteElement::TraceInfo {
                info,
                key,
                spec,
                cyct,
            } => Element::TraceInfo {
                info,
                key,
                spec,
                cyct,
            },
            EteElement::TraceOn => Element::TraceOn,
            EteElement::Timestamp {
                timestamp,
                cycle_count,
            } => Element::Timestamp {
                timestamp,
                cycle_count,
            },
            EteElement::Context(context) => Element::Context(Context {
                el: context.el,
                sixty_four: context.sixty_four,
                non_secure: context.non_secure,
                vmid: context.vmid,
                context_id: context.context_id,
            }),
            EteElement::Address { address, isa } => Element::Address {
                address,
                isa: encode_isa(isa),
            },
            EteElement::Atom { executed } => Element::Atom { executed },
            EteElement::Exception {
                exception_type,
                preferred_return,
                isa,
            } => Element::Exception {
                exception_type,
                preferred_return,
                isa: encode_isa(isa),
            },
            EteElement::ExceptionReturn => Element::ExceptionReturn,
            EteElement::Event { mask } => Element::Event { mask },
            EteElement::Overflow => Element::StreamOverflow,
            EteElement::Discard => Element::Discard,
        },
    }
}

fn pack_image(image: &CodeImage<'_>) -> (Vec<u64>, Vec<u8>) {
    let mut layout = Vec::new();
    let mut bytes = Vec::new();
    for segment in image.segments() {
        layout.extend([segment.base, segment.bytes.len() as u64]);
        bytes.extend_from_slice(segment.bytes);
    }
    (layout, bytes)
}

fn decode_flow(summary: FlowSummary, branches: Vec<Transfer>) -> FlowTrace {
    FlowTrace {
        instructions: summary.instructions,
        overflows: summary.overflows as u32,
        stopped_at: summary.stopped_at,
        branches: branches
            .into_iter()
            .map(|item| Branch {
                from: item.from,
                to: item.to,
                kind: match item.kind {
                    BranchTag::Conditional { taken } => BranchKind::Conditional { taken },
                    BranchTag::DirectJump => BranchKind::DirectJump,
                    BranchTag::DirectCall => BranchKind::DirectCall,
                    BranchTag::IndirectJump => BranchKind::IndirectJump,
                    BranchTag::IndirectCall => BranchKind::IndirectCall,
                    BranchTag::Return { compressed } => BranchKind::Return { compressed },
                    BranchTag::Far => BranchKind::Far,
                    BranchTag::Async => BranchKind::Async,
                    BranchTag::Enable => BranchKind::Enable,
                    BranchTag::Disable => BranchKind::Disable,
                },
                tsc_lo: item.tsc_lo,
                tsc_hi: item.tsc_hi,
                packet_index: item.packet_index as usize,
            })
            .collect(),
    }
}

/// Reconstruct the AArch64 control transfers that correspond to an ETM/ETE stream.
pub fn reconstruct_ete(
    elements: &[EteElementAt],
    image: &CodeImage<'_>,
    limits: &FlowLimits,
) -> Result<FlowTrace, EteFlowError> {
    let encoded: Vec<_> = elements.iter().map(encode_element).collect();
    let (layout, bytes) = pack_image(image);
    let mut branches = Vec::new();
    let summary = chrono_reconstruct_ete(
        &encoded,
        &layout,
        &bytes,
        limits.max_instructions,
        limits.max_call_depth as u64,
        &mut branches,
    )
    .map_err(|failure| match failure {
        EteFlowFault::BadSegment { .. } => unreachable!("input image has already been validated"),
        EteFlowFault::NoAddress { element_index } => EteFlowError::NoAddress {
            element_index: element_index as usize,
        },
        EteFlowFault::IpOutsideImage { ip, element_index } => EteFlowError::IpOutsideImage {
            ip,
            element_index: element_index as usize,
        },
        EteFlowFault::UnexpectedNotTaken { ip, element_index } => {
            EteFlowError::UnexpectedNotTaken {
                ip,
                element_index: element_index as usize,
            }
        }
        EteFlowFault::UnsupportedInsn { ip, insn } => EteFlowError::Unsupported { ip, insn },
        EteFlowFault::ExceptionPastBranch {
            ip,
            preferred_return,
            element_index,
        } => EteFlowError::ExceptionPastBranch {
            ip,
            preferred_return,
            element_index: element_index as usize,
        },
        EteFlowFault::NotA64 { element_index } => EteFlowError::NotA64 {
            element_index: element_index as usize,
        },
        EteFlowFault::InstructionBudget { limit } => EteFlowError::InstructionBudget { limit },
    })?;
    Ok(decode_flow(summary, branches))
}

fn encode_packet(item: &PtPacketAt) -> PacketAt {
    PacketAt {
        offset: item.offset as u64,
        len: item.len as u64,
        packet: match item.packet {
            PtPacket::Pad => Packet::Pad,
            PtPacket::Psb => Packet::Psb,
            PtPacket::PsbEnd => Packet::PsbEnd,
            PtPacket::Tnt { tnt, long } => Packet::Tnt {
                tnt: EncodedTnt {
                    bits: tnt.bits,
                    count: tnt.count,
                },
                long,
            },
            PtPacket::Ip {
                kind,
                compression,
                ip,
            } => Packet::Ip {
                kind: match kind {
                    IpPacketKind::Tip => Kind::Tip,
                    IpPacketKind::TipPge => Kind::TipPge,
                    IpPacketKind::TipPgd => Kind::TipPgd,
                    IpPacketKind::Fup => Kind::Fup,
                },
                compression: match compression {
                    IpCompression::Suppressed => Compression::Suppressed,
                    IpCompression::Update16 => Compression::Update16,
                    IpCompression::Update32 => Compression::Update32,
                    IpCompression::Sext48 => Compression::Sext48,
                    IpCompression::Update48 => Compression::Update48,
                    IpCompression::Full => Compression::Full,
                },
                ip,
            },
            PtPacket::Pip { cr3, non_root } => Packet::Pip { cr3, non_root },
            PtPacket::ModeExec { cs_l, cs_d } => Packet::ModeExec { cs_l, cs_d },
            PtPacket::ModeTsx { in_tx, tx_abort } => Packet::ModeTsx { in_tx, tx_abort },
            PtPacket::Cbr { ratio } => Packet::Cbr { ratio },
            PtPacket::Tsc { tsc } => Packet::Tsc { tsc },
            PtPacket::Mtc { ctc } => Packet::Mtc { ctc },
            PtPacket::Cyc { cycles } => Packet::Cyc { cycles },
            PtPacket::Tma { ctc, fast_counter } => Packet::Tma { ctc, fast_counter },
            PtPacket::Ovf => Packet::Ovf,
            PtPacket::TraceStop => Packet::TraceStop,
        },
    }
}

/// Reconstruct x86 transfers from Intel PT packets over a mapped code image.
pub fn reconstruct_pt(
    packets: &[PtPacketAt],
    image: &CodeImage<'_>,
    limits: FlowLimits,
) -> Result<FlowTrace, FlowError> {
    let encoded: Vec<_> = packets.iter().map(encode_packet).collect();
    let (layout, bytes) = pack_image(image);
    let mut branches = Vec::new();
    let summary = chrono_reconstruct_pt(
        &encoded,
        &layout,
        &bytes,
        limits.max_instructions,
        limits.max_call_depth as u64,
        &mut branches,
    )
    .map_err(|failure| match failure {
        PtFlowFault::InvalidSegment { base } => FlowError::BadSegment { base },
        PtFlowFault::OutsideImage { ip, packet_index } => FlowError::IpOutsideImage {
            ip,
            packet_index: packet_index as usize,
        },
        PtFlowFault::BadInstruction { ip } => FlowError::BadInstruction { ip },
        PtFlowFault::ExpectedTnt { ip, found } => FlowError::ExpectedTnt {
            ip,
            found: Some(found as usize),
        },
        PtFlowFault::ExpectedTip { ip, found } => FlowError::ExpectedTip {
            ip,
            found: Some(found as usize),
        },
        PtFlowFault::BadCompressedReturn { ip } => FlowError::BadCompressedReturn { ip },
        PtFlowFault::UnexpectedPacket { packet_index } => FlowError::UnexpectedPacket {
            packet_index: packet_index as usize,
        },
        PtFlowFault::Desynchronized {
            expected,
            found,
            packet_index,
        } => FlowError::Desynchronized {
            expected,
            found,
            packet_index: packet_index as usize,
        },
        PtFlowFault::SuppressedTarget { packet_index } => FlowError::SuppressedTarget {
            packet_index: packet_index as usize,
        },
        PtFlowFault::Transaction => FlowError::Unsupported {
            ip: 0,
            what: "TSX transactions",
        },
        PtFlowFault::TransactionInsn { ip } => FlowError::Unsupported {
            ip,
            what: "xbegin/xabort/xend",
        },
        PtFlowFault::Budget { limit } => FlowError::InstructionBudget { limit },
        PtFlowFault::UnusedTnt { bits } => FlowError::UnusedTnt {
            bits: bits as usize,
        },
    })?;
    Ok(decode_flow(summary, branches))
}
