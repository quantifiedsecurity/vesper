//! Compare callback order, status, cursor commits and retained bundle contents.
use super::*;
use crate::bundle::{RecordedEvent, RecordedSnapshot};
use crate::redact::{RedactionEntry, RedactionTarget};
use std::cell::RefCell;

#[derive(Debug, PartialEq, Eq)]
enum Call {
    Initial,
    Restore(Vec<u8>),
    Models(u16),
    Apply(RecordedEvent),
}

#[derive(Default)]
struct Probe {
    calls: RefCell<Vec<Call>>,
    reject: Option<u64>,
}

impl Replayer for Probe {
    type State = u64;

    fn initial(&self) -> Self::State {
        self.calls.borrow_mut().push(Call::Initial);
        0
    }

    fn restore(&self, image: &[u8]) -> Result<Self::State, String> {
        self.calls.borrow_mut().push(Call::Restore(image.to_vec()));
        image
            .first()
            .copied()
            .map(u64::from)
            .ok_or_else(|| "invalid snapshot".into())
    }

    fn models(&self, effect: u16) -> bool {
        self.calls.borrow_mut().push(Call::Models(effect));
        effect == 1
    }

    fn apply(&self, state: &mut Self::State, event: &FlightEvent<'_>) -> Result<(), String> {
        self.calls
            .borrow_mut()
            .push(Call::Apply(RecordedEvent::from_event(event)));
        if event.effect_id == 1 {
            if self.reject == Some(event.lamport_seq) {
                return Err("rejected event".into());
            }
            *state += u64::from(event.payload[0]);
        }
        Ok(())
    }
}

fn recording(first_seq: u64, variant: u8) -> Bundle {
    let mut bundle = Bundle {
        first_seq,
        next_seq: 18,
        evicted_records: first_seq - 1,
        records: Vec::new(),
        snapshots: Vec::new(),
        redactions: Vec::new(),
        metadata: vec![7],
    };
    for seq in first_seq..bundle.next_seq {
        bundle.records.push(RecordedEvent {
            lamport_seq: seq,
            fiber_id: seq * 2,
            time_ns: seq * 3,
            effect_id: if seq.is_multiple_of(3) { 2 } else { 1 },
            op_tag: seq as u16,
            digest: variant == 1 && matches!(seq, 6 | 10),
            payload: vec![seq as u8; 4],
        });
    }
    if variant != 0 {
        for (epoch_id, start) in [(1, 3), (5, 8), (u32::MAX, 14)] {
            bundle.snapshots.push(RecordedSnapshot {
                epoch_id,
                start_lamport_seq: start,
                time_ns: start,
                image: if variant == 2 && start == 8 {
                    Vec::new()
                } else {
                    vec![start as u8]
                },
            });
        }
    }
    if variant == 3 {
        for target in [
            RedactionTarget::Snapshot { epoch_id: 5 },
            RedactionTarget::Snapshot { epoch_id: 5 },
            RedactionTarget::Snapshot { epoch_id: 6 },
            RedactionTarget::Snapshot { epoch_id: u32::MAX },
            RedactionTarget::Record { lamport_seq: 6 },
            RedactionTarget::Record { lamport_seq: 7 },
            RedactionTarget::Metadata,
        ] {
            bundle.redactions.push(RedactionEntry {
                target,
                offset: 0,
                len: 1,
            });
        }
    }
    if variant == 4 {
        // A caller can supply an in-memory bundle missing its final record.
        bundle.records.pop();
    }
    bundle
}

#[test]
fn borrowed_replay_matches_reference() {
    let mut cases = 0;
    for first in 1..=18 {
        for variant in 0..=4 {
            let bundle = recording(first, variant);
            let mut actual = ReplaySession::from_bundle(bundle.clone()).unwrap();
            let mut oracle = ReplaySession::from_bundle(bundle.clone()).unwrap();
            oracle.cursor = oracle.cursor_at_reference(bundle.next_seq);
            assert_eq!(actual.cursor(), oracle.cursor());
            for seq in (0..=bundle.next_seq + 1).chain([u64::MAX]) {
                for reject in [None, Some(4), Some(10)] {
                    let a = Probe {
                        reject,
                        ..Probe::default()
                    };
                    let b = Probe {
                        reject,
                        ..Probe::default()
                    };
                    for snapshots in [false, true] {
                        assert_eq!(
                            actual.state_at_from(&a, seq, snapshots),
                            oracle.state_at_from_reference(&b, seq, snapshots),
                            "first={first} variant={variant} seq={seq} snapshots={snapshots}"
                        );
                        assert_eq!(a.calls.take(), b.calls.take());
                        cases += 1;
                    }
                    assert_eq!(actual.seek(seq), oracle.seek_reference(seq));
                    assert_eq!(actual.cursor(), oracle.cursor());
                    assert_eq!(actual.step_back(&a), oracle.step_back_reference(&b));
                    assert_eq!(actual.cursor(), oracle.cursor());
                    assert_eq!(a.calls.take(), b.calls.take());
                    cases += 2;
                }
            }
            assert_eq!(actual.close(), bundle);
            assert_eq!(oracle.close(), bundle);
        }
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

fn watch_recording(count: u32, places: u64) -> Bundle {
    let layouts = ChronoLayouts::new();
    let mut bundle = Bundle {
        first_seq: 1,
        next_seq: u64::from(count) + 1,
        evicted_records: 0,
        records: Vec::new(),
        snapshots: Vec::new(),
        redactions: Vec::new(),
        metadata: Vec::new(),
    };
    for span in 1..=count {
        let seq = u64::from(span);
        let place = if span == 1 { u64::MAX } else { seq % places };
        let mut payload = vec![0; crate::wire::INOUT_WRITE_BYTES];
        InoutWriteRecord {
            place_hash: place,
            source_span_id: span,
        }
        .encode(&layouts, &mut payload)
        .unwrap();
        bundle.records.push(RecordedEvent {
            lamport_seq: seq,
            fiber_id: seq,
            time_ns: seq,
            effect_id: EFFECT_INOUT_WRITE,
            op_tag: 0,
            digest: false,
            payload,
        });
        if span.is_multiple_of(31) {
            bundle.snapshots.push(RecordedSnapshot {
                epoch_id: span,
                start_lamport_seq: seq,
                time_ns: seq,
                image: Vec::new(),
            });
        }
    }
    bundle
}

// Count midpoint comparisons independently of Rust's partition_point,
// which can make extra comparisons to avoid data-dependent branches.
fn search_probes<T>(mut items: &[T], before: impl Fn(&T) -> bool) -> u32 {
    let mut probes = 0;
    while !items.is_empty() {
        let (left, right) = items.split_at(items.len() / 2);
        probes += 1;
        items = if before(&right[0]) { &right[1..] } else { left };
    }
    probes
}

#[test]
fn reverse_cursor_matches_reference() {
    let mut cases = 0;
    for (count, places) in [(0, 1), (1, 1), (32, 1), (257, 7), (4096, 64)] {
        let bundle = watch_recording(count, places);
        let mut actual = ReplaySession::from_bundle(bundle.clone()).unwrap();
        let mut oracle = ReplaySession::from_bundle(bundle).unwrap();
        for seq in 1..=actual.bundle().next_seq {
            for place in [0, seq % places, places, u64::MAX] {
                assert_eq!(actual.seek(seq), oracle.seek_reference(seq));
                for _ in 0..3 {
                    let before = oracle.cursor().lamport_seq;
                    let expected = oracle.reverse_watch_reference(place);
                    let writes = oracle.timeline().writes_to(place);
                    let mut probes = search_probes(writes, |event| event.lamport_seq < before);
                    let mut bound = usize::BITS - writes.len().leading_zeros();
                    if let Ok(cursor) = &expected {
                        let snapshots = oracle.timeline().snapshots();
                        probes += search_probes(snapshots, |snap| {
                            snap.start_lamport_seq <= cursor.lamport_seq
                        });
                        bound += usize::BITS - snapshots.len().leading_zeros();
                    }
                    let (got, cost) = actual.planner.reverse(place, before);
                    assert_eq!(got, expected);
                    assert_eq!(cost, probes);
                    assert!(cost <= bound);
                    assert_eq!(actual.reverse_watch_inout(place), expected);
                    assert_eq!(actual.cursor(), oracle.cursor());
                    cases += 1;
                }
            }
        }
        assert_eq!(actual.close(), oracle.close());
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

#[test]
#[ignore = "release ABBA timing"]
fn abba_reverse_cursor() {
    use crate::port_differential::{batch_benchmark, report};
    use std::hint::black_box;
    const PLACES: u64 = 64;
    const STEPS: usize = 16;
    let bundle = watch_recording(16_384, PLACES);
    let mut actual = ReplaySession::from_bundle(bundle.clone()).unwrap();
    let mut oracle = ReplaySession::from_bundle(bundle).unwrap();
    let end = actual.cursor();
    let run = |session: &mut ReplaySession, reference: bool| {
        let mut total = 0;
        for place in 0..PLACES {
            session.cursor = end;
            for _ in 0..STEPS {
                let hit = if reference {
                    session.reverse_watch_reference(black_box(place))
                } else {
                    session.reverse_watch_inout(black_box(place))
                }
                .unwrap();
                total += hit.lamport_seq + u64::from(hit.epoch_id);
            }
        }
        total
    };
    assert_eq!(run(&mut oracle, true), run(&mut actual, false));
    report(
        "reverse_cursor",
        batch_benchmark(),
        || run(&mut oracle, true),
        || run(&mut actual, false),
    );
    assert_eq!(actual.close(), oracle.close());
}

fn lineage_recording(base: u64, count: u64, moves: usize) -> Bundle {
    let layouts = ChronoLayouts::new();
    // Keep event sequences independent of IDs near u64::MAX.
    let first_seq = if base == 1 { 1 } else { 20 };
    let mut bundle = Bundle {
        first_seq,
        next_seq: first_seq,
        evicted_records: first_seq - 1,
        records: Vec::new(),
        snapshots: Vec::new(),
        redactions: Vec::new(),
        metadata: Vec::new(),
    };
    let mut push = |id: u64, kind: HopKind| {
        let mut payload = vec![0; crate::wire::OBLIGATION_RECORD_BYTES];
        let seq = bundle.next_seq;
        kind.to_record(id, u32::MAX - seq as u32)
            .encode(&layouts, &mut payload)
            .unwrap();
        bundle.records.push(RecordedEvent {
            lamport_seq: seq,
            fiber_id: u64::MAX - seq,
            time_ns: seq,
            effect_id: EFFECT_OBLIGATION,
            op_tag: 0,
            digest: false,
            payload,
        });
        bundle.next_seq += 1;
    };
    if base > 1 {
        for id in [7, 2, 5, 2] {
            push(id, HopKind::SinkMove);
        }
    }
    for n in 0..count {
        let id = base + n;
        let parent = match n {
            0 if base == 1 => None,
            0 => Some(7),
            3 if base > 1 => Some(4),
            _ => Some(id - 1),
        };
        push(id, HopKind::Mint { parent });
        for i in 0..moves {
            push(
                id,
                match i % 3 {
                    0 => HopKind::ChannelHandoff { to_fiber: u64::MAX },
                    1 => HopKind::Projection { place_hash: id },
                    _ => HopKind::SinkMove,
                },
            );
        }
        if n.is_multiple_of(2) {
            push(
                id,
                if n.is_multiple_of(4) {
                    HopKind::Leak
                } else {
                    HopKind::UnpackDischarge
                },
            );
        }
    }
    bundle
}

#[test]
fn borrowed_lineage_matches_reference() {
    let mut cases = 0;
    for (base, count) in [(1, 0), (1, 129), (12, 0), (12, 65), (u64::MAX - 8, 8)] {
        for moves in [0, 1, ancestry::BATCH_HOPS - 1, ancestry::BATCH_HOPS * 2] {
            let bundle = lineage_recording(base, count, moves);
            let session = ReplaySession::from_bundle(bundle.clone()).unwrap();
            let cursor = session.cursor();
            for id in
                (base..base + count).chain([0, 1, 2, 4, 5, 7, base - 1, base + count, u64::MAX])
            {
                let expected = session.lineage().chain(id).map_err(ReplayError::from);
                let got = session.query_linear_lineage(id);
                assert_eq!(got, expected);
                let needed = if let Ok(chain) = &got {
                    assert!(std::ptr::eq(*chain, expected.unwrap()));
                    chain.len() * OBLIGATION_HOP_BYTES
                } else {
                    0
                };
                assert_eq!(
                    session.provenance(id),
                    session.lineage().provenance(id).map_err(ReplayError::from)
                );
                cases += 2;
                for capacity in [0, needed.saturating_sub(1), needed, needed + 9] {
                    let mut out = vec![0xa5; capacity];
                    let mut oracle = out.clone();
                    assert_eq!(
                        session.query_linear_lineage_into(id, &mut out),
                        session.encode_reference(id, &mut oracle)
                    );
                    assert_eq!(out, oracle, "base={base} id={id} capacity={capacity}");
                    cases += 1;
                }
                assert_eq!(session.cursor(), cursor);
            }
            assert_eq!(session.close(), bundle);
        }
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

#[test]
#[ignore = "release ABBA timing"]
fn abba_lineage_lookup() {
    use crate::port_differential::{batch_benchmark, report};
    use std::hint::black_box;
    const LAST: u64 = 128;
    let session = ReplaySession::from_bundle(lineage_recording(1, LAST, 2)).unwrap();
    let run = |reference: bool| {
        let id = black_box(LAST);
        let (chain, ancestry) = if reference {
            (
                session.lineage().chain(id).unwrap(),
                session.lineage().provenance(id).unwrap(),
            )
        } else {
            (
                session.query_linear_lineage(id).unwrap(),
                session.provenance(id).unwrap(),
            )
        };
        (black_box(chain).len() + black_box(ancestry).chains.len()) as u64
    };
    assert_eq!(run(true), run(false));
    report(
        "lineage_lookup",
        batch_benchmark(),
        || run(true),
        || run(false),
    );
    session.close();
}

#[test]
#[ignore = "release ABBA timing"]
fn abba_lineage_wire() {
    use crate::port_differential::{batch_benchmark, report};
    use std::hint::black_box;
    const HOPS: usize = ancestry::BATCH_HOPS + 1;
    let session = ReplaySession::from_bundle(lineage_recording(1, 1, HOPS - 2)).unwrap();
    let mut oracle = vec![0; HOPS * OBLIGATION_HOP_BYTES];
    let mut actual = oracle.clone();
    assert_eq!(
        session.encode_reference(1, &mut oracle),
        session.query_linear_lineage_into(1, &mut actual)
    );
    assert_eq!(actual, oracle);
    report(
        "lineage_wire",
        batch_benchmark(),
        || session.encode_reference(1, black_box(&mut oracle)).unwrap() as u64,
        || {
            session
                .query_linear_lineage_into(1, black_box(&mut actual))
                .unwrap() as u64
        },
    );
    session.close();
}
