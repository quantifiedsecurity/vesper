//! A C-ABI shim over Cranelift 0.125 (self-hosting wave SH0, lane 4, #1126).
//!
//! Stage 2 keeps Cranelift as a vetted external library (owner decision,
//! 2026-11-19) and moves only the compiler's lowering to Vesper. This crate
//! is the boundary: Vesper imports these functions through the `.vsys`
//! library in `packages/vesper-cranelift`, and C callers use
//! `include/vesper_cranelift.h`.
//!
//! Design:
//! - Four opaque handles, each a `linear extern type` on the Vesper side:
//!   [`Module`] (an `ObjectModule`, its signatures, function and data ids and
//!   a reusable `codegen::Context`), [`Builder`] (a `FunctionBuilder` with its
//!   own `Function` and `FunctionBuilderContext`), [`Data`] (a
//!   `DataDescription`) and [`Object`] (the emitted object bytes). Each has
//!   exactly one finalizer, and the consuming calls (`vcl_define_function`,
//!   `vcl_define_data`, `vcl_module_finish`, `vcl_object_publish`) take
//!   ownership.
//! - Everything else is a plain integer: values, blocks, variables, stack
//!   slots, function and signature references and global values are
//!   Cranelift's own entity numbers (so a Vesper lowering and a Rust one
//!   number them the same), module-level signatures, functions and data are
//!   indices into the module's tables, and types, opcodes, condition codes,
//!   linkages, calling conventions, trap codes and memory flags are the codes
//!   of [`codes`].
//! - Instructions are grouped by shape (`vcl_binary(b, op, x, y)`,
//!   `vcl_icmp(b, cc, x, y)`, ...), so about forty calls reach the 99
//!   instructions the compiler uses. `vcl_emit` takes a batch of
//!   word-encoded instructions in one call.
//! - Every `vcl_*` function is `unsafe`: its pointer arguments must be live
//!   handles of the right kind (or null) and `(ptr, len)` pairs valid for
//!   the call, which is what the `.vsys` declarations guarantee to Vesper.
//! - No Cranelift panic crosses the C boundary: every call runs under
//!   `catch_unwind`. A failed call returns [`INVALID`] (or a null handle) and
//!   records a sticky error on its handle; `vcl_define_function` reports it
//!   and `vcl_*_error` reads the message.
#![allow(clippy::missing_safety_doc)]

pub mod codes;
pub mod value_facts;
pub mod windows_unwind;

/// The Cranelift crates the shim wraps, for Rust hosts that build the same
/// IR directly (the comparison tests).
pub use {cranelift_codegen, cranelift_frontend, cranelift_module, cranelift_object};
/// The JIT and host-detection crates exist only outside a Wasm sandbox:
/// under `wasm32-wasip2` (the Cranelift component that Stage 2 calls, #2210)
/// there is no host to detect and no code to map.
#[cfg(not(target_family = "wasm"))]
pub use {cranelift_native, vesper_native_link};

pub mod clif_outline;
pub mod clif_words;
pub mod extras;
#[cfg(all(not(target_family = "wasm"), feature = "fiber-codegen"))]
pub mod fiber_codegen;
pub mod host_isa;
#[cfg(not(target_family = "wasm"))]
pub mod host_jit;
pub mod lend;
pub mod seam;
pub mod seq_extras;
pub mod trace;
pub use extras::{
    vcl_define_function_bytes, vcl_define_trampoline, vcl_module_data_at, vcl_module_data_count,
    vcl_module_data_linkage, vcl_module_data_name, vcl_module_function_at,
    vcl_module_function_linkage, vcl_module_function_signature, vcl_module_last_call_sites,
    vcl_module_last_clif, vcl_module_last_frame_size, vcl_module_last_relocs, vcl_sig_param_ext,
    vcl_sig_return_ext,
};
pub use lend::{
    Crossing, lend, lend_as, lend_module, lend_module_as, lend_with_readonly_data, vcl_call_arg,
    vcl_call_arg_count, vcl_call_args, vcl_call_builder, vcl_call_module, vcl_call_op,
    vcl_call_result, vcl_call_return_builder, vcl_call_return_module,
};
pub use seam::{
    vcl_apply_edits, vcl_builder_finalize, vcl_builder_freshness_words, vcl_cold_helper_func,
    vcl_define_with_cold_helpers, vcl_function_words, vcl_outline_cold, vcl_take_cold_helper,
};
pub use seq_extras::{
    vcl_call_memmove, vcl_call_memset, vcl_declare_anonymous_data, vcl_has_x86_pshufb_lowering,
    vcl_isa_profile_enabled, vcl_isa_triple_arch,
};

use cranelift_codegen::ir::{
    self, AbiParam, BlockArg, Function, InstBuilder, MemFlags, Signature, StackSlotData,
    StackSlotKind, UserFuncName,
};
use cranelift_codegen::{Context, settings, settings::Configurable};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Switch, Variable};
use cranelift_module::{DataDescription, DataId, FuncId, Module as _};
use cranelift_object::{ObjectBuilder, ObjectModule};
#[cfg(not(target_family = "wasm"))]
use host_jit::Jit;
use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

/// The result of a failed call that returns an entity number.
pub const INVALID: u32 = u32::MAX;
/// A `vcl_emit` operand with this bit set names the result of an earlier
/// instruction of the same batch (the low 32 bits are its index).
pub const BATCH_RESULT: u64 = 1 << 63;
/// The bits of a [`BATCH_RESULT`] operand that hold the instruction index.
pub const BATCH_RESULT_INDEX_MASK: u64 = 0xffff_ffff;

/// A consuming call's status: done.
pub(crate) const STATUS_OK: u32 = 0;
/// A consuming call's status: failed, with the handle's error set.
pub(crate) const STATUS_FAILED: u32 = 1;
/// A read-back word the backend gives no value for (an unknown frame
/// offset or relocation target).
pub(crate) const UNKNOWN_WORD: u64 = u64::MAX;
/// What `vcl_compile` returns when it fails.
const COMPILE_FAILED: u64 = u64::MAX;

// ---------------------------------------------------------------------------
// Live-handle counters: the leak tests read them through `live_handles()`.

/// The handle kinds: [`Module`], [`Builder`], [`Data`] and [`Object`].
const HANDLE_KINDS: usize = 4;
static LIVE: [AtomicI64; HANDLE_KINDS] = [
    AtomicI64::new(0),
    AtomicI64::new(0),
    AtomicI64::new(0),
    AtomicI64::new(0),
];
const MODULE: usize = 0;
const BUILDER: usize = 1;
const DATA: usize = 2;
const OBJECT: usize = 3;

/// Live handles of each kind: `[modules, builders, datas, objects]`.
pub fn live_handles() -> [i64; HANDLE_KINDS] {
    std::array::from_fn(|i| LIVE[i].load(Ordering::SeqCst))
}
fn born(kind: usize) {
    LIVE[kind].fetch_add(1, Ordering::SeqCst);
}
fn died(kind: usize) {
    LIVE[kind].fetch_sub(1, Ordering::SeqCst);
}

// ---------------------------------------------------------------------------
// Published objects: a Rust host collects what Vesper finished.

static PUBLISHED: Mutex<BTreeMap<u64, Vec<u8>>> = Mutex::new(BTreeMap::new());
static NEXT_ID: AtomicU64 = AtomicU64::new(1);

/// Take the object bytes `vcl_object_publish` returned `id` for.
pub fn take_published(id: u64) -> Option<Vec<u8>> {
    PUBLISHED.lock().unwrap().remove(&id)
}

// ---------------------------------------------------------------------------
// Handles.

#[derive(Clone, Copy, PartialEq, Eq)]
enum DefinitionReadback {
    None,
    Traps,
    Full,
}

type ObjectDefinition =
    fn(&mut dyn cranelift_module::Module, FuncId, &Context) -> Option<Result<usize, String>>;
static OBJECT_DEFINITION: OnceLock<ObjectDefinition> = OnceLock::new();

/// Install the host's machine encoder for plain object definitions. A
/// declined function still uses the module's compiler. Metadata-producing
/// definitions always go through the compiler that supplies their metadata.
pub fn install_object_definition(define: ObjectDefinition) -> Result<(), ObjectDefinition> {
    OBJECT_DEFINITION.set(define)
}

/// An owned object writer supplied by the host. All definitions and the final
/// serialization go through the same module, including data and relocations.
pub trait ObjectWriter {
    fn module(&self) -> &dyn cranelift_module::Module;
    fn module_mut(&mut self) -> &mut dyn cranelift_module::Module;
    fn emit(self: Box<Self>) -> Result<Vec<u8>, String>;
}

type ObjectFactory = fn(
    &cranelift_codegen::isa::OwnedTargetIsa,
    &str,
    bool,
) -> Option<Result<Box<dyn ObjectWriter>, String>>;
static OBJECT_FACTORY: OnceLock<ObjectFactory> = OnceLock::new();

pub fn install_object_writer(factory: ObjectFactory) -> Result<(), ObjectFactory> {
    OBJECT_FACTORY.set(factory)
}

/// A module under construction: an object file, a JIT image, or a module
/// a Rust host lends for one call ([`lend`]).
pub struct Module {
    m: Backend,
    /// Owned Windows x64 COFF definitions whose prologues need table entries.
    windows_unwind: Option<Vec<windows_unwind::Unwound>>,
    sigs: Vec<Signature>,
    funcs: Vec<FuncId>,
    datas: Vec<DataId>,
    readonly_data: ReadOnlyData,
    lent_readonly_data: Option<NonNull<RefCell<ReadOnlyData>>>,
    /// The C-ABI trampolines made so far ([`Trampolines`]); a lent module
    /// uses the host's, which outlives each lend.
    trampolines: Trampolines,
    lent_trampolines: Option<NonNull<RefCell<Trampolines>>>,
    /// Made on first use, so a lent module costs no allocation.
    ctx: Option<Context>,
    error: Option<String>,
    /// Keep the CLIF text of each defined function (`vcl_module_keep_clif`).
    keep_clif: bool,
    /// Copy definition metadata into the FFI readback buffers.
    definition_readback: DefinitionReadback,
    clif: String,
    code_bytes: u64,
    /// The machine code of the last `vcl_compile` and the Windows x64
    /// unwind information of the last compiled or defined function.
    last_code: Vec<u8>,
    last_unwind: Vec<u8>,
    /// The trap records of the last compiled or defined function: an
    /// offset word and a trap code word per trap (`vcl_module_last_traps`).
    last_traps: Vec<u64>,
    /// JIT or object: what the backend is, or what the host says a lent
    /// module is ([`lend::lend_as`]).
    jit: bool,
    /// Read-back of the last compiled or defined function (SH5 lane 2,
    /// #1325): its relocations (five words each, [`extras::reloc_words`]),
    /// call sites (return offset and frame offset words), frame size and,
    /// with `keep_clif`, its CLIF text.
    last_relocs: Vec<u64>,
    last_call_sites: Vec<u64>,
    last_frame_size: u64,
    last_clif: String,
}

/// Pool of data declarations for immutable payloads and their alignments.
pub type ReadOnlyData = HashMap<u64, HashMap<Box<[u8]>, DataId>>;

/// The C-ABI trampolines of a module: the index of the trampoline of a
/// function (its module index) under a callback type's key, per
/// (function, key).
pub type Trampolines = HashMap<(u32, u64), u32>;

/// What kind of module a handle is (`vcl_module_kind`): Cranelift's
/// modules only differ in how they link, which a lowering must know to
/// choose linkage and colocation as the Rust backend does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum ModuleKind {
    /// An object module (`cranelift_object`).
    Object = 0,
    /// An in-process module: definitions are `Preemptible` and
    /// their references are not colocated.
    Jit = 1,
    /// An object module for a target with no operating system (a
    /// freestanding image), which has no C library to call.
    Freestanding = 2,
}

/// The Cranelift module behind a [`Module`] handle.
// One per handle, and the object backend is the common one: boxing it
// would add an indirection to every call for no saving.
#[allow(clippy::large_enum_variant)]
enum Backend {
    Object(ObjectModule),
    HostObject(Box<dyn ObjectWriter>),
    #[cfg(not(target_family = "wasm"))]
    Jit(Box<Jit>),
    /// A module the Rust host owns and lends for one hook call ([`lend`]).
    /// Its function and data indices are Cranelift's own ids.
    Lent(NonNull<dyn cranelift_module::Module>),
}

#[cfg(not(target_family = "wasm"))]
fn is_jit(m: &Backend) -> bool {
    matches!(m, Backend::Jit(_))
}
#[cfg(target_family = "wasm")]
fn is_jit(_: &Backend) -> bool {
    false
}

impl Module {
    fn get(&self) -> &dyn cranelift_module::Module {
        match &self.m {
            Backend::Object(m) => m,
            Backend::HostObject(m) => m.module(),
            #[cfg(not(target_family = "wasm"))]
            Backend::Jit(m) => &m.module,
            // SAFETY: `lend` keeps the lent module alive and unaliased for
            // the whole call, and the handle never outlives it.
            Backend::Lent(m) => unsafe { m.as_ref() },
        }
    }
    fn get_mut(&mut self) -> &mut dyn cranelift_module::Module {
        match &mut self.m {
            Backend::Object(m) => m,
            Backend::HostObject(m) => m.module_mut(),
            #[cfg(not(target_family = "wasm"))]
            Backend::Jit(m) => &mut m.module,
            // SAFETY: as in `get`.
            Backend::Lent(m) => unsafe { m.as_mut() },
        }
    }
    fn lent(&self) -> bool {
        matches!(self.m, Backend::Lent(_))
    }
    /// The module and its reusable context, both mutable.
    fn parts(&mut self) -> (&mut dyn cranelift_module::Module, &mut Context) {
        if self.ctx.is_none() {
            self.ctx = Some(self.get().make_context());
        }
        let ctx = self.ctx.as_mut().expect("context made above");
        let m: &mut dyn cranelift_module::Module = match &mut self.m {
            Backend::Object(m) => m,
            Backend::HostObject(m) => m.module_mut(),
            #[cfg(not(target_family = "wasm"))]
            Backend::Jit(m) => &mut m.module,
            // SAFETY: as in `get`.
            Backend::Lent(m) => unsafe { m.as_mut() },
        };
        (m, ctx)
    }
    fn empty(m: Backend) -> Module {
        let windows_unwind = match &m {
            Backend::Object(object) => {
                let triple = object.isa().triple();
                (triple.architecture == target_lexicon::Architecture::X86_64
                    && triple.operating_system == target_lexicon::OperatingSystem::Windows
                    && triple.environment == target_lexicon::Environment::Msvc)
                    .then(Vec::new)
            }
            _ => None,
        };
        Module {
            jit: is_jit(&m),
            m,
            windows_unwind,
            sigs: Vec::new(),
            funcs: Vec::new(),
            datas: Vec::new(),
            readonly_data: ReadOnlyData::new(),
            lent_readonly_data: None,
            trampolines: Trampolines::new(),
            lent_trampolines: None,
            ctx: None,
            error: None,
            keep_clif: false,
            definition_readback: DefinitionReadback::Full,
            clif: String::new(),
            code_bytes: 0,
            last_code: Vec::new(),
            last_unwind: Vec::new(),
            last_traps: Vec::new(),
            last_relocs: Vec::new(),
            last_call_sites: Vec::new(),
            last_frame_size: 0,
            last_clif: String::new(),
        }
    }
    /// Keep what [`finished`] read back of the function just compiled or
    /// defined.
    fn keep_last(&mut self, done: Finished, clif: Option<String>) {
        self.last_unwind = done.unwind;
        self.last_traps = done.traps;
        self.last_code = done.code;
        self.last_relocs = extras::reloc_handles(self, done.relocs);
        self.last_call_sites = done.call_sites;
        self.last_frame_size = done.frame_size;
        self.last_clif = clif.unwrap_or_default();
    }
}

thread_local! {
    // Finalized builders edited since the last `vcl_builder_new`: they are
    // parked when the next function starts, which is when a compiler is
    // done with them until it defines them (`Builder::park`).
    static EDITED: std::cell::RefCell<Vec<*mut Builder>> = const { std::cell::RefCell::new(Vec::new()) };
    // Cranelift clears the context on successful finalization. Keep one per
    // thread so sequential builders reuse its allocations.
    static BUILDER_CONTEXT: Cell<Option<Box<FunctionBuilderContext>>> = const { Cell::new(None) };
    // Set on a host's worker threads ([`mark_worker_thread`]).
    static WORKER_THREAD: Cell<bool> = const { Cell::new(false) };
}

/// Edited builders of the worker threads. A worker leaves its builders to the
/// thread that adopts them back (`vcl_builder_from_address`): that thread's
/// next `vcl_builder_new` parks them, so a worker's thread-local list never
/// holds a pointer the other thread frees. Addresses, not pointers, so the
/// list is `Send`.
static WORKER_EDITED: Mutex<Vec<usize>> = Mutex::new(Vec::new());

/// Mark the calling thread as one of a host's `parallel_for` workers
/// (crates/vesper-stage2-runner): the builders it edits are parked by the
/// next `vcl_builder_new` of any thread, not of its own.
pub fn mark_worker_thread() {
    WORKER_THREAD.with(|w| w.set(true));
}

fn worker_edited() -> std::sync::MutexGuard<'static, Vec<usize>> {
    WORKER_EDITED.lock().unwrap_or_else(|e| e.into_inner())
}

/// A function under construction. `fb` borrows `func` and `fctx`, which are
/// boxed so they never move while it lives.
pub struct Builder {
    fb: Option<FunctionBuilder<'static>>,
    /// A builder the Rust host lends for one hook call ([`lend`]): calls
    /// emit into it, and nothing here owns or finalizes it.
    lent: Option<NonNull<FunctionBuilder<'static>>>,
    func: Option<NonNull<Function>>,
    fctx: Option<NonNull<FunctionBuilderContext>>,
    last: Option<ir::Inst>,
    error: Option<String>,
    /// `vcl_builder_finalize` ran: `fb` is gone and `func` is the finished
    /// function, which the CLIF seam (`seam.rs`) reads and edits until
    /// `vcl_define_function` takes it.
    finalized: bool,
    /// The last `vcl_function_words` encoding, read in pieces by offset.
    words: seam::Words,
    /// The last `vcl_builder_freshness_words` encoding, read in pieces by offset.
    freshness_words: seam::Words,
    /// Cold helpers `vcl_outline_cold` split off this function, with their
    /// module function indices and the outliner's keys for them
    /// (`outlined::cold#<index>`), in declaration order.
    cold: std::collections::VecDeque<(u32, String, Function)>,
    /// For a helper from `vcl_take_cold_helper`: its module function index.
    cold_func: Option<u32>,
    /// The calls so far, while [`trace::start`] is in effect.
    trace: Option<Vec<u64>>,
    /// The finished function, serialized, while the builder waits for its
    /// definition ([`Builder::park`]); `func` is `None` meanwhile.
    parked: Option<Vec<u8>>,
}

/// A data object's contents and relocations.
pub struct Data {
    d: DataDescription,
    error: Option<String>,
}

/// Finished object bytes.
pub struct Object {
    bytes: Vec<u8>,
}

impl Drop for Data {
    fn drop(&mut self) {
        died(DATA);
    }
}
impl Drop for Object {
    fn drop(&mut self) {
        died(OBJECT);
    }
}
impl Drop for Builder {
    fn drop(&mut self) {
        if self.lent.is_some() {
            // Lent: the host owns the builder and counts nothing.
            return;
        }
        let this: *mut Builder = self;
        let _ = EDITED.try_with(|e| e.borrow_mut().retain(|p| *p != this));
        worker_edited().retain(|p| *p != this as usize);
        // The builder borrows the boxes: end it first.
        self.fb = None;
        if let Some(f) = self.func.take() {
            // SAFETY: allocated by Box::into_raw in Builder::new and not
            // yet reclaimed (the Option was Some).
            drop(unsafe { Box::from_raw(f.as_ptr()) });
        }
        if let Some(c) = self.fctx.take() {
            // SAFETY: as above.
            drop(unsafe { Box::from_raw(c.as_ptr()) });
        }
        died(BUILDER);
    }
}

impl Builder {
    fn new(sig: Signature) -> Box<Builder> {
        Builder::park_edited();
        let func = NonNull::from(Box::leak(Box::new(Function::with_name_signature(
            UserFuncName::default(),
            sig,
        ))));
        let context = BUILDER_CONTEXT
            .try_with(Cell::take)
            .ok()
            .flatten()
            .unwrap_or_default();
        let fctx = NonNull::from(Box::leak(context));
        // SAFETY: both boxes live until Drop/finish, which drop `fb` first;
        // nothing else touches them while `fb` borrows them.
        let fb = unsafe { FunctionBuilder::new(&mut *func.as_ptr(), &mut *fctx.as_ptr()) };
        born(BUILDER);
        Box::new(Builder {
            fb: Some(fb),
            lent: None,
            func: Some(func),
            fctx: Some(fctx),
            last: None,
            error: None,
            finalized: false,
            words: seam::Words::default(),
            freshness_words: seam::Words::default(),
            cold: Default::default(),
            cold_func: None,
            trace: None,
            parked: None,
        })
    }
    /// Remember finalized builder `b`, edited, to park at the next
    /// [`Builder::new`].
    pub(crate) fn note_edited(b: *mut Builder) {
        if WORKER_THREAD.try_with(Cell::get).unwrap_or(false) {
            let mut list = worker_edited();
            if !list.contains(&(b as usize)) {
                list.push(b as usize);
            }
            return;
        }
        let _ = EDITED.try_with(|e| {
            let mut e = e.borrow_mut();
            if !e.contains(&b) {
                e.push(b);
            }
        });
    }
    /// Stop listing `b`, which is about to be consumed.
    fn forget_edited(b: *mut Builder) {
        let _ = EDITED.try_with(|e| e.borrow_mut().retain(|p| *p != b));
        worker_edited().retain(|p| *p != b as usize);
    }
    /// Park every builder [`Builder::note_edited`] listed.
    fn park_edited() {
        let mut edited = EDITED
            .try_with(|e| std::mem::take(&mut *e.borrow_mut()))
            .unwrap_or_default();
        // The workers' builders. A host joins its workers before it creates
        // the next builder, so no call on them is running.
        edited.extend(
            std::mem::take(&mut *worker_edited())
                .into_iter()
                .map(|a| a as *mut Builder),
        );
        for b in edited {
            // SAFETY: a listed builder is live (Drop removes it) and no call
            // on it is running: this runs from `vcl_builder_new`.
            unsafe { &mut *b }.park();
        }
    }
    /// A finished function waiting for its definition costs far less
    /// serialized than as a `Function`, whose vectors and entity maps keep
    /// room for growth: the deferred definitions of a large library are
    /// gigabytes. Any use of the builder brings it back ([`Builder::unpark`]).
    fn park(&mut self) {
        if self.parked.is_some()
            || !self.finalized
            || self.error.is_some()
            || self.lent.is_some()
            || self.cold_func.is_some()
            || !self.cold.is_empty()
            || self.trace.is_some()
        {
            return;
        }
        let Some(f) = self.func else { return };
        // SAFETY: a finalized builder owns its function and nothing borrows it.
        let Ok(raw) = postcard::to_allocvec(unsafe { f.as_ref() }) else {
            return;
        };
        let mut bytes = lz4_flex::block::compress_prepend_size(&raw);
        drop(raw);
        bytes.shrink_to_fit();
        self.words = seam::Words::default();
        self.func = None;
        // SAFETY: allocated by Box::leak in `new` or `finalized`, and
        // `func` no longer refers to it.
        drop(unsafe { Box::from_raw(f.as_ptr()) });
        self.parked = Some(bytes);
    }
    /// Bring a parked function back.
    fn unpark(&mut self) -> Result<(), String> {
        if let Some(bytes) = self.parked.take() {
            let raw = lz4_flex::block::decompress_size_prepended(&bytes)
                .map_err(|e| format!("parked function: {e}"))?;
            let func: Function =
                postcard::from_bytes(&raw).map_err(|e| format!("parked function: {e}"))?;
            self.func = Some(NonNull::from(Box::leak(Box::new(func))));
        }
        Ok(())
    }
    /// A finalized builder holding `func` (a cold helper).
    fn finalized(func: Function, cold_func: u32) -> Box<Builder> {
        born(BUILDER);
        Box::new(Builder {
            fb: None,
            lent: None,
            func: Some(NonNull::from(Box::leak(Box::new(func)))),
            fctx: None,
            last: None,
            error: None,
            finalized: true,
            words: seam::Words::default(),
            freshness_words: seam::Words::default(),
            cold: Default::default(),
            cold_func: Some(cold_func),
            trace: None,
            parked: None,
        })
    }
    /// Finalize the builder and hand back its function.
    fn finish(mut self) -> Result<Function, String> {
        if let Some(e) = self.error.take() {
            return Err(e);
        }
        self.unpark()?;
        if !self.finalized {
            self.finalize()?;
        }
        let f = self.func.take().ok_or("builder already finished")?;
        // SAFETY: `fb` is gone, so the box is no longer borrowed.
        Ok(*unsafe { Box::from_raw(f.as_ptr()) })
    }
    /// End the function builder and keep the function (finalized state).
    fn finalize(&mut self) -> Result<(), String> {
        let fb = self.fb.take().ok_or("builder already finished")?;
        catch_unwind(AssertUnwindSafe(|| fb.finalize())).map_err(panic_message)?;
        self.finalized = true;
        if let Some(c) = self.fctx.take() {
            // SAFETY: the successfully finalized builder released its borrow
            // and cleared the context. The handle no longer owns this box.
            let context = unsafe { Box::from_raw(c.as_ptr()) };
            let _ = BUILDER_CONTEXT.try_with(|slot| slot.set(Some(context)));
        }
        if let (Some(calls), Some(f)) = (self.trace.take(), self.func) {
            // SAFETY: `fb` is gone, so nothing else borrows the function.
            let func = unsafe { f.as_ref() };
            trace::finished(calls, func.display().to_string(), func.clone());
        }
        Ok(())
    }
    fn fb(&mut self) -> &mut FunctionBuilder<'static> {
        if let Some(lent) = &mut self.lent {
            // SAFETY: `lend` keeps the lent builder alive and unaliased for
            // the whole call, and the handle never outlives it.
            return unsafe { lent.as_mut() };
        }
        self.fb.as_mut().expect("live builder")
    }
    fn live(&self) -> bool {
        self.fb.is_some() || self.lent.is_some()
    }
}

#[cfg(test)]
mod builder_context_tests {
    use super::*;
    use cranelift_codegen::isa::CallConv;

    #[test]
    fn only_finalized_contexts_are_reused() {
        let sig = Signature::new(CallConv::SystemV);
        let mut first = Builder::new(sig.clone());
        let context = first.fctx.unwrap();
        let mut abandoned = Builder::new(sig.clone());
        assert_ne!(abandoned.fctx, Some(context));
        abandoned.fb().declare_var(ir::types::I64);
        drop(abandoned);
        assert!(BUILDER_CONTEXT.with(Cell::take).is_none());

        let fb = first.fb();
        let entry = fb.create_block();
        fb.switch_to_block(entry);
        fb.ins().return_(&[]);
        fb.seal_all_blocks();
        first.finalize().unwrap();
        assert!(first.fctx.is_none());

        let mut reused = Builder::new(sig);
        assert_eq!(reused.fctx, Some(context));
        let fb = reused.fb();
        let entry = fb.create_block();
        fb.switch_to_block(entry);
        fb.ins().return_(&[]);
        fb.seal_all_blocks();
        reused.finalize().unwrap();
    }
}

#[cfg(test)]
mod parked_builder_tests {
    use super::*;
    use cranelift_codegen::isa::CallConv;

    /// A finished builder with a branch, a block parameter and a constant.
    fn finished() -> Box<Builder> {
        let mut sig = Signature::new(CallConv::SystemV);
        sig.params.push(ir::AbiParam::new(ir::types::I64));
        sig.returns.push(ir::AbiParam::new(ir::types::I64));
        let mut b = Builder::new(sig);
        let fb = b.fb();
        let entry = fb.create_block();
        let join = fb.create_block();
        fb.append_block_params_for_function_params(entry);
        fb.switch_to_block(entry);
        let x = fb.block_params(entry)[0];
        let one = fb.ins().iconst(ir::types::I64, 1);
        let sum = fb.ins().iadd(x, one);
        fb.ins().jump(join, &[ir::BlockArg::Value(sum)]);
        fb.switch_to_block(join);
        fb.append_block_param(join, ir::types::I64);
        let p = fb.block_params(join)[0];
        fb.ins().return_(&[p]);
        fb.seal_all_blocks();
        b.finalize().unwrap();
        b
    }

    #[test]
    fn a_parked_function_comes_back_unchanged() {
        let mut b = finished();
        let before = unsafe { b.func.unwrap().as_ref() }.display().to_string();
        b.park();
        assert!(b.func.is_none() && b.parked.is_some());
        b.unpark().unwrap();
        assert!(b.parked.is_none());
        let after = unsafe { b.func.unwrap().as_ref() }.display().to_string();
        assert_eq!(before, after);
    }

    #[test]
    fn builders_edited_before_a_new_one_are_parked_by_it() {
        let mut b = finished();
        let at: *mut Builder = &mut *b;
        Builder::note_edited(at);
        let _next = Builder::new(Signature::new(CallConv::SystemV));
        assert!(b.parked.is_some());
        drop(b);
        EDITED.with(|e| assert!(e.borrow().is_empty()));
    }

    #[test]
    fn a_defined_builder_is_forgotten_at_its_own_address() {
        let b = finished();
        let at = Box::into_raw(b);
        Builder::note_edited(at);
        // SAFETY: `at` is a live owned handle, consumed once here.
        let taken = unsafe { take_builder(at) }.unwrap();
        // `finish` moves the builder out of its box: Drop sees another address.
        taken.finish().unwrap();
        EDITED.with(|e| assert!(e.borrow().is_empty()));
    }
}

/// Records a call on a traced builder (`trace.rs`); `args` runs only then.
pub(crate) fn note(
    b: *mut Builder,
    call: trace::Call,
    args: impl FnOnce() -> Vec<u64>,
    answer: u64,
) {
    // SAFETY: the `.vsys` contract: `b` is null or a live handle.
    let Some(builder) = (unsafe { b.as_mut() }) else {
        return;
    };
    if builder.trace.is_none() {
        return;
    }
    let words = args();
    if let Some(t) = builder.trace.as_mut() {
        trace::push(t, call, &words, answer);
    }
}
/// The words of the signature `sig` of a traced builder's function.
fn import_signature_words(b: *mut Builder, sig: u32) -> Vec<u64> {
    // SAFETY: as in [`note`].
    let Some(builder) = (unsafe { b.as_mut() }) else {
        return Vec::new();
    };
    if sig == INVALID || !builder.live() {
        return Vec::new();
    }
    let f = &builder.fb().func;
    f.dfg
        .signatures
        .get(ir::SigRef::from_u32(sig))
        .map(trace::signature)
        .unwrap_or_default()
}
/// `func`, then the import's `colocated` flag and its signature's words.
fn import_function_words(b: *mut Builder, func: u32, fref: u32) -> Vec<u64> {
    let mut out = vec![u64::from(func)];
    // SAFETY: as in [`note`].
    let Some(builder) = (unsafe { b.as_mut() }) else {
        return out;
    };
    if fref == INVALID || !builder.live() {
        return out;
    }
    let f = &builder.fb().func;
    if let Some(ext) = f.dfg.ext_funcs.get(ir::FuncRef::from_u32(fref)) {
        out.push(u64::from(ext.colocated));
        out.extend(trace::signature(&f.dfg.signatures[ext.signature]));
    }
    out
}
/// `data`, then the global value's `colocated` and `tls` flags.
fn import_data_words(b: *mut Builder, data: u32, gv: u32) -> Vec<u64> {
    let mut out = vec![u64::from(data)];
    // SAFETY: as in [`note`].
    let Some(builder) = (unsafe { b.as_mut() }) else {
        return out;
    };
    if gv == INVALID || !builder.live() {
        return out;
    }
    let f = &builder.fb().func;
    if let Some(ir::GlobalValueData::Symbol { colocated, tls, .. }) =
        f.global_values.get(ir::GlobalValue::from_u32(gv))
    {
        out.push(u64::from(*colocated));
        out.push(u64::from(*tls));
    }
    out
}
/// The module's pointer type and default convention, then the operands.
pub(crate) fn memory_call_words(m: *const Module, a: u32, b: u32, c: u32) -> Vec<u64> {
    // SAFETY: the `.vsys` contract: `m` is null or a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return Vec::new();
    };
    let config = m.get().target_config();
    vec![
        u64::from(codes::ty_code(config.pointer_type())),
        trace::call_conv_code(config.default_call_conv),
        u64::from(a),
        u64::from(b),
        u64::from(c),
    ]
}

fn panic_message(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        format!("cranelift panicked: {s}")
    } else if let Some(s) = p.downcast_ref::<String>() {
        format!("cranelift panicked: {s}")
    } else {
        "cranelift panicked".to_string()
    }
}

/// Run `f` on a live, error-free builder. Errors and panics poison it.
fn with_builder<T>(
    b: *mut Builder,
    fail: T,
    f: impl FnOnce(&mut Builder) -> Result<T, String>,
) -> T {
    // SAFETY: the `.vsys` contract: `b` is a live handle from vcl_builder_new.
    let Some(b) = (unsafe { b.as_mut() }) else {
        return fail;
    };
    if b.error.is_some() || !b.live() {
        return fail;
    }
    match catch_unwind(AssertUnwindSafe(|| f(b))) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            b.error = Some(e);
            fail
        }
        Err(p) => {
            b.error = Some(panic_message(p));
            fail
        }
    }
}
fn with_module<T>(m: *mut Module, fail: T, f: impl FnOnce(&mut Module) -> Result<T, String>) -> T {
    // SAFETY: the `.vsys` contract: `m` is a live handle from vcl_module_new.
    let Some(m) = (unsafe { m.as_mut() }) else {
        return fail;
    };
    match catch_unwind(AssertUnwindSafe(|| f(m))) {
        Ok(Ok(v)) => v,
        Ok(Err(e)) => {
            m.error.get_or_insert(e);
            fail
        }
        Err(p) => {
            m.error.get_or_insert(panic_message(p));
            fail
        }
    }
}

/// # Safety
/// `ptr` is valid for `len` elements (the `.vsys` CSlice contract).
unsafe fn slice<'a, T>(ptr: *const T, len: usize) -> &'a [T] {
    if len == 0 || ptr.is_null() {
        &[]
    } else {
        // SAFETY: the caller lends `len` elements at `ptr` for the call.
        unsafe { std::slice::from_raw_parts(ptr, len) }
    }
}
/// # Safety
/// As [`slice`], writable.
unsafe fn slice_mut<'a, T>(ptr: *mut T, len: usize) -> &'a mut [T] {
    if len == 0 || ptr.is_null() {
        &mut []
    } else {
        // SAFETY: the caller lends `len` elements at `ptr` for the call.
        unsafe { std::slice::from_raw_parts_mut(ptr, len) }
    }
}
fn text(bytes: &[u8]) -> Result<&str, String> {
    std::str::from_utf8(bytes).map_err(|e| format!("not UTF-8: {e}"))
}
fn ty(code: u32) -> Result<ir::Type, String> {
    codes::ty(code).ok_or_else(|| format!("unknown type code {code}"))
}
fn value(v: u32) -> ir::Value {
    ir::Value::from_u32(v)
}
fn builder_value(b: &mut Builder, id: u32) -> Result<ir::Value, String> {
    if id != INVALID {
        let val = value(id);
        if b.fb().func.dfg.value_is_valid(val) {
            return Ok(val);
        }
    }
    Err(format!("invalid builder value {id}"))
}
fn block(v: u32) -> ir::Block {
    ir::Block::from_u32(v)
}
/// Most calls and branches pass at most this many operands.
const INLINE_ARGUMENT_CAPACITY: usize = 8;

enum Arguments<T> {
    Inline {
        storage: [T; INLINE_ARGUMENT_CAPACITY],
        len: usize,
    },
    Heap(Vec<T>),
}

impl<T> Arguments<T> {
    fn as_slice(&self) -> &[T] {
        match self {
            Self::Inline { storage, len } => &storage[..*len],
            Self::Heap(values) => values,
        }
    }
}

/// Decode directly to the operands the instruction needs. Report [`INVALID`]
/// as an error in all builds, including the Wasm component where a panic
/// cannot be caught (#2210).
fn arguments<T: Copy>(
    ptr: *const u32,
    len: usize,
    convert: impl Fn(ir::Value) -> T,
) -> Result<Arguments<T>, String> {
    // SAFETY: the `.vsys` CSlice contract.
    let ids = unsafe { slice(ptr, len) };
    let items = ids.iter().map(|&v| {
        if v == INVALID {
            Err("invalid value number in an argument list".to_string())
        } else {
            Ok(convert(value(v)))
        }
    });
    if ids.len() > INLINE_ARGUMENT_CAPACITY {
        return items.collect::<Result<Vec<_>, _>>().map(Arguments::Heap);
    }
    let mut storage = [convert(value(0)); INLINE_ARGUMENT_CAPACITY];
    for (slot, item) in storage.iter_mut().zip(items) {
        *slot = item?;
    }
    Ok(Arguments::Inline {
        storage,
        len: ids.len(),
    })
}

#[cfg(test)]
mod argument_tests {
    use super::*;

    #[test]
    fn short_and_long_operands_keep_their_order() {
        let ids: [u32; INLINE_ARGUMENT_CAPACITY + 1] = std::array::from_fn(|i| (i + 1) as u32);
        for len in [0, 1, INLINE_ARGUMENT_CAPACITY, ids.len()] {
            let args = arguments(ids.as_ptr(), len, BlockArg::Value).unwrap();
            let expected: Vec<_> = ids[..len]
                .iter()
                .map(|&id| BlockArg::Value(value(id)))
                .collect();
            assert_eq!(args.as_slice(), expected);
            assert_eq!(
                matches!(args, Arguments::Inline { .. }),
                len <= INLINE_ARGUMENT_CAPACITY
            );
        }
    }

    #[test]
    fn invalid_operands_are_errors_in_both_storage_paths() {
        let mut ids = [1; INLINE_ARGUMENT_CAPACITY + 1];
        ids[INLINE_ARGUMENT_CAPACITY - 1] = INVALID;
        for len in [INLINE_ARGUMENT_CAPACITY, ids.len()] {
            let err = arguments(ids.as_ptr(), len, std::convert::identity).err();
            assert_eq!(
                err.as_deref(),
                Some("invalid value number in an argument list")
            );
        }
    }
}
fn copy_out(src: &[u8], offset: u64, out: *mut u8, len: usize) -> u64 {
    // SAFETY: the `.vsys` CSlice contract.
    let out = unsafe { slice_mut(out, len) };
    let from = usize::try_from(offset).unwrap_or(usize::MAX).min(src.len());
    let n = out.len().min(src.len() - from);
    out[..n].copy_from_slice(&src[from..from + n]);
    n as u64
}

// ---------------------------------------------------------------------------
// Modules.

/// A module flag for consumers that only finish and emit the object.
const SKIP_DEFINITION_READBACK: &str = "vesper_definition_readback=false";
const TRAP_DEFINITION_READBACK: &str = "vesper_definition_readback=traps";
const SPLIT_FUNCTION_SECTIONS: &str = "vesper_function_sections=true";
/// What separates the `key=value` pairs of a module's flags.
const FLAG_SEPARATORS: [char; 2] = [';', '\n'];
/// The object name of a module created without one.
const DEFAULT_MODULE_NAME: &str = "vesper";

/// The ISA for `triple` (empty: the host) with Cranelift `flags`.
fn isa_for<'a>(
    triple: &str,
    flags: impl Iterator<Item = &'a str>,
) -> Result<cranelift_codegen::isa::OwnedTargetIsa, String> {
    let mut fb = settings::builder();
    let mut isa_builder = if triple.is_empty() {
        host_isa::host_isa_builder()?
    } else {
        let t: target_lexicon::Triple = triple.parse().map_err(|e| format!("triple: {e}"))?;
        cranelift_codegen::isa::lookup(t).map_err(|e| e.to_string())?
    };
    for line in flags.map(str::trim).filter(|l| {
        !l.is_empty()
            && ![
                SKIP_DEFINITION_READBACK,
                TRAP_DEFINITION_READBACK,
                SPLIT_FUNCTION_SECTIONS,
            ]
            .contains(l)
    }) {
        let (k, v) = line
            .split_once('=')
            .ok_or_else(|| format!("flag '{line}' is not key=value"))?;
        // A shared flag, else one of the ISA's own (`has_zca` on RISC-V,
        // SH4 lane 14): a name neither knows keeps the shared error.
        if let Err(e) = fb.set(k.trim(), v.trim()) {
            isa_builder
                .set(k.trim(), v.trim())
                .map_err(|_| format!("flag {k}: {e}"))?;
        }
    }
    let flags = settings::Flags::new(fb);
    isa_builder.finish(flags).map_err(|e| e.to_string())
}

fn new_module(triple: &str, flags: &str, name: &str) -> Result<Module, String> {
    let isa = isa_for(triple, flags.split(FLAG_SEPARATORS))?;
    let name = if name.is_empty() {
        DEFAULT_MODULE_NAME
    } else {
        name
    };
    let is_windows = isa.triple().operating_system == target_lexicon::OperatingSystem::Windows;
    let has_flag = |flag| flags.split(FLAG_SEPARATORS).any(|part| part.trim() == flag);
    let split = !is_windows && has_flag(SPLIT_FUNCTION_SECTIONS);
    let backend = if let Some(writer) = OBJECT_FACTORY
        .get()
        .and_then(|make| make(&isa, name, split))
    {
        Backend::HostObject(writer?)
    } else {
        let mut builder = ObjectBuilder::new(isa, name, cranelift_module::default_libcall_names())
            .map_err(|e| e.to_string())?;
        builder.per_function_section(split);
        Backend::Object(ObjectModule::new(builder))
    };
    born(MODULE);
    let mut module = Module::empty(backend);
    module.definition_readback = if has_flag(SKIP_DEFINITION_READBACK) {
        DefinitionReadback::None
    } else if has_flag(TRAP_DEFINITION_READBACK) {
        DefinitionReadback::Traps
    } else {
        DefinitionReadback::Full
    };
    Ok(module)
}

#[cfg(not(target_family = "wasm"))]
fn new_jit_module(flags: &str, symbols: &str, addrs: &[u64]) -> Result<Module, String> {
    const EXPLICIT_IMPORTS: &str = "vesper_explicit_jit_imports=true";
    let parts = flags.split(FLAG_SEPARATORS).map(str::trim);
    let explicit = parts.clone().any(|part| part == EXPLICIT_IMPORTS);
    let isa = isa_for("", parts.filter(|part| *part != EXPLICIT_IMPORTS))?;
    let names: Vec<&str> = symbols
        .split('\n')
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .collect();
    if names.len() != addrs.len() {
        return Err(format!(
            "{} symbol names for {} addresses",
            names.len(),
            addrs.len()
        ));
    }
    let imports = names
        .into_iter()
        .zip(addrs)
        .map(|(name, &addr)| (name.to_owned(), addr as usize as *const u8))
        .collect();
    born(MODULE);
    let mut jit = Jit::new(isa, imports);
    if explicit {
        jit.require_explicit_imports();
    }
    Ok(Module::empty(Backend::Jit(Box::new(jit))))
}

/// The error of the last module constructor that returned null.
static NEW_ERROR: Mutex<String> = Mutex::new(String::new());

/// Create an object module for `triple` (empty: the host) with Cranelift
/// `flags` (`key=value` pairs separated by `;` or newlines). Returns null on
/// error; `vcl_new_error` reads the message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_new(
    triple: *const u8,
    triple_len: usize,
    flags: *const u8,
    flags_len: usize,
    name: *const u8,
    name_len: usize,
) -> *mut Module {
    let made = catch_unwind(|| {
        // SAFETY: the `.vsys` CSlice contract.
        let (t, f, n) = unsafe {
            (
                slice(triple, triple_len),
                slice(flags, flags_len),
                slice(name, name_len),
            )
        };
        new_module(text(t)?, text(f)?, text(n)?)
    })
    .unwrap_or_else(|p| Err(panic_message(p)));
    match made {
        Ok(m) => Box::into_raw(Box::new(m)),
        Err(e) => {
            *NEW_ERROR.lock().unwrap() = e;
            std::ptr::null_mut()
        }
    }
}

/// Copy the last constructor error into `out`; returns its full length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_new_error(out: *mut u8, out_len: usize) -> u64 {
    let e = NEW_ERROR.lock().unwrap();
    copy_out(e.as_bytes(), 0, out, out_len);
    e.len() as u64
}

/// Free a module without finishing it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_free(m: *mut Module) {
    // SAFETY: a live handle; a lent one belongs to `lend`'s frame.
    if unsafe { m.as_ref() }.is_some_and(Module::lent) {
        return;
    }
    if !m.is_null() {
        // SAFETY: the sink import consumes the handle exactly once.
        drop(unsafe { Box::from_raw(m) });
        died(MODULE);
    }
}

/// The module's first error (0 if none), copied into `out`; returns its length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_error(m: *const Module, out: *mut u8, out_len: usize) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    let e = m.error.as_deref().unwrap_or("");
    copy_out(e.as_bytes(), 0, out, out_len);
    e.len() as u64
}

/// The target's pointer type code (`VCL_I64` on 64-bit targets).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_pointer_type(m: *const Module) -> u32 {
    // SAFETY: a live handle.
    unsafe { m.as_ref() }.map_or(INVALID, |m| {
        codes::ty_code(m.get().target_config().pointer_type())
    })
}

/// Keep the CLIF text of every function defined from now on.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_keep_clif(m: *mut Module, keep: bool) {
    with_module(m, (), |m| {
        m.keep_clif = keep;
        Ok(())
    })
}

/// Bytes of machine code defined so far.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_code_bytes(m: *const Module) -> u64 {
    // SAFETY: a live handle.
    unsafe { m.as_ref() }.map_or(0, |m| m.code_bytes)
}

/// Copy the kept CLIF text from `offset` into `out`; returns its full length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_clif(
    m: *const Module,
    offset: u64,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    copy_out(m.clif.as_bytes(), offset, out, out_len);
    m.clif.len() as u64
}

/// Rust hosts: the kept CLIF text.
pub fn module_clif(m: &Module) -> &str {
    &m.clif
}

/// A new signature with calling convention `call_conv`; returns its index.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_sig_new(m: *mut Module, call_conv: u32) -> u32 {
    with_module(m, INVALID, |m| {
        let cc = codes::call_conv(call_conv, m.get().isa().default_call_conv())
            .ok_or_else(|| format!("unknown calling convention {call_conv}"))?;
        m.sigs.push(Signature::new(cc));
        Ok((m.sigs.len() - 1) as u32)
    })
}
fn sig_mut(m: &mut Module, sig: u32) -> Result<&mut Signature, String> {
    m.sigs
        .get_mut(sig as usize)
        .ok_or_else(|| format!("unknown signature {sig}"))
}
/// Append a parameter of type `ty` to signature `sig`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_sig_param(m: *mut Module, sig: u32, ty_code: u32) -> u32 {
    with_module(m, INVALID, |m| {
        let t = ty(ty_code)?;
        let s = sig_mut(m, sig)?;
        s.params.push(AbiParam::new(t));
        Ok((s.params.len() - 1) as u32)
    })
}
/// Append a result of type `ty` to signature `sig`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_sig_return(m: *mut Module, sig: u32, ty_code: u32) -> u32 {
    with_module(m, INVALID, |m| {
        let t = ty(ty_code)?;
        let s = sig_mut(m, sig)?;
        s.returns.push(AbiParam::new(t));
        Ok((s.returns.len() - 1) as u32)
    })
}

/// Declare function `name` with `linkage` and signature `sig`; returns the
/// module's function index (declaring a name again returns the same index).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_declare_function(
    m: *mut Module,
    name: *const u8,
    name_len: usize,
    linkage: u32,
    sig: u32,
) -> u32 {
    with_module(m, INVALID, |m| {
        // SAFETY: the `.vsys` CSlice contract.
        let name = text(unsafe { slice(name, name_len) })?;
        let l = codes::linkage(linkage).ok_or_else(|| format!("unknown linkage {linkage}"))?;
        let s = m
            .sigs
            .get(sig as usize)
            .ok_or_else(|| format!("unknown signature {sig}"))?
            .clone();
        let id = m
            .get_mut()
            .declare_function(name, l, &s)
            .map_err(|e| e.to_string())?;
        Ok(func_index(m, id))
    })
}
/// Declare data `name`; returns the module's data index.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_declare_data(
    m: *mut Module,
    name: *const u8,
    name_len: usize,
    linkage: u32,
    writable: bool,
    tls: bool,
) -> u32 {
    with_module(m, INVALID, |m| {
        // SAFETY: the `.vsys` CSlice contract.
        let name = text(unsafe { slice(name, name_len) })?;
        let l = codes::linkage(linkage).ok_or_else(|| format!("unknown linkage {linkage}"))?;
        let id = m
            .get_mut()
            .declare_data(name, l, writable, tls)
            .map_err(|e| e.to_string())?;
        Ok(data_index(m, id))
    })
}
/// The handle's index of a declared function: Cranelift's own id in a lent
/// module, else a slot of the module's table.
fn func_index(m: &mut Module, id: FuncId) -> u32 {
    if m.lent() {
        id.as_u32()
    } else {
        index_of(&mut m.funcs, id)
    }
}
fn data_index(m: &mut Module, id: DataId) -> u32 {
    if m.lent() {
        id.as_u32()
    } else {
        index_of(&mut m.datas, id)
    }
}
fn index_of<T: PartialEq>(table: &mut Vec<T>, id: T) -> u32 {
    if let Some(i) = table.iter().position(|x| *x == id) {
        return i as u32;
    }
    table.push(id);
    (table.len() - 1) as u32
}
fn func_id(m: &Module, f: u32) -> Result<FuncId, String> {
    if m.lent() {
        return Ok(FuncId::from_u32(f));
    }
    m.funcs
        .get(f as usize)
        .copied()
        .ok_or_else(|| format!("unknown function {f}"))
}
fn data_id(m: &Module, d: u32) -> Result<DataId, String> {
    if m.lent() {
        return Ok(DataId::from_u32(d));
    }
    m.datas
        .get(d as usize)
        .copied()
        .ok_or_else(|| format!("unknown data {d}"))
}

/// Compile and define function `func` from the finished builder `b`
/// (consumed). Returns 0, or 1 with the module's error set.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_define_function(m: *mut Module, func: u32, b: *mut Builder) -> u32 {
    let Some(b) = (unsafe { take_builder(b) }) else {
        return with_module(m, STATUS_FAILED, |_| {
            Err("a lent or null builder cannot be defined".into())
        });
    };
    with_module(m, STATUS_FAILED, |m| {
        let id = func_id(m, func)?;
        let f = b.finish()?;
        let keep_clif = m.keep_clif;
        let jit = m.jit;
        let readback = m.definition_readback;
        let collect_unwind = m.windows_unwind.is_some();
        let mut unwind = None;
        let (module, ctx) = m.parts();
        ctx.func = f;
        if jit {
            normalize_jit_references(&mut ctx.func);
        }
        let clif = keep_clif.then(|| ctx.func.display().to_string());
        let r = if readback == DefinitionReadback::None
            && !jit
            && !collect_unwind
            && let Some(define) = OBJECT_DEFINITION.get()
            && let Some(result) = define(module, id, ctx)
        {
            result.map(|size| Finished {
                code_size: size as u64,
                ..Default::default()
            })
        } else {
            let mut result = module.define_function(id, ctx);
            if collect_unwind && result.is_ok() {
                let name = module.declarations().get_function_decl(id).linkage_name(id);
                match windows_unwind::Unwound::from_context(
                    id,
                    name.into_owned(),
                    ctx,
                    module.isa(),
                ) {
                    Ok(record) => unwind = Some(record),
                    Err(error) => result = Err(error.into()),
                }
            }
            finished(module.isa(), ctx, result, readback, unwind.as_ref())
        };
        module.clear_context(ctx);
        if let Some(clif) = &clif {
            m.clif.push_str(clif);
        }
        let done = r?;
        if let (Some(records), Some(record)) = (&mut m.windows_unwind, unwind) {
            records.push(record);
        }
        m.code_bytes += done.code_size;
        m.keep_last(done, clif);
        Ok(STATUS_OK)
    })
}

/// What the Rust backend does to a JIT definition before compiling it
/// (`DefinitionLinkage::Jit.normalize_references` in src/native.rs): JIT
/// allocations need not be within a 32-bit displacement of one another, so
/// no function or symbol reference is colocated.
fn normalize_jit_references(function: &mut ir::Function) {
    for target in function.dfg.ext_funcs.values_mut() {
        target.colocated = false;
    }
    for global in function.global_values.values_mut() {
        if let ir::GlobalValueData::Symbol { colocated, .. } = global {
            *colocated = false;
        }
    }
}

/// Take ownership of builder `b` for a consuming call. A lent builder
/// stays with its host and a null one is refused: both are `None`.
///
/// # Safety
/// `b` is null or a live handle.
unsafe fn take_builder(b: *mut Builder) -> Option<Box<Builder>> {
    // SAFETY: a live handle or null.
    let lent = unsafe { b.as_ref() }.is_none_or(|b| b.lent.is_some());
    if !lent {
        // `Builder::finish` moves the builder out of its box, so Drop would
        // see another address: forget the handle while it is still this one.
        Builder::forget_edited(b);
    }
    // SAFETY: an owned handle, consumed exactly once by the sink import.
    (!lent).then(|| unsafe { Box::from_raw(b) })
}

/// The compiled code and Windows x64 unwind information of the function
/// `ctx` just compiled, or the compile's error with verifier errors
/// pretty-printed.
/// What [`finished`] keeps of a compiled function.
#[derive(Default)]
struct Finished {
    code_size: u64,
    code: Vec<u8>,
    /// Windows x64 unwind information (empty elsewhere).
    unwind: Vec<u8>,
    /// Offset and trap code words, one pair per trap.
    traps: Vec<u64>,
    /// Relocations, five words each, naming functions and data by
    /// Cranelift id (`Module::keep_last` makes them handle indices).
    relocs: Vec<u64>,
    /// Return offset and frame offset (`u64::MAX`: unknown) per call site.
    call_sites: Vec<u64>,
    frame_size: u64,
}

fn finished(
    isa: &dyn cranelift_codegen::isa::TargetIsa,
    ctx: &Context,
    r: Result<(), cranelift_module::ModuleError>,
    readback: DefinitionReadback,
    recorded: Option<&windows_unwind::Unwound>,
) -> Result<Finished, String> {
    match r {
        Ok(()) => {
            let Some(c) = ctx.compiled_code() else {
                return Ok(Finished::default());
            };
            let code_size = c.code_buffer().len() as u64;
            if readback == DefinitionReadback::None {
                return Ok(Finished {
                    code_size,
                    ..Default::default()
                });
            }
            let traps = c
                .buffer
                .traps()
                .iter()
                .flat_map(|t| [u64::from(t.offset), u64::from(t.code.as_raw().get())])
                .collect();
            if readback == DefinitionReadback::Traps {
                return Ok(Finished {
                    code_size,
                    traps,
                    ..Default::default()
                });
            }
            let mut unwind = Vec::new();
            if let Some(recorded) = recorded {
                unwind = recorded.info.clone().unwrap_or_default();
            } else if isa.triple().operating_system == target_lexicon::OperatingSystem::Windows
                && let Ok(Some(cranelift_codegen::isa::unwind::UnwindInfo::WindowsX64(info))) =
                    c.create_unwind_info(isa)
            {
                unwind = vec![0; info.emit_size()];
                info.emit(&mut unwind);
            }
            Ok(Finished {
                code_size,
                code: c.code_buffer().to_vec(),
                unwind,
                traps,
                relocs: extras::reloc_words(&ctx.func, c.buffer.relocs()),
                call_sites: c
                    .buffer
                    .call_sites()
                    .flat_map(|s| {
                        [
                            u64::from(s.ret_addr),
                            s.frame_offset.map_or(UNKNOWN_WORD, u64::from),
                        ]
                    })
                    .collect(),
                frame_size: u64::from(c.frame_size),
            })
        }
        Err(cranelift_module::ModuleError::Compilation(
            cranelift_codegen::CodegenError::Verifier(errs),
        )) => Err(cranelift_codegen::print_errors::pretty_verifier_error(
            &ctx.func, None, errs,
        )),
        Err(e) => Err(format!("{e:?}")),
    }
}

/// Define data `data` from description `d` (consumed). Returns 0 or 1.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_define_data(m: *mut Module, data: u32, d: *mut Data) -> u32 {
    // SAFETY: the sink import consumes the description exactly once.
    let d = (!d.is_null()).then(|| unsafe { Box::from_raw(d) });
    with_module(m, STATUS_FAILED, |m| {
        let id = data_id(m, data)?;
        let mut d = d.ok_or("null data")?;
        if let Some(e) = d.error.take() {
            return Err(e);
        }
        m.get_mut()
            .define_data(id, &d.d)
            .map_err(|e| e.to_string())?;
        Ok(STATUS_OK)
    })
}

/// Return the data index for immutable, relocation-free bytes at `align`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_intern_readonly_data(
    m: *mut Module,
    bytes: *const u8,
    len: usize,
    align: u64,
) -> u32 {
    with_module(m, INVALID, |m| {
        if !align.is_power_of_two() {
            return Err("read-only data alignment must be a power of two".into());
        }
        // SAFETY: the `.vsys` CSlice contract.
        let bytes = unsafe { slice(bytes, len) };
        let lookup = |pool: &ReadOnlyData| pool.get(&align)?.get(bytes).copied();
        // SAFETY: a lent pool lives for the whole call to `lend_parts`.
        let lent = m.lent_readonly_data.map(|pool| unsafe { pool.as_ref() });
        let existing = match lent {
            Some(pool) => lookup(&pool.borrow()),
            None => lookup(&m.readonly_data),
        };
        if let Some(id) = existing {
            return Ok(data_index(m, id));
        }
        let backend = m.get_mut();
        let id = backend
            .declare_anonymous_data(false, false)
            .map_err(|error| error.to_string())?;
        let bytes: Box<[u8]> = bytes.into();
        let mut description = DataDescription::new();
        description.define(bytes.clone());
        description.set_align(align);
        backend
            .define_data(id, &description)
            .map_err(|error| error.to_string())?;
        match lent {
            Some(pool) => pool
                .borrow_mut()
                .entry(align)
                .or_default()
                .insert(bytes, id),
            None => m.readonly_data.entry(align).or_default().insert(bytes, id),
        };
        Ok(data_index(m, id))
    })
}

/// Finish the module (consumed) and emit its object. Returns null on error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_finish(m: *mut Module) -> *mut Object {
    if m.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: a live handle.
    if let Some(lent) = unsafe { m.as_mut() }.filter(|m| m.lent() || m.jit) {
        let e = if lent.lent() {
            "a lent module is finished by its host"
        } else {
            "a JIT module is finalized (vcl_module_finalize), not finished"
        };
        lent.error.get_or_insert(e.into());
        *NEW_ERROR.lock().unwrap() = e.into();
        if !lent.lent() {
            // The `sink` import gave up the handle: free the JIT module and
            // its code rather than leak them.
            // SAFETY: an owned handle, consumed exactly once here.
            unsafe { vcl_module_free(m) };
        }
        return std::ptr::null_mut();
    }
    // SAFETY: the sink import consumes the module exactly once.
    let m = *unsafe { Box::from_raw(m) };
    died(MODULE);
    if let Some(e) = &m.error {
        *NEW_ERROR.lock().unwrap() = e.clone();
        return std::ptr::null_mut();
    }
    let made = catch_unwind(AssertUnwindSafe(move || match m.m {
        Backend::Object(object) => {
            let mut product = object.finish();
            if let Some(records) = m.windows_unwind {
                windows_unwind::write_unwind_tables(&mut product, &records)
                    .map_err(|error| format!("{}: {}", error.function, error.reason))?;
            }
            product.emit().map_err(|e| e.to_string())
        }
        Backend::HostObject(object) => object.emit(),
        _ => unreachable!("only object modules reach here"),
    }))
    .unwrap_or_else(|p| Err(panic_message(p)));
    match made {
        Ok(bytes) => {
            born(OBJECT);
            Box::into_raw(Box::new(Object { bytes }))
        }
        Err(e) => {
            *NEW_ERROR.lock().unwrap() = e;
            std::ptr::null_mut()
        }
    }
}

// ---------------------------------------------------------------------------
// Objects.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_object_len(o: *const Object) -> u64 {
    // SAFETY: a live handle.
    unsafe { o.as_ref() }.map_or(0, |o| o.bytes.len() as u64)
}
/// Copy object bytes from `offset` into `out`; returns how many were copied.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_object_read(
    o: *const Object,
    offset: u64,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    unsafe { o.as_ref() }.map_or(0, |o| copy_out(&o.bytes, offset, out, out_len))
}
/// Hand the object (consumed) to the Rust host; returns the id
/// [`take_published`] takes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_object_publish(o: *mut Object) -> u64 {
    if o.is_null() {
        return 0;
    }
    // SAFETY: the sink import consumes the object exactly once.
    let mut o = unsafe { Box::from_raw(o) };
    let id = NEXT_ID.fetch_add(1, Ordering::SeqCst);
    PUBLISHED
        .lock()
        .unwrap()
        .insert(id, std::mem::take(&mut o.bytes));
    id
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_object_free(o: *mut Object) {
    if !o.is_null() {
        // SAFETY: the sink import consumes the object exactly once.
        drop(unsafe { Box::from_raw(o) });
    }
}

// ---------------------------------------------------------------------------
// Data descriptions.

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_new() -> *mut Data {
    born(DATA);
    Box::into_raw(Box::new(Data {
        d: DataDescription::new(),
        error: None,
    }))
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_free(d: *mut Data) {
    if !d.is_null() {
        // SAFETY: the sink import consumes the description exactly once.
        drop(unsafe { Box::from_raw(d) });
    }
}
fn with_data(d: *mut Data, f: impl FnOnce(&mut Data) -> Result<(), String>) {
    // SAFETY: a live handle.
    let Some(d) = (unsafe { d.as_mut() }) else {
        return;
    };
    if d.error.is_some() {
        return;
    }
    match catch_unwind(AssertUnwindSafe(|| f(d))) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => d.error = Some(e),
        Err(p) => d.error = Some(panic_message(p)),
    }
}
/// Initialize the contents with `bytes`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_define(d: *mut Data, bytes: *const u8, len: usize) {
    with_data(d, |d| {
        // SAFETY: the `.vsys` CSlice contract.
        d.d.define(unsafe { slice(bytes, len) }.into());
        Ok(())
    })
}
/// Initialize the contents with `size` zero bytes.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_zeroinit(d: *mut Data, size: u64) {
    with_data(d, |d| {
        d.d.define_zeroinit(usize::try_from(size).map_err(|e| e.to_string())?);
        Ok(())
    })
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_align(d: *mut Data, align: u64) {
    with_data(d, |d| {
        d.d.set_align(align);
        Ok(())
    })
}
/// Write the address of function `func` at `offset`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_func_addr(
    d: *mut Data,
    m: *const Module,
    offset: u32,
    func: u32,
) {
    with_data(d, |d| {
        // SAFETY: a live handle.
        let m = unsafe { m.as_ref() }.ok_or("null module")?;
        let r = m.get().declare_func_in_data(func_id(m, func)?, &mut d.d);
        d.d.write_function_addr(offset, r);
        Ok(())
    })
}
/// Write the address of data `data` plus `addend` at `offset`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_data_data_addr(
    d: *mut Data,
    m: *const Module,
    offset: u32,
    data: u32,
    addend: i64,
) {
    with_data(d, |d| {
        // SAFETY: a live handle.
        let m = unsafe { m.as_ref() }.ok_or("null module")?;
        let gv = m.get().declare_data_in_data(data_id(m, data)?, &mut d.d);
        d.d.write_data_addr(offset, gv, addend);
        Ok(())
    })
}

// ---------------------------------------------------------------------------
// Builders.

/// A builder for a function of signature `sig`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_new(m: *const Module, sig: u32) -> *mut Builder {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return std::ptr::null_mut();
    };
    match m.sigs.get(sig as usize) {
        Some(s) => {
            let mut b = Builder::new(s.clone());
            if trace::active() {
                let mut calls = Vec::new();
                trace::push(&mut calls, trace::Call::BuilderNew, &trace::signature(s), 0);
                b.trace = Some(calls);
            }
            Box::into_raw(b)
        }
        None => std::ptr::null_mut(),
    }
}
/// The address word of a builder, which stays alive: the `.vsys` sink only
/// ends the caller's linear handle. A parallel pass passes the word to worker
/// threads (`vcl_builder_from_address` adopts it there) and adopts it back.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_into_address(b: *mut Builder) -> u64 {
    b as usize as u64
}

/// The builder at `address`, a word `vcl_builder_into_address` returned for a
/// builder no other handle holds. Null for 0.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_from_address(address: u64) -> *mut Builder {
    address as usize as *mut Builder
}

/// Abandon a builder.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_free(b: *mut Builder) {
    // A lent builder stays with its host (`vcl_call_return_builder`).
    // SAFETY: the sink import consumes the handle exactly once.
    drop(unsafe { take_builder(b) });
}
/// The builder's error, copied into `out`; returns its length (0: none).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_builder_error(b: *const Builder, out: *mut u8, out_len: usize) -> u64 {
    // SAFETY: a live handle.
    let Some(b) = (unsafe { b.as_ref() }) else {
        return 0;
    };
    let e = b.error.as_deref().unwrap_or("");
    copy_out(e.as_bytes(), 0, out, out_len);
    e.len() as u64
}

/// Import module function `func` into the function; returns a FuncRef.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_import_function(b: *mut Builder, m: *mut Module, func: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // SAFETY: a live handle.
            let m = unsafe { m.as_mut() }.ok_or("null module")?;
            let id = func_id(m, func)?;
            Ok(m.get_mut().declare_func_in_func(id, b.fb().func).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::ImportFunction,
        || import_function_words(b, func, answer),
        u64::from(answer),
    );
    answer
}
/// Import module signature `sig` (for `vcl_call_indirect`); returns a SigRef.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_import_signature(b: *mut Builder, m: *const Module, sig: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // SAFETY: a live handle.
            let m = unsafe { m.as_ref() }.ok_or("null module")?;
            let s = m
                .sigs
                .get(sig as usize)
                .ok_or_else(|| format!("unknown signature {sig}"))?;
            Ok(b.fb().import_signature(s.clone()).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::ImportSignature,
        || import_signature_words(b, answer),
        u64::from(answer),
    );
    answer
}
/// Import module data `data`; returns a GlobalValue.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_import_data(b: *mut Builder, m: *const Module, data: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // SAFETY: a live handle.
            let m = unsafe { m.as_ref() }.ok_or("null module")?;
            let id = data_id(m, data)?;
            Ok(m.get().declare_data_in_func(id, b.fb().func).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::ImportData,
        || import_data_words(b, data, answer),
        u64::from(answer),
    );
    answer
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_create_block(b: *mut Builder) -> u32 {
    let answer: u32 = with_builder(b, INVALID, |b| Ok(b.fb().create_block().as_u32()));
    crate::note(
        b,
        crate::trace::Call::CreateBlock,
        Vec::new,
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_append_block_param(b: *mut Builder, blk: u32, ty_code: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            Ok(b.fb().append_block_param(block(blk), t).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::AppendBlockParam,
        || vec![u64::from(blk), u64::from(ty_code)],
        u64::from(answer),
    );
    answer
}
/// Give `blk` the function's parameters; returns how many.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_append_block_params_for_function_params(
    b: *mut Builder,
    blk: u32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let fb = b.fb();
            fb.append_block_params_for_function_params(block(blk));
            Ok(fb.block_params(block(blk)).len() as u32)
        })
    };
    crate::note(
        b,
        crate::trace::Call::AppendBlockParamsForFunctionParams,
        || vec![u64::from(blk)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_block_param(b: *mut Builder, blk: u32, i: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let fb = b.fb();
            fb.block_params(block(blk))
                .get(i as usize)
                .map(|v| v.as_u32())
                .ok_or_else(|| format!("block{blk} has no parameter {i}"))
        })
    };
    crate::note(
        b,
        crate::trace::Call::BlockParam,
        || vec![u64::from(blk), u64::from(i)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_switch_to_block(b: *mut Builder, blk: u32) {
    with_builder(b, (), |b| {
        b.fb().switch_to_block(block(blk));
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::SwitchToBlock,
        || vec![u64::from(blk)],
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_seal_block(b: *mut Builder, blk: u32) {
    with_builder(b, (), |b| {
        b.fb().seal_block(block(blk));
        Ok(())
    });
    crate::note(b, crate::trace::Call::SealBlock, || vec![u64::from(blk)], 0);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_seal_all_blocks(b: *mut Builder) {
    with_builder(b, (), |b| {
        b.fb().seal_all_blocks();
        Ok(())
    });
    crate::note(b, crate::trace::Call::SealAllBlocks, Vec::new, 0);
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_declare_var(b: *mut Builder, ty_code: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            Ok(b.fb().declare_var(t).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::DeclareVar,
        || vec![u64::from(ty_code)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_def_var(b: *mut Builder, var: u32, v: u32) {
    with_builder(b, (), |b| {
        if var == INVALID {
            return Err("invalid variable number".to_owned());
        }
        let val = builder_value(b, v)?;
        b.fb()
            .try_def_var(Variable::from_u32(var), val)
            .map_err(|error| format!("defining variable {var}: {error:?}"))
    });
    crate::note(
        b,
        crate::trace::Call::DefVar,
        || vec![u64::from(var), u64::from(v)],
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_use_var(b: *mut Builder, var: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            Ok(b.fb().use_var(Variable::from_u32(var)).as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::UseVar,
        || vec![u64::from(var)],
        u64::from(answer),
    );
    answer
}
/// An explicit stack slot of `size` bytes aligned to `1 << align_shift`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_stack_slot(b: *mut Builder, size: u32, align_shift: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let shift = u8::try_from(align_shift).map_err(|e| e.to_string())?;
            Ok(b.fb()
                .create_sized_stack_slot(StackSlotData::new(
                    StackSlotKind::ExplicitSlot,
                    size,
                    shift,
                ))
                .as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::StackSlot,
        || vec![u64::from(size), u64::from(align_shift)],
        u64::from(answer),
    );
    answer
}
/// Result `i` of the last instruction emitted.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_inst_result(b: *mut Builder, i: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let inst = b.last.ok_or("no instruction yet")?;
            b.fb()
                .inst_results(inst)
                .get(i as usize)
                .map(|v| v.as_u32())
                .ok_or_else(|| format!("the last instruction has no result {i}"))
        })
    };
    crate::note(
        b,
        crate::trace::Call::InstResult,
        || vec![u64::from(i)],
        u64::from(answer),
    );
    answer
}
/// The type code of value `v`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_value_type(b: *mut Builder, v: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            Ok(codes::ty_code(b.fb().func.dfg.value_type(value(v))))
        })
    };
    crate::note(
        b,
        crate::trace::Call::ValueType,
        || vec![u64::from(v)],
        u64::from(answer),
    );
    answer
}

/// Record the instruction that defined `v` (for `vcl_inst_result`).
fn defined(b: &mut Builder, v: ir::Value) -> u32 {
    b.last = b.fb().func.dfg.value_def(v).inst();
    v.as_u32()
}
fn placed(b: &mut Builder, i: ir::Inst) {
    b.last = Some(i);
}

fn unknown(kind: &str, op: u32) -> String {
    format!("unknown {kind} opcode {op}")
}

fn binary(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    x: ir::Value,
    y: ir::Value,
) -> Result<ir::Value, String> {
    use codes::binary as c;
    let i = fb.ins();
    Ok(match op {
        c::IADD => i.iadd(x, y),
        c::ISUB => i.isub(x, y),
        c::IMUL => i.imul(x, y),
        c::UDIV => i.udiv(x, y),
        c::SDIV => i.sdiv(x, y),
        c::UREM => i.urem(x, y),
        c::SREM => i.srem(x, y),
        c::UMULHI => i.umulhi(x, y),
        c::SMULHI => i.smulhi(x, y),
        c::BAND => i.band(x, y),
        c::BOR => i.bor(x, y),
        c::BXOR => i.bxor(x, y),
        c::BAND_NOT => i.band_not(x, y),
        c::BOR_NOT => i.bor_not(x, y),
        c::BXOR_NOT => i.bxor_not(x, y),
        c::ISHL => i.ishl(x, y),
        c::USHR => i.ushr(x, y),
        c::SSHR => i.sshr(x, y),
        c::ROTL => i.rotl(x, y),
        c::ROTR => i.rotr(x, y),
        c::UMIN => i.umin(x, y),
        c::UMAX => i.umax(x, y),
        c::SMIN => i.smin(x, y),
        c::SMAX => i.smax(x, y),
        c::FADD => i.fadd(x, y),
        c::FSUB => i.fsub(x, y),
        c::FMUL => i.fmul(x, y),
        c::FDIV => i.fdiv(x, y),
        c::FMIN => i.fmin(x, y),
        c::FMAX => i.fmax(x, y),
        c::FCOPYSIGN => i.fcopysign(x, y),
        c::SWIZZLE => i.swizzle(x, y),
        c::IADD_PAIRWISE => i.iadd_pairwise(x, y),
        c::AVG_ROUND => i.avg_round(x, y),
        c::UADD_SAT => i.uadd_sat(x, y),
        c::SADD_SAT => i.sadd_sat(x, y),
        c::USUB_SAT => i.usub_sat(x, y),
        c::SSUB_SAT => i.ssub_sat(x, y),
        _ => return Err(unknown("binary", op)),
    })
}
fn binary_imm(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    x: ir::Value,
    imm: i64,
) -> Result<ir::Value, String> {
    use codes::binary_imm as c;
    let i = fb.ins();
    Ok(match op {
        c::IADD_IMM => i.iadd_imm(x, imm),
        c::IMUL_IMM => i.imul_imm(x, imm),
        c::UDIV_IMM => i.udiv_imm(x, imm),
        c::SDIV_IMM => i.sdiv_imm(x, imm),
        c::UREM_IMM => i.urem_imm(x, imm),
        c::SREM_IMM => i.srem_imm(x, imm),
        c::IRSUB_IMM => i.irsub_imm(x, imm),
        c::BAND_IMM => i.band_imm(x, imm),
        c::BOR_IMM => i.bor_imm(x, imm),
        c::BXOR_IMM => i.bxor_imm(x, imm),
        c::ISHL_IMM => i.ishl_imm(x, imm),
        c::USHR_IMM => i.ushr_imm(x, imm),
        c::SSHR_IMM => i.sshr_imm(x, imm),
        c::ROTL_IMM => i.rotl_imm(x, imm),
        c::ROTR_IMM => i.rotr_imm(x, imm),
        _ => return Err(unknown("binary_imm", op)),
    })
}
fn unary(fb: &mut FunctionBuilder<'static>, op: u32, x: ir::Value) -> Result<ir::Value, String> {
    use codes::unary as c;
    let i = fb.ins();
    Ok(match op {
        c::INEG => i.ineg(x),
        c::BNOT => i.bnot(x),
        c::CLZ => i.clz(x),
        c::CTZ => i.ctz(x),
        c::POPCNT => i.popcnt(x),
        c::BSWAP => i.bswap(x),
        c::BITREV => i.bitrev(x),
        c::CLS => i.cls(x),
        c::IABS => i.iabs(x),
        c::FNEG => i.fneg(x),
        c::FABS => i.fabs(x),
        c::SQRT => i.sqrt(x),
        c::CEIL => i.ceil(x),
        c::FLOOR => i.floor(x),
        c::TRUNC => i.trunc(x),
        c::NEAREST => i.nearest(x),
        c::VANY_TRUE => i.vany_true(x),
        c::VALL_TRUE => i.vall_true(x),
        // SH5 lane 2 (#1325): the vector float conversions.
        c::FVPROMOTE_LOW => i.fvpromote_low(x),
        c::FVDEMOTE => i.fvdemote(x),
        _ => return Err(unknown("unary", op)),
    })
}
fn convert(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    t: ir::Type,
    x: ir::Value,
) -> Result<ir::Value, String> {
    use codes::convert as c;
    let i = fb.ins();
    Ok(match op {
        c::UEXTEND => i.uextend(t, x),
        c::SEXTEND => i.sextend(t, x),
        c::IREDUCE => i.ireduce(t, x),
        c::BITCAST => i.bitcast(t, MemFlags::new(), x),
        c::FPROMOTE => i.fpromote(t, x),
        c::FDEMOTE => i.fdemote(t, x),
        c::FCVT_TO_UINT => i.fcvt_to_uint(t, x),
        c::FCVT_TO_SINT => i.fcvt_to_sint(t, x),
        c::FCVT_TO_UINT_SAT => i.fcvt_to_uint_sat(t, x),
        c::FCVT_TO_SINT_SAT => i.fcvt_to_sint_sat(t, x),
        c::FCVT_FROM_UINT => i.fcvt_from_uint(t, x),
        c::FCVT_FROM_SINT => i.fcvt_from_sint(t, x),
        c::SPLAT => i.splat(t, x),
        c::VHIGH_BITS => i.vhigh_bits(t, x),
        c::BITCAST_LE => {
            let mut f = MemFlags::new();
            f.set_endianness(ir::Endianness::Little);
            i.bitcast(t, f, x)
        }
        _ => return Err(unknown("convert", op)),
    })
}
fn icmp(
    fb: &mut FunctionBuilder<'static>,
    cc: u32,
    x: ir::Value,
    y: ir::Value,
) -> Result<ir::Value, String> {
    let cc = codes::intcc(cc).ok_or_else(|| format!("unknown IntCC {cc}"))?;
    Ok(fb.ins().icmp(cc, x, y))
}
fn icmp_imm(
    fb: &mut FunctionBuilder<'static>,
    cc: u32,
    x: ir::Value,
    imm: i64,
) -> Result<ir::Value, String> {
    let cc = codes::intcc(cc).ok_or_else(|| format!("unknown IntCC {cc}"))?;
    Ok(fb.ins().icmp_imm(cc, x, imm))
}
fn iconst(fb: &mut FunctionBuilder<'static>, ty_code: u32, imm: i64) -> Result<ir::Value, String> {
    let t = ty(ty_code)?;
    Ok(fb.ins().iconst(t, imm))
}
fn ternary(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    x: ir::Value,
    y: ir::Value,
    z: ir::Value,
) -> Result<ir::Value, String> {
    use codes::ternary as c;
    let i = fb.ins();
    Ok(match op {
        c::SELECT => i.select(x, y, z),
        c::BITSELECT => i.bitselect(x, y, z),
        c::FMA => i.fma(x, y, z),
        c::SELECT_SPECTRE_GUARD => i.select_spectre_guard(x, y, z),
        _ => return Err(unknown("ternary", op)),
    })
}
fn flags(bits: u32) -> Result<MemFlags, String> {
    codes::mem_flags(bits).ok_or_else(|| format!("bad memory flags {bits:#x}"))
}
fn load(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    ty_code: u32,
    fl: u32,
    addr: ir::Value,
    offset: i32,
) -> Result<ir::Value, String> {
    let t = ty(ty_code)?;
    let f = flags(fl)?;
    use codes::load as c;
    let i = fb.ins();
    Ok(match op {
        c::LOAD => i.load(t, f, addr, offset),
        c::ULOAD8 => i.uload8(t, f, addr, offset),
        c::SLOAD8 => i.sload8(t, f, addr, offset),
        c::ULOAD16 => i.uload16(t, f, addr, offset),
        c::SLOAD16 => i.sload16(t, f, addr, offset),
        c::ULOAD32 => i.uload32(f, addr, offset),
        c::SLOAD32 => i.sload32(f, addr, offset),
        _ => return Err(unknown("load", op)),
    })
}
fn store(
    fb: &mut FunctionBuilder<'static>,
    op: u32,
    fl: u32,
    x: ir::Value,
    addr: ir::Value,
    offset: i32,
) -> Result<ir::Inst, String> {
    let f = flags(fl)?;
    use codes::store as c;
    let i = fb.ins();
    Ok(match op {
        c::STORE => i.store(f, x, addr, offset),
        c::ISTORE8 => i.istore8(f, x, addr, offset),
        c::ISTORE16 => i.istore16(f, x, addr, offset),
        c::ISTORE32 => i.istore32(f, x, addr, offset),
        _ => return Err(unknown("store", op)),
    })
}

#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_iconst(b: *mut Builder, ty_code: u32, imm: i64) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = iconst(b.fb(), ty_code, imm)?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Iconst,
        || vec![u64::from(ty_code), imm as u64],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_f32const(b: *mut Builder, bits: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = b
                .fb()
                .ins()
                .f32const(ir::immediates::Ieee32::with_bits(bits));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::F32const,
        || vec![u64::from(bits)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_f64const(b: *mut Builder, bits: u64) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = b
                .fb()
                .ins()
                .f64const(ir::immediates::Ieee64::with_bits(bits));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::F64const,
        || vec![bits],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_binary(b: *mut Builder, op: u32, x: u32, y: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = binary(b.fb(), op, value(x), value(y))?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Binary,
        || vec![u64::from(op), u64::from(x), u64::from(y)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_binary_imm(b: *mut Builder, op: u32, x: u32, imm: i64) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = binary_imm(b.fb(), op, value(x), imm)?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::BinaryImm,
        || vec![u64::from(op), u64::from(x), imm as u64],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_unary(b: *mut Builder, op: u32, x: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = unary(b.fb(), op, value(x))?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Unary,
        || vec![u64::from(op), u64::from(x)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_convert(b: *mut Builder, op: u32, ty_code: u32, x: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = convert(b.fb(), op, t, value(x))?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Convert,
        || vec![u64::from(op), u64::from(ty_code), u64::from(x)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_ternary(b: *mut Builder, op: u32, x: u32, y: u32, z: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = ternary(b.fb(), op, value(x), value(y), value(z))?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Ternary,
        || vec![u64::from(op), u64::from(x), u64::from(y), u64::from(z)],
        u64::from(answer),
    );
    answer
}
/// An overflow-checked operation: returns the value; the flag is
/// `vcl_inst_result(b, 1)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_overflow(b: *mut Builder, op: u32, x: u32, y: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            use codes::overflow as c;
            let (x, y) = (value(x), value(y));
            let i = b.fb().ins();
            let (v, _) = match op {
                c::UADD_OVERFLOW => i.uadd_overflow(x, y),
                c::SADD_OVERFLOW => i.sadd_overflow(x, y),
                c::USUB_OVERFLOW => i.usub_overflow(x, y),
                c::SSUB_OVERFLOW => i.ssub_overflow(x, y),
                c::UMUL_OVERFLOW => i.umul_overflow(x, y),
                c::SMUL_OVERFLOW => i.smul_overflow(x, y),
                _ => return Err(unknown("overflow", op)),
            };
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Overflow,
        || vec![u64::from(op), u64::from(x), u64::from(y)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_icmp(b: *mut Builder, cc: u32, x: u32, y: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = icmp(b.fb(), cc, value(x), value(y))?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Icmp,
        || vec![u64::from(cc), u64::from(x), u64::from(y)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_icmp_imm(b: *mut Builder, cc: u32, x: u32, imm: i64) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = icmp_imm(b.fb(), cc, value(x), imm)?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::IcmpImm,
        || vec![u64::from(cc), u64::from(x), imm as u64],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_fcmp(b: *mut Builder, cc: u32, x: u32, y: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let c = codes::floatcc(cc).ok_or_else(|| format!("unknown FloatCC {cc}"))?;
            let v = b.fb().ins().fcmp(c, value(x), value(y));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Fcmp,
        || vec![u64::from(cc), u64::from(x), u64::from(y)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_load(
    b: *mut Builder,
    op: u32,
    ty_code: u32,
    fl: u32,
    addr: u32,
    offset: i32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = load(b.fb(), op, ty_code, fl, value(addr), offset)?;
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Load,
        || {
            vec![
                u64::from(op),
                u64::from(ty_code),
                u64::from(fl),
                u64::from(addr),
                i64::from(offset) as u64,
            ]
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_store(
    b: *mut Builder,
    op: u32,
    fl: u32,
    x: u32,
    addr: u32,
    offset: i32,
) {
    with_builder(b, (), |b| {
        let x = builder_value(b, x)?;
        let addr = builder_value(b, addr)?;
        let i = store(b.fb(), op, fl, x, addr, offset)?;
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::Store,
        || {
            vec![
                u64::from(op),
                u64::from(fl),
                u64::from(x),
                u64::from(addr),
                i64::from(offset) as u64,
            ]
        },
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_stack_addr(
    b: *mut Builder,
    ty_code: u32,
    slot: u32,
    offset: i32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b
                .fb()
                .ins()
                .stack_addr(t, ir::StackSlot::from_u32(slot), offset);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::StackAddr,
        || {
            vec![
                u64::from(ty_code),
                u64::from(slot),
                i64::from(offset) as u64,
            ]
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_stack_load(
    b: *mut Builder,
    ty_code: u32,
    slot: u32,
    offset: i32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b
                .fb()
                .ins()
                .stack_load(t, ir::StackSlot::from_u32(slot), offset);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::StackLoad,
        || {
            vec![
                u64::from(ty_code),
                u64::from(slot),
                i64::from(offset) as u64,
            ]
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_stack_store(b: *mut Builder, x: u32, slot: u32, offset: i32) {
    with_builder(b, (), |b| {
        let i = b
            .fb()
            .ins()
            .stack_store(value(x), ir::StackSlot::from_u32(slot), offset);
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::StackStore,
        || vec![u64::from(x), u64::from(slot), i64::from(offset) as u64],
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_extractlane(b: *mut Builder, x: u32, lane: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let lane = u8::try_from(lane).map_err(|e| e.to_string())?;
            let v = b.fb().ins().extractlane(value(x), lane);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Extractlane,
        || vec![u64::from(x), u64::from(lane)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_insertlane(b: *mut Builder, x: u32, y: u32, lane: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let lane = u8::try_from(lane).map_err(|e| e.to_string())?;
            let v = b.fb().ins().insertlane(value(x), value(y), lane);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Insertlane,
        || vec![u64::from(x), u64::from(y), u64::from(lane)],
        u64::from(answer),
    );
    answer
}
/// A vector constant of type `ty` from little-endian `bytes`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_vconst(
    b: *mut Builder,
    ty_code: u32,
    bytes: *const u8,
    len: usize,
) -> u32 {
    let answer: u32 = {
        // SAFETY: the `.vsys` CSlice contract.
        let data = unsafe { slice(bytes, len) }.to_vec();
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let fb = b.fb();
            let c = fb.func.dfg.constants.insert(ir::ConstantData::from(data));
            let v = fb.ins().vconst(t, c);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Vconst,
        || {
            [
                vec![u64::from(ty_code)],
                crate::trace::list(unsafe { slice(bytes, len) }),
            ]
            .concat()
        },
        u64::from(answer),
    );
    answer
}
/// The bytes of a `shuffle` lane mask.
const SHUFFLE_MASK_BYTES: usize = 16;
/// `shuffle(x, y, mask)` with a 16-byte lane mask.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_shuffle(
    b: *mut Builder,
    x: u32,
    y: u32,
    mask: *const u8,
    len: usize,
) -> u32 {
    let answer: u32 = {
        // SAFETY: the `.vsys` CSlice contract.
        let data = unsafe { slice(mask, len) }.to_vec();
        with_builder(b, INVALID, |b| {
            if data.len() != SHUFFLE_MASK_BYTES {
                return Err(format!("a shuffle mask has 16 bytes, not {}", data.len()));
            }
            let fb = b.fb();
            let imm = fb.func.dfg.immediates.push(ir::ConstantData::from(data));
            let v = fb.ins().shuffle(value(x), value(y), imm);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Shuffle,
        || {
            [
                vec![u64::from(x), u64::from(y)],
                crate::trace::list(unsafe { slice(mask, len) }),
            ]
            .concat()
        },
        u64::from(answer),
    );
    answer
}
/// `atomic_rmw` with op 1 add, 2 sub, 3 and, 4 nand, 5 or, 6 xor, 7 xchg,
/// 8 umin, 9 umax, 10 smin, 11 smax ([`codes::ATOMIC_RMW`]).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_atomic_rmw(
    b: *mut Builder,
    op: u32,
    ty_code: u32,
    fl: u32,
    addr: u32,
    x: u32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            use codes::atomic_rmw as c;
            use ir::AtomicRmwOp as A;
            let rmw = match op {
                c::ADD => A::Add,
                c::SUB => A::Sub,
                c::AND => A::And,
                c::NAND => A::Nand,
                c::OR => A::Or,
                c::XOR => A::Xor,
                c::XCHG => A::Xchg,
                c::UMIN => A::Umin,
                c::UMAX => A::Umax,
                c::SMIN => A::Smin,
                c::SMAX => A::Smax,
                _ => return Err(unknown("atomic_rmw", op)),
            };
            let (t, f) = (ty(ty_code)?, flags(fl)?);
            let v = b.fb().ins().atomic_rmw(t, f, rmw, value(addr), value(x));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::AtomicRmw,
        || {
            vec![
                u64::from(op),
                u64::from(ty_code),
                u64::from(fl),
                u64::from(addr),
                u64::from(x),
            ]
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_atomic_load(b: *mut Builder, ty_code: u32, fl: u32, addr: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let (t, f) = (ty(ty_code)?, flags(fl)?);
            let v = b.fb().ins().atomic_load(t, f, value(addr));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::AtomicLoad,
        || vec![u64::from(ty_code), u64::from(fl), u64::from(addr)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_atomic_store(b: *mut Builder, fl: u32, x: u32, addr: u32) {
    with_builder(b, (), |b| {
        let f = flags(fl)?;
        let i = b.fb().ins().atomic_store(f, value(x), value(addr));
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::AtomicStore,
        || vec![u64::from(fl), u64::from(x), u64::from(addr)],
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_atomic_cas(
    b: *mut Builder,
    fl: u32,
    addr: u32,
    expected: u32,
    replacement: u32,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let f = flags(fl)?;
            let v = b
                .fb()
                .ins()
                .atomic_cas(f, value(addr), value(expected), value(replacement));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::AtomicCas,
        || {
            vec![
                u64::from(fl),
                u64::from(addr),
                u64::from(expected),
                u64::from(replacement),
            ]
        },
        u64::from(answer),
    );
    answer
}
/// Splits a 128-bit integer into `(lo, hi)`: returns `lo`; `hi` is
/// `vcl_inst_result(b, 1)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_isplit(b: *mut Builder, x: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let (lo, _hi) = b.fb().ins().isplit(value(x));
            Ok(defined(b, lo))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Isplit,
        || vec![u64::from(x)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_iconcat(b: *mut Builder, lo: u32, hi: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let v = b.fb().ins().iconcat(value(lo), value(hi));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::Iconcat,
        || vec![u64::from(lo), u64::from(hi)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_func_addr(b: *mut Builder, ty_code: u32, fref: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b.fb().ins().func_addr(t, ir::FuncRef::from_u32(fref));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::FuncAddr,
        || vec![u64::from(ty_code), u64::from(fref)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_symbol_value(b: *mut Builder, ty_code: u32, gv: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b.fb().ins().symbol_value(t, ir::GlobalValue::from_u32(gv));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::SymbolValue,
        || vec![u64::from(ty_code), u64::from(gv)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_global_value(b: *mut Builder, ty_code: u32, gv: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b.fb().ins().global_value(t, ir::GlobalValue::from_u32(gv));
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::GlobalValue,
        || vec![u64::from(ty_code), u64::from(gv)],
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_get_stack_pointer(b: *mut Builder, ty_code: u32) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            let t = ty(ty_code)?;
            let v = b.fb().ins().get_stack_pointer(t);
            Ok(defined(b, v))
        })
    };
    crate::note(
        b,
        crate::trace::Call::GetStackPointer,
        || vec![u64::from(ty_code)],
        u64::from(answer),
    );
    answer
}

/// Call `fref` with `args`; returns how many results it has (read them with
/// `vcl_inst_result`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_call(
    b: *mut Builder,
    fref: u32,
    args: *const u32,
    args_len: usize,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // Converted inside the panic boundary: an invalid number panics.
            let args = arguments(args, args_len, std::convert::identity)?;
            let i = b
                .fb()
                .ins()
                .call(ir::FuncRef::from_u32(fref), args.as_slice());
            placed(b, i);
            Ok(b.fb().inst_results(i).len() as u32)
        })
    };
    crate::note(
        b,
        crate::trace::Call::CallDirect,
        || {
            [
                vec![u64::from(fref)],
                crate::trace::list(unsafe { slice(args, args_len) }),
            ]
            .concat()
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_call_indirect(
    b: *mut Builder,
    sigref: u32,
    callee: u32,
    args: *const u32,
    args_len: usize,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // Converted inside the panic boundary: an invalid number panics.
            let args = arguments(args, args_len, std::convert::identity)?;
            let i = b.fb().ins().call_indirect(
                ir::SigRef::from_u32(sigref),
                value(callee),
                args.as_slice(),
            );
            placed(b, i);
            Ok(b.fb().inst_results(i).len() as u32)
        })
    };
    crate::note(
        b,
        crate::trace::Call::CallIndirect,
        || {
            [
                vec![u64::from(sigref), u64::from(callee)],
                crate::trace::list(unsafe { slice(args, args_len) }),
            ]
            .concat()
        },
        u64::from(answer),
    );
    answer
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_return_call(
    b: *mut Builder,
    fref: u32,
    args: *const u32,
    args_len: usize,
) {
    with_builder(b, (), |b| {
        // Converted inside the panic boundary: an invalid number panics.
        let args = arguments(args, args_len, std::convert::identity)?;
        let i = b
            .fb()
            .ins()
            .return_call(ir::FuncRef::from_u32(fref), args.as_slice());
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::ReturnCall,
        || {
            [
                vec![u64::from(fref)],
                crate::trace::list(unsafe { slice(args, args_len) }),
            ]
            .concat()
        },
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_jump(b: *mut Builder, blk: u32, args: *const u32, args_len: usize) {
    with_builder(b, (), |b| {
        // Converted inside the panic boundary: an invalid number panics.
        let args = arguments(args, args_len, BlockArg::Value)?;
        let i = b.fb().ins().jump(block(blk), args.as_slice());
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::Jump,
        || {
            [
                vec![u64::from(blk)],
                crate::trace::list(unsafe { slice(args, args_len) }),
            ]
            .concat()
        },
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_brif(
    b: *mut Builder,
    c: u32,
    then_blk: u32,
    then_args: *const u32,
    then_len: usize,
    else_blk: u32,
    else_args: *const u32,
    else_len: usize,
) {
    with_builder(b, (), |b| {
        // Converted inside the panic boundary: an invalid number panics.
        let then_args = arguments(then_args, then_len, BlockArg::Value)?;
        let else_args = arguments(else_args, else_len, BlockArg::Value)?;
        let i = b.fb().ins().brif(
            value(c),
            block(then_blk),
            then_args.as_slice(),
            block(else_blk),
            else_args.as_slice(),
        );
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::Brif,
        || {
            [
                vec![u64::from(c), u64::from(then_blk)],
                crate::trace::list(unsafe { slice(then_args, then_len) }),
                vec![u64::from(else_blk)],
                crate::trace::list(unsafe { slice(else_args, else_len) }),
            ]
            .concat()
        },
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_return(b: *mut Builder, vals: *const u32, len: usize) {
    with_builder(b, (), |b| {
        // Converted inside the panic boundary: an invalid number panics.
        let vals = arguments(vals, len, std::convert::identity)?;
        let i = b.fb().ins().return_(vals.as_slice());
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::Return,
        || crate::trace::list(unsafe { slice(vals, len) }),
        0,
    );
}
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_trap(b: *mut Builder, code: u32) {
    with_builder(b, (), |b| {
        let t = codes::trap(code).ok_or_else(|| format!("unknown trap code {code}"))?;
        let i = b.fb().ins().trap(t);
        placed(b, i);
        Ok(())
    });
    crate::note(b, crate::trace::Call::Trap, || vec![u64::from(code)], 0);
}
/// `trapnz` (`if_nonzero`) or `trapz`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_trap_if(b: *mut Builder, c: u32, if_nonzero: bool, code: u32) {
    with_builder(b, (), |b| {
        let t = codes::trap(code).ok_or_else(|| format!("unknown trap code {code}"))?;
        let i = if if_nonzero {
            b.fb().ins().trapnz(value(c), t)
        } else {
            b.fb().ins().trapz(value(c), t)
        };
        placed(b, i);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::TrapIf,
        || vec![u64::from(c), u64::from(if_nonzero), u64::from(code)],
        0,
    );
}

// ---------------------------------------------------------------------------
// JIT modules (SH4 lane 1, #1275).

/// Create a JIT module for the host with Cranelift `flags`, binding each
/// name of `symbols` (one per line) to the address at the same index of
/// `addrs`. Returns null on error; `vcl_new_error` reads the message.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_jit_module_new(
    flags: *const u8,
    flags_len: usize,
    symbols: *const u8,
    symbols_len: usize,
    addrs: *const u64,
    addrs_len: usize,
) -> *mut Module {
    let made = catch_unwind(|| {
        // SAFETY: the `.vsys` CSlice contract.
        let (f, s, a) = unsafe {
            (
                slice(flags, flags_len),
                slice(symbols, symbols_len),
                slice(addrs, addrs_len),
            )
        };
        #[cfg(not(target_family = "wasm"))]
        return new_jit_module(text(f)?, text(s)?, a);
        #[cfg(target_family = "wasm")]
        {
            let _ = (text(f)?, text(s)?, a);
            Err::<Module, String>("no JIT under Wasm".into())
        }
    })
    .unwrap_or_else(|p| Err(panic_message(p)));
    match made {
        Ok(m) => Box::into_raw(Box::new(m)),
        Err(e) => {
            *NEW_ERROR.lock().unwrap() = e;
            std::ptr::null_mut()
        }
    }
}

/// Finalize every function a JIT module defined. Returns 0, or 1 with the
/// module's error set (also for an object or lent module).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_finalize(m: *mut Module) -> u32 {
    with_module(m, STATUS_FAILED, |m| match &mut m.m {
        #[cfg(not(target_family = "wasm"))]
        Backend::Jit(j) => {
            j.finalize()?;
            Ok(STATUS_OK)
        }
        _ => Err("only a JIT module is finalized".into()),
    })
}

/// The address of finalized JIT function `func` (0 if none).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_function_address(m: *mut Module, func: u32) -> u64 {
    with_module(m, 0, |m| {
        #[cfg_attr(target_family = "wasm", allow(unused_variables))]
        let id = func_id(m, func)?;
        match &m.m {
            #[cfg(not(target_family = "wasm"))]
            Backend::Jit(j) => j.function(id).map(|addr| addr as usize as u64),
            _ => Err("only a JIT module has function addresses".into()),
        }
    })
}

/// Call a defined, published, nullary scalar entry in the host process. The
/// expected type must match the declaration. Floating results are returned
/// as their unmodified bit patterns. On failure the output stays unchanged.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_jit_invoke_scalar(
    m: *mut Module,
    func: u32,
    ty: u32,
    out: *mut u64,
    out_len: usize,
) -> u32 {
    with_module(m, STATUS_FAILED, |m| {
        #[cfg(not(target_family = "wasm"))]
        {
            if out.is_null() || out_len == 0 {
                return Err("missing JIT result buffer".into());
            }
            let id = func_id(m, func)?;
            let Backend::Jit(jit) = &m.m else {
                return Err("only a JIT module can invoke an entry".into());
            };
            let ty = codes::ty(ty).ok_or("unknown JIT entry result type")?;
            let signature = &jit.declarations().get_function_decl(id).signature;
            if signature.call_conv != jit.isa().default_call_conv()
                || !signature.params.is_empty()
                || signature.returns.as_slice() != [AbiParam::new(ty)]
            {
                return Err("JIT entry signature differs from the requested host ABI".into());
            }
            let code = jit.function(id)?;
            // SAFETY: publication supplies the entry address and keeps the code
            // alive. We verified its exact signature and host calling convention.
            let bits = unsafe {
                match ty {
                    ir::types::I64 => {
                        std::mem::transmute::<*const u8, unsafe extern "C" fn() -> u64>(code)()
                    }
                    ir::types::F32 => u64::from(
                        std::mem::transmute::<*const u8, unsafe extern "C" fn() -> f32>(code)()
                            .to_bits(),
                    ),
                    ir::types::F64 => {
                        std::mem::transmute::<*const u8, unsafe extern "C" fn() -> f64>(code)()
                            .to_bits()
                    }
                    _ => return Err("unsupported scalar JIT result type".into()),
                }
            };
            // SAFETY: the caller supplied a writable nonempty u64 CSlice.
            unsafe { out.write(bits) };
            Ok(STATUS_OK)
        }
        #[cfg(target_family = "wasm")]
        {
            let _ = (m, func, ty, out, out_len);
            Err("no JIT under Wasm".into())
        }
    })
}

/// How many functions the module has declared (its `declarations()`).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_function_count(m: *const Module) -> u32 {
    // SAFETY: a live handle.
    unsafe { m.as_ref() }.map_or(0, |m| m.get().declarations().get_functions().count() as u32)
}

/// The symbol name of declared function `func` (Cranelift's id), copied
/// into `out`; returns its full length (0 for an anonymous function).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_function_name(
    m: *const Module,
    func: u32,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    let Ok(id) = func_id(m, func) else {
        return 0;
    };
    let decls = m.get().declarations();
    if !decls.get_functions().any(|(f, _)| f == id) {
        return 0;
    }
    let name = decls.get_function_decl(id).linkage_name(id);
    copy_out(name.as_bytes(), 0, out, out_len);
    name.len() as u64
}

/// The function declared as `name` (`Module::get_name`), or [`INVALID`]
/// when no function has that name. A miss is not an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_get_function(
    m: *mut Module,
    name: *const u8,
    name_len: usize,
) -> u32 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_mut() }) else {
        return INVALID;
    };
    // SAFETY: the `.vsys` CSlice contract.
    let Ok(name) = text(unsafe { slice(name, name_len) }) else {
        return INVALID;
    };
    match m.get().get_name(name) {
        Some(cranelift_module::FuncOrDataId::Func(id)) => func_index(m, id),
        _ => INVALID,
    }
}

/// The data object declared as `name` (`Module::get_name`), or
/// [`INVALID`] when no data object has that name. A miss is not an error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_get_data(
    m: *mut Module,
    name: *const u8,
    name_len: usize,
) -> u32 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_mut() }) else {
        return INVALID;
    };
    // SAFETY: the `.vsys` CSlice contract.
    let Ok(name) = text(unsafe { slice(name, name_len) }) else {
        return INVALID;
    };
    match m.get().get_name(name) {
        Some(cranelift_module::FuncOrDataId::Data(id)) => data_index(m, id),
        _ => INVALID,
    }
}

/// The module's [`ModuleKind`]: JIT, object, or object for a target with
/// no operating system.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_kind(m: *const Module) -> u32 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return INVALID;
    };
    let kind = if m.jit {
        ModuleKind::Jit
    } else if m.get().isa().triple().operating_system == target_lexicon::OperatingSystem::None_ {
        ModuleKind::Freestanding
    } else {
        ModuleKind::Object
    };
    kind as u32
}

/// Compile the finished builder `b` (consumed) for the module's ISA without
/// defining it (`Context::compile` with a default `ControlPlane`), as the
/// verifiers and freestanding images do. Returns the code size, or
/// `u64::MAX` with the module's error set; `vcl_module_last_code` reads it.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_compile(m: *mut Module, b: *mut Builder) -> u64 {
    let Some(b) = (unsafe { take_builder(b) }) else {
        return with_module(m, COMPILE_FAILED, |_| {
            Err("a lent or null builder cannot be compiled".into())
        });
    };
    with_module(m, COMPILE_FAILED, |m| {
        let f = b.finish()?;
        let clif = m.keep_clif.then(|| f.display().to_string());
        let (module, ctx) = m.parts();
        ctx.func = f;
        let isa = module.isa();
        let r = ctx
            .compile(
                isa,
                &mut cranelift_codegen::control::ControlPlane::default(),
            )
            .map(|_| ())
            .map_err(|e| cranelift_module::ModuleError::Compilation(e.inner));
        let r = finished(isa, ctx, r, DefinitionReadback::Full, None);
        module.clear_context(ctx);
        let done = r?;
        m.keep_last(done, clif);
        Ok(m.last_code.len() as u64)
    })
}

/// Copy the last `vcl_compile`'s code from `offset` into `out`; returns its
/// full length.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_last_code(
    m: *const Module,
    offset: u64,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    copy_out(&m.last_code, offset, out, out_len);
    m.last_code.len() as u64
}

/// Copy the Windows x64 unwind information (`UNWIND_INFO` bytes) of the
/// last function compiled or defined into `out`; returns its full length,
/// 0 on other targets.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_last_unwind(
    m: *const Module,
    out: *mut u8,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    copy_out(&m.last_unwind, 0, out, out_len);
    m.last_unwind.len() as u64
}

/// Copy the trap records of the last compiled or defined function into
/// `out`, two words per trap: the code offset and the trap code
/// (`TrapCode::as_raw`), as `MachBufferFinalized::traps` lists them.
/// Returns how many words there are.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_module_last_traps(
    m: *const Module,
    out: *mut u64,
    out_len: usize,
) -> u64 {
    // SAFETY: a live handle.
    let Some(m) = (unsafe { m.as_ref() }) else {
        return 0;
    };
    // SAFETY: the `.vsys` CSlice contract.
    let out = unsafe { slice_mut(out, out_len) };
    let n = out.len().min(m.last_traps.len());
    out[..n].copy_from_slice(&m.last_traps[..n]);
    m.last_traps.len() as u64
}

/// Import data `data` into the function, with `colocated` set as the
/// caller says (`vcl_import_data` keeps the module's choice). RISC-V
/// objects need non-colocated data references: cranelift-object cannot
/// emit `R_RISCV_PCREL_HI20`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_import_data_colocated(
    b: *mut Builder,
    m: *const Module,
    data: u32,
    colocated: bool,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // SAFETY: a live handle.
            let m = unsafe { m.as_ref() }.ok_or("null module")?;
            let id = data_id(m, data)?;
            let fb = b.fb();
            let gv = m.get().declare_data_in_func(id, fb.func);
            if let ir::GlobalValueData::Symbol { colocated: c, .. } = &mut fb.func.global_values[gv]
            {
                *c = colocated;
            }
            Ok(gv.as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::ImportDataColocated,
        || import_data_words(b, data, answer),
        u64::from(answer),
    );
    answer
}

// ---------------------------------------------------------------------------
// Builder extras the compiler uses (SH4 lane 1, #1275).

/// Attach source location `loc` to the instructions emitted from now on.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_set_srcloc(b: *mut Builder, loc: u32) {
    with_builder(b, (), |b| {
        b.fb().set_srcloc(ir::SourceLoc::new(loc));
        Ok(())
    });
    crate::note(b, crate::trace::Call::SetSrcloc, || vec![u64::from(loc)], 0);
}
/// Mark `blk` cold (laid out last).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_set_cold_block(b: *mut Builder, blk: u32) {
    with_builder(b, (), |b| {
        b.fb().set_cold_block(block(blk));
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::SetColdBlock,
        || vec![u64::from(blk)],
        0,
    );
}
/// The block being emitted into (`INVALID` if none).
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_current_block(b: *mut Builder) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            Ok(b.fb().current_block().map_or(INVALID, |blk| blk.as_u32()))
        })
    };
    crate::note(
        b,
        crate::trace::Call::CurrentBlock,
        Vec::new,
        u64::from(answer),
    );
    answer
}
/// Name the function `UserFuncName::user(namespace, index)`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_set_func_name(b: *mut Builder, namespace: u32, index: u32) {
    with_builder(b, (), |b| {
        b.fb().func.name = UserFuncName::user(namespace, index);
        Ok(())
    });
    crate::note(
        b,
        crate::trace::Call::SetFuncName,
        || vec![u64::from(namespace), u64::from(index)],
        0,
    );
}
/// `vcl_import_function`, then set the import's `colocated` flag (its
/// `ExtFuncData`); returns the FuncRef.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_import_function_colocated(
    b: *mut Builder,
    m: *mut Module,
    func: u32,
    colocated: bool,
) -> u32 {
    let answer: u32 = {
        with_builder(b, INVALID, |b| {
            // SAFETY: a live handle.
            let m = unsafe { m.as_mut() }.ok_or("null module")?;
            let id = func_id(m, func)?;
            let fb = b.fb();
            let r = m.get_mut().declare_func_in_func(id, fb.func);
            fb.func.dfg.ext_funcs[r].colocated = colocated;
            Ok(r.as_u32())
        })
    };
    crate::note(
        b,
        crate::trace::Call::ImportFunctionColocated,
        || import_function_words(b, func, answer),
        u64::from(answer),
    );
    answer
}
/// A `cranelift_frontend::Switch` on `x`: jump to `blocks[i]` when `x`
/// equals `indices[i]`, else to `otherwise`.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_switch(
    b: *mut Builder,
    x: u32,
    otherwise: u32,
    indices: *const u64,
    indices_len: usize,
    blocks: *const u32,
    blocks_len: usize,
) {
    {
        // SAFETY: the `.vsys` CSlice contract.
        let (indices, blocks) = unsafe { (slice(indices, indices_len), slice(blocks, blocks_len)) };
        with_builder(b, (), |b| {
            if indices.len() != blocks.len() {
                return Err("switch indices and blocks differ in length".into());
            }
            let mut s = Switch::new();
            for (&i, &blk) in indices.iter().zip(blocks) {
                s.set_entry(u128::from(i), block(blk));
            }
            s.emit(b.fb(), value(x), block(otherwise));
            Ok(())
        })
    }
    crate::note(
        b,
        crate::trace::Call::Switch,
        || {
            [
                vec![u64::from(x), u64::from(otherwise)],
                crate::trace::list(unsafe { slice(indices, indices_len) }),
                crate::trace::list(unsafe { slice(blocks, blocks_len) }),
            ]
            .concat()
        },
        0,
    );
}

// ---------------------------------------------------------------------------
// Batches.

/// The `vcl_emit` instruction kinds (the low byte of an instruction's first
/// word; the opcode or condition code is bits 8-23 and the type code bits
/// 32-63).
pub mod batch {
    pub const ICONST: u64 = 1; // [head, imm]
    pub const BINARY: u64 = 2; // [head, x, y]
    pub const BINARY_IMM: u64 = 3; // [head, x, imm]
    pub const UNARY: u64 = 4; // [head, x]
    pub const ICMP: u64 = 5; // [head, x, y]
    pub const ICMP_IMM: u64 = 6; // [head, x, imm]
    pub const CONVERT: u64 = 7; // [head, x]
    pub const TERNARY: u64 = 8; // [head, x, y, z]
    pub const LOAD: u64 = 9; // [head, flags, addr, offset]
    pub const STORE: u64 = 10; // [head, flags, x, addr, offset] (no result)
    /// Query the original word of a zero-extended I128, or INVALID. This
    /// record emits no instruction and leaves the last instruction alone.
    pub const UNSIGNED_LOW_WORD: u64 = 11; // [head, x]

    /// The words of each kind's instruction, its head included.
    pub const ICONST_WORDS: usize = 2;
    pub const BINARY_WORDS: usize = 3;
    pub const BINARY_IMM_WORDS: usize = 3;
    pub const UNARY_WORDS: usize = 2;
    pub const ICMP_WORDS: usize = 3;
    pub const ICMP_IMM_WORDS: usize = 3;
    pub const CONVERT_WORDS: usize = 2;
    pub const TERNARY_WORDS: usize = 4;
    pub const LOAD_WORDS: usize = 4;
    pub const STORE_WORDS: usize = 5;
    pub const UNSIGNED_LOW_WORD_WORDS: usize = 2;

    /// The kind's bits of an instruction's first word.
    pub const KIND_MASK: u64 = 0xff;
    /// Where the first word keeps the opcode or condition code.
    pub const OP_SHIFT: u32 = 8;
    /// The opcode's bits, after [`OP_SHIFT`].
    pub const OP_MASK: u64 = 0xffff;
    /// Where the first word keeps the type code.
    pub const TYPE_SHIFT: u32 = 32;

    /// The first word of an instruction.
    pub const fn head(kind: u64, op: u32, ty: u32) -> u64 {
        kind | ((op as u64) << OP_SHIFT) | ((ty as u64) << TYPE_SHIFT)
    }
}

/// Process a batch of word-encoded operations (see [`batch`]); writes one
/// entry of `out` per record. Stores and unanswered low-word queries write
/// `INVALID`. Returns the number processed, or `INVALID` on error.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn vcl_emit(
    b: *mut Builder,
    code: *const u64,
    code_len: usize,
    out: *mut u32,
    out_len: usize,
) -> u32 {
    let answer: u32 = {
        // SAFETY: the `.vsys` CSlice contract.
        let (code, out) = unsafe { (slice(code, code_len), slice_mut(out, out_len)) };
        with_builder(b, INVALID, |b| emit(b, code, out))
    };
    crate::note(
        b,
        crate::trace::Call::Emit,
        || {
            [
                crate::trace::list(unsafe { slice(code, code_len) }),
                crate::trace::list(unsafe {
                    slice(out as *const u32, (answer as usize).min(out_len))
                }),
            ]
            .concat()
        },
        u64::from(answer),
    );
    answer
}
fn emit(b: &mut Builder, code: &[u64], out: &mut [u32]) -> Result<u32, String> {
    let mut pc = 0;
    let mut n = 0usize;
    let short = || "truncated batch".to_string();
    while pc < code.len() {
        if n >= out.len() {
            return Err("batch output is full".into());
        }
        let head = code[pc];
        let (kind, op, t) = (
            head & batch::KIND_MASK,
            ((head >> batch::OP_SHIFT) & batch::OP_MASK) as u32,
            (head >> batch::TYPE_SHIFT) as u32,
        );
        let arg = |k: usize| code.get(pc + k).copied().ok_or_else(short);
        let operand = |k: usize, out: &[u32]| -> Result<u32, String> {
            let w = arg(k)?;
            if w & BATCH_RESULT != 0 {
                let i = (w & BATCH_RESULT_INDEX_MASK) as usize;
                out.get(..n)
                    .and_then(|done| done.get(i))
                    .copied()
                    .ok_or_else(|| format!("batch result {i} is not defined yet"))
            } else {
                Ok(w as u32)
            }
        };
        if kind == batch::UNSIGNED_LOW_WORD {
            let v = builder_value(b, operand(1, out)?)?;
            out[n] = value_facts::unsigned_low_word(&b.fb().func.dfg, v)
                .map_or(INVALID, |word| word.as_u32());
            n += 1;
            pc += batch::UNSIGNED_LOW_WORD_WORDS;
            continue;
        }
        let fb = b.fb();
        let val = |k, out: &[u32]| operand(k, out).map(value);
        let (v, width) = match kind {
            batch::ICONST => (Some(iconst(fb, t, arg(1)? as i64)?), batch::ICONST_WORDS),
            batch::BINARY => (
                Some(binary(fb, op, val(1, out)?, val(2, out)?)?),
                batch::BINARY_WORDS,
            ),
            batch::BINARY_IMM => (
                Some(binary_imm(fb, op, val(1, out)?, arg(2)? as i64)?),
                batch::BINARY_IMM_WORDS,
            ),
            batch::UNARY => (Some(unary(fb, op, val(1, out)?)?), batch::UNARY_WORDS),
            batch::ICMP => (
                Some(icmp(fb, op, val(1, out)?, val(2, out)?)?),
                batch::ICMP_WORDS,
            ),
            batch::ICMP_IMM => (
                Some(icmp_imm(fb, op, val(1, out)?, arg(2)? as i64)?),
                batch::ICMP_IMM_WORDS,
            ),
            batch::CONVERT => (
                Some(convert(fb, op, ty(t)?, val(1, out)?)?),
                batch::CONVERT_WORDS,
            ),
            batch::TERNARY => (
                Some(ternary(fb, op, val(1, out)?, val(2, out)?, val(3, out)?)?),
                batch::TERNARY_WORDS,
            ),
            batch::LOAD => (
                Some(load(
                    fb,
                    op,
                    t,
                    arg(1)? as u32,
                    val(2, out)?,
                    arg(3)? as i32,
                )?),
                batch::LOAD_WORDS,
            ),
            batch::STORE => {
                let i = store(
                    fb,
                    op,
                    arg(1)? as u32,
                    val(2, out)?,
                    val(3, out)?,
                    arg(4)? as i32,
                )?;
                b.last = Some(i);
                (None, batch::STORE_WORDS)
            }
            _ => return Err(format!("unknown batch kind {kind} at word {pc}")),
        };
        out[n] = match v {
            Some(v) => defined(b, v),
            None => INVALID,
        };
        n += 1;
        pc += width;
    }
    Ok(n as u32)
}

/// Every exported symbol, for hosts that bind them by name (the JIT).
pub fn symbols() -> Vec<(&'static str, *const u8)> {
    macro_rules! syms {
        ($($f:ident),* $(,)?) => { vec![$((stringify!($f), $f as *const u8)),*] };
    }
    syms![
        vcl_module_new,
        vcl_new_error,
        vcl_module_free,
        vcl_module_error,
        vcl_module_pointer_type,
        vcl_module_keep_clif,
        vcl_module_code_bytes,
        vcl_module_clif,
        vcl_sig_new,
        vcl_sig_param,
        vcl_sig_return,
        vcl_declare_function,
        vcl_declare_data,
        vcl_define_function,
        vcl_define_data,
        vcl_module_finish,
        vcl_object_len,
        vcl_object_read,
        vcl_object_publish,
        vcl_object_free,
        vcl_data_new,
        vcl_data_free,
        vcl_data_define,
        vcl_data_zeroinit,
        vcl_data_align,
        vcl_data_func_addr,
        vcl_data_data_addr,
        vcl_builder_new,
        vcl_builder_free,
        vcl_builder_into_address,
        vcl_builder_from_address,
        vcl_builder_error,
        vcl_import_function,
        vcl_import_signature,
        vcl_import_data,
        vcl_create_block,
        vcl_append_block_param,
        vcl_append_block_params_for_function_params,
        vcl_block_param,
        vcl_switch_to_block,
        vcl_seal_block,
        vcl_seal_all_blocks,
        vcl_declare_var,
        vcl_def_var,
        vcl_use_var,
        vcl_stack_slot,
        vcl_inst_result,
        vcl_value_type,
        vcl_iconst,
        vcl_f32const,
        vcl_f64const,
        vcl_binary,
        vcl_binary_imm,
        vcl_unary,
        vcl_convert,
        vcl_ternary,
        vcl_overflow,
        vcl_icmp,
        vcl_icmp_imm,
        vcl_fcmp,
        vcl_load,
        vcl_store,
        vcl_stack_addr,
        vcl_stack_load,
        vcl_stack_store,
        vcl_extractlane,
        vcl_insertlane,
        vcl_vconst,
        vcl_shuffle,
        vcl_atomic_rmw,
        vcl_atomic_load,
        vcl_atomic_store,
        vcl_atomic_cas,
        vcl_isplit,
        vcl_iconcat,
        vcl_func_addr,
        vcl_symbol_value,
        vcl_global_value,
        vcl_get_stack_pointer,
        vcl_call,
        vcl_call_indirect,
        vcl_return_call,
        vcl_jump,
        vcl_brif,
        vcl_return,
        vcl_trap,
        vcl_trap_if,
        vcl_emit,
        vcl_jit_module_new,
        vcl_module_finalize,
        vcl_function_address,
        vcl_jit_invoke_scalar,
        vcl_module_function_count,
        vcl_module_function_name,
        vcl_module_get_function,
        vcl_module_get_data,
        vcl_module_kind,
        vcl_compile,
        vcl_module_last_code,
        vcl_module_last_unwind,
        vcl_module_last_traps,
        vcl_import_data_colocated,
        vcl_set_srcloc,
        vcl_set_cold_block,
        vcl_current_block,
        vcl_set_func_name,
        vcl_import_function_colocated,
        vcl_switch,
        vcl_call_op,
        vcl_call_arg_count,
        vcl_call_arg,
        vcl_call_args,
        vcl_call_result,
        vcl_call_builder,
        vcl_call_module,
        vcl_call_return_builder,
        vcl_call_return_module,
        vcl_sig_param_ext,
        vcl_sig_return_ext,
        vcl_define_function_bytes,
        vcl_module_function_at,
        vcl_module_function_linkage,
        vcl_module_function_signature,
        vcl_define_trampoline,
        vcl_module_data_count,
        vcl_module_data_at,
        vcl_module_data_name,
        vcl_module_data_linkage,
        vcl_module_last_clif,
        vcl_module_last_relocs,
        vcl_module_last_call_sites,
        vcl_module_last_frame_size,
        vcl_declare_anonymous_data,
        vcl_intern_readonly_data,
        vcl_call_memset,
        vcl_call_memmove,
        vcl_isa_triple_arch,
        vcl_has_x86_pshufb_lowering,
        vcl_builder_finalize,
        vcl_function_words,
        vcl_builder_freshness_words,
        vcl_apply_edits,
        vcl_outline_cold,
        vcl_take_cold_helper,
        vcl_cold_helper_func,
        vcl_define_with_cold_helpers,
        vcl_isa_profile_enabled,
    ]
}
