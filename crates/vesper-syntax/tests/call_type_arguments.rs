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

/// The labels and effect names of a row, in order.
fn row(effects: &vesper_syntax::ast::Effects) -> Vec<(Option<&str>, &str)> {
    effects
        .instances
        .iter()
        .map(|e| (e.label.as_deref(), e.name.as_str()))
        .collect()
}

#[test]
fn region_parameters_join_the_function_row_and_calls_pass_regions() {
    let parsed = parse(
        "fn f[T: mod copy, r: Region, s: Region, r: Region](x: T) -> RegionBox[s, T] eff [s: Region, Fail[u8]] { s.box(x) }
fn g[r: Region]() -> u8 { f[u8, a: Region, b: Region](1); f[c: Region](2) }",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(f) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    // A region parameter is a capability in the row, not a generic.
    assert_eq!(f.generics.len(), 1);
    assert_eq!(f.generics[0].name, "T");
    assert_eq!(
        row(&f.effects),
        [(Some("r"), "Region"), (Some("s"), "Region"), (None, "Fail")]
    );
    let Item::Function(g) = &parsed.module.items[1] else {
        panic!("expected function");
    };
    assert!(g.generics.is_empty());
    assert_eq!(row(&g.effects), [(Some("r"), "Region")]);
    let ExprKind::Block { statements, tail } = &g.body.as_ref().unwrap().kind else {
        panic!("expected block");
    };
    let Statement::Expr(call) = &statements[0] else {
        panic!("expected expression");
    };
    let ExprKind::Call { types, .. } = &call.kind else {
        panic!("expected call");
    };
    assert!(matches!(&types[0], Type::Named(name, _) if name == "u8"));
    for (t, label) in types[1..].iter().zip(["a", "b"]) {
        assert!(matches!(t, Type::Row(r) if row(r) == [(Some(label), "Region")]));
    }
    let ExprKind::Call { types, .. } = &tail.as_ref().unwrap().kind else {
        panic!("expected call");
    };
    assert!(matches!(&types[..], [Type::Row(r)] if row(r) == [(Some("c"), "Region")]));
}

#[test]
fn region_parameters_belong_to_functions_only() {
    let parsed = parse("struct Cell[r: Region] { x: u8 }");
    assert!(!parsed.diagnostics.is_empty());
}
