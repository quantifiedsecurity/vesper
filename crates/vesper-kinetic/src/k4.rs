//! Differential tests of the Vesper soft world (`vesper/src/soft_world.ves`)
//! against the Rust `SoftWorld`. Every comparison must show 0 differences.

use crate::k2::{BLAKE3_OFFSET, BOTH_DIGESTS_BYTES, Rng};
use crate::port::{self, SoftFailure};
use crate::soft::{SoftConfig, SoftConstraint, SoftError, SoftParticle, SoftWorld};

/// Words of a particle in the canonical order (soft_world.ves).
const PARTICLE_WORDS: usize = 7;
/// Words of a constraint (soft_world.ves).
const CONSTRAINT_WORDS: usize = 7;
const KIND_DISTANCE: u32 = 0;
const KIND_VOLUME: u32 = 1;
const CONFIG_WORDS: usize = 8;
const SEEDS: u64 = 6;
// Word of the packed configuration that says whether a ground plane exists.
const GROUND_FLAG_WORD: usize = 5;

fn config_words(c: &SoftConfig) -> [u32; CONFIG_WORDS] {
    [
        c.dt.to_bits(),
        c.substeps,
        c.gravity[0].to_bits(),
        c.gravity[1].to_bits(),
        c.gravity[2].to_bits(),
        u32::from(c.ground.is_some()),
        c.ground.unwrap_or(0.0).to_bits(),
        c.ground_friction.to_bits(),
    ]
}

fn particle_words(p: &SoftParticle) -> [u32; PARTICLE_WORDS] {
    [
        p.pos[0].to_bits(),
        p.pos[1].to_bits(),
        p.pos[2].to_bits(),
        p.vel[0].to_bits(),
        p.vel[1].to_bits(),
        p.vel[2].to_bits(),
        p.inv_mass.to_bits(),
    ]
}

fn constraint_words(c: &SoftConstraint) -> [u32; CONSTRAINT_WORDS] {
    match *c {
        SoftConstraint::Distance {
            a,
            b,
            rest,
            compliance,
        } => [
            KIND_DISTANCE,
            a,
            b,
            0,
            0,
            rest.to_bits(),
            compliance.to_bits(),
        ],
        SoftConstraint::Volume {
            tet,
            rest_volume,
            compliance,
        } => [
            KIND_VOLUME,
            tet[0],
            tet[1],
            tet[2],
            tet[3],
            rest_volume.to_bits(),
            compliance.to_bits(),
        ],
    }
}

const CONFIG_REASONS: [&str; 3] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity, ground and friction must be finite (friction >= 0)",
];
const TOO_MANY: &str = "too many particles or constraints";
const BOX_REASON: &str = "cell size and mass must be positive, 1..=64 cells per axis";
const CONSTRAINT_REASONS: [&str; 5] = [
    "distance constraint names a bad particle pair",
    "rest length and compliance must be finite and >= 0",
    "tetrahedron names bad or repeated particles",
    "tetrahedron rest volume must be finite and non-zero",
    "compliance must be finite and >= 0",
];

pub(crate) fn soft_error(e: SoftFailure) -> SoftError {
    match e {
        SoftFailure::InvalidConfig(c) => SoftError::InvalidConfig(match c {
            1..=3 => CONFIG_REASONS[c as usize - 1],
            4 => TOO_MANY,
            5 => BOX_REASON,
            other => panic!("config reason {other}"),
        }),
        SoftFailure::InvalidParticle { particle } => SoftError::InvalidParticle { particle },
        SoftFailure::InvalidConstraint { constraint, reason } => SoftError::InvalidConstraint {
            constraint,
            reason: CONSTRAINT_REASONS[reason as usize - 1],
        },
        SoftFailure::Coloring(e) => SoftError::Coloring(e),
        SoftFailure::NonFinite { particle } => SoftError::NonFinite { particle },
        SoftFailure::TickOverflow => SoftError::TickOverflow,
    }
}

pub(crate) type Vs = port::vesper__kinetic__soft_1world__SoftWorld;

fn vesper_soft(
    config: &SoftConfig,
    particles: &[SoftParticle],
    constraints: &[SoftConstraint],
) -> Result<Vs, SoftFailure> {
    let pw: Vec<u32> = particles.iter().flat_map(particle_words).collect();
    let cw: Vec<u32> = constraints.iter().flat_map(constraint_words).collect();
    port::soft_world_new(&config_words(config), &pw, &cw)
}

pub(crate) fn construct(
    config: SoftConfig,
    particles: &[SoftParticle],
    constraints: &[SoftConstraint],
) -> Option<(SoftWorld, Vs)> {
    let rust = SoftWorld::new(config, particles, constraints);
    let vesper = vesper_soft(&config, particles, constraints);
    match (rust, vesper) {
        (Ok(r), Ok(v)) => Some((r, v)),
        (Err(r), Err(v)) => {
            assert_eq!(r, soft_error(v));
            None
        }
        (r, v) => panic!(
            "construction differs: {:?} vs {:?}",
            r.map(|_| ()),
            v.map(|_| ())
        ),
    }
}

pub(crate) fn assert_same(rust: &mut SoftWorld, vesper: &mut Vs, why: &str) {
    assert_eq!(port::soft_world_tick(vesper), rust.tick(), "{why}: tick");
    assert_eq!(
        port::soft_world_len(vesper),
        rust.len() as u64,
        "{why}: len"
    );
    assert_eq!(
        port::soft_world_layer_count(vesper),
        rust.layer_count() as u64,
        "{why}: colours"
    );
    for i in 0..rust.len() {
        let mut got = [0u32; PARTICLE_WORDS];
        assert!(port::soft_world_read_particle(vesper, i as u64, &mut got));
        assert_eq!(
            got,
            particle_words(&rust.particle(i).unwrap()),
            "{why}: particle {i}"
        );
    }
    let mut hash = [0u8; BOTH_DIGESTS_BYTES];
    assert!(port::soft_world_hash_into(vesper, &mut hash));
    let want = rust.hash();
    assert_eq!(hash[..BLAKE3_OFFSET], want.sha256, "{why}: sha256");
    assert_eq!(hash[BLAKE3_OFFSET..], want.blake3, "{why}: blake3");
    assert_eq!(
        port::soft_world_volume(vesper).to_bits(),
        rust.volume().to_bits(),
        "{why}: volume"
    );
    assert_eq!(
        port::soft_world_rest_volume(vesper).to_bits(),
        rust.rest_volume().to_bits(),
        "{why}: rest volume"
    );
    assert_eq!(
        port::soft_world_max_strain(vesper),
        rust.max_strain().to_bits(),
        "{why}: strain"
    );
}

/// Steps both worlds and compares them after every tick; returns the ticks
/// that ran.
fn run(rust: &mut SoftWorld, vesper: &mut Vs, ticks: u64) -> u64 {
    for t in 0..ticks {
        let a = rust.step().map(|_| ());
        let b = port::soft_world_step(vesper);
        match (a, b) {
            (Ok(()), Ok(())) => {}
            (Err(a), Err(b)) => {
                assert_eq!(a, soft_error(b));
                assert_same(rust, vesper, "after a failed step");
                return t;
            }
            (a, b) => panic!("step differs: {a:?} vs {b:?}"),
        }
        assert_same(rust, vesper, &format!("tick {t}"));
    }
    ticks
}

fn mesh(params: &BoxParams) -> Result<(Vec<SoftParticle>, Vec<SoftConstraint>), SoftError> {
    SoftWorld::tetrahedral_box(
        params.origin,
        params.cell,
        params.cells,
        params.mass,
        params.compliance,
        params.volume_compliance,
    )
}

#[derive(Clone, Copy)]
struct BoxParams {
    origin: [f32; 3],
    cell: f32,
    cells: [u32; 3],
    mass: f32,
    compliance: f32,
    volume_compliance: f32,
}

fn vesper_mesh(p: &BoxParams) -> Result<(Vec<u32>, Vec<u32>), SoftFailure> {
    let m = port::soft_tetrahedral_box(
        p.origin[0].to_bits(),
        p.origin[1].to_bits(),
        p.origin[2].to_bits(),
        p.cell.to_bits(),
        p.cells[0],
        p.cells[1],
        p.cells[2],
        p.mass.to_bits(),
        p.compliance.to_bits(),
        p.volume_compliance.to_bits(),
    )?;
    Ok((
        port::soft_mesh_particles(&m),
        port::soft_mesh_constraints(&m),
    ))
}

#[test]
fn tetrahedral_boxes_agree() {
    let mut rng = Rng(0x5eed);
    let mut cases = vec![
        BoxParams {
            origin: [0.0, 1.0, 0.0],
            cell: 0.25,
            cells: [2, 2, 2],
            mass: 1.0,
            compliance: 0.0,
            volume_compliance: 0.0,
        },
        BoxParams {
            origin: [-1.5, 0.125, 0.75],
            cell: 0.3,
            cells: [3, 1, 2],
            mass: 2.5,
            compliance: 1.0e-4,
            volume_compliance: 1.0e-6,
        },
    ];
    for _ in 0..6 {
        cases.push(BoxParams {
            origin: [
                rng.below(9) as f32 - 4.0,
                rng.below(5) as f32,
                rng.below(9) as f32 - 4.0,
            ],
            cell: 0.1 + rng.below(9) as f32 * 0.07,
            cells: [
                1 + rng.below(4) as u32,
                1 + rng.below(4) as u32,
                1 + rng.below(4) as u32,
            ],
            mass: 0.5 + rng.below(8) as f32,
            compliance: rng.below(3) as f32 * 1.0e-5,
            volume_compliance: rng.below(3) as f32 * 1.0e-7,
        });
    }
    for p in cases {
        let (parts, cons) = mesh(&p).unwrap();
        let (vp, vc) = vesper_mesh(&p).unwrap();
        let want_p: Vec<u32> = parts.iter().flat_map(particle_words).collect();
        let want_c: Vec<u32> = cons.iter().flat_map(constraint_words).collect();
        assert_eq!(vp, want_p, "particles of {:?}", p.cells);
        assert_eq!(vc, want_c, "constraints of {:?}", p.cells);
    }
    for bad in [
        BoxParams {
            cell: 0.0,
            ..BoxParams {
                origin: [0.0; 3],
                cell: 1.0,
                cells: [1, 1, 1],
                mass: 1.0,
                compliance: 0.0,
                volume_compliance: 0.0,
            }
        },
        BoxParams {
            cell: f32::NAN,
            ..BoxParams {
                origin: [0.0; 3],
                cell: 1.0,
                cells: [1, 1, 1],
                mass: 1.0,
                compliance: 0.0,
                volume_compliance: 0.0,
            }
        },
        BoxParams {
            mass: -1.0,
            ..BoxParams {
                origin: [0.0; 3],
                cell: 1.0,
                cells: [1, 1, 1],
                mass: 1.0,
                compliance: 0.0,
                volume_compliance: 0.0,
            }
        },
        BoxParams {
            cells: [0, 1, 1],
            ..BoxParams {
                origin: [0.0; 3],
                cell: 1.0,
                cells: [1, 1, 1],
                mass: 1.0,
                compliance: 0.0,
                volume_compliance: 0.0,
            }
        },
        BoxParams {
            cells: [1, 65, 1],
            ..BoxParams {
                origin: [0.0; 3],
                cell: 1.0,
                cells: [1, 1, 1],
                mass: 1.0,
                compliance: 0.0,
                volume_compliance: 0.0,
            }
        },
    ] {
        let a = mesh(&bad).unwrap_err();
        let b = vesper_mesh(&bad).unwrap_err();
        assert_eq!(a, soft_error(b));
    }
}

#[test]
fn soft_worlds_step_identically() {
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15));
        let (mut particles, mut constraints) = mesh(&BoxParams {
            origin: [0.0, 0.5 + seed as f32 * 0.125, 0.0],
            cell: 0.25,
            cells: [2 + (seed % 2) as u32, 2, 2],
            mass: 1.0,
            compliance: 1.0e-6 * (seed % 3) as f32,
            volume_compliance: 1.0e-7 * (seed % 2) as f32,
        })
        .unwrap();
        // Pin some particles, give others a velocity, add a loose rope.
        for p in &mut particles {
            if rng.below(9) == 0 {
                p.inv_mass = 0.0;
                p.vel = [0.5, 0.0, 0.0]; // dropped at construction
            } else {
                p.vel = [rng.below(5) as f32 * 0.25 - 0.5, 0.0, 0.25];
            }
        }
        let first = particles.len() as u32;
        for k in 0..4u32 {
            particles.push(SoftParticle {
                pos: [3.0 + k as f32 * 0.25, 2.0, 0.0],
                vel: [0.0; 3],
                inv_mass: if k == 0 { 0.0 } else { 1.0 },
            });
            if k > 0 {
                constraints.push(SoftConstraint::Distance {
                    a: first + k - 1,
                    b: first + k,
                    rest: 0.25,
                    compliance: 0.0,
                });
            }
        }
        let config = SoftConfig {
            substeps: 8 + 8 * (seed % 2) as u32,
            ground: if seed % 3 == 0 { None } else { Some(0.0) },
            ground_friction: if seed % 2 == 0 { 0.5 } else { 0.0 },
            ..SoftConfig::default()
        };
        let (mut rust, mut vesper) = construct(config, &particles, &constraints).unwrap();
        assert_same(&mut rust, &mut vesper, "built");
        assert_eq!(run(&mut rust, &mut vesper, 120), 120);
    }
}

#[test]
fn construction_and_step_failures_agree() {
    let mut rng = Rng(3);
    let (particles, constraints) = mesh(&BoxParams {
        origin: [0.0, 1.0, 0.0],
        cell: 0.25,
        cells: [1, 1, 1],
        mass: 1.0,
        compliance: 0.0,
        volume_compliance: 0.0,
    })
    .unwrap();
    let base = SoftConfig::default();
    let nan = f32::NAN;
    for config in [
        SoftConfig { dt: 0.0, ..base },
        SoftConfig { dt: nan, ..base },
        SoftConfig {
            substeps: 0,
            ..base
        },
        SoftConfig {
            substeps: 65,
            ..base
        },
        SoftConfig {
            gravity: [0.0, nan, 0.0],
            ..base
        },
        SoftConfig {
            ground: Some(f32::INFINITY),
            ..base
        },
        SoftConfig {
            ground_friction: -1.0,
            ..base
        },
        SoftConfig {
            ground_friction: nan,
            ..base
        },
    ] {
        assert!(construct(config, &particles, &constraints).is_none());
    }
    for damage in [
        |p: &mut SoftParticle| p.pos[1] = f32::NAN,
        |p: &mut SoftParticle| p.vel[2] = f32::INFINITY,
        |p: &mut SoftParticle| p.inv_mass = -1.0,
    ] {
        let mut broken = particles.clone();
        damage(&mut broken[2]);
        assert!(construct(base, &broken, &constraints).is_none());
    }
    for damage in [
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Distance {
                a: 99,
                b: 0,
                rest: 1.0,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Distance {
                a: 1,
                b: 1,
                rest: 1.0,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Distance {
                a: 0,
                b: 1,
                rest: f32::NAN,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Volume {
                tet: [0, 1, 2, 2],
                rest_volume: 1.0,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Volume {
                tet: [0, 1, 2, 99],
                rest_volume: 1.0,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Volume {
                tet: [0, 1, 2, 3],
                rest_volume: 0.0,
                compliance: 0.0,
            }
        },
        |c: &mut SoftConstraint| {
            *c = SoftConstraint::Volume {
                tet: [0, 1, 2, 3],
                rest_volume: 1.0,
                compliance: -1.0,
            }
        },
    ] {
        let mut broken = constraints.clone();
        damage(&mut broken[3]);
        assert!(construct(base, &particles, &broken).is_none());
    }
    // A constraint web that needs more than 64 colours.
    let hub: Vec<SoftParticle> = (0..70)
        .map(|k| SoftParticle {
            pos: [k as f32, 1.0, 0.0],
            vel: [0.0; 3],
            inv_mass: 1.0,
        })
        .collect();
    let star: Vec<SoftConstraint> = (1..70)
        .map(|b| SoftConstraint::Distance {
            a: 0,
            b,
            rest: 1.0,
            compliance: 0.0,
        })
        .collect();
    assert!(construct(base, &hub, &star).is_none());
    // A step that leaves the finite range reports the same particle and
    // leaves the world unchanged.
    let mut blown = particles.clone();
    blown[1].pos = [f32::MAX, 0.0, 0.0];
    blown[1].vel = [f32::MAX, 0.0, 0.0];
    blown[1].inv_mass = 1.0;
    let (mut rust, mut vesper) = construct(base, &blown, &[]).unwrap();
    let ran = run(&mut rust, &mut vesper, 4);
    assert!(ran < 4, "the step overflows (ran {ran})");
    // A packed constraint with a kind tag that is neither distance nor volume
    // is malformed, even when its other words describe a valid tetrahedron.
    let pw: Vec<u32> = particles.iter().flat_map(particle_words).collect();
    let mut cw: Vec<u32> = constraints.iter().flat_map(constraint_words).collect();
    let volume = cw
        .chunks(CONSTRAINT_WORDS)
        .position(|c| c[0] == KIND_VOLUME)
        .expect("a box has a tetrahedron");
    assert!(port::soft_world_new(&config_words(&base), &pw, &cw).is_ok());
    cw[volume * CONSTRAINT_WORDS] = KIND_VOLUME + 1;
    assert!(port::soft_world_new(&config_words(&base), &pw, &cw).is_err());
    let mut bad_flag = config_words(&base);
    bad_flag[GROUND_FLAG_WORD] = 2;
    assert!(
        port::soft_world_new(
            &bad_flag,
            &pw,
            &constraints
                .iter()
                .flat_map(constraint_words)
                .collect::<Vec<u32>>()
        )
        .is_err()
    );
    let _ = rng.next();
}
