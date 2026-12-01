//! The Vesper pool policy against the Rust reference: exhaustive over small
//! inputs, plus random and boundary values over the full range.
use super::{port, reference};
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SMALL_LIMIT: u64 = 300;
const MAX_WORKERS: u64 = 40;
const RANDOM_CASES: u64 = 20_000;
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX2: u64 = 0x94d0_49bb_1331_11eb;
const FIRST_MIX_SHIFT: u32 = 30;
const SECOND_MIX_SHIFT: u32 = 27;
const FINAL_MIX_SHIFT: u32 = 31;
const MAX_REPORTED: u64 = 5;
const BOUNDARIES: [u64; 8] = [0, 1, 2, 60, 61, 62, u64::MAX - 1, u64::MAX];

struct Counter {
    differences: u64,
    cases: u64,
}

impl Counter {
    fn check<T: PartialEq + std::fmt::Debug>(&mut self, what: &str, input: String, a: T, b: T) {
        self.cases += 1;
        if a != b {
            self.differences += 1;
            if self.differences <= MAX_REPORTED {
                eprintln!("{what}({input}): Rust {a:?}, Vesper {b:?}");
            }
        }
    }
    fn ticks(&mut self, ticks: u64) {
        let input = format!("{ticks}");
        self.check(
            "serve_injector_first",
            input.clone(),
            reference::serve_injector_first(ticks),
            port::serve_injector_first(ticks),
        );
        self.check(
            "pinned_first",
            input,
            reference::pinned_first(ticks),
            port::pinned_first(ticks),
        );
    }
    fn len(&mut self, len: u64) {
        self.check(
            "steal_extra",
            format!("{len}"),
            reference::steal_extra(len),
            port::steal_extra(len),
        );
    }
    fn victim(&mut self, start: u64, k: u64, workers: u64) {
        self.check(
            "steal_victim",
            format!("{start}, {k}, {workers}"),
            reference::steal_victim(start, k, workers),
            port::steal_victim(start, k, workers),
        );
    }
}

fn mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(SPLITMIX_GAMMA);
    let mut z = *state;
    z = (z ^ (z >> FIRST_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX1);
    z = (z ^ (z >> SECOND_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX2);
    z ^ (z >> FINAL_MIX_SHIFT)
}

#[test]
fn port_matches_the_rust_policy() {
    let mut c = Counter {
        differences: 0,
        cases: 0,
    };
    for n in 0..SMALL_LIMIT {
        c.ticks(n);
        c.len(n);
    }
    for streak in 0..=u32::from(u8::MAX) {
        c.check(
            "lifo_allowed",
            format!("{streak}"),
            reference::lifo_allowed(streak),
            port::lifo_allowed(streak),
        );
    }
    for start in 0..MAX_WORKERS {
        for workers in 1..=MAX_WORKERS {
            for k in 0..workers {
                c.victim(start, k, workers);
            }
        }
    }
    let mut state = 1u64;
    for _ in 0..RANDOM_CASES {
        let ticks = mix(&mut state);
        c.ticks(ticks);
        c.len(mix(&mut state));
        let streak = mix(&mut state) as u32;
        c.check(
            "lifo_allowed",
            format!("{streak}"),
            reference::lifo_allowed(streak),
            port::lifo_allowed(streak),
        );
        let workers = 1 + mix(&mut state) % MAX_WORKERS;
        c.victim(mix(&mut state), mix(&mut state) % workers, workers);
    }
    for &b in &BOUNDARIES {
        c.ticks(b);
        c.len(b);
        c.victim(b, b % MAX_WORKERS, MAX_WORKERS);
        c.victim(b, 1, 1);
    }
    println!(
        "flip-gate differential differences={} cases={}",
        c.differences, c.cases
    );
    assert_eq!(c.differences, 0, "the Vesper policy differs from Rust");
}

const BENCH_PICKS: u64 = 1000;
const BENCH_WORKERS: u64 = 8;
const BENCH_QUEUE: u64 = 100;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// The worker pick pattern: the three source decisions, and now and then a
/// steal's victim walk and batch size.
macro_rules! picks {
    ($policy:ident) => {{
        let mut sum = 0u64;
        for ticks in 1..=BENCH_PICKS {
            sum += u64::from($policy::serve_injector_first(ticks));
            sum += u64::from($policy::lifo_allowed((ticks % 5) as u32));
            sum += u64::from($policy::pinned_first(ticks));
            if ticks % 8 == 0 {
                for k in 0..BENCH_WORKERS {
                    sum += $policy::steal_victim(ticks, k, BENCH_WORKERS);
                }
                sum += $policy::steal_extra(BENCH_QUEUE + ticks);
            }
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    picks!(reference)
}

fn port_cycle() -> u64 {
    picks!(port)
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
fn abba_pool_policy() {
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
    println!("flip-gate pairs pool_policy {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_policy: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
