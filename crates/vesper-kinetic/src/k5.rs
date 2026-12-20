//! Differential tests of the Vesper articulation (`vesper/src/articulated.ves`)
//! against the Rust `Articulation`. Every comparison must show 0 differences.

use crate::articulation::{
    Articulation, ArticulationConfig, ArticulationDrive, ArticulationError, ArticulationJoint,
    ArticulationLink, MAX_ARTICULATION_LINKS,
};
use crate::k2::Rng;
use crate::port::{self, ArticulationFailure};

type Va = port::vesper__kinetic__articulated__Articulation;

/// Words of a link in the `lu` input: parent + 1 (0 for a root), revolute.
const LU_WORDS: usize = 2;
/// Lanes of a link in the `lf` input (articulated.ves): axis, offset, mass,
/// centre of mass, inertia rows, q, q̇, damping, friction, drive.
const LF_LANES: usize = 29;
/// Lanes of the drive in `lf`: present, target position, target velocity,
/// stiffness, damping, max effort.
const DRIVE_LANES: usize = 6;
/// Lanes of a link pose: origin, then the rotation by rows.
const POSE_LANES: usize = 12;
const VECTOR_LANES: usize = 3;
const ENERGY_LANES: usize = 2;
const DIGEST_BYTES: usize = 32;
const SEEDS: u64 = 12;
const TICKS: u64 = 24;
/// Most links of a random chain, and the draws that shape its links.
const MAX_RANDOM_LINKS: u64 = 10;
const ROOT_ONE_IN: u64 = 4;
const DRIVE_ONE_IN: u64 = 3;
const PRISMATIC_ONE_IN: u64 = 3;
const FRICTION_ONE_IN: u64 = 3;
/// Multiples of 1/VALUE_STEPS give the exact binary64 draws.
const VALUE_STEPS: u64 = 16;
const SMALL_LIMIT: i64 = 2;
const MASS_STEP: f64 = 0.5;
const MASS_CHOICES: u64 = 6;
const DIAGONAL_BASE: f64 = 0.125;
const DIAGONAL_CHOICES: u64 = 8;
const OFF_DIAGONAL_LIMIT: i64 = 1;
const OFF_DIAGONAL_SCALE: f64 = 0.0625;
const DAMPING_CHOICES: [f64; 3] = [0.0, 0.1, 0.5];
const FRICTION_CHOICES: [f64; 3] = [0.1, 0.25, 0.5];
const STIFFNESS_CHOICES: [f64; 3] = [0.0, 5.0, 50.0];
const DRIVE_DAMPING_CHOICES: [f64; 3] = [0.0, 1.0, 10.0];
const MAX_EFFORT_CHOICES: [f64; 3] = [0.5, 5.0, f64::INFINITY];
const DT: f64 = 1.0 / 120.0;
const SUBSTEPS: u32 = 8;
const GRAVITY: [f64; 3] = [0.0, -9.81, 0.0];
/// Past the largest link count.
const TOO_MANY_LINKS: usize = MAX_ARTICULATION_LINKS + 1;
const OVER_SUBSTEPS: u32 = 65;
const BEYOND_LINK: usize = 7;
/// A rate no step survives: the first substep overflows binary64.
const HUGE_RATE: f64 = 1.0e300;

const CONFIG_REASONS: [&str; 3] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity must be finite",
];
const LINK_REASONS: [&str; 13] = [
    "parent must be an earlier link",
    "joint axis must be finite and non-zero",
    "mass must be finite and positive",
    "joint offset and centre of mass must be finite",
    "inertia must be finite",
    "inertia must be symmetric",
    "inertia diagonal must be >= 0",
    "initial q and qd must be finite",
    "damping must be finite and >= 0",
    "friction must be finite and >= 0",
    "drive targets must be finite, gains >= 0, max_effort > 0",
    "q and qd must be finite",
    "joint torque must be finite",
];

fn config(dt: f64, substeps: u32, gravity: [f64; 3]) -> ArticulationConfig {
    ArticulationConfig {
        dt,
        substeps,
        gravity,
    }
}

/// A multiple of 1/`VALUE_STEPS` in `[-lim, lim]`, exact in binary64.
fn value(rng: &mut Rng, lim: i64) -> f64 {
    (rng.below(2 * lim as u64 * VALUE_STEPS + 1) as i64 - lim * VALUE_STEPS as i64) as f64
        / VALUE_STEPS as f64
}

fn vector(rng: &mut Rng, lim: i64) -> [f64; 3] {
    [value(rng, lim), value(rng, lim), value(rng, lim)]
}

fn choice(rng: &mut Rng, from: &[f64; 3]) -> f64 {
    from[rng.below(from.len() as u64) as usize]
}

fn random_link(rng: &mut Rng, index: usize) -> ArticulationLink {
    let parent = if index == 0 || rng.below(ROOT_ONE_IN) == 0 {
        None
    } else {
        Some(rng.below(index as u64) as usize)
    };
    let mut axis = vector(rng, SMALL_LIMIT);
    if axis == [0.0; 3] {
        axis = [0.0, 0.0, 1.0];
    }
    let joint = if rng.below(PRISMATIC_ONE_IN) == 0 {
        ArticulationJoint::Prismatic { axis }
    } else {
        ArticulationJoint::Revolute { axis }
    };
    let mass = MASS_STEP * (1 + rng.below(MASS_CHOICES)) as f64;
    let mut inertia = [[0.0; 3]; 3];
    // `a` and `b` index the symmetric matrix twice.
    #[allow(clippy::needless_range_loop)]
    for a in 0..VECTOR_LANES {
        inertia[a][a] = DIAGONAL_BASE * (1 + rng.below(DIAGONAL_CHOICES)) as f64;
        #[allow(clippy::needless_range_loop)]
        for b in a + 1..VECTOR_LANES {
            let x = value(rng, OFF_DIAGONAL_LIMIT) * OFF_DIAGONAL_SCALE;
            inertia[a][b] = x;
            inertia[b][a] = x;
        }
    }
    let mut link = ArticulationLink::new(
        parent,
        joint,
        vector(rng, OFF_DIAGONAL_LIMIT),
        mass,
        vector(rng, OFF_DIAGONAL_LIMIT),
        inertia,
    );
    link.q = value(rng, OFF_DIAGONAL_LIMIT);
    link.qd = value(rng, OFF_DIAGONAL_LIMIT);
    link.damping = choice(rng, &DAMPING_CHOICES);
    if rng.below(FRICTION_ONE_IN) == 0 {
        link.friction = choice(rng, &FRICTION_CHOICES);
    }
    if rng.below(DRIVE_ONE_IN) == 0 {
        link.drive = Some(ArticulationDrive {
            target_position: value(rng, OFF_DIAGONAL_LIMIT),
            target_velocity: value(rng, OFF_DIAGONAL_LIMIT),
            stiffness: choice(rng, &STIFFNESS_CHOICES),
            damping: choice(rng, &DRIVE_DAMPING_CHOICES),
            max_effort: choice(rng, &MAX_EFFORT_CHOICES),
        });
    }
    link
}

fn random_links(rng: &mut Rng) -> Vec<ArticulationLink> {
    let n = 1 + rng.below(MAX_RANDOM_LINKS) as usize;
    (0..n).map(|i| random_link(rng, i)).collect()
}

fn drive_lanes(d: Option<ArticulationDrive>) -> [f64; DRIVE_LANES] {
    match d {
        Some(d) => [
            1.0,
            d.target_position,
            d.target_velocity,
            d.stiffness,
            d.damping,
            d.max_effort,
        ],
        None => [0.0; DRIVE_LANES],
    }
}

/// The two input slices `articulation_new` takes.
fn pack(links: &[ArticulationLink]) -> (Vec<u64>, Vec<f64>) {
    let mut lu = Vec::with_capacity(LU_WORDS * links.len());
    let mut lf = Vec::with_capacity(LF_LANES * links.len());
    for l in links {
        let (revolute, axis) = match l.joint {
            ArticulationJoint::Revolute { axis } => (1, axis),
            ArticulationJoint::Prismatic { axis } => (0, axis),
        };
        // A parent past the largest index stays past it.
        lu.extend([
            l.parent.map_or(0, |p| (p as u64).saturating_add(1)),
            revolute,
        ]);
        lf.extend(axis);
        lf.extend(l.joint_offset);
        lf.push(l.mass);
        lf.extend(l.com);
        lf.extend(l.inertia.iter().flatten());
        lf.extend([l.q, l.qd, l.damping, l.friction]);
        lf.extend(drive_lanes(l.drive));
    }
    (lu, lf)
}

fn rust_error(e: ArticulationFailure) -> ArticulationError {
    match e {
        ArticulationFailure::InvalidConfig(c) => {
            ArticulationError::InvalidConfig(CONFIG_REASONS[usize::from(c) - 1])
        }
        ArticulationFailure::InvalidLink { link, reason } => ArticulationError::InvalidLink {
            link,
            reason: LINK_REASONS[usize::from(reason) - 1],
        },
        ArticulationFailure::TooManyLinks { links } => ArticulationError::TooManyLinks { links },
        ArticulationFailure::UnknownLink { link } => ArticulationError::UnknownLink { link },
        ArticulationFailure::Singular { link } => ArticulationError::Singular { link },
        ArticulationFailure::NonFinite { link } => ArticulationError::NonFinite { link },
        ArticulationFailure::TickOverflow => ArticulationError::TickOverflow,
    }
}

fn vesper_new(
    config: &ArticulationConfig,
    links: &[ArticulationLink],
) -> Result<Va, ArticulationFailure> {
    let (lu, lf) = pack(links);
    port::articulation_new(
        config.dt,
        config.substeps,
        config.gravity[0],
        config.gravity[1],
        config.gravity[2],
        &lu,
        &lf,
    )
}

fn construct(config: ArticulationConfig, links: &[ArticulationLink]) -> Option<(Articulation, Va)> {
    let rust = Articulation::new(config, links);
    let vesper = vesper_new(&config, links);
    match (rust, vesper) {
        (Ok(r), Ok(v)) => Some((r, v)),
        (Err(r), Err(v)) => {
            assert_eq!(r, rust_error(v));
            None
        }
        (r, v) => panic!(
            "construction differs: {:?} vs {:?}",
            r.map(|_| ()),
            v.map(|_| ())
        ),
    }
}

fn bits(x: &[f64]) -> Vec<u64> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn assert_same(rust: &Articulation, vesper: &Va, why: &str) {
    let n = rust.len();
    assert_eq!(port::articulation_tick(vesper), rust.tick(), "{why}: tick");
    assert_eq!(port::articulation_len(vesper), n as u64, "{why}: len");
    for i in 0..n {
        let at = i as u64;
        assert_eq!(
            port::articulation_q(vesper, at).to_bits(),
            rust.q()[i].to_bits(),
            "{why}: q {i}"
        );
        assert_eq!(
            port::articulation_qd(vesper, at).to_bits(),
            rust.qd()[i].to_bits(),
            "{why}: qd {i}"
        );
        assert_eq!(
            port::articulation_qdd(vesper, at).to_bits(),
            rust.qdd()[i].to_bits(),
            "{why}: qdd {i}"
        );
        assert_eq!(
            port::articulation_friction(vesper, at).to_bits(),
            rust.friction_torques()[i].to_bits(),
            "{why}: friction {i}"
        );
    }
    let mut hash = [0u8; DIGEST_BYTES];
    assert!(port::articulation_hash_into(vesper, &mut hash));
    assert_eq!(hash, rust.hash(), "{why}: hash");
    let mut poses = vec![0.0; POSE_LANES * n];
    assert!(port::articulation_link_poses(vesper, &mut poses));
    let want: Vec<f64> = rust
        .link_poses()
        .iter()
        .flat_map(|(origin, rotation)| origin.iter().chain(rotation.iter().flatten()).copied())
        .collect();
    assert_eq!(bits(&poses), bits(&want), "{why}: poses");
    for i in 0..n {
        let mut com = [0.0; VECTOR_LANES];
        assert!(port::articulation_com_world(vesper, i as u64, &mut com));
        assert_eq!(
            bits(&com),
            bits(&rust.com_world(i).unwrap()),
            "{why}: com {i}"
        );
    }
    let mut com = [0.0; VECTOR_LANES];
    assert!(!port::articulation_com_world(vesper, n as u64, &mut com));
    assert!(rust.com_world(n).is_none());
    let mut energy = [0.0; ENERGY_LANES];
    assert!(port::articulation_energy(vesper, &mut energy));
    let (kinetic, potential) = rust.energy();
    assert_eq!(bits(&energy), bits(&[kinetic, potential]), "{why}: energy");
}

/// Steps both and compares after every tick; returns the ticks that ran.
fn run(rust: &mut Articulation, vesper: &mut Va, ticks: u64) -> u64 {
    for t in 0..ticks {
        let a = rust.step().map(|_| ());
        let b = port::articulation_step_world(vesper);
        match (a, b) {
            (Ok(()), Ok(())) => {}
            (Err(a), Err(b)) => {
                assert_eq!(a, rust_error(b));
                assert_same(rust, vesper, "after a failed step");
                return t;
            }
            (a, b) => panic!("step differs: {a:?} vs {b:?}"),
        }
        assert_same(rust, vesper, &format!("tick {t}"));
    }
    ticks
}

/// Forward dynamics of both agree: the Rust pass and the Vesper kernel.
fn assert_forward_same(rust: &mut Articulation, vesper: &mut Va, why: &str) {
    let a = rust.forward_dynamics().map(|_| ());
    let b = port::articulation_forward_dynamics(vesper);
    match (a, b) {
        (Ok(()), Ok(())) => {}
        (Err(a), Err(b)) => assert_eq!(a, rust_error(b)),
        (a, b) => panic!("forward dynamics differs: {a:?} vs {b:?}"),
    }
    for i in 0..rust.len() {
        assert_eq!(
            port::articulation_qdd(vesper, i as u64).to_bits(),
            rust.qdd()[i].to_bits(),
            "{why}: qdd {i}"
        );
    }
}

#[test]
fn random_articulations_agree() {
    let mut stepped = 0;
    for seed in 1..=SEEDS {
        let mut rng = Rng(seed);
        let links = random_links(&mut rng);
        let (mut rust, mut vesper) = construct(config(DT, SUBSTEPS, GRAVITY), &links)
            .unwrap_or_else(|| panic!("seed {seed}: construction failed"));
        assert_same(&rust, &vesper, &format!("seed {seed}: new"));
        assert_forward_same(&mut rust, &mut vesper, &format!("seed {seed}: forward"));
        for i in 0..links.len() {
            if rng.below(DRIVE_ONE_IN) == 0 {
                let tau = value(&mut rng, SMALL_LIMIT);
                rust.set_joint_torque(i, tau).unwrap();
                port::articulation_set_joint_torque(&mut vesper, i as u64, tau).unwrap();
            }
        }
        stepped += run(&mut rust, &mut vesper, TICKS);
        assert_forward_same(
            &mut rust,
            &mut vesper,
            &format!("seed {seed}: forward after"),
        );
        assert_same(&rust, &vesper, &format!("seed {seed}: end"));
    }
    assert!(stepped > 0);
}

#[test]
fn friction_drives_and_clamps_agree() {
    // One hinge with each of the features the substeps branch on.
    let rev = ArticulationJoint::Revolute {
        axis: [0.0, 0.0, 1.0],
    };
    let (com, inertia) = crate::articulation::rod_link_inertia(1.0, 1.0, [0.0, -1.0, 0.0]);
    let base = ArticulationLink::new(None, rev, [0.0; 3], 1.0, com, inertia);
    let cases = [
        ArticulationLink {
            friction: 0.2,
            qd: 1.0,
            ..base
        },
        ArticulationLink {
            drive: Some(ArticulationDrive {
                target_position: 1.0,
                target_velocity: 0.0,
                stiffness: 50.0,
                damping: 5.0,
                max_effort: f64::INFINITY,
            }),
            ..base
        },
        ArticulationLink {
            drive: Some(ArticulationDrive {
                target_position: 1.0,
                target_velocity: 0.0,
                stiffness: 50.0,
                damping: 5.0,
                max_effort: 0.5,
            }),
            friction: 0.1,
            damping: 0.1,
            ..base
        },
        ArticulationLink {
            drive: Some(ArticulationDrive {
                target_position: 0.0,
                target_velocity: 3.0,
                stiffness: 0.0,
                damping: 1.0e6,
                max_effort: 4.0,
            }),
            ..base
        },
    ];
    for (i, link) in cases.iter().enumerate() {
        let (mut rust, mut vesper) = construct(config(DT, SUBSTEPS, GRAVITY), &[*link]).unwrap();
        assert_eq!(run(&mut rust, &mut vesper, TICKS), TICKS, "case {i}");
    }
}

#[test]
fn construction_errors_agree() {
    let rev = ArticulationJoint::Revolute {
        axis: [0.0, 0.0, 1.0],
    };
    let good = ArticulationLink::new(None, rev, [0.0; 3], 1.0, [0.0, -1.0, 0.0], [[0.0; 3]; 3]);
    let drive = ArticulationDrive {
        target_position: 0.0,
        target_velocity: 0.0,
        stiffness: 1.0,
        damping: 1.0,
        max_effort: 1.0,
    };
    let mut asymmetric = good;
    asymmetric.inertia = [[1.0, 0.5, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut asymmetric_low = good;
    asymmetric_low.inertia = [[1.0, 0.0, 0.0], [0.5, 1.0, 0.0], [0.0, 0.0, 1.0]];
    let mut negative = good;
    negative.inertia[1][1] = -1.0;
    let mut cases = vec![
        ArticulationLink {
            parent: Some(0),
            ..good
        },
        ArticulationLink {
            parent: Some(usize::MAX),
            ..good
        },
        ArticulationLink {
            joint: ArticulationJoint::Revolute { axis: [0.0; 3] },
            ..good
        },
        ArticulationLink {
            joint: ArticulationJoint::Prismatic {
                axis: [f64::NAN, 0.0, 1.0],
            },
            ..good
        },
        ArticulationLink {
            joint: ArticulationJoint::Revolute {
                axis: [1.0e-13, 0.0, 0.0],
            },
            ..good
        },
        ArticulationLink { mass: 0.0, ..good },
        ArticulationLink {
            mass: f64::INFINITY,
            ..good
        },
        ArticulationLink {
            com: [f64::NAN, 0.0, 0.0],
            ..good
        },
        ArticulationLink {
            joint_offset: [0.0, f64::INFINITY, 0.0],
            ..good
        },
        ArticulationLink {
            inertia: [[f64::NAN; 3]; 3],
            ..good
        },
        asymmetric,
        asymmetric_low,
        negative,
        ArticulationLink {
            q: f64::NAN,
            ..good
        },
        ArticulationLink {
            qd: f64::INFINITY,
            ..good
        },
        ArticulationLink {
            damping: -1.0,
            ..good
        },
        ArticulationLink {
            friction: f64::NAN,
            ..good
        },
    ];
    for bad in [
        ArticulationDrive {
            max_effort: 0.0,
            ..drive
        },
        ArticulationDrive {
            max_effort: f64::NAN,
            ..drive
        },
        ArticulationDrive {
            stiffness: -1.0,
            ..drive
        },
        ArticulationDrive {
            damping: f64::INFINITY,
            ..drive
        },
        ArticulationDrive {
            target_velocity: f64::NAN,
            ..drive
        },
    ] {
        cases.push(ArticulationLink {
            drive: Some(bad),
            ..good
        });
    }
    for (i, link) in cases.iter().enumerate() {
        assert!(
            construct(config(DT, SUBSTEPS, GRAVITY), &[*link]).is_none(),
            "case {i} constructed"
        );
    }
    // A bad second link names its own index.
    let bad_second = ArticulationLink {
        parent: Some(0),
        mass: -1.0,
        ..good
    };
    assert!(construct(config(DT, SUBSTEPS, GRAVITY), &[good, bad_second]).is_none());
    // The valid drive and a valid chain build.
    let with_drive = ArticulationLink {
        drive: Some(drive),
        ..good
    };
    assert!(construct(config(DT, SUBSTEPS, GRAVITY), &[good, with_drive]).is_some());
    for bad in [
        config(0.0, SUBSTEPS, GRAVITY),
        config(f64::NAN, SUBSTEPS, GRAVITY),
        config(-DT, SUBSTEPS, GRAVITY),
        config(DT, 0, GRAVITY),
        config(DT, OVER_SUBSTEPS, GRAVITY),
        config(DT, SUBSTEPS, [0.0, f64::NAN, 0.0]),
        config(DT, SUBSTEPS, [f64::INFINITY, 0.0, 0.0]),
    ] {
        assert!(construct(bad, &[good]).is_none());
    }
    let many = vec![good; TOO_MANY_LINKS];
    assert!(construct(config(DT, SUBSTEPS, GRAVITY), &many).is_none());
    // The limit itself builds.
    let limit: Vec<ArticulationLink> = (0..MAX_ARTICULATION_LINKS)
        .map(|i| ArticulationLink {
            parent: i.checked_sub(1),
            ..good
        })
        .collect();
    assert!(construct(config(DT, SUBSTEPS, GRAVITY), &limit).is_some());
}

#[test]
fn setters_agree() {
    let mut rng = Rng(SEEDS);
    let links = random_links(&mut rng);
    let n = links.len();
    let (mut rust, mut vesper) = construct(config(DT, SUBSTEPS, GRAVITY), &links).unwrap();
    let drive = ArticulationDrive {
        target_position: 0.5,
        target_velocity: -0.25,
        stiffness: 5.0,
        damping: 1.0,
        max_effort: 2.0,
    };
    for link in [0, n - 1, n, BEYOND_LINK + n] {
        let at = link as u64;
        let pairs = [
            (
                rust.set_state(link, 0.5, -0.5),
                port::articulation_set_state(&mut vesper, at, 0.5, -0.5),
            ),
            (
                rust.set_state(link, f64::NAN, 0.0),
                port::articulation_set_state(&mut vesper, at, f64::NAN, 0.0),
            ),
            (
                rust.set_state(link, 0.0, f64::INFINITY),
                port::articulation_set_state(&mut vesper, at, 0.0, f64::INFINITY),
            ),
            (
                rust.set_joint_torque(link, 1.5),
                port::articulation_set_joint_torque(&mut vesper, at, 1.5),
            ),
            (
                rust.set_joint_torque(link, f64::NAN),
                port::articulation_set_joint_torque(&mut vesper, at, f64::NAN),
            ),
            (
                rust.set_drive(link, Some(drive)),
                port::articulation_set_drive(
                    &mut vesper,
                    at,
                    1,
                    drive.target_position,
                    drive.target_velocity,
                    drive.stiffness,
                    drive.damping,
                    drive.max_effort,
                ),
            ),
            (
                rust.set_drive(
                    link,
                    Some(ArticulationDrive {
                        max_effort: 0.0,
                        ..drive
                    }),
                ),
                port::articulation_set_drive(&mut vesper, at, 1, 0.0, 0.0, 1.0, 1.0, 0.0),
            ),
            (
                rust.set_drive(link, None),
                port::articulation_set_drive(&mut vesper, at, 0, 9.0, 9.0, 9.0, 9.0, 9.0),
            ),
            (
                rust.set_drive(link, Some(drive)),
                port::articulation_set_drive(
                    &mut vesper,
                    at,
                    1,
                    drive.target_position,
                    drive.target_velocity,
                    drive.stiffness,
                    drive.damping,
                    drive.max_effort,
                ),
            ),
        ];
        for (i, (a, b)) in pairs.into_iter().enumerate() {
            match (a, b) {
                (Ok(()), Ok(())) => {}
                (Err(a), Err(b)) => assert_eq!(a, rust_error(b), "link {link}, call {i}"),
                (a, b) => panic!("setter {i} on link {link} differs: {a:?} vs {b:?}"),
            }
        }
        assert_same(&rust, &vesper, &format!("after setters on {link}"));
    }
    // The drives and torques set above take effect in the steps.
    run(&mut rust, &mut vesper, TICKS);
}

#[test]
fn failed_steps_agree_and_restore() {
    let rev = ArticulationJoint::Revolute {
        axis: [0.0, 0.0, 1.0],
    };
    // A point mass on its own hinge axis has no inertia about the joint.
    let on_axis = ArticulationLink::new(None, rev, [0.0; 3], 1.0, [0.0; 3], [[0.0; 3]; 3]);
    let (mut rust, mut vesper) = construct(config(DT, SUBSTEPS, GRAVITY), &[on_axis]).unwrap();
    assert_eq!(run(&mut rust, &mut vesper, 1), 0);
    assert_forward_same(&mut rust, &mut vesper, "singular forward");
    // A second link hangs off a healthy first one: the singular one is 1.
    let hung = ArticulationLink::new(Some(0), rev, [0.0; 3], 1.0, [0.0; 3], [[0.0; 3]; 3]);
    let (com, inertia) = crate::articulation::rod_link_inertia(1.0, 1.0, [0.0, -1.0, 0.0]);
    let healthy = ArticulationLink::new(None, rev, [0.0; 3], 1.0, com, inertia);
    let (mut rust, mut vesper) =
        construct(config(DT, SUBSTEPS, GRAVITY), &[healthy, hung]).unwrap();
    assert_eq!(run(&mut rust, &mut vesper, 1), 0);
    // A rate that overflows binary64 in the first substep.
    let fast = ArticulationLink {
        qd: HUGE_RATE,
        ..healthy
    };
    let (mut rust, mut vesper) =
        construct(config(DT, SUBSTEPS, GRAVITY), &[healthy, fast]).unwrap();
    assert_eq!(run(&mut rust, &mut vesper, TICKS), 0);
    // The same rate on the root: the failing link is 0.
    let (mut rust, mut vesper) =
        construct(config(DT, SUBSTEPS, GRAVITY), &[fast, healthy]).unwrap();
    assert_eq!(run(&mut rust, &mut vesper, TICKS), 0);
    let (mut rust, mut vesper) =
        construct(config(DT, SUBSTEPS, GRAVITY), &[healthy, fast]).unwrap();
    assert_eq!(run(&mut rust, &mut vesper, TICKS), 0);
    // Both stay usable after a failed tick: repair the state and step on.
    for i in 0..2 {
        rust.set_state(i, 0.0, 0.0).unwrap();
        port::articulation_set_state(&mut vesper, i as u64, 0.0, 0.0).unwrap();
    }
    assert_eq!(run(&mut rust, &mut vesper, TICKS), TICKS);
}
