//! Scalar, non-delta StreamVByte u32 codec: ceil(count/4) control bytes first,
//! then little-endian data. Two-bit tags select lengths 1,2,3,4 in lane order.
//! The value count is out-of-band, as in the original raw StreamVByte format.
//! No unsafe loads, input padding, heap storage, SIMD or speed claim is used.
use crate::binary::{Error, ErrorKind, Result, add, bound, mul, work};

#[derive(Clone, Copy, Debug)]
pub struct Limits {
    pub max_values: usize,
    pub max_bytes: usize,
    /// Covers control inspection, value inspection and both data passes.
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_values: 262_144,
            max_bytes: 2 * 1024 * 1024,
            max_work: 8 * 1024 * 1024,
        }
    }
}

/// Checked maximum, including controls. Usable without allocating an input.
pub fn max_encoded_size(count: usize) -> Result<usize> {
    crate::port::svb_max_size(count)
}
fn controls(count: usize) -> Result<usize> {
    add(count / 4, usize::from(!count.is_multiple_of(4)))
}
fn width(value: u32) -> usize {
    ((32 - value.leading_zeros()).max(1) as usize).div_ceil(8)
}

/// Exact encoded length with resource checks, without writing or allocating.
pub fn encoded_size(values: &[u32], limits: Limits) -> Result<usize> {
    crate::port::svb_size(values, limits)
}

/// Every capacity/resource failure preserves the complete caller buffer.
/// Successful writes touch exactly the returned prefix.
pub fn encode_into(values: &[u32], output: &mut [u8], limits: Limits) -> Result<usize> {
    crate::port::svb_encode(values, output, limits)
}

/// Validates exact frame length and all control-selected data sizes before
/// writing any values. Unused tail control bits are ignored (not additional
/// values), and non-minimal widths are accepted for raw-format interoperability.
/// Extra data bytes are rejected; count is explicitly supplied by the caller.
pub fn decode_into(
    input: &[u8],
    count: usize,
    output: &mut [u32],
    limits: Limits,
) -> Result<usize> {
    crate::port::svb_decode(input, count, output, limits)
}
