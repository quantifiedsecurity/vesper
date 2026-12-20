//! Vector kernels for the 16-lane XPBD constraint batches (§36.3
//! `solve_xpbd_color_batch_simd`): Vesper source vectors (`vesper/src/simd.ves`)
//! with a scalar reference (`simd_pair_portable`, `simd_ground_portable`).
//!
//! A batch is one constraint AoSoA tile: up to [`LANES`] constraints of one
//! colour, gathered into `[f32; 16]` columns. The kernels compute, for every
//! lane, exactly the operation sequence of the scalar solver
//! ([`crate::world::World`]'s `project`): the same IEEE-754 binary32
//! additions, multiplications, divisions and square roots in the same order,
//! each correctly rounded to nearest-even, with no fused multiply-add and no
//! reassociation. Comparisons and selects reproduce the scalar branches
//! (including what they do with NaN), so every backend returns the same bits
//! as [`SimdBackend::Portable`] for every input. `tests/batches.rs` checks
//! this on random and adversarial lanes for each backend the host supports,
//! and `k7` checks the vector kernels against the `std::arch` kernels they
//! replace.
//!
//! Backends: AVX2 (8-lane vectors), AVX-512F (16-lane vectors) and NEON
//! (4-lane vectors) are chosen at run time ([`SimdBackend::detect`]); asking
//! for one the host lacks is a typed error. The vector width a backend asks
//! for is a request: the Vesper object runs the widest vector its build
//! target supports up to that width, which changes no bit.

/// Lanes in one constraint batch (one AoSoA tile).
pub const LANES: usize = crate::tile::TILE_WIDTH;

/// The vector width, in lanes, that each backend asks the Vesper kernels for
/// (`simd_pair_lanes` in vesper/src/lib.ves).
const AVX512_LANES: u64 = 16;
const AVX2_LANES: u64 = 8;
const NEON_LANES: u64 = 4;
/// A request below the narrowest vector: the scalar reference.
const SCALAR_LANES: u64 = 1;

/// Which instruction set runs the batch kernels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SimdBackend {
    /// Plain lane loops (the reference; whatever the compiler makes of them).
    Portable,
    /// x86_64 AVX2: two 8-lane halves per batch.
    Avx2,
    /// x86_64 AVX-512F: one 16-lane register per column.
    Avx512,
    /// AArch64 Advanced SIMD (NEON): four 4-lane quarters per batch.
    Neon,
}

/// Columns of a position batch: x, y and z.
const COLUMNS: usize = 3;
/// Words of a position batch (every lane of each column).
const PAIR_WORDS: usize = COLUMNS * LANES;

/// A backend that this host cannot run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SimdUnavailable(pub SimdBackend);

impl std::fmt::Display for SimdUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "SIMD backend {:?} is not available on this host", self.0)
    }
}

impl std::error::Error for SimdUnavailable {}

impl SimdBackend {
    /// Every backend, in preference order (widest first).
    pub const ALL: [SimdBackend; 4] = [Self::Avx512, Self::Avx2, Self::Neon, Self::Portable];

    /// Whether this host can run the backend.
    pub fn is_available(self) -> bool {
        match self {
            Self::Portable => true,
            #[cfg(target_arch = "x86_64")]
            Self::Avx2 => std::arch::is_x86_feature_detected!("avx2"),
            #[cfg(target_arch = "x86_64")]
            Self::Avx512 => std::arch::is_x86_feature_detected!("avx512f"),
            #[cfg(target_arch = "aarch64")]
            Self::Neon => std::arch::is_aarch64_feature_detected!("neon"),
            #[allow(unreachable_patterns)]
            _ => false,
        }
    }

    /// The widest backend this host supports.
    pub fn detect() -> Self {
        Self::ALL
            .into_iter()
            .find(|b| b.is_available())
            .unwrap_or(Self::Portable)
    }

    /// The backends this host supports, widest first.
    pub fn available() -> impl Iterator<Item = SimdBackend> {
        Self::ALL.into_iter().filter(|b| b.is_available())
    }

    /// The vector width in lanes this backend asks the Vesper kernels for.
    fn lanes(self) -> u64 {
        match self {
            Self::Portable => SCALAR_LANES,
            Self::Avx2 => AVX2_LANES,
            Self::Avx512 => AVX512_LANES,
            Self::Neon => NEON_LANES,
        }
    }

    /// `Ok(self)` if available, otherwise a typed error.
    pub fn require(self) -> Result<Self, SimdUnavailable> {
        if self.is_available() {
            Ok(self)
        } else {
            Err(SimdUnavailable(self))
        }
    }
}

/// Gathered inputs of a batch of two-body constraints (joints or sphere
/// contacts). Unused lanes may hold anything; their outputs are ignored.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PairLanes {
    pub pa: [[f32; LANES]; 3],
    pub pb: [[f32; LANES]; 3],
    pub wa: [f32; LANES],
    pub wb: [f32; LANES],
    /// Rest length (joint) or radius sum (contact).
    pub target: [f32; LANES],
    pub alpha: [f32; LANES],
    /// Bit `l` set: lane `l` is an inequality (a contact, which only pushes).
    pub inequality: u16,
}

/// Per-lane results of a pair batch, before friction and scatter.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct PairSolved {
    /// New positions of the `a` and `b` bodies.
    pub na: [[f32; LANES]; 3],
    pub nb: [[f32; LANES]; 3],
    /// Unit constraint normal (from `b` to `a`).
    pub normal: [[f32; LANES]; 3],
    /// `wa · Δλ` and `wb · Δλ`.
    pub sa: [f32; LANES],
    pub sb: [f32; LANES],
    /// `wa + wb`.
    pub w: [f32; LANES],
    /// Bit `l` set: lane `l` projects (scatter it); clear: leave both bodies.
    pub active: u16,
}

/// Gathered inputs of a batch of ground-plane contacts.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundLanes {
    /// Body height.
    pub py: [f32; LANES],
    pub radius: [f32; LANES],
    pub wa: [f32; LANES],
    pub alpha: [f32; LANES],
}

/// Per-lane results of a ground batch.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct GroundSolved {
    /// New body height.
    pub y: [f32; LANES],
    /// Normal correction `wa · Δλ`.
    pub corr: [f32; LANES],
    pub active: u16,
}

/// Solve a pair batch on `backend`. Panics if the backend is unavailable
/// (callers hold a [`SimdBackend::require`]d value).
pub fn solve_pair(backend: SimdBackend, input: &PairLanes, inv_h2: f32) -> PairSolved {
    assert!(backend.is_available(), "{}", SimdUnavailable(backend));
    let mut out = PairSolved::default();
    let mut pa = [0u32; PAIR_WORDS];
    let mut pb = [0u32; PAIR_WORDS];
    for k in 0..COLUMNS {
        for l in 0..LANES {
            pa[k * LANES + l] = input.pa[k][l].to_bits();
            pb[k * LANES + l] = input.pb[k][l].to_bits();
        }
    }
    let wa: [u32; LANES] = input.wa.map(f32::to_bits);
    let wb: [u32; LANES] = input.wb.map(f32::to_bits);
    let target: [u32; LANES] = input.target.map(f32::to_bits);
    let alpha: [u32; LANES] = input.alpha.map(f32::to_bits);
    let mut out_na = [0u32; PAIR_WORDS];
    let mut out_nb = [0u32; PAIR_WORDS];
    let mut out_normal = [0u32; PAIR_WORDS];
    let mut out_sa = [0u32; LANES];
    let mut out_sb = [0u32; LANES];
    let mut out_w = [0u32; LANES];
    out.active = crate::port::ok(crate::port::simd_pair_lanes(
        backend.lanes(),
        &pa,
        &pb,
        &wa,
        &wb,
        &target,
        &alpha,
        input.inequality,
        inv_h2.to_bits(),
        &mut out_na,
        &mut out_nb,
        &mut out_normal,
        &mut out_sa,
        &mut out_sb,
        &mut out_w,
    ));
    for k in 0..COLUMNS {
        for l in 0..LANES {
            let idx = k * LANES + l;
            out.na[k][l] = f32::from_bits(out_na[idx]);
            out.nb[k][l] = f32::from_bits(out_nb[idx]);
            out.normal[k][l] = f32::from_bits(out_normal[idx]);
        }
    }
    for l in 0..LANES {
        out.sa[l] = f32::from_bits(out_sa[l]);
        out.sb[l] = f32::from_bits(out_sb[l]);
        out.w[l] = f32::from_bits(out_w[l]);
    }
    out
}

/// Solve a ground batch on `backend` (see [`solve_pair`]).
pub fn solve_ground(
    backend: SimdBackend,
    input: &GroundLanes,
    ground: f32,
    inv_h2: f32,
) -> GroundSolved {
    assert!(backend.is_available(), "{}", SimdUnavailable(backend));
    let mut out = GroundSolved::default();
    let py: [u32; LANES] = input.py.map(f32::to_bits);
    let radius: [u32; LANES] = input.radius.map(f32::to_bits);
    let wa: [u32; LANES] = input.wa.map(f32::to_bits);
    let alpha: [u32; LANES] = input.alpha.map(f32::to_bits);
    let mut out_y = [0u32; LANES];
    let mut out_corr = [0u32; LANES];
    out.active = crate::port::ok(crate::port::simd_ground_lanes(
        backend.lanes(),
        &py,
        &radius,
        &wa,
        &alpha,
        ground.to_bits(),
        inv_h2.to_bits(),
        &mut out_y,
        &mut out_corr,
    ));
    for l in 0..LANES {
        out.y[l] = f32::from_bits(out_y[l]);
        out.corr[l] = f32::from_bits(out_corr[l]);
    }
    out
}
