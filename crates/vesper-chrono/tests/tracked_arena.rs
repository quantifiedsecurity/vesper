//! Kernel-tracked arena checkpoints: raw-pointer stores are caught by the
//! MMU (Linux userfaultfd, Unix mprotect or Windows write watches) and
//! end up in the next delta, which replays onto a `ShardArena` replica and
//! through the flight recorder.
#![cfg(any(target_os = "linux", target_os = "macos", windows))]
use vesper_chrono::arena::{ArenaDelta, ArenaError, ShardArena, rebuild_arena};
use vesper_chrono::ring::{FlightRecorder, RecorderConfig};
use vesper_chrono::tracked_arena::{TrackedArena, TrackedArenaError};
use vesper_fiber_abi::write_watch::page_size;

fn shard() -> usize {
    page_size().max(4096)
}

fn bytes(a: &TrackedArena) -> Vec<u8> {
    let mut out = vec![0; a.len()];
    a.read(0, &mut out).unwrap();
    out
}

fn shard_bytes(a: &ShardArena) -> Vec<u8> {
    let mut out = vec![0; a.len()];
    a.read(0, &mut out).unwrap();
    out
}

#[test]
fn raw_pointer_writes_reach_the_checkpoint_delta() {
    let s = shard();
    let mut arena = TrackedArena::new(6 * s, s).unwrap();
    let mut replica = ShardArena::new(6 * s, s).unwrap();
    let base = arena.as_mut_ptr();
    // SAFETY: in bounds of the live arena; nothing else borrows it.
    unsafe {
        base.add(2 * s + 5).write_volatile(0x42);
        base.add(4 * s).cast::<u32>().write_unaligned(0xdead_beef);
    }
    let d1 = arena.checkpoint().unwrap();
    assert_eq!(d1.epoch, 1);
    let written: Vec<u32> = d1.shards.iter().map(|(i, _)| *i).collect();
    assert_eq!(written, vec![2, 4], "the raw stores were tracked");
    assert_eq!(d1.shards[0].1[5], 0x42);
    ArenaDelta::decode(&d1.encode(), 64)
        .unwrap()
        .apply(&mut replica)
        .unwrap();
    replica.checkpoint();
    assert_eq!(shard_bytes(&replica), bytes(&arena));

    // An epoch with no writes is an empty delta; reads are not writes.
    let _ = bytes(&arena);
    let d2 = arena.checkpoint().unwrap();
    assert!(d2.shards.is_empty());
    d2.apply(&mut replica).unwrap();
    replica.checkpoint();

    // A mix of safe and raw writes, including one spanning two shards.
    arena.write(s - 2, &[7, 7, 7, 7]).unwrap();
    // SAFETY: as above.
    unsafe { arena.as_mut_ptr().add(5 * s + s - 1).write_volatile(9) };
    let d3 = arena.checkpoint().unwrap();
    let written: Vec<u32> = d3.shards.iter().map(|(i, _)| *i).collect();
    assert_eq!(written, vec![0, 1, 5]);
    d3.apply(&mut replica).unwrap();
    replica.checkpoint();
    assert_eq!(shard_bytes(&replica), bytes(&arena));
    if arena.mechanism() == vesper_fiber_abi::write_watch::Mechanism::MprotectFaults {
        assert!(arena.serviced_faults() >= 5);
    }
}

#[cfg(target_os = "linux")]
#[test]
fn async_wp_scans_disjoint_runs_past_one_scan_batch() {
    use vesper_fiber_abi::write_watch::Mechanism;
    // Every other page of these is written: more runs than one scan batch.
    const PAGES: usize = 300;
    let page = shard();
    let arena = match TrackedArena::new_async_wp(PAGES * page, page) {
        Ok(arena) => arena,
        Err(e) => {
            eprintln!("userfaultfd WP unavailable: {e}");
            return;
        }
    };
    // Touch previously absent pages in both implementations.
    let indices: Vec<u32> = (0..PAGES as u32).step_by(2).collect();
    let run = |mut arena: TrackedArena| {
        assert_eq!(arena.mechanism(), Mechanism::AsyncWriteProtect);
        for &index in &indices {
            arena.write(index as usize * page, &[1]).unwrap();
        }
        let delta = arena.checkpoint().unwrap();
        assert_eq!(
            delta.shards.iter().map(|s| s.0).collect::<Vec<_>>(),
            indices
        );
        assert!(arena.checkpoint().unwrap().shards.is_empty());
        assert_eq!(arena.serviced_faults(), 0);
    };
    run(arena);
    #[cfg(all(vesper_port, target_arch = "x86_64"))]
    run(TrackedArena::new_vesper_async_wp(PAGES * page, page).unwrap());
}

#[cfg(all(vesper_port, target_os = "linux", target_arch = "x86_64"))]
#[test]
fn vesper_async_watch_matches_live_rust_epochs_and_replay() {
    use vesper_fiber_abi::write_watch::Mechanism;

    const REQUIRE_WATCH: &str = "VESPER_REQUIRE_UFFD";
    const SHARDS: usize = 4;
    const PAGES_PER_SHARD: usize = 2;
    const SNAPSHOT_HEADER_ALLOWANCE: usize = 128;
    const KEYFRAME_INTERVAL: u64 = 3;
    let page = page_size();
    let size = PAGES_PER_SHARD * page;
    let length = SHARDS * size - 1;
    let rust = TrackedArena::new_async_wp(length, size);
    let vesper = TrackedArena::new_vesper_async_wp(length, size);
    let (mut rust, mut vesper) = match (rust, vesper) {
        (Ok(rust), Ok(vesper)) => (rust, vesper),
        (Err(TrackedArenaError::Os(a)), Err(TrackedArenaError::Os(b)))
            if std::env::var_os(REQUIRE_WATCH).is_none() =>
        {
            eprintln!("userfaultfd WP unavailable. Rust {a}, Vesper {b}");
            return;
        }
        result => panic!("required asynchronous watches failed or disagreed: {result:?}"),
    };
    let run = |arena: &mut TrackedArena| {
        assert_eq!(arena.mechanism(), Mechanism::AsyncWriteProtect);
        let initial = arena.checkpoint_shared().unwrap();
        assert!(initial.delta().shards.is_empty());
        // SAFETY: all stores are inside the live arena with no other writers.
        unsafe {
            let base = arena.as_mut_ptr();
            base.write_volatile(1);
            base.write_volatile(0);
            base.add(length - 1).write_volatile(42);
        }
        // Write both pages of a third shard. Each shard occurs once.
        arena.write(size + page - 1, &[3, 4]).unwrap();
        let second = arena.checkpoint_shared().unwrap();
        let delta = second.delta();
        assert_eq!(
            delta.shards.iter().map(|s| s.0).collect::<Vec<_>>(),
            [0, 1, 3]
        );
        assert_eq!(second.shared_with(&initial), 1);
        assert_eq!(initial.shard(1).unwrap()[page], 0);
        let quiet = arena.checkpoint_shared().unwrap();
        assert_eq!(quiet.shared_with(&second), SHARDS);
        assert!(quiet.delta().shards.is_empty());

        arena.restore(&initial.keyframe()).unwrap();
        assert_eq!(bytes(arena), vec![0; length]);
        arena.apply(&delta).unwrap();
        assert_eq!(bytes(arena)[length - 1], 42);
        assert!(arena.checkpoint().unwrap().shards.is_empty());

        let mut recorder = FlightRecorder::new(RecorderConfig {
            snapshot_slots: SHARDS,
            snapshot_image_bytes: SHARDS * size + SNAPSHOT_HEADER_ALLOWANCE,
            ..RecorderConfig::small()
        })
        .unwrap();
        let (_, key) = arena.capture(&mut recorder, 0, KEYFRAME_INTERVAL).unwrap();
        arena.write(size, &[5]).unwrap();
        let (_, next) = arena.capture(&mut recorder, 1, KEYFRAME_INTERVAL).unwrap();
        assert!(key.keyframe && !next.keyframe);
        assert_eq!(next.shards.len(), 1);
        assert_eq!(arena.serviced_faults(), 0);
        (delta, key, next, bytes(arena))
    };
    assert_eq!(run(&mut vesper), run(&mut rust));
}

#[test]
fn snapshot_epochs_rebuild_and_restore() {
    let s = shard();
    let mut arena = TrackedArena::new(4 * s, s).unwrap();
    let mut recorder = FlightRecorder::new(RecorderConfig {
        snapshot_slots: 8,
        snapshot_image_bytes: 4 * (s + 4) + 128,
        ..RecorderConfig::small()
    })
    .unwrap();
    let mut images = vec![];
    for round in 0..6u8 {
        // SAFETY: in bounds of the live arena.
        unsafe {
            arena
                .as_mut_ptr()
                .add(usize::from(round % 4) * s + usize::from(round))
                .write_volatile(round + 1)
        };
        let (_, image) = arena.capture(&mut recorder, u64::from(round), 3).unwrap();
        assert_eq!(image.keyframe, round % 3 == 0, "round {round}");
        images.push(image.encode());
    }
    let rebuilt = rebuild_arena(images.iter().map(Vec::as_slice), 64).unwrap();
    assert_eq!(shard_bytes(&rebuilt), bytes(&arena));
    assert_eq!(rebuilt.epoch(), arena.epoch());

    // Restore to the epoch-4 keyframe: later raw writes are discarded and
    // the next delta follows it.
    let key = ArenaDelta::decode(&images[3], 64).unwrap();
    assert!(key.keyframe && key.epoch == 4);
    // SAFETY: as above.
    unsafe { arena.as_mut_ptr().add(3 * s + 1).write_volatile(0xff) };
    arena.restore(&key).unwrap();
    assert_eq!(arena.epoch(), 4);
    let mut replica = ShardArena::new(4 * s, s).unwrap();
    key.apply(&mut replica).unwrap();
    replica.checkpoint();
    assert_eq!(shard_bytes(&replica), bytes(&arena));
    arena.write(2 * s, &[5]).unwrap();
    let next = arena.checkpoint().unwrap();
    assert_eq!(next.epoch, 5);
    assert_eq!(next.shards.len(), 1);
    next.apply(&mut replica).unwrap();
    assert_eq!(shard_bytes(&replica), bytes(&arena));

    // A tracked arena replays deltas too.
    let mut copy = TrackedArena::new(4 * s, s).unwrap();
    copy.apply(&key).unwrap();
    copy.apply(&next).unwrap();
    assert_eq!(bytes(&copy), bytes(&arena));
    assert!(matches!(
        copy.apply(&next),
        Err(TrackedArenaError::Arena(ArenaError::EpochMismatch { .. }))
    ));
}

#[test]
fn bad_geometry_and_bounds_are_typed_errors() {
    let s = shard();
    assert!(matches!(
        TrackedArena::new(4 * s, s / 2),
        Err(TrackedArenaError::Arena(ArenaError::BadGeometry { .. }))
    ));
    assert!(TrackedArena::new(0, s).is_err());
    assert!(TrackedArena::new(s, 3 * s).is_err());
    let mut a = TrackedArena::new(s + 1, s).unwrap();
    assert_eq!(a.shard_count(), 2);
    assert!(matches!(
        a.write(s, &[1, 2]),
        Err(TrackedArenaError::Arena(ArenaError::OutOfBounds { .. }))
    ));
    let other = TrackedArena::new(2 * s, s).unwrap().keyframe().unwrap();
    assert!(matches!(
        a.apply(&other),
        Err(TrackedArenaError::Arena(ArenaError::ShapeMismatch))
    ));
    let delta = a.checkpoint().unwrap();
    assert!(matches!(
        a.restore(&delta),
        Err(TrackedArenaError::Arena(ArenaError::NoKeyframe))
    ));
}

#[test]
fn a_rejected_capture_hands_the_image_back_for_retry() {
    let s = shard();
    let mut arena = TrackedArena::new(4 * s, s).unwrap();
    arena.write(s, &[1]).unwrap();
    // Too small for a keyframe of four shards.
    let mut small = FlightRecorder::new(RecorderConfig {
        snapshot_image_bytes: s,
        ..RecorderConfig::small()
    })
    .unwrap();
    let Err(TrackedArenaError::NotRecorded { image, .. }) = arena.capture(&mut small, 0, 10) else {
        panic!("expected the recorder to reject the keyframe")
    };
    assert!(image.keyframe && image.epoch == 1);
    let mut big = FlightRecorder::new(RecorderConfig {
        snapshot_slots: 8,
        snapshot_image_bytes: 4 * (s + 4) + 128,
        ..RecorderConfig::small()
    })
    .unwrap();
    big.capture_snapshot(0, &image.encode()).unwrap();
    arena.write(2 * s, &[2]).unwrap();
    let (_, next) = arena.capture(&mut big, 1, 10).unwrap();
    assert_eq!(next.epoch, 2);
    let rebuilt = rebuild_arena(
        [image.encode(), next.encode()].iter().map(Vec::as_slice),
        64,
    )
    .unwrap();
    assert_eq!(shard_bytes(&rebuilt), bytes(&arena));
}

#[test]
fn shared_checkpoints_preserve_old_bytes_and_refresh_only_dirty_shards() {
    let s = shard();
    let mut arena = TrackedArena::new(3 * s, s).unwrap();
    arena.write(s, &[7]).unwrap();
    let first = arena.checkpoint_shared().unwrap();
    assert_eq!(first.delta().shards.len(), 1);
    // SAFETY: in bounds of the live mapping, outside any borrowed slice.
    unsafe {
        arena.as_mut_ptr().add(s).write_volatile(9);
    }
    let second = arena.checkpoint_shared().unwrap();
    assert_eq!(second.shared_with(&first), 2);
    assert_eq!(second.shard(1).unwrap()[0], 9);
    assert_eq!(first.shard(1).unwrap()[0], 7);
    let quiet = arena.checkpoint_shared().unwrap();
    assert_eq!(quiet.shared_with(&second), 3);
    assert!(quiet.delta().shards.is_empty());
    arena.restore(&first.keyframe()).unwrap();
    assert_eq!(arena.checkpoint_shared().unwrap().shard(1).unwrap()[0], 7);
    arena.write(0, &[8]).unwrap();
    arena.checkpoint().unwrap();
    let last = arena.checkpoint_shared().unwrap();
    drop(arena);
    assert_eq!(last.shard(0).unwrap()[0], 8);
    assert_eq!(second.shard(1).unwrap()[0], 9);
}
