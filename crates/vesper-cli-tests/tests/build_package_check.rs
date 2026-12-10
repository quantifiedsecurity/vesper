//! `vesper build` of a package runs the whole-program check first, as the
//! Rust CLI does and as `build` of a single file does: a program `check`
//! rejects is refused with its diagnostics, not by the native planner (#7112).
mod support;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

const MANIFEST: &str = "[package]
name = \"@vesper-test/build-package-check\"
version = \"0.1.0\"
edition = \"2026\"
capability_ceiling = [\"Fail\", \"Alloc\"]
";

/// The code of the diagnostic an unhandled `Fail` raises.
const UNHANDLED_EFFECT: &str = "E0401";

/// `main` reads a slice element, which raises `Fail[RuntimeError]` on a bad
/// index, with no handler and no effect row.
const UNHANDLED_SLICE_READ: &str = "pub fn main() -> u64 {
    let want = \"windows\".as_bytes();
    let i: u64 = 3;
    if want[i] != 100 {
        return 1;
    }
    0
}
";

/// The same read under a handler, which builds and exits with its value.
const HANDLED_SLICE_READ: &str = "fn read(i: u64) -> u8 eff [Fail[RuntimeError]] {
    let want = \"windows\".as_bytes();
    want[i]
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in {
        if read(3) == 100 { 7 } else { 1 }
    } with {
        return v => v,
        raise(e, k) => 2,
    }
}
";

/// A scratch package holding `source` as its `main`, removed on drop.
struct Package {
    dir: PathBuf,
}

impl Package {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-build-package-check-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(dir.join("src")).unwrap();
        fs::write(dir.join("Loom.toml"), MANIFEST).unwrap();
        fs::write(dir.join("src/main.ves"), source).unwrap();
        Self { dir }
    }

    fn executable(&self) -> PathBuf {
        self.dir.join("out")
    }

    fn build(&self) -> std::process::Output {
        support::vesper()
            .arg("build")
            .arg(&self.dir)
            .arg("-o")
            .arg(self.executable())
            .output()
            .unwrap()
    }
}

impl Drop for Package {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

fn text(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

#[test]
fn a_package_the_check_rejects_is_refused_with_its_diagnostic() {
    let package = Package::new(UNHANDLED_SLICE_READ);
    let output = package.build();
    let stderr = text(&output.stderr);
    assert!(!output.status.success(), "built: {}", text(&output.stdout));
    assert!(stderr.contains(UNHANDLED_EFFECT), "{stderr}");
    assert!(
        !stderr.contains("its arm refused it"),
        "the native planner saw it: {stderr}"
    );
    assert!(!Path::new(&package.executable()).exists());
}

#[test]
fn a_handled_slice_read_builds_and_runs() {
    let package = Package::new(HANDLED_SLICE_READ);
    let output = package.build();
    assert!(
        output.status.success(),
        "{}{}",
        text(&output.stdout),
        text(&output.stderr)
    );
    let status = std::process::Command::new(package.executable())
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(7));
}
