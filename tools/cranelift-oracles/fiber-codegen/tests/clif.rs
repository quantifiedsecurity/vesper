//! The CLIF text of the prototype entries (the machine-code prototype has no
//! CLIF).
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]

use vesper_fiber_codegen::prototype::{JitPrototype, OptLevel};

#[test]
fn generated_clif_calls_the_park_import() {
    let jit = JitPrototype::new(OptLevel::None).unwrap();
    let text = jit.clif();
    assert!(text.contains("call fn0"), "{text}");
    assert!(text.contains("call_indirect"), "{text}");
    assert!(text.contains("stack_store"), "{text}");
}
