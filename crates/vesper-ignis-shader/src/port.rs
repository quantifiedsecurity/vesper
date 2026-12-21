//! Bridge between the Rust `vesper-ignis-shader` API and the Vesper library in `vesper/src`.

use crate::artifact::{Target, WireRecord};
use crate::{Error, Targets};

#[rustfmt::skip]
#[allow(dead_code, clippy::all)]
#[path = "../port/binding.rs"]
pub(crate) mod binding;

pub(crate) use binding::{
    SELECT_PORTABLE, SELECT_VULKAN, SELECT_VULKAN_HEAP, bundle_key, cache_checksum,
    cache_entry_valid, cache_file_name, guest_identity, request_key, selection_argument,
};

/// Bytes of the checksum at the head of a cache file.
pub(crate) const CACHE_HEADER: usize = binding::CACHE_HEADER as usize;

/// The bytes of a status or length word in a decoded frame.
const FRAME_WORD: usize = size_of::<u32>();

/// One target of a decoded bundle.
#[derive(Debug)]
pub(crate) struct Decoded {
    pub target: Target,
    pub reflection: Vec<u8>,
    pub code: Vec<Vec<u8>>,
}

fn entry_error() -> Error {
    Error::Request("invalid or repeated shader entry")
}

/// Whether the entry list is within the library's count and name-length
/// limits, so that packing it allocates a bounded buffer.
fn entries_in_bounds(entries: &[&str]) -> bool {
    entries.len() <= binding::MAX_ENTRIES as usize
        && entries
            .iter()
            .all(|entry| entry.len() <= binding::MAX_ENTRY as usize)
}

/// The entry names as the Vesper library reads them: each behind a
/// four-byte little-endian length. The caller has checked the bounds.
fn pack_entries(entries: &[&str]) -> Vec<u8> {
    let mut packed = Vec::new();
    for entry in entries {
        let len = entry.len() as u32;
        packed.extend_from_slice(&len.to_le_bytes());
        packed.extend_from_slice(entry.as_bytes());
    }
    packed
}

/// Check a request and return its packed entry names. A list outside the
/// limits is answered without packing it, so the source is still checked
/// first.
pub(crate) fn validate_request(source: &str, entries: &[&str]) -> Result<Vec<u8>, Error> {
    let in_bounds = entries_in_bounds(entries);
    let packed = if in_bounds {
        pack_entries(entries)
    } else {
        Vec::new()
    };
    let status = binding::validate_request(source.as_bytes(), &packed, entries.len() as u64);
    match status {
        binding::REQ_BAD_SOURCE => {
            Err(Error::Request("invalid shader source size or embedded NUL"))
        }
        _ if entries.len() > binding::MAX_ENTRIES as usize => {
            Err(Error::Request("invalid shader entry count"))
        }
        _ if !in_bounds => Err(entry_error()),
        binding::REQ_OK => Ok(packed),
        binding::REQ_BAD_ENTRY_COUNT => Err(Error::Request("invalid shader entry count")),
        _ => Err(entry_error()),
    }
}

/// The stage name the Vesper library reports for a stage code.
#[cfg(test)]
fn stage_name(code: u64) -> Option<&'static str> {
    Some(match code {
        binding::STAGE_COMPUTE => "compute",
        binding::STAGE_VERTEX => "vertex",
        binding::STAGE_FRAGMENT => "fragment",
        binding::STAGE_MESH => "mesh",
        binding::STAGE_AMPLIFICATION => "amplification",
        binding::STAGE_RAYGEN => "raygeneration",
        binding::STAGE_CLOSEST_HIT => "closesthit",
        binding::STAGE_ANY_HIT => "anyhit",
        binding::STAGE_MISS => "miss",
        binding::STAGE_INTERSECTION => "intersection",
        binding::STAGE_CALLABLE => "callable",
        _ => return None,
    })
}

/// The error a failed SPIR-V check reports.
fn spirv_error(code: u64) -> Error {
    Error::Artifact(match code {
        binding::ERR_MISALIGNED => "misaligned SPIR-V",
        binding::ERR_VERSION => "expected SPIR-V 1.6",
        binding::ERR_INST_LEN => "invalid SPIR-V instruction length",
        binding::ERR_ENTRY_POINT => "invalid OpEntryPoint",
        binding::ERR_UNSUPPORTED_STAGE => "unsupported SPIR-V stage",
        binding::ERR_DUPLICATE_ENTRY => "duplicate SPIR-V entry",
        _ => "missing SPIR-V entry",
    })
}

#[cfg(test)]
pub(crate) fn check_spirv(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
    let code = binding::check_spirv(bytes, entry.as_bytes());
    stage_name(code).ok_or_else(|| spirv_error(code))
}

/// The error a failed assembly reports for a status word of the frame.
fn decode_error(status: u64) -> Error {
    match status {
        binding::DECODE_SELECTION => Error::Request("invalid target selection"),
        binding::DECODE_PROTOCOL => Error::Artifact("unknown Slang protocol"),
        binding::DECODE_TRUNCATED => Error::Artifact("truncated Slang artifact"),
        binding::DECODE_EMPTY => Error::Artifact("empty Slang artifact"),
        binding::DECODE_REFLECTION => Error::Artifact("invalid Slang reflection"),
        binding::DECODE_ENTRY_COUNT => Error::Artifact("wrong shader entry count"),
        binding::DECODE_ENTRY_NAME => Error::Artifact("unexpected shader entry"),
        binding::DECODE_SOURCE => Error::Artifact("invalid cross-target source"),
        binding::DECODE_STAGE => Error::Artifact("shader stage mismatch"),
        binding::DECODE_TRAILING => Error::Artifact("trailing Slang bytes"),
        other => spirv_error(other),
    }
}

/// A cursor over the frame `decode_bundle` returns.
struct Frame<'a>(&'a [u8]);

impl<'a> Frame<'a> {
    fn take(&mut self, len: usize) -> Result<&'a [u8], Error> {
        let (head, rest) = self
            .0
            .split_at_checked(len)
            .ok_or(Error::Artifact("truncated Slang artifact"))?;
        self.0 = rest;
        Ok(head)
    }

    fn word(&mut self) -> Result<u64, Error> {
        let bytes = self.take(FRAME_WORD)?;
        Ok(u64::from(u32::from_le_bytes(bytes.try_into().map_err(
            |_| Error::Artifact("truncated Slang artifact"),
        )?)))
    }

    fn blob(&mut self) -> Result<Vec<u8>, Error> {
        let len = self.word()? as usize;
        Ok(self.take(len)?.to_vec())
    }
}

/// Assemble the bundle of one Slang run in the Vesper library.
pub(crate) fn decode_bundle(
    data: &[u8],
    entries: &[&str],
    selection: Targets,
) -> Result<Vec<Decoded>, Error> {
    let packed = pack_entries(entries);
    let frame = binding::decode_bundle(data, &packed, entries.len() as u64, selection.selection());
    let mut frame = Frame(&frame);
    let status = frame.word()?;
    if status != binding::DECODE_OK {
        return Err(decode_error(status));
    }
    let mut decoded = Vec::new();
    for _ in 0..frame.word()? {
        let target = match frame.word()? {
            binding::TARGET_SPIRV => Target::Spirv,
            binding::TARGET_HLSL => Target::Hlsl,
            binding::TARGET_METAL => Target::Metal,
            _ => return Err(Error::Artifact("unknown Slang protocol")),
        };
        let reflection = frame.blob()?;
        let code = entries
            .iter()
            .map(|_| frame.blob())
            .collect::<Result<_, _>>()?;
        decoded.push(Decoded {
            target,
            reflection,
            code,
        });
    }
    Ok(decoded)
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

/// Whether `reported`, the `stage` key of an entry point, agrees with the
/// stage checked from the SPIR-V (the test reference passes a JSON value).
#[cfg(test)]
pub(crate) fn accepts_reflected_stage(stage: &str, reported: Option<&serde_json::Value>) -> bool {
    binding::accepts_reflected_stage(
        stage.as_bytes(),
        reported
            .and_then(serde_json::Value::as_str)
            .unwrap_or_default()
            .as_bytes(),
        reported.is_some(),
    )
}

#[cfg(test)]
pub(crate) fn bundle_body(data: &[u8]) -> Result<&[u8], Error> {
    match binding::bundle_header(data) {
        0 => Err(Error::Artifact("unknown Slang protocol")),
        start => data
            .get(start as usize..)
            .ok_or(Error::Artifact("truncated Slang artifact")),
    }
}

#[cfg(test)]
pub(crate) fn blob<'a>(data: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let part = binding::bundle_blob(data, 0);
    match part.status {
        binding::FRAME_OK => {
            let (prefix, rest) = data
                .split_at_checked(part.end as usize)
                .ok_or(Error::Artifact("truncated Slang artifact"))?;
            let bytes = prefix
                .get(part.start as usize..)
                .ok_or(Error::Artifact("truncated Slang artifact"))?;
            *data = rest;
            Ok(bytes)
        }
        binding::FRAME_EMPTY => Err(Error::Artifact("empty Slang artifact")),
        _ => Err(Error::Artifact("truncated Slang artifact")),
    }
}

#[cfg(test)]
mod differential_tests {
    use super::*;
    use crate::Targets;
    use crate::WireField;
    use crate::reference::{
        accepts_reflected_stage_rust, blob_rust, bundle_body_rust, cache_entry_valid_rust,
        check_spirv_rust, decode_rust, matches_reflection_rust, request_key_rust,
        validate_request_rust,
    };
    use serde_json::{Value, json};
    use spirv::{ExecutionModel, Op};
    use std::hint::black_box;
    use std::time::Instant;

    const VERSION_1_6: u32 = 0x0001_0600;
    const VERSION_1_5: u32 = 0x0001_0500;
    const OPCODE_BITS: u32 = 16;
    const UNSUPPORTED_MODEL: u32 = 9999;
    const MAGIC: &[u8] = b"IGNIS01\0";
    const MAX_SOURCE: usize = binding::MAX_SOURCE as usize;
    const MAX_ENTRY: usize = binding::MAX_ENTRY as usize;
    const MAX_ENTRIES: usize = binding::MAX_ENTRIES as usize;

    const ABBA_WARMUP: usize = 200;
    const ABBA_EPOCHS: usize = 11;
    const ABBA_ITERS_FAST: usize = 20_000;
    const ABBA_ITERS_WIRE: usize = 5_000;
    const ABBA_SOURCE_BYTES: usize = 4096;
    const ABBA_CACHE_BYTES: usize = 1 << 16;

    fn req_eq(a: &Result<(), Error>, b: &Result<(), Error>) -> bool {
        match (a, b) {
            (Ok(()), Ok(())) => true,
            (Err(Error::Request(x)), Err(Error::Request(y))) => x == y,
            _ => false,
        }
    }

    fn stage_eq(a: &Result<&'static str, Error>, b: &Result<&'static str, Error>) -> bool {
        match (a, b) {
            (Ok(x), Ok(y)) => x == y,
            (Err(Error::Artifact(x)), Err(Error::Artifact(y))) => x == y,
            _ => false,
        }
    }

    fn bytes_eq(a: &Result<&[u8], Error>, b: &Result<&[u8], Error>) -> bool {
        match (a, b) {
            (Ok(x), Ok(y)) => x == y,
            (Err(Error::Artifact(x)), Err(Error::Artifact(y))) => x == y,
            _ => false,
        }
    }

    fn spirv_header(magic: u32, version: u32, schema: u32) -> Vec<u32> {
        vec![magic, version, 0, 2, schema]
    }

    fn entry_point_words(model: u32, name: &[u8], nul_terminate: bool) -> Vec<u32> {
        let mut raw = name.to_vec();
        if nul_terminate {
            raw.push(0);
        }
        while !raw.len().is_multiple_of(size_of::<u32>()) {
            raw.push(0);
        }
        let name_words = raw.len() / size_of::<u32>();
        let inst_words = 3 + name_words;
        let mut out = vec![
            ((inst_words as u32) << OPCODE_BITS) | (Op::EntryPoint as u32),
            model,
            1,
        ];
        for &chunk in raw.as_chunks::<{ size_of::<u32>() }>().0 {
            out.push(u32::from_le_bytes(chunk));
        }
        out
    }

    fn words_to_bytes(words: &[u32]) -> Vec<u8> {
        words.iter().flat_map(|w| w.to_le_bytes()).collect()
    }

    #[test]
    fn whole_bundle_rejects_wrapping_counts_and_incomplete_records() {
        let mut data = b"IGNIS01\0".to_vec();
        assert_ne!(
            binding::check_bundle_framing(&data, 1, u64::MAX),
            binding::FRAME_OK
        );
        assert_ne!(
            binding::check_bundle_framing(&data, 1 << 63, 1),
            binding::FRAME_OK
        );
        assert_ne!(
            binding::bundle_blob(&data, u64::MAX).status,
            binding::FRAME_OK
        );
        for _ in 0..3 {
            for _ in 0..3 {
                assert_ne!(
                    binding::check_bundle_framing(&data, 3, 2),
                    binding::FRAME_OK
                );
                data.extend_from_slice(&1u32.to_le_bytes());
                data.push(1);
            }
        }
        assert_eq!(
            binding::check_bundle_framing(&data, 3, 2),
            binding::FRAME_OK
        );
        data.push(0);
        assert_ne!(
            binding::check_bundle_framing(&data, 3, 2),
            binding::FRAME_OK
        );
    }

    #[test]
    fn differential_validate_request_matches_rust() {
        let ok_source = "RWStructuredBuffer<float4> out; [shader(\"compute\")] void main() {}";
        let max_source = "a".repeat(MAX_SOURCE);
        let too_big_source = "a".repeat(MAX_SOURCE + 1);
        let nul_source = "void main() {\0}";
        let max_entry = "a".repeat(MAX_ENTRY);
        let too_long_entry = "a".repeat(MAX_ENTRY + 1);
        let thirty_two_names: Vec<String> = (0..MAX_ENTRIES).map(|i| format!("e{i}")).collect();
        let thirty_two_refs: Vec<&str> = thirty_two_names.iter().map(String::as_str).collect();
        let thirty_three_names: Vec<String> = (0..=MAX_ENTRIES).map(|i| format!("e{i}")).collect();
        let thirty_three_refs: Vec<&str> = thirty_three_names.iter().map(String::as_str).collect();

        let cases: Vec<(&str, Vec<&str>)> = vec![
            (ok_source, vec!["main"]),
            (ok_source, vec!["_a0", "Z_9", "main_2"]),
            (max_source.as_str(), vec!["main"]),
            (too_big_source.as_str(), vec!["main"]),
            ("", vec!["main"]),
            (nul_source, vec!["main"]),
            (ok_source, vec![]),
            (ok_source, thirty_two_refs),
            (ok_source, thirty_three_refs),
            (ok_source, vec![""]),
            (ok_source, vec![max_entry.as_str()]),
            (ok_source, vec![too_long_entry.as_str()]),
            (ok_source, vec!["dup", "dup"]),
            (ok_source, vec!["a", "b", "a"]),
            (ok_source, vec!["0leading"]),
            (ok_source, vec!["bad-name"]),
            (ok_source, vec!["bad.name"]),
            (ok_source, vec!["bad name"]),
            (ok_source, vec!["bad!"]),
            (ok_source, vec!["é"]),
        ];

        for (i, (source, entries)) in cases.iter().enumerate() {
            let rust = validate_request_rust(source, entries);
            let vesper = validate_request(source, entries).map(drop);
            assert!(
                req_eq(&rust, &vesper),
                "validate_request mismatch on case {i}: rust={rust:?}, vesper={vesper:?}"
            );
        }
    }

    #[test]
    fn differential_check_spirv_matches_rust() {
        let models = [
            ExecutionModel::GLCompute as u32,
            ExecutionModel::Vertex as u32,
            ExecutionModel::Fragment as u32,
            ExecutionModel::MeshEXT as u32,
            ExecutionModel::TaskEXT as u32,
            ExecutionModel::RayGenerationKHR as u32,
            ExecutionModel::ClosestHitKHR as u32,
            ExecutionModel::AnyHitKHR as u32,
            ExecutionModel::MissKHR as u32,
            ExecutionModel::IntersectionKHR as u32,
            ExecutionModel::CallableKHR as u32,
            UNSUPPORTED_MODEL,
        ];

        for model in models {
            let mut words = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
            // Include a harmless OpNop before OpEntryPoint.
            words.push((1u32 << OPCODE_BITS) | (Op::Nop as u32));
            words.extend(entry_point_words(model, b"main", true));
            let bytes = words_to_bytes(&words);
            for entry in ["main", "mai", "main2", "other", ""] {
                let rust = check_spirv_rust(&bytes, entry);
                let vesper = check_spirv(&bytes, entry);
                assert!(
                    stage_eq(&rust, &vesper),
                    "check_spirv mismatch model={model} entry={entry:?}: rust={rust:?}, vesper={vesper:?}"
                );
            }
            // Misaligned trailing bytes.
            for trim in 1..size_of::<u32>() {
                let rust = check_spirv_rust(&bytes[..bytes.len() - trim], "main");
                let vesper = check_spirv(&bytes[..bytes.len() - trim], "main");
                assert!(stage_eq(&rust, &vesper), "misaligned trim={trim}");
            }
        }

        // Duplicate entry point.
        let mut dup = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
        dup.extend(entry_point_words(
            ExecutionModel::GLCompute as u32,
            b"main",
            true,
        ));
        dup.extend(entry_point_words(
            ExecutionModel::GLCompute as u32,
            b"main",
            true,
        ));
        let dup_bytes = words_to_bytes(&dup);
        assert!(stage_eq(
            &check_spirv_rust(&dup_bytes, "main"),
            &check_spirv(&dup_bytes, "main")
        ));

        // Invalid headers, instruction lengths, truncated OpEntryPoint, missing NUL.
        let mut bad_cases: Vec<Vec<u8>> = vec![
            vec![],
            words_to_bytes(&spirv_header(0xdead_beef, VERSION_1_6, 0)),
            words_to_bytes(&spirv_header(spirv::MAGIC_NUMBER, VERSION_1_5, 0)),
            words_to_bytes(&spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 1)),
            words_to_bytes(&[spirv::MAGIC_NUMBER, VERSION_1_6, 0]),
        ];
        for bad_inst in [0u32, 2u32 << OPCODE_BITS, u32::MAX] {
            let mut w = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
            w.push(bad_inst);
            bad_cases.push(words_to_bytes(&w));
        }
        // Short OpEntryPoint (< 4 words).
        let mut short_ep = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
        short_ep.push((3u32 << OPCODE_BITS) | (Op::EntryPoint as u32));
        short_ep.push(ExecutionModel::GLCompute as u32);
        short_ep.push(1);
        bad_cases.push(words_to_bytes(&short_ep));
        // Unterminated entry name (exact 4 bytes, no NUL byte).
        let mut no_nul = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
        no_nul.extend(entry_point_words(
            ExecutionModel::GLCompute as u32,
            b"main",
            false,
        ));
        bad_cases.push(words_to_bytes(&no_nul));

        for (i, case) in bad_cases.iter().enumerate() {
            let rust = check_spirv_rust(case, "main");
            let vesper = check_spirv(case, "main");
            assert!(
                stage_eq(&rust, &vesper),
                "check_spirv malformed case {i}: rust={rust:?}, vesper={vesper:?}"
            );
        }
    }

    #[test]
    fn differential_accepts_reflected_stage_matches_rust() {
        let stages = [
            "compute",
            "vertex",
            "fragment",
            "mesh",
            "amplification",
            "raygeneration",
            "closesthit",
            "anyhit",
            "miss",
            "intersection",
            "callable",
            "unknown",
        ];
        let reported_values = [
            None,
            Some(json!("compute")),
            Some(json!("raygeneration")),
            Some(json!("")),
            Some(json!("wrong")),
            Some(Value::Null),
            Some(json!(1)),
            Some(json!(true)),
        ];
        for stage in stages {
            for reported in &reported_values {
                let rust = accepts_reflected_stage_rust(stage, reported.as_ref());
                let vesper = accepts_reflected_stage(stage, reported.as_ref());
                assert_eq!(
                    rust, vesper,
                    "accepts_reflected_stage mismatch stage={stage} reported={reported:?}"
                );
            }
        }
    }

    #[test]
    fn differential_bundle_framing_and_blob_match_rust() {
        let header_cases: Vec<&[u8]> = vec![
            b"",
            b"IGNIS",
            b"IGNIS02\0",
            b"IGNIS01\0",
            b"IGNIS01\0payload",
        ];
        for case in header_cases {
            let rust = bundle_body_rust(case);
            let vesper = bundle_body(case);
            assert!(bytes_eq(&rust, &vesper), "bundle_body mismatch on {case:?}");
        }

        // Blob slicing matches Rust reference and preserves cursor on error.
        for available in 0..=32usize {
            let payload: Vec<u8> = (0..available).map(|i| (i * 17 + 3) as u8).collect();
            for length in (0u32..=34).chain([u32::MAX]) {
                let mut raw = length.to_le_bytes().to_vec();
                raw.extend_from_slice(&payload);
                let mut rust_cur = raw.as_slice();
                let mut vesper_cur = raw.as_slice();
                let rust = blob_rust(&mut rust_cur);
                let vesper = blob(&mut vesper_cur);
                assert!(
                    bytes_eq(&rust, &vesper),
                    "blob mismatch avail={available} len={length}"
                );
                assert_eq!(rust_cur, vesper_cur);
            }
        }
    }

    #[test]
    fn differential_verify_wire_record_matches_rust() {
        let base_reflection = json!({
            "entryPoints": [{"name": "integrate", "stage": "compute"}],
            "parameters": [{
                "name": "particles",
                "type": {
                    "resultType": {
                        "sizes": [{"kind": "uniform", "value": 20}],
                        "fields": [
                            {
                                "name": "position",
                                "binding": {"kind": "uniform", "offset": 0, "size": 16},
                                "type": {
                                    "kind": "vector",
                                    "elementCount": 4,
                                    "elementType": {"scalarType": "float32"}
                                }
                            },
                            {
                                "name": "count",
                                "binding": {"kind": "uniform", "offset": 16, "size": 4},
                                "type": {"kind": "scalar", "scalarType": "uint32"}
                            }
                        ]
                    }
                }
            }]
        });
        let base_bytes = serde_json::to_vec(&base_reflection).unwrap();

        let valid_fields = [
            WireField {
                name: "position",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 4,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let bad_offset = [valid_fields[0].offset, 12];
        let mut wrong_offset_fields = [
            WireField {
                name: "position",
                offset: bad_offset[0],
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: bad_offset[1],
                bytes: 4,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let wrong_scalar_fields = [
            WireField {
                name: "position",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 4,
                scalar: "int32",
                lanes: 1,
            },
        ];
        let wrong_lanes_fields = [
            WireField {
                name: "position",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 3,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 4,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let wrong_bytes_fields = [
            WireField {
                name: "position",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 8,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let wrong_name_fields = [
            WireField {
                name: "pos",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 4,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let records = [
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &valid_fields,
            },
            WireRecord {
                parameter: "missing",
                size: 20,
                fields: &valid_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 24,
                fields: &valid_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &valid_fields[..1],
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &[],
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_offset_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_scalar_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_lanes_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_bytes_fields,
            },
            WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_name_fields,
            },
        ];
        for (i, rec) in records.iter().enumerate() {
            let rust = matches_reflection_rust(&base_reflection, rec);
            let vesper = verify_wire_record(&base_bytes, rec);
            assert_eq!(
                rust, vesper,
                "verify_wire_record mismatch on case {i}: rust={rust}, vesper={vesper}"
            );
        }
        // Reset field to check malformed JSON.
        wrong_offset_fields[1].offset = 16;
        let malformed_json = b"{not json";
        assert!(!verify_wire_record(
            malformed_json,
            &WireRecord {
                parameter: "particles",
                size: 20,
                fields: &wrong_offset_fields,
            }
        ));
    }

    fn median(values: &mut [f64]) -> f64 {
        values.sort_by(f64::total_cmp);
        values[values.len() / 2]
    }

    fn abba_measure(
        name: &str,
        iters: usize,
        mut rust_fn: impl FnMut(),
        mut vesper_fn: impl FnMut(),
    ) {
        for _ in 0..ABBA_WARMUP {
            rust_fn();
            vesper_fn();
        }
        let mut ratios = Vec::with_capacity(ABBA_EPOCHS);
        let mut rust_ns_list = Vec::with_capacity(ABBA_EPOCHS);
        let mut vesper_ns_list = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let t0 = Instant::now();
            for _ in 0..iters {
                rust_fn();
            }
            let r1 = t0.elapsed();

            let t1 = Instant::now();
            for _ in 0..iters {
                vesper_fn();
            }
            let v1 = t1.elapsed();

            let t2 = Instant::now();
            for _ in 0..iters {
                vesper_fn();
            }
            let v2 = t2.elapsed();

            let t3 = Instant::now();
            for _ in 0..iters {
                rust_fn();
            }
            let r2 = t3.elapsed();

            let r_ns = (r1 + r2).as_nanos() as f64 / (2 * iters) as f64;
            let v_ns = (v1 + v2).as_nanos() as f64 / (2 * iters) as f64;
            rust_ns_list.push(r_ns);
            vesper_ns_list.push(v_ns);
            ratios.push(v_ns / r_ns);
        }
        println!(
            "ABBA {name}: vesper/rust = {:.3}x (rust {:.1} ns/op, vesper {:.1} ns/op, {} epochs x {} iters)",
            median(&mut ratios),
            median(&mut rust_ns_list),
            median(&mut vesper_ns_list),
            ABBA_EPOCHS,
            iters
        );
    }

    #[test]
    #[ignore = "timing benchmark; run with --release -- --ignored --nocapture"]
    fn abba_rust_vs_vesper_port() {
        let source = "RWStructuredBuffer<float4> out; [shader(\"compute\")] void integrate() {}";
        let entries = ["integrate", "reverse"];
        abba_measure(
            "validate_request",
            ABBA_ITERS_FAST,
            || {
                let _ = black_box(validate_request_rust(
                    black_box(source),
                    black_box(&entries),
                ));
            },
            || {
                let _ = black_box(validate_request(black_box(source), black_box(&entries)));
            },
        );

        let mut words = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
        words.extend(entry_point_words(
            ExecutionModel::GLCompute as u32,
            b"integrate",
            true,
        ));
        let spirv_bytes = words_to_bytes(&words);
        abba_measure(
            "check_spirv",
            ABBA_ITERS_FAST,
            || {
                let _ = black_box(check_spirv_rust(
                    black_box(&spirv_bytes),
                    black_box("integrate"),
                ));
            },
            || {
                let _ = black_box(check_spirv(black_box(&spirv_bytes), black_box("integrate")));
            },
        );

        let reported = json!("compute");
        abba_measure(
            "accepts_reflected_stage",
            ABBA_ITERS_FAST,
            || {
                let _ = black_box(accepts_reflected_stage_rust(
                    black_box("compute"),
                    black_box(Some(&reported)),
                ));
            },
            || {
                let _ = black_box(accepts_reflected_stage(
                    black_box("compute"),
                    black_box(Some(&reported)),
                ));
            },
        );

        let mut bundle = MAGIC.to_vec();
        bundle.extend_from_slice(&(spirv_bytes.len() as u32).to_le_bytes());
        bundle.extend_from_slice(&spirv_bytes);
        abba_measure(
            "bundle_header_and_blob",
            ABBA_ITERS_FAST,
            || {
                let mut cur = bundle_body_rust(black_box(&bundle)).unwrap();
                let _ = black_box(blob_rust(&mut cur));
            },
            || {
                let mut cur = bundle_body(black_box(&bundle)).unwrap();
                let _ = black_box(blob(&mut cur));
            },
        );

        let reflection = json!({
            "entryPoints": [{"name": "integrate", "stage": "compute"}],
            "parameters": [{
                "name": "particles",
                "type": {
                    "resultType": {
                        "sizes": [{"kind": "uniform", "value": 20}],
                        "fields": [
                            {
                                "name": "position",
                                "binding": {"kind": "uniform", "offset": 0, "size": 16},
                                "type": {
                                    "kind": "vector",
                                    "elementCount": 4,
                                    "elementType": {"scalarType": "float32"}
                                }
                            },
                            {
                                "name": "count",
                                "binding": {"kind": "uniform", "offset": 16, "size": 4},
                                "type": {"kind": "scalar", "scalarType": "uint32"}
                            }
                        ]
                    }
                }
            }]
        });
        let reflection_bytes = serde_json::to_vec(&reflection).unwrap();
        let fields = [
            WireField {
                name: "position",
                offset: 0,
                bytes: 16,
                scalar: "float32",
                lanes: 4,
            },
            WireField {
                name: "count",
                offset: 16,
                bytes: 4,
                scalar: "uint32",
                lanes: 1,
            },
        ];
        let record = WireRecord {
            parameter: "particles",
            size: 20,
            fields: &fields,
        };
        abba_measure(
            "verify_wire_record",
            ABBA_ITERS_WIRE,
            || {
                let _ = black_box(matches_reflection_rust(
                    black_box(&reflection),
                    black_box(&record),
                ));
            },
            || {
                let _ = black_box(verify_wire_record(
                    black_box(&reflection_bytes),
                    black_box(&record),
                ));
            },
        );

        let compute = words_to_bytes(&{
            let mut w = spirv_header(spirv::MAGIC_NUMBER, VERSION_1_6, 0);
            w.extend(entry_point_words(
                ExecutionModel::GLCompute as u32,
                b"integrate",
                true,
            ));
            w
        });
        let reflection_text = reflection.to_string();
        let mut assembled = MAGIC.to_vec();
        for part in [reflection_text.as_bytes(), compute.as_slice()] {
            assembled.extend_from_slice(&(part.len() as u32).to_le_bytes());
            assembled.extend_from_slice(part);
        }
        abba_measure(
            "decode_bundle",
            ABBA_ITERS_WIRE,
            || {
                let _ = black_box(decode_rust(
                    black_box(&assembled),
                    black_box(&["integrate"]),
                    black_box(Targets::Vulkan),
                ));
            },
            || {
                let _ = black_box(decode_bundle(
                    black_box(&assembled),
                    black_box(&["integrate"]),
                    black_box(Targets::Vulkan),
                ));
            },
        );

        let identity = blake3::hash(b"guest");
        let long_source = "x".repeat(ABBA_SOURCE_BYTES);
        let packed = pack_entries(&entries);
        abba_measure(
            "request_key",
            ABBA_ITERS_WIRE,
            || {
                let _ = black_box(request_key_rust(
                    black_box(&identity),
                    black_box("vulkan"),
                    black_box(&long_source),
                    black_box(&entries),
                ));
            },
            || {
                let _ = black_box(request_key(
                    black_box(identity.as_bytes()),
                    black_box(SELECT_VULKAN),
                    black_box(long_source.as_bytes()),
                    black_box(&packed),
                    black_box(entries.len() as u64),
                ));
            },
        );

        let data = vec![0x5au8; ABBA_CACHE_BYTES];
        let mut cached = blake3::keyed_hash(identity.as_bytes(), &data)
            .as_bytes()
            .to_vec();
        cached.extend_from_slice(&data);
        abba_measure(
            "cache_entry_valid",
            ABBA_ITERS_WIRE,
            || {
                let _ = black_box(cache_entry_valid_rust(
                    black_box(&identity),
                    black_box(&cached),
                ));
            },
            || {
                let _ = black_box(cache_entry_valid(
                    black_box(identity.as_bytes()),
                    black_box(&cached),
                ));
            },
        );
    }
}
