//! Byte-image activation checkpoints (§31.1 item 2) on real
//! `vesper-fiber-abi` fibers with fixed stack addresses: restore without
//! re-execution, detect a different entry argument or code, survive a
//! snapshot-epoch round trip, and keep decoding version-1 images.

mod checkpoint_support;
use checkpoint_support::{decode, encode};
use vesper_chrono::checkpoint::{CHECKPOINT_MAGIC, CHECKPOINT_VERSION_1};
use vesper_chrono::{ActivationCheckpoint, CheckpointError, CheckpointLimits, ParkPoint};

#[test]
fn version_one_images_still_decode_without_a_byte_image() {
    let c = ActivationCheckpoint {
        fiber_id: 3,
        generation: 2,
        park: ParkPoint {
            evidence_depth: 1,
            op: 2,
            flags: 0,
            arg0: 0,
            arg1: 0,
        },
        data_at_park: vec![1; 8],
        data: vec![2; 8],
        stack: None,
        journal: vec![],
        image: None,
    };
    let v2 = encode(&c);
    // A version-1 body is the version-2 body without the image flag byte.
    let mut v1 = v2[..v2.len() - 32 - 1].to_vec();
    v1[8..10].copy_from_slice(&CHECKPOINT_VERSION_1.to_le_bytes());
    let digest = blake3::hash(&v1);
    v1.extend_from_slice(digest.as_bytes());
    assert_eq!(&v1[..8], &CHECKPOINT_MAGIC);
    let limits = CheckpointLimits::default();
    assert_eq!(decode(&v1, &limits).unwrap(), c);
    assert_eq!(decode(&v2, &limits).unwrap(), c);
    let tight = CheckpointLimits {
        max_image_bytes: 3,
        ..limits
    };
    let with_image = ActivationCheckpoint {
        image: Some(vec![0; 4]),
        ..c
    };
    assert!(matches!(
        decode(&encode(&with_image), &tight),
        Err(CheckpointError::TooLarge { what: "image", .. })
    ));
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
        RedactionPolicy,
    };
    use vesper_fiber_abi::evidence::{EvidenceRegistry, EvidenceVector};
    use vesper_fiber_abi::{Fiber, FiberConfig, ImageError, Resumption};
    use vesper_native_encoder_tests::{fiber::Prototype, prototype};

    /// Fixed-address tests free a reservation and then map the same range
    /// again; serialize them so another test's mapping cannot take it in
    /// between.
    static FIXED: std::sync::Mutex<()> = std::sync::Mutex::new(());
    fn serial() -> std::sync::MutexGuard<'static, ()> {
        FIXED.lock().unwrap_or_else(|e| e.into_inner())
    }

    const ARG: u64 = 17;
    const INBOX: [u8; 8] = [3, 1, 4, 1, 5, 9, 2, 6];

    fn evidence() -> (Rc<EvidenceVector>, *const u64) {
        let mut registry = EvidenceRegistry::new();
        prototype::pulse_read_evidence(&mut registry).unwrap()
    }

    fn fixed() -> FiberConfig {
        FiberConfig {
            data_bytes: prototype::DATA_BYTES,
            ..Default::default()
        }
        .at_free_fixed_base()
        .unwrap()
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

    fn finish_read(mut a: RecordedActivation) -> u64 {
        assert_eq!(a.parked().request().op, prototype::OP_READ);
        a.data_mut()[prototype::INBOX..prototype::INBOX + 8].copy_from_slice(&INBOX);
        let e = resume_value(a, 8).exited().unwrap();
        assert!(e.completed());
        e.result
    }

    // Each restore consumes its template. Reuse the address to detect a
    // leaked reservation on either the decoded or the installed error path.
    fn refusal(c: &ActivationCheckpoint, template: impl Fn() -> Fiber) -> CheckpointError {
        let expected = c.restore_image(template()).unwrap_err();
        #[cfg(vesper_watch)]
        assert_eq!(c.restore_image_vesper(template()).unwrap_err(), expected);
        expected
    }

    #[test]
    fn byte_image_restore_needs_no_re_execution() {
        let _serial = serial();
        let proto = Prototype::load();
        let (ev, clock) = evidence();
        let config = fixed();
        let spawn = |arg| {
            proto
                .spawn_pulse_read_with(arg, ev.clone(), config)
                .unwrap()
        };
        let expected = prototype::expected_pulse_read(ARG, 1001, &INBOX);

        let mut a = parked(RecordedActivation::start(spawn(ARG)).unwrap());
        let tracking = a.take_dirty_stack_pages().is_ok();
        let c1 = checkpoint_support::round_trip(a.checkpoint().unwrap());
        assert!(c1.image.is_some());
        let a = parked(resume_value(a, 0));
        let c2 = checkpoint_support::round_trip(a.checkpoint().unwrap());
        assert!(c2.image.is_some());
        assert_eq!(finish_read(a), expected, "live");
        assert_eq!(unsafe { *clock }, 1);

        // From park 2 and from park 1: same result, and the
        // tail-resumptive Clock handler never runs again.
        let r = c2.restore_image(spawn(ARG)).unwrap();
        assert_eq!(r.stack_displacement, 0);
        assert_eq!(r.activation.journal(), c2.journal.as_slice());
        assert_eq!(r.activation.checkpoint().unwrap().data, c2.data);
        assert_eq!(finish_read(r.activation), expected, "image park 2");
        let mut r = c1.restore_image(spawn(ARG)).unwrap();
        if tracking {
            assert!(r.activation.take_dirty_stack_pages().unwrap().is_empty());
        }
        let mut resumed = parked(resume_value(r.activation, 0));
        if tracking {
            assert!(!resumed.take_dirty_stack_pages().unwrap().is_empty());
        }
        assert_eq!(finish_read(resumed), expected);
        #[cfg(vesper_watch)]
        {
            let mut restored = c1.restore_image_vesper(spawn(ARG)).unwrap().activation;
            if tracking {
                assert!(restored.take_dirty_stack_pages().unwrap().is_empty());
            } else {
                assert!(restored.take_dirty_stack_pages().is_err());
            }
            let mut resumed = parked(resume_value(restored, 0));
            if tracking {
                assert!(!resumed.take_dirty_stack_pages().unwrap().is_empty());
            }
            assert_eq!(finish_read(resumed), expected);
        }
        assert_eq!(unsafe { *clock }, 1, "a direct handler re-ran");

        // Re-execution of the same checkpoint does run it again, which
        // is the difference byte images remove.
        let r = c2.restore(spawn(ARG), AddressPolicy::Reexecuted).unwrap();
        assert_eq!(unsafe { *clock }, 2);
        assert_ne!(finish_read(r.activation), expected);
    }

    #[test]
    fn a_different_argument_or_code_is_detected() {
        let _serial = serial();
        let proto = Prototype::load();
        // Map everything else first: a linked prototype created after the live
        // fiber exits could land in its released range.
        let other = Prototype::load();
        let (ev, _) = evidence();
        let config = fixed();
        let a = parked(
            RecordedActivation::start(
                proto
                    .spawn_pulse_read_with(ARG, ev.clone(), config)
                    .unwrap(),
            )
            .unwrap(),
        );
        let a = parked(resume_value(a, 0));
        let c = checkpoint_support::round_trip(a.checkpoint().unwrap());
        let expected = finish_read(a);

        let err = refusal(&c, || {
            proto
                .spawn_pulse_read_with(ARG + 1, ev.clone(), config)
                .unwrap()
        });
        assert_eq!(
            err,
            CheckpointError::Image(ImageError::ArgumentMismatch {
                captured: ARG,
                template: ARG + 1
            })
        );
        let err = refusal(&c, || {
            other
                .spawn_pulse_read_with(ARG, ev.clone(), config)
                .unwrap()
        });
        assert!(
            matches!(
                err,
                CheckpointError::Image(ImageError::EntryMismatch { .. })
            ),
            "{err:?}"
        );
        let mut registry = EvidenceRegistry::new();
        let nested = prototype::nested_evidence(&mut registry).unwrap();
        let err = refusal(&c, || {
            proto
                .spawn_nested_with(ARG, nested.clone(), config)
                .unwrap()
        });
        assert!(
            matches!(
                err,
                CheckpointError::Image(ImageError::EntryMismatch { .. })
            ),
            "{err:?}"
        );
        let (other_ev, _) = evidence();
        let err = refusal(&c, || {
            proto
                .spawn_pulse_read_with(ARG, other_ev.clone(), config)
                .unwrap()
        });
        assert_eq!(err, CheckpointError::Image(ImageError::EvidenceMismatch));
        // Hold the captured range so that the other base is elsewhere.
        let holder = proto
            .spawn_pulse_read_with(ARG, ev.clone(), config)
            .unwrap();
        let elsewhere = fixed();
        drop(holder);
        let err = refusal(&c, || {
            proto
                .spawn_pulse_read_with(ARG, ev.clone(), elsewhere)
                .unwrap()
        });
        assert!(
            matches!(
                err,
                CheckpointError::Image(ImageError::AddressMismatch { .. })
            ),
            "{err:?}"
        );

        // A tampered image inside an otherwise well-formed checkpoint.
        let mut bad = c.clone();
        let image = bad.image.as_mut().unwrap();
        let mid = image.len() / 2;
        image[mid] ^= 1;
        let err = refusal(&bad, || {
            proto
                .spawn_pulse_read_with(ARG, ev.clone(), config)
                .unwrap()
        });
        assert_eq!(err, CheckpointError::Image(ImageError::BadSeal));
        // An image of another park.
        let mut swapped = c.clone();
        swapped.generation += 2;
        let err = refusal(&swapped, || {
            proto
                .spawn_pulse_read_with(ARG, ev.clone(), config)
                .unwrap()
        });
        assert_eq!(err, CheckpointError::ImageMismatch("generation"));

        // The matching template still restores.
        let r = c
            .restore_image(
                proto
                    .spawn_pulse_read_with(ARG, ev.clone(), config)
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(finish_read(r.activation), expected);

        // A fiber without a fixed address has no image.
        let floating = FiberConfig {
            fixed_stack_base: None,
            ..config
        };
        // (The template is mapped first: the floating stack could otherwise
        // take the released fixed range.)
        let template = proto
            .spawn_pulse_read_with(ARG, ev.clone(), config)
            .unwrap();
        let a = parked(
            RecordedActivation::start(
                proto
                    .spawn_pulse_read_with(ARG, ev.clone(), floating)
                    .unwrap(),
            )
            .unwrap(),
        );
        let c = checkpoint_support::round_trip(a.checkpoint().unwrap());
        assert_eq!(c.image, None);
        let err = c.restore_image(template).unwrap_err();
        assert_eq!(err, CheckpointError::NoImage);
        drop(a);
    }

    #[test]
    fn image_rejections_preserve_first_error_and_release_the_fixed_stack() {
        let _serial = serial();
        let proto = Prototype::load();
        let (ev, clock) = evidence();
        let config = fixed();
        let spawn = |arg| {
            proto
                .spawn_pulse_read_with(arg, ev.clone(), config)
                .unwrap()
        };
        let first = parked(RecordedActivation::start(spawn(ARG)).unwrap());
        let mut live = parked(resume_value(first, 0));
        live.data_mut()[prototype::INBOX] ^= 1;
        let saved = checkpoint_support::round_trip(live.checkpoint().unwrap());
        assert_ne!(saved.data_at_park, saved.data);
        let expected = finish_read(live);

        // Decoding precedes identity, generation and delivered-frame checks.
        // The native template is installed only after all three succeed.
        let mut broken = saved.clone();
        broken.fiber_id ^= 1;
        broken.generation ^= 1;
        broken.data[prototype::INBOX] ^= 1;
        broken.park.op ^= 1;
        let wrong_arg = || spawn(ARG + 1);
        let intact = broken.image.take().unwrap();
        assert_eq!(refusal(&broken, wrong_arg), CheckpointError::NoImage);
        broken.image = Some(vec![]);
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::Image(ImageError::Truncated)
        );
        broken.image = Some(intact.clone());
        broken.image.as_mut().unwrap()[0] ^= 1;
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::Image(ImageError::BadMagic)
        );
        broken.image = Some(intact);
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::ImageMismatch("fiber id")
        );
        broken.fiber_id = saved.fiber_id;
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::ImageMismatch("generation")
        );
        broken.generation = saved.generation;
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::ImageMismatch("data frame")
        );
        broken.data = saved.data.clone();
        for offset in 0..saved.data.len() {
            broken.data[offset] ^= 1;
            assert_eq!(
                refusal(&broken, wrong_arg),
                CheckpointError::ImageMismatch("data frame"),
                "changed byte {offset}"
            );
            broken.data[offset] ^= 1;
        }
        for len in 0..saved.data.len() {
            broken.data = saved.data[..len].to_vec();
            assert_eq!(
                refusal(&broken, wrong_arg),
                CheckpointError::ImageMismatch("data frame"),
                "truncated to {len} bytes"
            );
        }
        broken.data = saved.data.clone();
        broken.data.push(0);
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::ImageMismatch("data frame")
        );
        broken.data.pop();
        assert_eq!(
            refusal(&broken, wrong_arg),
            CheckpointError::Image(ImageError::ArgumentMismatch {
                captured: ARG,
                template: ARG + 1,
            })
        );

        let template = |layout| {
            proto
                .spawn_pulse_read_with(ARG, ev.clone(), layout)
                .unwrap()
        };
        let larger_frame = FiberConfig {
            data_bytes: config.data_bytes + 1,
            ..config
        };
        assert_eq!(
            refusal(&broken, || template(larger_frame)),
            CheckpointError::Image(ImageError::DataSize {
                captured: config.data_bytes,
                template: larger_frame
                    .data_bytes
                    .next_multiple_of(vesper_fiber_abi::abi::WORD_BYTES),
            })
        );
        let shorter_stack = FiberConfig {
            stack_size: config.stack_size / 2,
            ..config
        };
        assert!(matches!(
            refusal(&broken, || template(shorter_stack)),
            CheckpointError::Image(ImageError::StackSize { .. })
        ));
        let floating = FiberConfig {
            fixed_stack_base: None,
            ..config
        };
        assert_eq!(
            refusal(&broken, || template(floating)),
            CheckpointError::Image(ImageError::NotFixedAddress)
        );

        // Each park mismatch is detected after installation and must cancel
        // the continuation before a new template can reuse its reservation.
        let p = saved.park;
        for changed in [
            ParkPoint {
                evidence_depth: p.evidence_depth ^ 1,
                ..p
            },
            ParkPoint { op: p.op ^ 1, ..p },
            ParkPoint {
                flags: p.flags ^ 1,
                ..p
            },
            ParkPoint { arg0: !p.arg0, ..p },
            ParkPoint { arg1: !p.arg1, ..p },
        ] {
            broken.park = changed;
            assert_eq!(
                refusal(&broken, || spawn(ARG)),
                CheckpointError::ImageMismatch("park")
            );
        }
        #[cfg(vesper_watch)]
        {
            let restored = saved.restore_image_vesper(spawn(ARG)).unwrap();
            assert_eq!(restored.stack_displacement, 0);
            assert_eq!(restored.activation.journal(), saved.journal);
            assert_eq!(restored.activation.checkpoint().unwrap().data, saved.data);
            assert_eq!(finish_read(restored.activation), expected);
        }
        assert_eq!(
            finish_read(saved.restore_image(spawn(ARG)).unwrap().activation),
            expected
        );
        assert_eq!(unsafe { *clock }, 1);
    }

    #[test]
    #[cfg(vesper_watch)]
    #[ignore = "ABBA timing of fixed-address restoration with live stack watches"]
    fn abba_image_restore() {
        use vesper_bench::{BenchCase, Invocation, RunConfig, run_abba};
        use vesper_chrono::checkpoint::Restored;

        type Restore = fn(&ActivationCheckpoint, Fiber) -> Result<Restored, CheckpointError>;
        struct Arm<'a> {
            spawn: &'a dyn Fn() -> Fiber,
            image: &'a ActivationCheckpoint,
            restore: Restore,
            expected: u64,
        }
        impl BenchCase for Arm<'_> {
            type Input = Fiber;
            type Output = Restored;
            type Error = CheckpointError;

            fn setup(&mut self, _: Invocation) -> Result<Fiber, CheckpointError> {
                Ok((self.spawn)())
            }

            fn run(&mut self, template: Fiber) -> Result<Restored, CheckpointError> {
                (self.restore)(self.image, template)
            }

            fn teardown(&mut self, mut result: Restored) -> Result<(), CheckpointError> {
                assert_eq!(result.stack_displacement, 0);
                assert!(
                    result
                        .activation
                        .take_dirty_stack_pages()
                        .unwrap()
                        .is_empty()
                );
                assert_eq!(finish_read(result.activation), self.expected);
                Ok(())
            }
        }

        let _serial = serial();
        let proto = Prototype::load();
        let (ev, clock) = evidence();
        let config = fixed();
        let spawn = || {
            proto
                .spawn_pulse_read_with(ARG, ev.clone(), config)
                .unwrap()
        };
        let first = parked(RecordedActivation::start(spawn()).unwrap());
        let live = parked(resume_value(first, 0));
        let image = checkpoint_support::round_trip(live.checkpoint().unwrap());
        let expected = finish_read(live);
        let arm = |restore| Arm {
            spawn: &spawn,
            image: &image,
            restore,
            expected,
        };
        let config = RunConfig {
            epochs: 30,
            warmup_epochs: 2,
            // All templates must occupy the same fixed address.
            operations_per_window: 1,
            max_total_calls: 1_000,
            max_elapsed_nanos: 600_000_000_000,
            layout_seed: 1,
        };
        let report = run_abba(
            config,
            &mut arm(ActivationCheckpoint::restore_image),
            &mut arm(ActivationCheckpoint::restore_image_vesper),
        )
        .unwrap();
        assert_eq!(unsafe { *clock }, 1);
        let samples = report
            .pairs()
            .iter()
            .map(|pair| format!("{}:{}", pair.baseline_total(), pair.candidate_total()))
            .collect::<Vec<_>>();
        println!("flip-gate pairs image_restore {}", samples.join(" "));
    }

    #[test]
    fn image_checkpoints_survive_a_snapshot_epoch_round_trip() {
        let _serial = serial();
        let proto = Prototype::load();
        // Large allocations first: a malloc'd mapping made after the live
        // fiber exits could land in its released range.
        let mut recorder = FlightRecorder::new(RecorderConfig {
            snapshot_image_bytes: 1 << 20,
            ..RecorderConfig::small()
        })
        .unwrap();
        let (ev, clock) = evidence();
        let config = fixed();
        let a = parked(
            RecordedActivation::start(
                proto
                    .spawn_pulse_read_with(ARG, ev.clone(), config)
                    .unwrap(),
            )
            .unwrap(),
        );
        let a = parked(resume_value(a, 0));
        let c = checkpoint_support::round_trip(a.checkpoint().unwrap());
        let expected = finish_read(a);

        let epoch = capture_epoch(&mut recorder, 5, &c).unwrap();
        let key = BundleKey::new([7; 32]);
        let bytes = Bundle::export(&recorder, &RedactionPolicy::new(), b"", &key).unwrap();
        let bundle = Bundle::open(&bytes, &key, &BundleLimits::default()).unwrap();
        let (_, back) =
            checkpoint_from_bundle(&bundle, epoch, &CheckpointLimits::default()).unwrap();
        assert_eq!(back, c);
        let r = back
            .restore_image(
                proto
                    .spawn_pulse_read_with(ARG, ev.clone(), config)
                    .unwrap(),
            )
            .unwrap();
        assert_eq!(finish_read(r.activation), expected);
        assert_eq!(unsafe { *clock }, 1);
    }
}
