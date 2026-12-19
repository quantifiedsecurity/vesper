//! Standalone session entry. The compiler emits the C main and supplies the
//! checked entry, frame size and number of parking installations as constants.
//! There is no compiler, evaluator or JIT in the linked executable.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"),
))]

use vesper_fiber_abi::fiber::EntryFn;
#[cfg(test)]
use vesper_fiber_abi::{abi, escrow, evidence, fiber};

#[cfg(windows)]
mod input_windows;
#[cfg(test)]
mod output;
mod port;
mod session_api;
#[cfg(test)]
mod session_differential;

// The compiler's fiber-abi crate instantiates this adapter against the seed.
// The tests compile the identical ownership protocol against the port-backed
// scheduler and drivers as the reference the Vesper runner is checked against.
// The adapter finds `abi`, `escrow` and `fiber` at the crate root.
#[cfg(test)]
#[path = "../../vesper-fiber-abi/src/pulse.rs"]
pub mod pulse;

/// Run one compiled session to completion. The result follows the platform's
/// integer main convention. A read takes input from the process's stdin. The
/// runner is Vesper (`vesper/src/lib.ves`); this forwards to it.
///
/// # Safety
/// `entry` must remain mapped and obey the fiber ABI v2 contract. The supplied
/// sizes must match its checked data layout and evidence depths.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_pulse_run_v2(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    reads: u32,
) -> i32 {
    port::vesper::run_v2(
        entry as usize as u64,
        frame_bytes.into(),
        effects.into(),
        reads.into(),
    ) as i32
}

/// Run a session with aggregate output or declared failure types.
///
/// # Safety
/// Same requirements as `vesper_pulse_run_v2`. The last two arguments must
/// describe the matching compiler-emitted read-only descriptor for this call.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vesper_pulse_run_typed_v2(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    reads: u32,
    descriptor: *const u8,
    len: u32,
) -> i32 {
    port::vesper::run_typed_v2(
        entry as usize as u64,
        frame_bytes.into(),
        effects.into(),
        reads.into(),
        descriptor as usize as u64,
        len.into(),
    ) as i32
}

#[cfg(test)]
mod tests {
    use super::*;
    use abi::{FiberContext, OP_YIELD, ParkRequest, ResumeKind, exit};

    unsafe extern "C" fn yield_once(ctx: *mut FiberContext, _: u64) -> u64 {
        // SAFETY: the test installs one evidence slot and enters this
        // function on the exclusively owned ABI v2 fiber.
        unsafe {
            let identity = (*(*(*ctx).evidence).slots).identity;
            (*ctx).park = ParkRequest {
                evidence: identity,
                op: OP_YIELD,
                ..Default::default()
            };
            let signal = fiber::vesper_fiber_park(ctx);
            if signal.is_null()
                || (*signal).kind != ResumeKind::Value as u32
                || (*signal).evidence != identity
            {
                return exit::ABI_VIOLATION;
            }
            (*ctx).result = 42;
            exit::COMPLETE
        }
    }

    #[test]
    fn versioned_entry_runs_a_real_park_and_resume() {
        // SAFETY: the entry uses one evidence slot and no reads or data.
        let status = unsafe { vesper_pulse_run_v2(yield_once, 0, 1, 0) };
        assert_eq!(status, 42);
    }
}
