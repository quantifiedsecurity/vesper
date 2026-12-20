//! The Vesper port against the crate's Rust code for the same modules:
//! differentials on generated inputs, and ABBA timings that print the flip
//! gate's `flip-gate pairs` line (crates/vesper-chrono/flip-gate.json).
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

use crate::formatter::{self, FRAME_LEN, FSYNC, FormatterLimits, FormatterMode};
use crate::{checkpoint, ete, ete_flow, ipt, ipt_flow, trace, x86};

/// xorshift64*, so every run sees the same inputs.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

/// A source ID for an ID-change byte: mostly trace sources, sometimes the
/// null, flush and trigger IDs, rarely a reserved one.
fn source_id(r: &mut Rng) -> u8 {
    match r.below(32) {
        0 => 0,
        1 => 0x7B,
        2 => 0x7D,
        3 => 0x70 + r.below(16) as u8,
        _ => 1 + r.below(0x6F) as u8,
    }
}

/// One formatter frame: flag-carrying bytes are ID changes a quarter of the
/// time, and the auxiliary byte is random (so a change at byte 14 with its
/// bit set, BadAuxBit, happens too).
fn frame(r: &mut Rng, out: &mut Vec<u8>) {
    for k in 0..15 {
        let b = if k % 2 == 0 && r.below(4) == 0 {
            (source_id(r) << 1) | 1
        } else if k % 2 == 0 {
            (r.next() as u8) & 0xFE
        } else {
            r.next() as u8
        };
        out.push(b);
    }
    let aux = r.next() as u8;
    out.push(if r.below(8) == 0 { aux } else { aux & 0x7F });
}

/// A capture of `frames` frames, with full-frame syncs between some of them
/// in TPIU mode, and sometimes a truncated or extended tail.
fn capture(r: &mut Rng, mode: FormatterMode, frames: usize) -> Vec<u8> {
    let mut out = Vec::new();
    if mode == FormatterMode::FrameSync {
        for _ in 0..r.below(3) {
            out.push(r.next() as u8);
        }
        if r.below(32) != 0 {
            out.extend_from_slice(&FSYNC);
        }
    }
    for _ in 0..frames {
        if mode == FormatterMode::FrameSync && r.below(6) == 0 {
            out.extend_from_slice(&FSYNC);
        }
        frame(r, &mut out);
    }
    match r.below(8) {
        0 => {
            let cut = r.below(FRAME_LEN as u64) as usize;
            out.truncate(out.len().saturating_sub(cut));
        }
        1 => out.extend_from_slice(&FSYNC[..1 + r.below(4) as usize]),
        _ => {}
    }
    out
}

/// OpenCSD decoder/tests/snapshots at 212cb7a24992c09c591425bfb78fb09de628ede4.
/// Compare complete streams, source counters and exact partial-frame and
/// output-budget errors. Require all three inputs even on non-Arm hosts.
#[test]
#[ignore = "point VESPER_OPENCSD_SNAPSHOTS at the pinned OpenCSD snapshot directory"]
fn replay_recorded_coresight_frames() {
    const A57: &str = "a57_single_step/CSTMC_TRACE_FIFO.bin";
    const SNAPSHOTS: [(&str, &str, usize); 3] = [
        (
            "Snowball/cstrace.bin",
            "329daf604063c5063d40679bea124d4c9df0a8ba9fc8002d4ea2054b99896fdf",
            2,
        ),
        (
            "TC2/cstrace.bin",
            "1746d07363e5df30c6671fbb7bb52406e060f77cdd60e77fdfbc3ecbb0353ac6",
            4,
        ),
        (
            A57,
            "b1a9d22c6e8b05add149476864bf7ebf8fb1f2ae660d8c04c0d0bc27809be06f",
            1,
        ),
    ];
    let root = std::path::PathBuf::from(std::env::var_os("VESPER_OPENCSD_SNAPSHOTS").unwrap());
    let mode = FormatterMode::Frames;
    for (name, expected, sources) in SNAPSHOTS {
        let input = std::fs::read(root.join(name)).unwrap();
        assert_eq!(blake3::hash(&input).to_hex().as_str(), expected, "{name}");
        let limits = FormatterLimits::default();
        let reference = formatter::deformat_reference(&input, mode, &limits).unwrap();
        assert_eq!(reference.frames * FRAME_LEN, input.len(), "{name}");
        assert_eq!(reference.streams.len(), sources, "{name}");
        assert_eq!(
            formatter::deformat(&input, mode, &limits).unwrap(),
            reference,
            "{name}"
        );
        for (id, stream) in &reference.streams {
            let decoded = ete::EteDecoder::sync(stream).and_then(Iterator::collect);
            assert_eq!(
                trace::decode_elements(stream, true),
                decoded,
                "{name} source {id}"
            );
            if name == A57 {
                // OpenCSD a57_single_step/device2.ini records ETM4.1,
                // TRCIDR2=0x20001088 (32-bit VMID), trace source 0x10.
                assert_eq!(*id, 0x10);
                let elements =
                    trace::decode_elements_with_vmid(stream, true, trace::VmidWidth::Bits32)
                        .unwrap();
                let context = ete::EteElement::Context(ete::EteContext {
                    el: 2,
                    sixty_four: true,
                    non_secure: true,
                    vmid: Some(0),
                    context_id: Some(0),
                });
                let expected = [
                    (0, ete::EteElement::Sync),
                    (
                        12,
                        ete::EteElement::TraceInfo {
                            info: 0,
                            key: 0,
                            spec: 0,
                            cyct: 0,
                        },
                    ),
                    (14, ete::EteElement::TraceOn),
                    (15, context),
                    (
                        25,
                        ete::EteElement::Address {
                            address: 0xfffe_b448,
                            isa: ete::InstructionSet::Is0,
                        },
                    ),
                    (
                        34,
                        ete::EteElement::Exception {
                            exception_type: 1,
                            preferred_return: 0xfffe_b44c,
                            isa: ete::InstructionSet::Is0,
                        },
                    ),
                    (45, context),
                    (
                        55,
                        ete::EteElement::Timestamp {
                            timestamp: 49_369_280,
                            cycle_count: None,
                        },
                    ),
                ];
                assert_eq!(
                    elements,
                    expected.map(|(offset, element)| ete::EteElementAt { offset, element })
                );
                // The only executed instruction, from the first word of
                // a57_single_step/mem_Cortex-A57_0.bin at the device1.ini base.
                const START: u64 = 0xfffe_b448;
                const WORD: u32 = 0xf940_07e0;
                let code = WORD.to_le_bytes();
                let image = ipt_flow::CodeImage::single(START, &code);
                let limits = ipt_flow::FlowLimits::default();
                let flow = trace::reconstruct_ete(&elements, &image, &limits).unwrap();
                assert_eq!(
                    flow,
                    ete_flow::reconstruct(&elements, &image, &limits).unwrap()
                );
                assert_eq!(flow.instructions, 1);
                assert_eq!(flow.stopped_at, Some(0xfffe_b44c));
            }
        }
        let bytes = reference.streams.values().map(Vec::len).sum::<usize>();
        let short = FormatterLimits {
            max_output: bytes - 1,
        };
        for trim in 0..FRAME_LEN {
            let truncated = &input[..input.len() - trim];
            let bound = if trim == 0 { &short } else { &limits };
            let error = formatter::deformat_reference(truncated, mode, bound).unwrap_err();
            assert_eq!(
                formatter::deformat(truncated, mode, bound),
                Err(error),
                "{name}, trim {trim}"
            );
        }
    }
}

#[test]
fn deformat_matches_the_rust_deformatter() {
    const FORMATTER_CASES: usize = 20_000;
    let mut r = Rng(0xC0DE_5167);
    let mut ok = 0;
    for case in 0..FORMATTER_CASES {
        let mode = if case % 2 == 0 {
            FormatterMode::Frames
        } else {
            FormatterMode::FrameSync
        };
        let frames = r.below(12) as usize;
        let mut bytes = capture(&mut r, mode, frames);
        if r.below(4) == 0 && !bytes.is_empty() {
            let at = r.below(bytes.len() as u64) as usize;
            bytes[at] ^= 1 << r.below(8);
        }
        let limits = FormatterLimits {
            max_output: if r.below(4) == 0 {
                r.below(64) as usize
            } else {
                FormatterLimits::default().max_output
            },
        };
        let port = formatter::deformat(&bytes, mode, &limits);
        let rust = formatter::deformat_reference(&bytes, mode, &limits);
        assert_eq!(port, rust, "case {case}: {bytes:02x?} {mode:?} {limits:?}");
        ok += usize::from(rust.is_ok());
    }
    // Both outcomes are well covered.
    assert!(
        (4_000..16_000).contains(&ok),
        "{ok} of {FORMATTER_CASES} decoded"
    );
    println!("flip-gate differential differences=0 cases={FORMATTER_CASES}");
}

struct Arm<F: FnMut() -> u64>(F);

impl<F: FnMut() -> u64> BenchCase for Arm<F> {
    type Input = ();
    type Output = u64;
    type Error = ();
    fn setup(&mut self, _: Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<u64, ()> {
        Ok((self.0)())
    }
}

pub(crate) fn report(
    name: &str,
    run: RunConfig,
    rust: impl FnMut() -> u64,
    port: impl FnMut() -> u64,
) {
    let report = run_abba(run, &mut Arm(rust), &mut Arm(port)).expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs {name} {}", line.join(" "));
    let analysis = analyze_pairs(pairs, 5_000).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "{name}: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}

/// A 64 KiB ETR buffer of two interleaved sources with some padding: an ID
/// change on one flag-carrying byte in 32 (a source switch every four
/// frames or so).
fn etr_buffer() -> Vec<u8> {
    let mut r = Rng(0xE7B);
    let mut out = Vec::new();
    while out.len() < 64 * 1024 {
        for k in 0..15 {
            let b = if k % 2 == 0 && r.below(32) == 0 {
                (([0x10u8, 0x11, 0x00][r.below(3) as usize]) << 1) | 1
            } else if k % 2 == 0 {
                (r.next() as u8) & 0xFE
            } else {
                r.next() as u8
            };
            out.push(b);
        }
        out.push((r.next() as u8) & 0x7F);
    }
    out
}

fn deformat_run(bytes: &[u8], port: bool) -> u64 {
    let limits = FormatterLimits::default();
    let d = if port {
        formatter::deformat(bytes, FormatterMode::Frames, &limits)
    } else {
        formatter::deformat_reference(bytes, FormatterMode::Frames, &limits)
    }
    .unwrap();
    d.frames as u64 + d.stream(0x10).len() as u64
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_formatter() {
    let bytes = etr_buffer();
    assert_eq!(deformat_run(&bytes, false), deformat_run(&bytes, true));
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 8,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    report(
        "formatter",
        run,
        || deformat_run(black_box(&bytes), false),
        || deformat_run(black_box(&bytes), true),
    );
}

#[test]
fn a64_classes_and_disjoint_segments_match_rust() {
    const ALIGN_MASK: u64 = 3;
    const LOW_BITS: u32 = 16;
    let mut rng = Rng(0x64_a64);
    for high in 0..=u16::MAX {
        let pc = rng.next() & !ALIGN_MASK;
        let word = (u32::from(high) << LOW_BITS) | u32::from(rng.next() as u16);
        assert_eq!(
            trace::classify_a64(pc, word),
            ete_flow::classify(pc, word),
            "{pc:#x}: {word:#x}"
        );
    }

    const BASE: u64 = 0x2000;
    const ADDRESS: ete::EteElementAt = ete::EteElementAt {
        offset: 0,
        element: ete::EteElement::Address {
            address: BASE,
            isa: ete::InstructionSet::Is0,
        },
    };
    const NOP: u32 = 0xd503_201f;
    const CONDITIONAL: u32 = 0x5400_0040;
    const DIRECT: u32 = 0x1400_0001;
    const CALL: u32 = 0x9400_0001;
    const RET: u32 = 0xd65f_03c0;
    const UNSUPPORTED: u32 = 0xd6bf_03e0;
    let limits = ipt_flow::FlowLimits::default();
    for word in [CONDITIONAL, DIRECT, CALL, RET, UNSUPPORTED] {
        let code = [NOP.to_le_bytes(), word.to_le_bytes()].concat();
        for split in 1..code.len() {
            for gap in [0, 1] {
                let mut image = ipt_flow::CodeImage::new();
                image.add(BASE, &code[..split]).unwrap();
                image
                    .add(BASE + split as u64 + gap, &code[split..])
                    .unwrap();
                for executed in [false, true] {
                    let stream = [
                        ADDRESS,
                        ete::EteElementAt {
                            offset: 1,
                            element: ete::EteElement::Atom { executed },
                        },
                    ];
                    assert_eq!(
                        trace::reconstruct_ete(&stream, &image, &limits),
                        ete_flow::reconstruct(&stream, &image, &limits),
                        "word {word:#x}, split {split}, gap {gap}, executed {executed}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_ete_flow() {
    const BASE: u64 = 0x4000;
    const BRANCH_TO_SELF: u32 = 0x1400_0000;
    const ATOMS: usize = 256;
    let code = BRANCH_TO_SELF.to_le_bytes();
    let image = ipt_flow::CodeImage::single(BASE, &code);
    let limits = ipt_flow::FlowLimits::default();
    let mut stream = vec![ete::EteElementAt {
        offset: 0,
        element: ete::EteElement::Address {
            address: BASE,
            isa: ete::InstructionSet::Is0,
        },
    }];
    stream.extend((1..=ATOMS).map(|offset| ete::EteElementAt {
        offset,
        element: ete::EteElement::Atom { executed: true },
    }));
    let reference = ete_flow::reconstruct(&stream, &image, &limits).unwrap();
    assert_eq!(reference.instructions, ATOMS as u64);
    assert_eq!(
        trace::reconstruct_ete(&stream, &image, &limits).unwrap(),
        reference
    );
    report(
        "ete_flow",
        batch_benchmark(),
        || {
            ete_flow::reconstruct(black_box(&stream), &image, &limits)
                .unwrap()
                .instructions
        },
        || {
            trace::reconstruct_ete(black_box(&stream), &image, &limits)
                .unwrap()
                .instructions
        },
    );
}

#[test]
#[ignore = "release ABBA timing"]
fn abba_reverse_watch() {
    use crate::timeline::{ChronoTimelineIndex, InOutWriteEvent, vesper};
    const WRITES: u32 = 50_000;
    const PLACES: u64 = 256;
    const QUERIES: usize = 1_024;
    let mut rust = ChronoTimelineIndex::new();
    let mut port = vesper::new_index();
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    for span_id in 1..=WRITES {
        let lamport_seq = u64::from(span_id);
        let place_hash = rng.below(PLACES);
        rust.record_inout_write(InOutWriteEvent {
            lamport_seq,
            place_hash,
            fiber_id: 1,
            span_id,
        })
        .unwrap();
        let event = vesper::InOutWriteEvent {
            lamport_seq,
            place_hash,
            fiber_id: 1,
            span_id,
        };
        assert_eq!(vesper::record_inout_write(&mut port, event), 0);
    }
    let queries: Vec<_> = (0..QUERIES)
        .map(|_| (rng.below(PLACES), rng.below(u64::from(WRITES)) + 1))
        .collect();
    let baseline = || {
        black_box(&queries)
            .iter()
            .map(|&(place, before)| {
                rust.find_last_writer_before(place, before)
                    .map_or(0, |(_, write)| write.lamport_seq)
            })
            .sum::<u64>()
    };
    let candidate = || {
        black_box(&queries)
            .iter()
            .map(|&(place, before)| {
                let result = vesper::find_last_writer_before_probed(&port, place, before);
                if result.found {
                    result.write.lamport_seq
                } else {
                    0
                }
            })
            .sum::<u64>()
    };
    assert_eq!(baseline(), candidate());
    report("reverse_watch", batch_benchmark(), baseline, candidate);
}

pub(crate) fn batch_benchmark() -> RunConfig {
    RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 8,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_checkpoint_replay() {
    benchmark_replay(false);
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_borrowed_replay() {
    benchmark_replay(true);
}

fn benchmark_replay(borrowed: bool) {
    use crate::replay::vesper;
    use crate::{
        Bundle, BundleKey, BundleLimits, FlightEvent, FlightRecorder, RecorderConfig,
        RedactionPolicy, ReplaySession, Replayer,
    };
    const EPOCHS: usize = 32;
    const STEPS: usize = 64;
    const PAYLOAD: usize = 32;
    const EFFECT: u16 = 1;
    const KEY: [u8; 32] = [7; 32];
    struct Total;
    impl Replayer for Total {
        type State = u64;
        fn initial(&self) -> Self::State {
            0
        }
        fn restore(&self, image: &[u8]) -> Result<Self::State, String> {
            Ok(u64::from_le_bytes(image.try_into().unwrap()))
        }
        fn apply(&self, state: &mut Self::State, event: &FlightEvent<'_>) -> Result<(), String> {
            *state += u64::from(event.payload[0]);
            Ok(())
        }
    }
    let mut recorder = FlightRecorder::new(RecorderConfig {
        ring_bytes: 1 << 18,
        max_records: EPOCHS * (STEPS + 1),
        max_payload: PAYLOAD,
        snapshot_slots: EPOCHS,
        snapshot_image_bytes: size_of::<u64>(),
    })
    .unwrap();
    let mut rng = Rng(0x1234_5678);
    let mut targets = Vec::new();
    let mut total = 0u64;
    for _ in 0..EPOCHS {
        recorder.capture_snapshot(0, &total.to_le_bytes()).unwrap();
        for _ in 0..STEPS {
            let value = rng.next() as u8;
            total += u64::from(value);
            recorder
                .record_effect(1, 0, EFFECT, 0, &[value; PAYLOAD])
                .unwrap();
        }
        targets.push(recorder.next_seq() - 1);
    }
    let key = BundleKey::new(KEY);
    let bytes = Bundle::export(&recorder, &RedactionPolicy::new(), b"", &key).unwrap();
    let rust = ReplaySession::open_bundle(&bytes, &key, &BundleLimits::default()).unwrap();
    let port = vesper::ReplaySession::open_bundle(&bytes, &KEY, vesper::bundle_limits()).unwrap();
    let baseline = || {
        black_box(&targets)
            .iter()
            .map(|&seq| rust.state_at_from_reference(&Total, seq, true).unwrap())
            .sum::<u64>()
    };
    let candidate = || {
        black_box(&targets)
            .iter()
            .map(|&seq| port.state_at(&Total, seq).unwrap())
            .sum::<u64>()
    };
    assert_eq!(baseline(), candidate());
    assert_eq!(port.state_at(&Total, recorder.next_seq() - 1), Ok(total));
    if borrowed {
        let replay = || {
            black_box(&targets)
                .iter()
                .map(|&seq| rust.state_at(&Total, seq).unwrap())
                .sum::<u64>()
        };
        assert_eq!(baseline(), replay());
        report("borrowed_replay", batch_benchmark(), baseline, replay);
    } else {
        report("checkpoint_replay", batch_benchmark(), baseline, candidate);
    }
    port.close();
    let _ = rust.close();
}

fn pt_ip(kind: ipt::IpPacketKind, ip: Option<u64>) -> ipt::PtPacket {
    ipt::PtPacket::Ip {
        kind,
        ip,
        compression: if ip.is_some() {
            ipt::IpCompression::Full
        } else {
            ipt::IpCompression::Suppressed
        },
    }
}

fn pt_stream(packets: impl IntoIterator<Item = ipt::PtPacket>) -> Vec<ipt::PtPacketAt> {
    packets
        .into_iter()
        .enumerate()
        .map(|(index, packet)| ipt::PtPacketAt {
            packet,
            // Reconstruction uses the packet index, independent of byte layout.
            offset: index,
            len: 1,
        })
        .collect()
}

#[test]
fn pt_flow_packet_combinations_match_rust() {
    use ipt::IpPacketKind::{Fup, Tip, TipPgd, TipPge};
    use ipt::PtPacket::*;
    const BASE: u64 = 0x2000;
    // jne self; call rax; jmp rax; ret; xabort 0.
    let code = [0x75, 0xfe, 0xff, 0xd0, 0xff, 0xe0, 0xc3, 0xc6, 0xf8, 0];
    let image = ipt_flow::CodeImage::single(BASE, &code);
    let short = |bits, count| Tnt {
        tnt: ipt::Tnt { bits, count },
        long: false,
    };
    let choices = [
        short(0, 1),
        short(1, 1),
        short(2, 3),
        Psb,
        PsbEnd,
        Ovf,
        pt_ip(Fup, Some(BASE)),
        pt_ip(Tip, Some(BASE + 6)),
        pt_ip(Tip, Some(BASE + 7)),
        pt_ip(TipPgd, Some(BASE)),
        pt_ip(TipPgd, None),
        pt_ip(Tip, None),
        ModeExec {
            cs_l: false,
            cs_d: true,
        },
        ModeExec {
            cs_l: false,
            cs_d: false,
        },
        ModeTsx {
            in_tx: true,
            tx_abort: false,
        },
        Tsc { tsc: 301 },
    ];
    let limits = ipt_flow::FlowLimits {
        max_instructions: 32,
        max_call_depth: 2,
    };
    // Every four-packet suffix drawn from these sixteen kinds and payloads.
    for a in choices {
        for b in choices {
            for c in choices {
                for d in choices {
                    let packets = pt_stream([pt_ip(TipPge, Some(BASE)), a, b, c, d]);
                    assert_eq!(
                        trace::reconstruct_pt(&packets, &image, limits),
                        ipt_flow::reconstruct(&packets, &image, limits),
                        "{packets:?}"
                    );
                }
            }
        }
    }
}

#[test]
fn pt_flow_return_stack_wraps_and_evicts_oldest() {
    const BASE: u64 = 0x3000;
    // Three nested near calls. The innermost RET returns to a RET,
    // which returns to another RET. The final jmp needs a TIP.
    let code = [
        0xe8, 2, 0, 0, 0, 0xff, 0xe0, 0xe8, 1, 0, 0, 0, 0xc3, 0xe8, 1, 0, 0, 0, 0xc3, 0xc3,
    ];
    let image = ipt_flow::CodeImage::single(BASE, &code);
    let packets = pt_stream([
        pt_ip(ipt::IpPacketKind::TipPge, Some(BASE)),
        ipt::PtPacket::Tnt {
            tnt: ipt::Tnt { bits: 7, count: 3 },
            long: false,
        },
    ]);
    for max_call_depth in 0..=4 {
        let limits = ipt_flow::FlowLimits {
            max_call_depth,
            ..Default::default()
        };
        let observed = trace::reconstruct_pt(&packets, &image, limits);
        assert_eq!(observed, ipt_flow::reconstruct(&packets, &image, limits));
        if max_call_depth < 3 {
            assert_eq!(
                observed,
                Err(ipt_flow::FlowError::BadCompressedReturn {
                    ip: BASE + [19, 18, 12][max_call_depth]
                })
            );
        } else {
            assert_eq!(observed.unwrap().stopped_at, Some(BASE + 5));
        }
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_pt_flow() {
    const BASE: u64 = 0x4000;
    const BRANCH_TO_SELF: [u8; 2] = [0x75, 0xfe];
    const PACKETS: usize = 16;
    const BITS_PER_PACKET: u8 = 16;
    let image = ipt_flow::CodeImage::single(BASE, &BRANCH_TO_SELF);
    let packet = ipt::PtPacket::Tnt {
        tnt: ipt::Tnt {
            bits: (1 << BITS_PER_PACKET) - 1,
            count: BITS_PER_PACKET,
        },
        long: true,
    };
    let stream = pt_stream(
        std::iter::once(pt_ip(ipt::IpPacketKind::TipPge, Some(BASE))).chain([packet; PACKETS]),
    );
    let limits = ipt_flow::FlowLimits::default();
    let reference = ipt_flow::reconstruct(&stream, &image, limits).unwrap();
    assert_eq!(
        reference.instructions,
        PACKETS as u64 * u64::from(BITS_PER_PACKET) + 1
    );
    assert_eq!(
        trace::reconstruct_pt(&stream, &image, limits).unwrap(),
        reference
    );
    report(
        "pt_flow",
        batch_benchmark(),
        || {
            ipt_flow::reconstruct(black_box(&stream), &image, limits)
                .unwrap()
                .instructions
        },
        || {
            trace::reconstruct_pt(black_box(&stream), &image, limits)
                .unwrap()
                .instructions
        },
    );
}

fn activation(rng: &mut Rng) -> checkpoint::ActivationCheckpoint {
    use checkpoint::{ActivationCheckpoint, JournalEntry, ParkPoint, ResumeTag, StackShape};
    const MAX_WORDS: u64 = 8;
    const MAX_ENTRIES: u64 = 8;
    const MAX_FRAME: u64 = 64;
    const MAX_IMAGE: u64 = 2048;
    const TAGS: [ResumeTag; 3] = [ResumeTag::Value, ResumeTag::Error, ResumeTag::Cancelled];

    fn park(rng: &mut Rng) -> ParkPoint {
        ParkPoint {
            evidence_depth: rng.next() as u32,
            op: rng.next() as u32,
            flags: rng.next() as u32,
            arg0: rng.next(),
            arg1: rng.next(),
        }
    }
    fn frame(rng: &mut Rng, max: u64) -> Vec<u8> {
        (0..rng.below(max + 1)).map(|_| rng.next() as u8).collect()
    }
    ActivationCheckpoint {
        fiber_id: rng.next(),
        generation: rng.next(),
        park: park(rng),
        data_at_park: frame(rng, MAX_FRAME),
        data: frame(rng, MAX_FRAME),
        stack: (rng.next() & 1 != 0).then(|| StackShape {
            anchor: rng.next(),
            words: (0..rng.below(MAX_WORDS + 1))
                .map(|_| (rng.next(), rng.next() as i64))
                .collect(),
        }),
        journal: (0..rng.below(MAX_ENTRIES + 1))
            .map(|_| JournalEntry {
                park: park(rng),
                data: frame(rng, MAX_FRAME),
                tag: TAGS[rng.below(TAGS.len() as u64) as usize],
                value: rng.next(),
            })
            .collect(),
        image: (rng.next() & 1 != 0).then(|| frame(rng, MAX_IMAGE)),
    }
}

fn native_recorder(
    config: crate::RecorderConfig,
) -> crate::port::vesper::vesper__chrono_2bundle__ring__FlightRecorder {
    use crate::port::vesper as v;
    v::chrono_recorder(v::vesper__chrono_2bundle__ring__RecorderConfig {
        ring_bytes: config.ring_bytes as u64,
        max_records: config.max_records as u64,
        max_payload: config.max_payload as u64,
        snapshot_slots: config.snapshot_slots as u64,
        snapshot_image_bytes: config.snapshot_image_bytes as u64,
    })
    .unwrap()
}

#[test]
fn recorder_preserves_parented_mints_and_redacted_images() {
    use crate::port::vesper as v;
    use crate::redact::{FieldRule, ImageRegion};
    use crate::{Bundle, BundleKey, FlightRecorder, HopKind, RecorderConfig, RedactionPolicy};
    const KEY: [u8; 32] = [8; 32];
    const MARKER: &[u8] = b"private-value";
    const PAYLOAD: &[u8] = b"abcdef private-value";
    let config = RecorderConfig::small();
    let mut reference = FlightRecorder::new(config).unwrap();
    let mut native = native_recorder(config);
    for parent in [None, Some(1)] {
        assert_eq!(
            v::chrono_mint(&mut native, 1, 1, 0, parent).unwrap(),
            reference.mint_obligation(1, 1, 0, parent).unwrap()
        );
    }
    assert_eq!(
        v::chrono_export_recording(&native, &v::chrono_policy(), &[], &KEY).unwrap(),
        Bundle::export(
            &reference,
            &RedactionPolicy::new(),
            &[],
            &BundleKey::new(KEY)
        )
        .unwrap()
    );
    for kind in [
        HopKind::SinkMove,
        HopKind::ChannelHandoff { to_fiber: 5 },
        HopKind::Projection { place_hash: 77 },
        HopKind::UnpackDischarge,
        HopKind::Leak,
    ] {
        let record = kind.to_record(2, 8);
        let hop = v::vesper__chrono__lineage__HopKind {
            tag: record.hop_kind_tag,
            aux: record.aux,
        };
        assert_eq!(
            v::chrono_record_hop(&mut native, 1, 2, 2, hop, 8).unwrap(),
            reference.record_obligation_hop(1, 2, 2, kind, 8).unwrap()
        );
    }
    assert_eq!(
        v::chrono_record_write(&mut native, 3, 3, 5, 4).unwrap(),
        reference.record_inout_write(3, 3, 5, 4).unwrap()
    );
    assert_eq!(
        v::chrono_record_digest(&mut native, 1, 3, 2, 3, PAYLOAD).unwrap(),
        reference.record_effect_digest(1, 3, 2, 3, PAYLOAD).unwrap()
    );
    reference.capture_snapshot(4, PAYLOAD).unwrap();
    v::chrono_record_snapshot(&mut native, 4, PAYLOAD).unwrap();
    reference.record_effect(1, 5, 2, 3, PAYLOAD).unwrap();
    v::chrono_record_effect(&mut native, 1, 5, 2, 3, PAYLOAD).unwrap();
    let mut policy = RedactionPolicy::new();
    let mut rules = v::chrono_policy();
    policy
        .pii_field(FieldRule {
            effect_id: 2,
            op_tag: 3,
            offset: 1,
            len: 3,
        })
        .unwrap();
    policy
        .secret_region(ImageRegion { offset: 2, len: 2 })
        .unwrap();
    policy.secret_value(MARKER).unwrap();
    assert_eq!(
        v::chrono_redact_field(
            &mut rules,
            v::vesper__chrono_2bundle__redact__FieldRule {
                effect_id: 2,
                op_tag: 3,
                offset: 1,
                len: 3
            }
        ),
        0
    );
    assert_eq!(
        v::chrono_redact_region(
            &mut rules,
            v::vesper__chrono_2bundle__redact__ImageRegion { offset: 2, len: 2 }
        ),
        0
    );
    assert_eq!(v::chrono_redact_value(&mut rules, MARKER), 0);
    let expected = Bundle::export(&reference, &policy, PAYLOAD, &BundleKey::new(KEY)).unwrap();
    let bytes = v::chrono_export_recording(&native, &rules, PAYLOAD, &KEY).unwrap();
    assert_eq!(bytes, expected);
}

#[test]
fn recorder_preserves_epoch_positions_and_sealed_bytes() {
    use crate::port::vesper as v;
    use crate::wire::{OP_TAG_DIGEST, RESERVED_EFFECT_BASE};
    use crate::{Bundle, BundleKey, FlightRecorder, RecordError, RecorderConfig, RedactionPolicy};
    const PAYLOAD_LIMIT: u32 = 2;
    const RESERVED: u32 = 3;
    const BAD_TAG: u32 = 4;
    const CLOCK: u32 = 5;
    const IMAGE_LIMIT: u32 = 9;
    const KEY: [u8; 32] = [5; 32];
    const METADATA: &[u8] = b"chrono recorder";
    const STEPS: u64 = 128;
    const CLOCK_REGRESSION_PERIOD: u64 = 13;
    const SNAPSHOT_PERIOD: u64 = 4;
    const OVERSIZE_PERIOD: u64 = 20;
    const RESERVED_PERIOD: u64 = 11;
    const INVALID_TAG_PERIOD: u64 = 7;
    const PAYLOAD_RANGE: u64 = 80;
    let mut rng = Rng(0xced0_55ed);
    let key = BundleKey::new(KEY);
    let policy = RedactionPolicy::new();
    for (ring_bytes, max_records, slots) in [(96, 1, 0), (177, 4, 1), (512, 3, 4), (251, 32, 2)] {
        let config = RecorderConfig {
            ring_bytes,
            max_records,
            max_payload: 64,
            snapshot_slots: slots,
            snapshot_image_bytes: 4096,
        };
        let mut reference = FlightRecorder::new(config).unwrap();
        let mut native = native_recorder(config);
        let check_status = |reference: &FlightRecorder, native: &_| {
            let status = v::chrono_recorder_status(native);
            assert_eq!(status.next_seq, reference.next_seq());
            assert_eq!(status.retained, reference.len() as u64);
            assert_eq!(status.first_retained, reference.first_retained_seq());
            assert_eq!(status.evicted, reference.evicted_records());
            assert_eq!(status.bytes_used, reference.bytes_used());
        };
        check_status(&reference, &native);
        for step in 0..STEPS {
            let time = if step.is_multiple_of(CLOCK_REGRESSION_PERIOD) {
                0
            } else {
                step
            };
            let code = |err| match err {
                RecordError::PayloadTooLarge { .. } => PAYLOAD_LIMIT,
                RecordError::ReservedEffectId(_) => RESERVED,
                RecordError::OpTagOutOfRange(_) => BAD_TAG,
                RecordError::TimeWentBackwards { .. } => CLOCK,
                RecordError::ImageTooLarge { .. } => IMAGE_LIMIT,
                other => panic!("unexpected recording error {other:?}"),
            };
            if step.is_multiple_of(SNAPSHOT_PERIOD) {
                let cp = activation(&mut rng);
                let mut image = checkpoint::vesper::encode(&cp).unwrap();
                if step.is_multiple_of(OVERSIZE_PERIOD) {
                    image.resize(config.snapshot_image_bytes + 1, 0);
                }
                assert_eq!(
                    v::chrono_record_snapshot(&mut native, time, &image),
                    reference.capture_snapshot(time, &image).map_err(code)
                );
            } else {
                let effect = if step.is_multiple_of(RESERVED_PERIOD) {
                    RESERVED_EFFECT_BASE
                } else {
                    1
                };
                let tag = if step.is_multiple_of(INVALID_TAG_PERIOD) {
                    OP_TAG_DIGEST
                } else {
                    0
                };
                let payload = vec![step as u8; rng.below(PAYLOAD_RANGE) as usize];
                assert_eq!(
                    v::chrono_record_effect(&mut native, step, time, effect, tag, &payload),
                    reference
                        .record_effect(step, time, effect, tag, &payload)
                        .map_err(code)
                );
            }
            check_status(&reference, &native);
            let expected = Bundle::export(&reference, &policy, METADATA, &key).unwrap();
            let bytes =
                v::chrono_export_recording(&native, &v::chrono_policy(), METADATA, &KEY).unwrap();
            assert_eq!(bytes, expected, "ring {ring_bytes}, step {step}");
        }
    }
}

#[test]
#[ignore = "release ABBA timing"]
fn abba_record_effect() {
    use crate::port::vesper as v;
    use crate::{FlightRecorder, RecorderConfig};
    const PAYLOAD: [u8; 64] = [7; 64];
    const EVENTS: u64 = 256;
    const FIBER: u64 = 1;
    const EFFECT: u16 = 1;
    const OP: u16 = 0;
    let config = RecorderConfig {
        ring_bytes: 4096,
        max_records: 32,
        max_payload: PAYLOAD.len(),
        snapshot_slots: 0,
        snapshot_image_bytes: 0,
    };
    let mut reference = FlightRecorder::new(config).unwrap();
    let mut native = native_recorder(config);
    let mut baseline_time = 0;
    let mut candidate_time = 0;
    let mut baseline = || {
        let mut position = 0;
        for _ in 0..EVENTS {
            baseline_time += 1;
            position = reference
                .record_effect(FIBER, baseline_time, EFFECT, OP, black_box(&PAYLOAD))
                .unwrap();
        }
        position
    };
    let mut candidate = || {
        let mut position = 0;
        for _ in 0..EVENTS {
            candidate_time += 1;
            position = v::chrono_record_effect(
                &mut native,
                FIBER,
                candidate_time,
                EFFECT,
                OP,
                black_box(&PAYLOAD),
            )
            .unwrap();
        }
        position
    };
    assert_eq!(baseline(), candidate());
    report(
        "record_effect",
        RunConfig {
            epochs: 30,
            warmup_epochs: 2,
            operations_per_window: 8,
            max_total_calls: 100_000,
            max_elapsed_nanos: 600_000_000_000,
            layout_seed: 1,
        },
        baseline,
        candidate,
    );
}

#[test]
fn authenticated_epochs_match_retention_and_limits() {
    use crate::port::vesper as v;
    use crate::{Bundle, BundleKey, BundleLimits, FlightRecorder, RecorderConfig};
    use checkpoint::{CheckpointError, CheckpointLimits, vesper};
    const KEY: [u8; 32] = [7; 32];
    let config = RecorderConfig {
        snapshot_slots: 2,
        ..RecorderConfig::small()
    };
    let mut reference = FlightRecorder::new(config).unwrap();
    let mut native = native_recorder(config);
    let mut rng = Rng(0xceed);
    let limits = CheckpointLimits::default();
    let key = BundleKey::new(KEY);
    struct Restore;
    impl crate::Replayer for Restore {
        type State = Option<checkpoint::ActivationCheckpoint>;
        fn initial(&self) -> Self::State {
            None
        }
        fn restore(&self, image: &[u8]) -> Result<Self::State, String> {
            vesper::decode(image, &CheckpointLimits::default())
                .map(Some)
                .map_err(|error| error.to_string())
        }
        fn apply(&self, _: &mut Self::State, _: &crate::FlightEvent<'_>) -> Result<(), String> {
            Err("snapshot marker replayed after restoring its image".into())
        }
    }
    let mut epochs = Vec::new();
    for time in 1..=16 {
        let cp = activation(&mut rng);
        let id = checkpoint::capture_epoch(&mut reference, time, &cp).unwrap();
        assert_eq!(vesper::capture_epoch(&mut native, time, &cp).unwrap(), id);
        epochs.push(id);
        let mut bytes =
            v::chrono_export_recording(&native, &v::chrono_policy(), &[], &KEY).unwrap();
        let opened = Bundle::open(&bytes, &key, &BundleLimits::default()).unwrap();
        let replay = crate::replay::vesper::ReplaySession::open_bundle(
            &bytes,
            &KEY,
            vesper::bundle_limits(),
        )
        .unwrap();
        assert_eq!(replay.state_at(&Restore, opened.next_seq - 1), Ok(Some(cp)));
        replay.close();
        for &epoch in &epochs {
            let actual = vesper::open_epoch(&bytes, &KEY, vesper::bundle_limits(), epoch, &limits);
            let expected = checkpoint::checkpoint_from_bundle(&opened, epoch, &limits);
            match actual {
                Ok(value) => assert_eq!(expected.unwrap(), value),
                Err(vesper::EpochError::Checkpoint(error @ CheckpointError::NoSuchEpoch(_))) => {
                    assert_eq!(expected.unwrap_err(), error)
                }
                Err(error) => panic!("{error:?}"),
            }
        }
        let mut tight = vesper::bundle_limits();
        tight.max_bytes = bytes.len() as u64 - 1;
        assert!(matches!(
            vesper::open_epoch(&bytes, &KEY, tight, id, &limits),
            Err(vesper::EpochError::Bundle { .. })
        ));
        *bytes.last_mut().unwrap() ^= 1;
        assert!(Bundle::open(&bytes, &key, &BundleLimits::default()).is_err());
        assert!(matches!(
            vesper::open_epoch(&bytes, &KEY, vesper::bundle_limits(), epochs[0], &limits),
            Err(vesper::EpochError::Bundle { .. })
        ));
    }
}

#[test]
fn checkpoint_codec_matches_layout_and_exact_failures() {
    use checkpoint::{ActivationCheckpoint, CheckpointLimits, vesper};
    const CASES: usize = 1024;
    let mut rng = Rng(0xca11_ab1e);
    let limits = CheckpointLimits::default();
    for _ in 0..CASES {
        let cp = activation(&mut rng);
        let bytes = vesper::encode(&cp).unwrap();
        assert_eq!(bytes, cp.encode());
        assert_eq!(vesper::decode(&bytes, &limits).unwrap(), cp);
        let tight = CheckpointLimits {
            max_data_bytes: rng.below(96) as usize,
            max_stack_words: rng.below(10) as usize,
            max_journal: rng.below(10) as usize,
            max_image_bytes: rng.below(2048) as usize,
        };
        assert_eq!(
            vesper::decode(&bytes, &tight),
            ActivationCheckpoint::decode(&bytes, &tight)
        );
    }
}

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]
#[test]
fn restore_checks_match_rust_at_every_boundary() {
    use checkpoint::{AddressPolicy, StackShape, vesper};
    const CASES: usize = 1024;
    let mut rng = Rng(0xf1be_1234);
    for _ in 0..CASES {
        let saved = activation(&mut rng);
        for (index, entry) in saved.journal.iter().enumerate() {
            let original = entry.park;
            let mut changed = original;
            changed.evidence_depth ^= 1;
            for found in [original, changed] {
                for len in [entry.data.len(), entry.data.len() + 1] {
                    assert_eq!(
                        vesper::verify_entry(index, entry, found, len),
                        checkpoint::verify_entry(index, entry, found, len)
                    );
                }
            }
        }

        let check = |current: &checkpoint::ActivationCheckpoint| {
            assert_eq!(
                vesper::verify_rebuilt(&saved, current),
                checkpoint::verify_rebuilt(&saved, current)
            );
        };
        let mut current = saved.clone();
        current.fiber_id ^= 1;
        if let Some(stack) = &mut current.stack {
            stack.anchor = rng.next();
        }
        // These changes are valid after re-execution. Only relative words matter.
        check(&current);
        current.park.flags ^= 1;
        check(&current);
        current.park.flags ^= 1;
        current.generation ^= 1;
        check(&current);
        current.generation ^= 1;
        current.data_at_park.push(1);
        check(&current);
        current.data_at_park.pop();
        current.data.push(1);
        check(&current);
        current.data.pop();
        if let Some(stack) = &current.stack
            && !stack.words.is_empty()
        {
            let mut modified = current.clone();
            modified.stack.as_mut().unwrap().words[0].1 ^= 1;
            check(&modified);
            modified.stack.as_mut().unwrap().words[0].0 ^= 1;
            modified.stack.as_mut().unwrap().words[0].1 ^= 1;
            check(&modified);
        }
        if let Some(stack) = &mut current.stack {
            stack.words.push((0, i64::MIN));
            check(&current);
            current.stack = None;
        } else {
            current.stack = Some(StackShape {
                anchor: 0,
                words: vec![],
            });
        }
        check(&current);
    }
    let addresses = [
        None,
        Some(0),
        Some(1),
        Some(i64::MIN as u64),
        Some(u64::MAX),
    ];
    for captured in addresses {
        for restored in addresses {
            for policy in [AddressPolicy::Reexecuted, AddressPolicy::SameAddress] {
                assert_eq!(
                    vesper::displacement(captured, restored, policy),
                    checkpoint::displacement(captured, restored, policy)
                );
            }
        }
    }
}

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]
#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_restore_validation() {
    use checkpoint::{AddressPolicy, StackShape, vesper};
    const FRAME_BYTES: usize = 1024;
    const WORDS: u64 = 128;
    const WORD_BYTES: u64 = size_of::<u64>() as u64;
    const CAPTURED: u64 = 0x7000_0000;
    const RESTORED: u64 = 0x7001_0000;
    let mut saved = activation(&mut Rng(0xfeed_0123));
    saved.data_at_park = vec![0xab; FRAME_BYTES];
    saved.stack = Some(StackShape {
        anchor: CAPTURED,
        words: (0..WORDS).map(|i| (i * WORD_BYTES, -(i as i64))).collect(),
    });
    let mut current = saved.clone();
    current.stack.as_mut().unwrap().anchor = RESTORED;
    let run = |port: bool| {
        let saved = black_box(&saved);
        let current = black_box(&current);
        let policy = AddressPolicy::Reexecuted;
        if port {
            vesper::verify_rebuilt(saved, current).unwrap();
            vesper::displacement(Some(CAPTURED), Some(RESTORED), policy).unwrap() as u64
        } else {
            checkpoint::verify_rebuilt(saved, current).unwrap();
            checkpoint::displacement(Some(CAPTURED), Some(RESTORED), policy).unwrap() as u64
        }
    };
    assert_eq!(run(false), run(true));
    report(
        "restore_validation",
        RunConfig {
            operations_per_window: 128,
            ..batch_benchmark()
        },
        || run(false),
        || run(true),
    );
}

#[test]
fn borrowed_checkpoint_body_stops_before_digest_at_chunk_boundaries() {
    use checkpoint::{ActivationCheckpoint, CheckpointLimits, vesper};
    let limits = CheckpointLimits::default();
    let mut cp = activation(&mut Rng(0xfeed));
    cp.image = Some(Vec::new());
    let overhead = cp.encode().len() - blake3::OUT_LEN;
    for chunks in [1, 2, 3, 16] {
        let boundary = chunks * blake3::CHUNK_LEN;
        for len in [boundary - 1, boundary, boundary + 1] {
            cp.image = Some(vec![0xa5; len - overhead]);
            let mut bytes = cp.encode();
            assert_eq!(bytes.len(), len + blake3::OUT_LEN);
            assert_eq!(vesper::decode(&bytes, &limits).unwrap(), cp);
            for at in [len - 1, len, bytes.len() - 1] {
                bytes[at] ^= 1;
                let expected = ActivationCheckpoint::decode(&bytes, &limits);
                assert!(expected.is_err());
                assert_eq!(vesper::decode(&bytes, &limits), expected);
                bytes[at] ^= 1;
            }
        }
    }
}

#[test]
fn checkpoint_parser_reaches_fields_with_valid_digest() {
    use checkpoint::{ActivationCheckpoint, CheckpointLimits, vesper};
    let limits = CheckpointLimits::default();
    let mut rng = Rng(0xcafe);
    let mut cp = activation(&mut rng);
    cp.stack = Some(checkpoint::StackShape {
        anchor: 0,
        words: vec![(0, -8)],
    });
    cp.image = Some(vec![0; 8]);
    let bytes = cp.encode();
    let body = &bytes[..bytes.len() - blake3::OUT_LEN];
    let compare = |mut mutated: Vec<u8>| {
        let digest = blake3::hash(&mutated);
        mutated.extend_from_slice(digest.as_bytes());
        assert_eq!(
            vesper::decode(&mutated, &limits),
            ActivationCheckpoint::decode(&mutated, &limits)
        );
    };
    for i in 0..body.len() {
        compare(body[..i].to_vec());
        let mut changed = body.to_vec();
        changed[i] ^= u8::MAX;
        compare(changed);
    }
    let mut trailing = body.to_vec();
    trailing.push(0);
    compare(trailing);
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_checkpoint() {
    use checkpoint::{ActivationCheckpoint, CheckpointLimits, vesper};
    const IMAGE_BYTES: usize = 4096;
    let mut cp = activation(&mut Rng(0xa110_cafe));
    cp.image = Some(vec![0xa5; IMAGE_BYTES]);
    let limits = CheckpointLimits::default();
    let encoded = vesper::encode(&cp).unwrap();
    assert_eq!(encoded, cp.encode());
    assert_eq!(vesper::decode(&encoded, &limits).unwrap(), cp);
    report(
        "checkpoint",
        batch_benchmark(),
        || {
            let bytes = black_box(&cp).encode();
            ActivationCheckpoint::decode(&bytes, &limits)
                .unwrap()
                .generation
        },
        || {
            let bytes = vesper::encode(black_box(&cp)).unwrap();
            vesper::decode(&bytes, &limits).unwrap().generation
        },
    );
}

const ASYNC_SYNC: [u8; ete::ASYNC_LEN] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0x80];

#[test]
fn ete_uses_the_configured_vmid_width_before_context_id() {
    use trace::VmidWidth;
    for (width, count, vmid) in [
        (VmidWidth::Bits8, 1, 0x12),
        (VmidWidth::Bits16, 2, 0x3412),
        (VmidWidth::Bits32, 4, 0x78563412),
    ] {
        let mut bytes = ASYNC_SYNC.to_vec();
        bytes.extend_from_slice(&[0x81, 0xf2]);
        bytes.extend_from_slice(&[0x12, 0x34, 0x56, 0x78][..count]);
        bytes.extend_from_slice(&[0xef, 0xcd, 0xab, 0x89]);
        let items = trace::decode_elements_with_vmid(&bytes, false, width).unwrap();
        assert_eq!(items.len(), 2);
        assert_eq!(
            items[1].element,
            ete::EteElement::Context(ete::EteContext {
                el: 2,
                sixty_four: true,
                non_secure: true,
                vmid: Some(vmid),
                context_id: Some(0x89ab_cdef),
            })
        );
        for cut in ete::ASYNC_LEN + 1..bytes.len() {
            assert!(matches!(
                trace::decode_elements_with_vmid(&bytes[..cut], false, width),
                Err(ete::EteError::Truncated { .. })
            ));
        }
    }
}

/// Every pair of leading bytes after synchronization, both alone and
/// followed by continuation bytes. Check strict and mid-buffer decoding.
#[test]
fn pt_and_ete_header_pairs_match_rust() {
    let mut rng = Rng(0x8000_0282);
    const PREFIX: [u8; 3] = [0xaa, 0xbb, 0xcc];
    const TAIL_BYTES: usize = 16;
    for header in 0..=u16::MAX {
        let bytes = header.to_le_bytes();
        let tail = std::array::from_fn::<_, TAIL_BYTES, _>(|_| rng.next() as u8);
        let pt = [PREFIX.as_slice(), &ipt::PSB_BYTES, &bytes, &tail].concat();
        let arm = [PREFIX.as_slice(), &ASYNC_SYNC, &bytes, &tail].concat();
        for cut in [0, TAIL_BYTES] {
            let pt = &pt[..pt.len() - cut];
            let arm = &arm[..arm.len() - cut];
            let packets = ipt::PtDecoder::sync(pt).and_then(Iterator::collect);
            let elements = ete::EteDecoder::sync(arm).and_then(Iterator::collect);
            assert_eq!(trace::decode_packets(pt, true), packets, "PT {pt:02x?}");
            assert_eq!(
                trace::decode_elements(arm, true),
                elements,
                "ETE {arm:02x?}"
            );
        }
        assert_eq!(
            ipt::decode_packets(&bytes),
            ipt::PtDecoder::new(&bytes).collect(),
            "PT {bytes:02x?}"
        );
        assert_eq!(
            ete::decode_elements(&bytes),
            ete::EteDecoder::new(&bytes).collect(),
            "ETE {bytes:02x?}"
        );
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_trace_decoders() {
    const RECORDS: usize = 128;
    let mut pt = ipt::PSB_BYTES.to_vec();
    let mut arm = ASYNC_SYNC.to_vec();
    for _ in 0..RECORDS {
        pt.extend_from_slice(&[0x02, 0x23, 0x19, 1, 2, 3, 4, 5, 6, 7, 0x2d, 1, 2, 0x1e]);
        arm.extend_from_slice(&[0x04, 0x02, 0x01, 0x9a, 0x10, 0, 0, 0, 0xda, 0xf7]);
    }
    let packets = |bytes: &[u8]| ipt::PtDecoder::new(bytes).collect::<Result<Vec<_>, _>>();
    let elements = |bytes: &[u8]| ete::EteDecoder::new(bytes).collect::<Result<Vec<_>, _>>();
    assert_eq!(ipt::decode_packets(&pt).unwrap(), packets(&pt).unwrap());
    assert_eq!(ete::decode_elements(&arm).unwrap(), elements(&arm).unwrap());
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 8,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    report(
        "pt",
        run,
        || packets(black_box(&pt)).unwrap().len() as u64,
        || ipt::decode_packets(black_box(&pt)).unwrap().len() as u64,
    );
    report(
        "ete",
        run,
        || elements(black_box(&arm)).unwrap().len() as u64,
        || ete::decode_elements(black_box(&arm)).unwrap().len() as u64,
    );
}

// ---- x86 decoder (src/x86.rs, vesper/src/x86.ves) against Rust and the recorded corpus ----

/// Code sizes the decoder is checked in.
const BITNESSES: [u32; 3] = [16, 32, 64];
/// Longest x86 instruction, and the bytes a generated case holds.
const MAX_INSN_LEN: usize = 15;
const CASE_MIN_LEN: usize = 16;
const CASE_EXTRA_LEN: u64 = 8;
/// Generated cases per run (a third per bitness).
const X86_CASES: u64 = 20_000_000;
/// One case in this many is fully random bytes; the rest start with prefixes
/// and an escape byte.
const RANDOM_ONE_IN: u64 = 4;
const MAX_LEGACY_PREFIXES: u64 = 4;
/// Prefix bytes the structured cases draw from (the REX byte is added).
const LEGACY_PREFIXES: [u8; 8] = [0x66, 0x67, 0xF0, 0xF2, 0xF3, 0x26, 0x2E, 0x64];
const REX_BASE: u8 = 0x40;
const REX_COUNT: u64 = 16;
const ESCAPE_0F: u8 = 0x0F;
const ESCAPE_0F38: u8 = 0x38;
const ESCAPE_0F3A: u8 = 0x3A;
const VEX3: u8 = 0xC4;
const VEX2: u8 = 0xC5;
const EVEX: u8 = 0x62;
const XOP: u8 = 0x8F;
const VEX_MAPS: u64 = 3;
const XOP_FIRST_MAP: u8 = 8;
const XOP_MAPS: u64 = 3;
const EVEX_MAPS: u64 = 7;
/// The EVEX payload bit that must be set, and the map bits' mask.
const EVEX_P1_FIXED: u8 = 0x04;
const EVEX_MAP_MASK: u8 = 0xF8;
const VEX3_MAP_KEEP: u8 = 0xE3;
const VEX3_MAP_FIXED: u8 = 0xE0;
const XOP_MAP_MASK: u8 = 0xE0;
const EVEX_MAP_FIXED: u8 = 0xC0;
const STRUCTURED_KINDS: u64 = 8;
/// Register numbers the colliding cases draw from, and the vvvv bits.
const SMALL_REGS: u64 = 4;
const VVVV_BITS: u8 = 0x78;
const VVVV_SHIFT: u32 = 3;
const MODRM_MEM_SIB: u8 = 0x04;
const MODRM_REG: u8 = 0xC0;
const SIB_RM: u8 = 4;
const SIB_BASE_RSP: u8 = 0x40;
/// Where the generated instructions start executing.
const IP_BASE: u64 = 0x4000_0000_0000_0000;
const IP_SPREAD: u64 = 0x1_0000;
/// Instructions of the test binary's own code the sweep decodes.
const SWEEP_MAX_INSNS: usize = 1_500_000;
/// ELF64 header and section header field offsets.
const ELF_MAGIC: &[u8; 4] = b"\x7fELF";
const ELF_SHOFF: usize = 0x28;
const ELF_SHENTSIZE: usize = 0x3A;
const ELF_SHNUM: usize = 0x3C;
const ELF_SHSTRNDX: usize = 0x3E;
const SH_ADDR: usize = 0x10;
const SH_OFFSET: usize = 0x18;
const SH_SIZE: usize = 0x20;

fn x86_case(r: &mut Rng, structured: bool) -> Vec<u8> {
    let len = CASE_MIN_LEN + r.below(CASE_EXTRA_LEN) as usize;
    let mut v: Vec<u8> = (0..len).map(|_| r.next() as u8).collect();
    if !structured {
        return v;
    }
    let mut i = 0;
    for _ in 0..r.below(MAX_LEGACY_PREFIXES) {
        v[i] = if r.below(LEGACY_PREFIXES.len() as u64 + 1) == 0 {
            REX_BASE + r.below(REX_COUNT) as u8
        } else {
            LEGACY_PREFIXES[r.below(LEGACY_PREFIXES.len() as u64) as usize]
        };
        i += 1;
    }
    match r.below(STRUCTURED_KINDS) {
        0 | 1 => {
            v[i] = ESCAPE_0F;
            if r.below(3) == 0 {
                v[i + 1] = [ESCAPE_0F38, ESCAPE_0F3A][r.below(2) as usize];
            }
        }
        2 => {
            v[i] = VEX3;
            v[i + 1] = (v[i + 1] & VEX3_MAP_KEEP) | VEX3_MAP_FIXED | (1 + r.below(VEX_MAPS) as u8);
        }
        3 => v[i] = VEX2,
        4 => {
            v[i] = EVEX;
            v[i + 1] = (v[i + 1] & EVEX_MAP_MASK) | EVEX_MAP_FIXED | (1 + r.below(EVEX_MAPS) as u8);
            v[i + 2] |= EVEX_P1_FIXED;
        }
        5 => {
            v[i] = XOP;
            v[i + 1] = (v[i + 1] & XOP_MAP_MASK) | (XOP_FIRST_MAP + r.below(XOP_MAPS) as u8);
        }
        _ => {}
    }
    // Make the register fields collide often: the gathers, tile and complex
    // operations are invalid when two of their registers are the same.
    if r.below(2) == 0 {
        let small = |r: &mut Rng| r.below(SMALL_REGS) as u8;
        let (vvvv_at, modrm_at) = match v[i] {
            VEX2 => (Some(i + 1), i + 3),
            VEX3 | XOP => (Some(i + 2), i + 4),
            EVEX => (Some(i + 2), i + 5),
            _ => (None, 0),
        };
        if let Some(at) = vvvv_at {
            v[at] = (v[at] & !VVVV_BITS) | ((!small(r) & 0xF) << VVVV_SHIFT);
            let mem = r.below(2) == 0;
            let (modrm, rm) = if mem {
                (MODRM_MEM_SIB, SIB_RM)
            } else {
                (MODRM_REG, small(r))
            };
            v[modrm_at] = modrm | (small(r) << 3) | rm;
            v[modrm_at + 1] =
                (small(r) << 3) | SIB_RM | if r.below(2) == 0 { SIB_BASE_RSP } else { 0 };
        }
    }
    v
}

fn check_x86(bitness: u32, bytes: &[u8], ip: u64) -> Option<x86::Insn> {
    let port = x86::decode(bitness, bytes, ip);
    let seed = x86::decode_reference(bitness, bytes, ip);
    assert_eq!(port, seed, "{bitness}-bit {bytes:02x?} at {ip:#x}");
    port
}

/// Frozen iced-x86 records start with the length, or zero for an invalid input.
fn hash_x86(digest: &mut blake3::Hasher, decoded: Option<x86::Insn>) {
    if let Some(insn) = decoded {
        digest.update(&[insn.len, insn.flow as u8, u8::from(insn.far)]);
        digest.update(&insn.target.to_le_bytes());
    } else {
        digest.update(&[0]);
    }
}

#[test]
fn x86_decoder_matches_seed_on_generated_streams() {
    let mut r = Rng(0x86_DEC0DE);
    let mut valid = 0u64;
    let mut digest = blake3::Hasher::new();
    for case in 0..X86_CASES {
        let bitness = BITNESSES[(case % BITNESSES.len() as u64) as usize];
        let structured = r.below(RANDOM_ONE_IN) != 0;
        let bytes = x86_case(&mut r, structured);
        let ip = IP_BASE + r.below(IP_SPREAD);
        let decoded = check_x86(bitness, &bytes, ip);
        valid += u64::from(decoded.is_some());
        hash_x86(&mut digest, decoded);
    }
    // Frozen answers from iced-x86 1.21.0 (no options), including invalid
    // instructions. Keep an independent check even when the Rust and the
    // Vesper decoder consult the same opcode tables.
    const ICED_1_21_DIGEST: &str =
        "e978092af06c39413e7245e52d14a445b2f2cc5c9495f161a244a8bbe5798026";
    assert_eq!(digest.finalize().to_hex().as_str(), ICED_1_21_DIGEST);
    assert!(valid > X86_CASES / 4 && valid < X86_CASES, "{valid} valid");
    println!("flip-gate differential differences=0 cases={X86_CASES}");
}

#[test]
fn x86_decoder_matches_seed_on_truncated_streams() {
    const PREFIX_CASES: usize = 4096;
    let mut r = Rng(0x86_FACE);
    for bitness in BITNESSES {
        for _ in 0..PREFIX_CASES {
            let bytes = x86_case(&mut r, true);
            for end in 0..MAX_INSN_LEN {
                let _ = check_x86(bitness, &bytes[..end], IP_BASE);
            }
        }
    }
}

/// The `.text` of an ELF64 image: its address and bytes.
fn elf_text(image: &[u8]) -> Option<(u64, &[u8])> {
    let u16_at = |o: usize| usize::from(u16::from_le_bytes(image[o..o + 2].try_into().unwrap()));
    let u32_at = |o: usize| u32::from_le_bytes(image[o..o + 4].try_into().unwrap()) as usize;
    let u64_at = |o: usize| u64::from_le_bytes(image[o..o + 8].try_into().unwrap());
    if image.get(..ELF_MAGIC.len())? != ELF_MAGIC {
        return None;
    }
    let (shoff, entsize) = (u64_at(ELF_SHOFF) as usize, u16_at(ELF_SHENTSIZE));
    let section = |i: usize| shoff + i * entsize;
    let names = u64_at(section(u16_at(ELF_SHSTRNDX)) + SH_OFFSET) as usize;
    (0..u16_at(ELF_SHNUM)).find_map(|i| {
        let name = names + u32_at(section(i));
        let end = name + image[name..].iter().position(|b| *b == 0)?;
        if &image[name..end] != b".text" {
            return None;
        }
        let at = u64_at(section(i) + SH_OFFSET) as usize;
        let size = u64_at(section(i) + SH_SIZE) as usize;
        Some((u64_at(section(i) + SH_ADDR), &image[at..at + size]))
    })
}

/// A linear sweep of this test binary's own x86-64 code (Rust, with SIMD),
/// the way a disassembler walks a code image.
#[test]
fn x86_decoder_matches_seed_on_this_binary() {
    let image = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let Some((base, text)) = elf_text(&image) else {
        return; // not an ELF image on this platform
    };
    if !cfg!(target_arch = "x86_64") {
        return;
    }
    let mut at = 0;
    for _ in 0..SWEEP_MAX_INSNS {
        if at >= text.len() {
            break;
        }
        let bytes = &text[at..(at + MAX_INSN_LEN).min(text.len())];
        let ip = base + at as u64;
        at += check_x86(64, bytes, ip).map_or(1, |i| usize::from(i.len));
    }
}

/// Compare one complete live epoch, including first writes, PAGEMAP_SCAN,
/// rearm, shard selection and delta copies. Registration is outside timing.
#[cfg(vesper_watch)]
#[test]
#[ignore = "timing requires live userfaultfd WP_ASYNC and PAGEMAP_SCAN"]
fn abba_async_wp() {
    use crate::tracked_arena::TrackedArena;

    const PAGES: usize = 64;
    const STRIDE: usize = 8;
    let page = vesper_fiber_abi::write_watch::page_size();
    let mut rust = TrackedArena::new_async_wp(PAGES * page, page).unwrap();
    let mut port = TrackedArena::new_vesper_async_wp(PAGES * page, page).unwrap();
    let epoch = |arena: &mut TrackedArena| {
        for index in (0..PAGES).step_by(STRIDE) {
            arena.write(index * page, &[1]).unwrap();
        }
        let delta = black_box(arena.checkpoint().unwrap());
        assert_eq!(delta.shards.len(), PAGES / STRIDE);
        delta.epoch
    };
    report(
        "async_wp",
        batch_benchmark(),
        || epoch(&mut rust),
        || epoch(&mut port),
    );
}

/// Exhaust all pending and dirty sets in a small mapping. These are
/// ascending, as returned by TrackedRegion::take_dirty and checkpoint_shared.
#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[test]
fn tracked_checkpoint_merges_pending_and_new_dirty_shards() {
    use crate::tracked_arena::TrackedArena;
    const PAGE_COUNT: usize = 8;
    let mut cases = 0;
    for per_shard in [1usize, 2, 4, 8] {
        let count = PAGE_COUNT / per_shard;
        for old in 0..1u64 << count {
            let pending: Vec<_> = (0..count as u32).filter(|&i| old & (1 << i) != 0).collect();
            for written in 0..1u64 << PAGE_COUNT {
                let pages: Vec<_> = (0..PAGE_COUNT)
                    .filter(|&i| written & (1 << i) != 0)
                    .collect();
                let expected = TrackedArena::dirty_rust(count, per_shard, &pending, pages.clone());
                let actual = TrackedArena::dirty_vesper(count, per_shard, &pending, pages);
                cases += 1;
                assert_eq!(
                    actual, expected,
                    "{per_shard} pages per shard, pending {old}, written {written}"
                );
            }
        }
    }
    for per_shard in [1, 2, 4, 16, 64, 256] {
        for count in [1, 63, 64, 65, 1025] {
            let end = count * per_shard;
            let pending = [0, (count - 1) as u32];
            let pages = vec![0, end - 1, end, usize::MAX];
            assert_eq!(
                TrackedArena::dirty_vesper(count, per_shard, &pending, pages.clone()),
                TrackedArena::dirty_rust(count, per_shard, &pending, pages)
            );
            cases += 1;
        }
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

#[cfg(any(target_os = "linux", target_os = "macos", windows))]
#[test]
#[ignore = "release ABBA timing"]
fn abba_dirty_shards() {
    use crate::tracked_arena::TrackedArena;
    const SHARDS: usize = 4096;
    const PAGES_PER_SHARD: usize = 4;
    const WRITE_STRIDE: usize = 64;
    let pages: Vec<_> = (0..SHARDS * PAGES_PER_SHARD)
        .step_by(WRITE_STRIDE)
        .collect();
    let pending = [0, 1, 127];
    type Select = fn(usize, usize, &[u32], Vec<usize>) -> Vec<u32>;
    let select = |f: Select| {
        black_box(f(
            SHARDS,
            PAGES_PER_SHARD,
            &pending,
            black_box(pages.clone()),
        ))
        .len() as u64
    };
    report(
        "dirty_shards",
        batch_benchmark(),
        || select(TrackedArena::dirty_rust),
        || select(TrackedArena::dirty_vesper),
    );
}

/// Frozen iced-x86 1.21.0 answers for one glibc .text, with no decoder
/// options. Hash the same record format as the randomized differential.
/// The input is supplied separately to avoid redistributing a system DSO.
#[test]
#[ignore = "set VESPER_CHRONO_LIBC to the recorded x86-64 libc ELF image"]
fn x86_decoder_matches_iced_on_libc() {
    let path = std::env::var_os("VESPER_CHRONO_LIBC").expect("VESPER_CHRONO_LIBC is required");
    let image = std::fs::read(path).expect("read VESPER_CHRONO_LIBC");
    let (base, code) = verify_iced_image(
        &image,
        &TextOracle {
            filename: "libc.so.6",
            base: 0x287c0,
            instructions: 392_444,
            text_digest: "587ac2922b5f3cd54eb773d443e3c2b76e7bc752aef9f695d038f76be22ad714",
            iced_digest: "59455547e0e8eb238b3972fefdf8917200eecce37a975695103b20a32825e506",
        },
    );

    // iced-x86 1.21.0, DecoderOptions::NONE, fresh decoder at each byte
    // offset and each available prefix length in ascending order. Include
    // empty inputs and starts inside instructions, independent of the sweep.
    const WINDOW_DIGEST: &str = "cafa20d8b60063549fe57a2c0b76d8dc49ec5fe59aef318078db54c6fef6f9d3";
    let mut digest = blake3::Hasher::new();
    let mut cases = 0usize;
    for at in 0..code.len() {
        let window = &code[at..(at + MAX_INSN_LEN).min(code.len())];
        for len in 0..=window.len() {
            let decoded = check_x86(ELF_BITNESS, &window[..len], base + at as u64);
            hash_x86(&mut digest, decoded);
            cases += 1;
        }
    }
    assert_eq!(digest.finalize().to_hex().as_str(), WINDOW_DIGEST);
    println!("flip-gate differential differences=0 cases={cases}");
}

const ELF_BITNESS: u32 = 64;

struct TextOracle {
    filename: &'static str,
    base: u64,
    instructions: usize,
    text_digest: &'static str,
    iced_digest: &'static str,
}

fn verify_iced_image<'a>(image: &'a [u8], fixture: &TextOracle) -> (u64, &'a [u8]) {
    let name = fixture.filename;
    let (base, code) = elf_text(image).expect("expected ELF64 with a .text section");
    assert_eq!(base, fixture.base, "{name}");
    assert_eq!(
        blake3::hash(code).to_hex().as_str(),
        fixture.text_digest,
        "{name}"
    );
    let mut digest = blake3::Hasher::new();
    let mut at = 0;
    for _ in 0..fixture.instructions {
        let bytes = &code[at..(at + MAX_INSN_LEN).min(code.len())];
        let ip = base + at as u64;
        let insn = check_x86(ELF_BITNESS, bytes, ip)
            .unwrap_or_else(|| panic!("{name} at {ip:#x} decoded successfully with iced-x86"));
        hash_x86(&mut digest, Some(insn));
        at += usize::from(insn.len);
    }
    assert_eq!(at, code.len(), "{name}");
    assert_eq!(
        digest.finalize().to_hex().as_str(),
        fixture.iced_digest,
        "{name}"
    );
    println!(
        "flip-gate differential differences=0 cases={}",
        fixture.instructions
    );
    (base, code)
}

/// Recorded independently with iced-x86 1.21.0 (DecoderOptions::NONE).
/// All instructions decoded successfully. The digest checks every byte of .text.
#[test]
#[ignore = "set VESPER_CHRONO_ELF_DIR to the directory of pinned x86-64 DSOs"]
fn x86_decoder_matches_iced_on_linux_libraries() {
    const CORPUS: &[TextOracle] = &[
        TextOracle {
            filename: "libm.so.6",
            base: 0x12600,
            instructions: 144_129,
            text_digest: "6a8ca9846f9c5f08b95a1fff2a380140a8f51ae62b84c038e91c68b28930a7ad",
            iced_digest: "62b04ecfc102896c98e20f3fd5dfcb9917a7bed673b35676aab134e1b1f15431",
        },
        TextOracle {
            filename: "libsqlite3.so.0",
            base: 0x206c0,
            instructions: 281_493,
            text_digest: "ef61631afb495146e0288ac52e2a805569280e2897a5de39b99ff93536c4d2a9",
            iced_digest: "6b6ecc3d1b8113e817ea2d6b7825a8cd4e6520d40ec0e9d6cb42fc8baa3c496a",
        },
        TextOracle {
            filename: "libzstd.so.1",
            base: 0x4400,
            instructions: 169_322,
            text_digest: "0aa2302abdf8544e10297feb4d8c363bccebf7ed963b1de768bd867991f8eb03",
            iced_digest: "df852a9ad802179beae9234eb1e80138ff2de0d52ae4d06a882eb79c9c47eee4",
        },
        TextOracle {
            filename: "libstdc++.so.6",
            base: 0xab7c0,
            instructions: 331_036,
            text_digest: "292392fb6df68c45b4fc4002f522db57e49f7ab8076a44a69ad4a72d9865f640",
            iced_digest: "bbafae81df7c0a881d3038c0b9868c472c3c4ac5cface39643f3bf7d93acb687",
        },
        TextOracle {
            filename: "libvulkan_lvp.so",
            base: 0x51380,
            instructions: 1_201_287,
            text_digest: "86376d749abdac5d673f6417976b9d17885a8b525eb48928b39dcad980136784",
            iced_digest: "358b642361ccd7a0f9e4fa3f93a6dac3e9ec7821c651c51990df9fd5b7be7c2b",
        },
        TextOracle {
            filename: "libLLVM.so.22.1",
            base: 0x4c12100,
            instructions: 17_320_409,
            text_digest: "67db840867df6f0cfee3fff712ae584b48694eaa368c2115eb34e07f726e3b52",
            iced_digest: "40a0f74b98cbcbf60e3afca0393ca4c9caff378c16609534ca7b18b53e27587e",
        },
    ];
    let root = std::path::PathBuf::from(
        std::env::var_os("VESPER_CHRONO_ELF_DIR").expect("VESPER_CHRONO_ELF_DIR is required"),
    );
    for fixture in CORPUS {
        let image = std::fs::read(root.join(fixture.filename))
            .unwrap_or_else(|e| panic!("{}: {e}", fixture.filename));
        verify_iced_image(&image, fixture);
    }
}

/// Decode a code image front to back with one of the decoders.
fn sweep_run(text: &[u8], port: bool) -> u64 {
    let (mut at, mut sum) = (0, 0u64);
    while at < text.len() {
        let bytes = &text[at..(at + MAX_INSN_LEN).min(text.len())];
        let insn = if port {
            x86::decode(64, bytes, at as u64)
        } else {
            x86::decode_reference(64, bytes, at as u64)
        };
        let len = insn.map_or(1, |i| usize::from(i.len));
        sum += len as u64;
        at += len;
    }
    sum
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_x86() {
    const SWEEP_BYTES: usize = 64 * 1024;
    let image = std::fs::read(std::env::current_exe().unwrap()).unwrap();
    let (_, text) = elf_text(&image).expect("an ELF test binary");
    let text = &text[text.len() / 2..][..SWEEP_BYTES];
    assert_eq!(sweep_run(text, false), sweep_run(text, true));
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 1,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    report(
        "x86",
        run,
        || sweep_run(black_box(text), false),
        || sweep_run(black_box(text), true),
    );
}
