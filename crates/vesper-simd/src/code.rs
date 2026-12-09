//! The Baseline128 scanner as machine code and objects, from the Vesper
//! native backend (`vesper/src/scanner.ves`) and embedded here because the
//! compiler's own build graph links the Rust seed of this crate, which cannot
//! call the port. `bytes` is generated: the `vesper-port` tests compare it
//! with the port's `scanner_code` and `scanner_object`, and rewrite it when
//! `VESPER_SIMD_BLESS=1`.
use crate::ElfTarget;

#[rustfmt::skip]
mod bytes;
pub use bytes::{AARCH64_CODE, AARCH64_OBJECT, X86_64_CODE, X86_64_OBJECT, X86_64_WINDOWS_CODE};

/// The target numbers `scanner_code` takes (`vesper/src/scanner.ves`).
pub const TARGET_X86_64: u64 = 0;
pub const TARGET_AARCH64: u64 = 1;
pub const TARGET_X86_64_WINDOWS: u64 = 2;

/// The scanner for the host it was compiled for.
pub(crate) struct HostCode {
    pub code: &'static [u8],
    pub target: &'static str,
    pub x86: bool,
}

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
const HOST_TARGET: &str = "x86_64-unknown-linux-gnu";
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "musl"))]
const HOST_TARGET: &str = "x86_64-unknown-linux-musl";
#[cfg(all(target_arch = "x86_64", target_os = "macos"))]
const HOST_TARGET: &str = "x86_64-apple-darwin";
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
const HOST_TARGET: &str = "x86_64-pc-windows-msvc";
#[cfg(all(target_arch = "aarch64", target_os = "linux", target_env = "gnu"))]
const HOST_TARGET: &str = "aarch64-unknown-linux-gnu";
#[cfg(all(target_arch = "aarch64", target_os = "linux", target_env = "musl"))]
const HOST_TARGET: &str = "aarch64-unknown-linux-musl";
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
const HOST_TARGET: &str = "aarch64-apple-darwin";

/// The code for this host: System V x86-64 (Linux, macOS), Windows x64, or
/// AArch64 (Linux, macOS). Any other host has none.
pub(crate) fn host() -> Option<HostCode> {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    return Some(HostCode {
        code: X86_64_WINDOWS_CODE,
        target: HOST_TARGET,
        x86: true,
    });
    #[cfg(all(
        target_arch = "x86_64",
        any(
            all(target_os = "linux", any(target_env = "gnu", target_env = "musl")),
            target_os = "macos"
        )
    ))]
    return Some(HostCode {
        code: X86_64_CODE,
        target: HOST_TARGET,
        x86: true,
    });
    #[cfg(all(
        target_arch = "aarch64",
        any(
            all(target_os = "linux", any(target_env = "gnu", target_env = "musl")),
            target_os = "macos"
        )
    ))]
    return Some(HostCode {
        code: AARCH64_CODE,
        target: HOST_TARGET,
        x86: false,
    });
    #[allow(unreachable_code)]
    None
}

/// The relocatable Linux ELF object for `target`.
pub(crate) fn object(target: ElfTarget) -> &'static [u8] {
    match target {
        ElfTarget::X86_64 => X86_64_OBJECT,
        ElfTarget::Aarch64 => AARCH64_OBJECT,
    }
}
