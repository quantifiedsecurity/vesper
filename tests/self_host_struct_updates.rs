//! Struct updates (`C { a: 1, ..base }`) in the Vesper checker
//! (`@vesper/check-diagnostics`, #7033): every diagnostic, in order, equals
//! `check::check`'s over programs that update structs, valid and not. A source
//! the chain declines is reported, and fails the test where its case says it must answer.

#[path = "common/check_harness.rs"]
mod check_harness;

use check_harness::*;
use std::sync::OnceLock;

fn entry() -> &'static Entry {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| {
        PACKAGE
            .get_or_init(|| Package::load("packages/vesper-check-lower-input"))
            .entry("checked_all_packed", true)
    })
}

/// The first byte of a packed answer: rows, or a decline with its reason.
const FIELDS_TAG: u8 = b'F';
const DECLINED_TAG: u8 = b'X';

/// What `checked_all` answers for `source`: `Ok(bytes)` of the rows in the
/// hybrid's encoding, or `Err(reason)`.
fn vesper(source: &str) -> Result<Vec<u8>, String> {
    let words = entry().words(source.as_bytes());
    let len = words[0] as usize;
    let mut bytes: Vec<u8> = words[1..].iter().flat_map(|w| w.to_le_bytes()).collect();
    bytes.truncate(len);
    match bytes.split_first() {
        Some((&FIELDS_TAG, rest)) => Ok(rest.to_vec()),
        Some((&DECLINED_TAG, rest)) => Err(String::from_utf8_lossy(rest).into_owned()),
        _ => panic!("no tag: {bytes:?}"),
    }
}

/// Rust's diagnostics in the encoding of `push_diag_fields`.
fn rust(source: &str) -> (Vec<u8>, usize) {
    let parsed = vesper::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let ds = vesper::check::check(&parsed.module).diagnostics;
    let push_u64 = |buf: &mut Vec<u8>, v: u64| buf.extend_from_slice(&v.to_le_bytes());
    let push_str = |buf: &mut Vec<u8>, s: &str| {
        buf.extend_from_slice(&(s.len() as u64).to_le_bytes());
        buf.extend_from_slice(s.as_bytes());
    };
    let mut out = vec![];
    push_u64(&mut out, ds.len() as u64);
    for d in &ds {
        push_str(&mut out, &d.code);
        push_str(&mut out, &d.message);
        push_u64(&mut out, d.span.start as u64);
        push_u64(&mut out, d.span.end as u64);
        push_u64(&mut out, d.related.len() as u64);
        for r in &d.related {
            push_u64(&mut out, r.span.start as u64);
            push_u64(&mut out, r.span.end as u64);
            push_str(&mut out, &r.message);
        }
        match &d.help {
            Some(h) => {
                push_u64(&mut out, 1);
                push_str(&mut out, h);
            }
            None => push_u64(&mut out, 0),
        }
    }
    (out, ds.len())
}

const ORDERED: &str = r#"
copy struct Cell[T: copy] { first: T, second: T }
fn take_next(inout tick: u8) -> u8 {
    tick = tick +% 1;
    tick
}
fn make(inout tick: u8) -> Cell[u8] {
    let second = take_next(inout tick);
    Cell { first: 0, second }
}
fn main() -> u64 {
    let mut tick = 39u8;
    let result = Cell { first: take_next(inout tick), ..make(inout tick) };
    if result.first == 40 && result.second == 41 && tick == 41 { 42 } else { 0 }
}
"#;

const ARBITRARY_BASES: &str = r#"
copy struct Cell[T: copy] { first: T, second: T }
copy struct Holder { cell: Cell[u8] }
fn main() -> u64 {
    let base = Holder { cell: Cell { first: 0u8, second: 2 } };
    let from_field = Cell { first: 20, ..base.cell };
    let from_block = Cell {
        first: 40,
        ..{ let saved: Cell[u8] = from_field; saved },
    };
    if from_block.first == 40 && from_block.second == 2 { 42 } else { 0 }
}
"#;

const LINEAR: &str = r#"
linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}
"#;

const LINEAR_BASE_REUSED: &str = "linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink bundle: Bundle) -> u64 {
    let Bundle { ticket, extra } = bundle;
    let Ticket { value } = ticket;
    value +% extra
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let first = Bundle { extra: 22, ..base };
    let second = Bundle { extra: 1, ..base };
    consume(sink first) +% consume(sink second)
}";

const LINEAR_RESULT_DROPPED: &str = "linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    0
}";

const SIMPLE: &str = "copy struct Point { x: u64, y: u64, z: u64 }
fn main() -> u64 {
    let origin = Point { x: 0, y: 0, z: 0 };
    let moved = Point { y: 5, ..origin };
    moved.y +% origin.x +% moved.z
}";

const AFFINE: &str = "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    bigger.size
}";

const AFFINE_REUSE: &str = "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    base.size +% bigger.size
}";

const AFFINE_REPLACED_LABEL: &str = "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let other = Named { label: String::new(), ..base };
    base.label.len() +% other.size
}";

const GENERIC: &str = "copy struct Pair[A: copy, B: copy] { left: A, right: B }
fn main() -> u64 {
    let base = Pair { left: 1u64, right: 2u8 };
    let next = Pair { left: 7, ..base };
    next.left
}";

const NESTED: &str = "copy struct Cell { value: u64, other: u64 }
fn main() -> u64 {
    let base = Cell { value: 1, other: 2 };
    let twice = Cell { value: 3, ..Cell { other: 4, ..base } };
    twice.value +% twice.other
}";

const NOT_A_STRUCT_BASE: &str = "copy struct Cell { value: u64 }
fn main() -> Cell { Cell { ..42u64 } }";

const UNKNOWN_FIELD: &str = "copy struct Cell { value: u64 }
fn main() -> Cell { Cell { other: 42, ..Cell { value: 0 } } }";

const WRONG_FIELD_TYPE: &str = "copy struct Cell { value: u64 }
fn main() -> Cell { Cell { value: true, ..Cell { value: 0 } } }";

const DUPLICATE_FIELD: &str = "copy struct Cell { value: u64, other: u64 }
fn main() -> Cell { Cell { value: 1, value: 2, ..Cell { value: 0, other: 0 } } }";

const ENUM_UPDATE: &str = "enum Shape { Dot { x: u64 }, Line { x: u64, y: u64 } }
fn main() -> Shape { Shape::Line { x: 1, ..Shape::Line { x: 0, y: 0 } } }";

const UNKNOWN_CONSTRUCTOR: &str = "fn main() -> u64 { Missing { x: 1, ..Missing { x: 0 } }.x }";

const LINEAR_REPLACED: &str = "linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { ticket: Ticket { value: 22 }, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}";

const BASE_MISMATCH: &str = "copy struct Cell[T: copy] { value: T }
fn main() -> u64 {
    let base = Cell { value: 1u8 };
    let next: Cell[u64] = Cell { ..base };
    next.value
}";

const USED_AFTER_UPDATE: &str = "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    let again = Named { size: 3, ..base };
    bigger.size +% again.size
}";

const INFERRED_BASE: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn make() -> Cell[u8] { Cell { first: 1, second: 2 } }
fn main() -> u64 {
    let next = Cell { first: 5, ..make() };
    widen_u64(next.first) +% widen_u64(next.second)
}";

const PLAIN_AFFINE_REUSE: &str = "struct Named { label: String, size: u64 }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let t = 9;
    let Named { label: kept, size: _ } = base;
    let bigger = Named { label: kept, size: t };
    base.size +% bigger.size
}";

const PLAIN_LINEAR: &str = "linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let t = 22;
    let Bundle { ticket: kept, extra: _ } = base;
    let updated = Bundle { ticket: kept, extra: t };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}";

const IN_METHODS: &str = "copy struct Config { width: u64, height: u64, depth: u64 }
impl Config {
    fn wider(in self, width: u64) -> Config { Config { width, ..self } }
}
fn main() -> u64 {
    let config = Config { width: 1, height: 2, depth: 3 };
    let wide = config.wider(10);
    let again = |c: Config| Config { depth: 0, ..c };
    again(wide).width +% wide.height
}";

const BASE_FIELD_OF_CALL: &str = "copy struct Config { width: u64, height: u64 }
copy struct Holder { config: Config }
fn make() -> Holder { Holder { config: Config { width: 1, height: 2 } } }
fn main() -> u64 {
    let c = Config { width: 5, ..make().config };
    c.width +% c.height
}";

const GENERIC_CALL_BASE: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 5u64, ..make(1u64) };
    c.first +% c.second
}";

const PROBE_REJECTED: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 5u16, ..make(1u64) };
    widen_u64(c.first)
}";

const BLOCK_BASE: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn main() -> u64 {
    let c = Cell { first: 7, ..{ let inner = Cell { first: 1u8, second: 2u8 }; inner } };
    widen_u64(c.first) +% widen_u64(c.second)
}";

const NESTED_PROBES: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
fn main() -> u64 {
    let c = Cell { first: 4u64, ..Cell { second: 9, ..make(3u64) } };
    c.first +% c.second
}";

const WRONG_BASE_TYPE: &str = "copy struct Cell { value: u64 }
copy struct Other { value: u64 }
fn main() -> u64 {
    let other = Other { value: 1 };
    let c = Cell { ..other };
    c.value
}";

const PARTIAL_BASE_FIELD_USE: &str = "copy struct Cell { value: u64, other: u64 }
fn main() -> u64 {
    let base = Cell { value: 1, other: 2 };
    let c = Cell { value: 3, ..base };
    c.value +% base.value +% base.missing
}";

const PACT_CONFORMANCE: &str = "trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: 7, ..base };
    c.get() +% c.second
}";

const PACT_BOUNDED: &str = "trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn total[T: Get](x: T, other: Cell) -> u64 {
    let moved = Cell { second: 5, ..other };
    x.get() +% moved.second
}
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: 7, ..base };
    total(c, base)
}";

const PACT_WRONG_FIELD_TYPE: &str = "trait Get { fn get(in self) -> u64; }
copy struct Cell { first: u64, second: u64 }
impl Get for Cell { fn get(in self) -> u64 { self.first } }
fn main() -> u64 {
    let base = Cell { first: 1, second: 2 };
    let c = Cell { second: true, ..base };
    c.get()
}";

const PACT_AFFINE_REUSE: &str = "trait Size { fn size(in self) -> u64; }
struct Named { label: String, size: u64 }
impl Size for Named { fn size(in self) -> u64 { self.size } }
fn main() -> u64 {
    let base = Named { label: String::new(), size: 1 };
    let bigger = Named { size: 9, ..base };
    base.size() +% bigger.size()
}";

/// Every source: whether the chain must answer it (not decline).
const CASES: &[(&str, &str, bool)] = &[
    ("pact_conformance", PACT_CONFORMANCE, true),
    ("pact_bounded", PACT_BOUNDED, true),
    ("pact_wrong_field_type", PACT_WRONG_FIELD_TYPE, true),
    ("pact_affine_reuse", PACT_AFFINE_REUSE, false),
    ("plain_affine_reuse", PLAIN_AFFINE_REUSE, true),
    ("plain_linear", PLAIN_LINEAR, false),
    ("in_methods", IN_METHODS, true),
    ("base_field_of_call", BASE_FIELD_OF_CALL, true),
    ("generic_call_base", GENERIC_CALL_BASE, true),
    ("probe_rejected", PROBE_REJECTED, true),
    ("block_base", BLOCK_BASE, true),
    ("nested_probes", NESTED_PROBES, true),
    ("wrong_base_type", WRONG_BASE_TYPE, true),
    ("partial_base_field_use", PARTIAL_BASE_FIELD_USE, true),
    ("ordered", ORDERED, true),
    ("arbitrary_bases", ARBITRARY_BASES, true),
    ("linear", LINEAR, true),
    ("linear_base_reused", LINEAR_BASE_REUSED, true),
    ("linear_result_dropped", LINEAR_RESULT_DROPPED, true),
    ("simple", SIMPLE, true),
    ("affine", AFFINE, true),
    ("affine_reuse", AFFINE_REUSE, true),
    ("affine_replaced_label", AFFINE_REPLACED_LABEL, true),
    ("generic", GENERIC, true),
    ("nested", NESTED, true),
    ("not_a_struct_base", NOT_A_STRUCT_BASE, true),
    ("unknown_field", UNKNOWN_FIELD, true),
    ("wrong_field_type", WRONG_FIELD_TYPE, true),
    ("duplicate_field", DUPLICATE_FIELD, true),
    ("enum_update", ENUM_UPDATE, true),
    ("unknown_constructor", UNKNOWN_CONSTRUCTOR, true),
    ("linear_replaced", LINEAR_REPLACED, true),
    ("base_mismatch", BASE_MISMATCH, true),
    ("used_after_update", USED_AFTER_UPDATE, true),
    ("inferred_base", INFERRED_BASE, true),
];

#[test]
fn struct_updates_match_rust() {
    let mut differ = vec![];
    let mut declined = vec![];
    for (name, source, must_answer) in CASES {
        let (want, rows) = rust(source);
        match vesper(source) {
            Ok(got) if got == want => println!("match    {name} ({rows} rows)"),
            Ok(_) => differ.push(format!("{name}: the rows differ from Rust's {rows}")),
            Err(reason) => {
                println!("declined {name}: {reason} (rust {rows} rows)");
                if *must_answer {
                    declined.push(format!("{name}: {reason}"));
                }
            }
        }
    }
    assert!(differ.is_empty(), "differ:\n{}", differ.join("\n"));
    assert!(declined.is_empty(), "declined:\n{}", declined.join("\n"));
}

/// Rust's probes share one budget per outermost update and never return it:
/// many sibling or nested updates inside a base exhaust it and the outer
/// update loses the type its base would have given. A probe's result is also
/// not kept across a rerun that types the bindings differently.
#[test]
fn struct_update_probe_budget_and_reruns_match_rust() {
    const HEADER: &str = "copy struct Cell[T: copy] { first: T, second: T }
fn make[T: copy](x: T) -> Cell[T] { Cell { first: x, second: x } }
";
    // Sibling updates in one base block: each needs its own probe.
    let mut siblings = String::from(HEADER);
    siblings.push_str("fn main() -> u64 {\n    let c = Cell { first: 1 +% 2, ..{\n");
    for n in 0..PROBE_SIBLINGS {
        siblings.push_str(&format!(
            "        let s{n} = Cell {{ first: 1u8, ..make(2u8) }};\n"
        ));
    }
    siblings.push_str("        make(1u8)\n    } };\n    widen_u64(c.first)\n}\n");
    // Nested updates deep enough that the probes of one outermost update
    // alone spend the budget.
    let mut nested = String::from(HEADER);
    nested.push_str("fn main() -> u64 {\n    let c = ");
    for _ in 0..PROBE_NESTING {
        nested.push_str("Cell { first: 1 +% 2, ..");
    }
    nested.push_str("make(1u8)");
    nested.push_str(&" }".repeat(PROBE_NESTING));
    nested.push_str(";\n    widen_u64(c.first)\n}\n");
    // A literal binding later fixed to `u8`: the rerun that annotates it
    // probes the base again.
    let mut literal = String::from(HEADER);
    literal.push_str(
        "fn main() -> u64 {
    let x = 1;
    let c = Cell { first: 2, ..make(x) };
    let y: u8 = x;
    widen_u64(c.first) +% widen_u64(y)
}
",
    );
    let mut differ = vec![];
    let mut declined = vec![];
    // Rust's rows for `siblings` are its E0200 mismatch, whose message the
    // chain declines; it must not answer them as clean.
    for (name, source, must_answer) in [
        ("siblings", siblings, false),
        ("nested", nested, true),
        ("literal_rerun", literal, true),
    ] {
        let (want, rows) = rust(&source);
        match vesper(&source) {
            Ok(got) if got == want => println!("match    {name} ({rows} rows)"),
            Ok(_) => differ.push(format!("{name}: the rows differ from Rust's {rows}")),
            Err(reason) if must_answer => declined.push(format!("{name}: {reason}")),
            Err(reason) => println!("declined {name}: {reason} (rust {rows} rows)"),
        }
    }
    assert!(differ.is_empty(), "differ:\n{}", differ.join("\n"));
    assert!(declined.is_empty(), "declined:\n{}", declined.join("\n"));
}

/// Sibling updates in the base: past Rust's budget of 64 probes.
const PROBE_SIBLINGS: usize = 70;
/// Nested updates: the probes of each level type the levels below twice.
const PROBE_NESTING: usize = 9;
