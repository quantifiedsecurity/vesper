use std::path::{Path, PathBuf};
use vesper_codegen_verified::stage1::{Stage1Lock, VerifiedRecord};
use vesper_codegen_verified::stage1_record::{CORPUS_DIR, PROBE_NAME, byte_class_checksum, record};

const TARGET: &str = "x86_64-unknown-linux-gnu";
/// Any tracked file stands in for the runner source in these tests.
const RUNNER: &str = "bootstrap/byte-class-probe.ves";
const COMMITTED_PROBE_RESULT: i64 = 7856525685952484840;
const SAMPLE_DIGEST: i64 = 1234567890123;

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn corpus_names() -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(root().join(CORPUS_DIR))
        .unwrap()
        .filter_map(|e| {
            let path = e.unwrap().path();
            (path.extension()? == "ves")
                .then(|| path.file_stem().unwrap().to_str().unwrap().to_owned())
        })
        .collect();
    names.push(PROBE_NAME.into());
    names
}

fn evidence(tag: &str, unavailable: &[&str]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("stage1-record-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    for name in corpus_names() {
        let word = if name == PROBE_NAME {
            byte_class_checksum()
        } else {
            SAMPLE_DIGEST
        };
        let put = |suffix: &str, text: &str| {
            std::fs::write(dir.join(format!("{name}.{suffix}")), text).unwrap()
        };
        put("object", &format!("object {name}"));
        put("result", &format!("{word}\n"));
        put("evaluated", &format!("{word}\n"));
        if unavailable.contains(&name.as_str()) {
            put("unavailable", "unsupported: sample refusal\n");
        } else {
            put("verified", &format!("elf {name}"));
            put("verified.result", &format!("{word}\n"));
        }
    }
    dir
}

#[test]
fn probe_checksum_is_the_committed_one() {
    assert_eq!(byte_class_checksum(), COMMITTED_PROBE_RESULT);
}

#[test]
fn records_every_program_and_round_trips() {
    let dir = evidence("ok", &[]);
    let lock = record(&root(), &dir, TARGET, b"seed", RUNNER).unwrap();
    assert_eq!(lock.programs.len(), corpus_names().len());
    lock.require_cross_backend().unwrap();
    assert_eq!(
        Stage1Lock::parse(lock.to_toml().unwrap().as_bytes()).unwrap(),
        lock
    );
    let again = record(&root(), &dir, TARGET, b"seed", RUNNER).unwrap();
    assert_eq!(lock, again);
    let other_seed = record(&root(), &dir, TARGET, b"other", RUNNER).unwrap();
    assert_ne!(lock.seed_binary, other_seed.seed_binary);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_typed_refusal_is_recorded_not_hidden() {
    let dir = evidence("refusal", &["fib"]);
    let lock = record(&root(), &dir, TARGET, b"seed", RUNNER).unwrap();
    let fib = lock.programs.iter().find(|p| p.name == "fib").unwrap();
    assert!(matches!(fib.verified, VerifiedRecord::Unavailable { .. }));
    assert!(lock.require_cross_backend().is_err());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn disagreeing_results_and_wrong_program_sets_are_rejected() {
    let dir = evidence("bad", &[]);
    std::fs::write(dir.join("gcd.evaluated"), "5\n").unwrap();
    assert!(record(&root(), &dir, TARGET, b"seed", RUNNER).is_err());
    std::fs::write(dir.join("gcd.evaluated"), format!("{SAMPLE_DIGEST}\n")).unwrap();
    std::fs::write(dir.join(format!("{PROBE_NAME}.evaluated")), "0\n").unwrap();
    assert!(record(&root(), &dir, TARGET, b"seed", RUNNER).is_err());
    std::fs::write(
        dir.join(format!("{PROBE_NAME}.evaluated")),
        format!("{}\n", byte_class_checksum()),
    )
    .unwrap();
    std::fs::remove_file(dir.join("gcd.result")).unwrap();
    assert!(record(&root(), &dir, TARGET, b"seed", RUNNER).is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
