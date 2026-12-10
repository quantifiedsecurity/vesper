//! Source capability effects `ConstTime`, `Realtime` and `DetFloat`
//! (design §23.2, §32.2, §36.2): fixtures through `vesper check`, typed
//! diagnostics with spans, and the verifier policy inputs.
mod support;
use std::path::PathBuf;

fn fixtures(kind: &str) -> Vec<PathBuf> {
    let dir = support::repo_root()
        .join("tests/fixtures/capability_effects")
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

fn vesper(args: &[&str]) -> std::process::Output {
    support::vesper().args(args).output().unwrap()
}

#[test]
fn accepted_fixtures_check_and_run_on_both_backends() {
    let expected = [
        ("closures.ves", "6.5"),
        ("consttime.ves", "true"),
        ("detfloat.ves", "0.75"),
        ("realtime.ves", "42"),
    ];
    let files = fixtures("accept");
    assert_eq!(files.len(), expected.len());
    for (path, (name, value)) in files.iter().zip(expected) {
        assert!(path.ends_with(name), "{}", path.display());
        let p = path.to_str().unwrap();
        let out = vesper(&["check", p]);
        assert!(
            out.status.success(),
            "{p}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        for backend in ["run", "jit"] {
            let out = vesper(&[backend, p]);
            assert!(
                out.status.success(),
                "{backend} {p}: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert_eq!(
                String::from_utf8_lossy(&out.stdout).trim(),
                value,
                "{backend} {p}"
            );
        }
    }
}

#[test]
fn fixtures_are_canonically_formatted() {
    let dir = support::repo_root().join("tests/fixtures/capability_effects");
    let out = vesper(&["fmt", "--check", dir.to_str().unwrap()]);
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `// expect: E0xxx` on the first line of a rejected fixture.
fn expected_code(source: &str) -> String {
    source
        .lines()
        .next()
        .and_then(|l| l.strip_prefix("// expect: "))
        .expect("rejected fixtures start with `// expect: E0xxx`")
        .trim()
        .to_string()
}

/// The diagnostics `vesper check --json` prints for `path`.
fn diagnostics(path: &str) -> Vec<serde_json::Value> {
    let out = vesper(&["check", path, "--json"]);
    assert!(!out.status.success(), "{path}");
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "{path}: invalid json ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    json.as_array().cloned().unwrap_or_default()
}

/// A diagnostic's span as byte offsets.
fn span(diagnostic: &serde_json::Value) -> (usize, usize) {
    (
        diagnostic["span"]["start"].as_u64().unwrap() as usize,
        diagnostic["span"]["end"].as_u64().unwrap() as usize,
    )
}

/// Converted from the root tests/capability_effects.rs.
#[test]
fn rejected_fixtures_report_typed_diagnostics_with_spans() {
    let mut codes = std::collections::BTreeSet::new();
    for path in fixtures("reject") {
        let source = std::fs::read_to_string(&path).unwrap();
        let code = expected_code(&source);
        let p = path.to_str().unwrap();
        let found = diagnostics(p);
        let d = found
            .iter()
            .find(|d| d["code"] == code.as_str())
            .unwrap_or_else(|| panic!("{p}: expected {code}, got {found:?}"));
        let (start, end) = span(d);
        assert!(
            start < end && end <= source.len(),
            "{p}: span {start}..{end}"
        );
        // The span points into the code, not the header comment.
        assert!(
            start > source.find('\n').unwrap(),
            "{p}: span {start}..{end}"
        );
        let out = vesper(&["check", p]);
        assert!(!out.status.success(), "{p}");
        assert!(
            String::from_utf8_lossy(&out.stderr).contains(&format!("[{code}]")),
            "{p}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        codes.insert(code);
    }
    // Every rule has at least one negative fixture.
    for code in [
        "E0100", "E0700", "E0701", "E0702", "E0703", "E0704", "E0705", "E0706", "E0707", "E0708",
        "E0720", "E0721", "E0722", "E0723", "E0730", "E0731",
    ] {
        assert!(codes.contains(code), "no fixture for {code}");
    }
}

/// Converted from the root tests/capability_effects.rs: programs without
/// capability effects are unaffected by the capability rules.
#[test]
fn existing_examples_check() {
    let dir = support::repo_root().join("examples");
    let mut checked = 0;
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().is_some_and(|x| x == "ves") {
            let out = vesper(&["check", path.to_str().unwrap()]);
            assert!(
                out.status.success(),
                "{}: {}",
                path.display(),
                String::from_utf8_lossy(&out.stderr)
            );
            checked += 1;
        }
    }
    assert!(checked >= 5);
}
