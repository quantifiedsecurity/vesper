//! Walk across both stacks without ever dereferencing the stale scheduler SP.
#![cfg(vesper_direct_fibers)]
use vesper_fiber_abi::{Fiber, Parked, Resumption, evidence::EvidenceRegistry, unwind::Stop};
use vesper_fiber_codegen::prototype::{self, JitPrototype, OptLevel};

const FRAME_LIMIT: usize = 32;

// These two calls take place in the same activation. The scheduler's
// callers must have identical return addresses across both stack walks.
#[inline(never)]
fn scheduler_boundary(fiber: Fiber) -> (Parked, Vec<u64>) {
    #[cfg(any(windows, target_env = "gnu", target_os = "macos"))]
    let reference = {
        let mut pcs = [std::ptr::null_mut(); FRAME_LIMIT];
        #[cfg(unix)]
        // SAFETY: the array holds FRAME_LIMIT writable pointer slots.
        let count = unsafe { libc::backtrace(pcs.as_mut_ptr(), FRAME_LIMIT as i32) as usize };
        #[cfg(windows)]
        // SAFETY: the array has the declared capacity. The hash is optional.
        let count = unsafe {
            windows_sys::Win32::System::Diagnostics::Debug::RtlCaptureStackBackTrace(
                0,
                FRAME_LIMIT as u32,
                pcs.as_mut_ptr(),
                std::ptr::null_mut(),
            ) as usize
        };
        pcs[..count].iter().map(|&p| p as u64).collect()
    };
    #[cfg(not(any(windows, target_env = "gnu", target_os = "macos")))]
    let reference = Vec::new();
    let parked = fiber.start().parked().unwrap();
    std::hint::black_box((parked, reference))
}

#[inline(never)]
fn start_from_host(fiber: Fiber) -> (Parked, Vec<u64>) {
    std::hint::black_box(scheduler_boundary(fiber))
}

#[test]
fn parked_backtrace_crosses_the_real_switch_once() {
    let jit = JitPrototype::new(OptLevel::Speed).unwrap();
    let table = jit.cfi().clone().with_host().unwrap();
    let evidence = prototype::pulse_read_evidence(&mut EvidenceRegistry::new())
        .unwrap()
        .0;
    let mut fiber = jit.spawn_deep(7, evidence).unwrap();
    fiber.capture_scheduler(true);
    let (parked, reference) = start_from_host(fiber);
    let trace = parked.backtrace(&table, FRAME_LIMIT).unwrap();
    assert_eq!(
        &trace.functions()[..3],
        &[
            prototype::DEEP_LEAF_SYMBOL,
            prototype::DEEP_MID_SYMBOL,
            prototype::DEEP_ENTRY_SYMBOL
        ]
    );
    let local = vesper_fiber_abi::unwind::unwind(
        &parked.stack_image(),
        &parked.register_frame(),
        &table,
        FRAME_LIMIT,
    )
    .unwrap();
    assert!(local.frames.len() > 3, "{local:#?}");
    assert_eq!(local.stop, Stop::End);
    assert!(trace.frames.len() > local.frames.len(), "{trace:#?}");
    assert_eq!(&trace.frames[..local.frames.len()], &local.frames);
    // The first native PC points inside scheduler_boundary, before start.
    // The next pair belongs to start_from_host and this test, including
    // when executable symbols have been stripped.
    if !reference.is_empty() {
        let expected = &reference[1..3];
        let actual: Vec<_> = trace.frames[local.frames.len()..]
            .iter()
            .map(|f| f.pc)
            .collect();
        assert!(
            actual.windows(expected.len()).any(|pcs| pcs == expected),
            "scheduler PCs {actual:x?}, native PCs {reference:x?}"
        );
    }
    assert_eq!(trace.frames[0].vector, parked.register_frame().vector);
    for frame in &trace.frames {
        assert!(frame.sp < frame.cfa);
        assert_eq!(frame.vector.len(), trace.vector.len());
    }
    #[cfg(target_os = "linux")]
    if trace
        .functions()
        .iter()
        .any(|s| !s.starts_with("host+") && s.contains("fiber_main"))
    {
        assert!(
            trace
                .functions()
                .iter()
                .any(|s| s.contains("scheduler_boundary")),
            "{trace:#?}"
        );
    }
    let limited = parked.backtrace(&table, local.frames.len() + 1).unwrap();
    assert_eq!(limited.stop, Stop::FrameLimit);
    assert_eq!(limited.frames, &trace.frames[..limited.frames.len()]);
    let id = parked.request().evidence;
    assert!(
        parked
            .resume(Resumption::value(id, 1))
            .unwrap()
            .exited()
            .unwrap()
            .completed()
    );
}

// SysV x86-64 has no nonvolatile vector registers.
#[cfg(any(target_arch = "aarch64", windows))]
mod saved_vectors {
    use std::{arch::asm, rc::Rc};
    use vesper_fiber_abi::{
        Fiber, FiberConfig, Resumption,
        abi::{EFFECT_ASYNC, FiberContext, OP_YIELD, ParkRequest, exit},
        evidence::{EvidenceRegistry, EvidenceVector, Installation},
        fiber::{EntryFn, vesper_fiber_park},
        unwind::CfiTable,
    };

    const PATTERNS: &[u64] = &[
        0x1111_2222_3333_4400,
        0x5555_6666_7777_8800,
        0x9999_aaaa_bbbb_cc00,
    ];

    #[cfg(target_arch = "aarch64")]
    const REGISTERS: &[&str] = &["d8", "d9", "d10", "d11", "d12", "d13", "d14", "d15"];
    #[cfg(windows)]
    const REGISTERS: &[&str] = &[
        "xmm6", "xmm7", "xmm8", "xmm9", "xmm10", "xmm11", "xmm12", "xmm13", "xmm14", "xmm15",
    ];

    #[cfg(windows)]
    fn pair(bits: u64) -> std::arch::x86_64::__m128i {
        // SAFETY: SSE2 is part of the x64 ABI. Use different halves to
        // detect both truncation and swapped words.
        unsafe { std::arch::x86_64::_mm_set_epi64x(!bits as i64, bits as i64) }
    }

    // Each invocation forces the compiler to save and overwrite every
    // nonvolatile vector register and emit native unwind metadata for it.
    #[inline(never)]
    unsafe extern "C" fn layer(ctx: *mut FiberContext, depth: u64) -> u64 {
        let bits = PATTERNS[depth as usize];
        // SAFETY: the fiber owns the context and has one yield installation.
        // The asm operands declare every modified register to the compiler.
        unsafe {
            if depth == 0 {
                (*ctx).park = ParkRequest {
                    evidence: (*(*(*ctx).evidence).slots).identity,
                    op: OP_YIELD,
                    ..Default::default()
                };
            }
            #[cfg(target_arch = "aarch64")]
            asm!(
                "",
                inout("v8") bits => _,
                inout("v9") bits + 1 => _,
                inout("v10") bits + 2 => _,
                inout("v11") bits + 3 => _,
                inout("v12") bits + 4 => _,
                inout("v13") bits + 5 => _,
                inout("v14") bits + 6 => _,
                inout("v15") bits + 7 => _,
                options(nostack, preserves_flags)
            );
            #[cfg(windows)]
            asm!(
                "",
                inout("xmm6") pair(bits) => _,
                inout("xmm7") pair(bits + 1) => _,
                inout("xmm8") pair(bits + 2) => _,
                inout("xmm9") pair(bits + 3) => _,
                inout("xmm10") pair(bits + 4) => _,
                inout("xmm11") pair(bits + 5) => _,
                inout("xmm12") pair(bits + 6) => _,
                inout("xmm13") pair(bits + 7) => _,
                inout("xmm14") pair(bits + 8) => _,
                inout("xmm15") pair(bits + 9) => _,
                options(nostack, preserves_flags)
            );
            if depth > 0 {
                let next = std::hint::black_box(layer as EntryFn);
                std::hint::black_box(next(ctx, depth - 1))
            } else if vesper_fiber_park(ctx).is_null() {
                exit::ABI_VIOLATION
            } else {
                exit::COMPLETE
            }
        }
    }

    #[test]
    fn every_caller_recovers_its_own_vector_pattern() {
        let table = CfiTable::default().with_host().unwrap();
        let evidence = EvidenceVector::install(
            &mut EvidenceRegistry::new(),
            &[Installation::parking(EFFECT_ASYNC)],
        )
        .unwrap();
        // SAFETY: layer is a static ABI entry, needs no frame data and
        // uses the installed evidence at depth zero.
        let fiber = unsafe {
            Fiber::new(
                layer,
                (PATTERNS.len() - 1) as u64,
                Rc::new(evidence),
                Rc::new(()),
                FiberConfig::default(),
            )
        }
        .unwrap();
        let parked = fiber.start().parked().unwrap();
        let trace = parked.backtrace(&table, PATTERNS.len()).unwrap();
        assert_eq!(trace.frames.len(), PATTERNS.len(), "{trace:#?}");
        for (frame, &pattern) in trace.frames.iter().zip(PATTERNS) {
            for (index, name) in REGISTERS.iter().enumerate() {
                let bits = pattern + index as u64;
                let expected = u128::from(bits);
                #[cfg(windows)]
                let expected = expected | (u128::from(!bits) << u64::BITS);
                assert_eq!(
                    frame.get_vector(name),
                    Some(expected),
                    "{name} in {frame:#?}"
                );
            }
        }
        let id = parked.request().evidence;
        assert!(
            parked
                .resume(Resumption::value(id, 1))
                .unwrap()
                .exited()
                .unwrap()
                .completed()
        );
    }
}
