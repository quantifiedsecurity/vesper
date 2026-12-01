//! The Vesper kqueue driver against the Rust one: random operation sequences on
//! real descriptors must agree on every result, error, buffer and counter.
#![allow(unsafe_code)]
use super::{ReferenceKqueueDriver as Reference, VesperKqueueDriver as Port};
use crate::driver::{Completion, CompletionDriver, Operation, Request};
use crate::test_rng::Rng;
use std::hint::black_box;
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::FileExt,
    },
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 1500;
const STEPS: u64 = 40;
const OPERATIONS: u64 = 12;
const CAPACITIES: [u32; 4] = [1, 3, 8, 64];
const PIPES: usize = 3;
const MAX_REQUEST_BYTES: u64 = 9;
const FILE_BYTES: usize = 64;
const MAX_FILE_OFFSET: u64 = 80;
const STREAM_OFFSET_ONE_IN: u64 = 6;
const BOGUS_ID_SPREAD: u64 = 12;
const MIN_COVERAGE: u64 = 500;
const NULL_DEVICE: &str = "/dev/null";
const POLL_NOW: i32 = 0;
/// How long the readiness test waits for the kqueue descriptor, in milliseconds.
const READINESS_TIMEOUT_MS: i32 = 5000;

fn pipe() -> (File, File) {
    let (r, w) = io::pipe().expect("pipe");
    (File::from(OwnedFd::from(r)), File::from(OwnedFd::from(w)))
}

/// Whether `file` would not block a read right now.
fn readable(file: &File) -> bool {
    let mut p = libc::pollfd {
        fd: file.as_raw_fd(),
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd for the duration of the call.
    unsafe { libc::poll(&mut p, 1, POLL_NOW) > 0 && p.revents & libc::POLLIN != 0 }
}

/// What a descriptor set the scenario runs against: one driver, its pipes
/// (read end, write end) and a regular file.
struct World<D> {
    driver: D,
    pipes: Vec<(File, File)>,
    file: File,
    null: File,
}

/// An `io::Error` as the comparison sees it: kind, errno and message.
type Fault = (io::ErrorKind, Option<i32>, String);

fn fault(e: &io::Error) -> Fault {
    (e.kind(), e.raw_os_error(), e.to_string())
}

type Outcome = Result<usize, Fault>;

/// A submission the driver refused, with the request it handed back.
#[derive(Debug, PartialEq)]
struct Rejection {
    fault: Fault,
    buffer: Vec<u8>,
    offset: u64,
}

/// A failed poll and the completions it still returned.
#[derive(Debug, PartialEq)]
struct PollFault {
    fault: Fault,
    completed: Vec<Seen>,
}

/// A completion as the comparison sees it.
#[derive(Debug, PartialEq)]
struct Seen {
    id: u64,
    operation: Operation,
    offset: u64,
    continuation: u64,
    buffer: Vec<u8>,
    result: Outcome,
}

fn outcome(r: io::Result<usize>) -> Outcome {
    r.map_err(|e| fault(&e))
}

fn seen(c: Completion<u64>) -> Seen {
    Seen {
        id: c.id.get(),
        operation: c.request.operation,
        offset: c.request.offset,
        continuation: c.request.continuation,
        buffer: c.request.buffer,
        result: outcome(c.result),
    }
}

fn world<D>(driver: D, seed: u64) -> World<D> {
    let file = tempfile(seed);
    file.write_all_at(&[7u8; FILE_BYTES], 0).unwrap();
    World {
        driver,
        pipes: (0..PIPES).map(|_| pipe()).collect(),
        file,
        null: File::options()
            .read(true)
            .write(true)
            .open(NULL_DEVICE)
            .unwrap(),
    }
}

fn tempfile(seed: u64) -> File {
    let path =
        std::env::temp_dir().join(format!("vesper-pulse-kqueue-{}-{seed}", std::process::id()));
    let file = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(true)
        .open(&path)
        .expect("temp file");
    std::fs::remove_file(path).expect("unlink temp file");
    file
}

/// One step of the scenario, applied identically to both worlds.
enum Step {
    Submit {
        target: Target,
        op: Operation,
        bytes: Vec<u8>,
        offset: u64,
    },
    Feed {
        pipe: usize,
        bytes: Vec<u8>,
    },
    Drain {
        pipe: usize,
    },
    Cancel {
        id: u64,
    },
    CancelAll,
    Poll {
        wait: bool,
    },
}

#[derive(Clone, Copy)]
enum Target {
    PipeRead(usize),
    PipeWrite(usize),
    File,
    Null,
}

fn bytes(rng: &mut Rng) -> Vec<u8> {
    let n = rng.below(MAX_REQUEST_BYTES);
    (0..n).map(|_| rng.next() as u8).collect()
}

fn script(rng: &mut Rng, next_id: u64) -> Step {
    let pipe = rng.below(PIPES as u64) as usize;
    match rng.below(OPERATIONS) {
        0 | 1 => Step::Submit {
            target: Target::PipeRead(pipe),
            op: Operation::Read,
            bytes: bytes(rng),
            offset: if rng.below(STREAM_OFFSET_ONE_IN) == 0 {
                1
            } else {
                0
            },
        },
        2 | 3 => Step::Submit {
            target: Target::PipeWrite(pipe),
            op: Operation::Write,
            bytes: bytes(rng),
            offset: if rng.below(STREAM_OFFSET_ONE_IN) == 0 {
                1
            } else {
                0
            },
        },
        // The wrong direction for the descriptor's access mode.
        4 => {
            let write = rng.below(2) == 0;
            Step::Submit {
                target: if write {
                    Target::PipeRead(pipe)
                } else {
                    Target::PipeWrite(pipe)
                },
                op: if write {
                    Operation::Write
                } else {
                    Operation::Read
                },
                bytes: bytes(rng),
                offset: 0,
            }
        }
        // Regular files and /dev/null complete inline under kqueue (regular files are always ready; /dev/null may refuse a filter).
        5 => {
            let op = if rng.below(2) == 0 {
                Operation::Read
            } else {
                Operation::Write
            };
            Step::Submit {
                target: if rng.below(2) == 0 {
                    Target::File
                } else {
                    Target::Null
                },
                op,
                bytes: bytes(rng),
                offset: rng.below(MAX_FILE_OFFSET),
            }
        }
        6 => Step::Feed {
            pipe,
            bytes: bytes(rng),
        },
        7 => Step::Drain { pipe },
        8 => Step::Cancel {
            id: 1 + rng.below(next_id + BOGUS_ID_SPREAD),
        },
        9 => Step::CancelAll,
        _ => Step::Poll {
            wait: rng.below(2) == 0,
        },
    }
}

fn request(
    world: &World<impl CompletionDriver<u64>>,
    target: Target,
    op: Operation,
    bytes: &[u8],
    offset: u64,
    tag: u64,
) -> Request<u64> {
    let file = match target {
        Target::PipeRead(i) => world.pipes[i].0.try_clone(),
        Target::PipeWrite(i) => world.pipes[i].1.try_clone(),
        Target::File => world.file.try_clone(),
        Target::Null => world.null.try_clone(),
    }
    .expect("dup");
    Request {
        file,
        buffer: bytes.to_vec(),
        continuation: tag,
        operation: op,
        offset,
    }
}

/// The observable result of one step.
#[derive(Debug, PartialEq)]
enum Observed {
    Submitted(Result<u64, Rejection>),
    Done,
    Cancelled(Result<bool, Fault>),
    Polled(Result<Vec<Seen>, PollFault>),
    Drained(Vec<u8>),
}

fn apply<D: CompletionDriver<u64>>(w: &mut World<D>, step: &Step, tag: u64) -> Observed {
    match step {
        Step::Submit {
            target,
            op,
            bytes,
            offset,
        } => {
            let req = request(w, *target, *op, bytes, *offset, tag);
            Observed::Submitted(match w.driver.submit(req) {
                Ok(id) => Ok(id.get()),
                Err((e, r)) => Err(Rejection {
                    fault: fault(&e),
                    buffer: r.buffer,
                    offset: r.offset,
                }),
            })
        }
        Step::Feed { pipe, bytes } => {
            // A full pipe would block; the scenario's bytes stay far below it.
            (&w.pipes[*pipe].1).write_all(bytes).unwrap();
            Observed::Done
        }
        Step::Drain { pipe } => {
            let mut got = Vec::new();
            let mut byte = [0u8; 1];
            while readable(&w.pipes[*pipe].0) {
                if (&w.pipes[*pipe].0).read(&mut byte).unwrap() == 0 {
                    break;
                }
                got.push(byte[0]);
            }
            Observed::Drained(got)
        }
        Step::Cancel { id } => Observed::Cancelled(
            w.driver
                .cancel(crate::driver::RequestId(*id))
                .map_err(|e| fault(&e)),
        ),
        Step::CancelAll => {
            Observed::Cancelled(w.driver.cancel_all().map(|()| true).map_err(|e| fault(&e)))
        }
        Step::Poll { wait } => {
            // Waiting is only safe when the poll cannot block.
            let wait = *wait && w.driver.has_ready();
            Observed::Polled(match w.driver.poll(wait) {
                Ok(v) => Ok(v.into_iter().map(seen).collect()),
                Err(e) => Err(PollFault {
                    fault: fault(&e.error),
                    completed: e.completed.into_iter().map(seen).collect(),
                }),
            })
        }
    }
}

/// How often the scenarios reached each outcome, so a generator that stops
/// exercising one cannot pass unnoticed.
#[derive(Default)]
struct Coverage {
    submitted: u64,
    rejected: u64,
    cancelled: u64,
    read_ok: u64,
    write_ok: u64,
    failed: u64,
}

impl Coverage {
    fn note(&mut self, observed: &Observed) {
        match observed {
            Observed::Submitted(Ok(_)) => self.submitted += 1,
            Observed::Submitted(Err(_)) => self.rejected += 1,
            Observed::Cancelled(Ok(true)) => self.cancelled += 1,
            Observed::Polled(Ok(done)) => {
                for c in done {
                    match (&c.result, c.operation) {
                        (Ok(_), Operation::Read) => self.read_ok += 1,
                        (Ok(_), Operation::Write) => self.write_ok += 1,
                        (Err(_), _) => self.failed += 1,
                    }
                }
            }
            _ => {}
        }
    }
}

#[test]
fn port_matches_the_rust_kqueue_driver() {
    let mut cases = 0u64;
    let mut coverage = Coverage::default();
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let entries = CAPACITIES[rng.below(CAPACITIES.len() as u64) as usize];
        let mut a = world(Reference::<u64>::new(entries).unwrap(), seed);
        let mut b = world(Port::<u64>::new(entries).unwrap(), seed);
        let mut next_id = 1;
        for step_no in 0..STEPS {
            let step = script(&mut rng, next_id);
            let tag = seed * STEPS + step_no;
            let x = apply(&mut a, &step, tag);
            let y = apply(&mut b, &step, tag);
            assert_eq!(x, y, "step diverged (sequence {seed}, step {step_no})");
            cases += 1;
            coverage.note(&x);
            if let Observed::Submitted(Ok(id)) = x {
                next_id = id + 1;
            }
            let at = format!("(sequence {seed}, step {step_no})");
            assert_eq!(a.driver.pending(), b.driver.pending(), "pending {at}");
            assert_eq!(a.driver.in_flight(), b.driver.in_flight(), "in_flight {at}");
            assert_eq!(a.driver.has_ready(), b.driver.has_ready(), "has_ready {at}");
        }
    }
    for (what, count) in [
        ("submitted", coverage.submitted),
        ("rejected", coverage.rejected),
        ("cancelled", coverage.cancelled),
        ("reads that succeeded", coverage.read_ok),
        ("writes that succeeded", coverage.write_ok),
        ("requests that failed", coverage.failed),
    ] {
        assert!(count >= MIN_COVERAGE, "only {count} {what}");
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

#[test]
fn zero_entries_agree() {
    let a = Reference::<u64>::new(0)
        .err()
        .map(|e| (e.kind(), e.to_string()));
    let b = Port::<u64>::new(0).err().map(|e| (e.kind(), e.to_string()));
    assert!(a.is_some());
    assert_eq!(a, b);
}

#[test]
fn the_pollable_descriptor_wakes_on_readiness() {
    use crate::driver::CompletionDriver;
    let mut d = Port::<u64>::new(4).unwrap();
    let (r, w) = pipe();
    let id = d
        .submit(Request {
            file: r,
            buffer: vec![0; 4],
            continuation: 1,
            operation: Operation::Read,
            offset: 0,
        })
        .map_err(|(e, _)| e)
        .unwrap();
    assert_eq!(d.in_flight(), 1);
    (&w).write_all(b"abcd").unwrap();
    let fd = d.pollable_fd().unwrap().as_raw_fd();
    let mut p = libc::pollfd {
        fd,
        events: libc::POLLIN,
        revents: 0,
    };
    // SAFETY: one valid pollfd for the duration of the call.
    assert_eq!(unsafe { libc::poll(&mut p, 1, READINESS_TIMEOUT_MS) }, 1);
    let done = d.poll(false).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].id, id);
    assert_eq!(done[0].request.buffer, b"abcd");
}

const BENCH_ROUNDS: u64 = 200;
const BENCH_BYTES: usize = 64;
const BENCH_ENTRIES: u32 = 16;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 4;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// The recorded bar (speed is not enforced for a flip): 1.50x Rust, in basis
// points of regression.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// Write and read a pipe through the driver: submit, poll, repeat.
macro_rules! pipe_cycle {
    ($driver:expr) => {{
        let mut driver = $driver;
        let (r, w) = pipe();
        let mut sum = 0u64;
        for round in 0..BENCH_ROUNDS {
            let write = Request {
                file: w.try_clone().unwrap(),
                buffer: vec![round as u8; BENCH_BYTES],
                continuation: round,
                operation: Operation::Write,
                offset: 0,
            };
            driver.submit(write).map_err(|(e, _)| e).unwrap();
            let read = Request {
                file: r.try_clone().unwrap(),
                buffer: vec![0; BENCH_BYTES],
                continuation: round,
                operation: Operation::Read,
                offset: 0,
            };
            driver.submit(read).map_err(|(e, _)| e).unwrap();
            let mut done = 0;
            while done < 2 {
                for c in driver.poll(true).unwrap() {
                    sum = sum.wrapping_add(c.result.unwrap() as u64);
                    sum = sum
                        .wrapping_add(c.request.buffer.iter().map(|&b| u64::from(b)).sum::<u64>());
                    done += 1;
                }
            }
        }
        sum
    }};
}

fn rust_cycle() -> u64 {
    pipe_cycle!(Reference::<u64>::new(BENCH_ENTRIES).unwrap())
}

fn port_cycle() -> u64 {
    pipe_cycle!(Port::<u64>::new(BENCH_ENTRIES).unwrap())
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
fn abba_kqueue() {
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
    println!("flip-gate pairs kqueue {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "kqueue: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
