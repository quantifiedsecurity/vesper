//! The native handler ABI (`vesper.native.handler-abi/2`, wave nine lane 9,
//! #586): user effects with resuming handlers, and function values, compiled
//! once and passed at run time instead of being specialized into callers.
//!
//! The specializing native backend (`crate::native`) inlines every function
//! with a user effect into each handler that reaches it, and resolves every
//! closure statically. This backend compiles each source function, closure
//! body, handled body and handler clause exactly once:
//!
//! * **Capabilities.** A function receives one capability word per
//!   operation-carrying effect in its row, after the run-time context, in a
//!   canonical order (by effect name and arguments, so that a closure built
//!   with an inferred row and called through a written type agree). A capability is a pointer to the run-time handler record the
//!   enclosing `handle` installed. Capability-only effects (`Realtime`,
//!   `ConstTime`, ...) have no operations and pass nothing, as in the
//!   wave-seven capability ABI.
//! * **Function values.** A function value is a pointer to a closure record
//!   `[code, captured words..]`; calling it passes the record, then the
//!   capabilities of the function type's row, then the arguments. A source
//!   function used as a value gets a record whose code forwards to it.
//! * **Handlers.** `handle` runs its body on a fresh fiber
//!   (`vesper-fiber-abi`); operations park that fiber; clauses run on the
//!   handler's stack and receive the one-shot continuation; `resume` returns
//!   the value of the rest of the `handle` (deep handlers). See
//!   [`runtime`] for the protocol.
//!
//! Supports tuples, records, enums, generic functions, `i64`, `u64`, `u32`, `u8`,
//! `bool`, unit, functions, checked arithmetic raising `Fail[ArithOverflow]`, `let`,
//! `if`, literal `match`, assignment to locals, closures, calls, effect
//! operations with argument vectors, stateful and stateless handlers.
//! Everything else is rejected with [`HandlerAbiError::Unsupported`]; there is
//! no fallback to the specializing backend inside this one.
mod lower;
pub use vesper_fiber_abi::handlers as runtime;

use crate::ast::Type;
use crate::check::World;
use crate::runtime::Value;
use cranelift_codegen::settings::{self, Configurable};
use std::fmt;
use std::rc::Rc;
use vesper_cranelift_sys::host_jit::HostModule;

pub use lower::{Kind, effect_key};

/// Version of this ABI. Additive to native/fiber ABI v2: it reuses fiber ABI
/// v2 contexts and parks, and changes nothing the specializing backend emits.
pub const ABI: &str = "vesper.native.handler-abi/2";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HandlerAbiError {
    /// The program uses something outside the supported slice.
    Unsupported(String),
    /// The checked program or the code generator is inconsistent.
    Invalid(String),
    /// A run-time check failed (for example a continuation resumed twice).
    Runtime(String),
}
impl fmt::Display for HandlerAbiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported(s) => write!(f, "handler ABI: unsupported: {s}"),
            Self::Invalid(s) => write!(f, "handler ABI: invalid: {s}"),
            Self::Runtime(s) => write!(f, "handler ABI: run-time fault: {s}"),
        }
    }
}
impl std::error::Error for HandlerAbiError {}

/// The outcome of a run.
#[derive(Debug, Clone)]
pub struct Run {
    pub value: crate::runtime::Value,
    /// Fibers started (one per `handle` evaluated).
    pub fibers: u64,
}

/// Machine code per compiled function, in bytes.
#[derive(Debug, Clone, Default)]
pub struct CodeSize {
    pub functions: std::collections::BTreeMap<String, usize>,
}
impl CodeSize {
    pub fn total(&self) -> usize {
        self.functions.values().sum()
    }
}

fn jit_module(optimize: bool) -> Result<HostModule, HandlerAbiError> {
    let mut flags = settings::builder();
    for (k, v) in [("use_colocated_libcalls", "false"), ("is_pic", "false")] {
        flags
            .set(k, v)
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
    }
    if optimize {
        flags
            .set("opt_level", "speed")
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
    }
    let isa = cranelift_native::builder()
        .map_err(|e| HandlerAbiError::Unsupported(e.to_string()))?
        .finish(settings::Flags::new(flags))
        .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
    Ok(HostModule::new(isa))
}

/// Compile `entry` (no parameters, no operation-carrying effects, first-order
/// result) and everything it reaches; report the code size.
pub fn code_size(world: &World, entry: &str) -> Result<CodeSize, HandlerAbiError> {
    let mut l = lower::Lowering::new(world, jit_module(true)?)?;
    l.compile(entry)?;
    Ok(CodeSize { functions: l.sizes })
}

// Layout checks recursive inline types and unresolved arguments before we
// descend into fields. Only aggregates with the ordinary field representation
// can be copied to native output storage or decoded by the JIT.
fn validate_result(world: &World, ty: &Type) -> Result<crate::layout::Layout, HandlerAbiError> {
    use crate::layout::{Layout, LayoutKind};
    let layout = Layout::of(world, ty).map_err(HandlerAbiError::Unsupported)?;
    let mut work = vec![&layout];
    while let Some(field) = work.pop() {
        match (Kind::of(&field.ty), &field.kind) {
            (Kind::Opaque(_), LayoutKind::Product(fields)) => {
                let expected = lower::aggregate_fields(world, &field.ty)?;
                if expected
                    .iter()
                    .map(|(n, t)| (n, t))
                    .eq(fields.iter().map(|f| (&f.name, &f.ty)))
                {
                    work.extend(fields.iter().map(|f| &*f.layout));
                    continue;
                }
            }
            (Kind::Opaque(_), LayoutKind::Enum(variants)) => {
                work.extend(variants.iter().flat_map(|v| &v.fields).map(|f| &*f.layout));
                continue;
            }
            (Kind::Function(_) | Kind::Never | Kind::Opaque(_), _) => {}
            (_, LayoutKind::Scalar) => continue,
            _ => {}
        }
        return Err(HandlerAbiError::Unsupported(format!(
            "an entry returning {}",
            field.ty
        )));
    }
    Ok(layout)
}

fn decode(
    world: &World,
    rt: &runtime::Rt,
    kind: Kind,
    word: u64,
) -> Result<Value, HandlerAbiError> {
    Ok(match kind {
        Kind::I64 => Value::Int(word as i64),
        Kind::U64 => Value::UInt(word, u64::BITS),
        Kind::U32 => Value::UInt(word, u32::BITS),
        Kind::U8 => Value::UInt(word, u8::BITS),
        Kind::Bool => Value::Bool(word != 0),
        Kind::Unit => Value::Tuple(vec![]),
        Kind::Opaque(ty) => {
            let (constructor, fields, record) = if let Type::Named(name, args) = &ty
                && let Some(adt) = world.adts.get(name).filter(|a| a.is_enum)
            {
                let header = rt
                    .record(word, lower::ENUM_WORDS)
                    .map_err(HandlerAbiError::Invalid)?;
                let variant = adt
                    .variants
                    .get(header[0] as usize)
                    .ok_or_else(|| HandlerAbiError::Invalid("invalid variant tag".into()))?;
                (
                    variant.name.clone(),
                    lower::variant_fields(adt, variant, args),
                    header[1],
                )
            } else {
                (
                    ty.name().to_owned(),
                    lower::aggregate_fields(world, &ty)?,
                    word,
                )
            };
            let words = rt
                .record(record, fields.len())
                .map_err(HandlerAbiError::Invalid)?;
            let mut decoded = fields.into_iter().zip(words).map(|((name, ty), v)| {
                decode(world, rt, Kind::of(&ty), v).map(|value| (name, value))
            });
            if let Type::Named(name, _) = ty {
                Value::Data {
                    ty: name,
                    constructor,
                    fields: decoded.collect::<Result<_, _>>()?,
                    resource_identity: None,
                }
            } else {
                Value::Tuple(
                    decoded
                        .by_ref()
                        .map(|item| item.map(|(_, v)| v))
                        .collect::<Result<_, _>>()?,
                )
            }
        }
        _ => return Err(HandlerAbiError::Invalid("unexpected host result".into())),
    })
}

/// A packaged compiler keeps the matching archive beside the executable.
/// Cross builds can point at an archive for the selected target.
pub const RUNTIME_ARCHIVE: &str = "libvesper_fiber_abi.a";

pub fn runtime_archive() -> Option<std::path::PathBuf> {
    const OVERRIDE: &str = "VESPER_HANDLER_RUNTIME";
    if let Some(path) = std::env::var_os(OVERRIDE) {
        return Some(path.into());
    }
    let path = std::env::current_exe()
        .ok()?
        .with_file_name(RUNTIME_ARCHIVE);
    path.is_file().then_some(path)
}

/// Emit a relocatable object with a closed native entry. Link it
/// against the target's `vesper-fiber-abi` static library.
pub fn object(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    options: crate::native::CodegenOptions,
) -> Result<(Vec<u8>, String), HandlerAbiError> {
    let isa = crate::native::object_isa_optimized(world, target, optimize)
        .map_err(HandlerAbiError::Unsupported)?;
    if !matches!(
        isa.triple().operating_system,
        target_lexicon::OperatingSystem::Linux
    ) || !matches!(
        isa.triple().architecture,
        target_lexicon::Architecture::X86_64 | target_lexicon::Architecture::Aarch64(_)
    ) {
        return Err(HandlerAbiError::Unsupported("handler object target".into()));
    }
    let mut builder =
        cranelift_object::ObjectBuilder::new(isa, ABI, cranelift_module::default_libcall_names())
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
    builder.per_function_section(options.function_sections);
    let mut lower = lower::Lowering::new(world, cranelift_object::ObjectModule::new(builder))?;
    lower.compile_object(entry, options.emit_clif_text)?;
    let bytes = lower
        .module
        .finish()
        .emit()
        .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
    Ok((bytes, lower.clif.unwrap_or_default()))
}

/// Compile and run `entry` under the handler ABI.
pub fn jit(world: &World, entry: &str) -> Result<Run, HandlerAbiError> {
    jit_with_options(world, entry, true)
}

pub(crate) fn jit_with_options(
    world: &World,
    entry: &str,
    optimize: bool,
) -> Result<Run, HandlerAbiError> {
    compile(world, entry, optimize)?.run()
}

/// Linked code can be run repeatedly. Each invocation gets a fresh set of
/// capabilities, fibers, and arena storage, even after a previous fault.
pub struct Program<'w> {
    world: &'w World,
    kind: Kind,
    module: Rc<dyn std::any::Any>,
    entry: unsafe extern "C" fn(*const runtime::Rt) -> u64,
}

pub fn compile<'w>(
    world: &'w World,
    entry: &str,
    optimize: bool,
) -> Result<Program<'w>, HandlerAbiError> {
    let f = world
        .functions
        .get(entry)
        .ok_or_else(|| HandlerAbiError::Invalid(format!("unknown entry {entry}")))?;
    let kind = Kind::of(&f.result);
    let mut l = lower::Lowering::new(world, jit_module(optimize)?)?;
    let (id, _) = l.compile(entry)?;
    let imports = [
        (
            runtime::HANDLE.to_owned(),
            runtime::vesper_handlers_handle as *const u8,
        ),
        (
            runtime::PERFORM.to_owned(),
            runtime::vesper_handlers_perform as *const u8,
        ),
        (
            runtime::RESUME.to_owned(),
            runtime::vesper_handlers_resume as *const u8,
        ),
        (
            runtime::TAIL_RESUME.to_owned(),
            runtime::vesper_handlers_tail_resume as *const u8,
        ),
        (
            runtime::ALLOC.to_owned(),
            runtime::vesper_handlers_alloc as *const u8,
        ),
        (
            runtime::FAULT.to_owned(),
            runtime::vesper_handlers_fault as *const u8,
        ),
    ];
    let module = l
        .module
        .link(&imports.into())
        .map_err(HandlerAbiError::Invalid)?;
    let code = module
        .function(id.as_u32() as usize)
        .map_err(HandlerAbiError::Invalid)?;
    // SAFETY: the compiler validated this closed entry's (rt) -> word
    // signature. Program holds its linked module for the pointer's lifetime.
    let entry = unsafe {
        std::mem::transmute::<*const u8, unsafe extern "C" fn(*const runtime::Rt) -> u64>(code)
    };
    Ok(Program {
        world,
        kind,
        module: Rc::new(module),
        entry,
    })
}

impl Program<'_> {
    pub fn run(&self) -> Result<Run, HandlerAbiError> {
        let rt = runtime::Rt::new(self.module.clone()).map_err(HandlerAbiError::Runtime)?;
        // SAFETY: compile bound the entry to this module. The runtime also
        // keeps the code alive until the last parked fiber has finished.
        let word = unsafe { (self.entry)(&*rt) };
        let fibers = rt.fibers();
        if let Some(e) = rt.error() {
            return Err(HandlerAbiError::Runtime(e));
        }
        let value = decode(self.world, &rt, self.kind.clone(), word)?;
        Ok(Run { value, fibers })
    }
}
