//! Vesper Bridge in the compiler (design §13): `.vsys` imports, `Ffi[Lib]`
//! capability effects, native foreign calls and `isolated(mpk)` trampolines.
//!
//! # Surface
//!
//! A package imports a `.vsys` library out of band, the way Loom's manifest
//! names its sys libraries and capability ceiling (§13.3): the caller hands
//! [`check_module`] an [`Imports`] set, one `.vsys` source per library, each
//! with the handler tier the package grants it ([`Handler::Direct`] or
//! [`Handler::IsolatedMpk`]). The source then names the library in two
//! places, with no new syntax:
//!
//! ```text
//! fn sum(a: u32, b: u32) -> u32 eff [Ffi[Fixture]] {
//!     Fixture::bridge_sum(a, b)
//! }
//! ```
//!
//! * `eff [Ffi[Lib]]` is the lexical capability of library `Lib`. Every
//!   foreign call needs it in the enclosing row, exactly like any other
//!   effect operation: the ordinary checker rejects a call whose row lacks
//!   it, so pure code (`eff []`) can never reach a foreign symbol. No source
//!   handler can discharge it (`handle Ffi[Lib]` is rejected); the entry
//!   function may carry it, and the package's import is what grants it.
//! * `Lib::symbol(args)` calls the `.vsys` function `symbol`.
//!
//! # Types
//!
//! | `.vsys` | source |
//! | --- | --- |
//! | `u8`..`u64`, `i8`..`i64` | the same type |
//! | `usize` | `usize` |
//! | `bool` (a `uint8_t` carrier) | `bool` |
//! | `enum E: uN { .. }` | a generated `copy enum E` |
//! | `wire struct W { .. }` | a generated `copy struct W` (padding hidden, `ByteArray[N]` as an `N`-tuple of `u8`) |
//! | `nocapture in/out/inout p: T` | `in`/`inout` argument of `T`'s source type |
//! | `Option[T]` pointer | `Option[T]` (`None` is `NULL`) |
//! | `nocapture in/inout s: CSlice[T]` | `in`/`inout` homogeneous tuple of `T` (its arity is the length) |
//! | `Option[CSlice[T]]` | `Option` of such a tuple (`None` is `(NULL, 0)`) |
//! | `ForeignVal[T]` result, `T` total | `T` |
//! | `ForeignVal[Ptr[T]]`, `ForeignVal[NullablePtr[T]]` | `Result[u64, ForeignInvalid]` (alignment checked, zero allowed only for nullable addresses) |
//! | `ForeignVal[bool]`, `ForeignVal[E]` | `Result[T, ForeignInvalid]`, validated at the boundary |
//!
//! Wire fields without a source carrier and first-class uses of a foreign
//! function are rejected with an [`FfiError`]. A slice's tuple arity is fixed
//! at each call site: the frontend checks the module once with slice
//! parameters left open, reads each slice argument's tuple type, and checks
//! the module again against one operation per distinct arity, so the World
//! the backend sees is fully concrete. The source language has no unbounded
//! arrays yet; tuples are its only fixed-length sequences.
//!
//! # Lowering
//!
//! Each imported library becomes an ordinary effect declaration (named
//! `Ffi$Lib`, which no source identifier can spell) whose operations are its
//! functions. The native backend lowers an operation of such an effect to a
//! call of the C symbol through a hook in `src/native.rs`
//! (`ffi_lowering/native.rs`): scalars are narrowed to their C carrier,
//! `in`/`inout` structs, scalars and slices are marshalled into a C-layout
//! stack buffer and copied back after the call when the callee may write
//! them. Structs and slices whose source layout already is the C layout
//! (only 64-bit native-endian fields) are passed by address without a copy.
//! Bool and enum results are validated before they become source values.
//!
//! On Linux x86-64 and AArch64 an `isolated(mpk)` import calls a typed
//! gate on a guarded stack. [`ForeignObject::isolation_source`] supplies
//! its link companion. See [`isolation`] for the protection boundary.
//!
//! Rust ownership of these types says nothing about the Vesper source typing
//! rules; those are the checker's, and the `.vsys` contract (`nocapture`,
//! direction) is trusted, not observed.
use crate::ast::*;
use crate::check::{self, Checked, World};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use std::rc::Rc;
use vesper_ffi::sys::{self, FunctionDescriptor, LibraryDescriptor, LinkMode, ParameterType};

#[path = "ffi_lowering/buffers.rs"]
mod buffers;
#[path = "ffi_lowering/cpu.rs"]
pub mod cpu;
pub mod drops;
#[path = "ffi_lowering/eval_host.rs"]
mod eval_host;
pub mod isolation;
pub use eval_host::EvalHost;
#[path = "ffi_lowering/types.rs"]
pub(crate) mod types;
use types::ParamKind;

/// Schema of a [`ForeignObject`]'s link manifest.
pub const SCHEMA: &str = "vesper.bridge-lowering/1";
/// Prefix of the effect each imported library becomes. `$` is not a source
/// identifier character, so no source declaration can collide with it.
pub const EFFECT_PREFIX: &str = "Ffi$";
/// The source capability constructor: `eff [Ffi[Lib]]`.
pub const CAPABILITY: &str = "Ffi";
/// Generated error payload of a failed boundary validation.
pub const INVALID_TYPE: &str = "ForeignInvalid";
/// Largest slice (tuple arity) a foreign call may pass.
pub const MAX_SLICE_ELEMENTS: usize = 4096;
/// The one field of a generated extern-type handle struct: the C handle
/// word. `$` is not a source identifier character, so source code can
/// never name, read, build or destructure it.
pub const HANDLE_FIELD: &str = crate::check::FOREIGN_HANDLE_FIELD;
/// Slice-length marker of a `CSlice` argument that is a source `Slice[T]`
/// lent in place as `(ptr, len)` (its length is a run-time value).
pub(crate) const SOURCE_SLICE: usize = usize::MAX;
/// Trap code of a `ForeignVal[NonNull[H]]` import that returned `NULL`.
pub const NULL_HANDLE_TRAP: u8 = 6;
/// Trap code of a `CStr` argument whose terminated copy could not be
/// allocated.
pub const CSTR_ALLOC_TRAP: u8 = 7;
/// Trap code of a mapping result whose sequence header could not be
/// allocated.
pub const MAPPING_ALLOC_TRAP: u8 = 8;

/// The Linux C library's function returning the address of `errno`.
pub(crate) const ERRNO_LOCATION_SYMBOL: &str = "__errno_location";
/// The Darwin and FreeBSD C library's function returning the address of
/// `errno`.
pub(crate) const ERROR_SYMBOL: &str = "__error";
/// The Windows function returning the calling thread's last error code.
pub(crate) const LAST_ERROR_SYMBOL: &str = "GetLastError";

/// The C function that yields the calling thread's OS error code on
/// `triple`, and whether it returns the address of `errno` (Unix) rather
/// than the code itself (`GetLastError` on Windows).
pub fn os_error_symbol(triple: &target_lexicon::Triple) -> Result<(&'static str, bool), String> {
    use target_lexicon::OperatingSystem as Os;
    match triple.operating_system {
        Os::Linux => Ok((ERRNO_LOCATION_SYMBOL, true)),
        Os::Darwin(_) | Os::MacOSX(_) | Os::IOS(_) | Os::Freebsd => Ok((ERROR_SYMBOL, true)),
        Os::Windows => Ok((LAST_ERROR_SYMBOL, false)),
        other => Err(format!(
            "`errno` results are not supported on {other} yet (Linux, macOS, FreeBSD and Windows are)"
        )),
    }
}

/// `GetLastError` for JIT code on Windows, whose symbol lookup does not
/// search kernel32.
#[cfg(windows)]
extern "C" fn jit_last_error() -> u32 {
    std::io::Error::last_os_error()
        .raw_os_error()
        .map_or(0, |e| e as u32)
}

/// Handler tier a package grants an imported library (§13.4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Handler {
    /// `unsafe handle Ffi[Lib] direct`: a plain native call.
    Direct,
    /// `handle Ffi[Lib] isolated(mpk)`: the call runs with the package's
    /// protection key revoked (Linux x86-64 PKRU or AArch64 POR_EL0).
    IsolatedMpk,
}
impl Handler {
    pub fn name(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::IsolatedMpk => "isolated(mpk)",
        }
    }
}

/// What went wrong, as a stable category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FfiErrorKind {
    /// The `.vsys` source does not parse or validate.
    Vsys,
    /// The source module does not parse.
    Parse,
    /// Two imports name the same library or declare one name differently.
    DuplicateLibrary,
    /// A generated declaration collides with a source declaration.
    NameCollision,
    /// `Ffi[Lib]` names a library that is not imported.
    UnknownLibrary,
    /// `Lib::f` names no function of the imported library.
    UnknownForeignFunction,
    /// A `.vsys` type that has no source carrier or lowering yet.
    UnsupportedType,
    /// A slice argument that is not a homogeneous tuple (or is too long).
    SliceArgument,
    /// `handle Ffi[Lib]` in source.
    ForeignHandler,
    /// A labelled `eff [l: Ffi[Lib]]` or malformed `Ffi[..]` instance.
    MalformedCapability,
    /// A foreign function used as a value instead of being called.
    ForeignValue,
    /// Source code builds, destructures or compares an extern-type handle,
    /// which only its library can create and inspect.
    HandleMisuse,
    /// Source code could grow, shrink, move or replace the memory of a
    /// pinned buffer or a mapping, whose address C may hold.
    BufferMisuse,
    /// `Realtime` code may not call foreign code (§32.2).
    Realtime,
    /// A Vesper function handed to C is not a named top-level function, or
    /// C cannot call it this way yet (§16.3, `E0831`).
    CallbackArgument,
    /// The ordinary checker rejected the elaborated module.
    Check,
    /// The library's `.vsys` target differs from the object target.
    TargetMismatch,
    /// The handler tier is not available for the target.
    IsolationUnavailable,
    /// A linked artifact's bytes differ from the declared BLAKE3 digest.
    ArtifactMismatch,
    /// The native backend failed.
    Codegen,
}

/// A typed Bridge lowering error. `span` is a source byte range when the
/// error is about the module; `diagnostics` holds the checker's errors.
#[derive(Debug, Clone, PartialEq)]
pub struct FfiError {
    pub kind: FfiErrorKind,
    pub message: String,
    pub span: Option<Span>,
    pub diagnostics: Vec<Diagnostic>,
}
impl FfiError {
    fn new(kind: FfiErrorKind, message: impl Into<String>, span: Option<Span>) -> Self {
        Self {
            kind,
            message: message.into(),
            span,
            diagnostics: vec![],
        }
    }
}
impl fmt::Display for FfiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:?}: {}", self.kind, self.message)?;
        for d in &self.diagnostics {
            write!(f, "\n  [{}] {} at {:?}", d.code, d.message, d.span)?;
        }
        Ok(())
    }
}
impl std::error::Error for FfiError {}

#[derive(Debug, Clone)]
struct Import {
    descriptor: LibraryDescriptor,
    handler: Handler,
}

/// The `.vsys` libraries a package imports, with their handler tiers.
#[derive(Debug, Clone, Default)]
pub struct Imports {
    libraries: BTreeMap<String, Import>,
    /// Static link names a package's objects provide (`[package]
    /// objects`, manuscript §16.3), each with that package.
    objects: BTreeMap<String, String>,
}
impl Imports {
    pub fn new() -> Self {
        Self::default()
    }
    /// Record that `package`'s objects provide the static library
    /// linked as `link_name`.
    pub fn provide_by_objects(&mut self, link_name: &str, package: &str) {
        self.objects
            .insert(link_name.to_owned(), package.to_owned());
    }
    /// The package whose objects provide the library linked as
    /// `link_name`, if one does.
    pub fn objects_provider(&self, link_name: &str) -> Option<&str> {
        self.objects.get(link_name).map(String::as_str)
    }
    /// Parse one bounded `.vsys` library and import it.
    pub fn add(&mut self, vsys: &str, handler: Handler) -> Result<&LibraryDescriptor, FfiError> {
        let descriptor = sys::parse(vsys, sys::Limits::default())
            .map_err(|e| FfiError::new(FfiErrorKind::Vsys, e.to_string(), None))?;
        self.add_descriptor(descriptor, handler)
    }
    /// Import an already validated library.
    pub fn add_descriptor(
        &mut self,
        descriptor: LibraryDescriptor,
        handler: Handler,
    ) -> Result<&LibraryDescriptor, FfiError> {
        let name = descriptor.name().to_owned();
        if self.libraries.contains_key(&name) {
            return Err(FfiError::new(
                FfiErrorKind::DuplicateLibrary,
                format!("library '{name}' is imported twice"),
                None,
            ));
        }
        let import = self.libraries.entry(name).or_insert(Import {
            descriptor,
            handler,
        });
        Ok(&import.descriptor)
    }
    /// Imports needed by a host binding this module's foreign calls. Include
    /// other declarations of a called C symbol so the host still detects
    /// conflicting addresses across libraries.
    pub fn for_host_calls(&self, calls: &[ForeignCall]) -> Self {
        let mut called = BTreeSet::new();
        let mut symbols = BTreeSet::new();
        for call in calls {
            called.insert(call.library.as_str());
            if let Some(f) = self
                .libraries
                .get(&call.library)
                .and_then(|import| import.descriptor.function(&call.symbol))
                && !f.is_indirect()
            {
                symbols.insert(f.link_symbol());
            }
        }
        let libraries = self
            .libraries
            .iter()
            .filter(|(name, import)| {
                called.contains(name.as_str())
                    || import
                        .descriptor
                        .functions()
                        .iter()
                        .any(|f| !f.is_indirect() && symbols.contains(f.link_symbol()))
            })
            .map(|(name, import)| (name.clone(), import.clone()))
            .collect();
        Self {
            libraries,
            objects: self.objects.clone(),
        }
    }
    pub fn libraries(&self) -> impl Iterator<Item = (&LibraryDescriptor, Handler)> {
        self.libraries.values().map(|i| (&i.descriptor, i.handler))
    }
}

/// Whether `name` is the effect of an imported library.
pub fn is_foreign_effect(name: &str) -> bool {
    name.starts_with(EFFECT_PREFIX)
}
/// The effect name of library `library`.
pub fn effect_name(library: &str) -> String {
    format!("{EFFECT_PREFIX}{library}")
}
/// Optional additional host keys to revoke, in PKRU format on both targets.
pub fn isolation_symbol(library: &str) -> String {
    format!("vesper_bridge_pkru_revoke_{library}")
}
/// The highest x86-64 protection key (`PKRU` covers keys `0..=15`).
const MAX_PROTECTION_KEY: u32 = 15;
/// `PKRU` bits per protection key.
const PKRU_BITS_PER_KEY: u32 = 2;
/// The access- and write-disable bits of protection key 0 in `PKRU`; key
/// `k`'s are these shifted left by `PKRU_BITS_PER_KEY * k`.
pub(crate) const PKRU_KEY_DISABLE_BITS: u32 = 0b11;
/// The `PKRU` access- and write-disable bits of protection key `key`
/// (1..=15; key 0 holds the host's own stack and heap and is never revoked).
pub fn pkru_revoke_mask(key: u32) -> Result<u32, FfiError> {
    if !(1..=MAX_PROTECTION_KEY).contains(&key) {
        return Err(FfiError::new(
            FfiErrorKind::IsolationUnavailable,
            format!("protection key {key} is not revocable (expected 1..={MAX_PROTECTION_KEY})"),
            None,
        ));
    }
    Ok(PKRU_KEY_DISABLE_BITS << (PKRU_BITS_PER_KEY * key))
}

/// One checked foreign call site.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForeignCall {
    pub span: Span,
    pub library: String,
    pub symbol: String,
    pub handler: Handler,
    /// Element counts of the call's slice arguments, in parameter order.
    pub slice_lengths: Vec<usize>,
}

/// What the native hook needs about one library.
#[derive(Debug, Clone)]
pub(crate) struct LibraryPlan {
    pub name: String,
    pub handler: Handler,
    pub descriptor: LibraryDescriptor,
}
#[derive(Debug, Clone, Default)]
pub(crate) struct Plan {
    /// By effect name.
    pub libraries: BTreeMap<String, LibraryPlan>,
    /// Libraries the object target cannot call, by library name.
    pub blocked: BTreeMap<String, FfiError>,
}
/// One foreign operation as the native hook lowers it.
pub(crate) struct OpPlan {
    pub library: String,
    pub handler: Handler,
    pub function: FunctionDescriptor,
}
impl OpPlan {
    pub(crate) fn link_symbol(&self) -> String {
        if self.handler == Handler::IsolatedMpk {
            isolation::gate_name(&self.library, self.function.symbol())
        } else {
            self.function.link_symbol().to_owned()
        }
    }
}
thread_local! {
    /// Host functions bound to foreign symbols while [`ForeignChecked::jit`]
    /// compiles (read by `native::register_jit_runtime_symbols`).
    static JIT_SYMBOLS: RefCell<Vec<(String, usize)>> = const { RefCell::new(Vec::new()) };
    static PLAN: RefCell<Option<Rc<Plan>>> = const { RefCell::new(None) };
    /// Libraries whose calls the backend actually emitted.
    static USED: RefCell<BTreeSet<String>> = const { RefCell::new(BTreeSet::new()) };
    /// The typed error behind a backend failure in [`op_plan`].
    static FAULT: RefCell<Option<FfiError>> = const { RefCell::new(None) };
}
/// The call of callback type `callback` of `library` (its signature, with
/// the pointer first), for the trampoline that lets C call a Vesper
/// function of that type.
pub(crate) fn callback_plan(library: &str, callback: &str) -> Result<FunctionDescriptor, String> {
    PLAN.with(|p| {
        let plan = p.borrow();
        let plan = plan
            .as_ref()
            .ok_or("foreign calls compile only through vesper::ffi_lowering")?;
        plan.libraries
            .values()
            .find(|l| l.name == library)
            .and_then(|l| l.descriptor.function(callback))
            .filter(|f| f.is_indirect())
            .cloned()
            .ok_or_else(|| format!("library '{library}' has no callback type '{callback}'"))
    })
}
struct PlanGuard;
impl Drop for PlanGuard {
    fn drop(&mut self) {
        PLAN.with(|p| *p.borrow_mut() = None);
        USED.with(|u| u.borrow_mut().clear());
        FAULT.with(|f| *f.borrow_mut() = None);
    }
}
/// The foreign symbols [`ForeignChecked::jit`] binds for the JIT module
/// being built on this thread (empty otherwise).
pub(crate) fn jit_symbols() -> Vec<(String, *const u8)> {
    #[allow(unused_mut)]
    let mut out: Vec<(String, *const u8)> = JIT_SYMBOLS.with(|s| {
        s.borrow()
            .iter()
            .map(|(n, a)| (n.clone(), *a as *const u8))
            .collect()
    });
    #[cfg(windows)]
    out.push((LAST_ERROR_SYMBOL.into(), jit_last_error as *const u8));
    out
}
struct JitGuard;
impl Drop for JitGuard {
    fn drop(&mut self) {
        JIT_SYMBOLS.with(|s| s.borrow_mut().clear());
    }
}

/// The source value of extern-type handle `ty` holding the C word `word`,
/// for an evaluator host ([`ForeignChecked::evaluate`]).
pub fn handle_value(ty: &str, word: u64) -> crate::runtime::Value {
    crate::runtime::Value::Data {
        ty: ty.into(),
        constructor: ty.into(),
        fields: BTreeMap::from([(
            HANDLE_FIELD.to_owned(),
            crate::runtime::Value::UInt(word, 64),
        )]),
        resource_identity: None,
    }
}
/// The C word of an extern-type handle value.
pub fn handle_word(v: &crate::runtime::Value) -> Option<u64> {
    match v {
        crate::runtime::Value::Data { fields, .. } => match fields.get(HANDLE_FIELD)? {
            crate::runtime::Value::UInt(w, _) => Some(*w),
            crate::runtime::Value::Int(w) => Some(*w as u64),
            _ => None,
        },
        _ => None,
    }
}
/// The bytes of a `Slice[u8]` argument (evaluator host).
pub fn slice_bytes(v: &crate::runtime::Value) -> Option<Vec<u8>> {
    let crate::runtime::Value::Slice { seq, start, len } = v else {
        return None;
    };
    let cell = seq.borrow();
    cell.get(*start..start + len)?
        .iter()
        .map(|b| match b {
            crate::runtime::Value::UInt(b, _) => u8::try_from(*b).ok(),
            crate::runtime::Value::Int(b) => u8::try_from(*b).ok(),
            _ => None,
        })
        .collect()
}
/// Write `bytes` over an `inout Slice[u8]` argument (evaluator host); the
/// lengths must agree.
pub fn write_slice_bytes(v: &crate::runtime::Value, bytes: &[u8]) -> Result<(), String> {
    let crate::runtime::Value::Slice { seq, start, len } = v else {
        return Err("not a slice".into());
    };
    if bytes.len() != *len {
        return Err("slice length differs".into());
    }
    let mut cell = seq.borrow_mut();
    let elements = cell
        .get_mut(*start..start + len)
        .ok_or("slice out of bounds")?;
    for (e, b) in elements.iter_mut().zip(bytes) {
        *e = crate::runtime::Value::UInt(u64::from(*b), 8);
    }
    Ok(())
}

/// One foreign call the evaluator hands its host ([`ForeignChecked::evaluate`]).
pub struct EvalCall<'s, 'w> {
    pub library: String,
    pub symbol: String,
    suspension: &'s mut crate::runtime::Suspension<'w>,
}
impl EvalCall<'_, '_> {
    /// The call's arguments, in parameter order (a `Slice` argument shares
    /// its elements with the caller's sequence).
    pub fn arguments(&self) -> &[crate::runtime::Value] {
        &self.suspension.request().arguments
    }
    /// Replace an `inout` scalar or struct argument before the call returns.
    pub fn write_argument(
        &mut self,
        index: usize,
        value: crate::runtime::Value,
    ) -> Result<(), String> {
        self.suspension.write_argument(index, value)
    }
}

/// The plan of foreign operation `op` of effect `effect`, while
/// [`ForeignChecked::object`] is compiling.
pub(crate) fn op_plan(effect: &str, op: &str) -> Result<OpPlan, String> {
    PLAN.with(|p| {
        let plan = p.borrow();
        let plan = plan.as_ref().ok_or(
            "foreign calls compile only through vesper::ffi_lowering (the library plan is missing)",
        )?;
        let library = plan
            .libraries
            .get(effect)
            .ok_or_else(|| format!("no imported library for effect '{effect}'"))?;
        USED.with(|u| u.borrow_mut().insert(library.name.clone()));
        if let Some(e) = plan.blocked.get(&library.name) {
            FAULT.with(|f| *f.borrow_mut() = Some(e.clone()));
            return Err(e.message.clone());
        }
        let symbol = op.split_once('$').map_or(op, |(s, _)| s);
        let function = library
            .descriptor
            .function(symbol)
            .ok_or_else(|| format!("library '{}' has no function '{symbol}'", library.name))?
            .clone();
        Ok(OpPlan {
            library: library.name.clone(),
            handler: library.handler,
            function,
        })
    })
}

/// A module whose foreign calls were resolved and checked.
#[derive(Debug, Clone)]
pub struct ForeignChecked {
    pub checked: Checked,
    calls: Vec<ForeignCall>,
    plan: Plan,
}
/// One `.vsys` link input of an emitted object.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkInput {
    pub library: String,
    pub mode: LinkMode,
    pub name: String,
    pub artifact_blake3: [u8; 32],
    pub handler: Handler,
}
/// An object file with foreign calls and what linking it requires.
#[derive(Debug, Clone)]
pub struct ForeignObject {
    pub bytes: Vec<u8>,
    pub clif: String,
    /// Libraries the object calls, sorted by name.
    pub link: Vec<LinkInput>,
    /// Additional host key masks exported by the link companion.
    pub isolation_symbols: Vec<String>,
    /// If nonempty, link this C translation unit with the object, the
    /// verified archive, [`isolation::WRAP`] and [`isolation::LAYOUT`].
    pub isolation_source: String,
}
impl ForeignObject {
    /// Check that `bytes` are the artifact `library`'s `.vsys` pinned.
    pub fn verify_artifact(&self, library: &str, bytes: &[u8]) -> Result<(), FfiError> {
        let input = self
            .link
            .iter()
            .find(|l| l.library == library)
            .ok_or_else(|| {
                FfiError::new(
                    FfiErrorKind::UnknownLibrary,
                    format!("object does not link '{library}'"),
                    None,
                )
            })?;
        if blake3::hash(bytes).as_bytes() != &input.artifact_blake3 {
            return Err(FfiError::new(
                FfiErrorKind::ArtifactMismatch,
                format!("artifact of '{library}' differs from its declared BLAKE3 digest"),
                None,
            ));
        }
        if input.handler == Handler::IsolatedMpk {
            isolation::inspect(&self.bytes, bytes)?;
        }
        Ok(())
    }
    /// A stable textual link manifest ([`SCHEMA`]).
    pub fn manifest(&self) -> String {
        let mut out = format!("{SCHEMA}\n");
        for l in &self.link {
            let digest: String = l
                .artifact_blake3
                .iter()
                .map(|b| format!("{b:02x}"))
                .collect();
            out.push_str(&format!(
                "library {} {} {} blake3:{digest} {}\n",
                l.library,
                match l.mode {
                    LinkMode::Static => "static",
                    LinkMode::Dynamic => "dynamic",
                },
                l.name,
                l.handler.name()
            ));
        }
        for s in &self.isolation_symbols {
            out.push_str(&format!("isolation {s}\n"));
        }
        out
    }
}
impl ForeignChecked {
    pub fn world(&self) -> &World {
        &self.checked.world
    }
    /// Every foreign call site, in source order.
    pub fn calls(&self) -> &[ForeignCall] {
        &self.calls
    }
    /// The `.vsys` link names and modes of the libraries the module calls,
    /// sorted and without repeats (what an executable links).
    pub fn link_names(&self) -> Vec<(String, LinkMode)> {
        let mut out: Vec<(String, LinkMode)> = self
            .calls
            .iter()
            .filter_map(|c| self.plan.libraries.get(&effect_name(&c.library)))
            .filter(|l| l.descriptor.link().name() != cpu::LINK_NAME)
            .map(|l| {
                (
                    l.descriptor.link().name().to_owned(),
                    l.descriptor.link().mode(),
                )
            })
            .collect();
        out.sort_by(|a, b| a.0.cmp(&b.0));
        out.dedup();
        out
    }
    /// Run `compile` (which emits native code for [`Self::world`]) with the
    /// foreign-call plan in place, as [`Self::object`] does for one entry.
    /// `vesper build --lib` uses it for libraries that import `.vsys`
    /// surfaces (export ABI v2, `native::export`).
    pub fn with_lowering<R>(
        &self,
        target: Option<&str>,
        compile: impl FnOnce(&World) -> Result<R, String>,
    ) -> Result<R, FfiError> {
        let codegen = |m: String| FfiError::new(FfiErrorKind::Codegen, m, None);
        let triple: target_lexicon::Triple = match target {
            Some(t) => t
                .parse()
                .map_err(|e| codegen(format!("invalid target: {e}")))?,
            None => target_lexicon::Triple::host(),
        };
        let mut plan = self.plan.clone();
        for library in self.plan.libraries.values() {
            if let Err(e) = target_support(library, &triple) {
                plan.blocked.insert(library.name.clone(), e);
            }
        }
        PLAN.with(|p| *p.borrow_mut() = Some(Rc::new(plan)));
        let _guard = PlanGuard;
        compile(&self.checked.world).map_err(|m| {
            FAULT
                .with(|f| f.borrow_mut().take())
                .unwrap_or_else(|| codegen(m))
        })
    }
    /// JIT-compile and run the argument-free `entry` on this host, binding
    /// each foreign symbol the module calls to the host function in
    /// `symbols` (an `extern "C"` function with the `.vsys` ABI signature).
    /// A called symbol without a binding is an error before any code runs:
    /// the JIT never resolves foreign symbols from the process.
    /// `isolated(mpk)` libraries are object-only.
    pub fn jit(
        &self,
        entry: &str,
        symbols: &[(&str, *const u8)],
    ) -> Result<crate::runtime::Value, FfiError> {
        self.jit_with_options(entry, symbols, true)
    }
    /// Whether the JIT host binds `call`'s C symbol (its `#[link_name]`). A
    /// callback type's call goes through the pointer it is handed.
    fn bound(&self, call: &ForeignCall, symbols: &[(&str, *const u8)]) -> bool {
        let Some(f) = self.plan.libraries[&effect_name(&call.library)]
            .descriptor
            .function(&call.symbol)
        else {
            return false;
        };
        f.is_indirect()
            || symbols.iter().any(|(n, _)| *n == f.link_symbol())
            || cpu::function(f.link_symbol()).is_some()
    }
    /// [`Self::jit`] with the native `optimize` pipeline on or off, so
    /// differential tests can run both (#1125).
    pub fn jit_with_options(
        &self,
        entry: &str,
        symbols: &[(&str, *const u8)],
        optimize: bool,
    ) -> Result<crate::runtime::Value, FfiError> {
        for call in &self.calls {
            if self.plan.libraries[&effect_name(&call.library)].handler != Handler::Direct {
                return Err(FfiError::new(
                    FfiErrorKind::IsolationUnavailable,
                    format!(
                        "{}::{} is isolated(mpk); its trampolines are emitted in objects only",
                        call.library, call.symbol
                    ),
                    Some(call.span.clone()),
                ));
            }
            if !self.bound(call, symbols) {
                return Err(FfiError::new(
                    FfiErrorKind::UnknownForeignFunction,
                    format!(
                        "the JIT host binds no function for {}::{}",
                        call.library, call.symbol
                    ),
                    Some(call.span.clone()),
                ));
            }
        }
        JIT_SYMBOLS.with(|s| {
            *s.borrow_mut() = symbols
                .iter()
                .map(|(n, a)| ((*n).to_owned(), *a as usize))
                .collect()
        });
        let _guard = JitGuard;
        self.with_lowering(None, |world| {
            crate::native::jit_with_options(world, entry, optimize)
        })
    }
    /// JIT-compile `entry`, whose parameters and result are each one word
    /// and whose row holds only foreign effects, binding the foreign
    /// symbols as [`Self::jit`] does, for a Rust host that calls it many
    /// times: the SH4 codegen hooks of crates/vesper-codegen-swap-test
    /// (#1275).
    pub fn word_function(
        &self,
        entry: &str,
        symbols: &[(&str, *const u8)],
        optimize: bool,
    ) -> Result<crate::native::WordFunction, FfiError> {
        for call in &self.calls {
            if self.plan.libraries[&effect_name(&call.library)].handler != Handler::Direct
                || !self.bound(call, symbols)
            {
                return Err(FfiError::new(
                    FfiErrorKind::UnknownForeignFunction,
                    format!(
                        "the JIT host binds no direct function for {}::{}",
                        call.library, call.symbol
                    ),
                    Some(call.span.clone()),
                ));
            }
        }
        JIT_SYMBOLS.with(|s| {
            *s.borrow_mut() = symbols
                .iter()
                .map(|(n, a)| ((*n).to_owned(), *a as usize))
                .collect()
        });
        let _guard = JitGuard;
        self.with_lowering(None, |world| {
            crate::native::WordFunction::compile_foreign(world, entry, optimize)
        })
    }
    /// Run the argument-free `entry` in the evaluator (`vesper run`'s
    /// machine), with `host` standing in for every foreign call: it gets the
    /// library, the `.vsys` symbol and the arguments, may update `inout`
    /// arguments and slices, and returns the call's source value (a handle
    /// from [`handle_value`], `Unit` as an empty tuple). Only `Ffi[..]`
    /// capabilities are supplied by the host.
    pub fn evaluate(
        &self,
        entry: &str,
        host: impl FnMut(&mut EvalCall<'_, '_>) -> Result<crate::runtime::Value, String>,
    ) -> Result<crate::runtime::Value, FfiError> {
        self.evaluate_with_fuel(entry, None, host)
    }

    /// Like [`Self::evaluate`], with an optional evaluator step limit.
    pub fn evaluate_with_fuel(
        &self,
        entry: &str,
        fuel: Option<u64>,
        host: impl FnMut(&mut EvalCall<'_, '_>) -> Result<crate::runtime::Value, String>,
    ) -> Result<crate::runtime::Value, FfiError> {
        self.evaluate_with_options(entry, fuel, true, host)
    }

    /// Run in the evaluator with a fuel limit and a choice of optimization mode.
    pub fn evaluate_with_options(
        &self,
        entry: &str,
        fuel: Option<u64>,
        optimize: bool,
        mut host: impl FnMut(&mut EvalCall<'_, '_>) -> Result<crate::runtime::Value, String>,
    ) -> Result<crate::runtime::Value, FfiError> {
        let fail = |m: String| FfiError::new(FfiErrorKind::Codegen, m, None);
        // Foreign operations resume exactly once, so the evaluator can hand
        // them to the host as one-shot external effects.
        let mut world = self.checked.world.clone();
        for (name, effect) in world.effects.iter_mut() {
            if is_foreign_effect(name) {
                effect.linear = true;
            }
        }
        let mut runtime = crate::runtime::Runtime::new(&world);
        runtime.optimize = optimize;
        if let Some(fuel) = fuel {
            runtime.fuel = fuel;
        }
        let mut state = runtime
            .begin_external_for(entry, vec![], is_foreign_effect)
            .map_err(fail)?;
        loop {
            match state {
                crate::runtime::Execution::Complete(v) => return Ok(v),
                crate::runtime::Execution::Suspended(mut suspension) => {
                    let request = suspension.request();
                    let library = request
                        .effect
                        .name
                        .strip_prefix(EFFECT_PREFIX)
                        .ok_or_else(|| fail(format!("unhandled effect {}", request.effect.name)))?
                        .to_owned();
                    let symbol = request
                        .operation
                        .split_once('$')
                        .map_or(request.operation.as_str(), |(s, _)| s)
                        .to_owned();
                    // The evaluator has no stable addresses to lend C.
                    if self
                        .plan
                        .libraries
                        .get(&request.effect.name)
                        .and_then(|l| l.descriptor.function(&symbol))
                        .is_some_and(|f| f.uses_foreign_memory())
                    {
                        return Err(FfiError::new(
                            FfiErrorKind::Codegen,
                            format!(
                                "{library}::{symbol} takes or returns foreign memory viewed in place (a pinned buffer or a mapping), which only native code lends; the evaluator refuses it"
                            ),
                            None,
                        ));
                    }
                    let mut call = EvalCall {
                        library,
                        symbol,
                        suspension: &mut suspension,
                    };
                    let value = host(&mut call).map_err(fail)?;
                    state = suspension.resume(value).map_err(fail)?;
                }
            }
        }
    }
    /// Compile `entry` (exported under its own name) to an object for
    /// `target` (default: the host).
    pub fn object(&self, entry: &str, target: Option<&str>) -> Result<ForeignObject, FfiError> {
        let codegen = |m: String| FfiError::new(FfiErrorKind::Codegen, m, None);
        let triple: target_lexicon::Triple = match target {
            Some(t) => t
                .parse()
                .map_err(|e| codegen(format!("invalid target: {e}")))?,
            None => target_lexicon::Triple::host(),
        };
        // Only libraries the entry reaches are linked and checked: the
        // backend records each library whose call it emits.
        let mut plan = self.plan.clone();
        for library in self.plan.libraries.values() {
            if let Err(e) = target_support(library, &triple) {
                plan.blocked.insert(library.name.clone(), e);
            }
        }
        PLAN.with(|p| *p.borrow_mut() = Some(Rc::new(plan)));
        let _guard = PlanGuard;
        let (bytes, clif) = crate::native::object_for_target(&self.checked.world, entry, target)
            .map_err(|m| {
                FAULT
                    .with(|f| f.borrow_mut().take())
                    .unwrap_or_else(|| codegen(m))
            })?;
        let used = USED.with(|u| u.borrow().clone());
        let mut link = vec![];
        let mut isolation_symbols = vec![];
        for library in self.plan.libraries.values() {
            if !used.contains(&library.name) {
                continue;
            }
            if library.handler == Handler::IsolatedMpk {
                isolation_symbols.push(isolation_symbol(&library.name));
            }
            let l = library.descriptor.link();
            link.push(LinkInput {
                library: library.name.clone(),
                mode: l.mode(),
                name: l.name().to_owned(),
                artifact_blake3: *l.artifact_blake3(),
                handler: library.handler,
            });
        }
        Ok(ForeignObject {
            isolation_source: self.isolation_source(&used)?,
            bytes,
            clif,
            link,
            isolation_symbols,
        })
    }
}

/// Whether `library` can be called from an object for `triple`.
fn target_support(library: &LibraryPlan, triple: &target_lexicon::Triple) -> Result<(), FfiError> {
    let declared: target_lexicon::Triple =
        library.descriptor.target().triple().parse().map_err(|e| {
            FfiError::new(
                FfiErrorKind::TargetMismatch,
                format!("invalid .vsys target: {e}"),
                None,
            )
        })?;
    if declared.architecture != triple.architecture
        || declared.operating_system != triple.operating_system
    {
        return Err(FfiError::new(
            FfiErrorKind::TargetMismatch,
            format!(
                "library '{}' targets {} but the object targets {triple}",
                library.name,
                library.descriptor.target().triple()
            ),
            None,
        ));
    }
    if library.handler == Handler::IsolatedMpk
        && (!matches!(
            triple.architecture,
            target_lexicon::Architecture::X86_64 | target_lexicon::Architecture::Aarch64(_)
        ) || triple.operating_system != target_lexicon::OperatingSystem::Linux)
    {
        return Err(FfiError::new(
            FfiErrorKind::IsolationUnavailable,
            format!("isolated(mpk) requires Linux x86-64 or AArch64; {triple} is not supported"),
            None,
        ));
    }
    Ok(())
}

/// Parse `source` and check it against `imports`.
pub fn check_source(source: &str, imports: &Imports) -> Result<ForeignChecked, FfiError> {
    let parsed = crate::parser::parse(source);
    if !parsed.diagnostics.is_empty() {
        let mut e = FfiError::new(FfiErrorKind::Parse, "source does not parse", None);
        e.diagnostics = parsed.diagnostics;
        return Err(e);
    }
    check_module(&parsed.module, imports)
}

/// Resolve the module's `Ffi[Lib]` rows and `Lib::f` calls against
/// `imports`, then check the elaborated module with the ordinary checker.
pub fn check_module(module: &Module, imports: &Imports) -> Result<ForeignChecked, FfiError> {
    let generated = types::Generated::new(imports)?;
    generated.check_collisions(module)?;
    // The release functions of affine handles with drop imports, called
    // like source code so both passes record their foreign calls.
    let mut module = module.clone();
    let mut base = drops::span_base(&mut module);
    for (name, import) in &imports.libraries {
        let (items, next) = drops::generated(name, &import.descriptor, base);
        module.items.extend(items);
        base = next;
    }
    let arities = slice_arities(&module, imports, &generated)?;
    let mut rewriter = Rewriter::new(imports, &generated, Some(&arities));
    rewriter.module(&mut module);
    rewriter.finish()?;
    let instances = rewriter.instances;
    let calls = rewriter.calls;
    let retained = rewriter.retained;
    // An isolated call is a generated trampoline around a named symbol;
    // the trampoline for a function pointer does not exist yet (§16.3).
    for call in &calls {
        let indirect = imports
            .libraries
            .get(&call.library)
            .and_then(|i| i.descriptor.function(&call.symbol))
            .is_some_and(|f| f.is_indirect());
        if indirect && call.handler == Handler::IsolatedMpk {
            return Err(FfiError::new(
                FfiErrorKind::IsolationUnavailable,
                format!(
                    "{}::{} calls a C function pointer, which an isolated(mpk) library cannot do yet (E0835)",
                    call.library, call.symbol
                ),
                Some(call.span.clone()),
            ));
        }
    }
    generated.append(&mut module, Some(&instances));
    let checked = check::check(&module);
    if !checked.diagnostics.is_empty() {
        let mut e = FfiError::new(
            FfiErrorKind::Check,
            format!("{} semantic error(s)", checked.diagnostics.len()),
            None,
        );
        e.diagnostics = checked
            .diagnostics
            .iter()
            .map(|d| {
                let mut d = d.clone();
                d.message = generated.demangle(&d.message);
                d
            })
            .collect();
        return Err(e);
    }
    drops::check_rows(&checked.world)?;
    check_isolated_workers(&checked.world, imports, &generated)?;
    // A retained function runs on whatever thread C calls it from, where
    // the runtime state of thread-affine values does not exist (§16.3).
    for (function, span) in &retained {
        if crate::atomics::thread_affine(&checked.world, function, &Type::unit()) {
            return Err(FfiError::new(
                FfiErrorKind::CallbackArgument,
                format!(
                    "'{function}' is retained by C, which may call it from any thread, but it uses a value whose runtime state is per thread (TiledSeq, Box or a region) (E0832)"
                ),
                Some(span.clone()),
            ));
        }
    }
    buffers::check(&module, &checked.expression_types, &generated)?;
    let mut plan = Plan::default();
    for (name, import) in &imports.libraries {
        plan.libraries.insert(
            effect_name(name),
            LibraryPlan {
                name: name.clone(),
                handler: import.handler,
                descriptor: import.descriptor.clone(),
            },
        );
    }
    Ok(ForeignChecked {
        checked,
        calls,
        plan,
    })
}

type SliceArities = BTreeMap<(usize, usize), Vec<usize>>;

/// Resolve open slice arguments before choosing their concrete operations.
fn slice_arities(
    module: &Module,
    imports: &Imports,
    generated: &types::Generated,
) -> Result<SliceArities, FfiError> {
    let mut arities = SliceArities::new();
    if !generated.has_slice_parameters() {
        return Ok(arities);
    }
    let mut probe_module = module.clone();
    let mut rewriter = Rewriter::new(imports, generated, None);
    rewriter.module(&mut probe_module);
    rewriter.finish()?;
    if !rewriter.slice_sites.is_empty() {
        generated.append(&mut probe_module, None);
        let probe = check::check(&probe_module);
        for site in rewriter.slice_sites {
            let mut lengths = vec![];
            for (span, element, nullable, in_place) in &site.slices {
                let ty = probe.expression_types.get(&(span.start, span.end));
                lengths.push(slice_length(ty, element, *nullable, *in_place, span)?);
            }
            arities.insert((site.call.start, site.call.end), lengths);
        }
    }
    Ok(arities)
}

/// A `parallel_for` body may carry `Ffi[Lib]` only for a direct library
/// (§15.4): an isolated call needs the calling thread's protection-key
/// gate, which a pool worker does not have (`E0823`).
fn check_isolated_workers(
    world: &World,
    imports: &Imports,
    generated: &types::Generated,
) -> Result<(), FfiError> {
    let mut diagnostics = vec![];
    for (span, body) in crate::atomics::worker_bodies(world) {
        let Some(f) = world.functions.get(&body) else {
            continue;
        };
        for effect in &f.effects.instances {
            let isolated = effect
                .name
                .strip_prefix(EFFECT_PREFIX)
                .and_then(|library| imports.libraries.get(library))
                .is_some_and(|import| import.handler == Handler::IsolatedMpk);
            if isolated {
                diagnostics.push(
                    Diagnostic::new(
                        "E0823",
                        generated.demangle(&format!(
                            "the body of 'parallel_for' may not call the isolated library {}",
                            effect.name
                        )),
                        span.clone(),
                    )
                    .with_help("call isolated libraries on the calling thread, outside the loop"),
                );
            }
        }
    }
    if diagnostics.is_empty() {
        return Ok(());
    }
    let mut e = FfiError::new(
        FfiErrorKind::Check,
        format!("{} semantic error(s)", diagnostics.len()),
        None,
    );
    e.diagnostics = diagnostics;
    Err(e)
}

fn slice_length(
    ty: Option<&Type>,
    element: &Type,
    nullable: bool,
    in_place: bool,
    span: &Span,
) -> Result<usize, FfiError> {
    if let Some(Type::Named(n, args)) = ty
        && n == crate::seq::SLICE_TYPE
    {
        return if in_place && !nullable && args.len() == 1 && &args[0] == element {
            Ok(SOURCE_SLICE)
        } else {
            Err(FfiError::new(
                FfiErrorKind::SliceArgument,
                format!(
                    "a CSlice[{element}] argument may be a Slice[{element}] only when it is not nullable and {element} is u8, u32, u64, i64 or usize; found {}",
                    ty.map_or_else(String::new, ToString::to_string)
                ),
                Some(span.clone()),
            ))
        };
    }
    let wanted = if nullable {
        format!("Option[({element}, ...)]")
    } else {
        format!("({element}, ...)")
    };
    let error = |found: String| {
        FfiError::new(
            FfiErrorKind::SliceArgument,
            format!("a CSlice[{element}] argument must be a tuple {wanted}; found {found}"),
            Some(span.clone()),
        )
    };
    let mut ty = ty.ok_or_else(|| error("an expression of unknown type".into()))?;
    if nullable {
        match ty {
            Type::Named(n, args) if n == "Option" && args.len() == 1 => ty = &args[0],
            other => return Err(error(other.to_string())),
        }
    }
    let n = match ty {
        Type::Tuple(ts) => ts.len(),
        Type::Named(n, _) if n == "Unit" => 0,
        other => return Err(error(other.to_string())),
    };
    if n > MAX_SLICE_ELEMENTS {
        return Err(FfiError::new(
            FfiErrorKind::SliceArgument,
            format!("slice of {n} elements exceeds the {MAX_SLICE_ELEMENTS}-element bound"),
            Some(span.clone()),
        ));
    }
    Ok(n)
}

/// Slice-length vectors used per (library, symbol).
type Instances = BTreeMap<(String, String), BTreeSet<Vec<usize>>>;

struct SliceSite {
    call: Span,
    /// Argument span, element source type, nullability, and whether a
    /// source `Slice` may be lent in place.
    slices: Vec<(Span, Type, bool, bool)>,
}

/// Rewrites `Ffi[Lib]` rows to the library effect and `Lib::f` calls to its
/// operations, collecting typed errors.
struct Rewriter<'a> {
    imports: &'a Imports,
    generated: &'a types::Generated,
    /// Pass 2 only: slice lengths by call span.
    arities: Option<&'a SliceArities>,
    errors: Vec<FfiError>,
    slice_sites: Vec<SliceSite>,
    /// Pass 2: (library, symbol) -> slice-length vectors used.
    instances: Instances,
    calls: Vec<ForeignCall>,
    /// Top-level functions that are not generic: what a callback argument
    /// may name.
    plain_functions: BTreeSet<String>,
    /// Functions handed to C as `retain` callbacks, which C may call from
    /// any thread, with the span of the argument.
    retained: Vec<(String, Span)>,
    /// Names bound anywhere in the function being rewritten (parameters,
    /// patterns, closure and handler parameters). A callback argument
    /// that names one of these is a local value, not the top-level
    /// function, so it is refused even when a function shares the name.
    locals: BTreeSet<String>,
}
/// Every name a pattern binds.
fn pattern_binders(p: &Pattern, out: &mut BTreeSet<String>) {
    match &p.kind {
        PatternKind::Bind(n) => {
            out.insert(n.clone());
        }
        PatternKind::Tuple(ps) => ps.iter().for_each(|p| pattern_binders(p, out)),
        PatternKind::Constructor { fields, .. } => {
            fields.iter().for_each(|(_, p)| pattern_binders(p, out))
        }
        PatternKind::Wild | PatternKind::Literal(_) | PatternKind::Range { .. } => {}
    }
}
/// Every name bound anywhere inside `e`: `let`, `match`, `for`, closure
/// and handler binders. Scope is ignored, which errs towards refusing.
fn expr_binders(e: &Expr, out: &mut BTreeSet<String>) {
    match &e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => {}
        ExprKind::Tuple(es) => es.iter().for_each(|e| expr_binders(e, out)),
        ExprKind::Struct { fields, .. } => fields.iter().for_each(|(_, e)| expr_binders(e, out)),
        ExprKind::Block { statements, tail } => {
            for s in statements {
                match s {
                    Statement::Let { pat, value, .. } => {
                        pattern_binders(pat, out);
                        expr_binders(value, out);
                    }
                    Statement::Expr(e) => expr_binders(e, out),
                }
            }
            if let Some(t) = tail {
                expr_binders(t, out);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            expr_binders(callee, out);
            args.iter().for_each(|a| expr_binders(&a.expr, out));
        }
        ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) | ExprKind::Loop(e) => {
            expr_binders(e, out)
        }
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            expr_binders(a, out);
            expr_binders(b, out);
        }
        ExprKind::Range { start, end, .. } => {
            expr_binders(start, out);
            expr_binders(end, out);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            expr_binders(condition, out);
            expr_binders(then, out);
            if let Some(o) = otherwise {
                expr_binders(o, out);
            }
        }
        ExprKind::Match { value, arms } => {
            expr_binders(value, out);
            for (p, e) in arms {
                pattern_binders(p, out);
                expr_binders(e, out);
            }
        }
        ExprKind::Closure { params, body, .. } => {
            out.extend(params.iter().map(|p| p.name.clone()));
            expr_binders(body, out);
        }
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            if let Some((p, init)) = state {
                pattern_binders(p, out);
                expr_binders(init, out);
            }
            expr_binders(body, out);
            for c in std::iter::once(&**ret).chain(ops) {
                c.pats.iter().for_each(|p| pattern_binders(p, out));
                expr_binders(&c.body, out);
            }
        }
        ExprKind::For { pat, iter, body } => {
            pattern_binders(pat, out);
            expr_binders(iter, out);
            expr_binders(body, out);
        }
        ExprKind::Break(v) | ExprKind::Return(v) => {
            if let Some(v) = v {
                expr_binders(v, out);
            }
        }
    }
}
impl<'a> Rewriter<'a> {
    fn new(
        imports: &'a Imports,
        generated: &'a types::Generated,
        arities: Option<&'a SliceArities>,
    ) -> Self {
        Self {
            imports,
            generated,
            arities,
            errors: vec![],
            slice_sites: vec![],
            instances: BTreeMap::new(),
            calls: vec![],
            plain_functions: BTreeSet::new(),
            retained: vec![],
            locals: BTreeSet::new(),
        }
    }
    fn finish(&mut self) -> Result<(), FfiError> {
        if self.errors.is_empty() {
            return Ok(());
        }
        let mut errors = std::mem::take(&mut self.errors);
        errors.sort_by_key(|e| e.span.as_ref().map(|s| (s.start, s.end)));
        Err(errors.remove(0))
    }
    fn error(&mut self, kind: FfiErrorKind, message: impl Into<String>, span: &Span) {
        self.errors
            .push(FfiError::new(kind, message, Some(span.clone())));
    }
    fn module(&mut self, m: &mut Module) {
        self.plain_functions = m
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) if f.generics.is_empty() && f.body.is_some() => {
                    Some(f.name.clone())
                }
                _ => None,
            })
            .collect();
        for item in &mut m.items {
            match item {
                Item::Adt(a) => {
                    for v in &mut a.variants {
                        for f in &mut v.fields {
                            self.ty(&mut f.ty, &a.span.clone());
                        }
                    }
                }
                Item::Function(f) => self.function(f),
                Item::Effect(e) => {
                    for op in &mut e.ops {
                        self.function(op);
                    }
                }
                Item::Impl { ty, methods, .. } => {
                    self.ty(ty, &(0..0));
                    for f in methods {
                        self.function(f);
                    }
                }
                Item::Trait(t) => {
                    for f in &mut t.methods {
                        self.function(f);
                    }
                }
                Item::Conformance(c) => {
                    for f in &mut c.methods {
                        self.function(f);
                    }
                }
            }
        }
    }
    fn function(&mut self, f: &mut Function) {
        let span = f.span.clone();
        for p in &mut f.params {
            self.ty(&mut p.ty, &span);
        }
        self.ty(&mut f.result, &span);
        self.effects(&mut f.effects, &span);
        let mut locals: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
        if let Some(body) = &f.body {
            expr_binders(body, &mut locals);
        }
        let outer = std::mem::replace(&mut self.locals, locals);
        if let Some(body) = &mut f.body {
            self.expr(body);
        }
        self.locals = outer;
    }
    fn effects(&mut self, es: &mut Effects, span: &Span) {
        let realtime = es
            .instances
            .iter()
            .any(|e| e.name == crate::capability_effects::REALTIME);
        for e in &mut es.instances {
            for a in &mut e.args {
                self.ty(a, span);
            }
            if e.name != CAPABILITY {
                continue;
            }
            let library = match e.args.as_slice() {
                [Type::Named(l, args)] if args.is_empty() => l.clone(),
                _ => {
                    self.error(
                        FfiErrorKind::MalformedCapability,
                        "a foreign capability is written Ffi[Lib] with one library name",
                        span,
                    );
                    continue;
                }
            };
            if !self.imports.libraries.contains_key(&library) {
                self.error(
                    FfiErrorKind::UnknownLibrary,
                    format!("Ffi[{library}] names a library this package does not import"),
                    span,
                );
                continue;
            }
            if e.label.is_some() {
                self.error(
                    FfiErrorKind::MalformedCapability,
                    format!("Ffi[{library}] cannot be labelled; call Lib::f directly"),
                    span,
                );
                continue;
            }
            if realtime {
                self.error(
                    FfiErrorKind::Realtime,
                    format!("realtime code cannot carry Ffi[{library}] (§32.2)"),
                    span,
                );
                continue;
            }
            e.name = effect_name(&library);
            e.args.clear();
        }
    }
    fn ty(&mut self, t: &mut Type, span: &Span) {
        match t {
            Type::Named(_, args) | Type::Tuple(args) => {
                for a in args {
                    self.ty(a, span);
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, p) in params {
                    self.ty(p, span);
                }
                self.ty(result, span);
                self.effects(effects, span);
            }
            Type::Row(effects) => self.effects(effects, span),
            Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => {}
        }
    }
    fn foreign_path<'n>(&self, name: &'n str) -> Option<(&'n str, &'n str)> {
        let (library, symbol) = name.split_once("::")?;
        self.imports
            .libraries
            .contains_key(library)
            .then_some((library, symbol))
    }
    fn expr(&mut self, e: &mut Expr) {
        let span = e.span.clone();
        match &mut e.kind {
            ExprKind::Literal(_) => {}
            ExprKind::Name(n) => {
                if let Some((library, symbol)) = self.foreign_path(n) {
                    if self.generated.constant(library, symbol).is_some() {
                        let fn_name = types::const_function_name(library, symbol);
                        *e = Expr {
                            kind: ExprKind::Call {
                                callee: Box::new(Expr {
                                    kind: ExprKind::Name(fn_name),
                                    span: span.start..span.start,
                                }),
                                types: vec![],
                                args: vec![],
                            },
                            span,
                        };
                    } else {
                        let message =
                            format!("foreign function {library}::{symbol} can only be called");
                        self.error(FfiErrorKind::ForeignValue, message, &span);
                    }
                } else if self.generated.is_handle(n) {
                    self.handle_misuse(n, "constructed", &span);
                }
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => {
                for t in types.iter_mut() {
                    self.ty(t, &span);
                }
                for a in args.iter_mut() {
                    self.expr(&mut a.expr);
                }
                let foreign = match &callee.kind {
                    ExprKind::Name(n) => self
                        .foreign_path(n)
                        .filter(|(l, s)| self.generated.constant(l, s).is_none())
                        .map(|(l, s)| (l.to_owned(), s.to_owned())),
                    _ => None,
                };
                match foreign {
                    Some((library, symbol)) => {
                        if let Some(name) = self.call(&library, &symbol, args, &span) {
                            callee.kind = ExprKind::Name(name);
                        }
                    }
                    None => self.expr(callee),
                }
            }
            ExprKind::Tuple(es) => {
                for e in es {
                    self.expr(e);
                }
            }
            ExprKind::Struct { name, fields } => {
                if self.generated.is_handle(name) {
                    let name = name.clone();
                    self.handle_misuse(&name, "constructed", &span);
                }
                for (_, e) in fields {
                    self.expr(e);
                }
            }
            ExprKind::Block { statements, tail } => {
                for s in statements {
                    match s {
                        Statement::Let { pat, ty, value, .. } => {
                            self.pattern(pat);
                            self.ty(ty, &span);
                            self.expr(value);
                        }
                        Statement::Expr(e) => self.expr(e),
                    }
                }
                if let Some(t) = tail {
                    self.expr(t);
                }
            }
            ExprKind::Field(b, _) | ExprKind::Try(b) | ExprKind::Unary(_, b) => self.expr(b),
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition);
                self.expr(then);
                if let Some(o) = otherwise {
                    self.expr(o);
                }
            }
            ExprKind::Match { value, arms } => {
                self.expr(value);
                for (p, a) in arms {
                    self.pattern(p);
                    self.expr(a);
                }
            }
            k @ (ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_)) => {
                for c in k.control_children_mut().into_iter().flatten() {
                    self.expr(c);
                }
            }
            ExprKind::Closure {
                params,
                result,
                effects,
                body,
                ..
            } => {
                for p in params {
                    self.ty(&mut p.ty, &span);
                }
                self.ty(result, &span);
                self.effects(effects, &span);
                self.expr(body);
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                if effect.name == CAPABILITY || self.imports.libraries.contains_key(&effect.name) {
                    self.error(
                        FfiErrorKind::ForeignHandler,
                        "foreign capabilities are granted by the package's import, not handled in source",
                        &span,
                    );
                }
                for a in &mut effect.args {
                    self.ty(a, &span);
                }
                if let Some((_, s)) = state {
                    self.expr(s);
                }
                self.expr(body);
                for p in &mut ret.pats {
                    self.pattern(p);
                }
                self.expr(&mut ret.body);
                for c in ops {
                    for p in &mut c.pats {
                        self.pattern(p);
                    }
                    self.expr(&mut c.body);
                }
            }
        }
    }
    fn handle_misuse(&mut self, name: &str, what: &str, span: &Span) {
        self.error(
            FfiErrorKind::HandleMisuse,
            format!(
                "extern type {name} is an opaque foreign handle: it cannot be {what} in source; only its library's imports create, use and finalize it"
            ),
            span,
        );
    }
    fn pattern(&mut self, p: &mut Pattern) {
        let span = p.span.clone();
        match &mut p.kind {
            PatternKind::Constructor { name, fields, .. } => {
                if fields.is_empty()
                    && let Some((library, symbol)) = self.foreign_path(name)
                    && let Some((scalar, value)) = self.generated.constant(library, symbol)
                {
                    p.kind = PatternKind::Literal(Literal::Int(value));
                    p.integer_kind = Some(
                        crate::numeric::IntegerKind::from_name(scalar)
                            .expect(".vsys constant has an integer scalar"),
                    );
                    return;
                }
                if self.generated.is_handle(name) {
                    let name = name.clone();
                    self.handle_misuse(&name, "destructured", &span);
                }
                for (_, f) in fields {
                    self.pattern(f);
                }
            }
            PatternKind::Tuple(ps) => {
                for p in ps {
                    self.pattern(p);
                }
            }
            PatternKind::Range { first, last } => {
                self.pattern(first);
                self.pattern(last);
            }
            PatternKind::Wild | PatternKind::Bind(_) | PatternKind::Literal(_) => {}
        }
    }
    /// The operation name `Lib::symbol` resolves to, or `None` on error.
    fn call(&mut self, library: &str, symbol: &str, args: &[Arg], span: &Span) -> Option<String> {
        let import = &self.imports.libraries[library];
        let Some(function) = import.descriptor.function(symbol) else {
            self.error(
                FfiErrorKind::UnknownForeignFunction,
                format!("library '{library}' declares no function '{symbol}'"),
                span,
            );
            return None;
        };
        let shape = match self.generated.shape(library, function) {
            Ok(shape) => shape,
            Err(message) => {
                self.error(
                    FfiErrorKind::UnsupportedType,
                    format!("{library}::{symbol}: {message}"),
                    span,
                );
                return None;
            }
        };
        // A function handed to C is named, so the compiler can emit its
        // trampoline: a top-level function that is not generic (§16.3).
        for (p, a) in function.parameters().iter().zip(args) {
            if let ParameterType::Function { callback, retain } = p.ty() {
                let named = matches!(&a.expr.kind, ExprKind::Name(n) if self.plain_functions.contains(n) && !self.locals.contains(n));
                if *retain
                    && let ExprKind::Name(n) = &a.expr.kind
                    && named
                    && self.arities.is_some()
                {
                    self.retained.push((n.clone(), a.expr.span.clone()));
                }
                if !named {
                    self.error(
                        FfiErrorKind::CallbackArgument,
                        format!(
                            "{library}::{symbol}: the `{}` argument (a {}) must name a top-level function that is not generic (E0831)",
                            p.name(),
                            callback.name()
                        ),
                        &a.expr.span,
                    );
                }
            }
        }
        let effect = effect_name(library);
        let handler = import.handler;
        let Some(arities) = self.arities else {
            if args.len() == shape.params.len() {
                let slices: Vec<(Span, Type, bool, bool)> = shape
                    .params
                    .iter()
                    .zip(args)
                    .filter_map(|(p, a)| match &p.kind {
                        ParamKind::Slice {
                            element,
                            nullable,
                            in_place,
                        } => Some((a.expr.span.clone(), element.clone(), *nullable, *in_place)),
                        ParamKind::Value(_) => None,
                    })
                    .collect();
                if !slices.is_empty() {
                    self.slice_sites.push(SliceSite {
                        call: span.clone(),
                        slices,
                    });
                }
            }
            return Some(format!("{effect}::{symbol}"));
        };
        let lengths = arities
            .get(&(span.start, span.end))
            .cloned()
            .unwrap_or_default();
        if lengths.len() != shape.slice_count() {
            // Arity mismatch: the checker reports it against the base op.
            self.instances
                .entry((library.to_owned(), symbol.to_owned()))
                .or_default()
                .insert(vec![]);
            return Some(format!("{effect}::{symbol}"));
        }
        self.calls.push(ForeignCall {
            span: span.clone(),
            library: library.to_owned(),
            symbol: symbol.to_owned(),
            handler,
            slice_lengths: lengths.clone(),
        });
        let name = types::op_name(symbol, &lengths);
        self.instances
            .entry((library.to_owned(), symbol.to_owned()))
            .or_default()
            .insert(lengths);
        Some(format!("{effect}::{name}"))
    }
}

/// The `.vsys` type mapping and call plans, unchanged, for the differential
/// of their Vesper port (self-hosting SH4 lane 13, #1287,
/// `tests/self_host_ffi_lowering.rs`). Not an API: every function calls the
/// Rust code the compiler runs, and nothing here changes what it does.
#[doc(hidden)]
pub mod plan_probe {
    use super::*;
    use vesper_ffi::{Endian, FieldKind, WireLayout};

    fn packed_u32_struct(layout: &WireLayout) -> bool {
        const FIELD_BYTES: usize = size_of::<u32>();
        const BYTES_PER_C_BYTE: usize = size_of::<u64>() / FIELD_BYTES;
        const MAX_C_BYTES: usize = i32::MAX as usize / BYTES_PER_C_BYTE;
        layout.size() != 0
            && layout.size() <= MAX_C_BYTES
            && layout.alignment() == align_of::<u32>()
            && layout.size().is_multiple_of(FIELD_BYTES)
            && layout.fields().len() == layout.size() / FIELD_BYTES
            && layout.fields().iter().enumerate().all(|(index, field)| {
                field.offset() == index * FIELD_BYTES
                    && matches!(field.kind(), FieldKind::Integer(integer)
                        if integer.bits == u32::BITS as u16
                            && !integer.signed && integer.endian != Endian::Big)
            })
    }

    /// How one foreign parameter maps to source (`types::ParamKind`).
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub enum Kind {
        Value(Type),
        Slice {
            element: Type,
            nullable: bool,
            in_place: bool,
        },
    }
    /// The slice-length vectors used per (library, symbol).
    pub type SliceInstances = BTreeMap<(String, String), BTreeSet<Vec<usize>>>;
    /// One function's source signature, or why it has none.
    pub type Shape = Result<(Vec<(String, Pass, Kind)>, Type), String>;

    /// The declarations `check_module` generates for `imports`.
    pub struct Generated(types::Generated);

    /// `types::Generated::new`.
    pub fn generated(imports: &Imports) -> Result<Generated, FfiError> {
        types::Generated::new(imports).map(Generated)
    }

    impl Generated {
        /// Every function's shape, by library then symbol.
        pub fn shapes(&self, imports: &Imports) -> Vec<(String, String, Shape)> {
            let mut out = vec![];
            for (library, import) in &imports.libraries {
                for f in import.descriptor.functions() {
                    let shape = self.0.shape(library, f).map(|s| {
                        let params = s
                            .params
                            .iter()
                            .map(|p| {
                                let kind = match &p.kind {
                                    ParamKind::Value(t) => Kind::Value(t.clone()),
                                    ParamKind::Slice {
                                        element,
                                        nullable,
                                        in_place,
                                    } => Kind::Slice {
                                        element: element.clone(),
                                        nullable: *nullable,
                                        in_place: *in_place,
                                    },
                                };
                                (p.name.clone(), p.pass, kind)
                            })
                            .collect();
                        (params, s.result.clone())
                    });
                    out.push((library.clone(), f.symbol().to_owned(), shape));
                }
            }
            out
        }
        /// `types::Generated::append` onto an empty module: pass 1 with
        /// `instances: None`, pass 2 with the slice-length vectors used per
        /// (library, symbol).
        pub fn declarations(&self, instances: Option<&SliceInstances>) -> Vec<Item> {
            let mut module = Module::default();
            self.0.append(&mut module, instances);
            module.items
        }
        /// `types::Generated::append` onto `module`, as `check_module` does
        /// after the rewrite: the constants' spans start past the module's.
        pub fn append_to(&self, module: &mut Module, instances: Option<&SliceInstances>) {
            self.0.append(module, instances);
        }
        pub fn is_handle(&self, name: &str) -> bool {
            self.0.is_handle(name)
        }
        pub fn check_collisions(&self, module: &Module) -> Result<(), FfiError> {
            self.0.check_collisions(module)
        }
        pub fn demangle(&self, message: &str) -> String {
            self.0.demangle(message)
        }
    }

    /// `types::op_name`.
    pub fn op_name(symbol: &str, lengths: &[usize]) -> String {
        types::op_name(symbol, lengths)
    }

    /// The slice-length marker of a source `Slice` lent in place.
    pub const SOURCE_SLICE: usize = super::SOURCE_SLICE;

    /// `slice_length`: the arity a pass-1 argument type gives a slice.
    pub fn slice_length(
        ty: Option<&Type>,
        element: &Type,
        nullable: bool,
        in_place: bool,
        span: &Span,
    ) -> Result<usize, FfiError> {
        super::slice_length(ty, element, nullable, in_place, span)
    }

    /// `target_support` of each imported library for `target`.
    pub fn target_support(imports: &Imports, target: &str) -> Vec<(String, Result<(), FfiError>)> {
        let triple: target_lexicon::Triple = match target.parse() {
            Ok(t) => t,
            Err(e) => {
                return vec![(
                    String::new(),
                    Err(FfiError::new(
                        FfiErrorKind::Codegen,
                        format!("invalid target: {e}"),
                        None,
                    )),
                )];
            }
        };
        imports
            .libraries
            .iter()
            .map(|(name, import)| {
                let library = LibraryPlan {
                    name: name.clone(),
                    handler: import.handler,
                    descriptor: import.descriptor.clone(),
                };
                (name.clone(), super::target_support(&library, &triple))
            })
            .collect()
    }

    /// The native walk body hook's view of foreign operation `op` of
    /// `effect` (#2751), read from the plan the compile in progress
    /// installed (`ForeignChecked::with_lowering`): the C symbol a direct
    /// call imports (a callback type's name for a call through a
    /// pointer), then [`BODY_CALL_DIRECT`] (or [`BODY_CALL_INDIRECT`]) and
    /// the call's words when it is a plain call, else [`BODY_CALL_OTHER`]
    /// alone. `None` when
    /// no plan is installed or `effect` is no imported library's.
    ///
    /// A plain call has the `direct` handler, no mapping and no variadic
    /// tail of a callback type on an Apple target (a direct call's first
    /// variadic parameter has [`BODY_PARAM_VARIADIC_FIRST`] or-ed into its
    /// form there; elsewhere variadic words pass like fixed
    /// ones), a direct one no `@vesper-std/cpu` code, and a runtime-shared
    /// symbol only with the runtime's word signature (an indirect one's first parameter is the pointer's handle),
    /// its parameters are scalars, `bool`s, handles, slices, C strings
    /// (a call taking one is refused, `Err`, when a string holds a NUL
    /// byte), packed lists of C strings, or pointers to structs already in their C layout
    /// (`identical_struct`, lent in place) or to scalars (lent
    /// through a word of scratch, [`BODY_PARAM_SCALAR_POINTER`]) and its result is `Unit`, a scalar or a nullable handle (an
    /// `Option` of its struct). Its words are the parameter count, then two
    /// words per parameter, its form ([`BODY_PARAM_SCALAR`],
    /// [`BODY_PARAM_BOOL`], [`BODY_PARAM_HANDLE`], [`BODY_PARAM_SLICE`],
    /// [`BODY_PARAM_CSTR`], [`BODY_PARAM_CSTR_LIST`], [`BODY_PARAM_POINTER`]
    /// or [`BODY_PARAM_SCALAR_POINTER`]) and its word
    /// (`bits | signed << 8` for a scalar, the element's bytes for a
    /// slice, the struct's bytes for a pointer, 0 for the others), then
    /// the result's two: [`BODY_RESULT_UNIT`] and 0,
    /// [`BODY_RESULT_SCALAR`] and its scalar word, or
    /// a nullable pointer form ([`BODY_RESULT_OPTION_HANDLE`] or [`BODY_RESULT_CWSTR`])
    /// and 0, then how the call reads the
    /// OS error code (`errno` imports, a `(value, code)` pair):
    /// [`BODY_ERRNO_NONE`], [`BODY_ERRNO_LOCATION`], [`BODY_ERRNO_ERROR`]
    /// or [`BODY_ERRNO_LAST_ERROR`] (`os_error_symbol` of `target`).
    pub fn body_call(effect: &str, op: &str, target: &str) -> Option<(String, Vec<u64>)> {
        let installed = PLAN.with(|p| p.borrow().is_some());
        if !installed {
            return None;
        }
        let plan = super::op_plan(effect, op).ok()?;
        let function = &plan.function;
        let symbol = plan.link_symbol();
        let triple = target.parse::<target_lexicon::Triple>().ok()?;
        let architecture = triple.architecture;
        let little = triple.endianness() == Ok(target_lexicon::Endianness::Little);
        let scalar = |s: sys::Scalar| u64::from(s.bits()) | u64::from(s.signed()) << SIGNED_SHIFT;
        // A callback type's call goes through the pointer its first
        // (handle) argument holds.
        let call = if function.is_indirect() {
            BODY_CALL_INDIRECT
        } else {
            BODY_CALL_DIRECT
        };
        let apple = triple.vendor == target_lexicon::Vendor::Apple;
        let mut words = vec![call, function.parameters().len() as u64];
        let mut enums = Vec::new();
        for (index, p) in function.parameters().iter().enumerate() {
            let form_at = words.len();
            match p.ty() {
                ParameterType::Value(sys::ValueType::Scalar(s)) => {
                    words.extend([BODY_PARAM_SCALAR, scalar(*s)])
                }
                ParameterType::Value(sys::ValueType::Bool) => words.extend([BODY_PARAM_BOOL, 0]),
                ParameterType::Value(sys::ValueType::Float(f)) => {
                    words.extend([BODY_PARAM_FLOAT, float_bits(*f)])
                }
                ParameterType::Value(sys::ValueType::Enum(e)) => {
                    words.extend([BODY_PARAM_ENUM, scalar(e.scalar())]);
                    enums.push(e.variants().len() as u64);
                    enums.extend(e.variants().iter().map(|(_, value)| *value));
                }
                ParameterType::Handle { handle, .. } if handle.mapping().is_none() => {
                    words.extend([BODY_PARAM_HANDLE, 0])
                }
                // A mapping passes its sequence's `(data, len)` as a pinned
                // buffer does; a consumed one is also unregistered before the
                // call and its header freed after it (the word is the stride).
                ParameterType::Handle { handle, access }
                    if let Some(element) = handle.mapping() =>
                {
                    if *access == sys::HandleAccess::Sink {
                        words.extend([BODY_PARAM_MAPPING_SINK, u64::from(element.bits()) / 8])
                    } else {
                        words.extend([BODY_PARAM_PINNED, 0])
                    }
                }
                ParameterType::Slice {
                    element,
                    access,
                    nullable,
                } => {
                    words.extend([BODY_PARAM_SLICE, element.size() as u64]);
                    // A sequence view is lent in place; a tuple (or an
                    // `Option` of one) is marshalled by its element: the
                    // table says how.
                    let (identical, kind) = match element {
                        sys::Pointee::Scalar(s) => (s.bits() == 64, SLICE_SCALAR),
                        sys::Pointee::Struct(w) => (
                            crate::native::ffi::identical_struct(w.layout(), little),
                            SLICE_STRUCT,
                        ),
                    };
                    enums.push(
                        u64::from(*nullable)
                            | u64::from(*access == sys::Access::Inout) << SLICE_WRITES_SHIFT
                            | u64::from(identical) << SLICE_IDENTICAL_SHIFT,
                    );
                    enums.push(kind);
                    match element {
                        sys::Pointee::Scalar(s) => enums.push(scalar(*s)),
                        sys::Pointee::Struct(w) if !identical => {
                            wire_words(w.layout(), little, &mut enums)
                        }
                        sys::Pointee::Struct(_) => {}
                    }
                }
                // A pinned buffer passes its sequence's `(data, len)`.
                ParameterType::Pinned { .. } => words.extend([BODY_PARAM_PINNED, 0]),
                ParameterType::CStr => words.extend([BODY_PARAM_CSTR, 0]),
                ParameterType::CWStr => words.extend([BODY_PARAM_CWSTR, 0]),
                ParameterType::CStrList => words.extend([BODY_PARAM_CSTR_LIST, 0]),
                // A struct already in its C layout is lent in place.
                ParameterType::Pointer {
                    pointee: sys::Pointee::Struct(w),
                    nullable: false,
                    ..
                } if crate::native::ffi::identical_struct(w.layout(), little) => {
                    words.extend([BODY_PARAM_POINTER, w.layout().size() as u64])
                }
                ParameterType::Pointer {
                    pointee: sys::Pointee::Struct(w),
                    access: sys::PointerAccess::Inout,
                    nullable: false,
                } if little && packed_u32_struct(w.layout()) => {
                    words.extend([BODY_PARAM_PACKED_U32, w.layout().size() as u64]);
                }
                // Any other wire struct is marshalled through a buffer in its
                // C layout and copied back when the callee may write it.
                ParameterType::Pointer {
                    pointee: sys::Pointee::Struct(w),
                    nullable: false,
                    ..
                } => {
                    words.extend([BODY_PARAM_STRUCT_POINTER, w.layout().size() as u64]);
                    // The wire layout joins the enum tables, in parameter
                    // order.
                    wire_words(w.layout(), little, &mut enums);
                }
                // A scalar lent through a word of scratch (#2909).
                ParameterType::Pointer {
                    pointee: sys::Pointee::Scalar(s),
                    nullable: false,
                    ..
                } => words.extend([BODY_PARAM_SCALAR_POINTER, scalar(*s)]),
                // An `Option` of a scalar, in memory: `None` passes `NULL`,
                // `Some` a scratch word (written back when the callee may
                // write it).
                ParameterType::Pointer {
                    pointee: sys::Pointee::Scalar(s),
                    nullable: true,
                    ..
                } => words.extend([BODY_PARAM_OPTION_POINTER, scalar(*s)]),
                // A named Vesper function handed to C as a trampoline of the
                // callback type: its identity, then its C signature after the
                // call's other tail words.
                ParameterType::Function { callback, .. } => {
                    let Some((key, tail)) = callback_words(&plan.library, callback.name()) else {
                        return Some((symbol, vec![BODY_CALL_OTHER]));
                    };
                    words.extend([BODY_PARAM_FUNCTION, key]);
                    enums.extend(tail);
                }
                _ => return Some((symbol, vec![BODY_CALL_OTHER])),
            }
            if apple && function.variadic_from() == Some(index) {
                words[form_at] |= BODY_PARAM_VARIADIC_FIRST;
            }
        }
        match function.result() {
            sys::ValueType::Unit => words.extend([BODY_RESULT_UNIT, 0]),
            sys::ValueType::Scalar(s) => words.extend([BODY_RESULT_SCALAR, scalar(*s)]),
            sys::ValueType::CWStr => words.extend([BODY_RESULT_CWSTR, 0]),
            // A mapping result (`Option[M[len]]`) is built over the memory
            // the library returned: its word is the element's bytes and
            // the C argument that gives the length.
            sys::ValueType::Handle {
                handle,
                nullable: true,
            } if let (Some(element), Some(length)) =
                (handle.mapping(), function.mapping_length()) =>
            {
                let at = function.parameters()[..length]
                    .iter()
                    .map(|p| match p.ty() {
                        ParameterType::Slice { .. } | ParameterType::Pinned { .. } => 2,
                        ParameterType::Handle { handle, .. } if handle.mapping().is_some() => 2,
                        _ => 1,
                    })
                    .sum::<u64>();
                words.extend([
                    BODY_RESULT_OPTION_HANDLE,
                    (u64::from(element.bits()) / 8) | (at << BODY_MAPPING_LENGTH_SHIFT),
                ])
            }
            sys::ValueType::Handle { nullable: true, .. } => {
                words.extend([BODY_RESULT_OPTION_HANDLE, 0])
            }
            // A C string result: a `ChunkSeq[u8]` copy of it, in an `Option`.
            sys::ValueType::CStr => words.extend([BODY_RESULT_CSTR, 0]),
            sys::ValueType::Float(f) => words.extend([BODY_RESULT_FLOAT, float_bits(*f)]),
            sys::ValueType::Bool => words.extend([BODY_RESULT_BOOL, 0]),
            sys::ValueType::Address { pointee, nullable } => words.extend([
                if *nullable {
                    BODY_RESULT_NULLABLE_ADDRESS
                } else {
                    BODY_RESULT_ADDRESS
                },
                (pointee.bytes() - 1) as u64,
            ]),
            sys::ValueType::Enum(e) => {
                words.extend([BODY_RESULT_ENUM, scalar(e.scalar())]);
                enums.push(e.variants().len() as u64);
                enums.extend(e.variants().iter().map(|(_, value)| *value));
            }
            sys::ValueType::NonNullHandle { handle } if handle.mapping().is_none() => {
                words.extend([BODY_RESULT_NONNULL_HANDLE, 0])
            }
            sys::ValueType::Handle {
                handle,
                nullable: false,
            } if handle.mapping().is_none() => words.extend([BODY_RESULT_HANDLE, 0]),
            _ => return Some((symbol, vec![BODY_CALL_OTHER])),
        }
        let errno = if function.reads_errno() {
            match super::os_error_symbol(&triple) {
                Ok((super::ERRNO_LOCATION_SYMBOL, _)) => BODY_ERRNO_LOCATION,
                Ok((super::ERROR_SYMBOL, _)) => BODY_ERRNO_ERROR,
                Ok(_) => BODY_ERRNO_LAST_ERROR,
                Err(_) => return Some((symbol, vec![BODY_CALL_OTHER])),
            }
        } else {
            BODY_ERRNO_NONE
        };
        words.push(errno);
        words.extend(enums);
        // Apple targets pass variadic arguments on the stack, after zero
        // padding words (`sys::Variadic`), which a direct call makes (the
        // first variadic parameter's form is marked); elsewhere a variadic
        // call is a fixed one.
        let plain = !(function.is_indirect()
            && (plan.handler == Handler::IsolatedMpk
                || (apple && function.variadic_from().is_some())))
            && (function.mapping_length().is_none()
                || matches!(
                    function.result(),
                    sys::ValueType::Handle { nullable: true, .. }
                ))
            && (function.is_indirect()
                || cpu::code_for(&symbol, architecture).is_ok_and(|c| c.is_none()));
        if !plain {
            return Some((symbol, vec![BODY_CALL_OTHER]));
        }
        // A runtime symbol with another C signature is called through the
        // runtime's declaration (`foreign_import`).
        if !function.is_indirect()
            && let Some((params, result)) = crate::native::ffi::runtime_import(&symbol)
            && !runtime_words(&symbol, &words)
        {
            words[0] = BODY_CALL_SHARED;
            words.extend([params as u64, u64::from(result)]);
        }
        Some((symbol, words))
    }
    /// A wire struct's layout words: its size, its field count, then per
    /// field `[WIRE_INTEGER, offset, scalar, swap]`, `[WIRE_BYTES, offset,
    /// size]`, `[WIRE_PADDING, offset]` or `[WIRE_STRUCT, offset, layout...]`.
    /// An integer is byte-swapped when its endianness is not the target's.
    fn wire_words(layout: &WireLayout, little: bool, words: &mut Vec<u64>) {
        words.extend([layout.size() as u64, layout.fields().len() as u64]);
        for f in layout.fields() {
            match f.kind() {
                FieldKind::Integer(int) => {
                    let swap = match int.endian {
                        Endian::Native => false,
                        Endian::Little => !little,
                        Endian::Big => little,
                    } && int.bits > 8;
                    words.extend([
                        WIRE_INTEGER,
                        f.offset() as u64,
                        u64::from(int.bits) | u64::from(int.signed) << SIGNED_SHIFT,
                        u64::from(swap),
                    ]);
                }
                FieldKind::Bytes => words.extend([WIRE_BYTES, f.offset() as u64, f.size() as u64]),
                FieldKind::Padding => words.extend([WIRE_PADDING, f.offset() as u64]),
                FieldKind::Struct(inner) => {
                    words.extend([WIRE_STRUCT, f.offset() as u64]);
                    wire_words(inner, little, words);
                }
            }
        }
    }
    /// Whether a direct call of `symbol` with `words` may be planned: a
    /// symbol the runtime does not import, or one whose C signature is
    /// the runtime's word signature (`runtime_import`, #2909), which the
    /// walk calls directly whichever declares it first.
    fn runtime_words(symbol: &str, words: &[u64]) -> bool {
        let Some((params, result)) = crate::native::ffi::runtime_import(symbol) else {
            return true;
        };
        let mut expected = vec![SIGNATURE_WORD; params];
        expected.push(SIGNATURE_RESULT);
        if result {
            expected.push(SIGNATURE_WORD);
        }
        body_signature(words).is_some_and(|k| k == expected)
    }
    /// [`body_signature`]'s mark between the parameters' carriers and the
    /// result's.
    pub const SIGNATURE_RESULT: u64 = u64::MAX;
    /// A 64-bit word's carrier, and a `u8`'s (a `bool`'s).
    const SIGNATURE_WORD: u64 = 64;
    const SIGNATURE_BOOL: u64 = 8;
    /// A float's carrier: its width above this mark, so that no integer
    /// carrier (`bits | signed << 8`, below it) is the same.
    const SIGNATURE_FLOAT: u64 = 1 << 16;
    /// A scalar word's bits (`bits | signed << 8`).
    const SCALAR_BITS: u64 = 0xff;
    /// The C signature of a direct call's [`body_call`] words, as the
    /// carriers it declares its symbol with (@vesper/ffi-lowering
    /// `body_signature`, #2909): each parameter's, then
    /// [`SIGNATURE_RESULT`] and the result's. A 64-bit scalar, a handle,
    /// a C string and a pointer are all one 64-bit word (every native
    /// target has 64-bit pointers), a slice is two and a `bool` is a
    /// `u8`; a narrower scalar keeps its signedness, which picks its
    /// extension. `None` for words that are no direct call's.
    pub fn body_signature(words: &[u64]) -> Option<Vec<u64>> {
        let carrier = |w: u64| {
            if w & SCALAR_BITS == SIGNATURE_WORD {
                SIGNATURE_WORD
            } else {
                w
            }
        };
        let (&call, rest) = words.split_first()?;
        if call != BODY_CALL_DIRECT {
            return None;
        }
        let (&n, mut rest) = rest.split_first()?;
        let mut key = vec![];
        for _ in 0..n {
            let [form, word, tail @ ..] = rest else {
                return None;
            };
            rest = tail;
            match *form {
                BODY_PARAM_SCALAR | BODY_PARAM_ENUM => key.push(carrier(*word)),
                BODY_PARAM_BOOL => key.push(SIGNATURE_BOOL),
                BODY_PARAM_FLOAT => key.push(SIGNATURE_FLOAT | *word),
                BODY_PARAM_SLICE | BODY_PARAM_PINNED | BODY_PARAM_MAPPING_SINK => {
                    key.extend([SIGNATURE_WORD, SIGNATURE_WORD])
                }
                BODY_PARAM_HANDLE
                | BODY_PARAM_CSTR
                | BODY_PARAM_CSTR_LIST
                | BODY_PARAM_CWSTR
                | BODY_PARAM_POINTER
                | BODY_PARAM_SCALAR_POINTER
                | BODY_PARAM_OPTION_POINTER
                | BODY_PARAM_STRUCT_POINTER
                | BODY_PARAM_PACKED_U32 => key.push(SIGNATURE_WORD),
                _ => return None,
            }
        }
        key.push(SIGNATURE_RESULT);
        match rest {
            [BODY_RESULT_UNIT, ..] => {}
            [BODY_RESULT_SCALAR, word, ..] => key.push(carrier(*word)),
            [BODY_RESULT_FLOAT, word, ..] => key.push(SIGNATURE_FLOAT | *word),
            [BODY_RESULT_BOOL, ..] => key.push(SIGNATURE_BOOL),
            [BODY_RESULT_ENUM, word, ..] => key.push(carrier(*word)),
            [
                BODY_RESULT_OPTION_HANDLE
                | BODY_RESULT_CWSTR
                | BODY_RESULT_CSTR
                | BODY_RESULT_NONNULL_HANDLE
                | BODY_RESULT_ADDRESS
                | BODY_RESULT_NULLABLE_ADDRESS
                | BODY_RESULT_HANDLE,
                ..,
            ] => key.push(SIGNATURE_WORD),
            _ => return None,
        }
        Some(key)
    }
    /// [`body_call`]'s forms.
    pub const BODY_CALL_OTHER: u64 = 0;
    pub const BODY_CALL_DIRECT: u64 = 1;
    pub const BODY_CALL_INDIRECT: u64 = 2;
    /// A direct call of a symbol the runtimes import with a C signature other
    /// than their word signature (`runtime_import`): made through the
    /// runtime's declaration, called with the C signature. After the words come
    /// the runtime's parameter count and whether it returns.
    pub const BODY_CALL_SHARED: u64 = 3;
    pub const BODY_PARAM_SCALAR: u64 = 0;
    pub const BODY_PARAM_BOOL: u64 = 1;
    pub const BODY_PARAM_HANDLE: u64 = 2;
    pub const BODY_PARAM_SLICE: u64 = 3;
    pub const BODY_PARAM_CSTR: u64 = 4;
    pub const BODY_PARAM_POINTER: u64 = 5;
    /// A scalar lent through a pointer (`foreign_pointee`): a word of
    /// scratch holding the place's value, copied back after the call.
    pub const BODY_PARAM_SCALAR_POINTER: u64 = 6;
    /// A list of C strings: a `malloc` copy of a byte slice whose NUL-ended
    /// strings a NULL-terminated pointer array points at.
    pub const BODY_PARAM_CSTR_LIST: u64 = 7;
    /// A checked, NUL-terminated copy of a UTF-16 slice.
    pub const BODY_PARAM_CWSTR: u64 = 8;
    /// A non-null inout pointer to contiguous unsigned 32-bit fields.
    pub const BODY_PARAM_PACKED_U32: u64 = 9;
    /// A wire enum's scalar carrier and ordinal-to-discriminant table.
    pub const BODY_PARAM_ENUM: u64 = 10;
    /// A pinned buffer (`Pinned[T]`): its sequence's `(data, len)`, C's to
    /// keep after the call.
    pub const BODY_PARAM_PINNED: u64 = 11;
    /// A consumed mapping (`sink`): `(data, len)`, its range unregistered
    /// before the call and its header freed after it; the word is the
    /// element size in bytes.
    pub const BODY_PARAM_MAPPING_SINK: u64 = 13;
    /// A nullable pointer to a scalar (`Option[T]` in memory); the word is
    /// the scalar.
    pub const BODY_PARAM_OPTION_POINTER: u64 = 14;
    /// A wire struct pointer marshalled through a buffer in its C layout:
    /// the word is the struct's size, its layout words are in the table
    /// after the fixed words, in parameter order with the enum tables.
    pub const BODY_PARAM_STRUCT_POINTER: u64 = 15;
    /// A slice parameter's table words: flags (nullable, writable shifted by
    /// [`SLICE_WRITES_SHIFT`], already in its C layout shifted by
    /// [`SLICE_IDENTICAL_SHIFT`]), the element kind ([`SLICE_SCALAR`] and its
    /// scalar, or [`SLICE_STRUCT`] and, unless identical, its wire layout).
    pub const SLICE_WRITES_SHIFT: u64 = 1;
    pub const SLICE_IDENTICAL_SHIFT: u64 = 2;
    pub const SLICE_SCALAR: u64 = 0;
    pub const SLICE_STRUCT: u64 = 1;
    /// Field kinds in a wire layout's words.
    pub const WIRE_INTEGER: u64 = 0;
    pub const WIRE_BYTES: u64 = 1;
    pub const WIRE_PADDING: u64 = 2;
    pub const WIRE_STRUCT: u64 = 3;
    /// Or-ed into the form of the first variadic parameter of a call on an
    /// Apple target: Apple arm64 passes variadic arguments on the stack, so
    /// the call fills the integer argument registers the fixed words leave
    /// with zero words first (`sys::Variadic`, `foreign_perform`).
    pub const BODY_PARAM_VARIADIC_FIRST: u64 = 256;
    /// A floating-point value: its word is the width, 32 or 64.
    pub const BODY_PARAM_FLOAT: u64 = 12;
    /// A function handed to C through a callback type (`foreign_trampoline`):
    /// its word identifies the callback type ([`callback_key`]), and the
    /// callback's C signature follows the call's other tail words:
    /// [`callback_words`].
    pub const BODY_PARAM_FUNCTION: u64 = 16;
    /// Or-ed into a callback signature word of a float: its width is below.
    pub const BODY_CARRIER_FLOAT: u64 = 1 << 16;
    /// A callback signature's result word when it returns nothing.
    pub const BODY_CALLBACK_NO_RESULT: u64 = 0;
    /// The result word's presence flag: a callback that returns a value.
    pub const BODY_CALLBACK_RESULT: u64 = 1;
    /// The FNV-1a 64-bit offset basis and prime of [`callback_key`].
    const CALLBACK_KEY_BASIS: u64 = 0xcbf2_9ce4_8422_2325;
    const CALLBACK_KEY_PRIME: u64 = 0x0100_0000_01b3;
    /// The separator of `library::callback` in [`callback_key`].
    const CALLBACK_KEY_SEPARATOR: &str = "::";
    pub const BODY_RESULT_UNIT: u64 = 0;
    pub const BODY_RESULT_SCALAR: u64 = 1;
    pub const BODY_RESULT_OPTION_HANDLE: u64 = 2;
    /// Where a mapping result's word keeps the C argument index of its
    /// length, over the element's bytes.
    pub const BODY_MAPPING_LENGTH_SHIFT: u32 = 8;
    pub const BODY_RESULT_CWSTR: u64 = 3;
    /// A C string: an `Option` of a `ChunkSeq[u8]` copy, `None` for `NULL`.
    pub const BODY_RESULT_CSTR: u64 = 4;
    /// A floating-point value: its word is the width, 32 or 64.
    pub const BODY_RESULT_FLOAT: u64 = 5;
    /// A `bool`, validated: `Result[bool, ForeignInvalid]`.
    pub const BODY_RESULT_BOOL: u64 = 6;
    /// A wire enum, validated: `Result[E, ForeignInvalid]`; its word is the
    /// scalar carrier, and its ordinal-to-discriminant table follows the
    /// parameters' (like a parameter's).
    pub const BODY_RESULT_ENUM: u64 = 7;
    /// A handle the library promised (`NonNull`): `NULL` traps. Its word is
    /// the handle struct's bytes when it is kept in memory, else 0.
    pub const BODY_RESULT_NONNULL_HANDLE: u64 = 8;
    /// A handle that may not be `NULL`, validated:
    /// `Result[Handle, ForeignInvalid]`.
    pub const BODY_RESULT_HANDLE: u64 = 9;
    /// Address result's word is the pointee alignment mask.
    pub const BODY_RESULT_ADDRESS: u64 = 10;
    pub const BODY_RESULT_NULLABLE_ADDRESS: u64 = 11;
    /// A float's width in bits (`BODY_PARAM_FLOAT`, `BODY_RESULT_FLOAT`).
    const FLOAT_BITS_F32: u64 = 32;
    const FLOAT_BITS_F64: u64 = 64;
    /// [`body_call`]'s OS error words: none, or the code read after the
    /// call through `__errno_location`, `__error` or `GetLastError`.
    pub const BODY_ERRNO_NONE: u64 = 0;
    pub const BODY_ERRNO_LOCATION: u64 = 1;
    pub const BODY_ERRNO_ERROR: u64 = 2;
    pub const BODY_ERRNO_LAST_ERROR: u64 = 3;
    /// The bit of a scalar word above its width: whether it is signed.
    const SIGNED_SHIFT: u32 = 8;

    /// A float's width in bits.
    fn float_bits(f: sys::Float) -> u64 {
        match f {
            sys::Float::F32 => FLOAT_BITS_F32,
            sys::Float::F64 => FLOAT_BITS_F64,
        }
    }

    /// The identity of callback type `callback` of `library` in a trampoline's
    /// memo: FNV-1a over `library::callback`.
    pub fn callback_key(library: &str, callback: &str) -> u64 {
        [library, CALLBACK_KEY_SEPARATOR, callback]
            .iter()
            .flat_map(|part| part.bytes())
            .fold(CALLBACK_KEY_BASIS, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(CALLBACK_KEY_PRIME)
            })
    }

    /// A [`BODY_PARAM_FUNCTION`]'s words: the callback type's key and the
    /// tail `[n, parameter..., result flag, result?]` of its C signature
    /// (a scalar word, or [`BODY_CARRIER_FLOAT`] and the width). `None`
    /// for a callback the body plans leave to the walk: a parameter or
    /// result other than a scalar or float, or the RISC-V convention that
    /// extends narrow unsigned words.
    fn callback_words(library: &str, callback: &str) -> Option<(u64, Vec<u64>)> {
        let descriptor = super::callback_plan(library, callback).ok()?;
        if descriptor.abi().convention == sys::CallingConvention::Lp64d {
            return None;
        }
        let word = |t: &sys::ValueType| match t {
            sys::ValueType::Scalar(s) => {
                Some(u64::from(s.bits()) | u64::from(s.signed()) << SIGNED_SHIFT)
            }
            sys::ValueType::Float(f) => Some(BODY_CARRIER_FLOAT | float_bits(*f)),
            _ => None,
        };
        // The callback's own parameters follow its pointer (`is_indirect`).
        let mut tail = vec![descriptor.parameters().len() as u64 - 1];
        for p in &descriptor.parameters()[1..] {
            let ParameterType::Value(t) = p.ty() else {
                return None;
            };
            tail.push(word(t)?);
        }
        match descriptor.result() {
            sys::ValueType::Unit => tail.push(BODY_CALLBACK_NO_RESULT),
            t => tail.extend([BODY_CALLBACK_RESULT, word(t)?]),
        }
        Some((callback_key(library, callback), tail))
    }

    /// `op_plan` of operation `op` of `effect`, with the plan
    /// `ForeignChecked::object` installs for `target` (libraries the target
    /// cannot call are blocked): (library, handler, symbol), or the error.
    pub fn op_plan(
        imports: &Imports,
        target: Option<&str>,
        effect: &str,
        op: &str,
    ) -> Result<(String, Handler, String), String> {
        let mut plan = probe_plan(imports);
        if let Some(target) = target {
            let triple: target_lexicon::Triple =
                target.parse().map_err(|e| format!("invalid target: {e}"))?;
            for library in plan.libraries.values() {
                if let Err(e) = super::target_support(library, &triple) {
                    plan.blocked.insert(library.name.clone(), e);
                }
            }
        }
        PLAN.with(|p| *p.borrow_mut() = Some(Rc::new(plan)));
        let _guard = PlanGuard;
        super::op_plan(effect, op).map(|p| (p.library, p.handler, p.function.symbol().to_owned()))
    }

    /// The library plan of `imports`, as `ForeignChecked::with_lowering`
    /// installs it, with no library blocked.
    fn probe_plan(imports: &Imports) -> Plan {
        let mut plan = Plan::default();
        for (name, import) in &imports.libraries {
            plan.libraries.insert(
                effect_name(name),
                LibraryPlan {
                    name: name.clone(),
                    handler: import.handler,
                    descriptor: import.descriptor.clone(),
                },
            );
        }
        plan
    }

    /// [`body_call`] of operation `op` of `effect` over the plan of
    /// `imports` (tests/self_host_ffi_lowering.rs). No form depends on the
    /// target, so this asks for [`PROBE_TARGET`].
    pub fn body_probe(imports: &Imports, effect: &str, op: &str) -> Option<(String, Vec<u64>)> {
        PLAN.with(|p| *p.borrow_mut() = Some(Rc::new(probe_plan(imports))));
        let _guard = PlanGuard;
        body_call(effect, op, PROBE_TARGET)
    }
    /// The target [`body_probe`] names.
    const PROBE_TARGET: &str = "x86_64-unknown-linux-gnu";

    /// Slice lengths by call span, as pass 2 reads them.
    pub type Arities = super::SliceArities;
    /// A pass-1 slice site: the call's span, then each slice argument's
    /// span, element type, nullability and whether it may be lent in place.
    pub type Site = (Span, Vec<(Span, Type, bool, bool)>);

    /// What one `Rewriter` pass leaves: its first error, its pass-1 slice
    /// sites (call span; argument span, element type, nullability, in
    /// place), and its pass-2 slice-length vectors and calls.
    pub struct Rewritten {
        pub error: Option<FfiError>,
        pub sites: Vec<Site>,
        pub instances: SliceInstances,
        pub calls: Vec<ForeignCall>,
    }

    /// `drops::check_rows`.
    pub fn check_drop_rows(world: &World) -> Result<(), FfiError> {
        drops::check_rows(world)
    }

    /// `drops::span_base` + `drops::generated` across all imported libraries.
    pub fn append_drops(module: &mut Module, imports: &Imports) {
        let mut base = drops::span_base(module);
        for (name, import) in &imports.libraries {
            let (items, next) = drops::generated(name, &import.descriptor, base);
            module.items.extend(items);
            base = next;
        }
    }

    /// One `Rewriter` pass over `module`, in place: pass 1 without
    /// `arities`, pass 2 with them.
    pub fn rewrite(
        module: &mut Module,
        imports: &Imports,
        generated: &Generated,
        arities: Option<&Arities>,
    ) -> Rewritten {
        let mut rewriter = Rewriter::new(imports, &generated.0, arities);
        rewriter.module(module);
        let error = rewriter.finish().err();
        Rewritten {
            error,
            sites: std::mem::take(&mut rewriter.slice_sites)
                .into_iter()
                .map(|s| (s.call, s.slices))
                .collect(),
            instances: std::mem::take(&mut rewriter.instances),
            calls: std::mem::take(&mut rewriter.calls),
        }
    }

    /// What `check_module` hands `buffers::check` (the pinned-buffer and
    /// mapping rules, §16.3), and what it returns.
    pub struct BufferProbe {
        /// The pass-2 arities, computed with the drop items appended.
        pub arities: Arities,
        /// The source types that hold foreign memory (`Generated::is_buffer`).
        pub buffers: Vec<String>,
        /// The checked module's expression types.
        pub types: TypeMap,
        pub result: Result<(), FfiError>,
    }

    /// `check_module` up to and including `buffers::check`, or `None` when
    /// it stops before it (an import, rewrite or checker error).
    pub fn buffer_check(module: &Module, imports: &Imports) -> Option<BufferProbe> {
        let generated = types::Generated::new(imports).ok()?;
        generated.check_collisions(module).ok()?;
        let mut module = module.clone();
        append_drops(&mut module, imports);
        let arities = arities(&module, imports, &Generated(generated)).ok()?;
        let generated = types::Generated::new(imports).ok()?;
        let mut second = module;
        let mut rewriter = Rewriter::new(imports, &generated, Some(&arities));
        rewriter.module(&mut second);
        rewriter.finish().ok()?;
        let instances = rewriter.instances;
        generated.append(&mut second, Some(&instances));
        let checked = check::check(&second);
        if !checked.diagnostics.is_empty() {
            return None;
        }
        let result = buffers::check(&second, &checked.expression_types, &generated);
        Some(BufferProbe {
            arities,
            buffers: generated.buffer_names(),
            types: checked.expression_types,
            result,
        })
    }

    /// The pass-2 arities `check_module` computes from pass 1 (without the
    /// drop items it appends first), or the error it stops at.
    pub fn arities(
        module: &Module,
        imports: &Imports,
        generated: &Generated,
    ) -> Result<Arities, FfiError> {
        let mut first = module.clone();
        let mut rewriter = Rewriter::new(imports, &generated.0, None);
        rewriter.module(&mut first);
        rewriter.finish()?;
        let sites = rewriter.slice_sites;
        let mut arities = Arities::new();
        if !sites.is_empty() {
            generated.0.append(&mut first, None);
            let probe = check::check(&first);
            for site in &sites {
                let mut lengths = vec![];
                for (span, element, nullable, in_place) in &site.slices {
                    let ty = probe.expression_types.get(&(span.start, span.end));
                    lengths.push(super::slice_length(
                        ty, element, *nullable, *in_place, span,
                    )?);
                }
                arities.insert((site.call.start, site.call.end), lengths);
            }
        }
        Ok(arities)
    }
}
