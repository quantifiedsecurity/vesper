//! `vesper sim record|replay`: the command front of the session driver in
//! Vesper. The answers are the recorded ones of the original `vesper-sim`
//! binary for the same arguments and files (tests/fixtures/sim/*.jsonl; the other
//! scenarios are replayed by tests/cli/sim-scenarios).
mod support;

use std::{
    fs,
    path::PathBuf,
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vesper-sim-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn write(&self, name: &str, text: &str) {
        fs::write(self.0.join(name), text).unwrap();
    }
    fn sim(&self, args: &[&str]) -> Output {
        support::vesper()
            .current_dir(&self.0)
            .arg("sim")
            .args(args)
            .output()
            .unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// What the command prints for a scenario the decode and the header accept.
const NOT_PORTED: &str =
    "vesper-sim: the session of this command is not ported to Vesper yet (#8268)\n";

/// The program `record.jsonl` runs: two source tasks under SimPulse with a
/// virtual clock, sleeps, yields and scripted network I/O.
const PIPELINE_PROGRAM: &str = include_str!("../../../tests/fixtures/sim/pipeline.ves");

/// Version 1 scenarios (the pipeline scenario with random mutations: seeds,
/// arguments, delays, outcomes, responses, script entries removed or
/// repeated, limits, fuel, cancellation, task entries) and what the Rust
/// `vesper-sim record pipeline.ves scenario.json REC` printed and wrote for
/// each. The recording keeps everything but `executable_sha256`, which binds
/// the running executable and so differs.
const RECORD_CASES: &str = include_str!("../../../tests/fixtures/sim/record.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 150).
const MIN_RECORD_CASES: usize = 140;

/// The digest line a recording carries for the executable that wrote it.
const EXECUTABLE_DIGEST_KEY: &str = "\"executable_sha256\": \"";

/// The length of a SHA-256 digest in hex.
const DIGEST_HEX_LENGTH: usize = 64;

/// The recording with its executable digest replaced by `X`, which must be a
/// SHA-256 digest in hex.
fn masked(recording: &str) -> String {
    let start = recording.find(EXECUTABLE_DIGEST_KEY).unwrap() + EXECUTABLE_DIGEST_KEY.len();
    let digest = &recording[start..start + DIGEST_HEX_LENGTH];
    assert!(digest.bytes().all(|b| b.is_ascii_hexdigit()), "{digest}");
    format!(
        "{}X{}",
        &recording[..start],
        &recording[start + DIGEST_HEX_LENGTH..]
    )
}

/// Records every case of `golden` against `program` and compares what the
/// command printed and wrote with the Rust session's; returns the case count.
fn record_golden(program_name: &str, program: &str, golden: &str) -> usize {
    let f = Fixture::new();
    f.write(program_name, program);
    let mut cases = 0;
    for line in golden.lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let input = case["input"].as_str().unwrap();
        f.write("scenario.json", input);
        let _ = fs::remove_file(f.0.join("REC"));
        let output = f.sim(&["record", program_name, "scenario.json", "REC"]);
        assert_eq!(
            output.status.code().map(i64::from),
            case["status"].as_i64(),
            "{input}"
        );
        assert_eq!(
            String::from_utf8(output.stdout).unwrap(),
            case["stdout"].as_str().unwrap(),
            "{input}"
        );
        assert_eq!(
            String::from_utf8(output.stderr).unwrap(),
            case["stderr"].as_str().unwrap(),
            "{input}"
        );
        let recording = fs::read_to_string(f.0.join("REC")).ok();
        assert_eq!(
            recording.as_deref().map(masked).as_deref(),
            case["recording"].as_str(),
            "{input}"
        );
        cases += 1;
    }
    cases
}

#[test]
fn record_answers_like_the_rust_session() {
    let cases = record_golden("pipeline.ves", PIPELINE_PROGRAM, RECORD_CASES);
    assert!(cases >= MIN_RECORD_CASES, "{cases}");
}

/// The program `record_model.jsonl` and `replay_model.jsonl` run: a key-value
/// server on a write-ahead log behind a network, with a client and an audit
/// task a restart spawns.
const KV_PROGRAM: &str = include_str!("../../../tests/fixtures/sim/session_kv.ves");

/// Version 2 scenarios (the key-value scenario with random mutations: servers,
/// arguments, network delays and bounds, log bounds, crashes with in-flight
/// choices, restarts, partitions, failures, budgets) and what the Rust
/// `vesper-sim record` printed and wrote for each: the lost tasks, the
/// durable logs and the model trace included.
const RECORD_MODEL_CASES: &str = include_str!("../../../tests/fixtures/sim/record_model.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 120).
const MIN_RECORD_MODEL_CASES: usize = 110;

#[test]
fn model_sessions_record_like_the_rust_session() {
    let cases = record_golden("kv.ves", KV_PROGRAM, RECORD_MODEL_CASES);
    assert!(cases >= MIN_RECORD_MODEL_CASES, "{cases}");
}

/// Recordings written by the Rust `vesper-sim` for the pipeline scenario
/// (and a changed one), altered in the journal, the trace, the outputs, the
/// identity and the version fields, with what the Rust `vesper-sim replay`
/// printed for each recording and the scenario it was run with. The digest
/// of the executable that wrote a recording is `<EXECUTABLE>`: it is the
/// digest of the running executable, which this test learns by recording.
const REPLAY_CASES: &str = include_str!("../../../tests/fixtures/sim/replay.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 153).
const MIN_REPLAY_CASES: usize = 140;

/// The stand-in for the executable's digest in the golden.
const EXECUTABLE_PLACEHOLDER: &str = "<EXECUTABLE>";

/// The start of the error for a recording that serde refuses (a shape this
/// port does not read yet).
const RECORDING_SYNTAX: &str = "vesper-sim: Recording(\"";

#[test]
fn object_cancelled_outcome_records_as_cancelled() {
    let f = Fixture::new();
    f.write("pipeline.ves", PIPELINE_PROGRAM);
    let mut input = None;
    for line in RECORD_CASES.lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        if case["status"].as_i64() == Some(0) {
            let mut scenario =
                serde_json::from_str::<serde_json::Value>(case["input"].as_str().unwrap()).unwrap();
            let mut found = false;
            if let Some(tasks) = scenario["tasks"].as_array_mut() {
                for task in tasks {
                    if let Some(script) = task["script"].as_array_mut() {
                        for entry in script {
                            if entry["outcome"].as_str() == Some("cancelled") {
                                entry["outcome"] = serde_json::json!({"cancelled": null});
                                found = true;
                                break;
                            }
                        }
                    }
                    if found {
                        break;
                    }
                }
            }
            if found {
                input = Some(serde_json::to_string(&scenario).unwrap());
                break;
            }
        }
    }
    let input = input.expect("a successful golden scenario with a cancelled outcome");
    f.write("scenario.json", &input);
    let output = f.sim(&["record", "pipeline.ves", "scenario.json", "REC"]);
    assert_eq!(output.status.code(), Some(0));
    assert!(output.stderr.is_empty());
    let recording = fs::read_to_string(f.0.join("REC")).unwrap();
    assert!(recording.contains("\"outcome\":\"cancelled\""));
    assert!(!recording.contains("\"cancelled\":{\"code\":null"));
}

/// Replays every case of `golden` against `program` and compares the answer
/// with the Rust session's; returns the case count and how many the port
/// answered rather than declined.
fn replay_golden(program_name: &str, program: &str, golden: &str) -> (usize, usize) {
    let f = Fixture::new();
    f.write(program_name, program);
    // The digest of this executable: the one any recording it writes holds.
    let first: serde_json::Value = serde_json::from_str(golden.lines().next().unwrap()).unwrap();
    f.write("scenario.json", first["scenario"].as_str().unwrap());
    let recorded = f.sim(&["record", program_name, "scenario.json", "REC"]);
    assert_eq!(recorded.status.code(), Some(0), "{recorded:?}");
    let digest = fs::read_to_string(f.0.join("REC"))
        .unwrap()
        .split(EXECUTABLE_DIGEST_KEY)
        .nth(1)
        .unwrap()[..DIGEST_HEX_LENGTH]
        .to_string();
    let mut cases = 0;
    let mut answered = 0;
    for line in golden.lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let scenario = case["scenario"].as_str().unwrap();
        f.write("scenario.json", scenario);
        f.write(
            "recording.json",
            &case["recording"]
                .as_str()
                .unwrap()
                .replace(EXECUTABLE_PLACEHOLDER, &digest),
        );
        let output = f.sim(&["replay", program_name, "scenario.json", "recording.json"]);
        let expected_stderr = case["stderr"]
            .as_str()
            .unwrap()
            .replace(EXECUTABLE_PLACEHOLDER, &digest);
        let stderr = String::from_utf8(output.stderr.clone()).unwrap();
        // A recording serde refuses is declined.
        let unread = expected_stderr.starts_with(RECORDING_SYNTAX)
            && !expected_stderr.contains("unsupported recording")
            && !expected_stderr.contains("journal seed differs");
        if unread {
            assert_eq!(stderr, NOT_PORTED, "{scenario} {line}");
        } else {
            assert_eq!(
                output.status.code().map(i64::from),
                case["status"].as_i64(),
                "{line}"
            );
            assert_eq!(
                String::from_utf8(output.stdout).unwrap(),
                case["stdout"].as_str().unwrap(),
                "{line}"
            );
            // The digest this executable computes stands where the Rust
            // executable's did.
            assert_eq!(stderr, expected_stderr, "{line}");
            answered += 1;
        }
        cases += 1;
    }
    (cases, answered)
}

#[test]
fn replay_answers_like_the_rust_session() {
    let (cases, answered) = replay_golden("pipeline.ves", PIPELINE_PROGRAM, REPLAY_CASES);
    assert!(cases >= MIN_REPLAY_CASES, "{cases}");
    assert!(answered >= MIN_REPLAY_CASES - 20, "{answered}");
}

/// Recordings written by the Rust `vesper-sim` for the key-value scenario (and
/// changed ones), altered in the model trace, the durable logs, the lost
/// tasks, the trace, the outputs and the identity, with what the Rust
/// `vesper-sim replay` printed for each.
const REPLAY_MODEL_CASES: &str = include_str!("../../../tests/fixtures/sim/replay_model.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 200).
const MIN_REPLAY_MODEL_CASES: usize = 180;

#[test]
fn model_sessions_replay_like_the_rust_session() {
    let (cases, answered) = replay_golden("kv.ves", KV_PROGRAM, REPLAY_MODEL_CASES);
    assert!(cases >= MIN_REPLAY_MODEL_CASES, "{cases}");
    assert!(answered >= MIN_REPLAY_MODEL_CASES - 20, "{answered}");
}

/// The program `record_warp.jsonl` and `replay_warp.jsonl` run: a QUIC-like
/// source on a software NIC over lossy links, with and without the datagram
/// ACK path.
const WARP_PROGRAM: &str = include_str!("../../../tests/fixtures/sim/warp_session.ves");

/// Version 3 scenarios (the wan and ACK fixtures with random mutations: seeds,
/// loss, duplication, reordering, bottlenecks, burst chains, rings, frame
/// counts, budgets, ACK path settings, malformed and unknown-connection
/// datagrams, payload sizes, NAT rebinds) and what the Rust `vesper-sim
/// record` printed and wrote for each: the UMEM accounting and the model
/// trace included.
const RECORD_WARP_CASES: &str = include_str!("../../../tests/fixtures/sim/record_warp.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 38).
const MIN_RECORD_WARP_CASES: usize = 34;

#[test]
fn warp_sessions_record_like_the_rust_session() {
    let cases = record_golden("warp_session.ves", WARP_PROGRAM, RECORD_WARP_CASES);
    assert!(cases >= MIN_RECORD_WARP_CASES, "{cases}");
}

/// Recordings written by the Rust `vesper-sim` for warp scenarios, altered in
/// the model trace (events removed, repeated, swapped, changed, unknown),
/// the trace, the outputs, the journal and the identity, with what the Rust
/// `vesper-sim replay` printed for each.
const REPLAY_WARP_CASES: &str = include_str!("../../../tests/fixtures/sim/replay_warp.jsonl");

/// Fewer cases than this means the golden lost its coverage (it holds 42).
const MIN_REPLAY_WARP_CASES: usize = 38;

/// Fewer answered replays than this means the port declines recordings it
/// should read (33 of the 42 are answered).
const MIN_REPLAY_WARP_ANSWERED: usize = 30;

#[test]
fn warp_sessions_replay_like_the_rust_session() {
    let (cases, answered) = replay_golden("warp_session.ves", WARP_PROGRAM, REPLAY_WARP_CASES);
    assert!(cases >= MIN_REPLAY_WARP_CASES, "{cases}");
    assert!(answered >= MIN_REPLAY_WARP_ANSWERED, "{answered}");
}
