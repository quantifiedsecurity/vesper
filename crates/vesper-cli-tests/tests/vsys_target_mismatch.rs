//! A `.vsys` library declared for one target is refused when the object is
//! built for another (#6909).
//!
//! The Rust lowering blocks a library the object's target cannot call
//! (`ffi_lowering::target_support`) and reports `TargetMismatch` where the
//! entry calls it. The Rust-free CLI once built the object with the
//! library's ABI instead, which is wrong code for the other target. The
//! refusal comes before any link, so no linker or host library is needed.
mod support;

use std::{fs, path::PathBuf};

/// A scratch directory, removed on drop.
struct Temp(PathBuf);

impl Temp {
    fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-vsys-target-mismatch-{tag}-{}",
            std::process::id()
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    fn write(&self, path: &str, text: &str) {
        let path = self.0.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// The target the descriptor is written for, and the one the build asks for.
const DECLARED_TARGET: &str = "x86_64-unknown-linux-gnu";
const DECLARED_ABI: &str = "sysv64";
const REQUESTED_TARGET: &str = "aarch64-unknown-linux-gnu";

/// `@t/app` (an executable) calls `Probe` through `@t/tick`, the package
/// that carries the descriptor.
const LIBRARY_MANIFEST: &str = "[package]\nname = \"@t/tick\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
    capability_ceiling = [\"Ffi[Probe]\"]\nvsys = [\"sys/probe.vsys\"]\n";

const LIBRARY_SOURCE: &str =
    "pub fn tick() -> u64 eff [Ffi[Probe]] {\n    Probe::probe_tick()\n}\n";

const APP_MANIFEST: &str = "[package]\nname = \"@t/app\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\
    capability_ceiling = [\"Ffi[Probe]\"]\n\n[dependencies]\n\
    \"@t/tick\" = { version = \"^0.1\", path = \"../tick\" }\n";

const APP_SOURCE: &str =
    "use @t/tick::tick;\n\npub fn main() -> u64 eff [Ffi[Probe]] {\n    tick()\n}\n";

fn descriptor() -> String {
    format!(
        "sys library Probe (target = \"{DECLARED_TARGET}\", abi = \"{DECLARED_ABI}\", \
         link = \"static\", name = \"probe\", \
         artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {{
    fn probe_tick() -> ForeignVal[u64];
}}\n"
    )
}

#[test]
fn a_library_for_another_target_is_refused() {
    let t = Temp::new("build");
    t.write("tick/Loom.toml", LIBRARY_MANIFEST);
    t.write("tick/sys/probe.vsys", &descriptor());
    t.write("tick/src/lib.ves", LIBRARY_SOURCE);
    t.write("app/Loom.toml", APP_MANIFEST);
    t.write("app/src/main.ves", APP_SOURCE);
    let out = support::vesper()
        .arg("build")
        .arg(t.0.join("app"))
        .arg("-o")
        .arg(t.0.join("out"))
        .args(["--target", REQUESTED_TARGET])
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "accepted: {err}");
    assert!(!t.0.join("out").exists(), "wrote an executable");
    let refusal = format!(
        "TargetMismatch: library 'Probe' targets {DECLARED_TARGET} but the object targets {REQUESTED_TARGET}"
    );
    assert!(err.contains(&refusal), "{err}");
}
