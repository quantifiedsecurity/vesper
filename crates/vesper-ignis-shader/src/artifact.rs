use super::{Error, Targets};
use serde_json::Value;
#[cfg(any(test, not(vesper_port)))]
use spirv::{ExecutionModel, Op};

#[cfg(any(test, not(vesper_port)))]
const MAGIC: &[u8] = b"IGNIS01\0";
#[cfg(any(test, not(vesper_port)))]
const VERSION_1_6: u32 = 0x0001_0600;
#[cfg(any(test, not(vesper_port)))]
const HEADER_WORDS: usize = 5;
#[cfg(any(test, not(vesper_port)))]
const OPCODE_BITS: u32 = 16;
#[cfg(any(test, not(vesper_port)))]
const UNIFORM: &str = "uniform";
#[cfg(any(test, not(vesper_port)))]
const VECTOR: &str = "vector";
#[cfg(any(test, not(vesper_port)))]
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
#[cfg(vesper_port)]
fn check_spirv(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
    crate::port::check_spirv(bytes, entry)
}

#[cfg(not(vesper_port))]
fn check_spirv(bytes: &[u8], entry: &str) -> Result<&'static str, Error> {
    check_spirv_rust(bytes, entry)
}

#[cfg(any(test, not(vesper_port)))]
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

#[cfg(vesper_port)]
use crate::port::{accepts_reflected_stage, blob};

#[cfg(not(vesper_port))]
fn accepts_reflected_stage(stage: &str, reported: Option<&Value>) -> bool {
    accepts_reflected_stage_rust(stage, reported)
}

#[cfg(any(test, not(vesper_port)))]
pub(crate) fn accepts_reflected_stage_rust(stage: &str, reported: Option<&Value>) -> bool {
    match reported {
        Some(value) => value == stage,
        None => matches!(
            stage,
            "raygeneration" | "closesthit" | "anyhit" | "miss" | "intersection" | "callable"
        ),
    }
}

#[cfg(not(vesper_port))]
fn blob<'a>(data: &mut &'a [u8]) -> Result<&'a [u8], Error> {
    blob_rust(data)
}

#[cfg(any(test, not(vesper_port)))]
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

#[cfg(any(test, not(vesper_port)))]
pub(crate) fn bundle_body_rust(data: &[u8]) -> Result<&[u8], Error> {
    data.strip_prefix(MAGIC)
        .ok_or(Error::Artifact("unknown Slang protocol"))
}

impl Bundle {
    pub(crate) fn decode(
        key: blake3::Hash,
        data: &[u8],
        entries: &[&str],
        selection: Targets,
        fuel_consumed: Option<u64>,
    ) -> Result<Self, Error> {
        let targets: &[Target] = match selection {
            Targets::Vulkan | Targets::VulkanHeap => &[Target::Spirv],
            Targets::Portable => &[Target::Spirv, Target::Hlsl, Target::Metal],
        };
        #[cfg(vesper_port)]
        let mut data = crate::port::bundle_body(data)?;
        #[cfg(not(vesper_port))]
        let mut data = bundle_body_rust(data)?;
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
                let reported = points[i].get("stage");
                if !accepts_reflected_stage(stage, reported) {
                    return Err(Error::Artifact("shader stage mismatch"));
                }
                if reported.is_none() {
                    points[i]["stage"] = Value::String(stage.to_owned());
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

    #[cfg(vesper_port)]
    fn matches(&self, expected: &WireRecord<'_>) -> bool {
        let Ok(reflection_json) = serde_json::to_vec(&self.reflection) else {
            return false;
        };
        crate::port::verify_wire_record(&reflection_json, expected)
    }

    #[cfg(not(vesper_port))]
    fn matches(&self, expected: &WireRecord<'_>) -> bool {
        matches_reflection_rust(&self.reflection, expected)
    }
}

#[cfg(any(test, not(vesper_port)))]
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

#[cfg(test)]
mod tests {
    use super::*;

    fn spirv_with_entry(model: ExecutionModel, name: &str) -> Vec<u8> {
        let mut name_bytes = name.as_bytes().to_vec();
        name_bytes.push(0);
        while !name_bytes.len().is_multiple_of(size_of::<u32>()) {
            name_bytes.push(0);
        }
        let name_words = name_bytes.len() / size_of::<u32>();
        let inst_words = 3 + name_words;
        let mut words = vec![
            spirv::MAGIC_NUMBER,
            VERSION_1_6,
            0,
            2,
            0,
            ((inst_words as u32) << OPCODE_BITS) | (Op::EntryPoint as u32),
            model as u32,
            1,
        ];
        for &chunk in name_bytes.as_chunks::<{ size_of::<u32>() }>().0 {
            words.push(u32::from_le_bytes(chunk));
        }
        words.into_iter().flat_map(u32::to_le_bytes).collect()
    }

    #[test]
    fn portable_stages_only_infer_omitted_ray_keys() {
        use ExecutionModel::*;
        use serde_json::json;
        for (model, stage, ray) in [
            (GLCompute, "compute", false),
            (Vertex, "vertex", false),
            (Fragment, "fragment", false),
            (MeshEXT, "mesh", false),
            (TaskEXT, "amplification", false),
            (RayGenerationKHR, "raygeneration", true),
            (ClosestHitKHR, "closesthit", true),
            (AnyHitKHR, "anyhit", true),
            (MissKHR, "miss", true),
            (IntersectionKHR, "intersection", true),
            (CallableKHR, "callable", true),
        ] {
            let code = spirv_with_entry(model, "main");
            let binaries = [code.as_slice(), b"hlsl", b"metal"];
            for target in 0..binaries.len() {
                for reported in [
                    None,
                    Some(json!(stage)),
                    Some(json!("")),
                    Some(json!("wrong")),
                    Some(Value::Null),
                    Some(json!(1)),
                ] {
                    let mut bytes = MAGIC.to_vec();
                    for (index, binary) in binaries.iter().enumerate() {
                        let mut point = json!({"name":"main"});
                        if index != target {
                            point["stage"] = json!(stage);
                        } else if let Some(value) = &reported {
                            point["stage"] = value.clone();
                        }
                        let reflection = json!({"entryPoints":[point]}).to_string();
                        for part in [reflection.as_bytes(), *binary] {
                            bytes.extend_from_slice(&(part.len() as u32).to_le_bytes());
                            bytes.extend_from_slice(part);
                        }
                    }
                    let result = Bundle::decode(
                        blake3::hash(&bytes),
                        &bytes,
                        &["main"],
                        Targets::Portable,
                        None,
                    );
                    if reported.as_ref().map_or(ray, |value| value == stage) {
                        for artifact in result.unwrap().artifacts {
                            assert_eq!(artifact.reflection["entryPoints"][0]["stage"], stage);
                        }
                    } else {
                        assert!(
                            matches!(result, Err(Error::Artifact("shader stage mismatch"))),
                            "{model:?} target {target} stage {reported:?}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    fn blob_lengths_preserve_payload_and_cursor_on_error() {
        for available in 0..=64 {
            let payload: Vec<_> = (0..available).map(|i| (i * 37) as u8).collect();
            for length in (0u32..=65).chain([u32::MAX]) {
                let mut bytes = length.to_le_bytes().to_vec();
                bytes.extend_from_slice(&payload);
                let mut cursor = bytes.as_slice();
                let result = blob(&mut cursor);
                if length == 0 {
                    assert!(matches!(
                        result,
                        Err(Error::Artifact("empty Slang artifact"))
                    ));
                } else if length as usize > available {
                    assert!(matches!(
                        result,
                        Err(Error::Artifact("truncated Slang artifact"))
                    ));
                } else {
                    assert_eq!(result.unwrap(), &payload[..length as usize]);
                    assert_eq!(cursor, &payload[length as usize..]);
                    continue;
                }
                assert_eq!(cursor, bytes);
            }
        }
        for length in 0..size_of::<u32>() {
            let mut cursor = &u32::MAX.to_le_bytes()[..length];
            assert!(matches!(
                blob(&mut cursor),
                Err(Error::Artifact("truncated Slang artifact"))
            ));
            assert_eq!(cursor.len(), length);
        }
    }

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
        // A malformed reflection precedes the missing code blob.
        let mut malformed = MAGIC.to_vec();
        malformed.extend_from_slice(&1u32.to_le_bytes());
        malformed.push(b'{');
        assert!(matches!(
            decode(&malformed),
            Err(Error::Artifact("invalid Slang reflection"))
        ));
        let mut data = vec![spirv::MAGIC_NUMBER, VERSION_1_6, 0, 1, 0];
        for bad_instruction in [0, 1 << OPCODE_BITS, u32::MAX] {
            data.push(bad_instruction);
            let code: Vec<_> = data.iter().flat_map(|word| word.to_le_bytes()).collect();
            assert!(check_spirv(&code, "main").is_err());
            data.pop();
        }
    }

    #[test]
    fn valid_spirv_and_wire_record_verification() {
        let compute = spirv_with_entry(ExecutionModel::GLCompute, "integrate");
        assert_eq!(check_spirv(&compute, "integrate").unwrap(), "compute");
        assert!(check_spirv(&compute, "other").is_err());
        assert!(check_spirv(&compute[..compute.len() - 1], "integrate").is_err());

        let raygen = spirv_with_entry(ExecutionModel::RayGenerationKHR, "trace");
        assert_eq!(check_spirv(&raygen, "trace").unwrap(), "raygeneration");

        let reflection = serde_json::json!({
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
        let mut raw = MAGIC.to_vec();
        raw.extend_from_slice(&(reflection_bytes.len() as u32).to_le_bytes());
        raw.extend_from_slice(&reflection_bytes);
        raw.extend_from_slice(&(compute.len() as u32).to_le_bytes());
        raw.extend_from_slice(&compute);

        let bundle = Bundle::decode(
            blake3::hash(b"ok"),
            &raw,
            &["integrate"],
            Targets::Vulkan,
            Some(42),
        )
        .unwrap();
        let mut fields = [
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
        assert!(
            bundle
                .verify(&WireRecord {
                    parameter: "particles",
                    size: 20,
                    fields: &fields,
                })
                .is_ok()
        );
        fields[1].offset = 12;
        assert!(
            bundle
                .verify(&WireRecord {
                    parameter: "particles",
                    size: 20,
                    fields: &fields,
                })
                .is_err()
        );
    }
}
