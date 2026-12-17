//! Chapter 2 Conformance Test Suite (`GRAM-01..06`, exclusive `..` range patterns,
//! `ScriptFile` BOM/shebang boundaries, and §2.1–2.3 surface syntax & negative cases).

use std::fs;
use std::path::Path;
use vesper_syntax::ast::{ExprKind, Item, Pattern, PatternKind, Statement};
use vesper_syntax::lexer::{self, TokenKind as K};
use vesper_syntax::ll2_grammar::{START_SYMBOL, normative_ll2_grammar};
use vesper_syntax::parser::{self, Parse, ParseLimits};

fn parse_ok(source: &str) -> Parse {
    let parsed = parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "expected 0 diagnostics for:\n{source}\ngot: {:?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch"
    );
    parsed
}

fn parse_err(source: &str) {
    let parsed = parser::parse(source);
    assert!(
        !parsed.diagnostics.is_empty(),
        "expected parse/lex diagnostic for:\n{source}"
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch on recovery"
    );
}

fn parse_surface_ok(source: &str) -> Parse {
    let parsed = parser::parse_surface_cst(source, ParseLimits::default(), true)
        .expect("surface parse should stay within default limits");
    assert!(
        parsed.diagnostics.is_empty(),
        "expected 0 surface diagnostics for:\n{source}\ngot: {:?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless surface CST round-trip mismatch"
    );
    parsed
}

fn parse_surface_err(source: &str) {
    let parsed = parser::parse_surface_cst(source, ParseLimits::default(), true)
        .expect("surface parse should stay within default limits");
    assert!(
        !parsed.diagnostics.is_empty(),
        "expected surface diagnostic for:\n{source}"
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless surface CST round-trip mismatch on recovery"
    );
}

fn collect_range_patterns<'a>(pat: &'a Pattern, out: &mut Vec<&'a Pattern>) {
    match &pat.kind {
        PatternKind::Range { .. } => out.push(pat),
        PatternKind::Tuple(items) => {
            for item in items {
                collect_range_patterns(item, out);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, field) in fields {
                collect_range_patterns(field, out);
            }
        }
        PatternKind::Wild | PatternKind::Bind(_) | PatternKind::Literal(_) => {}
    }
}

fn first_match_ranges(parsed: &Parse) -> Vec<(bool, String)> {
    let Some(Item::Function(func)) = parsed.module.items.first() else {
        panic!("expected first item to be a function");
    };
    let body = func.body.as_ref().expect("expected function body");
    let ExprKind::Block { tail, statements } = &body.kind else {
        panic!("expected block body");
    };
    let match_expr = tail
        .as_deref()
        .or_else(|| {
            statements.iter().find_map(|s| match s {
                Statement::Expr(e) => Some(e),
                _ => None,
            })
        })
        .expect("expected match expression");
    let ExprKind::Match { arms, .. } = &match_expr.kind else {
        panic!("expected match expression, got {:?}", match_expr.kind);
    };
    let mut found = Vec::new();
    for (pattern, _) in arms {
        let mut ranges = Vec::new();
        collect_range_patterns(pattern, &mut ranges);
        for range in ranges {
            if let PatternKind::Range {
                first,
                last,
                inclusive,
            } = &range.kind
            {
                found.push((*inclusive, format!("{:?}..{:?}", first.kind, last.kind)));
            }
        }
    }
    found
}

#[test]
fn group01_exclusive_and_inclusive_range_patterns() {
    let src = r#"
const LOW: i64 = 10;
const HIGH: i64 = 20;

fn classify(x: i64) -> i64 {
    match x {
        0..10 => 1,
        10..=20 => 2,
        -128i8..127i8 => 3,
        -10..=-1 => 4,
        -9223372036854775808..0 => 5,
        LOW..HIGH => 6,
        LOW..=HIGH => 7,
        0..10 | 20..=30 => 8,
        0..100 if x > 5 => 9,
        _ => 0,
    }
}
"#;
    let parsed = parse_ok(src);
    let func = parsed
        .module
        .items
        .iter()
        .find_map(|item| match item {
            Item::Function(f) if f.name == "classify" => Some(f),
            _ => None,
        })
        .expect("expected classify function");
    let body = func.body.as_ref().expect("body");
    let ExprKind::Block { tail, .. } = &body.kind else {
        panic!("expected block");
    };
    let ExprKind::Match { arms, .. } = &tail.as_deref().expect("tail").kind else {
        panic!("expected match");
    };
    let mut flags = Vec::new();
    for (pattern, _) in arms {
        let mut ranges = Vec::new();
        collect_range_patterns(pattern, &mut ranges);
        for r in ranges {
            if let PatternKind::Range { inclusive, .. } = r.kind {
                flags.push(inclusive);
            }
        }
    }
    assert_eq!(
        flags,
        vec![
            false, true, false, true, false, false, true, false, true, false
        ]
    );

    // Character, byte, nested tuple/constructor, and u8::MAX boundaries.
    let nested = r#"
fn nested(p: (u8, u32), opt: Option[u8]) -> i64 {
    match p {
        (b'0'..b'9', 'a'..'z') => 1,
        (0u8..255u8, 'λ'..='ω') => 2,
        (0u8..=255u8, _) => 3,
        _ => match opt {
            Option::Some(b'a'..b'z') => 4,
            Option::Some(b'0'..=b'9') => 5,
            _ => 0,
        },
    }
}
"#;
    let nested_parsed = parse_ok(nested);
    let nested_ranges = first_match_ranges(&nested_parsed);
    assert_eq!(
        nested_ranges
            .iter()
            .map(|(inc, _)| *inc)
            .collect::<Vec<_>>(),
        vec![false, false, false, true, true]
    );

    // Struct pattern rest `..` must not interfere with range patterns.
    parse_ok(
        r#"
struct Packet { header: u8, payload: u8 }
fn check(p: Packet) -> i64 {
    match p {
        Packet { header: 0..10, .. } => 1,
        Packet { header: 10..=20, payload: 0..255 } => 2,
        Packet { .. } => 3,
    }
}
"#,
    );

    // Negative / syntax rejection cases for malformed range patterns.
    parse_err("fn f(x: i64) -> i64 { match x { 0.. => 1, _ => 0 } }");
    parse_err("fn f(x: i64) -> i64 { match x { ..10 => 1, _ => 0 } }");
    parse_err("fn f(x: i64) -> i64 { match x { 0..=..10 => 1, _ => 0 } }");
}

#[test]
fn group02_receiver_call() {
    parse_ok(
        r#"
fn demo(inout buf: Buf, sink ticket: Ticket, in view: View, inout v: Val) -> u64 {
    (inout buf).push(1);
    (sink ticket).redeem();
    let n = (in view).len();
    (inout v).convert[u64](n)
}
"#,
    );
    parse_err("fn bad() { (inout).f(); }");
}

#[test]
fn group03_pattern_sugar() {
    parse_surface_ok(
        r#"
fn demo(x: Any) -> i64 {
    match x {
        present value => 1,
        present(value) => 2,
        absent {} => 3,
        tagged a b { z } => 4,
        _ => 0,
    }
}
"#,
    );
    parse_surface_err("fn bad(x: Any) -> i64 { match x { absent { => 0 } }");
}

#[test]
fn group04_tag_ident_adjacent_vs_spaced() {
    parse_surface_ok(
        r##"
fn demo() {
    let a = hex"dead beef";
    let b = bits{ ver: u4 = 4 };
    let c = re"^[a-z]+$";
    let d = json { "k": 1 };
    let e = r#"raw"#;
    let f = b"bytes";
}
"##,
    );
    parse_surface_err("fn bad() { let a = bits{ ver: u4 = 4; }");
}

#[test]
fn group05_call_sugar_and_sugar_decl() {
    parse_surface_ok(
        r#"
sugar when : call {
    rule (when!($t:expr_syntax, $v:expr_syntax)) => {
        if $t { $v } else { 0 }
    }
}
sugar pipe : infix(`|>`, pipeline, left) {
    rule ($a:expr_syntax |> $b:expr_syntax) => { $b($a) }
}
fn demo(cond: bool, frame: Frame, in cfg: Cfg) -> i64 {
    let a = when!(cond, 42);
    let b = frame |> parse(_, in cfg);
    let c = a .+ b .* 2;
    ghost calc { let _ = c; };
    a
}
"#,
    );
    parse_surface_err("sugar broken : call {");
}

#[test]
fn group06_model_decl_use_model_and_scope() {
    parse_ok(
        r#"
pub model ByX: Ord for Point {
    fn cmp(self, other: Point) -> i32 { 0 }
}
fn demo(a: Point, b: Point) -> i32 {
    use model ByX;
    with model ByX {
        with model ByY {
            a.cmp(b)
        }
    }
}
"#,
    );
    parse_err("fn bad() { with model { 1 } }");
    parse_err("fn bad() { with model lower { 1 } }");
}

#[test]
fn group07_quotient_decl() {
    parse_ok(
        r#"
quotient ModN = repr u64 modulo EqMod {
    fn add(a: u64, b: u64) -> u64 { a }
}
copy quotient Q[T] = repr T modulo Rel { }
"#,
    );
    parse_err("quotient Bad = repr u64 { }");
}

#[test]
fn group08_measure_decl() {
    parse_ok(
        r#"
ghost measure size[T](in xs: List[T]) -> u64 { 0 }
"#,
    );
    parse_err("measure size(in x: u64) -> u64 { 0 }");
}

#[test]
fn group09_generators_and_yield() {
    parse_ok(
        r#"
pub affine gen fn nums() -> u64 {
    yield 1;
    yield;
}
linear gen fn items(other: Stream, s: Stream) -> u64 eff [Log] {
    let mut cur = s;
    yield from other;
    yield from inout cur;
}
fn inline_and_contextual(inout stream: Stream) -> i64 {
    let g = gen -> u64 { yield 1; };
    let lg = linear gen eff [Log] { yield 2; };
    for x in inout stream { let _ = x; }
    let from = 1;
    from
}
fn gen(yield: i64) -> i64 {
    let from = yield;
    from
}
"#,
    );
    parse_err("copy gen fn bad() -> u64 { yield 1; }");
}

#[test]
fn group10_multi_head_handle() {
    parse_ok(
        r#"
fn run() -> u64 {
    handle io: Fail[u32], State[u64] state s = 0 in {
        work()
    } with {
        return v => v,
        io::raise(e, _) => 0,
        State::get() => s,
    }
}
"#,
    );
    parse_err("fn bad() -> u64 { handle in { 0 } with { return v => v } }");
    parse_err("fn bad() -> u64 { handle State[u64] { 0 } with { return v => v } }");
}

#[test]
fn group11_struct_updates_and_pattern_rests() {
    parse_ok(
        r#"
fn demo(base: Foo, v: i64, shorthand: i64, p: Packet) -> i64 {
    let a = Foo { updated: v, shorthand, ..base };
    let b = Foo { ..base };
    match p {
        Packet { header, .. } => header,
        Packet { .. } => 0,
    }
}
"#,
    );
    parse_err("fn bad(base: Foo) { let _ = Foo { ..base, extra: 1 }; }");
    parse_err("fn bad(p: Packet) -> i64 { match p { Packet { .., header } => header } }");
}

#[test]
fn group12_script_file_bom_shebang_and_ll2_grammar() {
    // Machine-verified LL(2) grammar check with START_SYMBOL = "ScriptFile".
    assert_eq!(START_SYMBOL, "ScriptFile");
    let grammar = normative_ll2_grammar();
    let report = grammar.verify_ll2();
    assert!(
        report.is_valid_ll2(),
        "normative LL(2) grammar failed verification:\n{report:?}"
    );
    assert!(report.undefined_nonterminals.is_empty());
    assert!(report.unreachable_nonterminals.is_empty());
    assert!(report.unproductive_nonterminals.is_empty());
    assert!(report.conflicts.is_empty());

    // Valid ScriptFile headers (BOM, shebang LF/CRLF, inner doc comments, EOF shebang).
    let valid_headers = [
        "\u{feff}#!/usr/bin/env vesper\n//! doc\nfn main() -> i64 { 0 }\n",
        "\u{feff}#!/usr/bin/env vesper\r\n//! doc\r\nfn main() -> i64 { 0 }\r\n",
        "#!/usr/bin/env vesper\nfn main() -> i64 { 0 }\n",
        "\u{feff}fn main() -> i64 { 0 }\n",
        "#!/usr/bin/env vesper",
    ];
    for src in valid_headers {
        parse_ok(src);
        let (tokens, diags) = lexer::lex(src);
        assert!(diags.is_empty(), "lex diagnostics for {src:?}: {diags:?}");
        let roundtrip: String = tokens.iter().map(|t| &src[t.span.clone()]).collect();
        assert_eq!(roundtrip, src);
    }

    let (tokens, diags) = lexer::lex("\u{feff}#!/usr/bin/env vesper\nfn main() {}");
    assert!(diags.is_empty());
    assert_eq!(tokens[0].kind, K::Bom);
    assert_eq!(tokens[1].kind, K::Shebang);

    // Rejection cases: misplaced shebang or BOM.
    parse_err("\n#!/usr/bin/env vesper\nfn main() {}");
    parse_err(" \u{feff}fn main() {}");
}

#[test]
fn group13_literals_and_raw_identifiers() {
    parse_ok(
        r###"
fn demo() {
    let a = 1_000;
    let b = 0xff_u8;
    let c = 0b10_10;
    let d = 0o12;
    let e = 1u64;
    let f = -128i8;
    let g = -170141183460469231731687303715884105728i128;
    let h = 1_000.5_00e-0_3;
    let i = 1.0f32;
    let j = 1f64;
    let k = 'λ';
    let l = '\u{1F642}';
    let m = b'/';
    let n = b'\xFF';
    let o = b"A\xFF\0";
    let p = r"plain";
    let q = r#"C:\new"#;
    let r = r##"a"#b"##;
    let s = """
  hello "world"
  """;
    let t = "\n\r\t\\\"\'\0\x41\u{1f600}";
    let r#in = 1;
    let r#out = r#in;
}
"###,
    );
    parse_err("fn bad() { let x = 0b; }");
    parse_err("fn bad() { let x = 0o; }");
    parse_err("fn bad() { let x = 0b12; }");
    parse_err(r"fn bad() { let x = '\u{D800}'; }");
    parse_err(r"fn bad() { let x = '\u{110000}'; }");
    parse_err("fn bad() { let x = 'ab'; }");
    parse_err("fn bad() { let x = b'λ'; }");
    parse_err("fn bad() { let x = r#\"abc\"; }");
}

#[test]
fn group14_wrapping_saturating_checked_and_shift_ops() {
    parse_ok(
        r#"
fn demo(inout p: u64, a: u64, b: u64, n: u32, flag: bool) -> u64 {
    let x = (a +% b) -% (a *% b);
    let y = (a +| b) -| (a *| b);
    let z = (a <<% n) >>% n;
    let w = (a << n) >> n;
    p +%= 1;
    p -%= 1;
    p *%= 2;
    p |= x;
    p &= y;
    p ^= z;
    p <<= 1;
    p >>= 1;
    let _ = !flag;
    ~p +% w
}
"#,
    );
    parse_err("fn bad(a: u64, b: u64) { (a + b) +%= 1; }");
}

#[test]
fn group15_casts() {
    parse_ok(
        r#"
fn demo(x: i64) -> u8 {
    let a = x :> u64;
    let b = x :> f64;
    let c = x as% u8;
    let d = x as? i32;
    let e = x as| u16;
    x :> i64 as% u32 as| u8
}
"#,
    );
    parse_err("fn bad(x: i64) -> f64 { x as% f64 }");
    parse_err("fn bad(x: i64) -> u64 { x :> }");
}

#[test]
fn group16_option_fallback_and_postfix_try() {
    parse_ok(
        r#"
fn demo(opt: Option[i64], a: Option[i64], b: Option[i64], inout s: Slice[i64], i: u64) -> i64 {
    let x = opt ?? 0;
    let y = opt !? Err::Missing;
    let z = a ?? b ?? 0;
    let q = s[?i]?;
    s[?i] = x + y + z + q;
    0
}
"#,
    );
    parse_surface_ok("fn pipe_fallback(in s: Slice[i64], i: u64) -> i64 { s[?i] |> f ?? 0 }");
    parse_err("fn bad(opt: Option[i64]) -> i64 { opt ?? }");
    parse_err("fn bad(opt: Option[i64]) -> i64 { opt !? }");
}

#[test]
fn group17_core_invariants_and_surface_forms() {
    parse_ok(
        r#"
type Pair[T] = (T, T);
effect alias Pure = [];
enum Code: u8 { A = 1, B }
enum Untyped: _ { X = 1 }

@case(edge(42))
fn edge_test(x: u64) -> u64 { x }

@export(instance max_u64 = max[u64])
fn surface[T, @n: u64, @cap: u64, r: eff](
    in s: Slice[u8, @n],
    inout v: BoundedVec[T, @(n + 1), @cap],
    p: { v: u64 | v != 0 },
    q: u64 is 1..=4096,
    inout w: Vec[T, @n] ~> Vec[T, @(n + 1)],
) -> [T as Trait[u64]]::Assoc eff [scratch: Region @ <= 64 * n, Stack @ <= 512 | r] {
    let a = f[eff r](1);
    let b = f[eff [Log | r]](2);
    let c = ChunkSeq[u8]::with_capacity(n);
    let d = Buffer[16]::make[u8](a);
    let e = handlers[(DEFAULT)](b);
    let arr: [[T as Trait[u64]]::Assoc; 4] = make();
    let bits = f32::from_bits(1u32);
    if let Option::Some(mut x) = opt { x = 1; }
    while let Option::Some(x) = next() { let _ = x; }
    let Option::Some(y) = opt else { return fallback(); };
    region r1(cap = 65_536) { }
    region r2(1024) { }
    region r3 { }
    advance(inout broker.{index, metrics}, out pkt[0..mid]);
    advance(b.{inout work, cap}, b.cap);
    fallback()
}

fn affine(state: u64) -> u64 {
    let with = state;
    let eff = with;
    eff
}

test {
    fn helper() -> i64 { 0 }
}
"#,
    );
    parse_err("fn bad() { if Foo { a: 1 } { } }");
    parse_err("fn bad() { while Foo { a: 1 } { } }");
}

#[test]
fn modified_stage2_ves_files_parse_cleanly() {
    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    let modified_ves_files = [
        "packages/vesper-front/src/parse.ves",
        "packages/vesper-ast/src/lib.ves",
        "packages/vesper-ast/src/lower.ves",
        "packages/vesper-ast/src/merge.ves",
        "packages/vesper-ast/src/hir_json.ves",
        "packages/vesper-check-tensor-types/src/elaborate_ast.ves",
        "packages/vesper-check-world/src/lib.ves",
        "packages/vesper-check-core-typing/src/exprs.ves",
        "packages/vesper-check-core-typing/src/handler_groups.ves",
        "packages/vesper-check-lower-input/src/section.ves",
        "packages/vesper-check-lower-input/src/ircheck.ves",
        "packages/vesper-place-ir-lower/src/ast.ves",
        "packages/vesper-place-ir-lower/src/lower.ves",
        "packages/vesper-place-ir/src/lib.ves",
        "packages/vesper-place-ir/src/json.ves",
        "packages/vesper-stage2/src/ast_lower.ves",
        "packages/vesper-stage2/src/facts.ves",
        "packages/vesper-stage2/src/typecheck.ves",
        "packages/vesper-stage2/src/lib.ves",
        "packages/vesper-stage2-native/src/patterns.ves",
        "packages/vesper-stage2-native/src/native.ves",
        "packages/vesper-wasm-input/src/lib.ves",
        "packages/vesper-wasm-backend/src/ir.ves",
        "packages/vesper-wasm-backend/src/lower.ves",
        "packages/vesper-wasm-backend/src/wide.ves",
        "packages/vesper-lint-engine/src/sugar_import.ves",
        "packages/vesper-fmt/src/lib.ves",
    ];

    for rel in modified_ves_files {
        let path = repo_root.join(rel);
        let source = fs::read_to_string(&path)
            .unwrap_or_else(|e| panic!("failed to read {}: {e}", path.display()));
        let parsed = parser::parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "parse diagnostics in {rel}: {:?}",
            parsed.diagnostics
        );
        assert_eq!(
            parsed.syntax().text().to_string(),
            source,
            "lossless CST mismatch in {rel}"
        );
    }
}

#[test]
fn group18_closure_return_type_requires_block_body() {
    parse_ok(
        r#"
fn ok() {
    let a = |x: i64| -> i64 { x + 1 };
    let b = |x: i64| -> i64 eff [Log] { x };
    let c = || eff [Ask] Ask::ask();
    let d = |x: i64| x + 1;
    let e = (|x: i64| -> i64 { x })(1) + 2;
}
"#,
    );
    parse_err("fn bad() { let g = |x: i64| -> i64 x + 1; }");
    parse_err("fn bad() { let g = |x: i64| -> i64 eff [] x; }");

    let repo_root = Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(Path::parent)
        .expect("workspace root");
    for rel in [
        "tests/reject/dyn_fn/review_fixes_for_function_objects_rej3.ves",
        "tests/reject/dyn_fn/review_fixes_for_function_objects_rej4.ves",
        "tests/fixtures/lean_extract/generator_captured_callback.ves",
    ] {
        let src = fs::read_to_string(repo_root.join(rel)).expect("read fixture");
        parse_ok(&src);
    }
}

#[test]
fn group19_misplaced_inner_doc_comments() {
    parse_ok(
        r#"//! module header line 1
//! module header line 2
fn ok() {
    let s = "//! not a doc comment";
    /* //! inside block comment */
    // //! inside regular line comment
    let _ = s;
}
"#,
    );
    parse_ok("\u{feff}#!/usr/bin/env vesper\r\n//! header\r\nfn ok() {}\r\n");

    parse_err("fn f() {}\n//! misplaced inner doc comment\n");
    parse_err("//! header\n\n//! separated by blank line\nfn f() {}\n");
    parse_err("fn f() {\n    //! inside function body\n}\n");
}

#[test]
fn group20_integer_literal_bounds_and_negation() {
    // Valid signed minimums, unsigned maximums, radixes, and wide positive u128.
    parse_ok(
        r#"
fn valid_bounds() {
    let a = -128i8;
    let b = -32768i16;
    let c = -2147483648i32;
    let d = -9223372036854775808i64;
    let e = -9223372036854775808isize;
    let f = -170141183460469231731687303715884105728i128;
    let g = -170141183460469231731687303715884105728;
    let h = 255u8;
    let i = 0xffu8;
    let j = 0b1111_1111u8;
    let k = 0o377u8;
    let l = 340282366920938463463374607431768211455u128;
    let m = 170141183460469231731687303715884105729;
}

fn valid_patterns(x: i8, y: i128) -> i64 {
    let p = match x {
        -128i8..=127i8 => 1,
        -128i8..127i8 => 2,
        _ => 0,
    };
    let q = match y {
        -170141183460469231731687303715884105728i128 => 1,
        _ => 0,
    };
    p + q
}
"#,
    );

    // Rejected expression overflows (including postfix on positive 128i8).
    let bad_exprs = [
        "fn f() { let a = 256u8; }",
        "fn f() { let a = 0x100u8; }",
        "fn f() { let a = 128i8; }",
        "fn f() { let a = -129i8; }",
        "fn f() { let a = -1u8; }",
        "fn f() { let a = -128i8.abs(); }",
        "fn f() { let a = 32768i16; }",
        "fn f() { let a = -32769i16; }",
        "fn f() { let a = 2147483648i32; }",
        "fn f() { let a = -2147483649i32; }",
        "fn f() { let a = 9223372036854775808i64; }",
        "fn f() { let a = -9223372036854775809i64; }",
        "fn f() { let a = 170141183460469231731687303715884105728i128; }",
        "fn f() { let a = -170141183460469231731687303715884105729; }",
        "fn f() { let a = -170141183460469231731687303715884105729i128; }",
        "fn f() { let a = -170141183460469231731687303715884105728i64; }",
    ];
    for src in bad_exprs {
        parse_err(src);
    }

    // Rejected pattern overflows.
    let bad_pats = [
        "fn f(x: u8) -> i64 { match x { 256u8 => 1, _ => 0 } }",
        "fn f(x: u8) -> i64 { match x { 0x100u8 => 1, _ => 0 } }",
        "fn f(x: i8) -> i64 { match x { 128i8 => 1, _ => 0 } }",
        "fn f(x: i8) -> i64 { match x { -129i8 => 1, _ => 0 } }",
        "fn f(x: u8) -> i64 { match x { -1u8 => 1, _ => 0 } }",
        "fn f(x: i128) -> i64 { match x { -170141183460469231731687303715884105729 => 1, _ => 0 } }",
    ];
    for src in bad_pats {
        parse_err(src);
    }

    // Suffixed negated integer literals exceeding i128 range in standalone and range patterns.
    let bad_negated_i128_pats = [
        "fn f(x: i128) -> i64 { match x { -170141183460469231731687303715884105729i128 => 1, _ => 0 } }",
        "fn f(x: i128) -> i64 { match x { -170141183460469231731687303715884105729i128..0i128 => 1, _ => 0 } }",
        "fn f(x: i128) -> i64 { match x { -170141183460469231731687303715884105729i128..=0i128 => 1, _ => 0 } }",
    ];
    for src in bad_negated_i128_pats {
        let parsed = parser::parse(src);
        assert!(
            parsed.diagnostics.iter().any(|d| d
                .message
                .contains("integer literal exceeds i128 range when negated")),
            "expected negated i128 overflow diagnostic for:\n{src}\ngot: {:?}",
            parsed.diagnostics
        );
        assert_eq!(
            parsed.syntax().text().to_string(),
            src,
            "lossless CST round-trip mismatch on recovery"
        );
    }
}
