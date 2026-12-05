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
const MIN_BUILT: usize = 8;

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

fn crossing_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| ast_package().entry("ast_words_dump", true))
}

/// The dump of Rust's pass-1 module for `source`, after crossing, or `None`
/// when Rust has no pass-1 module (a parse error, no frontend syntax).
fn rust_dump(source: &str) -> Option<String> {
    let parsed = vesper::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        return None;
    }
    let identity = vesper_pact_binding::PackageIdentity::new(
        pact_frontend::DEFAULT_PACKAGE,
        pact_frontend::DEFAULT_VERSION,
    );
    let module = pact_frontend::probe_pass1_module(&parsed.module, &identity)?;
    let words = ast_words::module_words(&module);
    let bytes: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    // The crossing entry takes the words as an `in Str` and answers with a
    // length, the desync word, then the text.
    let answer = crossing_entry().words(&bytes);
    Some(unpack_dump(&answer))
}

/// The text of `ast_words_dump`'s answer: a byte length, a desync word, the
/// bytes eight per word.
fn unpack_dump(words: &[u64]) -> String {
    let len = words[0] as usize;
    let bytes: Vec<u8> = words[2..].iter().flat_map(|w| w.to_le_bytes()).collect();
    String::from_utf8(bytes[..len].to_vec()).expect("dump is UTF-8")
}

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
    // Outside the subset: a generic trait, an associated type, a model, a
    // builtin trait bound, a generic conformance.
    "struct A { n: i64 }
     trait Keep[T: mod copy] { fn keep(in self) -> i64; }
     impl Keep[i64] for A { fn keep(in self) -> i64 { 0 } }
     fn main() -> i64 { 0 }",
    "struct A { n: i64 }
     trait Src { type Item: mod copy; fn get(in self) -> Self::Item; }
     impl Src for A { type Item = i64; fn get(in self) -> i64 { self.n } }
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
