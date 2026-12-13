//! Use the same production definitions for the ELF proof and both port inputs.

const STATE: &str = include_str!("../fixtures/lean_extract/state_exports.ves");
pub const EXPORTS: &[(&str, &str)] = &[
    (
        include_str!("../../packages/vesper-clif/src/lib.ves"),
        "inc",
    ),
    (
        include_str!("../../packages/vesper-std/core/src/saturating.ves"),
        "saturating_add_u64",
    ),
    (STATE, "add_if"),
    (STATE, "replace"),
    (STATE, "guarded"),
];

pub const MAIN: &str = "fn main() -> u64 { saturating_add_u64(inc(40), 1) }";

pub fn declarations() -> String {
    let mut source = String::new();
    for &(module, name) in EXPORTS {
        let start = module.find(&format!("pub fn {name}(")).unwrap();
        let (declaration, _) = module[start..].split_once("\n}").unwrap();
        source.push_str(declaration);
        source.push_str("\n}\n");
    }
    source
}
