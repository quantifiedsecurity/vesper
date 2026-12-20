//! CLI integration tests for `vesper verify --extract` (§8.3–§8.5, §10.4).

mod support;
use serde_json::Value;
use std::{
    fs,
    io::Read,
    path::PathBuf,
    process::{Command, Output, Stdio},
    sync::{
        Mutex,
        atomic::{AtomicU64, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// The schema of the default (native contract) verification report.
const NATIVE_VERIFICATION_SCHEMA: &str = "vesper.native-verification/1";

const STRUCTS: &str = include_str!("../../../tests/fixtures/lean_extract/structs.ves");
const STRUCTS_PROOFS: &str =
    include_str!("../../../tests/fixtures/lean_extract/structs.proofs.lean");
const RECURSIVE_CONTRACTS: &str =
    include_str!("../../../tests/fixtures/lean_extract/contracts.ves");
const TOTAL_CONTRACTS: &str = "\
fn clamp(x: u64, hi: u64) -> u64 {
    if x > hi { hi } else { x }
}
fn ensures_clamp(x: u64, hi: u64, r: u64) -> bool {
    r <= hi && r <= x
}
fn main() -> u64 {
    clamp(9, 4)
}
";
const PURE_VES: &str = "fn add1(x: u64) -> u64 { x }\nfn main() -> u64 { add1(1) }\n";

static SERIAL: Mutex<()> = Mutex::new(());

fn run(command: &mut Command) -> Output {
    let mut child = command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let stdout_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stdout
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let mut stderr = child.stderr.take().unwrap();
    let stderr_reader = thread::spawn(move || {
        let mut bytes = Vec::new();
        stderr
            .by_ref()
            .take(4 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .unwrap();
        bytes
    });
    let started = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break status;
        }
        if started.elapsed() > Duration::from_secs(360) {
            child.kill().unwrap();
            child.wait().unwrap();
            panic!("verify --extract command timed out");
        }
        thread::sleep(Duration::from_millis(10));
    };
    let stdout = stdout_reader.join().unwrap();
    let stderr = stderr_reader.join().unwrap();
    assert!(stdout.len() <= 4 * 1024 * 1024 && stderr.len() <= 4 * 1024 * 1024);
    Output {
        status,
        stdout,
        stderr,
    }
}

fn lean() -> Option<PathBuf> {
    let configured = std::env::var_os("VESPER_LEAN");
    let selected = configured.clone().unwrap_or_else(|| "lean".into());
    let prefix = Command::new(&selected)
        .current_dir(support::repo_root())
        .arg("--print-prefix")
        .output();
    let binary = prefix
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            PathBuf::from(String::from_utf8(o.stdout).unwrap().trim())
                .join("bin")
                .join(format!("lean{}", std::env::consts::EXE_SUFFIX))
        })
        .filter(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(selected));
    let version = Command::new(&binary).arg("--version").output();
    let available = version.as_ref().is_ok_and(|v| {
        v.status.success() && String::from_utf8_lossy(&v.stdout).contains("version 4.35.0,")
    });
    if !available {
        assert!(
            configured.is_none(),
            "configured actual Lean 4.35.0 unavailable: {version:?}"
        );
        eprintln!("Lean 4.35.0 unavailable; skipping real-kernel --extract checks");
        return None;
    }
    Some(binary)
}

struct Fixture {
    root: PathBuf,
    source: PathBuf,
    original: Vec<u8>,
}

impl Fixture {
    fn new(bytes: &[u8]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let root = std::env::temp_dir().join(format!(
            "vesper-verify-extract-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&root).unwrap();
        let source = root.join("source.ves");
        fs::write(&source, bytes).unwrap();
        Self {
            root,
            source,
            original: bytes.to_vec(),
        }
    }

    fn verify(&self, args: &[&str]) -> Output {
        let out = run(support::vesper().arg("verify").arg(&self.source).args(args));
        assert_eq!(fs::read(&self.source).unwrap(), self.original);
        assert!(!fs::read_dir(&self.root).unwrap().any(|e| {
            e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".vesper-")
        }));
        out
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

fn reject_json(out: Output, expected_stage: Option<&str>) {
    assert_eq!(out.status.code(), Some(1));
    let value: Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "expected rejection JSON: {e}\nstdout={}\nstderr={}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    assert_eq!(value["schema"], "vesper.verify-extract/1");
    assert_eq!(value["status"], "rejected");
    if let Some(stage) = expected_stage {
        assert_eq!(value["stage"], stage, "unexpected stage: {value:?}");
    }
    for forbidden in [
        "audit",
        "lean_model_blake3",
        "olean_certificate",
        "totality",
    ] {
        assert!(
            value.get(forbidden).is_none(),
            "rejected report leaked {forbidden}: {value:?}"
        );
    }
}

#[test]
fn help_documents_extract_mode_and_options() {
    let out = run(support::vesper().args(["verify", "--help"]));
    assert!(out.status.success());
    let text = String::from_utf8(out.stdout).unwrap();
    for flag in [
        "--extract",
        "--proofs",
        "--theorem",
        "--contract-proof",
        "--contract-witness",
        "--allow-axiom",
        "--olean-store",
        "--emit-lean",
    ] {
        assert!(text.contains(flag), "verify --help missing {flag}");
    }
}

#[test]
fn bare_verify_uses_the_native_contract_verifier() {
    let f = Fixture::new(TOTAL_CONTRACTS.as_bytes());
    let bare = f.verify(&["--json"]);
    assert_eq!(bare.status.code(), Some(1));
    let bare_json: Value = serde_json::from_slice(&bare.stdout).unwrap();
    assert_eq!(bare_json["schema"], NATIVE_VERIFICATION_SCHEMA);
    assert_ne!(bare_json["status"], "verified");
}

#[test]
fn extract_rejects_invalid_flags_and_forbidden_axiom_policies() {
    let f = Fixture::new(TOTAL_CONTRACTS.as_bytes());
    let proofs = f.root.join("p.lean");
    fs::write(&proofs, STRUCTS_PROOFS).unwrap();
    let store = f.root.join("cas");
    let cases: &[&[&str]] = &[
        &["--format", "--extract", "--json"],
        &["--format", "--proofs", proofs.to_str().unwrap(), "--json"],
        &["--format", "--theorem", "foo", "--json"],
        &["--format", "--allow-axiom", "propext", "--json"],
        &[
            "--format",
            "--olean-store",
            store.to_str().unwrap(),
            "--json",
        ],
        &["--extract", "--json", "--emit-lean"],
        &["--extract", "--extract", "--json"],
        &["--extract", "--timeout", "0", "--json"],
        &["--extract", "--timeout", "301", "--json"],
        &["--extract", "--theorem", "bad name", "--json"],
        &["--format", "--contract-proof", "clamp=Proof.ok", "--json"],
        &[
            "--format",
            "--contract-witness",
            "clamp=Proof.input",
            "--json",
        ],
        &["--extract", "--contract-proof", "clamp", "--json"],
        &[
            "--extract",
            "--contract-proof",
            "clamp=bad;command",
            "--json",
        ],
        &[
            "--extract",
            "--contract-proof",
            "clamp=Proof.ok",
            "--contract-proof",
            "clamp=Proof.other",
            "--json",
        ],
        &[
            "--extract",
            "--contract-witness",
            "clamp=Proof.input",
            "--contract-witness",
            "clamp=Proof.other_input",
            "--json",
        ],
        &["--extract", "--allow-axiom", "sorryAx", "--json"],
        &["--extract", "--allow-axiom", "Lean.ofReduceBool", "--json"],
        &["--extract", "--allow-axiom", "Lean.trustCompiler", "--json"],
        &[
            "--extract",
            "--allow-axiom",
            "Example.native._native.native_decide.ax_1_1",
            "--json",
        ],
        &["--extract", "--olean-store", "", "--json"],
        &["--extract", "--unknown-flag", "--json"],
    ];
    for args in cases {
        let expect_extract_schema = args.contains(&"--extract") && !args.contains(&"--format");
        let out = f.verify(args);
        if expect_extract_schema && args.contains(&"--json") {
            reject_json(out, Some("config"));
        } else {
            assert_eq!(out.status.code(), Some(1), "args: {args:?}");
        }
    }

    let emit_fail = f.verify(&["--extract", "--allow-axiom", "sorryAx", "--emit-lean"]);
    assert_eq!(emit_fail.status.code(), Some(1));
    assert!(emit_fail.stdout.is_empty());
}

#[test]
fn extract_rejects_bad_source_empty_proofs_missing_lean_and_symlinks_without_writing_store() {
    // Parse error.
    let bad_syntax = Fixture::new(b"fn broken( {");
    reject_json(bad_syntax.verify(&["--extract", "--json"]), Some("parse"));

    // Type/semantic error.
    let bad_type = Fixture::new(b"fn bad(x: u64) -> bool { x }\n");
    reject_json(bad_type.verify(&["--extract", "--json"]), Some("check"));

    // Oversized input (> 128 KiB).
    let oversized = vec![b' '; 128 * 1024 + 1];
    reject_json(
        Fixture::new(&oversized).verify(&["--extract", "--json"]),
        Some("resource"),
    );

    // Non-UTF8 input.
    reject_json(
        Fixture::new(b"fn main() {\xff}\n").verify(&["--extract", "--json"]),
        Some("parse"),
    );

    // Empty proofs file (comments only) with no --theorem override.
    let f = Fixture::new(PURE_VES.as_bytes());
    let empty_proofs = f.root.join("empty.proofs.lean");
    fs::write(
        &empty_proofs,
        "-- line comment\n/- theorem commented_out : True := trivial -/\n",
    )
    .unwrap();
    reject_json(
        f.verify(&[
            "--extract",
            "--proofs",
            empty_proofs.to_str().unwrap(),
            "--json",
        ]),
        Some("proofs"),
    );

    // Missing --proofs file.
    let missing_proofs = f.root.join("missing.lean");
    reject_json(
        f.verify(&[
            "--extract",
            "--proofs",
            missing_proofs.to_str().unwrap(),
            "--json",
        ]),
        Some("io"),
    );

    // Missing Lean toolchain must fail cleanly before creating/recording CAS entries.
    let missing_lean = f.root.join("nonexistent-lean");
    let store_dir = f.root.join("cas-store");
    reject_json(
        f.verify(&[
            "--extract",
            "--lean",
            missing_lean.to_str().unwrap(),
            "--olean-store",
            store_dir.to_str().unwrap(),
            "--json",
        ]),
        Some("toolchain"),
    );
    assert!(
        !store_dir.exists(),
        "failed toolchain must not create or populate --olean-store"
    );
}

#[cfg(unix)]
#[test]
fn extract_rejects_final_symlinks_for_source_and_proofs() {
    use std::os::unix::fs::symlink;

    let f = Fixture::new(PURE_VES.as_bytes());
    let target = f.root.join("target.ves");
    fs::rename(&f.source, &target).unwrap();
    symlink(&target, &f.source).unwrap();
    let out = run(support::vesper()
        .arg("verify")
        .arg(&f.source)
        .args(["--extract", "--json"]));
    reject_json(out, Some("io"));
    assert!(
        fs::symlink_metadata(&f.source)
            .unwrap()
            .file_type()
            .is_symlink()
    );
    assert_eq!(fs::read(&target).unwrap(), PURE_VES.as_bytes());

    let f2 = Fixture::new(PURE_VES.as_bytes());
    let proofs_target = f2.root.join("target.lean");
    fs::write(&proofs_target, "theorem ok : True := trivial\n").unwrap();
    let proofs_link = f2.root.join("link.lean");
    symlink(&proofs_target, &proofs_link).unwrap();
    reject_json(
        f2.verify(&[
            "--extract",
            "--proofs",
            proofs_link.to_str().unwrap(),
            "--json",
        ]),
        Some("io"),
    );
}

#[test]
fn actual_lean_extract_verification_contracts_policy_and_olean_cas_roundtrip() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let lean_str = lean.to_str().unwrap();

    // 1. Bare --extract --json without --proofs kernel-checks a total contracted model.
    let f = Fixture::new(TOTAL_CONTRACTS.as_bytes());
    let bare = f.verify(&[
        "--extract",
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        bare.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&bare.stdout),
        String::from_utf8_lossy(&bare.stderr)
    );
    let report: Value = serde_json::from_slice(&bare.stdout).unwrap();
    assert_eq!(report["schema"], "vesper.verify-extract/1");
    assert_eq!(report["status"], "kernel_checked");
    assert_eq!(report["scope"], "source_lean_extraction");
    assert_eq!(
        report["source_blake3"],
        blake3::hash(TOTAL_CONTRACTS.as_bytes()).to_hex().as_str()
    );
    assert_eq!(report["input_bytes"], TOTAL_CONTRACTS.len());
    assert_eq!(report["totality"]["clamp"], "total");
    let contracts = report["contracts"].as_array().unwrap();
    assert_eq!(contracts, &vec![Value::String("clamp".into())]);
    assert_eq!(report["audit"]["accepted"], true);
    assert_eq!(report["audit"]["kernel_replayed"], true);
    assert_eq!(report["audit"]["forbidden_axioms"], serde_json::json!([]));

    // 2. --emit-lean returns pure extracted Lean (without synthetic VesperVerify wrapper).
    let emitted = f.verify(&[
        "--extract",
        "--emit-lean",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let lean_text = String::from_utf8(emitted.stdout).unwrap();
    assert!(lean_text.contains("clamp$contract"));
    assert!(!lean_text.contains("namespace VesperVerify"));

    // 3. --proofs + --allow-axiom + --olean-store populates CAS on miss and hits CAS on rerun.
    let f_structs = Fixture::new(STRUCTS.as_bytes());
    let proofs_path = f_structs.root.join("structs.proofs.lean");
    fs::write(&proofs_path, STRUCTS_PROOFS).unwrap();
    let store_dir = f_structs.root.join("olean-cas");

    let first = f_structs.verify(&[
        "--extract",
        "--proofs",
        proofs_path.to_str().unwrap(),
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Quot.sound",
        "--allow-axiom",
        "Classical.choice",
        "--olean-store",
        store_dir.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        first.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&first.stdout),
        String::from_utf8_lossy(&first.stderr)
    );
    let first_json: Value = serde_json::from_slice(&first.stdout).unwrap();
    assert_eq!(first_json["audit"]["accepted"], true);
    assert_eq!(first_json["audit"]["kernel_replayed"], true);
    let mut audited: Vec<&str> = first_json["audit"]["theorems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    audited.sort_unstable();
    assert_eq!(
        audited,
        vec![
            "VesperProofs.Structs.main_value",
            "VesperProofs.Structs.move_start_frame",
            "VesperProofs.Structs.swap_exchanges",
        ]
    );
    let cert1 = &first_json["olean_certificate"];
    assert_eq!(cert1["cache_hit"], false);
    assert_eq!(cert1["newly_recorded"], true);
    let oid1 = cert1["object_id"].as_str().unwrap();
    assert!(!oid1.is_empty());

    let second = f_structs.verify(&[
        "--extract",
        "--proofs",
        proofs_path.to_str().unwrap(),
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Quot.sound",
        "--allow-axiom",
        "Classical.choice",
        "--olean-store",
        store_dir.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(second.status.success());
    let second_json: Value = serde_json::from_slice(&second.stdout).unwrap();
    let cert2 = &second_json["olean_certificate"];
    assert_eq!(cert2["cache_hit"], true);
    assert_eq!(cert2["newly_recorded"], false);
    assert_eq!(cert2["object_id"], oid1);
    assert_eq!(second_json["audit"]["kernel_replayed"], true);

    // 4. A checked measure keeps the executable equations in scope. A
    // wrapping step that can skip zero still needs the fuel projection.
    let measured = Fixture::new(RECURSIVE_CONTRACTS.as_bytes());
    let output = measured.verify(&[
        "--extract",
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    let checked: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{checked}");
    assert_eq!(checked["scope"], "source_lean_extraction");
    assert_eq!(checked["totality"]["countdown"], "total");
    assert_eq!(
        checked["omitted_executable_definitions"],
        serde_json::json!([])
    );
    assert_eq!(checked["audit"]["kernel_replayed"], true);
    let unmeasured = RECURSIVE_CONTRACTS.replace("wrapping_sub(n, 1)", "wrapping_sub(n, 2)");
    let f_partial = Fixture::new(unmeasured.as_bytes());
    let projected = f_partial.verify(&[
        "--extract",
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        projected.status.success(),
        "{}",
        String::from_utf8_lossy(&projected.stdout)
    );
    let projected: Value = serde_json::from_slice(&projected.stdout).unwrap();
    assert_eq!(projected["scope"], "source_lean_fuel_projection");
    assert!(
        projected["omitted_executable_definitions"]
            .as_array()
            .unwrap()
            .contains(&serde_json::json!("Vesper.countdown"))
    );
    assert_eq!(projected["checked_contracts"], serde_json::json!({}));

    // Axiom policy and proof-supplied unsafe declarations still fail closed.
    let f_pure = Fixture::new(PURE_VES.as_bytes());
    let sorry_proofs = f_pure.root.join("sorry.lean");
    fs::write(
        &sorry_proofs,
        "namespace Bad\ntheorem uses_sorry : True := by sorry\nend Bad\n",
    )
    .unwrap();
    reject_json(
        f_pure.verify(&[
            "--extract",
            "--proofs",
            sorry_proofs.to_str().unwrap(),
            "--json",
            "--lean",
            lean_str,
            "--timeout",
            "300",
        ]),
        Some("kernel"),
    );

    let axiom_proofs = f_pure.root.join("custom_axiom.lean");
    fs::write(
        &axiom_proofs,
        "namespace Custom\naxiom oracle : True\ntheorem uses_oracle : True := oracle\nend Custom\n",
    )
    .unwrap();
    reject_json(
        f_pure.verify(&[
            "--extract",
            "--proofs",
            axiom_proofs.to_str().unwrap(),
            "--json",
            "--lean",
            lean_str,
            "--timeout",
            "300",
        ]),
        Some("kernel"),
    );
    let allowed = f_pure.verify(&[
        "--extract",
        "--proofs",
        axiom_proofs.to_str().unwrap(),
        "--allow-axiom",
        "Custom.oracle",
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        allowed.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&allowed.stdout),
        String::from_utf8_lossy(&allowed.stderr)
    );

    // 5. Attributed theorems with `sorry` must not be skipped by default discovery.
    let mixed_attr_sorry = f_pure.root.join("mixed_attr_sorry.lean");
    fs::write(
        &mixed_attr_sorry,
        "theorem checked : True := trivial\n@[simp] theorem unchecked : False := by sorry\n",
    )
    .unwrap();
    reject_json(
        f_pure.verify(&[
            "--extract",
            "--proofs",
            mixed_attr_sorry.to_str().unwrap(),
            "--json",
            "--lean",
            lean_str,
            "--timeout",
            "300",
        ]),
        Some("kernel"),
    );

    // 6. Valid attributed theorems plus anonymous `section ... end` and named `section ... end` inside `namespace` audit accurately.
    let attr_and_section = f_pure.root.join("attr_section.lean");
    fs::write(
        &attr_and_section,
        "namespace ScopeDemo\nsection\n@[simp] theorem inside_anon_sec : True := trivial\nend\nsection Named\ntheorem inside_named_sec : True := trivial\nend Named\ntheorem still_ns : True := trivial\nend ScopeDemo\ntheorem top_level : True := trivial\n",
    )
    .unwrap();
    let scoped = f_pure.verify(&[
        "--extract",
        "--proofs",
        attr_and_section.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        scoped.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&scoped.stdout),
        String::from_utf8_lossy(&scoped.stderr)
    );
    let scoped_json: Value = serde_json::from_slice(&scoped.stdout).unwrap();
    let mut scoped_names: Vec<&str> = scoped_json["audit"]["theorems"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["name"].as_str().unwrap())
        .collect();
    scoped_names.sort_unstable();
    assert_eq!(
        scoped_names,
        vec![
            "ScopeDemo.inside_anon_sec",
            "ScopeDemo.inside_named_sec",
            "ScopeDemo.still_ns",
            "top_level",
        ]
    );

    // 7. Bare --extract --olean-store (without --proofs) populates CAS on miss, hits on rerun,
    //    and misses cleanly when the input source changes.
    let bare_store = f_pure.root.join("bare-olean-cas");
    let bare_miss = f_pure.verify(&[
        "--extract",
        "--olean-store",
        bare_store.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(
        bare_miss.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&bare_miss.stdout),
        String::from_utf8_lossy(&bare_miss.stderr)
    );
    let bare_miss_json: Value = serde_json::from_slice(&bare_miss.stdout).unwrap();
    assert_eq!(bare_miss_json["olean_certificate"]["cache_hit"], false);
    assert_eq!(bare_miss_json["olean_certificate"]["newly_recorded"], true);
    let bare_oid = bare_miss_json["olean_certificate"]["object_id"]
        .as_str()
        .unwrap()
        .to_owned();

    let bare_hit = f_pure.verify(&[
        "--extract",
        "--olean-store",
        bare_store.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(bare_hit.status.success());
    let bare_hit_json: Value = serde_json::from_slice(&bare_hit.stdout).unwrap();
    assert_eq!(bare_hit_json["olean_certificate"]["cache_hit"], true);
    assert_eq!(bare_hit_json["olean_certificate"]["newly_recorded"], false);
    assert_eq!(bare_hit_json["olean_certificate"]["object_id"], bare_oid);

    let f_other = Fixture::new(b"fn add2(x: u64) -> u64 { x }\nfn main() -> u64 { add2(2) }\n");
    let bare_changed = f_other.verify(&[
        "--extract",
        "--olean-store",
        bare_store.to_str().unwrap(),
        "--json",
        "--lean",
        lean_str,
        "--timeout",
        "300",
    ]);
    assert!(bare_changed.status.success());
    let bare_changed_json: Value = serde_json::from_slice(&bare_changed.stdout).unwrap();
    assert_eq!(bare_changed_json["olean_certificate"]["cache_hit"], false);
    assert_eq!(
        bare_changed_json["olean_certificate"]["newly_recorded"],
        true
    );
    assert_ne!(
        bare_changed_json["olean_certificate"]["object_id"],
        bare_oid
    );
}

#[test]
fn extract_rejects_private_theorem_in_default_discovery() {
    let f = Fixture::new(PURE_VES.as_bytes());
    let priv_proofs = f.root.join("private_thm.lean");
    fs::write(
        &priv_proofs,
        "theorem ok : True := trivial\nprivate theorem hidden : False := by sorry\n",
    )
    .unwrap();
    reject_json(
        f.verify(&[
            "--extract",
            "--proofs",
            priv_proofs.to_str().unwrap(),
            "--json",
        ]),
        Some("proofs"),
    );
}

const CONTRACT_ANSWER: &str = "fn answer() -> u64 { 7 }\nfn ensures_answer(r: u64) -> bool { r == 7 }\nfn main() -> u64 { answer() }\n";

#[test]
fn contract_proof_bindings_require_complete_and_known_contracts_before_lean() {
    let f = Fixture::new(CONTRACT_ANSWER.as_bytes());
    reject_json(
        f.verify(&[
            "--extract",
            "--contract-proof",
            "missing=Proof.ok",
            "--lean",
            "missing-lean",
            "--json",
        ]),
        Some("contracts"),
    );
    let two = format!(
        "{CONTRACT_ANSWER}fn second() -> u64 {{ 3 }}\nfn ensures_second(r: u64) -> bool {{ r == 3 }}\n"
    );
    let f = Fixture::new(two.as_bytes());
    let output = f.verify(&[
        "--extract",
        "--contract-proof",
        "answer=Proof.ok",
        "--lean",
        "missing-lean",
        "--json",
    ]);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(
        report["message"]
            .as_str()
            .unwrap()
            .contains("missing proof binding for contract 'second'")
    );
    reject_json(output, Some("contracts"));
}

#[test]
fn contract_proof_binding_rejects_unrelated_theorem_and_replays_exact_contract() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let f = Fixture::new(CONTRACT_ANSWER.as_bytes());
    let proofs = f.root.join("answer.lean");
    fs::write(&proofs, "theorem answer_ok : True := trivial\ntheorem answer_input : Vesper.«answer$admissible» := trivial\n").unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "answer=answer_ok",
        "--contract-witness",
        "answer=answer_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    // Ordinary audit of this theorem succeeds; it is not the requested contract.
    let denied = f.verify(&args);
    reject_json(denied, Some("compile"));
    fs::write(
        &proofs,
        "theorem answer_ok : Vesper.«answer$contract» := by rfl\ntheorem answer_input : Vesper.«answer$admissible» := trivial\n",
    )
    .unwrap();
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&accepted.stdout),
        String::from_utf8_lossy(&accepted.stderr)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"answer": "answer_ok"})
    );
    let binding = report["audit"]["theorems"]
        .as_array()
        .unwrap()
        .iter()
        .find(|t| t["name"] == "VesperVerify.contract_0")
        .unwrap();
    let axioms = binding["axioms"]
        .as_array()
        .unwrap()
        .iter()
        .map(|name| name.as_str().unwrap())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(
        axioms,
        std::collections::BTreeSet::from(["Classical.choice", "Quot.sound", "propext"])
    );
    assert_eq!(binding["type_repr"], "Vesper.answer$contract");
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"answer": "answer_input"})
    );
    assert!(
        report["audit"]["theorems"]
            .as_array()
            .unwrap()
            .iter()
            .any(|t| t["name"] == "VesperVerify.precondition_0"
                && t["type_repr"] == "Vesper.answer$admissible")
    );

    // Lean can implicitly abstract a section instance into the generated
    // binding. Merely elaborating that binding would admit a hidden premise.
    fs::write(&proofs, "class HiddenAssumption : Prop where bad : False\nvariable [HiddenAssumption]\ntheorem answer_ok [HiddenAssumption] : Vesper.«answer$contract» := False.elim HiddenAssumption.bad\ntheorem answer_input : Vesper.«answer$admissible» := trivial\n").unwrap();
    let conditional = f.verify(&args);
    let report: Value = serde_json::from_slice(&conditional.stdout).unwrap();
    assert!(
        report["message"]
            .as_str()
            .unwrap()
            .contains("extra hypotheses"),
        "{report}"
    );
    reject_json(conditional, Some("kernel"));

    fs::write(
        &proofs,
        "theorem answer_ok : Vesper.«answer$contract» := by rfl\ntheorem answer_input : Vesper.«answer$admissible» := trivial\n",
    )
    .unwrap();
    // Changing the extracted implementation invalidates its old proof.
    let wrong = Fixture::new(CONTRACT_ANSWER.replace("{ 7 }", "{ 8 }").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
}

#[test]
fn explicit_contracts_require_precondition_witnesses() {
    let f = Fixture::new(CONTRACT_ANSWER.as_bytes());
    for args in [
        vec![
            "--extract",
            "--contract-proof",
            "answer=Proof.ok",
            "--lean",
            "missing-lean",
            "--json",
        ],
        vec![
            "--extract",
            "--contract-witness",
            "answer=Proof.input",
            "--lean",
            "missing-lean",
            "--json",
        ],
        vec![
            "--extract",
            "--contract-proof",
            "answer=Proof.ok",
            "--contract-witness",
            "missing=Proof.input",
            "--lean",
            "missing-lean",
            "--json",
        ],
    ] {
        reject_json(f.verify(&args), Some("contracts"));
    }
    for args in [
        vec![
            "--extract",
            "--contract-proof",
            "answer=Proof.ok",
            "--contract-witness",
            "answer=Proof.input",
            "--allow-axiom",
            "Bad",
            "--json",
        ],
        vec!["--extract", "--contract-witness", "answer", "--json"],
        vec![
            "--extract",
            "--contract-witness",
            "answer=Proof.input",
            "--contract-witness",
            "answer=Proof.other",
            "--json",
        ],
    ] {
        reject_json(f.verify(&args), Some("config"));
    }
}

#[test]
fn precondition_witness_rejects_vacuity_and_hidden_hypotheses() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = "fn echo(x: u64, y: u64) -> u64 { x }\nfn requires_echo(x: u64, y: u64) -> bool { x == 7 && y == 9 }\nfn ensures_echo(x: u64, y: u64, r: u64) -> bool { r == x }\nfn main() -> u64 { 0 }\n";
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("witness.lean");
    let proof = "theorem echo_ok : Vesper.«echo$contract» := by intro x y _; simp [Vesper.ensures_echo, Vesper.echo]\n";
    let witness = "theorem echo_input : Vesper.«echo$admissible» := by exact ⟨7, 9, rfl⟩\n";
    fs::write(&proofs, format!("{proof}{witness}")).unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "echo=echo_ok",
        "--contract-witness",
        "echo=echo_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stdout)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"echo": "echo_input"})
    );

    // The old witness fails after the precondition becomes contradictory,
    // even though the same partial-correctness proof still holds.
    let impossible = Fixture::new(source.replace("x == 7 && y == 9", "false").as_bytes());
    reject_json(impossible.verify(&args), Some("compile"));

    // A satisfiability proof cannot borrow an unfulfilled section assumption.
    fs::write(&proofs, format!("{proof}class HiddenInput : Prop where witness : Vesper.«echo$admissible»\nvariable [HiddenInput]\ntheorem echo_input [HiddenInput] : Vesper.«echo$admissible» := HiddenInput.witness\n")).unwrap();
    let denied = f.verify(&args);
    let report: Value = serde_json::from_slice(&denied.stdout).unwrap();
    assert!(
        report["message"]
            .as_str()
            .unwrap()
            .contains("extra hypotheses"),
        "{report}"
    );
    reject_json(denied, Some("kernel"));

    // Unrelated True has no authority to establish admissible inputs.
    fs::write(
        &proofs,
        format!("{proof}theorem echo_input : True := trivial\n"),
    )
    .unwrap();
    reject_json(f.verify(&args), Some("compile"));
}

#[test]
fn vacuous_false_postcondition_needs_an_impossible_input_witness() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let f = Fixture::new(b"fn vacuous() -> u64 { 0 }\nfn requires_vacuous() -> bool { false }\nfn ensures_vacuous(r: u64) -> bool { false }\nfn main() -> u64 { 0 }\n");
    let proofs = f.root.join("vacuous.lean");
    fs::write(
        &proofs,
        "theorem vacuous_ok : Vesper.«vacuous$contract» := by intro impossible; cases impossible\n",
    )
    .unwrap();
    let mut args = vec![
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let partial = f.verify(&args);
    assert!(
        partial.status.success(),
        "{}",
        String::from_utf8_lossy(&partial.stdout)
    );
    let report: Value = serde_json::from_slice(&partial.stdout).unwrap();
    assert_eq!(report["checked_contracts"], serde_json::json!({}));
    args.extend(["--contract-proof", "vacuous=vacuous_ok"]);
    reject_json(f.verify(&args), Some("contracts"));
    fs::write(&proofs, "theorem vacuous_ok : Vesper.«vacuous$contract» := by intro impossible; cases impossible\ntheorem vacuous_input : True := trivial\n").unwrap();
    args.extend(["--contract-witness", "vacuous=vacuous_input"]);
    reject_json(f.verify(&args), Some("compile"));
}

#[test]
fn generic_contract_admission_requires_a_universal_proof_and_type_witness() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = "fn choose[T](x: T, flag: bool) -> bool { flag }\nfn ensures_choose[U](x: U, flag: bool, result: bool) -> bool { result == flag }\nfn main() -> u64 { 0 }\n";
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("generic.lean");
    let witness =
        "theorem choose_input : Vesper.«choose$admissible» := ⟨UInt64, 5, true, trivial⟩\n";
    fs::write(&proofs, format!("theorem choose_ok : Vesper.«choose$contract» := by intro T x flag; simp [Vesper.ensures_choose, Vesper.choose]\n{witness}")).unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "choose=choose_ok",
        "--contract-witness",
        "choose=choose_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stdout)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"choose": "choose_ok"})
    );
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"choose": "choose_input"})
    );

    let wrong = Fixture::new(source.replace("{ flag }", "{ false }").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));

    // A valid theorem for UInt64 does not prove the contract for every type.
    fs::write(&proofs, format!("theorem choose_ok : ∀ (x : UInt64) (flag : Bool), Vesper.ensures_choose x flag (Vesper.choose x flag) = true := by intro x flag; simp [Vesper.ensures_choose, Vesper.choose]\n{witness}")).unwrap();
    reject_json(f.verify(&args), Some("compile"));
}

#[test]
fn labeled_fail_contract_admission_checks_successful_results() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = "fn choose(n: u64, reject: bool) -> u64 eff [stop: Fail[u64]] { if reject { stop.raise(n) } else { n } }\nfn ensures_choose(n: u64, reject: bool, result: u64) -> bool { result == n }\nfn main() -> u64 { 0 }\n";
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("labeled.lean");
    fs::write(&proofs, "theorem choose_ok : Vesper.«choose$contract» := by\n  intro n reject result run\n  cases reject with\n  | false =>\n    simp [Vesper.choose] at run\n    cases run\n    simp [Vesper.ensures_choose]\n  | true =>\n    change Except.error n = Except.ok result at run\n    contradiction\ntheorem choose_input : Vesper.«choose$admissible» := ⟨42, false, trivial⟩\n").unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "choose=choose_ok",
        "--contract-witness",
        "choose=choose_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stdout)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"choose": "choose_ok"})
    );
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"choose": "choose_input"})
    );
    let wrong = Fixture::new(source.replace("else { n }", "else { 0 }").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
}

#[test]
fn inout_contract_admission_binds_post_state_and_rejects_changed_implementation() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = "fn replace(inout x: u64, value: u64) -> u64 { let old = x; x = value; old }\nfn ensures_replace(before: u64, value: u64, result: u64, after: u64) -> bool { result == before && after == value }\nfn main() -> u64 { 0 }\n";
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("inout.lean");
    fs::write(&proofs, "theorem replace_ok : Vesper.«replace$contract» := by intro before value; simp [Vesper.ensures_replace, Vesper.replace]\ntheorem replace_input : Vesper.«replace$admissible» := ⟨5, 42, trivial⟩\n").unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "replace=replace_ok",
        "--contract-witness",
        "replace=replace_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stdout)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"replace": "replace_ok"})
    );
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"replace": "replace_input"})
    );
    // Returning the old value still works, but silently failing to update x
    // invalidates the same closed contract proof.
    let wrong = Fixture::new(source.replace("x = value;", "x = 0;").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
}

#[test]
fn multi_fail_contract_admission_checks_tagged_model_results() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = "fn choose(n: u64, reject: bool) -> u64 eff [left: Fail[u64], right: Fail[bool]] { if reject { right.raise(false) } else { n } }\nfn ensures_choose(n: u64, reject: bool, result: u64) -> bool { result == n }\nfn main() -> u64 { 0 }\n";
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("multi.lean");
    fs::write(&proofs, "theorem choose_ok : Vesper.«choose$contract» := by\n  intro n reject result run\n  cases reject with\n  | false =>\n    simp [Vesper.choose] at run\n    cases run\n    simp [Vesper.ensures_choose]\n  | true =>\n    change Except.error (Sum.inr false) = Except.ok result at run\n    contradiction\ntheorem choose_input : Vesper.«choose$admissible» := ⟨42, false, trivial⟩\n").unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "choose=choose_ok",
        "--contract-witness",
        "choose=choose_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let accepted = f.verify(&args);
    assert!(
        accepted.status.success(),
        "{}",
        String::from_utf8_lossy(&accepted.stdout)
    );
    let report: Value = serde_json::from_slice(&accepted.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"choose": "choose_ok"})
    );
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"choose": "choose_input"})
    );
    let wrong = Fixture::new(source.replace("else { n }", "else { 0 }").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
}

#[test]
fn combined_contracts_check_both_witnesses_and_reject_a_missing_write() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = include_str!("../../../tests/fixtures/lean_extract/combined_contracts.ves");
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("combined.lean");
    fs::write(
        &proofs,
        include_str!("../../../tests/fixtures/lean_extract/combined_contracts.proofs.lean"),
    )
    .unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "bump=VesperProofs.CombinedContracts.bump_contract",
        "--contract-witness",
        "bump=VesperProofs.CombinedContracts.bump_input",
        "--contract-proof",
        "settle=VesperProofs.CombinedContracts.settle_contract",
        "--contract-witness",
        "settle=VesperProofs.CombinedContracts.settle_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let output = f.verify(&args);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{report}");
    assert_eq!(report["audit"]["kernel_replayed"], true);
    for function in ["bump", "settle"] {
        assert_eq!(
            report["checked_contracts"][function],
            format!("VesperProofs.CombinedContracts.{function}_contract")
        );
        assert_eq!(
            report["checked_preconditions"][function],
            format!("VesperProofs.CombinedContracts.{function}_input")
        );
    }
    for mutant in [
        source.replace("cell.tag = updated;", ""),
        source.replace("wrapping_add(count, 1)", "wrapping_add(count, 2)"),
    ] {
        assert_ne!(mutant, source);
        reject_json(
            Fixture::new(mutant.as_bytes()).verify(&args),
            Some("compile"),
        );
    }
}

const CALLBACK_CAPTURE: &str = "ownership-capture";
const SHARED_LOAN: &str = "ownership-shared";
const SCAN_MEASURE: &str = "termination_by «remaining».toNat";
const PARTIAL_SCAN: &str = "partial def «scan»";

const LEAN_OUTPUT: &str = "lean";

fn emit_callback_lean(source: &str) -> Output {
    emit_lean_format(source, LEAN_OUTPUT)
}

fn emit_lean_format(source: &str, format: &str) -> Output {
    let f = Fixture::new(source.as_bytes());
    run_fixture_cli(&f, &["emit", "--emit", format, "--no-opt"])
}

fn run_fixture_cli(f: &Fixture, args: &[&str]) -> Output {
    run(support::fixture_command(&f.root).args(args).arg(&f.source))
}

#[test]
fn generic_generator_state_is_integer() {
    const AFFINE: &str =
        include_str!("../../../tests/fixtures/inline_generators/genericaffine.ves");
    const COPY: &str = include_str!("../../../tests/fixtures/inline_generators/genericcopy.ves");
    const MUTABLE: &str = include_str!("../../../tests/fixtures/inline_generators/genericmut.ves");
    const NESTED: &str =
        include_str!("../../../tests/fixtures/inline_generators/genericnested.ves");
    const CHECK: &str = "\n#eval Vesper.main\n";
    const RESULT: &str = "42";
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    for source in [AFFINE, COPY, MUTABLE, NESTED] {
        let fixture = Fixture::new(source.as_bytes());
        for args in [
            &["emit", "--emit", LEAN_OUTPUT][..],
            &["emit", "--emit", LEAN_OUTPUT, "--no-opt"][..],
        ] {
            let emitted = run_fixture_cli(&fixture, args);
            assert!(
                emitted.status.success(),
                "{}",
                String::from_utf8_lossy(&emitted.stderr)
            );
            let module = String::from_utf8(emitted.stdout).unwrap();
            assert!(module.contains("«$generator_state» : _root_.«Int64»"));
            if let Some(lean) = lean() {
                let path = fixture.root.join("Generator.lean");
                fs::write(&path, module + CHECK).unwrap();
                let result = run(Command::new(lean).arg(path));
                assert!(
                    result.status.success(),
                    "{}{}",
                    String::from_utf8_lossy(&result.stdout),
                    String::from_utf8_lossy(&result.stderr)
                );
                assert_eq!(String::from_utf8_lossy(&result.stdout).trim(), RESULT);
            }
        }
    }
}

#[test]
fn recursive_inout_state_derives_instances_for_nested_generic_fields() {
    const SOURCE: &str = r#"pub struct Store[T] { items: ChunkSeq[T] }
pub struct Value[T] { value: T }
pub struct Nested[T] { cell: Value[T] }
pub struct Mixed[P, T] {
    rows: Store[P],
    data: Nested[T]
}
pub struct Payload { tag: u64 }
pub struct Other { bit: bool }
pub struct Unused { zero: Never }
pub struct T { impossible: Never }
pub struct Optional[T] { item: Option[T] }
pub struct State {
    first: Nested[Payload],
    second: Nested[Other],
    mixed: Mixed[Unused, Payload],
    maybe: Optional[Unused],
    count: u64
}
pub fn advance(inout state: State) {
    for i in 0..state.mixed.rows.items.len() {
        state.count = state.count +% i;
    }
}"#;
    const INSTANCE: &str = "deriving «Inhabited»";
    const LOOP: &str = "partial def «$block_advance_";
    const END: &str = "\nend\n";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let output = emit_callback_lean(SOURCE);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let module = String::from_utf8(output.stdout).unwrap();
    assert!(module.contains(LOOP));
    // Both instantiations of Nested require the payload's default.
    // Mixed's other argument occurs only beneath an empty array.
    // Optional can choose none. The global T is shadowed by the binders.
    for name in [
        "Value", "Nested", "Mixed", "Payload", "Other", "Store", "State", "Optional", "T", "Unused",
    ] {
        let start = format!("structure «{name}»");
        let (_, rest) = module.split_once(&start).unwrap();
        let (declaration, _) = rest.split_once(END).unwrap();
        assert_eq!(
            declaration.contains(INSTANCE),
            !matches!(name, "Unused" | "T"),
            "{name}"
        );
    }
    if let Some(lean) = lean() {
        let fixture = Fixture::new(SOURCE.as_bytes());
        let path = fixture.root.join("State.lean");
        fs::write(&path, module).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr),
        );
    }
}

#[test]
fn string_bytes_only_converts_the_resolved_read_only_method() {
    const BYTES: &str = r#"pub struct Storage {
    text: String
}

pub fn byte(in text: String, i: u64) -> Option[u8] {
    text.as_bytes().try_get(i)
}

pub fn size(in source: Storage) -> u64 {
    source.text.as_bytes().len()
}
"#;
    const OTHER: &str = r#"pub copy struct Named {
    id: u64
}

impl Named {
    pub fn as_bytes(in self) -> u64 { self.id }
}

pub fn identity(in source: Named) -> u64 {
    source.as_bytes()
}
"#;
    const CONVERSION: &str = "_root_.«ByteArray».«data» (_root_.«String».«toUTF8»";
    const METHOD: &str = "def «Named::as_bytes»";
    const READS: usize = 2;

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let bytes = emit_callback_lean(BYTES);
    assert!(
        bytes.status.success(),
        "{}",
        String::from_utf8_lossy(&bytes.stderr)
    );
    let lean = String::from_utf8(bytes.stdout).unwrap();
    assert_eq!(lean.matches(CONVERSION).count(), READS);
    let other = emit_callback_lean(OTHER);
    assert!(
        other.status.success(),
        "{}",
        String::from_utf8_lossy(&other.stderr)
    );
    let lean = String::from_utf8(other.stdout).unwrap();
    assert!(lean.contains(METHOD) && !lean.contains(CONVERSION));
    for source in [
        "pub fn unchecked(in text: String) -> u8 eff [Fail[RuntimeError]] { text.byte_at(0) }",
        "pub fn size(in text: String) -> u64 { text.len(4) }",
        "pub fn change(in text: Str) { text.push_str(in \"x\"); }",
        "pub fn first(in text: String) -> u64 { text.as_bytes(9).len() }",
        "pub fn change(inout text: String) { text.clear(); }",
    ] {
        let refused = emit_callback_lean(source);
        assert!(!refused.status.success(), "{source}");
        assert!(refused.stdout.is_empty(), "{source}");
    }
}

#[test]
fn cfg_preserves_checked_little_endian_reads_and_utf8() {
    const SOURCE: &str = r#"pub struct Buffer { text: String }
pub fn read(in b: Slice[u8], at: u64) -> Option[u64] {
    let mut answer: Option[u64] = None;
    for _ in 0..1 {
        answer = b.try_read_u64_le(at);
    }
    answer
}

pub fn char_count(in t: Buffer) -> u64 {
    let mut answer: u64 = 0;
    for _ in 0..1 {
        answer = t.text.as_bytes().len();
    }
    answer
}
"#;
    const SHADOW: &str = r#"pub copy struct Reader { n: u64 }
impl Reader {
    pub fn try_read_u64_le(in self, i: u64) -> Option[u64] { Some(self.n) }
}

pub fn read(in b: Reader, at: u64) -> Option[u64] {
    let mut answer: Option[u64] = None;
    for _ in 0..1 {
        answer = b.try_read_u64_le(at);
    }
    answer
}
"#;
    const CHECKS: &str = r#"
namespace Vesper

def testBytes : Array UInt8 := #[0, 1, 2, 3, 4, 5, 6, 7, 8]
def loopFuel : Nat := 16

example : «read$fuel» loopFuel testBytes 1 = some (some 0x0807060504030201) := by decide
example : «read$fuel» loopFuel testBytes 2 = some none := by decide
example : «read$fuel» loopFuel testBytes (UInt64.ofNat (2^64 - 1)) = some none := by decide
example : «char_count$fuel» loopFuel ⟨"é"⟩ = some 2 := by decide

end Vesper
"#;
    const WORD: &str = "_root_.«ByteArray».«toUInt64LE!»";
    const CONVERSION: &str = "_root_.«ByteArray».«data» (_root_.«String».«toUTF8»";
    const USER_METHOD: &str = "def «Reader::try_read_u64_le»";
    const EXECUTABLE_AND_FUEL: usize = 2;
    const METHOD: &str = "try_read_u64_le";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let result = emit_callback_lean(SOURCE);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let module = String::from_utf8(result.stdout).unwrap();
    assert_eq!(module.matches(WORD).count(), EXECUTABLE_AND_FUEL);
    assert_eq!(module.matches(CONVERSION).count(), EXECUTABLE_AND_FUEL);
    if let Some(lean) = lean() {
        let fixture = Fixture::new(SOURCE.as_bytes());
        let path = fixture.root.join("Read.lean");
        fs::write(&path, module + CHECKS).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr),
        );
    }

    let result = emit_callback_lean(SHADOW);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let module = String::from_utf8(result.stdout).unwrap();
    assert!(module.contains(USER_METHOD) && !module.contains(WORD));
    for source in [
        SOURCE.replace(METHOD, "try_read_u64_be"),
        SOURCE
            .replace(METHOD, "try_read_u32_le")
            .replace("Option[u64]", "Option[u32]"),
    ] {
        let refused = emit_callback_lean(&source);
        assert!(!refused.status.success(), "{source}");
        assert!(refused.stdout.is_empty(), "{source}");
    }
}

#[test]
fn constant_array_literals_follow_the_declared_element_types() {
    const SOURCE: &str = r#"const BIN: u64 = 9;
const MASK: u64 = 3;
const END: u64 = 18446744073709551615;
const HIGH: bool = true;
const DATA: [u64; 4] = [0, 1, BIN, 87120160832775];
const NEST: (u8, (u32, u64)) = (255, (4294967295, 87120160832775));

pub fn entry(i: u64) -> u64 { DATA[i & 3] }
pub fn masked(i: u64) -> u64 {
    if HIGH && i == END { BIN } else { DATA[i & MASK] }
}
pub fn nested() -> (u8, (u32, u64)) { NEST }"#;
    const CHECKS: &str = r#"
namespace Vesper
example : entry 0 = 0 := by decide
example : entry 2 = 9 := by decide
example : entry 3 = 87120160832775 := by decide
example : entry 4 = 0 := by decide
example : masked 0 = 0 := by decide
example : masked 7 = 87120160832775 := by decide
example : masked 18446744073709551615 = 9 := by decide
example : nested = (255, (4294967295, 87120160832775)) := by decide
end Vesper
"#;
    const INT64_TYPE: &str = "_root_.«Int64»";
    const TYPE_ERROR: &str = "E0200";
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let emitted = emit_callback_lean(SOURCE);
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let module = String::from_utf8(emitted.stdout).unwrap();
    // Scalars are inlined. Aggregate initializers retain the source name.
    for scalar in ["BIN", "MASK", "END", "HIGH"] {
        assert!(!module.contains(&format!("«{scalar}»")), "{scalar}");
        assert!(!module.contains(&format!("«const${scalar}»")), "{scalar}");
    }
    for name in ["DATA", "NEST"] {
        let body = module
            .lines()
            .find(|line| line.contains(&format!("«$block_{name}_0»")))
            .expect("extracted array constant initializer");
        assert!(!body.contains(INT64_TYPE), "{body}");
    }
    if let Some(lean) = lean() {
        let fixture = Fixture::new(SOURCE.as_bytes());
        let path = fixture.root.join("Constants.lean");
        fs::write(&path, module + CHECKS).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr),
        );
    }
    for source in [
        "const INVALID: [u8; 2] = [1, 256];",
        "const INVALID: [u8; 2] = [1, 2u32];",
        "const INVALID: [u8; 2] = [true, 3];",
    ] {
        let rejected = emit_callback_lean(source);
        assert!(!rejected.status.success(), "{source}");
        assert!(rejected.stdout.is_empty(), "{source}");
        assert!(
            String::from_utf8_lossy(&rejected.stderr).contains(TYPE_ERROR),
            "{source}"
        );
    }
}

#[test]
fn lean_models_utf8_and_sequence_mutation() {
    const SOURCE: &str = r#"pub fn resize(inout xs: ChunkSeq[u32], goal: u64, value: u32) {
    xs.resize(goal, value);
}

pub fn size(in text: String) -> u64 { text.len() }

pub fn insert(inout text: String, in tail: Str, point: u32) -> (bool, u64) {
    text.reserve(tail.len());
    text.push_str(in tail);
    let valid = text.push_char(point);
    (valid, text.len())
}

pub fn byte(in source: Str, at: u64) -> Option[u8] {
    source.try_byte_at(at)
}

pub struct Pair { left: String, right: String }
pub fn update_pair(inout t: Pair) { t.left.push_str(in t.right); }

pub fn scan_class(in bytes: Slice[u8], lo: u64, hi: u64, high: bool) -> Option[u64] {
    bytes.find_not_in(lo, hi, high)
}

pub fn scan_tail(in bytes: Slice[u8], start: u64, lo: u64, hi: u64, high: bool) -> u64 {
    let end = bytes.len();
    if start >= end {
        end
    } else {
        match bytes[start..end].find_not_in(lo, hi, high) {
            Option::Some(at) => wrapping_add(start, at),
            Option::None => end,
        }
    }
}

pub fn chain(in text: String, lo: u64, hi: u64) -> u64 {
    let mut n: u64 = 0;
    for _ in 0..1 {
        let bytes = text.as_bytes();
        let span = bytes[lo..hi];
        n = span.len();
    }
    n
}
"#;
    const CHECKS: &str = r#"
namespace Vesper

def boundaryMask : UInt64 := 0x8000000000000001
def classBytes : Array UInt8 := #[0, 63, 64, 127, 128, 255]

example : scan_class #[] 0 0 false = none := by decide
example : scan_class classBytes boundaryMask boundaryMask false = some 4 := by decide
example : scan_class classBytes boundaryMask boundaryMask true = none := by decide
example : scan_class classBytes 1 boundaryMask true = some 1 := by decide
example : scan_class classBytes boundaryMask 0 true = some 2 := by decide
example : scan_class classBytes boundaryMask 1 true = some 3 := by decide
example : scan_tail classBytes 1 0 boundaryMask true = 1 := by decide
example : scan_tail classBytes 2 0 boundaryMask false = 4 := by decide
example : scan_tail classBytes 2 0 boundaryMask true = 6 := by decide
example : scan_tail classBytes 6 0 0 false = 6 := by decide

example : «chain$fuel» 20 "é" 1 2 = some 1 := by decide
example : resize #[1, 2] 1 9 = ((), #[1]) := by decide
example : resize #[1, 2] 2 9 = ((), #[1, 2]) := by decide
example : resize #[1, 2] 4 9 = ((), #[1, 2, 9, 9]) := by decide
example : size "é" = 2 := by decide
example : insert "x" "é" 0x1F680 = ((true, 7), "xé🚀") := by decide
example : insert "x" "é" 0xD800 = ((false, 3), "xé") := by decide
example : insert "x" "é" 0x110000 = ((false, 3), "xé") := by decide
example : byte "é" 1 = some 0xA9 := by decide
example : byte "é" 2 = none := by decide
example : insert "x" "é" 0xFFFFFFFF = ((false, 3), "xé") := by decide
example : (update_pair ⟨"x", "é"⟩).2.left = "xé" := by decide
example : (update_pair ⟨"x", "é"⟩).2.right = "é" := by decide

def decodeFuel : Nat := 60

def decode (bytes : Array UInt8) : Option (Option String) :=
  «String::from_utf8$fuel» decodeFuel bytes

example : decode #[0xC3, 0xA9] = some (some "é") := by decide
example : decode #[0xC3] = some none := by decide
example : decode #[0xC0, 0xAF] = some none := by decide
example : decode #[0xED, 0xA0, 0x80] = some none := by decide
example : decode #[0xF4, 0x90, 0x80, 0x80] = some none := by decide

end Vesper
"#;
    const SHADOW: &str = r#"pub copy struct Impl { n: u32 }
impl Impl {
    pub fn len(in self) -> u32 { self.n }
    pub fn try_byte_at(in self, at: u64) -> u32 { self.n }
    pub fn push_str(in self, x: u64) -> u32 { self.n }
    pub fn push_char(in self, x: u32) -> u32 { self.n }
    pub fn resize(in self, x: u64, y: u32) -> u32 { self.n }
    pub fn reserve(in self, n: u64) -> u32 { self.n }
    pub fn find_not_in(in self, lo: u64, hi: u64, high: bool) -> u32 { self.n }
}
pub fn all(in v: Impl) -> (u32, u32, u32, u32, u32, u32, u32) {
    (v.len(), v.try_byte_at(0), v.push_str(0), v.push_char(0), v.resize(0, 0), v.reserve(0),
        v.find_not_in(0, 0, false))
}
"#;
    const METHODS: &[&str] = &[
        "len",
        "try_byte_at",
        "push_str",
        "push_char",
        "resize",
        "reserve",
        "find_not_in",
    ];
    const BYTE_COUNT: &str = "_root_.«String».«utf8ByteSize»";
    const VALID: &str = "_root_.«Nat».«isValidChar»";
    const FIRST_INDEX: &str = "_root_.«List».«findIdx?»";
    const FILL: &str = "_root_.«Array».«replicate»";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let result = emit_callback_lean(SOURCE);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let module = String::from_utf8(result.stdout).unwrap();
    for op in [BYTE_COUNT, VALID, FILL, FIRST_INDEX] {
        assert!(module.contains(op), "{op}");
    }
    if let Some(lean) = lean() {
        let fixture = Fixture::new(SOURCE.as_bytes());
        let path = fixture.root.join("Mutation.lean");
        fs::write(&path, module + CHECKS).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr),
        );
    }
    let result = emit_callback_lean(SHADOW);
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let module = String::from_utf8(result.stdout).unwrap();
    for method in METHODS {
        assert!(module.contains(&format!("def «Impl::{method}»")));
    }
    for op in [BYTE_COUNT, VALID, FILL, FIRST_INDEX] {
        assert!(!module.contains(op), "{op}");
    }
    for source in [
        r#"pub fn chain(in text: String, lo: u64, hi: u64) -> u64 {
    let mut n: u64 = 0;
    for _ in 0..1 {
        let view = text[lo..hi];
        n = view.len();
    }
    n
}"#,
        r#"pub fn size(in s: Str) -> u64 { s.len() }
pub fn chain(in text: String, lo: u64, hi: u64) -> u64 {
    let mut n: u64 = 0;
    for _ in 0..1 {
        n = size(in text[lo..hi]);
    }
    n
}"#,
        r#"pub fn append(inout text: String) -> u64 { let old = text.as_bytes(); text.push_str(in "more"); old.len() }"#,
        r#"pub fn change(inout t: String, in x: Str) { t.push_str(in x); }
pub fn test(inout t: String) { change(inout t, in t); }"#,
        r#"pub fn change(inout xs: ChunkSeq[u32]) -> u64 { let parts = xs.as_slice(); xs.resize(0, 0); parts.len() }"#,
    ] {
        let rejected = emit_callback_lean(source);
        assert!(!rejected.status.success(), "{source}");
        assert!(rejected.stdout.is_empty(), "{source}");
    }
}

#[test]
fn cfg_pop_reads_before_updating_the_original_field() {
    const SOURCE: &str = r#"pub struct Stack { words: ChunkSeq[u32], tag: u32 }
pub fn one(inout stack: Stack) -> Option[u32] {
    let mut answer: Option[u32] = None;
    for _ in 0..1 {
        answer = stack.words.pop();
    }
    answer
}

pub fn discard(inout stack: Stack) {
    for _ in 0..1 {
        let _ = stack.words.pop();
    }
}

pub fn main() -> u64 {
    let mut stack = Stack { words: ChunkSeq::new[u32](), tag: 7 };
    if one(inout stack).unwrap_or(11) != 11 || stack.words.len() != 0 { return 1; }
    stack.words.push(23);
    stack.words.push(29);
    if one(inout stack).unwrap_or(0) != 29 || stack.words.len() != 1 { return 2; }
    if one(inout stack).unwrap_or(0) != 23 || stack.words.len() != 0 { return 3; }
    if one(inout stack).unwrap_or(31) != 31 || stack.tag != 7 { return 4; }
    stack.words.push(41);
    discard(inout stack);
    discard(inout stack);
    if stack.words.len() != 0 || stack.tag != 7 { return 5; }
    42
}
"#;
    const SHADOW: &str = r#"pub copy struct Reader { value: u32 }
impl Reader { pub fn pop(in self) -> Option[u32] { Some(self.value) } }
pub fn read(in r: Reader) -> Option[u32] {
    let mut answer: Option[u32] = None;
    for _ in 0..1 { answer = r.pop(); }
    answer
}
"#;
    const CHECKS: &str = r#"
namespace Vesper

def testFuel : Nat := 32
example (xs : Array UInt32) (tag : UInt32) :
    «one$fuel» testFuel ⟨xs,tag⟩ = some (xs.back?,⟨xs.pop,tag⟩) := by rfl
example : «one$fuel» testFuel ⟨#[],7⟩ = some (none,⟨#[],7⟩) := by rfl
example : «one$fuel» testFuel ⟨#[23,29],7⟩ = some (some 29,⟨#[23],7⟩) := by rfl
example (xs : Array UInt32) (tag : UInt32) :
    «discard$fuel» testFuel ⟨xs,tag⟩ = some ((),⟨xs.pop,tag⟩) := by rfl
example : «main$fuel» testFuel = some 42 := by decide

end Vesper
"#;
    const METHOD: &str = "def «Reader::pop»";
    const ARRAY_POP: &str = "«Array».«pop»";
    const EXPECTED: &str = "42";
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let fixture = Fixture::new(SOURCE.as_bytes());
    for flags in [&[][..], &["--no-opt"][..]] {
        let runtime = run_fixture_cli(&fixture, &[&["run"][..], flags].concat());
        assert!(
            runtime.status.success(),
            "{}",
            String::from_utf8_lossy(&runtime.stderr)
        );
        assert_eq!(String::from_utf8(runtime.stdout).unwrap().trim(), EXPECTED);
        let emitted = run_fixture_cli(
            &fixture,
            &[&["emit", "--emit", LEAN_OUTPUT][..], flags].concat(),
        );
        assert!(
            emitted.status.success(),
            "{}",
            String::from_utf8_lossy(&emitted.stderr)
        );
        let module = String::from_utf8(emitted.stdout).unwrap();
        for operation in ["back?", "pop"] {
            assert!(module.contains(&format!("«Array».«{operation}»")));
        }
        if let Some(lean) = lean() {
            let path = fixture.root.join("Pop.lean");
            fs::write(&path, module + CHECKS).unwrap();
            let checked = run(Command::new(lean).arg(path));
            assert!(
                checked.status.success(),
                "{}{}",
                String::from_utf8_lossy(&checked.stdout),
                String::from_utf8_lossy(&checked.stderr)
            );
        }
    }

    let shadow = emit_callback_lean(SHADOW);
    assert!(
        shadow.status.success(),
        "{}",
        String::from_utf8_lossy(&shadow.stderr)
    );
    let module = String::from_utf8(shadow.stdout).unwrap();
    assert!(module.contains(METHOD) && !module.contains(ARRAY_POP));
    for source in [
        "pub fn read(in xs: Slice[u32]) -> Option[u32] { xs.pop() }",
        "pub fn temporary() -> Option[u32] { ChunkSeq::new[u32]().pop() }",
        "pub fn borrowed(in xs: ChunkSeq[u32]) -> Option[u32] { xs.pop() }",
        "pub fn wrong(inout xs: ChunkSeq[u32]) -> Option[u32] { xs.pop(1) }",
    ] {
        let refused = emit_callback_lean(source);
        assert!(!refused.status.success(), "{source}");
        assert!(refused.stdout.is_empty(), "{source}");
    }
}

#[test]
fn lean_rotations_use_the_full_bit_pattern_and_modular_count() {
    const SOURCE: &str = r#"pub fn left(x: u32, n: u32) -> u32 { rotate_left(x,n) }
pub fn right(x: u64, n: u32) -> u64 { rotate_right(x,n) }
pub fn byte(x: u8, n: u64) -> u8 { rotate_right(x,n) }
pub fn signed(x: i16, n: u32) -> i16 { rotate_left(x,n) }
pub fn wide(x: i64, n: i8) -> i64 { rotate_right(x,n) }
pub fn narrow(x: i8, n: u16) -> i8 { rotate_left(x,n) }
pub fn wleft(x: u32, n: u32) -> u32 { wrapping_shl_u32(x,n) }
pub fn wright(x: u32, n: u32) -> u32 { wrapping_shr_u32(x,n) }
pub fn main() -> u64 {
    if left(2147483648, 1) != 1 || left(7, 32) != 7 { return 1; }
    if right(1,65) != 9223372036854775808 { return 2; }
    if byte(1,18446744073709551615) != 2 { return 3; }
    if signed(-32768, 1) != 1 || wide(1,-1) != 2 { return 4; }
    if narrow(-2, 9) != -3 { return 5; }
    if wleft(2147483648, 1) != 0 || wright(1,1) != 0 { return 6; }
    42
}
"#;
    const CHECKS: &str = r#"
namespace Vesper
example (x n : UInt32) : left x n =
    UInt32.ofBitVec (x.toBitVec.rotateLeft n.toNat) := by rfl
example (x : UInt64) (n : UInt32) : right x n =
    UInt64.ofBitVec (x.toBitVec.rotateRight n.toNat) := by rfl
example : byte 1 18446744073709551615 = 2 := by decide
example : signed (-32768) 1 = 1 := by decide
example : wide 1 (-1) = 2 := by decide
example : narrow (-2) 9 = -3 := by decide
example : wleft 2147483648 1 = 0 := by decide
example : wright 1 1 = 0 := by decide
example : main = 42 := by decide
end Vesper
"#;
    const EXPECTED: &str = "42";
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let fixture = Fixture::new(SOURCE.as_bytes());
    for flags in [&[][..], &["--no-opt"][..]] {
        let runtime = run_fixture_cli(&fixture, &[&["run"][..], flags].concat());
        assert!(
            runtime.status.success(),
            "{}",
            String::from_utf8_lossy(&runtime.stderr)
        );
        assert_eq!(String::from_utf8(runtime.stdout).unwrap().trim(), EXPECTED);
        let emitted = run_fixture_cli(
            &fixture,
            &[&["emit", "--emit", LEAN_OUTPUT][..], flags].concat(),
        );
        assert!(
            emitted.status.success(),
            "{}",
            String::from_utf8_lossy(&emitted.stderr)
        );
        let module = String::from_utf8(emitted.stdout).unwrap();
        for operation in ["rotateLeft", "rotateRight"] {
            assert!(module.contains(&format!("«BitVec».«{operation}»")));
        }
        if let Some(lean) = lean() {
            let path = fixture.root.join("Rotations.lean");
            fs::write(&path, module + CHECKS).unwrap();
            let checked = run(Command::new(lean).arg(path));
            assert!(
                checked.status.success(),
                "{}{}",
                String::from_utf8_lossy(&checked.stdout),
                String::from_utf8_lossy(&checked.stderr)
            );
        }
    }
    for source in [
        "pub fn f(x: u32) -> u32 { rotate_left(x, false) }",
        "pub fn f(x: u128, n: u32) -> u128 { rotate_right(x, n) }",
        "pub fn f(x: u8, n: i128) -> u8 { rotate_left(x, n) }",
    ] {
        let refused = emit_callback_lean(source);
        assert!(!refused.status.success(), "{source}");
        assert!(refused.stdout.is_empty(), "{source}");
    }
}

#[test]
fn lean_matches_intern_growth_reuse_and_operator_ids() {
    use std::fmt::Write;
    const INTERN: &str = "packages/vesper-std/intern/src/lib.ves";
    const TAIL: &str = "packages/vesper-optimize/src/tail_arena.ves";
    const ENTRY: &str = "pub fn arena_operator_ids(";
    // The ninth distinct symbol triggers rehashing. Repeat symbols on
    // either side of the resize, including non-ASCII and empty strings.
    const NAMES: &[&str] = &[
        "",
        "tag",
        "γ",
        "é",
        "prefixABC",
        "prefixABD",
        "prefixABCDEF012345",
        "γ",
        "prefixABCE",
        "a",
        "<=",
        "+%",
        "prefixABC",
        "+%",
        "<=",
        "",
    ];
    // The checksum folds first-occurrence IDs, then packs the pair below it.
    const EXPECTED: &str = "12770997732759272746";
    const FUEL: u32 = 500;
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let root = support::repo_root();
    let intern = fs::read_to_string(root.join(INTERN)).unwrap();
    let tail = fs::read_to_string(root.join(TAIL)).unwrap();
    let section = |start: &str, end: &str| {
        let body = &intern[intern.find(start).unwrap()..];
        &body[..body.find(end).unwrap()]
    };
    let mut source = [
        section("pub copy struct Symbol", "impl Eq for Symbol"),
        section("pub struct Interner", "// The hash"),
        section("pub fn hash_str(", "// Each scalar sequence"),
        "impl Interner {",
        section("    fn range(", "    // The symbol for `s`"),
        // Stop after intern. Cross-interner copies require additional helpers.
        section("    pub fn lookup_view(", "    pub fn intern_symbol_of("),
        "}",
        &tail[tail.find(ENTRY).unwrap()..],
        "fn main() -> u64 {",
        "    let mut t = interner_new();",
        "    let mut value: u64 = 1;",
    ]
    .join("\n");
    for (i, name) in NAMES.iter().enumerate() {
        write!(source, "\n    let sym{i} = t.intern(in {name:?});").unwrap();
        write!(
            source,
            "\n    value = wrapping_add(wrapping_mul(value, 31), widen_u64(sym{i}.id));"
        )
        .unwrap();
    }
    source.push_str(
        r#"
    match arena_operator_ids(in t) {
        Some(pair) => {
            let (cmp, add) = pair;
            wrapping_add(wrapping_mul(value, 1024),
                wrapping_add(wrapping_mul(widen_u64(cmp), 32), widen_u64(add)))
        },
        None => 0,
    }
}
"#,
    );
    let fixture = Fixture::new(source.as_bytes());
    let runtime = run_fixture_cli(&fixture, &["run"]);
    assert!(
        runtime.status.success(),
        "{}",
        String::from_utf8_lossy(&runtime.stderr)
    );
    assert_eq!(String::from_utf8(runtime.stdout).unwrap().trim(), EXPECTED);
    let emitted = emit_callback_lean(&source);
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    if let Some(lean) = lean() {
        let path = fixture.root.join("Interner.lean");
        let mut code = String::from_utf8(emitted.stdout).unwrap();
        writeln!(
            code,
            "\n#eval Vesper.main\n#eval (Vesper.«main$fuel» {FUEL} : Option UInt64)"
        )
        .unwrap();
        fs::write(&path, code).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
        assert_eq!(
            String::from_utf8(checked.stdout).unwrap().trim(),
            format!("{EXPECTED}\nsome {EXPECTED}")
        );
    }
}

#[test]
fn lean_monad_binder_does_not_capture_parameters_or_fields() {
    const SOURCE: &str = r#"copy struct Meter { m: u64 }

impl Meter {
    fn m(in self) -> u64 { self.m }
}

fn advance(inout m: Meter, steps: u64) {
    for _ in 0..steps {
        m.m = m.m +% 1;
    }
}

fn total(m: u64, steps: u64) -> u64 {
    let mut meter = Meter { m: m };
    advance(inout meter, steps);
    meter.m()
}

fn main() -> u64 { total(40, 2) }
"#;
    const REPORT: &str = "lean-report";
    const PROOF: &str = "-- proof\n";
    const OMITTED: &str = "-- omitted\n";
    const EXPECTED: &str = "42";
    const FUEL: u64 = 64;
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let fixture = Fixture::new(SOURCE.as_bytes());
    let runtime = run_fixture_cli(&fixture, &["run"]);
    assert!(
        runtime.status.success(),
        "{}",
        String::from_utf8_lossy(&runtime.stderr)
    );
    assert_eq!(String::from_utf8(runtime.stdout).unwrap().trim(), EXPECTED);
    let emitted = emit_lean_format(SOURCE, REPORT);
    assert!(
        emitted.status.success(),
        "{}",
        String::from_utf8_lossy(&emitted.stderr)
    );
    let report = String::from_utf8(emitted.stdout).unwrap();
    let (code, rest) = report.split_once(PROOF).unwrap();
    let (proof, _) = rest.split_once(OMITTED).unwrap();
    assert!(code.contains("def «total» («m» : _root_.«UInt64»)"));
    for module in [code, proof] {
        assert!(module.contains("def «Meter::m»"));
        assert!(module.contains(".«m»"));
        assert!(module.contains("«steps» : _root_.«UInt64»"));
        assert!(module.contains("«$local_m» : «Meter»"));
        if let Some(lean) = lean() {
            let path = fixture.root.join("MonadName.lean");
            let checked = format!(
                r#"{module}
example : (Vesper.«total$fuel» {FUEL} 40 2 : Option UInt64) = some {EXPECTED} := by rfl
example : (Vesper.«total$fuel» {FUEL} 40 0 : Option UInt64) = some 40 := by rfl
example : (Vesper.«total$fuel» 0 40 2 : Option UInt64) = none := by rfl
"#
            );
            fs::write(&path, checked).unwrap();
            let result = run(Command::new(lean).arg(path));
            assert!(
                result.status.success(),
                "{}{}",
                String::from_utf8_lossy(&result.stdout),
                String::from_utf8_lossy(&result.stderr)
            );
        }
    }
}

#[test]
fn lean_report_exposes_the_checked_loop_companion_and_rejects_omitted_obligations() {
    const REPORT: &str = "lean-report";
    const LOOP: &str = r#"const LIMIT: u64 = 258;
pub fn count(n: u64) -> u64 {
    let mut answer = 0u64;
    for _ in 0..n {
        answer = answer +% 1;
    }
    answer
}
pub fn from_constant() -> u64 { count(LIMIT) }"#;
    const PROOF: &str = r#"use @vesper-std/verify::{Int,ghost_calc};
@proof fn chain(x:Int) {ghost calc {x*x == x*x+0; <= x*x+1 }}
fn keep(x:bool)->bool ensures result==x {x}"#;
    const PROOF_SECTION: &str = "-- proof\n";
    const OMITTED_SECTION: &str = "-- omitted\n";
    const TOTALITY_SECTION: &str = "-- totality\n";
    const CONTRACTS_SECTION: &str = "-- contracts\n";
    const LOOP_FUEL: &str = "def «count$fuel»";
    const CALLER_FUEL: &str = "def «from_constant$fuel»";
    const SKIPPED_CONSTANTS: [&str; 2] = ["«LIMIT»", "«const$LIMIT»"];
    const PARTIAL_DEFINITION: &str = "partial def";
    const EXECUTABLE_LOOP: &str = "Vesper.count";
    const LOOP_STATUS: &str = "count: fuel";
    const MISSING_OBLIGATION: &str = "lean-report cannot include separate ghost proofs";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let emitted = emit_callback_lean(LOOP);
    let reported = emit_lean_format(LOOP, REPORT);
    assert!(emitted.status.success());
    assert!(
        reported.status.success(),
        "{}",
        String::from_utf8_lossy(&reported.stderr)
    );
    let report = String::from_utf8(reported.stdout).unwrap();
    let (code, rest) = report.split_once(PROOF_SECTION).unwrap();
    assert_eq!(code.as_bytes(), emitted.stdout);
    assert!(code.contains(PARTIAL_DEFINITION) && code.contains(LOOP_FUEL));
    let (proof, rest) = rest.split_once(OMITTED_SECTION).unwrap();
    assert!(proof.contains(LOOP_FUEL) && !proof.contains(PARTIAL_DEFINITION));
    for module in [code, proof] {
        assert!(module.contains(CALLER_FUEL));
        for name in SKIPPED_CONSTANTS {
            assert!(!module.contains(name), "{name}");
        }
    }
    if let Some(lean) = lean() {
        let fixture = Fixture::new(LOOP.as_bytes());
        let path = fixture.root.join("Counter.lean");
        fs::write(&path, proof).unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr),
        );
    }
    let (omitted, rest) = rest.split_once(TOTALITY_SECTION).unwrap();
    assert!(omitted.lines().any(|name| name == EXECUTABLE_LOOP));
    let (totality, contracts) = rest.split_once(CONTRACTS_SECTION).unwrap();
    assert!(totality.lines().any(|row| row == LOOP_STATUS));
    assert!(contracts.trim().is_empty());
    let length = emit_lean_format("pub fn size(s: Str) -> u64 { s.len() }", REPORT);
    assert!(length.status.success());
    let report = String::from_utf8(length.stdout).unwrap();
    let (code, rest) = report.split_once(PROOF_SECTION).unwrap();
    let (proof, _) = rest.split_once(OMITTED_SECTION).unwrap();
    for module in [code, proof] {
        assert!(module.contains("_root_.«String».«utf8ByteSize»"));
    }
    for source in [
        PROOF,
        "pub fn bad() -> u64 { true }",
        "pub fn bad(s: Str, lo: u64, hi: u64) -> u64 { s[lo..hi].len() }",
    ] {
        let output = emit_lean_format(source, REPORT);
        assert!(!output.status.success(), "{source}");
        assert!(output.stdout.is_empty(), "{source}");
        if source == PROOF {
            assert!(String::from_utf8_lossy(&output.stderr).contains(MISSING_OBLIGATION));
        }
    }
}

#[test]
fn lent_callback_forwarding_requires_a_resolved_borrow_and_no_escape() {
    const SOURCE: &str = r#"
fn read(in k: fn(u64) -> u64, x: u64) -> u64 { k(x) }
fn run(in f: fn(u64) -> u64) -> u64 { f(40) }
fn forward(in k: fn(u64) -> u64) -> u64 { run(in |x| read(in k, x)) }
pub fn main() -> u64 { forward(in |x| x +% 2) }
"#;
    const FORWARD: &str = "read(in k, x)";
    const FORWARD_DEF: &str = "def «forward»";
    const SHADOW: &str = "let read = |in f: fn(u64) -> u64, x: u64| f(x) +% 8; run(in |x|";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    for source in [
        SOURCE.to_owned(),
        SOURCE.replace(FORWARD, "read(in k, k(x))"),
    ] {
        let output = emit_callback_lean(&source);
        assert!(
            output.status.success()
                && String::from_utf8_lossy(&output.stdout).contains(FORWARD_DEF),
            "{source}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // The local callable's own signature determines whether it borrows k.
    // Its extra addition distinguishes it from the top-level function.
    let local = SOURCE.replace("run(in |x|", SHADOW);
    let fixture = Fixture::new(local.as_bytes());
    let runtime = run_fixture_cli(&fixture, &["run"]);
    assert!(runtime.status.success());
    assert_eq!(String::from_utf8_lossy(&runtime.stdout).trim(), "50");
    let emitted = emit_callback_lean(&local);
    assert!(emitted.status.success());
    if let Some(lean) = lean() {
        let path = fixture.root.join("Local.lean");
        let module = String::from_utf8(emitted.stdout).unwrap();
        fs::write(
            &path,
            module + "\nexample : Vesper.main = 50 := by decide\n",
        )
        .unwrap();
        let checked = run(Command::new(lean).arg(path));
        assert!(
            checked.status.success(),
            "{}{}",
            String::from_utf8_lossy(&checked.stdout),
            String::from_utf8_lossy(&checked.stderr)
        );
    }
    for mutant in [
        SOURCE
            .replace("fn read(in k", "fn read(sink k")
            .replace(FORWARD, "read(sink k, x)"),
        SOURCE
            .replace("fn read(in k", "fn read(inout k")
            .replace(FORWARD, "read(inout k, x)"),
        SOURCE.replace("fn read(in k: fn", "fn read(in k: copy fn"),
        local
            .replace("|in f", "|sink f")
            .replace(FORWARD, "read(sink k, x)"),
        SOURCE.replace(
            "run(in |x| read(in k, x))",
            "let g = |x: u64| read(in k, x); g(40)",
        ),
        SOURCE.replace(FORWARD, "{ let g = k; g(x) }"),
    ] {
        assert_ne!(mutant, SOURCE);
        let output = emit_callback_lean(&mutant);
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && diagnostic.contains(CALLBACK_CAPTURE),
            "{mutant}: {diagnostic}"
        );
    }
}

#[test]
fn measured_direct_probe_forwards_loans_and_decreases_the_budget() {
    const SCAN: &str = r#"
pub copy struct Row { start: u32, code: u8 }
pub struct Data { rows: ChunkSeq[Row] }
fn probe(in data: Data, in text: Slice[u8], lo: u32, hi: u32, i: u64, found: bool) -> Option[bool] {
    match data.rows.try_get(i) {
        None => None,
        Some(row) => Some(found || (lo <= row.start && row.start < hi && i < text.len())),
    }
}
pub fn scan(in data: Data, in text: Slice[u8], lo: u32, hi: u32,
            i: u64, remaining: u64, found: bool) -> bool {
    if remaining == 0 {
        found
    } else {
        match probe(in data, in text, lo, hi, i, found) {
            Option::Some(next) => scan(in data, in text, lo, hi, i +% 1, remaining -% 1, next),
            Option::None => false,
        }
    }
}
"#;
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let baseline = emit_callback_lean(SCAN);
    let lean = String::from_utf8_lossy(&baseline.stdout);
    assert!(
        baseline.status.success() && lean.contains(SCAN_MEASURE) && !lean.contains(PARTIAL_SCAN),
        "{}",
        String::from_utf8_lossy(&baseline.stderr)
    );
    for (before, after) in [
        ("remaining -% 1", "remaining"),
        ("remaining -% 1", "remaining -% 2"),
        ("remaining == 0", "i == 0"),
        ("i +% 1", "i +% 2"),
        ("lo, hi, i, found", "hi, lo, i, found"),
        ("lo, hi, i +% 1", "hi, lo, i +% 1"),
        ("-% 1, next", "-% 1, found"),
        (
            "None => None,",
            "None => Some(scan(in data, in text, lo, hi, i, 1, found)),",
        ),
    ] {
        let mutant = SCAN.replace(before, after);
        assert_ne!(mutant, SCAN);
        let output = emit_callback_lean(&mutant);
        let lean = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && !lean.contains(SCAN_MEASURE) && lean.contains(PARTIAL_SCAN),
            "{mutant}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
}

#[test]
fn measured_table_scan_requires_flat_copy_rows_and_unchanged_loans() {
    const SCAN: &str = r#"
pub copy struct Row { start: u32, code: u8 }
pub copy struct Window { index: u64, result: u8 }
pub fn scan(in step: fn(in ChunkSeq[Row], Window) -> Option[Window],
            in rows: ChunkSeq[Row], remaining: u64, window: Window) -> Window {
    if remaining == 0 {
        window
    } else {
        match step(in rows, window) {
            Option::Some(next) => scan(in step, in rows, remaining -% 1, next),
            Option::None => window,
        }
    }
}
"#;
    const ALTERNATIVE: &str = "in alt: ChunkSeq[Row], in rows:";
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let baseline = emit_callback_lean(SCAN);
    let lean = String::from_utf8_lossy(&baseline.stdout);
    assert!(
        baseline.status.success() && lean.contains(SCAN_MEASURE) && !lean.contains(PARTIAL_SCAN)
    );
    for mutant in [
        SCAN.replace("code: u8", "code: copy fn(u64) -> u8"),
        SCAN.replace("code: u8", "code: ChunkSeq[u8]"),
        SCAN.replace("code: u8", "code: u8 @@ affine"),
        SCAN.replace("ChunkSeq[Row]", "ChunkSeq[u64]"),
        SCAN.replace("in rows", "inout rows")
            .replace("fn(in ChunkSeq", "fn(inout ChunkSeq"),
        SCAN.replace("in rows:", ALTERNATIVE)
            .replace("in step, in rows,", "in step, in rows, in alt,"),
        SCAN.replace("in rows:", ALTERNATIVE)
            .replace("step(in rows", "step(in alt")
            .replace("in step, in rows,", "in step, in alt, in rows,"),
    ] {
        assert_ne!(mutant, SCAN);
        let output = emit_callback_lean(&mutant);
        let lean = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && !lean.contains(SCAN_MEASURE) && lean.contains(PARTIAL_SCAN),
            "{mutant}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    let write = SCAN
        .replace("fn(in ChunkSeq", "fn(inout ChunkSeq")
        .replace("step(in rows", "step(inout rows");
    let output = emit_callback_lean(&write);
    let diagnostic = String::from_utf8_lossy(&output.stderr);
    assert!(
        !output.status.success() && diagnostic.contains(SHARED_LOAN),
        "{write}: {diagnostic}"
    );
}

#[test]
fn measured_record_scan_checks_fields_modes_and_captures() {
    const SCAN: &str = r#"
pub copy struct Window { lower: u64, upper: u64, result: u8 }
pub fn scan(in step: fn(Window) -> Option[Window], remaining: u64, window: Window) -> Window {
    if remaining == 0 {
        window
    } else {
        match step(window) {
            Option::Some(next) => scan(in step, remaining -% 1, next),
            Option::None => window,
        }
    }
}
"#;
    const ARRAY_ESCAPE: &str = r#"
pub fn read(in rows: ChunkSeq[u8]) -> Window {
    scan(in |w| Some(Window { lower: w.lower, upper: w.upper, result: rows }), 1,
        Window { lower: 0, upper: 0, result: rows })
}
"#;
    const MUTATE: &str = r#"
pub fn mutate() -> Window {
    let mut value = 0u8;
    scan(in |w| { value = 1; Some(w) }, 1, Window { lower: 0, upper: 0, result: value })
}
"#;
    const CALL_CONFLICT: &str = "ownership-call";

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let baseline = emit_callback_lean(SCAN);
    let emitted = String::from_utf8_lossy(&baseline.stdout);
    assert!(
        baseline.status.success()
            && emitted.contains(SCAN_MEASURE)
            && !emitted.contains(PARTIAL_SCAN)
    );

    for mutant in [
        SCAN.replace("result: u8", "result: copy fn(u64) -> u8"),
        SCAN.replace(
            "copy struct Window { lower: u64, upper: u64, result: u8 }",
            "copy enum Window { Hit(u8), Miss }",
        ),
        SCAN.replace("remaining -% 1", "remaining -% 2"),
        SCAN.replace("-% 1, next", "-% 1, window"),
        SCAN.replace(
            "in step: fn",
            "in replacement: fn(Window) -> Option[Window], in step: fn",
        )
        .replace("scan(in step,", "scan(in step, in replacement,"),
        SCAN.replace("Option[Window],", "Option[Window] eff [Fail[u64]],")
            .replace("-> Window {", "-> Window eff [Fail[u64]] {"),
    ] {
        assert_ne!(mutant, SCAN);
        let output = emit_callback_lean(&mutant);
        let lean = String::from_utf8_lossy(&output.stdout);
        assert!(
            output.status.success() && !lean.contains(SCAN_MEASURE) && lean.contains(PARTIAL_SCAN),
            "{mutant}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
    }
    // The literal may write the local while lent, provided the other
    // argument does not simultaneously read that same local.
    let independent = SCAN.to_owned() + &MUTATE.replace("result: value", "result: 0");
    assert!(emit_callback_lean(&independent).status.success());
    for (mutant, reason) in [
        (
            SCAN.replace("result: u8", "result: ChunkSeq[u8]") + ARRAY_ESCAPE,
            CALLBACK_CAPTURE,
        ),
        (SCAN.to_owned() + MUTATE, CALL_CONFLICT),
        (
            SCAN.replace("fn(Window)", "fn(inout Window)")
                .replace("step(window)", "step(inout window)"),
            SHARED_LOAN,
        ),
    ] {
        let output = emit_callback_lean(&mutant);
        let diagnostic = String::from_utf8_lossy(&output.stderr);
        assert!(
            !output.status.success() && diagnostic.contains(reason),
            "{mutant}: {diagnostic}"
        );
    }
}

#[test]
fn measured_callback_scan_requires_a_guard_and_a_stable_callback() {
    const SCAN: &str = r#"
fn scan(in step: fn(u64, u64) -> Option[u64], i: u64, remaining: u64, state: u64) -> u64 {
    if remaining == 0 {
        state
    } else {
        match step(i, state) {
            Option::Some(next) => scan(in step, i +% 1, remaining -% 1, next),
            Option::None => 0,
        }
    }
}
"#;
    const STEP: &str = "remaining -% 1";
    const COMPANION: &str = "«scan$fuel»";

    fn emit(source: &str) -> String {
        let output = emit_callback_lean(source);
        assert!(
            output.status.success(),
            "{source}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        String::from_utf8(output.stdout).unwrap()
    }

    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    for source in [
        SCAN.to_owned(),
        SCAN.replace(STEP, "wrapping_sub(remaining, 1)"),
    ] {
        let lean = emit(&source);
        assert!(lean.contains(SCAN_MEASURE), "{source}");
        assert!(
            !lean.contains(PARTIAL_SCAN) && !lean.contains(COMPANION),
            "{source}"
        );
    }
    for mutant in [
        SCAN.replace(STEP, "remaining"),
        SCAN.replace(STEP, "remaining -% 2"),
        SCAN.replace(STEP, "remaining +% 1"),
        SCAN.replace("next", "remaining"),
        SCAN.replace(
            "Option::None => 0",
            "Option::None => scan(in step, i, remaining, state)",
        ),
        SCAN.replace("in step:", "in alt: fn(u64, u64) -> Option[u64], in step:")
            .replace("scan(in step,", "scan(in step, in alt,"),
        SCAN.replace("in step", "inout step"),
        format!("fn step(i: u64, n: u64) -> Option[u64] {{ Option::None }}\n{SCAN}"),
    ] {
        assert_ne!(mutant, SCAN);
        let lean = emit(&mutant);
        assert!(!lean.contains(SCAN_MEASURE), "{mutant}");
        assert!(
            lean.contains(PARTIAL_SCAN) && lean.contains(COMPANION),
            "{mutant}"
        );
    }
}

#[test]
fn recursive_callbacks_keep_distinct_fail_labels_in_proofs() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = include_str!("../../../tests/fixtures/lean_extract/recursive_callbacks.ves");
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("recursive-callbacks.lean");
    fs::write(
        &proofs,
        include_str!("../../../tests/fixtures/lean_extract/recursive_callbacks.proofs.lean"),
    )
    .unwrap();
    let args = [
        "--extract",
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "bounce=VesperProofs.RecursiveCallbacks.bounce_contract",
        "--contract-witness",
        "bounce=VesperProofs.RecursiveCallbacks.bounce_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let output = f.verify(&args);
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert!(output.status.success(), "{report}");
    assert_eq!(report["audit"]["kernel_replayed"], true);
    let wrong = Fixture::new(source.replace("left.raise(7)", "right.raise(7)").as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
}

#[test]
fn effectful_recursive_callback_contract_admission_uses_total_proof_projection() {
    let _serial = SERIAL.lock().unwrap_or_else(|p| p.into_inner());
    let Some(lean) = lean() else { return };
    let source = include_str!("../../../tests/fixtures/lean_extract/recursive_values.ves");
    let f = Fixture::new(source.as_bytes());
    let proofs = f.root.join("recursive-values.lean");
    let store = f.root.join("proof-store");
    fs::write(
        &proofs,
        include_str!("../../../tests/fixtures/lean_extract/recursive_values.proofs.lean"),
    )
    .unwrap();
    let args = [
        "--extract",
        "--olean-store",
        store.to_str().unwrap(),
        "--proofs",
        proofs.to_str().unwrap(),
        "--contract-proof",
        "down=VesperProofs.RecursiveValues.down_contract",
        "--contract-witness",
        "down=VesperProofs.RecursiveValues.down_input",
        "--allow-axiom",
        "propext",
        "--allow-axiom",
        "Classical.choice",
        "--allow-axiom",
        "Quot.sound",
        "--lean",
        lean.to_str().unwrap(),
        "--timeout",
        "300",
        "--json",
    ];
    let audited = f.verify(&args);
    assert!(
        audited.status.success(),
        "{}",
        String::from_utf8_lossy(&audited.stdout)
    );
    let report: Value = serde_json::from_slice(&audited.stdout).unwrap();
    assert_eq!(
        report["checked_contracts"],
        serde_json::json!({"down": "VesperProofs.RecursiveValues.down_contract"})
    );
    assert_eq!(
        report["checked_preconditions"],
        serde_json::json!({"down": "VesperProofs.RecursiveValues.down_input"})
    );
    assert_eq!(report["scope"], "source_lean_fuel_projection");
    assert_eq!(
        report["omitted_executable_definitions"],
        serde_json::json!(["Vesper.down", "Vesper.main", "Vesper.spin", "Vesper.stored"])
    );
    assert_eq!(report["olean_certificate"]["cache_hit"], false);
    let cached = f.verify(&args);
    assert!(
        cached.status.success(),
        "{}",
        String::from_utf8_lossy(&cached.stdout)
    );
    let cached: Value = serde_json::from_slice(&cached.stdout).unwrap();
    assert_eq!(cached["olean_certificate"]["cache_hit"], true);
    assert_eq!(cached["lean_model_blake3"], report["lean_model_blake3"]);
    assert_eq!(cached["audit"]["kernel_replayed"], true);
    let object_id = cached["olean_certificate"]["object_id"].as_str().unwrap();
    let digest = object_id.strip_prefix("b3v1:artifact:blob:").unwrap();
    const SHARD_HEX_DIGITS: usize = 2;
    let artifact = store
        .join("objects/v1/artifact/blob")
        .join(&digest[..SHARD_HEX_DIGITS])
        .join(digest);
    let original = fs::read(&artifact).unwrap();
    let mut changed = original.clone();
    changed[0] ^= 1;
    fs::write(&artifact, &changed).unwrap();
    reject_json(f.verify(&args), Some("store"));
    assert_eq!(fs::read(&artifact).unwrap(), changed);
    fs::remove_file(&artifact).unwrap();
    reject_json(f.verify(&args), Some("store"));
    assert!(!artifact.exists(), "never repair a missing object on a hit");
    fs::write(&artifact, original).unwrap();
    let mut derivations = fs::read_dir(store.join("derivations/v1")).unwrap();
    let shard = derivations.next().unwrap().unwrap().path();
    assert!(derivations.next().is_none());
    let mut records = fs::read_dir(shard).unwrap();
    let record = records.next().unwrap().unwrap().path();
    assert!(records.next().is_none());
    let saved = fs::read(&record).unwrap();
    fs::write(&record, []).unwrap();
    reject_json(f.verify(&args), Some("store"));
    assert_eq!(fs::metadata(&record).unwrap().len(), 0);
    fs::write(&record, &saved).unwrap();
    // The first 42 is the base-case result; leave the postcondition unchanged.
    let wrong = Fixture::new(source.replacen("42", "41", 1).as_bytes());
    reject_json(wrong.verify(&args), Some("compile"));
    // The projection does not allow unsafe declarations supplied by a proof.
    fs::write(
        &proofs,
        format!(
            "{}\nunsafe def forbidden : Nat := 0\n",
            include_str!("../../../tests/fixtures/lean_extract/recursive_values.proofs.lean")
        ),
    )
    .unwrap();
    reject_json(f.verify(&args), Some("kernel"));
}
