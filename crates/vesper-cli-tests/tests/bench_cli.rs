mod support;

use serde_json::Value;
use std::{
    fs,
    io::{BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Output, Stdio},
    sync::atomic::{AtomicU64, Ordering},
    time::{Duration, Instant},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vesper-bench-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn source(&self, name: &str, text: &str) -> PathBuf {
        let path = self.0.join(name);
        fs::write(&path, text.as_bytes()).unwrap();
        path
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn run(args: &[&str]) -> Output {
    let mut child = support::vesper()
        .arg("bench")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let err = std::thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr.read_to_end(&mut bytes).unwrap();
        bytes
    });
    let start = Instant::now();
    let mut timed_out = false;
    while child.try_wait().unwrap().is_none() {
        if start.elapsed() > Duration::from_secs(20) {
            timed_out = true;
            child.kill().unwrap();
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    let status = child.wait().unwrap();
    let output = Output {
        status,
        stdout: out.join().unwrap(),
        stderr: err.join().unwrap(),
    };
    assert!(
        !timed_out,
        "source benchmark did not finish within the test deadline"
    );
    output
}
fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout).unwrap_or_else(|error| {
        panic!(
            "{error}: stdout={} stderr={}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}
fn path(path: &Path) -> &str {
    path.to_str().unwrap()
}

#[test]
fn lens_measures_the_open_snapshot_and_refreshes_its_title() {
    use serde_json::json;
    const COMMAND: &str = "vesper.runBenchmark";
    const DEADLINE: Duration = Duration::from_secs(30);
    // The lens benchmarks with the compiler under test, which answers
    // `vesper bench` itself since #6650.
    let mut server = support::vesper();
    server.env("VESPER_LENS_COMPILER", support::vesper_path());
    let mut child = server
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut input = child.stdin.take().unwrap();
    let mut output = BufReader::new(child.stdout.take().unwrap());
    let (tx, rx) = std::sync::mpsc::channel();
    let reader = std::thread::spawn(move || {
        while let Some(bytes) = support::read_frame(&mut output) {
            tx.send(serde_json::from_slice::<Value>(&bytes).unwrap())
                .unwrap();
        }
    });
    let mut send = |message: Value| {
        let bytes = serde_json::to_vec(&message).unwrap();
        write!(input, "Content-Length: {}\r\n\r\n", bytes.len()).unwrap();
        input.write_all(&bytes).unwrap();
    };
    let next = || rx.recv_timeout(DEADLINE).unwrap();
    let uri = "untitled:unsaved benchmark";
    let text = "// 😀\r\nfn helper(x:u64)->u64{x}\r\nfn kernel()->u64{helper(42)}";
    send(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
        "capabilities":{"workspace":{"codeLens":{"refreshSupport":true}}}}}),
    );
    assert!(
        next()["result"]["capabilities"]["executeCommandProvider"]["commands"]
            .as_array()
            .unwrap()
            .contains(&json!(COMMAND))
    );
    send(json!({"jsonrpc":"2.0","method":"initialized","params":{}}));
    send(
        json!({"jsonrpc":"2.0","method":"textDocument/didOpen","params":{
        "textDocument":{"uri":uri,"version":1,"languageId":"vesper","text":text}}}),
    );
    assert_eq!(next()["params"]["diagnostics"], json!([]));
    let lenses = |id: i32| {
        json!({"jsonrpc":"2.0","id":id,"method":"textDocument/codeLens",
        "params":{"textDocument":{"uri":uri}}})
    };
    let benchmark = |msg: Value| {
        let matches: Vec<_> = msg["result"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|l| l["command"]["command"] == COMMAND)
            .collect();
        assert_eq!(matches.len(), 1, "{msg}");
        assert_eq!(
            matches[0]["range"]["start"],
            json!({"line":2,"character":0})
        );
        matches[0]["command"].clone()
    };
    send(lenses(2));
    let command = benchmark(next());
    assert_eq!(command["title"], "Run benchmark");
    assert_eq!(
        command["arguments"],
        json!([{"uri":uri,"version":1,"function":"kernel"}])
    );
    send(
        json!({"jsonrpc":"2.0","id":3,"method":"workspace/executeCommand",
        "params":{"command":COMMAND,"arguments":command["arguments"]}}),
    );
    let reply = next();
    let data = &reply["result"];
    assert_eq!(data["status"], "measured", "{reply}");
    assert_eq!(data["candidate"]["entry"], "kernel");
    assert_eq!(
        data["candidate"]["source_blake3"],
        blake3::hash(text.as_bytes()).to_hex().as_str()
    );
    assert_eq!(data["signed_rank"]["gate"], "none");
    assert_eq!(data["analysis"]["gate_decision"], Value::Null);
    assert_eq!(next()["method"], "workspace/codeLens/refresh");
    send(lenses(4));
    let (mut elapsed, mut calls) = (0u128, 0u128);
    for pair in data["pairs"].as_array().unwrap() {
        elapsed += pair["candidate_total_ns"]
            .as_str()
            .unwrap()
            .parse::<u128>()
            .unwrap();
        calls += u128::from(pair["operations_per_arm"].as_u64().unwrap());
    }
    assert_eq!(
        benchmark(next())["title"],
        format!("Benchmark: {} ns/op (rerun)", elapsed.div_ceil(calls))
    );
    send(
        json!({"jsonrpc":"2.0","method":"textDocument/didChange","params":{
        "textDocument":{"uri":uri,"version":2},
        "contentChanges":[{"text":text.replace("42", "43")}]}}),
    );
    assert_eq!(next()["params"]["diagnostics"], json!([]));
    send(lenses(5));
    assert_eq!(benchmark(next())["title"], "Run benchmark");
    send(json!({"jsonrpc":"2.0","id":6,"method":"shutdown"}));
    assert_eq!(next()["id"], 6);
    send(json!({"jsonrpc":"2.0","method":"exit"}));
    drop(input);
    assert!(child.wait().unwrap().success());
    reader.join().unwrap();
}

#[test]
fn real_source_arms_compile_once_then_execute_exact_counts() {
    let fixture = Fixture::new();
    let candidate_text = "fn helper()->u64{42} fn main()->u64{helper()}";
    let baseline_text = "fn reference()->u64{41}";
    let candidate = fixture.source("candidate.ves", candidate_text);
    let baseline = fixture.source("baseline.ves", baseline_text);
    let output = run(&[
        path(&candidate),
        "--baseline",
        path(&baseline),
        "--baseline-entry",
        "reference",
        "--samples",
        "6",
        "--warmup",
        "0",
        "--iterations",
        "8",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = report(&output);
    assert_eq!(data["schema"], "vesper.bench/1");
    assert_eq!(data["status"], "measured");
    assert_eq!(data["provider"], "std::time::Instant");
    assert_eq!(data["unit"], "nanoseconds");
    assert_eq!(data["body_calls"], 192);
    assert_eq!(data["pairs"].as_array().unwrap().len(), 6);
    for arm in ["candidate", "baseline"] {
        assert_eq!(data[arm]["jit"]["modules"], 1);
        assert_eq!(data[arm]["jit"]["compilations"], 1);
        assert_eq!(data[arm]["jit"]["runs"], 96);
    }
    assert_eq!(data["candidate"]["jit"]["defined_functions"], 2);
    assert_eq!(data["baseline"]["jit"]["defined_functions"], 1);
    assert_ne!(
        data["candidate"]["source_blake3"],
        data["baseline"]["source_blake3"]
    );
    assert_eq!(data["evidence"]["hardware_pmu"], "unavailable");
    assert!(data.get("signed_rank").is_none());
    assert!(data["analysis"]["gate_decision"].is_null());
    assert!(data["pairs"][0]["regression_basis_points"]["floor"].is_string());
    assert_eq!(fs::read(&candidate).unwrap(), candidate_text.as_bytes());
    assert_eq!(fs::read(&baseline).unwrap(), baseline_text.as_bytes());
}

#[test]
fn signed_rank_reports_the_actual_measured_pairs_without_changing_the_gate() {
    let fixture = Fixture::new();
    let source = fixture.source("signed-rank.ves", "fn main()->u64{42}");
    let output = run(&[
        path(&source),
        "--samples",
        "6",
        "--warmup",
        "0",
        "--iterations",
        "128",
        "--signed-rank",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = report(&output);
    assert_eq!(data["status"], "measured");
    assert!(data["analysis"]["gate_decision"].is_null());
    let rank = &data["signed_rank"];
    assert_eq!(rank["source"], "measured epochs");
    assert_eq!(rank["unit"], "nanoseconds");
    assert_eq!(rank["gate"], "none");
    let samples: Vec<_> = data["pairs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|pair| {
            let baseline = pair["baseline_total_ns"].as_str().unwrap().parse().unwrap();
            let candidate = pair["candidate_total_ns"]
                .as_str()
                .unwrap()
                .parse()
                .unwrap();
            let operations = pair["operations_per_arm"].as_u64().unwrap();
            vesper_bench::PairedSample::new(baseline, candidate, operations).unwrap()
        })
        .collect();
    match vesper_bench::signed_rank_exact_paired_samples(&samples) {
        Ok(expected) => {
            assert_eq!(rank["status"], "available");
            assert_eq!(
                rank["probability"]["numerator"],
                expected.numerator.to_string()
            );
            assert_eq!(
                rank["probability"]["denominator"],
                expected.denominator.to_string()
            );
        }
        Err(vesper_bench::SignedRankError::NoNonzeroDifferences) => {
            assert_eq!(rank["status"], "unavailable");
            assert_eq!(rank["reason"], "NoNonzeroDifferences");
        }
        Err(error) => panic!("unexpected rank error: {error}"),
    }
}

#[test]
fn measurement_only_and_requested_insufficient_gate_have_different_exit_contracts() {
    let fixture = Fixture::new();
    let source = fixture.source("main.ves", "fn main()->u64{42}");
    let args = [
        path(&source),
        "--samples",
        "1",
        "--warmup",
        "0",
        "--iterations",
        "8",
        "--json",
    ];
    let measured = run(&args);
    assert!(
        measured.status.success(),
        "{}",
        String::from_utf8_lossy(&measured.stderr)
    );
    assert_eq!(report(&measured)["status"], "measured");
    assert!(report(&measured)["analysis"]["interval"].is_null());
    let mut gated_args = args.to_vec();
    gated_args.extend(["--max-regression-bp", "1000000", "--signed-rank"]);
    let gated = run(&gated_args);
    assert!(!gated.status.success());
    let data = report(&gated); // Exactly one JSON document, including on gate failure.
    assert_eq!(data["status"], "inconclusive");
    assert_eq!(data["signed_rank"]["gate"], "none");
    assert_eq!(data["analysis"]["gate_decision"], "Inconclusive");
    assert_eq!(
        data["analysis"]["inconclusive_reason"],
        "InsufficientEpochs"
    );
}

#[test]
fn unsupported_source_and_invalid_arguments_never_enter_measurement() {
    let fixture = Fixture::new();
    for (name, source) in [
        ("recursive", "fn main()->u64{main()}"),
        ("aggregate", "fn main(){let x=0;let x=(x,x);let x=(x,x);}"),
        ("invalid", "fn main()->u64{missing}"),
    ] {
        let file = fixture.source(&format!("{name}.ves"), source);
        let output = run(&[path(&file), "--json"]);
        assert!(!output.status.success(), "{name}");
        let data = report(&output);
        assert_eq!(data["status"], "error");
        assert!(data.get("pairs").is_none());
        assert_eq!(fs::read(file).unwrap(), source.as_bytes());
    }
    for args in [
        vec!["--json"],
        vec!["missing.ves", "--samples", "0", "--json"],
        vec!["missing.ves", "--iterations", "65537", "--json"],
        vec![
            "missing.ves",
            "--samples",
            "64",
            "--warmup",
            "64",
            "--iterations",
            "65536",
            "--json",
        ],
        vec!["missing.ves", "--max-regression-bp", "-10000", "--json"],
        vec!["missing.ves", "--unknown", "--json"],
    ] {
        let output = run(&args);
        assert!(!output.status.success());
        assert_eq!(report(&output)["status"], "error");
    }
    assert!(run(&["--help"]).status.success());
}

#[test]
fn metric_flags_validate_and_help_names_real_provider_scope() {
    let help = run(&["--help"]);
    assert!(help.status.success());
    let text = String::from_utf8(help.stdout).unwrap();
    assert!(text.contains("--pmu"));
    assert!(text.contains("--metric time|cycles|instructions"));
    assert!(text.contains("no clock fallback"));
    for args in [
        vec!["missing.ves", "--metric", "bytes", "--json"],
        vec!["missing.ves", "--metric", "--json"],
        vec!["missing.ves", "--pmu=true", "--json"],
    ] {
        let output = run(&args);
        assert!(!output.status.success());
        assert_eq!(report(&output)["status"], "error");
    }
}

#[test]
fn requested_hardware_metrics_are_real_or_structured_unavailable_without_fallback() {
    let fixture = Fixture::new();
    let source_text = "fn main()->u64{42}";
    let source = fixture.source("pmu.ves", source_text);
    // Each child is authoritative: availability can change between processes.
    for metric in ["time", "cycles", "instructions"] {
        let output = run(&[
            path(&source),
            "--metric",
            metric,
            "--pmu",
            "--signed-rank",
            "--samples",
            "6",
            "--warmup",
            "1",
            "--iterations",
            "8",
            "--json",
        ]);
        let data = report(&output);
        assert_eq!(data["metric"], metric);
        if output.status.success() {
            assert_eq!(data["status"], "measured");
            assert_eq!(data["pmu"]["status"], "measured");
            assert_eq!(data["signed_rank"]["source"], "measured epochs");
            assert_eq!(data["signed_rank"]["unit"], data["unit"]);
            assert_eq!(data["pmu"]["provider"], "linux.perf_event_open.group_read");
            assert_eq!(data["clock"]["provider"], "std::time::Instant");
            assert_eq!(data["clock"]["unit"], "nanoseconds");
            assert_eq!(data["body_calls"], 224);
            assert_eq!(data["baseline"]["jit"]["runs"], 112);
            assert_eq!(data["candidate"]["jit"]["runs"], 112);
            let windows = data["pmu"]["windows"].as_array().unwrap();
            assert_eq!(windows.len(), 28);
            for (index, window) in windows.iter().enumerate() {
                assert!(window["cycles"].as_str().unwrap().parse::<u64>().unwrap() > 0);
                assert!(
                    window["instructions"]
                        .as_str()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
                        > 0
                );
                assert!(
                    window["enabled_ns"]
                        .as_str()
                        .unwrap()
                        .parse::<u64>()
                        .unwrap()
                        > 0
                );
                assert_eq!(window["enabled_ns"], window["running_ns"]);
                assert_eq!(window["invocation"]["warmup"], index < 4);
                assert_eq!(window["completion"]["attempted_operations"], 8);
            }
            if metric == "time" {
                assert_eq!(data["provider"], "std::time::Instant");
                assert_eq!(data["unit"], "nanoseconds");
                assert_eq!(data["pairs"], data["clock"]["pairs"]);
            } else {
                assert_eq!(data["provider"], "linux.perf_event_open.group_read");
                assert_eq!(data["unit"], metric);
                assert_eq!(data["pairs"], data["pmu"][format!("{metric}_pairs")]);
                assert!(data["pairs"][0].get("baseline_total_ns").is_none());
                assert!(data["pairs"][0][format!("baseline_total_{metric}")].is_string());
            }
            assert_eq!(data["pairs"].as_array().unwrap().len(), 6);
            eprintln!("LIVE_PMU_CLI_ACTUAL_COUNTERS: metric={metric},28 actual observed windows");
        } else {
            assert_eq!(data["status"], "inconclusive", "{data}");
            assert_eq!(data["pmu"]["status"], "unavailable");
            assert!(data.get("signed_rank").is_none());
            let unavailable = data["pmu"]
                .get("unavailable")
                .unwrap_or(&data["observer_error"]["unavailable"]);
            let reason = unavailable["reason"].as_str().unwrap();
            assert!(
                unavailable["operation"]
                    .as_str()
                    .is_some_and(|s| !s.is_empty())
            );
            assert!(
                unavailable
                    .get("errno")
                    .is_some_and(|v| v.is_null() || v.is_i64())
            );
            assert!(
                [
                    "UnsupportedPlatform",
                    "PermissionDenied",
                    "OsError",
                    "InvalidRead",
                    "InvalidMetadata",
                    "WrongProcessOrThread",
                    "InvalidState",
                    "ForeignOrStaleToken",
                    "Exhausted",
                    "CounterRegression",
                    "NotFullyScheduled",
                    "NoEvents"
                ]
                .contains(&reason)
            );
            assert!(data.get("pairs").is_none());
            assert!(data.get("analysis").is_none());
            assert!(data.get("clock").is_none());
            assert!(data["pmu"].get("windows").is_none());
            assert!(data["pmu"].get("cycles_pairs").is_none());
            assert!(data["pmu"].get("instructions_pairs").is_none());
            eprintln!(
                "LIVE_PMU_CLI_UNAVAILABLE: metric={metric},reason={reason}; no positive hardware coverage"
            );
        }
        assert_eq!(fs::read(&source).unwrap(), source_text.as_bytes());
    }
}

#[test]
fn hardware_metric_implies_pmu_and_unavailable_or_insufficient_evidence_cannot_pass_gate() {
    let fixture = Fixture::new();
    let source_text = "fn main()->i64{7}";
    let source = fixture.source("gate.ves", source_text);
    for metric in ["cycles", "instructions"] {
        let output = run(&[
            path(&source),
            "--metric",
            metric,
            "--samples",
            "1",
            "--warmup",
            "0",
            "--iterations",
            "8",
            "--max-regression-bp",
            "1000000",
            "--json",
        ]);
        assert!(!output.status.success());
        let data = report(&output);
        assert_eq!(data["status"], "inconclusive");
        if data["pmu"]["status"] == "measured" {
            assert_eq!(data["analysis"]["gate_decision"], "Inconclusive");
            assert_eq!(
                data["analysis"]["inconclusive_reason"],
                "InsufficientEpochs"
            );
        } else {
            assert_eq!(
                data["provider_requested"],
                "linux.perf_event_open.group_read"
            );
            assert!(data.get("pairs").is_none());
            assert!(data.get("analysis").is_none());
        }
        assert_eq!(fs::read(&source).unwrap(), source_text.as_bytes());
    }
}

/// The measured windows of an `--expect-zero-alloc` run: `ALLOC_SAMPLES` epochs
/// after `ALLOC_WARMUP` epochs, four windows (A B B A) per epoch.
const ALLOC_SAMPLES: &str = "6";
const ALLOC_WARMUP: &str = "1";
const ALLOC_MEASURED_WINDOWS: u64 = 24;

fn zero_alloc_args<'a>(candidate: &'a Path, baseline: &'a Path) -> Vec<&'a str> {
    vec![
        path(candidate),
        "--baseline",
        path(baseline),
        "--baseline-entry",
        "reference",
        "--samples",
        ALLOC_SAMPLES,
        "--warmup",
        ALLOC_WARMUP,
        "--iterations",
        "8",
        "--expect-zero-alloc",
    ]
}

/// The harness allocates inside the measurement loop (it records every window
/// into growing sequences), yet a scalar kernel's counters read zero over all
/// of the measured windows: the counters belong to the kernel library's own
/// runtimes, so the harness's storage is outside the evidence, and the gate
/// passes (#7866).
#[test]
fn zero_alloc_gate_passes_on_scalar_kernels_and_the_harness_stays_outside_the_counters() {
    let fixture = Fixture::new();
    let candidate = fixture.source("candidate.ves", "fn main()->u64{42}");
    let baseline = fixture.source("baseline.ves", "fn reference()->u64{41}");
    let mut args = zero_alloc_args(&candidate, &baseline);
    args.push("--json");
    let output = run(&args);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = report(&output);
    let allocation = &data["allocation"];
    assert_eq!(allocation["status"], "zero");
    assert_eq!(allocation["allocating_windows"], 0);
    assert_eq!(allocation["measured_windows"], ALLOC_MEASURED_WINDOWS);
    for word in ["allocations", "reallocations", "deallocations", "bytes"] {
        assert_eq!(allocation[word], "0", "{word}");
    }
    assert_eq!(data["evidence"]["zero_allocation"], "zero");
}

#[test]
fn zero_alloc_text_names_the_windows_and_the_passed_gate() {
    let fixture = Fixture::new();
    let candidate = fixture.source("candidate.ves", "fn main()->u64{42}");
    let baseline = fixture.source("baseline.ves", "fn reference()->u64{41}");
    let output = run(&zero_alloc_args(&candidate, &baseline));
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    let expected = format!(
        "allocations in measured windows: 0 (0 of {ALLOC_MEASURED_WINDOWS} windows allocated); zero-allocation gate passed"
    );
    assert!(text.contains(&expected), "{text}");
}

/// Without `--expect-zero-alloc` no counters are built in and no allocation
/// evidence is claimed.
#[test]
fn allocation_evidence_is_absent_unless_requested() {
    let fixture = Fixture::new();
    let candidate = fixture.source("candidate.ves", "fn main()->u64{42}");
    let baseline = fixture.source("baseline.ves", "fn reference()->u64{41}");
    let output = run(&[
        path(&candidate),
        "--baseline",
        path(&baseline),
        "--baseline-entry",
        "reference",
        "--samples",
        ALLOC_SAMPLES,
        "--warmup",
        ALLOC_WARMUP,
        "--iterations",
        "8",
        "--json",
    ]);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let data = report(&output);
    assert!(data.get("allocation").is_none());
    assert_eq!(data["evidence"]["zero_allocation"], "unavailable");
}
