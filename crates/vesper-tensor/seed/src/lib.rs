//! The frozen Rust seed copy of vesper-tensor that the compiler links
//! (seed-copy rule, port wave P1 lane 2, #899). This crate root repeats
//! ../../src/lib.rs with two sets of modules: the shared sources in
//! ../../src, and `shared/` (the Rust build of the modules the Vesper port
//! replaced in the package: formats, kv, ops, quant, sampling, llama and
//! shape) over the Rust engine in `engine/`. See "Crates the compiler links"
//! in docs/maintenance/porting-a-crate.md.

#![deny(unsafe_code)]

#[path = "../../src/attention.rs"]
pub mod attention;
#[path = "shared/formats.rs"]
pub mod formats;
#[path = "../../src/gguf.rs"]
pub mod gguf;
#[path = "../../src/host.rs"]
pub mod host;
#[path = "../../src/json.rs"]
pub(crate) mod json;
#[path = "shared/kv.rs"]
pub mod kv;
#[path = "shared/llama.rs"]
pub mod llama;
#[path = "../../src/mmap.rs"]
pub mod mmap;
#[path = "shared/ops.rs"]
pub mod ops;
#[path = "shared/quant.rs"]
pub mod quant;
#[path = "../../src/safetensors.rs"]
pub mod safetensors;
#[path = "shared/sampling.rs"]
pub mod sampling;
#[path = "shared/shape.rs"]
pub mod shape;
#[path = "../../src/simd.rs"]
pub mod simd;
#[path = "../../src/tokenizer.rs"]
pub mod tokenizer;

mod engine;

/// Which build this is: `"vesper"` for the port-backed package
/// `vesper-tensor`, `"rust"` for the seed copy `vesper-tensor-seed`.
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Limit(&'static str),
    Overflow,
    InvalidId,
    InvalidName,
    Shape(&'static str),
    Unresolved,
    SchemaMismatch,
    MissingTensor(String),
    NonFinite,
    InvalidEpsilon,
    /// Malformed checkpoint or tokenizer bytes.
    Malformed(&'static str),
    /// A K/V pool operation failed.
    Kv(kv::KvError),
    /// A row length is not a whole number of the format's blocks.
    QuantBlockAlignment {
        cols: usize,
        block: usize,
    },
    /// A container, tensor type or model layout this crate does not support.
    Unsupported(String),
    /// A file could not be opened, read or mapped.
    Io(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

pub(crate) fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 128
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

// Owner tags prevent a node handle from one arena silently naming another node.
pub(crate) fn next_owner() -> Result<u64, Error> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut current = NEXT.load(Ordering::Relaxed);
    loop {
        let next = current
            .checked_add(1)
            .ok_or(Error::Limit("arena identities"))?;
        match NEXT.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(current),
            Err(observed) => current = observed,
        }
    }
}
