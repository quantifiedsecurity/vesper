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
