//! Contact gradients for rigid boxes, capsules (any orientation), spheres
//! and convex hulls (§36.1 item 5).
//!
//! The model is a binary64 rigid XPBD simulation with the structure of
//! [`crate::rigid::RigidWorld`]: substeps integrate position and
//! orientation (`q ← normalize(q + ½ h [ω, 0] q)`), contacts are projected
//! once per substep in list order with the generalized inverse mass
//! `w = Σ 1/m + (r × n)ᵀ I⁻¹ (r × n)` and compliance `α̃ = α/h²`, and
//! velocities come from the positions (`v = Δx/h`, `ω = 2 vec(q q̄₀)/h`).
//!
//! Friction and restitution follow `RigidWorld` per contact point (the
//! world acts on whole patches at their centroid): positional static
//! friction right after each normal projection (the contact point's
//! relative tangential motion this substep is undone while that takes less
//! than `μ_s` times the normal `Δλ`), then, after the velocities are
//! derived, a velocity pass per contact that sets the normal velocity to
//! the restitution of the pre-substep approach speed (zero below
//! `2·|g|₁·h`) and applies dynamic friction bounded by `μ_d Δλ / h`. With all
//! three coefficients zero (the default) these passes are skipped and the
//! model is the frictionless one bit for bit.
//!
//! Contacts are found once per tick from the values at the start of the
//! tick, as *features* whose geometry is then a smooth function of the
//! state during the tick:
//!
//! * against the ground plane, every core point (box corner, hull vertex,
//!   capsule endpoint, sphere centre) within the margin;
//! * between a polytope (box or hull) and anything, the face of either body
//!   with the largest separation (face-only SAT) is the reference face, and
//!   each core point of the other body that is within the margin of that
//!   face's plane and projects inside the reference body is a contact with
//!   `C = r − (n·(p − x_ref) − d)`, `n` the face normal turning with the
//!   reference body;
//! * between two capsules (or spheres), the closest points of the core
//!   segments, recomputed every substep: `C = r_a + r_b − |p_a − p_b|`.
//!
//! A contact projects only while `C > 0`. Activation, the clamps of the
//! segment parameters and the feature choice are branches on values, so
//! the derivative is that of the branch the forward pass took: exact away
//! from the switching surfaces and undefined on them (stick and slip, and
//! bounce and no bounce, are such branches too).
//!
//! * between two polytopes, SAT also tests every edge-pair axis `e_a × e_b`;
//!   when an edge axis separates by more than the best face (by a tenth of
//!   the margin, so that resting faces keep their face contact), the
//!   contact is the closest points of the two edges with the edge axis as
//!   normal, recomputed every substep: `C = −n · (p_a − p_b)`.
//!
//! Derivatives are forward mode: the Vesper kernels carry a dual number of
//! [`TANGENTS`] tangents per scalar, and [`gradients`] seeds the initial
//! state and the contact compliance in chunks. The value part of every dual
//! operation is the `f64` operation, so [`simulate`] (all tangents zero) and
//! [`gradients`] take the same branches and the gradient belongs to exactly
//! the trajectory [`simulate`] returns. The tests check it against central
//! finite differences and against recorded answers.

/// Tangents carried by one forward pass.
pub const TANGENTS: usize = 16;

/// Largest hull accepted.
pub const MAX_DIFF_HULL_VERTICES: usize = 32;

/// A collider shape in its body's frame.
#[derive(Debug, Clone, PartialEq)]
pub enum DiffShape {
    Sphere {
        radius: f64,
    },
    Box {
        half_extents: [f64; 3],
    },
    /// The segment `a`–`b` swept by `radius`, in any body-frame direction.
    Capsule {
        a: [f64; 3],
        b: [f64; 3],
        radius: f64,
    },
    /// Convex hull of 4 to [`MAX_DIFF_HULL_VERTICES`] vertices with volume.
    Hull {
        vertices: Vec<[f64; 3]>,
    },
}

/// One body: pose, velocities, mass properties and a shape index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffRigidBody {
    pub pos: [f64; 3],
    /// Unit quaternion `[x, y, z, w]`.
    pub orientation: [f64; 4],
    pub vel: [f64; 3],
    pub ang_vel: [f64; 3],
    /// `0.0` marks a static body.
    pub inv_mass: f64,
    /// Inverse principal moments about the body axes.
    pub inv_inertia: [f64; 3],
    pub shape: usize,
}

/// A differentiable rigid scene.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffRigidScene {
    pub bodies: Vec<DiffRigidBody>,
    pub shapes: Vec<DiffShape>,
    pub gravity: [f64; 3],
    pub dt: f64,
    pub substeps: u32,
    pub ticks: u32,
    /// Ground plane `y = h`.
    pub ground: Option<f64>,
    /// Contact compliance `α` (m/N), shared by every contact.
    pub compliance: f64,
    /// Speculative contact distance.
    pub margin: f64,
    /// Coulomb static coefficient (positional), shared by every contact.
    pub static_friction: f64,
    /// Coulomb dynamic coefficient (velocity pass).
    pub dynamic_friction: f64,
    /// Normal restitution in `[0, 1]`.
    pub restitution: f64,
}

/// Per-body state (also the layout of seeds and gradients).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct DiffRigidState {
    pub pos: [f64; 3],
    pub orientation: [f64; 4],
    pub vel: [f64; 3],
    pub ang_vel: [f64; 3],
}

/// Gradients of `Σ seed · final state` with respect to every body's initial
/// state and the contact compliance.
#[derive(Debug, Clone, PartialEq)]
pub struct RigidGradients {
    pub loss: f64,
    pub initial: Vec<DiffRigidState>,
    pub compliance: f64,
    /// Contact activations (contact-substeps that projected), by feature:
    /// `[ground, polytope (face, or a rounded body's edge or corner),
    /// segment pair, polytope edge pair]`.
    pub activations: [usize; 4],
}

/// Typed failures.
#[derive(Debug, Clone, PartialEq)]
pub enum RigidDiffError {
    InvalidScene(&'static str),
    InvalidShape {
        shape: usize,
        reason: &'static str,
    },
    InvalidBody {
        body: usize,
        reason: &'static str,
    },
    SeedLength,
    /// More than this many contacts in one tick.
    TooManyContacts(usize),
    NonFinite,
}

impl std::fmt::Display for RigidDiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidScene(w) => write!(f, "invalid scene: {w}"),
            Self::InvalidShape { shape, reason } => write!(f, "shape {shape}: {reason}"),
            Self::InvalidBody { body, reason } => write!(f, "body {body}: {reason}"),
            Self::SeedLength => write!(f, "one seed per body is required"),
            Self::TooManyContacts(n) => write!(f, "more than {n} contacts in one tick"),
            Self::NonFinite => write!(f, "the simulation left the finite range"),
        }
    }
}

impl std::error::Error for RigidDiffError {}

/// Most contacts in one tick.
pub const MAX_DIFF_CONTACTS: usize = 4096;

// ----- the Vesper kernels ------------------------------------------------------------

/// Status words of the port's refusals (module `rigid_diff` of the package).
const ST_CODE: usize = 0;
const ST_A: usize = 1;
const ST_B: usize = 2;
const ST_ACT: usize = 3;
const ST_WORDS: usize = 7;
const ST_INVALID_SCENE: u64 = 1;
const ST_INVALID_SHAPE: u64 = 2;
const ST_INVALID_BODY: u64 = 3;
const ST_SEED_LENGTH: u64 = 4;
const ST_TOO_MANY_CONTACTS: u64 = 5;
const ST_NON_FINITE: u64 = 6;

const SCENE_REASONS: [&str; 4] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity, ground, compliance and margin must be finite (>= 0)",
    "friction must be finite and >= 0, restitution in [0, 1]",
];
const SHAPE_REASONS: [&str; 6] = [
    "radius must be positive",
    "capsule needs finite endpoints and a positive radius",
    "half extents must be positive",
    "hull needs 4 to 32 vertices",
    "hull vertices must be finite",
    "hull is flat",
];
const BODY_REASONS: [&str; 3] = [
    "unknown shape",
    "fields must be finite, masses >= 0",
    "orientation must be a unit quaternion",
];

const KIND_SPHERE: u64 = 0;
const KIND_CAPSULE: u64 = 1;
const KIND_BOX: u64 = 2;
const KIND_HULL: u64 = 3;
const SCENE_HEADER_WORDS: usize = 10;
const SCENE_SHAPE_HEADER: usize = 6;
/// Index of the body-floats offset in the word header (`SU_BODY_FLOATS`).
const SCENE_BODY_FLOATS: usize = 5;

/// The scene as the port's flat columns: numbers (`sf`) and words (`su`).
fn port_columns(scene: &DiffRigidScene) -> (Vec<f64>, Vec<u64>) {
    let mut sf = vec![
        scene.dt,
        scene.gravity[0],
        scene.gravity[1],
        scene.gravity[2],
        scene.ground.unwrap_or(0.0),
        scene.compliance,
        scene.margin,
        scene.static_friction,
        scene.dynamic_friction,
        scene.restitution,
    ];
    debug_assert_eq!(sf.len(), SCENE_HEADER_WORDS);
    let mut su = vec![
        u64::from(scene.substeps),
        u64::from(scene.ticks),
        u64::from(scene.ground.is_some()),
        scene.shapes.len() as u64,
        scene.bodies.len() as u64,
        0,
    ];
    debug_assert_eq!(su.len(), SCENE_SHAPE_HEADER);
    let mut records = Vec::new();
    for shape in &scene.shapes {
        let at = sf.len() as u64;
        match shape {
            DiffShape::Sphere { radius } => {
                sf.push(*radius);
                records.extend([KIND_SPHERE, at, 0]);
            }
            DiffShape::Capsule { a, b, radius } => {
                sf.extend(a);
                sf.extend(b);
                sf.push(*radius);
                records.extend([KIND_CAPSULE, at, 0]);
            }
            DiffShape::Box { half_extents } => {
                sf.extend(half_extents);
                records.extend([KIND_BOX, at, 0]);
            }
            DiffShape::Hull { vertices } => {
                sf.extend(vertices.as_flattened());
                records.extend([KIND_HULL, at, vertices.len() as u64]);
            }
        }
    }
    su[SCENE_BODY_FLOATS] = sf.len() as u64;
    su.extend(records);
    for b in &scene.bodies {
        sf.extend(b.pos);
        sf.extend(b.orientation);
        sf.extend(b.vel);
        sf.extend(b.ang_vel);
        sf.push(b.inv_mass);
        sf.extend(b.inv_inertia);
        su.push(b.shape as u64);
    }
    (sf, su)
}

fn port_error(st: &[u64; ST_WORDS]) -> RigidDiffError {
    let (a, b) = (st[ST_A] as usize, st[ST_B] as usize);
    match st[ST_CODE] {
        ST_INVALID_SCENE => RigidDiffError::InvalidScene(SCENE_REASONS[a]),
        ST_INVALID_SHAPE => RigidDiffError::InvalidShape {
            shape: a,
            reason: SHAPE_REASONS[b],
        },
        ST_INVALID_BODY => RigidDiffError::InvalidBody {
            body: a,
            reason: BODY_REASONS[b],
        },
        ST_SEED_LENGTH => RigidDiffError::SeedLength,
        ST_TOO_MANY_CONTACTS => RigidDiffError::TooManyContacts(MAX_DIFF_CONTACTS),
        ST_NON_FINITE => RigidDiffError::NonFinite,
        code => unreachable!("rigid_diff status {code}"),
    }
}

fn state_from(words: &[f64]) -> DiffRigidState {
    DiffRigidState {
        pos: [words[0], words[1], words[2]],
        orientation: [words[3], words[4], words[5], words[6]],
        vel: [words[7], words[8], words[9]],
        ang_vel: [words[10], words[11], words[12]],
    }
}

/// The bodies' states after `scene.ticks` ticks.
pub fn simulate(scene: &DiffRigidScene) -> Result<Vec<DiffRigidState>, RigidDiffError> {
    let (sf, su) = port_columns(scene);
    let mut out = vec![0.0; PER_BODY * scene.bodies.len()];
    let mut st = [0u64; ST_WORDS];
    let code = crate::port::rigid_diff_simulate(&sf, &su, &mut out, &mut st);
    if code != 0 {
        return Err(port_error(&st));
    }
    Ok(out.chunks(PER_BODY).map(state_from).collect())
}

/// The gradients of the seeded loss with respect to the initial state and the
/// contact compliance.
pub fn gradients(
    scene: &DiffRigidScene,
    seeds: &[DiffRigidState],
) -> Result<RigidGradients, RigidDiffError> {
    let (sf, su) = port_columns(scene);
    let n = scene.bodies.len();
    let flat: Vec<f64> = seeds
        .iter()
        .flat_map(|s| [s.pos.as_slice(), &s.orientation, &s.vel, &s.ang_vel].concat())
        .collect();
    let mut out = vec![0.0; PER_BODY * n + 2];
    let mut st = [0u64; ST_WORDS];
    let code = crate::port::rigid_diff_gradients(&sf, &su, &flat, &mut out, &mut st);
    if code != 0 {
        return Err(port_error(&st));
    }
    let activations = [0, 1, 2, 3].map(|k| st[ST_ACT + k] as usize);
    Ok(RigidGradients {
        loss: out[PER_BODY * n + 1],
        initial: out[..PER_BODY * n]
            .chunks(PER_BODY)
            .map(state_from)
            .collect(),
        compliance: out[PER_BODY * n],
        activations,
    })
}

/// Words per body in the port's state and gradient columns.
const PER_BODY: usize = 13;
