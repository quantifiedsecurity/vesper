mod call_type_arguments;
mod effect_aliases;
mod expression_paths;
mod pattern_paths;
mod type_aliases;
mod type_projections;

#[test]
fn constants_retain_their_source_names_and_visibility() {
    let parsed = vesper_syntax::parser::parse(
        "fn before() {}\npub const ANSWER: u64 = 42;\n\
         enum Code: u64 { First = 1, Second }\nfn after() {}",
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let names: Vec<_> = parsed
        .constants
        .iter()
        .map(|decl| (decl.name.as_str(), decl.item, decl.public))
        .collect();
    assert_eq!(
        names,
        [
            ("ANSWER", 1, true),
            ("Code::First", 2, false),
            ("Code::Second", 3, false),
        ],
    );
    assert_eq!(
        parsed.constants,
        vesper_syntax::parser::ConstantDecl::from_adapters(&parsed.module)
    );
}

#[test]
fn package_constant_reads_keep_their_names_until_resolution() {
    use vesper_syntax::ast::{ExprKind, Item};

    let parsed = vesper_syntax::parser::parse_for_package(
        "const VALUE: u64 = 42; fn read() -> u64 { VALUE }",
        false,
    );
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(read) = &parsed.module.items[1] else {
        panic!("expected the read function");
    };
    let Some(ExprKind::Block {
        tail: Some(tail), ..
    }) = read.body.as_ref().map(|body| &body.kind)
    else {
        panic!("expected the read function's tail");
    };
    assert_eq!(tail.kind, ExprKind::Name("VALUE".into()));
}

#[test]
fn normative_ll2_grammar_is_machine_verified_conflict_free() {
    let report = vesper_syntax::ll2_grammar::normative_ll2_grammar().verify_ll2();
    assert!(
        report.is_valid_ll2(),
        "normative LL(2) grammar check failed: {report:?}"
    );
    assert!(report.nonterminal_count > 100);
    assert!(report.production_count > 200);
}

#[test]
fn chapter_2_manuscript_examples_parse_without_diagnostics() {
    let source = r##"
use @vesper-std/core::Option;

effect alias IoErr = [Fail[u32]];

pub struct Pair[T: copy] {
    pub first: T,
    second: T,
}

fn ch2_literals_and_ops(r#in: u8, s: ChunkSeq[u64]) -> u64 {
    let _hex: u8 = 0xff_u8;
    let _bin: u64 = 0b10_10;
    let _oct: u64 = 0o12;
    let _flt: f64 = 1_000.5_00e-0_3;
    let _ch: u32 = 'λ';
    let _byte: u8 = b'/';
    let _bstr = b"A\xFF\0";
    let _raw = r#"C:\new"#;
    let _wrap: u8 = 250u8 +% 3u8 *% 4u8 -% 1u8;
    let _sat: u8 = 250u8 +| 10u8;
    let _wide: u64 = r#in :> u64;
    let _checked = s[?0];
    let _fallback = _checked ?? 42;
    for b in 0..=255 {
        if b == 10 {
            break;
        }
    }
    region scratch(cap = 65_536) {
        let mut acc: u64 = _wide;
        acc |= 1;
        acc
    }
}

fn ch2_patterns_and_control(opt: Option[u8]) -> u8 {
    let Option::Some(val) = opt else {
        return 0;
    };
    match val {
        b'0'..=b'9' => 1,
        1 | 2 => 2,
        _ => 3,
    }
}
"##;
    let parsed = vesper_syntax::parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
}

#[test]
fn trusted_attribute_annotates_only_functions() {
    let axiom = "@trusted\npub fn ne_swap_axiom[T: copy + Eq](a: T, b: T)\n    where a != b\n    ensures b != a\n{}\n";
    let parsed = vesper_syntax::parser::parse(axiom);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let misplaced = vesper_syntax::parser::parse("@trusted\nstruct S {\n    x: u8,\n}\n");
    assert!(
        misplaced
            .diagnostics
            .iter()
            .any(|d| d.message == "@trusted may only annotate a fn declaration"),
        "{:?}",
        misplaced.diagnostics
    );
}

#[test]
fn verify_std_set_and_map_parse_with_ghost_decls_and_axioms() {
    let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let repo_root = manifest_dir.parent().unwrap().parent().unwrap();
    for rel in [
        "packages/vesper-std/verify/src/set.ves",
        "packages/vesper-std/verify/src/map.ves",
    ] {
        let source = std::fs::read_to_string(repo_root.join(rel))
            .unwrap_or_else(|err| panic!("failed to read {rel}: {err}"));
        let parsed = vesper_syntax::parser::parse(&source);
        assert!(
            parsed.diagnostics.is_empty(),
            "{rel} parse diagnostics: {:?}",
            parsed.diagnostics
        );
    }
}
