use std::collections::BTreeSet;
use vesper_simpulse::Workers;

#[test]
fn half_steals_are_capped_fifo_and_exclude_pins_and_lifo_slots() {
    for (size, batch) in [(1, 1), (2, 1), (5, 3), (65, 32)] {
        let mut pool = Workers::new(42, 3);
        // Seed 42's first worker is not worker 0.
        let pinned = pool.spawn(0, true, false);
        let slot = pool.spawn(0, false, true);
        let first = pool.spawn(0, false, false);
        for _ in 1..size {
            pool.spawn(0, false, false);
        }
        let mut seen = BTreeSet::new();
        for _ in 0..1000 {
            let d = pool.next();
            if d.task == 0 {
                continue;
            }
            if seen.is_empty() {
                assert_eq!((d.task, d.victim, d.stolen), (first, 0, batch));
            }
            if d.task == pinned || d.task == slot {
                assert_eq!(d.worker, 0);
                assert_eq!(d.pinned, d.task == pinned);
            }
            assert!(seen.insert(d.task));
            assert_eq!(pool.next().task, 0);
            assert!(pool.retire(false));
            assert!(!pool.retire(true));
        }
        assert_eq!(seen, (1..=size + 2).collect());
    }
}

#[test]
fn yielded_pins_keep_their_home_and_displaced_slots_become_portable() {
    let mut pool = Workers::new(42, 3);
    let pin = pool.spawn(0, true, true);
    let displaced = pool.spawn(0, false, true);
    let current = pool.spawn(0, false, true);
    let first = pool.next();
    assert_eq!((first.task, first.stolen), (displaced, 1));
    pool.retire(false);
    let mut resumed = 0;
    for _ in 0..100 {
        let pick = pool.next();
        if pick.task == 0 {
            continue;
        }
        assert_eq!(pick.worker, 0);
        if pick.task == pin {
            assert!(pick.pinned);
            resumed += 1;
        } else {
            assert_eq!(pick.task, current);
        }
        pool.retire(pick.task == pin);
    }
    assert!(resumed > 1);
}

#[test]
fn a_hot_slot_cannot_starve_local_or_injected_work() {
    const STREAK: usize = 3;
    const INJECTOR_PERIOD: usize = 61;
    let mut pool = Workers::new(0, 1);
    let injected = pool.inject();
    let local = pool.spawn(0, false, false);
    let mut slot = pool.spawn(0, false, true);
    for tick in 1..=INJECTOR_PERIOD {
        let d = pool.next();
        if tick == INJECTOR_PERIOD {
            assert_eq!(d.task, injected);
        } else if tick.is_multiple_of(STREAK + 1) {
            assert_eq!(d.task, local);
        } else {
            assert_eq!(d.task, slot);
            slot = pool.spawn(0, false, true);
        }
        assert!(pool.retire(d.task == local));
    }
}

#[test]
fn repeated_worker_choices_preserve_every_yielded_task() {
    const WORKERS: u64 = 4;
    const TASKS: u64 = 96;
    const STEPS_PER_TASK: usize = 4;
    const MAX_ATTEMPTS: usize = 4096;
    let trace = |seed| {
        let mut pool = Workers::new(seed, WORKERS);
        assert_eq!(pool.spawn(WORKERS, false, false), 0);
        let mut remaining = vec![STEPS_PER_TASK; TASKS as usize];
        for id in 1..=TASKS {
            assert_eq!(pool.spawn(0, false, false), id);
        }
        let mut picks = Vec::new();
        for _ in 0..MAX_ATTEMPTS {
            let pick = pool.next();
            if pick.task == 0 {
                continue;
            }
            let left = &mut remaining[pick.task as usize - 1];
            assert!(*left > 0);
            *left -= 1;
            picks.push((pick.task, pick.worker, pick.victim, pick.stolen));
            assert!(pool.retire(*left > 0));
            if remaining.iter().all(|&n| n == 0) {
                return picks;
            }
        }
        panic!("lost runnable tasks: {remaining:?}");
    };
    assert_eq!(trace(42), trace(42));
    assert_ne!(trace(42), trace(43));
}

#[test]
fn parked_jobs_keep_their_identity_and_can_be_woken_only_once() {
    const WORKERS: u64 = 4;
    const OWNER: u64 = 2;
    const ATTEMPTS: usize = 128;
    let mut pool = Workers::new(42, WORKERS);
    for pinned in [true, false] {
        let id = pool.spawn(OWNER, pinned, false);
        assert!(!pool.wake(id));
        let dispatch = |pool: &mut Workers| {
            (0..ATTEMPTS)
                .map(|_| pool.next())
                .find(|p| p.task != 0)
                .unwrap()
        };
        assert_eq!(dispatch(&mut pool).task, id);
        assert!(pool.park());
        assert!(!pool.park());
        assert!((0..ATTEMPTS).all(|_| pool.next().task == 0));
        assert!(!pool.wake(0) && !pool.wake(id + 1));
        assert!(pool.wake(id));
        assert!(!pool.wake(id));
        let picked = dispatch(&mut pool);
        assert_eq!((picked.task, picked.pinned), (id, pinned));
        if pinned {
            assert_eq!(picked.worker, OWNER);
        }
        assert!(pool.retire(false));
        assert!(!pool.wake(id));
    }
}
