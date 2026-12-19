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

use std::{fs::File, io, rc::Rc};
#[cfg(test)]
use vesper_fiber_abi::evidence;
// The adapter below is compiled into this crate, so it finds these at the
// crate root.
use vesper_fiber_abi::{
    Fiber, FiberConfig, abi, escrow,
    evidence::{EvidenceRegistry, EvidenceVector, Installation},
    fiber,
    fiber::EntryFn,
};

mod output;
mod port;
mod session_api;
#[cfg(test)]
mod session_differential;

// The compiler's fiber-abi crate instantiates this adapter against the seed.
// Compile the identical ownership protocol against the port-backed scheduler
// and drivers here, outside the compiler's dependency closure.
#[path = "../../vesper-fiber-abi/src/pulse.rs"]
pub mod pulse;

const DRIVER_ENTRIES: u32 = 64;
const RUNTIME_ERROR: i32 = 1;

fn input() -> io::Result<File> {
    #[cfg(unix)]
    {
        use std::os::fd::AsFd;
        io::stdin().as_fd().try_clone_to_owned().map(File::from)
    }
    #[cfg(windows)]
    {
        use std::os::windows::io::AsHandle;
        io::stdin().as_handle().try_clone_to_owned().map(File::from)
    }
}

/// Run one compiled session to completion. The result follows the platform's
/// integer main convention. A read takes input from the process's stdin.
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
    // SAFETY: caller guarantees that the entry and plan match.
    unsafe { run_session(entry, frame_bytes, effects, reads, None) }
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
    if descriptor.is_null() {
        return RUNTIME_ERROR;
    }
    // SAFETY: the object pins these bytes and the entry for the whole run.
    unsafe {
        let bytes = std::slice::from_raw_parts(descriptor, len as usize);
        run_session(entry, frame_bytes, effects, reads, Some(bytes))
    }
}

/// One session with its input already open: check the descriptor, make the
/// fiber and let the Vesper runner drive it.
///
/// # Safety
/// The caller's contract on `entry` and the sizes (see `vesper_pulse_run_v2`).
unsafe fn run_with(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    descriptor: Option<&[u8]>,
    file: Option<File>,
    out: &mut impl io::Write,
) -> Result<i32, String> {
    let outputs = descriptor
        .map(output::Outputs::parse)
        .transpose()
        .map_err(|e| format!("invalid session output descriptor: {e}"))?;
    // A session is one fiber, so no driver multiplexes its reads; opening one
    // still reports a bad `VESPER_PULSE_DRIVER` as it always did.
    vesper_pulse::select::open_from_env::<()>(DRIVER_ENTRIES).map_err(|e| e.to_string())?;
    let handlers: Vec<_> = (1..=effects).map(Installation::parking).collect();
    let evidence = EvidenceVector::install(&mut EvidenceRegistry::new(), &handlers)
        .map_err(|e| e.to_string())?;
    let config = FiberConfig {
        data_bytes: frame_bytes as usize,
        ..Default::default()
    };
    // SAFETY: the linker owns the entry for the entire process. The generated
    // main takes both sizes from the same plan as the entry.
    let fiber = unsafe { Fiber::new(entry, 0, Rc::new(evidence), Rc::new(()), config) }
        .map_err(|e| e.to_string())?;
    let mut session = session_api::Session::new(fiber, file);
    output::run(&mut session, outputs.as_ref(), out)
}

unsafe fn run_session(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    reads: u32,
    descriptor: Option<&[u8]>,
) -> i32 {
    let run = || -> Result<i32, String> {
        let file = if reads != 0 { input().ok() } else { None };
        // SAFETY: the caller's contract on the entry and the plan.
        unsafe {
            run_with(
                entry,
                frame_bytes,
                effects,
                descriptor,
                file,
                &mut io::stdout().lock(),
            )
        }
    };
    match std::panic::catch_unwind(run) {
        Ok(Ok(status)) => status,
        Ok(Err(e)) => {
            eprintln!("Pulse session failed: {e}");
            RUNTIME_ERROR
        }
        Err(_) => RUNTIME_ERROR,
    }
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
