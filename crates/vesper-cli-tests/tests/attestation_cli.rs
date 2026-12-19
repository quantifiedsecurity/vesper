mod support;

use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

struct Fixture(PathBuf);
impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let path = std::env::temp_dir().join(format!(
            "vesper-attest-cli-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&path).unwrap();
        let source = support::repo_root().join("packages/vesper-loom-trust/tests/fixtures");
        for name in [
            "identity.json",
            "policy.json",
            "bundle.json",
            "artifact.bin",
        ] {
            fs::copy(source.join(name), path.join(name)).unwrap();
        }
        Self(path)
    }
    fn run(&self, extra: &[&str]) -> Output {
        support::vesper()
            .current_dir(&self.0)
            .args([
                "attest",
                "verify",
                "--expected",
                "identity.json",
                "--policy",
                "policy.json",
                "--bundle",
                "bundle.json",
                "--artifact",
                "artifact.bin",
                "--json",
            ])
            .args(extra)
            .output()
            .unwrap()
    }
    fn at150(&self) -> Output {
        self.run(&["--at", "150"])
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn report(output: &Output) -> Value {
    serde_json::from_slice(&output.stdout)
        .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&output.stderr)))
}

#[test]
#[cfg_attr(
    windows,
    ignore = "Uses a POSIX sparse file to exercise the 4 GiB metadata limit"
)]
fn oversized_artifacts_are_rejected_before_reading_the_file() {
    let f = Fixture::new();
    fs::OpenOptions::new()
        .write(true)
        .open(f.0.join("artifact.bin"))
        .unwrap()
        .set_len(4 * 1024 * 1024 * 1024 + 1)
        .unwrap();
    let output = f.at150();
    assert!(!output.status.success());
    assert_eq!(report(&output)["error"]["kind"], "artifact_too_large");
}
