//! A `pub const` scalar is read as its value, never exported as a function:
//! the library compiles, and its interface lists only the callable functions
//! (the crucible port failed with "missing lowered native function" when
//! `pub const ALL_BOOLEAN_TAPES` was added).
use vesper::native::export::{LibraryOptions, compile_source};

const SOURCE: &str = "pub const LANES: u64 = 0xffffffffffffffff;\n\
pub const INPUTS: u64 = 6;\n\
pub fn lanes(x: u64) -> u64 { x ^ LANES }\n";

#[test]
fn pub_scalar_constants_are_not_exports() {
    let options = LibraryOptions {
        library: "constants",
        target: None,
        optimize: true,
    };
    let library = compile_source("constants.ves", SOURCE, &options).unwrap();
    let names: Vec<_> = library
        .interface
        .functions
        .iter()
        .map(|f| f.name.as_str())
        .collect();
    assert_eq!(names, ["lanes"]);
}
