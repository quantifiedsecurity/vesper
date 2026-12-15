//! Byte-level oracle for the on-disk format in src/kafka_group.rs.
use client::*;

const FP: [u8; blake3::OUT_LEN] = [0xb4; blake3::OUT_LEN];
const COUNT: u64 = 2;
const FRAME_DOMAIN: &[u8] = b"vesper.flux.kafka-group-index.frame/1";
const HEADER_DOMAIN: &[u8] = b"vesper.flux.kafka-group-index.header/1";
const FRAME_HEAD: usize = size_of::<u64>() + size_of::<i32>();
const SPAN_BYTES: usize = size_of::<u8>() + 4 * size_of::<u64>();
const SOURCE_HEADER: &[u8] = b"vesper.flux.kafka-index.header/1";
const SOURCE_FRAME: &[u8] = b"vesper.flux.kafka-index.frame/1";

fn sign(domain: &[u8], mut bytes: Vec<u8>) -> Vec<u8> {
    let mut hash = blake3::Hasher::new();
    hash.update(domain);
    hash.update(&bytes);
    bytes.extend_from_slice(hash.finalize().as_bytes());
    bytes
}

fn header() -> Vec<u8> {
    let mut bytes = b"VFLUXKG1".to_vec();
    bytes.extend_from_slice(&(COUNT as u32).to_le_bytes());
    bytes.extend_from_slice(&FP);
    sign(HEADER_DOMAIN, bytes)
}

fn frame(epoch: u64, generation: i32, spans: &[GroupSpan]) -> Vec<u8> {
    let mut bytes = epoch.to_le_bytes().to_vec();
    bytes.extend_from_slice(&generation.to_le_bytes());
    for s in spans {
        bytes.push(u8::from(s.owned));
        bytes.extend_from_slice(&s.start.to_le_bytes());
        bytes.extend_from_slice(&s.start_lsn.to_le_bytes());
        bytes.extend_from_slice(&s.end.to_le_bytes());
        bytes.extend_from_slice(&s.end_lsn.to_le_bytes());
    }
    sign(FRAME_DOMAIN, bytes)
}

fn spans(i: u64) -> [GroupSpan; COUNT as usize] {
    let at = i as i64;
    let lsn = u64::MAX / 2 + i;
    [
        GroupSpan {
            owned: true,
            start: at,
            start_lsn: lsn,
            end: at + 1,
            end_lsn: lsn + 1,
        },
        GroupSpan {
            owned: false,
            start: 0,
            start_lsn: 0,
            end: 0,
            end_lsn: 0,
        },
    ]
}

fn with_positions(domain: &[u8], mut bytes: Vec<u8>, positions: &[repr::Position]) -> Vec<u8> {
    for p in positions {
        bytes.extend_from_slice(&p.offset.to_le_bytes());
        bytes.extend_from_slice(&p.lsn.to_le_bytes());
    }
    sign(domain, bytes)
}

#[test]
fn fixed_assignment_releases_only_committed_positions() {
    const LIMIT: u64 = 2;
    let initial = [
        repr::Position { offset: 4, lsn: 14 },
        repr::Position { offset: 8, lsn: 21 },
    ];
    let mut prefix = b"VFLUXKX1".to_vec();
    prefix.extend_from_slice(&1u16.to_le_bytes());
    prefix.extend_from_slice(&0u16.to_le_bytes());
    prefix.extend_from_slice(&(COUNT as u32).to_le_bytes());
    prefix.extend_from_slice(&FP);
    let mut bytes = with_positions(SOURCE_HEADER, prefix, &initial);
    assert_eq!(source_index_header(&FP, &initial).unwrap(), bytes);
    let header = bytes.len();
    let mut index = source_index_open(&bytes, &FP, COUNT, LIMIT).unwrap();
    assert_eq!(
        source_cut(&index, &[5, 8], &[10, 22], 2),
        Err(IndexError::OffsetExpired)
    );
    assert!(source_cut(&index, &[0, 2], &[4, 8], 2).unwrap().is_empty());
    let mut rows = vec![initial];
    let mut size = 0;
    for epoch in 0..LIMIT {
        let mut cut = source_cut(&index, &[0, 2], &[7, 10], 2).unwrap();
        assert_eq!(cut[0].offset, if epoch == 0 { 6 } else { 7 });
        assert_eq!(cut[1].offset, 10);
        cut[0].lsn += 1;
        let positions = [
            repr::Position::from_value(&cut[0]),
            repr::Position::from_value(&cut[1]),
        ];
        let expected = with_positions(SOURCE_FRAME, epoch.to_le_bytes().to_vec(), &positions);
        assert_eq!(source_index_frame(&index, &positions).unwrap(), expected);
        source_index_accept(&mut index, &expected).unwrap();
        size = expected.len();
        bytes.extend_from_slice(&expected);
        rows.push(positions);
    }
    assert_eq!(
        source_cut(&index, &[0, 2], &[100, 100], 1),
        Err(IndexError::EpochLimit)
    );
    for end in 0..=bytes.len() {
        let recovered = source_index_open(&bytes[..end], &FP, COUNT, LIMIT);
        if end < header {
            assert_eq!(recovered.err(), Some(IndexError::IndexHeader));
            continue;
        }
        let recovered = recovered.unwrap();
        let full = (end - header) / size;
        assert_eq!(recovered.as_ref().keep(), (header + full * size) as u64);
        for (i, row) in rows.iter().enumerate().take(full + 1) {
            let committed = (i as u64).checked_sub(1);
            for (binding, pos) in row.iter().enumerate() {
                assert_eq!(
                    source_committed(&recovered, committed, binding as u64),
                    Ok(*pos)
                );
            }
        }
        assert_eq!(
            source_committed(&recovered, Some(full as u64), 0),
            Err(IndexError::BindingIndex)
        );
    }
    let rollback = with_positions(SOURCE_FRAME, LIMIT.to_le_bytes().to_vec(), &initial);
    assert_eq!(
        source_index_accept(&mut index, &rollback),
        Err(IndexError::IndexCorrupt)
    );
    assert_eq!(index.as_ref().keep(), bytes.len() as u64);
    *bytes.last_mut().unwrap() ^= 1;
    let recovered = source_index_open(&bytes, &FP, COUNT, LIMIT).unwrap();
    assert_eq!(recovered.as_ref().epochs(), LIMIT - 1);
    bytes.push(0);
    assert_eq!(
        source_index_open(&bytes, &FP, COUNT, LIMIT).err(),
        Some(IndexError::IndexCorrupt)
    );
}

#[test]
fn every_truncation_recovers_exactly_the_durable_prefix() {
    const EPOCHS: u64 = 4;
    let mut bytes = header();
    assert_eq!(group_index_header(&FP, COUNT).unwrap(), bytes);
    let head = bytes.len();
    let mut index = group_index_open(&bytes, &FP, COUNT, EPOCHS).unwrap();
    let size = frame(0, 0, &spans(0)).len();
    for i in 0..EPOCHS {
        let generation = i as i32 - 1;
        let batch = spans(i).map(|s| repr::GroupSpan::from_value(&s));
        let next = group_index_frame(&index, generation, &batch).unwrap();
        assert_eq!(next, frame(i, generation, &spans(i)));
        group_index_accept(&mut index, &next).unwrap();
        bytes.extend_from_slice(&next);
        assert_eq!(index.as_ref().keep(), bytes.len() as u64);
    }
    for end in 0..=bytes.len() {
        let recovered = group_index_open(&bytes[..end], &FP, COUNT, EPOCHS);
        if end < head {
            assert_eq!(recovered.err(), Some(IndexError::IndexHeader));
            continue;
        }
        let recovered = recovered.unwrap();
        let view = recovered.as_ref();
        let full = (end - head) / size;
        assert_eq!(view.keep(), (head + full * size) as u64);
        assert_eq!(
            view.generations().to_vec(),
            (-1..full as i32 - 1).collect::<Vec<_>>()
        );
        assert_eq!(
            view.spans().to_vec(),
            (0..full as u64).flat_map(spans).collect::<Vec<_>>()
        );
    }
    assert_eq!(
        group_index_open(&bytes, &FP, COUNT, EPOCHS - 1).err(),
        Some(IndexError::EpochLimit)
    );
    assert_eq!(
        group_index_open(&bytes, &[0; blake3::OUT_LEN], COUNT, EPOCHS).err(),
        Some(IndexError::IndexHeader)
    );
}

#[test]
fn corruption_is_recoverable_only_for_a_torn_last_checksum() {
    let mut bytes = header();
    let first = frame(0, 3, &spans(0));
    bytes.extend_from_slice(&first);
    let keep = bytes.len() as u64;
    let mut bad = frame(1, 4, &spans(1));
    bad[FRAME_HEAD] ^= 1;
    bytes.extend_from_slice(&bad);
    let mut index = group_index_open(&bytes, &FP, COUNT, 10).unwrap();
    assert_eq!(index.as_ref().keep(), keep);
    bytes.extend_from_slice(&frame(2, 5, &spans(2)));
    assert_eq!(
        group_index_open(&bytes, &FP, COUNT, 10).err(),
        Some(IndexError::IndexCorrupt)
    );
    let mut unowned = spans(1);
    unowned[1].end = 1;
    let mut rollback = spans(1);
    rollback[0].start_lsn -= 1;
    let mut bad_flag = frame(1, 4, &spans(1));
    bad_flag.truncate(bad_flag.len() - blake3::OUT_LEN);
    bad_flag[FRAME_HEAD + SPAN_BYTES] = 2;
    for invalid in [
        bad,
        first,
        frame(1, 4, &spans(0)),
        frame(1, 4, &unowned),
        frame(1, 4, &rollback),
        sign(FRAME_DOMAIN, bad_flag),
    ] {
        assert_eq!(
            group_index_accept(&mut index, &invalid),
            Err(IndexError::IndexCorrupt)
        );
        assert_eq!(index.as_ref().keep(), keep);
        assert_eq!(index.as_ref().spans().to_vec(), spans(0));
    }
    group_index_accept(&mut index, &frame(1, 4, &spans(1))).unwrap();
    assert_eq!(index.as_ref().generations().to_vec(), [3, 4]);
}

#[test]
fn rejoin_prefers_local_unpublished_end_and_guards_publication() {
    let mut index = group_index_open(&header(), &FP, COUNT, 3).unwrap();
    let first = repr::Position {
        offset: 12,
        lsn: 17,
    };
    let owned = group_resume(&index, 0, None, &first).unwrap();
    assert_eq!(owned, first);
    let mut span = group_cut(&index, 0, Some(owned.to_value()), 12, 100, 4).unwrap();
    assert_eq!(span.end, 16);
    span.end_lsn = 21;
    let absent = group_cut(&index, 1, None, 0, 0, 0).unwrap();
    let bytes = group_index_frame(&index, 7, &[span, absent]).unwrap();
    group_index_accept(&mut index, &bytes).unwrap();
    let local = Position {
        offset: 16,
        lsn: 21,
    };
    assert_eq!(
        group_publish_position(&index, 0, 0, true, Some(12)),
        Ok(Some(local))
    );
    assert_eq!(group_publish_position(&index, 0, 1, false, None), Ok(None));
    assert_eq!(
        group_publish_position(&index, 0, 0, false, None),
        Err(IndexError::LostAssignment)
    );
    assert_eq!(
        group_publish_position(&index, 0, 0, true, Some(13)),
        Err(IndexError::LostAssignment)
    );
    let paused = group_cut(&index, 0, None, 0, 0, 0).unwrap();
    let next = group_cut(&index, 1, Some(first.to_value()), 12, i64::MAX, i64::MAX).unwrap();
    assert_eq!(next.end, i64::MAX);
    let bytes = group_index_frame(&index, 8, &[paused, next]).unwrap();
    group_index_accept(&mut index, &bytes).unwrap();
    let ahead = Position {
        offset: 18,
        lsn: 25,
    };
    let tied = Position { offset: 16, lsn: 3 };
    for committed in [None, Some(first.to_value()), Some(tied)] {
        assert_eq!(
            group_resume(&index, 0, committed, &first)
                .unwrap()
                .to_value(),
            local
        );
    }
    assert_eq!(
        group_resume(&index, 0, Some(ahead), &first)
            .unwrap()
            .to_value(),
        ahead
    );
    assert_eq!(
        group_cut(&index, 0, Some(local), 17, 20, 1),
        Err(IndexError::OffsetExpired)
    );
}
