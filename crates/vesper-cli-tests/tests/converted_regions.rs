//! Cases converted from tests/regions.rs that the Vesper test suite (tests/vesper) cannot hold.
//! Programs and expectations are the Rust test's; they run through the `vesper` binary.

mod support;
use std::{
    fs,
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// Run this suite a second time against a locally precompiled Wasm CLI.
/// Keep native and Wasm invocations mutually exclusive in qualification jobs.
fn compiler() -> std::process::Command {
    const WASM_CLI: &str = "VESPER_REGIONS_CWASM";
    let Some(module) = std::env::var_os(WASM_CLI) else {
        return support::vesper();
    };
    assert!(std::env::var_os("VESPER").is_none(), "select one CLI");
    let mut command =
        std::process::Command::new(std::env::var_os("WASMTIME_BIN").expect("WASMTIME_BIN"));
    command
        .current_dir(support::repo_root())
        .args(["run", "--allow-precompiled", "--dir"])
        .arg(std::env::temp_dir())
        .args(["--dir", "."])
        .arg(module);
    command
}

/// A scratch directory holding one program.
struct Temp(PathBuf);

impl Temp {
    fn new(source: &str) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-regions-{}-{}",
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
    let out = compiler()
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

/// Running `source` fails with `needle` on standard error.
fn fails(source: &str, needle: &str) {
    let temp = Temp::new(source);
    let out = compiler().arg("run").arg(temp.source()).output().unwrap();
    assert!(!out.status.success(), "the program ran:\n{source}");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains(needle), "expected {needle}: {stderr}");
}

/// `main` of `source` evaluates to `expected` (the program has no executable form yet).
fn evaluates(source: &str, expected: u64) {
    let temp = Temp::new(source);
    let out = compiler().arg("run").arg(temp.source()).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(
        String::from_utf8_lossy(&out.stdout).trim(),
        expected.to_string(),
        "evaluator"
    );
}

#[test]
fn region_sequence_tooling_preserves_the_declared_capability() {
    let source = r#"pub fn count(in values: RegionSeq[r, u32]) -> u64 eff [r: Region] {
    values.len()
}

pub fn main() -> u64 {
    region a {
        let mut values = a.seq[u32]();
        values.push(42u32);
        count[a: Region](in values)
    }
}
"#;
    let temp = Temp::new(source);
    let run = |command: &str, args: &[&str]| {
        let out = compiler()
            .arg(command)
            .arg(temp.source())
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{command}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    run("fmt", &["--check"]);
    let doc = run("doc", &["--json"]);
    let report: serde_json::Value = serde_json::from_str(&doc).unwrap();
    let functions = report["document"]["functions"].as_array().unwrap();
    assert_eq!(functions.len(), 2, "{doc}");
    let values = &functions[0]["parameters"][0];
    assert_eq!(values["mode"], "Affine");
    let ty = &values["ty"]["Named"];
    assert_eq!(ty[0], "RegionSeq");
    assert_eq!(ty[1][0]["Row"]["instances"][0]["label"], "$fncap:count:0");
    let interface = run(
        "emit",
        &["--emit", "interface", "--package", "@sample/sequence"],
    );
    let exports: serde_json::Value = serde_json::from_str(&interface).unwrap();
    // The current SemVer format cannot represent named lexical capabilities.
    assert_eq!(
        exports["exports"]["@sample/sequence::fn::count"]["declaration"],
        "unsupported"
    );
    assert!(!interface.contains("$region$"), "{interface}");
    assert_eq!(run("run", &[]).trim(), "1");
}

#[test]
fn region_sequence_lint_keeps_unbounded_and_linear_growth_advisory() {
    let source = r#"fn sample(n: u64) -> u64 {
    let mut values = ChunkSeq::new[u64]();
    for i in 0..n { values.push(i); }
    values.len()
}

linear struct Ticket { id: u64 }

fn tickets() -> u64 eff [Fail[RuntimeError]] {
    let mut values = ChunkSeq::new[Ticket]();
    values.push(Ticket { id: 1 });
    let n = match values.pop() {
        Option::Some(t) => { let Ticket { id } = t; id },
        Option::None => 0u64,
    };
    ChunkSeq::finish(sink values);
    n
}

fn main() -> u64 { region r { let mut a = r.seq[u64](); a.push(sample(2)); a.len() } }
"#;
    let temp = Temp::new(source);
    let out = compiler()
        .arg("lint")
        .arg(temp.source())
        .args(["--json", "--fix", "--semver-safe"])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["status"], "checked");
    assert_eq!(report["changed"], false);
    assert_eq!(report["applied_edits"], 0);
    assert_eq!(report["semver"]["classification"], "patch");
    assert_eq!(fs::read_to_string(temp.source()).unwrap(), source);
    let diagnostics = report["diagnostics"].as_array().unwrap();
    assert_eq!(diagnostics.len(), 2, "{report}");
    for (name, constructor) in [
        ("sample", "ChunkSeq::new[u64]()"),
        ("tickets", "ChunkSeq::new[Ticket]()"),
    ] {
        let warning = diagnostics.iter().find(|d| d["function"] == name).unwrap();
        assert_eq!(warning["code"], "L0204");
        assert_eq!(warning["severity"], "warn");
        assert_eq!(warning["fixable"], false);
        let start = source.find(constructor).unwrap();
        assert_eq!(warning["span"]["start"], start);
        assert_eq!(warning["span"]["end"], start + constructor.len());
    }
}

#[test]
fn region_sequence_verification_reports_the_original_constructor() {
    let source =
        "fn read(x:u64)->u64 ensures result==x {region r(8){let mut a=r.seq[u64]();a.push(x);x}}";
    let temp = Temp::new(source);
    let out = compiler()
        .arg("verify")
        .arg(temp.source())
        .args(["--json", "--check-stability"])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let report: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(report["status"], "unsupported");
    assert_eq!(report["code"], "E0719");
    let call = "r.seq[u64]()";
    let start = source.find(call).unwrap();
    assert_eq!(report["start"], start);
    assert_eq!(report["end"], start + call.len());
}

#[test]
fn region_sequence_extraction_and_verified_codegen_require_storage_proofs() {
    let source = "fn main() -> u64 { region storage(8) { let mut a = storage.seq[u64](); a.push(1u64); a.len() } }";
    let temp = Temp::new(source);
    let call = "storage.seq[u64]()";
    let start = source.find(call).unwrap();
    let location = format!("at bytes {start}..{}", start + call.len());
    for (command, options) in [
        ("emit", &["--emit", "lean"][..]),
        (
            "build",
            &[
                "--codegen",
                "verified",
                "--target",
                "x86_64-unknown-linux-gnu",
            ][..],
        ),
    ] {
        let artifact = temp.0.join(command);
        let out = compiler()
            .arg(command)
            .arg(temp.source())
            .args(options)
            .arg("-o")
            .arg(&artifact)
            .output()
            .unwrap();
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{command}");
        assert!(
            error.contains("RegionSeq") && error.contains(&location),
            "{error}"
        );
        assert!(!artifact.exists(), "{command} left a partial artifact");
    }
}

#[test]
fn region_sequence_growth_preserves_the_initialized_prefix() {
    evaluates(
        r#"fn main() -> u64 {
            region r(cap = 64) {
                let mut a = r.seq[u32]();
                a.reserve_exact(4);
                a.push(12u32);
                let mut b = r.seq[u32]();
                b.reserve_exact(4);
                a.reserve(4);
                r.used() +% (a.try_get(0).unwrap_or(0u32) :> u64)
            }
        }"#,
        76,
    );
}

#[test]
fn region_sequence_nested_generic_reserves_without_a_value() {
    evaluates(
        r#"fn work[T: mod copy]() -> u64 {
            region r(cap = 8) {
                let mut a = r.seq[T]();
                a.reserve_exact(3);
                r.used()
            }
        }
        fn nested[U: mod copy]() -> u64 { work[U]() }
        fn main() -> u64 { nested[u16]() }"#,
        6,
    );
}

#[test]
fn region_sequence_uses_declared_order_for_phantom_arguments() {
    evaluates(
        r#"fn work[Z: mod copy, A: mod copy]() -> u64 {
            region r(cap = 128) {
                let mut a = r.seq[Z]();
                a.reserve_exact(3);
                r.used()
            }
        }
        fn main() -> u64 { work[u16, u64]() }"#,
        6,
    );
}

#[test]
fn region_sequence_uses_inferred_element_layout() {
    evaluates(
        r#"fn work[T: mod copy](item: T) -> u64 {
            region r(cap = 8) {
                let mut a = r.seq[T]();
                a.reserve_exact(3);
                a.push(item);
                r.used()
            }
        }
        fn main() -> u64 { work(2u16) }"#,
        6,
    );
}

#[test]
fn region_sequence_failed_reservation_preserves_the_tip() {
    evaluates(
        r#"fn main() -> u64 {
            region r(cap = 7) {
                let mut a = r.seq[u8]();
                a.push(1u8);
                if a.try_reserve_exact(7) { 0u64 } else {
                    a.reserve_exact(6);
                    a.clear();
                    a.push(2u8);
                    r.used()
                }
            }
        }"#,
        7,
    );
}

/// From `region_dereference_requires_a_copy_payload`.
#[test]
fn deref_linear_payload() {
    rejects(
        r#"linear struct Ticket { id: u64 }
         fn main() -> u64 {
             region r(cap = 64) {
                 let ticket = r.box(Ticket { id: 42 });
                 let Ticket { id } = *ticket;
                 let Ticket { id: _ } = r.take(sink ticket);
                 id
             }
         }
"#,
        "E0793",
        "",
        "",
    );
}

/// From `region_syntax_round_trips_and_is_contextual`.
#[test]
fn zero_capacity_is_rejected() {
    rejects(
        r#"fn main() -> i64 { region r(cap = 0) { 1 } }
"#,
        "E0002",
        "region capacity must be between 1 byte and 1 GiB",
        "",
    );
}

/// From `region_syntax_round_trips_and_is_contextual`.
#[test]
fn capacity_above_1_gib_is_rejected() {
    rejects(
        r#"fn main() -> i64 { region r(2000000000) { 1 } }
"#,
        "E0002",
        "region capacity must be between 1 byte and 1 GiB",
        "",
    );
}

/// From `a_box_cannot_escape_its_block`.
#[test]
fn box_escapes_block() {
    rejects(
        r#"fn main() -> i64 { let b = region r { r.box(1) }; 0 }
"#,
        "E0791",
        "escapes its block",
        "",
    );
}

/// From `escape_is_rejected_inside_tuples_watermarks_and_closures`.
#[test]
fn escape_in_tuple() {
    rejects(
        r#"fn main() -> i64 { let p = region r { (1, r.box(2)) }; 0 }
"#,
        "E0791",
        "",
        "",
    );
}

/// From `escape_is_rejected_inside_tuples_watermarks_and_closures`.
#[test]
fn escape_watermark() {
    rejects(
        r#"fn main() -> i64 { region r { let m = r.checkpoint(); m }; 0 }
"#,
        "E0791",
        "",
        "",
    );
}

/// From `escape_is_rejected_inside_tuples_watermarks_and_closures`.
#[test]
fn escape_in_closure() {
    rejects(
        r#"fn main() -> i64 { let f = region r { || r.get(r.box(1)) }; 0 }
"#,
        "E0791",
        "",
        "",
    );
}

/// From `the_capability_is_not_nameable_after_its_block`.
#[test]
fn capability_after_block() {
    rejects(
        r#"fn main() -> i64 { let x = region r { 1 }; region q { r.box(1); 0 } }
"#,
        "E0201",
        "",
        "",
    );
}

/// From `signatures_cannot_name_a_region_they_do_not_receive`.
#[test]
fn result_names_unreceived_region() {
    rejects(
        r#"fn leak() -> RegionBox[r, i64] { 0 } fn main() -> i64 { 0 }
"#,
        "E0797",
        "",
        "",
    );
}

/// From `signatures_cannot_name_a_region_they_do_not_receive`.
#[test]
fn field_names_region() {
    rejects(
        r#"struct Holder { b: RegionBox[r, i64] } fn main() -> i64 { 0 }
"#,
        "E0797",
        "",
        "",
    );
}

/// From `signatures_cannot_name_a_region_they_do_not_receive`.
#[test]
fn tuple_result_names_region() {
    rejects(
        r#"fn main() -> (i64, Watermark[r]) { region r { (1, r.checkpoint()) } }
"#,
        "E0797",
        "",
        "",
    );
}

/// From `boxes_belong_to_their_region`.
#[test]
fn box_of_other_region() {
    rejects(
        r#"fn main() -> i64 { region a { region b { let x = a.box(1); b.get(x) } } }
"#,
        "E0792",
        "belongs to",
        "",
    );
}

/// From `boxes_belong_to_their_region`.
#[test]
fn watermark_of_other_region() {
    rejects(
        r#"fn main() -> i64 { region a { region b { let m = a.checkpoint(); b.rewind(sink m); 0 } } }
"#,
        "E0792",
        "",
        "",
    );
}

/// From `get_and_set_need_copy_payloads_and_take_needs_unique_ones`.
#[test]
fn get_linear_payload() {
    rejects(
        r#"linear struct T { v: i64 } fn main() -> i64 { region r { let b = r.box(T { v: 1 }); let T { v } = r.get(b); v } }
"#,
        "E0793",
        "",
        "",
    );
}

/// From `get_and_set_need_copy_payloads_and_take_needs_unique_ones`.
#[test]
fn set_affine_payload() {
    rejects(
        r#"affine struct A { v: i64 } fn main() -> i64 { region r { let b = r.box(A { v: 1 }); r.set(b, A { v: 2 }); 0 } }
"#,
        "E0793",
        "",
        "",
    );
}

/// From `get_and_set_need_copy_payloads_and_take_needs_unique_ones`.
#[test]
fn take_copy_payload() {
    rejects(
        r#"fn main() -> i64 { region r { let b = r.box(1); r.take(sink b) } }
"#,
        "E0794",
        "",
        "",
    );
}

/// From `affine_boxes_are_unique`.
#[test]
fn affine_box_alias() {
    rejects(
        r#"affine struct A { v: i64 } fn main() -> i64 { region r { let b = r.box(A { v: 1 }); let c = b; let A { v } = r.take(sink b); v } }
"#,
        "E0303",
        "",
        "",
    );
}

/// From `a_linear_payload_must_be_taken_before_the_region_ends`.
#[test]
fn linear_payload_not_taken() {
    rejects(
        r#"linear struct T { v: i64 } fn main() -> i64 { region r { let t = r.box(T { v: 5 }); 1 } }
"#,
        "E0302",
        "",
        "",
    );
}

/// From `rewind_is_rejected_while_a_linear_payload_is_live`.
#[test]
fn rewind_with_linear_payload() {
    rejects(
        r#"linear struct T { v: i64 } fn main() -> i64 { region r { let b = r.box(T { v: 1 }); let m = r.checkpoint(); r.rewind(sink m); let T { v } = r.take(sink b); v } }
"#,
        "E0795",
        "",
        "",
    );
}

/// From `watermarks_are_linear`.
#[test]
fn watermark_dropped() {
    rejects(
        r#"fn main() -> i64 { region r { let m = r.checkpoint(); 1 } }
"#,
        "E0302",
        "",
        "",
    );
}

/// From `watermarks_are_linear`.
#[test]
fn watermark_rewound_twice() {
    rejects(
        r#"fn main() -> i64 { region r { let m = r.checkpoint(); r.rewind(sink m); r.rewind(sink m); 1 } }
"#,
        "E0303",
        "",
        "",
    );
}

/// From `a_box_is_dead_after_a_rewind_past_its_allocation`.
#[test]
fn box_dead_after_rewind() {
    rejects(
        r#"fn main() -> i64 { region r { let m = r.checkpoint(); let t = r.box(7); r.rewind(sink m); r.get(t) } }
"#,
        "E0796",
        "",
        "",
    );
}

/// From `the_built_in_region_effect_is_reserved`.
#[test]
fn region_effect_redeclared() {
    rejects(
        r#"effect Region { fn x(); } fn main() -> i64 { region r { 0 } }
"#,
        "E0797",
        "",
        "",
    );
}

/// From `the_built_in_region_effect_is_reserved`.
#[test]
fn region_effect_handled() {
    rejects(
        r#"fn main() -> i64 { handle r: Region in { 1 } with { return x => x, } }
"#,
        "E0797",
        "",
        "",
    );
}

/// From `the_built_in_region_effect_is_reserved`.
#[test]
fn region_effect_called() {
    rejects(
        r#"fn main() -> i64 { region r { Region::box(1); 0 } }
"#,
        "E0790",
        "",
        "",
    );
}

/// From `the_built_in_region_effect_is_reserved`.
#[test]
fn unknown_region_operation() {
    rejects(
        r#"fn main() -> i64 { region r { r.frob(1); 0 } }
"#,
        "E0790",
        "",
        "",
    );
}

/// From `the_built_in_region_effect_is_reserved`.
#[test]
fn region_operation_arity() {
    rejects(
        r#"fn main() -> i64 { region r { r.box(1, 2); 0 } }
"#,
        "E0790",
        "",
        "",
    );
}

/// From `an_alias_of_a_box_from_after_the_checkpoint_dies_with_it`.
#[test]
fn alias_after_checkpoint_dies() {
    rejects(
        r#"fn main() -> i64 { region r { let m = r.checkpoint(); let a = r.box(7); let b = a; r.rewind(sink m); r.get(b) } }
"#,
        "E0796",
        "",
        "",
    );
}

/// From `malformed_region_arguments_are_rejected`.
#[test]
fn malformed_region_arguments_1() {
    rejects(
        r#"fn one[r: Region](x: i64) -> i64 { r.get(r.box(x)) }
fn two[r: Region, s: Region](x: i64) -> i64 { r.get(r.box(x)) +% s.get(s.box(x)) }
fn opens[r: Region](x: i64) -> i64 { let got = region a(64) { a.get(a.box(x)) }; got +% r.get(r.box(x)) }
fn reads[r: Region](a: i64) -> i64 { r.get(r.box(a)) }
fn main() -> i64 { region a { region s { one[a: Region, s: Region](1) } } }
"#,
        "E0799",
        "'one' takes 1 region argument, found 2",
        "",
    );
}

/// From `malformed_region_arguments_are_rejected`.
#[test]
fn malformed_region_arguments_2() {
    rejects(
        r#"fn one[r: Region](x: i64) -> i64 { r.get(r.box(x)) }
fn two[r: Region, s: Region](x: i64) -> i64 { r.get(r.box(x)) +% s.get(s.box(x)) }
fn opens[r: Region](x: i64) -> i64 { let got = region a(64) { a.get(a.box(x)) }; got +% r.get(r.box(x)) }
fn reads[r: Region](a: i64) -> i64 { r.get(r.box(a)) }
fn main() -> i64 { region a { region s { two[a: Region, a: Region](1) } } }
"#,
        "E0799",
        "region 'a' is passed for two region parameters",
        "",
    );
}

/// From `malformed_region_arguments_are_rejected`.
#[test]
fn malformed_region_arguments_3() {
    rejects(
        r#"fn one[r: Region](x: i64) -> i64 { r.get(r.box(x)) }
fn two[r: Region, s: Region](x: i64) -> i64 { r.get(r.box(x)) +% s.get(s.box(x)) }
fn opens[r: Region](x: i64) -> i64 { let got = region a(64) { a.get(a.box(x)) }; got +% r.get(r.box(x)) }
fn reads[r: Region](a: i64) -> i64 { r.get(r.box(a)) }
fn main() -> i64 { region a { region s { two[s: Region](1) } } }
"#,
        "E0799",
        "region argument 's' would be captured by 'two'",
        "",
    );
}

/// From `malformed_region_arguments_are_rejected`.
#[test]
fn malformed_region_arguments_4() {
    rejects(
        r#"fn one[r: Region](x: i64) -> i64 { r.get(r.box(x)) }
fn two[r: Region, s: Region](x: i64) -> i64 { r.get(r.box(x)) +% s.get(s.box(x)) }
fn opens[r: Region](x: i64) -> i64 { let got = region a(64) { a.get(a.box(x)) }; got +% r.get(r.box(x)) }
fn reads[r: Region](a: i64) -> i64 { r.get(r.box(a)) }
fn main() -> i64 { region a { region s { opens[a: Region](1) } } }
"#,
        "E0799",
        "region argument 'a' would be captured by 'opens'",
        "",
    );
}

/// From `malformed_region_arguments_are_rejected`.
#[test]
fn malformed_region_arguments_5() {
    rejects(
        r#"fn one[r: Region](x: i64) -> i64 { r.get(r.box(x)) }
fn two[r: Region, s: Region](x: i64) -> i64 { r.get(r.box(x)) +% s.get(s.box(x)) }
fn opens[r: Region](x: i64) -> i64 { let got = region a(64) { a.get(a.box(x)) }; got +% r.get(r.box(x)) }
fn reads[r: Region](a: i64) -> i64 { r.get(r.box(a)) }
fn main() -> i64 { region a { region s { reads[a: Region](1) } } }
"#,
        "E0799",
        "region argument 'a' would be captured by 'reads'",
        "",
    );
}

/// From `errors_inside_a_specialized_clone_point_at_the_source_once`.
#[test]
fn error_in_specialized_clone() {
    rejects(
        r#"fn bad[r: Region](x: i64) -> i64 { r.get(x) }
fn main() -> i64 { region a { bad[a: Region](1) } }
"#,
        "E0798",
        "",
        "",
    );
}

/// An explicit argument renames a row-declared region even when the
/// caller also binds a region with the formal name (#7002).
#[test]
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
        1,
    );
}

/// From `region_arguments_specialize_recursive_callees`.
#[test]
fn specialize_recursive_callee() {
    evaluates(
        r#"fn fill[r: Region](n: i64) -> i64 {
    if n == 0 { 0 } else { let cell = r.box(n); r.get(cell) +% fill(n -% 1) }
}
fn main() -> i64 { region a(4096) { fill[a: Region](3) } }
"#,
        6,
    );
}

/// From `region_bounds_are_enforced_at_run_time`.
#[test]
fn region_bound_exhausted() {
    fails(
        r#"fn main() -> i64 { region r(cap = 16) { let a = r.box(1); let b = r.box(2); let c = r.box(3); wrapping_add(r.get(a), r.get(c)) } }
"#,
        "region bound exhausted",
    );
}
