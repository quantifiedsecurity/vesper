//! Cases converted from tests/regions_backends.rs that the Vesper test suite (tests/vesper) cannot hold.
//! Programs and expectations are the Rust test's; they run through the `vesper` binary.

mod support;
use std::{
    fs,
    path::PathBuf,
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-regions-backends-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ves"), source).unwrap();
        Self(dir)
    }

    fn source(&self) -> PathBuf {
        self.0.join("main.ves")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `vesper check` reports `code` for `source`, with `needle` in its message and
/// `help` in its help text; returns the diagnostics with that code.
fn rejects(source: &str, code: &str, needle: &str, help: &str) -> Vec<serde_json::Value> {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .arg("--json")
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted:\n{source}");
    let diagnostics: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let found: Vec<serde_json::Value> = diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == code)
        .cloned()
        .collect();
    assert!(
        found.iter().any(|d| {
            d["message"].as_str().is_some_and(|m| m.contains(needle))
                && (help.is_empty() || d["help"].as_str().is_some_and(|h| h.contains(help)))
        }),
        "expected {code} ({needle}) for:\n{source}\ngot {diagnostics}"
    );
    found
}

/// The exit status of a run-time region fault in an executable.
const FAULT_STATUS: i32 = 70;

/// `source` faults with `fault`: the evaluator reports it and, where an
/// executable links, the executable exits with `FAULT_STATUS` and says so.
fn faults(source: &str, fault: &str) {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("run")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(!out.status.success(), "the program ran:\n{source}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(fault), "evaluator: {stderr}");
    if cfg!(unix) {
        let exe = temp.0.join("main");
        let built = support::vesper()
            .arg("build")
            .arg(temp.source())
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap();
        assert!(
            built.status.success(),
            "{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let run = Command::new(&exe).output().unwrap();
        assert_eq!(run.status.code(), Some(FAULT_STATUS), "executable status");
        let stderr = String::from_utf8_lossy(&run.stderr);
        assert!(
            stderr.contains(&format!("vesper: native region fault: {fault}")),
            "executable stderr: {stderr}"
        );
    }
}

/// From `escape_attempts_keep_their_diagnostics`.
#[test]
fn reject_escape_struct() {
    rejects(
        r#"// [T-RegionScope]: a block result cannot mention its own region.
copy struct Point {
    x: i64,
    y: i64,
}

fn main() -> i64 {
    let leaked = region r {
        (1, r.box(Point { x: 1, y: 2 }))
    };
    0
}
"#,
        "E0791",
        "",
        "",
    );
}

/// From `escape_attempts_keep_their_diagnostics`.
#[test]
fn reject_escape_closure() {
    rejects(
        r#"// A closure that captures the region capability cannot leave the block.
fn main() -> i64 {
    let f = region r {
        let b = r.box(41);
        || r.get(b)
    };
    0
}
"#,
        "E0791",
        "",
        "",
    );
}

/// From `escape_attempts_keep_their_diagnostics`.
#[test]
fn reject_cross_region() {
    rejects(
        r#"// A box belongs to the region that allocated it.
copy struct Point {
    x: i64,
    y: i64,
}

fn main() -> i64 {
    region a {
        region b {
            let p = a.box(Point { x: 1, y: 2 });
            b.get(p).x
        }
    }
}
"#,
        "E0792",
        "",
        "",
    );
}

/// From `escape_attempts_keep_their_diagnostics`.
#[test]
fn reject_use_after_rewind() {
    rejects(
        r#"// A box allocated after a checkpoint is dead after the rewind.
fn main() -> i64 {
    region r {
        let m = r.checkpoint();
        let b = r.box(1);
        r.rewind(sink m);
        r.get(b)
    }
}
"#,
        "E0796",
        "",
        "",
    );
}

/// From `escape_attempts_keep_their_diagnostics`.
#[test]
fn reject_signature() {
    rejects(
        r#"// A signature can only name a region it receives.
fn leak() -> RegionBox[r, i64] {
    leak()
}

fn main() -> i64 {
    0
}
"#,
        "E0797",
        "",
        "",
    );
}

/// From `run_time_faults_agree`.
#[test]
fn fault_bound() {
    faults(
        r#"// The third payload does not fit in 40 bytes.
copy struct Wide {
    a: i64,
    b: i64,
}

fn main() -> i64 {
    region r(40) {
        let x = r.box(Wide { a: 1, b: 2 });
        let y = r.box(Wide { a: 3, b: 4 });
        let z = r.box(Wide { a: 5, b: 6 });
        r.get(x).a
    }
}
"#,
        "region bound exhausted",
    );
}

/// From `run_time_faults_agree`.
#[test]
fn fault_stale() {
    faults(
        r#"// A box bound through a tuple pattern escapes the straight-line rewind
// rule; reading it after the rewind is a run-time stale-handle fault.
fn main() -> i64 {
    region r(256) {
        let m = r.checkpoint();
        let (b, _) = (r.box(2), 0);
        r.rewind(sink m);
        r.get(b)
    }
}
"#,
        "region handle is stale",
    );
}

/// From `run_time_faults_agree`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn fault_stale_argument() {
    faults(
        r#"fn stale[r: Region]() -> i64 {
    let m = r.checkpoint();
    let (b, _) = (r.box(2), 0);
    r.rewind(sink m);
    r.get(b)
}

fn main() -> i64 {
    region a(256) {
        stale[a: Region]()
    }
}
"#,
        "region handle is stale",
    );
}
