//! `Atomic[T]` cells in exported handles (#4536) end to end:
//! `vesper/atoms.ves` linked through the committed `port/atoms.rs`. The
//! handle's view hands Rust each cell as a `core::sync::atomic` type; the
//! library's functions update the same cell with Vesper's own atomic
//! operations. Vesper build only.
#![cfg(feature = "vesper-port")]

use std::sync::atomic::Ordering::{self, AcqRel, Acquire, Relaxed, Release, SeqCst};
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicI64, AtomicU8, AtomicU64, AtomicUsize};
use std::sync::{Arc, Barrier, Mutex};
use vesper_port_pilot::atoms::{self, Cells};

/// The library's allocation counter is global: tests that allocate take
/// turns, so each can check that it freed everything it made.
static LIVE: Mutex<()> = Mutex::new(());

fn settled<R>(f: impl FnOnce() -> R) -> R {
    let _turn = LIVE.lock().unwrap_or_else(|e| e.into_inner());
    let before = atoms::live_allocations();
    let r = f();
    assert_eq!(
        atoms::live_allocations(),
        before,
        "Vesper allocations leaked"
    );
    r
}

/// A deterministic generator (splitmix64) for operand streams.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// An operand biased toward edge values, where wrapping shows.
    fn operand(&mut self) -> u64 {
        match self.next() % 6 {
            0 => 0,
            1 => u64::MAX,
            2 => 1u64 << (self.next() % 64),
            3 => self.next() % 8,
            _ => self.next(),
        }
    }
}

const EDGE_STEPS: usize = 4000;
const THREADS: usize = 8;
const ROUNDS_PER_THREAD: u64 = 20_000;

#[test]
fn handle_cells_are_rust_atomics() {
    settled(|| {
        let cells = atoms::cells_new(77);
        let view = cells.as_ref();
        assert_eq!(view.plain(), 77);
        assert_eq!(view.hits().load(SeqCst), 0);
        assert!(!view.flag().load(SeqCst));
        // A store through Rust is what Vesper's load reads, and back.
        view.hits().store(41, Release);
        assert_eq!(atoms::hits_load(&cells), 41);
        assert_eq!(atoms::hits_add(&cells, 1), 41);
        assert_eq!(view.hits().load(Acquire), 42);
        view.flag().store(true, SeqCst);
        assert!(atoms::flag_load(&cells));
        atoms::delta_store(&cells, -5);
        assert_eq!(view.delta().load(SeqCst), -5);
        assert_eq!(atoms::cells_plain(&cells), 77);
    });
}

#[test]
fn dropping_a_handle_frees_its_cells() {
    // `settled` fails if the six one-element cells leak.
    settled(|| {
        for _ in 0..16 {
            let cells = atoms::cells_new(1);
            atoms::hits_add(&cells, 3);
        }
    });
}

/// Run `steps` random operations on the `u64` cell through Vesper and on a
/// Rust `AtomicU64` model, comparing every result and the final value.
#[test]
fn u64_operations_match_rust_atomics() {
    settled(|| {
        let cells = atoms::cells_new(0);
        let model = AtomicU64::new(0);
        let mut rng = Rng(0x5eed);
        for step in 0..EDGE_STEPS {
            let (v, w) = (rng.operand(), rng.operand());
            match rng.next() % 9 {
                0 => assert_eq!(atoms::hits_load(&cells), model.load(Acquire), "load {step}"),
                1 => {
                    atoms::hits_store(&cells, v);
                    model.store(v, Release);
                }
                2 => assert_eq!(
                    atoms::hits_swap(&cells, v),
                    model.swap(v, AcqRel),
                    "swap {step}"
                ),
                3 => {
                    // Half the compare-exchanges name the value actually held.
                    let current = if w.is_multiple_of(2) {
                        model.load(Relaxed)
                    } else {
                        w
                    };
                    assert_eq!(
                        atoms::hits_cas(&cells, current, v),
                        model.compare_exchange(current, v, AcqRel, Acquire),
                        "compare_exchange {step}"
                    );
                }
                4 => assert_eq!(
                    atoms::hits_add(&cells, v),
                    model.fetch_add(v, Relaxed),
                    "add {step}"
                ),
                5 => assert_eq!(
                    atoms::hits_sub(&cells, v),
                    model.fetch_sub(v, Relaxed),
                    "sub {step}"
                ),
                6 => assert_eq!(
                    atoms::hits_and(&cells, v),
                    model.fetch_and(v, SeqCst),
                    "and {step}"
                ),
                7 => assert_eq!(
                    atoms::hits_or(&cells, v),
                    model.fetch_or(v, SeqCst),
                    "or {step}"
                ),
                _ => assert_eq!(
                    atoms::hits_xor(&cells, v),
                    model.fetch_xor(v, SeqCst),
                    "xor {step}"
                ),
            }
            // Rust's view of the Vesper cell is the model's value too.
            assert_eq!(
                cells.as_ref().hits().load(SeqCst),
                model.load(SeqCst),
                "view {step}"
            );
        }
    });
}

#[test]
fn bool_operations_match_rust_atomics() {
    settled(|| {
        let cells = atoms::cells_new(0);
        let model = AtomicBool::new(false);
        let mut rng = Rng(0xb001);
        for step in 0..EDGE_STEPS {
            let v = rng.next().is_multiple_of(2);
            let w = rng.next().is_multiple_of(2);
            match rng.next() % 7 {
                0 => assert_eq!(atoms::flag_load(&cells), model.load(SeqCst), "load {step}"),
                1 => {
                    atoms::flag_store(&cells, v);
                    model.store(v, SeqCst);
                }
                2 => assert_eq!(
                    atoms::flag_swap(&cells, v),
                    model.swap(v, SeqCst),
                    "swap {step}"
                ),
                3 => assert_eq!(
                    atoms::flag_cas(&cells, w, v),
                    model.compare_exchange(w, v, SeqCst, SeqCst),
                    "compare_exchange {step}"
                ),
                4 => assert_eq!(
                    atoms::flag_and(&cells, v),
                    model.fetch_and(v, SeqCst),
                    "and {step}"
                ),
                5 => assert_eq!(
                    atoms::flag_or(&cells, v),
                    model.fetch_or(v, SeqCst),
                    "or {step}"
                ),
                _ => assert_eq!(
                    atoms::flag_xor(&cells, v),
                    model.fetch_xor(v, SeqCst),
                    "xor {step}"
                ),
            }
            assert_eq!(
                cells.as_ref().flag().load(SeqCst),
                model.load(SeqCst),
                "view {step}"
            );
        }
    });
}

#[test]
fn narrow_and_signed_cells_wrap_at_their_own_width() {
    settled(|| {
        let cells = atoms::cells_new(0);
        let view = cells.as_ref();
        let (delta, slots, small, mid) = (
            AtomicI64::new(0),
            AtomicUsize::new(0),
            AtomicU8::new(0),
            AtomicI32::new(0),
        );
        let mut rng = Rng(0x71de);
        for step in 0..EDGE_STEPS {
            let v = rng.operand();
            // Each Vesper kind reads and writes only its own width.
            assert_eq!(
                atoms::small_add(&cells, v as u8),
                small.fetch_add(v as u8, SeqCst),
                "u8 {step}"
            );
            assert_eq!(
                atoms::mid_add(&cells, v as i32),
                mid.fetch_add(v as i32, SeqCst),
                "i32 {step}"
            );
            assert_eq!(
                atoms::delta_add(&cells, v as i64),
                delta.fetch_add(v as i64, SeqCst),
                "i64 {step}"
            );
            assert_eq!(
                atoms::slots_add(&cells, v as usize),
                slots.fetch_add(v as usize, SeqCst),
                "usize {step}"
            );
            assert_eq!(view.small().load(SeqCst), small.load(SeqCst));
            assert_eq!(view.mid().load(SeqCst), mid.load(SeqCst));
            assert_eq!(view.delta().load(SeqCst), delta.load(SeqCst));
            assert_eq!(view.slots().load(SeqCst), slots.load(SeqCst));
        }
        // The edges of each width, through both sides.
        view.small().store(250, SeqCst);
        assert_eq!(atoms::small_add(&cells, 10), 250);
        assert_eq!(view.small().load(SeqCst), 4);
        assert_eq!(atoms::small_swap(&cells, 9), 4);
        atoms::mid_store(&cells, i32::MAX);
        assert_eq!(atoms::mid_add(&cells, 1), i32::MAX);
        assert_eq!(view.mid().load(SeqCst), i32::MIN);
        assert_eq!(atoms::mid_load(&cells), i32::MIN);
        view.delta().store(i64::MIN, SeqCst);
        assert_eq!(atoms::delta_cas(&cells, i64::MIN, i64::MAX), Ok(i64::MIN));
        assert_eq!(atoms::delta_cas(&cells, 0, 1), Err(i64::MAX));
        assert_eq!(atoms::delta_load(&cells), i64::MAX);
        assert_eq!(atoms::small_load(&cells), 9);
        assert_eq!(atoms::slots_load(&cells), slots.load(SeqCst));
    });
}

/// Run `body(thread)` on `THREADS` threads released together.
fn race(cells: &Arc<Cells>, body: impl Fn(usize, &Cells) + Send + Sync + 'static) {
    let body = Arc::new(body);
    let start = Arc::new(Barrier::new(THREADS));
    let threads = (0..THREADS)
        .map(|t| {
            let (cells, body, start) = (cells.clone(), body.clone(), start.clone());
            std::thread::spawn(move || {
                start.wait();
                body(t, &cells);
            })
        })
        .collect::<Vec<_>>();
    for t in threads {
        t.join().expect("worker panicked");
    }
}

/// Vesper and Rust threads add to one cell: no update is lost.
#[test]
fn vesper_and_rust_threads_race_on_one_counter() {
    settled(|| {
        let cells = Arc::new(atoms::cells_new(0));
        race(&cells, |t, cells| match t % 4 {
            // Vesper: one call per increment, so calls interleave.
            0 => (0..ROUNDS_PER_THREAD).for_each(|_| {
                atoms::hits_add(cells, 1);
            }),
            // Vesper: a loop inside one call, so the threads overlap in Vesper.
            1 => atoms::hits_add_many(cells, ROUNDS_PER_THREAD),
            // Rust: the view's own atomic.
            2 => (0..ROUNDS_PER_THREAD).for_each(|_| {
                cells.as_ref().hits().fetch_add(1, Relaxed);
            }),
            // Vesper compare-exchange loop against everyone's fetch_add.
            _ => {
                atoms::hits_bump_cas(cells, ROUNDS_PER_THREAD);
            }
        });
        assert_eq!(atoms::hits_load(&cells), THREADS as u64 * ROUNDS_PER_THREAD);
    });
}

/// Compare-exchange from both languages elects exactly one owner per round.
#[test]
fn compare_exchange_elects_one_owner_across_languages() {
    const ROUNDS: u64 = 2_000;
    settled(|| {
        let cells = Arc::new(atoms::cells_new(0));
        let wins = Arc::new(AtomicU64::new(0));
        let counted = wins.clone();
        race(&cells, move |t, cells| {
            for round in 0..ROUNDS {
                // The cell holds `round` until some thread advances it.
                let claimed = if t % 2 == 0 {
                    atoms::hits_cas(cells, round, round + 1).is_ok()
                } else {
                    cells
                        .as_ref()
                        .hits()
                        .compare_exchange(round, round + 1, AcqRel, Acquire)
                        .is_ok()
                };
                if claimed {
                    counted.fetch_add(1, Relaxed);
                }
                // Wait for the winner so the next round starts from `round + 1`.
                while atoms::hits_load(cells) <= round {
                    std::hint::spin_loop();
                }
            }
        });
        assert_eq!(wins.load(SeqCst), ROUNDS);
        assert_eq!(atoms::hits_load(&cells), ROUNDS);
    });
}

/// A latch toggled from both sides ends where the parity says.
#[test]
fn latch_toggles_from_both_languages_keep_parity() {
    settled(|| {
        let cells = Arc::new(atoms::cells_new(0));
        race(&cells, |t, cells| {
            for _ in 0..ROUNDS_PER_THREAD {
                if t % 2 == 0 {
                    atoms::flag_xor(cells, true);
                } else {
                    cells.as_ref().flag().fetch_xor(true, SeqCst);
                }
            }
        });
        // `ROUNDS_PER_THREAD` is even, so every thread toggles an even count.
        assert!(!atoms::flag_load(&cells));
    });
}

/// Handles are `Send + Sync`: a view on another thread reads a cell a
/// worker moves, and dropping the last `Arc` frees the cells.
#[test]
fn handles_move_and_share_across_threads() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<Cells>();
    settled(|| {
        let cells = Arc::new(atoms::cells_new(5));
        let reader = {
            let cells = cells.clone();
            std::thread::spawn(move || {
                while Cells::as_ref(&cells).hits().load(Ordering::Acquire) < 1000 {
                    std::hint::spin_loop();
                }
                Cells::as_ref(&cells).plain()
            })
        };
        atoms::hits_add_many(&cells, 1000);
        assert_eq!(reader.join().unwrap(), 5);
    });
}

// Sequences of atomic cells (a `ChunkSeq[Atomic[T]]` field of `Ring`): the
// view hands Rust an `AtomicSeq`, every slot a `core::sync::atomic` type.

const RING_CAP: u64 = 64;
const RING_STEPS: usize = 6000;
const RING_THREADS: usize = 8;
const RING_ROUNDS: u64 = 5_000;

#[test]
fn ring_slots_are_rust_atomics_in_place() {
    settled(|| {
        let ring = atoms::ring_new(RING_CAP);
        assert_eq!(atoms::ring_cap(&ring), RING_CAP);
        let view = atoms::Ring::as_ref(&ring);
        assert_eq!(view.mask(), RING_CAP - 1);
        let (slots, marks, narrow) = (view.slots(), view.marks(), view.narrow());
        for seq_len in [slots.len(), marks.len(), narrow.len()] {
            assert_eq!(seq_len as u64, RING_CAP);
        }
        assert!(slots.get(RING_CAP as usize).is_none());
        // A Rust store is what Vesper loads, and back, slot by slot.
        for i in 0..RING_CAP {
            slots.get(i as usize).unwrap().store(i * 3, Release);
        }
        for i in 0..RING_CAP {
            assert_eq!(atoms::slot_load(&ring, i).unwrap(), i * 3);
            assert_eq!(atoms::slot_add(&ring, i, 1).unwrap(), i * 3);
            assert_eq!(slots.get(i as usize).unwrap().load(Acquire), i * 3 + 1);
        }
        // The slots are distinct cells: a write to one leaves the rest.
        atoms::slot_store(&ring, 5, 99).unwrap();
        for (i, slot) in slots.iter().enumerate() {
            let expected = if i == 5 { 99 } else { i as u64 * 3 + 1 };
            assert_eq!(slot.load(SeqCst), expected, "slot {i}");
        }
        // A position wraps through the mask, in Vesper.
        assert_eq!(atoms::slot_load(&ring, RING_CAP + 5).unwrap(), 99);
        // Vesper's own fill and sum agree with the view.
        atoms::ring_fill(&ring, 1000).unwrap();
        let sum: u64 = slots.iter().map(|s| s.load(SeqCst)).sum();
        assert_eq!(atoms::ring_sum(&ring).unwrap(), sum);
        assert_eq!(slots.get(7).unwrap().load(SeqCst), 1007);
        // The bool and i32 buffers.
        marks.get(3).unwrap().store(true, SeqCst);
        assert!(atoms::mark_load(&ring, 3).unwrap());
        assert!(!atoms::mark_load(&ring, 4).unwrap());
        narrow.get(9).unwrap().store(i32::MAX, SeqCst);
        assert_eq!(atoms::narrow_add(&ring, 9, 1).unwrap(), i32::MAX);
        assert_eq!(narrow.get(9).unwrap().load(SeqCst), i32::MIN);
        // The view is a plain `Copy` value.
        let copy = slots;
        assert_eq!(copy.len(), slots.len());
    });
}

#[test]
fn dropping_a_ring_frees_every_slot() {
    // `settled` fails if any of the 3 * `RING_CAP` cells or the buffers leak.
    settled(|| {
        for _ in 0..8 {
            let ring = atoms::ring_new(RING_CAP);
            atoms::slot_add(&ring, 1, 1).unwrap();
        }
        // An empty ring has nothing to free but its buffers.
        drop(atoms::ring_new(0));
    });
}

/// Run random operations on one `u64` slot through Vesper and on a Rust
/// `AtomicU64` model, comparing every result and the final value.
#[test]
fn ring_u64_operations_match_rust_atomics() {
    settled(|| {
        let ring = atoms::ring_new(RING_CAP);
        let models: Vec<AtomicU64> = (0..RING_CAP).map(|_| AtomicU64::new(0)).collect();
        let mut rng = Rng(0x71e6);
        for step in 0..RING_STEPS {
            let slot = rng.next() % RING_CAP;
            let model = &models[slot as usize];
            let (v, w) = (rng.operand(), rng.operand());
            match rng.next() % 9 {
                0 => assert_eq!(
                    atoms::slot_load(&ring, slot).unwrap(),
                    model.load(Acquire),
                    "load {step}"
                ),
                1 => {
                    atoms::slot_store(&ring, slot, v).unwrap();
                    model.store(v, Release);
                }
                2 => assert_eq!(
                    atoms::slot_swap(&ring, slot, v).unwrap(),
                    model.swap(v, AcqRel),
                    "swap {step}"
                ),
                3 => {
                    let current = if w.is_multiple_of(2) {
                        model.load(Relaxed)
                    } else {
                        w
                    };
                    assert_eq!(
                        atoms::slot_cas(&ring, slot, current, v).unwrap(),
                        model.compare_exchange(current, v, AcqRel, Acquire),
                        "compare_exchange {step}"
                    );
                }
                4 => assert_eq!(
                    atoms::slot_add(&ring, slot, v).unwrap(),
                    model.fetch_add(v, Relaxed),
                    "add {step}"
                ),
                5 => assert_eq!(
                    atoms::slot_sub(&ring, slot, v).unwrap(),
                    model.fetch_sub(v, Relaxed),
                    "sub {step}"
                ),
                6 => assert_eq!(
                    atoms::slot_and(&ring, slot, v).unwrap(),
                    model.fetch_and(v, SeqCst),
                    "and {step}"
                ),
                7 => assert_eq!(
                    atoms::slot_or(&ring, slot, v).unwrap(),
                    model.fetch_or(v, SeqCst),
                    "or {step}"
                ),
                _ => assert_eq!(
                    atoms::slot_xor(&ring, slot, v).unwrap(),
                    model.fetch_xor(v, SeqCst),
                    "xor {step}"
                ),
            }
            assert_eq!(
                atoms::Ring::as_ref(&ring)
                    .slots()
                    .get(slot as usize)
                    .unwrap()
                    .load(SeqCst),
                model.load(SeqCst),
                "view {step}"
            );
        }
        for (i, model) in models.iter().enumerate() {
            assert_eq!(
                atoms::Ring::as_ref(&ring)
                    .slots()
                    .get(i)
                    .unwrap()
                    .load(SeqCst),
                model.load(SeqCst),
                "final slot {i}"
            );
        }
    });
}

#[test]
fn ring_bool_and_narrow_slots_match_rust_atomics() {
    settled(|| {
        let ring = atoms::ring_new(RING_CAP);
        let marks: Vec<AtomicBool> = (0..RING_CAP).map(|_| AtomicBool::new(false)).collect();
        let narrow: Vec<AtomicI32> = (0..RING_CAP).map(|_| AtomicI32::new(0)).collect();
        let mut rng = Rng(0xb17e);
        for step in 0..RING_STEPS {
            let slot = rng.next() % RING_CAP;
            let i = slot as usize;
            let v = rng.next().is_multiple_of(2);
            let n = rng.operand() as i32;
            match rng.next() % 5 {
                0 => {
                    atoms::mark_store(&ring, slot, v).unwrap();
                    marks[i].store(v, SeqCst);
                }
                1 => assert_eq!(
                    atoms::mark_swap(&ring, slot, v).unwrap(),
                    marks[i].swap(v, SeqCst),
                    "swap {step}"
                ),
                2 => assert_eq!(
                    atoms::mark_xor(&ring, slot, v).unwrap(),
                    marks[i].fetch_xor(v, SeqCst),
                    "xor {step}"
                ),
                3 => {
                    atoms::narrow_store(&ring, slot, n).unwrap();
                    narrow[i].store(n, SeqCst);
                }
                _ => assert_eq!(
                    atoms::narrow_add(&ring, slot, n).unwrap(),
                    narrow[i].fetch_add(n, SeqCst),
                    "i32 add {step}"
                ),
            }
            let view = atoms::Ring::as_ref(&ring);
            assert_eq!(
                view.marks().get(i).unwrap().load(SeqCst),
                marks[i].load(SeqCst)
            );
            assert_eq!(
                view.narrow().get(i).unwrap().load(SeqCst),
                narrow[i].load(SeqCst)
            );
        }
    });
}

/// Vesper and Rust threads add to the slots of one ring: no update is lost,
/// whether the threads share a slot or each takes its own.
#[test]
fn vesper_and_rust_threads_race_on_ring_slots() {
    settled(|| {
        let ring = Arc::new(atoms::ring_new(RING_CAP));
        let start = Arc::new(Barrier::new(RING_THREADS));
        let threads = (0..RING_THREADS)
            .map(|t| {
                let (ring, start) = (ring.clone(), start.clone());
                std::thread::spawn(move || {
                    start.wait();
                    match t % 4 {
                        // Vesper, one call per increment, all on slot 0.
                        0 => (0..RING_ROUNDS).for_each(|_| {
                            atoms::slot_add(&ring, 0, 1).unwrap();
                        }),
                        // Vesper, a loop inside one call, on slot 0.
                        1 => atoms::slot_add_many(&ring, 0, RING_ROUNDS).unwrap(),
                        // Rust through the view, on slot 0.
                        2 => {
                            let slot = atoms::Ring::as_ref(&ring).slots().get(0).unwrap();
                            (0..RING_ROUNDS).for_each(|_| {
                                slot.fetch_add(1, Relaxed);
                            });
                        }
                        // Each such thread owns slot `t`, mixing both sides.
                        _ => {
                            let slot = atoms::Ring::as_ref(&ring).slots().get(t).unwrap();
                            for round in 0..RING_ROUNDS {
                                if round % 2 == 0 {
                                    atoms::slot_add(&ring, t as u64, 1).unwrap();
                                } else {
                                    slot.fetch_add(1, SeqCst);
                                }
                            }
                        }
                    }
                })
            })
            .collect::<Vec<_>>();
        for t in threads {
            t.join().expect("worker panicked");
        }
        let view = atoms::Ring::as_ref(&ring);
        let sharing = (0..RING_THREADS).filter(|t| t % 4 != 3).count() as u64;
        assert_eq!(atoms::slot_load(&ring, 0).unwrap(), sharing * RING_ROUNDS);
        for t in (0..RING_THREADS).filter(|t| t % 4 == 3) {
            assert_eq!(view.slots().get(t).unwrap().load(SeqCst), RING_ROUNDS);
        }
    });
}

/// A single-producer, multi-consumer hand-off through the ring's slots: the
/// producer publishes through Vesper, consumers claim through Rust
/// compare-exchange, and every value is consumed exactly once.
#[test]
fn ring_hands_values_across_languages_exactly_once() {
    const ITEMS: u64 = 4_000;
    const CONSUMERS: usize = 4;
    const EMPTY: u64 = 0;
    settled(|| {
        let ring = Arc::new(atoms::ring_new(RING_CAP));
        let taken = Arc::new(AtomicU64::new(0));
        let checksum = Arc::new(AtomicU64::new(0));
        let consumers = (0..CONSUMERS)
            .map(|c| {
                let (ring, taken, checksum) = (ring.clone(), taken.clone(), checksum.clone());
                std::thread::spawn(move || {
                    let slots = atoms::Ring::as_ref(&ring).slots();
                    let mut slot = c;
                    while taken.load(Acquire) < ITEMS {
                        let cell = slots.get(slot % RING_CAP as usize).unwrap();
                        let seen = cell.load(Acquire);
                        if seen != EMPTY
                            && cell.compare_exchange(seen, EMPTY, AcqRel, Acquire).is_ok()
                        {
                            checksum.fetch_add(seen, Relaxed);
                            taken.fetch_add(1, AcqRel);
                        }
                        slot += 1;
                    }
                })
            })
            .collect::<Vec<_>>();
        // Values are `1..=ITEMS`: `EMPTY` marks a free slot.
        for value in 1..=ITEMS {
            let position = value % RING_CAP;
            while atoms::slot_cas(&ring, position, EMPTY, value)
                .unwrap()
                .is_err()
            {
                std::hint::spin_loop();
            }
        }
        for c in consumers {
            c.join().expect("consumer panicked");
        }
        assert_eq!(taken.load(SeqCst), ITEMS);
        assert_eq!(checksum.load(SeqCst), ITEMS * (ITEMS + 1) / 2);
    });
}

#[test]
fn rings_are_send_and_sync() {
    fn assert_send_sync<T: Send + Sync>() {}
    assert_send_sync::<atoms::Ring>();
    assert_send_sync::<vesper_port_abi::AtomicSeq<'static, AtomicU64>>();
}
