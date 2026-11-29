use vesper_syntax::{
    ast::{ExprKind, Item, Literal, Type},
    parser,
};

#[test]
fn numeric_literals_preserve_source_and_decode_values() {
    for (text, expected) in [
        ("0b10_10", Literal::Int(10)),
        ("0O1_7", Literal::Int(15)),
        ("0B1", Literal::Int(1)),
        ("0o20", Literal::Int(16)),
        ("1_000.5", Literal::Float(1000.5)),
        ("1.000_000", Literal::Float(1.0)),
        ("1_000.5_00e-0_3", Literal::Float(1.0005)),
        (
            "9_007_199_254_740_993e+0_0",
            Literal::Float(9007199254740992.0),
        ),
    ] {
        let source = format!("fn f() {{ {text} }}");
        let parsed = parser::parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{text}: {:?}",
            parsed.diagnostics
        );
        assert_eq!(parsed.syntax().text().to_string(), source);
        let Item::Function(f) = &parsed.module.items[0] else {
            panic!("expected a function");
        };
        let ExprKind::Block {
            tail: Some(tail), ..
        } = &f.body.as_ref().unwrap().kind
        else {
            panic!("expected a tail expression");
        };
        assert!(
            matches!(&tail.kind, ExprKind::Literal(actual) if *actual == expected),
            "{text}: {:?}",
            tail.kind
        );
    }
}

#[test]
fn integer_radix_is_available_in_array_lengths() {
    let parsed = parser::parse("fn f(a: [u8; 0b10], b: [u8; 0o2]) {}");
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(f) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    for param in &f.params {
        assert_eq!(param.ty, Type::Tuple(vec![Type::named("u8"); 2]));
    }
}

#[test]
fn invalid_and_out_of_range_radix_literals_are_diagnosed() {
    let overflow = format!("0b1{}", "0".repeat(128));
    for text in ["0b", "0b2", "0b_1", "0b102", "0o8", "0o78", &overflow] {
        let source = format!("fn f() {{ {text} }}");
        let parsed = parser::parse(&source);
        assert!(!parsed.diagnostics.is_empty(), "accepted {text}");
        assert_eq!(parsed.syntax().text().to_string(), source);
    }
}
