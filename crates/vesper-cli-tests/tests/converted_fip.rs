//! Cases converted from tests/fip.rs that the Vesper test suite (tests/vesper) cannot hold.
//! Programs and expectations are the Rust test's; they run through the `vesper` binary.

mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-fip-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("main.ves"), source).unwrap();
        Self(dir)
    }

    fn source(&self) -> PathBuf {
        self.0.join("main.ves")
    }
}

impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// `vesper check` reports `code` for `source`, with `needle` in its message and
/// `help` in its help text; returns the diagnostics with that code.
fn rejects(source: &str, code: &str, needle: &str, help: &str) -> Vec<serde_json::Value> {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .arg("--json")
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted:\n{source}");
    let diagnostics: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    let found: Vec<serde_json::Value> = diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .filter(|d| d["code"] == code)
        .cloned()
        .collect();
    assert!(
        found.iter().any(|d| {
            d["message"].as_str().is_some_and(|m| m.contains(needle))
                && (help.is_empty() || d["help"].as_str().is_some_and(|h| h.contains(help)))
        }),
        "expected {code} ({needle}) for:\n{source}\ngot {diagnostics}"
    );
    found
}

/// `vesper check` accepts `source`.
fn accepts(source: &str) {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{source}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn box_literal() {
    rejects(
        r#"fn bad() -> Box[i64] { Box(42) }
"#,
        "E0800",
        "Box::new or Box::new_in_caller",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_declares_alloc() {
    rejects(
        r#"effect Alloc { fn alloc() -> i64; }
@fip fn bad(x: i64) -> i64 eff [Alloc] { x }
"#,
        "E0801",
        "Alloc",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_calls_non_fip() {
    rejects(
        r#"fn helper(sink b: Box[i64]) -> Box[i64] {
    let Box(v) = b;
    Box::new(wrapping_add(v, 1))
}
@fip fn bad(sink b: Box[i64]) -> Box[i64] eff [] {
    helper(b)
}
"#,
        "E0801",
        "non-@fip",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_indirect_call() {
    rejects(
        r#"@fip fn bad(sink f: fn(i64) -> i64, x: i64) -> i64 eff [] { f(x) }
"#,
        "E0801",
        "indirect calls",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn new_in_caller_outside_fip() {
    rejects(
        r#"fn bad(x: i64) -> Box[i64] { Box::new_in_caller(x) }
"#,
        "E0802",
        "only permitted inside @fip",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn new_without_reuse_slot() {
    rejects(
        r#"@fip fn bad(x: i64) -> Box[i64] eff [] {
    let b = Box::new(x);
    b
}
"#,
        "E0804",
        "ReuseSlot",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn new_with_wrong_size_slot() {
    rejects(
        r#"@fip fn bad_size(sink b: Box[u8]) -> (Box[(i64, i64)], Box[u8]) eff [] {
    let Box(x) = b;
    let big = Box::new((1, 2));
    (big, Box::new(x))
}
"#,
        "E0804",
        "ReuseSlot",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn unconsumed_reuse_slot() {
    rejects(
        r#"@fip fn bad(sink b: Box[i64]) -> i64 eff [] {
    let Box(v) = b;
    v
}
"#,
        "E0805",
        "unconsumed Box ReuseSlot",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_drops_owned_box() {
    rejects(
        r#"@fip fn bad(sink b: Box[i64]) -> i64 eff [] {
    42
}
"#,
        "E0806",
        "cannot drop owned Box",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_drops_temporary_box() {
    rejects(
        r#"fn consume_borrow(in b: Box[i64]) -> i64 { 1 }
@fip fn bad(sink b: Box[i64]) -> i64 eff [] {
    let Box(v) = b;
    consume_borrow(Box::new(v))
}
"#,
        "E0806",
        "drops temporary Box",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn fip_discards_new_in_caller() {
    rejects(
        r#"@fip fn bad(x: i64) -> i64 eff [] {
    let _ = Box::new_in_caller(x);
    x
}
"#,
        "E0807",
        "Box[T]",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn reuse_slot_consumed_twice() {
    rejects(
        r#"@fip fn bad(sink a: Box[i64]) -> Box[i64] eff [] {
    let Box(v) = a;
    let first = Box::new_in_caller(v);
    let _b = first;
    Box::new_in_caller(wrapping_add(v, 1))
}
"#,
        "E0808",
        "already consumed",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn caller_slot_unconsumed_on_branch() {
    rejects(
        r#"@fip fn bad(flag: bool, sink b: Box[i64]) -> Box[i64] eff [] {
    if flag {
        b
    } else {
        let Box(v) = b;
        let reused = Box::new(v);
        Box::new_in_caller(v)
    }
}
"#,
        "E0808",
        "caller ReuseSlot",
        "",
    );
}

/// From `static_verifier_diagnostics_e0800_to_e0809_and_user_box_compat`.
#[test]
fn incompatible_remaining_slots() {
    rejects(
        r#"@fip fn bad(flag: bool, sink a: Box[i64], sink b: Box[i64]) -> Box[i64] eff [] {
    let Box(va) = a;
    let Box(vb) = b;
    if flag {
        let reuse_a = Box::new(va);
        let _ = reuse_a;
        Box::new_in_caller(vb)
    } else {
        let x = Box::new(va);
        let y = Box::new(vb);
        Box::new_in_caller(wrapping_add(va, vb))
    }
}
"#,
        "E0809",
        "incompatible remaining Box ReuseSlots",
        "",
    );
}

/// From `fip_rejects_transitive_and_method_hidden_box_allocations_in_non_fip_helpers`.
#[test]
fn hidden_alloc_in_helper() {
    rejects(
        r#"fn hidden_alloc() -> i64 {
    let Box(x) = Box::new(42);
    x
}

@fip fn bad() -> i64 eff [] {
    hidden_alloc()
}
"#,
        "E0801",
        "non-@fip",
        "",
    );
}

/// From `fip_rejects_transitive_and_method_hidden_box_allocations_in_non_fip_helpers`.
#[test]
fn transitive_hidden_alloc() {
    rejects(
        r#"fn leaf_alloc() -> i64 {
    let Box(x) = Box::new(7);
    x
}

fn middle() -> i64 {
    leaf_alloc()
}

@fip fn bad() -> i64 eff [] {
    middle()
}
"#,
        "E0801",
        "non-@fip",
        "",
    );
}

/// From `fip_rejects_transitive_and_method_hidden_box_allocations_in_non_fip_helpers`.
#[test]
fn method_hidden_alloc() {
    rejects(
        r#"copy struct Holder { v: i64 }
impl Holder {
    fn hidden(in self) -> i64 {
        let Box(x) = Box::new(self.v);
        x
    }
}

@fip fn bad(h: Holder) -> i64 eff [] {
    h.hidden()
}
"#,
        "E0801",
        "non-@fip",
        "",
    );
}

/// From `fip_rejects_a_generic_helper_that_takes_a_box`.
#[test]
fn generic_helper_takes_box() {
    rejects(
        r#"fn discard[T: mod affine](sink value: T) { let _ = value; }
@fip fn caller(sink box_value: Box[i64]) {
    discard[Box[i64]](box_value)
}
"#,
        "E0801",
        "non-@fip",
        "",
    );
}

/// From `builtin_box_inherits_payload_obligations`.
#[test]
fn box_payload_obligations_accepted() {
    accepts(
        r#"linear struct Token {} fn scalar(sink b: Box[i64]) {} fn token(sink b: Box[Token]) -> Box[Token] { b }
"#,
    );
}

/// From `fip_rejects_transitive_and_method_hidden_box_allocations_in_non_fip_helpers`.
#[test]
fn pure_helper_in_fip() {
    accepts(
        r#"fn pure_add(x: i64, y: i64) -> i64 {
    wrapping_add(x, y)
}

@fip fn good(sink b: Box[i64]) -> Box[i64] eff [] {
    let Box(v) = b;
    Box::new(pure_add(v, 1))
}
"#,
    );
}
