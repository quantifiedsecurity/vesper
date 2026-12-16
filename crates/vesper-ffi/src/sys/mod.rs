//! Bounded declarative C ABI contracts, separate from wire layouts.
//!
//! A descriptor records assertions about a foreign library. It neither loads
//! code nor authenticates an artifact, proves `nocapture`, or grants authority.
//! Calls must still cross an appropriately authorized, unsafe foreign boundary.
mod assume;
mod clayout;
// The decoder turns the canonical bytes the Vesper parser (`@vesper/vsys`)
// writes back into a descriptor. The Rust parser stays as the reference the
// differential tests check it against, and as the parser where no Vesper
// object is built (wasm32).
#[cfg(any(vesper_port, test))]
mod decode;
mod foreign;
mod parser;
pub use parser::CALLEE;

pub use assume::{
    Assumption, AssumptionCheck, BoundaryReport, Checkability, DeclaredAssumption,
    GuardObservation, MAX_GUARD_BYTES, Outcome, Position,
};
pub use clayout::{C_LAYOUT_SCHEMA, CLayoutMismatch, MAX_PROBE_OUTPUT};
pub use foreign::{
    CallFailure, CheckedAddress, ForeignValue, InvalidForeignValue, PreparedCall, RawArgument,
    ValidatedReturn, ValidatedValue, ValidationError,
};
use std::{collections::BTreeSet, fmt, ops::Range, sync::Arc};

pub const SCHEMA: &str = "vesper.vsys/1";
/// Prefix naming the digest algorithm of an artifact digest or a descriptor identity.
const BLAKE3_DIGEST_PREFIX: &str = "blake3:";
/// Bytes of the little-endian `u32` length that prefixes each canonical field.
const CANONICAL_LENGTH_BYTES: usize = size_of::<u32>();
/// Canonical tags of a nullable and a non-null pointer or slice.
const CANONICAL_OPTION: &str = "option";
const CANONICAL_NONNULL: &str = "nonnull";
/// Canonical tags: the spellings `canonicalize` writes and the decoder reads.
const CANONICAL_VALUE: &str = "value";
const CANONICAL_SLICE: &str = "nocapture-slice";
const CANONICAL_SLICE_2: &str = "nocapture-slice/2";
const CANONICAL_POINTER: &str = "nocapture-pointer";
const CANONICAL_EXTERN_HANDLE: &str = "extern-handle";
const CANONICAL_CSTR_PARAM: &str = "nocapture-cstr";
const CANONICAL_CWSTR_PARAM: &str = "nocapture-cwstr";
const CANONICAL_CSTR_LIST: &str = "nocapture-cstr-list";
const CANONICAL_CALLBACK_FUNCTION: &str = "callback-function";
const CANONICAL_RETAIN: &str = "retain";
const CANONICAL_NOCAPTURE: &str = "nocapture";
const CANONICAL_PINNED: &str = "pinned-buffer";
const CANONICAL_MAPPING_LENGTH: &str = "mapping/length-from";
const CANONICAL_ERRNO: &str = "errno/after-call";
const CANONICAL_VARIADIC: &str = "variadic/from";
const CANONICAL_LINK_NAME: &str = "link-name";
const CANONICAL_UNIT: &str = "unit";
const CANONICAL_FLOAT: &str = "float";
const CANONICAL_BOOL: &str = "bool-u8";
const CANONICAL_ENUM: &str = "enum";
const CANONICAL_NULLABLE_ADDRESS: &str = "nullable-address";
const CANONICAL_ADDRESS: &str = "address";
const CANONICAL_NULLABLE_HANDLE: &str = "nullable-handle";
const CANONICAL_HANDLE: &str = "handle";
const CANONICAL_NONNULL_HANDLE: &str = "nonnull-handle";
const CANONICAL_NULLABLE_CSTR: &str = "nullable-cstr-copy";
const CANONICAL_NULLABLE_CWSTR: &str = "nullable-cwstr-copy";
const CANONICAL_DATA_MODEL: &str = "pointer64-little-endian";
const CANONICAL_STATIC: &str = "static";
const CANONICAL_DYNAMIC: &str = "dynamic";
const CANONICAL_SOME: &str = "some";
const CANONICAL_NONE: &str = "none";
const CANONICAL_CALLBACKS: &str = "callbacks";
const CANONICAL_WIRE_STRUCTS: &str = "wire-structs";
const CANONICAL_EXTERN_TYPES: &str = "extern-types";
const CANONICAL_DROP_IMPORTS: &str = "drop-imports";
const CANONICAL_MAPPINGS: &str = "mappings";
const CANONICAL_CONSTS: &str = "consts";
const CANONICAL_INTEGER: &str = "integer";
const CANONICAL_SIGNED: &str = "i";
const CANONICAL_UNSIGNED: &str = "u";
const CANONICAL_ENDIAN_NATIVE: &str = "native";
const CANONICAL_ENDIAN_LITTLE: &str = "le";
const CANONICAL_ENDIAN_BIG: &str = "be";
const CANONICAL_BYTES: &str = "bytes";
const CANONICAL_ZERO_PAD: &str = "zero-pad";
const CANONICAL_STRUCT: &str = "struct";
/// Canonical tags of a scalar and a `wire struct` pointee or element.
const CANONICAL_SCALAR: &str = "scalar";
const CANONICAL_WIRE_STRUCT: &str = "wire-struct";
/// Target triples a `.vsys` library may declare, as `Target::triple` spells them.
const TRIPLE_LINUX_X86_64: &str = "x86_64-unknown-linux-gnu";
const TRIPLE_LINUX_AARCH64: &str = "aarch64-unknown-linux-gnu";
const TRIPLE_DARWIN_AARCH64: &str = "aarch64-apple-darwin";
const TRIPLE_WINDOWS_X86_64: &str = "x86_64-pc-windows-msvc";
const TRIPLE_LINUX_RISCV64: &str = "riscv64gc-unknown-linux-gnu";

/// Work/allocation limits. Limits may be lowered, never raised above defaults.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    pub source_bytes: usize,
    pub tokens: usize,
    pub functions: usize,
    pub parameters: usize,
    pub enums: usize,
    pub variants: usize,
    pub string_bytes: usize,
    pub canonical_bytes: usize,
    /// `wire struct` declarations usable as single-pointer pointees.
    pub wire_structs: usize,
    /// Fields per `wire struct`.
    pub wire_fields: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            source_bytes: 256 * 1024,
            tokens: 32768,
            functions: 256,
            parameters: 32,
            enums: 64,
            variants: 256,
            string_bytes: 4096,
            canonical_bytes: 1024 * 1024,
            wire_structs: 64,
            wire_fields: 256,
        }
    }
}
impl Limits {
    fn check(self) -> Result<Self, Error> {
        let hard = Self::default();
        for (value, cap) in [
            (self.source_bytes, hard.source_bytes),
            (self.tokens, hard.tokens),
            (self.functions, hard.functions),
            (self.parameters, hard.parameters),
            (self.enums, hard.enums),
            (self.variants, hard.variants),
            (self.string_bytes, hard.string_bytes),
            (self.canonical_bytes, hard.canonical_bytes),
            (self.wire_structs, hard.wire_structs),
            (self.wire_fields, hard.wire_fields),
        ] {
            if value == 0 || value > cap {
                return Err(Error::new(ErrorKind::Limit, 0..0, "invalid parser limits"));
            }
        }
        Ok(self)
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorKind {
    Syntax,
    Limit,
    Duplicate,
    Unsupported,
    Target,
    Link,
    Type,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Error {
    pub kind: ErrorKind,
    pub span: Range<usize>,
    pub message: String,
}
impl Error {
    fn new(kind: ErrorKind, span: Range<usize>, message: impl Into<String>) -> Self {
        Self {
            kind,
            span,
            message: message.into(),
        }
    }
}
impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{} at {}..{}",
            self.message, self.span.start, self.span.end
        )
    }
}
impl std::error::Error for Error {}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Target {
    LinuxX86_64,
    LinuxAarch64,
    DarwinAarch64,
    WindowsX86_64,
    LinuxRiscv64,
}
impl Target {
    pub fn triple(self) -> &'static str {
        match self {
            Self::LinuxX86_64 => TRIPLE_LINUX_X86_64,
            Self::LinuxAarch64 => TRIPLE_LINUX_AARCH64,
            Self::DarwinAarch64 => TRIPLE_DARWIN_AARCH64,
            Self::WindowsX86_64 => TRIPLE_WINDOWS_X86_64,
            Self::LinuxRiscv64 => TRIPLE_LINUX_RISCV64,
        }
    }
    pub fn convention(self) -> CallingConvention {
        match self {
            Self::LinuxX86_64 => CallingConvention::SysV64,
            Self::LinuxAarch64 => CallingConvention::Aapcs64,
            Self::DarwinAarch64 => CallingConvention::Darwin64,
            Self::WindowsX86_64 => CallingConvention::Win64,
            Self::LinuxRiscv64 => CallingConvention::Lp64d,
        }
    }
    pub fn pointer_bits(self) -> u8 {
        64
    }
    pub fn little_endian(self) -> bool {
        true
    }
    pub fn is_host(self) -> bool {
        // Architecture and OS alone also match GNU x32/AArch64 ILP32 builds.
        // Every accepted descriptor has a 64-bit little-endian data model.
        if !cfg!(all(target_pointer_width = "64", target_endian = "little")) {
            return false;
        }
        match self {
            Self::LinuxX86_64 => cfg!(all(
                target_os = "linux",
                target_arch = "x86_64",
                target_env = "gnu"
            )),
            Self::LinuxAarch64 => cfg!(all(
                target_os = "linux",
                target_arch = "aarch64",
                target_env = "gnu"
            )),
            Self::DarwinAarch64 => cfg!(all(target_os = "macos", target_arch = "aarch64")),
            Self::WindowsX86_64 => cfg!(all(
                target_os = "windows",
                target_arch = "x86_64",
                target_env = "msvc"
            )),
            Self::LinuxRiscv64 => cfg!(all(
                target_os = "linux",
                target_arch = "riscv64",
                target_env = "gnu"
            )),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallingConvention {
    SysV64,
    Aapcs64,
    Darwin64,
    Win64,
    Lp64d,
}
impl CallingConvention {
    pub fn name(self) -> &'static str {
        match self {
            Self::SysV64 => "sysv64",
            Self::Aapcs64 => "aapcs64",
            Self::Darwin64 => "darwin64",
            Self::Win64 => "win64",
            Self::Lp64d => "lp64d",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LinkMode {
    Static,
    Dynamic,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkDescriptor {
    mode: LinkMode,
    name: String,
    artifact_blake3: [u8; blake3::OUT_LEN],
    header: Option<String>,
    pkg_config: Option<String>,
}
impl LinkDescriptor {
    pub fn mode(&self) -> LinkMode {
        self.mode
    }
    pub fn name(&self) -> &str {
        &self.name
    }
    /// Expected artifact content hash, not a proof of origin or actual linkage.
    pub fn artifact_blake3(&self) -> &[u8; blake3::OUT_LEN] {
        &self.artifact_blake3
    }
    pub fn header(&self) -> Option<&str> {
        self.header.as_deref()
    }
    pub fn pkg_config(&self) -> Option<&str> {
        self.pkg_config.as_deref()
    }
    /// Compare concrete library bytes with the declared content digest. This
    /// establishes content equality only, not provenance, authority or safety.
    pub fn verify_artifact(&self, bytes: &[u8]) -> Result<(), ArtifactMismatch> {
        let actual = crate::blake3_digest(bytes);
        if actual == self.artifact_blake3 {
            Ok(())
        } else {
            Err(ArtifactMismatch {
                expected: self.artifact_blake3,
                actual,
            })
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtifactMismatch {
    pub expected: [u8; blake3::OUT_LEN],
    pub actual: [u8; blake3::OUT_LEN],
}
impl fmt::Display for ArtifactMismatch {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "foreign artifact content differs from the declared BLAKE3 digest"
        )
    }
}
impl std::error::Error for ArtifactMismatch {}
/// A floating-point carrier: C `float` or `double`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Float {
    F32,
    F64,
}
impl Float {
    pub fn name(self) -> &'static str {
        match self {
            Float::F32 => "f32",
            Float::F64 => "f64",
        }
    }
    pub fn bits(self) -> u32 {
        match self {
            Float::F32 => 32,
            Float::F64 => 64,
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scalar {
    U8,
    I8,
    U16,
    I16,
    U32,
    I32,
    U64,
    I64,
    Usize,
}
impl Scalar {
    pub fn bits(self) -> u8 {
        match self {
            Self::U8 | Self::I8 => 8,
            Self::U16 | Self::I16 => 16,
            Self::U32 | Self::I32 => 32,
            Self::U64 | Self::I64 | Self::Usize => 64,
        }
    }
    /// Bytes of the carrier: its size, and its alignment as a pointee.
    pub fn bytes(self) -> usize {
        usize::from(self.bits()) / crate::BITS_PER_BYTE
    }
    pub fn signed(self) -> bool {
        matches!(self, Self::I8 | Self::I16 | Self::I32 | Self::I64)
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::U8 => "u8",
            Self::I8 => "i8",
            Self::U16 => "u16",
            Self::I16 => "i16",
            Self::U32 => "u32",
            Self::I32 => "i32",
            Self::U64 => "u64",
            Self::I64 => "i64",
            Self::Usize => "usize",
        }
    }
}
/// Immutable enum data is shared across all parameter/return occurrences.
/// Cloning a descriptor never expands its variant table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnumDescriptor {
    shared: Arc<EnumData>,
}
#[derive(Debug, PartialEq, Eq)]
struct EnumData {
    name: String,
    scalar: Scalar,
    variants: Vec<(String, u64)>,
}
impl EnumDescriptor {
    fn new(name: String, scalar: Scalar, variants: Vec<(String, u64)>) -> Self {
        Self {
            shared: Arc::new(EnumData {
                name,
                scalar,
                variants,
            }),
        }
    }
    pub fn name(&self) -> &str {
        &self.shared.name
    }
    pub fn scalar(&self) -> Scalar {
        self.shared.scalar
    }
    pub fn variants(&self) -> &[(String, u64)] {
        &self.shared.variants
    }
}
/// A typed integer constant declared inside a `.vsys` library (`const NAME: <int> = <value>;`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConstDescriptor {
    name: String,
    scalar: Scalar,
    value: i128,
}
impl ConstDescriptor {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn scalar(&self) -> Scalar {
        self.scalar
    }
    pub fn value(&self) -> i128 {
        self.value
    }
}
/// Logical validity refinements over explicitly specified total-bit C carriers.
/// Bool uses uint8_t, enums their stated unsigned integer, never C `_Bool`/enum.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ValueType {
    Unit,
    Scalar(Scalar),
    /// An IEEE 754 `f32`/`f64`, passed and returned in a floating-point
    /// register exactly as C passes `float`/`double`.
    Float(Float),
    Bool,
    Enum(EnumDescriptor),
    Address {
        pointee: Scalar,
        nullable: bool,
    },
    /// An opaque handle of a `linear`/`affine extern type`, as a result
    /// (`ForeignVal[H]`, or `ForeignVal[Option[H]]` when `nullable`). One
    /// pointer-sized word; `NULL` is no handle. Never a by-value parameter:
    /// handle parameters are [`ParameterType::Handle`].
    Handle {
        handle: ExternTypeDescriptor,
        nullable: bool,
    },
    /// `ForeignVal[NonNull[H]]`: a handle result the library promises is
    /// never `NULL`. Source code receives `H` itself, with no error arm; a
    /// `NULL` breaks the promise and traps at the call site.
    NonNullHandle {
        handle: ExternTypeDescriptor,
    },
    /// `ForeignVal[Option[CStr]]`: a `const char *` result the library
    /// keeps (as `getenv`, `readdir`'s names or `strerror` return one). The
    /// call copies the bytes before the NUL into a fresh `ChunkSeq[u8]`
    /// right after C returns, so source code receives
    /// `Option[ChunkSeq[u8]]`; `NULL` is `None`. C keeps its string.
    CStr,
    /// `ForeignVal[Option[CWStr]]`: a borrowed NUL-terminated UTF-16 C
    /// string returned by a library (`NULL` or `const wchar_t *`).
    /// Copies code units before `0u16` into a fresh `ChunkSeq[u16]`.
    CWStr,
}
/// Whether an `extern type`'s handles must be finalized.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Linearity {
    /// `affine extern type`: a handle may be dropped without a call.
    Affine,
    /// `linear extern type`: every handle reaches exactly one `sink` import.
    Linear,
    /// `callback Name(..)`: a C function pointer of that signature, which
    /// Vesper holds as a copyable word and calls with `Lib::Name(h, ..)`.
    Callback,
}
impl Linearity {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::Affine => "affine",
            Self::Linear => "linear",
            Self::Callback => "callback",
        }
    }
}
/// A `linear extern type H;` or `affine extern type H;` declaration: an
/// opaque foreign object the library owns, held by Vesper as one word.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternTypeDescriptor {
    name: String,
    linearity: Linearity,
    /// `affine extern type H drop f;`: the import `f(sink h: H) ->
    /// ForeignVal[Unit]` runs whenever a handle is dropped.
    drop: Option<String>,
    /// `linear extern mapping M[T];`: foreign memory of `T` elements that
    /// Vesper views in place. Its value is an address and a length.
    mapping: Option<Scalar>,
}
impl ExternTypeDescriptor {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn linearity(&self) -> Linearity {
        self.linearity
    }
    /// The drop import of an affine type, if it declares one.
    pub fn drop_import(&self) -> Option<&str> {
        self.drop.as_deref()
    }
    /// The element type of a `linear extern mapping M[T];`, or `None` for an
    /// opaque handle type. C receives a mapping as `(T *data, size_t len)`
    /// in every parameter mode.
    pub fn mapping(&self) -> Option<Scalar> {
        self.mapping
    }
}
/// How a handle parameter is passed. The C callee always receives the
/// handle word itself; the mode is the source-side contract.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HandleAccess {
    /// `in h: H`: a shared loan; the handle stays the caller's.
    In,
    /// `inout h: H`: an exclusive loan; the foreign object may change.
    Inout,
    /// `sink h: H`: the handle is consumed. A `sink` import is a finalizer.
    Sink,
}
impl HandleAccess {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Inout => "inout",
            Self::Sink => "sink",
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Access {
    In,
    Inout,
}
impl Access {
    fn keyword(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Inout => "inout",
        }
    }
}
/// Direction of a single-element `nocapture` pointer parameter.
///
/// `In` is a shared (const) pointee the callee only reads. `Out` is a unique
/// pointee the callee must write before returning and must not read first;
/// `Inout` is a unique pointee the callee may read and write. The direction is
/// a declared contract: nothing here observes what foreign code does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PointerAccess {
    In,
    Out,
    Inout,
}
impl PointerAccess {
    pub fn keyword(self) -> &'static str {
        match self {
            Self::In => "in",
            Self::Out => "out",
            Self::Inout => "inout",
        }
    }
    /// Whether the foreign callee may write through the pointer.
    pub fn writes(self) -> bool {
        !matches!(self, Self::In)
    }
}
/// A `wire struct` declared in a `.vsys` library and compiled by
/// [`crate::Registry`]: zero implicit padding, total bit validity.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WireStructDescriptor {
    shared: Arc<WireStructData>,
}
#[derive(Debug, PartialEq, Eq)]
struct WireStructData {
    declaration: crate::Declaration,
    layout: crate::WireLayout,
}
impl WireStructDescriptor {
    pub fn name(&self) -> &str {
        &self.shared.declaration.name
    }
    /// The declaration as written (field order significant).
    pub fn declaration(&self) -> &crate::Declaration {
        &self.shared.declaration
    }
    /// The checked byte layout, including nested structs.
    pub fn layout(&self) -> &crate::WireLayout {
        &self.shared.layout
    }
}
/// What a single-element pointer parameter points to, or the element type of
/// a `CSlice`: a total-bit integer or a `wire struct`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pointee {
    /// One total-bit integer with its natural C alignment.
    Scalar(Scalar),
    /// One `wire struct` with its compiled layout.
    Struct(WireStructDescriptor),
}
impl Pointee {
    /// Exact byte size of the pointee.
    pub fn size(&self) -> usize {
        match self {
            Self::Scalar(s) => s.bytes(),
            Self::Struct(w) => w.layout().size(),
        }
    }
    /// Required address alignment of the pointee.
    pub fn alignment(&self) -> usize {
        match self {
            Self::Scalar(s) => s.bytes(),
            Self::Struct(w) => w.layout().alignment(),
        }
    }
    pub fn name(&self) -> &str {
        match self {
            Self::Scalar(s) => s.name(),
            Self::Struct(w) => w.name(),
        }
    }
}
/// Typed layout of one single-element pointer parameter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PointerLayout {
    pub size: usize,
    pub alignment: usize,
    pub access: PointerAccess,
    pub nullable: bool,
}
/// Typed layout of one pointer/length slice parameter. The byte stride of the
/// C array is `element_size`; the base address must be `alignment`-aligned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SliceLayout {
    pub element_size: usize,
    pub alignment: usize,
    pub access: Access,
    pub nullable: bool,
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ParameterType {
    Value(ValueType),
    /// A borrowed, noncapturing pointer followed by element count (`size_t`).
    /// Elements are total-bit integers or `wire struct`s. `nullable` only
    /// when declared `Option[CSlice[T]]`; then `(NULL, 0)` means `None`.
    Slice {
        element: Pointee,
        access: Access,
        nullable: bool,
    },
    /// A borrowed, noncapturing pointer to exactly one scalar or wire struct,
    /// passed as one C pointer. `nullable` only when declared `Option[T]`.
    Pointer {
        pointee: Pointee,
        access: PointerAccess,
        nullable: bool,
    },
    /// An opaque `extern type` handle, passed as its one-word value.
    Handle {
        handle: ExternTypeDescriptor,
        access: HandleAccess,
    },
    /// `nocapture in argv: CStrList`: a borrowed, noncapturing pointer to a
    /// NULL-terminated array of NUL-terminated strings (`char *const
    /// argv[]`). In source it takes one `Slice[u8]` holding the strings one
    /// after another, each ended by a NUL byte (a last one without its NUL
    /// is ended too); the lowering copies the bytes and builds the array,
    /// both freed after the call. It never refuses a call.
    CStrList,
    /// `nocapture in s: CStr`: a borrowed, noncapturing pointer to a
    /// NUL-terminated byte string, passed as one C pointer. The caller's
    /// bytes are copied into a fresh buffer with the terminator appended; an
    /// argument holding a NUL byte is refused before the call.
    CStr,
    /// `nocapture in s: CWStr`: a borrowed NUL-terminated UTF-16 C string
    /// (`LPCWSTR`). Lowered from `Slice[u16]`; an argument holding `0u16`
    /// is refused before the call.
    CWStr,
    /// `nocapture f: Cb` or `retain f: Cb`: a Vesper function handed to C as
    /// a pointer of the callback type `Cb` (a compiler-generated C-ABI
    /// trampoline). `nocapture` C calls it only during the call; `retain`
    /// C may keep it and call it later, from any thread.
    Function {
        callback: ExternTypeDescriptor,
        retain: bool,
    },
    /// `in b: Pinned[T]` or `inout b: Pinned[T]`: a Vesper buffer whose
    /// address C may keep after the call, until the program releases the
    /// buffer. Passed as `(T *data, size_t len)`.
    Pinned {
        element: Scalar,
        access: Access,
    },
}
impl ParameterType {
    /// Size, alignment and direction of a single-element pointer parameter.
    pub fn pointer_layout(&self) -> Option<PointerLayout> {
        match self {
            Self::Pointer {
                pointee,
                access,
                nullable,
            } => Some(PointerLayout {
                size: pointee.size(),
                alignment: pointee.alignment(),
                access: *access,
                nullable: *nullable,
            }),
            _ => None,
        }
    }
    /// Element size, alignment, direction and nullability of a slice.
    pub fn slice_layout(&self) -> Option<SliceLayout> {
        match self {
            Self::Slice {
                element,
                access,
                nullable,
            } => Some(SliceLayout {
                element_size: element.size(),
                alignment: element.alignment(),
                access: *access,
                nullable: *nullable,
            }),
            _ => None,
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParameterDescriptor {
    name: String,
    ty: ParameterType,
}
impl ParameterDescriptor {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn ty(&self) -> &ParameterType {
        &self.ty
    }
}
/// Raw machine ABI carrier. Pointer constness/access stays in ParameterType.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AbiType {
    Integer(Scalar),
    Pointer,
    /// A floating-point register value.
    Float(Float),
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AbiSignature {
    pub convention: CallingConvention,
    /// Machine argument words, including any [`Variadic::padding`].
    pub parameters: Vec<AbiType>,
    pub result: Option<AbiType>,
    /// Where a variadic function's variadic words start (`None` when it is
    /// not variadic).
    pub variadic: Option<Variadic>,
}
/// The variadic tail of a C call (`fn f(a: i32, ..., b: i64)`).
///
/// Linux (SysV, AAPCS64, LP64D) and Win64 pass variadic arguments exactly like
/// fixed ones. Apple arm64 passes every variadic argument on the stack, in
/// 8-byte slots, so a fixed signature that puts them in registers is wrong
/// there: `padding` zero words fill the eight integer argument registers
/// first, so the variadic words land at `[sp]` as the callee's `va_arg`
/// expects. The words `parameters[first - padding..first]` are that
/// padding; the caller passes zeros for them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Variadic {
    /// Index in `parameters` of the first variadic word.
    pub first: usize,
    /// Zero words inserted right before `first`.
    pub padding: usize,
}
/// Integer argument registers of the AAPCS64 (`x0`-`x7`).
const ARM64_INTEGER_ARGUMENT_REGISTERS: usize = 8;
/// Floating-point argument registers of the RISC-V LP64D convention
/// (`fa0`-`fa7`).
const LP64D_FLOAT_ARGUMENT_REGISTERS: usize = 8;
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FunctionDescriptor {
    symbol: String,
    parameters: Vec<ParameterDescriptor>,
    result: ValueType,
    convention: CallingConvention,
    errno: bool,
    variadic: Option<usize>,
    /// `#[link_name = "sym"]`: the C symbol, when it is not `symbol`.
    link_name: Option<String>,
    /// A `callback` type's call: the C function pointer is the first
    /// parameter (a handle of the callback type), not a symbol.
    indirect: bool,
    /// `-> ForeignVal[Option[M[len]]]`: the index of the parameter that
    /// gives a mapping result's length in elements.
    mapping_length: Option<usize>,
}
impl FunctionDescriptor {
    /// The C symbol a direct call imports: `#[link_name]`, or the
    /// declared name.
    pub fn link_symbol(&self) -> &str {
        self.link_name.as_deref().unwrap_or(&self.symbol)
    }
    /// `#[link_name = "sym"]`, when declared.
    pub fn link_name(&self) -> Option<&str> {
        self.link_name.as_deref()
    }
    /// Whether this is the call of a `callback` type: the callee is the
    /// pointer in the first parameter, and [`Self::abi`] leaves it out.
    pub fn is_indirect(&self) -> bool {
        self.indirect
    }
    /// The parameter giving the length of a mapping result
    /// (`ForeignVal[Option[M[len]]]`), if the result is a mapping.
    pub fn mapping_length(&self) -> Option<usize> {
        self.mapping_length
    }
    /// Whether any parameter or the result is foreign memory Vesper views
    /// in place (a mapping or a pinned buffer).
    pub fn uses_foreign_memory(&self) -> bool {
        self.mapping_length.is_some()
            || self.parameters.iter().any(|p| match &p.ty {
                ParameterType::Pinned { .. } => true,
                ParameterType::Handle { handle, .. } => handle.mapping.is_some(),
                _ => false,
            })
    }
    /// Index of the first variadic parameter (`None` unless declared with
    /// `...`).
    pub fn variadic_from(&self) -> Option<usize> {
        self.variadic
    }
    pub fn symbol(&self) -> &str {
        &self.symbol
    }
    pub fn parameters(&self) -> &[ParameterDescriptor] {
        &self.parameters
    }
    pub fn result(&self) -> &ValueType {
        &self.result
    }
    /// `-> ForeignVal[T] errno`: the thread's OS error code (`errno`, or
    /// `GetLastError()` on Windows) is read right after the call returns.
    pub fn reads_errno(&self) -> bool {
        self.errno
    }
    /// Whether any parameter is a `CStr` or `CWStr`, so the call may be refused.
    pub fn takes_cstr(&self) -> bool {
        self.parameters
            .iter()
            .any(|p| matches!(p.ty, ParameterType::CStr | ParameterType::CWStr))
    }
    pub fn abi(&self) -> AbiSignature {
        let mut parameters = vec![];
        let mut variadic = None;
        for (index, p) in self.parameters.iter().enumerate() {
            if self.indirect && index == 0 {
                continue;
            }
            if self.variadic == Some(index) {
                // The fixed integer and pointer words so far are exactly
                // the integer registers they use; floats take `v0`-`v7`.
                let integers = parameters
                    .iter()
                    .filter(|t| !matches!(t, AbiType::Float(_)))
                    .count();
                let padding = match self.convention {
                    CallingConvention::Darwin64 => {
                        ARM64_INTEGER_ARGUMENT_REGISTERS.saturating_sub(integers)
                    }
                    CallingConvention::SysV64
                    | CallingConvention::Aapcs64
                    | CallingConvention::Win64
                    | CallingConvention::Lp64d => 0,
                };
                parameters.extend(std::iter::repeat_n(AbiType::Integer(Scalar::U64), padding));
                variadic = Some(Variadic {
                    first: parameters.len(),
                    padding,
                });
            }
            match &p.ty {
                ParameterType::Value(t) => {
                    parameters.push(carrier(t).expect("validated non-unit parameter"))
                }
                ParameterType::Slice { .. } | ParameterType::Pinned { .. } => {
                    parameters.push(AbiType::Pointer);
                    parameters.push(AbiType::Integer(Scalar::Usize));
                }
                ParameterType::Handle { handle, .. } if handle.mapping.is_some() => {
                    parameters.push(AbiType::Pointer);
                    parameters.push(AbiType::Integer(Scalar::Usize));
                }
                ParameterType::Pointer { .. }
                | ParameterType::Handle { .. }
                | ParameterType::CStr
                | ParameterType::CWStr
                | ParameterType::CStrList
                | ParameterType::Function { .. } => parameters.push(AbiType::Pointer),
            }
        }
        AbiSignature {
            convention: self.convention,
            parameters,
            result: carrier(&self.result),
            variadic,
        }
    }
}
fn carrier(t: &ValueType) -> Option<AbiType> {
    Some(match t {
        ValueType::Unit => return None,
        ValueType::Scalar(s) => AbiType::Integer(*s),
        ValueType::Float(f) => AbiType::Float(*f),
        ValueType::Bool => AbiType::Integer(Scalar::U8),
        ValueType::Enum(e) => AbiType::Integer(e.scalar()),
        ValueType::Address { .. }
        | ValueType::Handle { .. }
        | ValueType::NonNullHandle { .. }
        | ValueType::CStr
        | ValueType::CWStr => AbiType::Pointer,
    })
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DescriptorId([u8; blake3::OUT_LEN]);
impl DescriptorId {
    pub fn digest(&self) -> &[u8; blake3::OUT_LEN] {
        &self.0
    }
}
impl fmt::Display for DescriptorId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{SCHEMA}:{BLAKE3_DIGEST_PREFIX}")?;
        for b in self.0 {
            write!(f, "{b:02x}")?;
        }
        Ok(())
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryDescriptor {
    name: String,
    target: Target,
    link: LinkDescriptor,
    enums: Vec<EnumDescriptor>,
    wire_structs: Vec<WireStructDescriptor>,
    extern_types: Vec<ExternTypeDescriptor>,
    functions: Vec<FunctionDescriptor>,
    consts: Vec<ConstDescriptor>,
    canonical: Vec<u8>,
    identity: DescriptorId,
}
impl LibraryDescriptor {
    pub fn name(&self) -> &str {
        &self.name
    }
    pub fn target(&self) -> Target {
        self.target
    }
    pub fn link(&self) -> &LinkDescriptor {
        &self.link
    }
    pub fn enums(&self) -> &[EnumDescriptor] {
        &self.enums
    }
    pub fn functions(&self) -> &[FunctionDescriptor] {
        &self.functions
    }
    /// Declared `wire struct` pointees, sorted by name.
    pub fn wire_structs(&self) -> &[WireStructDescriptor] {
        &self.wire_structs
    }
    /// Declared `linear`/`affine extern type`s, sorted by name.
    pub fn extern_types(&self) -> &[ExternTypeDescriptor] {
        &self.extern_types
    }
    pub fn extern_type(&self, name: &str) -> Option<&ExternTypeDescriptor> {
        self.extern_types.iter().find(|t| t.name() == name)
    }
    /// Declared integer constants, sorted by name.
    pub fn consts(&self) -> &[ConstDescriptor] {
        &self.consts
    }
    pub fn constant(&self, name: &str) -> Option<&ConstDescriptor> {
        self.consts
            .binary_search_by(|c| c.name.as_str().cmp(name))
            .ok()
            .map(|i| &self.consts[i])
    }
    pub fn wire_struct(&self, name: &str) -> Option<&WireStructDescriptor> {
        self.wire_structs.iter().find(|w| w.name() == name)
    }
    pub fn function(&self, symbol: &str) -> Option<&FunctionDescriptor> {
        self.functions
            .binary_search_by(|f| f.symbol.as_str().cmp(symbol))
            .ok()
            .map(|i| &self.functions[i])
    }
    pub fn canonical_bytes(&self) -> &[u8] {
        &self.canonical
    }
    pub fn identity(&self) -> DescriptorId {
        self.identity
    }
}
/// Parse, validate and canonicalize one bounded `.vsys` library.
pub fn parse(source: &str, limits: Limits) -> Result<LibraryDescriptor, Error> {
    let limits = limits.check()?;
    #[cfg(vesper_port)]
    {
        crate::port::parse_library(source, limits)
    }
    #[cfg(not(vesper_port))]
    {
        parser::parse(source, limits)
    }
}

/// The Rust parser, the reference the Vesper parser is checked against.
#[cfg(test)]
pub(crate) fn parse_reference(source: &str, limits: Limits) -> Result<LibraryDescriptor, Error> {
    parser::parse(source, limits.check()?)
}

/// The descriptor the canonical bytes `canonicalize` wrote spell.
#[cfg(vesper_port)]
pub(crate) fn decode_canonical(bytes: &[u8]) -> Result<LibraryDescriptor, Error> {
    decode::library(bytes)
}

/// An error the Vesper parser reported, with the kind it numbers.
#[cfg(vesper_port)]
pub(crate) fn refusal(kind: ErrorKind, span: Range<usize>, message: String) -> Error {
    Error::new(kind, span, message)
}

fn canonicalize(library: &LibraryDescriptor, limit: usize) -> Result<Vec<u8>, Error> {
    struct Encoder {
        bytes: Vec<u8>,
        limit: usize,
    }
    impl Encoder {
        fn bytes(&mut self, bytes: &[u8]) -> Result<(), Error> {
            let length = u32::try_from(bytes.len())
                .map_err(|_| Error::new(ErrorKind::Limit, 0..0, "canonical field too large"))?;
            if self
                .bytes
                .len()
                .checked_add(CANONICAL_LENGTH_BYTES)
                .and_then(|n| n.checked_add(bytes.len()))
                .is_none_or(|n| n > self.limit)
            {
                return Err(Error::new(
                    ErrorKind::Limit,
                    0..0,
                    "canonical descriptor budget exceeded",
                ));
            }
            self.bytes.extend_from_slice(&length.to_le_bytes());
            self.bytes.extend_from_slice(bytes);
            Ok(())
        }
        fn text(&mut self, text: &str) -> Result<(), Error> {
            self.bytes(text.as_bytes())
        }
        fn count(&mut self, count: usize) -> Result<(), Error> {
            self.bytes(&(count as u64).to_le_bytes())
        }
        fn optional(&mut self, text: Option<&str>) -> Result<(), Error> {
            self.text(if text.is_some() {
                CANONICAL_SOME
            } else {
                CANONICAL_NONE
            })?;
            if let Some(t) = text {
                self.text(t)?;
            }
            Ok(())
        }
        /// One function's declaration: name, parameters, result and the
        /// suffixes appended only when declared.
        fn function(&mut self, f: &FunctionDescriptor) -> Result<(), Error> {
            let e = self;
            e.text(&f.symbol)?;
            e.count(f.parameters.len())?;
            for p in &f.parameters {
                e.text(&p.name)?;
                match &p.ty {
                    ParameterType::Value(t) => {
                        e.text(CANONICAL_VALUE)?;
                        e.value(t)?;
                    }
                    ParameterType::Slice {
                        element,
                        access,
                        nullable,
                    } => {
                        let access = access.keyword();
                        match (element, nullable) {
                            // The original form keeps its exact canonical bytes.
                            (Pointee::Scalar(s), false) => {
                                e.text(CANONICAL_SLICE)?;
                                e.text(access)?;
                                e.text(s.name())?;
                            }
                            _ => {
                                e.text(CANONICAL_SLICE_2)?;
                                e.text(access)?;
                                e.text(if *nullable {
                                    CANONICAL_OPTION
                                } else {
                                    CANONICAL_NONNULL
                                })?;
                                match element {
                                    Pointee::Scalar(s) => {
                                        e.text(CANONICAL_SCALAR)?;
                                        e.text(s.name())?;
                                    }
                                    Pointee::Struct(w) => {
                                        e.text(CANONICAL_WIRE_STRUCT)?;
                                        e.text(w.name())?;
                                    }
                                }
                            }
                        }
                    }
                    ParameterType::Pointer {
                        pointee,
                        access,
                        nullable,
                    } => {
                        e.text(CANONICAL_POINTER)?;
                        e.text(access.keyword())?;
                        e.text(if *nullable {
                            CANONICAL_OPTION
                        } else {
                            CANONICAL_NONNULL
                        })?;
                        match pointee {
                            Pointee::Scalar(s) => {
                                e.text(CANONICAL_SCALAR)?;
                                e.text(s.name())?;
                            }
                            Pointee::Struct(w) => {
                                e.text(CANONICAL_WIRE_STRUCT)?;
                                e.text(w.name())?;
                            }
                        }
                    }
                    ParameterType::Handle { handle, access } => {
                        e.text(CANONICAL_EXTERN_HANDLE)?;
                        e.text(access.keyword())?;
                        e.text(handle.name())?;
                    }
                    ParameterType::CStr => e.text(CANONICAL_CSTR_PARAM)?,
                    ParameterType::CWStr => e.text(CANONICAL_CWSTR_PARAM)?,
                    ParameterType::CStrList => e.text(CANONICAL_CSTR_LIST)?,
                    ParameterType::Function { callback, retain } => {
                        e.text(CANONICAL_CALLBACK_FUNCTION)?;
                        e.text(if *retain {
                            CANONICAL_RETAIN
                        } else {
                            CANONICAL_NOCAPTURE
                        })?;
                        e.text(callback.name())?;
                    }
                    ParameterType::Pinned { element, access } => {
                        e.text(CANONICAL_PINNED)?;
                        e.text(access.keyword())?;
                        e.text(element.name())?;
                    }
                }
            }
            e.value(&f.result)?;
            // Appended only when declared, like `errno`.
            if let Some(length) = f.mapping_length {
                e.text(CANONICAL_MAPPING_LENGTH)?;
                e.count(length)?;
            }
            // Appended only when declared, so other functions keep their bytes.
            if f.errno {
                e.text(CANONICAL_ERRNO)?;
            }
            if let Some(first) = f.variadic {
                e.text(CANONICAL_VARIADIC)?;
                e.count(first)?;
            }
            if let Some(link) = &f.link_name {
                e.text(CANONICAL_LINK_NAME)?;
                e.text(link)?;
            }
            Ok(())
        }
        fn value(&mut self, t: &ValueType) -> Result<(), Error> {
            match t {
                ValueType::Unit => self.text(CANONICAL_UNIT),
                ValueType::Scalar(s) => {
                    self.text(CANONICAL_SCALAR)?;
                    self.text(s.name())
                }
                ValueType::Float(f) => {
                    self.text(CANONICAL_FLOAT)?;
                    self.text(f.name())
                }
                ValueType::Bool => self.text(CANONICAL_BOOL),
                ValueType::Enum(e) => {
                    self.text(CANONICAL_ENUM)?;
                    self.text(e.name())
                }
                ValueType::Address { pointee, nullable } => {
                    self.text(if *nullable {
                        CANONICAL_NULLABLE_ADDRESS
                    } else {
                        CANONICAL_ADDRESS
                    })?;
                    self.text(pointee.name())
                }
                ValueType::Handle { handle, nullable } => {
                    self.text(if *nullable {
                        CANONICAL_NULLABLE_HANDLE
                    } else {
                        CANONICAL_HANDLE
                    })?;
                    self.text(handle.name())
                }
                ValueType::NonNullHandle { handle } => {
                    self.text(CANONICAL_NONNULL_HANDLE)?;
                    self.text(handle.name())
                }
                ValueType::CStr => self.text(CANONICAL_NULLABLE_CSTR),
                ValueType::CWStr => self.text(CANONICAL_NULLABLE_CWSTR),
            }
        }
    }
    let mut e = Encoder {
        bytes: vec![],
        limit,
    };
    e.text(SCHEMA)?;
    e.text(&library.name)?;
    e.text(library.target.triple())?;
    e.text(library.target.convention().name())?;
    e.text(CANONICAL_DATA_MODEL)?;
    e.text(match library.link.mode {
        LinkMode::Static => CANONICAL_STATIC,
        LinkMode::Dynamic => CANONICAL_DYNAMIC,
    })?;
    e.text(&library.link.name)?;
    e.bytes(&library.link.artifact_blake3)?;
    e.optional(library.link.header.as_deref())?;
    e.optional(library.link.pkg_config.as_deref())?;
    e.count(library.enums.len())?;
    for enumeration in &library.enums {
        e.text(enumeration.name())?;
        e.text(enumeration.scalar().name())?;
        e.count(enumeration.variants().len())?;
        for (name, value) in enumeration.variants() {
            e.text(name)?;
            e.bytes(&value.to_le_bytes())?;
        }
    }
    let direct: Vec<&FunctionDescriptor> =
        library.functions.iter().filter(|f| !f.indirect).collect();
    let callbacks: Vec<&FunctionDescriptor> =
        library.functions.iter().filter(|f| f.indirect).collect();
    e.count(direct.len())?;
    for f in direct {
        e.function(f)?;
    }
    // Appended only when present, so other libraries keep their bytes: each
    // callback's call, whose first parameter is the pointer itself.
    if !callbacks.is_empty() {
        e.text(CANONICAL_CALLBACKS)?;
        e.count(callbacks.len())?;
        for f in callbacks {
            e.function(f)?;
        }
    }
    // Appended only when present, so descriptors without wire structs keep
    // the exact canonical bytes (and identities) of the earlier schema.
    if !library.wire_structs.is_empty() {
        e.text(CANONICAL_WIRE_STRUCTS)?;
        e.count(library.wire_structs.len())?;
        for w in &library.wire_structs {
            let d = w.declaration();
            e.text(&d.name)?;
            e.bytes(&(w.layout().size() as u64).to_le_bytes())?;
            e.bytes(&(w.layout().alignment() as u64).to_le_bytes())?;
            e.count(d.fields.len())?;
            for field in &d.fields {
                e.text(&field.name)?;
                match &field.ty {
                    crate::WireType::Integer(i) => {
                        e.text(CANONICAL_INTEGER)?;
                        e.text(if i.signed {
                            CANONICAL_SIGNED
                        } else {
                            CANONICAL_UNSIGNED
                        })?;
                        e.bytes(&i.bits.to_le_bytes())?;
                        e.text(match i.endian {
                            crate::Endian::Native => CANONICAL_ENDIAN_NATIVE,
                            crate::Endian::Little => CANONICAL_ENDIAN_LITTLE,
                            crate::Endian::Big => CANONICAL_ENDIAN_BIG,
                        })?;
                    }
                    crate::WireType::ByteArray(n) => {
                        e.text(CANONICAL_BYTES)?;
                        e.bytes(&(*n as u64).to_le_bytes())?;
                    }
                    crate::WireType::ZeroPad(n) => {
                        e.text(CANONICAL_ZERO_PAD)?;
                        e.bytes(&(*n as u64).to_le_bytes())?;
                    }
                    crate::WireType::Struct(n) => {
                        e.text(CANONICAL_STRUCT)?;
                        e.text(n)?;
                    }
                    other => {
                        return Err(Error::new(
                            ErrorKind::Type,
                            0..0,
                            format!("unexpected wire field type {other:?}"),
                        ));
                    }
                }
            }
        }
    }
    // Appended only when present, like wire structs.
    // A callback type is spelled by its call in "callbacks" above.
    let externs: Vec<&ExternTypeDescriptor> = library
        .extern_types
        .iter()
        .filter(|t| t.linearity != Linearity::Callback)
        .collect();
    if !externs.is_empty() {
        e.text(CANONICAL_EXTERN_TYPES)?;
        e.count(externs.len())?;
        for t in &externs {
            e.text(t.name())?;
            e.text(t.linearity().keyword())?;
        }
        // Appended only when declared, so libraries without drop imports
        // keep their canonical bytes.
        if externs.iter().any(|t| t.drop.is_some()) {
            e.text(CANONICAL_DROP_IMPORTS)?;
            for t in &externs {
                e.text(t.drop.as_deref().unwrap_or(""))?;
            }
        }
        // Appended only when declared, so libraries without mappings keep
        // their canonical bytes.
        if library.extern_types.iter().any(|t| t.mapping.is_some()) {
            e.text(CANONICAL_MAPPINGS)?;
            for t in &library.extern_types {
                e.text(t.mapping.map_or("", Scalar::name))?;
            }
        }
    }
    // Appended only when declared, so libraries without constants keep their
    // canonical bytes and descriptor identities.
    if !library.consts.is_empty() {
        e.text(CANONICAL_CONSTS)?;
        e.count(library.consts.len())?;
        for c in &library.consts {
            e.text(c.name())?;
            e.text(c.scalar().name())?;
            e.text(&c.value().to_string())?;
        }
    }
    Ok(e.bytes)
}
fn unique<'a>(values: impl IntoIterator<Item = &'a str>, message: &str) -> Result<(), Error> {
    let mut names = BTreeSet::new();
    for n in values {
        if !names.insert(n) {
            return Err(Error::new(ErrorKind::Duplicate, 0..0, message));
        }
    }
    Ok(())
}
