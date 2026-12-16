//! Where the shipped `vesper` is, for the differential tests of the Vesper
//! tool packages (`tests/vesper_tools.rs`).
//!
//! The compiler is the `vesper` that started the tool (`VESPER_COMPILER`),
//! else a `vesper` beside the tool, else one on `PATH`.
use std::{
    env,
    path::{Path, PathBuf},
};

/// The variable `vesper <tool>` sets to its own path (`COMPILER_ENV` in the
/// root package's `src/tool_commands.rs`).
pub const COMPILER_ENV: &str = "VESPER_COMPILER";

/// The `vesper` executable's file name on this host.
fn compiler_name() -> String {
    format!("vesper{}", env::consts::EXE_SUFFIX)
}

/// Where the compiler is: `VESPER_COMPILER`, beside this tool, or on `PATH`.
pub fn locate() -> Result<PathBuf, String> {
    if let Some(path) = env::var_os(COMPILER_ENV).filter(|p| !p.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let name = compiler_name();
    if let Ok(exe) = env::current_exe() {
        let mut dirs = vec![];
        if let Some(dir) = exe.parent() {
            dirs.push(dir.to_path_buf());
        }
        if let Some(dir) = exe
            .canonicalize()
            .ok()
            .and_then(|p| p.parent().map(Path::to_path_buf))
            && !dirs.contains(&dir)
        {
            dirs.push(dir);
        }
        for dir in dirs {
            // Cargo puts the tools beside `vesper`, and test executables in
            // `deps/` below it. Bazel puts the tools in
            // `<bin>/crates/vesper-tools/bin/`, and `vesper` in `<bin>/bin/`.
            for candidate in [
                dir.join(&name),
                dir.join("..").join(&name),
                dir.join("../../../bin").join(&name),
            ] {
                if candidate.is_file() {
                    return Ok(candidate);
                }
            }
        }
    }
    env::var_os("PATH")
        .and_then(|path| {
            env::split_paths(&path)
                .map(|dir| dir.join(&name))
                .find(|candidate| candidate.is_file())
        })
        .ok_or_else(|| {
            format!(
                "this tool asks the vesper compiler, which was not found: set {COMPILER_ENV}, or \
                 install vesper beside the tool or on PATH"
            )
        })
}
