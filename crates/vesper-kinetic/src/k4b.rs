//! Differential for the Vesper rigid world (vesper/src/rigid_world.ves)
//! against `rigid::RigidWorld`: construction, validation, state and hash.

use crate::gjk::GjkError;
use crate::k2::{BLAKE3_OFFSET, BOTH_DIGESTS_BYTES, Rng};
use crate::port::{self, RigidFailure};
use crate::rigid::{
    ColliderShape, GroundPlane, RigidBody, RigidCollider, RigidConfig, RigidError, RigidMaterial,
    RigidWorld,
};

type Vr = port::vesper__kinetic__rigid_1world__RigidWorld;

const SEEDS: u64 = 12;
/// Ticks each differential scene runs, and the bodies of the stacked scene.
const STEP_TICKS: usize = 40;
const STACK_BODIES: usize = 6;
const PILE_SEEDS: u64 = 6;
const PILE_BODIES: usize = 7;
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
/// Packed `InvalidConfig` reasons that only the packed form can reach.
const CONFIG_SHAPE: u8 = 7;
const CONFIG_BROADPHASE: u8 = 8;

const CONFIG_REASONS: [&str; 6] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity must be finite",
    "contact_margin must be >= 0",
    "ground height or material",
    "too many bodies or manifolds",
];
const COLLIDER_REASONS: [&str; 4] = [
    "material coefficients must be finite, >= 0, restitution <= 1",
    "sphere radius must be positive",
    "box half extents must be positive",
    "capsule radius must be positive, half height >= 0",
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
        0,
    ]
}

fn collider_words(c: &RigidCollider) -> [u32; COLLIDER_WORDS] {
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
        other => panic!("shape not in this slice: {other:?}"),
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

fn vesper_rigid(
    config: &RigidConfig,
    bodies: &[RigidBody],
    colliders: &[RigidCollider],
) -> Result<Vr, RigidFailure> {
    let cw: Vec<u32> = colliders.iter().flat_map(collider_words).collect();
    let bw: Vec<u32> = bodies.iter().flat_map(body_words).collect();
    port::rigid_world_new(&config_words(config), config.max_manifolds as u64, &cw, &bw)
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

fn assert_same(rust: &RigidWorld, vesper: &Vr, why: &str) {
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
    let want = rust.hash();
    let (sha, b3) = vesper_hashes(vesper);
    assert_eq!(sha, want.sha256, "{why}: sha256");
    assert_eq!(b3, want.blake3, "{why}: blake3");
}

fn construct(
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

fn colliders() -> Vec<RigidCollider> {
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
    (0..n)
        .map(|i| {
            let collider = rng.below(3) as u32;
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

fn base_config() -> RigidConfig {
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
    let cw: Vec<u32> = colliders().iter().flat_map(collider_words).collect();
    let bw: Vec<u32> = bodies.iter().flat_map(body_words).collect();
    let words = config_words(&base_config());
    let max = base_config().max_manifolds as u64;
    assert!(port::rigid_world_new(&words, max, &cw, &bw).is_ok());
    assert!(port::rigid_world_new(&words, max, &cw[1..], &bw).is_err());
    assert!(port::rigid_world_new(&words, max, &cw, &bw[1..]).is_err());
    let mut bad_flag = words;
    bad_flag[GROUND_FLAG_WORD] = 2;
    assert_eq!(
        port::rigid_world_new(&bad_flag, max, &cw, &bw).err(),
        Some(RigidFailure::InvalidConfig(CONFIG_SHAPE))
    );
    let mut other_phase = words;
    other_phase[CONFIG_WORDS - 1] = 1;
    assert_eq!(
        port::rigid_world_new(&other_phase, max, &cw, &bw).err(),
        Some(RigidFailure::InvalidConfig(CONFIG_BROADPHASE))
    );
}

/// Failures of the tick, as the Rust world reports them.
fn tick_error(e: RigidFailure) -> RigidError {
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
    for t in 0..ticks {
        let r = rust.step();
        let v = port::rigid_world_step(&mut vesper);
        let label = format!("{why} tick {t}");
        match (r, v) {
            (Ok(_), Ok(())) => {}
            (Err(r), Err(v)) => {
                assert_eq!(r, tick_error(v), "{label}: error");
                assert_same(&rust, &vesper, &label);
                return (rust, Some(r));
            }
            (r, v) => panic!("{label}: results differ: {r:?} vs {v:?}"),
        }
        assert_eq!(
            port::rigid_world_manifold_count(&vesper),
            rust.manifolds().len() as u64,
            "{label}: manifolds"
        );
        assert_eq!(
            port::rigid_world_layer_count(&vesper),
            rust.last_layer_count() as u64,
            "{label}: layers"
        );
        assert_manifolds(&rust, &vesper, &label);
        assert_same(&rust, &vesper, &label);
    }
    (rust, None)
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
