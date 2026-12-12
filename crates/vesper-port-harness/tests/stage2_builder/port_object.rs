//! A repeated nonempty object is insufficient for SH7. The committed
//! binding is independent of the current builder, including for drop
//! helpers and the sequence runtime. Require both the JSON interface and
//! executable definitions to account for those same symbols.
use super::{Outputs, TRIPLE, foreign_object};
use serde_json::Value;
use std::collections::BTreeSet;
use std::path::Path;

const FUNCTION: &str = "fn ";
const SHIM_SYMBOLS: &[&str] = &["vcl_", "vesper_cranelift_sys", "cranelift_"];
type Error = Box<dyn std::error::Error>;

pub(super) fn verify(out: &Outputs, binding: &Path, library: &str) -> Result<(), Error> {
    let object = std::fs::read(&out.object)?;
    let metadata = serde_json::from_slice(&std::fs::read(&out.interface)?)?;
    let binding = std::fs::read_to_string(binding)?;
    check(&object, &metadata, &binding, library)
}

fn check(object: &[u8], metadata: &Value, binding: &str, library: &str) -> Result<(), Error> {
    let interface = foreign_object::inspect(object, TRIPLE)?;
    for symbol in &interface.imports {
        if SHIM_SYMBOLS.iter().any(|prefix| symbol.starts_with(prefix)) {
            return Err(format!("Cranelift relocation to {symbol}").into());
        }
    }
    if metadata["library"] != library {
        return Err(format!("expected interface for {library}").into());
    }
    // Generated bindings put each extern declaration on its own line, even
    // when rustfmt wraps its arguments. Wrappers are public functions.
    let prefix = format!("vesper_{library}_");
    let declarations: BTreeSet<_> = binding
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix(FUNCTION))
        .filter_map(|tail| tail.split_once('(').map(|(name, _)| name))
        .filter(|name| name.starts_with(&prefix))
        .collect();
    if declarations.is_empty() {
        return Err("committed binding has no port declarations".into());
    }
    fn insert<'a>(exports: &mut BTreeSet<&'a str>, value: &'a Value) -> Result<(), Error> {
        let symbol = value.as_str().ok_or("non-string export symbol")?;
        if !exports.insert(symbol) {
            return Err(format!("duplicate export {symbol}").into());
        }
        Ok(())
    }
    let mut exports = BTreeSet::new();
    for function in metadata["functions"]
        .as_array()
        .ok_or("missing functions")?
    {
        insert(&mut exports, &function["symbol"])?;
    }
    for ty in metadata["types"]
        .as_object()
        .ok_or("missing types")?
        .values()
    {
        if let Some(symbol) = ty.get("drop_symbol") {
            insert(&mut exports, symbol)?;
        }
    }
    if let Some(runtime) = metadata.get("runtime") {
        for symbol in runtime.as_object().ok_or("invalid runtime")?.values() {
            insert(&mut exports, symbol)?;
        }
    }
    if let Some(symbol) = declarations.symmetric_difference(&exports).next() {
        return Err(format!("interface and committed binding disagree on {symbol}").into());
    }
    if let Some(symbol) = declarations.difference(&interface.functions).next() {
        return Err(format!("missing executable definition of {symbol}").into());
    }
    Ok(())
}

#[test]
fn sh7_requires_definitions_for_the_committed_binding() {
    let binding = "    fn vesper_example_parse(\n    ) -> i64;";
    let metadata = serde_json::json!({
        "library": "example", "types": {}, "functions": [{"symbol": "vesper_example_parse"}],
    });
    let good = foreign_object::fixture("vesper_example_parse", 16, Some("free"));
    check(&good, &metadata, binding, "example").unwrap();
    for bad in [
        foreign_object::fixture("vesper_example_dummy", 16, Some("vesper_example_parse")),
        foreign_object::fixture("vesper_example_parse", 0, None),
        foreign_object::fixture("vesper_example_parse", 16, Some("vcl_define_function")),
        b"dummy".to_vec(),
    ] {
        assert!(check(&bad, &metadata, binding, "example").is_err());
    }
    assert!(check(&good, &metadata, "", "example").is_err());
    assert!(check(&good, &metadata, binding, "other").is_err());
    for (field, value) in [
        (
            "types",
            serde_json::json!({"T": {"drop_symbol": "vesper_example_T_drop"}}),
        ),
        (
            "runtime",
            serde_json::json!({"seq_new": "vesper_example_seq_new"}),
        ),
        ("functions", serde_json::json!([])),
    ] {
        let mut altered = metadata.clone();
        altered[field] = value;
        assert!(check(&good, &altered, binding, "example").is_err());
    }
}
