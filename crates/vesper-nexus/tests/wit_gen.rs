//! The `.wit` generator: golden Vesper and Rust output, the Vesper output
//! parses and is canonically formatted, the generated Rust bindings drive a
//! real component, and unsupported constructs are typed errors.
//!
//! Set `VESPER_BLESS=1` to rewrite the golden files after an intended change.

use std::path::PathBuf;
use vesper_nexus::guests::{BLOB_PLUGIN, scenario};
use vesper_nexus::wit_gen::{MAX_WIT_BYTES, WitBindings, WitGenError, generate_reference};
#[cfg(not(target_arch = "wasm32"))]
use vesper_nexus::wit_gen::{
    WIT_COLLISION, WIT_COMPONENT, WIT_PARSE, WIT_TOO_LARGE, WIT_UNSUPPORTED, WIT_WORLD,
    wit_bindings, wit_bindings_for, wit_diagnostic, wit_diagnostic_for, wit_missing_export,
    wit_rust, wit_vesper,
};
use vesper_nexus::{NexusConfig, NexusEngine, PLUGIN_WIT, PluginError, TenantId, WitHandle};

const KV_WIT: &str = include_str!("wit/kv.wit");
const HANDLES_WIT: &str = include_str!("wit/handles.wit");

// Check the public API independently of which implementation it selects.
// The expected bytes and typed errors always come from wit-parser.
fn generate(source: &str, world: Option<&str>) -> Result<WitBindings, WitGenError> {
    let reference = generate_reference(source, world);
    let public = vesper_nexus::wit_gen::generate(source, world);
    assert_eq!(public, reference, "public generator for {world:?}");
    reference
}

#[cfg(not(target_arch = "wasm32"))]
fn compare_diagnostic(wit: &str, world: &str, failure: Option<&WitGenError>) {
    let actual = wit_diagnostic(wit.as_bytes(), world);
    let d = actual.as_ref();
    let mut unsupported = ("", "");
    let mut collision = ("", "", "");
    let expected = match failure {
        None => 0,
        Some(WitGenError::TooLarge { .. }) => WIT_TOO_LARGE,
        Some(WitGenError::Parse(detail)) => {
            assert_eq!(d.message().as_slice(), detail.as_bytes(), "{world}: {wit}");
            WIT_PARSE
        }
        Some(WitGenError::World(detail)) => {
            assert_eq!(d.message().as_slice(), detail.as_bytes(), "{world}: {wit}");
            WIT_WORLD
        }
        Some(WitGenError::Unsupported { item, construct }) => {
            unsupported = (item.as_str(), *construct);
            WIT_UNSUPPORTED
        }
        Some(WitGenError::NameCollision {
            name,
            first,
            second,
        }) => {
            collision = (name.as_str(), first.as_str(), second.as_str());
            WIT_COLLISION
        }
    };
    assert_eq!(d.status(), expected, "{world}: {wit}");
    if let Some(error @ (WitGenError::Unsupported { .. } | WitGenError::NameCollision { .. })) =
        failure
    {
        assert_eq!(
            d.message().as_slice(),
            error.to_string().as_bytes(),
            "{world}: {wit}"
        );
    }
    fn read(bytes: &[u8]) -> &str {
        std::str::from_utf8(bytes).unwrap()
    }
    assert_eq!(read(d.item().as_slice()), unsupported.0, "{world}: {wit}");
    assert_eq!(
        read(d.construct().as_slice()),
        unsupported.1,
        "{world}: {wit}"
    );
    assert_eq!(read(d.name().as_slice()), collision.0, "{world}: {wit}");
    assert_eq!(read(d.first().as_slice()), collision.1, "{world}: {wit}");
    assert_eq!(read(d.second().as_slice()), collision.2, "{world}: {wit}");
}

#[cfg(not(target_arch = "wasm32"))]
fn compare_port(wit: &str, world: &str, expected: &WitBindings) {
    let combined = wit_bindings(wit.as_bytes(), world).unwrap();
    let view = combined.as_ref();
    assert_eq!(view.world().as_slice(), expected.world.as_bytes());
    assert_eq!(view.vesper().as_slice(), expected.vesper.as_bytes());
    assert_eq!(view.rust().as_slice(), expected.rust.as_bytes());
    let actual = wit_vesper(wit.as_bytes(), world).unwrap();
    assert_eq!(std::str::from_utf8(&actual).unwrap(), expected.vesper);
    let actual = wit_rust(wit.as_bytes(), world).unwrap();
    assert_eq!(std::str::from_utf8(&actual).unwrap(), expected.rust);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_world_selectors_parse_escaped_identifiers_and_trivia() {
    const SOURCE: &str = "package %package:%interface@1.2.3;
        world %world { export run: func(); }
        world other {}";
    for (selector, missing) in [
        ("%world", "run"),
        (" %other /* selected */", ""),
        ("%package:%interface/%world", "run"),
        ("%package /* ns */ : %interface / %world @1.2.3", "run"),
    ] {
        let expected = generate(SOURCE, Some(selector)).unwrap();
        compare_diagnostic(SOURCE, selector, None);
        compare_port(SOURCE, selector, &expected);
        assert_exports(SOURCE, selector, "(component)", missing);
    }
    for selector in [
        "world",
        "package:interface/world@1.2.3",
        "%package:%interface/world",
        "%world extra",
        "%world@1.2.3",
        "/* no name */",
        "%other /*",
    ] {
        let failure = generate(SOURCE, Some(selector)).unwrap_err();
        assert!(matches!(failure, WitGenError::World(_)), "{selector}");
        compare_diagnostic(SOURCE, selector, Some(&failure));
        assert_eq!(
            wit_bindings(SOURCE.as_bytes(), selector).unwrap_err(),
            WIT_WORLD
        );
        assert_eq!(
            wit_missing_export(SOURCE.as_bytes(), selector, b"(component)"),
            Err(WIT_WORLD)
        );
    }
    let invalid = "package ex:test; world main { export bad: func(arg: missing); }";
    let failure = generate(invalid, Some("%")).unwrap_err();
    assert!(matches!(failure, WitGenError::Parse(_)));
    compare_diagnostic(invalid, "%", Some(&failure));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_selectors_are_independent_of_the_source_byte_limit() {
    const SOURCE: &str = "package ex:choice; world selected {}";
    let trivia = " ".repeat(MAX_WIT_BYTES);
    let selector = format!("{trivia}ex:choice/selected");
    let expected = generate(SOURCE, Some(&selector)).unwrap();
    compare_port(SOURCE, &selector, &expected);
    let selected = wit_bindings_for(SOURCE.as_bytes(), &selector).unwrap();
    assert_eq!(
        selected.as_ref().world().as_slice(),
        expected.world.as_bytes()
    );
    let missing = format!("{trivia}unknown");
    let WitGenError::World(message) = generate(SOURCE, Some(&missing)).unwrap_err() else {
        panic!("expected an unknown world");
    };
    let diagnostic = wit_diagnostic_for(SOURCE.as_bytes(), &missing);
    assert_eq!(diagnostic.as_ref().status(), WIT_WORLD);
    assert_eq!(diagnostic.as_ref().message().as_slice(), message.as_bytes());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_bom_is_consumed_once_at_the_start_of_each_input() {
    let source = format!("\u{feff}{KV_WIT}");
    for selector in [
        "",
        "\u{feff}%plugin-kv",
        "\u{feff}vesper:kv/plugin-kv@0.2.0",
    ] {
        let expected = generate(&source, (!selector.is_empty()).then_some(selector)).unwrap();
        compare_port(&source, selector, &expected);
        assert_exports(&source, selector, KV_GUEST, "");
    }
    for prefix in [" \u{feff}", "\u{feff}\u{feff}"] {
        let input = format!("{prefix}{KV_WIT}");
        let failure = generate(&input, None).unwrap_err();
        assert!(matches!(failure, WitGenError::Parse(_)));
        compare_diagnostic(&input, "", Some(&failure));
        let selector = format!("{prefix}plugin-kv");
        let failure = generate(KV_WIT, Some(&selector)).unwrap_err();
        assert!(matches!(failure, WitGenError::World(_)));
        compare_diagnostic(KV_WIT, &selector, Some(&failure));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_disallowed_codepoints_are_checked_even_inside_comments() {
    const SOURCE: &str = "package ex:test; world main {}";
    let forbidden = ('\0'..='\u{1f}')
        .filter(|c| !matches!(c, '\r' | '\n' | '\t'))
        .chain('\u{7f}'..='\u{9f}')
        .chain('\u{202a}'..='\u{202e}')
        .chain('\u{2066}'..='\u{2069}')
        .chain([
            '\u{149}', '\u{673}', '\u{f77}', '\u{f79}', '\u{17a3}', '\u{17a4}', '\u{17b4}',
            '\u{17b5}',
        ]);
    for ch in forbidden {
        let source = format!("{SOURCE} // {ch}");
        let selector = format!("main /* {ch} */");
        let error = generate(&source, None).unwrap_err();
        assert!(matches!(error, WitGenError::Parse(_)), "{ch:?}");
        compare_diagnostic(&source, "", Some(&error));
        let error = generate(SOURCE, Some(&selector)).unwrap_err();
        assert!(matches!(error, WitGenError::World(_)), "{ch:?}");
        compare_diagnostic(SOURCE, &selector, Some(&error));
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{ch:?}");
            assert_eq!(emit(SOURCE.as_bytes(), &selector), Err(WIT_WORLD), "{ch:?}");
        }
    }
    let allowed = "/* \t\n\r\u{a0}\u{2029}\u{202f}\u{2065}\u{206a}\u{feff} 🦀 */";
    let source = format!("{SOURCE} {allowed}");
    let selector = format!("{allowed} main");
    compare_port(
        &source,
        &selector,
        &generate(&source, Some(&selector)).unwrap(),
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_long_identifiers_and_repeated_names_match_the_generator() {
    use std::fmt::Write;

    for len in [256, 257, 4096] {
        let name = "a".repeat(len);
        let source = format!("package ex:test; world %{name} {{ export %{name}: func(); }}");
        compare_port(&source, &name, &generate(&source, Some(&name)).unwrap());
    }
    let prefix = "package ex:test; world %";
    let suffix = " {}";
    let name = "a".repeat(MAX_WIT_BYTES - prefix.len() - suffix.len());
    let source = format!("{prefix}{name}{suffix}");
    compare_port(&source, "", &generate(&source, None).unwrap());

    // Each resource repeats the qualified interface name in the guest output.
    const NAME_BYTES: usize = 65536;
    const RESOURCES: usize = 129;
    let interface = "a".repeat(NAME_BYTES);
    let mut source = format!("package ex:test; interface {interface} {{");
    for i in 0..RESOURCES {
        write!(source, " resource r{i};").unwrap();
    }
    write!(source, " }} world w {{ import {interface}; }}").unwrap();
    assert!(source.len() < MAX_WIT_BYTES);
    let expected = generate(&source, None).unwrap();
    assert!(expected.vesper.len() > NAME_BYTES * RESOURCES);
    compare_port(&source, "", &expected);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_validates_the_package_before_world_selection() {
    for declaration in [
        "world alt { type id = u32; import id: func(); }",
        "world alt { export get-name: func(); export GETNAME: func(); }",
        "interface api { f: func(x: missing); }",
        "interface api { record r { a: s } type s = option<r>; }",
        "interface api { resource r; type h = own<r>; type b = borrow<h>; }",
        "interface api { resource r; record data { x: borrow<r> } f: func() -> option<data>; }",
        "interface api { resource r { constructor() -> u32; } }",
        "interface api { type bad = map<tuple<u32, u32>, string>; }",
        "interface api { type bad = tuple<>; }",
        "interface api { use missing.{}; }",
        "interface api { @unstable(feature = disabled) resource r { constructor(); } }",
        "interface types { type item = string; }
         interface mid { use types.{item}; }
         interface leaf { use mid.{item}; }
         world alt { export types; export leaf; }",
    ] {
        let source = format!("package ex:app; world main {{}} {declaration}");
        assert!(
            matches!(generate(&source, Some("main")), Err(WitGenError::Parse(_))),
            "{source}"
        );
        assert_eq!(
            wit_bindings(source.as_bytes(), "main").unwrap_err(),
            WIT_PARSE,
            "{source}"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_explicit_imports_precede_resource_methods_after_inclusion() {
    const SOURCE: &str = "package ex:app;
        world storage {
            resource cursor { constructor(); next: func(); clear: static func(); }
            import clone: func(input: cursor) -> option<cursor>;
            export close: func(c: cursor);
        }
        world renamed { include storage with { cursor as position } }";
    for selector in ["storage", "renamed"] {
        compare_port(SOURCE, selector, &generate(SOURCE, Some(selector)).unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_emission_limits_apply_only_to_reachable_interfaces() {
    const SOURCE: &str = "package ex:app;
        interface extended { flags bits { on, off } record data { bytes: list<u8> } }
        interface unused { resource item; type alias = item; type view = borrow<alias>; }
        world inline { import local: interface { use extended.{bits}; } }
        world flags-user { import extended; }
        world main { export extended; export run: func(); }";
    compare_port(SOURCE, "main", &generate(SOURCE, Some("main")).unwrap());
    for selector in ["inline", "flags-user"] {
        assert!(matches!(
            generate(SOURCE, Some(selector)),
            Err(WitGenError::Unsupported { .. })
        ));
        assert_eq!(
            wit_bindings(SOURCE.as_bytes(), selector).unwrap_err(),
            WIT_UNSUPPORTED
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_resources_resolve_through_plain_aliases() {
    let source = "package ex:app;
        interface store {
            resource cursor;
            type position = cursor;
            fetch: func(read: borrow<position>) -> own<position>;
        }
        world main { import store; }";
    compare_port(source, "", &generate(source, None).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn resource_handle_aliases_match_public_resolution_at_its_depth_limit() {
    use std::fmt::Write;

    const PUBLIC_DEPTH: usize = 64;
    for depth in [PUBLIC_DEPTH - 1, PUBLIC_DEPTH, PUBLIC_DEPTH + 1] {
        let mut source = String::from("package ex:handles; interface store { resource cursor;");
        let mut previous = String::from("cursor");
        for i in 0..depth {
            let next = format!("t{i}");
            write!(source, " type {next} = {previous};").unwrap();
            previous = next;
        }
        let mut direct = source.clone();
        write!(
            direct,
            " read: func(x: borrow<{previous}>) -> own<{previous}>; }} world w {{ import store; }}"
        )
        .unwrap();
        compare_port(&direct, "", &generate(&direct, None).unwrap());
        if depth > PUBLIC_DEPTH {
            // Registration visits each imported interface's declarations
            // before its functions, then moves to the next interface.
            for earlier in [false, true] {
                let mut grouped = source.clone();
                if earlier {
                    write!(grouped, " type handle = own<{previous}>;").unwrap();
                }
                write!(
                    grouped,
                    " resource other; read: func(x: borrow<{previous}>); }}"
                )
                .unwrap();
                grouped.push_str(
                    " interface second { resource item; } world w { import store; import second; }",
                );
                compare_port(&grouped, "", &generate(&grouped, None).unwrap());
            }
        }
        write!(source, " }} interface api {{ use store.{{{previous} as position}}; read: func(x: borrow<position>) -> position; }} world w {{ import api; }}").unwrap();
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    let mut uses = String::from("package ex:chain; interface i0 { resource t0; }");
    for i in 1..=PUBLIC_DEPTH {
        let prior = i - 1;
        write!(
            uses,
            " interface i{i} {{ use i{prior}.{{t{prior} as t{i}}}; }}"
        )
        .unwrap();
    }
    write!(uses, " interface api {{ use i{PUBLIC_DEPTH}.{{t{PUBLIC_DEPTH} as position}}; read: func(x: borrow<position>); }}").unwrap();
    let imported = format!("{uses} world w {{ import api; }}");
    compare_port(&imported, "", &generate(&imported, None).unwrap());
    let exported = format!("{uses} world w {{ export api; }}");
    let error = generate(&exported, None).unwrap_err();
    compare_diagnostic(&exported, "", Some(&error));
}

/// The upstream directory also contains multi-file packages. The Nexus
/// entry points take one UTF-8 source, so exercise every standalone file.
#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "set VESPER_WIT_UI to the wit-parser 0.261.0 tests/ui directory"]
fn upstream_wit_single_sources() {
    let root = std::env::var_os("VESPER_WIT_UI").expect("wit-parser tests/ui");
    check_wit_sources(root.into(), Corpus::ParserUi, 222, (44, 163, 38, 21, 0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "set VESPER_WIT_COMPAT_UI to the wit-parser 0.263.0 tests/ui directory"]
fn upstream_wit_compat_sources() {
    // The component dependency's fixtures add external IDs. The Nexus
    // resolver remains the oracle, even for inputs under parse-fail.
    let root = std::env::var_os("VESPER_WIT_COMPAT_UI")
        .expect("set VESPER_WIT_COMPAT_UI to the wit-parser 0.263.0 tests/ui directory");
    check_wit_sources(root.into(), Corpus::ParserUi, 226, (48, 164, 40, 21, 0));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "set VESPER_WIT_COMPONENT_TESTS to the wit-component 0.263.0 tests directory"]
fn upstream_wit_component_sources() {
    let root = std::env::var_os("VESPER_WIT_COMPONENT_TESTS")
        .expect("set VESPER_WIT_COMPONENT_TESTS to the wit-component 0.263.0 tests directory");
    check_wit_sources(root.into(), Corpus::Recursive, 362, (267, 108, 47, 163, 6));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "set VESPER_WIT_WASMTIME_SOURCES to the parent of the extracted Wasmtime crates"]
fn upstream_wit_wasmtime_sources() {
    const VERSION: &str = "51.0.1";
    let root =
        PathBuf::from(std::env::var_os("VESPER_WIT_WASMTIME_SOURCES").expect(
            "set VESPER_WIT_WASMTIME_SOURCES to the parent of the extracted Wasmtime crates",
        ));
    for (name, files, expected) in [
        ("wasmtime-internal-component-macro", 40, (40, 1, 3, 32, 0)),
        ("wasmtime-wasi", 14, (0, 9, 1, 8, 0)),
        ("wasmtime-wasi-io", 2, (0, 1, 0, 2, 0)),
    ] {
        check_wit_sources(
            root.join(format!("{name}-{VERSION}")),
            Corpus::Recursive,
            files,
            expected,
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
enum Corpus {
    ParserUi,
    Recursive,
}

#[cfg(not(target_arch = "wasm32"))]
fn check_wit_sources(
    root: PathBuf,
    corpus: Corpus,
    count: usize,
    expected_counts: (usize, usize, usize, usize, usize),
) {
    use std::fs;
    let mut files = Vec::new();
    let mut dirs = vec![root.clone()];
    if matches!(corpus, Corpus::ParserUi) {
        dirs.push(root.join("parse-fail"));
    }
    while let Some(dir) = dirs.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if matches!(corpus, Corpus::Recursive) && kind.is_dir() {
                dirs.push(path);
            } else if kind.is_file() && path.extension().is_some_and(|ext| ext == "wit") {
                files.push(path);
            }
        }
    }
    files.sort();
    assert_eq!(files.len(), count, "{root:?}");
    let (mut accepted, mut parse, mut world, mut unsupported) = (0, 0, 0, 0);
    let mut collisions = 0;
    for path in files {
        let source = fs::read_to_string(&path).unwrap();
        let mut resolve = wit_parser::Resolve::default();
        let mut cases = vec![String::new()];
        if let Ok(id) = resolve.push_source("input.wit", &source) {
            cases.extend(resolve.packages[id].worlds.keys().cloned());
        }
        for selector in &cases {
            let selected = (!selector.is_empty()).then_some(selector.as_str());
            let generated = generate(&source, selected);
            compare_diagnostic(&source, selector, generated.as_ref().err());
            let status = match generated {
                Ok(expected) => {
                    compare_port(&source, selector, &expected);
                    accepted += 1;
                    continue;
                }
                Err(WitGenError::Parse(_)) => {
                    parse += 1;
                    WIT_PARSE
                }
                Err(WitGenError::World(_)) => {
                    world += 1;
                    WIT_WORLD
                }
                Err(WitGenError::Unsupported { .. }) => {
                    unsupported += 1;
                    WIT_UNSUPPORTED
                }
                Err(WitGenError::NameCollision { .. }) => {
                    collisions += 1;
                    WIT_COLLISION
                }
                Err(error) => panic!("{path:?} {selector:?}: {error}"),
            };
            assert_eq!(
                wit_bindings(source.as_bytes(), selector).unwrap_err(),
                status,
                "{path:?} {selector:?}"
            );
            for emit in [wit_vesper, wit_rust] {
                assert_eq!(
                    emit(source.as_bytes(), selector),
                    Err(status),
                    "{path:?} {selector:?}"
                );
            }
        }
    }
    assert_eq!(
        (accepted, parse, world, unsupported, collisions),
        expected_counts,
        "{root:?}"
    );
    let selections = accepted + parse + world + unsupported + collisions;
    println!("flip-gate differential differences=0 cases={selections}");
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_external_ids_preserve_declared_binding_names() {
    // Nexus uses wit-parser 0.261 semantics for metadata, including on
    // worlds and includes. External IDs do not rename WIT exports.
    const SOURCE: &str = r#"package ex:test@1.0.0;
        @external-id("external:iface") interface api {
            @external-id("\u{1_f980}") record pair { x: u32, y: u32 }
            @external-id("\c3\a9") call: func(arg: pair);
        }
        @external-id("other") world base {
            @external-id("a\"b\\c\n\t\r\'") import api;
            @since(version = 1.0.0) @external-id("/* not a comment */") export run: func();
        }
        world child { @external-id("parent") include base; }"#;
    for selector in ["base", "child"] {
        let expected = generate(SOURCE, Some(selector)).unwrap();
        compare_port(SOURCE, selector, &expected);
        assert_exports(SOURCE, selector, "(component)", "run");
    }
    let failure = generate(SOURCE, None).unwrap_err();
    assert!(matches!(failure, WitGenError::World(_)));
    compare_diagnostic(SOURCE, "", Some(&failure));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_external_ids_validate_strings_and_reject_duplicate_function_metadata() {
    for attribute in [
        r#"@external-id(foo)"#,
        r#"@external-id("x") @external-id("y")"#,
        r#"@external-id("\q")"#,
        r#"@external-id("\fe")"#,
        r#"@external-id("\c3x\a9")"#,
        r#"@external-id("x\c3\a9\fe")"#,
        r#"@external-id("\u{1f980}\e2\82")"#,
        r#"@external-id("\e2\82x")"#,
        r#"@external-id("\e0\9f\80")"#,
        r#"@external-id("\ed\a0\80")"#,
        r#"@external-id("\f0\8f\80\80")"#,
        r#"@external-id("\f4\90\80\80")"#,
        r#"@external-id("\f0\9f\a6x")"#,
        r#"@external-id("\u0041")"#,
        r#"@external-id("\u{41g}")"#,
        r#"@external-id("\0g")"#,
        r#"@external-id("\u{}")"#,
        r#"@external-id("\u{01_}")"#,
        r#"@external-id("\u{d800}")"#,
        r#"@external-id("\u{110000}")"#,
        r#"@external-id("\u{10000000000000000}")"#,
        r#"@external-id("unterminated)"#,
        "@external-id(\"line\nbreak\")",
    ] {
        let source = format!("package a:b; world w {{ {attribute} import f: func(); }}");
        let error = generate(&source, None).unwrap_err();
        assert!(matches!(error, WitGenError::Parse(_)), "{attribute}");
        compare_diagnostic(&source, "", Some(&error));
        assert_eq!(wit_bindings(source.as_bytes(), "").unwrap_err(), WIT_PARSE);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_trailing_tuple_commas_preserve_arity_and_nested_bindings() {
    const SOURCE: &str = "package ex:tuples;
        interface api {
            record pair { field: tuple<u32, string,> }
            run: func(arg: tuple<option<bool>, option<tuple<u32,>>,>)
                -> tuple<result<u32, pair>, tuple<f32, u32,>,>;
        }
        world main {
            import api;
            export single: func() -> tuple<u32,>;
            export many: func(pair: tuple<string, s32,>) -> tuple<option<bool>, result,>;
        }";
    let expected = generate(SOURCE, None).unwrap();
    compare_port(SOURCE, "", &expected);
    compare_port(&SOURCE.replace(",>", ">"), "", &expected);
    for invalid in [
        "tuple<>",
        "tuple<,>",
        "tuple<u32,,>",
        "option<u32,>",
        "result<u32,>",
    ] {
        let source = format!("package a:b; world w {{ export run: func() -> {invalid}; }}");
        let failure = generate(&source, None).unwrap_err();
        assert!(matches!(failure, WitGenError::Parse(_)), "{invalid}");
        compare_diagnostic(&source, "", Some(&failure));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_named_interface_paths_resolve_before_world_selection() {
    let source = "package foo:foo;
        interface store { read: func(); }
        world multi-import { import primary: store; import backup: store; }
        world multi-export { export primary: store; export backup: store; }
        world mixed { import store; import cache: store; }
        world qualified { import local: pkg:dep/store@1.0.0; }
        world valid { import store; }
        package pkg:dep@1.0.0 { interface store { read: func(); } }";
    for world in [
        "",
        "multi-import",
        "multi-export",
        "mixed",
        "qualified",
        "valid",
    ] {
        let result = generate(source, (!world.is_empty()).then_some(world));
        match world {
            "" => assert!(matches!(result, Err(WitGenError::World(_)))),
            "valid" => compare_port(source, world, result.as_ref().unwrap()),
            _ => assert!(
                matches!(result, Err(WitGenError::Unsupported { .. })),
                "{result:?}"
            ),
        }
        compare_diagnostic(source, world, result.as_ref().err());
    }
    for target in ["unknown", "valid", "pkg:dep/missing"] {
        let source = format!(
            "package foo:foo; world invalid {{ import local: {target}; }} world valid {{}}"
        );
        let error = generate(&source, Some("valid")).unwrap_err();
        assert!(matches!(error, WitGenError::Parse(_)));
        compare_diagnostic(&source, "valid", Some(&error));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_wasi_signature_errors_precede_capability_collisions() {
    let source = "package wasi:io@0.2.0;
        interface error { resource error { to-debug-string: func() -> string; } }
        interface poll {
            resource pollable;
            poll: func(input: list<borrow<pollable>>) -> list<u32>;
        }
        world imports { import error; import poll; }
        interface fs { resource file; file-drop: func(); }
        world collision { import error; }
        world both { import fs; import error; }
        world unsupported { import fs; import poll; }
        world destructor { import fs; }";
    for (world, code) in [
        ("imports", WIT_UNSUPPORTED),
        ("collision", WIT_COLLISION),
        ("both", WIT_COLLISION),
        ("unsupported", WIT_UNSUPPORTED),
        ("destructor", WIT_COLLISION),
    ] {
        let failure = generate(source, Some(world)).unwrap_err();
        compare_diagnostic(source, world, Some(&failure));
        assert_eq!(wit_bindings(source.as_bytes(), world).err(), Some(code));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_interface_diagnostics_keep_the_failing_context() {
    for (source, status) in [
        ("package foo:foo; interface maps { resource thing; type index = map<u32, string>; }
          world w { import maps; export maps; }", WIT_UNSUPPORTED),
        ("package foo:foo; interface handles { resource thing; }
          world w { import handles; export handles; }", WIT_UNSUPPORTED),
        ("package foo:foo; interface dep { record rec { x: u32 } }
          world w { export local: interface { use dep.{rec}; } }", WIT_UNSUPPORTED),
        ("package foo:foo; interface dep { resource r; }
          world w { export dep; export local: interface { use dep.{r}; } }", WIT_UNSUPPORTED),
        ("package foo:foo; interface dep { flags bits { set } type mask = bits; read: func() -> mask; }
          world w { export dep; }", WIT_UNSUPPORTED),
        ("package foo:foo; world w { import first: func() -> future<u32>; export later: async func(); }", WIT_UNSUPPORTED),
        ("package foo:foo; world w { import a:b/api@0.1.0; import a:b/api@0.1.1; }
          package a:b@0.1.0 { interface api { resource r; } }
          package a:b@0.1.1 { interface api { resource r; } }", WIT_COLLISION),
        ("package foo:foo; world w { import a:b/api@0.1.0; import a:b/api@0.1.1; }
          package a:b@0.1.0 { interface api {} }
          package a:b@0.1.1 { interface api {} }", WIT_COLLISION),
    ] {
        let failure = generate(source, None).unwrap_err();
        compare_diagnostic(source, "", Some(&failure));
        assert_eq!(wit_bindings(source.as_bytes(), "").unwrap_err(), status);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_explicit_empty_selector_preserves_package_validation_and_diagnostics() {
    let source = "package app:root@1.0.0; world main {}
        package dep:api@2.0.0 { world w {} }
        package dep:api@1.0.0 { world w {} }";
    compare_port(source, "", &generate(source, None).unwrap());
    let explicit = wit_bindings_for(source.as_bytes(), "main").unwrap();
    assert_eq!(explicit.as_ref().world().as_slice(), b"app:root/main@1.0.0");
    for selector in [
        "",
        " /* empty */ ",
        "unknown",
        "dep:api/w",
        "dep:api/w@3.0.0",
        "dep:api/unknown@1.0.0",
        "missing:pkg/name",
        "world",
        "app:",
        "app:root",
        "app:root/",
        "app:root/world",
        "app:root/main@",
        "app:root/main@1",
        "app:root/main@1.a.0",
        "app:root/main@1.2.03",
        "main extra",
        "main /*",
    ] {
        let Err(WitGenError::World(detail)) = generate(source, Some(selector)) else {
            panic!("expected a world selection error for {selector:?}");
        };
        assert_eq!(
            wit_bindings_for(source.as_bytes(), selector).unwrap_err(),
            WIT_WORLD
        );
        let diagnostic = wit_diagnostic_for(source.as_bytes(), selector);
        assert_eq!(diagnostic.as_ref().status(), WIT_WORLD);
        assert_eq!(
            diagnostic.as_ref().message().as_slice(),
            detail.as_bytes(),
            "{selector:?}"
        );
    }
    let invalid = b"package app:root; world broken { import invalid: func(; }";
    assert_eq!(wit_bindings_for(invalid, "").unwrap_err(), WIT_PARSE);
    assert_eq!(wit_diagnostic_for(invalid, "").as_ref().status(), WIT_PARSE);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_package_resolution_diagnostics_precede_selector_errors() {
    for source in [
        "",
        "world missing-header {}",
        "not wit",
        "package a:b; world w {",
        "package a:b; world w;",
        "package a:b; world {}",
        "package a:b; /* unclosed",
        "package a:b; world w { import bad: func(; }",
        "package a:b; world w { import bad: func(x: string) }",
        "package a:b; interface x { f: func() -> u32 }",
        "package a:b; interface x { f: func() foo: func(); }",
        "package a:b; interface x { f: func(a: u32 b: u32); }",
        "package a:b; interface x { f: func(a u32); }",
        "package a:b; interface api { f: func(a: string, a: u32); }",
        "package a:b; interface api { resource r; f: func() -> option<borrow<r>>; }",
        "package a:b; interface api { prop: get(); }",
        "package a:b; interface api { prop: get() -> u32; prop: get() -> u32; }",
        "package a:b; interface api { max-size: func(); maxsize: get() -> u32; }",
        "package a:b; interface api { resource r { r: func(); } }",
        "package a:b; interface api { resource r { x: get() -> u32; x: static set(v: u32); } }",
        "package a:b; interface api { resource r { x: get() -> u32; x: static func(); } }",
        "package a:b; world w { import x: get() -> u32; export x: set(v: u32); }",
        "package a:b; interface api { enum empty {} }",
        "package a:b; @deprecated() interface api {}",
        "package a:b; @since(feature = missing) world w {}",
        "package a:b@1.1.0; @since(version = 1.2.0) world w {}",
        "package a:b; interface api { resource r { async constructor(); } }",
        "package a:b; interface api { prop: async get() -> u32; }",
        "package a:b; interface api {} world api {}",
        "package a:b; use api as x; interface api {} interface x {}",
        "package a:b; world a { include b; } world b { include a; }",
        "package a:b; interface a { use b.{x}; } interface b { use a.{x}; }",
        "package a:b; world a { import x: func(); } world b { include a with { y as z } }",
        "package a:b; package x:y {} package x:y {}",
        "package a:b; package x:y { package x:z {} }",
        "package a:b; interface a { type t = missing; }",
        "package a:b; interface a { type t = u32; }
            interface b { use a.{t}; } interface c { use b.{t}; }
            world w { export a; export c; }",
        "package a:b; interface a { type t = u32; }
            interface b { use a.{t}; }
            world w { export a; export anon: interface { use a.{t}; use b.{t as u}; } }",
        "interface a { type t = list<u32 type next = u8 }",
        "interface a { type t = list<u32,> }",
        "package a:b; interface a { type t = list<option<u8>, u32>; }",
        "package a:b; interface a { type t = u; type u = t; }",
        "package a:b; interface a { f: func(); x: func() -> f; }",
        "package a:b; interface a { f: func(x: missing); }",
        "package a:b; interface a { use b.{f}; } interface b { f: func(); }",
        "package a:b; interface a { @unstable(feature = off) type x = u32; type y = x; }",
        "package app:root; world w { import missing; }",
        "package app:root; world w { import dep:api/missing@1.0.0; }",
        "package app:root; world w { import dep:api/missing; } package dep:api {}",
        "package app:root; world w { include dep:api/missing; } package dep:api {}",
        "package app:root; world w { import dep:api/missing; import unknown; }",
        "package app:root; world w { import another; } world another {}",
        "package app:root; interface api {} world w { include api; }",
        "package app:root; @unstable(feature = disabled) world base {} world w { include base; }",
    ] {
        let Err(WitGenError::Parse(detail)) = generate(source, Some("")) else {
            panic!("expected a package error for {source}");
        };
        let diagnostic = wit_diagnostic_for(source.as_bytes(), "");
        assert_eq!(diagnostic.as_ref().status(), WIT_PARSE);
        assert_eq!(
            diagnostic.as_ref().message().as_slice(),
            detail.as_bytes(),
            "{source}"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_empty_result_setter_is_valid_in_an_unselected_interface() {
    let source = "package a:b; interface api { p: get() -> u32; p: set(value: u32) -> result; }
        world using { import api; } world other {}";
    let error = generate(source, Some("using")).unwrap_err();
    assert!(matches!(error, WitGenError::Unsupported { .. }));
    compare_diagnostic(source, "using", Some(&error));
    compare_port(source, "other", &generate(source, Some("other")).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_validates_explicit_constructor_results_before_selecting_the_world() {
    for result in ["result<t, string>", "result<own<t>, string>", "reply"] {
        let source = format!(
            "package ex:resources; interface api {{
            type reply = result<t, string>;
            resource t {{ constructor(key: string) -> {result}; }}
        }} world other {{}}"
        );
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    for result in [
        "result",
        "result<_, string>",
        "result<borrow<t>, string>",
        "result<other, string>",
        "result<alias, string>",
        "indirect",
        "u32",
    ] {
        let source = format!(
            "package ex:resources; interface api {{
            resource other;
            type alias = t;
            type reply = result<t, string>;
            type indirect = reply;
            resource t {{ constructor() -> {result}; }}
        }} world unused {{}}"
        );
        let Err(WitGenError::Parse(detail)) = generate(&source, None) else {
            panic!("expected a constructor error for {result}");
        };
        let diagnostic = wit_diagnostic(source.as_bytes(), "");
        assert_eq!(diagnostic.as_ref().status(), WIT_PARSE);
        assert_eq!(
            diagnostic.as_ref().message().as_slice(),
            detail.as_bytes(),
            "{result}"
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_explicit_constructor_results_keep_owned_handle_bindings() {
    let fixture = |result: &str| {
        format!(
            "package ex:resources; interface api {{
        type reply = result<t, string>;
        resource t {{ constructor(key: string){result}; }}
    }} world using {{ import api; }}"
        )
    };
    // The public generator checks the result but emits only the owned handle.
    let implicit = generate(&fixture(""), None).unwrap();
    for result in [
        " -> result<t, string>",
        " -> result<own<t>, string>",
        " -> reply",
    ] {
        let source = fixture(result);
        let expected = generate(&source, None).unwrap();
        assert_eq!(expected.vesper, implicit.vesper);
        assert_eq!(expected.rust, implicit.rust);
        compare_port(&source, "", &expected);
    }
    let source = fixture(" -> result<t, list<u8>>");
    let error = generate(&source, None).unwrap_err();
    assert!(matches!(error, WitGenError::Unsupported { .. }));
    compare_diagnostic(&source, "", Some(&error));
}

fn golden(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(name)
}

fn check_golden(name: &str, actual: &str) {
    let path = golden(name);
    if std::env::var_os("VESPER_BLESS").is_some() {
        std::fs::write(&path, actual).unwrap();
        return;
    }
    let expected = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    assert!(
        expected == actual,
        "{name} differs from the generator output; rerun with VESPER_BLESS=1 if intended.\n\
         --- generated ---\n{actual}"
    );
}

#[test]
fn plugin_world_matches_golden() {
    let b = generate(PLUGIN_WIT, Some("plugin")).unwrap();
    assert_eq!(b.world, "vesper:nexus/plugin@0.1.0");
    check_golden("plugin.ves", &b.vesper);
    check_golden("plugin_bindings.rs", &b.rust);
    // The package has one world, so `None` selects the same one.
    assert_eq!(generate(PLUGIN_WIT, None).unwrap(), b);
    #[cfg(not(target_arch = "wasm32"))]
    {
        compare_port(PLUGIN_WIT, "plugin", &b);
        compare_port(PLUGIN_WIT, "", &b);
    }
}

#[test]
fn kv_world_matches_golden() {
    let b = generate(KV_WIT, Some("plugin-kv")).unwrap();
    assert_eq!(b.world, "vesper:kv/plugin-kv@0.2.0");
    check_golden("kv.ves", &b.vesper);
    check_golden("kv_bindings.rs", &b.rust);
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(KV_WIT, "plugin-kv", &b);
}

/// Exports that pass imported resources; the bindings are compiled below.
#[test]
fn handles_world_matches_golden() {
    let b = generate(HANDLES_WIT, None).unwrap();
    check_golden("handles.ves", &b.vesper);
    check_golden("handles_bindings.rs", &b.rust);
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(HANDLES_WIT, "", &b);
    assert!(b.vesper.contains("linear struct Pair"));
    assert!(
        b.vesper
            .contains("fn swap(in self, sink b: Blob) -> Blob eff [Host];")
    );
    assert!(
        b.vesper
            .contains("fn inspect(in self, in b: Blob) -> u32 eff [Host];")
    );
}

#[test]
fn generation_is_deterministic() {
    for _ in 0..3 {
        assert_eq!(
            generate(KV_WIT, None).unwrap(),
            generate(KV_WIT, None).unwrap()
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn both_port_outputs_match_for_selected_worlds_and_nested_signatures() {
    let package = r#"
        package acme /* normalized */ : widgets@1.2.3;
        interface inventory {
            /** Count of units in stock. */
            record count { sku-code: string, units: s16 }
            // Start a new cursor.
            resource cursor {
                constructor();
                /// A nested status and one-element tuple.
                next: func() -> result<option<tuple<count>>, u16>;
            }
            notify: func();
        }
        interface number {
            enum size { tiny, huge }
            type detail = option<tuple<size, u64>>;
        }
        /// Import types only.
        world first {
            import number;
            export ping: func() -> result;
        }
        /// Import a resource and pass it through root exports.
        world second {
            import inventory;
            use inventory.{cursor, count};
            export inspect: func(a: borrow<cursor>) -> tuple<count, option<cursor>>;
            export consume: func(value: own<cursor>);
        }
        world empty {}
        world alias {
            use number.{detail as info};
            export explain: func(i: info) -> info;
        }
    "#;
    for name in [
        "first",
        "second",
        "empty",
        "alias",
        "acme:widgets/first",
        "acme:widgets/second@1.2.3",
    ] {
        let expected = generate(package, Some(name)).unwrap();
        compare_port(package, name, &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_includes_preserve_binding_names_and_order() {
    let source = r#"
        package acme:tools@2.0.1;
        interface trace { note: func(message: string); }
        interface state { resource cursor; }
        world combined {
            include layer with { run as execute, poll as check, }
            import trace;
            export version: func() -> u32;
            include extras;
        }
        world layer {
            include base;
            import poll: func(value: u32) -> bool;
        }
        world base {
            import trace;
            import state;
            use state.{cursor};
            /// Run one cursor step.
            export run: func(input: borrow<cursor>) -> option<u64>;
        }
        world extras { export reset: func(); }
    "#;
    for name in ["base", "layer", "combined", "acme:tools/combined@2.0.1"] {
        let expected = generate(source, Some(name)).unwrap();
        compare_port(source, name, &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_include_rejects_cycles_unknown_targets_and_collisions() {
    const WORLD: &str = "w";
    for body in [
        "world w { include w; }",
        "world w { include other; } world other { include w; }",
        "world w { include unknown; }",
        "world w { include source; } interface source {}",
        "world w { include source with { missing as a } } world source { export f: func(); }",
        "world w { include source; export f: func(); } world source { export f: func(); }",
        "world w { include source with { f as g } export g: func(); } world source { export f: func(); }",
    ] {
        let source = format!("package acme:tools; {body}");
        assert!(generate(&source, Some(WORLD)).is_err(), "{body}");
        assert!(wit_vesper(source.as_bytes(), WORLD).is_err(), "{body}");
        assert!(wit_rust(source.as_bytes(), WORLD).is_err(), "{body}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn world_includes_share_declarations_across_expanded_worlds() {
    use std::fmt::Write;

    const SCOPES: usize = 256;
    const TARGET: &str = "w0";
    // With a fresh export at each level, 91 worlds expand to 4,186
    // entries despite the source having fewer than 200 declarations.
    const EXPANDING: usize = 91;
    let chain = |count: usize, incremental: bool| {
        let mut source = String::from("package acme:tools;\n");
        for i in 0..count {
            write!(source, "world w{i} {{ ").unwrap();
            if i + 1 < count {
                write!(source, "include w{}; ", i + 1).unwrap();
            }
            if incremental || i + 1 == count {
                write!(source, "export step{i}: func(); ").unwrap();
            }
            source.push_str("}\n");
        }
        source
    };
    let full = chain(SCOPES, false);
    compare_port(&full, TARGET, &generate(&full, Some(TARGET)).unwrap());
    let deeper = chain(SCOPES + 1, false);
    compare_port(&deeper, TARGET, &generate(&deeper, Some(TARGET)).unwrap());
    let large = chain(EXPANDING, true);
    for selector in [TARGET, "w45", "w90"] {
        compare_port(&large, selector, &generate(&large, Some(selector)).unwrap());
    }

    // Renames and the new type owner apply only to their own include path.
    const FORK: &str = "package ex:fork;
        world base { type handle = string; export read: func(h: handle); }
        world left { include base with { handle as first, read as fetch } }
        world right { include base with { handle as second, read as load } }
        world child { include left; include right; }";
    for selector in ["base", "left", "right", "child"] {
        compare_port(FORK, selector, &generate(FORK, Some(selector)).unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn independent_scopes_do_not_consume_dependency_depth() {
    use std::fmt::Write;

    const WIDTH: usize = 257;
    let mut source = String::from("package ex:root;");
    for index in 0..WIDTH {
        write!(source, " world w{index} {{}}").unwrap();
    }
    compare_port(&source, "w256", &generate(&source, Some("w256")).unwrap());
    for index in 0..WIDTH {
        write!(source, " package ex:p{index} {{ world main {{}} }}").unwrap();
    }
    let selector = "ex:p256/main";
    compare_port(
        &source,
        selector,
        &generate(&source, Some(selector)).unwrap(),
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn ambiguous_world_diagnostic_keeps_every_qualified_name() {
    use std::fmt::Write;

    const PACKAGE_BYTES: usize = 65_536;
    const WORLDS: usize = 260;
    let mut source = format!("package ex:{};", "a".repeat(PACKAGE_BYTES));
    for i in 0..WORLDS {
        write!(source, " world w{i} {{}}").unwrap();
    }
    let WitGenError::World(expected) = generate(&source, None).unwrap_err() else {
        panic!("expected the public ambiguous-world error");
    };
    let actual = wit_diagnostic(source.as_bytes(), "");
    let view = actual.as_ref();
    assert_eq!(view.status(), WIT_WORLD);
    assert!(expected.len() > PACKAGE_BYTES * WORLDS);
    assert_eq!(view.message().as_slice().len(), expected.len());
    assert!(view.message().as_slice() == expected.as_bytes());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn generated_lengths_follow_expanded_guest_and_host_names() {
    use std::fmt::Write;

    const NAME_BYTES: usize = 45_000;
    const LARGE_TEXT: usize = 16 * 1024 * 1024;
    let name = "a".repeat(NAME_BYTES);
    for (import, members) in [(true, 390), (false, 50)] {
        let mut source = format!("package a:b; interface {name} {{");
        for i in 0..members {
            if import {
                write!(source, " resource r{i};").unwrap();
            } else {
                write!(source, " op{i}: func();").unwrap();
            }
        }
        let direction = if import { "import" } else { "export" };
        write!(source, " }} world w {{ {direction} {name}; }}").unwrap();
        assert!(source.len() < MAX_WIT_BYTES);
        let expected = generate(&source, None).unwrap();
        let large = if import {
            &expected.vesper
        } else {
            &expected.rust
        };
        assert!(large.len() > LARGE_TEXT);
        compare_port(&source, "", &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn source_tables_scale_with_the_bounded_wit_input() {
    use std::fmt::Write;

    const WIDTH: usize = 4097;
    const ELEMENTS: usize = 65537;
    let mut source = String::from("package ex:large; world selected { export ping: func(); }");
    for i in 0..WIDTH {
        write!(source, " world w{i} {{}}").unwrap();
    }
    source.push_str(" interface types {");
    for i in 0..WIDTH {
        write!(source, " type t{i} = u8;").unwrap();
    }
    source.push_str(" record wide {");
    for i in 0..WIDTH {
        write!(source, " field{i}: u8,").unwrap();
    }
    source.push_str(" } type many = tuple<");
    source.push_str(&"u8,".repeat(ELEMENTS));
    source.push_str(">; }");
    assert!(source.len() < MAX_WIT_BYTES);
    let world = "selected";
    compare_port(&source, world, &generate(&source, Some(world)).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn renames_across_worlds_do_not_share_a_declaration_quota() {
    use std::fmt::Write;

    const WIDTH: usize = 64;
    let mut source = String::from("package ex:renames; world base {");
    for i in 0..WIDTH {
        write!(source, " export op{i}: func();").unwrap();
    }
    source.push_str(" }");
    for world in 0..WIDTH {
        write!(source, " world w{world} {{ include base with {{").unwrap();
        for i in 0..WIDTH {
            write!(source, " op{i} as step{world}x{i},").unwrap();
        }
        source.push_str(" } }");
    }
    let world = "w63";
    compare_port(&source, world, &generate(&source, Some(world)).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn repeated_world_includes_share_ranges_but_keep_selected_ownership() {
    use std::fmt::Write;

    const MEMBERS: usize = 512;
    const COPIES: usize = 2048;
    let mut source = String::from("package ex:copies; world base { type arg = u32;");
    for i in 0..MEMBERS {
        write!(source, " export op{i}: func(x: arg);").unwrap();
    }
    source.push_str(" }");
    for i in 0..COPIES {
        write!(source, " world w{i} {{ include base; }}").unwrap();
    }
    let world = "w2047";
    compare_port(&source, world, &generate(&source, Some(world)).unwrap());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn deep_interface_uses_keep_the_import_and_export_order() {
    use std::fmt::Write;

    const LAST: usize = 256;
    let mut source =
        String::from("package ex:chain; interface i0 { record t { x: u32 } root: func(x: t); }");
    for i in 1..=LAST {
        write!(source, " interface i{i} {{ use i{}.{{t}};", i - 1).unwrap();
        if i == LAST {
            source.push_str(" leaf: func(x: t);");
        }
        source.push_str(" }");
    }
    write!(source, " world inbound {{ import i{LAST}; }}").unwrap();
    write!(source, " world outbound {{ export i{LAST}; }}").unwrap();
    for selector in ["inbound", "outbound"] {
        compare_port(
            &source,
            selector,
            &generate(&source, Some(selector)).unwrap(),
        );
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn transparent_aliases_do_not_consume_type_nesting_depth() {
    use std::fmt::Write;

    const LAST: usize = 128;
    for base in ["u32", "string", "option<point>", "point"] {
        let mut source = format!(
            "package ex:chain; interface api {{ record point {{ x: u32 }} type t0 = {base};"
        );
        for i in 1..=LAST {
            write!(source, " type t{i} = t{};", i - 1).unwrap();
        }
        write!(source, " read: func(x: t{LAST}) -> t{LAST}; }}").unwrap();
        source.push_str(" world inbound { import api; } world outbound { export api; }");
        for selector in ["inbound", "outbound"] {
            compare_port(
                &source,
                selector,
                &generate(&source, Some(selector)).unwrap(),
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_reader_enforces_its_source_and_depth_limits() {
    use std::fmt::Write;

    const TYPE_DEPTH: usize = 100;
    let wrapped = |depth| {
        let mut source = String::from("package ex:chain; interface api { type t0 = u32;");
        for i in 1..=depth {
            write!(source, " type t{i} = option<t{}>;", i - 1).unwrap();
        }
        write!(
            source,
            " read: func() -> t{depth}; }} world w {{ import api; }}"
        )
        .unwrap();
        source
    };
    for depth in [TYPE_DEPTH - 1, TYPE_DEPTH, 160] {
        let source = wrapped(depth);
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    let nested = |depth| {
        format!(
            "package a:b; world w {{ export f: func(x: {}u8{}); }}",
            "option<".repeat(depth),
            ">".repeat(depth)
        )
    };
    for depth in [64, TYPE_DEPTH - 1] {
        let source = nested(depth);
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    let too_deep = nested(TYPE_DEPTH);
    let error = generate(&too_deep, None).unwrap_err();
    assert!(matches!(error, WitGenError::Parse(_)));
    compare_diagnostic(&too_deep, "", Some(&error));
    let at_limit = "package a:b; world w {}";
    let source = at_limit.to_owned() + &" ".repeat(MAX_WIT_BYTES - at_limit.len());
    compare_port(&source, "", &generate(&source, None).unwrap());
    for emit in [wit_vesper, wit_rust] {
        assert_eq!(emit(too_deep.as_bytes(), ""), Err(WIT_PARSE));
        assert_eq!(emit(b"package a:b; world w {} // \xff", ""), Err(WIT_PARSE));
        assert_eq!(emit(b"package a:b; world w {} /*", ""), Err(WIT_PARSE));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
#[ignore = "ABBA complete host and guest binding generation, run with --ignored --nocapture"]
fn abba_wit_bindings() {
    use std::hint::black_box;
    use std::time::Instant;

    const ROUNDS: usize = 30;
    const SAMPLES: usize = 16;
    const SOURCES: [&str; 3] = [PLUGIN_WIT, KV_WIT, HANDLES_WIT];
    let reference = || {
        let start = Instant::now();
        for _ in 0..SAMPLES {
            for source in SOURCES {
                black_box(generate_reference(black_box(source), None).unwrap());
            }
        }
        start.elapsed()
    };
    let port = || {
        let start = Instant::now();
        for _ in 0..SAMPLES {
            for source in SOURCES {
                let input = black_box(source.as_bytes());
                black_box(wit_vesper(input, "").unwrap());
                black_box(wit_rust(input, "").unwrap());
            }
        }
        start.elapsed()
    };
    for source in SOURCES {
        compare_port(source, "", &generate(source, None).unwrap());
    }
    let combined = || {
        let start = Instant::now();
        for _ in 0..SAMPLES {
            for source in SOURCES {
                black_box(wit_bindings(black_box(source.as_bytes()), "").unwrap());
            }
        }
        start.elapsed()
    };
    let compare = |name: &str, run: &dyn Fn() -> std::time::Duration| {
        let mut ratios = Vec::with_capacity(ROUNDS);
        let mut pairs = Vec::with_capacity(ROUNDS);
        for _ in 0..ROUNDS {
            let first = reference();
            let vesper = run() + run();
            let rust = first + reference();
            pairs.push(format!("{}:{}", rust.as_nanos(), vesper.as_nanos()));
            ratios.push(vesper.as_secs_f64() / rust.as_secs_f64());
        }
        println!("flip-gate pairs {name} {}", pairs.join(" "));
        ratios.sort_by(f64::total_cmp);
        println!(
            "{name} median={:.3}x range=[{:.3}, {:.3}]",
            ratios[ROUNDS / 2],
            ratios[0],
            ratios[ROUNDS - 1]
        );
    };
    compare("abba_wit_bindings", &port);
    compare("abba_wit_bindings_combined", &combined);
}

/// The generated Vesper is one linear `Host` effect, one linear handle
/// struct and one `Plugin` trait. The goldens above are tracked `.ves` files,
/// so CI's `vesper fmt --check` and checker runs cover that the output parses
/// and is in canonical form without linking a Rust parser (#7776).
#[test]
fn vesper_output_has_the_capability_shape() {
    let b = generate(PLUGIN_WIT, None).unwrap();
    let text = b.vesper.as_str();
    assert_eq!(text.matches("linear effect ").count(), 1);
    assert!(text.contains("linear effect Host {\n"));
    let effect = text.split("linear effect Host {\n").nth(1).unwrap();
    let effect = effect.split("\n}\n").next().unwrap();
    let operations: Vec<&str> = effect
        .lines()
        .filter_map(|line| line.trim().strip_prefix("fn "))
        .filter_map(|rest| rest.split('(').next())
        .collect();
    assert_eq!(
        operations,
        [
            "blob_new",
            "blob_tag",
            "blob_lend",
            "blob_raw",
            "unlend",
            "consume",
            "peek_raw",
            "blob_drop"
        ]
    );
    assert_eq!(text.matches("linear struct ").count(), 1);
    assert!(text.contains("linear struct Blob {"));
    assert_eq!(text.matches("\ntrait ").count(), 1);
    assert!(text.contains("\ntrait Plugin {\n    fn run(in self,"));
}

// ---------------------------------------------------------------------------
// The generated Rust bindings, compiled and run against a real component.
// ---------------------------------------------------------------------------

#[allow(dead_code)]
mod plugin_bindings {
    include!("golden/plugin_bindings.rs");
}

#[allow(dead_code)]
mod kv_bindings {
    include!("golden/kv_bindings.rs");
}

#[allow(dead_code)]
mod handles_bindings {
    include!("golden/handles_bindings.rs");
}

/// The root-level export signatures name the resource type by full path.
#[allow(dead_code)]
fn handles_exports_have_resource_types(e: &handles_bindings::Exports) {
    let _: &wasmtime::component::TypedFunc<
        (Resource<handles_bindings::host::Blob>,),
        (Resource<handles_bindings::host::Blob>,),
    > = &e.swap;
    let _: &wasmtime::component::TypedFunc<
        (handles_bindings::host::Pair,),
        (Option<Resource<handles_bindings::host::Blob>>,),
    > = &e.unpack;
}

use plugin_bindings::host;
use vesper_nexus::table::WitResourceTable;
use wasmtime::component::{Component, Linker, Resource};
use wasmtime::{Engine, Store};

/// A host written only against the generated `Host` trait, backed by the
/// Nexus generational table (raw handle API).
struct TraitHost {
    tenant: TenantId,
    blobs: WitResourceTable<u32>,
    lends: WitResourceTable<WitHandle>,
    drops: u32,
}

#[derive(Debug)]
struct HostRejected(vesper_nexus::WitTableError);
impl std::fmt::Display for HostRejected {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?}", self.0)
    }
}
impl std::error::Error for HostRejected {}

fn reject(e: vesper_nexus::WitTableError) -> wasmtime::Error {
    wasmtime::Error::new(HostRejected(e))
}

impl TraitHost {
    fn handle(&self, rep: u32) -> wasmtime::Result<WitHandle> {
        let generation = self.blobs.slot_state(rep).map_or(0, |s| s.generation);
        let h = WitHandle {
            idx: rep,
            generation,
        };
        self.blobs.lookup(self.tenant, h).map_err(reject)?;
        Ok(h)
    }
}

impl host::Host for TraitHost {
    fn blob_new(&mut self, tag: u32) -> wasmtime::Result<Resource<host::Blob>> {
        let own = self
            .blobs
            .insert_own(self.tenant, tag)
            .map_err(|(_, e)| reject(e))?;
        Ok(Resource::new_own(self.blobs.lower_to_guest(own).idx))
    }
    fn blob_tag(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u32> {
        let h = self.handle(blob.rep())?;
        let lend = self.blobs.begin_borrow(self.tenant, h).map_err(reject)?;
        let tag = *self.blobs.get(&lend).map_err(reject)?;
        self.blobs.end_borrow(lend).map_err(|(_, e)| reject(e))?;
        Ok(tag)
    }
    fn blob_lend(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u64> {
        let h = self.handle(blob.rep())?;
        self.blobs
            .begin_borrow_raw(self.tenant, h)
            .map_err(reject)?;
        let ticket = self
            .lends
            .insert_own(self.tenant, h)
            .map_err(|(_, e)| reject(e))?;
        Ok(self.lends.lower_to_guest(ticket).to_bits())
    }
    fn blob_raw(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<u64> {
        Ok(self.handle(blob.rep())?.to_bits())
    }
    fn unlend(&mut self, ticket: u64) -> wasmtime::Result<bool> {
        let Ok(h) = self
            .lends
            .drop_own_raw(self.tenant, WitHandle::from_bits(ticket))
        else {
            return Ok(false);
        };
        Ok(self.blobs.end_borrow_raw(self.tenant, h).is_ok())
    }
    fn consume(&mut self, b: Resource<host::Blob>) -> wasmtime::Result<u32> {
        let h = self.handle(b.rep())?;
        self.blobs.drop_own_raw(self.tenant, h).map_err(reject)
    }
    fn peek_raw(&mut self, raw: u64) -> wasmtime::Result<i32> {
        Ok(self
            .blobs
            .lookup(self.tenant, WitHandle::from_bits(raw))
            .map_or(-1, |t| *t as i32))
    }
    fn blob_drop(&mut self, blob: Resource<host::Blob>) -> wasmtime::Result<()> {
        self.drops += 1;
        let h = self.handle(blob.rep())?;
        self.blobs
            .drop_own_raw(self.tenant, h)
            .map(drop)
            .map_err(reject)
    }
}

fn run_with_generated_bindings(scenario: u32, arg: u64) -> (Result<i64, String>, TraitHost) {
    let engine = Engine::default();
    let mut linker: Linker<TraitHost> = Linker::new(&engine);
    host::add_to_linker(&mut linker, |s| s as &mut dyn host::Host).unwrap();
    let component = Component::new(&engine, BLOB_PLUGIN).unwrap();
    let mut store = Store::new(
        &engine,
        TraitHost {
            tenant: 1,
            blobs: WitResourceTable::with_capacity(16),
            lends: WitResourceTable::with_capacity(16),
            drops: 0,
        },
    );
    let instance = linker.instantiate(&mut store, &component).unwrap();
    let exports = plugin_bindings::Exports::new(&mut store, &instance).unwrap();
    let r = exports
        .run
        .call(&mut store, (scenario, arg))
        .map(|(v,)| v)
        .map_err(|e| format!("{e:?}"));
    (r, store.into_data())
}

fn run_with_nexus_engine(scenario: u32, arg: u64) -> Result<i64, PluginError> {
    let mut e = NexusEngine::new(NexusConfig::default()).unwrap();
    let c = e.compile(BLOB_PLUGIN.as_bytes()).unwrap();
    let mut inst = e.instantiate_with_fuel(&c, 1, 10_000_000).unwrap();
    let r = e.call_run(&mut inst, scenario, arg);
    e.destroy_instance(inst);
    r
}

#[test]
fn generated_bindings_drive_the_blob_component_like_the_hand_written_host() {
    for (s, arg) in [
        (scenario::HAPPY, 0),
        (scenario::LEND_UNLEND_DROP, 0),
        (scenario::PEEK_RAW, 0),
        (scenario::PEEK_RAW, u64::MAX),
        (scenario::UNLEND, 12345),
        (scenario::SPIN, 300),
    ] {
        let (generated, _) = run_with_generated_bindings(s, arg);
        let hand = run_with_nexus_engine(s, arg);
        assert_eq!(generated.as_ref().ok(), hand.as_ref().ok(), "scenario {s}");
        assert!(generated.is_ok(), "scenario {s}: {generated:?}");
    }
    let (r, host) = run_with_generated_bindings(scenario::HAPPY, 0);
    assert_eq!(r, Ok(7007));
    assert_eq!(host.blobs.live_count(), 0);
    // A guest-held own leaks into the table; its raw integer resolves.
    let (r, host) = run_with_generated_bindings(scenario::LEAK_RAW, 42);
    let raw = r.unwrap() as u64;
    assert_eq!(host.blobs.lookup(1, WitHandle::from_bits(raw)), Ok(&42));
    // resource.drop reaches the generated destructor binding.
    let (r, host) = run_with_generated_bindings(scenario::LEND_UNLEND_DROP, 0);
    assert_eq!((r, host.drops), (Ok(1), 1));
}

#[test]
fn generated_bindings_trap_where_the_hand_written_host_traps() {
    for s in [
        scenario::DROP_WHILE_LENT,
        scenario::DOUBLE_DROP,
        scenario::USE_AFTER_MOVE,
        scenario::BORROW_AFTER_DROP,
    ] {
        let (generated, _) = run_with_generated_bindings(s, 0);
        let hand = run_with_nexus_engine(s, 0);
        assert!(generated.is_err(), "scenario {s}: {generated:?}");
        assert!(hand.is_err(), "scenario {s}: {hand:?}");
    }
    // Dropping while lent is the Nexus table's rejection, surfaced through
    // the generated destructor.
    let (r, host) = run_with_generated_bindings(scenario::DROP_WHILE_LENT, 0);
    assert!(r.unwrap_err().contains("ResourceHasActiveBorrows"));
    assert_eq!(host.blobs.live_count(), 1);
}

#[test]
fn generated_exports_reject_a_component_of_another_world() {
    let engine = Engine::default();
    let mut linker: Linker<TraitHost> = Linker::new(&engine);
    host::add_to_linker(&mut linker, |s| s as &mut dyn host::Host).unwrap();
    let component = Component::new(&engine, BLOB_PLUGIN).unwrap();
    let mut store = Store::new(
        &engine,
        TraitHost {
            tenant: 1,
            blobs: WitResourceTable::with_capacity(4),
            lends: WitResourceTable::with_capacity(4),
            drops: 0,
        },
    );
    let instance = linker.instantiate(&mut store, &component).unwrap();
    let err = kv_bindings::Exports::new(&mut store, &instance)
        .err()
        .expect("the blob plugin does not export the kv world");
    assert!(format!("{err:?}").contains("missing export vesper:kv/tuning"));
    #[cfg(not(target_arch = "wasm32"))]
    {
        let missing = wit_missing_export(KV_WIT.as_bytes(), "", BLOB_PLUGIN.as_bytes()).unwrap();
        let label = std::str::from_utf8(&missing).unwrap();
        assert_eq!(label, "vesper:kv/tuning@0.2.0");
        assert!(format!("{err:?}").contains(&format!("missing export {label}")));
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn assert_exports(source: &str, world: &str, text: &str, missing: &str) {
    let reference = wat::parse_str(text).unwrap();
    let native = vesper_nexus::interpreter::wasm_component_text(text.as_bytes()).unwrap();
    for guest in [text.as_bytes(), &reference, &native] {
        let name = wit_missing_export(source.as_bytes(), world, guest).unwrap();
        assert_eq!(name, missing.as_bytes(), "{world}");
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_export_lookup_prioritizes_interfaces_and_reports_nested_names() {
    const TUNING: &str = "vesper:kv/tuning@0.2.0";
    const WORLD: &str = "vesper:kv/plugin-kv@0.2.0";
    const SET: &str = r#"(export "set-level" (func $f)"#;
    const ALT: &str = r#"(export "alternate" (func $f)"#;
    assert_exports(PLUGIN_WIT, "", BLOB_PLUGIN, "");
    assert_exports(KV_WIT, WORLD, BLOB_PLUGIN, TUNING);
    assert_exports(KV_WIT, WORLD, "(component)", TUNING);
    assert_exports(HANDLES_WIT, "", BLOB_PLUGIN, "inspect");
    for source in [
        KV_GUEST.to_owned(),
        kv_store_component(),
        kv_cursor_component(),
    ] {
        assert_exports(KV_WIT, WORLD, &source, "");
    }
    for (guest, missing) in [
        (
            KV_GUEST.replace(TUNING, "vesper:kv/tuning@0.3.0"),
            TUNING.to_owned(),
        ),
        (KV_GUEST.replace(SET, ALT), format!("{TUNING}#set-level")),
    ] {
        let (mut store, instance) = open_kv_instance(guest.as_bytes());
        let err = kv_bindings::Exports::new(&mut store, &instance)
            .err()
            .unwrap();
        assert!(format!("{err:?}").contains(&format!("missing export {missing}")));
        assert_exports(KV_WIT, WORLD, &guest, &missing);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_export_lookup_follows_world_includes_and_instance_exports() {
    const SOURCE: &str = "package a:b;
        interface api { f: func(); }
        world package-root { export api; }
        world selected { include package-root; export run: func(); }";
    const COMPONENT: &str = r#"(component
        (import "entry" (func $f))
        (instance $i (export "f" (func $f)))
        (export "a:b/api" (instance $i))
        (export "run" (func $f)))"#;
    for (text, expected) in [
        (COMPONENT.to_owned(), ""),
        (
            COMPONENT.replace(
                r#"(export "run" (func $f))"#,
                r#"(export "run" (instance $i))"#,
            ),
            "run",
        ),
        (COMPONENT.replace("\"run\"", "\"other\""), "run"),
        (COMPONENT.replace("\"f\"", "\"g\""), "a:b/api#f"),
        (COMPONENT.replace("\"a:b/api\"", "\"x:y/z\""), "a:b/api"),
    ] {
        let bytes = wat::parse_str(&text).unwrap();
        assert_eq!(
            wit_missing_export(SOURCE.as_bytes(), "selected", &bytes).unwrap(),
            expected.as_bytes()
        );
    }
    assert_eq!(
        wit_missing_export(SOURCE.as_bytes(), "", &[]),
        Err(WIT_WORLD)
    );
    assert_eq!(wit_missing_export(b"invalid wit", "", &[]), Err(WIT_PARSE));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_export_lookup_keeps_signature_checks_in_the_linker() {
    use vesper_nexus::interpreter::wasm_host;
    let guest = BLOB_PLUGIN.replace(r#"(param "scenario" u32)"#, r#"(param "scenario" s32)"#);
    assert_ne!(guest, BLOB_PLUGIN);
    assert_exports(PLUGIN_WIT, "", &guest, "");
    assert!(wasm_host(&wat::parse_str(&guest).unwrap(), 4).is_err());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_export_lookup_rejects_bad_component_envelopes_and_indices() {
    for text in [
        "(module)",
        "(component (export \"run\" (func 0)))",
        "(component (export \"run\" (instance 0)))",
        "(component (import \"f\" (func $f)) (export \"run\" (func $f)) (export \"run\" (func $f)))",
    ] {
        let bytes = wat::parse_str(text).unwrap();
        assert_eq!(
            wit_missing_export(PLUGIN_WIT.as_bytes(), "", &bytes),
            Err(WIT_COMPONENT)
        );
    }
    let bytes = wat::parse_str(BLOB_PLUGIN).unwrap();
    const HEADER_BYTES: usize = 8;
    for end in 0..HEADER_BYTES {
        assert_eq!(
            wit_missing_export(PLUGIN_WIT.as_bytes(), "", &bytes[..end]),
            Err(WIT_COMPONENT)
        );
    }
    assert_eq!(
        wit_missing_export(PLUGIN_WIT.as_bytes(), "", &bytes[..bytes.len() - 1]),
        Err(WIT_COMPONENT)
    );
}

// The kv world's records, enums and variants round-trip through a component
// that uses the generated derives on both sides of the boundary.

/// Implements part of `world plugin-kv`: `tuning#set-level` returns the
/// host's `floor(l)`, and `run(seed)` logs "kv" then returns
/// `ok(seed * 10 + floor(high))`, or `err(fault::denied)` for seed 0.
const KV_GUEST: &str = r#"
(component
  (type $level (enum "low" "high"))
  (type $fault (variant (case "missing" u64) (case "denied") (case "quota" u32)))
  (import "vesper:kv/store@0.2.0" (instance $store
    (export "level" (type $l (eq $level)))
    (export "floor" (func (param "l" $l) (result $l)))
  ))
  (import "log" (func $log (param "msg" string)))
  (core module $mem (memory (export "mem") 1))
  (core instance $mi (instantiate $mem))
  (alias core export $mi "mem" (core memory $memory))
  (core func $floor (canon lower (func $store "floor")))
  (core func $log (canon lower (func $log) (memory $memory)))
  (core module $m
    (import "h" "floor" (func $floor (param i32) (result i32)))
    (import "h" "log" (func $log (param i32 i32)))
    (import "h" "mem" (memory 1))
    (data (i32.const 64) "kv")
    (func (export "set-level") (param $l i32) (result i32)
      (call $floor (local.get $l)))
    (func (export "run") (param $seed i64) (result i32)
      (call $log (i32.const 64) (i32.const 2))
      (if (i64.eqz (local.get $seed)) (then
        ;; result::err at 0, fault::denied at 8
        (i32.store8 (i32.const 0) (i32.const 1))
        (i32.store8 (i32.const 8) (i32.const 1))
        (return (i32.const 0))))
      (i32.store8 (i32.const 0) (i32.const 0))
      (i64.store (i32.const 8)
        (i64.add (i64.mul (local.get $seed) (i64.const 10))
                 (i64.extend_i32_u (call $floor (i32.const 1)))))
      (i32.const 0)))
  (core instance $i (instantiate $m (with "h" (instance
    (export "floor" (func $floor))
    (export "log" (func $log))
    (export "mem" (memory $memory))))))
  (func $set (param "l" $level) (result $level)
    (canon lift (core func $i "set-level")))
  ;; An exported interface's functions must use the instance's own exported
  ;; types, so the instance is built by a nested component, as
  ;; wit-component does.
  (component $tuning_shim
    (type $lv (enum "low" "high"))
    (import "import-type-level" (type $li (eq $lv)))
    (import "import-func-set-level" (func $f (param "l" $li) (result $li)))
    (export $le "level" (type $li))
    (export "set-level" (func $f) (func (param "l" $le) (result $le))))
  (instance $tuning (instantiate $tuning_shim
    (with "import-func-set-level" (func $set))
    (with "import-type-level" (type $level))))
  (export "vesper:kv/tuning@0.2.0" (instance $tuning))
  (export $fault_e "fault" (type $fault))
  (func (export "run") (param "seed" u64) (result (result u64 (error $fault_e)))
    (canon lift (core func $i "run") (memory $memory)))
)
"#;

#[cfg(not(target_arch = "wasm32"))]
fn kv_store_component() -> String {
    let source = KV_GUEST
        .replace(
            r#"(export "floor" (func (param "l" $l) (result $l)))"#,
            r#"(export "floor" (func (param "l" $l) (result $l)))
    (export "fault" (type $err (eq $fault)))
    (type $record (record (field "key" u64) (field "value" u64) (field "level" $l) (field "type" u32)))
    (export "entry" (type $entry (eq $record)))
    (export "get" (func (param "key" u64) (result (result $entry (error $err)))))
    (export "put" (func (param "e" $entry) (result (result (error $err)))))
    (export "span" (func (param "lo" u64) (param "hi" u64) (result (tuple u64 u64))))
    (export "rename" (func (param "old" string) (param "new" string) (result bool)))"#,
        )
        .replace(
            "(core module $m\n",
            r#"(core func $get (canon lower (func $store "get") (memory $memory)))
  (core func $put (canon lower (func $store "put") (memory $memory)))
  (core func $span (canon lower (func $store "span") (memory $memory)))
  (core func $rename (canon lower (func $store "rename") (memory $memory)))
  (core module $m
    (import "h" "get" (func $get (param i64 i32)))
    (import "h" "put" (func $put (param i64 i64 i32 i32 i32)))
    (import "h" "span" (func $span (param i64 i64 i32)))
    (import "h" "rename" (func $rename (param i32 i32 i32 i32) (result i32)))
"#,
        )
        .replace(
            r#"(export "log" (func $log))"#,
            r#"(export "log" (func $log))
    (export "get" (func $get)) (export "put" (func $put))
    (export "span" (func $span)) (export "rename" (func $rename))"#,
        );
    let (prefix, rest) = source
        .split_once("(if (i64.eqz (local.get $seed))")
        .unwrap();
    let (_, suffix) = rest.split_once("(core instance $i").unwrap();
    format!(
        r#"{prefix}(call $get (local.get $seed) (i32.const 0))
      (call $put (local.get $seed) (i64.const 9) (i32.const 1) (i32.const 5) (i32.const 32))
      (call $span (local.get $seed) (i64.const -1) (i32.const 72))
      (if (call $rename (i32.const 64) (i32.const 2) (i32.const 65) (i32.const 1))
        (then unreachable))
      (if (i64.eq (local.get $seed) (i64.const -1))
        (then
          (i32.store8 (i32.const 0) (i32.const 0))
          (i64.store (i32.const 8) (i64.add (i64.load (i32.const 72)) (i64.load (i32.const 80))))
          (return (i32.const 0))))
      ;; Return a put error for key zero or exhausted capacity.
      (if (i32.load8_u (i32.const 32)) (then
        (if (i32.or (i64.eqz (local.get $seed)) (i32.eq (i32.load8_u (i32.const 40)) (i32.const 2)))
          (then (return (i32.const 32))))))
      ;; Return a get error directly. Otherwise verify all fields of the entry.
      (if (i32.load8_u (i32.const 0)) (then (return (i32.const 0))))
      (if (i64.ne (i64.load (i32.const 8)) (local.get $seed)) (then unreachable))
      (if (i32.ne (i32.load8_u (i32.const 24)) (i32.const 1)) (then unreachable))
      (if (i32.ne (i32.load (i32.const 28)) (i32.const 5)) (then unreachable))
      (i64.store (i32.const 8) (i64.load (i32.const 16)))
      (i32.const 0)))
  (core instance $i{suffix}"#
    )
}

#[cfg(not(target_arch = "wasm32"))]
fn kv_cursor_component() -> String {
    let source = kv_store_component()
        .replace(
            r#"(export "entry" (type $entry (eq $record)))"#,
            r#"(export "entry" (type $entry (eq $record)))
    (export "cursor" (type $cursor (sub resource)))
    (export "[constructor]cursor" (func (param "start" u64) (result (own $cursor))))
    (export "[method]cursor.next" (func (param "self" (borrow $cursor)) (result (option $entry))))
    (export "[static]cursor.skip" (func (param "c" (own $cursor)) (param "n" u32) (result (own $cursor))))"#,
        )
        .replace(
            "(core module $m\n",
            r#"(alias export $store "cursor" (type $cursor))
  (core func $new (canon lower (func $store "[constructor]cursor")))
  (core func $next (canon lower (func $store "[method]cursor.next") (memory $memory)))
  (core func $skip (canon lower (func $store "[static]cursor.skip")))
  (core func $drop (canon resource.drop $cursor))
  (core module $m
    (import "h" "new" (func $new (param i64) (result i32)))
    (import "h" "next" (func $next (param i32 i32)))
    (import "h" "skip" (func $skip (param i32 i32) (result i32)))
    (import "h" "drop" (func $drop (param i32)))
"#,
        )
        .replace(
            r#"(export "log" (func $log))"#,
            r#"(export "log" (func $log))
    (export "new" (func $new)) (export "next" (func $next))
    (export "skip" (func $skip)) (export "drop" (func $drop))"#,
        );
    let (prefix, rest) = source.split_once("(call $log").unwrap();
    let (_, suffix) = rest.split_once("(core instance $i").unwrap();
    format!(
        r#"{prefix}(local $c i32)
      (call $put (local.get $seed) (i64.const 9) (i32.const 1) (i32.const 5) (i32.const 32))
      (local.set $c (call $new (i64.const 0)))
      (local.set $c (call $skip (local.get $c) (i32.const 1)))
      (call $next (local.get $c) (i32.const 0))
      (call $drop (local.get $c))
      (if (i32.eqz (i32.load8_u (i32.const 0)))
        (then (i64.store (i32.const 8) (i64.const 0))))
      (i32.store8 (i32.const 0) (i32.const 0))
      (i32.const 0)))
  (core instance $i{suffix}"#
    )
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_ownership_and_iteration_match_wasmtime() {
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const CAPACITY: u32 = 8;
    let fixture = kv_cursor_component();
    for (start, skip) in [(0, 1), (0, 0), (7, 2), (u64::MAX, 0), (0, u32::MAX)] {
        let source = fixture
            .replace("$new (i64.const 0)", &format!("$new (i64.const {start})"))
            .replace(
                "$skip (local.get $c) (i32.const 1)",
                &format!("$skip (local.get $c) (i32.const {skip})"),
            );
        let (mut store, exports) = kv_instance(&source);
        store.data_mut().capacity = CAPACITY;
        let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
        wasm_kv_capacity(&mut guest, CAPACITY.into()).unwrap();
        for key in [9, 3, 5, u64::MAX, 7, 8, 1, 3] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
            let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut []);
            assert_eq!(actual.status, OK);
            assert!(!actual.failed.get());
            assert_eq!(
                actual.value,
                expected.unwrap(),
                "start={start} skip={skip} key={key}"
            );
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert!(store.data().positions.is_empty());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_position_survives_calls_and_interleaved_writes() {
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const CAPACITY: u32 = 8;
    let source = kv_cursor_component()
        .replace("(local $c i32)", "")
        .replace("(func (export \"set-level\")", "(global $c (mut i32) (i32.const 0)) (func (export \"set-level\")")
        .replace("(local.set $c (call $new (i64.const 0)))", "(if (i32.eqz (global.get $c)) (then (global.set $c (call $new (i64.const 0)))))")
        .replace("(local.set $c (call $skip (local.get $c) (i32.const 1)))", "")
        .replace("(call $drop (local.get $c))", "(if (i64.eqz (local.get $seed)) (then (call $drop (global.get $c)) (global.set $c (i32.const 0))))")
        .replace("(local.get $c)", "(global.get $c)");
    let (mut store, exports) = kv_instance(&source);
    store.data_mut().capacity = CAPACITY;
    let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
    wasm_kv_capacity(&mut guest, CAPACITY.into()).unwrap();
    for key in [3, 5, 7, u64::MAX, 1, 0, 8, 0] {
        store.set_fuel(KV_BUDGET).unwrap();
        let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
        let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut []);
        assert_eq!(actual.status, OK);
        assert!(!actual.failed.get());
        assert_eq!(actual.value, expected.unwrap());
        assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
    }
    assert!(store.data().positions.is_empty());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_cursor_use_after_drop_traps_in_both_engines() {
    use vesper_nexus::interpreter::{POISONED, RESOURCE, wasm_call_kv, wasm_open_kv};
    const DROP: &str = "(call $drop (local.get $c))";
    for invalid in [DROP, "(call $next (local.get $c) (i32.const 0))"] {
        let source = kv_cursor_component().replace(DROP, &format!("{DROP} {invalid}"));
        let (mut store, exports) = kv_instance(&source);
        let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
        for expected in [RESOURCE, POISONED] {
            assert!(exports.run.call(&mut store, (1,)).is_err());
            let actual = wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut []);
            assert_eq!(actual.status, expected);
        }
    }
}

#[derive(Default)]
struct KvHost {
    next_cursor: u32,
    positions: std::collections::BTreeMap<u32, Option<u64>>,
    capacity: u32,
    entries: std::collections::BTreeMap<u64, kv_bindings::types::Entry>,
    logged: Vec<String>,
    floors: u32,
}
impl kv_bindings::plugin_kv::Host for KvHost {
    fn log(&mut self, msg: String) -> wasmtime::Result<()> {
        self.logged.push(msg);
        Ok(())
    }
}
impl kv_bindings::store::Host for KvHost {
    fn cursor_new(&mut self, start: u64) -> wasmtime::Result<Resource<kv_bindings::store::Cursor>> {
        self.next_cursor += 1;
        self.positions.insert(self.next_cursor, Some(start));
        Ok(Resource::new_own(self.next_cursor))
    }
    fn cursor_next(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
    ) -> wasmtime::Result<Option<kv_bindings::types::Entry>> {
        let position = self.positions.get_mut(&cursor.rep()).unwrap();
        let entry =
            position.and_then(|key| self.entries.range(key..).next().map(|(_, &entry)| entry));
        *position = entry.and_then(|e| e.key.checked_add(1));
        Ok(entry)
    }
    fn cursor_skip(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
        count: u32,
    ) -> wasmtime::Result<Resource<kv_bindings::store::Cursor>> {
        for _ in 0..count {
            if self
                .cursor_next(Resource::new_borrow(cursor.rep()))?
                .is_none()
            {
                break;
            }
        }
        Ok(cursor)
    }
    fn get(
        &mut self,
        key: u64,
    ) -> wasmtime::Result<Result<kv_bindings::types::Entry, kv_bindings::types::Fault>> {
        Ok(self
            .entries
            .get(&key)
            .copied()
            .ok_or(kv_bindings::types::Fault::Missing(key)))
    }
    fn put(
        &mut self,
        entry: kv_bindings::types::Entry,
    ) -> wasmtime::Result<Result<(), kv_bindings::types::Fault>> {
        use kv_bindings::types::Fault;
        if self.capacity == 0 {
            return Ok(Err(Fault::Denied));
        }
        if self.entries.len() == self.capacity as usize && !self.entries.contains_key(&entry.key) {
            return Ok(Err(Fault::Quota(self.capacity)));
        }
        self.entries.insert(entry.key, entry);
        Ok(Ok(()))
    }
    fn span(&mut self, lo: u64, hi: u64) -> wasmtime::Result<(u64, u64)> {
        Ok((lo, hi))
    }
    fn rename(&mut self, _: String, _: String) -> wasmtime::Result<bool> {
        Ok(false)
    }
    fn floor(
        &mut self,
        l: kv_bindings::types::Level,
    ) -> wasmtime::Result<kv_bindings::types::Level> {
        self.floors += 1;
        // The host floors every level to `low`, except it echoes `low`.
        Ok(match l {
            kv_bindings::types::Level::High => kv_bindings::types::Level::Low,
            kv_bindings::types::Level::Low => kv_bindings::types::Level::Low,
        })
    }
    fn cursor_drop(
        &mut self,
        cursor: Resource<kv_bindings::store::Cursor>,
    ) -> wasmtime::Result<()> {
        assert!(self.positions.remove(&cursor.rep()).is_some());
        Ok(())
    }
}

const KV_BUDGET: u64 = 50_000;

#[cfg(not(target_arch = "wasm32"))]
fn check_fuel<T>(reference: wasmtime::Result<T>, status: u64, budget: u64) -> Option<T> {
    use vesper_nexus::interpreter::{OK, OUT_OF_FUEL};
    use wasmtime::Trap;
    match reference {
        Ok(value) => {
            assert_eq!(status, OK, "budget {budget}");
            Some(value)
        }
        Err(error) => {
            assert_eq!(
                error.downcast_ref::<Trap>(),
                Some(&Trap::OutOfFuel),
                "{error:?}"
            );
            assert_eq!(status, OUT_OF_FUEL, "budget {budget}");
            None
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod handles_runtime {
    use super::*;
    use handles_bindings::host::{self, Blob, Pair};
    use vesper_nexus::interpreter::{OK, wasm_call_handles, wasm_open_handles};

    const BUDGET: u64 = 50_000;
    const GUEST: &str = r#"(component
        (import "vesper:handles/host@0.1.0" (instance $host
            (export "blob" (type $b (sub resource)))
            (export "[constructor]blob" (func (param "tag" u32) (result (own $b))))
            (type $p (record (field "left" (own $b)) (field "right" u32)))
            (export "pair" (type (eq $p)))))
        (alias export $host "blob" (type $blob))
        (alias export $host "pair" (type $pair))
        (core func $new (canon lower (func $host "[constructor]blob")))
        (core func $drop (canon resource.drop $blob))
        (core module $guest
            (import "h" "new" (func $new (param i32) (result i32)))
            (import "h" "drop" (func $drop (param i32)))
            (memory (export "mem") 1)
            (global $held (mut i32) (i32.const 0))
            (func (export "read") (param $b i32) (result i32)
                (call $drop (local.get $b))
                (i32.const 42))
            (func (export "rotate") (param $b i32) (result i32)
                (if (result i32) (global.get $held)
                    (then (global.get $held))
                    (else (call $new (i32.const 99))))
                (global.set $held (local.get $b)))
            (func (export "choose") (param $left i32) (param $right i32) (result i32)
                (if (local.get $right)
                    (then (i32.store8 (i32.const 0) (i32.const 1))
                          (i32.store (i32.const 4) (local.get $left)))
                    (else (i32.store8 (i32.const 0) (i32.const 0))
                          (call $drop (local.get $left))))
                (i32.const 0)))
        (core instance $i (instantiate $guest (with "h" (instance
            (export "new" (func $new)) (export "drop" (func $drop))))))
        (alias core export $i "mem" (core memory $mem))
        (func (export "inspect") (param "b" (borrow $blob)) (result u32)
            (canon lift (core func $i "read")))
        (func (export "swap") (param "b" (own $blob)) (result (own $blob))
            (canon lift (core func $i "rotate")))
        (func (export "unpack") (param "p" $pair) (result (option (own $blob)))
            (canon lift (core func $i "choose") (memory $mem))))"#;

    #[derive(Default)]
    struct Host {
        dropped: Vec<u32>,
    }

    impl host::Host for Host {
        fn blob_new(&mut self, tag: u32) -> wasmtime::Result<Resource<Blob>> {
            Ok(Resource::new_own(tag))
        }
        fn blob_drop(&mut self, blob: Resource<Blob>) -> wasmtime::Result<()> {
            self.dropped.push(blob.rep());
            Ok(())
        }
    }

    fn instantiate(source: &str) -> (Store<Host>, handles_bindings::Exports) {
        instantiate_bytes(source.as_bytes())
    }

    fn instantiate_bytes(source: &[u8]) -> (Store<Host>, handles_bindings::Exports) {
        let engine = Engine::new(wasmtime::Config::new().consume_fuel(true)).unwrap();
        let mut linker: Linker<Host> = Linker::new(&engine);
        host::add_to_linker(&mut linker, |h| h as &mut dyn host::Host).unwrap();
        let component = Component::new(&engine, source).unwrap();
        let mut store = Store::new(&engine, Host::default());
        store.set_fuel(BUDGET).unwrap();
        let instance = linker.instantiate(&mut store, &component).unwrap();
        let exports = handles_bindings::Exports::new(&mut store, &instance).unwrap();
        (store, exports)
    }

    #[test]
    fn component_text_hands_off_the_same_handles() {
        use vesper_nexus::interpreter::wasm_component_text;
        assert_exports(HANDLES_WIT, "", GUEST, "");
        let encoded = wasm_component_text(GUEST.as_bytes()).unwrap();
        let (mut store, exports) = instantiate_bytes(&encoded);
        for (value, previous) in [(1, 99), (42, 1)] {
            let (owned,) = exports
                .swap
                .call(&mut store, (Resource::new_own(value),))
                .unwrap();
            assert_eq!(owned.rep(), previous);
        }
        let reference = wat::parse_str(GUEST).unwrap();
        let mut expected = wasm_open_handles(&reference, 4).unwrap();
        let mut guest = wasm_open_handles(GUEST.as_bytes(), 4).unwrap();
        for (op, blob, right) in [
            ("inspect", 7, 0),
            ("swap", 1, 0),
            ("swap", 42, 0),
            ("unpack", 9, 0),
            ("unpack", 10, 1),
        ] {
            let mut first = [0; 4];
            let mut second = [0; 4];
            let binary = wasm_call_handles(&mut expected, op, blob, right, BUDGET, &mut first);
            let actual = wasm_call_handles(&mut guest, op, blob, right, BUDGET, &mut second);
            assert_eq!(actual.status, OK);
            assert_eq!((actual, second), (binary, first));
        }
    }

    #[test]
    fn handles_fuel_matches_across_borrow_and_drop() {
        const MAX_BUDGET: u64 = 12;
        let bytes = wat::parse_str(GUEST).unwrap();
        for name in ["inspect", "unpack"] {
            for budget in 0..=MAX_BUDGET {
                let (mut store, exports) = instantiate_bytes(&bytes);
                store.set_fuel(budget).unwrap();
                let mut guest = wasm_open_handles(&bytes, 4).unwrap();
                let mut dropped = [0; 4];
                let actual = wasm_call_handles(&mut guest, name, 7, 0, budget, &mut dropped);
                let expected = if name == "inspect" {
                    exports
                        .inspect
                        .call(&mut store, (Resource::new_borrow(7),))
                        .map(|(value,)| Some(value))
                } else {
                    let pair = Pair {
                        left: Resource::new_own(7),
                        right: 0,
                    };
                    exports
                        .unpack
                        .call(&mut store, (pair,))
                        .map(|(blob,)| blob.map(|b| b.rep()))
                };
                if let Some(value) = check_fuel(expected, actual.status, budget) {
                    assert_eq!(actual.present.get().then_some(actual.value.get()), value);
                }
                assert_eq!(actual.consumed, budget - store.get_fuel().unwrap());
                assert_eq!(&dropped[..actual.dropped as usize], &store.data().dropped);
            }
        }
    }

    #[test]
    fn resource_parameters_and_optional_results() {
        let (mut store, exports) = instantiate(GUEST);
        let bytes = wat::parse_str(GUEST).unwrap();
        let mut guest = wasm_open_handles(&bytes, 4).unwrap();
        let mut drops = [0; 4];
        store.set_fuel(BUDGET).unwrap();
        let (value,) = exports
            .inspect
            .call(&mut store, (Resource::new_borrow(7),))
            .unwrap();
        let result = wasm_call_handles(&mut guest, "inspect", 7, 0, BUDGET, &mut drops);
        assert_eq!(value, 42);
        assert_eq!(result.status, OK);
        assert_eq!(result.value.get(), value);
        assert_eq!((result.dropped, result.live), (0, 0));
        assert_eq!(result.consumed, BUDGET - store.get_fuel().unwrap());
        assert!(store.data().dropped.is_empty());
        for (input, expected) in [(0, 99), (5, 0), (u32::MAX, 5)] {
            store.set_fuel(BUDGET).unwrap();
            let (result,) = exports
                .swap
                .call(&mut store, (Resource::new_own(input),))
                .unwrap();
            assert_eq!(result.rep(), expected);
            let actual = wasm_call_handles(&mut guest, "swap", input, 0, BUDGET, &mut drops);
            assert_eq!(actual.status, OK);
            assert_eq!(actual.value.get(), result.rep());
            assert!(actual.present.get());
            assert_eq!((actual.live, actual.dropped), (1, 0));
            assert_eq!(actual.consumed, BUDGET - store.get_fuel().unwrap());
        }
        for right in [1, 0, 7] {
            store.set_fuel(BUDGET).unwrap();
            let first = store.data().dropped.len();
            let pair = Pair {
                left: Resource::new_own(19),
                right,
            };
            let (result,) = exports.unpack.call(&mut store, (pair,)).unwrap();
            let actual = wasm_call_handles(&mut guest, "unpack", 19, right, BUDGET, &mut drops);
            assert_eq!(actual.status, OK);
            assert_eq!(
                actual.present.get().then_some(actual.value.get()),
                result.map(|r| r.rep())
            );
            assert_eq!(actual.live, 1);
            assert_eq!(actual.consumed, BUDGET - store.get_fuel().unwrap());
            assert_eq!(
                &drops[..actual.dropped as usize],
                &store.data().dropped[first..]
            );
        }
        assert_eq!(store.data().dropped, [19]);
    }

    #[test]
    fn borrow_scope_and_lift_failures_poison_the_guest() {
        use vesper_nexus::interpreter::{BOUNDS, INVALID, POISONED, RESOURCE};
        const RELEASE: &str = "(call $drop (local.get $b))";
        const TAG: &str = "(i32.store8 (i32.const 0) (i32.const 1))";
        const PAYLOAD: &str = "(i32.store (i32.const 4) (local.get $left))";
        const RETURN: &str = "(i32.const 0)))\n        (core instance $i";
        for (name, before, after, status) in [
            ("inspect", RELEASE, "nop", RESOURCE),
            (
                "inspect",
                RELEASE,
                "(call $drop (local.get $b)) (call $drop (local.get $b))",
                RESOURCE,
            ),
            (
                "unpack",
                TAG,
                "(i32.store8 (i32.const 0) (i32.const 2))",
                INVALID,
            ),
            (
                "unpack",
                PAYLOAD,
                "(i32.store (i32.const 4) (i32.const 0))",
                RESOURCE,
            ),
            (
                "unpack",
                RETURN,
                "(i32.const 1)))\n        (core instance $i",
                BOUNDS,
            ),
            (
                "unpack",
                RETURN,
                "(i32.const 65532)))\n        (core instance $i",
                BOUNDS,
            ),
        ] {
            let source = GUEST.replace(before, after);
            assert_ne!(source, GUEST);
            let (mut store, exports) = instantiate(&source);
            let mut guest = wasm_open_handles(&wat::parse_str(&source).unwrap(), 4).unwrap();
            for expected in [status, POISONED] {
                let trap = if name == "inspect" {
                    exports
                        .inspect
                        .call(&mut store, (Resource::new_borrow(7),))
                        .is_err()
                } else {
                    let pair = Pair {
                        left: Resource::new_own(7),
                        right: 1,
                    };
                    exports.unpack.call(&mut store, (pair,)).is_err()
                };
                assert!(trap, "{before}");
                let actual = wasm_call_handles(&mut guest, name, 7, 1, BUDGET, &mut [0; 2]);
                assert_eq!(actual.status, expected, "{before}");
                assert_eq!(actual.dropped, 0);
                assert!(!actual.present.get());
            }
        }
    }

    #[test]
    fn capacity_failure_before_transfer_preserves_a_retained_resource() {
        use vesper_nexus::interpreter::{LINK_ERROR, RESOURCE};
        let bytes = wat::parse_str(GUEST).unwrap();
        assert!(wasm_open_handles(&bytes, 0).is_err());
        assert!(wasm_open_handles(&bytes, u64::MAX).is_err());
        let mut guest = wasm_open_handles(&bytes, 2).unwrap();
        let mut drops = [0; 2];
        let first = wasm_call_handles(&mut guest, "swap", 7, 0, BUDGET, &mut drops);
        assert_eq!((first.status, first.value.get(), first.live), (OK, 99, 1));
        let invalid = wasm_call_handles(&mut guest, "missing", 8, 0, BUDGET, &mut drops);
        assert_eq!(
            (invalid.status, invalid.consumed, invalid.live),
            (LINK_ERROR, 0, 1)
        );
        let second = wasm_call_handles(&mut guest, "swap", 9, 0, BUDGET, &mut drops);
        assert_eq!((second.status, second.value.get(), second.live), (OK, 7, 1));

        // A successful none may retain its input instead of dropping it.
        let retain = GUEST.replace("(call $drop (local.get $left))", "nop");
        let mut full = wasm_open_handles(&wat::parse_str(retain).unwrap(), 1).unwrap();
        let kept = wasm_call_handles(&mut full, "unpack", 4, 0, BUDGET, &mut drops);
        assert_eq!((kept.status, kept.live, kept.dropped), (OK, 1, 0));
        for _ in 0..2 {
            let refused = wasm_call_handles(&mut full, "inspect", 5, 0, BUDGET, &mut drops);
            assert_eq!(
                (refused.status, refused.live, refused.consumed),
                (RESOURCE, 1, 0)
            );
        }
    }

    #[test]
    fn option_bounds_follow_guest_memory_and_drops_require_space() {
        use vesper_nexus::interpreter::{BOUNDS, POISONED};

        let source = GUEST
            .replace(
                r#"(memory (export "mem") 1)"#,
                r#"(memory (export "mem") 0)"#,
            )
            .replace("(i32.store8 (i32.const 0) (i32.const 0))", "nop");
        let (mut store, exports) = instantiate(&source);
        let pair = Pair {
            left: Resource::new_own(7),
            right: 0,
        };
        assert!(exports.unpack.call(&mut store, (pair,)).is_err());
        let mut guest = wasm_open_handles(&wat::parse_str(source).unwrap(), 4).unwrap();
        let mut drops = [0; 1];
        let failed = wasm_call_handles(&mut guest, "unpack", 7, 0, BUDGET, &mut drops);
        assert_eq!(failed.status, BOUNDS);
        assert_eq!(drops.as_slice(), store.data().dropped);

        let mut guest = wasm_open_handles(&wat::parse_str(GUEST).unwrap(), 4).unwrap();
        for status in [BOUNDS, POISONED] {
            let actual = wasm_call_handles(&mut guest, "unpack", 9, 0, BUDGET, &mut []);
            assert_eq!((actual.status, actual.dropped, actual.live), (status, 0, 1));
        }
    }

    #[test]
    fn malformed_handle_links_are_rejected() {
        for (before, after) in [
            ("(canon resource.drop $blob)", "(canon resource.drop $pair)"),
            (r#"(core func $i "choose")"#, r#"(core func $i "read")"#),
            (r#"(core func $i "read")"#, r#"(core func $i "missing")"#),
            (
                r#"(alias core export $i "mem""#,
                r#"(alias core export $i "bad""#,
            ),
            (
                r#"(result (option (own $blob)))"#,
                r#"(result (option (borrow $blob)))"#,
            ),
            (r#"(memory $mem))))"#, ")))"),
        ] {
            let source = GUEST.replace(before, after);
            assert_ne!(source, GUEST);
            let bytes = wat::parse_str(&source).unwrap();
            assert!(
                Component::new(&Engine::default(), &bytes).is_err(),
                "{before}"
            );
            assert!(wasm_open_handles(&bytes, 4).is_err(), "{before}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod canonical_cleanup {
    use super::*;
    use vesper_nexus::interpreter::{
        INVALID, OK, OUT_OF_FUEL, POISONED, UNREACHABLE, wasm_call_kv, wasm_open_kv,
    };

    const CORE_RUN: &str = r#"(func (export "run") (param $seed"#;
    const CALLBACK: &str = r#"(post-return (core func $i "release"))"#;
    const ON_RELEASE: &str = r#"
        (i64.store (i32.const 8) (i64.const 0))
        (i32.store8 (i32.const 64) (i32.const 114))"#;

    fn source() -> String {
        KV_GUEST
            .replace(
                CORE_RUN,
                &format!(
                    r#"(func (export "release") (param $ptr i32)
                        (if (local.get $ptr) (then unreachable))
                        {ON_RELEASE})
                    (func (export "ack") (param $level i32)
                        (if (local.get $level) (then unreachable))
                        (i32.store8 (i32.const 64) (i32.const 116)))
                    (func (export "step") (param $seed"#,
                ),
            )
            .replace(
                r#"(func (export "set-level") (param $l"#,
                r#"(func (export "tune") (param $l"#,
            )
            .replace(
                r#"(core func $i "set-level")"#,
                r#"(core func $i "tune") (post-return (core func $i "ack"))"#,
            )
            .replace(
                r#"(core func $i "run") (memory $memory)"#,
                &format!(r#"(core func $i "step") (memory $memory) {CALLBACK}"#),
            )
    }

    #[test]
    fn kv_fuel_matches_at_entry_and_post_return() {
        const MAX_BUDGET: u64 = 32;
        for source in [KV_GUEST.to_owned(), source()] {
            let bytes = wat::parse_str(&source).unwrap();
            for budget in 0..=MAX_BUDGET {
                let (mut store, exports) = kv_instance_bytes(&bytes);
                store.set_fuel(budget).unwrap();
                let mut guest = wasm_open_kv(&bytes).unwrap();
                let mut log = [0; 2];
                let expected = exports.run.call(&mut store, (4,));
                let actual = wasm_call_kv(&mut guest, "run", &[4], budget, 0, 0, &mut log);
                if let Some((result,)) = check_fuel(expected, actual.status, budget) {
                    assert_eq!(result, Ok(actual.value));
                    assert!(!actual.failed.get());
                } else {
                    assert_eq!(
                        wasm_call_kv(&mut guest, "run", &[4], KV_BUDGET, 0, 0, &mut []).status,
                        POISONED
                    );
                }
                assert_eq!(actual.consumed, budget - store.get_fuel().unwrap());
                assert_eq!(actual.floors, u64::from(store.data().floors));
                assert_eq!(
                    &log[..actual.written as usize],
                    store.data().logged.concat().as_bytes()
                );
            }
        }
    }

    #[test]
    fn runs_once_after_lifting_each_result() {
        use kv_bindings::types::{Fault, Level};
        let source = source();
        let (mut store, exports) = kv_instance(&source);
        let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
        for (name, input, expected_log) in [
            ("run", 4, "kv"),
            ("run", 0, "rv"),
            ("set-level", 1, ""),
            ("run", 5, "tv"),
        ] {
            store.set_fuel(KV_BUDGET).unwrap();
            let mut messages = [0; 2];
            let actual = wasm_call_kv(&mut guest, name, &[input], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(actual.status, OK, "{actual:?}");
            if name == "run" {
                let (reference,) = exports.run.call(&mut store, (input,)).unwrap();
                let value = if actual.failed.get() {
                    Err(Fault::Denied)
                } else {
                    Ok(actual.value)
                };
                assert_eq!(value, reference);
                assert_eq!(store.data().logged.last().unwrap(), expected_log);
            } else {
                let (reference,) = exports
                    .tuning_set_level
                    .call(&mut store, (Level::High,))
                    .unwrap();
                assert_eq!(reference, Level::Low);
                assert_eq!(actual.value, 0);
            }
            assert_eq!(
                &messages[..actual.written as usize],
                expected_log.as_bytes()
            );
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
        }
    }

    #[test]
    fn callback_traps_poison_the_instance() {
        for (body, status) in [
            ("unreachable", UNREACHABLE),
            ("(call $log (i32.const 64) (i32.const 2))", INVALID),
            ("(loop (br 0))", OUT_OF_FUEL),
        ] {
            let source = source().replace(ON_RELEASE, body);
            let (mut store, exports) = kv_instance(&source);
            let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
            for expected in [status, POISONED] {
                store.set_fuel(KV_BUDGET).unwrap();
                assert!(exports.run.call(&mut store, (4,)).is_err());
                let actual = wasm_call_kv(&mut guest, "run", &[4], KV_BUDGET, 0, 0, &mut [0; 4]);
                assert_eq!(actual.status, expected, "{body}");
                if expected == OUT_OF_FUEL {
                    assert_eq!(actual.consumed, KV_BUDGET);
                }
            }
            assert_eq!(store.data().logged, ["kv"]);
        }
    }

    #[test]
    fn invalid_cleanup_targets_fail_at_registration() {
        for replacement in [
            format!("{CALLBACK} {CALLBACK}"),
            r#"(post-return (core func $i "missing"))"#.to_string(),
            r#"(post-return (core func $i "step"))"#.to_string(),
            r#"(post-return (core func $i "tune"))"#.to_string(),
        ] {
            let bytes = wat::parse_str(source().replace(CALLBACK, &replacement)).unwrap();
            assert!(Component::new(&Engine::default(), &bytes).is_err());
            assert!(wasm_open_kv(&bytes).is_err());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
mod canonical_strings {
    use super::*;
    use vesper_nexus::interpreter::{
        BOUNDS, INVALID, OK, POISONED, wasm_call_kv, wasm_kv, wasm_open_kv,
    };

    const UTF8: &str = "string-encoding=utf8";
    const UTF16: &str = "string-encoding=utf16";
    const COMPACT: &str = "string-encoding=latin1+utf16";
    const WIDE: u32 = 1 << 31;
    const LOG_CALL: &str = "(call $log (i32.const 64) (i32.const 2))";
    const LOWER: &str = "(canon lower (func $log) (memory $memory))";

    fn logging(encoding: &str, data: &str, ptr: u32, len: u32) -> String {
        KV_GUEST
            .replace(
                LOWER,
                &format!("(canon lower (func $log) {encoding} (memory $memory))"),
            )
            .replace(r#""kv""#, &format!(r#""{data}""#))
            .replace(
                LOG_CALL,
                &format!("(call $log (i32.const {ptr}) (i32.const {len}))"),
            )
    }

    fn compare(source: &str, expected: &[&str]) {
        let (mut store, exports) = kv_instance(source);
        store.set_fuel(KV_BUDGET).unwrap();
        let (reference,) = exports.run.call(&mut store, (4,)).unwrap();
        assert_eq!(store.data().logged, expected);
        let bytes = wat::parse_str(source).unwrap();
        let text = expected.concat();
        let mut log = vec![0; text.len()];
        let actual = wasm_kv(&bytes, "run", &[4], KV_BUDGET, 0, 0, &mut log);
        assert_eq!(actual.status, OK, "{source}");
        assert_eq!(Ok(actual.value), reference);
        assert_eq!(actual.logs, expected.len() as u64);
        assert_eq!(actual.written, text.len() as u64);
        assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
        assert_eq!(log, text.as_bytes());
        let mut from_text = vec![0; text.len()];
        let lowered = wasm_kv(
            source.as_bytes(),
            "run",
            &[4],
            KV_BUDGET,
            0,
            0,
            &mut from_text,
        );
        assert_eq!(lowered, actual);
        assert_eq!(from_text, log);
        if !log.is_empty() {
            log.pop();
            assert_eq!(
                wasm_kv(&bytes, "run", &[4], KV_BUDGET, 0, 0, &mut log).status,
                BOUNDS
            );
        }
    }

    #[test]
    fn transcodes_scalar_boundaries_and_compact_lengths() {
        const DATA: &str =
            r"\00\00\7f\00\80\00\ff\07\00\08\ff\d7\00\e0\ff\ff\00\d8\00\dc\ff\db\ff\df";
        const TEXT: &str =
            "\0\u{7f}\u{80}\u{7ff}\u{800}\u{d7ff}\u{e000}\u{ffff}\u{10000}\u{10ffff}";
        for (encoding, bytes, count, expected) in [
            (UTF8, "λ", 2, "λ"),
            (UTF16, DATA, 12, TEXT),
            (COMPACT, DATA, WIDE | 12, TEXT),
            (COMPACT, r"\00\7f\80\ff", 4, "\0\u{7f}\u{80}ÿ"),
            (COMPACT, "", WIDE, ""),
            (UTF16, "", 0, ""),
        ] {
            compare(&logging(encoding, bytes, 64, count), &[expected]);
        }
    }

    #[test]
    fn each_lowering_keeps_its_encoding() {
        let source = KV_GUEST
            .replace(
                &format!("(core func $log {LOWER})"),
                &format!("(core func $log {LOWER}) (core func $wide (canon lower (func $log) (memory $memory) {UTF16}))"),
            )
            .replace(r#"(import "h" "log""#, r#"(import "h" "wide" (func $wide (param i32 i32))) (import "h" "log""#)
            .replace(r#"(export "log" (func $log))"#, r#"(export "log" (func $log)) (export "wide" (func $wide))"#)
            .replace(LOG_CALL, &format!("{LOG_CALL} (call $wide (i32.const 64) (i32.const 1)) {LOG_CALL}"));
        compare(&source, &["kv", "\u{766b}", "kv"]);
    }

    #[test]
    fn traps_before_publishing_invalid_text() {
        for (encoding, bytes, ptr, count, status) in [
            (UTF16, r"\00\d8", 64, 1, INVALID),
            (UTF16, r"\00\dc", 64, 1, INVALID),
            (COMPACT, r"\00\d8\00\d8", 64, WIDE | 2, INVALID),
            (UTF16, r"\00\d8\00\00", 64, 2, INVALID),
            (COMPACT, "xy", 65, 1, BOUNDS),
            (UTF16, "xy", 65, 0, BOUNDS),
            (COMPACT, "", 65534, WIDE | 2, BOUNDS),
            (UTF16, "", 64, u32::MAX, BOUNDS),
        ] {
            let source = logging(encoding, bytes, ptr, count);
            let (mut store, exports) = kv_instance(&source);
            assert!(exports.run.call(&mut store, (1,)).is_err());
            assert!(store.data().logged.is_empty());
            let mut guest = wasm_open_kv(&wat::parse_str(&source).unwrap()).unwrap();
            let mut log = [0; 16];
            for expected in [status, POISONED] {
                let actual = wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut log);
                assert_eq!(
                    (actual.status, actual.logs, actual.written),
                    (expected, 0, 0)
                );
            }
        }
    }

    #[test]
    fn rename_checks_both_compact_strings_independently() {
        for (first, second, status) in [
            (2, WIDE | 1, OK),
            (WIDE | 1, 2, OK),
            (WIDE | 1, WIDE | 1, INVALID),
            (WIDE | 2, 2, INVALID),
        ] {
            // The data holds a Latin-1 pair, a UTF-16 high surrogate,
            // and a UTF-16 scalar. Vary the second pointer accordingly.
            let second_ptr = if status == OK { 68 } else { 66 };
            let source = kv_store_component()
                .replace(r#"(func $store "rename")"#, &format!(r#"(func $store "rename") {COMPACT}"#))
                .replace(r#""kv""#, r#""kv\00\d8\bb\03""#)
                .replace(
                    "(call $rename (i32.const 64) (i32.const 2) (i32.const 65) (i32.const 1))",
                    &format!("(call $rename (i32.const 64) (i32.const {first}) (i32.const {second_ptr}) (i32.const {second}))"),
                );
            let (mut store, exports) = kv_instance(&source);
            store.set_fuel(KV_BUDGET).unwrap();
            let expected = exports.run.call(&mut store, (u64::MAX,));
            let bytes = wat::parse_str(&source).unwrap();
            let actual = wasm_kv(&bytes, "run", &[u64::MAX], KV_BUDGET, 0, 0, &mut [0; 2]);
            assert_eq!(actual.status, status);
            if status == OK {
                assert_eq!(expected.unwrap().0, Ok(actual.value));
                assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            } else {
                assert!(expected.is_err());
            }
        }
    }

    #[test]
    fn rejects_malformed_hex_data_and_unresolved_type_aliases() {
        for data in [r"\a", r"\0g", r"\zz"] {
            let source = logging(UTF8, data, 64, 1);
            assert!(wat::parse_str(&source).is_err());
            assert!(wasm_open_kv(source.as_bytes()).is_err());
        }
        for (before, after) in [
            ("(eq $level)", "(eq $missing)"),
            ("(result $l)", "(result $foreign)"),
            ("(type $level)", "(type $undeclared)"),
            ("(func $set)", "(func $missing)"),
            ("(error $fault_e)", "(error $missing)"),
            ("(instantiate $tuning_shim", "(instantiate $unknown"),
            ("(memory $memory)", "(memory $undefined)"),
        ] {
            let source = KV_GUEST.replacen(before, after, 1);
            assert_ne!(source, KV_GUEST);
            assert!(wasm_open_kv(source.as_bytes()).is_err(), "{source}");
        }
    }

    #[test]
    fn rejects_duplicate_options() {
        for options in [format!("{UTF8} {UTF16}"), "(memory $memory)".to_string()] {
            let bytes = wat::parse_str(logging(&options, "", 64, 0)).unwrap();
            assert!(Component::new(&Engine::default(), &bytes).is_err());
            assert!(wasm_open_kv(&bytes).is_err());
        }
    }
}

fn kv_instance(source: &str) -> (Store<KvHost>, kv_bindings::Exports) {
    kv_instance_bytes(source.as_bytes())
}

fn open_kv_instance(source: &[u8]) -> (Store<KvHost>, wasmtime::component::Instance) {
    let (store, instance) = instantiate_kv_at(source, KV_BUDGET);
    (store, instance.unwrap())
}

fn instantiate_kv_at(
    source: &[u8],
    budget: u64,
) -> (
    Store<KvHost>,
    wasmtime::Result<wasmtime::component::Instance>,
) {
    let engine = Engine::new(wasmtime::Config::new().consume_fuel(true)).unwrap();
    let mut linker: Linker<KvHost> = Linker::new(&engine);
    kv_bindings::store::add_to_linker(&mut linker, |s| s as &mut dyn kv_bindings::store::Host)
        .unwrap();
    kv_bindings::plugin_kv::add_to_linker(&mut linker, |s| {
        s as &mut dyn kv_bindings::plugin_kv::Host
    })
    .unwrap();
    let component = Component::new(&engine, source).unwrap();
    let mut store = Store::new(&engine, KvHost::default());
    store.set_fuel(budget).unwrap();
    let instance = linker.instantiate(&mut store, &component);
    (store, instance)
}

fn kv_instance_bytes(source: &[u8]) -> (Store<KvHost>, kv_bindings::Exports) {
    let (mut store, instance) = open_kv_instance(source);
    let exports = kv_bindings::Exports::new(&mut store, &instance).unwrap();
    (store, exports)
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn component_text_kv_instances_match_binary_types_ownership_logs_and_fuel() {
    use vesper_nexus::interpreter::{
        OK, wasm_call_kv, wasm_component_text, wasm_kv_capacity, wasm_open_kv,
    };
    for source in [
        KV_GUEST.to_owned(),
        kv_store_component(),
        kv_cursor_component(),
    ] {
        let encoded = wasm_component_text(source.as_bytes()).unwrap();
        let (mut store, exports) = kv_instance_bytes(&encoded);
        let (mut oracle, original) = kv_instance(&source);
        const CAPACITY: u32 = 8;
        store.data_mut().capacity = CAPACITY;
        oracle.data_mut().capacity = CAPACITY;
        for input in [4, 0, 4] {
            let a = exports.run.call(&mut store, (input,)).unwrap();
            let b = original.run.call(&mut oracle, (input,)).unwrap();
            assert_eq!(a, b);
            assert_eq!(store.data().logged, oracle.data().logged);
            assert_eq!(store.get_fuel().unwrap(), oracle.get_fuel().unwrap());
        }
        let reference = wat::parse_str(&source).unwrap();
        let mut expected = wasm_open_kv(&reference).unwrap();
        let mut guest = wasm_open_kv(source.as_bytes()).unwrap();
        for item in [&mut expected, &mut guest] {
            wasm_kv_capacity(item, CAPACITY.into()).unwrap();
        }
        for (name, input) in [("run", 4), ("run", 0), ("set-level", 1), ("run", 4)] {
            let mut first = [0; 16];
            let mut second = [0; 16];
            let binary = wasm_call_kv(&mut expected, name, &[input], KV_BUDGET, 0, 0, &mut first);
            let actual = wasm_call_kv(&mut guest, name, &[input], KV_BUDGET, 0, 0, &mut second);
            assert_eq!(actual.status, OK);
            assert_eq!((actual, second), (binary, first));
        }
    }
}

#[test]
fn generated_kv_bindings_round_trip_enums_variants_and_strings() {
    use kv_bindings::types::{Fault, Level};
    let (mut store, exports) = kv_instance(KV_GUEST);
    // Compare only calls. Wasmtime also meters instantiation separately.
    store.set_fuel(KV_BUDGET).unwrap();
    let (r,) = exports.run.call(&mut store, (4,)).unwrap();
    assert_eq!(r, Ok(40));
    let (r,) = exports.run.call(&mut store, (0,)).unwrap();
    assert_eq!(r, Err(Fault::Denied));
    let (l,) = exports
        .tuning_set_level
        .call(&mut store, (Level::High,))
        .unwrap();
    assert_eq!(l, Level::Low);
    assert_eq!(
        store.data().logged,
        vec!["kv".to_string(), "kv".to_string()]
    );
    assert_eq!(store.data().floors, 2);

    #[cfg(not(target_arch = "wasm32"))]
    {
        use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_open_kv, wasm_start_kv};
        const DENIED: u64 = 1;
        let bytes = wat::parse_str(KV_GUEST).unwrap();
        let mut messages = [0; 16];
        let mut guest = wasm_open_kv(&bytes).unwrap();
        let start = wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut messages);
        assert_eq!((start.status, start.consumed, start.logs), (OK, 0, 0));
        let mut logged = Vec::new();
        let mut floors = 0;
        let mut consumed = 0;
        for (name, input, expected, fault) in [
            ("run", 4, 40, None),
            ("run", 0, 0, Some(DENIED)),
            ("set-level", 1, 0, None),
        ] {
            let actual = wasm_call_kv(&mut guest, name, &[input], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(actual.status, OK, "{name} {actual:?}");
            assert_eq!(actual.value, expected);
            assert_eq!(actual.failed.get().then_some(actual.fault), fault);
            consumed += actual.consumed;
            floors += actual.floors;
            if actual.logs > 0 {
                assert_eq!(actual.logs, 1);
                logged.push(
                    std::str::from_utf8(&messages[..actual.written as usize])
                        .unwrap()
                        .to_owned(),
                );
            }
        }
        assert_eq!(logged, store.data().logged);
        assert_eq!(floors, u64::from(store.data().floors));
        assert_eq!(consumed, KV_BUDGET - store.get_fuel().unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_guest_links_separate_store_log_and_memory_instances() {
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_open_kv};
    let (prefix, rest) = KV_GUEST.split_once("(core instance $i").unwrap();
    let (_, suffix) = rest.split_once("(func $set ").unwrap();
    let prefix = prefix
        .replace(r#"(import "h" "floor""#, r#"(import "store" "call""#)
        .replace(r#"(import "h" "log""#, r#"(import "log" "call""#)
        .replace(r#"(import "h" "mem""#, r#"(import "image" "mem""#);
    for image in ["$mi", "$forward"] {
        let text = format!(
            r#"{prefix}
            (core instance $log-adapter (export "call" (func $log)))
            (core instance $forward (export "mem" (memory $memory)))
            (core instance $store-adapter (export "call" (func $floor)))
            (core instance $i (instantiate $m
              (with "image" (instance {image}))
              (with "store" (instance $store-adapter))
              (with "log" (instance $log-adapter))))
            (func $set {suffix}"#
        );
        let (mut store, exports) = kv_instance(&text);
        let bytes = wat::parse_str(&text).unwrap();
        let mut guest = wasm_open_kv(&bytes).unwrap();
        for seed in [0, 2, 8, u64::MAX] {
            let mut log = [0; 2];
            store.set_fuel(KV_BUDGET).unwrap();
            let (result,) = exports.run.call(&mut store, (seed,)).unwrap();
            let actual = wasm_call_kv(&mut guest, "run", &[seed], KV_BUDGET, 0, 0, &mut log);
            assert_eq!(actual.status, OK);
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert_eq!(actual.failed.get(), result.is_err());
            assert_eq!(actual.value, result.unwrap_or_default());
            assert_eq!(log, *b"kv");
        }
        for (before, after) in [
            (
                r#"(with "store" (instance $store-adapter))"#,
                r#"(with "store" (instance $log-adapter))"#,
            ),
            (r#"(import "image" "mem""#, r#"(import "log" "mem""#),
            (r#"(with "log""#, r#"(with "store""#),
            (r#"(import "image" "mem""#, r#"(import "store" "call""#),
        ] {
            let bytes = wat::parse_str(text.replacen(before, after, 1)).unwrap();
            assert!(
                Component::new(&Engine::default(), &bytes).is_err(),
                "{before}"
            );
            assert!(wasm_open_kv(&bytes).is_err(), "{before}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_store_record_tuple_and_string_imports_match_wasmtime() {
    use kv_bindings::types::Fault;
    use vesper_nexus::interpreter::{OK, wasm_call_kv, wasm_kv_capacity, wasm_open_kv};
    const MISSING: u64 = 0;
    const DENIED: u64 = 1;
    const QUOTA: u64 = 2;
    let source = kv_store_component();
    let bytes = wat::parse_str(&source).unwrap();
    for capacity in [0, 1, 2] {
        let (mut store, exports) = kv_instance(&source);
        store.data_mut().capacity = capacity;
        let mut guest = wasm_open_kv(&bytes).unwrap();
        assert!(wasm_kv_capacity(&mut guest, u64::MAX).is_err());
        wasm_kv_capacity(&mut guest, capacity.into()).unwrap();
        let mut messages = [0; 2];
        for key in [1, 1, 0, 2, 0, u64::MAX, 1] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (key,)).unwrap();
            let actual = wasm_call_kv(&mut guest, "run", &[key], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(actual.status, OK, "{actual:?}");
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert_eq!(&messages, b"kv");
            let result = if actual.failed.get() {
                Err(match actual.fault {
                    MISSING => Fault::Missing(actual.value),
                    DENIED => Fault::Denied,
                    QUOTA => Fault::Quota(actual.value.try_into().unwrap()),
                    other => panic!("unexpected fault {other}"),
                })
            } else {
                Ok(actual.value)
            };
            assert_eq!(result, expected, "key {key}, capacity {capacity}");
            assert!(wasm_kv_capacity(&mut guest, 0).is_err());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_store_imports_check_signatures_and_result_memory() {
    use vesper_nexus::interpreter::{BOUNDS, INVALID, POISONED, wasm_call_kv, wasm_open_kv};
    let source = kv_store_component();
    for (from, to) in [
        ("(field \"value\" u64)", "(field \"value\" u32)"),
        ("(field \"level\" $l)", "(field \"level\" u32)"),
        ("(param i64 i64 i32 i32 i32)", "(param i64 i32 i64 i32 i32)"),
        ("(tuple u64 u64)", "(tuple u64 u32)"),
        (
            "(func $store \"span\") (memory $memory)",
            "(func $store \"span\")",
        ),
        ("(func $store \"get\")", "(func $store \"put\")"),
        ("(param \"new\" string)", "(param \"new\" bool)"),
    ] {
        let bytes = wat::parse_str(source.replace(from, to)).unwrap();
        assert!(wasm_open_kv(&bytes).is_err(), "{from}");
    }
    let bad_utf8 = source.replace(
        "(data (i32.const 64)",
        r#"(data (i32.const 99) "\ff") (data (i32.const 64)"#,
    );
    for (text, code) in [
        (
            source.replace(
                "$get (local.get $seed) (i32.const 0)",
                "$get (local.get $seed) (i32.const 1)",
            ),
            BOUNDS,
        ),
        (
            source.replace(
                "(i32.const 5) (i32.const 32)",
                "(i32.const 5) (i32.const 65520)",
            ),
            BOUNDS,
        ),
        (
            source.replace(
                "(i64.const -1) (i32.const 72)",
                "(i64.const -1) (i32.const 65528)",
            ),
            BOUNDS,
        ),
        (
            source.replace("(i32.const 1) (i32.const 5)", "(i32.const 2) (i32.const 5)"),
            INVALID,
        ),
        (
            source.replace(
                "(i32.const 65) (i32.const 1)",
                "(i32.const 65536) (i32.const 1)",
            ),
            BOUNDS,
        ),
        (
            bad_utf8.replace(
                "(i32.const 65) (i32.const 1)",
                "(i32.const 99) (i32.const 1)",
            ),
            INVALID,
        ),
    ] {
        let (mut store, exports) = kv_instance(&text);
        let mut guest = wasm_open_kv(&wat::parse_str(&text).unwrap()).unwrap();
        for expected in [code, POISONED] {
            assert!(exports.run.call(&mut store, (1,)).is_err());
            let actual = wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut [0; 2]);
            assert_eq!(actual.status, expected);
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_variants_payloads_and_utf8_match_generated_component_bindings() {
    use kv_bindings::types::Fault;
    use vesper_nexus::interpreter::{OK, wasm_kv};
    const DENIED: &str = "(i32.store8 (i32.const 8) (i32.const 1))";
    const MISSING_CASE: u64 = 0;
    const QUOTA_CASE: u64 = 2;
    for (replace, fault, index, payload) in [
        (
            "(i32.store8 (i32.const 8) (i32.const 0)) (i64.store (i32.const 16) (i64.const -1))",
            Fault::Missing(u64::MAX),
            MISSING_CASE,
            u64::MAX,
        ),
        (
            "(i32.store8 (i32.const 8) (i32.const 2)) (i32.store (i32.const 16) (i32.const -1))",
            Fault::Quota(u32::MAX),
            QUOTA_CASE,
            u64::from(u32::MAX),
        ),
    ] {
        let text = KV_GUEST.replace(DENIED, replace).replace("\"kv\"", "\"λ\"");
        let bytes = wat::parse_str(&text).unwrap();
        let (mut store, exports) = kv_instance(&text);
        for seed in [0, 1, u64::MAX] {
            store.set_fuel(KV_BUDGET).unwrap();
            let (expected,) = exports.run.call(&mut store, (seed,)).unwrap();
            let mut log = [0; 2];
            let actual = wasm_kv(&bytes, "run", &[seed], KV_BUDGET, 0, 0, &mut log);
            assert_eq!(actual.status, OK);
            assert_eq!(actual.consumed, KV_BUDGET - store.get_fuel().unwrap());
            assert_eq!(actual.failed.get(), expected.is_err());
            match expected {
                Err(case) => {
                    assert_eq!(case, fault);
                    assert_eq!(actual.fault, index);
                    assert_eq!(actual.value, payload);
                }
                Ok(value) => assert_eq!(actual.value, value),
            }
            assert_eq!(actual.logs, 1);
            assert_eq!(&log, store.data().logged.last().unwrap().as_bytes());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_reuses_startup_globals_memory_and_canonical_results() {
    use vesper_nexus::interpreter::{
        FINISHED, INVALID, LINK_ERROR, OK, OUT_OF_FUEL, POISONED, wasm_call_kv, wasm_kv,
        wasm_open_kv, wasm_start_kv,
    };
    const DATA: &str = r#"(data (i32.const 64) "kv")"#;
    const LOG: &str = "(call $log (i32.const 64) (i32.const 2))";
    const SCALE: &str = "(i64.const 10)";
    const START: &str = "(start $init)";
    const RUN: &str = "run";
    let text = KV_GUEST
        .replace(
            LOG,
            &format!(
                r#"
          (global.set $times (i64.add (global.get $times) (i64.const 1)))
          {LOG}
          (i32.store8 (i32.const 64) (i32.add (i32.load8_u (i32.const 64)) (i32.const 1)))"#
            ),
        )
        .replace(
            DATA,
            &format!(
                r#"{DATA}
          (global $times (mut i64) (i64.const 0))
          (func $init
            {LOG}
            (global.set $times (i64.const 4))
            (i32.store8 (i32.const 64) (i32.const 97)))
          {START}"#
            ),
        )
        .replace(SCALE, "(global.get $times)");
    let bytes = wat::parse_str(&text).unwrap();
    let (mut store, exports) = kv_instance(&text);
    let mut guest = wasm_open_kv(&bytes).unwrap();
    let mut log = [0; 8];
    let start = wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut log);
    assert_eq!((start.status, start.logs, start.written), (OK, 1, 2));
    let (baseline, _) = kv_instance(&text.replace(START, ""));
    assert_eq!(
        start.consumed,
        baseline.get_fuel().unwrap() - store.get_fuel().unwrap()
    );
    // The binding meters guest startup above the price of bare instantiation.
    let baseline_cost = KV_BUDGET - baseline.get_fuel().unwrap();
    for budget in 0..=start.consumed + 1 {
        let (started, expected) = instantiate_kv_at(&bytes, baseline_cost + budget);
        let mut fresh = wasm_open_kv(&bytes).unwrap();
        let mut messages = [0; 2];
        let actual = wasm_start_kv(&mut fresh, budget, 0, 0, &mut messages);
        let _ = check_fuel(expected, actual.status, budget);
        assert_eq!(actual.consumed, budget - started.get_fuel().unwrap());
        assert_eq!(
            &messages[..actual.written as usize],
            started.data().logged.concat().as_bytes()
        );
    }
    assert_eq!(
        &log[..start.written as usize],
        store.data().logged[0].as_bytes()
    );
    assert_eq!(
        wasm_start_kv(&mut guest, KV_BUDGET, 0, 0, &mut log).status,
        FINISHED
    );
    for (name, arg, status) in [("missing", 0, LINK_ERROR), ("set-level", 2, INVALID)] {
        let rejected = wasm_call_kv(&mut guest, name, &[arg], KV_BUDGET, 0, 0, &mut log);
        assert_eq!((rejected.status, rejected.consumed), (status, 0));
    }
    for (index, seed) in [2, 0, 4].into_iter().enumerate() {
        store.set_fuel(KV_BUDGET).unwrap();
        let before = store.data().floors;
        let (expected,) = exports.run.call(&mut store, (seed,)).unwrap();
        let result = wasm_call_kv(&mut guest, RUN, &[seed], KV_BUDGET, 0, 0, &mut log);
        assert_eq!(result.status, OK);
        assert_eq!(result.failed.get(), expected.is_err());
        assert_eq!(result.value, expected.unwrap_or(0));
        assert_eq!(result.consumed, KV_BUDGET - store.get_fuel().unwrap());
        assert_eq!(result.floors, u64::from(store.data().floors - before));
        assert_eq!(result.logs, 1);
        assert_eq!(
            &log[..result.written as usize],
            store.data().logged[index + 1].as_bytes()
        );
        if index == 0 {
            let mut messages = [0; 8];
            let fresh = wasm_kv(&bytes, RUN, &[seed], KV_BUDGET, 0, 0, &mut messages);
            assert_eq!(
                (fresh.status, fresh.logs, fresh.value),
                (OK, 2, result.value)
            );
            assert_eq!(fresh.consumed, start.consumed + result.consumed);
            assert_eq!(&messages[..fresh.written as usize], b"kvav");
        }
    }
    let mut exhausted = wasm_open_kv(&bytes).unwrap();
    assert_eq!(
        wasm_start_kv(&mut exhausted, 1, 0, 0, &mut log).status,
        OUT_OF_FUEL
    );
    assert_eq!(
        wasm_call_kv(&mut exhausted, RUN, &[1], KV_BUDGET, 0, 0, &mut log).status,
        POISONED
    );
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn kv_linkage_and_canonical_abi_fail_closed() {
    use vesper_nexus::interpreter::{
        BOUNDS, INVALID, OK, OUT_OF_FUEL, POISONED, wasm_call_kv, wasm_kv, wasm_open_kv,
    };
    for text in [
        KV_GUEST.replace("vesper:kv/store@0.2.0", "vesper:kv/store@0.2.1"),
        KV_GUEST.replace("(param \"msg\" string)", "(param \"msg\" u64)"),
        KV_GUEST.replace("(case \"quota\" u32)", "(case \"quota\" u64)"),
        KV_GUEST.replace("import-type-level", "wrong-type"),
        KV_GUEST.replace("(core func $i \"run\")", "(core func $i \"set-level\")"),
        KV_GUEST.replace("(param $l i32)", "(param $l i64)"),
    ] {
        let bytes = wat::parse_str(text).unwrap();
        let mut messages = [0; 4];
        let actual = wasm_kv(&bytes, "run", &[1], KV_BUDGET, 0, 0, &mut messages);
        assert_ne!(actual.status, OK);
        assert_eq!((actual.consumed, actual.floors, actual.logs), (0, 0, 0));
    }
    let bytes = wat::parse_str(KV_GUEST).unwrap();
    assert_eq!(
        wasm_kv(&bytes, "run", &[1], KV_BUDGET, 0, 0, &mut []).status,
        BOUNDS
    );
    assert_eq!(
        wasm_kv(&bytes, "set-level", &[2], KV_BUDGET, 0, 0, &mut []).status,
        INVALID
    );
    assert_eq!(
        wasm_kv(&bytes, "run", &[1], 1, 0, 0, &mut [0; 2]).status,
        OUT_OF_FUEL
    );
    for (text, error) in [
        (
            KV_GUEST.replace(
                "(i32.const 64) (i32.const 2)",
                "(i32.const 65535) (i32.const 2)",
            ),
            BOUNDS,
        ),
        (KV_GUEST.replace("\"kv\"", r#""\ff\fe""#), INVALID),
        (
            KV_GUEST.replace(
                "(i32.store8 (i32.const 8) (i32.const 1))",
                "(i32.store8 (i32.const 8) (i32.const 3))",
            ),
            INVALID,
        ),
        (
            KV_GUEST.replace("(return (i32.const 0))", "(return (i32.const 1))"),
            BOUNDS,
        ),
    ] {
        let bytes = wat::parse_str(&text).unwrap();
        let (mut store, exports) = kv_instance(&text);
        assert!(exports.run.call(&mut store, (0,)).is_err());
        let result = wasm_kv(&bytes, "run", &[0], KV_BUDGET, 0, 0, &mut [0; 2]);
        assert_eq!(result.status, error);
        assert!(result.consumed > 0);
        let mut guest = wasm_open_kv(&bytes).unwrap();
        assert_eq!(
            wasm_call_kv(&mut guest, "run", &[0], KV_BUDGET, 0, 0, &mut [0; 2]).status,
            error
        );
        assert!(exports.run.call(&mut store, (1,)).is_err());
        assert_eq!(
            wasm_call_kv(&mut guest, "run", &[1], KV_BUDGET, 0, 0, &mut [0; 2]).status,
            POISONED
        );
    }
}

// ---------------------------------------------------------------------------
// Typed rejections
// ---------------------------------------------------------------------------

fn unsupported(wit: &str) -> &'static str {
    #[cfg(not(target_arch = "wasm32"))]
    assert_eq!(
        wit_vesper(wit.as_bytes(), ""),
        Err(WIT_UNSUPPORTED),
        "{wit}"
    );
    let generated = generate(wit, None);
    #[cfg(not(target_arch = "wasm32"))]
    compare_diagnostic(wit, "", generated.as_ref().err());
    match generated {
        Err(WitGenError::Unsupported { construct, .. }) => construct,
        other => panic!("expected Unsupported, got {other:?}"),
    }
}

#[test]
fn unsupported_constructs_are_typed_errors() {
    let world =
        |body: &str| format!("package a:b;\ninterface i {{\n{body}\n}}\nworld w {{ import i; }}\n");
    assert_eq!(unsupported(&world("f: func(x: list<u8>);")), "list");
    assert_eq!(
        unsupported(&world("f: func(x: list<tuple<u8,u16>>);")),
        "list"
    );
    assert_eq!(
        unsupported(&world("f: func(x: list<tuple<u8,u16>, 4>);")),
        "fixed-length list"
    );
    assert_eq!(unsupported(&world("f: func(x: map<string, u64>);")), "map");
    assert_eq!(
        unsupported(&world("f: func() -> error-context;")),
        "error-context"
    );
    assert_eq!(
        unsupported(&world("flags perms { read, write }\nf: func(p: perms);")),
        "flags"
    );
    assert_eq!(unsupported(&world("f: func() -> stream<u8>;")), "stream");
    assert_eq!(unsupported(&world("f: func() -> future<u8>;")), "future");
    assert_eq!(unsupported(&world("f: async func();")), "an async function");
    assert_eq!(
        unsupported(&world(
            "resource r;\nrecord h { x: borrow<r> }\nf: func(v: h);"
        )),
        "a borrow handle stored in a record"
    );
    assert_eq!(
        unsupported(&world(
            "resource r;\nrecord h { x: option<borrow<r>> }\nf: func(v: h);"
        )),
        "a borrow handle stored in a record"
    );
    assert_eq!(
        unsupported(&world(
            "resource r;\nvariant v { a(tuple<u32, borrow<r>>), b }\nf: func(v: v);"
        )),
        "a borrow handle stored in a variant"
    );
    assert_eq!(
        unsupported("package a:b;\ninterface e { resource r; }\nworld w { export e; }\n"),
        "a guest-exported resource"
    );
    assert_eq!(
        unsupported("package a:b;\nworld w { import i: interface { f: func(); } }\n"),
        "an inline or renamed interface import"
    );
}

#[test]
fn malformed_input_and_bad_worlds_are_typed_errors() {
    assert!(matches!(
        generate("package a:b;\ninterface i { f: func( }", None),
        Err(WitGenError::Parse(_))
    ));
    assert!(matches!(
        generate(PLUGIN_WIT, Some("nope")),
        Err(WitGenError::World(_))
    ));
    assert!(matches!(
        generate("package a:b;\nworld x {}\nworld y {}\n", None),
        Err(WitGenError::World(_))
    ));
    let huge = " ".repeat(MAX_WIT_BYTES + 1);
    #[cfg(not(target_arch = "wasm32"))]
    {
        assert_eq!(
            wit_vesper(b"package a:b;\ninterface i { f: func( }", ""),
            Err(WIT_PARSE)
        );
        assert_eq!(wit_vesper(PLUGIN_WIT.as_bytes(), "nope"), Err(WIT_WORLD));
        assert_eq!(
            wit_vesper(b"package a:b;\nworld x {}\nworld y {}\n", ""),
            Err(WIT_WORLD)
        );
        assert_eq!(wit_vesper(huge.as_bytes(), ""), Err(WIT_TOO_LARGE));
    }
    assert_eq!(
        generate(&huge, None),
        Err(WitGenError::TooLarge {
            len: MAX_WIT_BYTES + 1,
            max: MAX_WIT_BYTES
        })
    );
}

#[test]
fn colliding_generated_names_are_rejected() {
    #[cfg(not(target_arch = "wasm32"))]
    fn check_collision(wit: &str) {
        assert_eq!(wit_vesper(wit.as_bytes(), ""), Err(WIT_COLLISION));
        compare_diagnostic(wit, "", generate(wit, None).as_ref().err());
    }
    // `a-b` and `a-B`... WIT names are case-insensitive kebab; use a
    // record and a resource whose camel names coincide across interfaces.
    let wit = "package a:b;\n\
               interface x { record thing { v: u32 } f: func(t: thing); }\n\
               interface y { resource thing; g: func(t: borrow<thing>); }\n\
               world w { import x; import y; }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "Thing"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    check_collision(wit);
    #[cfg(not(target_arch = "wasm32"))]
    check_collision(&wit.replace("import x; import y;", "import y; import x;"));
    // A constructor and a function that both lower to `blob_new`, and a
    // function shadowing the synthesized destructor.
    for body in [
        "resource blob { constructor(); }\nblob-new: func();",
        "resource blob;\nblob-drop: func();",
    ] {
        let wit = format!("package a:b;\ninterface i {{\n{body}\n}}\nworld w {{ import i; }}\n");
        assert!(
            matches!(&generate(&wit, None), Err(WitGenError::NameCollision { name, .. }) if name.starts_with("blob_")),
            "{body}"
        );
        #[cfg(not(target_arch = "wasm32"))]
        check_collision(&wit);
    }
    // Two exports whose flattened Rust fields coincide.
    let wit = "package a:b;\ninterface t { f: func(); }\n\
               world w { export t-f: func(); export t; }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "t_f"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    check_collision(wit);
    // An interface named like the world-level import effect.
    let wit = "package a:b;\ninterface w-imports { f: func(); }\n\
               world w { import w-imports; import g: func(); }\n";
    assert!(matches!(
        generate(wit, None),
        Err(WitGenError::NameCollision { name, .. }) if name == "WImports"
    ));
    #[cfg(not(target_arch = "wasm32"))]
    check_collision(wit);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_method_receiver_collisions_keep_the_resource_and_parameter_origins() {
    let wit = "package a:b; interface store { resource entry { swap: func(entry: u32); } } world w { import store; }";
    let generated = generate(wit, None);
    assert!(matches!(&generated, Err(WitGenError::NameCollision { name, .. }) if name == "entry"));
    compare_diagnostic(wit, "", generated.as_ref().err());
}

#[test]
fn keywords_are_escaped_in_both_outputs() {
    let wit = "package a:b;\ninterface i { record r { %type: u32, sink: u32, out: u32 } \
               f: func(%in: r, linear: u64) -> u64; out: func(out: u32); }\nworld w { import i; }\n";
    let b = generate(wit, None).unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(wit, "", &b);
    assert!(b.vesper.contains("type_: u32"));
    assert!(b.vesper.contains("sink_: u32"));
    assert!(b.vesper.contains("out_: u32"));
    assert!(b.vesper.contains("fn out_(out_: u32);"));
    assert!(b.vesper.contains("fn f(in_: R, linear_: u64) -> u64;"));
    assert!(
        b.rust
            .contains("#[component(name = \"type\")]\n        pub type_: u32,")
    );
    // Rust keeps these field names because both are Rust identifiers.
    assert!(b.rust.contains("pub sink: u32,"));
    assert!(b.rust.contains("pub out: u32,"));
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_resolve_later_declarations_in_stable_order() {
    for body in [
        "record envelope { payload: option<item>, fallback: item }
         record unrelated { x: u64 }
         record item { value: string }
         f: func(e: envelope) -> item;",
        "type m = result<response, fault>;
         variant response { data(tuple<point, point>), missing }
         record point { x: u32, y: u32 }
         enum fault { limit, denied }
         f: func() -> m;",
        "record owned { handle: own<blob>, count: alias }
         type alias = u32;
         resource blob;
         f: func(x: owned);",
        "record a { v: b } record b { v: c } record c { v: d } record d { v: u32 }
         f: func(x: a) -> c;",
    ] {
        let source = format!("package a:b; interface i {{ {body} }} world w {{ import i; }}");
        let expected = generate(&source, None).unwrap();
        compare_port(&source, "", &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependency_order_follows_the_world_and_transitive_uses() {
    let provider = "interface b { record br { x: u8 } pong: func(); }";
    let consumer = "interface a { use b.{br}; record ar { x: br } ping: func(); }";
    for body in [
        format!("interface a {{ record ar {{ x: u8 }} ping: func(); }} {provider} world w {{ import b; import a; }}"),
        format!("{consumer} {provider} world w {{ import a; }}"),
        format!("{provider} {consumer} world w {{ import a; }}"),
        format!("{provider} {consumer} world w {{ import a; import b; }}"),
        format!("{consumer} interface b {{ record br {{ x: u8 }} }} world w {{ import a; }}"),
        format!("{provider} world w {{ use b.{{br}}; export run: func(x: br); }}"),
        format!("{provider} interface a {{ use b.{{br}}; f: func(x: br); }} world w {{ export a; }}"),
        format!("{provider} world w {{ import b; export b; }}"),
        "interface a { resource ar; } interface b { resource br; } world w { import b; import a; }".into(),
        "interface a { record ar { x: u8 } } interface b { record br { x: u8 } } world w { import b; import a; }".into(),
    ] {
        let source = format!("package ex:a; {body}");
        compare_port(&source, "w", &generate(&source, Some("w")).unwrap());
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_reject_interface_cycles_and_ambiguous_exports() {
    for body in [
        "interface a { use b.{br}; type ar = u32; }
         interface b { use a.{ar}; type br = u32; } world w { import a; }",
        "interface a { type t = u32; } interface b { use a.{t}; }
         interface c { use a.{t}; use b.{t as other}; }
         world w { export a; export c; }",
        "interface a { type t = u32; } interface b { use a.{t}; }
         interface c { use b.{t as other}; use a.{t}; }
         world w { export c; export a; }",
    ] {
        let source = format!("package ex:a; {body}");
        assert!(generate(&source, Some("w")).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), "w"), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_world_include_renames_types_without_changing_labels() {
    for body in [
        "record val { x: u64 } export ping: func(x: val);",
        "type val = u64; export ping: func(x: val);",
        "resource val; import ping: func(x: val);",
        "record val { val: u64 } variant choice { val(val), none }
         record wrapper { val: val, choices: option<choice> }
         export ping: func(val: val, x: wrapper) -> val;",
        "resource val { constructor(); value: func() -> u32; }
         export ping: func(x: borrow<val>);",
    ] {
        let source = format!(
            "package ex:a; world parent {{ {body} }}
             world child {{ include parent with {{ val as alt }} }}
             world w {{ include child with {{ alt as final-name }} }}"
        );
        for name in ["parent", "child", "w"] {
            compare_port(&source, name, &generate(&source, Some(name)).unwrap());
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_dependencies_reject_cycles_and_unknown_names() {
    for body in [
        "record item { x: item }",
        "record a { x: b } variant b { leaf, next(a) }",
        "type a = option<b>; type b = a;",
        "record a { x: missing }",
        "type %record = u32; f: func(x: record);",
    ] {
        let source = format!("package a:b; interface i {{ {body} }} world w {{ import i; }}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_keyword_escapes_distinguish_names_from_grammar() {
    let wit = r#"package a:b;
        interface i {
            record %u32 { %type: u32 }
            %resource: func(%func: %u32) -> %u32;
        }
        world w { import i; export %f32: func() -> f32; }"#;
    compare_port(wit, "", &generate(wit, None).unwrap());
    for (from, to) in [
        ("record %u32", "record u32"),
        ("%type", "type"),
        ("%resource", "resource"),
        ("%func", "func"),
        ("%f32", "f32"),
        ("export", "%export"),
        ("world w", "%world w"),
        ("func()", "%func()"),
        ("package", "%package"),
    ] {
        let invalid = wit.replace(from, to);
        assert!(generate(&invalid, None).is_err(), "{invalid}");
        for emit in [wit_vesper, wit_rust] {
            assert!(emit(invalid.as_bytes(), "").is_err(), "{invalid}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_semver_stability_and_qualified_names_match_rust() {
    let versions = [
        "1.2.3-0",
        "1.2.3-1",
        "1.2.3-12",
        "1.2.3-123456789012345678901234567890",
        "1.2.3-Alpha",
        "1.2.3-alpha",
        "1.2.3-alpha.1",
        "1.2.3-alpha.11",
        "1.2.3-alpha.beta",
        "1.2.3-rc.2",
        "1.2.3-rc.2+build.01",
        "1.2.3-rc-1+build.7",
        "1.2.3",
        "1.2.3+build.1",
        "1.2.3+build.01",
        "1.2.3+build.2",
        "1.2.4-alpha",
    ];
    for (i, version) in versions.iter().enumerate() {
        for (j, since) in versions.iter().enumerate() {
            let input = format!(
                "package ex:a@{version}; interface api {{ @since(version = {since}) f: func(); }}
                 world w {{ import api; }}"
            );
            let name = format!("ex:a/w@{version}");
            let reference = generate(&input, Some(&name));
            assert_eq!(reference.is_ok(), j <= i, "{input}");
            if let Ok(expected) = reference {
                compare_port(&input, &name, &expected);
            } else {
                for emit in [wit_vesper, wit_rust] {
                    assert_eq!(emit(input.as_bytes(), &name), Err(WIT_PARSE), "{input}");
                }
            }
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_semver_rejects_invalid_identifier_sequences() {
    for version in [
        "1.2.3-01",
        "1.2.3-01.2",
        "1.2.3-a..b",
        "1.2.3-.a",
        "1.2.3+a..b",
        "1.2.3-a.b.",
        "1.2.3-abc_1",
        "1.2.3- a",
        "1.2.3+ 1",
        "1.2.3+build+more",
    ] {
        let source = format!("package ex:a@{version}; world w {{}}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn combined_bindings_preserve_errors_and_own_independent_texts() {
    for (source, selector, code) in [
        ("package a:b; world w {", "", WIT_PARSE),
        (PLUGIN_WIT, "unknown", WIT_WORLD),
        (
            "package a:b; world w { export f: func() -> list<u8>; }",
            "",
            WIT_UNSUPPORTED,
        ),
        (
            "package a:b; interface host { resource blob; blob-drop: func(); }
          world w { import host; }",
            "",
            WIT_COLLISION,
        ),
    ] {
        let selected = (!selector.is_empty()).then_some(selector);
        compare_diagnostic(source, selector, generate(source, selected).as_ref().err());
        assert_eq!(wit_bindings(source.as_bytes(), selector).unwrap_err(), code);
    }
    let oversized = vec![b' '; MAX_WIT_BYTES + 1];
    let oversized_source = std::str::from_utf8(&oversized).unwrap();
    compare_diagnostic(
        oversized_source,
        "",
        generate(oversized_source, None).as_ref().err(),
    );
    assert_eq!(wit_bindings(&oversized, "").unwrap_err(), WIT_TOO_LARGE);
    let mut source = PLUGIN_WIT.as_bytes().to_vec();
    let first = wit_bindings(&source, "").unwrap();
    source.fill(0);
    let second = wit_bindings(KV_WIT.as_bytes(), "").unwrap();
    let expected = generate(PLUGIN_WIT, None).unwrap();
    assert_ne!(
        first.as_ref().world().as_slice(),
        second.as_ref().world().as_slice()
    );
    assert_eq!(first.as_ref().world().as_slice(), expected.world.as_bytes());
    assert_eq!(
        first.as_ref().vesper().as_slice(),
        expected.vesper.as_bytes()
    );
    assert_eq!(first.as_ref().rust().as_slice(), expected.rust.as_bytes());
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn inline_dependency_packages_resolve_paths_and_original_link_names() {
    for source in [
        "package app:root; world w { import example:api/storage; }
         package example:api { interface storage { read: func() -> u32; } }",
        "package app:root; use example:api/storage;
         package example:api { interface storage { resource row; read: func() -> row; } }
         world w { import storage; }",
        "package app:root; world w { import backend; }
         package example:api@1.2.0 { interface storage { read: func() -> u32; } }
         use example:api/storage@1.2.0 as backend;",
        "package app:root; world w { export example:api/public; }
         package example:api { interface public { read: func() -> u32; } }",
        "package app:root; interface endpoint { read: func() -> u64; }
         package example:api { interface endpoint { read: func() -> string; } }
         world w { import example:api/endpoint; }",
        "package app:root; world w { include example:api/base with { write as send } }
         package example:api { world base { import write: func(value: string); } }",
        "package app:root; world w { import front; }
         package example:service {
             use example:types/rows as storage;
             interface gateway { use storage.{item}; send: func(data: item); }
         }
         package example:types { interface rows { record item { value: u32 } } }
         use example:service/gateway as front;",
        "package app:root; world w { import client; }
         interface client { use example:data/types@2.0.0-rc.1+abc.2.{entry}; send: func(v: entry); }
         package example:data@2.0.0-rc.1+abc.2 {
             interface types { @since(version = 1.0.0) record entry { x: u64 } }
         }",
        "package app:root;
         world w { include example:api/base; import example:api/storage; }
         package example:api {
             interface storage { read: func() -> u32; }
             world base { import storage; }
         }",
        "package app:root; world w { import client; }
         interface client { use example:data/types@2.0.0.{entry as row}; send: func(v: row); }
         package example:data@1.0.0 { interface types { record entry { value: u32 } } }
         package example:data@2.0.0 { interface types { record entry { text: string } } }",
    ] {
        let expected = generate(source, None).unwrap_or_else(|e| panic!("{source}: {e:?}"));
        compare_port(source, "", &expected);
        compare_port(source, "w", &expected);
        compare_port(source, "app:root/w", &expected);
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn qualified_world_selection_distinguishes_dependency_versions() {
    const SOURCE: &str = "package app:root; world w { import root: func(); }
        package example:api@2.0.0 { world w { export second: func(); } }
        package example:api@1.0.0 { world w { export first: func(); } }
        package example:unique@1.0.0 { world w { export unique: func(); } }";
    for selector in [
        "w",
        "app:root/w",
        "example:api/w@1.0.0",
        "example:api/w@2.0.0",
        "example:unique/w",
    ] {
        let expected = generate(SOURCE, Some(selector)).unwrap();
        compare_port(SOURCE, selector, &expected);
    }
    for selector in ["example:api/w", "example:api/w@3.0.0"] {
        assert!(matches!(
            generate(SOURCE, Some(selector)),
            Err(WitGenError::World(_))
        ));
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(
                emit(SOURCE.as_bytes(), selector),
                Err(WIT_WORLD),
                "{selector}"
            );
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn dependency_packages_reject_missing_items_versions_and_cycles() {
    for body in [
        "world w { import example:missing/i; }",
        "use example:api/base as unused; world w {} package example:api { world base {} }",
        "use example:api/base as parent; world w { include parent; }
         package example:api { world base { import send: func(); } }",
        "world w { import example:api/i; } package example:api@1.0.0 { interface i {} }",
        "world w { import example:api/i@1.0.1; } package example:api@1.0.0 { interface i {} }",
        "world w { import app:root/i; } interface i {}",
        "world w { import example:api/i; } package example:api { interface j {} }",
        "world w { import i; } package example:api { interface i {} }",
        "world w { import example:api/i; } package example:api { world i {} }",
        "world w {} package example:api {} package example:api {}",
        "world w {} package example:api { package example:nested {} }",
        "world w { import example:api/i; } interface local {}
         package example:api { interface i {} world other { import app:root/local; } }",
    ] {
        let source = format!("package app:root; {body}");
        assert!(
            matches!(generate(&source, None), Err(WitGenError::Parse(_))),
            "{source}"
        );
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_package_uses_keep_the_original_scope_and_link_names() {
    for body in [
        "use iface as local; world w { import local; } interface iface { op: func(); }",
        "interface iface { op: func(); } use iface as local; world w { export local; }",
        "interface data { record item { x: u32 } }
         interface api { use types.{item}; send: func(x: item); }
         use data as types; use api as local; world w { import local; }",
        "use base as local; world w { include local with { send as write } }
         world base { import send: func(x: string); }",
    ] {
        let source = format!("package ex:a; {body}");
        compare_port(&source, "w", &generate(&source, Some("w")).unwrap());
    }
    for body in [
        "use i as other; use other as another;",
        "use i as i;",
        "use i as w;",
        "use missing as other;",
        "use i as other; use i as other;",
        "@unstable(feature = internal) use i as other;",
    ] {
        let source = format!("package ex:a; interface i {{}} {body} world w {{}}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_exported_interfaces_follow_reachable_function_types() {
    for body in [
        "record unused { field: u32 } run: func();",
        "record later { value: u32 } enum flag { yes, no }
         record first { item: later } run: func(flag: flag, x: first) -> later;",
        "record value { data: u32 } type reply = option<value>;
         variant choice { value(reply), none } run: func(x: choice) -> reply;",
        "record unused { x: u32 }",
    ] {
        let source = format!("package a:b; interface api {{ {body} }} world w {{ export api; }}");
        compare_port(&source, "", &generate(&source, None).unwrap());
    }
    for body in [
        "record broken { a: missing }",
        "type looped = looped;",
        "record invalid { item: }",
    ] {
        let source = format!("package a:b; interface api {{ {body} }} world w {{ export api; }}");
        assert!(generate(&source, None).is_err(), "{source}");
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(source.as_bytes(), ""), Err(WIT_PARSE), "{source}");
        }
    }
    let source = "package a:b; interface data { resource handle; }
                  interface api { use data.{handle}; f: func(); }
                  world w { export api; }";
    assert!(generate(source, None).is_err());
    for emit in [wit_vesper, wit_rust] {
        assert_eq!(emit(source.as_bytes(), ""), Err(WIT_UNSUPPORTED));
    }
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_stability_annotations_match_the_default_resolver() {
    let wit = r#"package a:b@2.10.5;
        @unstable(feature = experimental)
        interface hidden { run: func(); }
        /// Interface docs.
        @since(version = 2.9.9)
        interface i {
            @unstable(feature = experimental)
            record hidden-item { value: string }
            /// Visible type.
            @since(version = 2.10.4)
            record item { value: u32 }
            resource handle {
                @since(version = 2.10.5)
                value: func() -> u32;
                @unstable(feature = experimental)
                change: func(n: u32);
            }
            /// Stable operation.
            @deprecated(version = 2.11.0)
            @since(version = 1.20.1)
            process: func(x: item);
        }
        @unstable(feature = experimental)
        world hidden-world { export unused: func(); }
        /// World docs.
        @since(version = 2.10.5)
        world w {
            @unstable(feature = experimental)
            import hidden;
            @since(version = 2.10.2)
            import i;
            @unstable(feature = experimental)
            export unused: func();
            @since(version = 2.10.5)
            export run: func();
        }"#;
    let expected = generate(wit, Some("w")).unwrap();
    assert!(!expected.vesper.contains("unused"));
    compare_port(wit, "w", &expected);
}

#[cfg(not(target_arch = "wasm32"))]
#[test]
fn wit_stability_and_version_errors_reject_invalid_packages() {
    for annotation in [
        "@since(version = 2.10.6)",
        "@since(version = 2.11.0)",
        "@since(version = 3.0.0)",
        "@since(version = 2.10.05)",
        "@since(version = 02.0.0)",
        "@since(version = 18446744073709551616.10.5)",
        "@since(version = 2.10. 5)",
        "@since(version = 2 .10.5)",
        "@since(version = 2.10 .5)",
        "@since(version = 2. 10.5)",
        "@since(version = 2.10)",
        "@since(version = 1.0.0) @since(version = 1.0.0)",
        "@since(version = 1.0.0) @unstable(feature = test)",
        "@unstable(feature = test) @since(version = 1.0.0)",
        "@unstable(key = test)",
        "@since(version = 1.0.0) @deprecated(version = 1.0.0) @deprecated(version = 1.0.0)",
        "@unstable(feature = test) @unstable(feature = active)",
        "@deprecated(version = 1.0.0)",
        "@bogus(version = 1.0.0)",
        "@bogus",
    ] {
        let invalid = format!("package a:b@2.10.5; world w {{ {annotation} export run: func(); }}");
        let failure = generate(&invalid, None).unwrap_err();
        assert!(matches!(failure, WitGenError::Parse(_)), "{invalid}");
        compare_diagnostic(&invalid, "", Some(&failure));
        for emit in [wit_vesper, wit_rust] {
            assert_eq!(emit(invalid.as_bytes(), ""), Err(WIT_PARSE), "{invalid}");
        }
    }
    let unversioned = "package a:b; world w { @since(version = 1.0.0) export run: func(); }";
    let failure = generate(unversioned, None).unwrap_err();
    compare_diagnostic(unversioned, "", Some(&failure));
}

/// Mode computation is linear in the number of types: a chain of records
/// in which each holds two of the previous one would take 2^n steps if
/// modes were recomputed per use.
#[test]
fn deeply_shared_record_chains_generate_quickly() {
    let mut body = String::from("record r0 { a: u32, b: string }\n");
    for i in 1..64 {
        body.push_str(&format!("record r{i} {{ a: r{p}, b: r{p} }}\n", p = i - 1));
    }
    body.push_str("f: func(x: r63);\n");
    let wit = format!("package a:b;\ninterface i {{\n{body}}}\nworld w {{ import i; }}\n");
    let start = std::time::Instant::now();
    let b = generate(&wit, None).unwrap();
    #[cfg(not(target_arch = "wasm32"))]
    compare_port(&wit, "", &b);
    assert!(start.elapsed() < std::time::Duration::from_secs(10));
    // `string` makes every record in the chain affine.
    assert!(b.vesper.contains("\nstruct R63 {"));
    assert!(b.vesper.contains("fn f(sink x: R63);"));
}

/// Mutated WIT never panics the generator: every input is `Ok` or a typed
/// error.
#[test]
fn mutated_wit_never_panics() {
    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let alphabet = b"{}()<>;:,.-_@/%abcxyz0123 \n";
    let mut outcomes = [0usize; 2];
    for base in [PLUGIN_WIT, KV_WIT] {
        for _ in 0..300 {
            let mut bytes = base.as_bytes().to_vec();
            for _ in 0..1 + next() % 4 {
                let at = (next() as usize) % bytes.len();
                match next() % 3 {
                    0 => {
                        bytes.remove(at);
                    }
                    1 => bytes.insert(at, alphabet[(next() as usize) % alphabet.len()]),
                    _ => bytes[at] = alphabet[(next() as usize) % alphabet.len()],
                }
            }
            let text = String::from_utf8_lossy(&bytes);
            let result = generate(&text, None);
            #[cfg(not(target_arch = "wasm32"))]
            {
                let port = wit_vesper(text.as_bytes(), "");
                let rust = wit_rust(text.as_bytes(), "");
                assert_eq!(port.as_ref().err(), rust.as_ref().err(), "{text}");
                assert_eq!(
                    port.is_ok(),
                    result.is_ok(),
                    "{text}: {:?} {:?}",
                    port.as_ref().err(),
                    result.as_ref().err()
                );
                if let Ok(expected) = &result {
                    assert_eq!(
                        std::str::from_utf8(&port.unwrap()).unwrap(),
                        expected.vesper,
                        "{text}"
                    );
                    assert_eq!(
                        std::str::from_utf8(&rust.unwrap()).unwrap(),
                        expected.rust,
                        "{text}"
                    );
                }
            }
            outcomes[usize::from(result.is_ok())] += 1;
        }
    }
    assert!(outcomes[0] > 0 && outcomes[1] > 0, "{outcomes:?}");
}
