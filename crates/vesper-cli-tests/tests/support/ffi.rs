//! Helpers for the FFI packages under `tests/ffi/` (#6801, S6): a scratch
//! directory, a C library built with `cc`, and the `vesper` commands that
//! check, test and build a package over it.
//!
//! A test file includes this with `#[path = "support/ffi.rs"] mod ffi;`
//! (it is not declared in `support/mod.rs`, which other crates include by
//! path).
#![allow(dead_code)]

use super::support;
use std::{
    fs,
    path::{Path, PathBuf},
    process::{Command, Output},
    sync::atomic::{AtomicU64, Ordering},
};

/// Makes every scratch directory of the process distinct.
static NEXT: AtomicU64 = AtomicU64::new(0);

/// The C compiler flags every fixture library is built with.
const C_FLAGS: [&str; 4] = ["-std=c11", "-D_DEFAULT_SOURCE", "-Wall", "-Werror"];

/// A scratch directory, removed on drop.
pub struct Temp(pub PathBuf);

impl Temp {
    pub fn new(tag: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-ffi-{tag}-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    pub fn write(&self, path: &str, text: &str) {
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

/// A package under `tests/ffi/`.
pub fn package(name: &str) -> PathBuf {
    support::repo_root().join("tests/ffi").join(name)
}

/// The text of `command`'s standard output and error.
pub fn text(out: &Output) -> String {
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

/// Runs a native tool, which must succeed.
pub fn tool(command: &mut Command) -> Output {
    let out = command.output().expect("run native tool");
    assert!(out.status.success(), "{command:?}\n{}", text(&out));
    out
}

/// Whether `cc` and `ar` are on `PATH`.
pub fn have_c_tools() -> bool {
    ["cc", "ar"]
        .iter()
        .all(|t| Command::new(t).arg("--version").output().is_ok())
}

/// `lib<name>.so` in `dir`, built from the C file `source`.
pub fn shared_library(dir: &Path, source: &Path, name: &str) {
    tool(
        Command::new("cc")
            .args(C_FLAGS)
            .args(["-O2", "-shared", "-fPIC"])
            .arg(source)
            .arg("-o")
            .arg(dir.join(format!("lib{name}.so"))),
    );
}

/// `lib<name>.a` in `dir`, built from the C files `sources`.
pub fn static_archive(dir: &Path, sources: &[&Path], name: &str) {
    let mut objects = vec![];
    for (i, source) in sources.iter().enumerate() {
        let object = dir.join(format!("{name}{i}.o"));
        tool(
            Command::new("cc")
                .args(C_FLAGS)
                .args(["-O2", "-c"])
                .arg(source)
                .arg("-o")
                .arg(&object),
        );
        objects.push(object);
    }
    tool(
        Command::new("ar")
            .arg("crs")
            .arg(dir.join(format!("lib{name}.a")))
            .args(&objects),
    );
}

/// `vesper test <package> --link-search <dir> <extra>`.
pub fn package_tests(package: &Path, link_dir: &Path, extra: &[&str]) -> (bool, String) {
    let out = support::vesper()
        .arg("test")
        .arg(package)
        .arg("--link-search")
        .arg(link_dir)
        .args(extra)
        .output()
        .unwrap();
    (out.status.success(), text(&out))
}

/// `vesper build <package> -o <exe> --link-search <dir>`; the executable's
/// exit status.
pub fn build_and_run(package: &Path, exe: &Path, link_dir: &Path) -> Option<i32> {
    tool(
        support::vesper()
            .arg("build")
            .arg(package)
            .arg("-o")
            .arg(exe)
            .arg("--link-search")
            .arg(link_dir),
    );
    Command::new(exe).status().unwrap().code()
}

/// What `vesper check --json` said about a package.
pub struct Outcome {
    pub ok: bool,
    pub codes: Vec<String>,
    /// Each diagnostic as `CODE message`.
    pub messages: Vec<String>,
    /// Standard output and error together: some refusals are plain text.
    pub text: String,
}

impl Outcome {
    pub fn has_code(&self, code: &str) -> bool {
        self.codes.iter().any(|c| c == code)
    }
}

/// A scratch copy of `package` (its `Loom.toml` and `sys/` files) in which
/// each `(path, text)` of `overrides` is written over, or added to, the copy.
pub fn copy_package(package: &Path, overrides: &[(&str, &str)]) -> Temp {
    let t = Temp::new("copy");
    t.write(
        "Loom.toml",
        &fs::read_to_string(package.join("Loom.toml")).unwrap(),
    );
    for entry in fs::read_dir(package.join("sys")).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        t.write(&format!("sys/{name}"), &fs::read_to_string(&path).unwrap());
    }
    for (path, text) in overrides {
        t.write(path, text);
    }
    t
}

/// `vesper check --json` on a copy of `package` (see `copy_package`).
pub fn check_copy(package: &Path, overrides: &[(&str, &str)]) -> Outcome {
    let t = copy_package(package, overrides);
    check_dir(&t.0)
}

/// `vesper check --json` on the package at `dir`.
pub fn check_dir(dir: &Path) -> Outcome {
    let out = support::vesper()
        .arg("check")
        .arg(dir)
        .arg("--json")
        .output()
        .unwrap();
    let diagnostics: serde_json::Value =
        serde_json::from_slice(&out.stdout).unwrap_or(serde_json::Value::Null);
    Outcome {
        ok: out.status.success(),
        codes: diagnostics
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|d| d["code"].as_str().map(str::to_string))
            .collect(),
        messages: diagnostics
            .as_array()
            .into_iter()
            .flatten()
            .map(|d| {
                format!(
                    "{} {}",
                    d["code"].as_str().unwrap_or(""),
                    d["message"].as_str().unwrap_or("")
                )
            })
            .collect(),
        text: text(&out),
    }
}
