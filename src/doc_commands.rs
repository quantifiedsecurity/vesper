//! The Cargo compiler delegates documentation and publication of proof
//! evidence to the shipped Stage 2 CLI.
//! Locate it relative to the running binary, never to the input package.
use std::{
    env,
    ffi::OsString,
    path::{Path, PathBuf},
    process::{Command, ExitStatus},
};

const SHIPPED: &str = "VESPER_SHIPPED";
const ACTIVE: &str = "VESPER_DOC_DELEGATED";
const STORE: &str = "--store";
const BUILD_HINT: &str =
    "run `bazel build //:vesper_shipped` or set VESPER_SHIPPED to the Stage 2 executable";

/// Ordinary audits can still run in the standalone compiler. The Stage 2
/// command publishes the exact audit bytes that its doc reader verifies.
pub fn publishes_evidence(args: &[OsString]) -> bool {
    args.iter().any(|arg| arg == STORE)
}

fn shipped(current: &Path) -> Result<PathBuf, String> {
    if let Some(path) = env::var_os(SHIPPED).filter(|p| !p.is_empty()) {
        return Ok(path.into());
    }
    let dir = current.parent().ok_or(BUILD_HINT)?;
    let name = format!("vesper{}", env::consts::EXE_SUFFIX);
    // Cargo's target/<profile>/vesper and Bazel's bin/vesper.
    let mut candidates = vec![dir.join(format!("vesper-stage2{}", env::consts::EXE_SUFFIX))];
    if let Some(parent) = dir.parent() {
        if parent.file_name().is_some_and(|base| base == "target")
            && let Some(workspace) = parent.parent()
        {
            candidates.push(workspace.join("bazel-bin/shipped").join(&name));
        } else if dir.file_name().is_some_and(|base| base == "bin") {
            candidates.push(parent.join("shipped").join(&name));
        }
    }
    candidates
        .into_iter()
        .find(|p| p.is_file())
        .ok_or_else(|| BUILD_HINT.into())
}

pub fn run(args: &[OsString]) -> Result<ExitStatus, String> {
    let current = env::current_exe().map_err(|e| e.to_string())?;
    let binary = shipped(&current)?;
    if env::var_os(ACTIVE).is_some() || binary.canonicalize().is_ok_and(|p| p == current) {
        return Err(format!("recursive doc dispatch. Please {BUILD_HINT}"));
    }
    Command::new(&binary)
        .args(args)
        .env(ACTIVE, "1")
        .status()
        .map_err(|e| {
            format!(
                "cannot run {} for documentation ({e}). Please {BUILD_HINT}",
                binary.display()
            )
        })
}
