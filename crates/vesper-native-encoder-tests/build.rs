//! Link the Vesper machine encoder's object into the tests with
//! vesper-port-harness. The module is the Loom package of
//! `@vesper/native-backend` (packages/vesper-native-backend, #6811), built as
//! library `hybrid_native_backend`.
//! Bazel builds the object with `vesper_port_object` and passes it in
//! `VESPER_PORT_OBJECT`. The binding the tests include is checked by the
//! hybrid's build script, so none is checked here.
use vesper_port_harness::Port;

/// The library the encoder's exported symbols are named after.
const LIBRARY: &str = "hybrid_native_backend";
/// The encoder's Loom package, relative to this crate.
const PACKAGE: &str = "../../packages/vesper-native-backend";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={PACKAGE}");
    Port::new(LIBRARY, PACKAGE).build();
}
