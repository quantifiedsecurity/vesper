//! #5807 (part of #5785): `pact_pass1_ast` in `@vesper/check-diagnostics`
//! builds the module the first checking pass types (conformance functions
//! and bound stubs added, conformances and bounds removed). Its canonical
//! dump must equal the dump of Rust's `pass1_module` after that module
//! crosses into Vesper (`ast_words_dump`), span for span, on every source
//! the Vesper side builds; sources outside its subset must decline.

#[path = "common/ast_words.rs"]
mod ast_words;
#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::sync::OnceLock;
use vesper::pact_frontend;

/// What `pact_pass1_dump` answers outside the subset.
const DECLINED_DUMP: &str = "declined";

/// The fewest sources the Vesper side builds and that Rust also types.
const MIN_BUILT: usize = 15;

/// The fewest sources Rust instantiates and the Vesper pass 2 reproduces.
const MIN_MONOMORPHIZED: usize = 6;

fn diagnostics_package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-check-diagnostics"))
}

fn ast_package() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-ast"))
}

fn pass1_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| diagnostics_package().entry("pact_pass1_dump", true))
}

fn mono_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| diagnostics_package().entry("pact_mono_dump", true))
}

fn computed_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| diagnostics_package().entry("pact_mono_computed_dump", true))
}

fn crossing_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| ast_package().entry("ast_words_dump", true))
}

fn identity() -> vesper_pact_binding::PackageIdentity {
    vesper_pact_binding::PackageIdentity::new(
        pact_frontend::DEFAULT_PACKAGE,
        pact_frontend::DEFAULT_VERSION,
    )
}

/// The dump of Rust's pass-1 module for `source`, after crossing, or `None`
/// when Rust has no pass-1 module (a parse error, no frontend syntax).
fn rust_dump(source: &str) -> Option<String> {
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let module = pact_frontend::probe_pass1_module(&parsed.module, &identity())?;
    Some(crossed_dump(&module))
}

/// The Vesper dump of `module` after it crosses as words.
fn crossed_dump(module: &vesper::ast::Module) -> String {
    let words = ast_words::module_words(module);
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    // The crossing entry takes the words as an `in Str` and answers with a
    // length, the desync word, then the text.
    let answer = crossing_entry().words(&bytes);
    unpack_dump(&answer)
}

/// The text of `ast_words_dump`'s answer: a byte length, a desync word, the
/// bytes eight per word.
fn unpack_dump(words: &[u64]) -> String {
    let len = words[0] as usize;
    let bytes: Vec<u8> = words[2..].iter().flat_map(|w| w.to_le_bytes()).collect();
    String::from_utf8(bytes[..len].to_vec()).expect("dump is UTF-8")
}

/// Sources whose bounded functions Rust instantiates. They avoid integer
/// arithmetic, which raises an unhandled `Fail` in Rust's check.
const MONO_SOURCES: &[&str] = &[
    "struct A { n: i64 }
     struct B { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     impl Get for B { fn get(in self) -> i64 { 7 } }
     fn read[T: Get](in v: T) -> i64 { v.get() }
     fn main() -> i64 { let x = read(A { n: 1 }); read(B { n: 2 }) }",
    "struct A { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     fn read[T: Get](in v: T) -> i64 { v.get() }
     fn twice[T: Get](in v: T) -> i64 { read(v) }
     fn main() -> i64 { twice(A { n: 3 }) }",
    "struct P { x: i64 }
     trait Bump { fn bump(inout self) -> i64; }
     impl Bump for P { fn bump(inout self) -> i64 { self.x = 1; self.x } }
     fn twice[T: Bump](inout v: T) -> i64 { v.bump(); v.bump() }
     fn main() -> i64 { let mut p = P { x: 0 }; twice(inout p) }",
    "struct P { x: i64 }
     trait Bump { fn bump(inout self) -> i64; }
     impl Bump for P { fn bump(inout self) -> i64 { self.x = 1; self.x } }
     fn once[T: Bump](inout v: T) -> i64 { (inout v).bump() }
     fn main() -> i64 { let mut p = P { x: 0 }; once(inout p) }",
    "struct A { n: i64 }
     struct B { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     impl Get for B { fn get(in self) -> i64 { self.n } }
     fn pair[T: Get, U: Get](in a: T, in b: U) -> i64 { let x = a.get(); b.get() }
     fn main() -> i64 { let x = pair(A { n: 1 }, B { n: 2 }); pair(B { n: 3 }, B { n: 4 }) }",
    "struct A { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     fn read[T: Get](in v: T) -> i64 { v.get() }
     fn main() -> i64 { let a = A { n: 1 }; let x = read(a); read(A { n: read(A { n: 3 }) }) }",
    "struct A { n: i64 }
     trait Show { fn show(in self) -> i64; }
     impl Show for A { fn show(in self) -> i64 { self.n } }
     fn pick[T: Show](in a: T, in k: i64) -> i64 { if k > 0 { a.show() } else { k } }
     fn main() -> i64 { pick(A { n: 5 }, 1) }",
    "struct P { x: i64, y: i64 }
     trait Pair { fn first(in self) -> i64; fn second(in self) -> i64; }
     impl Pair for P { fn first(in self) -> i64 { self.x } fn second(in self) -> i64 { self.y } }
     fn both[T: Pair](in v: T) -> i64 { let a = v.first(); v.second() }
     fn main() -> i64 { both(P { x: 1, y: 2 }) }",
];

const SOURCES: &[&str] = &[
    "trait Show { fn show(in self) -> i64; }
     fn describe[T: Show](in x: T) -> i64 { x.show() }
     fn main() -> i64 { 0 }",
    "struct Point { x: i64, y: i64 }
     trait Show { fn show(in self) -> i64; }
     impl Show for Point { fn show(in self) -> i64 { self.x + self.y } }
     fn main() -> i64 { let p = Point { x: 1, y: 2 }; p.show() }",
    "struct Point { x: i64, y: i64 }
     trait Show { fn show(in self) -> i64; }
     impl Show for Point { fn show(in self) -> i64 { self.x } }
     fn describe[T: Show](in x: T) -> i64 { x.show() }
     fn main() -> i64 { let p = Point { x: 1, y: 2 }; describe(p) }",
    "struct Point { x: i64, y: i64 }
     trait Pair { fn first(in self) -> i64; fn second(in self) -> i64; }
     impl Pair for Point {
         fn first(in self) -> i64 { self.x }
         fn second(in self) -> i64 { self.y }
     }
     fn sum[T: Pair](in v: T) -> i64 { v.first() + v.second() }
     fn main() -> i64 { sum(Point { x: 1, y: 2 }) }",
    "struct Point { x: i64 }
     trait Bump { fn bump(inout self) -> i64; }
     impl Bump for Point { fn bump(inout self) -> i64 { self.x = self.x + 1; self.x } }
     fn twice[T: Bump](inout v: T) -> i64 { v.bump(); v.bump() }
     fn main() -> i64 { let mut p = Point { x: 0 }; twice(inout p) }",
    "struct A { n: i64 }
     struct B { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     impl Get for B { fn get(in self) -> i64 { self.n + 1 } }
     fn read[T: Get](in v: T) -> i64 { v.get() }
     fn main() -> i64 { read(A { n: 1 }) + read(B { n: 2 }) }",
    "struct A { n: i64 }
     trait Make { fn make(in self, in n: i64) -> Self; }
     impl Make for A { fn make(in self, in n: i64) -> Self { A { n: n } } }
     fn main() -> i64 { let a = A { n: 1 }; let b = a.make(2); b.n }",
    "trait Zero { fn zero(in self) -> i64; }
     trait One { fn one(in self) -> i64; }
     fn both[T: Zero, U: One](in a: T, in b: U) -> i64 { a.zero() + b.one() }
     fn main() -> i64 { 0 }",
    "struct A { n: i64 }
     trait Get { fn get(in self) -> i64; }
     impl Get for A { fn get(in self) -> i64 { self.n } }
     fn read[T](in v: T) -> i64 where T: Get { v.get() }
     fn main() -> i64 { read(A { n: 1 }) }",
    // Models: named conformances beside a canonical one, a model alone, a
    // model of a primitive and of an instantiated generic type.
    "struct Point { x: i64, y: i64 }
     trait Score { fn score(in self) -> i64; }
     impl Score for Point { fn score(in self) -> i64 { self.x } }
     model ByY: Score for Point { fn score(in self) -> i64 { self.y } }
     fn main() -> i64 { let p = Point { x: 1, y: 2 }; use model ByY; p.score() }",
    "struct Point { x: i64, y: i64 }
     trait Score { fn score(in self) -> i64; }
     model ByX: Score for Point { fn score(in self) -> i64 { self.x } }
     model ByY: Score for Point { fn score(in self) -> i64 { self.y } }
     fn main() -> i64 { let p = Point { x: 1, y: 2 }; ByX::score(p) + ByY::score(p) }",
    "trait Show { fn show(in self) -> i64; }
     model Loud: Show for i64 { fn show(in self) -> i64 { self } }
     fn main() -> i64 { let x: i64 = 5; use model Loud; x.show() }",
    "copy struct Secret[T: mod copy] { v: T }
     trait Show { fn show(in self) -> i64; }
     model Hidden: Show for Secret[i64] { fn show(in self) -> i64 { 0 } }
     fn main() -> i64 { 0 }",
    // Outside the subset: a generic trait, an associated type, a
    // builtin trait bound, a generic conformance.
    "struct A { n: i64 }
     trait Keep[T: mod copy] { fn keep(in self) -> i64; }
     impl Keep[i64] for A { fn keep(in self) -> i64 { 0 } }
     fn main() -> i64 { 0 }",
    "struct A { n: i64 }
     trait Src { type Item: mod copy; fn get(in self) -> Self::Item; }
     impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } }
     fn main() -> i64 { 0 }",
    // Associated types: `Self::A` in an implementation, the shorthand and the
    // qualified projection in functions and `let` types, a model, two traits.
    "struct A { n: i64 }
     trait Src { type Item: mod copy; fn get(in self) -> Self::Item; }
     impl Src for A { type Item = i64; fn get(in self) -> Self::Item { self.n } }
     fn first(in a: A) -> A::Item { a.get() }
     fn main() -> i64 { let a = A { n: 1 }; let x: [A as Src]::Item = first(a); x }",
    "struct A { n: i64 }
     trait Src { type Item: mod copy; type Other: mod copy; fn get(in self) -> Self::Item; fn other(in self) -> Self::Other; }
     impl Src for A {
         type Item = i64;
         type Other = (i64, bool);
         fn get(in self) -> i64 { self.n }
         fn other(in self) -> Self::Other { (self.n, true) }
     }
     model Loud: Src for A {
         type Item = i64;
         type Other = (i64, bool);
         fn get(in self) -> Self::Item { 0 }
         fn other(in self) -> (i64, bool) { (0, false) }
     }
     fn pair(in a: A) -> A::Other { a.other() }
     fn main() -> i64 { let a = A { n: 1 }; let p = pair(a); 1 }",
    "struct A { n: i64 }
     trait Src { type Item: mod copy; fn get(in self) -> Self::Item; }
     trait Dst { type Sink: mod copy; fn put(in self) -> Self::Sink; }
     impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } }
     impl Dst for A { type Sink = bool; fn put(in self) -> Self::Sink { true } }
     fn both(in a: A) -> (A::Item, A::Sink) { (a.get(), a.put()) }
     fn main() -> i64 { 0 }",
    "fn same[T: mod copy](a: T, b: T) -> bool where T: Eq { a.eq(b) }
     fn main() -> i64 { 0 }",
    "copy struct Box[T: mod copy] { v: T }
     trait Show { fn show(in self) -> i64; }
     impl[T: mod copy] Show for Box[T] { fn show(in self) -> i64 { 1 } }
     fn main() -> i64 { 0 }",
];

#[test]
fn pass1_modules_match_rust_or_decline() {
    let mut built = 0;
    let mut declined = 0;
    let mut failures = vec![];
    for source in SOURCES {
        let vesper = pass1_entry().text(source.as_bytes());
        if vesper == DECLINED_DUMP {
            declined += 1;
            continue;
        }
        let Some(rust) = rust_dump(source) else {
            failures.push(format!(
                "Vesper built a module Rust has none for:\n{source}"
            ));
            continue;
        };
        if rust == vesper {
            built += 1;
        } else {
            let (r, v) = (
                rust.lines().collect::<Vec<_>>(),
                vesper.lines().collect::<Vec<_>>(),
            );
            let at = r
                .iter()
                .zip(&v)
                .position(|(a, b)| a != b)
                .unwrap_or(r.len().min(v.len()));
            failures.push(format!(
                "pass-1 dump differs at line {at}:\n  rust:   {:?}\n  vesper: {:?}\n{source}",
                r.get(at),
                v.get(at)
            ));
        }
    }
    eprintln!("pass 1 built {built}, declined {declined}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(built >= MIN_BUILT, "only {built} sources built");
}

/// Prefix of the plan lines `pact_mono_text` reads from source comments.
const PLAN_PREFIX: &str = "//$ ";

/// `source` with Rust's monomorphization plan appended as comment lines
/// (the clones in creation order, type arguments as plain names), and the
/// dump of the module Rust's monomorphization returns. `None` when Rust
/// does not instantiate anything or an instance needs a type this encoding
/// cannot spell.
fn with_plan(source: &str) -> Option<(String, String)> {
    use vesper::ast::Type;
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let Some((plan, module)) = pact_frontend::probe_mono_module(&parsed.module, &identity()) else {
        eprintln!("no probe");
        return None;
    };
    if plan.clones.is_empty() {
        eprintln!("no clones");
        return None;
    }
    let mut text = source.to_string();
    text.push('\n');
    for (func, bounded) in plan.check.funcs.iter().zip(&plan.check.bounded) {
        if *bounded {
            text.push_str(&format!("{PLAN_PREFIX}bounded {}\n", func.name));
        }
    }
    let index = |name: &str| plan.clones.iter().position(|(_, n)| n == name);
    let function = |name: &str| index(name).map_or(name.to_string(), |i| format!("#{i}"));
    for (origin, name) in &plan.clones {
        let (_, vars) = plan.instance_vars.iter().find(|(n, _)| n == name)?;
        let mut line = format!("{PLAN_PREFIX}clone {origin}");
        for (generic, ty) in vars {
            let Type::Named(n, args) = ty else {
                return None;
            };
            if !args.is_empty() {
                return None;
            }
            line.push_str(&format!(" {generic}={n}"));
        }
        text.push_str(&line);
        text.push('\n');
    }
    for (caller, start, end, target) in &plan.rewrites {
        text.push_str(&format!(
            "{PLAN_PREFIX}rewrite {} {start} {end} {}\n",
            function(caller),
            function(target)
        ));
    }
    Some((text, crossed_dump(&module)))
}

#[test]
fn monomorphized_modules_match_rust() {
    let mut built = 0;
    let mut failures = vec![];
    for source in SOURCES.iter().chain(MONO_SOURCES) {
        let Some((text, rust)) = with_plan(source) else {
            continue;
        };
        let vesper = mono_entry().text(text.as_bytes());
        if vesper == rust {
            built += 1;
        } else {
            let (r, v) = (
                rust.lines().collect::<Vec<_>>(),
                vesper.lines().collect::<Vec<_>>(),
            );
            let at = r
                .iter()
                .zip(&v)
                .position(|(a, b)| a != b)
                .unwrap_or(r.len().min(v.len()));
            failures.push(format!(
                "monomorphized dump differs at line {at}:\n  rust:   {:?}\n  vesper: {:?}\n{text}",
                r.get(at),
                v.get(at)
            ));
        }
    }
    eprintln!("monomorphized {built}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(built >= MIN_MONOMORPHIZED, "only {built} sources matched");
}

/// The plan computed from the typed first pass (`mono_plan_for`) instantiates
/// to Rust's module, with no plan handed over.
#[test]
fn computed_plans_match_rust() {
    let mut built = 0;
    let mut failures = vec![];
    for source in SOURCES.iter().chain(MONO_SOURCES) {
        let Some((_, rust)) = with_plan(source) else {
            continue;
        };
        let vesper = computed_entry().text(source.as_bytes());
        if vesper == rust {
            built += 1;
        } else {
            let (r, v) = (
                rust.lines().collect::<Vec<_>>(),
                vesper.lines().collect::<Vec<_>>(),
            );
            let at = r
                .iter()
                .zip(&v)
                .position(|(a, b)| a != b)
                .unwrap_or(r.len().min(v.len()));
            failures.push(format!(
                "computed dump differs at line {at} ({}):\n  rust:   {:?}\n  vesper: {:?}\n{source}",
                vesper.replace('\n', "/"),
                r.get(at),
                v.get(at)
            ));
        }
    }
    eprintln!("computed {built}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(built >= MIN_MONOMORPHIZED, "only {built} sources matched");
}

/// Sources whose bounded calls Rust's monomorphization rejects, or whose
/// plan is out of the subset, are declined, never instantiated.
#[test]
fn computed_plans_decline_what_rust_rejects() {
    const REJECTED: &[&str] = &[
        "struct A { n: i64 }
         struct B { n: i64 }
         trait Get { fn get(in self) -> i64; }
         impl Get for A { fn get(in self) -> i64 { self.n } }
         fn read[T: Get](in v: T) -> i64 { v.get() }
         fn main() -> i64 { read(B { n: 1 }) }",
        "struct A { n: i64 }
         trait Get { fn get(in self) -> i64; }
         fn read[T: Get](in v: T) -> i64 { v.get() }
         fn main() -> i64 { read(A { n: 1 }) }",
    ];
    for source in REJECTED {
        let dump = computed_entry().text(source.as_bytes());
        assert!(
            dump.starts_with(DECLINED_DUMP),
            "expected a decline, got:\n{dump}\n{source}"
        );
    }
}

/// The fewest valid sources whose second pass the Vesper checker answers clean.
const MIN_PASS2_CLEAN: usize = 6;

fn pass2_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| diagnostics_package().entry("pact_pass2_diagnostics", true))
}

/// Pass 2 of the Vesper checker, under the plan Rust made, against Rust's
/// answer for the whole module: a module Rust accepts must come back clean
/// (the clean claim is the `post-checks` decline), and one Rust rejects must
/// never be claimed clean.
#[test]
fn second_pass_matches_rust_or_declines() {
    let mut clean = 0;
    let mut failures = vec![];
    for source in SOURCES.iter().chain(MONO_SOURCES) {
        let Some((text, _)) = with_plan(source) else {
            continue;
        };
        let parsed = vesper::parser::parse(source);
        let rust = vesper::check::check(&parsed.module).diagnostics;
        let answer = pass2_entry().text(text.as_bytes());
        let claimed_clean = answer.trim() == "declined post-checks";
        if rust.is_empty() && claimed_clean {
            clean += 1;
        } else if !rust.is_empty() && (claimed_clean || answer.starts_with("ok")) {
            failures.push(format!(
                "claimed {answer:?} where Rust reports {rust:?}\n{text}"
            ));
        } else {
            eprintln!("pass 2 {answer:?} (Rust: {} diagnostics)", rust.len());
        }
    }
    eprintln!("pass 2 clean {clean}");
    assert!(failures.is_empty(), "{}", failures.join("\n\n"));
    assert!(
        clean >= MIN_PASS2_CLEAN,
        "only {clean} sources came back clean"
    );
}
