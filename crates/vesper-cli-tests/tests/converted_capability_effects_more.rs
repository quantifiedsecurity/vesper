//! Cases converted from tests/capability_effects_more.rs that the Vesper test suite (tests/vesper) cannot hold.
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
            "vesper-capability-effects-more-{}-{}",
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

/// From `const_denorm_is_a_reserved_capability`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn const_denorm_takes_no_arguments() {
    rejects(
        r#"fn f() -> u64 eff [ConstDenorm[u64]] { 1 } fn main() -> u64 { f() }
"#,
        "E0400",
        "",
        "",
    );
}

/// From `const_denorm_is_a_reserved_capability`.
#[test]
fn detfloat_closure_inside_const_denorm() {
    rejects(
        r#"fn f(x: f64) -> f64 eff [ConstDenorm] { let g = |y: f64| -> f64 eff [DetFloat] { y * 2.0 }; g(x) } fn main() -> f64 { f(1.0) }
"#,
        "E0732",
        "",
        "",
    );
}

/// From `secret_operations_exist_only_when_declared_and_used`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn non_canonical_secret_type_gets_no_operations() {
    rejects(
        r#"copy struct SecU64 { hi: u32, lo: u32 } fn f(a: SecU64, b: SecU64) -> SecU64 eff [ConstTime] { a.bit_xor(b) } fn main() -> u64 { 1 }
"#,
        "E0202",
        "",
        "",
    );
}

/// From `inference_is_limited_to_direct_calls_from_const_time_code`.
#[test]
fn function_value_gets_no_inferred_outputs() {
    rejects(
        r#"copy struct Secret[T] { value: T } fn store(inout r#out: u64, s: Secret[u64]) -> Unit eff [ConstTime] { r#out = s.value; } fn main() -> u64 { let f = store; 0 }
"#,
        "E0705",
        "",
        "",
    );
}

/// From `inference_is_limited_to_direct_calls_from_const_time_code`.
#[test]
fn minted_secret_returned_as_public() {
    rejects(
        r#"copy struct Secret[T] { value: T } fn mint(x: u64) -> u64 eff [ConstTime] { let s: Secret[u64] = Secret { value: x }; s.value } fn main() -> u64 { mint(1) }
"#,
        "E0706",
        "",
        "",
    );
}

/// From `resumed_values_are_tracked_by_taint`.
#[test]
fn secret_resume_taints_perform_site() {
    rejects(
        r#"copy struct Secret[T] { value: T } linear effect Key { fn fetch() -> u64; } fn run(s: Secret[u64]) -> Secret[u64] eff [ConstTime] { let Secret { value } = s; let r = handle Key in { let k: u64 = Key::fetch(); let w: u64 = 2; if k == 0 { w } else { w } } with { return v => v, fetch(resume) => resume(value), }; Secret { value: r } } fn main() -> u64 { 0 }
"#,
        "E0702",
        "",
        "",
    );
}

/// From `realtime_attribute_syntax_is_not_available`.
#[test]
fn realtime_attribute_does_not_parse() {
    rejects(
        r#"@realtime(stack_budget_bytes = 4096) fn f() -> u64 eff [Realtime] { 1 }
"#,
        "E0002",
        "expected a declaration",
        "",
    );
}

/// From `const_denorm_is_a_reserved_capability`.
#[test]
fn const_denorm_not_requested_from_callers() {
    accepts(
        r#"fn f() -> u64 eff [ConstDenorm] { 1 } fn main() -> u64 { f() }
"#,
    );
}

/// From `secret_operations_exist_only_when_declared_and_used`.
#[test]
fn secrets_not_mentioned() {
    accepts(
        r#"copy struct SecU8 { v: u8 } copy struct SecU32 { v: u32 } copy struct SecU64 { value: u64 } copy struct SecMask64 { bits: u64 }  fn main() -> u64 { 1 }
"#,
    );
}

/// From `secret_operations_exist_only_when_declared_and_used`.
#[test]
fn secret_bit_xor_mentioned() {
    accepts(
        r#"copy struct SecU8 { v: u8 } copy struct SecU32 { v: u32 } copy struct SecU64 { value: u64 } copy struct SecMask64 { bits: u64 }  fn f(a: SecU64, b: SecU64) -> SecU64 eff [ConstTime] { a.bit_xor(b) } fn main() -> u64 { 1 }
"#,
    );
}

/// From `secret_operations_exist_only_when_declared_and_used`.
#[test]
fn secret_ct_eq_mentioned() {
    accepts(
        r#"copy struct SecU8 { v: u8 } copy struct SecU32 { v: u32 } copy struct SecU64 { value: u64 } copy struct SecMask64 { bits: u64 }  fn f(a: SecU8, b: SecU8) -> SecMask64 eff [ConstTime] { a.ct_eq(b) } fn main() -> u64 { 1 }
"#,
    );
}

/// From `inference_is_limited_to_direct_calls_from_const_time_code`.
#[test]
fn plain_callers_do_not_make_a_parameter_secret() {
    accepts(
        r#"fn pick(x: u64) -> u64 eff [ConstTime] { if x == 0 { 1 } else { 2 } } fn main() -> u64 { pick(3) }
"#,
    );
}

/// From `inference_is_limited_to_direct_calls_from_const_time_code`.
#[test]
fn direct_call_returns_secret_through_place() {
    accepts(
        r#"copy struct Secret[T] { value: T } fn store(inout r#out: u64, s: Secret[u64]) -> Unit eff [ConstTime] { r#out = s.value; } fn main() -> u64 { let mut o: u64 = 0; store(inout o, Secret { value: 1 }); o }
"#,
    );
}

/// From `resumed_values_are_tracked_by_taint`.
#[test]
fn public_resume_keeps_perform_public() {
    accepts(
        r#"copy struct Secret[T] { value: T } linear effect Next { fn next() -> u64; } fn run(s: Secret[u64]) -> Secret[u64] eff [ConstTime] { let Secret { value } = s; let r = handle Next state acc = value in { let n: u64 = Next::next(); let w: u64 = 2; if n == 0 { w } else { w } } with { return (v, acc) => wrapping_add(v, acc), next(acc, resume) => resume(5, wrapping_add(acc, 1)), }; Secret { value: r } } fn main() -> u64 { 0 }
"#,
    );
}
