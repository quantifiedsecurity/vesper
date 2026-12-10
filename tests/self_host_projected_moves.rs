//! Moves of projected places in the Vesper checker (#7057): E0303 rows for a
//! place used after the whole binding or a field of it moved, as the full
//! chain (`checked_all`, what the Rust-free CLI's `check` answers) gives them
//! against `check::check`, byte for byte. A source the chain declines is
//! reported, and fails the test where its case says it must answer.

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

const PREFIX: &str = r#"struct N { label: String, size: u64 }
fn consume(sink s: String) -> u64 { 0 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let base = N { label: String::new(), size: 1 };
"#;

const NESTED: &str = r#"struct N { label: String, size: u64 }
struct Pair { left: N, right: N }
fn main() -> u64 {
    let p = Pair { left: N { label: String::new(), size: 1 }, right: N { label: String::new(), size: 2 } };
    let a = p.left.label;
    let b = p.left.label;
    let c = p.right.label;
    let d = p;
    0
}"#;

/// Whole programs: a field of a `sink` parameter moved twice must answer; the
/// move of a field of a borrowed parameter (E0305) is not modelled.
const PROGRAMS: &[(&str, &str, bool)] = &[
    (
        "sink_param_field_moved_twice",
        "struct N { label: String, size: u64 }\nfn take(sink p: N) -> u64 {\n    let a = p.label;\n    let b = p.label;\n    0\n}\nfn main() -> u64 { 0 }\n",
        true,
    ),
    (
        "borrowed_param_field_moved",
        "struct N { label: String, size: u64 }\nfn take(p: N) -> u64 {\n    let a = p.label;\n    0\n}\nfn main() -> u64 { 0 }\n",
        false,
    ),
];

/// Bodies after `PREFIX`, closing the function; whether each must answer. A
/// move that joins after an `if` and a move inside a loop are the existing
/// whole-binding declines, and `..` patterns are expanded by the CLI front, not
/// by this entry.
const BODIES: &[(&str, &str, bool)] = &[
    (
        "destructure_then_size",
        "    let N { label: kept, size: _ } = base;\n    base.size",
        true,
    ),
    (
        "destructure_rest_then_size",
        "    let N { label: kept, .. } = base;\n    base.size",
        false,
    ),
    (
        "destructure_all_then_label",
        "    let N { label, size } = base;\n    base.label.len() +% size",
        true,
    ),
    (
        "field_moved_twice",
        "    let x = base.label;\n    let y = base.label;\n    0",
        true,
    ),
    (
        "field_moved_other_field_ok",
        "    let x = base.label;\n    base.size",
        true,
    ),
    (
        "field_moved_then_whole",
        "    let x = base.label;\n    let y = base;\n    0",
        true,
    ),
    (
        "whole_moved_then_size",
        "    let x = base;\n    base.size",
        true,
    ),
    (
        "whole_moved_then_label",
        "    let x = base;\n    let y = base.label;\n    0",
        true,
    ),
    (
        "destructure_then_whole",
        "    let N { label: kept, size: _ } = base;\n    let z = base;\n    0",
        true,
    ),
    (
        "whole_moved_then_two_uses",
        "    let x = base;\n    let a = base.size;\n    let b = base.label.len();\n    a +% widen_u64(b)",
        true,
    ),
    (
        "whole_moved_in_branch",
        "    let c = true;\n    let x = if c { base } else { N { label: String::new(), size: 2 } };\n    base.size",
        false,
    ),
    (
        "field_moved_in_loop",
        "    let mut i = 0;\n    loop {\n        let x = base.label;\n        i = i +% 1;\n        if i > 2 { break; }\n    }\n    0",
        false,
    ),
    (
        "field_moved_into_call_then_used",
        "    let n = consume(base.label);\n    let m = base.label.len();\n    0",
        true,
    ),
    (
        "field_moved_then_method",
        "    let x = base.label;\n    let m = base.label.len();\n    base.size",
        true,
    ),
    (
        "two_fields_moved_then_whole",
        "    let x = base.label;\n    let y = base.size;\n    let z = base;\n    0",
        true,
    ),
];

#[test]
fn projected_moves_match_rust() {
    let mut differ = vec![];
    let mut declined = vec![];
    let mut cases: Vec<(String, String, bool)> = BODIES
        .iter()
        .map(|(name, body, must)| (name.to_string(), format!("{PREFIX}{body}\n}}\n"), *must))
        .collect();
    cases.push(("nested_paths".into(), NESTED.into(), true));
    for (name, source, must) in PROGRAMS {
        cases.push((name.to_string(), source.to_string(), *must));
    }
    for (name, source, must_answer) in &cases {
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
