//! `std::arch` SIMD for the §32.3 SVF voice tile, with the scalar loop as the
//! reference.
//!
//! One call advances all 16 voices of an [`SvfVoiceTile`] by one sample:
//!
//! ```text
//! a1 = 1 / (1 + g (g + k)); a2 = g a1; a3 = g a2
//! v3 = v0 - ic2eq; v1 = a1 ic1eq + a2 v3; v2 = ic2eq + a2 ic1eq + a3 v3
//! ic1eq = 2 v1 - ic1eq; ic2eq = 2 v2 - ic2eq
//! y = gain v2; out_l = y pan_l; out_r = y pan_r
//! ```
//!
//! Every path evaluates exactly these IEEE-754 single-precision operations,
//! in this order, per lane: adds, subtracts, multiplies and one correctly
//! rounded division, with no fused multiply-add (Rust never contracts
//! `a * b + c`, and the vector code uses separate multiply and add
//! instructions). So the SIMD paths are bit-identical to [`SvfLanes::Scalar`]
//! for every input, including under the `ConstDenorm` scope, where both
//! scalar and vector instructions flush subnormals the same way (MXCSR
//! governs SSE/AVX scalar and packed forms alike; FPCR.FZ governs AArch64
//! scalar and Advanced SIMD alike).
//!
//! Paths:
//! * x86_64: SSE2 (baseline on every x86_64 CPU, 4 lanes x 4) and AVX
//!   (8 lanes x 2, chosen at runtime with `is_x86_feature_detected!`).
//! * AArch64: Advanced SIMD (NEON, baseline, 4 lanes x 4).
//! * Elsewhere: only the scalar loop.
//!
//! In the port-backed package (not the seed), every path runs in the Vesper port
//! (vesper/src/simd.ves): the SSE2 and NEON paths on 4-lane source vectors
//! (`Isa[Baseline128]`), the AVX path on 8-lane vectors where the port's
//! object is built for AVX2 and on 4-lane vectors otherwise, and the scalar
//! reference as a scalar loop. The tiles cross as their `repr(C)` words.
//!
//! The unsafe code here is limited to unaligned vector loads and stores of
//! the tile's fixed-size `[f32; 16]` arrays and the calls into the
//! `#[target_feature]` kernels (SSE2 and NEON are baseline on their targets;
//! AVX is called only after runtime detection). That is the lane's unsafe
//! allowance: `std::arch` SIMD with a scalar reference.

#![allow(unsafe_code)]

use crate::events::RampTile;
use crate::kernels::{LANES, SvfVoiceTile};

/// Which implementation advances a voice tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SvfLanes {
    /// Plain Rust loop over the 16 lanes: the reference.
    Scalar,
    /// x86_64 SSE2, four 4-lane vectors.
    Sse2,
    /// x86_64 AVX, two 8-lane vectors (runtime-detected).
    Avx,
    /// AArch64 Advanced SIMD, four 4-lane vectors.
    Neon,
}

/// A requested SIMD path is not available on this CPU or target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SimdUnavailable {
    /// The path that was requested.
    pub requested: SvfLanes,
}

impl std::fmt::Display for SimdUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{:?} is not available on this host", self.requested)
    }
}

impl std::error::Error for SimdUnavailable {}

impl SvfLanes {
    /// Whether this path runs on the current CPU.
    pub fn is_available(self) -> bool {
        match self {
            SvfLanes::Scalar => true,
            SvfLanes::Sse2 => cfg!(target_arch = "x86_64"),
            SvfLanes::Avx => avx_detected(),
            SvfLanes::Neon => cfg!(target_arch = "aarch64"),
        }
    }

    /// `self` if it runs here, otherwise a typed error.
    pub fn checked(self) -> Result<Self, SimdUnavailable> {
        if self.is_available() {
            Ok(self)
        } else {
            Err(SimdUnavailable { requested: self })
        }
    }

    /// The widest path this CPU supports.
    pub fn best() -> Self {
        if avx_detected() {
            SvfLanes::Avx
        } else if cfg!(target_arch = "x86_64") {
            SvfLanes::Sse2
        } else if cfg!(target_arch = "aarch64") {
            SvfLanes::Neon
        } else {
            SvfLanes::Scalar
        }
    }

    /// Every path that runs on this CPU, scalar first.
    pub fn available() -> impl Iterator<Item = SvfLanes> {
        [
            SvfLanes::Scalar,
            SvfLanes::Sse2,
            SvfLanes::Avx,
            SvfLanes::Neon,
        ]
        .into_iter()
        .filter(|p| p.is_available())
    }
}

/// Whether the CPU has AVX. The port picks its vector width from the target
/// its object is built for (vesper/src/lib.ves, `svf_tick`), and every width
/// gives the same bits, so the AVX path is available where the Rust build
/// would run it.
#[cfg(target_arch = "x86_64")]
pub(crate) fn avx_detected() -> bool {
    std::arch::is_x86_feature_detected!("avx")
}

#[cfg(not(target_arch = "x86_64"))]
pub(crate) fn avx_detected() -> bool {
    false
}

/// The tiles as the words the Vesper port reads: every one is `repr(C)`
/// arrays of 16 `f32` or `u32`, with no padding, so its words are its
/// fields in declaration order.
#[cfg(vesper_port)]
mod port_words {
    use super::{LaneOut, PanLanes};
    use crate::events::RampTile;
    use crate::kernels::SvfVoiceTile;

    const TILE: usize = 6 * 16;
    const PAIR: usize = 2 * 16;
    const RAMP: usize = 4 * 16;
    const _: () = assert!(std::mem::size_of::<SvfVoiceTile>() == TILE * 4);
    const _: () = assert!(std::mem::size_of::<PanLanes>() == PAIR * 4);
    const _: () = assert!(std::mem::size_of::<LaneOut>() == PAIR * 4);
    const _: () = assert!(std::mem::size_of::<RampTile>() == RAMP * 4);

    pub(super) fn tick(
        lanes: u64,
        t: &mut SvfVoiceTile,
        pan: &PanLanes,
        v0: f32,
        out: &mut LaneOut,
    ) {
        // SAFETY: each struct is `repr(C)` arrays of 4-byte `f32`/`u32`
        // with no padding (the sizes are asserted above), aligned to 64, so
        // it is exactly that many initialized, aligned `u32` words; every
        // bit pattern is a valid `f32`, and the borrows are exclusive or
        // shared as the references they come from.
        let (t, pan, out) = unsafe {
            (
                std::slice::from_raw_parts_mut((t as *mut SvfVoiceTile).cast::<u32>(), TILE),
                std::slice::from_raw_parts((pan as *const PanLanes).cast::<u32>(), PAIR),
                std::slice::from_raw_parts_mut((out as *mut LaneOut).cast::<u32>(), PAIR),
            )
        };
        crate::port::ok(crate::port::svf_tick(lanes, t, pan, v0.to_bits(), out));
    }

    pub(super) fn ramp(lanes: u64, t: &mut RampTile) {
        // SAFETY: as in `tick`: `RampTile` is four `repr(C)` arrays of 16
        // 4-byte words with no padding.
        let r = unsafe { std::slice::from_raw_parts_mut((t as *mut RampTile).cast::<u32>(), RAMP) };
        crate::port::ok(crate::port::ramp_tick(lanes, r));
    }
}

/// Per-lane stereo pan weights (left, right) of a 16-voice tile.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(64))]
pub struct PanLanes {
    /// Left weight per voice.
    pub left: [f32; LANES],
    /// Right weight per voice.
    pub right: [f32; LANES],
}

/// Per-lane products of one sample, before the (scalar, in-order) stereo sum.
#[derive(Clone, Copy, Debug, PartialEq)]
#[repr(C, align(64))]
pub struct LaneOut {
    /// `gain * v2 * pan_left` per voice.
    pub left: [f32; LANES],
    /// `gain * v2 * pan_right` per voice.
    pub right: [f32; LANES],
}

impl LaneOut {
    /// All zeros.
    pub const ZERO: LaneOut = LaneOut {
        left: [0.0; LANES],
        right: [0.0; LANES],
    };

    /// Stereo sum in voice order (`0.0 + l0 + l1 + ...`), the same order as
    /// the scalar reference.
    pub fn sum(&self) -> (f32, f32) {
        let mut l = 0.0f32;
        let mut r = 0.0f32;
        for v in 0..LANES {
            l += self.left[v];
            r += self.right[v];
        }
        (l, r)
    }
}

/// Advance all 16 voices of `t` by one sample of input `v0`, using `path`.
/// A path that is not available here falls back to the scalar loop (callers
/// that must know use [`SvfLanes::checked`] first).
#[cfg(not(vesper_port))]
pub fn svf_tick(path: SvfLanes, t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
    crate::engine::simd::svf_tick(path, t, pan, v0, out);
}

/// Advance all 16 voices of `t` by one sample of input `v0`, using `path`.
/// A path that is not available here falls back to the scalar loop (callers
/// that must know use [`SvfLanes::checked`] first).
#[cfg(vesper_port)]
pub fn svf_tick(path: SvfLanes, t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
    let lanes = match path {
        SvfLanes::Sse2 | SvfLanes::Neon if path.is_available() => 4,
        SvfLanes::Avx if avx_detected() => 8,
        _ => 1,
    };
    port_words::tick(lanes, t, pan, v0, out);
}

/// The scalar reference.
#[cfg(vesper_port)]
pub fn tick_scalar(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
    port_words::tick(1, t, pan, v0, out);
}

/// The scalar reference.
#[cfg(not(vesper_port))]
pub fn tick_scalar(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
    crate::engine::simd::tick_scalar(t, pan, v0, out);
}

/// Advance all 16 parameter ramps in `t` by one sample using `path`, bit-identical
/// to [`crate::events::ParamRamp::next_value`] on every lane.
#[cfg(vesper_port)]
pub fn ramp_tick(path: SvfLanes, t: &mut RampTile) {
    let lanes = match path {
        SvfLanes::Sse2 | SvfLanes::Neon if path.is_available() => 4,
        SvfLanes::Avx if avx_detected() => 8,
        _ => 1,
    };
    port_words::ramp(lanes, t);
}

/// Advance all 16 parameter ramps in `t` by one sample using `path`, bit-identical
/// to [`crate::events::ParamRamp::next_value`] on every lane.
#[cfg(not(vesper_port))]
pub fn ramp_tick(path: SvfLanes, t: &mut RampTile) {
    crate::engine::simd::ramp_tick(path, t);
}

/// Scalar reference for advancing a 16-lane [`RampTile`].
pub fn ramp_tick_scalar(t: &mut RampTile) {
    t.scalar_next();
}
