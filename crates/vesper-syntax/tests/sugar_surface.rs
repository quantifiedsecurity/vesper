//! Stage 1 classifies unexpanded sugar from syntax and trivia alone.
use vesper_syntax::parser::{self, ParseLimits};

fn annotation<'a>(ty: &'a vesper_syntax::ast::Type, name: &str) -> &'a [vesper_syntax::ast::Type] {
    let vesper_syntax::ast::Type::Named(actual, args) = ty else {
        panic!("expected annotation {name}, got {ty:?}");
    };
    assert_eq!(actual, name);
    args
}

fn annotation_expr(ty: &vesper_syntax::ast::Type) -> &vesper_syntax::ast::Expr {
    use vesper_syntax::ast::{PartITerm, Type};
    if let Type::PartITerm(term) = ty
        && let PartITerm::Expr(expr) = term.as_ref()
    {
        return expr;
    }
    panic!("expected an annotation expression, got {ty:?}");
}

fn assert_binary_annotation(
    ty: &vesper_syntax::ast::Type,
    source: &str,
    operator: &str,
    name: &str,
    number: i128,
) {
    use vesper_syntax::ast::{ExprKind, Literal};
    let expr = annotation_expr(ty);
    let ExprKind::Binary(op, left, right) = &expr.kind else {
        panic!("expected a binary operator, got {expr:?}");
    };
    assert_eq!(op.as_str(), operator);
    assert_eq!(left.kind, ExprKind::Name(name.into()));
    assert_eq!(right.kind, ExprKind::Literal(Literal::Int(number)));
    assert_eq!(
        &source[expr.span.clone()],
        format!("{name} {operator} {number}")
    );
}

fn surface(source: &str) -> parser::SyntaxNode {
    let parsed = parser::parse_surface_with_limits(source, ParseLimits::default()).unwrap();
    assert!(
        parsed.diagnostics.is_empty(),
        "{source}: {:?}",
        parsed.diagnostics
    );
    let root = parsed.syntax();
    assert_eq!(root.text().to_string(), source);
    root
}

#[test]
fn declarations_are_lossless_and_stay_out_of_the_executable_parser() {
    let source = "pub sugar defer : stmt {\n // keep rule\n rule (defer $cleanup:block $..rest:scope) => { $cleanup; $..rest }\n}";
    let root = surface(source);
    for kind in [
        parser::SUGAR_DECL,
        parser::SUGAR_RULE,
        parser::SUGAR_PATTERN,
        parser::SUGAR_TEMPLATE,
        parser::SUGAR_HOLE,
    ] {
        assert!(root.descendants().any(|n| n.kind() == kind), "{kind:?}");
    }
    assert!(!parser::parse(source).diagnostics.is_empty());
}

#[test]
fn skeleton_nodes_respect_call_boundaries_and_continuation_newlines() {
    let root = surface(
        "test \"frames\" { verify() }\nfn f() { ordinary(x); send req on sink ch; \
         let result = with_txn tx on inout db { run() } on_error(e) { recover(e) };\n\
         defer { clean() }\nretry { again() } }",
    );
    for (kind, count) in [
        (parser::SUGAR_ITEM, 1),
        (parser::SUGAR_EXPR, 1),
        (parser::SUGAR_CONTINUATION, 1),
        (parser::SUGAR_STMT, 3),
    ] {
        assert_eq!(
            root.descendants().filter(|n| n.kind() == kind).count(),
            count,
            "{kind:?}"
        );
    }

    let same_line = surface("fn f() { work { a() } then { b() } }");
    let newline = surface("fn f() { work { a() }\nthen { b() } }");
    let continuation_count = |root: &parser::SyntaxNode| {
        root.descendants()
            .filter(|n| n.kind() == parser::SUGAR_CONTINUATION)
            .count()
    };
    assert_eq!(continuation_count(&same_line), 1);
    assert_eq!(continuation_count(&newline), 0);
}

#[test]
fn calls_core_headers_and_ordinary_member_access_keep_core_syntax() {
    for source in [
        "fn f() { let x = f(v).field; if ready{ f(x); } match v { _ => 0, } }",
        "fn f(start: u64) { handle Counter state count = start in { 0 } with { return (v, count) => v, } }",
    ] {
        let core = parser::parse(source);
        assert!(core.diagnostics.is_empty(), "{:?}", core.diagnostics);
        let root = surface(source);
        assert_eq!(root.green(), core.syntax().green(), "{source}");
    }
    let tag_in_header = surface("fn f() { if h([bits{v:2}]) { 1 } }");
    assert_eq!(
        tag_in_header
            .descendants()
            .filter(|node| node.kind() == parser::TAGGED_LITERAL)
            .count(),
        1
    );
    let root = surface("fn f() { f(x); errdefer(e) { recover(e) } }");
    assert_eq!(
        root.descendants()
            .filter(|n| n.kind() == parser::SUGAR_STMT)
            .count(),
        1
    );
}

#[test]
fn adjacent_tags_and_dotted_and_pipe_operators_have_distinct_nodes() {
    let source = "fn f() { let b = hex\"de ad\"; let t = bits{ver: 4}; bits /* gap */ { f() }\n\
                  let pos = a .+ b .* c; frame |> parse(_, in cfg) |?> finish(_) }";
    let root = surface(source);
    let tags: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == parser::TAGGED_LITERAL)
        .map(|n| n.text().to_string().trim().to_owned())
        .collect();
    assert_eq!(tags, ["hex\"de ad\"", "bits{ver: 4}"]);
    let ops: Vec<_> = root
        .descendants()
        .filter(|n| n.kind() == parser::SUGAR_OPERATOR)
        .map(|n| n.text().to_string())
        .collect();
    assert_eq!(ops, [".+", ".*", "|>", "|?>"]);
    let expressions = |kind| {
        root.descendants()
            .filter(|n| n.kind() == kind)
            .map(|n| n.text().to_string().trim().to_owned())
            .collect::<Vec<_>>()
    };
    assert_eq!(expressions(parser::DOTTED_EXPR), ["a .+ b .* c", "b .* c"]);
    assert_eq!(
        expressions(parser::PIPE_EXPR),
        [
            "frame |> parse(_, in cfg) |?> finish(_)",
            "frame |> parse(_, in cfg)"
        ]
    );
    assert!(!parser::parse(source).diagnostics.is_empty());
}

#[test]
fn dotted_operator_keeps_a_strong_update_arrow_in_its_suffix() {
    let root = surface("fn f() { a .+~> b }");
    let operator = root
        .descendants()
        .find(|node| node.kind() == parser::SUGAR_OPERATOR)
        .expect("dotted operator");
    assert_eq!(operator.text().to_string(), ".+~>");
}

#[test]
fn strong_update_signatures_preserve_both_types_and_trivia() {
    let source = "fn f(inout x: u64 /* before */ ~> /* after */ u8) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let vesper_syntax::ast::Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    use vesper_syntax::ast::{STRONG_UPDATE_TYPE, Type};
    assert_eq!(
        function.params[0].ty,
        Type::Named(
            STRONG_UPDATE_TYPE.into(),
            vec![Type::named("u64"), Type::named("u8")],
        ),
    );
    let syntax = parsed.syntax();
    assert_eq!(syntax.text().to_string(), source);
    let transition = syntax
        .descendants()
        .find(|node| node.kind() == parser::STRONG_UPDATE)
        .expect("strong-update node");
    assert_eq!(transition.text().to_string(), "~> /* after */ u8");
}

#[test]
fn later_type_preserves_clock_and_payload() {
    use vesper_syntax::ast::{Item, LATER_TYPE, Type};

    let source = "fn delayed(value: Later[k, /* payload */ u64]) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    assert_eq!(
        function.params[0].ty,
        Type::Named(
            LATER_TYPE.into(),
            vec![Type::named("k"), Type::named("u64")],
        ),
    );
    let syntax = parsed.syntax();
    assert_eq!(syntax.text().to_string(), source);
    assert!(
        syntax
            .descendants()
            .any(|node| node.kind() == parser::CLOCK_INDEXED_TYPE)
    );
}

#[test]
fn ghost_calc_stays_tail_sugar_and_ghost_literal_is_an_expression() {
    let calc = surface("fn proof() { ghost calc { true } }");
    assert!(
        calc.descendants()
            .any(|node| node.kind() == parser::SUGAR_STMT)
    );
    assert!(
        !calc
            .descendants()
            .any(|node| node.kind() == parser::GHOST_EXPRESSION)
    );
    let source = "fn proof() { ghost /* keep */ true }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(
        parsed
            .syntax()
            .descendants()
            .find(|node| node.kind() == parser::GHOST_EXPRESSION)
            .expect("ghost expression")
            .text()
            .to_string(),
        "ghost /* keep */ true"
    );
}

#[test]
fn ghost_let_modifier_keeps_plain_ghost_bindings() {
    let source = "fn proof() { let ghost /* keep */ value = true; let ghost = value; }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let syntax = parsed.syntax();
    assert_eq!(syntax.text().to_string(), source);
    assert_eq!(
        syntax
            .descendants()
            .filter(|node| node.kind() == parser::GHOST_LET_MODIFIER)
            .count(),
        1
    );
}

#[test]
fn ghost_arguments_keep_pass_markers_and_full_operands() {
    use vesper_syntax::ast::{ExprKind, GHOST_ARG_OPERATOR, Item, Pass, Statement};

    let source = "fn proof() { target(ghost in true, ghost 1 + 2); }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    let ExprKind::Block { statements, .. } = &function.body.as_ref().unwrap().kind else {
        panic!("expected block");
    };
    let Statement::Expr(call) = &statements[0] else {
        panic!("expected call statement");
    };
    let ExprKind::Call { args, .. } = &call.kind else {
        panic!("expected call");
    };
    assert_eq!(args[0].pass, Pass::In);
    assert!(args[0].explicit);
    let ExprKind::Unary(operator, operand) = &args[1].expr.kind else {
        panic!("expected ghost argument");
    };
    assert_eq!(operator, GHOST_ARG_OPERATOR);
    assert!(matches!(operand.kind, ExprKind::Binary(..)));
}

#[test]
fn zero_presence_is_lossless_and_contextual() {
    let source = "@0 linear struct Proof {} fn f(@0 sink p: Proof) -> @0 bool { let @0 Proof {} = p; true } fn main() { let ghost = false; let @0 b = f(@0 sink Proof {}); @0 { let x = b; }; }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let nodes = parsed
        .syntax()
        .descendants()
        .map(|n| n.kind())
        .collect::<Vec<_>>();
    for marker in [
        parser::GHOST_DECL_MODIFIER,
        parser::GHOST_TYPE_MODIFIER,
        parser::GHOST_LET_MODIFIER,
        parser::GHOST_ARG_MODIFIER,
        parser::GHOST_EXPRESSION,
    ] {
        assert!(nodes.contains(&marker), "{marker:?}");
    }
    let repeated = parser::parse("linear + lifo + lifo struct Guard {}");
    assert!(!repeated.diagnostics.is_empty());
}

#[test]
fn ghost_measures_and_refinement_indices_survive_lowering() {
    use vesper_syntax::ast::{GHOST_INDEX_BOUND, GHOST_INDEX_EXPR, GHOST_MEASURE_TYPE, Item};

    let source = "ghost measure size[T](in value: T) -> u64 { 0 } struct Proof[@slot: u32] {} fn retain(value: Proof[@(slot + 1)]) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let [
        Item::Function(measure),
        Item::Adt(proof),
        Item::Function(retain),
    ] = parsed.module.items.as_slice()
    else {
        panic!("expected measure, indexed ADT, and function");
    };
    assert_eq!(measure.result.name(), GHOST_MEASURE_TYPE);
    assert_eq!(proof.generics[0].name, "slot");
    assert_eq!(
        parsed.module.trait_bounds[0].trait_ref.name,
        GHOST_INDEX_BOUND
    );
    let args = annotation(&retain.params[0].ty, "Proof");
    let terms = annotation(&args[0], GHOST_INDEX_EXPR);
    assert_binary_annotation(&terms[0], source, "+", "slot", 1);
}

#[test]
fn generic_mode_axes_coexist_with_trait_and_usage_bounds() {
    use vesper_syntax::ast::{Item, MODE_LIFO, MODE_PORTABLE, MODE_SPEC_TYPE, Mode, Type};

    let source = "fn isolate[T: copy + portable + Trait + lifo](value: T) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(function.generics[0].bound, Mode::Copy);
    let bounds = &parsed.module.trait_bounds;
    assert_eq!(bounds.len(), 3);
    assert_eq!(bounds[0].trait_ref.name, MODE_SPEC_TYPE);
    assert_eq!(bounds[0].trait_ref.args, [Type::IntLiteral(MODE_PORTABLE)]);
    assert_eq!(bounds[1].trait_ref.name, "Trait");
    assert_eq!(bounds[2].trait_ref.args, [Type::IntLiteral(MODE_LIFO)]);
}

#[test]
fn declaration_modes_retain_all_axes_and_the_legacy_usage() {
    use vesper_syntax::ast::{
        Item, MODE_CONTENDED, MODE_LIFO, MODE_LINEAR, MODE_PORTABLE, MODE_SPEC_TYPE, Mode, Type,
    };

    let source = "pub linear + portable + contended + lifo struct Handle { value: u8 } pinned enum Token { A } portable effect Sink { fn send(); }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    assert_eq!(parsed.module.public_items, ["Handle"]);
    let Item::Adt(handle) = &parsed.module.items[0] else {
        panic!("expected struct");
    };
    assert_eq!(handle.mode, Mode::Linear);
    let bounds = &parsed.module.trait_bounds;
    assert_eq!(bounds.len(), 3);
    assert_eq!(bounds[0].trait_ref.name, MODE_SPEC_TYPE);
    assert_eq!(
        bounds[0].trait_ref.args,
        [Type::IntLiteral(
            MODE_LINEAR | MODE_PORTABLE | MODE_CONTENDED | MODE_LIFO
        )]
    );
}

#[test]
fn ghost_declarations_and_fields_keep_contextual_names() {
    use vesper_syntax::ast::{GHOST_DECL, GHOST_TYPE, Item, Type};

    let source = "pub ghost linear struct Proof { pub ghost evidence: bool, ghost: u8 } ghost enum Witness { Present }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    assert_eq!(parsed.module.public_items, ["Proof"]);
    assert_eq!(parsed.module.trait_bounds.len(), 2);
    assert!(
        parsed
            .module
            .trait_bounds
            .iter()
            .all(|bound| bound.trait_ref.name == GHOST_DECL)
    );
    let Item::Adt(proof) = &parsed.module.items[0] else {
        panic!("expected an ADT");
    };
    let fields = &proof.variants[0].fields;
    assert_eq!(fields[0].ty.name(), GHOST_TYPE);
    assert_eq!(fields[1].name, "ghost");
    assert_eq!(fields[1].ty, Type::named("u8"));
}

#[test]
fn quotient_declaration_preserves_the_representation_relation_and_methods() {
    use vesper_syntax::ast::{Item, MODE_COPY, MODE_PORTABLE, QUOTIENT_TYPE, Type};

    let source =
        "pub copy + portable quotient Key[T] = repr T modulo same { fn observe(x: T) -> T { x } }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    assert_eq!(parsed.module.public_items, ["Key"]);
    let Item::Impl {
        ty,
        generics,
        methods,
    } = &parsed.module.items[0]
    else {
        panic!("expected quotient declaration");
    };
    assert_eq!(generics[0].name, "T");
    assert_eq!(methods[0].name, "observe");
    assert_eq!(
        *ty,
        Type::Named(
            QUOTIENT_TYPE.into(),
            vec![
                Type::named("Key"),
                Type::named("T"),
                Type::named("same"),
                Type::IntLiteral(MODE_COPY | MODE_PORTABLE)
            ]
        )
    );
}

#[test]
fn quotient_preserves_congruence_attributes_by_method() {
    use vesper_syntax::ast::{Item, Type};

    let source = "quotient Key = repr u8 modulo Relation::same { @respects pub fn observe(x: u8) -> u8 { x } fn helper() {} }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Impl {
        ty: Type::Named(_, args),
        methods,
        ..
    } = &parsed.module.items[0]
    else {
        panic!("expected quotient declaration");
    };
    assert_eq!(args[2], Type::named("Relation::same"));
    assert_eq!(
        args[4],
        Type::Tuple(vec![
            Type::Tuple(vec![Type::named("@respects")]),
            Type::unit()
        ])
    );
    assert!(source[methods[0].span.clone()].starts_with("@respects"));
}

#[test]
fn mixed_where_clause_retains_trait_bounds_and_predicates() {
    use vesper_syntax::ast::WHERE_PREDICATE;

    let source = "fn refine[T](x: u8) where T: Bound, x > 0, ensures x < 8 {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let bounds = &parsed.module.trait_bounds;
    assert_eq!(bounds.len(), 2);
    assert_eq!(bounds[0].trait_ref.name, "Bound");
    assert_eq!(bounds[1].trait_ref.name, WHERE_PREDICATE);
    assert_binary_annotation(&bounds[1].trait_ref.args[0], source, ">", "x", 0);
}

#[test]
fn ensures_clause_leaves_the_function_body_intact() {
    use vesper_syntax::ast::{ENSURES_TYPE, Item, Type};

    let source = "fn refine(x: u8) -> u8 ensures /* preserve */ x > 0 { x }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    let parts = annotation(&function.result, ENSURES_TYPE);
    assert_eq!(parts[0], Type::named("u8"));
    assert_binary_annotation(&parts[1], source, ">", "x", 0);
    assert_eq!(
        &source[function.body.as_ref().unwrap().span.clone()],
        "{ x }"
    );
    assert_eq!(parsed.syntax().text().to_string(), source);
}

#[test]
fn refinement_types_preserve_the_binder_predicate_and_pattern() {
    use vesper_syntax::ast::{
        Item, PATTERN_REFINEMENT_TYPE, PartITerm, PatternKind, SUBSET_REFINEMENT_TYPE, Type,
    };

    let source = "fn refine(x: { n: u8 | n > 0 }, y: Option[u8] is Some(_)) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    let subset = annotation(&function.params[0].ty, SUBSET_REFINEMENT_TYPE);
    assert_eq!(&subset[..2], [Type::named("u8"), Type::named("n")]);
    assert_binary_annotation(&subset[2], source, ">", "n", 0);
    let refinement = annotation(&function.params[1].ty, PATTERN_REFINEMENT_TYPE);
    assert_eq!(
        refinement[0],
        Type::Named("Option".into(), vec![Type::named("u8")])
    );
    let Type::PartITerm(term) = &refinement[1] else {
        panic!("expected a term")
    };
    let PartITerm::Pattern(pattern) = term.as_ref() else {
        panic!("expected a pattern")
    };
    let PatternKind::Constructor {
        name,
        fields,
        named,
    } = &pattern.kind
    else {
        panic!("expected a constructor pattern");
    };
    assert_eq!(name, "Some");
    assert!(!named);
    assert_eq!(fields.len(), 1);
    assert_eq!(fields[0].1.kind, PatternKind::Wild);
    assert_eq!(&source[pattern.span.clone()], "Some(_)");
}

#[test]
fn effect_grades_keep_the_comparator_and_operand() {
    use vesper_syntax::ast::{
        BOUNDED_EFFECT_GRADE, EQUALITY_EFFECT_GRADE, EXACT_EFFECT_GRADE, ExprKind, Item, Type,
    };

    let source =
        "fn budget[r: eff]() eff [ConstTime @ exact, Stack @ <= base + 8, Fuel @ == cap | r] {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(function.effects.tail.as_deref(), Some("r"));
    let instances = &function.effects.instances;
    assert_eq!(instances[0].args, [Type::named(EXACT_EFFECT_GRADE)]);
    let bound = annotation(&instances[1].args[0], BOUNDED_EFFECT_GRADE);
    assert_binary_annotation(&bound[0], source, "+", "base", 8);
    let equality = annotation(&instances[2].args[0], EQUALITY_EFFECT_GRADE);
    assert_eq!(
        annotation_expr(&equality[0]).kind,
        ExprKind::Name("cap".into())
    );
}

#[test]
fn clock_binder_keeps_its_name_and_kind() {
    use vesper_syntax::ast::{CLOCK_BOUND_TYPE, Item};

    let source = "fn delayed[k: /* clock kind */ clock, T](v: Later[k, T]) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(function.generics[0].name, "k");
    assert!(!function.generics[0].row);
    assert_eq!(
        parsed.module.trait_bounds[0].trait_ref.name,
        CLOCK_BOUND_TYPE
    );
    assert_eq!(parsed.module.trait_bounds[0].param, "k");
    assert_eq!(
        surface(source)
            .descendants()
            .find(|node| node.kind() == parser::CLOCK_BINDER)
            .unwrap()
            .text()
            .to_string(),
        "k: /* clock kind */ clock"
    );
}

#[test]
fn out_parameters_preserve_open_intervals_and_index_lists() {
    use vesper_syntax::ast::{
        ExprKind, Item, Literal, PARAM_INDEX_RANGE, PARAM_INDEX_SELECTOR, Pass, Type,
    };

    let source = "fn init(out head[..mid]: u8, out tail[mid..]: u8, out cell[1, 2]: u8) {}";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    for parameter in &function.params {
        assert_eq!(parameter.pass, Pass::Out);
        assert_eq!(
            annotation(&parameter.ty, PARAM_INDEX_SELECTOR)[0],
            Type::named("u8")
        );
    }
    for (i, (missing, present)) in [(0, 1), (1, 0)].into_iter().enumerate() {
        let selector = &annotation(&function.params[i].ty, PARAM_INDEX_SELECTOR)[1];
        let endpoints = annotation(selector, PARAM_INDEX_RANGE);
        assert_eq!(endpoints[missing], Type::Infer);
        assert_eq!(
            annotation_expr(&endpoints[present]).kind,
            ExprKind::Name("mid".into())
        );
    }
    let Type::Tuple(indices) = &annotation(&function.params[2].ty, PARAM_INDEX_SELECTOR)[1] else {
        panic!("expected a tuple of indices");
    };
    assert_eq!(indices.len(), 2);
    for (index, expected) in indices.iter().zip([1, 2]) {
        assert_eq!(
            annotation_expr(index).kind,
            ExprKind::Literal(Literal::Int(expected))
        );
    }
}

#[test]
fn out_modes_survive_parameter_and_call_lowering() {
    use vesper_syntax::ast::{ExprKind, Item, Pass, Statement};

    let source =
        "fn init(out result: u64) {} fn run(inout buffer: [u8; 8]) { init(out buffer[1..3]); }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let [Item::Function(init), Item::Function(run)] = parsed.module.items.as_slice() else {
        panic!("expected two functions");
    };
    assert_eq!(init.params[0].pass, Pass::Out);
    let ExprKind::Block { statements, .. } = &run.body.as_ref().unwrap().kind else {
        panic!("expected block");
    };
    let Statement::Expr(call) = &statements[0] else {
        panic!("expected call statement");
    };
    let ExprKind::Call { args, .. } = &call.kind else {
        panic!("expected call");
    };
    assert_eq!(args[0].pass, Pass::Out);
    assert!(args[0].explicit);
}

#[test]
fn type_mode_spec_keeps_axis_names_contextual() {
    use vesper_syntax::ast::{
        Item, MODE_CONTENDED, MODE_LIFO, MODE_LINEAR, MODE_PORTABLE, MODE_SPEC_TYPE, Type,
    };

    let source = "fn f(portable: u8 @ linear + portable + contended + lifo) { portable; }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected function");
    };
    assert_eq!(function.params[0].name, "portable");
    assert_eq!(
        function.params[0].ty,
        Type::Named(
            MODE_SPEC_TYPE.into(),
            vec![
                Type::named("u8"),
                Type::IntLiteral(MODE_LINEAR | MODE_PORTABLE | MODE_CONTENDED | MODE_LIFO),
            ],
        )
    );
    assert_eq!(parsed.syntax().text().to_string(), source);
}

#[test]
fn closure_mode_spec_is_lossless() {
    let root = surface("fn f() { let closure = || @ portable + lifo { 1 }; }");
    let node = root
        .descendants()
        .find(|node| node.kind() == parser::TYPE_MODE_SPEC)
        .expect("closure mode spec");
    assert_eq!(node.text().to_string(), "@ portable + lifo");
}

#[test]
fn malformed_forms_produce_diagnostics_and_retain_all_source_text() {
    for source in [
        "sugar bad : expr {}",
        "sugar bad : infix(`+=`, additive, left) { rule (go) => { x } }",
        "sugar bad : infix(`.+`, additive, sideways) { rule (go) => { x } }",
        "sugar bad : stmt { rule (go $..) => {} }",
        "sugar bad : stmt { rule (go $(x)) => {} }",
        "sugar bad : expr { rule (go $v:tag_value) => {$v} }",
        "fn f() { send req on sink ; }",
        "fn f() { let x = a .+ ; }",
        "fn f() { let x = frame |?> ; }",
        "fn f() { x |> parse(_ + 1) }",
        "fn f() { x |> parse(_); _ }",
        "fn f() { let x = bits{(]}; }",
        "fn f() { let x = ; send req on sink ch; }",
    ] {
        let result = parser::parse_surface_with_limits(source, ParseLimits::default()).unwrap();
        assert!(!result.diagnostics.is_empty(), "{source}");
        assert_eq!(result.syntax().text().to_string(), source);
    }
}

#[test]
fn nested_sugar_token_trees_obey_the_parser_depth_limit() {
    let source = format!("fn f() {{ bits{{{}0{}}} }}", "(".repeat(32), ")".repeat(32));
    let limits = ParseLimits {
        max_depth: 8,
        ..ParseLimits::default()
    };
    let result = parser::parse_surface_with_limits(&source, limits).unwrap();
    assert!(!result.diagnostics.is_empty());
    assert_eq!(result.syntax().text().to_string(), source);
}

#[test]
fn test_blocks_parse_their_declarations_and_phrases() {
    let root = surface(
        "test { sugar defer: stmt { rule (defer $b:block) => { $b } } fn f() { defer { cleanup() } } }",
    );
    for kind in [parser::SUGAR_DECL, parser::SUGAR_STMT, parser::SUGAR_GROUP] {
        assert!(root.descendants().any(|node| node.kind() == kind));
    }
    let bad = "macro invalid { tokens }";
    let parsed = parser::parse_surface_with_limits(bad, ParseLimits::default()).unwrap();
    assert!(!parsed.diagnostics.is_empty());
    assert_eq!(parsed.diagnostics[0].span, 0..5);
}

#[test]
fn bracket_heads_keep_token_trees_and_indexed_header_expressions() {
    let root = surface("fn f() { configure regs[.flags: 4] { go() }\nguard table[i] > 0; }");
    assert!(
        root.descendants()
            .any(|node| node.kind() == parser::SUGAR_GROUP && node.text() == "[.flags: 4]")
    );
    assert!(
        !root
            .descendants()
            .any(|node| node.kind() == parser::SUGAR_GROUP && node.text() == "[i]")
    );
}

#[test]
fn expression_macros_and_sugar_share_original_source_ranges() {
    let source = "sugar inc: infix(`.+`, additive, left) { rule ($a:expr .+ $b:expr) => { keep!($a) } }\nfn f() { keep!(value .+ delta) }\nmacro keep($x:expr) -> expr { quote { $x } }";
    let root = surface(source);
    let call = root
        .descendants()
        .find(|n| n.kind() == parser::SURFACE_MACRO_CALL)
        .unwrap();
    assert_eq!(call.text(), "keep!(value .+ delta)");
    let arg = call
        .children()
        .find(|n| n.kind() == parser::SURFACE_MACRO_ARG)
        .unwrap();
    assert_eq!(arg.text(), "value .+ delta");
    assert!(arg.descendants().any(|n| n.kind() == parser::DOTTED_EXPR));
    let decl = root
        .descendants()
        .find(|n| n.kind() == parser::SURFACE_MACRO_DECL)
        .unwrap();
    let span = decl.text_range();
    assert_eq!(
        &source[usize::from(span.start())..usize::from(span.end())],
        "macro keep($x:expr) -> expr { quote { $x } }"
    );
}
