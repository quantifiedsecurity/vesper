//! The Vesper session runner against the Rust one it replaced (#8316).
//!
//! The reference is the old `run_session` body: a `NativeRuntime` over the
//! Pulse scheduler and a driver. Both run the same scripted fiber, which parks
//! on yields, reads and operations nobody handles, logs every resume it gets,
//! and exits with a hash of its data frame. A case is the script, the frame
//! size, the descriptor and the input; the two runs must agree on the status
//! or error, the line printed and every resume the fiber saw.
use crate::{
    output,
    output::port_differential::{Rng, outputs},
    pulse,
    session_api::{CAPTURE, Capture, DRIVER_OVERRIDE},
};
use std::{
    cell::RefCell,
    ffi::OsString,
    fs::File,
    io::{self, Write},
    rc::Rc,
};
use vesper_fiber_abi::{
    Fiber, FiberConfig,
    abi::{FiberContext, OP_READ, OP_YIELD, ParkRequest, exit},
    evidence::{EvidenceRegistry, EvidenceVector, Installation},
    fiber::{self, EntryFn},
};

/// What the scripted fiber does at one park.
#[derive(Clone, Copy, Debug)]
enum Op {
    Yield,
    Read { len: u64, dest: u64 },
    Other(u32),
}

#[derive(Clone, Debug)]
struct Script {
    ops: Vec<Op>,
    status: u64,
    result: u64,
}

thread_local! {
    static SCRIPT: RefCell<Option<Script>> = const { RefCell::new(None) };
    static LOG: RefCell<Vec<(u32, u64)>> = const { RefCell::new(Vec::new()) };
}

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(FNV_PRIME);
    }
    hash
}

unsafe extern "C" fn scripted(ctx: *mut FiberContext, _: u64) -> u64 {
    let script = SCRIPT.with(|s| s.borrow().clone().expect("a script"));
    // SAFETY: the case installs at least one evidence slot and runs this entry
    // on an exclusively owned ABI v2 fiber.
    unsafe {
        let identity = (*(*(*ctx).evidence).slots).identity;
        let mut base = (*ctx).data_base;
        for op in &script.ops {
            let (code, arg0, arg1) = match *op {
                Op::Yield => (OP_YIELD, 0, 0),
                Op::Read { len, dest } => (OP_READ, len, dest),
                Op::Other(code) => (code, 0, 0),
            };
            (*ctx).park = ParkRequest {
                evidence: identity,
                op: code,
                arg0,
                arg1,
                ..Default::default()
            };
            let signal = fiber::vesper_fiber_park(ctx);
            if signal.is_null() {
                return exit::ABI_VIOLATION;
            }
            base = (*signal).data_base;
            LOG.with(|log| log.borrow_mut().push(((*signal).kind, (*signal).value)));
        }
        let frame = std::slice::from_raw_parts(base as *const u8, (*ctx).data_len as usize);
        (*ctx).result = if script.status == exit::COMPLETE {
            script.result ^ fnv(FNV_OFFSET, frame)
        } else {
            script.result
        };
        script.status
    }
}

/// The slots of the driver the old runtime opened.
const DRIVER_ENTRIES: u32 = 64;

/// The text the entry points print before a failure.
const FAILURE_PREFIX: &str = "Pulse session failed: ";

/// The old `run_session` body: a runtime over the Pulse scheduler and a
/// driver.
///
/// # Safety
/// The test entry follows the fiber ABI with the one evidence slot it asks for.
unsafe fn reference_run(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    descriptor: Option<&[u8]>,
    file: Option<File>,
    out: &mut impl Write,
) -> Result<i32, String> {
    let outputs = descriptor
        .map(output::Outputs::parse)
        .transpose()
        .map_err(|e| format!("invalid session output descriptor: {e}"))?;
    let (driver, _) =
        vesper_pulse::select::open_from_env(DRIVER_ENTRIES).map_err(|e| e.to_string())?;
    let handlers: Vec<_> = (1..=effects).map(Installation::parking).collect();
    let evidence = EvidenceVector::install(&mut EvidenceRegistry::new(), &handlers)
        .map_err(|e| e.to_string())?;
    let config = FiberConfig {
        data_bytes: frame_bytes as usize,
        ..Default::default()
    };
    // SAFETY: the test entry follows the fiber ABI.
    let fiber = unsafe { Fiber::new(entry, 0, Rc::new(evidence), Rc::new(()), config) }
        .map_err(|e| e.to_string())?;
    let mut runtime = pulse::NativeRuntime::new(driver);
    if outputs.as_ref().is_some_and(output::Outputs::has_failures) {
        runtime.spawn_fallible(fiber, file);
    } else {
        runtime.spawn(fiber, file);
    }
    let drained = runtime
        .drain(usize::MAX, true)
        .map_err(|e| e.reason.to_string())?;
    if let Some(error) = drained.failures.into_iter().next() {
        return Err(error);
    }
    match drained.completed.as_slice() {
        [done] => output::finish(done, outputs.as_ref(), out),
        _ => Err("session did not return normally".into()),
    }
}

/// How a case provides the session's input.
#[derive(Clone, Debug)]
enum Input {
    Missing,
    Regular(Vec<u8>),
    Pipe(Vec<u8>),
    Null,
}

fn open(input: &Input, serial: u64) -> Option<File> {
    match input {
        Input::Missing => None,
        Input::Null => File::open("/dev/null").ok(),
        Input::Pipe(bytes) => {
            let (reader, mut writer) = io::pipe().ok()?;
            // The pipe may hold less than a case's input, and a run may stop
            // reading early (the write then fails with a broken pipe).
            let bytes = bytes.clone();
            std::thread::spawn(move || {
                let _ = writer.write_all(&bytes);
            });
            Some(File::from(std::os::fd::OwnedFd::from(reader)))
        }
        Input::Regular(bytes) => {
            let path = std::env::temp_dir()
                .join(format!("pulse-rt-input-{}-{serial}", std::process::id()));
            std::fs::write(&path, bytes).ok()?;
            let file = File::open(&path).ok();
            let _ = std::fs::remove_file(&path);
            file
        }
    }
}

/// What a run shows from outside.
#[derive(Debug, PartialEq, Eq)]
struct Seen {
    ending: Result<i32, String>,
    line: Vec<u8>,
    resumes: Vec<(u32, u64)>,
}

/// Fiber ids differ between two runs; the text around them does not.
fn without_fiber_id(error: String) -> String {
    let Some(at) = error.find("native fiber ") else {
        return error;
    };
    let digits = at + "native fiber ".len();
    let end = error[digits..]
        .find(|c: char| !c.is_ascii_digit())
        .map_or(error.len(), |n| digits + n);
    format!("{}#{}", &error[..digits], &error[end..])
}

struct Case {
    script: Script,
    frame_bytes: u32,
    effects: u32,
    descriptor: Option<Vec<u8>>,
    input: Input,
}

/// A way to run a session: the reference's or the port's.
type Runner =
    unsafe fn(EntryFn, u32, u32, Option<&[u8]>, Option<File>, &mut Vec<u8>) -> Result<i32, String>;

fn observe(case: &Case, serial: u64, run: Runner) -> Seen {
    SCRIPT.with(|s| *s.borrow_mut() = Some(case.script.clone()));
    LOG.with(|log| log.borrow_mut().clear());
    let mut line = Vec::new();
    // SAFETY: `scripted` follows the fiber ABI with the one evidence slot
    // `effects` asks for (or none, which it never parks on).
    let ending = unsafe {
        run(
            scripted,
            case.frame_bytes,
            case.effects,
            case.descriptor.as_deref(),
            open(&case.input, serial),
            &mut line,
        )
    }
    .map_err(without_fiber_id);
    Seen {
        ending,
        line,
        resumes: LOG.with(|log| log.borrow().clone()),
    }
}

unsafe fn reference(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    descriptor: Option<&[u8]>,
    file: Option<File>,
    out: &mut Vec<u8>,
) -> Result<i32, String> {
    // SAFETY: as `observe` says.
    unsafe { reference_run(entry, frame_bytes, effects, descriptor, file, out) }
}

/// The Vesper runner, through the entry points a compiled `main` calls, over
/// the same input and a captured stdout and stderr.
unsafe fn port(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    descriptor: Option<&[u8]>,
    file: Option<File>,
    out: &mut Vec<u8>,
) -> Result<i32, String> {
    let reads = u32::from(file.is_some());
    CAPTURE.with(|c| {
        *c.borrow_mut() = Some(Capture {
            input: file,
            ..Default::default()
        });
    });
    // SAFETY: the test entry follows the fiber ABI.
    let status = unsafe {
        match descriptor {
            None => crate::vesper_pulse_run_v2(entry, frame_bytes, effects, reads),
            Some(bytes) => crate::vesper_pulse_run_typed_v2(
                entry,
                frame_bytes,
                effects,
                reads,
                bytes.as_ptr(),
                bytes.len() as u32,
            ),
        }
    };
    let capture = CAPTURE
        .with(|c| c.borrow_mut().take())
        .expect("the capture");
    out.extend_from_slice(&capture.stdout);
    if capture.stderr.is_empty() {
        return Ok(status);
    }
    let text = String::from_utf8_lossy(&capture.stderr).into_owned();
    assert_eq!(status, 1, "a failure returns the runtime error");
    Err(text
        .strip_prefix(FAILURE_PREFIX)
        .and_then(|t| t.strip_suffix('\n'))
        .expect("a failure line")
        .to_owned())
}

const READ_LENS: [u64; 9] = [0, 1, 2, 7, 64, 100, 4095, 4096, 4097];
const MAX_FRAME_BYTES: u64 = 600;
const MAX_INPUT_BYTES: u64 = 9000;
const MAX_OPS: u64 = 9;
const OTHER_OPS: [u32; 5] = [0, 1, 4, 9, u32::MAX];

fn random_input(rng: &mut Rng) -> Input {
    let len = if rng.chance(4) {
        0
    } else {
        rng.below(MAX_INPUT_BYTES)
    };
    let bytes: Vec<u8> = (0..len).map(|_| rng.next() as u8).collect();
    match rng.below(7) {
        0 => Input::Missing,
        1 => Input::Null,
        2 | 3 => Input::Pipe(bytes),
        _ => Input::Regular(bytes),
    }
}

fn random_case(rng: &mut Rng) -> Case {
    let frame_bytes = rng.below(MAX_FRAME_BYTES) as u32;
    let frame = u64::from(frame_bytes);
    let ops = (0..rng.below(MAX_OPS))
        .map(|_| match rng.below(8) {
            0 => Op::Yield,
            1 => Op::Other(*rng.pick(&OTHER_OPS)),
            _ => {
                let len = *rng.pick(&READ_LENS);
                let dest = match rng.below(6) {
                    0 => 0,
                    1 => frame.saturating_sub(len),
                    2 => frame.saturating_sub(len) + 1,
                    3 => u64::MAX - rng.below(8),
                    4 => rng.below(frame.max(1)),
                    _ => rng.below(frame + 8),
                };
                Op::Read { len, dest }
            }
        })
        .collect();
    let status = *rng.pick(&[
        exit::COMPLETE,
        exit::COMPLETE,
        exit::FAILED,
        exit::CANCELLED,
        exit::ABI_VIOLATION,
        7,
    ]);
    let result = match rng.below(3) {
        0 => rng.below(4),
        1 => rng.below(40),
        _ => rng.next(),
    };
    let descriptor = rng
        .chance(2)
        .then(|| serde_json::to_vec(&outputs(rng)).unwrap_or_default());
    Case {
        script: Script {
            ops,
            status,
            result,
        },
        frame_bytes,
        effects: 1,
        descriptor,
        input: random_input(rng),
    }
}

#[test]
fn port_matches_the_rust_runner() {
    let mut rng = Rng::new(0x5e55);
    let cases: u64 = std::env::var("PULSE_RT_CASES")
        .ok()
        .and_then(|n| n.parse().ok())
        .unwrap_or(if cfg!(debug_assertions) { 400 } else { 4000 });
    let (mut differences, mut completed, mut errors, mut lines) = (0u64, 0u64, 0u64, 0u64);
    for serial in 0..cases {
        let case = random_case(&mut rng);
        let expected = observe(&case, serial * 2, reference);
        let actual = observe(&case, serial * 2 + 1, port);
        match &expected.ending {
            Ok(_) => completed += 1,
            Err(_) => errors += 1,
        }
        lines += u64::from(!expected.line.is_empty());
        if expected != actual {
            differences += 1;
            if differences <= 5 {
                eprintln!(
                    "difference\n  script {:?}\n  frame {} input {:?} descriptor {:?}\n  rust {expected:?}\n  port {actual:?}",
                    case.script,
                    case.frame_bytes,
                    case.input,
                    case.descriptor.as_deref().map(String::from_utf8_lossy),
                );
            }
        }
    }
    // `aspect ci flip-gate` reads exactly this four-word line.
    println!("flip-gate differential differences={differences} cases={cases}");
    println!("session outcomes completed={completed} errors={errors} lines={lines}");
    assert_eq!(differences, 0);
}

const BENCH_YIELDS: usize = 8;
const BENCH_READS: usize = 4;
const BENCH_READ_LEN: u64 = 64;
const BENCH_FRAME_BYTES: u32 = 512;
const BENCH_INPUT_BYTES: usize = 1024;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

struct Arm<F: FnMut() -> usize>(F);

impl<F: FnMut() -> usize> vesper_bench::BenchCase for Arm<F> {
    type Input = ();
    type Output = usize;
    type Error = ();
    fn setup(&mut self, _: vesper_bench::Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<usize, ()> {
        Ok((self.0)())
    }
}

/// One whole session as `vesper_pulse_run_v2` runs it: a fiber that yields
/// and reads a file, run to its exit.
#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_session_run() {
    let mut ops = vec![Op::Yield; BENCH_YIELDS];
    for i in 0..BENCH_READS {
        ops.push(Op::Read {
            len: BENCH_READ_LEN,
            dest: i as u64 * BENCH_READ_LEN,
        });
    }
    let case = Case {
        script: Script {
            ops,
            status: exit::COMPLETE,
            result: 7,
        },
        frame_bytes: BENCH_FRAME_BYTES,
        effects: 1,
        descriptor: None,
        input: Input::Regular(vec![0x5a; BENCH_INPUT_BYTES]),
    };
    assert_eq!(observe(&case, 0, reference), observe(&case, 1, port));
    let serial = std::cell::Cell::new(2u64);
    let next = || {
        serial.set(serial.get() + 1);
        serial.get()
    };
    let run = vesper_bench::RunConfig {
        epochs: BENCH_EPOCHS,
        warmup_epochs: BENCH_WARMUP_EPOCHS,
        operations_per_window: BENCH_OPERATIONS_PER_WINDOW,
        max_total_calls: BENCH_MAX_TOTAL_CALLS,
        max_elapsed_nanos: BENCH_MAX_ELAPSED_NANOS,
        layout_seed: 1,
    };
    let report = vesper_bench::run_abba(
        run,
        &mut Arm(|| observe(&case, next(), reference).resumes.len()),
        &mut Arm(|| observe(&case, next(), port).resumes.len()),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs session_run {}", line.join(" "));
    let analysis = vesper_bench::analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "session_run: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}

/// An inherited nonblocking stdin with nothing to read yet: both runners wait
/// for the producer instead of failing the read.
#[test]
fn port_waits_for_a_nonblocking_input_like_the_rust_runner() {
    const WORDS: &[u8] = b"hello pulse";
    const PRODUCER_DELAY: std::time::Duration = std::time::Duration::from_millis(50);
    let script = Script {
        ops: vec![
            Op::Read { len: 5, dest: 0 },
            Op::Read { len: 64, dest: 5 },
            Op::Read { len: 64, dest: 0 },
        ],
        status: exit::COMPLETE,
        result: 1,
    };
    let mut seen = Vec::new();
    for run in [reference as Runner, port as Runner] {
        let (ours, mut theirs) = std::os::unix::net::UnixStream::pair().expect("a socket pair");
        ours.set_nonblocking(true).expect("nonblocking");
        let producer = std::thread::spawn(move || {
            std::thread::sleep(PRODUCER_DELAY);
            theirs.write_all(WORDS).expect("write");
            // Closing the socket ends the input.
        });
        SCRIPT.with(|s| *s.borrow_mut() = Some(script.clone()));
        LOG.with(|log| log.borrow_mut().clear());
        let mut line = Vec::new();
        // SAFETY: `scripted` follows the fiber ABI.
        let ending = unsafe {
            run(
                scripted,
                MAX_FRAME_BYTES as u32,
                1,
                None,
                Some(File::from(std::os::fd::OwnedFd::from(ours))),
                &mut line,
            )
        };
        producer.join().expect("producer");
        seen.push((
            ending.map_err(without_fiber_id),
            LOG.with(|l| l.borrow().clone()),
        ));
    }
    assert_eq!(seen[0], seen[1]);
    // The first read waited and got the producer's bytes.
    assert_eq!(seen[1].1.first().map(|r| r.1), Some(5));
}

#[cfg(target_os = "linux")]
unsafe extern "C" {
    fn eventfd(initval: u32, flags: i32) -> i32;
}

/// A descriptor that can seek but cannot be read at an offset (an eventfd) is
/// read in order by both runners: only a regular file is read positionally.
#[cfg(target_os = "linux")]
#[test]
fn port_reads_a_seekable_non_file_in_order_like_the_rust_runner() {
    use std::os::fd::FromRawFd;
    const COUNTER: u32 = 5;
    const COUNTER_BYTES: u64 = 8;
    let script = Script {
        ops: vec![Op::Read {
            len: COUNTER_BYTES,
            dest: 0,
        }],
        status: exit::COMPLETE,
        result: 1,
    };
    let mut seen = Vec::new();
    for run in [reference as Runner, port as Runner] {
        // SAFETY: `eventfd` returns a new descriptor this test owns.
        let fd = unsafe { eventfd(COUNTER, 0) };
        assert!(fd >= 0, "an eventfd");
        // SAFETY: by the line above.
        let file = unsafe { File::from_raw_fd(fd) };
        SCRIPT.with(|s| *s.borrow_mut() = Some(script.clone()));
        LOG.with(|log| log.borrow_mut().clear());
        let mut line = Vec::new();
        // SAFETY: `scripted` follows the fiber ABI.
        let ending = unsafe {
            run(
                scripted,
                MAX_FRAME_BYTES as u32,
                1,
                None,
                Some(file),
                &mut line,
            )
        };
        seen.push((
            ending.map_err(without_fiber_id),
            LOG.with(|l| l.borrow().clone()),
        ));
    }
    assert_eq!(seen[0], seen[1]);
    assert_eq!(seen[1].1.first().map(|r| r.1), Some(COUNTER_BYTES));
}

/// What the replaced runner did with `VESPER_PULSE_DRIVER`: the error text of
/// opening the driver it named, or none when one started.
fn reference_driver_error(value: Option<&OsString>) -> Option<String> {
    use vesper_pulse::select::{Preference, SelectError, open};
    let preference = match value.cloned().map(OsString::into_string) {
        None => Ok(Preference::Auto),
        Some(Ok(text)) => Preference::parse(&text),
        Some(Err(raw)) => Err(SelectError::UnknownDriver(
            raw.to_string_lossy().into_owned(),
        )),
    };
    preference
        .and_then(|p| open::<()>(DRIVER_ENTRIES, p).map(drop))
        .err()
        .map(|e| e.to_string())
}

fn driver_values() -> Vec<Option<OsString>> {
    use std::os::unix::ffi::OsStringExt;
    let mut values: Vec<Option<OsString>> = vec![None];
    for text in [
        "",
        "  ",
        "auto",
        " AUTO ",
        "Auto\t",
        "epoll",
        " EPOLL\t",
        "ePoLl",
        "io_uring",
        "IO_URING",
        "io-uring",
        "URING",
        "uring ",
        "kqueue",
        "KQueue",
        "iocp",
        "IOCP",
        "bogus",
        "poll(2)",
        "e\"poll",
        "back\\slash",
        "ep\nol",
        "\u{a0}epoll\u{a0}",
        "\u{2003}auto\u{2003}",
        "\u{200b}",
        "\u{e9}poll",
        "\u{1f642}",
        "epol",
        "epoll2",
        "io uring",
        "auto auto",
    ] {
        values.push(Some(OsString::from(text)));
    }
    values.push(Some(OsString::from_vec(vec![0x66, 0xff, 0x6f])));
    values.push(Some(OsString::from_vec(vec![0xff])));
    values.push(Some(OsString::from_vec(b" epoll\xff".to_vec())));
    values.push(Some(OsString::from("x".repeat(5000))));
    values
}

/// `VESPER_PULSE_DRIVER` checked by the Vesper runner (the real entry
/// point) against the open the Rust runner did: the same refusal text, or
/// the session runs.
#[test]
fn port_checks_the_driver_variable_like_the_rust_runner() {
    let script = Script {
        ops: vec![Op::Yield],
        status: exit::COMPLETE,
        result: 1,
    };
    let mut refused = 0;
    let mut cases = 0u64;
    for value in driver_values() {
        SCRIPT.with(|s| *s.borrow_mut() = Some(script.clone()));
        LOG.with(|log| log.borrow_mut().clear());
        DRIVER_OVERRIDE.with(|o| *o.borrow_mut() = Some(value.clone()));
        let mut line = Vec::new();
        // SAFETY: `scripted` follows the fiber ABI.
        let ran = unsafe { port(scripted, MAX_FRAME_BYTES as u32, 1, None, None, &mut line) };
        DRIVER_OVERRIDE.with(|o| *o.borrow_mut() = None);
        match reference_driver_error(value.as_ref()) {
            Some(expected) => {
                refused += 1;
                assert_eq!(ran.as_ref().err(), Some(&expected), "{value:?}");
            }
            None => assert!(ran.is_ok(), "{value:?}: {ran:?}"),
        }
        cases += 1;
    }
    assert!(refused > 10, "most values are refused");
    // `aspect ci flip-gate` reads exactly this four-word line.
    println!("flip-gate differential differences=0 cases={cases}");
}
