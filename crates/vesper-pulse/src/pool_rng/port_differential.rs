//! The Vesper Rng against the Rust reference: every stream must agree.
use super::port::Rng as Port;
use super::reference::Rng as Reference;
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEEDS: u64 = 4000;
const STREAMS: u64 = 4;
const DRAWS: usize = 64;
const BOUNDS: [usize; 8] = [1, 2, 3, 7, 16, 100, 1024, usize::MAX];
const SEED_SPREAD: u64 = 0x0123_4567_89AB_CDEF;

#[test]
fn port_matches_the_rust_rng() {
    let mut differences = 0u64;
    let mut cases = 0u64;
    for i in 0..SEEDS {
        let seed = i.wrapping_mul(SEED_SPREAD);
        for stream in 0..STREAMS {
            let mut a = Reference::new(seed, stream);
            let mut b = Port::new(seed, stream);
            for d in 0..DRAWS {
                cases += 1;
                let (x, y) = if d % 2 == 0 {
                    (a.next() as usize, b.next() as usize)
                } else {
                    let n = BOUNDS[d % BOUNDS.len()];
                    (a.below(n), b.below(n))
                };
                if x != y {
                    differences += 1;
                    if differences <= 5 {
                        eprintln!("seed {seed} stream {stream} draw {d}: {x} vs {y}");
                    }
                }
            }
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "the Vesper Rng differs from the Rust Rng");
}

const BENCH_DRAWS: u64 = 2000;
const BENCH_WORKERS: usize = 8;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// The pool's pattern: pick a steal start among the workers, over and over.
macro_rules! steal_picks {
    ($rng:expr) => {{
        let mut rng = $rng;
        let mut sum = 0u64;
        for _ in 0..BENCH_DRAWS {
            sum = sum.wrapping_add(rng.below(BENCH_WORKERS) as u64);
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    steal_picks!(Reference::new(1, 1))
}

fn port_cycle() -> u64 {
    steal_picks!(Port::new(1, 1))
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
fn abba_pool_rng() {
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
    println!("flip-gate pairs pool_rng {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_rng: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
