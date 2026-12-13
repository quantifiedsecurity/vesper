//! Bridge between the Rust `vesper-ignis-shader` API and the Vesper port in `vesper/src/lib.ves`.

use crate::{Error, WireRecord};

#[rustfmt::skip]
#[allow(dead_code, clippy::all)]
#[path = "../port/binding.rs"]
mod binding;

const REQ_OK: u64 = 0;
const REQ_BAD_SOURCE: u64 = 1;
const REQ_BAD_ENTRY_COUNT: u64 = 2;

const STAGE_COMPUTE: u64 = 1;
const STAGE_VERTEX: u64 = 2;
const STAGE_FRAGMENT: u64 = 3;
const STAGE_MESH: u64 = 4;
const STAGE_AMPLIFICATION: u64 = 5;
const STAGE_RAYGEN: u64 = 6;
const STAGE_CLOSEST_HIT: u64 = 7;
const STAGE_ANY_HIT: u64 = 8;
const STAGE_MISS: u64 = 9;
const STAGE_INTERSECTION: u64 = 10;
const STAGE_CALLABLE: u64 = 11;

const ERR_MISALIGNED: u64 = 100;
const ERR_VERSION: u64 = 101;
const ERR_INST_LEN: u64 = 102;
const ERR_ENTRY_POINT: u64 = 103;
const ERR_UNSUPPORTED_STAGE: u64 = 104;
const ERR_DUPLICATE_ENTRY: u64 = 105;

const FRAME_OK: u64 = 0;
const FRAME_BAD_MAGIC: u64 = 1;
const FRAME_TRUNCATED: u64 = 2;
const FRAME_EMPTY: u64 = 3;

pub(crate) fn validate_request(source: &str, entries: &[&str]) -> Result<(), Error> {
    let mut packed = Vec::new();
    for entry in entries {
        let len = u32::try_from(entry.len())
            .map_err(|_| Error::Request("invalid or repeated shader entry"))?;
        packed.extend_from_slice(&len.to_le_bytes());
        packed.extend_from_slice(entry.as_bytes());
    }
    match binding::validate_request(source.as_bytes(), &packed, entries.len() as u64) {
        REQ_OK => Ok(()),
        REQ_BAD_SOURCE => Err(Error::Request("invalid shader source size or embedded NUL")),
        REQ_BAD_ENTRY_COUNT => Err(Error::Request("invalid shader entry count")),
        _ => Err(Error::Request("invalid or repeated shader entry")),
    }
}

pub(crate) fn check_spirv(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
    match binding::check_spirv(bytes, entry.as_bytes()) {
        STAGE_COMPUTE => Ok("compute"),
        STAGE_VERTEX => Ok("vertex"),
        STAGE_FRAGMENT => Ok("fragment"),
        STAGE_MESH => Ok("mesh"),
        STAGE_AMPLIFICATION => Ok("amplification"),
        STAGE_RAYGEN => Ok("raygeneration"),
        STAGE_CLOSEST_HIT => Ok("closesthit"),
        STAGE_ANY_HIT => Ok("anyhit"),
        STAGE_MISS => Ok("miss"),
        STAGE_INTERSECTION => Ok("intersection"),
        STAGE_CALLABLE => Ok("callable"),
        ERR_MISALIGNED => Err(Error::Artifact("misaligned SPIR-V")),
        ERR_VERSION => Err(Error::Artifact("expected SPIR-V 1.6")),
        ERR_INST_LEN => Err(Error::Artifact("invalid SPIR-V instruction length")),
        ERR_ENTRY_POINT => Err(Error::Artifact("invalid OpEntryPoint")),
        ERR_UNSUPPORTED_STAGE => Err(Error::Artifact("unsupported SPIR-V stage")),
        ERR_DUPLICATE_ENTRY => Err(Error::Artifact("duplicate SPIR-V entry")),
        _ => Err(Error::Artifact("missing SPIR-V entry")),
    }
}

pub(crate) fn check_bundle_framing(
    data: &[u8],
    target_count: usize,
    entry_count: usize,
) -> Result<(), Error> {
    match binding::check_bundle_framing(data, target_count as u64, entry_count as u64) {
        FRAME_OK => Ok(()),
        FRAME_BAD_MAGIC => Err(Error::Artifact("unknown Slang protocol")),
        FRAME_TRUNCATED => Err(Error::Artifact("truncated Slang artifact")),
        FRAME_EMPTY => Err(Error::Artifact("empty Slang artifact")),
        _ => Err(Error::Artifact("trailing Slang bytes")),
    }
}

pub(crate) fn verify_wire_record(reflection_json: &[u8], expected: &WireRecord<'_>) -> bool {
    let mut fields_packed = Vec::new();
    for field in expected.fields {
        fields_packed.extend_from_slice(&field.offset.to_le_bytes());
        fields_packed.extend_from_slice(&field.bytes.to_le_bytes());
        fields_packed.extend_from_slice(&field.lanes.to_le_bytes());
        let Ok(name_len) = u32::try_from(field.name.len()) else {
            return false;
        };
        fields_packed.extend_from_slice(&name_len.to_le_bytes());
        fields_packed.extend_from_slice(field.name.as_bytes());
        let Ok(scalar_len) = u32::try_from(field.scalar.len()) else {
            return false;
        };
        fields_packed.extend_from_slice(&scalar_len.to_le_bytes());
        fields_packed.extend_from_slice(field.scalar.as_bytes());
    }
    binding::verify_wire_record(
        reflection_json,
        expected.parameter.as_bytes(),
        u64::from(expected.size),
        &fields_packed,
        expected.fields.len() as u64,
    )
}
