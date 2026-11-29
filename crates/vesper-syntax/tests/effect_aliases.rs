use vesper_syntax::parser::parse;

#[test]
fn alias_rows_expand_forward_and_keep_labels_and_tails() {
    let spelled = parse(
        "effect alias Main = [Forward, Empty, bound: G[u8]];
         effect alias Empty = [];
         effect alias Forward = [F[u64]];
         fn f[r: eff]() eff [Main | r] {}",
    );
    let direct = parse("fn f[r: eff]() eff [F[u64], bound: G[u8] | r] {}");
    assert!(spelled.diagnostics.is_empty(), "{:?}", spelled.diagnostics);
    assert!(direct.diagnostics.is_empty(), "{:?}", direct.diagnostics);
    assert_eq!(spelled.module.items.len(), 1);
    let vesper_core::ast::Item::Function(spelled) = &spelled.module.items[0] else {
        panic!("expected function");
    };
    let vesper_core::ast::Item::Function(direct) = &direct.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(spelled.effects, direct.effects);
}

#[test]
fn invalid_aliases_are_rejected_even_when_unused() {
    for (source, expected) in [
        (
            "effect alias A = [B]; effect alias B = [A];",
            "recursive effect-row alias",
        ),
        (
            "effect alias A = [F[fn() eff [A]]];",
            "recursive effect-row alias",
        ),
        ("effect alias A = [| r];", "requires a closed row"),
        ("effect alias A = []; effect A {}", "duplicate effect name"),
        (
            "effect alias A = []; effect alias B = [label: A[u8]];",
            "takes no label or type arguments",
        ),
        (
            "effect alias A = []; fn f() { handle A in {} with {} }",
            "names a row",
        ),
    ] {
        let parsed = parse(source);
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|d| d.message.contains(expected)),
            "{source}: {:?}",
            parsed.diagnostics
        );
    }
}

#[test]
fn recovery_expands_selected_effect_aliases() {
    use vesper_syntax::{parser, recovery::Limits};

    let source = "effect alias A = [Fail[u8]]; fn f() eff [A] {}";
    let limits = Limits::default();
    let recovered = parser::parse_recovery(source, limits).unwrap();
    let direct = parse(source);
    let rebuilt = parser::parse_complete_items(&recovered, &[0, 1], limits).unwrap();
    assert_eq!(rebuilt.items, direct.module.items);
}
