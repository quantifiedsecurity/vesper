//! `@vesper-std/unicode` against Rust: `std`'s case mapping and
//! `unicode-normalization`, both Unicode 18.0.0.
//!
//! The Vesper side is the conformance runner
//! (`packages/vesper-std/unicode/conformance`), built with the `vesper` under
//! test. It hashes the four transforms of five samples per Unicode scalar
//! value (all 1,112,064, each alone, with a following acute accent, after
//! `a`, before and after capital sigma) and checks the UCD's
//! `NormalizationTest.txt` invariants itself. The hashes must equal the ones
//! computed here from the Rust implementations: 0 differences.
//!
//! `unicode_tables_are_generated` also regenerates the tables from the UCD
//! when `VESPER_UCD_DIR` names a directory with the inputs of
//! `src/bin/unicode_tables.rs`.
mod common;

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;
use unicode_normalization::UnicodeNormalization;

const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
/// What the runner folds in after each sample.
const SAMPLE_END: u64 = 0xff;
const ACUTE: char = '\u{301}';
const SIGMA: char = '\u{3a3}';
const PINNED_UNICODE: (u8, u8, u8) = (18, 0, 0);
const CONFORMANCE_PACKAGE: &str = "packages/vesper-std/unicode/conformance";
const TABLES: [&str; 2] = ["data_norm.ves", "data_case.ves"];
const PACKAGE_SRC: &str = "packages/vesper-std/unicode/src";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/ucd/NormalizationTest.txt")
}

fn samples(c: char) -> [String; 5] {
    [
        c.to_string(),
        format!("{c}{ACUTE}"),
        format!("a{c}"),
        format!("{c}{SIGMA}"),
        format!("{SIGMA}{c}"),
    ]
}

fn scalar_hash(transform: impl Fn(&str) -> String) -> u64 {
    let mut h = FNV_OFFSET;
    let mut fold = |b: u64| h = (h ^ b).wrapping_mul(FNV_PRIME);
    for c in (0..=char::MAX as u32).filter_map(char::from_u32) {
        for s in samples(c) {
            transform(&s).bytes().for_each(|b| fold(u64::from(b)));
            fold(SAMPLE_END);
        }
    }
    h
}

/// What the runner printed, from one run shared by the tests.
fn runner_output() -> &'static str {
    static OUT: OnceLock<String> = OnceLock::new();
    OUT.get_or_init(|| {
        let dir = tempfile::tempdir().expect("temp dir");
        let exe = dir.path().join("unicode-conformance");
        let built = Command::new(common::vesper())
            .current_dir(root())
            .args(["build", CONFORMANCE_PACKAGE, "-o"])
            .arg(&exe)
            .output()
            .expect("run vesper build");
        assert!(
            built.status.success(),
            "build failed: {}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&exe)
            .arg(corpus())
            .output()
            .expect("run the runner");
        assert!(run.status.success(), "runner failed: {:?}", run.status);
        String::from_utf8(run.stdout).expect("UTF-8 report")
    })
}

fn field<'a>(report: &'a str, prefix: &str, key: &str) -> &'a str {
    let line = report
        .lines()
        .find(|l| l.starts_with(prefix))
        .unwrap_or_else(|| panic!("no {prefix:?} line in {report:?}"));
    let after = line.split(&format!("{key}=")).nth(1).expect("key");
    after.split_whitespace().next().expect("value")
}

#[test]
fn unicode_versions_are_pinned() {
    assert_eq!(unicode_normalization::UNICODE_VERSION, PINNED_UNICODE);
    assert_eq!(char::UNICODE_VERSION, PINNED_UNICODE);
}

#[test]
fn scalar_sweep_matches_rust() {
    let report = runner_output();
    let cases: [(&str, u64); 4] = [
        ("nfc", scalar_hash(|s| s.nfc().collect())),
        ("nfd", scalar_hash(|s| s.nfd().collect())),
        ("lower", scalar_hash(str::to_lowercase)),
        ("upper", scalar_hash(str::to_uppercase)),
    ];
    for (key, expected) in cases {
        assert_eq!(
            field(report, "scalars", key),
            format!("{expected:016x}"),
            "the {key} sweep differs from Rust"
        );
    }
}

#[test]
fn normalization_corpus_conforms() {
    let report = runner_output();
    let text = std::fs::read_to_string(corpus()).expect("NormalizationTest.txt");
    let lines = text
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_hexdigit()))
        .count();
    assert_eq!(field(report, "conformance", "lines"), lines.to_string());
    assert_eq!(field(report, "conformance", "failures"), "0", "{report}");
}

/// The corpus is a test of the pin too: Rust itself must pass it.
#[test]
fn rust_conforms_to_the_corpus() {
    let text = std::fs::read_to_string(corpus()).expect("NormalizationTest.txt");
    let decode = |f: &str| -> String {
        f.split_whitespace()
            .map(|h| char::from_u32(u32::from_str_radix(h, 16).unwrap()).unwrap())
            .collect()
    };
    for line in text
        .lines()
        .filter(|l| l.starts_with(|c: char| c.is_ascii_hexdigit()))
    {
        let c: Vec<String> = line.split(';').take(5).map(decode).collect();
        for s in &c[..3] {
            assert_eq!(s.nfc().collect::<String>(), c[1], "{line}");
            assert_eq!(s.nfd().collect::<String>(), c[2], "{line}");
        }
        for s in &c[3..] {
            assert_eq!(s.nfc().collect::<String>(), c[3], "{line}");
            assert_eq!(s.nfd().collect::<String>(), c[4], "{line}");
        }
    }
}

#[test]
fn unicode_tables_are_generated() {
    let Some(ucd) = std::env::var_os("VESPER_UCD_DIR") else {
        eprintln!("VESPER_UCD_DIR is not set; the table freshness check is skipped");
        return;
    };
    let out = tempfile::tempdir().expect("temp dir");
    let status = Command::new(env!("CARGO_BIN_EXE_unicode_tables"))
        .arg(ucd)
        .arg(out.path())
        .status()
        .expect("run unicode_tables");
    assert!(status.success());
    for table in TABLES {
        let committed = std::fs::read_to_string(root().join(PACKAGE_SRC).join(table)).unwrap();
        let generated = std::fs::read_to_string(out.path().join(table)).unwrap();
        assert!(
            committed == generated,
            "{PACKAGE_SRC}/{table} is stale: run `cargo run -p vesper-oracles --bin \
             unicode_tables -- <ucd-dir> {PACKAGE_SRC}`"
        );
    }
}
