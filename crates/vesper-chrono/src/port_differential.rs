//! The Vesper port against the Rust code it backs (kept for the seed copy):
//! differentials on generated inputs, and ABBA timings that print the flip
//! gate's `flip-gate pairs` line (crates/vesper-chrono/flip-gate.toml).
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

use crate::formatter::{self, FRAME_LEN, FSYNC, FormatterLimits, FormatterMode};
use crate::x86;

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
            "a57_single_step/CSTMC_TRACE_FIFO.bin",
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
    let mut r = Rng(0xC0DE_5167);
    let mut ok = 0;
    for case in 0..20_000 {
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
    assert!((4_000..16_000).contains(&ok), "{ok} of 20000 decoded");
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

fn report(name: &str, run: RunConfig, rust: impl FnMut() -> u64, port: impl FnMut() -> u64) {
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

// ---- x86 decoder (src/x86.rs, vesper/src/x86.ves) against the seed and frozen corpus ----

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
        if let Some(insn) = check_x86(bitness, &bytes, ip) {
            valid += 1;
            digest.update(&[insn.len, insn.flow as u8, u8::from(insn.far)]);
            digest.update(&insn.target.to_le_bytes());
        } else {
            digest.update(&[0]);
        }
    }
    // Frozen answers from iced-x86 1.21.0 (no options), including invalid
    // instructions. Keep an independent check even when the seed and the
    // Vesper decoder consult the same opcode tables.
    const ICED_1_21_DIGEST: &str =
        "e978092af06c39413e7245e52d14a445b2f2cc5c9495f161a244a8bbe5798026";
    assert_eq!(digest.finalize().to_hex().as_str(), ICED_1_21_DIGEST);
    assert!(valid > X86_CASES / 4 && valid < X86_CASES, "{valid} valid");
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

/// Frozen iced-x86 1.21.0 answers for one glibc .text, with no decoder
/// options. Hash the same record format as the randomized differential.
/// The input is supplied separately to avoid redistributing a system DSO.
#[test]
#[ignore = "set VESPER_CHRONO_LIBC to the recorded x86-64 libc ELF image"]
fn x86_decoder_matches_iced_on_libc() {
    const TEXT_DIGEST: &str = "587ac2922b5f3cd54eb773d443e3c2b76e7bc752aef9f695d038f76be22ad714";
    const ICED_DIGEST: &str = "59455547e0e8eb238b3972fefdf8917200eecce37a975695103b20a32825e506";
    const TEXT_BASE: u64 = 0x287c0;
    const INSTRUCTIONS: usize = 392_444;
    const BITNESS: u32 = 64;
    let path = std::env::var_os("VESPER_CHRONO_LIBC").expect("VESPER_CHRONO_LIBC is required");
    let image = std::fs::read(path).unwrap();
    let (base, text) = elf_text(&image).expect("expected ELF64 with a .text section");
    assert_eq!(base, TEXT_BASE);
    assert_eq!(
        blake3::hash(text).to_hex().as_str(),
        TEXT_DIGEST,
        "wrong libc image"
    );
    let mut digest = blake3::Hasher::new();
    let mut at = 0;
    for _ in 0..INSTRUCTIONS {
        let bytes = &text[at..(at + MAX_INSN_LEN).min(text.len())];
        let insn =
            check_x86(BITNESS, bytes, base + at as u64).expect("iced decoded this instruction");
        digest.update(&[insn.len, insn.flow as u8, u8::from(insn.far)]);
        digest.update(&insn.target.to_le_bytes());
        at += usize::from(insn.len);
    }
    assert_eq!(at, text.len());
    assert_eq!(digest.finalize().to_hex().as_str(), ICED_DIGEST);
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
