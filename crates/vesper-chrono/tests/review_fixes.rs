//! Regressions for review findings on PR #139.

use vesper_chrono::replay::vesper;
use vesper_chrono::simpulse::SimPulseTap;
use vesper_chrono::{
    Bundle, BundleKey, BundleLimits, FlightEvent, FlightRecorder, RecorderConfig, RedactionPolicy,
    ReplayError, ReplaySession, Replayer,
};
use vesper_simpulse::Simulator;

/// Sums the first payload byte of effect 1.
struct Sum;
impl Replayer for Sum {
    type State = u64;
    fn initial(&self) -> u64 {
        0
    }
    fn restore(&self, image: &[u8]) -> Result<u64, String> {
        Ok(u64::from_le_bytes(image.try_into().map_err(|_| "image")?))
    }
    fn models(&self, effect_id: u16) -> bool {
        effect_id == 1
    }
    fn apply(&self, state: &mut u64, ev: &FlightEvent<'_>) -> Result<(), String> {
        if ev.effect_id == 1 {
            *state += u64::from(ev.payload[0]);
        }
        Ok(())
    }
}

const TEST_KEY: [u8; 32] = [1; 32];

fn key() -> BundleKey {
    BundleKey::new(TEST_KEY)
}

fn session(rec: &FlightRecorder) -> ReplaySession {
    let bytes = Bundle::export(rec, &RedactionPolicy::new(), b"", &key()).unwrap();
    ReplaySession::open_bundle(&bytes, &key(), &BundleLimits::default()).unwrap()
}

fn config(max_records: usize) -> RecorderConfig {
    RecorderConfig {
        ring_bytes: 4096,
        max_records,
        max_payload: 64,
        snapshot_slots: 2,
        snapshot_image_bytes: 8,
    }
}

#[test]
fn vesper_replay_preserves_snapshot_errors_and_cursor_on_failure() {
    use vesper_chrono::{FieldRule, ImageRegion};

    for keep in [2, 3, 4, 16] {
        for image in [&[9][..], &40u64.to_le_bytes()] {
            let mut rec = FlightRecorder::new(config(keep)).unwrap();
            rec.capture_snapshot(0, image).unwrap();
            rec.record_effect(0, 0, 1, 0, &[2]).unwrap();
            rec.record_effect_digest(0, 0, 2, 0, &[3]).unwrap();
            rec.record_effect_digest(0, 0, 1, 0, &[4]).unwrap();
            for redact in [false, true] {
                let mut policy = RedactionPolicy::new();
                if redact {
                    policy
                        .secret_region(ImageRegion { offset: 0, len: 1 })
                        .unwrap();
                    policy
                        .pii_field(FieldRule {
                            effect_id: 1,
                            op_tag: 0,
                            offset: 0,
                            len: 1,
                        })
                        .unwrap();
                }
                let bytes = Bundle::export(&rec, &policy, b"", &key()).unwrap();
                let mut reference =
                    ReplaySession::open_bundle(&bytes, &key(), &BundleLimits::default()).unwrap();
                let mut native =
                    vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, vesper::bundle_limits())
                        .unwrap();
                for seq in 0..=rec.next_seq() {
                    for snapshots in [false, true] {
                        assert_eq!(
                            native.state_at_from(&Sum, seq, snapshots),
                            reference.state_at_from(&Sum, seq, snapshots),
                            "keep={keep} seq={seq} redacted={redact} snapshots={snapshots}"
                        );
                    }
                }
                // The latest record is digest-only. Failed reconstruction
                // leaves the cursor at the original end position.
                assert_eq!(native.step_back(&Sum), reference.step_back(&Sum));
                assert_eq!(native.cursor().lamport_seq, rec.next_seq());
                native.close();
                let _ = reference.close();
            }
        }
    }
}

#[test]
fn vesper_replay_respects_batch_boundaries_and_stops_at_the_first_callback_error() {
    const BATCH_BYTES: usize = 65_536;
    const BATCH_RECORDS: usize = 64;
    const REJECT: u16 = 1;
    struct Check;
    impl Replayer for Check {
        type State = Vec<(u64, usize, u8)>;
        fn initial(&self) -> Self::State {
            Vec::new()
        }
        fn restore(&self, _: &[u8]) -> Result<Self::State, String> {
            unreachable!()
        }
        fn apply(&self, state: &mut Self::State, ev: &FlightEvent<'_>) -> Result<(), String> {
            if ev.op_tag == REJECT {
                return Err("callback refused".to_owned());
            }
            let expected = ev.fiber_id as u8;
            assert!(ev.payload.iter().all(|&b| b == expected));
            state.push((ev.lamport_seq, ev.payload.len(), expected));
            Ok(())
        }
    }
    let mut rec = FlightRecorder::new(RecorderConfig {
        ring_bytes: 8 * BATCH_BYTES,
        max_payload: BATCH_BYTES + 1,
        ..config(2 * BATCH_RECORDS)
    })
    .unwrap();
    let sizes = [0, 1, BATCH_BYTES - 1, BATCH_BYTES, 1, BATCH_BYTES + 1];
    for (i, len) in sizes.into_iter().chain(0..=BATCH_RECORDS).enumerate() {
        rec.record_effect(i as u64, 0, 1, 0, &vec![i as u8; len])
            .unwrap();
    }
    let last = rec.record_effect(0, 0, 1, REJECT, &[]).unwrap();
    rec.record_effect_digest(0, 0, 1, 0, &[1]).unwrap();
    let bytes = Bundle::export(&rec, &RedactionPolicy::new(), b"", &key()).unwrap();
    let native =
        vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, vesper::bundle_limits()).unwrap();
    let reference = session(&rec);
    for seq in [last - 1, last, last + 1] {
        assert_eq!(
            native.state_at(&Check, seq),
            reference.state_at(&Check, seq)
        );
    }
    native.close();
    let _ = reference.close();
}

#[test]
fn vesper_replay_rejects_bad_bundles_and_reports_truncated_lineage() {
    use vesper_chrono::HopKind;
    let mut rec = FlightRecorder::new(config(2)).unwrap();
    let id = rec.mint_obligation(1, 0, 4, None).unwrap();
    rec.record_obligation_hop(1, 0, id, HopKind::SinkMove, 5)
        .unwrap();
    rec.record_obligation_hop(1, 0, id, HopKind::Leak, 6)
        .unwrap();
    let mut bytes = Bundle::export(&rec, &RedactionPolicy::new(), b"", &key()).unwrap();
    let native =
        vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, vesper::bundle_limits()).unwrap();
    let reference = session(&rec);
    assert_eq!(
        native.query_linear_lineage_into(id, &mut []),
        reference.query_linear_lineage_into(id, &mut [])
    );
    native.close();
    let _ = reference.close();

    let mut limits = vesper::bundle_limits();
    limits.max_bytes = bytes.len() as u64 - 1;
    assert!(matches!(
        vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, limits),
        Err(vesper::OpenError::Bundle { .. })
    ));
    *bytes.last_mut().unwrap() ^= 1;
    assert!(matches!(
        vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, vesper::bundle_limits()),
        Err(vesper::OpenError::Bundle { .. })
    ));
    let mut invalid = FlightRecorder::new(config(3)).unwrap();
    let id = invalid.mint_obligation(1, 0, 4, None).unwrap();
    invalid
        .record_obligation_hop(1, 0, id, HopKind::Leak, 5)
        .unwrap();
    invalid
        .record_obligation_hop(1, 0, id, HopKind::SinkMove, 6)
        .unwrap();
    let bytes = Bundle::export(&invalid, &RedactionPolicy::new(), b"", &key()).unwrap();
    assert!(matches!(
        ReplaySession::open_bundle(&bytes, &key(), &BundleLimits::default()),
        Err(ReplayError::Lineage(_))
    ));
    assert!(
        matches!(vesper::ReplaySession::open_bundle(&bytes, &TEST_KEY, vesper::bundle_limits()),
        Err(vesper::OpenError::Index { detail, .. }) if !detail.is_empty())
    );
}

#[test]
fn digest_records_of_modelled_effects_are_not_replayed() {
    let mut rec = FlightRecorder::new(config(16)).unwrap();
    rec.record_effect(0, 0, 1, 0, &[5]).unwrap();
    rec.record_effect_digest(0, 0, 2, 0, b"unmodelled outcome")
        .unwrap();
    rec.record_effect(0, 0, 1, 0, &[7]).unwrap();
    rec.record_effect_digest(0, 0, 1, 0, &[9]).unwrap();
    let s = session(&rec);
    assert_eq!(
        s.state_at(&Sum, 3),
        Ok(12),
        "digest of an unmodelled effect is skipped"
    );
    assert_eq!(
        s.state_at(&Sum, 4),
        Err(ReplayError::NotReplayable { lamport_seq: 4 })
    );
    let _ = s.close();
}

#[test]
fn snapshot_stays_usable_when_only_its_marker_was_evicted() {
    let mut rec = FlightRecorder::new(config(2)).unwrap();
    rec.capture_snapshot(0, &40u64.to_le_bytes()).unwrap(); // seq 1
    rec.record_effect(0, 0, 1, 0, &[2]).unwrap(); // seq 2
    rec.record_effect(0, 0, 1, 0, &[3]).unwrap(); // seq 3, evicts the marker
    let s = session(&rec);
    assert_eq!(s.bundle().first_seq, 2);
    assert_eq!(s.state_at(&Sum, 2), Ok(42));
    assert_eq!(s.state_at(&Sum, 3), Ok(45));
    let _ = s.close();
}

#[test]
fn a_failed_tap_drain_never_duplicates_records_on_retry() {
    let mut rec = FlightRecorder::new(RecorderConfig {
        ring_bytes: 4096,
        max_records: 64,
        max_payload: 32,
        snapshot_slots: 0,
        snapshot_image_bytes: 0,
    })
    .unwrap();
    let mut sim = Simulator::new(1);
    sim.spawn(()).unwrap();
    let token = sim.next_task().unwrap().unwrap(); // Dispatch JSON exceeds 32 bytes
    let mut tap = SimPulseTap::new();
    assert!(tap.drain(&sim, &mut rec).is_err());
    assert!(tap.drain(&sim, &mut rec).is_err());
    assert_eq!(rec.len(), 1, "Spawn recorded once");
    sim.finish(token).unwrap();
}

#[test]
fn tap_drain_preserves_transition_times_when_drained_at_end() {
    let mut rec = FlightRecorder::new(RecorderConfig::small()).unwrap();
    let mut sim = Simulator::new(7);
    sim.spawn(()).unwrap();
    while let Some(token) = sim.next_task().unwrap() {
        if matches!(token.reason(), vesper_simpulse::WakeReason::Timer(_)) {
            sim.finish(token).unwrap();
        } else {
            sim.sleep(token, 10).unwrap();
        }
    }
    assert_eq!(sim.now_ns(), 10);

    let mut tap = SimPulseTap::new();
    tap.drain(&sim, &mut rec).unwrap();
    let bundle =
        vesper_chrono::Bundle::capture(&rec, &vesper_chrono::RedactionPolicy::new(), b"drain");
    let times: Vec<u64> = bundle.records.iter().map(|r| r.time_ns).collect();
    assert_eq!(times, vec![0, 0, 0, 10, 10, 10, 10]);
}
