//! The Vesper pool lifecycle against the Rust reference: exhaustive over every
//! boolean and state combination and the count boundaries.
use super::{port, reference};
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

/// The pool's open bit on 64-bit targets, and the one a 32-bit target uses.
const OPEN_BITS: [u64; 2] = [1 << 63, 1 << 31];
const COUNTS: [u64; 9] = [0, 1, 2, 3, 4, 255, 1 << 31, (1 << 63) - 1, u64::MAX];
const STATES: [u64; 5] = [0, 1, 2, 3, u64::MAX];
const FAILURES: u64 = 8;
const NOTIFY_STATES: [u8; 4] = [0, 1, 2, 255];
const NOTIFY_ALPHABET: usize = NOTIFY_STATES.len();
const NOTIFY_EXHAUSTIVE_LEN: usize = 6;
const NOTIFY_RANDOM_CASES: u64 = 5_000;
const NOTIFY_RANDOM_MAX_LEN: usize = 64;
const FIRST_MIX_SHIFT: u32 = 30;
const SECOND_MIX_SHIFT: u32 = 27;
const FINAL_MIX_SHIFT: u32 = 31;
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX2: u64 = 0x94d0_49bb_1331_11eb;
const MAX_REPORTED: u64 = 5;
const FLAG_BITS: u32 = 5;
const BENCH_ROUNDS: u64 = 1000;
const BENCH_STATES: [u8; 8] = [0, 0, 0, 0, 0, 0, 2, 1];
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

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
}

#[test]
fn port_matches_the_rust_lifecycle() {
    let mut c = Counter {
        differences: 0,
        cases: 0,
    };
    for &open in &OPEN_BITS {
        for &live in &COUNTS {
            for &n in &COUNTS {
                c.check(
                    "finish_completes",
                    format!("{live}, {n}"),
                    reference::finish_completes(live, n),
                    port::finish_completes(live, n),
                );
            }
            c.check(
                "live_count",
                format!("{live}, {open}"),
                reference::live_count(live, open),
                port::live_count(live, open),
            );
            for started in [false, true] {
                c.check(
                    "reserve_allowed",
                    format!("{live}, {started}"),
                    reference::reserve_allowed(live, started),
                    port::reserve_allowed(live, started),
                );
                c.check(
                    "close_completes",
                    format!("{live}, {open}, {started}"),
                    reference::close_completes(live, open, started),
                    port::close_completes(live, open, started),
                );
            }
        }
        // The exact open-bit boundaries.
        for before in [open, open | 1, open - 1, 0, 1] {
            for started in [false, true] {
                c.check(
                    "close_completes",
                    format!("{before}, {open}, {started}"),
                    reference::close_completes(before, open, started),
                    port::close_completes(before, open, started),
                );
            }
        }
    }
    for &state in &STATES {
        c.check(
            "wake_action",
            format!("{state}"),
            reference::wake_action(state),
            port::wake_action(state),
        );
    }
    for io in [false, true] {
        c.check(
            "park_timeout_ms",
            format!("{io}"),
            reference::park_timeout_ms(io),
            port::park_timeout_ms(io),
        );
    }
    for bits in 0..(1u32 << FLAG_BITS) {
        let f = |i: u32| bits & (1 << i) != 0;
        c.check(
            "should_wake",
            format!("{bits:05b}"),
            reference::should_wake(f(0), f(1), f(2), f(3), f(4)),
            port::should_wake(f(0), f(1), f(2), f(3), f(4)),
        );
    }
    for failures in (0..FAILURES).chain([u64::MAX]) {
        c.check(
            "poll_failures_exhausted",
            format!("{failures}"),
            reference::poll_failures_exhausted(failures),
            port::poll_failures_exhausted(failures),
        );
    }
    notify_cases(&mut c);
    println!(
        "flip-gate differential differences={} cases={}",
        c.differences, c.cases
    );
    assert_eq!(c.differences, 0, "the Vesper lifecycle differs from Rust");
}

/// Every state vector up to NOTIFY_EXHAUSTIVE_LEN long over the three states, plus
/// unknown bytes, then random longer ones.
fn notify_cases(c: &mut Counter) {
    let mut check = |states: &[u8]| {
        c.check(
            "notify_target",
            format!("{states:?}"),
            reference::notify_target(states),
            port::notify_target(states),
        );
    };
    check(&[]);
    for len in 1..=NOTIFY_EXHAUSTIVE_LEN {
        for code in 0..NOTIFY_ALPHABET.pow(len as u32) {
            let states: Vec<u8> = (0..len)
                .map(|i| NOTIFY_STATES[(code / NOTIFY_ALPHABET.pow(i as u32)) % NOTIFY_ALPHABET])
                .collect();
            check(&states);
        }
    }
    let mut state = 1u64;
    for _ in 0..NOTIFY_RANDOM_CASES {
        let len = 1 + (mix(&mut state) as usize) % NOTIFY_RANDOM_MAX_LEN;
        let states: Vec<u8> = (0..len)
            .map(|_| NOTIFY_STATES[(mix(&mut state) as usize) % NOTIFY_ALPHABET])
            .collect();
        check(&states);
    }
}

fn mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(SPLITMIX_GAMMA);
    let mut z = *state;
    z = (z ^ (z >> FIRST_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX1);
    z = (z ^ (z >> SECOND_MIX_SHIFT)).wrapping_mul(SPLITMIX_MIX2);
    z ^ (z >> FINAL_MIX_SHIFT)
}

/// A worker's wake and park path: the wake action, the park timeout, the
/// should-wake test, and now and then a live-count transition.
macro_rules! rounds {
    ($life:ident) => {{
        let open = 1u64 << 63;
        let mut sum = 0u64;
        for i in 1..=BENCH_ROUNDS {
            sum += $life::wake_action(i % 3);
            sum += $life::park_timeout_ms(i % 2 == 0);
            sum += u64::from($life::should_wake(
                i % 7 == 0,
                i % 5 == 0,
                i % 3 == 0,
                i % 2 == 0,
                i % 11 == 0,
            ));
            if i % 8 == 0 {
                sum += u64::from($life::reserve_allowed(i % 4, i % 3 != 0));
                sum += u64::from($life::finish_completes(i % 4, 1 + i % 2));
                sum += u64::from($life::close_completes(open | (i % 3), open, true));
                sum += $life::live_count(open | i, open);
                sum += $life::notify_target(&BENCH_STATES);
            }
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    rounds!(reference)
}

fn port_cycle() -> u64 {
    rounds!(port)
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
fn abba_pool_lifecycle() {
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
    println!("flip-gate pairs pool_lifecycle {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_lifecycle: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
