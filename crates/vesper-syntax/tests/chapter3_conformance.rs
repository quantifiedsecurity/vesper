//! Chapter 3 conformance tests for the normative LL(2) grammar and Rust parser.

use vesper_syntax::{
    ast::{
        ExprKind, GHOST_ARG_OPERATOR, GHOST_DECL, GHOST_EXPR_OPERATOR, GHOST_INDEX_BOUND,
        GHOST_INDEX_EXPR, GHOST_LET_OPERATOR, GHOST_TYPE, Item, MODE_AFFINE, MODE_CONTENDED,
        MODE_COPY, MODE_LIFO, MODE_LINEAR, MODE_PINNED, MODE_PORTABLE, MODE_SPEC_TYPE,
        MODE_UNCONTENDED, MODE_UNORDERED, Mode, Type,
    },
    ll2_grammar::{Grammar, Symbol, normative_ll2_grammar},
    parser::{
        self, DECL_MODE_SPEC, GENERIC_MODE_AXIS, GHOST_ARG_MODIFIER, GHOST_DECL_MODIFIER,
        GHOST_EXPRESSION, GHOST_INDEX_ARGUMENT, GHOST_INDEX_BINDER, GHOST_LET_MODIFIER,
        GHOST_TYPE_MODIFIER, TYPE_MODE_SPEC,
    },
};

const DIAG_DUPLICATE_FIELD_MODALITY: &str = "duplicate field modality";
const DIAG_DUPLICATE_FN_TYPE_MODALITY: &str = "duplicate function type modality";
const DIAG_DUPLICATE_MODE_QUALIFIER: &str = "duplicate mode qualifier";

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

fn has_syntax_kind(parsed: &parser::Parse, kind: rowan::SyntaxKind) -> bool {
    parsed
        .syntax()
        .descendants()
        .any(|node| node.kind() == kind)
}

fn has_diagnostic(parsed: &parser::Parse, expected: &str) -> bool {
    parsed
        .diagnostics
        .iter()
        .any(|diag| diag.message.contains(expected))
}

#[test]
fn normative_ll2_grammar_chapter3_productions_are_conflict_free() {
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
        "ParamBound",
        &[Symbol::Terminal("mod"), Symbol::NonTerminal("ModeAxis")]
    ));
    assert!(has_production(
        &grammar,
        "ParamBound",
        &[Symbol::NonTerminal("ModeAxis")]
    ));
    assert!(has_production(
        &grammar,
        "ParamBound",
        &[
            Symbol::NonTerminal("Path"),
            Symbol::NonTerminal("TypeArgsOpt")
        ]
    ));
    assert!(has_production(
        &grammar,
        "AtAtModeOpt",
        &[Symbol::Terminal("@@"), Symbol::NonTerminal("ModeSpec")]
    ));
    assert!(has_production(
        &grammar,
        "GhostItem",
        &[Symbol::Terminal("fn"), Symbol::NonTerminal("FnTail")]
    ));
    assert!(has_production(
        &grammar,
        "GhostMod",
        &[Symbol::Terminal("ghost")]
    ));
    assert!(has_production(
        &grammar,
        "GhostMod",
        &[Symbol::Terminal("@0")]
    ));
    assert!(has_production(
        &grammar,
        "PubItem",
        &[
            Symbol::NonTerminal("GhostMod"),
            Symbol::NonTerminal("GhostItem")
        ]
    ));
    assert!(has_production(
        &grammar,
        "GhostOpt",
        &[Symbol::NonTerminal("GhostMod")]
    ));
    assert!(has_production(
        &grammar,
        "GhostExpr",
        &[
            Symbol::NonTerminal("GhostMod"),
            Symbol::NonTerminal("PrimaryExpr")
        ]
    ));
    assert!(has_production(
        &grammar,
        "FnAtModeOpt",
        &[Symbol::Terminal("@"), Symbol::NonTerminal("ModeSpecOpt")]
    ));
    assert!(has_production(
        &grammar,
        "ModeSpecOpt",
        &[Symbol::NonTerminal("ModeSpec")]
    ));
    assert!(has_production(
        &grammar,
        "Arg",
        &[
            Symbol::NonTerminal("GhostMod"),
            Symbol::NonTerminal("PassMode"),
            Symbol::NonTerminal("Expr"),
            Symbol::NonTerminal("ArgPlaceOpt")
        ]
    ));
}

#[test]
fn four_axis_declaration_qualifiers_and_cst_round_trip() {
    let source = "\
linear + lifo struct IrqGuard { irq: u32 }
pinned + uncontended struct SlotArena { base: u64 }
pub linear + portable + contended + lifo struct Handle { fd: u32 }
pinned enum Token { Ready, Pending(u64) }
";
    let parsed = parse_clean(source);
    assert!(has_syntax_kind(&parsed, DECL_MODE_SPEC));
    assert!(parsed.module.public_items.iter().any(|n| n == "Handle"));

    let mut modes_by_name = std::collections::BTreeMap::new();
    for item in &parsed.module.items {
        if let Item::Adt(adt) = item {
            modes_by_name.insert(adt.name.as_str(), adt.mode);
        }
    }
    assert_eq!(modes_by_name.get("IrqGuard"), Some(&Mode::Linear));
    assert_eq!(modes_by_name.get("SlotArena"), Some(&Mode::Affine));
    assert_eq!(modes_by_name.get("Handle"), Some(&Mode::Linear));
    assert_eq!(modes_by_name.get("Token"), Some(&Mode::Affine));

    let spec_mask = |owner: &str| -> Option<i128> {
        parsed.module.trait_bounds.iter().find_map(|bound| {
            if bound.owner == owner && bound.trait_ref.name == MODE_SPEC_TYPE {
                match bound.trait_ref.args.first() {
                    Some(Type::IntLiteral(bits)) => Some(*bits),
                    _ => None,
                }
            } else {
                None
            }
        })
    };

    assert_eq!(spec_mask("IrqGuard"), Some(MODE_LINEAR | MODE_LIFO));
    assert_eq!(spec_mask("SlotArena"), Some(MODE_PINNED | MODE_UNCONTENDED));
    assert_eq!(
        spec_mask("Handle"),
        Some(MODE_LINEAR | MODE_PORTABLE | MODE_CONTENDED | MODE_LIFO)
    );
    assert_eq!(spec_mask("Token"), Some(MODE_PINNED));
}

#[test]
fn field_at_at_single_and_multi_axis_modalities() {
    let source = "\
struct Fields {
    a: u64 @@ linear,
    b: u64 @@ copy + portable,
    c: u64 @@ linear + portable,
    d: u64 @@ copy + pinned + uncontended + unordered,
    e: u64 @@ portable,
    copy f: u64 @@ portable,
    g: u64 @@ affine + contended,
}
";
    let parsed = parse_clean(source);
    assert!(has_syntax_kind(&parsed, TYPE_MODE_SPEC));

    let Item::Adt(adt) = &parsed.module.items[0] else {
        panic!("expected struct Fields");
    };
    let fields = &adt.variants[0].fields;

    let find_field = |name: &str| {
        fields
            .iter()
            .find(|f| f.name == name)
            .unwrap_or_else(|| panic!("missing field {name}"))
    };

    let field_a = find_field("a");
    assert_eq!(field_a.modality, Some(Mode::Linear));
    assert_eq!(field_a.ty, Type::named("u64"));

    let assert_mode_spec = |name: &str, expected_mode: Option<Mode>, expected_mask: i128| {
        let field = find_field(name);
        assert_eq!(field.modality, expected_mode, "field {name} modality");
        assert_eq!(
            field.ty,
            Type::Named(
                MODE_SPEC_TYPE.into(),
                vec![Type::named("u64"), Type::IntLiteral(expected_mask)],
            ),
            "field {name} type wrapper"
        );
    };

    assert_mode_spec("b", Some(Mode::Copy), MODE_COPY | MODE_PORTABLE);
    assert_mode_spec("c", Some(Mode::Linear), MODE_LINEAR | MODE_PORTABLE);
    assert_mode_spec(
        "d",
        Some(Mode::Copy),
        MODE_COPY | MODE_PINNED | MODE_UNCONTENDED | MODE_UNORDERED,
    );
    assert_mode_spec("e", None, MODE_PORTABLE);
    assert_mode_spec("f", Some(Mode::Copy), MODE_PORTABLE);
    assert_mode_spec("g", Some(Mode::Affine), MODE_AFFINE | MODE_CONTENDED);
}

#[test]
fn duplicate_modality_diagnostics_and_valid_orthogonal_combinations() {
    let duplicate_field_cases = [
        "struct Bad { copy x: Ticket @@ linear }",
        "struct Bad { copy x: Ticket @@ linear + portable }",
        "struct Bad { copy x: Ticket @@ portable + copy }",
        "struct Bad { linear x: u64 @@ copy + portable }",
        "struct Bad { copy x: Ticket @@ copy + linear }",
    ];
    for source in duplicate_field_cases {
        let parsed = parser::parse(source);
        assert!(
            has_diagnostic(&parsed, DIAG_DUPLICATE_FIELD_MODALITY),
            "expected `{DIAG_DUPLICATE_FIELD_MODALITY}` for `{source}`, got: {:?}",
            parsed.diagnostics
        );
    }

    let duplicate_fn_cases = [
        "type F = copy fn @ linear + portable (u64) -> u64;",
        "fn f(g: copy fn @ copy + linear (u64) -> u64) {}",
    ];
    for source in duplicate_fn_cases {
        let dup_fn = parser::parse(source);
        assert!(
            has_diagnostic(&dup_fn, DIAG_DUPLICATE_FN_TYPE_MODALITY),
            "expected `{DIAG_DUPLICATE_FN_TYPE_MODALITY}` for `{source}`, got: {:?}",
            dup_fn.diagnostics
        );
    }

    let dup_qual = parser::parse("linear + lifo + lifo struct Bad {}");
    assert!(
        has_diagnostic(&dup_qual, DIAG_DUPLICATE_MODE_QUALIFIER),
        "expected `{DIAG_DUPLICATE_MODE_QUALIFIER}`, got: {:?}",
        dup_qual.diagnostics
    );

    parse_clean("struct Ok { copy x: Ticket @@ portable }");
    parse_clean("type ValidFn = copy fn @ portable (u64) -> u64;");
}

#[test]
fn generic_modal_bounds_with_mod_keyword_and_axes() {
    let source = "\
fn f1[T: mod copy](in x: T) {}
fn f2[T: mod portable + uncontended](in x: T) {}
fn f3[T: mod linear + pinned](sink x: T) {}
fn f4[T: copy + portable + Display + lifo](in x: T) {}
";
    let parsed = parse_clean(source);
    assert!(has_syntax_kind(&parsed, GENERIC_MODE_AXIS));

    let fn_generic = |name: &str| {
        parsed
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == name => f.generics.first(),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing generic on {name}"))
    };

    assert_eq!(fn_generic("f1").bound, Mode::Copy);
    // Unspecified usage bound defaults to `Mode::Linear` (top of usage lattice).
    assert_eq!(fn_generic("f2").bound, Mode::Linear);
    assert_eq!(fn_generic("f3").bound, Mode::Linear);
    assert_eq!(fn_generic("f4").bound, Mode::Copy);

    let bound_masks = |owner: &str| -> Vec<i128> {
        parsed
            .module
            .trait_bounds
            .iter()
            .filter(|b| b.owner == owner && b.trait_ref.name == MODE_SPEC_TYPE)
            .filter_map(|b| match b.trait_ref.args.first() {
                Some(Type::IntLiteral(bits)) => Some(*bits),
                _ => None,
            })
            .collect()
    };

    assert_eq!(bound_masks("f2"), vec![MODE_PORTABLE, MODE_UNCONTENDED]);
    assert_eq!(bound_masks("f3"), vec![MODE_PINNED]);
    assert_eq!(bound_masks("f4"), vec![MODE_PORTABLE, MODE_LIFO]);
    assert!(
        parsed
            .module
            .trait_bounds
            .iter()
            .any(|b| b.owner == "f4" && b.trait_ref.name == "Display")
    );
}

#[test]
fn ghost_and_at_zero_items_functions_bindings_expressions_and_indices() {
    let source = "\
ghost linear struct DmaSlotPerm[@slot: u32] {}
@0 linear struct Proof {}
ghost fn lemma(in x: u64) -> bool { x == x }
@0 fn check(@0 sink p: Proof) -> bool { true }
pub ghost fn pub_lemma() {}
pub @0 fn pub_check() {}
ghost fn no_double_wrap() -> @0 bool { true }
struct WithGhostField {
    @0 tag: u32,
    ghost note: u32,
    data: Slice[u8, @len],
}
fn use_ghosts(@0 sink p: Proof, ghost n: u64) -> Proof[@(slot + 1)] {
    let @0 a = n;
    let ghost b = a;
    let _c = ghost { a };
    let _d = @0 { b };
    check(@0 sink p);
    @0 Proof {}
}
";
    let parsed = parse_clean(source);

    assert!(has_syntax_kind(&parsed, GHOST_DECL_MODIFIER));
    assert!(has_syntax_kind(&parsed, GHOST_INDEX_BINDER));
    assert!(has_syntax_kind(&parsed, GHOST_TYPE_MODIFIER));
    assert!(has_syntax_kind(&parsed, GHOST_LET_MODIFIER));
    assert!(has_syntax_kind(&parsed, GHOST_ARG_MODIFIER));
    assert!(has_syntax_kind(&parsed, GHOST_EXPRESSION));
    assert!(has_syntax_kind(&parsed, GHOST_INDEX_ARGUMENT));

    assert!(parsed.module.public_items.iter().any(|n| n == "pub_lemma"));
    assert!(parsed.module.public_items.iter().any(|n| n == "pub_check"));

    assert!(
        parsed
            .module
            .trait_bounds
            .iter()
            .any(|b| b.owner == "DmaSlotPerm" && b.trait_ref.name == GHOST_DECL)
    );
    assert!(
        parsed
            .module
            .trait_bounds
            .iter()
            .any(|b| b.owner == "DmaSlotPerm" && b.trait_ref.name == GHOST_INDEX_BOUND)
    );
    assert!(
        parsed
            .module
            .trait_bounds
            .iter()
            .any(|b| b.owner == "Proof" && b.trait_ref.name == GHOST_DECL)
    );

    let find_fn = |name: &str| {
        parsed
            .module
            .items
            .iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == name => Some(f.as_ref()),
                _ => None,
            })
            .unwrap_or_else(|| panic!("missing function {name}"))
    };

    assert_eq!(
        find_fn("lemma").result,
        Type::Named(GHOST_TYPE.into(), vec![Type::named("bool")])
    );
    assert_eq!(
        find_fn("check").result,
        Type::Named(GHOST_TYPE.into(), vec![Type::named("bool")])
    );
    assert_eq!(
        find_fn("pub_lemma").result,
        Type::Named(GHOST_TYPE.into(), vec![Type::unit()])
    );
    assert_eq!(
        find_fn("pub_check").result,
        Type::Named(GHOST_TYPE.into(), vec![Type::unit()])
    );
    // `ghost fn no_double_wrap() -> @0 bool` must NOT double-wrap `$ghost[$ghost[bool]]`.
    assert_eq!(
        find_fn("no_double_wrap").result,
        Type::Named(GHOST_TYPE.into(), vec![Type::named("bool")])
    );

    let use_ghosts = find_fn("use_ghosts");
    assert_eq!(
        use_ghosts.params[0].ty,
        Type::Named(GHOST_TYPE.into(), vec![Type::named("Proof")])
    );
    assert_eq!(
        use_ghosts.params[1].ty,
        Type::Named(GHOST_TYPE.into(), vec![Type::named("u64")])
    );
    match &use_ghosts.result {
        Type::Named(name, args) => {
            assert_eq!(name.as_str(), "Proof");
            assert!(matches!(
                args.first(),
                Some(Type::Named(idx_name, _)) if idx_name.as_str() == GHOST_INDEX_EXPR
            ));
        }
        other => panic!("expected Proof[@(slot + 1)], got {other:?}"),
    }

    let body = use_ghosts.body.as_ref().expect("body");
    let ExprKind::Block { statements, tail } = &body.kind else {
        panic!("expected block body");
    };
    assert!(statements.iter().any(|stmt| matches!(
        stmt,
        vesper_syntax::ast::Statement::Let { value, .. }
            if matches!(&value.kind, ExprKind::Unary(op, _) if op == GHOST_LET_OPERATOR)
    )));
    assert!(statements.iter().any(|stmt| matches!(
        stmt,
        vesper_syntax::ast::Statement::Expr(expr)
            if matches!(&expr.kind, ExprKind::Call { args, .. }
                if args.iter().any(|arg| matches!(&arg.expr.kind, ExprKind::Unary(op, _) if op == GHOST_ARG_OPERATOR)))
    )));
    assert!(matches!(
        tail.as_ref().map(|expr| &expr.kind),
        Some(ExprKind::Unary(op, _)) if op == GHOST_EXPR_OPERATOR
    ));
}

#[test]
fn capsule_surface_syntax_parses_cleanly() {
    let source = "\
pinned + uncontended struct SlotArena { base: u64 }
fn seal_and_open(sink arena: SlotArena) -> SlotArena {
    let cap: Capsule[SlotArena] = Capsule::seal(sink arena);
    let cap2 = Capsule::seal[SlotArena](sink Capsule::open(sink cap));
    Capsule[SlotArena]::open(sink cap2)
}
";
    let parsed = parse_clean(source);
    let Item::Function(f) = &parsed.module.items[1] else {
        panic!("expected function seal_and_open");
    };
    let ExprKind::Block { statements, tail } = &f.body.as_ref().expect("body").kind else {
        panic!("expected block");
    };
    assert!(matches!(
        statements.first(),
        Some(vesper_syntax::ast::Statement::Let {
            ty: Type::Named(name, args),
            ..
        }) if name.as_str() == "Capsule" && args.as_slice() == [Type::named("SlotArena")]
    ));
    assert!(tail.is_some());
}

#[test]
fn function_types_and_closures_with_multi_axis_at_modes() {
    let source = "\
fn accept(f: fn @ linear + portable (u64) -> u64) -> u64 {
    let g = |x: u64| @ linear + portable { x };
    f(g(1))
}
";
    let parsed = parse_clean(source);
    let Item::Function(accept) = &parsed.module.items[0] else {
        panic!("expected function accept");
    };

    match &accept.params[0].ty {
        Type::Named(spec_name, args) => {
            assert_eq!(spec_name.as_str(), MODE_SPEC_TYPE);
            assert_eq!(
                args.get(1),
                Some(&Type::IntLiteral(MODE_LINEAR | MODE_PORTABLE))
            );
            match args.first() {
                Some(Type::Function { mode, .. }) => assert_eq!(*mode, Mode::Linear),
                other => panic!("expected Type::Function inside MODE_SPEC_TYPE, got {other:?}"),
            }
        }
        other => panic!("expected MODE_SPEC_TYPE wrapper, got {other:?}"),
    }

    let ExprKind::Block { statements, .. } = &accept.body.as_ref().expect("body").kind else {
        panic!("expected block");
    };
    let vesper_syntax::ast::Statement::Let { value, .. } = &statements[0] else {
        panic!("expected let g = ...");
    };
    match &value.kind {
        ExprKind::Binary(op, inner, mask) => {
            assert_eq!(op.as_str(), MODE_SPEC_TYPE);
            assert_eq!(
                mask.kind,
                ExprKind::Literal(vesper_syntax::ast::Literal::Int(
                    MODE_LINEAR | MODE_PORTABLE
                ))
            );
            match &inner.kind {
                ExprKind::Closure { mode, .. } => assert_eq!(*mode, Some(Mode::Linear)),
                other => panic!("expected closure inside MODE_SPEC_TYPE, got {other:?}"),
            }
        }
        other => panic!("expected MODE_SPEC_TYPE binary wrapper around closure, got {other:?}"),
    }
}
