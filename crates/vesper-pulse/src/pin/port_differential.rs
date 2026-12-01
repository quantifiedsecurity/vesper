//! Pinning with the system calls made from Vesper against `core_affinity`:
//! for random subsets of the allowed cores and every index shape, the core
//! returned and the set the thread may run on afterwards are the same.
#![allow(unsafe_code)]
use super::{port::pin_current_thread as port, reference::pin_current_thread as reference};
use std::{hint::black_box, thread};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SUBSET_TRIALS: u64 = 400;
const SEED: u64 = 0x9e37_79b9_7f4a_7c15;
// Indices that wrap, sit at the ends and exceed any core count.
const INDEXES: [usize; 9] = [0, 1, 2, 3, 7, 63, 64, 1000, usize::MAX];
const MAX_REPORTED: u64 = 5;
// The width of the subset mask, whose bits pick which allowed cores stay.
const MASK_BITS: usize = u64::BITS as usize;
const MIX_FIRST_SHIFT: u32 = 30;
const MIX_SECOND_SHIFT: u32 = 27;
const MIX_FINAL_SHIFT: u32 = 31;
const MIX_FIRST: u64 = 0xbf58_476d_1ce4_e5b9;
const MIX_SECOND: u64 = 0x94d0_49bb_1331_11eb;
const GOLDEN: u64 = 0x9e37_79b9_7f4a_7c15;

fn mix(state: &mut u64) -> u64 {
    *state = state.wrapping_add(GOLDEN);
    let mut z = *state;
    z = (z ^ (z >> MIX_FIRST_SHIFT)).wrapping_mul(MIX_FIRST);
    z = (z ^ (z >> MIX_SECOND_SHIFT)).wrapping_mul(MIX_SECOND);
    z ^ (z >> MIX_FINAL_SHIFT)
}

/// The cores this thread may run on, as the kernel reports them.
fn allowed_cores() -> Vec<usize> {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    // SAFETY: `set` is a valid, writable cpu_set_t of the size passed.
    let rc = unsafe { libc::sched_getaffinity(0, std::mem::size_of_val(&set), &mut set) };
    assert_eq!(rc, 0, "sched_getaffinity failed");
    (0..libc::CPU_SETSIZE as usize)
        // SAFETY: `set` was filled in above and the index is below CPU_SETSIZE.
        .filter(|&c| unsafe { libc::CPU_ISSET(c, &set) })
        .collect()
}

/// Narrow this thread to `cores`.
fn restrict_to(cores: &[usize]) {
    let mut set: libc::cpu_set_t = unsafe { std::mem::zeroed() };
    for &c in cores {
        // SAFETY: `c` is a core this thread already may run on, below CPU_SETSIZE.
        unsafe { libc::CPU_SET(c, &mut set) };
    }
    // SAFETY: `set` is a valid cpu_set_t of the size passed.
    let rc = unsafe { libc::sched_setaffinity(0, std::mem::size_of_val(&set), &set) };
    assert_eq!(rc, 0, "sched_setaffinity failed");
}

/// In a fresh thread restricted to `cores`: the pin result for `index` and the
/// cores the thread may run on afterwards.
fn observe(
    pin: fn(usize) -> Option<usize>,
    cores: Vec<usize>,
    index: usize,
) -> (Option<usize>, Vec<usize>) {
    thread::spawn(move || {
        restrict_to(&cores);
        let got = pin(index);
        (got, allowed_cores())
    })
    .join()
    .expect("the pinning thread panicked")
}

#[test]
fn vesper_pinning_matches_core_affinity() {
    let all = allowed_cores();
    let (mut differences, mut cases) = (0u64, 0u64);
    let mut state = SEED;
    let mut check = |cores: &[usize], index: usize| {
        cases += 1;
        let a = observe(reference, cores.to_vec(), index);
        let b = observe(port, cores.to_vec(), index);
        if a != b {
            differences += 1;
            if differences <= MAX_REPORTED {
                eprintln!("cores {cores:?} index {index}: core_affinity {a:?}, vesper {b:?}");
            }
        }
    };
    for index in INDEXES {
        check(&all, index);
    }
    for _ in 0..SUBSET_TRIALS {
        let mask = mix(&mut state);
        let mut subset: Vec<usize> = all
            .iter()
            .enumerate()
            .filter(|(k, _)| (mask >> (k % MASK_BITS)) & 1 == 1)
            .map(|(_, &c)| c)
            .collect();
        if subset.is_empty() {
            subset.push(all[(mask as usize) % all.len()]);
        }
        for index in INDEXES {
            check(&subset, index);
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "Vesper pinning differs from core_affinity");
}

/// Pinned threads run side by side: every thread gets the core the reference
/// would give it, with no cross-talk between threads.
#[test]
fn concurrent_pins_do_not_interfere() {
    const THREADS: usize = 16;
    const ROUNDS: usize = 50;
    let want: Vec<_> = (0..THREADS)
        .map(|i| observe(reference, allowed_cores(), i))
        .collect();
    for _ in 0..ROUNDS {
        let handles: Vec<_> = (0..THREADS)
            .map(|i| thread::spawn(move || (port(i), allowed_cores())))
            .collect();
        let got: Vec<_> = handles.into_iter().map(|h| h.join().unwrap()).collect();
        assert_eq!(got, want);
    }
}

const SPAWNS: u64 = 200;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 4;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// `SPAWNS` fresh threads each pin to the core their index picks.
fn pin_threads(pin: fn(usize) -> Option<usize>) -> u64 {
    let mut pinned = 0;
    for i in 0..SPAWNS as usize {
        let handle = thread::spawn(move || pin(i));
        if black_box(handle.join().expect("thread panicked")).is_some() {
            pinned += 1;
        }
    }
    pinned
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
fn abba_pin() {
    assert_eq!(pin_threads(reference), pin_threads(port));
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
        &mut Arm(|| black_box(pin_threads(reference))),
        &mut Arm(|| black_box(pin_threads(port))),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs pin {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "pin: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
