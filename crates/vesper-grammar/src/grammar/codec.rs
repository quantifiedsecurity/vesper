//! Bounded logical values for one validated acyclic grammar. Decoding borrows
//! blob payloads; encoding derives bytes from values and rules, not an input
//! transcript. Rust may still drop values: this is not source linearity or a
//! refinement proof. Logical metadata/work bounds exclude allocator bookkeeping
//! and caller-owned values/rules.
use super::Grammar;
use crate::Result;
use crate::port;

#[derive(Debug, PartialEq, Eq)]
pub enum Value<'a> {
    Unit,
    Number(u64),
    Bytes(&'a [u8]),
    Sequence(Vec<Value<'a>>),
    Choice { branch: u16, value: Box<Value<'a>> },
    Frame(Box<Value<'a>>),
    Repeat(Vec<Value<'a>>),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodecLimits {
    pub max_values: usize,
    pub max_metadata_bytes: usize,
    /// Encoder-only wire-size bound. Decode uses the grammar's input bound.
    pub max_output_bytes: usize,
    pub max_depth: usize,
    pub max_work: usize,
}
impl Default for CodecLimits {
    fn default() -> Self {
        Self {
            max_values: 4096,
            max_metadata_bytes: 512 * 1024,
            max_output_bytes: 1024 * 1024,
            max_depth: 32,
            max_work: 8 * 1024 * 1024,
        }
    }
}
impl CodecLimits {
    pub const HARD: Self = Self {
        max_values: 16384,
        max_metadata_bytes: 4 * 1024 * 1024,
        max_output_bytes: 4 * 1024 * 1024,
        max_depth: 64,
        max_work: 64 * 1024 * 1024,
    };
    pub fn validate(self) -> Result<()> {
        port::vesper::cd_validate_limits(&port::codec_limits(self)).map_err(port::error)
    }
}

/// Decode real bytes into logical values. No Capture vector is allocated, so
/// max_capture_bytes is not consumed: max_events bounds visits and the codec's
/// metadata cap bounds the actual value vectors/boxes instead. max_output_bytes
/// is encoder-only. A successfully decoded value may need larger output/work/
/// storage budgets for serialization; there is no unconditional same-budget
/// roundtrip guarantee.
pub fn decode_exact<'a>(
    grammar: &Grammar<'_>,
    input: &'a [u8],
    limits: CodecLimits,
) -> Result<Value<'a>> {
    let (flat, lits, meta, root) = grammar.port_parts();
    let words = port::vesper::cd_decode_exact(
        flat,
        lits,
        meta,
        root,
        &grammar.port_limits(),
        &port::codec_limits(limits),
        input,
    )
    .map_err(port::error)?;
    Ok(port::codec_value(&words, &mut 0, input))
}

/// The Rust size of one plan write, which the encoder's metadata budget
/// counts (the port charges the same).
pub(crate) const WRITE_SIZE: usize = size_of::<Write<'_>>();
#[allow(dead_code)] // only its size is used
#[derive(Clone, Copy)]
enum Write<'a> {
    Byte(u8),
    Number(u64, usize),
    U24(u32),
    Bytes(&'a [u8]),
}

/// Measure canonical bytes from semantic values. This validates the complete
/// shape and all grammar/output/plan bounds without creating an output buffer.
pub fn encoded_len(grammar: &Grammar<'_>, value: &Value<'_>, limits: CodecLimits) -> Result<usize> {
    let (flat, _, _, root) = grammar.port_parts();
    let (values, _) = port::flatten_codec_value(
        value,
        limits.max_values.min(CodecLimits::HARD.max_values) + 1,
        false,
    );
    let n = port::vesper::cd_encoded_len(
        flat,
        root,
        &grammar.port_limits(),
        &port::codec_limits(limits),
        &values,
    )
    .map_err(port::error)?;
    Ok(n as usize)
}

/// Every returned failure preserves the whole caller output. Successful writes
/// preserve its suffix. Plan/scratch storage and all copying work are prepaid;
/// physical allocator behavior/RSS are not certified by these logical caps.
pub fn encode_into(
    grammar: &Grammar<'_>,
    value: &Value<'_>,
    output: &mut [u8],
    limits: CodecLimits,
) -> Result<usize> {
    let (flat, lits, _, root) = grammar.port_parts();
    let (values, arena) = port::flatten_codec_value(
        value,
        limits.max_values.min(CodecLimits::HARD.max_values) + 1,
        true,
    );
    let n = port::vesper::cd_encode_into(
        flat,
        lits,
        root,
        &grammar.port_limits(),
        &port::codec_limits(limits),
        &values,
        &arena,
        output,
    )
    .map_err(port::error)?;
    Ok(n as usize)
}
