//! Source Strata regions on every backend (design §15, wave eight lane 8):
//! the evaluator, the native JIT and AOT executables built with `vesper
//! build` agree on region programs with aggregate payloads, on the bytes a
//! region charges (`vesper.region.accounting/1`) and on run-time faults;
//! escape attempts are rejected with the existing diagnostics; and the Lean
//! model of the region rules (`lean/StrataRegions.lean`) checks.
//!
//! The Lean theorems are about the model of the rules, not about the Rust
//! checker or the backends; the backend agreement here is tested on these
//! programs only.
mod support;
use std::path::PathBuf;
use std::process::Command;
use std::sync::atomic::{AtomicU64, Ordering};

struct Temp(PathBuf);
impl Temp {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-regions-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        std::fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }
}
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

// ----- the Lean model --------------------------------------------------------

const NAMESPACE: &str = "Vesper.StrataRegions";
const STANDARD_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];
const KEY_THEOREMS: [&str; 177] = [
    "cut_extend",
    "cut_invariant",
    "site_agrees",
    "close_agrees",
    "scans_agree",
    "rust_rewind_safe",
    "rust_reaches",
    "clear_union",
    "reads_union",
    "flow_split",
    "flow_cons",
    "flow_direct",
    "flow_at",
    "flow_safe",
    "flow_reaches",
    "mark_code_eq",
    "typed_steps_eq",
    "typed_decisions",
    "typed_safe",
    "typed_reaches",
    "table_last",
    "table_height",
    "table_position",
    "table_index",
    "table_active",
    "inactive_rows",
    "table_fresh",
    "table_projects",
    "table_missing",
    "interval_visit",
    "table_decides",
    "table_safe",
    "table_reaches",
    "decision_agrees",
    "decision_safe",
    "withOwners_check",
    "cover_with_owners",
    "scoped_history",
    "scoped_all_covers",
    "scoped_check",
    "cell_has_owner",
    "held_visible",
    "linear_shape",
    "spent_clear",
    "shadow_clear",
    "exchange_held",
    "transfer_pending",
    "transfer_keeps",
    "transfer_tracked",
    "alloc_tracked",
    "take_tracked",
    "at_boundary",
    "performs_tracked",
    "owner_detected",
    "stage_live_iff",
    "owners_agree",
    "owners_exhausted",
    "performs_region",
    "argument_at",
    "argument_in_call",
    "publication_site",
    "performs_prepend",
    "scoped_trace",
    "scoped_covers",
    "scoped_reachable_covered",
    "scoped_rewind_safe",
    "locations_agree",
    "writesAt_sites",
    "cover_from_parts",
    "balance_live",
    "balance_edges",
    "source_writes",
    "source_roots",
    "balanced_covers",
    "balanced_rewind_safe",
    "balanced_reachable_covered",
    "crossing_takes",
    "resolve_last",
    "resolve_direct",
    "resolve_origin",
    "resolve_iff",
    "source_live",
    "source_agreement",
    "source_projects",
    "source_reachable_covered",
    "source_rewind_safe",
    "rust_reports",
    "walk_free",
    "walk_reports",
    "typed_use",
    "capture_shape_hit",
    "closure_read_covered",
    "selected_bindings",
    "components_bind",
    "matched_batch",
    "matched_components_safe",
    "free_hit_eq",
    "report_dead_eq",
    "sites_observe_eq",
    "visit_eq",
    "two_pass_eq",
    "visitors_agree",
    "lexical_rewind_safe",
    "published_cold",
    "channel_carries",
    "observed_store",
    "published_store",
    "observe_eq",
    "effects_project",
    "checked_scan_eq",
    "checked_projects",
    "checked_reachable_covered",
    "checked_block_preserves",
    "cover_from_roots",
    "summary_reaches",
    "branded_iff",
    "mutableAt_iff",
    "channel_branded",
    "capture_classified",
    "held_brand",
    "unbranded_retained",
    "typed_origin_safe",
    "typed_batch_safe",
    "reading_cold",
    "classified_types",
    "typed_roots",
    "typed_covers",
    "typed_reachable_covered",
    "typed_interval_safe",
    "interval_scan_eq",
    "interval_rewind_safe",
    "bindCut_perm",
    "shadow_rows_eq",
    "pending_rows_eq",
    "bind_rows_eq",
    "bind_rows_sound",
    "report_iff_free",
    "reads_covered",
    "aliases_produce",
    "aliases_report",
    "flow_scan_eq",
    "run_flow_projects",
    "flow_covers",
    "flow_reachable_covered",
    "flow_rewind_safe",
    "plain_empty",
    "classify_sound",
    "classify_bindings_sound",
    "plan_sound",
    "accepts_scan",
    "accepts_iff_checkCut",
    "reachable_covered",
    "accepted_block_safe",
    "origin_sound",
    "bindCut_sound",
    "scanCut_sound",
    "write_scan_sound",
    "no_new_obligations",
    "compileCut_covers",
    "checked_rewind",
    "checkCut_sound",
    "age_retained",
    "rewind_safety",
    "rewind_preserves_linear",
    "young_root_rejected",
    "take_consumes",
    "set_cannot_retain_young",
    "rename_preserves_cut",
    "soundness",
    "lexical_lifetimes",
    "never_wrong",
    "escape_freedom",
    "dangling_reads_the_next_region",
    "escaping_box_rejected",
    "cross_region_rejected",
    "nested_typed",
    "nested_runs",
];

fn model() -> PathBuf {
    support::repo_root().join("lean/StrataRegions.lean")
}

fn strip_comments(source: &str) -> String {
    let mut out = String::new();
    let mut depth = 0usize;
    let mut chars = source.chars().peekable();
    while let Some(c) = chars.next() {
        match (c, chars.peek()) {
            ('/', Some('-')) => {
                chars.next();
                depth += 1;
            }
            ('-', Some('/')) if depth > 0 => {
                chars.next();
                depth -= 1;
            }
            ('-', Some('-')) if depth == 0 => {
                for c in chars.by_ref() {
                    if c == '\n' {
                        out.push('\n');
                        break;
                    }
                }
            }
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

#[test]
fn lean_model_has_no_escape_hatches() {
    let source = std::fs::read_to_string(model()).expect("read lean/StrataRegions.lean");
    let code = strip_comments(&source);
    for word in [
        "sorry",
        "admit",
        "axiom",
        "native_decide",
        "implemented_by",
        "extern",
    ] {
        assert!(
            !code
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .any(|w| w == word),
            "lean/StrataRegions.lean uses `{word}`"
        );
    }
    for theorem in KEY_THEOREMS {
        assert!(
            code.contains(&format!("theorem {theorem}")),
            "missing theorem {theorem}"
        );
    }
}

fn check_fixture(path: &std::path::Path, source: &str, rejection: &str) -> bool {
    std::fs::write(path, source).unwrap();
    let out = support::vesper()
        .arg("check")
        .arg(path)
        .arg("--json")
        .output()
        .unwrap();
    let rows: Vec<serde_json::Value> = serde_json::from_slice(&out.stdout)
        .unwrap_or_else(|e| panic!("{source}: {e}: {}", String::from_utf8_lossy(&out.stderr)));
    let accepted = out.status.success();
    assert_eq!(accepted, rows.is_empty(), "{source}: {rows:?}");
    assert!(
        rows.iter().all(|row| row["code"] == rejection),
        "{source}: {rows:?}"
    );
    accepted
}

// A whole move frees the name for rebinding and discharges the local
// at scope exit. The owner itself is linear even when its payload is a
// product. Test both decisions against the same erased ownership row.
fn check_owner_guards(temp: &Temp, proof: &mut String) {
    const EXHAUSTION: &str = "E0302";
    const PRODUCT_PATTERN: &str = "(T { v: a }, T { v: b })";
    const PRODUCT: &str = "(.pair .empty (.pair .empty .empty))";
    let mut case = 0;
    for (allocation, pattern, payload) in [
        ("r.ref(T { v: 1 })", "T { v: a }", ".empty"),
        ("r.slice(T { v: 1 }, T { v: 2 })", PRODUCT_PATTERN, PRODUCT),
        ("r.slots(T { v: 1 }, T { v: 2 })", PRODUCT_PATTERN, PRODUCT),
    ] {
        let consume = format!("let {pattern} = r.take(sink owner);");
        for (take, paths) in [("", "[]"), (consume.as_str(), "[[]]")] {
            for (shadow, guard) in [
                ("", "row.spent"),
                ("let owner = 5;", "canBind row.name [row]"),
            ] {
                let source = format!(
                    "linear struct T {{ v: i64 }}\nfn main() -> i64 {{ region r {{ \
                     let owner = {allocation}; {take} {shadow} 42 }} }}"
                );
                let path = temp.0.join(format!("owner{case}.ves"));
                let accepted = check_fixture(&path, &source, EXHAUSTION);
                assert_eq!(accepted, !take.is_empty(), "{source}");
                proof.push_str(&format!(
                    "example : (let row : OwnerRow := ⟨0, .storage 0 true {payload}, {paths}⟩; \
                     {guard}) = {accepted} := rfl\n"
                ));
                case += 1;
            }
        }
    }
}

/// Check the compiler's answer against the kernel-reduced scan, including
/// both possible ages of the same alias. The fixture identifiers in Lean
/// are keep = 0, x = 1, y = 2 and i = 3. Only reads of those names can
/// carry handles across the rewind.
#[test]
fn continuation_scan_matches_checker() {
    const REWIND_ESCAPE: &str = "E0796";
    let Some(lean) = std::env::var_os("VESPER_LEAN") else {
        eprintln!("set VESPER_LEAN to compare continuation verdicts");
        return;
    };
    let temp = Temp::new();
    let mut proof = std::fs::read_to_string(model()).unwrap();
    proof.push_str(&format!("\nopen {NAMESPACE}\n"));
    let mut case = 0;
    for (tail, uses) in [
        ("r.get(x)", "(.name 1)"),
        ("r.get(y)", "(.name 2)"),
        ("r.get(keep)", "(.name 0)"),
        (
            "let x = keep; r.get(x)",
            "(.both (.name 0) (.scope [1] (.name 1)))",
        ),
        (
            "let x = y; r.get(x)",
            "(.both (.name 2) (.scope [1] (.name 1)))",
        ),
        (
            "let (x, y) = (keep, x); r.get(y)",
            "(.both (.both (.name 0) (.name 1)) (.scope [1,2] (.name 2)))",
        ),
        (
            "if true { r.get(keep) } else { r.get(x) }",
            "(.choice (.name 0) (.name 1))",
        ),
        (
            "if true { let y = keep; r.get(y) } else { r.get(keep) }",
            "(.choice (.both (.name 0) (.scope [2] (.name 2))) (.name 0))",
        ),
        ("let f = || r.get(y); f()", "(.scope [] (.name 2))"),
        ("let f = |x: i64| x; f(42)", "(.scope [1] (.name 1))"),
        (
            "for i in 0..1 { let _ = r.get(y); } 42",
            "(.loop (.scope [3] (.name 2)))",
        ),
        (
            "for y in 0..1 { let _ = y; } 42",
            "(.loop (.scope [2] (.name 2)))",
        ),
    ] {
        for (binding, id) in [("keep", 0), ("x", 1)] {
            let program = format!(
                "fn main() -> i64 {{ region r {{ let keep = r.box(7); let m = r.checkpoint(); \
                 let x = r.ref(42); let y = {binding}; r.rewind(sink m); {tail} }} }}"
            );
            let path = temp.0.join(format!("continuation{case}.ves"));
            let accepted = check_fixture(&path, &program, REWIND_ESCAPE);
            proof.push_str(&format!(
                "-- {program}\nexample : Flow.scan (fun _ => false) \
                 (.stmt .allocate [(1, .branded)] (.stmt .skip [(2, .alias {id})] \
                 (.rewind {uses} .empty .empty .empty))) = {accepted} := rfl\n"
            ));
            case += 1;
        }
    }
    check_owner_guards(&temp, &mut proof);
    let audit = temp.0.join("ContinuationAudit.lean");
    std::fs::write(&audit, proof).unwrap();
    let out = Command::new(lean).arg(audit).output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// With `VESPER_LEAN` set (as in CI), compile the model with the pinned
/// Lean and check that every key theorem depends on the standard axioms at
/// most.
#[test]
fn lean_model_checks_with_standard_axioms_only() {
    let Some(lean) = std::env::var_os("VESPER_LEAN") else {
        eprintln!("Lean model check skipped: set VESPER_LEAN to the pinned Lean");
        return;
    };
    let temp = Temp::new();
    let mut source = std::fs::read_to_string(model()).unwrap();
    for theorem in KEY_THEOREMS {
        source.push_str(&format!("\n#print axioms {NAMESPACE}.{theorem}"));
    }
    let file = temp.0.join("StrataRegionsAudit.lean");
    std::fs::write(&file, source).unwrap();
    let out = Command::new(lean).arg(&file).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(!stdout.contains("warning"), "{stdout}");
    for theorem in KEY_THEOREMS {
        let line = stdout
            .lines()
            .find(|l| l.starts_with(&format!("'{NAMESPACE}.{theorem}'")))
            .unwrap_or_else(|| panic!("no axiom report for {theorem}:\n{stdout}"));
        if let Some((_, list)) = line.split_once("axioms: [") {
            for axiom in list.trim_end_matches(']').split(',').map(str::trim) {
                assert!(
                    STANDARD_AXIOMS.contains(&axiom),
                    "{theorem} depends on {axiom}"
                );
            }
        } else {
            assert!(line.ends_with("does not depend on any axioms"), "{line}");
        }
    }
}
