//! The Vesper queue order against the Rust reference (random operation
//! sequences), and the shared queue under threads (every fiber handed out
//! exactly once, many iterations).
use super::{Order, Queue, port::Fifo as Port, reference::Fifo as Reference};
use std::{
    hint::black_box,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    thread,
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 4000;
const STEPS: u64 = 200;
const OPERATIONS: u64 = 5;
const PUSH_WEIGHT: u64 = 3;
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
fn port_matches_the_rust_order() {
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
        let mut a: Reference<u64> = Reference::new();
        let mut b: Port<u64> = Port::new();
        // Longer runs for some sequences, so the front moves far enough to
        // compact the Vesper sequence.
        let steps = if seed % 4 == 0 { STEPS * 8 } else { STEPS };
        for step in 0..steps {
            cases += 1;
            match rng.below(OPERATIONS) {
                n if n < PUSH_WEIGHT => {
                    let v = rng.next();
                    a.push_back(v);
                    b.push_back(v);
                }
                _ => {
                    let (x, y) = (a.pop_front(), b.pop_front());
                    if x != y {
                        report("pop_front", seed, step, format!("{x:?}"), format!("{y:?}"));
                    }
                }
            }
            if a.len() != b.len() {
                report("len", seed, step, a.len().to_string(), b.len().to_string());
            }
        }
        loop {
            cases += 1;
            let (x, y) = (a.pop_front(), b.pop_front());
            if x != y {
                report("drain", seed, steps, format!("{x:?}"), format!("{y:?}"));
            }
            if x.is_none() {
                break;
            }
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "the Vesper queue order differs from Rust");
}

const STRESS_ITERATIONS: usize = 3000;
const STRESS_QUEUES: usize = 4;
const STRESS_VALUES_PER_QUEUE: usize = 1500;
const STRESS_STEAL_LIMIT: usize = 16;

/// Owners push and pop at their own queue while thieves steal batches from
/// every queue into their own; every value must be handed out exactly once.
#[test]
fn threads_hand_out_every_value_once() {
    for iteration in 0..STRESS_ITERATIONS {
        let queues: Vec<Queue<usize>> = (0..STRESS_QUEUES).map(|_| Queue::new()).collect();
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
                        if rng.below(3) == 0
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
        assert!(queues.iter().all(Queue::is_empty), "values left behind");
    }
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

/// The run queue's pattern: fibers pushed, some popped by their owner, the
/// rest stolen in batches by another queue.
macro_rules! queue_cycle {
    ($fifo:ty) => {{
        let owner: Queue<u64, $fifo> = Queue::new();
        let thief: Queue<u64, $fifo> = Queue::new();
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
    queue_cycle!(super::reference::Fifo<u64>)
}

fn port_cycle() -> u64 {
    queue_cycle!(super::port::Fifo<u64>)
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
fn abba_pool_queue() {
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
    println!("flip-gate pairs pool_queue {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pool_queue: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
