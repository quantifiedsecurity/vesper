//! Source tensor types (§28.2): activation rules and the wire-struct layout
//! check. The Rust Tensor evaluator is gone; accepted programs are lowered
//! and run by the Vesper toolchain.
use vesper::tensor_types;

fn analyze(src: &str) -> tensor_types::Analysis {
    let parsed = vesper::parser::parse(src);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let analysis = tensor_types::analyze(&parsed.module);
    assert!(
        analysis.checked.diagnostics.is_empty(),
        "{:#?}",
        analysis.checked.diagnostics
    );
    analysis
}

#[test]
fn modules_without_tensor_syntax_are_untouched() {
    let parsed = vesper::parser::parse("fn main() -> u64 { 1 }");
    assert!(tensor_types::check(&parsed.module).is_none());
    // A module that declares its own `Tensor` keeps it.
    let parsed = vesper::parser::parse(
        "copy struct Tensor { n: u64 } fn main() -> u64 { let t = Tensor { n: 1 }; t.n }",
    );
    assert!(!tensor_types::active(&parsed.module));
    assert!(tensor_types::check(&parsed.module).is_none());
}

#[test]
fn every_wire_struct_gets_the_layout_check() {
    // `wire` is recorded on the item, so a wire struct with no wire-only
    // field type is a wire struct, and it activates the tensor checker.
    let src = include_str!("fixtures/tensor_types/wire_flags.ves");
    let parsed = vesper::parser::parse(src);
    let wire = |name: &str| {
        parsed.module.items.iter().any(|i| match i {
            vesper::ast::Item::Adt(a) => a.name == name && a.wire,
            _ => false,
        })
    };
    assert!(wire("Flags") && wire("Pair") && !wire("Plain"));
    assert!(tensor_types::active(&parsed.module));
    let a = analyze(src);
    let size = |name: &str| a.wires.get(name).map(|w| w.layout.size());
    assert_eq!(size("Flags"), Some(1));
    assert_eq!(size("Pair"), Some(2));
    assert_eq!(size("Plain"), None);
    assert!(a.wires.values().all(|w| w.format.is_none()));
    // The same struct declared `copy` is not a wire struct.
    let parsed = vesper::parser::parse("copy struct Flags { flag: u8 } fn main() -> u64 { 0 }");
    assert!(!tensor_types::active(&parsed.module));
}
