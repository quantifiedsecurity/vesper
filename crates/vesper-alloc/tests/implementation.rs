//! Which build each package links (seed-copy rule, port wave P1 lane 6,
//! #903): the package `vesper-alloc` runs the Vesper port of the region
//! bookkeeping only with the `vesper-port` feature (the port is above the
//! 1.5x flip bar), and the seed copy `vesper-alloc-seed`, which the compiler
//! links, is always the Rust build. Every other test in this directory runs
//! against each build.
#[test]
fn each_package_links_its_own_build() {
    let expected = if cfg!(feature = "vesper-port") {
        "vesper"
    } else {
        "rust"
    };
    assert_eq!(vesper_alloc::IMPLEMENTATION, expected);
}
