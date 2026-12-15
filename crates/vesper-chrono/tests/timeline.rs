//! Reverse watchpoints against a linear-scan reference, with the number of
//! comparisons bounded by the binary searches' logarithmic depth; ordering
//! rejection and sorting with a recorded reason.

use vesper_chrono::{
    ChronoError, ChronoTimelineIndex, InOutWriteEvent, IngestOrder, SnapshotEpoch,
};

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
}

fn ceil_log2(n: usize) -> u32 {
    usize::BITS - n.saturating_sub(1).leading_zeros()
}

fn linear(
    writes: &[InOutWriteEvent],
    snaps: &[SnapshotEpoch],
    place: u64,
    before: u64,
) -> Option<(Option<SnapshotEpoch>, InOutWriteEvent)> {
    let hit = writes
        .iter()
        .filter(|w| w.place_hash == place && w.lamport_seq < before)
        .max_by_key(|w| w.lamport_seq)
        .copied()?;
    let snap = snaps
        .iter()
        .filter(|s| s.start_lamport_seq <= hit.lamport_seq)
        .max_by_key(|s| s.start_lamport_seq)
        .copied();
    Some((snap, hit))
}

#[test]
fn reverse_watch_agrees_with_linear_scan_in_logarithmic_probes() {
    for (seed, n) in [(1u64, 10usize), (2, 1_000), (3, 50_000)] {
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let places = 8;
        let mut index = ChronoTimelineIndex::new();
        let mut writes = Vec::new();
        let mut snaps = Vec::new();
        let mut seq = 0u64;
        for i in 0..n {
            seq += 1 + rng.next() % 3;
            if i % 97 == 0 {
                let epoch = SnapshotEpoch {
                    epoch_id: snaps.len() as u32 + 1,
                    start_lamport_seq: seq,
                    arena_cow_offset: 0,
                };
                index.record_snapshot(epoch).unwrap();
                snaps.push(epoch);
                seq += 1;
            }
            let w = InOutWriteEvent {
                lamport_seq: seq,
                fiber_id: rng.next() % 4,
                place_hash: rng.next() % places,
                span_id: i as u32,
            };
            index.record_inout_write(w).unwrap();
            writes.push(w);
        }
        let bound = 2 * (ceil_log2(n + 1) + 1);
        let mut max_probes = 0;
        for _ in 0..2_000 {
            let place = rng.next() % (places + 1); // includes a never-written place
            let before = rng.next() % (seq + 2);
            let (got, probes) = index.find_last_writer_before_probed(place, before);
            assert_eq!(
                got,
                linear(&writes, &snaps, place, before),
                "place {place} before {before}"
            );
            max_probes = max_probes.max(probes);
        }
        assert!(
            max_probes <= bound,
            "n={n}: {max_probes} comparisons exceed 2(ceil(log2(n+1))+1) = {bound}"
        );
        eprintln!("n={n}: at most {max_probes} comparisons (bound {bound}; linear scan uses {n})");
    }
}

#[cfg(vesper_port)]
#[test]
fn native_reverse_watch_matches_ordered_and_interleaved_places() {
    use vesper_chrono::timeline::vesper;
    const DUPLICATE: u32 = 1;
    const OUT_OF_ORDER: u32 = 2;
    const BAD_EPOCH: u32 = 3;
    const COUNT: u32 = 50_000;
    const SNAP_INTERVAL: u32 = 97;
    const PLACES: u64 = 8;
    for pattern in 0..4 {
        let mut reference = ChronoTimelineIndex::new();
        let mut index = vesper::new_index();
        let mut rng = Rng(0x2545_f491_4f6c_dd1d);
        let place = |i: u64| match pattern {
            0 => i,
            1 => u64::MAX - i,
            2 => 0,
            _ => i % PLACES,
        };
        for i in 0..COUNT {
            let seq = u64::from(i) * 2 + 1;
            if i.is_multiple_of(SNAP_INTERVAL) {
                let snap = vesper::SnapshotEpoch {
                    epoch_id: i,
                    start_lamport_seq: seq,
                    arena_cow_offset: seq - 1,
                };
                reference
                    .record_snapshot(SnapshotEpoch {
                        epoch_id: i,
                        start_lamport_seq: seq,
                        arena_cow_offset: seq - 1,
                    })
                    .unwrap();
                assert_eq!(vesper::record_snapshot(&mut index, snap), 0);
                assert_eq!(vesper::record_snapshot(&mut index, snap), BAD_EPOCH);
            }
            let hash = place(u64::from(i));
            let event = vesper::InOutWriteEvent {
                lamport_seq: seq,
                place_hash: hash,
                fiber_id: seq,
                span_id: i,
            };
            reference
                .record_inout_write(InOutWriteEvent {
                    lamport_seq: seq,
                    place_hash: hash,
                    fiber_id: seq,
                    span_id: i,
                })
                .unwrap();
            assert_eq!(vesper::record_inout_write(&mut index, event), 0);
            if i.is_multiple_of(SNAP_INTERVAL) {
                assert_eq!(vesper::record_inout_write(&mut index, event), DUPLICATE);
                assert_eq!(
                    vesper::record_inout_write(
                        &mut index,
                        vesper::InOutWriteEvent {
                            lamport_seq: seq - 1,
                            ..event
                        }
                    ),
                    OUT_OF_ORDER
                );
            }
        }
        let view = index.as_ref();
        assert_eq!(view.write_count(), u64::from(COUNT));
        let bound = 2 * (ceil_log2(COUNT as usize + 1) + 1);
        assert!(view.nodes().get((view.root() - 1) as usize).unwrap().height <= u64::from(bound));
        for i in 0..2_000 {
            let key = rng.next() % u64::from(COUNT);
            let hash = if i % 5 == 0 { rng.next() } else { place(key) };
            let before = match i % 4 {
                0 => key * 2 + 1,
                1 => key * 2 + 2,
                2 => u64::MAX,
                _ => rng.next() % (u64::from(COUNT) * 2),
            };
            let result = vesper::find_last_writer_before_probed(&index, hash, before);
            let actual = result.found.then(|| {
                (
                    result.has_snapshot.then_some(SnapshotEpoch {
                        epoch_id: result.snapshot.epoch_id,
                        start_lamport_seq: result.snapshot.start_lamport_seq,
                        arena_cow_offset: result.snapshot.arena_cow_offset,
                    }),
                    InOutWriteEvent {
                        lamport_seq: result.write.lamport_seq,
                        fiber_id: result.write.fiber_id,
                        place_hash: result.write.place_hash,
                        span_id: result.write.span_id,
                    },
                )
            });
            assert_eq!(actual, reference.find_last_writer_before(hash, before));
            assert!(result.probes <= bound);
        }
    }
}

fn w(seq: u64, place: u64) -> InOutWriteEvent {
    InOutWriteEvent {
        lamport_seq: seq,
        fiber_id: 0,
        place_hash: place,
        span_id: 0,
    }
}

#[test]
fn unordered_input_is_rejected_or_sorted_with_a_reason() {
    let unordered = vec![w(5, 1), w(2, 1), w(9, 2), w(7, 1)];
    assert_eq!(
        ChronoTimelineIndex::from_writes(unordered.clone(), IngestOrder::RequireOrdered)
            .unwrap_err(),
        ChronoError::OutOfOrder {
            previous: 5,
            got: 2
        }
    );
    let index = ChronoTimelineIndex::from_writes(
        unordered,
        IngestOrder::SortWithReason("merged from two shard rings"),
    )
    .unwrap();
    let notes = index.ordering_notes();
    assert_eq!(notes.len(), 1);
    assert_eq!(notes[0].reason, "merged from two shard rings");
    assert_eq!((notes[0].moved, notes[0].total), (4, 4));
    assert_eq!(
        index.find_last_writer_before(1, 7).unwrap().1.lamport_seq,
        5
    );
    assert_eq!(
        ChronoTimelineIndex::from_writes(vec![w(3, 1), w(3, 2)], IngestOrder::SortWithReason("x"))
            .unwrap_err(),
        ChronoError::DuplicateSeq { lamport_seq: 3 }
    );
    let ordered =
        ChronoTimelineIndex::from_writes(vec![w(1, 1), w(2, 1)], IngestOrder::SortWithReason("x"))
            .unwrap();
    assert!(
        ordered.ordering_notes().is_empty(),
        "no note when nothing moved"
    );

    let mut index = ChronoTimelineIndex::new();
    let s = |epoch_id, start| SnapshotEpoch {
        epoch_id,
        start_lamport_seq: start,
        arena_cow_offset: 0,
    };
    index.record_snapshot(s(1, 10)).unwrap();
    assert!(matches!(
        index.record_snapshot(s(2, 10)),
        Err(ChronoError::SnapshotOutOfOrder { .. })
    ));
    assert!(matches!(
        index.record_snapshot(s(1, 11)),
        Err(ChronoError::SnapshotOutOfOrder { .. })
    ));
    assert_eq!(index.find_last_writer_before(1, 100), None);
}
