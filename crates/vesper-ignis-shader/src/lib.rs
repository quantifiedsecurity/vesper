//! Single-source Slang modules for Ignis.
//! The compiler is a Wasmtime core module. It receives only source bytes
//! and explicit entry names. Host paths never cross the guest boundary.
//! Request keys, the cache format and the assembly of the bundle the guest
//! writes are the Vesper library in `vesper/`. This crate runs the guest and
//! reads and writes the cache files.

mod artifact;
pub(crate) mod port;
#[cfg(test)]
mod reference;
#[cfg(test)]
mod reference_tests;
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

const MAX_GUEST: usize = 64 << 20;
const MAX_OUTPUT: usize = 32 << 20;
const MEMORY: usize = 512 << 20;
const FUEL: u64 = 10_000_000_000;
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
    /// The selection code the Vesper library keys and decodes by.
    fn selection(self) -> u64 {
        match self {
            Self::Vulkan => port::SELECT_VULKAN,
            Self::VulkanHeap => port::SELECT_VULKAN_HEAP,
            Self::Portable => port::SELECT_PORTABLE,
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
    identity: Vec<u8>,
    guest: OnceLock<Result<CompilerGuest, SandboxError>>,
    store: PathBuf,
}

impl Compiler {
    pub fn open(wasm: impl AsRef<Path>, store: impl Into<PathBuf>) -> Result<Self, Error> {
        let wasm = read_bounded(wasm.as_ref(), MAX_GUEST)?;
        Ok(Self {
            identity: port::guest_identity(&wasm),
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

    fn key(&self, source: &str, entries: &[&str], targets: Targets) -> Result<Vec<u8>, Error> {
        let packed = port::validate_request(source, entries)?;
        Ok(port::request_key(
            &self.identity,
            targets.selection(),
            source.as_bytes(),
            &packed,
            entries.len() as u64,
        ))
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
        let path = self.store.join(port::cache_file_name(&key));
        if let Ok(cached) = read_bounded(&path, port::CACHE_HEADER + MAX_OUTPUT)
            && port::cache_entry_valid(&key, &cached)
            && let Some(data) = cached.get(port::CACHE_HEADER..)
            && let Ok(bundle) = Bundle::decode(&key, data, entries, targets, None)
        {
            return Ok(bundle);
        }
        let guest = self
            .guest
            .get_or_init(|| CompilerGuest::new(&self.wasm))
            .as_ref()
            .map_err(|e| Error::Sandbox(e.clone()))?;
        let argument = port::selection_argument(targets.selection());
        let mut args = vec![PROGRAM, argument.as_str()];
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
        let bundle = Bundle::decode(&key, data, entries, targets, Some(output.fuel_consumed))?;
        fs::create_dir_all(&self.store)?;
        let mut file = tempfile::NamedTempFile::new_in(&self.store)?;
        file.write_all(&port::cache_checksum(&key, data))?;
        file.write_all(data)?;
        file.persist(path).map_err(|e| Error::Io(e.error))?;
        Ok(bundle)
    }
}
