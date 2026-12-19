//! Checks that depend on the registers and frame pointers Cranelift's
//! allocator picks. The machine-code prototype keeps every value in a stack
//! slot and uses no frame pointers, so its tests in `crates/vesper-fiber-abi`
//! cannot hold these properties.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]

use vesper_fiber_abi::abi::{FiberState, exit};
use vesper_fiber_abi::evidence::EvidenceRegistry;
use vesper_fiber_abi::image::FrameAbi;
use vesper_fiber_abi::unwind::{Stop, unwind};
use vesper_fiber_abi::{Outcome, Parked, Resumption};
use vesper_fiber_codegen::prototype::{self, JitPrototype, OptLevel};

const OPTS: [OptLevel; 2] = [OptLevel::None, OptLevel::Speed];

fn parked(o: Outcome) -> Parked {
    match o {
        Outcome::Parked(k) => k,
        Outcome::Exited(e) => panic!("expected a park, fiber exited: {e:?}"),
    }
}

#[test]
fn suspended_physical_stack_contains_self_pointers() {
    // saved_sp alone cannot relocate a native stack: frame pointers and other
    // saved words in the suspended stack point back into the same stack.
    for opt in OPTS {
        let jit = JitPrototype::new(opt).unwrap();
        let mut registry = EvidenceRegistry::new();
        let (evidence, _) = prototype::pulse_read_evidence(&mut registry).unwrap();
        let k = parked(jit.spawn_pulse_read(1, evidence).unwrap().start());
        let ctx = unsafe { &*k.fiber().context_ptr() };
        assert_eq!(ctx.state, FiberState::Parked as u32);
        let stack = ctx.stack_base..ctx.stack_base + ctx.stack_len;
        assert!(stack.contains(&ctx.saved_sp));
        let self_pointers = k.stack_self_pointers();
        assert!(
            !self_pointers.is_empty(),
            "{opt:?}: expected saved frame pointers into the fiber stack"
        );
        for (at, value) in &self_pointers {
            assert!(stack.contains(at) && stack.contains(value));
        }
    }
}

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
