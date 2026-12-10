//! Source `Trace` effects (Beacon): the fixtures through `vesper check`.
//! Converted from the fixture tests of the root tests/trace_effects.rs. The
//! tests that run a program under the Rust trace host (span trees,
//! imported traceparents, native traced runs) stay there until the host has
//! a Vesper replacement.
mod support;
use std::path::PathBuf;

fn fixtures(kind: &str) -> Vec<PathBuf> {
    let dir = support::repo_root()
        .join("tests/fixtures/trace_effects")
        .join(kind);
    let mut files: Vec<_> = std::fs::read_dir(&dir)
        .unwrap_or_else(|e| panic!("{}: {e}", dir.display()))
        .map(|e| e.unwrap().path())
        .filter(|p| p.extension().is_some_and(|x| x == "ves"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "no fixtures in {}", dir.display());
    files
}

/// Number of accepted fixtures.
const ACCEPTED: usize = 3;

/// Number of rejected fixtures.
const REJECTED: usize = 14;

/// The diagnostics `vesper check --json` prints for `path`.
fn diagnostics(path: &str) -> (bool, Vec<serde_json::Value>) {
    let out = support::vesper()
        .args(["check", path, "--json"])
        .output()
        .unwrap();
    let json: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    (
        out.status.success(),
        json.as_array().cloned().unwrap_or_default(),
    )
}

#[test]
fn accepted_fixtures_check() {
    let files = fixtures("accept");
    assert_eq!(files.len(), ACCEPTED);
    for path in files {
        let p = path.to_str().unwrap();
        let (success, found) = diagnostics(p);
        assert!(success && found.is_empty(), "{p}: {found:?}");
        // Every accepted fixture states the span tree its run exports.
        let source = std::fs::read_to_string(&path).unwrap();
        assert!(source.starts_with("// span: "), "{p}");
    }
}

#[test]
fn rejected_fixtures_report_their_typed_diagnostic() {
    let files = fixtures("reject");
    assert_eq!(files.len(), REJECTED);
    let mut seen = std::collections::BTreeSet::new();
    for path in files {
        let source = std::fs::read_to_string(&path).unwrap();
        let expected = source
            .lines()
            .next()
            .and_then(|l| l.strip_prefix("// expect: "))
            .expect("rejected fixtures start with `// expect: E0xxx`")
            .trim()
            .to_string();
        let p = path.to_str().unwrap();
        let (success, found) = diagnostics(p);
        assert!(!success, "{p}");
        assert!(
            found.iter().any(|d| d["code"] == expected.as_str()),
            "{p}: expected {expected}, got {found:?}"
        );
        for d in &found {
            let start = d["span"]["start"].as_u64().unwrap() as usize;
            let end = d["span"]["end"].as_u64().unwrap() as usize;
            assert!(end <= source.len() && start <= end, "{p}: {d}");
        }
        seen.insert(expected);
    }
    for code in [
        "E0309", "E0401", "E0402", "E0750", "E0751", "E0752", "E0753", "E0754", "E0756", "E0757",
        "E0758",
    ] {
        assert!(seen.contains(code), "no fixture for {code}");
    }
}
