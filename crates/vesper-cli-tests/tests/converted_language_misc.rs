//! Cases converted from the contextual name, effect, pattern, enum, loop and tuple tests that the Vesper
//! test suite (tests/vesper) cannot hold: syntax errors, item-level diagnostics and multi-file
//! packages. Programs and expectations are the Rust tests'; they run through the `vesper` binary.
//! The JIT and AOT agreement checks of those tests are dropped (the engine is the evaluator).

mod support;
use std::{
    fs,
    path::{Path, PathBuf},
    process::Output,
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The package edition every scratch manifest names.
const EDITION: &str = "2026";
/// The package version every scratch manifest names.
const VERSION: &str = "0.1.0";

/// A scratch directory that is removed when it goes out of scope.
struct Scratch(PathBuf);

impl Scratch {
    fn new(files: &[(&str, &str)]) -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-converted-language-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        for (path, text) in files {
            let path = dir.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        }
        Self(dir)
    }

    fn path(&self) -> &Path {
        &self.0
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn manifest(name: &str, dependencies: &str) -> String {
    format!(
        "[package]\nname = \"{name}\"\nversion = \"{VERSION}\"\nedition = \"{EDITION}\"\ncapability_ceiling = []\n{dependencies}"
    )
}

fn check(path: &Path) -> Output {
    support::vesper()
        .arg("check")
        .arg(path)
        .arg("--json")
        .output()
        .unwrap()
}

/// The diagnostic codes `vesper check` reports for a path, in order.
fn codes(output: &Output) -> Vec<String> {
    let text = String::from_utf8_lossy(&output.stdout);
    let diagnostics: serde_json::Value = serde_json::from_str(&text).unwrap_or_else(|e| {
        panic!(
            "invalid json ({e}): {text}{}",
            String::from_utf8_lossy(&output.stderr)
        )
    });
    diagnostics
        .as_array()
        .into_iter()
        .flatten()
        .map(|d| d["code"].as_str().unwrap().to_owned())
        .collect()
}

fn single(source: &str) -> Scratch {
    Scratch::new(&[("main.ves", source)])
}

/// `source` passes `vesper check`.
fn accepted(source: &str) {
    let scratch = single(source);
    let out = check(&scratch.path().join("main.ves"));
    assert!(
        out.status.success() && codes(&out).is_empty(),
        "{source}\n{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

/// `vesper check` reports `code` for `source`; returns every reported code.
fn rejects(source: &str, code: &str) -> Vec<String> {
    let scratch = single(source);
    let out = check(&scratch.path().join("main.ves"));
    let found = codes(&out);
    assert!(
        !out.status.success() && found.iter().any(|c| c == code),
        "expected {code} for {source}: {found:?}"
    );
    found
}

/// `source` does not parse.
fn is_syntax_error(source: &str) {
    let found = rejects(source, "E0002");
    assert!(!found.is_empty(), "{source}");
}

/// The result `vesper run` prints for a program or package path.
fn run(path: &Path) -> String {
    let out = support::vesper().arg("run").arg(path).output().unwrap();
    assert!(
        out.status.success(),
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap().trim().to_owned()
}

/// The codes for a package directory, as `vesper check` reports them.
fn package_codes(dir: &Path) -> Vec<String> {
    codes(&check(dir))
}

// ---- contextual_eff and contextual_names ----------------------------------------------------

#[test]
fn eff_without_a_row_after_a_signature_is_still_an_error() {
    is_syntax_error("fn f() -> u64 eff { 1 }");
}

#[test]
fn keywords_still_work_and_reserved_words_stay_errors() {
    accepted("effect E { fn e() -> u64; }");
    accepted("linear effect E { fn e() -> u64; }");
    for word in ["in", "match", "struct"] {
        let scratch = single(&format!("fn {word}() -> u64 {{ 1 }}"));
        let output = check(&scratch.path().join("main.ves"));
        assert!(!output.status.success(), "{word}");
        let diagnostics: Vec<serde_json::Value> = serde_json::from_slice(&output.stdout).unwrap();
        let expected = format!(
            "expected a lower-case identifier, found the keyword `{word}`, which cannot be a name"
        );
        assert!(
            diagnostics.iter().any(
                |diagnostic| diagnostic["code"] == "E0002" && diagnostic["message"] == expected
            ),
            "{word}: {diagnostics:?}"
        );
    }
}

// ---- or_patterns ---------------------------------------------------------------------------

/// From `malformed_alternatives_are_syntax_errors`.
#[test]
fn or_pattern_alternatives_need_both_sides() {
    is_syntax_error("fn f(k: u8) -> u8 { match k { 1 | => 0, _ => 1 } }");
    is_syntax_error("fn f(k: u8) -> u8 { match k { | 1 => 0, _ => 1 } }");
    is_syntax_error("fn f(k: u8) -> u8 { match k { 1 || 2 => 0, _ => 1 } }");
}

/// From `malformed_alternatives_are_syntax_errors`: without `match`, `|` stays an operator.
#[test]
fn or_outside_a_pattern_stays_an_operator() {
    accepted("fn main() -> u64 { let a: u64 = 6; match a | 1 { 7 | 8 => a | 2, _ => 0 } }");
}

/// From `a_shared_body_reports_each_diagnostic_once`.
#[test]
fn a_shared_or_pattern_body_reports_each_diagnostic_once() {
    let found = rejects(
        "fn f(k: u8) -> u64 { match k { 1 | 2 | 3 => nope, _ => 0 } } fn main() -> u64 { 0 }",
        "E0201",
    );
    assert_eq!(
        found.iter().filter(|c| *c == "E0201").count(),
        1,
        "{found:?}"
    );
}

/// From `nested_pattern_products_have_a_budget` (#6998).
#[test]
fn nested_or_pattern_products_have_a_budget() {
    let zeros = vec!["0"; 20].join(", ");
    let choices = vec!["0 | 1"; 20].join(", ");
    let source = format!("fn main() -> u64 {{ match ({zeros}) {{ ({choices}) => 7, _ => 0 }} }}");
    rejects(&source, "E0214");
}

/// From `alternatives_cannot_open_secrets_outside_const_time` (#6998).
#[test]
fn or_pattern_alternatives_reject_protected_wrappers_outside_const_time() {
    rejects(
        "copy struct Secret[T] { value: T } fn f(s: Option[Secret[u64]]) -> u64 { match s { Option::Some(Secret { value }) | Option::Some(Secret { value }) => value, Option::None => 0 } } fn main() -> u64 { 0 }",
        "E0707",
    );
}

/// From `alternatives_check_tensor_shapes_before_erasure` (#6998).
#[test]
fn or_pattern_alternatives_check_tensor_shapes_before_erasure() {
    rejects(
        "enum Shape { A(Tensor[F32, [2]]), B(Tensor[F32, [3]]) } fn select(sink value: Shape) -> Tensor[F32, [2]] { match value { Shape::A(t) | Shape::B(t) => t } } fn main() -> u64 { 0 }",
        "E0763",
    );
}

// ---- value_enums ---------------------------------------------------------------------------

/// From `value_enum_syntax_errors`.
#[test]
fn value_enum_syntax_errors() {
    is_syntax_error("enum E[T]: u8 { A }");
    is_syntax_error("enum E: u8 { A(u8) }");
    is_syntax_error("enum E: u8 { A = }");
    // An empty value enum declares nothing.
    accepted("enum E: u8 {} fn main() -> u8 { 0 }");
}

/// From `a_value_enum_may_not_share_a_type_name`.
#[test]
fn a_value_enum_may_not_share_a_type_name() {
    rejects(
        "enum Size { W, H } enum Size: u8 { W = 0 } fn main() -> u8 { 0 }",
        "E1542",
    );
}

/// From `members_are_checked_against_the_representation`: 255 + 1 does not fit `u8`.
#[test]
fn value_enum_members_are_checked_against_the_representation() {
    let scratch = single("enum E: u8 { A = 255, B } fn main() -> u8 { E::B }");
    let out = check(&scratch.path().join("main.ves"));
    assert!(!out.status.success() && !codes(&out).is_empty());
}

/// The module every cross-module value enum case imports from.
const COMMON: &str = "pub enum Class: u8 { Ld, Ldx, Alu = 4, Mask = 7 }
enum Hidden: u8 { A = 1 }
pub const LIMIT: u64 = 40;
pub const FOLDED: u64 = (4 << 3) | (5 + 3);
pub const TABLE: [u8; 3] = [1, 2, 3];
const PRIVATE: u64 = 9;
";

/// From `constants_and_value_enums_are_imported_across_modules`.
#[test]
fn constants_and_value_enums_are_imported_across_modules() {
    let scratch = Scratch::new(&[
        ("Loom.toml", &manifest("@demo/consts", "")),
        ("src/common.ves", COMMON),
        (
            "src/insn.ves",
            "use self::common::{Class, LIMIT, TABLE};
pub use self::common::Class as Op;
pub use self::common::LIMIT as MAX;
pub fn class_name(c: u8) -> u64 {
    match c & Class::Mask {
        Class::Ld => 1,
        Class::Alu => LIMIT,
        _ => widen_u64(TABLE[2]),
    }
}
pub fn direct() -> u8 { self::common::Class::Ldx }
",
        ),
        (
            "src/lib.ves",
            "pub use self::common::TABLE as T;
use self::insn::{class_name, direct, Op, MAX};
use self::common::Class as C;
fn main() -> (u64, u64, u64, u64, u8) {
    match direct() {
        C::Ldx => (class_name(12), class_name(8), class_name(3), MAX ^ widen_u64(T[0]), Op::Alu),
        _ => (0, 0, 0, 0, 0),
    }
}
",
        ),
    ]);
    assert_eq!(run(scratch.path()), "(40, 1, 3, 41, 4)");
}

/// From `private_constants_and_value_enums_stay_private`.
#[test]
fn private_constants_and_value_enums_stay_private() {
    for (lib, code) in [
        (
            "use self::common::Hidden;\nfn main() -> u8 { Hidden::A }\n",
            "E0112",
        ),
        (
            "use self::common::PRIVATE;\nfn main() -> u64 { PRIVATE }\n",
            "E0112",
        ),
        (
            "use self::common::Missing;\nfn main() -> u64 { 0 }\n",
            "E0111",
        ),
        ("fn main() -> u8 { self::common::Class::Nope }\n", "E0111"),
    ] {
        let scratch = Scratch::new(&[
            ("Loom.toml", &manifest("@demo/consts", "")),
            ("src/common.ves", COMMON),
            ("src/lib.ves", lib),
        ]);
        let found = package_codes(scratch.path());
        assert!(found.iter().any(|c| c == code), "{lib}: {found:?}");
    }
}

/// From `constants_and_value_enums_are_imported_from_dependencies`.
#[test]
fn constants_and_value_enums_are_imported_from_dependencies() {
    let dep = Scratch::new(&[
        ("Loom.toml", &manifest("@demo/consts", "")),
        ("src/lib.ves", "pub fn unused() -> u64 { 0 }\n"),
        ("src/common.ves", COMMON),
    ]);
    let app = Scratch::new(&[
        (
            "Loom.toml",
            &manifest(
                "@demo/app",
                &format!(
                    "\n[dependencies]\n\"@demo/consts\" = {{ version = \"^0.1\", path = \"{}\" }}\n",
                    dep.path().display()
                ),
            ),
        ),
        (
            "src/lib.ves",
            "use @demo/consts::common::{Class, FOLDED, LIMIT};
fn main() -> u64 {
    match @demo/consts::common::Class::Alu {
        Class::Alu => match LIMIT { FOLDED => LIMIT, _ => 0 },
        @demo/consts::common::Class::Ld => 1,
        _ => 2,
    }
}
",
        ),
    ]);
    assert_eq!(run(app.path()), "40");
}

/// From `one_enum_name_cannot_import_two_enums`.
#[test]
fn one_enum_name_cannot_import_two_enums() {
    for lib in [
        "use self::a::E;\nuse self::b::E;\nfn main() -> u64 { E::X }\n",
        "use self::a::E;\nenum E: u64 { Z }\nfn main() -> u64 { E::Z }\n",
    ] {
        let scratch = Scratch::new(&[
            ("Loom.toml", &manifest("@demo/clash", "")),
            ("src/a.ves", "pub enum E: u64 { X = 1 }\n"),
            ("src/b.ves", "pub enum E: u64 { X = 2, Y }\n"),
            ("src/lib.ves", lib),
        ]);
        let found = package_codes(scratch.path());
        assert!(found.iter().any(|c| c == "E0113"), "{lib}: {found:?}");
    }
}

/// From `untyped_members_must_be_literals` and `untyped_members_get_the_declaration_checks` (#6998).
#[test]
fn untyped_value_enum_members_enforce_literal_and_declaration_checks() {
    rejects(
        "fn f() -> u64 { 3 } enum E: _ { A = f() } fn main() -> u64 { E::A }",
        "E1541",
    );
    rejects(
        "enum E: _ { A = 1, A = 2 } fn main() -> u64 { E::A }",
        "E0100",
    );
    rejects(
        "struct E { x: u64 } enum E: _ { A = 1 } fn main() -> u64 { 0 }",
        "E1542",
    );
}

/// From `untyped_members_are_shared_across_modules` (#6998).
#[test]
fn untyped_value_enum_members_are_shared_across_modules() {
    let scratch = Scratch::new(&[
        ("Loom.toml", &manifest("@demo/untyped", "")),
        (
            "src/common.ves",
            "pub enum Helper: _ { Lookup = 1, Update, Trace = 6 }\n",
        ),
        (
            "src/other.ves",
            "use self::common::Helper;\npub fn decode(x: u8) -> u64 { match x { Helper::Update => 20, _ => 0 } }\n",
        ),
        (
            "src/lib.ves",
            "use self::common::Helper;\nuse self::other::decode;\nfn main() -> (u8, u64, u64) {\n    let tag: u8 = Helper::Lookup;\n    let hit: u64 = match 6u64 { Helper::Trace => 1, _ => 0 };\n    (tag, decode(Helper::Update), hit)\n}\n",
        ),
    ]);
    assert_eq!(run(scratch.path()), "(1, 20, 1)");
}

// ---- loops ---------------------------------------------------------------------------------

/// From `loops_pass_through_the_package_loader`: `i` in `main` stays the local, `sum` resolves to
/// `util::sum`; 10 + 21 + 100 + 3.
#[test]
fn loops_pass_through_the_package_loader() {
    let scratch = Scratch::new(&[
        (
            "Loom.toml",
            &format!(
                "[package]\nname = \"@demo/lp\"\nversion = \"{VERSION}\"\nedition = \"{EDITION}\"\n"
            ),
        ),
        (
            "src/main.ves",
            "use self::util::sum;
fn main() -> i64 {
    let i = 100;
    let mut k = 0;
    loop {
        k = wrapping_add(k, 1);
        if k == 3 {
            break;
        }
    }
    wrapping_add(wrapping_add(sum(5), sum(20)), wrapping_add(i, k))
}
",
        ),
        (
            "src/util.ves",
            "pub fn sum(n: i64) -> i64 {
    let mut t = 0;
    for i in 0..n {
        if i == 7 {
            return t;
        }
        t = wrapping_add(t, i);
    }
    t
}
",
        ),
    ]);
    assert_eq!(run(scratch.path()), "134");
}

// ---- tuple_analysis ------------------------------------------------------------------------

/// From `bounded_shapes_parameters_helpers_and_destructuring_reach_actual_checker`.
#[test]
fn bounded_tuple_shapes_are_accepted() {
    for source in [
        "fn unit()->(){()} fn one()->(i64,){(42,)} fn pair()->(i64,bool){(42,true)}",
        "fn pair(in n:i64)->(i64,i64){(n,42)} fn use_pair(in p:(i64,i64))->i64{let (a,b)=p;a} fn main()->i64{use_pair(pair(0))}",
        "fn nest(in p:(i64,i64))->((i64,i64),()){(p,())}",
        "fn f()->(i64,i64){let x=42;let x=(x,x);x}",
        "fn f()->(i64,i64){let x=42;let y={let x=true;(x,);};(x,x)}",
        "fn f(in c:bool)->(i64,i64){if c {(1,2)} else {(3,4)}}",
        "fn f(in c:bool)->(i64,i64){match c{true=>(1,2),false=>(3,4)}}",
        "fn update(inout p:(i64,i64)){} fn f()->(i64,i64){let mut p=(1,42);update(inout p);update(inout p);p}",
        "copy struct Boxed{value:(i64,i64)} fn f(in p:Boxed)->((i64,i64),){(p.value,)}",
        "copy enum Mark{Ready} fn f()->(Mark,){(Mark::Ready,)}",
        "linear struct Ticket{} fn build(sink t:Ticket)->(Ticket,i64){(t,42)} fn consume(sink p:(Ticket,i64))->i64{let (t,n)=p;let Ticket{}=t;n} fn main()->i64{consume(build(Ticket{}))}",
        "fn helper(in p:i64)->i64 eff[Fail[ArithOverflow]]{p} fn f(){(helper,helper);}",
        "fn helper(in p:(i64,i64))->(i64,i64){p} fn f()->((i64,i64),){let g=helper;(g((1,42)),)}",
        "fn f()->((i64,bool),(i64,bool)){let x=(42,true);(x,x)}",
        "fn helper(in n:i64)->i64{n} fn f()->(i64,i64){let g=helper;let x=g(42);(x,x)}",
    ] {
        accepted(source);
    }
}

/// From `tuple_semantic_errors_are_the_unchanged_real_checker_diagnostics`.
#[test]
fn tuple_semantic_errors_are_reported() {
    for (source, code) in [
        ("fn f()->(i64,i64){(true,42)}", "E0200"),
        (
            "linear struct Ticket{} fn f(sink t:Ticket)->(Ticket,Ticket){(t,t)}",
            "E0303",
        ),
        (
            "linear struct Ticket{} fn f(sink t:Ticket)->(){(42,);()}",
            "E0302",
        ),
        ("fn f()->(i64,i64){({let hidden=1;hidden},hidden)}", "E0201"),
        ("fn f()->(i64,i64){let x=1;let x=(x,true);x}", "E0200"),
    ] {
        rejects(source, code);
    }
}
