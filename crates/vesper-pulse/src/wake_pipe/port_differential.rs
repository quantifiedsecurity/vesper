//! The Vesper wake pipe (`pipe2` and `write` made from Vesper) against the
//! `std::io::pipe` one: the same descriptor flags, the same bytes through the
//! pipe, and the same errno when the pipe is full or its reader is gone.
#![allow(unsafe_code)]
use super::{port, reference};
use std::{
    fs::File,
    hint::black_box,
    io::{self, Read, Write},
    os::fd::AsRawFd,
};
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

const SEQUENCES: u64 = 600;
/// Wake-ups written before the bytes are read back, cycling 0 to this less one.
const MAX_SIGNALS: u64 = 4;
const PIPE_CAPACITY_CHUNK: usize = 4096;
const MAX_REPORTED: u64 = 5;
const MIN_COVERAGE: u64 = 300;

/// A pipe's descriptor-level facts: its close-on-exec and status flags.
#[derive(Debug, PartialEq)]
struct Flags {
    cloexec: bool,
    access: i32,
    nonblocking: bool,
}

fn flags(file: &File) -> Flags {
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a descriptor `file` owns for this whole call.
    let (fd_flags, status) = unsafe {
        (
            libc::fcntl(fd, libc::F_GETFD),
            libc::fcntl(fd, libc::F_GETFL),
        )
    };
    Flags {
        cloexec: fd_flags & libc::FD_CLOEXEC != 0,
        access: status & libc::O_ACCMODE,
        nonblocking: status & libc::O_NONBLOCK != 0,
    }
}

fn set_nonblocking(file: &File) {
    let fd = file.as_raw_fd();
    // SAFETY: `fd` is a descriptor `file` owns for this whole call.
    unsafe {
        let status = libc::fcntl(fd, libc::F_GETFL);
        libc::fcntl(fd, libc::F_SETFL, status | libc::O_NONBLOCK);
    }
}

/// The errno of a failed call, or 0.
fn errno(result: &io::Result<()>) -> i32 {
    result
        .as_ref()
        .err()
        .and_then(io::Error::raw_os_error)
        .unwrap_or(0)
}

type Open = fn() -> io::Result<(File, File)>;
type Signal = fn(&mut File) -> io::Result<()>;

/// What one scenario on one implementation shows.
#[derive(Debug, PartialEq)]
struct Seen {
    read_flags: Flags,
    write_flags: Flags,
    bytes: Vec<u8>,
    full_errno: i32,
    after_drain_errno: i32,
    closed_errno: i32,
}

fn scenario(open: Open, signal: Signal, signals: u64) -> Seen {
    let (mut reader, mut writer) = open().expect("a pipe");
    let read_flags = flags(&reader);
    let write_flags = flags(&writer);
    for _ in 0..signals {
        signal(&mut writer).expect("a wake-up byte");
    }
    set_nonblocking(&reader);
    let mut bytes = Vec::new();
    let mut byte = [0u8; 1];
    while let Ok(1) = reader.read(&mut byte) {
        bytes.push(byte[0]);
    }
    // Fill the pipe until a write would block, then signal into it.
    set_nonblocking(&writer);
    let chunk = [0u8; PIPE_CAPACITY_CHUNK];
    while writer.write(&chunk).is_ok() {}
    let full_errno = errno(&signal(&mut writer));
    // Make room for exactly one byte; the wake-up now fits again.
    let mut room = vec![0u8; PIPE_CAPACITY_CHUNK];
    let _ = reader.read(&mut room);
    let after_drain_errno = errno(&signal(&mut writer));
    // With the reader gone, a write fails (SIGPIPE is ignored under Rust).
    drop(reader);
    let closed_errno = errno(&signal(&mut writer));
    Seen {
        read_flags,
        write_flags,
        bytes,
        full_errno,
        after_drain_errno,
        closed_errno,
    }
}

#[test]
fn vesper_wake_pipe_matches_std() {
    let mut differences = 0u64;
    let mut cases = 0u64;
    let mut covered = 0u64;
    for i in 0..SEQUENCES {
        let signals = i % MAX_SIGNALS;
        let a = scenario(reference::open, reference::signal, signals);
        let b = scenario(port::open, port::signal, signals);
        cases += 1;
        if a.full_errno != 0 && a.closed_errno != 0 {
            covered += 1;
        }
        if a != b {
            differences += 1;
            if differences <= MAX_REPORTED {
                eprintln!("sequence {i}: std {a:?}, Vesper {b:?}");
            }
        }
    }
    println!("flip-gate differential differences={differences} cases={cases}");
    assert_eq!(differences, 0, "the Vesper wake pipe differs from std's");
    assert!(
        covered >= MIN_COVERAGE,
        "the scenarios hit full and closed pipes only {covered} times"
    );
}

const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 4;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;
const ROUNDS: u64 = 200;

/// Open a pipe, wake it, read the byte and drop both ends, `ROUNDS` times.
fn wake_rounds(open: Open, signal: Signal) -> u64 {
    let mut total = 0u64;
    for _ in 0..ROUNDS {
        let (mut reader, mut writer) = open().expect("a pipe");
        signal(&mut writer).expect("a wake-up byte");
        let mut byte = [0u8; 1];
        total += reader.read(&mut byte).expect("the byte") as u64;
    }
    total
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
fn abba_wake_pipe() {
    assert_eq!(
        wake_rounds(reference::open, reference::signal),
        wake_rounds(port::open, port::signal)
    );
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
        &mut Arm(|| black_box(wake_rounds(reference::open, reference::signal))),
        &mut Arm(|| black_box(wake_rounds(port::open, port::signal))),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs wake_pipe {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "wake_pipe: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
