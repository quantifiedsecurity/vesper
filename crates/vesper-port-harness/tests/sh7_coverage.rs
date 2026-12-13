//! Runtime differential for the SH7 coverage objects (#6861, #7356).
//!
//! On Linux x86-64, run `aspect bootstrap sh7 -- coverage` from the coverage
//! builder tree, followed by `cargo test -p vesper-port-harness --test
//! sh7_coverage -- --ignored --exact sh7_coverage_matches_rust --nocapture`.
//! VESPER_SH7_COVERAGE_DIR selects the object directory. When qualifying
//! a separate builder checkout, set VESPER_SH7_COVERAGE_SOURCE to its
//! *original* case/src/lib.ves. Staging overwrites the copy with a wrapper.
//! VESPER_PORT_COMPILER must name the independent Rust compiler.

use object::{Architecture, BinaryFormat, Object, ObjectKind, ObjectSymbol};
use serde_json::{Value, json};
use std::fs::{self, File};
use std::io::{Seek, Write};
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_port_harness::COMPILER_ENV;

const SOURCE_ENV: &str = "VESPER_SH7_COVERAGE_SOURCE";
const OBJECT_DIR_ENV: &str = "VESPER_SH7_COVERAGE_DIR";
const BUFFER: &str = "__vesper_fuzz_buffer";
const ENTRY: &str = "__vesper_fuzz_case";
const DEFAULT_FUEL: u64 = 1_000_000;
const GENERATED_DRAWS: usize = 128;
const ZIGZAG_SITE: u64 = 0x8000_0000;
const EDGE_HIT_CAP: u64 = 128;
const EDGE_WORDS: usize = 2;
const RAW_COMPARISON_WORDS: usize = 3;

struct Target {
    name: &'static str,
    object: &'static str,
    draws: Vec<Vec<u64>>,
}

fn targets() -> Vec<Target> {
    let mut clamp: Vec<_> = [i64::MIN, i64::MIN + 1, -1, 0, 1, 9, 10, 11, i64::MAX]
        .into_iter()
        .map(|v| vec![v as u64])
        .collect();
    let mut choose = Vec::new();
    for enabled in [0, 1] {
        for key in [0, 1, 4659, 4660, 4661, u64::MAX] {
            choose.push(vec![enabled, key]);
        }
    }
    // Straddle the checked addition's overflow boundary at every byte.
    let max = u64::from(u8::MAX);
    let mut midpoint = vec![vec![0, 0], vec![max, max]];
    for a in 0..=max {
        midpoint.push(vec![a, max - a]);
        if a > 0 {
            midpoint.push(vec![a, max - a + 1]);
        }
    }
    let mut hash = blake3::Hasher::new();
    hash.update(b"SH7 coverage differential draws");
    let mut stream = hash.finalize_xof();
    let mut word = || {
        let mut bytes = [0; size_of::<u64>()];
        stream.fill(&mut bytes);
        u64::from_le_bytes(bytes)
    };
    for _ in 0..GENERATED_DRAWS {
        clamp.push(vec![word()]);
        midpoint.push(vec![word() & max, word() & max]);
        choose.push(vec![word() & 1, word()]);
    }
    // Give the associated function the same signed inputs as the free one.
    vec![
        Target {
            name: "Math::positive",
            object: "positive.o",
            draws: clamp.clone(),
        },
        Target {
            name: "clamp",
            object: "coverage.o",
            draws: clamp,
        },
        Target {
            name: "midpoint",
            object: "midpoint.o",
            draws: midpoint,
        },
        Target {
            name: "choose",
            object: "choose.o",
            draws: choose,
        },
    ]
}

fn input(root: &Path, key: &str, default: &str) -> PathBuf {
    let path = root.join(std::env::var_os(key).unwrap_or_else(|| default.into()));
    path.canonicalize()
        .unwrap_or_else(|e| panic!("{key}: {}: {e}", path.display()))
}

fn checked(command: &mut Command) -> Vec<u8> {
    let output = command
        .output()
        .unwrap_or_else(|e| panic!("{command:?}: {e}"));
    assert!(
        output.status.success(),
        "{command:?}: {}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stderr)
    );
    output.stdout
}

fn link(object: &Path, exe: &Path) {
    let bytes = fs::read(object).unwrap_or_else(|e| panic!("{}: {e}", object.display()));
    let file = object::File::parse(&*bytes).expect("invalid coverage object");
    assert_eq!(file.format(), BinaryFormat::Elf);
    assert_eq!(file.architecture(), Architecture::X86_64);
    assert_eq!(file.kind(), ObjectKind::Relocatable);
    let symbol = |name| {
        file.symbol_by_name(name)
            .filter(|s| s.is_definition())
            .unwrap_or_else(|| panic!("{} does not define {name}", object.display()))
    };
    symbol(ENTRY);
    let size = symbol(BUFFER).size();
    let driver = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/sh7_coverage/runner.c");
    checked(
        Command::new("cc")
            .args([
                "-std=c11",
                "-O2",
                "-Wall",
                "-Wextra",
                "-Werror",
                "-no-pie",
                "-Wl,-z,noexecstack",
            ])
            .arg(format!("-DBUFFER_BYTES={size}"))
            .arg(driver)
            .arg(object)
            .args(["-lm", "-o"])
            .arg(exe),
    );
}

// A complete campaign per process, keeping the compiled wrapper live across
// draws. A seekable input avoids deadlocks on a full request or reply pipe.
fn replies(command: &mut Command, mut input: File) -> Vec<Value> {
    input.rewind().unwrap();
    let bytes = checked(command.stdin(input));
    std::str::from_utf8(&bytes)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap_or_else(|e| panic!("{line}: {e}")))
        .collect()
}

// coverage_run reports each raw comparison as [site, predicate, lhs, rhs].
// The object stores only the ordered [site, lhs, rhs] records. The Rust
// feed additionally synthesizes a zigzag record for every signed draw.
fn raw_feed(feed: &Value, signed: bool, sites: u64) -> Vec<Value> {
    let mut raw = Vec::new();
    let mut events = feed.as_array().expect("missing coverage feed").iter();
    while let Some(event) = events.next() {
        match event.as_array().unwrap().as_slice() {
            [slot, hits] => {
                // A capped value would not prove equality of the raw counts.
                assert!((1..EDGE_HIT_CAP).contains(&hits.as_u64().unwrap()));
                raw.push(json!([slot, hits]));
            }
            [site, kind, lhs, rhs] => {
                let id = site.as_u64().unwrap();
                assert!(id < sites && kind.is_string(), "invalid comparison {event}");
                raw.push(json!([site, lhs, rhs]));
                if signed {
                    let extra = events.next().expect("missing zigzag event");
                    assert_eq!(extra[0], id | ZIGZAG_SITE);
                }
            }
            _ => panic!("unexpected feed event {event}"),
        }
    }
    raw
}

fn compare(
    reference: &Path,
    source: &Path,
    runner: &Path,
    target: &Target,
    fuel: u64,
    draws: &[Vec<u64>],
) {
    let mut requests = tempfile::tempfile().unwrap();
    let mut inputs = tempfile::tempfile().unwrap();
    let name = target.name;
    // Each session compiles exactly one target, so its first id is zero.
    writeln!(
        requests,
        "{}",
        json!({"op": "target", "name": name, "role": "target"})
    )
    .unwrap();
    writeln!(requests, "{}", json!({"op": "tail", "name": name})).unwrap();
    writeln!(requests, "{}", json!({"op": "coverage", "name": name})).unwrap();
    for args in draws {
        writeln!(
            requests,
            "{}",
            json!({"op": "coverage_run", "id": 0, "args": args})
        )
        .unwrap();
        write!(inputs, "{fuel} {}", args.len()).unwrap();
        for arg in args {
            write!(inputs, " {arg}").unwrap();
        }
        writeln!(inputs).unwrap();
    }
    let answers = replies(
        Command::new(reference)
            .args(["tool-facts", "fuzz-serve", "--source"])
            .arg(source)
            .arg("--fuel")
            .arg(fuel.to_string()),
        requests,
    );
    let [ready, signature, tail, compilation, expected @ ..] = answers.as_slice() else {
        panic!("incomplete reference setup for {name}: {answers:?}");
    };
    assert_eq!(*ready, json!({"ready": true}));
    assert_eq!(compilation["id"], 0, "{name}: {compilation}");
    let sites = compilation["comparisons"].as_u64().unwrap();
    assert!(sites > 0 && compilation["edges"].as_u64().unwrap() > 0);
    let carriers = signature["carriers"].as_array().unwrap();
    let signed = carriers.iter().any(|ty| ty == "i64");
    // Each test target declares zero or one Fail effect. Read the actual
    // effect name from the checked source instead of predicting outcomes.
    let effect = tail["tail"]
        .as_str()
        .unwrap()
        .split_once(" eff [")
        .map(|(_, row)| row.strip_suffix(']').unwrap());
    assert_eq!(signature["effectful"], effect.is_some());
    if let Some(row) = effect {
        assert!(row.starts_with("Fail[") && !row.contains(','));
    }
    let actual = replies(&mut Command::new(runner), inputs);
    assert_eq!(
        expected.len(),
        draws.len(),
        "{name}: missing reference draws"
    );
    assert_eq!(actual.len(), draws.len(), "{name}: missing SH7 draws");
    let mut returned = 0;
    let mut failed = 0;
    let mut exhausted = 0;
    let mut comparisons = 0;
    for ((args, rust), sh7) in draws.iter().zip(expected).zip(actual) {
        let context = format!("{name}{args:?}, fuel={fuel}: Rust {rust}, SH7 {sh7}");
        assert_eq!(args.len(), carriers.len(), "{context}");
        let mut outcome = rust.clone();
        let feed = outcome
            .as_object_mut()
            .unwrap()
            .remove("feed")
            .unwrap_or_else(|| panic!("{context}"));
        let raw = raw_feed(&feed, signed, sites);
        assert!(
            !raw.is_empty() && raw[0].as_array().unwrap().len() == EDGE_WORDS,
            "{context}"
        );
        comparisons += raw
            .iter()
            .filter(|r| r.as_array().unwrap().len() == RAW_COMPARISON_WORDS)
            .count();
        assert_eq!(sh7["feed"], Value::Array(raw), "{context}");
        let observed = if sh7["exhausted"] == 1 {
            exhausted += 1;
            json!({"outcome": "exhausted", "stack": sh7["stack"] == 1})
        } else if sh7["status"] == 0 {
            returned += 1;
            json!({"outcome": "returned", "result": sh7["result"]})
        } else {
            assert_eq!(sh7["status"], 1, "{context}");
            failed += 1;
            json!({"outcome": "failed", "effect": effect.expect("failure without a declared effect")})
        };
        assert_eq!(observed, outcome, "{context}");
    }
    if fuel == DEFAULT_FUEL {
        assert!(
            returned > 0 && comparisons > 0 && exhausted == 0,
            "{name}: vacuous run"
        );
        assert_eq!(failed != 0, effect.is_some(), "{name}: failure coverage");
    } else {
        assert_eq!(exhausted, draws.len(), "{name}: fuel checks");
    }
    eprintln!(
        "{name}: {returned} returned, {failed} failed, {exhausted} exhausted, {comparisons} raw comparisons"
    );
}

#[test]
#[ignore = "requires the SH7 coverage objects and independent Rust fuzz-serve"]
fn sh7_coverage_matches_rust() {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        panic!("the SH7 coverage probe emits Linux x86-64 objects");
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let reference = input(&root, COMPILER_ENV, "target/port-compiler/vesper");
    let source = input(&root, SOURCE_ENV, "tests/sh7-coverage/case/src/lib.ves");
    let objects = input(&root, OBJECT_DIR_ENV, "target/sh7-check");
    let scratch = tempfile::tempdir().unwrap();
    let mut cases = 0;
    for target in targets() {
        let runner = scratch.path().join(target.name);
        link(&objects.join(target.object), &runner);
        compare(
            &reference,
            &source,
            &runner,
            &target,
            DEFAULT_FUEL,
            &target.draws,
        );
        cases += target.draws.len();
        for fuel in [0, 1] {
            compare(
                &reference,
                &source,
                &runner,
                &target,
                fuel,
                &target.draws[..1],
            );
            cases += 1;
        }
    }
    assert!(cases > 0, "no SH7 coverage draws compared");
    println!("flip-gate differential differences=0 cases={cases}");
}
