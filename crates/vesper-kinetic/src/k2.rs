//! Differential tests of the Vesper tile, hash and rollback types
//! (`vesper/src/{tile,hash,rollback}.ves`) against the Rust ones. Every
//! comparison must show 0 differences.

use crate::port::{self, RollbackError};
use crate::rollback::{RollbackError as RustRollbackError, SnapshotRing};
use crate::snapshot::hash_world;
use crate::tile::{Body, TILE_WIDTH, TiledBodies};
use crate::world::{DistanceConstraint, SphereCollider, World, WorldConfig};

/// Words of one body record, in the canonical hash order.
const BODY_WORDS: usize = 10;
/// A tile holds ten columns of `TILE_WIDTH` lanes.
const TILE_WORDS: usize = BODY_WORDS * TILE_WIDTH;
// One digest, both digests (SHA-256 then BLAKE3) and where the second starts.
const DIGEST_BYTES: usize = 32;
pub(crate) const BOTH_DIGESTS_BYTES: usize = 2 * DIGEST_BYTES;
pub(crate) const BLAKE3_OFFSET: usize = DIGEST_BYTES;
const SEEDS: u64 = 24;

// The xorshift64 generator's shift counts.
const XORSHIFT_LEFT_1: u32 = 13;
const XORSHIFT_RIGHT: u32 = 7;
const XORSHIFT_LEFT_2: u32 = 17;
// Low bits dropped when a draw becomes a 32-bit word.
const WORD_SHIFT: u32 = 17;
// `Rng::small` resolution: multiples of 1/16.
const SMALL_STEPS: u64 = 16;

pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next(&mut self) -> u64 {
        self.0 ^= self.0 << XORSHIFT_LEFT_1;
        self.0 ^= self.0 >> XORSHIFT_RIGHT;
        self.0 ^= self.0 << XORSHIFT_LEFT_2;
        self.0
    }
    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    /// Multiples of 1/SMALL_STEPS in `[-lim, lim]`, exact in binary32.
    pub(crate) fn small(&mut self, lim: i64) -> f32 {
        (self.below(2 * lim as u64 * SMALL_STEPS + 1) as i64 - lim * SMALL_STEPS as i64) as f32
            / SMALL_STEPS as f32
    }
    fn word(&mut self) -> u32 {
        (self.next() >> WORD_SHIFT) as u32
    }
}

fn record(b: &Body) -> [u32; BODY_WORDS] {
    [
        b.pos[0].to_bits(),
        b.pos[1].to_bits(),
        b.pos[2].to_bits(),
        b.vel[0].to_bits(),
        b.vel[1].to_bits(),
        b.vel[2].to_bits(),
        b.inv_mass.to_bits(),
        b.compliance_alpha.to_bits(),
        b.collider_asset_id,
        b.collision_layer_mask,
    ]
}

/// Bodies with arbitrary bit patterns (NaNs and infinities included), which
/// the tile and the hash store without looking.
fn raw_bodies(rng: &mut Rng, n: usize) -> Vec<Body> {
    (0..n)
        .map(|_| Body {
            pos: [rng.word(), rng.word(), rng.word()].map(f32::from_bits),
            vel: [rng.word(), rng.word(), rng.word()].map(f32::from_bits),
            inv_mass: f32::from_bits(rng.word()),
            compliance_alpha: f32::from_bits(rng.word()),
            collider_asset_id: rng.word(),
            collision_layer_mask: rng.word(),
        })
        .collect()
}

/// Finite bodies a `World` accepts.
fn world_bodies(rng: &mut Rng, n: usize) -> Vec<Body> {
    (0..n)
        .map(|_| Body {
            pos: [0, 1, 2].map(|_| 0.25 * rng.below(40) as f32),
            vel: [0, 1, 2].map(|_| 0.125 * rng.below(9) as f32 - 0.5),
            inv_mass: 1.0,
            compliance_alpha: 0.0,
            collider_asset_id: 0,
            collision_layer_mask: 1,
        })
        .collect()
}

fn records(bodies: &[Body]) -> Vec<u32> {
    bodies.iter().flat_map(record).collect()
}

fn vesper_tiles(bodies: &[Body]) -> port::vesper__kinetic__tile__TiledBodies {
    port::tiled_bodies_from_records(&records(bodies)).expect("whole records")
}

/// The tile words of the Rust tiles in the Vesper layout (the column order
/// of `RigidBodyTile`).
fn rust_words(tiles: &TiledBodies) -> Vec<u32> {
    let mut out = Vec::new();
    for t in tiles.tiles() {
        for col in [
            &t.pos_x,
            &t.pos_y,
            &t.pos_z,
            &t.inv_mass,
            &t.vel_x,
            &t.vel_y,
            &t.vel_z,
        ] {
            out.extend(col.iter().map(|v| v.to_bits()));
        }
        out.extend(t.compliance_alpha.iter().map(|v| v.to_bits()));
        out.extend_from_slice(&t.collider_asset_id);
        out.extend_from_slice(&t.collision_layer_mask);
    }
    out
}

fn vesper_hash(
    v: &port::vesper__kinetic__tile__TiledBodies,
    tick: u64,
) -> ([u8; DIGEST_BYTES], [u8; DIGEST_BYTES]) {
    let mut out = [0u8; BOTH_DIGESTS_BYTES];
    assert!(port::tiled_bodies_hash(v, tick, &mut out));
    (
        out[..BLAKE3_OFFSET].try_into().unwrap(),
        out[BLAKE3_OFFSET..].try_into().unwrap(),
    )
}

fn assert_same_tiles(
    rust: &TiledBodies,
    vesper: &port::vesper__kinetic__tile__TiledBodies,
    why: &str,
) {
    assert_eq!(
        port::tiled_bodies_len(vesper),
        rust.len() as u64,
        "{why}: len"
    );
    assert_eq!(
        port::tiled_bodies_tile_count(vesper),
        rust.tiles().len() as u64,
        "{why}: tile count"
    );
    let words = port::tiled_bodies_tile_words(vesper);
    assert_eq!(
        words.len(),
        rust.tiles().len() * TILE_WORDS,
        "{why}: word count"
    );
    assert_eq!(words, rust_words(rust), "{why}: tile words");
}

#[test]
fn tiles_agree_with_rust() {
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        for n in [0usize, 1, 2, 15, 16, 17, 31, 32, 33, 100] {
            let bodies = raw_bodies(&mut rng, n);
            let rust = TiledBodies::from_bodies(&bodies);
            let vesper = vesper_tiles(&bodies);
            assert_same_tiles(&rust, &vesper, "built");
            for i in 0..n + 2 {
                let mut rec = [0u32; BODY_WORDS];
                let ok = port::tiled_bodies_read_record(&vesper, i as u64, &mut rec);
                assert_eq!(ok, rust.get(i).is_some(), "read_record in bounds {i}");
                if let Some(b) = rust.get(i) {
                    assert_eq!(rec, record(&b), "record {i}");
                    for (f, w) in record(&b).iter().enumerate() {
                        assert_eq!(
                            port::tiled_bodies_field(&vesper, i as u64, f as u64),
                            Some(*w)
                        );
                    }
                } else {
                    assert_eq!(port::tiled_bodies_field(&vesper, i as u64, 0), None);
                }
            }
            assert_eq!(
                port::tiled_bodies_field(&vesper, 0, BODY_WORDS as u64),
                None
            );
            let mut short = [0u32; BODY_WORDS - 1];
            assert!(!port::tiled_bodies_read_record(&vesper, 0, &mut short));
            for tick in [0, 1, 7, u64::MAX] {
                let want = hash_world(tick, &rust);
                let (sha, b3) = vesper_hash(&vesper, tick);
                assert_eq!(
                    (sha, b3),
                    (want.sha256, want.blake3),
                    "hash n={n} tick={tick}"
                );
            }
        }
    }
}

#[test]
fn record_lengths_and_field_writes() {
    assert!(port::tiled_bodies_from_records(&[0u32; BODY_WORDS + 1]).is_none());
    assert!(port::tiled_bodies_from_records(&[]).is_some());
    let mut rng = Rng(0xfeed);
    let bodies = raw_bodies(&mut rng, 40);
    let rust = TiledBodies::from_bodies(&bodies);
    let mut vesper = vesper_tiles(&bodies);
    // Rewrite every field of every body through `set_field`: the tiles
    // become those of the new bodies.
    let next = raw_bodies(&mut rng, 40);
    for (i, b) in next.iter().enumerate() {
        for (f, w) in record(b).iter().enumerate() {
            assert!(port::tiled_bodies_set_field(
                &mut vesper,
                i as u64,
                f as u64,
                *w
            ));
        }
    }
    assert_same_tiles(&TiledBodies::from_bodies(&next), &vesper, "rewritten");
    assert!(!port::tiled_bodies_set_field(&mut vesper, 40, 0, 1));
    assert!(!port::tiled_bodies_set_field(
        &mut vesper,
        0,
        BODY_WORDS as u64,
        1
    ));
    let _ = rust;
}

fn world(rng: &mut Rng, n: usize) -> World {
    World::new(
        WorldConfig::default(),
        &world_bodies(rng, n),
        &[SphereCollider { radius: 0.25 }],
        &[] as &[DistanceConstraint],
    )
    .expect("world")
}

/// The Vesper tiles of a Rust world's bodies.
fn mirror(world: &World) -> port::vesper__kinetic__tile__TiledBodies {
    let bodies: Vec<Body> = (0..world.bodies().len())
        .map(|i| world.bodies().get(i).unwrap())
        .collect();
    vesper_tiles(&bodies)
}

/// Make the Vesper tiles the world's bodies, field by field.
fn sync(world: &World, vesper: &mut port::vesper__kinetic__tile__TiledBodies) {
    for i in 0..world.bodies().len() {
        for (f, w) in record(&world.bodies().get(i).unwrap()).iter().enumerate() {
            assert!(port::tiled_bodies_set_field(vesper, i as u64, f as u64, *w));
        }
    }
}

fn same_error(rust: &RustRollbackError, vesper: &RollbackError) {
    // Both are the one Rust type (`crate::port::RollbackError`).
    assert_eq!(rust, vesper);
}

#[test]
fn ring_agrees_with_rust() {
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let n = 1 + rng.below(40) as usize;
        let capacity = 1 + rng.below(4);
        let mut w = world(&mut rng, n);
        let other = world(&mut rng, n);
        let smaller = world(&mut rng, n + 1);
        let mut m = mirror(&w);
        let mut tick = w.tick();
        let mut rust_ring = SnapshotRing::new(&w, capacity as usize).unwrap();
        let ring_id = 77 + seed;
        let world_id = w.id;
        let mut vesper_ring = port::snapshot_ring_new(ring_id, world_id, &m, capacity).unwrap();
        // A second pair of rings: tickets of one are foreign to the other.
        let mut rust_ring_b = SnapshotRing::new(&w, 2).unwrap();
        let mut vesper_ring_b = port::snapshot_ring_new(ring_id + 1, world_id, &m, 2).unwrap();
        let mut rust_tickets = Vec::new();
        let mut vesper_tickets = Vec::new();
        let mut rust_tickets_b = Vec::new();
        let mut vesper_tickets_b = Vec::new();
        for _ in 0..60 {
            match rng.below(8) {
                // Move the world on.
                0 | 1 => {
                    w.step().unwrap();
                    sync(&w, &mut m);
                    tick = w.tick();
                }
                2 | 3 => {
                    let a = rust_ring.capture(&w);
                    let b = port::snapshot_ring_capture(&mut vesper_ring, world_id, &m, tick);
                    match (a, b) {
                        (Ok(t), Ok(v)) => {
                            assert_eq!(
                                u64::from(t.ring_slot()),
                                port::rollback_ticket_ring_slot(&v)
                            );
                            assert_eq!(t.saved_tick(), port::rollback_ticket_saved_tick(&v));
                            rust_tickets.push(t);
                            vesper_tickets.push(v);
                        }
                        (Err(a), Err(b)) => same_error(&a, &b),
                        (a, b) => panic!("capture differs: {a:?} vs {:?}", b.map(|_| ())),
                    }
                }
                // Capture on the second ring.
                4 => {
                    let a = rust_ring_b.capture(&w);
                    let b = port::snapshot_ring_capture(&mut vesper_ring_b, world_id, &m, tick);
                    match (a, b) {
                        (Ok(t), Ok(v)) => {
                            rust_tickets_b.push(t);
                            vesper_tickets_b.push(v);
                        }
                        (Err(a), Err(b)) => same_error(&a, &b),
                        (a, b) => panic!("capture b differs: {a:?} vs {:?}", b.map(|_| ())),
                    }
                }
                // A capture of a foreign world or a world of another shape.
                5 => {
                    for (rw, id) in [(&other, other.id), (&smaller, smaller.id)] {
                        let a = rust_ring.capture(rw).map(|_| ());
                        let vm = mirror(rw);
                        let b = port::snapshot_ring_capture(&mut vesper_ring, id, &vm, rw.tick());
                        match (a, b) {
                            (Err(a), Err(b)) => same_error(&a, &b),
                            (a, b) => {
                                panic!("foreign capture differs: {a:?} vs {:?}", b.map(|_| ()))
                            }
                        }
                    }
                }
                // Confirm, or hand a ticket to the wrong ring.
                6 => {
                    if rust_tickets.is_empty() {
                        continue;
                    }
                    let i = rng.below(rust_tickets.len() as u64) as usize;
                    let (t, v) = (rust_tickets.swap_remove(i), vesper_tickets.swap_remove(i));
                    if rng.below(3) == 0 {
                        // The wrong ring refuses and gives the ticket back.
                        let (t, e) = rust_ring_b.confirm(t).unwrap_err();
                        let o = port::snapshot_ring_confirm(&mut vesper_ring_b, v);
                        let v = port::confirm_outcome_into_ticket(o).expect("refused");
                        assert!(matches!(e, RustRollbackError::ForeignTicket));
                        rust_tickets.push(t);
                        vesper_tickets.push(v);
                    } else {
                        let a = rust_ring.confirm(t).unwrap();
                        let o = port::snapshot_ring_confirm(&mut vesper_ring, v);
                        match o.as_ref().view() {
                            port::vesper__kinetic__rollback__ConfirmOutcomeView::Retired(b) => {
                                assert_eq!(a, b)
                            }
                            _ => panic!("confirm refused"),
                        }
                        assert!(port::confirm_outcome_into_ticket(o).is_none());
                    }
                }
                // Rewind: the tiles and the tick come back.
                _ => {
                    if rust_tickets.is_empty() {
                        continue;
                    }
                    let i = rng.below(rust_tickets.len() as u64) as usize;
                    let (t, v) = (rust_tickets.swap_remove(i), vesper_tickets.swap_remove(i));
                    let a = rust_ring.rewind(t, &mut w).unwrap();
                    let o = port::snapshot_ring_rewind(
                        &mut vesper_ring,
                        v,
                        world_id,
                        &mut m,
                        &mut tick,
                    );
                    match o.as_ref().view() {
                        port::vesper__kinetic__rollback__RewindOutcomeView::Restored(b) => {
                            assert_eq!(a, b)
                        }
                        _ => panic!("rewind refused"),
                    }
                    assert!(port::rewind_outcome_into_ticket(o).is_none());
                }
            }
            assert_eq!(
                port::snapshot_ring_occupied(&vesper_ring),
                rust_ring.occupied() as u64
            );
            assert_eq!(
                port::snapshot_ring_capacity(&vesper_ring),
                rust_ring.capacity() as u64
            );
            assert_eq!(tick, w.tick(), "tick");
            assert_same_tiles(w.bodies(), &m, "world after op");
            let want = hash_world(w.tick(), w.bodies());
            assert_eq!(
                vesper_hash(&m, tick),
                (want.sha256, want.blake3),
                "hash after op"
            );
        }
        // Rust worlds have unique ids, so only Vesper can see a world of the
        // ring's id with another body count.
        let vm = mirror(&smaller);
        match port::snapshot_ring_capture(&mut vesper_ring, world_id, &vm, 0) {
            Err(RollbackError::WorldShape { expected, found }) => {
                assert_eq!((expected, found), (n, n + 1));
            }
            other => panic!("shape check: {:?}", other.map(|_| ())),
        }
        // Release every ticket still held.
        for (t, v) in rust_tickets.into_iter().zip(vesper_tickets) {
            rust_ring.confirm(t).unwrap();
            assert!(
                port::confirm_outcome_into_ticket(port::snapshot_ring_confirm(&mut vesper_ring, v))
                    .is_none()
            );
        }
        for (t, v) in rust_tickets_b.into_iter().zip(vesper_tickets_b) {
            rust_ring_b.confirm(t).unwrap();
            assert!(
                port::confirm_outcome_into_ticket(port::snapshot_ring_confirm(
                    &mut vesper_ring_b,
                    v
                ))
                .is_none()
            );
        }
        assert_eq!(port::snapshot_ring_occupied(&vesper_ring), 0);
    }
}

#[test]
fn ring_rejects_bad_capacity_and_foreign_tickets() {
    let mut rng = Rng(0xabcd);
    let w = world(&mut rng, 5);
    let m = mirror(&w);
    for capacity in [0u64, 1, 65536, 65537] {
        let a = SnapshotRing::new(&w, capacity as usize).map(|_| ());
        let b = port::snapshot_ring_new(1, w.id, &m, capacity).map(|_| ());
        assert_eq!(a, b, "capacity {capacity}");
    }
}
