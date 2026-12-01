//! The Vesper frame stack against the Rust reference: random operation
//! sequences must agree on every result, error and observable counter.
use super::reference::FrameStack as Reference;
use super::{Address, FrameError, FrameId, port::FrameStack as Port};
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 4000;
const STEPS: u64 = 60;
const SEGMENT_SIZES: [usize; 5] = [1, 8, 16, 64, 256];
const MAX_FRAME_BYTES: u64 = 100;
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX2: u64 = 0x94d0_49bb_1331_11eb;
const FIRST_MIX_SHIFT: u32 = 30;
const SECOND_MIX_SHIFT: u32 = 27;
const FINAL_MIX_SHIFT: u32 = 31;
const OPERATIONS: u64 = 10;
const ADDRESS_SPREAD: u64 = 120;
const STALE_ID_PROBES: u64 = 4;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SPLITMIX_GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> FIRST_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX1);
        z = (z ^ (z >> SECOND_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX2);
        z ^ (z >> FINAL_MIX_SHIFT)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn pick(rng: &mut Rng, ids: &[FrameId], offset_limit: u64) -> Address {
    let frame = if ids.is_empty() || rng.below(STALE_ID_PROBES) == 0 {
        FrameId(rng.below(ADDRESS_SPREAD))
    } else {
        ids[rng.below(ids.len() as u64) as usize]
    };
    Address {
        frame,
        offset: rng.below(offset_limit) as u32,
    }
}

fn same<T: PartialEq + std::fmt::Debug>(
    a: Result<T, FrameError>,
    b: Result<T, FrameError>,
    what: &str,
    seed: u64,
    step: u64,
) {
    assert_eq!(a, b, "{what} diverged (sequence {seed}, step {step})");
}

#[test]
fn port_matches_the_rust_frame_stack() {
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let size = SEGMENT_SIZES[rng.below(SEGMENT_SIZES.len() as u64) as usize];
        let mut a = Reference::new(size).unwrap();
        let mut b = Port::new(size).unwrap();
        let mut ids: Vec<FrameId> = Vec::new();
        for step in 0..STEPS {
            match rng.below(OPERATIONS) {
                0 | 1 => {
                    let len = rng.below(MAX_FRAME_BYTES) as u32;
                    let (x, y) = (a.push(len), b.push(len));
                    same(x, y, "push", seed, step);
                    if let Ok(id) = x {
                        ids.push(id);
                    }
                }
                2 => {
                    let id = if rng.below(STALE_ID_PROBES) == 0 || ids.is_empty() {
                        FrameId(rng.below(ADDRESS_SPREAD))
                    } else {
                        *ids.last().unwrap()
                    };
                    let (x, y) = (a.pop(id), b.pop(id));
                    same(x.clone(), y, "pop", seed, step);
                    if x.is_ok() {
                        ids.pop();
                    }
                }
                3 => {
                    let at = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    let len = rng.below(MAX_FRAME_BYTES) as usize;
                    same(a.read(at, len), b.read(at, len), "read", seed, step);
                }
                4 => {
                    let at = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    let len = rng.below(MAX_FRAME_BYTES) as usize;
                    let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                    same(
                        a.write(at, &bytes),
                        b.write(at, &bytes),
                        "write",
                        seed,
                        step,
                    );
                }
                5 => {
                    let at = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    same(a.read_word(at), b.read_word(at), "read_word", seed, step);
                }
                6 => {
                    let at = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    let v = rng.next();
                    same(
                        a.write_word(at, v),
                        b.write_word(at, v),
                        "write_word",
                        seed,
                        step,
                    );
                }
                7 => {
                    let at = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    let to = pick(&mut rng, &ids, MAX_FRAME_BYTES);
                    same(
                        a.write_address(at, to),
                        b.write_address(at, to),
                        "write_address",
                        seed,
                        step,
                    );
                    same(
                        a.read_address(at),
                        b.read_address(at),
                        "read_address",
                        seed,
                        step,
                    );
                }
                8 => same(a.relocate(), b.relocate(), "relocate", seed, step),
                _ => {
                    let bits = rng.below(ADDRESS_SPREAD);
                    same(a.live_id(bits), b.live_id(bits), "live_id", seed, step);
                }
            }
            assert_eq!(a.depth(), b.depth(), "depth (sequence {seed}, step {step})");
            assert_eq!(a.bytes(), b.bytes(), "bytes (sequence {seed}, step {step})");
            assert_eq!(
                a.segments(),
                b.segments(),
                "segments (sequence {seed}, step {step})"
            );
        }
    }
}

#[test]
fn invalid_segment_sizes_agree() {
    for size in [0usize, u32::MAX as usize, u32::MAX as usize + 1, usize::MAX] {
        assert_eq!(
            Reference::new(size).err(),
            Port::new(size).err(),
            "segment size {size}"
        );
    }
}

const BENCH_SEGMENT_BYTES: usize = 4096;
const BENCH_FRAME_BYTES: u32 = 96;
const BENCH_WORDS_PER_FRAME: u32 = 12;
const BENCH_CYCLES: u64 = 200;
const BENCH_RELOCATE_EVERY: u64 = 50;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// The gate's bar: 1.50x Rust, in basis points of regression.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;
const WORD_BYTES: u32 = 8;

/// The fiber park/resume pattern: push a frame, fill it with words, read it
/// back, pop it, and now and then relocate the whole stack.
macro_rules! frame_cycle {
    ($stack:expr) => {{
        let mut stack = $stack;
        let mut sum = 0u64;
        for cycle in 0..BENCH_CYCLES {
            let id = stack.push(BENCH_FRAME_BYTES).unwrap();
            for w in 0..BENCH_WORDS_PER_FRAME {
                let at = Address {
                    frame: id,
                    offset: w * WORD_BYTES,
                };
                stack.write_word(at, cycle ^ u64::from(w)).unwrap();
            }
            for w in 0..BENCH_WORDS_PER_FRAME {
                let at = Address {
                    frame: id,
                    offset: w * WORD_BYTES,
                };
                sum = sum.wrapping_add(stack.read_word(at).unwrap());
            }
            if cycle % BENCH_RELOCATE_EVERY == 0 {
                stack.relocate().unwrap();
            }
            sum = sum.wrapping_add(stack.pop(id).unwrap().len() as u64);
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    frame_cycle!(Reference::new(BENCH_SEGMENT_BYTES).unwrap())
}

fn port_cycle() -> u64 {
    frame_cycle!(Port::new(BENCH_SEGMENT_BYTES).unwrap())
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

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_frames() {
    assert_eq!(rust_cycle(), port_cycle());
    let run = RunConfig {
        epochs: BENCH_EPOCHS,
        warmup_epochs: BENCH_WARMUP_EPOCHS,
        operations_per_window: BENCH_OPERATIONS_PER_WINDOW,
        max_total_calls: BENCH_MAX_TOTAL_CALLS,
        max_elapsed_nanos: BENCH_MAX_ELAPSED_NANOS,
        layout_seed: 1,
    };
    let report = run_abba(
        run,
        &mut Arm(|| black_box(rust_cycle())),
        &mut Arm(|| black_box(port_cycle())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs frames {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "frames: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
