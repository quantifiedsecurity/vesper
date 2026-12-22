//! Link the Vesper machine encoder's object into the oracle tests. The module
//! is the Loom package of `@vesper/native-backend`
//! (packages/vesper-native-backend), built as library `hybrid_native_backend`.
//! The committed binding (src/binding.rs) is not checked against the object
//! here.
use vesper_port_harness::Port;

/// The library the encoder's exported symbols are named after.
const LIBRARY: &str = "hybrid_native_backend";
/// The encoder's Loom package, relative to this crate.
const PACKAGE: &str = "../../../packages/vesper-native-backend";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={PACKAGE}");
    Port::new(LIBRARY, PACKAGE).build();
}
