use vesper_syntax::{
    ast::{ExprKind, Item, Statement, Type},
    parser::parse,
};

#[test]
fn owner_and_member_arguments_feed_the_same_call() {
    let parsed = parse(
        "fn f[r: eff](x: u8) eff [r] { Buffer[@16]::make[u8, eff r](x); let eff: u64 = 0; x[eff]; (x)[r](); }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    let ExprKind::Block { statements, .. } = &function.body.as_ref().unwrap().kind else {
        panic!("expected block");
    };
    let Statement::Expr(call) = &statements[0] else {
        panic!("expected expression");
    };
    let ExprKind::Call { callee, types, .. } = &call.kind else {
        panic!("expected call");
    };
    assert!(matches!(&callee.kind, ExprKind::Name(name) if name == "Buffer::make"));
    assert_eq!(types.len(), 3);
    assert!(matches!(&types[0], Type::Named(name, args) if name == "16" && args.is_empty()));
    assert!(matches!(&types[1], Type::Named(name, args) if name == "u8" && args.is_empty()));
    assert!(matches!(&types[2], Type::Row(row) if row.tail.as_deref() == Some("r")));
    let Statement::Expr(index) = &statements[2] else {
        panic!("expected expression");
    };
    assert!(matches!(&index.kind, ExprKind::Index(..)));
    let Statement::Expr(grouped_call) = &statements[3] else {
        panic!("expected expression");
    };
    assert!(matches!(
        &grouped_call.kind,
        ExprKind::Call { callee, types, .. } if
            types.is_empty() && matches!(&callee.kind, ExprKind::Index(..))
    ));
}
