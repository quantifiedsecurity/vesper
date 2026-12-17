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

    #[cfg(unix)]
    fn build_package(&self) -> std::process::Output {
        let package = self.0.join("package");
        let output = self.0.join("output");
        fs::create_dir_all(package.join("src")).unwrap();
        fs::create_dir(&output).unwrap();
        fs::copy(self.source(), package.join("src/main.ves")).unwrap();
        fs::write(
            package.join("Loom.toml"),
            r#"[package]
name = "@vesper-test/region-sequence"
version = "0.1.0"
edition = "2026"
"#,
        )
        .unwrap();
        support::vesper()
            .arg("build")
            .arg(package)
            .arg("-o")
            .arg(output.join("main"))
            .output()
            .unwrap()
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

/// A tuple binding preserves the post-checkpoint origin.
#[test]
fn reject_stale_tuple() {
    rejects(
        r#"fn main() -> i64 {
    region r(256) {
        let m = r.checkpoint();
        let (b, _) = (r.box(2), 0);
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

#[test]
fn region_sequence_growth_fault_has_the_same_native_status() {
    faults(
        r#"fn main() -> u64 {
    region r(cap = 3) {
        let mut items = r.seq[u32]();
        items.push(42u32);
        r.used()
    }
}"#,
        "region bound exhausted",
    );
}

#[cfg(unix)]
#[test]
fn region_sequence_displaced_growth_preserves_prefix_and_cursor() {
    let temp = Temp::new(
        r#"fn main() -> u64 {
    region r(cap = 16) {
        let mut a = r.seq[u32]();
        a.push(42u32);
        let mut b = r.seq[u8]();
        b.push(1u8);
        a.push(7u32);
        if a.try_reserve_exact(1) {
            0u64
        } else if a.try_get(0).unwrap_or(0u32) == 42u32 {
            r.used()
        } else {
            0u64
        }
    }
}"#,
    );
    let evaluated = support::vesper()
        .arg("run")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(evaluated.status.success(), "{evaluated:?}");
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
    let native = Command::new(&exe).output().unwrap();
    let expected_bytes = 16;
    assert_eq!(
        String::from_utf8_lossy(&evaluated.stdout).trim(),
        expected_bytes.to_string()
    );
    assert_eq!(native.status.code(), Some(expected_bytes), "{native:?}");
}

#[cfg(unix)]
#[test]
fn region_sequence_package_uses_the_native_entry() {
    let temp = Temp::new(
        r#"fn main() -> u64 {
    region r(cap = 16) {
        let mut a = r.seq[u32]();
        a.push(42u32);
        r.used()
    }
}"#,
    );
    let built = temp.build_package();
    assert!(built.status.success(), "{built:?}");
    let native = Command::new(temp.0.join("output/main")).output().unwrap();
    let one_u32 = 4;
    assert_eq!(native.status.code(), Some(one_u32), "{native:?}");
}

#[cfg(unix)]
#[test]
fn region_sequence_package_rejects_an_entry_with_parameters() {
    let temp = Temp::new(
        r#"fn main(x: u32) -> u64 {
    region r(cap = 16) {
        let mut a = r.seq[u32]();
        a.push(x);
        r.used()
    }
}"#,
    );
    let built = temp.build_package();
    assert!(!built.status.success(), "{built:?}");
    let stderr = String::from_utf8_lossy(&built.stderr);
    assert!(stderr.contains("main must take no arguments"), "{stderr}");
    assert!(!temp.0.join("output/main").exists());
}

/// The same rejection must survive specialization.
#[test]
fn reject_stale_tuple_argument() {
    rejects(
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
        "E0796",
        "",
        "",
    );
}
