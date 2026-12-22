//! Records the compiler and target that built the runner. Executable bytes
//! are hashed at run time (see `src/identity.rs`); these values are bound in
//! addition, and `unknown` marks the runner's identity incomplete.

use std::env;
use std::process::Command;

/// Cargo's compiler and target variables.
const RUSTC: &str = "RUSTC";
const TARGET: &str = "TARGET";
/// Variables read by `src/identity.rs` through `env!`, which takes only a
/// literal, so the names are spelled there too.
const VFR_RUSTC: &str = "VFR_RUSTC";
const VFR_HOST_TARGET: &str = "VFR_HOST_TARGET";
/// Marks a value that could not be determined; `src/identity.rs` treats
/// the same text as missing.
const UNKNOWN: &str = "unknown";

fn main() {
    let rustc = env::var(RUSTC)
        .ok()
        .and_then(|r| Command::new(r).arg("-vV").output().ok())
        .filter(|o| o.status.success())
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|t| {
            t.lines()
                .map(str::trim)
                .filter(|l| !l.is_empty())
                .collect::<Vec<_>>()
                .join("; ")
        });
    let target = env::var(TARGET).ok();
    println!(
        "cargo:rustc-env={VFR_RUSTC}={}",
        rustc.unwrap_or_else(|| UNKNOWN.into())
    );
    println!(
        "cargo:rustc-env={VFR_HOST_TARGET}={}",
        target.unwrap_or_else(|| UNKNOWN.into())
    );
    println!("cargo:rerun-if-env-changed={RUSTC}");
    println!("cargo:rerun-if-changed=build.rs");

    vesper_port_harness::Port::new("forge_runner", "../../packages/vesper-forge-runner/kernels")
        .binding("port/binding.rs")
        .build();
}
