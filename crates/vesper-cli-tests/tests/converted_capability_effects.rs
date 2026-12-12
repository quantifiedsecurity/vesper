//! Cases converted from tests/capability_effects.rs that the Vesper test suite (tests/vesper) cannot hold.
//! Programs and expectations are the Rust test's; they run through the `vesper` binary.

mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The rejection half of tests/multi_effect_handlers.rs. The qualified
/// positive case still exercises all the backends in the root test.
#[test]
fn handler_heads_require_unique_operation_owners() {
    const QUALIFIED: &str = r#"copy enum LeftError { Hit }
copy enum RightError { Hit }
fn choose(code: u64) -> u64 {
    handle state: Fail[LeftError], second: Fail[RightError] in {
        if code == 1 { state.raise(LeftError::Hit); }
        if code == 2 { second.raise(RightError::Hit); }
        20u64
    } with {
        return value => value +% 1,
        state::raise(_, _) => 10,
        second::raise(_, _) => 11,
    }
}
fn main() -> u64 { choose(0) +% choose(1) +% choose(2) }
"#;
    const CODE: &str = "E0400";
    accepts(QUALIFIED);
    for (operation, message) in [
        (
            "raise",
            "ambiguous handler operation 'raise'; qualify it with a head's name or label",
        ),
        ("missing", "no handler head declares operation 'missing'"),
        (
            "state::missing",
            "the selected handler effect has no operation 'missing'",
        ),
    ] {
        let source = QUALIFIED.replacen("state::raise", operation, 1);
        let rows = rejects(&source, CODE, message, "");
        assert_eq!(rows.len(), 1);
        let start = source.find("10,").unwrap();
        assert_eq!(rows[0]["message"], message);
        assert_eq!(
            rows[0]["span"],
            serde_json::json!({"start":start, "end":start + "10".len()})
        );
    }
}

#[test]
fn duplicate_handler_label_keeps_the_inner_operation_scope() {
    const SOURCE: &str = r#"effect Read { fn get() -> u64; }
effect Mark { fn mark() -> u64; }
fn main() -> u64 {
    handle read: Read, read: Mark in {
        read.get() +% read.mark()
    } with {
        get(k) => k(20u64),
        mark(k) => k(22u64),
    }
}
"#;
    let diagnostics = check_errors(SOURCE);
    let actual: Vec<_> = diagnostics
        .as_array()
        .unwrap()
        .iter()
        .map(|row| {
            (
                row["code"].as_str().unwrap(),
                row["message"].as_str().unwrap(),
                span_text(SOURCE, row),
            )
        })
        .collect();
    let head = &SOURCE[SOURCE.find("handle ").unwrap()..SOURCE.rfind("\n}").unwrap()];
    assert_eq!(
        actual,
        [
            ("E0400", "duplicate label 'read' in handler head", head),
            ("E0201", "unknown binding 'read'", "read.get"),
            ("E0206", "_ is not callable", "read.get()"),
        ]
    );
}

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-capability-effects-{}-{}",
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

fn check_errors(source: &str) -> serde_json::Value {
    let temp = Temp::new(source);
    let out = support::vesper()
        .arg("check")
        .arg(temp.source())
        .arg("--json")
        .output()
        .unwrap();
    assert!(!out.status.success(), "the checker accepted:\n{source}");
    serde_json::from_slice(&out.stdout).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): {}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        )
    })
}

/// `vesper check` reports `code` for `source`, with `needle` in its message and
/// `help` in its help text; returns the diagnostics with that code.
fn rejects(source: &str, code: &str, needle: &str, help: &str) -> Vec<serde_json::Value> {
    let diagnostics = check_errors(source);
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

/// The source text a diagnostic's span covers.
fn span_text<'a>(source: &'a str, diagnostic: &serde_json::Value) -> &'a str {
    let start = diagnostic["span"]["start"].as_u64().unwrap() as usize;
    let end = diagnostic["span"]["end"].as_u64().unwrap() as usize;
    &source[start..end]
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

/// A handler can read the inout parameter in its body, but a clause
/// must not snapshot it. Shadowed names resolve to their own bindings.
#[test]
fn handler_clause_still_refuses_an_inout_capture() {
    const SOURCE: &str = r#"copy struct E { k: u8 }
fn g(t: u32) -> u32 eff [Fail[E]] { if t == 0 { Fail::raise(E { k: 0 }); } t }
fn f(inout t: u32) -> u32 {
    handle Fail[E] in { g(t) } with {
        return v => v,
        raise(e, resume) => t,
    }
}
fn main() -> u32 { let mut x: u32 = 1; f(inout x) }"#;
    for source in [SOURCE.to_owned(), SOURCE.replace("v => v", "v => t")] {
        let rows = rejects(
            &source,
            "E0404",
            "handler clause capture 't' must be owned copy",
            "",
        );
        assert_eq!(rows.len(), 1);
        let span = span_text(&source, &rows[0]);
        let handler = source
            .split_once("    handle")
            .unwrap()
            .1
            .split_once("\n}")
            .unwrap()
            .0;
        assert_eq!(span, format!("handle{handler}"));
    }
    accepts(&SOURCE.replace("=> t,", "=> { let t: u32 = 7; t },"));
    accepts(
        &SOURCE
            .replace("v => v", "t => t")
            .replace("=> t,\n    }", "=> 0,\n    }"),
    );
    accepts(&SOURCE.replace("inout t", "in t").replace("inout x", "in x"));
}

/// From `diagnostics_point_at_the_offending_expression`.
#[test]
fn diagnostic_points_at_call() {
    const SRC: &str = r#"fn plain(x: f64) -> f64 { x } fn rt(x: f64) -> f64 eff [Realtime] { plain(x) }
"#;
    let found = rejects(SRC, "E0700", "'plain'", "");
    assert_eq!(span_text(SRC, &found[0]), "plain(x)");
}

/// From `diagnostics_point_at_the_offending_expression`.
#[test]
fn diagnostic_names_capability() {
    rejects(
        r#"fn plain(x: f64) -> f64 { x } fn rt(x: f64) -> f64 eff [Realtime] { plain(x) }
"#,
        "E0700",
        "Realtime",
        "capability body may only call",
    );
}

/// From `diagnostics_point_at_the_offending_expression`.
#[test]
fn diagnostic_points_at_secret_branch() {
    const SRC: &str = r#"copy struct Secret[T] { value: T } fn f(s: Secret[u64]) -> Secret[u64] eff [ConstTime] { let Secret { value } = s; if value == 0 { s } else { s } }
"#;
    let found = rejects(SRC, "E0702", "", "");
    assert_eq!(span_text(SRC, &found[0]), "value == 0");
}

/// From `capability_effects_are_not_requested_from_callers`.
#[test]
fn callee_may_not_carry_fewer() {
    rejects(
        r#"fn rt() -> u64 eff [Realtime] { 1 } fn both() -> u64 eff [Realtime, DetFloat] { rt() }
"#,
        "E0700",
        "DetFloat",
        "",
    );
}

/// From `capability_rows_take_no_type_arguments`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn row_with_type_arguments() {
    rejects(
        r#"fn f() -> u64 eff [Realtime[u64]] { 1 }
"#,
        "E0400",
        "no type arguments",
        "",
    );
}

/// From `mutual_recursion_is_rejected_once_per_call_site`.
#[test]
fn mutual_recursion() {
    const SRC: &str = r#"fn a(n: u64) -> u64 eff [Realtime] { if n == 0 { 0 } else { b(wrapping_sub(n, 1)) } } fn b(n: u64) -> u64 eff [Realtime] { a(n) } fn main() -> u64 { a(2) }
"#;
    let found = rejects(SRC, "E0722", "", "");
    let covered: Vec<&str> = found.iter().map(|d| span_text(SRC, d)).collect();
    assert_eq!(covered, ["b(wrapping_sub(n, 1))", "a(n)"]);
}

/// From `secret_negation_that_may_overflow_is_rejected`.
#[test]
fn secret_negation_overflow() {
    rejects(
        r#"copy struct Secret[T] { value: T } fn f(s: Secret[i64]) -> Secret[i64] eff [ConstTime, Fail[ArithOverflow]] { Secret { value: -s.value } }
"#,
        "E0703",
        "",
        "",
    );
}

/// From `realtime_recursion_through_function_values_is_rejected`.
#[test]
fn realtime_recursion_through_apply() {
    rejects(
        r#"fn apply(sink f: fn() -> u64 eff [Realtime]) -> u64 eff [Realtime] { f() } fn recur() -> u64 eff [Realtime] { apply(recur) } fn main() -> u64 { recur() }
"#,
        "E0722",
        "",
        "",
    );
}

/// From `realtime_recursion_through_function_values_is_rejected`.
#[test]
fn realtime_recursion_through_closure() {
    rejects(
        r#"fn apply(sink f: fn() -> u64 eff [Realtime]) -> u64 eff [Realtime] { f() } fn main() -> u64 { apply(|| -> u64 eff [Realtime] { apply(|| -> u64 eff [Realtime] { 1 }) }) }
"#,
        "E0722",
        "",
        "",
    );
}

/// From `const_time_closures_keep_the_result_boundary`.
#[test]
fn const_time_closure_leaks_result() {
    rejects(
        r#"copy struct Secret[T] { value: T } fn main() -> bool { let leak = |s: Secret[bool]| -> bool eff [ConstTime] { s.value }; leak(Secret { value: true }) }
"#,
        "E0706",
        "",
        "",
    );
}

/// From `generic_effect_arguments_use_their_instantiation`.
#[test]
fn generic_effect_leaks_secret() {
    rejects(
        r#"copy struct Secret[T] { value: T } linear effect Log[T] { fn write(x: T) -> Unit; } fn f(s: Secret[u64]) -> Unit eff [ConstTime, Log[u64]] { Log::write(s.value) }
"#,
        "E0705",
        "",
        "",
    );
}

/// From `function_value_arguments_are_coerced_too`.
#[test]
fn function_value_bypass() {
    rejects(
        r#"fn apply(sink f: fn(f64) -> f64 eff [DetFloat], x: f64) -> f64 eff [DetFloat] { f(x) } fn main() -> f64 { let invoke = apply; invoke(|x: f64| -> f64 { x % 2.0 }, 1.0) }
"#,
        "E0708",
        "",
        "",
    );
}

/// From `nested_patterns_cannot_open_secrets_outside_const_time`.
#[test]
fn tuple_pattern_opens_secret() {
    rejects(
        r#"copy struct Secret[T] { value: T } fn f(s: Secret[u64]) -> u64 { let (Secret { value },) = (s,); value }
"#,
        "E0707",
        "",
        "",
    );
}

/// From `nested_patterns_cannot_open_secrets_outside_const_time`.
#[test]
fn nested_pattern_opens_secret() {
    rejects(
        r#"copy struct Secret[T] { value: T } copy struct Key { k: Secret[u64] } fn f(key: Key) -> u64 { let Key { k: Secret { value } } = key; value }
"#,
        "E0707",
        "",
        "",
    );
}

/// From `function_typed_fields_are_callable_values`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn function_field_without_capability() {
    rejects(
        r#"copy struct Holder { f: fn(f64) -> f64 } fn run(sink h: Holder, x: f64) -> f64 eff [DetFloat] { h.f(x) }
"#,
        "E0700",
        "",
        "",
    );
}

/// From `assignments_into_capability_function_types_are_coerced`.
#[test]
fn assignment_bypass() {
    rejects(
        r#"fn apply(sink f: fn(f64) -> f64 eff [DetFloat], x: f64) -> f64 eff [DetFloat] { f(x) } fn good(x: f64) -> f64 eff [DetFloat] { x } fn bad(x: f64) -> f64 { x % 2.0 } fn main() -> f64 { let mut f: fn(f64) -> f64 eff [DetFloat] = good; f = bad; apply(sink f, 1.0) }
"#,
        "E0708",
        "",
        "",
    );
}

/// From `assignments_into_capability_function_types_are_coerced`.
#[test]
fn reassigned_closure_local() {
    rejects(
        r#"fn plain(x: f64) -> f64 { x } fn f(x: f64) -> f64 eff [DetFloat] { let mut g = |y: f64| -> f64 { y }; g = plain; g(x) }
"#,
        "E0700",
        "",
        "",
    );
}

/// From `secret_handler_state_reaches_the_return_clause`.
#[test]
fn secret_state_initial_value() {
    rejects(
        r#"copy struct Secret[T] { value: T } linear effect Ask { fn ask() -> u64; } fn leak(s: Secret[bool]) -> bool eff [ConstTime] { handle Ask state flag = s.value in { 0 } with { return (v, flag) => flag, ask(flag, k) => k(0, false), } }
"#,
        "E0706",
        "",
        "",
    );
}

/// From `secret_handler_state_reaches_the_return_clause`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn secret_state_resumed_value() {
    rejects(
        r#"copy struct Secret[T] { value: T } linear effect Ask { fn ask() -> u64; } fn leak(s: Secret[bool]) -> bool eff [ConstTime] { let Secret { value } = s; handle Ask state flag = false in { Ask::ask() } with { return (v, flag) => flag, ask(flag, k) => k(0, value), } }
"#,
        "E0706",
        "",
        "",
    );
}

/// From `capability_effects_are_not_requested_from_callers`.
#[test]
fn callers_not_asked_for_consttime() {
    accepts(
        r#"fn inner() -> u64 eff [ConstTime] { 1 } fn main() -> u64 { inner() }
"#,
    );
}

/// From `capability_effects_are_not_requested_from_callers`.
#[test]
fn callers_not_asked_for_realtime() {
    accepts(
        r#"fn inner() -> u64 eff [Realtime] { 1 } fn main() -> u64 { inner() }
"#,
    );
}

/// From `capability_effects_are_not_requested_from_callers`.
#[test]
fn callers_not_asked_for_detfloat() {
    accepts(
        r#"fn inner() -> u64 eff [DetFloat] { 1 } fn main() -> u64 { inner() }
"#,
    );
}

/// From `capability_effects_are_not_requested_from_callers`.
#[test]
fn callee_may_carry_more() {
    accepts(
        r#"fn both() -> u64 eff [Realtime, DetFloat] { 1 } fn rt() -> u64 eff [Realtime] { both() }
"#,
    );
}

/// From `mutual_recursion_is_rejected_once_per_call_site`.
#[test]
fn recursion_outside_realtime() {
    accepts(
        r#"fn a(n: u64) -> u64 { if n == 0 { 0 } else { a(wrapping_sub(n, 1)) } } fn main() -> u64 { a(2) }
"#,
    );
}

/// From `single_arm_destructuring_match_on_a_secret_is_not_a_branch`.
#[test]
fn single_arm_match_on_secret() {
    accepts(
        r#"copy struct Secret[T] { value: T } fn f(s: Secret[u64]) -> Secret[u64] eff [ConstTime] { match s { Secret { value } => Secret { value: wrapping_add(value, 1) } } }
"#,
    );
}

/// From `single_arm_destructuring_match_on_a_secret_is_not_a_branch`.
#[test]
fn public_left_operand_short_circuits() {
    accepts(
        r#"copy struct Secret[T] { value: T } fn f(s: Secret[bool], p: bool) -> Secret[bool] eff [ConstTime] { let Secret { value } = s; Secret { value: p && value } }
"#,
    );
}

/// From `realtime_recursion_through_function_values_is_rejected`.
#[test]
fn realtime_callback_that_never_calls_back() {
    accepts(
        r#"fn apply(sink f: fn() -> u64 eff [Realtime]) -> u64 eff [Realtime] { f() } fn leaf() -> u64 eff [Realtime] { 1 } fn main() -> u64 { apply(leaf) }
"#,
    );
}

/// From `generic_effect_arguments_use_their_instantiation`.
#[test]
fn generic_effect_with_secret_argument() {
    accepts(
        r#"copy struct Secret[T] { value: T } linear effect Log[T] { fn write(x: T) -> Unit; } fn f(s: Secret[u64]) -> Unit eff [ConstTime, Log[Secret[u64]]] { Log::write(s) }
"#,
    );
}

/// From `function_typed_fields_are_callable_values`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn function_field_with_capability() {
    accepts(
        r#"copy struct Holder { f: fn(f64) -> f64 eff [DetFloat] } fn run(sink h: Holder, x: f64) -> f64 eff [DetFloat] { h.f(x) }
"#,
    );
}

/// From `assignments_into_capability_function_types_are_coerced`.
#[test]
fn assignment_keeps_capability() {
    accepts(
        r#"fn apply(sink f: fn(f64) -> f64 eff [DetFloat], x: f64) -> f64 eff [DetFloat] { f(x) } fn good(x: f64) -> f64 eff [DetFloat] { x } fn also(x: f64) -> f64 eff [DetFloat] { x * 2.0 } fn main() -> f64 { let mut f: fn(f64) -> f64 eff [DetFloat] = good; f = also; apply(sink f, 1.0) }
"#,
    );
}

/// From `secret_handler_state_reaches_the_return_clause`.
#[test]
fn public_state() {
    accepts(
        r#"copy struct Secret[T] { value: T } linear effect Ask { fn ask() -> u64; } fn fine(s: Secret[bool]) -> bool eff [ConstTime] { handle Ask state flag = true in { 0 } with { return (v, flag) => flag, ask(flag, k) => k(0, false), } }
"#,
    );
}

/// From `secret_handler_state_reaches_the_return_clause`.
#[test]
fn secret_state_independent_result() {
    accepts(
        r#"copy struct Secret[T] { value: T } linear effect Ask { fn ask() -> u64; } fn fine(s: Secret[bool]) -> u64 eff [ConstTime] { handle Ask state flag = s.value in { 0 } with { return (v, flag) => v, ask(flag, k) => k(0, false), } }
"#,
    );
}
