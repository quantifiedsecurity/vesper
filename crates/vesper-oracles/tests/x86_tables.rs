//! The committed x86 decoder tables (`crates/vesper-chrono/vesper/src/
//! x86_tables.ves`) are what `src/bin/x86_tables.rs` generates from iced-x86.
//! Generation takes several minutes, so the check runs only when
//! `VESPER_X86_TABLES_CHECK` is set; the decoder itself is checked against
//! iced-x86 on every run by `crates/vesper-chrono`'s `port_differential`.

use std::path::{Path, PathBuf};
use std::process::Command;

const PACKAGE_SRC: &str = "crates/vesper-chrono/vesper/src";
const TABLE: &str = "x86_tables.ves";
const CHECK_ENV: &str = "VESPER_X86_TABLES_CHECK";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

#[test]
fn x86_tables_are_generated() {
    if std::env::var_os(CHECK_ENV).is_none() {
        eprintln!("{CHECK_ENV} is not set; the table freshness check is skipped");
        return;
    }
    let out = tempfile::tempdir().expect("temp dir");
    let status = Command::new(env!("CARGO_BIN_EXE_x86_tables"))
        .arg(out.path())
        .status()
        .expect("run x86_tables");
    assert!(status.success());
    let committed = std::fs::read_to_string(root().join(PACKAGE_SRC).join(TABLE)).unwrap();
    let generated = std::fs::read_to_string(out.path().join(TABLE)).unwrap();
    assert!(
        committed == generated,
        "{PACKAGE_SRC}/{TABLE} is stale: run `cargo run --release -p vesper-oracles --bin \
         x86_tables -- {PACKAGE_SRC}`"
    );
}
