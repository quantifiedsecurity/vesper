//! A Windows executable with `.vsys` imports links only on a Windows host (or
//! with an `lld-link` and the MSVC libraries); elsewhere the build gets as far
//! as the linker. The outcome depends on the host's linker and libraries, so
//! no replay records it.
mod support;
use std::{fs, path::PathBuf, process::Command};

const LIBC_VSYS: &str =
    "sys library LibC (target = \"@TARGET@\", abi = \"@ABI@\", link = \"dynamic\", name = \"c\", \
     artifact = \"blake3:0000000000000000000000000000000000000000000000000000000000000000\") {
    fn strlen(nocapture in s: CStr) -> ForeignVal[u64];
    fn abs(x: i32) -> ForeignVal[i32];
}
";

const LIBC_MAIN: &str = "pub fn main() -> u64 eff [Ffi[LibC]] {
    // A `CStr` argument may hold a NUL, so the result is a `Result`.
    let n = match LibC::strlen(in \"vesper\".as_bytes()) {
        Result::Ok(n) => n,
        Result::Err(_) => 100,
    };
    let a = LibC::abs(-30);
    wrapping_add(n, wrapping_u64(a))
}
";

const LIBC_MANIFEST: &str = "[package]\nname = \"@t/app\"\nversion = \"0.1.0\"\nedition = \"2026\"\ncapability_ceiling = [\"Fail\", \"Ffi[LibC]\"]\nvsys = [\"sys/libc.vsys\"]\n";

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn a_windows_executable_links_its_vsys_imports() {
    let t = Temp(std::env::temp_dir().join(format!("vesper-windows-link-{}", std::process::id())));
    let _ = fs::remove_dir_all(&t.0);
    let app = t.0.join("app");
    fs::create_dir_all(app.join("src")).unwrap();
    fs::create_dir_all(app.join("sys")).unwrap();
    fs::write(app.join("Loom.toml"), LIBC_MANIFEST).unwrap();
    fs::write(app.join("sys/libc.vsys"), LIBC_VSYS).unwrap();
    fs::write(app.join("src/main.ves"), LIBC_MAIN).unwrap();
    let exe = t.0.join("libc.exe");
    let out = support::vesper()
        .arg("build")
        .arg(&app)
        .args(["--target", "x86_64-pc-windows-msvc", "-o"])
        .arg(&exe)
        .output()
        .unwrap();
    let err = String::from_utf8_lossy(&out.stderr);
    assert!(!err.contains("not supported yet"), "{err}");
    if cfg!(all(windows, target_arch = "x86_64")) {
        assert!(out.status.success(), "{err}");
        let status = Command::new(&exe).status().unwrap();
        assert_eq!(status.code(), Some(36));
    }
}
