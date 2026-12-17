mod support;

use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};
struct Fixture {
    dir: PathBuf,
    path: PathBuf,
}
impl Fixture {
    fn new(source: &str) -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "vesper-lint-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let path = dir.join("source.ves");
        fs::write(&path, source).unwrap();
        Self { dir, path }
    }
    fn run(&self, args: &[&str]) -> Output {
        let mut c = support::vesper();
        c.arg("lint").arg(&self.path);
        c.args(args);
        c.output().unwrap()
    }
    fn json(&self, args: &[&str]) -> Value {
        let output = self.run(args);
        assert!(
            output.status.success(),
            "stderr={} stdout={}",
            String::from_utf8_lossy(&output.stderr),
            String::from_utf8_lossy(&output.stdout)
        );
        serde_json::from_slice(&output.stdout).unwrap()
    }
    fn text(&self) -> String {
        fs::read_to_string(&self.path).unwrap()
    }
}
impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}
fn findings(report: &Value, code: &str) -> Vec<Value> {
    report["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["code"] == code)
        .cloned()
        .collect()
}
fn check(path: &Path) {
    let output = support::vesper()
        .arg("check")
        .arg(path)
        .arg("--json")
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stdout)
    );
}
#[test]
fn field_shorthand_fixes_local_names_and_preserves_comments() {
    let source = "copy struct Pair { a: u64, b: u64 }
fn main() -> u64 {
    let a: u64 = 40;
    let b: u64 = 2;
    let p = Pair { a: a, b: /* keep */ b };
    wrapping_add(p.a, p.b)
}";
    let f = Fixture::new(source);
    let found = findings(&f.json(&["--json"]), "L0104");
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["fixable"], true);
    let report = f.json(&["--fix", "--semver-safe", "--json"]);
    assert_eq!(findings(&report, "L0623").len(), 1);
    assert_eq!(report["applied_edits"], 2);
    assert_eq!(
        f.text(),
        source
            .replace("a: a,", "a,")
            .replace("wrapping_add(p.a, p.b)", "p.a +% p.b")
    );
    assert!(findings(&f.json(&["--json"]), "L0104").is_empty());
    check(&f.path);
}

#[test]
fn field_shorthand_fix_keeps_an_unmapped_effect_row() {
    let source = "effect A { fn a(); }
effect B { fn b(); }
effect alias PairEffects = [A, B];
copy struct Pair { a: u64 }
fn main() -> u64 eff [PairEffects] {
    let a: u64 = 42;
    Pair { a: a }.a
}";
    let f = Fixture::new(source);
    let before = f.json(&["--json"]);
    assert_eq!(before["status"], "checked");
    assert_eq!(before["skipped"], serde_json::json!([]));
    assert_eq!(findings(&before, "L0104").len(), 1);
    let unused = findings(&before, "L0102");
    assert_eq!(unused.len(), 2);
    assert!(unused.iter().all(|finding| finding["fixable"] == false));
    let alias_start = source.rfind("PairEffects").unwrap();
    for (finding, name) in unused.iter().zip(["A", "B"]) {
        assert_eq!(finding["detail"]["effect"]["name"], name);
        assert_eq!(
            finding["span"],
            serde_json::json!({"start":alias_start, "end":alias_start + "PairEffects".len()})
        );
    }
    let after = f.json(&["--fix", "--json"]);
    assert_eq!(after["applied_edits"], 1);
    assert_eq!(f.text(), source.replace("Pair { a: a }", "Pair { a }"));
    check(&f.path);
}

#[test]
fn equal_length_alias_expansion_keeps_callers_and_shared_declarations_intact() {
    let source = "effect A { fn a(); } effect B { fn b(); }
effect alias Empty = [];
effect /* comment */ alias Both = [A, B];
fn helper() eff [Empty, Both] {}
fn main() eff [A, B] { helper() }";
    let f = Fixture::new(source);
    let report = f.json(&["--fix", "--json"]);
    assert_eq!(report["status"], "checked");
    assert_eq!(report["skipped"], serde_json::json!([]));
    let unused = findings(&report, "L0102");
    assert_eq!(unused.len(), 2, "{report}");
    assert!(
        unused
            .iter()
            .all(|d| d["function"] == "helper" && d["fixable"] == false)
    );
    assert_eq!(report["changed"], false);
    assert_eq!(f.text(), source);
}

#[test]
fn region_sequence_reads_and_writes_use_their_own_brand() {
    let f = Fixture::new(
        r#"fn inspect(in work: RegionSeq[r, u32]) -> u64 eff [r: Region, spare: Region] {
    work.len()
}
fn append(inout work: RegionSeq[r, u32]) -> bool eff [r: Region] {
    work.push(42u32);
    true
}
fn main() -> u64 { 0u64 }"#,
    );
    let report = f.json(&["--json"]);
    assert_eq!(report["status"], "checked");
    let unused = findings(&report, "L0102");
    assert_eq!(unused.len(), 1, "{report}");
    assert_eq!(unused[0]["detail"]["effect"]["label"], "spare");
    assert!(findings(&report, "L0204").is_empty());
}

#[test]
fn unused_effects_fix_rechecks_disappears_and_is_semver_compatible() {
    let source = "effect Audit { fn event(); }\nfn identity(x: u64) -> u64 eff [/* keep */ Audit] { x }\nfn main() -> u64 eff [Audit] { identity(42) }\n";
    let f = Fixture::new(source);
    let report = f.json(&["--json"]);
    assert_eq!(findings(&report, "L0102").len(), 2);
    assert_eq!(f.text(), source);
    let fixed = f.json(&["--fix", "--semver-safe", "--json"]);
    assert_eq!(fixed["changed"], true);
    assert!(fixed["applied_edits"].as_u64().unwrap() > 0);
    assert!(f.text().contains("/* keep */"));
    check(&f.path);
    let run = support::vesper().arg("run").arg(&f.path).output().unwrap();
    assert!(
        run.status.success(),
        "{}",
        String::from_utf8_lossy(&run.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    assert_eq!(f.json(&["--fix", "--json"])["changed"], false);
}
#[test]
fn direct_and_transitive_performed_effects_remain() {
    let f = Fixture::new(
        "linear effect Clock { fn tick() -> u64; } effect Spare { fn idle(); }\nfn leaf() -> u64 eff [Clock, Spare] { Clock::tick() }\nfn middle() -> u64 eff [Clock, Spare] { leaf() }\nfn main() -> u64 eff [Clock, Spare] { middle() }\n",
    );
    let before = f.json(&["--json"]);
    let unused = findings(&before, "L0102");
    assert_eq!(unused.len(), 3);
    assert!(
        unused
            .iter()
            .all(|d| d["detail"]["effect"]["name"] == "Spare")
    );
    f.json(&["--fix", "--semver-safe", "--json"]);
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    assert_eq!(f.text().matches("eff [Clock").count(), 3);
    check(&f.path);
}
#[test]
fn generic_instances_and_capability_labels_are_preserved() {
    let source = "effect Mark[T: mod copy] { fn touch(in value: T); }\nfn generic[T: mod copy](in value: T) eff [Mark[T]] { Mark::touch(in value); }\nfn main() eff [left: Mark[u64], right: Mark[u64], Mark[u32]] { left.touch(1); generic[u64](2); }\n";
    let f = Fixture::new(source);
    let r = f.json(&["--json"]);
    assert_eq!(r["status"], "checked");
    assert_eq!(r["skipped"], serde_json::json!([]));
    let unused = findings(&r, "L0102");
    assert_eq!(unused.len(), 1, "{r}");
    assert_eq!(unused[0]["detail"]["effect"]["args"][0]["Named"][0], "u32");
    f.json(&["--fix", "--json"]);
    let next = f.json(&["--json"]);
    assert_eq!(next["skipped"], serde_json::json!([]));
    assert!(findings(&next, "L0102").is_empty());
    assert!(f.text().contains("left: Mark[u64], right: Mark[u64]"));
    check(&f.path);
}
#[test]
fn semver_safe_locks_public_named_effects_and_contracts_private_rows() {
    let source = "effect E { fn act(); } pub fn main() eff [local: E] { }";
    let f = Fixture::new(source);
    let report = f.json(&["--json", "--fix", "--semver-safe"]);
    assert_eq!(report["semver"]["classification"], "patch");
    assert_eq!(report["changed"], false);
    let unused = findings(&report, "L0102");
    assert_eq!(unused.len(), 1);
    assert_eq!(unused[0]["fixable"], false);
    assert_eq!(unused[0]["detail"]["effect"]["label"], "local");
    assert_eq!(f.text(), source);
    assert_eq!(f.json(&["--fix", "--json"])["changed"], true);
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    let private = Fixture::new(&source.replace("pub fn", "fn"));
    let fixed = private.json(&["--fix", "--semver-safe", "--json"]);
    assert_eq!(fixed["changed"], true);
    assert_eq!(fixed["semver"]["classification"], "patch");
    assert!(findings(&private.json(&["--json"]), "L0102").is_empty());
    check(&private.path);
}
#[test]
fn handlers_closures_indirect_open_rows_and_recursion_discharge_unused_effects() {
    let compact = |text: &str| text.split_whitespace().collect::<String>();
    let cases = [
        "effect E { fn ask() -> u64; } effect Spare { fn no(); } fn main() -> u64 eff [Spare] { handle E in { E::ask() } with { return x => x, ask(k) => 42, } }",
        "effect Spare { fn no(); } fn main() -> u64 eff [Spare] { let f = || -> u64 { 42 }; f() }",
        "effect Spare { fn no(); } fn invoke(in f: fn@copy() -> u64) -> u64 eff [Spare] { f() }",
        "effect Spare { fn no(); } fn open[r: eff]() eff [Spare | r] { }",
        "effect Spare { fn no(); } fn recur() eff [Spare] { recur() }",
    ];
    for source in cases {
        let f = Fixture::new(source);
        let r = f.json(&["--json"]);
        assert_eq!(r["status"], "checked");
        assert_eq!(r["skipped"], serde_json::json!([]));
        let unused = findings(&r, "L0102");
        assert_eq!(unused.len(), 1, "{r}");
        assert_eq!(unused[0]["detail"]["effect"]["name"], "Spare");
        assert_eq!(f.json(&["--fix", "--json"])["changed"], true);
        check(&f.path);
        assert_eq!(
            compact(&f.text()),
            compact(&source.replace("eff [Spare]", "").replace("Spare | r", "r"))
        );
        assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    }
    let source = "effect E { fn ask() -> u64; } fn opaque() -> u64 { handle E in { E::ask() } with { return x=>x, ask(k)=>42, } } fn unused() eff [E] {}";
    let f = Fixture::new(source);
    let fixed = f.json(&["--fix", "--json"]);
    assert_eq!(fixed["changed"], true);
    let unused = findings(&fixed, "L0102");
    assert_eq!(unused.len(), 1);
    assert_eq!(unused[0]["function"], "unused");
    assert_eq!(compact(&f.text()), compact(&source.replace("eff [E]", "")));
    check(&f.path);
}
#[test]
fn checked_projection_accesses_include_callee_selectors_and_shadowed_locals() {
    let source = "copy struct Pair { left: u64, right: u64 }\nfn write_left(inout p.{left}: Pair) { p.left = 7; }\nfn update(inout p: Pair) { write_left(inout p); let p = 0; p; }\n";
    let f = Fixture::new(source);
    let r = f.json(&["--json"]);
    let projection = findings(&r, "L0101");
    assert_eq!(projection.len(), 1, "{r}");
    assert_eq!(projection[0]["function"], "update");
    assert_eq!(
        projection[0]["detail"]["mutable_paths"],
        serde_json::json!([["left"]])
    );
    assert_eq!(projection[0]["fixable"], true);
    assert_eq!(
        f.json(&["--fix", "--semver-safe", "--json"])["changed"],
        true
    );
    assert_eq!(
        f.text(),
        source.replace("update(inout p:", "update(inout p.{left}:")
    );
    check(&f.path);
    assert!(findings(&f.json(&["--json"]), "L0101").is_empty());
}
#[test]
fn projection_read_siblings_and_whole_root_calls_are_not_guessed() {
    let f = Fixture::new(
        "copy struct Pair { left: u64, right: u64 } fn change(inout p: Pair) { p.left = p.right; } fn whole(in p: Pair) {} fn broad(inout p: Pair) { whole(in p); p.left=1; }",
    );
    let r = f.json(&["--json"]);
    let d = findings(&r, "L0101");
    assert_eq!(d.len(), 1, "{r}");
    assert_eq!(d[0]["function"], "change");
    assert_eq!(d[0]["detail"]["read_paths"], serde_json::json!([["right"]]));
}
#[test]
fn arithmetic_effects_and_linear_cleanup_are_not_removed() {
    let source = "linear struct Ticket { value: u64 } effect Spare { fn no(); } fn consume(sink t: Ticket) -> u64 eff [Spare] { let Ticket { value } = t; value } fn add(x:u64,y:u64) -> u64 eff [Fail[ArithOverflow], Spare] { x+y }";
    let f = Fixture::new(source);
    let r = f.json(&["--json"]);
    let d = findings(&r, "L0102");
    assert_eq!(d.len(), 2, "{r}");
    assert!(d.iter().all(|f| f["detail"]["effect"]["name"] == "Spare"));
    f.json(&["--fix", "--semver-safe", "--json"]);
    check(&f.path);
    assert!(f.text().contains("Fail[ArithOverflow]"));
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    let bad = "linear struct Ticket { value:u64 } effect Spare {fn no();} fn leak(sink t:Ticket) eff [Spare] { }";
    let f = Fixture::new(bad);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("E030"));
    assert_eq!(f.text(), bad);
}
#[test]
fn malformed_mismatched_instances_and_bounded_reads_never_replace_input() {
    for source in [
        "fn broken( {",
        "effect Mark[T: mod copy] {fn touch(in x:T);} fn wrong() eff [Mark[u32]] { Mark::touch[u64](1); }",
    ] {
        let f = Fixture::new(source);
        assert!(!f.run(&["--fix", "--json"]).status.success());
        assert_eq!(f.text(), source);
    }
    let source = " ".repeat(262145);
    let f = Fixture::new(&source);
    assert!(!f.run(&["--fix", "--json"]).status.success());
    assert_eq!(f.text(), source);
    let source = format!(
        "fn deep() -> u64 {{ {}1{} }}",
        "(".repeat(33),
        ")".repeat(33)
    );
    let f = Fixture::new(&source);
    assert!(!f.run(&["--fix", "--json"]).status.success());
    assert_eq!(f.text(), source);
}
#[test]
fn token_edits_preserve_comments_and_remove_only_unused_instances() {
    let source = "linear effect Kept { fn value() -> u64; } effect Spare {fn no();} fn main()->u64 eff [/* before */ Spare /* after */, // keep line\n Kept, /* middle */ Spare] { Kept::value() }";
    // Identical unnamed declarations remain distinct source entries. Both are
    // removable here because neither is performed.
    let f = Fixture::new(source);
    f.json(&["--fix", "--json"]);
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    let source = "linear effect Kept { fn value() -> u64; } effect A {fn no();} effect B {fn no();} fn main()->u64 eff [/* before */ A /* after */, // keep line\n Kept, /* middle */ B,] { Kept::value() }";
    let f = Fixture::new(source);
    f.json(&["--fix", "--json"]);
    let after = f.text();
    for comment in [
        "/* before */",
        "/* after */",
        "// keep line",
        "/* middle */",
    ] {
        assert!(after.contains(comment));
    }
    check(&f.path);
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
}
#[test]
fn help_options_and_no_partial_temporary_files() {
    let out = support::vesper().args(["lint", "--help"]).output().unwrap();
    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("--semver-safe"));
    let f = Fixture::new("effect E{fn no();} fn main() eff[E]{}");
    assert!(!f.run(&["--semver-safe"]).status.success());
    assert!(!f.run(&["--unknown"]).status.success());
    assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 1);
}
#[test]
#[cfg(unix)]
fn symlink_and_readonly_failures_preserve_sources() {
    let source = "effect E{fn no();} fn main() eff[E]{}";
    let f = Fixture::new(source);
    let link = f.dir.join("link.ves");
    std::os::unix::fs::symlink(&f.path, &link).unwrap();
    let o = support::vesper()
        .arg("lint")
        .arg(&link)
        .args(["--fix", "--json"])
        .output()
        .unwrap();
    assert!(!o.status.success());
    assert_eq!(f.text(), source);
    let mut permission = fs::metadata(&f.path).unwrap().permissions();
    permission.set_readonly(true);
    fs::set_permissions(&f.path, permission).unwrap();
    assert!(!f.run(&["--fix", "--json"]).status.success());
    assert_eq!(f.text(), source);
    assert_eq!(fs::read_dir(&f.dir).unwrap().count(), 2);
}

#[test]
fn elseif_unary_and_result_type_recursion_are_bounded_before_parse() {
    let chain = format!("fn main()->u64{{ {}1 }}", "if true {0} else ".repeat(65));
    let f = Fixture::new(&chain);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("conditional limit"));
    assert_eq!(f.text(), chain);
    let unary = format!("fn main()->bool{{ {}true }}", "!".repeat(257));
    let f = Fixture::new(&unary);
    assert!(!f.run(&["--fix", "--json"]).status.success());
    assert_eq!(f.text(), unary);
    let arrows = format!("fn main()->{}u64;", "fn()->".repeat(65));
    let f = Fixture::new(&arrows);
    assert!(!f.run(&["--fix", "--json"]).status.success());
    assert_eq!(f.text(), arrows);
}

#[test]
fn compact_nominal_expansion_dags_are_refused_before_checking() {
    let mut source = "copy struct N0 { value:u64 }\n".to_owned();
    for i in 1..25 {
        source.push_str(&format!(
            "copy struct N{i} {{ left:N{}, right:N{} }}\n",
            i - 1,
            i - 1
        ));
    }
    source.push_str("effect E{fn no();} fn main() eff[E]{}");
    assert!(source.len() < 2000);
    let f = Fixture::new(&source);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("nominal expansion budget"));
    assert_eq!(f.text(), source);
    let source = "copy struct Recursive[T] { child:Recursive[T] } fn main() {}";
    let f = Fixture::new(source);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("recursive nominal"));
    assert_eq!(f.text(), source);
}
#[test]
fn proved_total_checked_arithmetic_does_not_keep_unused_failure_authority() {
    let f = Fixture::new("fn main()->u64 eff[Fail[ArithOverflow]]{1+2}");
    let before = f.json(&["--json"]);
    assert_eq!(findings(&before, "L0102").len(), 1);
    f.json(&["--fix", "--semver-safe", "--json"]);
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    check(&f.path);
}

#[test]
fn generic_nominal_dag_budget_and_small_instantiations_are_distinguished() {
    let small = "copy struct Leaf[T:mod copy]{value:T} copy struct Pair[T:mod copy]{left:Leaf[T],right:Leaf[T]} fn inspect(in p:Pair[u64]){}";
    let f = Fixture::new(small);
    assert_eq!(f.json(&["--json"])["status"], "checked");
    let mut source = "copy struct G0[T:mod copy]{value:T}\n".to_owned();
    for i in 1..22 {
        source.push_str(&format!(
            "copy struct G{i}[T:mod copy]{{left:G{}[T],right:G{}[T]}}\n",
            i - 1,
            i - 1
        ));
    }
    source.push_str("fn main(){}");
    let f = Fixture::new(&source);
    let output = f.run(&["--json", "--fix"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("nominal expansion budget"));
    assert_eq!(f.text(), source);
}

#[test]
fn result_propagation_retains_the_actual_checked_error_instance() {
    let source = "fn propagate(r:Result[u64,u32])->u64 eff[Fail[u32],Fail[u64]]{r?}";
    let f = Fixture::new(source);
    let before = f.json(&["--json"]);
    let unused = findings(&before, "L0102");
    assert_eq!(unused.len(), 1, "{before}");
    assert_eq!(unused[0]["detail"]["effect"]["args"][0]["Named"][0], "u64");
    f.json(&["--fix", "--semver-safe", "--json"]);
    assert!(f.text().contains("Fail[u32]"));
    assert!(!f.text().contains("Fail[u64]"));
    assert!(findings(&f.json(&["--json"]), "L0102").is_empty());
    check(&f.path);
}

#[test]
fn inferred_type_doubling_and_brace_reset_expression_chains_fail_before_checking() {
    let nested = format!(
        "fn dup[T:mod copy](in x:T)->(T,T){{(x,x)}} fn main(){{{}0{};}}",
        "dup(".repeat(25),
        ")".repeat(25)
    );
    let f = Fixture::new(&nested);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("duplicating generic"));
    assert_eq!(f.text(), nested);
    let mut tuple = "fn main(){let x=0;".to_owned();
    for _ in 0..25 {
        tuple.push_str("let x=(x,x);");
    }
    tuple.push('}');
    let f = Fixture::new(&tuple);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("composite tuple"));
    assert_eq!(f.text(), tuple);
    let chain = format!("fn main()->u64{{1{}}}", "+{1}".repeat(300));
    let f = Fixture::new(&chain);
    let o = f.run(&["--fix", "--json"]);
    assert!(!o.status.success());
    assert!(String::from_utf8_lossy(&o.stdout).contains("recursive-expression token"));
    assert_eq!(f.text(), chain);
    let single = format!(
        "fn identity[T:mod copy](in x:T)->T{{x}} fn main()->u64{{{}0{}}}",
        "identity(".repeat(25),
        ")".repeat(25)
    );
    let f = Fixture::new(&single);
    assert_eq!(f.json(&["--json"])["status"], "checked");
}

#[test]
fn result_construction_is_supported_only_with_explicit_closed_types() {
    let supported =
        "effect Spare{fn no();} fn result()->Result[u64,u32] eff[Spare]{Result::Ok[u64,u32](42)}";
    let f = Fixture::new(supported);
    assert_eq!(findings(&f.json(&["--json"]), "L0102").len(), 1);
    f.json(&["--fix", "--semver-safe", "--json"]);
    check(&f.path);
    let unsupported = "fn result()->Result[u64,u32]{Result::Ok(42)}";
    let f = Fixture::new(unsupported);
    let output = f.run(&["--fix", "--json"]);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stdout).contains("explicit closed type arguments"));
    assert_eq!(f.text(), unsupported);
}

const EXPLICIT_POLICY_FILE: &str = "policy.toml";

fn configured(fixture: &Fixture, policy: &str, args: &[&str]) -> Output {
    // Explicit policy tests remain standalone even if the supplied TOML
    // contains package metadata. Manifest discovery has its own fixtures.
    let config = fixture.dir.join(EXPLICIT_POLICY_FILE);
    fs::write(&config, policy).unwrap();
    support::vesper()
        .arg("lint")
        .arg(&fixture.path)
        .arg("--config")
        .arg(&config)
        .args(args)
        .output()
        .unwrap()
}
fn policy_report(output: &Output) -> Value {
    // from_slice rejects a second JSON object or any trailing non-whitespace.
    serde_json::from_slice(&output.stdout).unwrap_or_else(|e| {
        panic!(
            "{e}: {} / {}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    })
}
const POLICY_SOURCE: &str = "effect Audit {fn event();} fn main()->u64 eff[Audit]{42}";
const PROJECTION_POLICY_SOURCE: &str = "copy struct Pair{left:u64,right:u64} effect Audit{fn event();} fn update(inout p:Pair) eff[Audit]{p.left=p.right;}";
#[test]
fn file_policy_snapshot_distinguishes_an_empty_config_and_hashes_exact_bytes() {
    let fixture = Fixture::new(POLICY_SOURCE);
    let path = fixture.dir.join("policy λ.toml");
    for config in [
        "",
        "# λ\r\n[lints.vesper]\r\nunused_effect_capability='warn'\r\n",
    ] {
        fs::write(&path, config).unwrap();
        let output = support::vesper()
            .arg("lint")
            .arg(&fixture.path)
            .arg("--config")
            .arg(&path)
            .arg("--json")
            .output()
            .unwrap();
        assert!(output.status.success(), "{output:?}");
        let report = policy_report(&output);
        assert_eq!(
            report["policy"]["provenance"],
            serde_json::json!({
                "kind": "explicit",
                "path": path,
                "bytes": config.len(),
                "blake3": blake3::hash(config.as_bytes()).to_hex().to_string()
            })
        );
        assert_eq!(fs::read(&path).unwrap(), config.as_bytes());
    }
}

#[test]
fn explicit_warn_and_deny_report_severity_provenance_and_exactly_one_outcome() {
    let f = Fixture::new(POLICY_SOURCE);
    let config = "[package]\nname='example'\n[lints.vesper]\nunused_effect_capability='warn'\n";
    let out = configured(&f, config, &["--json"]);
    assert!(out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "checked");
    assert_eq!(r["diagnostics"][0]["severity"], "warn");
    assert_eq!(r["policy"]["provenance"]["kind"], "explicit");
    assert_eq!(r["policy"]["provenance"]["bytes"], config.len());
    assert_eq!(
        r["policy"]["provenance"]["blake3"],
        blake3::hash(config.as_bytes()).to_hex().to_string()
    );
    assert_eq!(
        r["policy"]["provenance"]["path"],
        serde_json::json!(f.dir.join(EXPLICIT_POLICY_FILE))
    );
    let out = configured(
        &f,
        "[lints.vesper]\nunused_effect_capability='deny'",
        &["--json"],
    );
    assert!(!out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "denied");
    assert_eq!(r["outcome"]["remaining_denied"], 1);
    assert_eq!(r["diagnostics"][0]["severity"], "deny");
    assert_eq!(r["changed"], false);
    assert_eq!(f.text(), POLICY_SOURCE);
}
#[test]
fn allowed_findings_are_suppressed_before_fix_selection() {
    let f = Fixture::new(POLICY_SOURCE);
    let out = configured(
        &f,
        "[lints.vesper]\nunused_effect_capability='allow'",
        &["--fix", "--json"],
    );
    assert!(out.status.success());
    let r = policy_report(&out);
    assert!(r["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(r["outcome"]["suppressed"], 1);
    assert_eq!(r["applied_edits"], 0);
    assert_eq!(r["changed"], false);
    assert_eq!(f.text(), POLICY_SOURCE);
    let f = Fixture::new(PROJECTION_POLICY_SOURCE);
    let out = configured(
        &f,
        "[lints.vesper]\nunused_effect_capability='deny'\noverbroad_inout_projection='allow'",
        &["--fix", "--semver-safe", "--json"],
    );
    assert!(out.status.success());
    let r = policy_report(&out);
    assert!(findings(&r, "L0101").is_empty());
    assert_eq!(r["outcome"]["suppressed"], 1);
    assert_eq!(r["changed"], true);
    assert!(f.text().contains("inout p:Pair"));
    check(&f.path);
}
#[test]
fn configured_fix_clears_unused_deny_and_rolls_back_if_another_deny_remains() {
    let f = Fixture::new(POLICY_SOURCE);
    let out = configured(
        &f,
        "[lints.vesper]\nunused_effect_capability='deny'",
        &["--fix", "--semver-safe", "--json"],
    );
    assert!(out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "checked");
    assert_eq!(r["changed"], true);
    assert_eq!(r["outcome"]["remaining_denied"], 0);
    check(&f.path);
    let run = support::vesper().arg("run").arg(&f.path).output().unwrap();
    assert!(run.status.success());
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "42");
    let f = Fixture::new(PROJECTION_POLICY_SOURCE);
    let mixed =
        "[lints.vesper]\nunused_effect_capability='warn'\noverbroad_inout_projection='deny'";
    let initial = configured(&f, mixed, &["--json"]);
    assert!(!initial.status.success());
    let report = policy_report(&initial);
    assert_eq!(report["status"], "denied");
    assert_eq!(report["outcome"]["remaining_denied"], 1);
    assert_eq!(findings(&report, "L0102")[0]["fixable"], true);
    assert_eq!(findings(&report, "L0101")[0]["fixable"], false);
    let out = configured(&f, mixed, &["--fix", "--semver-safe", "--json"]);
    assert!(!out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "invalid");
    assert_eq!(
        r["error"],
        "denied or unavailable lint prevents source replacement"
    );
    assert_eq!(f.text(), PROJECTION_POLICY_SOURCE);
    assert_eq!(policy_report(&configured(&f, mixed, &["--json"])), report);
    check(&f.path);
}
#[test]
fn future_rules_are_explicitly_unavailable_and_unsupported_guarantees_preserve_source() {
    let f = Fixture::new(POLICY_SOURCE);
    let config = "[lints.vesper]\ndemote_alloc_to_region='warn'\noverly_restrictive_mode='warn'\nmissed_fip_opportunity='allow'";
    let out = configured(&f, config, &["--json"]);
    assert!(out.status.success());
    let r = policy_report(&out);
    let unavailable = r["policy"]["unavailable"].as_array().unwrap();
    assert_eq!(unavailable.len(), 3);
    assert!(
        unavailable
            .iter()
            .all(|r| r["available"] == false && r["configured"] == true)
    );
    assert_eq!(r["policy"]["plugin_packs_supported"], false);
    assert_eq!(r["diagnostics"].as_array().unwrap().len(), 1);
    let out = configured(
        &f,
        "[lints.vesper]\ndemote_alloc_to_region='deny'",
        &["--fix", "--json"],
    );
    assert!(!out.status.success());
    let denied = policy_report(&out);
    assert_eq!(denied["status"], "denied");
    assert_eq!(
        denied["outcome"]["unavailable_denied_rules"],
        serde_json::json!(["demote_alloc_to_region"])
    );
    assert_eq!(denied["changed"], false);
    assert_eq!(f.text(), POLICY_SOURCE);
    let out = configured(
        &f,
        "[lints.plugins]\n'@vesper-game/ignis-lints'={version='1',fuel_limit=100}",
        &["--fix", "--json"],
    );
    assert!(!out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "invalid");
    assert!(
        r["error"]
            .as_str()
            .unwrap()
            .contains("plugin packs are unsupported")
    );
    assert_eq!(f.text(), POLICY_SOURCE);
}
#[test]
fn invalid_and_deep_hostile_policy_never_changes_source() {
    let f = Fixture::new(POLICY_SOURCE);
    for config in [
        "[lints.vesper]\nnot_a_lint='warn'",
        "[lints.vesper]\nunused_effect_capability=true",
        "[lints.vesper]\nunused_effect_capability='warn'\nunused_effect_capability='deny'",
        "[lints]\nunknown={}",
        "[lints.vesper]\nunused_effect_capability='WARN'",
    ] {
        let out = configured(&f, config, &["--fix", "--json"]);
        assert!(!out.status.success(), "{config}");
        assert_eq!(policy_report(&out)["status"], "invalid");
        assert_eq!(f.text(), POLICY_SOURCE);
    }
    for config in [
        format!("x={}1{}", "[".repeat(80), "]".repeat(80)),
        format!("[{}x]\ny=1", "a.".repeat(80)),
        format!("[[{}x]]\ny=1", "a.".repeat(80)),
        format!("{}x=1", "a.".repeat(80)),
        " ".repeat(65537),
    ] {
        let out = configured(&f, &config, &["--fix", "--json"]);
        assert!(!out.status.success());
        assert_eq!(policy_report(&out)["status"], "invalid");
        assert_eq!(f.text(), POLICY_SOURCE);
    }
}
#[test]
fn quoted_multiline_policy_contents_and_unrelated_sections_are_supported() {
    let f = Fixture::new(POLICY_SOURCE);
    let config = r#####"# [ { . fake syntax
[package]
name = "policy-case"
notes = """fake [lints.plugins]
[[a.b.c.d.e.f.g.h.i.j.k.l.m.n.o.p.q.r.s]]
{ [ \" quoted \" ] }
"""
literal = '''# [ { . text } ]'''
["lints"."vesper"]
"unused_effect_capability" = 'allow'
"#####;
    let out = configured(&f, config, &["--fix", "--json"]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
    let r = policy_report(&out);
    assert_eq!(r["changed"], false);
    assert!(r["diagnostics"].as_array().unwrap().is_empty());
    assert_eq!(f.text(), POLICY_SOURCE);
}

#[test]
fn empty_string_constructor_keeps_the_caller_in_checked_lint() {
    let f = Fixture::new("pub fn blank() -> String { String::new() }\n");
    let report = f.json(&["--json"]);
    assert_eq!(report["status"], "checked");
    assert_eq!(report["skipped"], serde_json::json!([]));
}

#[test]
fn explicit_target_checks_directory_imports_in_the_package_graph() {
    const TARGET: &str = "x86_64-unknown-linux-gnu";
    const IMPORTER: &str = "use self::helper::answer;\npub fn read() -> u64 { answer() }\n";
    let fixture = Fixture::new(IMPORTER);
    let src = fixture.dir.join("src");
    fs::create_dir(&src).unwrap();
    let importer = src.join("lib.ves");
    fs::rename(&fixture.path, &importer).unwrap();
    fs::write(src.join("helper.ves"), "pub fn answer() -> u64 { 42 }\n").unwrap();
    fs::write(
        fixture.dir.join("Loom.toml"),
        "[package]\nname = \"@test/lint-target\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    let output = support::vesper()
        .arg("lint")
        .arg(&fixture.dir)
        .args(["--target", TARGET, "--json"])
        .output()
        .unwrap();
    assert!(output.status.success(), "{output:?}");
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["changed_files"], 0);
    assert_eq!(report["files"].as_array().unwrap().len(), 2);
    assert_eq!(fs::read_to_string(importer).unwrap(), IMPORTER);
}

#[test]
fn discovers_package_policy_and_rejects_invalid_manifest() {
    let f = Fixture::new(POLICY_SOURCE);
    fs::write(
        f.dir.join("Loom.toml"),
        "[lints.vesper]\nunused_effect_capability='deny'",
    )
    .unwrap();
    let out = f.run(&["--json"]);
    assert!(!out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "denied");
    assert_eq!(r["diagnostics"][0]["severity"], "deny");
    assert_eq!(r["policy"]["provenance"]["kind"], "discovered");
    fs::write(f.dir.join("Loom.toml"), "invalid {{{}").unwrap();
    let out = f.run(&["--json"]);
    assert!(!out.status.success());
    assert_eq!(policy_report(&out)["status"], "invalid");
    let out = f.run(&["--config", "--json"]);
    assert!(!out.status.success());
    let out = f.run(&["--config", "missing.toml", "--json"]);
    assert!(!out.status.success());
    assert_eq!(policy_report(&out)["status"], "invalid");
    assert_eq!(f.text(), POLICY_SOURCE);
}
#[test]
fn nearest_manifest_applies_to_file_and_package_and_explicit_config_wins() {
    let f = Fixture::new(POLICY_SOURCE);
    fs::write(
        f.dir.join("Loom.toml"),
        "[lints.vesper]\nunused_effect_capability='deny'\n",
    )
    .unwrap();
    let nested = f.dir.join("nested");
    fs::create_dir(&nested).unwrap();
    fs::write(
        nested.join("Loom.toml"),
        "[lints.vesper]\nunused_effect_capability='allow'\n",
    )
    .unwrap();
    let source = nested.join("nested.ves");
    fs::write(&source, POLICY_SOURCE).unwrap();
    for path in [&source, &nested] {
        let out = support::vesper()
            .current_dir(&f.dir)
            .arg("lint")
            .arg(path.strip_prefix(&f.dir).unwrap())
            .arg("--json")
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        );
        let report: Value = serde_json::from_slice(&out.stdout).unwrap();
        let report = if path == &nested {
            &report["files"][0]["report"]
        } else {
            &report
        };
        assert_eq!(report["policy"]["provenance"]["kind"], "discovered");
        assert_eq!(report["status"], "checked");
        assert_eq!(report["skipped"], serde_json::json!([]));
        assert_eq!(report["outcome"]["suppressed"], 1);
        assert!(findings(report, "L0102").is_empty());
    }
    let out = support::vesper()
        .arg("lint")
        .arg(&source)
        .arg("--json")
        .arg("--config")
        .arg(f.dir.join("Loom.toml"))
        .output()
        .unwrap();
    assert!(!out.status.success());
    let report = policy_report(&out);
    assert_eq!(report["status"], "denied");
    assert_eq!(report["policy"]["provenance"]["kind"], "explicit");
}
#[test]
fn denied_rule_cannot_pass_on_conservatively_skipped_source_analysis() {
    let handled = Fixture::new(
        "effect E{fn ask()->u64;} fn main()->u64{handle E in{E::ask()}with{return x=>x,ask(k)=>42,}}",
    );
    let deny = "[lints.vesper]\nunused_effect_capability='deny'";
    let checked = configured(&handled, deny, &["--json"]);
    assert!(checked.status.success());
    let report = policy_report(&checked);
    assert_eq!(report["status"], "checked");
    assert_eq!(report["skipped"], serde_json::json!([]));
    assert!(findings(&report, "L0102").is_empty());
    // Operation-local generic parameters are opaque to the effect solver.
    let source = "effect Ask { fn ask[T: mod copy](); } fn main() eff [Ask] { Ask::ask(); }";
    let f = Fixture::new(source);
    let out = configured(&f, deny, &["--json"]);
    assert!(!out.status.success());
    let r = policy_report(&out);
    assert_eq!(r["status"], "denied");
    assert_eq!(r["outcome"]["remaining_denied"], 0);
    assert_eq!(
        r["skipped"],
        serde_json::json!([{"function":"main", "reason":"operation-local generics/outgoing effects"}])
    );
    assert_eq!(
        r["outcome"]["unavailable_denied_rules"],
        serde_json::json!(["unused_effect_capability"])
    );
    assert_eq!(f.text(), source);
}
#[test]
fn denied_rule_reports_unanalyzed_generated_trait_implementation_bodies() {
    let source = "effect Audit{fn event();} copy struct Item{} trait Score{fn score(in self)->u64 eff[Audit];} impl Score for Item{fn score(in self)->u64 eff[Audit]{1}} fn main()->u64{0}";
    let f = Fixture::new(source);
    let default = f.json(&["--json"]);
    assert_eq!(default["status"], "partial");
    assert_eq!(default["skipped"].as_array().unwrap().len(), 1);
    assert!(
        default["skipped"][0]["reason"]
            .as_str()
            .unwrap()
            .contains("typed lowering declined")
    );
    assert_eq!(default["outcome"]["excluded_generated_bodies"], 1);
    let generated = "fn score(in self)->u64 eff[Audit]{1}";
    let start = source.find(generated).unwrap();
    assert_eq!(
        default["outcome"]["excluded_generated_spans"],
        serde_json::json!([{"start": start, "end": start + generated.len()}])
    );
    for rule in ["unused_effect_capability", "overbroad_inout_projection"] {
        let out = configured(
            &f,
            &format!("[lints.vesper]\n{rule}='deny'"),
            &["--json", "--fix"],
        );
        assert!(!out.status.success());
        let r = policy_report(&out);
        assert_eq!(r["status"], "denied");
        assert_eq!(r["outcome"]["excluded_generated_bodies"], 1);
        assert_eq!(
            r["outcome"]["unavailable_denied_rules"],
            serde_json::json!([rule])
        );
        assert_eq!(r["changed"], false);
        assert_eq!(f.text(), source);
    }
}
#[test]
#[cfg(unix)]
fn explicit_policy_rejects_symlink_and_directory_without_source_changes() {
    let f = Fixture::new(POLICY_SOURCE);
    let config = f.dir.join(EXPLICIT_POLICY_FILE);
    fs::write(&config, "[lints.vesper]\nunused_effect_capability='allow'").unwrap();
    let link = f.dir.join("link.toml");
    std::os::unix::fs::symlink(&config, &link).unwrap();
    for path in [&link, &f.dir] {
        let out = support::vesper()
            .arg("lint")
            .arg(&f.path)
            .arg("--config")
            .arg(path)
            .args(["--fix", "--json"])
            .output()
            .unwrap();
        assert!(!out.status.success());
        assert_eq!(policy_report(&out)["status"], "invalid");
        assert_eq!(f.text(), POLICY_SOURCE);
    }
}
