//! The compiler seed is the only Rust build. The hand-written Bazel port
//! target does not set CARGO_PKG_NAME.
#[test]
fn each_package_links_its_own_build() {
    const SEED: &str = "vesper-alloc-seed";
    let expected = if option_env!("CARGO_PKG_NAME") == Some(SEED) {
        "rust"
    } else {
        "vesper"
    };
    assert_eq!(vesper_alloc::IMPLEMENTATION, expected);
}
