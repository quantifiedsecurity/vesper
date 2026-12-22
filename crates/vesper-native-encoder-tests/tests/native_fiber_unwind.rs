//! Walk the physical stack of a real suspended fiber through three
//! machine-code frames. The only host import is the runtime's frame-free park
//! entry.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]

use vesper_fiber_abi::{
    FiberConfig, Resumption,
    abi::{OP_READ, OP_YIELD, ResumeKind, exit},
    data::POISON,
    image::FiberImage,
    stack::FiberStack,
    switch::SWITCH_FRAME_BYTES,
    unwind::{Stop, UnwindError, unwind},
};
use vesper_native_encoder_tests::fiber::*;

#[test]
fn a_fixed_stack_image_keeps_the_live_trace_and_parked_code_alive() {
    const PROBES: usize = 16;
    const FRAME_LIMIT: usize = 2;
    let prototype = Prototype::load();
    let code = prototype.code_liveness();
    let config = FiberConfig {
        data_bytes: DATA_BYTES,
        ..Default::default()
    };
    let too_small = FiberConfig {
        data_bytes: DATA_BYTES - 1,
        ..config
    };
    assert!(matches!(prototype.spawn_with(ENTRY, 9, too_small),
        Err(error) if error.kind() == std::io::ErrorKind::InvalidInput));
    let occupied = FiberStack::new(config.stack_size).unwrap();
    let collision = FiberConfig {
        fixed_stack_base: Some(occupied.reservation_base()),
        ..config
    };
    assert!(matches!(prototype.spawn_with(ENTRY, 9, collision),
        Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists));
    let fiber = (0..PROBES)
        .find_map(|_| {
            let placement = config.at_free_fixed_base().unwrap();
            match prototype.spawn_with(ENTRY, 9, placement) {
                Ok(fiber) => Some(fiber),
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => None,
                Err(error) => panic!("fixed stack spawn failed: {error}"),
            }
        })
        .expect("could not retain a fixed-address stack");
    let parked = fiber.start().parked().unwrap();
    let image = FiberImage::decode(&parked.image().unwrap().encode()).unwrap();
    let mut stack = parked.stack_image();
    let registers = parked.register_frame();
    let live = unwind(&stack, &registers, &prototype.cfi, NAMES.len()).unwrap();
    let decoded = unwind(
        image.stack(),
        &image.register_frame().unwrap(),
        &prototype.cfi,
        NAMES.len(),
    )
    .unwrap();
    assert_eq!(live, decoded);
    let limited = unwind(&stack, &registers, &prototype.cfi, FRAME_LIMIT).unwrap();
    assert_eq!(limited.frames.len(), FRAME_LIMIT);
    assert_eq!(limited.stop, Stop::FrameLimit);
    stack.bytes.truncate(SWITCH_FRAME_BYTES + WORD);
    stack.top = stack.saved_sp + stack.bytes.len() as u64;
    assert!(matches!(
        unwind(&stack, &registers, &prototype.cfi, NAMES.len()),
        Err(UnwindError::Unreadable { .. } | UnwindError::BadCfa { .. })
    ));
    drop(prototype);
    assert!(code.upgrade().is_some());
    let token = parked.request().evidence;
    let done = parked
        .resume(Resumption::value(token, 11))
        .unwrap()
        .exited()
        .unwrap();
    assert_eq!((done.status, done.result), (exit::COMPLETE, 22));
    assert!(code.upgrade().is_none());
}

#[test]
fn pulse_read_preserves_stack_places_and_observes_only_delivered_bytes() {
    let prototype = Prototype::load();
    for (arg, n) in [(42, 0), (13, READ_LEN), (u64::MAX, 3), (0, u64::MAX)] {
        let fiber = prototype.spawn(PULSE, arg);
        let first = fiber.evidence().identity(INNER).unwrap();
        let net = fiber.evidence().identity(NET).unwrap();
        let mut parked = fiber.start().parked().unwrap();
        assert_eq!(
            (parked.request().evidence, parked.request().op),
            (first, OP_YIELD)
        );
        parked.relocate_data();
        let mut read = parked
            .resume(Resumption::value(first, 0))
            .unwrap()
            .parked()
            .unwrap();
        let request = read.request();
        assert_eq!(
            (request.evidence, request.op, request.arg0, request.arg1),
            (net, OP_READ, READ_LEN, INBOX as u64)
        );
        let bytes = &mut read.data_mut()[INBOX..][..CAPACITY];
        for (i, byte) in bytes.iter_mut().enumerate() {
            *byte = (i + 1) as u8;
        }
        let sum: u64 = bytes.iter().take(n as usize).copied().map(u64::from).sum();
        read.relocate_data();
        let done = read
            .resume(Resumption::value(net, n))
            .unwrap()
            .exited()
            .unwrap();
        let scalar = arg.wrapping_mul(3).wrapping_add(1);
        let aggregate = arg.wrapping_add(100 + 0x5a5a - 7 + 5);
        let expected = scalar
            .wrapping_add(aggregate)
            .wrapping_add(sum + CLOCK_BASE + 1 + 6000);
        assert_eq!((done.status, done.result), (exit::COMPLETE, expected));
        assert_eq!(done.word(COUNTER), 111);
        assert_eq!((done.parks, done.data_relocations), (2, 2));
    }
}

#[test]
fn suspended_sh7_call_chain_unwinds_and_resumes() {
    const ARG: u64 = 11;
    const ANSWER: u64 = 42;
    const FIRST: u64 = 571;
    const SECOND: u64 = 731;
    const FRAMES: usize = LEAF - ENTRY + 1;
    const REQUEST_ARG: u64 = ARG + (FRAMES - 1) as u64;
    let prototype = Prototype::load();
    let table = &prototype.cfi;
    let mut fiber = prototype.spawn(ENTRY, ARG);
    let identity = fiber.evidence().identity(INNER).unwrap();
    for (word, value) in [(ENTRY_SECRET, FIRST), (MID_SECRET, SECOND)] {
        fiber.data_mut()[word * WORD..][..WORD].copy_from_slice(&value.to_le_bytes());
    }
    let mut parked = fiber.start().parked().unwrap();
    let request = parked.request();
    assert_eq!(request.evidence, identity);
    assert_eq!(
        (request.op, request.arg0, request.arg1),
        (OP_YIELD, REQUEST_ARG, REQUEST_ARG)
    );
    let stack = parked.stack_image();
    let trace = unwind(&stack, &parked.register_frame(), table, FRAMES + 1).unwrap();
    assert_eq!(trace.functions(), [NAMES[LEAF], NAMES[MID], NAMES[ENTRY]]);
    assert!(matches!(trace.stop, Stop::NoCfi { .. }));
    for (frame, word) in trace.frames.iter().zip(
        parked
            .data()
            .as_chunks::<WORD>()
            .0
            .iter()
            .step_by(FRAME_WORDS)
            .take(FRAMES)
            .rev(),
    ) {
        assert_eq!(frame.sp, u64::from_le_bytes(*word));
        assert!(frame.sp < frame.cfa && frame.cfa <= stack.top);
    }
    for pair in trace.frames.windows(2) {
        assert_eq!(pair[0].cfa, pair[1].sp);
    }
    for (frame, secret) in trace.frames[1..].iter().zip([SECOND, FIRST]) {
        assert!(
            frame.registers.iter().any(|&(_, value)| value == secret),
            "{} registers: {:?}",
            frame.function,
            frame.registers
        );
    }
    parked.relocate_data();
    // The caller's live values must survive in registers or spill slots.
    parked.data_mut()[ENTRY_SECRET * WORD..].fill(0);
    let done = parked
        .resume(Resumption::value(request.evidence, ANSWER))
        .unwrap()
        .exited()
        .unwrap();
    assert_eq!(done.status, exit::COMPLETE);
    assert_eq!(done.result, ANSWER + REQUEST_ARG + FIRST + SECOND);
}

#[test]
fn deep_errors_and_cancellation_propagate_through_every_frame() {
    let prototype = Prototype::load();
    for cancel in [false, true] {
        let fiber = prototype.spawn(ENTRY, 77);
        let token = fiber.evidence().identity(INNER).unwrap();
        let parked = fiber.start().parked().unwrap();
        let signal = if cancel {
            Resumption::cancelled(token)
        } else {
            Resumption::error(token, 21)
        };
        let done = parked.resume(signal).unwrap().exited().unwrap();
        assert_eq!((done.status, done.result), (exit::FAILED, 0));
    }
}

#[test]
fn nested_evidence_uses_the_correct_depth_and_relocated_data() {
    let prototype = Prototype::load();
    let fiber = prototype.spawn(NESTED, 19);
    let outer = fiber.evidence().identity(OUTER).unwrap();
    let inner = fiber.evidence().identity(INNER).unwrap();
    assert_ne!(inner, outer);
    let mut first = fiber.start().parked().unwrap();
    let request = first.request();
    assert_eq!(
        (request.op, request.evidence, request.arg0, request.arg1),
        (OP_ASK, inner, 19, 19)
    );
    first.relocate_data();
    let mut second = first
        .resume(Resumption::value(inner, 31))
        .unwrap()
        .parked()
        .unwrap();
    assert_eq!(second.request().evidence, outer);
    second.relocate_data();
    let done = second
        .resume(Resumption::value(outer, 44))
        .unwrap()
        .exited()
        .unwrap();
    assert_eq!((done.status, done.result), (exit::COMPLETE, 31044));
    assert_eq!((done.word(NESTED_INNER), done.word(NESTED_OUTER)), (31, 44));
    assert_eq!((done.parks, done.data_relocations), (2, 2));
}

#[test]
fn negative_control_detects_stale_base_after_park() {
    let prototype = Prototype::load();
    for relocate in [false, true] {
        let mut parked = prototype.spawn(STALE, 0).start().parked().unwrap();
        let token = parked.request().evidence;
        parked.data_mut()[..WORD].copy_from_slice(&73u64.to_le_bytes());
        if relocate {
            parked.relocate_data();
        }
        let done = parked
            .resume(Resumption::value(token, 1))
            .unwrap()
            .exited()
            .unwrap();
        assert_eq!(done.word(COUNTER), 73);
        assert_eq!(done.result, if relocate { POISON } else { 73 });
    }
}

#[test]
fn cleanup_parks_again_on_cancellation_and_unwinds_at_both_sites() {
    use ResumeKind::{Cancelled, Error, Value};
    const CODE: u64 = 53;
    let prototype = Prototype::load();
    let table = &prototype.cfi;
    for (signals, status, result, note) in [
        (&[Value][..], exit::COMPLETE, 11, 0),
        (&[Error], exit::FAILED, CODE, CODE),
        (
            &[Cancelled, Value],
            exit::CANCELLED,
            1 + CLEANUP_DONE,
            CANCEL_NOTE,
        ),
        (
            &[Cancelled, Cancelled],
            exit::CANCELLED,
            1,
            CANCEL_TWICE_NOTE,
        ),
        (&[Cancelled, Error], exit::FAILED, CODE, CODE),
    ] {
        let fiber = prototype.spawn(CLEANUP, 0);
        let token = fiber.evidence().identity(INNER).unwrap();
        let mut outcome = fiber.start();
        for &kind in signals {
            let signal = match kind {
                Value => Resumption::value(token, 87),
                Error => Resumption::error(token, CODE),
                Cancelled => Resumption::cancelled(token),
            };
            let mut parked = outcome.parked().unwrap();
            assert_eq!(parked.request().op, OP_YIELD);
            assert_eq!(parked.request().evidence, signal.evidence);
            let trace = unwind(
                &parked.stack_image(),
                &parked.register_frame(),
                table,
                NAMES.len(),
            )
            .unwrap();
            assert_eq!(trace.functions(), [NAMES[CLEANUP]]);
            parked.relocate_data();
            outcome = parked.resume(signal).unwrap();
        }
        let done = outcome.exited().unwrap();
        assert_eq!(
            (done.status, done.result, done.word(EXIT_NOTE)),
            (status, result, note)
        );
        assert_eq!(done.parks, signals.len() as u64);
        assert_eq!(done.data_relocations, done.parks);
    }
}
