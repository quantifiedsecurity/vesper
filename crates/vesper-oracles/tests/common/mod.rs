//! The `vesper` binary the oracle tests drive.
#![allow(dead_code)]

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The variable that names the compiler for the oracle tests alone.
const ORACLE_COMPILER_VARIABLE: &str = "VESPER_ORACLE42_COMPILER";

/// The variable that names the compiler under test for every suite.
const COMPILER_VARIABLE: &str = "VESPER";

/// The name the shipped compiler has on `PATH` under Bazel.
const SHIPPED_NAME: &str = "vesper";

fn which(name: &Path) -> Option<PathBuf> {
    let suffixed = format!("{}{}", name.display(), std::env::consts::EXE_SUFFIX);
    std::env::split_paths(&std::env::var_os("PATH")?)
        .flat_map(|dir| [dir.join(name), dir.join(&suffixed)])
        .find(|p| p.is_file())
}

/// `VESPER_ORACLE42_COMPILER`, else `VESPER`, else `vesper` on PATH (Bazel
/// puts `//:vesper_shipped` there). No compiler is built here: this crate
/// does not depend on one, and the oracle tests the compiler it is given.
pub fn vesper() -> PathBuf {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        for variable in [ORACLE_COMPILER_VARIABLE, COMPILER_VARIABLE] {
            if let Some(path) = std::env::var_os(variable).filter(|v| !v.is_empty()) {
                return PathBuf::from(path);
            }
        }
        which(Path::new(SHIPPED_NAME)).unwrap_or_else(|| {
            panic!(
                "no compiler to test: set ${ORACLE_COMPILER_VARIABLE} or ${COMPILER_VARIABLE}, \
                 or put `{SHIPPED_NAME}` on PATH"
            )
        })
    })
    .clone()
}
