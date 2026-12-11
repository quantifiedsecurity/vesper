//! Branchless 30-bit 3D Morton (Z-order) codes, 10 bits per axis (§36.4).
//!
//! Bit `3i` of a code is bit `i` of `x`, bit `3i + 1` is bit `i` of `y` and
//! bit `3i + 2` is bit `i` of `z`. [`spec_encode`] is the bit-by-bit
//! specification that `lean/KineticColoring.lean` models; [`encode`] is
//! tested against it.

/// Largest coordinate an axis can carry (`2^10 - 1`).
pub const AXIS_MAX: u16 = 1023;
/// Mask of the 30 bits a code can use.
pub const CODE_MASK: u32 = (1 << 30) - 1;

// The masks `arch` needs: an axis value, and bit 3i set for i < 10.
#[cfg(target_arch = "x86_64")]
const AXIS_MASK: u32 = AXIS_MAX as u32;
#[cfg(target_arch = "x86_64")]
const SPREAD_MASK_2: u32 = 0x0924_9249;

/// Typed rejection of out-of-range Morton inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MortonError {
    /// A coordinate does not fit in 10 bits.
    AxisOutOfRange { axis: u8, value: u16 },
    /// A code uses bits above bit 29.
    CodeOutOfRange(u32),
}

impl std::fmt::Display for MortonError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::AxisOutOfRange { axis, value } => {
                write!(f, "Morton axis {axis} value {value} exceeds 10 bits")
            }
            Self::CodeOutOfRange(code) => write!(f, "Morton code {code:#x} exceeds 30 bits"),
        }
    }
}

impl std::error::Error for MortonError {}

// The port-backed build calls the Vesper port (vesper/src/morton.ves, by
// lookup tables); the seed build calls the frozen magic-bits engine in
// seed/src/engine/morton.rs.

/// Bit of a packed port result that marks a failure.
#[cfg(vesper_port)]
const PORT_FAILURE_BIT: u32 = u64::BITS - 1;
/// Bits per axis in a packed port word (`x | y << 10 | z << 20`).
#[cfg(vesper_port)]
const PORT_AXIS_BITS: u64 = 10;
/// Shift of the failing axis index in a packed encode failure (its value is
/// in the low 16 bits).
#[cfg(vesper_port)]
const PORT_FAILED_AXIS_SHIFT: u32 = u16::BITS;

/// Spread the low 10 bits of `v` so bit `i` lands at bit `3i`.
#[cfg(vesper_port)]
#[inline]
pub fn spread(v: u32) -> u32 {
    crate::port::morton_spread(v)
}

/// Rust build of [`spread`].
#[cfg(not(vesper_port))]
#[inline]
pub const fn spread(v: u32) -> u32 {
    crate::engine::morton::spread(v)
}

/// Inverse of [`spread`]: gather bits `0, 3, 6, ...` into the low 10 bits.
#[cfg(vesper_port)]
#[inline]
pub fn compact(v: u32) -> u32 {
    crate::port::morton_compact(v)
}

/// Rust build of [`compact`].
#[cfg(not(vesper_port))]
#[inline]
pub const fn compact(v: u32) -> u32 {
    crate::engine::morton::compact(v)
}

/// Branchless encode of three coordinates that are already known to be in
/// range; higher bits are masked off, never carried into other axes.
#[cfg(vesper_port)]
#[inline]
pub fn encode_masked(x: u16, y: u16, z: u16) -> u32 {
    crate::port::morton_encode_masked(x, y, z)
}

/// Rust build of [`encode_masked`].
#[cfg(not(vesper_port))]
#[inline]
pub const fn encode_masked(x: u16, y: u16, z: u16) -> u32 {
    crate::engine::morton::encode_masked(x, y, z)
}

/// Encode with range checking.
pub fn encode(x: u16, y: u16, z: u16) -> Result<u32, MortonError> {
    #[cfg(vesper_port)]
    {
        // The packed export: the code, or bit 63 with the axis and value.
        let word = crate::port::morton_encode_packed(x, y, z);
        if word >> PORT_FAILURE_BIT == 0 {
            Ok(word as u32)
        } else {
            Err(MortonError::AxisOutOfRange {
                axis: (word >> PORT_FAILED_AXIS_SHIFT) as u8,
                value: word as u16,
            })
        }
    }
    #[cfg(not(vesper_port))]
    {
        crate::engine::morton::encode(x, y, z)
    }
}

/// The axes of a packed decode, `x | y << 10 | z << 20`.
#[cfg(vesper_port)]
#[inline]
fn unpack(word: u64) -> (u16, u16, u16) {
    let axis = |shift: u64| ((word >> shift) & u64::from(AXIS_MAX)) as u16;
    (axis(0), axis(PORT_AXIS_BITS), axis(2 * PORT_AXIS_BITS))
}

/// Branchless decode of the low 30 bits.
#[cfg(vesper_port)]
#[inline]
pub fn decode_masked(code: u32) -> (u16, u16, u16) {
    unpack(u64::from(crate::port::morton_decode_masked_packed(code)))
}

/// Rust build of [`decode_masked`].
#[cfg(not(vesper_port))]
#[inline]
pub const fn decode_masked(code: u32) -> (u16, u16, u16) {
    crate::engine::morton::decode_masked(code)
}

/// Decode with range checking.
pub fn decode(code: u32) -> Result<(u16, u16, u16), MortonError> {
    #[cfg(vesper_port)]
    {
        // The packed export: x | y << 10 | z << 20, or bit 63.
        let word = crate::port::morton_decode_packed(code);
        if word >> PORT_FAILURE_BIT == 0 {
            Ok(unpack(word))
        } else {
            Err(MortonError::CodeOutOfRange(code))
        }
    }
    #[cfg(not(vesper_port))]
    {
        crate::engine::morton::decode(code)
    }
}

/// Bit-by-bit specification (the Lean model's `interleave`).
pub fn spec_encode(x: u16, y: u16, z: u16) -> u32 {
    let mut code = 0u32;
    for i in 0..10 {
        code |= ((u32::from(x) >> i) & 1) << (3 * i);
        code |= ((u32::from(y) >> i) & 1) << (3 * i + 1);
        code |= ((u32::from(z) >> i) & 1) << (3 * i + 2);
    }
    code
}

/// Encode using BMI2 `pdep` when the running CPU has it, else the scalar path.
/// Both give the same result for every input (tested).
pub fn encode_fast(x: u16, y: u16, z: u16) -> Result<u32, MortonError> {
    encode(x, y, z)?;
    #[cfg(target_arch = "x86_64")]
    if arch::bmi2_available() {
        return Ok(arch::encode_bmi2(x, y, z));
    }
    Ok(encode_masked(x, y, z))
}

/// Decode using BMI2 `pext` when available, else the scalar path.
pub fn decode_fast(code: u32) -> Result<(u16, u16, u16), MortonError> {
    decode(code)?;
    #[cfg(target_arch = "x86_64")]
    if arch::bmi2_available() {
        return Ok(arch::decode_bmi2(code));
    }
    Ok(decode_masked(code))
}

/// The only module in this crate that uses `unsafe` (allowed by the wave-five
/// contracts for lane 10: optional `std::arch` SIMD). Each intrinsic call is
/// guarded by runtime detection of the BMI2 feature it requires.
#[cfg(target_arch = "x86_64")]
#[allow(unsafe_code)]
pub mod arch {
    use std::arch::x86_64::{_pdep_u32, _pext_u32};

    use super::{AXIS_MASK, SPREAD_MASK_2 as X_MASK};

    /// Whether the running CPU supports BMI2.
    pub fn bmi2_available() -> bool {
        std::arch::is_x86_feature_detected!("bmi2")
    }

    #[target_feature(enable = "bmi2")]
    fn encode_impl(x: u16, y: u16, z: u16) -> u32 {
        _pdep_u32(u32::from(x) & AXIS_MASK, X_MASK)
            | _pdep_u32(u32::from(y) & AXIS_MASK, X_MASK << 1)
            | _pdep_u32(u32::from(z) & AXIS_MASK, X_MASK << 2)
    }

    #[target_feature(enable = "bmi2")]
    fn decode_impl(code: u32) -> (u16, u16, u16) {
        (
            _pext_u32(code, X_MASK) as u16,
            _pext_u32(code, X_MASK << 1) as u16,
            _pext_u32(code, X_MASK << 2) as u16,
        )
    }

    /// `pdep` encode; panics if BMI2 is unavailable (never executes the
    /// instruction on a CPU without it).
    pub fn encode_bmi2(x: u16, y: u16, z: u16) -> u32 {
        assert!(bmi2_available(), "BMI2 unavailable");
        // SAFETY: the assertion above established that the CPU supports
        // BMI2, the only target feature `encode_impl` enables.
        unsafe { encode_impl(x, y, z) }
    }

    /// `pext` decode of the low 30 bits; panics if BMI2 is unavailable.
    pub fn decode_bmi2(code: u32) -> (u16, u16, u16) {
        assert!(bmi2_available(), "BMI2 unavailable");
        // SAFETY: as in `encode_bmi2`.
        unsafe { decode_impl(code) }
    }
}
