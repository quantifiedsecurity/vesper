//! The pool's threads made through Vesper's pthread calls against
//! `std::thread`: the same results, panics, names, borrows and joins.
use super::{port, reference};
use std::{
    any::Any,
    fs,
    hint::black_box,
    panic::{self, AssertUnwindSafe},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering::SeqCst},
    },
    thread,
    time::{Duration, Instant},
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 300;
/// Threads in a scope, cycling 1 to this.
const MAX_THREADS: u64 = 6;
/// Every this-many sequences, one scoped thread panics.
const PANIC_EVERY: u64 = 5;
/// Every this-many sequences, the scope's own body panics.
const BODY_PANIC_EVERY: u64 = 7;
/// Every this-many sequences, a panicking thread is left unjoined.
const UNJOINED_PANIC_EVERY: u64 = 11;
const LONG_NAME: &str = "pulse-worker-with-a-long-name";
const COMM_FILE: &str = "/proc/thread-self/comm";
/// A stack frame a worker can use: half the 2 MiB a thread gets.
const FRAME_BYTES: usize = 1024 * 1024;
const DETACH_DEADLINE: Duration = Duration::from_secs(5);
const MAX_REPORTED: u64 = 5;

fn comm() -> String {
    fs::read_to_string(COMM_FILE)
        .unwrap_or_default()
        .trim_end()
        .to_owned()
}

fn text(payload: &(dyn Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_default()
}

fn text_of<T: std::fmt::Debug>(joined: thread::Result<T>) -> String {
    format!("{:?}", joined.map_err(|p| text(&*p)))
}

fn deep(depth: usize) -> usize {
    let frame = [depth as u8; FRAME_BYTES];
    black_box(&frame);
    frame.iter().map(|b| usize::from(*b)).sum::<usize>() + depth
}

/// Every scenario of one implementation, as the lines it observed.
macro_rules! scenarios {
    ($name:ident, $m:ident) => {
        fn $name(i: u64) -> Vec<String> {
            let mut seen = Vec::new();
            let threads = 1 + i % MAX_THREADS;
            // Scoped threads borrowing the caller's data, one named past 15 bytes.
            let data: Vec<u64> = (0..threads).map(|k| k * 7 + i).collect();
            let total = AtomicU64::new(0);
            let outcomes = $m::scope(|scope| {
                let handles: Vec<_> = (0..threads)
                    .map(|k| {
                        let (data, total) = (&data, &total);
                        let name = if k == 0 && i % 2 == 0 {
                            LONG_NAME.to_owned()
                        } else {
                            format!("pulse-worker-{k}")
                        };
                        $m::spawn_scoped(scope, name, move || {
                            if i % PANIC_EVERY == 0 && k == threads - 1 {
                                panic!("worker {k} failed");
                            }
                            total.fetch_add(data[k as usize], SeqCst);
                            (data[k as usize] + k, comm())
                        })
                        .expect("a scoped thread")
                    })
                    .collect();
                handles
                    .into_iter()
                    .map(|h| h.join().map_err(|p| text(&*p)))
                    .collect::<Vec<_>>()
            });
            seen.push(format!("scoped {outcomes:?} total {}", total.load(SeqCst)));
            // A thread nobody joins is joined by the scope.
            let late = AtomicU64::new(0);
            $m::scope(|scope| {
                let late = &late;
                let _ = $m::spawn_scoped(scope, "pulse-late".into(), move || {
                    thread::sleep(Duration::from_millis(1));
                    late.store(i + 1, SeqCst);
                });
            });
            seen.push(format!("late {}", late.load(SeqCst)));
            // A thread started by a scoped thread after the body returned is
            // joined too.
            let nested = AtomicU64::new(0);
            $m::scope(|scope| {
                let nested = &nested;
                let _ = $m::spawn_scoped(scope, "pulse-parent".into(), move || {
                    thread::sleep(Duration::from_millis(2));
                    let _ = $m::spawn_scoped(scope, "pulse-child".into(), move || {
                        thread::sleep(Duration::from_millis(2));
                        nested.store(i + 1, SeqCst);
                    });
                });
            });
            seen.push(format!("nested {}", nested.load(SeqCst)));
            // A scoped thread joins a child that panics, after the scope has
            // started waiting for it: handled, so the scope returns normally.
            if i % UNJOINED_PANIC_EVERY == 0 {
                let caught = panic::catch_unwind(AssertUnwindSafe(|| {
                    $m::scope(|scope| {
                        let _ = $m::spawn_scoped(scope, "pulse-joiner".into(), move || {
                            let doomed =
                                $m::spawn_scoped(scope, "pulse-doomed".into(), move || -> u64 {
                                    panic!("doomed {i}")
                                })
                                .expect("a scoped thread");
                            thread::sleep(Duration::from_millis(5));
                            text_of(doomed.join())
                        });
                    })
                }));
                seen.push(format!("joined child {:?}", caught.map_err(|p| text(&*p))));
            }
            // A panic in the scope's own body still joins its threads.
            if i % BODY_PANIC_EVERY == 0 {
                let ran = AtomicU64::new(0);
                let caught = panic::catch_unwind(AssertUnwindSafe(|| {
                    $m::scope(|scope| {
                        let ran = &ran;
                        let _ = $m::spawn_scoped(scope, "pulse-body".into(), move || {
                            ran.store(1, SeqCst);
                        });
                        panic!("body {i}");
                    })
                }));
                seen.push(format!(
                    "body {:?} ran {}",
                    caught.map_err(|p| text(&*p)),
                    ran.load(SeqCst)
                ));
            }
            // A panicking thread nobody joined makes the scope panic.
            if i % UNJOINED_PANIC_EVERY == 0 {
                let caught = panic::catch_unwind(AssertUnwindSafe(|| {
                    $m::scope(|scope| {
                        let _ = $m::spawn_scoped(scope, "pulse-lost".into(), || {
                            panic!("lost {i}");
                        });
                    })
                }));
                seen.push(format!("unjoined {:?}", caught.map_err(|p| text(&*p))));
            }
            // A thread that outlives the stack: results, panics, names, detach.
            let ok = $m::spawn("pulse-pool".into(), move || (i * 3, comm())).expect("a thread");
            seen.push(format!("spawn {:?}", ok.join().map_err(|p| text(&*p))));
            let bad = $m::spawn("pulse-pool".into(), move || -> u64 { panic!("pool {i}") })
                .expect("a thread");
            seen.push(format!(
                "spawn panic {:?}",
                bad.join().map_err(|p| text(&*p))
            ));
            let flag = Arc::new(AtomicBool::new(false));
            let theirs = Arc::clone(&flag);
            drop(
                $m::spawn("pulse-detached".into(), move || theirs.store(true, SeqCst))
                    .expect("a thread"),
            );
            let start = Instant::now();
            while !flag.load(SeqCst) && start.elapsed() < DETACH_DEADLINE {
                thread::yield_now();
            }
            seen.push(format!("detached ran {}", flag.load(SeqCst)));
            // A worker can use half its stack.
            let sum = $m::spawn("pulse-deep".into(), move || deep(i as usize % 200))
                .expect("a thread")
                .join();
            seen.push(format!("deep {:?}", sum.map_err(|p| text(&*p))));
            seen
        }
    };
}

scenarios!(on_std, reference);
scenarios!(on_vesper, port);

#[test]
fn vesper_threads_match_std() {
    // Panics are expected here; keep them out of the output.
    let hook = panic::take_hook();
    panic::set_hook(Box::new(|_| {}));
    let mut differences = 0u64;
    let mut cases = 0u64;
    for i in 0..SEQUENCES {
        let (a, b) = (on_std(i), on_vesper(i));
        cases += a.len() as u64;
        if a != b {
            differences += 1;
            if differences <= MAX_REPORTED {
                eprintln!("sequence {i}:\n  std    {a:?}\n  Vesper {b:?}");
            }
        }
    }
    panic::set_hook(hook);
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "Vesper's threads differ from std's");
}

const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 4;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;
const ROUNDS: u64 = 25;
const ROUND_THREADS: u64 = 8;

macro_rules! rounds {
    ($name:ident, $m:ident) => {
        /// Start and join `ROUND_THREADS` scoped threads, `ROUNDS` times.
        fn $name() -> u64 {
            let mut total = 0u64;
            for _ in 0..ROUNDS {
                total += $m::scope(|scope| {
                    let handles: Vec<_> = (0..ROUND_THREADS)
                        .map(|k| {
                            $m::spawn_scoped(scope, format!("pulse-worker-{k}"), move || k)
                                .expect("a thread")
                        })
                        .collect();
                    handles
                        .into_iter()
                        .map(|h| h.join().expect("a result"))
                        .sum::<u64>()
                });
            }
            total
        }
    };
}

rounds!(rounds_std, reference);
rounds!(rounds_vesper, port);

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
fn abba_threads() {
    assert_eq!(rounds_std(), rounds_vesper());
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
        &mut Arm(|| black_box(rounds_std())),
        &mut Arm(|| black_box(rounds_vesper())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs threads {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "threads: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}

/// `RUST_MIN_STACK` sets the stack as `std` does: a number is kept, raised to
/// the platform minimum and a page multiple; anything else is the default.
#[test]
fn stack_follows_rust_min_stack() {
    const EIGHT_MIB: u64 = 8 * 1024 * 1024;
    assert_eq!(port::stack_for(None), 2 * 1024 * 1024);
    assert_eq!(port::stack_for(Some("junk")), 2 * 1024 * 1024);
    assert_eq!(port::stack_for(Some("8388608")), EIGHT_MIB);
    assert_eq!(port::stack_for(Some("1")), 64 * 1024);
    assert_eq!(port::stack_for(Some("0")), 64 * 1024);
    assert_eq!(port::stack_for(Some("100001")), 102_400);
}
