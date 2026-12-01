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
    flag_sequences(&mut c);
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
        let flags = $life::PoolFlags::new();
        flags.set_open();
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
                sum += u64::from(flags.reserve());
                sum += u64::from(flags.finish(1));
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

const FLAG_SEQUENCES: u64 = 3_000;
const FLAG_SEQUENCE_STEPS: usize = 40;
const FLAG_OPERATIONS: u64 = 14;
const FLAG_MAX_FINISH: u64 = 4;
const STRESS_THREADS: usize = 4;
const STRESS_ROUNDS: u64 = 20_000;
const STRESS_REPEATS: usize = 20;

/// Every observable of a `PoolFlags`, so two of them can be compared whole.
macro_rules! observe {
    ($f:expr) => {
        (
            $f.live_count(),
            $f.done(),
            $f.cancelled(),
            $f.started(),
            $f.parked(),
        )
    };
}

/// Random operation sequences over both implementations, comparing every
/// result and the whole observable state after each step.
fn flag_sequences(c: &mut Counter) {
    let mut state = 7u64;
    for _ in 0..FLAG_SEQUENCES {
        let rust = reference::PoolFlags::new();
        let vesper = port::PoolFlags::new();
        for step in 0..FLAG_SEQUENCE_STEPS {
            let op = mix(&mut state) % FLAG_OPERATIONS;
            let n = 1 + mix(&mut state) % FLAG_MAX_FINISH;
            let (a, b): (u64, u64) = match op {
                0 => (u64::from(rust.reserve()), u64::from(vesper.reserve())),
                1 => (u64::from(rust.finish(n)), u64::from(vesper.finish(n))),
                2 => (u64::from(rust.finish(0)), u64::from(vesper.finish(0))),
                3 => (u64::from(rust.close_open()), u64::from(vesper.close_open())),
                4 => {
                    rust.set_open();
                    vesper.set_open();
                    (0, 0)
                }
                5 => {
                    rust.clear_open();
                    vesper.clear_open();
                    (0, 0)
                }
                6 => {
                    rust.begin();
                    vesper.begin();
                    (0, 0)
                }
                7 => {
                    rust.reset();
                    vesper.reset();
                    (0, 0)
                }
                8 => {
                    rust.set_done();
                    vesper.set_done();
                    (0, 0)
                }
                9 => {
                    rust.set_cancelled();
                    vesper.set_cancelled();
                    (0, 0)
                }
                10 => {
                    rust.parked_add();
                    vesper.parked_add();
                    (0, 0)
                }
                11 => {
                    // Only subtract what was added, as the pool does.
                    if rust.parked() > 0 {
                        rust.parked_sub();
                    }
                    if vesper.parked() > 0 {
                        vesper.parked_sub();
                    }
                    (0, 0)
                }
                12 => (u64::from(rust.started()), u64::from(vesper.started())),
                _ => (rust.live_count(), vesper.live_count()),
            };
            c.check("flags op", format!("op {op} step {step}"), a, b);
            c.check(
                "flags state",
                format!("op {op} step {step}"),
                observe!(rust),
                observe!(vesper),
            );
            // `live` never goes below zero in the pool: stop a sequence that
            // retired more fibers than it reserved.
            if rust.live_count() > u64::MAX / 2 {
                break;
            }
        }
    }
}

/// The Vesper reservation protocol under real threads: each thread reserves
/// and retires fibers while the main thread holds one; exactly one finish
/// ends the run, and the count returns to zero.
#[test]
fn threaded_reserve_and_finish_end_the_run_exactly_once() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    for _ in 0..STRESS_REPEATS {
        let flags = Arc::new(port::PoolFlags::new());
        let ended = Arc::new(AtomicU64::new(0));
        assert!(flags.reserve());
        flags.begin();
        let workers: Vec<_> = (0..STRESS_THREADS)
            .map(|_| {
                let flags = flags.clone();
                let ended = ended.clone();
                std::thread::spawn(move || {
                    for _ in 0..STRESS_ROUNDS {
                        if flags.reserve() && flags.finish(1) {
                            ended.fetch_add(1, SeqCst);
                        }
                    }
                })
            })
            .collect();
        if flags.finish(1) {
            ended.fetch_add(1, SeqCst);
        }
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(ended.load(SeqCst), 1, "the run ended once");
        assert!(flags.done());
        assert_eq!(flags.live_count(), 0);
        assert!(!flags.reserve(), "a drained started pool refuses spawns");
    }
}

/// A pool held open ends only when closed, and only once, however spawns race
/// with the close.
#[test]
fn threaded_close_races_with_spawns() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicU64, Ordering::SeqCst};
    for _ in 0..STRESS_REPEATS {
        let flags = Arc::new(port::PoolFlags::new());
        let ended = Arc::new(AtomicU64::new(0));
        flags.set_open();
        flags.begin();
        assert!(!flags.done(), "an open pool with no fiber keeps running");
        let workers: Vec<_> = (0..STRESS_THREADS)
            .map(|_| {
                let flags = flags.clone();
                let ended = ended.clone();
                std::thread::spawn(move || {
                    for _ in 0..STRESS_ROUNDS {
                        if flags.reserve() && flags.finish(1) {
                            ended.fetch_add(1, SeqCst);
                        }
                    }
                })
            })
            .collect();
        if flags.close_open() {
            ended.fetch_add(1, SeqCst);
        }
        for w in workers {
            w.join().unwrap();
        }
        assert_eq!(ended.load(SeqCst), 1, "the run ended once");
        assert!(flags.done());
        assert_eq!(flags.live_count(), 0);
    }
}
