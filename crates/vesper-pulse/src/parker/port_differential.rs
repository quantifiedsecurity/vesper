//! The futex parker (system calls made from Vesper) against the Condvar one,
//! under real threads: no lost wake-up, a changed epoch returns at once, a
//! timeout times out, and a ping-pong between two threads is the same.
use super::{Park, port::Parker as Port, reference::Parker as Reference};
use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicU32, AtomicUsize, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const ITERATIONS: usize = 1500;
const SLEEPERS: usize = 4;
// A sleeper that is never woken would wait this long; waking in under a
// fraction of it is what "no lost wake-up" means.
const SAFETY_TIMEOUT: Duration = Duration::from_secs(5);
const WAKE_DEADLINE: Duration = Duration::from_secs(2);
const SHORT_TIMEOUT: Duration = Duration::from_millis(20);
const TIMEOUT_SLACK: Duration = Duration::from_millis(500);
const MAX_REPORTED: u64 = 5;

struct Tally {
    differences: u64,
    cases: u64,
}

impl Tally {
    fn check(&mut self, what: &str, ok: bool, detail: impl FnOnce() -> String) {
        self.cases += 1;
        if !ok {
            self.differences += 1;
            if self.differences <= MAX_REPORTED {
                eprintln!("{what}: {}", detail());
            }
        }
    }
}

/// `SLEEPERS` threads read the epoch, tell the waker they are about to
/// sleep, and wait; the waker wakes them. Returns how many did not return
/// within the deadline.
fn lost_wakeups<P: Park + Send + Sync + 'static>() -> usize {
    let parker = Arc::new(P::new());
    let ready = Arc::new(AtomicUsize::new(0));
    let woken = Arc::new(AtomicUsize::new(0));
    let handles: Vec<_> = (0..SLEEPERS)
        .map(|_| {
            let (parker, ready, woken) = (parker.clone(), ready.clone(), woken.clone());
            thread::spawn(move || {
                let seen = parker.epoch();
                ready.fetch_add(1, SeqCst);
                parker.wait(seen, SAFETY_TIMEOUT);
                woken.fetch_add(1, SeqCst);
            })
        })
        .collect();
    while ready.load(SeqCst) < SLEEPERS {
        thread::yield_now();
    }
    // The sleepers may or may not be asleep yet; the epoch protocol must
    // wake them either way.
    parker.wake_all();
    let start = Instant::now();
    while woken.load(SeqCst) < SLEEPERS && start.elapsed() < WAKE_DEADLINE {
        thread::yield_now();
    }
    let missed = SLEEPERS - woken.load(SeqCst);
    if missed > 0 {
        // Release them so the test can finish.
        parker.wake_all();
    }
    for h in handles {
        h.join().expect("a sleeper panicked");
    }
    missed
}

fn changed_epoch_returns_at_once<P: Park>() -> bool {
    let parker = P::new();
    let seen = parker.epoch();
    parker.wake_all();
    let start = Instant::now();
    parker.wait(seen, SAFETY_TIMEOUT);
    start.elapsed() < WAKE_DEADLINE
}

fn timeout_is_honoured<P: Park>() -> bool {
    let parker = P::new();
    let seen = parker.epoch();
    let start = Instant::now();
    parker.wait(seen, SHORT_TIMEOUT);
    let waited = start.elapsed();
    waited >= SHORT_TIMEOUT / 2 && waited < SHORT_TIMEOUT + TIMEOUT_SLACK
}

#[test]
fn futex_parker_matches_the_condvar_parker() {
    let mut t = Tally {
        differences: 0,
        cases: 0,
    };
    for i in 0..ITERATIONS {
        let (a, b) = (lost_wakeups::<Reference>(), lost_wakeups::<Port>());
        t.check("lost wake-ups", a == 0 && b == 0, || {
            format!("iteration {i}: Condvar missed {a}, futex missed {b}")
        });
    }
    for _ in 0..ITERATIONS {
        t.check(
            "changed epoch",
            changed_epoch_returns_at_once::<Reference>() == changed_epoch_returns_at_once::<Port>(),
            || "one parker slept through a changed epoch".into(),
        );
    }
    for _ in 0..10 {
        t.check(
            "timeout",
            timeout_is_honoured::<Reference>() == timeout_is_honoured::<Port>(),
            || "timeout behaviour differs".into(),
        );
    }
    println!(
        "flip-gate differential differences={} cases={}",
        t.differences, t.cases
    );
    assert_eq!(
        t.differences, 0,
        "the futex parker differs from the Condvar one"
    );
}

const PINGS: u32 = 300;
const POLL: Duration = Duration::from_millis(100);
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 4;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// Wait until `turn` holds `want`, sleeping on the parker.
fn await_turn<P: Park>(parker: &P, turn: &AtomicU32, want: u32) {
    loop {
        let seen = parker.epoch();
        if turn.load(SeqCst) == want {
            return;
        }
        parker.wait(seen, POLL);
    }
}

/// Two threads hand a turn back and forth `PINGS` times, each sleeping on the
/// parker until it is its turn.
fn ping_pong<P: Park + Send + Sync + 'static>() -> u64 {
    let parker = Arc::new(P::new());
    let turn = Arc::new(AtomicU32::new(0));
    let other = {
        let (parker, turn) = (parker.clone(), turn.clone());
        thread::spawn(move || {
            for _ in 0..PINGS {
                await_turn(&*parker, &turn, 1);
                turn.store(0, SeqCst);
                parker.wake_all();
            }
        })
    };
    for _ in 0..PINGS {
        turn.store(1, SeqCst);
        parker.wake_all();
        await_turn(&*parker, &turn, 0);
    }
    other.join().expect("the other thread panicked");
    u64::from(PINGS)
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
fn abba_parker() {
    assert_eq!(ping_pong::<Reference>(), ping_pong::<Port>());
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
        &mut Arm(|| black_box(ping_pong::<Reference>())),
        &mut Arm(|| black_box(ping_pong::<Port>())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs parker {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "parker: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
