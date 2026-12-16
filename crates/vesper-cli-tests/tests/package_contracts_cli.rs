//! Source contracts across the modules of a package (#8150). Lowering erases a
//! module's contracts once its own obligations are proved, which is sound only
//! because the whole-package check has already proved every call of a
//! contracted function in another module: a violation in a caller module is
//! refused with E1599 before anything is lowered, and a satisfied one builds.
mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const MANIFEST: &str = "[package]
name = \"@vesper-test/package-contracts\"
version = \"0.1.0\"
edition = \"2026\"
capability_ceiling = [\"Fail\", \"Alloc\"]
";

/// The refinement diagnostic of a call that breaks a contract.
const REFINEMENT: &str = "E1599";

/// A function whose parameter is bounded by a contract, in its own module.
const LIMITS: &str = "pub fn cap(n: { v: u64 | v <= 32 }) -> u64 { n }\n";

/// A package of `limits.ves` and a `main.ves` that calls `cap` with `argument`.
struct Package {
    dir: PathBuf,
}

impl Package {
    fn new(argument: u64) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-package-contracts-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Loom.toml"), MANIFEST).unwrap();
        fs::write(dir.join("src/limits.ves"), LIMITS).unwrap();
        fs::write(
            dir.join("src/main.ves"),
            format!("use self::limits::cap;\npub fn main() -> u64 {{ cap({argument}) }}\n"),
        )
        .unwrap();
        Self { dir }
    }

    fn build(&self) -> std::process::Output {
        support::vesper()
            .arg("build")
            .arg(&self.dir)
            .arg("-o")
            .arg(self.dir.join("out"))
            .output()
            .unwrap()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_call_in_another_module_that_breaks_a_contract_is_refused() {
    let package = Package::new(33);
    let output = package.build();
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success());
    assert!(stderr.contains(REFINEMENT), "{stderr}");
    assert!(!package.dir.join("out").exists());
}

#[test]
fn a_call_in_another_module_that_keeps_a_contract_builds_and_runs() {
    let package = Package::new(7);
    let output = package.build();
    assert!(
        output.status.success(),
        "{}{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    let status = std::process::Command::new(package.dir.join("out"))
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(7));
}
