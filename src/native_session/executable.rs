//! Main and link step for native session objects. Keep the embedding object
//! free of main and of dependencies on a particular scheduler.
use super::*;
use crate::layout::{LayoutField, LayoutKind};
use std::{
    fmt, fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Command,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper_fiber_abi::abi::{
    OutputShape, OutputSlot, SESSION_RUN_SYMBOL, SessionOutputs, TYPED_RUN_SYMBOL, WORD_BYTES,
};

const SOURCE: &str = "Source";

const PULSE: &str = "Pulse";
const PAUSE: &str = "pause";
const READ: &str = "read";
const RUNTIME_ENV: &str = "VESPER_PULSE_RT";
const RUNTIME_NAME: &str = if cfg!(windows) {
    "vesper_pulse_rt.lib"
} else {
    "libvesper_pulse_rt.a"
};

/// The CLI binds the operations from examples/native-pulse. Embedders can
/// supply any bindings accepted by `plan` to `build_executable`.
pub fn pulse_bindings(world: &World, entry: &str) -> Option<Vec<EffectBinding>> {
    let f = world.functions.get(entry)?;
    let mut bindings = Vec::new();
    for effect in &f.effects.instances {
        let name = effect.name.as_str();
        if !matches!(name, PULSE | SOURCE) {
            continue;
        }
        let ops = world
            .effects
            .get(name)?
            .ops
            .iter()
            .filter_map(|op| {
                Some(match op.name.as_str() {
                    PAUSE if name == PULSE => OperationBinding::new(
                        PAUSE,
                        Operation::Yield,
                        "Ticked",
                        "TickFailed",
                        Cancellation::Constructor("TickCancelled".into()),
                    ),
                    READ => OperationBinding::new(
                        READ,
                        Operation::Read,
                        "Got",
                        "IoFailed",
                        if name == SOURCE {
                            Cancellation::ErrorCode(ECANCELED)
                        } else {
                            Cancellation::Constructor("IoCancelled".into())
                        },
                    ),
                    _ => return None,
                })
            })
            .collect();
        bindings.push(EffectBinding {
            effect: name.into(),
            ops,
        });
    }
    (!bindings.is_empty()).then_some(bindings)
}

/// Look beside the compiler unless the user selected an archive explicitly.
pub fn runtime_path() -> io::Result<PathBuf> {
    if let Some(path) = std::env::var_os(RUNTIME_ENV) {
        return Ok(path.into());
    }
    Ok(std::env::current_exe()?.with_file_name(RUNTIME_NAME))
}

#[derive(Debug)]
pub enum BuildError {
    UnsupportedTarget(String),
    MissingRuntime(PathBuf),
    MissingRuntimeSymbol {
        symbol: &'static str,
        diagnostic: String,
    },
    Codegen(String),
    Io(io::Error),
    Link(String),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnsupportedTarget(t) => write!(f, "unsupported Pulse executable target {t}"),
            Self::MissingRuntime(path) => write!(
                f,
                "missing Pulse runtime {} (build vesper-pulse-rt or set {RUNTIME_ENV})",
                path.display()
            ),
            Self::MissingRuntimeSymbol { symbol, diagnostic } => {
                write!(f, "missing Pulse runtime symbol {symbol}: {diagnostic}")
            }
            Self::Codegen(e) => write!(f, "session code generation failed: {e}"),
            Self::Io(e) => write!(f, "session build I/O failed: {e}"),
            Self::Link(e) => write!(f, "linking Pulse session failed: {e}"),
        }
    }
}
impl std::error::Error for BuildError {}
impl BuildError {
    fn linker(diagnostic: String) -> Self {
        // Unix linkers and MSVC decorate these names differently. Keep
        // the complete diagnostic for additional unresolved imports.
        for symbol in [SESSION_RUN_SYMBOL, TYPED_RUN_SYMBOL, clif::PARK_SYMBOL] {
            if diagnostic.contains(symbol) {
                return Self::MissingRuntimeSymbol { symbol, diagnostic };
            }
        }
        Self::Link(diagnostic)
    }
}
impl From<io::Error> for BuildError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

fn fields(layout: &[LayoutField]) -> Result<Vec<OutputSlot>, String> {
    layout
        .iter()
        .map(|field| {
            Ok(OutputSlot {
                name: field.name.clone(),
                offset: field
                    .offset
                    .try_into()
                    .map_err(|_| "negative session field offset")?,
                shape: shape(&field.layout)?,
            })
        })
        .collect()
}

fn shape(layout: &Layout) -> Result<OutputShape, String> {
    let ty = &layout.ty;
    // String and Str have product layouts, but the data word is an address.
    // The process boundary only owns the frame bytes, not the pointed-to text.
    if crate::strings::is_text(ty) {
        return Err(format!("unsupported standalone session text output {ty}"));
    }
    if crate::dyn_trait::is_object(ty) || crate::seq::is_slice_type(ty) {
        return Err(format!("cannot export borrowed session value {ty}"));
    }
    match &layout.kind {
        LayoutKind::Product(fs) => Ok(OutputShape::Product(fields(fs)?)),
        LayoutKind::Enum(vs) => Ok(OutputShape::Enum(
            vs.iter()
                .map(|v| Ok((v.name.clone(), fields(&v.fields)?)))
                .collect::<Result<_, String>>()?,
        )),
        LayoutKind::Scalar if *ty == Type::unit() => Ok(OutputShape::Unit),
        LayoutKind::Scalar if ty.name() == "bool" => Ok(OutputShape::Bool),
        LayoutKind::Scalar => {
            let kind = crate::numeric::IntegerKind::from_name(ty.name())
                .filter(|k| k.bits() <= u64::BITS)
                .ok_or_else(|| format!("unsupported session output {ty}"))?;
            Ok(OutputShape::Integer {
                signed: kind.signed(),
                bits: kind.bits(),
            })
        }
    }
}

fn outputs(world: &World, plan: &Plan) -> Result<Option<Vec<u8>>, String> {
    let result_layout = Layout::of(world, &plan.result)?;
    let result = if result_layout.aggregate() {
        Some(OutputSlot {
            name: plan.result.to_string(),
            offset: plan.frame.result_offset,
            shape: shape(&result_layout)?,
        })
    } else {
        if !matches!(
            shape(&result_layout)?,
            OutputShape::Integer { .. } | OutputShape::Unit
        ) {
            return Err("session main must return an integer, Unit or a plain aggregate".into());
        }
        None
    };
    if result.is_none() && plan.fails.is_empty() {
        return Ok(None);
    }
    let failures = plan
        .fails
        .iter()
        .map(|ty| {
            Ok(OutputSlot {
                name: ty.to_string(),
                offset: plan.frame.failure_offset,
                shape: shape(&Layout::of(world, ty)?)?,
            })
        })
        .collect::<Result<_, String>>()?;
    serde_json::to_vec(&SessionOutputs { result, failures })
        .map(Some)
        .map_err(|e| e.to_string())
}

pub(super) fn define_main<M: Module>(
    m: &mut M,
    entry: FuncId,
    plan: &Plan,
    world: &World,
) -> Result<(), String> {
    let ptr = m.target_config().pointer_type();
    let mut run_sig = m.make_signature();
    run_sig
        .params
        .extend([ptr, types::I32, types::I32, types::I32].map(ir::AbiParam::new));
    let descriptor = if let Some(bytes) = outputs(world, plan)? {
        let len = u32::try_from(bytes.len()).map_err(|_| "session output descriptor too large")?;
        let id = crate::codegen_swap::intern_readonly_data(m, &bytes, WORD_BYTES as u64)?;
        run_sig
            .params
            .extend([ptr, types::I32].map(ir::AbiParam::new));
        Some((id, len))
    } else {
        None
    };
    let symbol = if descriptor.is_some() {
        TYPED_RUN_SYMBOL
    } else {
        SESSION_RUN_SYMBOL
    };
    run_sig.returns.push(ir::AbiParam::new(types::I32));
    let run = m
        .declare_function(symbol, Linkage::Import, &run_sig)
        .map_err(|e| e.to_string())?;
    let mut ctx = m.make_context();
    ctx.func.signature = m.make_signature();
    ctx.func
        .signature
        .returns
        .push(ir::AbiParam::new(types::I32));
    let main = m
        .declare_function("main", Linkage::Export, &ctx.func.signature)
        .map_err(|e| e.to_string())?;
    let mut fb = FunctionBuilderContext::new();
    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
    let block = b.create_block();
    b.switch_to_block(block);
    let run = m.declare_func_in_func(run, b.func);
    let entry = m.declare_func_in_func(entry, b.func);
    let entry = b.ins().func_addr(ptr, entry);
    let bytes = b.ins().iconst(types::I32, i64::from(plan.frame.bytes));
    let effects = b.ins().iconst(types::I32, plan.effects.len() as i64);
    let reads = plan
        .effects
        .iter()
        .any(|e| e.ops.values().any(|op| op.operation == Operation::Read));
    let reads = b.ins().iconst(types::I32, i64::from(reads));
    let mut args = vec![entry, bytes, effects, reads];
    if let Some((id, len)) = descriptor {
        let gv = m.declare_data_in_func(id, b.func);
        args.push(b.ins().symbol_value(ptr, gv));
        args.push(b.ins().iconst(types::I32, i64::from(len)));
    }
    let call = b.ins().call(run, &args);
    let status = b.inst_results(call)[0];
    b.ins().return_(&[status]);
    b.seal_all_blocks();
    b.finalize();
    m.define_function(main, &mut ctx).map_err(|e| e.to_string())
}

/// Object with an integer C main. Cross-emission is allowed for all direct
/// fiber ABIs. Linking requires the corresponding host runtime and toolchain.
pub fn executable_object(
    world: &World,
    entry: &str,
    bindings: &[EffectBinding],
    target: Option<&str>,
    optimize: bool,
) -> Result<Vec<u8>, BuildError> {
    use target_lexicon::{Aarch64Architecture::Aarch64, Architecture, OperatingSystem, Triple};
    let triple = match target {
        None => Triple::host(),
        Some(t) => t
            .parse()
            .map_err(|_| BuildError::UnsupportedTarget(t.into()))?,
    };
    if !matches!(
        (triple.operating_system, triple.architecture),
        (
            OperatingSystem::Linux,
            Architecture::X86_64 | Architecture::Aarch64(Aarch64)
        ) | (
            OperatingSystem::Darwin(_) | OperatingSystem::MacOSX(_),
            Architecture::Aarch64(Aarch64)
        )
    ) && triple.to_string() != super::super::windows::MSVC_TARGET
    {
        return Err(BuildError::UnsupportedTarget(triple.to_string()));
    }
    let plan = plan(world, entry, bindings).map_err(BuildError::Codegen)?;
    let isa = super::super::isa_with_flags(
        target,
        super::super::needs_nan_canonicalization(world),
        optimize,
    )
    .map_err(BuildError::Codegen)?;
    emit_object(world, &plan, isa, true, optimize)
        .map(|(bytes, _)| bytes)
        .map_err(BuildError::Codegen)
}

/// Native compiler and linker settings for the standalone entry.
pub struct ExecutableOptions<'a> {
    pub target: Option<&'a str>,
    pub linker: Option<&'a Path>,
    pub optimize: bool,
}

impl Default for ExecutableOptions<'_> {
    fn default() -> Self {
        Self {
            target: None,
            linker: None,
            optimize: true,
        }
    }
}

pub fn build_executable(
    world: &World,
    entry: &str,
    bindings: &[EffectBinding],
    runtime: &Path,
    output: &Path,
    options: ExecutableOptions<'_>,
) -> Result<(), BuildError> {
    let ExecutableOptions {
        target,
        linker,
        optimize,
    } = options;
    if let Some(target) = target {
        let triple: target_lexicon::Triple = target
            .parse()
            .map_err(|_| BuildError::UnsupportedTarget(target.into()))?;
        // Both Linux architectures use the same C driver flags. A
        // cross-link needs an explicit driver and a target archive.
        let linux_cross = cfg!(target_os = "linux")
            && triple.operating_system == target_lexicon::OperatingSystem::Linux
            && linker.is_some();
        if triple != target_lexicon::Triple::host() && !linux_cross {
            return Err(BuildError::UnsupportedTarget(target.into()));
        }
    }
    if !runtime.is_file() {
        return Err(BuildError::MissingRuntime(runtime.into()));
    }
    let bytes = executable_object(world, entry, bindings, target, optimize)?;
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let object = output.with_file_name(format!(
        ".vesper-session-{}-{}.o",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let mut file = fs::File::create_new(&object)?;
    let link = || -> Result<(), BuildError> {
        file.write_all(&bytes)?;
        drop(file);
        if cfg!(windows) {
            super::super::windows::link_with_runtime(
                std::slice::from_ref(&object),
                output,
                linker,
                Some(runtime),
            )
            .map_err(|e| BuildError::linker(e.to_string()))?;
        } else {
            let mut cmd = Command::new(linker.unwrap_or(Path::new("cc")));
            cmd.arg(&object).arg(runtime);
            // cc supplies the platform C runtime. Include the remaining
            // system libraries from the runtime's --print=native-static-libs.
            if cfg!(target_os = "macos") {
                cmd.args(["-liconv", "-lm"]);
            } else {
                cmd.args(["-lutil", "-lrt", "-lpthread", "-lm", "-ldl"]);
            }
            let result = cmd.arg("-o").arg(output).output()?;
            if !result.status.success() {
                return Err(BuildError::linker(
                    String::from_utf8_lossy(&result.stderr).into_owned(),
                ));
            }
        }
        Ok(())
    };
    let result = link();
    let cleanup = fs::remove_file(object);
    result?;
    Ok(cleanup?)
}
