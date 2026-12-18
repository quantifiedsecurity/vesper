//! `vesper sim record|replay`: the command front of the session driver in
//! Vesper (#8268). The answers are those of crates/vesper-sim-session's
//! `vesper-sim` binary for the same arguments and files.
mod support;

use std::{
    fs,
    path::PathBuf,
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

const USAGE: &str = "vesper-sim: usage: vesper-sim record <source.ves> <scenario.json> [recording.json]\n       vesper-sim replay <source.ves> <scenario.json> <recording.json>\n";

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

fn failed(output: &Output) -> String {
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    String::from_utf8(output.stderr.clone()).unwrap()
}

#[test]
fn wrong_arguments_print_the_usage() {
    let f = Fixture::new();
    for args in [
        &[][..],
        &["record", "a"],
        &["replay", "a", "b"],
        &["other", "a", "b"],
        &["replay", "a", "b", "c", "d"],
        &["bogus", "a", "b", "c"],
    ] {
        assert_eq!(failed(&f.sim(args)), USAGE, "{args:?}");
    }
}

#[test]
fn an_unreadable_file_names_the_path_and_the_error() {
    let f = Fixture::new();
    f.write("ok.ves", "fn main() {}\n");
    // The host's own words for a missing file, as `read_to_string` of the
    // Rust driver prints them (Unix and Windows differ).
    let missing = |name: &str| fs::read_to_string(f.0.join(name)).unwrap_err().to_string();
    assert_eq!(
        failed(&f.sim(&["record", "missing.ves", "scenario.json"])),
        format!(
            "vesper-sim: cannot read missing.ves: {}\n",
            missing("missing.ves")
        )
    );
    assert_eq!(
        failed(&f.sim(&["record", "ok.ves", "missing.json"])),
        format!(
            "vesper-sim: cannot read missing.json: {}\n",
            missing("missing.json")
        )
    );
}

#[test]
fn rejected_source_lists_every_diagnostic() {
    let f = Fixture::new();
    f.write("bad.ves", "fn main( {\n");
    f.write("scenario.json", "{}");
    let stderr = failed(&f.sim(&["record", "bad.ves", "scenario.json"]));
    assert!(
        stderr.starts_with("vesper-sim: source rejected: E0002: "),
        "{stderr}"
    );
    assert!(stderr.contains("; E0002: "), "{stderr}");
}

#[test]
fn a_malformed_scenario_is_an_invalid_scenario() {
    let f = Fixture::new();
    f.write("ok.ves", "fn main() {}\n");
    f.write("truncated.json", "{\"format\":\"vesper-sim-scenario\"\n");
    assert_eq!(
        failed(&f.sim(&["record", "ok.ves", "truncated.json"])),
        "vesper-sim: invalid scenario: EOF while parsing an object at line 2 column 0\n"
    );
    f.write(
        "big.json",
        &format!("{{\"x\":\"{}\"}}", "a".repeat(1 << 20)),
    );
    assert_eq!(
        failed(&f.sim(&["record", "ok.ves", "big.json"])),
        "vesper-sim: invalid scenario: scenario exceeds the 1 MiB bound\n"
    );
}

/// Scenario texts with what `Scenario::from_json` and the header checks of
/// `scenario::validate` said of each (`null`: they accept it). Recorded from
/// serde_json 1.0 over the Rust `Scenario` types (without a `model`
/// section) for every one-field mutation of a base scenario: each field
/// removed, replaced by a value of every JSON kind, given an unknown or a
/// duplicate sibling, or written as a positional array.
const SCENARIO_DECODE: &str = include_str!("../../../tests/fixtures/sim/scenario_decode.jsonl");

/// What the command prints for a scenario the decode and the header accept.
const NOT_PORTED: &str =
    "vesper-sim: the session of this command is not ported to Vesper yet (#8268)\n";

/// Fewer cases than this means the golden lost its coverage (it holds 211).
const MIN_DECODE_CASES: usize = 200;

#[test]
fn scenario_decode_answers_like_serde_json() {
    let f = Fixture::new();
    f.write("ok.ves", "fn main() {}\n");
    let mut cases = 0;
    for line in SCENARIO_DECODE.lines() {
        let case: serde_json::Value = serde_json::from_str(line).unwrap();
        let input = case["input"].as_str().unwrap();
        f.write("scenario.json", input);
        let expected = match case["expected"].as_str() {
            Some(message) => format!("vesper-sim: invalid scenario: {message}\n"),
            None => NOT_PORTED.to_string(),
        };
        assert_eq!(
            failed(&f.sim(&["record", "ok.ves", "scenario.json"])),
            expected,
            "{input}"
        );
        cases += 1;
    }
    assert!(cases >= MIN_DECODE_CASES, "{cases}");
}
