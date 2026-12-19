//! Compare the Cranelift JIT prototype against the independent machine-code
//! fiber prototype. Both exercise the real park/resume assembly and the runtime
//! unwinder.
#![cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]

use std::{hint::black_box, time::Instant};
use vesper_fiber_abi::{
    Fiber, Resumption,
    abi::{OP_READ, ResumeKind},
    evidence::EvidenceRegistry,
    fiber::{Outcome, Parked},
    unwind::{CfiTable, Stop, unwind},
};
use vesper_fiber_codegen::prototype::{self, JitPrototype, OptLevel};
use vesper_native_encoder_tests::fiber::{
    CAPACITY, CLEANUP, ENTRY, ENTRY_SECRET, FRAME_WORDS, INBOX, MID_SECRET, NAMES, NESTED, PULSE,
    Prototype, STALE, WORD,
};

fn reference(jit: &JitPrototype, id: usize, arg: u64) -> Fiber {
    let mut registry = EvidenceRegistry::new();
    if id == NESTED {
        return jit
            .spawn_nested(arg, prototype::nested_evidence(&mut registry).unwrap())
            .unwrap();
    }
    let (evidence, _) = prototype::pulse_read_evidence(&mut registry).unwrap();
    match id {
        ENTRY => jit.spawn_deep(arg, evidence),
        PULSE => jit.spawn_pulse_read(arg, evidence),
        CLEANUP => jit.spawn_cancel_repark(evidence),
        STALE => jit.spawn_stale_base(evidence),
        _ => unreachable!(),
    }
    .unwrap()
}

#[derive(Debug)]
struct Case {
    id: usize,
    arg: u64,
    replies: [ResumeKind; 2],
    relocate: bool,
}

fn trace(parked: &Parked, table: &CfiTable, deep: bool) -> Vec<String> {
    let trace = unwind(
        &parked.stack_image(),
        &parked.register_frame(),
        table,
        NAMES.len(),
    )
    .unwrap();
    assert!(matches!(trace.stop, Stop::NoCfi { .. }));
    if deep {
        // Validate physical register values against the executing frames
        // independently, since each allocator chooses its own layout.
        const FP: &str = if cfg!(target_arch = "aarch64") {
            "x29"
        } else {
            "rbp"
        };
        let words = parked.data().as_chunks::<WORD>().0;
        for (frame, pair) in trace
            .frames
            .iter()
            .rev()
            .zip(words.as_chunks::<FRAME_WORDS>().0)
        {
            assert_eq!(frame.sp, u64::from_le_bytes(pair[0]));
            assert_eq!(frame.get(FP), Some(u64::from_le_bytes(pair[1])));
        }
    }
    trace.functions().into_iter().map(str::to_owned).collect()
}

fn compare(jit: &JitPrototype, port: &Prototype, case: &Case) {
    let mut oracle = reference(jit, case.id, case.arg);
    let mut candidate = port.spawn(case.id, case.arg);
    let deep = case.id == ENTRY;
    if deep {
        for fiber in [&mut oracle, &mut candidate] {
            for (word, value) in [(ENTRY_SECRET, 1561u64), (MID_SECRET, 33127u64)] {
                fiber.data_mut()[word * WORD..][..WORD].copy_from_slice(&value.to_le_bytes());
            }
        }
    }
    // Handler identities are process-unique. Compare the lexical slots
    // selected by each program, then answer using that fiber's own token.
    let identities = |f: &Fiber| {
        f.evidence()
            .slots()
            .iter()
            .map(|s| s.identity)
            .collect::<Vec<_>>()
    };
    let left = identities(&oracle);
    let right = identities(&candidate);
    let mut pair = (oracle.start(), candidate.start());
    let mut parks = 0;
    loop {
        match pair {
            (Outcome::Exited(a), Outcome::Exited(b)) => {
                assert_eq!(
                    (a.status, a.result, a.parks, a.data_relocations),
                    (b.status, b.result, b.parks, b.data_relocations),
                    "{case:?}"
                );
                if !deep {
                    assert_eq!(a.data, b.data, "{case:?}");
                }
                return;
            }
            (Outcome::Parked(mut a), Outcome::Parked(mut b)) => {
                let ra = a.request();
                let rb = b.request();
                assert_eq!(
                    (ra.op, ra.arg0, ra.arg1, ra.flags),
                    (rb.op, rb.arg0, rb.arg1, rb.flags),
                    "{case:?}"
                );
                assert_eq!(
                    left.iter().position(|&id| id == ra.evidence).unwrap(),
                    right.iter().position(|&id| id == rb.evidence).unwrap(),
                    "{case:?}"
                );
                assert_eq!(
                    trace(&a, jit.cfi(), deep),
                    trace(&b, &port.cfi, deep),
                    "{case:?}"
                );
                if case.relocate {
                    a.relocate_data();
                    b.relocate_data();
                }
                if ra.op == OP_READ {
                    for p in [&mut a, &mut b] {
                        for (n, byte) in p.data_mut()[INBOX..][..CAPACITY].iter_mut().enumerate() {
                            *byte = (n + 10) as u8;
                        }
                    }
                }
                let resume = |token| match case.replies[parks] {
                    ResumeKind::Value => Resumption::value(token, case.arg.rotate_left(3)),
                    ResumeKind::Error => Resumption::error(token, 73),
                    ResumeKind::Cancelled => Resumption::cancelled(token),
                };
                pair = (
                    a.resume(resume(ra.evidence)).unwrap(),
                    b.resume(resume(rb.evidence)).unwrap(),
                );
                parks += 1;
            }
            _ => panic!("park/exit mismatch for {case:?}"),
        }
    }
}

const ENTRIES: [usize; 5] = [PULSE, ENTRY, NESTED, CLEANUP, STALE];
const ARGS: [u64; 6] = [0, 1, 13, 77, u64::MAX - 1, u64::MAX];

#[test]
fn fiber_park_resume_and_unwind_match_cranelift() {
    let port = Prototype::load();
    let mut checked = 0;
    let kinds = [ResumeKind::Value, ResumeKind::Cancelled, ResumeKind::Error];
    for opt in [OptLevel::None, OptLevel::Speed] {
        let jit = JitPrototype::new(opt).unwrap();
        for id in ENTRIES {
            for arg in ARGS {
                for relocate in [false, true] {
                    for first in kinds {
                        for second in kinds {
                            compare(
                                &jit,
                                &port,
                                &Case {
                                    id,
                                    arg,
                                    replies: [first, second],
                                    relocate,
                                },
                            );
                            checked += 1;
                        }
                    }
                }
            }
        }
    }
    println!("Compared {checked} fiber pairs");
}

// Run with cargo test -p vesper-fiber-codegen --test sh7 --release
// -- --ignored --nocapture --test-threads=1. Report timings separately
// from correctness. Each epoch combines the two samples in each arm.
fn abba(label: &str, mut a: impl FnMut() -> u128, mut b: impl FnMut() -> u128) {
    const EPOCHS: usize = 15;
    black_box((a(), b()));
    let mut reference = Vec::new();
    let mut candidate = Vec::new();
    let mut ratios = Vec::new();
    for _ in 0..EPOCHS {
        let a1 = a();
        let b1 = b();
        let b2 = b();
        let a2 = a();
        reference.push((a1 + a2) / 2);
        candidate.push((b1 + b2) / 2);
        ratios.push((b1 + b2) as f64 / (a1 + a2) as f64);
    }
    reference.sort_unstable();
    candidate.sort_unstable();
    ratios.sort_unstable_by(f64::total_cmp);
    let median = EPOCHS / 2;
    println!(
        "{label} ({EPOCHS} ABBA epochs), baseline {} ns, SH7 {} ns, median paired ratio {:.3}x",
        reference[median], candidate[median], ratios[median]
    );
}

fn build<T>(create: impl FnOnce() -> T) -> u128 {
    let start = Instant::now();
    let prototype = black_box(create());
    let elapsed = start.elapsed();
    drop(prototype);
    elapsed.as_nanos()
}

fn execute(spawn: impl Fn(usize, u64) -> Fiber) -> u128 {
    // Allocate stacks and install handlers outside the timed region.
    let mut fibers = Vec::new();
    for id in ENTRIES {
        for arg in ARGS {
            fibers.push(spawn(id, arg));
        }
    }
    let start = Instant::now();
    for fiber in fibers {
        let mut outcome = fiber.start();
        while let Outcome::Parked(parked) = outcome {
            let token = parked.request().evidence;
            outcome = parked.resume(Resumption::value(token, 7)).unwrap();
        }
        black_box(outcome.exited().unwrap());
    }
    start.elapsed().as_nanos()
}

#[test]
#[ignore = "manual timing; correctness runs separately"]
fn fiber_abba() {
    let reference_build = || JitPrototype::new(OptLevel::Speed).unwrap();
    abba(
        "Build and load all entries",
        || build(reference_build),
        || build(Prototype::load),
    );
    let a = reference_build();
    let b = Prototype::load();
    abba(
        "Execute one batch including stack release",
        || execute(|id, arg| reference(&a, id, arg)),
        || execute(|id, arg| b.spawn(id, arg)),
    );
}
