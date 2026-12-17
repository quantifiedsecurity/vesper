use std::path::PathBuf;
use vesper_core::ast::{ExprKind, Item, Literal, PatternKind, Type, VisitSpans};
use vesper_syntax::parser::{
    CONST_PREFIX, ConstantDecl, parse, parse_complete_items, parse_recovery,
};
use vesper_syntax::recovery::Limits;

const MODIFIED_M3_VES_FILES: &[&str] = &[
    "packages/vesper-front/src/parse.ves",
    "packages/vesper-ast/src/lib.ves",
    "packages/vesper-ast/src/lower.ves",
    "packages/vesper-ast/src/merge.ves",
    "packages/vesper-ast/src/words.ves",
    "packages/vesper-ast/src/dump.ves",
    "packages/vesper-ast/src/hir_json.ves",
    "packages/vesper-ffi-lowering/rewrite/src/callbacks.ves",
    "packages/vesper-check-names-packages/src/state.ves",
    "packages/vesper-check-names-packages/src/load.ves",
    "packages/vesper-check-names-packages/src/constants.ves",
    "packages/vesper-check-names-packages/src/resolve.ves",
    "packages/vesper-check-names-packages/src/rename.ves",
    "packages/vesper-check-collect/src/lib.ves",
    "packages/vesper-check-world/src/lib.ves",
    "packages/vesper-check-core-typing/src/exprs.ves",
    "packages/vesper-check-lower-input/src/consts.ves",
    "packages/vesper-check-lower-input/src/editor_lens.ves",
    "packages/vesper-check-lower-input/src/section.ves",
    "packages/vesper-place-ir-lower/src/ast.ves",
    "packages/vesper-place-ir-lower/src/lower.ves",
    "packages/vesper-stage2/src/collect.ves",
    "packages/vesper-stage2/src/ast_lower.ves",
    "packages/vesper-stage2/src/typecheck.ves",
    "packages/vesper-stage2/src/tables.ves",
    "packages/vesper-stage2/src/facts.ves",
    "packages/vesper-export-build/src/lib.ves",
    "packages/vesper-codegen-export/src/plan.ves",
    "packages/vesper-codegen-export/src/handoff.ves",
    "packages/vesper-codegen-export/src/iface.ves",
    "packages/vesper-codegen-export/src/json.ves",
    "packages/vesper-codegen-export/src/binding.ves",
    "packages/vesper-codegen-export/src/binding_v2.ves",
    "packages/vesper-codegen-export/src/native.ves",
];

#[test]
fn const_and_value_enums_emit_first_class_constant_decl_without_adapters() {
    let source = "\
@export(abi 3)
pub const API_REV: u32 = 4;
const LOCAL: u64 = 10;
@export const EXPORTED_LOCAL: u64 = 20;
@export pub const EXPORTED_PUB: u64 = 30;
pub @export const PUB_EXPORTED: u64 = 40;
enum Code: u64 { First = 1, Second }
pub enum Untyped: _ { Zero, One }
";
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);

    // Zero synthetic CONST_PREFIX Function adapters exist anywhere in module.items.
    for item in &parsed.module.items {
        if let Item::Function(f) = item {
            assert!(
                !f.name.starts_with(CONST_PREFIX),
                "unexpected synthetic adapter function: {}",
                f.name
            );
        }
    }

    assert_eq!(parsed.constants.len(), 9);
    assert_eq!(
        parsed.constants,
        ConstantDecl::from_adapters(&parsed.module)
    );

    let summary: Vec<_> = parsed
        .constants
        .iter()
        .map(|decl| {
            let ast_decl = decl
                .declaration(&parsed.module)
                .expect("ConstantDecl::declaration must resolve to Item::Constant");
            assert!(decl.adapter(&parsed.module).is_none());
            (
                ast_decl.name.as_str(),
                ast_decl.public,
                ast_decl.exported,
                ast_decl.ty == Type::Infer,
            )
        })
        .collect();

    assert_eq!(
        summary,
        [
            ("API_REV", true, false, false),
            ("LOCAL", false, false, false),
            ("EXPORTED_LOCAL", false, true, false),
            ("EXPORTED_PUB", true, true, false),
            ("PUB_EXPORTED", true, true, false),
            ("Code::First", false, false, false),
            ("Code::Second", false, false, false),
            ("Untyped::Zero", true, false, true),
            ("Untyped::One", true, false, true),
        ]
    );
}

#[test]
fn typed_const_reads_stay_expr_name_while_folding_and_patterns_work() {
    let source = "\
const BASE: u64 = 40;
const ANSWER: u64 = BASE + 2;
enum Mask: _ { Low = 1, High = 2 }
fn use_consts(x: u64) -> u64 {
    let y: u64 = ANSWER + Mask::High;
    match x {
        ANSWER => y,
        _ => BASE,
    }
}
";
    let parsed = parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    // Scalar constant ANSWER folds directly on ConstantDecl.value (no Block wrapper).
    let answer = parsed.constants[1]
        .declaration(&parsed.module)
        .expect("ANSWER declaration");
    assert_eq!(answer.name, "ANSWER");
    assert_eq!(answer.value.kind, ExprKind::Literal(Literal::Int(42)));

    // Inspect use_consts: typed constant reads remain ExprKind::Name, untyped
    // value enum member Mask::High becomes Literal(2), match arm ANSWER becomes
    // PatternKind::Literal(42).
    let Item::Function(func) = parsed.module.items.last().expect("use_consts") else {
        panic!("expected Function item");
    };
    let Some(ExprKind::Block {
        statements,
        tail: Some(tail),
    }) = func.body.as_ref().map(|b| &b.kind)
    else {
        panic!("expected block body");
    };
    let vesper_core::ast::Statement::Let { value, .. } = &statements[0] else {
        panic!("expected let statement");
    };
    let ExprKind::Binary(op, left, right) = &value.kind else {
        panic!("expected binary expression, got {:?}", value.kind);
    };
    assert_eq!(op, "+");
    assert_eq!(left.kind, ExprKind::Name("ANSWER".into()));
    assert_eq!(right.kind, ExprKind::Literal(Literal::Int(2)));

    let ExprKind::Match { arms, .. } = &tail.kind else {
        panic!("expected match expression");
    };
    assert_eq!(arms[0].0.kind, PatternKind::Literal(Literal::Int(42)));
    assert_eq!(arms[1].1.kind, ExprKind::Name("BASE".into()));
}

#[test]
fn constant_decl_visit_spans_shifts_all_spans() {
    let mut parsed = parse("const SHIFTED: u32 = 1 + 2;");
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);

    const SHIFT: usize = 100;
    let before = parsed.module.items[0].clone();
    parsed.module.visit_spans(&mut |span| {
        span.start += SHIFT;
        span.end += SHIFT;
    });

    let (Item::Constant(before_c), Item::Constant(after_c)) = (&before, &parsed.module.items[0])
    else {
        panic!("expected Item::Constant");
    };
    assert_eq!(after_c.span.start, before_c.span.start + SHIFT);
    assert_eq!(after_c.span.end, before_c.span.end + SHIFT);
    assert_eq!(after_c.value.span.start, before_c.value.span.start + SHIFT);
    assert_eq!(after_c.value.span.end, before_c.value.span.end + SHIFT);
}

#[test]
fn bare_export_on_non_const_emits_diagnostic() {
    let parsed = parse("@export fn nope() -> u32 { 1 }");
    assert!(
        !parsed.diagnostics.is_empty(),
        "expected diagnostic for bare @export on fn"
    );
    assert!(
        parsed
            .diagnostics
            .iter()
            .any(|d| d.message.contains("@export without arguments")),
        "unexpected diagnostics: {:?}",
        parsed.diagnostics
    );
}

#[test]
fn duplicate_bare_export_attr_emits_diagnostic() {
    for source in [
        "@export @export const DUP1: u64 = 1;\n",
        "@export pub @export const DUP2: u64 = 2;\n",
        "pub @export @export const DUP3: u64 = 3;\n",
    ] {
        let parsed = parse(source);
        assert_eq!(parsed.syntax().text().to_string(), source);
        assert!(
            parsed
                .diagnostics
                .iter()
                .any(|d| d.message.contains("duplicate @export")),
            "expected duplicate @export diagnostic for `{source}`, got {:?}",
            parsed.diagnostics
        );
    }
}

#[test]
fn recovery_driver_handles_consts_and_value_enums() {
    let const_source = "\
const LOCAL: u64 = 1;
pub const PUB_VAL: u64 = 2;
@export const EXP_VAL: u64 = 3;
@export pub const EXP_PUB_VAL: u64 = 4;
";
    let const_rec = parse_recovery(const_source, Limits::default()).expect("parse_recovery consts");
    assert_eq!(const_rec.syntax().text().to_string(), const_source);
    assert_eq!(const_rec.source(), const_source);

    let enum_source = "\
enum Code: u8 { A = 1, B }
pub enum Untyped: _ { X = 10, Y }
";
    let enum_rec = parse_recovery(enum_source, Limits::default()).expect("parse_recovery enums");
    assert!(enum_rec.diagnostics().is_empty());
    let indices: Vec<usize> = (0..enum_rec.declarations().len()).collect();
    let module = parse_complete_items(&enum_rec, &indices, Limits::default())
        .expect("parse_complete_items must accept value enums emitted as Item::Constant");
    let names: Vec<&str> = module
        .items
        .iter()
        .map(|item| match item {
            Item::Constant(c) => c.name.as_str(),
            other => panic!("expected Item::Constant, got {other:?}"),
        })
        .collect();
    assert_eq!(names, ["Code::A", "Code::B", "Untyped::X", "Untyped::Y"]);
}

#[test]
fn modified_m3_stage2_ves_files_parse_cleanly() {
    let workspace_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .and_then(|p| p.parent())
        .expect("workspace root")
        .to_path_buf();

    for rel in MODIFIED_M3_VES_FILES {
        let path = workspace_root.join(rel);
        let source = std::fs::read_to_string(&path)
            .unwrap_or_else(|err| panic!("failed to read {}: {err}", path.display()));
        let parsed = parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{rel} had parse diagnostics: {:?}",
            parsed.diagnostics
        );
        assert_eq!(
            parsed.syntax().text().to_string(),
            source,
            "{rel} failed lossless CST round-trip"
        );
    }
}
