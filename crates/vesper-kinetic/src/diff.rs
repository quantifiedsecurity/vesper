//! Differentiable XPBD (§36, Tensor gradients): reverse-mode adjoints of a
//! particle XPBD simulation with respect to initial positions, initial
//! velocities and per-constraint compliance, exported as `vesper-tensor`
//! host tensors.
//!
//! The forward model is the [`crate::world::World`] substep in binary64:
//! semi-implicit integration under gravity, one Gauss–Seidel pass over the
//! distance constraints in list order with `Δλ = −C / (w_a + w_b + α/h²)`,
//! then `v = (x − x_prev)/h`. With [`DiffOptions`] the pass can also run in
//! the World's colour order ([`DiffOrder::WorldColors`], the same
//! [`crate::coloring::Colorer`] over joints then contacts) and include the
//! World's sphere–sphere and ground contacts ([`DiffContacts`]): each tick's
//! contact set is found with the World's reach test, and each contact
//! projects only while it penetrates. Contact activation is a step
//! function, so the gradient is that of the branch the forward pass took
//! (the usual piecewise derivative of a hybrid system); it is exact away
//! from the activation boundaries and undefined on them. The adjoint is computed by recording every scalar
//! operation on a tape and sweeping it backwards (exact derivatives of the
//! floating-point program's real-number semantics, not an approximation);
//! the tests check it against central finite differences.

use vesper_tensor::host::{Bindings, Tensor};

/// One particle.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffParticle {
    pub pos: [f64; 3],
    pub vel: [f64; 3],
    /// `0.0` marks a static particle.
    pub inv_mass: f64,
}

/// A distance constraint with XPBD compliance.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DiffConstraint {
    pub a: usize,
    pub b: usize,
    pub rest_length: f64,
    pub compliance: f64,
}

/// A differentiable scene.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffScene {
    pub particles: Vec<DiffParticle>,
    pub constraints: Vec<DiffConstraint>,
    pub gravity: [f64; 3],
    pub dt: f64,
    pub substeps: u32,
    pub ticks: u32,
}

/// Typed failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiffError {
    InvalidScene(&'static str),
    /// A constraint's endpoints coincided during the simulation (its
    /// direction, and so its derivative, is undefined).
    Degenerate {
        tick: u32,
        constraint: usize,
    },
    /// The tape would exceed [`MAX_TAPE`] operations.
    TapeTooLarge,
    /// A seed slice has the wrong length.
    SeedLength,
}

impl std::fmt::Display for DiffError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidScene(what) => write!(f, "invalid scene: {what}"),
            Self::Degenerate { tick, constraint } => {
                write!(f, "constraint {constraint} degenerate at tick {tick}")
            }
            Self::TapeTooLarge => write!(f, "tape exceeds {MAX_TAPE} operations"),
            Self::SeedLength => write!(f, "seed length does not match the particle count"),
        }
    }
}

impl std::error::Error for DiffError {}

/// Largest tape, in recorded operations (each 40 bytes).
pub const MAX_TAPE: usize = 1 << 24;

/// Order of the Gauss–Seidel pass.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DiffOrder {
    /// Joints in list order, then contacts in detection order.
    #[default]
    List,
    /// The World's order: colour by colour, each colour in the colourer's
    /// stable visiting order, over joints followed by the tick's contacts.
    WorldColors,
}

/// The World's sphere and ground contacts, per particle.
#[derive(Debug, Clone, PartialEq)]
pub struct DiffContacts {
    /// Sphere radius of every particle.
    pub radii: Vec<f64>,
    /// Contact compliance of every particle (a pair contact uses the sum,
    /// like the World's `compliance_alpha`).
    pub compliance: Vec<f64>,
    /// Height of the static ground plane, if any.
    pub ground_y: Option<f64>,
    /// Speculative contact distance (the World's `contact_margin`).
    pub margin: f64,
}

/// Options for [`simulate_with`] and [`gradients_with`].
#[derive(Debug, Clone, PartialEq, Default)]
pub struct DiffOptions {
    pub order: DiffOrder,
    pub contacts: Option<DiffContacts>,
}

/// Final `(positions, velocities)`.
pub type FinalState = (Vec<[f64; 3]>, Vec<[f64; 3]>);

/// Run the forward model without recording gradients.
pub fn simulate(scene: &DiffScene) -> Result<FinalState, DiffError> {
    simulate_with(scene, &DiffOptions::default())
}

/// [`simulate`] with a constraint order and optional contacts.
pub fn simulate_with(scene: &DiffScene, opts: &DiffOptions) -> Result<FinalState, DiffError> {
    let n = scene.particles.len();
    let r = run_kernel(scene, opts, None)?;
    Ok((triples(&r.out[..3 * n]), triples(&r.out[3 * n..6 * n])))
}

/// Gradients of `L = Σ seed_pos·x_T + seed_vel·v_T` (a vector–Jacobian
/// product; any differentiable loss supplies its own seeds).
#[derive(Debug, Clone, PartialEq)]
pub struct Gradients {
    pub loss: f64,
    pub d_pos0: Vec<[f64; 3]>,
    pub d_vel0: Vec<[f64; 3]>,
    pub d_compliance: Vec<f64>,
}

impl Gradients {
    /// The gradients as `vesper-tensor` f32 vectors: `d_loss_d_pos0` and
    /// `d_loss_d_vel0` (length `3n`, x/y/z per particle) and
    /// `d_loss_d_compliance` (length `m`). The narrowing to binary32 rounds
    /// to nearest.
    pub fn to_tensors(&self) -> Bindings {
        let flat = |v: &[[f64; 3]]| -> Vec<f32> {
            v.iter().flat_map(|p| p.iter().map(|x| *x as f32)).collect()
        };
        let mut out = Bindings::new();
        out.insert("d_loss_d_pos0".into(), Tensor::vector(flat(&self.d_pos0)));
        out.insert("d_loss_d_vel0".into(), Tensor::vector(flat(&self.d_vel0)));
        out.insert(
            "d_loss_d_compliance".into(),
            Tensor::vector(self.d_compliance.iter().map(|x| *x as f32).collect()),
        );
        out
    }
}

/// Reverse-mode adjoint of the whole simulation.
pub fn gradients(
    scene: &DiffScene,
    seed_pos: &[[f64; 3]],
    seed_vel: &[[f64; 3]],
) -> Result<Gradients, DiffError> {
    Ok(gradients_with(scene, &DiffOptions::default(), seed_pos, seed_vel)?.gradients)
}

/// [`Gradients`] plus the contact parameters' gradients.
#[derive(Debug, Clone, PartialEq)]
pub struct ContactGradients {
    pub gradients: Gradients,
    /// `dL/d radius` per particle (empty without contacts).
    pub d_radius: Vec<f64>,
    /// `dL/d contact compliance` per particle (empty without contacts).
    pub d_contact_compliance: Vec<f64>,
    /// Contact projections recorded (substeps × active contacts).
    pub contact_activations: usize,
}

/// Reverse-mode adjoint with a constraint order and optional contacts.
pub fn gradients_with(
    scene: &DiffScene,
    opts: &DiffOptions,
    seed_pos: &[[f64; 3]],
    seed_vel: &[[f64; 3]],
) -> Result<ContactGradients, DiffError> {
    let n = scene.particles.len();
    let m = scene.constraints.len();
    let r = run_kernel(scene, opts, Some((seed_pos, seed_vel)))?;
    let o = &r.out;
    let base = 6 * n;
    let contacts = opts.contacts.is_some();
    let take = |from: usize, len: usize| o[from..from + len].to_vec();
    Ok(ContactGradients {
        gradients: Gradients {
            loss: o[base],
            d_pos0: triples(&o[base + 1..base + 1 + 3 * n]),
            d_vel0: triples(&o[base + 1 + 3 * n..base + 1 + 6 * n]),
            d_compliance: take(base + 1 + 6 * n, m),
        },
        d_radius: if contacts {
            take(base + 1 + 6 * n + m, n)
        } else {
            Vec::new()
        },
        d_contact_compliance: if contacts {
            take(base + 1 + 6 * n + m + n, n)
        } else {
            Vec::new()
        },
        contact_activations: r.activations,
    })
}

// ----- the Vesper kernel -----------------------------------------------------------

/// Header words of the kernel's scene columns (module `particle_diff`).
const SF_HEADER: usize = 6;
const SU_HEADER: usize = 9;
const FLAG_CONTACTS: u64 = 1;
const FLAG_GROUND: u64 = 2;
const FLAG_WORLD_COLORS: u64 = 4;
const FLAG_GRADIENTS: u64 = 8;
const ST_WORDS: usize = 4;
const ST_CODE: usize = 0;
const ST_A: usize = 1;
const ST_B: usize = 2;
const ST_ACTIVATIONS: usize = 3;
const ST_INVALID_SCENE: u64 = 1;
const ST_DEGENERATE: u64 = 2;
const ST_TAPE_TOO_LARGE: u64 = 3;
const ST_SEED_LENGTH: u64 = 4;

/// The reasons of `ST_INVALID_SCENE`, by the kernel's index.
const WHY: [&str; 11] = [
    "dt must be finite and positive",
    "substeps must be in 1..=64",
    "gravity must be finite",
    "particle fields must be finite",
    "constraint names a bad particle pair",
    "rest length and compliance must be finite and >= 0",
    "contact radii and compliance need one entry per particle",
    "contact radii, compliance and margin must be finite and >= 0",
    "ground height must be finite",
    "seeds must be finite",
    "constraints need more than 64 colours",
];

/// The position and velocity seeds of a gradient call.
type Seeds<'a> = (&'a [[f64; 3]], &'a [[f64; 3]]);

struct KernelRun {
    out: Vec<f64>,
    activations: usize,
}

fn run_kernel(
    scene: &DiffScene,
    opts: &DiffOptions,
    seeds: Option<Seeds<'_>>,
) -> Result<KernelRun, DiffError> {
    let n = scene.particles.len();
    let m = scene.constraints.len();
    let ground = opts.contacts.as_ref().and_then(|c| c.ground_y);
    let mut sf = vec![
        scene.dt,
        scene.gravity[0],
        scene.gravity[1],
        scene.gravity[2],
        opts.contacts.as_ref().map_or(0.0, |c| c.margin),
        ground.unwrap_or(0.0),
    ];
    debug_assert_eq!(sf.len(), SF_HEADER);
    for p in &scene.particles {
        sf.extend(p.pos);
        sf.extend(p.vel);
        sf.push(p.inv_mass);
    }
    for c in &scene.constraints {
        sf.push(c.rest_length);
        sf.push(c.compliance);
    }
    if let Some(c) = &opts.contacts {
        sf.extend(c.radii.iter().chain(&c.compliance));
    }
    let mut flags = 0;
    if opts.contacts.is_some() {
        flags |= FLAG_CONTACTS;
    }
    if ground.is_some() {
        flags |= FLAG_GROUND;
    }
    if opts.order == DiffOrder::WorldColors {
        flags |= FLAG_WORLD_COLORS;
    }
    let mut seed_words = Vec::new();
    let (seed_pos, seed_vel) = seeds.unwrap_or((&[], &[]));
    if seeds.is_some() {
        flags |= FLAG_GRADIENTS;
        seed_words.extend(seed_pos.iter().flatten());
        seed_words.extend(seed_vel.iter().flatten());
    }
    let mut su = vec![
        u64::from(scene.substeps),
        u64::from(scene.ticks),
        n as u64,
        m as u64,
        flags,
        seed_pos.len() as u64,
        seed_vel.len() as u64,
        opts.contacts.as_ref().map_or(0, |c| c.radii.len() as u64),
        opts.contacts
            .as_ref()
            .map_or(0, |c| c.compliance.len() as u64),
    ];
    debug_assert_eq!(su.len(), SU_HEADER);
    for c in &scene.constraints {
        su.push(c.a as u64);
        su.push(c.b as u64);
    }
    let mut out = vec![0.0; 6 * n + 1 + 6 * n + m + 2 * n];
    let mut st = [0u64; ST_WORDS];
    let code = crate::port::diff_particle_run(&sf, &su, &seed_words, &mut out, &mut st);
    if code == 0 {
        return Ok(KernelRun {
            out,
            activations: st[ST_ACTIVATIONS] as usize,
        });
    }
    Err(match st[ST_CODE] {
        ST_INVALID_SCENE => DiffError::InvalidScene(WHY[st[ST_A] as usize]),
        ST_DEGENERATE => DiffError::Degenerate {
            tick: st[ST_A] as u32,
            constraint: st[ST_B] as usize,
        },
        ST_TAPE_TOO_LARGE => DiffError::TapeTooLarge,
        ST_SEED_LENGTH => DiffError::SeedLength,
        other => unreachable!("particle_diff status {other}"),
    })
}

fn triples(words: &[f64]) -> Vec<[f64; 3]> {
    words.chunks(3).map(|w| [w[0], w[1], w[2]]).collect()
}
