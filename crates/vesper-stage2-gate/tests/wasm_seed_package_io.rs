//! Rust exit gap wave 1 lane 10 (#1508): the standard I/O libraries
//! (`.vsys` `StdEnv` of @vesper-std/env and `StdFs` of @vesper-std/fs) in
//! `@vesper/wasm-backend`, lowered over WASI 0.2
//! (packages/vesper-wasm-backend/src/host.ves), and Stage 2 run as a
//! library and under the seed's C runner. Stage A (today's
//! `@vesper/stage2`, built by the committed seed) builds every program, and
//! Wasmtime runs it with fresh preopened directories, arguments and
//! environment variables. Moved from the root package (#2904), where the
//! Rust front end fed the backend: the file-system programs' answers are
//! the native host's (the JIT bound to the reference `vstd_fs_*` host, on
//! Linux, whose errnos the shim reports) and the heap programs' are the
//! Rust evaluator's, recorded at the move.
#[path = "support/goldens.rs"]
mod goldens;
mod support;
#[path = "support/vwasm.rs"]
mod vwasm;

use std::path::{Path, PathBuf};
use support::packages::write_probe;
use support::programs::{absolute_preopen, answer, build, build_dir, guest_name, manifest};
use support::{
    COMPONENT_HEADER, Ctx, ENTRY_INTERFACE, fresh, narrow_stage_a, remove_stage2_sidecars, repo,
    run, run_stage2_wasmtime_cli, wasmtime_cli_bin, with_large_stack,
};
use vwasm::build_runner;

/// The `@vesper-std` libraries of a program over `StdFs`.
const FS: &[&str] = &["fs"];
/// The `@vesper-std` libraries of a program over `StdEnv`.
const ENV: &[&str] = &["env"];

/// Stage A's component for the program `src` over the `@vesper-std`
/// libraries `std_libs`, or a panic naming `stem`.
fn build_std(stem: &str, std_libs: &[&str], src: &str) -> Vec<u8> {
    build(stem, &manifest(stem, std_libs, &[]), src)
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"))
}

fn with_base(src: &str, base: &str) -> String {
    src.replace("BASE", base)
}

// Exercise the real parser and interner. The supplied type always says
// u64 so a source cast, another suffix or a wide magnitude has to fail
// the optimizer's independent marker and literal checks.
#[test]
fn tail_arena_reads_only_parser_generated_word_literals() {
    const PROBE: &str = r#"
use @vesper/ast::{
    ExprNode, Lit, ListRef, EX_LITERAL, EX_UNARY, EX_CALL, EX_FIELD, EX_BLOCK, LIT_INT, expr_at, fn_node_at, item_at, none
};
use @vesper/ast::lower::{lower_source, fold_integer_suffix_kind};
use @vesper/egraph::arena::{
    ArenaRequest, ArenaBump, ArenaSyntax, arena_suffix, arena_checked_word, arena_u64_name
};
use @vesper/optimize::input::{TypeRow};
use @vesper/optimize::arena_storage::{node_at, value_at, install, eligible_body, next_eligible};

const EX_HANDLE: u8 = 16;
const U64_CODE: u8 = 3;
const MAX_WORD: u64 = 18446744073709551615;

fn installation(token: u64, code: u8, absent: u32, work: u64, in marker: Str, expected: bool) -> bool {
    let mut nodes = ChunkSeq::new[ExprNode]();
    let mut values = ChunkSeq::new[Lit]();
    let mut lists = ChunkSeq::new[ListRef]();
    let mut rows = ChunkSeq::new[TypeRow]();
    let mut offsets = ChunkSeq::new[u64]();
    let root = ExprNode { kind: EX_HANDLE, start: 0, end: 10, a: 0, b: 7, c: 1, d: 3, e: 0 };
    nodes.push(root);
    nodes.push(ExprNode { kind: EX_UNARY, start: 1, end: 2, a: 0, b: 2, c: 0, d: 0, e: 0 });
    nodes.push(ExprNode { kind: EX_LITERAL, start: 1, end: 1, a: 0, b: 0, c: 0, d: 0, e: 0 });
    nodes.push(ExprNode { kind: EX_BLOCK, start: 3, end: 9, a: 0, b: 4, c: 0, d: absent, e: 0 });
    nodes.push(ExprNode { kind: EX_CALL, start: 4, end: 8, a: 0, b: 0, c: 0, d: 0, e: 0 });
    values.push(Lit { kind: LIT_INT, neg: false, bits: 5, hi: 0 });
    lists.push(ListRef { first: 0, len: 0 });
    rows.push(TypeRow { start: 1, end: 2, code: U64_CODE });
    rows.push(TypeRow { start: 4, end: 8, code });
    offsets.push(0);
    offsets.push(9);
    let tags = ArenaSyntax {
        absent, block_kind: EX_BLOCK, call_kind: EX_CALL, field_kind: EX_FIELD,
        word_type: U64_CODE, integer_kind: LIT_INT
    };
    let request = ArenaRequest { handler: 0, token, cursor: 5, limit: 8, alignment: 1, bytes: 3 };
    let bump = ArenaBump { handler: 0, token, address: 5, next: 8, work };
    let installed = install(
        inout nodes, inout values, in rows, in lists, in tags, in offsets, in marker.as_bytes(),
        1, 0, EX_UNARY, EX_LITERAL, in request, in bump
    );
    let h = node_at(in nodes, 0);
    if installed != expected || h.b != 7 || value_at(in values, 0).bits != 5 {
        return false;
    }
    if !expected {
        return nodes.len() == 5 && values.len() == 1 && h.c == 1 && h.d == 3;
    }
    nodes.len() == 10 && values.len() == 3 && h.c == 6 && h.d == 9
        && node_at(in nodes, 9).b == 8 && node_at(in nodes, 8).start == 4
        && value_at(in values, 1).bits == 8 && value_at(in values, 2).bits == 5
}

fn installs() -> bool {
    installation(7, U64_CODE, 10, 3, "widen_u64", true)
        && installation(7, U64_CODE, 9, 3, "widen_u64", false)
        && installation(8, U64_CODE, 10, 3, "widen_u64", false)
        && installation(7, 0, 10, 3, "widen_u64", false)
        && installation(7, U64_CODE, 10, 3, "widen_i64", false)
        && installation(7, U64_CODE, 10, 2, "widen_u64", false)
        && installation(7, U64_CODE, 10, MAX_WORD, "widen_u64", false)
}

const FUNCTION_KIND: u8 = 2;

fn eligible(in source: Str, index: u64, kind: u8) -> bool {
    let parsed = lower_source(in source);
    let a = parsed.ast;
    let body = eligible_body(
        in a.m_items, in a.items.items, in a.fns.items, in a.effects.items,
        in a.lists.items, kind, none(), index
    );
    match body {
        Some(id) => id != none() && id == fn_node_at(in a, item_at(in a, index).node).body,
        None => false,
    }
}

fn scan_matches(in source: Str, start: u64, limit: u64, expected: u64) -> bool {
    let parsed = lower_source(in source);
    let a = parsed.ast;
    let (next, body) = next_eligible(
        in a.m_items, in a.items.items, in a.fns.items, in a.effects.items,
        in a.lists.items, FUNCTION_KIND, none(), start, limit
    );
    match body {
        Some(id) => expected != MAX_WORD && next == expected +% 1
            && id == fn_node_at(in a, item_at(in a, expected).node).body,
        None => expected == MAX_WORD && next == limit,
    }
}

fn traversal() -> bool {
    let source = "fn p(x: u64) -> u64 { x } fn f() -> u64 { 1u64 } fn g[T]() -> u64 { 0u64 } fn h() -> u64 { 2u64 }";
    scan_matches(in source, 0, 4, 1)
        && scan_matches(in source, 2, 4, 3)
        && scan_matches(in source, 0, 1, MAX_WORD)
        && scan_matches(in source, 0, 0, MAX_WORD)
        && scan_matches(in source, 1, 1, MAX_WORD)
        && scan_matches(in source, 4, 1, MAX_WORD)
        && scan_matches(in source, MAX_WORD -% 1, MAX_WORD, MAX_WORD)
        && scan_matches(in source, MAX_WORD, MAX_WORD, MAX_WORD)
}

fn eligibility() -> bool {
    let local = "fn f() -> u64 { 1u64 }";
    eligible(in local, 0, FUNCTION_KIND)
        && !eligible(in local, 1, FUNCTION_KIND)
        && !eligible(in local, MAX_WORD, FUNCTION_KIND)
        && !eligible(in local, 0, 0)
        && !eligible("fn f(x: u64) -> u64 { x }", 0, FUNCTION_KIND)
        && !eligible("fn f[T]() -> u64 { 0u64 }", 0, FUNCTION_KIND)
        && !eligible("fn f() -> u64 eff [Clock] { 1u64 }", 0, FUNCTION_KIND)
}

fn projections() -> bool {
    let mut nodes = ChunkSeq::new[ExprNode]();
    nodes.push(ExprNode { kind: 1, start: 2, end: 3, a: 4, b: 5, c: 6, d: 7, e: 8 });
    let mut values = ChunkSeq::new[Lit]();
    values.push(Lit { kind: 9, neg: true, bits: MAX_WORD, hi: 10 });
    let n = node_at(in nodes, 0);
    let v = value_at(in values, 0);
    n.kind == 1 && n.start == 2 && n.end == 3 && n.a == 4 && n.b == 5
        && n.c == 6 && n.d == 7 && n.e == 8
        && v.kind == 9 && v.neg && v.bits == MAX_WORD && v.hi == 10
        && node_at(in nodes, 1).kind == 0 && value_at(in values, 1).bits == 0
}

fn test_value(in source: Str, expected: bool, bits: u64) -> bool {
    let parsed = lower_source(in source);
    let a = parsed.ast;
    if node_at(in a.exprs.items, none()).kind != 0 || value_at(in a.lits.items, none()).kind != 0 {
        return false;
    }
    if arena_u64_name(in a.names.starts, in a.names.text.as_bytes(), a.names.len(), none()) {
        return false;
    }
    let f = fn_node_at(in a, item_at(in a, 0).node);
    let id = expr_at(in a, f.body).b;
    let suffix = arena_suffix(
        in |i| node_at(in a.exprs.items, i), in a.names.starts,
        in a.names.text.as_bytes(), a.names.len(), id, EX_UNARY, EX_LITERAL
    );
    let parsed_suffix = match fold_integer_suffix_kind(in a, id) {
        Some(kind) => arena_u64_name(in a.names.starts, in a.names.text.as_bytes(), a.names.len(), kind),
        None => false,
    };
    let tags = ArenaSyntax {
        absent: none(), block_kind: EX_BLOCK, call_kind: EX_CALL, field_kind: EX_FIELD,
        word_type: U64_CODE, integer_kind: LIT_INT
    };
    let read = arena_checked_word(
        in |i| node_at(in a.exprs.items, i),
        in |i| value_at(in a.lits.items, i),
        in |lo, hi| U64_CODE,
        in tags,
        in a.names.starts, in a.names.text.as_bytes(), a.names.len(), id, EX_UNARY, EX_LITERAL
    );
    if parsed_suffix != suffix { return false; }
    match read {
        Some(v) => expected && bits == v,
        None => !expected,
    }
}

pub fn main() -> u64 {
    if !test_value("fn f() -> u64 { 0u64 }", true, 0) { return 1; }
    if !test_value("fn f() -> u64 { 18446744073709551615u64 }", true, MAX_WORD) { return 2; }
    if !test_value("fn f() -> u64 { 18446744073709551616u64 }", false, 0) { return 3; }
    if !test_value("fn f() -> u64 { 42 }", false, 0) { return 4; }
    if !test_value("fn f() -> u64 { widen_u64(42) }", false, 0) { return 5; }
    if !test_value("fn f() -> u64 { 42u32 }", false, 0) { return 6; }
    if !test_value("fn f() -> u64 { -42i64 }", false, 0) { return 7; }
    if !test_value("fn f() -> u64 { 0x2Au64 }", true, 42) { return 8; }
    if !projections() { return 9; }
    if !installs() { return 10; }
    if !eligibility() { return 11; }
    if !traversal() { return 12; }
    0
}
"#;
    with_large_stack(|| {
        let stem = "tail-arena-word";
        let component = build(
            stem,
            &manifest(stem, &[], &["ast", "egraph", "optimize"]),
            PROBE,
        )
        .unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 0);
    });
}

#[test]
fn tail_arena_type_rows_refuse_narrowing_and_conflicts() {
    const PROBE: &str = r#"
use @vesper/optimize::input::{TypeRow, type_code, append_type_row, type_rows_ready, checked_type_rows};

const TRIAL_ROWS: u64 = 4097;

fn check(first: u64, last: u64, code: u64, valid: bool) -> bool {
    let mut words = ChunkSeq::new[u64]();
    words.push(1);
    words.push(2);
    words.push(3);
    words.push(first);
    words.push(last);
    words.push(code);
    let mut rows = ChunkSeq::new[TypeRow]();
    let first_ok = append_type_row(inout rows, in words, true);
    if !first_ok || type_rows_ready(in rows, in words, first_ok) { return false; }
    let second_ok = append_type_row(inout rows, in words, first_ok);
    if type_rows_ready(in rows, in words, second_ok) != valid { return false; }
    let (accepted, result) = checked_type_rows(in words);
    if accepted != valid || result.len() != rows.len() { return false; }
    words.push(0);
    let (unchecked, truncated) = checked_type_rows(in words);
    !unchecked && truncated.len() == rows.len() && !type_rows_ready(in rows, in words, true)
}

pub fn main() -> u64 {
    if !check(1, 2, 3, true) { return 1; }
    if !check(1, 2, 4, false) { return 2; }
    if !check(1, 1, 3, false) { return 3; }
    if !check(0, 2, 3, false) { return 4; }
    if !check(4, 2, 3, false) { return 5; }
    if !check(3, 4, 259, false) { return 6; }
    if !check(4294967296, 4294967297, 3, false) { return 7; }
    if !check(3, 4294967296, 3, false) { return 8; }
    if !check(4294967295, 4294967295, 255, true) { return 9; }
    if !check(1, 3, 1, true) { return 10; }
    let mut rows = ChunkSeq::new[TypeRow]();
    let words = ChunkSeq::new[u64]();
    if !type_rows_ready(in rows, in words, true) { return 11; }
    if append_type_row(inout rows, in words, true) { return 12; }
    let (empty, none) = checked_type_rows(in words);
    if !empty || none.len() != 0 { return 13; }
    let mut data = ChunkSeq::new[u64]();
    for i in 0..TRIAL_ROWS {
        data.push(i);
        data.push(i +% 1);
        data.push(3);
    }
    let (ready, table) = checked_type_rows(in data);
    if !ready || table.len() != TRIAL_ROWS { return 14; }
    if type_code(in table, wrapping_u32(TRIAL_ROWS -% 1), wrapping_u32(TRIAL_ROWS)) != 3 { return 15; }
    0
}
"#;
    with_large_stack(|| {
        let stem = "tail-arena-rows";
        let component = build(stem, &manifest(stem, &[], &["optimize"]), PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 0);
    });
}

#[test]
fn tail_arena_checker_window_checks_bounds_before_allocating() {
    const STEM: &str = "arena-window";
    const PROBE: &str = r#"
use @vesper/check-data::world::{SpanRow};
use @vesper/check-lower-input::{optimizer_window, NO_SPAN_LIMIT};

fn selected(in rows: ChunkSeq[SpanRow], lo: u64, hi: u64, start: u64, end: u64) -> bool {
    let answer = match optimizer_window(in rows, lo, hi) {
        None => return false,
        Some(value) => value,
    };
    let (first, last, count) = answer;
    first == start && last == end && count == end -% start
}

pub fn main() -> u64 {
    let mut rows = ChunkSeq::new[SpanRow]();
    if !selected(in rows, 0, NO_SPAN_LIMIT, 0, 0) { return 1; }
    rows.push(SpanRow { start: 0, end: 1, ty: 1 });
    rows.push(SpanRow { start: 5, end: 6, ty: 2 });
    rows.push(SpanRow { start: 5, end: 7, ty: 3 });
    rows.push(SpanRow { start: NO_SPAN_LIMIT, end: NO_SPAN_LIMIT, ty: 4 });
    if !selected(in rows, 5, 5, 1, 3) { return 2; }
    if !selected(in rows, 1, 4, 1, 1) { return 3; }
    if !selected(in rows, NO_SPAN_LIMIT, NO_SPAN_LIMIT, 3, 4) { return 4; }
    if !selected(in rows, 0, NO_SPAN_LIMIT -% 1, 0, 3) { return 5; }
    if let Some(_) = optimizer_window(in rows, NO_SPAN_LIMIT, 0) { return 6; }
    if let Some(_) = optimizer_window(in rows, 4, 3) { return 7; }
    42
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["check-data", "check-lower-input"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn tail_arena_span_lookup_preserves_duplicate_selection_and_boundaries() {
    const PROBE: &str = r#"
use @vesper/optimize::input::{TypeRow, type_code, span_code};

pub fn main() -> u64 {
    let mut rows = ChunkSeq::new[TypeRow]();
    if type_code(in rows, 1, 3) != 0 { return 1; }
    rows.push(TypeRow { start: 1, end: 2, code: 2 });
    rows.push(TypeRow { start: 1, end: 3, code: 3 });
    rows.push(TypeRow { start: 1, end: 3, code: 4 });
    rows.push(TypeRow { start: 4, end: 5, code: 5 });
    // The old binary search reads the upper middle of this even-sized
    // interval first. Conflicting duplicates expose a change in that rule.
    if type_code(in rows, 1, 2) != 2 || type_code(in rows, 1, 3) != 4
        || type_code(in rows, 4, 5) != 5 || type_code(in rows, 1, 4) != 0
        || type_code(in rows, 0, 1) != 0 || type_code(in rows, 5, 6) != 0
    { return 2; }
    let max: u64 = 18446744073709551615;
    let last = span_code(
        in |in _rows, i| Some(TypeRow { start: if i == max -% 1 { 1 } else { 0 }, end: 1, code: 42 }),
        in rows, max, 1, 1
    );
    let first = span_code(
        in |in _rows, i| Some(TypeRow { start: if i == 0 { 0 } else { 1 }, end: 1, code: 42 }),
        in rows, max, 0, 1
    );
    if last != 42 || first != 42 { return 3; }
    let hole = span_code(in |in _rows, i| if i == 1 { None } else {
        Some(TypeRow { start: 0, end: 1, code: 42 })
    }, in rows, 2, 0, 1);
    if hole != 0 { return 4; }
    0
}
"#;
    with_large_stack(|| {
        let stem = "tail-arena-spans";
        let component = build(stem, &manifest(stem, &[], &["optimize"]), PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 0);
    });
}

#[test]
fn tail_arena_witness_checks_the_extracted_bump() {
    const PROBE: &str = r#"
use @vesper/egraph::arena::{
    ArenaRequest, ArenaBump, ArenaPattern, ArenaNode, ArenaLiteral, ArenaSyntax, BYTE_ALIGNMENT,
    CAPABILITY, STATE, WORK, ADDRESS, BUMP, decode_arena,
    arena_space, arena_stage, arena_rollback, arena_commit,
    ArenaList, ArenaArgument, ArenaBinder, arena_length, arena_entry, arena_argument, arena_binding,
    ArenaEffect, ArenaDecl, ArenaOp, arena_operators, arena_handler, arena_signature, arena_declaration,
    arena_declarations, arena_word, check_arena_bump, check_arena_install, check_arena_pattern
};
use @vesper/egraph::tail_arena::{checked_candidate, checked_proposal, fuse_tail_arena, search_arena};
use @vesper/egraph::graph::{egraph_new};

// Congruence makes new work during rebuilding. Merging two leaves
// merges equal unary parents and their parents on the same pending stack.
fn graph_rebuild() -> bool {
    let mut arity = ChunkSeq::new[u8]();
    arity.push(0);
    arity.push(1);
    arity.push(2);
    let mut graph = egraph_new(in arity);
    if graph.rebuild() != 0 || graph.live_count() != 0 { return false; }
    let left = graph.add(0, -1, 0, 0);
    let right = graph.add(0, 1, 0, 0);
    let a = graph.add(1, 0, left, 0);
    let b = graph.add(1, 0, right, 0);
    let p = graph.add(2, 0, a, left);
    let q = graph.add(2, 0, b, right);
    let other = graph.add(2, 0, left, a);
    if !graph.union(left, right) || graph.rebuild() != 2 { return false; }
    if graph.find(a) != graph.find(b) || graph.find(p) != graph.find(q)
        || graph.find(p) == graph.find(other) || graph.live_count() != 4 {
        return false;
    }
    let edge = graph.class_start(graph.find(p));
    graph.node_op(edge) == 2 && graph.node_child(edge, 0) == graph.find(a)
        && graph.node_child(edge, 1) == graph.find(left)
        && graph.rebuild() == 0
}

fn matches_handler(kind: u8, binder: u8, present: bool, label: u32, args: u64) -> bool {
    let selected = arena_handler(
        in |i| ArenaNode {
            kind, a: i +% 1, b: i +% 2, c: 0, d: 0, e: 0, start: 0, end: 0
        },
        in |i| if i == 9 { binder } else { 0 },
        in |i| if i == 8 && present {
            Some(ArenaEffect { name: 4, label, args: 3 })
        } else { None },
        in |i| if i == 3 { args } else { 1 },
        16, 2, 0, 7
    );
    match selected {
        Some(e) => e.name == 4 && e.label == 5,
        None => false,
    }
}

fn resolution(decl: ArenaDecl, seen: bool, operation: u32, input: u32, result: u32) -> bool {
    let valid = arena_signature(
        in |i| if i == 2 || i == 3 { 1 } else { 0 },
        in |list, i| if i == 0 { list +% 10 } else { 0 },
        in |i| if i == 12 {
            Some(ArenaOp { name: operation, generics: 0, params: 3, result })
        } else { None },
        in |i| if i == 13 { Some(input) } else { None },
        in |i| i == 6,
        in decl, 8
    );
    match arena_declaration(in |d| valid && d.name == 4, 4, seen, Some(decl)) {
        Some(next) => next,
        None => false,
    }
}

fn decoded(
    in r: ArenaRequest, in ops: ChunkSeq[u32], in data: ChunkSeq[i64],
    in lhs: ChunkSeq[u32], in rhs: ChunkSeq[u32]
) -> bool {
    match decode_arena(in r, in ops, in data, in lhs, in rhs) {
        Some(_) => true,
        None => false,
    }
}

fn plan_probe() -> bool {
    if !graph_rebuild() { return false; }
    let mut ops = ChunkSeq::new[u32]();
    let mut data = ChunkSeq::new[i64]();
    let mut lhs = ChunkSeq::new[u32]();
    let mut rhs = ChunkSeq::new[u32]();
    let r = ArenaRequest {
        handler: 0, token: 9223372036854775808, cursor: 5, limit: 11, alignment: 4, bytes: 3
    };
    if decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
    if checked_proposal(in r, sink None).is_some() { return false; }
    let candidate = match checked_candidate(in r) {
        Some(value) => value,
        None => return false,
    };
    let mut plan = match search_arena(in r, in candidate) {
        Some(found) => found,
        None => return false,
    };
    plan.expr_child1.clear();
    if checked_proposal(in r, sink Some(plan)).is_some() { return false; }
    // Actual extractor postorder. High-bit tokens use signed storage.
    ops.push(WORK);
    ops.push(ADDRESS);
    ops.push(CAPABILITY);
    ops.push(STATE);
    ops.push(BUMP);
    data.push(6);
    data.push(8);
    data.push(0);
    data.push(wrapping_i64(r.token));
    data.push(11);
    lhs.push(0);
    lhs.push(0);
    lhs.push(0);
    lhs.push(2);
    lhs.push(3);
    rhs.push(0);
    rhs.push(0);
    rhs.push(0);
    rhs.push(0);
    rhs.push(1);
    match decode_arena(in r, in ops, in data, in lhs, in rhs) {
        Some(b) => {
            if b.token != r.token || b.address != 8 || b.next != 11 || b.work != 6 {
                return false;
            }
        },
        None => return false,
    }
    for i in 0..ops.len() {
        let old = ops.try_get(i).unwrap_or(0);
        ops.try_set(i, 99);
        if decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
        ops.try_set(i, old);
        let word = data.try_get(i).unwrap_or(0);
        data.try_set(i, 1);
        if decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
        data.try_set(i, word);
    }
    // An invalid index must never synthesize a zero-valued capability.
    lhs.try_set(3, 4294967295);
    if decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
    lhs.try_set(3, 2);
    rhs.try_set(4, 4);
    if decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
    rhs.try_set(4, 1);
    if !decoded(in r, in ops, in data, in lhs, in rhs) { return false; }
    rhs.truncate(4);
    !decoded(in r, in ops, in data, in lhs, in rhs)
}

fn update_probe() -> bool {
    let mut nodes = ChunkSeq::new[ArenaNode]();
    let mut values = ChunkSeq::new[ArenaLiteral]();
    let head = ArenaNode {
        kind: 16, a: 1, b: 2, c: 3, d: 4, e: 5, start: 6, end: 7
    };
    nodes.push(head);
    nodes.push(head);
    let absent: u32 = 4294967295;
    if !arena_space(4294967290, 4294967293, absent)
        || arena_space(4294967291, 0, absent)
        || arena_space(0, 4294967294, absent)
        || arena_space(18446744073709551615, 0, absent)
        || arena_space(0, 18446744073709551615, absent)
    {
        return false;
    }
    let request = ArenaRequest {
        handler: 0, token: 2, cursor: 10, limit: 13, alignment: 1, bytes: 3
    };
    let bump = match fuse_tail_arena(in request) {
        Some(b) => b,
        None => return false,
    };
    let (state, body) = arena_stage[ArenaNode, ArenaLiteral](
        inout nodes, inout values, in |e| e, in |lit| lit, head, head, head, head, 1, in bump
    );
    let answer: u32 = 5;
    let wrong_id = arena_commit[ArenaNode](
        inout nodes, in |e| e, head, 1, state, body, in request, in bump, 10, 13
    );
    let wrong_state = arena_commit[ArenaNode](
        inout nodes, in |e| e, head, 0, state, body, in request, in bump, 10, 14
    );
    arena_rollback[ArenaNode, ArenaLiteral](inout nodes, inout values, 2, 0);
    let unchanged = nodes.len() == 2 && nodes.try_get(0).unwrap_or(head).d == 4
        && values.len() == 0;
    let (next_state, next_body) = arena_stage[ArenaNode, ArenaLiteral](
        inout nodes, inout values, in |e| e, in |lit| lit, head, head, head, head, 1, in bump
    );
    if next_state != state || next_body != body { return false; }
    let accepted = arena_commit[ArenaNode](
        inout nodes, in |e| e, head, 0, state, body, in request, in bump, 10, 13
    );
    let now = nodes.try_get(0).unwrap_or(head);
    let missing = ArenaLiteral { kind: 0, neg: true, bits: 0, hi: 1 };
    !wrong_id && !wrong_state && unchanged && accepted
        && nodes.len() == 7 && values.len() == 2
        && state == 3 && body == 6
        && now.c == state && now.d == body && now.b == 2 && now.e == 5
        && nodes.try_get(1).unwrap_or(head).d == 4
        && nodes.try_get(2).unwrap_or(head).a == 0
        && nodes.try_get(3).unwrap_or(head).b == 2
        && nodes.try_get(4).unwrap_or(head).a == 1
        && nodes.try_get(5).unwrap_or(head).b == 4
        && nodes.try_get(6).unwrap_or(head).b == answer
        && values.try_get(0).unwrap_or(missing).bits == 13
        && values.try_get(1).unwrap_or(missing).bits == 10
}

fn list_probe() -> bool {
    let mut spans = ChunkSeq::new[ArenaList]();
    spans.push(ArenaList { first: 0, len: 1 });
    spans.push(ArenaList { first: 1, len: 1 });
    spans.push(ArenaList { first: 4294967295, len: 2 });
    let mut pool = ChunkSeq::new[u32]();
    pool.push(10);
    pool.push(11);
    let absent: u32 = 4294967295;
    let mut args = ChunkSeq::new[ArenaArgument]();
    args.push(ArenaArgument { explicit: false, projections: 0, expr: 7 });
    args.push(ArenaArgument { explicit: true, projections: 0, expr: 8 });
    args.push(ArenaArgument { explicit: false, projections: 1, expr: 9 });
    let mut names = ChunkSeq::new[ArenaBinder]();
    names.push(ArenaBinder { kind: 2, name: 19 });
    arena_length[ArenaList](in spans, in |r| r, 1) == 1
        && arena_length[ArenaList](in spans, in |r| r, 3) == 0
        && arena_entry[ArenaList](in spans, in pool, in |r| r, absent, 0, 0) == 10
        && arena_entry[ArenaList](in spans, in pool, in |r| r, absent, 0, 1) == absent
        && arena_entry[ArenaList](in spans, in pool, in |r| r, absent, 1, 0) == 11
        && arena_entry[ArenaList](in spans, in pool, in |r| r, absent, 2, 1) == absent
        && arena_entry[ArenaList](in spans, in pool, in |r| r, absent, 1, 18446744073709551615) == absent
        && arena_argument[ArenaArgument](in args, in |r| r, in |i| widen_u64(i), absent, 0) == 7
        && arena_argument[ArenaArgument](in args, in |r| r, in |i| widen_u64(i), absent, 1) == absent
        && arena_argument[ArenaArgument](in args, in |r| r, in |i| widen_u64(i), absent, 2) == absent
        && arena_binding[ArenaBinder](in names, in |r| r, 2, absent, 0) == 19
        && arena_binding[ArenaBinder](in names, in |r| r, 3, absent, 0) == absent
        && arena_binding[ArenaBinder](in names, in |r| r, 2, absent, 1) == absent
}

fn scan_row(i: u64, hit: u64, extra: u64, invalid: u64, unavailable: u64) -> Option[ArenaDecl] {
    if i == unavailable {
        None
    } else {
        let name = if i == hit || i == extra { 1u32 } else { 0u32 };
        Some(ArenaDecl { name, linear: i != invalid, generics: 0, ops: 0 })
    }
}

fn declaration_scan(n: u64, hit: u64, extra: u64, invalid: u64, unavailable: u64) -> bool {
    arena_declarations(
        in |i| scan_row(i, hit, extra, invalid, unavailable),
        in |d| d.linear,
        1,
        n
    )
}

fn scan_probe() -> bool {
    declaration_scan(1, 0, 1, 1, 1)
        && !declaration_scan(0, 0, 0, 0, 0)
        && !declaration_scan(1, 0, 1, 0, 1)
        && !declaration_scan(3, 1, 2, 3, 3)
        && !declaration_scan(3, 1, 3, 3, 2)
        && !declaration_scan(3, 1, 3, 3, 0)
        && !declaration_scan(3, 3, 3, 3, 3)
        && declaration_scan(3, 1, 3, 3, 3)
        && declaration_scan(1000000, 999999, 1000000, 1000000, 1000000)
}

fn operator_probe() -> bool {
    let mut offsets = ChunkSeq::new[u64]();
    offsets.push(0);
    offsets.push(2);
    offsets.push(4);
    let valid = "<=+%";
    let wrong = ">=+%";
    let short = "<=+";
    let plain = "<=+ ";
    arena_operators(in offsets, in valid.as_bytes(), 2, 0, 1)
        && !arena_operators(in offsets, in valid.as_bytes(), 1, 0, 1)
        && !arena_operators(in offsets, in valid.as_bytes(), 2, 1, 0)
        && !arena_operators(in offsets, in wrong.as_bytes(), 2, 0, 1)
        && !arena_operators(in offsets, in short.as_bytes(), 2, 0, 1)
        && !arena_operators(in offsets, in plain.as_bytes(), 2, 0, 1)
}

fn handler_probe() -> bool {
    let decl = ArenaDecl { name: 4, linear: true, generics: 0, ops: 2 };
    let unrelated = ArenaDecl { name: 1, linear: false, generics: 2, ops: 0 };
    let mut changed = decl;
    changed.linear = false;
    if resolution(changed, false, 8, 6, 6) { return false; }
    changed = decl;
    changed.generics = 2;
    if resolution(changed, false, 8, 6, 6) { return false; }
    changed = decl;
    changed.ops = 3;
    if resolution(changed, false, 8, 6, 6) { return false; }
    matches_handler(16, 2, true, 5, 0)
        && !matches_handler(0, 2, true, 5, 0)
        && !matches_handler(16, 0, true, 5, 0)
        && !matches_handler(16, 2, false, 5, 0)
        && !matches_handler(16, 2, true, 0, 0)
        && !matches_handler(16, 2, true, 5, 1)
        && resolution(decl, false, 8, 6, 6)
        && !resolution(decl, true, 8, 6, 6)
        && !resolution(decl, false, 7, 6, 6)
        && !resolution(decl, false, 8, 0, 6)
        && !resolution(decl, false, 8, 6, 0)
        && resolution(unrelated, true, 8, 6, 6)
        && !resolution(unrelated, false, 8, 6, 6)
}

fn word_probe(negative: bool, high: u64, ty: u8, kind: u8) -> bool {
    let syntax = ArenaSyntax {
        absent: 0, block_kind: 5, call_kind: 6, field_kind: 7, word_type: 3, integer_kind: 1
    };
    let (bits, valid) = arena_word(
        in |id| ArenaNode {
            kind: 0, a: id +% 3, b: id +% 1, c: 0, d: 0, e: 0, start: id, end: id +% 2
        },
        in |id| ArenaLiteral {
            kind, neg: negative, bits: widen_u64(id), hi: high
        },
        in |start, end| if start == 5 && end == 7 { ty } else { 0 },
        in syntax,
        5
    );
    valid && bits == 9
}

fn bindings() -> bool {
    let base = ArenaPattern {
        label: 1, receiver: 1, operation: 2, clause: 2,
        amount: 3, position: 4, continuation: 5, le: 6, add: 7,
        comparison: 6, guard_op: 7, guard_left: 4, guard_right: 3,
        callee: 5, answer: 4, update_op: 7, update_left: 4, update_right: 3
    };
    if !check_arena_pattern(in base) { return false; }
    let mut m = base;
    m.receiver = 2;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.operation = 1;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.amount = 4;
    m.guard_right = 4;
    m.update_right = 4;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.continuation = 4;
    m.callee = 4;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.continuation = 3;
    m.callee = 3;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.callee = 4;
    if check_arena_pattern(in m) { return false; }
    m = base;
    m.comparison = 7;
    m.le = 7;
    !check_arena_pattern(in m)
}

fn case(cursor: u64, limit: u64, alignment: u64, bytes: u64, accept: bool, address: u64, next: u64) -> bool {
    let request = ArenaRequest { handler: 7, token: 9, cursor, limit, alignment, bytes };
    match fuse_tail_arena(in request) {
        None => !accept,
        Some(bump) => {
            let mut changed = bump;
            changed.handler = 8;
            let wrong_handler = check_arena_bump(in request, in changed);
            changed = bump;
            changed.token = 8;
            let stale = check_arena_bump(in request, in changed);
            changed = bump;
            changed.address = bump.address +% 1;
            let shifted = check_arena_bump(in request, in changed);
            changed = bump;
            changed.work = bump.work +% 1;
            let mischarged = check_arena_bump(in request, in changed);
            changed = bump;
            changed.next = bump.next -% 1;
            let installed = check_arena_install(in request, in bump, address, next);
            accept && bump.address == address && bump.next == next
                && installed == (alignment == BYTE_ALIGNMENT)
                && !check_arena_install(in request, in bump, address +% 1, next)
                && !check_arena_install(in request, in bump, address, next +% 1)
                && !check_arena_install(in request, in changed, address, changed.next)
                && !mischarged && bump.work == next -% cursor
                && check_arena_bump(in request, in bump)
                && !wrong_handler && !stale && !shifted && !check_arena_bump(in request, in changed)
        },
    }
}

pub fn main() -> u64 {
    let last: u64 = 18446744073709551615;
    if bindings() && handler_probe() && operator_probe() && list_probe() && scan_probe() && update_probe() && plan_probe()
        && word_probe(false, 0, 3, 1)
        && !word_probe(true, 0, 3, 1)
        && !word_probe(false, 1, 3, 1)
        && !word_probe(false, 0, 2, 1)
        && !word_probe(false, 0, 3, 2)
        && case(5, 11, 4, 3, true, 8, 11)
        && case(8, 12, 1, 4, true, 8, 12)
        && case(6, 12, 3, 6, true, 6, 12)
        && case(last, last, 1, 0, true, last, last)
        && case(0, last, last, last, true, 0, last)
        && case(1, last, last, 2, false, 0, 0)
        && case(5, 10, 4, 3, false, 0, 0)
        && case(1, 8, 0, 1, false, 0, 0)
        && case(last, last, 2, 0, false, 0, 0)
        && case(last, last, 1, 1, false, 0, 0)
    { 0 } else { 1 }
}
"#;
    with_large_stack(|| {
        let stem = "tail-arena";
        let component = build(stem, &manifest(stem, &[], &["egraph"]), PROBE).unwrap();
        // Include the million-row declaration scan with its indirect callback.
        const SCAN_ROWS: u64 = 1_000_000;
        const FUEL_PER_ROW: u64 = 1_500;
        let ctx = Ctx {
            fuel: Some(SCAN_ROWS * FUEL_PER_ROW),
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).unwrap(), 0);
    });
}

#[test]
fn tail_arena_checked_source_specialization_preserves_both_observables() {
    const PROBE: &str = r#"
use @vesper/ast::{
    Ast, EX_CALL, EX_UNARY, expr_at, fn_node_at, item_at, lit_at
};
use @vesper/ast::lower::{lower_source};
use @vesper/check-lower-input::{optimizer_types};
use @vesper/optimize::{optimize_checked};
use @vesper/optimize::input::{checked_type_rows};
use @vesper/optimize::arena_match::{ArenaPlans, interner_request, publish_body, rewrite_module};
use @vesper/optimize::tail_arena::{
    arena_syntax, arena_tags, arena_operator_ids, match_kinds, specialize_operators,
    specialize_tail_arenas
};
use @vesper/egraph::tail_arena::{fuse_tail_arena};
use @vesper/optimize::input::{CHECKED_ROW_WORDS, ROW_PAYLOAD};
use @vesper/check-data::input::{Reader, read_ctx};
use @vesper/check-lower-input::{run_lowering_of};
use @vesper/place-ir-lower::ast::{read_ast};
use @vesper/place-ir-lower::lower::{l_new, lower_all};
use @vesper/run-input::{run_checked};
use @vesper/run::{RUN_OK};

const WORD_CODE: u64 = 3;
const ALIASED_WORD_CODE: u64 = 259;
const EXPRS_PER_INSTALL: u64 = 5;
const LITS_PER_INSTALL: u64 = 2;
const INPUT_PRODUCED: u64 = 1;
const WORD_BYTES: u64 = 8;
const BYTE_BITS: u32 = 8;
const TEST_FUEL: u64 = 100000;
const ENTRY: Str = "check";
const TRUE: Str = "true";

fn evaluate(in text: Str, in a: Ast) -> bool {
    let words = run_lowering_of(in text, in a).words;
    if words.try_get(0).unwrap_or(0) != INPUT_PRODUCED {
        return false;
    }
    let mut bytes = ChunkSeq::new[u8]();
    for i in 1..words.len() {
        let mut rest = words.try_get(i).unwrap_or(0);
        for _ in 0..WORD_BYTES {
            bytes.push(wrapping_u8(rest));
            rest = wrapping_shr_u64(rest, BYTE_BITS);
        }
    }
    let mut reader = Reader { pos: 0 };
    let ctx = read_ctx(inout reader, in bytes.as_slice());
    let ast = read_ast(inout reader, in bytes.as_slice(), in ctx);
    let mut l = l_new(sink ctx, sink ast);
    lower_all(inout l);
    if l.skipped != 0 { return false; }
    let answer = run_checked(in text, inout l, in ENTRY, TEST_FUEL);
    if answer.status != RUN_OK || answer.message.len() != TRUE.len() { return false; }
    for i in 0..TRUE.len() {
        if answer.message.try_get(i).unwrap_or(0) != TRUE.as_bytes().try_get(i).unwrap_or(0) {
            return false;
        }
    }
    true
}

const ALLOCATOR_ITEM: u64 = 1;
const BUMP: Str = "k(p, p +% n)";
const CHECK: Str = "p +% n <= 12u64";
const REQUEST: Str = "h.allocate(4u64)";
const INITIAL: Str = "8u64";

fn selected(in a: Ast, expected: bool, address: u64, next: u64) -> bool {
    let item = item_at(in a, ALLOCATOR_ITEM);
    let entry = fn_node_at(in a, item.node);
    let handler = expr_at(in a, expr_at(in a, entry.body).b);
    let state = expr_at(in a, handler.c);
    let body = expr_at(in a, expr_at(in a, handler.d).b);
    if state.kind != EX_UNARY || lit_at(in a, expr_at(in a, state.b).a).bits != next {
        return false;
    }
    if !expected {
        return body.kind == EX_CALL;
    }
    body.kind == EX_UNARY && lit_at(in a, expr_at(in a, body.b).a).bits == address
}

fn publication(in text: Str, address: u64, next: u64) -> Option[bool] {
    let parsed = lower_source(in text);
    let mut checked = optimizer_types(in text, sink parsed.ast)?;
    let (valid, types) = checked_type_rows(in checked.codes);
    if !valid { return Some(false); }
    let item = item_at(in checked.ast, ALLOCATOR_ITEM);
    let body = fn_node_at(in checked.ast, item.node).body;
    let id = expr_at(in checked.ast, body).b;
    let syntax = arena_syntax();
    let kinds = match_kinds(in syntax);
    let tags = arena_tags(in checked.ast)?;
    let r = interner_request(in checked.ast, in kinds, in types, in syntax, in tags, id)?;
    let b = fuse_tail_arena(in r)?;
    let nodes = checked.ast.exprs.len();
    let lits = checked.ast.lits.len();
    let (le, add) = arena_operator_ids(in checked.ast.names)?;
    if le != tags.le || add != tags.add || le == add { return Some(false); }
    // A valid prefix followed by an incomplete row must leave both the
    // original body and the complete rows available to later passes.
    checked.codes.push(0);
    let (changed, prefix) = specialize_tail_arenas(inout checked.ast, in checked.codes);
    if changed || prefix.len() != types.len() ||
        !selected(in checked.ast, false, address, address) { return Some(false); }
    // A missing or swapped pair must never authorize this valid proposal.
    if specialize_operators(inout checked.ast, in types, None, in ArenaPlans::Supplied(Some(b))) {
        return Some(false);
    }
    if specialize_operators(inout checked.ast, in types, Some((add, le)), in ArenaPlans::Supplied(Some(b))) {
        return Some(false);
    }
    let mut bad = b;
    bad.work = b.work +% 1;
    if publish_body(inout checked.ast, in kinds, in types, in syntax, in tags, body, in bad) {
        return Some(false);
    }
    bad = b;
    bad.handler = b.handler +% 1;
    if publish_body(inout checked.ast, in kinds, in types, in syntax, in tags, body, in bad) {
        return Some(false);
    }
    // The traversal itself must reject missing and forged proposals.
    if rewrite_module(inout checked.ast, in kinds, in types, in syntax, in tags, item.kind,
        in ArenaPlans::Supplied(None)) { return Some(false); }
    let forged = bad;
    if rewrite_module(inout checked.ast, in kinds, in types, in syntax, in tags, item.kind,
        in ArenaPlans::Supplied(Some(forged))) { return Some(false); }
    if nodes != checked.ast.exprs.len() || lits != checked.ast.lits.len() ||
        !selected(in checked.ast, false, address, address) { return Some(false); }
    if !publish_body(inout checked.ast, in kinds, in types, in syntax, in tags, body, in b) {
        return Some(false);
    }
    // No stale replay, including zero-length requests that leave the cursor unchanged.
    let count = checked.ast.exprs.len();
    let words = checked.ast.lits.len();
    if count != nodes +% EXPRS_PER_INSTALL || words != lits +% LITS_PER_INSTALL {
        return Some(false);
    }
    if publish_body(inout checked.ast, in kinds, in types, in syntax, in tags, body, in b) {
        return Some(false);
    }
    if rewrite_module(inout checked.ast, in kinds, in types, in syntax, in tags, item.kind,
        in ArenaPlans::Supplied(Some(b))) { return Some(false); }
    Some(count == checked.ast.exprs.len() && words == checked.ast.lits.len() &&
        selected(in checked.ast, true, address, next))
}

fn sample(
    in state: Str, in call: Str, in guard: Str, in success: Str, in result: Str,
    expected: bool, address: u64, next: u64
) -> bool {
    let mut source = String::new();
    source.push_str("linear effect Heap { fn allocate(size: u64) -> u64; } ");
    source.push_str("pub fn main() -> u64 { handle h: Heap state cursor = ");
    source.push_str(in state);
    source.push_str(" in { ");
    source.push_str(in call);
    source.push_str(" } with { return (x, s) => x +% s, allocate(n, p, k) => if ");
    source.push_str(in guard);
    source.push_str(" { ");
    source.push_str(in success);
    source.push_str(" } else { k(p, p) }, } } fn check() -> bool { main() == ");
    source.push_str(in result);
    source.push_str(" }");
    if expected {
        if !publication(source.as_str(), address, next).unwrap_or(false) { return false; }
        // An untyped parse has the same spelling but supplies no operand evidence.
        let parsed = lower_source(source.as_str());
        let absent = ChunkSeq::new[u64]();
        let (untyped, _) = optimize_checked(sink parsed.ast, in absent, in absent);
        if !selected(in untyped, false, address, address) { return false; }
    }
    if expected && address != next {
        // Every word operand would still appear to have type u64 after
        // narrowing an out-of-range code with the same low byte.
        let parsed = lower_source(source.as_str());
        let mut forged = match optimizer_types(source.as_str(), sink parsed.ast) {
            Some(r) => r,
            None => return false,
        };
        let mut changed = false;
        for i in 0..(forged.codes.len() / CHECKED_ROW_WORDS) {
            let at = i *% CHECKED_ROW_WORDS +% ROW_PAYLOAD;
            if forged.codes.try_get(at).unwrap_or(0) == WORD_CODE {
                if !forged.codes.try_set(at, ALIASED_WORD_CODE) { return false; }
                changed = true;
            }
        }
        let (discarded, _) = optimize_checked(sink forged.ast, in forged.codes, in forged.inferred);
        if !changed || !selected(in discarded, false, address, address) { return false; }
    }
    let parsed = lower_source(source.as_str());
    let rows = match optimizer_types(source.as_str(), sink parsed.ast) {
        Some(r) => r,
        None => return false,
    };
    if !evaluate(source.as_str(), in rows.ast) { return false; }
    let (a, changed) = optimize_checked(sink rows.ast, in rows.codes, in rows.inferred);
    (!expected || changed) && selected(in a, expected, address, next) && evaluate(source.as_str(), in a)
}

fn push_handler(inout source: String, in name: Str, in request: Str) {
    source.push_str("fn ");
    source.push_str(in name);
    source.push_str("() -> u64 { handle h: Heap state cursor = 8u64 in { ");
    source.push_str(in request);
    source.push_str(" } with { return (x, s) => x +% s, allocate(n, p, k) => if ");
    source.push_str(in CHECK);
    source.push_str(" { k(p, p +% n) } else { k(p, p) }, } } ");
}

// Two accepted bodies separated by a refusal. Replaying the whole module
// must not append rows for the rewritten bodies or the rejected middle one.
fn mixed_visits() -> bool {
    let mut source = String::new();
    source.push_str("linear effect Heap { fn allocate(size: u64) -> u64; } ");
    push_handler(inout source, "first", in REQUEST);
    push_handler(inout source, "refused", "h.allocate(5u64)");
    push_handler(inout source, "last", in REQUEST);
    source.push_str("fn check() -> bool { first() == 20 && refused() == 16 && last() == 20 }");
    let parsed = lower_source(source.as_str());
    let mut checked = match optimizer_types(source.as_str(), sink parsed.ast) {
        Some(r) => r,
        None => return false,
    };
    let nodes = checked.ast.exprs.len();
    let lits = checked.ast.lits.len();
    let (changed, _) = specialize_tail_arenas(inout checked.ast, in checked.codes);
    if !changed { return false; }
    let (again, _) = specialize_tail_arenas(inout checked.ast, in checked.codes);
    !again && checked.ast.exprs.len() == nodes +% 2 *% EXPRS_PER_INSTALL &&
        checked.ast.lits.len() == lits +% 2 *% LITS_PER_INSTALL && evaluate(source.as_str(), in checked.ast)
}

pub fn main() -> u64 {
    if !sample(in INITIAL, in REQUEST, in CHECK, in BUMP, "20", true, 8, 12) { return 1; }
    if !sample(in INITIAL, "h.allocate(0u64)", in CHECK, in BUMP, "16", true, 8, 8) { return 2; }
    if !sample(in INITIAL, "h.allocate(5u64)", in CHECK, in BUMP, "16", false, 8, 8) { return 3; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(p, p +% p)", "24", false, 8, 8) { return 4; }
    if !sample(in INITIAL, in REQUEST, "p +% n < 12u64", in BUMP, "16", false, 8, 8) { return 5; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(n, p +% n)", "16", false, 8, 8) { return 6; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(p, p +% n) +% 1u64", "21", false, 8, 8) { return 7; }
    if !sample(in INITIAL, "h.allocate(18446744073709551615u64)", in CHECK, in BUMP,
        "15", false, 8, 8) { return 8; }
    if !sample(in INITIAL, "let n = 4u64; h.allocate(n)", in CHECK, in BUMP,
        "20", false, 8, 8) { return 9; }
    if !sample(in INITIAL, in REQUEST, "p -% n <= 12u64", in BUMP, "20", false, 8, 8) { return 10; }
    if !sample(in INITIAL, in REQUEST, "n +% p <= 12u64", in BUMP, "20", false, 8, 8) { return 11; }
    if !sample(in INITIAL, in REQUEST, "p +% p <= 12u64", in BUMP, "16", false, 8, 8) { return 12; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(p, p -% n)", "12", false, 8, 8) { return 13; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(p, n +% n)", "16", false, 8, 8) { return 14; }
    if !sample("18446744073709551615u64", "h.allocate(0u64)", "p +% n <= 18446744073709551615u64",
        in BUMP, "18446744073709551614u64", true, 18446744073709551615, 18446744073709551615) { return 15; }
    if !sample(in INITIAL, in REQUEST, "p +% 4u64 <= 12u64", in BUMP, "20", false, 8, 8) { return 16; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(p, p +% 4u64)", "20", false, 8, 8) { return 17; }
    if !sample(in INITIAL, in REQUEST, in CHECK, "k(8u64, p +% n)", "20", false, 8, 8) { return 18; }
    if !sample(in INITIAL, in REQUEST, "p +% n <= 11u64", in BUMP, "16", false, 8, 8) { return 19; }
    if !sample("0u64", "h.allocate(0u64)", "p +% n <= 0u64", in BUMP, "0", true, 0, 0) { return 20; }
    if !mixed_visits() { return 21; }
    0
}
"#;
    const PACKAGES: &[&str] = &[
        "optimize",
        "egraph",
        "ast",
        "check-lower-input",
        "check-data",
        "place-ir-lower",
        "run-input",
        "run",
    ];
    with_large_stack(|| {
        // This guest runs the checker, optimizer and both IR evaluations
        // for each sample. Keep the inner evaluator separately bounded.
        const SAMPLE_COUNT: u64 = 21;
        // Each positive case also parses and checks a fresh AST for the
        // rejection, installation and replay assertions in publication.
        const PUBLICATION_CASES: u64 = 4;
        const FUEL_PER_SAMPLE: u64 = 65_000_000;
        const CHECKED_PIPELINE_FUEL: u64 = (SAMPLE_COUNT + PUBLICATION_CASES) * FUEL_PER_SAMPLE;
        let stem = "tail-arena-checked-source";
        let component = build(stem, &manifest(stem, &[], PACKAGES), PROBE).unwrap();
        let ctx = Ctx {
            fuel: Some(CHECKED_PIPELINE_FUEL),
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).unwrap(), 0);
    });
}

#[test]
fn nested_call_owners_preserve_the_first_enclosing_graph() {
    const PROBE: &str = r#"
use @vesper/native-walk::calls::{instruction_owners};
use @vesper/place-ir::{program_new, Program, FnRow, BlockRow, InstRow};

fn graph(inout p: Program, at: u64, count: u64) {
    p.fns.push(FnRow { name: 0, ha: 0, hn: 0, b0: at, bc: count, ta: 0, tn: 0 });
}

fn block(inout p: Program, at: u64, count: u64) {
    p.blocks.push(BlockRow { ha: 0, hn: 0, i0: at, ic: count, term: 0, ta: 0, tn: 0 });
}

// Reference the previous lookup, including graph order and half-open bounds.
fn scan(in p: Program, i: u64) -> u64 {
    for j in 0..p.fn_count() {
        let f = p.function(j);
        for k in f.b0..(f.b0 +% f.bc) {
            let b = p.block(k);
            if b.i0 <= i && i < b.i0 +% b.ic { return j; }
        }
    }
    p.fn_count()
}

pub fn main() -> u64 {
    let mut p = program_new();
    if !instruction_owners(in p, true).is_empty() { return 1; }
    let row = InstRow { dest: 0, ty: 0, s0: 0, s1: 0, has_token: 0,
        tin: 0, tout: 0, fallible: 0, op: 0, a: 0, n: 0 };
    p.insts.resize(12, row);
    block(inout p, 8, 2);
    block(inout p, 2, 3);
    block(inout p, 0, 3);
    block(inout p, 5, 0);
    block(inout p, 9, 4);
    block(inout p, 18446744073709551615, 2);
    graph(inout p, 0, 2);
    graph(inout p, 2, 0);
    graph(inout p, 2, 4);
    if !instruction_owners(in p, false).is_empty() { return 2; }
    let owners = instruction_owners(in p, true);
    if owners.len() != p.insts.len() { return 3; }
    for i in 0..p.insts.len() {
        if owners.try_get(i) != Some(scan(in p, i)) { return 4; }
    }
    42
}
"#;
    with_large_stack(|| {
        let stem = "nested-call-owners";
        let mut package = manifest(stem, &[], &["place-ir"]);
        package.push_str(
            "\"@vesper/native-walk\" = { version = \"^0.1\", path = \"/repo/packages/vesper-codegen-walk\" }\n",
        );
        let component = build(stem, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 42);
    });
}

#[test]
fn chapter_one_wal_exits_preserve_ownership() {
    with_large_stack(|| {
        let examples = repo().join("examples");
        let wal = std::fs::read_to_string(examples.join("wal/src/lib.ves")).unwrap();
        let component = build_std("wal-exits", &[], &wal);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 0);

        let mut bad = std::fs::read_to_string(examples.join("rejected/error_unwind.ves")).unwrap();
        bad.push_str(
            r#"
pub fn main() -> u64 {
    handle Fail[i64] in { bad(); 0 } with {
        return value => value,
        raise(err, _) => 1,
    }
}
"#,
        );
        let stem = "wal-unwind";
        let error = build(stem, &manifest(stem, &[], &[]), &bad).unwrap_err();
        assert!(error.contains("E0402") && error.contains("tx"), "{error}");
    });
}

#[test]
fn scope_checks_both_children_across_return_boundaries() {
    const PAIR: &str = r#"
use @vesper-std/core::pulse::{Pulse};
copy struct Pair { a: u64, b: u64 }
pub fn main() -> u64 {
    let mut p = Pair { a: 0, b: 1 };
    let (x, y) = Pulse::scope(|| { LEFT }, || { p.b });
    x +% y
}
"#;
    with_large_stack(|| {
        for (stem, left) in [
            ("scope-tail", "p.a = 41; p.a"),
            ("scope-return", "p.a = 41; return p.a;"),
            ("scope-early", "p.a = 41; if p.a == 41 { return 41; } p.a"),
        ] {
            let source = PAIR.replace("LEFT", left);
            let overlap = source.replace("p.b", "p.a");
            let error = build(stem, &manifest(stem, &["core"], &[]), &overlap).unwrap_err();
            assert!(error.contains("E0301"), "{stem}: {error}");
            let component = build_std(stem, &["core"], &source);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{stem}");
        }
    });
}

// Place a sequence at the logical heap limit using the compiler's heap
// intrinsics. Only the final page needs to be touched. In both layouts
// the first bit above a valid address is bit zero of an inline length.
#[test]
fn empty_views_at_heap_end_reject_writes() {
    const ROOT: &str = r#"
fn stage2_heap_limit() -> u64 { 0 }
fn stage2_heap_reset(mark: u64) { }
fn inspect(in empty: Slice[u64]) -> u64 {
    empty.len()
}
pub fn main() -> u64 {
    let header_bytes: u64 = 8;
    stage2_heap_reset(stage2_heap_limit() -% header_bytes);
    let words = ChunkSeq::new[u64]();
    inspect(in words.as_slice())
}
"#;
    const SUFFIX: &str = r#"
fn stage2_heap_limit() -> u64 { 0 }
fn stage2_heap_reset(mark: u64) { }
fn inspect(inout empty: Slice[u64]) -> u64 {
    if empty.try_set(0, 42) { 99 } else { empty.len() }
}
pub fn main() -> u64 {
    let mut words = ChunkSeq::new[u64]();
    let block_bytes: u64 = 40;
    stage2_heap_reset(stage2_heap_limit() -% block_bytes);
    words.push(1);
    words.push(2);
    words.push(3);
    words.push(4);
    inspect(inout words[4..4])
}
"#;
    with_large_stack(|| {
        let live = SUFFIX.replace("4..4", "3..4");
        for (stem, source, expected) in [
            ("empty-root", ROOT, 0),
            ("empty-suffix", SUFFIX, 0),
            ("last-word", &live, 99),
        ] {
            let manifest = manifest(stem, &[], &[]);
            let narrow = build(stem, &manifest, source).unwrap();
            let wide = support::programs::build_wide(stem, &manifest, source).unwrap();
            for (layout, component) in [("memory32", narrow), ("memory64", wide)] {
                assert_eq!(
                    run(&component, &Ctx::default()).unwrap(),
                    expected,
                    "{stem} {layout}"
                );
            }
        }
    });
}

#[test]
fn scoped_slice_access_preserves_sibling_and_frame_bytes() {
    const PROGRAM: &str = r#"
use @vesper-std/core::pulse::{Pulse};

fn update(inout part: Slice[ITEM], value: ITEM) -> u64 {
    let _ = part.try_set(0, value);
    let _ = part.try_set(part.len(), 0);
    let _ = part.try_set(18446744073709551615, 0);
    let got = part.try_get(0).unwrap_or(0);
    AS_WORD
}

fn split(inout s: Slice[ITEM], in mid: u64) -> u64 {
    let (left, right) = Pulse::scope(
        || { update(inout s[0..mid], 19) },
        || { update(inout s[mid..2], 23) }
    );
    left +% right
}

pub fn main() -> u64 {
    let mut s = ChunkSeq::new[ITEM]();
    s.push(99);
    s.push(0);
    s.push(0);
    s.push(99);
    let result = split(inout s[1..3], 1);
    if s.try_get(0).unwrap_or(0) != 99 || s.try_get(3).unwrap_or(0) != 99 {
        return 0;
    }
    if s.try_get(1).unwrap_or(0) != 19 || s.try_get(2).unwrap_or(0) != 23 {
        return 0;
    }
    result
}
"#;
    with_large_stack(|| {
        for (item, as_word) in [("u8", "widen_u64(got)"), ("u64", "got")] {
            let stem = format!("scoped-slice-{item}");
            let manifest = manifest(&stem, &["core"], &[]);
            let source = PROGRAM.replace("ITEM", item).replace("AS_WORD", as_word);
            let empty = source
                .replace("1..3], 1", "1..3], 2")
                .replace("!= 23", "!= 0");
            for (case, expected) in [(&source, 42), (&empty, 19)] {
                let narrow = build(&stem, &manifest, case).unwrap();
                let wide = support::programs::build_wide(&stem, &manifest, case).unwrap();
                for (layout, component) in [("memory32", narrow), ("memory64", wide)] {
                    assert_eq!(
                        run(&component, &Ctx::default()).unwrap(),
                        expected,
                        "{stem} {layout}"
                    );
                }
            }
            let overlap = source.replace("s[mid..2]", "s[0..2]");
            let error = build(&stem, &manifest, &overlap).unwrap_err();
            assert!(error.contains("E0301"), "{stem}: {error}");
        }
    });
}

const LOAN_CONFLICT: &str = "E0301";

#[test]
fn swap_loop_exchanges_pre_update_values_and_rejects_invalid_places() {
    const FIXTURE: &str = include_str!("../../../tests/fixtures/lean_extract/swap_loop.ves");
    const STEM: &str = "swap-loop";
    const TYPE_MISMATCH: &str = "E0200";
    // Compile each case as ordinary source so the package builder must
    // check negative cases even when the CLI declines the test block.
    let (definitions, tests) = FIXTURE.split_once("\ntest {").unwrap();
    let case = move |name: &str| {
        let header = format!("fn {name}(");
        let start = tests.find(&header).unwrap();
        let (body, _) = tests[start..].split_once("\n    }").unwrap();
        format!("{definitions}\n{body}\n}}\n")
    };
    with_large_stack(move || {
        let positive = case("empty_and_repeated")
            + "pub fn main() -> u64 { if empty_and_repeated() { 42 } else { 0 } }";
        let component = build_std(STEM, &[], &positive);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (name, code, args) in [
            ("same_place", LOAN_CONFLICT, "inout columns"),
            (
                "different_types",
                TYPE_MISMATCH,
                "inout columns, inout count",
            ),
        ] {
            let negative = format!(
                "{}pub fn main() -> u64 {{
                    let mut columns = Columns {{ left: ChunkSeq::new[u64](), right: ChunkSeq::new[u64]() }};
                    let mut count: u64 = 0;
                    {name}({args});
                    count
                }}", case(name)
            );
            let Err(error) = build(STEM, &manifest(STEM, &[], &[]), &negative) else {
                panic!("accepted the reachable invalid swap {name}");
            };
            assert!(error.contains(code), "{name}: {error}");
        }
    });
}

#[test]
fn nested_slice_loans_use_the_parent_coordinates() {
    const STEM: &str = "nested-slice-loans";
    const SOURCE: &str = r#"
fn patch(inout a: u64, inout b: u64) -> u64 {
    a = 40;
    b = 2;
    a +% b
}
fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut s: ChunkSeq[ChunkSeq[u64]] = ChunkSeq::new[ChunkSeq[u64]]();
    let mut xs = ChunkSeq::new[u64]();
    xs.push(0);
    xs.push(0);
    s.push(sink xs);
    patch(inout s[0..1][0][1], inout s[0][1])
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        let wider = SOURCE
            .replace(
                "s.push(sink xs)",
                "s.push(ChunkSeq::new[u64]()); s.push(sink xs)",
            )
            .replace(
                "s[0..1][0][1], inout s[0][1]",
                "s[0..2][1][1], inout s[1][1]",
            );
        let nested = wider.replace("[0..2][1][1]", "[0..2][1..2][0][1]");
        for src in [
            SOURCE.to_owned(),
            SOURCE.replace(
                "s[0..1][0][1], inout s[0][1]",
                "s[0][1], inout s[0..1][0][1]",
            ),
            SOURCE.replace("s[0..1][0]", "s[0]"),
            SOURCE.replace(
                "patch(inout s[0..1][0]",
                "let k: u64 = 0; patch(inout s[0..1][k]",
            ),
            wider.clone(),
            nested.clone(),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(LOAN_CONFLICT), "{src}: {error}");
        }
        for src in [
            SOURCE.replace("[0..1][0][1]", "[0..1][0][0]"),
            wider.replace("[0..2][1][1]", "[0..2][1][0]"),
            nested.replace("[1..2][0][1]", "[1..2][0][0]"),
        ] {
            let component = build_std(STEM, &[], &src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{src}");
        }
    });
}

#[test]
fn nested_slice_loans_check_prefixes_at_each_stored_offset() {
    const STEM: &str = "nested-loan-prefix";
    const SOURCE: &str = r#"
fn patch(inout a: ChunkSeq[u64], inout b: u64) -> u64 {
    let _ = a.try_set(0, 40);
    b = 2;
    a.try_get(0).unwrap_or(0) +% b
}
fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut s = ChunkSeq::new[ChunkSeq[u64]]();
    let mut row = ChunkSeq::new[u64]();
    row.push(0);
    s.push(sink row);
    let mut xs = ChunkSeq::new[u64]();
    xs.push(0);
    xs.push(0);
    s.push(sink xs);
    patch(inout s[0], inout s[1][1])
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        let parent = SOURCE.replace("inout s[0]", "inout s[1]");
        let child = parent
            .replace(
                "inout a: ChunkSeq[u64], inout b: u64",
                "inout b: u64, inout a: ChunkSeq[u64]",
            )
            .replace("inout s[1], inout s[1][1]", "inout s[1][1], inout s[1]");
        let three = SOURCE
            .replace("inout b: u64", "inout c: u64, inout b: u64")
            .replace("inout s[1][1]", "inout s[1][0], inout s[1][1]");
        // Keep loan indices absolute when an unrelated binding occupies
        // the middle row. Either earlier projection can still conflict.
        let interleaved = three
            .replace("inout c: u64", "inout other: u64, inout c: u64")
            .replace(
                "    patch(inout s[0],",
                "    let mut other = 0;\n    patch(inout s[0], inout other,",
            );
        for src in [
            parent,
            child,
            interleaved.replace("inout s[1][1]", "inout s[1][0]"),
            interleaved.replace("inout s[1][1]", "inout s[0][0]"),
            three.replace("inout s[1][1]", "inout s[1][0]"),
            three.replace("inout s[1][1]", "inout s[0..2][1][0..2][0]"),
            three.replace("inout s[1][1]", "inout s[0..2][0][0..1][0]"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(LOAN_CONFLICT), "{src}: {error}");
        }
        let offsets = three.replace("inout s[1][1]", "inout s[1..2][0][1..2][0]");
        for src in [SOURCE, &three, &offsets, &interleaved] {
            let component = build_std(STEM, &[], src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{src}");
        }
    });
}

#[test]
fn nested_slice_loans_respect_call_boundaries_and_shared_reads() {
    const STEM: &str = "nested-loan-conflict";
    const CALL: &str = "CALL";
    const SOURCE: &str = r#"
fn get(in item: ChunkSeq[u64]) -> u64 {
    item.try_get(0).unwrap_or(0)
}
fn add(inout a: ChunkSeq[u64], n: u64) -> u64 {
    let _ = a.try_set(0, n +% 2);
    a.try_get(0).unwrap_or(0)
}
fn patch(inout a: ChunkSeq[u64], in b: ChunkSeq[u64]) -> u64 {
    let _ = a.try_set(0, 40);
    a.try_get(0).unwrap_or(0) +% b.try_get(0).unwrap_or(0)
}
fn pair(in a: ChunkSeq[u64], in b: ChunkSeq[u64]) -> u64 {
    get(in a) +% get(in b) +% 38
}
fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut s = ChunkSeq::new[ChunkSeq[u64]]();
    let mut xs = ChunkSeq::new[u64]();
    xs.push(40);
    s.push(sink xs);
    let mut ys = ChunkSeq::new[u64]();
    ys.push(2);
    s.push(sink ys);
    CALL
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        let reversed = SOURCE.replace(
            "inout a: ChunkSeq[u64], in b: ChunkSeq[u64]",
            "in b: ChunkSeq[u64], inout a: ChunkSeq[u64]",
        );
        for src in [
            SOURCE.replace(CALL, "patch(inout s[1], in s[1])"),
            SOURCE.replace(CALL, "add(inout s[1], patch(inout s[0], in s[0]))"),
            SOURCE.replace(CALL, "add(inout s[0], patch(inout s[0], in s[1]))"),
            reversed.replace(CALL, "patch(in s[1], inout s[1])"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(LOAN_CONFLICT), "{src}: {error}");
        }
        for src in [
            SOURCE.replace(CALL, "patch(inout s[0], in s[1])"),
            SOURCE.replace(CALL, "pair(in s[1], in s[1])"),
            SOURCE.replace(CALL, "add(inout s[0], get(in s[0]))"),
            reversed.replace(CALL, "patch(in s[1], inout s[0])"),
        ] {
            let component = build_std(STEM, &[], &src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{src}");
        }
    });
}

#[test]
fn nested_slice_loans_keep_field_and_element_order() {
    const STEM: &str = "nested-loan-source";
    const RECORD: &str = r#"
copy struct Pair { left: u64, right: u64 }
copy struct Bundle { p: Pair, q: Pair }
fn patch(inout a: u64, inout b: u64) -> u64 {
    a = 40;
    b = 2;
    a +% b
}
fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut s = Bundle { p: Pair { left: 0, right: 0 }, q: Pair { left: 0, right: 0 } };
    patch(inout s.p.left, inout s.p.right)
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    const INDEXED: &str = r#"
struct Bundle { values: ChunkSeq[u64] }
fn patch(inout a: u64, inout b: u64) -> u64 {
    a = 40;
    b = 2;
    a +% b
}
fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut xs = ChunkSeq::new[u64]();
    xs.push(0);
    xs.push(0);
    let mut s = Bundle { values: xs };
    patch(inout s.values[0..2][1], inout s.values[0])
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        for src in [
            RECORD.replace("s.p.right", "s.p.left"),
            INDEXED.replace("s.values[0]", "s.values[1]"),
            INDEXED.replace("s.values[0..2][1]", "s.values[0]"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(LOAN_CONFLICT), "{src}: {error}");
        }
        for src in [
            RECORD.to_owned(),
            RECORD.replace("s.p.right", "s.q.left"),
            INDEXED.to_owned(),
            INDEXED.replace("s.values[0..2][1]", "s.values[1]"),
        ] {
            let component = build_std(STEM, &[], &src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{src}");
        }
    });
}

#[test]
fn nested_slice_loans_write_back_current_element_fields() {
    const STEM: &str = "nested-loan-writeback";
    const UNCHANGED: u64 = 16;
    const DIRECT: &str = "patch(inout s[1].inner.left, inout s[1].inner.right)";
    const SOURCE: &str = r#"
copy struct Pair { left: u64, right: u64 }
copy struct Item { inner: Pair, tag: u64 }

fn patch(inout a: u64, inout b: u64) {
    a = 40;
    b = 2;
}

fn run() -> u64 eff [Fail[RuntimeError]] {
    let mut s = ChunkSeq::new[Item]();
    s.push(Item { inner: Pair { left: 13, right: 14 }, tag: 15 });
    s.push(Item { inner: Pair { left: 7, right: 9 }, tag: 11 });
    let snapshot = s[1];
    patch(inout s[1].inner.left, inout s[1].inner.right);
    if snapshot.inner.left != 7 || snapshot.inner.right != 9 || snapshot.tag != 11 {
        return 1;
    }
    if s[0].inner.left != 13 || s[0].inner.right != 14 || s[0].tag != 15 {
        return 2;
    }
    if s[1].tag != 11 {
        return 3;
    }
    if s[1].inner.left == 7 && s[1].inner.right == 9 {
        return s[1].inner.left +% s[1].inner.right;
    }
    if s[1].inner.left != 40 || s[1].inner.right != 2 {
        return 5;
    }
    s[1].inner.left +% s[1].inner.right
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { run() } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        let manifest = manifest(STEM, &[], &[]);
        // One explicit view or two successive calls may update siblings.
        // Preserve the other element and the copy taken before the calls.
        for (call, expected) in [
            (
                "let mut t: u64 = 0; patch(inout s[1].inner.left, inout t); patch(inout t, inout s[1].inner.right)",
                PROBE_OK,
            ),
            (
                "match s.try_get_mut(1) { Some(item) => patch(inout item.inner.left, inout item.inner.right), None => return 4, }",
                PROBE_OK,
            ),
            (
                "match s.try_get_mut(2) { Some(_) => return 4, None => {}, }",
                UNCHANGED,
            ),
            (
                "match s.try_get(1) { Some(item) => patch(inout item.inner.left, inout item.inner.right), None => return 4, }",
                UNCHANGED,
            ),
            (
                "let mut t: u64 = 0; patch(inout s[0..2][1].inner.left, inout t); patch(inout t, inout s[1].inner.right)",
                PROBE_OK,
            ),
            (
                "let mut t: u64 = 0; patch(inout s[1..2][0..1][0].inner.left, inout t); patch(inout t, inout s[0..2][1].inner.right)",
                PROBE_OK,
            ),
            (
                "let mut t: u64 = 0; patch(inout s[1..2][1].inner.left, inout t)",
                0,
            ),
        ] {
            let source = SOURCE.replace(DIRECT, call);
            let narrow = build(STEM, &manifest, &source).unwrap();
            let wide = support::programs::build_wide(STEM, &manifest, &source).unwrap();
            for component in [narrow, wide] {
                assert_eq!(
                    run(&component, &Ctx::default()).unwrap(),
                    expected,
                    "{call}"
                );
            }
        }
        for alias in [
            DIRECT,
            "patch(inout s[1].inner.left, inout s[0].inner.right)",
            "patch(inout s[0..2][1].inner.left, inout s[1].inner.right)",
            "patch(inout s[1..2][0..1][0].inner.left, inout s[0..2][1].inner.right)",
            "patch(inout s[1..2][1].inner.left, inout s[0].inner.right)",
            "match s.try_get_mut(1) { Some(item) => patch(inout item.inner.left, inout item.inner.left), None => return 4, }",
            "match s.try_get_mut(1) { Some(item) => patch(inout item.inner.left, inout s[1].inner.right), None => return 4, }",
            "match s.try_get_mut(1) { Some(item) => patch(inout item.inner.left, inout s[1].inner.left), None => return 4, }",
            "match s.try_get_mut(1) { Some(item) => patch(inout item.inner.left, inout s[0].inner.right), None => return 4, }",
            "patch(inout s[1].inner.left, inout s[1].inner.left)",
            "patch(inout s[1..2][0..1][0].inner.left, inout s[1].inner.left)",
        ] {
            let source = SOURCE.replace(DIRECT, alias);
            for error in [
                build(STEM, &manifest, &source).unwrap_err(),
                support::programs::build_wide(STEM, &manifest, &source).unwrap_err(),
            ] {
                assert!(error.contains(LOAN_CONFLICT), "{alias}: {error}");
            }
        }
    });
}

#[test]
fn nested_slice_loans_hold_the_match_receiver_until_exit() {
    const STEM: &str = "match-receiver-loans";
    const UPDATE: &str = "plus(inout x, d.other.try_get(0).unwrap_or(0) +% d.tag);";
    const SOURCE: &str = r#"
struct Data { xs: ChunkSeq[u64], other: ChunkSeq[u64], tag: u64 }

fn plus(inout x: u64, delta: u64) {
    x = x +% delta;
}

pub fn main() -> u64 {
    let mut d = Data { xs: ChunkSeq::new[u64](), other: ChunkSeq::new[u64](), tag: 1 };
    d.xs.push(40);
    d.xs.push(0);
    d.other.push(1);
    match d.xs.try_get_mut(0) {
        Some(x) => { plus(inout x, d.other.try_get(0).unwrap_or(0) +% d.tag); },
        None => return 1,
    }
    if d.xs.len() != 2 || d.xs.try_get(1).unwrap_or(1) != 0 { return 2; }
    d.xs.try_get(0).unwrap_or(0)
}
"#;
    const SHARED: &str = r#"
struct Item { v: u64 }
pub fn main() -> u64 {
    let mut s = ChunkSeq::new[Item]();
    s.push(Item { v: 41 });
    match s.try_get(0) {
        Some(x) => { return x.v +% s.len(); },
        None => return 1,
    }
    2
}
"#;
    with_large_stack(|| {
        let manifest = manifest(STEM, &[], &[]);
        // Sibling fields and shadowed names are independent. A copied
        // payload does not keep its receiver borrowed.
        for source in [
            SOURCE.to_owned(),
            SOURCE.replace(UPDATE, "let d = 2; plus(inout x, d);"),
            SOURCE.replace(UPDATE, "match d.other.try_get_mut(0) { Some(y) => plus(inout x, y +% d.tag), None => return 3, }"),
            SOURCE.replace(UPDATE, "d.tag = 2; plus(inout x, d.tag);"),
            SOURCE.replace("try_get_mut(0)", "try_get_mut(d.xs.len() -% 2)"),
            SOURCE
                .replace("try_get_mut(0)", "try_get(0)")
                .replace(UPDATE, "let _ = x; let _ = d.xs.try_set(0, 42);"),
            SHARED.to_owned(),
        ] {
            let component = build(STEM, &manifest, &source).unwrap();
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{source}");
        }
        for source in [
            SOURCE.replace(UPDATE, "plus(inout x, d.xs.len());"),
            SOURCE.replace(UPDATE, "plus(inout x, d.xs.try_get(1).unwrap_or(1));"),
            SOURCE.replace(UPDATE, "let _ = d.xs.try_set(1, 2);"),
            SOURCE.replace(UPDATE, "d.xs.push(0);"),
            SOURCE.replace(
                UPDATE,
                "match d.xs.try_get_mut(1) { Some(y) => plus(inout y, x), None => return 3, }",
            ),
            SOURCE.replace(UPDATE, "let _ = d.other.try_get(d.xs.len());"),
            SOURCE.replace(UPDATE, "let old = d.xs; let _ = old.len();"),
            SOURCE.replace("None => return 1", "None => return d.xs.len()"),
            SOURCE
                .replace("Some(x) =>", "Some(x) if d.xs.len() != 0 =>")
                .replace("None => return 1", "_ => return 1"),
            SHARED.replace("return x.v", "s.push(Item { v: 1 }); return x.v"),
        ] {
            let error = build(STEM, &manifest, &source).unwrap_err();
            assert!(error.contains(LOAN_CONFLICT), "{source}: {error}");
        }
    });
}

#[test]
fn dynamic_slice_order_stays_in_the_proving_branch() {
    const SOURCE: &str = r#"
fn fill(inout low: Slice[u64], inout high: Slice[u64]) {
    let _ = low.try_set(0, 40);
    let _ = high.try_set(0, 2);
}
fn partition(in a: u64, in b: u64, in c: u64) -> u64 eff [Fail[RuntimeError]] {
    let mut s: ChunkSeq[u64] = ChunkSeq::new[u64]();
    s.push(0);
    s.push(0);
    s.push(0);
    if b <= c {
        if a <= b {
            fill(inout s[0..a], inout s[c..3]);
        }
    }
    s[0] +% s[2]
}
pub fn main() -> u64 {
    handle Fail[RuntimeError] in { partition(in 1, in 1, in 2) } with {
        return value => value,
        raise(err, _) => 0,
    }
}
"#;
    with_large_stack(|| {
        let read_high = SOURCE
            .replace("inout high", "in high")
            .replace(
                "let _ = high.try_set(0, 2);",
                "let _ = low.try_set(0, high.try_get(0).unwrap_or(0) +% 42);",
            )
            .replace("inout s[c..3]", "in s[c..3]");
        let read_first = read_high
            .replace(
                "inout low: Slice[u64], in high: Slice[u64]",
                "in high: Slice[u64], inout low: Slice[u64]",
            )
            .replace("inout s[0..a], in s[c..3]", "in s[c..3], inout s[0..a]");
        let after_branches = |branches: &str| {
            let (before, tail) = SOURCE.split_once("    if b <= c {").unwrap();
            let (_, after) = tail.split_once("    s[0] +%").unwrap();
            format!(
                "{before}{branches}\n    fill(inout s[0..a], inout s[c..3]);\n    s[0] +%{after}"
            )
        };
        let common_order = after_branches(
            r#"    if b == 1 {
        if a > b || b > c { return 0; }
    } else {
        if a > c { return 0; }
    }"#,
        );
        for (stem, src) in [
            ("ordered-cuts", SOURCE.to_owned()),
            ("both-branches-order", common_order.clone()),
            (
                "alternate-branch-order",
                common_order.replace("b == 1", "b == 0"),
            ),
            (
                "both-branches-statement",
                common_order.replace("return 0; }", "return 0; } let _ = 42;"),
            ),
            (
                "only-surviving-order",
                after_branches("if b == 1 { if a > c { return 0; } } else { return 0; }"),
            ),
            ("equal-cuts", SOURCE.replace("a <= b", "a == b")),
            ("ordered-mixed-cuts", read_high.clone()),
            ("ordered-read-first", read_first.clone()),
            (
                "read-only-cut",
                SOURCE.replace(
                    "fill(inout s",
                    "let _ = wrapping_add(c, 1); let _ = s.try_get(c); fill(inout s",
                ),
            ),
            (
                "read-during-reservation",
                SOURCE
                    .replace(
                        "fn fill",
                        "fn size(in s: Slice[u64]) -> u64 { s.len() } fn fill",
                    )
                    .replace("inout low: Slice[u64],", "inout low: Slice[u64], x: u64,")
                    .replace("s[0..a], inout", "s[0..a], size(in s[0..a]), inout"),
            ),
            ("negated-cut", SOURCE.replace("b <= c", "!(b > c)")),
            (
                "conjoined-cuts",
                SOURCE
                    .replace("b <= c", "a <= b && b <= c")
                    .replace("if a <= b {", "if true {"),
            ),
            (
                "early-return-cuts",
                SOURCE
                    .replace("if b <= c {", "if a > b || b > c { return 0; } if true {")
                    .replace("if a <= b {", "if true {"),
            ),
            (
                "else-return-cut",
                SOURCE.replace("if b <= c {", "if c >= b {} else { return 0; } if true {"),
            ),
            (
                "repeated-surviving-cut-snapshots",
                after_branches(
                    "if a <= b {} else { return 0; } if b <= c {} else { return 0; } if a == b {}",
                ),
            ),
        ] {
            let component = build_std(stem, &[], &src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{stem}");
        }
        for (stem, src) in [
            ("unordered-cuts", SOURCE.replace("b <= c", "c <= b")),
            (
                "surviving-cut-disposes-rejected-arm",
                after_branches("if a <= b {} else { return 0; } if c < b {} else { return 0; }"),
            ),
            (
                "only-one-branch-orders",
                after_branches("if b == 1 { if a > c { return 0; } }"),
            ),
            (
                "contrary-branch-orders",
                common_order.replace("if a > c", "if c > a"),
            ),
            (
                "shadow-before-join",
                common_order.replace("if a > c", "let a: u64 = 0; if a > c"),
            ),
            (
                "write-after-join",
                common_order.replace("fill(inout s", "c = 0; fill(inout s"),
            ),
            (
                "skipped-branch-order",
                after_branches("let _ = true || { if a > c { return 0; } true };"),
            ),
            (
                "unordered-mixed-cuts",
                read_high.replace("b <= c", "c <= b"),
            ),
            (
                "reassigned-read-first",
                read_first.replace("fill(in s", "c = 0; fill(in s"),
            ),
            (
                "reassigned-mixed-cut",
                read_high.replace("fill(inout s", "c = 0; fill(inout s"),
            ),
            (
                "literal-mixed-overlap",
                read_high
                    .replace("s[0..a]", "s[0..2]")
                    .replace("s[c..3]", "s[1..3]"),
            ),
            ("one-sided-or", SOURCE.replace("b <= c", "b <= c || true")),
            (
                "one-sided-and",
                SOURCE.replace("if b <= c {", "if b > c && false { return 0; } if true {"),
            ),
            (
                "returned-cut-out-of-scope",
                SOURCE.replace(
                    "if b <= c {",
                    "if a == b { if b > c { return 0; } } if true {",
                ),
            ),
            (
                "reassigned-cut",
                SOURCE.replace("fill(inout s", "c = 0; fill(inout s"),
            ),
            (
                "call-mutates-cut",
                SOURCE
                    .replace("fn fill", "fn zero(inout x: u64) { x = 0; } fn fill")
                    .replace("fill(inout s", "zero(inout c); fill(inout s"),
            ),
            (
                "reassigned-intermediate",
                SOURCE.replace("if a <= b", "b = 3; if a <= b"),
            ),
            (
                "bound-changes-between-loans",
                SOURCE
                    .replace("inout low: Slice[u64],", "inout low: Slice[u64], x: u64,")
                    .replace(
                        "fill(inout s[0..a], inout s[c..3])",
                        "let mut i: u64 = 1; fill(inout s[0..i], { i = 0; 0 }, inout s[i..3])",
                    ),
            ),
            (
                "shadow-during-reservation",
                SOURCE
                    .replace("inout low: Slice[u64],", "inout low: Slice[u64], x: u64,")
                    .replace(
                        "s[0..a], inout",
                        "s[0..a], { let a: u64 = 0; let _ = s[a..3].try_set(0, 0); 0 }, inout",
                    ),
            ),
            (
                "cyclic-cuts",
                SOURCE
                    .replace("b <= c", "b == c")
                    .replace("a <= b", "a >= b"),
            ),
            (
                "shadowed-cut",
                SOURCE.replace("fill(inout s", "let c: u64 = 0; fill(inout s"),
            ),
            (
                "joined-cuts",
                SOURCE.replace(
                    "    s[0] +%",
                    "    fill(inout s[0..a], inout s[c..3]);\n    s[0] +%",
                ),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &src).unwrap_err();
            assert!(error.contains("E0301"), "{stem}: {error}");
        }
    });
}

#[test]
fn linear_temporaries_must_be_consumed() {
    fn program(body: &str) -> String {
        format!("linear struct Ticket {{ n: u64 }}\npub fn main() -> u64 {{ {body} }}")
    }
    with_large_stack(|| {
        for (stem, body) in [
            ("linear-wildcard", "let _ = Ticket { n: 42 }; 1"),
            ("linear-statement", "Ticket { n: 42 }; 1"),
            ("linear-aggregate", "let _ = (Ticket { n: 42 }, 0); 1"),
            ("linear-moved", "let t = Ticket { n: 42 }; let _ = t; 1"),
            (
                "linear-tuple-field",
                "let (_, n) = (Ticket { n: 42 }, 1); n",
            ),
            (
                "linear-match",
                "let pair = (Ticket { n: 42 }, 1); match pair { (_, n) => n, }",
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &program(body)).unwrap_err();
            assert!(error.contains("E0302"), "{stem}: {error}");
        }
        for (stem, body) in [
            ("linear-open", "let Ticket { n } = Ticket { n: 42 }; n"),
            (
                "linear-open-pair",
                "let (Ticket { n }, _) = (Ticket { n: 42 }, 1); n",
            ),
            (
                "linear-discard-copy",
                "let Ticket { n: _ } = Ticket { n: 42 }; 42",
            ),
        ] {
            let component = build_std(stem, &[], &program(body));
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{stem}");
        }
    });
}

#[test]
fn tracked_containers_and_overwrites_preserve_obligations() {
    const WRAPPER: &str = "struct Outer { inner: Inner } struct Inner { t: Ticket }";
    const VALUE: &str = "Outer { inner: Inner { t: Ticket { n: 42 } } }";
    fn source(defs: &str, body: &str) -> String {
        format!("linear struct Ticket {{ n: u64 }}\n{defs}\npub fn main() -> u64 {{ {body} }}")
    }
    with_large_stack(|| {
        for (stem, src) in [
            (
                "linear-nested-drop",
                source(WRAPPER, &format!("let _ = {VALUE}; 0")),
            ),
            (
                "linear-overwrite",
                source(
                    "",
                    "let mut t = Ticket { n: 1 }; t = Ticket { n: 42 }; let Ticket { n } = t; n",
                ),
            ),
            (
                "linear-inout",
                source(
                    "fn overwrite(inout t: Ticket) { t = Ticket { n: 2 }; }",
                    "let mut t = Ticket { n: 1 }; overwrite(inout t); let Ticket { n } = t; n",
                ),
            ),
            (
                "linear-field",
                source(
                    "struct Outer { t: Ticket }",
                    "let mut outer = Outer { t: Ticket { n: 1 } }; outer.t = Ticket { n: 42 }; let Outer { t: Ticket { n } } = outer; n",
                ),
            ),
            (
                "linear-temporary-match",
                source(
                    "fn issue() -> Ticket { Ticket { n: 42 } }",
                    "match issue() { _ => 42, }",
                ),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &src).unwrap_err();
            assert!(error.contains("E0302"), "{stem}: {error}");
        }
        let unpack = source(
            WRAPPER,
            &format!("let Outer {{ inner: Inner {{ t: Ticket {{ n }} }} }} = {VALUE}; n"),
        );
        let replace = source(
            "",
            "let mut t = Ticket { n: 1 }; let Ticket { n: old } = t; t = Ticket { n: 42 }; let Ticket { n } = t; n",
        );
        for (stem, src) in [("linear-unpack", unpack), ("linear-replace", replace)] {
            let component = build_std(stem, &[], &src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{stem}");
        }
    });
}

#[test]
fn linear_field_floor_requires_consuming_the_aggregate() {
    const PROGRAM: &str = r#"
copy struct Container { ticket: Ticket }
copy struct Ticket { n: u64 @@ linear }
pub fn main() -> u64 {
    let t = Ticket { n: 42 };
    BODY
}
"#;
    with_large_stack(|| {
        for (stem, body, code) in [
            ("floor-drop", "42", "E0302"),
            ("floor-read", "t.n", "E0302"),
            (
                "floor-wrapper",
                "let _ = Container { ticket: t }; 42",
                "E0302",
            ),
            ("floor-reuse", "let Ticket { n } = t; t.n", "E0303"),
        ] {
            let source = PROGRAM.replace("BODY", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .err()
                .unwrap_or_else(|| panic!("{stem}: ignored an explicit field floor"));
            assert!(error.contains(code), "{stem}: {error}");
        }
        let source = PROGRAM.replace("BODY", "let Ticket { n } = t; let _ = n; n");
        let component = build_std("floor-open", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn linear_field_moves_account_for_the_remaining_places() {
    const PROGRAM: &str = r#"
linear struct Ticket { n: u64 }
struct Pair { left: Ticket, right: Ticket }
struct Bag { pair: Pair, tag: u64 }
fn redeem(sink ticket: Ticket) -> u64 { let Ticket { n } = ticket; n }
fn unpack(sink p: Pair) -> u64 {
    let Pair { left, right } = p;
    redeem(sink left) +% redeem(sink right)
}
pub fn main() -> u64 {
    let bag = Bag { pair: Pair { left: Ticket { n: 20 }, right: Ticket { n: 21 } }, tag: 1 };
    BODY
}
"#;
    with_large_stack(|| {
        for (stem, body, code) in [
            ("lost-sibling", "redeem(sink bag.pair.left)", "E0302"),
            (
                "lost-short-circuit",
                "let _ = bag.tag == 0 && redeem(sink bag.pair.left) == 20; redeem(sink bag.pair.right)",
                "E0309",
            ),
            (
                "reuse-field",
                "redeem(sink bag.pair.left) +% redeem(sink bag.pair.left)",
                "E0303",
            ),
            (
                "reuse-root",
                "redeem(sink bag.pair.left) +% unpack(sink bag.pair)",
                "E0303",
            ),
            (
                "read-moved",
                "redeem(sink bag.pair.left) +% bag.pair.left.n",
                "E0303",
            ),
            (
                "different-paths",
                "if bag.tag == 1 { redeem(sink bag.pair.left) } else { redeem(sink bag.pair.right) }",
                "E0309",
            ),
        ] {
            let source = PROGRAM.replace("BODY", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .err()
                .unwrap_or_else(|| panic!("{stem}: accepted invalid field move"));
            assert!(error.contains(code), "{stem}: {error}");
        }
        for (stem, body) in [
            (
                "move-siblings",
                "redeem(sink bag.pair.left) +% redeem(sink bag.pair.right) +% bag.tag",
            ),
            ("move-parent", "unpack(sink bag.pair) +% bag.tag"),
            (
                "move-both-orders",
                "let n = if bag.tag == 1 { redeem(sink bag.pair.left) +% redeem(sink bag.pair.right) } else { redeem(sink bag.pair.right) +% redeem(sink bag.pair.left) }; n +% bag.tag",
            ),
            (
                "same-paths",
                "let n = if bag.tag == 1 { redeem(sink bag.pair.left) } else { redeem(sink bag.pair.left) }; n +% redeem(sink bag.pair.right) +% bag.tag",
            ),
        ] {
            let component = build_std(stem, &[], &PROGRAM.replace("BODY", body));
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }

        // A scalar sibling with a linear floor remains owed after the
        // resource fields move, even when both branches agree.
        let floored = PROGRAM.replace("tag: u64", "tag: u64 @@ linear");
        for (stem, body) in [
            ("lost-floor-parent", "unpack(sink bag.pair) +% bag.tag"),
            (
                "lost-floor-leaves",
                "redeem(sink bag.pair.left) +% redeem(sink bag.pair.right)",
            ),
            (
                "lost-floor-join",
                "if bag.tag == 1 { unpack(sink bag.pair) } else { unpack(sink bag.pair) }",
            ),
            (
                "floor-two-orders",
                "if bag.tag == 1 { redeem(sink bag.pair.left) +% redeem(sink bag.pair.right) } else { redeem(sink bag.pair.right) +% redeem(sink bag.pair.left) }",
            ),
        ] {
            let source = floored.replace("BODY", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source).unwrap_err();
            assert!(error.contains("E0302"), "{stem}: {error}");
        }
        let opened = floored.replace(
            "BODY",
            "let Bag { pair, tag } = bag; unpack(sink pair) +% tag",
        );
        let component = build_std("consume-floor", &[], &opened);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn caught_failures_agree_on_the_remaining_linear_fields() {
    const PROGRAM: &str = r#"
linear struct Ticket { n: u64 }
struct Pair { left: Ticket, right: Ticket }
fn redeem(sink ticket: Ticket) -> u64 { let Ticket { n } = ticket; n }
fn attempt(ok: bool) -> Result[u64, i64] { if ok { Ok(1) } else { Err(2) } }
pub fn main() -> u64 {
    let pair = Pair { left: Ticket { n: 20 }, right: Ticket { n: 21 } };
    let left = redeem(sink pair.left);
    let answer = handle Fail[i64] in {
        let a = attempt(FIRST)?;
        MIDDLE
        let b = attempt(SECOND)?;
        TAIL
    } with {
        return value => value,
        raise(err, _) => 1,
    };
    FINISH
}
"#;
    let source = |first: bool, second: bool, middle: &str, tail: &str, finish: &str| {
        PROGRAM
            .replace("FIRST", &first.to_string())
            .replace("SECOND", &second.to_string())
            .replace("MIDDLE", middle)
            .replace("TAIL", tail)
            .replace("FINISH", finish)
    };
    with_large_stack(move || {
        for (stem, first, second) in [
            ("catch-first", false, true),
            ("catch-second", true, false),
            ("catch-neither", true, true),
        ] {
            let src = source(
                first,
                second,
                "",
                "b",
                "left +% answer +% redeem(sink pair.right)",
            );
            let component = build_std(stem, &[], &src);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
        for (stem, middle, tail, code) in [
            ("catch-leak", "", "b", "E0302"),
            (
                "catch-disagree",
                "let _ = redeem(sink pair.right);",
                "b",
                "E0309",
            ),
            ("catch-skips-tail", "", "redeem(sink pair.right)", "E0309"),
            ("catch-reuse", "", "redeem(sink pair.left)", "E0303"),
        ] {
            let src = source(true, false, middle, tail, "left +% answer");
            let error = build(stem, &manifest(stem, &[], &[]), &src).unwrap_err();
            assert!(error.contains(code), "{stem}: {error}");
        }
    });
}

#[test]
fn closure_creation_transfers_linear_ownership_once() {
    const PROGRAM: &str = r#"
linear struct Ticket { n: u64 }
fn redeem(sink ticket: Ticket) -> u64 { let Ticket { n } = ticket; n }
fn once(sink f: linear fn() -> u64) -> u64 { f() }
pub fn main() -> u64 {
    let ticket = Ticket { n: 42 };
    BODY
}
"#;
    with_large_stack(|| {
        for (stem, body, code) in [
            (
                "capture-reuse",
                "once(|| redeem(sink ticket)) +% redeem(sink ticket)",
                "E0303",
            ),
            ("capture-drop", "once(|| ticket.n)", "E0302"),
            (
                "capture-double",
                "once(|| redeem(sink ticket) +% redeem(sink ticket))",
                "E0303",
            ),
            (
                "capture-shadow",
                "once(|| { let ticket = Ticket { n: 42 }; redeem(sink ticket) })",
                "E0302",
            ),
            (
                "capture-branch",
                "once(|| { if ticket.n == 42 { redeem(sink ticket) } else { 0 } })",
                "E0309",
            ),
        ] {
            let source = PROGRAM.replace("BODY", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .err()
                .unwrap_or_else(|| panic!("{stem}: accepted invalid capture"));
            assert!(error.contains(code), "{stem}: {error}");
        }
        for (stem, body) in [
            ("capture-consumed", "once(|| redeem(sink ticket))"),
            ("capture-return", "once(|| { return redeem(sink ticket); })"),
            ("capture-nested", "once(|| once(|| redeem(sink ticket)))"),
        ] {
            let component = build_std(stem, &[], &PROGRAM.replace("BODY", body));
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
    });
}

#[test]
fn nested_projections_through_an_inferred_callback() {
    const SOURCE: &str = r#"
copy struct Counters {
    written: u64,
    rejected: u64
}

copy struct Broker {
    index: u64,
    metrics: Counters,
    config: Counters
}

impl Broker {
    fn publish(inout self.{index, metrics.written}, in config: u64) {
        self.index = config;
        self.metrics.written = self.metrics.written +% 1;
    }
}

fn publish_batch(inout broker.{index, metrics.written}: Broker, in config: Counters) {
    broker.publish(config.written);
}

pub fn main() -> u64 {
    let mut broker = Broker {
        index: 0,
        metrics: Counters { written: 0, rejected: 7 },
        config: Counters { written: 41, rejected: 0 }
    };
    let update = |inout b: Broker| {
        publish_batch(inout b, in b.config);
    };
    update(inout broker);
    if broker.metrics.rejected == 7 && broker.config.written == 41 {
        broker.index +% broker.metrics.written
    } else {
        0
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("nested-forward", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let overlap = SOURCE.replace("in b.config", "in b.metrics");
        let stem = "nested-overlap";
        let error = build(stem, &manifest(stem, &[], &[]), &overlap).unwrap_err();
        assert!(error.contains("E0301"), "{error}");
    });
}

#[test]
fn fail_effect_calls_preserve_the_enclosing_obligations() {
    const SOURCE: &str = r#"
linear struct Ticket { n: u64 }
fn redeem(sink ticket: Ticket) -> u64 { let Ticket { n } = ticket; n }
fn fault(error: i64) -> u64 eff [Fail[i64]] { Fail::raise(error) }
pub fn main() -> u64 {
    let ticket = Ticket { n: 42 };
    let result: u64 = handle Fail[i64] in {
        fault(1)
    } with {
        return value => value,
        raise(err, _) => 0,
    };
    redeem(sink ticket) +% result
}
"#;
    with_large_stack(|| {
        let component = build_std("fail-borrow", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let skipped = SOURCE
            .replace("redeem(sink ticket) +% result", "result")
            .replace("fault(1)", "let x = fault(1); redeem(sink ticket) +% x");
        let local = skipped
            .replace("let ticket = Ticket { n: 42 };", "")
            .replace("let x =", "let ticket = Ticket { n: 42 }; let x =");
        let raised = local.replace(
            "let x = fault(1); redeem(sink ticket) +% x",
            "let error: i64 = 1; Fail::raise(error)",
        );
        for (stem, source, code) in [
            ("fail-skips-move", skipped, "E0309"),
            ("fail-orphan", local, "E0402"),
            ("raise-orphan", raised, "E0402"),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .err()
                .unwrap_or_else(|| panic!("{stem}: accepted abandoned linear binding"));
            assert!(error.contains(code), "{stem}: {error}");
        }
    });
}

#[test]
fn result_propagation_stops_at_the_matching_handler() {
    const SOURCE: &str = r#"
linear struct Ticket { id: u64 }
fn check() -> Result[u64, i64] { Err(1) }
pub fn main() -> u64 {
    let ticket = Ticket { id: 42 };
    let value: u64 = handle Fail[i64] in { check()? } with {
        return n => n,
        raise(err, _) => 0,
    };
    let Ticket { id } = ticket;
    id +% value
}
"#;
    with_large_stack(|| {
        let component = build_std("caught-owner", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let moved = SOURCE
            .replace("let Ticket { id } = ticket;\n    id +% value", "value")
            .replace(
                "check()?",
                "let n = check()?; let Ticket { id } = ticket; n +% id",
            );
        let local = moved
            .replace("let ticket = Ticket { id: 42 };", "")
            .replace("let n =", "let ticket = Ticket { id: 42 }; let n =");
        for (stem, source, code) in [
            ("caught-local", local, "E0402"),
            ("caught-skipped-move", moved, "E0309"),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source).unwrap_err();
            assert!(error.contains(code), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_preserves_scoped_generator_dictionaries() {
    with_large_stack(|| {
        let fixtures = support::repo().join("tests/fixtures/bounded_generics");
        for name in [
            "generator_scoped_rows",
            "generator_scoped_shadow",
            "generator_scoped_pair",
        ] {
            let source = std::fs::read_to_string(fixtures.join(format!("{name}.ves"))).unwrap();
            // The gate's Wasmtime runner calls a u64 entry. Keep the fixture's
            // signed generator and handler arithmetic intact.
            let mut program = source.replace("fn main()", "fn signed_result()");
            program.push_str("\npub fn main() -> u64 { wrapping_u64(signed_result()) }\n");
            let component = build_std(&name.replace('_', "-"), &[], &program);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), 42, "{name}");
        }
    });
}

/// The fold the file-system programs use (`mix` in [`PRELUDE`]).
fn mix(a: u64, x: u64) -> u64 {
    a.wrapping_mul(1000003).wrapping_add(x)
}

/// `sum` in [`PRELUDE`] over every byte of `b`.
fn sum(b: &[u8]) -> u64 {
    b.iter()
        .fold(0u64, |t, &x| t.wrapping_mul(31).wrapping_add(x as u64))
}

/// The error word of a path that resolves under no preopen: `Unsupported`
/// (kind 11) with ENOTSUP (95).
const UNSUPPORTED_ENOTSUP: u64 = 11 | (95 << 32);
/// The error word of a missing file: `NotFound` (kind 1) with ENOENT (2).
const NOT_FOUND_ENOENT: u64 = 1 | (2 << 32);
/// What every `@vesper-std` probe below returns when all its checks pass.
const PROBE_OK: u64 = 42;

/// Helpers every file-system program shares.
const PRELUDE: &str = r#"
fn path(in name: Str) -> ChunkSeq[u8] {
    let mut p = ChunkSeq::new[u8]();
    p.extend(in "BASE/".as_bytes());
    p.extend(in name.as_bytes());
    p
}
fn mix(acc: u64, x: u64) -> u64 { wrapping_add(wrapping_mul(acc, 1000003), x) }
fn zeros(n: u64) -> ChunkSeq[u8] {
    let mut b = ChunkSeq::new[u8]();
    for _i in 0..n { b.push(0); }
    b
}
fn sum(in b: Slice[u8], n: u64) -> u64 {
    let mut t: u64 = 0;
    for i in 0..n {
        match b.try_get(i) {
            Option::Some(x) => { t = wrapping_add(wrapping_mul(t, 31), widen_u64(x)); },
            Option::None => {},
        }
    }
    t
}
// Write `data` to `name` in `mode`: the status, error and a missing-file marker.
fn put(in name: Str, mode: u32, in data: Slice[u8]) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_open(in p.as_slice(), mode, inout err) {
        Option::Some(f) => {
            let mut f = f;
            let s = StdFs::vstd_fs_write(inout f, in data, inout err);
            StdFs::vstd_fs_close(sink f);
            mix(widen_u64(s), err)
        },
        Option::None => mix(77, err),
    }
}
// Read `name` through a buffer of `cap` bytes: length, contents and errors.
fn get(in name: Str, cap: u64) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_open(in p.as_slice(), 0, inout err) {
        Option::Some(f) => {
            let mut f = f;
            let len = StdFs::vstd_fs_file_len(in f);
            let mut buf = zeros(cap);
            let n = StdFs::vstd_fs_read(inout f, inout buf.as_slice_mut(), inout err);
            let again = StdFs::vstd_fs_read(inout f, inout buf.as_slice_mut(), inout err);
            StdFs::vstd_fs_close(sink f);
            mix(mix(mix(mix(len, n), sum(buf.as_slice(), n)), again), err)
        },
        Option::None => mix(99, err),
    }
}
"#;

const FS_PROGRAMS: &[&str] = &[
    // write, truncate, append, create_new on an existing file, read back
    // through a big and a small buffer, a missing file
    r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
    let mut acc: u64 = 0;
    acc = mix(acc, put("a.txt", 1, "hello, wasm seed".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, get("a.txt", 5));
    acc = mix(acc, put("a.txt", 3, " and more".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, put("a.txt", 1, "short".as_bytes()));
    acc = mix(acc, get("a.txt", 64));
    acc = mix(acc, put("a.txt", 2, "clash".as_bytes()));
    acc = mix(acc, put("b.txt", 2, "new".as_bytes()));
    acc = mix(acc, get("b.txt", 64));
    acc = mix(acc, get("missing.txt", 64));
    acc = mix(acc, put("no/such/dir.txt", 1, "x".as_bytes()));
    acc = mix(acc, put("empty.txt", 1, "".as_bytes()));
    acc = mix(acc, get("empty.txt", 8));
    acc
}"#,
    // directories: create (one level, all levels, existing), metadata,
    // rename, remove, a listing folded in an order-free way
    r#"fn dir(in name: Str, all: bool) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    let s = StdFs::vstd_fs_create_dir(in p.as_slice(), all, inout err);
    mix(widen_u64(s), err)
}
fn meta(in name: Str, follow: bool) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    let mut m = FsMeta { size: 0, mtime_s: 0, mtime_ns: 0, kind: 0 };
    let s = StdFs::vstd_fs_metadata(in p.as_slice(), follow, inout m, inout err);
    let recent: u64 = if m.mtime_s > 1700000000 { 1 } else { 0 };
    // A directory's size depends on the file system, so it is left out.
    let size: u64 = if m.kind == meta_kind_dir() { 0 } else { m.size };
    mix(mix(mix(mix(widen_u64(s), err), size), widen_u64(m.kind)), recent)
}
fn meta_kind_dir() -> u32 { 2 }
fn list(in name: Str, cap: u64) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    let p = path(name);
    match StdFs::vstd_fs_read_dir(in p.as_slice(), inout err) {
        Option::Some(d) => {
            let mut d = d;
            let mut total: u64 = 0;
            let mut count: u64 = 0;
            let mut short: u64 = 0;
            let mut buf = zeros(cap);
            loop {
                let mut kind: u32 = 0;
                let n = StdFs::vstd_fs_dir_next(inout d, inout buf.as_slice_mut(), inout kind);
                if n < 0 { break; }
                let len = wrapping_u64(n);
                if len > buf.len() {
                    short = wrapping_add(short, 1);
                    buf = zeros(len);
                    continue;
                }
                count = wrapping_add(count, 1);
                total = wrapping_add(total, wrapping_mul(sum(buf.as_slice(), len), widen_u64(kind)));
                // Back to the asked size, so `short` does not depend on entry order.
                buf = zeros(cap);
            }
            StdFs::vstd_fs_dir_close(sink d);
            mix(mix(mix(mix(count, total), short), err), 5)
        },
        Option::None => mix(66, err),
    }
}
pub fn main() -> u64 eff [Ffi[StdFs]] {
    let mut acc: u64 = 0;
    acc = mix(acc, dir("d1", false));
    acc = mix(acc, dir("d1", false));
    acc = mix(acc, dir("d2/x/y", false));
    acc = mix(acc, dir("d2/x/y", true));
    acc = mix(acc, dir("d2/x/y", true));
    acc = mix(acc, put("d1/f.txt", 1, "0123456789".as_bytes()));
    acc = mix(acc, dir("d1/f.txt", true));
    acc = mix(acc, put("d1/a-much-longer-file-name.txt", 1, "z".as_bytes()));
    acc = mix(acc, meta("d1/f.txt", true));
    acc = mix(acc, meta("d1", false));
    acc = mix(acc, meta("d1/none", true));
    acc = mix(acc, list("d1", 64));
    acc = mix(acc, list("d1", 4));
    acc = mix(acc, list("d2", 64));
    acc = mix(acc, list("nowhere", 64));
    let mut err: u64 = 0;
    let from = path("d1/f.txt");
    let to = path("d2/g.txt");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_rename(in from.as_slice(), in to.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, get("d2/g.txt", 64));
    acc = mix(acc, get("d1/f.txt", 64));
    let d1 = path("d1");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_dir(in d1.as_slice(), false, inout err)));
    acc = mix(acc, err);
    let g = path("d2/g.txt");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_file(in g.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_file(in g.as_slice(), inout err)));
    acc = mix(acc, err);
    let y = path("d2/x/y");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_remove_dir(in y.as_slice(), false, inout err)));
    acc = mix(acc, err);
    acc = mix(acc, widen_u64(StdFs::vstd_fs_sync_dir(in d1.as_slice(), inout err)));
    acc = mix(acc, err);
    let d2 = path("d2");
    acc = mix(acc, widen_u64(StdFs::vstd_fs_sync_dir(in d2.as_slice(), inout err)));
    acc = mix(acc, err);
    acc = mix(acc, StdFs::vstd_fs_parent_len(in "x/yz/w.txt".as_bytes()));
    acc = mix(acc, StdFs::vstd_fs_parent_len(in "plain".as_bytes()));
    acc
}"#,
];

/// The native host's answers to [`FS_PROGRAMS`].
const FS_ANSWERS: [u64; 2] = [17797870900085804813, 16407065768080495943];

#[test]
fn file_system_runs_like_the_native_host() {
    if !cfg!(target_os = "linux") {
        // Error words carry the OS errno, which is Linux's in the shims.
        return;
    }
    with_large_stack(|| {
        for (i, (body, want)) in FS_PROGRAMS.iter().zip(FS_ANSWERS).enumerate() {
            let (dir, ctx) = absolute_preopen(&format!("fs{i}"));
            let src = with_base(&format!("{PRELUDE}\n{body}"), &guest_name(&dir));
            let component = build_std(&format!("fs-{i}"), FS, &src);
            let got = run(&component, &ctx).unwrap_or_else(|e| panic!("program {i}: {e}"));
            assert_eq!(got, want, "program {i} differs from the native host");
            // The files the run left behind.
            let left: &[(&str, &[u8])] = match i {
                0 => &[("a.txt", b"short"), ("b.txt", b"new"), ("empty.txt", b"")],
                _ => &[("d1/a-much-longer-file-name.txt", b"z")],
            };
            for (name, bytes) in left {
                assert_eq!(&std::fs::read(dir.join(name)).unwrap(), bytes, "{name}");
            }
            if i == 1 {
                assert!(dir.join("d2/x").is_dir() && !dir.join("d2/x/y").exists());
            }
            let _ = std::fs::remove_dir_all(&dir);
        }
    });
}

/// Relative paths resolve against the preopen named `.`; paths outside
/// every preopen fail with NotFound (ENOENT).
#[test]
fn relative_paths_use_the_dot_preopen() {
    with_large_stack(|| {
        let src = format!(
            "{}\n{}",
            PRELUDE.replace("BASE/", ""),
            r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
        let mut acc: u64 = 0;
        acc = mix(acc, put("./rel.txt", 1, "relative".as_bytes()));
        acc = mix(acc, get("rel.txt", 64));
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in "/outside/x".as_bytes(), 0, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        acc = mix(acc, err);
        match StdFs::vstd_fs_open(in "".as_bytes(), 0, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        mix(acc, err)
    }"#
        );
        let component = build_std("rel", FS, &src);
        let dir = fresh("rel");
        let ctx = Ctx {
            dirs: vec![(dir.clone(), ".".into())],
            ..Ctx::default()
        };
        let got = run(&component, &ctx).expect("run");
        assert_eq!(std::fs::read(dir.join("rel.txt")).unwrap(), b"relative");
        let put = mix(0, 0);
        let get = mix(mix(mix(mix(8, 8), sum(b"relative")), 0), 0);
        let want = mix(
            mix(mix(mix(0, put), get), NOT_FOUND_ENOENT),
            NOT_FOUND_ENOENT,
        );
        assert_eq!(got, want);
        let _ = std::fs::remove_dir_all(&dir);
    });
}

/// The preopens the backend's table holds (host.ves).
const PREOPEN_SLOTS: usize = 16;
/// The bytes of guest preopen names the table holds.
const PREOPEN_NAME_BYTES: usize = 1024;

#[test]
fn too_many_preopens_fail_every_path() {
    // A partial preopen table could resolve a path under the wrong
    // directory, so with more preopens than it holds every path fails
    // with Unsupported (ENOTSUP).
    with_large_stack(|| {
        let src = format!(
            "{}\n{}",
            PRELUDE.replace("BASE/", ""),
            r#"pub fn main() -> u64 eff [Ffi[StdFs]] {
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in "/p16/x.txt".as_bytes(), 1, inout err) {
            Option::Some(f) => { StdFs::vstd_fs_close(sink f); },
            Option::None => {},
        }
        err
    }"#
        );
        let component = build_std("many", FS, &src);
        let root = fresh("many");
        let dirs: Vec<_> = (0..=PREOPEN_SLOTS)
            .map(|i| {
                let d = root.join(format!("p{i}"));
                std::fs::create_dir_all(&d).expect("preopen dir");
                (d, format!("/p{i}"))
            })
            .collect();
        let ctx = Ctx {
            dirs,
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run"), UNSUPPORTED_ENOTSUP);
        assert!(!root.join("p16/x.txt").exists());
        let _ = std::fs::remove_dir_all(&root);
    });
}

#[test]
fn preopen_name_overflow_fails_every_path() {
    // Only 2 preopens (< 16), whose combined guest names exceed the
    // 1,024-byte table budget, with the longer prefix second: resolves
    // must fail with Unsupported (ENOTSUP) rather than routing to `/a`.
    with_large_stack(|| {
        let long_guest = format!("/a/{}", "x".repeat(PREOPEN_NAME_BYTES));
        let target_guest = format!("{long_guest}/leaf.txt");
        let prelude = PRELUDE.replace("BASE/", "");
        let src = format!(
            r#"{prelude}
    pub fn main() -> u64 eff [Ffi[StdFs]] {{
        let mut err: u64 = 0;
        match StdFs::vstd_fs_open(in {target_guest:?}.as_bytes(), 1, inout err) {{
            Option::Some(f) => {{ StdFs::vstd_fs_close(sink f); }},
            Option::None => {{}},
        }}
        err
    }}"#
        );
        let component = build_std("preopen-names", FS, &src);
        let root = fresh("preopen-names");
        let short_dir = root.join("short");
        let long_dir = root.join("long");
        std::fs::create_dir_all(&short_dir).expect("short dir");
        std::fs::create_dir_all(&long_dir).expect("long dir");
        let ctx = Ctx {
            dirs: vec![(short_dir, "/a".into()), (long_dir, long_guest)],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run"), UNSUPPORTED_ENOTSUP);
        let _ = std::fs::remove_dir_all(&root);
    });
}

/// @vesper-std/env's arguments, variables and refused directories under WASI.
const STD_ENV_MAIN: &str = r#"use @vesper-std/env::{
    arg, arg_count, current_dir, current_exe_bytes, os, var, var_at_bytes, var_count,
};
use @vesper-std/fs::{IoError, unsupported};

fn eq_bytes(in a: Slice[u8], in b: Slice[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let ba = match a.try_get(i) {
            Option::Some(v) => v,
            Option::None => 0,
        };
        let bb = match b.try_get(i) {
            Option::Some(v) => v,
            Option::None => 1,
        };
        if ba != bb {
            return false;
        }
    }
    true
}

fn opt_str_is(in opt: Option[String], in want: Str) -> bool {
    match opt {
        Option::Some(s) => eq_bytes(in s.as_bytes(), in want.as_bytes()),
        Option::None => false,
    }
}

fn run_ops() -> u64 eff [Ffi[StdEnv], Fail[IoError]] {
    if os() != 0 {
        return 1;
    }
    if arg_count() != 2 {
        return 2;
    }
    if !opt_str_is(in arg(0), in "vesper") || !opt_str_is(in arg(1), in "--check") {
        return 3;
    }
    let past_arg = match arg(2) {
        Option::Some(_) => false,
        Option::None => true,
    };
    if !past_arg {
        return 4;
    }
    if var_count() != 2 {
        return 5;
    }
    if !opt_str_is(in var(in "VESPER_MODE"), in "wasi") {
        return 6;
    }
    let missing_var = match var(in "VESPER_UNSET") {
        Option::Some(_) => false,
        Option::None => true,
    };
    if !missing_var {
        return 7;
    }
    let has_kv = match var_at_bytes(0) {
        Option::Some(b) => b.len() > 0,
        Option::None => false,
    };
    if !has_kv {
        return 8;
    }
    let cwd_err = handle Fail[IoError] in {
        let _ = current_dir();
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == unsupported() { 1 } else { 2 },
    };
    if cwd_err != 1 {
        return 9;
    }
    let exe_err = handle Fail[IoError] in {
        let _ = current_exe_bytes();
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == unsupported() { 1 } else { 2 },
    };
    if exe_err != 1 {
        return 10;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdEnv]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_env_high_level_ops_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-env-high-level", &["env", "fs"], STD_ENV_MAIN);
        let ctx = Ctx {
            args: vec!["vesper", "--check"],
            env: vec![("VESPER_MODE", "wasi"), ("PWD", "/work")],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).expect("run std_env probe"), PROBE_OK);
    });
}

/// @vesper-std/fs's `list_dir` and `walk` over a small tree.
const STD_FS_WALK_MAIN: &str = r#"use @vesper-std/fs::{IoError, kind_dir, kind_file, not_found};
use @vesper-std/fs::walk::{entry_count, entry_join, entry_kind, entry_path, list_dir, walk};

fn eq_bytes(in a: Slice[u8], in b: Slice[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    for i in 0..a.len() {
        let ba = match a.try_get(i) {
            Option::Some(v) => v,
            Option::None => 0,
        };
        let bb = match b.try_get(i) {
            Option::Some(v) => v,
            Option::None => 1,
        };
        if ba != bb {
            return false;
        }
    }
    true
}

fn path_is(in opt: Option[String], in want: Str) -> bool {
    match opt {
        Option::Some(s) => eq_bytes(in s.as_bytes(), in want.as_bytes()),
        Option::None => false,
    }
}

fn run_ops() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let entries = list_dir(in "/work/root");
    if entry_count(in entries) != 3 {
        return 1;
    }
    if !path_is(in entry_path(in entries, 0), in "a.txt") || entry_kind(in entries, 0) != kind_file() {
        return 2;
    }
    if !path_is(in entry_path(in entries, 1), in "b") || entry_kind(in entries, 1) != kind_dir() {
        return 3;
    }
    if !path_is(in entry_path(in entries, 2), in "z.txt") || entry_kind(in entries, 2) != kind_file() {
        return 4;
    }

    let walked = walk(in "/work/root");
    if entry_count(in walked) != 4 {
        return 5;
    }
    if !path_is(in entry_path(in walked, 0), in "a.txt") {
        return 6;
    }
    if !path_is(in entry_path(in walked, 1), in "b") {
        return 7;
    }
    if !path_is(in entry_path(in walked, 2), in "b/c.txt") {
        return 8;
    }
    if !path_is(in entry_path(in walked, 3), in "z.txt") {
        return 9;
    }
    let joined = entry_join(in "/work/root".as_bytes(), in walked, 2);
    if !eq_bytes(in joined.as_slice(), in "/work/root/b/c.txt".as_bytes()) {
        return 10;
    }

    let missing = handle Fail[IoError] in {
        let _ = list_dir(in "/work/does-not-exist");
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == not_found() { 1 } else { 2 },
    };
    if missing != 1 {
        return 11;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_fs_list_dir_and_walk_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-fs-walk", FS, STD_FS_WALK_MAIN);
        let work = fresh("std-fs-walk");
        std::fs::create_dir_all(work.join("root/b")).unwrap();
        std::fs::write(work.join("root/z.txt"), b"z").unwrap();
        std::fs::write(work.join("root/a.txt"), b"a").unwrap();
        std::fs::write(work.join("root/b/c.txt"), b"c").unwrap();
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run std_fs walk probe"),
            PROBE_OK
        );
        let _ = std::fs::remove_dir_all(&work);
    });
}

/// @vesper-std/fs's whole-file, directory and rename operations.
const STD_FS_HIGH_LEVEL_MAIN: &str = r#"use @vesper-std/fs::{
    IoError, already_exists, append, copy, create_dir_all, create_new, exists, is_dir_path,
    is_file_path, kind_dir, kind_file, metadata, read_string, rename, write,
};

fn run_ops() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    create_dir_all(in "/work/a/b/c");
    // Idempotent on existing directory.
    create_dir_all(in "/work/a/b/c");
    if !is_dir_path(in "/work/a/b/c".as_bytes()) {
        return 1;
    }

    create_new(in "/work/a/b/c/log.txt", in "hi".as_bytes());
    let dup = handle Fail[IoError] in {
        create_new(in "/work/a/b/c/log.txt", in "dup".as_bytes());
        0
    } with {
        return v => v,
        raise(e, _k) => if e.kind == already_exists() { 1 } else { 2 },
    };
    if dup != 1 {
        return 2;
    }

    append(in "/work/a/b/c/log.txt", in "!".as_bytes());
    let text = read_string(in "/work/a/b/c/log.txt");
    if text.as_bytes().len() != 3 {
        return 3;
    }

    let copied = copy(in "/work/a/b/c/log.txt", in "/work/a/copy.txt");
    if copied != 3 {
        return 4;
    }
    rename(in "/work/a/copy.txt", in "/work/a/moved.txt");
    if exists(in "/work/a/copy.txt") || !is_file_path(in "/work/a/moved.txt".as_bytes()) {
        return 5;
    }

    let fm = metadata(in "/work/a/moved.txt");
    if fm.kind != kind_file() || fm.size != 3 {
        return 6;
    }
    let dm = metadata(in "/work/a/b");
    if dm.kind != kind_dir() {
        return 7;
    }

    write(in "/work/a/moved.txt", in "done".as_bytes());
    let fm2 = metadata(in "/work/a/moved.txt");
    if fm2.size != 4 {
        return 8;
    }
    42
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        run_ops()
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

#[test]
fn std_fs_high_level_ops_work_under_wasi() {
    with_large_stack(|| {
        let component = build_std("std-fs-high-level", FS, STD_FS_HIGH_LEVEL_MAIN);
        let work = fresh("std-fs-high-level");
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run std_fs high-level probe"),
            PROBE_OK
        );
        assert_eq!(
            std::fs::read_to_string(work.join("a/b/c/log.txt")).unwrap(),
            "hi!"
        );
        assert_eq!(
            std::fs::read_to_string(work.join("a/moved.txt")).unwrap(),
            "done"
        );
        let _ = std::fs::remove_dir_all(&work);
    });
}

#[cfg(unix)]
#[test]
fn std_fs_bounded_source_read_refuses_final_symlinks_under_wasi() {
    const SOURCE: &str = r#"
use @vesper-std/fs::{IoError, read_nofollow_limit, read_path_limit};

fn probe() -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let regular = read_nofollow_limit(in "/work/source.ves".as_bytes(), 4);
    if !regular.id.regular || regular.id.size != 3 || regular.bytes.len() != 3 {
        return 1;
    }
    if regular.bytes.try_get(0) != Option::Some(b'a') {
        return 2;
    }
    let at_limit = read_nofollow_limit(in "/work/source.ves".as_bytes(), 3);
    if !at_limit.id.regular || at_limit.id.size != 3 || at_limit.bytes.len() != 0 {
        return 3;
    }
    let linked = read_path_limit(in "/work/link.ves".as_bytes(), 2);
    if linked.len() != 2 || linked.try_get(1) != Option::Some(b'b') {
        return 4;
    }
    let refused = handle Fail[IoError] in {
        let attempted = read_nofollow_limit(in "/work/link.ves".as_bytes(), 4);
        !attempted.id.regular && attempted.bytes.len() == 0
    } with {
        return ok => ok,
        raise(_, _) => true,
    };
    if refused { 42 } else { 5 }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        probe()
    } with {
        return code => code,
        raise(_, _) => 6,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("std-fs-nofollow", FS, SOURCE);
        let work = fresh("std-fs-nofollow");
        std::fs::write(work.join("source.ves"), b"abc").unwrap();
        std::os::unix::fs::symlink("source.ves", work.join("link.ves")).unwrap();
        let ctx = Ctx {
            dirs: vec![(work, "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run bounded source read probe"),
            PROBE_OK
        );
    });
}

/// @vesper-std/fs's `remove_dir_all` on a nested tree.
const REMOVE_DIR_ALL_MAIN: &str = r#"use @vesper-std/fs::{ IoError, exists, not_found, remove_dir_all };

fn run_remove(in path: Str) -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        remove_dir_all(in path);
        0
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    let ok = run_remove(in "/work/tree");
    if ok != 0 {
        return ok;
    }
    if exists(in "/work/tree") {
        return 2;
    }
    let missing = run_remove(in "/work/missing");
    if missing == wrapping_add(1_000_000, widen_u64(not_found())) {
        42
    } else {
        missing
    }
}
"#;

#[test]
fn remove_dir_all_deletes_nested_tree_under_wasi() {
    with_large_stack(|| {
        let component = build_std("remove-dir-all", FS, REMOVE_DIR_ALL_MAIN);
        let work = fresh("remove-dir-all");
        std::fs::create_dir_all(work.join("tree/a/b")).unwrap();
        std::fs::create_dir_all(work.join("tree/empty_sub")).unwrap();
        std::fs::write(work.join("tree/root.txt"), b"root").unwrap();
        std::fs::write(work.join("tree/a/b/file.txt"), b"nested").unwrap();
        let ctx = Ctx {
            dirs: vec![(work.clone(), "/work".to_string())],
            ..Ctx::default()
        };
        assert_eq!(
            run(&component, &ctx).expect("run remove_dir_all probe"),
            PROBE_OK
        );
        assert!(!work.join("tree").exists());
        let _ = std::fs::remove_dir_all(&work);
    });
}

/// The store of a run that captures what the guest writes or watches its
/// file-system calls.
struct Host {
    wasi: wasmtime_wasi::WasiCtx,
    table: wasmtime_wasi::ResourceTable,
}

impl wasmtime_wasi::WasiView for Host {
    fn ctx(&mut self) -> wasmtime_wasi::WasiCtxView<'_> {
        wasmtime_wasi::WasiCtxView {
            ctx: &mut self.wasi,
            table: &mut self.table,
        }
    }
}

/// Calls the entry `main` of `component` in `store` and returns its `u64`.
fn call_main(
    store: &mut wasmtime::Store<Host>,
    linker: &wasmtime::component::Linker<Host>,
    component: &wasmtime::component::Component,
) -> u64 {
    use wasmtime::component::Val;
    let instance = linker
        .instantiate(&mut *store, component)
        .expect("instantiate");
    let iface = instance
        .get_export_index(&mut *store, None, ENTRY_INTERFACE)
        .expect("entry interface");
    let main = instance
        .get_export_index(&mut *store, Some(&iface), "main")
        .expect("main");
    let func = instance.get_func(&mut *store, main).expect("main func");
    let mut results = [Val::U64(0)];
    func.call(&mut *store, &[], &mut results)
        .expect("call main");
    match results[0] {
        Val::U64(x) => x,
        ref other => panic!("unexpected result: {other:?}"),
    }
}

/// `write_stdout` and `write_stderr`.
const STDIO_MAIN: &str = r#"use @vesper-std/fs::{ IoError, write_stderr, write_stdout };

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        write_stdout(in "hello stdout\n".as_bytes());
        write_stderr(in "hello stderr\n".as_bytes());
        42
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}
"#;

/// The capacity of each pipe that captures the guest's output.
const PIPE_BYTES: usize = 1 << 16;

#[test]
fn write_stdout_and_write_stderr_emit_to_wasi_streams() {
    with_large_stack(|| {
        use wasmtime::component::{Component, Linker};
        let wasm = build_std("stdio", FS, STDIO_MAIN);
        let mut cfg = wasmtime::Config::new();
        cfg.wasm_component_model(true);
        let engine = wasmtime::Engine::new(&cfg).unwrap();
        let component = Component::new(&engine, &wasm).expect("load stdio component");
        let mut linker = Linker::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).unwrap();
        let stdout_pipe = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(PIPE_BYTES);
        let stderr_pipe = wasmtime_wasi::p2::pipe::MemoryOutputPipe::new(PIPE_BYTES);
        let mut builder = wasmtime_wasi::WasiCtxBuilder::new();
        builder.stdout(stdout_pipe.clone());
        builder.stderr(stderr_pipe.clone());
        let mut store = wasmtime::Store::new(
            &engine,
            Host {
                wasi: builder.build(),
                table: wasmtime_wasi::ResourceTable::new(),
            },
        );
        assert_eq!(call_main(&mut store, &linker, &component), PROBE_OK);
        assert_eq!(stdout_pipe.contents().as_ref(), b"hello stdout\n");
        assert_eq!(stderr_pipe.contents().as_ref(), b"hello stderr\n");
    });
}

/// `replace_path`, then a raw `vstd_fs_sync_dir` of its directory.
const SYNC_MAIN: &str = r#"use @vesper-std/fs::{ IoError, replace_path };

fn run_replace() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        replace_path(in "/work/out.bin".as_bytes(), in "ok".as_bytes());
        0
    } with {
        return v => v,
        raise(e, _k) => wrapping_add(1_000_000, widen_u64(e.kind)),
    }
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    let r = run_replace();
    if r != 0 {
        return r;
    }
    let mut err: u64 = 0;
    let s = StdFs::vstd_fs_sync_dir(in "/work".as_bytes(), inout err);
    if s != 0 {
        return wrapping_add(2_000_000, err);
    }
    0
}
"#;

/// [`SYNC_MAIN`]'s answer when `replace_path` fails: 1,000,000 plus the
/// `IoError` kind.
const REPLACE_FAILED: u64 = 1_000_000;
/// [`SYNC_MAIN`]'s answer when `vstd_fs_sync_dir` fails: 2,000,000 plus its
/// error word.
const SYNC_DIR_FAILED: u64 = 2_000_000;
/// Linux's EIO, the errno of the injected failure.
const EIO: u64 = 5;

#[test]
fn sync_dir_invokes_descriptor_sync_and_propagates_errors() {
    with_large_stack(sync_dir_checks);
}

fn sync_dir_checks() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};
    use wasmtime::component::{Component, Linker, Resource};
    use wasmtime_wasi::filesystem::WasiFilesystemView;
    use wasmtime_wasi::p2::bindings::sync::filesystem::types::{
        Descriptor, DescriptorType, ErrorCode, Host as TypesHost, HostDescriptor,
    };

    let component_bytes = build_std("sync-observe", FS, SYNC_MAIN);
    let base = fresh("sync-dir-observe");

    let run_with_sync_hook = |fail_on_call: Option<usize>| -> (u64, usize, Vec<DescriptorType>) {
        let mut c = wasmtime::Config::new();
        c.wasm_component_model(true);
        let engine = wasmtime::Engine::new(&c).expect("engine");
        let component = Component::new(&engine, &component_bytes).expect("component");
        let mut linker = Linker::<Host>::new(&engine);
        wasmtime_wasi::p2::add_to_linker_sync(&mut linker).expect("wasi");
        linker.allow_shadowing(true);
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_hook = Arc::clone(&calls);
        let kinds = Arc::new(Mutex::new(Vec::new()));
        let kinds_hook = Arc::clone(&kinds);
        linker
            .instance("wasi:filesystem/types@0.2.12")
            .expect("filesystem types instance")
            .func_wrap(
                "[method]descriptor.sync",
                move |mut caller: wasmtime::StoreContextMut<'_, Host>,
                      (desc,): (Resource<Descriptor>,)|
                      -> wasmtime::Result<(Result<(), ErrorCode>,)> {
                    let n = calls_hook.fetch_add(1, Ordering::SeqCst) + 1;
                    let mut fs_view = WasiFilesystemView::filesystem(caller.data_mut());
                    let kind = HostDescriptor::stat(&mut fs_view, Resource::new_borrow(desc.rep()))
                        .expect("stat descriptor before sync")
                        .type_;
                    kinds_hook.lock().unwrap().push(kind);
                    if fail_on_call == Some(n) {
                        return Ok((Err(ErrorCode::Io),));
                    }
                    match HostDescriptor::sync(&mut fs_view, desc) {
                        Ok(()) => Ok((Ok(()),)),
                        Err(err) => {
                            let code = TypesHost::convert_error_code(&mut fs_view, err)?;
                            // Windows FlushFileBuffers denies directory handles with ERROR_ACCESS_DENIED.
                            if cfg!(windows)
                                && kind == DescriptorType::Directory
                                && code == ErrorCode::Access
                            {
                                return Ok((Ok(()),));
                            }
                            Ok((Err(code),))
                        }
                    }
                },
            )
            .expect("shadow descriptor.sync");

        let mut b = wasmtime_wasi::WasiCtxBuilder::new();
        b.preopened_dir(&base, "/work", wasmtime_wasi::FsPerms::ReadWrite)
            .expect("preopen");
        let mut store = wasmtime::Store::new(
            &engine,
            Host {
                wasi: b.build(),
                table: wasmtime_wasi::ResourceTable::new(),
            },
        );
        let got = call_main(&mut store, &linker, &component);
        let recorded = kinds.lock().unwrap().clone();
        (got, calls.load(Ordering::SeqCst), recorded)
    };

    // Pass 1: replace_path syncs the temp file (call 1) and parent dir (call 2),
    // then direct vstd_fs_sync_dir syncs `/work` (call 3).
    let (ok_got, ok_calls, ok_kinds) = run_with_sync_hook(None);
    assert_eq!(ok_got, 0);
    assert_eq!(ok_calls, 3);
    assert_eq!(
        ok_kinds,
        vec![
            DescriptorType::RegularFile,
            DescriptorType::Directory,
            DescriptorType::Directory,
        ]
    );
    assert_eq!(std::fs::read(base.join("out.bin")).unwrap(), b"ok");

    // Pass 2: inject EIO on call 2 (replace_path's directory sync after file sync + rename)
    // and verify replace_path surfaces IoError instead of acknowledging success.
    let (dir_fail_got, dir_fail_calls, dir_fail_kinds) = run_with_sync_hook(Some(2));
    assert_eq!(dir_fail_calls, 2);
    assert_eq!(
        dir_fail_kinds,
        vec![DescriptorType::RegularFile, DescriptorType::Directory]
    );
    assert!(
        (REPLACE_FAILED..SYNC_DIR_FAILED).contains(&dir_fail_got),
        "expected Fail[IoError] from replace_path dir sync failure, got {dir_fail_got}"
    );

    // Pass 3: let replace_path succeed (calls 1..=2) and fail call 3 (direct
    // StdFs::vstd_fs_sync_dir) with ErrorCode::Io; verify non-zero status and EIO errno (5).
    let (raw_fail_got, raw_fail_calls, raw_fail_kinds) = run_with_sync_hook(Some(3));
    assert_eq!(raw_fail_calls, 3);
    assert_eq!(
        raw_fail_kinds,
        vec![
            DescriptorType::RegularFile,
            DescriptorType::Directory,
            DescriptorType::Directory,
        ]
    );
    assert!(
        raw_fail_got >= SYNC_DIR_FAILED,
        "expected vstd_fs_sync_dir failure, got {raw_fail_got}"
    );
    let err_word = raw_fail_got - SYNC_DIR_FAILED;
    assert_eq!(
        err_word >> 32,
        EIO,
        "expected Linux EIO (5), got err_word={err_word:#x}"
    );

    let _ = std::fs::remove_dir_all(&base);
}

#[test]
fn env_package_selects_wasi_arguments() {
    with_large_stack(|| {
        let component = build_std(
            "wasi-env",
            ENV,
            "use @vesper-std/env::{arg_count};\nfn main() -> u64 eff [Ffi[StdEnv]] { arg_count() }",
        );
        let ctx = Ctx {
            args: vec!["seed", "input"],
            ..Ctx::default()
        };
        assert_eq!(run(&component, &ctx).unwrap(), 2);
    });
}

/// `fold` over each argument, environment variable and the working
/// directory, through the raw `StdEnv` imports.
const ARGUMENTS_MAIN: &str = r#"
fn mix(acc: u64, x: u64) -> u64 { wrapping_add(wrapping_mul(acc, 1000003), x) }
fn sum(in b: Slice[u8], n: u64) -> u64 {
    let mut t: u64 = 0;
    for i in 0..n {
        match b.try_get(i) {
            Option::Some(x) => { t = wrapping_add(wrapping_mul(t, 31), widen_u64(x)); },
            Option::None => {},
        }
    }
    t
}
fn zeros(n: u64) -> ChunkSeq[u8] {
    let mut b = ChunkSeq::new[u8]();
    for _i in 0..n { b.push(0); }
    b
}
fn fold(n: i64, in b: ChunkSeq[u8]) -> u64 {
    if n < 0 { 12345 } else {
        let len = wrapping_u64(n);
        if len > b.len() { mix(len, 54321) } else { mix(len, sum(b.as_slice(), len)) }
    }
}
fn main() -> u64 eff [Ffi[StdEnv]] {
    let mut acc = StdEnv::vstd_env_arg_count();
    let mut buf = zeros(16);
    for i in 0..4 {
        let n = StdEnv::vstd_env_arg(i, inout buf.as_slice_mut());
        acc = mix(acc, fold(n, buf));
    }
    let mut small = zeros(2);
    acc = mix(acc, fold(StdEnv::vstd_env_arg(1, inout small.as_slice_mut()), small));
    acc = mix(acc, StdEnv::vstd_env_var_count());
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "HOME".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "MISSING".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "A=B".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var(in "".as_bytes(), inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var_at(1, inout buf.as_slice_mut()), buf));
    acc = mix(acc, fold(StdEnv::vstd_env_var_at(7, inout buf.as_slice_mut()), buf));
    let mut err: u64 = 0;
    acc = mix(acc, fold(StdEnv::vstd_env_current_dir(inout buf.as_slice_mut(), inout err), buf));
    acc = mix(acc, err);
    mix(acc, widen_u64(StdEnv::vstd_env_os()))
}"#;

/// No initial directory under WASI: `Unsupported` as the shim's error word.
const UNSUPPORTED: u64 = 11;
/// `fold` of an absent value.
const ABSENT: u64 = 12345;
/// `fold` of a value longer than its buffer.
const TOO_LONG: u64 = 54321;
/// The buffer `ARGUMENTS_MAIN` reads values into.
const ARGUMENT_BUFFER: usize = 16;
/// The short buffer it reads one argument into.
const SHORT_BUFFER: usize = 2;
/// The arguments it reads, one past the three the context gives.
const ARGUMENTS_READ: usize = 4;
/// The variables it asks for that the context does not set.
const MISSING_VARS_READ: usize = 3;

#[test]
fn arguments_and_environment_come_from_wasi() {
    with_large_stack(|| {
        let component = build_std("arguments", ENV, ARGUMENTS_MAIN);
        let ctx = Ctx {
            args: vec!["seed", "build", "src/lib.ves"],
            env: vec![("PATH", "/bin"), ("HOME", "/home/v"), ("LANG", "C")],
            ..Ctx::default()
        };
        // The same fold over the context's values.
        let fold = |v: Option<&[u8]>, cap: usize| match v {
            None => ABSENT,
            Some(b) if b.len() > cap => mix(b.len() as u64, TOO_LONG),
            Some(b) => mix(b.len() as u64, sum(b)),
        };
        let mut want = ctx.args.len() as u64;
        for i in 0..ARGUMENTS_READ {
            want = mix(
                want,
                fold(ctx.args.get(i).map(|a| a.as_bytes()), ARGUMENT_BUFFER),
            );
        }
        want = mix(want, fold(Some(b"build"), SHORT_BUFFER));
        want = mix(want, ctx.env.len() as u64);
        want = mix(want, fold(Some(b"/home/v"), ARGUMENT_BUFFER));
        for _ in 0..MISSING_VARS_READ {
            want = mix(want, ABSENT);
        }
        want = mix(want, fold(Some(b"HOME=/home/v"), ARGUMENT_BUFFER));
        want = mix(want, ABSENT);
        want = mix(want, ABSENT);
        want = mix(want, UNSUPPORTED);
        want = mix(want, 0);
        assert_eq!(run(&component, &ctx).expect("run"), want);
    });
}

/// Heap programs: `Box`, recursive enums through it, owned fields moved
/// and dropped, `@fip` reuse, and a tail loop that evacuates the heap
/// while boxes are live.
const HEAP_PROGRAMS: &[&str] = &[
    r#"enum List { Nil, Cons(u64, Box[List]) }
fn build(n: u64) -> List { if n == 0 { List::Nil } else { List::Cons(n, Box::new(build(wrapping_sub(n, 1)))) } }
fn total(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, total(r)) } } }
fn main() -> u64 { let l = build(10); total(l) }"#,
    r#"enum Tree { Leaf(u64), Node(Box[Tree], Box[Tree]) }
fn mk(d: u64) -> Tree { if d == 0 { Tree::Leaf(1) } else { Tree::Node(Box::new(mk(wrapping_sub(d, 1))), Box::new(mk(wrapping_sub(d, 1)))) } }
fn count(sink t: Tree) -> u64 { match t { Tree::Leaf(x) => x, Tree::Node(a, b) => { let Box(l) = a; let Box(r) = b; wrapping_add(count(sink l), count(sink r)) } } }
fn main() -> u64 { count(mk(6)) }"#,
    // A tail-recursive loop whose accumulator is a boxed list: each
    // iteration's garbage is reclaimed while the list stays live.
    r#"enum List { Nil, Cons(u64, Box[List]) }
fn push_n(n: u64, sink acc: List) -> List { if n == 0 { acc } else { push_n(wrapping_sub(n, 1), List::Cons(n, Box::new(sink acc))) } }
fn len(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(_x, rest) => match rest { Box(r) => wrapping_add(1, len(r)) } } }
fn sum(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, sum(r)) } } }
fn main() -> u64 { let l = push_n(300, List::Nil); wrapping_add(wrapping_mul(len(l), 1000000), sum(l)) }"#,
    // A struct with a boxed owned field, moved out and replaced.
    r#"struct Node { value: u64, next: Option[Box[Node]] }
fn chain(n: u64) -> Node { if n == 0 { Node { value: 0, next: Option::None } } else { Node { value: n, next: Option::Some(Box::new(chain(wrapping_sub(n, 1)))) } } }
fn walk(sink n: Node) -> u64 { let Node { value, next } = n; match next { Option::None => value, Option::Some(b) => { let Box(m) = b; wrapping_add(wrapping_mul(value, 3), walk(sink m)) } } }
fn main() -> u64 { walk(chain(20)) }"#,
    // `@fip` in-place reuse of an unpacked box.
    r#"enum List { Nil, Cons(u64, Box[List]) }
@fip fn inc_all(sink l: List) -> List { match l { List::Nil => List::Nil, List::Cons(x, rest) => { let Box(r) = rest; List::Cons(wrapping_add(x, 1), Box::new(inc_all(sink r))) } } }
fn build(n: u64) -> List { if n == 0 { List::Nil } else { List::Cons(n, Box::new(build(wrapping_sub(n, 1)))) } }
fn sum(in l: List) -> u64 { match l { List::Nil => 0, List::Cons(x, rest) => match rest { Box(r) => wrapping_add(x, sum(r)) } } }
fn main() -> u64 { sum(inc_all(build(30))) }"#,
];
/// The evaluator's answers to [`HEAP_PROGRAMS`].
const HEAP_ANSWERS: [&str; 5] = ["55", "64", "300045150", "630", "495"];

#[test]
fn boxes_and_recursive_enums_run_like_the_evaluator() {
    with_large_stack(|| {
        for (i, (src, want)) in HEAP_PROGRAMS.iter().zip(HEAP_ANSWERS).enumerate() {
            let component = build_std(&format!("heap-{i}"), &[], src);
            assert_eq!(answer(&component, &Ctx::default()), want, "program {i}");
        }
    });
}

#[test]
fn stage2_resumes_straight_line_generator_and_fuses_after_exhaustion() {
    const SOURCE: &str = r#"
pub gen fn items(value: u64) -> u64 {
    let mut value: u64 = value;
    yield value;
    value = wrapping_add(value, 2);
    let value: i64 = wrapping_sub(wrapping_i64(value), 11);
    yield wrapping_u64(value);
    yield wrapping_u64(value);
}

gen fn bonus[T: mod copy](sink value: T, sink another: T) {
    let mut current: T = value;
    yield current;
    current = another;
    yield current;
}

copy struct Point { x: u64, y: u64 }

gen fn coordinates(sink point: Point) {
    let mut current: Point = point;
    yield current;
    current.x = current.y;
    yield current;
}

pub fn main() -> u64 {
    let mut cursor = items(19);
    let mut total: u64 = 0;
    for item in inout cursor {
        total = wrapping_add(total, item);
    }
    let mut extra = bonus(2u64, 1u64);
    for item in inout extra {
        total = wrapping_add(total, item);
    }
    let mut flags = bonus(true, false);
    match Stream::next(inout flags) {
        Option::Some(true) => (),
        _ => return 0,
    };
    let mut positions = coordinates(sink Point { x: 20, y: 22 });
    let mut coordinate_sum: u64 = 0;
    for point in inout positions {
        coordinate_sum = wrapping_add(coordinate_sum, point.x);
    }
    if coordinate_sum != total { return 0; }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 generator"),
            PROBE_OK
        );
        let linear = "linear struct Ticket { value: u64 }
            gen fn items[T: mod copy](sink value: T) -> T { yield value; }
            pub fn main() -> u64 {
                let mut cursor = items(sink Ticket { value: 42 });
                match cursor.next() {
                    Option::Some(ticket) => { let Ticket { value } = ticket; value },
                    Option::None => 0,
                }
            }";
        let stem = "generator-copy-bound";
        let error = build(stem, &manifest(stem, &[], &[]), linear)
            .expect_err("reject a linear item type in a copy-bounded generator");
        assert!(error.contains("E0200"), "{error}");

        let view = "copy struct View { text: Str }
            gen fn items(sink view: View) -> u64 { yield view.text.len(); }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-copy-record-with-view";
        let error = build(stem, &manifest(stem, &[], &[]), view)
            .expect_err("reject generator records that contain second-class views");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_resumes_inherent_generator_methods() {
    const SOURCE: &str = r#"
copy struct Range { start: u64 }
impl Range {
    pub gen fn items(in self) -> u64 {
        let mut value: u64 = self.start;
        yield value;
        value = wrapping_add(value, 1);
        yield value;
    }
    fn start(in self) -> u64 { self.start }
}

copy struct Last { value: u64 }
impl Last {
    affine gen fn items(sink self: Self) -> u64 { yield self.value; }
}

pub fn main() -> u64 {
    let first = Range { start: 10 };
    let mut both = first.items();
    let mut total: u64 = 0;
    for value in inout both { total = wrapping_add(total, value); }
    let last = Last { value: 21 };
    let mut one = (sink last).items();
    for value in inout one { total = wrapping_add(total, value); }
    if first.start() == 10 { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-methods", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 generator methods"),
            PROBE_OK
        );
        let borrowed = "copy struct Cursor { value: u64 }
            impl Cursor {
                gen fn items(inout self) -> u64 { yield self.value; }
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-method-borrow";
        let error = build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect_err("reject an exclusive generator receiver");
        assert!(
            error.contains("E0320") && error.contains("cannot retain mutable borrows"),
            "{error}"
        );
    });
}

#[test]
fn stage2_delegates_to_fresh_and_local_generators() {
    const SOURCE: &str = r#"
gen fn leaf(start: u64) -> u64 {
    yield start;
    yield wrapping_add(start, 1);
}

gen fn empty() -> u64 { return; }

fn delegate_start(inout calls: u64) -> u64 {
    calls = wrapping_add(calls, 1);
    11
}

gen fn parent(use_leaf: bool) {
    let mut calls: u64 = 0;
    yield 10;
    yield from empty();
    if use_leaf { yield from leaf(delegate_start(inout calls)); }
    if calls == 1 { yield 9; }
}

gen fn outer() { yield from parent(true) }

gen fn lend() {
    let mut child = leaf(20);
    yield from inout child;
    match child.next() {
        Option::None => { yield 1; },
        Option::Some(_) => { yield 100; },
    }
}

pub fn main() -> u64 {
    let mut cursor = outer();
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    let mut local = lend();
    let mut other: u64 = 0;
    for item in inout local { other = wrapping_add(other, item); }
    if other != total { return 0; }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-delegation", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 owned delegation"),
            PROBE_OK
        );
        let borrowed = "gen fn leaf() -> u64 { yield 42; }
            gen fn parent() -> u64 {
                let stream = leaf();
                yield from inout stream;
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-borrowed-delegation";
        let error = build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect_err("reject delegation from an immutable local");
        assert!(
            error.contains("supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_polls_borrowed_and_boxed_dynamic_streams() {
    const SOURCE: &str = r#"
trait Stream[T] { fn next(inout self) -> Option[T]; }
affine struct Ticket { value: Option[u64] }
affine struct Double { value: Option[u64] }
affine struct Holder { pending: Ticket, base: u64 }
impl Stream[u64] for Ticket {
    fn next(inout self) -> Option[u64] { replace(inout self.value, Option::None) }
}
impl Stream[u64] for Double {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.value, Option::None) {
            Option::Some(n) => Option::Some(n *% 2), Option::None => Option::None,
        }
    }
}
fn first(inout cursor: dyn Stream[u64]) -> u64 {
    let mut value: u64 = 0;
    for item in inout cursor { value = item; break; }
    value
}
fn choose(double: bool) -> Box[dyn Stream[u64]] {
    if double { Box::new(Double { value: Option::Some(10) }) }
    else { Box::new(Ticket { value: Option::Some(10) }) }
}
pub fn main() -> u64 {
    let mut holder = Holder { pending: Ticket { value: Option::Some(11) }, base: 1 };
    let mut sum = first(inout holder.pending) +% first(inout holder.pending) +% holder.base;
    let mut boxed = choose(true);
    sum = sum +% first(inout boxed) +% first(inout boxed);
    for item in choose(false) { sum = sum +% item; }
    sum
}
"#;
    with_large_stack(|| {
        let component = build_std("dynamic-stream-writeback", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let ordered = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Counter { pending: Option[u64] }
            impl Stream[u64] for Counter {
                fn next(inout self) -> Option[u64] { replace(inout self.pending, Option::None) }
            }
            fn read(sink before: u64, inout cursor: dyn Stream[u64], after: u64) -> u64 {
                for item in inout cursor { return before +% item +% after; }
                0
            }
            pub fn main() -> u64 {
                let mut before: u64 = 12;
                let mut counter = Counter { pending: Option::Some(20) };
                let value = read(sink before, inout counter, { before = 99; 10 });
                value +% read(0, inout counter, 0)
            }
        "#;
        let component = build_std("dynamic-stream-argument-order", &[], ordered);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let aborted = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Counter { left: u64 }
            impl Stream[u64] for Counter {
                fn next(inout self) -> Option[u64] {
                    self.left = self.left -% 1;
                    Option::Some(self.left)
                }
            }
            fn partial(inout stream: dyn Stream[u64]) -> u64 eff [Fail[u64]] {
                for item in inout stream { Fail::raise(item); }
                0
            }
            pub fn main() -> u64 {
                let mut counter = Counter { left: 22 };
                let value = handle Fail[u64] in { partial(inout counter) }
                    with { return result => result, raise(error, k) => error, };
                value +% counter.left
            }
        "#;
        let component = build_std("dynamic-stream-abort-writeback", &[], aborted);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let generated = r#"
            use @vesper-std/stream::{Stream};
            gen fn items(value: u64) -> u64 { yield value; }
            fn first(inout stream: dyn Stream[u64]) -> u64 {
                for item in inout stream { return item; }
                0
            }
            fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(22)) }
            pub fn main() -> u64 {
                let mut concrete = items(20);
                let mut erased = boxed();
                first(inout concrete) +% first(inout erased) +% first(inout concrete)
            }
        "#;
        let component = build_std("dynamic-stream-generated-cursors", &["stream"], generated);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let generic = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            struct Number { value: u64 }
            struct Flag { value: bool }
            impl Stream[u64] for Number {
                fn next(inout self) -> Option[u64] { Option::Some(self.value) }
            }
            impl Stream[bool] for Flag {
                fn next(inout self) -> Option[bool] { Option::Some(self.value) }
            }
            fn first[T: mod copy](otherwise: T, inout stream: dyn Stream[T]) -> T {
                for item in inout stream { return item; }
                otherwise
            }
            fn forward[U: mod copy](otherwise: U, inout stream: dyn Stream[U]) -> U {
                first[U](otherwise, inout stream)
            }
            pub fn main() -> u64 {
                let mut n = Number { value: 42 };
                let mut flag = Flag { value: true };
                if forward[bool](false, inout flag) { forward[u64](0, inout n) } else { 0 }
            }
        "#;
        let component = build_std("dynamic-generic-stream-consumer", &[], generic);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let mismatched = r#"
            trait Stream[T] { fn next(inout self) -> Option[T]; }
            affine struct Flag { value: bool }
            impl Stream[bool] for Flag {
                fn next(inout self) -> Option[bool] { Option::Some(self.value) }
            }
            fn first(inout cursor: dyn Stream[u64]) -> u64 {
                for item in inout cursor { return item; }
                0
            }
            pub fn main() -> u64 {
                let mut flag = Flag { value: true };
                first(inout flag)
            }
        "#;
        let stem = "dynamic-stream-wrong-item";
        let error = build(stem, &manifest(stem, &[], &[]), mismatched)
            .expect_err("reject a concrete Stream[bool] argument at a dyn Stream[u64] boundary");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_delegates_generic_constructors() {
    const SOURCE: &str = r#"
linear gen fn once[T: mod copy](sink value: T) -> T { yield value; }
linear gen fn twice[U: mod copy](sink value: U) -> U {
    let child = once(value);
    yield from child;
    yield from once[U](value);
}
gen fn pair[A: mod copy, B: mod copy](sink a: A, sink b: B) -> (B, A) { yield (b, a); }
fn twenty() -> u64 { 20 }
gen fn pairs() -> (u64, bool) {
    yield from pair(true, twenty());
    yield from pair[bool, u64](true, 20);
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in twice[u64](1) { total = total +% item; }
    for (n, enabled) in pairs() { if enabled { total = total +% n; } }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-generic-delegation", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let affine_parent = SOURCE.replace("linear gen fn twice", "gen fn twice");
        let stem = "generator-generic-delegation-affine-parent";
        let error = build(stem, &manifest(stem, &[], &[]), &affine_parent)
            .expect_err("an affine parent cannot abandon its generic linear child");
        assert!(error.contains("E0002"), "{error}");

        let weak_bound = format!(
            "{SOURCE} fn forward[A: mod affine](sink value: A) {{
                let cursor = once[A](sink value); (sink cursor).drain();
            }}"
        );
        let stem = "generator-generic-delegation-weak-bound";
        let error = build(stem, &manifest(stem, &[], &[]), &weak_bound)
            .expect_err("an affine type parameter cannot fill a Copy slot");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_exhausts_owned_linear_delegates() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn take(sink t: Ticket) -> u64 { let Ticket { amount } = t; amount }

linear gen fn tickets(start: u64) -> Ticket {
    yield Ticket { amount: start };
    yield Ticket { amount: start +% 1 };
}
linear gen fn empty() -> Ticket { return; }
linear gen fn parent(start: u64) -> Ticket {
    yield from empty();
    yield from tickets(start);
    yield from empty();
    yield Ticket { amount: 3 };
}
linear gen fn outer() -> Ticket {
    let child = parent(1);
    yield from child;
}

linear gen fn numbers(start: u64) -> u64 { yield start; yield start +% 1; }
linear gen fn counted() -> u64 { yield from numbers(41); yield 43; }
linear gen fn lent() -> u64 {
    let mut child = numbers(20);
    yield from inout child;
    (sink child).drain();
    yield 1;
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut order: u64 = 0;
    for ticket in outer() { order = order *% 10 +% take(sink ticket); }
    let mut cursor = counted();
    let first = cursor.next().unwrap_or(0);
    let second = cursor.next().unwrap_or(0);
    let third = cursor.next().unwrap_or(0);
    let done = cursor.next().is_none() && cursor.next().is_none();
    (sink cursor).drain();
    let mut borrowed_total: u64 = 0;
    for item in lent() { borrowed_total = borrowed_total +% item; }
    if order == 123 && first == 41 && third == 43 && done && borrowed_total == 42 { second } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-linear-delegation", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (stem, body, code) in [
            (
                "generator-affine-parent-linear-child",
                "gen fn bad() -> u64 { yield from numbers(41); } pub fn main() -> u64 { 42 }",
                "E0002",
            ),
            (
                "generator-dropped-linear-delegate",
                "pub fn main() -> u64 { let mut cursor = counted(); cursor.next(); 42 }",
                "E0302",
            ),
            (
                "generator-abandoned-linear-delegated-item",
                "pub fn main() -> u64 { for _ in outer() {} 42 }",
                "E0302",
            ),
            (
                "generator-dropped-wrapped-linear-delegate",
                "pub fn main() -> u64 { match Option::Some(counted()) { Option::Some(_) => 42, Option::None => 0 } }",
                "E0302",
            ),
            (
                "generator-reused-linear-delegate",
                "linear gen fn reused() -> u64 { let mut child = numbers(1); yield from child; (sink child).drain(); }
                 pub fn main() -> u64 { let stream = reused(); (sink stream).drain(); 42 }",
                "E0303",
            ),
        ] {
            let source = format!("{SOURCE}{body}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject abandonment of an owned child or its item");
            assert!(error.contains(code), "{error}");
        }
    });
}

#[test]
fn stage2_delegation_moves_affine_items_and_fuses_on_failure() {
    const SOURCE: &str = r#"
fn word(value: u64) -> ChunkSeq[u64] {
    let mut words = ChunkSeq::new[u64]();
    words.push(value);
    words
}

gen fn rows() -> ChunkSeq[u64] {
    yield word(20);
    yield word(22);
}

gen fn rows_parent() { yield from rows() }

gen fn dividing(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield 10;
    yield 84 / divisor;
}

gen fn guarded(divisor: u64) -> u64 eff [Fail[RuntimeError]] {
    yield from dividing(divisor);
    yield 100;
}

fn after_failure() -> u64 {
    let mut cursor = guarded(0);
    let first = handle Fail[RuntimeError] in {
        match cursor.next() { Option::Some(v) => v, Option::None => 0 }
    } with { return v => v, raise(error, _) => 0, };
    let second = handle Fail[RuntimeError] in {
        match cursor.next() { Option::Some(_) => 0, Option::None => 1 }
    } with { return v => v, raise(error, _) => 32, };
    let fused = handle Fail[RuntimeError] in {
        match cursor.next() { Option::None => true, Option::Some(_) => false }
    } with { return v => v, raise(error, _) => false, };
    if fused { wrapping_add(first, second) } else { 0 }
}

pub fn main() -> u64 {
    let mut cursor = rows_parent();
    let mut total: u64 = 0;
    for words in inout cursor {
        total = wrapping_add(total, words.try_get(0).unwrap_or(0));
    }
    if after_failure() == total { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-delegated-effects-and-owners", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run Stage 2 delegated effect and owner paths"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_pure_copy_linear_generator_drains_remaining_items() {
    const SOURCE: &str = r#"
linear gen fn items(first: u64) -> u64 {
    let mut value: u64 = first;
    while value < 45 {
        yield value;
        value = wrapping_add(value, 1);
    }
}

linear gen fn empty() -> u64 { return; }

pub fn main() -> u64 {
    let mut cursor = items(42);
    let first = cursor.next().unwrap_or(0);
    (sink cursor).drain();
    let clean = empty();
    (sink clean).drain();
    first
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-drain", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("drain Stage 2 linear generators"),
            PROBE_OK
        );
        let affine_item = "linear gen fn items() -> ChunkSeq[u64] {
                yield ChunkSeq::new[u64]();
            }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-linear-affine-item";
        let error = build(stem, &manifest(stem, &[], &[]), affine_item)
            .expect_err("reject a non-copy item in a copy-only linear frame");
        assert!(error.contains("require copy yielded items"), "{error}");
    });
}

#[test]
fn stage2_transfers_linear_generator_items_through_owned_iteration() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear struct Envelope { ticket: Ticket }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { amount } = ticket;
    amount
}
linear gen fn tickets() -> Ticket {
    yield Ticket { amount: 10 };
    yield Ticket { amount: 12 };
    yield Ticket { amount: 20 };
}
"#;
    const EXHAUSTED: &str = r#"
pub fn main() -> u64 {
    let mut cursor = tickets();
    let first = match cursor.next() {
        Option::Some(ticket) => consume(sink ticket),
        Option::None => 0,
    };
    let mut total: u64 = first;
    for ticket in cursor {
        let envelope = Envelope { ticket };
        let Envelope { ticket } = envelope;
        total = wrapping_add(total, consume(sink ticket));
        continue;
    }
    total
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{EXHAUSTED}");
        let component = build_std("generator-linear-item-exhaustion", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("transfer each ticket and consume the cursor"),
            PROBE_OK
        );
        for (stem, body, diagnostic) in [
            (
                "generator-linear-item-wildcard",
                "for _ in tickets() {}",
                "E0302",
            ),
            (
                "generator-linear-item-live-on-continue",
                "for ticket in tickets() { continue; }",
                "E0302",
            ),
            (
                "generator-linear-item-double-consume",
                "for ticket in tickets() { consume(sink ticket); consume(sink ticket); }",
                "E0303",
            ),
            (
                "generator-linear-item-discarded-poll",
                "let mut cursor = tickets(); let _ = cursor.next(); for ticket in cursor { consume(sink ticket); }",
                "E0302",
            ),
            (
                "generator-linear-item-discarded-field",
                "for ticket in tickets() { let Envelope { ticket: _ } = Envelope { ticket }; }",
                "E0302",
            ),
        ] {
            let source = format!("{SOURCE} pub fn main() -> u64 {{ {body} 42 }}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an operation that abandons or duplicates a linear item");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
        let stem = "generator-linear-item-drain";
        let source = format!(
            "{SOURCE} pub fn main() -> u64 {{ let cursor = tickets(); (sink cursor).drain(); 42 }}"
        );
        build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("linear items cannot be drained without a consumer");
    });
}

#[test]
fn stage2_transfers_nested_linear_generator_items() {
    const SOURCE: &str = r#"
linear struct Permit { amount: u64 }
linear struct Parcel { permit: Permit, lines: ChunkSeq[u64] }
fn pack(amount: u64, line: u64) -> Parcel {
    let mut lines = ChunkSeq::new[u64]();
    lines.push(line);
    Parcel { permit: Permit { amount }, lines }
}
fn redeem(sink permit: Permit) -> u64 {
    let Permit { amount } = permit;
    amount
}
linear gen fn parcels() -> Parcel {
    yield pack(10, 11);
    yield pack(9, 12);
}
linear gen fn pairs() -> (Permit, Permit) {
    yield (Permit { amount: 20 }, Permit { amount: 22 });
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut parcels_total: u64 = 0;
    for parcel in parcels() {
        let Parcel { permit, lines } = parcel;
        parcels_total = parcels_total +% redeem(sink permit) +% lines.try_get(0).unwrap_or(0);
    }
    let mut pairs_total: u64 = 0;
    for (first, second) in pairs() {
        pairs_total = pairs_total +% redeem(sink first) +% redeem(sink second);
    }
    if parcels_total == pairs_total { parcels_total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-nested-linear-items", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("transfer nested owners and use sequence data"),
            PROBE_OK
        );
        for (stem, body) in [
            (
                "generator-nested-linear-wildcard",
                "for parcel in parcels() { let Parcel { permit: _, lines: _ } = parcel; }",
            ),
            (
                "generator-nested-linear-unused",
                "for parcel in parcels() { let Parcel { permit, lines: _ } = parcel; }",
            ),
            (
                "generator-tuple-linear-wildcard",
                "for (first, _) in pairs() { redeem(sink first); }",
            ),
        ] {
            let source = format!("{SOURCE} pub fn main() -> u64 {{ {body} 42 }}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an abandoned nested owner");
            assert!(error.contains("E0302"), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_retains_sink_owned_linear_generator_captures() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear struct Seal { increment: u64 }
fn amount(in ticket: Ticket) -> u64 { ticket.amount }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
fn unseal(sink seal: Seal) {
    let Seal { increment: _ } = seal;
}
linear gen fn items(sink ticket: Ticket, sink seal: Seal) -> u64 {
    let start: u64 = amount(in ticket);
    yield start;
    yield start +% amount(in ticket) +% seal.increment;
    finish(sink ticket);
    unseal(sink seal);
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let ticket = Ticket { amount: 10 };
    let seal = Seal { increment: 3 };
    let mut cursor = items(sink ticket, sink seal);
    let first = match cursor.next() { Option::Some(value) => value, Option::None => 0 };
    let second = match cursor.next() { Option::Some(value) => value, Option::None => 0 };
    let done = match cursor.next() { Option::None => true, Option::Some(_) => false };
    let fused = match cursor.next() { Option::None => true, Option::Some(_) => false };
    (sink cursor).drain();
    let mut total: u64 = first +% second;
    let ticket = Ticket { amount: 2 };
    let seal = Seal { increment: 3 };
    for value in items(sink ticket, sink seal) { total = total +% value; }
    if done && fused { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-linear-capture", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume and exhaust the captured owner"),
            PROBE_OK
        );
        for (stem, from, to, diagnostic) in [
            (
                "generator-linear-capture-leak",
                "    unseal(sink seal);",
                "",
                "E0302",
            ),
            (
                "generator-linear-capture-early-exit",
                "    unseal(sink seal);",
                "    return;",
                "E0302",
            ),
            (
                "generator-linear-capture-reuse",
                "    yield start;",
                "    finish(sink ticket); yield start;",
                "E0303",
            ),
            (
                "generator-linear-capture-borrowed",
                "fn items(sink ticket",
                "fn items(in ticket",
                "sink-owned linear capture",
            ),
        ] {
            let source = source.replace(from, to);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsafe linear capture");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_specializes_linear_generator_captures_and_exhaustion() {
    const SOURCE: &str = r#"
linear struct Ticket[T: mod copy] { stamp: T }
linear struct NonCopy {}
fn finish[T: mod copy](sink ticket: Ticket[T]) {
    let Ticket { stamp: _ } = ticket;
}
linear gen fn items[T: mod copy](sink ticket: Ticket[T], last: T) -> T {
    yield ticket.stamp;
    yield last;
    finish[T](sink ticket);
}
"#;
    const MAIN: &str = r#"
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let ticket: Ticket[u64] = Ticket { stamp: 20 };
    for item in items[u64](sink ticket, 22) {
        total = total +% item;
    }
    let ticket: Ticket[bool] = Ticket { stamp: true };
    let mut cursor = items[bool](sink ticket, false);
    let first = match cursor.next() { Option::Some(value) => value, Option::None => false };
    (sink cursor).drain();
    if first { total } else { 0 }
}
"#;
    with_large_stack(|| {
        let source = format!("{SOURCE}{MAIN}");
        let component = build_std("generator-generic-linear-capture", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-generic-linear-capture-noncopy-argument";
        let source = format!(
            "{SOURCE} pub fn main() -> u64 {{
                let cursor = items[NonCopy](sink Ticket {{ stamp: NonCopy {{}} }}, NonCopy {{}});
                (sink cursor).drain();
                42
            }}"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("non-copy type argument cannot use a frame specialized for Copy");
        assert!(error.contains("E0200"), "{error}");
    });
}

#[test]
fn stage2_fuses_linear_generator_after_consuming_its_capture_on_failure() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink ticket: Ticket, fail: bool) -> u64 eff [Fail[RuntimeError]] {
    yield ticket.amount;
    finish(sink ticket);
    if fail { Fail::raise(RuntimeError::DivisionByZero); }
    yield 22;
}
pub fn main() -> u64 {
    let mut failed = items(sink Ticket { amount: 20 }, true);
    let start: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let error: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let fused: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { failed.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let finished: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink failed).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let pending = items(sink Ticket { amount: 1 }, true);
    let propagated: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink pending).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let mut healthy = items(sink Ticket { amount: 2 }, false);
    let first: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { healthy.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let last: Result[Option[u64], RuntimeError] = handle Fail[RuntimeError] in { healthy.next() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    let healthy_done: Result[(), RuntimeError] = handle Fail[RuntimeError] in { (sink healthy).drain() } with {
        return value => Result::Ok(value), raise(error, _) => Result::Err(error),
    };
    match (
        start, error, fused, finished, propagated, first, last, healthy_done
    ) {
        (
            Result::Ok(Option::Some(20)), Result::Err(RuntimeError::DivisionByZero),
            Result::Ok(Option::None), Result::Ok(()), Result::Err(RuntimeError::DivisionByZero),
            Result::Ok(Option::Some(2)), Result::Ok(Option::Some(22)), Result::Ok(())
        ) => 42,
        _ => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-failure", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-capture-abort-live";
        let source = SOURCE.replace(
            "    finish(sink ticket);\n    if fail { Fail::raise(RuntimeError::DivisionByZero); }",
            "    if fail { Fail::raise(RuntimeError::DivisionByZero); }\n    finish(sink ticket);",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("aborting while the restored owner is live must fail");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-hidden-abort";
        let source = source
            .replace(
                "if fail { Fail::raise(RuntimeError::DivisionByZero); }",
                "if fail { hidden(); }",
            )
            .replace(
                "linear gen fn items",
                "fn hidden() { Fail::raise(RuntimeError::DivisionByZero); }\nlinear gen fn items",
            );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an omitted effect annotation must not hide an abort with a live capture");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-unrelated-after-discharge";
        let source = SOURCE
            .replace("pub fn main()", "fn run_case()")
            .replace(
                "linear gen fn items",
                "effect Stop { fn stop(); }\nfn hidden() { Stop::stop(); }\nlinear gen fn items",
            )
            .replace(
                "    finish(sink ticket);",
                "    finish(sink ticket);\n    if fail { hidden(); }",
            );
        let source = format!(
            "{source}\npub fn main() -> u64 {{ handle Stop in {{ run_case() }} with {{ return value => value, stop(_) => 0 }} }}"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an unrelated abort must not escape the checked Fail poll");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_resumes_linear_generator_effects_with_a_live_capture() {
    const SOURCE: &str = r#"
linear effect Ask { fn ask(base: u64) -> u64; }
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink ticket: Ticket) -> u64 eff [Ask] {
    yield Ask::ask(ticket.amount);
    yield Ask::ask(ticket.amount +% 1);
    finish(sink ticket);
}
fn run_case() -> u64 {
    let mut cursor = items(sink Ticket { amount: 10 });
    let first: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let second: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let done: Option[u64] = handle Ask in { cursor.next() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    handle Ask in { (sink cursor).drain() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    let pending = items(sink Ticket { amount: 1 });
    handle Ask in { (sink pending).drain() } with {
        return value => value, ask(base, resume) => resume(base +% 10),
    };
    match (first, second, done) {
        (Option::Some(20), Option::Some(21), Option::None) => 42,
        _ => 0,
    }
}
pub fn main() -> u64 { run_case() }
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-resumption", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-capture-discarded-resumption";
        let source = SOURCE.replacen(
            "ask(base, resume) => resume(base +% 10)",
            "ask(_, resume) => Option::None",
            1,
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a live generator capture requires its handler to resume");
        assert!(error.contains("E0302"), "{error}");

        let stem = "generator-linear-capture-post-resume-abort";
        let source = SOURCE
            .replacen("ask(base, resume) => resume(base +% 10)", "ask(base, resume) => { let value = resume(base +% 10); Stop::stop(); value }", 1)
            .replace("fn run_case() -> u64", "effect Stop { fn stop(); }\nfn run_case() -> u64 eff [Stop]")
            .replace("pub fn main() -> u64 { run_case() }", "pub fn main() -> u64 { handle Stop in { run_case() } with { return value => value, stop(_) => 0 } }");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("an effect after resumption could abandon the republished capture");
        assert!(error.contains("E0402"), "{error}");

        let stem = "generator-linear-capture-ambient-drain";
        let source = SOURCE
            .replace(
                "handle Ask in { (sink pending).drain() } with {\n        return value => value, ask(base, resume) => resume(base +% 10),\n    };",
                "(sink pending).drain();",
            )
            .replace("fn run_case() -> u64", "fn run_case() -> u64 eff [Ask]")
            .replace("pub fn main() -> u64 { run_case() }", "pub fn main() -> u64 { handle Ask in { run_case() } with { return value => value, ask(base, resume) => resume(base +% 10) } }");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a declared ambient effect alone cannot protect a consuming drain");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_handles_a_linear_generators_complete_effect_row() {
    const SOURCE: &str = r#"
linear effect Ask { fn ask(increment: bool, x: u64) -> u64; }
linear effect Scale { fn scale(x: u64) -> u64; }
fn request(x: u64) -> u64 eff [Ask] { Ask::ask(true, x) }
fn adjust(x: u64) -> u64 eff [Ask, Scale] { Scale::scale(request(x)) }
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) { let Ticket { amount: _ } = ticket; }
linear gen fn items(sink ticket: Ticket) -> u64 eff [Ask, Scale] {
    yield adjust(ticket.amount);
    finish(sink ticket);
}
pub fn main() -> u64 {
    let mut cursor = items(sink Ticket { amount: 20 });
    let first: Option[u64] = handle Ask in {
        handle Scale in { cursor.next() } with {
            return x => x, scale(x, k) => k(x *% 2),
        }
    } with { return x => x, ask(increment, x, k) => if increment { k(x +% 1) } else { k(x) } };
    handle Scale in {
        handle Ask in { (sink cursor).drain() } with {
            return x => x, ask(increment, x, k) => if increment { k(x +% 1) } else { k(x) },
        }
    } with { return x => x, scale(x, k) => k(x *% 2) };
    first.unwrap_or(0)
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-multiple-linear-effects", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let stem = "generator-incomplete-handler-chain";
        let source = SOURCE.replacen("else { k(x) }", "else { Option::None }", 1);
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("every handler must resume while the frame owns a ticket");
        assert!(error.contains("E0309"), "{error}");
        let stem = "generator-handler-captured-owner";
        let source = SOURCE
            .replace("pub fn main()", "fn redeem(sink t: Ticket) -> u64 { let Ticket { amount } = t; amount }\npub fn main()")
            .replace("let mut cursor", "let extra = Ticket { amount: 2 }; let mut cursor")
            .replacen("k(x +% 1)", "k(redeem(sink extra))", 1)
            .replace("first.unwrap_or", "finish(sink extra); first.unwrap_or");
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("a resuming clause cannot consume an enclosing owner");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_lowers_linear_generators_that_destructure_over_ordinary_effects() {
    const GENERATOR: &str = r#"
linear struct Ticket { value: u64 }
copy struct Pair { low: u64, high: u64 }
effect Measure { fn read(sink input: u64) -> u64; }
effect Check { fn validate(sink input: u64) -> u64; }
fn consume(sink ticket: Ticket) -> u64 { let Ticket { value } = ticket; value }
linear gen fn observed(sink ticket: Ticket) -> Ticket eff [Measure, Check] {
    let Ticket { value } = ticket;
    let measured = if value == 0 { Check::validate(value) } else { Measure::read(value) };
    yield Ticket { value: Check::validate(measured) };
}
gen fn pairs(pair: Pair) -> u64 {
    let Pair { low, high } = pair;
    let (first, second): (u64, u64) = (low, high);
    yield first;
    yield second;
}
"#;
    with_large_stack(|| {
        let source = format!(
            "{GENERATOR}pub fn main() -> u64 {{
    let mut total: u64 = 0;
    let pair = Pair {{ low: 20, high: 22 }};
    for item in pairs(pair) {{
        total = total +% item;
    }}
    if total == 42 {{ 42 }} else {{ total }}
}}\n"
        );
        let component = build_std("generator-destructuring-lets", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        // An abortable handler cannot be proved to preserve the linear frame.
        let stem = "generator-abortable-handler-owner";
        let source = format!(
            "{GENERATOR}pub fn main() -> u64 {{
    let mut cursor = observed(sink Ticket {{ value: 5 }});
    let first: Option[Ticket] = handle Measure in {{
        handle Check in {{ cursor.next() }} with {{ return x => x, validate(input, k) => k(input +% 1) }}
    }} with {{ return x => x, read(input, k) => k(input *% 2) }};
    match first {{
        Option::Some(ticket) => consume(sink ticket),
        Option::None => 0
    }}
}}\n"
        );
        let error = build(stem, &manifest(stem, &[], &[]), &source)
            .expect_err("ordinary handlers may abort while the frame owns a ticket");
        assert!(error.contains("E0402"), "{error}");
    });
}

#[test]
fn stage2_transfers_linear_capture_owners_in_yield_order() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
linear gen fn items(sink first: Ticket, sink last: Ticket) -> Ticket {
    yield first;
    yield last;
}
pub fn main() -> u64 {
    let first = Ticket { amount: 4 };
    let last = Ticket { amount: 2 };
    let mut total: u64 = 0;
    for ticket in items(sink first, sink last) {
        let Ticket { amount } = ticket;
        total = total *% 10 +% amount;
    }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-capture-transfer", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_preserves_generator_comparison_operand_widths() {
    const SOURCE: &str = r#"
gen fn checks(minimum: i64, maximum: u64, zero: f32, nan: f64) -> u64 {
    let signed: bool = { yield 1; minimum } < 0;
    if signed { yield 2; }
    let unsigned: bool = 9223372036854775808 <= { yield 3; maximum };
    if unsigned { yield 4; }
    let equal: bool = { yield 5; zero } == 0.0;
    if equal { yield 6; }
    let distinct: bool = nan != { yield 7; nan };
    if distinct { yield 8; }
    let ordered: bool = { yield 9; nan } >= nan;
    if ordered { yield 0; }
    let greater: bool = zero > { yield 1; -3.25 };
    if greater { yield 2; }
}
pub fn main() -> u64 {
    let mut digits: u64 = 0;
    for n in checks(-9223372036854775808, 18446744073709551615, -0.0, from_bits_f64(9221120237041090560)) {
        digits = digits *% 10 +% n;
    }
    if digits == 12345678912 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-comparison-widths", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let mismatched = SOURCE.replace("== 0.0", "== maximum");
        let stem = "generator-comparison-mismatched";
        let error = build(stem, &manifest(stem, &[], &[]), &mismatched)
            .expect_err("reject f32 and u64 operands of a suspended comparison");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_moves_linear_generator_captures_along_selected_edges() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
fn finish(sink ticket: Ticket) {
    let Ticket { amount: _ } = ticket;
}
linear gen fn items(sink left: Ticket, sink right: Ticket, chosen: bool) -> u64 {
    if chosen {
        finish(sink left);
        yield right.amount;
        finish(sink right);
        return;
    } else {
        finish(sink right);
        yield left.amount;
        finish(sink left);
    }
}
fn read(chosen: bool) -> u64 {
    let left = Ticket { amount: 19 };
    let right = Ticket { amount: 23 };
    let mut total: u64 = 0;
    for value in items(sink left, sink right, chosen) { total = total +% value; }
    total
}
pub fn main() -> u64 { read(true) +% read(false) }
"#;
    const BAD_JOIN: &str = r#"
linear gen fn inconsistent(sink ticket: Ticket, chosen: bool) -> u64 {
    if chosen { yield 1; finish(sink ticket); }
    yield 2;
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-linear-branch-captures", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        let stem = "generator-linear-branch-live-on-return";
        let abandoned = SOURCE.replace(
            "        finish(sink right);\n        return;",
            "        return;",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &abandoned)
            .expect_err("return cannot abandon the restored branch capture");
        assert!(error.contains("E0302"), "{error}");

        let stem = "generator-linear-branch-inconsistent-join";
        let inconsistent = format!("{SOURCE}{BAD_JOIN}");
        let error = build(stem, &manifest(stem, &[], &[]), &inconsistent)
            .expect_err("joining branches cannot abandon a capture");
        assert!(error.contains("E0309"), "{error}");
    });
}

#[test]
fn stage2_resumes_generator_operands_in_evaluation_order() {
    const SOURCE: &str = r#"
fn difference(first: u64, second: u64) -> u64 { second -% first }
fn after(unit: ()) -> u64 { 3 }
fn complete(unit: ()) -> () { unit }

gen fn items(chosen: bool) -> u64 {
    let mut ticks: u64 = 0;
    yield ({ yield 1; ticks = ticks +% 1; ticks } +% { yield 2; ticks = ticks +% 1; ticks });
    if ({ yield 4; chosen } && { yield 5; false }) || { yield 6; true } {
        yield ticks;
    }
    if chosen || { yield 7; false } { yield 8; }
    yield difference(ticks, { yield 9; ticks = ticks +% 1; ticks });
    yield after(yield 2);
    complete(yield 4)
}

fn digits(chosen: bool) -> u64 {
    let mut stream = items(chosen);
    let mut result: u64 = 0;
    for item in inout stream { result = result *% 10 +% item; }
    match stream.next() { Option::None => result, Option::Some(_) => 0 }
}

pub fn main() -> u64 {
    if digits(true) == 1234562891234 && digits(false) == 123462791234 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-operand-order", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_infers_generator_items_and_resumes_composite_operands() {
    const SOURCE: &str = r#"
copy struct Counter { count: u64 }
fn value() -> u64 { 23 }
fn identity[T: mod copy](item: T) -> T { item }
gen fn inferred() { yield 1; yield identity(value()); }
gen fn composite() -> u64 {
    let mut number: u64 = 1;
    let pair: (u64, bool) = (
        { yield 2; number },
        !{ yield 3; number = 11; false }
    );
    let field: u64 = identity[u64](({ yield 4; Counter { count: number } }).count);
    match pair { (saved, true) => { yield saved +% field; }, _ => {} }
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for x in inferred() { total = total +% x; }
    for x in composite() { total = total +% x; }
    if total == 45 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-composite-operands", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_resumes_typed_copy_initializers() {
    const SOURCE: &str = r#"
gen fn items(chosen: bool) -> u64 {
    let mut outer: u64 = 5;
    let result: u64 = {
        let outer: u64 = {
            outer = wrapping_add(outer, 2);
            yield 10;
            12
        };
        if chosen { yield outer; 13 } else { 100 }
    };
    yield result;
    yield outer;
}

pub fn main() -> u64 {
    let mut cursor = items(true);
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    match cursor.next() {
        Option::None => total,
        Option::Some(_) => 0,
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-copy-initializer", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume a Stage 2 initializer"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_generators_transfer_noncopy_locals_between_polls() {
    const SOURCE: &str = r#"
linear struct Ticket { amount: u64 }
affine struct Packet { amount: u64 }
fn redeem(sink ticket: Ticket) -> u64 {
    let Ticket { amount } = ticket;
    amount
}
fn unpack(sink packet: Packet) -> u64 {
    let Packet { amount } = packet;
    amount
}
linear gen fn tickets(chosen: bool) -> u64 {
    let ticket: Ticket = { yield 1; Ticket { amount: 19 } };
    if chosen { yield 2; }
    let amount: u64 = redeem(sink ticket);
    yield amount;
    yield 1;
}
gen fn packets() -> u64 {
    let packet: Packet = Packet { amount: 17 };
    yield 1;
    let amount: u64 = unpack(sink packet);
    yield amount;
    yield 1;
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for amount in tickets(true) { total = wrapping_add(total, amount); }
    for amount in packets() { total = wrapping_add(total, amount); }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-noncopy-locals", &[], SOURCE);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (stem, from, to, diagnostic) in [
            (
                "generator-linear-local-abandoned",
                "let amount: u64 = redeem(sink ticket);",
                "let amount: u64 = 0;",
                "E0302",
            ),
            (
                "generator-linear-local-reused",
                "let amount: u64 = redeem(sink ticket);",
                "redeem(sink ticket); let amount: u64 = redeem(sink ticket);",
                "E0303",
            ),
            (
                "generator-affine-local-reused",
                "let amount: u64 = unpack(sink packet);",
                "unpack(sink packet); let amount: u64 = unpack(sink packet);",
                "E0303",
            ),
        ] {
            let source = SOURCE.replace(from, to);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsafe moves of a generator local");
            assert!(error.contains(diagnostic), "{stem}: {error}");
        }
    });
}

#[test]
fn stage2_generators_hold_owned_sequences_in_their_frames() {
    const SOURCE: &str = r#"
gen fn words(sink wire: ChunkSeq[u64]) -> u64 {
    let mut index: u64 = 0;
    while index < wire.len() {
        let word: u64 = match wire.try_get(index) {
            Option::Some(found) => found,
            Option::None => 0,
        };
        yield word;
        index = wrapping_add(index, 1);
    }
}

gen fn pair(sink wire: ChunkSeq[u64]) -> u64 {
    let first: u64 = match wire.try_get(0) {
        Option::Some(found) => found,
        Option::None => 0,
    };
    yield first;
    let second: u64 = match wire.try_get(1) {
        Option::Some(found) => found,
        Option::None => 0,
    };
    yield second;
}

fn sum_words(sink wire: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for word in wire {
        total = wrapping_add(total, word);
    }
    total
}

// The last segment may consume the captured sequence: nothing resumes after it.
gen fn then_total(sink wire: ChunkSeq[u64]) -> u64 {
    yield wire.len();
    let total: u64 = sum_words(sink wire);
    yield total;
}

gen fn lengths(count: u64) -> u64 {
    let mut seen: ChunkSeq[u64] = ChunkSeq::new[u64]();
    let mut index: u64 = 0;
    while index < count {
        seen.push(wrapping_mul(index, 3));
        yield seen.len();
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut wire = ChunkSeq::new[u64]();
    wire.push(20);
    wire.push(22);
    wire.push(100);
    let mut total: u64 = 0;
    let mut cursor = words(sink wire);
    for word in inout cursor {
        total = wrapping_add(total, word);
    }
    if total != 142 { return 0; }
    let mut two = ChunkSeq::new[u64]();
    two.push(5);
    two.push(7);
    let mut both = pair(sink two);
    let mut pair_total: u64 = 0;
    for word in inout both {
        pair_total = wrapping_add(pair_total, word);
    }
    if pair_total != 12 { return 0; }
    let mut tail = ChunkSeq::new[u64]();
    tail.push(30);
    tail.push(12);
    let mut consumed = then_total(sink tail);
    let mut consumed_total: u64 = 0;
    for value in inout consumed {
        consumed_total = wrapping_add(consumed_total, value);
    }
    if consumed_total != 44 { return 0; }
    let mut counted: u64 = 0;
    let mut sizes = lengths(4);
    for size in inout sizes {
        counted = wrapping_add(counted, size);
    }
    if counted != 10 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-sequences", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 generator"),
            PROBE_OK
        );
        let borrowed = "gen fn words(in wire: ChunkSeq[u64]) -> u64 { yield wire.len(); }
            pub fn main() -> u64 { 0 }";
        let stem = "generator-borrowed-sequence";
        // Nothing consumes it, so push style drops it: no frame is needed.
        build(stem, &manifest(stem, &[], &[]), borrowed)
            .expect("drop a borrowed generator that nothing consumes");
        let consumed = "gen fn words(in wire: ChunkSeq[u64]) -> u64 { yield wire.len(); }
            pub fn main() -> u64 { let wire = ChunkSeq::new[u64](); let mut seen = words(wire); 0 }";
        let stem = "generator-borrowed-sequence-unconsumed";
        let error = build(stem, &manifest(stem, &[], &[]), consumed)
            .expect_err("a borrowed generator used outside a `for` loop has no frame");
        assert!(!error.is_empty(), "{error}");
    });
}

#[test]
fn stage2_generators_hold_owned_strings_in_their_frames() {
    // A `String` capture and a `String` local move through the frame by
    // exchange with an empty string, like a `ChunkSeq`.
    const SOURCE: &str = r#"
gen fn lengths(sink text: String) -> u64 {
    yield text.len();
    yield wrapping_add(text.len(), 100);
}

gen fn growing(sink seed: String, count: u64) -> u64 {
    let mut buffer = String::new();
    buffer.push_str("ab");
    let mut index: u64 = 0;
    while index < count {
        buffer.push_str("cd");
        yield wrapping_add(buffer.len(), seed.len());
        index = wrapping_add(index, 1);
    }
    yield wrapping_add(1000, seed.len());
}

pub fn main() -> u64 {
    let mut owned = String::new();
    owned.push_str("abcd");
    let mut total: u64 = 0;
    let mut cursor = lengths(sink owned);
    for n in inout cursor { total = wrapping_add(total, n); }
    if total != 108 { return 0; }
    let mut seed = String::new();
    seed.push_str("xyz");
    let mut grown: u64 = 0;
    let mut stream = growing(sink seed, 3);
    for n in inout stream { grown = wrapping_add(grown, n); }
    if grown != 1030 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-owned-strings", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 string generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_types_suspending_matches_in_copy_bounded_generic_generators() {
    // The match binds a payload of the type parameter, which only the
    // checker's probe pass can type; each instantiation gets its own frame.
    const SOURCE: &str = r#"
gen fn items[T: mod copy](sink wire: ChunkSeq[T]) -> T {
    let mut index: u64 = 0;
    while index < wire.len() {
        match wire.try_get(index) {
            Option::Some(found) => { yield found; },
            Option::None => {},
        }
        index = wrapping_add(index, 1);
    }
}

gen fn first_or[T: mod copy](sink wire: ChunkSeq[T], fallback: T) -> T {
    match wire.try_get(0) {
        Option::Some(found) => { yield found; },
        Option::None => { yield fallback; },
    }
}

pub fn main() -> u64 {
    let mut wide = ChunkSeq::new[u64]();
    wide.push(4);
    wide.push(9);
    let mut narrow = ChunkSeq::new[u8]();
    narrow.push(1);
    narrow.push(2);
    narrow.push(3);
    let mut total: u64 = 0;
    let mut cursor = items[u64](sink wide);
    for word in inout cursor { total = wrapping_add(total, word); }
    let mut other = items[u8](sink narrow);
    for byte in inout other { total = wrapping_add(total, wrapping_mul(1000, widen_u64(byte))); }
    if total != 6013 { return 0; }
    let mut empty = ChunkSeq::new[u64]();
    let mut seen: u64 = 0;
    let mut fallback = first_or[u64](sink empty, 29);
    for word in inout fallback { seen = wrapping_add(seen, word); }
    if seen != 29 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-generic-probe", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the generic Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_generators_inside_branches_and_loops() {
    const SOURCE: &str = r#"
gen fn items(start: u64) {
    let mut count: u64 = 0;
    let mut total: u64 = start;
    while count < 6 {
        count = wrapping_add(count, 1);
        if count == 2 { continue; }
        if count == 5 { break; }
        match count {
            3 => {
                let total: u64 = {
                    total = wrapping_add(total, 2);
                    7
                };
                if count == 3 { yield total; }
            },
            1 | 4 => { yield count; },
            _ => { yield 100; },
        }
    }
    yield total;
    return;
}

gen fn early_exit(stop: bool) -> u64 {
    if stop { return; }
    yield 100;
}

pub fn main() -> u64 {
    let mut cursor = items(28);
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    for item in early_exit(true) { total = wrapping_add(total, item); }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("structured-generator-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the structured Stage 2 generator"),
            PROBE_OK
        );
        let unsupported = "fn use_borrow(inout value: u64, unit: ()) { value = 1; }
            gen fn nested() -> u64 { let mut n: u64 = 0; use_borrow(inout n, yield 1); }
            pub fn main() -> u64 { 0 }";
        let stem = "unplanned-generator-suspension";
        let error = build(stem, &manifest(stem, &[], &[]), unsupported)
            .expect_err("reject suspension with an outstanding inout argument");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_lowers_generators_with_types_from_the_checker() {
    // No local is annotated and the item type is omitted: both come from the
    // probe pass of type-aware generator lowering (issue #5442).
    const SOURCE: &str = r#"
gen fn count(first: u64) {
    let second = wrapping_add(first, 1);
    let third = wrapping_add(second, 1);
    yield first;
    yield second;
    yield third;
}

gen fn branching(limit: u64) {
    let mut index = 0;
    let bound = wrapping_add(limit, 0);
    while index < bound {
        let doubled = wrapping_add(index, index);
        if doubled == 2 { yield doubled; }
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in count(10) { total = wrapping_add(total, item); }
    for item in branching(4) { total = wrapping_add(total, item); }
    if total == 35 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("checker-typed-generators", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the checker-typed Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_binds_pattern_names_across_generator_suspension() {
    // `value` is bound by a pattern of a match that suspends: its type comes
    // from the probe pass (issue #5442).
    const SOURCE: &str = r#"
fn maybe(index: u64) -> Option[u64] {
    if index < 3 { Option::Some(index) } else { Option::None }
}

gen fn walk(limit: u64) -> u64 {
    let mut index: u64 = 0;
    while index < limit {
        match maybe(index) {
            Option::Some(value) => {
                yield wrapping_add(value, 10);
                yield value;
            },
            Option::None => { yield 100; },
        }
        index = wrapping_add(index, 1);
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in walk(5) { total = wrapping_add(total, item); }
    if total == 236 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("pattern-bindings-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the pattern-binding Stage 2 generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_range_for_loops() {
    // A `for` over a range that yields: the loop variable's type comes from
    // the probe pass (issue #5442).
    const SOURCE: &str = r#"
gen fn skipping(limit: u64) -> u64 {
    for index in 0..limit {
        if index == 2 { continue; }
        yield wrapping_add(index, 1);
    }
}

gen fn nested(rows: u64) -> u64 {
    for row in 0..rows {
        for column in 0..row {
            yield wrapping_add(wrapping_mul(row, 10), column);
        }
    }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in skipping(5) { total = wrapping_add(total, item); }
    for item in nested(4) { total = wrapping_add(total, item); }
    if total == 12 + (10 + 20 + 21 + 30 + 31 + 32) { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("range-for-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the range-for Stage 2 generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_inclusive_range_for_loops() {
    // `lo..=hi` that yields: both bounds are visited, an empty range runs
    // nothing, and a bound at the type's maximum ends instead of wrapping.
    const SOURCE: &str = r#"
gen fn through(first: u64, last: u64) -> u64 {
    for index in first..=last {
        if index == 3 { continue; }
        yield index;
    }
}

gen fn at_maximum(first: u8) -> u8 {
    for index in first..=255 { yield index; }
}

fn pick(value: u64) -> u64 { value }
fn top() -> u8 { 255 }

gen fn computed(first: u64, last: u64) -> u64 {
    let low = pick(first);
    for index in low..=pick(last) { yield index; }
}

gen fn computed_maximum(first: u8) -> u8 {
    let low = first;
    for index in low..=top() { yield index; }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in through(1, 4) { total = wrapping_add(total, item); }
    if total != 1 + 2 + 4 { return 0; }
    let mut empty: u64 = 0;
    for _ in through(5, 4) { empty = wrapping_add(empty, 1); }
    if empty != 0 { return 0; }
    let mut single: u64 = 0;
    for item in through(9, 9) { single = wrapping_add(single, item); }
    if single != 9 { return 0; }
    let mut count: u64 = 0;
    for _ in at_maximum(253) { count = wrapping_add(count, 1); }
    if count != 3 { return 0; }
    let mut computed_total: u64 = 0;
    for item in computed(2, 4) { computed_total = wrapping_add(computed_total, item); }
    if computed_total != 2 + 3 + 4 { return 0; }
    let mut computed_count: u64 = 0;
    for _ in computed_maximum(254) { computed_count = wrapping_add(computed_count, 1); }
    if computed_count == 2 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("inclusive-range-for-across-suspension", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the inclusive range-for generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_suspends_inside_try_operands() {
    // A suspension inside the operand of `?`: the operand's value waits in
    // the frame, `?` runs when the generator resumes, and an error fuses it
    // (the probe pass types the saved operand).
    const FIXTURE: &str = include_str!("../../../tests/fixtures/lean_extract/generator_try.ves");
    const PROBE_ENTRY: &str = "fn main() -> u64 {";
    const PROBE_TOTAL: u64 = 20 + 21 + 20 + 1;
    let source = FIXTURE.replace(PROBE_ENTRY, "fn total() -> u64 {")
        + &format!(
            "\npub fn main() -> u64 {{ if total() == {PROBE_TOTAL} {{ 42 }} else {{ 0 }} }}\n"
        );
    with_large_stack(move || {
        let component = build_std("try-operand-across-suspension", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the try-operand generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_runs_generators_over_labeled_rows() {
    // Labeled effect rows on a generator (`left: Read`, `flag: Fail[bool]`):
    // each handler answers the operation the frame resumes under its label.
    const FIXTURE: &str =
        include_str!("../../../tests/fixtures/lean_extract/generator_labeled_row.ves");
    const PROBE_ENTRY: &str = "fn main() -> i64 {";
    const PROBE_TOTAL: i64 = 42;
    let source = FIXTURE.replace(PROBE_ENTRY, "fn total() -> i64 {")
        + &format!(
            "\npub fn main() -> u64 {{ if total() == {PROBE_TOTAL} {{ 42 }} else {{ 0 }} }}\n"
        );
    with_large_stack(move || {
        let component = build_std("labeled-row-generators", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the labeled-row generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_inlines_generators_with_borrowed_parameters() {
    // A generator that borrows a sequence keeps no frame: its consumer's
    // `for` loop runs the generator's body with each `yield` as the loop body
    // (issue #5442, push style).
    const SOURCE: &str = r#"
gen fn doubled(in values: ChunkSeq[u64]) -> u64 {
    let mut at: u64 = 0;
    while at < values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_mul(value, 2);
        }
        at = wrapping_add(at, 1);
    }
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(3);
    values.push(4);
    let mut total: u64 = 0;
    for item in doubled(values) { total = wrapping_add(total, item); }
    for item in doubled(values) { total = wrapping_add(total, wrapping_add(item, 1)); }
    if total == 14 + 16 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("borrowed-generator-parameters", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the push-style Stage 2 generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_borrows_push_generator_sources_through_consumers() {
    const SOURCE: &str = r#"
fn consume(sink values: ChunkSeq[u64]) -> u64 { values.len() }

gen fn producer(in values: ChunkSeq[u64]) -> u64 {
    GENERATOR_BODY
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(10);
    values.push(20);
    let mut sum: u64 = 0;
    for item in producer(values) {
        CONSUMER
        sum = wrapping_add(sum, item);
    }
    values.push(12);
    wrapping_add(sum, values.try_get(2).unwrap_or(0))
}
"#;
    with_large_stack(|| {
        for (producer, body) in [
            ("indexed", "for item in values { yield item; }"),
            (
                "stepped",
                "let mut index: u64 = 0;
                 while index < values.len() {
                     if let Option::Some(value) = values.try_get(index) { yield value; }
                     index = wrapping_add(index, 1);
                 }",
            ),
        ] {
            let stem = format!("push-source-released-{producer}");
            let source = SOURCE
                .replace("GENERATOR_BODY", body)
                .replace("CONSUMER", "let count = values.len();");
            let component = build_std(&stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("mutate after consuming the generator"),
                PROBE_OK
            );
            for (access, consumer) in [
                ("write", "values.push(73);"),
                ("move", "consume(sink values);"),
            ] {
                let stem = format!("push-source-{producer}-{access}");
                let invalid = SOURCE
                    .replace("GENERATOR_BODY", body)
                    .replace("CONSUMER", consumer);
                let error = build(&stem, &manifest(&stem, &[], &[]), &invalid)
                    .expect_err("reject access that overlaps the push generator's loan");
                assert!(
                    error.contains(
                        "E0301 cannot move or modify the borrowed generator source 'values'"
                    ),
                    "{error}"
                );
            }
        }
    });
}

#[test]
fn stage2_inlines_delegating_generators_over_borrowed_fields() {
    // Push style with a field place as the argument, and `yield from` between
    // two borrowed generators: both run in the consumer's loop.
    const SOURCE: &str = r#"
struct Book { words: ChunkSeq[u64], extra: ChunkSeq[u64] }

gen fn each(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield value;
        }
    }
}

gen fn both(in book: Book) -> u64 {
    yield from each(book.words);
    yield 100;
    yield from each(book.extra);
}

pub fn main() -> u64 {
    let mut words = ChunkSeq::new[u64]();
    words.push(1);
    words.push(2);
    let mut extra = ChunkSeq::new[u64]();
    extra.push(3);
    let book = Book { words: words, extra: extra };
    let mut total: u64 = 0;
    for item in both(book) { total = wrapping_add(total, item); }
    for item in each(book.extra) { total = wrapping_add(total, wrapping_mul(item, 10)); }
    if total == 106 + 30 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("borrowed-generator-delegation", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the delegating push-style generators"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_inlines_borrowed_generators_into_other_modules() {
    // The generator lives in `src/stream.ves`; its consumer is in `lib.ves`.
    const LIB: &str = r#"
use self::stream::{doubled};

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(3);
    values.push(4);
    let mut total: u64 = 0;
    for item in doubled(values) { total = wrapping_add(total, item); }
    if total == 14 { 42 } else { 0 }
}
"#;
    const STREAM: &str = r#"
pub gen fn doubled(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_mul(value, 2);
        }
    }
}
"#;
    with_large_stack(|| {
        let stem = "borrowed-generator-modules";
        let dir = fresh(stem);
        write_probe(&dir.join("wrap"), &manifest(stem, &[], &[]), LIB);
        std::fs::write(dir.join("wrap/src/stream.ves"), STREAM).unwrap();
        let component = build_dir(&dir).unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        let _ = std::fs::remove_dir_all(&dir);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the cross-module push-style generator"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_preserves_copy_match_bindings_across_generator_resumes() {
    const SOURCE: &str = r#"
fn packet(value: u64) -> Option[(u64, u64)] { Option::Some((value, 4)) }
fn outcome(fail: bool) -> Result[u64, u64] {
    if fail { Result::Err(1) } else { Result::Ok(2) }
}

gen fn child() -> u64 { yield 1; yield 2; }

gen fn readings(value: u64) -> u64 {
    match packet(2) {
        Option::Some((value, other)) => { yield value; yield other; },
        Option::None => { return; },
    }
    yield value;
    let mut cursor = child();
    for item in inout cursor { yield item; }
    match outcome(true) {
        Result::Ok(value) => { yield value; },
        Result::Err(value) => { yield value; },
    }
}

pub fn main() -> u64 {
    let mut cursor = readings(32);
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(32) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    42
}
"#;
    const OWNED_PATTERN: &str = r#"
fn packet() -> Option[ChunkSeq[u64]] { Option::Some(ChunkSeq::new[u64]()) }
gen fn readings() -> u64 {
    match packet() {
        Option::Some(words) => { yield words.len(); yield words.len(); },
        Option::None => { return; },
    }
}
pub fn main() -> u64 { 0 }
"#;
    with_large_stack(|| {
        let component = build_std("generator-bound-match-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume Stage 2 match arms and stream loop"),
            PROBE_OK
        );
        let stem = "generator-owned-match-binding";
        let error = build(stem, &manifest(stem, &[], &[]), OWNED_PATTERN)
            .expect_err("reject an owned pattern binding across suspension");
        assert!(
            error.contains("requires supported affine suspension points"),
            "{error}"
        );
    });
}

#[test]
fn stage2_resumes_generator_ranges_at_the_latch() {
    const SOURCE: &str = r#"
fn bound(inout calls: u64, digit: u64, value: u64) -> u64 {
    calls = wrapping_add(wrapping_mul(calls, 10), digit);
    value
}

gen fn readings(max: u64) -> u64 {
    let mut calls: u64 = 0;
    for index in { yield 10; bound(inout calls, 1, 1) }..bound(inout calls, 2, 5) {
        if index == 2 { continue; }
        if index == 4 { break; }
        yield index;
    }
    yield calls;
    for index in max..=max { yield index; continue; }
    for _ in max..max { yield 100; }
}

gen fn signed(first: i8, last: i8) -> i8 {
    for index in first..=last { yield index; }
}

pub fn main() -> u64 {
    let max: u64 = 18446744073709551615;
    let mut cursor = readings(max);
    if let Option::Some(10) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(12) = cursor.next() {} else { return 0; }
    if let Option::Some(value) = cursor.next() {
        if value != max { return 0; }
    } else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    let mut negative = signed(-2, 0);
    if let Option::Some(-2) = negative.next() {} else { return 0; }
    if let Option::Some(-1) = negative.next() {} else { return 0; }
    if let Option::Some(0) = negative.next() {} else { return 0; }
    if let Option::Some(_) = negative.next() { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-range-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume Stage 2 generator range loops"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_generator_loops_over_named_sequences() {
    const SOURCE: &str = r#"
affine struct Bucket[T: mod copy] { items: ChunkSeq[T] }
affine struct Store { bucket: Bucket[u64], seen: u64 }
copy struct Row { samples: [u64; 2] }
gen fn fixed() -> u64 {
    let row: Row = Row { samples: [19, 23] };
    for sample in row.samples { yield sample; }
}
fn count(in source: ChunkSeq[u64]) -> u64 { source.len() }

gen fn captured(sink store: Store) -> u64 {
    for item in store.bucket.items { yield item; }
}

gen fn projected() -> u64 {
    let mut items = ChunkSeq::new[u64]();
    items.push(19);
    items.push(21);
    let mut store: Store = Store { bucket: Bucket { items }, seen: 0 };
    for item in store.bucket.items {
        yield item;
        store.seen = wrapping_add(store.seen, 1);
    }
    yield store.seen;
}

gen fn readings(sink source: ChunkSeq[u64]) -> u64 {
    for item in source {
        if item == 2 { continue; }
        if item == 4 { break; }
        yield wrapping_add(item, count(in source));
    }
    yield count(in source);
    for source in source { yield source; }
}

gen fn growing() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(20);
    for item in source { yield item; }
    source.push(22);
    yield source.try_get(1).unwrap_or(0);
}

pub fn main() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(1); source.push(2); source.push(3); source.push(4);
    let mut cursor = readings(sink source);
    if let Option::Some(5) = cursor.next() {} else { return 0; }
    if let Option::Some(7) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(2) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(4) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    let mut total: u64 = 0;
    for item in growing() { total = wrapping_add(total, item); }
    if total != 42 { return 0; }
    let mut projected_sum: u64 = 0;
    for item in projected() { projected_sum = wrapping_add(projected_sum, item); }
    if projected_sum != 42 { return 0; }
    let mut array_sum: u64 = 0;
    for item in fixed() { array_sum = wrapping_add(array_sum, item); }
    if array_sum != 42 { return 0; }
    let mut items = ChunkSeq::new[u64]();
    items.push(42);
    let store = Store { bucket: Bucket { items }, seen: 0 };
    let mut cursor2 = captured(sink store);
    cursor2.next().unwrap_or(0)
}
"#;
    const INVALID: &str = r#"
fn mutate(inout source: ChunkSeq[u64]) -> () { source.push(73); }
fn consume(sink source: ChunkSeq[u64]) -> u64 { source.len() }

gen fn invalid() -> u64 {
    let mut source = ChunkSeq::new[u64]();
    source.push(1);
    for item in source {
        MUTATION
        yield item;
    }
}
pub fn main() -> u64 { 0 }
"#;
    with_large_stack(|| {
        let component = build_std("generator-named-sequence-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume loops over named Stage 2 sequences"),
            PROBE_OK
        );
        let stem = "generator-sequence-projected-write";
        let overlapping = SOURCE.replace(
            "store.seen = wrapping_add(store.seen, 1);",
            "store.bucket.items.push(1);",
        );
        let error = build(stem, &manifest(stem, &[], &[]), &overlapping)
            .expect_err("reject writes overlapping the projected sequence");
        assert!(
            error.contains("E0301")
                && error.contains("cannot move or modify the iterated sequence 'store'"),
            "{error}"
        );
        for (stem, operation) in [
            ("generator-sequence-push", "source.push(73);"),
            ("generator-sequence-write", "source = ChunkSeq::new[u64]();"),
            ("generator-sequence-loan", "mutate(inout source);"),
            ("generator-sequence-move", "consume(sink source);"),
            (
                "generator-sequence-view",
                "let view = source.as_slice_mut();",
            ),
        ] {
            let source = INVALID.replace("MUTATION", operation);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject access overlapping the iterated sequence's loan");
            assert!(
                error.contains("E0301")
                    && error.contains("cannot move or modify the iterated sequence 'source'"),
                "{error}"
            );
        }
    });
}

#[test]
fn stage2_resumes_generator_loops_over_fresh_owned_sources() {
    const SOURCE: &str = r#"
fn batch(empty: bool) -> ChunkSeq[u64] {
    let mut values = ChunkSeq::new[u64]();
    if !empty { values.push(1); values.push(2); values.push(3); values.push(4); }
    values
}

gen fn child(start: u64) -> u64 { yield start; yield wrapping_add(start, 1); }

gen fn readings() -> u64 {
    for item in batch(true) { yield item; }
    for item in batch(false) {
        if item == 2 { continue; }
        if item == 4 { break; }
        yield item;
    }
    for item in child(20) { yield item; }
    yield 42;
}

pub fn main() -> u64 {
    let mut cursor = readings();
    if let Option::Some(1) = cursor.next() {} else { return 0; }
    if let Option::Some(3) = cursor.next() {} else { return 0; }
    if let Option::Some(20) = cursor.next() {} else { return 0; }
    if let Option::Some(21) = cursor.next() {} else { return 0; }
    if let Option::Some(42) = cursor.next() {} else { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("generator-fresh-iteration-resumption", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("resume loops over fresh Stage 2 sources"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_push_style_consumers_may_continue_and_return() {
    // The consumer's body skips an item with `continue`, jumps inside an inner
    // loop, and leaves its function with `return`.
    const SOURCE: &str = r#"
gen fn items(in values: ChunkSeq[u64]) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield value;
        }
    }
}

fn skipping(in values: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for item in items(values) {
        if item == 2 { continue; }
        let mut spin: u64 = 0;
        loop {
            spin = wrapping_add(spin, 1);
            if spin == 3 { break; }
            continue;
        }
        total = wrapping_add(total, wrapping_add(item, spin));
    }
    total
}

fn first_big(in values: ChunkSeq[u64]) -> u64 {
    for item in items(values) {
        if item > 4 { return item; }
    }
    0
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(1);
    values.push(2);
    values.push(5);
    values.push(9);
    if skipping(values) != (1 + 3) + (5 + 3) + (9 + 3) { return 0; }
    if first_big(values) != 5 { return 0; }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("push-style-jumps", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the push-style consumers"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_push_style_consumers_may_break() {
    // The consumer's own `break` ends the whole expansion: out of the
    // generator's nested loops and its `yield from` delegate, without running
    // any statement after the yield that met it.
    const SOURCE: &str = r#"
gen fn row(in values: ChunkSeq[u64], base: u64) -> u64 {
    for at in 0..values.len() {
        if let Option::Some(value) = values.try_get(at) {
            yield wrapping_add(base, value);
        }
    }
}

gen fn grid(in values: ChunkSeq[u64]) -> u64 {
    for outer in 0..3 {
        let base = wrapping_mul(outer, 100);
        yield from row(values, base);
        yield 7;
    }
    yield 999;
}

fn until(in values: ChunkSeq[u64], limit: u64, inout count: u64) -> u64 {
    let mut last: u64 = 0;
    for item in grid(values) {
        count = wrapping_add(count, 1);
        if item >= limit { break; }
        last = item;
    }
    last
}

fn inner_break(in values: ChunkSeq[u64]) -> u64 {
    let mut total: u64 = 0;
    for item in grid(values) {
        let mut spin: u64 = 0;
        loop {
            spin = wrapping_add(spin, 1);
            if spin == 2 { break; }
        }
        total = wrapping_add(total, wrapping_add(item, spin));
        if item == 102 { break; }
    }
    total
}

pub fn main() -> u64 {
    let mut values = ChunkSeq::new[u64]();
    values.push(1);
    values.push(2);
    let mut count: u64 = 0;
    // 1 2 7 101 102 7 ...: stops at 101, having seen 1 2 7 101.
    let got = until(values, 100, inout count);
    if got != 7 { return 1; }
    if count != 4 { return 2; }
    // Never reached: the limit is past every item but the last.
    let mut all: u64 = 0;
    if until(values, 998, inout all) != 7 { return 3; }
    if all != 3 * 3 + 1 { return 4; }
    // 1 2 7 101 102: the inner loop's break is unchanged.
    if inner_break(values) != (1 + 2) + (2 + 2) + (7 + 2) + (101 + 2) + (102 + 2) + (0 + 0) {
        return 5;
    }
    42
}
"#;
    with_large_stack(|| {
        let component = build_std("push-style-break", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the breaking push-style consumers"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_first_class_handler_corpus() {
    // The same sources are compared to the Rust evaluator in native_handlers.
    // Wrap only the result so run() can use the gate's nullary u64 interface.
    with_large_stack(|| {
        let dir = repo().join("tests/fixtures/native_handlers");
        for (name, expected) in [
            ("abort_through_handlers", -1),
            ("borrowed_after_resume", 42),
            ("borrowed_fields", 42),
            ("deep_recursion", 4001),
            ("effect_instances", 114),
            ("forward_resume", 42),
            ("forwarded_abandon", 7),
            ("inout_record", 42),
            ("nested_forwarding", 6062),
            ("option_resume", 42),
            ("resume_then_compute", 42),
            ("returned_closures", 42),
            ("runtime_closures", 6004),
            ("shared_function", 42),
            ("shared_locals", 40403),
            ("stateful_counter", 3),
            ("tuple_continuation", 42),
            ("unresumed", 136),
            ("widened_function_value", 43),
            ("wide_operation", 42),
            ("write_after_resume", 42),
        ] {
            let src = std::fs::read_to_string(dir.join(format!("{name}.ves")))
                .unwrap()
                .replacen("fn main()", "fn program()", 1);
            let source = format!(
                "{src}\npub fn main() -> u64 {{ if program() == {expected} {{ 42 }} else {{ 0 }} }}"
            );
            let stem = name.replace('_', "-");
            let component = build_std(&stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{name}"
            );
        }
        let src = std::fs::read_to_string(dir.join("generic_record.ves"))
            .unwrap()
            .replacen("fn main()", "fn program()", 1);
        let source = format!(
            "{src}\npub fn main() -> u64 {{ let (n, b) = program(); if b && n == 42 {{ 42 }} else {{ 0 }} }}"
        );
        let component = build_std("generic-record", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let forwarded = std::fs::read_to_string(dir.join("forward_resume.ves"))
            .unwrap()
            .replacen("fn main()", "fn program()", 1)
            .replace("-> T) -> T", "-> T, sink n: i64) -> T")
            .replace("k(20)", "k(n)")
            .replace("resume(sink k)", "resume(sink k, 20)");
        let source = format!(
            "{forwarded}\npub fn main() -> u64 {{ if program() == 42 {{ 42 }} else {{ 0 }} }}"
        );
        let component = build_std("forward-argument", &[], &source);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let repeated = source.replace(
            "wrapping_mul(resume(sink k, 20), 2)",
            "wrapping_add(resume(sink k, 20), resume(sink k, 20))",
        );
        let stem = "forward-twice";
        let error = build(stem, &manifest(stem, &[], &[]), &repeated)
            .expect_err("a helper cannot consume the same continuation twice");
        assert!(error.contains("E0303"), "{error}");
    });
}

#[test]
fn stage2_source_contracts() {
    const LABELED: &str = r#"
linear effect Ask { fn ask() -> u64; }
fn get() -> u64 eff [outer: Ask @ == 1, inner: Ask @ == 1] { outer.ask() +% inner.ask() }
pub fn main() -> u64 eff [Fuel @ <= 5] {
    handle outer: Ask in {
        handle inner: Ask in { get() } with {
            return n => n, ask(k) => k(1 +% 1),
        }
    } with { return n => n, ask(k) => k(39 +% 1), }
}
"#;
    const TICKS: &str = r#"
fn run[k: clock](initial: u64) -> u64 {
    let held: Later[k, u64] = delay[k](initial);
    let value = force_tick[k](held);
    guarded_fix[k](value, 2, |prior: Later[k, u64]| force_tick[k](prior) +% 1)
}
pub fn main() -> u64 { run[u64](40) }
"#;
    const SYMBOLIC: &str = r#"
fn repeat[T](in item: T, n: u32) -> u64 eff [Fuel @ <= n] {
    let mut total: u64 = 0;
    for i in 0..n { total = total +% 1; }
    total
}
fn pair(x: u32, y: u32) -> u64 eff [Fuel @ <= x + y + 1] {
    repeat(1, y) +% repeat(2, x)
}
pub fn main() -> u64 eff [Fuel @ <= 43] { pair(20, 22) }
"#;
    const COUNTDOWN: &str = r#"
fn count(n: u32) -> u64 eff [Fuel @ <= 3 * n + 1, Stack @ <= n + 1] {
    if n == 0 { 0 } else { count(n -% 1) +% 1 }
}
pub fn main() -> u64 eff [Fuel @ <= 127, Stack @ <= 44] { count(42) }
"#;
    const HANDLED: &str = r#"
effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 eff [Fuel @ <= 6] {
    handle Count in { twice() } with {
        return n => n +% 0,
        tick(k) => k(20 +% 1),
    }
}
"#;
    const GRADED: &str = r#"
effect Count { fn tick() -> u64; }
fn twice() -> u64 eff [Count @ <= 2] { Count::tick() +% Count::tick() }
pub fn main() -> u64 { handle Count in { twice() } with { return n => n, tick(k) => k(21), } }
"#;
    const CLOCK: &str = r#"
fn delayed[k: clock](value: Later[k, u64]) -> Later[k, u64] { value }
pub fn main() -> u64 { 42 }
"#;
    const MASKED: &str = r#"
fn same(x: u8, y: u8) -> bool { (x & 63) == (y & 63) }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr & 63 }
    @respects pub fn advance(inout self) { self.repr = self.repr +% 1; }
}
pub fn main() -> u64 {
    let mut key = Key::make(105);
    key.advance();
    widen_u64(key.read())
}
"#;
    const TWO_REGIONS: &str = r#"
fn two[r: Region, s: Region](x: u64) -> u64 eff [r: Region @ <= 1, s: Region @ <= 1] {
    let first = r.box(x);
    let second = s.box(x);
    r.get(first) +% s.get(second)
}
pub fn main() -> u64 eff [Region @ <= 2] {
    region r(32) {
        region s(32) { two[r: Region, s: Region](21u64) }
    }
}
"#;
    const QUOTIENT: &str = r#"
fn same(x: u8, y: u8) -> bool { x == y }
copy quotient Key = repr u8 modulo same {
    @respects pub fn make(value: u8) -> Key { Key { repr: value } }
    @respects pub fn read(in self) -> u8 { self.repr }
}
pub fn main() -> u64 { let key = Key::make(42); widen_u64(key.read()) }
"#;
    with_large_stack(|| {
        let peak = HANDLED.replace("Fuel", "Stack");
        let exact = HANDLED
            .replace("effect Count", "linear effect Count")
            .replace("<=", "==");
        for (stem, program, bad, diagnostic) in [
            (
                "labeled-grades",
                LABELED,
                LABELED.replace("inner.ask()", "outer.ask()"),
                "E1594",
            ),
            (
                "handler-stack",
                peak.as_str(),
                peak.replace("<= 6", "<= 5"),
                "E1594",
            ),
            (
                "handler-exact",
                exact.as_str(),
                exact.replace("linear ", ""),
                "E1594",
            ),
            (
                "symbolic-calls",
                SYMBOLIC,
                SYMBOLIC.replace("x + y + 1", "x + 1"),
                "E1594",
            ),
            (
                "recursion-depth",
                COUNTDOWN,
                COUNTDOWN.replace("Stack @ <= 44", "Stack @ <= 43"),
                "E1594",
            ),
            (
                "handler-budget",
                HANDLED,
                HANDLED.replace("<= 6", "<= 5"),
                "E1594",
            ),
            (
                "graded-operation",
                GRADED,
                GRADED.replace("<= 2", "<= 1"),
                "E1594",
            ),
            (
                "clock-feedback",
                TICKS,
                TICKS.replace("force_tick[k](prior)", "run[u64](0)"),
                "E1598",
            ),
            (
                "clock-bound",
                CLOCK,
                CLOCK.replacen("Later[k", "Later[j", 1),
                "E1598",
            ),
            (
                "quotient-observer",
                MASKED,
                MASKED.replace("self.repr & 63", "self.repr & 127"),
                "E1598",
            ),
            (
                "quotient",
                QUOTIENT,
                QUOTIENT.replace("@respects ", ""),
                "E1598",
            ),
            (
                "region-grade",
                r#"
fn put[r: Region](value: u64) -> RegionBox[r, u64] eff [r: Region @ <= 1] { r.box(value) }
pub fn main() -> u64 eff [Region @ <= 2] {
    region r(32) {
        let first = put[r: Region](20u64);
        let tail = r.ref(22u64);
        r.get(first) +% r.get(tail)
    }
}
"#,
                r#"
fn put[r: Region](value: u64) -> RegionBox[r, u64] eff [r: Region @ <= 1] { r.box(value) }
pub fn main() -> u64 eff [Region @ <= 1] {
    region r(32) {
        let first = put[r: Region](20u64);
        let tail = r.ref(22u64);
        r.get(first) +% r.get(tail)
    }
}
"#
                .to_owned(),
                "E1594",
            ),
            (
                "const-time-and-exact-countdown",
                r#"
fn blend(flag: bool, a: u64, b: u64) -> u64 eff [ConstTime @ == 1] {
    if flag { a +% 1 } else { b +% 1 }
}
fn steps(n: u32) -> u64 eff [Fuel @ == 3 * n + 1] {
    if n == 0 { 0 } else { steps(n -% 1) +% 1 }
}
pub fn main() -> u64 { blend(true, 20, 0) +% steps(21) }
"#,
                r#"
fn blend(flag: bool, a: u64, b: u64) -> u64 eff [ConstTime @ == 1] {
    if flag { a +% 1 } else { b }
}
pub fn main() -> u64 { blend(true, 41, 42) }
"#
                .to_owned(),
                "E1594",
            ),
            (
                // Fresh ghost forcing is checked by the contract tests in
                // @vesper/ast: the Wasm backend cannot yet compile a `let ghost`
                // or a clock-generic call from another clock-generic function.
                "affine-clock",
                r#"
affine struct Ticket { value: u64 }
fn advance(sink t: Ticket) -> Ticket { Ticket { value: t.value +% 1 } }
fn run[k: clock](initial: u64) -> u64 {
    let fixed = guarded_fix[k](
        Ticket { value: initial },
        2,
        |sink prior: Later[k, Ticket]| advance(force_tick[k](sink prior)),
    );
    fixed.value
}
pub fn main() -> u64 { run[u64](40) }
"#,
                r#"
linear struct Token { value: u64 }
fn run[k: clock]() -> u64 {
    let fixed = guarded_fix[k](
        Token { value: 42 },
        1,
        |sink prior: Later[k, Token]| force_tick[k](sink prior),
    );
    let Token { value } = fixed;
    value
}
pub fn main() -> u64 { run[u64]() }
"#
                .to_owned(),
                "E1598",
            ),
            (
                "struct-quotient-projection",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn with_capacity(cap: u64) -> ListView {
        ListView { repr: ListRepr { length: 40, capacity: cap } }
    }
    @respects pub fn len(in self) -> u64 {
        let current = self.repr.length;
        current
    }
    @respects pub fn push_one(inout self) { self.repr.length = self.repr.length +% 1; }
    @respects pub fn reserve_double(inout self) { self.repr.capacity = self.repr.capacity *% 2; }
}
pub fn main() -> u64 {
    let mut xs = ListView::with_capacity(8);
    xs.reserve_double();
    xs.push_one();
    xs.push_one();
    xs.len()
}
"#,
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn cap(in self) -> u64 { self.repr.capacity }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
                "E1598",
            ),
            (
                "unlabeled-region-total",
                TWO_REGIONS,
                TWO_REGIONS.replace("Region @ <= 2]", "Region @ <= 1]"),
                "E1594",
            ),
        ] {
            let component = build_std(stem, &[], program);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap_or_else(|e| panic!("{stem}: {e}")),
                PROBE_OK,
                "{stem}"
            );
            let stem = format!("{stem}-invalid");
            let error = build(&stem, &manifest(&stem, &[], &[]), &bad)
                .expect_err("reject invalid source contract before code generation");
            assert!(error.contains(diagnostic), "{error}");
        }
        // Checking contracts on the proof copy must leave valid clock
        // declarations and grades available to runtime elaboration.
        for (stem, valid) in [
            (
                "clock-and-ghost",
                "fn test[k: clock](value: Later[k,u64]) -> u64 { let ghost x: u64 = 42; 42 } pub fn main() -> u64 {42}",
            ),
            (
                "grade-and-ghost",
                "pub fn main() -> u64 eff [Fuel @ <= 1] { let ghost x: u64 = 42; 42 }",
            ),
        ] {
            let component = build_std(stem, &[], valid);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
        let stem = "exact-countdown-skipped-call";
        let bad = r#"
fn count(n: u32, flag: bool) -> u64 eff [Fuel @ == 2 * n + 1] {
    if n == 0 { 0 } else { if flag { count(n -% 1, flag) } else { 0u64 +% 0 } }
}
pub fn main() -> u64 { count(3, false) }
"#;
        let error = build(stem, &manifest(stem, &[], &[]), bad)
            .expect_err("exact grades must hold on every execution path");
        assert!(error.contains("E1594"), "{error}");
        for (stem, bad) in [
            ("clock-in-callback", "fn bad[k: clock](f: copy fn(Later[j, u64]) -> u64) {} pub fn main() -> u64 {42}".to_owned()),
            ("clock-in-local", "fn bad[k: clock](x: Later[k, u64]) { let y: Later[j, u64] = x; } pub fn main() -> u64 {42}".to_owned()),
            ("clock-in-closure", "fn bad[k: clock]() { let f = |x: Later[j, u64]| x; } pub fn main() -> u64 {42}".to_owned()),
            ("force-wrong-clock", "fn err[k: clock, j: clock](v: Later[k, u64]) -> u64 { force_tick[j](v) }\npub fn main() -> u64 { 42 }".to_owned()),
            ("force-ghost", "fn test[k: clock](value: Later[k,u64]) -> u64 { let ghost x: u64 = force_tick[k](value); 42 } pub fn main() -> u64 {42}".to_owned()),
            ("guarded-fix-ghost", "fn test[k: clock]() -> u64 { let @0 x: u64 = guarded_fix[k](42, 0, |prior: Later[k, u64]| force_tick[k](prior)); 42 } pub fn main() -> u64 {42}".to_owned()),
            ("effectful-step", format!("effect Ask {{ fn ask() -> u64; }}\n{}", TICKS.replace("force_tick[k](prior)", "Ask::ask()"))),
            ("quotient-leak", QUOTIENT.replace("key.read()", "key.repr")),
            (
                "unused-leak",
                format!("{QUOTIENT}\nfn leak(in key: Key) -> u8 {{ key.repr }}"),
            ),
            (
                "quotient-update",
                MASKED.replace("self.repr +% 1", "self.repr >> 1"),
            ),
            (
                "quotient-hidden-trap",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn probe(in self) -> u64 eff [Fail[RuntimeError]] {
        let ignored = 1u64 / self.repr.capacity;
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-hidden-branch-write",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn reset(inout self) -> u64 {
        let ignored = if self.repr.capacity == 0u64 {
            self.repr.length = 0u64;
            0u64
        } else {
            self.repr.length = 1u64;
            0u64
        };
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-widen-helper",
                r#"
copy struct ListRepr { length: u64, capacity: u64 }
fn same_len(in a: ListRepr, in b: ListRepr) -> bool { a.length == b.length }
fn widen_probe(x: u64) -> u64 eff [Emit[u64]] { Emit::emit(x); 0u64 }
copy quotient ListView = repr ListRepr modulo same_len {
    @respects pub fn probe(in self) -> u64 eff [Emit[u64]] {
        let ignored = widen_probe(self.repr.capacity);
        0u64
    }
}
pub fn main() -> u64 { 42 }
"#
                .to_owned(),
            ),
            (
                "quotient-forge",
                QUOTIENT.replace("Key::make(42)", "Key { repr: 42 }"),
            ),
            (
                "clock-coercion",
                CLOCK
                    .replace("k: clock", "k: clock, j: clock")
                    .replace("-> Later[k", "-> Later[j"),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &bad)
                .expect_err("opaque types must retain their abstraction boundary");
            assert!(error.contains("E1598"), "{error}");
        }
    });
}

#[test]
fn stage2_resumes_owned_inline_captures_and_dynamic_stream_loops() {
    const RECORD: &str = r#"
affine struct Ticket { value: u64 }
fn captured(sink ticket: Ticket) -> u64 {
    let mut cursor = gen -> u64 { yield ticket.value; yield ticket.value; };
    let mut n: u64 = 0;
    for x in inout cursor { n = n +% x; }
    n
}
pub fn main() -> u64 { captured(Ticket { value: 21 }) }
"#;
    const SEQUENCE: &str = r#"
pub fn main() -> u64 {
    let mut data = ChunkSeq::new[u64]();
    data.push(21);
    let mut cursor = gen -> u64 {
        yield data.len();
        data.push(20);
        yield data.len() +% 39;
    };
    let mut n: u64 = 0;
    for x in inout cursor { n = n +% x; }
    n
}
"#;
    const STREAM: &str = r#"
use @vesper-std/stream::{Stream};
gen fn items(value: u64) -> u64 { yield value; yield value; }
fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(21)) }
gen fn relay(sink source: Box[dyn Stream[u64]]) -> u64 {
    for item in source { yield item; }
}
pub fn main() -> u64 {
    let mut total: u64 = 0;
    for v in relay(sink boxed()) { total = total +% v; }
    total
}
"#;
    const INLINE_STREAM: &str = r#"
use @vesper-std/stream::{Stream};
gen fn items(value: u64) -> u64 { yield value; yield value; }
fn boxed() -> Box[dyn Stream[u64]] { Box::new(items(21)) }
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let source = boxed();
    let r = gen -> u64 { for item in source { yield item; } };
    for v in r { total = total +% v; }
    total
}
"#;
    with_large_stack(|| {
        let borrowed = INLINE_STREAM
            .replace("let source = boxed()", "let mut source = boxed()")
            .replace("in source {", "in inout source {");
        for (stem, source, libraries) in [
            ("inline-owned-record", RECORD, &[][..]),
            ("inline-dyn-borrow", borrowed.as_str(), &["stream"][..]),
            ("inline-owned-sequence", SEQUENCE, &[][..]),
            ("suspending-dyn-stream", STREAM, &["stream"][..]),
            ("inline-dyn-stream", INLINE_STREAM, &["stream"][..]),
        ] {
            let component = build_std(stem, libraries, source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
        let moved = RECORD.replace("let mut n: u64 = 0;", "let mut n: u64 = ticket.value;");
        let stem = "inline-record-moved";
        let error = build(stem, &manifest(stem, &[], &[]), &moved)
            .expect_err("the inline constructor consumed the record");
        assert!(error.contains("E0303"), "{error}");
    });
}

#[test]
fn stage2_resumes_inline_generators_with_enclosing_generics() {
    with_large_stack(|| {
        let fixtures = support::repo().join("tests/fixtures/inline_generators");
        for stem in [
            "genericcopy",
            "genericaffine",
            "genericempty",
            "genericnested",
            "genericmut",
        ] {
            let source = std::fs::read_to_string(fixtures.join(format!("{stem}.ves"))).unwrap();
            let component = build_std(stem, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                PROBE_OK,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_resumes_inline_generators_with_copy_captures() {
    const SOURCE: &str = r#"
fn gen() -> u64 { 3 }
fn seed() -> u64 { 2 }
fn copied[T: mod copy](item: T) -> T { item }

fn captured(in base: u64) -> u64 {
    let mut value = base;
    let noise = 100;
    let step = seed();
    let delta = step;
    let step = false;
    let mut cursor = gen -> u64 {
        let noise: u64 = delta;
        yield base;
        value = wrapping_add(value, noise);
        yield value;
    };
    value = 99;
    let mut total: u64 = 0;
    for item in inout cursor { total = wrapping_add(total, item); }
    if value == 99 && noise == 100 && !step { total } else { 0 }
}

fn nested(base: u64) -> u64 {
    let item = base;
    let mut outer = gen -> u64 {
        let mut total: u64 = 0;
        for part in gen -> u64 { yield item; return; } {
            total = wrapping_add(total, part);
        }
        for part in gen -> u64 { yield 22; } {
            total = wrapping_add(total, part);
        }
        yield total;
    };
    if let Option::Some(total) = outer.next() { total } else { 0 }
}

fn inferred_literals() -> bool {
    let ready = true;
    let state = copied((ready, copied[u64](seed())));
    let mut flags = gen { yield state; };
    if let Option::Some((true, 2)) = flags.next() {} else { return false; }
    let mut value = 19;
    let delta = 2;
    let mut cursor = gen -> i64 {
        yield value;
        value = wrapping_add(value, delta);
        yield value;
    };
    value = -1;
    if let Option::Some(19) = cursor.next() {} else { return false; }
    if let Option::Some(21) = cursor.next() {} else { return false; }
    match cursor.next() {
        Option::None => value == -1,
        Option::Some(_) => false,
    }
}

fn inferred_float_literal() -> bool {
    let factor = 1.25f32;
    let mut cursor = gen { yield factor; };
    if let Option::Some(value) = cursor.next() { value == 1.25f32 } else { false }
}

pub fn main() -> u64 {
    let mut total = gen();
    let mut cursor = affine gen -> u64 {
        let mut count: u64 = 19;
        while count < 21 {
            yield count;
            count = wrapping_add(count, 1);
        }
    };
    for item in inout cursor { total = wrapping_add(total, item); }
    let mut flags = gen { yield true; yield false; };
    if let Option::Some(true) = flags.next() {} else { return 0; }
    if let Option::Some(false) = flags.next() {} else { return 0; }
    if let Option::Some(_) = flags.next() { return 0; }
    if let Option::Some(_) = cursor.next() { return 0; }
    for item in gen -> u64 { yield 0; } { total = wrapping_add(total, item); }
    if captured(20) == total && nested(20) == total && inferred_literals() && inferred_float_literal() {
        total
    } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("inline-generators", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 inline generators"),
            PROBE_OK
        );

        let unsupported = [
            (
                "inline-generator-exclusive-capture",
                "fn borrowed(inout value: u64) {
                    let _cursor = gen -> u64 { yield value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
            (
                "inline-generator-borrowed-noncopy-capture",
                "affine struct Ticket { value: u64 }
                fn borrow(in ticket: Ticket) {
                    let _cursor = gen -> u64 { yield ticket.value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
            (
                "inline-generator-undetermined-generic-capture",
                "fn absent[T: mod copy]() -> T { loop {} }
                fn computed() {
                    let value = absent();
                    let _cursor = gen { yield value; };
                }
                pub fn main() -> u64 { 0 }",
                "require known owned captures or copy snapshots",
            ),
        ];
        for (stem, source, diagnostic) in unsupported {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject inline generators that depend on enclosing scopes");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_drives_owned_streams_with_inherent_next() {
    const SOURCE: &str = r#"
gen fn items[T: mod copy](sink first: T, sink sentinel: T) -> T {
    yield first;
    yield first;
    yield sentinel;
}

copy struct Cursor { current: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        if self.current == 0 {
            Option::None
        } else {
            let item = self.current;
            self.current = 0;
            Option::Some(item)
        }
    }
}

copy struct Pack { value: u64 }
impl Pack {
    fn into_stream(sink self) -> Cursor { Cursor { current: self.value } }
}

pub fn main() -> u64 {
    let mut total: u64 = 0;
    for item in items(19u64, 50u64) {
        if item == 50 { break; }
        total = wrapping_add(total, item);
        continue;
    }
    let source = Cursor { current: 1 };
    for item in source { total = wrapping_add(total, item); }
    let pack = Pack { value: 2 };
    for item in pack { total = wrapping_add(total, item); }
    wrapping_add(total, source.current)
}
"#;
    with_large_stack(|| {
        let component = build_std("owned-stream-loop", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 owned streams"),
            PROBE_OK
        );
        let refutable = "gen fn items() -> u64 { yield 1; }
            pub fn main() -> u64 { for 0 in items() {} 0 }";
        let stem = "refutable-stream-binding";
        let error = build(stem, &manifest(stem, &[], &[]), refutable)
            .expect_err("reject a refutable stream binding");
        assert!(error.contains("E0210"), "{error}");
    });
}

#[test]
fn stage2_moves_a_named_affine_stream_before_stepping() {
    const CURSOR: &str = r#"
affine struct Cursor { value: u64 }
impl Cursor {
    fn next(inout self) -> Option[u64] {
        if self.value == 0 {
            Option::None
        } else {
            let value = self.value;
            self.value = 0;
            Option::Some(value)
        }
    }
}
"#;
    const OWNED: &str = r#"
pub fn main() -> u64 {
    let mut total: u64 = 0;
    let mut source = Cursor { value: 20 };
    for item in source {
        total = item;
        break;
    }
    source = Cursor { value: 22 };
    for item in source {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    const USED_AFTER_MOVE: &str = r#"
pub fn main() -> u64 {
    let mut source = Cursor { value: 42 };
    for _ in source { break; }
    match source.next() {
        Option::Some(value) => value,
        Option::None => 0,
    }
}
"#;
    const CONDITIONAL_MOVE: &str = r#"
fn poll(take: bool, sink source: Cursor) -> u64 {
    if take { for _ in source {} }
    for _ in source {}
    42
}
pub fn main() -> u64 { poll(true, sink Cursor { value: 42 }) }
"#;
    const BORROWED: &str = r#"
fn poll(in source: Cursor) -> u64 {
    for _ in source {}
    42
}
pub fn main() -> u64 { poll(in Cursor { value: 42 }) }
"#;
    with_large_stack(|| {
        let source = format!("{CURSOR}{OWNED}");
        let component = build_std("generator-named-affine-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("consume the named cursor"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            ("generator-source-use-after-move", USED_AFTER_MOVE, "E0303"),
            (
                "generator-conditional-source-move",
                CONDITIONAL_MOVE,
                "E0303",
            ),
            ("generator-borrowed-affine-source", BORROWED, "E0305"),
        ] {
            let source = format!("{CURSOR}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an invalid owned stream move");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_drives_owned_streams_through_static_pacts() {
    const PACTS: &str = r#"
affine struct Source { item: u64 }
affine struct Cursor { pending: Option[u64] }

impl IntoStream[u64, Cursor] for Source {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.item) } }
}

impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

model Twice: Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}
"#;
    const STATIC: &str = r#"
pub fn main() -> u64 {
    let source = Source { item: 20 };
    let direct = Cursor { pending: Option::Some(11) };
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
        continue;
    }
    with model Twice {
        for item in direct {
            total = wrapping_add(total, item);
            break;
        }
    }
    total
}
"#;
    const EFFECTFUL: &str = r#"
affine struct Source { item: u64 }
affine struct Cursor { item: u64 }

trait Convert { fn into_stream(sink self) -> Cursor eff [Emit[u64]]; }
trait Poll { fn next(inout self) -> Option[u64] eff [Emit[u64]]; }

impl Convert for Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { item: self.item }
    }
}

impl Poll for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let source = Source { item: 2 };
        for _ in source { break; }
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    const REUSED: &str = r#"
pub fn main() -> u64 {
    let source = Source { item: 42 };
    for _ in source { break; }
    for _ in source {}
    42
}
"#;
    const BORROWED: &str = r#"
fn drive(in source: Source) -> u64 {
    for _ in source {}
    42
}
pub fn main() -> u64 { drive(in Source { item: 42 }) }
"#;
    with_large_stack(|| {
        let static_pacts = format!("{PACTS}{STATIC}");
        for (stem, source) in [
            ("generator-owned-static-pacts", static_pacts.as_str()),
            ("generator-owned-effectful-pacts", EFFECTFUL),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the selected Pact methods"),
                PROBE_OK
            );
        }
        for (stem, source, diagnostic) in [
            ("generator-reused-pact-stream", REUSED, "E0303"),
            ("generator-borrowed-pact-stream", BORROWED, "E0305"),
        ] {
            let source = format!("{PACTS}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsafe Pact stream ownership");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_generic_pact_stream_receivers() {
    const STANDARD: &str = r#"
use @vesper-std/stream::{once, repeat_n};

pub fn main() -> u64 {
    let source = once[u64](20);
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
    }
    for item in repeat_n[u64](11, 2) {
        total = wrapping_add(total, item);
    }
    total
}
"#;
    const PACTS: &str = r#"
affine struct Source[T: mod affine] { item: T }
affine struct Cursor[T: mod affine] { pending: Option[T] }

impl [T: mod affine] IntoStream[T, Cursor[T]] for Source[T] {
    fn into_stream(sink self) -> Cursor[T] { Cursor { pending: Option::Some(self.item) } }
}

impl [T: mod affine] Stream[T] for Cursor[T] {
    fn next(inout self) -> Option[T] { replace(inout self.pending, sink Option::None) }
}
"#;
    const CONVERTED: &str = r#"
pub fn main() -> u64 {
    let source: Source[u64] = Source { item: 20 };
    let direct: Cursor[u64] = Cursor { pending: Option::Some(22) };
    let mut total: u64 = 0;
    for item in source {
        total = wrapping_add(total, item);
        continue;
    }
    for item in direct {
        total = wrapping_add(total, item);
        break;
    }
    total
}
"#;
    const EFFECTS: &str = r#"
affine struct Source[T: mod copy] { item: T }
affine struct Cursor[T: mod copy] { item: T }

trait Convert[T] { fn into_stream(sink self) -> Cursor[T] eff [Emit[T]]; }
trait Poll[T] { fn next(inout self) -> Option[T] eff [Emit[T]]; }

impl [T: mod copy] Convert[T] for Source[T] {
    fn into_stream(sink self) -> Cursor[T] eff [Emit[T]] {
        Emit::emit(self.item);
        Cursor { item: self.item }
    }
}

impl [T: mod copy] Poll[T] for Cursor[T] {
    fn next(inout self) -> Option[T] eff [Emit[T]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let source: Source[u64] = Source { item: 21 };
        for _ in source { break; }
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;
    const REUSED: &str = r#"
pub fn main() -> u64 {
    let source: Source[u64] = Source { item: 42 };
    for _ in source { break; }
    for _ in source {}
    42
}
"#;
    const BOUND_MISMATCH: &str = r#"
affine struct Packet { item: u64 }
affine struct Cursor[T: mod affine] { item: T }

impl [T: mod copy] Stream[T] for Cursor[T] {
    fn next(inout self) -> Option[T] { Option::Some(self.item) }
}

pub fn main() -> u64 {
    let source: Cursor[Packet] = Cursor { item: Packet { item: 42 } };
    for _ in source { break; }
    42
}
"#;
    with_large_stack(|| {
        let converted = format!("{PACTS}{CONVERTED}");
        for (stem, libs, source) in [
            (
                "generator-generic-standard-cursors",
                &["stream"][..],
                STANDARD,
            ),
            (
                "generator-generic-converter-and-cursor",
                &[][..],
                converted.as_str(),
            ),
            ("generator-generic-pact-effects", &[][..], EFFECTS),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the specialized generic cursor"),
                PROBE_OK
            );
        }
        let stem = "generator-reused-generic-cursor";
        let reused = format!("{PACTS}{REUSED}");
        let error = build(stem, &manifest(stem, &[], &[]), &reused)
            .expect_err("reject reuse of a consumed generic source");
        assert!(error.contains("E0303"), "{error}");
        let stem = "generator-generic-cursor-mode-bound";
        let _ = build(stem, &manifest(stem, &[], &[]), BOUND_MISMATCH)
            .expect_err("reject an affine type argument to a copy-bound method");
    });
}

#[test]
fn stage2_specializes_owned_loops_with_explicit_pact_evidence() {
    const TRAIT: &str = "trait Pull { fn next(inout self) -> Option[u64]; }\n";
    const DRIVER: &str = r#"
fn total[S: mod affine + Pull](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
"#;
    const CURSOR: &str = r#"
affine struct Cursor { pending: Option[u64] }
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
"#;
    const MODELS: &str = r#"
impl Pull for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
model Twice: Pull for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}
pub fn main() -> u64 {
    let left = total[Cursor](sink Cursor { pending: Option::Some(20) });
    let right = with model Twice { total[Cursor](sink Cursor { pending: Option::Some(11) }) };
    wrapping_add(left, right)
}
"#;
    const SEQUENCE_EVIDENCE: &str = r#"
impl Pull for ChunkSeq[u64] {
    fn next(inout self) -> Option[u64] {
        if self.len() == 0 { Option::None } else { self.clear(); Option::Some(42) }
    }
}
"#;
    const SEQUENCE_CALL: &str = r#"
pub fn main() -> u64 {
    let mut words = ChunkSeq::new[u64]();
    words.push(1);
    total[ChunkSeq[u64]](sink words)
}
"#;
    const CONVERSION: &str = r#"
affine struct Input { item: u64 }
affine struct Cursor { item: u64 }
trait Open { fn into_stream(sink self) -> Cursor eff [Emit[u64]]; }
trait Pull { fn next(inout self) -> Option[u64] eff [Emit[u64]]; }
impl Open for Input {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { item: self.item }
    }
}
impl Pull for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.item);
        Option::Some(self.item)
    }
}
fn drive[S: mod affine + Open](sink source: S) -> () eff [Emit[u64]] {
    for _ in source { break; }
}
pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        drive[Input](sink Input { item: 2 })
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    with_large_stack(|| {
        let models = format!("{TRAIT}{CURSOR}{DRIVER}{MODELS}");
        let sequence = format!("{TRAIT}{SEQUENCE_EVIDENCE}{DRIVER}{SEQUENCE_CALL}");
        for (stem, source) in [
            ("generator-pact-bound-models", models.as_str()),
            ("generator-pact-bound-sequence", sequence.as_str()),
            ("generator-pact-bound-conversion", CONVERSION),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the bound's selected cursor"),
                PROBE_OK
            );
        }
        for (stem, source, diagnostic) in [
            (
                "generator-pact-bound-sequence-missing",
                format!("{TRAIT}{DRIVER}{SEQUENCE_CALL}"),
                "E0200",
            ),
            (
                "generator-pact-bound-mode",
                models.replace("S: mod affine + Pull", "S: mod copy + Pull"),
                "E0200",
            ),
            (
                "generator-pact-bound-reuse",
                models.replace("    total\n}", "    for _ in source {}\n    total\n}"),
                "E0303",
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsatisfied owned-loop Pact contract");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_loops_with_exact_stream_arguments() {
    const DRIVER: &str = r#"
fn total[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
"#;
    const STANDARD: &str = r#"
use @vesper-std/stream::{Stream, Once, RepeatN, once, repeat_n};
pub fn main() -> u64 {
    let left = total[Once[u64]](sink once[u64](20));
    let right = total[RepeatN[u64]](sink repeat_n[u64](11, 2));
    wrapping_add(left, right)
}
"#;
    const CURSOR: &str = r#"
affine struct Cursor { pending: Option[u64] }
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
"#;
    const I64_STREAM: &str =
        "impl Stream[i64] for Cursor { fn next(inout self) -> Option[i64] { Option::None } }\n";
    const U64_STREAM: &str = r#"
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
"#;
    const CALL: &str = r#"
pub fn main() -> u64 { total[Cursor](sink Cursor { pending: Option::Some(42) }) }
"#;
    const WRONG_EFFECT: &str = r#"
affine struct Cursor { value: u64 }
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(self.value);
        Option::Some(self.value)
    }
}
fn drive[S: mod affine + Stream[u64]](sink source: S) -> () eff [Emit[u64]] {
    for _ in source { break; }
}
pub fn main() -> u64 {
    handle Emit[u64] state sum = 0u64 in { drive[Cursor](sink Cursor { value: 42 }) } with {
        return (_, sum) => sum,
        emit(item, sum, resume) => resume((), wrapping_add(sum, item)),
    }
}
"#;
    with_large_stack(|| {
        let standard = format!("{STANDARD}{DRIVER}");
        let competing = format!("{CURSOR}{I64_STREAM}{U64_STREAM}{DRIVER}{CALL}");
        for (stem, libs, source) in [
            (
                "generator-parameterized-bound-standard",
                &["stream"][..],
                standard.as_str(),
            ),
            (
                "generator-parameterized-bound-competing",
                &[][..],
                competing.as_str(),
            ),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("poll the Stream[u64] bound"),
                PROBE_OK
            );
        }
        let wrong_argument = format!("{CURSOR}{I64_STREAM}{DRIVER}{CALL}");
        let wrong_result = wrong_argument.replace("impl Stream[i64]", "impl Stream[u64]");
        for (stem, source) in [
            (
                "generator-parameterized-bound-wrong-argument",
                wrong_argument.as_str(),
            ),
            (
                "generator-parameterized-bound-wrong-result",
                wrong_result.as_str(),
            ),
            ("generator-parameterized-bound-wrong-effect", WRONG_EFFECT),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject a mismatch with Stream[u64]");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_loops_with_symbolic_stream_arguments() {
    const FORWARDED: &str = r#"
use @vesper-std/stream::{Stream, Once, once};

fn take_first[T: mod affine, S: mod affine + Stream[T]](sink source: S) -> Option[T] {
    for item in source { return Option::Some(item); }
    Option::None
}

fn forward[T: mod affine, S: mod affine + Stream[T]](sink source: S) -> Option[T] {
    take_first[T, S](sink source)
}

pub fn main() -> u64 { forward[u64, Once[u64]](sink once[u64](42)).unwrap_or(0) }
"#;
    const CONVERSION: &str = r#"
affine struct Input { value: u64 }
affine struct Cursor { pending: Option[u64] }

impl IntoStream[u64, Cursor] for Input {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.value) } }
}
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

fn first[T: mod affine, C: mod affine + Stream[T], S: mod affine + IntoStream[T, C]](
    sink source: S
) -> Option[T] {
    for item in source { return Option::Some(item); }
    Option::None
}

pub fn main() -> u64 { first[u64, Cursor, Input](sink Input { value: 42 }).unwrap_or(0) }
"#;
    const WRONG_MODE: &str = r#"
affine struct Packet {}
affine struct Cursor {}

impl Stream[Packet] for Cursor {
    fn next(inout self) -> Option[Packet] { Option::None }
}

fn drive[T: mod copy, S: mod affine + Stream[T]](sink source: S) -> u64 {
    for _ in source {}
    42
}

pub fn main() -> u64 { drive[Packet, Cursor](sink Cursor {}) }
"#;
    with_large_stack(|| {
        for (stem, libs, source) in [
            (
                "generator-symbolic-bound-forwarded",
                &["stream"][..],
                FORWARDED,
            ),
            ("generator-symbolic-bound-conversion", &[][..], CONVERSION),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("use the specialized stream evidence"),
                PROBE_OK
            );
        }
        let wrong_item = FORWARDED.replace(
            "forward[u64, Once[u64]](sink once[u64]",
            "forward[u64, Once[i64]](sink once[i64]",
        );
        let linear_item = WRONG_MODE
            .replace("T: mod copy", "T: mod linear")
            .replace("affine struct Packet", "linear struct Packet");
        for (stem, libs, source) in [
            (
                "generator-symbolic-bound-wrong-item",
                &["stream"][..],
                wrong_item.as_str(),
            ),
            ("generator-symbolic-bound-wrong-mode", &[][..], WRONG_MODE),
            (
                "generator-symbolic-bound-linear-item",
                &[][..],
                linear_item.as_str(),
            ),
        ] {
            let error = build(stem, &manifest(stem, libs, &[]), source)
                .expect_err("reject an invalid Stream[T] specialization");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_recursive_pact_evidence() {
    const TAKE: &str = r#"
use @vesper-std/stream::{Stream, Take, RepeatN, repeat_n, take};
fn sum[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for value in source { total = wrapping_add(total, value); }
    total
}
pub fn main() -> u64 {
    let direct = take[u64, RepeatN[u64]](sink repeat_n[u64](10, 4), 2);
    let mut total: u64 = 0;
    for item in direct { total = wrapping_add(total, item); }
    let through_bound = take[u64, RepeatN[u64]](sink repeat_n[u64](11, 4), 2);
    wrapping_add(total, sum[Take[u64, RepeatN[u64]]](sink through_bound))
}
"#;
    const CHUNKS: &str = r#"
use @vesper-std/stream::{RepeatN, Take, chunks, repeat_n, take};
pub fn main() -> u64 {
    let inner = take[u64, RepeatN[u64]](sink repeat_n[u64](14, 4), 3);
    let source = chunks[u64, Take[u64, RepeatN[u64]]](sink inner, 2);
    let mut total: u64 = 0;
    for batch in source {
        for value in batch { total = wrapping_add(total, value); }
    }
    total
}
"#;
    const ADAPTER: &str = r#"
affine struct Adapter[S: mod affine] { source: S }
affine struct Cursor {}
impl [S: mod affine + Stream[u64]] Stream[u64] for Adapter[S] {
    fn next(inout self) -> Option[u64] {
        match self.source.next() {
            Option::Some(_) => Option::Some(42),
            Option::None => Option::None,
        }
    }
}
"#;
    const WRONG_ITEM: &str = r#"
impl Cursor { fn next(inout self) -> Option[u64] { Option::None } }
impl Stream[i64] for Cursor { fn next(inout self) -> Option[i64] { Option::None } }
pub fn main() -> u64 {
    let source: Adapter[Adapter[Cursor]] = Adapter { source: Adapter { source: Cursor {} } };
    for item in source { return item; }
    0
}
"#;
    const WRONG_EFFECT: &str = r#"
impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(42);
        Option::None
    }
}
pub fn main() -> u64 {
    handle Emit[u64] state sum = 0u64 in {
        let source: Adapter[Adapter[Cursor]] = Adapter { source: Adapter { source: Cursor {} } };
        for _ in source { break; }
    } with {
        return (_, sum) => sum,
        emit(item, sum, resume) => resume((), wrapping_add(sum, item)),
    }
}
"#;
    const RECURSIVE: &str = r#"
use @vesper-std/stream::{Take, RepeatN, repeat_n, take};
pub fn main() -> u64 {
    let inner = take[u64, RepeatN[u64]](sink repeat_n[u64](21, 4), 3);
    let outer = take[u64, Take[u64, RepeatN[u64]]](sink inner, 2);
    let mut total: u64 = 0;
    for value in outer { total = wrapping_add(total, value); }
    total
}
"#;
    const SCOPED_MODEL: &str = r#"
affine struct Adapter[S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

fn poll[S: mod affine + Stream[u64]](inout source: S) -> Option[u64] { source.next() }

impl Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}
model Twice: Stream[u64] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(value) => Option::Some(wrapping_mul(value, 2)),
            Option::None => Option::None,
        }
    }
}
impl [S: mod affine + Stream[u64]] Stream[u64] for Adapter[S] {
    fn next(inout self) -> Option[u64] { poll[S](inout self.source) }
}

fn nested(value: u64) -> Adapter[Adapter[Cursor]] {
    Adapter { source: Adapter { source: Cursor { pending: Option::Some(value) } } }
}
fn sum[S: mod affine + Stream[u64]](sink source: S) -> u64 {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}
fn forward[S: mod affine + Stream[u64]](sink source: S) -> u64 { sum[S](sink source) }
pub fn main() -> u64 {
    let ordinary = nested(6);
    let doubled = nested(10);
    let through_bound = nested(8);
    let mut total: u64 = 0;
    for item in ordinary { total = wrapping_add(total, item); }
    with model Twice {
        for item in doubled { total = wrapping_add(total, item); }
        total = wrapping_add(total, forward[Adapter[Adapter[Cursor]]](sink through_bound));
    }
    total
}
"#;
    const CYCLE: &str = r#"
affine struct Cursor {}
impl [S: mod affine + Stream[u64]] Stream[u64] for S {
    fn next(inout self) -> Option[u64] { Option::None }
}
pub fn main() -> u64 {
    let source = Cursor {};
    for _ in source { break; }
    42
}
"#;
    const EXCESSIVE_ADAPTER_DEPTH: usize = 65;
    const DEPTH_SETUP: &str = r#"
impl Stream[u64] for Cursor { fn next(inout self) -> Option[u64] { Option::None } }
fn wrap[S: mod affine](sink source: S) -> Adapter[S] { Adapter { source: source } }
pub fn main() -> u64 {
    let layer0 = Cursor {};
"#;
    with_large_stack(|| {
        for (stem, libs, source) in [
            ("generator-pact-bounded-take", &["stream"][..], TAKE),
            ("generator-pact-nested-chunks", &["stream"][..], CHUNKS),
            ("generator-pact-nested-take", &["stream"][..], RECURSIVE),
            ("generator-pact-nested-model", &[][..], SCOPED_MODEL),
        ] {
            let component = build_std(stem, libs, source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive the adapter's verified Pact"),
                PROBE_OK
            );
        }
        let layers: String = (0..EXCESSIVE_ADAPTER_DEPTH)
            .map(|i| format!("    let layer{} = wrap(sink layer{i});\n", i + 1))
            .collect();
        let deep = format!(
            "{ADAPTER}{DEPTH_SETUP}{layers}    for item in layer{EXCESSIVE_ADAPTER_DEPTH} \
             {{ return item; }}\n    42\n}}"
        );
        for (stem, source) in [
            (
                "generator-pact-adapter-wrong-item",
                format!("{ADAPTER}{WRONG_ITEM}"),
            ),
            (
                "generator-pact-adapter-wrong-effect",
                format!("{ADAPTER}{WRONG_EFFECT}"),
            ),
            ("generator-pact-adapter-cyclic-bound", CYCLE.to_owned()),
            ("generator-pact-adapter-depth", deep),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject unsatisfied adapter Pact evidence");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_multiple_and_effectful_bounds() {
    const STD: &str = r#"
use @vesper-std/stream::{RepeatN, Take, chain, repeat_n, take, zip};
pub fn main() -> u64 {
    let left = take[u64, RepeatN[u64]](sink repeat_n[u64](5, 3), 2);
    let right = repeat_n[u64](7, 1);
    let combined = chain[u64, Take[u64, RepeatN[u64]], RepeatN[u64]](sink left, sink right);
    let mut total: u64 = 0;
    for item in combined { total = wrapping_add(total, item); }

    let left = repeat_n[u64](5, 1);
    let right = take[u32, RepeatN[u32]](sink repeat_n[u32](20, 3), 1);
    let paired = zip[u64, u32, RepeatN[u64], Take[u32, RepeatN[u32]]](sink left, sink right);
    for (left, right) in paired { total = wrapping_add(total, wrapping_add(left, widen_u64(right))); }
    total
}
"#;
    const BAD_ITEM: &str = r#"
use @vesper-std/stream::{RepeatN, repeat_n, zip};
pub fn main() -> u64 {
    let left = repeat_n[u64](42, 1);
    let right = repeat_n[bool](false, 1);
    let paired = zip[u64, u64, RepeatN[u64], RepeatN[bool]](sink left, sink right);
    for _ in paired { break; }
    42
}
"#;
    const EFFECTFUL: &str = r#"
affine struct Relay[S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }
affine struct Plain { pending: Option[u64] }
affine struct Joined[L: mod affine, R: mod affine] { left: L, right: R }

fn poll[S: mod affine + EffStream[u64, eff [Emit[u64]]]](inout cursor: S)
    -> Option[u64] eff [Emit[u64]] {
    cursor.next()
}

impl Stream[u64] for Plain {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[LEAF_TYPE]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20LEAF_TYPE); }
        item
    }
}

impl [S: mod affine + EffStream[u64, eff [Emit[u64]]]]
    EffStream[u64, eff [Emit[u64]]] for Relay[S] {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] { poll[S](inout self.source) }
}

impl [L: mod affine + Stream[u64], R: mod affine + EffStream[u64, eff [Emit[u64]]]]
    EffStream[u64, eff [Emit[u64]]] for Joined[L, R] {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        match self.left.next() {
            Option::Some(item) => Option::Some(item),
            Option::None => self.right.next(),
        }
    }
}

fn drive[S: mod affine + EffStream[u64, eff [Emit[u64]]]](sink source: S) -> u64 DRIVE_EFFECTS {
    let mut value: u64 = 0;
    for item in source { value = wrapping_add(value, item); }
    value
}

pub fn main() -> u64 {
    let source: Joined[Plain, Relay[Cursor]] = Joined {
        left: Plain { pending: Option::Some(5) },
        right: Relay { source: Cursor { pending: Option::Some(17) } },
    };
    handle Emit[u64] state total = 0u64 in {
        drive[Joined[Plain, Relay[Cursor]]](sink source)
    } with {
        return (item, total) => wrapping_add(item, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;

    with_large_stack(|| {
        let effectful = |leaf_type, drive_effects| {
            EFFECTFUL
                .replace("LEAF_TYPE", leaf_type)
                .replace("DRIVE_EFFECTS", drive_effects)
        };
        const EMIT_ROW: &str = "eff [Emit[u64]]";
        for (stem, libs, source) in [
            ("generator-pact-chain-zip", &["stream"][..], STD.to_owned()),
            (
                "generator-pact-mixed-effects",
                &[][..],
                effectful("u64", EMIT_ROW),
            ),
        ] {
            let component = build_std(stem, libs, &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("drive both selected poll Pacts"),
                PROBE_OK
            );
        }
        for (stem, libs, source) in [
            (
                "generator-pact-zip-wrong-item",
                &["stream"][..],
                BAD_ITEM.to_owned(),
            ),
            (
                "generator-pact-effectful-wrong-row",
                &[][..],
                effectful("u32", EMIT_ROW),
            ),
            (
                "generator-pact-nested-unhandled-effect",
                &[][..],
                effectful("u64", ""),
            ),
        ] {
            let error = build(stem, &manifest(stem, libs, &[]), &source)
                .expect_err("reject mismatched bound evidence or unavailable loop effects");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_polymorphic_effect_rows() {
    const SOURCE: &str = r#"
affine struct Relay[r: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [SIGNAL_EFFECT]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20); }
        item
    }
}

impl EffStream[u64, eff []] for Cursor {
    fn next(inout self) -> Option[u64] {
        match replace(inout self.pending, sink Option::None) {
            Option::Some(item) => Option::Some(wrapping_mul(item, 2)),
            Option::None => Option::None,
        }
    }
}

fn poll[r: eff, S: mod affine + EffStream[u64, eff r]](inout cursor: S)
    -> Option[u64] eff [r] {
    cursor.next()
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff r] for Relay[eff r, S] {
    fn next(inout self) -> Option[u64] eff [r] { poll[eff r, S](inout self.source) }
}

fn drive[r: eff, S: mod affine + EffStream[u64, eff r]](sink source: S) -> u64 DRIVE_EFFECTS {
    let mut total: u64 = 0;
    for item in source { total = wrapping_add(total, item); }
    total
}

pub fn main() -> u64 {
    let quiet: Relay[eff [], Cursor] = Relay { source: Cursor { pending: Option::Some(5) } };
    let signal: Relay[eff [Emit[u64]], Relay[eff [Emit[u64]], Cursor]] =
        Relay { source: Relay { source: Cursor { pending: Option::Some(12) } } };
    let quiet_total = drive[eff [], Relay[eff [], Cursor]](sink quiet);
    let signal_total = handle Emit[u64] state total = 0u64 in {
        drive[eff [Emit[u64]], Relay[eff [Emit[u64]], Relay[eff [Emit[u64]], Cursor]]](sink signal)
    } with {
        return (item, total) => wrapping_add(item, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    };
    wrapping_add(quiet_total, signal_total)
}
"#;
    const SIGNAL: &str = "Emit[u64]";
    const DRIVE_ROW: &str = "eff [r]";
    const BUDGET: &str = r#"
effect Marker[T] { fn mark(value: T) -> (); }
affine struct Cursor {}
impl Stream[u64] for Cursor { fn next(inout self) -> Option[u64] { Option::None } }
fn drive[r: eff, S: mod affine + Stream[u64]](sink source: S) -> u64 {
    for item in source { return item; }
    42
}
pub fn main() -> u64 {
    drive[eff [Marker[(TUPLE_ITEMS)]], Cursor](sink Cursor {})
}
"#;
    const OVERSIZED_EFFECT_TUPLE: usize = 256;

    with_large_stack(|| {
        let with_rows = |signal, drive| {
            SOURCE
                .replace("SIGNAL_EFFECT", signal)
                .replace("DRIVE_EFFECTS", drive)
        };
        let component = build_std(
            "generator-pact-polymorphic-row",
            &[],
            &with_rows(SIGNAL, DRIVE_ROW),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("dispatch both specialized rows"),
            PROBE_OK
        );
        for (stem, source) in [
            (
                "generator-pact-polymorphic-row-missing",
                with_rows("Emit[u32]", DRIVE_ROW),
            ),
            (
                "generator-pact-polymorphic-row-unhandled",
                with_rows(SIGNAL, ""),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject a missing or unhandled effect row");
            assert!(error.contains("E0200"), "{error}");
        }
        let stem = "generator-pact-polymorphic-row-budget";
        let items = ["u64"; OVERSIZED_EFFECT_TUPLE].join(", ");
        let error = build(
            stem,
            &manifest(stem, &[], &[]),
            &BUDGET.replace("TUPLE_ITEMS", &items),
        )
        .expect_err("count the effect argument toward the specialization size");
        assert!(error.contains("E0615"), "{error}");
    });
}

#[test]
fn stage2_specializes_owned_adapters_with_effect_row_remainders() {
    const SOURCE: &str = r#"
effect Audit[T] { fn track(value: T) -> (); }
effect Pulse { fn tick() -> (); }
affine struct Relay[row: eff, check: eff, T: mod copy, S: mod affine] { source: S }
affine struct Pulsed[row: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(4); }
        item
    }
}

impl [r: eff, T: mod copy, S: mod affine + EffStream[T, eff r]]
    EffStream[T, eff [Audit[T] | r]] for Relay[eff [Audit[T], Audit[T] | r], eff r, T, S] {
    fn next(inout self) -> Option[T] eff [Audit[T] | r] {
        let item = self.source.next();
        match item {
            Option::Some(value) => {
                Audit::track(value);
                Option::Some(value)
            },
            Option::None => Option::None,
        }
    }
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff [Pulse | r]] for Pulsed[eff [Pulse | r], S] {
    fn next(inout self) -> Option[u64] eff [Pulse | r] {
        let item = self.source.next();
        if item.is_some() { Pulse::tick(); }
        item
    }
}

pub fn main() -> u64 {
    PULSE_SCOPE {
        handle Audit[u64] state audit = 0u64 in {
            handle Emit[u64] state emits = 0u64 in {
                let inner: Relay[INNER_ROW,
                    CHECK_ROW, u64, Cursor] =
                    Relay { source: Cursor { pending: Option::Some(12) } };
                let outside: Pulsed[eff [Emit[u64], Audit[u64], Pulse],
                    Relay[INNER_ROW, CHECK_ROW, u64, Cursor]] =
                    Pulsed { source: inner };
                let mut sum: u64 = 0;
                for item in outside { sum = wrapping_add(sum, item); }
                sum
            } with {
                return (value, tally) => wrapping_add(value, tally),
                emit(item, tally, resume) => resume((), wrapping_add(tally, item)),
            }
        } with {
            return (value, tally) => wrapping_add(value, tally),
            track(item, tally, resume) => resume((), wrapping_add(tally, item)),
        }
    } PULSE_CLAUSES
}
"#;
    const PULSE_SCOPE: &str = "handle Pulse state pulses = 0u64 in";
    const PULSE_CLAUSES: &str = r#"with {
        return (value, tally) => wrapping_add(value, tally),
        tick(tally, resume) => resume((), wrapping_add(tally, 14)),
    }"#;
    const INNER: &str = "eff [Emit[u64], Audit[u64], Audit[u64]]";
    const CHECK: &str = "eff [Emit[u64]]";

    with_large_stack(|| {
        let nested = |row, repeated, handled| {
            SOURCE
                .replace("INNER_ROW", row)
                .replace("CHECK_ROW", repeated)
                .replace("PULSE_SCOPE", if handled { PULSE_SCOPE } else { "" })
                .replace("PULSE_CLAUSES", if handled { PULSE_CLAUSES } else { "" })
        };
        let component = build_std(
            "generator-pact-row-remainders",
            &[],
            &nested(INNER, CHECK, true),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("drive both inferred remainders"),
            PROBE_OK
        );
        for (stem, source) in [
            (
                "generator-pact-row-remainder-repeat",
                nested(INNER, "eff []", true),
            ),
            (
                "generator-pact-row-remainder-wrong-instance",
                nested("eff [Emit[u64], Audit[u32]]", CHECK, true),
            ),
            (
                "generator-pact-row-remainder-missing-prefix",
                nested("eff [Emit[u64]]", CHECK, true),
            ),
            (
                "generator-pact-row-remainder-unhandled",
                nested(INNER, CHECK, false),
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject invalid or unhandled row evidence");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

// An impl's receiver lists its explicit effects before the bound remainder,
// while a loop source keeps the row order it was written in. A row-valued type
// argument is a set, so a loop directly over a concrete adapter whose row is
// written in another order still lowers its poll (#5895).
#[test]
fn stage2_lowers_owned_loops_over_rows_in_any_order() {
    const PRELUDE: &str = r#"
effect Audit[T] { fn track(value: T) -> (); }
effect Pulse { fn tick() -> (); }
affine struct One[row: eff, T: mod copy, S: mod affine] { source: S }
affine struct Pulsed[row: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }

impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(4); }
        item
    }
}

impl [r: eff, T: mod copy, S: mod affine + EffStream[T, eff r]]
    EffStream[T, eff [Audit[T] | r]] for One[eff [Audit[T] | r], T, S] {
    fn next(inout self) -> Option[T] eff [Audit[T] | r] {
        let item = self.source.next();
        match item {
            Option::Some(value) => { Audit::track(value); Option::Some(value) },
            Option::None => Option::None,
        }
    }
}

impl [r: eff, S: mod affine + EffStream[u64, eff r]]
    EffStream[u64, eff [Pulse | r]] for Pulsed[eff [Pulse | r], S] {
    fn next(inout self) -> Option[u64] eff [Pulse | r] {
        let item = self.source.next();
        if item.is_some() { Pulse::tick(); }
        item
    }
}

pub fn main() -> u64 {
    handle Pulse state pulses = 0u64 in {
        handle Audit[u64] state audit = 0u64 in {
            handle Emit[u64] state emits = 0u64 in {
                BODY
            } with {
                return (value, tally) => wrapping_add(value, tally),
                emit(item, tally, resume) => resume((), wrapping_add(tally, item)),
            }
        } with {
            return (value, tally) => wrapping_add(value, tally),
            track(item, tally, resume) => resume((), wrapping_add(tally, item)),
        }
    } with {
        return (value, tally) => wrapping_add(value, tally),
        tick(tally, resume) => resume((), wrapping_add(tally, 14)),
    }
}
"#;
    const SOURCE_ROWS: &[(&str, &str, u64)] = &[
        (
            "generator-row-order-explicit-last",
            "let s: One[eff [Emit[u64], Audit[u64]], u64, Cursor] = One { source: Cursor { pending: Option::Some(12) } };",
            28,
        ),
        (
            "generator-row-order-pulse-last",
            "let s: Pulsed[eff [Emit[u64], Pulse], Cursor] = Pulsed { source: Cursor { pending: Option::Some(12) } };",
            30,
        ),
        (
            "generator-row-order-nested",
            "let inner: One[eff [Emit[u64], Audit[u64]], u64, Cursor] = One { source: Cursor { pending: Option::Some(12) } }; \
             let s: Pulsed[eff [Emit[u64], Audit[u64], Pulse], One[eff [Emit[u64], Audit[u64]], u64, Cursor]] = Pulsed { source: inner };",
            PROBE_OK,
        ),
    ];
    with_large_stack(|| {
        for (stem, binding, expected) in SOURCE_ROWS {
            let body = format!(
                "{binding} let mut sum: u64 = 0; for item in s {{ sum = wrapping_add(sum, item); }} sum"
            );
            let component = build_std(stem, &[], &PRELUDE.replace("BODY", &body));
            assert_eq!(
                run(&component, &Ctx::default()).unwrap(),
                *expected,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_preserves_open_tails_when_inferring_effect_row_remainders() {
    const SOURCE: &str = r#"
use @vesper/check-data::names::{names_new};
use @vesper/check-data::types::{EffNode, Types, bind_type_parameters, substitute, types_new, vars_new};

fn effect(inout effects: ChunkSeq[EffNode], name: u32, label: u32) {
    effects.push(EffNode { name, label, a: 0, n: 0 });
}

fn row(inout types: Types, in effects: ChunkSeq[EffNode], tail: u32) -> u32 {
    let args = ChunkSeq::new[u32]();
    let id = types.mk_row(in effects, in args, tail);
    types.row_type(id)
}

pub fn main() -> u64 {
    let mut names = names_new();
    let mut types = types_new(inout names);
    let known = names.intern(in "Known".as_bytes());
    let extra = names.intern(in "Extra".as_bytes());
    let rest = names.intern(in "rest".as_bytes());
    let outer = wrapping_add(names.intern(in "outer".as_bytes()), 1);
    let other = wrapping_add(names.intern(in "other".as_bytes()), 1);
    let label = wrapping_add(names.intern(in "known".as_bytes()), 1);
    let mut parameters = ChunkSeq::new[u32]();
    parameters.push(rest);

    let mut effects = ChunkSeq::new[EffNode]();
    effect(inout effects, known, label);
    let pattern = row(inout types, in effects, wrapping_add(rest, 1));
    let closed = row(inout types, in effects, 0);
    effect(inout effects, extra, 0);
    let actual = row(inout types, in effects, outer);
    let inconsistent = row(inout types, in effects, other);

    effects.clear();
    effect(inout effects, extra, 0);
    let remaining = row(inout types, in effects, outer);
    effect(inout effects, known, 0);
    let wrong_label = row(inout types, in effects, outer);

    let mut vars = vars_new();
    if !bind_type_parameters(inout types, pattern, actual, in parameters, 0, 1, inout vars)
        || vars.get(rest) != remaining
        || substitute(inout types, pattern, in vars) != actual { return 1; }
    if bind_type_parameters(inout types, pattern, inconsistent, in parameters, 0, 1, inout vars) {
        return 2;
    }
    let mut vars = vars_new();
    if bind_type_parameters(inout types, pattern, remaining, in parameters, 0, 1, inout vars)
        || bind_type_parameters(inout types, pattern, wrong_label, in parameters, 0, 1, inout vars) {
        return 3;
    }
    if !bind_type_parameters(inout types, pattern, closed, in parameters, 0, 1, inout vars) {
        return 4;
    }
    effects.clear();
    let empty = row(inout types, in effects, 0);
    if vars.get(rest) != empty || substitute(inout types, pattern, in vars) != closed { return 5; }
    42
}
"#;
    with_large_stack(|| {
        let stem = "generator-pact-row-remainder-tails";
        let component = build(stem, &manifest(stem, &[], &["check-data"]), SOURCE)
            .expect("compile the check-data probe");
        assert_eq!(
            run(&component, &Ctx::default()).expect("check row substitution and tails"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_specializes_owned_adapters_only_when_nested_poll_effects_are_available() {
    const SOURCE: &str = r#"
affine struct Relay[r: eff, S: mod affine] { source: S }
affine struct Cursor { pending: Option[u64] }
impl EffStream[u64, eff [Emit[u64]]] for Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        let item = replace(inout self.pending, sink Option::None);
        if item.is_some() { Emit::emit(20); }
        item
    }
}
fn poll[r: eff, S: mod affine + EffStream[u64, eff r]](inout cursor: S)
    -> Option[u64] eff [r] {
    cursor.next()
}
impl [PARAMETERS] Stream[u64] for Relay[RECEIVER_ROW, S] {
    fn next(inout self) -> Option[u64] { POLL_BODY }
}
pub fn main() -> u64 {
    let source: Relay[eff [Emit[u64]], Cursor] = Relay { source: Cursor { pending: Option::Some(42) } };
    for item in source { return item; }
    0
}
"#;
    const OPEN: &str = "r: eff, S: mod affine + EffStream[u64, eff r]";
    const CLOSED: &str = "S: mod affine + EffStream[u64, eff [Emit[u64]]]";
    const HANDLED: &str = r#"
        handle Emit[u64] in { self.source.next() } with {
            return item => item,
            emit(_, resume) => resume(()),
        }
"#;

    with_large_stack(|| {
        let adapter = |parameters, row, body| {
            SOURCE
                .replace("PARAMETERS", parameters)
                .replace("RECEIVER_ROW", row)
                .replace("POLL_BODY", body)
        };
        let component = build_std(
            "generator-pact-nested-effect-locally-handled",
            &[],
            &adapter(CLOSED, "eff [Emit[u64]]", HANDLED),
        );
        assert_eq!(
            run(&component, &Ctx::default()).expect("handle the nested poll locally"),
            PROBE_OK
        );
        for (stem, body) in [
            ("generator-pact-nested-effect-escape", "self.source.next()"),
            (
                "generator-pact-forwarded-effect-escape",
                "poll[eff r, S](inout self.source)",
            ),
        ] {
            let source = adapter(OPEN, "eff r", body);
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unavailable effect in a pure adapter");
            assert!(error.contains("E0200"), "{error}");
        }
    });
}

#[test]
fn stage2_consumes_linear_streams_only_on_exhaustion() {
    const CURSOR: &str = "linear gen fn item(value: u64) -> u64 { yield value; }\n";
    const EXHAUSTED: &str = r#"
pub fn main() -> u64 {
    let cursor = item(20);
    let mut total: u64 = 0;
    for number in cursor {
        total = wrapping_add(total, number);
        continue;
    }
    for number in item(22) {
        total = wrapping_add(total, number);
    }
    total
}
"#;
    with_large_stack(|| {
        let source = format!("{CURSOR}{EXHAUSTED}");
        let component = build_std("generator-linear-exhaustion", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("consume both cursors at EOF"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            (
                "generator-linear-loop-break",
                "pub fn main() -> u64 { for _ in item(42) { break; } 42 }",
                "E0302",
            ),
            (
                "generator-linear-loop-return",
                "pub fn main() -> u64 { for _ in item(42) { return 42; } 42 }",
                "E0302",
            ),
            (
                "generator-linear-unconsumed-value",
                "pub fn main() -> u64 { let cursor = item(42); 42 }",
                "E0302",
            ),
            (
                "generator-linear-discarded-value",
                "pub fn main() -> u64 { let _ = item(42); 42 }",
                "E0302",
            ),
            (
                "generator-linear-loop-unwind",
                "pub fn main() -> u64 {
                    for number in item(42) { let _ = number / 0; }
                    42
                }",
                "E0402",
            ),
        ] {
            let source = format!("{CURSOR}{source}");
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an early exit or abandoned linear cursor");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_checks_effect_rows_of_owned_stream_loops() {
    const MEASURED: &str = r#"
gen fn measured() -> u64 eff [Emit[u64]] {
    Emit::emit(20);
    yield 22;
    Emit::emit(100);
}
"#;
    const HANDLED: &str = r#"
pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        let mut pulled: u64 = 0;
        for item in measured() {
            pulled = item;
            break;
        }
        pulled
    } with {
        return (value, total) => wrapping_add(value, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}
"#;
    const UNHANDLED: &str = r#"
pub fn main() -> u64 {
    for _ in measured() {}
    42
}
"#;
    const CONVERSION: &str = r#"
affine struct Source { value: u64 }
affine struct Cursor { value: u64 }

impl Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { value: self.value }
    }
}

impl Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(2);
        Option::Some(self.value)
    }
}

fn drive() -> () eff [Emit[u64]] {
    let source = Source { value: 1 };
    for _ in source { break; }
}

pub fn main() -> u64 {
    handle Emit[u64] state total = 0u64 in {
        drive()
    } with {
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }
}
"#;
    const LIVE_LINEAR: &str = r#"
effect Pause { fn pause() -> (); }
linear struct Ticket {}

gen fn items() -> u64 eff [Pause] {
    Pause::pause();
    yield 20;
}

fn consume(sink ticket: Ticket) -> u64 eff [Pause] {
    for _ in items() {}
    let Ticket {} = ticket;
    42
}

pub fn main() -> u64 {
    handle Pause in { consume(sink Ticket {}) } with {
        return value => value,
        pause(resume) => resume(()),
    }
}
"#;
    with_large_stack(|| {
        let source = format!("{MEASURED}{HANDLED}");
        let component = build_std("generator-owned-effectful-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("handle the implicit poll effect"),
            PROBE_OK
        );
        let component = build_std("generator-owned-effectful-conversion", &[], CONVERSION);
        assert_eq!(
            run(&component, &Ctx::default()).expect("convert once before the first poll"),
            PROBE_OK
        );
        let unhandled = format!("{MEASURED}{UNHANDLED}");
        for (stem, source, diagnostic) in [
            (
                "generator-unhandled-poll-effect",
                unhandled.as_str(),
                "E0200",
            ),
            ("generator-linear-value-at-abort", LIVE_LINEAR, "E0402"),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), source)
                .expect_err("reject unsafe implicit poll effects");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_moves_affine_sources_owned_by_handler_bodies() {
    const CURSOR: &str = r#"
gen fn once() -> u64 { yield 1; }

affine struct Source { value: u64 }
affine struct Cursor { value: u64 }

impl Source {
    fn into_stream(sink self) -> Cursor eff [Emit[u64]] {
        Emit::emit(4);
        Cursor { value: self.value }
    }
}

impl Cursor {
    fn next(inout self) -> Option[u64] eff [Emit[u64]] {
        Emit::emit(2);
        Option::Some(self.value)
    }
}
"#;
    const BIND: &str = "let source = Source { value: 1 };";
    const DRIVE: &str = "for _ in source { break; }";
    let with_handler = |before: &str, body: &str| {
        format!(
            r#"
{CURSOR}
pub fn main() -> u64 {{
    {before}
    handle Emit[u64] state total = 0u64 in {{
        {body}
    }} with {{
        return (_, total) => total,
        emit(item, total, resume) => resume((), wrapping_add(wrapping_mul(total, 10), item)),
    }}
}}
"#
        )
    };
    with_large_stack(move || {
        let moved_outer = format!("let source = once(); {DRIVE}");
        let source = with_handler(&moved_outer, &format!("{BIND} {DRIVE}"));
        let component = build_std("generator-local-handler-source", &[], &source);
        assert_eq!(
            run(&component, &Ctx::default()).expect("move a source local to the handler body"),
            PROBE_OK
        );
        for (stem, source, diagnostic) in [
            (
                "generator-local-handler-reused-source",
                with_handler("", &format!("{BIND} {DRIVE} {DRIVE}")),
                "E0303",
            ),
            (
                "generator-handler-captured-source",
                with_handler(BIND, DRIVE),
                "E0305",
            ),
            (
                "generator-handler-dead-capture",
                with_handler(
                    &moved_outer,
                    "let local = Source { value: 1 };
                    for _ in local { break; }
                    return 42;
                    let _unreachable = source;",
                ),
                "E0303",
            ),
        ] {
            let error = build(stem, &manifest(stem, &[], &[]), &source)
                .expect_err("reject an unsafe handler stream move");
            assert!(error.contains(diagnostic), "{error}");
        }
    });
}

#[test]
fn stage2_derives_canonical_generator_stream_conformances() {
    const SOURCE: &str = r#"
gen fn pure() -> u64 { yield 10; yield 12; }
gen fn fallible() -> Result[u64, u64] { yield Result::Ok(5); yield Result::Err(7); }
gen fn push_pull() -> u64 eff [Emit[u64]] { Emit::emit(5); yield 3; }

fn pull() -> u64 {
    let mut cursor = pure();
    let first = match Stream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    };
    let second = match EffStream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    };
    wrapping_add(first, second)
}

fn try_pull() -> u64 {
    let mut cursor = fallible();
    let first = match TryStream::try_next(inout cursor) {
        Result::Ok(Option::Some(value)) => value,
        _ => 0,
    };
    let second = match TryStream::try_next(inout cursor) {
        Result::Err(error) => error,
        _ => 0,
    };
    match TryStream::try_next(inout cursor) {
        Result::Ok(Option::None) => wrapping_add(first, second),
        _ => 0,
    }
}

fn effectful_pull() -> u64 {
    let mut cursor = push_pull();
    handle Emit[u64] state total = 0u64 in {
        match EffStream::next(inout cursor) {
            Option::Some(value) => value,
            Option::None => 0,
        }
    } with {
        return (value, total) => wrapping_add(value, total),
        emit(item, total, resume) => resume((), wrapping_add(total, item)),
    }
}

pub fn main() -> u64 {
    wrapping_add(pull(), wrapping_add(try_pull(), effectful_pull()))
}
"#;
    const SHADOWED: &str = r#"
trait Stream[T] { fn read(in self) -> T; }

gen fn items() -> u64 { yield 42; }

pub fn main() -> u64 {
    let mut cursor = items();
    match EffStream::next(inout cursor) {
        Option::Some(value) => value,
        Option::None => 0,
    }
}
"#;
    const CONVERSION_AND_SINK: &str = r#"
affine struct Source { item: u64 }
struct Cursor { pending: Option[u64] }
struct Total { value: u64 }

impl IntoStream[u64, Cursor] for Source {
    fn into_stream(sink self) -> Cursor { Cursor { pending: Option::Some(self.item) } }
}

impl Cursor {
    fn next(inout self) -> Option[u64] { replace(inout self.pending, sink Option::None) }
}

impl Sink[u64] for Total {
    fn send(inout self, sink item: u64) { self.value = wrapping_add(self.value, item); }
    fn flush(inout self) { self.value = wrapping_add(self.value, 1); }
}

pub fn main() -> u64 {
    let source = Source { item: 41 };
    let cursor = IntoStream::into_stream(sink source);
    let mut total = Total { value: 0 };
    for item in cursor { Sink::send(inout total, sink item); }
    Sink::flush(inout total);
    total.value
}
"#;
    with_large_stack(|| {
        for (stem, source) in [
            ("generator-stream-conformances", SOURCE),
            ("generator-shadowed-stream", SHADOWED),
            ("implicit-into-stream-and-sink", CONVERSION_AND_SINK),
        ] {
            let component = build_std(stem, &[], source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the generator conformances"),
                PROBE_OK,
                "{stem}"
            );
        }
    });
}

#[test]
fn stage2_handles_implicit_emit_with_state_and_captures() {
    const SOURCE: &str = r#"
fn send(first: u64) -> () eff [Emit[u64]] {
    Emit::emit(sink first);
    Emit::emit(12);
}

pub fn main() -> u64 {
    let first: u64 = 10;
    let increment: u64 = 2;
    let final_adjustment: u64 = 8;
    handle Emit[u64] state total = 8u64 in {
        send(first);
    } with {
        return (_, total) => wrapping_add(total, final_adjustment),
        emit(item, total, resume) => resume((), wrapping_add(total, wrapping_add(item, increment))),
    }
}
"#;
    with_large_stack(|| {
        let component = build_std("stateful-emit", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the Stage 2 Emit handler"),
            PROBE_OK
        );
    });
}

/// The driver of `front_end_parses_under_wasmtime_and_vwasm`: for `BASE/in<i>.ves`,
/// i = 0, 1, ... until one is missing, writes `@vesper/front`'s parse tables
/// as little-endian words to `BASE/out<i>.bin`, and returns the file count.
const FRONT_MAIN: &str = r#"use @vesper/front::{ parse_tables };
use @vesper-std/fs::{ IoError, exists, read_string, write };

fn name(in stem: Str, i: u64, in ext: Str) -> String {
    let mut s = String::new();
    s.push_str("BASE/");
    s.push_str(stem);
    let mut digits = ChunkSeq::new[u8]();
    let mut n = i;
    loop {
        digits.push(wrapping_u8(wrapping_add(48, n % 10)));
        n = n / 10;
        if n == 0 { break; }
    }
    let mut k = digits.len();
    loop {
        if k == 0 { break; }
        k = wrapping_sub(k, 1);
        match digits.try_get(k) {
            Option::Some(d) => { let b = s.push_char(widen_u32(d)); },
            Option::None => {},
        }
    }
    s.push_str(ext);
    s
}

fn one(i: u64) -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    let src = read_string(name("input", i, ".ves"));
    let t = parse_tables(src);
    let mut r#out = ChunkSeq::new[u8]();
    for j in 0..t.len() {
        match t.try_get(j) {
            Option::Some(w) => {
                r#out.push(wrapping_u8(w & 255));
                r#out.push(wrapping_u8((w >> 8) & 255));
                r#out.push(wrapping_u8((w >> 16) & 255));
                r#out.push(wrapping_u8((w >> 24) & 255));
                r#out.push(wrapping_u8((w >> 32) & 255));
                r#out.push(wrapping_u8((w >> 40) & 255));
                r#out.push(wrapping_u8((w >> 48) & 255));
                r#out.push(wrapping_u8((w >> 56) & 255));
            },
            Option::None => {},
        }
    }
    write(name("output", i, ".bin"), r#out.as_slice());
    t.len()
}

// A tail call, not a loop: the wasm heap is a bump heap that is reclaimed
// only at self tail calls, so each file's garbage goes before the next.
fn all(i: u64) -> u64 eff [Ffi[StdFs], Fail[IoError]] {
    if !exists(name("input", i, ".ves")) { return i; }
    let n = one(i);
    all(wrapping_add(i, 1))
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in {
        all(0)
    } with {
        return n => n,
        raise(e, k) => wrapping_add(18446744073709551000, widen_u64(e.kind)),
    }
}
"#;

/// The corpus `front_end_parses_under_wasmtime_and_vwasm` parses.
fn front_corpus() -> Vec<std::path::PathBuf> {
    fn walk(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
        let mut entries: Vec<_> = std::fs::read_dir(dir)
            .expect("corpus dir")
            .map(|e| e.expect("entry").path())
            .collect();
        entries.sort();
        for p in entries {
            if p.is_dir() {
                walk(&p, out);
            } else if p.extension().is_some_and(|e| e == "ves") {
                out.push(p);
            }
        }
    }
    let mut out = vec![];
    for d in ["examples", "packages/vesper-front/src"] {
        walk(&repo().join(d), &mut out);
    }
    out
}

/// The recorded digests of `@vesper/front`'s parse tables: what the native
/// run of the same package gave under the Rust compiler
/// (`front_end_parses_like_native` of the root package's
/// tests/wasm_seed_rust_differential.rs, #7079), for each corpus file.
const FRONT_TABLES_GOLDEN: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/front-parse-tables.digests";
/// The first line of that file.
const DIGESTS_FORMAT_LINE: &str = "#vesper-digests v1";
/// The corpus changes with every edit of an example or of the front end's own
/// sources, so a row names the digest of the source it was recorded for and
/// binds only a file that still has that source. The fewest files that must
/// still match, or the recording has gone stale.
const MIN_FRONT_TABLES_BOUND: usize = 15;
/// Fields of a row: the file, the digest of its source and of its tables.
const DIGEST_ROW_FIELDS: usize = 3;

/// `blake3:<hex>:<length>` of `bytes`.
fn digest_field(bytes: &[u8]) -> String {
    format!("blake3:{}:{}", blake3::hash(bytes).to_hex(), bytes.len())
}

/// `path` relative to the repository, with `/` separators.
fn repo_relative(path: &Path) -> String {
    let relative = path.strip_prefix(repo()).expect("a path in the repository");
    relative
        .components()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

/// Compares the parse tables of each corpus file (`BASE/output<i>.bin`) with
/// the recorded digests. A file whose source changed since the recording is
/// not bound; with `VESPER_GOLDEN_BLESS=1` every file's tables are recorded.
fn check_front_tables(corpus: &[PathBuf], base: &Path) {
    let golden_path = repo().join(FRONT_TABLES_GOLDEN);
    let rows: Vec<(String, String, String)> = corpus
        .iter()
        .enumerate()
        .map(|(i, source)| {
            let tables = std::fs::read(base.join(format!("output{i}.bin"))).expect("parse tables");
            let text = std::fs::read(source).expect("corpus source");
            (
                repo_relative(source),
                digest_field(&text),
                digest_field(&tables),
            )
        })
        .collect();
    if std::env::var(goldens::BLESS_ENV).is_ok_and(|v| v != "0") {
        let mut header = vec![DIGESTS_FORMAT_LINE.to_string()];
        if let Ok(old) = std::fs::read_to_string(&golden_path) {
            header.extend(
                old.lines()
                    .filter(|l| l.starts_with('#') && *l != DIGESTS_FORMAT_LINE)
                    .map(str::to_string),
            );
        }
        let mut text = header.join("\n");
        text.push('\n');
        let mut sorted = rows.clone();
        sorted.sort();
        for (path, source, tables) in &sorted {
            text.push_str(&format!("{path}\t{source}\t{tables}\n"));
        }
        std::fs::create_dir_all(golden_path.parent().unwrap()).unwrap();
        std::fs::write(&golden_path, text).unwrap();
        eprintln!("{}: {} rows recorded", golden_path.display(), sorted.len());
        return;
    }
    let text = std::fs::read_to_string(&golden_path)
        .unwrap_or_else(|e| panic!("{}: {e}", golden_path.display()));
    let mut recorded = std::collections::BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let fields: Vec<&str> = line.split('\t').collect();
        assert_eq!(fields.len(), DIGEST_ROW_FIELDS, "{line}");
        recorded.insert(fields[0], (fields[1], fields[2]));
    }
    let (mut bound, mut wrong) = (0usize, Vec::new());
    for (path, source, tables) in &rows {
        let Some((recorded_source, recorded_tables)) = recorded.get(path.as_str()) else {
            continue;
        };
        if recorded_source != source {
            continue;
        }
        bound += 1;
        if recorded_tables != tables {
            wrong.push(format!("{path}: {tables}, recorded {recorded_tables}"));
        }
    }
    assert!(
        wrong.is_empty(),
        "the wasm parse tables differ from the native run's recorded ones (bless with {}=1 \
         only when the front end's behaviour changed on purpose):\n{}",
        goldens::BLESS_ENV,
        wrong.join("\n")
    );
    assert!(
        bound >= MIN_FRONT_TABLES_BOUND,
        "only {bound} corpus files still match the recording"
    );
}

/// The fewest corpus files `front_end_parses_under_wasmtime_and_vwasm`
/// parses.
const MIN_FRONT_CORPUS: usize = 10;

/// Lane 10 step 3 (#1508): a compiler package built to wasm. A package over
/// `@vesper/front` and `@vesper-std/fs` reads each corpus file, parses it
/// and writes the parse tables; the seed's C runner, granted one input and
/// one output, writes the same tables as Wasmtime. The tables equal the
/// digests the native run gave under the Rust compiler
/// ([`FRONT_TABLES_GOLDEN`]).
#[test]
fn front_end_parses_under_wasmtime_and_vwasm() {
    with_large_stack(|| {
        let corpus = front_corpus();
        assert!(corpus.len() > MIN_FRONT_CORPUS, "corpus: {corpus:?}");
        let (base, mut ctx) = absolute_preopen("front");
        for (i, p) in corpus.iter().enumerate() {
            std::fs::copy(p, base.join(format!("input{i}.ves"))).expect("copy input");
        }
        let src = with_base(FRONT_MAIN, &guest_name(&base));
        let stem = "front-main";
        let component = build(stem, &manifest(stem, FS, &["front"]), &src)
            .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        ctx.fuel = Some(u64::MAX);
        let got = run(&component, &ctx).expect("wasm run");
        assert_eq!(got, corpus.len() as u64, "files parsed");
        check_front_tables(&corpus, &base);
        let output = base.join("output0.bin");
        let tables = std::fs::read(&output).expect("Wasmtime parse tables");
        for (i, source) in corpus.iter().enumerate() {
            assert!(
                base.join(format!("output{i}.bin")).is_file(),
                "{}: no parse tables",
                source.display()
            );
        }
        // Give the C runner a single source and an explicit destination. All
        // the other inputs still exist on the host, but must be invisible to
        // the guest.
        let pkg = fresh("front-runner");
        let runner = build_runner(&pkg);
        let module = pkg.join("front.wasm");
        std::fs::write(&module, &component).expect("write parser component");
        let input = base.join("input0.ves");
        std::fs::remove_file(&output).expect("clear Wasmtime output");
        let vwasm = std::process::Command::new(runner)
            .arg("--input")
            .arg(guest_name(&input))
            .arg(&input)
            .arg("--output")
            .arg(guest_name(&output))
            .arg(&output)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(module)
            .output()
            .expect("run parser in C seed runner");
        assert!(
            vwasm.status.success(),
            "C seed runner: {}",
            String::from_utf8_lossy(&vwasm.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&vwasm.stdout).trim(), "1");
        assert!(
            std::fs::read(output).expect("C runner parse tables") == tables,
            "C runner parse tables for {}",
            corpus[0].display()
        );
        let _ = std::fs::remove_dir_all(&base);
        let _ = std::fs::remove_dir_all(&pkg);
    });
}

/// The driver of `wasm_backend_emits_runnable_core_under_seed_runner`: reads
/// an encoded request from `/src/compiler-input.bin`, compiles it with
/// `@vesper/wasm-backend` and writes the answer words, little-endian, to
/// `/src/compiler-output.bin`.
const WASM_BACKEND_MAIN: &str = r#"use @vesper/wasm-backend::{ wasm_backend_compile_bytes };
use @vesper-std/fs::{ IoError, read, write };

fn compile_file() eff [Ffi[StdFs], Fail[IoError]] {
    let input = read("/src/compiler-input.bin");
    let words = wasm_backend_compile_bytes(in input.as_slice());
    let mut output = ChunkSeq::new[u8]();
    for i in 0..words.len() {
        match words.try_get(i) {
            Option::Some(w) => {
                let mut remaining = w;
                for byte in 0..8 {
                    output.push(wrapping_u8(remaining));
                    remaining = remaining >> 8;
                }
            },
            Option::None => {},
        }
    }
    write("/src/compiler-output.bin", output.as_slice());
}

pub fn main() -> u64 eff [Ffi[StdFs]] {
    handle Fail[IoError] in { compile_file() } with {
        return value => 0,
        raise(e, k) => wrapping_add(1, widen_u64(e.kind)),
    }
}
"#;

/// The request the Rust compiler encoded for `fn main() -> u64 { 42 }`
/// (`wasm_input` of the root package, optimizer off, portable effects), and
/// the words the native port of the backend answered with, as bytes
/// (#7079). Recorded from `wasm_backend_emits_runnable_core_under_seed_runner`
/// of the root package's tests/wasm_seed_rust_differential.rs.
const BACKEND_REQUEST: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/backend-target-42.request";
const BACKEND_RESPONSE: &str =
    "crates/vesper-stage2-gate/goldens/wasm_seed/backend-target-42.response";
/// The runner's fuel for one compile or one run.
const BACKEND_FUEL: u64 = 200_000_000;
/// What the compiled `main` returns.
const BACKEND_TARGET_RESULT: &str = "42";
/// A response that holds a module starts with this word.
const RESPONSE_MODULE: u64 = 0;
/// Bytes of a word.
const WORD_BYTES: usize = 8;

/// The words of a response file.
fn response_words(bytes: &[u8]) -> Vec<u64> {
    bytes
        .chunks(WORD_BYTES)
        .map(|word| u64::from_le_bytes(word.try_into().expect("a complete response word")))
        .collect()
}

/// Where the module's byte length is in a response (word 0 is the tag, word 1
/// the function count), and where its bytes, packed into words, start.
const RESPONSE_CORE_LEN_AT: usize = 2;
const RESPONSE_CORE_AT: usize = 3;

/// The core module of a response that holds one.
fn response_core(words: &[u64]) -> Vec<u8> {
    assert_eq!(words[0], RESPONSE_MODULE, "the backend refused the request");
    let len = words[RESPONSE_CORE_LEN_AT] as usize;
    let mut core: Vec<u8> = words[RESPONSE_CORE_AT..RESPONSE_CORE_AT + len.div_ceil(WORD_BYTES)]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    core.truncate(len);
    core
}

/// `@vesper/wasm-backend`, built to a component by stage A and run in the
/// seed's C runner, answers the Rust-encoded request for a small program with
/// the words the native port gave, and the module it emits runs there too
/// (#7079). The backend compiling itself, which the root package's test also
/// did, is the Stage 2 fixed point (`fixed_point.rs`).
#[test]
fn wasm_backend_emits_runnable_core_under_seed_runner() {
    with_large_stack(|| {
        let stem = "wasm-backend-main";
        let component = build(
            stem,
            &manifest(stem, FS, &["wasm-backend"]),
            WASM_BACKEND_MAIN,
        )
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"));
        let dir = fresh("backend-seed");
        let module = dir.join("backend.wasm");
        std::fs::write(&module, component).unwrap();
        let runner = build_runner(&dir);
        let invoke = |command: &mut std::process::Command, module: &Path| {
            let run = command
                .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
                .arg("--fuel")
                .arg(BACKEND_FUEL.to_string())
                .arg(module)
                .output()
                .expect("run C seed runner");
            assert!(
                run.status.success(),
                "{}",
                String::from_utf8_lossy(&run.stderr)
            );
            String::from_utf8(run.stdout).unwrap().trim().to_owned()
        };
        let input = dir.join("compiler-input.bin");
        let output = dir.join("compiler-output.bin");
        std::fs::copy(repo().join(BACKEND_REQUEST), &input).expect("recorded request");
        assert_eq!(
            invoke(
                std::process::Command::new(&runner)
                    .args(["--input", "/src/compiler-input.bin"])
                    .arg(&input)
                    .args(["--output", "/src/compiler-output.bin"])
                    .arg(&output),
                &module
            ),
            "0"
        );
        let answer = std::fs::read(&output).expect("the backend's answer");
        let recorded = std::fs::read(repo().join(BACKEND_RESPONSE)).expect("recorded response");
        assert!(
            answer == recorded,
            "the guest backend's answer differs from the native port's ({} vs {} bytes)",
            answer.len(),
            recorded.len()
        );
        let target = dir.join("target.wasm");
        std::fs::write(&target, response_core(&response_words(&answer))).unwrap();
        assert_eq!(
            invoke(&mut std::process::Command::new(&runner), &target),
            BACKEND_TARGET_RESULT
        );
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// Which of the C runner's mapped files open, in which modes.
const GRANTS_MAIN: &str = r#"
fn opens(in name: Str, mode: u32) -> u64 eff [Ffi[StdFs]] {
    let mut err: u64 = 0;
    match StdFs::vstd_fs_open(in name.as_bytes(), mode, inout err) {
        Option::Some(f) => { StdFs::vstd_fs_close(sink f); 1 },
        Option::None => 0,
    }
}
pub fn main() -> u64 eff [Ffi[StdFs]] {
    if opens("/src/in", 0) != 1 { return 1; }
    if opens("/src/out", 1) != 1 { return 2; }
    if opens("/src/in", 1) != 0 { return 3; }
    if opens("/src/out", 0) != 0 { return 4; }
    if opens("/src/../src/in", 0) != 0 { return 5; }
    if opens("/src/unlisted", 0) != 0 { return 6; }
    0
}
"#;

#[test]
fn seed_runner_grants_only_the_named_files_and_modes() {
    with_large_stack(|| {
        let component = build_std("seed-grants", FS, GRANTS_MAIN);
        let dir = fresh("seed-grants");
        let input = dir.join("input");
        let output = dir.join("output");
        std::fs::write(&input, b"immutable").unwrap();
        std::fs::write(dir.join("unlisted"), b"hidden").unwrap();
        let module = dir.join("grants.wasm");
        std::fs::write(&module, component).unwrap();
        let run = std::process::Command::new(build_runner(&dir))
            .args(["--input", "/src/in"])
            .arg(&input)
            .args(["--output", "/src/out"])
            .arg(&output)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(module)
            .output()
            .expect("run C seed runner");
        assert!(
            run.status.success(),
            "{}",
            String::from_utf8_lossy(&run.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "0");
        assert_eq!(std::fs::read(input).unwrap(), b"immutable");
        assert_eq!(std::fs::read(output).unwrap(), b"");
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// The package `stage2_collects_package_under_wasi` and
/// `stage2_compiles_package_to_runnable_wasm` run Stage 2 on: two modules,
/// two ADTs and an effect.
fn write_sample(sample: &Path, lib: &str) {
    std::fs::create_dir_all(sample.join("src")).unwrap();
    std::fs::write(
        sample.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/sample\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(sample.join("src/lib.ves"), lib).unwrap();
    std::fs::write(
        sample.join("src/sub.ves"),
        "pub fn helper(x: u64) -> u64 { wrapping_mul(x, 2) }\n",
    )
    .unwrap();
}

/// Stage A's component for a package whose `main` is `body` over
/// `@vesper/stage2`, the library.
fn build_over_stage2(stem: &str, body: &str) -> Vec<u8> {
    build(stem, &manifest(stem, &[], &["stage2"]), body)
        .unwrap_or_else(|e| panic!("stage A on {stem}: {e}"))
}

/// What `stage2_collect_dir` folds the sample to: 3 modules (the prelude
/// module + `lib.ves` + `sub.ves`), 2 functions (`main` + `helper`: Stage 2
/// adds a prelude function only when the package uses it), 5 ADTs (3
/// prelude: `Option`, `RuntimeError`, `ArithOverflow`; + `Pair` + `Flag`)
/// and 0 diagnostic bytes.
const SAMPLE_COLLECTED: u64 = 3020500;
/// What the sample's `main` and the one-line sample's return.
const SAMPLE_ANSWER: &str = "42";

#[test]
fn stage2_collects_package_under_wasi() {
    with_large_stack(|| {
        let dir = fresh("stage2-collect");
        let sample = dir.join("sample");
        write_sample(
            &sample,
            "use self::sub::helper;\n\
             struct Pair { a: u64, b: u64 }\n\
             enum Flag { Off, On(u64) }\n\
             effect Ping { fn ping(x: u64) -> u64; }\n\
             pub fn main() -> u64 { helper(21) }\n",
        );
        let component = build_over_stage2(
            "stage2-run",
            "use @vesper/stage2::stage2_collect_dir;\n\
             pub fn main() -> u64 eff [Ffi[StdFs]] {\n\
                 let (mods, fns, adts, diags) = stage2_collect_dir(in \".\");\n\
                 wrapping_add(\n\
                     wrapping_add(wrapping_mul(mods, 1000000), wrapping_mul(fns, 10000)),\n\
                     wrapping_add(wrapping_mul(adts, 100), diags)\n\
                 )\n\
             }\n",
        );
        let got = run(
            &component,
            &Ctx {
                dirs: vec![(sample, ".".into())],
                ..Ctx::default()
            },
        )
        .expect("run @vesper/stage2 under WASI");
        assert_eq!(got, SAMPLE_COLLECTED);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// `stage2_compile_dir`'s code of a build that failed is at least this.
const COMPILE_FAILED: u64 = 1_000_000;

#[test]
fn stage2_compiles_package_to_runnable_wasm() {
    with_large_stack(|| {
        let dir = fresh("stage2-compile");
        let sample = dir.join("sample");
        write_sample(
            &sample,
            "use self::sub::helper;\n\
             struct Pair { a: u64, b: u64 }\n\
             enum Flag { Off, On(u64) }\n\
             pub fn main() -> u64 {\n\
                 let p = Pair { a: 10, b: 11 };\n\
                 let f = Flag::On(p.a);\n\
                 let v = match f {\n\
                     Flag::Off => 0,\n\
                     Flag::On(x) => wrapping_add(x, p.b),\n\
                 };\n\
                 helper(v)\n\
             }\n",
        );
        let component = build_over_stage2(
            "stage2-compile-run",
            "use @vesper/stage2::stage2_compile_dir;\n\
             pub fn main() -> u64 eff [Ffi[StdFs]] {\n\
                 let (code, val) = stage2_compile_dir(in \".\", in \"out.wasm\", in \"main\");\n\
                 wrapping_add(wrapping_mul(code, 1000000), val)\n\
             }\n",
        );
        let out = sample.join("out.wasm");
        remove_stage2_sidecars(&out);
        let got = run(
            &component,
            &Ctx {
                dirs: vec![(sample.clone(), ".".into())],
                diag_base: Some(out.clone()),
                ..Ctx::default()
            },
        )
        .unwrap_or_else(|e| panic!("run @vesper/stage2 compile under WASI:\n{e}"));
        assert!(
            got > 0 && got < COMPILE_FAILED,
            "{}",
            support::format_stage2_error("stage2_compile_dir", got, Some(&out))
        );
        let built = std::fs::read(&out).expect("read out.wasm");
        assert!(
            built.starts_with(COMPONENT_HEADER),
            "expected a component from @vesper/stage2"
        );
        assert_eq!(answer(&built, &Ctx::default()), SAMPLE_ANSWER);
        assert_eq!(vwasm_main(&dir, &built), SAMPLE_ANSWER);
        std::fs::remove_dir_all(dir).unwrap();
    });
}

/// `main` of `component` under the seed's C runner, as it prints it.
fn vwasm_main(dir: &Path, component: &[u8]) -> String {
    let file = dir.join("vwasm-main.wasm");
    std::fs::write(&file, component).unwrap();
    let exec = std::process::Command::new(build_runner(dir))
        .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
        .arg(&file)
        .output()
        .expect("run vwasm");
    assert!(
        exec.status.success(),
        "vwasm failed: {}",
        String::from_utf8_lossy(&exec.stderr)
    );
    String::from_utf8_lossy(&exec.stdout).trim().to_owned()
}

/// The guest stack, in KiB, Stage 2 runs on under the C runner.
const VWASM_STAGE2_STACK_KIB: &str = "65536";

/// Stage A itself runs under the seed's C runner and builds a package to
/// the same bytes as under Wasmtime (and the pinned Wasmtime CLI).
#[test]
fn stage2_compiles_package_under_seed_runner() {
    with_large_stack(|| {
        let dir = fresh("stage2-seed-runner");
        let sample = dir.join("sample");
        std::fs::create_dir_all(sample.join("src")).unwrap();
        std::fs::write(
            sample.join("Loom.toml"),
            "[package]\nname = \"@vesper-test/sample\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
        )
        .unwrap();
        std::fs::write(sample.join("src/lib.ves"), "pub fn main() -> u64 { 42 }\n").unwrap();
        // vwasm cannot load the wide-heap stage A, so it runs a default-heap one.
        let stage2 = dir.join("stage2_a.wasm");
        std::fs::write(&stage2, &narrow_stage_a(&dir).bytes).unwrap();

        let runner = build_runner(&dir);
        let out = dir.join("out.wasm");
        let exec = std::process::Command::new(&runner)
            .args([
                "--arg",
                "stage2",
                "--arg",
                "/sample",
                "--arg",
                "/out.wasm",
                "--arg",
                "main",
                "--cwd",
                "/",
                "--stack",
                VWASM_STAGE2_STACK_KIB,
                "--input",
                "/sample/Loom.toml",
            ])
            .arg(sample.join("Loom.toml"))
            .args(["--input", "/sample/src/lib.ves"])
            .arg(sample.join("src/lib.ves"))
            .args(["--output", "/out.wasm"])
            .arg(&out)
            .args(["--invoke", &format!("{ENTRY_INTERFACE}#main"), "--print"])
            .arg(&stage2)
            .output()
            .expect("run vwasm on stage A");
        assert!(
            exec.status.success(),
            "vwasm stage A failed: stdout={} stderr={}",
            String::from_utf8_lossy(&exec.stdout),
            String::from_utf8_lossy(&exec.stderr)
        );
        assert_eq!(String::from_utf8_lossy(&exec.stdout).trim(), "0");
        let built = std::fs::read(&out).unwrap();
        assert_eq!(vwasm_main(&dir, &built), SAMPLE_ANSWER);

        if let Some(cli) = wasmtime_cli_bin() {
            let cli_out = dir.join("cli_out.wasm");
            run_stage2_wasmtime_cli(&cli, &stage2, false, &dir, &dir, "sample", &cli_out);
            let cli_bytes = std::fs::read(&cli_out).expect("read cli_out.wasm");
            assert!(
                cli_bytes == built,
                "the Wasmtime CLI and vwasm builds differ"
            );
            assert_eq!(answer(&cli_bytes, &Ctx::default()), SAMPLE_ANSWER);
            remove_stage2_sidecars(&cli_out);
        }
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn stage2_keeps_linear_resumptions_across_owned_sequence_loops() {
    // The handler clause calls a helper that drains an owned sequence while
    // the linear continuation is live. A builtin sequence's conversion and
    // polling cannot abort, so the call is a verified resumptive call.
    const SOURCE: &str = r#"
fn append(inout cells: ChunkSeq[u64], sink row: ChunkSeq[u64]) -> u64 {
    let mut kept = 0u64;
    for value in row {
        cells.push(value);
        kept = wrapping_add(kept, 1);
    }
    kept
}

fn produce() -> () eff [Emit[ChunkSeq[u64]]] {
    let mut row = ChunkSeq::new[u64]();
    row.push(20);
    row.push(22);
    Emit::emit(sink row);
}

pub fn main() -> u64 {
    let cells = handle Emit[ChunkSeq[u64]] state batch = ChunkSeq::new[u64]() in {
        produce()
    } with {
        return (_, batch) => batch,
        emit(row, batch, resume) => {
            let mut batch = batch;
            let kept = append(inout batch, sink row);
            resume((), sink batch)
        },
    };
    let mut total = 0u64;
    for value in cells {
        total = wrapping_add(total, value);
    }
    total
}
"#;
    with_large_stack(|| {
        let component = build_std("linear-resume-owned-sequence-loop", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the handler over an owned sequence loop"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_resumes_through_marker_effect_calls() {
    // A call under an effect row of operation-less marker effects performs no
    // operation, so it cannot abandon the live linear continuation.
    const SOURCE: &str = r#"
effect Marker { }
linear effect Bus { fn poll(max: u32) -> u32; }

fn count(n: u32) -> u32 eff [Marker] {
    if n > 4 { 4 } else { n }
}

fn drive() -> u32 eff [Marker, Bus] {
    Bus::poll(63)
}

pub fn main() -> u64 {
    let got = handle Bus in {
        drive()
    } with {
        return value => value,
        poll(max, resume) => resume(count(max)),
    };
    if got == 4 { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let component = build_std("linear-resume-marker-effect", &[], SOURCE);
        assert_eq!(
            run(&component, &Ctx::default()).expect("run the handler over a marker effect call"),
            PROBE_OK
        );
    });
}

#[test]
fn stage2_runs_effect_polymorphic_generators_over_copy_callbacks() {
    // A generator generic in an effect row holds its `copy fn` argument in the
    // frame (the Logos replay fixtures): the closure keeps the value it
    // captured and each poll runs under the handler around that poll.
    for (name, source) in [
        (
            "generator-residual-callback",
            include_str!("../../../tests/fixtures/lean_extract/generator_residual_callback.ves"),
        ),
        (
            "generator-captured-callback",
            include_str!("../../../tests/fixtures/lean_extract/generator_captured_callback.ves"),
        ),
    ] {
        // The fixtures' `main` returns i64; the harness runs a u64 entry.
        let source = source.replace("fn main() -> i64 {", "fn answer() -> i64 {")
            + "\npub fn main() -> u64 { if answer() == 42 { 42 } else { 0 } }\n";
        with_large_stack(move || {
            let component = build_std(name, &[], &source);
            assert_eq!(
                run(&component, &Ctx::default()).expect("run the callback generators"),
                PROBE_OK
            );
        });
    }
}

const FIELD_MODE_ERROR: &str = "E0105";

#[test]
fn stage2_field_floors_survive_aliases_and_combined_qualifiers() {
    const STEM: &str = "field-floors";
    with_large_stack(|| {
        for declaration in [
            "linear struct Ticket { id: u64 } copy struct Lost { item: Ticket @@ copy }",
            "linear struct Ticket { id: u64 } copy struct Lost { item: Ticket @@ copy + portable }",
            "linear struct Ticket { id: u64 } type H = Ticket; copy enum Event { Empty, Data { item: H @@ affine } }",
            "copy struct Bad[T] { item: T @@ copy }",
            "linear + lifo struct G { id: u64 } type A = B; type B = G; linear struct W { g: A }",
            "copy + pinned struct G { id: u64 } copy enum Payload { Empty, Data(G) } copy + portable struct W { g: Payload }",
            "copy + pinned struct G { id: u64 } copy struct W { g: G @@ portable }",
            "copy + contended struct G { id: u64 } copy struct W { g: G @@ uncontended }",
            "copy + pinned struct G { id: u64 } copy struct Catch { value: Option[G @ portable] }",
            "copy struct T { n: u64 @ pinned @@ portable }",
        ] {
            let src = format!("{declaration}\npub fn main() -> u64 {{ 42 }}");
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(FIELD_MODE_ERROR), "{declaration}: {error}");
        }
        let good = r#"
copy struct Count { n: u64 @@ copy + portable }
struct Ticket { id: u64 }
struct Receipt { item: Ticket @@ affine }
copy struct Bounded[T: mod copy] { item: T @@ copy }
copy + pinned struct G { id: u64 }
copy struct W { g: G @@ pinned }
pub fn main() -> u64 {
    let a = Count { n: 40 };
    let b = W { g: G { id: 2 } };
    a.n +% b.g.id
}
"#;
        let component = build_std(STEM, &[], good);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        let shadow = r#"
linear + lifo struct G { id: u64 }
type A[G] = Option[G];
linear struct W { g: A[u64] }
pub fn main() -> u64 { 42 }
"#;
        let component = build_std(STEM, &[], shadow);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

const MODE_MISMATCH: &str = "E1596";

#[test]
fn stage2_modal_generic_results_preserve_all_sources() {
    const STEM: &str = "modal-generic-result";
    const FIRST: &str = r#"
fn choose[T: mod copy](x: T, y: T) -> T { x }
fn permit(n: u64 @ portable) -> u64 { n }
fn call(x: u64 @ pinned) -> u64 { permit(choose[u64](x, 1)) }
pub fn main() -> u64 { call(42) }
"#;
    const UNRELATED: &str = r#"
fn choose[T: mod copy, U: mod copy](x: T, y: U) -> U { y }
fn permit(n: u64 @ portable) -> u64 { n }
fn call(x: u64 @ pinned) -> u64 { permit(choose[u64, u64](x, 42)) }
pub fn main() -> u64 { call(1) }
"#;
    const COMMON: &str = r#"
fn choose[T: mod copy](x: T, y: T) -> T { x }
fn permit(n: u64 @ portable) -> u64 { n }
fn broad(n: u64 @ pinned) -> u64 { 0 }
fn call(x: u64 @ pinned) -> u64 {
    let f = choose[copy fn(u64) -> u64](permit, broad);
    f(42)
}
pub fn main() -> u64 { call(42) }
"#;
    with_large_stack(|| {
        let plain = FIRST.replace("@ pinned", "@ portable");
        let nominal = format!("copy + pinned struct T {{ n: u64 }}\n{plain}");
        let bounded = nominal.replace("T: mod copy", "T: mod copy + portable");
        let lifo = format!("linear + lifo struct T {{ id: u64 }}\n{plain}");
        let inferred = COMMON.replace("[copy fn(u64) -> u64]", "");
        let explicit_first = UNRELATED.replace("[u64, u64]", "[u64 @ pinned, u64]");
        let alias = format!(
            "type Callback = copy fn(u64) -> u64;\n{}",
            COMMON.replace("[copy fn(u64) -> u64]", "[Callback]")
        );
        for src in [
            FIRST.to_owned(),
            FIRST.replace("{ x }", "{ y }").replace("(x, 1)", "(1, x)"),
            FIRST
                .replace("pinned", "contended")
                .replace("portable", "uncontended"),
            plain.replace("-> T { x }", "-> T @ pinned { x }"),
            plain.replace("choose[u64]", "choose[u64 @ pinned]"),
            UNRELATED.replace("[u64, u64]", "[u64, u64 @ pinned]"),
            COMMON.replace("f(42)", "f(x)"),
            inferred.replace("f(42)", "f(x)"),
            COMMON.replace("fn(u64)", "fn(u64 @ pinned)"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(MODE_MISMATCH), "{src}: {error}");
        }
        for src in [
            UNRELATED,
            &explicit_first,
            &plain,
            COMMON,
            &inferred,
            &alias,
            &nominal,
            &bounded,
            &lifo,
        ] {
            let component = build_std(STEM, &[], src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK, "{src}");
        }
    });
}

#[test]
fn stage2_semver_export_compatibility() {
    const STEM: &str = "semver-export-check";
    const ABI: &str = "packages/vesper-semver/src/abi.ves";
    const IMPORTS: &str = "use @vesper/semver::abi::{Layout, export_compatible};";
    const MAIN: &str = r#"
pub fn main() -> u64 {
    if test_export_compatibility() && test_export_boundaries() { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let abi = std::fs::read_to_string(repo().join(ABI)).unwrap();
        let (_, tests) = abi.split_once("\ntest {").expect("ABI tests");
        let cases = tests
            .trim_end()
            .strip_suffix('}')
            .expect("closed ABI tests");
        let source = format!("{IMPORTS}\n{cases}\n{MAIN}");
        let package = manifest(STEM, &[], &["semver"]);
        let component = build(STEM, &package, &source).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_editor_guard_counts_effect_grade_terms() {
    const STEM: &str = "editor-grade-terms";
    const PROBE: &str = r#"
use @vesper/editor-guard::{ast_trip, editor_limits, trip_message};

fn fits(in source: Str, size: u64) -> bool {
    let mut limits = editor_limits();
    limits.printed_type_bytes = size;
    if ast_trip(in source, in limits) != 0 {
        return false;
    }
    limits.printed_type_bytes = size -% 1;
    let trip = ast_trip(in source, in limits);
    trip_message(trip).as_bytes().eq(in "analysis printed type budget exceeded".as_bytes())
}

pub fn main() -> u64 {
    if CASES { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let cases = [0, 9, 10, u128::from(u64::MAX) + 1, u128::MAX]
            .map(|value| {
                let prefix = "fn f() eff [IoReap @<= ";
                let start = prefix.len();
                let end = start + value.to_string().len();
                let literal = if value > i128::MAX as u128 { "WideInt" } else { "Int" };
                let rendered = format!(
                    "$effect_grade_bounded[Expr(Expr {{ kind: Literal({literal}({value})), span: {start}..{end} }})]"
                );
                format!(r#"fits(in "{prefix}{value}] {{}}", {})"#, rendered.len())
            })
            .join(" && ");
        let package = manifest(STEM, &[], &["editor-guard"]);
        let component = build(STEM, &package, &PROBE.replace("CASES", &cases)).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_macro_parameters_skip_out_and_escrow() {
    const STEM: &str = "macro-pass-markers";
    const PROBE: &str = r#"
use @vesper/front::{macro_source_tables};

const HEADER_WORDS: u64 = 8;
const FUNCTION_WORDS: u64 = 8;
const PARAMETER_COUNT: u64 = 4;
const SYNTAX_ERROR: u64 = 3;

pub fn main() -> u64 {
    let rows = macro_source_tables(in "fn f(out /*d*/ dst: u64, escrow page: Slice[u8]) -> u64 { 1 }", 0, 0);
    let names = HEADER_WORDS +% FUNCTION_WORDS;
    let bad = macro_source_tables(in "fn f(escrow : u64) -> u64 { 1 }", 0, 0);
    if rows.try_get(0).unwrap_or(1) == 0
        && rows.try_get(PARAMETER_COUNT).unwrap_or(0) == 2
        && rows.try_get(names).unwrap_or(0) == 15
        && rows.try_get(names +% 1).unwrap_or(0) == 18
        && rows.try_get(names +% 2).unwrap_or(0) == 32
        && rows.try_get(names +% 3).unwrap_or(0) == 36
        && bad.try_get(0).unwrap_or(0) == SYNTAX_ERROR
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_lexer_entry_profiles_and_preflight() {
    const STEM: &str = "lexer-entry-profiles";
    const PROBE: &str = r##"
use @vesper/front::diag::{diags_new};
use @vesper/front::lex::{lex, lex_raw, lex_with_limits, lex_spec_with_limits, lex_sugar_with_limits, lex_sugar_raw_with_limits, hard_source_bytes, hard_tokens, hard_diagnostics, token_kind, token_sym, token_word, token_start, token_end};
use @vesper/front::kinds::{k_error, k_spec_hash, k_backtick, k_eof, k_bom, k_shebang, k_coalesce, k_require_some, k_question, k_bang};

fn contextual_growth() -> bool {
    let full = "u8 x1 x2 x3 x4 x5 x6 x7 x8 x9 x10 x11 x12 x13 x14 x15 r#u8".as_bytes();
    let more = "u8 x1 x2 x3 x4 x5 x6 x7 x8 x9 x10 x11 x12 x13 x14 x15 x16 r#u8 u8".as_bytes();
    let mut d = diags_new();
    let t = lex(in full, inout d);
    let u = lex(in more, inout d);
    let fragment_words: u64 = 64;
    let half: u64 = 16;
    let doubled: u64 = 2;
    let final_plain = u.kind.len() -% 2;
    let final_raw = final_plain -% 2;
    d.code.len() == 0 && t.sym_start.len() == half && t.slots.len() == fragment_words
        && u.sym_start.len() == half +% 1 && u.slots.len() == fragment_words *% doubled
        && t.slot_shift == u.slot_shift +% 1
        && token_sym(in u, 0) == token_sym(in u, final_raw)
        && token_sym(in u, 0) == token_sym(in u, final_plain)
        && token_word(in u, 0) == token_word(in u, final_plain)
        && token_word(in u, final_raw) == 0
}

fn contextual_boundaries() -> bool {
    // The long names share the entire packed prefix. Only one is a contextual word.
    let src = "u8xxxxxx u8xxxxxxx from_bit from_bits from_bitx from_bits from_bitx".as_bytes();
    let mut d = diags_new();
    let t = lex(in src, inout d);
    let from_bits_word: u8 = 45;
    d.code.len() == 0 && token_word(in t, 0) == 0 && token_word(in t, 2) == 0
        && token_word(in t, 4) == 0 && token_word(in t, 6) == from_bits_word
        && token_word(in t, 8) == 0 && token_word(in t, 10) == from_bits_word
        && token_word(in t, 12) == 0 && token_sym(in t, 6) != token_sym(in t, 8)
        && token_sym(in t, 6) == token_sym(in t, 10) && token_sym(in t, 8) == token_sym(in t, 12)
}

fn contextual_tags() -> bool {
    // Intern the escaped spelling first and repeat both forms across slot growth.
    let src = "r#u8 u8 a b c d e f g h i j k l m n o p q r u8 r#u8".as_bytes();
    let mut d = diags_new();
    let t = lex(in src, inout d);
    let raw = lex_raw(in src, inout d);
    let u8_word: u8 = 30;
    let id = token_sym(in t, 0);
    let final_raw = t.kind.len() -% 2;
    let final_plain = final_raw -% 2;
    d.code.len() == 0 && id != 0 && token_sym(in t, 2) == id
        && token_sym(in t, final_plain) == id && token_sym(in t, final_raw) == id
        && token_word(in t, 0) == 0 && token_word(in t, final_raw) == 0
        && token_word(in t, 2) == u8_word && token_word(in t, final_plain) == u8_word
        && raw.sym.len() == 0 && token_word(in raw, 2) == 0
}

fn shebang_lines() -> bool {
    let mut d = diags_new();
    let mut src = ChunkSeq::new[u8]();
    src.push(239);
    src.push(187);
    src.push(191);
    src.push(35);
    src.push(33);
    src.push(120);
    src.push(13);
    src.push(10);
    let marked = lex(in src.as_slice(), inout d);
    let short = "#!".as_bytes();
    let bare = lex_raw(in short, inout d);
    let line = "#!??\n!".as_bytes();
    let skipped = lex(in line, inout d);
    let late = "!#!".as_bytes();
    let mut e = diags_new();
    let ordinary = lex(in late, inout e);
    d.code.len() == 0 && token_kind(in marked, 0) == k_bom()
        && token_kind(in marked, 1) == k_shebang()
        && token_start(in marked, 1) == 3 && token_end(in marked, 1) == 6
        && token_kind(in bare, 0) == k_shebang() && token_end(in bare, 0) == 2
        && token_kind(in bare, 1) == k_eof() && token_kind(in skipped, 0) == k_shebang()
        && token_end(in skipped, 0) == 4 && token_kind(in ordinary, 1) != k_shebang()
}

fn fixed_tokens() -> bool {
    let mut d = diags_new();
    let mut src = ChunkSeq::new[u8]();
    src.push(239);
    src.push(187);
    src.push(191);
    src.push(63);
    src.push(63);
    let marked = lex(in src.as_slice(), inout d);
    let pairs = "!?!".as_bytes();
    let mixed = lex_raw(in pairs, inout d);
    let lone = "?".as_bytes();
    let short = lex(in lone, inout d);
    d.code.len() == 0 && token_kind(in marked, 0) == k_bom()
        && token_end(in marked, 0) == 3 && token_kind(in marked, 1) == k_coalesce()
        && token_start(in marked, 1) == 3 && token_end(in marked, 1) == 5
        && token_kind(in marked, 2) == k_eof()
        && token_kind(in mixed, 0) == k_require_some() && token_end(in mixed, 0) == 2
        && token_kind(in mixed, 1) == k_bang() && token_start(in mixed, 1) == 2
        && token_kind(in mixed, 2) == k_eof() && token_kind(in short, 0) == k_question()
        && token_end(in short, 0) == 1 && token_kind(in short, 1) == k_eof()
}

fn rejects(bytes: u64, rows: u64, errors: u64) -> bool {
    let src = "a".as_bytes();
    let mut d = diags_new();
    let t = lex_with_limits(in src, inout d, bytes, rows, errors);
    t.rejected && !t.limited && t.kind.len() == 0 && t.start.len() == 0
        && t.sym.len() == 0 && d.code.len() == 1 && d.text.len() > 0
}

pub fn main() -> u64 {
    let bytes = hard_source_bytes();
    let rows = hard_tokens();
    let errors = hard_diagnostics();
    if !contextual_growth() || !contextual_tags() || !contextual_boundaries() ||
        !shebang_lines() || !fixed_tokens() || !rejects(bytes +% 1, rows, errors) || !rejects(bytes, rows +% 1, errors)
        || !rejects(bytes, rows, errors +% 1) || !rejects(bytes, 0, errors)
        || !rejects(bytes, rows, 0) || !rejects(0, rows, errors) {
        return 0;
    }
    let src = "a".as_bytes();
    let mut d = diags_new();
    let accepted = lex_with_limits(in src, inout d, bytes, rows, errors);
    let plain = lex(in src, inout d);
    let raw = lex_raw(in src, inout d);
    if accepted.rejected || accepted.limited || token_sym(in accepted, 0) == 0
        || token_kind(in accepted, 1) != k_eof() || d.code.len() != 0
        || token_sym(in plain, 0) != token_sym(in accepted, 0)
        || raw.sym.len() != 0 || token_kind(in raw, 0) != token_kind(in plain, 0) {
        return 0;
    }
    let hash = "#".as_bytes();
    let tick = "`".as_bytes();
    let spec = lex_spec_with_limits(in hash, inout d, 1, 1, 1);
    let sugar = lex_sugar_with_limits(in tick, inout d, 1, 1, 1);
    let sugar_raw = lex_sugar_raw_with_limits(in tick, inout d, 1, 1, 1);
    let mut e = diags_new();
    let core = lex_with_limits(in tick, inout e, 1, 1, 1);
    if d.code.len() == 0 && token_kind(in spec, 0) == k_spec_hash()
        && token_kind(in sugar, 0) == k_backtick() && sugar.sym.len() == 2
        && token_kind(in sugar_raw, 0) == k_backtick() && sugar_raw.sym.len() == 0
        && token_kind(in core, 0) == k_error() && e.code.len() == 1
    { 42 } else { 0 }
}
"##;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_lexer_limit_exits_preserve_columns() {
    const STEM: &str = "lexer-limit-exits";
    const PROBE: &str = r#"
use @vesper/front::diag::{diags_new};
use @vesper/front::lex::{lex_with_limits, lex_sugar_raw_with_limits, token_kind, token_start, token_end, token_sym};
use @vesper/front::kinds::{k_eof, k_error, k_le};

pub fn main() -> u64 {
    let src = "a<=b+%c".as_bytes();
    let mut d = diags_new();
    let n = src.len();
    let rows: u64 = 5;
    let exact = lex_with_limits(in src, inout d, n, rows, 1);
    if exact.limited || exact.rejected || exact.kind.len() != rows +% 1
        || token_kind(in exact, rows) != k_eof() || token_sym(in exact, 2) == 0
        || token_kind(in exact, 1) != k_le() || d.code.len() != 0 {
        return 0;
    }
    let max_tok: u64 = 3;
    let tail = max_tok -% 1;
    let cut = lex_with_limits(in src, inout d, n, max_tok, 1);
    let mut e = diags_new();
    let raw = lex_sugar_raw_with_limits(in src, inout e, n, max_tok, 1);
    let token_limit: u8 = 1;
    if !cut.limited || !raw.limited || cut.limit_kind != token_limit
        || raw.limit_kind != token_limit || cut.rejected || raw.rejected
        || cut.kind.len() != max_tok +% 1 || raw.kind.len() != cut.kind.len()
        || cut.start.len() != cut.kind.len() || raw.start.len() != raw.kind.len()
        || cut.sym.len() != cut.kind.len() || raw.sym.len() != 0
        || token_kind(in cut, tail) != k_error() || token_sym(in cut, tail) != 0
        || token_end(in cut, tail) != n || token_kind(in cut, max_tok) != k_eof()
        || token_start(in cut, tail) != token_start(in exact, tail)
        || d.code.len() != 1 || e.code.len() != 1 {
        return 0;
    }
    for i in 0..cut.kind.len() {
        if token_kind(in raw, i) != token_kind(in cut, i)
            || token_start(in raw, i) != token_start(in cut, i) {
            return 0;
        }
    }
    let errors = "``".as_bytes();
    let mut f = diags_new();
    let bad = lex_with_limits(in errors, inout f, errors.len(), rows, 1);
    let mut g = diags_new();
    let ok = lex_with_limits(in errors, inout g, errors.len(), rows, 2);
    let diagnostic_limit: u8 = 2;
    if bad.limited && !bad.rejected && bad.limit_kind == diagnostic_limit
        && bad.kind.len() == 3 && bad.sym.len() == bad.kind.len()
        && token_kind(in bad, 0) == k_error() && token_kind(in bad, 1) == k_error()
        && token_kind(in bad, 2) == k_eof() && token_start(in bad, 1) == 1
        && token_sym(in bad, 1) == 0 && token_start(in bad, 2) == errors.len()
        && f.code.len() == 1 && !ok.limited && !ok.rejected && g.code.len() == 2
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_ranged_tokens_preserve_dispatch_rows() {
    const STEM: &str = "ranged-tokens";
    const PROBE: &str = r#"
use @vesper/front::recover::{ranged_tokens};
use @vesper/front::parse::{editor_parser, editor_reset, ranged_parser, ranged_reset, token_index, hard_depth};
use @vesper/front::diag::{diags_new};
use @vesper/front::lex::{lex, token_kind, token_start, token_end, token_sym, token_word, max_diagnostics};
use @vesper/front::kinds::{k_eof, k_le, k_wrap_add};
use @vesper/front::words::{w_break};

pub fn main() -> u64 {
    let src = "a +% break <= c".as_bytes();
    let mut d = diags_new();
    let tokens = lex(in src, inout d);
    let first: u64 = 1;
    let last: u64 = 7;
    let span_end = token_end(in tokens, last -% 1);
    let part = ranged_tokens(in tokens, first, last, span_end);
    let plus: u64 = 1;
    let name: u64 = 3;
    let le: u64 = 5;
    let sentinel = last -% first;
    if part.kind.len() != sentinel +% 1 || token_kind(in part, sentinel) != k_eof()
        || token_start(in part, sentinel) != span_end || token_sym(in part, sentinel) != 0
        || token_word(in part, name) != w_break() || token_sym(in part, name) == 0
        || token_kind(in part, plus) != k_wrap_add() || token_kind(in part, le) != k_le() {
        return 0;
    }
    for i in 0..sentinel {
        let j = i +% first;
        if token_kind(in part, i) != token_kind(in tokens, j)
            || token_start(in part, i) != token_start(in tokens, j)
            || token_end(in part, i) != token_end(in tokens, j)
            || token_word(in part, i) != token_word(in tokens, j)
            || token_sym(in part, i) != token_sym(in tokens, j) {
            return 0;
        }
    }
    let syms = tokens.sym_start.len() +% 1;
    let mut editor = editor_parser(in src, syms, max_diagnostics(), hard_depth(), 1);
    editor_reset(inout editor, sink part);
    let mut batch = ranged_parser(in src, syms, hard_depth());
    ranged_reset(inout batch, ranged_tokens(in tokens, first, last, span_end));
    let empty = ranged_tokens(in tokens, first, first, span_end);
    let reversed = ranged_tokens(in tokens, last, first, span_end);
    if editor.editor && !batch.editor
        && token_index(in editor, 0, 0) == plus && token_index(in batch, 0, 0) == plus
        && token_index(in editor, 0, 2) == le && token_index(in batch, 0, 2) == le
        && token_index(in batch, 0, 3) == sentinel
        && empty.kind.len() == 1 && token_kind(in empty, 0) == k_eof()
        && reversed.kind.len() == 1 && token_kind(in reversed, 0) == k_eof()
        && token_start(in reversed, 0) == span_end
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_editor_reset_reindexes_and_restores_scopes() {
    const STEM: &str = "editor-reset";
    const PROBE: &str = r#"
use @vesper/front::parse::{editor_reset, ranged_parser, hard_depth};
use @vesper/front::diag::{diags_new};
use @vesper/front::lex::{lex, tokens_new};
use @vesper/front::util::{u32_at};

pub fn main() -> u64 {
    let src = "fn break() {} test { fn continue() {} } fn loop() {} fn break() {}".as_bytes();
    let mut d = diags_new();
    let tokens = lex(in src, inout d);
    let rows = tokens.kind.len();
    let mut p = ranged_parser(in src, tokens.sym_start.len() +% 1, hard_depth());
    p.ev.push(0);
    p.pos = 1;
    p.halted = true;
    p.rows.try_set(1, 1);
    p.rows_trail.push(1);
    editor_reset(inout p, sink tokens);
    let names: u64 = 2;
    if !p.editor || p.halted || p.pos != 0 || p.ev.len() != 0
        || p.ntok != rows || p.rank.len() != rows +% 1 || p.sig.len() == 0
        || p.rows_trail.len() != 0 || u32_at(in p.rows, 1) != 0
        || p.vals_trail.len() != names {
        return 0;
    }
    let first = widen_u64(u32_at(in p.vals_trail, 0));
    let second = widen_u64(u32_at(in p.vals_trail, 1));
    if first == second || u32_at(in p.vals, first) != 1 || u32_at(in p.vals, second) != 1 {
        return 0;
    }
    let empty = tokens_new(0);
    editor_reset(inout p, sink empty);
    if p.ntok == 0 && p.rank.len() == 1 && p.sig.len() == 0
        && p.vals_trail.len() == 0 && u32_at(in p.vals, first) == 0
        && u32_at(in p.vals, second) == 0
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_infix_grouping_matches_lowering() {
    const STEM: &str = "infix-grouping";
    const START: &str = "fn nested_operator(";
    const END: &str = "fn call_shape(";
    const IMPORTS: &str = r#"
use @vesper/ast::{EX_BINARY, EX_UNARY, expr_at, none};
use @vesper/ast::lower::{lower_source, n32};
use @vesper/front::parse::{precedence, wrapping_place_at};
use @vesper/front::util::{u8_at, w32};
use @vesper/front::kinds::{k_eq, k_wrap_add_eq, k_wrap_mul_eq};
use @vesper-std/intern::{symbol_from_id};
"#;
    const MAIN: &str = r#"
fn infix_acceptance(in source: Str, valid: bool) -> bool {
    let l = lower_source(in source);
    l.p.d.code.is_empty() == valid && (!valid || l.desync == 0)
}

fn place_probe(in src: Str, valid: bool) -> bool {
    let l = lower_source(in src);
    let start: u64 = "fn f() { ".as_bytes().len();
    for op in 0..l.p.ntok {
        if u8_at(in l.p.t.kind, op) == k_wrap_add_eq() {
            let end = w32(in l.p.t.start, op);
            return wrapping_place_at(in l.p, op, start) == valid
                && !wrapping_place_at(in l.p, op, end)
                && !wrapping_place_at(in l.p, 0, start);
        }
    }
    false
}

pub fn main() -> u64 {
    let table_size: u64 = 128;
    let kind_count: u64 = 256;
    let assign: u64 = 1;
    if precedence(k_eq()) != assign || precedence(k_wrap_mul_eq()) != assign
        || precedence(wrapping_u8(table_size -% 1)) != 0 {
        return 0;
    }
    for raw in table_size..kind_count {
        if precedence(wrapping_u8(raw)) != 0 { return 0; }
    }
    if infix_acceptance(in "fn f() { x +% }", false)
        && infix_acceptance(in "fn f() { x +%= y +% z }", true)
        && infix_acceptance(in "fn f() { value.count *%= x /* gap */ +% y }", true)
        && infix_acceptance(in "fn f() { f() +%= x }", false)
        && infix_acceptance(in "fn f() { x = y = z }", true)
        && infix_acceptance(in "fn f() { x ?? y ?? z }", true)
        && infix_acceptance(in "fn f() { x !? y ?? z }", true)
        && infix_acceptance(in "fn f() { x ?? }", false)
        && infix_acceptance(in "fn f() { x as| i128 as? usize as% u8 }", true)
        && infix_acceptance(in "fn f() { x as? f64 }", false)
        && infix_acceptance(in "fn f() { x as| }", false)
        && infix_acceptance(in "fn f() { x as % i32 }", false)
        && infix_acceptance(in "fn f() { x as? /* target */ i8 + y as| u128 }", true)
        && infix_acceptance(in "fn f() { x as% Bad +% y }", false)
        && infix_acceptance(in "fn f() { x as% }", false)
        && infix_acceptance(in "fn f() { x :> u64 as% u8 +% y }", true)
        && infix_acceptance(in "fn f() { -1 +% -x +% ~y +% *z }", true)
        && infix_acceptance(in "fn f() { !x == !y }", true)
        && infix_acceptance(in "fn f() { x +% ~ }", false)
        && place_probe(in "fn f() { x +%= y }", true)
        && place_probe(in "fn f() { self.value /* gap */ .count +%= y }", true)
        && place_probe(in "fn f() { state.linear +%= y }", true)
        && place_probe(in "fn f() { value.self +%= y }", false)
        && place_probe(in "fn f() { f() +%= y }", false)
        && place_probe(in "fn f() { x[0] +%= y }", false)
        && place_probe(in "fn f() { value. +%= y }", false)
        && place_probe(in "fn f() { X +%= y }", false)
        && test_binary_grouping() && test_cast_operand()
        && test_binary_children()
        && nested_operator(in "fn f() { x +% y * z }", in "+%", in "*", false)
        && nested_operator(in "fn f() { x * y +% z }", in "+%", in "*", true)
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let source =
            std::fs::read_to_string(repo().join("packages/vesper-ast/src/lower.ves")).unwrap();
        let (_, body) = source.split_once(START).unwrap();
        let (tests, _) = body.split_once(END).unwrap();
        let probe = format!("{IMPORTS}{START}{tests}\n{MAIN}");
        let package = manifest(STEM, &["intern"], &["ast", "front"]);
        let component = build(STEM, &package, &probe).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_parser_restores_depth_across_expression_entries() {
    const STEM: &str = "expression-depth";
    const PROBE: &str = r#"
use @vesper/front::parse::{hard_depth, parse_tokens, parse_surface_tokens};
use @vesper/front::diag::{diags_new, limit_message, limit_message_observed};
use @vesper/front::lex::{lex, max_diagnostics};
use @vesper/front::util::{byte, u8_at, w32};

const LIMIT_CODE: u8 = 3;
const DEPTH_KIND: u64 = 3;

fn bounded(in src: Slice[u8], surface: bool) -> bool {
    let mut reached = false;
    let diagnostic_cap = max_diagnostics();
    let probe_depths: u64 = 32;
    for depth in 0..probe_depths {
        let mut d = diags_new();
        let t = lex(in src, inout d);
        let p = if surface {
            parse_surface_tokens(in src, sink t, sink d, diagnostic_cap, depth, false)
        } else {
            parse_tokens(in src, sink t, sink d, diagnostic_cap, depth)
        };
        if p.depth != 0 || p.no_struct || p.pos +% 1 != p.ntok {
            return false;
        }
        if p.halted {
            if reached || p.halt_kind != DEPTH_KIND || p.d.code.len() != 1
                || u8_at(in p.d.code, 0) != LIMIT_CODE {
                return false;
            }
        } else {
            if depth == 0 || p.d.code.len() != 0 {
                return false;
            }
            reached = true;
        }
    }
    reached
}

fn message_bytes(in actual: ChunkSeq[u8], in expected: Str) -> bool {
    let bytes = expected.as_bytes();
    if actual.len() != bytes.len() { return false; }
    for i in 0..bytes.len() {
        if u8_at(in actual, i) != byte(in bytes, i) { return false; }
    }
    true
}

fn limit_messages() -> bool {
    let mut m = ChunkSeq::new[u8]();
    let max: u64 = 18446744073709551615;
    let source_bytes: u64 = 0;
    let tokens: u64 = 1;
    let configuration: u64 = 4;
    limit_message_observed(inout m, source_bytes, 9, 10, 0);
    if !message_bytes(in m, in "SourceBytes limit 9; observed 10; retained 0 bytes") { return false; }
    m.clear();
    limit_message_observed(inout m, tokens, max, 101, 99);
    if !message_bytes(in m, in "Tokens limit 18446744073709551615; observed 101; retained 99 bytes") {
        return false;
    }
    m.clear();
    limit_message(inout m, DEPTH_KIND, max, 1);
    if !message_bytes(in m, in "Depth limit 18446744073709551615; observed 0; retained 1 bytes") {
        return false;
    }
    m.clear();
    m.extend(in "prefix: ".as_bytes());
    limit_message_observed(inout m, configuration, 10, 11, 100);
    message_bytes(in m, in "prefix: Configuration limit 10; observed 11; retained 100 bytes")
}

fn cast_error(cap: u64) -> bool {
    let src = "fn f() { x as% /*é*/ Bad }".as_bytes();
    let cast_start: u64 = 22;
    let cast_end: u64 = 25;
    let syntax_code: u8 = 2;
    let diag_kind: u64 = 2;
    let mut d = diags_new();
    let t = lex(in src, inout d);
    let p = parse_tokens(in src, sink t, sink d, cap, hard_depth());
    if p.depth != 0 || p.pos +% 1 != p.ntok || p.d.code.len() != 1
        || w32(in p.d.start, 0) != cast_start || w32(in p.d.at, 0) != 0 {
        return false;
    }
    if cap == 0 {
        return p.halted && p.halt_kind == diag_kind && u8_at(in p.d.code, 0) == LIMIT_CODE
            && w32(in p.d.end, 0) == cast_start
            && message_bytes(in p.d.text, in "Diagnostics limit 0; observed 1; retained 27 bytes");
    }
    !p.halted && u8_at(in p.d.code, 0) == syntax_code && w32(in p.d.end, 0) == cast_end
        && message_bytes(in p.d.text, in "expected a numeric cast target type")
}

pub fn main() -> u64 {
    let op = "fn f() { if x <= y { a[0] +% g[T](x) } else { (y +% x) } }".as_bytes();
    let nested = "fn f() { match value { Some(x) => outer[Box[T]](x), None => 0 } }".as_bytes();
    let mixed = "fn f() { x[?i] = y :> u64 +% z as% u8; p.count +%= a ?? b ?? c }".as_bytes();
    let unary = "fn f() { !x == !y; -1 +% -x +% ~y +% *z }".as_bytes();
    if limit_messages() && cast_error(0) && cast_error(1) && cast_error(max_diagnostics())
        && bounded(in unary, false) && bounded(in unary, true)
        && bounded(in mixed, false) && bounded(in mixed, true)
        && bounded(in op, false) && bounded(in op, true)
        && bounded(in nested, false) && bounded(in nested, true)
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_recovery_events_stop_before_eof() {
    const STEM: &str = "recovery-events";
    const PROBE: &str = r#"
use @vesper/front::{P};
use @vesper/front::parse::{hard_depth, parse_tokens, parse_surface_tokens};
use @vesper/front::diag::{diags_new, diag_push, diag_related};
use @vesper/front::lex::{tokens_new, lex, lex_with_limits, max_diagnostics};
use @vesper/front::tree::{Event, NodeKind};
use @vesper/front::util::{u8_at, u32_at, narrow};

fn ordered(in p: P, expected: u64) -> bool {
    let mut next: u64 = 0;
    for i in 0..p.ev.len() {
        let e = u32_at(in p.ev, i);
        if e < Event::NodeStartBase {
            if e != narrow(next) {
                return false;
            }
            next = next +% 1;
        }
    }
    next == expected && p.pos == expected
}

fn flat(in p: P, expected: u64) -> bool {
    let markers: u64 = 2;
    p.t.limited && p.ev.len() == expected +% markers
        && u32_at(in p.ev, 0) == Event::NodeStartBase +% NodeKind::Module
        && u32_at(in p.ev, expected +% 1) == Event::NodeFinish
        && ordered(in p, expected)
}

pub fn main() -> u64 {
    let diagnostics = max_diagnostics();
    let depth = hard_depth();
    let src = "fn f() { 1 }".as_bytes();
    let limit: u64 = 3;
    let mut d = diags_new();
    let t = lex_with_limits(in src, inout d, src.len(), limit, diagnostics);
    let core = parse_tokens(in src, sink t, sink d, diagnostics, depth);
    let mut ds = diags_new();
    let ts = lex_with_limits(in src, inout ds, src.len(), limit, diagnostics);
    let surface = parse_surface_tokens(in src, sink ts, sink ds, diagnostics, depth, true);
    let mut df = diags_new();
    let tf = lex(in src, inout df);
    let full = parse_tokens(in src, sink tf, sink df, diagnostics, 0);
    let mut db = diags_new();
    let tb = lex(in src, inout db);
    let cap: u64 = 2;
    let initial: u8 = 1;
    let limit_code: u8 = 3;
    let depth_limit: u64 = 3;
    let kept = "A".as_bytes();
    let replaced = "BC".as_bytes();
    diag_push(inout db, initial, 0, 1, in kept);
    diag_related(inout db, 0, 1, in kept);
    diag_push(inout db, initial, 1, 2, in replaced);
    diag_related(inout db, 1, 2, in replaced);
    diag_related(inout db, 2, 3, in replaced);
    let over = parse_tokens(in src, sink tb, sink db, cap, 0);
    let mut dn = diags_new();
    let tn = lex(in src, inout dn);
    let normal = parse_tokens(in src, sink tn, sink dn, cap, depth);
    let empty = "".as_bytes();
    let mut de = diags_new();
    let mut te = lex(in empty, inout de);
    te.limited = true;
    let eof = parse_tokens(in empty, sink te, sink de, diagnostics, depth);
    let mut missing = tokens_new(0);
    missing.limited = true;
    let mut dm = diags_new();
    let absent = parse_surface_tokens(in empty, sink missing, sink dm, diagnostics, depth, false);
    if flat(in core, limit) && flat(in surface, limit)
        && full.halted && ordered(in full, full.ntok -% 1)
        && full.halt_kind == depth_limit && full.d.code.len() == 1
        && u8_at(in full.d.code, 0) == limit_code
        && over.halted && over.halt_kind == depth_limit && ordered(in over, over.ntok -% 1)
        && over.d.code.len() == cap && u8_at(in over.d.code, 0) == initial
        && u8_at(in over.d.code, 1) == limit_code && u32_at(in over.d.at, 1) == narrow(kept.len())
        && over.d.labels.len() == 1 && over.d.label_text.len() == kept.len()
        && !normal.halted && normal.d.code.len() == 0 && ordered(in normal, normal.ntok -% 1)
        && flat(in eof, 0) && flat(in absent, 0)
    { 42 } else { 0 }
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["front"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_bracket_predictions_match_lowering() {
    const STEM: &str = "bracket-predictions";
    const START: &str = "fn call_shape(";
    const END: &str = "fn test_reap_and_escrow_lower_without_losing_the_pass(";
    const IMPORTS: &str = r#"
use @vesper/ast::{EX_NAME, EX_CALL, expr_at, list_len};
use @vesper/ast::lower::{lower_source, n32};
use @vesper/ast::generators::{EX_INDEX};
"#;
    with_large_stack(|| {
        let source =
            std::fs::read_to_string(repo().join("packages/vesper-ast/src/lower.ves")).unwrap();
        let (_, body) = source.split_once(START).unwrap();
        let (tests, _) = body.split_once(END).unwrap();
        let probe = format!(
            "{IMPORTS}{START}{tests}\npub fn main() -> u64 {{ if test_bracket_predictions() {{ {PROBE_OK} }} else {{ 0 }} }}"
        );
        let package = manifest(STEM, &[], &["ast"]);
        let component = build(STEM, &package, &probe).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_modal_dispatch_handles_missing_dangling_and_shadowed_rows() {
    const STEM: &str = "modal-rows";
    const PROBE: &str = r#"
use @vesper/ast::{FnNode, ItemNode, none};
use @vesper/check-diagnostics::modal_rows::{binding_alias, end_locals, name_target, push_local, record_alias};
use @vesper/check-diagnostics::modal_transfer::{ITEM_FUNCTION};
use @vesper/check-diagnostics::modal_state::{Local, plain};

fn binding(name: u32) -> Local {
    Local { name, value: plain(0), ghost: false, borrowed: false, immutable_alias: none() }
}

pub fn main() -> u64 {
    let mut locals = ChunkSeq::new[Local]();
    let mut order = ChunkSeq::new[u32]();
    let mut items = ChunkSeq::new[ItemNode]();
    let mut functions = ChunkSeq::new[FnNode]();
    let key: u32 = 13;
    let other: u32 = 14;
    let (empty, unknown) = name_target(in locals, in order, in items, in functions, key, none());
    if empty != 0 || unknown != none() { return 1; }
    let row = FnNode {
        name: key, fip: false, generics: none(), params: none(), result: none(),
        effects: none(), body: none(), start: 0, end: 0
    };
    functions.push(row);
    functions.push(row);
    items.push(ItemNode { kind: ITEM_FUNCTION, node: 0 });
    items.push(ItemNode { kind: ITEM_FUNCTION, node: 1 });
    items.push(ItemNode { kind: ITEM_FUNCTION, node: none() });
    items.push(ItemNode { kind: 0, node: 0 });
    order.push(none());
    order.push(2);
    order.push(3);
    let (miss, bad) = name_target(in locals, in order, in items, in functions, key, none());
    if miss != 0 || bad != none() { return 2; }
    order.push(1);
    order.push(0);
    locals.push(binding(other));
    let (end, free) = name_target(in locals, in order, in items, in functions, key, none());
    if end != locals.len() || free != 1 { return 3; }
    locals.push(binding(key));
    locals.push(binding(key));
    locals.push(binding(other));
    let (inner, masked) = name_target(in locals, in order, in items, in functions, key, none());
    if inner != 2 || masked != none() { return 4; }
    locals.pop();
    locals.pop();
    let (outer, hidden) = name_target(in locals, in order, in items, in functions, key, none());
    if outer != 1 || hidden != none() { return 5; }
    if binding_alias(in locals, unknown, other) != other { return 6; }
    record_alias(inout locals, outer, other, none());
    let mark = locals.len();
    record_alias(inout locals, mark, key, none());
    if locals.len() != mark || binding_alias(in locals, key, none()) != other { return 7; }
    push_local(inout locals, key, plain(0), true, false, none());
    if binding_alias(in locals, key, other) != none() { return 8; }
    record_alias(inout locals, mark, key, none());
    record_alias(inout locals, mark, none(), none());
    if binding_alias(in locals, key, other) != key { return 9; }
    end_locals(inout locals, mark);
    if binding_alias(in locals, key, none()) != other { return 10; }
    end_locals(inout locals, outer);
    let (restored, first) = name_target(in locals, in order, in items, in functions, key, none());
    if restored != outer || first != free { return 11; }
    42
}
"#;
    with_large_stack(|| {
        let package = manifest(STEM, &[], &["ast", "check-diagnostics"]);
        let component = build(STEM, &package, PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_modal_lexical_and_signature_crossings() {
    const STEM: &str = "modal-signatures";
    const LOCAL: &str = r#"
fn useit(n: u64 @ pinned) -> u64 { 1 }
fn narrow(n: u64 @ portable) -> u64 { 0 }
fn broad(n: u64 @ pinned) -> u64 { 42 }
fn call(x: u64 @ pinned) -> u64 {
    let useit = narrow;
    { let useit = broad; useit(x) }
}
pub fn main() -> u64 { call(1) }
"#;
    const BROAD: &str = r#"
fn accept(n: u64, m: u64 @ pinned) -> u64 { 42 }
fn get() -> copy fn(u64, u64) -> u64 { accept }
pub fn main() -> u64 { let f = get(); f(1, 2) }
"#;
    with_large_stack(|| {
        // Skip the unrelated newest binding before choosing the inner useit.
        let middle = LOCAL.replace("broad; useit(x)", "broad; let other = narrow; useit(x)");
        for src in [LOCAL, BROAD, &middle] {
            let component = build_std(STEM, &[], src);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        }
        for src in [
            middle.replace("broad; let other = narrow", "narrow; let other = broad"),
            LOCAL.replace(
                "{ let useit = broad; useit(x) }",
                "{ let useit = broad; }; useit(x)",
            ),
            BROAD
                .replace("m: u64 @ pinned", "m: u64")
                .replace("fn(u64, u64)", "fn(u64, u64 @ pinned)"),
            BROAD.replace("-> u64 { 42 }", "-> u64 @ pinned { 42 }"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(MODE_MISMATCH), "{src}: {error}");
        }
    });
}

#[test]
fn stage2_modal_package_crossings_follow_free_functions() {
    const STEM: &str = "modal-package-calls";
    const CALL: &str = r#"
fn call(in x: u64 @ pinned) -> u64 { useit(in x) }
pub fn main() -> u64 { let n = 1; call(in n) }
"#;
    const PORTABLE: &str = "pub fn useit(in n: u64 @ portable) -> u64 { 42 }";
    const PINNED: &str = "pub fn useit(in n: u64 @ pinned) -> u64 { 42 }";
    const METHOD: &str = r#"
copy struct Pair { n: u64 }
impl Pair { fn useit(in n: u64 @ pinned) -> u64 { 1 } }
"#;
    with_large_stack(|| {
        // An impl method in the function arena must neither hide a
        // mismatch nor impose its own contract on an unrelated call.
        let shadow = format!("{METHOD}\n{PORTABLE}\n{CALL}");
        for src in [
            format!("{PORTABLE}\n{CALL}"),
            shadow.clone(),
            shadow
                .replace("pinned", "contended")
                .replace("portable", "uncontended"),
        ] {
            let error = build(STEM, &manifest(STEM, &[], &[]), &src).unwrap_err();
            assert!(error.contains(MODE_MISMATCH), "{src}: {error}");
        }
        let unrelated = METHOD.replace("pinned", "portable");
        let src = format!("{unrelated}\n{PINNED}\n{CALL}");
        let component = build_std(STEM, &[], &src);
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);

        // Resolve the same crossing after module assembly renames the callee.
        let dir = fresh(STEM);
        let src = format!("use self::library::{{useit}};\n{CALL}");
        write_probe(&dir.join("wrap"), &manifest(STEM, &[], &[]), &src);
        let library = dir.join("wrap/src/library.ves");
        std::fs::write(&library, PORTABLE).unwrap();
        let error = build_dir(&dir).unwrap_err();
        assert!(error.contains(MODE_MISMATCH), "{error}");
        std::fs::write(library, PINNED).unwrap();
        let component = build_dir(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_package_fields_follow_renamed_owner_bounds() {
    const STEM: &str = "package-field-modes";
    const LIB: &str = r#"
use self::payload::{Payload};
type Local = Payload;
copy + portable struct Wrapper { x: Local }
pub fn main() -> u64 { 42 }
"#;
    with_large_stack(|| {
        let dir = fresh(STEM);
        write_probe(&dir.join("wrap"), &manifest(STEM, &[], &[]), LIB);
        let path = dir.join("wrap/src/payload.ves");
        std::fs::write(&path, "pub copy + pinned struct Payload { n: u64 }").unwrap();
        let error = build_dir(&dir).unwrap_err();
        assert!(error.contains(FIELD_MODE_ERROR), "{error}");
        std::fs::write(path, "pub copy + portable struct Payload { n: u64 }").unwrap();
        let component = build_dir(&dir).unwrap();
        std::fs::remove_dir_all(dir).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
    });
}

#[test]
fn stage2_checks_ghost_obligations_before_erasure() {
    const GHOST: &str = "E1597";
    with_large_stack(|| {
        for (stem, declaration, body, code) in [
            ("ghost-type", "", "let ghost x: u64 = true; 42", "E0200"),
            ("ghost-name", "", "let ghost x: u64 = missing; 42", "E0201"),
            ("ghost-leak", "", "let ghost x: u64 = 42; x", GHOST),
            (
                "ghost-branch",
                "",
                "let @0 x = true; if x { 42 } else { 0 }",
                GHOST,
            ),
            (
                "ghost-overflow",
                "",
                "let @0 x: u64 = 18446744073709551615 + 1; 42",
                GHOST,
            ),
            ("ghost-partial", "", "let @0 x: u64 = 3 / 0; 42", GHOST),
            (
                "ghost-recursion",
                "fn f() -> u64 { f() }",
                "let @0 x = f(); 42",
                GHOST,
            ),
            (
                "ghost-shadow-closure",
                "fn rec() -> u64 { rec() }",
                "let wrapping_add = || rec(); let @0 x = wrapping_add(); 42",
                GHOST,
            ),
            (
                "ghost-shadow-intrinsic-param",
                "fn rec() -> u64 { rec() } fn invoke(wrapping_add: copy fn() -> u64) -> u64 { wrapping_add() }",
                "let @0 x = invoke(rec); 42",
                GHOST,
            ),
            (
                "ghost-shadow-helper-param",
                "fn rec() -> u64 { rec() } fn helper() -> u64 { 7 } fn invoke(helper: copy fn() -> u64) -> u64 { helper() }",
                "let @0 x = invoke(rec); 42",
                GHOST,
            ),
            (
                "ghost-shadow-helper-alias",
                "fn rec() -> u64 { rec() } fn helper() -> u64 { 7 } fn invoke() -> u64 { let helper = rec; helper() }",
                "let @0 x = invoke(); 42",
                GHOST,
            ),
            (
                "ghost-mutual-recursion",
                "fn a() -> u64 { b() } fn b() -> u64 { a() }",
                "let @0 x = a(); 42",
                GHOST,
            ),
            (
                "ghost-mutable-alias",
                "fn helper() -> u64 { 7 } fn invoke() -> u64 { let mut f = helper; f() }",
                "let @0 x = invoke(); 42",
                GHOST,
            ),
            (
                "ghost-shadow-intrinsic-alias",
                "fn helper() -> u64 { 7 } fn rec() -> u64 { rec() } fn invoke() -> u64 { let wrapping_add = rec; wrapping_add() }",
                "let @0 x = invoke(); 42",
                GHOST,
            ),
            (
                "ghost-linear-loss",
                "@0 linear struct T { n: u64 }",
                "let @0 t = T { n: 42 }; 42",
                "E0302",
            ),
        ] {
            let source = format!("{declaration}\npub fn main() -> u64 {{ {body} }}");
            let error = build(stem, &manifest(stem, &[], &[]), &source).unwrap_err();
            assert!(
                error.contains("stage=typecheck") && error.contains(code),
                "{stem}: {error}"
            );
        }
    });
}

#[test]
fn stage2_ghost_evidence_leaves_identical_executable_bytes() {
    const STEM: &str = "ghost-evidence";
    with_large_stack(|| {
        let erased = build_std(STEM, &[], "pub fn main() -> u64 { 42 }");
        assert_eq!(run(&erased, &Ctx::default()).unwrap(), PROBE_OK);
        for source in [
            "pub fn main() -> u64 { let ghost x: u64 = 999; 42 }",
            "pub fn main() -> u64 { let @0 x = invoke(); 42 } fn invoke() -> u64 { wrapping_add(ok(),ok()) } fn ok() -> u64 { 7 }",
            "fn helper() -> u64 { 7 } pub fn main() -> u64 { let @0 f = helper; let @0 g = f; let @0 x = g(); 42 }",
            "fn helper() -> u64 { 7 } fn invoke() -> u64 { let f = helper; let g = f; g() } pub fn main() -> u64 { let @0 x = invoke(); 42 }",
            "fn helper() -> u64 { 7 } fn invoke() -> u64 { let rec = helper; rec() } fn rec() -> u64 { rec() } pub fn main() -> u64 { let @0 x = invoke(); 42 }",
            "pub fn main() -> u64 { let @0 x = wrapping_add(40u64, 2u64); 42 }",
            "pub fn main() -> u64 { let @0 x: u64 = 18446744073709551615 +% 1; 42 }",
            "fn f(x: u64) -> @0 u64 { x } pub fn main() -> u64 { let @0 x = f(0); 42 }",
            "@0 linear struct T { n: u64 } pub fn main() -> u64 { let @0 t = T { n: 41 }; let @0 T { n } = t; 42 }",
        ] {
            let component = build_std(STEM, &[], source);
            assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
            assert!(
                component == erased,
                "ghost evidence changed code for {source}"
            );
        }
    });
}

#[test]
fn stage2_ghost_projection_uses_resolved_package_declarations() {
    const STEM: &str = "package-ghosts";
    const LIB: &str = r#"
use self::proof::{T, value};
pub fn main() -> u64 {
    let t = T { x: 41, y: 42 };
    value(@0 1, t.y)
}
"#;
    const PROOF: &str = r#"
pub copy struct T { pub ghost x: u64, pub y: u64 }
pub fn value(@0 x: u64, y: u64) -> u64 { y }
"#;
    with_large_stack(|| {
        let dir = fresh(STEM);
        let package = dir.join("wrap");
        write_probe(&package, &manifest(STEM, &[], &[]), LIB);
        std::fs::write(package.join("src/proof.ves"), PROOF).unwrap();
        let component = build_dir(&dir).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), PROBE_OK);
        for (source, code) in [
            (LIB.replace("t.y", "t.x"), "E1597"),
            (LIB.replace("value", "missing"), "E0111"),
            (LIB.replace("@0 1", "@0 true"), "E0200"),
        ] {
            std::fs::write(package.join("src/lib.ves"), &source).unwrap();
            let error = build_dir(&dir).unwrap_err();
            assert!(error.contains(code), "{source}: {error}");
        }
        std::fs::remove_dir_all(dir).unwrap();
    });
}

#[test]
fn stage2_modal_graph_transfer_uses_source_declarations() {
    const PROBE: &str = r#"
use @vesper/ast::lower::{lower_source};
use @vesper/check-diagnostics::modal_graph::{graph_of};
use @vesper/check-diagnostics::modal_types::{defaults, conflict, mentions};
use @vesper/check-diagnostics::index_binders::{generic_name};
use @vesper/check-diagnostics::unknown_types::{fn_node};
use @vesper/ast::{none};
use @vesper/check-diagnostics::modes_4axis::{EXTERNAL, OWNED};
use @vesper/check-diagnostics::gate_diagnostic::{GateDiagnostic, gate_code};
use @vesper/front::parse::{
    MODE_PINNED_BIT, MODE_CONTENDED_BIT, MODE_COPY_BIT, MODE_LINEAR_BIT, MODE_UNORDERED_BIT
};
const FIELD_ERROR: Str = "E0105";

fn exposed(in src: Str, expected: bool) -> bool {
    let a = lower_source(in src).ast;
    let f = fn_node(in a, 0);
    let key = generic_name(in a, f.generics, 0);
    key != none() && f.result != none() && mentions(in a, f.result, key) == expected
}

fn rejected(in src: Str) -> bool {
    let a = lower_source(in src).ast;
    let mut err: Option[GateDiagnostic] = None;
    let _ = graph_of(in a, inout err);
    match err {
        Some(d) => gate_code(d.reason) == FIELD_ERROR,
        _ => false,
    }
}

fn bits(in src: Str, i: u64, expected: u64) -> bool {
    let a = lower_source(in src).ast;
    let mut err: Option[GateDiagnostic] = None;
    let g = graph_of(in a, inout err);
    match err {
        Some(_) => false,
        None => g.try_get(i).unwrap_or(0) == expected && i < g.len(),
    }
}

pub fn main() -> u64 {
    if !bits("copy + pinned struct Leaf {}", 0, MODE_PINNED_BIT | EXTERNAL) {
        return 1;
    }
    if !bits("copy + pinned struct Leaf { n: u64 }", 0, MODE_PINNED_BIT) {
        return 2;
    }
    if !bits(
        "copy + pinned struct G { n: u64 } copy + contended struct H { n: u64 } copy enum Both { Empty, A(G), B(H) }",
        2,
        MODE_PINNED_BIT | MODE_CONTENDED_BIT
    ) {
        return 3;
    }
    if !bits(
        "copy + pinned struct G { n: u64 } type A = B; type B = G; copy struct W { item: A }",
        1,
        MODE_PINNED_BIT | EXTERNAL
    ) {
        return 4;
    }
    if !bits(
        "copy + pinned struct G { n: u64 } type A[G] = Option[G]; copy struct W { item: A[u64] }",
        1,
        EXTERNAL
    ) {
        return 5;
    }
    if !bits("copy + pinned struct G { n: u64 } copy struct W { item: Capsule[G] }", 1, OWNED) {
        return 6;
    }
    if !rejected(
        "copy + pinned struct G { n: u64 } copy struct Catch { item: Option[G @ portable] }"
    ) {
        return 7;
    }
    if !rejected(
        "linear + lifo struct G { n: u64 } type A = B; type B = G; linear struct W { item: A }"
    ) {
        return 8;
    }
    if !rejected(
        "copy + contended struct G { n: u64 } type A = B; type B = G; copy + uncontended struct W { item: A }"
    ) {
        return 9;
    }
    if conflict(MODE_PINNED_BIT, defaults(MODE_PINNED_BIT))
        || !conflict(MODE_CONTENDED_BIT, defaults(MODE_PINNED_BIT))
    {
        return 10;
    }
    if defaults(MODE_PINNED_BIT | MODE_CONTENDED_BIT) != MODE_UNORDERED_BIT {
        return 11;
    }
    if !bits("type A = B; type B = A;", 0, EXTERNAL) {
        return 12;
    }
    if !bits("copy struct W { item: RegionRef[u64] }", 0, EXTERNAL | MODE_PINNED_BIT) {
        return 13;
    }
    if !conflict(0, MODE_COPY_BIT | MODE_LINEAR_BIT) {
        return 14;
    }
    if !exposed("fn f[T](x: T) -> T { x }", true) {
        return 15;
    }
    if !exposed("fn f[T](x: T) -> (u64, Option[T], T) { x }", true) {
        return 16;
    }
    if !exposed("fn f[T](x: T) -> (Option[u64], Capsule[T]) { x }", false) {
        return 17;
    }
    if !exposed("fn f[T](x: T) -> fn(T) -> T { x }", false) {
        return 18;
    }
    if !exposed("fn f[T](x: T) -> Option[(u64, Option[T @ portable])] { x }", true) {
        return 19;
    }
    if !exposed("fn f[T](x: T) -> u64 { x }", false) {
        return 20;
    }
    0
}
"#;
    with_large_stack(|| {
        let stem = "modal-graph-transfer";
        let packages = ["ast", "check-diagnostics", "front"];
        let component = build(stem, &manifest(stem, &[], &packages), PROBE).unwrap();
        assert_eq!(run(&component, &Ctx::default()).unwrap(), 0);
    });
}
