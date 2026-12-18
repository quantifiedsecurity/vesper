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

/// Run a fixture with the composed component when supplied or the shipped CLI.
pub fn fixture_command(root: &Path) -> Command {
    const COMPOSED_CLI: &str = "VESPER_CLI_WASM";
    const WASMTIME: &str = "WASMTIME_BIN";
    const EXPLAIN_DECLINES: &str = "VESPER_DECLINE_WHY";
    let mut command = if let Some(component) = std::env::var_os(COMPOSED_CLI) {
        let mut cmd = Command::new(
            std::env::var_os(WASMTIME).expect("set WASMTIME_BIN with VESPER_CLI_WASM"),
        );
        cmd.args(["run", "--env", EXPLAIN_DECLINES, "--dir"])
            .arg(root)
            .arg(component);
        cmd
    } else {
        vesper()
    };
    command.env(EXPLAIN_DECLINES, "1");
    command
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

/// The header that gives a language server frame's body length.
const CONTENT_LENGTH_HEADER: &str = "content-length";

/// The JSON-RPC version every server message carries.
const JSONRPC_VERSION: &str = "2.0";

/// Reads one `Content-Length` framed message body from a language server's
/// output: `None` at a clean end of input, a panic on a malformed frame.
/// The server's own framing is checked by the @vesper/lsp package tests;
/// this is the reader the CLI tests use on its output.
pub fn read_frame<R: std::io::BufRead>(reader: &mut R) -> Option<Vec<u8>> {
    let mut length = None;
    let mut first = true;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).expect("frame header");
        if read == 0 {
            assert!(first, "end of input inside a frame header");
            return None;
        }
        first = false;
        let line = line
            .strip_suffix("\r\n")
            .unwrap_or_else(|| panic!("header line {line:?} does not end in CRLF"));
        if line.is_empty() {
            break;
        }
        let (name, value) = line
            .split_once(':')
            .unwrap_or_else(|| panic!("malformed header {line:?}"));
        if name.eq_ignore_ascii_case(CONTENT_LENGTH_HEADER) {
            assert!(length.is_none(), "duplicate Content-Length");
            length = Some(value.trim().parse::<usize>().expect("Content-Length"));
        }
    }
    let mut body = vec![0; length.expect("frame without Content-Length")];
    reader.read_exact(&mut body).expect("frame body");
    Some(body)
}

/// Checks that a frame body is a JSON-RPC 2.0 message object.
pub fn check_envelope(body: &[u8]) {
    let value: serde_json::Value = serde_json::from_slice(body).expect("frame body is JSON");
    assert_eq!(
        value.get("jsonrpc").and_then(|v| v.as_str()),
        Some(JSONRPC_VERSION),
        "not a JSON-RPC 2.0 object: {value}"
    );
}
