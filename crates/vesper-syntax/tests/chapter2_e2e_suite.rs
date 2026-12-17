//! Opaque-box 4-tier E2E conformance test suite for Chapter 2 of the Vesper specification.
//!
//! Covers lexical structure, script headers, operators & precedence, control flow, patterns
//! (including exclusive `..` integer range patterns), `const` declarations, fixed-array slice
//! views & nested writes, Stage 2 / Stage 1 parity constructs, LL(2) grammar verification
//! (`GRAM-01..06`), and transcendental `sin`/`cos` source parsing.

use rowan::SyntaxKind;
use vesper_core::numeric::float::{transcendental_closure, transcendental_source};
use vesper_syntax::{
    ast::{
        CHECKED_INDEX, CHECKED_INDEX_MUT, Expr, ExprKind, Item, Literal, Mode, PATTERN_REST, Pass,
        Pattern, PatternKind, STRUCT_BASE, Statement, Type, as_projection,
    },
    lexer::{
        LexLimitKind, LexLimits, TokenKind, lex, lex_with_limits, script_header_end, script_prefix,
    },
    ll2_grammar::{START_SYMBOL, Symbol, normative_ll2_grammar},
    parser::{
        DOTTED_EXPR, GENERATOR_KEYWORD, PIPE_EXPR, Parse, ParseLimits, REGION_EFFECT,
        REGION_MARKER, SurfaceParse, SyntaxNode, TAGGED_LITERAL, byte_string_value, parse,
        parse_for_tests, parse_surface_with_limits, parse_with_limits, string_literal_value,
    },
};

const UTF8_BOM: &str = "\u{feff}";
const UTF8_BOM_BYTES: usize = 3;
const MIN_LL2_NONTERMINALS: usize = 100;
const MIN_LL2_PRODUCTIONS: usize = 200;
const TIGHT_MAX_DEPTH: usize = 12;
const EXCESSIVE_NESTING_DEPTH: usize = 48;
const TIGHT_SOURCE_BYTE_LIMIT: usize = 16;
const TIGHT_TOKEN_LIMIT: usize = 8;
const EXPECTED_HEX_VALUE: i128 = 0xff;
const EXPECTED_BIN_VALUE: i128 = 0b1010;
const EXPECTED_OCT_VALUE: i128 = 0o12;
const EXPECTED_DEC_VALUE: i128 = 1_000_000;
const EXPECTED_INT_LITERAL_COUNT: usize = 16;
const EXPECTED_LAMBDA_SCALAR: i128 = 'λ' as i128;
const EXPECTED_EMOJI_SCALAR: i128 = 0x1F642;
const EXPECTED_SLASH_BYTE: i128 = b'/' as i128;
const EXPECTED_FF_BYTE: i128 = 0xFF;
const EXPECTED_FLOAT_EXP: f64 = 1.0005;
const EXPECTED_FLOAT_B: f64 = 250.0;
const EXPECTED_FLOAT_UNIT: f64 = 1.0;
const FLOAT_TOLERANCE: f64 = 1e-12;
const EXPECTED_COMPOUND_ASSIGN_COUNT: usize = 14;
const EXPECTED_OPEN_RANGE_COUNT: usize = 4;
const EXPECTED_ARRAY_LEN_FOUR: usize = 4;
const EXPECTED_BUCKET_ARM_COUNT: usize = 4;
const EXPECTED_REGION_CAP_BYTES: &str = "$region:65536";
const EXPECTED_POSITIONAL_CAP_BYTES: &str = "$region:4096";
const SCRIPT_FILE_NONTERMINAL: &str = "ScriptFile";
const MODULE_NONTERMINAL: &str = "Module";
const UTF8_BOM_TERMINAL: &str = "UTF8BOM";
const SHEBANG_TERMINAL: &str = "ShebangLine";
const INNER_DOC_LINE_TERMINAL: &str = "InnerDocLine";
const EXCLUSIVE_RANGE_TERMINAL: &str = "..";
const INCLUSIVE_RANGE_TERMINAL: &str = "..=";
const INF_EXP_HIGH_WORD: i128 = 2_146_435_072;
const CODY_WAITE_ONLY_CLOSURE_LEN: usize = 4;
const CODY_WAITE_IF_COUNT: usize = 2;
const ARRAY_LENGTH_TYPE_NAME: &str = "$array_length";

fn parse_ok(source: &str) -> Parse {
    let parsed = parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "expected zero diagnostics, got: {:?}\nsource:\n{source}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "CST round-trip must be lossless"
    );
    parsed
}

fn parse_tests_ok(source: &str) -> Parse {
    let parsed = parse_for_tests(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "expected zero diagnostics in test mode, got: {:?}\nsource:\n{source}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "test-mode CST round-trip must be lossless"
    );
    parsed
}

fn parse_surface_ok(source: &str) -> SurfaceParse {
    let parsed = parse_surface_with_limits(source, ParseLimits::default())
        .expect("surface parse should stay within default limits");
    assert!(
        parsed.diagnostics.is_empty(),
        "expected zero surface diagnostics, got: {:?}\nsource:\n{source}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "surface CST round-trip must be lossless"
    );
    parsed
}

fn first_fn_body(parsed: &Parse) -> &Expr {
    for item in &parsed.module.items {
        if let Item::Function(func) = item
            && let Some(body) = &func.body
        {
            return body;
        }
    }
    panic!("expected at least one function with a body");
}

fn fn_body<'a>(parsed: &'a Parse, name: &str) -> &'a Expr {
    for item in &parsed.module.items {
        if let Item::Function(func) = item
            && func.name == name
            && let Some(body) = &func.body
        {
            return body;
        }
    }
    panic!("expected function `{name}` with a body");
}

fn unwrap_literal(expr: &Expr) -> &Literal {
    match &expr.kind {
        ExprKind::Literal(lit) => lit,
        ExprKind::Unary(op, inner) if op.starts_with("widen_") || op.starts_with("nearest_") => {
            unwrap_literal(inner)
        }
        other => panic!("expected literal expression, got {other:?}"),
    }
}

fn block_statements_and_tail(expr: &Expr) -> (&[Statement], Option<&Expr>) {
    match &expr.kind {
        ExprKind::Block { statements, tail } => (statements, tail.as_deref()),
        other => panic!("expected block expression, got {other:?}"),
    }
}

fn has_token_kind(source: &str, expected: TokenKind) -> bool {
    let (tokens, _) = lex(source);
    tokens.iter().any(|tok| tok.kind == expected)
}

fn syntax_has_kind(root: &SyntaxNode, kind: SyntaxKind) -> bool {
    root.descendants().any(|node| node.kind() == kind)
}

fn collect_syntax_texts(root: &SyntaxNode, kind: SyntaxKind) -> Vec<String> {
    root.descendants()
        .filter(|node| node.kind() == kind)
        .map(|node| node.text().to_string())
        .collect()
}

fn constant_names(parsed: &Parse) -> Vec<&str> {
    parsed.constants.iter().map(|c| c.name.as_str()).collect()
}

fn has_pattern_rest(pattern: &Pattern) -> bool {
    match &pattern.kind {
        PatternKind::Constructor { fields, .. } => fields
            .iter()
            .any(|(name, child)| name == PATTERN_REST || has_pattern_rest(child)),
        PatternKind::Tuple(items) => items.iter().any(has_pattern_rest),
        _ => false,
    }
}

fn count_if_exprs(expr: &Expr) -> usize {
    let mut total = usize::from(matches!(expr.kind, ExprKind::If { .. }));
    match &expr.kind {
        ExprKind::Block { statements, tail } => {
            for stmt in statements {
                match stmt {
                    Statement::Let { value, .. } | Statement::Expr(value) => {
                        total += count_if_exprs(value);
                    }
                }
            }
            if let Some(t) = tail {
                total += count_if_exprs(t);
            }
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            total += count_if_exprs(condition) + count_if_exprs(then);
            if let Some(other) = otherwise {
                total += count_if_exprs(other);
            }
        }
        ExprKind::Match { value, arms } => {
            total += count_if_exprs(value);
            for (_, body) in arms {
                total += count_if_exprs(body);
            }
        }
        ExprKind::Loop(body) => total += count_if_exprs(body),
        ExprKind::For { iter, body, .. } => {
            total += count_if_exprs(iter) + count_if_exprs(body);
        }
        ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Assign(_, a, b) => {
            total += count_if_exprs(a) + count_if_exprs(b);
        }
        ExprKind::Unary(_, a) | ExprKind::Field(a, _) | ExprKind::Try(a) => {
            total += count_if_exprs(a);
        }
        ExprKind::Call { callee, args, .. } => {
            total += count_if_exprs(callee);
            for arg in args {
                total += count_if_exprs(&arg.expr);
            }
        }
        ExprKind::Tuple(elems) => {
            for elem in elems {
                total += count_if_exprs(elem);
            }
        }
        ExprKind::Struct { fields, .. } => {
            for (_, val) in fields {
                total += count_if_exprs(val);
            }
        }
        ExprKind::Range { start, end, .. } => {
            total += count_if_exprs(start) + count_if_exprs(end);
        }
        ExprKind::Break(v) | ExprKind::Return(v) => {
            if let Some(inner) = v {
                total += count_if_exprs(inner);
            }
        }
        ExprKind::Closure { body, .. } => total += count_if_exprs(body),
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            if let Some((_, init)) = state {
                total += count_if_exprs(init);
            }
            total += count_if_exprs(body) + count_if_exprs(&ret.body);
            for op in ops {
                total += count_if_exprs(&op.body);
            }
        }
        ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => {}
    }
    total
}

fn has_nan_and_inf_guards(expr: &Expr) -> (bool, bool) {
    let mut has_nan = false;
    let mut has_inf = false;
    fn walk(e: &Expr, has_nan: &mut bool, has_inf: &mut bool) {
        if let ExprKind::If {
            condition,
            then,
            otherwise,
        } = &e.kind
        {
            if let ExprKind::Binary(op, lhs, rhs) = &condition.kind {
                if op == "!="
                    && matches!(&lhs.kind, ExprKind::Name(a) if matches!(&rhs.kind, ExprKind::Name(b) if a == b))
                {
                    *has_nan = true;
                }
                if op == ">="
                    && matches!(&rhs.kind, ExprKind::Literal(Literal::Int(v)) if *v == INF_EXP_HIGH_WORD)
                {
                    *has_inf = true;
                }
            }
            walk(condition, has_nan, has_inf);
            walk(then, has_nan, has_inf);
            if let Some(other) = otherwise {
                walk(other, has_nan, has_inf);
            }
        } else if let ExprKind::Block { statements, tail } = &e.kind {
            for stmt in statements {
                match stmt {
                    Statement::Let { value, .. } | Statement::Expr(value) => {
                        walk(value, has_nan, has_inf);
                    }
                }
            }
            if let Some(t) = tail {
                walk(t, has_nan, has_inf);
            }
        }
    }
    walk(expr, &mut has_nan, &mut has_inf);
    (has_nan, has_inf)
}

mod tier1_feature_coverage {
    use super::*;

    // -----------------------------------------------------------------------
    // 1. Lexical literals & identifiers
    // -----------------------------------------------------------------------

    #[test]
    fn lex_identifiers_upper_lower_and_raw_keywords() {
        let source = r#"
struct UpperIdent {
    r#in: u8,
    r#out: u8,
}
fn lower_ident(r#in: u8, r#out: u8, r#sink: u8, r#inout: u8) -> u8 {
    let item = UpperIdent { r#in: r#in, r#out: r#out };
    item.r#in +% item.r#out +% r#sink +% r#inout
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Upper));
        assert!(has_token_kind(source, TokenKind::Lower));
        let Item::Function(func) = &parsed.module.items[1] else {
            panic!("expected function item");
        };
        let param_names: Vec<&str> = func.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(param_names, ["in", "out", "sink", "inout"]);
    }

    #[test]
    fn lex_tag_ident_adjacent_vs_spaced() {
        let source = r#"
fn tagged(cfg: u64) {
    let a = hex"dead beef";
    let b = bits{ ver: u4 = 4 };
    bits { cfg }
}
"#;
        let parsed = parse_surface_ok(source);
        let tags = collect_syntax_texts(&parsed.syntax(), TAGGED_LITERAL);
        assert_eq!(tags, ["hex\"dead beef\"", "bits{ ver: u4 = 4 }"]);
    }

    #[test]
    fn lex_integer_literals_radices_separators_and_suffixes() {
        let source = r#"
fn ints() -> u64 {
    let dec = 1_000_000;
    let hex = 0xff_u8;
    let bin = 0b10_10;
    let oct = 0o12;
    let a = 1u8;
    let b = 2u16;
    let c = 3u32;
    let d = 4u64;
    let e = 5u128;
    let f = 6usize;
    let g = 7i8;
    let h = 8i16;
    let i = 9i32;
    let j = 10i64;
    let k = 11i128;
    let l = 12isize;
    d
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Int));
        assert!(has_token_kind(source, TokenKind::SuffixedInt));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        assert_eq!(stmts.len(), EXPECTED_INT_LITERAL_COUNT);
        let values: Vec<i128> = stmts
            .iter()
            .map(|stmt| match stmt {
                Statement::Let { value, .. } => match unwrap_literal(value) {
                    Literal::Int(v) => *v,
                    other => panic!("expected int literal, got {other:?}"),
                },
                other => panic!("expected int literal let, got {other:?}"),
            })
            .collect();
        assert_eq!(
            values,
            [
                EXPECTED_DEC_VALUE,
                EXPECTED_HEX_VALUE,
                EXPECTED_BIN_VALUE,
                EXPECTED_OCT_VALUE,
                1,
                2,
                3,
                4,
                5,
                6,
                7,
                8,
                9,
                10,
                11,
                12,
            ]
        );
    }

    #[test]
    fn lex_float_literals_exponents_separators_and_suffixes() {
        let source = r#"
fn floats() -> f64 {
    let a = 1_000.5_00e-0_3;
    let b = 2.5E+2;
    let c = 1.0f32;
    let d = 1f64;
    a
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Float));
        assert!(has_token_kind(source, TokenKind::SuffixedFloat));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let expected = [
            EXPECTED_FLOAT_EXP,
            EXPECTED_FLOAT_B,
            EXPECTED_FLOAT_UNIT,
            EXPECTED_FLOAT_UNIT,
        ];
        assert_eq!(stmts.len(), expected.len());
        for (stmt, exp) in stmts.iter().zip(expected) {
            let Statement::Let { value, .. } = stmt else {
                panic!("expected float literal let, got {stmt:?}");
            };
            let Literal::Float(actual) = unwrap_literal(value) else {
                panic!("expected float literal, got {:?}", value.kind);
            };
            assert!(
                (*actual - exp).abs() < FLOAT_TOLERANCE,
                "expected {exp}, got {actual}"
            );
        }
    }

    #[test]
    fn lex_char_and_byte_literals() {
        let source = r#"
fn scalars() -> u32 {
    let lam: u32 = 'λ';
    let smile: u32 = '\u{1F642}';
    let slash: u8 = b'/';
    let max_b: u8 = b'\xFF';
    lam
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Character));
        assert!(has_token_kind(source, TokenKind::Byte));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let scalars: Vec<i128> = stmts
            .iter()
            .map(|stmt| match stmt {
                Statement::Let { value, .. } => match unwrap_literal(value) {
                    Literal::Int(v) => *v,
                    other => panic!("expected scalar literal, got {other:?}"),
                },
                other => panic!("expected scalar literal let, got {other:?}"),
            })
            .collect();
        assert_eq!(
            scalars,
            [
                EXPECTED_LAMBDA_SCALAR,
                EXPECTED_EMOJI_SCALAR,
                EXPECTED_SLASH_BYTE,
                EXPECTED_FF_BYTE,
            ]
        );
    }

    #[test]
    fn lex_cooked_raw_multiline_and_byte_strings() {
        let source = concat!(
            "fn strings() {\n",
            "    let cooked = \"hi\\n\\x41\\u{1F600}\";\n",
            "    let raw_plain = r\"C:\\new\";\n",
            "    let raw_hash = r#\"quote \"inside\"\"#;\n",
            "    let multi = \"\"\"\n",
            "        first\n",
            "        second\n",
            "        \"\"\";\n",
            "    let bytes = b\"A\\xFF\\0\";\n",
            "}\n",
        );
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::String));
        assert!(has_token_kind(source, TokenKind::ByteString));
        assert_eq!(
            string_literal_value(r##"r#"quote "inside""#"##).as_deref(),
            Some("quote \"inside\"")
        );
        assert_eq!(
            byte_string_value(r#"b"A\xFF\0""#),
            Some(vec![b'A', 0xFF, 0])
        );
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let expected_strings = [
            "hi\nA\u{1F600}",
            "C:\\new",
            "quote \"inside\"",
            "first\nsecond",
        ];
        for (stmt, expected) in stmts[..expected_strings.len()].iter().zip(expected_strings) {
            let Statement::Let {
                value:
                    Expr {
                        kind: ExprKind::Literal(Literal::String(actual)),
                        ..
                    },
                ..
            } = stmt
            else {
                panic!("expected string literal let, got {stmt:?}");
            };
            assert_eq!(actual, expected);
        }

        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Literal(Literal::ByteString(bytes)),
                    ..
                },
            ..
        } = &stmts[4]
        else {
            panic!("expected byte string literal");
        };
        assert_eq!(bytes, &[b'A', 0xFF, 0]);
    }

    // -----------------------------------------------------------------------
    // 2. Script headers & encoding
    // -----------------------------------------------------------------------

    #[test]
    fn script_header_utf8_bom_only() {
        let source = format!("{UTF8_BOM}fn main() -> u64 {{ 0 }}");
        assert_eq!(script_prefix(&source), (UTF8_BOM_BYTES, 0));
        assert_eq!(script_header_end(&source), UTF8_BOM_BYTES);
        let parsed = parse_ok(&source);
        assert!(has_token_kind(&source, TokenKind::Bom));
        assert_eq!(parsed.module.items.len(), 1);
    }

    #[test]
    fn script_header_shebang_lf_and_crlf() {
        let shebang = "#!/usr/bin/env vesper";
        let lf = format!("{shebang}\nfn main() -> u64 {{ 1 }}\n");
        let crlf = format!("{shebang}\r\nfn main() -> u64 {{ 1 }}\r\n");

        assert_eq!(script_prefix(&lf), (0, shebang.len()));
        assert_eq!(script_header_end(&lf), shebang.len() + 1);
        assert_eq!(script_prefix(&crlf), (0, shebang.len()));
        assert_eq!(script_header_end(&crlf), shebang.len() + 2);

        let parsed_lf = parse_ok(&lf);
        let parsed_crlf = parse_ok(&crlf);
        assert!(has_token_kind(&lf, TokenKind::Shebang));
        assert!(has_token_kind(&crlf, TokenKind::Shebang));
        assert_eq!(parsed_lf.module.items.len(), 1);
        assert_eq!(parsed_crlf.module.items.len(), 1);
    }

    #[test]
    fn script_header_bom_shebang_and_inner_doc_comments() {
        let header =
            format!("{UTF8_BOM}#!/usr/bin/env vesper\n//! Module summary.\n//! Second doc line.\n");
        let source = format!("{header}fn main() -> u64 {{ 2 }}\n");
        let (bom, shebang) = script_prefix(&source);
        assert_eq!(bom, UTF8_BOM_BYTES);
        assert_eq!(shebang, "#!/usr/bin/env vesper".len());
        assert_eq!(script_header_end(&source), header.len());

        let parsed = parse_ok(&source);
        assert!(has_token_kind(&source, TokenKind::Bom));
        assert!(has_token_kind(&source, TokenKind::Shebang));
        assert_eq!(parsed.module.items.len(), 1);
    }

    #[test]
    fn script_header_shebang_only_at_eof() {
        let source = "#!/usr/bin/env vesper";
        assert_eq!(script_prefix(source), (0, source.len()));
        assert_eq!(script_header_end(source), source.len());
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Shebang));
        assert!(parsed.module.items.is_empty());
    }

    #[test]
    fn script_header_bom_shebang_and_fenced_loom_doc_block() {
        let header = format!(
            concat!(
                "{bom}#!/usr/bin/env vesper\n",
                "//! Executable script with fenced loom doc block.\n",
                "//! ```loom\n",
                "//! let sample = 1;\n",
                "//! ```\n",
            ),
            bom = UTF8_BOM
        );
        let source = format!("{header}fn main() -> u64 {{ 3 }}\n");
        let (bom, shebang) = script_prefix(&source);
        assert_eq!(bom, UTF8_BOM_BYTES);
        assert_eq!(shebang, "#!/usr/bin/env vesper".len());
        assert_eq!(script_header_end(&source), header.len());

        let parsed = parse_ok(&source);
        assert!(has_token_kind(&source, TokenKind::Bom));
        assert!(has_token_kind(&source, TokenKind::Shebang));
        assert!(parsed.syntax().text().to_string().contains("//! ```loom"));
        assert_eq!(parsed.module.items.len(), 1);
    }

    // -----------------------------------------------------------------------
    // 3. Operators & precedence
    // -----------------------------------------------------------------------

    #[test]
    fn operators_wrapping_and_saturating_precedence() {
        let source = r#"
fn ops(a: u8, b: u8, c: u8, d: u8) -> u8 {
    let w = a +% b *% c -% d;
    let s = a +| b *| c -| d;
    w +% s
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        for (stmt, (expected_sub, expected_add, expected_mul)) in
            stmts.iter().zip([("-%", "+%", "*%"), ("-|", "+|", "*|")])
        {
            let Statement::Let { value: expr, .. } = stmt else {
                panic!("expected wrapping/saturating let");
            };
            // ((a <add> (b <mul> c)) <sub> d)
            let ExprKind::Binary(top_op, left, _) = &expr.kind else {
                panic!("expected binary expr, got {:?}", expr.kind);
            };
            assert_eq!(top_op.as_str(), expected_sub);
            let ExprKind::Binary(mid_op, _, mul_rhs) = &left.kind else {
                panic!("expected left binary expr");
            };
            assert_eq!(mid_op.as_str(), expected_add);
            let ExprKind::Binary(mul_op, _, _) = &mul_rhs.kind else {
                panic!("expected multiplication binding tighter than addition");
            };
            assert_eq!(mul_op.as_str(), expected_mul);
        }
    }

    #[test]
    fn operators_checked_shifts_bitwise_and_unary() {
        let source = r#"
fn bit_ops(a: u64, b: u64, flag: bool) -> u64 {
    let inv = ~a & b | (a ^ b);
    let sh = (a + b) << 2 >> 1;
    let wsh = a <<% 3 >>% 1;
    let neg = -(a :> i64);
    let logic = !flag;
    inv + sh + wsh
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value: inv_expr, ..
        } = &stmts[0]
        else {
            panic!("expected inv let");
        };
        let ExprKind::Binary(or_op, and_side, _) = &inv_expr.kind else {
            panic!("expected bitwise or at top");
        };
        assert_eq!(or_op.as_str(), "|");
        let ExprKind::Binary(and_op, tilde_side, _) = &and_side.kind else {
            panic!("expected bitwise and tighter than or");
        };
        assert_eq!(and_op.as_str(), "&");
        assert!(matches!(&tilde_side.kind, ExprKind::Unary(op, _) if op == "~"));
    }

    #[test]
    fn operators_casts_precedence_and_chaining() {
        let source = r#"
fn casts(x: i32) -> u32 {
    let w: i64 = x :> i64;
    let m: u8 = -x as% u8 + 1u8;
    let c: u32 = w as? u32;
    let s: u16 = w as| u16;
    let chain: u32 = x :> i64 as% u32;
    c +% chain
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value: cast_add, ..
        } = &stmts[1]
        else {
            panic!("expected cast + add let");
        };
        // (-x as% u8) + 1u8 -> `+` is outermost, cast binds tighter than `+`
        let ExprKind::Binary(op, _, _) = &cast_add.kind else {
            panic!(
                "expected `+` to be outermost over cast, got {:?}",
                cast_add.kind
            );
        };
        assert_eq!(op.as_str(), "+");
    }

    #[test]
    fn operators_option_fallback_right_associative() {
        let source = r#"
fn fallbacks(a: Option[u64], b: Option[u64], c: u64, err: u32) -> u64 {
    let x = a ?? b ?? c;
    let y = a !? err;
    x + y
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Coalesce));
        assert!(has_token_kind(source, TokenKind::RequireSome));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        // `a ?? (b ?? c)` parses as Match on `a` whose None arm is Match on `b`.
        let Statement::Let { value: outer, .. } = &stmts[0] else {
            panic!("expected fallback let");
        };
        let ExprKind::Match {
            value: outer_scrut,
            arms: outer_arms,
        } = &outer.kind
        else {
            panic!("expected lowered Match for `??`, got {:?}", outer.kind);
        };
        assert!(matches!(&outer_scrut.kind, ExprKind::Name(n) if n == "a"));
        assert!(
            outer_arms
                .iter()
                .any(|(_, body)| matches!(&body.kind, ExprKind::Match { .. })),
            "right-associative `a ?? b ?? c` must nest the second `??` in the fallback arm"
        );
    }

    #[test]
    fn operators_pipelines_and_dotted_binary_surface() {
        let source = r#"
fn pipe_and_dot(frame: u64, cfg: u64, a: u64, b: u64, c: u64) -> u64 {
    let sum = a .+ b .* c;
    frame |> parse(_, in cfg) |?> finish(_)
}
"#;
        let parsed = parse_surface_ok(source);
        assert!(syntax_has_kind(&parsed.syntax(), PIPE_EXPR));
        assert!(syntax_has_kind(&parsed.syntax(), DOTTED_EXPR));
    }

    #[test]
    fn operators_compound_assignments() {
        let source = r#"
struct Counter {
    val: u64,
}
fn mutate(x: u64, c: Counter) -> u64 {
    x += 1;
    x -= 1;
    x *= 2;
    x /= 1;
    x %= 7;
    x |= 4;
    x &= 15;
    x ^= 2;
    x <<= 1;
    x >>= 1;
    x +%= 3;
    x -%= 1;
    x *%= 2;
    c.val +%= x;
    c.val
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        assert_eq!(stmts.len(), EXPECTED_COMPOUND_ASSIGN_COUNT);
        let assign_ops: Vec<&str> = stmts
            .iter()
            .filter_map(|stmt| match stmt {
                Statement::Expr(Expr {
                    kind: ExprKind::Assign(op, _, _),
                    ..
                }) => Some(op.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(assign_ops.len(), EXPECTED_COMPOUND_ASSIGN_COUNT);
        assert!(assign_ops.contains(&"+="));
        assert!(assign_ops.contains(&"|="));
        assert!(assign_ops.contains(&"<<="));
        assert!(assign_ops.contains(&"="));

        // Verify `+%=`, `-%=`, `*%=` desugar to `lhs = lhs <wrap_op> rhs`.
        for (idx, expected_wrap_op) in [(10, "+%"), (11, "-%"), (12, "*%")] {
            let Statement::Expr(Expr {
                kind: ExprKind::Assign(op, lhs, rhs),
                ..
            }) = &stmts[idx]
            else {
                panic!("expected wrapping compound assign at stmt {idx}");
            };
            assert_eq!(op.as_str(), "=");
            assert!(matches!(&lhs.kind, ExprKind::Name(n) if n == "x"));
            assert!(
                matches!(&rhs.kind, ExprKind::Binary(bop, _, _) if bop == expected_wrap_op),
                "expected `{expected_wrap_op}` on RHS of stmt {idx}, got {:?}",
                rhs.kind
            );
        }
        let Statement::Expr(Expr {
            kind: ExprKind::Assign(op, lhs, rhs),
            ..
        }) = &stmts[13]
        else {
            panic!("expected field wrapping compound assign at stmt 13");
        };
        assert_eq!(op.as_str(), "=");
        assert!(matches!(
            &lhs.kind,
            ExprKind::Field(base, field)
                if field == "val" && matches!(&base.kind, ExprKind::Name(n) if n == "c")
        ));
        assert!(matches!(
            &rhs.kind,
            ExprKind::Binary(bop, _, _) if bop == "+%"
        ));
    }

    // -----------------------------------------------------------------------
    // 4. Control flow & blocks
    // -----------------------------------------------------------------------

    #[test]
    fn control_flow_if_if_let_and_let_else() {
        let source = r#"
fn branch(opt: Option[u64], flag: bool) -> u64 {
    let Option::Some(base) = opt else {
        return 0;
    };
    let extra = if let Option::Some(v) = opt {
        v
    } else {
        1
    };
    if flag {
        base + extra
    } else if base > 0 {
        base
    } else {
        0
    }
}
"#;
        let parsed = parse_ok(source);
        let (stmts, tail) = block_statements_and_tail(first_fn_body(&parsed));
        assert_eq!(stmts.len(), 2);
        assert!(matches!(
            tail,
            Some(Expr {
                kind: ExprKind::If { .. },
                ..
            })
        ));
    }

    #[test]
    fn control_flow_loops_while_while_let_and_for() {
        let source = r#"
fn loops(n: u64, arr: [u64; 4], stream: Stream) -> u64 {
    let mut acc: u64 = 0;
    loop {
        if acc > 0 {
            break;
        }
        acc += 1;
    }
    while n > 0 {
        n -= 1;
        if n == 2 {
            continue;
        }
        acc += n;
    }
    while let Option::Some(v) = next_item() {
        acc += v;
    }
    for i in 0..4 {
        acc += i;
    }
    for b in 0..=3 {
        acc += b;
    }
    for x in arr {
        acc += x;
    }
    for item in inout stream {
        acc += item;
    }
    acc
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let mut saw_exclusive_range = false;
        let mut saw_inclusive_range = false;
        for stmt in stmts {
            if let Statement::Expr(Expr {
                kind: ExprKind::For { iter, .. },
                ..
            }) = stmt
                && let ExprKind::Range { inclusive, .. } = iter.kind
            {
                if inclusive {
                    saw_inclusive_range = true;
                } else {
                    saw_exclusive_range = true;
                }
            }
        }
        assert!(saw_exclusive_range, "expected exclusive `for` range");
        assert!(saw_inclusive_range, "expected inclusive `for` range");
    }

    #[test]
    fn control_flow_multi_head_handle_with_state_and_qualified_ops() {
        let source = r#"
effect Read {
    fn get() -> u64;
}
effect Log {
    fn emit(v: u64) -> ();
}
fn run_handled() -> u64 {
    handle r: Read, l: Log state count = 0 in {
        let v = Read::get();
        Log::emit(v);
        v
    } with {
        return (v, c) => v + c,
        r::get(k) => k(42),
        l::emit(v, c, k) => k((), c + v),
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Handle { effect, .. },
            ..
        }) = tail
        else {
            panic!("expected outer Handle expression");
        };
        assert_eq!(effect.name, "Read");
        assert_eq!(effect.label.as_deref(), Some("r"));
    }

    #[test]
    fn control_flow_region_plain_positional_and_named_cap() {
        let source = r#"
fn regions() -> u64 {
    let a = region r1 { 1 };
    let b = region r2(4096) { 2 };
    let c = region r3(cap = 65_536) { 3 };
    a + b + c
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let expected_binders = [
            REGION_MARKER,
            EXPECTED_POSITIONAL_CAP_BYTES,
            EXPECTED_REGION_CAP_BYTES,
        ];
        for (stmt, expected_binder) in stmts.iter().zip(expected_binders) {
            let Statement::Let {
                value:
                    Expr {
                        kind: ExprKind::Handle { effect, ret, .. },
                        ..
                    },
                ..
            } = stmt
            else {
                panic!("expected region to parse as Handle, got {stmt:?}");
            };
            assert_eq!(effect.name, REGION_EFFECT);
            assert!(
                matches!(&ret.pats[0].kind, PatternKind::Bind(name) if name == expected_binder),
                "expected region return binder {expected_binder}, got {:?}",
                ret.pats[0].kind
            );
        }
    }

    #[test]
    fn control_flow_with_model_and_closures() {
        let source = r#"
fn closures_and_model(x: i64) -> i64 {
    let inc = |v: i64| v + 1;
    let typed = |v: i64| -> i64 { v + 2 };
    let eff_fn = |v: i64| eff [Log] { v };
    with model FastOrder {
        inc(x) + typed(x) + eff_fn(x)
    }
}
"#;
        let parsed = parse_ok(source);
        let (stmts, tail) = block_statements_and_tail(first_fn_body(&parsed));
        for stmt in stmts {
            let Statement::Let {
                value:
                    Expr {
                        kind: ExprKind::Closure { params, .. },
                        ..
                    },
                ..
            } = stmt
            else {
                panic!("expected Closure expr, got {stmt:?}");
            };
            assert_eq!(params.len(), 1);
        }
        assert!(
            parsed
                .module
                .model_uses
                .iter()
                .any(|m| m.model == "FastOrder"),
            "expected `with model FastOrder` in module.model_uses, got {:?}",
            parsed.module.model_uses
        );
        assert!(
            matches!(
                tail,
                Some(Expr {
                    kind: ExprKind::Block { .. },
                    ..
                })
            ),
            "expected `with model` tail block, got {tail:?}"
        );
    }

    #[test]
    fn control_flow_generators_and_yield_forms() {
        let source = r#"
gen fn numbers(other: Stream) -> i64 {
    yield 1;
    yield;
    yield from other;
}
fn inline_gen() {
    let g = gen -> i64 {
        yield 7;
    };
}
"#;
        let parsed = parse_ok(source);
        assert!(syntax_has_kind(&parsed.syntax(), GENERATOR_KEYWORD));
        let gen_keywords = collect_syntax_texts(&parsed.syntax(), GENERATOR_KEYWORD);
        assert!(
            gen_keywords.iter().any(|t| t == "yield"),
            "expected `yield` keyword nodes in CST, got {gen_keywords:?}"
        );
        assert!(
            gen_keywords.iter().any(|t| t == "from"),
            "expected `yield from` keyword node in CST, got {gen_keywords:?}"
        );
        let fn_names: Vec<&str> = parsed
            .module
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) => Some(f.name.as_str()),
                _ => None,
            })
            .collect();
        assert!(fn_names.contains(&"numbers"));
        assert!(fn_names.contains(&"inline_gen"));
        let inline_body = fn_body(&parsed, "inline_gen");
        let (inline_stmts, _) = block_statements_and_tail(inline_body);
        assert_eq!(inline_stmts.len(), 1);
    }

    // -----------------------------------------------------------------------
    // 5. Patterns
    // -----------------------------------------------------------------------

    #[test]
    fn patterns_wildcard_binding_and_literals() {
        let source = r#"
fn match_literals(x: i64, ch: u32, b: u8, s: Str, bs: Slice[u8], ok: bool) -> i64 {
    let a = match x {
        -7 => 1,
        42 => 2,
        other => other,
    };
    let c = match ch {
        'a' => 1,
        _ => 0,
    };
    let d = match b {
        b'Z' => 1,
        _ => 0,
    };
    let e = match s {
        "hi" => 1,
        _ => 0,
    };
    let f = match bs {
        b"ok" => 1,
        _ => 0,
    };
    let g = match ok {
        true => 1,
        false => 0,
    };
    a + c + d + e + f + g
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms, .. },
                    ..
                },
            ..
        } = &stmts[0]
        else {
            panic!("expected match expr");
        };
        assert!(matches!(
            arms[0].0.kind,
            PatternKind::Literal(Literal::Int(-7))
        ));
        assert!(matches!(
            arms[1].0.kind,
            PatternKind::Literal(Literal::Int(42))
        ));
        assert!(matches!(&arms[2].0.kind, PatternKind::Bind(n) if n == "other"));
    }

    #[test]
    fn patterns_tuple_and_constructor_with_named_field_rest() {
        let source = r#"
struct Packet {
    header: u64,
    flags: u8,
    crc: u32,
}
fn unpack(pair: (u64, (u64, u64)), pkt: Packet) -> u64 {
    let (a, (b, _)) = pair;
    match pkt {
        Packet { header, .. } => a + b + header,
        Packet { .. } => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expr");
        };
        assert!(has_pattern_rest(&arms[0].0));
        assert!(has_pattern_rest(&arms[1].0));
    }

    #[test]
    fn patterns_or_patterns_top_level_and_nested() {
        let source = r#"
fn classify(x: u8, opt: Option[u8]) -> u8 {
    let a = match x {
        1 | 2 | 3 => 10,
        _ => 0,
    };
    let b = match opt {
        Option::Some(4 | 5) => 20,
        _ => 0,
    };
    a +% b
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms: top_arms, .. },
                    ..
                },
            ..
        } = &stmts[0]
        else {
            panic!("expected top-level or-pattern match");
        };
        assert!(top_arms[0].0.alternatives().is_some());

        let Statement::Let {
            value:
                Expr {
                    kind:
                        ExprKind::Match {
                            arms: nested_arms, ..
                        },
                    ..
                },
            ..
        } = &stmts[1]
        else {
            panic!("expected nested or-pattern match");
        };
        assert!(nested_arms[0].0.has_alternatives());
    }

    #[test]
    fn patterns_match_guards() {
        let source = r#"
fn guarded(x: i64, ok: bool) -> i64 {
    match x {
        v if v > 10 && ok => v,
        1 | 2 if ok => 3,
        _ => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expr");
        };
        assert!(arms[0].1.match_guard().is_some());
        assert!(arms[1].1.match_guard().is_some());
        assert!(arms[2].1.match_guard().is_none());
    }

    #[test]
    fn patterns_inclusive_range_patterns() {
        let source = r#"
fn classify_inclusive(x: i64, b: u8, opt: Option[u8]) -> u8 {
    let s = match x {
        -10..=-1 => 1,
        0..=9 => 2,
        _ => 3,
    };
    let d = match b {
        b'0'..=b'9' => 4,
        _ => 0,
    };
    let n = match opt {
        Option::Some(1..=5) => 5,
        _ => 0,
    };
    s +% d +% n
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::DotDotEq));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms, .. },
                    ..
                },
            ..
        } = &stmts[0]
        else {
            panic!("expected match expr");
        };
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: true,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(-10)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(-1)))
        ));
        assert!(matches!(
            &arms[1].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: true,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(0)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(9)))
        ));
    }

    #[test]
    fn patterns_exclusive_range_patterns() {
        let source = r#"
fn classify_exclusive(x: i64, b: u8, opt: Option[u8]) -> u8 {
    let s = match x {
        -5..0 => 1,
        0..10 => 2,
        _ => 3,
    };
    let d = match b {
        b'a'..b'z' => 4,
        _ => 0,
    };
    let n = match opt {
        Option::Some(0..100) => 5,
        _ => 0,
    };
    s +% d +% n
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::DotDot));
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms, .. },
                    ..
                },
            ..
        } = &stmts[0]
        else {
            panic!("expected match expr");
        };
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(-5)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(0)))
        ));
        assert!(matches!(
            &arms[1].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(0)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(10)))
        ));
    }

    // -----------------------------------------------------------------------
    // 6. `const` declarations
    // -----------------------------------------------------------------------

    #[test]
    fn const_decl_scalar_and_visibility() {
        let source = r#"
const LIMIT: u64 = 1024;
pub const VERSION: u8 = 2;
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["LIMIT", "VERSION"]);
        assert!(!parsed.constants[0].public);
        assert!(parsed.constants[1].public);
    }

    #[test]
    fn const_decl_tuple_struct_and_array() {
        let source = r#"
copy struct Point {
    x: i32,
    y: i32,
}
const PAIR: (u32, u32) = (1, 2);
const ORIGIN: Point = Point { x: 0, y: 0 };
const TABLE: [u8; 4] = [1, 2, 3, 4];
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["PAIR", "ORIGIN", "TABLE"]);
    }

    #[test]
    fn const_decl_folded_in_array_length_and_match_pattern() {
        let source = r#"
const BUF_LEN: usize = 16;
const TAG_OK: u8 = 1;
fn process(buf: [u8; BUF_LEN], tag: u8) -> u8 {
    match tag {
        TAG_OK => buf[0],
        _ => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["BUF_LEN", "TAG_OK"]);
        assert!(parsed.module.symbolic_array_lengths);
    }

    #[test]
    fn const_decl_export_attribute() {
        let source = r#"
@export(abi 3)
pub const API_REV: u32 = 4;
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["API_REV"]);
        assert!(parsed.constants[0].public);
        assert!(has_token_kind(source, TokenKind::At));
        assert!(
            parsed
                .syntax()
                .text()
                .to_string()
                .contains("@export(abi 3)")
        );
    }

    #[test]
    fn const_decl_value_enum_typed_and_untyped() {
        let source = r#"
pub enum Flags: u8 {
    Read = 1,
    Write = 2,
    All = Flags::Read | Flags::Write,
}
enum Code: _ {
    Ok = 0,
    Err,
}
fn check(f: u8) -> u8 {
    match f {
        Flags::All => Code::Ok,
        _ => Code::Err,
    }
}
"#;
        let parsed = parse_ok(source);
        assert_eq!(
            constant_names(&parsed),
            [
                "Flags::Read",
                "Flags::Write",
                "Flags::All",
                "Code::Ok",
                "Code::Err",
            ]
        );
    }

    // -----------------------------------------------------------------------
    // 7. Fixed-array slice views & nested writes
    // -----------------------------------------------------------------------

    #[test]
    fn array_slice_view_shared_and_mutable_args() {
        let source = r#"
fn use_views(a: [u8; 8], lo: u64, hi: u64) {
    read_slice(in a[lo..hi]);
    write_slice(inout a[..]);
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Expr(Expr {
            kind: ExprKind::Call {
                args: read_args, ..
            },
            ..
        }) = &stmts[0]
        else {
            panic!("expected read_slice call");
        };
        assert_eq!(read_args[0].pass, Pass::In);
        assert!(read_args[0].explicit);
        assert!(matches!(
            &read_args[0].expr.kind,
            ExprKind::Index(base, idx)
                if matches!(&base.kind, ExprKind::Name(n) if n == "a")
                    && matches!(
                        &idx.kind,
                        ExprKind::Binary(op, lo, hi)
                            if op == ".."
                                && matches!(&lo.kind, ExprKind::Name(n) if n == "lo")
                                && matches!(&hi.kind, ExprKind::Name(n) if n == "hi")
                    )
        ));

        let Statement::Expr(Expr {
            kind: ExprKind::Call {
                args: write_args, ..
            },
            ..
        }) = &stmts[1]
        else {
            panic!("expected write_slice call");
        };
        assert_eq!(write_args[0].pass, Pass::Inout);
        assert!(write_args[0].explicit);
        assert!(matches!(
            &write_args[0].expr.kind,
            ExprKind::Index(base, idx)
                if matches!(&base.kind, ExprKind::Name(n) if n == "a")
                    && matches!(&idx.kind, ExprKind::Binary(op, _, _) if op == "..")
        ));
    }

    #[test]
    fn array_slice_open_range_forms() {
        let source = r#"
fn open_ranges(a: [u8; 8], lo: u64, hi: u64) {
    take(in a[..hi]);
    take(in a[lo..]);
    take(in a[..]);
    take(in a[lo..hi]);
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        assert_eq!(stmts.len(), EXPECTED_OPEN_RANGE_COUNT);
        let expected_bounds = [
            (false, true),  // ..hi
            (true, false),  // lo..
            (false, false), // ..
            (true, true),   // lo..hi
        ];
        for (stmt, (has_lo, has_hi)) in stmts.iter().zip(expected_bounds) {
            let Statement::Expr(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            }) = stmt
            else {
                panic!("expected call statement, got {stmt:?}");
            };
            assert_eq!(args[0].pass, Pass::In);
            let ExprKind::Index(base, idx) = &args[0].expr.kind else {
                panic!("expected Index expr, got {:?}", args[0].expr.kind);
            };
            assert!(matches!(&base.kind, ExprKind::Name(n) if n == "a"));
            let ExprKind::Binary(op, lo, hi) = &idx.kind else {
                panic!("expected `..` binary slice interval, got {:?}", idx.kind);
            };
            assert_eq!(op.as_str(), "..");
            if has_lo {
                assert!(matches!(&lo.kind, ExprKind::Name(n) if n == "lo"));
            } else {
                assert!(matches!(&lo.kind, ExprKind::Literal(Literal::Int(0))));
            }
            if has_hi {
                assert!(matches!(&hi.kind, ExprKind::Name(n) if n == "hi"));
            } else {
                assert!(!matches!(&hi.kind, ExprKind::Name(n) if n == "hi"));
            }
        }
    }

    #[test]
    fn array_nested_index_write() {
        let source = r#"
fn write_matrix(a: [[u64; 4]; 4], i: u64, j: u64, v: u64) {
    a[i][j] = v;
    a[i][j] += 1;
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Expr(Expr {
            kind: ExprKind::Assign(op, lhs, _),
            ..
        }) = &stmts[0]
        else {
            panic!("expected nested index assignment");
        };
        assert_eq!(op.as_str(), "=");
        assert!(matches!(
            &lhs.kind,
            ExprKind::Index(outer, _) if matches!(&outer.kind, ExprKind::Index(_, _))
        ));
    }

    #[test]
    fn array_nested_field_write() {
        let source = r#"
copy struct Entry {
    f: u64,
}
fn write_entry(a: [Entry; 4], i: u64, v: u64) {
    a[i].f = v;
    a[i].f += 2;
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Expr(Expr {
            kind: ExprKind::Assign(op, lhs, _),
            ..
        }) = &stmts[0]
        else {
            panic!("expected nested field assignment");
        };
        assert_eq!(op.as_str(), "=");
        assert!(matches!(
            &lhs.kind,
            ExprKind::Field(base, field)
                if field == "f" && matches!(&base.kind, ExprKind::Index(_, _))
        ));
    }

    #[test]
    fn checked_indexing_read_and_write() {
        let source = r#"
fn checked(s: ChunkSeq[u64], i: u64, v: u64) -> Option[u64] {
    let found = s[?i];
    let ok = s[?i] = v;
    found
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let {
            value: read_expr, ..
        } = &stmts[0]
        else {
            panic!("expected checked index read");
        };
        assert!(
            matches!(
                &read_expr.kind,
                ExprKind::Call { callee, .. }
                    if matches!(&callee.kind, ExprKind::Field(_, m) if m == CHECKED_INDEX)
            ),
            "expected `{CHECKED_INDEX}` lowering, got {:?}",
            read_expr.kind
        );
        let Statement::Let {
            value: write_expr, ..
        } = &stmts[1]
        else {
            panic!("expected checked index write");
        };
        assert!(
            format!("{write_expr:?}").contains(CHECKED_INDEX_MUT),
            "expected `{CHECKED_INDEX_MUT}` in checked index write AST"
        );
    }

    // -----------------------------------------------------------------------
    // 8. Stage 2 / Stage 1 parity constructs
    // -----------------------------------------------------------------------

    #[test]
    fn parity_generic_associated_type_projection_and_nested_array() {
        let source = r#"
fn project[T, U](x: [T as Trait[U]]::Assoc) -> [[T as Trait[U]]::Assoc; 4] {
    [x; 4]
}
"#;
        let parsed = parse_ok(source);
        let Item::Function(func) = &parsed.module.items[0] else {
            panic!("expected function item");
        };
        let proj = as_projection(&func.params[0].ty).expect("param type must be a projection");
        assert_eq!(proj.self_ty, &Type::named("T"));
        assert_eq!(proj.trait_name, Some("Trait"));
        assert_eq!(proj.trait_args, &[Type::named("U")]);
        assert_eq!(proj.assoc, "Assoc");

        let Type::Tuple(elems) = &func.result else {
            panic!(
                "expected tuple-lowered fixed array return type, got {:?}",
                func.result
            );
        };
        assert_eq!(elems.len(), EXPECTED_ARRAY_LEN_FOUR);
        assert!(elems.iter().all(|ty| as_projection(ty).is_some()));
    }

    #[test]
    fn parity_non_copy_named_field_pattern_rest() {
        let source = r#"
struct Packet {
    header: u64,
    payload: String,
}
fn read_header(p: Packet) -> u64 {
    match p {
        Packet { header, .. } => header,
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expr");
        };
        assert!(has_pattern_rest(&arms[0].0));
    }

    #[test]
    fn parity_byte_string_slice_u8_usage() {
        let source = r#"
fn peek_first(in data: Slice[u8]) -> Option[u8] {
    data[?0]
}
fn run() -> Option[u8] {
    let bytes = b"VESPER\x00";
    peek_first(in bytes)
}
"#;
        let parsed = parse_ok(source);
        let Item::Function(run_fn) = &parsed.module.items[1] else {
            panic!("expected run function");
        };
        let (stmts, tail) = block_statements_and_tail(run_fn.body.as_ref().expect("body"));
        assert!(matches!(
            &stmts[0],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Literal(Literal::ByteString(b)),
                    ..
                },
                ..
            } if b == b"VESPER\0"
        ));
        assert!(matches!(
            tail,
            Some(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            }) if args.len() == 1 && args[0].pass == Pass::In && args[0].explicit
        ));
    }

    #[test]
    fn parity_unsuffixed_integer_literal_bindings_and_for_ranges() {
        let valid_source = r#"
fn sum_u8() -> u8 {
    let mut total = 0;
    for i in 0..10 {
        total += i;
    }
    total
}
"#;
        let parsed = parse_ok(valid_source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        assert!(matches!(
            &stmts[0],
            Statement::Let {
                mutable: true,
                ty: Type::Infer,
                value: Expr {
                    kind: ExprKind::Literal(Literal::Int(0)),
                    ..
                },
                ..
            }
        ));
        assert!(matches!(
            &stmts[1],
            Statement::Expr(Expr {
                kind: ExprKind::For {
                    iter,
                    ..
                },
                ..
            }) if matches!(iter.kind, ExprKind::Range { inclusive: false, .. })
        ));
    }

    #[test]
    fn parity_bare_yield_in_gen_fn() {
        let source = r#"
gen fn heartbeat() -> () {
    yield;
    yield;
}
"#;
        let parsed = parse_ok(source);
        assert!(syntax_has_kind(&parsed.syntax(), GENERATOR_KEYWORD));
        let yield_count = collect_syntax_texts(&parsed.syntax(), GENERATOR_KEYWORD)
            .into_iter()
            .filter(|t| t == "yield")
            .count();
        assert_eq!(yield_count, 2);
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|item| matches!(item, Item::Function(f) if f.name == "heartbeat")),
            "expected lowered `heartbeat` generator item"
        );
    }

    // -----------------------------------------------------------------------
    // 9. `ll2_grammar` conflict-freedom (`GRAM-01..06`)
    // -----------------------------------------------------------------------

    #[test]
    fn ll2_grammar_is_valid_with_zero_conflicts() {
        let report = normative_ll2_grammar().verify_ll2();
        assert!(
            report.is_valid_ll2(),
            "normative LL(2) grammar must have 0 conflicts and be well-formed: {report:?}"
        );
        assert!(report.conflicts.is_empty());
    }

    #[test]
    fn ll2_grammar_has_no_undefined_unreachable_or_unproductive_nonterminals() {
        let report = normative_ll2_grammar().verify_ll2();
        assert!(report.undefined_nonterminals.is_empty());
        assert!(report.unreachable_nonterminals.is_empty());
        assert!(report.unproductive_nonterminals.is_empty());
        assert!(report.nonterminal_count > MIN_LL2_NONTERMINALS);
        assert!(report.production_count > MIN_LL2_PRODUCTIONS);
    }

    #[test]
    fn ll2_grammar_covers_script_file_and_shebang() {
        let grammar = normative_ll2_grammar();
        assert_eq!(START_SYMBOL, SCRIPT_FILE_NONTERMINAL);
        assert_eq!(grammar.start, SCRIPT_FILE_NONTERMINAL);
        assert!(grammar.nonterminals().contains(SCRIPT_FILE_NONTERMINAL));

        let script_prods: Vec<_> = grammar
            .productions
            .iter()
            .filter(|prod| prod.lhs == SCRIPT_FILE_NONTERMINAL)
            .collect();
        assert!(
            !script_prods.is_empty(),
            "expected productions for `{SCRIPT_FILE_NONTERMINAL}`"
        );
        assert!(
            script_prods.iter().any(|prod| {
                prod.rhs
                    .iter()
                    .any(|sym| matches!(sym, Symbol::NonTerminal(nt) if *nt == MODULE_NONTERMINAL))
            }),
            "`{SCRIPT_FILE_NONTERMINAL}` must reference `{MODULE_NONTERMINAL}`"
        );
        let header_nonterminals: std::collections::BTreeSet<&str> = script_prods
            .iter()
            .flat_map(|prod| prod.rhs.iter())
            .filter_map(|sym| match sym {
                Symbol::NonTerminal(nt) if *nt != MODULE_NONTERMINAL => Some(*nt),
                _ => None,
            })
            .collect();
        let header_terminals: std::collections::BTreeSet<&str> = grammar
            .productions
            .iter()
            .filter(|prod| {
                prod.lhs == SCRIPT_FILE_NONTERMINAL || header_nonterminals.contains(prod.lhs)
            })
            .flat_map(|prod| prod.rhs.iter())
            .filter_map(|sym| match sym {
                Symbol::Terminal(t) => Some(*t),
                Symbol::NonTerminal(_) => None,
            })
            .collect();
        for required in [UTF8_BOM_TERMINAL, SHEBANG_TERMINAL, INNER_DOC_LINE_TERMINAL] {
            assert!(
                header_terminals.contains(required),
                "`{SCRIPT_FILE_NONTERMINAL}` header productions must reference `{required}`, got {header_terminals:?}"
            );
        }
    }

    #[test]
    fn ll2_grammar_covers_exclusive_and_inclusive_range_patterns() {
        let grammar = normative_ll2_grammar();
        let pattern_prods: Vec<_> = grammar
            .productions
            .iter()
            .filter(|prod| prod.lhs.contains("Pat"))
            .collect();
        let inclusive_range_lhs: std::collections::BTreeSet<&str> = pattern_prods
            .iter()
            .filter(|prod| {
                prod.rhs
                    .iter()
                    .any(|sym| matches!(sym, Symbol::Terminal(t) if *t == INCLUSIVE_RANGE_TERMINAL))
            })
            .map(|prod| prod.lhs)
            .collect();
        assert!(
            !inclusive_range_lhs.is_empty(),
            "LL(2) pattern productions must cover inclusive `{INCLUSIVE_RANGE_TERMINAL}` range patterns"
        );
        let has_exclusive_on_same_lhs = pattern_prods.iter().any(|prod| {
            inclusive_range_lhs.contains(prod.lhs)
                && prod
                    .rhs
                    .iter()
                    .any(|sym| matches!(sym, Symbol::Terminal(t) if *t == EXCLUSIVE_RANGE_TERMINAL))
        });
        assert!(
            has_exclusive_on_same_lhs,
            "LL(2) range-pattern nonterminal(s) {inclusive_range_lhs:?} must cover exclusive `{EXCLUSIVE_RANGE_TERMINAL}` range patterns"
        );
    }

    #[test]
    fn ll2_grammar_defines_core_chapter2_nonterminals() {
        let nonterminals = normative_ll2_grammar().nonterminals();
        for expected in ["Module", "Item", "Expr", "Pat", "Type"] {
            assert!(
                nonterminals.contains(expected),
                "expected core nonterminal `{expected}` in normative LL(2) grammar"
            );
        }
    }

    // -----------------------------------------------------------------------
    // 10. Transcendental `sin`/`cos` source syntax
    // -----------------------------------------------------------------------

    #[test]
    fn transcendental_sin_f64_source_parses_cleanly() {
        let source = transcendental_source("sin_f64").expect("sin_f64 source must exist");
        let parsed = parse_ok(source);
        assert_eq!(parsed.module.items.len(), 1);
        let Item::Function(func) = &parsed.module.items[0] else {
            panic!("expected sin_f64 function item");
        };
        assert_eq!(func.name, "sin_f64");
        assert_eq!(func.params.len(), 1);
        assert_eq!(func.params[0].ty, Type::named("f64"));
        assert_eq!(func.result, Type::named("f64"));
        let (has_nan, has_inf) = has_nan_and_inf_guards(func.body.as_ref().expect("body"));
        assert!(has_nan, "sin_f64 must guard NaN");
        assert!(has_inf, "sin_f64 must guard ±inf");
    }

    #[test]
    fn transcendental_cos_f64_source_parses_cleanly() {
        let source = transcendental_source("cos_f64").expect("cos_f64 source must exist");
        let parsed = parse_ok(source);
        assert_eq!(parsed.module.items.len(), 1);
        let Item::Function(func) = &parsed.module.items[0] else {
            panic!("expected cos_f64 function item");
        };
        assert_eq!(func.name, "cos_f64");
        assert_eq!(func.params.len(), 1);
        assert_eq!(func.params[0].ty, Type::named("f64"));
        assert_eq!(func.result, Type::named("f64"));
        let (has_nan, has_inf) = has_nan_and_inf_guards(func.body.as_ref().expect("body"));
        assert!(has_nan, "cos_f64 must guard NaN");
        assert!(has_inf, "cos_f64 must guard ±inf");
    }

    #[test]
    fn transcendental_sin_f32_and_cos_f32_sources_parse_cleanly() {
        for name in ["sin_f32", "cos_f32"] {
            let source =
                transcendental_source(name).unwrap_or_else(|| panic!("{name} source must exist"));
            let parsed = parse_ok(source);
            assert_eq!(parsed.module.items.len(), 1);
            let Item::Function(func) = &parsed.module.items[0] else {
                panic!("expected {name} function item");
            };
            assert_eq!(func.name, name);
            assert_eq!(func.params.len(), 1);
            assert_eq!(func.params[0].ty, Type::named("f32"));
            assert_eq!(func.result, Type::named("f32"));
        }
    }

    #[test]
    fn transcendental_trig_closure_helpers_parse_cleanly() {
        for root in ["sin_f64", "cos_f64"] {
            let closure = transcendental_closure(root);
            assert!(!closure.is_empty());
            for member in closure {
                let source = transcendental_source(member)
                    .unwrap_or_else(|| panic!("missing source for {member}"));
                let parsed = parse_ok(source);
                assert_eq!(parsed.module.items.len(), 1);
                if member == "float_rem_pio2_f64" {
                    let Item::Function(func) = &parsed.module.items[0] else {
                        panic!("expected float_rem_pio2_f64 function item");
                    };
                    assert_eq!(func.params.len(), 1);
                    assert_eq!(func.params[0].ty, Type::named("f64"));
                    assert_eq!(
                        func.result,
                        Type::Tuple(vec![
                            Type::named("i64"),
                            Type::named("f64"),
                            Type::named("f64"),
                        ])
                    );
                }
            }
        }
    }

    #[test]
    fn transcendental_combined_trig_module_parses_cleanly() {
        let mut seen = std::collections::BTreeSet::new();
        let mut combined = String::new();
        for root in ["sin_f64", "cos_f64", "sin_f32", "cos_f32"] {
            for member in transcendental_closure(root) {
                if seen.insert(member) {
                    let source = transcendental_source(member)
                        .unwrap_or_else(|| panic!("missing source for {member}"));
                    combined.push_str(source);
                    combined.push('\n');
                }
            }
        }
        let parsed = parse_ok(&combined);
        assert_eq!(parsed.module.items.len(), seen.len());
    }
}

mod tier2_boundary_and_corner_cases {
    use super::*;

    // -----------------------------------------------------------------------
    // Integer & float extremes
    // -----------------------------------------------------------------------

    #[test]
    fn boundary_u128_max_parses_as_wide_int() {
        let source = "fn max_u128() -> u128 { 340282366920938463463374607431768211455u128 }";
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let tail_expr = tail.expect("expected tail expression");
        assert_eq!(unwrap_literal(tail_expr), &Literal::WideInt(u128::MAX));
    }

    #[test]
    fn boundary_i128_min_and_i8_min_negated() {
        let source = r#"
fn mins() -> (i128, i8) {
    let a: i128 = -170141183460469231731687303715884105728i128;
    let b: i8 = -128i8;
    (a, b)
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        let Statement::Let { value: v_i128, .. } = &stmts[0] else {
            panic!("expected i128 let");
        };
        assert_eq!(unwrap_literal(v_i128), &Literal::Int(i128::MIN));
        let Statement::Let { value: v_i8, .. } = &stmts[1] else {
            panic!("expected i8 let");
        };
        assert_eq!(unwrap_literal(v_i8), &Literal::Int(i128::from(i8::MIN)));
    }

    #[test]
    fn boundary_u128_and_i128_literal_overflow_rejected() {
        for bad in [
            "fn f() { let a = 340282366920938463463374607431768211456; }",
            "fn f() { let a = -170141183460469231731687303715884105729; }",
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected overflow diagnostic for wide integer literal: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_suffixed_small_int_overflow_rejected() {
        for bad in ["fn f() { let a = 256u8; }", "fn f() { let a = 128i8; }"] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected overflow diagnostic for suffixed integer literal: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_hex_underscore_after_prefix_vs_binary_and_octal() {
        // Per content.typ:550, hex permits `_` after `0x` (`/0[xX][0-9a-fA-F_]+/`),
        // while binary and octal require a digit immediately after the prefix.
        let hex_ok = "fn f() -> u8 { 0x_1 }";
        let parsed_hex = parse_ok(hex_ok);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed_hex));
        assert_eq!(unwrap_literal(tail.expect("tail")), &Literal::Int(1));

        for bad in ["fn f() { let a = 0b_1; }", "fn f() { let a = 0o_7; }"] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for invalid radix literal: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_invalid_floats_leading_or_trailing_dot_rejected() {
        for bad in ["fn f() { let a = .5; }", "fn f() { let a = 1.; }"] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for invalid float literal: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    // -----------------------------------------------------------------------
    // String, char & byte literal boundaries
    // -----------------------------------------------------------------------

    #[test]
    fn boundary_invalid_unicode_surrogate_and_out_of_range_rejected() {
        for bad in [
            r#"fn f() { let c = '\u{D800}'; }"#,
            r#"fn f() { let c = '\u{110000}'; }"#,
            r#"fn f() { let s = "\u{DFFF}"; }"#,
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for invalid Unicode escape: {bad}"
            );
        }
    }

    #[test]
    fn boundary_unicode_escape_rejected_in_byte_and_byte_string_literals() {
        for bad in [
            r#"fn f() { let b = b'\u{41}'; }"#,
            r#"fn f() { let s = b"\u{41}"; }"#,
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for Unicode escape in byte literal: {bad}"
            );
        }
    }

    #[test]
    fn boundary_multi_char_empty_and_invalid_escapes_rejected() {
        for bad in [
            "fn f() { let c = 'ab'; }",
            "fn f() { let c = ''; }",
            r#"fn f() { let c = '\xZZ'; }"#,
            r#"fn f() { let s = "\q"; }"#,
            "fn f() { let b = b'λ'; }",
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for invalid char/byte/string literal: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_unclosed_raw_string_rejected() {
        let bad = r##"fn f() { let s = r#"abc"; }"##;
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "expected diagnostic for unclosed raw string"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    #[test]
    fn boundary_bad_multiline_indentation_rejected() {
        let bad = concat!(
            "fn f() {\n",
            "    let s = \"\"\"\n",
            "  too_shallow\n",
            "        \"\"\";\n",
            "}\n",
        );
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "expected diagnostic for under-indented multiline string"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    // -----------------------------------------------------------------------
    // Script header boundaries
    // -----------------------------------------------------------------------

    #[test]
    fn boundary_mid_file_bom_rejected() {
        let bad = format!("fn f() {{}}\n{UTF8_BOM}fn g() {{}}\n");
        let parsed = parse(&bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "mid-file UTF-8 BOM must be rejected"
        );
    }

    #[test]
    fn boundary_mid_file_shebang_rejected() {
        let bad = "fn f() {}\n#!/usr/bin/env vesper\n";
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "mid-file shebang must be rejected"
        );
    }

    #[test]
    fn boundary_misplaced_shebang_and_bom_rejected() {
        let bom_after_shebang = format!("#!/usr/bin/env vesper\n{UTF8_BOM}fn f() {{}}\n");
        for bad in [
            "\n#!/usr/bin/env vesper\nfn f() {}\n",
            "// comment\n#!/usr/bin/env vesper\nfn f() {}\n",
            "#!/usr/bin/env vesper\n#!/usr/bin/env other\nfn f() {}\n",
            bom_after_shebang.as_str(),
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected diagnostic for misplaced shebang/BOM: {bad:?}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_misplaced_inner_doc_after_item_rejected() {
        let bad = "fn f() {}\n//! misplaced inner doc comment\n";
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "expected diagnostic for misplaced `//!` inner doc comment after item"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    // -----------------------------------------------------------------------
    // Range pattern boundaries
    // -----------------------------------------------------------------------

    #[test]
    fn boundary_exclusive_range_pattern_unit_span_parses() {
        let source = r#"
fn single_element(x: u8) -> u8 {
    match x {
        0..1 => 1,
        _ => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::DotDot));
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expr");
        };
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(0)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(1)))
        ));
    }

    #[test]
    fn boundary_empty_and_inverted_range_patterns_parsed_for_semantic_check() {
        let source = r#"
fn degenerate_ranges(x: u8) -> u8 {
    match x {
        5..5 => 1,
        5..3 => 2,
        5..=3 => 3,
        _ => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expr");
        };
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(5)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(5)))
        ));
        assert!(matches!(
            &arms[1].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(5)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(3)))
        ));
        assert!(matches!(
            &arms[2].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: true,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(5)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(3)))
        ));
    }

    #[test]
    fn boundary_open_or_chained_range_patterns_rejected() {
        for bad in [
            "fn f(x: u8) -> u8 { match x { ..5 => 1, _ => 0 } }",
            "fn f(x: u8) -> u8 { match x { 5.. => 1, _ => 0 } }",
            "fn f(x: u8) -> u8 { match x { 1..2..3 => 1, _ => 0 } }",
            "fn f(x: u8) -> u8 { match x { 1..=2..=3 => 1, _ => 0 } }",
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "expected syntax diagnostic for malformed range pattern: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    // -----------------------------------------------------------------------
    // Invalid syntax & limits (graceful diagnostics, never panics)
    // -----------------------------------------------------------------------

    #[test]
    fn boundary_copy_gen_fn_rejected() {
        let bad = "copy gen fn bad() -> u64 { yield 1; }";
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "`copy gen fn` must be rejected"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    #[test]
    fn boundary_out_of_context_yield_rejected() {
        for bad in ["fn f() { yield 1; }", "fn g() { yield; }"] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "out-of-context yield must be rejected: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_wrapping_assign_invalid_lhs_rejected() {
        let bad = "fn f(mut a: [u64; 4]) { a[0] +%= 1; }";
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "indexed LHS for `+%=` must emit a syntax error"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    #[test]
    fn boundary_bare_underscore_expr_outside_pipeline_rejected() {
        let bad = "fn f() { let x = _; }";
        let parsed = parse_surface_with_limits(bad, ParseLimits::default())
            .expect("surface parse should stay within default limits");
        assert!(
            !parsed.diagnostics.is_empty(),
            "bare `_` outside a pipeline argument must be rejected"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    #[test]
    fn boundary_closure_with_return_type_requires_block_body() {
        let bad = "fn f() { let g = |x: i64| -> i64 x + 1; }";
        let parsed = parse(bad);
        assert!(
            !parsed.diagnostics.is_empty(),
            "closure with `-> T` and non-block body must be rejected"
        );
        assert_eq!(parsed.syntax().text().to_string(), bad);
    }

    #[test]
    fn boundary_parse_limits_max_depth_graceful() {
        let deep = format!(
            "fn f() -> u64 {{ {}0{} }}",
            "(".repeat(EXCESSIVE_NESTING_DEPTH),
            ")".repeat(EXCESSIVE_NESTING_DEPTH),
        );
        let limits = ParseLimits {
            max_depth: TIGHT_MAX_DEPTH,
            ..ParseLimits::default()
        };
        let parsed = parse_with_limits(&deep, limits).expect("within byte/token limits");
        assert!(
            !parsed.diagnostics.is_empty(),
            "exceeding max_depth must produce a diagnostic without panicking"
        );
        assert_eq!(parsed.syntax().text().to_string(), deep);
    }

    #[test]
    fn boundary_lex_limits_source_bytes_and_tokens_graceful() {
        let source = "fn f() -> u64 { 1 + 2 + 3 + 4 + 5 }";
        let byte_limits = LexLimits {
            max_source_bytes: TIGHT_SOURCE_BYTE_LIMIT,
            ..LexLimits::default()
        };
        let byte_err = lex_with_limits(source, byte_limits)
            .expect_err("source exceeding max_source_bytes must fail preflight");
        assert_eq!(byte_err.kind, LexLimitKind::SourceBytes);

        let token_limits = LexLimits {
            max_tokens: TIGHT_TOKEN_LIMIT,
            ..LexLimits::default()
        };
        let token_res = lex_with_limits(source, token_limits)
            .expect("source within byte limit should return Lexed with limit set");
        let limit = token_res.limit.expect("token limit must be recorded");
        assert_eq!(limit.kind, LexLimitKind::Tokens);
        assert!(!token_res.diagnostics.is_empty());
    }

    #[test]
    fn boundary_unclosed_delimiters_and_reserved_pass_keywords() {
        let unclosed = "fn f() { let x = (1 + [2; }";
        let parsed_unclosed = parse(unclosed);
        assert!(!parsed_unclosed.diagnostics.is_empty());
        assert_eq!(parsed_unclosed.syntax().text().to_string(), unclosed);

        for bad in [
            "fn f() { let in = 1; }",
            "fn g() { let out = 2; }",
            "fn h() { let sink = 3; }",
            "fn k() { let inout = 4; }",
        ] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "reserved pass keyword as unescaped ident must be rejected: {bad}"
            );
        }
    }

    #[test]
    fn boundary_malformed_const_decls_rejected() {
        for bad in ["const bad: i64 = 1;", "const BAD = 1;"] {
            let parsed = parse(bad);
            assert!(
                !parsed.diagnostics.is_empty(),
                "malformed const decl must be rejected: {bad}"
            );
            assert_eq!(parsed.syntax().text().to_string(), bad);
        }
    }

    #[test]
    fn boundary_payne_hanek_large_angle_reduction_path_present() {
        // Per content.typ:652 and M2, `sin_f64` / `float_rem_pio2_f64` must include
        // a Payne-Hanek large-argument reduction path for `|x| >= 2^20 * pi/2` beyond
        // the 3-step Cody-Waite medium-argument path.
        let closure = transcendental_closure("sin_f64");
        let rem_source =
            transcendental_source("float_rem_pio2_f64").expect("float_rem_pio2_f64 must exist");
        let parsed = parse_ok(rem_source);
        let body = first_fn_body(&parsed);
        let has_large_arg_helper = closure.len() > CODY_WAITE_ONLY_CLOSURE_LEN;
        let has_large_arg_branch = count_if_exprs(body) > CODY_WAITE_IF_COUNT;
        assert!(
            has_large_arg_helper || has_large_arg_branch,
            "sin_f64 / float_rem_pio2_f64 must include a Payne-Hanek large-argument reduction path (closure={closure:?}, if_count={})",
            count_if_exprs(body)
        );
    }
}

mod tier3_cross_feature_combinations {
    use super::*;

    #[test]
    fn combo_exclusive_ranges_or_patterns_guards_and_const_bounds() {
        let source = r#"
const LOW: u8 = 0;
const MID: u8 = 10;
const HIGH: u8 = 20;
fn bucket(code: u8, active: bool) -> u8 {
    match code {
        LOW..MID if active => 1,
        10..20 | 30 | 31 => 2,
        HIGH..=255 => 3,
        _ => 0,
    }
}
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["LOW", "MID", "HIGH"]);
        assert!(has_token_kind(source, TokenKind::DotDot));
        assert!(has_token_kind(source, TokenKind::DotDotEq));
        let (_, tail) = block_statements_and_tail(fn_body(&parsed, "bucket"));
        let Some(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = tail
        else {
            panic!("expected match expression");
        };
        assert_eq!(arms.len(), EXPECTED_BUCKET_ARM_COUNT);
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: false,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(0)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(10)))
        ));
        assert!(arms[0].1.match_guard().is_some());
        assert!(arms[1].0.has_alternatives());
        assert!(matches!(
            &arms[2].0.kind,
            PatternKind::Range {
                first,
                last,
                inclusive: true,
            } if matches!(first.kind, PatternKind::Literal(Literal::Int(20)))
                && matches!(last.kind, PatternKind::Literal(Literal::Int(255)))
        ));
    }

    #[test]
    fn combo_array_slice_views_nested_writes_handle_and_region() {
        let source = r#"
effect Audit {
    fn note(v: u64) -> ();
}
copy struct Cell {
    val: u64,
}
fn process(grid: [[u64; 4]; 4], cells: [Cell; 4], lo: u64, hi: u64) -> u64 {
    handle Audit in {
        region scratch(cap = 4096) {
            grid[0][1] = 9;
            cells[0].val = 7;
            inspect(in grid[0][lo..hi]);
            mutate(inout cells[..]);
            Audit::note(cells[0].val);
            grid[0][1] + cells[0].val
        }
    } with {
        note(v, k) => k(()),
    }
}
"#;
        let parsed = parse_ok(source);
        let (_, tail) = block_statements_and_tail(first_fn_body(&parsed));
        let Some(Expr {
            kind:
                ExprKind::Handle {
                    effect,
                    body: handle_body,
                    ..
                },
            ..
        }) = tail
        else {
            panic!("expected outer Handle expression");
        };
        assert_eq!(effect.name, "Audit");
        let (_, handle_tail) = block_statements_and_tail(handle_body);
        let Some(Expr {
            kind:
                ExprKind::Handle {
                    effect: reg_eff,
                    body: reg_body,
                    ret: reg_ret,
                    ..
                },
            ..
        }) = handle_tail
        else {
            panic!("expected nested region Handle expression");
        };
        assert_eq!(reg_eff.name, REGION_EFFECT);
        assert!(matches!(
            &reg_ret.pats[0].kind,
            PatternKind::Bind(b) if b == EXPECTED_POSITIONAL_CAP_BYTES
        ));
        let (reg_stmts, _) = block_statements_and_tail(reg_body);
        assert!(matches!(
            &reg_stmts[0],
            Statement::Expr(Expr {
                kind: ExprKind::Assign(op, lhs, _),
                ..
            }) if op == "="
                && matches!(&lhs.kind, ExprKind::Index(inner, _) if matches!(&inner.kind, ExprKind::Index(_, _)))
        ));
        assert!(matches!(
            &reg_stmts[1],
            Statement::Expr(Expr {
                kind: ExprKind::Assign(op, lhs, _),
                ..
            }) if op == "="
                && matches!(&lhs.kind, ExprKind::Field(base, f) if f == "val" && matches!(&base.kind, ExprKind::Index(_, _)))
        ));
        assert!(matches!(
            &reg_stmts[2],
            Statement::Expr(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            }) if args.len() == 1 && args[0].pass == Pass::In && args[0].explicit
        ));
        assert!(matches!(
            &reg_stmts[3],
            Statement::Expr(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            }) if args.len() == 1 && args[0].pass == Pass::Inout && args[0].explicit
        ));
    }

    #[test]
    fn combo_multiline_raw_byte_strings_and_script_header() {
        let header = format!(
            concat!(
                "{bom}#!/usr/bin/env vesper\n",
                "//! Script combining string forms.\n",
            ),
            bom = UTF8_BOM
        );
        let source = format!(
            concat!(
                "{header}",
                "fn banners() -> Slice[u8] {{\n",
                "    let raw = r#\"path = \"C:\\vesper\"\"#;\n",
                "    let doc = \"\"\"\n",
                "        header\n",
                "        body\n",
                "        \"\"\";\n",
                "    b\"MAGIC\\x01\\0\"\n",
                "}}\n",
            ),
            header = header
        );
        assert_eq!(script_header_end(&source), header.len());
        let parsed = parse_ok(&source);
        assert!(has_token_kind(&source, TokenKind::Bom));
        assert!(has_token_kind(&source, TokenKind::Shebang));
        assert!(has_token_kind(&source, TokenKind::ByteString));
        assert!(parsed.syntax().text().to_string().contains("//! Script"));
        assert_eq!(parsed.module.items.len(), 1);
        let (stmts, tail) = block_statements_and_tail(first_fn_body(&parsed));
        assert!(matches!(
            &stmts[0],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Literal(Literal::String(s)),
                    ..
                },
                ..
            } if s == "path = \"C:\\vesper\""
        ));
        assert!(matches!(
            &stmts[1],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Literal(Literal::String(s)),
                    ..
                },
                ..
            } if s == "header\nbody"
        ));
        assert!(matches!(
            tail,
            Some(Expr {
                kind: ExprKind::Literal(Literal::ByteString(b)),
                ..
            }) if b == &[b'M', b'A', b'G', b'I', b'C', 0x01, 0]
        ));
    }

    #[test]
    fn combo_generic_assoc_projection_const_array_where_and_with_model() {
        let source = r#"
const LANES: usize = 4;
trait Codec[U] {
    type Word: copy;
    fn encode(in self, u: U) -> Self::Word;
}
fn pack[T, U](x: [T as Codec[U]]::Word) -> [[T as Codec[U]]::Word; LANES]
where
    T: Codec[U],
{
    with model FastCodec {
        [x; 4]
    }
}
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["LANES"]);
        assert!(parsed.module.symbolic_array_lengths);
        assert!(
            parsed
                .module
                .trait_bounds
                .iter()
                .any(|b| b.owner == "pack" && b.param == "T" && b.trait_ref.name == "Codec"),
            "expected `where T: Codec[U]` bound on `pack`, got {:?}",
            parsed.module.trait_bounds
        );
        assert!(
            parsed
                .module
                .model_uses
                .iter()
                .any(|m| m.model == "FastCodec"),
            "expected `with model FastCodec` in module.model_uses"
        );
        let func = parsed
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == "pack" => Some(f),
                _ => None,
            })
            .expect("expected pack function");
        assert!(as_projection(&func.params[0].ty).is_some());
        let Type::Named(arr_name, args) = &func.result else {
            panic!("expected symbolic array return type, got {:?}", func.result);
        };
        assert_eq!(arr_name, ARRAY_LENGTH_TYPE_NAME);
        assert_eq!(args.len(), 2);
        assert!(
            as_projection(&args[0]).is_some(),
            "expected return element type to be a projection, got {:?}",
            args[0]
        );
        assert_eq!(args[1], Type::named("LANES"));
    }

    #[test]
    fn combo_generators_handle_option_fallback_and_pipelines() {
        let source = r#"
effect Log {
    fn record(v: u64) -> ();
}
gen fn feed(opt: Option[u64], extra: Stream) -> u64 {
    let base = opt ?? 10;
    yield base;
    yield;
    yield from extra;
}
fn drive(opt: Option[u64], extra: Stream, cfg: u64) -> u64 {
    handle Log in {
        let mut s = feed(opt, extra);
        let first = s.next() ?? 1;
        Log::record(first);
        first |> normalize(_, in cfg) |?> finalize(_) ?? 0
    } with {
        record(x, k) => k(()),
    }
}
"#;
        let parsed = parse_surface_ok(source);
        assert!(syntax_has_kind(&parsed.syntax(), GENERATOR_KEYWORD));
        assert!(syntax_has_kind(&parsed.syntax(), PIPE_EXPR));
        assert!(has_token_kind(source, TokenKind::Coalesce));
        let text = parsed.syntax().text().to_string();
        assert!(text.contains("handle Log in"));
        assert!(text.contains("feed(opt, extra)"));
        assert!(text.contains("|?> finalize(_)"));
    }

    #[test]
    fn combo_pattern_rests_struct_update_if_let_while_let_and_let_else() {
        let source = r#"
struct Config {
    host: u64,
    port: u16,
    retries: u8,
}
fn reconfigure(opt: Option[Config]) -> Config {
    let Option::Some(base) = opt else {
        return Config { host: 0, port: 80, retries: 1 };
    };
    let updated = Config { port: 443, ..base };
    if let Config { port, .. } = updated {
        let mut n = port;
        while let Option::Some(step) = next_step(n) {
            n = step;
        }
    }
    updated
}
"#;
        let parsed = parse_ok(source);
        let (stmts, _) = block_statements_and_tail(first_fn_body(&parsed));
        assert!(matches!(
            &stmts[0],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Match { .. },
                    ..
                },
                ..
            }
        ));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Struct { fields, .. },
                    ..
                },
            ..
        } = &stmts[1]
        else {
            panic!("expected struct update expression");
        };
        assert!(fields.iter().any(|(name, _)| name == STRUCT_BASE));
        let Statement::Expr(Expr {
            kind: ExprKind::Match { arms, .. },
            ..
        }) = &stmts[2]
        else {
            panic!("expected lowered `if let` Match at stmts[2]");
        };
        assert!(has_pattern_rest(&arms[0].0));
        let (if_let_stmts, if_let_tail) = block_statements_and_tail(&arms[0].1);
        let has_loop = if_let_stmts.iter().any(|s| {
            matches!(
                s,
                Statement::Expr(Expr {
                    kind: ExprKind::Loop(_),
                    ..
                })
            )
        }) || matches!(
            if_let_tail,
            Some(Expr {
                kind: ExprKind::Loop(_),
                ..
            })
        );
        assert!(
            has_loop,
            "expected lowered `while let` loop inside `if let` body"
        );
    }

    #[test]
    fn combo_wrapping_saturating_casts_for_loops_and_test_block() {
        let source = r#"
fn accumulate(limit: u8) -> u16 {
    let mut acc: u16 = 0;
    for i in 0..=limit {
        let wide: u16 = i :> u16;
        let clamped: u16 = wide +| 1u16;
        acc +%= clamped;
    }
    acc as| u16
}
test {
    @case("accumulates small bound")
    fn check_acc() -> u16 {
        accumulate(4u8)
    }
}
"#;
        let parsed = parse_tests_ok(source);
        assert_eq!(parsed.module.items.len(), 2);
        let (stmts, tail) = block_statements_and_tail(fn_body(&parsed, "accumulate"));
        let Statement::Expr(Expr {
            kind: ExprKind::For { iter, body, .. },
            ..
        }) = &stmts[1]
        else {
            panic!("expected for loop");
        };
        assert!(matches!(
            iter.kind,
            ExprKind::Range {
                inclusive: true,
                ..
            }
        ));
        let (loop_stmts, _) = block_statements_and_tail(body);
        assert!(matches!(
            &loop_stmts[1],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Binary(op, _, _),
                    ..
                },
                ..
            } if op == "+|"
        ));
        assert!(matches!(
            &loop_stmts[2],
            Statement::Expr(Expr {
                kind: ExprKind::Assign(op, _, rhs),
                ..
            }) if op == "=" && matches!(&rhs.kind, ExprKind::Binary(bop, _, _) if bop == "+%")
        ));
        assert!(tail.is_some());
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|item| matches!(item, Item::Function(f) if f.name == "check_acc"))
        );
        assert!(parsed.syntax().text().to_string().contains("@case("));
    }

    #[test]
    fn combo_contextual_keywords_raw_idents_and_tag_ident() {
        let source = r#"
struct Row {
    state: u64,
    eff: u32,
    gen: u8,
}
fn handle(state: u64, with: u64, r#in: u8, r#out: u8) -> u64 {
    let yield = state +% with;
    let copy = r#in :> u64 +% r#out :> u64;
    let tag = hex"cafe babe";
    let row = Row { state: yield, eff: 1, gen: r#in };
    row.state +% copy
}
"#;
        let parsed_surface = parse_surface_ok(source);
        assert!(syntax_has_kind(&parsed_surface.syntax(), TAGGED_LITERAL));

        let core_source = r#"
struct Row {
    state: u64,
    eff: u32,
    gen: u8,
}
fn handle(state: u64, with: u64, r#in: u8, r#out: u8) -> u64 {
    let yield = state +% with;
    let copy = r#in :> u64 +% r#out :> u64;
    let row = Row { state: yield, eff: 1, gen: r#in };
    row.state +% copy
}
"#;
        let parsed = parse_ok(core_source);
        let Item::Function(func) = &parsed.module.items[1] else {
            panic!("expected `handle` function item");
        };
        assert_eq!(func.name, "handle");
        let param_names: Vec<&str> = func.params.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(param_names, ["state", "with", "in", "out"]);
        let (stmts, _) = block_statements_and_tail(func.body.as_ref().expect("body"));
        assert!(matches!(
            &stmts[0],
            Statement::Let { pat, .. } if matches!(&pat.kind, PatternKind::Bind(n) if n == "yield")
        ));
        assert!(matches!(
            &stmts[1],
            Statement::Let { pat, .. } if matches!(&pat.kind, PatternKind::Bind(n) if n == "copy")
        ));
    }
}

mod tier4_real_world_scenarios {
    use super::*;

    const PACKET_PARSER_ITEM_COUNT: usize = 5;
    const DSP_PIPELINE_ITEM_COUNT: usize = 3;
    const STATE_MACHINE_ITEM_COUNT: usize = 6;
    const CONFIG_LOADER_ITEM_COUNT: usize = 4;
    const LEDGER_ITEM_COUNT: usize = 5;

    #[test]
    fn scenario_1_network_packet_parser_and_validator() {
        let header = format!(
            concat!(
                "{bom}#!/usr/bin/env vesper\n",
                "//! Deterministic L4 packet parser and validator.\n",
            ),
            bom = UTF8_BOM
        );
        let source = format!(
            concat!(
                "{header}",
                "const MAGIC_LEN: usize = 4;\n",
                "const MAX_PAYLOAD: usize = 64;\n",
                "const PROTO_OK: u8 = 1;\n",
                "copy struct Header {{\n",
                "    version: u8,\n",
                "    proto: u8,\n",
                "    length: u16,\n",
                "}}\n",
                "struct Frame {{\n",
                "    hdr: Header,\n",
                "    bytes: [u8; MAX_PAYLOAD],\n",
                "}}\n",
                "fn validate_magic(in slice: Slice[u8]) -> bool {{\n",
                "    let expected = b\"VSP\\x01\";\n",
                "    let first = slice[?0] ?? 0u8;\n",
                "    let exp0 = expected[?0] ?? 0u8;\n",
                "    first == exp0\n",
                "}}\n",
                "fn parse_frame(frame: Frame, err: u32) -> u16 {{\n",
                "    let Frame {{ hdr, .. }} = frame;\n",
                "    let kind = match hdr.version {{\n",
                "        1..4 if hdr.proto == PROTO_OK => 1u16,\n",
                "        4..=7 => 2u16,\n",
                "        _ => 0u16,\n",
                "    }};\n",
                "    frame.bytes[0] = hdr.version;\n",
                "    let ok = validate_magic(in frame.bytes[0..MAGIC_LEN]);\n",
                "    if ok {{ kind +| hdr.length }} else {{ Option::None !? err }}\n",
                "}}\n",
            ),
            header = header
        );
        assert_eq!(script_header_end(&source), header.len());
        let parsed = parse_ok(&source);
        assert_eq!(
            constant_names(&parsed),
            ["MAGIC_LEN", "MAX_PAYLOAD", "PROTO_OK"]
        );
        assert!(parsed.module.items.len() >= PACKET_PARSER_ITEM_COUNT);
        assert!(parsed.module.symbolic_array_lengths);
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|i| matches!(i, Item::Adt(a) if a.name == "Header" && a.mode == Mode::Copy))
        );
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|i| matches!(i, Item::Adt(a) if a.name == "Frame"))
        );
        let _ = fn_body(&parsed, "validate_magic");
        let (stmts, _) = block_statements_and_tail(fn_body(&parsed, "parse_frame"));
        assert!(matches!(
            &stmts[0],
            Statement::Let { pat, .. } if has_pattern_rest(pat)
        ));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms, .. },
                    ..
                },
            ..
        } = &stmts[1]
        else {
            panic!("expected version match in parse_frame");
        };
        assert!(matches!(
            &arms[0].0.kind,
            PatternKind::Range {
                inclusive: false,
                ..
            }
        ));
        assert!(arms[0].1.match_guard().is_some());
        assert!(matches!(
            &arms[1].0.kind,
            PatternKind::Range {
                inclusive: true,
                ..
            }
        ));
        assert!(matches!(
            &stmts[3],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Call { args, .. },
                    ..
                },
                ..
            } if args.len() == 1 && args[0].pass == Pass::In && args[0].explicit
        ));
    }

    #[test]
    fn scenario_2_realtime_dsp_trig_signal_pipeline() {
        let source = r#"
const TAPS: usize = 8;
const SCRATCH_BYTES: u64 = 65_536;
fn fir_step(in coeffs: Slice[f64], in samples: Slice[f64], phase: f64) -> f64 {
    let mut acc: f64 = 0.0;
    for i in 0..TAPS {
        let c = coeffs[?i] ?? 0.0;
        let s = samples[?i] ?? 0.0;
        acc = acc + c * s;
    }
    acc * cos_f64(phase) + sin_f64(phase)
}
fn run_dsp(coeffs: [f64; TAPS], samples: [f64; TAPS], gain: u8) -> f64 {
    region dsp_arena(cap = 65_536) {
        let scaled: u8 = gain *| 2u8;
        let phase: f64 = nearest_f64(scaled);
        samples[0] = samples[0] + 0.5;
        fir_step(in coeffs[..], in samples[0..TAPS], phase)
    }
}
"#;
        let parsed = parse_ok(source);
        assert_eq!(constant_names(&parsed), ["TAPS", "SCRATCH_BYTES"]);
        assert!(parsed.module.items.len() >= DSP_PIPELINE_ITEM_COUNT);
        assert!(parsed.module.symbolic_array_lengths);
        let (_, fir_tail) = block_statements_and_tail(fn_body(&parsed, "fir_step"));
        let fir_tail_dbg = format!("{fir_tail:?}");
        assert!(fir_tail_dbg.contains("cos_f64"));
        assert!(fir_tail_dbg.contains("sin_f64"));
        let (_, dsp_tail) = block_statements_and_tail(fn_body(&parsed, "run_dsp"));
        let Some(Expr {
            kind: ExprKind::Handle { effect, body, .. },
            ..
        }) = dsp_tail
        else {
            panic!("expected region Handle in run_dsp");
        };
        assert_eq!(effect.name, REGION_EFFECT);
        let (_, reg_tail) = block_statements_and_tail(body);
        assert!(matches!(
            reg_tail,
            Some(Expr {
                kind: ExprKind::Call { args, .. },
                ..
            }) if args.len() == 3 && args[0].pass == Pass::In && args[1].pass == Pass::In
        ));

        let piped_source = r#"
fn dsp_pipe(coeffs: [f64; 8], samples: [f64; 8], phase: f64) -> f64 {
    phase |> fir_step(in coeffs[..], in samples[0..8], _) |> clamp_f64(_)
}
"#;
        let parsed_pipe = parse_surface_ok(piped_source);
        assert!(syntax_has_kind(&parsed_pipe.syntax(), PIPE_EXPR));
    }

    #[test]
    fn scenario_3_generic_state_machine_and_effect_stream_processor() {
        let source = r#"
effect Emit {
    fn send(code: u64) -> ();
}
effect Metric {
    fn bump(n: u64) -> ();
}
effect alias StreamEff = [Emit, Metric];
trait Machine[Evt] {
    type Output: copy;
    fn step(inout self, ev: Evt) -> Self::Output;
}
gen fn drive_events(limit: u64) -> u64 {
    for i in 0..limit {
        yield i;
        yield;
    }
}
fn run_machine[M, E](
    inout m: M,
    ev: E,
    limit: u64,
) -> [M as Machine[E]]::Output
where
    M: Machine[E],
{
    handle e: Emit, mt: Metric in {
        let mut events = drive_events(limit);
        while let Option::Some(code) = events.next() {
            Emit::send(code);
            Metric::bump(1);
        }
        Machine::step(inout m, ev)
    } with {
        e::send(code, k) => k(()),
        mt::bump(n, k) => k(()),
    }
}
"#;
        let parsed = parse_ok(source);
        assert!(parsed.module.items.len() >= STATE_MACHINE_ITEM_COUNT);
        assert!(syntax_has_kind(&parsed.syntax(), GENERATOR_KEYWORD));
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|i| matches!(i, Item::Effect(e) if e.name == "Emit"))
        );
        assert!(
            parsed
                .syntax()
                .text()
                .to_string()
                .contains("effect alias StreamEff = [Emit, Metric];")
        );
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|i| matches!(i, Item::Trait(t) if t.name == "Machine"))
        );
        let run_fn = parsed
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == "run_machine" => Some(f),
                _ => None,
            })
            .expect("expected run_machine function");
        assert!(as_projection(&run_fn.result).is_some());
        let (_, tail) = block_statements_and_tail(run_fn.body.as_ref().expect("body"));
        assert!(matches!(
            tail,
            Some(Expr {
                kind: ExprKind::Handle { effect, .. },
                ..
            }) if effect.name == "Emit" && effect.label.as_deref() == Some("e")
        ));
    }

    #[test]
    fn scenario_4_configuration_and_manifest_loader() {
        let source = concat!(
            "#!/usr/bin/env vesper\n",
            "//! Manifest loader with raw/multiline strings and value enums.\n",
            "@export(abi 3)\n",
            "pub const MANIFEST_SCHEMA: u32 = 2;\n",
            "pub enum LogLevel: u8 {\n",
            "    Error = 0,\n",
            "    Warn = 1,\n",
            "    Info = 2,\n",
            "    Debug = 3,\n",
            "}\n",
            "enum Entry {\n",
            "    Port(u16),\n",
            "    Disabled,\n",
            "}\n",
            "fn load_config(entry: Option[Entry], level: u8) -> u16 {\n",
            "    let Option::Some(val) = entry else {\n",
            "        return 0;\n",
            "    };\n",
            "    let default_path = r#\"/etc/vesper/\"main\".toml\"#;\n",
            "    let banner = \"\"\"\n",
            "        vesper-config\n",
            "        loaded\n",
            "        \"\"\";\n",
            "    let sev = match level {\n",
            "        LogLevel::Error | LogLevel::Warn => 1u16,\n",
            "        LogLevel::Info | LogLevel::Debug => 2u16,\n",
            "        _ => 0u16,\n",
            "    };\n",
            "    if let Entry::Port(p) = val {\n",
            "        p +| sev\n",
            "    } else {\n",
            "        0u16\n",
            "    }\n",
            "}\n",
        );
        let parsed = parse_ok(source);
        assert!(has_token_kind(source, TokenKind::Shebang));
        assert!(
            parsed
                .syntax()
                .text()
                .to_string()
                .contains("@export(abi 3)")
        );
        assert_eq!(
            constant_names(&parsed),
            [
                "MANIFEST_SCHEMA",
                "LogLevel::Error",
                "LogLevel::Warn",
                "LogLevel::Info",
                "LogLevel::Debug",
            ]
        );
        assert!(parsed.module.items.len() >= CONFIG_LOADER_ITEM_COUNT);
        assert!(
            parsed
                .module
                .items
                .iter()
                .any(|i| matches!(i, Item::Adt(a) if a.name == "Entry"))
        );
        let (stmts, tail) = block_statements_and_tail(fn_body(&parsed, "load_config"));
        assert!(matches!(
            &stmts[0],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Match { .. },
                    ..
                },
                ..
            }
        ));
        assert!(matches!(
            &stmts[1],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Literal(Literal::String(s)),
                    ..
                },
                ..
            } if s == "/etc/vesper/\"main\".toml"
        ));
        assert!(matches!(
            &stmts[2],
            Statement::Let {
                value: Expr {
                    kind: ExprKind::Literal(Literal::String(s)),
                    ..
                },
                ..
            } if s == "vesper-config\nloaded"
        ));
        let Statement::Let {
            value:
                Expr {
                    kind: ExprKind::Match { arms, .. },
                    ..
                },
            ..
        } = &stmts[3]
        else {
            panic!("expected level match");
        };
        assert!(arms[0].0.has_alternatives());
        assert!(arms[1].0.has_alternatives());
        assert!(matches!(
            tail,
            Some(Expr {
                kind: ExprKind::Match { .. },
                ..
            })
        ));
    }

    #[test]
    fn scenario_5_deterministic_financial_ledger_engine() {
        let source = r#"
const MAX_ACCOUNTS: usize = 4;
const FEE_BPS: u64 = 25;
copy struct Account {
    balance: i64,
    nonce: u64,
}
fn apply_transfer(
    accounts: [Account; MAX_ACCOUNTS],
    from: u64,
    to: u64,
    amount: u32,
) -> i64 {
    let wide_amt: i64 = amount :> i64;
    let clamped_fee: i64 = FEE_BPS as| i64;
    let checked_amt: u64 = wide_amt as? u64;
    let mut tx_seq: u64 = 0;
    with model StrictRounding {
        accounts[from].balance -= wide_amt;
        accounts[from].nonce += 1;
        accounts[to].balance += wide_amt - clamped_fee;
        accounts[to].nonce += 1;
        tx_seq +%= 1;
    }
    accounts[to].balance + ((checked_amt +% tx_seq) as% i64)
}
test {
    @case("ledger transfer updates balances and nonces")
    fn test_ledger() -> i64 {
        let init = Account { balance: 1000, nonce: 0 };
        let book = [init; 4];
        apply_transfer(book, 0, 1, 100u32)
    }
}
"#;
        let parsed = parse_tests_ok(source);
        assert_eq!(constant_names(&parsed), ["MAX_ACCOUNTS", "FEE_BPS"]);
        assert!(parsed.module.items.len() >= LEDGER_ITEM_COUNT);
        assert!(parsed.module.symbolic_array_lengths);
        assert!(
            parsed
                .module
                .model_uses
                .iter()
                .any(|m| m.model == "StrictRounding")
        );
        let acct_adt = parsed
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::Adt(adt) if adt.name == "Account" => Some(adt),
                _ => None,
            })
            .expect("expected Account struct");
        assert_eq!(acct_adt.mode, Mode::Copy);
        let (stmts, _) = block_statements_and_tail(fn_body(&parsed, "apply_transfer"));
        let Statement::Expr(model_block) = &stmts[4] else {
            panic!("expected `with model` block at stmts[4]");
        };
        let (model_stmts, _) = block_statements_and_tail(model_block);
        assert!(matches!(
            &model_stmts[0],
            Statement::Expr(Expr {
                kind: ExprKind::Assign(op, lhs, _),
                ..
            }) if op == "-="
                && matches!(&lhs.kind, ExprKind::Field(base, f) if f == "balance" && matches!(&base.kind, ExprKind::Index(_, _)))
        ));
        let _ = fn_body(&parsed, "test_ledger");
        assert!(parsed.syntax().text().to_string().contains("@case("));
    }
}
