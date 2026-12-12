//! The Vesper io_uring driver against the Rust one: random operation sequences
//! on real descriptors must agree on every submission, cancellation, and
//! (at the sync points) every completion, buffer and drained byte.
//!
//! The kernel performs the requests, so when it finishes one is its own
//! business: completions are compared only after a sync point has fed every
//! pipe and polled until the driver owns nothing.
#![allow(unsafe_code)]
use super::{IoDriver as Port, ReferenceIoDriver as Reference};
use crate::driver::{Completion, CompletionDriver, Operation, Request};
use crate::test_rng::Rng;
use std::hint::black_box;
use std::time::{Duration, Instant};
use std::{
    fs::File,
    io::{self, Read, Write},
    os::{
        fd::{AsRawFd, OwnedFd},
        unix::fs::FileExt,
    },
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 1000;
const STEPS: u64 = 40;
const OPERATIONS: u64 = 11;
const SYNC_EVERY_STEPS: u64 = 10;
const SYNC_FEED_BYTES: usize = 512;
const CAPACITIES: [u32; 4] = [1, 4, 8, 64];
const PIPES: usize = 3;
const MAX_REQUEST_BYTES: u64 = 9;
const FILE_BYTES: usize = 64;
const MAX_FILE_OFFSET: u64 = 80;
/// Offsets at which a file read still lies inside the seeded bytes.
const FILE_READ_SPAN: u64 = FILE_BYTES as u64 - MAX_REQUEST_BYTES;
const STREAM_OFFSET_ONE_IN: u64 = 6;
/// Cancelled ids start at the next unissued id: an id that may have completed
/// inline would race its own cancellation.
const BOGUS_ID_SPREAD: u64 = 12;
const MIN_COVERAGE: u64 = 500;
const BOGUS_ID_ONE_IN: u64 = 4;
const NULL_DEVICE: &str = "/dev/null";
const POLL_NOW: i32 = 0;
const DONT_WAIT: bool = false;
/// How long `flush` waits for the kernel to finish what needs no feed.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(30);
const SETTLE_PAUSE: Duration = Duration::from_millis(1);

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
    /// Completions (and the first failure) a flush harvested before the next
    /// sync reports them.
    carried: Vec<Seen>,
    carried_failure: Option<PollFault>,
    /// Ids the driver still owns whose completion must be seen before this
    /// side feeds a pipe: pipe writes, and reads that were cancelled.
    unsettled: Vec<u64>,
    /// Ids and pipes of the non-empty reads the driver still owns.
    reads: Vec<(u64, usize)>,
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
        carried: Vec::new(),
        carried_failure: None,
        unsettled: Vec::new(),
        reads: Vec::new(),
        null: File::options()
            .read(true)
            .write(true)
            .open(NULL_DEVICE)
            .unwrap(),
    }
}

fn tempfile(seed: u64) -> File {
    let path =
        std::env::temp_dir().join(format!("vesper-pulse-epoll-{}-{seed}", std::process::id()));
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
    Cancel {
        id: u64,
    },
    Sync,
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

/// `cancelable` holds the ids, with their pipes, of reads on pipes that no
/// byte has reached since they were submitted: cancelling a request the
/// kernel may already be running (a file or `/dev/null` write) races with its
/// completion, and so does cancelling a pipe read that data has just woken
/// (the kernel completes it from task work whenever the ring is next
/// entered). Only requests whose fate is the same on both rings are
/// cancelled.
fn script(rng: &mut Rng, next_id: u64, cancelable: &[(u64, usize)]) -> Step {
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
        // Regular files and /dev/null answer EPERM to epoll and complete inline.
        5 => {
            let op = if rng.below(2) == 0 {
                Operation::Read
            } else {
                Operation::Write
            };
            let target = if rng.below(2) == 0 {
                Target::File
            } else {
                Target::Null
            };
            // File reads stay inside the seeded bytes and file writes land
            // past them, so a punted write never races an earlier read.
            let offset = match (&target, &op) {
                (Target::File, Operation::Read) => rng.below(FILE_READ_SPAN),
                (Target::File, _) => FILE_BYTES as u64 + rng.below(MAX_FILE_OFFSET),
                _ => rng.below(MAX_FILE_OFFSET),
            };
            Step::Submit {
                target,
                op,
                bytes: bytes(rng),
                offset,
            }
        }
        6 => Step::Feed {
            pipe,
            bytes: bytes(rng),
        },
        7 | 8 => Step::Cancel {
            id: if cancelable.is_empty() || rng.below(BOGUS_ID_ONE_IN) == 0 {
                next_id + rng.below(BOGUS_ID_SPREAD)
            } else {
                cancelable[rng.below(cancelable.len() as u64) as usize].0
            },
        },
        _ => Step::Sync,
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
    Synced(Vec<Seen>, Option<PollFault>, Vec<Vec<u8>>),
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
            let submitted = match w.driver.submit(req) {
                Ok(id) => {
                    if matches!(target, Target::PipeWrite(_)) && *op == Operation::Write {
                        w.unsettled.push(id.get());
                    }
                    if let Target::PipeRead(pipe) = target
                        && *op == Operation::Read
                        && !bytes.is_empty()
                    {
                        w.reads.push((id.get(), *pipe));
                    }
                    Ok(id.get())
                }
                Err((e, r)) => Err(Rejection {
                    fault: fault(&e),
                    buffer: r.buffer,
                    offset: r.offset,
                }),
            };
            flush(w);
            Observed::Submitted(submitted)
        }
        Step::Feed { pipe, bytes } => {
            // A full pipe would block; the scenario's bytes stay far below it.
            (&w.pipes[*pipe].1).write_all(bytes).unwrap();
            // The reads the bytes wake finish before the next request starts.
            flush(w);
            Observed::Done
        }
        Step::Cancel { id } => {
            let cancelled = w
                .driver
                .cancel(crate::driver::RequestId(*id))
                .map_err(|e| fault(&e));
            if let Ok(true) = cancelled {
                w.unsettled.push(*id);
            }
            flush(w);
            Observed::Cancelled(cancelled)
        }
        Step::Sync => sync(w),
    }
}

/// Hand the queued entry to the kernel and wait for everything that needs no
/// byte from this side: the pipe writes, the cancelled reads and the reads that
/// already have data.
///
/// The differential enters one request at a time. The kernel runs a request
/// inline or from a worker as it sees fit, so two requests in one batch, or a
/// request and a byte fed before the batch is entered, can finish in either
/// order. On one CI host a cancellation lost to a feed, a write landed after
/// the bytes fed next, and two reads on a pipe were served in opposite orders,
/// on the Rust ring for the same batch where the port's went the other way
/// (#6384). With one request in flight at a time both rings see the same thing.
/// This gives up batches of several queued entries, and the submission-queue
/// full path they reach.
fn flush<D: CompletionDriver<u64>>(w: &mut World<D>) {
    let polled = w.driver.poll(DONT_WAIT);
    harvest(w, polled);
    let deadline = Instant::now() + SETTLE_TIMEOUT;
    while !settled(w) && w.carried_failure.is_none() {
        assert!(
            Instant::now() < deadline,
            "the kernel did not finish the requests that need no feed"
        );
        std::thread::sleep(SETTLE_PAUSE);
        let polled = w.driver.poll(DONT_WAIT);
        harvest(w, polled);
    }
    w.unsettled.clear();
}

/// Whether everything that can finish without a byte from this side has: the
/// writes and cancelled reads, and each read whose pipe already holds data.
fn settled<D>(w: &World<D>) -> bool {
    w.unsettled.is_empty() && w.reads.iter().all(|&(_, pipe)| !readable(&w.pipes[pipe].0))
}

/// Keep what a poll returned for the next sync.
fn harvest<D>(
    w: &mut World<D>,
    polled: Result<Vec<Completion<u64>>, crate::driver::PollError<u64>>,
) {
    let done: Vec<Seen> = match polled {
        Ok(v) => v.into_iter().map(seen).collect(),
        Err(e) => {
            w.carried_failure.get_or_insert(PollFault {
                fault: fault(&e.error),
                completed: Vec::new(),
            });
            e.completed.into_iter().map(seen).collect()
        }
    };
    w.unsettled.retain(|id| !done.iter().any(|c| c.id == *id));
    w.reads.retain(|(id, _)| !done.iter().any(|c| c.id == *id));
    w.carried.extend(done);
}

/// Feed every pipe, poll until the driver owns nothing, and drain every pipe.
fn sync<D: CompletionDriver<u64>>(w: &mut World<D>) -> Observed {
    for (_, writer) in &w.pipes {
        (&*writer).write_all(&[0xA5; SYNC_FEED_BYTES]).unwrap();
    }
    let mut done = std::mem::take(&mut w.carried);
    let mut failure = w.carried_failure.take();
    while w.driver.pending() > 0 {
        match w.driver.poll(true) {
            Ok(v) => done.extend(v.into_iter().map(seen)),
            Err(e) => {
                done.extend(e.completed.into_iter().map(seen));
                failure = Some(PollFault {
                    fault: fault(&e.error),
                    completed: Vec::new(),
                });
                break;
            }
        }
    }
    // The driver owns nothing now, so nothing is outstanding.
    w.reads.clear();
    w.unsettled.clear();
    done.sort_by_key(|c| c.id);
    let mut drained = Vec::new();
    for (reader, _) in &w.pipes {
        let mut got = Vec::new();
        let mut byte = [0u8; 1];
        while readable(reader) {
            if (&*reader).read(&mut byte).unwrap() == 0 {
                break;
            }
            got.push(byte[0]);
        }
        drained.push(got);
    }
    Observed::Synced(done, failure, drained)
}

/// The Rust driver, or `None` where the host denies io_uring (seccomp).
fn open_reference(entries: u32) -> Option<Reference<u64>> {
    match Reference::<u64>::new(entries) {
        Ok(d) => Some(d),
        Err(e) => {
            eprintln!("skipping the io_uring differential on this host: {e}");
            None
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
            Observed::Synced(done, _, _) => {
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
fn port_matches_the_rust_io_uring_driver() {
    let mut cases = 0u64;
    let mut coverage = Coverage::default();
    for seed in 0..SEQUENCES {
        let mut rng = Rng(seed);
        let entries = CAPACITIES[rng.below(CAPACITIES.len() as u64) as usize];
        let Some(reference) = open_reference(entries) else {
            return;
        };
        let mut a = world(reference, seed);
        let mut b = world(Port::<u64>::new(entries).unwrap(), seed);
        let mut next_id = 1;
        let mut cancelable: Vec<(u64, usize)> = Vec::new();
        // The pipes a byte has reached since the last sync drained them.
        let mut fed = [false; PIPES];
        // The pipes a read is blocked on, waiting for bytes.
        let mut blocked = [false; PIPES];
        for step_no in 0..STEPS {
            let mut step = if (step_no + 1) % SYNC_EVERY_STEPS == 0 {
                Step::Sync
            } else {
                script(&mut rng, next_id, &cancelable)
            };
            // Bytes that reach a pipe wake every read blocked on it, and the
            // kernel does not serve those in a fixed order, so a pipe has at
            // most one blocked read; a second becomes a sync point.
            if let Step::Submit {
                target: Target::PipeRead(pipe),
                op: Operation::Read,
                bytes,
                ..
            } = &step
                && !bytes.is_empty()
                && !fed[*pipe]
                && blocked[*pipe]
            {
                step = Step::Sync;
            }
            let tag = seed * STEPS + step_no;
            let x = apply(&mut a, &step, tag);
            let y = apply(&mut b, &step, tag);
            assert_eq!(x, y, "step diverged (sequence {seed}, step {step_no})");
            cases += 1;
            coverage.note(&x);
            match &step {
                Step::Feed { pipe, .. }
                | Step::Submit {
                    target: Target::PipeWrite(pipe),
                    ..
                } => {
                    fed[*pipe] = true;
                    blocked[*pipe] = false;
                    cancelable.retain(|&(_, p)| p != *pipe);
                }
                Step::Sync => {
                    fed = [false; PIPES];
                    blocked = [false; PIPES];
                }
                _ => {}
            }
            if let Observed::Submitted(Ok(id)) = &x {
                next_id = id + 1;
                // A zero-length read completes at once, and a read on a pipe
                // that already holds bytes does too, so neither is cancelable.
                if let Step::Submit {
                    target: Target::PipeRead(pipe),
                    op: Operation::Read,
                    bytes,
                    ..
                } = &step
                    && !bytes.is_empty()
                    && !fed[*pipe]
                {
                    blocked[*pipe] = true;
                }
                if let Step::Submit {
                    target: Target::PipeRead(pipe),
                    offset: 0,
                    bytes,
                    ..
                } = &step
                    && !bytes.is_empty()
                    && !fed[*pipe]
                {
                    cancelable.push((*id, *pipe));
                }
            }
        }
        let (x, y) = (apply(&mut a, &Step::Sync, 0), apply(&mut b, &Step::Sync, 0));
        assert_eq!(x, y, "final sync diverged (sequence {seed})");
    }
    for (what, count) in [
        ("submitted", coverage.submitted),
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
fn direct_reads_preserve_alignment_after_registered_slots_run_out() {
    const ENTRIES: u32 = 16;
    const BLOCK: usize = 4096;
    const DIRECT_FILE: u64 = u64::MAX;
    let Some(_reference) = open_reference(ENTRIES) else {
        return;
    };
    let mut worker = Port::<usize>::new(ENTRIES).unwrap();
    let slots = worker.fixed_available();
    let file = tempfile(DIRECT_FILE);
    let expected = vec![0x5a; BLOCK];
    file.write_all_at(&expected, 0).unwrap();
    file.sync_all().unwrap();
    // SAFETY: the file is open and private to this test. F_SETFL only
    // changes mutable status flags, leaving the access mode unchanged.
    if unsafe { libc::fcntl(file.as_raw_fd(), libc::F_SETFL, libc::O_DIRECT) } < 0 {
        let error = io::Error::last_os_error();
        if matches!(error.raw_os_error(), Some(libc::EINVAL | libc::EOPNOTSUPP)) {
            eprintln!("temporary filesystem lacks direct I/O: {error}");
            return;
        }
        panic!("enable direct I/O: {error}");
    }
    // Queue all slots and one fallback before polling. The driver copies
    // into its own storage, so the Vec's alignment must not matter.
    for tag in 0..=slots {
        worker
            .submit(Request {
                file: file.try_clone().unwrap(),
                buffer: vec![0; BLOCK],
                continuation: tag,
                operation: Operation::Read,
                offset: 0,
            })
            .map_err(|(e, _)| e)
            .unwrap();
    }
    assert_eq!(worker.fixed_available(), 0);
    let mut tags = Vec::new();
    while worker.pending() > 0 {
        for c in worker.poll(true).unwrap() {
            assert_eq!(c.result.unwrap(), BLOCK);
            assert_eq!(c.request.buffer, expected);
            tags.push(c.request.continuation);
        }
    }
    tags.sort_unstable();
    assert_eq!(tags, (0..=slots).collect::<Vec<_>>());
    assert_eq!(worker.fixed_available(), slots);
    eprintln!("direct reads validated on {slots} registered slots and one fallback");
}

#[test]
fn registered_slots_are_local_and_return_on_terminal_completion() {
    let Some(_reference) = open_reference(8) else {
        return;
    };
    let mut worker = Port::<usize>::new(8).unwrap();
    let capacity = worker.fixed_available();
    if capacity == 0 {
        eprintln!("kernel refused fixed buffer registration");
        return;
    }
    let other = Port::<usize>::new(8).unwrap();
    let independent = other.fixed_available();
    let mut writers = Vec::new();
    // One more than the registered capacity exercises the owned fallback.
    for tag in 0..=capacity {
        let (reader, writer) = pipe();
        worker
            .submit(Request {
                file: reader,
                buffer: vec![0; 4],
                continuation: tag,
                operation: Operation::Read,
                offset: 0,
            })
            .map_err(|(e, _)| e)
            .unwrap();
        writers.push(writer);
        assert_eq!(worker.fixed_available(), capacity.saturating_sub(tag + 1));
    }
    assert_eq!(other.fixed_available(), independent);
    worker.cancel_all().unwrap();
    assert_eq!(worker.fixed_available(), 0);
    let mut released = Vec::new();
    while worker.pending() > 0 {
        for c in worker.poll(true).unwrap() {
            assert!(c.result.is_err());
            released.push(c.request.continuation);
        }
    }
    released.sort_unstable();
    assert_eq!(released, (0..=capacity).collect::<Vec<_>>());
    assert_eq!(worker.fixed_available(), capacity);
    eprintln!("validated {capacity} registered slots and one fallback");
}

#[test]
fn shutdown_returns_every_owner_cancelled() {
    let Some(mut a) = open_reference(8) else {
        return;
    };
    let mut b = Port::<u64>::new(8).unwrap();
    let mut keep = Vec::new();
    for tag in 0..5u64 {
        let (r, w) = pipe();
        for d in [&mut a as &mut dyn CompletionDriver<u64>, &mut b] {
            let request = Request {
                file: r.try_clone().unwrap(),
                buffer: vec![0; 4],
                continuation: tag,
                operation: Operation::Read,
                offset: 0,
            };
            d.submit(request).map_err(|(e, _)| e).unwrap();
        }
        keep.push((r, w));
    }
    let done = |driver: Vec<Completion<u64>>| {
        let mut seen: Vec<_> = driver.into_iter().map(seen).collect();
        seen.sort_by_key(|c| c.id);
        seen
    };
    let x = done(a.shutdown().map_err(|e| e.error).unwrap());
    let y = done(b.shutdown().map_err(|e| e.error).unwrap());
    assert_eq!(x.len(), 5);
    assert_eq!(x, y);
    assert!(x.iter().all(|c| c.result.is_err()));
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
fn the_pollable_descriptor_wakes_on_completion() {
    let Some(_reference) = open_reference(4) else {
        return;
    };
    let mut d = Port::<u64>::new(4).unwrap();
    // Made before the request, so the submission itself reaches the kernel.
    let fd = d.pollable_fd().unwrap().as_raw_fd();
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
    assert_eq!(d.pending(), 1);
    (&w).write_all(b"abcd").unwrap();
    // The first wake-up is the one made at creation; keep waiting and polling.
    let mut done = Vec::new();
    for _ in 0..WAKE_ATTEMPTS {
        let mut p = libc::pollfd {
            fd,
            events: libc::POLLIN,
            revents: 0,
        };
        // SAFETY: one valid pollfd for the duration of the call.
        assert!(unsafe { libc::poll(&mut p, 1, WAKE_TIMEOUT_MS) } >= 0);
        done = d.poll(false).unwrap();
        if !done.is_empty() {
            break;
        }
    }
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].id, id);
    assert_eq!(done[0].request.buffer, b"abcd");
}

const WAKE_ATTEMPTS: usize = 50;
const WAKE_TIMEOUT_MS: i32 = 100;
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
fn abba_uring() {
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
    println!("flip-gate pairs uring {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "uring: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
