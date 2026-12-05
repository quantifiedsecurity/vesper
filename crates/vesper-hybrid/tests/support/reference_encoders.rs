//! The byte-for-byte differentials compare the hybrid's objects with the
//! default compiler's. The hybrid's native machine encoder and ELF writer
//! (`native_backend`, `native_elf`) are gated on executions, not bytes, and
//! lay code out differently from Cranelift, so these runs select the
//! reference encoder and object writer, as `tests/driver.rs` does.

use std::process::Command;

/// Turns the native machine encoder off when set to [`REFERENCE`].
const NATIVE_BACKEND_VARIABLE: &str = "VESPER_HYBRID_NATIVE_BACKEND";
/// Turns the native ELF object writer off when set to [`REFERENCE`].
const NATIVE_ELF_VARIABLE: &str = "VESPER_HYBRID_NATIVE_ELF";
/// The value that selects Cranelift's encoder and the `object` crate's writer.
const REFERENCE: &str = "0";

/// Runs `command` with the reference encoder and object writer.
pub fn select(command: &mut Command) -> &mut Command {
    command
        .env(NATIVE_BACKEND_VARIABLE, REFERENCE)
        .env(NATIVE_ELF_VARIABLE, REFERENCE)
}
