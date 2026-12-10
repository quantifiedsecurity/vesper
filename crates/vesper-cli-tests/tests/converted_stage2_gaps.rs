//! Cases converted from tests/closure_modes.rs, tests/regions.rs and
//! tests/capability_effects_more.rs that Stage 2 answers differently from Rust
//! (#7002). Programs and expectations are the Rust tests'; they run through the
//! evaluator and stay ignored until Stage 2 agrees.

mod support;
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// `main` of `source` evaluates to `expected`.
fn evaluates(source: &str, expected: &str) {
    let dir = std::env::temp_dir().join(format!(
        "vesper-stage2-gaps-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    fs::create_dir_all(&dir).unwrap();
    let source_path = dir.join("main.ves");
    fs::write(&source_path, source).unwrap();
    let out = support::vesper()
        .arg("run")
        .arg(&source_path)
        .output()
        .unwrap();
    let _ = fs::remove_dir_all(&dir);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), expected);
}

#[test]
#[ignore = "#7002: Stage 2 answers this differently from Rust"]
fn a_linear_function_parameter_takes_a_lent_closure() {
    evaluates(
        r#"
fn apply(f: fn @linear(u64) -> u64) -> u64 {
    f(1)
}
fn main() -> u64 {
    let n: u64 = 41;
    apply(|x: u64| wrapping_add(x, n))
}
"#,
        "42",
    );
}

#[test]
#[ignore = "#7002: Stage 2 answers this differently from Rust"]
fn a_call_passes_its_region_for_the_callees() {
    evaluates(
        r#"
fn read(b: RegionBox[r, i64]) -> i64 eff [r: Region] {
    r.get(b)
}
fn main() -> i64 {
    region a {
        region r {
            let x = a.box(1);
            read[a: Region](x)
        }
    }
}
"#,
        "1",
    );
}

#[test]
#[ignore = "#7002: Stage 2 answers this differently from Rust"]
fn const_denorm_flushes_subnormals_on_both_backends() {
    evaluates(
        r#"
fn flushed(x: f64) -> f64 eff [ConstDenorm] {
    x * 0.5
}
fn negated(x: f64) -> f64 eff [ConstDenorm] {
    let mut y: f64 = x;
    y *= 0.5;
    -y
}
fn plain(x: f64) -> f64 {
    x * 0.5
}
fn main() -> u64 {
    let t: f64 = 2.2250738585072014e-308;
    let a: u64 = if flushed(t) == 0.0 { 1 } else { 0 };
    let b: u64 = if plain(t) > 0.0 { 2 } else { 0 };
    let n: f64 = negated(t);
    let c: u64 = if n == 0.0 {
        if 1.0 / n < 0.0 { 4 } else { 0 }
    } else {
        0
    };
    let d: u64 = if flushed(4.0) == 2.0 { 8 } else { 0 };
    wrapping_add(wrapping_add(a, b), wrapping_add(c, d))
}
"#,
        "15",
    );
}
