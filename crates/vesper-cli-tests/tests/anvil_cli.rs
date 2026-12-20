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

fn property_result(temp: &TempDir) -> Value {
    let output = support::vesper()
        .env("HOME", &temp.0)
        .env("USERPROFILE", &temp.0)
        .current_dir(&temp.0)
        .args(["test", ".", "--json"])
        .output()
        .unwrap();
    let report = parse_json(&output);
    report["files"][0]["tests"][0].clone()
}

#[test]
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
fn standalone_negative_cache_tracks_type_declarations() {
    let temp = TempDir::new(&[("suite.ves", ANVIL_SUITE)]);
    let run_raw = || {
        support::vesper()
            .env("HOME", &temp.0)
            .env("USERPROFILE", &temp.0)
            .current_dir(&temp.0)
            .args([
                "test",
                "suite.ves",
                "--filter",
                "anvil_negative_linear_leak",
                "--json",
            ])
            .output()
            .unwrap()
    };
    let run = || parse_json(&run_raw())["files"][0]["tests"][0].clone();
    assert_eq!(run()["passed"], true);
    assert_eq!(run()["engine"], "cache");
    fs::write(
        temp.path("suite.ves"),
        ANVIL_SUITE.replace("linear struct", "copy struct"),
    )
    .unwrap();
    // The `copy` declaration no longer leaks, so the expectation is unmet: the
    // old verdict is not served from the cache.
    let changed = run_raw();
    assert!(!changed.status.success());
    assert!(!String::from_utf8_lossy(&changed.stdout).contains("\"engine\":\"cache\""));
}

/// A failing property that always fails above a bound.
const SMALL_PROPERTY: &str = r#"
@test(cases = 64)
fn prop_must_be_small(x: i64) -> bool {
    x < 10
}
"#;

#[test]
#[ignore = "the Vesper test engine does not seal a vchrono capsule yet (#8555)"]
fn anvil_property_failure_seals_a_vchrono_capsule() {
    let temp = TempDir::new(&[("fail_prop.ves", SMALL_PROPERTY)]);
    let file = temp.path("fail_prop.ves");
    let out = vesper(
        &temp.0,
        &["test", file.to_str().unwrap(), "--no-cache", "--json"],
    );
    assert!(!out.status.success());
    let report = parse_json(&out);
    let test = &report["files"][0]["tests"][0];
    let capsule = test["vchrono_capsule"]
        .as_str()
        .expect("vchrono capsule path");
    assert!(
        temp.0.join(capsule).exists(),
        "expected capsule file at {}",
        temp.0.join(capsule).display()
    );
}
