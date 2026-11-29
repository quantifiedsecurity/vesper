use vesper_syntax::{ast::Type, parser};

#[test]
fn generic_type_aliases_are_lossless_module_definitions() {
    let source = "pub type Pair[T] = (T, T); type Word = u64; fn f(x: Pair[Word]) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let aliases = &parsed.module.type_aliases;
    assert_eq!(aliases.len(), 2);
    assert_eq!(aliases[0].name, "Pair");
    assert_eq!(aliases[0].params, ["T"]);
    assert_eq!(
        aliases[0].ty,
        Type::Tuple(vec![Type::named("T"), Type::named("T")])
    );
    assert_eq!(parsed.module.public_items, ["Pair"]);
}
