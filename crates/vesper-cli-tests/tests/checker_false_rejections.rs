//! Programs the Rust-free checker used to reject or time out on, though they
//! are valid (#7004). Each is accepted exactly as the Rust checker has it;
//! `vesper check` must agree.
//!
//! * A named pattern's `..` covers every field it does not name.
//! * An or-pattern arm's body is typed once, so a match nested in each of
//!   forty or-pattern arms is linear, not 2^40.
//! * A local closure named like a builtin is called as the local, not the
//!   builtin.
//! * A rest pattern over a borrowed scrutinee borrows its linear fields.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch file holding `source`, removed on drop.
struct Source {
    dir: PathBuf,
    path: PathBuf,
}

impl Source {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-checker-false-rejections-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join("main.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }

    /// `vesper check --json`: whether it accepted, and the diagnostics.
    fn check(&self) -> (bool, Vec<Value>) {
        let out = support::vesper()
            .arg("check")
            .arg(&self.path)
            .arg("--json")
            .output()
            .unwrap();
        let stdout = String::from_utf8_lossy(&out.stdout);
        let diagnostics = if stdout.trim().is_empty() {
            vec![]
        } else {
            serde_json::from_str(stdout.trim()).unwrap_or_else(|e| {
                panic!(
                    "{e}\nstdout: {stdout}\nstderr: {}",
                    String::from_utf8_lossy(&out.stderr)
                )
            })
        };
        (out.status.success(), diagnostics)
    }

    fn accepted(source: &str) {
        let (ok, diagnostics) = Self::new(source).check();
        assert!(ok && diagnostics.is_empty(), "{source}\n{diagnostics:?}");
    }
}

impl Drop for Source {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn named_pattern_rests_cover_the_omitted_fields() {
    Source::accepted(
        "copy struct Inner { value: u64, ignored: u64 }
copy struct Packet { header: Inner, body: u64 }
fn main() -> u64 {
    let packet = Packet { header: Inner { value: 42, ignored: 1 }, body: 2 };
    let Packet { header: Inner { value, .. }, .. } = packet;
    match packet { Packet { .. } => value }
}",
    );
}

#[test]
fn nested_or_pattern_arms_type_their_body_once() {
    let depth = 40;
    let source = format!(
        "fn main() -> u64 {{ {}7{} }}",
        "match true { true | false => ".repeat(depth),
        " }".repeat(depth)
    );
    Source::accepted(&source);
}

#[test]
fn a_local_closure_named_like_a_builtin_is_called_as_the_local() {
    Source::accepted(
        "fn main() -> i64 {
    let wrapping_add = |a: i64, b: i64| wrapping_mul(a, b);
    wrapping_add(6 + 0, 7 + 0)
}",
    );
}

#[test]
fn a_rest_pattern_over_a_borrowed_scrutinee_borrows_its_linear_fields() {
    Source::accepted(
        "linear struct Ticket { id: u64 }
struct Packet { ticket: Ticket, value: u64 }
fn read(in packet: Packet) -> u64 {
    match packet { Packet { value, .. } => value }
}
fn main() -> u64 {
    let packet = Packet { ticket: Ticket { id: 0 }, value: 42 };
    let n = read(packet);
    let Packet { ticket, .. } = packet;
    let Ticket { id } = ticket;
    n +% id
}",
    );
}
