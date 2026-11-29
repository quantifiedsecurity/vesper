use vesper_syntax::{ast::Item, parser::parse};

#[test]
fn bracketed_projection_preserves_the_qualified_type() {
    let new = parse("fn f(x: [[Wrap[u8] as Convert[bool]]::Output; 2], y: [M, as]) { x; y; }");
    let old = parse("fn f(x: [<Wrap[u8] as Convert[bool]>::Output; 2], y: [M, as]) { x; y; }");
    assert!(new.diagnostics.is_empty(), "{:?}", new.diagnostics);
    assert!(old.diagnostics.is_empty(), "{:?}", old.diagnostics);
    let Item::Function(new) = &new.module.items[0] else {
        panic!("expected function");
    };
    let Item::Function(old) = &old.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(new.params[0].ty, old.params[0].ty);
    assert_eq!(new.params[1].ty, old.params[1].ty);
}
