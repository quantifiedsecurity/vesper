//! Differential tests of the Vesper world (`vesper/src/engine.ves`: scalar
//! solver, Morton-cell broadphase) against the Rust `World`. Every
//! comparison must show 0 differences.

use crate::k2::Rng;
use crate::port::{self, EngineError};
use crate::tile::Body;
use crate::world::{
    ContactMaterial, DistanceConstraint, SphereCollider, StepError, World, WorldConfig,
};

/// Words of a body record in the canonical hash order (tile.ves).
const BODY_WORDS: usize = 10;
/// Bytes of the snapshot header.
const HEADER_BYTES: usize = 48;
const SEEDS: u64 = 8;
// Word of the packed configuration that says whether a ground plane exists.
const GROUND_FLAG_WORD: usize = 5;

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

/// The configuration words `engine::new` takes (CONFIG_WORDS in engine.ves).
fn config_words(c: &WorldConfig) -> [u32; 12] {
    [
        c.dt.to_bits(),
        c.substeps,
        c.gravity[0].to_bits(),
        c.gravity[1].to_bits(),
        c.gravity[2].to_bits(),
        u32::from(c.ground_y.is_some()),
        c.ground_y.unwrap_or(0.0).to_bits(),
        c.cell_size.to_bits(),
        c.grid_origin[0].to_bits(),
        c.grid_origin[1].to_bits(),
        c.grid_origin[2].to_bits(),
        c.contact_margin.to_bits(),
    ]
}

/// The reasons `engine.ves` numbers (`InvalidConfig` codes).
const CONFIG_REASONS: [&str; 9] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "non-finite vector",
    "cell_size must be positive",
    "contact_margin must be >= 0",
    "too many bodies",
    "collider radius must be positive",
    "cell_size smaller than largest collider diameter plus margin",
    "max_contacts too large",
];
/// `InvalidBody` field codes.
const BODY_FIELDS: [&str; 6] = [
    "position or velocity",
    "inv_mass",
    "compliance_alpha",
    "velocity change",
    "velocity change on a static body",
    "velocity change overflows",
];
const JOINT_REASONS: [&str; 3] = [
    "unknown body",
    "links a body to itself",
    "rest length and compliance must be finite and >= 0",
];
const MATERIAL_REASONS: [&str; 3] = [
    "static_friction must be >= 0",
    "dynamic_friction must be >= 0",
    "restitution must be in [0, 1]",
];

/// The `StepError` the Vesper error stands for.
fn step_error(e: EngineError) -> StepError {
    match e {
        EngineError::InvalidConfig(c) => StepError::InvalidConfig(CONFIG_REASONS[c as usize - 1]),
        EngineError::InvalidBody { body, field } => StepError::InvalidBody {
            body,
            field: BODY_FIELDS[field as usize - 1],
        },
        EngineError::UnknownCollider { body, collider } => {
            StepError::UnknownCollider { body, collider }
        }
        EngineError::InvalidJoint { joint, reason } => StepError::InvalidJoint {
            joint,
            reason: JOINT_REASONS[reason as usize - 1],
        },
        EngineError::ContactOverflow { capacity } => StepError::ContactOverflow { capacity },
        EngineError::Coloring(e) => StepError::Coloring(e),
        EngineError::TickOverflow => StepError::TickOverflow,
        EngineError::SweepTooLarge { body } => StepError::SweepTooLarge { body },
        EngineError::InvalidMaterial(c) => {
            StepError::InvalidMaterial(MATERIAL_REASONS[c as usize - 1])
        }
    }
}

type Vw = port::vesper__kinetic__engine__World;

fn vesper_world(
    config: &WorldConfig,
    bodies: &[Body],
    colliders: &[SphereCollider],
    joints: &[DistanceConstraint],
    id: u64,
) -> Result<Vw, EngineError> {
    let records: Vec<u32> = bodies.iter().flat_map(record).collect();
    let radii: Vec<u32> = colliders.iter().map(|c| c.radius.to_bits()).collect();
    let joint_words: Vec<u32> = joints
        .iter()
        .flat_map(|j| [j.a, j.b, j.rest_length.to_bits(), j.compliance.to_bits()])
        .collect();
    port::world_new(
        &config_words(config),
        config.max_contacts as u64,
        id,
        &records,
        &radii,
        &joint_words,
    )
}

fn assert_same_construction(
    config: WorldConfig,
    bodies: &[Body],
    colliders: &[SphereCollider],
    joints: &[DistanceConstraint],
) -> Option<(World, Vw)> {
    let rust = World::new(config, bodies, colliders, joints);
    let vesper = vesper_world(&config, bodies, colliders, joints, 1);
    match (rust, vesper) {
        (Ok(r), Ok(v)) => Some((r, v)),
        (Err(r), Err(v)) => {
            assert_eq!(r, step_error(v));
            None
        }
        (r, v) => panic!(
            "construction differs: {:?} vs {:?}",
            r.map(|_| ()),
            v.map(|_| ())
        ),
    }
}

fn assert_same_state(rust: &World, vesper: &Vw, why: &str) {
    assert_eq!(port::world_tick(vesper), rust.tick(), "{why}: tick");
    assert_eq!(
        port::world_body_count(vesper),
        rust.bodies().len() as u64,
        "{why}: bodies"
    );
    for i in 0..rust.bodies().len() {
        let mut rec = [0u32; BODY_WORDS];
        assert!(port::world_read_body(vesper, i as u64, &mut rec));
        assert_eq!(
            rec,
            record(&rust.bodies().get(i).unwrap()),
            "{why}: body {i}"
        );
    }
}

/// The diagnostics compare bit for bit (an empty or all-static world sums to -0.0).
fn assert_same_diagnostics(rust: &World, vesper: &Vw, why: &str) {
    assert_eq!(
        port::world_kinetic_energy(vesper).to_bits(),
        rust.kinetic_energy().to_bits(),
        "{why}: kinetic energy"
    );
    assert_eq!(
        port::world_potential_energy(vesper).to_bits(),
        rust.potential_energy().to_bits(),
        "{why}: potential energy"
    );
    assert_eq!(
        port::world_max_joint_error(vesper),
        rust.max_joint_error().to_bits(),
        "{why}: joint error"
    );
    assert_eq!(
        port::world_max_penetration(vesper),
        rust.max_penetration().to_bits(),
        "{why}: penetration"
    );
}

fn vesper_header(vesper: &mut Vw) -> [u8; HEADER_BYTES] {
    let mut out = [0u8; HEADER_BYTES];
    assert!(port::world_header_into(vesper, &mut out));
    out
}

fn base_config() -> WorldConfig {
    WorldConfig {
        max_contacts: 512,
        ..WorldConfig::default()
    }
}

const RADII: [f32; 2] = [0.25, 0.375];

fn colliders() -> Vec<SphereCollider> {
    RADII
        .iter()
        .map(|&radius| SphereCollider { radius })
        .collect()
}

/// A pile on a grid with pendulum chains, static anchors, two collider
/// sizes, layer masks and body compliance.
fn scene(rng: &mut Rng, side: i32) -> (Vec<Body>, Vec<DistanceConstraint>) {
    let mut bodies = Vec::new();
    for gx in 0..side {
        for gz in 0..side {
            for level in 0..3 {
                let collider = (rng.below(3) == 0) as u32;
                bodies.push(Body {
                    pos: [
                        gx as f32 * 0.625 + rng.small(0) * 0.0,
                        0.5 + level as f32 * 0.5 + (gx + gz) as f32 * 0.0625,
                        gz as f32 * 0.625,
                    ],
                    vel: [rng.small(1), rng.small(1), rng.small(1)],
                    inv_mass: if rng.below(11) == 0 { 0.0 } else { 1.0 },
                    compliance_alpha: if rng.below(5) == 0 { 1.0 / 1024.0 } else { 0.0 },
                    collider_asset_id: collider,
                    collision_layer_mask: 1 + rng.below(3) as u32,
                });
            }
        }
    }
    let n = bodies.len() as u32;
    let mut joints = Vec::new();
    for k in 0..n.saturating_sub(3) {
        if rng.below(3) == 0 {
            let (a, b) = (k, k + 1 + rng.below(3) as u32);
            let pa = bodies[a as usize].pos;
            let pb = bodies[b as usize].pos;
            let d = ((pa[0] - pb[0]).powi(2) + (pa[1] - pb[1]).powi(2) + (pa[2] - pb[2]).powi(2))
                .sqrt();
            joints.push(DistanceConstraint {
                a,
                b,
                rest_length: d,
                compliance: if rng.below(2) == 0 { 0.0 } else { 1.0 / 8192.0 },
            });
        }
    }
    (bodies, joints)
}

/// Steps both worlds `ticks` times and returns the contacts they found.
fn run_ticks(rust: &mut World, vesper: &mut Vw, rng: &mut Rng, ticks: u64) -> u64 {
    let mut contacts = 0;
    for t in 0..ticks {
        if rng.below(5) == 0 {
            let body = rng.below(rust.bodies().len() as u64 + 2) as usize;
            let dv = [rng.small(2), rng.small(2), rng.small(2)];
            let a = rust.apply_velocity_change(body, dv);
            let b = port::world_apply_dv(
                vesper,
                body as u64,
                dv[0].to_bits(),
                dv[1].to_bits(),
                dv[2].to_bits(),
            );
            match (a, b) {
                (Ok(()), Ok(())) => {}
                (Err(a), Err(b)) => assert_eq!(a, step_error(b)),
                (a, b) => panic!("velocity change differs: {a:?} vs {b:?}"),
            }
        }
        let a = rust.step();
        let b = port::world_step(vesper);
        match (a, b) {
            (Ok(h), Ok(count)) => {
                assert_eq!(u64::from(h.manifold_count), count, "tick {t}: manifolds");
                contacts += count;
                assert_eq!(h.encode(), vesper_header(vesper), "tick {t}: header");
            }
            (Err(a), Err(b)) => {
                assert_eq!(a, step_error(b));
                return contacts;
            }
            (a, b) => panic!("step differs: {:?} vs {:?}", a.map(|_| ()), b),
        }
        assert_same_state(rust, vesper, &format!("tick {t}"));
        assert_same_diagnostics(rust, vesper, &format!("tick {t}"));
    }
    contacts
}

#[test]
fn worlds_step_identically() {
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (bodies, joints) = scene(&mut rng, 3 + (seed % 3) as i32);
        let (mut rust, mut vesper) =
            assert_same_construction(base_config(), &bodies, &colliders(), &joints)
                .expect("a valid world");
        assert_same_state(&rust, &vesper, "built");
        assert_same_diagnostics(&rust, &vesper, "built");
        if seed % 2 == 0 {
            let m = ContactMaterial {
                static_friction: 0.5,
                dynamic_friction: 0.25,
                restitution: if seed % 4 == 0 { 0.5 } else { 0.0 },
            };
            rust.set_contact_material(m).unwrap();
            port::world_set_contact_material(
                &mut vesper,
                m.static_friction.to_bits(),
                m.dynamic_friction.to_bits(),
                m.restitution.to_bits(),
            )
            .unwrap();
        }
        let contacts = run_ticks(&mut rust, &mut vesper, &mut rng, 90);
        assert!(
            contacts > 100,
            "seed {seed}: the piles touch ({contacts} contacts)"
        );
        assert!(
            port::world_layer_count(&vesper) > 1,
            "seed {seed}: several colours"
        );
    }
}

#[test]
fn construction_failures_agree() {
    let mut rng = Rng(7);
    let (bodies, joints) = scene(&mut rng, 2);
    let nan = f32::NAN;
    let configs = [
        WorldConfig {
            dt: 0.0,
            ..base_config()
        },
        WorldConfig {
            dt: nan,
            ..base_config()
        },
        WorldConfig {
            substeps: 0,
            ..base_config()
        },
        WorldConfig {
            substeps: 65,
            ..base_config()
        },
        WorldConfig {
            gravity: [0.0, f32::INFINITY, 0.0],
            ..base_config()
        },
        WorldConfig {
            grid_origin: [0.0, nan, 0.0],
            ..base_config()
        },
        WorldConfig {
            ground_y: Some(f32::INFINITY),
            ..base_config()
        },
        WorldConfig {
            cell_size: 0.0,
            ..base_config()
        },
        WorldConfig {
            contact_margin: -1.0,
            ..base_config()
        },
        WorldConfig {
            cell_size: 0.5,
            ..base_config()
        },
        WorldConfig {
            max_contacts: u32::MAX as usize,
            ..base_config()
        },
        WorldConfig {
            max_contacts: usize::MAX,
            ..base_config()
        },
        WorldConfig {
            ground_y: None,
            ..base_config()
        },
    ];
    for config in configs {
        let _ = assert_same_construction(config, &bodies, &colliders(), &joints);
    }
    assert!(
        assert_same_construction(
            base_config(),
            &bodies,
            &[SphereCollider { radius: 0.0 }],
            &joints
        )
        .is_none()
    );
    for (i, damage) in [
        |b: &mut Body| b.pos[1] = f32::NAN,
        |b: &mut Body| b.vel[0] = f32::INFINITY,
        |b: &mut Body| b.inv_mass = -1.0,
        |b: &mut Body| b.compliance_alpha = f32::NAN,
        |b: &mut Body| b.collider_asset_id = 9,
    ]
    .iter()
    .enumerate()
    {
        let mut broken = bodies.clone();
        damage(&mut broken[i + 1]);
        assert!(assert_same_construction(base_config(), &broken, &colliders(), &joints).is_none());
    }
    for damage in [
        |j: &mut DistanceConstraint| j.a = 999,
        |j: &mut DistanceConstraint| j.b = j.a,
        |j: &mut DistanceConstraint| j.rest_length = f32::NAN,
        |j: &mut DistanceConstraint| j.compliance = -1.0,
    ] {
        let mut broken = joints.clone();
        damage(&mut broken[0]);
        assert!(assert_same_construction(base_config(), &bodies, &colliders(), &broken).is_none());
    }
    // Packed inputs with a partial record are malformed, not shortened.
    let records: Vec<u32> = bodies.iter().flat_map(record).collect();
    let radii: Vec<u32> = colliders().iter().map(|c| c.radius.to_bits()).collect();
    let joint_words: Vec<u32> = joints
        .iter()
        .flat_map(|j| [j.a, j.b, j.rest_length.to_bits(), j.compliance.to_bits()])
        .collect();
    let words = config_words(&base_config());
    let max = base_config().max_contacts as u64;
    assert!(port::world_new(&words, max, 1, &records, &radii, &joint_words).is_ok());
    let partial_joint = &joint_words[..joint_words.len() - 1];
    assert!(port::world_new(&words, max, 1, &records, &radii, partial_joint).is_err());
    let partial_body = &records[..records.len() - 1];
    assert!(port::world_new(&words, max, 1, partial_body, &radii, &joint_words).is_err());
    // The ground flag is 0 or 1.
    let mut bad_flag = words;
    bad_flag[GROUND_FLAG_WORD] = 2;
    assert!(port::world_new(&bad_flag, max, 1, &records, &radii, &joint_words).is_err());
}

#[test]
fn step_failures_agree() {
    let mut rng = Rng(11);
    let (bodies, joints) = scene(&mut rng, 3);
    // Too few contacts for a dense pile.
    let tight = WorldConfig {
        max_contacts: 4,
        ..base_config()
    };
    let (mut rust, mut vesper) =
        assert_same_construction(tight, &bodies, &colliders(), &joints).unwrap();
    run_ticks(&mut rust, &mut vesper, &mut rng, 3);
    // A body that moves too far in one tick.
    let (mut rust, mut vesper) =
        assert_same_construction(base_config(), &bodies, &colliders(), &joints).unwrap();
    let a = rust.apply_velocity_change(0, [1.0e9, 0.0, 0.0]);
    let b = port::world_apply_dv(&mut vesper, 0, 1.0e9f32.to_bits(), 0, 0);
    assert_eq!(a.is_ok(), b.is_ok());
    run_ticks(&mut rust, &mut vesper, &mut rng, 2);
    // Material checks.
    for m in [
        ContactMaterial {
            static_friction: -1.0,
            ..Default::default()
        },
        ContactMaterial {
            dynamic_friction: f32::NAN,
            ..Default::default()
        },
        ContactMaterial {
            restitution: 1.5,
            ..Default::default()
        },
    ] {
        let a = rust.set_contact_material(m).unwrap_err();
        let b = port::world_set_contact_material(
            &mut vesper,
            m.static_friction.to_bits(),
            m.dynamic_friction.to_bits(),
            m.restitution.to_bits(),
        )
        .unwrap_err();
        assert_eq!(a, step_error(b));
    }
}

#[test]
fn empty_and_static_worlds_sum_to_negative_zero() {
    let static_body = Body {
        pos: [0.0, 1.0, 0.0],
        vel: [0.0; 3],
        inv_mass: 0.0,
        compliance_alpha: 0.0,
        collider_asset_id: 0,
        collision_layer_mask: 1,
    };
    for bodies in [vec![], vec![static_body]] {
        let (rust, vesper) =
            assert_same_construction(base_config(), &bodies, &colliders(), &[]).unwrap();
        assert_same_diagnostics(&rust, &vesper, "static");
    }
}

#[test]
fn rollback_through_the_world_agrees() {
    use crate::rollback::SnapshotRing;
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x2545_f491_4f6c_dd1d));
        let (bodies, joints) = scene(&mut rng, 3);
        let (mut rust, mut vesper) =
            assert_same_construction(base_config(), &bodies, &colliders(), &joints).unwrap();
        let mut rust_ring = SnapshotRing::new(&rust, 3).unwrap();
        let mut vesper_ring = port::world_new_ring(&vesper, 5, 3).unwrap();
        run_ticks(&mut rust, &mut vesper, &mut rng, 10);
        let rt = rust_ring.capture(&rust).unwrap();
        let vt = port::world_capture(&vesper, &mut vesper_ring).unwrap();
        assert_eq!(rt.saved_tick(), port::rollback_ticket_saved_tick(&vt));
        run_ticks(&mut rust, &mut vesper, &mut rng, 20);
        let tick = rust_ring.rewind(rt, &mut rust).unwrap();
        let o = port::world_rewind(&mut vesper, &mut vesper_ring, vt);
        match o.as_ref().view() {
            port::vesper__kinetic__rollback__RewindOutcomeView::Restored(t) => assert_eq!(t, tick),
            _ => panic!("rewind refused"),
        }
        assert!(port::rewind_outcome_into_ticket(o).is_none());
        assert_same_state(&rust, &vesper, "rewound");
        // Re-simulating from the checkpoint stays identical.
        run_ticks(&mut rust, &mut vesper, &mut rng, 20);
        // A ring of another world refuses the checkpoint.
        let other = vesper_world(&base_config(), &bodies, &colliders(), &joints, 99).unwrap();
        assert!(matches!(
            port::world_capture(&other, &mut vesper_ring),
            Err(port::RollbackError::ForeignWorld)
        ));
    }
}
