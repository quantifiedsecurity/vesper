//! The CLI suite in crates/vesper-cli-tests/tests/tensor_types_reject.rs
//! checks codes, messages and source spans for all rejection fixtures.
//! Retire these direct parser, tensor checker and core routing API checks
//! with the Rust compiler at the retirement tag (#7034).
use std::path::Path;

fn header<'a>(src: &'a str, key: &str) -> &'a str {
    src.lines()
        .find_map(|l| l.strip_prefix(&format!("// {key}: ")))
        .unwrap_or_else(|| panic!("missing '// {key}:' header"))
}

#[test]
fn every_diagnostic_code_has_a_fixture() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/tensor_types/reject");
    let mut seen = std::collections::BTreeSet::new();
    for e in std::fs::read_dir(&dir).unwrap() {
        let path = e.unwrap().path();
        if path.extension().is_none_or(|ext| ext != "ves") {
            continue;
        }
        let src = std::fs::read_to_string(&path).unwrap();
        let parsed = vesper::parser::parse(&src);
        assert!(
            parsed.diagnostics.is_empty(),
            "{}: {:?}",
            path.display(),
            parsed.diagnostics
        );
        let tensor = vesper::tensor_types::check(&parsed.module)
            .unwrap_or_else(|| panic!("{} did not activate the tensor checker", path.display()));
        assert!(
            tensor
                .diagnostics
                .iter()
                .any(|d| d.code == header(&src, "expect")),
            "{}",
            path.display()
        );
        seen.insert(header(&src, "expect").to_string());
    }
    use vesper::tensor_types::codes::*;
    for code in [
        KIND,
        DIM,
        SHAPE,
        INFER,
        OBLIGATION,
        DTYPE,
        WIRE,
        OPAQUE,
        HANDLER,
        UNSUPPORTED,
        POOL,
    ] {
        assert!(seen.contains(code), "no fixture for {code}");
    }
}

#[test]
fn the_core_check_entry_routes_tensor_modules() {
    // `check::check` (used by the CLI) runs the tensor checker first.
    let src = include_str!("fixtures/tensor_types/reject/matmul_inner.ves");
    let parsed = vesper::parser::parse(src);
    let checked = vesper::check::check(&parsed.module);
    assert!(
        checked
            .diagnostics
            .iter()
            .any(|d| d.code == header(src, "expect")),
        "{:?}",
        checked.diagnostics
    );
    let ok = vesper::parser::parse(include_str!(
        "../tests/fixtures/tensor_types/projection.ves"
    ));
    let checked = vesper::check::check(&ok.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
}
