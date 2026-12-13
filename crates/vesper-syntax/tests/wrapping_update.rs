//! `p +%= e`, `p -%= e` and `p *%= e` are one token each and lower to
//! `p = p +% e` (and so on) when `p` is a name or field path.
use vesper_syntax::ast::{Expr, ExprKind, Item, Literal, Statement};
use vesper_syntax::lexer::{TokenKind as K, lex};
use vesper_syntax::parser::parse;

/// The refusal for a left side that is not a name or field path.
const PLACE_MESSAGE: &str =
    "a wrapping update needs a name or field path on the left, such as `x` or `self.count`";

/// The shape of an expression without spans.
fn shape(e: &Expr) -> String {
    match &e.kind {
        ExprKind::Name(name) => name.clone(),
        ExprKind::Literal(Literal::Int(value)) => value.to_string(),
        ExprKind::Field(base, member) => format!("{}.{member}", shape(base)),
        ExprKind::Binary(op, a, b) => format!("({} {op} {})", shape(a), shape(b)),
        ExprKind::Assign(op, a, b) => format!("{} {op} {}", shape(a), shape(b)),
        other => format!("{other:?}"),
    }
}

/// The shapes of the statements of the only function's body.
fn body(source: &str) -> Vec<String> {
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(f) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    let ExprKind::Block { statements, .. } = &f.body.as_ref().unwrap().kind else {
        panic!("expected a block");
    };
    statements
        .iter()
        .map(|s| match s {
            Statement::Expr(e) => shape(e),
            Statement::Let { .. } => panic!("expected an expression statement"),
        })
        .collect()
}

#[test]
fn wrapping_updates_are_single_tokens() {
    let source = "x +%= 1; y -%= 2; z *%= 3; w +% = 4";
    let (tokens, diagnostics) = lex(source);
    assert!(diagnostics.is_empty(), "{diagnostics:?}");
    let operators: Vec<_> = tokens
        .iter()
        .filter(|t| !matches!(t.kind, K::Whitespace | K::Lower | K::Int | K::Semi | K::Eof))
        .map(|t| (t.kind, &source[t.span.clone()]))
        .collect();
    assert_eq!(
        operators,
        [
            (K::WrapAddEq, "+%="),
            (K::WrapSubEq, "-%="),
            (K::WrapMulEq, "*%="),
            (K::WrapAdd, "+%"),
            (K::Eq, "="),
        ]
    );
}

#[test]
fn wrapping_updates_lower_to_plain_assignments() {
    assert_eq!(
        body("fn f() { x +%= 1; self.used -%= n; a.b.c *%= k +% 2; }"),
        [
            "x = (x +% 1)",
            "self.used = (self.used -% n)",
            "a.b.c = (a.b.c *% (k +% 2))",
        ]
    );
}

#[test]
fn wrapping_updates_take_contextual_names() {
    assert_eq!(
        body("fn f() { state +%= 1; row.eff -%= 2; with.state *%= 3; }"),
        [
            "state = (state +% 1)",
            "row.eff = (row.eff -% 2)",
            "with.state = (with.state *% 3)",
        ]
    );
}

#[test]
fn wrapping_updates_refuse_other_places() {
    for source in [
        "fn f() { (x) +%= 1; }",
        "fn f() { a[i] +%= 1; }",
        "fn f() { g().n +%= 1; }",
        "fn f() { x.self +%= 1; }",
        "fn f() { self.0 +%= 1; }",
        "fn f() { 0 +%= 1; }",
    ] {
        let parsed = parse(source);
        let messages: Vec<_> = parsed
            .diagnostics
            .iter()
            .map(|d| d.message.as_str())
            .collect();
        assert!(messages.contains(&PLACE_MESSAGE), "{source}: {messages:?}");
        let at = source.find("+%=").unwrap();
        let refusal = parsed
            .diagnostics
            .iter()
            .find(|d| d.message == PLACE_MESSAGE)
            .unwrap();
        assert_eq!(refusal.span, at..at + 3, "{source}");
    }
}

/// The longest `1 + 1 + ...` chain that parses in `template` with `op`.
fn deepest_right_side(template: &str, op: &str) -> usize {
    (1..400)
        .take_while(|&n| {
            let chain = vec!["1"; n].join(" + ");
            let source = template
                .replace("OP", op)
                .replace("RHS", &format!("({chain})"));
            parse(&source).diagnostics.is_empty()
        })
        .last()
        .unwrap()
}

#[test]
fn wrapping_updates_fit_the_depth_of_a_plain_assignment() {
    // The desugared binary shares the assignment's span; its height must
    // not be counted again when the assignment is recorded.
    for template in [
        "fn f() { x OP RHS; }",
        "fn f() { let y = { x OP RHS }; }",
        "fn f() { a.b OP RHS; }",
        "fn f() { g(|| x OP RHS); }",
    ] {
        assert!(
            deepest_right_side(template, "+%=") + 1 >= deepest_right_side(template, "="),
            "{template}"
        );
    }
}
