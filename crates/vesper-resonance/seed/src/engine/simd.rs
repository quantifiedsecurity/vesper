//! The frozen Rust SIMD tile kernels (`std::arch` SSE2, AVX and NEON paths
//! and the scalar reference), which the Vesper port (`vesper/src/simd.ves`)
//! replaced in the package `vesper-resonance` (flip of #3918; speed record
//! in the pull request).

#![allow(unsafe_code)]

use crate::events::RampTile;
use crate::kernels::{LANES, SvfVoiceTile};
#[cfg(target_arch = "x86_64")]
use crate::simd::avx_detected;
use crate::simd::{LaneOut, PanLanes, SvfLanes};

/// `svf_tick`: advance all 16 voices of `t` by one sample of input `v0`.
pub(crate) fn svf_tick(
    path: SvfLanes,
    t: &mut SvfVoiceTile,
    pan: &PanLanes,
    v0: f32,
    out: &mut LaneOut,
) {
    match path {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: SSE2 is in the x86_64 baseline (every x86_64 CPU has it),
        // the only precondition of this `target_feature` function.
        SvfLanes::Sse2 => unsafe { x86::tick_sse2(t, pan, v0, out) },
        #[cfg(target_arch = "x86_64")]
        SvfLanes::Avx if avx_detected() => {
            // SAFETY: AVX support was detected at runtime just above, which
            // is the only precondition of this `target_feature` function.
            unsafe { x86::tick_avx(t, pan, v0, out) }
        }
        #[cfg(target_arch = "aarch64")]
        // SAFETY: Advanced SIMD is in the AArch64 baseline, the only
        // precondition of this `target_feature` function.
        SvfLanes::Neon => unsafe { arm::tick_neon(t, pan, v0, out) },
        _ => tick_scalar(t, pan, v0, out),
    }
}

/// `tick_scalar`: the scalar reference.
pub(crate) fn tick_scalar(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
    for v in 0..LANES {
        let g = t.g_coeff[v];
        let k = t.k_damping[v];
        let a1 = 1.0 / (1.0 + g * (g + k));
        let a2 = g * a1;
        let a3 = g * a2;
        let v3 = v0 - t.ic2eq[v];
        let v1 = a1 * t.ic1eq[v] + a2 * v3;
        let v2 = t.ic2eq[v] + a2 * t.ic1eq[v] + a3 * v3;
        t.ic1eq[v] = 2.0 * v1 - t.ic1eq[v];
        t.ic2eq[v] = 2.0 * v2 - t.ic2eq[v];
        let y = t.gain[v] * v2;
        out.left[v] = y * pan.left[v];
        out.right[v] = y * pan.right[v];
    }
}

/// `ramp_tick`: advance all 16 parameter ramps in `t` by one sample.
pub(crate) fn ramp_tick(path: SvfLanes, t: &mut RampTile) {
    match path {
        #[cfg(target_arch = "x86_64")]
        // SAFETY: SSE2 is in the x86_64 baseline.
        SvfLanes::Sse2 => unsafe { x86::ramp_sse2(t) },
        #[cfg(target_arch = "x86_64")]
        SvfLanes::Avx if avx_detected() => {
            // SAFETY: AVX support was just verified at runtime.
            unsafe { x86::ramp_avx(t) }
        }
        #[cfg(target_arch = "aarch64")]
        // SAFETY: Advanced SIMD is in the AArch64 baseline.
        SvfLanes::Neon => unsafe { arm::ramp_neon(t) },
        _ => t.scalar_next(),
    }
}

#[cfg(target_arch = "x86_64")]
mod x86 {
    use crate::events::RampTile;
    use crate::kernels::SvfVoiceTile;
    use crate::simd::{LaneOut, PanLanes};
    use std::arch::x86_64::*;

    /// Load four lanes starting at `i` of a 16-lane array.
    #[target_feature(enable = "sse2")]
    #[inline]
    fn ld(a: &[f32; 16], i: usize) -> __m128 {
        let s = &a[i..i + 4];
        // SAFETY: `s` is exactly 4 initialized f32s; `loadu` has no
        // alignment requirement.
        unsafe { _mm_loadu_ps(s.as_ptr()) }
    }

    #[target_feature(enable = "sse2")]
    #[inline]
    fn st(a: &mut [f32; 16], i: usize, v: __m128) {
        let s = &mut a[i..i + 4];
        // SAFETY: `s` is exactly 4 writable f32s; `storeu` has no alignment
        // requirement.
        unsafe { _mm_storeu_ps(s.as_mut_ptr(), v) }
    }

    /// SSE2 is part of the x86_64 baseline, so callers may invoke this on any
    /// x86_64 CPU.
    #[target_feature(enable = "sse2")]
    pub fn tick_sse2(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
        let one = _mm_set1_ps(1.0);
        let two = _mm_set1_ps(2.0);
        let x = _mm_set1_ps(v0);
        for i in (0..16).step_by(4) {
            let g = ld(&t.g_coeff, i);
            let k = ld(&t.k_damping, i);
            let ic1 = ld(&t.ic1eq, i);
            let ic2 = ld(&t.ic2eq, i);
            let a1 = _mm_div_ps(one, _mm_add_ps(one, _mm_mul_ps(g, _mm_add_ps(g, k))));
            let a2 = _mm_mul_ps(g, a1);
            let a3 = _mm_mul_ps(g, a2);
            let v3 = _mm_sub_ps(x, ic2);
            let v1 = _mm_add_ps(_mm_mul_ps(a1, ic1), _mm_mul_ps(a2, v3));
            let v2 = _mm_add_ps(_mm_add_ps(ic2, _mm_mul_ps(a2, ic1)), _mm_mul_ps(a3, v3));
            st(&mut t.ic1eq, i, _mm_sub_ps(_mm_mul_ps(two, v1), ic1));
            st(&mut t.ic2eq, i, _mm_sub_ps(_mm_mul_ps(two, v2), ic2));
            let y = _mm_mul_ps(ld(&t.gain, i), v2);
            st(&mut out.left, i, _mm_mul_ps(y, ld(&pan.left, i)));
            st(&mut out.right, i, _mm_mul_ps(y, ld(&pan.right, i)));
        }
    }

    #[target_feature(enable = "avx")]
    #[inline]
    fn ld8(a: &[f32; 16], i: usize) -> __m256 {
        let s = &a[i..i + 8];
        // SAFETY: `s` is exactly 8 initialized f32s; `loadu` has no
        // alignment requirement. Only called from the AVX function.
        unsafe { _mm256_loadu_ps(s.as_ptr()) }
    }

    #[target_feature(enable = "avx")]
    #[inline]
    fn st8(a: &mut [f32; 16], i: usize, v: __m256) {
        let s = &mut a[i..i + 8];
        // SAFETY: `s` is exactly 8 writable f32s; `storeu` has no alignment
        // requirement. Only called from the AVX function.
        unsafe { _mm256_storeu_ps(s.as_mut_ptr(), v) }
    }

    /// Callers must have detected AVX at runtime.
    #[target_feature(enable = "avx")]
    pub fn tick_avx(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
        let one = _mm256_set1_ps(1.0);
        let two = _mm256_set1_ps(2.0);
        let x = _mm256_set1_ps(v0);
        for i in [0, 8] {
            let g = ld8(&t.g_coeff, i);
            let k = ld8(&t.k_damping, i);
            let ic1 = ld8(&t.ic1eq, i);
            let ic2 = ld8(&t.ic2eq, i);
            let a1 = _mm256_div_ps(
                one,
                _mm256_add_ps(one, _mm256_mul_ps(g, _mm256_add_ps(g, k))),
            );
            let a2 = _mm256_mul_ps(g, a1);
            let a3 = _mm256_mul_ps(g, a2);
            let v3 = _mm256_sub_ps(x, ic2);
            let v1 = _mm256_add_ps(_mm256_mul_ps(a1, ic1), _mm256_mul_ps(a2, v3));
            let v2 = _mm256_add_ps(
                _mm256_add_ps(ic2, _mm256_mul_ps(a2, ic1)),
                _mm256_mul_ps(a3, v3),
            );
            st8(&mut t.ic1eq, i, _mm256_sub_ps(_mm256_mul_ps(two, v1), ic1));
            st8(&mut t.ic2eq, i, _mm256_sub_ps(_mm256_mul_ps(two, v2), ic2));
            let y = _mm256_mul_ps(ld8(&t.gain, i), v2);
            st8(&mut out.left, i, _mm256_mul_ps(y, ld8(&pan.left, i)));
            st8(&mut out.right, i, _mm256_mul_ps(y, ld8(&pan.right, i)));
        }
    }

    #[target_feature(enable = "sse2")]
    #[inline]
    fn ld_u32(a: &[u32; 16], i: usize) -> __m128i {
        let s = &a[i..i + 4];
        // SAFETY: `s` is exactly 4 initialized u32s; `loadu` has no alignment requirement.
        unsafe { _mm_loadu_si128(s.as_ptr().cast::<__m128i>()) }
    }

    #[target_feature(enable = "sse2")]
    #[inline]
    fn st_u32(a: &mut [u32; 16], i: usize, v: __m128i) {
        let s = &mut a[i..i + 4];
        // SAFETY: `s` is exactly 4 writable u32s; `storeu` has no alignment requirement.
        unsafe { _mm_storeu_si128(s.as_mut_ptr().cast::<__m128i>(), v) }
    }

    #[target_feature(enable = "sse2")]
    #[inline]
    fn ramp_masks_4(rem: __m128i) -> (__m128i, __m128i, __m128i, __m128i) {
        let zero = _mm_setzero_si128();
        let minus_one = _mm_set1_epi32(-1);
        let was_zero = _mm_cmpeq_epi32(rem, zero);
        let active = _mm_andnot_si128(was_zero, minus_one);
        let new_rem = _mm_add_epi32(rem, active);
        let now_zero = _mm_cmpeq_epi32(new_rem, zero);
        let hit_target = _mm_and_si128(active, now_zero);
        let stepping = _mm_andnot_si128(now_zero, active);
        (new_rem, was_zero, hit_target, stepping)
    }

    /// SSE2 4-lane-at-a-time ramp stepper (baseline on every x86_64 CPU).
    #[target_feature(enable = "sse2")]
    pub fn ramp_sse2(t: &mut RampTile) {
        for i in (0..16).step_by(4) {
            let cur = ld(&t.current, i);
            let tgt = ld(&t.target, i);
            let stp = ld(&t.step, i);
            let rem = ld_u32(&t.remaining, i);
            let (new_rem, was_zero, hit_target, stepping) = ramp_masks_4(rem);
            let sum = _mm_add_ps(cur, stp);
            let keep = _mm_and_ps(_mm_castsi128_ps(was_zero), cur);
            let land = _mm_and_ps(_mm_castsi128_ps(hit_target), tgt);
            let adv = _mm_and_ps(_mm_castsi128_ps(stepping), sum);
            let next_cur = _mm_or_ps(keep, _mm_or_ps(land, adv));
            st(&mut t.current, i, next_cur);
            st_u32(&mut t.remaining, i, new_rem);
        }
    }

    /// AVX 8-lane float add + branchless mask select (uses SSE2 128-bit integer ops
    /// so AVX1 CPUs without AVX2 execute it cleanly).
    #[target_feature(enable = "avx")]
    pub fn ramp_avx(t: &mut RampTile) {
        for i in [0, 8] {
            let cur = ld8(&t.current, i);
            let tgt = ld8(&t.target, i);
            let stp = ld8(&t.step, i);
            let sum = _mm256_add_ps(cur, stp);

            let (nrem_lo, wz_lo, ht_lo, st_lo) = ramp_masks_4(ld_u32(&t.remaining, i));
            let (nrem_hi, wz_hi, ht_hi, st_hi) = ramp_masks_4(ld_u32(&t.remaining, i + 4));
            st_u32(&mut t.remaining, i, nrem_lo);
            st_u32(&mut t.remaining, i + 4, nrem_hi);

            let wz = _mm256_castsi256_ps(_mm256_set_m128i(wz_hi, wz_lo));
            let ht = _mm256_castsi256_ps(_mm256_set_m128i(ht_hi, ht_lo));
            let stp_m = _mm256_castsi256_ps(_mm256_set_m128i(st_hi, st_lo));

            let keep = _mm256_and_ps(wz, cur);
            let land = _mm256_and_ps(ht, tgt);
            let adv = _mm256_and_ps(stp_m, sum);
            let next_cur = _mm256_or_ps(keep, _mm256_or_ps(land, adv));
            st8(&mut t.current, i, next_cur);
        }
    }
}

#[cfg(target_arch = "aarch64")]
mod arm {
    use crate::events::RampTile;
    use crate::kernels::SvfVoiceTile;
    use crate::simd::{LaneOut, PanLanes};
    use std::arch::aarch64::*;

    #[target_feature(enable = "neon")]
    #[inline]
    fn ld(a: &[f32; 16], i: usize) -> float32x4_t {
        let s = &a[i..i + 4];
        // SAFETY: `s` is exactly 4 initialized f32s; `vld1q_f32` needs only
        // element alignment.
        unsafe { vld1q_f32(s.as_ptr()) }
    }

    #[target_feature(enable = "neon")]
    #[inline]
    fn st(a: &mut [f32; 16], i: usize, v: float32x4_t) {
        let s = &mut a[i..i + 4];
        // SAFETY: `s` is exactly 4 writable f32s; `vst1q_f32` needs only
        // element alignment.
        unsafe { vst1q_f32(s.as_mut_ptr(), v) }
    }

    #[target_feature(enable = "neon")]
    #[inline]
    fn ld_u32(a: &[u32; 16], i: usize) -> uint32x4_t {
        let s = &a[i..i + 4];
        // SAFETY: `s` is exactly 4 initialized u32s.
        unsafe { vld1q_u32(s.as_ptr()) }
    }

    #[target_feature(enable = "neon")]
    #[inline]
    fn st_u32(a: &mut [u32; 16], i: usize, v: uint32x4_t) {
        let s = &mut a[i..i + 4];
        // SAFETY: `s` is exactly 4 writable u32s.
        unsafe { vst1q_u32(s.as_mut_ptr(), v) }
    }

    /// Advanced SIMD is part of the AArch64 baseline.
    #[target_feature(enable = "neon")]
    pub fn tick_neon(t: &mut SvfVoiceTile, pan: &PanLanes, v0: f32, out: &mut LaneOut) {
        let one = vdupq_n_f32(1.0);
        let two = vdupq_n_f32(2.0);
        let x = vdupq_n_f32(v0);
        for i in (0..16).step_by(4) {
            let g = ld(&t.g_coeff, i);
            let k = ld(&t.k_damping, i);
            let ic1 = ld(&t.ic1eq, i);
            let ic2 = ld(&t.ic2eq, i);
            // vmulq/vaddq are separate (unfused) operations; vdivq is the
            // correctly rounded IEEE division.
            let a1 = vdivq_f32(one, vaddq_f32(one, vmulq_f32(g, vaddq_f32(g, k))));
            let a2 = vmulq_f32(g, a1);
            let a3 = vmulq_f32(g, a2);
            let v3 = vsubq_f32(x, ic2);
            let v1 = vaddq_f32(vmulq_f32(a1, ic1), vmulq_f32(a2, v3));
            let v2 = vaddq_f32(vaddq_f32(ic2, vmulq_f32(a2, ic1)), vmulq_f32(a3, v3));
            st(&mut t.ic1eq, i, vsubq_f32(vmulq_f32(two, v1), ic1));
            st(&mut t.ic2eq, i, vsubq_f32(vmulq_f32(two, v2), ic2));
            let y = vmulq_f32(ld(&t.gain, i), v2);
            st(&mut out.left, i, vmulq_f32(y, ld(&pan.left, i)));
            st(&mut out.right, i, vmulq_f32(y, ld(&pan.right, i)));
        }
    }

    /// Advanced SIMD 4-lane ramp stepper, bit-identical to scalar `ParamRamp::next_value`.
    #[target_feature(enable = "neon")]
    pub fn ramp_neon(t: &mut RampTile) {
        let zero = vdupq_n_u32(0);
        for i in (0..16).step_by(4) {
            let cur = ld(&t.current, i);
            let tgt = ld(&t.target, i);
            let stp = ld(&t.step, i);
            let rem = ld_u32(&t.remaining, i);

            let was_zero = vceqq_u32(rem, zero);
            let active = vmvnq_u32(was_zero);
            let new_rem = vaddq_u32(rem, active);
            let now_zero = vceqq_u32(new_rem, zero);
            let hit_target = vandq_u32(active, now_zero);

            let sum = vaddq_f32(cur, stp);
            let active_val = vbslq_f32(hit_target, tgt, sum);
            let next_cur = vbslq_f32(was_zero, cur, active_val);

            st(&mut t.current, i, next_cur);
            st_u32(&mut t.remaining, i, new_rem);
        }
    }
}
