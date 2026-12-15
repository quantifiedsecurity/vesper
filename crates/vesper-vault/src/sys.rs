//! The one module where this crate allows `unsafe` (wave-five contracts,
//! lane 1): the AArch64 `DIT` register. Locked secret pages come from
//! `vesper_crypto_sys::pages`, the one place the repository maps secret
//! memory, so Vault's Rust no longer touches `mlock` or `madvise`.
#![allow(unsafe_code)]

pub use vesper_crypto_sys::pages::Protection;
/// Page-aligned, locked, volatile-wiped secret memory.
pub(crate) use vesper_crypto_sys::pages::{Pages as LockedPages, PagesError};

/// AArch64 `PSTATE.DIT` access through the generic system-register name of
/// `DIT` (op0=3, op1=3, CRn=4, CRm=2, op2=5), so no assembler extension flag
/// is needed. Callers must have checked FEAT_DIT first.
#[cfg(target_arch = "aarch64")]
pub(crate) mod dit {
    const DIT_BIT: u64 = 1 << 24;

    pub(crate) fn supported() -> bool {
        std::arch::is_aarch64_feature_detected!("dit")
    }

    /// # Panics
    /// Never; returns `None` when FEAT_DIT is absent.
    pub(crate) fn read() -> Option<bool> {
        if !supported() {
            return None;
        }
        let v: u64;
        // SAFETY: FEAT_DIT is present (checked above), so reading DIT is a
        // defined EL0 access; it touches no memory and no flags.
        unsafe {
            core::arch::asm!("mrs {v}, s3_3_c4_c2_5", v = out(reg) v,
                options(nomem, nostack, preserves_flags));
        }
        Some(v & DIT_BIT != 0)
    }

    /// Returns `false` (and does nothing) when FEAT_DIT is absent.
    pub(crate) fn write(on: bool) -> bool {
        if !supported() {
            return false;
        }
        let v: u64 = if on { DIT_BIT } else { 0 };
        // SAFETY: FEAT_DIT is present; writing DIT at EL0 only changes the
        // timing mode of this thread's data-processing instructions.
        unsafe {
            core::arch::asm!("msr s3_3_c4_c2_5, {v}", v = in(reg) v,
                options(nomem, nostack, preserves_flags));
        }
        true
    }
}
