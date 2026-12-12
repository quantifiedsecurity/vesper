use super::{Error, Targets};
use serde_json::Value;
use spirv::{ExecutionModel, Op};

const MAGIC: &[u8] = b"IGNIS01\0";
const VERSION_1_6: u32 = 0x0001_0600;
const HEADER_WORDS: usize = 5;
const OPCODE_BITS: u32 = 16;
const UNIFORM: &str = "uniform";
const VECTOR: &str = "vector";
const SCALAR: &str = "scalar";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Spirv,
    Hlsl,
    Metal,
}

#[derive(Debug)]
pub struct Artifact {
    pub target: Target,
    pub reflection: Value,
    code: Vec<Vec<u8>>,
}

/// One link, multiple targets and entry points. Fuel is absent for a cache hit.
#[derive(Debug)]
pub struct Bundle {
    pub key: String,
    pub artifacts: Vec<Artifact>,
    pub fuel_consumed: Option<u64>,
}

#[derive(Debug)]
pub struct WireRecord<'a> {
    pub parameter: &'a str,
    pub size: u32,
    pub fields: &'a [WireField<'a>],
}

#[derive(Debug)]
pub struct WireField<'a> {
    pub name: &'a str,
    pub offset: u32,
    pub bytes: u32,
    /// Slang scalar type including signedness and width, e.g. `float32`.
    pub scalar: &'a str,
    pub lanes: u32,
}

fn words(bytes: &[u8]) -> Result<Vec<u32>, Error> {
    let (chunks, tail) = bytes.as_chunks::<{ size_of::<u32>() }>();
    if !tail.is_empty() {
        return Err(Error::Artifact("misaligned SPIR-V"));
    }
    Ok(chunks.iter().copied().map(u32::from_le_bytes).collect())
}

// This checks framing and entry identity. It is not a substitute for a full
// SPIR-V validator. Only trusted toolchains may supply executable artifacts.
fn check_spirv(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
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

fn blob<'a>(data: &mut &'a [u8]) -> Result<&'a [u8], Error> {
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

impl Bundle {
    pub(crate) fn decode(
        key: blake3::Hash,
        data: &[u8],
        entries: &[&str],
        selection: Targets,
        fuel_consumed: Option<u64>,
    ) -> Result<Self, Error> {
        let mut data = data
            .strip_prefix(MAGIC)
            .ok_or(Error::Artifact("unknown Slang protocol"))?;
        let targets: &[Target] = match selection {
            Targets::Vulkan | Targets::VulkanHeap => &[Target::Spirv],
            Targets::Portable => &[Target::Spirv, Target::Hlsl, Target::Metal],
        };
        let mut artifacts = Vec::new();
        let mut stages = Vec::new();
        for &target in targets {
            let mut reflection: Value = serde_json::from_slice(blob(&mut data)?)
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
                let binary = blob(&mut data)?;
                let stage = if target == Target::Spirv {
                    let verified = check_spirv(binary, name)?;
                    stages.push(verified);
                    verified
                } else {
                    std::str::from_utf8(binary)
                        .map_err(|_| Error::Artifact("invalid cross-target source"))?;
                    stages[i]
                };
                // Slang 2026.24 omits the stage key for ray entry points.
                // Recover only those from the checked SPIR-V execution model.
                if points[i].get("stage").is_none()
                    && matches!(
                        stage,
                        "raygeneration"
                            | "closesthit"
                            | "anyhit"
                            | "miss"
                            | "intersection"
                            | "callable"
                    )
                {
                    points[i]["stage"] = Value::String(stage.to_owned());
                }
                if points[i]["stage"] != stage {
                    return Err(Error::Artifact("shader stage mismatch"));
                }
                code.push(binary.to_vec());
            }
            artifacts.push(Artifact {
                target,
                reflection,
                code,
            });
        }
        if !data.is_empty() {
            return Err(Error::Artifact("trailing Slang bytes"));
        }
        Ok(Self {
            key: format!("mif:blake3:{}", key.to_hex()),
            artifacts,
            fuel_consumed,
        })
    }

    pub fn spirv(&self, name: &str) -> Result<Vec<u32>, Error> {
        let code = self
            .artifacts
            .iter()
            .find(|a| a.target == Target::Spirv)
            .and_then(|a| a.code(name))
            .ok_or(Error::Artifact("unknown SPIR-V entry"))?;
        words(code)
    }

    /// Check every field on every selected target before uploading the host record.
    pub fn verify(&self, expected: &WireRecord<'_>) -> Result<(), Error> {
        for artifact in &self.artifacts {
            if !artifact.matches(expected) {
                return Err(Error::Wire(format!(
                    "{:?} layout disagrees with {}",
                    artifact.target, expected.parameter
                )));
            }
        }
        Ok(())
    }
}

impl Artifact {
    pub fn code(&self, name: &str) -> Option<&[u8]> {
        let index = self.reflection["entryPoints"]
            .as_array()?
            .iter()
            .position(|e| e["name"] == name)?;
        self.code.get(index).map(Vec::as_slice)
    }

    fn matches(&self, expected: &WireRecord<'_>) -> bool {
        let Some(param) = self.reflection["parameters"]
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
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn malformed_blobs_are_rejected_without_a_guest() {
        let decode = |input: &[u8]| {
            Bundle::decode(
                blake3::hash(b"test"),
                input,
                &["main"],
                Targets::Vulkan,
                None,
            )
        };
        assert!(decode(&[]).is_err());
        assert!(decode(MAGIC).is_err());
        let mut bad = MAGIC.to_vec();
        bad.extend_from_slice(&u32::MAX.to_le_bytes());
        assert!(decode(&bad).is_err());
        let mut data = vec![spirv::MAGIC_NUMBER, VERSION_1_6, 0, 1, 0];
        for bad_instruction in [0, 1 << OPCODE_BITS, u32::MAX] {
            data.push(bad_instruction);
            let code: Vec<_> = data.iter().flat_map(|word| word.to_le_bytes()).collect();
            assert!(check_spirv(&code, "main").is_err());
            data.pop();
        }
    }
}
