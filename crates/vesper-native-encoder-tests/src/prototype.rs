//! Data-frame layout, evidence shapes and expected results shared by the
//! park/resume prototypes: the machine-code prototype in [`crate::fiber`]
//! and the Cranelift JIT prototype of the oracle workspace
//! (`tools/cranelift-oracles/fiber-codegen`). Both entries use these byte
//! offsets for the data frame:
//! * `0`: `counter: i64`, a mutable place updated before and after each park.
//! * `8`: `exit_note: i64`, written on the error/cancellation edges.
//! * `16..32`: `inbox: [u8; 16]`, filled by the resumer while parked (I/O).
//! * `32`, `40`: nested-evidence answers.
use std::rc::Rc;
use vesper_fiber_abi::abi::EvidenceId;
use vesper_fiber_abi::evidence::{EvidenceError, EvidenceRegistry, EvidenceVector, Installation};

pub const EFFECT_CLOCK: u32 = 1;
pub const EFFECT_NET: u32 = 3;
pub const EFFECT_ASK: u32 = 4;

pub const OP_NOW: u32 = 1;
pub use vesper_fiber_abi::abi::{EFFECT_ASYNC, OP_READ, OP_YIELD};
pub const OP_ASK: u32 = 4;

pub const PULSE_READ_SYMBOL: &str = "vesper_proto_pulse_read";
pub const NESTED_SYMBOL: &str = "vesper_proto_nested";
/// Deliberately invalid fixture: keeps the entry data base live across a park.
pub const STALE_BASE_SYMBOL: &str = "vesper_proto_stale_base";
/// Lifecycle fixture whose cancellation edge parks again (awaits cleanup).
pub const CANCEL_REPARK_SYMBOL: &str = "vesper_proto_cancel_repark";
/// Deep-call fixture (JIT only): `deep_entry` calls `deep_mid` calls
/// `deep_leaf`, which parks on `Async::yield_now`.
pub const DEEP_ENTRY_SYMBOL: &str = "vesper_proto_deep_entry";
pub const DEEP_MID_SYMBOL: &str = "vesper_proto_deep_mid";
pub const DEEP_LEAF_SYMBOL: &str = "vesper_proto_deep_leaf";
/// Data-frame words where each deep frame records `(stack pointer, frame
/// pointer)` at its call site, before the park: entry at words 0–1, mid at
/// 2–3, leaf at 4–5 (the data frame is not read after the park).
pub const DEEP_ENTRY_WORDS: usize = 0;
pub const DEEP_MID_WORDS: usize = 2;
pub const DEEP_LEAF_WORDS: usize = 4;
/// Data-frame words the creator fills before start: `deep_entry` and
/// `deep_mid` each load one before their call and add it to the result
/// after it, so the value must survive the call in a callee-saved register
/// or a spill slot (a load cannot be rematerialised across a call).
pub const DEEP_ENTRY_SECRET: usize = 6;
pub const DEEP_MID_SECRET: usize = 7;
/// Data frame of the deep fixture.
pub const DEEP_DATA_BYTES: usize = 64;
/// Result of the deep fixture spawned with `arg` and the two secrets and
/// resumed with `value`.
pub fn expected_deep(arg: u64, value: u64, entry_secret: u64, mid_secret: u64) -> u64 {
    value
        .wrapping_add(arg.wrapping_add(2))
        .wrapping_add(mid_secret)
        .wrapping_add(entry_secret)
}

pub const COUNTER: usize = 0;
pub const EXIT_NOTE: usize = 8;
pub const INBOX: usize = 16;
pub const INBOX_LEN: u64 = 16;
pub const READ_LEN: u64 = 8;
pub const NESTED_INNER: usize = 32;
pub const NESTED_OUTER: usize = 40;
pub const DATA_BYTES: usize = 48;
/// Written to `exit_note` by the cancellation edge.
pub const CANCEL_NOTE: u64 = 0xCA9CE1;
/// Written to `exit_note` by `cancel_repark` when its cleanup park is itself
/// cancelled (abortive cleanup).
pub const CANCEL_TWICE_NOTE: u64 = 0xCA9CE2;
/// Added to `counter` by `cancel_repark` when its cleanup park completes.
pub const CLEANUP_DONE: u64 = 1000;

/// Evidence depth requirements of each entry (outermost first).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Requirements {
    pub effects: &'static [u32],
}
pub const PULSE_READ_EVIDENCE: Requirements = Requirements {
    effects: &[EFFECT_CLOCK, EFFECT_ASYNC, EFFECT_NET],
};
pub const NESTED_EVIDENCE: Requirements = Requirements {
    effects: &[EFFECT_ASK, EFFECT_ASK],
};

impl Requirements {
    /// Check a vector against the static depths generated code will load.
    pub fn check(&self, vector: &EvidenceVector) -> Result<(), String> {
        let slots = vector.slots();
        if slots.len() < self.effects.len() {
            return Err(format!(
                "entry needs {} evidence slots, vector has {}",
                self.effects.len(),
                slots.len()
            ));
        }
        for (depth, effect) in self.effects.iter().enumerate() {
            let slot = &slots[depth];
            if slot.effect != *effect || slot.depth as usize != depth {
                return Err(format!("evidence slot {depth} is not effect {effect}"));
            }
            if *effect == EFFECT_CLOCK && slot.handler_fn.is_none() {
                return Err("Clock evidence must be tail-resumptive".into());
            }
            if *effect != EFFECT_CLOCK && slot.handler_fn.is_some() {
                return Err(format!("evidence slot {depth} must park"));
            }
        }
        Ok(())
    }
}

/// Expected `pulse_read` result for `arg`, a tail-resumptive clock answer
/// `now`, and the bytes delivered into the inbox.
pub fn expected_pulse_read(arg: u64, now: u64, inbox: &[u8]) -> u64 {
    let scalar = arg.wrapping_mul(3).wrapping_add(1);
    let aggregate = arg
        .wrapping_add(100)
        .wrapping_add(0x5a5a)
        .wrapping_sub(7)
        .wrapping_add(5);
    let bytes: u64 = inbox.iter().map(|b| u64::from(*b)).sum();
    // The stack-resident mutable place starts at 5; the clock handler adds 1.
    scalar
        .wrapping_add(aggregate)
        .wrapping_add(bytes)
        .wrapping_add(now)
        .wrapping_add(6 * 1000)
}
/// Final value of the `counter` place after a successful `pulse_read`.
pub const PULSE_READ_COUNTER: u64 = 111;

/// Tail-resumptive Clock handler: `*state += 1`, `*(arg as *mut i64) += 1`,
/// returns `1000 + *state`.
///
/// # Safety
/// `state` must point to a `u64`; `arg` must be the address of an `i64`.
pub unsafe extern "C" fn clock_handler(state: *mut u8, op: u32, arg: u64) -> u64 {
    if op != OP_NOW {
        return u64::MAX;
    }
    // SAFETY: guaranteed by the caller contract above.
    unsafe {
        let calls = state.cast::<u64>();
        *calls += 1;
        let place = arg as *mut i64;
        *place += 1;
        1000 + *calls
    }
}

/// Evidence vector for `pulse_read`, owning its Clock state.
pub fn pulse_read_evidence(
    registry: &mut EvidenceRegistry,
) -> Result<(Rc<EvidenceVector>, *const u64), EvidenceError> {
    let mut calls = Box::new(0u64);
    let state: *mut u64 = &mut *calls;
    let mut vector = EvidenceVector::install(
        registry,
        &[
            // SAFETY: `state` points to the boxed u64 that `keep_alive`
            // below hands to the vector, so it lives as long as the vector;
            // `clock_handler` accepts any op and the generated code passes
            // the address of its stack-resident i64 place as `arg`.
            unsafe { Installation::direct(EFFECT_CLOCK, clock_handler, state.cast()) },
            Installation::parking(EFFECT_ASYNC),
            Installation::parking(EFFECT_NET),
        ],
    )?;
    vector.keep_alive(calls);
    Ok((Rc::new(vector), state))
}

pub fn nested_evidence(
    registry: &mut EvidenceRegistry,
) -> Result<Rc<EvidenceVector>, EvidenceError> {
    Ok(Rc::new(EvidenceVector::install(
        registry,
        &[
            Installation::parking(EFFECT_ASK),
            Installation::parking(EFFECT_ASK),
        ],
    )?))
}

/// Identities of the outer and inner `Ask` handlers.
pub fn nested_identities(vector: &EvidenceVector) -> (EvidenceId, EvidenceId) {
    (vector.identity(0).unwrap(), vector.identity(1).unwrap())
}
