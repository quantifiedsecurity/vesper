//! The Vesper ring against the Rust mutex queue (random operation sequences,
//! including pushes past the ring's capacity), and the ring under threads (every
//! value handed out exactly once, many iterations).
use super::{
    port::{Deque as Port, LifoSlot as PortSlot, RING_CAPACITY},
    reference::LifoSlot as ReferenceSlot,
};
use crate::pool_queue::Queue as Reference;
use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    thread,
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 600;
const STEPS: u64 = 600;
const OPERATIONS: u64 = 8;
const PUSH_WEIGHT: u64 = 4;
const POP_WEIGHT: u64 = 6;
const MAX_STEAL_LIMIT: u64 = 40;
/// Sequences that run only pushes first, so the ring fills and spills.
const SPILL_EVERY: u64 = 3;
const SPILL_PUSHES: u64 = RING_CAPACITY + RING_CAPACITY / 2;
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX2: u64 = 0x94d0_49bb_1331_11eb;
const FIRST_MIX_SHIFT: u32 = 30;
const SECOND_MIX_SHIFT: u32 = 27;
const FINAL_MIX_SHIFT: u32 = 31;
const MAX_REPORTED: u64 = 5;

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

#[test]
fn port_matches_the_rust_queue() {
    let mut differences = 0u64;
    let mut cases = 0u64;
    let mut report = |what: &str, seed: u64, step: u64, a: String, b: String| {
        differences += 1;
        if differences <= MAX_REPORTED {
            eprintln!("{what} (sequence {seed}, step {step}): Rust {a}, Vesper {b}");
        }
    };
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let a: Reference<u64> = Reference::new();
        let b: Port<u64> = Port::new();
        let (a_dest, b_dest): (Reference<u64>, Port<u64>) = (Reference::new(), Port::new());
        if seed % SPILL_EVERY == 0 {
            for _ in 0..SPILL_PUSHES {
                let v = rng.next();
                a.push(v);
                b.push(v);
            }
        }
        for step in 0..STEPS {
            cases += 1;
            let op = rng.below(OPERATIONS);
            if op < PUSH_WEIGHT {
                let v = rng.next();
                a.push(v);
                b.push(v);
            } else if op < POP_WEIGHT {
                let (x, y) = (a.pop(), b.pop());
                if x != y {
                    report("pop", seed, step, format!("{x:?}"), format!("{y:?}"));
                }
            } else {
                let limit = 1 + rng.below(MAX_STEAL_LIMIT) as usize;
                let (x, y) = (
                    a.steal_batch_with_limit_and_pop(&a_dest, limit),
                    b.steal_batch_with_limit_and_pop(&b_dest, limit),
                );
                if x != y {
                    report("steal", seed, step, format!("{x:?}"), format!("{y:?}"));
                }
                // The batch moved to the thief's own queue comes out in order.
                loop {
                    let (x, y) = (a_dest.pop(), b_dest.pop());
                    if x != y {
                        report("dest pop", seed, step, format!("{x:?}"), format!("{y:?}"));
                    }
                    if x.is_none() || y.is_none() {
                        break;
                    }
                }
            }
            if a.len() != b.len() {
                report("len", seed, step, a.len().to_string(), b.len().to_string());
            }
        }
        loop {
            cases += 1;
            let (x, y) = (a.pop(), b.pop());
            if x != y {
                report("final pop", seed, 0, format!("{x:?}"), format!("{y:?}"));
            }
            if x.is_none() || y.is_none() {
                break;
            }
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(
        differences, 0,
        "the Vesper ring differs from the Rust queue"
    );
}

const STRESS_QUEUES: usize = 4;
const STRESS_VALUES_PER_QUEUE: usize = 6000;
const STRESS_ITERATIONS: usize = 30;
const STRESS_STEAL_LIMIT: usize = 16;
const STRESS_POP_ONE_IN: u64 = 3;

/// Owners push and pop at their own ring while thieves steal batches from
/// every ring into their own; pushes outrun the ring's capacity, so the
/// overflow is exercised too. Every value must be handed out exactly once.
#[test]
fn threads_hand_out_every_value_once() {
    for iteration in 0..STRESS_ITERATIONS {
        let queues: Vec<Port<usize>> = (0..STRESS_QUEUES).map(|_| Port::new()).collect();
        let total = STRESS_QUEUES * STRESS_VALUES_PER_QUEUE;
        let taken = Arc::new(AtomicUsize::new(0));
        let seen: Arc<Vec<AtomicUsize>> =
            Arc::new((0..total).map(|_| AtomicUsize::new(0)).collect());
        let handles: Vec<_> = (0..STRESS_QUEUES)
            .map(|me| {
                let queues = queues.clone();
                let taken = taken.clone();
                let seen = seen.clone();
                thread::spawn(move || {
                    let mine = queues[me].clone();
                    let mut rng = Rng((iteration * STRESS_QUEUES + me) as u64);
                    let record = |v: usize| {
                        seen[v].fetch_add(1, SeqCst);
                        taken.fetch_add(1, SeqCst);
                    };
                    for k in 0..STRESS_VALUES_PER_QUEUE {
                        mine.push(me * STRESS_VALUES_PER_QUEUE + k);
                        if rng.below(STRESS_POP_ONE_IN) == 0
                            && let Some(v) = mine.pop()
                        {
                            record(v);
                        }
                    }
                    while taken.load(SeqCst) < total {
                        if let Some(v) = mine.pop() {
                            record(v);
                            continue;
                        }
                        let victim = rng.below(STRESS_QUEUES as u64) as usize;
                        if victim != me
                            && let Some(v) = queues[victim]
                                .steal_batch_with_limit_and_pop(&mine, STRESS_STEAL_LIMIT)
                        {
                            record(v);
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("a stress thread panicked");
        }
        for (v, n) in seen.iter().enumerate() {
            assert_eq!(
                n.load(SeqCst),
                1,
                "value {v} handed out wrongly (iteration {iteration})"
            );
        }
        assert!(queues.iter().all(Port::is_empty), "values left behind");
    }
}

/// Dropping a deque frees every value still queued, in the ring and the
/// overflow.
#[test]
fn dropping_a_deque_drops_its_values() {
    let live = Arc::new(AtomicUsize::new(0));
    struct Guard(Arc<AtomicUsize>);
    impl Drop for Guard {
        fn drop(&mut self) {
            self.0.fetch_add(1, SeqCst);
        }
    }
    let pushed = SPILL_PUSHES as usize;
    {
        let d: Port<Guard> = Port::new();
        for _ in 0..pushed {
            d.push(Guard(live.clone()));
        }
        assert_eq!(live.load(SeqCst), 0);
    }
    assert_eq!(live.load(SeqCst), pushed);
}

const BENCH_FIBERS: u64 = 500;
const BENCH_STEAL_LIMIT: usize = 16;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// The run queue's pattern: fibers pushed, the rest stolen in batches by
/// another queue and popped there.
macro_rules! queue_cycle {
    ($queue:ident) => {{
        let owner: $queue<u64> = $queue::new();
        let thief: $queue<u64> = $queue::new();
        let mut sum = 0u64;
        for v in 0..BENCH_FIBERS {
            owner.push(v);
        }
        while let Some(v) = owner.steal_batch_with_limit_and_pop(&thief, BENCH_STEAL_LIMIT) {
            sum = sum.wrapping_add(v);
            while let Some(w) = thief.pop() {
                sum = sum.wrapping_add(w);
            }
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    queue_cycle!(Reference)
}

fn port_cycle() -> u64 {
    queue_cycle!(Port)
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
fn abba_pool_deque() {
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
    println!("flip-gate pairs pool_deque {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_deque: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}

const SLOT_SEQUENCES: u64 = 2000;
const SLOT_STEPS: u64 = 60;
const SLOT_STRESS_THREADS: usize = 4;
const SLOT_STRESS_ROUNDS: usize = 20_000;
const SLOT_STRESS_REPEATS: usize = 10;

/// Random put / take / is_full sequences against the Rust mutex slot.
#[test]
fn lifo_slot_matches_the_rust_slot() {
    let mut differences = 0u64;
    let mut cases = 0u64;
    for seed in 0..SLOT_SEQUENCES {
        let mut rng = Rng(seed);
        let a: ReferenceSlot<u64> = ReferenceSlot::new();
        let b: PortSlot<u64> = PortSlot::new();
        for step in 0..SLOT_STEPS {
            cases += 1;
            let (x, y) = match rng.below(3) {
                0 => {
                    let v = rng.next() | 1;
                    (a.put(v), b.put(v))
                }
                1 => (a.take(), b.take()),
                _ => (Some(u64::from(a.is_full())), Some(u64::from(b.is_full()))),
            };
            if x != y {
                differences += 1;
                if differences <= MAX_REPORTED {
                    eprintln!("slot (sequence {seed}, step {step}): Rust {x:?}, Vesper {y:?}");
                }
            }
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "the Vesper slot differs from the Rust slot");
}

/// Threads put and take on one slot: every value put in comes out exactly once,
/// either returned by a later put or taken (or left for the final take).
#[test]
fn threads_hand_out_every_slot_value_once() {
    for _ in 0..SLOT_STRESS_REPEATS {
        let slot: Arc<PortSlot<usize>> = Arc::new(PortSlot::new());
        let total = SLOT_STRESS_THREADS * SLOT_STRESS_ROUNDS;
        let seen: Arc<Vec<AtomicUsize>> =
            Arc::new((0..total).map(|_| AtomicUsize::new(0)).collect());
        let handles: Vec<_> = (0..SLOT_STRESS_THREADS)
            .map(|me| {
                let slot = slot.clone();
                let seen = seen.clone();
                thread::spawn(move || {
                    for k in 0..SLOT_STRESS_ROUNDS {
                        if let Some(v) = slot.put(me * SLOT_STRESS_ROUNDS + k) {
                            seen[v].fetch_add(1, SeqCst);
                        }
                        if k % 2 == 0
                            && let Some(v) = slot.take()
                        {
                            seen[v].fetch_add(1, SeqCst);
                        }
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().expect("a slot thread panicked");
        }
        if let Some(v) = slot.take() {
            seen[v].fetch_add(1, SeqCst);
        }
        for (v, n) in seen.iter().enumerate() {
            assert_eq!(n.load(SeqCst), 1, "slot value {v} handed out wrongly");
        }
        assert!(!slot.is_full());
    }
}

const SLOT_BENCH_ROUNDS: u64 = 1000;

/// The LIFO slot's pattern: a child fiber put in, the previous one (every
/// third round) handed on, then the slot emptied.
macro_rules! slot_cycle {
    ($slot:ident) => {{
        let slot: $slot<u64> = $slot::new();
        let mut sum = 0u64;
        for v in 1..=SLOT_BENCH_ROUNDS {
            if let Some(prev) = slot.put(v) {
                sum = sum.wrapping_add(prev);
            }
            if v % 3 == 0
                && let Some(w) = slot.take()
            {
                sum = sum.wrapping_add(w);
            }
        }
        sum
    }};
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_pool_slot() {
    let rust_slot = || slot_cycle!(ReferenceSlot);
    let port_slot = || slot_cycle!(PortSlot);
    assert_eq!(rust_slot(), port_slot());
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
        &mut Arm(|| black_box(rust_slot())),
        &mut Arm(|| black_box(port_slot())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs pool_slot {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_slot: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
