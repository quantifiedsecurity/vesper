//! Transparent type aliases in the Vesper checker (#8154, slice D of #8145,
//! manuscript Chapter 4 `type NonZeroU64 = { v: u64 | v != 0 }`).
//!
//! A use of an alias is checked as if its right-hand side were written at the
//! use (`type Pair[T] = (T, T);` makes `Pair[u64]` a pair of `u64`). Aliases
//! are resolved inside a module, across the modules of a package, and across
//! packages, and an alias of a refinement type keeps its predicate.
mod support;
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

/// The code of a type mismatch.
const MISMATCH: &str = "E0200";
/// The code of an integer literal outside its type.
const LITERAL_RANGE: &str = "E0209";
/// The code of a refinement the checker cannot prove.
const REFINEMENT_UNPROVEN: &str = "E1599";
/// The code of an ill-formed type alias.
const ALIAS_ERROR: &str = "E0221";

const MANIFEST: &str = "[package]
name = \"@vesper-test/NAME\"
version = \"0.1.0\"
edition = \"2026\"
capability_ceiling = [\"Fail\"]
";

/// A scratch directory, removed on drop.
struct Scratch {
    dir: PathBuf,
}

impl Scratch {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!(
            "vesper-checker-type-aliases-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir_all(&dir).unwrap();
        Self { dir }
    }

    /// A file of `text` at `relative`, with its directories.
    fn write(&self, relative: &str, text: &str) -> PathBuf {
        let path = self.dir.join(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path
    }

    /// A package `name` at `relative` whose `files` are `(path, text)` pairs
    /// under `src/`, and whose dependencies are `(name, path)` pairs.
    fn package(
        &self,
        relative: &str,
        name: &str,
        dependencies: &[(&str, &str)],
        files: &[(&str, &str)],
    ) -> PathBuf {
        let mut manifest = MANIFEST.replace("NAME", name);
        if !dependencies.is_empty() {
            manifest.push_str("\n[dependencies]\n");
            for (dependency, path) in dependencies {
                manifest.push_str(&format!(
                    "\"@vesper-test/{dependency}\" = {{ version = \"^0.1\", path = \"{path}\" }}\n"
                ));
            }
        }
        self.write(&format!("{relative}/Loom.toml"), &manifest);
        for (file, text) in files {
            self.write(&format!("{relative}/src/{file}"), text);
        }
        self.dir.join(relative)
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

/// `vesper check PATH --json`: whether it accepted, and the diagnostics.
fn check(path: &Path) -> (bool, Vec<Value>) {
    let out = support::vesper()
        .arg("check")
        .arg(path)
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

/// The codes of `diagnostics`, in order.
fn codes(diagnostics: &[Value]) -> Vec<&str> {
    diagnostics
        .iter()
        .map(|d| d["code"].as_str().unwrap_or("?"))
        .collect()
}

fn accepted(path: &Path) {
    let (ok, diagnostics) = check(path);
    assert!(ok && diagnostics.is_empty(), "{diagnostics:?}");
}

fn accepted_source(source: &str) {
    let scratch = Scratch::new();
    let path = scratch.write("main.ves", source);
    let (ok, diagnostics) = check(&path);
    assert!(ok && diagnostics.is_empty(), "{source}\n{diagnostics:?}");
}

fn rejected_source(source: &str, expected: &[&str]) -> Vec<Value> {
    let scratch = Scratch::new();
    let path = scratch.write("main.ves", source);
    let (ok, diagnostics) = check(&path);
    assert!(!ok, "{source}\nwas accepted");
    assert_eq!(codes(&diagnostics), expected, "{source}\n{diagnostics:?}");
    diagnostics
}

#[test]
fn a_scalar_alias_is_its_right_hand_side() {
    accepted_source(
        "type Small = u8;
fn widen(x: Small) -> u64 { 7 }
fn main() -> Small { 3 }",
    );
}

#[test]
fn a_literal_is_checked_against_the_aliased_type() {
    rejected_source(
        "type Small = u8;
fn main() -> Small { 300 }",
        &[LITERAL_RANGE],
    );
}

#[test]
fn an_alias_is_the_same_type_as_what_it_names() {
    accepted_source(
        "type Word = u64;
fn id(x: Word) -> u64 { x }
fn back(x: u64) -> Word { x }
fn main() -> u64 { id(back(5)) }",
    );
    rejected_source(
        "type Small = u8;
fn f(x: Small) -> u64 { x }
fn main() -> u64 { f(1) }",
        &[MISMATCH, MISMATCH],
    );
}

#[test]
fn a_generic_alias_takes_its_arguments() {
    accepted_source(
        "type Pair[T] = (T, T);
type Maybe[T] = Option[T];
type Id[T] = T;
type Transform[T] = fn(in T) -> T;
fn swap(p: Pair[u64]) -> Pair[u64] { let (a, b) = p; (b, a) }
fn pick(m: Maybe[u64]) -> Id[u64] {
    match m { Option::Some(v) => v, Option::None => 0 }
}
fn apply(f: Transform[u64], x: u64) -> u64 { f(x) }
fn same(x: u64) -> u64 { x }
fn main() -> u64 {
    let (a, b) = swap((1, 2));
    wrapping_add(a, wrapping_add(b, wrapping_add(pick(Option::Some(5)), apply(same, 7))))
}",
    );
}

#[test]
fn an_alias_names_other_aliases_whatever_the_order() {
    accepted_source(
        "type Grid = Pair[Pair[Word]];
type Pair[T] = (T, T);
type Word = u64;
fn first(g: Grid) -> Word { let (row, other) = g; let (a, b) = row; a }
fn main() -> Word { first(((1, 2), (3, 4))) }",
    );
}

#[test]
fn an_alias_is_a_field_and_a_local_type() {
    accepted_source(
        "type Word = u64;
type Span = (Word, Word);
struct Range { bounds: Span, step: Word }
fn width(r: Range) -> Word { let (lo, hi) = r.bounds; wrapping_sub(hi, lo) }
fn main() -> Word {
    let r: Range = Range { bounds: (2, 9), step: 1 };
    let w: Word = width(r);
    w
}",
    );
}

#[test]
fn an_alias_of_a_refinement_keeps_its_predicate() {
    let proven = "type NonZero = { n: u64 | n != 0 };
fn half(x: NonZero) -> u64 { x / 2 }
fn main() -> u64 { half(8) }";
    accepted_source(proven);
    let rows = rejected_source(
        "type NonZero = { n: u64 | n != 0 };
fn half(x: NonZero) -> u64 { x / 2 }
fn main() -> u64 { half(0) }",
        &[REFINEMENT_UNPROVEN],
    );
    assert_eq!(
        rows[0]["message"],
        "refinement does not hold for all inputs"
    );
}

#[test]
fn an_unused_alias_is_still_well_formed() {
    accepted_source(
        "type Unused[T] = (T, T);
fn main() -> u64 { 1 }",
    );
}

#[test]
fn a_cycle_of_aliases_is_rejected_even_when_unused() {
    let rows = rejected_source(
        "type A = B;
type B = A;
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(rows[0]["message"], "cycle in type alias 'A'");
    let rows = rejected_source(
        "type Loop[T] = (T, Loop[T]);
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(rows[0]["message"], "cycle in type alias 'Loop'");
}

#[test]
fn an_alias_with_a_repeated_parameter_is_rejected() {
    let rows = rejected_source(
        "type Both[T, T] = (T, T);
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "duplicate parameter in type alias 'Both'"
    );
}

#[test]
fn an_alias_may_not_share_a_name_with_another_declaration() {
    let rows = rejected_source(
        "struct Point { x: u64 }
type Point = (u64, u64);
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Point' conflicts with another declaration"
    );
    rejected_source(
        "type Word = u64;
type Word = u32;
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
}

#[test]
fn an_alias_inside_an_alias_with_the_wrong_arity_is_rejected() {
    let rows = rejected_source(
        "type Pair[T] = (T, T);
type Bad = Pair;
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Pair' expects 1 type arguments, found 0"
    );
}

#[test]
fn an_alias_used_with_the_wrong_arguments_in_a_signature_is_rejected() {
    let rows = rejected_source(
        "type Pair[T] = (T, T);
fn f(p: Pair) -> u64 { 0 }
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Pair' expects 1 type arguments, found 0"
    );
    let rows = rejected_source(
        "type Pair[T] = (T, T);
struct Holder { v: Pair[u64, u64] }
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Pair' expects 1 type arguments, found 2"
    );
    // The first fault in Rust's order is the one answered: a parameter
    // before the result.
    let rows = rejected_source(
        "type Pair[T] = (T, T);
fn g(p: Pair[u64, u64]) -> Pair[u64, u64, u64] { p }
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Pair' expects 1 type arguments, found 2"
    );
}

#[test]
fn an_alias_used_with_the_wrong_arguments_in_a_body_is_rejected() {
    let rows = rejected_source(
        "type Pair[T] = (T, T);
fn main() -> u64 {
    let p: Pair = (1, 2);
    0
}",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "type alias 'Pair' expects 1 type arguments, found 0"
    );
}

#[test]
fn an_alias_application_inside_an_alias_argument_is_validated_first() {
    let rows = rejected_source(
        "type Pair[T] = (T, T);
type Id[T] = T;
fn f(p: Id[Pair[u64, u64]]) -> u64 { 0 }
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(rows[0]["message"], "Pair expects 1 type arguments, found 2");
}

#[test]
fn an_unknown_type_in_an_alias_argument_is_rejected() {
    let rows = rejected_source(
        "type Pair[T] = (T, T);
fn f(p: Pair[Nope]) -> u64 { 0 }
fn main() -> u64 { 1 }",
        &[ALIAS_ERROR],
    );
    assert_eq!(
        rows[0]["message"],
        "unknown type 'Nope' in type alias argument"
    );
}

#[test]
fn builtin_and_module_types_are_alias_arguments() {
    accepted_source(
        "type Pair[T] = (T, T);
struct Item { n: u64 }
fn f(p: Pair[Option[u64]], q: Pair[Item], r: Pair[(u64, bool)]) -> u64 { 0 }
fn main() -> u64 { 1 }",
    );
}

#[test]
fn a_generic_parameter_hides_an_alias_of_its_name() {
    // `T` is the parameter inside `id` and `Wrapper`, the alias elsewhere.
    accepted_source(
        "type T = u8;
struct Wrapper[T] { v: T }
fn id[T](sink x: T) -> T { x }
fn unwrap[T](sink w: Wrapper[T]) -> T { let Wrapper { v } = w; v }
fn small(x: T) -> T { x }
fn main() -> T {
    let w: Wrapper[T] = Wrapper { v: 3 };
    small(id(unwrap(sink w)))
}",
    );
    // The alias still applies outside the generic: a literal past `u8`.
    rejected_source(
        "type T = u8;
fn id[T](sink x: T) -> T { x }
fn main() -> T { 300 }",
        &[LITERAL_RANGE],
    );
}

#[test]
fn aliases_of_two_modules_keep_their_own_names() {
    let scratch = Scratch::new();
    let package = scratch.package(
        "app",
        "app",
        &[],
        &[
            (
                "main.ves",
                "use self::narrow::{A};
use self::wide::{B};
fn widen(x: A) -> B { 7 }
fn main() -> B { widen(1) }",
            ),
            ("narrow.ves", "pub type A = u8;"),
            ("wide.ves", "pub type B = u64;"),
        ],
    );
    accepted(&package);
}

#[test]
fn an_alias_of_self_and_a_bound_argument_use_their_owner_scope() {
    accepted_source(
        "type Id[T] = T;
trait Example { fn compare(in self, in other: Id[Self]) -> bool; }
fn main() -> u64 { 0 }",
    );
    accepted_source(
        "type Id[X] = X;
trait Convert[A] { fn conv(in self) -> u64; }
fn f[T: Convert[Id[T]]](in x: T) -> u64 { 0 }
fn main() -> u64 { 0 }",
    );
}

#[test]
fn aliases_that_double_at_every_step_hit_the_node_limit() {
    // 2^40 nodes unfolded from forty small declarations: Rust's limit row,
    // not a hang in a later pass.
    let mut source = String::from("type D0 = u64;\n");
    for step in 1..=40 {
        source.push_str(&format!("type D{step} = (D{}, D{});\n", step - 1, step - 1));
    }
    source.push_str("fn f(in x: D40) -> u64 { 0 }\nfn main() -> u64 { 0 }");
    let rows = rejected_source(&source, &[ALIAS_ERROR]);
    assert_eq!(
        rows[0]["message"],
        "expanded type aliases exceed the node limit"
    );
}

#[test]
fn an_alias_argument_the_body_drops_leaves_nothing_behind() {
    accepted_source(
        "type Ignore[X] = u64;
type Wrap[T] = Ignore[T];
fn f(x: Wrap[u8]) -> u64 { x }
fn main() -> u64 { f(1) }",
    );
}

#[test]
fn a_hidden_alias_name_survives_the_ghost_projection() {
    accepted_source(
        "type T = u64;
fn id[T](sink x: T) -> T { x }
fn main() -> T { let ghost proof: u64 = 1; 0 }",
    );
}

#[test]
fn effect_arguments_count_toward_the_node_limit() {
    let mut source =
        String::from("effect E[A, B] { fn ping(in x: u64) -> u64; }\ntype D0 = u64;\n");
    for step in 1..=40 {
        source.push_str(&format!(
            "type D{step} = fn() -> u64 eff [E[D{}, D{}]];\n",
            step - 1,
            step - 1
        ));
    }
    source.push_str("fn f(in x: D40) -> u64 { 0 }\nfn main() -> u64 { 0 }");
    let rows = rejected_source(&source, &[ALIAS_ERROR]);
    assert_eq!(
        rows[0]["message"],
        "expanded type aliases exceed the node limit"
    );
}

#[test]
fn an_alias_names_the_storage_of_an_out_destination() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "main.ves",
        "type Word = u64;
fn init(out x: Word) { x = 1; }
fn main() -> Word { let mut x: Word; init(out x); x }",
    );
    let out = support::vesper().arg("run").arg(&path).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
}

#[test]
fn an_alias_program_runs() {
    let scratch = Scratch::new();
    let path = scratch.write(
        "main.ves",
        "type Small = u8;
type Pair[T] = (T, T);
fn sum(p: Pair[u8]) -> Small {
    let (a, b) = p;
    a +% b
}
fn main() -> Small { sum((1, 2)) }",
    );
    let out = support::vesper().arg("run").arg(&path).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
}

#[test]
fn a_public_alias_is_used_across_the_modules_of_a_package() {
    let scratch = Scratch::new();
    let package = scratch.package(
        "app",
        "app",
        &[],
        &[
            (
                "main.ves",
                "use self::units::{Meters, Pair, double};
fn main() -> Meters {
    let p: Pair[Meters] = (3, 4);
    let (a, b) = p;
    double(a)
}",
            ),
            (
                "units.ves",
                "pub type Meters = u64;
pub type Pair[T] = (T, T);
pub fn double(x: Meters) -> Meters { wrapping_mul(x, 2) }",
            ),
        ],
    );
    accepted(&package);
}

#[test]
fn an_alias_is_used_through_the_alias_of_another_module() {
    let scratch = Scratch::new();
    let package = scratch.package(
        "app",
        "app",
        &[],
        &[
            (
                "main.ves",
                "use self::base::{Word};
use self::wide::{Row};
fn total(r: Row) -> Word { let (a, b) = r; wrapping_add(a, b) }
fn main() -> Word { total((1, 2)) }",
            ),
            ("base.ves", "pub type Word = u64;"),
            (
                "wide.ves",
                "use self::base::{Word};
pub type Row = (Word, Word);",
            ),
        ],
    );
    accepted(&package);
}

#[test]
fn a_type_mismatch_through_a_module_alias_is_rejected() {
    let scratch = Scratch::new();
    let package = scratch.package(
        "app",
        "app",
        &[],
        &[
            (
                "main.ves",
                "use self::units::{Small};
fn f(x: Small) -> u64 { x }
fn main() -> u64 { f(1) }",
            ),
            ("units.ves", "pub type Small = u8;"),
        ],
    );
    let (ok, diagnostics) = check(&package);
    assert!(!ok);
    assert_eq!(codes(&diagnostics), [MISMATCH, MISMATCH], "{diagnostics:?}");
}

#[test]
fn an_alias_is_used_across_packages() {
    let scratch = Scratch::new();
    scratch.package(
        "units",
        "units",
        &[],
        &[(
            "lib.ves",
            "pub type Meters = u64;
pub type Pair[T] = (T, T);
pub fn double(x: Meters) -> Meters { wrapping_mul(x, 2) }",
        )],
    );
    let app = scratch.package(
        "app",
        "app",
        &[("units", "../units")],
        &[(
            "main.ves",
            "use @vesper-test/units::{Meters, Pair, double};
fn main() -> Meters {
    let p: Pair[Meters] = (3, 4);
    let (a, b) = p;
    double(a)
}",
        )],
    );
    accepted(&app);
}

#[test]
fn a_refinement_alias_is_proved_across_packages() {
    let scratch = Scratch::new();
    scratch.package(
        "units",
        "units",
        &[],
        &[(
            "lib.ves",
            "pub type NonZero = { n: u64 | n != 0 };
pub fn half(x: NonZero) -> u64 { x / 2 }",
        )],
    );
    let app = scratch.package(
        "app",
        "app",
        &[("units", "../units")],
        &[(
            "main.ves",
            "use @vesper-test/units::{NonZero, half};
fn main() -> u64 {
    let n: NonZero = 8;
    half(n)
}",
        )],
    );
    accepted(&app);
    fs::write(
        app.join("src/main.ves"),
        "use @vesper-test/units::{half};
fn main() -> u64 { half(0) }",
    )
    .unwrap();
    let (ok, diagnostics) = check(&app);
    assert!(!ok);
    assert_eq!(
        codes(&diagnostics),
        [REFINEMENT_UNPROVEN],
        "{diagnostics:?}"
    );
}

#[test]
fn nonzero_u64_alias_and_typed_value_enum_in_type_position() {
    accepted_source(
        "type NonZeroU64 = { v: u64 | v != 0 };
fn make(x: u64) -> Option[NonZeroU64] {
    if x == 0 { return Option::None; }
    Option::Some(x)
}
fn main() -> u64 {
    match make(7) {
        Option::Some(v) => v,
        Option::None => 0,
    }
}",
    );
    accepted_source(
        "enum OpCode: u8 { Nop = 0, Add = 1, Sub = 2 }
fn decode(op: OpCode) -> u8 { op }
fn main() -> u8 { decode(OpCode::Add) }",
    );
}
