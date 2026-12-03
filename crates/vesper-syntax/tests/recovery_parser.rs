use vesper_syntax::{
    parser,
    recovery::{DeclarationStatus as DS, Limits, SiteKind},
};
#[test]
fn public_fields_preserve_tiled_temperature() {
    let source = "tiled(8) struct Particle { pub hot x: u64, pub cold y: u64, pub: u64 }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let vesper_syntax::ast::Item::Adt(adt) = &parsed.module.items[0] else {
        panic!()
    };
    let fields = &adt.variants[0].fields;
    assert_eq!(
        fields[0].temperature,
        Some(vesper_syntax::ast::FieldTemperature::Hot)
    );
    assert_eq!(
        fields[1].temperature,
        Some(vesper_syntax::ast::FieldTemperature::Cold)
    );
    assert_eq!(fields[2].name, "pub");
}
#[test]
fn compound_bitwise_assignments_are_lossless_single_tokens() {
    use vesper_syntax::lexer::{TokenKind, lex};

    let source = "// λ\nfn f(){x|=y; x&=y; x^=y; x<<=y; x>>=y; x||y; x&&y; x|y; x=y;}";
    let (tokens, diagnostics) = lex(source);
    assert!(diagnostics.is_empty());
    let operators: Vec<_> = tokens
        .iter()
        .filter_map(|token| {
            let text = &source[token.span.clone()];
            matches!(
                text,
                "|=" | "&=" | "^=" | "<<=" | ">>=" | "||" | "&&" | "|" | "="
            )
            .then_some((text, token.kind))
        })
        .collect();
    assert_eq!(
        operators,
        vec![
            ("|=", TokenKind::PipeEq),
            ("&=", TokenKind::AmpEq),
            ("^=", TokenKind::CaretEq),
            ("<<=", TokenKind::ShlEq),
            (">>=", TokenKind::ShrEq),
            ("||", TokenKind::Or),
            ("&&", TokenKind::And),
            ("|", TokenKind::Pipe),
            ("=", TokenKind::Eq),
        ]
    );
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    for kind in [
        TokenKind::PipeEq,
        TokenKind::AmpEq,
        TokenKind::CaretEq,
        TokenKind::ShlEq,
        TokenKind::ShrEq,
    ] {
        assert_eq!(
            recovered
                .syntax()
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|token| token.kind().0 == kind as u16)
                .count(),
            1
        );
    }
}
#[test]
fn raw_identifiers_preserve_spans_and_count_the_prefix_toward_the_byte_limit() {
    use vesper_syntax::recovery::{Error, Resource};

    let raw_name = "r#out";
    let source = "fn r#out(r#in: u64) -> u64 { r#in }";
    let mut limits = Limits {
        max_identifier_bytes: raw_name.len(),
        ..Limits::default()
    };
    let recovered = parser::parse_recovery(source, limits).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    let declaration = &recovered.declarations()[0];
    assert_eq!(declaration.status, DS::Complete);
    assert_eq!(&source[declaration.name_span.clone().unwrap()], raw_name);
    let module = parser::parse_complete_items(&recovered, &[0], limits).unwrap();
    let vesper_syntax::ast::Item::Function(function) = &module.items[0] else {
        panic!("expected a function");
    };
    assert_eq!(function.name, "out");
    assert_eq!(function.params[0].name, "in");

    limits.max_identifier_bytes -= 1;
    assert_eq!(
        parser::parse_recovery(source, limits).unwrap_err(),
        Error::Budget(Resource::Identifier)
    );
}
#[test]
fn raw_strings_keep_their_contents_and_delimiters() {
    use vesper_syntax::ast::{ExprKind, Item, Literal};

    let source = r###"fn f() { r##"λ\n"#
// this is string content"## }"###;
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    let ExprKind::Block {
        tail: Some(tail), ..
    } = &function.body.as_ref().unwrap().kind
    else {
        panic!("expected a block with a tail expression");
    };
    assert!(
        matches!(&tail.kind, ExprKind::Literal(Literal::String(text)) if text == "λ\\n\"#\n// this is string content")
    );
    let missing_delimiter = r##"fn f() { r##"missing the closing hashes" }"##;
    assert!(!parser::parse(missing_delimiter).diagnostics.is_empty());
    let malformed_prefix = "r##name";
    let (tokens, _) = vesper_syntax::lexer::lex(malformed_prefix);
    assert_eq!(tokens[0].kind, vesper_syntax::lexer::TokenKind::Error);
    assert_eq!(tokens[0].span, 0..3);
}

#[test]
fn multiline_strings_strip_the_closing_indentation() {
    use vesper_syntax::ast::{ExprKind, Item, Literal};

    let source = "fn f() { \"\"\"\r\n\t\"first\"\\n\r\n\t\tsecond\r\n  \r\n\t\"\"\" }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    let ExprKind::Block {
        tail: Some(tail), ..
    } = &function.body.as_ref().unwrap().kind
    else {
        panic!("expected a block with a tail expression");
    };
    assert!(
        matches!(&tail.kind, ExprKind::Literal(Literal::String(text)) if text == "\"first\"\n\n\tsecond\n")
    );
    for source in [
        "fn f() { \"\"\"inline\n\"\"\" }",
        "fn f() { \"\"\"\nless indentation\n  \"\"\" }",
        "fn f() { \"\"\"\n  invalid \\x4\n  \"\"\" }",
    ] {
        assert!(!parser::parse(source).diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn cooked_escape_values_preserve_scalars_and_nul() {
    use vesper_syntax::ast::{ExprKind, Item, Literal};

    let source = r#"fn f() { "\0\xE9\u{1F642}\'" }"#;
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let Item::Function(function) = &parsed.module.items[0] else {
        panic!("expected a function");
    };
    let ExprKind::Block {
        tail: Some(tail), ..
    } = &function.body.as_ref().unwrap().kind
    else {
        panic!("expected a block with a tail expression");
    };
    assert!(matches!(&tail.kind, ExprKind::Literal(Literal::String(text)) if text == "\0é🙂'"));
    for escape in [
        r"\x4",
        r"\xGG",
        r"\u{}",
        r"\u{D800}",
        r"\u{110000}",
        r"\u{0000000}",
        r"\u0041",
        r"\uD83D\uDE42",
        r"\/",
        r"\b",
        r"\f",
    ] {
        let source = format!(r#"fn f() {{ "{escape}" }}"#);
        assert!(!parser::parse(&source).diagnostics.is_empty(), "{source}");
    }
}

#[test]
fn real_source_siblings_and_missing_member_are_preserved() {
    let source = "// 🦀\nfn broken(){let tx=1;tx.}\nfn sibling()->u64{42}\n";
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.source(), source);
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert_eq!(recovered.declarations().len(), 2);
    assert_eq!(recovered.declarations()[0].status, DS::Recovered);
    assert_eq!(recovered.declarations()[1].status, DS::Complete);
    assert!(recovered.sites().iter().any(|s| {
        s.kind == SiteKind::MissingMember
            && s.receiver
                .as_ref()
                .is_some_and(|r| &source[r.root.clone()] == "tx")
    }));
    assert!(
        recovered
            .syntax()
            .descendants()
            .any(|n| n.kind() == parser::INCOMPLETE)
    );
    let module = parser::parse_complete_items(&recovered, &[1], Limits::default()).unwrap();
    assert_eq!(module.items.len(), 1);
    let vesper_syntax::ast::Item::Function(f) = &module.items[0] else {
        panic!()
    };
    assert_eq!(f.name, "sibling");
    assert_eq!(&source[f.span.clone()], "fn sibling()->u64{42}");
}
#[test]
fn complete_bodies_have_real_block_ranges_and_original_absolute_ast_spans() {
    let source = "fn first(in x:u64)->u64{x}\nfn second()->u64{42}";
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert!(recovered.diagnostics().is_empty());
    for d in recovered.declarations() {
        assert_eq!(d.status, DS::Complete);
        assert_eq!(d.body_green_span, d.body_span);
    }
    let actual = parser::parse_complete_items(&recovered, &[0, 1], Limits::default()).unwrap();
    assert_eq!(actual, parser::parse(source).module);
}
#[test]
fn statement_anchors_continue_after_missing_member_without_exposing_partial_ast() {
    let source = "fn broken(){tx. let after=1; after}\nfn sibling()->u64{42}";
    let r = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(r.syntax().text().to_string(), source);
    assert_eq!(r.declarations()[0].status, DS::Recovered);
    assert!(
        r.syntax()
            .descendants()
            .any(|n| n.kind() == parser::PATTERN && n.text().to_string().contains("after"))
    );
    assert_eq!(r.declarations()[1].status, DS::Complete);
    assert!(parser::parse_complete_items(&r, &[0], Limits::default()).is_err());
}
#[test]
fn public_function_is_a_complete_recoverable_declaration() {
    let source = "pub fn f(){} fn g(){}";
    let r = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(r.syntax().text().to_string(), source);
    assert_eq!(r.declarations()[0].status, DS::Complete);
    assert_eq!(
        r.declarations()[0].kind,
        vesper_syntax::recovery::DeclarationKind::Function
    );
    assert_eq!(&source[r.declarations()[0].span.clone()], "pub fn f(){}");
    assert!(parser::parse_complete_items(&r, &[0], Limits::default()).is_ok());
}
#[test]
fn mode_prefixed_types_and_unambiguous_function_siblings_have_valid_inventory() {
    let source = "// 🦀 é\r\nlinear struct Tx{}\r\nfn good()->u64{1}\r\nfn damaged(sink tx:Tx){tx.}\r\nfn leak(sink other:Tx){}\r\n";
    let r = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(r.declarations().len(), 4);
    assert_eq!(r.declarations()[0].status, DS::Complete);
    assert_eq!(
        &source[r.declarations()[0].span.clone()],
        "linear struct Tx{}"
    );
    assert_eq!(r.declarations()[2].status, DS::Recovered);
    assert_eq!(r.declarations()[3].status, DS::Complete);
}
#[test]
fn complete_impl_and_model_methods_are_not_top_level_functions_or_headers() {
    for source in [
        "copy struct S{x:u64} impl S{fn get(in self)->u64{self.x}} fn after(){}",
        "copy struct S{x:u64} trait Get{fn get(in self)->u64;} model M:Get for S{fn get(in self)->u64{self.x}} fn after(){}",
    ] {
        let r = parser::parse_recovery(source, Limits::default()).unwrap();
        assert_eq!(r.syntax().text().to_string(), source);
        assert!(r.declarations().iter().all(|d| d.status == DS::Complete));
        assert_eq!(
            r.declarations()
                .iter()
                .filter(|d| d.kind == vesper_syntax::recovery::DeclarationKind::Function)
                .count(),
            1
        );
    }
}
#[test]
fn unclosed_effect_and_impl_do_not_guess_methods_as_global_siblings() {
    for source in [
        "effect E{fn broken(; fn maybe()->u64{42}",
        "impl S{fn broken(){x. fn maybe()->u64{42}",
    ] {
        let r = parser::parse_recovery(source, Limits::default()).unwrap();
        assert_eq!(r.syntax().text().to_string(), source);
        assert_eq!(r.declarations().len(), 1);
        assert_eq!(r.declarations()[0].status, DS::Opaque);
    }
}

#[test]
fn legacy_self_names_and_projections_retain_actual_token_ranges() {
    let source = "fn self(){} fn broken(){tx.self.}";
    let r = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(r.syntax().text().to_string(), source);
    assert_eq!(r.declarations()[0].status, DS::Complete);
    let site = r
        .sites()
        .iter()
        .find(|s| s.kind == SiteKind::MissingMember)
        .unwrap();
    assert_eq!(site.span.start, site.span.end);
    assert_eq!(site.owner, Some(1));
    let receiver = site.receiver.as_ref().unwrap();
    assert_eq!(&source[receiver.root.clone()], "tx");
    assert_eq!(receiver.projections.len(), 1);
    assert_eq!(&source[receiver.projections[0].clone()], "self");
}

#[test]
fn missing_member_retains_raw_receiver_and_projection_spans() {
    let source = "fn broken(){r#in.r#out.next.}";
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    let site = recovered
        .sites()
        .iter()
        .find(|s| s.kind == SiteKind::MissingMember)
        .unwrap();
    let receiver = site.receiver.as_ref().unwrap();
    assert_eq!(&source[receiver.root.clone()], "r#in");
    let fields: Vec<_> = receiver
        .projections
        .iter()
        .map(|span| &source[span.clone()])
        .collect();
    assert_eq!(fields, ["r#out", "next"]);
}

#[test]
fn missing_calls_and_braces_recover_only_unambiguous_real_siblings() {
    for source in [
        "fn damaged(sink tx:Tx){unknown(}\r\nfn leak(sink other:Tx){}",
        "fn damaged(sink tx:Tx){\r\nfn leak(sink other:Tx){}",
    ] {
        let r = parser::parse_recovery(source, Limits::default()).unwrap();
        assert_eq!(r.syntax().text().to_string(), source);
        assert_eq!(r.declarations().len(), 2, "{source}");
        assert_eq!(r.declarations()[0].status, DS::Recovered);
        assert_eq!(r.declarations()[1].status, DS::Complete);
    }
}

#[test]
fn lexical_and_macro_contexts_do_not_mint_declarations_from_text() {
    for source in [
        "fn payload(){opaque!(fn forged(){})}\r\nfn real(){}",
        "fn payload(){let s=\"fn forged(){}\";} // fn fake(){}\nfn real(){}",
        "/* fn forged(){} */ fn real(){}",
    ] {
        let r = parser::parse_recovery(source, Limits::default()).unwrap();
        assert_eq!(r.syntax().text().to_string(), source);
        assert!(r.declarations().iter().all(|d| {
            d.name_span
                .as_ref()
                .is_none_or(|span| &source[span.clone()] != "forged")
        }));
        if source.contains("opaque!") {
            assert!(r.sites().iter().any(|s| s.kind == SiteKind::OpaqueMacro));
        }
    }
    let source = "fn payload(){let s=\"unterminated\nfn forged(){}";
    let r = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(r.syntax().text().to_string(), source);
    assert_eq!(r.declarations().len(), 1);
    assert_eq!(r.declarations()[0].status, DS::Opaque);
    assert!(r.sites().iter().any(|s| s.kind == SiteKind::OpaqueLexical));
}

#[test]
fn complete_item_authority_rejects_recovered_duplicate_reversed_and_foreign_indices() {
    let r = parser::parse_recovery("fn bad(){x.} fn first(){} fn second(){}", Limits::default())
        .unwrap();
    for indices in [&[0][..], &[1, 1], &[2, 1], &[3]] {
        assert!(parser::parse_complete_items(&r, indices, Limits::default()).is_err());
    }
    let m = parser::parse_complete_items(&r, &[1, 2], Limits::default()).unwrap();
    assert_eq!(m.items.len(), 2);
}

#[test]
fn configured_budgets_reject_before_publishing_partial_snapshots() {
    use vesper_syntax::recovery::{Error, Resource};
    let mut limits = Limits {
        max_declarations: 1,
        ..Limits::default()
    };
    assert_eq!(
        parser::parse_recovery("fn a(){} fn b(){}", limits).unwrap_err(),
        Error::Budget(Resource::Declarations)
    );
    limits = Limits::default();
    limits.max_identifier_bytes = 1;
    assert_eq!(
        parser::parse_recovery("fn long(){}", limits).unwrap_err(),
        Error::Budget(Resource::Identifier)
    );
    limits = Limits::default();
    limits.max_sites = 1;
    assert_eq!(
        parser::parse_recovery("fn a(){x.;y.}", limits).unwrap_err(),
        Error::Budget(Resource::Sites)
    );
    limits = Limits::default();
    limits.parse.max_diagnostics = 1;
    assert_eq!(
        parser::parse_recovery("fn a(){let = ; let = ;}", limits).unwrap_err(),
        Error::Budget(Resource::Diagnostics)
    );
    limits = Limits::default();
    limits.max_work = 16;
    assert_eq!(
        parser::parse_recovery("fn a(){}", limits).unwrap_err(),
        Error::Budget(Resource::Work)
    );
    limits = Limits::default();
    limits.parse.max_depth = 2;
    assert_eq!(
        parser::parse_recovery("fn a(){((((1))))}", limits).unwrap_err(),
        Error::Budget(Resource::Depth)
    );
    limits = Limits::default();
    limits.max_metadata_bytes = 1;
    assert_eq!(
        parser::parse_recovery("fn a(){}", limits).unwrap_err(),
        Error::Budget(Resource::Metadata)
    );
}

#[test]
fn bounded_malformed_corpus_never_publishes_guessed_complete_items() {
    for source in [
        "fn",
        "fn f",
        "fn f(",
        "fn f{",
        "fn f(){",
        "fn f(){match x {A=>",
        "fn f(){handle x with {",
        "fn f(){let x = ; let y=2;y}",
        "fn f(){return (;} fn g(){}",
        "fn f(){[1,2;} fn g(){}",
        "fn f(){x. fn g(){}",
        "effect E{fn f(",
        "linear struct",
        "trait T{",
        "use model ;",
        "fn f(){/* unterminated fn false(){}",
        "fn f(){\"é🦀",
        "fn f(){x.0.}",
    ] {
        let r = parser::parse_recovery(source, Limits::default())
            .unwrap_or_else(|e| panic!("{source:?}: {e:?}"));
        assert_eq!(r.syntax().text().to_string(), source);
        for (i, d) in r.declarations().iter().enumerate() {
            if d.status != DS::Complete {
                assert!(parser::parse_complete_items(&r, &[i], Limits::default()).is_err());
            }
        }
    }
}

#[test]
fn every_original_prefix_of_contextual_sources_remains_lossless() {
    for source in [
        "// 🦀 é\r\nlinear struct Tx{}\r\nfn f(sink tx:Tx){let n=1;tx.finish()}\r\nfn sibling()->u64{42}",
        "effect E{fn op()->u64;} fn f()->u64 eff e:E{handle e.op() with e {return x=>x}}",
        "copy struct S{x:u64} impl S{fn get(in self)->u64{self.x}} fn f(){}",
        "fn f[inert](in x:Vec[u64])->u64{match x {A=>1,B=>2}}",
    ] {
        for end in source.char_indices().map(|(i, _)| i).chain([source.len()]) {
            let prefix = &source[..end];
            let r = parser::parse_recovery(prefix, Limits::default())
                .unwrap_or_else(|e| panic!("{prefix:?}: {e:?}"));
            assert_eq!(r.syntax().text().to_string(), prefix);
        }
    }
}

#[test]
fn public_functions_parse_losslessly_and_recover_after_damage() {
    let source =
        "pub /* visibility */ fn first(x: u64)->u64 { x }\npub fn broken(){tx.}\nfn last(){1}";
    let batch = parser::parse("pub /* visibility */ fn first(x: u64)->u64 { x }");
    assert!(batch.diagnostics.is_empty(), "{:?}", batch.diagnostics);
    let vesper_syntax::ast::Item::Function(f) = &batch.module.items[0] else {
        panic!()
    };
    assert_eq!(f.span.start, 0);
    assert_eq!(
        batch.syntax().text().to_string(),
        "pub /* visibility */ fn first(x: u64)->u64 { x }"
    );
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert_eq!(recovered.declarations().len(), 3);
    assert_eq!(recovered.declarations()[0].status, DS::Complete);
    assert_eq!(recovered.declarations()[1].status, DS::Recovered);
    assert_eq!(recovered.declarations()[2].status, DS::Complete);
}

#[test]
fn public_adts_and_effects_parse_and_recover_with_usage_modes() {
    let source = "pub struct Pair { left: u64, right: u64 }\npub linear enum Resultish { Good(u64), Bad }\npub linear effect Storage { fn read()->u64; }\nfn tail(){}";
    let batch = parser::parse(source);
    assert!(batch.diagnostics.is_empty(), "{:?}", batch.diagnostics);
    assert_eq!(batch.syntax().text().to_string(), source);
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert_eq!(recovered.declarations().len(), 4);
    for declaration in recovered.declarations() {
        assert_eq!(declaration.status, DS::Complete);
    }
    let module =
        parser::parse_complete_items(&recovered, &[0, 1, 2, 3], Limits::default()).unwrap();
    assert_eq!(module, batch.module);
    assert!(source[recovered.declarations()[0].span.clone()].starts_with("pub struct"));
    assert!(source[recovered.declarations()[1].span.clone()].starts_with("pub linear enum"));
    assert!(source[recovered.declarations()[2].span.clone()].starts_with("pub linear effect"));
}

#[test]
fn malformed_public_adt_retains_following_declarations() {
    let source = "pub struct Broken { value: }\npub enum Good { Value }\nfn tail(){}";
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert_eq!(recovered.declarations().len(), 3);
    assert_ne!(recovered.declarations()[0].status, DS::Complete);
    assert_eq!(recovered.declarations()[1].status, DS::Complete);
    assert_eq!(recovered.declarations()[2].status, DS::Complete);
}

#[test]
fn public_fields_and_a_field_named_pub_are_lossless() {
    let source = "pub struct Record { pub visible: u64, pub: u64 }\npub enum Message { Data { pub value: u64, pub: u64 } }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let vesper_syntax::ast::Item::Adt(record) = &parsed.module.items[0] else {
        panic!()
    };
    assert_eq!(record.variants[0].fields[0].name, "visible");
    assert_eq!(record.variants[0].fields[1].name, "pub");
    let vesper_syntax::ast::Item::Adt(message) = &parsed.module.items[1] else {
        panic!()
    };
    assert_eq!(message.variants[0].fields[0].name, "value");
    assert_eq!(message.variants[0].fields[1].name, "pub");
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert!(
        recovered
            .declarations()
            .iter()
            .all(|d| d.status == DS::Complete)
    );
    let rebuilt = parser::parse_complete_items(&recovered, &[0, 1], Limits::default()).unwrap();
    assert_eq!(rebuilt, parsed.module);
}

#[test]
fn public_methods_parse_in_inherent_impls_and_conformances() {
    let source = "copy struct Boxed { value: u64 }\nimpl Boxed { pub /* visible */ fn get(in self)->u64 { self.value } fn plain(in self)->u64 { self.value } }\ntrait Read { fn read(in self)->u64; }\nimpl Read for Boxed { pub fn read(in self)->u64 { self.value } }\nmodel Local: Read for Boxed { pub fn read(in self)->u64 { self.value } }";
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    assert_eq!(parsed.syntax().text().to_string(), source);
    let vesper_syntax::ast::Item::Impl { methods, .. } = &parsed.module.items[1] else {
        panic!()
    };
    assert!(source[methods[0].span.clone()].starts_with("pub /* visible */ fn get"));
    assert!(source[methods[1].span.clone()].starts_with("fn plain"));
    for index in [3, 4] {
        let vesper_syntax::ast::Item::Conformance(conformance) = &parsed.module.items[index] else {
            panic!()
        };
        assert!(source[conformance.methods[0].span.clone()].starts_with("pub fn read"));
    }
    let recovered = parser::parse_recovery(source, Limits::default()).unwrap();
    assert_eq!(recovered.syntax().text().to_string(), source);
    assert!(
        recovered
            .declarations()
            .iter()
            .all(|d| d.status == DS::Complete)
    );
    // Inherent impl ASTs intentionally have no item span and cannot yet be
    // reparsed through this sealed API, even when their recovery is complete.
    let reparsed =
        parser::parse_complete_items(&recovered, &[0, 2, 3, 4], Limits::default()).unwrap();
    assert_eq!(
        reparsed.items,
        [0, 2, 3, 4].map(|i| parsed.module.items[i].clone())
    );
}
