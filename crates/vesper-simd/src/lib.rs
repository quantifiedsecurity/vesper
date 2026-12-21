//! A bounded implementation of specification §14's delimiter-count/XOR example.
//!
//! This library runs real Baseline128 machine code emitted by the Vesper native
//! backend (`vesper/src/scanner.ves`); it does not integrate source
//! `eff [Isa[P]]` typing, vector saturation, or formal proofs.
//! Full 16-byte chunks use SIMD and the remainder uses checked scalar loads.
//! Native code is local to the creating thread. No performance claim is made.
//!
//! [`vvec`] adds §14.3's length-agnostic strip-mined predication (`VVec`,
//! `VMask`) with a portable scalar profile and hand-written SVE and RVV 1.0
//! backends; the scanner and its objects above stay Baseline128-only.

use std::fmt;
use std::rc::Rc;
use vesper_native_link::{Declaration, Executable, Function, Linkage};

/// Profile names from the design. Only `Baseline128` is implemented here.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum IsaProfileKind {
    Baseline128,
    Avx2,
    Avx512,
    Sve2,
    Rvv1,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    UnsupportedProfile(IsaProfileKind),
    UnsupportedHost,
    MissingBaselineFeatures,
    Codegen(String),
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedProfile(p) => write!(f, "SIMD profile {p:?} is not implemented"),
            Self::UnsupportedHost => {
                f.write_str("SIMD JIT requires an x86_64 or AArch64 host with 64-bit pointers")
            }
            Self::MissingBaselineFeatures => f.write_str("host lacks the Baseline128 CPU features"),
            Self::Codegen(e) => write!(f, "SIMD code generation failed: {e}"),
        }
    }
}

impl std::error::Error for Error {}

#[derive(Clone, Copy)]
#[allow(
    dead_code,
    reason = "foreign-host variants exercise discovery without minting tokens"
)]
enum Features {
    X86 {
        sse3: bool,
        ssse3: bool,
        sse41: bool,
        sse42: bool,
    },
    Aarch64 {
        neon: bool,
    },
    Other,
}

/// The Vesper port's answer codes (`vesper/src/lib.ves`) as this crate's
/// results.
fn port_answer(code: u64, profile: IsaProfileKind) -> Result<(), Error> {
    match code {
        0 => Ok(()),
        1 => Err(Error::UnsupportedProfile(profile)),
        2 => Err(Error::UnsupportedHost),
        3 => Err(Error::MissingBaselineFeatures),
        other => Err(Error::Codegen(format!("unknown support answer {other}"))),
    }
}

/// The feature words `check_features` takes in the Vesper port.
fn feature_words(features: Features) -> (u64, [bool; 5]) {
    match features {
        Features::X86 {
            sse3,
            ssse3,
            sse41,
            sse42,
        } => (1, [sse3, ssse3, sse41, sse42, false]),
        Features::Aarch64 { neon } => (2, [false, false, false, false, neon]),
        Features::Other => (0, [false; 5]),
    }
}

#[cfg_attr(not(test), allow(dead_code, reason = "discovery tests call it"))]
fn check_features(features: Features) -> Result<(), Error> {
    port_answer(check_features_code(features), IsaProfileKind::Baseline128)
}

fn check_features_code(features: Features) -> u64 {
    let (arch, [sse3, ssse3, sse41, sse42, neon]) = feature_words(features);
    port::check_features(arch, sse3, ssse3, sse41, sse42, neon)
}

// Keep all variants compiled so discovery decisions can be tested without
// constructing a capability for a simulated CPU.
fn host_features() -> Features {
    #[cfg(target_arch = "x86_64")]
    {
        Features::X86 {
            sse3: std::is_x86_feature_detected!("sse3"),
            ssse3: std::is_x86_feature_detected!("ssse3"),
            sse41: std::is_x86_feature_detected!("sse4.1"),
            sse42: std::is_x86_feature_detected!("sse4.2"),
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        Features::Aarch64 {
            neon: std::arch::is_aarch64_feature_detected!("neon"),
        }
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        Features::Other
    }
}

/// Non-executable discovery result. Unsupported profiles remain explicit even
/// when the machine has the corresponding hardware.
pub fn profile_support(profile: IsaProfileKind) -> Result<(), Error> {
    let code = port::profile_support(
        profile_code(profile),
        usize::BITS as u64,
        check_features_code(host_features()),
    );
    port_answer(code, profile)
}

/// `IsaProfileKind` as the Vesper port numbers it.
fn profile_code(profile: IsaProfileKind) -> u64 {
    match profile {
        IsaProfileKind::Baseline128 => 0,
        IsaProfileKind::Avx2 => 1,
        IsaProfileKind::Avx512 => 2,
        IsaProfileKind::Sve2 => 3,
        IsaProfileKind::Rvv1 => 4,
    }
}

/// Typed evidence of runtime Baseline128 detection on this host.
///
/// Its private field prevents safe callers from manufacturing evidence. The
/// token is local (`!Send`, `!Sync`) and copyable; it asserts CPU availability,
/// not source-language ownership or scheduling portability.
///
/// ```compile_fail
/// let forged = vesper_simd::Baseline128Capability {
///     _private: std::marker::PhantomData,
/// };
/// ```
#[derive(Clone, Copy, Debug)]
pub struct Baseline128Capability {
    _private: std::marker::PhantomData<Rc<()>>,
}

impl Baseline128Capability {
    pub fn detect() -> Result<Self, Error> {
        profile_support(IsaProfileKind::Baseline128)?;
        Ok(Self {
            _private: std::marker::PhantomData,
        })
    }
}

/// The object target is deliberately separate from an executable capability.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ElfTarget {
    X86_64,
    Aarch64,
}

impl ElfTarget {
    fn triple(self) -> &'static str {
        match self {
            Self::X86_64 => "x86_64-unknown-linux-gnu",
            Self::Aarch64 => "aarch64-unknown-linux-gnu",
        }
    }
}

/// Consumers must include all these fields (and implementation identity) in
/// their object cache key; a profile name alone is not a target ABI identity.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CodeMetadata {
    pub profile: IsaProfileKind,
    pub target: String,
    pub vector_bits: u16,
    pub tail_strategy: &'static str,
    pub abi: &'static str,
    pub codegen_version: &'static str,
    /// Exact shared codegen settings, sorted by name (including disabled flags).
    pub codegen_settings: Vec<String>,
    /// Exact enabled optional ISA flags, sorted by name. No host presets.
    pub enabled_isa_flags: Vec<String>,
}

/// The `codegen_version` of every scanner: the Vesper native backend's
/// block-program encoder, not a Cranelift release.
const CODEGEN_VERSION: &str = "vesper-native-backend/block-program-v1";
const TAIL_STRATEGY: &str = "scalar-checked-remainder";
const ABI: &str = "v1:C:(ptr,u64,u8,ptr-to-u8)->u64";
const VECTOR_BITS: u16 = 128;
/// The scanner's code generation choices, sorted by name.
const CODEGEN_SETTINGS: [&str; 3] = [
    "blocks=scanner-words-v1",
    "registers=stack-homes",
    "relocations=none",
];
/// The x86-64 flags Baseline128 requires, sorted by name. AArch64 SIMD/FP is
/// the baseline: no optional flag, and no SVE extension.
const X86_ISA_FLAGS: [&str; 4] = ["has_sse3", "has_sse41", "has_sse42", "has_ssse3"];
const SCANNER: &str = "vesper_simd_scan_baseline128_v1";

fn metadata(target: &str, x86: bool) -> CodeMetadata {
    CodeMetadata {
        profile: IsaProfileKind::Baseline128,
        target: target.to_string(),
        vector_bits: VECTOR_BITS,
        tail_strategy: TAIL_STRATEGY,
        abi: ABI,
        codegen_version: CODEGEN_VERSION,
        codegen_settings: CODEGEN_SETTINGS.iter().map(|s| s.to_string()).collect(),
        enabled_isa_flags: if x86 {
            X86_ISA_FLAGS.iter().map(|s| s.to_string()).collect()
        } else {
            Vec::new()
        },
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScanResult {
    pub matches: u64,
    pub xor: u8,
}

/// The scanner's alignment in the executable mapping, in bytes.
const CODE_ALIGNMENT: usize = 16;

type Entry = unsafe extern "C" fn(*const u8, u64, u8, *mut u8) -> u64;

struct NativeCode {
    _module: Executable,
    entry: Entry,
    metadata: CodeMetadata,
}

/// Cloneable local handle retaining the executable mapping until the last handle drops.
///
/// ```
/// use vesper_simd::{Baseline128Capability, JitScanner, ScanResult};
/// # fn run() -> Result<(), vesper_simd::Error> {
/// let scanner = JitScanner::compile(Baseline128Capability::detect()?)?;
/// assert_eq!(scanner.scan(b"a,a", b','), ScanResult { matches: 1, xor: b',' });
/// # Ok(())
/// # }
/// # match run() {
/// #     Err(vesper_simd::Error::MissingBaselineFeatures | vesper_simd::Error::UnsupportedHost) => {},
/// #     result => result.unwrap(),
/// # }
/// ```
///
/// ```compile_fail
/// fn requires_send<T: Send>() {}
/// requires_send::<vesper_simd::JitScanner>();
/// ```
#[derive(Clone)]
pub struct JitScanner(Rc<NativeCode>);

/// Target indices shared with `scanner_code` in `vesper/src/scanner.ves`.
#[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
const TARGET_X86_64: u64 = 0;
#[cfg_attr(not(target_arch = "aarch64"), allow(dead_code))]
const TARGET_AARCH64: u64 = 1;
#[cfg_attr(
    not(any(test, all(target_arch = "x86_64", target_os = "windows"))),
    allow(dead_code)
)]
const TARGET_X86_64_WINDOWS: u64 = 2;

/// Target indices shared with `scanner_object` in `vesper/src/scanner.ves`.
const OBJECT_X86_64: u64 = 0;
const OBJECT_AARCH64: u64 = 1;

#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "gnu"))]
const HOST_TARGET: &str = "x86_64-unknown-linux-gnu";
#[cfg(all(target_arch = "x86_64", target_os = "linux", target_env = "musl"))]
const HOST_TARGET: &str = "x86_64-unknown-linux-musl";
#[cfg(all(target_arch = "x86_64", target_os = "macos"))]
const HOST_TARGET: &str = "x86_64-apple-darwin";
#[cfg(all(target_arch = "x86_64", target_os = "windows"))]
const HOST_TARGET: &str = "x86_64-pc-windows-msvc";
#[cfg(all(target_arch = "aarch64", target_os = "linux", target_env = "gnu"))]
const HOST_TARGET: &str = "aarch64-unknown-linux-gnu";
#[cfg(all(target_arch = "aarch64", target_os = "linux", target_env = "musl"))]
const HOST_TARGET: &str = "aarch64-unknown-linux-musl";
#[cfg(all(target_arch = "aarch64", target_os = "macos"))]
const HOST_TARGET: &str = "aarch64-apple-darwin";

struct HostScanner {
    code: Vec<u8>,
    target: &'static str,
    x86: bool,
}

fn host_scanner() -> Option<HostScanner> {
    #[cfg(all(target_arch = "x86_64", target_os = "windows"))]
    return Some(HostScanner {
        code: port::scanner_code(TARGET_X86_64_WINDOWS),
        target: HOST_TARGET,
        x86: true,
    });
    #[cfg(all(
        target_arch = "x86_64",
        any(
            all(target_os = "linux", any(target_env = "gnu", target_env = "musl")),
            target_os = "macos"
        )
    ))]
    return Some(HostScanner {
        code: port::scanner_code(TARGET_X86_64),
        target: HOST_TARGET,
        x86: true,
    });
    #[cfg(all(
        target_arch = "aarch64",
        any(
            all(target_os = "linux", any(target_env = "gnu", target_env = "musl")),
            target_os = "macos"
        )
    ))]
    return Some(HostScanner {
        code: port::scanner_code(TARGET_AARCH64),
        target: HOST_TARGET,
        x86: false,
    });
    #[allow(unreachable_code)]
    None
}

impl JitScanner {
    pub fn compile(_capability: Baseline128Capability) -> Result<Self, Error> {
        let host = host_scanner().ok_or(Error::UnsupportedHost)?;
        let declarations = [Declaration {
            symbol: SCANNER.to_string(),
            linkage: Linkage::Export,
        }];
        let functions = [Function {
            func_id: 0,
            alignment: CODE_ALIGNMENT,
            code: host.code,
            relocs: Vec::new(),
        }];
        let memory = Executable::link(&declarations, &functions).map_err(Error::Codegen)?;
        let pointer = memory.function(0).map_err(Error::Codegen)?;
        // SAFETY: the generated code is the scanner with the `Entry` C ABI of
        // this host, and `memory` (kept in `NativeCode`) owns it.
        let entry = unsafe { std::mem::transmute::<*const u8, Entry>(pointer) };
        Ok(Self(Rc::new(NativeCode {
            _module: memory,
            entry,
            metadata: metadata(host.target, host.x86),
        })))
    }

    pub fn compile_profile(profile: IsaProfileKind) -> Result<Self, Error> {
        profile_support(profile)?;
        Self::compile(Baseline128Capability::detect()?)
    }

    pub fn scan(&self, data: &[u8], delimiter: u8) -> ScanResult {
        let mut xor = 0;
        // SAFETY: the slice remains borrowed for the call, len fits u64 on
        // supported hosts, output is writable, and all loads are dominated by
        // the full-chunk or scalar bounds check. No input pointer escapes.
        let matches =
            unsafe { (self.0.entry)(data.as_ptr(), data.len() as u64, delimiter, &mut xor) };
        ScanResult { matches, xor }
    }

    pub fn metadata(&self) -> &CodeMetadata {
        &self.0.metadata
    }
}

/// A real ELF relocatable object; it is data, never an executable capability.
///
/// Export: `uint64_t vesper_simd_scan_baseline128_v1(const uint8_t *data,
/// uint64_t len, uint8_t delimiter, uint8_t *xor_out)` using the target C ABI.
/// Foreign callers must establish the target's Baseline128 availability,
/// provide readable `data[0..len]` and a writable output byte, and keep the input
/// unchanged throughout the call. The Rust `JitScanner` API handles these
/// obligations for borrowed slices and never loads these cross-target objects.
pub struct ObjectArtifact {
    bytes: Vec<u8>,
    metadata: CodeMetadata,
}

impl ObjectArtifact {
    pub fn emit(target: ElfTarget, profile: IsaProfileKind) -> Result<Self, Error> {
        if profile != IsaProfileKind::Baseline128 {
            return Err(Error::UnsupportedProfile(profile));
        }
        let target_id = match target {
            ElfTarget::X86_64 => OBJECT_X86_64,
            ElfTarget::Aarch64 => OBJECT_AARCH64,
        };
        Ok(Self {
            bytes: port::scanner_object(target_id),
            metadata: metadata(target.triple(), target == ElfTarget::X86_64),
        })
    }

    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }
    pub fn metadata(&self) -> &CodeMetadata {
        &self.metadata
    }
}

pub mod vvec;

#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port;

#[cfg(test)]
pub(crate) fn port_test_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests;
