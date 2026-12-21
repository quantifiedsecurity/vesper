//! Differential for the Vesper rigid world (vesper/src/rigid_world.ves)
//! against `rigid::RigidWorld`: construction, validation, state and hash.

use crate::gjk::GjkError;
use crate::k2::{BLAKE3_OFFSET, BOTH_DIGESTS_BYTES, Rng};
use crate::port::{self, RigidFailure};
use crate::rigid::{
    CcdConfig, ColliderShape, GroundPlane, JointDrive, JointKind, RigidBody, RigidBroadphase,
    RigidCollider, RigidConfig, RigidError, RigidJoint, RigidMaterial, RigidWorld, SleepConfig,
};

pub(crate) type Vr = port::vesper__kinetic__rigid_1world__RigidWorld;

const SEEDS: u64 = 12;
/// Ticks each differential scene runs, and the bodies of the stacked scene.
const STEP_TICKS: usize = 40;
const STACK_BODIES: usize = 6;
const PILE_SEEDS: u64 = 6;
const PILE_BODIES: usize = 7;
// Coincident bodies make n(n-1)/2 pairs: 28 for 8 bodies, and the sort-and-sweep
// pair buffer holds 4 * max_manifolds + bodies = 28 for 5 manifolds.
const EXACT_PAIR_BODIES: usize = 8;
const EXACT_PAIR_MANIFOLDS: usize = 5;
/// The narrowphase failures, by the code of `Narrowphase.error` minus one.
const NARROW_ERRORS: [GjkError; 3] = [
    GjkError::InvalidShape,
    GjkError::NoConvergence,
    GjkError::Degenerate,
];
/// Words of the packed configuration, collider and body inputs
/// (`CONFIG_WORDS`, `COLLIDER_WORDS`, `BODY_INPUT_WORDS` in rigid_world.ves).
const CONFIG_WORDS: usize = 13;
const COLLIDER_WORDS: usize = 8;
const BODY_INPUT_WORDS: usize = 23;
/// Word of the packed configuration that says whether a ground plane exists.
const GROUND_FLAG_WORD: usize = 5;
/// Collider kind tags (`KIND_*` in rigid_world.ves).
const KIND_SPHERE: u32 = 0;
const KIND_BOX: u32 = 1;
const KIND_CAPSULE: u32 = 2;
const KIND_HULL: u32 = 3;
const KIND_SEGMENT: u32 = 4;
/// Packed `InvalidConfig` reasons that only the packed form can reach.
const CONFIG_SHAPE: u8 = 7;
const CONFIG_BROADPHASE: u8 = 8;
/// The broadphase words of the configuration; the next one is unknown.
const BROADPHASE_LBVH: u32 = 0;
const BROADPHASE_SAP: u32 = 1;
const BROADPHASE_UNKNOWN: u32 = 2;

const CONFIG_REASONS: [&str; 6] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity must be finite",
    "contact_margin must be >= 0",
    "ground height or material",
    "too many bodies or manifolds",
];
const COLLIDER_REASONS: [&str; 9] = [
    "material coefficients must be finite, >= 0, restitution <= 1",
    "sphere radius must be positive",
    "box half extents must be positive",
    "capsule radius must be positive, half height >= 0",
    "unknown collider kind",
    "convex hull needs 4 to 64 vertices",
    "convex hull vertices must be finite",
    "convex hull is flat",
    "segment endpoints must be finite and radius positive",
];
/// The `InvalidJoint` reasons by code (joint_setup.ves `JOINT_*`, from 1).
const JOINT_REASONS: [&str; 16] = [
    "joint names an unknown body",
    "joint links a body to itself",
    "joint links two static bodies",
    "joint anchors must be finite",
    "joint compliance must be finite and >= 0",
    "too many joints",
    "hinge axes must be finite and non-zero",
    "hinge limits must satisfy -pi <= lo <= hi <= pi",
    "prismatic axis must be finite and non-zero",
    "prismatic limits must be finite with lo <= hi",
    "no such joint",
    "drives need a hinge or prismatic joint",
    "drive target must be finite, compliance and damping >= 0, max_force > 0",
    "joint friction needs a hinge or prismatic joint",
    "joint friction must be finite and >= 0",
    "unknown joint kind",
];

const BODY_FIELDS: [&str; 9] = [
    "position or velocity",
    "inv_mass",
    "inv_inertia",
    "orientation",
    "inertia_frame",
    "inertia_frame must be a unit quaternion",
    "orientation must be a unit quaternion",
    "velocity change",
    "velocity change on a static body",
];

fn rigid_error(e: RigidFailure) -> RigidError {
    match e {
        RigidFailure::InvalidConfig(r) => RigidError::InvalidConfig(CONFIG_REASONS[r as usize - 1]),
        RigidFailure::InvalidCollider { collider, reason } => RigidError::InvalidCollider {
            collider,
            reason: COLLIDER_REASONS[reason as usize - 1],
        },
        RigidFailure::InvalidBody { body, field } => RigidError::InvalidBody {
            body,
            field: BODY_FIELDS[field as usize - 1],
        },
        RigidFailure::UnknownCollider { body, collider } => {
            RigidError::UnknownCollider { body, collider }
        }
        RigidFailure::InvalidJoint { joint, reason } => RigidError::InvalidJoint {
            joint,
            reason: JOINT_REASONS[reason as usize - 1],
        },
        other => panic!("unexpected failure {other:?}"),
    }
}

fn material_words(m: &RigidMaterial) -> [u32; 4] {
    [
        m.static_friction.to_bits(),
        m.dynamic_friction.to_bits(),
        m.restitution.to_bits(),
        m.rolling_friction.to_bits(),
    ]
}

fn config_words(c: &RigidConfig) -> [u32; CONFIG_WORDS] {
    let ground = c.ground.unwrap_or(GroundPlane {
        height: 0.0,
        material: RigidMaterial::default(),
    });
    let m = material_words(&ground.material);
    [
        c.dt.to_bits(),
        c.substeps,
        c.gravity[0].to_bits(),
        c.gravity[1].to_bits(),
        c.gravity[2].to_bits(),
        u32::from(c.ground.is_some()),
        ground.height.to_bits(),
        m[0],
        m[1],
        m[2],
        m[3],
        c.contact_margin.to_bits(),
        match c.broadphase {
            RigidBroadphase::Lbvh => BROADPHASE_LBVH,
            RigidBroadphase::SweepAndPrune => BROADPHASE_SAP,
        },
    ]
}

/// The record of a collider; a hull's vertices and a segment's endpoints go
/// to `pool`, which the record points into.
fn collider_words(c: &RigidCollider, pool: &mut Vec<u32>) -> [u32; COLLIDER_WORDS] {
    let m = material_words(&c.material);
    let (kind, p) = match &c.shape {
        ColliderShape::Sphere { radius } => (KIND_SPHERE, [radius.to_bits(), 0, 0]),
        ColliderShape::Box { half_extents } => (
            KIND_BOX,
            [
                half_extents[0].to_bits(),
                half_extents[1].to_bits(),
                half_extents[2].to_bits(),
            ],
        ),
        ColliderShape::Capsule {
            half_height,
            radius,
        } => (KIND_CAPSULE, [half_height.to_bits(), radius.to_bits(), 0]),
        ColliderShape::ConvexHull { vertices } => {
            let at = pool.len() as u32;
            pool.extend(vertices.iter().flat_map(|v| vec_bits(*v)));
            (KIND_HULL, [at, vertices.len() as u32, 0])
        }
        ColliderShape::Segment { a, b, radius } => {
            let at = pool.len() as u32;
            pool.extend(vec_bits(*a).into_iter().chain(vec_bits(*b)));
            (KIND_SEGMENT, [at, radius.to_bits(), 0])
        }
    };
    [kind, p[0], p[1], p[2], m[0], m[1], m[2], m[3]]
}

fn body_words(b: &RigidBody) -> [u32; BODY_INPUT_WORDS] {
    let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
    let mut out = Vec::with_capacity(BODY_INPUT_WORDS);
    out.extend(bits(&b.pos));
    out.extend(bits(&b.orientation));
    out.extend(bits(&b.vel));
    out.extend(bits(&b.ang_vel));
    out.push(b.inv_mass.to_bits());
    out.extend(bits(&b.inv_inertia));
    out.push(b.collider);
    out.push(b.layer_mask);
    out.extend(bits(&b.inertia_frame));
    out.try_into().unwrap()
}

/// The collider records and the pool of their hull vertices and segment endpoints.
fn collider_input(colliders: &[RigidCollider]) -> (Vec<u32>, Vec<u32>) {
    let mut pool = Vec::new();
    let words = colliders
        .iter()
        .flat_map(|c| collider_words(c, &mut pool))
        .collect();
    (words, pool)
}

fn vesper_rigid(
    config: &RigidConfig,
    bodies: &[RigidBody],
    colliders: &[RigidCollider],
) -> Result<Vr, RigidFailure> {
    let (cw, pool) = collider_input(colliders);
    let bw: Vec<u32> = bodies.iter().flat_map(body_words).collect();
    port::rigid_world_new(
        &config_words(config),
        config.max_manifolds as u64,
        &cw,
        &pool,
        &bw,
    )
}

fn vesper_body(v: &Vr, i: u64) -> [u32; BODY_INPUT_WORDS] {
    let mut out = [0u32; BODY_INPUT_WORDS];
    assert!(port::rigid_world_read_body(v, i, &mut out));
    out
}

fn vesper_hashes(v: &Vr) -> ([u8; 32], [u8; 32]) {
    let mut out = [0u8; BOTH_DIGESTS_BYTES];
    assert!(port::rigid_world_hash_into(v, &mut out));
    (
        out[..BLAKE3_OFFSET].try_into().unwrap(),
        out[BLAKE3_OFFSET..].try_into().unwrap(),
    )
}

pub(crate) fn assert_same(rust: &RigidWorld, vesper: &Vr, why: &str) {
    assert_eq!(port::rigid_world_tick(vesper), rust.tick(), "{why}: tick");
    assert_eq!(
        port::rigid_world_len(vesper),
        rust.len() as u64,
        "{why}: len"
    );
    for i in 0..rust.len() {
        assert_eq!(
            vesper_body(vesper, i as u64),
            body_words(&rust.body(i).unwrap()),
            "{why}: body {i}"
        );
    }
    assert_eq!(
        port::rigid_world_kinetic_energy(vesper).to_bits(),
        rust.kinetic_energy().to_bits(),
        "{why}: kinetic energy"
    );
    let mut momentum = [0.0f64; MOMENTUM_WORDS];
    assert!(port::rigid_world_angular_momentum_into(
        vesper,
        &mut momentum
    ));
    assert_eq!(
        momentum.map(f64::to_bits),
        rust.angular_momentum().map(f64::to_bits),
        "{why}: angular momentum"
    );
    assert_joints(rust, vesper, why);
    assert_eq!(
        port::rigid_world_sleeping_count(vesper),
        rust.sleeping_count() as u64,
        "{why}: sleeping"
    );
    for i in 0..rust.len() {
        assert_eq!(
            port::rigid_world_is_asleep(vesper, i as u64),
            rust.is_asleep(i),
            "{why}: body {i} asleep"
        );
    }
    let want = rust.hash();
    let (sha, b3) = vesper_hashes(vesper);
    assert_eq!(sha, want.sha256, "{why}: sha256");
    assert_eq!(b3, want.blake3, "{why}: blake3");
}

pub(crate) fn construct(
    config: RigidConfig,
    bodies: &[RigidBody],
    colliders: &[RigidCollider],
) -> Option<(RigidWorld, Vr)> {
    let rust = RigidWorld::new(config, bodies, colliders);
    let vesper = vesper_rigid(&config, bodies, colliders);
    match (rust, vesper) {
        (Ok(r), Ok(v)) => Some((r, v)),
        (Err(r), Err(v)) => {
            assert_eq!(r, rigid_error(v));
            None
        }
        (r, v) => panic!(
            "construction differs: {:?} vs {:?}",
            r.map(|_| ()),
            v.map(|_| ())
        ),
    }
}

/// Colliders of `colliders` that are spheres, boxes and capsules.
const BASIC_COLLIDERS: u64 = 3;

pub(crate) fn colliders() -> Vec<RigidCollider> {
    let material = |s: f32, d: f32, r: f32, roll: f32| RigidMaterial {
        static_friction: s,
        dynamic_friction: d,
        restitution: r,
        rolling_friction: roll,
    };
    vec![
        RigidCollider {
            shape: ColliderShape::Sphere { radius: 0.5 },
            material: material(0.5, 0.4, 0.0, 0.0),
        },
        RigidCollider {
            shape: ColliderShape::Box {
                half_extents: [0.5, 0.25, 0.75],
            },
            material: material(0.75, 0.5, 0.25, 0.0625),
        },
        RigidCollider {
            shape: ColliderShape::Capsule {
                half_height: 0.5,
                radius: 0.25,
            },
            material: material(0.25, 0.25, 0.5, 0.0),
        },
    ]
}

/// A random unit quaternion, rounded to binary32.
fn quaternion(rng: &mut Rng) -> [f32; 4] {
    let q = [
        rng.small(4),
        rng.small(4),
        rng.small(4),
        rng.small(4) + 0.0625,
    ];
    let n = q.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>().sqrt();
    q.map(|x| (f64::from(x) / n) as f32)
}

fn scene(rng: &mut Rng, n: usize) -> Vec<RigidBody> {
    scene_of(rng, n, BASIC_COLLIDERS)
}

/// `scene` with bodies on any of the first `kinds` colliders.
fn scene_of(rng: &mut Rng, n: usize, kinds: u64) -> Vec<RigidBody> {
    (0..n)
        .map(|i| {
            let collider = rng.below(kinds) as u32;
            let mut b = RigidBody::new(
                [rng.small(4), rng.small(4) + 2.0, rng.small(4)],
                if i % 5 == 4 {
                    0.0
                } else {
                    1.0 + rng.below(3) as f32
                },
                [1.0 + rng.small(1), 2.0, 0.5 + rng.small(1).abs()],
                collider,
            );
            b.orientation = quaternion(rng);
            b.vel = [rng.small(2), rng.small(2), rng.small(2)];
            b.ang_vel = [rng.small(2), rng.small(2), rng.small(2)];
            b.layer_mask = 1 + rng.below(3) as u32;
            if i % 3 == 2 {
                b.inertia_frame = quaternion(rng);
            }
            b
        })
        .collect()
}

pub(crate) fn base_config() -> RigidConfig {
    RigidConfig::default()
}

#[test]
fn rigid_worlds_construct_identically() {
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = scene(&mut rng, 3 + (seed as usize % 9));
        let config = RigidConfig {
            ground: (seed % 4 != 3).then_some(base_config().ground.unwrap()),
            gravity: [rng.small(2), -9.75, rng.small(1)],
            substeps: 1 + rng.below(16) as u32,
            ..base_config()
        };
        let (rust, vesper) =
            construct(config, &bodies, &colliders()).expect("a random scene is valid");
        assert_same(&rust, &vesper, &format!("seed {seed}"));
    }
}

#[test]
fn empty_and_static_worlds_hash_identically() {
    let (rust, vesper) = construct(base_config(), &[], &colliders()).unwrap();
    assert_same(&rust, &vesper, "empty");
    let statics = vec![RigidBody::new([0.0, 0.0, 0.0], 0.0, [0.0; 3], 1); 3];
    let (rust, vesper) = construct(base_config(), &statics, &colliders()).unwrap();
    assert_same(&rust, &vesper, "static");
}

#[test]
fn construction_failures_agree() {
    let mut rng = Rng(5);
    let bodies = scene(&mut rng, 4);
    let nan = f32::NAN;
    let configs = [
        RigidConfig {
            dt: 0.0,
            ..base_config()
        },
        RigidConfig {
            dt: nan,
            ..base_config()
        },
        RigidConfig {
            substeps: 0,
            ..base_config()
        },
        RigidConfig {
            substeps: 65,
            ..base_config()
        },
        RigidConfig {
            gravity: [0.0, f32::INFINITY, 0.0],
            ..base_config()
        },
        RigidConfig {
            contact_margin: -1.0,
            ..base_config()
        },
        RigidConfig {
            ground: Some(GroundPlane {
                height: nan,
                material: RigidMaterial::default(),
            }),
            ..base_config()
        },
        RigidConfig {
            ground: Some(GroundPlane {
                height: 0.0,
                material: RigidMaterial {
                    restitution: 2.0,
                    ..RigidMaterial::default()
                },
            }),
            ..base_config()
        },
        RigidConfig {
            max_manifolds: usize::MAX,
            ..base_config()
        },
    ];
    for config in configs {
        assert!(construct(config, &bodies, &colliders()).is_none());
    }
    let mut broken_colliders = Vec::new();
    for shape in [
        ColliderShape::Sphere { radius: 0.0 },
        ColliderShape::Box {
            half_extents: [1.0, -1.0, 1.0],
        },
        ColliderShape::Capsule {
            half_height: -1.0,
            radius: 1.0,
        },
        ColliderShape::Capsule {
            half_height: 1.0,
            radius: nan,
        },
    ] {
        broken_colliders.push(vec![RigidCollider {
            shape,
            material: RigidMaterial::default(),
        }]);
    }
    broken_colliders.push(vec![RigidCollider {
        shape: ColliderShape::Sphere { radius: 1.0 },
        material: RigidMaterial {
            static_friction: -1.0,
            ..RigidMaterial::default()
        },
    }]);
    for c in broken_colliders {
        assert!(construct(base_config(), &bodies[..1], &c).is_none());
    }
    for (i, damage) in [
        |b: &mut RigidBody| b.pos[1] = f32::NAN,
        |b: &mut RigidBody| b.vel[0] = f32::INFINITY,
        |b: &mut RigidBody| b.inv_mass = -1.0,
        |b: &mut RigidBody| b.inv_inertia[1] = -0.5,
        |b: &mut RigidBody| b.orientation[2] = f32::NAN,
        |b: &mut RigidBody| b.inertia_frame[3] = f32::NAN,
        |b: &mut RigidBody| b.inertia_frame = [0.0, 0.0, 0.0, 2.0],
        |b: &mut RigidBody| b.orientation = [0.0, 0.0, 0.0, 0.5],
        |b: &mut RigidBody| b.orientation = [0.0, 0.0, 0.0, 1.0025],
        |b: &mut RigidBody| b.collider = 3,
    ]
    .iter()
    .enumerate()
    {
        let mut broken = bodies.clone();
        damage(&mut broken[i % bodies.len()]);
        assert!(construct(base_config(), &broken, &colliders()).is_none());
    }
    // A quaternion within the unit tolerance is accepted and normalised.
    let mut slightly_off = bodies.clone();
    slightly_off[0].orientation = [0.0, 0.0, 0.0, 1.00002];
    assert!(construct(base_config(), &slightly_off, &colliders()).is_some());
    // Packed inputs that are not whole records, an unknown ground flag and
    // an unsupported broadphase are malformed.
    let (cw, pool) = collider_input(&colliders());
    let bw: Vec<u32> = bodies.iter().flat_map(body_words).collect();
    let words = config_words(&base_config());
    let max = base_config().max_manifolds as u64;
    assert!(port::rigid_world_new(&words, max, &cw, &pool, &bw).is_ok());
    assert!(port::rigid_world_new(&words, max, &cw[1..], &pool, &bw).is_err());
    assert!(port::rigid_world_new(&words, max, &cw, &pool, &bw[1..]).is_err());
    let mut bad_flag = words;
    bad_flag[GROUND_FLAG_WORD] = 2;
    assert_eq!(
        port::rigid_world_new(&bad_flag, max, &cw, &pool, &bw).err(),
        Some(RigidFailure::InvalidConfig(CONFIG_SHAPE))
    );
    let mut other_phase = words;
    other_phase[CONFIG_WORDS - 1] = BROADPHASE_UNKNOWN;
    assert_eq!(
        port::rigid_world_new(&other_phase, max, &cw, &pool, &bw).err(),
        Some(RigidFailure::InvalidConfig(CONFIG_BROADPHASE))
    );
}

/// Failures of the tick, as the Rust world reports them.
pub(crate) fn tick_error(e: RigidFailure) -> RigidError {
    match e {
        RigidFailure::ManifoldOverflow { capacity } => RigidError::ManifoldOverflow { capacity },
        RigidFailure::Narrowphase { a, b, error } => RigidError::Narrowphase {
            a,
            b,
            error: NARROW_ERRORS[error as usize - 1],
        },
        RigidFailure::Coloring(e) => RigidError::Coloring(e),
        RigidFailure::Lbvh(e) => RigidError::Lbvh(e),
        RigidFailure::SweepAndPrune(e) => RigidError::SweepAndPrune(e),
        RigidFailure::TickOverflow => RigidError::TickOverflow,
        RigidFailure::NonFinite { body } => RigidError::NonFinite { body },
        RigidFailure::InvalidThreads(n) => RigidError::InvalidThreads(n),
        other => rigid_error(other),
    }
}

/// Steps both worlds `ticks` times and compares everything observable after
/// each step: the result, the bodies, the hashes, the manifold count and
/// the colour layers.
fn run_both(
    mut rust: RigidWorld,
    mut vesper: Vr,
    ticks: usize,
    why: &str,
) -> (RigidWorld, Option<RigidError>) {
    let failed = run_both_in(&mut rust, &mut vesper, ticks, why);
    (rust, failed)
}

/// `run_both` on worlds the caller keeps.
fn run_both_in(
    rust: &mut RigidWorld,
    vesper: &mut Vr,
    ticks: usize,
    why: &str,
) -> Option<RigidError> {
    for t in 0..ticks {
        let r = rust.step();
        let v = port::rigid_world_step(vesper);
        let label = format!("{why} tick {t}");
        match (r, v) {
            (Ok(_), Ok(())) => {}
            (Err(r), Err(v)) => {
                assert_eq!(r, tick_error(v), "{label}: error");
                assert_same(rust, vesper, &label);
                return Some(r);
            }
            (r, v) => panic!("{label}: results differ: {r:?} vs {v:?}"),
        }
        assert_eq!(
            port::rigid_world_manifold_count(vesper),
            rust.manifolds().len() as u64,
            "{label}: manifolds"
        );
        assert_eq!(
            port::rigid_world_layer_count(vesper),
            rust.last_layer_count() as u64,
            "{label}: layers"
        );
        assert_eq!(
            port::rigid_world_last_ccd_hits(vesper),
            rust.last_ccd_hits() as u64,
            "{label}: ccd hits"
        );
        assert_eq!(
            port::rigid_world_last_ccd_resweeps(vesper),
            rust.last_ccd_resweeps() as u64,
            "{label}: ccd resweeps"
        );
        assert_manifolds(rust, vesper, &label);
        assert_same(rust, vesper, &label);
    }
    None
}

#[test]
fn rigid_worlds_step_identically() {
    let mut touched = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = scene(&mut rng, 4 + (seed as usize % 9));
        let config = RigidConfig {
            ground: (seed % 4 != 3).then_some(base_config().ground.unwrap()),
            gravity: [rng.small(2), -9.75, rng.small(1)],
            substeps: 1 + rng.below(8) as u32,
            ..base_config()
        };
        let (rust, vesper) = construct(config, &bodies, &colliders()).unwrap();
        let (rust, failed) = run_both(rust, vesper, STEP_TICKS, &format!("seed {seed}"));
        assert_eq!(failed, None, "seed {seed}");
        touched += rust.manifolds().len();
    }
    assert!(touched > 0, "the scenes must make contacts");
}

#[test]
fn stacked_bodies_step_identically() {
    // A column of boxes and spheres resting on the ground exercises
    // ground manifolds, pair manifolds and several colour layers.
    let bodies: Vec<RigidBody> = (0..STACK_BODIES)
        .map(|i| {
            let mut b = RigidBody::new(
                [0.0, 0.5 + 0.9 * i as f32, 0.0],
                1.0,
                [1.0, 1.0, 1.0],
                (i % 2) as u32,
            );
            b.layer_mask = 1;
            b
        })
        .collect();
    let (rust, vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    let (rust, failed) = run_both(rust, vesper, STEP_TICKS, "stack");
    assert_eq!(failed, None);
    assert!(rust.last_layer_count() > 1);
}

#[test]
fn tick_failures_agree() {
    let mut rng = Rng(7);
    let bodies = scene(&mut rng, STACK_BODIES);
    // Too few manifold slots for the contacts.
    let tight = RigidConfig {
        max_manifolds: 1,
        ..base_config()
    };
    let (rust, vesper) = construct(tight, &bodies, &colliders()).unwrap();
    let (_, failed) = run_both(rust, vesper, STEP_TICKS, "overflow");
    assert!(matches!(failed, Some(RigidError::ManifoldOverflow { .. })));
    // A body at the end of the finite range overflows the ground sweep or
    // the state.
    for field in 0..2 {
        let mut launched = bodies.clone();
        if field == 0 {
            launched[1].pos[1] = f32::MAX;
            launched[1].vel[1] = f32::MAX;
        } else {
            launched[2].vel[0] = f32::MAX;
            launched[2].ang_vel[2] = f32::MAX;
        }
        let (rust, vesper) = construct(base_config(), &launched, &colliders()).unwrap();
        let (_, failed) = run_both(rust, vesper, STEP_TICKS, &format!("launched {field}"));
        assert!(failed.is_some(), "launched {field}");
    }
}
#[test]
fn box_piles_step_identically() {
    // Boxes dropped in a tight pile: face contacts with several points,
    // the merge and tolerance paths of the manifold builder.
    for seed in 0..PILE_SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies: Vec<RigidBody> = (0..PILE_BODIES)
            .map(|i| {
                let mut b = RigidBody::new(
                    [rng.small(2), 0.3 + 0.4 * i as f32, rng.small(2)],
                    1.0,
                    [1.0, 1.0, 1.0],
                    1,
                );
                b.orientation = quaternion(&mut rng);
                b
            })
            .collect();
        let (rust, vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
        let (_, failed) = run_both(rust, vesper, STEP_TICKS, &format!("pile {seed}"));
        assert_eq!(failed, None, "pile {seed}");
    }
}

#[test]
fn signed_zero_identity_frame_is_not_kept() {
    // `-0.0 == 0.0`: the frame is the identity and leaves the hash alone.
    let mut rng = Rng(11);
    let mut bodies = scene(&mut rng, 3);
    bodies[0].inertia_frame = [-0.0, 0.0, -0.0, 1.0];
    let (rust, vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    assert_same(&rust, &vesper, "signed zero frame");
    run_both(rust, vesper, STEP_TICKS, "signed zero frame");
}

/// Words of one manifold as `read_manifold` writes it (`MANIFOLD_READ_WORDS`
/// in rigid_world.ves) and the offsets of its parts.
const MANIFOLD_READ_WORDS: usize = MU_WORDS + MAN_WORDS + MAX_MANIFOLD_POINTS;
const MAN_WORDS: usize = 41;
const MU_WORDS: usize = 3;
const MAN_HEADER: usize = 9;
const POINT_WORDS: usize = 8;
const MAX_MANIFOLD_POINTS: usize = 4;
const MOMENTUM_WORDS: usize = VEC3_WORDS;
/// Offsets of the manifold record: the normal, the two radii, and in each
/// point the two anchors; the body words of `mu`.
const VEC3_WORDS: usize = 3;
const MAN_NORMAL: usize = 0;
const MAN_RADIUS_A: usize = 3;
const MAN_RADIUS_B: usize = 4;
const POINT_LOCAL_A: usize = 0;
const POINT_LOCAL_B: usize = 3;
const MU_BODY_A: usize = 0;
const MU_BODY_B: usize = 1;
const MU_COUNT: usize = 2;
const NO_BODY: u32 = u32::MAX;

/// Compares the public part of every manifold of the last step: bodies,
/// normal, radii, point anchors and depths (the multipliers are compared
/// through the bodies of the following steps).
fn assert_manifolds(rust: &RigidWorld, vesper: &Vr, why: &str) {
    let mut words = [0u32; MANIFOLD_READ_WORDS];
    for (m, want) in rust.manifolds().iter().enumerate() {
        assert!(port::rigid_world_read_manifold(
            vesper, m as u64, &mut words
        ));
        assert_eq!(words[MU_BODY_A], want.a, "{why}: manifold {m} a");
        assert_eq!(
            words[MU_BODY_B],
            want.b.unwrap_or(NO_BODY),
            "{why}: manifold {m} b"
        );
        assert_eq!(
            words[MU_COUNT], want.count as u32,
            "{why}: manifold {m} count"
        );
        let packed = &words[MU_WORDS..];
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
        assert_eq!(
            packed[MAN_NORMAL..MAN_NORMAL + VEC3_WORDS],
            bits(&want.normal)[..],
            "{why}: manifold {m} normal"
        );
        assert_eq!(
            packed[MAN_RADIUS_A],
            want.radius_a.to_bits(),
            "{why}: manifold {m} radius a"
        );
        assert_eq!(
            packed[MAN_RADIUS_B],
            want.radius_b.to_bits(),
            "{why}: manifold {m} radius b"
        );
        let depths = &words[MU_WORDS + MAN_WORDS..];
        for (k, point) in want.points.iter().enumerate().take(want.count) {
            let at = MAN_HEADER + k * POINT_WORDS;
            assert_eq!(
                packed[at + POINT_LOCAL_A..at + POINT_LOCAL_A + VEC3_WORDS],
                bits(&point.local_a)[..],
                "{why}: manifold {m} point {k} a"
            );
            assert_eq!(
                packed[at + POINT_LOCAL_B..at + POINT_LOCAL_B + VEC3_WORDS],
                bits(&point.local_b)[..],
                "{why}: manifold {m} point {k} b"
            );
            assert_eq!(
                depths[k],
                point.depth.to_bits(),
                "{why}: manifold {m} point {k} depth"
            );
        }
    }
    assert!(!port::rigid_world_read_manifold(
        vesper,
        rust.manifolds().len() as u64,
        &mut words
    ));
    assert!(!port::rigid_world_read_manifold(vesper, 0, &mut words[1..]));
}

#[test]
fn velocity_changes_and_failures_agree() {
    let mut rng = Rng(21);
    let bodies = scene(&mut rng, 6);
    let (mut rust, mut vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    let cases: [(usize, [f32; 3], [f32; 3]); 7] = [
        (0, [1.0, -0.5, 0.25], [0.0, 2.0, -1.0]),
        (1, [0.0; 3], [0.5; 3]),
        (4, [1.0; 3], [1.0; 3]),
        (2, [f32::NAN, 0.0, 0.0], [0.0; 3]),
        (3, [0.0; 3], [0.0, f32::INFINITY, 0.0]),
        (5, [f32::MAX; 3], [0.0; 3]),
        (bodies.len(), [1.0; 3], [1.0; 3]),
    ];
    for (body, dv, dw) in cases {
        let r = rust.apply_velocity_change(body, dv, dw);
        let words: Vec<u32> = dv.iter().chain(&dw).map(|x| x.to_bits()).collect();
        let v = port::rigid_world_apply_velocity_change(&mut vesper, body as u64, &words);
        match (r, v) {
            (Ok(()), Ok(())) => {}
            (Err(r), Err(v)) => assert_eq!(r, rigid_error(v), "body {body}"),
            (r, v) => panic!("body {body}: {r:?} vs {v:?}"),
        }
        assert_same(&rust, &vesper, &format!("velocity change {body}"));
    }
    assert!(port::rigid_world_apply_velocity_change(&mut vesper, 0, &[0; 5]).is_err());
    run_both(rust, vesper, STEP_TICKS, "after velocity changes");
}

/// Words of a joint as `rigid_world_add_joint` takes them (joint_setup.ves
/// `JOINT_INPUT_WORDS`) and the offsets this test writes.
const JOINT_INPUT_WORDS: usize = 21;
const JOINT_IN_B: usize = 1;
const JOINT_IN_KIND: usize = 2;
const JOINT_IN_ANCHOR_A: usize = 3;
const JOINT_IN_ANCHOR_B: usize = 6;
const JOINT_IN_COMPLIANCE: usize = 9;
const JOINT_IN_ANG_COMPLIANCE: usize = 10;
const JOINT_IN_COLLIDE_CONNECTED: usize = 11;
const JOINT_IN_AXIS_A: usize = 12;
const JOINT_IN_AXIS_B: usize = 15;
const JOINT_IN_HAS_LIMITS: usize = 18;
const JOINT_IN_LO: usize = 19;
const JOINT_IN_HI: usize = 20;
const JOINT_KIND_BALL: u32 = 0;
const JOINT_KIND_HINGE: u32 = 1;
const JOINT_KIND_PRISMATIC: u32 = 2;
/// The kind tag no joint has.
const JOINT_KIND_UNKNOWN: u32 = 3;
/// Words of a drive for `rigid_world_set_joint_drive`.
const DRIVE_WORDS: usize = 5;
const DRIVE_NONE: u32 = 0;
const DRIVE_VELOCITY: u32 = 1;
const DRIVE_POSITION: u32 = 2;
/// The kind tag no drive has.
const DRIVE_UNKNOWN: u32 = 3;
const DRIVE_TARGET: usize = 1;
const DRIVE_COMPLIANCE: usize = 2;
const DRIVE_DAMPING: usize = 3;
const DRIVE_MAX_FORCE: usize = 4;
/// Words of `rigid_world_joint_state_into`: coordinate and rate.
const JOINT_STATE_WORDS: usize = 2;
/// Ticks of the joint scenes, and the bodies of the chain.
const JOINT_TICKS: usize = 60;
const CHAIN_BODIES: usize = 5;
/// The joint index that does not exist.
const NO_JOINT: usize = 99;

fn vec_bits(v: [f32; 3]) -> [u32; 3] {
    v.map(f32::to_bits)
}

fn joint_words(j: &RigidJoint) -> [u32; JOINT_INPUT_WORDS] {
    let mut w = [0u32; JOINT_INPUT_WORDS];
    w[0] = j.a;
    w[JOINT_IN_B] = j.b.unwrap_or(NO_BODY);
    w[JOINT_IN_ANCHOR_A..JOINT_IN_ANCHOR_A + VEC3_WORDS].copy_from_slice(&vec_bits(j.anchor_a));
    w[JOINT_IN_ANCHOR_B..JOINT_IN_ANCHOR_B + VEC3_WORDS].copy_from_slice(&vec_bits(j.anchor_b));
    w[JOINT_IN_COMPLIANCE] = j.compliance.to_bits();
    w[JOINT_IN_ANG_COMPLIANCE] = j.angular_compliance.to_bits();
    w[JOINT_IN_COLLIDE_CONNECTED] = u32::from(j.collide_connected);
    let limits = match j.kind {
        JointKind::Ball => {
            w[JOINT_IN_KIND] = JOINT_KIND_BALL;
            None
        }
        JointKind::Hinge {
            axis_a,
            axis_b,
            limits,
        } => {
            w[JOINT_IN_KIND] = JOINT_KIND_HINGE;
            w[JOINT_IN_AXIS_A..JOINT_IN_AXIS_A + VEC3_WORDS].copy_from_slice(&vec_bits(axis_a));
            w[JOINT_IN_AXIS_B..JOINT_IN_AXIS_B + VEC3_WORDS].copy_from_slice(&vec_bits(axis_b));
            limits
        }
        JointKind::Prismatic { axis_a, limits } => {
            w[JOINT_IN_KIND] = JOINT_KIND_PRISMATIC;
            w[JOINT_IN_AXIS_A..JOINT_IN_AXIS_A + VEC3_WORDS].copy_from_slice(&vec_bits(axis_a));
            limits
        }
    };
    if let Some([lo, hi]) = limits {
        w[JOINT_IN_HAS_LIMITS] = 1;
        w[JOINT_IN_LO] = lo.to_bits();
        w[JOINT_IN_HI] = hi.to_bits();
    }
    w
}

fn drive_words(d: Option<JointDrive>) -> [u32; DRIVE_WORDS] {
    let mut w = [0u32; DRIVE_WORDS];
    match d {
        None => w[0] = DRIVE_NONE,
        Some(JointDrive::Velocity { target, max_force }) => {
            w[0] = DRIVE_VELOCITY;
            w[DRIVE_TARGET] = target.to_bits();
            w[DRIVE_MAX_FORCE] = max_force.to_bits();
        }
        Some(JointDrive::Position {
            target,
            compliance,
            damping,
            max_force,
        }) => {
            w[0] = DRIVE_POSITION;
            w[DRIVE_TARGET] = target.to_bits();
            w[DRIVE_COMPLIANCE] = compliance.to_bits();
            w[DRIVE_DAMPING] = damping.to_bits();
            w[DRIVE_MAX_FORCE] = max_force.to_bits();
        }
    }
    w
}

/// Adds `joint` to both worlds and checks that they answer alike.
fn add_joint_both(rust: &mut RigidWorld, vesper: &mut Vr, joint: RigidJoint, why: &str) -> bool {
    let r = rust.add_joint(joint);
    let v = port::rigid_world_add_joint(vesper, &joint_words(&joint));
    match (r, v) {
        (Ok(i), Ok(())) => {
            assert_eq!(i as u64 + 1, port::rigid_world_joint_count(vesper), "{why}");
            true
        }
        (Err(r), Err(v)) => {
            assert_eq!(r, rigid_error(v), "{why}");
            false
        }
        (r, v) => panic!("{why}: {r:?} vs {v:?}"),
    }
}

fn assert_joints(rust: &RigidWorld, vesper: &Vr, why: &str) {
    assert_eq!(
        port::rigid_world_joint_count(vesper),
        rust.joint_count() as u64,
        "{why}: joints"
    );
    for i in 0..rust.joint_count() {
        assert_eq!(
            port::rigid_world_joint_force(vesper, i as u64),
            rust.joint_force(i).map(f32::to_bits),
            "{why}: joint {i} force"
        );
        let mut state = [0u32; JOINT_STATE_WORDS];
        let has = port::rigid_world_joint_state_into(vesper, i as u64, &mut state);
        assert_eq!(has, rust.joint_coordinate(i).is_some(), "{why}: joint {i}");
        if has {
            assert_eq!(
                state,
                [
                    rust.joint_coordinate(i).unwrap().to_bits(),
                    rust.joint_rate(i).unwrap().to_bits()
                ],
                "{why}: joint {i} coordinate and rate"
            );
        }
    }
    let past = rust.joint_count() as u64;
    assert!(!port::rigid_world_joint_state_into(
        vesper,
        past,
        &mut [0; JOINT_STATE_WORDS]
    ));
    assert_eq!(port::rigid_world_joint_force(vesper, past), None);
}

/// A static anchor and a chain of dynamic bodies hanging from it, joined by
/// every kind.
fn chain_bodies(rng: &mut Rng) -> Vec<RigidBody> {
    (0..CHAIN_BODIES)
        .map(|i| {
            let mut b = RigidBody::new(
                [1.2 * i as f32, 4.0, 0.0],
                if i == 0 { 0.0 } else { 1.0 },
                [1.0, 1.0, 1.0],
                (i % 2) as u32,
            );
            b.layer_mask = 1;
            b.orientation = quaternion(rng);
            b.ang_vel = [rng.small(1), rng.small(1), rng.small(1)];
            b
        })
        .collect()
}

fn chain_joints() -> Vec<RigidJoint> {
    let hinge = |a, b, limits| RigidJoint {
        a,
        b,
        anchor_a: [0.6, 0.0, 0.0],
        anchor_b: [-0.6, 0.0, 0.0],
        kind: JointKind::Hinge {
            axis_a: [0.0, 0.0, 2.0],
            axis_b: [0.0, 0.0, 1.0],
            limits,
        },
        compliance: 0.0,
        angular_compliance: 0.0,
        collide_connected: false,
    };
    let mut ball = RigidJoint::ball(1, Some(2), [0.6, 0.0, 0.0], [-0.6, 0.0, 0.0]);
    ball.compliance = 1.0e-4;
    ball.angular_compliance = 1.0e-3;
    let prismatic = RigidJoint {
        a: 2,
        b: Some(3),
        anchor_a: [0.6, 0.0, 0.0],
        anchor_b: [-0.6, 0.0, 0.0],
        kind: JointKind::Prismatic {
            axis_a: [1.0, 0.0, 0.0],
            limits: Some([-0.25, 0.5]),
        },
        compliance: 0.0,
        angular_compliance: 0.0,
        collide_connected: true,
    };
    let mut world_hinge = hinge(4, None, None);
    world_hinge.anchor_b = [4.8, 4.0, 0.0];
    vec![
        hinge(0, Some(1), Some([-0.5, 0.75])),
        ball,
        prismatic,
        world_hinge,
    ]
}

fn chain_worlds(seed: u64) -> (RigidWorld, Vr) {
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let bodies = chain_bodies(&mut rng);
    let (mut rust, mut vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    for (k, joint) in chain_joints().into_iter().enumerate() {
        assert!(add_joint_both(
            &mut rust,
            &mut vesper,
            joint,
            &format!("seed {seed} joint {k}")
        ));
    }
    (rust, vesper)
}

#[test]
fn joint_chains_step_identically() {
    for seed in 0..SEEDS {
        let (rust, vesper) = chain_worlds(seed);
        assert_joints(&rust, &vesper, "before");
        let (rust, failed) = run_both(rust, vesper, JOINT_TICKS, &format!("chain {seed}"));
        assert_eq!(failed, None, "chain {seed}");
        assert!(rust.joint_force(0).unwrap() != 0.0, "chain {seed}");
    }
}

#[test]
fn joint_drives_and_friction_agree() {
    let drives = [
        Some(JointDrive::Velocity {
            target: 2.0,
            max_force: 30.0,
        }),
        Some(JointDrive::Position {
            target: 0.5,
            compliance: 1.0e-3,
            damping: 0.5,
            max_force: 80.0,
        }),
        None,
        Some(JointDrive::Position {
            target: -0.25,
            compliance: 0.0,
            damping: 0.0,
            max_force: 10.0,
        }),
    ];
    for seed in 0..SEEDS {
        let (mut rust, mut vesper) = chain_worlds(seed);
        // Joint 1 is a ball: only the hinges and the prismatic joint take drives.
        for (i, joint) in [0usize, 2, 3].into_iter().enumerate() {
            let d = drives[(seed as usize + i) % drives.len()];
            let r = rust.set_joint_drive(joint, d);
            let v = port::rigid_world_set_joint_drive(&mut vesper, joint as u64, &drive_words(d));
            assert_eq!(r, v.map_err(rigid_error), "seed {seed} drive {joint}");
            let friction = [0.0, 0.5, 2.0][(seed as usize + i) % 3];
            assert_eq!(
                rust.set_joint_friction(joint, friction),
                port::rigid_world_set_joint_friction(&mut vesper, joint as u64, friction.to_bits())
                    .map_err(rigid_error),
                "seed {seed} friction {joint}"
            );
        }
        // Clearing a drive and a zero friction are fine on the ball joint.
        let ball_drive = port::rigid_world_set_joint_drive(&mut vesper, 1, &drive_words(None));
        assert_eq!(
            rust.set_joint_drive(1, None),
            ball_drive.map_err(rigid_error)
        );
        let ball_friction = port::rigid_world_set_joint_friction(&mut vesper, 1, 0.0f32.to_bits());
        assert_eq!(
            rust.set_joint_friction(1, 0.0),
            ball_friction.map_err(rigid_error)
        );
        let (_, failed) = run_both(rust, vesper, JOINT_TICKS, &format!("drives {seed}"));
        assert_eq!(failed, None, "drives {seed}");
    }
}

#[test]
fn joint_failures_agree() {
    let (mut rust, mut vesper) = chain_worlds(1);
    let base = chain_joints()[0];
    let nan = f32::NAN;
    let hinge = |axis_a, axis_b, limits| RigidJoint {
        kind: JointKind::Hinge {
            axis_a,
            axis_b,
            limits,
        },
        ..base
    };
    let prismatic = |axis_a, limits| RigidJoint {
        kind: JointKind::Prismatic { axis_a, limits },
        ..base
    };
    let z = [0.0, 0.0, 1.0];
    let x = [1.0, 0.0, 0.0];
    let bad_joints: Vec<(&str, RigidJoint)> = vec![
        (
            "unknown a",
            RigidJoint {
                a: CHAIN_BODIES as u32,
                ..base
            },
        ),
        (
            "unknown b",
            RigidJoint {
                b: Some(CHAIN_BODIES as u32),
                ..base
            },
        ),
        (
            "self link",
            RigidJoint {
                a: 1,
                b: Some(1),
                ..base
            },
        ),
        (
            "both static",
            RigidJoint {
                a: 0,
                b: None,
                ..base
            },
        ),
        (
            "anchor a",
            RigidJoint {
                anchor_a: [nan, 0.0, 0.0],
                ..base
            },
        ),
        (
            "anchor b",
            RigidJoint {
                anchor_b: [0.0, f32::INFINITY, 0.0],
                ..base
            },
        ),
        (
            "negative compliance",
            RigidJoint {
                compliance: -1.0,
                ..base
            },
        ),
        (
            "nan angular compliance",
            RigidJoint {
                angular_compliance: nan,
                ..base
            },
        ),
        ("zero hinge axis", hinge([0.0; 3], z, None)),
        ("nan hinge axis", hinge(z, [nan, 0.0, 1.0], None)),
        ("hinge limits out of range", hinge(z, z, Some([-4.0, 1.0]))),
        ("hinge limits reversed", hinge(z, z, Some([1.0, 0.0]))),
        ("prismatic axis", prismatic([0.0; 3], None)),
        ("prismatic limits", prismatic(x, Some([1.0, -1.0]))),
        (
            "prismatic infinite limit",
            prismatic(x, Some([0.0, f32::INFINITY])),
        ),
    ];
    for (why, joint) in bad_joints {
        assert!(!add_joint_both(&mut rust, &mut vesper, joint, why), "{why}");
        assert_joints(&rust, &vesper, why);
    }
    // An unknown kind tag is not a Rust value: the Vesper side refuses it.
    let mut words = joint_words(&base);
    words[JOINT_IN_KIND] = JOINT_KIND_UNKNOWN;
    assert!(port::rigid_world_add_joint(&mut vesper, &words).is_err());
    assert!(port::rigid_world_add_joint(&mut vesper, &words[1..]).is_err());

    let position = |target, compliance, damping, max_force| {
        Some(JointDrive::Position {
            target,
            compliance,
            damping,
            max_force,
        })
    };
    let velocity = |target, max_force| Some(JointDrive::Velocity { target, max_force });
    let drives = [
        (NO_JOINT, None),
        (1, velocity(1.0, 1.0)),
        (0, velocity(nan, 1.0)),
        (0, velocity(1.0, 0.0)),
        (0, velocity(1.0, nan)),
        (0, position(0.0, -1.0, 0.0, 1.0)),
        (0, position(0.0, 0.0, f32::INFINITY, 1.0)),
        (2, position(0.0, nan, 0.0, 1.0)),
        (2, position(0.0, 0.0, 0.0, f32::INFINITY)),
    ];
    for (i, d) in drives {
        let r = rust.set_joint_drive(i, d);
        let v = port::rigid_world_set_joint_drive(&mut vesper, i as u64, &drive_words(d));
        assert_eq!(r, v.map_err(rigid_error), "drive {i} {d:?}");
    }
    let mut unknown = drive_words(None);
    unknown[0] = DRIVE_UNKNOWN;
    assert!(port::rigid_world_set_joint_drive(&mut vesper, 0, &unknown).is_err());
    assert!(port::rigid_world_set_joint_drive(&mut vesper, 0, &unknown[1..]).is_err());

    for (i, friction) in [
        (NO_JOINT, 1.0),
        (1, 1.0),
        (0, -1.0),
        (0, nan),
        (2, f32::INFINITY),
    ] {
        assert_eq!(
            rust.set_joint_friction(i, friction),
            port::rigid_world_set_joint_friction(&mut vesper, i as u64, friction.to_bits())
                .map_err(rigid_error),
            "friction {i} {friction}"
        );
    }
    assert_joints(&rust, &vesper, "after the failures");
    let (_, failed) = run_both(rust, vesper, JOINT_TICKS, "after joint failures");
    assert_eq!(failed, None);
}

#[test]
fn connected_bodies_do_not_collide_unless_asked() {
    // Two overlapping boxes: joined without collisions they make no
    // manifold between them; joined with collisions they do.
    for collide_connected in [false, true] {
        let bodies = vec![
            RigidBody::new([0.0, 3.0, 0.0], 1.0, [1.0; 3], 1),
            RigidBody::new([0.5, 3.0, 0.0], 1.0, [1.0; 3], 1),
        ];
        let config = RigidConfig {
            ground: None,
            ..base_config()
        };
        let (mut rust, mut vesper) = construct(config, &bodies, &colliders()).unwrap();
        let mut joint = RigidJoint::ball(0, Some(1), [0.25, 0.0, 0.0], [-0.25, 0.0, 0.0]);
        joint.collide_connected = collide_connected;
        assert!(add_joint_both(&mut rust, &mut vesper, joint, "pair"));
        let (rust, failed) = run_both(
            rust,
            vesper,
            STEP_TICKS,
            &format!("pair {collide_connected}"),
        );
        assert_eq!(failed, None);
        assert_eq!(!rust.manifolds().is_empty(), collide_connected);
    }
}

/// The reason code of `set_sleeping`'s refusal (rigid_world.ves
/// `CONFIG_SLEEP`) and its Rust text.
const CONFIG_SLEEP: u8 = 9;
const SLEEP_REASON: &str = "sleep thresholds must be finite and >= 0, ticks >= 1";
/// Ticks of the sleeping scenes, and the quiet ticks an island needs.
const SLEEP_SCENE_TICKS: usize = 90;
pub(crate) const SLEEP_AFTER: u32 = 6;

pub(crate) fn sleep_both(rust: &mut RigidWorld, vesper: &mut Vr, config: Option<SleepConfig>) {
    let r = rust.set_sleeping(config);
    let c = config.unwrap_or_default();
    let v = port::rigid_world_set_sleeping(
        vesper,
        config.is_some(),
        c.linear_threshold.to_bits(),
        c.angular_threshold.to_bits(),
        c.ticks,
    );
    match (r, v) {
        (Ok(()), Ok(())) => {}
        (Err(r), Err(RigidFailure::InvalidConfig(CONFIG_SLEEP))) => {
            assert_eq!(r, RigidError::InvalidConfig(SLEEP_REASON));
        }
        (r, v) => panic!("set_sleeping: {r:?} vs {v:?}"),
    }
}

pub(crate) fn settle(ticks: u32) -> SleepConfig {
    SleepConfig {
        linear_threshold: 0.5,
        angular_threshold: 0.5,
        ticks,
    }
}

#[test]
fn sleeping_worlds_step_identically() {
    let mut slept = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = scene(&mut rng, 5 + (seed as usize % 7));
        let config = RigidConfig {
            substeps: 1 + rng.below(4) as u32,
            ..base_config()
        };
        let (mut rust, mut vesper) = construct(config, &bodies, &colliders()).unwrap();
        sleep_both(
            &mut rust,
            &mut vesper,
            Some(settle(1 + (seed as u32 % 3) * SLEEP_AFTER)),
        );
        let (rust, failed) = run_both(rust, vesper, SLEEP_SCENE_TICKS, &format!("sleep {seed}"));
        assert_eq!(failed, None, "sleep {seed}");
        slept += rust.sleeping_count();
    }
    assert!(slept > 0, "some body must fall asleep");
}

#[test]
fn sleeping_piles_wake_identically() {
    // A column rests until it sleeps; a velocity change then wakes one body
    // and its island wakes with it.
    let bodies: Vec<RigidBody> = (0..STACK_BODIES)
        .map(|i| {
            let mut b = RigidBody::new(
                [0.0, 0.5 + 0.95 * i as f32, 0.0],
                1.0,
                [1.0, 1.0, 1.0],
                (i % 2) as u32,
            );
            b.layer_mask = 1;
            b
        })
        .collect();
    let (mut again, mut vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    sleep_both(&mut again, &mut vesper, Some(settle(SLEEP_AFTER)));
    assert_eq!(
        run_both_in(&mut again, &mut vesper, SLEEP_SCENE_TICKS, "settle"),
        None
    );
    let asleep = again.sleeping_count();
    assert!(asleep > 0, "the column must sleep");
    again.wake(0);
    port::rigid_world_wake(&mut vesper, 0);
    assert_same(&again, &vesper, "after the wake");
    let kick = [0.0f32, 3.0, 0.0, 0.0, 0.0, 0.0];
    let words: Vec<u32> = kick.iter().map(|x| x.to_bits()).collect();
    again
        .apply_velocity_change(STACK_BODIES - 1, [0.0, 3.0, 0.0], [0.0; 3])
        .unwrap();
    port::rigid_world_apply_velocity_change(&mut vesper, (STACK_BODIES - 1) as u64, &words)
        .unwrap();
    assert_same(&again, &vesper, "after the kick");
    assert_eq!(
        run_both_in(&mut again, &mut vesper, 1, "the tick after the kick"),
        None
    );
    assert!(
        again.sleeping_count() < asleep,
        "the kick must wake an island"
    );
    let (_, failed) = run_both(again, vesper, SLEEP_SCENE_TICKS, "after the kick");
    assert_eq!(failed, None);
}

#[test]
fn sleeping_joints_and_configuration_agree() {
    for seed in 0..SEEDS {
        let (mut rust, mut vesper) = chain_worlds(seed);
        sleep_both(&mut rust, &mut vesper, Some(settle(SLEEP_AFTER)));
        let (_, failed) = run_both(
            rust,
            vesper,
            SLEEP_SCENE_TICKS,
            &format!("sleeping chain {seed}"),
        );
        assert_eq!(failed, None);
    }
    let (mut rust, mut vesper) = chain_worlds(2);
    for config in [
        SleepConfig {
            linear_threshold: -1.0,
            ..settle(1)
        },
        SleepConfig {
            angular_threshold: f32::NAN,
            ..settle(1)
        },
        SleepConfig {
            linear_threshold: f32::INFINITY,
            ..settle(1)
        },
        settle(0),
    ] {
        sleep_both(&mut rust, &mut vesper, Some(config));
        assert_same(&rust, &vesper, "refused sleep configuration");
    }
    // Turning sleeping on and off again wakes everything and keeps the hash.
    sleep_both(&mut rust, &mut vesper, Some(settle(1)));
    assert_same(&rust, &vesper, "sleep on");
    sleep_both(&mut rust, &mut vesper, None);
    assert_same(&rust, &vesper, "sleep off");
    // Waking past the last body changes nothing.
    rust.wake(CHAIN_BODIES);
    port::rigid_world_wake(&mut vesper, CHAIN_BODIES as u64);
    assert_same(&rust, &vesper, "wake past the end");
}

/// Speed and spin below which nothing moves: every body is quiet at once.
const ALWAYS_QUIET: f32 = 50.0;
const QUICK_SLEEP_TICKS: usize = 12;

fn quiet(ticks: u32) -> SleepConfig {
    SleepConfig {
        linear_threshold: ALWAYS_QUIET,
        angular_threshold: ALWAYS_QUIET,
        ticks,
    }
}

#[test]
fn woken_islands_fall_asleep_again_identically() {
    // With one quiet tick enough, an island woken by a kick sleeps again in
    // the same step, and only the bodies that were still asleep lose their
    // velocity.
    let bodies: Vec<RigidBody> = (0..STACK_BODIES)
        .map(|i| {
            let mut b = RigidBody::new(
                [0.0, 0.5 + 0.95 * i as f32, 0.0],
                1.0,
                [1.0, 1.0, 1.0],
                (i % 2) as u32,
            );
            b.layer_mask = 1;
            b
        })
        .collect();
    let (mut rust, mut vesper) = construct(base_config(), &bodies, &colliders()).unwrap();
    sleep_both(&mut rust, &mut vesper, Some(quiet(1)));
    assert_eq!(
        run_both_in(&mut rust, &mut vesper, QUICK_SLEEP_TICKS, "quiet"),
        None
    );
    assert!(rust.sleeping_count() > 0);
    for body in [0, STACK_BODIES - 1] {
        let kick = [0.25f32, 0.0, 0.0];
        rust.apply_velocity_change(body, kick, [0.0; 3]).unwrap();
        let words: Vec<u32> = kick.iter().chain(&[0.0; 3]).map(|x| x.to_bits()).collect();
        port::rigid_world_apply_velocity_change(&mut vesper, body as u64, &words).unwrap();
        assert_eq!(
            run_both_in(&mut rust, &mut vesper, QUICK_SLEEP_TICKS, "kicked"),
            None
        );
    }
}

/// An edit applied to both worlds.
trait JointEdit: Fn(&mut RigidWorld, &mut Vr) {}
impl<F: Fn(&mut RigidWorld, &mut Vr)> JointEdit for F {}

#[test]
fn joint_edits_wake_their_bodies() {
    let (mut rust, mut vesper) = chain_worlds(3);
    sleep_both(&mut rust, &mut vesper, Some(quiet(2)));
    let sleepers = |rust: &RigidWorld| rust.sleeping_count();
    assert_eq!(
        run_both_in(&mut rust, &mut vesper, QUICK_SLEEP_TICKS, "quiet chain"),
        None
    );
    assert!(sleepers(&rust) > 0);
    // Each edit wakes the joint's bodies at once, before the next step.
    let edits: [&dyn JointEdit; 3] = [
        &|r, v| {
            assert_eq!(
                r.set_joint_friction(0, 1.0),
                port::rigid_world_set_joint_friction(v, 0, 1.0f32.to_bits()).map_err(rigid_error)
            );
        },
        &|r, v| {
            let drive = Some(JointDrive::Velocity {
                target: 1.0,
                max_force: 5.0,
            });
            assert_eq!(
                r.set_joint_drive(2, drive),
                port::rigid_world_set_joint_drive(v, 2, &drive_words(drive)).map_err(rigid_error)
            );
        },
        &|r, v| {
            let joint = RigidJoint::ball(1, Some(4), [0.0; 3], [0.0; 3]);
            assert!(add_joint_both(r, v, joint, "added at run time"));
        },
    ];
    for (k, edit) in edits.into_iter().enumerate() {
        assert_eq!(
            run_both_in(&mut rust, &mut vesper, QUICK_SLEEP_TICKS, "resettle"),
            None
        );
        let before = rust.sleeping_count();
        edit(&mut rust, &mut vesper);
        assert_same(&rust, &vesper, &format!("edit {k}"));
        assert!(rust.sleeping_count() <= before, "edit {k}");
    }
}

/// The height of the point that lifts a flat hull by far less than the volume test sees.
const SLIVER_THICKNESS: f32 = 1.0e-12;

/// Vertices of the largest hull, on a sphere.
const MAX_HULL_VERTICES: usize = 64;

fn unit_sphere_points(n: usize) -> Vec<[f32; 3]> {
    // A spiral over the sphere, rounded to binary32.
    let golden = std::f64::consts::PI * (3.0 - 5.0f64.sqrt());
    (0..n)
        .map(|i| {
            let y = 1.0 - 2.0 * (i as f64 + 0.5) / n as f64;
            let r = (1.0 - y * y).sqrt();
            let a = golden * i as f64;
            [(r * a.cos()) as f32, y as f32, (r * a.sin()) as f32]
        })
        .collect()
}

/// The basic colliders, then hulls and segments.
pub(crate) fn shape_colliders() -> Vec<RigidCollider> {
    let material = RigidMaterial {
        static_friction: 0.5,
        dynamic_friction: 0.5,
        restitution: 0.125,
        rolling_friction: 0.0,
    };
    let mut all = colliders();
    for shape in [
        ColliderShape::ConvexHull {
            vertices: vec![
                [-0.5, -0.5, -0.5],
                [0.5, -0.5, -0.5],
                [0.5, 0.5, -0.5],
                [-0.5, 0.5, -0.5],
                [-0.25, -0.5, 0.5],
                [0.25, -0.5, 0.5],
                [0.5, 0.5, 0.25],
                [-0.5, 0.5, 0.5],
            ],
        },
        ColliderShape::ConvexHull {
            vertices: vec![
                [0.0, 0.75, 0.0],
                [-0.5, -0.25, -0.5],
                [0.5, -0.25, -0.5],
                [0.0, -0.25, 0.625],
            ],
        },
        ColliderShape::ConvexHull {
            vertices: unit_sphere_points(MAX_HULL_VERTICES)
                .into_iter()
                .map(|p| p.map(|x| x * 0.5))
                .collect(),
        },
        ColliderShape::Segment {
            a: [0.25, -0.5, 0.0],
            b: [-0.25, 0.75, 0.125],
            radius: 0.25,
        },
        ColliderShape::Segment {
            a: [0.0, 0.125, 0.0],
            b: [0.0, 0.125, 0.0],
            radius: 0.375,
        },
    ] {
        all.push(RigidCollider { shape, material });
    }
    all
}

#[test]
fn hull_and_segment_worlds_step_identically() {
    let all = shape_colliders();
    let kinds = all.len() as u64;
    let mut touched = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = scene_of(&mut rng, 5 + (seed as usize % 6), kinds);
        let config = RigidConfig {
            substeps: 1 + rng.below(4) as u32,
            ..base_config()
        };
        let (rust, vesper) = construct(config, &bodies, &all).unwrap();
        let (rust, failed) = run_both(rust, vesper, STEP_TICKS, &format!("shapes {seed}"));
        assert_eq!(failed, None, "shapes {seed}");
        touched += rust.manifolds().len();
    }
    assert!(touched > 0, "the scenes must make contacts");
}

#[test]
fn shaped_colliders_mix_with_joints_and_sleep() {
    let all = shape_colliders();
    let bodies: Vec<RigidBody> = (0..all.len())
        .map(|i| {
            let mut b = RigidBody::new(
                [0.9 * i as f32, 0.6 + 0.1 * i as f32, 0.0],
                if i == 0 { 0.0 } else { 1.0 },
                [1.0; 3],
                i as u32,
            );
            b.layer_mask = 1;
            b
        })
        .collect();
    let (mut rust, mut vesper) = construct(base_config(), &bodies, &all).unwrap();
    let mut joint = RigidJoint::ball(1, Some(3), [0.0; 3], [0.0; 3]);
    joint.collide_connected = true;
    assert!(add_joint_both(&mut rust, &mut vesper, joint, "shaped"));
    sleep_both(&mut rust, &mut vesper, Some(settle(SLEEP_AFTER)));
    let (_, failed) = run_both(rust, vesper, SLEEP_SCENE_TICKS, "shaped bodies");
    assert_eq!(failed, None);
}

#[test]
fn hull_and_segment_failures_agree() {
    let vertices = unit_sphere_points(MAX_HULL_VERTICES + 1);
    let cube = |s: f32| -> Vec<[f32; 3]> {
        (0..8)
            .map(|i| {
                [
                    if i & 1 == 0 { -s } else { s },
                    if i & 2 == 0 { -s } else { s },
                    if i & 4 == 0 { -s } else { s },
                ]
            })
            .collect()
    };
    let flat = vec![
        [0.0, 0.0, 0.0],
        [1.0, 0.0, 0.0],
        [0.0, 1.0, 0.0],
        [1.0, 1.0, 0.0],
        [0.5, 0.25, 0.0],
    ];
    // Thickness far below the tolerance of the volume test.
    let mut sliver = flat.clone();
    sliver[4][2] = SLIVER_THICKNESS;
    let mut with_nan = cube(1.0);
    with_nan[3][1] = f32::NAN;
    let mut with_inf = cube(1.0);
    with_inf[5][2] = f32::INFINITY;
    let hulls = [
        vertices,
        cube(1.0)[..3].to_vec(),
        flat,
        sliver,
        with_nan,
        with_inf,
        Vec::new(),
    ];
    let mut broken: Vec<ColliderShape> = hulls
        .into_iter()
        .map(|vertices| ColliderShape::ConvexHull { vertices })
        .collect();
    for (a, b, radius) in [
        ([0.0; 3], [1.0, 0.0, 0.0], 0.0),
        ([0.0; 3], [1.0, 0.0, 0.0], -1.0),
        ([f32::NAN, 0.0, 0.0], [1.0; 3], 0.5),
        ([0.0; 3], [f32::INFINITY, 0.0, 0.0], 0.5),
        ([0.0; 3], [1.0; 3], f32::NAN),
    ] {
        broken.push(ColliderShape::Segment { a, b, radius });
    }
    let bodies = [RigidBody::new([0.0, 1.0, 0.0], 1.0, [1.0; 3], 0)];
    for shape in broken {
        let c = [RigidCollider {
            shape: shape.clone(),
            material: RigidMaterial::default(),
        }];
        assert!(construct(base_config(), &bodies, &c).is_none(), "{shape:?}");
    }
    // A pool that does not hold the shapes its records name is malformed.
    let (cw, pool) = collider_input(&shape_colliders());
    let bw: Vec<u32> = bodies.iter().flat_map(body_words).collect();
    let words = config_words(&base_config());
    let max = base_config().max_manifolds as u64;
    assert!(port::rigid_world_new(&words, max, &cw, &pool, &bw).is_ok());
    assert!(port::rigid_world_new(&words, max, &cw, &pool[1..], &bw).is_err());
    assert!(port::rigid_world_new(&words, max, &cw, &[], &bw).is_err());
}

/// Where the failed step's joint is anchored: a finite point whose distance
/// overflows binary32 in the solver.
const FAR_ANCHOR: f32 = 1e20;

#[test]
fn failed_steps_keep_joint_state() {
    let config = RigidConfig {
        substeps: 1,
        ground: None,
        ..base_config()
    };
    let body = RigidBody::new([0.0; 3], 1.0, [1.0; 3], 0);
    let (mut rust, mut vesper) = construct(config, &[body], &colliders()).unwrap();
    let joint = RigidJoint::ball(0, None, [0.0; 3], [FAR_ANCHOR, 0.0, 0.0]);
    assert!(add_joint_both(&mut rust, &mut vesper, joint, "far anchor"));
    let failed = run_both_in(&mut rust, &mut vesper, 2, "far anchor");
    assert!(matches!(failed, Some(RigidError::NonFinite { .. })));
    assert_eq!(
        rust.joint_force(0).map(f32::to_bits),
        Some(0.0f32.to_bits())
    );
    assert_same(&rust, &vesper, "after the failed step");
}

/// The reason code of `set_ccd`'s refusal (rigid_world.ves `CONFIG_CCD`) and
/// its Rust text.
const CONFIG_CCD: u8 = 10;
const CCD_REASON: &str = "ccd motion_fraction must be positive and max_iterations >= 1";
/// Ticks of the fast scenes.
const CCD_TICKS: usize = 30;
/// Speed of the bodies fired at the ground and the wall, and their spin.
const FIRE_SPEED: f32 = 60.0;
const FIRE_SPIN: f32 = 25.0;
/// Where the thin wall stands, and its half thickness.
const WALL_X: f32 = 3.0;
const WALL_HALF_THICKNESS: f32 = 0.05;

fn ccd_both(rust: &mut RigidWorld, vesper: &mut Vr, config: Option<CcdConfig>, resweep: bool) {
    let r = rust.set_ccd(config);
    let c = config.unwrap_or_default();
    let v = port::rigid_world_set_ccd(
        vesper,
        config.is_some(),
        c.motion_fraction.to_bits(),
        c.max_iterations,
    );
    match (r, v) {
        (Ok(()), Ok(())) => {}
        (Err(r), Err(RigidFailure::InvalidConfig(CONFIG_CCD))) => {
            assert_eq!(r, RigidError::InvalidConfig(CCD_REASON));
        }
        (r, v) => panic!("set_ccd: {r:?} vs {v:?}"),
    }
    rust.set_ccd_resweep(resweep);
    port::rigid_world_set_ccd_resweep(vesper, resweep);
}

/// A thin static wall, then bodies of every shape fired at the ground and
/// the wall, spinning.
fn fast_scene(rng: &mut Rng, n: usize, kinds: u64) -> Vec<RigidBody> {
    let mut bodies = vec![RigidBody::new([WALL_X, 2.0, 0.0], 0.0, [0.0; 3], 1)];
    for i in 0..n {
        let mut b = RigidBody::new(
            [
                rng.small(2) - 1.0,
                1.0 + rng.small(2).abs() * 2.0,
                rng.small(2),
            ],
            1.0,
            [1.0; 3],
            rng.below(kinds) as u32,
        );
        b.layer_mask = 1;
        b.orientation = quaternion(rng);
        b.vel = [
            FIRE_SPEED * (0.25 + rng.small(2).abs()),
            -FIRE_SPEED * rng.small(2).abs(),
            rng.small(3),
        ];
        b.ang_vel = [
            FIRE_SPIN * rng.small(1),
            FIRE_SPIN * rng.small(1),
            FIRE_SPIN * rng.small(1),
        ];
        if i % 4 == 3 {
            b.vel[0] = -b.vel[0];
        }
        bodies.push(b);
    }
    bodies
}

/// The shape colliders with the thin wall as collider `len()`.
fn ccd_colliders() -> Vec<RigidCollider> {
    let mut all = shape_colliders();
    all.push(RigidCollider {
        shape: ColliderShape::Box {
            half_extents: [WALL_HALF_THICKNESS, 2.0, 2.0],
        },
        material: RigidMaterial {
            static_friction: 0.5,
            dynamic_friction: 0.5,
            restitution: 0.25,
            rolling_friction: 0.0,
        },
    });
    all
}

fn ccd_worlds(seed: u64, config: CcdConfig, resweep: bool) -> (RigidWorld, Vr) {
    ccd_worlds_in(base_config(), seed, config, resweep)
}

fn ccd_worlds_in(
    world: RigidConfig,
    seed: u64,
    config: CcdConfig,
    resweep: bool,
) -> (RigidWorld, Vr) {
    let all = ccd_colliders();
    let wall = (all.len() - 1) as u32;
    let kinds = wall as u64;
    let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    let mut bodies = fast_scene(&mut rng, 4 + (seed as usize % 5), kinds);
    bodies[0].collider = wall;
    let (mut rust, mut vesper) = construct(world, &bodies, &all).unwrap();
    ccd_both(&mut rust, &mut vesper, Some(config), resweep);
    (rust, vesper)
}

#[test]
fn ccd_worlds_step_identically() {
    let configs = [
        CcdConfig::default(),
        CcdConfig {
            motion_fraction: 0.1,
            max_iterations: 4,
        },
        CcdConfig {
            motion_fraction: 0.25,
            max_iterations: 1,
        },
    ];
    let (mut hits, mut resweeps) = (0, 0);
    for seed in 0..SEEDS {
        for (k, config) in configs.into_iter().enumerate() {
            for resweep in [false, true] {
                let (mut rust, mut vesper) = ccd_worlds(seed, config, resweep);
                let why = format!("ccd seed {seed} config {k} resweep {resweep}");
                for t in 0..CCD_TICKS {
                    let failed = run_both_in(&mut rust, &mut vesper, 1, &format!("{why} tick {t}"));
                    hits += rust.last_ccd_hits();
                    resweeps += rust.last_ccd_resweeps();
                    if failed.is_some() {
                        break;
                    }
                }
            }
        }
    }
    assert!(hits > 0, "some contact must be built at a time of impact");
    assert!(resweeps > 0, "some impact must be re-swept");
}

#[test]
fn ccd_configuration_and_sleep_agree() {
    let (mut rust, mut vesper) = ccd_worlds(1, CcdConfig::default(), false);
    for config in [
        CcdConfig {
            motion_fraction: 0.0,
            ..CcdConfig::default()
        },
        CcdConfig {
            motion_fraction: f32::NAN,
            ..CcdConfig::default()
        },
        CcdConfig {
            max_iterations: 0,
            ..CcdConfig::default()
        },
    ] {
        ccd_both(&mut rust, &mut vesper, Some(config), true);
        assert_same(&rust, &vesper, "refused ccd configuration");
    }
    // CCD with sleeping, joints and a later switch-off.
    sleep_both(&mut rust, &mut vesper, Some(settle(SLEEP_AFTER)));
    let mut joint = RigidJoint::ball(1, Some(2), [0.0; 3], [0.0; 3]);
    joint.collide_connected = true;
    assert!(add_joint_both(&mut rust, &mut vesper, joint, "ccd joint"));
    assert_eq!(
        run_both_in(&mut rust, &mut vesper, CCD_TICKS, "ccd with joints"),
        None
    );
    ccd_both(&mut rust, &mut vesper, None, false);
    assert_eq!(
        run_both_in(&mut rust, &mut vesper, CCD_TICKS, "ccd off"),
        None
    );
}

fn sap_config(base: RigidConfig) -> RigidConfig {
    RigidConfig {
        broadphase: RigidBroadphase::SweepAndPrune,
        ..base
    }
}

#[test]
fn sort_and_sweep_worlds_step_identically() {
    let all = shape_colliders();
    let kinds = all.len() as u64;
    let mut touched = 0;
    for seed in 0..SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
        let bodies = scene_of(&mut rng, 4 + (seed as usize % 9), kinds);
        let config = sap_config(RigidConfig {
            substeps: 1 + rng.below(4) as u32,
            ..base_config()
        });
        let (rust, vesper) = construct(config, &bodies, &all).unwrap();
        let (rust, failed) = run_both(rust, vesper, STEP_TICKS, &format!("sap {seed}"));
        assert_eq!(failed, None, "sap {seed}");
        touched += rust.manifolds().len();
    }
    assert!(touched > 0, "the scenes must make contacts");
}

#[test]
fn sort_and_sweep_failures_agree() {
    let mut rng = Rng(7);
    let bodies = scene(&mut rng, STACK_BODIES);
    let tight = sap_config(RigidConfig {
        max_manifolds: 1,
        ..base_config()
    });
    let (rust, vesper) = construct(tight, &bodies, &colliders()).unwrap();
    let (_, failed) = run_both(rust, vesper, STEP_TICKS, "sap overflow");
    assert!(matches!(failed, Some(RigidError::ManifoldOverflow { .. })));
    // More overlapping pairs than the pair buffer holds: many bodies on top
    // of each other with no manifold room to spare.
    let crowd: Vec<RigidBody> = (0..PILE_BODIES * 4)
        .map(|_| RigidBody::new([0.0, 1.0, 0.0], 1.0, [1.0; 3], 1))
        .collect();
    let config = sap_config(RigidConfig {
        max_manifolds: 1,
        ground: None,
        ..base_config()
    });
    let (rust, vesper) = construct(config, &crowd, &colliders()).unwrap();
    let (_, failed) = run_both(rust, vesper, 2, "sap pair overflow");
    assert!(failed.is_some());
    // Exactly as many pairs as the pair buffer holds is not an overflow of it.
    let exact: Vec<RigidBody> = (0..EXACT_PAIR_BODIES)
        .map(|_| RigidBody::new([0.0, 1.0, 0.0], 1.0, [1.0; 3], 1))
        .collect();
    let config = sap_config(RigidConfig {
        max_manifolds: EXACT_PAIR_MANIFOLDS,
        ground: None,
        ..base_config()
    });
    let (rust, vesper) = construct(config, &exact, &colliders()).unwrap();
    let (_, failed) = run_both(rust, vesper, 2, "sap exact pairs");
    assert!(failed.is_some());
    for field in 0..2 {
        let mut launched = bodies.clone();
        if field == 0 {
            launched[1].pos[1] = f32::MAX;
            launched[1].vel[1] = f32::MAX;
        } else {
            launched[2].vel[0] = f32::MAX;
            launched[2].ang_vel[2] = f32::MAX;
        }
        let config = sap_config(base_config());
        let (rust, vesper) = construct(config, &launched, &colliders()).unwrap();
        let (_, failed) = run_both(rust, vesper, STEP_TICKS, &format!("sap launched {field}"));
        assert!(failed.is_some(), "sap launched {field}");
    }
    // Sort and sweep with CCD and sleeping, on the hull scenes.
    let (mut rust, mut vesper) =
        ccd_worlds_in(sap_config(base_config()), 2, CcdConfig::default(), true);
    sleep_both(&mut rust, &mut vesper, Some(settle(SLEEP_AFTER)));
    assert_eq!(
        run_both_in(&mut rust, &mut vesper, CCD_TICKS, "sap ccd"),
        None
    );
}

/// Most narrowphase threads and the thresholds the thread tests set.
const MAX_THREADS: usize = 64;
const TEST_THREADS: [usize; 3] = [1, 4, MAX_THREADS];
const TEST_THRESHOLDS: [usize; 2] = [1, 1000];

#[test]
fn solver_threads_agree() {
    let (mut rust, mut vesper) = chain_worlds(4);
    for threads in [0, MAX_THREADS + 1, usize::MAX] {
        let r = rust.set_solver_threads(threads);
        let v = port::rigid_world_set_solver_threads(&mut vesper, threads as u64);
        assert_eq!(r, v.map_err(tick_error), "{threads} threads");
        assert_eq!(
            port::rigid_world_solver_threads(&vesper),
            rust.solver_threads() as u64
        );
    }
    for (threads, threshold) in TEST_THREADS
        .into_iter()
        .zip(TEST_THRESHOLDS.into_iter().cycle())
    {
        assert_eq!(rust.set_solver_threads(threads), Ok(()));
        assert_eq!(
            port::rigid_world_set_solver_threads(&mut vesper, threads as u64),
            Ok(())
        );
        rust.set_parallel_threshold(threshold);
        port::rigid_world_set_parallel_threshold(&mut vesper, threshold as u64);
        assert_eq!(
            port::rigid_world_solver_threads(&vesper),
            rust.solver_threads() as u64
        );
        let why = format!("{threads} threads, threshold {threshold}");
        assert_eq!(run_both_in(&mut rust, &mut vesper, STEP_TICKS, &why), None);
    }
}
