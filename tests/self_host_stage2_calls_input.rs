//! Bootstrap switch slice 3d (#2659, part of #2349): @vesper/native-lib's
//! calls input made by Stage 2's own front end (@vesper/export-build
//! `stage2_calls_input`: @vesper/stage2's loader, checker and lowering,
//! written with the Vesper writers of #2677) against the one the Rust
//! compiler encodes (tests/common/codegen_calls_words.rs) for the same
//! library.
//!
//! The two inputs spell names and types in different orders, so they are
//! compared through what reads them: @vesper/codegen-calls' instances and
//! declarations (`codegen_calls_text`) and @vesper/place-ir's canonical
//! program dump (`place_ir_dump`).
#[path = "common/check_harness.rs"]
mod check_harness;
#[path = "common/check_words.rs"]
mod check_words;
#[path = "common/codegen_calls_words.rs"]
mod codegen_calls_words;
#[path = "common/ir_words.rs"]
mod ir_words;
#[allow(dead_code)]
#[path = "self_host_codegen_export/ports.rs"]
mod ports;

use check_harness::{Entry, Package, repo};
use std::path::{Path, PathBuf};
use std::process::Command;

/// The driver: `driver <package> <roots file> <optimize: 0 or 1> <out> <os>`
/// writes the Stage 2 calls input and exits 0, or exits with the reason it
/// declined (`CALLS_*` in packages/vesper-export-build/src/calls_input.ves)
/// after writing the front end's error.
///
/// With a sixth argument, it writes only the calls section's world-flags
/// word (8 bytes, little-endian) of the input it made.
const DRIVER: &str = r#"use @vesper/check-data::input::{Reader, read_ctx};
use @vesper/export-build::calls_input::{calls_wire_bytes, stage2_calls_input};
use @vesper/place-ir::{read_program};
use @vesper-std/env::{arg_bytes, arg_count};
use @vesper-std/fs::{IoError, read_path, write_path};

fn arg(i: u64) -> ChunkSeq[u8] eff [Ffi[StdEnv]] {
    match arg_bytes(i) {
        Option::Some(a) => a,
        Option::None => ChunkSeq::new[u8](),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs], Ffi[StdEnv]] {
    let root = arg(1);
    let roots_path = arg(2);
    let optimize = arg(3);
    let r#out = arg(4);
    let os = arg(5);
    let mut roots: ChunkSeq[u8] = ChunkSeq::new[u8]();
    handle Fail[IoError] in {
        roots = read_path(in roots_path.as_slice());
    } with {
        return v => v,
        raise(_e, _k) => {},
    }
    let made = stage2_calls_input(
        in root.as_slice(),
        in os.as_slice(),
        in roots.as_slice(),
        optimize.try_get(0).unwrap_or(0) == 49
    );
    let mut body = if made.declined == 0 { calls_wire_bytes(in made) } else { made.err };
    if made.declined == 0 && arg_count() > 6 {
        let mut reader = Reader { pos: 0 };
        let ctx = read_ctx(inout reader, in body.as_slice());
        let _program = read_program(inout reader, in body.as_slice(), in ctx);
        let flags = reader.word(in body.as_slice());
        body = ChunkSeq::new[u8]();
        body.resize(8, 0);
        let _ok = body.try_write_u64_le(0, flags);
    }
    handle Fail[IoError] in {
        write_path(in r#out.as_slice(), in body.as_slice());
    } with {
        return v => v,
        raise(_e, _k) => {},
    }
    widen_u64(made.declined)
}
"#;

/// Why the driver declined, by exit status.
const DECLINES: &[&str] = &[
    "",
    "the Stage 2 front end failed",
    "dyn, fip or an expression the encoder cannot spell",
    "no library root",
];

/// The functions Stage 2 must lower as Rust does today. The rest differ
/// where Stage 2's checker records less than Rust's: overflow and partial
/// operations (`fallible`) and the unit type of statements.
///
/// Rust's calls input holds 115 functions here, not 117: since #3628 a
/// scalar constant whose value folds to a literal lowers as that literal and
/// emits no callable `const$` function, so `REGS` and `KIND` are no longer
/// functions (#5908). An annotated array literal's elements take the
/// annotated kind in Rust too (#2691). Two probe libraries cover the
/// `let` of a diverging value and `?` on an option (#6307); three more cover
/// joined tuple literals, enum values and `for` loops. All 136 match: a
/// literal handler keeps its literal kind when the optimizer writes the type
/// on its `let`, its operation clauses unify literals with their other
/// operands, and the optimizer's first check follows Rust's literal rules too
/// (#6307).
const MIN_SAME_FUNCTIONS: usize = 136;

/// The port functions Stage 2 must lower as Rust does today (main's 18872
/// plus the trait frontend's instances, then stddriver once Stage 2
/// declared the `.vsys` constants, #2741, result ranges across calls, and
/// the option and Beacon preludes parsed from their files as Rust parses them,
/// handler literal joins, `let` pattern spans compared within the body,
/// ebpf once or-pattern arms kept their callees, tuple arm joins, hex SWAR masks,
/// string constants read as text, literals typed by their context, and
/// element writes typed as Rust types them, push_char and wide reads, and
/// loops typed by their break values).
///
/// Lowered from 21966 (#5908): since #3628 a scalar constant whose value
/// folds to a literal emits no callable `const$` function, so the port
/// libraries' module constants (and their dependencies' constants) left
/// Rust's calls inputs. 17495 functions remain, 76 of them differing.
///
/// Raised to 18057 (#6307): the Rust side now runs the AST optimizer that
/// Stage 2's calls input runs (`ast_optimize`), so the folded literals
/// (`0 - 128`, `1 + 0`, `wrapping_add(x, 0)`) no longer differ; 50 functions
/// still differ.
///
/// Raised to 18112 (#6307): Stage 2's checker ends a block only at a `Never`
/// expression statement (not a `let`) and lowers an option `?` at the `?` token
/// with the function's exit type; 30 functions still differ. Joined tuple
/// literals stay typed by their annotation: Rust keeps them `i64`, but the
/// native backend refuses such literals (`aggregate_join` in stage2-gate).
///
/// Raised to 18175 (#6307): the final lowering of the AST optimizer's front
/// (`LibraryFront::rust_shape`, set only for the calls input, not for the native object build) follows Rust for effect `try` rows and joined
/// tuple literals, the native emitter's front keeps its own; hidden `for`
/// bindings are numbered like Rust's; 3 functions still differ (stddriver
/// vsys branch, one fmt `recover`).
///
/// Raised to 18192 (#6307): the handler and tuple literal rules above reach
/// the trait first pass and the `.vsys` branch (which Rust checks without the
/// AST optimizer); one function still differs, stddriver's `start_pipeline`,
/// whose `loop` break values keep `Infer` type arguments where Rust settles
/// them.
///
/// Raised to 18212 (#6307): the `break` values of an unannotated `loop` settle
/// to the joined type (`Result[Infer, E]` and `Result[(), Infer]` join as
/// `Result[(), E]`), so stddriver's `start_pipeline` matches; no function
/// differs.
///
/// Not raised (#6426): an unannotated `let (a, b) = if .. { (0, 1) } else ..`
/// opens the tuple's bound literals like a plain `let`, so their later uses
/// settle their kinds; `tuple_join_open` (136 functions in the small
/// libraries) covers it.
///
/// Lowered to 16184 (#7302): crates/vesper-hybrid was deleted (#6955), and
/// its four port libraries (`hybrid_layout`, `hybrid_parse`,
/// `hybrid_check_layout`, `hybrid_ir_check`) left `ports::PORTS` with it, and
/// with them the functions of their dependencies that no other port reads.
/// The 49 libraries that remain lower 16184 functions as Rust does, 0 differ.
const MIN_SAME_PORT_FUNCTIONS: usize = 16184;

/// Set to print the Rust and Stage 2 bodies of each function that differs.
const SHOW_DIFFS: &str = "VESPER_STAGE2_CALLS_DIFFS";

/// The functions of a `place_ir_dump`, by name: each body's lines with
/// path ids replaced by the paths they name, and the spans (which Stage 2
/// offsets by the modules assembled before the package, and leaves out of
/// parameters) left out.
fn functions(dump: &str) -> std::collections::BTreeMap<String, Vec<String>> {
    let dump = &nested_by_order(dump);
    let mut paths = std::collections::HashMap::new();
    let mut pool = std::collections::HashMap::new();
    let mut out = std::collections::BTreeMap::new();
    let mut current: Option<String> = None;
    for line in dump.lines() {
        if let Some(rest) = line.strip_prefix("path ") {
            let (id, named) = rest.split_once(' ').unwrap_or((rest, ""));
            paths.insert(id.to_string(), named.to_string());
        } else if let Some(rest) = line.strip_prefix("pool ")
            && current.is_none()
        {
            let (id, entry) = rest.split_once(' ').unwrap_or((rest, ""));
            pool.insert(id.to_string(), entry.to_string());
        } else if let Some(name) = line.strip_prefix("fn ") {
            current = Some(name.to_string());
            out.insert(name.to_string(), vec![]);
        } else if let Some(name) = &current {
            // A word inside a string constant (`": arg #0 must .."`) is
            // text, not a path or pool id.
            let mut quoted = false;
            let words: Vec<String> = line
                .split_whitespace()
                .map(|w| {
                    let word = match (paths.get(w), pool.get(w)) {
                        _ if quoted => w.to_string(),
                        (Some(p), _) if w.starts_with('p') => format!("[{p}]"),
                        (_, Some(e)) if w.starts_with('#') => format!("{{{e}}}"),
                        _ => w.to_string(),
                    };
                    if unescaped_quotes(w) % 2 == 1 {
                        quoted = !quoted;
                    }
                    word
                })
                .collect();
            if let Some(body) = out.get_mut(name) {
                body.push(words.join(" "));
            }
        }
    }
    out
}

/// The `"` of `word` that open or close a quoted string (not `\"`).
fn unescaped_quotes(word: &str) -> usize {
    let mut count = 0;
    let mut escaped = false;
    for c in word.chars() {
        match c {
            '\\' if !escaped => escaped = true,
            '"' if !escaped => count += 1,
            _ => escaped = false,
        }
    }
    count
}

/// How far a `bind` line's pattern span sits after its `bind` word
/// (`bind %value count start end`).
const BIND_SPAN_OFFSET: usize = 3;

/// The range `lo..=hi` of a body's `@a..b` spans and `bind` pattern spans
/// (a `let` pattern sits before its value's first span).
fn span_range(body: &[String]) -> Option<(u64, u64)> {
    let mut range: Option<(u64, u64)> = None;
    let mut widen = |a: u64, b: u64| {
        let (lo, hi) = range.unwrap_or((a, b));
        range = Some((lo.min(a), hi.max(b)));
    };
    for line in body {
        let words: Vec<&str> = line.split(' ').collect();
        let number = |i: usize| words.get(i).and_then(|w| w.parse::<u64>().ok());
        if let Some(i) = words.iter().position(|w| *w == "bind")
            && let (Some(a), Some(b)) = (
                number(i + BIND_SPAN_OFFSET),
                number(i + BIND_SPAN_OFFSET + 1),
            )
        {
            widen(a, b);
        }
        for w in &words {
            let Some((a, b)) = w.strip_prefix('@').and_then(|s| s.split_once("..")) else {
                continue;
            };
            if let (Ok(a), Ok(b)) = (a.parse::<u64>(), b.parse::<u64>()) {
                widen(a, b);
            }
        }
    }
    range
}

/// The prefixes of the functions the lowering names by their body's span
/// (`nested_name` in packages/vesper-place-ir-lower/src/lower.ves).
const NESTED: &[&str] = &["$closure_", "$handler_body_", "$handler_clause_"];

/// `dump` with each nested function's `<start>_<end>` replaced by its
/// place in span order: Stage 2's spans carry the module's offset, so the
/// two names differ while the order agrees.
fn nested_by_order(dump: &str) -> String {
    let spans = |text: &str| -> Vec<(usize, usize, (u64, u64))> {
        let mut out = vec![];
        for prefix in NESTED {
            let mut from = 0;
            while let Some(i) = text[from..].find(prefix) {
                let start = from + i + prefix.len();
                let digits =
                    |at: usize| at + text[at..].bytes().take_while(u8::is_ascii_digit).count();
                let mid = digits(start);
                let end = if text[mid..].starts_with('_') {
                    digits(mid + 1)
                } else {
                    mid
                };
                if let (Ok(a), Some(Ok(b))) = (
                    text[start..mid].parse(),
                    text.get(mid + 1..end).map(str::parse),
                ) {
                    out.push((start, end, (a, b)));
                }
                from = end.max(start);
            }
        }
        out.sort();
        out
    };
    let found = spans(dump);
    let mut order: Vec<(u64, u64)> = found.iter().map(|f| f.2).collect();
    order.sort();
    order.dedup();
    let mut out = String::with_capacity(dump.len());
    let mut at = 0;
    for (start, end, span) in found {
        out.push_str(&dump[at..start]);
        let place = order.binary_search(&span).unwrap_or(usize::MAX);
        out.push_str(&format!("#{place}"));
        at = end;
    }
    out.push_str(&dump[at..]);
    out
}

/// The first span of a module after the first in Stage 2's lowering: its
/// spans carry the module's index above the low 32 bits.
const MODULE_SPAN: u64 = 1 << 32;
/// The least number of a synthetic span in a loop's pattern line (counts and ids stay below).
const SYNTHETIC_SPAN_FLOOR: u64 = 16;
/// What a synthetic span reads as.
const SYNTHETIC_SPAN: &str = "#span";

/// Whether two bodies agree once spans are left out: `@a..b` tokens, every
/// number of a header line (parameter spans sit among them), and the
/// numbers Stage 2 offsets by a module (a binding's span). A body the trait
/// frontend generated or cloned sits in its own span range (Rust's
/// `SpanMap` past the source, Stage 2 an instance's offset), so the
/// pattern spans of `term` and `bind` lines are compared relative to the
/// start of each body's range.
fn same_body(a: &[String], b: &[String]) -> bool {
    let has_loops = |body: &[String]| {
        body.iter()
            .any(|l| l.contains(HIDDEN_FOR) || l.contains(HIDDEN_LOOP))
    };
    let strip = |l: &String, range: Option<(u64, u64)>, loops: bool| -> Vec<String> {
        let header = l.starts_with("header");
        // Only the pattern spans of `term` and `bind` lines are positions; a
        // literal's value (`const 0 3304 0`) is compared as it is.
        let pattern = l.starts_with("term") || l.contains(" = bind ");
        // A rewritten loop's patterns carry synthetic spans (Rust counts them
        // from the package's last span, Stage 2 from its module).
        let synthetic = pattern && loops;
        l.split(' ')
            .filter(|w| !w.starts_with('@') && !(header && w.parse::<u64>().is_ok()))
            .map(|w| match (w.parse::<u64>(), range) {
                (Ok(n), _) if synthetic && n >= SYNTHETIC_SPAN_FLOOR => SYNTHETIC_SPAN.to_string(),
                (Ok(n), Some((lo, hi))) if pattern && n >= lo && n <= hi => format!("+{}", n - lo),
                _ => w.to_string(),
            })
            .collect()
    };
    let same_word = |x: &String, y: &String| match (x.parse::<u64>(), y.parse::<u64>()) {
        (Ok(m), Ok(n)) => m == n || m.max(n) >= MODULE_SPAN,
        _ => x == y,
    };
    let (a, b) = (&numbered_names_by_order(a), &numbered_names_by_order(b));
    let loops = (has_loops(a), has_loops(b));
    let (ra, rb) = (span_range(a), span_range(b));
    // Bodies in the same range compare their spans as they are.
    let (ra, rb) = if ra.map(|r| r.0) == rb.map(|r| r.0) {
        (None, None)
    } else {
        (ra, rb)
    };
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            let (x, y) = (strip(x, ra, loops.0), strip(y, rb, loops.1));
            x.len() == y.len() && x.iter().zip(&y).all(|(m, n)| same_word(m, n))
        })
}

/// A handler's capability label (`$cap<start>`, src/check.rs `handle`).
const HANDLER_CAP: &str = "$cap";
/// The hidden binding of a rewritten `for` (`$for<k>_i`, `_x`, `_seq`, src/loops/for_sequences.rs).
const HIDDEN_FOR: &str = "$for";
/// The index and bound of a loop (`$loop<n>_index`, `_bound`).
const HIDDEN_LOOP: &str = "$loop";
/// A struct update's hidden binding (`$update<k>`, src/check/struct_updates.rs).
const HIDDEN_UPDATE: &str = "$update";
/// Names that end in a number the compiler takes from a span or a counter.
const NUMBERED_NAMES: [&str; 3] = [HANDLER_CAP, HIDDEN_FOR, HIDDEN_UPDATE];

/// `body` with each numbered name (`$cap<start>`, `$for<k>`, `$update<k>`)
/// replaced by its place in order of first use: the number is a span or a
/// counter, which Stage 2 counts from its module and Rust from the package's
/// first module.
fn numbered_names_by_order(body: &[String]) -> Vec<String> {
    let mut seen: Vec<Vec<String>> = vec![vec![]; NUMBERED_NAMES.len()];
    body.iter()
        .map(|line| {
            let mut out = String::with_capacity(line.len());
            let mut rest = line.as_str();
            loop {
                let next = NUMBERED_NAMES
                    .iter()
                    .enumerate()
                    .filter_map(|(kind, prefix)| rest.find(prefix).map(|i| (i, kind)))
                    .min();
                let Some((i, kind)) = next else {
                    break;
                };
                let prefix = NUMBERED_NAMES[kind];
                let digits = rest[i + prefix.len()..]
                    .bytes()
                    .take_while(u8::is_ascii_digit)
                    .count();
                let end = i + prefix.len() + digits;
                out.push_str(&rest[..i]);
                if digits == 0 {
                    out.push_str(prefix);
                } else {
                    let label = &rest[i..end];
                    let place = seen[kind]
                        .iter()
                        .position(|s| s == label)
                        .unwrap_or_else(|| {
                            seen[kind].push(label.to_string());
                            seen[kind].len() - 1
                        });
                    out.push_str(&format!("{prefix}#{place}"));
                }
                rest = &rest[end..];
            }
            out.push_str(rest);
            out
        })
        .collect()
}

/// The calls task flags (packages/vesper-codegen-calls/src/data.ves).
const OPTIMIZE_TASK: u64 = 1;
const LIBRARY_TASK: u64 = 4;
const MORE_ROOTS_TASK: u64 = 8;

/// Libraries and their export roots.
const LIBRARIES: &[(&str, &str, &[&str])] = &[
    (
        "never_let_tail",
        "pub fn lt_at(in s: Slice[u32], i: u64) -> bool { match s.try_get(i) { Option::Some(a) => { a < 3 }, _ => { let rejected: Never = { return false; }; rejected }, } }",
        &["lt_at"],
    ),
    (
        "option_try_exit",
        "pub fn pick(s: Slice[u32], i: u64) -> Option[u32] { let v = s.try_get(i)?; Option::Some(v) }",
        &["pick"],
    ),
    (
        "tuple_join_chain",
        "pub fn width_of(n: u64) -> Option[(u64, bool)] { let (width, unsigned): (u64, bool) = if n == 1 { (8, true) } else if n == 2 { (16, false) } else { return Option::None; }; Option::Some((width, unsigned)) }
pub fn width_plain(n: u64) -> (u64, bool) { let (width, unsigned): (u64, bool) = if n == 1 { (8, true) } else { (16, false) }; (width, unsigned) }",
        &["width_of", "width_plain"],
    ),
    // A literal handler whose `raise` clause is a call with a literal argument
    // (stddriver's `wrapping_add(1000, widen_u64(e.kind))`).
    (
        "handler_call_literal",
        "pub fn code(d: u64) -> u64 { let failed = handle Fail[RuntimeError] in { let q = 10 / d; 0 } with { return v => v, raise(e, k) => wrapping_add(1000, widen_u64(d)), }; if failed != 0 { wrapping_sub(failed, 1000) } else { 0 } }",
        &["code"],
    ),
    // An unannotated `loop` whose `break` values each know one type argument
    // (stddriver's `start_pipeline`, #6307).
    (
        "loop_break_results",
        "pub fn pick(n: u64) -> Result[(), u64] { let result = loop { if n == 1 { break Result::Err(n); } break Result::Ok(()); }; result }",
        &["pick"],
    ),
    // Unannotated joined tuple literals take the kind their later uses give
    // them, as Rust's literal typing does (`match_intrinsic_token`, #6426).
    (
        "tuple_join_open",
        "pub fn token_slot(a: u64) -> u64 { let (fam, plen) = if a == 1 { (0, 14) } else if a == 2 { (1, 15) } else { (99, 0) }; if fam >= 9 { return 999; } wrapping_add(wrapping_mul(fam, 12), plen) }
fn suffix(in s: Slice[u8], start: u64) -> u64 { wrapping_sub(s.len(), start) }
pub fn token_family(in tok: Slice[u8]) -> u64 { let (fam, plen) = if tok.len() > 14 { (0, 14) } else if tok.len() > 12 { (1, 12) } else { (99, 0) }; if fam >= 9 { return 999; } let ki = suffix(in tok, plen); if ki >= 12 { return 999; } wrapping_add(wrapping_mul(fam, 12), ki) }",
        &["token_slot", "token_family"],
    ),
    // `character_scalar`'s three-way tuple of mixed kinds.
    (
        "tuple_join_widths",
        "pub fn utf8_shape(first: u8, size: u64) -> u64 { let (width, prefix_mask, min_scalar): (u64, u8, u64) = if first < 0xe0 { (2, 0x1f, 0x80) } else if first < 0xf0 { (3, 0x0f, 0x800) } else { (4, 0x07, 0x10000) }; if width != size { return 0; } wrapping_add(widen_u64(prefix_mask), min_scalar) }
fn less[T: mod copy](a: T, b: T) -> bool where T: Ord { match a.cmp(b) { Less => true, _ => false } }
pub fn num_less(x: u64, y: u64) -> bool { less(x, y) }",
        &["utf8_shape", "num_less"],
    ),
    (
        "enum_value_sum",
        "pub enum Base: _ { Start = 2147483648, Finish = 4294967295 }
pub enum Kind: _ { Module = 200, Item = 201 }
pub fn tag(extra: u32) -> u32 { wrapping_add(Base::Start, Kind::Module) }
pub fn push_tag(sink ev: ChunkSeq[u32]) -> ChunkSeq[u32] { let mut grown = ev; grown.push(wrapping_add(Base::Start, Kind::Item)); grown }",
        &["tag", "push_tag"],
    ),
    // The same sum across modules: `recover` pushes
    // `wrapping_add(Event::NodeStartBase, NodeKind::Module)` and Rust's
    // optimizer leaves it unfolded (#6307).
    (
        "enum_value_cross",
        "use self::kinds::{Base, Kind};
pub fn push_tag(sink ev: ChunkSeq[u32]) -> ChunkSeq[u32] { let mut grown = ev; grown.push(wrapping_add(Base::Start, Kind::Item)); grown }
//// file: kinds.ves
pub enum Base: _ { Start = 2147483648, Finish = 4294967295 }
pub enum Kind: _ { Module = 200, Item = 201 }",
        &["push_tag"],
    ),
    (
        "for_seq_loops",
        "pub fn total(s: Slice[u64]) -> u64 { let mut t: u64 = 0; for v in s { t = wrapping_add(t, v); } t }
pub fn append(sink cells: ChunkSeq[i64], sink row: ChunkSeq[i64]) -> ChunkSeq[i64] { let mut grown = cells; for value in row { grown.push(value); } grown }",
        &["total", "append"],
    ),
    (
        "arith",
        "pub fn add3(a: i64, b: i64, c: i64) -> i64 { wrapping_add(wrapping_add(a, b), c) }
pub fn mix(a: u32, b: u32) -> u32 { (a ^ b) | (a & 7) }",
        &["add3", "mix"],
    ),
    (
        "branches",
        "pub fn sign(x: i16) -> i16 { if x < 0 { -1 } else if x == 0 { 0 } else { 1 } }
pub fn pick(c: bool, x: u8) -> u8 { let mut y: u8 = x; if c { y = x & 15; } y }",
        &["pick", "sign"],
    ),
    (
        "calls",
        "fn square(x: i64) -> i64 { wrapping_mul(x, x) }
pub fn sum_squares(a: i64, b: i64) -> i64 { wrapping_add(square(a), square(b)) }
pub fn quad(x: i64) -> i64 { square(square(x)) }",
        &["quad", "sum_squares"],
    ),
    (
        "fails",
        "fn step(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow]] { a * b + 1 }
pub fn total(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { step(a, b) / b }",
        &["total"],
    ),
    (
        "guards",
        "pub fn safe_div(a: u64, b: u64) -> u64 eff [Fail[RuntimeError]] { if b == 0 { return 0; } a / b }
pub fn bounded(x: u8) -> u8 eff [Fail[ArithOverflow]] { if x < 200 { x + 50 } else { x } }
pub fn negate(x: i32) -> i32 eff [Fail[ArithOverflow]] { -x }
pub fn consts() -> i64 eff [Fail[ArithOverflow]] { let a = 5; let b = a * 3; b - 1 }
pub fn shifts(x: u64, n: u32) -> u64 eff [Fail[ArithOverflow]] { if n < 64 { x << n } else { x >> (n & 7) } }
pub fn low_byte(x: u64) -> u8 eff [Fail[ArithOverflow]] { narrow_u8(x & 255) }
pub fn any_byte(x: u64) -> u8 eff [Fail[ArithOverflow]] { narrow_u8(x) }
pub fn modulo(x: u64, m: u64) -> u64 eff [Fail[RuntimeError]] { x % (m | 1) }
pub fn halve(x: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { x / 2 }
pub fn signed_div(x: i64, y: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] { if y > 0 { x / y } else { 0 } }",
        &["any_byte", "bounded", "consts", "halve", "low_byte", "modulo", "negate", "safe_div", "shifts", "signed_div"],
    ),
    (
        "loops",
        "pub fn sum_to(n: u64) -> u64 eff [Fail[ArithOverflow]] { let mut s: u64 = 0; for i in 0..n { s = s + i; } s }
pub fn count_down(n: i64) -> i64 eff [Fail[ArithOverflow]] { let mut k = n; let mut c: i64 = 0; loop { if k <= 0 { break; } k = k - 1; c += 1; } c }
pub fn fixed(lo: u32, hi: u32) -> u32 eff [Fail[ArithOverflow]] { let mut t: u32 = 0; for i in lo..hi { t = wrapping_add(t, i * 2); } t }
pub fn product() -> u64 eff [Fail[ArithOverflow]] { let mut acc: u64 = 1; for i in 1..=16 { acc = wrapping_mul(acc, i + 1); } acc }",
        &["count_down", "fixed", "product", "sum_to"],
    ),
    (
        "arrays",
        "pub fn pick(i: u64, a: u32) -> u32 eff [Fail[RuntimeError]] { let t: [u32; 4] = [a, a, a, a]; t[i] }
pub fn pick_masked(i: u64, a: u32) -> u32 eff [Fail[RuntimeError]] { let t: [u32; 4] = [a, a, a, a]; t[i & 3] }
pub fn guarded(i: u64, a: u32) -> u32 eff [Fail[RuntimeError]] { let t: [u32; 4] = [a, a, a, a]; if i < 4 { t[i] } else { a } }",
        &["guarded", "pick", "pick_masked"],
    ),
    (
        "seqs",
        "fn first(in s: Slice[u64], j: u64) -> u64 eff [Fail[RuntimeError]] { s[j] }
pub fn seqs(n: u64, j: u64) -> u64 eff [Fail[RuntimeError], Fail[ArithOverflow]] { let mut v = ChunkSeq::new[u64](); v.push(n); v.push(j); let mut t: u64 = 0; for i in 0..v.len() { t = t + v.get(i); } t + v[j] + first(in v.as_slice(), j) }",
        &["seqs"],
    ),
    // Literal typing the Stage 2 checker does not match yet (#2691): a
    // shift amount, a range typed by its index's uses, array literal
    // elements and sequence indices.
    (
        "literals",
        "pub fn shift3(x: u64) -> u64 { x >> 3 }
pub fn steps() -> u32 eff [Fail[ArithOverflow]] { let mut t: u32 = 0; for i in 0..10 { t = wrapping_add(t, i * 2); } t }
pub fn sum_arr() -> u32 eff [Fail[RuntimeError], Fail[ArithOverflow]] { let t: [u32; 4] = [1, 2, 3, 4]; let mut s: u32 = 0; for i in 0..4 { s = s + t[i]; } s }
pub fn second(n: u64) -> u64 eff [Fail[RuntimeError]] { let mut v = ChunkSeq::new[u64](); v.push(n); v[0] }",
        &["second", "shift3", "steps", "sum_arr"],
    ),
    // Generic arguments inferred from the expected result (`apply`).
    (
        "results",
        "fn fail_with[T](code: u64) -> Result[T, u64] { Result::Err(code) }
pub fn checked(x: u64) -> Result[bool, u64] { if x == 0 { return fail_with(x); } Result::Ok(true) }
pub fn tagged(x: u64) -> Result[u8, u64] { fail_with(x) }",
        &["checked", "tagged"],
    ),
    // A `break` statement ends its block, not the `if` around it.
    (
        "breaks",
        "pub fn digits(n: u64) -> u64 { let mut d: u64 = 1; let mut x = n; loop { if x < 10 { break; } x = x / 10; d = wrapping_add(d, 1); } d }",
        &["digits"],
    ),
    // The workers prelude's `parallel_for`, expanded in each caller (#7144).
    (
        "scoped_workers",
        "struct Job { total: Atomic[u64] }
fn worker_pure(in job: Job, i: u64) { job.total.fetch_add(i, MemoryOrder::Relaxed); }
pub fn run_pure() -> u64 {
    let job = Job { total: Atomic::new(0) };
    parallel_for(in job, 4, worker_pure);
    job.total.load(MemoryOrder::SeqCst)
}",
        &["run_pure"],
    ),
    // A sub-slice view passed as an argument needs no element check.
    (
        "views",
        "fn same(in a: Slice[u8], in b: Slice[u8]) -> bool { a.len() == b.len() }
pub fn prefix_same(in x: ChunkSeq[u8], in y: ChunkSeq[u8], n: u64) -> bool { if n <= x.len() && n <= y.len() { same(in x[0..n], in y[0..n]) } else { false } }
pub fn bytes_eq(in a: Slice[u8], in b: Slice[u8]) -> bool { a.eq(in b) }",
        &["bytes_eq", "prefix_same"],
    ),
    // A tuple branch's literals take the other branch's integer kinds.
    (
        "joins",
        "pub fn bounds(n: u64, role: u64, next: u64) -> bool { let (lo, hi) = if role == 0 { (0, n) } else { (role, next) }; lo <= hi }
fn stop() -> Never { loop {} }
fn take(x: u64) -> u64 { x }
pub fn pick(t: u64) -> u64 { let c = if t == 1 { 0 } else if t == 2 { 1 } else { stop() }; take(c) }
pub fn pick2(t: u64) -> u64 { let c = if t == 1 { 0 } else { stop() }; take(c) }
pub fn pick3(t: u64) -> u64 { let c = if t == 1 { 0 } else { 1 }; take(c) }
pub fn done(t: u64) -> Result[Unit, u64] { if t == 0 { return Result::Ok(()); } Result::Err(t) }
const REGS: u64 = 4;
pub fn count(k: u64) -> u64 { let mut r = 0; loop { if r == REGS { break; } r = wrapping_add(r, 1); } k }
pub fn count2(k: u64) -> u64 { let mut r = 0; loop { if r == k { break; } r = wrapping_add(r, 1); } k }
pub fn triple(i: u64, b: u64, v: u64) -> (bool, u64, u64) { if i > b { (true, v, i) } else if i < v { (false, 0, i) } else { (true, 0, i) } }
pub fn first(k: u64) -> u64 { let mut j: u64 = 0; loop { if j >= k { break 0; } j = wrapping_add(j, 1); } }",
        &["bounds", "count", "count2", "done", "first", "pick", "pick2", "pick3", "triple"],
    ),
    // A handler's outgoing row: what its body and clauses use, less its
    // own capability.
    (
        "handlers",
        "pub fn quot(v: u64, d: u64) -> u64 eff [Fail[ArithOverflow]] { handle Fail[RuntimeError] in { v / d + 1 } with { return q => q, raise(e, k) => 0, } }",
        &["quot"],
    ),
    // Result ranges across calls (src/check/call_facts.rs): a bounded
    // callee proves a shift amount and an array index in range.
    (
        "call_ranges",
        "fn low(x: u64) -> u64 { x & 63 }
pub fn shr(v: u64, x: u64) -> u64 { v >> low(x) }
fn lane(x: u64) -> u64 { if x < 4 { x } else { 0 } }
pub fn pick(t: [u64; 4], x: u64) -> u64 { t[lane(x)] }",
        &["lane", "low", "pick", "shr"],
    ),
    // A call with an argument that is not copy forgets the facts of the
    // caller's borrowed bindings (`invalidate_borrowed_facts`).
    (
        "borrowed_facts",
        "fn take(in s: ChunkSeq[u8]) -> u64 { s.len() }
pub fn part(d: u64, in s: ChunkSeq[u8]) -> u64 eff [Fail[RuntimeError]] { if d != 0 { let n = take(in s); n / d } else { 0 } }",
        &["part", "take"],
    ),
    // Or-pattern arms (ebpf's `decode_slot`): each alternative calls its
    // body's callees.
    (
        "or_arms",
        "fn low(x: u64) -> u64 { x }
fn high(x: u64) -> u64 { wrapping_add(x, 1) }
pub fn pick(x: u64) -> u64 { match x & 7 { 4 | 7 => low(x), 5 | 6 => high(x), 0 => 1, _ => 0 } }",
        &["high", "low", "pick"],
    ),
    // Tuple match arms join elementwise (ebpf's `op_src` and `alu_code`): a
    // literal element takes another arm's integer kind.
    (
        "tuple_arms",
        "pub fn src(x: u64, k: u8, s: u8, i: i32) -> (u8, u8, i32) { match x { 0 => (k, 0, i), _ => (k, s, 0) } }
pub fn alu(x: u64, b: i8) -> (u8, i16) { match x { 0 => (1, 0), 1 => (2, 1), _ => (3, widen_i16(b)) } }",
        &["alu", "src"],
    ),
    // A literal handler type bound to a `let` its uses type (`failed` is
    // `u64`): the handler's span takes that kind.
    (
        "handler_literals",
        "fn emit(x: u64) -> u64 { x }
pub fn code(d: u64) -> u64 { let failed = handle Fail[RuntimeError] in { let q = 10 / d; 0 } with { return v => v, raise(e, k) => d, }; emit(wrapping_sub(failed, 1000)) }
pub fn magic(m: u64) -> u64 { let r = handle Fail[RuntimeError] in { let q = 10 / m; if q != 2 { 4 } else { 0 } } with { return x => x, raise(e, k) => 3, }; emit(r) }
pub fn nest(d: u64) -> u64 { handle Fail[RuntimeError] in { handle Fail[ArithOverflow] in { let q = 10 / d; 0 } with { return v => v, raise(e, k) => 1, } } with { return v => v, raise(e, k) => 1, } }",
        &["code", "emit", "magic", "nest"],
    ),
    (
        "floats",
        "pub fn lerp(a: f64, b: f64, t: f64) -> f64 { a + (b - a) * t }
pub fn half(x: f32) -> f32 { x * 0.5 }",
        &["half", "lerp"],
    ),
    // The trait frontend (packages/vesper-stage2/src/traits.ves, #2727):
    // derived and scalar conformances, a trait path call, and a bounded
    // generic's `$mono$` instances.
    (
        "traits",
        "copy struct Edge { a: u32, b: u64 }
impl Ord for Edge {}
impl Eq for Edge {}
fn less[T: mod copy](a: T, b: T) -> bool where T: Ord { match a.cmp(b) { Less => true, _ => false } }
pub fn edge_less(x: u32, y: u32) -> bool { less(Edge { a: x, b: 1 }, Edge { a: y, b: 2 }) }
pub fn num_less(x: u64, y: u64) -> bool { less(x, y) }
pub fn pair_less(x: u64, y: u64) -> bool { less((x, y), (y, x)) }
pub fn same_edge(x: u32) -> bool { Eq::eq(Edge { a: x, b: 0 }, Edge { a: x, b: 1 }) }",
        &["edge_less", "num_less", "pair_less", "same_edge"],
    ),
    // Enum variants named like the builtin traits: Rust appends the trait
    // prelude after its shared-namespace check, so they do not clash.
    (
        "variant_names",
        "copy struct Edge { a: u32 }
impl Eq for Edge {}
enum Cmp { Eq, Ne, Hash }
pub fn same(x: u32) -> bool { Eq::eq(Edge { a: x }, Edge { a: x }) }
pub fn cmp_code(c: Cmp) -> u64 { match c { Cmp::Eq => 1, Cmp::Ne => 2, Cmp::Hash => 3 } }",
        &["same", "cmp_code"],
    ),
    // Literals typed by their context: a widening's target, a tuple branch
    // beside a typed one, and a written tuple type past a diverging arm.
    (
        "literal_contexts",
        "copy struct Span { start: u32, h: u32 }
enum Mark: _ { Missing = 255 }
const KIND: u64 = 3;
fn tag() -> u8 { 7 }
pub fn top(v: u128) -> bool { v <= widen_u128(1) << 127 }
pub fn bounds(has: bool, s: Span, dots: u64) -> u64 {
    let (lo, h) = if has {
        (widen_u64(s.start), s.h)
    } else {
        (dots, 1)
    };
    wrapping_add(lo, widen_u64(h))
}
pub fn kinds(x: u64) -> u64 {
    let (k, m): (u64, u8) = if x == 0 {
        (KIND, tag())
    } else if x == 1 {
        (KIND, Mark::Missing)
    } else {
        return 0;
    };
    wrapping_add(k, widen_u64(m))
}
pub fn ends(at_end: bool, named: bool, s: Span, dots: u64) -> u64 {
    let (end, h) = if at_end {
        if named { (dots, 1) } else { (wrapping_add(dots, 2), 1) }
    } else {
        (widen_u64(s.start), s.h)
    };
    wrapping_add(end, widen_u64(h))
}
pub fn first(c: bool, byte: u8) -> u8 {
    let v = loop {
        if c {
            break 0;
        }
        break byte;
    };
    v
}",
        &["top", "bounds", "kinds", "ends", "first"],
    ),
    // The vector intrinsics: shapes from `[T, N]`, from the first operand
    // and from conversions, and the slice loads and stores, which may fail.
    (
        "vectors",
        "pub fn lanes(x: u32) -> u64 eff [Isa[Baseline128]] {
    let v = Vec::splat[u32, 4](x);
    let w = Vec::add(v, Vec::splat[u32, 4](1));
    let m = Vec::lt(v, w);
    let bits = Vec::to_bits(Vec::from_bits(w));
    let s = Vec::select(Mask::not(m), v, bits);
    wrapping_add(Mask::count(m), widen_u64(Vec::reduce_add(s)))
}
pub fn picks(x: f32) -> f32 eff [Isa[Baseline128]] {
    let v = Vec::from[f32, 4](x, 1.0, 2.0, 3.0);
    let r = Vec::replace(v, 1, 0.5);
    let s = Vec::shuffle(r, 3, 2, 1, 0);
    Vec::extract(s, 0)
}
pub fn shifts(inout s: Slice[u64], at: u64) eff [Isa[Baseline128], Fail[RuntimeError]] {
    let v = Vec::load[u64, 2](in s, at);
    Vec::store(inout s, at, Vec::shl(v, 1));
}
pub fn any_low(m: u64) -> bool eff [Isa[Baseline128]] {
    Mask::any(Mask::active[u64, 2](0, m))
}
pub fn wide() -> bool { Isa::supported[Avx2]() }",
        &["lanes", "picks", "shifts", "any_low", "wide"],
    ),
    // `a.set(i, v)` on an array is the element write `a[i] = v`.
    (
        "array_set",
        "struct Report { words: [u64; 4] }
pub fn put(inout r: Report, at: u64, v: u64) eff [Fail[RuntimeError]] { r.words.set(at, v); }
pub fn first(v: u8) -> u8 {
    let mut a: [u8; 2] = [0, 0];
    a.set(0, v);
    a[0]
}
pub fn wide(v: u128) -> u128 {
    let mut a: [(u128, u128); 2] = [(v, v), (v, v)];
    a.set(0, (1, 2));
    let (x, _) = a[0];
    x
}",
        &["put", "first", "wide"],
    ),
];

fn build_driver(dir: &Path) -> PathBuf {
    let package = dir.join("driver");
    std::fs::create_dir_all(package.join("src")).unwrap();
    let path = |p: &str| serde_json::to_string(repo().join(p).to_str().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        format!(
            "[package]\nname = \"@test/stage2-calls-driver\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n\
             [dependencies]\n\
             \"@vesper/check-data\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper/export-build\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper/place-ir\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper-std/env\" = {{ version = \"^0.1\", path = {} }}\n\
             \"@vesper-std/fs\" = {{ version = \"^0.1\", path = {} }}\n",
            path("packages/vesper-check-data"),
            path("packages/vesper-export-build"),
            path("packages/vesper-place-ir"),
            path("packages/vesper-std/env"),
            path("packages/vesper-std/fs"),
        ),
    )
    .unwrap();
    std::fs::write(package.join("src/main.ves"), DRIVER).unwrap();
    let binary = dir.join("stage2-calls-driver");
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("build")
        .arg(&package)
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    binary
}

/// The calls input the Rust compiler encodes for the package at `dir`'s
/// library task over `roots`, optimized, from its first lowering.
fn rust_input(dir: &Path, roots: &[&str]) -> Result<Vec<u8>, String> {
    let p = vesper::packages::load(dir).map_err(|e| format!("{e:?}"))?;
    if !p.ok() {
        return Err(format!("{:?} {:?}", p.diagnostics, p.manifest_errors));
    }
    let tasks: Vec<(String, u64)> = roots
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let place = if i == 0 {
                LIBRARY_TASK
            } else {
                MORE_ROOTS_TASK
            };
            (r.to_string(), OPTIMIZE_TASK | place)
        })
        .collect();
    let encode = |world: &vesper::check::World| {
        let program = vesper::ir_swap::lower(world);
        codegen_calls_words::calls_input_flags_wide(world, &program, &tasks)
            .ok_or_else(|| "Rust does not encode the library".to_string())
    };
    // The `.vsys` imports `vesper build --lib` reads: the root source's
    // `@export vsys` directives and each package's `[package] vsys`
    // (native_export.rs `compile_package_module`).
    let root_source = std::fs::read_to_string(dir.join("src/lib.ves")).unwrap_or_default();
    let mut directives = vesper::native::export::Directives::parse(&root_source, None)
        .map_err(|e| format!("directives: {e}"))?;
    directives
        .add_packages(&p.vsys, None)
        .map_err(|e| format!("directives: {e}"))?;
    if directives.vsys.is_empty() {
        let checked = vesper::check::check(&p.module);
        if let Some(d) = checked.diagnostics.first() {
            return Err(format!(
                "Rust's checker: {} diagnostics, first {d:?}",
                checked.diagnostics.len()
            ));
        }
        // `vesper build` rewrites the module with the AST optimizer and checks
        // it again; Stage 2's calls input does the same (`ast_optimize`).
        let mut module = p.module.clone();
        if vesper::optimize::optimize(&mut module, &checked.expression_types) {
            let again = vesper::check::check(&module);
            if let Some(d) = again.diagnostics.first() {
                return Err(format!("Rust's checker after the AST optimizer: {d:?}"));
            }
            return encode(&again.world);
        }
        return encode(&checked.world);
    }
    // A library with `.vsys` imports checks its `Ffi` calls against them
    // (native_export.rs `compile_foreign`).
    let mut imports = vesper::ffi_lowering::Imports::new();
    for v in &directives.vsys {
        imports
            .add(&v.source, v.handler)
            .map_err(|e| format!("{}: {e}", v.library))?;
    }
    let checked = vesper::ffi_lowering::check_module(&p.module, &imports)
        .map_err(|e| format!("Rust's foreign checker: {e}"))?;
    checked
        .with_lowering(None, encode)
        .map_err(|e| e.to_string())
}

/// What comparing one library found.
#[derive(Default)]
struct Tally {
    same_calls: usize,
    same_fns: usize,
    failures: Vec<String>,
    differing: Vec<String>,
}

/// The two readers of a calls input.
struct Readers {
    calls: Entry,
    dump: Entry,
}

impl Readers {
    fn load() -> Readers {
        Readers {
            calls: Package::load("packages/vesper-codegen-calls").entry("codegen_calls_text", true),
            dump: Package::load("packages/vesper-place-ir").entry("place_ir_dump", true),
        }
    }
}

/// Runs the Stage 2 driver on the package at `package` over `roots` and
/// compares its calls input with Rust's.
fn compare(
    t: &mut Tally,
    driver: &Path,
    readers: &Readers,
    scratch: &Path,
    library: &str,
    package: &Path,
    roots: &[&str],
) {
    let roots_file = scratch.join(format!("{library}.roots"));
    std::fs::write(&roots_file, roots.join("\n")).unwrap();
    let out = scratch.join(format!("{library}.calls"));
    let status = Command::new(driver)
        .arg(package)
        .arg(&roots_file)
        .arg("1")
        .arg(&out)
        .arg(std::env::consts::OS)
        .status()
        .unwrap();
    let written = std::fs::read(&out).unwrap_or_default();
    match status.code() {
        Some(0) => {}
        Some(c) => {
            let why = DECLINES.get(c as usize).copied().unwrap_or("?");
            t.failures.push(format!(
                "{library}: declined: {why}: {}",
                String::from_utf8_lossy(&written)
            ));
            return;
        }
        None => panic!("{library}: the driver was killed"),
    }
    let rust = match rust_input(package, roots) {
        Ok(r) => r,
        Err(e) => {
            t.failures.push(format!("{library}: {e}"));
            return;
        }
    };
    let (rust_calls, stage2_calls) = (readers.calls.text(&rust), readers.calls.text(&written));
    if rust_calls != stage2_calls {
        t.failures.push(format!(
            "{library}: instances or declarations differ\nRust:\n{rust_calls}\nStage 2:\n{stage2_calls}"
        ));
        return;
    }
    t.same_calls += 1;
    let rust_fns = functions(&readers.dump.text(&rust));
    let stage2_fns = functions(&readers.dump.text(&written));
    let mut missing = vec![];
    // Nothing names a nested function but its span order, which Stage 2's
    // module order changes: one whose body some unmatched nested function
    // of Stage 2's has is the same function.
    let nested = |n: &str| NESTED.iter().any(|p| n.contains(p));
    let mut spare: Vec<&Vec<String>> = stage2_fns
        .iter()
        .filter(|(n, b)| nested(n) && !rust_fns.get(*n).is_some_and(|r| same_body(r, b)))
        .map(|(_, b)| b)
        .collect();
    for (name, body) in &rust_fns {
        match stage2_fns.get(name) {
            Some(b) if same_body(body, b) => t.same_fns += 1,
            Some(_) if nested(name) && spare.iter().any(|b| same_body(body, b)) => {
                let at = spare.iter().position(|b| same_body(body, b)).unwrap();
                spare.swap_remove(at);
                t.same_fns += 1;
            }
            Some(b) => {
                if std::env::var_os(SHOW_DIFFS).is_some() {
                    eprintln!(
                        "{library}::{name}\nRust:\n{}\nStage 2:\n{}",
                        body.join("\n"),
                        b.join("\n")
                    );
                }
                t.differing.push(format!("{library}::{name}"))
            }
            None => missing.push(name.as_str()),
        }
    }
    if !missing.is_empty() {
        let extra: Vec<&str> = stage2_fns
            .keys()
            .filter(|n| !rust_fns.contains_key(*n))
            .map(String::as_str)
            .collect();
        t.failures.push(format!(
            "{library}: Stage 2 did not lower {} functions: {}; it lowered {} others: {}",
            missing.len(),
            missing.join(" "),
            extra.len(),
            extra.join(" ")
        ));
    }
}

/// A line that starts another module file of a probe library: the name
/// follows it (`//// file: kinds.ves`).
const FILE_MARKER: &str = "//// file: ";

/// A small library as a package directory: `src/lib.ves`, then one more
/// module file per [`FILE_MARKER`] line of `source`.
fn one_file_package(scratch: &Path, library: &str, source: &str) -> PathBuf {
    let package = scratch.join(format!("pkg-{library}"));
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        format!(
            "[package]\nname = \"@port/{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
            library.replace('_', "-")
        ),
    )
    .unwrap();
    let mut files = vec![("lib.ves", String::new())];
    for line in source.lines() {
        match line.strip_prefix(FILE_MARKER) {
            Some(name) => files.push((name.trim(), String::new())),
            None => {
                let text = &mut files.last_mut().unwrap().1;
                text.push_str(line);
                text.push('\n');
            }
        }
    }
    for (name, text) in files {
        std::fs::write(package.join("src").join(name), text).unwrap();
    }
    package
}

#[cfg(unix)]
#[test]
fn stage2_calls_inputs_read_as_rust_ones() {
    let scratch = std::env::temp_dir().join(format!("vesper-stage2-calls-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let driver = build_driver(&scratch);
    let readers = Readers::load();
    let mut t = Tally::default();
    for (library, source, roots) in LIBRARIES {
        let package = one_file_package(&scratch, library, source);
        compare(
            &mut t, &driver, &readers, &scratch, library, &package, roots,
        );
    }
    let _ = std::fs::remove_dir_all(&scratch);
    eprintln!(
        "stage2 calls inputs: {} of {} libraries with Rust's instances and \
         declarations; {} functions lowered as Rust lowers them, {} differ ({})",
        t.same_calls,
        LIBRARIES.len(),
        t.same_fns,
        t.differing.len(),
        t.differing.join(", ")
    );
    assert!(t.failures.is_empty(), "{}", t.failures.join("\n\n"));
    assert!(
        t.same_fns >= MIN_SAME_FUNCTIONS,
        "only {} functions lowered as Rust lowers them",
        t.same_fns
    );
}

/// `STAGE2_CALLS_PORTS` limits the port corpus to a comma-separated list
/// of libraries (the default is all of them).
const PORTS_ENV: &str = "STAGE2_CALLS_PORTS";

/// `STAGE2_CALLS_FAILURES=<file>` writes every port failure there.
const FAILURES_ENV: &str = "STAGE2_CALLS_FAILURES";

/// The export roots of a port: its interface's functions, in name order,
/// as `vesper build --lib` writes them (`native_export::object`).
fn port_roots(port: &ports::Port, input: &Path, scratch: &Path) -> Result<Vec<String>, String> {
    let library = port.1;
    let json = scratch.join(format!("{library}.json"));
    let out = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .args(["build", "--no-opt", "--lib", "--lib-name", library])
        .arg(input)
        .arg("-o")
        .arg(scratch.join(format!("{library}.o")))
        .arg("--interface")
        .arg(&json)
        .output()
        .map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let text = std::fs::read_to_string(&json).map_err(|e| e.to_string())?;
    let interface: serde_json::Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    let mut names: Vec<String> = interface["functions"]
        .as_array()
        .map(|fs| {
            fs.iter()
                .filter_map(|f| f["name"].as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default();
    names.sort();
    Ok(names)
}

/// The port libraries (tests/self_host_codegen_export/ports.rs), each over
/// its export roots. Reports how far Stage 2's calls inputs are from
/// Rust's; the floor is [`MIN_SAME_PORT_FUNCTIONS`].
#[cfg(unix)]
#[test]
fn stage2_port_calls_inputs_read_as_rust_ones() {
    let scratch =
        std::env::temp_dir().join(format!("vesper-stage2-port-calls-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let driver = build_driver(&scratch);
    let readers = Readers::load();
    let mut t = Tally::default();
    let selected = |library: &str| match std::env::var(PORTS_ENV) {
        Ok(list) if !list.is_empty() => list.split(',').any(|l| l.trim() == library),
        _ => true,
    };
    let mut libraries = 0;
    for port in ports::PORTS.iter().filter(|p| selected(p.1)) {
        let library = port.1;
        libraries += 1;
        let input = ports::port_input(port, &repo(), &scratch).unwrap();
        let roots = match port_roots(port, &input, &scratch) {
            Ok(r) => r,
            Err(e) => {
                t.failures
                    .push(format!("{library}: Rust build failed: {e}"));
                continue;
            }
        };
        let package = if input.is_dir() {
            input
        } else {
            one_file_package(&scratch, library, &std::fs::read_to_string(&input).unwrap())
        };
        let roots: Vec<&str> = roots.iter().map(String::as_str).collect();
        let before = (t.same_fns, t.differing.len(), t.failures.len());
        compare(
            &mut t, &driver, &readers, &scratch, library, &package, &roots,
        );
        eprintln!(
            "{library}: {} same, {} differ{}",
            t.same_fns - before.0,
            t.differing.len() - before.1,
            if t.failures.len() > before.2 {
                format!(", {}", t.failures[before.2].lines().next().unwrap_or(""))
            } else {
                String::new()
            }
        );
    }
    let _ = std::fs::remove_dir_all(&scratch);
    if let Some(path) = std::env::var_os(FAILURES_ENV) {
        std::fs::write(path, t.failures.join("\n\n")).unwrap();
    }
    eprintln!(
        "stage2 port calls inputs: {} of {libraries} libraries with Rust's instances and \
         declarations; {} functions lowered as Rust lowers them, {} differ; {} failures",
        t.same_calls,
        t.same_fns,
        t.differing.len(),
        t.failures.len()
    );
    assert!(
        t.same_fns >= MIN_SAME_PORT_FUNCTIONS,
        "only {} port functions lowered as Rust lowers them",
        t.same_fns
    );
    // Every port library has Rust's instances and declarations (ebpf was
    // the last, until or-pattern arms kept their callees).
    assert!(t.failures.is_empty(), "{}", t.failures.join("\n\n"));
}

/// The calls section's world-flags bit for element views
/// (packages/vesper-export-build/src/calls_input.ves `WORLD_ELEMENT_VIEWS`).
const WORLD_ELEMENT_VIEWS: u64 = 4;

/// Libraries with and without element-view matches (src/seq/check.rs
/// `element_view_scrutinee`): a `try_get` match on copy elements is not a
/// view; one on non-copy elements and any `try_get_mut` match are.
/// Each library with whether it has a view.
const ELEMENT_VIEW_LIBRARIES: &[(&str, &str, bool)] = &[
    (
        "copy_reads",
        "pub fn at(i: u64) -> u64 { let mut v = ChunkSeq::new[u64](); v.push(i); match v.try_get(0) { Option::Some(x) => x, Option::None => 0 } }",
        false,
    ),
    (
        "nested_view",
        "pub fn width(i: u64) -> u64 { let mut v = ChunkSeq::new[ChunkSeq[u8]](); v.push(ChunkSeq::new[u8]()); match v.try_get(i) { Option::Some(s) => s.len(), Option::None => 0 } }",
        true,
    ),
    (
        "mut_view",
        "pub fn bump(i: u64) -> u64 { let mut v = ChunkSeq::new[u64](); v.push(i); match v.try_get_mut(0) { Option::Some(x) => { x = wrapping_add(x, 1); }, Option::None => {} } v.len() }",
        true,
    ),
    (
        "checked_copy_read",
        "pub fn at(i: u64) -> u64 { let mut v = ChunkSeq::new[u64](); v.push(i); v[?0] ?? 0 }",
        false,
    ),
    (
        "checked_write",
        "pub fn bump(i: u64) -> bool { let mut v = ChunkSeq::new[u64](); v.push(i); v[?0] = 9u64 }",
        true,
    ),
];

/// Stage 2 sets the element-views world flag exactly when Rust's checker
/// records an element view.
#[cfg(unix)]
#[test]
fn stage2_element_view_flag_matches_rust() {
    let scratch = std::env::temp_dir().join(format!("vesper-stage2-views-{}", std::process::id()));
    std::fs::create_dir_all(&scratch).unwrap();
    let driver = build_driver(&scratch);
    let mut wrong = vec![];
    for (library, source, views) in ELEMENT_VIEW_LIBRARIES {
        let package = one_file_package(&scratch, library, source);
        let p = vesper::packages::load(&package).unwrap();
        let checked = vesper::check::check(&p.module);
        assert!(
            checked.diagnostics.is_empty(),
            "{library}: {:?}",
            checked.diagnostics
        );
        let rust = !checked.world.element_views.is_empty();
        assert_eq!(rust, *views, "{library}: Rust's element views");
        let roots = scratch.join(format!("{library}.roots"));
        std::fs::write(
            &roots,
            source
                .split("pub fn ")
                .nth(1)
                .unwrap()
                .split('(')
                .next()
                .unwrap(),
        )
        .unwrap();
        let out = scratch.join(format!("{library}.flags"));
        let status = Command::new(&driver)
            .arg(&package)
            .arg(&roots)
            .arg("1")
            .arg(&out)
            .arg(std::env::consts::OS)
            .arg("flags")
            .status()
            .unwrap();
        assert!(
            status.success(),
            "{library}: the driver declined ({status})"
        );
        let bytes = std::fs::read(&out).unwrap();
        let flags = u64::from_le_bytes(bytes[..8].try_into().unwrap());
        let stage2 = flags & WORLD_ELEMENT_VIEWS != 0;
        if stage2 != rust {
            wrong.push(format!("{library}: Rust {rust}, Stage 2 {stage2}"));
        }
    }
    let _ = std::fs::remove_dir_all(&scratch);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
