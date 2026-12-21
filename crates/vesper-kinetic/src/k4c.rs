//! Differential for the Vesper coupled world (vesper/src/coupled.ves)
//! against `couple::CoupledWorld`: construction, the coupled tick, the world
//! hash and the failures, with Vesper rigid and soft worlds on one side and
//! the Rust worlds on the other.

use crate::couple::{CoupledError, CoupledWorld, CouplingConfig};
use crate::k2::Rng;
use crate::k4::{self, Vs};
use crate::k4b::{self, Vr};
use crate::port::{self, CoupledFailure};
use crate::rigid::{
    ColliderShape, RigidBody, RigidCollider, RigidConfig, RigidMaterial, box_inv_inertia,
};
use crate::soft::{SoftConfig, SoftConstraint, SoftParticle, SoftWorld};

type Vc = port::vesper__kinetic__coupled__CoupledWorld;

const SEEDS: u64 = 10;
const TICKS: usize = 60;
const DT: f32 = 1.0 / 120.0;
const SUBSTEPS: u32 = 16;
const GRAVITY: [f32; 3] = [0.0, -9.81, 0.0];
const JELLY_CELL: f32 = 0.1;
const JELLY_CELLS: [u32; 3] = [3, 3, 3];
const JELLY_MASS: f32 = 1.0;
const JELLY_COMPLIANCE: f32 = 1e-6;
const JELLY_HEIGHT: f32 = 0.7;
const JELLY_CORNER: f32 = -0.15;
/// Bytes of the coupled hash.
const HASH_BYTES: usize = 32;
/// The reasons of `CoupledFailure::InvalidConfig`, by code minus one
/// (`COUPLE_CONFIG_*` in coupled.ves).
const CONFIG_REASONS: [&str; 3] = [
    "particle_radius must be finite and positive",
    "friction must be finite and >= 0",
    "the rigid and soft worlds need the same dt",
];
/// Where the sleeping scene rests its bodies: under the jelly and far from it.
const FAR_AWAY: f32 = 8.0;
const REST_HEIGHT: f32 = 0.25;
/// The bodies of the shape scenes, the rungs of the ladder under the jelly.
const SHAPE_BODIES: usize = 6;

fn coupled_error(e: CoupledFailure) -> CoupledError {
    match e {
        CoupledFailure::InvalidConfig(code) => {
            CoupledError::InvalidConfig(CONFIG_REASONS[code as usize - 1])
        }
        CoupledFailure::Rigid(e) => CoupledError::Rigid(k4b::tick_error(e)),
        CoupledFailure::Soft(e) => CoupledError::Soft(k4::soft_error(e)),
        CoupledFailure::Coupling(e) => CoupledError::Coupling(k4b::tick_error(e)),
    }
}

fn soft_config(gravity: [f32; 3]) -> SoftConfig {
    SoftConfig {
        dt: DT,
        substeps: SUBSTEPS,
        gravity,
        ground: None,
        ground_friction: 0.5,
    }
}

fn rigid_config(gravity: [f32; 3]) -> RigidConfig {
    RigidConfig {
        dt: DT,
        gravity,
        ground: None,
        ..k4b::base_config()
    }
}

fn jelly(height: f32) -> (Vec<SoftParticle>, Vec<SoftConstraint>) {
    SoftWorld::tetrahedral_box(
        [JELLY_CORNER, height, JELLY_CORNER],
        JELLY_CELL,
        JELLY_CELLS,
        JELLY_MASS,
        JELLY_COMPLIANCE,
        0.0,
    )
    .unwrap()
}

/// The four worlds of a scene: the Rust coupled world and the Vesper rigid
/// world, soft world and coupling.
struct Scene {
    rust: CoupledWorld,
    rigid: Vr,
    soft: Vs,
    coupling: Vc,
}

fn build(
    rigid: (RigidConfig, &[RigidBody], &[RigidCollider]),
    soft: (SoftConfig, &[SoftParticle], &[SoftConstraint]),
    config: CouplingConfig,
) -> Scene {
    let (rr, vr) = k4b::construct(rigid.0, rigid.1, rigid.2).unwrap();
    let (rs, vs) = k4::construct(soft.0, soft.1, soft.2).unwrap();
    let rust = CoupledWorld::new(rr, rs, config).unwrap();
    let coupling = port::coupled_world_new(
        config.particle_radius.to_bits(),
        config.friction.to_bits(),
        &vr,
        &vs,
    )
    .unwrap();
    Scene {
        rust,
        rigid: vr,
        soft: vs,
        coupling,
    }
}

fn vesper_hash(s: &mut Scene) -> [u8; HASH_BYTES] {
    let mut hash = [0u8; HASH_BYTES];
    assert!(port::coupled_world_hash_into(
        &s.coupling,
        &s.rigid,
        &mut s.soft,
        &mut hash
    ));
    hash
}

fn assert_same(s: &mut Scene, why: &str) {
    k4b::assert_same(s.rust.rigid(), &s.rigid, why);
    k4::assert_same(s.rust.soft_mut(), &mut s.soft, why);
    assert_eq!(
        port::coupled_world_last_contacts(&s.coupling),
        s.rust.last_contacts() as u64,
        "{why}: contacts"
    );
    assert_eq!(vesper_hash(s), s.rust.hash(), "{why}: coupled hash");
}

/// Steps both coupled worlds `ticks` times, comparing everything after each
/// tick; returns the contacts of the last tick that ran and the failure that
/// ended the run, if any.
fn run(s: &mut Scene, ticks: usize, why: &str) -> (usize, Option<CoupledError>) {
    let mut contacts = 0;
    for t in 0..ticks {
        let label = format!("{why} tick {t}");
        let r = s.rust.step();
        let v = port::coupled_world_step(&mut s.coupling, &mut s.rigid, &mut s.soft);
        match (r, v) {
            (Ok(hash), Ok(())) => {
                assert_eq!(vesper_hash(s), hash, "{label}: step hash");
            }
            (Err(r), Err(v)) => {
                assert_eq!(r, coupled_error(v), "{label}: error");
                assert_same(s, &label);
                return (contacts, Some(r));
            }
            (r, v) => panic!("{label}: results differ: {r:?} vs {v:?}"),
        }
        contacts += s.rust.last_contacts();
        assert_same(s, &label);
    }
    (contacts, None)
}

/// Bodies of every shape of `shape_colliders` under a falling jelly.
fn ladder(rng: &mut Rng, dynamic: bool) -> Vec<RigidBody> {
    (0..SHAPE_BODIES)
        .map(|i| {
            let mass = if dynamic && i % 2 == 0 { 1.5 } else { 0.0 };
            let collider = rng.below(k4b::shape_colliders().len() as u64) as u32;
            let mut b = RigidBody::new(
                [
                    rng.small(1) * 0.25,
                    0.25 - 0.4 * i as f32 * rng.small(1).abs(),
                    rng.small(1) * 0.25,
                ],
                mass,
                [1.0, 1.0, 1.0],
                collider,
            );
            b.vel = [rng.small(1), rng.small(1), rng.small(1)];
            b
        })
        .collect()
}

#[test]
fn coupled_worlds_step_identically() {
    let all = k4b::shape_colliders();
    let mut touched = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = ladder(&mut rng, seed % 3 != 0);
        let (particles, constraints) = jelly(JELLY_HEIGHT);
        let config = CouplingConfig {
            particle_radius: 0.02 + 0.01 * (seed % 3) as f32,
            friction: [0.0, 0.3, 0.5][seed as usize % 3],
        };
        let mut s = build(
            (rigid_config(GRAVITY), &bodies, &all),
            (soft_config(GRAVITY), &particles, &constraints),
            config,
        );
        assert_same(&mut s, &format!("seed {seed} start"));
        let (contacts, failed) = run(&mut s, TICKS, &format!("seed {seed}"));
        assert!(failed.is_none(), "seed {seed}: {failed:?}");
        touched += contacts;
    }
    assert!(touched > 0, "no scene touched");
}

/// A free box thrown at a jelly that floats without gravity: the impulses of
/// the contacts reach a dynamic body with spin.
const THROWN_HALF: [f32; 3] = [0.2, 0.2, 0.2];
const THROWN_INV_MASS: f32 = 0.5;
const THROWN_SPEED: f32 = -3.0;

fn thrown_box(spin: f32) -> (Vec<RigidBody>, Vec<RigidCollider>) {
    let mut b = RigidBody::new(
        [0.6, 0.05, 0.0],
        THROWN_INV_MASS,
        box_inv_inertia(2.0, THROWN_HALF),
        0,
    );
    b.vel = [THROWN_SPEED, 0.0, 0.0];
    b.ang_vel = [0.0, spin, spin];
    let cube = RigidCollider {
        shape: ColliderShape::Box {
            half_extents: THROWN_HALF,
        },
        material: RigidMaterial::default(),
    };
    (vec![b], vec![cube])
}

#[test]
fn thrown_boxes_and_jellies_agree() {
    let zero = [0.0; 3];
    let mut touched = 0;
    for (spin, friction) in [(0.0, 0.3), (1.5, 0.3), (-2.0, 0.0), (1.0, 1.0)] {
        let (bodies, colliders) = thrown_box(spin);
        let (particles, constraints) = jelly(JELLY_CORNER);
        let mut s = build(
            (rigid_config(zero), &bodies, &colliders),
            (soft_config(zero), &particles, &constraints),
            CouplingConfig {
                particle_radius: 0.02,
                friction,
            },
        );
        let (contacts, failed) = run(&mut s, TICKS, &format!("thrown {spin} {friction}"));
        assert!(failed.is_none(), "{failed:?}");
        touched += contacts;
    }
    assert!(touched > 0, "the box never touched the jelly");
}

#[test]
fn contacts_wake_sleeping_bodies() {
    let all = k4b::shape_colliders();
    let mut woken = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed + 1);
        // Resting bodies fall asleep long before the jelly arrives: one under
        // it, two far away.
        let kind = rng.below(all.len() as u64) as u32;
        let bodies: Vec<RigidBody> = [0.0, FAR_AWAY, -FAR_AWAY]
            .into_iter()
            .map(|x| RigidBody::new([x, REST_HEIGHT, 0.0], 1.0, [1.0; 3], kind))
            .collect();
        let (particles, constraints) = jelly(JELLY_HEIGHT);
        let mut s = build(
            (rigid_config([0.0; 3]), &bodies, &all),
            (soft_config(GRAVITY), &particles, &constraints),
            CouplingConfig::default(),
        );
        k4b::sleep_both(
            s.rust.rigid_mut(),
            &mut s.rigid,
            Some(k4b::settle(k4b::SLEEP_AFTER)),
        );
        let mut asleep = 0usize;
        for t in 0..TICKS {
            let (_, failed) = run(&mut s, 1, &format!("sleeping seed {seed} tick {t}"));
            assert!(failed.is_none(), "{failed:?}");
            let now = s.rust.rigid().sleeping_count();
            woken += asleep.saturating_sub(now);
            asleep = now;
        }
    }
    assert!(woken > 0, "no contact woke a sleeping body");
}

#[test]
fn coupling_configurations_agree() {
    let (particles, constraints) = jelly(JELLY_HEIGHT);
    let (rr, vr) = k4b::construct(rigid_config(GRAVITY), &[], &[]).unwrap();
    let (rs, vs) = k4::construct(soft_config(GRAVITY), &particles, &constraints).unwrap();
    let (other, vother) = k4b::construct(
        RigidConfig {
            dt: 2.0 * DT,
            ..rigid_config(GRAVITY)
        },
        &[],
        &[],
    )
    .unwrap();
    let bad = [
        (0.0, 0.0),
        (-0.5, 0.0),
        (f32::NAN, 0.0),
        (f32::INFINITY, 0.0),
        (0.01, -1.0),
        (0.01, f32::NAN),
        (0.01, f32::INFINITY),
    ];
    let mut rr = Some(rr);
    for (radius, friction) in bad {
        let config = CouplingConfig {
            particle_radius: radius,
            friction,
        };
        let rust = CoupledWorld::new(
            rr.take()
                .unwrap_or_else(|| k4b::construct(rigid_config(GRAVITY), &[], &[]).unwrap().0),
            k4::construct(soft_config(GRAVITY), &particles, &constraints)
                .unwrap()
                .0,
            config,
        );
        let vesper = port::coupled_world_new(radius.to_bits(), friction.to_bits(), &vr, &vs);
        match (rust, vesper) {
            (Err(r), Err(v)) => assert_eq!(r, coupled_error(v), "{radius} {friction}"),
            (r, v) => panic!("{radius} {friction}: {:?} vs {:?}", r.err(), v.err()),
        }
    }
    let rust = CoupledWorld::new(other, rs, CouplingConfig::default());
    let vesper = port::coupled_world_new(
        CouplingConfig::default().particle_radius.to_bits(),
        CouplingConfig::default().friction.to_bits(),
        &vother,
        &vs,
    );
    match (rust, vesper) {
        (Err(r), Err(v)) => assert_eq!(r, coupled_error(v), "dt"),
        (r, v) => panic!("dt: {:?} vs {:?}", r.err(), v.err()),
    }
}

#[test]
fn coupled_failures_agree() {
    let all = k4b::shape_colliders();
    let mut seen = [false; 2];
    // A body that leaves binary32 range in the rigid step.
    let mut rng = Rng(3);
    let mut bodies = ladder(&mut rng, true);
    bodies[0] = RigidBody::new([f32::MAX, 0.0, 0.0], 1.0, [1.0; 3], 0);
    bodies[0].vel = [f32::MAX, 0.0, 0.0];
    let (particles, constraints) = jelly(JELLY_HEIGHT);
    let mut s = build(
        (rigid_config(GRAVITY), &bodies, &all),
        (soft_config(GRAVITY), &particles, &constraints),
        CouplingConfig::default(),
    );
    let (_, failed) = run(&mut s, TICKS, "rigid failure");
    seen[0] = matches!(failed, Some(CoupledError::Rigid(_)));
    // A particle that leaves binary32 range in the soft step.
    let bodies = ladder(&mut Rng(5), true);
    let mut particles = particles;
    particles[0].pos = [f32::MAX; 3];
    particles[0].vel = [f32::MAX; 3];
    let mut s = build(
        (rigid_config(GRAVITY), &bodies, &all),
        (soft_config(GRAVITY), &particles, &constraints),
        CouplingConfig::default(),
    );
    let (_, failed) = run(&mut s, TICKS, "soft failure");
    seen[1] = matches!(failed, Some(CoupledError::Soft(_)));
    assert_eq!(seen, [true, true], "both failures ran");
}
