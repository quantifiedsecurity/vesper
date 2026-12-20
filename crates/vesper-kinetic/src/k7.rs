//! Differential test of the Vesper batch kernels (`vesper/src/simd.ves`)
//! against the `std::arch` kernels they replace (AVX2, AVX-512F, NEON), kept
//! here as the reference: every comparison must show 0 differences. The
//! intrinsic code is the one place in the crate that uses `unsafe`, and only
//! under test.

// `!(x > y)` is deliberate: it is also true when `x` is NaN.
#![allow(clippy::neg_cmp_op_on_partial_ord)]

use crate::simd::{
    GroundLanes, GroundSolved, LANES, PairLanes, PairSolved, SimdBackend, solve_ground, solve_pair,
};

/// Denominator floor shared with the scalar solver.
const EPS: f32 = 1.0e-9;

/// Lane operations every backend provides. Comparisons return all-ones
/// lane masks in the vector type; `select(m, a, b)` is `m ? a : b`.
/// Every operation is the IEEE-754 binary32 operation of the scalar code.
#[allow(unsafe_code)]
trait Lanes: Copy {
    const WIDTH: usize;
    /// # Safety
    /// `p` must be valid for `WIDTH` reads, and the backend's target
    /// feature must be available.
    unsafe fn load(p: *const f32) -> Self;
    /// # Safety
    /// `p` must be valid for `WIDTH` writes; feature available.
    unsafe fn store(self, p: *mut f32);
    /// # Safety: feature available (all methods below).
    unsafe fn splat(x: f32) -> Self;
    unsafe fn add(self, o: Self) -> Self;
    unsafe fn sub(self, o: Self) -> Self;
    unsafe fn mul(self, o: Self) -> Self;
    unsafe fn div(self, o: Self) -> Self;
    unsafe fn sqrt(self) -> Self;
    /// Flip the sign bit (scalar `-x`).
    unsafe fn neg(self) -> Self;
    /// Ordered `self > o` (false on NaN).
    unsafe fn gt(self, o: Self) -> Self;
    /// Ordered `self >= o`.
    unsafe fn ge(self, o: Self) -> Self;
    /// Ordered `self <= o`.
    unsafe fn le(self, o: Self) -> Self;
    /// Ordered `self == o`.
    unsafe fn eq(self, o: Self) -> Self;
    unsafe fn and(self, o: Self) -> Self;
    unsafe fn or(self, o: Self) -> Self;
    /// `!self & o`.
    unsafe fn andnot(self, o: Self) -> Self;
    unsafe fn select(mask: Self, a: Self, b: Self) -> Self;
    /// One bit per lane, lane 0 lowest.
    unsafe fn bits(self) -> u32;
    /// Lanes `base..base + WIDTH` of a 16-bit mask as an all-ones mask.
    unsafe fn from_bits(bits: u16, base: usize) -> Self;
}

/// The shared kernel body: written once over [`Lanes`], instantiated per
/// backend inside a `#[target_feature]` function.
#[allow(unsafe_code)]
#[inline(always)]
unsafe fn pair_kernel<S: Lanes>(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
    // SAFETY: every pointer below is `base..base + WIDTH` of a 16-element
    // array with `base + WIDTH <= 16`; the caller guarantees the feature.
    unsafe {
        let eps = S::splat(EPS);
        let zero = S::splat(0.0);
        let one = S::splat(1.0);
        let h2 = S::splat(inv_h2);
        let mut active_bits = 0u16;
        let mut base = 0;
        while base < LANES {
            macro_rules! ld {
                ($a:expr) => {
                    S::load($a.as_ptr().add(base))
                };
            }
            macro_rules! st {
                ($v:expr, $a:expr) => {
                    $v.store($a.as_mut_ptr().add(base))
                };
            }
            let pa = [ld!(i.pa[0]), ld!(i.pa[1]), ld!(i.pa[2])];
            let pb = [ld!(i.pb[0]), ld!(i.pb[1]), ld!(i.pb[2])];
            let wa = ld!(i.wa);
            let wb = ld!(i.wb);
            let d0 = pa[0].sub(pb[0]);
            let d1 = pa[1].sub(pb[1]);
            let d2 = pa[2].sub(pb[2]);
            let len = d0.mul(d0).add(d1.mul(d1)).add(d2.mul(d2)).sqrt();
            let coincident = len.le(eps);
            let len = S::select(coincident, zero, len);
            let d = [
                S::select(coincident, zero, d0),
                S::select(coincident, one, d1),
                S::select(coincident, zero, d2),
            ];
            let c = len.sub(ld!(i.target));
            let w = wa.add(wb);
            let ineq = S::from_bits(i.inequality, base);
            let pushing_out = ineq.and(c.ge(zero));
            let massless = w.eq(zero);
            let active = pushing_out
                .or(massless)
                .andnot(S::splat(f32::from_bits(!0)));
            let alpha_tilde = ld!(i.alpha).mul(h2);
            let sum = w.add(alpha_tilde);
            // det::max(sum, EPS) = if sum > EPS { sum } else { EPS }.
            let denom = S::select(sum.gt(eps), sum, eps);
            let d_lambda = c.neg().div(denom);
            let inv_len = S::select(len.eq(zero), one, one.div(len));
            let sa = wa.mul(d_lambda);
            let sb = wb.mul(d_lambda);
            for k in 0..3 {
                let n = d[k].mul(inv_len);
                st!(n, o.normal[k]);
                st!(pa[k].add(sa.mul(n)), o.na[k]);
                st!(pb[k].sub(sb.mul(n)), o.nb[k]);
            }
            st!(sa, o.sa);
            st!(sb, o.sb);
            st!(w, o.w);
            active_bits |= (active.bits() as u16) << base;
            base += S::WIDTH;
        }
        o.active = active_bits;
    }
}

#[allow(unsafe_code)]
#[inline(always)]
unsafe fn ground_kernel<S: Lanes>(i: &GroundLanes, ground: f32, inv_h2: f32, o: &mut GroundSolved) {
    // SAFETY: as in `pair_kernel`.
    unsafe {
        let eps = S::splat(EPS);
        let zero = S::splat(0.0);
        let g = S::splat(ground);
        let h2 = S::splat(inv_h2);
        let mut active_bits = 0u16;
        let mut base = 0;
        while base < LANES {
            let py = S::load(i.py.as_ptr().add(base));
            let r = S::load(i.radius.as_ptr().add(base));
            let wa = S::load(i.wa.as_ptr().add(base));
            let alpha = S::load(i.alpha.as_ptr().add(base));
            let c = py.sub(r).sub(g);
            let inactive = c.ge(zero).or(wa.eq(zero));
            let active = inactive.andnot(S::splat(f32::from_bits(!0)));
            let sum = wa.add(alpha.mul(h2));
            let denom = S::select(sum.gt(eps), sum, eps);
            let d_lambda = c.neg().div(denom);
            let corr = wa.mul(d_lambda);
            // Scalar: y = py + wa·Δλ, corr = wa·Δλ (the same product).
            py.add(corr).store(o.y.as_mut_ptr().add(base));
            corr.store(o.corr.as_mut_ptr().add(base));
            active_bits |= (active.bits() as u16) << base;
            base += S::WIDTH;
        }
        o.active = active_bits;
    }
}

#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
mod x86 {
    use super::*;
    use std::arch::x86_64::*;

    #[derive(Clone, Copy)]
    struct Avx2(__m256);

    // SAFETY (whole impl): only reached from `#[target_feature(enable =
    // "avx2")]` functions after a runtime check.
    impl Lanes for Avx2 {
        const WIDTH: usize = 8;
        #[inline(always)]
        unsafe fn load(p: *const f32) -> Self {
            unsafe { Self(_mm256_loadu_ps(p)) }
        }
        #[inline(always)]
        unsafe fn store(self, p: *mut f32) {
            unsafe { _mm256_storeu_ps(p, self.0) }
        }
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { Self(_mm256_set1_ps(x)) }
        }
        #[inline(always)]
        unsafe fn add(self, o: Self) -> Self {
            unsafe { Self(_mm256_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sub(self, o: Self) -> Self {
            unsafe { Self(_mm256_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn mul(self, o: Self) -> Self {
            unsafe { Self(_mm256_mul_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn div(self, o: Self) -> Self {
            unsafe { Self(_mm256_div_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sqrt(self) -> Self {
            unsafe { Self(_mm256_sqrt_ps(self.0)) }
        }
        #[inline(always)]
        unsafe fn neg(self) -> Self {
            unsafe { Self(_mm256_xor_ps(self.0, _mm256_set1_ps(-0.0))) }
        }
        #[inline(always)]
        unsafe fn gt(self, o: Self) -> Self {
            unsafe { Self(_mm256_cmp_ps::<_CMP_GT_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn ge(self, o: Self) -> Self {
            unsafe { Self(_mm256_cmp_ps::<_CMP_GE_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn le(self, o: Self) -> Self {
            unsafe { Self(_mm256_cmp_ps::<_CMP_LE_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn eq(self, o: Self) -> Self {
            unsafe { Self(_mm256_cmp_ps::<_CMP_EQ_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn and(self, o: Self) -> Self {
            unsafe { Self(_mm256_and_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn or(self, o: Self) -> Self {
            unsafe { Self(_mm256_or_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn andnot(self, o: Self) -> Self {
            unsafe { Self(_mm256_andnot_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn select(mask: Self, a: Self, b: Self) -> Self {
            unsafe { Self(_mm256_blendv_ps(b.0, a.0, mask.0)) }
        }
        #[inline(always)]
        unsafe fn bits(self) -> u32 {
            unsafe { _mm256_movemask_ps(self.0) as u32 }
        }
        #[inline(always)]
        unsafe fn from_bits(bits: u16, base: usize) -> Self {
            unsafe {
                let b = _mm256_set1_epi32(i32::from(bits >> base & 0xff));
                let lane = _mm256_setr_epi32(1, 2, 4, 8, 16, 32, 64, 128);
                let m = _mm256_cmpeq_epi32(_mm256_and_si256(b, lane), lane);
                Self(_mm256_castsi256_ps(m))
            }
        }
    }

    #[derive(Clone, Copy)]
    struct Avx512(__m512);

    // AVX-512 comparisons produce `__mmask16`; they are widened to all-ones
    // lanes so the shared kernel can treat masks as vectors.
    #[inline(always)]
    unsafe fn widen(k: __mmask16) -> Avx512 {
        unsafe {
            Avx512(_mm512_castsi512_ps(_mm512_maskz_mov_epi32(
                k,
                _mm512_set1_epi32(-1),
            )))
        }
    }
    #[inline(always)]
    unsafe fn narrow(m: Avx512) -> __mmask16 {
        unsafe { _mm512_test_epi32_mask(_mm512_castps_si512(m.0), _mm512_castps_si512(m.0)) }
    }

    // SAFETY (whole impl): only reached from `#[target_feature(enable =
    // "avx512f")]` functions after a runtime check.
    impl Lanes for Avx512 {
        const WIDTH: usize = 16;
        #[inline(always)]
        unsafe fn load(p: *const f32) -> Self {
            unsafe { Self(_mm512_loadu_ps(p)) }
        }
        #[inline(always)]
        unsafe fn store(self, p: *mut f32) {
            unsafe { _mm512_storeu_ps(p, self.0) }
        }
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { Self(_mm512_set1_ps(x)) }
        }
        #[inline(always)]
        unsafe fn add(self, o: Self) -> Self {
            unsafe { Self(_mm512_add_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sub(self, o: Self) -> Self {
            unsafe { Self(_mm512_sub_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn mul(self, o: Self) -> Self {
            unsafe { Self(_mm512_mul_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn div(self, o: Self) -> Self {
            unsafe { Self(_mm512_div_ps(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sqrt(self) -> Self {
            unsafe { Self(_mm512_sqrt_ps(self.0)) }
        }
        #[inline(always)]
        unsafe fn neg(self) -> Self {
            unsafe {
                Self(_mm512_castsi512_ps(_mm512_xor_si512(
                    _mm512_castps_si512(self.0),
                    _mm512_set1_epi32(i32::MIN),
                )))
            }
        }
        #[inline(always)]
        unsafe fn gt(self, o: Self) -> Self {
            unsafe { widen(_mm512_cmp_ps_mask::<_CMP_GT_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn ge(self, o: Self) -> Self {
            unsafe { widen(_mm512_cmp_ps_mask::<_CMP_GE_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn le(self, o: Self) -> Self {
            unsafe { widen(_mm512_cmp_ps_mask::<_CMP_LE_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn eq(self, o: Self) -> Self {
            unsafe { widen(_mm512_cmp_ps_mask::<_CMP_EQ_OQ>(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn and(self, o: Self) -> Self {
            unsafe {
                Self(_mm512_castsi512_ps(_mm512_and_si512(
                    _mm512_castps_si512(self.0),
                    _mm512_castps_si512(o.0),
                )))
            }
        }
        #[inline(always)]
        unsafe fn or(self, o: Self) -> Self {
            unsafe {
                Self(_mm512_castsi512_ps(_mm512_or_si512(
                    _mm512_castps_si512(self.0),
                    _mm512_castps_si512(o.0),
                )))
            }
        }
        #[inline(always)]
        unsafe fn andnot(self, o: Self) -> Self {
            unsafe {
                Self(_mm512_castsi512_ps(_mm512_andnot_si512(
                    _mm512_castps_si512(self.0),
                    _mm512_castps_si512(o.0),
                )))
            }
        }
        #[inline(always)]
        unsafe fn select(mask: Self, a: Self, b: Self) -> Self {
            unsafe { Self(_mm512_mask_blend_ps(narrow(mask), b.0, a.0)) }
        }
        #[inline(always)]
        unsafe fn bits(self) -> u32 {
            unsafe { u32::from(narrow(self)) }
        }
        #[inline(always)]
        unsafe fn from_bits(bits: u16, base: usize) -> Self {
            debug_assert_eq!(base, 0);
            unsafe { widen(bits) }
        }
    }

    #[target_feature(enable = "avx2")]
    unsafe fn pair_avx2_inner(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        unsafe { pair_kernel::<Avx2>(i, inv_h2, o) }
    }
    #[target_feature(enable = "avx2")]
    unsafe fn ground_avx2_inner(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        unsafe { ground_kernel::<Avx2>(i, g, inv_h2, o) }
    }
    #[target_feature(enable = "avx512f")]
    unsafe fn pair_avx512_inner(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        unsafe { pair_kernel::<Avx512>(i, inv_h2, o) }
    }
    #[target_feature(enable = "avx512f")]
    unsafe fn ground_avx512_inner(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        unsafe { ground_kernel::<Avx512>(i, g, inv_h2, o) }
    }

    pub(super) fn pair_avx2(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        // SAFETY: the caller checked `is_x86_feature_detected!("avx2")`.
        unsafe { pair_avx2_inner(i, inv_h2, o) }
    }
    pub(super) fn ground_avx2(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        // SAFETY: as above.
        unsafe { ground_avx2_inner(i, g, inv_h2, o) }
    }
    pub(super) fn pair_avx512(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        // SAFETY: the caller checked `is_x86_feature_detected!("avx512f")`.
        unsafe { pair_avx512_inner(i, inv_h2, o) }
    }
    pub(super) fn ground_avx512(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        // SAFETY: as above.
        unsafe { ground_avx512_inner(i, g, inv_h2, o) }
    }
}

#[cfg(target_arch = "aarch64")]
#[allow(unsafe_code)]
mod arm {
    use super::*;
    use std::arch::aarch64::*;

    #[derive(Clone, Copy)]
    struct Neon(float32x4_t);

    #[inline(always)]
    unsafe fn mask(m: uint32x4_t) -> Neon {
        unsafe { Neon(vreinterpretq_f32_u32(m)) }
    }
    #[inline(always)]
    unsafe fn bits_of(v: Neon) -> uint32x4_t {
        unsafe { vreinterpretq_u32_f32(v.0) }
    }

    // SAFETY (whole impl): only reached from `#[target_feature(enable =
    // "neon")]` functions after a runtime check. NEON's FADD/FSUB/FMUL/FDIV/
    // FSQRT are the IEEE-754 operations in the FPCR rounding mode
    // (round-to-nearest by default, the same mode scalar code uses); flush-
    // to-zero is off by default on AArch64 Linux, macOS and Windows.
    impl Lanes for Neon {
        const WIDTH: usize = 4;
        #[inline(always)]
        unsafe fn load(p: *const f32) -> Self {
            unsafe { Self(vld1q_f32(p)) }
        }
        #[inline(always)]
        unsafe fn store(self, p: *mut f32) {
            unsafe { vst1q_f32(p, self.0) }
        }
        #[inline(always)]
        unsafe fn splat(x: f32) -> Self {
            unsafe { Self(vdupq_n_f32(x)) }
        }
        #[inline(always)]
        unsafe fn add(self, o: Self) -> Self {
            unsafe { Self(vaddq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sub(self, o: Self) -> Self {
            unsafe { Self(vsubq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn mul(self, o: Self) -> Self {
            unsafe { Self(vmulq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn div(self, o: Self) -> Self {
            unsafe { Self(vdivq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn sqrt(self) -> Self {
            unsafe { Self(vsqrtq_f32(self.0)) }
        }
        #[inline(always)]
        unsafe fn neg(self) -> Self {
            unsafe { Self(vnegq_f32(self.0)) }
        }
        #[inline(always)]
        unsafe fn gt(self, o: Self) -> Self {
            unsafe { mask(vcgtq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn ge(self, o: Self) -> Self {
            unsafe { mask(vcgeq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn le(self, o: Self) -> Self {
            unsafe { mask(vcleq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn eq(self, o: Self) -> Self {
            unsafe { mask(vceqq_f32(self.0, o.0)) }
        }
        #[inline(always)]
        unsafe fn and(self, o: Self) -> Self {
            unsafe { mask(vandq_u32(bits_of(self), bits_of(o))) }
        }
        #[inline(always)]
        unsafe fn or(self, o: Self) -> Self {
            unsafe { mask(vorrq_u32(bits_of(self), bits_of(o))) }
        }
        #[inline(always)]
        unsafe fn andnot(self, o: Self) -> Self {
            // vbicq(a, b) = a & !b.
            unsafe { mask(vbicq_u32(bits_of(o), bits_of(self))) }
        }
        #[inline(always)]
        unsafe fn select(m: Self, a: Self, b: Self) -> Self {
            unsafe { Self(vbslq_f32(bits_of(m), a.0, b.0)) }
        }
        #[inline(always)]
        unsafe fn bits(self) -> u32 {
            unsafe {
                let weights: [u32; 4] = [1, 2, 4, 8];
                let w = vld1q_u32(weights.as_ptr());
                vaddvq_u32(vandq_u32(bits_of(self), w))
            }
        }
        #[inline(always)]
        unsafe fn from_bits(bits: u16, base: usize) -> Self {
            unsafe {
                let b = vdupq_n_u32(u32::from(bits >> base & 0xf));
                let weights: [u32; 4] = [1, 2, 4, 8];
                let w = vld1q_u32(weights.as_ptr());
                mask(vceqq_u32(vandq_u32(b, w), w))
            }
        }
    }

    #[target_feature(enable = "neon")]
    unsafe fn pair_neon_inner(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        unsafe { pair_kernel::<Neon>(i, inv_h2, o) }
    }
    #[target_feature(enable = "neon")]
    unsafe fn ground_neon_inner(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        unsafe { ground_kernel::<Neon>(i, g, inv_h2, o) }
    }

    pub(super) fn pair_neon(i: &PairLanes, inv_h2: f32, o: &mut PairSolved) {
        // SAFETY: the caller checked `is_aarch64_feature_detected!("neon")`.
        unsafe { pair_neon_inner(i, inv_h2, o) }
    }
    pub(super) fn ground_neon(i: &GroundLanes, g: f32, inv_h2: f32, o: &mut GroundSolved) {
        // SAFETY: as above.
        unsafe { ground_neon_inner(i, g, inv_h2, o) }
    }
}

/// The `std::arch` kernel of `backend` on a pair batch, or `None` for the
/// portable backend (which has no intrinsic kernel).
pub(crate) fn reference_pair(
    backend: SimdBackend,
    input: &PairLanes,
    inv_h2: f32,
) -> Option<PairSolved> {
    let mut out = PairSolved::default();
    match backend {
        SimdBackend::Portable => return None,
        #[cfg(target_arch = "x86_64")]
        SimdBackend::Avx2 => x86::pair_avx2(input, inv_h2, &mut out),
        #[cfg(target_arch = "x86_64")]
        SimdBackend::Avx512 => x86::pair_avx512(input, inv_h2, &mut out),
        #[cfg(target_arch = "aarch64")]
        SimdBackend::Neon => arm::pair_neon(input, inv_h2, &mut out),
        #[allow(unreachable_patterns)]
        _ => return None,
    }
    Some(out)
}

/// The `std::arch` kernel of `backend` on a ground batch (see
/// [`reference_pair`]).
pub(crate) fn reference_ground(
    backend: SimdBackend,
    input: &GroundLanes,
    ground: f32,
    inv_h2: f32,
) -> Option<GroundSolved> {
    let mut out = GroundSolved::default();
    match backend {
        SimdBackend::Portable => return None,
        #[cfg(target_arch = "x86_64")]
        SimdBackend::Avx2 => x86::ground_avx2(input, ground, inv_h2, &mut out),
        #[cfg(target_arch = "x86_64")]
        SimdBackend::Avx512 => x86::ground_avx512(input, ground, inv_h2, &mut out),
        #[cfg(target_arch = "aarch64")]
        SimdBackend::Neon => arm::ground_neon(input, ground, inv_h2, &mut out),
        #[allow(unreachable_patterns)]
        _ => return None,
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::k2::Rng;

    /// Random batches per kernel and backend.
    const BATCHES: u64 = 4000;
    /// One in this many drawn values is an adversarial special.
    const SPECIAL_ONE_IN: u64 = 6;
    /// The largest magnitude of an ordinary drawn value (a multiple of 1/16).
    const ORDINARY_LIMIT: i64 = 6;
    /// One in this many weights is exactly zero (a static body).
    const STATIC_ONE_IN: u64 = 4;
    /// One in this many lanes of `b` coincides with `a`.
    const COINCIDENT_ONE_IN: u64 = 5;
    /// A lane's constraint is an inequality (a contact) half the time.
    const INEQUALITY_ONE_IN: u64 = 2;
    /// The generator's seed.
    const SEED: u64 = 0x7a3b_91c5_d2e4_f607;
    /// A value just inside and just outside the solver's denominator floor.
    const BELOW_EPS: f32 = 0.9e-9;
    const ABOVE_EPS: f32 = 1.1e-9;
    /// A subnormal and the smallest normal.
    const SUBNORMAL: f32 = 1.0e-40;

    /// Values the solver's branches and floors single out.
    const SPECIALS: [f32; 13] = [
        0.0,
        -0.0,
        EPS,
        BELOW_EPS,
        ABOVE_EPS,
        SUBNORMAL,
        f32::MIN_POSITIVE,
        f32::MAX,
        f32::MIN,
        f32::INFINITY,
        f32::NEG_INFINITY,
        f32::NAN,
        1.0,
    ];

    fn value(rng: &mut Rng) -> f32 {
        if rng.below(SPECIAL_ONE_IN) == 0 {
            SPECIALS[rng.below(SPECIALS.len() as u64) as usize]
        } else {
            rng.small(ORDINARY_LIMIT)
        }
    }

    fn weight(rng: &mut Rng) -> f32 {
        match rng.below(STATIC_ONE_IN) {
            0 => 0.0,
            _ => rng.small(ORDINARY_LIMIT).abs(),
        }
    }

    fn pair_batch(rng: &mut Rng) -> PairLanes {
        let mut p = PairLanes::default();
        for l in 0..LANES {
            let coincident = rng.below(COINCIDENT_ONE_IN) == 0;
            for k in 0..3 {
                p.pa[k][l] = value(rng);
                p.pb[k][l] = if coincident { p.pa[k][l] } else { value(rng) };
            }
            p.wa[l] = if rng.below(SPECIAL_ONE_IN) == 0 {
                value(rng)
            } else {
                weight(rng)
            };
            p.wb[l] = weight(rng);
            p.target[l] = value(rng);
            p.alpha[l] = value(rng);
            if rng.below(INEQUALITY_ONE_IN) == 0 {
                p.inequality |= 1 << l;
            }
        }
        p
    }

    fn ground_batch(rng: &mut Rng) -> GroundLanes {
        let mut g = GroundLanes::default();
        for l in 0..LANES {
            g.py[l] = value(rng);
            g.radius[l] = value(rng);
            g.wa[l] = if rng.below(SPECIAL_ONE_IN) == 0 {
                value(rng)
            } else {
                weight(rng)
            };
            g.alpha[l] = value(rng);
        }
        g
    }

    /// The quiet NaN every NaN is compared as: the sign and payload of a NaN
    /// result are unspecified (the float contract fixes them only under
    /// `eff [DetFloat]`), and a NaN that takes part in a second NaN keeps
    /// whichever operand the instruction selection puts first.
    const CANONICAL_NAN: u32 = 0x7fc0_0000;

    fn bits(v: &[f32]) -> Vec<u32> {
        v.iter()
            .map(|x| {
                if x.is_nan() {
                    CANONICAL_NAN
                } else {
                    x.to_bits()
                }
            })
            .collect()
    }

    /// The active mask, then every output lane with NaNs canonicalized.
    fn pair_bits(s: &PairSolved) -> Vec<u32> {
        let mut out = vec![u32::from(s.active)];
        for col in s.na.iter().chain(&s.nb).chain(&s.normal) {
            out.extend(bits(col));
        }
        for col in [&s.sa, &s.sb, &s.w] {
            out.extend(bits(col));
        }
        out
    }

    fn ground_bits(s: &GroundSolved) -> Vec<u32> {
        let mut out = vec![u32::from(s.active)];
        out.extend(bits(&s.y));
        out.extend(bits(&s.corr));
        out
    }

    /// The backends that have an intrinsic kernel on this host.
    fn intrinsic_backends() -> Vec<SimdBackend> {
        SimdBackend::available()
            .filter(|b| *b != SimdBackend::Portable)
            .collect()
    }

    #[test]
    fn pair_kernels_match_the_intrinsic_kernels() {
        let mut rng = Rng(SEED);
        let backends = intrinsic_backends();
        let mut compared = 0u64;
        for _ in 0..BATCHES {
            let batch = pair_batch(&mut rng);
            let inv_h2 = value(&mut rng);
            for &b in &backends {
                let want = reference_pair(b, &batch, inv_h2).expect("intrinsic backend");
                let got = solve_pair(b, &batch, inv_h2);
                assert_eq!(pair_bits(&got), pair_bits(&want), "{b:?} {batch:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, BATCHES * backends.len() as u64);
    }

    #[test]
    fn ground_kernels_match_the_intrinsic_kernels() {
        let mut rng = Rng(SEED ^ 1);
        let backends = intrinsic_backends();
        let mut compared = 0u64;
        for _ in 0..BATCHES {
            let batch = ground_batch(&mut rng);
            let ground = value(&mut rng);
            let inv_h2 = value(&mut rng);
            for &b in &backends {
                let want = reference_ground(b, &batch, ground, inv_h2).expect("intrinsic backend");
                let got = solve_ground(b, &batch, ground, inv_h2);
                assert_eq!(ground_bits(&got), ground_bits(&want), "{b:?} {batch:?}");
                compared += 1;
            }
        }
        assert_eq!(compared, BATCHES * backends.len() as u64);
    }

    /// The scalar reference agrees with the vector kernels on the same
    /// adversarial batches (the Vesper widths against the Vesper scalar).
    #[test]
    fn vector_kernels_match_the_scalar_reference() {
        let mut rng = Rng(SEED ^ 2);
        for _ in 0..BATCHES {
            let batch = pair_batch(&mut rng);
            let inv_h2 = value(&mut rng);
            let want = solve_pair(SimdBackend::Portable, &batch, inv_h2);
            for b in SimdBackend::available() {
                let got = solve_pair(b, &batch, inv_h2);
                assert_eq!(pair_bits(&got), pair_bits(&want), "{b:?} {batch:?}");
            }
            let ground = ground_batch(&mut rng);
            let g = value(&mut rng);
            let want = solve_ground(SimdBackend::Portable, &ground, g, inv_h2);
            for b in SimdBackend::available() {
                let got = solve_ground(b, &ground, g, inv_h2);
                assert_eq!(ground_bits(&got), ground_bits(&want), "{b:?} {ground:?}");
            }
        }
    }
}
