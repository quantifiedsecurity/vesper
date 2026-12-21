//! Reduced-coordinate articulations (§36): Featherstone's articulated-body
//! algorithm beside the XPBD joint chains of [`crate::rigid`].
//!
//! An [`Articulation`] is a tree of links fixed to the world at its roots.
//! Each link hangs from its parent by one revolute or prismatic joint, so
//! the state is one coordinate `q` and one rate `q̇` per link and the
//! constraints hold exactly: there is no drift to project away, unlike an
//! XPBD chain.
//!
//! The dynamics are implemented in Vesper (`vesper/src/articulated.ves`) and
//! exposed through [`crate::port`].
//!
//! Not here: floating bases, kinematic loops, joint limits, and collision
//! of articulation links (the links are not bodies of a
//! [`crate::RigidWorld`]).

use crate::port::{self, ArticulationFailure};

type V = [f64; 3];
type M3 = [[f64; 3]; 3];

/// Most links in one articulation.
pub const MAX_ARTICULATION_LINKS: usize = 4096;

/// Words of a link in the `lu` input: parent + 1 (0 for a root), revolute.
const LU_WORDS: usize = 2;
/// Lanes of a link in the `lf` input (`articulated.ves`): axis, offset, mass,
/// centre of mass, inertia rows, q, q̇, damping, friction, drive.
const LF_LANES: usize = 29;
/// Lanes of the drive in `lf`: present, target position, target velocity,
/// stiffness, damping, max effort.
const DRIVE_LANES: usize = 6;
/// Lanes of a link pose: origin, then the rotation by rows.
const POSE_LANES: usize = 12;
const POSE_ORIGIN_OFFSET: usize = 0;
const POSE_ROT_OFFSET: usize = VECTOR_LANES;
const VECTOR_LANES: usize = 3;
const ENERGY_LANES: usize = 2;
const DIGEST_BYTES: usize = 32;
const DRIVE_PRESENT: f64 = 1.0;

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

/// A one-degree-of-freedom joint. The axis is in the parent's frame at
/// `q = 0` (equivalently, in the link's frame: the joint axis does not move
/// with its own coordinate).
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum ArticulationJoint {
    /// Rotation by `q` radians about `axis` (right-handed).
    Revolute { axis: V },
    /// Translation by `q` metres along `axis`.
    Prismatic { axis: V },
}

/// A PD joint drive: `τ = stiffness (target_position − q) + damping
/// (target_velocity − q̇)`, clamped to `±max_effort`. A velocity motor has
/// `stiffness = 0`; a position servo usually has both.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArticulationDrive {
    pub target_position: f64,
    pub target_velocity: f64,
    /// N·m/rad (revolute) or N/m (prismatic), `>= 0`.
    pub stiffness: f64,
    /// N·m·s/rad or N·s/m, `>= 0`.
    pub damping: f64,
    /// Largest drive torque or force magnitude, `> 0` (may be infinite).
    pub max_effort: f64,
}

/// One link and the joint to its parent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArticulationLink {
    /// Index of the parent link, which must come earlier; `None` hangs the
    /// link from the world.
    pub parent: Option<usize>,
    pub joint: ArticulationJoint,
    /// Joint origin in the parent's frame (world frame for a root). The
    /// link's frame has its origin at the joint.
    pub joint_offset: V,
    /// Mass in kilograms, `> 0`.
    pub mass: f64,
    /// Centre of mass in the link's frame.
    pub com: V,
    /// Rotational inertia about the centre of mass in the link's frame
    /// (symmetric, positive semidefinite).
    pub inertia: M3,
    /// Initial joint coordinate and rate.
    pub q: f64,
    pub qd: f64,
    /// Passive viscous joint damping (`τ = −damping q̇`), `>= 0`.
    pub damping: f64,
    /// Coulomb joint friction torque or force magnitude, `>= 0`.
    pub friction: f64,
    pub drive: Option<ArticulationDrive>,
}

impl ArticulationLink {
    /// A link with no damping, friction or drive, at rest at `q = 0`.
    pub fn new(
        parent: Option<usize>,
        joint: ArticulationJoint,
        joint_offset: V,
        mass: f64,
        com: V,
        inertia: M3,
    ) -> Self {
        Self {
            parent,
            joint,
            joint_offset,
            mass,
            com,
            inertia,
            q: 0.0,
            qd: 0.0,
            damping: 0.0,
            friction: 0.0,
            drive: None,
        }
    }
}

/// Articulation parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ArticulationConfig {
    pub dt: f64,
    pub substeps: u32,
    pub gravity: V,
}

impl Default for ArticulationConfig {
    fn default() -> Self {
        Self {
            dt: 1.0 / 120.0,
            substeps: 8,
            gravity: [0.0, -9.81, 0.0],
        }
    }
}

/// Typed articulation failures. A failed step leaves the state unchanged.
#[derive(Debug, Clone, PartialEq)]
pub enum ArticulationError {
    InvalidConfig(&'static str),
    InvalidLink {
        link: usize,
        reason: &'static str,
    },
    TooManyLinks {
        links: usize,
    },
    UnknownLink {
        link: usize,
    },
    /// A joint's articulated inertia `dᵢ` is not positive (a massless
    /// subtree on that joint).
    Singular {
        link: usize,
    },
    /// The state left the finite range.
    NonFinite {
        link: usize,
    },
    TickOverflow,
}

impl std::fmt::Display for ArticulationError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(w) => write!(f, "invalid articulation configuration: {w}"),
            Self::InvalidLink { link, reason } => write!(f, "link {link}: {reason}"),
            Self::TooManyLinks { links } => write!(
                f,
                "{links} links exceed the limit of {MAX_ARTICULATION_LINKS}"
            ),
            Self::UnknownLink { link } => write!(f, "no link {link}"),
            Self::Singular { link } => {
                write!(
                    f,
                    "joint {link} has no articulated inertia (massless subtree)"
                )
            }
            Self::NonFinite { link } => write!(f, "link {link} left the finite range"),
            Self::TickOverflow => write!(f, "tick counter overflow"),
        }
    }
}

impl std::error::Error for ArticulationError {}

fn from_failure(e: ArticulationFailure) -> ArticulationError {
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

fn drive_lanes(d: Option<ArticulationDrive>) -> [f64; DRIVE_LANES] {
    match d {
        Some(d) => [
            DRIVE_PRESENT,
            d.target_position,
            d.target_velocity,
            d.stiffness,
            d.damping,
            d.max_effort,
        ],
        None => [0.0; DRIVE_LANES],
    }
}

fn pack_links(links: &[ArticulationLink]) -> (Vec<u64>, Vec<f64>) {
    let mut lu = Vec::with_capacity(LU_WORDS * links.len());
    let mut lf = Vec::with_capacity(LF_LANES * links.len());
    for l in links {
        let (revolute, axis) = match l.joint {
            ArticulationJoint::Revolute { axis } => (1, axis),
            ArticulationJoint::Prismatic { axis } => (0, axis),
        };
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

/// A fixed-base tree of links with one-degree-of-freedom joints, simulated
/// in reduced coordinates by the articulated-body algorithm in Vesper.
pub struct Articulation {
    config: ArticulationConfig,
    inner: port::vesper__kinetic__articulated__Articulation,
    len: usize,
    q: Vec<f64>,
    qd: Vec<f64>,
    qdd: Vec<f64>,
    friction_tau: Vec<f64>,
}

impl std::fmt::Debug for Articulation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Articulation")
            .field("config", &self.config)
            .field("len", &self.len)
            .field("tick", &self.tick())
            .field("q", &self.q)
            .field("qd", &self.qd)
            .field("qdd", &self.qdd)
            .field("friction_tau", &self.friction_tau)
            .finish()
    }
}

impl Articulation {
    fn sync_state(&mut self) {
        for i in 0..self.len {
            let at = i as u64;
            self.q[i] = port::articulation_q(&self.inner, at);
            self.qd[i] = port::articulation_qd(&self.inner, at);
            self.qdd[i] = port::articulation_qdd(&self.inner, at);
            self.friction_tau[i] = port::articulation_friction(&self.inner, at);
        }
    }

    /// Validate the links and build the articulation.
    pub fn new(
        config: ArticulationConfig,
        links: &[ArticulationLink],
    ) -> Result<Self, ArticulationError> {
        let (lu, lf) = pack_links(links);
        let inner = port::articulation_new(
            config.dt,
            config.substeps,
            config.gravity[0],
            config.gravity[1],
            config.gravity[2],
            &lu,
            &lf,
        )
        .map_err(from_failure)?;
        let len = port::articulation_len(&inner) as usize;
        let mut out = Self {
            config,
            inner,
            len,
            q: vec![0.0; len],
            qd: vec![0.0; len],
            qdd: vec![0.0; len],
            friction_tau: vec![0.0; len],
        };
        out.sync_state();
        Ok(out)
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn tick(&self) -> u64 {
        port::articulation_tick(&self.inner)
    }

    pub fn config(&self) -> &ArticulationConfig {
        &self.config
    }

    /// Joint coordinates.
    pub fn q(&self) -> &[f64] {
        &self.q
    }

    /// Joint rates.
    pub fn qd(&self) -> &[f64] {
        &self.qd
    }

    /// Joint accelerations of the last substep (or of the last
    /// [`Articulation::forward_dynamics`] call).
    pub fn qdd(&self) -> &[f64] {
        &self.qdd
    }

    /// Joint friction torques (forces) applied in the last substep.
    pub fn friction_torques(&self) -> &[f64] {
        &self.friction_tau
    }

    /// Set a joint's coordinate and rate.
    pub fn set_state(&mut self, link: usize, q: f64, qd: f64) -> Result<(), ArticulationError> {
        port::articulation_set_state(&mut self.inner, link as u64, q, qd).map_err(from_failure)?;
        self.q[link] = port::articulation_q(&self.inner, link as u64);
        self.qd[link] = port::articulation_qd(&self.inner, link as u64);
        Ok(())
    }

    /// Hold an external joint torque (force) on `link` until changed.
    pub fn set_joint_torque(&mut self, link: usize, tau: f64) -> Result<(), ArticulationError> {
        port::articulation_set_joint_torque(&mut self.inner, link as u64, tau).map_err(from_failure)
    }

    /// Replace (or remove) a joint's drive.
    pub fn set_drive(
        &mut self,
        link: usize,
        drive: Option<ArticulationDrive>,
    ) -> Result<(), ArticulationError> {
        let (present, tp, tv, kp, kd, max_effort) = match drive {
            Some(d) => (
                1u32,
                d.target_position,
                d.target_velocity,
                d.stiffness,
                d.damping,
                d.max_effort,
            ),
            None => (0u32, 0.0, 0.0, 0.0, 0.0, 0.0),
        };
        port::articulation_set_drive(
            &mut self.inner,
            link as u64,
            present,
            tp,
            tv,
            kp,
            kd,
            max_effort,
        )
        .map_err(from_failure)
    }

    /// Joint accelerations at the current state (no drives' implicit terms:
    /// `h = 0`, no friction), without integrating. For checking the
    /// dynamics against closed forms.
    pub fn forward_dynamics(&mut self) -> Result<&[f64], ArticulationError> {
        port::articulation_forward_dynamics(&mut self.inner).map_err(from_failure)?;
        for i in 0..self.len {
            self.qdd[i] = port::articulation_qdd(&self.inner, i as u64);
        }
        Ok(&self.qdd)
    }

    /// Advance one tick (`substeps` substeps). Returns the SHA-256 of the
    /// state ([`Articulation::hash`]). On error the state is unchanged.
    pub fn step(&mut self) -> Result<[u8; DIGEST_BYTES], ArticulationError> {
        let res = port::articulation_step_world(&mut self.inner).map_err(from_failure);
        self.sync_state();
        res?;
        Ok(self.hash())
    }

    /// World pose of every link: `(origin, rotation)` with `world = R ·
    /// link + origin`.
    pub fn link_poses(&self) -> Vec<(V, M3)> {
        let mut buf = vec![0.0; self.len * POSE_LANES];
        let ok = port::articulation_link_poses(&self.inner, &mut buf);
        debug_assert!(ok);
        buf.as_chunks::<POSE_LANES>()
            .0
            .iter()
            .map(|c| {
                let origin: V = std::array::from_fn(|j| c[POSE_ORIGIN_OFFSET + j]);
                let rot: M3 = std::array::from_fn(|row| {
                    let base = POSE_ROT_OFFSET + row * VECTOR_LANES;
                    std::array::from_fn(|col| c[base + col])
                });
                (origin, rot)
            })
            .collect()
    }

    /// World position of a link's centre of mass.
    pub fn com_world(&self, link: usize) -> Option<V> {
        let mut buf = [0.0; VECTOR_LANES];
        port::articulation_com_world(&self.inner, link as u64, &mut buf).then_some(buf)
    }

    /// Kinetic and potential energy (`½ Σ vᵢᵀ Iᵢ vᵢ`, `−Σ mᵢ g · cᵢ`).
    pub fn energy(&self) -> (f64, f64) {
        let mut buf = [0.0; ENERGY_LANES];
        let ok = port::articulation_energy(&self.inner, &mut buf);
        debug_assert!(ok);
        (buf[0], buf[1])
    }

    /// SHA-256 of the tick, the link count and every `q`, `q̇` bit pattern
    /// (little-endian), in link order.
    pub fn hash(&self) -> [u8; DIGEST_BYTES] {
        let mut out = [0u8; DIGEST_BYTES];
        let ok = port::articulation_hash_into(&self.inner, &mut out);
        debug_assert!(ok);
        out
    }
}

/// Mass, centre of mass and inertia about the centre of mass of a thin
/// uniform rod of `length` along `dir` (unit) from the link origin.
pub fn rod_link_inertia(mass: f64, length: f64, dir: V) -> (V, M3) {
    let half = 0.5 * length;
    let com = [dir[0] * half, dir[1] * half, dir[2] * half];
    let i = mass * length * length / 12.0;
    // I (1 − d dᵀ) for a rod along d.
    let mut m = [[0.0; 3]; 3];
    for a in 0..3 {
        for b in 0..3 {
            let delta = if a == b { 1.0 } else { 0.0 };
            m[a][b] = i * (delta - dir[a] * dir[b]);
        }
    }
    (com, m)
}
