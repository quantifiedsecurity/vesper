use super::{Error, Targets, port};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Spirv,
    Hlsl,
    Metal,
}

/// The product of one target: Slang's reflection JSON, with the `stage` of
/// every entry point present, and one code blob per requested entry.
#[derive(Debug)]
pub struct Artifact {
    pub target: Target,
    pub reflection: Vec<u8>,
    entries: Vec<String>,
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

pub(crate) fn words(bytes: &[u8]) -> Result<Vec<u32>, Error> {
    let (chunks, tail) = bytes.as_chunks::<{ size_of::<u32>() }>();
    if !tail.is_empty() {
        return Err(Error::Artifact("misaligned SPIR-V"));
    }
    Ok(chunks.iter().copied().map(u32::from_le_bytes).collect())
}

impl Bundle {
    /// Assemble the bundle one Slang run wrote for `key`. The checks and the
    /// reflection live in the Vesper library; this wraps its answer.
    pub(crate) fn decode(
        key: &[u8],
        data: &[u8],
        entries: &[&str],
        selection: Targets,
        fuel_consumed: Option<u64>,
    ) -> Result<Self, Error> {
        let artifacts = port::decode_bundle(data, entries, selection)?
            .into_iter()
            .map(|decoded| Artifact {
                target: decoded.target,
                reflection: decoded.reflection,
                entries: entries.iter().map(|name| (*name).to_owned()).collect(),
                code: decoded.code,
            })
            .collect();
        Ok(Self {
            key: port::bundle_key(key),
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
            if !port::verify_wire_record(&artifact.reflection, expected) {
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
        let index = self.entries.iter().position(|entry| entry == name)?;
        self.code.get(index).map(Vec::as_slice)
    }
}
