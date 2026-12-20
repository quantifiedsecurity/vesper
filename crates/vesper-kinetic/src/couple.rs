//! Two-way soft-rigid coupling (§36): the particles of a
//! [`SoftWorld`](crate::soft::SoftWorld) against the bodies of a
//! [`RigidWorld`](crate::rigid::RigidWorld).
//!
//! [`CoupledWorld::step`] advances the rigid world one tick, then the soft
//! world one tick with an extra contact pass in every soft substep, then
//! applies the reaction impulses to the rigid bodies:
//!
//! * In each soft substep (after the soft ground contact), every dynamic
//!   particle, a sphere of [`CouplingConfig::particle_radius`], is tested in
//!   index order against every body in index order whose bounding sphere it
//!   reaches, by a binary64 GJK/EPA query that gives the signed distance
//!   `d`, the normal `n` from the body to the particle and the arm `r` of
//!   the witness point on the body. A penetration (`d < 0`) is projected
//!   like an XPBD contact with the generalized inverse masses `w_p = 1/m_p`
//!   and `w_b = 1/m_b + (r × n)ᵀ I⁻¹ (r × n)`: `Δλ = −d / (w_p + w_b)`, the
//!   particle moves by `w_p Δλ n` and the body gets the positional impulse
//!   `−Δλ n` at `r` (position and orientation). Positional Coulomb friction
//!   then removes the relative tangential motion of the substep (relative
//!   to the body's material point) with a positional impulse of at most
//!   `μ Δλ`, split the same way.
//! * Against a static body the particle's velocity is the usual `Δx / h` of
//!   its substep. A dynamic body is kinematic for the whole soft step, so
//!   its share `−Δλ` becomes velocity over the tick: the impulse `−Δλ / dt`
//!   at `r` is accumulated per body and applied to its linear and angular
//!   velocity after the soft step, and the particle's start position is
//!   moved so that its velocity changes by `Δx / dt` too. The two impulses
//!   are then equal and opposite. Against a dynamic body a contact
//!   therefore removes an approach velocity over about one tick rather
//!   than one substep (the positions never interpenetrate by more than one
//!   substep's motion).
//!
//! Every impulse therefore acts equally and oppositely on a particle and a
//! body, so linear momentum is conserved (checked in `tests/couple.rs`). The
//! order is fixed and the arithmetic is fixed-order binary32 (solver) and
//! binary64 (queries) as in the two worlds, so the result is bit-identical
//! for any thread count of either world.
//!
//! Not here: the bodies' response within the tick (a body reacts to the
//! soft contacts one tick late, which is the usual staggered two-way
//! coupling), self-collision of soft bodies, and a broadphase (the pass is
//! `O(particles × bodies × substeps)` with a bounding-sphere reject).

use crate::gjk::{GjkError, PORT_SEPARATION_WORDS, PORT_SPHERE_WORDS};
use crate::rigid::PORT_SHAPE_MAX_WORDS;
use crate::rigid::{RigidError, RigidWorld};
use crate::soft::{SoftError, SoftWorld};
use sha2::Digest;

const VEC3_LANES: usize = 3;
const ACC_STRIDE: usize = 6;
const ACC_P_OFF: usize = 0;
const ACC_L_OFF: usize = 3;
/// The particle probe is a sphere shape.
const PROBE_BUF_LEN: usize = PORT_SPHERE_WORDS;
const BODY_VERTS_BUF_LEN: usize = PORT_SHAPE_MAX_WORDS;
const GJK_OUT_LEN: usize = PORT_SEPARATION_WORDS;
const OUT_META_LEN: usize = 3;
const META_STATUS: usize = 0;
const META_BODY: usize = 1;
const META_CONTACTS: usize = 2;
const STATUS_OK: u64 = 0;
const STATUS_INVALID_SHAPE: u64 = 1;
const STATUS_NO_CONVERGENCE: u64 = 2;
const ZERO_VEC3: [f32; VEC3_LANES] = [0.0; VEC3_LANES];

/// Coupling parameters.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CouplingConfig {
    /// Collision radius of every particle, `> 0`.
    pub particle_radius: f32,
    /// Coulomb friction coefficient between particles and bodies, `>= 0`.
    pub friction: f32,
}

impl Default for CouplingConfig {
    fn default() -> Self {
        Self {
            particle_radius: 0.02,
            friction: 0.5,
        }
    }
}

/// Typed coupling failures.
#[derive(Debug, Clone, PartialEq)]
pub enum CoupledError {
    InvalidConfig(&'static str),
    /// The rigid step failed: neither world advanced.
    Rigid(RigidError),
    /// The soft step failed: the rigid world advanced, the soft world did
    /// not.
    Soft(SoftError),
    /// A contact query failed (non-finite particle) or the reaction made a
    /// body non-finite: both worlds advanced.
    Coupling(RigidError),
}

impl std::fmt::Display for CoupledError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidConfig(w) => write!(f, "invalid coupling: {w}"),
            Self::Rigid(e) => write!(f, "rigid step: {e}"),
            Self::Soft(e) => write!(f, "soft step: {e}"),
            Self::Coupling(e) => write!(f, "soft-rigid coupling: {e}"),
        }
    }
}

impl std::error::Error for CoupledError {}

#[derive(Debug, Default)]
struct CoupleScratch {
    bodies: Vec<f32>,
    shape_meta: Vec<u64>,
    shape_rad: Vec<f64>,
    local_pts: Vec<f64>,
    acc: Vec<f32>,
}

/// A rigid world and a soft world stepped together with two-way contact.
#[derive(Debug)]
pub struct CoupledWorld {
    rigid: RigidWorld,
    soft: SoftWorld,
    config: CouplingConfig,
    contacts: usize,
    scratch: CoupleScratch,
}

impl CoupledWorld {
    /// Couple two worlds with the same time step.
    pub fn new(
        rigid: RigidWorld,
        soft: SoftWorld,
        config: CouplingConfig,
    ) -> Result<Self, CoupledError> {
        if !(config.particle_radius.is_finite() && config.particle_radius > 0.0) {
            return Err(CoupledError::InvalidConfig(
                "particle_radius must be finite and positive",
            ));
        }
        if !(config.friction.is_finite() && config.friction >= 0.0) {
            return Err(CoupledError::InvalidConfig(
                "friction must be finite and >= 0",
            ));
        }
        if rigid.config().dt != soft.soft_config().dt {
            return Err(CoupledError::InvalidConfig(
                "the rigid and soft worlds need the same dt",
            ));
        }
        Ok(Self {
            rigid,
            soft,
            config,
            contacts: 0,
            scratch: CoupleScratch::default(),
        })
    }

    pub fn rigid(&self) -> &RigidWorld {
        &self.rigid
    }

    pub fn rigid_mut(&mut self) -> &mut RigidWorld {
        &mut self.rigid
    }

    pub fn soft(&self) -> &SoftWorld {
        &self.soft
    }

    pub fn soft_mut(&mut self) -> &mut SoftWorld {
        &mut self.soft
    }

    /// Particle-body contacts resolved in the last step.
    pub fn last_contacts(&self) -> usize {
        self.contacts
    }

    /// SHA-256 over both worlds' SHA-256 hashes and the contact count.
    pub fn hash(&self) -> [u8; 32] {
        let mut sha = sha2::Sha256::new();
        sha.update(self.rigid.hash().sha256);
        sha.update(self.soft.hash().sha256);
        sha.update((self.contacts as u64).to_le_bytes());
        sha.finalize().into()
    }

    /// Step the rigid world, then the soft world against the bodies, then
    /// apply the reaction impulses to the bodies.
    pub fn step(&mut self) -> Result<[u8; 32], CoupledError> {
        self.rigid.step().map_err(CoupledError::Rigid)?;
        let nb = self.rigid.len();
        let radius = self.config.particle_radius;
        let mu = self.config.friction;
        let dt = self.rigid.config().dt;
        let mut error = None;
        let mut contacts = 0usize;

        {
            let scratch = &mut self.scratch;
            self.rigid.pack_couple_state(
                &mut scratch.bodies,
                &mut scratch.shape_meta,
                &mut scratch.shape_rad,
                &mut scratch.local_pts,
            );
            scratch.acc.clear();
            scratch.acc.resize(nb * ACC_STRIDE, 0.0);
            let mut probe_buf = [0.0f64; PROBE_BUF_LEN];
            let mut body_verts = [0.0f64; BODY_VERTS_BUF_LEN];
            let mut gjk_out = [0.0f64; GJK_OUT_LEN];
            let mut out_meta = [0u64; OUT_META_LEN];

            let mut pass = |pos: &mut [[f32; VEC3_LANES]],
                            prev: &mut [[f32; VEC3_LANES]],
                            inv_mass: &[f32],
                            h: f32| {
                if error.is_some() {
                    return;
                }
                crate::port::couple_substep(
                    pos.as_flattened_mut(),
                    prev.as_flattened_mut(),
                    inv_mass,
                    nb as u64,
                    &mut scratch.bodies,
                    &scratch.shape_meta,
                    &scratch.shape_rad,
                    &scratch.local_pts,
                    radius,
                    mu,
                    h,
                    dt,
                    &mut scratch.acc,
                    &mut probe_buf,
                    &mut body_verts,
                    &mut gjk_out,
                    &mut out_meta,
                );
                contacts += out_meta[META_CONTACTS] as usize;
                if out_meta[META_STATUS] != STATUS_OK {
                    let b = out_meta[META_BODY] as usize;
                    let gjk_err = match out_meta[META_STATUS] {
                        STATUS_INVALID_SHAPE => GjkError::InvalidShape,
                        STATUS_NO_CONVERGENCE => GjkError::NoConvergence,
                        _ => GjkError::Degenerate,
                    };
                    error = Some(RigidError::Narrowphase {
                        a: b,
                        b,
                        error: gjk_err,
                    });
                }
            };
            let soft_res = self.soft.step_with(&mut pass);
            self.rigid.unpack_couple_poses(&scratch.bodies);
            soft_res.map_err(CoupledError::Soft)?;
            if let Some(e) = error {
                return Err(CoupledError::Coupling(e));
            }
            for b in 0..nb {
                let base = b * ACC_STRIDE;
                let p = [
                    scratch.acc[base + ACC_P_OFF],
                    scratch.acc[base + ACC_P_OFF + 1],
                    scratch.acc[base + ACC_P_OFF + 2],
                ];
                let l = [
                    scratch.acc[base + ACC_L_OFF],
                    scratch.acc[base + ACC_L_OFF + 1],
                    scratch.acc[base + ACC_L_OFF + 2],
                ];
                if p != ZERO_VEC3 || l != ZERO_VEC3 {
                    self.rigid.impulse_sum(b, p, l);
                }
            }
        }

        if let Some(body) = self.rigid.first_non_finite() {
            return Err(CoupledError::Coupling(RigidError::NonFinite { body }));
        }
        self.contacts = contacts;
        Ok(self.hash())
    }
}
