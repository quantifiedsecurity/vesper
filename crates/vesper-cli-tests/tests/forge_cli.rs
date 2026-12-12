//! Real source parser/typed-host/resolved-lowering/checker/authority CLI pipeline.
mod support;
use serde_json::{Value, json};
use std::{
    collections::BTreeSet,
    fs,
    io::{Read, Write},
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    thread,
    time::{Duration, Instant},
};

const KEEP: &str = include_str!("../../../tests/fixtures/source_macros/keep.ves");
const REPEATED: &str = include_str!("../../../tests/fixtures/source_macros/repeated.ves");
const TRANSITIVE: &str =
    include_str!("../../../tests/fixtures/source_macros/transitive_effect.ves");
const PURE_ROW: &str = include_str!("../../../tests/fixtures/source_macros/pure_declared_row.ves");
const OVERFLOW: &str = include_str!("../../../tests/fixtures/source_macros/implicit_overflow.ves");
const RUNTIME_FAIL: &str =
    include_str!("../../../tests/fixtures/source_macros/implicit_runtime_fail.ves");
fn binary() -> PathBuf {
    let path = std::env::var_os("VESPER_SOURCE_MACROS_BINARY")
        .map(PathBuf::from)
        .unwrap_or_else(support::vesper_path);
    let exe = PathBuf::from(format!("{}.exe", path.display()));
    if exe.is_file() { exe } else { path }
}
fn output(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .by_ref()
            .take(2 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(45) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("source macro CLI timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = reader.join().unwrap();
    let stderr = errors.join().unwrap();
    assert!(stdout.len() <= 2 * 1024 * 1024 && stderr.len() <= 2 * 1024 * 1024);
    Output {
        status,
        stdout,
        stderr,
    }
}
struct Fixture {
    dir: PathBuf,
    path: PathBuf,
    source: String,
}
impl Fixture {
    fn new(source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-source-macros-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("original.ves");
        fs::write(&path, source.as_bytes()).unwrap();
        Self {
            dir,
            path,
            source: source.into(),
        }
    }
    fn command(&self, mode: &str, args: &[&str]) -> Output {
        let output = output(
            support::command(&binary())
                .args(["forge", mode])
                .arg(&self.path)
                .args(args),
        );
        assert_eq!(
            fs::read(&self.path).unwrap(),
            self.source.as_bytes(),
            "forge changed original input"
        );
        assert!(output.stdout.len() <= 2 * 1024 * 1024 && output.stderr.len() <= 2 * 1024 * 1024);
        output
    }
    fn check(&self, args: &[&str]) -> Value {
        let output = self.command("check", args);
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        let report: Value = serde_json::from_slice(&output.stdout).expect("single JSON summary");
        self.validate(&report);
        report
    }
    fn reject(&self, args: &[&str]) -> Value {
        let output = self.command("check", args);
        assert_eq!(
            output.status.code(),
            Some(1),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let report: Value =
            serde_json::from_slice(&output.stdout).expect("single rejected JSON summary");
        assert_eq!(report["schema"], "vesper.forge.source/1");
        assert_eq!(report["status"], "rejected");
        assert_eq!(report["source_map"], json!([]));
        assert!(report["message"].as_str().is_some_and(|s| !s.is_empty()));
        assert!(matches!(
            report["stage"].as_str(),
            Some(
                "parse"
                    | "expand"
                    | "resolve"
                    | "lower"
                    | "check"
                    | "authority"
                    | "ir"
                    | "resource"
                    | "unsupported"
                    | "config"
                    | "io"
            )
        ));
        let expanded = self.command("expand", args);
        assert_eq!(expanded.status.code(), Some(1));
        assert!(
            expanded.stdout.is_empty(),
            "partial failed expansion leaked to stdout"
        );
        report
    }
    fn validate(&self, report: &Value) {
        assert_eq!(report["schema"], "vesper.forge.source/1");
        assert_eq!(report["status"], "expanded_checked");
        assert_eq!(report["scope"], "tier1_source");
        assert_eq!(
            report["source_blake3"],
            blake3::hash(self.source.as_bytes()).to_hex().as_str()
        );
        assert_eq!(report["source_bytes"], self.source.len());
        let expanded = report["expanded_source"].as_str().unwrap();
        assert_eq!(report["expanded_bytes"], expanded.len());
        assert_eq!(
            report["expanded_blake3"],
            blake3::hash(expanded.as_bytes()).to_hex().as_str()
        );
        assert_ne!(report["source_blake3"], report["expanded_blake3"]);
        assert!(report["macro_definitions"].as_u64().unwrap() > 0);
        let count = usize::try_from(report["invocations"].as_u64().unwrap()).unwrap();
        assert!(count > 0);
        assert_eq!(report["audits"].as_array().unwrap().len(), count);
        assert!(!report["source_map"].as_array().unwrap().is_empty());
        for mapping in report["source_map"].as_array().unwrap() {
            range(&mapping["original"], &self.source);
            range(&mapping["expanded"], expanded);
            assert!(matches!(
                mapping["kind"].as_str(),
                Some("source" | "generated")
            ));
            assert!(mapping["macro"].is_null() || mapping["macro"].is_string());
        }
        for audit in report["audits"].as_array().unwrap() {
            assert_eq!(audit["scope"], "expanded_function");
            let invocation = range(&audit["invocation"], &self.source);
            assert!(self.source[invocation].contains("!("));
            assert!(audit["macro"].as_str().is_some_and(|s| !s.is_empty()));
        }
        for forbidden in [
            "world",
            "original_checked",
            "source_checked",
            "checked_original",
        ] {
            assert!(report.get(forbidden).is_none());
        }
    }
    fn expand(&self, args: &[&str]) -> String {
        let output = self.command("expand", args);
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }
    fn run_expanded(&self, expanded: &str) {
        self.run_value(expanded, "42");
    }
    fn run_value(&self, expanded: &str, expected: &str) {
        let path = self.dir.join("expanded.ves");
        fs::write(&path, expanded.as_bytes()).unwrap();
        let checked = output(
            support::command(&binary())
                .arg("check")
                .arg(&path)
                .arg("--json"),
        );
        assert!(
            checked.status.success(),
            "{}",
            String::from_utf8_lossy(&checked.stderr)
        );
        assert_eq!(
            serde_json::from_slice::<Value>(&checked.stdout).unwrap(),
            json!([])
        );
        let run = output(support::command(&binary()).arg("run").arg(&path));
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8(run.stdout).unwrap().trim(), expected);
        assert_eq!(fs::read(&path).unwrap(), expanded.as_bytes());
    }
    fn policy(&self, text: &str) -> PathBuf {
        let path = self.dir.join("policy.json");
        fs::write(&path, text.as_bytes()).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn range(value: &Value, source: &str) -> std::ops::Range<usize> {
    let start = usize::try_from(value["start"].as_u64().unwrap()).unwrap();
    let end = usize::try_from(value["end"].as_u64().unwrap()).unwrap();
    assert!(
        start <= end
            && end <= source.len()
            && source.is_char_boundary(start)
            && source.is_char_boundary(end)
    );
    start..end
}
fn policy(macro_name: &str, effect: &str, emits: bool, ceiling: bool) -> String {
    json!({"schema":"vesper.forge.policy/1","macro_emits":if emits{json!([{"name":macro_name,"effects":[effect]}])}else{json!([])},"caller_ceiling":if ceiling{json!([effect])}else{json!([])}}).to_string()
}

#[test]
fn actual_tier1_expansion_runs_to_42_with_two_way_hygiene_and_real_globals() {
    for source in [
        KEEP,
        include_str!("../../../tests/fixtures/source_macros/addone.ves"),
        include_str!("../../../tests/fixtures/source_macros/argument_capture.ves"),
        include_str!("../../../tests/fixtures/source_macros/reference_capture.ves"),
        include_str!("../../../tests/fixtures/source_macros/initializer.ves"),
        include_str!("../../../tests/fixtures/source_macros/global_helper.ves"),
        REPEATED,
        include_str!("../../../tests/fixtures/source_macros/block_argument.ves"),
        include_str!("../../../tests/fixtures/source_macros/literal_context.ves"),
    ] {
        let fixture = Fixture::new(source);
        let report = fixture.check(&["--json"]);
        assert_eq!(report["package"], "@local/source");
        assert_eq!(report["macro_definitions"], 1);
        assert_eq!(report["invocations"], 1);
        let expanded = fixture.expand(&[]);
        assert_eq!(
            expanded,
            report["expanded_source"].as_str().unwrap(),
            "expand must output exact checked bytes with no extra newline"
        );
        fixture.run_expanded(&expanded);
        if source.contains("fn helper()") {
            assert!(
                expanded.contains("fn helper() -> i64 { 42 }"),
                "support source must remain actual original text"
            );
        }
    }
}

#[test]
fn repeated_antiquotes_have_distinct_expanded_occurrences_and_current_hashes() {
    for (source, expected) in [
        (REPEATED.to_owned(), "42"),
        (
            format!(
                "// 🦀😀 CRLF revision\r\n{}",
                REPEATED.replace("let n = 21", "let n = 20")
            ),
            "40",
        ),
    ] {
        let fixture = Fixture::new(&source);
        let report = fixture.check(&[]);
        let expanded = report["expanded_source"].as_str().unwrap();
        let arg = source.find("twice!(n)").unwrap() + "twice!(".len();
        let spans: BTreeSet<_> = report["source_map"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|entry| entry["original"] == json!({"start":arg,"end":arg+1}))
            .map(|entry| {
                let r = range(&entry["expanded"], expanded);
                (r.start, r.end)
            })
            .filter(|(a, b)| a < b)
            .collect();
        assert!(
            spans.len() >= 2,
            "each copied slot occurrence needs current distinct provenance: {report}"
        );
        let spans: Vec<_> = spans.into_iter().collect();
        assert!(spans.windows(2).all(|w| w[0].1 <= w[1].0));
        fixture.run_value(expanded, expected);
    }
}

#[test]
fn linear_duplication_and_trailing_semicolon_fail_the_actual_normal_checker() {
    for (source, code) in [
        (
            include_str!("../../../tests/fixtures/source_macros/linear_duplicate.ves"),
            "E0303",
        ),
        (
            include_str!("../../../tests/fixtures/source_macros/trailing_unit.ves"),
            "E0200",
        ),
    ] {
        let fixture = Fixture::new(source);
        let report = fixture.reject(&[]);
        assert_eq!(report["stage"], "check", "{report}");
        let candidate = report["expanded_source"].as_str().expect(
            "a check-stage rejection retains its unaccepted candidate for diagnostic positions",
        );
        let diagnostics = report["diagnostics"].as_array().unwrap();
        let diagnostic = diagnostics
            .iter()
            .find(|d| d["code"] == code)
            .expect("genuine compiler error required");
        let primary = range(&diagnostic["span"], candidate);
        assert!(!primary.is_empty());
        if code == "E0303" {
            let earlier = diagnostic["related"]
                .as_array()
                .unwrap()
                .iter()
                .find(|d| d["message"] == "earlier ownership-taking use of this place")
                .unwrap();
            let earlier = range(&earlier["span"], candidate);
            assert!(earlier.end <= primary.start);
            assert_eq!(&candidate[earlier], &candidate[primary]);
        }
    }
}

#[test]
fn transitive_effects_require_both_actual_macro_emits_and_caller_ceiling() {
    let fixture = Fixture::new(TRANSITIVE);
    assert_eq!(fixture.reject(&[])["stage"], "authority");
    for (emits, ceiling) in [(false, true), (true, false)] {
        let text = policy("leaky", "Log", emits, ceiling);
        let path = fixture.policy(&text);
        assert_eq!(
            fixture.reject(&["--policy", path.to_str().unwrap()])["stage"],
            "authority"
        );
        assert_eq!(fs::read_to_string(path).unwrap(), text);
    }
    let path = fixture.policy(&policy("leaky", "Log", true, true));
    let args = ["--policy", path.to_str().unwrap()];
    let checked = fixture.check(&args);
    assert_eq!(
        fixture.expand(&args),
        checked["expanded_source"].as_str().unwrap()
    );
    // No runtime call here: the expanded main has an unhandled Log capability.
}

#[test]
fn unchanged_declared_rows_cannot_hide_current_implicit_failure_requirements() {
    let pure = Fixture::new(PURE_ROW);
    pure.check(&[]);
    for (source, name, argument) in [
        (OVERFLOW, "bump", "ArithOverflow"),
        (RUNTIME_FAIL, "division", "RuntimeError"),
    ] {
        let fixture = Fixture::new(source);
        let denied = fixture.reject(&[]);
        assert_eq!(denied["stage"], "authority", "{denied}");
        let path = fixture.policy(&policy(name, "builtin::Fail", false, true));
        assert_eq!(
            fixture.reject(&["--policy", path.to_str().unwrap()])["stage"],
            "authority"
        );
        let path = fixture.policy(&policy(name, "builtin::Fail", true, true));
        let checked = fixture.check(&["--policy", path.to_str().unwrap()]);
        assert!(
            checked["expanded_source"]
                .as_str()
                .unwrap()
                .contains(argument)
        );
    }
}

#[test]
fn malformed_unsupported_and_resource_inputs_never_publish_partial_acceptance() {
    for source in [
        "macro keep($x:expr)->expr{quote{$x}} fn main()->i64{unknown!(42)}",
        "macro keep($x:expr)->expr{quote{$x}} fn main()->i64{keep!(keep!(42))}",
        "macro keep($x:expr)->expr{quote{$x}} fn main()->i64{keep!()}",
        "macro keep($x:expr)->expr{quote{$x}} fn main()->i64{keep!(1,2)}",
        "macro bad($x:expr)->expr{quote{let $x=42;$x}} fn main()->i64{bad!(name)}",
        "macro bad($x:ty)->expr{quote{42}} fn main()->i64{bad!(i64)}",
        "copy struct Record { field:i64 } macro keep($x:expr)->expr{quote{$x}} fn main(in n.{field}:Record)->i64{keep!(42)}",
        "macro keep($x:expr)->expr{quote{$x}} fn main[T:mod copy]()->i64{keep!(42)}",
        "macro call($x:expr)->expr{quote{$x(2)}} fn main()->i64{call!(let a=1;a)}",
        "#[wasm_macro(component=\"file:///must-not-be-loaded.wasm\")] macro x()->expr{quote{42}} fn main()->i64{x!()}",
        "effect E[T:mod copy]{fn take(in x:T);} macro emit()->expr{quote{E::take(1)}} fn main()eff[E[u64]]{emit!()}",
    ] {
        Fixture::new(source).reject(&[]);
    }
    let source = format!("//{}\n{KEEP}", "x".repeat(128 * 1024));
    assert_eq!(Fixture::new(&source).reject(&[])["stage"], "resource");
}

#[test]
fn package_and_bounded_policy_configuration_cannot_supply_approval_or_unknown_grants() {
    let fixture = Fixture::new(KEEP);
    assert_eq!(
        fixture.check(&["--package", "@acceptance/macros"])["package"],
        "@acceptance/macros"
    );
    for package in ["@vesper/builtin", "bad package"] {
        assert_eq!(fixture.reject(&["--package", package])["stage"], "config");
    }
    for text in [
        r#"{"schema":"vesper.forge.policy/1","approved":true}"#,
        r#"{"schema":"vesper.forge.policy/1","caller_ceiling":["Unknown"]}"#,
        r#"{"schema":"vesper.forge.policy/1","caller_ceiling":[],"caller_ceiling":["builtin::Fail"]}"#,
        r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"keep","effects":[]},{"name":"keep","effects":[]}]}"#,
        r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"missing","effects":[]}]}"#,
    ] {
        let path = fixture.policy(text);
        assert_eq!(
            fixture.reject(&["--policy", path.to_str().unwrap()])["stage"],
            "config"
        );
    }
    let path = fixture.policy(&" ".repeat(65537));
    let report = fixture.reject(&["--policy", path.to_str().unwrap()]);
    assert!(matches!(
        report["stage"].as_str(),
        Some("config" | "resource")
    ));
    let expanded = fixture.command("expand", &["--json"]);
    assert_eq!(expanded.status.code(), Some(1));
    assert!(expanded.stdout.is_empty());
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper lsp` is not available in the Rust-free vesper yet")]
fn ordinary_check_and_lsp_never_implicitly_expand_unchecked_original_source() {
    let fixture = Fixture::new(KEEP);
    let old = support::command(&binary())
        .arg("check")
        .arg(&fixture.path)
        .arg("--json")
        .output()
        .unwrap();
    assert_eq!(old.status.code(), Some(1));
    assert!(
        !serde_json::from_slice::<Vec<Value>>(&old.stdout)
            .unwrap()
            .is_empty()
    );
    let uri = "file:///not-implicitly-loaded/source-macros.ves";
    let messages = [
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"capabilities":{}}}),
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{"textDocument":{"uri":uri,"version":1,"languageId":"vesper","text":KEEP}}}),
        json!({"jsonrpc":"2.0","id":2,"method":"textDocument/hover","params":{"textDocument":{"uri":uri},"position":{"line":1,"character":5},"approved":true}}),
        json!({"jsonrpc":"2.0","id":900,"method":"shutdown","params":{}}),
        json!({"jsonrpc":"2.0","method":"exit","params":{}}),
    ];
    let mut input = Vec::new();
    for message in messages {
        let body = serde_json::to_vec(&message).unwrap();
        write!(input, "Content-Length: {}\r\n\r\n", body.len()).unwrap();
        input.extend(body);
    }
    let mut child = support::command(&binary())
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let writer = thread::spawn(move || stdin.write_all(&input));
    let mut stdout = child.stdout.take().unwrap();
    let reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let mut stderr = child.stderr.take().unwrap();
    let errors = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .by_ref()
            .take(1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(45) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("macro-default stdio timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let written = writer.join().unwrap();
    let bytes = reader.join().unwrap();
    let errors = errors.join().unwrap();
    assert!(status.success(), "{}", String::from_utf8_lossy(&errors));
    written.unwrap();
    assert!(bytes.len() <= 4 * 1024 * 1024 && errors.len() <= 1024 * 1024);
    let mut cursor = std::io::Cursor::new(bytes);
    let mut replies = Vec::<Value>::new();
    while let Some(bytes) =
        vesper_lsp::read_frame(&mut cursor, vesper_lsp::ProtocolLimits::default()).unwrap()
    {
        vesper_lsp::parse_envelope(&bytes, vesper_lsp::ProtocolLimits::default()).unwrap();
        replies.push(serde_json::from_slice(&bytes).unwrap());
    }
    let publication = replies
        .iter()
        .find(|r| r["method"] == "textDocument/publishDiagnostics")
        .unwrap();
    assert_eq!(publication["params"]["vesper"]["status"], "parse_error");
    assert_eq!(
        publication["params"]["vesper"]["source_blake3"],
        blake3::hash(KEEP.as_bytes()).to_hex().as_str()
    );
    assert_eq!(
        replies.iter().find(|r| r["id"] == 2).unwrap()["error"]["code"],
        -32003
    );
}

#[test]
fn mixed_expansion_enforces_sugar_and_macro_effect_authority() {
    let src = |effects: &str| {
        format!(
            "effect Log {{ fn event(); }} fn log() eff [Log] {{ Log::event(); }} \
         macro leaky() -> expr {{ quote {{ log() }} }} \
         sugar wrapped: expr{effects} {{ rule (wrapped {{}}) => {{ leaky!() }} }} \
         fn main() eff [Log] {{ wrapped {{}} }}"
        )
    };
    let source = src("");
    let denied = Fixture::new(&source).reject(&[]);
    assert_eq!(denied["stage"], "check");
    let d = &denied["diagnostics"][0];
    assert_eq!(d["code"], "E0144");
    assert_eq!(&source[range(&d["span"], &source)], "wrapped {}");
    assert!(source[range(&d["related"][0]["span"], &source)].starts_with("rule"));
    let allowed_sugar = Fixture::new(&src(" emits eff [Log]"));
    assert_eq!(allowed_sugar.reject(&[])["stage"], "authority");
}

#[test]
fn call_and_infix_sugar_compose_in_both_directions() {
    let keep = "sugar keep: call { rule (keep!($x:expr_syntax)) => { $x } }";
    let inputs = [
        format!(
            "{keep}\nsugar select: infix(`.+`, additive, left) {{ rule ($a:expr .+ $b:expr) => {{ $b }} }}\nfn main() -> i64 {{ keep!(0 .+ 42) }}"
        ),
        format!(
            "{keep}\nsugar select: infix(`.+`, additive, left) {{ rule ($a:expr .+ $b:expr) => {{ keep!($b) }} }}\nfn main() -> i64 {{ 0 .+ 42 }}"
        ),
    ];
    for source in &inputs {
        let fixture = Fixture::new(source);
        let report = fixture.command("check", &[]);
        assert!(
            report.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&report.stderr),
            String::from_utf8_lossy(&report.stdout)
        );
        let report: Value = serde_json::from_slice(&report.stdout).unwrap();
        assert_eq!(
            report["source_blake3"],
            blake3::hash(source.as_bytes()).to_hex().as_str()
        );
        let expanded = fixture.expand(&[]);
        assert_eq!(report["expanded_source"], expanded);
        let mappings = report["source_map"].as_array().unwrap();
        assert!(mappings.iter().any(|mapping| {
            mapping["kind"] == "source" && &source[range(&mapping["original"], source)] == "42"
        }));
        for mapping in mappings {
            range(&mapping["original"], source);
            range(&mapping["expanded"], &expanded);
        }
        fixture.run_expanded(&expanded);
        let evaluated = output(support::command(&binary()).arg("run").arg(&fixture.path));
        assert!(
            evaluated.status.success(),
            "{}",
            String::from_utf8_lossy(&evaluated.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&evaluated.stdout).trim(), "42");
    }
}

fn assert_sugar_run(source: &str, expected: i64) {
    let fixture = Fixture::new(source);
    let result = output(support::command(&binary()).arg("run").arg(&fixture.path));
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&result.stdout).trim(),
        expected.to_string()
    );
}

#[test]
fn sugar_repeated_expression_evaluates_an_inout_call_once() {
    let source = r#"sugar twice: expr {
    rule (twice $x:expr $body:block) => { wrapping_add($x, $x) }
}
fn tick(inout calls: i64) -> i64 {
    calls = wrapping_add(calls, 1);
    calls
}
fn main() -> i64 {
    let mut calls: i64 = 0;
    let value = twice tick(inout calls) {};
    wrapping_add(wrapping_mul(calls, 10), value)
}"#;
    assert_sugar_run(source, 12);
}

#[test]
fn sugar_template_binder_does_not_capture_a_caller_local() {
    let source = r#"sugar combine: expr {
    rule (combine $x:expr $body:block) => {{
        let shadow: i64 = 1000;
        wrapping_add($x, shadow)
    }}
}
fn main() -> i64 {
    let shadow: i64 = 17;
    combine shadow {}
}"#;
    assert_sugar_run(source, 1017);
}

#[test]
fn sugar_statement_tail_stops_at_the_inner_block() {
    let source = r#"sugar bias: stmt {
    rule (bias $amount:expr; $..rest:stmts) => {{
        let left = $amount;
        let right = { $..rest };
        wrapping_add(left, right)
    }}
}
fn main() -> i64 {
    let result = { bias 5; let base: i64 = 7; base };
    wrapping_mul(result, 2)
}"#;
    assert_sugar_run(source, 24);
}

#[test]
fn scope_cleanup_runs_once_before_resuming_each_exit() {
    let source = r#"sugar defer:stmt {
 rule (defer $cleanup:block $..rest:scope) => {{
     let exit = $..rest;
     $cleanup;
     exit.resume()
 }}
}
fn early(inout n:i64, flag: bool)->i64 {
 defer { n = wrapping_add(n,1); }
 if flag { return 3; } 4
}
fn failed(inout n:i64)->i64 eff [Fail[RuntimeError]] {
 defer { n = wrapping_add(n,1); }
 Fail::raise(RuntimeError::DivisionByZero)
}
fn main()->i64 {
 let mut n:i64=0;
 let a=early(inout n, true);
 let b=early(inout n, false);
 let v = loop {
     defer { n = wrapping_add(n,1); }
     if n < 4 {continue;} break 5;
 };
 let d=handle Fail[RuntimeError] in { failed(inout n) } with {return v=>v, raise(e,_)=>7,};
 wrapping_add(wrapping_add(a,b),wrapping_add(wrapping_add(v,d), n))
}"#;
    assert_sugar_run(source, 25);
}

#[test]
fn memoized_holes_keep_their_evaluation_order_in_calls_branches_and_loops() {
    let source = r#"
sugar sampled:expr {
    rule (sampled $before:expr then $sample:expr $b:block) => {
        digits($before, $sample, $sample)
    }
}
sugar sum_three:expr {
    rule (sum_three $sample:expr $b:block) => {{
        let mut sum: i64 = 0;
        for i in 0..3 { sum = wrapping_add(sum, $sample); }
        sum
    }}
}
sugar skipped:expr {
    rule (skipped $sample:expr $b:block) => {
        if false { wrapping_add($sample, $sample) } else { 0 }
    }
}
fn tick(inout count: i64) -> i64 { count = wrapping_add(count, 1); count }
fn digits(first: i64, second: i64, third: i64) -> i64 {
    wrapping_add(wrapping_mul(first, 100), wrapping_add(wrapping_mul(second, 10), third))
}
fn main()->i64 {
    let mut count: i64 = 0;
    let ordered = sampled tick(inout count) then tick(inout count) {};
    let sum = sum_three tick(inout count) {};
    let zero = skipped tick(inout count) {};
    wrapping_add(wrapping_add(ordered, sum), wrapping_add(zero, count))
}"#;
    // digits(1, 2, 2), three uses of 3, zero skipped uses, final counter 3.
    assert_sugar_run(source, 134);
}

#[test]
fn sugar_definition_free_helper_survives_a_same_named_caller_binding() {
    assert_sugar_run(
        "fn helper(x:i64)->i64{wrapping_mul(x,2)} sugar apply:expr {rule(apply $x:expr $body:block)=>{helper($x)}} fn main()->i64{let helper=21;apply helper {} }",
        42,
    );
}

#[test]
fn nested_scope_cleanups_use_lifo_order_on_return_and_option_question() {
    let source = r#"sugar defer:stmt {
 rule (defer $cleanup:block $..rest:scope) => {{
     let exit = $..rest;
     $cleanup;
     exit.resume()
 }}
}
fn f(inout n:i64,x:Option[i64])->Option[i64] {
 defer {n=wrapping_add(wrapping_mul(n,10),1);}
 defer {n=wrapping_add(wrapping_mul(n,10),2);}
 loop {let v=x?; return Some(wrapping_add(v,1));}
}
fn main()->i64 {
 let mut n:i64=0;
 let a=f(inout n,Some(3));
 let b=f(inout n,None);
 match a { Some(4) => match b { None => n, Some(_) => 0, }, _ => 0, }
}"#;
    assert_sugar_run(source, 2121);
}

#[test]
fn generated_item_defines_a_function_called_by_main() {
    assert_sugar_run(
        r#"sugar define : item {
        rule (define $name:ident $body:block) => { fn $name() -> i64 $body }
    }
    define answer { 42 }
    fn main() -> i64 { answer() }"#,
        42,
    );
}

#[test]
fn tagged_strings_and_braces_execute_the_declared_rules() {
    assert_sugar_run(
        r#"sugar num : tag { rule (num{ $n:expr }) => { $n } }
    sugar text : tag { rule (text $s:expr) => { $s } }
    fn main() -> i64 { if text"alpha" == "alpha" { num{42} } else { 0 } }"#,
        42,
    );
}

#[test]
fn repeated_arguments_keep_each_value_and_position() {
    assert_sugar_run(
        r#"sugar tuple : tag {
        rule (tuple{ $( $x:expr ),+ }) => { ($( $x ),+) }
    }
    fn main() -> i64 {
        let (a, b, c) = tuple{12, 16, 14};
        if a == 12 && b == 16 && c == 14 { 42 } else { 0 }
    }"#,
        42,
    );
}

#[test]
fn sugar_tests_isolate_expected_errors_and_keep_policy_checks() {
    for (source, code) in [
        (
            r#"sugar twice: call { rule (twice!($x:expr)) => { wrapping_add($x, $x) } }
fn answer() -> u64 { twice!(21u64) }
test {
    @test(expect_error = E0200)
    fn wrong(x: u64) -> u64 { !x }
    @test
    fn neighbor() -> bool { answer() == 42 }
}"#,
            "E0200",
        ),
        (
            r#"effect Log { fn event(); }
fn log() eff [Log] { Log::event(); }
sugar silent: call { rule (silent!()) => { log() } }
test {
    @test(expect_error = E0144)
    fn wrong() eff [Log] { silent!() }
    @test
    fn neighbor() -> bool { true }
}"#,
            "E0144",
        ),
    ] {
        let fixture = Fixture::new(source);
        for filter in [None, Some("neighbor"), Some("wrong")] {
            let mut command = support::command(&binary());
            command
                .arg("test")
                .arg(&fixture.path)
                .args(["--json", "--no-cache"]);
            if let Some(name) = filter {
                command.args(["--filter", name]);
            }
            let result = output(&mut command);
            let report: Value = serde_json::from_slice(&result.stdout).unwrap();
            assert!(result.status.success(), "{source}: {report}");
            assert_eq!(report["passed"], true, "{report}");
            let cases = report["files"][0]["tests"].as_array().unwrap();
            assert_eq!(
                cases.len(),
                if filter.is_some() { 1 } else { 2 },
                "{report}"
            );
            for case in cases {
                if let Some(name) = filter {
                    assert_eq!(case["name"], name);
                }
                let attribute_line = |attribute: &str| {
                    source
                        .lines()
                        .position(|line| line.trim() == attribute)
                        .unwrap()
                        + 1
                };
                assert_eq!(case["column"], 5, "{report}");
                if case["name"] == "wrong" {
                    assert_eq!(
                        case["line"],
                        attribute_line(&format!("@test(expect_error = {code})"))
                    );
                    assert_eq!(case["message"], format!("matched {code}"));
                } else {
                    assert_eq!(case["name"], "neighbor");
                    assert_eq!(case["line"], attribute_line("@test"));
                    assert_eq!(case["result"], "true");
                }
            }
        }
    }
}

#[test]
fn standalone_test_file_discovers_and_runs_tag_and_call_sugar_cases() {
    let fixture = Fixture::new(
        r#"sugar keep: call { rule (keep!($x:expr_syntax)) => { $x } }
    sugar literal : tag { rule (literal{ $n:expr }) => { $n } }
    test {
        fn test_mixed() -> bool { keep!(literal{true}) }
        // @case positive(true)
        fn test_case_mixed(value: bool) -> bool { keep!(literal{value}) }
    }"#,
    );
    let result = output(
        support::command(&binary())
            .arg("test")
            .arg(&fixture.path)
            .arg("--json"),
    );
    let report: Value = serde_json::from_slice(&result.stdout).unwrap();
    assert!(result.status.success(), "{report}");
    assert_eq!(report["total"], 2);
    assert_eq!(report["passed"], true);
    let names: Vec<_> = report["files"][0]["tests"]
        .as_array()
        .unwrap()
        .iter()
        .map(|test| test["name"].as_str().unwrap())
        .collect();
    assert!(names.contains(&"test_mixed"));
    assert!(names.contains(&"test_case_mixed::positive"));
}

#[test]
fn sugar_expands_in_match_pattern_and_exposes_the_callers_binder() {
    assert_sugar_run(
        "sugar present:pat {rule(present $p:pat)=>{Option::Some($p)}} fn main()->i64{match Option::Some(42) { present found => found, Option::None => 0 }}",
        42,
    );
}

#[test]
fn ordinary_builds_skip_unresolved_sugar_in_disabled_test_blocks() {
    let source = r#"sugar literal: tag { rule (literal{ $n:expr }) => { $n } }
    test { fn test_future() -> bool { missing_sugar {} } }
    fn main() -> i64 { literal{42} }"#;
    let mixed = r#"sugar keep: call { rule (keep!($x:expr_syntax)) => { $x } }
    sugar literal: tag { rule (literal{ $n:expr }) => { $n } }
    test { fn broken() { let missing = ; } }
    fn main() -> i64 { keep!(literal{42}) }"#;
    for (source, expected_error) in [(source, "E0142"), (mixed, "E0002")] {
        assert_sugar_run(source, 42);
        let fixture = Fixture::new(source);
        let enabled = output(
            support::command(&binary())
                .args(["check", "--include-tests", "--json"])
                .arg(&fixture.path),
        );
        assert!(!enabled.status.success());
        let diagnostics: Vec<Value> = serde_json::from_slice(&enabled.stdout).unwrap();
        assert_eq!(diagnostics[0]["code"], expected_error);
    }
}
