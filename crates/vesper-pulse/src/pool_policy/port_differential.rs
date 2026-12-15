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
    picker: port::Picker,
    differences: u64,
    cases: u64,
}

impl Counter {
    fn pick(&mut self, ticks: u64, streak: u32) {
        let a = reference::Picker::new().pick(ticks, streak);
        let b = self.picker.pick(ticks, streak);
        self.check(
            "pick",
            format!("{ticks}, {streak}"),
            (a.injector, a.lifo, a.pinned),
            (b.injector, b.lifo, b.pinned),
        );
    }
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
            self.picker.steal_extra(len),
        );
        self.check(
            "steal_extra_scalar",
            format!("{len}"),
            reference::steal_extra(len),
            crate::port::pool_policy::steal_extra(len),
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
        picker: port::Picker::new(),
        differences: 0,
        cases: 0,
    };
    for n in 0..SMALL_LIMIT {
        for runnable in [false, true] {
            let expected = match reference::seeded_idle(runnable, n) {
                reference::IdleAction::Retry => port::IdleAction::Retry,
                reference::IdleAction::Drained => port::IdleAction::Drained,
                reference::IdleAction::Wait => port::IdleAction::Wait,
                reference::IdleAction::PollAll(us) => port::IdleAction::PollAll(us),
            };
            c.check(
                "seeded_idle",
                format!("{runnable}, {n}"),
                expected,
                port::seeded_idle(runnable, n),
            );
        }
        for workers in 1..=MAX_WORKERS {
            c.check(
                "seeded_probe_due",
                format!("{n}, {workers}"),
                reference::seeded_probe_due(n, workers),
                port::seeded_probe_due(n, workers),
            );
        }
        for streak in 0..=reference::MAX_LIFO_STREAK + 1 {
            c.pick(n, streak);
        }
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
            c.check(
                "victims",
                format!("{start}, {workers}"),
                reference::victims(start, workers).collect::<Vec<_>>(),
                c.picker.victims(start, workers).collect::<Vec<_>>(),
            );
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
        c.pick(ticks, streak);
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
        c.pick(b, 0);
        c.pick(b, u32::MAX);
        c.ticks(b);
        c.len(b);
        c.victim(b, b % MAX_WORKERS, MAX_WORKERS);
        c.victim(b, 1, 1);
    }
    // Random ticks rarely hit the injector. Test exact multiples and
    // neighbors across the word, including the last representable multiple.
    for bit in 0..u64::BITS {
        let high = u64::MAX >> bit;
        let multiple = high - high % reference::INJECTOR_PERIOD;
        for tick in [multiple.wrapping_sub(1), multiple, multiple.wrapping_add(1)] {
            c.pick(tick, 0);
        }
    }
    for workers in 0..=MAX_WORKERS {
        for start in [u64::MAX - workers, u64::MAX - 1, u64::MAX] {
            c.check(
                "victims",
                format!("{start}, {workers}"),
                reference::victims(start, workers).collect::<Vec<_>>(),
                c.picker.victims(start, workers).collect::<Vec<_>>(),
            );
        }
    }
    // Sweep both ends of the tick range for many full periods.
    let cycle = reference::INJECTOR_PERIOD * u64::from(u64::BITS);
    for tick in 0..cycle {
        c.pick(tick, reference::MAX_LIFO_STREAK);
        c.pick(u64::MAX - tick, reference::MAX_LIFO_STREAK - 1);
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
        let mut picker = $policy::Picker::new();
        for ticks in 1..=BENCH_PICKS {
            let pick = picker.pick(ticks, (ticks % 5) as u32);
            sum += u64::from(pick.injector);
            sum += u64::from(pick.lifo);
            sum += u64::from(pick.pinned);
            if ticks % 8 == 0 {
                for victim in picker.victims(ticks, BENCH_WORKERS) {
                    sum += victim;
                }
                sum += picker.steal_extra(BENCH_QUEUE + ticks);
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
    compare_cycles("pool_policy", rust_cycle, port_cycle);
}

// Pool size is a runtime choice. Exercise every starting index on both
// power-of-two and irregular rings without a constant divisor.
#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_victim_scans() {
    const RING_SIZES: [u64; 4] = [4, 7, 8, 13];
    macro_rules! scans {
        ($policy:ident) => {{
            let picker = $policy::Picker::new();
            let mut sum = 0;
            for workers in black_box(RING_SIZES) {
                for start in 0..workers {
                    for victim in picker.victims(start, workers) {
                        sum += victim;
                    }
                }
            }
            sum
        }};
    }
    compare_cycles("victim_scans", || scans!(reference), || scans!(port));
}

fn compare_cycles(name: &str, rust_cycle: impl Fn() -> u64, port_cycle: impl Fn() -> u64) {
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
    println!("flip-gate pairs {name} {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "{name}: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
