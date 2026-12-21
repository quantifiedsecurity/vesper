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
