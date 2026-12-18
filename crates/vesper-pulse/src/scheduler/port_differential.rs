//! The Vesper scheduler queues against the Rust reference: random operation
//! sequences must agree on every popped continuation, event and payload.
use super::reference::Queues as Reference;
use super::{Event, IoEvent, port::Queues as Port};
use std::{fs::File, hint::black_box, io};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 4000;
const STEPS: u64 = 80;
const OPERATIONS: u64 = 12;
const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
const SPLITMIX_MIX1: u64 = 0xbf58_476d_1ce4_e5b9;
const SPLITMIX_MIX2: u64 = 0x94d0_49bb_1331_11eb;
const FIRST_MIX_SHIFT: u32 = 30;
const SECOND_MIX_SHIFT: u32 = 27;
const FINAL_MIX_SHIFT: u32 = 31;
const MAX_PAYLOAD_BYTES: u64 = 8;
const MAX_IO_BYTES: u64 = 4096;
const MAX_ERRNO: u64 = 130;
const ERROR_WITHOUT_ERRNO: u64 = 0;
const FAILURE_TEXT_VARIANTS: u64 = 5;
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

fn null_file() -> File {
    File::open(if cfg!(windows) { "NUL" } else { "/dev/null" }).unwrap()
}

/// What an `Event` observably holds (it has no `PartialEq`: it owns a file).
#[derive(Debug, PartialEq)]
enum Seen {
    Start,
    Yield,
    Io(Vec<u8>, Result<usize, (Option<i32>, String)>),
    Cancelled(Box<Seen>),
}

fn seen(event: Event) -> Seen {
    match event {
        Event::Start => Seen::Start,
        Event::Yield => Seen::Yield,
        Event::Io(e) => Seen::Io(
            e.buffer,
            e.result
                .map_err(|error| (error.raw_os_error(), error.to_string())),
        ),
        Event::Cancelled(inner) => Seen::Cancelled(Box::new(seen(*inner))),
    }
}

fn io_event(rng: &mut Rng, ok: bool) -> IoEvent {
    let len = rng.below(MAX_PAYLOAD_BYTES) as usize;
    let buffer: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
    let result = if ok {
        Ok(rng.below(MAX_IO_BYTES) as usize)
    } else {
        match rng.below(MAX_ERRNO) {
            ERROR_WITHOUT_ERRNO => Err(io::Error::other("no errno")),
            errno => Err(io::Error::from_raw_os_error(errno as i32)),
        }
    };
    IoEvent {
        file: null_file(),
        buffer,
        result,
    }
}

fn clone_io(e: &IoEvent) -> IoEvent {
    IoEvent {
        file: null_file(),
        buffer: e.buffer.clone(),
        result: match &e.result {
            Ok(n) => Ok(*n),
            Err(error) => Err(match error.raw_os_error() {
                Some(code) => io::Error::from_raw_os_error(code),
                None => io::Error::other(error.to_string()),
            }),
        },
    }
}

fn popped(entry: Option<(u64, Event)>) -> Option<(u64, Seen)> {
    entry.map(|(c, e)| (c, seen(e)))
}

/// Count a disagreement (and report the first few) instead of stopping, so
/// the flip gate sees the number of differences.
fn compare<T: PartialEq + std::fmt::Debug>(
    differences: &mut u64,
    a: T,
    b: T,
    what: &str,
    seed: u64,
    step: u64,
) {
    if a != b {
        *differences += 1;
        if *differences <= MAX_REPORTED {
            eprintln!("{what} diverged (sequence {seed}, step {step}): {a:?} vs {b:?}");
        }
    }
}

#[test]
fn cancellation_wraps_only_the_live_suffix_and_keeps_the_io_owners() {
    const POPPED: u64 = 1;
    const PARKED: u64 = 2;
    const FAILED: u64 = 3;
    const YIELDED: u64 = 4;
    const LATER: u64 = 5;
    const BUFFER: [u8; 3] = [0x10, 0x20, 0x30];
    let mut queues = Port::new();
    queues.cancel_ready();
    assert!(queues.pop_ready().is_none());
    queues.spawn(POPPED);
    let file = null_file();
    #[cfg(unix)]
    let descriptor = std::os::fd::AsRawFd::as_raw_fd(&file);
    #[cfg(windows)]
    let handle = std::os::windows::io::AsRawHandle::as_raw_handle(&file);
    let buffer = BUFFER.to_vec();
    let original = buffer.as_ptr();
    queues.io(
        PARKED,
        IoEvent {
            file,
            buffer,
            result: Ok(BUFFER.len()),
        },
    );
    assert_eq!(popped(queues.pop_ready()), Some((POPPED, Seen::Start)));
    // Reuse a freed slab slot while the ready queue still has a consumed prefix.
    queues.io(
        FAILED,
        IoEvent {
            file: null_file(),
            buffer: Vec::new(),
            result: Err(io::Error::other("read failed")),
        },
    );
    queues.yielded(YIELDED);
    queues.cancel_ready();
    queues.cancel_ready();
    queues.spawn(LATER);
    let Some((PARKED, Event::Cancelled(inner))) = queues.pop_ready() else {
        panic!("expected the interrupted read");
    };
    let Event::Io(read) = *inner else {
        panic!("expected exactly one cancellation wrapper");
    };
    assert_eq!(read.result.unwrap(), BUFFER.len());
    assert_eq!(read.buffer, BUFFER);
    assert_eq!(read.buffer.as_ptr(), original);
    #[cfg(unix)]
    assert_eq!(std::os::fd::AsRawFd::as_raw_fd(&read.file), descriptor);
    #[cfg(windows)]
    assert_eq!(
        std::os::windows::io::AsRawHandle::as_raw_handle(&read.file),
        handle
    );
    assert_eq!(
        popped(queues.pop_ready()),
        Some((
            FAILED,
            Seen::Cancelled(Box::new(Seen::Io(
                Vec::new(),
                Err((None, "read failed".into()))
            )))
        ))
    );
    assert_eq!(
        popped(queues.pop_ready()),
        Some((YIELDED, Seen::Cancelled(Box::new(Seen::Yield))))
    );
    assert_eq!(popped(queues.pop_ready()), Some((LATER, Seen::Start)));
    assert!(queues.pop_ready().is_none());
    queues.spawn(POPPED);
    assert_eq!(popped(queues.pop_ready()), Some((POPPED, Seen::Start)));
}

#[test]
fn port_matches_the_rust_queues() {
    let mut differences = 0u64;
    let mut cases = 0u64;
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let mut a: Reference<u64> = Reference::new();
        let mut b: Port<u64> = Port::new();
        let mut next_id = 0u64;
        for step in 0..STEPS {
            cases += 1;
            match rng.below(OPERATIONS) {
                0 => {
                    a.spawn(next_id);
                    b.spawn(next_id);
                    next_id += 1;
                }
                1 => {
                    a.yielded(next_id);
                    b.yielded(next_id);
                    next_id += 1;
                }
                2 | 3 => {
                    let ok = rng.below(2) == 0;
                    let event = io_event(&mut rng, ok);
                    b.io(next_id, clone_io(&event));
                    a.io(next_id, event);
                    next_id += 1;
                }
                4..=6 => compare(
                    &mut differences,
                    popped(a.pop_ready()),
                    popped(b.pop_ready()),
                    "pop_ready",
                    seed,
                    step,
                ),
                7 => {
                    a.cancel_ready();
                    b.cancel_ready();
                }
                8 => {
                    let len = rng.below(MAX_PAYLOAD_BYTES) as usize;
                    let value: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
                    a.push_completed(value.clone());
                    b.push_completed(value);
                }
                9 => compare(
                    &mut differences,
                    a.take_completed(),
                    b.take_completed(),
                    "take_completed",
                    seed,
                    step,
                ),
                10 => {
                    let text = format!("failure {}", rng.below(FAILURE_TEXT_VARIANTS));
                    a.push_failure(text.clone());
                    b.push_failure(text);
                }
                _ => compare(
                    &mut differences,
                    a.take_failure(),
                    b.take_failure(),
                    "take_failure",
                    seed,
                    step,
                ),
            }
            compare(
                &mut differences,
                a.ready_is_empty(),
                b.ready_is_empty(),
                "ready_is_empty",
                seed,
                step,
            );
        }
        let (ra, ca, fa) = a.into_parts();
        let (rb, cb, fb) = b.into_parts();
        let drained = |ready: std::collections::VecDeque<(u64, Event)>| {
            ready
                .into_iter()
                .map(|(c, e)| (c, seen(e)))
                .collect::<Vec<_>>()
        };
        compare(
            &mut differences,
            drained(ra),
            drained(rb),
            "drained ready",
            seed,
            STEPS,
        );
        compare(&mut differences, ca, cb, "drained completions", seed, STEPS);
        compare(&mut differences, fa, fb, "drained failures", seed, STEPS);
        cases += 1;
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(
        differences, 0,
        "the Vesper queues differ from the Rust queues"
    );
}

const BENCH_FIBERS: u64 = 200;
const BENCH_IO_EVERY: u64 = 4;
const BENCH_IO_BYTES: usize = 64;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// The scheduler's tick pattern: spawn fibers, resume each (start, yield,
/// and for some an I/O completion), and finish them, draining the results.
macro_rules! tick_cycle {
    ($queues:expr) => {{
        let mut q = $queues;
        let mut sum = 0u64;
        for fiber in 0..BENCH_FIBERS {
            q.spawn(fiber);
        }
        while let Some((fiber, event)) = q.pop_ready() {
            match event {
                Event::Start => q.yielded(fiber),
                Event::Yield if fiber % BENCH_IO_EVERY == 0 => q.io(
                    fiber,
                    IoEvent {
                        file: null_file(),
                        buffer: vec![fiber as u8; BENCH_IO_BYTES],
                        result: Ok(BENCH_IO_BYTES),
                    },
                ),
                _ => q.push_completed(vec![fiber as u8]),
            }
        }
        while let Some(value) = q.take_completed() {
            sum = sum.wrapping_add(u64::from(value[0]));
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    tick_cycle!(Reference::<u64>::new())
}

fn port_cycle() -> u64 {
    tick_cycle!(Port::<u64>::new())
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
fn abba_scheduler() {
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
    println!("flip-gate pairs scheduler {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "scheduler: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
