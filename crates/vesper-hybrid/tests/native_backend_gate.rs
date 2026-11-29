//! The SH7 flip gate (#2209): whole programs built by the hybrid with and
//! without one opt-in native backend row, on Linux x86-64.
//!
//! The row is the environment variable in `NATIVE_GATE_SWAP`
//! (`VESPER_HYBRID_NATIVE_BACKEND` by default, or `VESPER_HYBRID_NATIVE_ELF`).
//! Both builds run the same `vesper-hybrid`, so the only difference is the
//! row: Cranelift's machine code and object writer against the Vesper ones.
//!
//! Both tests are ignored: they build and link the corpus twice, so they run
//! only under the gate.
//!
//! - `programs_match_cranelift` builds every corpus program that has a
//!   `main` (`examples/`, `bootstrap/corpus/`, `tests/fixtures/`) both ways,
//!   runs both executables, and requires the same exit status, stdout and
//!   stderr. It prints `flip-gate differential differences=N cases=M`
//!   (`aspect ci flip-gate`, scripts/ci/flip-gate/native-backend.json).
//! - `flip_gate` times the same builds (`NATIVE_GATE_WORKLOAD=
//!   compile`) or the executables whose bytes the row changed (`runtime`) in
//!   ABBA rounds and prints `flip-gate pairs <workload> cranelift:vesper ...`
//!   in nanoseconds.
//!
//! A row that is on by default (the driver's @vesper/native-lib object,
//! `VESPER_HYBRID_DRIVER_NATIVE`, #1894) sets `NATIVE_GATE_OFF` to the value
//! that turns it off. A row that leaves the executable's bytes as they are
//! sets `NATIVE_GATE_COMPILE_ALL=1`, so `compile` times every corpus build.
#![cfg(all(target_os = "linux", target_arch = "x86_64"))]

use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

/// The row's switch when `NATIVE_GATE_SWAP` is unset.
const DEFAULT_SWAP: &str = "VESPER_HYBRID_NATIVE_BACKEND";
/// The value that turns a row on.
const SWAP_ON: &str = "1";
/// `NATIVE_GATE_COMPILE_ALL`'s value that times every corpus build.
const COMPILE_ALL: &str = "1";
/// Where the corpus programs live, relative to the repository.
const CORPUS_DIRS: &[&str] = &["examples", "bootstrap/corpus", "tests/fixtures"];
/// A program that runs longer than this is left out of the corpus.
const RUN_TIMEOUT: Duration = Duration::from_secs(10);
/// How often a running program is polled for exit.
const POLL: Duration = Duration::from_millis(5);
/// ABBA rounds when `NATIVE_GATE_ROUNDS` is unset.
const DEFAULT_ROUNDS: usize = 30;
/// Runs of each executable per runtime sample, so process start-up does not
/// swamp the program.
const RUNTIME_REPEATS: usize = 5;

fn repository() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repository root")
}

fn hybrid() -> PathBuf {
    let path = PathBuf::from(env!("CARGO_BIN_EXE_vesper-hybrid"));
    // Bazel's launcher gives a bare name found on PATH.
    if path.is_absolute() {
        return path;
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|dir| dir.join(&path))
        .find(|p| p.is_file())
        .unwrap_or(path)
}

fn swap() -> String {
    std::env::var("NATIVE_GATE_SWAP").unwrap_or_else(|_| DEFAULT_SWAP.to_string())
}

/// The value that turns the row off, for a row on by default.
fn swap_off() -> Option<String> {
    std::env::var("NATIVE_GATE_OFF").ok()
}

/// Every `.ves` file with a `main`, relative to the repository, sorted.
fn corpus(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<_> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                walk(&path, out);
            } else if path.extension().is_some_and(|e| e == "ves")
                && std::fs::read_to_string(&path).is_ok_and(|s| s.contains("fn main("))
            {
                out.push(path);
            }
        }
    }
    let mut files = Vec::new();
    for dir in CORPUS_DIRS {
        walk(&root.join(dir), &mut files);
    }
    files
        .into_iter()
        .map(|p| p.strip_prefix(root).unwrap().to_path_buf())
        .collect()
}

/// `vesper-hybrid build <file> -o <out>`, with the row on or off.
fn build(root: &Path, file: &Path, out: &Path, row: bool) -> Output {
    let mut command = Command::new(hybrid());
    command
        .current_dir(root)
        .arg("build")
        .arg(file)
        .arg("-o")
        .arg(out)
        .env_remove(swap())
        .stdin(Stdio::null());
    if row {
        command.env(swap(), SWAP_ON);
    } else if let Some(off) = swap_off() {
        command.env(swap(), off);
    }
    command.output().expect("run vesper-hybrid build")
}

/// Runs `exe` with no input; `None` past [`RUN_TIMEOUT`].
fn run(exe: &Path) -> Option<Output> {
    let mut child = Command::new(exe)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .ok()?;
    let start = Instant::now();
    loop {
        if child.try_wait().ok()?.is_some() {
            return child.wait_with_output().ok();
        }
        if start.elapsed() > RUN_TIMEOUT {
            let _ = child.kill();
            let _ = child.wait();
            return None;
        }
        std::thread::sleep(POLL);
    }
}

/// One corpus program built both ways.
struct Pair {
    file: PathBuf,
    cranelift: PathBuf,
    vesper: PathBuf,
    /// Whether the row changed the executable's bytes.
    changed: bool,
}

/// Builds every corpus program both ways in `dir`. A program the default
/// build refuses is not in the corpus; one only the row refuses is a
/// difference.
fn pairs(root: &Path, dir: &Path, differences: &mut Vec<String>) -> Vec<Pair> {
    let mut out = Vec::new();
    for (i, file) in corpus(root).into_iter().enumerate() {
        let cranelift = dir.join(format!("{i}-cranelift"));
        let vesper = dir.join(format!("{i}-vesper"));
        if !build(root, &file, &cranelift, false).status.success() {
            continue;
        }
        let built = build(root, &file, &vesper, true);
        if !built.status.success() {
            differences.push(format!(
                "{}: only the row's build failed:\n{}",
                file.display(),
                String::from_utf8_lossy(&built.stderr)
            ));
            continue;
        }
        let changed = std::fs::read(&cranelift).ok() != std::fs::read(&vesper).ok();
        out.push(Pair {
            file,
            cranelift,
            vesper,
            changed,
        });
    }
    out
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("vesper-native-gate-{}-{tag}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
#[ignore = "whole-program differential for aspect ci flip-gate"]
fn programs_match_cranelift() {
    let root = repository();
    let dir = scratch("differential");
    let mut differences = Vec::new();
    let built = pairs(&root, &dir, &mut differences);
    let mut cases = differences.len();
    let mut changed = 0;
    for pair in &built {
        let Some(expected) = run(&pair.cranelift) else {
            continue;
        };
        cases += 1;
        changed += usize::from(pair.changed);
        match run(&pair.vesper) {
            Some(got)
                if got.status.code() == expected.status.code()
                    && got.stdout == expected.stdout
                    && got.stderr == expected.stderr => {}
            got => differences.push(format!(
                "{}: Cranelift {:?}, the row {:?}",
                pair.file.display(),
                expected.status.code(),
                got.map(|g| g.status.code())
            )),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "native gate ({}): {cases} programs, {changed} with changed executables, {} differ",
        swap(),
        differences.len()
    );
    println!(
        "flip-gate differential differences={} cases={cases}",
        differences.len()
    );
    assert!(differences.is_empty(), "{}", differences.join("\n"));
}

fn time(f: impl FnOnce()) -> u128 {
    let start = Instant::now();
    f();
    start.elapsed().as_nanos().max(1)
}

#[test]
#[ignore = "ABBA timing for aspect ci flip-gate"]
fn flip_gate() {
    let root = repository();
    let dir = scratch("abba");
    let workload = std::env::var("NATIVE_GATE_WORKLOAD").unwrap_or_else(|_| "compile".into());
    let rounds = std::env::var("NATIVE_GATE_ROUNDS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(DEFAULT_ROUNDS);
    let mut differences = Vec::new();
    let built = pairs(&root, &dir, &mut differences);
    let every = std::env::var("NATIVE_GATE_COMPILE_ALL").is_ok_and(|v| v == COMPILE_ALL);
    let timed: Vec<&Pair> = built
        .iter()
        .filter(|p| (p.changed || every) && run(&p.cranelift).is_some())
        .collect();
    assert!(!timed.is_empty(), "the row changed no corpus executable");
    let compile = |row: bool| {
        let out = dir.join("timed");
        time(|| {
            for pair in &timed {
                assert!(build(&root, &pair.file, &out, row).status.success());
            }
        })
    };
    let execute = |row: bool| {
        time(|| {
            for pair in &timed {
                let exe = if row { &pair.vesper } else { &pair.cranelift };
                for _ in 0..RUNTIME_REPEATS {
                    assert!(run(exe).is_some());
                }
            }
        })
    };
    let sample = |row: bool| match workload.as_str() {
        "compile" => compile(row),
        "runtime" => execute(row),
        other => panic!("NATIVE_GATE_WORKLOAD={other} is not compile or runtime"),
    };
    // Warm both sides once.
    sample(false);
    sample(true);
    let mut out = Vec::with_capacity(rounds);
    for _ in 0..rounds {
        let a1 = sample(false);
        let b1 = sample(true);
        let b2 = sample(true);
        let a2 = sample(false);
        out.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "native gate ({}): {} programs timed over {rounds} rounds",
        swap(),
        timed.len()
    );
    println!("flip-gate pairs {workload} {}", out.join(" "));
}
