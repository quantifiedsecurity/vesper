//! Every `vesper-<tool>` binary runs on its own. This integration test also
//! makes `cargo test` build the tool executables, which the root package's
//! CLI tests reach through `vesper <tool>`.
use std::process::{Command, Stdio};

fn run(exe: &str, args: &[&str]) -> std::process::Output {
    Command::new(exe)
        .args(args)
        .stdin(Stdio::null())
        .output()
        .unwrap_or_else(|e| panic!("{exe}: {e}"))
}

#[test]
fn every_tool_prints_its_usage() {
    for (exe, usage) in [
        (env!("CARGO_BIN_EXE_vesper-bench"), "vesper bench"),
        (env!("CARGO_BIN_EXE_vesper-publish"), "vesper publish"),
        (env!("CARGO_BIN_EXE_vesper-attest"), "attest"),
        (env!("CARGO_BIN_EXE_vesper-fuzz"), "fuzz"),
        (env!("CARGO_BIN_EXE_vesper-highlight"), "highlight"),
        (env!("CARGO_BIN_EXE_vesper-migrate"), "migrate"),
        (env!("CARGO_BIN_EXE_vesper-refute"), "refute"),
        (env!("CARGO_BIN_EXE_vesper-simd"), "simd"),
        (env!("CARGO_BIN_EXE_vesper-top"), "top"),
    ] {
        let out = run(exe, &["--help"]);
        assert!(out.status.success(), "{exe}: {out:?}");
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains(usage), "{exe}: {text}");
    }
}

/// `vesper shot` treats `--help` as a usage error, as the compiler did.
#[test]
fn shot_prints_its_usage_as_an_error() {
    let out = run(env!("CARGO_BIN_EXE_vesper-shot"), &["--help"]);
    assert_eq!(out.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&out.stderr).starts_with("vesper: Usage:\n  vesper shot"));
}
