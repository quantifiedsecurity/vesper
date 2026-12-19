//! Chapter 7.2 conformance tests for the normative LL(2) grammar and Rust parser:
//! Colorless Modal and Effect-Polymorphic Traits (`Source[r: eff = []]`, `type Item: mod linear;`,
//! `S: Source[r1, Item = T]`, and multi-row effect unions `eff [r1 | r2]`).

use vesper_syntax::{
    ast::{ASSOC_EQ_TYPE, Effect, Effects, Item, Mode, ROW_VAR_EFFECT, Type},
    ll2_grammar::{Grammar, Symbol, normative_ll2_grammar},
    parser,
    recovery::Limits,
};

const EXPECTED_MODULE_ITEMS: usize = 2;
const EXPECTED_TRAIT_GENERICS: usize = 1;
const EXPECTED_TRAIT_ASSOCS: usize = 1;
const EXPECTED_FOLD_GENERICS: usize = 5;
const EXPECTED_FOLD_BOUNDS: usize = 1;
const EXPECTED_BOUND_ARGS: usize = 2;
const EXPECTED_ASSOC_EQ_ARITY: usize = 2;
const EXPECTED_SINGLE_ROW_MARKER: usize = 1;
const FIRST_ITEM_INDEX: usize = 0;
const SECOND_ITEM_INDEX: usize = 1;

const MANUSCRIPT_CH7_2_SOURCE: &str = r#"pub trait Source[r: eff = []] {
    type Item: mod linear;

    fn next(inout self) -> Option[Self::Item] eff [r];
}

pub fn fold_source[S, T, Acc, r1: eff, r2: eff](
    inout src: S,
    sink init: Acc,
    f: fn(sink Acc, sink T) -> Acc eff [r2],
) -> Acc eff [r1 | r2]
where
    S: Source[r1, Item = T],
{
    let mut acc = init;
    loop {
        match src.next() {
            Option::Some(item) => { acc = f(sink acc, sink item); },
            Option::None => break acc,
        }
    }
}
"#;

fn has_production(grammar: &Grammar, lhs: &str, rhs: &[Symbol]) -> bool {
    grammar
        .productions
        .iter()
        .any(|prod| prod.lhs == lhs && prod.rhs.as_slice() == rhs)
}

fn parse_clean(source: &str) -> parser::Parse {
    let parsed = parser::parse(source);
    assert!(
        parsed.diagnostics.is_empty(),
        "unexpected diagnostics for:\n{source}\n-> {:?}",
        parsed.diagnostics
    );
    assert_eq!(
        parsed.syntax().text().to_string(),
        source,
        "lossless CST round-trip mismatch"
    );
    parsed
}

#[test]
fn normative_ll2_grammar_chapter7_2_productions_are_conflict_free() {
    let grammar = normative_ll2_grammar();
    let report = grammar.verify_ll2();
    assert!(
        report.is_valid_ll2(),
        "normative LL(2) grammar check failed: {report:?}"
    );
    assert!(report.conflicts.is_empty());
    assert!(report.undefined_nonterminals.is_empty());
    assert!(report.unreachable_nonterminals.is_empty());
    assert!(report.unproductive_nonterminals.is_empty());

    assert!(has_production(
        &grammar,
        "LowerTypeParamKind",
        &[
            Symbol::Terminal("eff"),
            Symbol::NonTerminal("EffDefaultOpt")
        ]
    ));
    assert!(has_production(
        &grammar,
        "EffDefaultOpt",
        &[
            Symbol::Terminal("="),
            Symbol::NonTerminal("EffDefaultValue")
        ]
    ));
    assert!(has_production(
        &grammar,
        "TraitItem",
        &[
            Symbol::Terminal("type"),
            Symbol::Terminal("UpperIdent"),
            Symbol::NonTerminal("ParamBoundsOpt"),
            Symbol::Terminal(";")
        ]
    ));
    assert!(has_production(
        &grammar,
        "TypeArg",
        &[
            Symbol::Terminal("UpperIdent"),
            Symbol::Terminal("="),
            Symbol::NonTerminal("Type")
        ]
    ));
    assert!(has_production(
        &grammar,
        "EffRowVarTail",
        &[
            Symbol::Terminal("|"),
            Symbol::Terminal("LowerIdent"),
            Symbol::NonTerminal("EffRowVarTail")
        ]
    ));
}

#[test]
fn manuscript_chapter7_2_source_and_fold_source_parse_and_lower_losslessly() {
    let parsed = parse_clean(MANUSCRIPT_CH7_2_SOURCE);
    assert_eq!(parsed.module.items.len(), EXPECTED_MODULE_ITEMS);
    assert_eq!(parsed.module.trait_bounds.len(), EXPECTED_FOLD_BOUNDS);

    let Item::Trait(trait_decl) = &parsed.module.items[FIRST_ITEM_INDEX] else {
        panic!("expected TraitDecl");
    };
    assert_eq!(trait_decl.name, "Source");
    assert!(trait_decl.public);
    assert_eq!(trait_decl.generics.len(), EXPECTED_TRAIT_GENERICS);
    assert_eq!(trait_decl.generics[FIRST_ITEM_INDEX].name, "r");
    assert!(trait_decl.generics[FIRST_ITEM_INDEX].row);
    assert_eq!(
        trait_decl.generics[FIRST_ITEM_INDEX].default_effects,
        Some(Effects::default())
    );
    assert_eq!(trait_decl.assoc.len(), EXPECTED_TRAIT_ASSOCS);
    assert_eq!(trait_decl.assoc[FIRST_ITEM_INDEX].name, "Item");
    assert_eq!(trait_decl.assoc[FIRST_ITEM_INDEX].bound, Mode::Linear);

    let Item::Function(fold_fn) = &parsed.module.items[SECOND_ITEM_INDEX] else {
        panic!("expected Function");
    };
    assert_eq!(fold_fn.name, "fold_source");
    assert_eq!(fold_fn.generics.len(), EXPECTED_FOLD_GENERICS);
    assert_eq!(fold_fn.effects.tail.as_deref(), Some("r2"));
    assert_eq!(fold_fn.effects.instances.len(), EXPECTED_SINGLE_ROW_MARKER);
    assert_eq!(
        fold_fn.effects.instances[FIRST_ITEM_INDEX],
        Effect {
            label: Some("r1".into()),
            name: ROW_VAR_EFFECT.into(),
            args: vec![],
        }
    );

    let bound = &parsed.module.trait_bounds[FIRST_ITEM_INDEX];
    assert_eq!(bound.owner, "fold_source");
    assert_eq!(bound.param, "S");
    assert_eq!(bound.trait_ref.name, "Source");
    assert_eq!(bound.trait_ref.args.len(), EXPECTED_BOUND_ARGS);
    assert_eq!(
        bound.trait_ref.args[FIRST_ITEM_INDEX],
        Type::Row(Effects {
            instances: vec![],
            tail: Some("r1".into()),
        })
    );
    assert_eq!(
        bound.trait_ref.args[SECOND_ITEM_INDEX],
        Type::Named(
            ASSOC_EQ_TYPE.into(),
            vec![
                Type::Named("Item".into(), vec![]),
                Type::Named("T".into(), vec![]),
            ]
        )
    );
    if let Type::Named(_, eq_args) = &bound.trait_ref.args[SECOND_ITEM_INDEX] {
        assert_eq!(eq_args.len(), EXPECTED_ASSOC_EQ_ARITY);
    }
}

#[test]
fn multi_row_effect_unions_deduplicate_and_expand_aliases_in_defaults_and_rows() {
    let parsed = parse_clean(
        "effect alias Base = [Io];\n\
         pub trait StreamSource[r: eff = [Base, Trace]] {\n\
             type Item: affine;\n\
             fn poll(inout self) -> Self::Item eff [r];\n\
         }\n\
         fn combine[r1: eff, r2: eff]() eff [Base, r1 | r2 | r1] {}\n",
    );
    let Item::Trait(tr) = &parsed.module.items[FIRST_ITEM_INDEX] else {
        panic!("expected trait");
    };
    let default_row = tr.generics[FIRST_ITEM_INDEX]
        .default_effects
        .as_ref()
        .expect("default effect row");
    assert_eq!(default_row.tail, None);
    assert_eq!(default_row.instances.len(), EXPECTED_MODULE_ITEMS);
    assert_eq!(default_row.instances[FIRST_ITEM_INDEX].name, "Io");
    assert_eq!(default_row.instances[SECOND_ITEM_INDEX].name, "Trace");

    let Item::Function(combine) = &parsed.module.items[SECOND_ITEM_INDEX] else {
        panic!("expected function");
    };
    // `r1 | r2 | r1` deduplicates `r1` into tail position and keeps `r2` as `$row`.
    assert_eq!(combine.effects.tail.as_deref(), Some("r1"));
    assert_eq!(combine.effects.instances.len(), EXPECTED_MODULE_ITEMS);
    assert_eq!(combine.effects.instances[FIRST_ITEM_INDEX].name, "Io");
    assert_eq!(
        combine.effects.instances[SECOND_ITEM_INDEX],
        Effect {
            label: Some("r2".into()),
            name: ROW_VAR_EFFECT.into(),
            args: vec![],
        }
    );
}

#[test]
fn recovery_parser_round_trips_chapter7_2_items() {
    let limits = Limits::default();
    let recovered = parser::parse_recovery(MANUSCRIPT_CH7_2_SOURCE, limits).unwrap();
    let direct = parse_clean(MANUSCRIPT_CH7_2_SOURCE);
    let rebuilt =
        parser::parse_complete_items(&recovered, &[FIRST_ITEM_INDEX, SECOND_ITEM_INDEX], limits)
            .unwrap();
    assert_eq!(rebuilt.items, direct.module.items);
    assert_eq!(rebuilt.trait_bounds, direct.module.trait_bounds);
}
