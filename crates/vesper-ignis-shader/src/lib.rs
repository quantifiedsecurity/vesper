//! Single-source Slang modules for Ignis.
//! The compiler is a Wasmtime core module. It receives only source bytes
//! and explicit entry names. Host paths never cross the guest boundary.

mod artifact;
#[cfg(vesper_port)]
pub(crate) mod port;
#[cfg(feature = "vesper-wgsl")]
#[rustfmt::skip]
#[path = "../port/wgsl.rs"]
mod wgsl;
pub use artifact::{Artifact, Bundle, Target, WireField, WireRecord};
use std::fs::{self, File};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use vesper_loom_sandbox::{ResourceLimits, SandboxError, compiler::CompilerGuest};
#[cfg(feature = "vesper-wgsl")]
pub use wgsl::{Compilation, wgsl_compile_entry, wgsl_positive_viewport};

pub(crate) const MAX_SOURCE: usize = 1 << 20;
const MAX_GUEST: usize = 64 << 20;
pub(crate) const MAX_ENTRY: usize = 256;
pub(crate) const MAX_ENTRIES: usize = 32;
const MAX_OUTPUT: usize = 32 << 20;
const MEMORY: usize = 512 << 20;
const FUEL: u64 = 10_000_000_000;
const CACHE_HEADER: usize = blake3::OUT_LEN;
const DOMAIN: &str = "vesper.ignis.slang.v1";
const PROGRAM: &str = "ignis-slang";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Targets {
    /// SPIR-V 1.6 for an explicitly Vulkan-specific shader.
    Vulkan,
    /// Direct SPV_EXT_descriptor_heap access with a 128-byte resource stride.
    VulkanHeap,
    /// SPIR-V 1.6, Shader Model 6.9 HLSL and Metal source.
    Portable,
}

impl Targets {
    fn argument(self) -> &'static str {
        match self {
            Self::Vulkan => "vulkan",
            Self::VulkanHeap => "heap128",
            Self::Portable => "portable",
        }
    }
}

#[derive(Debug)]
pub enum Error {
    Io(std::io::Error),
    Request(&'static str),
    Sandbox(SandboxError),
    Diagnostics(String),
    Artifact(&'static str),
    Wire(String),
}

impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Io(e) => e.fmt(f),
            Self::Sandbox(e) => e.fmt(f),
            Self::Request(e) | Self::Artifact(e) => f.write_str(e),
            Self::Diagnostics(e) | Self::Wire(e) => f.write_str(e),
        }
    }
}
impl std::error::Error for Error {}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        Self::Io(e)
    }
}

fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    File::open(path)?
        .take((limit + 1) as u64)
        .read_to_end(&mut bytes)?;
    if bytes.len() > limit {
        return Err(Error::Artifact("file exceeds compiler size limit"));
    }
    Ok(bytes)
}

/// A compiler owns its immutable guest bytes. Wasmtime code generation is
/// deferred until a cache miss. Each compilation starts with a new store.
pub struct Compiler {
    wasm: Vec<u8>,
    identity: blake3::Hash,
    guest: OnceLock<Result<CompilerGuest, SandboxError>>,
    store: PathBuf,
}

impl Compiler {
    pub fn open(wasm: impl AsRef<Path>, store: impl Into<PathBuf>) -> Result<Self, Error> {
        let wasm = read_bounded(wasm.as_ref(), MAX_GUEST)?;
        Ok(Self {
            identity: blake3::hash(&wasm),
            wasm,
            guest: OnceLock::new(),
            store: store.into(),
        })
    }

    pub fn from_env() -> Result<Self, Error> {
        let wasm = std::env::var_os("VESPER_IGNIS_SLANG_WASM").ok_or(Error::Request(
            "set VESPER_IGNIS_SLANG_WASM to the Ignis Slang guest",
        ))?;
        let store = match std::env::var_os("VESPER_IGNIS_STORE") {
            Some(path) => PathBuf::from(path),
            None => std::env::home_dir()
                .ok_or(Error::Request("missing home directory"))?
                .join(".vesper/store/ignis"),
        };
        Self::open(wasm, store)
    }

    fn key(&self, source: &str, entries: &[&str], targets: Targets) -> Result<blake3::Hash, Error> {
        #[cfg(vesper_port)]
        crate::port::validate_request(source, entries)?;
        #[cfg(not(vesper_port))]
        validate_request_rust(source, entries)?;
        let mut h = blake3::Hasher::new_derive_key(DOMAIN);
        h.update(self.identity.as_bytes());
        h.update(targets.argument().as_bytes());
        h.update(&(source.len() as u64).to_le_bytes());
        h.update(source.as_bytes());
        for name in entries {
            h.update(&(name.len() as u64).to_le_bytes());
            h.update(name.as_bytes());
        }
        Ok(h.finalize())
    }

    /// Validate all shared wire records on every target, including cache
    /// hits. A change to the host ABI must never bypass reflection checks.
    pub fn compile_checked(
        &self,
        source: &str,
        entries: &[&str],
        targets: Targets,
        records: &[WireRecord<'_>],
    ) -> Result<Bundle, Error> {
        let bundle = self.compile(source, entries, targets)?;
        for record in records {
            bundle.verify(record)?;
        }
        Ok(bundle)
    }

    pub fn compile(
        &self,
        source: &str,
        entries: &[&str],
        targets: Targets,
    ) -> Result<Bundle, Error> {
        let key = self.key(source, entries, targets)?;
        let path = self.store.join(format!("{}.slang", key.to_hex()));
        if let Ok(cached) = read_bounded(&path, CACHE_HEADER + MAX_OUTPUT)
            && let Some((checksum, data)) = cached.split_first_chunk::<CACHE_HEADER>()
            && blake3::keyed_hash(key.as_bytes(), data).as_bytes() == checksum
            && let Ok(bundle) = Bundle::decode(key, data, entries, targets, None)
        {
            return Ok(bundle);
        }
        let guest = self
            .guest
            .get_or_init(|| CompilerGuest::new(&self.wasm))
            .as_ref()
            .map_err(|e| Error::Sandbox(e.clone()))?;
        let mut args = vec![PROGRAM, targets.argument()];
        args.extend_from_slice(entries);
        let limits = ResourceLimits {
            fuel: FUEL,
            max_memory_bytes: MEMORY,
            max_stdio_bytes: MAX_OUTPUT,
            ..Default::default()
        };
        let output = guest
            .run(&args, source.as_bytes(), &limits)
            .map_err(Error::Sandbox)?;
        if output.status != 0 {
            return Err(Error::Diagnostics(format!(
                "Slang exited with {}\n{}",
                output.status,
                String::from_utf8_lossy(&output.diagnostics)
            )));
        }
        let data = &output.bytes;
        let bundle = Bundle::decode(key, data, entries, targets, Some(output.fuel_consumed))?;
        fs::create_dir_all(&self.store)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.store)?;
        file.write_all(blake3::keyed_hash(key.as_bytes(), data).as_bytes())?;
        file.write_all(data)?;
        file.persist(path).map_err(|e| Error::Io(e.error))?;
        Ok(bundle)
    }
}

#[cfg(any(test, not(vesper_port)))]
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
