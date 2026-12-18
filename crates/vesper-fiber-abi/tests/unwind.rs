//! Register unwinding below the saved switch frame through DWARF CFI: a
//! parked fiber three generated frames deep (`deep_entry` -> `deep_mid` ->
//! `deep_leaf` -> park) is walked with the JIT's `.eh_frame`, and every
//! recovered stack and frame pointer is checked against the value the frame
//! itself recorded at its call site. Runs on every direct-fiber target.
#![cfg(vesper_direct_fibers)]
use std::rc::Rc;
use vesper_fiber_abi::abi::exit;
use vesper_fiber_abi::evidence::{EvidenceRegistry, EvidenceVector};
use vesper_fiber_abi::image::{FiberImage, FrameAbi};
use vesper_fiber_abi::unwind::{Stop, UnwindError, unwind};
use vesper_fiber_abi::{Fiber, Parked, Resumption};
use vesper_fiber_codegen::prototype::{
    self, DEEP_ENTRY_SECRET, DEEP_ENTRY_SYMBOL, DEEP_ENTRY_WORDS, DEEP_LEAF_SYMBOL,
    DEEP_LEAF_WORDS, DEEP_MID_SECRET, DEEP_MID_SYMBOL, DEEP_MID_WORDS, JitPrototype, OptLevel,
};

const FP: &str = if cfg!(target_arch = "aarch64") {
    "x29"
} else {
    "rbp"
};

fn evidence() -> Rc<EvidenceVector> {
    let mut registry = EvidenceRegistry::new();
    prototype::pulse_read_evidence(&mut registry).unwrap().0
}

fn word(k: &Parked, index: usize) -> u64 {
    u64::from_le_bytes(k.data()[index * 8..index * 8 + 8].try_into().unwrap())
}

const ENTRY_SECRET: u64 = 0x5ec0_0000_e1e1_0001;
const MID_SECRET: u64 = 0x5ec0_0000_d1d1_0002;

/// Fill in the deep fixture's secrets and park it.
fn park_deep(mut fiber: Fiber) -> Parked {
    let data = fiber.data_mut();
    data[DEEP_ENTRY_SECRET * 8..][..8].copy_from_slice(&ENTRY_SECRET.to_le_bytes());
    data[DEEP_MID_SECRET * 8..][..8].copy_from_slice(&MID_SECRET.to_le_bytes());
    fiber.start().parked().unwrap()
}

#[test]
fn parked_fiber_unwinds_through_every_generated_frame() {
    for opt in [OptLevel::None, OptLevel::Speed] {
        let jit = JitPrototype::new(opt).unwrap();
        let k = park_deep(jit.spawn_deep(7, evidence()).unwrap());
        let stack = k.stack_image();
        let frame = k.register_frame();
        // The park entry has no frame: the switch returns straight into the
        // leaf's call site.
        assert_eq!(
            jit.cfi()
                .function_at(frame.return_address - 1)
                .map(|f| f.name.as_str()),
            Some(DEEP_LEAF_SYMBOL),
            "{opt:?}"
        );
        let bt = unwind(&stack, &frame, jit.cfi(), 16).unwrap();
        assert_eq!(
            bt.functions(),
            vec![DEEP_LEAF_SYMBOL, DEEP_MID_SYMBOL, DEEP_ENTRY_SYMBOL],
            "{opt:?}: {bt:#?}"
        );
        // The entry was called by the host's fiber_main, which has no CFI
        // in the table.
        let Stop::NoCfi { pc } = bt.stop else {
            panic!("{opt:?}: {:?}", bt.stop)
        };
        assert!(jit.cfi().function_at(pc - 1).is_none());
        for (f, words) in bt
            .frames
            .iter()
            .zip([DEEP_LEAF_WORDS, DEEP_MID_WORDS, DEEP_ENTRY_WORDS])
        {
            assert_eq!(
                f.sp,
                word(&k, words),
                "{opt:?} {}: stack pointer",
                f.function
            );
            assert_eq!(
                f.get(FP),
                Some(word(&k, words + 1)),
                "{opt:?} {}: frame pointer",
                f.function
            );
            assert!(f.sp < f.cfa && f.cfa <= stack.top);
            // Each frame's pc is a return address inside its own code.
            assert_eq!(
                jit.cfi().function_at(f.pc - 1).map(|c| c.name.as_str()),
                Some(f.function.as_str())
            );
        }
        // A value loaded before a call and used after it must survive the
        // call in a callee-saved register; the unwinder recovers it in the
        // caller's frame from the callee's save slots.
        for (f, secret) in bt.frames[1..].iter().zip([MID_SECRET, ENTRY_SECRET]) {
            assert!(
                f.registers.iter().any(|(_, v)| *v == secret),
                "{opt:?} {}: {:x?}",
                f.function,
                f.registers
            );
        }
        // Frames nest: each caller's stack pointer is the callee's CFA.
        for w in bt.frames.windows(2) {
            assert_eq!(w[0].cfa, w[1].sp);
        }
        // The unwinder also reports the switch frame's vector registers.
        match frame.abi {
            FrameAbi::Aarch64 => assert_eq!(bt.vector.len(), 8),
            FrameAbi::WindowsX64 => assert_eq!(bt.vector.len(), 10),
            FrameAbi::SysVX86_64 => assert!(bt.vector.is_empty()),
        }
        // The fiber still resumes to the right result.
        let id = k.request().evidence;
        let e = k
            .resume(Resumption::value(id, 1000))
            .unwrap()
            .exited()
            .unwrap();
        assert_eq!(e.status, exit::COMPLETE);
        assert_eq!(
            e.result,
            prototype::expected_deep(7, 1000, ENTRY_SECRET, MID_SECRET),
            "{opt:?}"
        );
    }
}

#[test]
fn an_encoded_image_unwinds_like_the_live_fiber_and_limits_hold() {
    let jit = JitPrototype::new(OptLevel::Speed).unwrap();
    // Prepare the evidence before probing: a probe releases its mapping.
    let evidence = evidence();
    // Images need a fixed-address stack.
    let config = vesper_fiber_abi::FiberConfig {
        data_bytes: prototype::DEEP_DATA_BYTES,
        ..Default::default()
    };
    // Exercise a real collision before the successful image/unwind path.
    // This mapping stays live; no spawned fiber uses floating placement.
    let occupied = vesper_fiber_abi::stack::FiberStack::new(config.stack_size).unwrap();
    let mut spawned = None;
    let mut collisions = 0;
    for attempt in 0..16 {
        let candidate = if attempt == 0 {
            vesper_fiber_abi::FiberConfig {
                fixed_stack_base: Some(occupied.reservation_base()),
                ..config
            }
        } else {
            // Another thread can claim a released probe before the fixed
            // spawn. Only that collision justifies a fresh probe/retry.
            config.at_free_fixed_base().unwrap()
        };
        match jit.spawn_deep_with(3, Rc::clone(&evidence), candidate) {
            Ok(fiber) => {
                spawned = Some(fiber);
                break;
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                collisions += 1;
            }
            Err(error) => panic!("fixed deep fixture: {error}"),
        }
    }
    assert!(collisions > 0, "the occupied first candidate must collide");
    let k = park_deep(spawned.expect("no stable fixed stack after 16 attempts"));
    let live = unwind(&k.stack_image(), &k.register_frame(), jit.cfi(), 16).unwrap();
    let image = FiberImage::decode(&k.image().unwrap().encode()).unwrap();
    let decoded = unwind(
        image.stack(),
        &image.register_frame().unwrap(),
        jit.cfi(),
        16,
    )
    .unwrap();
    assert_eq!(live, decoded);

    let limited = unwind(&k.stack_image(), &k.register_frame(), jit.cfi(), 2).unwrap();
    assert_eq!(limited.frames.len(), 2);
    assert_eq!(limited.stop, Stop::FrameLimit);

    // A truncated stack image stops with a typed error, never reads past it.
    let mut short = k.stack_image();
    let keep = short
        .bytes
        .len()
        .min(vesper_fiber_abi::switch::SWITCH_FRAME_BYTES + 8);
    short.bytes.truncate(keep);
    short.top = short.saved_sp + keep as u64;
    match unwind(&short, &k.register_frame(), jit.cfi(), 16) {
        Err(UnwindError::Unreadable { .. }) | Err(UnwindError::BadCfa { .. }) => {}
        other => panic!("{other:?}"),
    }
    // A table without the generated code stops at frame 0.
    let empty = vesper_fiber_abi::unwind::CfiTable::default();
    let none = unwind(&k.stack_image(), &k.register_frame(), &empty, 16).unwrap();
    assert!(none.frames.is_empty());
    assert!(matches!(none.stop, Stop::NoCfi { .. }));
    let id = k.request().evidence;
    let e = k
        .resume(Resumption::value(id, 5))
        .unwrap()
        .exited()
        .unwrap();
    assert_eq!(
        e.result,
        prototype::expected_deep(3, 5, ENTRY_SECRET, MID_SECRET)
    );
}

#[test]
fn prototype_entries_unwind_to_their_entry_frame() {
    let jit = JitPrototype::new(OptLevel::Speed).unwrap();
    let k = jit
        .spawn_pulse_read(1, evidence())
        .unwrap()
        .start()
        .parked()
        .unwrap();
    let bt = unwind(&k.stack_image(), &k.register_frame(), jit.cfi(), 16).unwrap();
    assert_eq!(bt.functions(), vec![prototype::PULSE_READ_SYMBOL]);
    assert!(matches!(bt.stop, Stop::NoCfi { .. }));
    drop(k);
}

// Both parks share the nested entry frame. Its evidence and any answer
// that is live through the next call must occupy independent saved words.
// These are Cranelift allocations for the prototype, not ABI requirements.
#[test]
fn nested_evidence_survives_unwind_and_relocation() {
    use vesper_fiber_abi::{ResumeError, abi::WORD_BYTES, switch::SWITCH_FRAME_BYTES};

    const ARG: u64 = u64::MAX;
    const FIRST: u64 = 0x8000_0000_0000_0001;
    const SECOND: u64 = 0xf000_0000_0000_0002;
    const WALK_TO_HOST: usize = 2;
    let (inner_reg, outer_reg, answer_reg) = match FrameAbi::HOST {
        FrameAbi::SysVX86_64 => ("rbx", "r13", "r12"),
        FrameAbi::Aarch64 => ("x24", "x25", "x24"),
        FrameAbi::WindowsX64 => ("rdi", "r12", "rdi"),
    };
    let mut registry = EvidenceRegistry::new();
    for opt in [OptLevel::None, OptLevel::Speed] {
        let jit = JitPrototype::new(opt).unwrap();
        let old = prototype::nested_evidence(&mut registry).unwrap();
        let (removed_outer, removed_inner) = prototype::nested_identities(&old);
        drop(old);
        let current = prototype::nested_evidence(&mut registry).unwrap();
        let (outer, inner) = prototype::nested_identities(&current);
        let check = |mut k: Parked, id, reg, wrong: [u64; 2]| {
            assert_eq!(k.request().evidence, id);
            assert_eq!((k.request().arg0, k.request().arg1), (ARG, ARG));
            let stack = k.stack_image();
            let saved = stack.register_frame().unwrap();
            let trace = unwind(&stack, &saved, jit.cfi(), WALK_TO_HOST).unwrap();
            assert_eq!(trace.functions(), [prototype::NESTED_SYMBOL]);
            let frame = &trace.frames[0];
            assert_eq!(saved.get(reg), Some(id));
            assert_eq!(frame.get(reg), Some(id));
            assert_eq!(frame.sp, stack.saved_sp + SWITCH_FRAME_BYTES as u64);
            assert_eq!(frame.pc, saved.return_address);
            let Stop::NoCfi { pc } = trace.stop else {
                panic!("unexpected unwind stop: {:?}", trace.stop)
            };
            assert_eq!(stack.word_at(frame.cfa - WORD_BYTES as u64), Some(pc));
            if id == outer {
                assert_ne!(answer_reg, reg);
                assert_eq!(frame.get(answer_reg), Some(FIRST));
            }
            k.relocate_data();
            for offered in wrong {
                let rejected = k.resume(Resumption::value(offered, 0)).unwrap_err();
                assert_eq!(
                    rejected.error,
                    ResumeError::WrongEvidence {
                        parked: id,
                        offered
                    }
                );
                k = rejected.continuation;
                assert_eq!(k.stack_image(), stack);
            }
            (k, frame.pc, frame.cfa)
        };
        let k = jit
            .spawn_nested(ARG, current)
            .unwrap()
            .start()
            .parked()
            .unwrap();
        let (k, pc, cfa) = check(k, inner, inner_reg, [outer, removed_inner]);
        let k = k
            .resume(Resumption::value(inner, FIRST))
            .unwrap()
            .parked()
            .unwrap();
        let (k, pc2, cfa2) = check(k, outer, outer_reg, [inner, removed_outer]);
        assert_ne!(pc, pc2);
        assert_eq!(cfa, cfa2);
        let e = k
            .resume(Resumption::value(outer, SECOND))
            .unwrap()
            .exited()
            .unwrap();
        assert_eq!(e.status, exit::COMPLETE);
        assert_eq!(e.word(prototype::NESTED_INNER / WORD_BYTES), FIRST);
        assert_eq!(e.word(prototype::NESTED_OUTER / WORD_BYTES), SECOND);
        assert_eq!(e.result, 0xf000_0000_0000_03ea);
    }
}
