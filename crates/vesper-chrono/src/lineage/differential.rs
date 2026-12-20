//! Compare the complete observable state after successful and rejected hops.
use super::*;
use crate::port_differential::{batch_benchmark, report};
use std::hint::black_box;

#[derive(Clone, Copy, Debug)]
enum Operation {
    Mint(Option<u64>),
    Record(u64, HopKind),
}

fn apply(
    log: &mut ObligationLineage,
    seq: u64,
    op: Operation,
    native: bool,
) -> Result<u64, LineageError> {
    let fiber_id = seq.rotate_left(13);
    let source_span_id = seq as u32;
    match op {
        Operation::Mint(parent) if native => log.mint(seq, fiber_id, source_span_id, parent),
        Operation::Mint(parent) => log.mint_reference(seq, fiber_id, source_span_id, parent),
        Operation::Record(id, kind) => {
            let hop = ObligationHop {
                lamport_seq: seq,
                fiber_id,
                source_span_id,
                kind,
            };
            if native {
                log.record(id, hop)?;
            } else {
                log.record_reference(id, hop)?;
            }
            Ok(id)
        }
    }
}

fn compare(actual: &ObligationLineage, oracle: &ObligationLineage, id: u64) {
    assert_eq!(actual.base, oracle.base);
    assert_eq!(actual.last_seq, oracle.last_seq);
    assert_eq!(actual.next_id, oracle.next_id);
    assert_eq!(actual.chains, oracle.chains);
    assert_eq!(actual.truncated, oracle.truncated);
    assert_eq!(actual.status(id), oracle.status_reference(id));
    assert_eq!(actual.provenance(id), oracle.provenance(id));
    assert_eq!(
        actual.open_obligations(),
        oracle.open_obligations_reference()
    );
    assert_eq!(actual.leaked(), oracle.leaked_reference());
    assert_eq!(actual.audit_complete(), oracle.audit_complete_reference());
}

#[test]
fn transitions_match_rust() {
    use Operation::{Mint, Record};
    let mut cases = 0;
    let mut seed = 0x32d1_7c1a_d09b_3885u64;
    let mut random = |max: u64| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed % max
    };
    for start in [
        ObligationLineage::new(),
        ObligationLineage::default(),
        ObligationLineage::for_truncated_log(),
    ] {
        for trial in 0..64 {
            let mut oracle = start.clone();
            let mut actual = start.clone();
            for step in 0..128 {
                let seq = if random(8) == 0 { step / 2 } else { step };
                let id = random(oracle.next_id + 4);
                let parent = match random(5) {
                    0 => Some(0),
                    1 => Some(u64::MAX),
                    2 => Some(id),
                    _ => None,
                };
                let op = if step == 0 && trial % 2 == 0 {
                    Record(9, HopKind::SinkMove)
                } else {
                    match random(12) {
                        0..=2 => Mint(parent),
                        3 => Record(id, HopKind::Mint { parent }),
                        4 => Record(oracle.next_id, HopKind::Mint { parent }),
                        5 => Record(id, HopKind::UnpackDischarge),
                        6 => Record(id, HopKind::Leak),
                        7 => Record(id, HopKind::ChannelHandoff { to_fiber: u64::MAX }),
                        8 => Record(id, HopKind::Projection { place_hash: id }),
                        _ => Record(id, HopKind::SinkMove),
                    }
                };
                let expected = apply(&mut oracle, seq, op, false);
                assert_eq!(
                    apply(&mut actual, seq, op, true),
                    expected,
                    "trial={trial}, seq={seq}, op={op:?}"
                );
                compare(&actual, &oracle, expected.unwrap_or(id));
                cases += 1;
            }
        }
    }
    for first in [u64::MAX - 2, u64::MAX] {
        let mut oracle = ObligationLineage::for_truncated_log();
        let mut actual = oracle.clone();
        for (seq, op) in [
            (1, Record(7, HopKind::SinkMove)),
            (2, Record(first, HopKind::Mint { parent: Some(7) })),
            (2, Mint(None)),
            (3, Mint(None)),
            (4, Mint(None)),
            (u64::MAX, Record(first, HopKind::Leak)),
            (u64::MAX, Record(0, HopKind::Mint { parent: None })),
        ] {
            assert_eq!(
                apply(&mut actual, seq, op, true),
                apply(&mut oracle, seq, op, false)
            );
            compare(&actual, &oracle, first);
            cases += 1;
        }
    }
    println!("flip-gate differential differences=0 cases={cases}");
}

#[test]
fn audit_rejects_missing_and_repeated_mints_and_hops_after_terminal() {
    let mint = HopKind::Mint { parent: None };
    for kinds in [
        vec![],
        vec![HopKind::Leak],
        vec![mint, mint],
        vec![mint, HopKind::UnpackDischarge, HopKind::SinkMove],
        vec![mint, HopKind::Leak, HopKind::Leak],
    ] {
        let mut log = ObligationLineage::new();
        log.chains.insert(
            1,
            kinds
                .into_iter()
                .map(|kind| ObligationHop {
                    lamport_seq: 1,
                    fiber_id: 1,
                    source_span_id: 1,
                    kind,
                })
                .collect(),
        );
        assert!(!log.audit_complete_reference());
        assert!(!log.audit_complete());
    }
}

fn workload(native: bool) -> ObligationLineage {
    let mut log = ObligationLineage::new();
    for id in 1..=256 {
        let parent = (id > 1).then_some(id - 1);
        let seq = id * 3;
        apply(&mut log, seq, Operation::Mint(parent), native).unwrap();
        apply(
            &mut log,
            seq + 1,
            Operation::Record(id, HopKind::SinkMove),
            native,
        )
        .unwrap();
        let kind = match id % 3 {
            0 => HopKind::Leak,
            1 => HopKind::UnpackDischarge,
            _ => HopKind::Projection { place_hash: id },
        };
        apply(&mut log, seq + 2, Operation::Record(id, kind), native).unwrap();
    }
    log
}

#[test]
#[ignore = "release timing"]
fn abba_lineage_mutations() {
    compare(&workload(true), &workload(false), 256);
    report(
        "lineage_mutations",
        batch_benchmark(),
        || black_box(workload(false)).len() as u64,
        || black_box(workload(true)).len() as u64,
    );
}

#[test]
#[ignore = "release timing"]
fn abba_lineage_reports() {
    let log = workload(false);
    let run = |native: bool| {
        let (live, leaked, valid) = if native {
            (log.open_obligations(), log.leaked(), log.audit_complete())
        } else {
            (
                log.open_obligations_reference(),
                log.leaked_reference(),
                log.audit_complete_reference(),
            )
        };
        (black_box(live).len() + black_box(leaked).len()) as u64 + u64::from(valid)
    };
    assert_eq!(run(false), run(true));
    report(
        "lineage_reports",
        batch_benchmark(),
        || run(false),
        || run(true),
    );
}
