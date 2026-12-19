//! Which implementation the package links: the port-backed package
//! `vesper-tensor` forwards to the Vesper package; any other package name
//! that builds these tests is the Rust build.
#[test]
fn each_package_links_its_build() {
    let expected = match env!("CARGO_PKG_NAME") {
        "vesper-tensor" => "vesper",
        _ => "rust",
    };
    assert_eq!(vesper_tensor::IMPLEMENTATION, expected);
}
