//! Cranelift SSA JIT/object backend. Scalar functions, recursion, mutation, and
//! statically tail-resumptive lexical handlers compile without runtime allocation.
use crate::{
    ast::*,
    check::World,
    layout::{Layout, LayoutField, LayoutKind},
};
use cranelift_codegen::{
    ir::{
        self, AbiParam, InstBuilder,
        condcodes::{FloatCC, IntCC},
        types,
    },
    settings::{self, Configurable},
};
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{FuncId, Linkage, Module};
use std::collections::{BTreeMap, BTreeSet};
use std::{cell::RefCell, rc::Rc};

#[path = "native_fission.rs"]
mod fission;
pub use fission::{PulseEntry, PulseObject};
#[cfg(target_os = "linux")]
#[path = "native_pulse_reads.rs"]
pub mod pulse_reads;

/// Stage 5A for the direct-fiber backend. Each suspended instruction has
/// two separately addressable entry points, including lexical handlers.
/// Let the object writer relocate code addresses, including for cross builds.
pub fn define_fission_pads<M: Module>(
    module: &mut M,
    symbol: &str,
    frame: &crate::ir::FissionFrame,
    targets: &BTreeMap<crate::ir::ValueId, (FuncId, FuncId)>,
) -> Result<BTreeMap<crate::ir::ValueId, cranelift_module::DataId>, String> {
    if !frame.pads.keys().eq(targets.keys()) {
        return Err("each fission site requires its own resume and reap targets".into());
    }
    if !targets.is_empty() && module.isa().pointer_type() != types::I64 {
        return Err("the direct fiber ABI requires 64-bit addresses".into());
    }
    let mut descriptors = BTreeMap::new();
    for (&dest, &(resume, reap)) in targets {
        let name = format!("{symbol}.fission.{dest}");
        descriptors.insert(dest, define_fission_pair(module, &name, resume, reap)?);
    }
    Ok(descriptors)
}

fn define_fission_pair<M: Module>(
    module: &mut M,
    name: &str,
    resume: FuncId,
    reap: FuncId,
) -> Result<cranelift_module::DataId, String> {
    use vesper_fiber_abi::escrow::{LANDING_PAD_BYTES, LandingPads};
    let mut data = cranelift_module::DataDescription::new();
    data.define(vec![0; LANDING_PAD_BYTES].into_boxed_slice());
    data.set_align(align_of::<LandingPads>() as u64);
    for (offset, target) in [
        (std::mem::offset_of!(LandingPads, resume_ip), resume),
        (std::mem::offset_of!(LandingPads, reap_ip), reap),
    ] {
        let reference = module.declare_func_in_data(target, &mut data);
        data.write_function_addr(offset as u32, reference);
    }
    let id = module
        .declare_data(name, Linkage::Local, false, false)
        .map_err(|err| err.to_string())?;
    module
        .define_data(id, &data)
        .map_err(|err| err.to_string())?;
    Ok(id)
}

/// `x * y` as unsigned 64-bit words, with the flag that it overflowed.
/// Cranelift's RISC-V backend has no lowering for `umul_overflow`, so there
/// the product and its high word are taken apart; every other target keeps
/// the one instruction.
pub(crate) fn umul_overflow<M: Module>(
    b: &mut FunctionBuilder,
    m: &M,
    x: ir::Value,
    y: ir::Value,
) -> (ir::Value, ir::Value) {
    if matches!(
        m.isa().triple().architecture,
        target_lexicon::Architecture::Riscv64(_)
    ) {
        let product = b.ins().imul(x, y);
        let high = b.ins().umulhi(x, y);
        (product, b.ins().icmp_imm(IntCC::NotEqual, high, 0))
    } else {
        b.ins().umul_overflow(x, y)
    }
}

/// The aggregate decisions as text, for the SH4 lane 8 differential.
#[doc(hidden)]
#[path = "native_aggregate_decisions.rs"]
pub mod aggregate_decisions;
/// `vesper build --lib`: C-ABI library objects (port P0 lane 6, #878).
#[path = "native_aggregates.rs"]
mod aggregates;
/// Fixed-size array writes and constant tables (§5, #1091).
#[path = "native_arrays.rs"]
mod native_arrays;
#[path = "native_pulse.rs"]
mod native_pulse;
#[path = "native_tmc.rs"]
mod tmc;

#[path = "dyn_trait/native.rs"]
mod dyn_native;
/// Experimental ELF serialization downstream of machine-code emission.
#[path = "native_elf.rs"]
pub mod elf;
#[path = "native_export.rs"]
pub mod export;
/// Foreign calls of imported `.vsys` libraries (§13, `crate::ffi_lowering`).
#[path = "ffi_lowering/native.rs"]
pub(crate) mod ffi;
/// `f32`, float intrinsics and conversions (`vesper.float.ieee754/1`).
#[path = "float_math/native.rs"]
mod float_math;
/// Lane 27: bare-metal RISC-V and AArch64 images with no runtime.
#[path = "native_freestanding.rs"]
pub mod freestanding;
use vesper_cranelift_sys::host_jit as host;
#[path = "native_function_cache.rs"]
mod function_cache;
pub use function_cache::code_cache_root;
/// Experimental machine-code swap downstream of CLIF construction. The
/// lowering lives in `vesper-native-machine`, which the encoder's tests use
/// without this package.
pub use vesper_native_machine as machine;
pub(crate) use vesper_native_machine::DefinitionLinkage;
/// Cranelift SIMD lowering of `Op::Vector` (lane 28).
#[path = "native_vector.rs"]
mod native_vector;
#[path = "native_parallel.rs"]
mod parallel;
pub(crate) use native_vector::registers as vector_registers;
pub use parallel::{WorkerProgress, compile_packages, with_worker_progress};
/// Source Strata region blocks lowered to `vesper_region_*` runtime calls.
#[path = "regions/native.rs"]
mod regions;
/// `ChunkSeq[T]` and `Slice[T]` native lowering (§13).
#[path = "seq/native.rs"]
mod seq_native;
/// `i128` and `u128` on Cranelift `I128` values (SH2 lane 2, #1174).
#[path = "integer_widths/native.rs"]
mod wide_native;
use seq_native::SeqDropSlot;
/// Checked source entries with declared linear external effects compiled to
/// ABI v2 fiber entries that park through `vesper-fiber-abi`.
#[path = "native_session.rs"]
pub mod session;
/// `String` and `Str` native lowering (§13 strings).
#[path = "strings/native.rs"]
mod strings_native;
/// AoSoA `tiled(N) struct` and `TiledSeq[T]` native lowering (§12.5).
#[path = "tiled/native.rs"]
mod tiled;
use float_math::is_float_type;
/// Windows x64 COFF objects with unwind tables, and the MSVC link driver.
#[path = "native_windows.rs"]
pub mod windows;

fn scalar(t: &Type, generics: &[Generic]) -> Result<ir::Type, String> {
    match t {
        Type::IntLiteral(_) => Ok(types::I64),
        // `i128` and `u128` are one Cranelift `I128` (SH2 lane 2, #1174).
        Type::Named(n, _) if crate::numeric::is_wide_name(n) => Ok(types::I128),
        Type::Named(n, _) if n == "f64" => Ok(types::F64),
        Type::Named(n, _) if n == "f32" => Ok(types::F32),
        Type::Named(n, _)
            if (crate::numeric::is_scalar_name(n) && !crate::numeric::is_float_name(n))
                || generics.iter().any(|g| g.name == *n) =>
        {
            Ok(types::I64)
        }
        Type::Tuple(ts) if ts.is_empty() => Ok(types::I64),
        Type::Infer | Type::Function { .. } => Ok(types::I64),
        // Region box, watermark, TiledSeq, and Box[T] handles are one word (§12.4, §12.5, §15).
        Type::Named(n, _) if crate::regions::is_handle_name(n) => Ok(types::I64),
        Type::Named(n, args) if n == crate::fip::BOX_TYPE && args.len() == 1 => Ok(types::I64),
        t if crate::tiled::is_seq_type(t) => Ok(types::I64),
        t if crate::seq::is_seq_type(t) => Ok(types::I64),
        _ => Err(format!(
            "native backend does not yet lower aggregate type {t}"
        )),
    }
}
fn uses_trace_fail(world: &World, trace_host: bool, key: &str, entry: &str, f: &Function) -> bool {
    trace_host && (key == entry || trace_host_direct(world, f))
}
fn signature<M: Module>(m: &M, world: &World, f: &Function) -> Result<ir::Signature, String> {
    signature_with_trace(m, world, f, false)
}
fn signature_with_trace<M: Module>(
    m: &M,
    world: &World,
    f: &Function,
    trace_fail: bool,
) -> Result<ir::Signature, String> {
    signature_with_abi(m, world, f, trace_fail, FnAbi::default())
}
/// [`signature_with_trace`] for an instance compiled with `abi`
/// ([`NativeAbi`]): a register-status function returns its failure status as
/// a last `i64` value, and a register-result function returns its small
/// aggregate result as `i64` words instead of through a leading pointer.
fn signature_with_abi<M: Module>(
    m: &M,
    world: &World,
    f: &Function,
    trace_fail: bool,
    abi: FnAbi,
) -> Result<ir::Signature, String> {
    let mut sig = m.make_signature();
    let result = Layout::of(world, &f.result)?;
    if result.aggregate() && abi.result_words.is_none() {
        sig.params
            .push(AbiParam::new(m.target_config().pointer_type()));
    }
    for p in &f.params {
        let layout = Layout::of(world, &p.ty)?;
        sig.params.push(AbiParam::new(
            if layout.aggregate() || p.pass == Pass::Inout {
                m.target_config().pointer_type()
            } else {
                scalar(&p.ty, &f.generics)?
            },
        ));
    }
    if crate::fip::uses_caller_slot(world, f) {
        sig.params
            .push(AbiParam::new(m.target_config().pointer_type()));
    }
    if fail_only(world, f) || trace_fail {
        sig.params
            .push(AbiParam::new(m.target_config().pointer_type()));
    }
    if let Some(words) = abi.result_words {
        for _ in 0..words {
            sig.returns.push(AbiParam::new(types::I64));
        }
    } else {
        sig.returns.push(AbiParam::new(if result.aggregate() {
            types::I64
        } else {
            scalar(&f.result, &f.generics)?
        }));
    }
    if abi.status {
        sig.returns.push(AbiParam::new(types::I64));
    }
    Ok(sig)
}
fn instance_key(name: &str, vars: &BTreeMap<String, Type>) -> String {
    if vars.is_empty() {
        name.into()
    } else if vars.keys().all(|k| k.starts_with(FN_ARG)) {
        // A function-value instance: `apply$fn[f=triple]`.
        let bound = function_arguments(vars)
            .into_iter()
            .map(|(p, f)| format!("{p}={f}"))
            .collect::<Vec<_>>();
        format!("{name}$fn[{}]", bound.join(","))
    } else {
        format!("{name}${vars:?}")
    }
}
/// Instance-variable prefix binding a function-value parameter to a
/// top-level function ([`function_arguments`]): `"$fn:<param>"` maps to
/// `Type::Named(<function>, [])`. `$` never starts a generic name, so
/// substitution ignores these entries.
/// The user trap code of code the walk proves unreachable: the end of a
/// match with no arm taken, an `Unreachable` terminator, and the return of a
/// call whose result type is `Never`.
pub(crate) const UNREACHABLE_TRAP_CODE: u8 = 1;
const FN_ARG: &str = "$fn:";
/// Stack the native lowering keeps free before it recurses into a nested
/// graph or expression; below it, the recursion moves to a new segment of
/// [`LOWERING_STACK_SEGMENT`] bytes. One specialization level of a debug
/// build takes about 75 KiB (SH5 lane 6, #1329).
const LOWERING_RED_ZONE: usize = 512 * 1024;
/// Size of each stack segment the native lowering grows by.
const LOWERING_STACK_SEGMENT: usize = 8 * 1024 * 1024;
/// Type nodes one native instance's type arguments may hold. There is no
/// cap on the number of instances (SH3 lane 7, #1246): a program has as
/// many as it reaches. Only polymorphic recursion makes that number
/// unbounded, and it does so by growing the type arguments, so bounding
/// their size bounds the set (finitely many types fit in this many nodes)
/// while any real program stays far below it. 256 matches the checker's
/// `pact_frontend::mono::MAX_TYPE_SIZE`.
pub(crate) const MAX_NATIVE_INSTANCE_TYPE_SIZE: usize = 256;
/// Type nodes in an instance's type arguments ([`MAX_NATIVE_INSTANCE_TYPE_SIZE`]).
fn instance_type_size(vars: &BTreeMap<String, Type>) -> usize {
    // Effect arguments count too: polymorphic recursion can grow a type
    // through `eff [E[T]]` as well as through type arguments.
    fn row(effects: &crate::ast::Effects) -> usize {
        effects
            .instances
            .iter()
            .map(|e| 1 + e.args.iter().map(size).sum::<usize>())
            .sum()
    }
    fn size(t: &Type) -> usize {
        match t {
            Type::Named(_, args) | Type::Tuple(args) => 1 + args.iter().map(size).sum::<usize>(),
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                1 + params.iter().map(|(_, t)| size(t)).sum::<usize>() + size(result) + row(effects)
            }
            Type::Row(effects) => 1 + row(effects),
            _ => 1,
        }
    }
    vars.values().map(size).sum()
}
/// The error for an instance of `name` whose type arguments outgrew
/// [`MAX_NATIVE_INSTANCE_TYPE_SIZE`]: the chain of instances from the
/// nearest enclosing instance of the same function, which is the cycle
/// that keeps growing them.
fn polymorphic_recursion_error(
    name: &str,
    parent: Option<&str>,
    parents: &BTreeMap<String, (Option<String>, String)>,
) -> String {
    let mut chain = vec![name.to_string()];
    let mut at = parent.map(str::to_string);
    while let Some(key) = at {
        let Some((up, function)) = parents.get(&key) else {
            break;
        };
        chain.push(function.clone());
        if function == name {
            break;
        }
        at = up.clone();
    }
    chain.reverse();
    format!(
        "native monomorphization of '{name}' creates unboundedly many instances (polymorphic recursion through {}): its type arguments passed {MAX_NATIVE_INSTANCE_TYPE_SIZE} type nodes",
        chain.join(" -> ")
    )
}
/// The function-value parameters of an instance bound to top-level
/// functions, `param -> function` (empty for other instances; pass
/// [`EmittedFunction::vars`]).
pub fn function_arguments(vars: &BTreeMap<String, Type>) -> BTreeMap<String, String> {
    vars.iter()
        .filter_map(|(k, t)| Some((k.strip_prefix(FN_ARG)?.to_string(), t.name().to_string())))
        .collect()
}
/// Whether calls to `f` whose function-value arguments are all top-level
/// functions get an instance of their own, with those parameters bound at
/// compile time (lane 23, #346). Only functions whose row is non-empty and
/// contains only capability effects qualify, so the Stage-5 verifiers can
/// check a capability function that takes a function value on its own;
/// every other function taking a function value is still specialized into
/// its callers, as before.
fn function_value_instance(world: &World, f: &Function) -> bool {
    !f.effects.instances.is_empty()
        && f.effects.tail.is_none()
        && capability_only(f)
        && f.generics.is_empty()
        && !contains_function(world, &f.result)
        && f.params
            .iter()
            .any(|p| matches!(p.ty, Type::Function { .. }))
        && f.params.iter().all(|p| match &p.ty {
            Type::Function { .. } => p.pass != Pass::Inout,
            t => !contains_function(world, t),
        })
}
fn concrete(world: &World, name: &str, vars: &BTreeMap<String, Type>) -> Result<Function, String> {
    let mut f = world
        .functions
        .get(name)
        .ok_or_else(|| format!("unknown function '{name}'"))?
        .clone();
    let bound = function_arguments(vars);
    if !bound.is_empty() {
        // Function-value parameters bound at compile time are not passed.
        f.params.retain(|p| !bound.contains_key(&p.name));
    }
    for p in &mut f.params {
        p.ty = substitute(&p.ty, vars);
    }
    f.result = substitute(&f.result, vars);
    f.effects = substitute_effects(&f.effects, vars);
    Ok(f)
}
fn call_vars(world: &World, e: &Expr, vars: &BTreeMap<String, Type>) -> BTreeMap<String, Type> {
    world
        .calls
        .get(&(e.span.start, e.span.end))
        .map(|vs| {
            vs.iter()
                .map(|(n, t)| (n.clone(), substitute(t, vars)))
                .collect()
        })
        .unwrap_or_default()
}
pub use crate::source_analysis::{closure_capabilities, needs_nan_canonicalization};
use crate::source_analysis::{contains_function, visit};
/// Whether a call to `f` is specialized into its callers (not compiled once).
pub fn specialized_function(world: &World, f: &Function) -> bool {
    (!capability_only(f)
        || f.effects.tail.is_some()
        || contains_function(world, &f.result)
        || f.params.iter().any(|p| contains_function(world, &p.ty)))
        && !fail_only(world, f)
}
/// Whether every effect in `f`'s row is a built-in capability effect
/// (`ConstTime`, `Realtime`, `DetFloat`, lane 15), including the empty row.
/// Capability effects have no operations and no handlers: they constrain
/// the body, not its calling convention, so such a function is compiled once
/// like a pure function instead of being inlined into its callers. That is
/// what lets the Stage-5 verifiers (lane 24) check its code on its own.
/// Foreign-library effects (`Ffi[Lib]`, §13) count too: their operations
/// lower to direct native calls and need no handler evidence.
fn capability_only(f: &Function) -> bool {
    f.effects.instances.iter().all(|e| {
        crate::check::fission::is_grade(e)
            || crate::capability_effects::is_capability_effect(&e.name)
            || crate::ffi_lowering::is_foreign_effect(&e.name)
    })
}
/// A function whose only effects are unlabeled `Fail` instances, such as a
/// recursive function using checked arithmetic. `raise` never resumes (its
/// continuation takes `Never`), so instead of inlining the function into its
/// handlers it is compiled once with a hidden failure-record pointer: the
/// callee stores the instance index and error value and returns, and the
/// caller re-raises through the capability it would have passed.
///
/// Capability effects (`ConstTime`, `Realtime`, `DetFloat`) may share the
/// row (lane 23, #346): they have no operations, so the failure record is
/// the only capability such a function is passed, and `[Realtime, Fail[E]]`
/// functions are compiled once like `[Fail[E]]` ones instead of being
/// specialized into their callers. That is the capability-passing ABI
/// ([`CAPABILITY_ABI`]); rows without a capability effect compile exactly
/// as before.
/// The locals of `f` that the optimize path keeps in registers: numeric and
/// `bool` locals that no closure or handler mentions and that are borrowed as
/// places only by calls with an empty effect row. Such a call returns
/// normally, so `call_function` restores the value from its scratch slot
/// right after it; a call that may fail or perform an effect could leave
/// through a handler first, so the places it lends `inout` or `sink` keep a
/// home slot that the callee writes through. Its `in` places are values
/// (nothing writes them back), so whether they keep a home is a cost
/// question ([`keeps_in_home`]).
/// The blocks of `f` on a cycle of terminator edges (`aggregates::cyclic_blocks`).
pub fn cyclic_blocks(f: &crate::ir::FunctionIr) -> BTreeSet<usize> {
    aggregates::cyclic_blocks(f)
}
/// `locals` with the locals the nested graph of a call declares itself.
fn nested_locals_of(
    locals: &BTreeMap<String, Type>,
    own: Option<&BTreeMap<String, Type>>,
) -> BTreeMap<String, Type> {
    let mut all = locals.clone();
    for (name, ty) in own.into_iter().flat_map(|own| own.iter()) {
        all.entry(name.clone()).or_insert_with(|| ty.clone());
    }
    all
}
/// How many graphs deep the walk inlines one callee into another
/// (`call_function_into`), and the body hook's call listing follows them.
const MAX_INLINE_DEPTH: usize = 64;
/// The locals of the nested graph each of its calls sits in, by instruction,
/// whether that graph is an inlined callee's (its calls see only its own
/// locals, not the enclosing body's) and the type arguments they resolve
/// under (an inlined callee's own, `call_function_into`'s `generic_vars`).
type NestedOwners<'a> = BTreeMap<*const crate::ir::Instruction, NestedOwner<'a>>;
/// The type arguments a nested graph's calls are named under: the enclosing
/// function instance's, or an inlined generic callee's (#5717).
type TypeVars = Rc<BTreeMap<String, Type>>;
/// The graph a call of the request sits in.
struct NestedOwner<'a> {
    /// The graph's locals.
    locals: &'a BTreeMap<String, Type>,
    /// Whether it is an inlined callee's.
    inlined: bool,
    /// The type arguments its calls resolve under.
    vars: TypeVars,
}
/// The function-value parameters of an inlined callee bound to top-level
/// functions by the call that inlines it, `param -> function` (#5717).
type FunctionEnv = BTreeMap<String, String>;
/// One call the body hook's request lists: the `Op::Call` or resolved
/// `Op::Indirect` instruction, the function each of its arguments statically
/// is (`None` for any other argument), and for an indirect call the function
/// it calls.
struct CallSite<'a> {
    inst: &'a crate::ir::Instruction,
    bound: Vec<Option<String>>,
    target: Option<String>,
    /// The function values a closure target's captures bind (#6716).
    captures: FunctionEnv,
}
/// The kind `ir::nested_name` gives the graph of a closure's body, and the
/// prefix of that graph's name.
const CLOSURE_GRAPH_KIND: &str = "closure";
const CLOSURE_GRAPH_PREFIX: &str = "$closure_";
/// The top-level function value `v` of graph `f` statically is, or the graph
/// of the closure literal it is: a read of a function's name that no local
/// shadows, or of a function-value parameter of the inlined callee `f` that
/// its call bound (`env`).
fn static_function(
    world: &World,
    program: &crate::ir::Program,
    f: &crate::ir::FunctionIr,
    env: &FunctionEnv,
    v: crate::ir::ValueId,
) -> Option<String> {
    static_target(world, program, f, env, v).map(|t| t.name)
}
/// A static function value and, for a closure literal, the function values
/// its captures bind (#6716): the creator's `env` entries it names, so a call
/// of a captured function value inside the closure's graph is a site too.
/// Depth one: a closure that reaches the call as a function-value parameter
/// binds none (its own creator is not followed).
struct StaticTarget {
    name: String,
    captures: FunctionEnv,
}
fn static_target(
    world: &World,
    program: &crate::ir::Program,
    f: &crate::ir::FunctionIr,
    env: &FunctionEnv,
    v: crate::ir::ValueId,
) -> Option<StaticTarget> {
    let inst = f
        .blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .find(|i| i.dest == v)?;
    // A closure literal is its own target, named by the graph of its body
    // (#5717): the walk makes it a tag and expands that graph at each call.
    if let crate::ir::Op::Closure { expr, .. } = &inst.op
        && let ExprKind::Closure { params, body, .. } = &expr.kind
    {
        let mut free = crate::check::free_names(body);
        for p in params {
            free.remove(&p.name);
        }
        return Some(StaticTarget {
            name: crate::ir::nested_name(CLOSURE_GRAPH_KIND, &body.span),
            captures: env
                .iter()
                .filter(|(name, _)| free.contains(*name))
                .map(|(name, function)| (name.clone(), function.clone()))
                .collect(),
        });
    }
    // The closure an inlined call returns (#6716): what the callee's graph
    // returns, its function parameters bound by the call's arguments.
    if let crate::ir::Op::Call {
        callee,
        args,
        capability: None,
        ..
    } = &inst.op
    {
        let source = world.functions.get(callee)?;
        if !inline_expanded(world, source) || !matches!(source.result, Type::Function { .. }) {
            return None;
        }
        let graph = program.functions.get(callee)?;
        let mut inner = FunctionEnv::new();
        for (p, a) in source.params.iter().zip(args) {
            if matches!(p.ty, Type::Function { .. })
                && let Some(function) = static_function(world, program, f, env, a.value)
            {
                inner.insert(p.name.clone(), function);
            }
        }
        let returned = returned_value(graph)?;
        return static_target(world, program, graph, &inner, returned);
    }
    let crate::ir::Op::Read { root, path, .. } = &inst.op else {
        return None;
    };
    if !path.is_empty() {
        return None;
    }
    if let Some(function) = env.get(root) {
        return Some(StaticTarget {
            name: function.clone(),
            captures: FunctionEnv::new(),
        });
    }
    // A local bound once to a function value is that function (#6716): its
    // tag is the one `let` defined, and nothing assigns it again.
    if let Some(bound) = bound_once(f, root) {
        return static_target(world, program, f, env, bound);
    }
    (world
        .functions
        .get(root)
        .is_some_and(|g| g.generics.is_empty())
        && !f.locals.contains_key(root)
        && f.params.iter().all(|p| &p.name != root))
    .then(|| StaticTarget {
        name: root.clone(),
        captures: FunctionEnv::new(),
    })
}
/// The value graph `f` returns when it has one `return` (a function whose
/// body is one expression has one).
fn returned_value(f: &crate::ir::FunctionIr) -> Option<crate::ir::ValueId> {
    let mut returned = None;
    for block in &f.blocks {
        if let crate::ir::Terminator::Return(v) = &block.terminator
            && returned.replace(*v).is_some()
        {
            return None;
        }
    }
    returned
}
/// The value the one `let` of local `name` in graph `f` binds, or `None` when
/// the graph binds it any other way or more than once, or assigns it.
fn bound_once(f: &crate::ir::FunctionIr, name: &str) -> Option<crate::ir::ValueId> {
    let mut found = None;
    for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
        match &inst.op {
            crate::ir::Op::Bind { pattern, value } => {
                let mut names = BTreeSet::new();
                bound_names(pattern, &mut names);
                if names.contains(name) {
                    let simple = matches!(&pattern.kind, PatternKind::Bind(n) if n == name);
                    if !simple || found.replace(*value).is_some() {
                        return None;
                    }
                }
            }
            crate::ir::Op::Write { place, .. } if place.split('.').next() == Some(name) => {
                return None;
            }
            _ => {}
        }
    }
    found
}
/// The call `inst` of graph `f` as the request lists it, or `None` for an
/// instruction that is no call: an `Op::Call`, or an `Op::Indirect` whose
/// callee statically is one top-level function.
fn call_site<'a>(
    world: &World,
    program: &crate::ir::Program,
    f: &crate::ir::FunctionIr,
    env: &FunctionEnv,
    inst: &'a crate::ir::Instruction,
) -> Option<CallSite<'a>> {
    match &inst.op {
        crate::ir::Op::Call { args, .. } => Some(CallSite {
            inst,
            bound: args
                .iter()
                .map(|a| static_function(world, program, f, env, a.value))
                .collect(),
            target: None,
            captures: FunctionEnv::new(),
        }),
        crate::ir::Op::Indirect { callee, args } => {
            let target = static_target(world, program, f, env, *callee)?;
            Some(CallSite {
                inst,
                bound: args
                    .iter()
                    .map(|a| static_function(world, program, f, env, a.value))
                    .collect(),
                target: Some(target.name),
                captures: target.captures,
            })
        }
        _ => None,
    }
}
/// The calls of the nested graphs of graph `f`'s handlers (#2657) and of the
/// callees it inlines (#5717), as the body hook's request lists them after the
/// body's own: at each `Op::Handle` or inlined `Op::Call` in block and
/// instruction order, the calls of its nested graphs (`handle_calls`,
/// `inline_calls`).
fn nested_calls<'a>(
    world: &World,
    program: &'a crate::ir::Program,
    f: &'a crate::ir::FunctionIr,
    vars: &TypeVars,
    out: &mut Vec<CallSite<'a>>,
    owners: &mut NestedOwners<'a>,
) {
    let env = FunctionEnv::new();
    for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
        handle_calls(world, program, inst, 0, &env, vars, out, owners);
        inline_calls(world, program, f, inst, 0, &env, vars, out, owners);
        // An indirect call of a statically known function or closure in the
        // graph's own body (#6716): a site of its own, listed here with the
        // calls of the closure it expands, where `graph_calls` lists one in a
        // nested graph.
        if matches!(inst.op, crate::ir::Op::Indirect { .. })
            && let Some(site) = call_site(world, program, f, &env, inst)
        {
            let closure = site
                .target
                .as_deref()
                .filter(|t| t.starts_with(CLOSURE_GRAPH_PREFIX))
                .and_then(|t| program.functions.get(t));
            owners.insert(
                std::ptr::from_ref(inst),
                NestedOwner {
                    locals: &f.locals,
                    inlined: false,
                    vars: vars.clone(),
                },
            );
            let captures = site.captures.clone();
            out.push(site);
            if let Some(g) = closure {
                graph_calls(world, program, g, 1, true, &captures, vars, out, owners);
            }
        }
    }
}
/// The IR graph of the callee of `inst` when the body hook plans it inline
/// (#5717): a callee the Rust walk expands in its caller
/// (`call_function_into`), an [`inline_expanded`] one, and the type arguments
/// its graph is walked under (a generic callee's instance at the call site's,
/// under the caller's `vars`; empty for a generic-free one).
fn inlined_graph<'a>(
    world: &World,
    program: &'a crate::ir::Program,
    inst: &crate::ir::Instruction,
    vars: &TypeVars,
) -> Option<(&'a crate::ir::FunctionIr, TypeVars)> {
    let crate::ir::Op::Call {
        callee,
        capability: None,
        ..
    } = &inst.op
    else {
        return None;
    };
    let source = world.functions.get(callee)?;
    if !inline_expanded(world, source) {
        return None;
    }
    let inner = inline_instance_vars(world, source, &inst.span, vars)?;
    Some((program.functions.get(callee)?, inner))
}
/// The type arguments a call of `source` at `span` instantiates it at, under
/// the caller's `vars` (`call_function_into`'s `call_vars`): empty for a
/// generic-free callee, `None` when the call names fewer arguments than the
/// callee has parameters (a call the walk does not inline in a shape the hook
/// plans).
fn inline_instance_vars(
    world: &World,
    source: &Function,
    span: &crate::ast::Span,
    vars: &TypeVars,
) -> Option<TypeVars> {
    if source.generics.is_empty() {
        return Some(Rc::new(BTreeMap::new()));
    }
    let site = Expr {
        kind: ExprKind::Tuple(vec![]),
        span: span.clone(),
    };
    let inner = call_vars(world, &site, vars);
    (inner.len() == source.generics.len()).then(|| Rc::new(inner))
}
/// Whether `graph` inlines a generic callee, directly or through the graph
/// of a generic-free one or a handler's nested graph ([`inline_expanded`]).
fn reaches_generic_inline(
    world: &World,
    program: &crate::ir::Program,
    graph: &crate::ir::FunctionIr,
    depth: usize,
) -> bool {
    if depth >= MAX_INLINE_DEPTH {
        return false;
    }
    graph
        .blocks
        .iter()
        .flat_map(|b| &b.instructions)
        .any(|inst| match &inst.op {
            crate::ir::Op::Call {
                callee,
                capability: None,
                ..
            } => world
                .functions
                .get(callee)
                .filter(|f| inline_expanded(world, f))
                .is_some_and(|f| {
                    !f.generics.is_empty()
                        || program
                            .functions
                            .get(callee)
                            .is_some_and(|g| reaches_generic_inline(world, program, g, depth + 1))
                }),
            crate::ir::Op::Handle { expr, .. } => {
                let ExprKind::Handle { body, ret, ops, .. } = &expr.kind else {
                    return false;
                };
                std::iter::once(crate::ir::nested_name("handler_body", &body.span))
                    .chain(std::iter::once(crate::ir::nested_name(
                        "handler_clause",
                        &ret.body.span,
                    )))
                    .chain(
                        ops.iter()
                            .map(|c| crate::ir::nested_name("handler_clause", &c.body.span)),
                    )
                    .filter_map(|n| program.functions.get(&n))
                    .any(|g| reaches_generic_inline(world, program, g, depth))
            }
            _ => false,
        })
}
/// The program the body hook plans `function` (at `vars`) in when a graph it
/// inlines holds a generic callee (#5717), and the function's name in it:
/// each generic callee the Rust walk expands in its caller
/// ([`inline_expanded`]) becomes its instance at the call's type arguments
/// (`call_function_into` walks the graph under them), named by
/// `mono::instance_name` and called by that name, so the planner reads a
/// generic-free graph with every type substituted. `Ok(None)` when no
/// inlined graph holds one (the lent program plans as it is), `Err` when one
/// does but cannot be instantiated here (a handler in it): the body stays on
/// the Rust walk.
pub(crate) fn inline_instance_program(
    world: &World,
    program: &crate::ir::Program,
    function: &str,
    vars: &BTreeMap<String, Type>,
) -> Result<Option<crate::codegen_swap::Instance>, String> {
    let Some(source) = program.functions.get(function) else {
        return Ok(None);
    };
    let name = crate::verified_codegen::mono::instance_name(function, vars);
    let mut graph = crate::verified_codegen::mono::instantiate(source, name.clone(), vars);
    graph.bounds.clear();
    let mut out = BTreeMap::new();
    let mut changed = false;
    let vars: TypeVars = Rc::new(vars.clone());
    rewrite_inline_calls(world, program, &mut graph, &vars, 0, &mut out, &mut changed)?;
    if !changed {
        return Ok(None);
    }
    // The direct callees of each graph, as `codegen_swap::instance_program`
    // lends them, and the functions it names as values (the planner finds a
    // function value's target among the program's functions).
    let callees = std::iter::once(&graph)
        .chain(out.values())
        .flat_map(|g| g.blocks.iter().map(move |b| (g, b)))
        .flat_map(|(g, b)| b.instructions.iter().map(move |i| (g, i)))
        .filter_map(|(g, i)| match &i.op {
            crate::ir::Op::Call { callee, .. } => Some(callee.clone()),
            crate::ir::Op::Read { root, .. }
                if world.functions.contains_key(root) && !g.locals.contains_key(root) =>
            {
                Some(root.clone())
            }
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for callee in callees {
        if let Some(g) = program.functions.get(&callee) {
            out.entry(callee).or_insert_with(|| g.clone());
        }
    }
    out.insert(name.clone(), graph);
    Ok(Some((Rc::new(crate::ir::Program { functions: out }), name)))
}
/// Rewrites the calls of `graph` (under `vars`) to the generic callees the
/// walk expands in its caller into calls of their instances, adding each
/// instance's graph, and each inlined generic-free callee's own rewritten
/// graph, to `out` ([`inline_instance_program`]).
fn rewrite_inline_calls(
    world: &World,
    program: &crate::ir::Program,
    graph: &mut crate::ir::FunctionIr,
    vars: &TypeVars,
    depth: usize,
    out: &mut BTreeMap<String, crate::ir::FunctionIr>,
    changed: &mut bool,
) -> Result<(), String> {
    if depth >= MAX_INLINE_DEPTH {
        return Ok(());
    }
    for inst in graph.blocks.iter_mut().flat_map(|b| &mut b.instructions) {
        match &inst.op {
            crate::ir::Op::Handle { expr, .. } => {
                let ExprKind::Handle { body, ret, ops, .. } = &expr.kind else {
                    continue;
                };
                // A handler's nested graphs see the function's own type
                // arguments, which only a generic-free function has none of.
                let nested = std::iter::once(crate::ir::nested_name("handler_body", &body.span))
                    .chain(std::iter::once(crate::ir::nested_name(
                        "handler_clause",
                        &ret.body.span,
                    )))
                    .chain(
                        ops.iter()
                            .map(|c| crate::ir::nested_name("handler_clause", &c.body.span)),
                    )
                    .collect::<Vec<_>>();
                for nested in nested {
                    let Some(g) = program.functions.get(&nested) else {
                        continue;
                    };
                    let mut g = g.clone();
                    let before = *changed;
                    rewrite_inline_calls(world, program, &mut g, vars, depth, out, changed)?;
                    if *changed && !before && !vars.is_empty() {
                        return Err(
                            "a handler of a generic function inlines a generic callee".into()
                        );
                    }
                    out.insert(nested, g);
                }
            }
            crate::ir::Op::Call {
                callee,
                capability: None,
                ..
            } => {
                let Some(callee_fn) = world.functions.get(callee) else {
                    continue;
                };
                let Some(callee_graph) = program.functions.get(callee) else {
                    continue;
                };
                if !inline_expanded(world, callee_fn) {
                    continue;
                }
                let generic = !callee_fn.generics.is_empty();
                let inner = inline_instance_vars(world, callee_fn, &inst.span, vars)
                    .ok_or("a generic callee's type arguments are not at the call")?;
                let instance = if generic {
                    crate::verified_codegen::mono::instance_name(callee, &inner)
                } else {
                    callee.clone()
                };
                if !out.contains_key(&instance) {
                    if generic
                        && callee_graph
                            .blocks
                            .iter()
                            .flat_map(|b| &b.instructions)
                            .any(|i| matches!(i.op, crate::ir::Op::Handle { .. }))
                    {
                        return Err("a generic callee with a handler is inlined".into());
                    }
                    let mut g = if generic {
                        crate::verified_codegen::mono::instantiate(
                            callee_graph,
                            instance.clone(),
                            &inner,
                        )
                    } else {
                        callee_graph.clone()
                    };
                    g.bounds.clear();
                    // Keeps a recursive callee from instantiating itself again.
                    out.insert(instance.clone(), g.clone());
                    let before = *changed;
                    rewrite_inline_calls(world, program, &mut g, &inner, depth + 1, out, changed)?;
                    if generic || *changed != before {
                        *changed = true;
                    }
                    out.insert(instance.clone(), g);
                }
                if generic && let crate::ir::Op::Call { callee, .. } = &mut inst.op {
                    *callee = instance;
                    *changed = true;
                }
            }
            _ => {}
        }
    }
    Ok(())
}
/// The calls of the graph `inst` of `f` inlines, when it is a call the body
/// hook plans inline: its graph's calls (`graph_calls`), under the function
/// values the call binds to the callee's parameters.
#[allow(clippy::too_many_arguments)]
fn inline_calls<'a>(
    world: &World,
    program: &'a crate::ir::Program,
    f: &crate::ir::FunctionIr,
    inst: &'a crate::ir::Instruction,
    depth: usize,
    env: &FunctionEnv,
    vars: &TypeVars,
    out: &mut Vec<CallSite<'a>>,
    owners: &mut NestedOwners<'a>,
) {
    if depth < MAX_INLINE_DEPTH
        && let Some((g, inner_vars)) = inlined_graph(world, program, inst, vars)
        && let crate::ir::Op::Call { callee, args, .. } = &inst.op
        && let Some(source) = world.functions.get(callee)
    {
        let mut inner = FunctionEnv::new();
        for (p, a) in source.params.iter().zip(args) {
            if matches!(p.ty, Type::Function { .. })
                && let Some(function) = static_function(world, program, f, env, a.value)
            {
                inner.insert(p.name.clone(), function);
            }
        }
        graph_calls(
            world,
            program,
            g,
            depth + 1,
            true,
            &inner,
            &inner_vars,
            out,
            owners,
        );
    }
}
/// The calls of the nested graphs of `op` when it is an `Op::Handle`: its
/// handled body, its `return` clause and its operation clauses, in that
/// order (the nested graphs the walk emits there, `ir::nested_name`), each
/// graph's calls as `graph_calls` lists them.
#[allow(clippy::too_many_arguments)]
fn handle_calls<'a>(
    world: &World,
    program: &'a crate::ir::Program,
    inst: &'a crate::ir::Instruction,
    depth: usize,
    env: &FunctionEnv,
    vars: &TypeVars,
    out: &mut Vec<CallSite<'a>>,
    owners: &mut NestedOwners<'a>,
) {
    if let crate::ir::Op::Handle { expr, .. } = &inst.op
        && let ExprKind::Handle { body, ret, ops, .. } = &expr.kind
    {
        let nested = std::iter::once(crate::ir::nested_name("handler_body", &body.span))
            .chain(std::iter::once(crate::ir::nested_name(
                "handler_clause",
                &ret.body.span,
            )))
            .chain(
                ops.iter()
                    .map(|c| crate::ir::nested_name("handler_clause", &c.body.span)),
            );
        for name in nested {
            if let Some(g) = program.functions.get(&name) {
                graph_calls(world, program, g, depth, false, env, vars, out, owners);
            }
        }
    }
}
/// `body`'s locals and, for each alias of an `Op::Handle` directly in it,
/// the alias name with the type of the local it stands for: the locals a
/// call in the handler's nested graphs resolves its `inout` places against.
fn nested_alias_locals(body: &crate::ir::FunctionIr) -> BTreeMap<String, Type> {
    let mut locals = body.locals.clone();
    for inst in body.blocks.iter().flat_map(|b| &b.instructions) {
        if let crate::ir::Op::Handle { aliases, .. } = &inst.op {
            for (name, local) in aliases {
                if let Some(ty) = body.locals.get(local) {
                    locals.entry(name.clone()).or_insert_with(|| ty.clone());
                }
            }
        }
    }
    locals
}
/// The calls of nested graph `f`: each `Op::Call` and resolved `Op::Indirect`
/// in block and instruction order, after an inlined call the calls of the
/// graph it inlines (`inline_calls`), and at each `Op::Handle` its nested
/// graphs' calls (`handle_calls`). `inlined` is whether `f` is an inlined
/// callee's graph, whose function-value parameters `env` binds.
#[allow(clippy::too_many_arguments)]
fn graph_calls<'a>(
    world: &World,
    program: &'a crate::ir::Program,
    f: &'a crate::ir::FunctionIr,
    depth: usize,
    inlined: bool,
    env: &FunctionEnv,
    vars: &TypeVars,
    out: &mut Vec<CallSite<'a>>,
    owners: &mut NestedOwners<'a>,
) {
    for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
        if let Some(site) = call_site(world, program, f, env, inst) {
            owners.insert(
                std::ptr::from_ref(inst),
                NestedOwner {
                    locals: &f.locals,
                    inlined,
                    vars: vars.clone(),
                },
            );
            let closure = site
                .target
                .as_deref()
                .filter(|t| t.starts_with(CLOSURE_GRAPH_PREFIX))
                .and_then(|t| program.functions.get(t));
            let captures = site.captures.clone();
            out.push(site);
            inline_calls(world, program, f, inst, depth, env, vars, out, owners);
            // An indirect call of a closure literal expands the closure's
            // graph, which binds the functions its captures were bound to
            // (`closure_call_word`'s graph).
            if let Some(g) = closure
                && depth < MAX_INLINE_DEPTH
            {
                graph_calls(
                    world,
                    program,
                    g,
                    depth + 1,
                    true,
                    &captures,
                    vars,
                    out,
                    owners,
                );
            }
        } else {
            handle_calls(world, program, inst, depth, env, vars, out, owners);
        }
    }
}
/// The locals and `in` parameters of `f` kept in Cranelift SSA variables
/// instead of stack home slots (`#1023`, `#1330`, `#1509`).
pub fn register_locals(
    world: &World,
    f: &crate::ir::FunctionIr,
    generics: &BTreeMap<String, Type>,
    nested: bool,
) -> BTreeSet<String> {
    use crate::ir::Op;
    let mut memory = BTreeSet::new();
    let place_roots = |args: &[crate::ir::Argument], memory: &mut BTreeSet<String>| {
        for a in args {
            if let Some(p) = &a.place {
                memory.insert(p.root.clone());
            }
        }
    };
    // Loop-weighted counts: `in` loans to real impure calls, and every
    // other read or write of each name.
    let cyclic = aggregates::cyclic_blocks(f);
    let weight = |b: usize| {
        if cyclic.contains(&b) {
            aggregates::LOOP_WEIGHT
        } else {
            1
        }
    };
    let mut lent_in: BTreeMap<String, usize> = BTreeMap::new();
    let mut touched: BTreeMap<String, usize> = BTreeMap::new();
    for (b, inst) in f
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(b, block)| block.instructions.iter().map(move |i| (b, i)))
    {
        match &inst.op {
            Op::Read { root, .. } => *touched.entry(root.clone()).or_default() += weight(b),
            Op::Write { place, .. } => {
                *touched
                    .entry(place.split('.').next().unwrap_or(place).to_owned())
                    .or_default() += weight(b)
            }
            _ => {}
        }
        match &inst.op {
            Op::Call { callee, args, .. } => {
                let g = world.functions.get(callee);
                let pure =
                    g.is_some_and(|g| g.effects.instances.is_empty() && g.effects.tail.is_none());
                // A specialized callee (a `with_ref`-style method with a
                // lent callback, or an effectful one) is inlined here, and
                // binds each `in` scalar argument as a value: nothing is
                // written through it and there is no call to keep it across
                // (#1278). That covers the key and the names a lent closure
                // borrows (§4.2), which the call takes as `in` arguments. A
                // handler that could change such a name while the call runs
                // is a `handle` in this graph or an enclosing one, and every
                // name in scope there keeps its home (below). Other impure
                // calls keep homes for the places they lend `inout` or
                // `sink`; their `in` places follow a cost rule
                // (`keeps_in_home`, #1330).
                let inlined = g.is_some_and(|g| specialized_function(world, g));
                if !pure {
                    for a in args {
                        let Some(p) = &a.place else {
                            continue;
                        };
                        if a.pass != Pass::In {
                            memory.insert(p.root.clone());
                        } else if !inlined {
                            // A real impure call takes an `in` scalar as a
                            // value, so the home is a cost question only
                            // (#1330): decided below.
                            *lent_in.entry(p.root.clone()).or_default() += weight(b);
                        }
                    }
                }
            }
            // Sequence and `Box` operations take their operands as values.
            Op::Indirect { args, .. } | Op::Tiled { args, .. } => place_roots(args, &mut memory),
            // A closure literal copies each name it captures into its own
            // slot when it is made (`closure_tag`), or for a lent aggregate
            // stores the address the name already holds, and its body never
            // writes the caller's names (#1278). Its `aliases` list every
            // name in scope, not just the ones it uses. So only what it
            // moves needs a home.
            Op::Closure { moves, .. } => {
                memory.extend(moves.iter().map(|p| p.root.clone()));
            }
            Op::Handle {
                expr,
                aliases,
                moves,
                ..
            } => {
                memory.extend(crate::check::free_names(expr));
                memory.extend(aliases.keys().cloned());
                memory.extend(aliases.values().cloned());
                memory.extend(moves.iter().map(|p| p.root.clone()));
            }
            _ => {}
        }
    }
    // A name lent `in` to real impure calls keeps its home by the cost
    // rule of `keeps_in_home` (#1330). Each loan comes with a read of its
    // own, which the count of other uses leaves out.
    for (n, loans) in lent_in {
        let others = touched.get(&n).copied().unwrap_or(0).saturating_sub(loans);
        if keeps_in_home(others, loans) {
            memory.insert(n);
        }
    }
    f.locals
        .iter()
        .filter(|(n, t)| {
            let t = crate::numeric::default_type(&substitute(t, generics));
            !memory.contains(*n)
                && matches!(&t, Type::Named(name, args) if args.is_empty()
                    && (crate::numeric::is_integer_name(name)
                        || matches!(name.as_str(), "f32" | "f64" | "bool")))
        })
        .map(|(n, _)| n.clone())
        .chain(in_param_registers(world, f, generics, nested))
        .collect()
}
/// Whether a scalar lent `in` to real impure calls keeps its home slot
/// (#1330), from loop-weighted counts of those loans (`loans`) and of its
/// other reads and writes (`others`).
///
/// A real call takes an `in` scalar as a value, so the slot only decides
/// where the name lives between uses. Lent outside loops, or only ever
/// passed to calls, the name is cheaper in a register: the slot costs a
/// store when it is bound and a load for each loan (Aegis `snp`, `tdx` and
/// `sgx` 5-8% fewer instructions, Grammar 5-11%). A name lent inside a loop
/// that the loop also computes with stays live in a register across every
/// call of the loop, and with several of them Cranelift's register
/// allocator spills in the loop instead (Aegis `policy` +0.9%, Silicon
/// `dtb-parse` +0.3% when every home was dropped), so such a name keeps its
/// home.
fn keeps_in_home(others: usize, loans: usize) -> bool {
    loans >= aggregates::LOOP_WEIGHT && others > 0
}
/// The `in` parameters of `f` whose word (a sequence, string or other
/// handle; aggregates already arrive as pointers) can stay in the incoming
/// argument register instead of a home slot (port speed lane 3, #1023).
///
/// An `in` parameter is a shared borrow for the whole call: the checker
/// rejects every write to it and every `inout` or `sink` use of it, and
/// while the caller lends it as `in` no other path may change it either. So
/// the word read at entry is the word at every later read, and a use that
/// needs an address gets a scratch copy ([`Codegen::address`]), which is
/// never written. A name that the body rebinds, writes, moves or lends
/// mutably, or that a handler captures, keeps its slot, and so does every
/// parameter of a function that calls.
///
/// A graph inlined by a specialized call (`nested`) has no incoming
/// argument registers: its parameters are values of the caller's code, so
/// the calling rule does not apply to them. A function-typed parameter (a
/// lent callback, §4.2) is one tag word; a call through it reads the tag
/// (its `Sink` read does not change it), and keeping it in a register keeps
/// the closure target its value carries (#1278).
fn in_param_registers<'a>(
    world: &'a World,
    f: &'a crate::ir::FunctionIr,
    generics: &'a BTreeMap<String, Type>,
    nested: bool,
) -> impl Iterator<Item = String> + 'a {
    use crate::ir::Op;
    let mut kept = BTreeSet::new();
    let lent = |args: &[crate::ir::Argument], kept: &mut BTreeSet<String>| {
        for a in args {
            if a.pass != Pass::In
                && let Some(p) = &a.place
            {
                kept.insert(p.root.clone());
            }
        }
    };
    let callback = |name: &str| {
        f.params.iter().any(|p| {
            p.name == name
                && matches!(
                    crate::numeric::default_type(&substitute(&p.ty, generics)),
                    Type::Function { .. }
                )
        })
    };
    for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
        match &inst.op {
            Op::Write { place, .. } => {
                kept.insert(place.split('.').next().unwrap_or(place).to_owned());
            }
            Op::Bind { pattern, .. } => bound_names(pattern, &mut kept),
            Op::Read {
                root, pass, path, ..
            } if *pass != Pass::In && !(path.is_empty() && callback(root)) => {
                kept.insert(root.clone());
            }
            Op::Call { args, .. }
            | Op::Indirect { args, .. }
            | Op::Tiled { args, .. }
            | Op::Fip { args, .. }
            | Op::Seq { args, .. } => lent(args, &mut kept),
            // See `register_locals`: a closure copies what it captures.
            Op::Closure { moves, .. } => kept.extend(moves.iter().map(|p| p.root.clone())),
            Op::Handle {
                expr,
                aliases,
                moves,
                ..
            } => {
                kept.extend(crate::check::free_names(expr));
                kept.extend(aliases.keys().cloned());
                kept.extend(aliases.values().cloned());
                kept.extend(moves.iter().map(|p| p.root.clone()));
            }
            _ => {}
        }
    }
    // Only in a function that calls nothing: across a call the incoming
    // word would need a callee-saved register (saved and restored around
    // the whole body) or a spill, which costs more than the home slot's
    // store and reloads (Quarry's planner ran 0.07% more instructions).
    if !nested
        && f.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| crate::bounds_hoist::calls_out(&i.op))
    {
        kept.extend(f.params.iter().map(|p| p.name.clone()));
    }
    f.params.iter().filter_map(move |p| {
        let ty = crate::numeric::default_type(&substitute(&p.ty, generics));
        (p.pass == Pass::In
            && !kept.contains(&p.name)
            && f.locals.contains_key(&p.name)
            && Layout::of(world, &ty).is_ok_and(|l| !l.aggregate()))
        .then(|| p.name.clone())
    })
}
fn bound_names(p: &Pattern, out: &mut BTreeSet<String>) {
    match &p.kind {
        PatternKind::Bind(n) => {
            out.insert(n.clone());
        }
        PatternKind::Tuple(ps) => ps.iter().for_each(|p| bound_names(p, out)),
        PatternKind::Constructor { fields, .. } => {
            fields.iter().for_each(|(_, p)| bound_names(p, out))
        }
        PatternKind::Wild | PatternKind::Literal(_) | PatternKind::Range { .. } => {}
    }
}
fn fail_only(world: &World, f: &Function) -> bool {
    f.effects.tail.is_none()
        && f.effects.instances.iter().any(|e| e.name == "Fail")
        && f.effects.instances.iter().all(|e| {
            (e.name == "Fail" && e.label.is_none() && e.args.len() == 1)
                || ((crate::capability_effects::is_capability_effect(&e.name)
                    || crate::ffi_lowering::is_foreign_effect(&e.name))
                    && e.label.is_none()
                    && e.args.is_empty())
        })
        && !contains_function(world, &f.result)
        && !f.params.iter().any(|p| contains_function(world, &p.ty))
}
/// Whether `f`'s row is `Fail` beside capability effects that take
/// arguments (`Isa[Avx2]`): [`fail_only`] refuses it (its capability
/// instances must have none), so the Rust walk inlines the callee
/// ([`specialized_function`], `call_function_into`) and the body hook has a
/// callee word of its own for it
/// ([`crate::codegen_swap::body::INLINE_CALL`], #5108).
fn inline_fail_row(world: &World, f: &Function) -> bool {
    f.effects.tail.is_none()
        && f.effects.instances.iter().any(|e| e.name == "Fail")
        && f.effects
            .instances
            .iter()
            .any(|e| crate::capability_effects::is_capability_effect(&e.name) && !e.args.is_empty())
        && f.effects.instances.iter().all(|e| {
            (e.name == "Fail" && e.label.is_none() && e.args.len() == 1)
                || ((crate::capability_effects::is_capability_effect(&e.name)
                    || crate::ffi_lowering::is_foreign_effect(&e.name))
                    && e.label.is_none())
        })
        && !contains_function(world, &f.result)
        && !f.params.iter().any(|p| contains_function(world, &p.ty))
}
/// Whether `f` is a function with no effects that takes a function value (a
/// generic one at its instance, `inline_instance_vars`):
/// [`specialized_function`] expands a call to it in its caller, binding the
/// parameter to a tag, so the body hook lists its calls as it does an
/// [`inline_fail_row`] callee's (#5717).
fn inline_function_param(world: &World, f: &Function) -> bool {
    let returns_function = matches!(f.result, Type::Function { .. });
    f.effects.instances.is_empty()
        && (f.effects.tail.is_none() || crate::atomics::is_worker_loop(world, &f.name))
        && (returns_function
            || f.params
                .iter()
                .any(|p| matches!(p.ty, Type::Function { .. })))
        && (returns_function || !contains_function(world, &f.result))
}
/// Whether the Rust walk expands a call to `f` in its caller in a shape the
/// body hook plans (`INLINE_CALL`, #5717).
fn inline_expanded(world: &World, f: &Function) -> bool {
    inline_fail_row(world, f) || inline_function_param(world, f)
}
/// The `Fail` instances of a `fail_only` row, in row order: failure-record
/// tag `k + 1` is the `k`-th of them.
fn fail_instances(f: &Function) -> impl Iterator<Item = &Effect> {
    f.effects.instances.iter().filter(|e| e.name == "Fail")
}
/// Whether `f` uses the capability-passing ABI: a `fail_only` row that also
/// names a capability effect.
fn capability_abi(world: &World, f: &Function) -> bool {
    fail_only(world, f)
        && f.effects
            .instances
            .iter()
            .any(|e| crate::capability_effects::is_capability_effect(&e.name))
}
/// Version of the capability-passing ABI. Objects with at least one such
/// function carry a local data symbol [`CAPABILITY_ABI_SYMBOL`] whose bytes
/// are this string, a newline, and the symbols compiled with it, one per
/// line; objects without one are unchanged.
/// The refusal of a resumption with work after it, inside a loop of its
/// handled body. Each inlined handler clause resumes by jumping back into
/// the handled body; a clause that ends in its resumption (`op(v, k) =>
/// k(..)`) needs nothing after it returns, so its operation may run any
/// number of times from a loop. A clause with work after `k(..)` keeps that
/// work in one frame per operation site, which a nested resumption from a
/// later loop iteration would overwrite, so it is refused there instead of
/// returning to the wrong point.
pub const LOOP_RESUME_REFUSAL: &str = "native handlers: an operation performed inside a loop of its handled body needs a clause that resumes in tail position (`op(v, k) => k(..)`); this clause has work after its resumption";
/// The capability identity prefix of a `fail_only` frame's failure exits:
/// `FAIL_EXIT` then the index of the `Fail` instance in its row.
const FAIL_EXIT: &str = "native-fail-exit:";
pub const CAPABILITY_ABI: &str = "vesper.native.capability-abi/1";
pub const CAPABILITY_ABI_SYMBOL: &str = "__vesper_capability_abi";
/// Instance keys of `entry`'s program compiled with the capability-passing
/// ABI (empty for programs without `[Capability, Fail[E]]` rows).
pub fn capability_abi_functions(world: &World, entry: &str) -> Result<Vec<String>, String> {
    let mut out = Vec::new();
    for (key, (name, vars)) in instances(world, entry)? {
        if capability_abi(world, &concrete(world, &name, &vars)?) {
            out.push(key);
        }
    }
    Ok(out)
}
/// Bytes of a failure record: an instance tag followed by the error payload.
fn fail_record_size(world: &World, f: &Function) -> Result<u32, String> {
    let mut payload = 8;
    for e in fail_instances(f) {
        payload = payload.max(Layout::of(world, &e.args[0])?.size);
    }
    Ok(8 + payload.div_ceil(8) * 8)
}
/// How one instance is called, beyond the default ABI ([`NativeAbi`]).
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct FnAbi {
    /// Register-status Fail ABI: the failure status is the last return value.
    pub status: bool,
    /// Register-result ABI: the aggregate result is returned as this many
    /// `i64` words (1 or 2) instead of through a leading result pointer.
    pub result_words: Option<u32>,
}
/// The internal calling conventions of one compilation (Stage 1 perf lane
/// 5, #935). Only optimized builds use them (a native-only change behind
/// `optimize`, so the Stage 1 corpus, built unoptimized, keeps its Cranelift
/// artifacts), and never for boundary symbols: `is_boundary` names the entry
/// or the library exports, which foreign callers reach with the documented
/// export ABI.
///
/// * Register status: a `fail_only` function returns its failure status as
///   a last `i64` value, 0 for success and `k` when it raised the `k`-th
///   `Fail` of its row. The hidden pointer it takes is caller storage for
///   the error payload only (at the same offset as in a failure record), so
///   a successful call stores nothing: the caller neither zeroes a record
///   before the call nor loads a tag after it, and tests the returned
///   register instead. Capability-ABI functions ([`CAPABILITY_ABI`]) keep
///   their documented record.
/// * Register result: a function that does not fail and returns a copy
///   aggregate of at most two words (a small `Result` or `Option`, a pair)
///   returns its words in registers. The caller receives them into
///   uninitialized stack storage instead of zeroing a result buffer for the
///   callee to fill. Two `i64` returns fit the return registers of every
///   calling convention Cranelift targets here (`rax`/`rdx`, `x0`/`x1`).
#[derive(Default)]
struct NativeAbi {
    functions: BTreeMap<String, FnAbi>,
    worker: Option<fission::WorkerPlan>,
    /// Whether the internal conventions apply (optimized builds).
    optimize: bool,
}
impl NativeAbi {
    /// The final argument of a Pulse root is its exclusive shard cell.
    /// Internal calls retain their normal calling conventions.
    fn add_worker_cell(&self, key: &str, sig: &mut ir::Signature) -> bool {
        if self.worker.as_ref().is_some_and(|plan| plan.entry == key) {
            sig.params.push(AbiParam::new(types::I64));
            true
        } else {
            false
        }
    }
    fn plan(
        world: &World,
        instances: &InstanceMap,
        optimize: bool,
        is_boundary: impl Fn(&str) -> bool,
    ) -> Result<Self, String> {
        let mut functions = BTreeMap::new();
        if !optimize {
            return Ok(Self {
                functions,
                worker: None,
                optimize,
            });
        }
        for (key, (name, vars)) in instances {
            if is_boundary(key) {
                continue;
            }
            let f = concrete(world, name, vars)?;
            let abi = Self::internal(world, &f)?;
            if abi != FnAbi::default() {
                functions.insert(key.clone(), abi);
            }
        }
        Ok(Self {
            functions,
            worker: None,
            optimize,
        })
    }
    /// The internal convention of a non-boundary function `f`.
    fn internal(world: &World, f: &Function) -> Result<FnAbi, String> {
        let mut abi = FnAbi::default();
        if fail_only(world, f) && !capability_abi(world, f) {
            abi.status = true;
        } else if f.effects.instances.is_empty() && f.effects.tail.is_none() {
            abi.result_words = register_result_words(world, f)?;
        }
        Ok(abi)
    }
    /// The convention of a vtable slot whose stub is `f`: the one every
    /// non-boundary method instance of that signature uses.
    fn slot(&self, world: &World, f: &Function) -> Result<FnAbi, String> {
        if self.optimize {
            Self::internal(world, f)
        } else {
            Ok(FnAbi::default())
        }
    }
    fn of(&self, key: &str) -> FnAbi {
        self.functions.get(key).copied().unwrap_or_default()
    }
}
/// Words of `f`'s result when it can be returned in registers: an aggregate
/// of one or two words that holds no function value and is not built in a
/// caller-provided `Box` slot.
fn register_result_words(world: &World, f: &Function) -> Result<Option<u32>, String> {
    let layout = Layout::of(world, &f.result)?;
    if !layout.aggregate()
        || layout.size == 0
        || layout.size > 16
        || contains_function(world, &f.result)
        || crate::fip::uses_caller_slot(world, f)
        || f.fip
    {
        return Ok(None);
    }
    Ok(Some(layout.size.div_ceil(8)))
}
/// No internal conventions: every function keeps the default ABI.
static DEFAULT_ABI: std::sync::LazyLock<NativeAbi> = std::sync::LazyLock::new(NativeAbi::default);
type InstanceMap = BTreeMap<String, (String, BTreeMap<String, Type>)>;
/// How many function instances native code for `entry` compiles: the
/// number the old fixed cap counted against (#1246).
pub fn instance_count(world: &World, entry: &str) -> Result<usize, String> {
    Ok(instances(world, entry)?.len())
}
fn instances(world: &World, entry: &str) -> Result<InstanceMap, String> {
    instances_for_entry(world, entry, false)
}
fn trace_host_direct(world: &World, f: &Function) -> bool {
    crate::trace_effects::active(world)
        && f.effects.tail.is_none()
        && !contains_function(world, &f.result)
        && f.params.iter().all(|p| !contains_function(world, &p.ty))
        && f.effects.instances.iter().all(|e| {
            crate::capability_effects::is_capability_effect(&e.name)
                || (e.name == crate::trace_effects::TRACE && e.label.is_none() && e.args.is_empty())
        })
}
/// Turns an entry compile's first lowering into the program the walk
/// defines its instances from: bit builtins and wide tuples lowered, then
/// optimized and inlined (`optimize`) or fip reuse slots assigned, `Box`
/// drops elaborated and, optimized, loop invariants hoisted. Answers which
/// functions the inliner copied into each graph.
fn prepare_walk_program(
    world: &World,
    entry: &str,
    instances: &InstanceMap,
    optimize: bool,
    program: &mut crate::ir::Program,
    certified: bool,
) -> Result<BTreeMap<String, BTreeSet<String>>, String> {
    let mut changed = BTreeSet::new();
    for (name, body) in &mut program.functions {
        let lowered = crate::integer_widths::lower_function_bit_calls(world, body);
        let refined = wide_native::refine_function(body);
        if certified && (lowered || refined) {
            changed.insert(name.clone());
        }
    }
    let mut inlined_into = BTreeMap::new();
    if optimize {
        // Only the graphs this entry reaches are optimized and inlined
        // into, and only they size the budget: the inliner's program and
        // per-callee budgets are shared, and a dependency's unreached
        // functions spent them first (an unused `@vesper/fmt` halved
        // `@vesper/verify` discovery's speed, #2167).
        let unreached = set_aside_unreached(world, program, entry, instances);
        let optimized = crate::ir_swap::optimize_after_preparation(
            world,
            program,
            certified.then_some(&changed),
        );
        if optimized.is_ok() {
            // Executable objects inline too (#959). The decision depends
            // only on the world, never on the observer or instrument hooks,
            // so a verified build stays byte-identical to the plain one and
            // the verifiers check the code that ships.
            let budget = crate::ir_inline::Budget::for_program(world, program);
            inlined_into = crate::ir_swap::inline(world, program, &budget).inlined_into;
        }
        program.functions.extend(unreached);
        optimized?;
    } else {
        crate::ir_opt::fip_reuse_pass(world, program)?;
    }
    crate::fip::elaborate_non_fip_drops(world, program);
    if optimize {
        // Native only, never the verified backend (Stage 1 perf lane 3).
        crate::ir_swap::hoist(program);
    }
    Ok(inlined_into)
}
/// The program the walk defines a (non-trace) entry compile's instances
/// from ([`prepare_walk_program`] of the first lowering): the graphs whose
/// fip side tables [`BodyGate::graph`] reads (#2661).
pub fn entry_walk_program(
    world: &World,
    entry: &str,
    optimize: bool,
) -> Result<crate::ir::Program, String> {
    let instances = instances_for_entry(world, entry, false)?;
    let mut program = crate::ir_swap::lower(world);
    prepare_walk_program(world, entry, &instances, optimize, &mut program, false)?;
    Ok(program)
}
/// Moves out of `program` the graphs that `entry` and its `instances`
/// never reach, so that optimizing and inlining see only the code this
/// entry emits. A graph is reached through a call, a function value, a
/// drop the backend emits, or a closure or handler graph nested in it.
/// The caller puts them back afterwards.
fn set_aside_unreached(
    world: &World,
    program: &mut crate::ir::Program,
    entry: &str,
    instances: &InstanceMap,
) -> BTreeMap<String, crate::ir::FunctionIr> {
    use crate::ir::Op;
    let drops = crate::ffi_lowering::drops::DropCallees::new(program);
    let mut reached = BTreeSet::new();
    let mut todo: Vec<String> = std::iter::once(entry.to_string())
        .chain(instances.values().map(|(name, _)| name.clone()))
        .collect();
    while let Some(name) = todo.pop() {
        let Some(f) = program.functions.get(&name) else {
            continue;
        };
        if !reached.insert(name.clone()) {
            continue;
        }
        todo.extend(drops.of(world, &name));
        for i in f.blocks.iter().flat_map(|b| &b.instructions) {
            match &i.op {
                Op::Call { callee, .. } => todo.push(callee.clone()),
                Op::Read { root, .. } => todo.push(root.clone()),
                Op::Exit { owner, .. } => todo.push(owner.clone()),
                Op::Closure { expr, .. } => {
                    if let ExprKind::Closure { body, .. } = &expr.kind {
                        todo.push(crate::ir::nested_name("closure", &body.span));
                    }
                }
                Op::Handle { expr, .. } => {
                    if let ExprKind::Handle { body, ret, ops, .. } = &expr.kind {
                        todo.push(crate::ir::nested_name("handler_body", &body.span));
                        todo.push(crate::ir::nested_name("handler_clause", &ret.body.span));
                        for op in ops {
                            todo.push(crate::ir::nested_name("handler_clause", &op.body.span));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    let names: Vec<String> = program
        .functions
        .keys()
        .filter(|n| !reached.contains(*n))
        .cloned()
        .collect();
    names
        .into_iter()
        .filter_map(|n| program.functions.remove_entry(&n))
        .collect()
}
fn instances_for_entry(
    world: &World,
    entry: &str,
    include_entry: bool,
) -> Result<InstanceMap, String> {
    instances_for_roots(world, &[entry], include_entry)
}
/// The instances every root in `roots` reaches, from one lowering of the
/// world and one walk ([`instances_for_entry`] per root lowered the whole
/// world once per export, quadratic in a library's size, #1246).
pub(crate) fn instances_for_roots(
    world: &World,
    roots: &[&str],
    include_entry: bool,
) -> Result<InstanceMap, String> {
    let program = crate::ir_swap::lower(world);
    let references = program
        .functions
        .values()
        .flat_map(|f| {
            f.blocks
                .iter()
                .flat_map(|b| &b.instructions)
                .filter_map(|i| {
                    if let crate::ir::Op::Read { root, .. } = &i.op
                        && world.functions.contains_key(root)
                        && !f.locals.contains_key(root)
                    {
                        return Some((i.span.start, i.span.end, root.clone()));
                    }
                    None
                })
        })
        .collect::<BTreeSet<_>>();
    let drops = crate::ffi_lowering::drops::DropCallees::new(&program);
    let mut todo: Vec<(String, BTreeMap<String, Type>, Option<String>)> = roots
        .iter()
        .rev()
        .map(|root| (root.to_string(), BTreeMap::new(), None))
        .collect();
    // Instance key -> (the instance that first reached it, its function),
    // to report a polymorphic-recursion cycle.
    let mut seen: BTreeMap<String, (Option<String>, String)> = BTreeMap::new();
    let mut result = BTreeMap::new();
    while let Some((name, vars, parent)) = todo.pop() {
        let key = instance_key(&name, &vars);
        if seen.contains_key(&key) {
            continue;
        }
        if instance_type_size(&vars) > MAX_NATIVE_INSTANCE_TYPE_SIZE {
            return Err(polymorphic_recursion_error(&name, parent.as_deref(), &seen));
        }
        seen.insert(key.clone(), (parent, name.clone()));
        let from = key.clone();
        let mut todo = |callee: String, vars: BTreeMap<String, Type>| {
            todo.push((callee, vars, Some(from.clone())));
        };
        let f = concrete(world, &name, &vars)?;
        if (include_entry && (roots.contains(&key.as_str()) || trace_host_direct(world, &f)))
            || !specialized_function(world, &f)
            || !function_arguments(&vars).is_empty()
        {
            result.insert(key, (name.clone(), vars.clone()));
        }
        // Handle drops (§16.3) are calls the source body never names.
        for callee in drops.of(world, &name) {
            todo(callee, BTreeMap::new());
        }
        if let Some(body) = &f.body {
            visit(body, &mut |e| {
                if let Some(steps) = world
                    .fission
                    .slices
                    .get(&crate::check::fission::site(&e.span))
                {
                    for step in steps {
                        if !step.escrow.is_empty()
                            && world.functions[&step.function].generics.is_empty()
                        {
                            todo(step.function.clone(), BTreeMap::new());
                        }
                    }
                }
                if let ExprKind::Name(n) = &e.kind
                    && references.contains(&(e.span.start, e.span.end, n.clone()))
                    && world.functions[n].generics.is_empty()
                {
                    todo(n.clone(), BTreeMap::new());
                }
                if let ExprKind::Call { callee, .. } = &e.kind {
                    let target = match &callee.kind {
                        ExprKind::Name(n)
                            if world.functions.contains_key(n)
                                && !world
                                    .types
                                    .contains_key(&(callee.span.start, callee.span.end)) =>
                        {
                            Some(n.clone())
                        }
                        ExprKind::Field(base, method) => world
                            .types
                            .get(&(base.span.start, base.span.end))
                            .map(|t| format!("{}::{method}", substitute(t, &vars).name()))
                            .filter(|n| world.functions.contains_key(n)),
                        _ => None,
                    };
                    // A boxed object (§7.3) needs its vtable's methods.
                    if let ExprKind::Call { args, .. } = &e.kind
                        && matches!(&callee.kind, ExprKind::Name(n) if n == crate::fip::BOX_NEW)
                        && let Some(ty) = world.types.get(&(e.span.start, e.span.end))
                        && let Some(object) = crate::dyn_trait::boxed_object(&substitute(ty, &vars))
                        && let Some(arg) = args.first()
                        && let Some(actual) =
                            world.types.get(&(arg.expr.span.start, arg.expr.span.end))
                        && let Some(vtable) =
                            world.dyn_objects.vtable(object, &substitute(actual, &vars))
                    {
                        for (method, vars) in vtable.methods.clone() {
                            todo(method, vars);
                        }
                    }
                    if let Some(name) = target {
                        let mut instance = call_vars(world, e, &vars);
                        if let ExprKind::Call { args, .. } = &e.kind
                            && let Some(callee) = world.functions.get(&name)
                            && function_value_instance(world, callee)
                        {
                            let mut bound = BTreeMap::new();
                            for (p, a) in callee.params.iter().zip(args) {
                                if !matches!(p.ty, Type::Function { .. }) {
                                    continue;
                                }
                                match &a.expr.kind {
                                    ExprKind::Name(n)
                                        if references.contains(&(
                                            a.expr.span.start,
                                            a.expr.span.end,
                                            n.clone(),
                                        )) && world.functions[n].generics.is_empty() =>
                                    {
                                        bound.insert(
                                            format!("{FN_ARG}{}", p.name),
                                            Type::Named(n.clone(), vec![]),
                                        );
                                    }
                                    _ => {
                                        bound.clear();
                                        break;
                                    }
                                }
                            }
                            instance.extend(bound);
                        }
                        // A `dyn` argument needs its vtable's methods; the
                        // `dyn` function has one instance, its `dyn`
                        // parameters erased to their object types.
                        for (_, vtable) in world.dyn_objects.coercions(&name, &instance) {
                            for (method, vars) in
                                vtable.map(|v| v.methods.clone()).unwrap_or_default()
                            {
                                todo(method, vars);
                            }
                        }
                        let instance = world.dyn_objects.erase(&name, &instance);
                        if world.dyn_objects.stubs.contains_key(&name) {
                            // A vtable stub is called through its slot.
                            return;
                        }
                        todo(name, instance);
                    }
                }
            });
        }
    }
    Ok(result)
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntryEffects<'a> {
    Pulse(&'a fission::WorkerPlan),
    Handled,
    HostIsa(crate::vector::Profile),
    FailOnly,
    CapabilityOrFail,
    TraceHost,
}
fn compile<M: Module>(
    m: &mut M,
    input: crate::check::IrInput<'_>,
    entry: &str,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
) -> Result<(BTreeMap<String, FuncId>, String), String> {
    compile_entry(
        m,
        input,
        entry,
        optimize,
        observer,
        instrument,
        options,
        EntryEffects::Handled,
        DefinitionLinkage::Object,
        &BTreeMap::new(),
    )
}
fn compile_jit<M: Module>(
    m: &mut M,
    world: &World,
    entry: &str,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
) -> Result<(BTreeMap<String, FuncId>, String), String> {
    compile_entry(
        m,
        crate::check::IrInput::from_world(world),
        entry,
        optimize,
        observer,
        instrument,
        options,
        EntryEffects::Handled,
        DefinitionLinkage::Jit,
        &BTreeMap::new(),
    )
}
/// [`compile`]; `entry_effects` controls whether an entry may leave `Fail`
/// (`FailOnly`, lane 27), closed built-in capability effects or `Fail`
/// (`CapabilityOrFail`, for offline verification and WCSD stack measurement),
/// or the built-in Beacon `Trace` effect (`TraceHost`) unhandled at the entry
/// boundary.
#[allow(clippy::too_many_arguments)]
fn compile_entry<M: Module>(
    m: &mut M,
    input: crate::check::IrInput<'_>,
    entry: &str,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
    entry_effects: EntryEffects,
    linkage: DefinitionLinkage,
    imports: &BTreeMap<String, String>,
) -> Result<(BTreeMap<String, FuncId>, String), String> {
    compile_entry_with_templates(
        m,
        input,
        entry,
        optimize,
        observer,
        instrument,
        options,
        entry_effects,
        linkage,
        imports,
        None,
    )
}

#[allow(clippy::too_many_arguments)]
fn compile_entry_with_templates<M: Module>(
    m: &mut M,
    input: crate::check::IrInput<'_>,
    entry: &str,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
    entry_effects: EntryEffects,
    linkage: DefinitionLinkage,
    imports: &BTreeMap<String, String>,
    templates: Option<&crate::packages::script::NativeTemplates>,
) -> Result<(BTreeMap<String, FuncId>, String), String> {
    let world = input.world();
    // One encode-once swap input per compilation (SH4 lane 2, #1276).
    let _inputs = crate::swap_input::open(world);
    let entry_fn = world.functions.get(entry).ok_or("unknown entry")?;
    world.contracts.check_entry(entry)?;
    // Only the host dispatcher grants this capability. Check the actual
    // JIT flags as well as the profile named by the checked entry.
    let isa_ok = matches!(entry_effects, EntryEffects::HostIsa(p)
        if (crate::vector::isa_enabled(m.isa(), p) || (p.is_scalable() && crate::vector::host_enabled(p)))
            && entry_fn.effects.tail.is_none()
            && matches!(entry_fn.effects.instances.as_slice(), [effect] if crate::vector::profile_of(effect) == Some(p)));
    // Foreign capabilities are granted by the package's `.vsys` import.
    let trace_ok = entry_effects == EntryEffects::TraceHost
        && crate::trace_effects::active(world)
        && entry_fn.effects.tail.is_none()
        && entry_fn.effects.instances.iter().any(|e| {
            e.name == crate::trace_effects::TRACE && e.label.is_none() && e.args.is_empty()
        })
        && entry_fn.effects.instances.iter().all(|e| {
            crate::ffi_lowering::is_foreign_effect(&e.name)
                || (e.name == crate::trace_effects::TRACE && e.label.is_none() && e.args.is_empty())
        });
    if (entry_fn.effects.instances.iter().any(|e| {
        !crate::ffi_lowering::is_foreign_effect(&e.name) && !crate::check::fission::is_grade(e)
    }) || entry_fn.effects.tail.is_some())
        && !((entry_effects == EntryEffects::FailOnly
            || entry_effects == EntryEffects::CapabilityOrFail)
            && fail_only(world, entry_fn))
        && !(entry_effects == EntryEffects::CapabilityOrFail
            && entry_fn.effects.tail.is_none()
            && capability_only(entry_fn))
        && !trace_ok
        && !isa_ok
    {
        return Err("native entry must handle all effects".into());
    }
    if contains_function(world, &entry_fn.result)
        || entry_fn
            .params
            .iter()
            .any(|p| contains_function(world, &p.ty))
    {
        return Err("native entry cannot expose specialized closure values; invoke them within the entry function".into());
    }
    // The `entry_plans` swap hook (#1509 parts 3b, 4a, 4b and 5) answers,
    // from the first lowering, the instances, their entry-block plans and
    // their internal conventions, trace hosts included. Without the hook,
    // discovery comes first as before.
    let hook = crate::codegen_swap::installed()
        .entry_plans
        .filter(|_| imports.is_empty() && templates.is_none() && world.fission.slices.is_empty());
    let (mut instances, mut program, mut certified, plans) = match hook {
        Some(hook) => {
            let (program, certified) = crate::ir_swap::lower_input(input);
            let plans = hook(world, &program, entry, optimize, trace_ok);
            let instances = match plans.as_ref().filter(|p| !p.instances.is_empty()) {
                Some(p) => p.instances.clone(),
                None => instances_for_entry(world, entry, trace_ok)?,
            };
            (instances, program, certified, plans)
        }
        None => {
            let instances = instances_for_entry(world, entry, trace_ok)?;
            let (program, certified) = crate::ir_swap::lower_input(input);
            (instances, program, certified, None)
        }
    };
    if let Some(templates) = templates {
        templates.install(world, &mut program)?;
        certified = false;
    }
    let inlined_into =
        prepare_walk_program(world, entry, &instances, optimize, &mut program, certified)?;
    // The hook's conventions stand in for `NativeAbi::plan` when it planned
    // exactly the instances Rust discovered.
    let mut abi = match &plans {
        Some(p) if p.frames.keys().eq(instances.keys()) => NativeAbi {
            worker: None,
            functions: p
                .abi
                .iter()
                .filter(|(key, abi)| optimize && *key != entry && **abi != FnAbi::default())
                .map(|(key, abi)| (key.clone(), *abi))
                .collect(),
            optimize,
        },
        _ => NativeAbi::plan(world, &instances, optimize, |key| {
            key == entry || imports.contains_key(key)
        })?,
    };
    if let EntryEffects::Pulse(plan) = entry_effects {
        abi.worker = Some(plan.clone());
    }
    let (ids, trace_entry_id) = declare_instances_with_trace(
        m, world, entry, &instances, linkage, trace_ok, &abi, imports,
    )?;
    instances.retain(|key, _| !imports.contains_key(key));
    let trace_entry = trace_entry_id.map(|id| (entry, id));
    // Observers learn which bodies each function holds (inline provenance).
    let observed = observer.is_some();
    let mut observer = observer;
    let mut with_provenance = |mut f: EmittedFunction| {
        if let Some(into) = inlined_into
            .get(&f.key)
            .or_else(|| inlined_into.get(&f.source))
        {
            f.inlined = into.clone();
        }
        if let Some(observe) = observer.as_mut() {
            observe(f);
        }
    };
    let observer: Option<&mut dyn FnMut(EmittedFunction)> = if observed {
        Some(&mut with_provenance)
    } else {
        None
    };
    let clif = define_instances_observed_with_trace(
        m,
        world,
        &instances,
        &ids,
        &program,
        observer,
        instrument,
        options,
        linkage,
        trace_ok,
        trace_entry,
        optimize,
        &abi,
        plans.as_ref().map(|p| &p.frames),
    )?;
    let mut abi = Vec::new();
    for (key, (name, vars)) in &instances {
        if capability_abi(world, &concrete(world, name, vars)?) {
            let id = ids[key];
            abi.push(
                m.declarations()
                    .get_function_decl(id)
                    .linkage_name(id)
                    .into_owned(),
            );
        }
    }
    if !abi.is_empty() {
        let mut bytes = format!("{CAPABILITY_ABI}\n").into_bytes();
        for symbol in abi {
            bytes.extend_from_slice(symbol.as_bytes());
            bytes.push(b'\n');
        }
        let data = m
            .declare_data(CAPABILITY_ABI_SYMBOL, Linkage::Local, false, false)
            .map_err(|e| e.to_string())?;
        let mut description = cranelift_module::DataDescription::new();
        description.define(bytes.into_boxed_slice());
        m.define_data(data, &description)
            .map_err(|e| e.to_string())?;
    }
    Ok((ids, clif))
}
/// How a function's entry block hands its parameters to the body
/// ([`frame_plan`]): what the walk does with the block's parameters before
/// it lowers the graph (Rust-exit gap wave 1, lane 11 part 3a, #1876).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FramePlan {
    /// The last parameter is the trace-fail flag ([`uses_trace_fail`]).
    pub trace_fail: bool,
    /// The parameter before it is the failure record ([`fail_only`]).
    pub fail_record: bool,
    /// The parameter before that is the caller's reuse slot
    /// ([`crate::fip::uses_caller_slot`]).
    pub caller_slot: bool,
    pub result: FrameResult,
    /// Each source parameter, in order, with the type its value is loaded
    /// as when it is an `inout` scalar passed by address (its address then
    /// gets a variable of its own), or `None` when the block parameter is
    /// the value.
    pub params: Vec<(String, Option<ir::Type>)>,
    /// Function-value parameters this instance binds to top-level functions
    /// ([`function_arguments`]), by parameter name.
    pub function_args: Vec<(String, String)>,
    /// The capability identities the body starts with: the Fail record's
    /// exits and the trace host.
    pub capabilities: BTreeMap<String, String>,
}
/// What the `entry_plans` swap hook answers for one entry compile
/// (#1509 parts 3b, 4a and 4b), by instance key.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EntryPlans {
    /// Each instance's entry-block plan ([`frame_plan`]).
    pub frames: BTreeMap<String, FramePlan>,
    /// Each instance's internal convention ([`NativeAbi::plan`] before the
    /// boundary and optimize filters).
    pub abi: BTreeMap<String, FnAbi>,
    /// The instances themselves ([`instances_for_entry`]): each key's source
    /// function and variables.
    pub instances: BTreeMap<String, (String, BTreeMap<String, Type>)>,
}
/// Where a function builds its result ([`FramePlan::result`]).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum FrameResult {
    /// A scalar result: the body returns it.
    #[default]
    Value,
    /// An aggregate result written through the leading pointer parameter.
    Sret,
    /// A register result built in a local buffer of this many words.
    Buffer(u32),
    /// A register result of this many words that the body keeps as words
    /// (a small enum on the optimize path).
    Words(u32),
}
impl FramePlan {
    /// The plan as text, one line per fact (the self-hosting differential,
    /// tests/self_host_native_walk_frame.rs).
    pub fn text(&self) -> String {
        let result = match self.result {
            FrameResult::Value => "value".to_string(),
            FrameResult::Sret => "sret".to_string(),
            FrameResult::Buffer(n) => format!("buffer {n}"),
            FrameResult::Words(n) => format!("words {n}"),
        };
        let mut s = format!(
            "trace={} fail={} caller={} result={result}\n",
            self.trace_fail as u8, self.fail_record as u8, self.caller_slot as u8
        );
        for (name, load) in &self.params {
            match load {
                Some(t) => s.push_str(&format!("P {name} load {t}\n")),
                None => s.push_str(&format!("P {name} value\n")),
            }
        }
        for (param, function) in &self.function_args {
            s.push_str(&format!("A {param} {function}\n"));
        }
        for (key, identity) in &self.capabilities {
            s.push_str(&format!("K {key} {identity}\n"));
        }
        s
    }
    /// The plan [`FramePlan::text`] wrote, or `None` when `text` is not one
    /// (the `entry_plans` swap hook's answer, part 3b of #1509).
    pub fn parse(text: &str) -> Option<FramePlan> {
        let mut lines = text.lines();
        let mut plan = FramePlan::default();
        let mut head = lines.next()?.split(' ');
        let flag = |field: Option<&str>, name: &str| match field?.strip_prefix(name)? {
            "0" => Some(false),
            "1" => Some(true),
            _ => None,
        };
        plan.trace_fail = flag(head.next(), "trace=")?;
        plan.fail_record = flag(head.next(), "fail=")?;
        plan.caller_slot = flag(head.next(), "caller=")?;
        let words = |n: Option<&str>| n?.parse::<u32>().ok();
        plan.result = match head.next()?.strip_prefix("result=")? {
            "value" => FrameResult::Value,
            "sret" => FrameResult::Sret,
            "buffer" => FrameResult::Buffer(words(head.next())?),
            "words" => FrameResult::Words(words(head.next())?),
            _ => return None,
        };
        if head.next().is_some() {
            return None;
        }
        for line in lines {
            if let Some(rest) = line.strip_prefix("P ") {
                let (name, how) = rest.split_once(' ')?;
                let load = match how {
                    "value" => None,
                    _ => Some(scalar_type_named(how.strip_prefix("load ")?)?),
                };
                plan.params.push((name.to_string(), load));
            } else if let Some(rest) = line.strip_prefix("A ") {
                let (param, function) = rest.split_once(' ')?;
                plan.function_args
                    .push((param.to_string(), function.to_string()));
            } else {
                let (key, identity) = line.strip_prefix("K ")?.rsplit_once(' ')?;
                plan.capabilities
                    .insert(key.to_string(), identity.to_string());
            }
        }
        Some(plan)
    }
}
/// The scalar Cranelift type `name` (`Display` of [`ir::Type`]) that an
/// `inout` scalar parameter loads as ([`FramePlan::parse`]).
fn scalar_type_named(name: &str) -> Option<ir::Type> {
    use ir::types::*;
    [I8, I16, I32, I64, I128, F32, F64]
        .into_iter()
        .find(|t| t.to_string() == name)
}
/// The entry-block plan of instance `name` (`f`, already [`concrete`]) whose
/// ABI returns `result_words` register words ([`NativeAbi`]): which trailing block parameters are the trace flag, the
/// failure record and the caller slot, where the result is built, how each
/// parameter reaches its variable, the function-value parameters the
/// instance binds and the capability identities the body starts with.
#[allow(clippy::too_many_arguments)]
pub fn frame_plan(
    world: &World,
    name: &str,
    f: &Function,
    generic_vars: &BTreeMap<String, Type>,
    result_words: Option<u32>,
    operands_only: bool,
    pass_trace: bool,
    trace_host: bool,
) -> Result<FramePlan, String> {
    let fail_record = fail_only(world, f);
    let caller_slot = crate::fip::uses_caller_slot(world, f);
    let result_layout = Layout::of(world, &f.result)?;
    let result = if let Some(words) = result_words {
        let direct_enum = operands_only
            && !f.fip
            && aggregates::enum_shape(world, &f.result)
                .is_some_and(|shape| shape.words.len() as u32 == words);
        if direct_enum {
            FrameResult::Words(words)
        } else {
            FrameResult::Buffer(words)
        }
    } else if result_layout.aggregate() {
        FrameResult::Sret
    } else {
        FrameResult::Value
    };
    let mut params = Vec::with_capacity(f.params.len());
    for p in &f.params {
        let layout = Layout::of(world, &p.ty)?;
        let load = if p.pass == Pass::Inout && !layout.aggregate() {
            Some(scalar(&p.ty, &f.generics)?)
        } else {
            None
        };
        params.push((p.name.clone(), load));
    }
    let function_args = function_arguments(generic_vars).into_iter().collect();
    let mut capabilities = BTreeMap::new();
    if fail_record {
        let mut fails = 0;
        for (index, effect) in f.effects.instances.iter().enumerate() {
            if effect.name != "Fail" {
                // A capability effect: no operations, no evidence.
                continue;
            }
            let identity = format!("{FAIL_EXIT}{fails}");
            fails += 1;
            capabilities.insert(format!("$effect:{}", effect.name), identity.clone());
            capabilities.insert(format!("$static:$fncap:{name}:{index}"), identity.clone());
            if let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args) {
                capabilities.insert(key, identity);
            }
        }
    }
    if trace_host && crate::trace_effects::active(world) {
        for (index, effect) in f.effects.instances.iter().enumerate() {
            if effect.name == crate::trace_effects::TRACE
                && effect.label.is_none()
                && effect.args.is_empty()
            {
                let identity = "native-trace-host".to_string();
                capabilities.insert(format!("$effect:{}", effect.name), identity.clone());
                capabilities.insert(format!("$static:$fncap:{name}:{index}"), identity.clone());
            }
        }
    }
    Ok(FramePlan {
        trace_fail: pass_trace,
        fail_record,
        caller_slot,
        result,
        params,
        function_args,
        capabilities,
    })
}
/// Lane-23 instrumentation hook ([`crate::native_coverage`]): rewrites each
/// finalized function, by instance key, before the CLIF text, the observer
/// and machine-code generation see it. Only explicit coverage entry points
/// pass one; every other build passes `None` and emits unchanged code.
pub type Instrument<'a> = &'a mut dyn FnMut(&str, &mut ir::Function) -> Result<(), String>;
/// One Cranelift function emitted by this backend, handed to the
/// integration-B verifier hook ([`crate::native_verifiers`]) after the body
/// is finalized and before machine code is generated from it. The hook only
/// observes a clone: compilation and the emitted code are unchanged.
///
/// `function.name` is set to `u0:<func_id>`, the name direct calls between
/// emitted functions use, so call graphs resolve across the set.
#[derive(Clone)]
pub struct EmittedFunction {
    /// Monomorphized instance key (the source name for non-generic functions).
    pub key: String,
    /// Source function name of the instance.
    pub source: String,
    /// Object/JIT symbol (`entry` keeps its name, others are local).
    pub symbol: String,
    /// `cranelift_module::FuncId` index, the `u0:<index>` user name.
    pub func_id: u32,
    pub function: ir::Function,
    /// `(func_id, symbol)` of every function this one references, defined
    /// or imported (for example `fmod`).
    pub callees: Vec<(u32, String)>,
    /// Generic substitution of this instance (empty for a non-generic
    /// function). [`EmittedFunction::instance`] applies it.
    pub vars: BTreeMap<String, Type>,
    /// The build ran the Place IR optimizer, so hosted objects compile this
    /// function at Cranelift `opt_level=speed` ([`object_isa_optimized`]).
    /// The stack verifier recompiles with the same ISA (#959).
    pub optimized: bool,
    /// Functions whose bodies the inliner copied into this one, directly or
    /// through other inlined callees ([`crate::ir_inline::Report`]). Policy
    /// facts declared for them apply to this function too (#959).
    pub inlined: std::collections::BTreeSet<String>,
    /// The entry-block plan the walk followed ([`frame_plan`]); `None` for
    /// a function the walk did not lower (an outlined cold helper).
    pub frame: Option<FramePlan>,
    /// Whether the walk's plain gate let it ask the `body` hook for this
    /// function ([`BodyGate`]); `None` for an outlined cold helper.
    pub body_gate: Option<BodyGate>,
}
/// The plain gate of the native walk's `body` hook (#2094, ported to
/// @vesper/native-walk by #2661): the walk asks the hook for a function's
/// body only when both halves hold.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BodyGate {
    /// The instance leaves the function plain: its frame's result matches
    /// the result pointer, the world has no `ConstDenorm` span, the
    /// instance binds no generic or function-value variable, the function
    /// is not `@fip`, the entry block has no trace flag or caller slot, and
    /// every capability identity is a failure exit of the `fail_only`
    /// record. (`inout` scalar parameters pass, #2563.)
    pub instance: bool,
    /// The graph the walk defines from has no fip reuse slots and lists no
    /// `Box` drop (a block's drop entry may be empty). (The hook's own refusals come after the gate: sequence
    /// drops and fused reads, #2653, and result homes or split locals.)
    pub graph: bool,
}
impl BodyGate {
    /// Whether the walk asks the `body` hook.
    pub fn plain(self) -> bool {
        self.instance && self.graph
    }
}
impl EmittedFunction {
    /// The source function with this instance's generic arguments
    /// substituted into its parameters, result and effects: the concrete
    /// types whose [`Layout`]s the emitted signature was built from.
    pub fn instance(&self, world: &World) -> Result<Function, String> {
        concrete(world, &self.source, &self.vars)
    }
    /// Source byte offset of instruction `inst` ([`source_offset`]).
    pub fn source_offset(&self, inst: ir::Inst) -> Option<usize> {
        source_offset(&self.function, inst)
    }
}
/// Declare every monomorphized ordinary function. Object entries are exported
/// under their source name; JIT definitions use distance-independent calls.
fn declare_instances<M: Module>(
    m: &mut M,
    world: &World,
    entry: &str,
    instances: &InstanceMap,
    linkage: DefinitionLinkage,
) -> Result<BTreeMap<String, FuncId>, String> {
    let (ids, _) = declare_instances_with_trace(
        m,
        world,
        entry,
        instances,
        linkage,
        false,
        &DEFAULT_ABI,
        &BTreeMap::new(),
    )?;
    Ok(ids)
}
#[allow(clippy::too_many_arguments)]
fn declare_instances_with_trace<M: Module>(
    m: &mut M,
    world: &World,
    entry: &str,
    instances: &InstanceMap,
    linkage: DefinitionLinkage,
    trace_host: bool,
    abi: &NativeAbi,
    imports: &BTreeMap<String, String>,
) -> Result<(BTreeMap<String, FuncId>, Option<FuncId>), String> {
    let mut ids = BTreeMap::new();
    let mut trace_entry_id = None;
    for (i, (key, (name, vars))) in instances.iter().enumerate() {
        let f = concrete(world, name, vars)?;
        if trace_host && key == entry {
            let public_id = m
                .declare_function(entry, linkage.function(true), &signature(m, world, &f)?)
                .map_err(|e| e.to_string())?;
            let internal_id = m
                .declare_function(
                    &format!("__vesper_trace_entry_{i}"),
                    linkage.function(false),
                    &signature_with_trace(m, world, &f, true)?,
                )
                .map_err(|e| e.to_string())?;
            ids.insert(key.clone(), public_id);
            trace_entry_id = Some(internal_id);
        } else {
            let pass_trace = uses_trace_fail(world, trace_host, key, entry, &f);
            let (symbol, declaration) = if let Some(symbol) = imports.get(key) {
                (symbol.clone(), Linkage::Import)
            } else if key == entry {
                (entry.to_owned(), linkage.function(true))
            } else {
                (local_symbol(i, key), linkage.function(false))
            };
            let mut sig = signature_with_abi(m, world, &f, pass_trace, abi.of(key))?;
            abi.add_worker_cell(key, &mut sig);
            let id = m
                .declare_function(&symbol, declaration, &sig)
                .map_err(|e| e.to_string())?;
            ids.insert(key.clone(), id);
        }
    }
    Ok((ids, trace_entry_id))
}
/// Define the bodies of the instances declared by [`declare_instances`].
fn define_instances<M: Module>(
    m: &mut M,
    world: &World,
    instances: &InstanceMap,
    ids: &BTreeMap<String, FuncId>,
    program: &crate::ir::Program,
    linkage: DefinitionLinkage,
    optimize: bool,
) -> Result<String, String> {
    define_instances_observed_with_trace(
        m,
        world,
        instances,
        ids,
        program,
        None,
        None,
        CodegenOptions::default(),
        linkage,
        false,
        None,
        optimize,
        &DEFAULT_ABI,
        None,
    )
}
#[allow(clippy::too_many_arguments)]
fn define_instances_observed_with_trace<M: Module>(
    m: &mut M,
    world: &World,
    instances: &InstanceMap,
    ids: &BTreeMap<String, FuncId>,
    program: &crate::ir::Program,
    mut observer: Option<&mut dyn FnMut(EmittedFunction)>,
    mut instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
    linkage: DefinitionLinkage,
    trace_host: bool,
    trace_entry: Option<(&str, FuncId)>,
    operands_only: bool,
    abi: &NativeAbi,
    frames: Option<&BTreeMap<String, FramePlan>>,
) -> Result<String, String> {
    let _readonly_data = crate::codegen_swap::readonly_data_scope();
    let _module_kind =
        crate::codegen_swap::module_kind_scope(crate::native::is_host_module::<M>(), abi.optimize);
    let mut clif = String::new();
    let denorm = crate::capability_effects::const_denorm_spans(world);
    let machine_linkage = (observer.is_none() && instrument.is_none()).then_some(linkage);
    let mut deferred_defs = Vec::new();
    let mut fbctx = FunctionBuilderContext::new();
    let mut ctx = m.make_context();
    for (key, (name, generic_vars)) in instances {
        let f = concrete(world, name, generic_vars)?;
        let entry_name = trace_entry.map(|(e, _)| e).unwrap_or("");
        let pass_trace = uses_trace_fail(world, trace_host, key, entry_name, &f);
        let define_id = if let Some((entry_name, internal_id)) = trace_entry
            && key == entry_name
        {
            internal_id
        } else {
            ids[key]
        };
        let own_abi = abi.of(key);
        ctx.func.signature = signature_with_abi(m, world, &f, pass_trace, own_abi)?;
        let worker_entry = abi.add_worker_cell(key, &mut ctx.func.signature);
        // A plan from the `entry_plans` hook stands in for the Rust one
        // when it covers every parameter.
        let frame = match frames
            .and_then(|plans| plans.get(key))
            .filter(|plan| plan.params.len() == f.params.len())
        {
            Some(plan) => plan.clone(),
            None => frame_plan(
                world,
                name,
                &f,
                generic_vars,
                own_abi.result_words,
                operands_only,
                pass_trace,
                trace_host,
            )?,
        };
        let (wide_divisions, body_gate) = {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbctx);
            let entry = b.create_block();
            b.append_block_params_for_function_params(entry);
            b.switch_to_block(entry);
            let mut values = b.block_params(entry).to_vec();
            let worker_cell = if worker_entry {
                values.pop().map(fission::WorkerCell::new)
            } else {
                None
            };
            let trace_fail = if frame.trace_fail { values.pop() } else { None };
            let fail_record = if frame.fail_record {
                values.pop()
            } else {
                None
            };
            let caller_slot = if frame.caller_slot {
                values.pop()
            } else {
                None
            };
            let sret = match frame.result {
                FrameResult::Value | FrameResult::Words(_) => None,
                FrameResult::Buffer(words) => {
                    // Register result: build the value in a local buffer and
                    // return its words.
                    let slot = b.create_sized_stack_slot(ir::StackSlotData::new(
                        ir::StackSlotKind::ExplicitSlot,
                        words * 8,
                        3,
                    ));
                    Some(
                        b.ins()
                            .stack_addr(m.target_config().pointer_type(), slot, 0),
                    )
                }
                FrameResult::Sret => Some(values.remove(0)),
            };
            let mut vars = BTreeMap::new();
            let mut local_types = BTreeMap::new();
            let mut pointers = BTreeMap::new();
            for ((p, (_, load)), v) in f.params.iter().zip(&frame.params).zip(values) {
                let pointer = v;
                let value = match load {
                    Some(ty) if world.contracts.out_param(name, &p.name) => match *ty {
                        types::F32 => b.ins().f32const(0.0),
                        types::F64 => b.ins().f64const(0.0),
                        _ => b.ins().iconst(*ty, 0),
                    },
                    Some(ty) => b.ins().load(*ty, ir::MemFlags::new(), pointer, 0),
                    None => v,
                };
                let var = b.declare_var(b.func.dfg.value_type(value));
                b.def_var(var, value);
                vars.insert(p.name.clone(), var);
                local_types.insert(p.name.clone(), p.ty.clone());
                if load.is_some() {
                    let address = b.declare_var(b.func.dfg.value_type(pointer));
                    b.def_var(address, pointer);
                    pointers.insert(var.as_u32(), address);
                }
            }
            let mut c = Codegen::new(
                b,
                m,
                world,
                ids,
                program,
                &denorm,
                options.source_locations,
                operands_only,
                abi,
            );
            c.worker_cell = worker_cell;
            c.vars = vars;
            c.local_types = local_types;
            c.generic_vars = generic_vars.clone();
            c.pointers = pointers;
            c.fail_record = fail_record.map(|record| {
                (
                    record,
                    fail_instances(&f).map(|e| e.args[0].clone()).collect(),
                )
            });
            c.caller_slot = caller_slot;
            c.in_fip_fn = f.fip;
            c.trace_fail = trace_fail;
            c.trace_entry = trace_entry.map(|(e, id)| (e.to_owned(), id));
            c.own_abi = own_abi;
            c.result_buffer = own_abi.result_words.and(sret);
            c.set_location(f.span.start);
            // Function-value parameters bound to top-level functions by
            // this instance: bind each to that function's tag, as an
            // inlining caller would have.
            for (param, function) in frame.function_args.iter().cloned() {
                let ty = world.functions[name]
                    .params
                    .iter()
                    .find(|p| p.name == param)
                    .map(|p| substitute(&p.ty, generic_vars))
                    .ok_or("function-value instance names an unknown parameter")?;
                let tag = c.function_tag(&function, &ty)?;
                let var = c.b.declare_var(c.b.func.dfg.value_type(tag));
                c.def_var(var, tag);
                c.vars.insert(param.clone(), var);
                c.local_types.insert(param, ty);
            }
            // The Fail record's exits and the trace host, after the
            // function-value bindings above (whose evidence reads the map).
            c.capabilities.extend(frame.capabilities.clone());
            let body = program
                .functions
                .get(name)
                .ok_or("missing lowered native function")?;
            // Part 6 of the native walk (#2094): the `body` hook may emit
            // the whole body of a plain function; else the Rust walk does.
            let body_gate = c.body_gate(&frame, body, sret);
            if !(body_gate.plain() && c.body_hook(key, name, &f, &frame, body, sret)?) {
                c.ir_function(body, sret)?;
            }
            if let Some(cell) = c.worker_cell {
                cell.publish(abi.worker.as_ref().expect("Pulse entry"))?;
            }
            c.b.seal_all_blocks();
            c.b.finalize();
            (c.wide_divisions, body_gate)
        };
        wide_native::fuse_wide_divisions(&mut ctx.func, &wide_divisions);
        // A hook error at an infallible layout helper (#1275).
        crate::codegen_swap::take_error()?;
        if let Some(rewrite) = instrument.as_mut() {
            rewrite(key, &mut ctx.func)?;
        }
        linkage.normalize_references(&mut ctx.func);
        if operands_only {
            crate::native_clif_opt::run(&mut ctx.func);
            let simd = matches!(
                m.isa().triple().architecture,
                target_lexicon::Architecture::X86_64 | target_lexicon::Architecture::Aarch64(_)
            );
            crate::native_vectorize::run(&mut ctx.func, simd);
            let is_const_time = crate::capability_effects::capabilities(&f.effects)
                .contains(&crate::capability_effects::Capability::ConstTime)
                || closure_capabilities(&f)
                    .contains(&crate::capability_effects::Capability::ConstTime);
            deferred_defs.push((
                define_id,
                key,
                name,
                generic_vars,
                is_const_time,
                std::mem::replace(&mut ctx.func, ir::Function::new()),
                observer.is_some().then_some(frame),
                body_gate,
            ));
            continue;
        }
        let user_callees = |func: &ir::Function| -> Vec<(u32, String)> {
            let declarations = m.declarations();
            func.params
                .user_named_funcs()
                .values()
                .filter(|name| name.namespace == 0)
                .map(|name| {
                    let callee = FuncId::from_u32(name.index);
                    (
                        name.index,
                        declarations
                            .get_function_decl(callee)
                            .linkage_name(callee)
                            .into_owned(),
                    )
                })
                .collect()
        };
        // No JIT caller reads the CLIF text, and printing it costs as much
        // as half of Cranelift's own work on a large function (#1151).
        if options.emit_clif_text && matches!(linkage, DefinitionLinkage::Object) {
            clif.push_str(&format!("; {key}\n{}\n", ctx.func.display()));
        }
        if let Some(observe) = observer.as_mut() {
            let mut function = ctx.func.clone();
            function.name = ir::UserFuncName::user(0, define_id.as_u32());
            let callees = user_callees(&function);
            observe(EmittedFunction {
                key: key.clone(),
                source: name.clone(),
                symbol: m
                    .declarations()
                    .get_function_decl(define_id)
                    .linkage_name(define_id)
                    .into_owned(),
                func_id: define_id.as_u32(),
                function,
                callees,
                vars: generic_vars.clone(),
                optimized: operands_only,
                inlined: Default::default(),
                frame: Some(frame.clone()),
                body_gate: Some(body_gate),
            });
        }
        machine::define(m, define_id, &mut ctx, machine_linkage)
            .map_err(|e| format!("native codegen '{name}': {e}"))?;
        m.clear_context(&mut ctx);
    }
    // Lowering can declare runtime helpers. Outline only after it has done
    // so for every instance, keeping function IDs in declaration order.
    let mut parallel = if matches!(machine_linkage, Some(DefinitionLinkage::Object))
        && !machine::has_encoder()
        && trace_entry.is_none()
        && m.isa().triple().operating_system == target_lexicon::OperatingSystem::Linux
    {
        parallel::Batch::new(deferred_defs.len())
    } else {
        None
    };
    for (define_id, key, name, generic_vars, is_const_time, function, frame, body_gate) in
        deferred_defs
    {
        ctx.func = function;
        let cold_helpers = if !is_const_time {
            crate::native_cold_outline::outline(m, key, &mut ctx.func)?
        } else {
            Vec::new()
        };
        let user_callees = |func: &ir::Function| -> Vec<(u32, String)> {
            let declarations = m.declarations();
            func.params
                .user_named_funcs()
                .values()
                .filter(|name| name.namespace == 0)
                .map(|name| {
                    let callee = FuncId::from_u32(name.index);
                    (
                        name.index,
                        declarations
                            .get_function_decl(callee)
                            .linkage_name(callee)
                            .into_owned(),
                    )
                })
                .collect()
        };
        if options.emit_clif_text && matches!(linkage, DefinitionLinkage::Object) {
            clif.push_str(&format!("; {key}\n{}\n", ctx.func.display()));
            for (_, cold_key, cold_func) in &cold_helpers {
                clif.push_str(&format!("; {cold_key}\n{}\n", cold_func.display()));
            }
        }
        if let Some(observe) = observer.as_mut() {
            let mut function = ctx.func.clone();
            function.name = ir::UserFuncName::user(0, define_id.as_u32());
            let callees = user_callees(&function);
            observe(EmittedFunction {
                key: key.clone(),
                source: name.clone(),
                symbol: m
                    .declarations()
                    .get_function_decl(define_id)
                    .linkage_name(define_id)
                    .into_owned(),
                func_id: define_id.as_u32(),
                function,
                callees,
                vars: generic_vars.clone(),
                optimized: operands_only,
                inlined: Default::default(),
                frame,
                body_gate: Some(body_gate),
            });
            for (cold_id, cold_key, cold_func) in &cold_helpers {
                let callees = user_callees(cold_func);
                observe(EmittedFunction {
                    key: cold_key.clone(),
                    source: String::new(),
                    symbol: m
                        .declarations()
                        .get_function_decl(*cold_id)
                        .linkage_name(*cold_id)
                        .into_owned(),
                    func_id: cold_id.as_u32(),
                    function: cold_func.clone(),
                    callees,
                    vars: generic_vars.clone(),
                    optimized: operands_only,
                    inlined: Default::default(),
                    frame: None,
                    body_gate: None,
                });
            }
        }
        if let Some(batch) = &mut parallel {
            batch.push(
                m,
                define_id,
                name.as_str(),
                std::mem::replace(&mut ctx.func, ir::Function::new()),
            )?;
            for (cold_id, cold_key, cold_func) in cold_helpers {
                batch.push(m, cold_id, cold_key, cold_func)?;
            }
            continue;
        }
        machine::define(m, define_id, &mut ctx, machine_linkage)
            .map_err(|e| format!("native codegen '{name}': {e}"))?;
        m.clear_context(&mut ctx);
        for (cold_id, cold_key, cold_func) in cold_helpers {
            ctx.func = cold_func;
            machine::define(m, cold_id, &mut ctx, machine_linkage)
                .map_err(|e| format!("native codegen '{cold_key}': {e}"))?;
            m.clear_context(&mut ctx);
        }
    }
    if let Some(batch) = &mut parallel {
        batch.flush(m)?;
    }
    if let Some((entry_name, internal_id)) = trace_entry {
        let f = world.functions.get(entry_name).ok_or("unknown entry")?;
        let public_id = ids[entry_name];
        let mut ctx = m.make_context();
        ctx.func.signature = signature(m, world, f)?;
        let mut fbctx = FunctionBuilderContext::new();
        {
            let mut b = FunctionBuilder::new(&mut ctx.func, &mut fbctx);
            let block = b.create_block();
            b.append_block_params_for_function_params(block);
            b.switch_to_block(block);
            let mut args = b.block_params(block).to_vec();
            let slot = b.create_sized_stack_slot(ir::StackSlotData::new(
                ir::StackSlotKind::ExplicitSlot,
                8,
                3,
            ));
            let zero = b.ins().iconst(types::I64, 0);
            b.ins().stack_store(zero, slot, 0);
            let flag = b
                .ins()
                .stack_addr(m.target_config().pointer_type(), slot, 0);
            args.push(flag);
            let callee = m.declare_func_in_func(internal_id, b.func);
            let call = b.ins().call(callee, &args);
            let result = b.inst_results(call)[0];
            b.ins().return_(&[result]);
            b.seal_all_blocks();
            b.finalize();
        }
        linkage.normalize_references(&mut ctx.func);
        clif.push_str(&format!(
            "; {entry_name} (trace wrapper)\n{}\n",
            ctx.func.display()
        ));
        machine::define(m, public_id, &mut ctx, machine_linkage)
            .map_err(|e| format!("native codegen '{entry_name}': {e}"))?;
        m.clear_context(&mut ctx);
    }
    Ok(clif)
}
pub fn jit(world: &World, entry: &str) -> Result<crate::runtime::Value, String> {
    jit_with_options(world, entry, true)
}
pub(crate) fn jit_simd(
    world: &World,
    entry: &str,
    profile: crate::vector::Profile,
) -> Result<crate::runtime::Value, String> {
    jit_run_entry(world, entry, true, EntryEffects::HostIsa(profile))
}
pub fn jit_with_options(
    world: &World,
    entry: &str,
    optimize: bool,
) -> Result<crate::runtime::Value, String> {
    // Use the first-class ABI for handler programs and higher-order
    // calls. Only a compile-time refusal can select the general IR backend.
    #[cfg(any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    if !world.handler_effects.is_empty()
        || world.functions.values().any(|f| {
            matches!(f.result, Type::Function { .. })
                || f.params
                    .iter()
                    .any(|p| matches!(p.ty, Type::Function { .. }))
        })
    {
        match crate::native_handlers::jit_with_options(world, entry, optimize) {
            Ok(run) => return Ok(run.value),
            Err(crate::native_handlers::HandlerAbiError::Unsupported(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    jit_run_entry(world, entry, optimize, EntryEffects::Handled)
}
/// [`jit_with_options`] for an entry carrying `eff [Trace]` lowered to the
/// Beacon native host (`vesper_trace_*` runtime symbols).
pub fn jit_traced_with_options(
    world: &World,
    entry: &str,
    optimize: bool,
) -> Result<crate::runtime::Value, String> {
    jit_run_entry(world, entry, optimize, EntryEffects::TraceHost)
}
/// Parameters a [`WordFunction`] may take: eight, so that ports pass
/// options as words instead of packing them into a `flags` word (#1246).
/// Six of them travel in registers on SysV x86-64, eight on AArch64 and
/// four on Windows x64; the rest go on the stack, which the host call below
/// and Cranelift's default convention agree on.
pub const MAX_WORD_FUNCTION_ARGS: usize = 8;
/// A JIT-compiled function whose parameters and result are each one
/// machine word (`in` aggregates are their addresses), for host code that
/// calls compiled Vesper from several threads at once (source atomics,
/// [`crate::atomics`]). The module owns the code; the function pointer is
/// valid while this value lives.
pub struct WordFunction {
    _module: Option<vesper_native_link::Executable>,
    code: usize,
    arity: usize,
}
// SAFETY: finalized JIT code is immutable and the module is only dropped
// with the value; calling the code needs no access to the module.
unsafe impl Sync for WordFunction {}
// SAFETY: as above; nothing in the module is tied to the creating thread.
unsafe impl Send for WordFunction {}
impl WordFunction {
    /// Compiles `entry` of `world` (optimized when `optimize`). Every
    /// parameter and the result must have an eight-byte native lane or be
    /// an `in` aggregate, and the row must be empty.
    pub fn compile(world: &World, entry: &str, optimize: bool) -> Result<Self, String> {
        Self::compile_with(world, entry, optimize, Some(EntryEffects::Handled))
    }
    /// The SIMD boundary validates each argument and supplies a leading
    /// result slot when the native signature returns a tuple.
    pub(crate) fn compile_simd(
        world: &World,
        entry: &str,
        profile: crate::vector::Profile,
        optimize: bool,
    ) -> Result<Self, String> {
        Self::compile_with(world, entry, optimize, Some(EntryEffects::HostIsa(profile)))
    }
    /// [`Self::compile`] for an entry whose row holds only foreign
    /// (`.vsys`) effects, under the foreign-call plan
    /// (`ffi_lowering::ForeignChecked::word_function`, #1275).
    pub(crate) fn compile_foreign(
        world: &World,
        entry: &str,
        optimize: bool,
    ) -> Result<Self, String> {
        Self::compile_with(world, entry, optimize, None)
    }
    /// `effects` is `None` for a foreign-only row and
    /// `Some(EntryEffects::Pulse(plan))` for a fission worker, which takes
    /// its worker cell as a trailing word.
    fn compile_with(
        world: &World,
        entry: &str,
        optimize: bool,
        effects: Option<EntryEffects<'_>>,
    ) -> Result<Self, String> {
        let f = world.functions.get(entry).ok_or("unknown entry")?;
        let effects_ok = match effects {
            None => f
                .effects
                .instances
                .iter()
                .all(|e| crate::ffi_lowering::is_foreign_effect(&e.name)),
            Some(EntryEffects::Pulse(_)) => f
                .effects
                .instances
                .iter()
                .all(crate::check::fission::is_grade),
            Some(EntryEffects::HostIsa(p)) => matches!(f.effects.instances.as_slice(),
                [effect] if crate::vector::profile_of(effect) == Some(p)),
            _ => f.effects.instances.is_empty(),
        };
        let aggregate = Layout::of(world, &f.result)?.aggregate();
        let worker = matches!(effects, Some(EntryEffects::Pulse(_)));
        let arity = f.params.len() + usize::from(aggregate) + usize::from(worker);
        if !effects_ok || f.effects.tail.is_some() || arity > MAX_WORD_FUNCTION_ARGS {
            return Err(format!(
                "a word function takes at most {MAX_WORD_FUNCTION_ARGS} words and has no effects"
            ));
        }
        if aggregate && !matches!(effects, Some(EntryEffects::HostIsa(_))) {
            return Err("a word function returns one word".into());
        }
        let mut flags = settings::builder();
        // `i128`/`u128` parameters and results pass as register pairs, as
        // rustc and clang pass them (SH2 lane 2, #1174). Signatures without
        // them are unchanged.
        flags
            .set("enable_llvm_abi_extensions", "true")
            .map_err(|e| e.to_string())?;
        flags
            .set("use_colocated_libcalls", "false")
            .map_err(|e| e.to_string())?;
        flags.set("is_pic", "false").map_err(|e| e.to_string())?;
        if optimize {
            flags.set("opt_level", "speed").map_err(|e| e.to_string())?;
        }
        let isa = cranelift_native::builder()
            .map_err(str::to_string)?
            .finish(settings::Flags::new(flags))
            .map_err(|e| e.to_string())?;
        let mut m = host::HostModule::new(isa);
        let (ids, _) = compile_entry(
            &mut m,
            crate::check::IrInput::from_world(world),
            entry,
            optimize,
            None,
            None,
            CodegenOptions::default(),
            effects.unwrap_or(EntryEffects::Handled),
            DefinitionLinkage::Jit,
            &BTreeMap::new(),
        )?;
        // A worker's signature carries the trailing cell word, which the
        // source signature does not.
        let sig = if worker {
            m.declarations()
                .get_function_decl(ids[entry])
                .signature
                .clone()
        } else {
            signature(&m, world, f)?
        };
        if sig.params.len() != arity
            || sig.returns.len() != 1
            || sig
                .params
                .iter()
                .chain(&sig.returns)
                .any(|p| p.value_type != types::I64)
            || sig.call_conv != m.target_config().default_call_conv
        {
            return Err("word function ABI mismatch".into());
        }
        let m = m.link(&jit_runtime_symbols(false))?;
        let code = m.function(ids[entry].as_u32() as usize)? as usize;
        Ok(Self {
            _module: Some(m),
            code,
            arity,
        })
    }
    /// Calls the function with `args` (one word per parameter).
    ///
    /// # Safety
    ///
    /// Every word must be a valid value of its parameter: an `in` aggregate
    /// is the address of a live value in the native layout, which the call
    /// only reads (atomic cells are updated through their shared element).
    pub unsafe fn call(&self, args: &[u64]) -> Result<u64, String> {
        if args.len() != self.arity {
            return Err("word function arity mismatch".into());
        }
        // SAFETY: compile() checked a host-ABI signature of `arity` words
        // returning one word; the caller vouches for the arguments.
        unsafe {
            let code = self.code as *const u8;
            Ok(match *args {
                [] => std::mem::transmute::<*const u8, extern "C" fn() -> u64>(code)(),
                [a] => std::mem::transmute::<*const u8, extern "C" fn(u64) -> u64>(code)(a),
                [a, b] => {
                    std::mem::transmute::<*const u8, extern "C" fn(u64, u64) -> u64>(code)(a, b)
                }
                [a, b, c] => std::mem::transmute::<*const u8, extern "C" fn(u64, u64, u64) -> u64>(
                    code,
                )(a, b, c),
                [a, b, c, d] => std::mem::transmute::<
                    *const u8,
                    extern "C" fn(u64, u64, u64, u64) -> u64,
                >(code)(a, b, c, d),
                [a, b, c, d, e] => std::mem::transmute::<
                    *const u8,
                    extern "C" fn(u64, u64, u64, u64, u64) -> u64,
                >(code)(a, b, c, d, e),
                [a, b, c, d, e, g] => std::mem::transmute::<
                    *const u8,
                    extern "C" fn(u64, u64, u64, u64, u64, u64) -> u64,
                >(code)(a, b, c, d, e, g),
                [a, b, c, d, e, g, h] => std::mem::transmute::<
                    *const u8,
                    extern "C" fn(u64, u64, u64, u64, u64, u64, u64) -> u64,
                >(code)(a, b, c, d, e, g, h),
                [a, b, c, d, e, g, h, i] => std::mem::transmute::<
                    *const u8,
                    extern "C" fn(u64, u64, u64, u64, u64, u64, u64, u64) -> u64,
                >(code)(a, b, c, d, e, g, h, i),
                _ => unreachable!("arity checked at compile"),
            })
        }
    }
}
/// The symbol of the local (not exported) function instance `i`, whose
/// instance key is `key`: `vesper_function_{i}_` and the key with every
/// character outside `[A-Za-z0-9_]` as `_` (at most 96 of them), so
/// profilers and disassemblers name the Vesper function. The index keeps
/// symbols unique.
pub(crate) fn local_symbol(i: usize, key: &str) -> String {
    let name: String = key
        .chars()
        .take(96)
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' {
                c
            } else {
                '_'
            }
        })
        .collect();
    format!("vesper_function_{i}_{name}")
}
pub(crate) fn jit_runtime_symbols(
    trace_host: bool,
) -> std::collections::HashMap<String, *const u8> {
    let mut symbols = vec![
        ("fmod", native_float_remainder as *const u8),
        ("fmodf", float_math::native_float_remainder_f32 as *const u8),
    ];
    symbols.extend(crate::regions::native_runtime::symbols());
    if trace_host {
        symbols.extend(crate::trace_effects::native_runtime::symbols());
    }
    symbols.extend(crate::tiled::native_runtime::symbols());
    symbols.extend(crate::seq::native_runtime::symbols());
    symbols.push((
        vesper_simd::vvec::runtime::SYMBOL,
        vesper_simd::vvec::runtime::vesper_scalable_u8 as *const u8,
    ));
    symbols.extend(crate::fip::native_runtime::symbols());
    symbols.extend(crate::atomics::workers::symbols());
    symbols
        .into_iter()
        .map(|(k, v)| (k.to_owned(), v))
        .chain(crate::ffi_lowering::jit_symbols())
        .collect()
}

/// Host code uses the process's runtime imports. Object code defines any
/// required standalone helpers in the artifact.
pub(crate) fn is_host_module<M: ?Sized>() -> bool {
    std::any::type_name::<M>().contains(std::any::type_name::<host::HostModule>())
}
fn jit_run_entry(
    world: &World,
    entry: &str,
    optimize: bool,
    entry_effects: EntryEffects,
) -> Result<crate::runtime::Value, String> {
    let f = world.functions.get(entry).ok_or("missing entry function")?;
    if !f.params.is_empty() {
        return Err("JIT entry must take no arguments".into());
    }
    if crate::seq::holds_sequence(world, &f.result) {
        return Err(format!(
            "JIT entry '{entry}' cannot return a ChunkSeq: its sequences are freed when the entry returns"
        ));
    }
    let mut flags = settings::builder();
    // `i128`/`u128` parameters and results pass as register pairs, as
    // rustc and clang pass them (SH2 lane 2, #1174). Signatures without
    // them are unchanged.
    flags
        .set("enable_llvm_abi_extensions", "true")
        .map_err(|e| e.to_string())?;
    flags
        .set("use_colocated_libcalls", "false")
        .map_err(|e| e.to_string())?;
    flags.set("is_pic", "false").map_err(|e| e.to_string())?;
    // Optimized builds run Cranelift's egraph optimizer (#931); unoptimized
    // builds keep the default `none`.
    if optimize {
        flags.set("opt_level", "speed").map_err(|e| e.to_string())?;
    }
    if needs_nan_canonicalization(world) {
        flags
            .set("enable_nan_canonicalization", "true")
            .map_err(|e| e.to_string())?;
    }
    let isa = cranelift_native::builder()
        .map_err(str::to_string)?
        .finish(settings::Flags::new(flags))
        .map_err(|e| e.to_string())?;
    let mut m = host::HostModule::new(isa);
    let (ids, _) = compile_entry(
        &mut m,
        crate::check::IrInput::from_world(world),
        entry,
        optimize,
        None,
        None,
        CodegenOptions::default(),
        entry_effects,
        DefinitionLinkage::Jit,
        &BTreeMap::new(),
    )?;
    let m = m.link(&jit_runtime_symbols(
        entry_effects == EntryEffects::TraceHost,
    ))?;
    let code = m.function(ids[entry].as_u32() as usize)?;
    // SAFETY: compile() verified the signature and entry arity above. The module
    // owns executable code and remains alive through this call.
    let value = unsafe {
        if Layout::of(world, &f.result)?.aggregate() {
            let layout = Layout::of(world, &f.result)?;
            let mut result = vec![0u64; layout.size as usize / 8];
            let call: unsafe extern "C" fn(*mut u64) -> i64 = std::mem::transmute(code);
            call(result.as_mut_ptr());
            if entry_effects == EntryEffects::TraceHost
                && crate::trace_effects::native_runtime::has_failed()
            {
                crate::runtime::Value::Tuple(vec![])
            } else {
                crate::layout::decode(
                    world,
                    &f.result,
                    std::slice::from_raw_parts(result.as_ptr().cast::<u8>(), layout.size as usize),
                )?
            }
        } else if f.result.name() == "f64" {
            let call: unsafe extern "C" fn() -> f64 = std::mem::transmute(code);
            crate::runtime::Value::Float(call())
        } else if f.result.name() == "f32" {
            let call: unsafe extern "C" fn() -> f32 = std::mem::transmute(code);
            crate::runtime::Value::Float32(call())
        } else if let Some(k) =
            crate::numeric::IntegerKind::from_type(&f.result).filter(|k| k.wide())
        {
            let call: unsafe extern "C" fn() -> u128 = std::mem::transmute(code);
            crate::runtime::integer_from_pattern(k, call())
        } else {
            let n = if crate::fip::uses_caller_slot(world, f) {
                let inner_size = crate::fip::box_inner(world, &f.result)
                    .and_then(|t| Layout::of(world, t).ok())
                    .map_or(8u64, |l| u64::from(l.size));
                let slot = crate::fip::native_runtime::vesper_box_alloc(inner_size);
                let call: unsafe extern "C" fn(u64) -> i64 = std::mem::transmute(code);
                call(slot)
            } else {
                let call: unsafe extern "C" fn() -> i64 = std::mem::transmute(code);
                call()
            };
            if crate::fip::is_box_type(world, &f.result) {
                crate::layout::decode(world, &f.result, &n.to_le_bytes())?
            } else if f.result.name() == "bool" {
                crate::runtime::Value::Bool(n != 0)
            } else if f.result == Type::unit() || f.result.name() == "Unit" {
                crate::runtime::Value::Tuple(vec![])
            } else {
                if let Some(k) = crate::numeric::IntegerKind::from_type(&f.result) {
                    crate::runtime::integer_from_word(k, n as u64)
                } else {
                    crate::runtime::Value::Int(n)
                }
            }
        }
    };
    finish_jit_call()?;
    Ok(value)
}

pub(crate) fn finish_jit_call() -> Result<(), String> {
    let sequences = crate::seq::native_runtime::finish();
    crate::regions::native_runtime::finish().map_err(|e| format!("native region fault: {e}"))?;
    crate::tiled::native_runtime::finish().map_err(|e| format!("native tiled fault: {e}"))?;
    crate::fip::native_runtime::finish();
    sequences
}
pub fn object(world: &World, entry: &str) -> Result<(Vec<u8>, String), String> {
    object_for_target(world, entry, None)
}
pub fn object_for_target(
    world: &World,
    entry: &str,
    target: Option<&str>,
) -> Result<(Vec<u8>, String), String> {
    object_with_options(world, entry, target, true)
}
pub fn object_with_options(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
) -> Result<(Vec<u8>, String), String> {
    object_with_observer(world, entry, target, optimize, None)
}

/// Compile an AOT script against checked declarations with stable native
/// export symbols. Imported bodies are absent from the caller's world.
pub fn script_caller_object(
    world: &World,
    entry: &str,
    target: Option<&str>,
    imports: &BTreeMap<String, String>,
) -> Result<Vec<u8>, String> {
    script_caller_object_with_templates(world, entry, target, imports, None)
}

/// Compile an AOT caller with portable bodies from its package libraries.
pub fn script_caller_object_with_templates(
    world: &World,
    entry: &str,
    target: Option<&str>,
    imports: &BTreeMap<String, String>,
    templates: Option<&crate::packages::script::NativeTemplates>,
) -> Result<Vec<u8>, String> {
    let isa = object_isa_optimized(world, target, true)?;
    fn compile_caller(
        m: &mut impl Module,
        world: &World,
        entry: &str,
        imports: &BTreeMap<String, String>,
        templates: Option<&crate::packages::script::NativeTemplates>,
    ) -> Result<String, String> {
        compile_entry_with_templates(
            m,
            crate::check::IrInput::from_world(world),
            entry,
            true,
            None,
            None,
            CodegenOptions {
                source_locations: false,
                emit_clif_text: false,
                function_sections: false,
            },
            EntryEffects::Handled,
            DefinitionLinkage::Object,
            imports,
            templates,
        )
        .map(|(_, clif)| clif)
    }
    if windows::is_windows(isa.triple()) {
        return windows::emit_with(isa, "vesper", |m| {
            compile_caller(m, world, entry, imports, templates)
        })
        .map(|(bytes, _)| bytes);
    }
    let mut module = elf::ObjectModule::for_emission(isa, elf::MODULE_NAME, true)?;
    compile_caller(&mut module, world, entry, imports, templates)?;
    module.emit().map_err(|e| e.to_string())
}
/// The ISA (target and codegen flags) object emission compiles with. The
/// stack verifier measures frames with exactly this ISA.
pub fn object_isa(
    target: Option<&str>,
) -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, String> {
    isa_with_flags(target, false, false)
}
/// [`object_isa`] for `world`: NaN canonicalisation is enabled when the
/// program has a DetFloat function ([`needs_nan_canonicalization`]).
pub fn object_isa_for(
    world: &World,
    target: Option<&str>,
) -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, String> {
    isa_with_flags(target, needs_nan_canonicalization(world), false)
}
/// [`object_isa_for`] for an optimized build: Cranelift runs at
/// `opt_level=speed` when `optimize` is on, for library objects
/// ([`export::object`], #931) and executable objects (#959). The stack
/// verifier recompiles emitted functions with this ISA.
pub fn object_isa_optimized(
    world: &World,
    target: Option<&str>,
    optimize: bool,
) -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, String> {
    isa_with_flags(target, needs_nan_canonicalization(world), optimize)
}
/// CPU features an explicit `--target` uses beyond the target's baseline
/// ([`set_target_features`]).
static TARGET_FEATURES: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

/// Use the CPU features `list` (comma-separated, Rust's names, as in
/// cargo's `CARGO_CFG_TARGET_FEATURE`) for every later explicit-target
/// build in this process. A build without `--target` uses the host's own
/// features. The port harness passes the outer cargo build's features, so
/// a port's object is built for the same CPU as the Rust it is measured
/// against (`-C target-cpu=native` for both, or the baseline for both).
pub fn set_target_features(list: &str) {
    let features = list
        .split(',')
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .map(str::to_owned)
        .collect();
    if let Ok(mut current) = TARGET_FEATURES.write() {
        *current = features;
    }
}

/// The Cranelift ISA setting for the Rust target feature `feature`.
fn cranelift_feature(feature: &str) -> Option<&'static str> {
    Some(match feature {
        "sse3" => "has_sse3",
        "ssse3" => "has_ssse3",
        "sse4.1" => "has_sse41",
        "sse4.2" => "has_sse42",
        "popcnt" => "has_popcnt",
        "avx" => "has_avx",
        "avx2" => "has_avx2",
        "fma" => "has_fma",
        "bmi1" => "has_bmi1",
        "bmi2" => "has_bmi2",
        "lzcnt" => "has_lzcnt",
        "cmpxchg16b" => "has_cmpxchg16b",
        "avx512f" => "has_avx512f",
        "avx512vl" => "has_avx512vl",
        "avx512dq" => "has_avx512dq",
        "avx512bitalg" => "has_avx512bitalg",
        "avx512vbmi" => "has_avx512vbmi",
        "lse" => "has_lse",
        "paca" => "has_pauth",
        "fp16" => "has_fp16",
        _ => return None,
    })
}

fn isa_with_flags(
    target: Option<&str>,
    canonicalize_nans: bool,
    speed: bool,
) -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, String> {
    let mut flags = settings::builder();
    // `i128`/`u128` parameters and results pass as register pairs, as
    // rustc and clang pass them (SH2 lane 2, #1174). Signatures without
    // them are unchanged.
    flags
        .set("enable_llvm_abi_extensions", "true")
        .map_err(|e| e.to_string())?;
    flags.set("is_pic", "true").map_err(|e| e.to_string())?;
    if speed {
        flags.set("opt_level", "speed").map_err(|e| e.to_string())?;
    }
    if canonicalize_nans {
        flags
            .set("enable_nan_canonicalization", "true")
            .map_err(|e| e.to_string())?;
    }
    let builder = if let Some(target) = target {
        let triple: target_lexicon::Triple =
            target.parse().map_err(|e| format!("invalid target: {e}"))?;
        if !matches!(
            triple.architecture,
            target_lexicon::Architecture::X86_64
                | target_lexicon::Architecture::Aarch64(_)
                | target_lexicon::Architecture::Riscv64(_)
        ) {
            return Err("native targets must be x86_64, AArch64 or RISC-V 64".into());
        }
        let mut builder = cranelift_codegen::isa::lookup(triple).map_err(|e| e.to_string())?;
        for feature in TARGET_FEATURES.read().map_err(|e| e.to_string())?.iter() {
            // A feature this target's ISA has no setting for (or Cranelift
            // does not use) changes nothing, as for rustc.
            if let Some(setting) = cranelift_feature(feature) {
                let _ = builder.enable(setting);
            }
        }
        builder
    } else {
        cranelift_native::builder().map_err(str::to_string)?
    };
    if builder.triple().operating_system == target_lexicon::OperatingSystem::Windows {
        // Windows grows the stack one guard page at a time. Touch each page
        // before allocating large native frames, without a runtime libcall.
        flags
            .set("enable_probestack", "true")
            .map_err(|e| e.to_string())?;
        flags
            .set("probestack_strategy", "inline")
            .map_err(|e| e.to_string())?;
    }
    if matches!(
        builder.triple().operating_system,
        target_lexicon::OperatingSystem::Linux
            | target_lexicon::OperatingSystem::Darwin(_)
            | target_lexicon::OperatingSystem::MacOSX(_)
    ) {
        // The hosted Unix object writers do not publish Cranelift's
        // per-function unwind records. Windows publishes them in .pdata/.xdata.
        flags
            .set("unwind_info", "false")
            .map_err(|e| e.to_string())?;
    }
    let isa = builder
        .finish(settings::Flags::new(flags))
        .map_err(|e| e.to_string())?;
    Ok(isa)
}
/// [`object_with_options`] that also hands every emitted Cranelift function
/// to `observer` (the integration-B verifier hook). With `None` it is
/// exactly `object_with_options`.
pub fn object_with_observer(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
) -> Result<(Vec<u8>, String), String> {
    object_instrumented(world, entry, target, optimize, observer, None)
}
type ObjectWithMachineCode = (Vec<u8>, String, elf::MachineCode);

/// Lane 27: [`object_with_observer`] with a caller-built ISA, so
/// [`freestanding`] can emit `riscv64imac-unknown-none-elf` and
/// `aarch64-unknown-none` objects without widening [`object_isa`]'s hosted
/// target check. The caller owns every flag of `isa`. An entry whose only
/// effects are `Fail` instances is accepted and takes the hidden
/// failure-record pointer as its last parameter. The result carries the
/// machine code.
pub(crate) fn object_for_isa_with_machine_code(
    world: &World,
    entry: &str,
    isa: std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>,
    optimize: bool,
    observer: &mut dyn FnMut(EmittedFunction),
) -> Result<ObjectWithMachineCode, String> {
    object_for_isa_inner(world, entry, isa, optimize, Some(observer), true)
}

fn object_for_isa_inner(
    world: &World,
    entry: &str,
    isa: std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    capture_machine_code: bool,
) -> Result<ObjectWithMachineCode, String> {
    let mut m = elf::ObjectModule::for_emission(isa, elf::MODULE_NAME, false)?;
    if capture_machine_code {
        m.capture_machine_code();
    }
    let (_, clif) = compile_entry(
        &mut m,
        crate::check::IrInput::from_world(world),
        entry,
        optimize,
        observer,
        None,
        CodegenOptions::default(),
        EntryEffects::FailOnly,
        DefinitionLinkage::Object,
        &BTreeMap::new(),
    )?;
    let machine_code = m.take_machine_code();
    let bytes = m.emit().map_err(|e| e.to_string())?;
    Ok((bytes, clif, machine_code))
}
/// [`object_with_options`] for an entry carrying `eff [Trace]` lowered to
/// `vesper_trace_*` runtime imports.
pub fn object_traced_with_options(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
) -> Result<(Vec<u8>, String), String> {
    let isa = object_isa_optimized(world, target, optimize)?;
    let mut m = elf::ObjectModule::for_emission(isa, elf::MODULE_NAME, false)?;
    let (_, clif) = compile_entry(
        &mut m,
        crate::check::IrInput::from_world(world),
        entry,
        optimize,
        None,
        None,
        CodegenOptions::default(),
        EntryEffects::TraceHost,
        DefinitionLinkage::Object,
        &BTreeMap::new(),
    )?;
    let bytes = m.emit().map_err(|e| e.to_string())?;
    Ok((bytes, clif))
}
/// Compile a standalone entry whose effects are closed built-in capabilities
/// (or `Fail` + capabilities) and emit its finalized Cranelift functions to
/// `observer` without linking/finishing an executable object.
pub fn emit_capability_entry(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    observer: &mut dyn FnMut(EmittedFunction),
) -> Result<(), String> {
    let isa = object_isa_optimized(world, target, optimize)?;
    let mut m = host::HostModule::new(isa);
    let _ = compile_entry(
        &mut m,
        crate::check::IrInput::from_world(world),
        entry,
        optimize,
        Some(observer),
        None,
        CodegenOptions::default(),
        EntryEffects::CapabilityOrFail,
        DefinitionLinkage::Object,
        &BTreeMap::new(),
    )?;
    Ok(())
}
/// [`object_with_observer`] with the lane-23 [`Instrument`] hook. With
/// `instrument: None` it is exactly `object_with_observer`.
pub fn object_instrumented(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
) -> Result<(Vec<u8>, String), String> {
    object_with_codegen_options(
        world,
        entry,
        target,
        optimize,
        observer,
        instrument,
        CodegenOptions::default(),
    )
}
/// [`object_instrumented`] with explicit [`CodegenOptions`]. The default
/// options are what every other entry point uses; turning
/// `source_locations` off is for the identity test that shows locations do
/// not change object bytes.
pub fn object_with_codegen_options(
    world: &World,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
) -> Result<(Vec<u8>, String), String> {
    object_from_input(
        crate::check::IrInput::from_world(world),
        entry,
        target,
        optimize,
        observer,
        instrument,
        options,
    )
}

/// Emit a hosted object from the checker's matching world and lowering.
pub fn object_from_input(
    input: crate::check::IrInput<'_>,
    entry: &str,
    target: Option<&str>,
    optimize: bool,
    observer: Option<&mut dyn FnMut(EmittedFunction)>,
    instrument: Option<Instrument<'_>>,
    options: CodegenOptions,
) -> Result<(Vec<u8>, String), String> {
    // Instrumented emission needs the general backend's per-instruction hooks.
    // A single relocatable object can be linked against a separate runtime.
    // For a bundled executable the archive has to be installed locally.
    #[cfg(any(
        all(
            target_os = "linux",
            any(target_arch = "x86_64", target_arch = "aarch64")
        ),
        all(target_os = "macos", target_arch = "aarch64"),
        all(windows, target_arch = "x86_64")
    ))]
    if observer.is_none()
        && instrument.is_none()
        && !input.world().handler_effects.is_empty()
        && (!options.function_sections || crate::native_handlers::runtime_archive().is_some())
    {
        match crate::native_handlers::object(input.world(), entry, target, optimize, options) {
            Ok(product) => return Ok(product),
            Err(crate::native_handlers::HandlerAbiError::Unsupported(_)) => {}
            Err(error) => return Err(error.to_string()),
        }
    }
    let isa = object_isa_optimized(input.world(), target, optimize)?;
    if windows::is_windows(isa.triple()) {
        return windows::object(input, entry, isa, optimize, observer, instrument, options);
    }
    let mut m = elf::ObjectModule::for_emission(isa, elf::MODULE_NAME, options.function_sections)?;
    let (_, clif) = compile(
        &mut m, input, entry, optimize, observer, instrument, options,
    )?;
    let bytes = m.emit().map_err(|e| e.to_string())?;
    Ok((bytes, clif))
}
/// A JIT module compiled once with the lane-23 [`Instrument`] hook, whose
/// zero-argument `i64` entry can be called repeatedly (`vesper fuzz
/// --native-coverage`). Code pointers never escape; calls borrow the owner
/// exclusively and dropping it frees the module after every call returned.
///
/// Crate-private: the hook can embed arbitrary addresses, so only
/// [`crate::native_coverage::NativeCoverage`], which owns the buffer the
/// instrumentation writes and drops it after this owner, constructs one.
pub(crate) struct InstrumentedJit {
    _module: vesper_native_link::Executable,
    code: *const u8,
    _single_thread: std::marker::PhantomData<Rc<()>>,
}
impl InstrumentedJit {
    /// Compile `entry` (no parameters, `i64` result, every effect handled)
    /// and everything it reaches, unoptimized at the IR level, rewriting
    /// each function through `instrument`.
    ///
    /// # Safety
    ///
    /// Every memory access `instrument` inserts must target memory that is
    /// valid for that access for as long as the returned owner can be
    /// [`run`](Self::run), and must not alias Rust data except through
    /// atomics or interior mutability. Cranelift's verifier does not check
    /// embedded addresses.
    pub(crate) unsafe fn compile(
        world: &World,
        entry: &str,
        instrument: Instrument<'_>,
    ) -> Result<Self, String> {
        let f = world.functions.get(entry).ok_or("missing entry function")?;
        if !f.params.is_empty() || f.result.name() != "i64" {
            return Err("instrumented JIT entry must be `fn() -> i64`".into());
        }
        let mut flags = settings::builder();
        // `i128`/`u128` parameters and results pass as register pairs, as
        // rustc and clang pass them (SH2 lane 2, #1174). Signatures without
        // them are unchanged.
        flags
            .set("enable_llvm_abi_extensions", "true")
            .map_err(|e| e.to_string())?;
        flags
            .set("use_colocated_libcalls", "false")
            .map_err(|e| e.to_string())?;
        flags.set("is_pic", "false").map_err(|e| e.to_string())?;
        if needs_nan_canonicalization(world) {
            flags
                .set("enable_nan_canonicalization", "true")
                .map_err(|e| e.to_string())?;
        }
        let isa = cranelift_native::builder()
            .map_err(str::to_string)?
            .finish(settings::Flags::new(flags))
            .map_err(|e| e.to_string())?;
        let mut m = host::HostModule::new(isa);
        let (ids, _) = compile_jit(
            &mut m,
            world,
            entry,
            false,
            None,
            Some(instrument),
            CodegenOptions::default(),
        )?;
        let sig = signature(&m, world, f)?;
        if !sig.params.is_empty()
            || sig.returns.len() != 1
            || sig.returns[0].value_type != types::I64
            || sig.call_conv != m.target_config().default_call_conv
        {
            return Err("instrumented JIT ABI mismatch".into());
        }
        let module = m.link(&jit_runtime_symbols(false))?;
        let code = module.function(ids[entry].as_u32() as usize)?;
        Ok(Self {
            _module: module,
            code,
            _single_thread: std::marker::PhantomData,
        })
    }
    /// Call the entry once.
    pub(crate) fn run(&mut self) -> i64 {
        // SAFETY: compile() checked that the entry takes no arguments and
        // returns one i64 in the host C ABI; the exclusively borrowed owner
        // keeps the executable memory alive and the pointer never escapes.
        // Instrumented accesses are valid by compile()'s safety contract.
        unsafe {
            let call: unsafe extern "C" fn() -> i64 = std::mem::transmute(self.code);
            call()
        }
    }
}

/// The block plan of one graph (#2094, part 6a of #1509): the order the
/// walk lowers its blocks in, the blocks on a cycle, and the blocks it seals
/// as soon as they are lowered.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BlockPlan {
    /// Every block once. An acyclic graph keeps its topological order, and
    /// a graph with a loop takes a reverse postorder from the entry instead.
    /// Blocks with no path from the entry (after a `break` or `return`,
    /// `crate::loops`) come last, in index order.
    pub order: Vec<usize>,
    /// The blocks on a cycle of the reachable graph (a loop body).
    pub cyclic: BTreeSet<usize>,
    /// The blocks sealed when they are lowered: not the entry, not on a
    /// cycle, and every predecessor lowered before them (#1151). The rest
    /// wait for `seal_all_blocks`.
    pub sealed: BTreeSet<usize>,
}

/// The successors of each block of `f`, in terminator order.
pub fn block_targets(f: &crate::ir::FunctionIr) -> Vec<Vec<usize>> {
    use crate::ir::Terminator;
    f.blocks
        .iter()
        .map(|block| match &block.terminator {
            Terminator::Jump { block, .. } => vec![*block],
            Terminator::Branch { yes, no, .. } => vec![*yes, *no],
            Terminator::Match { arms, .. } => arms.iter().map(|(_, b)| *b).collect(),
            _ => vec![],
        })
        .collect()
}

/// The [`BlockPlan`] of a graph whose block `i` jumps to `targets[i]`.
pub fn block_plan(targets: &[Vec<usize>]) -> BlockPlan {
    let mut graph = petgraph::graphmap::DiGraphMap::<usize, ()>::new();
    for id in 0..targets.len() {
        graph.add_node(id);
    }
    for (id, ts) in targets.iter().enumerate() {
        for &target in ts {
            graph.add_edge(id, target, ());
        }
    }
    let mut postorder = vec![];
    let mut dfs = petgraph::visit::DfsPostOrder::new(&graph, 0);
    while let Some(n) = dfs.next(&graph) {
        postorder.push(n);
    }
    let reached = postorder.iter().copied().collect::<BTreeSet<_>>();
    let unreached = (0..targets.len()).filter(|n| !reached.contains(n));
    let mut live = graph.clone();
    for n in unreached.clone() {
        live.remove_node(n);
    }
    let mut order = petgraph::algo::toposort(&live, None).unwrap_or_else(|_| {
        postorder.reverse();
        postorder
    });
    order.extend(unreached);
    // Blocks on a cycle of this graph (a loop body): an operation there
    // can be performed again before its earlier resumption returns.
    let cyclic = petgraph::algo::tarjan_scc(&live)
        .into_iter()
        .filter(|c| c.len() > 1 || live.contains_edge(c[0], c[0]))
        .flatten()
        .collect::<BTreeSet<_>>();
    let mut lowered = vec![false; targets.len()];
    let mut sealed = BTreeSet::new();
    for &i in &order {
        if i != 0
            && !cyclic.contains(&i)
            && graph
                .neighbors_directed(i, petgraph::Direction::Incoming)
                .all(|p| lowered[p])
        {
            sealed.insert(i);
        }
        lowered[i] = true;
    }
    BlockPlan {
        order,
        cyclic,
        sealed,
    }
}
/// A receiver the body hook reads once at entry (`NativeCodegen::entry_views`):
/// a slice or sequence parameter, or a sequence field of a struct parameter.
struct EntryView {
    /// The parameter's index.
    param: usize,
    /// The indexes of the reads that take the receiver, among the graph's
    /// values.
    reads: Vec<u64>,
    /// The byte offset of each field on the way from the parameter to the
    /// sequence field (none for the parameter itself).
    offsets: Vec<u64>,
    /// For a receiver read in a loop's preheader instead (#3132): the
    /// preheader's block and whether the receiver is a slice. `param` is
    /// then its root's index among the graph's locals.
    preheader: Option<(usize, bool)>,
}
#[derive(Clone)]
struct Handler {
    identity: String,
    capabilities: BTreeMap<String, String>,
    effect: Effect,
    state: Option<Variable>,
    /// The open region of a region block (its runtime region id).
    region: Option<Variable>,
    ops: Vec<Clause>,
    captured: BTreeMap<String, Variable>,
    captured_types: BTreeMap<String, Type>,
    state_type: Option<Type>,
    output_type: Type,
    generic_vars: BTreeMap<String, Type>,
    control: HandlerControl,
}
#[derive(Clone)]
struct HandlerControl {
    selector: Variable,
    dispatch: ir::Block,
    returns: Rc<RefCell<Vec<ir::Block>>>,
    /// [`Codegen::cycle_depth`] where the `handle` is installed.
    cycle_depth: usize,
    /// How many graphs enclose the `handle`: its handled body and what is
    /// inlined into it are the graphs from this depth on.
    exits_depth: usize,
    region_depth: usize,
}
#[derive(Clone, Default)]
struct NativeInfo {
    targets: BTreeSet<usize>,
    fields: BTreeMap<i32, NativeInfo>,
}
impl NativeInfo {
    fn merge(&mut self, other: &Self) {
        self.targets.extend(&other.targets);
        for (offset, info) in &other.fields {
            self.fields.entry(*offset).or_default().merge(info);
        }
    }
}
/// Where a closure keeps one captured name from its creation to its calls.
#[derive(Clone, Copy)]
enum CaptureHome {
    /// Address of a scalar lent exclusively until the scope joins.
    Borrowed(Variable),
    /// A copy of an aggregate.
    Slot(ir::StackSlot),
    /// One word: a scalar, a handle, a function tag, or the address a lent
    /// aggregate capture borrows (§4.2). A frontend variable defined where
    /// the closure is made, so the call reads the word from a register
    /// instead of a stack slot (#1278); like the slot it held before, it
    /// keeps the word of the closure made last at that site.
    Word(Variable),
}
#[derive(Clone)]
struct NativeClosure {
    ty: Type,
    target: ClosureTarget,
    captures: Vec<(String, Type, CaptureHome, NativeInfo)>,
    generics: BTreeMap<String, Type>,
    capabilities: BTreeMap<String, String>,
}
#[derive(Clone)]
enum ClosureTarget {
    Function(String),
    Body {
        name: String,
        params: Vec<Param>,
        result: Type,
    },
    Continuation {
        entry: ir::Block,
        landing: Option<fission::Landing>,
        control: HandlerControl,
        reap: Vec<(Rc<GraphScope>, crate::ir::LandingPad)>,
        exits_end: usize,
    },
}
/// A boxed object lent `sink` to a callee inlined for its handler effects
/// (§7.3): the inlined body reads the object in its box's block, so the
/// block lives until the call returns, or until a handler installed outside
/// the call (below `depth`, the handler count at the call) aborts it.
#[derive(Clone, Copy)]
struct LentSinkBlock {
    depth: usize,
    /// The box's block; 0 once freed.
    block: Variable,
    /// The `{data, vtable}` pair lent to the callee; its vtable word is 0
    /// once the callee consumed the object.
    pair: Variable,
}
/// A graph's variables, local types and generic substitution.
type GraphScope = (
    BTreeMap<String, Variable>,
    BTreeMap<String, Type>,
    BTreeMap<String, Type>,
);
/// Where a `return` from a graph's owner continues: its caller's join block
/// (an inlined graph) or the Cranelift return, through `sret` when present.
#[derive(Clone)]
struct ExitTarget {
    pad: Option<crate::ir::LandingPad>,
    owner: String,
    join: Option<ir::Block>,
    sret: Option<ir::Value>,
    result: Type,
    /// The sequence and string slots this graph frees on exit
    /// ([`crate::fip::seq_drop_plan`]).
    drops: Vec<SeqDropSlot>,
    /// The writes of this graph that free what they replace, by (block,
    /// instruction) ([`crate::fip::replace_drops`]).
    replace: BTreeSet<(usize, usize)>,
    /// `try_get` reads of this graph that its `match` consumes without an
    /// `Option` in memory ([`seq_native::fused_reads`]).
    fused: BTreeMap<crate::ir::ValueId, Option<seq_native::FusedRead>>,
    /// Header words of sequences read once before a loop that keeps them
    /// ([`crate::bounds_hoist::header_hoists`]), by handle and offset.
    header_words: BTreeMap<(ir::Value, i32), ir::Value>,
    /// The boxes this graph owns at each instruction that can abort it
    /// ([`crate::fip::fail_exit_drops`]), dropped when a `Fail` leaves it.
    fail_drops: Rc<BTreeMap<(usize, usize), Vec<crate::fip::FipDrop>>>,
    /// The (block, instruction) being emitted.
    at: Option<(usize, usize)>,
    /// The graph's value registers and its scope, to emit those drops from
    /// a callee inlined into it.
    registers: Rc<BTreeMap<crate::ir::ValueId, Variable>>,
    scope: Rc<GraphScope>,
    /// The words this graph passes to its join instead of an enum's address
    /// ([`aggregates::EnumShape`], #1330).
    scalar: Option<aggregates::EnumShape>,
}
struct Codegen<'a, 'b, M: Module> {
    worker_cell: Option<fission::WorkerCell>,
    b: FunctionBuilder<'a>,
    m: &'b mut M,
    world: &'b World,
    ids: &'b BTreeMap<String, FuncId>,
    program: &'b crate::ir::Program,
    /// View and handle pointers of borrowed parameters whose header words
    /// are invariant for the whole call ([`crate::bounds_hoist::stable_views`]).
    invariant_headers: BTreeSet<ir::Value>,
    capabilities: BTreeMap<String, String>,
    next_capability: u64,
    closures: Vec<NativeClosure>,
    infos: BTreeMap<ir::Value, NativeInfo>,
    variable_infos: BTreeMap<u32, NativeInfo>,
    pointer_parents: BTreeMap<ir::Value, (ir::Value, i32)>,
    vars: BTreeMap<String, Variable>,
    local_types: BTreeMap<String, Type>,
    generic_vars: BTreeMap<String, Type>,
    pointers: BTreeMap<u32, Variable>,
    /// Variables bound to an element view (§13) of a `u8`, `bool` or `u32`
    /// element: every read loads the element and every write stores it, at
    /// its width (the element's address variable and its type).
    narrow_homes: BTreeMap<u32, (Variable, Type)>,
    handlers: Vec<Handler>,
    worker_operations: native_pulse::Operations,
    // Lexically open, including handlers suspended while a clause runs.
    open_regions: Vec<Variable>,
    /// The graphs being emitted, innermost last: the targets of `return`
    /// ([`crate::ir::Op::Exit`]) by lowered function or closure name.
    exits: Vec<ExitTarget>,
    inline_depth: usize,
    /// How many loops of the graphs being emitted enclose the current
    /// block. A handler records its own depth; an operation performed at a
    /// greater depth can run again before its earlier resumption returns.
    cycle_depth: usize,
    /// The `Op::Indirect` being lowered is a handler clause's tail call
    /// (`emit(v, k) => k(v)`): a resumption there returns the clause's
    /// result unchanged ([`Codegen::invoke_continuation`]).
    tail_call: bool,
    /// Boxed objects lent `sink` to callees inlined for their handler
    /// effects ([`LentSinkBlock`]), innermost call last.
    sink_blocks: Vec<LentSinkBlock>,
    /// The failure-record pointer of a `fail_only` function being compiled,
    /// with the error type of each of its `Fail` instances.
    fail_record: Option<(ir::Value, Vec<Type>)>,
    /// Caller-supplied `$caller_slot` buffer pointer when compiling an `@fip`
    /// function that constructs its returned `Box[T]` via `Box::new_in_caller`.
    caller_slot: Option<ir::Value>,
    /// ReuseSlot pointers unpacked from `Op::Bind` (`(bind_dest, slot_index)` -> `Variable`).
    reuse_slots: BTreeMap<(crate::ir::ValueId, usize), Variable>,
    /// Scalar locals kept in registers on the optimize path
    /// ([`register_locals`]): a place use spills them to a scratch slot.
    register_locals: BTreeSet<u32>,
    /// Variables a specialized call or a closure invocation binds for the
    /// parameters (and a closure's captures) of the graph it inlines
    /// (#1278). They belong to that graph, so it may keep them in
    /// registers like its own locals, unlike the names a nested control
    /// graph shares with its enclosing one.
    bound_params: BTreeSet<u32>,
    /// Small enum results passed as words across a specialized call
    /// ([`aggregates::EnumShape`], #1330).
    scalar_enums: aggregates::ScalarEnumState,
    /// Copy-struct locals kept as one variable per word on the optimize
    /// path ([`aggregates::Split`]).
    /// Keyed by the local's own variable, so a specialized callee's local
    /// of the same name is a different entry.
    split: BTreeMap<u32, aggregates::Split>,
    /// Selected caller-slot source for the active `Op::Call`, if optimized by Stage 4.
    current_call_slot: Option<crate::fip::CallSlot>,
    /// True while emitting code for an `@fip` function (prevents emitting non-FIP drops/frees).
    in_fip_fn: bool,
    /// Binding a borrowed `match` scrutinee ([`crate::fip::borrowed_scrutinees`]):
    /// no `Box` is freed and nothing is dropped.
    borrowed_bind: bool,
    trace_fail: Option<ir::Value>,
    trace_entry: Option<(String, FuncId)>,
    /// Present only while compiling a suspending session entry: external
    /// operations park instead of resolving to a lexical handler.
    session: Option<session::SessionCodegen>,
    /// Spans of `eff [ConstDenorm]` code, whose float operations flush
    /// subnormal operands and results to zero.
    denorm: &'b [crate::ast::Span],
    /// Attach source byte offsets to emitted instructions.
    source_locations: bool,
    /// The location instructions are currently emitted at.
    srcloc: ir::SourceLoc,
    /// Read only an instruction's operands from their frontend variables
    /// instead of every IR value of the graph (optimized builds, #931).
    /// Reading every value at every instruction gives each block a phi for
    /// each value of the graph, which inlining makes quadratic.
    operands_only: bool,
    /// The internal calling conventions of this compilation ([`NativeAbi`]).
    abi: &'b NativeAbi,
    /// The convention of the function being compiled.
    own_abi: FnAbi,
    /// The local buffer a register-result function builds its value in.
    result_buffer: Option<ir::Value>,
    /// Type arguments of the next [`Codegen::call_function_into`], which
    /// otherwise reads them from its call site: a call through an effectful
    /// vtable slot names the selected conformance method directly
    /// ([`Codegen::dyn_call_effectful`]).
    forced_call_vars: Option<BTreeMap<String, Type>>,
    /// The slot an optimized out-of-bounds `try_set` writes instead of the
    /// sequence (#1151), created by the first such store.
    discard_slot: Option<ir::StackSlot>,
    /// Element views (§13) of elements stored in fewer than 8 bytes, lent
    /// through a word of scratch: (scratch, element address, element type),
    /// written back when the call or place primitive that borrows them ends.
    element_writebacks: Vec<(ir::Value, ir::Value, Type)>,
    /// The 128-bit divisions emitted so far, for
    /// [`wide_native::fuse_wide_divisions`] once the function is built.
    wide_divisions: Vec<wide_native::WideDivision>,
}
/// The most place re-entries one hook request may make
/// ([`Codegen::walk_instruction`]).
const WALK_REENTRIES: usize = 64;
/// The graph walk's plans for one instruction, lent to a hook
/// ([`crate::codegen_swap::walk::plan`]).
#[derive(Clone, Copy)]
struct WalkPlans {
    hoisted: bool,
    homed: bool,
    split_source: bool,
    array: bool,
    bound_early: bool,
    placed: bool,
}
/// The walk's maps, lent to a hook for one request.
struct WalkMaps<'r> {
    pointers: &'r BTreeMap<u32, Variable>,
    narrow: &'r BTreeMap<u32, (Variable, Type)>,
    registers: &'r BTreeSet<u32>,
    split: &'r BTreeMap<u32, aggregates::Split>,
    operands: Vec<Option<u32>>,
}
impl crate::codegen_swap::walk::Maps for WalkMaps<'_> {
    fn home(&self, var: u32) -> Option<u32> {
        self.pointers.get(&var).map(|v| v.as_u32())
    }
    fn narrow(&self, var: u32) -> bool {
        self.narrow.contains_key(&var)
    }
    fn register(&self, var: u32) -> bool {
        self.registers.contains(&var)
    }
    fn split_words(&self, var: u32) -> Vec<u32> {
        self.split
            .get(&var)
            .map(|s| s.leaves.iter().map(|l| l.var.as_u32()).collect())
            .unwrap_or_default()
    }
    fn operand_var(&self, index: usize) -> Option<u32> {
        self.operands.get(index).copied().flatten()
    }
}
/// The Cranelift source location of source byte `offset`. Locations are
/// byte offsets into the checked module's source; the all-ones value is
/// Cranelift's "no location", so larger offsets saturate below it.
/// Graphs with more values than this read only each instruction's operands
/// from their variables even when unoptimized ([`Codegen::ir_graph_at`]).
const FULL_REFRESH_VALUES: usize = 256;
fn source_loc(offset: usize) -> ir::SourceLoc {
    ir::SourceLoc::new(
        u32::try_from(offset)
            .unwrap_or(u32::MAX - 1)
            .min(u32::MAX - 1),
    )
}
/// The source byte offset Cranelift instruction `inst` of `function` was
/// emitted for, when the backend attached one ([`CodegenOptions`]).
pub fn source_offset(function: &ir::Function, inst: ir::Inst) -> Option<usize> {
    if inst.as_u32() as usize >= function.dfg.num_insts() {
        return None;
    }
    let loc = function.srcloc(inst);
    (!loc.is_default()).then(|| loc.bits() as usize)
}
/// Code-generation switches that do not change machine code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CodegenOptions {
    /// Attach the source byte offset of the Place-IR instruction (or source
    /// expression) each Cranelift instruction was lowered from as its
    /// Cranelift `SourceLoc` (lane 23, #346). Locations appear in CLIF text
    /// as `@xxxx` and in [`EmittedFunction::function`]; object bytes do not
    /// change, because no debug information is emitted.
    pub source_locations: bool,
    /// Collect the textual CLIF alongside the object.
    pub emit_clif_text: bool,
    /// Give each native function its own section when the object writer supports it.
    pub function_sections: bool,
}
impl Default for CodegenOptions {
    fn default() -> Self {
        Self {
            source_locations: true,
            emit_clif_text: true,
            function_sections: false,
        }
    }
}
impl<'a, 'b, M: Module> Codegen<'a, 'b, M> {
    #[allow(clippy::too_many_arguments)]
    fn new(
        b: FunctionBuilder<'a>,
        m: &'b mut M,
        world: &'b World,
        ids: &'b BTreeMap<String, FuncId>,
        program: &'b crate::ir::Program,
        denorm: &'b [crate::ast::Span],
        source_locations: bool,
        operands_only: bool,
        abi: &'b NativeAbi,
    ) -> Self {
        Self {
            worker_cell: None,
            b,
            m,
            world,
            ids,
            program,
            invariant_headers: BTreeSet::new(),
            capabilities: BTreeMap::new(),
            next_capability: 0,
            closures: vec![],
            infos: BTreeMap::new(),
            variable_infos: BTreeMap::new(),
            pointer_parents: BTreeMap::new(),
            vars: BTreeMap::new(),
            local_types: BTreeMap::new(),
            generic_vars: BTreeMap::new(),
            pointers: BTreeMap::new(),
            narrow_homes: BTreeMap::new(),
            handlers: vec![],
            worker_operations: BTreeMap::new(),
            open_regions: vec![],
            exits: vec![],
            inline_depth: 0,
            cycle_depth: 0,
            tail_call: false,
            sink_blocks: vec![],
            fail_record: None,
            caller_slot: None,
            reuse_slots: BTreeMap::new(),
            register_locals: BTreeSet::new(),
            bound_params: BTreeSet::new(),
            scalar_enums: Default::default(),
            split: BTreeMap::new(),
            current_call_slot: None,
            in_fip_fn: false,
            borrowed_bind: false,
            trace_fail: None,
            trace_entry: None,
            session: None,
            denorm,
            source_locations,
            srcloc: ir::SourceLoc::default(),
            operands_only,
            abi,
            own_abi: FnAbi::default(),
            result_buffer: None,
            forced_call_vars: None,
            discard_slot: None,
            element_writebacks: vec![],
            wide_divisions: vec![],
        }
    }
}

impl<M: Module> Codegen<'_, '_, M> {
    /// Whether float operations at `span` run under `eff [ConstDenorm]`.
    fn flushes(&self, span: &crate::ast::Span) -> bool {
        crate::capability_effects::flushes_subnormals(self.denorm, span)
    }
    /// Software flush-to-zero of a float value when `flush` holds: a
    /// subnormal (magnitude below the kind's `MIN_POSITIVE`) becomes a zero
    /// of the same sign. Other values pass through.
    fn flush(&mut self, flush: bool, v: ir::Value) -> ir::Value {
        let ty = self.b.func.dfg.value_type(v);
        if !flush || !is_float_type(ty) {
            return v;
        }
        // SH4 swap point (#1285): the `numeric` hook may emit the flush.
        if let Some(r) = self.swap_numeric(
            crate::codegen_swap::numeric::FLOAT_FLUSH,
            &[crate::codegen_swap::word(v)],
        ) {
            return r;
        }
        let magnitude = self.b.ins().fabs(v);
        let smallest = if ty == types::F32 {
            self.b.ins().f32const(f32::MIN_POSITIVE)
        } else {
            self.b.ins().f64const(f64::MIN_POSITIVE)
        };
        let tiny = self.b.ins().fcmp(FloatCC::LessThan, magnitude, smallest);
        let zero = self.float_const(ty, 0.0);
        let signed_zero = self.b.ins().fcopysign(zero, v);
        self.b.ins().select(tiny, signed_zero, v)
    }
    fn info(&self, value: ir::Value) -> NativeInfo {
        self.infos
            .get(&value)
            .or_else(|| self.infos.get(&self.b.func.dfg.resolve_aliases(value)))
            .cloned()
            .unwrap_or_default()
    }
    fn write_info(&mut self, value: ir::Value, info: NativeInfo) {
        self.infos.insert(value, info.clone());
        if let Some((parent, offset)) = self.pointer_parents.get(&value).copied() {
            let mut updated = self.info(parent);
            updated.fields.insert(offset, info);
            self.write_info(parent, updated);
        }
    }
    fn def_var(&mut self, variable: Variable, value: ir::Value) {
        self.note_def(variable, value);
        self.b.def_var(variable, value);
        self.def_homes(variable, value);
    }
    /// The facts a definition of `variable` adds (no code).
    fn note_def(&mut self, variable: Variable, value: ir::Value) {
        let info = self.info(value);
        self.variable_infos
            .entry(variable.as_u32())
            .or_default()
            .merge(&info);
    }
    /// Whether `variable` lives only in its Cranelift variable: no
    /// narrow element home and no pointer to store through.
    fn plain_var(&self, variable: Variable) -> bool {
        !self.narrow_homes.contains_key(&variable.as_u32())
            && !self.pointers.contains_key(&variable.as_u32())
    }
    /// [`Self::def_var`] of a plain local, emitted by the `scalar` hook's
    /// `WRITE_LOCAL` when one is installed (SH4 lane 6, #1280).
    fn def_local(&mut self, variable: Variable, value: ir::Value) {
        use crate::codegen_swap::{scalar, word};
        if self.plain_var(variable)
            && self
                .swap_scalar_words(
                    scalar::WRITE_LOCAL,
                    &[u64::from(variable.as_u32()), word(value)],
                )
                .is_some()
        {
            self.note_def(variable, value);
            return;
        }
        self.def_var(variable, value);
    }
    /// A fresh variable of `value`'s type defined as `value`, declared and
    /// defined by the `scalar` hook's `BIND_LOCAL` when one is installed.
    fn bind_local(&mut self, value: ir::Value) -> Variable {
        use crate::codegen_swap::{scalar, word};
        if let Some(results) = self.swap_scalar_words(scalar::BIND_LOCAL, &[word(value)])
            && let [var] = results[..]
            && let Ok(var) = u32::try_from(var)
        {
            let var = Variable::from_u32(var);
            self.note_def(var, value);
            self.def_homes(var, value);
            return var;
        }
        let var = self.b.declare_var(self.b.func.dfg.value_type(value));
        self.def_var(var, value);
        var
    }
    /// [`Self::use_var`] of a plain local then [`Self::coerce`] to `ty`, by
    /// the `scalar` hook's `READ_LOCAL` when one is installed; `None` (no
    /// hook, a decline, or a type the request does not carry) leaves the
    /// read to the Rust code.
    fn read_local(&mut self, variable: Variable, ty: &Type) -> Option<ir::Value> {
        use crate::codegen_swap::{scalar, value_of};
        if !self.plain_var(variable) || matches!(ty, Type::Function { .. }) {
            return None;
        }
        let layout = Layout::of(self.world, ty).ok()?;
        if layout.aggregate() || wide_native::is_wide(ty) {
            return None;
        }
        let kind = match crate::numeric::IntegerKind::from_type(ty) {
            Some(k) if k.wide() => return None,
            Some(k) if k.bits() < 64 => scalar::kind_word(k)?,
            _ => 0,
        };
        let results =
            self.swap_scalar_words(scalar::READ_LOCAL, &[u64::from(variable.as_u32()), kind])?;
        let [value, raw] = results[..] else {
            crate::codegen_swap::record("READ_LOCAL answers [value, raw]".into());
            return None;
        };
        let value = value_of(&[value]).ok()?;
        let raw = value_of(&[raw]).ok()?;
        debug_assert!(
            self.b.func.dfg.value_is_valid(raw),
            "READ_LOCAL's raw value is not of this function"
        );
        let mut info = self.info(raw);
        if let Some(stored) = self.variable_infos.get(&variable.as_u32()) {
            info.merge(stored);
        }
        self.infos.insert(raw, info);
        Some(value)
    }
    /// The narrow home and pointer stores of a definition of `variable`.
    fn def_homes(&mut self, variable: Variable, value: ir::Value) {
        if let Some((address, elem)) = self.narrow_homes.get(&variable.as_u32()).cloned() {
            let pointer = self.b.use_var(address);
            // The element is stored at its width; a failure here is a type
            // the view's binding already accepted.
            let _ = self.seq_store_elem(pointer, value, &elem);
        }
        if let Some(address) = self.pointers.get(&variable.as_u32()).copied() {
            let pointer = self.b.use_var(address);
            self.b.ins().store(ir::MemFlags::new(), value, pointer, 0);
            self.write_info(pointer, self.info(value));
        }
    }
    fn use_var(&mut self, variable: Variable) -> ir::Value {
        if let Some((address, elem)) = self.narrow_homes.get(&variable.as_u32()).cloned() {
            let pointer = self.b.use_var(address);
            if let Ok(value) = self.seq_load_elem(pointer, &elem) {
                return value;
            }
        }
        let mut value = self.b.use_var(variable);
        if let Some(address) = self.pointers.get(&variable.as_u32()).copied() {
            let pointer = self.b.use_var(address);
            let ty = self.b.func.dfg.value_type(value);
            value = self.b.ins().load(ty, ir::MemFlags::new(), pointer, 0);
        }
        let mut info = self.info(value);
        if let Some(stored) = self.variable_infos.get(&variable.as_u32()) {
            info.merge(stored);
        }
        self.infos.insert(value, info);
        value
    }
    fn set_pointer(&mut self, variable: Variable, pointer: ir::Value) {
        let address = self.b.declare_var(self.b.func.dfg.value_type(pointer));
        self.b.def_var(address, pointer);
        self.pointers.insert(variable.as_u32(), address);
    }
    fn pointer(&mut self, variable: Variable) -> Option<ir::Value> {
        let address = self.pointers.get(&variable.as_u32()).copied()?;
        Some(self.b.use_var(address))
    }
    fn edge_info(&mut self, block: ir::Block, args: &[ir::BlockArg]) {
        for (param, arg) in self.b.block_params(block).to_vec().into_iter().zip(args) {
            if let ir::BlockArg::Value(value) = arg {
                let mut info = self.info(param);
                info.merge(&self.info(*value));
                self.infos.insert(param, info);
            }
        }
    }
    fn jump(&mut self, block: ir::Block, args: &[ir::BlockArg]) {
        self.edge_info(block, args);
        self.b.ins().jump(block, args);
    }
    fn branch(
        &mut self,
        condition: ir::Value,
        yes: ir::Block,
        yes_args: &[ir::BlockArg],
        no: ir::Block,
        no_args: &[ir::BlockArg],
    ) {
        self.edge_info(yes, yes_args);
        self.edge_info(no, no_args);
        self.b.ins().brif(condition, yes, yes_args, no, no_args);
    }
    fn callable_shape(a: &Type, b: &Type) -> bool {
        match (a, b) {
            (
                Type::Function {
                    params: a,
                    result: ar,
                    ..
                },
                Type::Function {
                    params: b,
                    result: br,
                    ..
                },
            ) => {
                a.len() == b.len()
                    && a.iter()
                        .zip(b)
                        .all(|((ap, a), (bp, b))| ap == bp && a.to_string() == b.to_string())
                    && ar.to_string() == br.to_string()
            }
            _ => false,
        }
    }
    fn bind_type_evidence(&self, caps: &mut BTreeMap<String, String>, ty: &Type, replace: bool) {
        if let Type::Function { effects, .. } = ty {
            for e in &effects.instances {
                if let Some(label) = &e.label
                    && let Some(id) = self.capabilities.get(&format!("$static:{label}"))
                {
                    let key = format!("$effect:{}", e.name);
                    if replace {
                        caps.insert(key, id.clone());
                    } else {
                        caps.entry(key).or_insert_with(|| id.clone());
                    }
                    caps.insert(format!("$static:{label}"), id.clone());
                }
            }
        }
    }
    fn function_tag(&mut self, function: &str, ty: &Type) -> Result<ir::Value, String> {
        if !self.world.functions[function].generics.is_empty() {
            return Err("first-class generic functions require a concrete wrapper".into());
        }
        let mut caps = BTreeMap::new();
        self.bind_type_evidence(&mut caps, ty, true);
        for e in &self.world.functions[function].effects.instances {
            if let Some(label) = &e.label
                && let Some(id) = caps.get(&format!("$effect:{}", e.name)).cloned()
            {
                caps.insert(format!("$label:{label}"), id);
            }
        }
        let id = self.closures.len() + 1;
        self.closures.push(NativeClosure {
            ty: ty.clone(),
            target: ClosureTarget::Function(function.into()),
            captures: vec![],
            generics: BTreeMap::new(),
            capabilities: caps,
        });
        let tag = self.control_tag(id);
        self.write_info(
            tag,
            NativeInfo {
                targets: BTreeSet::from([id]),
                fields: BTreeMap::new(),
            },
        );
        Ok(tag)
    }
    fn closure_tag(
        &mut self,
        e: &Expr,
        params: &[Param],
        body: &Expr,
    ) -> Result<ir::Value, String> {
        let ty = self.ty(e);
        let Type::Function {
            params: typed,
            result,
            ..
        } = &ty
        else {
            return Err("native closure lacks a concrete arrow type".into());
        };
        let mut actual = params.to_vec();
        for (p, (pass, t)) in actual.iter_mut().zip(typed) {
            p.pass = *pass;
            p.ty = t.clone();
        }
        let mut free = crate::check::free_names(body);
        for p in params {
            free.remove(&p.name);
        }
        let mut captures = vec![];
        // A lent closure (§4.2) borrows its aggregate captures for the
        // call: its word is the caller's address, not a copy. A word-sized
        // capture lives in a variable (`CaptureHome::Word`), and only an
        // owned aggregate copy needs a slot.
        let lent = self
            .world
            .lent_closures
            .get(&crate::ir::nested_name("closure", &body.span))
            .cloned()
            .unwrap_or_default();
        for name in free {
            if let Some(var) = self.vars.get(&name).copied() {
                let ty = self.local_types[&name].clone();
                let layout = Layout::of(self.world, &ty)?;
                if !layout.aggregate()
                    && self
                        .world
                        .scoped_writes
                        .get(&crate::ir::nested_name("closure", &body.span))
                        .is_some_and(|writes| writes.contains(&name))
                {
                    let address = self
                        .pointers
                        .get(&var.as_u32())
                        .copied()
                        .ok_or("mutable Pulse capture has no address")?;
                    let value = self.use_var(var);
                    captures.push((name, ty, CaptureHome::Borrowed(address), self.info(value)));
                    continue;
                }
                if !layout.aggregate() || lent.contains(&name) {
                    let value = self.use_var(var);
                    let word = self.b.declare_var(self.b.func.dfg.value_type(value));
                    self.b.def_var(word, value);
                    captures.push((name, ty, CaptureHome::Word(word), self.info(value)));
                    continue;
                }
                let (slot, pointer) = self.capture_slot(layout.size);
                let value = self.use_var(var);
                self.store(pointer, value, &ty)?;
                captures.push((name, ty, CaptureHome::Slot(slot), self.info(value)));
            }
        }
        let mut caps = self.capabilities.clone();
        self.bind_type_evidence(&mut caps, &ty, true);
        let id = self.closures.len() + 1;
        self.closures.push(NativeClosure {
            ty: ty.clone(),
            target: ClosureTarget::Body {
                name: crate::ir::nested_name("closure", &body.span),
                params: actual,
                result: *result.clone(),
            },
            captures,
            generics: self.generic_vars.clone(),
            capabilities: caps,
        });
        let tag = self.control_tag(id);
        self.write_info(
            tag,
            NativeInfo {
                targets: BTreeSet::from([id]),
                fields: BTreeMap::new(),
            },
        );
        Ok(tag)
    }
    fn qualify_tag(&mut self, tag: ir::Value, ty: &Type) -> ir::Value {
        let mut result = tag;
        let targets = self.info(tag).targets;
        let mut mapped = targets.clone();
        let descriptors = self.closures.clone();
        for (index, mut closure) in descriptors.into_iter().enumerate() {
            if !targets.is_empty() && !targets.contains(&(index + 1)) {
                continue;
            }
            if !Self::callable_shape(&closure.ty, ty) {
                continue;
            }
            let mut caps = closure.capabilities.clone();
            self.bind_type_evidence(&mut caps, ty, false);
            if let ClosureTarget::Function(name) = &closure.target {
                for e in &self.world.functions[name].effects.instances {
                    if let Some(label) = &e.label
                        && let Some(id) = caps.get(&format!("$effect:{}", e.name)).cloned()
                    {
                        caps.insert(format!("$label:{label}"), id);
                    }
                }
            }
            if closure.capabilities == caps {
                continue;
            }
            closure.capabilities = caps;
            closure.ty = ty.clone();
            let id = self.closures.len() + 1;
            self.closures.push(closure);
            mapped.remove(&(index + 1));
            mapped.insert(id);
            result = self.qualify_select(tag, index + 1, id, result);
        }
        if !mapped.is_empty() {
            self.write_info(
                result,
                NativeInfo {
                    targets: mapped,
                    fields: BTreeMap::new(),
                },
            );
        }
        result
    }
    fn invoke_tag(
        &mut self,
        tag: ir::Value,
        ty: &Type,
        args: &[Arg],
        site: &Expr,
    ) -> Result<ir::Value, String> {
        let tail = std::mem::take(&mut self.tail_call);
        let normalized = crate::numeric::default_type(ty);
        let ty = &normalized;
        if self.inline_depth >= MAX_INLINE_DEPTH {
            return Err("recursive closure specialization exceeds 64 inline frames".into());
        }
        let Type::Function { result, params, .. } = ty else {
            return Err("native indirect call lacks an arrow type".into());
        };
        // A checked zero-argument projection on a continuation (which
        // always has a nonempty resume signature) returns Unit.
        let reap = args.is_empty() && !params.is_empty();
        let unit = Type::unit();
        let result = if reap { &unit } else { result.as_ref() };
        let mut prepared = vec![];
        for (index, (arg, (pass, t))) in args.iter().zip(params).enumerate() {
            if *pass == Pass::Inout {
                prepared.push(arg.clone());
                continue;
            }
            // An `in` aggregate is lent for the call, as `call_function`
            // lends it: the body reads it through the caller's address and
            // never writes it, so it is not copied (#1278).
            let value = if *pass == Pass::In
                && Layout::of(self.world, t)?.aggregate()
                && crate::check::Place::from_expr(&arg.expr).is_some()
            {
                self.address(&arg.expr)?
            } else {
                self.expr(&arg.expr)?
            };
            let name = format!("$closure_arg{}_{}", value.as_u32(), index);
            let variable = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(variable, value);
            self.vars.insert(name.clone(), variable);
            self.local_types.insert(name.clone(), t.clone());
            prepared.push(Arg {
                pass: *pass,
                explicit: true,
                projections: Vec::new(),
                expr: Expr {
                    kind: ExprKind::Name(name),
                    span: 0..0,
                },
            });
        }
        let join_ty = {
            let layout = Layout::of(self.world, result)?;
            if layout.aggregate() {
                self.m.target_config().pointer_type()
            } else {
                scalar(result, &[])?
            }
        };
        let join = self.control_join_block(join_ty);
        let descriptors = self.closures.clone();
        let targets = self.info(tag).targets;
        let scope = self.vars.clone();
        let types_scope = self.local_types.clone();
        let generic_scope = self.generic_vars.clone();
        let caps_scope = self.capabilities.clone();
        let mut branches = 0;
        // A tag known to name one closure needs no test (a lent closure,
        // §4.2, is always called this way).
        let single = !targets.is_empty()
            && descriptors
                .iter()
                .enumerate()
                .filter(|(index, c)| {
                    targets.contains(&(index + 1)) && Self::callable_shape(&c.ty, ty)
                })
                .count()
                == 1;
        for (index, closure) in descriptors.into_iter().enumerate() {
            if !targets.is_empty() && !targets.contains(&(index + 1)) {
                continue;
            }
            if !Self::callable_shape(&closure.ty, ty) {
                continue;
            }
            let no = self.dispatch_candidate(tag, index + 1, single);
            self.inline_depth += 1;
            let value = match &closure.target {
                ClosureTarget::Function(name) => {
                    let mut selected = self.capabilities.clone();
                    selected.extend(closure.capabilities.clone());
                    self.capabilities = selected;
                    self.call_function(name, &prepared, site)
                }
                ClosureTarget::Body { name, params, .. } => {
                    self.invoke_closure_body(&closure, name, params, &prepared)
                }
                ClosureTarget::Continuation {
                    reap: pads,
                    landing,
                    control,
                    exits_end,
                    ..
                } if reap => {
                    let value = self.invoke_reap(pads, landing.is_some_and(|l| l.detaches()))?;
                    if let Some(landing) = landing {
                        self.detach_fission(*landing);
                    }
                    // The cleanup bodies can still borrow these slots. Drop
                    // the abandoned segment only after its last access,
                    // leaving the clause's own locals intact.
                    let clause_exits = self.exits.split_off(*exits_end);
                    self.box_drop_abort(control.exits_depth)?;
                    self.seq_drop_exit(control.exits_depth)?;
                    self.exits.extend(clause_exits);
                    Ok(value)
                }
                ClosureTarget::Continuation {
                    entry,
                    control,
                    landing,
                    ..
                } => self.invoke_continuation(*entry, control, result, &prepared, tail, *landing),
            };
            self.inline_depth -= 1;
            let value = value?;
            self.control_jump(join, &[value.into()]);
            branches += 1;
            self.vars = scope.clone();
            self.local_types = types_scope.clone();
            self.generic_vars = generic_scope.clone();
            self.capabilities = caps_scope.clone();
            self.control_switch_block(no);
        }
        self.dispatch_trap(3);
        if branches == 0 {
            return Err("native call has no statically known closure target".into());
        }
        Ok(self.control_switch_param(join, 0))
    }
    fn invoke_reap(
        &mut self,
        pads: &[(Rc<GraphScope>, crate::ir::LandingPad)],
        detached: bool,
    ) -> Result<ir::Value, String> {
        for (scope, pad) in pads {
            for step in &pad.steps {
                if detached && !step.escrow.is_empty() {
                    continue;
                }
                let f = &self.world.functions[&step.function];
                self.vars.clone_from(&scope.0);
                self.local_types.clone_from(&scope.1);
                self.generic_vars.clone_from(&scope.2);
                let ticket = crate::check::Place {
                    root: step.ticket.clone(),
                    path: vec![],
                };
                if let Some(Type::Named(_, types)) = self.local_types.get(&ticket.root) {
                    self.generic_vars.extend(
                        f.generics
                            .iter()
                            .zip(types)
                            .map(|(g, t)| (g.name.clone(), t.clone())),
                    );
                }
                let mut params = f.params.clone();
                let mut args = Vec::new();
                for (place, param) in std::iter::once(&ticket)
                    .chain(&step.arguments)
                    .zip(&mut params)
                {
                    param.ty = substitute(&param.ty, &self.generic_vars);
                    let mut base = place.clone();
                    let expr = if let Some((lo, hi)) = base
                        .path
                        .last()
                        .and_then(|s| crate::check::fission::interval(s))
                    {
                        base.path.pop();
                        let source = ir_place_expr(&base, Span::default());
                        let value = self.expr(&source)?;
                        let lo = self.b.ins().iconst(types::I64, lo as i64);
                        let hi = self.b.ins().iconst(types::I64, hi as i64);
                        let view = self.seq_op(
                            crate::seq::SeqOp::SubSlice,
                            &[value, lo, hi],
                            &[self.ty(&source), Type::named("u64"), Type::named("u64")],
                            &param.ty,
                            None,
                        )?;
                        let name = format!("$reap_view_{}", view.as_u32());
                        let variable = self.bind_local(view);
                        self.vars.insert(name.clone(), variable);
                        self.local_types.insert(name.clone(), param.ty.clone());
                        Expr {
                            kind: ExprKind::Name(name),
                            span: Span::default(),
                        }
                    } else {
                        ir_place_expr(place, Span::default())
                    };
                    args.push(Arg {
                        pass: param.pass,
                        explicit: true,
                        projections: vec![],
                        expr,
                    });
                }
                let closure = NativeClosure {
                    ty: Type::unit(),
                    target: ClosureTarget::Body {
                        name: f.name.clone(),
                        params: params.clone(),
                        result: Type::unit(),
                    },
                    captures: vec![],
                    generics: self.generic_vars.clone(),
                    capabilities: self.capabilities.clone(),
                };
                self.invoke_closure_body(&closure, &f.name, &params, &args)?;
            }
        }
        self.default_value(&Type::unit())
    }
    fn invoke_continuation(
        &mut self,
        entry: ir::Block,
        control: &HandlerControl,
        result: &Type,
        args: &[Arg],
        tail: bool,
        landing: Option<fission::Landing>,
    ) -> Result<ir::Value, String> {
        let mut values = args
            .iter()
            .map(|a| self.expr(&a.expr))
            .collect::<Result<Vec<_>, _>>()?;
        if let Some(landing) = landing {
            values[0] = self.resume_fission(landing, values[0]);
        }
        let layout = Layout::of(self.world, result)?;
        let result_type = if layout.aggregate() {
            self.m.target_config().pointer_type()
        } else {
            scalar(result, &[])?
        };
        if tail {
            // `k(v)` is the clause's result, which is the value of the rest
            // of the `handle`: resume with the clause's own return selector,
            // so the rest returns straight to whoever the clause returns to.
            // Nothing is saved, so the operation may run again (from a loop
            // of the handled body) before this resumption returns.
            let block_args = values
                .iter()
                .copied()
                .map(ir::BlockArg::from)
                .collect::<Vec<_>>();
            self.edge_info(entry, &block_args);
            let mut req = vec![
                u64::from(entry.as_u32()),
                crate::codegen_swap::ty_code(result_type),
            ];
            req.extend(values.iter().map(|v| crate::codegen_swap::word(*v)));
            if let Some([res]) = self.control_words(crate::codegen_swap::control::TAIL_RESUME, &req)
            {
                return Ok(ir::Value::from_u32(res as u32));
            }
            self.b.ins().jump(entry, &block_args);
            let unreachable = self.b.create_block();
            self.b.append_block_param(unreachable, result_type);
            self.b.switch_to_block(unreachable);
            return Ok(self.b.block_params(unreachable)[0]);
        }
        if self.cycle_depth > control.cycle_depth {
            // The return point and the clause's locals below live in one
            // frame slot per operation site; a nested resumption from the
            // next loop iteration would overwrite them before this one
            // returns.
            return Err(LOOP_RESUME_REFUSAL.into());
        }
        let selector = self.use_var(control.selector);
        let index = control.returns.borrow().len();
        let (saved, returned, selected) = self.resume_save(selector, result_type, index);
        control.returns.borrow_mut().push(returned);
        self.def_var(control.selector, selected);
        let block_args = values
            .into_iter()
            .map(ir::BlockArg::from)
            .collect::<Vec<_>>();
        self.control_jump(entry, &block_args);
        self.control_switch_block(returned);
        let selector = self.resume_restore(saved);
        self.def_var(control.selector, selector);
        Ok(self.b.block_params(returned)[0])
    }
    fn shared_control(&mut self, kind: &str, body: &Expr) -> Result<ir::Value, String> {
        let name = crate::ir::nested_name(kind, &body.span);
        let graph = self
            .program
            .functions
            .get(&name)
            .ok_or("native control body lacks shared IR")?
            .clone();
        let result = crate::numeric::default_type(&substitute(&graph.result, &self.generic_vars));
        let layout = Layout::of(self.world, &result)?;
        let join_ty = if layout.aggregate() {
            self.m.target_config().pointer_type()
        } else {
            scalar(&result, &[])?
        };
        let join = self.control_join_block(join_ty);
        self.ir_graph(&graph, None, Some(join))?;
        Ok(self.control_switch_param(join, 0))
    }
    fn invoke_closure_body(
        &mut self,
        closure: &NativeClosure,
        name: &str,
        params: &[Param],
        args: &[Arg],
    ) -> Result<ir::Value, String> {
        let mut actuals = vec![];
        let mut restores = vec![];
        let writebacks = self.element_writebacks.len();
        for (arg, param) in args.iter().zip(params) {
            let value = if param.pass == Pass::Inout {
                let ptr = self.address(&arg.expr)?;
                if !Layout::of(self.world, &param.ty)?.aggregate()
                    && let ExprKind::Name(n) = &arg.expr.kind
                {
                    restores.push((self.vars[n], ptr, param.ty.clone()));
                }
                ptr
            } else if param.pass == Pass::In
                && Layout::of(self.world, &param.ty)?.aggregate()
                && crate::check::Place::from_expr(&arg.expr).is_some()
            {
                // Lent, not copied (`invoke_tag`, #1278).
                self.address(&arg.expr)?
            } else {
                self.expr(&arg.expr)?
            };
            actuals.push(value);
        }
        self.vars = BTreeMap::new();
        self.local_types = BTreeMap::new();
        self.generic_vars = closure.generics.clone();
        let mut caps = self.capabilities.clone();
        caps.extend(closure.capabilities.clone());
        self.capabilities = caps;
        for (name, ty, home, info) in &closure.captures {
            let value = match *home {
                // A word, or a lent aggregate borrowed in place
                // (`closure_tag`): read-only, no copy.
                CaptureHome::Word(word) => {
                    let value = self.b.use_var(word);
                    self.write_info(value, info.clone());
                    value
                }
                CaptureHome::Borrowed(address) => {
                    let ptr = self.b.use_var(address);
                    self.load(ptr, ty)?
                }
                CaptureHome::Slot(slot) => {
                    let ptr = self.control_stack_addr(slot, 0);
                    self.write_info(ptr, info.clone());
                    let layout = Layout::of(self.world, ty)?;
                    let value = self.load(ptr, ty)?;
                    let copy = self.alloc(layout.size);
                    self.copy_bytes(value, copy, layout.size);
                    copy
                }
            };
            let variable = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(variable, value);
            if let CaptureHome::Borrowed(address) = *home {
                self.pointers.insert(variable.as_u32(), address);
            }
            self.bound_params.insert(variable.as_u32());
            self.vars.insert(name.clone(), variable);
            self.local_types.insert(name.clone(), ty.clone());
        }
        for (p, value) in params.iter().zip(actuals) {
            let pointer = value;
            let value = if p.pass == Pass::Inout && !Layout::of(self.world, &p.ty)?.aggregate() {
                self.load(value, &p.ty)?
            } else {
                value
            };
            let variable = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(variable, value);
            self.bound_params.insert(variable.as_u32());
            self.vars.insert(p.name.clone(), variable);
            self.local_types.insert(p.name.clone(), p.ty.clone());
            if p.pass == Pass::Inout && !Layout::of(self.world, &p.ty)?.aggregate() {
                self.set_pointer(variable, pointer);
            }
        }
        let ClosureTarget::Body { result, .. } = &closure.target else {
            unreachable!()
        };
        let join_ty = {
            let layout = Layout::of(self.world, result)?;
            if layout.aggregate() {
                self.m.target_config().pointer_type()
            } else {
                scalar(result, &[])?
            }
        };
        let join = self.control_join_block(join_ty);
        let graph = self
            .program
            .functions
            .get(name)
            .ok_or("native closure body lacks shared IR")?
            .clone();
        let fip_scope = std::mem::replace(&mut self.in_fip_fn, false);
        let graph_res = self.ir_graph(&graph, None, Some(join));
        self.in_fip_fn = fip_scope;
        graph_res?;
        let result = self.control_switch_param(join, 0);
        for (variable, ptr, ty) in restores {
            let value = self.load(ptr, &ty)?;
            self.def_var(variable, value);
        }
        self.seq_element_writeback(writebacks)?;
        Ok(result)
    }
    fn zero(&mut self) -> ir::Value {
        self.b.ins().iconst(types::I64, 0)
    }
    fn ir_temp(
        &mut self,
        id: crate::ir::ValueId,
        values: &BTreeMap<crate::ir::ValueId, ir::Value>,
        types: &BTreeMap<crate::ir::ValueId, Type>,
    ) -> Result<Expr, String> {
        let value = *values
            .get(&id)
            .ok_or_else(|| format!("undefined native IR value %{id}"))?;
        let ty = substitute(
            types.get(&id).ok_or("IR value lacks a type")?,
            &self.generic_vars,
        );
        let name = format!("$ir_value{id}");
        let var = self.b.declare_var(self.b.func.dfg.value_type(value));
        self.def_var(var, value);
        self.vars.insert(name.clone(), var);
        self.local_types.insert(name.clone(), ty);
        Ok(Expr {
            kind: ExprKind::Name(name),
            span: 0..0,
        })
    }
    fn bind_ir(
        &mut self,
        bind_dest: crate::ir::ValueId,
        slot_index: &mut usize,
        inside_box: bool,
        p: &Pattern,
        value: ir::Value,
        ty: &Type,
    ) -> Result<(), String> {
        if crate::fip::is_box_pattern(self.world, p) {
            let inner = crate::fip::box_inner(self.world, ty)
                .cloned()
                .ok_or("Box pattern expects Box[T]")?;
            let idx = *slot_index;
            *slot_index += 1;
            let var = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(var, value);
            self.reuse_slots.insert((bind_dest, idx), var);
            let inner_val = self.load(value, &inner)?;
            let PatternKind::Constructor { fields, .. } = &p.kind else {
                unreachable!();
            };
            self.bind_ir(bind_dest, slot_index, true, &fields[0].1, inner_val, &inner)?;
            if !self.in_fip_fn && !self.borrowed_bind {
                self.fip_box_free(value)?;
            }
            return Ok(());
        }
        match &p.kind {
            PatternKind::Bind(n) if self.split_of(n).is_some() => {
                // The words are loaded now, so the binding is a copy.
                self.split_write(n, &[], value)
            }
            PatternKind::Bind(n) => {
                let var = *self.vars.get(n).ok_or("IR binding lacks a declared slot")?;
                let bound_value = if inside_box {
                    let layout = Layout::of(self.world, ty)?;
                    if layout.aggregate() {
                        let copy = self.alloc(layout.size);
                        self.copy_bytes(value, copy, layout.size);
                        copy
                    } else {
                        value
                    }
                } else {
                    value
                };
                self.def_local(var, bound_value);
                Ok(())
            }
            PatternKind::Tuple(ps) => {
                if ps.is_empty() {
                    return Ok(());
                }
                let layout = Layout::of(self.world, ty)?;
                let LayoutKind::Product(fs) = layout.kind else {
                    return Err("IR tuple pattern needs a product".into());
                };
                for (p, f) in ps.iter().zip(fs) {
                    let ptr = self.offset(value, f.offset);
                    let v = self.load(ptr, &f.ty)?;
                    self.bind_ir(bind_dest, slot_index, inside_box, p, v, &f.ty)?;
                }
                Ok(())
            }
            PatternKind::Constructor { name, fields, .. } => {
                if !self.borrowed_bind
                    && name == crate::ffi_lowering::types::PINNED_TYPE
                    && crate::ffi_lowering::types::is_generated_pinned(self.world)
                    && let Type::Named(_, args) = ty
                    && let Some(elem_ty) = args.first()
                {
                    // The same byte width the constructor registered.
                    let stride = crate::seq::elem_bytes(self.world, elem_ty)?.max(1) as u64;
                    let handle = self
                        .b
                        .ins()
                        .load(types::I64, ir::MemFlags::trusted(), value, 0);
                    let len = self
                        .b
                        .ins()
                        .load(types::I64, ir::MemFlags::trusted(), handle, 0);
                    let addr = self
                        .b
                        .ins()
                        .load(types::I64, ir::MemFlags::trusted(), handle, 16);
                    self.foreign_range_unregister(addr, len, stride)?;
                }
                let layout = Layout::of(self.world, ty)?;
                let (_, fs) = layout.variant(name).ok_or("unknown IR variant")?;
                for (n, p) in fields {
                    let f = fs
                        .iter()
                        .find(|f| &f.name == n)
                        .ok_or("unknown IR pattern field")?;
                    let ptr = self.offset(value, f.offset);
                    let v = self.load(ptr, &f.ty)?;
                    self.bind_ir(bind_dest, slot_index, inside_box, p, v, &f.ty)?;
                }
                if !self.in_fip_fn && !self.borrowed_bind {
                    for f in fs {
                        if !fields.iter().any(|(n, _)| n == &f.name)
                            && crate::fip::type_contains_box(self.world, &f.ty)
                        {
                            let ptr = self.offset(value, f.offset);
                            let v = self.load(ptr, &f.ty)?;
                            self.drop_box_value(v, &f.ty)?;
                        }
                    }
                }
                Ok(())
            }
            PatternKind::Wild => {
                if !self.in_fip_fn
                    && !self.borrowed_bind
                    && crate::fip::type_contains_box(self.world, ty)
                {
                    self.drop_box_value(value, ty)?;
                }
                Ok(())
            }
            PatternKind::Literal(_) | PatternKind::Range { .. } => Ok(()),
        }
    }
    /// The word of a foreign (`.vsys`) call that hands C a function through a
    /// callback type: [`crate::codegen_swap::body::TRAMPOLINE_CALL`] over the
    /// id of the one top-level function its one statically bound argument
    /// names (`foreign_trampoline`), or `None` inside when that argument is a
    /// closure or no function the walk compiles (which leaves the body to the
    /// walk). The outer `None` is any other call, or one with no bound
    /// argument or several. The planner leaves a foreign call that has no
    /// body plan to the walk, whatever its word.
    fn foreign_callback_word(&self, callee: &str, bound: &[Option<String>]) -> Option<Option<u64>> {
        let (effect, _) = callee.split_once("::")?;
        if !crate::ffi_lowering::is_foreign_effect(effect) {
            return None;
        }
        let mut named = bound.iter().flatten();
        let name = named.next()?;
        if named.next().is_some() {
            return Some(None);
        }
        if name.starts_with(CLOSURE_GRAPH_PREFIX) {
            return Some(None);
        }
        let id = self.ids.get(&instance_key(name, &BTreeMap::new()));
        Some(id.map(|id| u64::from(id.as_u32()) | crate::codegen_swap::body::TRAMPOLINE_CALL))
    }
    /// The word of an indirect call of the closure whose body is `graph`
    /// (#5717): the walk expands the graph in the caller
    /// (`invoke_closure_body`), so the word is
    /// [`crate::codegen_swap::body::INLINE_CALL`]. Only a closure of scalar
    /// captures and scalar `in` parameters, called with `in` arguments, with a
    /// scalar result has one. `None` for any other, which leaves the body to
    /// the Rust walk.
    fn closure_call_word(&self, graph: &str, args: &[crate::ir::Argument]) -> Option<u64> {
        let g = self.program.functions.get(graph)?;
        let captured = g.params.len().checked_sub(args.len())?;
        let scalar = |t: &Type| self.scalar_word_type(&substitute(t, &self.generic_vars));
        // A capture may be a function value: its tag is a word (#6716).
        let capture = |t: &Type| matches!(t, Type::Function { .. }) || scalar(t);
        (scalar(&g.result)
            && g.params[..captured].iter().all(|p| capture(&p.ty))
            && g.params[captured..]
                .iter()
                .zip(args)
                .all(|(p, a)| p.pass == Pass::In && a.pass == Pass::In && scalar(&p.ty)))
        .then_some(crate::codegen_swap::body::INLINE_CALL)
    }
    /// Whether `t` is a scalar word the body hook passes by value: not a
    /// sequence, slice, function or aggregate.
    fn scalar_word_type(&self, t: &Type) -> bool {
        !crate::seq::is_seq_type(t)
            && !crate::seq::is_slice_type(t)
            && !matches!(t, Type::Function { .. })
            && !contains_function(self.world, t)
            && Layout::of(self.world, t).is_ok_and(|l| !l.aggregate())
            && scalar(t, &[]).is_ok()
    }
    /// The word of a call to a callee with an [`inline_fail_row`]: the Rust
    /// walk expands it in the caller (`call_function_into`'s
    /// `specialized_function` branch), so the word is only
    /// [`crate::codegen_swap::body::INLINE_CALL`], and the callee is found by
    /// its name in the call instruction. Only these shapes have one: a
    /// generic-free callee of a scalar result whose parameters are scalars
    /// taken `in` or slices lent `inout`, from a whole local or a view with no
    /// place (`call_function_into` passes the address of the slice's value).
    /// `None` for any other call, which leaves the body to the Rust walk.
    fn inline_call_word(
        &self,
        callee: &str,
        source: &Function,
        args: &[crate::ir::Argument],
        span: &crate::ast::Span,
        locals: &BTreeMap<String, Type>,
        bound: &[Option<String>],
    ) -> Option<u64> {
        if self.world.dyn_objects.stubs.contains_key(callee)
            || self.world.dyn_objects.params.contains_key(callee)
        {
            return None;
        }
        // A generic callee is its instance at the call site's type arguments
        // under the caller's own substitution, as `call_function_into`
        // inlines it.
        let vars = inline_instance_vars(
            self.world,
            source,
            span,
            &Rc::new(self.generic_vars.clone()),
        )?;
        let f = concrete(self.world, callee, &vars).ok()?;
        let scalar_type = |t: &Type| {
            !crate::seq::is_seq_type(t)
                && !crate::seq::is_slice_type(t)
                && !matches!(t, Type::Function { .. })
                && !contains_function(self.world, t)
                && Layout::of(self.world, t).is_ok_and(|l| !l.aggregate())
                && scalar(t, &[]).is_ok()
        };
        let lent_slice = |a: &crate::ir::Argument, p: &Param| {
            p.pass == Pass::Inout
                && a.pass == Pass::Inout
                && crate::seq::is_slice_type(&p.ty)
                && match &a.place {
                    None => true,
                    Some(place) => place.path.is_empty() && locals.contains_key(&place.root),
                }
        };
        // A slice taken `in` is the address of its value, as `plain_call` passes it.
        let viewed_slice = |a: &crate::ir::Argument, p: &Param| {
            p.pass == Pass::In && a.pass == Pass::In && crate::seq::is_slice_type(&p.ty)
        };
        // A function value taken `in` that the caller names statically is
        // bound to its tag (`function_tag`).
        let function_in = |p: &Param, a: &crate::ir::Argument, k: usize| {
            p.pass == a.pass
                && matches!(p.pass, Pass::In | Pass::Sink)
                && matches!(p.ty, Type::Function { .. })
                && bound.get(k).is_some_and(Option::is_some)
        };
        // The data a worker loop hands on (#7144): a struct or enum taken `in`,
        // which stays in the caller's storage and is passed by address.
        let worker_data = crate::atomics::is_worker_loop(self.world, callee)
            && !contains_function(self.world, &f.result);
        let in_aggregate = |p: &Param| {
            worker_data
                && !crate::seq::is_seq_type(&p.ty)
                && !crate::seq::is_slice_type(&p.ty)
                && !contains_function(self.world, &p.ty)
                && !crate::strings::is_text(&p.ty)
                && Layout::of(self.world, &p.ty).is_ok_and(|l| l.aggregate())
        };
        // A function that returns a closure (#6716): its result is the tag.
        (specialized_function(self.world, &f)
            && (scalar_type(&f.result) || matches!(f.result, Type::Function { .. }))
            && args.len() == f.params.len()
            && f.params.iter().zip(args).enumerate().all(|(k, (p, a))| {
                (p.pass == Pass::In && a.pass == Pass::In && scalar_type(&p.ty))
                    || (p.pass == Pass::In && a.pass == Pass::In && in_aggregate(p))
                    || (p.pass == Pass::Sink && a.pass == Pass::Sink && scalar_type(&p.ty))
                    || lent_slice(a, p)
                    || viewed_slice(a, p)
                    || function_in(p, a, k)
            }))
        .then_some(crate::codegen_swap::body::INLINE_CALL)
    }
    /// The callee of an `Op::Call` that `call_function_into` lowers to one
    /// `call` of an imported function and nothing else (part 6b of the
    /// body hook, #2094): a compiled-once function (a generic one at its
    /// instance, #2715) whose effects are capability or foreign-library
    /// effects only (`capability_only`, #2751), of scalar `in` parameters
    /// (or `inout` scalars borrowed from whole locals, #2563, or `in` string
    /// and slice views, #2751) and a scalar result, with no status word,
    /// register result, caller slot or trace flag, not a reserved builtin,
    /// constant table or `dyn` stub. A `fail_only` callee (#2425) takes a
    /// failure record after its arguments: its word carries
    /// [`codegen_swap::body::FAIL_CALL`], and [`codegen_swap::body::STATUS_CALL`]
    /// when it returns its status in a register. `None` for any other
    /// call, which leaves the body to the Rust walk.
    fn plain_call(
        &self,
        callee: &str,
        args: &[crate::ir::Argument],
        capability: Option<&str>,
        span: &crate::ast::Span,
        locals: &BTreeMap<String, Type>,
        bound: &[Option<String>],
    ) -> Option<u64> {
        let source = self.world.functions.get(callee)?;
        if let Some((_, slot)) = self.world.dyn_objects.stubs.get(callee) {
            return self.dyn_call_word(callee, *slot, args, capability, span);
        }
        let fails = fail_only(self.world, source);
        // In an object the prelude's `parallel_for` is its sequential loop,
        // expanded in the caller like any function of a row variable that
        // takes a function value (#7144); the JIT hands it to the pool.
        let worker_loop =
            crate::atomics::is_worker_loop(self.world, callee) && !is_host_module::<M>();
        let inline_row = inline_expanded(self.world, source) || worker_loop;
        if capability.is_some()
            || (!capability_only(source) && !fails && !inline_row)
            || (source.effects.tail.is_some() && !worker_loop)
            || callee == crate::ffi_lowering::types::PINNED_ADDRESS
            || callee == crate::integer_widths::MUL_WIDE
            || (callee == crate::atomics::PARALLEL_FOR && !worker_loop)
            || crate::atomics::intercepted(self.world, callee).is_some()
            || crate::integer_widths::bit_builtin(callee).is_some()
            || crate::arrays::table_function(callee).is_some()
            || self.world.dyn_objects.stubs.contains_key(callee)
            || args.len() != source.params.len()
        {
            return None;
        }
        if inline_row {
            return self.inline_call_word(callee, source, args, span, locals, bound);
        }
        // The callee may borrow scalar locals `inout` (#2563): each such
        // argument is a whole local, passed by its address (a scratch word
        // for a register; a `fail_only` callee's loans keep home slots,
        // #2614) and loaded back after the call.
        // A struct or slice parameter borrowed `inout` (#2829) is lent the
        // address of the caller's place: a local, or a struct field of one
        // (`Codegen::address`); a slice as a whole local, or as a view with
        // no place (#2653).
        let lent_type = |t: &Type| {
            crate::seq::is_slice_type(t)
                || (!crate::seq::is_seq_type(t)
                    && !matches!(t, Type::Function { .. })
                    && !contains_function(self.world, t)
                    && Layout::of(self.world, t).is_ok_and(|l| l.aggregate()))
        };
        for (a, p) in args.iter().zip(&source.params) {
            let whole_local = a.place.as_ref().is_some_and(|place| {
                place.path.is_empty()
                    && locals.get(&place.root).is_some_and(|t| {
                        Layout::of(self.world, &crate::numeric::default_type(t))
                            .is_ok_and(|l| !l.aggregate())
                    })
            });
            let lent_place = a.place.as_ref().is_some_and(|place| {
                locals.contains_key(&place.root)
                    && (place.path.is_empty() || !crate::seq::is_slice_type(&p.ty))
            });
            // A slice view with no place (`s[lo..hi]`, #2653) passes a
            // fresh copy of its header, as `call_function_into` does.
            let lent_view = a.place.is_none() && crate::seq::is_slice_type(&p.ty);
            // A scalar field of a local struct borrowed `inout` is lent the
            // address of the field (`Codegen::address`), nothing restored.
            let lent_scalar_field =
                lent_place && a.place.as_ref().is_some_and(|place| !place.path.is_empty()) && {
                    let t = crate::numeric::default_type(&p.ty);
                    !crate::seq::is_seq_type(&t)
                        && !crate::seq::is_slice_type(&t)
                        && !matches!(t, Type::Function { .. })
                        && !contains_function(self.world, &t)
                        && Layout::of(self.world, &t).is_ok_and(|l| !l.aggregate())
                };
            match (a.pass, p.pass) {
                (Pass::In, Pass::In) => {}
                // A scalar handed on `sink` (#2962), such as a linear
                // foreign handle, is passed as an `in` one is (`expr`);
                // the parameter check below keeps it to scalar types.
                (Pass::Sink, Pass::Sink) => {}
                (Pass::Inout, Pass::Inout) if whole_local => {}
                (Pass::Inout, Pass::Inout) if lent_place && lent_type(&p.ty) => {}
                (Pass::Inout, Pass::Inout) if lent_view => {}
                (Pass::Inout, Pass::Inout) if lent_scalar_field => {}
                // A `ChunkSeq` field of a local (#3104) is lent the
                // address of its handle word (`Codegen::address`), as a
                // struct field is.
                (Pass::Inout, Pass::Inout)
                    if lent_place
                        && a.place.as_ref().is_some_and(|place| !place.path.is_empty())
                        && crate::seq::is_seq_type(&p.ty) => {}
                _ => return None,
            }
        }
        // A `ChunkSeq` passes and returns as its handle word (#2653).
        let handle_type = |t: &Type| crate::seq::is_seq_type(&crate::numeric::default_type(t));
        // A string or slice view passes `in` as the address of its
        // header (#2751).
        let view_type = |t: &Type| crate::strings::is_text(t) || crate::seq::is_slice_type(t);
        let scalar_type = |t: &Type| {
            !crate::seq::is_seq_type(t)
                && !crate::seq::is_slice_type(t)
                && !matches!(t, Type::Function { .. })
                && !contains_function(self.world, t)
                && Layout::of(self.world, t).is_ok_and(|l| !l.aggregate())
                && scalar(t, &[]).is_ok()
        };
        // A generic callee (#2715) is its instance at the call site's type
        // arguments under the caller's own substitution, as
        // `call_function_into` names it (`call_vars`).
        // A `dyn` function's one erased instance is left to the walk.
        let site = Expr {
            kind: ExprKind::Tuple(vec![]),
            span: span.clone(),
        };
        let vars = call_vars(self.world, &site, &self.generic_vars);
        if vars.len() != source.generics.len() || self.world.dyn_objects.params.contains_key(callee)
        {
            return None;
        }
        let f = concrete(self.world, callee, &vars).ok()?;
        // A small enum result the callee returns as words in registers
        // (#2581): `aggregates::enum_shape`'s words, as many as its ABI
        // returns.
        let key = instance_key(callee, &vars);
        let result_type = crate::numeric::default_type(&f.result);
        let shape = aggregates::enum_shape(self.world, &result_type);
        // `call_function_into` stores packed aggregate results in a buffer.
        // This includes enums whose variants share payload storage: a
        // Result[u64,u32] uses two ABI words for its three scalar enum words.
        let buffer_result = !fails
            && self.abi.of(&key).result_words.is_some()
            && !contains_function(self.world, &result_type)
            && Layout::of(self.world, &result_type).is_ok_and(|l| l.aggregate());
        let words_result = buffer_result
            || shape.is_some_and(|shape| {
                self.abi.of(&key).result_words == Some(shape.words.len() as u32)
            });
        // A struct or enum result written through the result pointer
        // (#2654): the caller passes storage that needs no zeroing on the
        // optimize path (`aggregates::plain_data`).
        // A `fail_only` callee (#2873) takes the storage first and its
        // failure record last.
        // A result that is not plain data (#2962) takes zeroed storage
        // (`ZEROED_CALL`), as `call_function_into` allocates it.
        let sret_result = self.abi.of(&key).result_words.is_none()
            && !contains_function(self.world, &result_type)
            && Layout::of(self.world, &result_type).is_ok_and(|l| l.aggregate());
        let zeroed = if sret_result && !aggregates::plain_data(self.world, &result_type) {
            crate::codegen_swap::body::ZEROED_CALL
        } else {
            0
        };
        // A struct or enum passed `in` by value (#2841, such as the
        // `Option[T]` that `Option::unwrap_or` hands on to the free
        // `unwrap_or` when the inliner keeps the call): the call passes the
        // address of the argument's value (`call_function_into`), plain
        // data or not (#3104).
        let in_aggregate = |p: &Param| {
            p.pass == Pass::In
                && !crate::seq::is_seq_type(&p.ty)
                && !crate::seq::is_slice_type(&p.ty)
                && !contains_function(self.world, &p.ty)
                && !crate::strings::is_text(&p.ty)
                && Layout::of(self.world, &p.ty).is_ok_and(|l| l.aggregate())
        };
        // A struct or enum handed on `sink` (a linear foreign handle such
        // as `Builder`, or a plain-data struct): the call passes the
        // address of the argument's value as an `in` aggregate is, and the
        // callee owns it, as `call_function_into`'s `expr` of the argument.
        let sink_aggregate = |p: &Param| {
            p.pass == Pass::Sink
                && !crate::seq::is_seq_type(&p.ty)
                && !crate::seq::is_slice_type(&p.ty)
                && !contains_function(self.world, &p.ty)
                && !crate::strings::is_str_type(&p.ty)
                && Layout::of(self.world, &p.ty).is_ok_and(|l| l.aggregate())
        };
        if specialized_function(self.world, &f)
            || fail_only(self.world, &f) != fails
            || crate::fip::uses_caller_slot(self.world, &f)
            || function_value_instance(self.world, source)
            || !(scalar_type(&f.result) || handle_type(&f.result) || words_result || sret_result)
            || !f.params.iter().all(|p| {
                scalar_type(&p.ty)
                    || in_aggregate(p)
                    || sink_aggregate(p)
                    || (p.pass == Pass::In && (handle_type(&p.ty) || view_type(&p.ty)))
                    || (p.pass == Pass::Inout && lent_type(&p.ty))
                    // A `ChunkSeq` local lent `inout` (#2962) is lent as a
                    // scalar local is: its handle word's address.
                    || (p.pass == Pass::Inout && handle_type(&p.ty))
                    // A `ChunkSeq` handed on `sink` is its handle word, as
                    // `call_function_into`'s `expr` of the argument gives it.
                    || (p.pass == Pass::Sink && handle_type(&p.ty))
                    // A `String` handed on `sink` (`lower_core_bytes`) is
                    // its header's address, as `call_function_into`'s
                    // `expr` of the argument gives it; the callee owns it.
                    || (p.pass == Pass::Sink && crate::strings::is_string_type(&p.ty))
            })
        {
            return None;
        }
        let trace_entry = self.trace_entry.as_ref().map(|(e, _)| e.as_str());
        if trace_entry == Some(key.as_str())
            || uses_trace_fail(
                self.world,
                self.trace_fail.is_some(),
                &key,
                trace_entry.unwrap_or(""),
                &f,
            )
        {
            return None;
        }
        let abi = self.abi.of(&key);
        if (abi.result_words.is_some() && !words_result) || (abi.status && !fails) {
            return None;
        }
        let id = u64::from(self.ids.get(&key)?.as_u32());
        Some(if words_result {
            id | crate::codegen_swap::body::WORDS_CALL
        } else if sret_result && !fails {
            id | crate::codegen_swap::body::SRET_CALL | zeroed
        } else if sret_result && abi.status {
            id | crate::codegen_swap::body::SRET_CALL
                | crate::codegen_swap::body::FAIL_CALL
                | crate::codegen_swap::body::STATUS_CALL
                | zeroed
        } else if sret_result {
            id | crate::codegen_swap::body::SRET_CALL
                | crate::codegen_swap::body::FAIL_CALL
                | zeroed
        } else if !fails {
            id
        } else if abi.status {
            id | crate::codegen_swap::body::FAIL_CALL | crate::codegen_swap::body::STATUS_CALL
        } else {
            id | crate::codegen_swap::body::FAIL_CALL
        })
    }
    /// The plain gate of [`Self::body_hook`] ([`BodyGate`]), read before
    /// the walk lowers anything: the entry block's state and the graph's
    /// fip side tables.
    fn body_gate(
        &self,
        frame: &FramePlan,
        body: &crate::ir::FunctionIr,
        sret: Option<ir::Value>,
    ) -> BodyGate {
        // A struct result is built in, or copied to, the result pointer
        // (`sret`, #2411); a register result (#2581) the same way in the
        // local buffer the entry made, whose words the function returns.
        // A small enum result (#2581) returns its words in registers.
        let result_ok = match frame.result {
            FrameResult::Value | FrameResult::Words(_) => sret.is_none(),
            FrameResult::Sret | FrameResult::Buffer(_) => sret.is_some(),
        };
        let instance = result_ok
            && self.denorm.is_empty()
            && self.session.is_none()
            // A generic instance (#2715) is lent with its types
            // substituted; one bound to function values or `dyn`
            // arguments is not.
            && self
                .generic_vars
                .keys()
                .all(|k| !k.starts_with(FN_ARG) && !k.starts_with(crate::dyn_trait::DYN_GENERIC))
            && !self.in_fip_fn
            && self.trace_fail.is_none()
            && self.caller_slot.is_none()
            && frame.function_args.is_empty()
            // A `fail_only` frame's capabilities are its failure exits
            // (#2425): the record pointer goes in the request after the
            // parameters.
            && self
                .capabilities
                .values()
                .all(|identity| self.fail_record.is_some() && identity.starts_with(FAIL_EXIT));
        // Drop elaboration keys a `Return` block's entry before it lists
        // any drop, so an entry with no drops leaves the graph plain.
        let graph = body.fip_call_slots.is_empty()
            && body.fip_join_slots.is_empty()
            && body.box_drops_before_inst.values().all(Vec::is_empty)
            && body.box_drops_after_inst.values().all(Vec::is_empty)
            && body.box_drops_before_term.values().all(Vec::is_empty);
        BodyGate { instance, graph }
    }
    /// Asks the `body` hook to emit `body` (`codegen_swap::body`) of a
    /// function [`Self::body_gate`] leaves plain; `true` when it did.
    fn body_hook(
        &mut self,
        key: &str,
        name: &str,
        f: &Function,
        frame: &FramePlan,
        body: &crate::ir::FunctionIr,
        sret: Option<ir::Value>,
    ) -> Result<bool, String> {
        // Without a `body` hook the request is never read, so the default
        // compiler skips building it (and the callee scan below).
        if crate::codegen_swap::installed().body.is_none() {
            return Ok(false);
        }
        // The hook numbers the function tags it makes from 1, as the walk
        // does in a function that has made none yet (#5717).
        if !self.closures.is_empty() {
            return Ok(false);
        }
        // Sequence and string operations (#2653): the body hook emits the
        // plain ones only, so a graph whose sequences the walk drops,
        // fuses into a match or reads through hoisted headers stays on
        // the walk.
        if !self.seq_body_plain(body) {
            return Ok(false);
        }
        // The handler graphs inside `f` (`ir::nested_name` spans): the
        // unoptimized path's plan carries no temporaries for them, so one that
        // drops a value that frees memory stays with the walk.
        if !self.operands_only && self.drops_enabled() {
            let inside = |name: &String| {
                let mut parts = name.rsplit('_');
                let (Some(end), Some(start)) = (parts.next(), parts.next()) else {
                    return false;
                };
                matches!((start.parse::<usize>(), end.parse::<usize>()),
                    (Ok(a), Ok(b)) if a >= f.span.start && b <= f.span.end)
            };
            for (name, g) in &self.program.functions {
                if name.starts_with('$')
                    && inside(name)
                    && crate::fip::temporary_drops(self.world, g)
                        .values()
                        .flatten()
                        .any(|v| self.needs_drop(g.values.get(v).unwrap_or(&Type::Infer)))
                {
                    return Ok(false);
                }
            }
        }
        // A graph that inlines a generic callee is planned in a program that
        // holds the callee's instance (#5717); one that cannot be stays with
        // the walk.
        let inline_program = if reaches_generic_inline(self.world, self.program, body, 0) {
            match inline_instance_program(self.world, self.program, name, &self.generic_vars) {
                Ok(program) => program,
                Err(_) => return Ok(false),
            }
        } else {
            None
        };
        let mut args = vec![
            u64::from(self.own_abi.status),
            u64::from(self.source_locations),
        ];
        let record = self.fail_record.as_ref().map(|(record, _)| *record);
        args.push((f.params.len() + usize::from(record.is_some())) as u64);
        for p in &f.params {
            let Some(var) = self.vars.get(&p.name) else {
                return Ok(false);
            };
            args.push(u64::from(var.as_u32()));
        }
        // A `fail_only` function's failure record (#2425) is its last
        // block parameter, bound to a variable as each parameter is (as
        // @vesper/native-lib binds every block parameter).
        if let Some(record) = record {
            let var = self.b.declare_var(self.b.func.dfg.value_type(record));
            self.b.def_var(var, record);
            args.push(u64::from(var.as_u32()));
        }
        // Each `Op::Call` of the body, in instruction order, then the calls
        // of its handlers' nested graphs (`nested_calls`, #2657): the
        // callee's function id when the walk would emit it as a plain
        // direct call (part 6b), else `codegen_swap::body::NO_CALLEE`. The
        // count word holds the body's own count and, above
        // `NESTED_CALLS_SHIFT`, the nested count.
        let no_env = FunctionEnv::new();
        let mut graph_ops = body
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .filter(|inst| matches!(inst.op, crate::ir::Op::Call { .. }))
            .map(|inst| {
                call_site(self.world, self.program, body, &no_env, inst)
                    .expect("a call is a call site")
            })
            .collect::<Vec<_>>();
        let own = graph_ops.len();
        let mut owners = NestedOwners::new();
        let own_vars: TypeVars = Rc::new(self.generic_vars.clone());
        nested_calls(
            self.world,
            self.program,
            body,
            &own_vars,
            &mut graph_ops,
            &mut owners,
        );
        let nested = graph_ops.len() - own;
        // A handler's nested graph names the body's locals by the aliases
        // of its `Op::Handle` (`$slotN_x` for `x`), so a call there lends
        // them as the locals they stand for.
        let nested_locals = nested_alias_locals(body);
        let nested_set = graph_ops[own..]
            .iter()
            .map(|site| std::ptr::from_ref(site.inst))
            .collect::<BTreeSet<_>>();
        let is_nested =
            |inst: &crate::ir::Instruction| nested_set.contains(&std::ptr::from_ref(inst));
        let mut calls = Vec::with_capacity(graph_ops.len());
        for site in graph_ops {
            let inst = site.inst;
            let (callee, args, capability) = match &inst.op {
                crate::ir::Op::Call {
                    callee,
                    args,
                    capability,
                    ..
                } => (callee, args, capability.as_deref()),
                // An indirect call of a statically known function is a call
                // of it (`invoke_tag` with one target, #5717).
                crate::ir::Op::Indirect { args, .. } => {
                    let Some(target) = &site.target else {
                        continue;
                    };
                    (target, args, None)
                }
                _ => continue,
            };
            let owner = owners.get(&std::ptr::from_ref(inst));
            // A call in an inlined callee's graph sees that graph's locals
            // alone, under the type arguments of the callee's instance
            // (none for a generic-free callee).
            let inlined = owner.is_some_and(|o| o.inlined);
            let merged = (is_nested(inst) && !inlined)
                .then(|| nested_locals_of(&nested_locals, owner.map(|o| o.locals)));
            let locals = match (&merged, owner) {
                (Some(merged), _) => merged,
                (None, Some(o)) if o.inlined => o.locals,
                (None, _) => &body.locals,
            };
            let generic_vars = inlined.then(|| {
                let inner = owner.map(|o| (*o.vars).clone()).unwrap_or_default();
                std::mem::replace(&mut self.generic_vars, inner)
            });
            let word = if let Some(word) = (!is_nested(inst))
                .then(|| self.foreign_callback_word(callee, &site.bound))
                .flatten()
            {
                word
            } else if callee.starts_with(CLOSURE_GRAPH_PREFIX) {
                self.closure_call_word(callee, args)
            } else {
                self.plain_call(callee, args, capability, &inst.span, locals, &site.bound)
            };
            if let Some(vars) = generic_vars {
                self.generic_vars = vars;
            }
            calls.push(word.unwrap_or(crate::codegen_swap::body::NO_CALLEE));
        }
        // Then the slot callees of each vtable a `Box::new` typed
        // `Box[dyn T]` builds (#3987), which no hook reads yet.
        let vtables = self.dyn_box_slot_words(body);
        args.push(
            own as u64
                | (nested as u64) << crate::codegen_swap::body::NESTED_CALLS_SHIFT
                | (vtables.len() as u64) << crate::codegen_swap::body::VTABLE_WORDS_SHIFT,
        );
        args.extend(calls);
        args.extend(vtables);
        // The result pointer, and the values `aggregates::plan` builds in it
        // (by their index in the graph's values), around the graph's split
        // locals (#2924), which the hook's planner splits alike. The planner
        // finds the values built in a field of a later constructor itself;
        // a home inside a written place leaves the body to the walk.
        let mut result_homes = vec![];
        if self.operands_only {
            // The graph `ir_graph_at` lowers: small enums kept as words
            // (#2581).
            let join = self.own_scalar_join(body);
            let scalar_graph = self.scalar_graph(body, join.as_ref());
            let graph = scalar_graph.as_ref().map_or(body, |s| &s.f);
            let split = aggregates::split_locals(self.world, graph, &self.generic_vars);
            let homes = aggregates::plan(self.world, graph, &self.generic_vars, false, &split);
            for (id, home) in &homes {
                if matches!(home, aggregates::Home::Field { .. })
                    && !aggregates::in_place(&homes, home)
                {
                    continue;
                }
                if *home != aggregates::Home::Result {
                    return Ok(false);
                }
                // With no result pointer (a small enum returned as words,
                // #2893) the walk builds such a value in fresh storage as if
                // it had no home (`resolve_home`), so none is listed.
                if sret.is_none() {
                    continue;
                }
                let Some(index) = graph.values.keys().position(|v| v == id) else {
                    return Ok(false);
                };
                result_homes.push(index as u64);
            }
        }
        // A register result's word count rides above the buffer's value
        // (`codegen_swap::body::RESULT_WORDS_SHIFT`), or above NO_POINTER
        // for a small enum returned as words.
        let result_words = match frame.result {
            FrameResult::Buffer(words) | FrameResult::Words(words) => u64::from(words),
            _ => 0,
        };
        args.push(match sret {
            None if result_words == 0 => crate::codegen_swap::body::NO_VALUE,
            None => {
                crate::codegen_swap::body::NO_POINTER
                    | result_words << crate::codegen_swap::body::RESULT_WORDS_SHIFT
            }
            Some(v) => {
                crate::codegen_swap::word(v)
                    | result_words << crate::codegen_swap::body::RESULT_WORDS_SHIFT
            }
        });
        args.push(result_homes.len() as u64);
        args.extend(result_homes);
        // Each parameter's address variable: an `inout` scalar is loaded
        // at entry and stored through its address at every definition
        // (`Codegen::use_var`, `def_homes`); any other parameter has none.
        args.push(f.params.len() as u64);
        for p in &f.params {
            let address = self
                .vars
                .get(&p.name)
                .and_then(|var| self.pointers.get(&var.as_u32()));
            args.push(address.map_or(crate::codegen_swap::body::NO_VALUE, |a| {
                u64::from(a.as_u32())
            }));
        }
        // The slice parameters read once at entry (#2653), and the sequence
        // fields of struct parameters (#2873): each one's parameter index
        // (with its field count above `VIEW_STEPS_SHIFT`), the reads that
        // take its receiver and its fields' offsets. A local read in a
        // loop's preheader (#3132) is flagged `PREHEADER_VIEW`, with its
        // preheader block after its reads.
        let views = self
            .entry_views(body)
            .ok_or("a header hoist the body hook refused")?;
        args.push(views.len() as u64);
        for view in views {
            let flags = match view.preheader {
                Some((_, slice)) => {
                    crate::codegen_swap::body::PREHEADER_VIEW
                        | if slice {
                            crate::codegen_swap::body::PREHEADER_SLICE
                        } else {
                            0
                        }
                }
                None => 0,
            };
            args.push(
                view.param as u64
                    | (view.offsets.len() as u64) << crate::codegen_swap::body::VIEW_STEPS_SHIFT
                    | flags,
            );
            args.push(view.reads.len() as u64);
            args.extend(view.reads);
            args.extend(view.offsets);
            if let Some((block, _)) = view.preheader {
                args.push(block as u64);
            }
        }
        // The sequence runtime's argument words (#2653): the first free of
        // a drop slot in an object defines the runtime there, as
        // `seq_ensure_runtime_if_hosted` does.
        // Any sequence operation in an object defines the runtime on its first
        // use, not only a drop (`seq_empty_header`, a push), so the words ride
        // with every body the hook may emit there.
        if !self.seq_has_jit() && self.m.target_config().pointer_type() == types::I64 {
            let windows =
                self.m.isa().triple().operating_system == target_lexicon::OperatingSystem::Windows;
            let runtime = crate::codegen_swap::seq::runtime_args(windows);
            args.push(runtime.len() as u64);
            args.extend(runtime);
        } else {
            args.push(0);
        }
        const WIDE_DIV_WORDS: usize = 5;
        let mut raw_wide_divs = Vec::new();
        let handled = crate::codegen_swap::body_request(
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            key,
            name,
            &self.generic_vars,
            inline_program,
            &args,
            &mut raw_wide_divs,
        )?;
        if handled {
            let (chunks, remainder) = raw_wide_divs.as_chunks::<WIDE_DIV_WORDS>();
            if !remainder.is_empty() {
                return Err(format!(
                    "body hook returned {} wide division words (expected a multiple of {WIDE_DIV_WORDS})",
                    raw_wide_divs.len()
                ));
            }
            for chunk in chunks {
                let lhs = ir::Value::from_u32(chunk[0] as u32);
                let rhs = ir::Value::from_u32(chunk[1] as u32);
                let signed = chunk[2] != 0;
                let start_block = ir::Block::from_u32(chunk[3] as u32);
                let start = self.b.func.layout.last_inst(start_block).ok_or_else(|| {
                    format!("wide division start block {start_block:?} has no terminator")
                })?;
                let join = ir::Block::from_u32(chunk[4] as u32);
                self.wide_divisions.push(wide_native::WideDivision::new(
                    (lhs, rhs, signed),
                    start,
                    join,
                ));
            }
        }
        Ok(handled)
    }
    /// Whether the body hook can account for this graph's sequence drops, slots
    /// and entry views. Both variants of its plan carry checked element-view spans.
    fn seq_body_plain(&self, body: &crate::ir::FunctionIr) -> bool {
        use crate::ir::Op;
        if self.drops_enabled()
            && body.blocks.iter().flat_map(|b| &b.instructions).any(|i| {
                matches!(&i.op, Op::Project(base, field)
                    if self.needs_drop(&i.ty)
                        || !self.projection_drop_fields(&body.values[base], field)
                            .is_ok_and(|fields| fields.is_empty()))
            })
        {
            return false;
        }
        let has_seq = body
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.op, Op::Seq { .. }));
        // A sequence value with no sequence op (#2750), such as a `sink`
        // parameter moved into a product, can still own a drop.
        let seq_values = body
            .params
            .iter()
            .map(|p| &p.ty)
            .chain(body.locals.values())
            .chain(body.values.values())
            .any(crate::seq::is_seq_type);
        // A sequence a call returns, even with no sequence op, is such a
        // value and may be a temporary.
        if !has_seq && !seq_values {
            return true;
        }
        // The graph `ir_graph_at` lowers: small enums kept as words.
        let join = self.own_scalar_join(body);
        let scalar_graph = self.scalar_graph(body, join.as_ref());
        let graph = scalar_graph.as_ref().map_or(body, |s| &s.f);
        let drops = self.drops_enabled()
            && (!self.replace_drops_plain(graph)
                || !self.seq_temporaries_plain(graph)
                || !crate::fip::fail_exit_drops(self.world, graph).is_empty());
        !drops && self.seq_slots_plain(graph) && self.entry_views(body).is_some()
    }
    /// Whether every write of graph `f` that frees what it replaces
    /// (`fip::replace_drops`) assigns a field, which the body hook frees
    /// from the old value's drop tree (`INST_WRITE_FIELD`) where it plans
    /// the write, and leaves to the walk where it does not.
    fn replace_drops_plain(&self, f: &crate::ir::FunctionIr) -> bool {
        crate::fip::replace_drops(self.world, f, None)
            .iter()
            .all(|&(block, inst)| {
                matches!(
                    f.blocks.get(block).and_then(|b| b.instructions.get(inst)).map(|i| &i.op),
                    Some(crate::ir::Op::Write { place, .. }) if place.contains('.')
                )
            })
    }
    /// Whether the body hook drops the temporaries of graph `f`
    /// (`fip::temporary_drops`, #2653): on the optimize path, whose plan
    /// input carries them, each one that frees memory is a sequence of
    /// scalars dropped after an instruction (not at a block's entry). The
    /// unoptimized path's plans have none, so a graph with one stays with
    /// the walk.
    fn seq_temporaries_plain(&self, f: &crate::ir::FunctionIr) -> bool {
        crate::fip::temporary_drops(self.world, f)
            .iter()
            .all(|(&(_, inst), values)| {
                values.iter().all(|v| {
                    let ty = f.values.get(v).cloned().unwrap_or(Type::Infer);
                    !self.needs_drop(&ty)
                        || (self.operands_only
                            && inst != crate::fip::AT_BLOCK_ENTRY
                            && self.seq_of_scalars(&ty))
                })
            })
    }
    /// A by-value projection transfers the selected field out of its
    /// temporary and releases the other fields. Box drops have their own
    /// plan, so this lists only fields handled by sequence/string drop glue.
    fn projection_drop_fields(
        &self,
        ty: &Type,
        selected: &str,
    ) -> Result<Vec<LayoutField>, String> {
        if !self.needs_drop(ty) {
            return Ok(vec![]);
        }
        let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
        let LayoutKind::Product(fields) = Layout::of(self.world, &ty)?.kind else {
            return Ok(vec![]);
        };
        Ok(fields
            .into_iter()
            .filter(|field| field.name != selected && self.needs_drop(&field.ty))
            .collect())
    }
    /// A `ChunkSeq` whose elements free nothing.
    fn seq_of_scalars(&self, ty: &Type) -> bool {
        let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
        crate::seq::is_seq_type(&ty) && crate::seq::elem(&ty).is_some_and(|e| !self.needs_drop(e))
    }
    /// Whether the body hook emits the drop slots of graph `f`
    /// (`fip::seq_drop_plan`, #2653): none, or one for each `ChunkSeq`
    /// local of scalars that is not a borrowed parameter (a `sink` one's
    /// variable holds it, #2909), in a hosted image (a
    /// freestanding one has no allocator to free into). The hook frees
    /// them as `seq_drop_free` does and refuses a graph whose uses of them
    /// it does not carry.
    fn seq_slots_plain(&self, f: &crate::ir::FunctionIr) -> bool {
        let plan = crate::fip::seq_drop_plan(self.world, f);
        if plan.is_empty() {
            return true;
        }
        if !self.drops_enabled() {
            return false;
        }
        let seqs = f
            .locals
            .iter()
            .filter(|(name, ty)| {
                crate::seq::is_seq_type(ty)
                    && !f
                        .params
                        .iter()
                        .any(|p| &p.name == *name && p.pass != Pass::Sink)
            })
            .collect::<Vec<_>>();
        // A struct or `sink` aggregate slot (`Fields`, `Owned`) is the
        // hook's when its drop tree is one it plans, and the walk's when it
        // is not. A `String` the body owns is a slot of its own header
        // (`SeqDrop::Str`); a `sink` parameter has no storage and stays
        // with the walk.
        let string_param = f
            .params
            .iter()
            .any(|p| plan.get(&p.name) == Some(&crate::fip::SeqDrop::Str));
        if string_param {
            return false;
        }
        let planned = plan
            .values()
            .filter(|k| matches!(**k, crate::fip::SeqDrop::Seq | crate::fip::SeqDrop::Str))
            .count();
        let strings = f
            .locals
            .iter()
            .filter(|(name, ty)| crate::strings::is_string_type(ty) && plan.contains_key(*name))
            .count();
        planned == seqs.len() + strings
            && seqs.iter().all(|(name, ty)| {
                // A sequence of elements that own memory is the hook's when its
                // drop tree is one it plans (`body_seq_slot_tree`), and the
                // walk's when the hook declines it.
                plan.get(*name) == Some(&crate::fip::SeqDrop::Seq) && crate::seq::elem(ty).is_some()
            })
    }
    /// The header hoists of graph `body` the body hook emits (#2653): on
    /// the optimize path, the slice and sequence parameters (#2750)
    /// `ir_graph_at` reads once at entry (`seq_entry_view`), and the
    /// sequence fields of struct parameters (#2873), as (parameter index,
    /// the indexes of the reads given that receiver among the graph's
    /// values, the byte offset of each field on the way to a field's
    /// handle). `None` when a hoist is any other (a loop preheader's, a
    /// slice field's).
    fn entry_views(&self, body: &crate::ir::FunctionIr) -> Option<Vec<EntryView>> {
        if !self.operands_only {
            return Some(vec![]);
        }
        let join = self.own_scalar_join(body);
        let scalar_graph = self.scalar_graph(body, join.as_ref());
        let graph = scalar_graph.as_ref().map_or(body, |s| &s.f);
        let mut views = vec![];
        for hoist in crate::bounds_hoist::header_hoists(graph) {
            let seq = crate::seq::is_seq_type(&hoist.ty);
            let slice = crate::seq::is_slice_type(&hoist.ty);
            if !(slice || seq) {
                return None;
            }
            let mut reads = vec![];
            for read in &hoist.reads {
                reads.push(graph.values.keys().position(|v| v == read)? as u64);
            }
            // A loop's preheader reads a whole local or parameter
            // (`seq_hoist_header`): its index among the graph's locals,
            // which the plan lists in the same order.
            if !hoist.place.path.is_empty() && (!seq || !self.generic_vars.is_empty()) {
                return None;
            }
            if !hoist.entry {
                let (local, root) = graph
                    .locals
                    .iter()
                    .enumerate()
                    .find(|(_, (l, _))| **l == hoist.place.root)
                    .map(|(k, (_, ty))| (k, ty))?;
                views.push(EntryView {
                    param: local,
                    reads,
                    offsets: self.field_offsets(root, &hoist.place.path)?,
                    preheader: Some((hoist.preheader, slice)),
                });
                continue;
            }
            let param = graph
                .params
                .iter()
                .position(|p| p.name == hoist.place.root)?;
            views.push(EntryView {
                param,
                reads,
                offsets: self.field_offsets(&graph.params[param].ty, &hoist.place.path)?,
                preheader: None,
            });
        }
        Some(views)
    }
    /// The byte offset of each field of `path` from a value of type `ty`:
    /// a sequence field's handle is loaded from its offset in the struct
    /// its root points to (`Codegen::expr` of the field place).
    fn field_offsets(&self, ty: &Type, path: &[String]) -> Option<Vec<u64>> {
        let mut offsets = vec![];
        let mut ty = crate::numeric::default_type(ty);
        for field in path {
            let layout = Layout::of(self.world, &ty).ok()?;
            let f = layout.field(field)?;
            offsets.push(f.offset as i64 as u64);
            ty = crate::numeric::default_type(&f.ty);
        }
        Some(offsets)
    }
    /// The enum shape a top-level graph `f` returns as words: the
    /// function's own register-result ABI when its result is a small enum
    /// of that many words (#1330).
    fn own_scalar_join(&self, f: &crate::ir::FunctionIr) -> Option<aggregates::EnumShape> {
        if !self.operands_only || self.in_fip_fn {
            return None;
        }
        self.own_abi.result_words.and_then(|words| {
            let ty = crate::numeric::default_type(&substitute(&f.result, &self.generic_vars));
            let shape = aggregates::enum_shape(self.world, &ty)?;
            (shape.words.len() as u32 == words).then_some(shape)
        })
    }
    /// Graph `f` with its small enum values kept as words
    /// (`aggregates::scalar_enums`, #1330) on the optimize path, `join`
    /// the shape it returns as words; `None` when it keeps them in memory.
    fn scalar_graph(
        &self,
        f: &crate::ir::FunctionIr,
        join: Option<&aggregates::EnumShape>,
    ) -> Option<aggregates::ScalarEnums> {
        if !self.operands_only || self.in_fip_fn {
            return None;
        }
        let world = self.world;
        let shared: BTreeSet<String> = f
            .locals
            .keys()
            .filter(|n| self.vars.contains_key(*n))
            .cloned()
            .collect();
        aggregates::scalar_enums(
            world,
            f,
            &self.generic_vars,
            join,
            &|callee, types, shape| {
                let Some(g) = world.functions.get(callee) else {
                    return false;
                };
                if specialized_function(world, g) {
                    return true;
                }
                if world.dyn_objects.stubs.contains_key(callee) {
                    return false;
                }
                let mut vars = BTreeMap::new();
                for (p, t) in g.generics.iter().zip(types) {
                    vars.insert(
                        p.name.clone(),
                        crate::numeric::default_type(&substitute(t, &self.generic_vars)),
                    );
                }
                let key = instance_key(callee, &vars);
                self.abi.of(&key).result_words == Some(shape.words.len() as u32)
            },
            &shared,
        )
    }
    fn ir_function(
        &mut self,
        f: &crate::ir::FunctionIr,
        sret: Option<ir::Value>,
    ) -> Result<(), String> {
        self.ir_graph(f, sret, None)
    }
    fn ir_graph(
        &mut self,
        f: &crate::ir::FunctionIr,
        sret: Option<ir::Value>,
        return_to: Option<ir::Block>,
    ) -> Result<(), String> {
        // An inlined graph restores the caller's location when it is done.
        let saved = self.srcloc;
        // Effect and closure specialization inline a callee's graph here,
        // up to 64 levels, and a debug build spends about 75 KiB of stack
        // per level: the lowering continues on a fresh stack segment
        // whenever the current one runs low (SH5 lane 6, #1329).
        let result = stacker::maybe_grow(LOWERING_RED_ZONE, LOWERING_STACK_SEGMENT, || {
            self.ir_graph_at(f, sret, return_to)
        });
        if return_to.is_some() && self.source_locations {
            self.srcloc = saved;
            self.b.set_srcloc(saved);
        }
        result
    }
    fn ir_graph_at(
        &mut self,
        f: &crate::ir::FunctionIr,
        sret: Option<ir::Value>,
        return_to: Option<ir::Block>,
    ) -> Result<(), String> {
        use crate::ir::{Op, Terminator};
        // Recognize boxed constructor suffixes before scalar enum splitting
        // replaces their Op::Data with separate tag and payload words.
        let tail = if return_to.is_none()
            && self.operands_only
            && !self.in_fip_fn
            && let Some(steps) = tmc::plan(self.world, f)
        {
            // Small enums normally return directly in registers. Keep the
            // first node in one local buffer while the cursor advances.
            let root = if let Some(pointer) = sret {
                pointer
            } else {
                let buffer = self.alloc_uninit(Layout::of(self.world, &f.result)?.size);
                self.result_buffer = Some(buffer);
                buffer
            };
            Some((root, steps))
        } else {
            None
        };
        // Small enum values kept as words (#1330): the graph is rewritten
        // so that their tags and fields are scalar values and locals.
        let scalar_join = self
            .scalar_enums
            .join
            .take()
            .or_else(|| {
                if return_to.is_none() {
                    self.own_scalar_join(f)
                } else {
                    None
                }
            })
            .filter(|_| tail.is_none());
        let scalar_graph = if tail.is_none() {
            self.scalar_graph(f, scalar_join.as_ref())
        } else {
            None
        };
        let no_words = BTreeMap::new();
        let (f, scalar_calls, scalar_returns) = match &scalar_graph {
            Some(s) => (&s.f, &s.calls, &s.returns),
            None => (f, &no_words, &BTreeMap::new()),
        };
        let entry = self
            .b
            .current_block()
            .ok_or("native IR lacks an entry block")?;
        let entry = if return_to.is_some() {
            let graph_entry = self.b.create_block();
            self.jump(graph_entry, &[]);
            self.b.switch_to_block(graph_entry);
            graph_entry
        } else {
            entry
        };
        let (entry, sret) = if let Some((root, _)) = &tail {
            let (header, cursor) = self.tmc_header(f, *root);
            (header, Some(cursor))
        } else {
            (entry, sret)
        };
        let mut blocks = vec![entry];
        for _ in 1..f.blocks.len() {
            blocks.push(self.b.create_block());
        }
        // Locals this graph declares itself (a nested graph, such as a
        // handled body, shares the names its caller already has).
        let mut fresh_locals = BTreeSet::new();
        let mut registers_ok = if self.operands_only {
            if let Some(hook) = crate::codegen_swap::installed().register_locals
                && let Some(regs) = hook(self.world, f, &self.generic_vars, return_to.is_some())
            {
                regs
            } else {
                register_locals(self.world, f, &self.generic_vars, return_to.is_some())
            }
        } else {
            BTreeSet::new()
        };
        // Copy-struct locals split into word variables (#1090). A nested
        // graph shares its enclosing graph's locals, so only a graph that
        // declares a local itself splits it.
        let mut split_ok = if self.operands_only && !self.in_fip_fn && return_to.is_none() {
            aggregates::split_locals(self.world, f, &self.generic_vars)
        } else {
            BTreeMap::new()
        };
        // A mutable capture needs one address on all control-flow
        // paths, including paths that never enter the scope.
        if !self.world.scoped_writes.is_empty() {
            for i in f.blocks.iter().flat_map(|b| &b.instructions) {
                if let Op::Closure { expr, aliases, .. } = &i.op
                    && let ExprKind::Closure { body, .. } = &expr.kind
                    && let Some(writes) = self
                        .world
                        .scoped_writes
                        .get(&crate::ir::nested_name("closure", &body.span))
                {
                    for name in writes {
                        let slot = aliases.get(name).unwrap_or(name);
                        registers_ok.remove(slot);
                        split_ok.remove(slot);
                    }
                }
            }
        }
        for (n, t) in &f.locals {
            let ty = crate::numeric::default_type(&substitute(t, &self.generic_vars));
            let layout = Layout::of(self.world, &ty)?;
            let existing = self.vars.get(n).copied();
            let var = if let Some(var) = existing {
                var
            } else {
                fresh_locals.insert(n.clone());
                let native_ty = if layout.aggregate() {
                    self.m.target_config().pointer_type()
                } else {
                    scalar(&ty, &[])?
                };
                let var = self.b.declare_var(native_ty);
                let zero = self.scalar_zero(native_ty);
                self.def_var(var, zero);
                self.vars.insert(n.clone(), var);
                self.local_types.insert(n.clone(), ty.clone());
                if let Some(reads) = split_ok.get(n) {
                    self.split_declare(&ty, var, reads)?;
                }
                var
            };
            if existing.is_some() {
                split_ok.remove(n);
            }
            // On the optimize path a numeric local that only pure calls
            // borrow stays a frontend SSA variable (a register): a place
            // argument spills it to a scratch slot for that one call, and
            // the call site restores it ([`register_locals`]). Every other
            // scalar local keeps a zeroed home slot.
            // A function's own by-value parameters qualify too; a nested
            // graph keeps whatever its enclosing graph chose for a shared
            // name.
            // So do the parameters a specialized call or a closure
            // invocation bound for this graph (#1278).
            let owned = existing.is_none()
                || (!self.pointers.contains_key(&var.as_u32())
                    && (return_to.is_none() || self.bound_params.contains(&var.as_u32())));
            if owned && registers_ok.contains(n) {
                self.register_locals.insert(var.as_u32());
            } else if !layout.aggregate()
                && !self.pointers.contains_key(&var.as_u32())
                && !self.register_locals.contains(&var.as_u32())
            {
                let value = self.use_var(var);
                // One word, or two for an `i128`/`u128`.
                let ptr = self.alloc(layout.size);
                self.store(ptr, value, &ty)?;
                self.set_pointer(var, ptr);
            }
        }
        // Where constructed aggregates are built (lane 7, #990).
        let homes = if self.operands_only && !self.in_fip_fn {
            aggregates::plan(
                self.world,
                f,
                &self.generic_vars,
                return_to.is_some(),
                &split_ok,
            )
        } else {
            BTreeMap::new()
        };
        let mut home_pointers = aggregates::HomePointers::new();
        let split_sources = aggregates::split_sources(f, &split_ok);
        // Reads whose split target the read itself bound (`split_copy`).
        let borrowed_scrutinees = crate::fip::borrowed_scrutinees(f);
        let mut bound_early = BTreeSet::new();
        // Sequence headers read once before the loops that keep them.
        let mut header_hoists = if self.operands_only && !self.in_fip_fn {
            crate::bounds_hoist::header_hoists(f)
        } else {
            vec![]
        };
        // Aggregate `in` parameters whose memory nothing can change for the
        // call (#1330): a function's own, or a specialized callee's bound to
        // such an address. A graph that rebinds the name loses it.
        let mut rebound = BTreeSet::new();
        for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
            if let Op::Bind { pattern, .. } = &inst.op {
                bound_names(pattern, &mut rebound);
            }
        }
        let handles = f
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.op, Op::Handle { .. }));
        for n in &rebound {
            if let Some(var) = self.vars.get(n) {
                self.scalar_enums.invariant_roots.remove(&var.as_u32());
            }
        }
        for p in &f.params {
            let Some(var) = self.vars.get(&p.name) else {
                continue;
            };
            let ty = crate::numeric::default_type(&substitute(&p.ty, &self.generic_vars));
            if p.pass != Pass::In || rebound.contains(&p.name) {
                self.scalar_enums.invariant_roots.remove(&var.as_u32());
            } else if return_to.is_none()
                && !handles
                && self.operands_only
                && Layout::of(self.world, &ty)?.aggregate()
                && !crate::seq::is_slice_type(&ty)
            {
                self.scalar_enums.invariant_roots.insert(var.as_u32());
            }
        }
        // Only a function's own graph has its parameters, unless a field
        // hoist reads through an invariant root: its words are then loaded
        // as read-only memory that Cranelift moves out of the caller's
        // loops.
        if return_to.is_some() {
            let roots = &self.scalar_enums.invariant_roots;
            header_hoists.retain(|h| {
                !h.entry
                    || (!h.place.path.is_empty()
                        && self
                            .vars
                            .get(&h.place.root)
                            .is_some_and(|v| roots.contains(&v.as_u32())))
            });
        }
        let mut hoisted_reads = BTreeMap::new();
        let mut entry_reads = BTreeMap::new();
        let mut values = BTreeMap::new();
        // A resumption can return through a shared handler dispatcher. Keep
        // virtual registers in frontend SSA variables so return edges receive
        // the appropriate phis instead of referring to non-dominating values.
        let mut registers = BTreeMap::new();
        for (id, ty) in &f.values {
            let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
            let layout = Layout::of(self.world, &ty)?;
            let native_ty = if layout.aggregate() {
                self.m.target_config().pointer_type()
            } else {
                scalar(&ty, &[])?
            };
            let register = self.b.declare_var(native_ty);
            let zero = self.scalar_zero(native_ty);
            self.def_var(register, zero);
            registers.insert(*id, register);
        }
        // Read every value of the graph from its variable before each
        // instruction, or only the instruction's operands. Reading all of
        // them gives every block a parameter per value and costs values x
        // instructions (#931, #1151), so the optimize path and any graph
        // with more than `FULL_REFRESH_VALUES` values read operands only.
        // Small unoptimized graphs, which the Stage 1 corpus uses, keep the
        // full refresh and so their exact code.
        let refresh_all = !self.operands_only && registers.len() <= FULL_REFRESH_VALUES;
        let mut parameters = BTreeMap::new();
        for (i, block) in f.blocks.iter().enumerate() {
            for id in &block.params {
                let ty =
                    crate::numeric::default_type(&substitute(&f.values[id], &self.generic_vars));
                let layout = Layout::of(self.world, &ty)?;
                let value = self.b.append_block_param(
                    blocks[i],
                    if layout.aggregate() {
                        self.m.target_config().pointer_type()
                    } else {
                        scalar(&ty, &[])?
                    },
                );
                values.insert(*id, value);
                parameters.insert(*id, value);
            }
        }
        let ptr_ty = self.m.target_config().pointer_type();
        let mut join_slot_params: BTreeMap<usize, Vec<_>> = BTreeMap::new();
        for (&block_idx, joins) in &f.fip_join_slots {
            let mut entries = Vec::with_capacity(joins.len());
            for join in joins {
                let param = self.b.append_block_param(blocks[block_idx], ptr_ty);
                entries.push((join.dest_slot, param));
            }
            join_slot_params.insert(block_idx, entries);
        }
        // Where each block goes, which blocks lie on a loop and which are
        // sealed as soon as they are lowered ([`block_plan`]); the
        // `block_plan` swap hook answers it from Vesper (#2094).
        let targets = block_targets(f);
        let plan = crate::codegen_swap::installed()
            .block_plan
            .and_then(|hook| hook(&targets))
            .filter(|p| p.order.len() == f.blocks.len())
            .unwrap_or_else(|| block_plan(&targets));
        let BlockPlan {
            order,
            cyclic,
            sealed,
        } = plan;
        let base_cycle_depth = self.cycle_depth;
        // Box drop elaboration (`fip::elaborate_non_fip_drops`) solves
        // loops and early exits; refuse a graph it could not plan rather
        // than leak.
        if f.blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .any(|i| matches!(i.op, Op::Loop | Op::Exit { .. }))
            && f.values
                .values()
                .chain(f.locals.values())
                .any(|t| crate::fip::mentions_box(self.world, t))
            && !crate::fip::loop_drops_elaborated(self.world, f)
        {
            return Err(format!(
                "native '{}': {}",
                f.name,
                crate::loops::BOX_REFUSAL
            ));
        }
        let result_type = crate::numeric::default_type(&substitute(&f.result, &self.generic_vars));
        // Sequence and string drops: a function's own graph owns its slots;
        // a nested graph (a handled body or clause) owns only the locals it
        // declares, such as those of a call the inliner spliced into it.
        let drops = if self.in_fip_fn {
            vec![]
        } else if return_to.is_none() {
            self.seq_drop_slots(f, None)?
        } else {
            // A function inlined for its handler effects owns its `sink`
            // parameters as a separately compiled callee does; a handled
            // body or clause shares its parameters with its function.
            let inlined_function = !f.name.starts_with('$');
            let owned = fresh_locals
                .iter()
                .filter(|n| !f.params.iter().any(|p| &p.name == *n))
                .cloned()
                .chain(
                    f.params
                        .iter()
                        .filter(|p| {
                            // A `dyn` object lent `sink` stays the caller's
                            // to free ([`LentSinkBlock`]).
                            let dyn_param = matches!(&p.ty, Type::Named(g, _)
                                if crate::dyn_trait::is_dyn_generic(g))
                                || crate::dyn_trait::is_object(&substitute(
                                    &p.ty,
                                    &self.generic_vars,
                                ));
                            inlined_function && p.pass == Pass::Sink && !dyn_param
                        })
                        .map(|p| p.name.clone()),
                )
                .collect::<BTreeSet<_>>();
            self.seq_drop_slots(f, Some(&owned))?
        };
        // Writes that free what they replace, and temporaries never bound.
        let (replace, temporaries) = if self.drops_enabled() {
            let fresh = return_to.is_some().then_some(&fresh_locals);
            (
                crate::fip::replace_drops(self.world, f, fresh),
                crate::fip::temporary_drops(self.world, f),
            )
        } else {
            Default::default()
        };
        self.exits.push(ExitTarget {
            pad: None,
            owner: f.name.clone(),
            join: return_to,
            sret,
            result: result_type,
            drops,
            replace,
            fused: seq_native::fused_reads(f),
            header_words: BTreeMap::new(),
            fail_drops: Rc::new(if self.in_fip_fn || !self.drops_enabled() {
                BTreeMap::new()
            } else {
                crate::fip::fail_exit_drops(self.world, f)
            }),
            at: None,
            registers: Rc::new(registers.clone()),
            scope: Rc::new((
                self.vars.clone(),
                self.local_types.clone(),
                self.generic_vars.clone(),
            )),
            scalar: scalar_join.clone(),
        });
        // Seal each block once every predecessor is lowered (#1151): a block
        // left unsealed until `seal_all_blocks` gets a parameter for every
        // variable read in or below it, and removing the trivial ones again
        // is quadratic in large functions. Only the terminators below jump
        // to `blocks`, so an acyclic block whose predecessors are all done
        // can take no new edge. The entry and blocks on cycles are left to
        // `seal_all_blocks`.
        'blocks: for i in order {
            let block = &f.blocks[i];
            self.cycle_depth = base_cycle_depth + usize::from(cyclic.contains(&i));
            if self.b.current_block() != Some(blocks[i]) {
                self.b.switch_to_block(blocks[i]);
            }
            if sealed.contains(&i) {
                self.b.seal_block(blocks[i]);
            }
            for id in &block.params {
                self.def_var(registers[id], parameters[id]);
                values.insert(*id, parameters[id]);
                // Every value reaching a homed parameter was built in its
                // home (`aggregates::plan`), so its consumer skips the copy.
                if homes.contains_key(id) {
                    self.home_pointer(*id, &homes, &mut home_pointers, sret)?;
                }
            }
            self.drop_temporaries(&temporaries, f, i, crate::fip::AT_BLOCK_ENTRY, &values)?;
            // Borrowed parameters the function never changes are read once,
            // here, in the block that dominates every other.
            if i == 0 {
                for hoist in header_hoists.iter().filter(|h| h.entry) {
                    let receiver = if return_to.is_some() {
                        self.seq_invariant_field_view(&hoist.place, &hoist.ty)?
                    } else {
                        self.seq_entry_view(&hoist.place, &hoist.ty)?
                    };
                    for read in &hoist.reads {
                        hoisted_reads.insert(*read, receiver);
                        entry_reads.insert(*read, receiver);
                    }
                }
            }
            if let Some(entries) = join_slot_params.get(&i) {
                for &(dest_slot, param) in entries {
                    let var = self.b.declare_var(ptr_ty);
                    self.def_var(var, param);
                    self.reuse_slots.insert(dest_slot, var);
                }
            }
            let before_inst_drops = f.box_drops_before_inst.get(&i);
            let after_inst_drops = f.box_drops_after_inst.get(&i);
            for (inst_idx, inst) in block.instructions.iter().enumerate() {
                if let Some((_, steps)) = &tail
                    && let Some(step) = steps.get(&i)
                    && step.replaced.contains(&inst.dest)
                {
                    if inst.dest != step.finish {
                        continue;
                    }
                    self.tmc_step(
                        f,
                        step,
                        entry,
                        sret.expect("TMC requires a destination"),
                        &registers,
                    )?;
                    continue 'blocks;
                }
                if refresh_all {
                    for (id, register) in &registers {
                        values.insert(*id, self.use_var(*register));
                    }
                } else {
                    // Operands, and the values this instruction's Box drops
                    // read. Refreshing every register here made each local
                    // live across the whole graph, a block parameter at
                    // every join, whenever the function planned a drop (#1426).
                    let drop_reads = [before_inst_drops, after_inst_drops]
                        .into_iter()
                        .flatten()
                        .flatten()
                        .filter(|(d_idx, _)| *d_idx == inst_idx)
                        .filter_map(|(_, drop)| drop.value());
                    for id in crate::ir_inline::operands(&inst.op)
                        .into_iter()
                        .chain(drop_reads)
                    {
                        if let Some(register) = registers.get(&id) {
                            values.insert(id, self.use_var(*register));
                        }
                    }
                }
                // A read of a hoisted or invariant receiver is its hoisted
                // value in every block, not a copy through a block parameter,
                // so its header words are recognized as invariant everywhere.
                for id in crate::ir_inline::operands(&inst.op) {
                    if let Some(receiver) = entry_reads.get(&id).or_else(|| hoisted_reads.get(&id))
                    {
                        values.insert(id, *receiver);
                    }
                }
                if !self.in_fip_fn
                    && let Some(drops) = before_inst_drops
                {
                    for (d_idx, drop) in drops {
                        if *d_idx == inst_idx {
                            self.emit_fip_drop(drop, &values, inst.span.clone())?;
                        }
                    }
                }
                if inst.span.end != 0 {
                    self.set_location(inst.span.start);
                }
                if let Some(exit) = self.exits.last_mut() {
                    exit.at = Some((i, inst_idx));
                    exit.pad = f.fission.pads.get(&inst.dest).cloned();
                }
                let ty = crate::numeric::default_type(&substitute(&inst.ty, &self.generic_vars));
                let make = |kind| Expr {
                    kind,
                    span: inst.span.clone(),
                };
                let handler_state = if let Op::Handle { state_value, .. } = &inst.op {
                    *state_value
                } else {
                    None
                };
                // SH4 swap point (#1275): a family hook may emit this
                // instruction (`codegen_swap`); none is installed by default.
                // The hook is lent the walk's state and may re-enter it
                // (`codegen_swap::walk`, SH5 lane 1, #1324): `reentered`
                // asks it again once the Rust arm below has emitted.
                let mut walk_kept = Vec::new();
                let (swapped, reentered) =
                    if crate::codegen_swap::walk::wanted(self.world, &inst.op) {
                        let plans = WalkPlans {
                            hoisted: hoisted_reads.contains_key(&inst.dest),
                            homed: matches!(&inst.op, Op::Read { root, .. }
                            if homes.contains_key(&inst.dest) && self.vars.contains_key(root)),
                            split_source: split_sources.contains_key(&inst.dest),
                            array: match &inst.op {
                                Op::Read { .. } => native_arrays::read_in_place(f, i, inst_idx),
                                Op::Write { op, value, .. } => {
                                    op.starts_with(crate::arrays::WRITE_PREFIX)
                                        && native_arrays::written_pair(f, *value).is_some()
                                }
                                _ => false,
                            },
                            bound_early: matches!(&inst.op, Op::Bind { value, .. }
                            if bound_early.contains(value)),
                            placed: matches!(&inst.op, Op::Write { value, .. }
                            if aggregates::placed(&home_pointers, *value)),
                        };
                        self.walk_instruction(
                            f,
                            (i, inst_idx, inst),
                            &values,
                            &ty,
                            &registers,
                            plans,
                            &mut walk_kept,
                        )?
                    } else {
                        (None, None)
                    };
                let value = match &inst.op {
                    _ if swapped.is_some() => swapped.expect("guarded by is_some"),
                    Op::Loop => self.zero(),
                    Op::Exit { value, owner } => {
                        let v = values
                            .get(value)
                            .copied()
                            .ok_or_else(|| format!("undefined native IR value %{value}"))?;
                        let ty = f.values.get(value).cloned().unwrap_or(Type::Infer);
                        // A value built in the result buffer is not copied.
                        let placed = aggregates::placed(&home_pointers, *value);
                        self.exit_to(owner, v, &ty, placed)?;
                        self.zero()
                    }
                    Op::Constant(l) => self.expr(&make(ExprKind::Literal(l.clone())))?,
                    // The placeholder a diverging block leaves (`{ return e; }`
                    // as a match arm) carries the join's type: a float join
                    // needs a float zero, though the edge is never taken.
                    Op::Unit => match scalar(&ty, &[]) {
                        Ok(native) if is_float_type(native) => self.scalar_zero(native),
                        _ => self.zero(),
                    },
                    // Only the place is consumed by the call. Never load an
                    // uninitialized field to manufacture the unused SSA value.
                    Op::Read {
                        pass: Pass::Inout, ..
                    } if self.world.contracts.out_argument(&inst.span) => {
                        if Layout::of(self.world, &ty)?.aggregate() {
                            self.zero()
                        } else {
                            self.default_value(&ty)?
                        }
                    }
                    Op::Read { .. } if hoisted_reads.contains_key(&inst.dest) => {
                        hoisted_reads[&inst.dest]
                    }
                    // A split local's field is its variable; an aggregate
                    // read stores the words in its home or fresh storage.
                    Op::Read { root, path, .. } if self.split_of(root).is_some() => {
                        if let Some(target) = split_sources.get(&inst.dest)
                            && self.split_copy(root, path, target)?
                        {
                            bound_early.insert(inst.dest);
                            self.zero()
                        } else {
                            let into =
                                self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                            self.split_read(root, path, into)?
                        }
                    }
                    // The one read of a pass-through local yields the
                    // storage its `let` bound (`aggregates::plan`).
                    Op::Read { root, .. }
                        if homes.contains_key(&inst.dest) && self.vars.contains_key(root) =>
                    {
                        self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                        let var = self.vars[root];
                        self.use_var(var)
                    }
                    // An array read only indexed right away (§5): the
                    // element is read from the place, not from a copy.
                    Op::Read { root, path, .. }
                        if native_arrays::read_in_place(f, i, inst_idx)
                            && Layout::of(self.world, &ty).is_ok_and(|l| l.aggregate()) =>
                    {
                        let p = crate::check::Place {
                            root: root.clone(),
                            path: path.clone(),
                        };
                        self.address(&ir_place_expr(&p, inst.span.clone()))?
                    }
                    Op::Read {
                        root, path, pass, ..
                    } => {
                        let p = crate::check::Place {
                            root: root.clone(),
                            path: path.clone(),
                        };
                        let e = ir_place_expr(&p, inst.span.clone());
                        if path.is_empty()
                            && self.world.functions.contains_key(root)
                            && !self.vars.contains_key(root)
                        {
                            self.function_tag(root, &ty)?
                        } else if (*pass != Pass::Sink || split_sources.contains_key(&inst.dest))
                            && (Layout::of(self.world, &ty)?.aggregate()
                                // A function value lent `in` is its tag,
                                // as the callee reads it (§4.2).
                                || (*pass == Pass::Inout && matches!(ty, Type::Function { .. })))
                        {
                            self.address(&e)?
                        } else {
                            // A plain scalar local's read (SH4 lane 6).
                            let local = if path.is_empty()
                                && self.world.constructor(root).is_none()
                                && self.split_of(root).is_none()
                            {
                                self.vars.get(root).copied()
                            } else {
                                None
                            };
                            let read_ty = self.ty(&e);
                            let swapped = local.and_then(|var| self.read_local(var, &read_ty));
                            let value = match swapped {
                                Some(value) => value,
                                None => self.expr(&e)?,
                            };
                            if *pass == Pass::Sink && path.is_empty() {
                                self.seq_drop_moved(root);
                            } else if *pass == Pass::Sink
                                && self.needs_drop(&ty)
                                && self.split_place(&e).is_none()
                                && self.seq_drop_slot_kind(root).is_some_and(|k| {
                                    matches!(
                                        k,
                                        crate::fip::SeqDrop::Owned | crate::fip::SeqDrop::Fields
                                    )
                                })
                            {
                                let ptr = self.address(&e)?;
                                self.seq_drop_field_moved(root, ptr, &ty);
                            }
                            value
                        }
                    }
                    Op::Bind { value, .. } if bound_early.contains(value) => self.zero(),
                    Op::Bind { pattern, value } => {
                        let t = crate::numeric::default_type(&substitute(
                            &f.values[value],
                            &self.generic_vars,
                        ));
                        let mut slot_index = 0;
                        if !self.seq_fused_bind(inst.dest, pattern, *value)? {
                            self.seq_unfused_view(f, *value)?;
                            let bound = self.seq_drop_rebind(pattern, values[value])?;
                            self.borrowed_bind = borrowed_scrutinees.contains(value);
                            self.bind_ir(inst.dest, &mut slot_index, false, pattern, bound, &t)?;
                            self.borrowed_bind = false;
                            self.seq_drop_bound(pattern)?;
                        }
                        self.zero()
                    }
                    // Built in the destination (`aggregates::drop_unsafe_places`
                    // keeps the rule): the write is the construction itself.
                    Op::Write { value, .. } if aggregates::placed(&home_pointers, *value) => {
                        self.zero()
                    }
                    // An array element write (§5) takes its index and value
                    // straight from the pair built only for it.
                    Op::Write { place, op, value }
                        if op.starts_with(crate::arrays::WRITE_PREFIX)
                            && native_arrays::written_pair(f, *value).is_some() =>
                    {
                        let (index, element) = native_arrays::written_pair(f, *value).unwrap();
                        let mut path = place.split('.');
                        let p = crate::check::Place {
                            root: path.next().ok_or("empty IR place")?.into(),
                            path: path.map(str::to_owned).collect(),
                        };
                        let left = ir_place_expr(&p, inst.span.clone());
                        let index = *values
                            .get(&index)
                            .ok_or_else(|| format!("undefined native IR value %{index}"))?;
                        let element = *values
                            .get(&element)
                            .ok_or_else(|| format!("undefined native IR value %{element}"))?;
                        let element_ty = match f.values.get(value) {
                            Some(Type::Tuple(pair)) if pair.len() == 2 => {
                                substitute(&pair[1], &self.generic_vars)
                            }
                            _ => {
                                return Err(
                                    "native array write requires an (index, value) pair".into()
                                );
                            }
                        };
                        self.array_store(&inst.span, op, &left, index, element, &element_ty)?
                    }
                    Op::Write { place, op, value } => {
                        self.drop_replaced(place, op, (i, inst_idx))?;
                        self.seq_drop_overwrite(place)?;
                        let mut path = place.split('.');
                        let p = crate::check::Place {
                            root: path.next().ok_or("empty IR place")?.into(),
                            path: path.map(str::to_owned).collect(),
                        };
                        let left = ir_place_expr(&p, inst.span.clone());
                        let value_ty = f.values.get(value).map(|t| {
                            crate::numeric::default_type(&substitute(t, &self.generic_vars))
                        });
                        if self.operands_only
                            && op == "="
                            && let Some(value_ty) = value_ty
                            && Layout::of(self.world, &value_ty)?.aggregate()
                            && self.vars.contains_key(&p.root)
                            && self.split_of(&p.root).is_none()
                        {
                            // A whole aggregate is copied from its storage
                            // into the destination once, not through a
                            // temporary copy of the operand. Distinct places
                            // of one type are equal or disjoint (a value
                            // cannot contain itself without a `Box`), so the
                            // forward word copy is exact.
                            let source = *values
                                .get(value)
                                .ok_or_else(|| format!("undefined native IR value %{value}"))?;
                            let destination = self.address(&left)?;
                            self.store(destination, source, &value_ty)?;
                            self.zero()
                        } else {
                            let right = self.ir_temp(*value, &values, &f.values)?;
                            self.expr(&make(ExprKind::Assign(
                                op.as_str().into(),
                                Box::new(left),
                                Box::new(right),
                            )))?
                        }
                    }
                    Op::Unary(op, _) if op == OUT_STORAGE => {
                        let layout = Layout::of(self.world, &ty)?;
                        if layout.aggregate() {
                            self.alloc_uninit(layout.size)
                        } else {
                            self.default_value(&ty)?
                        }
                    }
                    Op::Unary(op, v) => {
                        let v = self.ir_temp(*v, &values, &f.values)?;
                        self.expr(&make(ExprKind::Unary(op.clone(), Box::new(v))))?
                    }
                    Op::Binary(op, a, b) => {
                        let a = self.ir_temp(*a, &values, &f.values)?;
                        let b = self.ir_temp(*b, &values, &f.values)?;
                        self.expr(&make(ExprKind::Binary(
                            op.as_str().into(),
                            Box::new(a),
                            Box::new(b),
                        )))?
                    }
                    // Built only for an array element write, which reads
                    // its operands directly (`native_arrays::written_pair`).
                    Op::Tuple(_) if native_arrays::written_pair(f, inst.dest).is_some() => {
                        self.zero()
                    }
                    Op::Tuple(ids) => {
                        let es = ids
                            .iter()
                            .map(|id| self.ir_temp(*id, &values, &f.values))
                            .collect::<Result<Vec<_>, _>>()?;
                        let into =
                            self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                        let built = ids
                            .iter()
                            .enumerate()
                            .filter(|(_, id)| aggregates::placed(&home_pointers, **id))
                            .map(|(i, _)| i.to_string())
                            .collect();
                        self.data_into(
                            None,
                            es.iter()
                                .enumerate()
                                .map(|(i, e)| (i.to_string(), e))
                                .collect(),
                            &ty,
                            into,
                            &built,
                        )?
                    }
                    Op::Data(name, _) if name == crate::check::OUT_STORAGE => {
                        let home =
                            self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                        self.destination_storage(&ty, home)?
                    }
                    Op::Data(name, fields) => {
                        let es = fields
                            .iter()
                            .map(|(n, id)| Ok((n.clone(), self.ir_temp(*id, &values, &f.values)?)))
                            .collect::<Result<Vec<_>, String>>()?;
                        let into =
                            self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                        let built = fields
                            .iter()
                            .filter(|(_, id)| aggregates::placed(&home_pointers, *id))
                            .map(|(n, _)| n.clone())
                            .collect();
                        self.data_into(
                            Some(name),
                            es.iter().map(|(n, e)| (n.clone(), e)).collect(),
                            &ty,
                            into,
                            &built,
                        )?
                    }
                    Op::Project(base, field) => {
                        let base = self.ir_temp(*base, &values, &f.values)?;
                        self.expr(&make(ExprKind::Field(Box::new(base), field.clone())))?
                    }
                    Op::Index(base, index) => {
                        let base = self.ir_temp(*base, &values, &f.values)?;
                        let index = self.ir_temp(*index, &values, &f.values)?;
                        self.expr(&make(ExprKind::Index(Box::new(base), Box::new(index))))?
                    }
                    Op::Call {
                        callee,
                        args,
                        capability,
                        types: instance,
                    } => {
                        let es = args
                            .iter()
                            .map(|a| {
                                // A slice view argument is a value, not a place,
                                // and so is a boxed object lent from a
                                // sequence element (§7.3).
                                if let Some(element) =
                                    self.element_view_arg(f, a, &values, &inst.span)?
                                {
                                    return Ok(Arg {
                                        pass: a.pass,
                                        explicit: true,
                                        projections: Vec::new(),
                                        expr: element,
                                    });
                                }
                                let view = a.place.is_none()
                                    && f.values.get(&a.value).is_some_and(|t| {
                                        crate::seq::is_slice_type(t)
                                            || crate::dyn_trait::is_boxed(t)
                                    });
                                let expr = if !view
                                    && (a.pass == Pass::Inout
                                        || (a.pass == Pass::In
                                            && !self.world.functions.contains_key(callee)
                                            && a.place.is_some()))
                                {
                                    ir_place_expr(
                                        a.place
                                            .as_ref()
                                            .ok_or("mutable IR argument lacks place")?,
                                        inst.span.clone(),
                                    )
                                } else {
                                    self.ir_temp(a.value, &values, &f.values)?
                                };
                                Ok(Arg {
                                    pass: a.pass,
                                    explicit: true,
                                    projections: Vec::new(),
                                    expr,
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        let site = make(ExprKind::Tuple(vec![]));
                        if callee != crate::ffi_lowering::types::PINNED_ADDRESS
                            && let Some(table) = self.constant_table(callee, f, inst.dest)?
                        {
                            table
                        } else if self.world.functions.contains_key(callee) {
                            self.current_call_slot = f.fip_call_slots.get(&inst.dest).cloned();
                            let into =
                                self.home_pointer(inst.dest, &homes, &mut home_pointers, sret)?;
                            let words = scalar_calls.get(&inst.dest);
                            self.scalar_enums.request = words.map(|(shape, _)| shape.clone());
                            self.scalar_enums.result = None;
                            let call_res = self.call_function_into(callee, &es, &site, into);
                            self.current_call_slot = None;
                            self.scalar_enums.request = None;
                            let call_res = call_res?;
                            if let Some((shape, ids)) = words {
                                // The call passed its result's words, or
                                // (when it was not specialized) its address.
                                let ws = match self.scalar_enums.result.take() {
                                    Some(ws) => ws,
                                    None => self.enum_words(call_res, shape)?,
                                };
                                for ((id, w), t) in ids.iter().zip(ws).zip(&shape.words) {
                                    let w = self.coerce(w, Some(t));
                                    values.insert(*id, w);
                                    self.def_var(registers[id], w);
                                }
                            }
                            call_res
                        } else if let Some((effect, op)) = callee.split_once("::") {
                            self.perform(effect, capability.as_deref(), instance, op, &es)?
                        } else if let Some(v) = self.float_call(callee, &es, &site)? {
                            // `fma` stays a call in the Place IR.
                            v
                        } else {
                            return Err("unknown IR native callee".into());
                        }
                    }
                    Op::Indirect { callee, args } => {
                        let es = args
                            .iter()
                            .map(|a| {
                                if let Some(element) =
                                    self.element_view_arg(f, a, &values, &inst.span)?
                                {
                                    return Ok(Arg {
                                        pass: a.pass,
                                        explicit: true,
                                        projections: Vec::new(),
                                        expr: element,
                                    });
                                }
                                let expr = if a.pass == Pass::Inout {
                                    ir_place_expr(
                                        a.place
                                            .as_ref()
                                            .ok_or("mutable closure argument lacks place")?,
                                        inst.span.clone(),
                                    )
                                } else {
                                    self.ir_temp(a.value, &values, &f.values)?
                                };
                                Ok(Arg {
                                    pass: a.pass,
                                    explicit: true,
                                    projections: Vec::new(),
                                    expr,
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        let callable = substitute(&f.values[callee], &self.generic_vars);
                        // A handler clause that ends in this call returns its
                        // value unchanged, and drops nothing after it.
                        self.tail_call = f.name.starts_with("$handler_clause_")
                            && inst_idx + 1 == block.instructions.len()
                            && returns_unchanged(f, &block.terminator, inst.dest)
                            && f.box_drops_after_inst.is_empty()
                            && f.box_drops_before_inst.is_empty()
                            && self
                                .exits
                                .last()
                                .is_some_and(|x| x.drops.is_empty() && x.replace.is_empty())
                            && temporaries.is_empty();
                        self.invoke_tag(
                            values[callee],
                            &callable,
                            &es,
                            &make(ExprKind::Tuple(vec![])),
                        )?
                    }
                    Op::Try(v) => {
                        let v = self.ir_temp(*v, &values, &f.values)?;
                        self.expr(&make(ExprKind::Try(Box::new(v))))?
                    }
                    Op::Vector { op, args } => {
                        let operands = args
                            .iter()
                            .map(|id| {
                                values
                                    .get(id)
                                    .copied()
                                    .ok_or_else(|| format!("undefined native IR value %{id}"))
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        self.vector_op(op, &operands)?
                    }
                    Op::Tiled {
                        op,
                        args,
                        capability,
                    } => {
                        let operands = args
                            .iter()
                            .map(|a| {
                                values.get(&a.value).copied().ok_or_else(|| {
                                    format!("undefined native IR value %{}", a.value)
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        self.tiled_op(op, &operands, capability.as_deref())?
                    }
                    Op::Seq { op, args } if self.seq_is_fused(inst.dest) => {
                        let receiver = args.first().ok_or("native try_get lacks a receiver")?;
                        let index = args.get(1).ok_or("native try_get lacks an index")?;
                        let operands = [values[&receiver.value], values[&index.value]];
                        let receiver_type = crate::numeric::default_type(&substitute(
                            &f.values[&receiver.value],
                            &self.generic_vars,
                        ));
                        // A hoisted read is in bounds by its loop's guard.
                        let checked = !matches!(op, crate::seq::SeqOp::Hoisted(_));
                        let view = self
                            .world
                            .element_views
                            .contains_key(&(inst.span.start, inst.span.end));
                        self.seq_fused_try_get(inst.dest, operands, &receiver_type, checked, view)?
                    }
                    Op::Seq { op, args } if op.place_primitive() => {
                        // `swap` and `replace` write their `inout` places.
                        let [a, b] = args.as_slice() else {
                            return Err(format!("native {} needs two operands", op.name()));
                        };
                        let place = |this: &mut Self, a: &crate::ir::Argument| {
                            // An element view (§13) is its element's place.
                            if let Some(element) =
                                this.element_view_arg(f, a, &values, &inst.span)?
                            {
                                return Ok(element);
                            }
                            a.place
                                .as_ref()
                                .map(|p| ir_place_expr(p, inst.span.clone()))
                                .ok_or_else(|| format!("native {} lacks a place", op.name()))
                        };
                        let first = place(self, a)?;
                        let second = if *op == crate::seq::SeqOp::Swap {
                            place(self, b)?
                        } else {
                            self.ir_temp(b.value, &values, &f.values)?
                        };
                        let ty = f
                            .values
                            .get(&a.value)
                            .map(|t| substitute(t, &self.generic_vars));
                        self.seq_place_primitive(*op, &[&first, &second], ty)?
                    }
                    Op::Seq { op, args } => {
                        let mut operands = Vec::new();
                        let mut operand_types = Vec::new();
                        for a in args {
                            operands.push(values.get(&a.value).copied().ok_or_else(|| {
                                format!("undefined native IR value %{}", a.value)
                            })?);
                            operand_types.push(crate::numeric::default_type(&substitute(
                                f.values.get(&a.value).ok_or("IR value lacks a type")?,
                                &self.generic_vars,
                            )));
                        }
                        // A growing operation writes its new handle back to the
                        // receiver's place (#1021).
                        let receiver = args
                            .first()
                            .and_then(|a| a.place.as_ref())
                            .filter(|_| op.has_receiver() && op.mutates())
                            .map(|p| ir_place_expr(p, inst.span.clone()));
                        let words = scalar_calls.get(&inst.dest);
                        self.scalar_enums.request = words.map(|(shape, _)| shape.clone());
                        self.scalar_enums.result = None;
                        let seq_res =
                            self.seq_op(*op, &operands, &operand_types, &ty, receiver.as_ref());
                        self.scalar_enums.request = None;
                        let seq_res = seq_res?;
                        if let Some((shape, ids)) = words {
                            let ws = match self.scalar_enums.result.take() {
                                Some(ws) => ws,
                                None => self.enum_words(seq_res, shape)?,
                            };
                            for ((id, w), t) in ids.iter().zip(ws).zip(&shape.words) {
                                let w = self.coerce(w, Some(t));
                                values.insert(*id, w);
                                self.def_var(registers[id], w);
                            }
                        }
                        seq_res
                    }
                    Op::Fip { op, args } => {
                        let operands = args
                            .iter()
                            .map(|a| {
                                values.get(&a.value).copied().ok_or_else(|| {
                                    format!("undefined native IR value %{}", a.value)
                                })
                            })
                            .collect::<Result<Vec<_>, String>>()?;
                        let actual = args.first().and_then(|a| f.values.get(&a.value)).map(|t| {
                            crate::numeric::default_type(&substitute(t, &self.generic_vars))
                        });
                        self.fip_op(op, &operands, &ty, actual.as_ref())?
                    }
                    Op::Closure { expr, aliases, .. } | Op::Handle { expr, aliases, .. } => {
                        let old_vars = self.vars.clone();
                        let old_types = self.local_types.clone();
                        let mut scoped_vars = BTreeMap::new();
                        let mut scoped_types = BTreeMap::new();
                        for (name, slot) in aliases {
                            if let Some(v) = old_vars.get(slot) {
                                scoped_vars.insert(name.clone(), *v);
                                scoped_types.insert(name.clone(), old_types[slot].clone());
                            }
                        }
                        self.vars = scoped_vars;
                        self.local_types = scoped_types;
                        let mut expr = expr.clone();
                        if let Some(id) = handler_state {
                            let name = format!("$handler_init{}", inst.dest);
                            let value = values[&id];
                            let ty = substitute(&f.values[&id], &self.generic_vars);
                            let variable = self.b.declare_var(self.b.func.dfg.value_type(value));
                            self.def_var(variable, value);
                            self.vars.insert(name.clone(), variable);
                            self.local_types.insert(name.clone(), ty);
                            if let ExprKind::Handle {
                                state: Some((_, init)),
                                ..
                            } = &mut expr.kind
                            {
                                **init = Expr {
                                    kind: ExprKind::Name(name),
                                    span: 0..0,
                                };
                            }
                        }
                        let result = self.expr(&expr);
                        self.vars = old_vars;
                        self.local_types = old_types;
                        result?
                    }
                };
                let value = match reentered {
                    Some(facts) => self.walk_resume(
                        f,
                        (i, inst_idx, inst),
                        &values,
                        &ty,
                        &registers,
                        &facts,
                        &mut walk_kept,
                        value,
                    )?,
                    None => value,
                };
                let value = self.coerce(value, Some(&ty));
                let value = if matches!(ty, Type::Function { .. })
                    && matches!(inst.op, crate::ir::Op::Read { .. })
                {
                    self.qualify_tag(value, &ty)
                } else {
                    value
                };
                if let Op::Read {
                    root,
                    path,
                    pass: Pass::In,
                    ..
                } = &inst.op
                    && path.is_empty()
                    && self
                        .vars
                        .get(root)
                        .is_some_and(|v| self.scalar_enums.invariant_roots.contains(&v.as_u32()))
                {
                    self.scalar_enums.invariant_pointers.insert(value);
                }
                values.insert(inst.dest, value);
                self.def_var(registers[&inst.dest], value);
                // A call that returns `Never` does not come back: what follows
                // is unreachable. Without the trap the failure helper's
                // return edge rejoins the code after it, and every value
                // live there is live across the call, which costs the hot
                // path callee-saved registers and frame spills.
                if inst.ty.name() == "Never"
                    && matches!(inst.op, crate::ir::Op::Call { .. })
                    && self.abi.optimize
                {
                    self.b
                        .ins()
                        .trap(ir::TrapCode::unwrap_user(UNREACHABLE_TRAP_CODE));
                    let dead = self.b.create_block();
                    self.b.switch_to_block(dead);
                }
                if inst.ty.name() != "Never" {
                    if self.drops_enabled()
                        && let Op::Project(base, field) = &inst.op
                    {
                        for field in self.projection_drop_fields(&f.values[base], field)? {
                            let address = self.offset(values[base], field.offset);
                            self.drop_in_place(address, &field.ty)?;
                        }
                    }
                    self.drop_temporaries(&temporaries, f, i, inst_idx, &values)?;
                }
                if !self.in_fip_fn
                    && inst.ty.name() != "Never"
                    && let Some(drops) = after_inst_drops
                {
                    for (d_idx, drop) in drops {
                        if *d_idx == inst_idx {
                            self.emit_fip_drop(drop, &values, inst.span.clone())?;
                        }
                    }
                }
            }
            if refresh_all {
                for (id, register) in &registers {
                    values.insert(*id, self.use_var(*register));
                }
            } else {
                let drop_reads = f
                    .box_drops_before_term
                    .get(&i)
                    .into_iter()
                    .flatten()
                    .filter_map(crate::fip::FipDrop::value);
                for id in crate::ir_inline::terminator_operands(&block.terminator)
                    .into_iter()
                    .chain(drop_reads)
                {
                    if let Some(register) = registers.get(&id) {
                        values.insert(id, self.use_var(*register));
                    }
                }
            }
            if !self.in_fip_fn
                && let Some(drops) = f.box_drops_before_term.get(&i)
            {
                for drop in drops {
                    self.emit_fip_drop(drop, &values, Span::default())?;
                }
            }
            for hoist in header_hoists
                .iter()
                .filter(|h| h.preheader == i && !h.entry)
            {
                let receiver = self.seq_hoist_header(&hoist.place, &hoist.ty)?;
                for read in &hoist.reads {
                    hoisted_reads.insert(*read, receiver);
                }
            }
            match &block.terminator {
                Terminator::Return(id) if scalar_join.is_some() => {
                    self.seq_drop_exit(self.exits.len() - 1)?;
                    let words = match scalar_returns.get(id) {
                        Some(ws) => ws.iter().map(|w| self.use_var(registers[w])).collect(),
                        None => {
                            let ty = crate::numeric::default_type(&substitute(
                                &f.result,
                                &self.generic_vars,
                            ));
                            let value = if f.values[id].name() == "Never" {
                                self.default_value(&ty)?
                            } else {
                                values[id]
                            };
                            let shape = scalar_join
                                .as_ref()
                                .ok_or("native enum words lack a shape")?;
                            self.enum_words(value, shape)?
                        }
                    };
                    match return_to {
                        Some(join) => {
                            let args: Vec<ir::BlockArg> =
                                words.into_iter().map(Into::into).collect();
                            self.jump(join, &args);
                        }
                        None => self.return_words(&words),
                    }
                }
                Terminator::Return(id) => {
                    self.seq_drop_exit(self.exits.len() - 1)?;
                    let ty =
                        crate::numeric::default_type(&substitute(&f.result, &self.generic_vars));
                    let value = if f.values[id].name() == "Never" {
                        self.default_value(&ty)?
                    } else {
                        values[id]
                    };
                    let value = if let Some(output) = sret {
                        if !aggregates::placed(&home_pointers, *id) {
                            let layout = Layout::of(self.world, &ty)?;
                            self.copy_bytes(value, output, layout.size);
                        }
                        self.zero()
                    } else {
                        value
                    };
                    if let Some(join) = return_to {
                        self.jump(join, &[value.into()]);
                    } else {
                        self.return_value(value);
                    }
                }
                Terminator::Jump { block, args } => {
                    let mut vs = vec![];
                    for (id, target) in args.iter().zip(&f.blocks[*block].params) {
                        let ty = crate::numeric::default_type(&substitute(
                            &f.values[target],
                            &self.generic_vars,
                        ));
                        vs.push(if f.values[id].name() == "Never" {
                            self.default_value(&ty)?
                        } else {
                            values[id]
                        });
                    }
                    let mut edge_args: Vec<ir::BlockArg> = vs.iter().map(|v| (*v).into()).collect();
                    if let Some(joins) = f.fip_join_slots.get(block) {
                        for join in joins {
                            let val = if let Some((_, sb, si)) =
                                join.incoming.iter().find(|&&(p, _, _)| p == i)
                            {
                                self.use_var(self.reuse_slots[&(*sb, *si)])
                            } else {
                                self.zero()
                            };
                            edge_args.push(val.into());
                        }
                    }
                    self.jump(blocks[*block], &edge_args);
                }
                Terminator::Branch { condition, yes, no } => {
                    let mut yes_args = Vec::new();
                    if let Some(joins) = f.fip_join_slots.get(yes) {
                        for join in joins {
                            let val = if let Some((_, sb, si)) =
                                join.incoming.iter().find(|&&(p, _, _)| p == i)
                            {
                                self.use_var(self.reuse_slots[&(*sb, *si)])
                            } else {
                                self.zero()
                            };
                            yes_args.push(val.into());
                        }
                    }
                    let mut no_args = Vec::new();
                    if let Some(joins) = f.fip_join_slots.get(no) {
                        for join in joins {
                            let val = if let Some((_, sb, si)) =
                                join.incoming.iter().find(|&&(p, _, _)| p == i)
                            {
                                self.use_var(self.reuse_slots[&(*sb, *si)])
                            } else {
                                self.zero()
                            };
                            no_args.push(val.into());
                        }
                    }
                    self.branch(
                        values[condition],
                        blocks[*yes],
                        &yes_args,
                        blocks[*no],
                        &no_args,
                    );
                }
                Terminator::Match { value, arms } => {
                    let ty = crate::numeric::default_type(&substitute(
                        &f.values[value],
                        &self.generic_vars,
                    ));
                    let mut fused_arms = vec![];
                    let mut closed = false;
                    for (p, target) in arms {
                        // The last arm a fused read can reach takes the edge
                        // without testing the bounds check again.
                        fused_arms.push(p);
                        let last = self.seq_fused_exhaustive(*value, &fused_arms);
                        if last && !f.fip_join_slots.contains_key(target) {
                            self.jump(blocks[*target], &[]);
                            closed = true;
                            break;
                        }
                        let next = self.b.create_block();
                        let condition = match self.seq_fused_condition(*value, p) {
                            Some(condition) => condition,
                            None => self.pattern_condition(p, values[value], &ty)?,
                        };
                        let mut arm_args = Vec::new();
                        if let Some(joins) = f.fip_join_slots.get(target) {
                            for join in joins {
                                let val = if let Some((_, sb, si)) =
                                    join.incoming.iter().find(|&&(p_idx, _, _)| p_idx == i)
                                {
                                    self.use_var(self.reuse_slots[&(*sb, *si)])
                                } else {
                                    self.zero()
                                };
                                arm_args.push(val.into());
                            }
                        }
                        self.branch(condition, blocks[*target], &arm_args, next, &[]);
                        // `next` has this branch as its only predecessor.
                        self.b.seal_block(next);
                        self.b.switch_to_block(next);
                    }
                    if !closed {
                        self.b
                            .ins()
                            .trap(ir::TrapCode::unwrap_user(UNREACHABLE_TRAP_CODE));
                    }
                }
                Terminator::Unreachable => {
                    self.b
                        .ins()
                        .trap(ir::TrapCode::unwrap_user(UNREACHABLE_TRAP_CODE));
                }
            }
        }
        self.exits.pop();
        self.cycle_depth = base_cycle_depth;
        Ok(())
    }
    /// `return value` from the graph lowered as `owner` (`Op::Exit`).
    fn exit_to(
        &mut self,
        owner: &str,
        value: ir::Value,
        ty: &Type,
        placed: bool,
    ) -> Result<(), String> {
        let target = self
            .exits
            .iter()
            .rev()
            .find(|t| t.owner == owner)
            .cloned()
            .ok_or_else(|| format!("native 'return' target '{owner}' is not being emitted"))?;
        let depth = self
            .exits
            .iter()
            .rposition(|t| t.owner == owner)
            .unwrap_or(0);
        self.seq_drop_exit(depth)?;
        let value = if ty.name() == "Never" {
            self.default_value(&target.result)?
        } else {
            value
        };
        if let Some(shape) = &target.scalar {
            let words = self.enum_words(value, shape)?;
            match target.join {
                Some(join) => {
                    let args: Vec<ir::BlockArg> = words.into_iter().map(Into::into).collect();
                    self.jump(join, &args);
                }
                None => self.return_words(&words),
            }
            let dead = self.b.create_block();
            self.b.switch_to_block(dead);
            return Ok(());
        }
        let value = if let Some(output) = target.sret {
            if !placed {
                let layout = Layout::of(self.world, &target.result)?;
                self.copy_bytes(value, output, layout.size);
            }
            self.zero()
        } else {
            value
        };
        if let Some(join) = target.join {
            self.jump(join, &[value.into()]);
        } else {
            self.return_value(value);
        }
        // Whatever follows the jump is emitted into a block nothing reaches.
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
        Ok(())
    }
    fn default_value(&mut self, ty: &Type) -> Result<ir::Value, String> {
        let l = Layout::of(self.world, ty)?;
        Ok(if l.aggregate() {
            self.alloc(l.size)
        } else if ty.name() == "f64" {
            self.b.ins().f64const(0.0)
        } else if ty.name() == "f32" {
            self.b.ins().f32const(0.0)
        } else if wide_native::is_wide(ty) {
            self.wide_const(0)
        } else {
            self.zero()
        })
    }
    fn copy_bindings(
        &mut self,
        vars: &BTreeMap<String, Variable>,
        types: &BTreeMap<String, Type>,
    ) -> Result<BTreeMap<String, Variable>, String> {
        let mut copy = BTreeMap::new();
        for (n, var) in vars {
            let value = self.use_var(*var);
            let layout = Layout::of(self.world, types.get(n).ok_or("capture lacks a type")?)?;
            let value = if layout.aggregate() {
                let ptr = self.alloc(layout.size);
                self.copy_bytes(value, ptr, layout.size);
                ptr
            } else {
                value
            };
            let fresh = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(fresh, value);
            copy.insert(n.clone(), fresh);
        }
        Ok(copy)
    }
    fn ty(&self, e: &Expr) -> Type {
        if !matches!(&e.kind,ExprKind::Name(n) if n.starts_with('$') || n.len() != e.span.end - e.span.start)
            && let Some(t @ Type::Function { .. }) =
                self.world.types.get(&(e.span.start, e.span.end))
        {
            return substitute(t, &self.generic_vars);
        }
        if let ExprKind::Name(n) = &e.kind
            && let Some(t) = self.local_types.get(n)
        {
            return t.clone();
        }
        if let ExprKind::Field(base, field) = &e.kind
            && let Some(t) = self
                .world
                .field(&self.ty(base), std::slice::from_ref(field))
        {
            return t;
        }
        crate::numeric::default_type(&substitute(
            self.world
                .types
                .get(&(e.span.start, e.span.end))
                .unwrap_or(&Type::Infer),
            &self.generic_vars,
        ))
    }
    fn destination_storage(
        &mut self,
        ty: &Type,
        home: Option<ir::Value>,
    ) -> Result<ir::Value, String> {
        let layout = Layout::of(self.world, ty)?;
        if layout.aggregate() {
            return Ok(home.unwrap_or_else(|| self.alloc_uninit(layout.size)));
        }
        // Scalar locals need an SSA definition before a branch. These
        // bits are inaccessible until every live path has stored a value.
        Ok(match ty.name() {
            "f32" => self.b.ins().f32const(0.0),
            "f64" => self.b.ins().f64const(0.0),
            "u128" | "i128" => self.wide_const(0),
            _ => self.zero(),
        })
    }
    /// Stack storage that is written before it is read, so it is not zeroed.
    fn alloc_uninit(&mut self, size: u32) -> ir::Value {
        if let Some(v) = self.swap_value(
            crate::codegen_swap::aggregate::ALLOC_UNINIT,
            &[u64::from(size)],
        ) {
            return v;
        }
        let slot = self.b.create_sized_stack_slot(ir::StackSlotData::new(
            ir::StackSlotKind::ExplicitSlot,
            size.max(8),
            3,
        ));
        self.b
            .ins()
            .stack_addr(self.m.target_config().pointer_type(), slot, 0)
    }
    fn alloc(&mut self, size: u32) -> ir::Value {
        if let Some(v) = self.swap_value(crate::codegen_swap::aggregate::ALLOC, &[u64::from(size)])
        {
            return v;
        }
        let slot = self.b.create_sized_stack_slot(ir::StackSlotData::new(
            ir::StackSlotKind::ExplicitSlot,
            size.max(8),
            3,
        ));
        let ptr = self
            .b
            .ins()
            .stack_addr(self.m.target_config().pointer_type(), slot, 0);
        for off in (0..size.max(8)).step_by(8) {
            let zero = self.zero();
            self.b
                .ins()
                .store(ir::MemFlags::new(), zero, ptr, off as i32);
        }
        ptr
    }
    fn copy_bytes(&mut self, from: ir::Value, to: ir::Value, size: u32) {
        self.write_info(to, self.info(from));
        if self
            .swap_aggregate(
                crate::codegen_swap::aggregate::COPY_BYTES,
                &[
                    crate::codegen_swap::word(from),
                    crate::codegen_swap::word(to),
                    u64::from(size),
                ],
            )
            .is_some()
        {
            return;
        }
        for off in (0..size).step_by(8) {
            let v = self
                .b
                .ins()
                .load(types::I64, ir::MemFlags::new(), from, off as i32);
            self.b.ins().store(ir::MemFlags::new(), v, to, off as i32);
        }
    }
    fn load(&mut self, ptr: ir::Value, ty: &Type) -> Result<ir::Value, String> {
        if Layout::of(self.world, ty)?.aggregate() {
            Ok(ptr)
        } else {
            let lane = scalar(ty, &[])?;
            let value = match self.swap_value(
                crate::codegen_swap::aggregate::LOAD,
                &[
                    crate::codegen_swap::word(ptr),
                    crate::codegen_swap::ty_code(lane),
                ],
            ) {
                Some(v) => v,
                None => self.b.ins().load(lane, ir::MemFlags::new(), ptr, 0),
            };
            self.write_info(value, self.info(ptr));
            Ok(value)
        }
    }
    fn store(&mut self, ptr: ir::Value, value: ir::Value, ty: &Type) -> Result<(), String> {
        self.write_info(ptr, self.info(value));
        let layout = Layout::of(self.world, ty)?;
        if layout.aggregate() {
            self.copy_bytes(value, ptr, layout.size);
        } else {
            let value = self.coerce(value, Some(ty));
            if self
                .swap_aggregate(
                    crate::codegen_swap::aggregate::STORE,
                    &[
                        crate::codegen_swap::word(ptr),
                        crate::codegen_swap::word(value),
                    ],
                )
                .is_none()
            {
                self.b.ins().store(ir::MemFlags::new(), value, ptr, 0);
            }
        }
        Ok(())
    }
    fn offset(&mut self, ptr: ir::Value, offset: i32) -> ir::Value {
        let field = match self.swap_value(
            crate::codegen_swap::aggregate::OFFSET,
            &[crate::codegen_swap::word(ptr), offset as i64 as u64],
        ) {
            Some(v) => v,
            None => self.b.ins().iadd_imm(ptr, i64::from(offset)),
        };
        self.infos.insert(
            field,
            self.info(ptr)
                .fields
                .get(&offset)
                .cloned()
                .unwrap_or_default(),
        );
        self.pointer_parents.insert(field, (ptr, offset));
        field
    }
    fn address(&mut self, e: &Expr) -> Result<ir::Value, String> {
        // A split local has no storage: a use that needs an address reads
        // a fresh copy (no use that writes through it reaches here,
        // `aggregates::split_locals`).
        if let Some((root, path)) = self.split_place(e) {
            let ty = self.ty(e);
            if Layout::of(self.world, &ty)?.aggregate() {
                return self.split_read(&root, &path, None);
            }
            let value = self.split_read(&root, &path, None)?;
            let ptr = self.alloc(Layout::of(self.world, &ty)?.size);
            self.store(ptr, value, &ty)?;
            return Ok(ptr);
        }
        match &e.kind {
            ExprKind::Name(n)
                if self
                    .vars
                    .get(n)
                    .is_some_and(|v| self.narrow_homes.contains_key(&v.as_u32())) =>
            {
                // A narrow element view is lent as a word of scratch and
                // written back when the borrowing call ends.
                let var = self.vars[n];
                let (address, elem) = self.narrow_homes[&var.as_u32()].clone();
                let value = self.use_var(var);
                let scratch = self.alloc_uninit(8);
                self.b.ins().store(ir::MemFlags::new(), value, scratch, 0);
                let pointer = self.b.use_var(address);
                self.element_writebacks.push((scratch, pointer, elem));
                Ok(scratch)
            }
            ExprKind::Name(n) => {
                let var = *self.vars.get(n).ok_or("unknown native place")?;
                let t = self.local_types.get(n).ok_or("native place lacks type")?;
                if Layout::of(self.world, t)?.aggregate() {
                    Ok(self.use_var(var))
                } else if let Some(ptr) = self.pointer(var) {
                    Ok(ptr)
                } else if self.register_locals.contains(&var.as_u32()) {
                    // A scratch copy for this one use: the variable stays in
                    // a register, and a mutable use restores it from the
                    // slot afterwards (`call_function`, `perform`,
                    // `invoke_closure_body`).
                    let value = self.use_var(var);
                    let size = self.b.func.dfg.value_type(value).bytes().max(8);
                    let ptr = self.alloc_uninit(size);
                    self.b.ins().store(ir::MemFlags::new(), value, ptr, 0);
                    self.write_info(ptr, self.info(value));
                    Ok(ptr)
                } else {
                    let value = self.use_var(var);
                    let size = self.b.func.dfg.value_type(value).bytes().max(8);
                    let ptr = self.alloc(size);
                    self.b.ins().store(ir::MemFlags::new(), value, ptr, 0);
                    self.write_info(ptr, self.info(value));
                    self.set_pointer(var, ptr);
                    Ok(ptr)
                }
            }
            ExprKind::Field(base, field) => {
                let layout = Layout::of(self.world, &self.ty(base))?;
                if let Some(name) = crate::check::out_index(field) {
                    let LayoutKind::Product(fields) = &layout.kind else {
                        return Err("indexed out argument requires an array".into());
                    };
                    let stride = fields.first().ok_or("empty destination array")?.layout.size;
                    let variable = self.vars.get(name).copied().ok_or("unknown out index")?;
                    let index = self.use_var(variable);
                    let ptr = self.address(base)?;
                    self.index_check(&e.span, index, fields.len() as u64)?;
                    let offset = self.b.ins().imul_imm(index, i64::from(stride));
                    return Ok(self.b.ins().iadd(ptr, offset));
                }
                if let Some(view) = crate::check::out_slice(field) {
                    let first = layout
                        .field(&view.start.to_string())
                        .ok_or("invalid out slice")?;
                    let ptr = self.address(base)?;
                    return Ok(self.offset(ptr, first.offset));
                }
                let f = layout.field(field).ok_or_else(|| {
                    format!("unknown native field '{field}' in {}", self.ty(base))
                })?;
                let ptr = self.address(base)?;
                Ok(self.offset(ptr, f.offset))
            }
            // An element view (§13): the element's address in its buffer.
            ExprKind::Index(base, index) if crate::seq::interval(e).is_none() => {
                self.seq_element_address(base, index)
            }
            _ => Err("native mutable argument requires a place".into()),
        }
    }
    fn bind(&mut self, p: &Pattern, value: ir::Value, ty: &Type) -> Result<(), String> {
        self.bind_with_box(false, p, value, ty)
    }
    fn bind_with_box(
        &mut self,
        inside_box: bool,
        p: &Pattern,
        value: ir::Value,
        ty: &Type,
    ) -> Result<(), String> {
        match &p.kind {
            PatternKind::Bind(n) if self.split_of(n).is_some() => self.split_write(n, &[], value),
            PatternKind::Bind(n) => {
                let bound_value = if inside_box {
                    let layout = Layout::of(self.world, ty)?;
                    if layout.aggregate() {
                        let copy = self.alloc(layout.size);
                        self.copy_bytes(value, copy, layout.size);
                        copy
                    } else {
                        value
                    }
                } else {
                    value
                };
                let var = self.bind_local(bound_value);
                self.vars.insert(n.clone(), var);
                self.local_types.insert(n.clone(), ty.clone());
                Ok(())
            }
            PatternKind::Wild => {
                if !self.in_fip_fn && crate::fip::type_contains_box(self.world, ty) {
                    self.drop_box_value(value, ty)?;
                }
                Ok(())
            }
            PatternKind::Literal(_) | PatternKind::Range { .. } => Ok(()),
            PatternKind::Tuple(ps) => {
                if ps.is_empty() {
                    return Ok(());
                }
                let layout = Layout::of(self.world, ty)?;
                let LayoutKind::Product(fields) = layout.kind else {
                    return Err("native tuple pattern requires product layout".into());
                };
                for (p, f) in ps.iter().zip(fields) {
                    let ptr = self.offset(value, f.offset);
                    let v = self.load(ptr, &f.ty)?;
                    self.bind_with_box(inside_box, p, v, &f.ty)?;
                }
                Ok(())
            }
            PatternKind::Constructor { name, fields, .. } => {
                if crate::fip::is_box_pattern(self.world, p) {
                    let inner = crate::fip::box_inner(self.world, ty)
                        .cloned()
                        .ok_or("Box pattern expects Box[T]")?;
                    let inner_val = self.load(value, &inner)?;
                    self.bind_with_box(true, &fields[0].1, inner_val, &inner)?;
                    if !self.in_fip_fn {
                        self.fip_box_free(value)?;
                    }
                    return Ok(());
                }
                let layout = Layout::of(self.world, ty)?;
                let (_, fs) = layout
                    .variant(name)
                    .ok_or("native pattern has unknown variant")?;
                for (n, p) in fields {
                    let f = fs
                        .iter()
                        .find(|f| &f.name == n)
                        .ok_or("native pattern has unknown field")?;
                    let ptr = self.offset(value, f.offset);
                    let v = self.load(ptr, &f.ty)?;
                    self.bind_with_box(inside_box, p, v, &f.ty)?;
                }
                if !self.in_fip_fn {
                    for f in fs {
                        if !fields.iter().any(|(n, _)| n == &f.name)
                            && crate::fip::type_contains_box(self.world, &f.ty)
                        {
                            let ptr = self.offset(value, f.offset);
                            let v = self.load(ptr, &f.ty)?;
                            self.drop_box_value(v, &f.ty)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
    fn bind_alias(&mut self, p: &Pattern, ptr: ir::Value, ty: &Type) -> Result<(), String> {
        match &p.kind {
            PatternKind::Bind(n) => {
                let value = self.load(ptr, ty)?;
                self.bind(p, value, ty)?;
                if !Layout::of(self.world, ty)?.aggregate() {
                    self.set_pointer(self.vars[n], ptr);
                }
            }
            PatternKind::Tuple(ps) => {
                if let LayoutKind::Product(fs) = Layout::of(self.world, ty)?.kind {
                    for (p, f) in ps.iter().zip(fs) {
                        let field = self.offset(ptr, f.offset);
                        self.bind_alias(p, field, &f.ty)?;
                    }
                }
            }
            PatternKind::Constructor { name, fields, .. } => {
                if crate::fip::is_box_pattern(self.world, p) {
                    let inner = crate::fip::box_inner(self.world, ty)
                        .cloned()
                        .ok_or("Box pattern expects Box[T]")?;
                    let box_ptr = self.load(ptr, ty)?;
                    return self.bind_alias(&fields[0].1, box_ptr, &inner);
                }
                let layout = Layout::of(self.world, ty)?;
                let (_, fs) = layout
                    .variant(name)
                    .ok_or("unknown borrowed pattern constructor")?;
                for (n, p) in fields {
                    let f = fs
                        .iter()
                        .find(|f| &f.name == n)
                        .ok_or("unknown borrowed pattern field")?;
                    let field = self.offset(ptr, f.offset);
                    self.bind_alias(p, field, &f.ty)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
    fn pattern_condition(
        &mut self,
        p: &Pattern,
        value: ir::Value,
        ty: &Type,
    ) -> Result<ir::Value, String> {
        Ok(match &p.kind {
            PatternKind::Wild | PatternKind::Bind(_) => self.pattern_true(),
            PatternKind::Literal(l) => match l {
                Literal::Int(n) if self.b.func.dfg.value_type(value) == types::I128 => {
                    let n = self.wide_const(*n);
                    self.b.ins().icmp(IntCC::Equal, value, n)
                }
                Literal::Int(n) => self.b.ins().icmp_imm(IntCC::Equal, value, *n as i64),
                // Only a `u128` holds it: the I128 bit pattern.
                Literal::WideInt(n) => {
                    let n = self.wide_const(*n as i128);
                    self.b.ins().icmp(IntCC::Equal, value, n)
                }
                Literal::Bool(b) => self.b.ins().icmp_imm(IntCC::Equal, value, i64::from(*b)),
                Literal::Float(n) => {
                    let ty = self.b.func.dfg.value_type(value);
                    let n = self.float_const(ty, *n);
                    self.b.ins().fcmp(FloatCC::Equal, value, n)
                }
                Literal::String(s) => {
                    let literal = self.string(s)?;
                    self.equal(value, literal, ty)?
                }
                Literal::ByteString(_) => return Err("byte string pattern".into()),
            },
            PatternKind::Range { first, last } => {
                use crate::numeric::{IntegerKind, default_type};
                let kind = IntegerKind::from_type(&default_type(ty))
                    .ok_or("range pattern needs an integer type")?;
                let low = first.integer_value().ok_or("invalid range start")?;
                let high = last.integer_value().ok_or("invalid range end")?;
                let (ge, le) = if kind.signed() {
                    (
                        IntCC::SignedGreaterThanOrEqual,
                        IntCC::SignedLessThanOrEqual,
                    )
                } else {
                    (
                        IntCC::UnsignedGreaterThanOrEqual,
                        IntCC::UnsignedLessThanOrEqual,
                    )
                };
                let vt = self.b.func.dfg.value_type(value);
                let (low, high) = if vt == types::I128 {
                    (
                        self.wide_const(low.pattern as i128),
                        self.wide_const(high.pattern as i128),
                    )
                } else {
                    (
                        self.b.ins().iconst(vt, low.pattern as i64),
                        self.b.ins().iconst(vt, high.pattern as i64),
                    )
                };
                let floor = self.b.ins().icmp(ge, value, low);
                let ceiling = self.b.ins().icmp(le, value, high);
                self.pattern_and(floor, ceiling)
            }
            PatternKind::Tuple(ps) => {
                let layout = Layout::of(self.world, ty)?;
                let LayoutKind::Product(fs) = layout.kind else {
                    return Ok(self.b.ins().iconst(types::I8, i64::from(ps.is_empty())));
                };
                let mut result = self.pattern_true();
                for (p, f) in ps.iter().zip(fs) {
                    let ptr = self.offset(value, f.offset);
                    let v = self.load(ptr, &f.ty)?;
                    let c = self.pattern_condition(p, v, &f.ty)?;
                    result = self.pattern_and(result, c);
                }
                result
            }
            PatternKind::Constructor { name, fields, .. } => {
                if crate::fip::is_box_pattern(self.world, p) {
                    let inner = crate::fip::box_inner(self.world, ty)
                        .cloned()
                        .ok_or("Box pattern expects Box[T]")?;
                    let inner_val = self.load(value, &inner)?;
                    return self.pattern_condition(&fields[0].1, inner_val, &inner);
                }
                let layout = Layout::of(self.world, ty)?;
                let (tag, fs) = layout
                    .variant(name)
                    .ok_or("native pattern has unknown variant")?;
                if matches!(layout.kind, LayoutKind::Enum(_)) {
                    let matches_tag = match self.swap_value(
                        crate::codegen_swap::aggregate::TAG_TEST,
                        &[crate::codegen_swap::word(value), tag as u64],
                    ) {
                        Some(v) => v,
                        None => {
                            let actual =
                                self.b.ins().load(types::I64, ir::MemFlags::new(), value, 0);
                            self.b.ins().icmp_imm(IntCC::Equal, actual, tag as i64)
                        }
                    };
                    if fields.is_empty() {
                        matches_tag
                    } else {
                        let done = self.pattern_open(matches_tag);
                        let mut result = self.pattern_true();
                        for (n, p) in fields {
                            let f = fs
                                .iter()
                                .find(|f| &f.name == n)
                                .ok_or("native pattern has unknown field")?;
                            let ptr = self.offset(value, f.offset);
                            let v = self.load(ptr, &f.ty)?;
                            let c = self.pattern_condition(p, v, &f.ty)?;
                            result = self.pattern_and(result, c);
                        }
                        self.pattern_close(done, result)
                    }
                } else {
                    let mut result = self.pattern_true();
                    for (n, p) in fields {
                        let f = fs
                            .iter()
                            .find(|f| &f.name == n)
                            .ok_or("native pattern has unknown field")?;
                        let ptr = self.offset(value, f.offset);
                        let v = self.load(ptr, &f.ty)?;
                        let c = self.pattern_condition(p, v, &f.ty)?;
                        result = self.pattern_and(result, c);
                    }
                    result
                }
            }
        })
    }
    /// SH4 swap point (#1275): an `aggregate` layout-helper request of
    /// the pilot family; `None` when no hook took it. A hook error is
    /// recorded and fails the compile (`codegen_swap::take_error`).
    fn swap_aggregate(&mut self, op: u32, args: &[u64]) -> Option<Vec<u64>> {
        crate::codegen_swap::request_or_record(
            crate::codegen_swap::Family::Aggregate,
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            op,
            args,
        )
    }
    /// The facts of instruction `inst` that a hook reads through the lent
    /// walk state ([`crate::codegen_swap::walk::query`]): built only when a
    /// hook of the instruction's family is in effect.
    fn walk_facts(
        &self,
        f: &crate::ir::FunctionIr,
        (block, index, inst): (usize, usize, &crate::ir::Instruction),
        ty: &Type,
        plans: WalkPlans,
    ) -> Result<crate::codegen_swap::walk::Facts, String> {
        use crate::codegen_swap::walk::{Facts, NONE, flags, kind, plan};
        use crate::ir::Op;
        let var_word = |n: &str| self.vars.get(n).map_or(NONE, |v| u64::from(v.as_u32()));
        let type_flags = |t: &Type, aggregate: u64, function: u64| -> Result<u64, String> {
            let mut bits = 0;
            if Layout::of(self.world, t)?.aggregate() {
                bits |= aggregate;
            }
            if matches!(t, Type::Function { .. }) {
                bits |= function;
            }
            Ok(bits)
        };
        // `Codegen::coerce` changes a value of type `t`.
        let coerces = |t: &Type| {
            crate::numeric::IntegerKind::from_type(t).is_some_and(|k| k.wide() || k.bits() < 64)
        };
        let place_flags = |root: &str, path: &[String]| -> Result<u64, String> {
            let p = crate::check::Place {
                root: root.into(),
                path: path.to_vec(),
            };
            let t = self.ty(&ir_place_expr(&p, inst.span.clone()));
            let mut bits = type_flags(&t, flags::PLACE_AGGREGATE, flags::PLACE_FUNCTION)?;
            if coerces(&t) {
                bits |= flags::PLACE_COERCES;
            }
            if self.world.constructor(root).is_some() {
                bits |= flags::PLACE_CONSTRUCTOR;
            }
            Ok(bits)
        };
        let value_type = |id: &crate::ir::ValueId| {
            f.values
                .get(id)
                .map(|t| crate::numeric::default_type(&substitute(t, &self.generic_vars)))
                .ok_or_else(|| format!("undefined native IR value %{id}"))
        };
        let mut facts = Facts::default();
        let mut bits = 0;
        for (on, bit) in [
            (plans.hoisted, plan::HOISTED),
            (plans.homed, plan::HOMED),
            (plans.split_source, plan::SPLIT_SOURCE),
            (plans.array, plan::ARRAY),
            (plans.bound_early, plan::BOUND_EARLY),
            (plans.placed, plan::PLACED),
            (!self.world.element_views.is_empty(), plan::ELEMENT_VIEWS),
        ] {
            if on {
                bits |= bit;
            }
        }
        let root_plan = |root: &str, bits: &mut u64| {
            if self.split_of(root).is_some() {
                *bits |= plan::SPLIT;
            }
        };
        match &inst.op {
            Op::Read {
                root, path, pass, ..
            } => {
                facts.kind = kind::READ;
                facts.place_var = var_word(root);
                facts.path_len = path.len() as u64;
                facts.pass = match pass {
                    Pass::In => 0,
                    Pass::Inout => 1,
                    Pass::Sink => 2,
                    Pass::Escrow => Pass::ESCROW_WIRE_TAG,
                    Pass::Out => unreachable!("out destinations cannot reach native lowering"),
                };
                facts.flags = type_flags(ty, flags::RESULT_AGGREGATE, flags::RESULT_FUNCTION)?
                    | place_flags(root, path)?;
                root_plan(root, &mut bits);
                if self.seq_drop_slot_kind(root).is_some() {
                    bits |= plan::DROP_SLOT;
                }
            }
            Op::Bind { pattern, value } => {
                facts.kind = kind::BIND;
                if let PatternKind::Bind(n) = &pattern.kind {
                    facts.place_var = var_word(n);
                    facts.path_len = 0;
                    root_plan(n, &mut bits);
                    if self.seq_drop_slot_kind(n).is_some() {
                        bits |= plan::DROP_SLOT;
                    }
                }
                facts.flags = type_flags(
                    &value_type(value)?,
                    flags::RESULT_AGGREGATE,
                    flags::RESULT_FUNCTION,
                )?;
                if self.seq_is_fused(*value) {
                    bits |= plan::FUSED;
                }
            }
            Op::Write { place, op, value } => {
                facts.kind = kind::WRITE;
                let mut parts = place.split('.');
                let root = parts.next().unwrap_or("");
                let path: Vec<String> = parts.map(str::to_owned).collect();
                facts.place_var = var_word(root);
                facts.path_len = path.len() as u64;
                facts.assign = u64::from(op == "=");
                facts.flags = type_flags(
                    &value_type(value)?,
                    flags::RESULT_AGGREGATE,
                    flags::RESULT_FUNCTION,
                )? | place_flags(root, &path)?;
                // `ir_temp` names the value with its substituted type, and
                // `expr` of the assignment reads the checker's type of
                // the span.
                let temp = substitute(
                    f.values.get(value).ok_or("IR value lacks a type")?,
                    &self.generic_vars,
                );
                if coerces(&temp) {
                    facts.flags |= flags::RESULT_COERCES;
                }
                let statement = crate::numeric::default_type(&substitute(
                    self.world
                        .types
                        .get(&(inst.span.start, inst.span.end))
                        .unwrap_or(&Type::Infer),
                    &self.generic_vars,
                ));
                if coerces(&statement) {
                    facts.flags |= flags::STATEMENT_COERCES;
                }
                root_plan(root, &mut bits);
                if self.seq_drop_slot_kind(place).is_some() {
                    bits |= plan::DROP_SLOT;
                }
                if op == "="
                    && self.drops_enabled()
                    && self
                        .exits
                        .last()
                        .is_some_and(|t| t.replace.contains(&(block, index)))
                {
                    bits |= plan::REPLACES;
                }
            }
            _ => {}
        }
        facts.plan = bits;
        facts.optimize = u64::from(self.operands_only);
        Ok(facts)
    }
    /// Asks the hook of `inst`'s family to emit it with the walk lent
    /// ([`crate::codegen_swap::walk`]), emitting the places it re-enters
    /// for. Answers the hook's value, or `None` for the Rust arm; with
    /// `Some(facts)` second the hook re-entered the whole instruction and
    /// is asked again after the Rust arm ([`Codegen::walk_resume`]).
    #[allow(clippy::too_many_arguments, clippy::type_complexity)]
    fn walk_instruction(
        &mut self,
        f: &crate::ir::FunctionIr,
        at: (usize, usize, &crate::ir::Instruction),
        values: &BTreeMap<crate::ir::ValueId, ir::Value>,
        ty: &Type,
        registers: &BTreeMap<crate::ir::ValueId, Variable>,
        plans: WalkPlans,
        kept: &mut Vec<u64>,
    ) -> Result<(Option<ir::Value>, Option<crate::codegen_swap::walk::Facts>), String> {
        use crate::codegen_swap::walk::{Answer, reentry};
        let facts = self.walk_facts(f, at, ty, plans)?;
        for _ in 0..=WALK_REENTRIES {
            match self.walk_call(f, at, values, ty, registers, &facts, kept)? {
                Answer::Rust => return Ok((None, None)),
                Answer::Value(v) => return Ok((Some(v), None)),
                Answer::Reenter(reentry::INSTRUCTION) => return Ok((None, Some(facts))),
                Answer::Reenter(kind) => {
                    let v = self.walk_place(at.2, kind)?;
                    kept.push(crate::codegen_swap::word(v));
                }
            }
        }
        Err(format!(
            "codegen hook re-entered one instruction more than {WALK_REENTRIES} times"
        ))
    }
    /// The hook's answer once the Rust arm emitted the instruction it
    /// re-entered for, as `value`.
    #[allow(clippy::too_many_arguments)]
    fn walk_resume(
        &mut self,
        f: &crate::ir::FunctionIr,
        at: (usize, usize, &crate::ir::Instruction),
        values: &BTreeMap<crate::ir::ValueId, ir::Value>,
        ty: &Type,
        registers: &BTreeMap<crate::ir::ValueId, Variable>,
        facts: &crate::codegen_swap::walk::Facts,
        kept: &mut Vec<u64>,
        value: ir::Value,
    ) -> Result<ir::Value, String> {
        use crate::codegen_swap::walk::Answer;
        kept.push(crate::codegen_swap::word(value));
        match self.walk_call(f, at, values, ty, registers, facts, kept)? {
            Answer::Value(v) => Ok(v),
            other => Err(format!(
                "codegen hook re-entered an instruction and then answered {other:?}"
            )),
        }
    }
    /// One call of the hook with the walk lent, its effects applied.
    #[allow(clippy::too_many_arguments)]
    fn walk_call(
        &mut self,
        f: &crate::ir::FunctionIr,
        (block, index, inst): (usize, usize, &crate::ir::Instruction),
        values: &BTreeMap<crate::ir::ValueId, ir::Value>,
        ty: &Type,
        registers: &BTreeMap<crate::ir::ValueId, Variable>,
        facts: &crate::codegen_swap::walk::Facts,
        kept: &mut Vec<u64>,
    ) -> Result<crate::codegen_swap::walk::Answer, String> {
        let maps = WalkMaps {
            pointers: &self.pointers,
            narrow: &self.narrow_homes,
            registers: &self.register_locals,
            split: &self.split,
            operands: crate::ir_inline::operands(&inst.op)
                .iter()
                .map(|id| registers.get(id).map(|v| v.as_u32()))
                .collect(),
        };
        // A site names an instruction of the program's own graph. A graph
        // the walk rewrote first (small enums as words, #1330) has other
        // instructions at those indices, so its requests carry no site.
        let function = match self.program.functions.get(&f.name) {
            Some(g) if std::ptr::eq(g, f) => f.name.as_str(),
            _ => "",
        };
        let (answer, effects) = crate::codegen_swap::walk::instruction(
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            (function, block, index, inst),
            values,
            ty,
            facts,
            &maps,
            kept,
        )?;
        self.walk_apply(f, inst, &effects)?;
        Ok(answer)
    }
    /// Applies a hook's walk effects: the bookkeeping of the Rust helpers
    /// they stand for.
    fn walk_apply(
        &mut self,
        f: &crate::ir::FunctionIr,
        inst: &crate::ir::Instruction,
        effects: &[crate::codegen_swap::walk::Effect],
    ) -> Result<(), String> {
        use crate::codegen_swap::walk::Effect;
        for effect in effects {
            match *effect {
                // `use_var`
                Effect::Used { var, value } => {
                    let mut info = self.info(value);
                    if let Some(stored) = self.variable_infos.get(&var) {
                        info.merge(stored);
                    }
                    self.infos.insert(value, info);
                }
                // `def_var`
                Effect::Defined { var, value } => {
                    let info = self.info(value);
                    self.variable_infos.entry(var).or_default().merge(&info);
                }
                // `store`, and `def_var`'s home store
                Effect::Stored { pointer, value } => {
                    let info = self.info(value);
                    self.write_info(pointer, info);
                }
                // `edge_info`, through `jump` and `branch`
                Effect::Edge {
                    block,
                    param,
                    value,
                } => {
                    if block.as_u32() as usize >= self.b.func.dfg.num_blocks() {
                        return Err(format!("codegen hook named no block {block}"));
                    }
                    let p = *self.b.block_params(block).get(param).ok_or_else(|| {
                        format!("codegen hook named no parameter {param} of {block}")
                    })?;
                    let mut info = self.info(p);
                    info.merge(&self.info(value));
                    self.infos.insert(p, info);
                }
                // `ir_temp`
                Effect::Temp { operand, var } => {
                    let id = *crate::ir_inline::operands(&inst.op)
                        .get(operand)
                        .ok_or_else(|| format!("codegen hook named no operand {operand}"))?;
                    let ty = substitute(
                        f.values.get(&id).ok_or("IR value lacks a type")?,
                        &self.generic_vars,
                    );
                    let name = format!("$ir_value{id}");
                    self.vars.insert(name.clone(), Variable::from_u32(var));
                    self.local_types.insert(name, ty);
                }
            }
        }
        Ok(())
    }
    /// The place of a `Read` or `Write`, emitted for a hook's re-entry.
    fn walk_place(
        &mut self,
        inst: &crate::ir::Instruction,
        kind: u32,
    ) -> Result<ir::Value, String> {
        use crate::codegen_swap::walk::reentry;
        let p = match &inst.op {
            crate::ir::Op::Read { root, path, .. } => crate::check::Place {
                root: root.clone(),
                path: path.clone(),
            },
            crate::ir::Op::Write { place, .. } => {
                let mut parts = place.split('.');
                crate::check::Place {
                    root: parts.next().ok_or("empty IR place")?.into(),
                    path: parts.map(str::to_owned).collect(),
                }
            }
            _ => {
                return Err("codegen hook re-entered a place of an instruction without one".into());
            }
        };
        let e = ir_place_expr(&p, inst.span.clone());
        match kind {
            reentry::PLACE_VALUE => self.expr(&e),
            reentry::PLACE_ADDRESS => self.address(&e),
            _ => Err(format!("codegen hook asked for unknown re-entry {kind}")),
        }
    }
    /// A `scalar` family request outside the graph walk (SH4 lane 6,
    /// #1280), answering one value; `None` emits the Rust code.
    fn swap_scalar(&mut self, op: u32, args: &[u64]) -> Option<ir::Value> {
        let results = self.swap_scalar_words(op, args)?;
        crate::codegen_swap::value_or_record(&results)
    }
    /// A `scalar` family request answering its result words.
    fn swap_scalar_words(&mut self, op: u32, args: &[u64]) -> Option<Vec<u64>> {
        crate::codegen_swap::request_or_record(
            crate::codegen_swap::Family::Scalar,
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            op,
            args,
        )
    }
    /// `checked_arithmetic`'s overflow test from the `scalar` hook.
    fn swap_overflow(
        &mut self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: ir::Value,
        b: ir::Value,
    ) -> Option<ir::Value> {
        use crate::codegen_swap::{scalar, word};
        let args = [
            scalar::op_word(op)?,
            scalar::kind_word(kind)?,
            word(a),
            word(b),
        ];
        self.swap_scalar(scalar::OVERFLOW, &args)
    }
    /// [`Codegen::swap_aggregate`] for a request answering one value.
    fn swap_value(&mut self, op: u32, args: &[u64]) -> Option<ir::Value> {
        let results = self.swap_aggregate(op, args)?;
        crate::codegen_swap::value_or_record(&results)
    }
    /// SH4 swap point (#1281): the `call` family's request for the call
    /// instruction of [`Codegen::call_function_into`] (a direct call of
    /// imported `fun`, or an indirect one of `target` under `sig`), whose
    /// arguments are `values`. `None` when no hook took it; the hook
    /// answers the call's results, and this returns the call.
    fn swap_call(
        &mut self,
        fun: Option<ir::FuncRef>,
        sig: ir::SigRef,
        target: Option<ir::Value>,
        values: &[ir::Value],
    ) -> Result<Option<ir::Inst>, String> {
        use crate::codegen_swap as swap;
        // A call with no result could not be found again from its answer.
        if swap::hook(swap::Family::Call).is_none()
            || self.b.func.dfg.signatures[sig].returns.is_empty()
        {
            return Ok(None);
        }
        let (op, mut args) = match (fun, target) {
            (Some(fun), _) => (swap::call::CALL, vec![u64::from(fun.as_u32())]),
            (None, Some(t)) => (
                swap::call::CALL_INDIRECT,
                vec![u64::from(sig.as_u32()), swap::word(t)],
            ),
            (None, None) => return Ok(None),
        };
        args.extend(values.iter().map(|v| swap::word(*v)));
        let Some(results) = swap::request(
            swap::Family::Call,
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            swap::Site::NONE,
            op,
            &args,
            None,
        )?
        else {
            return Ok(None);
        };
        let first = swap::value_of(results.get(..1).unwrap_or(&[]))?;
        let inst = self
            .b
            .func
            .dfg
            .value_def(first)
            .inst()
            .ok_or("call hook answered a value no instruction defines")?;
        let answered = results.iter().map(|w| *w as u32);
        if !self
            .b
            .func
            .dfg
            .inst_results(inst)
            .iter()
            .map(|v| v.as_u32())
            .eq(answered)
        {
            return Err("call hook answered values that are not its call's results".into());
        }
        Ok(Some(inst))
    }
    /// SH4 swap point (#1284): a `control` leaf request; `None` when no
    /// hook took it. A hook error is recorded and fails the compile
    /// (`codegen_swap::take_error`).
    fn swap_control(&mut self, op: u32, args: &[u64]) -> Option<Vec<u64>> {
        crate::codegen_swap::request_or_record(
            crate::codegen_swap::Family::Control,
            &mut self.b,
            &mut *self.m,
            self.world,
            self.program,
            op,
            args,
        )
    }
    /// The words of a `control` answer that must have `n` of them.
    pub(super) fn control_words<const N: usize>(
        &mut self,
        op: u32,
        args: &[u64],
    ) -> Option<[u64; N]> {
        let r = self.swap_control(op, args)?;
        match <[u64; N]>::try_from(r.as_slice()) {
            Ok(words) => Some(words),
            Err(_) => {
                crate::codegen_swap::record(format!(
                    "codegen hook answered {} words for control op {op}, not {N}",
                    r.len()
                ));
                None
            }
        }
    }
    /// `JOIN_BLOCK`: create a block with one parameter of `param_ty`.
    pub(super) fn control_join_block(&mut self, param_ty: ir::Type) -> ir::Block {
        if let Some([blk]) = self.control_words(
            crate::codegen_swap::control::JOIN_BLOCK,
            &[crate::codegen_swap::ty_code(param_ty)],
        ) {
            return ir::Block::from_u32(blk as u32);
        }
        let join = self.b.create_block();
        self.b.append_block_param(join, param_ty);
        join
    }
    /// `SWITCH_PARAM`: switch to `block` and read parameter `index`.
    pub(super) fn control_switch_param(&mut self, block: ir::Block, index: usize) -> ir::Value {
        if let Some([v]) = self.control_words(
            crate::codegen_swap::control::SWITCH_PARAM,
            &[u64::from(block.as_u32()), index as u64],
        ) {
            return ir::Value::from_u32(v as u32);
        }
        self.b.switch_to_block(block);
        self.b.block_params(block)[index]
    }
    /// `SWITCH_BLOCK`: switch emission to `block`.
    pub(super) fn control_switch_block(&mut self, block: ir::Block) {
        if self
            .control_words::<0>(
                crate::codegen_swap::control::SWITCH_BLOCK,
                &[u64::from(block.as_u32())],
            )
            .is_some()
        {
            return;
        }
        self.b.switch_to_block(block);
    }
    /// `JUMP_ARGS`: propagate `edge_info` and emit `jump block(args)`.
    pub(super) fn control_jump(&mut self, block: ir::Block, args: &[ir::BlockArg]) {
        self.edge_info(block, args);
        if crate::codegen_swap::hook(crate::codegen_swap::Family::Control).is_some()
            && let Some(values) = args
                .iter()
                .map(|a| a.as_value().map(crate::codegen_swap::word))
                .collect::<Option<Vec<_>>>()
        {
            let mut req = Vec::with_capacity(1 + values.len());
            req.push(u64::from(block.as_u32()));
            req.extend(values);
            if self
                .control_words::<0>(crate::codegen_swap::control::JUMP_ARGS, &req)
                .is_some()
            {
                return;
            }
        }
        self.b.ins().jump(block, args);
    }
    /// `STACK_ADDR`: address of `slot + offset`.
    pub(super) fn control_stack_addr(&mut self, slot: ir::StackSlot, offset: i32) -> ir::Value {
        if let Some([ptr]) = self.control_words(
            crate::codegen_swap::control::STACK_ADDR,
            &[u64::from(slot.as_u32()), offset as i64 as u64],
        ) {
            return ir::Value::from_u32(ptr as u32);
        }
        let pointer_type = self.m.target_config().pointer_type();
        self.b.ins().stack_addr(pointer_type, slot, offset)
    }
    /// Make `dispatch_trap` visible to `dyn_trait::native`.
    pub(super) fn control_trap(&mut self, code: u8) {
        self.dispatch_trap(code);
    }
    /// A closure, function or continuation tag constant.
    fn control_tag(&mut self, id: usize) -> ir::Value {
        if let Some([v]) = self.control_words(crate::codegen_swap::control::TAG, &[id as u64]) {
            return ir::Value::from_u32(v as u32);
        }
        self.b.ins().iconst(types::I64, id as i64)
    }
    /// A capture's stack slot and its address.
    fn capture_slot(&mut self, size: u32) -> (ir::StackSlot, ir::Value) {
        let op = crate::codegen_swap::control::CAPTURE_SLOT;
        if let Some([slot, address]) = self.control_words(op, &[u64::from(size)]) {
            return (
                ir::StackSlot::from_u32(slot as u32),
                ir::Value::from_u32(address as u32),
            );
        }
        let slot = self.b.create_sized_stack_slot(ir::StackSlotData::new(
            ir::StackSlotKind::ExplicitSlot,
            size,
            3,
        ));
        let pointer = self
            .b
            .ins()
            .stack_addr(self.m.target_config().pointer_type(), slot, 0);
        (slot, pointer)
    }
    /// `qualify_tag`'s re-numbering of descriptor `old` to `new`.
    fn qualify_select(
        &mut self,
        tag: ir::Value,
        old: usize,
        new: usize,
        acc: ir::Value,
    ) -> ir::Value {
        let args = [
            crate::codegen_swap::word(tag),
            old as u64,
            new as u64,
            crate::codegen_swap::word(acc),
        ];
        if let Some([v]) = self.control_words(crate::codegen_swap::control::QUALIFY, &args) {
            return ir::Value::from_u32(v as u32);
        }
        let matches = self.b.ins().icmp_imm(IntCC::Equal, tag, old as i64);
        let qualified = self.b.ins().iconst(types::I64, new as i64);
        self.b.ins().select(matches, qualified, acc)
    }
    /// One candidate of `invoke_tag`: emits into its `yes` block and
    /// returns its `no` block.
    fn dispatch_candidate(&mut self, tag: ir::Value, index: usize, single: bool) -> ir::Block {
        let args = [
            crate::codegen_swap::word(tag),
            index as u64,
            u64::from(single),
        ];
        if let Some([_, no]) = self.control_words(crate::codegen_swap::control::DISPATCH, &args) {
            return ir::Block::from_u32(no as u32);
        }
        let yes = self.b.create_block();
        let no = self.b.create_block();
        if single {
            self.jump(yes, &[]);
        } else {
            let condition = self.b.ins().icmp_imm(IntCC::Equal, tag, index as i64);
            self.branch(condition, yes, &[], no, &[]);
        }
        self.b.switch_to_block(yes);
        no
    }
    /// The end of a dispatch chain: `trap user(code)`.
    fn dispatch_trap(&mut self, code: u8) {
        let op = crate::codegen_swap::control::TRAP;
        if self.control_words::<0>(op, &[u64::from(code)]).is_some() {
            return;
        }
        self.b.ins().trap(ir::TrapCode::unwrap_user(code));
    }
    /// A non-tail resumption's save of `selector`: the slot, the
    /// `returned` block and the new selector `index`.
    fn resume_save(
        &mut self,
        selector: ir::Value,
        result_type: ir::Type,
        index: usize,
    ) -> (ir::StackSlot, ir::Block, ir::Value) {
        let args = [
            crate::codegen_swap::word(selector),
            crate::codegen_swap::ty_code(result_type),
            index as u64,
        ];
        let op = crate::codegen_swap::control::RESUME_SAVE;
        if let Some([slot, returned, selected]) = self.control_words(op, &args) {
            return (
                ir::StackSlot::from_u32(slot as u32),
                ir::Block::from_u32(returned as u32),
                ir::Value::from_u32(selected as u32),
            );
        }
        let saved = self.b.create_sized_stack_slot(ir::StackSlotData::new(
            ir::StackSlotKind::ExplicitSlot,
            8,
            3,
        ));
        self.b.ins().stack_store(selector, saved, 0);
        let returned = self.b.create_block();
        self.b.append_block_param(returned, result_type);
        let selected = self.b.ins().iconst(types::I64, index as i64);
        (saved, returned, selected)
    }
    /// The resumption's restore of the saved selector.
    fn resume_restore(&mut self, saved: ir::StackSlot) -> ir::Value {
        let op = crate::codegen_swap::control::RESUME_RESTORE;
        if let Some([v]) = self.control_words(op, &[u64::from(saved.as_u32())]) {
            return ir::Value::from_u32(v as u32);
        }
        self.b.ins().stack_load(types::I64, saved, 0)
    }
    /// One test of a handler's return dispatch: to `target` with `output`
    /// when the selector is `index`; emission continues in the next test.
    fn return_to(
        &mut self,
        selector: ir::Value,
        index: usize,
        target: ir::Block,
        output: ir::Value,
    ) {
        let args = [
            crate::codegen_swap::word(selector),
            index as u64,
            u64::from(target.as_u32()),
            crate::codegen_swap::word(output),
        ];
        let op = crate::codegen_swap::control::RETURN_TO;
        if self.control_words::<0>(op, &args).is_some() {
            self.edge_info(target, &[output.into()]);
            return;
        }
        let next = self.b.create_block();
        let condition = self.b.ins().icmp_imm(IntCC::Equal, selector, index as i64);
        self.branch(condition, target, &[output.into()], next, &[]);
        self.b.switch_to_block(next);
    }
    /// `pattern_condition`'s constant true.
    fn pattern_true(&mut self) -> ir::Value {
        match self.swap_value(crate::codegen_swap::aggregate::TRUE, &[]) {
            Some(v) => v,
            None => self.b.ins().iconst(types::I8, 1),
        }
    }
    /// `pattern_condition`'s conjunction.
    fn pattern_and(&mut self, a: ir::Value, c: ir::Value) -> ir::Value {
        let args = [crate::codegen_swap::word(a), crate::codegen_swap::word(c)];
        match self.swap_value(crate::codegen_swap::aggregate::AND, &args) {
            Some(v) => v,
            None => self.b.ins().band(a, c),
        }
    }
    /// Opens `pattern_condition`'s field diamond on `matches_tag`: returns
    /// the join block, emitting into the matched arm.
    fn pattern_open(&mut self, matches_tag: ir::Value) -> ir::Block {
        let args = [crate::codegen_swap::word(matches_tag)];
        if let Some(r) = self.swap_aggregate(crate::codegen_swap::aggregate::OPEN, &args)
            && let [done] = r[..]
        {
            return ir::Block::from_u32(done as u32);
        }
        let ok = self.b.create_block();
        let fail = self.b.create_block();
        let done = self.b.create_block();
        self.b.append_block_param(done, types::I8);
        self.b.ins().brif(matches_tag, ok, &[], fail, &[]);

        self.b.switch_to_block(fail);
        let zero = self.b.ins().iconst(types::I8, 0);
        self.b.ins().jump(done, &[zero.into()]);

        self.b.switch_to_block(ok);
        done
    }
    /// Closes the diamond with the matched arm's `result`.
    fn pattern_close(&mut self, done: ir::Block, result: ir::Value) -> ir::Value {
        let args = [u64::from(done.as_u32()), crate::codegen_swap::word(result)];
        if let Some(v) = self.swap_value(crate::codegen_swap::aggregate::CLOSE, &args) {
            return v;
        }
        self.b.ins().jump(done, &[result.into()]);

        self.b.switch_to_block(done);
        self.b.block_params(done)[0]
    }
    fn string(&mut self, text: &str) -> Result<ir::Value, String> {
        self.string_literal(text)
    }
    fn data(
        &mut self,
        name: Option<&str>,
        fields: Vec<(String, &Expr)>,
        ty: &Type,
    ) -> Result<ir::Value, String> {
        self.data_into(name, fields, ty, None, &BTreeSet::new())
    }
    /// Builds constructor `name` of `ty` in `into` (fresh storage when
    /// `None`); the fields in `built` were already built in place there
    /// ([`aggregates::plan`]).
    fn data_into(
        &mut self,
        name: Option<&str>,
        fields: Vec<(String, &Expr)>,
        ty: &Type,
        into: Option<ir::Value>,
        built: &BTreeSet<String>,
    ) -> Result<ir::Value, String> {
        let layout = Layout::of(self.world, ty)?;
        if !layout.aggregate() {
            return Ok(self.zero());
        }
        let (tag, fs) = if let Some(name) = name {
            let (tag, fs) = layout.variant(name).ok_or("unknown native constructor")?;
            (
                matches!(layout.kind, LayoutKind::Enum(_)).then_some(tag),
                fs,
            )
        } else {
            let LayoutKind::Product(fs) = &layout.kind else {
                return Err("tuple requires product layout".into());
            };
            (None, fs.as_slice())
        };
        let ptr = if self.operands_only {
            // Zero only the words of this constructor that no field (or
            // the tag) overwrites whole, such as the word of an `f32` field,
            // whose store writes only its low half. The words past the
            // variant's own fields are its inactive payload: no operation
            // reads them (manuscript §16.6, "inactive payload"), so they
            // are left as they are.
            let ptr = match into {
                Some(ptr) => ptr,
                None => self.alloc_uninit(layout.size),
            };
            let mut covered = BTreeSet::new();
            if tag.is_some() {
                covered.insert(0);
            }
            for (n, _) in &fields {
                if let Some(f) = fs.iter().find(|f| f.name == *n)
                    && f.ty.name() != "f32"
                {
                    let start = f.offset as u32;
                    covered.extend((start..start + f.layout.size).step_by(8));
                }
            }
            let end = if tag.is_some() {
                fs.iter()
                    .map(|f| f.offset as u32 + f.layout.size)
                    .max()
                    .unwrap_or(8)
            } else {
                layout.size.max(8)
            };
            let zeroed: Vec<u32> = (0..end)
                .step_by(8)
                .filter(|off| !covered.contains(off))
                .collect();
            let mut args = vec![crate::codegen_swap::word(ptr)];
            args.extend(zeroed.iter().map(|&off| u64::from(off)));
            if self
                .swap_aggregate(crate::codegen_swap::aggregate::ZERO_WORDS, &args)
                .is_none()
            {
                for off in zeroed {
                    let zero = self.zero();
                    self.b
                        .ins()
                        .store(ir::MemFlags::new(), zero, ptr, off as i32);
                }
            }
            ptr
        } else {
            self.alloc(layout.size)
        };
        if let Some(tag) = tag
            && self
                .swap_aggregate(
                    crate::codegen_swap::aggregate::TAG,
                    &[crate::codegen_swap::word(ptr), tag as u64],
                )
                .is_none()
        {
            let tag = self.b.ins().iconst(types::I64, tag as i64);
            self.b.ins().store(ir::MemFlags::new(), tag, ptr, 0);
        }
        for (n, e) in fields {
            if built.contains(&n) {
                continue;
            }
            let f = fs
                .iter()
                .find(|f| f.name == n)
                .ok_or("unknown native constructor field")?;
            // An aggregate local is copied straight into its field; reading
            // it as an expression would first copy it into a temporary.
            let direct = match &e.kind {
                ExprKind::Name(local)
                    if self.operands_only
                        && f.layout.aggregate()
                        && !self.world.functions.contains_key(local)
                        && self.world.constructor(local).is_none() =>
                {
                    self.vars.get(local).copied()
                }
                _ => None,
            };
            let value = match direct {
                Some(var) => self.use_var(var),
                None => self.expr(e)?,
            };
            let dest = self.offset(ptr, f.offset);
            self.store(dest, value, &f.ty)?;
        }
        if name == Some(crate::ffi_lowering::types::PINNED_TYPE)
            && crate::ffi_lowering::types::is_generated_pinned(self.world)
            && let Type::Named(_, args) = ty
            && let Some(elem_ty) = args.first()
        {
            // The buffer's element width in bytes, as `ChunkSeq` stores it
            // (`Layout::of` gives a scalar's word-sized slot: registering
            // `len * 8` bytes of a `Pinned[u8]` would claim memory past the
            // buffer and trap on an unrelated mapping allocated there).
            let stride = crate::seq::elem_bytes(self.world, elem_ty)?.max(1) as u64;
            let align = stride.clamp(1, 8);
            let handle = self
                .b
                .ins()
                .load(types::I64, ir::MemFlags::trusted(), ptr, 0);
            let len = self
                .b
                .ins()
                .load(types::I64, ir::MemFlags::trusted(), handle, 0);
            let addr = self
                .b
                .ins()
                .load(types::I64, ir::MemFlags::trusted(), handle, 16);
            self.foreign_range_register(addr, len, stride, align)?;
        }
        Ok(ptr)
    }
    fn equal(&mut self, a: ir::Value, b: ir::Value, ty: &Type) -> Result<ir::Value, String> {
        // SH4 swap point (#1275, lane 8 #1282): the `aggregate` hook may
        // emit the comparison and its equality helpers.
        if crate::codegen_swap::hook(crate::codegen_swap::Family::Aggregate).is_some()
            && let Some(results) = crate::codegen_swap::request(
                crate::codegen_swap::Family::Aggregate,
                &mut self.b,
                &mut *self.m,
                self.world,
                self.program,
                crate::codegen_swap::Site::NONE,
                crate::codegen_swap::aggregate::EQUAL,
                &[crate::codegen_swap::word(a), crate::codegen_swap::word(b)],
                Some(ty),
            )?
        {
            return crate::codegen_swap::value_of(&results);
        }
        emit_equal(&mut self.b, self.m, self.world, a, b, ty)
    }
    /// Lower `e` with its source span as the location of the instructions
    /// it emits ([`CodegenOptions::source_locations`]); the enclosing
    /// location is restored afterwards, so the rest of the parent's code
    /// keeps the parent's span. Synthetic expressions (`0..0`) keep the
    /// enclosing location.
    fn expr(&mut self, e: &Expr) -> Result<ir::Value, String> {
        // Nested expressions recurse here; see `ir_graph`.
        stacker::maybe_grow(LOWERING_RED_ZONE, LOWERING_STACK_SEGMENT, || {
            self.expr_located(e)
        })
    }
    fn expr_located(&mut self, e: &Expr) -> Result<ir::Value, String> {
        if !self.source_locations || e.span.end == 0 {
            return self.expr_at(e);
        }
        let saved = self.srcloc;
        self.set_location(e.span.start);
        let result = self.expr_at(e);
        self.srcloc = saved;
        self.b.set_srcloc(saved);
        result
    }
    fn set_location(&mut self, offset: usize) {
        if self.source_locations {
            self.srcloc = source_loc(offset);
            self.b.set_srcloc(self.srcloc);
        }
    }
    fn expr_at(&mut self, e: &Expr) -> Result<ir::Value, String> {
        let value = match &e.kind {
            ExprKind::Literal(l) => match l {
                Literal::Int(n) if wide_native::is_wide(&self.ty(e)) => self.wide_const(*n),
                Literal::Int(n) => self.b.ins().iconst(types::I64, *n as i64),
                Literal::WideInt(n) => self.wide_const(*n as i128),
                // An f32 literal is the f32 nearest its f64 value
                // (`vesper.float.ieee754/1`).
                Literal::Float(n) if self.ty(e).name() == "f32" => self.b.ins().f32const(*n as f32),
                Literal::Float(n) => self.b.ins().f64const(*n),
                Literal::Bool(b) => self.b.ins().iconst(types::I64, i64::from(*b)),
                Literal::String(s) => self.string(s)?,
                Literal::ByteString(s) => self.byte_string_literal(s)?,
            },
            ExprKind::Name(_)
                if self
                    .world
                    .uninitialized
                    .contains(&(e.span.start, e.span.end)) =>
            {
                self.destination_storage(&self.ty(e), None)?
            }
            ExprKind::Name(n) if self.split_of(n).is_some() => self.split_read(n, &[], None)?,
            ExprKind::Name(n) => {
                if self.world.functions.contains_key(n) && !self.vars.contains_key(n) {
                    return self.function_tag(n, &self.ty(e));
                }
                if self.world.constructor(n).is_some() {
                    return self.data(Some(n), vec![], &self.ty(e));
                }
                let v = self
                    .vars
                    .get(n)
                    .ok_or_else(|| format!("native value '{n}' is not a scalar local"))?;
                let value = self.use_var(*v);
                let ty = self.ty(e);
                let layout = Layout::of(self.world, &ty)?;
                if layout.aggregate() {
                    // The copy writes every word, so the optimize path
                    // does not zero it first.
                    let ptr = if self.operands_only {
                        self.alloc_uninit(layout.size)
                    } else {
                        self.alloc(layout.size)
                    };
                    self.copy_bytes(value, ptr, layout.size);
                    ptr
                } else if matches!(ty, Type::Function { .. }) {
                    self.qualify_tag(value, &ty)
                } else {
                    value
                }
            }
            ExprKind::Tuple(es) => self.data(
                None,
                es.iter()
                    .enumerate()
                    .map(|(i, e)| (i.to_string(), e))
                    .collect(),
                &self.ty(e),
            )?,
            ExprKind::Struct { name, fields } => self.data(
                Some(name),
                fields.iter().map(|(n, e)| (n.clone(), e)).collect(),
                &self.ty(e),
            )?,
            ExprKind::Field(..) if let Some((root, path)) = self.split_place(e) => {
                self.split_read(&root, &path, None)?
            }
            ExprKind::Field(base, field) => {
                let ptr = if crate::check::Place::from_expr(e).is_some() {
                    self.address(e)?
                } else {
                    let layout = Layout::of(self.world, &self.ty(base))?;
                    let f = layout.field(field).ok_or_else(|| {
                        format!("unknown native field '{field}' in {}", self.ty(base))
                    })?;
                    let base = self.expr(base)?;
                    self.offset(base, f.offset)
                };
                let ty = self.ty(e);
                let layout = Layout::of(self.world, &ty)?;
                let value = self.load(ptr, &ty)?;
                if layout.aggregate() {
                    let copy = self.alloc(layout.size);
                    self.copy_bytes(value, copy, layout.size);
                    copy
                } else {
                    value
                }
            }
            ExprKind::Index(..) if let Some(result) = self.seq_ast_expr(e) => result?,
            ExprKind::Index(base, index) => {
                let layout = Layout::of(self.world, &self.ty(base))?;
                let LayoutKind::Product(fs) = layout.kind else {
                    return Err("native indexing requires tuple".into());
                };
                // An element of an array place (§5) is read where it lies,
                // without copying the whole array first.
                let ptr = if crate::check::Place::from_expr(base).is_some() {
                    self.address(base)?
                } else {
                    self.expr(base)?
                };
                let index = self.expr(index)?;
                self.index_check(&e.span, index, fs.len() as u64)?;
                let f = fs.first().ok_or("index into empty tuple")?;
                let offset = self.b.ins().imul_imm(index, f.layout.size as i64);
                let address = self.b.ins().iadd(ptr, offset);
                let mut info = NativeInfo::default();
                for field in self.info(ptr).fields.values() {
                    info.merge(field);
                }
                self.write_info(address, info);
                let value = self.load(address, &f.ty)?;
                if f.layout.aggregate() {
                    let copy = self.alloc_uninit(f.layout.size);
                    self.copy_bytes(value, copy, f.layout.size);
                    copy
                } else {
                    value
                }
            }
            ExprKind::Block { statements, tail } => {
                let scope = self.vars.clone();
                let type_scope = self.local_types.clone();
                for s in statements {
                    match s {
                        Statement::Let { pat, value, .. } => {
                            let v = self.expr(value)?;
                            let ty = self.ty(value);
                            self.bind(pat, v, &ty)?;
                        }
                        Statement::Expr(statement) => {
                            self.expr(statement)?;
                            if self.ty(statement).name() == "Never" {
                                self.vars = scope;
                                self.local_types = type_scope;
                                return self.default_value(&self.ty(e));
                            }
                        }
                    }
                }
                let out = if let Some(t) = tail {
                    self.expr(t)?
                } else {
                    self.zero()
                };
                self.vars = scope;
                self.local_types = type_scope;
                out
            }
            ExprKind::Unary(op, v) if op == "*" => self.region_deref(v)?,
            ExprKind::Unary(op, v) if op == "~" => {
                let v = self.expr(v)?;
                self.b.ins().bnot(v)
            }
            ExprKind::Unary(op, v)
                if crate::numeric::float::is_float_intrinsic(op)
                    || (crate::numeric::conversion(op).is_some()
                        && crate::numeric::FloatKind::from_type(&self.ty(v)).is_some()) =>
            {
                // Place-IR form of a one-operand float intrinsic.
                let from = self.ty(v);
                let value = self.expr(v)?;
                let r = self
                    .float_unary(op, &from, value, &e.span)?
                    .ok_or("invalid native float intrinsic")?;
                self.coerce(r, Some(&self.ty(e)))
            }
            ExprKind::Binary(op, a, b) if crate::numeric::float::math_intrinsic(op).is_some() => {
                // Place-IR form of `min`/`max`.
                let flush = self.flushes(&e.span);
                let av = self.expr(a)?;
                let av = self.flush(flush, av);
                let bv = self.expr(b)?;
                let bv = self.flush(flush, bv);
                let op = crate::numeric::float::math_intrinsic(op).unwrap();
                let r = self.math(op, &[av, bv])?;
                self.flush(flush, r)
            }
            ExprKind::Unary(op, v) if crate::integer_widths::bit_builtin(op).is_some() => {
                // Place-IR form of a bit count (`integer_widths`).
                let value = self.expr(v)?;
                self.bit_builtin(op, value, None)?
            }
            ExprKind::Unary(op, v) if crate::numeric::conversion(op).is_some() => {
                let from = crate::numeric::IntegerKind::from_type(&self.ty(v));
                let value = self.expr(v)?;
                self.convert(op, from, value, &e.span)?
            }
            ExprKind::Unary(op, v) => {
                let kind = crate::numeric::IntegerKind::from_type(&self.ty(v));
                let v = self.expr(v)?;
                let float = is_float_type(self.b.func.dfg.value_type(v));
                let flush = float && self.flushes(&e.span);
                let v = self.flush(flush, v);
                if op == "-"
                    && let Some(kind) = kind
                    && self
                        .world
                        .overflow_ops
                        .contains(&(e.span.start, e.span.end))
                {
                    // Signed MIN and every nonzero unsigned value overflow.
                    // SH4 swap point (#1280): the `scalar` hook may emit
                    // the test of a one-word kind.
                    let swapped = crate::codegen_swap::scalar::kind_word(kind).and_then(|k| {
                        self.swap_scalar(
                            crate::codegen_swap::scalar::NEGATE,
                            &[k, crate::codegen_swap::word(v)],
                        )
                    });
                    let overflow = if let Some(flag) = swapped {
                        flag
                    } else if kind.unsigned() {
                        self.b.ins().icmp_imm(IntCC::NotEqual, v, 0)
                    } else if kind.wide() {
                        let min = self.wide_const(i128::MIN);
                        self.b.ins().icmp(IntCC::Equal, v, min)
                    } else {
                        self.b.ins().icmp_imm(IntCC::Equal, v, kind.min() as i64)
                    };
                    self.check_overflow(overflow)?;
                }
                match (op.as_str(), float) {
                    ("-", false) => self.b.ins().ineg(v),
                    ("-", true) => {
                        let r = self.b.ins().fneg(v);
                        self.flush(flush, r)
                    }
                    ("!", false) => {
                        let b = self.b.ins().icmp_imm(IntCC::Equal, v, 0);
                        self.b.ins().uextend(types::I64, b)
                    }
                    // Place-IR form of `widen_u64`: unsigned values are
                    // already zero-extended in I64.
                    (crate::capability_effects::WIDEN_INTRINSIC, false) => v,
                    _ => return Err("invalid native unary op".into()),
                }
            }
            ExprKind::Binary(op, a, b) if crate::integer_widths::bit_builtin(op).is_some() => {
                // Place-IR form of `wrapping_shl_k`/`wrapping_shr_k`.
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                self.bit_builtin(op, av, Some(bv))?
            }
            ExprKind::Binary(op, a, b) if crate::numeric::wrapping_operator(op).is_some() => {
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                let op = crate::numeric::wrapping_operator(op).unwrap_or(op);
                let value = self.binary(op, av, bv, false)?;
                self.coerce(value, Some(&self.ty(e)))
            }
            ExprKind::Binary(op, a, b)
                if let Some(base) = crate::numeric::saturating_operator(op) =>
            {
                let kind = crate::numeric::IntegerKind::from_type(&self.ty(a))
                    .ok_or("native saturating operator on a non-integer value")?;
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                self.saturating_arithmetic(base, kind, av, bv)?
            }
            ExprKind::Binary(op, a, b) if op == "&&" || op == "||" => {
                let lit = Expr {
                    kind: ExprKind::Literal(Literal::Bool(op == "||")),
                    span: e.span.clone(),
                };
                let (then, otherwise) = if op == "&&" {
                    (b.clone(), Box::new(lit))
                } else {
                    (Box::new(lit), b.clone())
                };
                self.expr(&Expr {
                    kind: ExprKind::If {
                        condition: a.clone(),
                        then,
                        otherwise: Some(otherwise),
                    },
                    span: e.span.clone(),
                })?
            }
            ExprKind::Binary(op, a, b)
                if crate::numeric::is_shift(op)
                    || crate::numeric::wrapping_shift(op).is_some()
                    || crate::numeric::rotate_intrinsic(op).is_some() =>
            {
                let kind = crate::numeric::IntegerKind::from_type(&self.ty(a))
                    .ok_or("native shift of a non-integer value")?;
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                self.shift(op, kind, av, bv, &e.span)?
            }
            ExprKind::Binary(op, a, b)
                if crate::strings::is_comparison(op)
                    && (crate::strings::is_text(&self.ty(a))
                        || crate::strings::is_text(&self.ty(b))) =>
            {
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                self.str_compare(op, av, bv)?
            }
            ExprKind::Binary(op, a, b) => {
                let ty = self.ty(a);
                let av = self.expr(a)?;
                let bv = self.expr(b)?;
                if matches!(op.as_str(), "==" | "!=")
                    && (Layout::of(self.world, &ty)?.aggregate()
                        || matches!(ty, Type::Function { .. })
                        || crate::fip::is_box_type(self.world, &ty))
                {
                    let eq = self.equal(av, bv, &ty)?;
                    let eq = if op == "!=" {
                        self.b.ins().icmp_imm(IntCC::Equal, eq, 0)
                    } else {
                        eq
                    };
                    self.b.ins().uextend(types::I64, eq)
                } else {
                    let kind = crate::numeric::IntegerKind::from_type(&ty);
                    let unsigned = kind.is_some_and(|k| k.unsigned());
                    if matches!(op.as_str(), "/" | "%")
                        && self.world.partial_ops.contains(&(e.span.start, e.span.end))
                    {
                        self.check_divisor(bv)?;
                    }
                    if let Some(kind) = kind
                        && self
                            .world
                            .overflow_ops
                            .contains(&(e.span.start, e.span.end))
                    {
                        self.checked_arithmetic(op, kind, av, bv)
                    } else if crate::capability_effects::bit_intrinsic(op).is_some() {
                        // Place-IR form of a bitwise intrinsic call.
                        let v = self.bitwise(op, kind, av, bv)?;
                        Ok(self.coerce(v, Some(&ty)))
                    } else {
                        let flush = self.flushes(&e.span);
                        let av = self.flush(flush, av);
                        let bv = self.flush(flush, bv);
                        let r = self.binary(op, av, bv, unsigned)?;
                        Ok(self.flush(flush, r))
                    }?
                }
            }
            ExprKind::Assign(op, l, r) if op.starts_with(crate::arrays::WRITE_PREFIX) => {
                self.array_write(e, op, l, r)?
            }
            ExprKind::Assign(op, l, r) => {
                let ty = self.ty(l);
                let layout = Layout::of(self.world, &ty)?;
                let value = self.expr(r)?;
                if matches!(op.as_str(), "/=" | "%=")
                    && self.world.partial_ops.contains(&(e.span.start, e.span.end))
                {
                    self.check_divisor(value)?;
                }
                let split = self.split_place(l);
                if let Some((root, path)) = split
                    && (op == "=" || self.split_word(&root, &path).is_some())
                {
                    // A split local's word is its variable (#1090).
                    let value = if op == "=" {
                        value
                    } else {
                        let (var, _) = self
                            .split_word(&root, &path)
                            .ok_or("native split field lacks a word")?;
                        let old = self.use_var(var);
                        self.compound_value(op, &ty, old, value, &e.span)?
                    };
                    self.split_write(&root, &path, value)?;
                } else if let ExprKind::Name(n) = &l.kind {
                    let var = *self.vars.get(n).ok_or("unknown native local")?;
                    let value = if op == "=" {
                        value
                    } else {
                        let old = self.use_var(var);
                        self.compound_value(op, &ty, old, value, &e.span)?
                    };
                    if layout.aggregate() {
                        let ptr = self.use_var(var);
                        self.store(ptr, value, &ty)?;
                    } else {
                        self.def_local(var, value);
                        if let Some(destination) = self.pointer(var) {
                            self.store(destination, value, &ty)?;
                        }
                    }
                } else {
                    let ptr = self.address(l)?;
                    let value = if op == "=" {
                        value
                    } else {
                        let old = self.load(ptr, &ty)?;
                        self.compound_value(op, &ty, old, value, &e.span)?
                    };
                    self.store(ptr, value, &ty)?;
                }
                self.zero()
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let condition = self.expr(condition)?;
                let yes = self.b.create_block();
                let no = self.b.create_block();
                let join = self.b.create_block();
                self.branch(condition, yes, &[], no, &[]);
                let scope = self.vars.clone();
                self.b.switch_to_block(yes);
                let a = self.expr(then)?;
                let a = if self.ty(then).name() == "Never" {
                    self.default_value(&self.ty(e))?
                } else {
                    a
                };
                let ty = self.b.func.dfg.value_type(a);
                self.b.append_block_param(join, ty);
                self.jump(join, &[a.into()]);
                self.vars = scope.clone();
                self.b.switch_to_block(no);
                let b = if let Some(other) = otherwise {
                    self.expr(other)?
                } else {
                    self.zero()
                };
                let b = if otherwise
                    .as_ref()
                    .is_some_and(|e| self.ty(e).name() == "Never")
                {
                    self.default_value(&self.ty(e))?
                } else {
                    b
                };
                if self.b.func.dfg.value_type(b) != ty {
                    return Err("native branch type mismatch".into());
                }
                self.jump(join, &[b.into()]);
                self.vars = scope;
                self.b.switch_to_block(join);
                self.b.block_params(join)[0]
            }
            ExprKind::Match { value, arms } => {
                let ty = self.ty(value);
                let v = self.expr(value)?;
                let join = self.b.create_block();
                let scope = self.vars.clone();
                let type_scope = self.local_types.clone();
                let mut result_ty = None;
                for (p, body) in arms {
                    let yes = self.b.create_block();
                    let no = self.b.create_block();
                    let condition = self.pattern_condition(p, v, &ty)?;
                    self.branch(condition, yes, &[], no, &[]);
                    self.b.switch_to_block(yes);
                    self.bind(p, v, &ty)?;
                    let result = self.expr(body)?;
                    let result = if self.ty(body).name() == "Never" {
                        self.default_value(&self.ty(e))?
                    } else {
                        result
                    };
                    let ty = self.b.func.dfg.value_type(result);
                    if let Some(expected) = result_ty {
                        if expected != ty {
                            return Err("native match type mismatch".into());
                        }
                    } else {
                        self.b.append_block_param(join, ty);
                        result_ty = Some(ty);
                    }
                    self.jump(join, &[result.into()]);
                    self.vars = scope.clone();
                    self.local_types = type_scope.clone();
                    self.b.switch_to_block(no);
                }
                self.b
                    .ins()
                    .trap(ir::TrapCode::unwrap_user(UNREACHABLE_TRAP_CODE));
                if result_ty.is_none() {
                    return Err("native empty match has no reachable result".into());
                }
                self.b.switch_to_block(join);
                self.vars = scope;
                self.local_types = type_scope;
                self.b.block_params(join)[0]
            }
            ExprKind::Call {
                callee,
                args,
                types: instance,
            } => {
                if let Some(result) = self.tiled_ast_call(callee, instance, args, e) {
                    return result;
                }
                if let Some(result) = self.seq_ast_expr(e) {
                    return result;
                }
                if let ExprKind::Name(n) = &callee.kind {
                    if let Some(var) = self.vars.get(n) {
                        let tag = self.use_var(*var);
                        return self.invoke_tag(tag, &self.ty(callee), args, e);
                    }
                    if !self.world.functions.contains_key(n)
                        && let Some(op) = crate::vector::VectorOp::resolve(
                            n,
                            instance,
                            &args.iter().map(|a| &a.expr).collect::<Vec<_>>(),
                            &args.iter().map(|a| self.ty(&a.expr)).collect::<Vec<_>>(),
                            &self.ty(e),
                        )
                    {
                        let mut operands = vec![];
                        for (i, a) in args.iter().enumerate() {
                            if crate::vector::is_operand(n, i, args.len()) {
                                operands.push(self.expr(&a.expr)?);
                            }
                        }
                        return self.vector_op(&op, &operands);
                    }
                    if crate::numeric::wrapping_intrinsic(n).is_some()
                        && !self.world.functions.contains_key(n)
                        && args.len() == 2
                    {
                        let a = self.expr(&args[0].expr)?;
                        let b = self.expr(&args[1].expr)?;
                        let v = self.binary(n, a, b, false)?;
                        return Ok(self.coerce(v, Some(&self.ty(e))));
                    }
                    // Bitwise intrinsics of the secret operations
                    // (`capability_effects`).
                    if !self.world.functions.contains_key(n) {
                        if crate::capability_effects::bit_intrinsic(n).is_some() && args.len() == 2
                        {
                            let kind = crate::numeric::IntegerKind::from_type(&self.ty(e));
                            let a = self.expr(&args[0].expr)?;
                            let b = self.expr(&args[1].expr)?;
                            let v = self.bitwise(n, kind, a, b)?;
                            return Ok(self.coerce(v, Some(&self.ty(e))));
                        }
                        if let Some(v) = self.float_call(n, args, e)? {
                            return Ok(v);
                        }
                        if crate::numeric::conversion(n).is_some() && args.len() == 1 {
                            let from =
                                crate::numeric::IntegerKind::from_type(&self.ty(&args[0].expr));
                            let value = self.expr(&args[0].expr)?;
                            let v = self.convert(n, from, value, &e.span)?;
                            return Ok(self.coerce(v, Some(&self.ty(e))));
                        }
                        if crate::numeric::rotate_intrinsic(n).is_some() && args.len() == 2 {
                            let kind =
                                crate::numeric::IntegerKind::from_type(&self.ty(&args[0].expr))
                                    .ok_or("native rotation of a non-integer value")?;
                            let a = self.expr(&args[0].expr)?;
                            let b = self.expr(&args[1].expr)?;
                            let v = self.shift(n, kind, a, b, &e.span)?;
                            return Ok(self.coerce(v, Some(&self.ty(e))));
                        }
                    }
                    if crate::fip::active(self.world)
                        && (n == crate::fip::BOX_NEW || n == crate::fip::BOX_NEW_IN_CALLER)
                        && args.len() == 1
                    {
                        let val = self.expr(&args[0].expr)?;
                        let fip_op = if n == crate::fip::BOX_NEW {
                            crate::fip::FipOp::BoxNew
                        } else {
                            crate::fip::FipOp::BoxNewInCaller
                        };
                        let actual = self.ty(&args[0].expr);
                        return self.fip_op(&fip_op, &[val], &self.ty(e), Some(&actual));
                    }
                    if self.world.constructor(n).is_some() {
                        self.data(
                            Some(n),
                            args.iter()
                                .enumerate()
                                .map(|(i, a)| (i.to_string(), &a.expr))
                                .collect(),
                            &self.ty(e),
                        )?
                    } else if self.world.functions.contains_key(n) {
                        self.call_function(n, args, e)?
                    } else if let Some((effect, op)) = n.split_once("::") {
                        self.perform(effect, None, instance, op, args)?
                    } else {
                        return Err(format!("unknown native callee '{n}'"));
                    }
                } else if let ExprKind::Field(base, method) = &callee.kind {
                    let label = if let ExprKind::Name(n) = &base.kind {
                        Some(n.as_str())
                    } else {
                        None
                    };
                    if let Some(effect) = self
                        .handlers
                        .iter()
                        .rev()
                        .find(|h| {
                            label.is_some_and(|l| {
                                self.capabilities.get(&format!("$label:{l}")) == Some(&h.identity)
                            })
                        })
                        .map(|h| h.effect.name.clone())
                    {
                        self.perform(&effect, label, &[], method, args)?
                    } else {
                        let target = format!("{}::{method}", self.ty(base).name());
                        if !self.world.functions.contains_key(&target) {
                            return Err(format!("unknown native method '{target}'"));
                        }
                        let mut actual = vec![Arg {
                            pass: Pass::In,
                            explicit: false,
                            projections: Vec::new(),
                            expr: *base.clone(),
                        }];
                        actual.extend(args.clone());
                        self.call_function(&target, &actual, e)?
                    }
                } else {
                    return Err("native indirect calls are not yet available".into());
                }
            }
            ExprKind::Try(value) => {
                let ty = self.ty(value);
                let layout = Layout::of(self.world, &ty)?;
                let (_, ok) = layout.variant("Ok").ok_or("'?' requires Result")?;
                let (_, err) = layout.variant("Err").ok_or("'?' requires Result")?;
                let ptr = self.expr(value)?;
                let tag = self.b.ins().load(types::I64, ir::MemFlags::new(), ptr, 0);
                let condition = self.b.ins().icmp_imm(IntCC::Equal, tag, 0);
                let yes = self.b.create_block();
                let no = self.b.create_block();
                let join = self.b.create_block();
                let result_ty = if Layout::of(self.world, &ok[0].ty)?.aggregate() {
                    self.m.target_config().pointer_type()
                } else {
                    scalar(&ok[0].ty, &[])?
                };
                self.b.append_block_param(join, result_ty);
                self.branch(condition, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                let value_ptr = self.offset(ptr, ok[0].offset);
                let result = self.load(value_ptr, &ok[0].ty)?;
                self.jump(join, &[result.into()]);
                self.b.switch_to_block(no);
                let error_ptr = self.offset(ptr, err[0].offset);
                let error = self.load(error_ptr, &err[0].ty)?;
                let instance = [err[0].ty.clone()];
                self.perform_values("Fail", None, &instance, "raise", vec![error], vec![])?;
                let unreachable = self.default_value(&ok[0].ty)?;
                self.jump(join, &[unreachable.into()]);
                self.b.switch_to_block(join);
                self.b.block_params(join)[0]
            }
            ExprKind::Closure { params, body, .. } => self.closure_tag(e, params, body)?,
            ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_) => {
                return Err("native loops and early exits are lowered from Place IR".into());
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                let output_type = self.ty(e);
                let output_layout = Layout::of(self.world, &output_type)?;
                let param_ty = if output_layout.aggregate() {
                    self.m.target_config().pointer_type()
                } else {
                    scalar(&output_type, &[])?
                };
                let (exit, dispatch, selector) = if let Some([exit, dispatch, selector, zero]) =
                    self.control_words(
                        crate::codegen_swap::control::HANDLE_SETUP,
                        &[crate::codegen_swap::ty_code(param_ty)],
                    ) {
                    let exit = ir::Block::from_u32(exit as u32);
                    let dispatch = ir::Block::from_u32(dispatch as u32);
                    let selector = Variable::from_u32(selector as u32);
                    let zero = ir::Value::from_u32(zero as u32);
                    self.note_def(selector, zero);
                    self.def_homes(selector, zero);
                    (exit, dispatch, selector)
                } else {
                    let exit = self.b.create_block();
                    self.b.append_block_param(exit, param_ty);
                    let dispatch = self.b.create_block();
                    self.b.append_block_param(
                        dispatch,
                        self.b.func.dfg.value_type(self.b.block_params(exit)[0]),
                    );
                    let selector = self.b.declare_var(types::I64);
                    let zero = self.zero();
                    self.def_var(selector, zero);
                    (exit, dispatch, selector)
                };
                let control = HandlerControl {
                    selector,
                    dispatch,
                    returns: Rc::new(RefCell::new(vec![exit])),
                    cycle_depth: self.cycle_depth,
                    exits_depth: self.exits.len(),
                    region_depth: self.open_regions.len(),
                };
                let captured = self.vars.clone();
                let captured_types = self.local_types.clone();
                let state_type = state.as_ref().map(|(_, s)| self.ty(s));
                let state = if let Some((_, s)) = state {
                    let value = self.expr(s)?;
                    let var = self.b.declare_var(self.b.func.dfg.value_type(value));
                    self.def_var(var, value);
                    Some(var)
                } else {
                    None
                };
                let mut effect = effect.clone();
                effect.args = effect
                    .args
                    .iter()
                    .map(|t| substitute(t, &self.generic_vars))
                    .collect();
                let mut free = crate::check::clause_free_names(ret);
                for op in ops {
                    free.extend(crate::check::clause_free_names(op));
                }
                let capture_types = captured_types
                    .iter()
                    .filter(|(n, _)| free.contains(*n))
                    .map(|(n, t)| (n.clone(), t.clone()))
                    .collect::<BTreeMap<_, _>>();
                let capture_variables = captured
                    .iter()
                    .filter(|(n, _)| free.contains(*n))
                    .map(|(n, v)| (n.clone(), *v))
                    .collect::<BTreeMap<_, _>>();
                let capture_variables = self.copy_bindings(&capture_variables, &capture_types)?;
                let outer_caps = self.capabilities.clone();
                let identity = format!("native-cap{}", self.next_capability);
                self.next_capability += 1;
                self.capabilities
                    .insert(format!("$effect:{}", effect.name), identity.clone());
                if let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args) {
                    self.capabilities.insert(key, identity.clone());
                }
                self.capabilities
                    .insert(format!("$static:$cap{}", e.span.start), identity.clone());
                if let Some(label) = &effect.label {
                    self.capabilities
                        .insert(format!("$label:{label}"), identity.clone());
                }
                let region = self.region_enter(&effect, ret)?;
                if let Some(id) = region {
                    self.open_regions.push(id);
                }
                self.handlers.push(Handler {
                    identity,
                    capabilities: outer_caps.clone(),
                    output_type: output_type.clone(),
                    effect,
                    state,
                    region,
                    state_type: state_type.clone(),
                    ops: ops.clone(),
                    captured: capture_variables.clone(),
                    captured_types: capture_types.clone(),
                    generic_vars: self.generic_vars.clone(),
                    control: control.clone(),
                });
                let body_value = self.shared_control("handler_body", body)?;
                self.region_exit(region)?;
                if region.is_some() {
                    self.open_regions.pop();
                }
                let body_type = self.ty(body);
                self.handlers.pop();
                self.capabilities = outer_caps;
                self.vars = self.copy_bindings(&capture_variables, &capture_types)?;
                self.local_types = capture_types;
                if let Some(state) = state {
                    let st = state_type.unwrap();
                    let tuple_type = Type::Tuple(vec![body_type.clone(), st.clone()]);
                    let layout = Layout::of(self.world, &tuple_type)?;
                    let ptr = self.alloc(layout.size);
                    let LayoutKind::Product(fs) = layout.kind else {
                        unreachable!()
                    };
                    let a = self.offset(ptr, fs[0].offset);
                    self.store(a, body_value, &body_type)?;
                    let b = self.offset(ptr, fs[1].offset);
                    let value = self.use_var(state);
                    self.store(b, value, &st)?;
                    self.bind(&ret.pats[0], ptr, &tuple_type)?;
                } else {
                    self.bind(&ret.pats[0], body_value, &body_type)?;
                }
                let result = self.shared_control("handler_clause", &ret.body)?;
                let result = if body_type.name() == "Never" {
                    self.default_value(&output_type)?
                } else {
                    result
                };
                {
                    self.control_jump(control.dispatch, &[result.into()]);
                    let output = self.control_switch_param(control.dispatch, 0);
                    let selector = self.use_var(control.selector);
                    for (index, target) in control.returns.borrow().iter().enumerate() {
                        self.return_to(selector, index, *target, output);
                    }
                    self.dispatch_trap(4);
                }
                self.vars = captured;
                self.local_types = captured_types;
                self.control_switch_param(exit, 0)
            }
        };
        let ty = self.ty(e);
        Ok(self.coerce(value, Some(&ty)))
    }
    /// Reduce a 64-bit lane to its canonical `t` form: narrow unsigned kinds
    /// are zero-extended and narrow signed kinds sign-extended.
    fn coerce(&mut self, v: ir::Value, t: Option<&Type>) -> ir::Value {
        if let Some(kind) = t.and_then(crate::numeric::IntegerKind::from_type) {
            let lane = self.b.func.dfg.value_type(v);
            // A one-word lane of a 128-bit kind (an untyped literal, or a
            // value read back as a word) extends; a 128-bit lane of a
            // one-word kind keeps its low word.
            if kind.wide() && lane == types::I64 {
                return if kind.signed() {
                    self.b.ins().sextend(types::I128, v)
                } else {
                    self.b.ins().uextend(types::I128, v)
                };
            }
            if !kind.wide() && lane == types::I128 {
                let low = self.b.ins().ireduce(types::I64, v);
                return self.coerce(low, t);
            }
        }
        if let Some(kind) = t.and_then(crate::numeric::IntegerKind::from_type)
            && kind.bits() < 64
            && self.b.func.dfg.value_type(v) == types::I64
        {
            if self.operands_only {
                // A narrow move (`mov r32, r32`, `movzx`, `movsx`) instead of
                // a mask the x86-64 encoder loads from the constant pool.
                let narrow = match kind.bits() {
                    8 => types::I8,
                    16 => types::I16,
                    _ => types::I32,
                };
                let low = self.b.ins().ireduce(narrow, v);
                return if kind.unsigned() {
                    self.b.ins().uextend(types::I64, low)
                } else {
                    self.b.ins().sextend(types::I64, low)
                };
            }
            if kind.unsigned() {
                return self.b.ins().band_imm(v, kind.mask() as i64);
            }
            let up = i64::from(64 - kind.bits());
            let high = self.b.ins().ishl_imm(v, up);
            return self.b.ins().sshr_imm(high, up);
        }
        v
    }
    /// Combine a compound assignment's operands before storing the result.
    fn compound_value(
        &mut self,
        op: &str,
        ty: &Type,
        old: ir::Value,
        value: ir::Value,
        span: &Span,
    ) -> Result<ir::Value, String> {
        let op = op.strip_suffix('=').ok_or("invalid compound assignment")?;
        let kind = crate::numeric::IntegerKind::from_type(ty);
        let result = if crate::numeric::is_shift(op) {
            let kind = kind.ok_or("native shift of a non-integer value")?;
            self.shift(op, kind, old, value, span)?
        } else if let Some(kind) = kind
            && self.world.overflow_ops.contains(&(span.start, span.end))
        {
            self.checked_arithmetic(op, kind, old, value)?
        } else {
            let flush = self.flushes(span);
            let old = self.flush(flush, old);
            let value = self.flush(flush, value);
            let unsigned = kind.is_some_and(|k| k.unsigned());
            let result = self.binary(op, old, value, unsigned)?;
            self.flush(flush, result)
        };
        Ok(self.coerce(result, Some(ty)))
    }

    /// `<<`, `>>` (raising `Fail[ArithOverflow]` when the checker could not
    /// prove the amount in range) and `rotate_left`/`rotate_right` on a
    /// canonical `kind` lane. Callers reduce the result with `coerce`.
    fn shift(
        &mut self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: ir::Value,
        n: ir::Value,
        span: &Span,
    ) -> Result<ir::Value, String> {
        if crate::numeric::is_shift(op) && self.world.overflow_ops.contains(&(span.start, span.end))
        {
            // Negative amounts are huge as unsigned lanes.
            // SH4 swap point (#1280): the `scalar` hook may emit the test.
            let args = [crate::codegen_swap::word(n), u64::from(kind.bits())];
            let bad = match self.swap_scalar(crate::codegen_swap::scalar::SHIFT_RANGE, &args) {
                Some(v) => v,
                None => self.b.ins().icmp_imm(
                    IntCC::UnsignedGreaterThanOrEqual,
                    n,
                    i64::from(kind.bits()),
                ),
            };
            self.check_overflow(bad)?;
        }
        let (op, n) = if let Some(base) = crate::numeric::wrapping_shift(op) {
            let n = if self.b.func.dfg.value_type(n) == types::I128 {
                self.b.ins().ireduce(types::I64, n)
            } else {
                n
            };
            (base, self.b.ins().band_imm(n, i64::from(kind.bits()) - 1))
        } else {
            (op, n)
        };
        if let Some(r) = self.wide_shift_const(op, kind, a, n) {
            return Ok(r);
        }
        Ok(match op {
            "<<" => self.b.ins().ishl(a, n),
            ">>" if kind.unsigned() => self.b.ins().ushr(a, n),
            ">>" => self.b.ins().sshr(a, n),
            _ => {
                let left = crate::numeric::rotate_intrinsic(op).ok_or("unknown native shift")?;
                // Rotate in the kind's own width; Cranelift takes the
                // amount modulo the width, matching `rem_euclid`.
                let narrow = match kind.bits() {
                    8 => types::I8,
                    16 => types::I16,
                    32 => types::I32,
                    _ => self.b.func.dfg.value_type(a),
                };
                let x = if narrow == self.b.func.dfg.value_type(a) {
                    a
                } else {
                    self.b.ins().ireduce(narrow, a)
                };
                let r = if left {
                    self.b.ins().rotl(x, n)
                } else {
                    self.b.ins().rotr(x, n)
                };
                if narrow == types::I64 || narrow == types::I128 {
                    r
                } else if kind.unsigned() {
                    self.b.ins().uextend(types::I64, r)
                } else {
                    self.b.ins().sextend(types::I64, r)
                }
            }
        })
    }
    /// A bit builtin of `integer_widths` (`leading_zeros_k`,
    /// `trailing_zeros_k`, `count_ones_k`, `wrapping_shl_k`,
    /// `wrapping_shr_k`) on a canonical lane: one `clz`, `ctz`, `popcnt`,
    /// `ishl`, `ushr` or `sshr` in the kind's own width (`lzcnt`, `tzcnt`
    /// and `popcnt` where the host has them, `clz`, `rbit`+`clz` and `cnt`
    /// on AArch64). Counts are `u32` lanes; shifts take the amount modulo
    /// the width and return a canonical `k` lane.
    fn bit_builtin(
        &mut self,
        name: &str,
        a: ir::Value,
        n: Option<ir::Value>,
    ) -> Result<ir::Value, String> {
        use crate::integer_widths::BitOp;
        let (op, kind) =
            crate::integer_widths::bit_builtin(name).ok_or("unknown native bit builtin")?;
        if kind.wide() {
            return self.wide_bit_builtin(op, kind, a, n);
        }
        let narrow = match kind.bits() {
            8 => types::I8,
            16 => types::I16,
            32 => types::I32,
            _ => types::I64,
        };
        let x = if narrow == types::I64 {
            a
        } else {
            self.b.ins().ireduce(narrow, a)
        };
        let (r, signed) = match op {
            BitOp::LeadingZeros => (self.b.ins().clz(x), false),
            BitOp::TrailingZeros => (self.b.ins().ctz(x), false),
            BitOp::CountOnes => (self.b.ins().popcnt(x), false),
            BitOp::WrappingNeg => (self.b.ins().ineg(x), kind.signed()),
            BitOp::WrappingShl | BitOp::WrappingShr => {
                // Cranelift shifts take the amount modulo the width of `x`.
                let n = n.ok_or("native bit shift without an amount")?;
                let r = match op {
                    BitOp::WrappingShl => self.b.ins().ishl(x, n),
                    _ if kind.unsigned() => self.b.ins().ushr(x, n),
                    _ => self.b.ins().sshr(x, n),
                };
                (r, kind.signed())
            }
        };
        Ok(if narrow == types::I64 {
            r
        } else if signed {
            self.b.ins().sextend(types::I64, r)
        } else {
            self.b.ins().uextend(types::I64, r)
        })
    }
    /// `parallel_for(in data, n, body)` on the JIT: hands the compiled
    /// `body` (`fn(data: u64, i: u64) -> u64`) to the Pulse pool runtime
    /// `vesper_parallel_for`, which returns once every iteration has run.
    /// `None` when the body or data does not fit that word ABI, so the call
    /// falls back to the prelude's sequential loop.
    fn parallel_for_call(
        &mut self,
        args: &[Arg],
        site: &Expr,
    ) -> Result<Option<ir::Value>, String> {
        // The body is a top-level function value without captures (the
        // optimize path hands it over as a renamed operand, so resolve the
        // value rather than the name).
        let body = self.expr(&args[2].expr)?;
        let info = self.info(body);
        let [target] = info.targets.iter().copied().collect::<Vec<_>>()[..] else {
            return Ok(None);
        };
        let Some(closure) = target.checked_sub(1).and_then(|i| self.closures.get(i)) else {
            return Ok(None);
        };
        let ClosureTarget::Function(function) = &closure.target else {
            return Ok(None);
        };
        if !closure.captures.is_empty() {
            return Ok(None);
        }
        let Some(f) = self.world.functions.get(function) else {
            return Ok(None);
        };
        // Capability and foreign effects need no evidence, so the body keeps
        // the word ABI; any other worker row (`Alloc`) runs sequentially.
        if !f.generics.is_empty() || f.effects.tail.is_some() || !capability_only(f) {
            return Ok(None);
        }
        let Some(&id) = self.ids.get(&instance_key(function, &BTreeMap::new())) else {
            return Ok(None);
        };
        let vars = call_vars(self.world, site, &self.generic_vars);
        let Some(data_ty) = vars.get("A") else {
            return Ok(None);
        };
        if matches!(data_ty, Type::Named(n, a) if a.is_empty() && (n == "f64" || n == "f32"))
            || crate::atomics::thread_affine(self.world, function, data_ty)
        {
            return Ok(None);
        }
        let layout = Layout::of(self.world, data_ty)?;
        let fun = self.m.declare_func_in_func(id, self.b.func);
        let sig = &self.b.func.dfg.signatures[self.b.func.dfg.ext_funcs[fun].signature];
        let word = AbiParam::new(types::I64);
        if sig.params != [word, word]
            || sig.returns.len() > 1
            || sig.returns.iter().any(|r| *r != word)
        {
            return Ok(None);
        }
        // From here on the call is committed: `data` and `n` are evaluated
        // once, in order.
        let data = if layout.aggregate() && crate::check::Place::from_expr(&args[0].expr).is_some()
        {
            self.address(&args[0].expr)?
        } else {
            self.expr(&args[0].expr)?
        };
        if self.b.func.dfg.value_type(data) != types::I64 {
            return Err("native parallel_for data is not one word".into());
        }
        let n = self.expr(&args[1].expr)?;
        // SH4 swap point (#1285): the `numeric` hook may emit the runtime
        // call (`codegen_swap::numeric::PARALLEL_FOR`).
        let words = [
            u64::from(fun.as_u32()),
            crate::codegen_swap::word(data),
            crate::codegen_swap::word(n),
        ];
        if let Some(v) = self.swap_numeric(crate::codegen_swap::numeric::PARALLEL_FOR, &words) {
            return Ok(Some(v));
        }
        let pointer = self.b.ins().func_addr(types::I64, fun);
        let mut runtime = self.m.make_signature();
        runtime.params.extend([word, word, word]);
        runtime.returns.push(word);
        let runtime = self
            .m
            .declare_function("vesper_parallel_for", Linkage::Import, &runtime)
            .map_err(|e| e.to_string())?;
        let runtime = self.m.declare_func_in_func(runtime, self.b.func);
        self.b.ins().call(runtime, &[pointer, data, n]);
        Ok(Some(self.zero()))
    }
    /// An atomic operation of `atomics` on the one element of the receiver's
    /// cell (`args[0]`, an `Atomic[T]`): one `atomic_load`, `atomic_store`,
    /// `atomic_rmw` or `atomic_cas` at the width of `T` (`bool` and `u8` are
    /// one byte), on the element at offset 0 of the sequence data. Operands
    /// and results are canonical lanes. Cranelift atomics are sequentially
    /// consistent, so the order arguments (literals, `E0820`) need no code.
    fn atomic_call(
        &mut self,
        op: crate::atomics::AtomicOp,
        args: &[Arg],
        site: &Expr,
        into: Option<ir::Value>,
    ) -> Result<ir::Value, String> {
        use crate::atomics::AtomicOp as A;
        use cranelift_codegen::ir::AtomicRmwOp as Rmw;
        let vars = call_vars(self.world, site, &self.generic_vars);
        let cell = vars.get("T").ok_or("native atomic without a cell type")?;
        let kind = crate::atomics::cell_kind(cell)
            .ok_or_else(|| format!("native atomics are not defined on Atomic[{cell}]"))?;
        let (narrow, signed) = match kind {
            None => (types::I8, false),
            Some(k) => (
                match k.bits() {
                    8 => types::I8,
                    16 => types::I16,
                    32 => types::I32,
                    _ => types::I64,
                },
                k.signed(),
            ),
        };
        if args.len() != 1 + op.values() + op.orders() {
            return Err("native atomic operation with the wrong arity".into());
        }
        let flags = ir::MemFlags::trusted();
        // `Atomic { cell }` -> sequence header `{len, cap, data}` -> element.
        let receiver = self.expr(&args[0].expr)?;
        // SH4 swap point (#1285): the `numeric` hook may emit the element
        // address and the operation (`codegen_swap::numeric::ATOMIC_*`).
        use crate::codegen_swap::{numeric as n, word};
        let data = match self.swap_numeric(n::ATOMIC_CELL, &[word(receiver)]) {
            Some(data) => data,
            None => {
                let handle = self.b.ins().load(types::I64, flags, receiver, 0);
                self.b.ins().load(types::I64, flags, handle, 16)
            }
        };
        let mut operands = vec![];
        for a in &args[1..1 + op.values()] {
            let v = self.expr(&a.expr)?;
            operands.push(if narrow == types::I64 {
                v
            } else {
                self.b.ins().ireduce(narrow, v)
            });
        }
        let widen = |c: &mut Self, v: ir::Value| {
            if narrow == types::I64 {
                v
            } else if signed {
                c.b.ins().sextend(types::I64, v)
            } else {
                c.b.ins().uextend(types::I64, v)
            }
        };
        let swap_op = match op {
            A::Load => Some(n::ATOMIC_LOAD),
            A::Store => Some(n::ATOMIC_STORE),
            A::Swap => Some(n::ATOMIC_SWAP),
            A::FetchAdd => Some(n::ATOMIC_ADD),
            A::FetchSub => Some(n::ATOMIC_SUB),
            A::FetchAnd => Some(n::ATOMIC_AND),
            A::FetchOr => Some(n::ATOMIC_OR),
            A::FetchXor => Some(n::ATOMIC_XOR),
            A::CompareExchange => None,
        };
        if let Some(code) = swap_op {
            let mut words = vec![
                code,
                crate::codegen_swap::ty_code(narrow),
                u64::from(signed),
                word(data),
            ];
            words.extend(operands.iter().map(|v| word(*v)));
            if let Some(v) = self.swap_numeric(n::ATOMIC, &words) {
                return Ok(v);
            }
        }
        if op == A::CompareExchange {
            let ty = Type::Named("Result".into(), vec![cell.clone(), cell.clone()]);
            let layout = Layout::of(self.world, &ty)?;
            let (ok, ok_fields) = layout.variant("Ok").ok_or("native Result without Ok")?;
            let (err, _) = layout.variant("Err").ok_or("native Result without Err")?;
            let offset = ok_fields.first().map_or(8, |f| f.offset);
            let ptr = match into {
                Some(out) => out,
                None => self.alloc(layout.size),
            };
            let words = [
                n::ATOMIC_CAS,
                crate::codegen_swap::ty_code(narrow),
                u64::from(signed),
                word(data),
                word(operands[0]),
                word(operands[1]),
                word(ptr),
                ok as u64,
                err as u64,
                offset as u64,
            ];
            if let Some(v) = self.swap_numeric(n::ATOMIC, &words) {
                return Ok(v);
            }
            let old = self
                .b
                .ins()
                .atomic_cas(flags, data, operands[0], operands[1]);
            let same = self.b.ins().icmp(IntCC::Equal, old, operands[0]);
            let old = widen(self, old);
            let ok = self.b.ins().iconst(types::I64, ok as i64);
            let err = self.b.ins().iconst(types::I64, err as i64);
            let tag = self.b.ins().select(same, ok, err);
            self.b.ins().store(ir::MemFlags::new(), tag, ptr, 0);
            self.b.ins().store(ir::MemFlags::new(), old, ptr, offset);
            return Ok(ptr);
        }
        let rmw = match op {
            A::Load => {
                let v = self.b.ins().atomic_load(narrow, flags, data);
                return Ok(widen(self, v));
            }
            A::Store => {
                self.b.ins().atomic_store(flags, operands[0], data);
                return Ok(self.zero());
            }
            A::CompareExchange => {
                let old = self
                    .b
                    .ins()
                    .atomic_cas(flags, data, operands[0], operands[1]);
                let same = self.b.ins().icmp(IntCC::Equal, old, operands[0]);
                let old = widen(self, old);
                let ty = Type::Named("Result".into(), vec![cell.clone(), cell.clone()]);
                let layout = Layout::of(self.world, &ty)?;
                let (ok, ok_fields) = layout.variant("Ok").ok_or("native Result without Ok")?;
                let (err, _) = layout.variant("Err").ok_or("native Result without Err")?;
                let offset = ok_fields.first().map_or(8, |f| f.offset);
                let ok = self.b.ins().iconst(types::I64, ok as i64);
                let err = self.b.ins().iconst(types::I64, err as i64);
                let tag = self.b.ins().select(same, ok, err);
                let ptr = match into {
                    Some(out) => out,
                    None => self.alloc(layout.size),
                };
                self.b.ins().store(ir::MemFlags::new(), tag, ptr, 0);
                self.b.ins().store(ir::MemFlags::new(), old, ptr, offset);
                return Ok(ptr);
            }
            A::Swap => Rmw::Xchg,
            A::FetchAdd => Rmw::Add,
            A::FetchSub => Rmw::Sub,
            A::FetchAnd => Rmw::And,
            A::FetchOr => Rmw::Or,
            A::FetchXor => Rmw::Xor,
        };
        let old = self
            .b
            .ins()
            .atomic_rmw(narrow, flags, rmw, data, operands[0]);
        Ok(widen(self, old))
    }
    /// `widen_k`, `narrow_k` and `wrapping_k` on a canonical `from` lane.
    /// In-range values have the same lane in every kind, so only the range
    /// check of a narrowing and the reduction of a wrapping emit code.
    fn convert(
        &mut self,
        name: &str,
        from: Option<crate::numeric::IntegerKind>,
        v: ir::Value,
        span: &Span,
    ) -> Result<ir::Value, String> {
        use crate::numeric::Conversion;
        let (conversion, to) =
            crate::numeric::conversion(name).ok_or("unknown native conversion")?;
        let from = from.ok_or("native conversion of a non-integer value")?;
        match conversion {
            Conversion::Saturating => Ok(self.saturating_convert(from, to, v)),
            _ if from.wide() || to.wide() => self.wide_convert(conversion, from, to, v, span),
            Conversion::Widen => Ok(v),
            Conversion::Wrapping => Ok(self.coerce(v, Some(&to.ty()))),
            Conversion::Narrow => {
                // SH4 swap point (#1280): the `scalar` hook may emit the
                // bounds test (a decline when there is none to emit).
                let swapped = if self.world.overflow_ops.contains(&(span.start, span.end)) {
                    use crate::codegen_swap::scalar;
                    match (scalar::kind_word(from), scalar::kind_word(to)) {
                        (Some(f), Some(t)) => {
                            self.swap_scalar(scalar::NARROW, &[f, t, crate::codegen_swap::word(v)])
                        }
                        _ => None,
                    }
                } else {
                    None
                };
                if let Some(overflow) = swapped {
                    self.check_overflow(overflow)?;
                } else if self.world.overflow_ops.contains(&(span.start, span.end)) {
                    let (low, high) = if from.unsigned() {
                        // The lane is the value as a u64; the target
                        // minimum is at most 0.
                        let high = (to.max() < from.max()).then(|| {
                            self.b
                                .ins()
                                .icmp_imm(IntCC::UnsignedGreaterThan, v, to.max() as i64)
                        });
                        (None, high)
                    } else {
                        let low = (to.min() > from.min()).then(|| {
                            self.b
                                .ins()
                                .icmp_imm(IntCC::SignedLessThan, v, to.min() as i64)
                        });
                        let high = (to.max() < from.max()).then(|| {
                            self.b
                                .ins()
                                .icmp_imm(IntCC::SignedGreaterThan, v, to.max() as i64)
                        });
                        (low, high)
                    };
                    let overflow = match (low, high) {
                        (Some(l), Some(h)) => Some(self.b.ins().bor(l, h)),
                        (l, h) => l.or(h),
                    };
                    if let Some(overflow) = overflow {
                        self.check_overflow(overflow)?;
                    }
                }
                Ok(v)
            }
        }
    }
    fn primitive_failure(&mut self, variant: &str) -> Result<(), String> {
        let ty = Type::named("RuntimeError");
        let error = self.data(Some(&format!("RuntimeError::{variant}")), vec![], &ty)?;
        self.perform_values("Fail", None, &[ty], "raise", vec![error], vec![])?;
        Ok(())
    }
    /// Raise `Fail[ArithOverflow]` when `overflow` is set, else continue.
    fn check_overflow(&mut self, overflow: ir::Value) -> Result<(), String> {
        let good = self.b.create_block();
        let bad = self.b.create_block();
        self.branch(overflow, bad, &[], good, &[]);
        self.b.switch_to_block(bad);
        let ty = Type::named(crate::numeric::OVERFLOW_TYPE);
        let error = self.data(Some(crate::numeric::OVERFLOW_TYPE), vec![], &ty)?;
        self.perform_values("Fail", None, &[ty], "raise", vec![error], vec![])?;
        self.jump(good, &[]);
        self.b.switch_to_block(good);
        Ok(())
    }
    /// `vesper.arith.checked/1` for one integer kind. Narrow unsigned kinds
    /// are zero-extended i64 values, so their exact sums and products fit.
    fn checked_arithmetic(
        &mut self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: ir::Value,
        b: ir::Value,
    ) -> Result<ir::Value, String> {
        if kind.wide() {
            return self.wide_checked(op, kind, a, b);
        }
        if let Some(overflow) = self.arithmetic_overflow(op, kind, a, b) {
            self.check_overflow(overflow)?;
        }
        self.binary(op, a, b, kind.unsigned())
    }

    fn arithmetic_overflow(
        &mut self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: ir::Value,
        b: ir::Value,
    ) -> Option<ir::Value> {
        use crate::numeric::IntegerKind as K;
        // SH4 swap point (#1280): the `scalar` hook may emit the test.
        let swapped = self.swap_overflow(op, kind, a, b);
        match (op, kind) {
            _ if swapped.is_some() => swapped,
            ("+" | "-" | "*", K::I8 | K::I16 | K::I32) => {
                // Exact in 64 bits; overflow iff the result leaves the kind.
                let r = match op {
                    "+" => self.b.ins().iadd(a, b),
                    "-" => self.b.ins().isub(a, b),
                    _ => self.b.ins().imul(a, b),
                };
                let up = i64::from(64 - kind.bits());
                let high = self.b.ins().ishl_imm(r, up);
                let canonical = self.b.ins().sshr_imm(high, up);
                Some(self.b.ins().icmp(IntCC::NotEqual, canonical, r))
            }
            ("/", K::I8 | K::I16 | K::I32) => {
                let min = self.b.ins().icmp_imm(IntCC::Equal, a, kind.min() as i64);
                let minus_one = self.b.ins().icmp_imm(IntCC::Equal, b, -1);
                Some(self.b.ins().band(min, minus_one))
            }
            ("+" | "*", K::U8 | K::U16 | K::U32) => {
                let r = if op == "+" {
                    self.b.ins().iadd(a, b)
                } else {
                    self.b.ins().imul(a, b)
                };
                Some(
                    self.b
                        .ins()
                        .icmp_imm(IntCC::UnsignedGreaterThan, r, kind.mask() as i64),
                )
            }
            ("-", K::U8 | K::U16 | K::U32 | K::U64 | K::Usize) => {
                Some(self.b.ins().icmp(IntCC::UnsignedLessThan, a, b))
            }
            ("+", K::U64 | K::Usize) => {
                let r = self.b.ins().iadd(a, b);
                Some(self.b.ins().icmp(IntCC::UnsignedLessThan, r, a))
            }
            ("*", K::U64 | K::Usize) => {
                let high = self.b.ins().umulhi(a, b);
                Some(self.b.ins().icmp_imm(IntCC::NotEqual, high, 0))
            }
            ("+" | "-", K::I64 | K::Isize) => {
                let r = if op == "+" {
                    self.b.ins().iadd(a, b)
                } else {
                    self.b.ins().isub(a, b)
                };
                // Signed overflow iff the result's sign differs from both
                // addends (addition) or from the minuend while the operand
                // signs differ (subtraction).
                let x = self.b.ins().bxor(a, r);
                let y = if op == "+" {
                    self.b.ins().bxor(b, r)
                } else {
                    self.b.ins().bxor(a, b)
                };
                let both = self.b.ins().band(x, y);
                Some(self.b.ins().icmp_imm(IntCC::SignedLessThan, both, 0))
            }
            ("*", K::I64 | K::Isize) => {
                let r = self.b.ins().imul(a, b);
                let high = self.b.ins().smulhi(a, b);
                let sign = self.b.ins().sshr_imm(r, 63);
                Some(self.b.ins().icmp(IntCC::NotEqual, high, sign))
            }
            ("/", K::I64 | K::Isize) => {
                let min = self.b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
                let minus_one = self.b.ins().icmp_imm(IntCC::Equal, b, -1);
                Some(self.b.ins().band(min, minus_one))
            }
            _ => None,
        }
    }

    fn saturating_arithmetic(
        &mut self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: ir::Value,
        b: ir::Value,
    ) -> Result<ir::Value, String> {
        let (overflow, product) = if kind.wide() {
            self.wide_arithmetic_overflow(op, kind, a, b)
        } else {
            (self.arithmetic_overflow(op, kind, a, b), None)
        };
        let value = match product {
            Some(product) => product,
            None => self.binary(op, a, b, kind.unsigned())?,
        };
        let Some(overflow) = overflow else {
            return Ok(value);
        };
        let bound = if kind.unsigned() {
            let bits = if op == "-" {
                0
            } else {
                kind.max_u128() as i128
            };
            self.saturation_bound(kind, bits)
        } else {
            let sign_operand = if op == "*" {
                self.b.ins().bxor(a, b)
            } else {
                a
            };
            let negative = if kind.wide() {
                self.wide_negative(sign_operand)
            } else {
                self.b
                    .ins()
                    .icmp_imm(IntCC::SignedLessThan, sign_operand, 0)
            };
            let min = self.saturation_bound(kind, kind.min());
            let max = self.saturation_bound(kind, kind.max());
            self.select_integer(negative, min, max)
        };
        Ok(self.select_integer(overflow, bound, value))
    }

    fn select_integer(&mut self, condition: ir::Value, yes: ir::Value, no: ir::Value) -> ir::Value {
        if self.b.func.dfg.value_type(yes) == types::I128 {
            // Cranelift may turn a wide select into a wide min or max, which
            // the backend cannot lower. Select the two words separately.
            let (yes_low, yes_high) = self.b.ins().isplit(yes);
            let (no_low, no_high) = self.b.ins().isplit(no);
            let low = self.b.ins().select(condition, yes_low, no_low);
            let high = self.b.ins().select(condition, yes_high, no_high);
            self.b.ins().iconcat(low, high)
        } else {
            self.b.ins().select(condition, yes, no)
        }
    }

    fn saturation_bound(&mut self, kind: crate::numeric::IntegerKind, bits: i128) -> ir::Value {
        if kind.wide() {
            self.wide_const(bits)
        } else {
            self.b.ins().iconst(types::I64, bits as i64)
        }
    }

    /// After a call to a `fail_only` function, raise its recorded failure
    /// through the capability selected for that effect instance.
    /// `tag` is the record's status word, or the status register of a
    /// register-status call ([`NativeAbi`]). The error payload is at
    /// offset 8 of `record` either way.
    fn reraise_status(
        &mut self,
        f: &Function,
        record: ir::Value,
        tag: ir::Value,
    ) -> Result<(), String> {
        if fail_instances(f).count() > 1 {
            // Several instances: one test of the status first, so the
            // success path takes a single branch whatever the row's size.
            let good = if let Some([_bad, good]) = self.control_words(
                crate::codegen_swap::control::RERAISE_GUARD,
                &[crate::codegen_swap::word(tag)],
            ) {
                ir::Block::from_u32(good as u32)
            } else {
                let failed = self.b.ins().icmp_imm(IntCC::NotEqual, tag, 0);
                let bad = self.b.create_block();
                let good = self.b.create_block();
                self.branch(failed, bad, &[], good, &[]);
                self.b.switch_to_block(bad);
                good
            };
            self.reraise_each(f, record, tag)?;
            self.control_jump(good, &[]);
            self.control_switch_block(good);
            return Ok(());
        }
        self.reraise_each(f, record, tag)
    }
    fn reraise_each(
        &mut self,
        f: &Function,
        record: ir::Value,
        tag: ir::Value,
    ) -> Result<(), String> {
        for (index, effect) in fail_instances(f).enumerate() {
            let (good, payload) = if let Some([_bad, good, payload]) = self.control_words(
                crate::codegen_swap::control::RERAISE_EACH,
                &[
                    crate::codegen_swap::word(tag),
                    (index as i64 + 1) as u64,
                    crate::codegen_swap::word(record),
                ],
            ) {
                let payload = ir::Value::from_u32(payload as u32);
                let info = self
                    .info(record)
                    .fields
                    .get(&8)
                    .cloned()
                    .unwrap_or_default();
                self.infos.insert(payload, info);
                (ir::Block::from_u32(good as u32), payload)
            } else {
                let failed = self.b.ins().icmp_imm(IntCC::Equal, tag, index as i64 + 1);
                let bad = self.b.create_block();
                let good = self.b.create_block();
                self.branch(failed, bad, &[], good, &[]);
                self.b.switch_to_block(bad);
                (good, self.offset(record, 8))
            };
            let error = self.load(payload, &effect.args[0])?;
            self.perform_values("Fail", None, &effect.args, "raise", vec![error], vec![])?;
            self.control_jump(good, &[]);
            self.control_switch_block(good);
        }
        Ok(())
    }
    fn check_divisor(&mut self, divisor: ir::Value) -> Result<(), String> {
        // SH4 swap point (#1280): the `scalar` hook may emit the test.
        let args = [crate::codegen_swap::word(divisor)];
        let nonzero = match self.swap_scalar(crate::codegen_swap::scalar::DIVISOR, &args) {
            Some(v) => v,
            None => self.b.ins().icmp_imm(IntCC::NotEqual, divisor, 0),
        };
        let good = self.b.create_block();
        let bad = self.b.create_block();
        self.branch(nonzero, good, &[], bad, &[]);
        self.b.switch_to_block(bad);
        self.primitive_failure("DivisionByZero")?;
        self.jump(good, &[]);
        self.b.switch_to_block(good);
        Ok(())
    }
    /// A bitwise intrinsic on 64-bit lanes holding `kind` values. Shift
    /// amounts are taken modulo the kind's width; callers reduce narrow
    /// results with `coerce`.
    fn bitwise(
        &mut self,
        name: &str,
        kind: Option<crate::numeric::IntegerKind>,
        a: ir::Value,
        b: ir::Value,
    ) -> Result<ir::Value, String> {
        let kind = kind.ok_or("native bitwise intrinsic on a non-integer type")?;
        if self.b.func.dfg.value_type(a) != types::I64
            || self.b.func.dfg.value_type(b) != types::I64
        {
            return Err("native bitwise intrinsic on a non-integer value".into());
        }
        let op = crate::capability_effects::bit_intrinsic(name)
            .ok_or_else(|| format!("unknown native bitwise intrinsic '{name}'"))?;
        let amount = |s: &mut Self| s.b.ins().band_imm(b, i64::from(kind.bits()) - 1);
        Ok(match op {
            "&" => self.b.ins().band(a, b),
            "|" => self.b.ins().bor(a, b),
            "^" => self.b.ins().bxor(a, b),
            "<<" => {
                let n = amount(self);
                self.b.ins().ishl(a, n)
            }
            _ => {
                let n = amount(self);
                if kind.unsigned() {
                    self.b.ins().ushr(a, n)
                } else {
                    self.b.ins().sshr(a, n)
                }
            }
        })
    }
    fn binary(
        &mut self,
        op: &str,
        a: ir::Value,
        b: ir::Value,
        unsigned: bool,
    ) -> Result<ir::Value, String> {
        if self.b.func.dfg.value_type(a) != self.b.func.dfg.value_type(b) {
            return Err("native numeric type mismatch".into());
        }
        let float = is_float_type(self.b.func.dfg.value_type(a));
        if matches!(op, "/" | "%") && self.b.func.dfg.value_type(a) == types::I128 {
            return self.wide_divide(op, a, b, unsigned);
        }
        Ok(if matches!(op, "==" | "!=" | "<" | "<=" | ">" | ">=") {
            let v = if float {
                let cc = match op {
                    "==" => FloatCC::Equal,
                    "!=" => FloatCC::NotEqual,
                    "<" => FloatCC::LessThan,
                    "<=" => FloatCC::LessThanOrEqual,
                    ">" => FloatCC::GreaterThan,
                    _ => FloatCC::GreaterThanOrEqual,
                };
                self.b.ins().fcmp(cc, a, b)
            } else {
                let cc = match op {
                    "==" => IntCC::Equal,
                    "!=" => IntCC::NotEqual,
                    "<" => {
                        if unsigned {
                            IntCC::UnsignedLessThan
                        } else {
                            IntCC::SignedLessThan
                        }
                    }
                    "<=" => {
                        if unsigned {
                            IntCC::UnsignedLessThanOrEqual
                        } else {
                            IntCC::SignedLessThanOrEqual
                        }
                    }
                    ">" => {
                        if unsigned {
                            IntCC::UnsignedGreaterThan
                        } else {
                            IntCC::SignedGreaterThan
                        }
                    }
                    _ => {
                        if unsigned {
                            IntCC::UnsignedGreaterThanOrEqual
                        } else {
                            IntCC::SignedGreaterThanOrEqual
                        }
                    }
                };
                self.b.ins().icmp(cc, a, b)
            };
            self.b.ins().uextend(types::I64, v)
        } else {
            match (op, float) {
                // Wrapping intrinsics share the 64-bit operation; callers
                // reduce narrow unsigned results with `coerce`.
                ("+" | "wrapping_add", false) => self.b.ins().iadd(a, b),
                ("-" | "wrapping_sub", false) => self.b.ins().isub(a, b),
                ("*" | "wrapping_mul", false) => self.b.ins().imul(a, b),
                ("&", false) => self.b.ins().band(a, b),
                ("|", false) => self.b.ins().bor(a, b),
                ("^", false) => self.b.ins().bxor(a, b),
                ("/", false) => {
                    if unsigned {
                        self.b.ins().udiv(a, b)
                    } else {
                        let min = self.b.ins().icmp_imm(IntCC::Equal, a, i64::MIN);
                        let minus_one = self.b.ins().icmp_imm(IntCC::Equal, b, -1);
                        let overflow = self.b.ins().band(min, minus_one);
                        let wrap = self.b.create_block();
                        let divide = self.b.create_block();
                        let join = self.b.create_block();
                        self.b.append_block_param(join, types::I64);
                        self.branch(overflow, wrap, &[], divide, &[]);
                        self.b.switch_to_block(wrap);
                        self.jump(join, &[a.into()]);
                        self.b.switch_to_block(divide);
                        let result = self.b.ins().sdiv(a, b);
                        self.jump(join, &[result.into()]);
                        self.b.switch_to_block(join);
                        self.b.block_params(join)[0]
                    }
                }
                ("%", false) => {
                    if unsigned {
                        self.b.ins().urem(a, b)
                    } else {
                        self.b.ins().srem(a, b)
                    }
                }
                ("+", true) => self.b.ins().fadd(a, b),
                ("-", true) => self.b.ins().fsub(a, b),
                ("*", true) => self.b.ins().fmul(a, b),
                ("/", true) => self.b.ins().fdiv(a, b),
                ("%", true) => {
                    let ty = self.b.func.dfg.value_type(a);
                    let mut signature = self.m.make_signature();
                    signature
                        .params
                        .extend([AbiParam::new(ty), AbiParam::new(ty)]);
                    signature.returns.push(AbiParam::new(ty));
                    let name = if ty == types::F32 { "fmodf" } else { "fmod" };
                    let id = self
                        .m
                        .declare_function(name, Linkage::Import, &signature)
                        .map_err(|e| e.to_string())?;
                    let reference = self.m.declare_func_in_func(id, self.b.func);
                    let call = self.b.ins().call(reference, &[a, b]);
                    self.b.inst_results(call)[0]
                }
                _ => return Err("unsupported native operator".into()),
            }
        })
    }
    fn call_function(
        &mut self,
        name: &str,
        args: &[Arg],
        site: &Expr,
    ) -> Result<ir::Value, String> {
        self.call_function_into(name, args, site, None)
    }
    /// A call whose aggregate result is written to `into` when given
    /// ([`aggregates::plan`]): the callee's output, or a copy into it.
    fn call_function_into(
        &mut self,
        name: &str,
        args: &[Arg],
        site: &Expr,
        into: Option<ir::Value>,
    ) -> Result<ir::Value, String> {
        // A caller that keeps this call's enum result as words (#1330).
        let scalar_request = self.scalar_enums.request.take();
        if name == crate::ffi_lowering::types::PINNED_ADDRESS
            && args.len() == 1
            && args[0].pass == Pass::In
            && crate::ffi_lowering::types::is_generated_pinned(self.world)
        {
            let receiver = self.expr(&args[0].expr)?;
            let flags = ir::MemFlags::trusted();
            let handle = self.b.ins().load(types::I64, flags, receiver, 0);
            return Ok(self.b.ins().load(types::I64, flags, handle, 16));
        }
        if name == crate::integer_widths::MUL_WIDE && args.len() == 2 {
            // The reserved prelude product (`integer_widths`): `(low, high)`.
            let a = self.expr(&args[0].expr)?;
            let b = self.expr(&args[1].expr)?;
            let low = self.b.ins().imul(a, b);
            let high = self.b.ins().umulhi(a, b);
            let ptr = match into {
                Some(out) => out,
                None => self.alloc(16),
            };
            self.b.ins().store(ir::MemFlags::new(), low, ptr, 0);
            self.b.ins().store(ir::MemFlags::new(), high, ptr, 8);
            return Ok(ptr);
        }
        if let Some(op) = crate::atomics::intercepted(self.world, name) {
            // An atomic operation (`atomics`): one Cranelift atomic.
            return self.atomic_call(op, args, site, into);
        }
        if name == crate::atomics::PARALLEL_FOR
            && self.world.workers_prelude
            && args.len() == 3
            && crate::native::is_host_module::<M>()
            && let Some(done) = self.parallel_for_call(args, site)?
        {
            // A fork-join loop (`atomics` scoped workers) on the Pulse pool.
            return Ok(done);
        }
        if let Some((op, _)) = crate::integer_widths::bit_builtin(name)
            && args.len() == op.arity()
            && args.iter().all(|a| a.pass == Pass::In)
        {
            // A reserved bit builtin (`integer_widths`): one instruction.
            let a = self.expr(&args[0].expr)?;
            let n = match args.get(1) {
                Some(n) => Some(self.expr(&n.expr)?),
                None => None,
            };
            return self.bit_builtin(name, a, n);
        }
        // `dyn` parameters take their object types: a `dyn` function has
        // one instance, and each concrete argument is coerced to an object.
        let raw_vars = match self.forced_call_vars.take() {
            Some(vars) => vars,
            None => call_vars(self.world, site, &self.generic_vars),
        };
        let vars = self.world.dyn_objects.erase(name, &raw_vars);
        let dyn_slot = self
            .world
            .dyn_objects
            .stubs
            .get(name)
            .map(|(_, slot)| *slot);
        let f = concrete(self.world, name, &vars)?;
        if let Some(slot) = dyn_slot
            && specialized_function(self.world, &f)
        {
            // A slot that performs handler effects reaches the caller's
            // handlers through the object's vtable identity (§7.3).
            return self.dyn_call_effectful(slot, &f, args, site, into);
        }
        let result_layout = Layout::of(self.world, &f.result)?;
        let mut values = vec![];
        let mut restores = vec![];
        let writebacks = self.element_writebacks.len();
        let mut sink_blocks = vec![];
        let declared = self.world.functions[name].params.clone();
        for ((arg, param), declared) in args.iter().zip(&f.params).zip(&declared) {
            let layout = Layout::of(self.world, &param.ty)?;
            if let Type::Named(g, _) = &declared.ty
                && crate::dyn_trait::is_dyn_generic(g)
                && let Some(actual) = raw_vars.get(g)
                && !crate::dyn_trait::is_object(actual)
            {
                let pair = if crate::dyn_trait::is_boxed(actual) {
                    let (pair, block) = self.dyn_lend_boxed(arg, param.pass)?;
                    if param.pass == Pass::Sink {
                        sink_blocks.push((pair, block));
                    }
                    pair
                } else {
                    self.dyn_coerce(arg, param.pass, actual, &param.ty, &mut restores)?
                };
                values.push(pair);
            } else if dyn_slot.is_some()
                && values.is_empty()
                && crate::dyn_trait::is_boxed(&param.ty)
            {
                // A boxed receiver (§7.3) is its block, whatever the pass:
                // the call mutates or consumes the object, never the box.
                values.push(self.expr(&arg.expr)?);
            } else if param.pass == Pass::Inout && crate::seq::is_slice_type(&param.ty) {
                // A slice view is passed as the address of its value.
                values.push(self.expr(&arg.expr)?);
            } else if param.pass == Pass::Inout {
                let ptr = self.address(&arg.expr)?;
                if !layout.aggregate()
                    && let ExprKind::Name(n) = &arg.expr.kind
                {
                    let var = *self.vars.get(n).ok_or("unknown mutable scalar")?;
                    if !self.world.contracts.out_param(name, &param.name) {
                        let value = self.use_var(var);
                        self.b.ins().store(ir::MemFlags::new(), value, ptr, 0);
                    }
                    restores.push((var, ptr, param.ty.clone()));
                }
                values.push(ptr);
            } else if layout.aggregate()
                && param.pass == Pass::In
                && crate::check::Place::from_expr(&arg.expr).is_some()
            {
                values.push(self.address(&arg.expr)?);
            } else {
                values.push(self.expr(&arg.expr)?);
            }
        }
        if is_host_module::<M>()
            && let Some(joined) = self.pulse_scope(&f, &values, &result_layout, into)?
        {
            return Ok(joined);
        }
        let bound = self.bound_function_arguments(name, &f, &vars, &values);
        let (f, vars, mut values) = match bound {
            Some((vars, values)) => (concrete(self.world, name, &vars)?, vars, values),
            None => (f, vars, values),
        };
        let call_slot_arg = if crate::fip::uses_caller_slot(self.world, &f) {
            let slot_ptr = match self.current_call_slot.take() {
                Some(crate::fip::CallSlot::CallerSlot) => {
                    if let Some(slot) = self.caller_slot {
                        slot
                    } else {
                        let inner_ty = crate::fip::box_inner(self.world, &f.result)
                            .ok_or("Box::new_in_caller function must return Box[T]")?;
                        let inner_layout = Layout::of(self.world, inner_ty)?;
                        self.fip_box_alloc(inner_layout.size)?
                    }
                }
                Some(crate::fip::CallSlot::ReuseSlot {
                    bind_dest,
                    slot_index,
                    ..
                }) => {
                    let var = *self
                        .reuse_slots
                        .get(&(bind_dest, slot_index))
                        .ok_or_else(|| format!("missing reuse slot ({bind_dest}, {slot_index})"))?;
                    self.use_var(var)
                }
                None => {
                    let inner_ty = crate::fip::box_inner(self.world, &f.result)
                        .ok_or("Box::new_in_caller function must return Box[T]")?;
                    let inner_layout = Layout::of(self.world, inner_ty)?;
                    self.fip_box_alloc(inner_layout.size)?
                }
            };
            Some(slot_ptr)
        } else {
            self.current_call_slot = None;
            None
        };
        // A vtable stub is called through the receiver's slot. A boxed
        // receiver (§7.3) is reached through its header; one consumed by a
        // `sink self` method leaves its block to free after the call.
        let mut f = f;
        let mut boxed_free = None;
        let dyn_target = match dyn_slot {
            Some(slot) => {
                let receiver = f.params.first().cloned();
                match receiver {
                    Some(p) if crate::dyn_trait::is_boxed(&p.ty) => {
                        let object = crate::dyn_trait::boxed_object(&p.ty)
                            .cloned()
                            .unwrap_or(Type::Infer);
                        f.params[0].ty = object;
                        let (target, block) = self.dyn_dispatch_boxed(&mut values, slot)?;
                        if p.pass == Pass::Sink {
                            boxed_free = Some(block);
                        }
                        Some(target)
                    }
                    _ => Some(self.dyn_dispatch(&mut values, slot)?),
                }
            }
            None => None,
        };
        let call_key = instance_key(name, &vars);
        let trace_entry_name = self
            .trace_entry
            .as_ref()
            .map(|(e, _)| e.as_str())
            .unwrap_or("");
        let direct_trace = self
            .capabilities
            .get(&format!("$effect:{}", crate::trace_effects::TRACE))
            .is_some_and(|id| id == "native-trace-host")
            && self.ids.contains_key(&call_key)
            && (trace_host_direct(self.world, &f) || call_key == trace_entry_name);
        let result = if specialized_function(self.world, &f)
            && !direct_trace
            && dyn_target.is_none()
        {
            // The inlined body reads the object in its block, so the block
            // lives until the body returns or a handler outside it aborts.
            let lent = self.sink_blocks.len();
            for (pair, block) in sink_blocks.drain(..) {
                let pointer = self.m.target_config().pointer_type();
                let block_var = self.b.declare_var(pointer);
                self.def_var(block_var, block);
                let pair_var = self.b.declare_var(pointer);
                self.def_var(pair_var, pair);
                self.sink_blocks.push(LentSinkBlock {
                    depth: self.handlers.len(),
                    block: block_var,
                    pair: pair_var,
                });
            }
            if self.inline_depth >= MAX_INLINE_DEPTH {
                return Err("recursive effect specialization exceeds 64 inline frames".into());
            }
            let scope = std::mem::take(&mut self.vars);
            let type_scope = std::mem::take(&mut self.local_types);
            let generic_scope = std::mem::replace(&mut self.generic_vars, vars);
            let caller_slot_scope = std::mem::replace(&mut self.caller_slot, call_slot_arg);
            let reuse_scope = std::mem::take(&mut self.reuse_slots);
            let fip_scope = std::mem::replace(&mut self.in_fip_fn, f.fip);
            let mut incoming_caps = BTreeMap::new();
            for (index, effect) in f.effects.instances.iter().enumerate() {
                let key = if effect.label.is_none() {
                    self.instance_capability_key(&effect.name, &effect.args)
                } else {
                    effect_key(effect)
                };
                if let Some(id) = self.capabilities.get(&key) {
                    incoming_caps.insert(key.clone(), id.clone());
                    incoming_caps.insert(format!("$effect:{}", effect.name), id.clone());
                    if let Some(typed) = crate::numeric::instance_key(&effect.name, &effect.args) {
                        incoming_caps.insert(typed, id.clone());
                    }
                    incoming_caps.insert(format!("$static:$fncap:{name}:{index}"), id.clone());
                    if let Some(label) = &effect.label {
                        incoming_caps.insert(format!("$label:{label}"), id.clone());
                    }
                    if let Some(label) = self
                        .world
                        .formal_slot_labels
                        .get(name)
                        .and_then(|s| s.get(&index))
                    {
                        incoming_caps.insert(format!("$label:{label}"), id.clone());
                    }
                }
            }
            if f.effects.tail.is_some() {
                incoming_caps.extend(self.capabilities.clone());
            }
            let capability_scope = std::mem::replace(&mut self.capabilities, incoming_caps);
            for (p, v) in f.params.iter().zip(&values) {
                let value = if p.pass == Pass::Inout && !Layout::of(self.world, &p.ty)?.aggregate()
                {
                    if self.world.contracts.out_param(name, &p.name) {
                        self.default_value(&p.ty)?
                    } else {
                        self.load(*v, &p.ty)?
                    }
                } else {
                    *v
                };
                let var = self.b.declare_var(self.b.func.dfg.value_type(value));
                self.def_var(var, value);
                self.bound_params.insert(var.as_u32());
                if p.pass == Pass::In && self.scalar_enums.invariant_pointers.contains(&value) {
                    self.scalar_enums.invariant_roots.insert(var.as_u32());
                }
                self.vars.insert(p.name.clone(), var);
                self.local_types.insert(p.name.clone(), p.ty.clone());
                if p.pass == Pass::Inout && !Layout::of(self.world, &p.ty)?.aggregate() {
                    self.set_pointer(var, *v);
                }
            }
            self.inline_depth += 1;
            // An enum result the caller keeps as words reaches the join as
            // its words, not through storage (#1330).
            let words = scalar_request.filter(|s| {
                into.is_none() && aggregates::enum_shape(self.world, &f.result).as_ref() == Some(s)
            });
            let mut joined_words = None;
            let result = (|| {
                let join = self.b.create_block();
                if let Some(shape) = &words {
                    for t in &shape.words {
                        self.b.append_block_param(join, scalar(t, &[])?);
                    }
                } else {
                    self.b.append_block_param(
                        join,
                        if result_layout.aggregate() {
                            self.m.target_config().pointer_type()
                        } else {
                            scalar(&f.result, &[])?
                        },
                    );
                }
                let graph = self
                    .program
                    .functions
                    .get(name)
                    .ok_or("effectful function lacks IR")?
                    .clone();
                self.scalar_enums.join = words.clone();
                let lowered = self.ir_graph(&graph, None, Some(join));
                self.scalar_enums.join = None;
                lowered?;
                self.b.switch_to_block(join);
                if words.is_some() {
                    joined_words = Some(self.b.block_params(join).to_vec());
                    return Ok::<_, String>(
                        self.b
                            .ins()
                            .iconst(self.m.target_config().pointer_type(), 0),
                    );
                }
                Ok::<_, String>(self.b.block_params(join)[0])
            })();
            self.inline_depth -= 1;
            self.vars = scope;
            self.local_types = type_scope;
            self.generic_vars = generic_scope;
            self.caller_slot = caller_slot_scope;
            self.reuse_slots = reuse_scope;
            self.in_fip_fn = fip_scope;
            self.capabilities = capability_scope;
            let result = result?;
            self.seq_element_writeback(writebacks)?;
            for lent in self.sink_blocks.split_off(lent) {
                self.free_sink_block(lent)?;
            }
            if joined_words.is_some() {
                self.scalar_enums.result = joined_words;
                return Ok(result);
            }
            match into {
                Some(out) if result_layout.aggregate() => {
                    self.copy_bytes(result, out, result_layout.size);
                    out
                }
                _ => result,
            }
        } else {
            if self.operands_only
                && name == crate::integer_widths::MUL_WIDE
                && dyn_target.is_none()
                && values.len() == 2
                && crate::codegen_swap::hook(crate::codegen_swap::Family::Call).is_none()
            {
                let a = values[0];
                let b = values[1];
                let lo = self.b.ins().imul(a, b);
                let hi = self.b.ins().umulhi(a, b);
                let buffer = match into {
                    Some(out) => out,
                    None => self.alloc_uninit(16),
                };
                self.b.ins().store(ir::MemFlags::new(), lo, buffer, 0);
                self.b.ins().store(ir::MemFlags::new(), hi, buffer, 8);
                return Ok(buffer);
            }
            let key = instance_key(name, &vars);
            let id = match (&self.trace_entry, dyn_target) {
                (_, Some(_)) => None,
                (Some((entry_name, internal_id)), None) if &key == entry_name => Some(*internal_id),
                _ => Some(
                    *self
                        .ids
                        .get(&key)
                        .ok_or_else(|| format!("missing monomorphized function '{key}'"))?,
                ),
            };
            let callee_abi = if dyn_target.is_some() {
                self.abi.slot(self.world, &f)?
            } else {
                self.abi.of(&key)
            };
            let output = if callee_abi.result_words.is_some() {
                // Register result: the callee returns the words.
                None
            } else if result_layout.aggregate() {
                // The callee writes every word of its result; storage that
                // holds no drop flag needs no zero (optimize path).
                Some(match into {
                    Some(out) => out,
                    None if self.operands_only && aggregates::plain_data(self.world, &f.result) => {
                        self.alloc_uninit(result_layout.size)
                    }
                    None => self.alloc(result_layout.size),
                })
            } else {
                None
            };
            if let Some(out) = output {
                values.insert(0, out);
            }
            if let Some(slot_ptr) = call_slot_arg {
                values.push(slot_ptr);
            }
            let status_call = callee_abi.status;
            let record = if fail_only(self.world, &f) {
                let size = fail_record_size(self.world, &f)?;
                // A status-ABI callee writes only the error payload, and
                // only when it fails: its storage needs no zeroing.
                let record = if status_call {
                    self.alloc_uninit(size)
                } else {
                    self.alloc(size)
                };
                values.push(record);
                Some(record)
            } else {
                None
            };
            let pass_trace = dyn_target.is_none()
                && uses_trace_fail(
                    self.world,
                    self.trace_fail.is_some(),
                    &key,
                    self.trace_entry
                        .as_ref()
                        .map(|(e, _)| e.as_str())
                        .unwrap_or(""),
                    &f,
                );
            if pass_trace {
                values.push(self.trace_fail.ok_or("missing native trace failure slot")?);
            }
            let (sig, fun) = match id {
                Some(id) => {
                    let fun = self.m.declare_func_in_func(id, self.b.func);
                    (self.b.func.dfg.ext_funcs[fun].signature, Some(fun))
                }
                None => {
                    let sig = signature_with_abi(&*self.m, self.world, &f, false, callee_abi)?;
                    (self.b.import_signature(sig), None)
                }
            };
            let params = &self.b.func.dfg.signatures[sig].params;
            if params.len() != values.len()
                || params
                    .iter()
                    .zip(&values)
                    .any(|(p, v)| p.value_type != self.b.func.dfg.value_type(*v))
            {
                return Err(format!("native call ABI mismatch in '{name}'"));
            }
            // SH4 swap point (#1281): the `call` hook may emit the call
            // instruction (`codegen_swap::call`); none is installed by default.
            let swapped = self.swap_call(fun, sig, dyn_target, &values)?;
            let call = match (swapped, fun, dyn_target) {
                (Some(call), _, _) => call,
                (None, Some(fun), _) => self.b.ins().call(fun, &values),
                (None, None, Some(target)) => self.b.ins().call_indirect(sig, target, &values),
                (None, None, None) => return Err("native call lacks a callee".into()),
            };
            // The callee owns a `sink` object's value, not the block of the
            // box it was lent from. Free the blocks before a failure status
            // can leave this continuation (through `fail_exit` or a
            // handler's dispatch block).
            for block in boxed_free
                .take()
                .into_iter()
                .chain(sink_blocks.drain(..).map(|(_, block)| block))
            {
                self.fip_box_free(block)?;
            }
            let result = if let Some(words) = callee_abi.result_words {
                if into.is_none()
                    && scalar_request
                        .as_ref()
                        .is_some_and(|shape| shape.words.len() as u32 == words)
                {
                    let out = (0..words as usize)
                        .map(|word| self.b.inst_results(call)[word])
                        .collect();
                    self.scalar_enums.result = Some(out);
                    self.zero()
                } else {
                    let buffer = match into {
                        Some(out) => out,
                        None => self.alloc_uninit(words * 8),
                    };
                    for word in 0..words {
                        let value = self.b.inst_results(call)[word as usize];
                        self.b
                            .ins()
                            .store(ir::MemFlags::new(), value, buffer, (word * 8) as i32);
                    }
                    buffer
                }
            } else {
                output.unwrap_or_else(|| self.b.inst_results(call)[0])
            };
            if pass_trace {
                self.check_trace_failed();
            }
            // Narrow element views lent through scratch (§13) keep the
            // callee's writes even when it raises: write them back before
            // the status can transfer control to a handler.
            self.seq_element_writeback(writebacks)?;
            if let Some(record) = record {
                if status_call {
                    let status = self.b.inst_results(call)[1];
                    self.reraise_status(&f, record, status)?;
                } else {
                    let tag = self
                        .b
                        .ins()
                        .load(types::I64, ir::MemFlags::new(), record, 0);
                    self.reraise_status(&f, record, tag)?;
                }
            }
            result
        };
        for (var, ptr, ty) in restores {
            let value = self.load(ptr, &ty)?;
            self.def_var(var, value);
            if let Some(destination) = self.pointer(var) {
                self.b
                    .ins()
                    .store(ir::MemFlags::new(), value, destination, 0);
            }
        }
        Ok(result)
    }
    fn fip_box_alloc(&mut self, size: u32) -> Result<ir::Value, String> {
        let jit = crate::native::is_host_module::<M>();
        let id = if jit {
            let mut sig = self.m.make_signature();
            sig.params.push(AbiParam::new(types::I64));
            sig.returns.push(AbiParam::new(types::I64));
            self.m
                .declare_function("vesper_box_alloc", Linkage::Import, &sig)
                .map_err(|e| e.to_string())?
        } else {
            if self.m.isa().triple().operating_system == target_lexicon::OperatingSystem::None_ {
                return Err(
                    "Box[T] in a freestanding image needs a box runtime; the generated one uses the C library"
                        .into(),
                );
            }
            crate::fip::aot_runtime::declare_or_define(self.m)?
        };
        let size_val = self.b.ins().iconst(types::I64, i64::from(size.max(8)));
        let reference = self.m.declare_func_in_func(id, self.b.func);
        let call = self.b.ins().call(reference, &[size_val]);
        Ok(self.b.inst_results(call)[0])
    }
    fn fip_box_free(&mut self, ptr: ir::Value) -> Result<(), String> {
        emit_fip_box_free(&mut self.b, self.m, ptr)
    }
    /// Drops a lent `sink` object the inlined callee left unconsumed (its
    /// pair still names a vtable) and frees its box's block, unless that
    /// was done already (the block variable holds 0), then empties it.
    fn free_sink_block(&mut self, lent: LentSinkBlock) -> Result<(), String> {
        let block = self.use_var(lent.block);
        let done = if let Some([_free, done]) = self.control_words(
            crate::codegen_swap::control::FREE_SINK_BRANCH,
            &[crate::codegen_swap::word(block)],
        ) {
            ir::Block::from_u32(done as u32)
        } else {
            let live = self.b.ins().icmp_imm(IntCC::NotEqual, block, 0);
            let free = self.b.create_block();
            let done = self.b.create_block();
            self.branch(live, free, &[], done, &[]);
            self.b.switch_to_block(free);
            done
        };
        let pair = self.use_var(lent.pair);
        dyn_native::emit_drop_object(&mut self.b, self.m, pair)?;
        self.fip_box_free(block)?;
        self.control_jump(done, &[]);
        self.control_switch_block(done);
        let zero = self.control_tag(0);
        self.def_var(lent.block, zero);
        Ok(())
    }
    /// Frees the lent `sink` objects of calls made inside the handler at
    /// index `handler`, or of every call when the whole function is left
    /// (`None`): control is leaving their bodies.
    /// Drops the boxes the graphs from `depth` outward own where they are
    /// (each at the instruction it is emitting), for a `Fail` that leaves
    /// them ([`crate::fip::fail_exit_drops`]).
    fn box_drop_abort(&mut self, depth: usize) -> Result<(), String> {
        let exits: Vec<_> = self
            .exits
            .iter()
            .skip(depth)
            .filter_map(|x| {
                let at = x.at?;
                let drops = x.fail_drops.get(&at)?.clone();
                Some((drops, x.registers.clone(), x.scope.clone()))
            })
            .collect();
        if exits.is_empty() {
            return Ok(());
        }
        let saved = (
            self.vars.clone(),
            self.local_types.clone(),
            self.generic_vars.clone(),
        );
        for (drops, registers, scope) in exits {
            self.vars = scope.0.clone();
            self.local_types = scope.1.clone();
            self.generic_vars = scope.2.clone();
            let values = registers
                .iter()
                .map(|(id, var)| (*id, self.use_var(*var)))
                .collect::<BTreeMap<_, _>>();
            for drop in &drops {
                self.emit_fip_drop(drop, &values, Span::default())?;
            }
        }
        (self.vars, self.local_types, self.generic_vars) = saved;
        Ok(())
    }
    fn free_sink_blocks_within(&mut self, handler: Option<usize>) -> Result<(), String> {
        let lent: Vec<LentSinkBlock> = self
            .sink_blocks
            .iter()
            .filter(|l| handler.is_none_or(|h| l.depth > h))
            .copied()
            .collect();
        for l in lent {
            self.free_sink_block(l)?;
        }
        Ok(())
    }
    fn drop_box_value(&mut self, value: ir::Value, ty: &Type) -> Result<(), String> {
        // SH4 swap point (#1275): the `drops` hook may emit the drop.
        if crate::codegen_swap::hook(crate::codegen_swap::Family::Drops).is_some()
            && crate::codegen_swap::request(
                crate::codegen_swap::Family::Drops,
                &mut self.b,
                &mut *self.m,
                self.world,
                self.program,
                crate::codegen_swap::Site::NONE,
                crate::codegen_swap::drops::DROP_BOX,
                &[crate::codegen_swap::word(value)],
                Some(ty),
            )?
            .is_some()
        {
            return Ok(());
        }
        emit_drop_box_value(&mut self.b, self.m, self.world, value, ty)
    }
    fn emit_fip_drop(
        &mut self,
        drop: &crate::fip::FipDrop,
        values: &BTreeMap<crate::ir::ValueId, ir::Value>,
        _span: Span,
    ) -> Result<(), String> {
        match drop {
            crate::fip::FipDrop::Value(val_id, ty) => {
                let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
                if crate::fip::type_contains_box(self.world, &ty)
                    && let Some(&val) = values.get(val_id)
                {
                    self.drop_box_value(val, &ty)?;
                }
                Ok(())
            }
            crate::fip::FipDrop::Place(place, ty) => {
                let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
                if let (Some(&var), Some(root_ty)) = (
                    self.vars.get(&place.root),
                    self.local_types.get(&place.root).cloned(),
                ) && crate::fip::type_contains_box(self.world, &ty)
                {
                    let mut cur_val = self.use_var(var);
                    let mut cur_ty = root_ty;
                    for field in &place.path {
                        let layout = Layout::of(self.world, &cur_ty)?;
                        let f = layout
                            .field(field)
                            .ok_or_else(|| format!("unknown native field '{field}' in {cur_ty}"))?;
                        let ptr = self.offset(cur_val, f.offset);
                        cur_val = self.load(ptr, &f.ty)?;
                        cur_ty = f.ty.clone();
                    }
                    self.drop_box_value(cur_val, &ty)?;
                }
                Ok(())
            }
            crate::fip::FipDrop::OtherFields { value, ty, keep } => {
                let ty = crate::numeric::default_type(&substitute(ty, &self.generic_vars));
                if crate::fip::type_contains_box(self.world, &ty)
                    && let Some(&base_val) = values.get(value)
                {
                    let layout = Layout::of(self.world, &ty)?;
                    let fs = match &layout.kind {
                        LayoutKind::Product(fs) => fs.as_slice(),
                        LayoutKind::Enum(vs) if vs.len() == 1 => vs[0].fields.as_slice(),
                        _ => return Ok(()),
                    };
                    for f in fs {
                        if &f.name != keep && crate::fip::type_contains_box(self.world, &f.ty) {
                            let ptr = self.offset(base_val, f.offset);
                            let v = self.load(ptr, &f.ty)?;
                            self.drop_box_value(v, &f.ty)?;
                        }
                    }
                }
                Ok(())
            }
        }
    }
    fn fip_op(
        &mut self,
        op: &crate::fip::FipOp,
        operands: &[ir::Value],
        ty: &Type,
        actual: Option<&Type>,
    ) -> Result<ir::Value, String> {
        let [value] = operands else {
            return Err("Box constructor expects exactly one argument".into());
        };
        if let Some(object) = crate::dyn_trait::boxed_object(ty)
            && let Some(actual) = actual.filter(|t| !crate::dyn_trait::is_object(t))
        {
            if !matches!(op, crate::fip::FipOp::BoxNew) {
                return Err(format!("a boxed object `{ty}` is built by `Box::new` only"));
            }
            let object = object.clone();
            return self.dyn_box_new(*value, actual, &object);
        }
        let inner = crate::fip::box_inner(self.world, ty)
            .ok_or_else(|| format!("Box constructor expects Box[T], got {ty}"))?;
        let inner_layout = Layout::of(self.world, inner)?;
        let ptr = match op {
            crate::fip::FipOp::BoxNew => self.fip_box_alloc(inner_layout.size)?,
            crate::fip::FipOp::BoxNewInCaller => self
                .caller_slot
                .ok_or("Box::new_in_caller requires a caller slot")?,
            crate::fip::FipOp::BoxReuse {
                bind_dest,
                slot_index,
                ..
            } => {
                let var = *self
                    .reuse_slots
                    .get(&(*bind_dest, *slot_index))
                    .ok_or_else(|| format!("missing Box reuse slot ({bind_dest}, {slot_index})"))?;
                self.use_var(var)
            }
        };
        self.store(ptr, *value, inner)?;
        Ok(ptr)
    }
    /// When `name` takes function values ([`function_value_instance`]) and
    /// every function-value argument of this call is statically one
    /// top-level function, the instance with those parameters bound and the
    /// remaining argument values, provided the instance was declared.
    #[allow(clippy::type_complexity)]
    fn bound_function_arguments(
        &self,
        name: &str,
        f: &Function,
        vars: &BTreeMap<String, Type>,
        values: &[ir::Value],
    ) -> Option<(BTreeMap<String, Type>, Vec<ir::Value>)> {
        let source = self.world.functions.get(name)?;
        if !function_value_instance(self.world, source) || f.params.len() != values.len() {
            return None;
        }
        let mut bound = vars.clone();
        let mut rest = Vec::new();
        for (p, v) in f.params.iter().zip(values) {
            if !matches!(p.ty, Type::Function { .. }) {
                rest.push(*v);
                continue;
            }
            let info = self.info(*v);
            let [id] = info.targets.iter().copied().collect::<Vec<_>>()[..] else {
                return None;
            };
            let closure = self.closures.get(id.checked_sub(1)?)?;
            let ClosureTarget::Function(function) = &closure.target else {
                return None;
            };
            if !closure.captures.is_empty() {
                return None;
            }
            bound.insert(
                format!("{FN_ARG}{}", p.name),
                Type::Named(function.clone(), vec![]),
            );
        }
        self.ids
            .contains_key(&instance_key(name, &bound))
            .then_some((bound, rest))
    }
    /// Abort the current `fail_only` function: record the raised instance and
    /// error value for the caller, then return a placeholder result.
    fn fail_exit(
        &mut self,
        index: i64,
        effect: &str,
        instance: &[Type],
        values: Vec<ir::Value>,
    ) -> Result<ir::Value, String> {
        let (record, errors) = self
            .fail_record
            .clone()
            .ok_or("native failure exit outside its function")?;
        if effect != "Fail" || values.len() != 1 {
            return Err("native failure exit requires Fail::raise".into());
        }
        let _ = instance;
        let ty = errors
            .get(index as usize)
            .cloned()
            .ok_or("native failure exit names an unknown instance")?;
        let (tag, payload) = if let Some([tag, payload]) = self.control_words(
            crate::codegen_swap::control::FAIL_EXIT_PREP,
            &[
                u64::from(self.own_abi.status),
                crate::codegen_swap::word(record),
                (index + 1) as u64,
            ],
        ) {
            let tag = ir::Value::from_u32(tag as u32);
            let payload = ir::Value::from_u32(payload as u32);
            let info = self
                .info(record)
                .fields
                .get(&8)
                .cloned()
                .unwrap_or_default();
            self.infos.insert(payload, info);
            (tag, payload)
        } else {
            let tag = self.b.ins().iconst(types::I64, index + 1);
            if !self.own_abi.status {
                self.b.ins().store(ir::MemFlags::new(), tag, record, 0);
            }
            let payload = self.offset(record, 8);
            (tag, payload)
        };
        self.store(payload, values[0], &ty)?;
        self.box_drop_abort(0)?;
        self.seq_drop_exit(0)?;
        self.region_unwind(0)?;
        self.free_sink_blocks_within(None)?;
        let returns = self.b.func.signature.returns[0].value_type;
        let placeholder = self.scalar_zero(returns);
        if let Some([z]) = self.control_words(
            crate::codegen_swap::control::FAIL_EXIT_RETURN,
            &[
                u64::from(self.own_abi.status),
                crate::codegen_swap::word(tag),
                crate::codegen_swap::word(placeholder),
            ],
        ) {
            return Ok(ir::Value::from_u32(z as u32));
        }
        if self.own_abi.status {
            // The register-status ABI: the status is the second return value.
            self.b.ins().return_(&[placeholder, tag]);
        } else {
            self.b.ins().return_(&[placeholder]);
        }
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
        Ok(self.zero())
    }
    /// Typed instance selection: the innermost capability with exactly these
    /// concrete arguments when one is in scope, else the innermost by name.
    fn instance_capability_key(&self, effect: &str, args: &[Type]) -> String {
        let args = args
            .iter()
            .map(|t| substitute(t, &self.generic_vars))
            .collect::<Vec<_>>();
        crate::numeric::instance_key(effect, &args)
            .filter(|key| self.capabilities.contains_key(key))
            .unwrap_or_else(|| format!("$effect:{effect}"))
    }
    fn perform(
        &mut self,
        effect: &str,
        label: Option<&str>,
        instance: &[Type],
        op: &str,
        args: &[Arg],
    ) -> Result<ir::Value, String> {
        if effect == crate::regions::REGION_EFFECT && crate::regions::active(self.world) {
            return self.region_perform(label, op, args);
        }
        if crate::ffi_lowering::is_foreign_effect(effect) {
            return self.foreign_perform(effect, op, args);
        }
        let signature = self
            .world
            .effects
            .get(effect)
            .and_then(|e| e.ops.iter().find(|f| f.name == op))
            .ok_or("unknown effect operation")?
            .clone();
        let mut values = vec![];
        let mut refs = vec![];
        let mut restores = vec![];
        let writebacks = self.element_writebacks.len();
        for (arg, param) in args.iter().zip(&signature.params) {
            let value = self.expr(&arg.expr)?;
            values.push(value);
            let ptr = if param.pass != Pass::Sink
                && crate::check::Place::from_expr(&arg.expr).is_some()
            {
                let ptr = self.address(&arg.expr)?;
                if let ExprKind::Name(n) = &arg.expr.kind {
                    let ty = self.ty(&arg.expr);
                    if !Layout::of(self.world, &ty)?.aggregate() {
                        restores.push((self.vars[n], ptr, ty));
                    }
                }
                Some(ptr)
            } else {
                None
            };
            refs.push(ptr);
        }
        let result = self.perform_values(effect, label, instance, op, values, refs)?;
        for (var, ptr, ty) in restores {
            let value = self.load(ptr, &ty)?;
            self.def_var(var, value);
            if let Some(destination) = self.pointer(var) {
                self.b
                    .ins()
                    .store(ir::MemFlags::new(), value, destination, 0);
            }
        }
        self.seq_element_writeback(writebacks)?;
        Ok(result)
    }
    fn perform_values(
        &mut self,
        effect: &str,
        label: Option<&str>,
        instance: &[Type],
        op: &str,
        values: Vec<ir::Value>,
        refs: Vec<Option<ir::Value>>,
    ) -> Result<ir::Value, String> {
        let argument_count = values.len();
        let key = if let Some(l) = label {
            format!("$label:{l}")
        } else {
            self.instance_capability_key(effect, instance)
        };
        let identity = self
            .capabilities
            .get(&key)
            .ok_or("native effect lacks scoped evidence")?
            .clone();
        if let Some(result) = self.worker_operation(&identity, op, &values)? {
            return Ok(result);
        }
        if let Some(result) = self.session_operation(&identity, effect, op, &values, &refs)? {
            return Ok(result);
        }
        if effect == crate::trace_effects::TRACE && identity == "native-trace-host" {
            return self.trace_perform(op, &values);
        }
        if let Some(index) = identity.strip_prefix(FAIL_EXIT) {
            let index = index.parse::<i64>().map_err(|e| e.to_string())?;
            return self.fail_exit(index, effect, instance, values);
        }
        let index = self
            .handlers
            .iter()
            .rposition(|h| h.effect.name == effect && h.identity == identity)
            .ok_or("native effect lacks lexical evidence")?;
        let h = self.handlers[index].clone();
        let clause = h
            .ops
            .iter()
            .find(|c| c.name == op)
            .ok_or("missing native handler clause")?;
        let continuation_pattern = clause.pats.last().ok_or("missing continuation")?;
        let drop_on_raise = effect == "Fail"
            && !self
                .world
                .fission
                .continuations
                .contains(&crate::check::fission::site(&continuation_pattern.span));
        if drop_on_raise {
            // `raise` never resumes: the handled body ends here, so what it
            // owns at the failing instruction is dropped.
            self.box_drop_abort(h.control.exits_depth)?;
            // Those graphs are unwound: a failure the clause raises must not
            // drop their boxes again. Each graph sets its position again at
            // its next instruction.
            for exit in self.exits.iter_mut().skip(h.control.exits_depth) {
                exit.at = None;
            }
            // So are the strings and sequences they own (#1145). The clause
            // is emitted without those slots, so that a failure it raises
            // does not free them again; the body's own code after this
            // point (never reached once `raise` aborts) keeps them.
            self.seq_drop_exit(h.control.exits_depth)?;
        }
        let unwound: Vec<Vec<SeqDropSlot>> = if drop_on_raise {
            self.exits
                .iter_mut()
                .skip(h.control.exits_depth)
                .map(|exit| std::mem::take(&mut exit.drops))
                .collect()
        } else {
            vec![]
        };
        let captures = self.copy_bindings(&h.captured, &h.captured_types)?;
        let old_vars = std::mem::replace(&mut self.vars, captures);
        let old_types = std::mem::replace(&mut self.local_types, h.captured_types.clone());
        let old_generics = std::mem::replace(&mut self.generic_vars, h.generic_vars.clone());
        let old_capabilities = std::mem::replace(&mut self.capabilities, h.capabilities.clone());
        let decl = &self.world.effects[effect];
        let sig = decl
            .ops
            .iter()
            .find(|f| f.name == op)
            .ok_or("unknown effect operation")?;
        let substitutions = decl
            .generics
            .iter()
            .zip(&h.effect.args)
            .map(|(g, t)| (g.name.clone(), t.clone()))
            .collect();
        for (i, ((p, v), param)) in clause.pats.iter().zip(values).zip(&sig.params).enumerate() {
            let ty = substitute(&param.ty, &substitutions);
            if param.pass != Pass::Sink && refs.get(i).copied().flatten().is_some() {
                self.bind_alias(
                    p,
                    refs.get(i)
                        .copied()
                        .flatten()
                        .ok_or("mutable effect argument requires address")?,
                    &ty,
                )?;
            } else {
                self.bind(p, v, &ty)?;
            }
        }
        if let Some(state) = h.state {
            let value = self.use_var(state);
            self.bind(
                &clause.pats[argument_count],
                value,
                h.state_type.as_ref().unwrap(),
            )?;
        }
        let mut params = vec![(Pass::Sink, substitute(&sig.result, &substitutions))];
        if let Some(ty) = &h.state_type {
            params.push((Pass::Sink, ty.clone()));
        }
        let mut param_tys = Vec::with_capacity(params.len());
        for (_, ty) in &params {
            let layout = Layout::of(self.world, ty)?;
            param_tys.push(if layout.aggregate() {
                self.m.target_config().pointer_type()
            } else {
                scalar(ty, &[])?
            });
        }
        let req = param_tys
            .iter()
            .map(|t| crate::codegen_swap::ty_code(*t))
            .collect::<Vec<_>>();
        let entry = if let Some([entry]) =
            self.control_words(crate::codegen_swap::control::HANDLER_ENTRY, &req)
        {
            ir::Block::from_u32(entry as u32)
        } else {
            let entry = self.b.create_block();
            for ty in param_tys {
                self.b.append_block_param(entry, ty);
            }
            entry
        };
        let mut landing = None;
        if let PatternKind::Bind(k) = &continuation_pattern.kind {
            let graph = &self.program.functions
                [&crate::ir::nested_name("handler_clause", &clause.body.span)];
            let ty = crate::numeric::default_type(&substitute(
                &graph
                    .params
                    .iter()
                    .find(|p| &p.name == k)
                    .ok_or("continuation lacks its checked type")?
                    .ty,
                &self.generic_vars,
            ));
            let id = self.closures.len() + 1;
            let pads: Vec<_> = self
                .exits
                .iter()
                .skip(h.control.exits_depth)
                .rev()
                .filter_map(|exit| Some((exit.scope.clone(), exit.pad.clone()?)))
                .collect();
            if !pads.is_empty() {
                landing = Some(self.prepare_fission(entry, &h.control, &pads)?);
            }
            self.closures.push(NativeClosure {
                ty: ty.clone(),
                target: ClosureTarget::Continuation {
                    entry,
                    landing,
                    control: h.control.clone(),
                    exits_end: self.exits.len(),
                    reap: pads,
                },
                captures: vec![],
                generics: self.generic_vars.clone(),
                capabilities: self.capabilities.clone(),
            });
            let tag = self.control_tag(id);
            self.write_info(
                tag,
                NativeInfo {
                    targets: BTreeSet::from([id]),
                    fields: BTreeMap::new(),
                },
            );
            self.bind(continuation_pattern, tag, &ty)?;
        }
        let saved = self.handlers.split_off(index);
        let output = self.shared_control("handler_clause", &clause.body)?;
        if let Some(landing) = landing {
            self.poll_fission(landing);
        }
        let output = self.coerce(output, Some(&h.output_type));
        self.region_unwind(h.control.region_depth)?;
        // Leaving the handled body frees the blocks lent inside it (a
        // resumed body has freed them already).
        self.free_sink_blocks_within(Some(index))?;
        self.control_jump(h.control.dispatch, &[output.into()]);
        for (exit, drops) in self
            .exits
            .iter_mut()
            .skip(h.control.exits_depth)
            .zip(unwound)
        {
            exit.drops = drops;
        }
        let result = self.control_switch_param(entry, 0);
        if let Some(state) = h.state {
            self.def_var(state, self.b.block_params(entry)[1]);
        }
        self.handlers.extend(saved);
        self.vars = old_vars;
        self.local_types = old_types;
        self.generic_vars = old_generics;
        self.capabilities = old_capabilities;
        Ok(result)
    }
    fn return_trace_placeholder(&mut self) {
        // A trace failure leaves the whole function; it cannot fail here.
        let _ = self.seq_drop_exit(0);
        let _ = self.region_unwind(0);
        let _ = self.free_sink_blocks_within(None);
        if self.own_abi.result_words.is_some() && self.result_buffer.is_none() {
            let tys: Vec<ir::Type> = self
                .b
                .func
                .signature
                .returns
                .iter()
                .map(|r| r.value_type)
                .collect();
            let words: Vec<ir::Value> = tys.into_iter().map(|t| self.scalar_zero(t)).collect();
            self.b.ins().return_(&words);
            return;
        }
        let returns = self.b.func.signature.returns[0].value_type;
        let placeholder = self.scalar_zero(returns);
        self.return_value(placeholder);
    }
    /// Return small-enum words directly in hardware return registers (#1498).
    fn return_words(&mut self, words: &[ir::Value]) {
        let out: Vec<ir::Value> = words
            .iter()
            .enumerate()
            .map(|(k, &w)| {
                let expected = self.b.func.signature.returns[k].value_type;
                if self.b.func.dfg.value_type(w) == expected {
                    w
                } else if expected == types::I64 {
                    self.b.ins().uextend(types::I64, w)
                } else {
                    w
                }
            })
            .collect();
        self.b.ins().return_(&out);
    }
    /// Return `value` from the function being compiled, with a zero
    /// (success) status when it uses the register-status Fail ABI.
    fn return_value(&mut self, value: ir::Value) {
        let (has_buffer, buffer, words) = if let Some(words) = self.own_abi.result_words {
            let buffer = self.result_buffer.unwrap_or(value);
            (1u64, crate::codegen_swap::word(buffer), words as u64)
        } else {
            (0u64, 0u64, 0u64)
        };
        if self
            .control_words::<0>(
                crate::codegen_swap::control::RETURN_VALUES,
                &[
                    has_buffer,
                    buffer,
                    words,
                    u64::from(self.own_abi.status),
                    crate::codegen_swap::word(value),
                ],
            )
            .is_some()
        {
            return;
        }
        if let Some(words) = self.own_abi.result_words {
            let buffer = self.result_buffer.unwrap_or(value);
            let mut out = vec![];
            for word in 0..words {
                out.push(self.b.ins().load(
                    types::I64,
                    ir::MemFlags::new(),
                    buffer,
                    (word * 8) as i32,
                ));
            }
            self.b.ins().return_(&out);
            return;
        }
        if self.own_abi.status {
            let ok = self.b.ins().iconst(types::I64, 0);
            self.b.ins().return_(&[value, ok]);
        } else {
            self.b.ins().return_(&[value]);
        }
    }
    fn abort_on_nonzero_status(&mut self, status: ir::Value) {
        if let Some([_bad, good]) = self.control_words(
            crate::codegen_swap::control::TRACE_ABORT,
            &[
                crate::codegen_swap::word(status),
                u64::from(self.trace_fail.is_some()),
                self.trace_fail.map_or(0, crate::codegen_swap::word),
            ],
        ) {
            let good = ir::Block::from_u32(good as u32);
            self.return_trace_placeholder();
            self.control_switch_block(good);
            return;
        }
        let failed = self.b.ins().icmp_imm(IntCC::NotEqual, status, 0);
        let bad = self.b.create_block();
        let good = self.b.create_block();
        self.branch(failed, bad, &[], good, &[]);
        self.b.switch_to_block(bad);
        if let Some(flag) = self.trace_fail {
            let one = self.b.ins().iconst(types::I64, 1);
            self.b.ins().store(ir::MemFlags::new(), one, flag, 0);
        }
        self.return_trace_placeholder();
        self.b.switch_to_block(good);
    }
    fn check_trace_failed(&mut self) {
        if let Some(flag) = self.trace_fail {
            if let Some([_bad, good]) = self.control_words(
                crate::codegen_swap::control::TRACE_CHECK,
                &[crate::codegen_swap::word(flag)],
            ) {
                let good = ir::Block::from_u32(good as u32);
                self.return_trace_placeholder();
                self.control_switch_block(good);
                return;
            }
            let flagged = self.b.ins().load(types::I64, ir::MemFlags::new(), flag, 0);
            let cond = self.b.ins().icmp_imm(IntCC::NotEqual, flagged, 0);
            let bad = self.b.create_block();
            let good = self.b.create_block();
            self.branch(cond, bad, &[], good, &[]);
            self.b.switch_to_block(bad);
            self.return_trace_placeholder();
            self.b.switch_to_block(good);
        }
    }
    fn trace_call(&mut self, symbol: &str, args: &[ir::Value]) -> Result<ir::Value, String> {
        let mut req = Vec::with_capacity(2 + args.len() + symbol.len().div_ceil(8));
        req.push(args.len() as u64);
        req.extend(args.iter().map(|a| crate::codegen_swap::word(*a)));
        crate::codegen_swap::pack_bytes_words(symbol.as_bytes(), &mut req);
        let status = if let Some([status]) =
            self.control_words(crate::codegen_swap::control::TRACE_CALL, &req)
        {
            ir::Value::from_u32(status as u32)
        } else {
            let mut signature = self.m.make_signature();
            for arg in args {
                signature
                    .params
                    .push(AbiParam::new(self.b.func.dfg.value_type(*arg)));
            }
            signature.returns.push(AbiParam::new(types::I64));
            let id = self
                .m
                .declare_function(symbol, Linkage::Import, &signature)
                .map_err(|e| e.to_string())?;
            let reference = self.m.declare_func_in_func(id, self.b.func);
            let call = self.b.ins().call(reference, args);
            self.b.inst_results(call)[0]
        };
        self.abort_on_nonzero_status(status);
        Ok(status)
    }
    fn trace_perform(&mut self, op: &str, values: &[ir::Value]) -> Result<ir::Value, String> {
        match (op, values) {
            ("current_ctx", []) => {
                let layout =
                    Layout::of(self.world, &Type::named(crate::trace_effects::SPAN_CONTEXT))?;
                let out = self.alloc(layout.size);
                self.trace_call("vesper_trace_current_ctx", &[out])?;
                Ok(out)
            }
            ("start_span", [schema, name]) => {
                let layout =
                    Layout::of(self.world, &Type::named(crate::trace_effects::ACTIVE_SPAN))?;
                let out = self.alloc(layout.size);
                self.trace_call("vesper_trace_start_span", &[*schema, *name, out])?;
                Ok(out)
            }
            ("start_child", [parent, schema, name]) => {
                let layout =
                    Layout::of(self.world, &Type::named(crate::trace_effects::ACTIVE_SPAN))?;
                let out = self.alloc(layout.size);
                self.trace_call("vesper_trace_start_child", &[*parent, *schema, *name, out])?;
                Ok(out)
            }
            ("emit_ok", [span, attr]) => {
                self.trace_call("vesper_trace_emit_ok", &[*span, *attr])?;
                Ok(self.zero())
            }
            ("emit_err", [span, code, msg]) => {
                self.trace_call("vesper_trace_emit_err", &[*span, *code, *msg])?;
                Ok(self.zero())
            }
            ("emit_attr", [span, attr]) => {
                self.trace_call("vesper_trace_emit_attr", &[*span, *attr])?;
                Ok(self.zero())
            }
            _ => Err(format!("unknown native Trace operation '{op}'")),
        }
    }
}
fn effect_key(e: &Effect) -> String {
    match &e.label {
        Some(label) if label.starts_with('$') => format!("$static:{label}"),
        Some(label) => format!("$label:{label}"),
        None => format!("$effect:{}", e.name),
    }
}
fn ir_place_expr(p: &crate::check::Place, span: Span) -> Expr {
    let mut e = Expr {
        kind: ExprKind::Name(p.root.clone()),
        span: span.clone(),
    };
    for f in &p.path {
        e = Expr {
            kind: ExprKind::Field(Box::new(e), f.clone()),
            span: span.clone(),
        };
    }
    e
}

fn fnv1a64(s: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for b in s.as_bytes() {
        hash ^= u64::from(*b);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn type_is_recursive(world: &World, ty: &Type) -> bool {
    fn walk(world: &World, ty: &Type, visiting: &mut BTreeSet<String>) -> bool {
        let ty = crate::numeric::default_type(ty);
        if crate::fip::is_box_type(world, &ty)
            && let Some(inner) = crate::fip::box_inner(world, &ty)
        {
            return walk(world, inner, visiting);
        }
        match &ty {
            Type::Tuple(ts) => ts.iter().any(|t| walk(world, t, visiting)),
            Type::Named(n, args) => {
                if let Some(a) = world.adts.get(n) {
                    let key = ty.to_string();
                    if !visiting.insert(key.clone()) {
                        return true;
                    }
                    let vars: BTreeMap<String, Type> = a
                        .generics
                        .iter()
                        .zip(args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    let rec = a.variants.iter().any(|v| {
                        v.fields
                            .iter()
                            .any(|f| walk(world, &substitute(&f.ty, &vars), visiting))
                    });
                    visiting.remove(&key);
                    rec
                } else {
                    false
                }
            }
            _ => false,
        }
    }
    walk(world, ty, &mut BTreeSet::new())
}

fn helper_load(
    b: &mut FunctionBuilder<'_>,
    world: &World,
    ptr: ir::Value,
    ty: &Type,
) -> Result<ir::Value, String> {
    if Layout::of(world, ty)?.aggregate() {
        Ok(ptr)
    } else {
        Ok(b.ins().load(scalar(ty, &[])?, ir::MemFlags::new(), ptr, 0))
    }
}

fn emit_equal<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    world: &World,
    a: ir::Value,
    b_val: ir::Value,
    ty: &Type,
) -> Result<ir::Value, String> {
    let ty = crate::numeric::default_type(ty);
    if type_is_recursive(world, &ty) {
        let id = declare_or_define_eq_helper(m, world, &ty)?;
        let fun = m.declare_func_in_func(id, b.func);
        let call = b.ins().call(fun, &[a, b_val]);
        return Ok(b.inst_results(call)[0]);
    }
    emit_equal_inline(b, m, world, a, b_val, &ty)
}

fn emit_equal_inline<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    world: &World,
    a: ir::Value,
    b_val: ir::Value,
    ty: &Type,
) -> Result<ir::Value, String> {
    if matches!(ty, Type::Function { .. }) {
        return Ok(b.ins().iconst(types::I8, 0));
    }
    // Strings and views are equal when their bytes are (§13 strings).
    if crate::strings::is_text(ty) {
        let order = strings_native::emit_str_order(b, a, b_val);
        return Ok(b.ins().icmp_imm(IntCC::Equal, order, 0));
    }
    if crate::fip::is_box_type(world, ty) {
        let inner =
            crate::fip::box_inner(world, ty).ok_or_else(|| format!("Box[T] expected, got {ty}"))?;
        let av = helper_load(b, world, a, inner)?;
        let bv = helper_load(b, world, b_val, inner)?;
        return emit_equal(b, m, world, av, bv, inner);
    }
    let layout = Layout::of(world, ty)?;
    match layout.kind {
        LayoutKind::Scalar => Ok(if crate::numeric::is_float_name(ty.name()) {
            b.ins().fcmp(FloatCC::Equal, a, b_val)
        } else {
            b.ins().icmp(IntCC::Equal, a, b_val)
        }),
        LayoutKind::Product(fs) => emit_equal_fields(b, m, world, a, b_val, &fs),
        LayoutKind::Enum(vs) => {
            if vs.is_empty() {
                return Ok(b.ins().iconst(types::I8, 0));
            }
            let at = b.ins().load(types::I64, ir::MemFlags::new(), a, 0);
            let bt = b.ins().load(types::I64, ir::MemFlags::new(), b_val, 0);
            let tags_eq = b.ins().icmp(IntCC::Equal, at, bt);
            let done = b.create_block();
            b.append_block_param(done, types::I8);
            let mismatch = b.create_block();
            let mut check_block = b.create_block();
            b.ins().brif(tags_eq, check_block, &[], mismatch, &[]);

            b.switch_to_block(mismatch);
            let zero = b.ins().iconst(types::I8, 0);
            b.ins().jump(done, &[zero.into()]);

            for (i, v) in vs.iter().enumerate() {
                b.switch_to_block(check_block);
                let is_var = b.ins().icmp_imm(IntCC::Equal, at, i as i64);
                let this_var = b.create_block();
                let next_var = if i + 1 < vs.len() {
                    b.create_block()
                } else {
                    mismatch
                };
                b.ins().brif(is_var, this_var, &[], next_var, &[]);

                b.switch_to_block(this_var);
                let eq = emit_equal_fields(b, m, world, a, b_val, &v.fields)?;
                b.ins().jump(done, &[eq.into()]);

                check_block = next_var;
            }

            b.switch_to_block(done);
            Ok(b.block_params(done)[0])
        }
    }
}

fn emit_equal_fields<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    world: &World,
    a: ir::Value,
    b_val: ir::Value,
    fs: &[LayoutField],
) -> Result<ir::Value, String> {
    let mut result = b.ins().iconst(types::I8, 1);
    for f in fs {
        let ap = b.ins().iadd_imm(a, i64::from(f.offset));
        let bp = b.ins().iadd_imm(b_val, i64::from(f.offset));
        let av = helper_load(b, world, ap, &f.ty)?;
        let bv = helper_load(b, world, bp, &f.ty)?;
        let eq = emit_equal(b, m, world, av, bv, &f.ty)?;
        result = b.ins().band(result, eq);
    }
    Ok(result)
}

fn declare_or_define_eq_helper<M: Module>(
    m: &mut M,
    world: &World,
    ty: &Type,
) -> Result<FuncId, String> {
    let sym = format!("__vesper_eq_{:016x}", fnv1a64(&ty.to_string()));
    if let Some(id) = m.get_name(&sym) {
        let cranelift_module::FuncOrDataId::Func(func_id) = id else {
            return Err(format!("{sym} collides with data symbol"));
        };
        return Ok(func_id);
    }
    let layout = Layout::of(world, ty)?;
    let arg_ty = if layout.aggregate() {
        m.target_config().pointer_type()
    } else {
        scalar(ty, &[])?
    };
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(arg_ty));
    sig.params.push(AbiParam::new(arg_ty));
    sig.returns.push(AbiParam::new(types::I8));

    let jit = crate::native::is_host_module::<M>();
    let linkage = if jit {
        Linkage::Preemptible
    } else {
        Linkage::Local
    };
    let id = m
        .declare_function(&sym, linkage, &sig)
        .map_err(|e| e.to_string())?;

    let mut ctx = m.make_context();
    ctx.func.signature = sig;
    let mut fb_ctx = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let params = b.block_params(entry);
        let a = params[0];
        let b_val = params[1];
        let eq = emit_equal_inline(&mut b, m, world, a, b_val, ty)?;
        b.ins().return_(&[eq]);
        b.seal_all_blocks();
        b.finalize();
    }
    let definition = if jit {
        DefinitionLinkage::Jit
    } else {
        DefinitionLinkage::Object
    };
    definition.normalize_references(&mut ctx.func);
    machine::define(m, id, &mut ctx, Some(definition))?;
    m.clear_context(&mut ctx);
    Ok(id)
}

pub(super) fn fip_box_free_id<M: Module>(m: &mut M) -> Result<FuncId, String> {
    let jit = crate::native::is_host_module::<M>();
    if jit {
        let mut sig = m.make_signature();
        sig.params.push(AbiParam::new(types::I64));
        m.declare_function("vesper_box_free", Linkage::Import, &sig)
            .map_err(|e| e.to_string())
    } else {
        if m.isa().triple().operating_system == target_lexicon::OperatingSystem::None_ {
            return Err(
                "Box[T] in a freestanding image needs a box runtime; the generated one uses the C library"
                    .into(),
            );
        }
        crate::fip::aot_runtime::declare_or_define_free(m)
    }
}

fn emit_fip_box_free<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    ptr: ir::Value,
) -> Result<(), String> {
    let id = fip_box_free_id(m)?;
    let reference = m.declare_func_in_func(id, b.func);
    b.ins().call(reference, &[ptr]);
    Ok(())
}

fn emit_drop_box_value<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    world: &World,
    val: ir::Value,
    ty: &Type,
) -> Result<(), String> {
    let ty = crate::numeric::default_type(ty);
    if crate::dyn_trait::is_boxed(&ty) {
        return dyn_native::emit_drop_boxed(b, m, val);
    }
    if !crate::fip::type_contains_box(world, &ty) {
        return Ok(());
    }
    if type_is_recursive(world, &ty) {
        let id = declare_or_define_drop_helper(m, world, &ty)?;
        let fun = m.declare_func_in_func(id, b.func);
        b.ins().call(fun, &[val]);
        return Ok(());
    }
    emit_drop_box_inline(b, m, world, val, &ty)
}

fn emit_drop_box_inline<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    world: &World,
    val: ir::Value,
    ty: &Type,
) -> Result<(), String> {
    if !crate::fip::type_contains_box(world, ty) {
        return Ok(());
    }
    if crate::dyn_trait::is_boxed(ty) {
        return dyn_native::emit_drop_boxed(b, m, val);
    }
    if crate::fip::is_box_type(world, ty) {
        let inner =
            crate::fip::box_inner(world, ty).ok_or_else(|| format!("Box[T] expected, got {ty}"))?;
        if crate::fip::type_contains_box(world, inner) {
            let non_null = b.create_block();
            let done = b.create_block();
            let is_null = b.ins().icmp_imm(IntCC::Equal, val, 0);
            b.ins().brif(is_null, done, &[], non_null, &[]);

            b.switch_to_block(non_null);
            let inner_val = helper_load(b, world, val, inner)?;
            emit_drop_box_value(b, m, world, inner_val, inner)?;
            emit_fip_box_free(b, m, val)?;
            b.ins().jump(done, &[]);

            b.switch_to_block(done);
            return Ok(());
        }
        return emit_fip_box_free(b, m, val);
    }
    let layout = Layout::of(world, ty)?;
    match layout.kind {
        LayoutKind::Scalar => Ok(()),
        LayoutKind::Product(fs) => {
            let box_fields: Vec<LayoutField> = fs
                .into_iter()
                .filter(|f| crate::fip::type_contains_box(world, &f.ty))
                .collect();
            if box_fields.is_empty() {
                return Ok(());
            }
            let non_null = b.create_block();
            let done = b.create_block();
            let is_null = b.ins().icmp_imm(IntCC::Equal, val, 0);
            b.ins().brif(is_null, done, &[], non_null, &[]);

            b.switch_to_block(non_null);
            for f in box_fields {
                let ptr = b.ins().iadd_imm(val, i64::from(f.offset));
                let fv = helper_load(b, world, ptr, &f.ty)?;
                emit_drop_box_value(b, m, world, fv, &f.ty)?;
            }
            b.ins().jump(done, &[]);

            b.switch_to_block(done);
            Ok(())
        }
        LayoutKind::Enum(vs) => {
            let box_variants: Vec<(usize, Vec<LayoutField>)> = vs
                .into_iter()
                .enumerate()
                .filter_map(|(i, v)| {
                    let bfs: Vec<LayoutField> = v
                        .fields
                        .into_iter()
                        .filter(|f| crate::fip::type_contains_box(world, &f.ty))
                        .collect();
                    (!bfs.is_empty()).then_some((i, bfs))
                })
                .collect();
            if box_variants.is_empty() {
                return Ok(());
            }
            let non_null = b.create_block();
            let done = b.create_block();
            let is_null = b.ins().icmp_imm(IntCC::Equal, val, 0);
            b.ins().brif(is_null, done, &[], non_null, &[]);

            b.switch_to_block(non_null);
            let tag = b.ins().load(types::I64, ir::MemFlags::new(), val, 0);
            let mut check_block = b.create_block();
            b.ins().jump(check_block, &[]);
            for (idx, (tag_idx, bfs)) in box_variants.iter().enumerate() {
                b.switch_to_block(check_block);
                let is_var = b.ins().icmp_imm(IntCC::Equal, tag, *tag_idx as i64);
                let this_var = b.create_block();
                let next_var = if idx + 1 < box_variants.len() {
                    b.create_block()
                } else {
                    done
                };
                b.ins().brif(is_var, this_var, &[], next_var, &[]);

                b.switch_to_block(this_var);
                for f in bfs {
                    let ptr = b.ins().iadd_imm(val, i64::from(f.offset));
                    let fv = helper_load(b, world, ptr, &f.ty)?;
                    emit_drop_box_value(b, m, world, fv, &f.ty)?;
                }
                b.ins().jump(done, &[]);
                check_block = next_var;
            }
            b.switch_to_block(done);
            Ok(())
        }
    }
}

fn declare_or_define_drop_helper<M: Module>(
    m: &mut M,
    world: &World,
    ty: &Type,
) -> Result<FuncId, String> {
    let sym = format!("__vesper_drop_{:016x}", fnv1a64(&ty.to_string()));
    if let Some(id) = m.get_name(&sym) {
        let cranelift_module::FuncOrDataId::Func(func_id) = id else {
            return Err(format!("{sym} collides with data symbol"));
        };
        return Ok(func_id);
    }
    let layout = Layout::of(world, ty)?;
    let arg_ty = if layout.aggregate() {
        m.target_config().pointer_type()
    } else {
        scalar(ty, &[])?
    };
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(arg_ty));

    let jit = crate::native::is_host_module::<M>();
    let linkage = if jit {
        Linkage::Preemptible
    } else {
        Linkage::Local
    };
    let id = m
        .declare_function(&sym, linkage, &sig)
        .map_err(|e| e.to_string())?;

    let mut ctx = m.make_context();
    ctx.func.signature = sig;
    let mut fb_ctx = FunctionBuilderContext::new();
    {
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let val = b.block_params(entry)[0];
        emit_drop_box_inline(&mut b, m, world, val, ty)?;
        b.ins().return_(&[]);
        b.seal_all_blocks();
        b.finalize();
    }
    let definition = if jit {
        DefinitionLinkage::Jit
    } else {
        DefinitionLinkage::Object
    };
    definition.normalize_references(&mut ctx.func);
    machine::define(m, id, &mut ctx, Some(definition))?;
    m.clear_context(&mut ctx);
    Ok(id)
}

extern "C" fn native_float_remainder(a: f64, b: f64) -> f64 {
    a % b
}

#[path = "native_batch.rs"]
pub mod batch;

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod far_call_tests {
    use super::*;
    use cranelift_codegen::{Context, binemit::Reloc, control::ControlPlane, isa::OwnedTargetIsa};
    use std::io;
    use vesper_native_link::{DATA_NAMESPACE, FUNCTION_NAMESPACE, Target};

    const GAP: usize = 1 << 32;

    /// Own one virtual reservation, with only its first and last pages backed.
    /// The two functions cannot accidentally land within an x86 rel32 span.
    struct FarPages {
        base: *mut u8,
        page: usize,
        reverse: bool,
        function_slots: BTreeMap<usize, usize>,
    }

    impl FarPages {
        fn new(reverse: bool) -> Self {
            // SAFETY: sysconf does not access Rust memory.
            let page = usize::try_from(unsafe { libc::sysconf(libc::_SC_PAGESIZE) }).unwrap();
            assert!(page.is_power_of_two());
            // This is virtual address space, not four GiB of committed memory.
            // SAFETY: a fresh anonymous reservation; no existing mapping is replaced.
            let base = unsafe {
                libc::mmap(
                    std::ptr::null_mut(),
                    GAP + page,
                    libc::PROT_NONE,
                    libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_NORESERVE,
                    -1,
                    0,
                )
            };
            assert_ne!(base, libc::MAP_FAILED, "{}", io::Error::last_os_error());
            Self {
                base: base.cast(),
                page,
                reverse,
                function_slots: BTreeMap::new(),
            }
        }

        fn address(&self, slot: usize) -> *mut u8 {
            assert!(slot < 2);
            // SAFETY: both pages lie in the single reservation this provider owns.
            unsafe { self.base.add((slot ^ usize::from(self.reverse)) * GAP) }
        }

        unsafe fn release(&mut self) {
            if !self.base.is_null() {
                // SAFETY: freeing exactly our reservation after every call returned.
                assert_eq!(
                    unsafe { libc::munmap(self.base.cast(), GAP + self.page) },
                    0
                );
                self.base = std::ptr::null_mut();
            }
        }
    }

    impl Drop for FarPages {
        fn drop(&mut self) {
            // SAFETY: test-owned code pointers never outlive the JIT module/provider.
            unsafe { self.release() };
        }
    }

    impl FarPages {
        fn finalize(&mut self, module: host::HostModule) -> Result<(), String> {
            let (functions, data) = module.into_definitions()?;
            assert_eq!(functions.len() + data.len(), 2);
            let mut slots = BTreeMap::new();
            let mut objects = Vec::new();
            for f in functions {
                let slot = objects.len();
                self.function_slots.insert(f.func_id, slot);
                slots.insert([FUNCTION_NAMESPACE, f.func_id], slot);
                objects.push((
                    f.code,
                    f.alignment,
                    f.relocs,
                    libc::PROT_READ | libc::PROT_EXEC,
                ));
            }
            for d in data {
                assert!(!d.writable);
                slots.insert([DATA_NAMESPACE, d.id], objects.len());
                objects.push((d.bytes, d.alignment, d.relocs, libc::PROT_READ));
            }
            for (slot, (mut bytes, align, relocs, protection)) in objects.into_iter().enumerate() {
                let at = self.address(slot);
                assert!(bytes.len() <= self.page && (at as usize).is_multiple_of(align));
                for relocation in relocs {
                    let Target::User(id) = relocation.target else {
                        panic!("unexpected far-call fixture relocation");
                    };
                    relocation.apply(&mut bytes, at as usize, self.address(slots[&id]) as usize)?;
                }
                // SAFETY: this reservation owns the whole page. Copy while writable,
                // then seal it before the fixture can execute any code.
                unsafe {
                    assert_eq!(
                        libc::mprotect(at.cast(), self.page, libc::PROT_READ | libc::PROT_WRITE),
                        0
                    );
                    std::ptr::copy_nonoverlapping(bytes.as_ptr(), at, bytes.len());
                    assert_eq!(libc::mprotect(at.cast(), self.page, protection), 0);
                }
            }
            Ok(())
        }

        fn function(&self, id: FuncId) -> *const u8 {
            self.address(self.function_slots[&(id.as_u32() as usize)])
        }
    }

    fn world() -> World {
        let parsed = crate::parser::parse(
            "fn aaa_target(x: i64) -> i64 { wrapping_add(x, 1) } \
             fn main() -> i64 { aaa_target(41) }",
        );
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = crate::check::check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        checked.world
    }

    fn module() -> (host::HostModule, OwnedTargetIsa) {
        let mut flags = settings::builder();
        flags.set("is_pic", "false").unwrap();
        flags.set("use_colocated_libcalls", "false").unwrap();
        let isa = cranelift_native::builder()
            .unwrap()
            .finish(settings::Flags::new(flags))
            .unwrap();
        (host::HostModule::new(isa.clone()), isa)
    }

    fn relocations(isa: &OwnedTargetIsa, function: EmittedFunction, out: &mut Vec<Reloc>) {
        if function.source != "main" {
            return;
        }
        // Inspect machine relocations from the actual production-lowered function,
        // using the same ISA as the JIT module, rather than a handwritten CLIF call.
        let mut context = Context::for_function(function.function);
        context
            .compile(isa.as_ref(), &mut ControlPlane::default())
            .unwrap();
        out.extend(
            context
                .compiled_code()
                .unwrap()
                .buffer
                .relocs()
                .iter()
                .map(|relocation| relocation.kind),
        );
    }

    #[test]
    fn near_calls_fail_and_jit_far_calls_execute_across_four_gib() {
        let world = world();
        for reverse in [false, true] {
            let (mut old, isa) = module();
            let mut near = Vec::new();
            // The unchanged object policy is exactly the old JIT's final-linkage
            // behavior: Export/Local make direct calls assume colocation.
            let (ids, _) = compile(
                &mut old,
                crate::check::IrInput::from_world(&world),
                "main",
                false,
                Some(&mut |function| relocations(&isa, function, &mut near)),
                None,
                CodegenOptions::default(),
            )
            .unwrap();
            assert_eq!(
                old.declarations().get_function_decl(ids["main"]).linkage,
                Linkage::Export
            );
            assert_eq!(
                old.declarations()
                    .get_function_decl(ids["aaa_target"])
                    .linkage,
                Linkage::Local
            );
            assert!(near.contains(&Reloc::X86CallPCRel4), "{near:?}");
            let err = FarPages::new(reverse).finalize(old).unwrap_err();
            assert!(err.contains("relative address"), "{err}");

            let (mut fixed, isa) = module();
            let mut far = Vec::new();
            let (ids, _) = compile_jit(
                &mut fixed,
                &world,
                "main",
                false,
                Some(&mut |function| relocations(&isa, function, &mut far)),
                None,
                CodegenOptions::default(),
            )
            .unwrap();
            assert_eq!(
                fixed.declarations().get_function_decl(ids["main"]).linkage,
                Linkage::Preemptible
            );
            assert_eq!(
                fixed
                    .declarations()
                    .get_function_decl(ids["aaa_target"])
                    .linkage,
                Linkage::Preemptible
            );
            assert!(far.contains(&Reloc::Abs8), "{far:?}");
            assert!(!far.contains(&Reloc::X86CallPCRel4), "{far:?}");
            let mut pages = FarPages::new(reverse);
            pages.finalize(fixed).unwrap();
            let entry = pages.function(ids["main"]);
            let target = pages.function(ids["aaa_target"]);
            assert_eq!((entry as usize).abs_diff(target as usize), GAP);
            assert_eq!((target as usize) > (entry as usize), reverse);
            // SAFETY: actual production compilation checked fn() -> i64; the module
            // owns both finalized executable pages until after this call returns.
            let call: unsafe extern "C" fn() -> i64 = unsafe { std::mem::transmute(entry) };
            // SAFETY: the signature and code lifetime are established above.
            assert_eq!(unsafe { call() }, 42);
            eprintln!(
                "fixed far relocations {far:?}: target={target:p}, entry={entry:p}, result=42"
            );
        }
    }

    /// Generated Local helpers and Export data keep their declarations; only
    /// the JIT IR references must stop assuming nearby allocations.
    #[test]
    fn generated_local_helpers_and_data_execute_across_four_gib() {
        for reverse in [false, true] {
            for data in [false, true] {
                for normalize in [false, true] {
                    let (mut m, isa) = module();
                    let mut sig = m.make_signature();
                    sig.returns.push(AbiParam::new(types::I64));
                    let helper = if data {
                        None
                    } else {
                        let id = m
                            .declare_function("foreign_leaf", Linkage::Local, &sig)
                            .unwrap();
                        let mut ctx = m.make_context();
                        ctx.func.signature = sig.clone();
                        let mut fb = FunctionBuilderContext::new();
                        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
                        let block = b.create_block();
                        b.switch_to_block(block);
                        let value = b.ins().iconst(types::I64, 42);
                        b.ins().return_(&[value]);
                        b.seal_all_blocks();
                        b.finalize();
                        m.define_function(id, &mut ctx).unwrap();
                        Some(id)
                    };
                    let datum = if data {
                        let id = m
                            .declare_data("mask_data", Linkage::Export, false, false)
                            .unwrap();
                        let mut description = cranelift_module::DataDescription::new();
                        description.define(42i64.to_le_bytes().to_vec().into_boxed_slice());
                        description.set_align(8);
                        m.define_data(id, &description).unwrap();
                        Some(id)
                    } else {
                        None
                    };
                    let entry = m.declare_function("caller", Linkage::Local, &sig).unwrap();
                    let mut ctx = m.make_context();
                    ctx.func.signature = sig;
                    let mut fb = FunctionBuilderContext::new();
                    let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
                    let block = b.create_block();
                    b.switch_to_block(block);
                    let value = if let Some(id) = datum {
                        let symbol = m.declare_data_in_func(id, b.func);
                        let address = b.ins().symbol_value(types::I64, symbol);
                        b.ins().load(types::I64, ir::MemFlags::new(), address, 0)
                    } else {
                        let target = m.declare_func_in_func(helper.unwrap(), b.func);
                        let call = b.ins().call(target, &[]);
                        b.inst_results(call)[0]
                    };
                    b.ins().return_(&[value]);
                    b.seal_all_blocks();
                    b.finalize();
                    let before = ctx.func.to_string();
                    let mode = if normalize {
                        DefinitionLinkage::Jit
                    } else {
                        DefinitionLinkage::Object
                    };
                    mode.normalize_references(&mut ctx.func);
                    if !normalize {
                        assert_eq!(before, ctx.func.to_string());
                    }
                    let mut inspect = Context::for_function(ctx.func.clone());
                    inspect
                        .compile(isa.as_ref(), &mut ControlPlane::default())
                        .unwrap();
                    let relocs: Vec<_> = inspect
                        .compiled_code()
                        .unwrap()
                        .buffer
                        .relocs()
                        .iter()
                        .map(|r| r.kind)
                        .collect();
                    if normalize {
                        assert!(relocs.contains(&Reloc::Abs8), "{relocs:?}");
                        assert!(
                            !relocs.contains(&Reloc::X86PCRel4)
                                && !relocs.contains(&Reloc::X86CallPCRel4),
                            "{relocs:?}"
                        );
                    } else {
                        assert!(
                            relocs.contains(&Reloc::X86PCRel4)
                                || relocs.contains(&Reloc::X86CallPCRel4),
                            "{relocs:?}"
                        );
                    }
                    m.define_function(entry, &mut ctx).unwrap();
                    let mut pages = FarPages::new(reverse);
                    let linked = pages.finalize(m);
                    if normalize {
                        linked.unwrap();
                        // SAFETY: the test constructed fn() -> i64 and owns all code/data until it returns.
                        let call: unsafe extern "C" fn() -> i64 =
                            unsafe { std::mem::transmute(pages.function(entry)) };
                        // SAFETY: checked signature and finalized live mappings above.
                        assert_eq!(unsafe { call() }, 42);
                        eprintln!(
                            "normalized local/data reference reverse={reverse} data={data}: {relocs:?}, result=42"
                        );
                    } else {
                        let err = linked.unwrap_err();
                        assert!(err.contains("relative address"), "{err}");
                    }
                }
            }
        }
    }

    #[test]
    fn ordinary_instrumented_batch_and_session_jits_call_their_helpers() {
        let world = world();
        for optimize in [false, true] {
            assert_eq!(
                jit_with_options(&world, "main", optimize)
                    .unwrap()
                    .to_string(),
                "42"
            );
        }
        let mut unchanged = |_: &str, _: &mut ir::Function| Ok(());
        // SAFETY: the no-op hook inserts no memory accesses or addresses.
        let mut instrumented =
            unsafe { InstrumentedJit::compile(&world, "main", &mut unchanged).unwrap() };
        assert_eq!(instrumented.run(), 42);
        let mut batch =
            batch::NativeBatch::compile(&world, &["main"], batch::BatchLimits::default()).unwrap();
        assert_eq!(batch.run("main").unwrap().to_string(), "42");
        assert_eq!(batch.stats().defined_functions, 2);
        for optimize in [false, true] {
            let session =
                session::NativeSession::compile_with_options(&world, "main", &[], optimize)
                    .unwrap();
            let exit = session.fiber().unwrap().start().exited().unwrap();
            assert!(matches!(
                session.decode_exit(&world, &exit).unwrap(),
                session::SessionResult::Returned(crate::runtime::Value::Int(42))
            ));
        }
    }
}

/// `terminator` returns `value` from the graph `f` unchanged: directly, or
/// through blocks that only pass their one parameter on (the join of an `if`
/// or `match` whose arm ends in the value).
fn returns_unchanged(
    f: &crate::ir::FunctionIr,
    terminator: &crate::ir::Terminator,
    value: crate::ir::ValueId,
) -> bool {
    use crate::ir::Terminator;
    let (mut terminator, mut value) = (terminator, value);
    for _ in 0..=f.blocks.len() {
        match terminator {
            Terminator::Return(r) => return *r == value,
            Terminator::Jump { block, args } => {
                let target = &f.blocks[*block];
                if args.as_slice() != [value]
                    || target.params.len() != 1
                    || !target.instructions.is_empty()
                {
                    return false;
                }
                (terminator, value) = (&target.terminator, target.params[0]);
            }
            _ => return false,
        }
    }
    false
}
