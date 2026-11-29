use vesper_syntax::{
    ast::{ExprKind, Item, Literal, PatternKind, Statement},
    parser,
};

#[test]
fn constructor_patterns_keep_all_path_components_and_fields() {
    let source = "fn f() { let A::B::C(x) = v; let A::B::D { field } = v; }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!()
    };
    let ExprKind::Block { statements, .. } = &function.body.as_ref().unwrap().kind else {
        panic!()
    };
    for (statement, expected, named) in [
        (&statements[0], "A::B::C", false),
        (&statements[1], "A::B::D", true),
    ] {
        let Statement::Let { pat, .. } = statement else {
            panic!()
        };
        let PatternKind::Constructor {
            name,
            fields,
            named: actual,
        } = &pat.kind
        else {
            panic!()
        };
        assert_eq!(name, expected);
        assert_eq!(*actual, named);
        assert_eq!(fields.len(), 1);
    }
}

#[test]
fn incomplete_path_is_diagnosed_and_retained() {
    let source = "fn f() { let A::B:: = v; }";
    let parsed = parser::parse(source);
    assert!(!parsed.diagnostics.is_empty());
    assert_eq!(parsed.syntax().text().to_string(), source);
}

#[test]
fn named_pattern_rest_is_last_and_lossless() {
    let source = "fn f() { let Packet { header: Inner { value, .. }, .., } = packet; }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let invalid = parser::parse("fn f() { let Packet { .., header } = packet; }");
    assert!(!invalid.diagnostics.is_empty());
}

#[test]
fn constant_patterns_fold_only_within_the_declared_width() {
    let source = "const GOOD: u8 = (1 << 4) | (2 + 1);
const OVERFLOW: u8 = (255 + 1) - 255;
const SHIFT: u8 = 1 << 8;
fn f(n: u8) -> u8 { match n { GOOD => 1, OVERFLOW => 2, SHIFT => 3, _ => 0 } }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[3] else {
        panic!()
    };
    let ExprKind::Block {
        tail: Some(body), ..
    } = &function.body.as_ref().unwrap().kind
    else {
        panic!()
    };
    let ExprKind::Match { arms, .. } = &body.kind else {
        panic!()
    };
    assert_eq!(arms[0].0.kind, PatternKind::Literal(Literal::Int(19)));
    for (arm, name) in [(&arms[1], "OVERFLOW"), (&arms[2], "SHIFT")] {
        assert!(matches!(&arm.0.kind, PatternKind::Constructor { name: n, .. } if n == name));
    }
}
