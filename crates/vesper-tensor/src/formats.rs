//! Q4_K, MXFP4 and FP8 (E4M3 / E5M2) element and block formats.
//!
//! * **Q4_K** is GGML's 256-element super-block of 144 bytes: binary16 `d`,
//!   binary16 `dmin`, 12 bytes packing eight 6-bit sub-block scales and eight
//!   6-bit sub-block minimums, then 128 bytes of 4-bit quants. Sub-block
//!   `2j` (elements `64j..64j+32`) uses the low nibbles of quant bytes
//!   `32j..32j+32` and sub-block `2j+1` their high nibbles. Element value:
//!   `(d * sc) * q - (dmin * m)`, exactly GGML's `dequantize_row_q4_K`.
//! * **MXFP4** is the OCP Microscaling FP4 format in GGML's 17-byte block: an
//!   E8M0 shared exponent `e` then 16 bytes of E2M1 codes, element `j` in the
//!   low nibble of byte `j` and element `j + 16` in its high nibble. Element
//!   value: `e2m1(code) * 2^(e - 127)`. GGML computes this as a doubled E2M1
//!   table times `2^(e - 128)`, which is the same number. `e = 0xFF` is the
//!   OCP NaN encoding and is rejected.
//! * **FP8** follows the OCP 8-bit floating point specification: E4M3 is the
//!   `FN` variant (bias 7, no infinities, `S.1111.111` is NaN, largest finite
//!   448) and E5M2 is IEEE-like (bias 15, infinities and NaNs). Weight
//!   matrices reject NaN and infinite codes.
//!
//! The Q4_K quantizer is a transliteration of llama.cpp's
//! `quantize_row_q4_K_ref` and `make_qkx2_quants` ([`quantize_q4_k`]) and
//! produces llama.cpp's bytes. The MXFP4 quantizer follows GGML / gguf-py's
//! rule with an exact exponent.
use crate::Error;

pub const QK_K: usize = 256;
pub const Q4_K_BYTES: usize = 144;
pub const MXFP4_BLOCK: usize = 32;
pub const MXFP4_BYTES: usize = 17;
/// The number of 8-bit codes, the length of each FP8 decode table.
const FP8_CODES: usize = 1 << u8::BITS;

pub fn q4_k_scale_min(j: usize, scales: &[u8]) -> (u8, u8) {
    crate::port::must(crate::port::binding::q4_k_scale_min(j as u64, scales))
}

pub fn dequantize_q4_k_block(block: &[u8], out: &mut [f32]) {
    crate::port::must(crate::port::binding::dequantize_q4_k_block(
        block,
        crate::port::bits_mut(out),
    ));
}

pub fn check_q4_k_block(block: &[u8]) -> Result<(), Error> {
    if crate::port::must(crate::port::binding::check_q4_k_block(block)) {
        Ok(())
    } else {
        Err(Error::NonFinite)
    }
}

pub fn nearest_int(v: f32) -> i32 {
    crate::port::must(crate::port::binding::nearest_int(v.to_bits()))
}

#[allow(clippy::too_many_arguments)]
pub fn make_qkx2_quants(
    nmax: i32,
    x: &[f32],
    weights: &[f32],
    l: &mut [u8],
    laux: &mut [u8],
    rmin: f32,
    rdelta: f32,
    nstep: i32,
    use_mad: bool,
) -> (f32, f32) {
    let (scale, min) = crate::port::must(crate::port::binding::make_qkx2_quants(
        nmax,
        crate::port::bits(x),
        crate::port::bits(weights),
        l,
        laux,
        rmin.to_bits(),
        rdelta.to_bits(),
        nstep,
        use_mad,
    ));
    (f32::from_bits(scale), f32::from_bits(min))
}

pub fn quantize_q4_k(data: &[f32], cols: usize) -> Result<Vec<u8>, Error> {
    crate::port::check(
        crate::port::binding::quantize_q4_k(crate::port::bits(data), cols as u64),
        |fault| match fault {
            crate::port::Fault::Shape => Error::Shape("quantized rows need whole blocks"),
            crate::port::Fault::NonFinite => Error::NonFinite,
            _ => Error::Limit("Q4_K scale exceeds binary16"),
        },
    )
}

pub fn quantize_q4_k_block(x: &[f32; QK_K]) -> [u8; Q4_K_BYTES] {
    let bytes = crate::port::must(crate::port::binding::quantize_q4_k_block(
        crate::port::bits(x),
    ));
    let mut block = [0u8; Q4_K_BYTES];
    block.copy_from_slice(&bytes);
    block
}

/// E2M1 code values, doubled (GGML `kvalues_mxfp4`).
pub const E2M1_DOUBLED: [i8; 16] = [0, 1, 2, 3, 4, 6, 8, 12, 0, -1, -2, -3, -4, -6, -8, -12];

pub fn e8m0_half(e: u8) -> f32 {
    f32::from_bits(crate::port::must(crate::port::binding::e8m0_half(e)))
}

pub fn check_mxfp4_block(block: &[u8]) -> Result<(), Error> {
    if crate::port::must(crate::port::binding::check_mxfp4_block(block)) {
        Ok(())
    } else {
        Err(Error::NonFinite)
    }
}

pub fn dequantize_mxfp4_block(block: &[u8], out: &mut [f32]) {
    crate::port::must(crate::port::binding::dequantize_mxfp4_block(
        block,
        crate::port::bits_mut(out),
    ));
}

pub fn quantize_mxfp4(data: &[f32], cols: usize) -> Result<Vec<u8>, Error> {
    crate::port::check(
        crate::port::binding::quantize_mxfp4(crate::port::bits(data), cols as u64),
        |fault| match fault {
            crate::port::Fault::Shape => Error::Shape("quantized rows need whole blocks"),
            _ => Error::NonFinite,
        },
    )
}

/// An OCP FP8 encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Fp8 {
    /// E4M3FN: bias 7, no infinities, largest finite 448.
    E4M3,
    /// E5M2: bias 15, IEEE infinities and NaNs, largest finite 57344.
    E5M2,
}
impl Fp8 {
    pub const fn max_finite(self) -> f32 {
        match self {
            Self::E4M3 => 448.0,
            Self::E5M2 => 57_344.0,
        }
    }
    /// Decodes one code; NaN codes give NaN and E5M2 infinity codes give
    /// infinities. Table lookup (built once, statically, from
    /// [`Fp8::decode_exact`]).
    #[inline]
    pub fn decode(self, code: u8) -> f32 {
        static E4M3: std::sync::OnceLock<[f32; FP8_CODES]> = std::sync::OnceLock::new();
        static E5M2: std::sync::OnceLock<[f32; FP8_CODES]> = std::sync::OnceLock::new();
        let table = match self {
            Self::E4M3 => &E4M3,
            Self::E5M2 => &E5M2,
        };
        table.get_or_init(|| std::array::from_fn(|c| self.decode_exact(c as u8)))[usize::from(code)]
    }
    pub fn decode_exact(self, code: u8) -> f32 {
        f32::from_bits(crate::port::must(crate::port::binding::fp8_decode(
            self == Self::E5M2,
            code,
        )))
    }
    /// Whether `code` is a finite value.
    pub fn is_finite_code(self, code: u8) -> bool {
        self.decode(code).is_finite()
    }
    pub fn encode_saturating(self, value: f32) -> u8 {
        crate::port::must(crate::port::binding::fp8_encode(
            self == Self::E5M2,
            value.to_bits(),
        ))
    }
}

pub fn quantize_fp8(data: &[f32], format: Fp8) -> Result<(Vec<u8>, f32), Error> {
    let e5m2 = format == Fp8::E5M2;
    let scale = crate::port::check(
        crate::port::binding::fp8_scale(crate::port::bits(data), e5m2),
        |_| Error::NonFinite,
    )?;
    let codes = crate::port::must(crate::port::binding::fp8_codes(
        crate::port::bits(data),
        e5m2,
        scale,
    ));
    Ok((codes, f32::from_bits(scale)))
}
