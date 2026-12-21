//! The Rust readers and key derivation the Vesper library replaced. They
//! stay under `cfg(test)` as references for the differential tests.

use crate::artifact::{Target, WireRecord, words};
use crate::{Error, Targets};
use serde_json::Value;
use spirv::{ExecutionModel, Op};

pub(crate) const MAGIC: &[u8] = b"IGNIS01\0";
pub(crate) const VERSION_1_6: u32 = 0x0001_0600;
const HEADER_WORDS: usize = 5;
pub(crate) const OPCODE_BITS: u32 = 16;
const UNIFORM: &str = "uniform";
const VECTOR: &str = "vector";
const SCALAR: &str = "scalar";
const MAX_SOURCE: usize = 1 << 20;
const MAX_ENTRY: usize = 256;
const MAX_ENTRIES: usize = 32;
const DOMAIN: &str = "vesper.ignis.slang.v1";
pub(crate) const CACHE_HEADER: usize = blake3::OUT_LEN;

pub(crate) fn validate_request_rust(source: &str, entries: &[&str]) -> Result<(), Error> {
    if source.is_empty() || source.len() > MAX_SOURCE || source.contains('\0') {
        return Err(Error::Request("invalid shader source size or embedded NUL"));
    }
    if !(1..=MAX_ENTRIES).contains(&entries.len()) {
        return Err(Error::Request("invalid shader entry count"));
    }
    for (i, name) in entries.iter().enumerate() {
        if name.is_empty()
            || name.len() > MAX_ENTRY
            || entries[..i].contains(name)
            || !name
                .bytes()
                .enumerate()
                .all(|(j, c)| c == b'_' || c.is_ascii_alphabetic() || (j > 0 && c.is_ascii_digit()))
        {
            return Err(Error::Request("invalid or repeated shader entry"));
        }
    }
    Ok(())
}

pub(crate) fn check_spirv_rust(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
    let words = words(bytes)?;
    if !matches!(
        words.get(..HEADER_WORDS),
        Some([spirv::MAGIC_NUMBER, VERSION_1_6, _, _, 0])
    ) {
        return Err(Error::Artifact("expected SPIR-V 1.6"));
    }
    let mut instructions = &words[HEADER_WORDS..];
    let mut found = None;
    while let Some(&first) = instructions.first() {
        let size = (first >> OPCODE_BITS) as usize;
        if size == 0 || size > instructions.len() {
            return Err(Error::Artifact("invalid SPIR-V instruction length"));
        }
        let (instruction, rest) = instructions.split_at(size);
        instructions = rest;
        if first & u32::from(u16::MAX) != Op::EntryPoint as u32 {
            continue;
        }
        let [_, model, _, name @ ..] = instruction else {
            return Err(Error::Artifact("invalid OpEntryPoint"));
        };
        if name.is_empty() {
            return Err(Error::Artifact("invalid OpEntryPoint"));
        }
        let bytes: Vec<_> = name.iter().flat_map(|w| w.to_le_bytes()).collect();
        if bytes.split(|b| *b == 0).next() != Some(entry.as_bytes()) || !bytes.contains(&0) {
            continue;
        }
        let stage_name = match ExecutionModel::from_u32(*model) {
            Some(ExecutionModel::GLCompute) => "compute",
            Some(ExecutionModel::Vertex) => "vertex",
            Some(ExecutionModel::Fragment) => "fragment",
            Some(ExecutionModel::MeshEXT) => "mesh",
            Some(ExecutionModel::TaskEXT) => "amplification",
            Some(ExecutionModel::RayGenerationKHR) => "raygeneration",
            Some(ExecutionModel::ClosestHitKHR) => "closesthit",
            Some(ExecutionModel::AnyHitKHR) => "anyhit",
            Some(ExecutionModel::MissKHR) => "miss",
            Some(ExecutionModel::IntersectionKHR) => "intersection",
            Some(ExecutionModel::CallableKHR) => "callable",
            _ => return Err(Error::Artifact("unsupported SPIR-V stage")),
        };
        if found.replace(stage_name).is_some() {
            return Err(Error::Artifact("duplicate SPIR-V entry"));
        }
    }
    found.ok_or(Error::Artifact("missing SPIR-V entry"))
}

pub(crate) fn accepts_reflected_stage_rust(stage: &str, reported: Option<&Value>) -> bool {
    match reported {
        Some(value) => value == stage,
        None => matches!(
            stage,
            "raygeneration" | "closesthit" | "anyhit" | "miss" | "intersection" | "callable"
        ),
    }
}

pub(crate) fn blob_rust<'a>(data: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    let error = || Error::Artifact("truncated Slang artifact");
    let (size, rest) = data.split_first_chunk().ok_or_else(error)?;
    let (part, rest) = rest
        .split_at_checked(u32::from_le_bytes(*size) as usize)
        .ok_or_else(error)?;
    if part.is_empty() {
        return Err(Error::Artifact("empty Slang artifact"));
    }
    *data = rest;
    Ok(part)
}

pub(crate) fn bundle_body_rust(data: &[u8]) -> Result<&[u8], Error> {
    data.strip_prefix(MAGIC)
        .ok_or(Error::Artifact("unknown Slang protocol"))
}

/// One artifact as the Rust reader assembled it: the reflection value with
/// every entry point's stage present, and the code per entry.
#[derive(Debug)]
pub(crate) struct ReferenceArtifact {
    pub target: Target,
    pub reflection: Value,
    pub code: Vec<Vec<u8>>,
}

pub(crate) fn decode_rust(
    data: &[u8],
    entries: &[&str],
    selection: Targets,
) -> Result<Vec<ReferenceArtifact>, Error> {
    let targets: &[Target] = match selection {
        Targets::Vulkan | Targets::VulkanHeap => &[Target::Spirv],
        Targets::Portable => &[Target::Spirv, Target::Hlsl, Target::Metal],
    };
    let mut data = bundle_body_rust(data)?;
    let mut artifacts = Vec::new();
    let mut stages = Vec::new();
    for &target in targets {
        let mut reflection: Value = serde_json::from_slice(blob_rust(&mut data)?)
            .map_err(|_| Error::Artifact("invalid Slang reflection"))?;
        let points = reflection["entryPoints"]
            .as_array_mut()
            .filter(|a| a.len() == entries.len())
            .ok_or(Error::Artifact("wrong shader entry count"))?;
        let mut code = Vec::new();
        for (i, &name) in entries.iter().enumerate() {
            if points[i]["name"] != name {
                return Err(Error::Artifact("unexpected shader entry"));
            }
            let binary = blob_rust(&mut data)?;
            let stage = if target == Target::Spirv {
                let verified = check_spirv_rust(binary, name)?;
                stages.push(verified);
                verified
            } else {
                std::str::from_utf8(binary)
                    .map_err(|_| Error::Artifact("invalid cross-target source"))?;
                stages[i]
            };
            let reported = points[i].get("stage");
            if !accepts_reflected_stage_rust(stage, reported) {
                return Err(Error::Artifact("shader stage mismatch"));
            }
            if reported.is_none() {
                points[i]["stage"] = Value::String(stage.to_owned());
            }
            code.push(binary.to_vec());
        }
        artifacts.push(ReferenceArtifact {
            target,
            reflection,
            code,
        });
    }
    if !data.is_empty() {
        return Err(Error::Artifact("trailing Slang bytes"));
    }
    Ok(artifacts)
}

pub(crate) fn matches_reflection_rust(reflection: &Value, expected: &WireRecord<'_>) -> bool {
    let Some(param) = reflection["parameters"]
        .as_array()
        .and_then(|p| p.iter().find(|v| v["name"] == expected.parameter))
    else {
        return false;
    };
    let record = &param["type"]["resultType"];
    let Some(fields) = record["fields"].as_array() else {
        return false;
    };
    if !record["sizes"].as_array().is_some_and(|sizes| {
        sizes
            .iter()
            .any(|s| s["kind"] == UNIFORM && s["value"] == expected.size)
    }) || fields.len() != expected.fields.len()
    {
        return false;
    }
    fields.iter().zip(expected.fields).all(|(actual, want)| {
        let ty = &actual["type"];
        let shape = if ty["kind"] == VECTOR {
            ty["elementCount"] == want.lanes && ty["elementType"]["scalarType"] == want.scalar
        } else {
            want.lanes == 1 && ty["kind"] == SCALAR && ty["scalarType"] == want.scalar
        };
        shape
            && actual["name"] == want.name
            && actual["binding"]["kind"] == UNIFORM
            && actual["binding"]["offset"] == want.offset
            && actual["binding"]["size"] == want.bytes
    })
}

/// The key of a request, as the Rust reader derived it.
pub(crate) fn request_key_rust(
    identity: &blake3::Hash,
    argument: &str,
    source: &str,
    entries: &[&str],
) -> blake3::Hash {
    let mut h = blake3::Hasher::new_derive_key(DOMAIN);
    h.update(identity.as_bytes());
    h.update(argument.as_bytes());
    h.update(&(source.len() as u64).to_le_bytes());
    h.update(source.as_bytes());
    for name in entries {
        h.update(&(name.len() as u64).to_le_bytes());
        h.update(name.as_bytes());
    }
    h.finalize()
}

/// Whether the Rust reader would take `cached` as a hit for `key`: the
/// keyed checksum of the bytes behind the header equals the header.
pub(crate) fn cache_entry_valid_rust(key: &blake3::Hash, cached: &[u8]) -> bool {
    cached
        .split_first_chunk::<CACHE_HEADER>()
        .is_some_and(|(checksum, data)| {
            blake3::keyed_hash(key.as_bytes(), data).as_bytes() == checksum
        })
}
