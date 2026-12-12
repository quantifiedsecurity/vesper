//! Cases converted from tests/trace_effects.rs that the Vesper test suite (tests/vesper) cannot hold.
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
            "vesper-trace-effects-{}-{}",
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

/// From `generic_and_blanket_escapes_are_rejected`.
#[test]
fn generic_function_escapes_span() {
    rejects(
        r#"fn id[T](sink x: T) -> T { x }
         fn main() -> u64 eff [Trace] { let s = id(Trace::start_span(0, "a")); Trace::emit_ok(sink s, 0); 0 }
"#,
        "E0750",
        "",
        "",
    );
}

/// From `generic_and_blanket_escapes_are_rejected`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn blanket_telemetrable_impl() {
    rejects(
        r#"impl [T] Telemetrable for T { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } }
         fn main() -> u64 { 0 }
"#,
        "E0757",
        "",
        "",
    );
}

/// From `context_rules_accept_propagation_and_reject_drops`.
#[test]
fn context_dropped_1() {
    rejects(
        r#"fn main() -> u64 eff [Trace] { let _ = Trace::current_ctx(); 0 }
"#,
        "E0753",
        "",
        "",
    );
}

/// From `context_rules_accept_propagation_and_reject_drops`.
#[test]
fn context_dropped_2() {
    rejects(
        r#"fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); 0 }
"#,
        "E0753",
        "",
        "",
    );
}

/// From `context_rules_accept_propagation_and_reject_drops`.
#[test]
fn context_dropped_3() {
    rejects(
        r#"fn main() -> u64 eff [Trace] { Trace::current_ctx(); 0 }
"#,
        "E0753",
        "",
        "",
    );
}

/// From `review_cases_spans_through_places_labels_closures_and_return_patterns`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn assignment_through_span_field() {
    rejects(
        r#"fn main() -> u64 eff [Trace] { let mut s = Trace::start_span(0, "a"); s.ctx.span_id = 99; Trace::emit_ok(sink s, 0); 0 }
"#,
        "E0751",
        "",
        "",
    );
}

/// From `review_cases_spans_through_places_labels_closures_and_return_patterns`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn closure_captures_span() {
    rejects(
        r#"fn main() -> i64 eff [Trace] {
            let s = Trace::start_span(0, "a");
            let f = ||@linear { Trace::emit_ok(sink s, 0); 0 };
            f()
        }
"#,
        "E0750",
        "",
        "",
    );
}

/// From `review_cases_spans_through_places_labels_closures_and_return_patterns`.
#[test]
fn return_pattern_destructures_span() {
    rejects(
        r#"linear effect Ask { fn ask() -> u64; }
         fn main() -> u64 eff [Trace] {
            handle Ask in { Trace::start_span(0, "a") } with {
                return ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } => ctx.span_id,
                ask(resume) => resume(1),
            }
        }
"#,
        "E0752",
        "",
        "",
    );
}

/// From `review_cases_spans_through_places_labels_closures_and_return_patterns`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn generic_impl_overlaps_named_model() {
    rejects(
        r#"copy struct Box[T: mod copy] { v: T }
         impl [T: mod copy] Telemetrable for Box[T] { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::NoAttr } }
         model Exact: Telemetrable for Box[u64] { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Count(self.v) } }
         fn main() -> u64 { 0 }
"#,
        "E0756",
        "",
        "",
    );
}

/// From `the_prelude_is_added_only_for_undeclared_beacon_names`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn own_trace_effect_declared() {
    accepts(
        r#"linear effect Trace { fn tick() -> u64; }
        fn main() -> u64 eff [Trace] { Trace::tick() }
"#,
    );
}

/// From `telemetrable_without_beacon_declarations_gets_the_trait`.
#[test]
fn telemetrable_without_beacon_declarations() {
    accepts(
        r#"copy struct P { x: u64 }
         impl Telemetrable for P { fn telemetry_attr(in self) -> TelemetryAttr { TelemetryAttr::Bytes(self.x) } }
         fn main() -> u64 eff [Trace] {
             let p = P { x: 3 };
             let s = Trace::start_span(2, "p");
             Trace::emit_attr(sink s, p.telemetry_attr());
             0
         }
"#,
    );
}

/// From `context_rules_accept_propagation_and_reject_drops`.
#[test]
fn context_propagation() {
    accepts(
        r#"fn f(sink ctx: SpanContext) -> u64 eff [Trace] { ctx.span_id }
         fn main() -> u64 eff [Trace] { let c = Trace::current_ctx(); f(c) }
"#,
    );
}

/// From `context_rules_accept_propagation_and_reject_drops`.
#[test]
fn top_level_trace_handler_starts_a_root() {
    accepts(
        r#"fn main() -> u64 {
            handle Trace in { 0 } with {
                return v => v,
                current_ctx(resume) => resume(SpanContext { trace_id_hi: 0, trace_id_lo: 1, span_id: 0, flags: 0 }),
                start_span(schema, name, resume) => resume(ActiveSpan { ctx: SpanContext { trace_id_hi: 0, trace_id_lo: 1, span_id: 1, flags: 0 }, parent_span_id: 0, start_mono_ns: 0, schema_id: schema }),
                start_child(p, schema, name, resume) => resume(ActiveSpan { ctx: p, parent_span_id: p.span_id, start_mono_ns: 0, schema_id: schema }),
                emit_ok(span, attr, resume) => { let ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } = span; resume(()) },
                emit_err(span, code, msg, resume) => { let ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } = span; resume(()) },
                emit_attr(span, attr, resume) => { let ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } = span; resume(()) },
            }
        }
"#,
    );
}

/// From `a_handler_that_swallows_a_host_span_is_reported_unclosed`.
#[test]
fn handler_may_destructure_host_span() {
    accepts(
        r#"fn swallow() -> u64 eff [Trace] {
        let parent = Trace::current_ctx();
        handle Trace in {
            let s = Trace::start_span(0, "a");
            Trace::emit_ok(sink s, 1);
            0
        } with {
            return v => v,
            current_ctx(resume) => resume(parent),
            start_span(schema, name, resume) => resume(Trace::start_child(parent, schema, name)),
            start_child(p, schema, name, resume) => resume(Trace::start_child(p, schema, name)),
            emit_ok(span, attr, resume) => {
                let ActiveSpan { ctx, parent_span_id, start_mono_ns, schema_id } = span;
                resume(())
            },
            emit_err(span, code, msg, resume) => { Trace::emit_err(sink span, code, msg); resume(()) },
            emit_attr(span, attr, resume) => { Trace::emit_attr(sink span, attr); resume(()) },
        }
    }
    fn main() -> u64 eff [Trace] { swallow() }
"#,
    );
}

/// From `review_cases_spans_through_places_labels_closures_and_return_patterns`.
#[test]
// Declined by the Rust-free vesper until the engine lands (#2922); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]
fn labeled_trace_capability() {
    accepts(
        r#"fn main() -> u64 eff [t: Trace] { let s = t.start_span(0, "a"); t.emit_ok(sink s, 0); 0 }
"#,
    );
}
