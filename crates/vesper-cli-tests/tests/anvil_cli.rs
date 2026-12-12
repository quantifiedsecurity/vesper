mod support;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

struct TempDir(PathBuf);
impl TempDir {
    fn new(files: &[(&str, &str)]) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-anvil-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let dir = fs::canonicalize(dir).unwrap();
        for (rel, content) in files {
            let path = dir.join(rel);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, content).unwrap();
        }
        Self(dir)
    }
    fn path(&self, rel: &str) -> PathBuf {
        self.0.join(rel)
    }
}
impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn vesper(cwd: &Path, args: &[&str]) -> Output {
    support::vesper()
        .current_dir(cwd)
        .args(args)
        .output()
        .unwrap()
}

fn parse_json(out: &Output) -> Value {
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e})\nstdout: {}\nstderr: {}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

const ANVIL_SUITE: &str = r#"
linear struct WriteTxn { id: i64 }

fn commit_txn(sink tx: WriteTxn) -> i64 {
    let WriteTxn { id } = tx;
    id
}

fn clamp_zero(x: i64) -> i64 {
    if x < 0 { 0 } else { x }
}

test {
    @test
    fn anvil_unit_jit() -> bool {
        clamp_zero(-5) == 0 && clamp_zero(9) == 9
    }

    @test(cases = 32)
    @test_case(0, 0)
    @test_case(a = 7, b = -3)
    fn anvil_property_comm(a: i64, b: i64) -> bool {
        (a == b) == (b == a) && ((a < b) == (b > a))
    }

    @test(sim_schedules = 4, fault_profile = TornWalSector)
    fn anvil_simpulse_dpor() -> bool {
        clamp_zero(42) == 42
    }

    @test(expect_error = E0302, primary = "tx", related = "linear binding introduced here")
    fn anvil_negative_linear_leak() -> i64 {
        let tx = WriteTxn { id: 1 };
        0
    }
}
"#;

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn anvil_unifies_unit_property_simpulse_and_expect_error_via_cli() {
    let temp = TempDir::new(&[("anvil.ves", ANVIL_SUITE)]);
    let file = temp.path("anvil.ves");
    let check = vesper(&temp.0, &["check", file.to_str().unwrap()]);
    assert!(
        check.status.success(),
        "{}",
        String::from_utf8_lossy(&check.stderr)
    );
    let out = vesper(
        &temp.0,
        &["test", file.to_str().unwrap(), "--no-cache", "--json"],
    );
    assert!(
        out.status.success(),
        "stdout: {}\nstderr: {}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    let report = parse_json(&out);
    assert_eq!(report["passed"], true);
    assert_eq!(report["total"], 4);
    assert_eq!(report["failed"], 0);

    let tests = report["files"][0]["tests"].as_array().unwrap();
    assert_eq!(tests[0]["name"], "anvil_unit_jit");
    assert_eq!(tests[0]["engine"], "jit");
    assert_eq!(tests[0]["anvil_mode"], "Unit");

    assert_eq!(tests[1]["name"], "anvil_property_comm");
    assert_eq!(tests[1]["engine"], "crucible");
    assert_eq!(tests[1]["anvil_mode"], "Property");

    assert_eq!(tests[2]["name"], "anvil_simpulse_dpor");
    assert_eq!(tests[2]["engine"], "sim_pulse");
    assert_eq!(tests[2]["anvil_mode"], "SimPulse");

    assert_eq!(tests[3]["name"], "anvil_negative_linear_leak");
    assert_eq!(tests[3]["engine"], "checker");
    assert_eq!(tests[3]["anvil_mode"], "ExpectError");
    assert_eq!(tests[3]["passed"], true);
}

fn property_result(temp: &TempDir) -> Value {
    let output = support::vesper()
        .env("HOME", &temp.0)
        .current_dir(&temp.0)
        .args(["test", ".", "--json"])
        .output()
        .unwrap();
    let report = parse_json(&output);
    report["files"][0]["tests"][0].clone()
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn property_cache_follows_the_selected_model() {
    let manifest =
        "[package]\nname = \"@test/model-cache\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";
    let source = r#"
copy struct Pair { n: i64 }
trait Check { fn valid(in self) -> bool; }
impl Check for Pair { fn valid(in self) -> bool { false } }
model Strict: Check for Pair { fn valid(in self) -> bool { predicate(self.n) } }
fn predicate(n: i64) -> bool { n == n }
fn unrelated() -> bool { true }
fn helper(n: i64) -> bool {
    let p = Pair { n: n };
    use model Strict;
    p.valid()
}
test { @test(cases = 4) fn prop_model(n: i64) -> bool { helper(n) } }
"#;
    let temp = TempDir::new(&[("Loom.toml", manifest), ("src/lib.ves", source)]);
    let run = || property_result(&temp);
    assert_eq!(run()["engine"], "crucible");
    let unrelated = source
        .replace("unrelated() -> bool { true", "unrelated() -> bool { false")
        .replace(
            "valid(in self) -> bool { false",
            "valid(in self) -> bool { 1 == 2",
        );
    fs::write(temp.path("src/lib.ves"), &unrelated).unwrap();
    assert_eq!(run()["engine"], "cache");
    for (from, to) in [
        ("n == n", "n != n"),
        ("predicate(self.n)", "false"),
        ("use model Strict;", ""),
    ] {
        fs::write(temp.path("src/lib.ves"), unrelated.replace(from, to)).unwrap();
        let changed = run();
        assert_eq!(changed["engine"], "crucible", "{from}");
        assert_eq!(changed["passed"], false, "{from}: {changed}");
    }
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn property_cache_tracks_reachable_functions_in_packages() {
    let manifest = "[package]\nname = \"@test/cache\"\nversion = \"0.1.0\"\nedition = \"2026\"\n";
    let source = r#"
type Count = i64;
copy struct Entry { n: Count }
copy struct Enabled {}
copy struct Unused {}
impl Enabled { fn value(in self) -> bool { true } }
impl Unused { fn value(in self) -> bool { true } }
linear effect Ask { fn ask() -> i64; }
fn unused() -> bool { true }
fn helper() -> bool { let e = Enabled {}; e.value() }
test {
    @test(cases = 4)
    fn prop_cache(x: i64) -> bool { helper() }
}
"#;
    let temp = TempDir::new(&[("Loom.toml", manifest), ("src/lib.ves", source)]);
    let run = || property_result(&temp);
    assert_eq!(run()["engine"], "crucible");
    let edited = source
        .replace("unused() -> bool { true", "unused() -> bool { false")
        .replace(
            "impl Unused { fn value(in self) -> bool { true",
            "impl Unused { fn value(in self) -> bool { false",
        );
    fs::write(temp.path("src/lib.ves"), &edited).unwrap();
    assert_eq!(run()["engine"], "cache");
    // Source offsets move, while the declarations keep their meaning.
    let edited = format!("\n{edited}");
    fs::write(temp.path("src/lib.ves"), &edited).unwrap();
    assert_eq!(run()["engine"], "cache");
    for (from, to) in [
        ("n: Count", "m: Count"),
        ("type Count = i64", "type Count = u64"),
        ("ask() -> i64", "ask() -> u64"),
    ] {
        fs::write(temp.path("src/lib.ves"), edited.replace(from, to)).unwrap();
        assert_eq!(run()["engine"], "crucible", "{from}");
        assert_eq!(run()["engine"], "cache", "{from}");
    }
    fs::write(
        temp.path("src/lib.ves"),
        edited.replace(
            "impl Enabled { fn value(in self) -> bool { true",
            "impl Enabled { fn value(in self) -> bool { false",
        ),
    )
    .unwrap();
    let changed = run();
    assert_eq!(changed["engine"], "crucible");
    assert_eq!(changed["passed"], false);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn standalone_negative_cache_tracks_type_declarations() {
    let temp = TempDir::new(&[("suite.ves", ANVIL_SUITE)]);
    let run = || {
        let output = support::vesper()
            .env("HOME", &temp.0)
            .current_dir(&temp.0)
            .args([
                "test",
                "suite.ves",
                "--filter",
                "anvil_negative_linear_leak",
                "--json",
            ])
            .output()
            .unwrap();
        parse_json(&output)["files"][0]["tests"][0].clone()
    };
    assert_eq!(run()["passed"], true);
    assert_eq!(run()["engine"], "cache");
    fs::write(
        temp.path("suite.ves"),
        ANVIL_SUITE.replace("linear struct", "copy struct"),
    )
    .unwrap();
    let changed = run();
    assert_eq!(changed["engine"], "checker");
    assert_eq!(changed["passed"], false);
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn anvil_property_failure_emits_shrunk_pin_and_vchrono_capsule() {
    let src = r#"
@test(cases = 64)
fn prop_must_be_small(x: i64) -> bool {
    x < 10
}
"#;
    let temp = TempDir::new(&[("fail_prop.ves", src)]);
    let file = temp.path("fail_prop.ves");
    let out = vesper(
        &temp.0,
        &["test", file.to_str().unwrap(), "--no-cache", "--json"],
    );
    assert!(!out.status.success());
    let report = parse_json(&out);
    assert_eq!(report["passed"], false);
    let test = &report["files"][0]["tests"][0];
    assert_eq!(test["name"], "prop_must_be_small");
    assert_eq!(test["engine"], "crucible");
    assert_eq!(test["test_case_pin"], "@test_case(10)");
    let capsule = test["vchrono_capsule"]
        .as_str()
        .expect("vchrono capsule path");
    assert!(
        temp.0.join(capsule).exists(),
        "expected capsule file at {}",
        temp.0.join(capsule).display()
    );
}

#[test]
// Refused until the Rust-free engine lands (#1996); remove this mark then.
#[should_panic(expected = "`vesper test` is not available in the Rust-free vesper yet")]
fn anvil_mutation_gate_replays_property_tests() {
    // A property-only suite: before property replay, every well-typed
    // mutant of `max_of` survived because no test ran against it.
    let src = r#"
fn max_of(a: i64, b: i64) -> i64 {
    if a > b { a } else { b }
}

@test(cases = 64)
fn prop_max_is_upper_bound(a: i64, b: i64) -> bool {
    let m = max_of(a, b);
    m >= a && m >= b && (m == a || m == b)
}
"#;
    let temp = TempDir::new(&[("prop_only.ves", src)]);
    let out = vesper(
        &temp.0,
        &["test", "prop_only.ves", "--mutate", "--no-cache", "--json"],
    );
    let report = parse_json(&out);
    assert_eq!(report["mode"], "mutate", "report: {report}");
    let killed = report["killed"].as_u64().unwrap();
    assert!(killed >= 1, "no mutant was killed: {report}");
    let mutants = report["mutants"].as_array().expect("mutant reports");
    assert!(
        mutants
            .iter()
            .any(|m| m["killed_by"] == "prop_max_is_upper_bound"),
        "no mutant was killed by the property test: {report}"
    );
}
