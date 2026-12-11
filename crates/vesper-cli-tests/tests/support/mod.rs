//! Finds the compiler under test and the repository it runs in (#2743).
//!
//! The compiler is, in order:
//! 1. `$VESPER`, a path or a bare name looked up on `PATH`;
//! 2. under Bazel, `vesper` on `PATH`, which the test launcher points at
//!    `//:vesper_shipped`, the Stage 2-built Rust-free compiler.
//!
//! Every command starts in the repository root, where the root package's
//! CLI tests ran, so relative paths such as `examples/fibonacci.ves` keep
//! working. A test that needs another directory sets its own.
#![allow(dead_code)]

use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::Command,
};

/// The variable that names the compiler under test.
const COMPILER_VARIABLE: &str = "VESPER";

/// The name the shipped compiler has on `PATH` under Bazel.
const SHIPPED_NAME: &str = "vesper";

/// Set by Bazel for every test it runs.
const BAZEL_TEST_VARIABLE: &str = "TEST_SRCDIR";

/// The repository root: this crate lives at `crates/vesper-cli-tests`.
pub fn repo_root() -> PathBuf {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    let root = manifest.join("../..");
    root.canonicalize()
        .unwrap_or_else(|e| panic!("repository root {}: {e}", root.display()))
}

/// The compiler under test, as an absolute path.
pub fn vesper_path() -> PathBuf {
    if let Some(named) = env::var_os(COMPILER_VARIABLE).filter(|v| !v.is_empty()) {
        return resolve(&named).unwrap_or_else(|| {
            panic!(
                "${COMPILER_VARIABLE}={} is not an executable",
                Path::new(&named).display()
            )
        });
    }
    if env::var_os(BAZEL_TEST_VARIABLE).is_some()
        && let Some(path) = resolve(&OsString::from(SHIPPED_NAME))
    {
        return path;
    }
    panic!("no compiler to test: set ${COMPILER_VARIABLE}, or build `//:vesper_shipped` with Bazel")
}

/// A command for the compiler under test, started in the repository root.
pub fn vesper() -> Command {
    command(&vesper_path())
}

/// A command for a compiler at `path`, started in the repository root.
pub fn command(path: &Path) -> Command {
    let mut command = Command::new(path);
    command.current_dir(repo_root());
    command.env("VESPER_BUILD_UI", "simple");
    command
}

/// A path as given, or a bare name looked up on `PATH`, made absolute but
/// not resolved.
fn resolve(name: &OsString) -> Option<PathBuf> {
    let given = Path::new(name);
    let found = if given.components().count() > 1 || given.is_absolute() {
        with_suffix(given)
    } else {
        env::split_paths(&env::var_os("PATH")?).find_map(|dir| with_suffix(&dir.join(given)))
    }?;
    std::path::absolute(found).ok()
}

/// The file itself, or with the platform's executable suffix.
fn with_suffix(path: &Path) -> Option<PathBuf> {
    if path.is_file() {
        return Some(path.to_path_buf());
    }
    let suffixed = PathBuf::from(format!("{}{}", path.display(), env::consts::EXE_SUFFIX));
    suffixed.is_file().then_some(suffixed)
}
