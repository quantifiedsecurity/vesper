//! Native activation checkpoints on real `vesper-fiber-abi` fibers running
//! Cranelift-generated code (x86_64 Linux here; AArch64 macOS and Linux in
//! CI): capture at a park, restore by re-execution onto a fresh stack,
//! resume to the same result, reject relocation under `SameAddress`, and
//! store checkpoints as Chrono snapshot epochs.

mod checkpoint_support;
use checkpoint_support::{decode, encode};
use vesper_chrono::checkpoint::CHECKPOINT_MAGIC;
use vesper_chrono::{ActivationCheckpoint, CheckpointError, CheckpointLimits, ResumeTag};

#[test]
fn image_round_trips_and_rejects_damage() {
    let c = ActivationCheckpoint {
        fiber_id: 9,
        generation: 4,
        park: vesper_chrono::ParkPoint {
            evidence_depth: 2,
            op: 7,
            flags: 0,
            arg0: 8,
            arg1: 16,
        },
        data_at_park: vec![1, 2, 3, 0],
        data: vec![1, 2, 3, 4],
        stack: Some(vesper_chrono::StackShape {
            anchor: 0x7000_0000,
            words: vec![(0, 64), (8, -8)],
        }),
        journal: vec![vesper_chrono::JournalEntry {
            park: vesper_chrono::ParkPoint {
                evidence_depth: 1,
                op: 1,
                flags: 0,
                arg0: 0,
                arg1: 0,
            },
            data: vec![9; 4],
            tag: ResumeTag::Value,
            value: 0,
        }],
        image: Some(vec![7; 24]),
    };
    let limits = CheckpointLimits::default();
    let bytes = encode(&c);
    assert_eq!(&bytes[..8], &CHECKPOINT_MAGIC);
    assert_eq!(decode(&bytes, &limits).unwrap(), c);
    for i in 0..bytes.len() {
        let mut bad = bytes.clone();
        bad[i] ^= 0x40;
        assert!(decode(&bad, &limits).is_err(), "byte {i}");
    }
    for n in 0..bytes.len() {
        assert!(decode(&bytes[..n], &limits).is_err());
    }
    let tight = CheckpointLimits {
        max_data_bytes: 3,
        ..limits
    };
    assert!(matches!(
        decode(&bytes, &tight),
        Err(CheckpointError::TooLarge { what: "data", .. })
    ));
    assert_eq!(decode(&[0; 64], &limits), Err(CheckpointError::BadMagic));
}

#[cfg(any(
    all(
        target_os = "linux",
        any(target_arch = "x86_64", target_arch = "aarch64")
    ),
    all(target_os = "macos", target_arch = "aarch64"),
    all(target_os = "windows", target_arch = "x86_64")
))]
mod native {
    use super::*;
    use std::rc::Rc;
    use vesper_chrono::checkpoint::{
        RecordedActivation, Step, capture_epoch, checkpoint_from_bundle,
    };
    use vesper_chrono::{
        AddressPolicy, Bundle, BundleKey, BundleLimits, FlightRecorder, RecorderConfig,
        RedactionPolicy, ReplaySession,
    };
    use vesper_fiber_abi::evidence::{EvidenceRegistry, EvidenceVector};
    use vesper_fiber_abi::{Fiber, Resumption};
    use vesper_fiber_codegen::prototype::{self, JitPrototype, OptLevel};

    const ARG: u64 = 17;
    const INBOX: [u8; 8] = [3, 1, 4, 1, 5, 9, 2, 6];

    fn evidence() -> Rc<EvidenceVector> {
        let mut registry = EvidenceRegistry::new();
        prototype::pulse_read_evidence(&mut registry).unwrap().0
    }

    fn fiber(jit: &JitPrototype, arg: u64) -> Fiber {
        jit.spawn_pulse_read(arg, evidence()).unwrap()
    }

    fn parked(s: Step) -> RecordedActivation {
        match s {
            Step::Parked(a) => a,
            Step::Exited(e) => panic!("exited: {e:?}"),
        }
    }

    fn resume_value(a: RecordedActivation, value: u64) -> Step {
        let ev = a.parked().request().evidence;
        a.resume(Resumption::value(ev, value)).unwrap()
    }

    /// Answer park 2 (the read): deliver the inbox, resume with its length.
    fn finish_read(mut a: RecordedActivation) -> u64 {
        assert_eq!(a.parked().request().op, prototype::OP_READ);
        a.data_mut()[prototype::INBOX..prototype::INBOX + 8].copy_from_slice(&INBOX);
        let e = resume_value(a, 8).exited().unwrap();
        assert!(e.completed());
        e.result
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn independent_stack_epochs_across_parks() {
        use vesper_chrono::arena::{WriteTracking, probe_write_tracking};
        let jit = JitPrototype::new(OptLevel::Speed).unwrap();
        let mut a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
        let mut b = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
        let probe = probe_write_tracking()
            .into_iter()
            .find(|p| p.mechanism == WriteTracking::UserfaultfdWriteProtect)
            .unwrap();
        println!("{}", probe.detail);
        if !probe.exercised {
            assert!(a.take_dirty_stack_pages().is_err());
            assert!(b.take_dirty_stack_pages().is_err());
            assert!(a.checkpoint().is_ok());
        } else {
            let page = vesper_fiber_abi::write_watch::page_size();
            let (lo, hi) = a.parked().fiber().stack_range();
            let pages = (hi - lo) as usize / page;
            let first = a.take_dirty_stack_pages().unwrap();
            assert!(first.contains(&(pages - 1)), "{first:?}");
            assert!(first.iter().all(|&p| p < pages));
            assert!(a.take_dirty_stack_pages().unwrap().is_empty());
            assert!(!b.take_dirty_stack_pages().unwrap().is_empty());
        }
        // A rejected resumption returns the same stack and registration.
        let wrong = a.parked().request().evidence.wrapping_add(1);
        let mut a = a
            .resume(Resumption::value(wrong, 0))
            .unwrap_err()
            .activation;
        if probe.exercised {
            assert!(a.take_dirty_stack_pages().unwrap().is_empty());
        }
        let mut a = parked(resume_value(a, 0));
        if probe.exercised {
            assert!(!a.take_dirty_stack_pages().unwrap().is_empty());
            assert!(b.take_dirty_stack_pages().unwrap().is_empty());
        }
        let result = finish_read(a);
        let mut b = parked(resume_value(b, 0));
        if probe.exercised {
            assert!(!b.take_dirty_stack_pages().unwrap().is_empty());
        }
        assert_eq!(finish_read(b), result);
    }

    #[cfg(all(vesper_port, target_os = "linux", target_arch = "x86_64"))]
    #[test]
    fn vesper_stack_watch_matches_rust_across_parks_and_replay() {
        const REQUIRE_WATCH: &str = "VESPER_REQUIRE_UFFD";
        for opt in opts() {
            let jit = JitPrototype::new(opt).unwrap();
            let make = || fiber(&jit, ARG);
            let mut rust = parked(RecordedActivation::start(make()).unwrap());
            let mut port = parked(RecordedActivation::start_vesper(make()).unwrap());
            let available = match (rust.take_dirty_stack_pages(), port.take_dirty_stack_pages()) {
                (Ok(a), Ok(b)) => {
                    assert!(!a.is_empty());
                    assert_eq!(a, b);
                    true
                }
                (Err(a), Err(b)) if std::env::var_os(REQUIRE_WATCH).is_none() => {
                    eprintln!("userfaultfd stack tracking unavailable. Rust {a}, Vesper {b}");
                    false
                }
                result => panic!("required stack watches failed or disagreed: {result:?}"),
            };
            let wrong = port.parked().request().evidence.wrapping_add(1);
            let mut port = port
                .resume(Resumption::value(wrong, 0))
                .unwrap_err()
                .activation;
            let mut rust = parked(resume_value(rust, 0));
            if available {
                assert!(port.take_dirty_stack_pages().unwrap().is_empty());
            }
            let mut port = parked(resume_value(port, 0));
            let checkpoint = port.checkpoint().unwrap();
            let mut replay = checkpoint
                .restore_vesper(make(), AddressPolicy::Reexecuted)
                .unwrap()
                .activation;
            if available {
                let resumed = rust.take_dirty_stack_pages().unwrap();
                assert!(!resumed.is_empty());
                assert_eq!(port.take_dirty_stack_pages().unwrap(), resumed);
                assert!(!replay.take_dirty_stack_pages().unwrap().is_empty());
                assert!(replay.take_dirty_stack_pages().unwrap().is_empty());
            } else {
                assert!(port.take_dirty_stack_pages().is_err());
                assert!(replay.take_dirty_stack_pages().is_err());
            }
            let expected = finish_read(rust);
            assert_eq!(finish_read(port), expected);
            assert_eq!(finish_read(replay), expected);
        }
    }

    fn opts() -> [OptLevel; 2] {
        [OptLevel::None, OptLevel::Speed]
    }

    #[test]
    fn restore_by_reexecution_resumes_to_the_same_result() {
        for opt in opts() {
            let jit = JitPrototype::new(opt).unwrap();
            let expected = prototype::expected_pulse_read(ARG, 1001, &INBOX);

            // Live run, checkpointing at both parks.
            let a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
            assert_eq!(a.parked().request().op, prototype::OP_YIELD);
            let c1 = checkpoint_support::round_trip(a.checkpoint().unwrap());
            let a = parked(resume_value(a, 0));
            let c2 = checkpoint_support::round_trip(a.checkpoint().unwrap());
            assert_eq!(c2.journal.len(), 1);
            assert!(
                c2.stack.is_some(),
                "{opt:?}: no self-pointing stack word to locate the stack by"
            );

            // The original is still live, so a fresh stack is elsewhere:
            // a same-address restore is rejected as a relocation.
            let err = c2
                .restore(fiber(&jit, ARG), AddressPolicy::SameAddress)
                .unwrap_err();
            assert!(matches!(err, CheckpointError::Relocated { .. }), "{err:?}");

            // Re-execution onto a fresh stack, then resume: same result.
            let r = c2
                .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                .unwrap();
            assert_ne!(r.stack_displacement, 0);
            assert_eq!(r.activation.checkpoint().unwrap().data, c2.data);
            assert_eq!(
                finish_read(r.activation),
                expected,
                "{opt:?} restore at park 2"
            );

            // From the first park, replaying both answers.
            let r = c1
                .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                .unwrap();
            assert_eq!(finish_read(parked(resume_value(r.activation, 0))), expected);

            // The live activation finishes to the same result too.
            assert_eq!(finish_read(a), expected, "{opt:?} live");
        }
    }

    #[test]
    fn vesper_replay_rejects_divergence_and_resumes_the_rebuilt_park() {
        for opt in opts() {
            let jit = JitPrototype::new(opt).unwrap();
            let a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
            let mut a = parked(resume_value(a, 0));
            a.data_mut()[prototype::INBOX..prototype::INBOX + INBOX.len()].copy_from_slice(&INBOX);
            let c = checkpoint_support::round_trip(a.checkpoint().unwrap());
            let rejection = |wrong: &ActivationCheckpoint| {
                let reference = wrong
                    .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                    .unwrap_err();
                let observed = wrong
                    .restore_vesper(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                    .unwrap_err();
                assert_eq!(observed, reference);
            };

            let mut changed = c.clone();
            changed.journal[0].park.arg1 ^= 1;
            rejection(&changed);
            let mut changed = c.clone();
            changed.journal[0].data.push(1);
            rejection(&changed);
            let mut changed = c.clone();
            changed.generation ^= 1;
            rejection(&changed);
            let mut changed = c.clone();
            changed.data_at_park[0] ^= 1;
            rejection(&changed);
            let mut changed = c.clone();
            changed.stack.as_mut().unwrap().words.clear();
            rejection(&changed);

            // The captured activation remains live, forcing stack relocation.
            assert!(matches!(
                c.restore_vesper(fiber(&jit, ARG), AddressPolicy::SameAddress),
                Err(CheckpointError::Relocated { .. })
            ));
            let rebuilt = c
                .restore_vesper(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                .unwrap();
            assert_ne!(rebuilt.stack_displacement, 0);
            assert_eq!(rebuilt.activation.parked().data(), a.parked().data());
            let observed = resume_value(rebuilt.activation, INBOX.len() as u64)
                .exited()
                .unwrap();
            let live = resume_value(a, INBOX.len() as u64).exited().unwrap();
            assert_eq!(observed.result, live.result);
            assert!(observed.completed());
        }
    }

    #[test]
    fn divergent_or_unsuitable_restores_are_rejected() {
        let jit = JitPrototype::new(OptLevel::Speed).unwrap();
        let a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
        let a = parked(resume_value(a, 0));
        let c = checkpoint_support::round_trip(a.checkpoint().unwrap());

        // The journal names a different park than the code reaches.
        let mut wrong = c.clone();
        wrong.journal[0].park.op ^= 0xff;
        assert!(matches!(
            wrong.restore(fiber(&jit, ARG), AddressPolicy::Reexecuted),
            Err(CheckpointError::Diverged { park_index: 0, .. })
        ));
        // A checkpoint that claims a different data frame.
        let mut wrong = c.clone();
        wrong.data_at_park[0] ^= 1;
        assert_eq!(
            wrong
                .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                .unwrap_err(),
            CheckpointError::Mismatch("data frame")
        );
        // A journal longer than the run: the fiber exits first.
        let mut wrong = c.clone();
        for _ in 0..2 {
            let mut e = wrong.journal[0].clone();
            e.park = c.park;
            e.value = 8;
            wrong.journal.push(e);
        }
        assert!(matches!(
            wrong.restore(fiber(&jit, ARG), AddressPolicy::Reexecuted),
            Err(CheckpointError::ExitedEarly { park_index: 2, .. })
        ));
        // An evidence depth the fresh vector does not have.
        let mut wrong = c.clone();
        wrong.journal[0].park.evidence_depth = 9;
        assert!(
            wrong
                .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
                .is_err()
        );
        // Limitation: the entry argument lives in registers and non-pointer
        // stack words, which the public API does not expose, so restoring
        // onto a fiber with a different argument is NOT detected; it then
        // resumes to a different result. Callers must supply the same code
        // and argument.
        let r = c
            .restore(fiber(&jit, ARG + 1), AddressPolicy::Reexecuted)
            .unwrap();
        assert_ne!(
            finish_read(r.activation),
            prototype::expected_pulse_read(ARG, 1001, &INBOX)
        );
        // The original is unaffected by every failed restore.
        assert_eq!(
            finish_read(a),
            prototype::expected_pulse_read(ARG, 1001, &INBOX)
        );
    }

    /// A completion delivered at the captured park, before the checkpoint,
    /// is restored too (review regression, PR #280).
    #[test]
    fn deliveries_made_at_the_captured_park_are_restored() {
        let jit = JitPrototype::new(OptLevel::Speed).unwrap();
        let a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
        let mut a = parked(resume_value(a, 0));
        a.data_mut()[prototype::INBOX..prototype::INBOX + 8].copy_from_slice(&INBOX);
        let c = checkpoint_support::round_trip(a.checkpoint().unwrap());
        assert_ne!(c.data, c.data_at_park);
        let r = c
            .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
            .unwrap();
        // Resume without delivering again: the restored frame holds the inbox.
        let restored = resume_value(r.activation, 8).exited().unwrap().result;
        let live = resume_value(a, 8).exited().unwrap().result;
        assert_eq!(restored, live);
        assert_eq!(live, prototype::expected_pulse_read(ARG, 1001, &INBOX));
    }

    /// Record the run in a flight log, store the park-2 checkpoint as a
    /// snapshot epoch, seal and reopen the bundle, restore from the epoch and
    /// replay the recorded suffix: the result equals the live run.
    #[test]
    fn checkpoint_epoch_plus_recorded_suffix_equals_live_run() {
        const EFFECT_ASYNC: u16 = 1;
        const EFFECT_NET: u16 = 2;
        let jit = JitPrototype::new(OptLevel::Speed).unwrap();
        let mut rec = FlightRecorder::new(RecorderConfig {
            snapshot_image_bytes: 4096,
            ..RecorderConfig::small()
        })
        .unwrap();
        let a = parked(RecordedActivation::start(fiber(&jit, ARG)).unwrap());
        let id = a.parked().fiber_id();
        rec.record_effect(id, 10, EFFECT_ASYNC, 0, &0u64.to_le_bytes())
            .unwrap();
        let mut a = parked(resume_value(a, 0));
        let epoch = capture_epoch(
            &mut rec,
            20,
            &checkpoint_support::round_trip(a.checkpoint().unwrap()),
        )
        .unwrap();
        let mut payload = 8u64.to_le_bytes().to_vec();
        payload.extend_from_slice(&INBOX);
        rec.record_effect(id, 30, EFFECT_NET, 0, &payload).unwrap();
        a.data_mut()[prototype::INBOX..prototype::INBOX + 8].copy_from_slice(&INBOX);
        let live = resume_value(a, 8).exited().unwrap().result;

        let key = BundleKey::new([5; 32]);
        let bytes = Bundle::export(&rec, &RedactionPolicy::new(), b"", &key).unwrap();
        let session = ReplaySession::open_bundle(&bytes, &key, &BundleLimits::default()).unwrap();
        let (start, c) =
            checkpoint_from_bundle(session.bundle(), epoch, &CheckpointLimits::default()).unwrap();
        let mut r = c
            .restore(fiber(&jit, ARG), AddressPolicy::Reexecuted)
            .unwrap()
            .activation;
        let mut result = None;
        for ev in session.bundle().events().filter(|e| e.lamport_seq > start) {
            assert_eq!(ev.effect_id, EFFECT_NET);
            let value = u64::from_le_bytes(ev.payload[..8].try_into().unwrap());
            r.data_mut()[prototype::INBOX..prototype::INBOX + 8].copy_from_slice(&ev.payload[8..]);
            match resume_value(r, value) {
                Step::Exited(e) => {
                    result = Some(e.result);
                    break;
                }
                Step::Parked(next) => r = next,
            }
        }
        assert_eq!(result, Some(live));
        assert_eq!(
            checkpoint_from_bundle(session.bundle(), epoch + 7, &CheckpointLimits::default())
                .unwrap_err(),
            CheckpointError::NoSuchEpoch(epoch + 7)
        );
        let _ = session.close();
    }
}
