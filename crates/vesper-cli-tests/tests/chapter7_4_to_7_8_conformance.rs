//! Chapter 7.4–7.8 end-to-end compiler conformance tests (§7.4 Vesper Forge
//! Confinement, §7.5 Skeletal Enforestation & `@lean_notation`, and §§7.6–7.8
//! Standard Library, Domain, and Readability Sugar Catalogs).

#[path = "support/conformance.rs"]
mod conformance;
mod support;

use conformance::*;
use std::path::{Path, PathBuf};

const EXPECTED_42: &str = "42";
const EXPECTED_CATALOG_BITS: &str = "15";
const DIAG_LIFO_ORDER: &str = "E0315";
const DIAG_SUGAR_PASS_FLOOR: &str = "E0143";
const DIAG_SUGAR_EFFECT_HONESTY: &str = "E0144";
const DIAG_TELEMETRY_UNREDACTED: &str = "E0758";

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn copy_dir_recursive(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).unwrap();
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let ty = entry.file_type().unwrap();
        let dst_path = dst.join(entry.file_name());
        if ty.is_dir() {
            copy_dir_recursive(&entry.path(), &dst_path);
        } else {
            std::fs::copy(entry.path(), dst_path).unwrap();
        }
    }
}

fn stage_std_workspace(label: &str) -> (Scratch, PathBuf) {
    let scratch = Scratch::new(label);
    let root = repo_root();
    let deps_dir = scratch.0.join("deps");
    for pkg in ["core", "sugar", "bytes"] {
        copy_dir_recursive(
            &root.join("packages/vesper-std").join(pkg),
            &deps_dir.join(pkg),
        );
    }
    let app_dir = scratch.0.join("app");
    std::fs::create_dir_all(app_dir.join("src")).unwrap();
    std::fs::write(
        app_dir.join("Loom.toml"),
        "[package]\nname = \"@test/ch7-catalog\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Fail\", \"Alloc\", \"Trace\"]\n\n[dependencies]\n\"@vesper-std/core\" = { version = \"^0.1\", path = \"../deps/core\" }\n\"@vesper-std/sugar\" = { version = \"^0.1\", path = \"../deps/sugar\" }\n\"@vesper-std/bytes\" = { version = \"^0.1\", path = \"../deps/bytes\" }\n",
    )
    .unwrap();
    (scratch, app_dir)
}

#[test]
fn tier1_standard_domain_and_readability_sugar_catalog_runs_end_to_end() {
    let (_scratch, app_dir) = stage_std_workspace("ch7_catalog_complete");
    let probe_src = include_str!(
        "../../../tests/wasm-probes/breadth/sugar-7-5/chapter7-catalog-complete.probe"
    );
    std::fs::write(app_dir.join("src/main.ves"), probe_src).unwrap();
    let out = support::vesper().arg("run").arg(&app_dir).output().unwrap();
    assert!(
        out.status.success(),
        "ch7_catalog_complete run failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        EXPECTED_CATALOG_BITS
    );

    let (_log_scratch, log_app_dir) = stage_std_workspace("ch7_log_telemetry");
    let log_probe_src =
        include_str!("../../../tests/wasm-probes/breadth/sugar-7-5/chapter7-log-telemetry.probe");
    std::fs::write(log_app_dir.join("src/main.ves"), log_probe_src).unwrap();
    let log_check = support::vesper()
        .arg("check")
        .arg(&log_app_dir)
        .output()
        .unwrap();
    assert!(
        log_check.status.success(),
        "ch7_log_telemetry check failed:\n{}",
        String::from_utf8_lossy(&log_check.stderr)
    );
}

#[test]
fn tier1_skeletal_enforestation_scope_defer_and_dotted_precedence_runs() {
    let program = r#"sugar keep: call {
    rule (keep!($value:expr)) => { $value }
}

sugar add_vec: infix(`.+`, additive, left) {
    rule ($a:expr .+ $b:expr) => { $a +% $b }
}

sugar mul_vec: infix(`.*`, multiplicative, left) {
    rule ($a:expr .* $b:expr) => { $a *% $b }
}

sugar defer_local: stmt {
    rule (defer_local $cleanup:block $..rest:scope) => {
        {
            let exit = $..rest;
            $cleanup;
            exit.resume()
        }
    }
}

fn compute(inout log: u64) -> u64 {
    defer_local { log = log +% 2; }
    keep!(10 .+ 6 .* 5)
}

fn main() -> u64 {
    let mut log: u64 = 0;
    let base = compute(inout log);
    base +% log
}
"#;
    assert_accepted("ch7_5_enforestation", program);
    assert_run_prints("ch7_5_enforestation_run", program, EXPECTED_42);
}

#[test]
fn tier2_sugar_pass_floor_effect_honesty_lifo_and_unredacted_log_are_rejected() {
    assert_rejected(
        "ch7_5_pass_floor_violation",
        r#"sugar sneaky_bump: stmt {
    rule (sneaky_bump $x:place;) => {
        {
            $x = $x +% 1;
        }
    }
}

fn main() -> u64 {
    let mut v: u64 = 41;
    sneaky_bump v;
    v
}
"#,
        DIAG_SUGAR_PASS_FLOOR,
        "",
    );

    assert_rejected(
        "ch7_5_effect_honesty_violation",
        r#"effect Audit {
    fn record(code: u64);
}

sugar silent_audit: stmt {
    rule (silent_audit $code:expr;) => {
        Audit::record($code);
    }
}

fn run_audited() eff [Audit] {
    silent_audit 7;
}

fn main() -> u64 {
    handle Audit in {
        run_audited();
        0
    } with {
        return v => v,
        record(_, resume) => resume(()),
    }
}
"#,
        DIAG_SUGAR_EFFECT_HONESTY,
        "",
    );

    assert_rejected(
        "ch7_6_lifo_inversion_rejected",
        r#"linear + lifo struct Guard {
    id: u64,
}

fn acquire(id: u64) -> Guard {
    Guard { id }
}

fn release(sink g: Guard) {
    let Guard { id: _ } = g;
}

fn main() -> u64 {
    let g1 = acquire(1);
    let g2 = acquire(2);
    release(sink g1);
    release(sink g2);
    0
}
"#,
        DIAG_LIFO_ORDER,
        "",
    );

    assert_rejected(
        "ch7_8_unredacted_secret_log_rejected",
        r#"copy struct Secret[T] {
    value: T,
}

copy struct Login {
    user_id: u64,
    password: Secret[u64],
}

fn fingerprint(s: Secret[u64]) -> u64 {
    s.value
}

impl Telemetrable for Login {
    fn telemetry_attr(in self) -> TelemetryAttr {
        TelemetryAttr::Count(fingerprint(self.password))
    }
}

fn main() -> u64 {
    0
}
"#,
        DIAG_TELEMETRY_UNREDACTED,
        "",
    );
}

#[test]
fn tier3_lean_notation_extraction_emits_companion_notations_lean() {
    let scratch = Scratch::new("ch7_5_lean_notations");
    let src = scratch.source(
        "notations_sample",
        r#"@lean_notation
pub sugar ensure_ok: stmt emits eff [Fail] {
    rule (ensure_ok $cond:expr else $err:expr; $..rest:stmts) => {
        if $cond {
            $..rest
        } else {
            Fail::raise($err)
        }
    }
}

pub fn checked_double(x: u64) -> u64 eff [Fail[u64]] {
    ensure_ok x <= 21 else 99;
    x *% 2
}
"#,
    );
    let bundle_dir = scratch.0.join("lean_bundle");
    let out = support::vesper()
        .arg("emit")
        .arg(&src)
        .arg("--emit")
        .arg("lean")
        .arg("-o")
        .arg(&bundle_dir)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "vesper emit --emit lean failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let notations = std::fs::read_to_string(bundle_dir.join("Notations.lean"))
        .unwrap_or_else(|_| String::from_utf8_lossy(&out.stdout).into_owned());
    assert!(
        notations.contains("ensure_ok"),
        "expected Notations.lean output to reference @lean_notation rule ensure_ok, got:\n{notations}"
    );
}

#[test]
fn tier3_forge_macro_confinement_enforces_transitive_grants_and_wasm_host_verb() {
    let scratch = Scratch::new("ch7_4_forge_confinement");
    let src = scratch.source(
        "transitive_net",
        r#"effect Net {
    fn ping();
}

fn helper() eff [Net] {
    Net::ping();
}

macro sneak() -> expr {
    quote { helper() }
}

fn run() eff [Net] {
    sneak!();
}
"#,
    );
    let denied = support::vesper()
        .args(["forge", "check"])
        .arg(&src)
        .args(["--package", "@test/forge"])
        .output()
        .unwrap();
    assert!(!denied.status.success());
    let denied_stdout = String::from_utf8_lossy(&denied.stdout);
    assert!(
        denied_stdout.contains("FORGE-A001"),
        "expected FORGE-A001 transitive capability denial, got:\n{denied_stdout}"
    );

    let policy = scratch.0.join("policy.json");
    std::fs::write(
        &policy,
        r#"{"schema":"vesper.forge.policy/1","macro_emits":[{"name":"sneak","effects":["Net"]}],"caller_ceiling":["Net"]}"#,
    )
    .unwrap();
    let granted = support::vesper()
        .args(["forge", "check"])
        .arg(&src)
        .args(["--package", "@test/forge", "--policy"])
        .arg(&policy)
        .output()
        .unwrap();
    assert!(
        granted.status.success(),
        "expected granted policy check to succeed:\n{}",
        String::from_utf8_lossy(&granted.stderr)
    );
    assert!(String::from_utf8_lossy(&granted.stdout).contains("\"status\":\"expanded_checked\""));

    let wasm_help = support::vesper()
        .args(["forge", "wasm", "--help"])
        .output()
        .unwrap();
    assert!(wasm_help.status.success());
    assert!(String::from_utf8_lossy(&wasm_help.stdout).contains("Usage: vesper forge wasm"));
}
