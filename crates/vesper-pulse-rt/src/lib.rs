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

use serde_json::{Value, json};
use std::{
    fs::File,
    io::{self, Write},
    rc::Rc,
};
use vesper_fiber_abi::abi::{OutputShape, OutputSlot, SessionOutputs, WORD_BYTES};
#[cfg(test)]
use vesper_fiber_abi::evidence;
use vesper_fiber_abi::{
    Fiber, FiberConfig, abi, escrow,
    evidence::{EvidenceRegistry, EvidenceVector, Installation},
    fiber,
    fiber::EntryFn,
};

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

fn fields(slots: &[OutputSlot], bytes: &[u8]) -> Result<Value, String> {
    let mut values = serde_json::Map::new();
    for slot in slots {
        values.insert(slot.name.clone(), value(slot, bytes)?);
    }
    Ok(Value::Object(values))
}

fn value(slot: &OutputSlot, bytes: &[u8]) -> Result<Value, String> {
    let bytes = bytes
        .get(slot.offset as usize..)
        .ok_or("session output out of bounds")?;
    let word = || -> Result<u64, String> {
        let bytes = bytes
            .first_chunk::<WORD_BYTES>()
            .ok_or("truncated session output")?;
        Ok(u64::from_le_bytes(*bytes))
    };
    match &slot.shape {
        OutputShape::Integer { signed, bits } => {
            if !(1..=u64::BITS).contains(bits) {
                return Err("invalid integer width".into());
            }
            let shift = u64::BITS - bits;
            let shifted = word()? << shift;
            Ok(if *signed {
                Value::from((shifted as i64) >> shift)
            } else {
                Value::from(shifted >> shift)
            })
        }
        OutputShape::Bool => Ok(Value::Bool(word()? != 0)),
        OutputShape::Unit => Ok(Value::Null),
        OutputShape::Product(fs) => fields(fs, bytes),
        OutputShape::Enum(vs) => {
            let (name, fs) = vs
                .get(word()? as usize)
                .ok_or("invalid session output tag")?;
            Ok(json!({"variant": name, "fields": fields(fs, bytes)?}))
        }
    }
}

fn finish(done: &pulse::Completed, outputs: Option<&SessionOutputs>) -> Result<i32, String> {
    match done.status {
        abi::exit::COMPLETE => {
            if let Some(slot) = outputs.and_then(|o| o.result.as_ref()) {
                let result = value(slot, &done.data)?;
                writeln!(io::stdout().lock(), "{result}").map_err(|e| e.to_string())?;
                Ok(0)
            } else {
                Ok(done.result as i32)
            }
        }
        abi::exit::FAILED => {
            let index = done.result.checked_sub(1).ok_or("invalid failure index")? as usize;
            let slot = outputs
                .and_then(|o| o.failures.get(index))
                .ok_or("unknown session failure")?;
            let payload = value(slot, &done.data)?;
            Err(format!("Fail[{}] {payload}", slot.name))
        }
        _ => Err("session did not return normally".into()),
    }
}

unsafe fn run_session(
    entry: EntryFn,
    frame_bytes: u32,
    effects: u32,
    reads: u32,
    descriptor: Option<&[u8]>,
) -> i32 {
    let run = || -> Result<i32, String> {
        let outputs = descriptor
            .map(serde_json::from_slice::<SessionOutputs>)
            .transpose()
            .map_err(|e| format!("invalid session output descriptor: {e}"))?;
        let (driver, _) =
            vesper_pulse::select::open_from_env(DRIVER_ENTRIES).map_err(|e| e.to_string())?;
        let handlers: Vec<_> = (1..=effects).map(Installation::parking).collect();
        let evidence = EvidenceVector::install(&mut EvidenceRegistry::new(), &handlers)
            .map_err(|e| e.to_string())?;
        let config = FiberConfig {
            data_bytes: frame_bytes as usize,
            ..Default::default()
        };
        // SAFETY: the linker owns the entry for the entire process. The
        // generated main takes both sizes from the same plan as the entry.
        let fiber = unsafe { Fiber::new(entry, 0, Rc::new(evidence), Rc::new(()), config) }
            .map_err(|e| e.to_string())?;
        let mut runtime = pulse::NativeRuntime::new(driver);
        let file = if reads != 0 { input().ok() } else { None };
        if outputs.as_ref().is_some_and(|o| !o.failures.is_empty()) {
            runtime.spawn_fallible(fiber, file);
        } else {
            runtime.spawn(fiber, file);
        }
        let drained = runtime
            .drain(usize::MAX, true)
            .map_err(|e| e.reason.to_string())?;
        if let Some(error) = drained.failures.into_iter().next() {
            return Err(error);
        }
        match drained.completed.as_slice() {
            [done] => finish(done, outputs.as_ref()),
            _ => Err("session did not return normally".into()),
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
