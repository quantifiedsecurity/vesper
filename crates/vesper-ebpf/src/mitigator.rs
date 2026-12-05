//! The §27.3 XDP SYN-flood mitigator, assembled with [`Asm`].
//!
//! Behaviour, matching `mitigate_syn_flood` in the design:
//!
//! 1. Packets shorter than the 54-byte [`EthIpv4TcpWire`] prefix pass
//!    (the canonical `data + 54 <= data_end` guard).
//! 2. Non-IPv4 or non-TCP packets pass.
//! 3. The TCP header is located from the IPv4 IHL field, so IPv4 options
//!    cannot hide the flags. An IHL below 5, or a frame too short to hold
//!    the 20-byte TCP header at that offset, passes.
//! 4. Unless the TCP flags (low 6 bits of `data_offset_flags`) have SYN set
//!    and ACK clear, the packet passes.
//! 5. The per-source SYN counter (per-CPU hash keyed by the source address
//!    in network byte order) is incremented; a source not yet in the map
//!    is inserted with count 1.
//! 6. While the count is at most the threshold, the packet passes.
//! 7. Above the threshold the packet is dropped. A [`SynDropAlertWire`]
//!    event is written to the ring buffer when a record can be reserved;
//!    when the ring is full the packet is still dropped.
//!
//! Deviations from the design text, recorded in the lane report:
//! * the threshold is a build-time constant baked into the program as a
//!   64-bit immediate rather than a runtime argument (XDP programs take
//!   only the context);
//! * the design's `BpfMaps::percpu_increment_u64` is open-coded as
//!   lookup, in-place add, or insert of 1;
//! * if the counter map is full, a new source cannot be inserted and its
//!   SYNs pass (fail open); counts are never reset by the program (user
//!   space owns the measurement window).
//!
//! The packet/counter prefix is assembled with `Asm`; the ring reservation
//! uses `BpfRingSlot`. Checked builder finalization verifies the whole program.
//!
//! [`EthIpv4TcpWire`]: crate::wire::EthIpv4TcpWire
//! [`SynDropAlertWire`]: crate::wire::SynDropAlertWire

use crate::BuildError;
#[cfg(any(test, not(vesper_port)))]
use crate::helpers as h;
#[cfg(any(test, not(vesper_port)))]
use crate::insn::{AluOp, Endian, Insn, JmpOp, Reg, Size};
#[cfg(any(test, not(vesper_port)))]
use crate::program::Asm;
use crate::program::{MapDef, MapKind, Program, ProgramType};
#[cfg(any(test, not(vesper_port)))]
use crate::verifier::xdp_md;
use crate::wire::XdpAction;
#[cfg(any(test, not(vesper_port)))]
use crate::wire::{
    ETH_P_IPV4, EthIpv4TcpWire, IPPROTO_TCP, SynDropAlertWire, TCP_FLAG_ACK, TCP_FLAG_SYN,
    WireFrame, eth_ipv4_tcp as o, syn_drop_alert as a,
};
#[cfg(any(test, not(vesper_port)))]
use crate::{BpfBuilder, RingbufWakeup};

/// Offsets inside the TCP header, which starts `14 + IHL * 4` bytes into
/// the frame (IPv4 options shift it).
#[cfg(any(test, not(vesper_port)))]
const TCP_DST_PORT_OFF: usize = o::DST_PORT - o::SRC_PORT;
#[cfg(any(test, not(vesper_port)))]
const TCP_FLAGS_OFF: usize = o::DATA_OFFSET_FLAGS - o::SRC_PORT;
/// A TCP header without options.
#[cfg(any(test, not(vesper_port)))]
const TCP_HDR_MIN: usize = 20;
/// The IPv4 IHL field (low nibble of `ver_ihl`), its smallest valid value
/// and the shift that turns its 32-bit words into bytes.
#[cfg(any(test, not(vesper_port)))]
const IPV4_IHL_MASK: i32 = 0x0f;
#[cfg(any(test, not(vesper_port)))]
const IPV4_IHL_MIN: i32 = 5;
#[cfg(any(test, not(vesper_port)))]
const IPV4_IHL_WORD_SHIFT: i32 = 2;
/// The TCP flags: the low 6 bits of `data_offset_flags`.
#[cfg(any(test, not(vesper_port)))]
const TCP_FLAGS_MASK: i32 = 0x3f;
/// Width of the 16-bit wire fields byte-swapped to host order.
#[cfg(any(test, not(vesper_port)))]
const BE16_BITS: u8 = u16::BITS as u8;
/// Counter map key (the source address) and value (the SYN count) sizes.
const COUNT_KEY_SIZE: u32 = size_of::<u32>() as u32;
const COUNT_VALUE_SIZE: u32 = size_of::<u64>() as u32;
/// Stack slots of the map key and of the value of a new source.
#[cfg(any(test, not(vesper_port)))]
const KEY_SLOT: i16 = -(COUNT_KEY_SIZE as i16);
#[cfg(any(test, not(vesper_port)))]
const VALUE_SLOT: i16 = -16;

/// Index of the per-source counter map in [`Program::maps`].
pub const COUNTS_MAP: usize = 0;
/// Index of the alert ring buffer in [`Program::maps`].
pub const ALERTS_MAP: usize = 1;

/// Build-time parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MitigatorConfig {
    /// SYNs per source allowed before dropping (`pps_threshold`).
    pub pps_threshold: u64,
    /// Capacity of the per-source counter map.
    pub max_sources: u32,
    /// Ring buffer size in bytes (power of two, at least 4096).
    pub ring_bytes: u32,
}

impl Default for MitigatorConfig {
    fn default() -> Self {
        Self {
            pps_threshold: 64,
            max_sources: 65_536,
            ring_bytes: 1 << 16,
        }
    }
}

/// Assemble the mitigator.
pub fn build(cfg: &MitigatorConfig) -> Result<Program, BuildError> {
    #[cfg(vesper_port)]
    {
        const DEFAULT_LICENSE: &str = "Dual MIT/GPL";
        const RELOC_PAIRS: usize = 3;
        const RELOC_STRIDE: usize = 2;
        let counts_def = MapDef::new(
            "syn_counts",
            MapKind::PerCpuHash,
            COUNT_KEY_SIZE,
            COUNT_VALUE_SIZE,
            cfg.max_sources,
        );
        let alerts_def = MapDef::ringbuf("syn_alerts", cfg.ring_bytes);
        let mut relocs = [0u64; RELOC_PAIRS * RELOC_STRIDE];
        let mut err_code = 0u64;
        let insns = crate::port_binding::mitigator_build(
            cfg.pps_threshold,
            cfg.max_sources,
            cfg.ring_bytes,
            &mut relocs,
            &mut err_code,
        );
        if err_code != 0 {
            counts_def
                .validate()
                .map_err(crate::program::AsmError::BadMap)?;
            alerts_def
                .validate()
                .map_err(crate::program::AsmError::BadMap)?;
        }
        let map_relocs = relocs
            .as_chunks::<RELOC_STRIDE>()
            .0
            .iter()
            .map(|&[at, m]| (at as usize, m as usize))
            .collect();
        let prog = Program {
            name: "mitigate_syn_flood".to_owned(),
            prog_type: ProgramType::Xdp,
            insns,
            maps: vec![counts_def, alerts_def],
            map_relocs,
            functions: Vec::new(),
            license: DEFAULT_LICENSE.to_owned(),
            attach: String::new(),
            kfuncs: Vec::new(),
            core_relos: Vec::new(),
            lines: Vec::new(),
        };
        crate::verifier::verify(&prog, &crate::verifier::VerifierPolicy::default())
            .map_err(BuildError::Verify)?;
        Ok(prog)
    }
    #[cfg(not(vesper_port))]
    {
        build_reference(cfg)
    }
}

#[cfg(any(test, not(vesper_port)))]
pub fn build_reference(cfg: &MitigatorConfig) -> Result<Program, BuildError> {
    let mut asm = Asm::new();
    let counts = asm.map(MapDef::new(
        "syn_counts",
        MapKind::PerCpuHash,
        COUNT_KEY_SIZE,
        COUNT_VALUE_SIZE,
        cfg.max_sources,
    ))?;
    let alerts = asm.map(MapDef::ringbuf("syn_alerts", cfg.ring_bytes))?;
    debug_assert_eq!((counts, alerts), (COUNTS_MAP, ALERTS_MAP));

    let pass = asm.label();
    let have_count = asm.label();

    // r2 = data, r3 = data_end
    asm.ldx(Size::W, Reg::R2, Reg::R1, xdp_md::DATA as i16);
    asm.ldx(Size::W, Reg::R3, Reg::R1, xdp_md::DATA_END as i16);
    // if data + 54 > data_end: pass
    asm.mov64(Reg::R4, Reg::R2);
    asm.add64(Reg::R4, EthIpv4TcpWire::SIZE as i32);
    asm.jmp(JmpOp::Gt, Reg::R4, Reg::R3, pass);
    // ether_type (big-endian on the wire)
    asm.ldx(Size::H, Reg::R5, Reg::R2, o::ETHER_TYPE as i16);
    asm.endian(Endian::ToBe, BE16_BITS, Reg::R5);
    asm.jmp(JmpOp::Ne, Reg::R5, ETH_P_IPV4 as i32, pass);
    asm.ldx(Size::B, Reg::R5, Reg::R2, o::PROTO as i16);
    asm.jmp(JmpOp::Ne, Reg::R5, IPPROTO_TCP as i32, pass);
    // r5 = IPv4 header length in bytes (IHL * 4); IHL below 5 is malformed
    asm.ldx(Size::B, Reg::R5, Reg::R2, o::VER_IHL as i16);
    asm.alu64(AluOp::And, Reg::R5, IPV4_IHL_MASK);
    asm.jmp(JmpOp::Lt, Reg::R5, IPV4_IHL_MIN, pass);
    asm.alu64(AluOp::Lsh, Reg::R5, IPV4_IHL_WORD_SHIFT);
    // r4 = start of the TCP header; pass unless all 20 bytes are present
    asm.mov64(Reg::R4, Reg::R2);
    asm.add64(Reg::R4, Reg::R5);
    asm.add64(Reg::R4, o::VER_IHL as i32);
    asm.mov64(Reg::R5, Reg::R4);
    asm.add64(Reg::R5, TCP_HDR_MIN as i32);
    asm.jmp(JmpOp::Gt, Reg::R5, Reg::R3, pass);
    // r7 = flags = data_offset_flags & 0x3f (host order)
    asm.ldx(Size::H, Reg::R7, Reg::R4, TCP_FLAGS_OFF as i16);
    asm.endian(Endian::ToBe, BE16_BITS, Reg::R7);
    asm.alu64(AluOp::And, Reg::R7, TCP_FLAGS_MASK);
    // SYN set and ACK clear, else pass
    asm.mov64(Reg::R5, Reg::R7);
    asm.alu64(AluOp::And, Reg::R5, (TCP_FLAG_SYN | TCP_FLAG_ACK) as i32);
    asm.jmp(JmpOp::Ne, Reg::R5, TCP_FLAG_SYN as i32, pass);
    // r6 = src_ipv4 and r8 = dst_port, kept in wire byte order
    asm.ldx(Size::W, Reg::R6, Reg::R2, o::SRC_IPV4 as i16);
    asm.ldx(Size::H, Reg::R8, Reg::R4, TCP_DST_PORT_OFF as i16);
    // key at fp-4
    asm.stx(Size::W, Reg::R10, KEY_SLOT, Reg::R6);
    // r0 = lookup(&syn_counts, fp-4)
    asm.ld_map(Reg::R1, counts);
    asm.mov64(Reg::R2, Reg::R10);
    asm.add64(Reg::R2, i32::from(KEY_SLOT));
    asm.call(h::MAP_LOOKUP_ELEM);
    let missing = asm.label();
    asm.jmp(JmpOp::Eq, Reg::R0, 0, missing);
    // existing: *r0 += 1; r9 = *r0
    asm.ldx(Size::DW, Reg::R9, Reg::R0, 0);
    asm.add64(Reg::R9, 1);
    asm.stx(Size::DW, Reg::R0, 0, Reg::R9);
    asm.ja(have_count);
    // missing: value 1 at fp-16, update(&syn_counts, fp-4, fp-16, BPF_ANY)
    asm.bind(missing)?;
    asm.mov64(Reg::R9, 1);
    asm.stx(Size::DW, Reg::R10, VALUE_SLOT, Reg::R9);
    asm.ld_map(Reg::R1, counts);
    asm.mov64(Reg::R2, Reg::R10);
    asm.add64(Reg::R2, i32::from(KEY_SLOT));
    asm.mov64(Reg::R3, Reg::R10);
    asm.add64(Reg::R3, i32::from(VALUE_SLOT));
    asm.mov64(Reg::R4, h::BPF_ANY as i32);
    asm.call(h::MAP_UPDATE_ELEM);
    asm.bind(have_count)?;
    // if count <= threshold: pass
    asm.ld_imm64(Reg::R1, cfg.pps_threshold);
    asm.jmp(JmpOp::Le, Reg::R9, Reg::R1, pass);
    let mut builder = BpfBuilder::from_asm(asm);
    let mut slot = builder.reserve_ringbuf(alerts, SynDropAlertWire::SIZE as u32, Reg::R0)?;
    slot.store(Size::W, a::SRC_IPV4 as i16, Reg::R6)?;
    slot.store(Size::H, a::DST_PORT as i16, Reg::R8)?;
    slot.emit(Insn::Endian {
        kind: Endian::ToBe,
        bits: BE16_BITS,
        dst: Reg::R7,
    });
    slot.store(Size::H, a::TCP_FLAGS as i16, Reg::R7)?;
    // observed_pps is little-endian on the wire (the BPF target is LE)
    slot.store(Size::DW, a::OBSERVED_PPS as i16, Reg::R9)?;
    slot.submit(RingbufWakeup::Adaptive);
    builder.emit(Insn::Alu {
        wide: true,
        op: AluOp::Mov,
        dst: Reg::R0,
        src: (XdpAction::Drop as i32).into(),
    });
    builder.emit(Insn::Exit);
    builder.bind(pass)?;
    builder.emit(Insn::Alu {
        wide: true,
        op: AluOp::Mov,
        dst: Reg::R0,
        src: (XdpAction::Pass as i32).into(),
    });
    builder.emit(Insn::Exit);
    builder.finish("mitigate_syn_flood", ProgramType::Xdp)
}

/// Reference model of the program over a packet and the counter of its
/// source *before* the packet, returning the action, the new counter value
/// (if the packet is counted) and whether an alert is due. Used by the
/// fixture tests; the Lean model in `lean/EbpfFirewall.lean` states the
/// same decision. It runs the Vesper port (`vesper/src/mitigator.ves`,
/// #2230); the Rust model is in the seed copy
/// (`seed/src/engine/mitigator.rs`).
pub fn reference_decision(
    packet: &[u8],
    prior_count: Option<u64>,
    threshold: u64,
) -> (XdpAction, Option<u64>) {
    let d = crate::port::ffi::mitigator_reference_decision(packet, prior_count, threshold);
    let action = XdpAction::from_u64(d.action).expect("the model answers pass or drop");
    (action, d.counted.then_some(d.count))
}

#[cfg(test)]
mod mitigator_build_differential {
    use super::*;

    #[test]
    fn vesper_mitigator_build_matches_reference() {
        for cfg in [
            MitigatorConfig::default(),
            MitigatorConfig {
                pps_threshold: 0,
                max_sources: 1,
                ring_bytes: 4096,
            },
            MitigatorConfig {
                pps_threshold: 0x0123_4567_89ab_cdef,
                max_sources: 1024,
                ring_bytes: 8192,
            },
            MitigatorConfig {
                pps_threshold: 10,
                max_sources: 0,
                ring_bytes: 4096,
            },
            MitigatorConfig {
                pps_threshold: 10,
                max_sources: 10,
                ring_bytes: 100,
            },
        ] {
            assert_eq!(build(&cfg).ok(), build_reference(&cfg).ok(), "cfg={cfg:?}");
        }
    }

    #[test]
    #[ignore]
    fn abba_mitigator_build() {
        const WARMUP: usize = 50;
        const ITERS: usize = 500;
        const EPOCHS: usize = 7;
        let cfg = MitigatorConfig::default();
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
            let _ = std::hint::black_box(build(&cfg));
        };
        let rust = || {
            let _ = std::hint::black_box(build_reference(&cfg));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "mitigator::build port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
