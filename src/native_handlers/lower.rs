//! Lowering checked source functions to Cranelift under the handler ABI.
//!
//! Every value is one 64-bit word: integers, `bool` (0 or 1), unit (0),
//! capabilities (handler record pointers) and function values (pointers to
//! closure records `[code, captured words..]`). Signatures, all words:
//!
//! * source function: `(rt, caps.., params..)`, one capability per
//!   operation-carrying effect of its row, in row order;
//! * closure code: `(rt, record, caps.., params..)`, capabilities of the
//!   function type's row;
//! * handled body: `(rt, env, cap)`, its own handler's capability last;
//! * operation clause: `(rt, env, k, state, args_ptr)`;
//! * return clause: `(rt, env, value, state)`.
//!
//! Handled bodies and clauses read the variables and capabilities they use
//! from an environment record the `handle` site builds. After every call
//! that can reach an operation, generated code tests `rt.unwinding` and
//! returns at once when it is set (cancellation of an unresumed
//! continuation, or a run-time fault).
use super::HandlerAbiError;
use super::runtime::{NO_MATCH, RAISE_RESUMED, WORD_BYTES, descriptor};

const CLOSURE_PREFIX: usize = 2; // runtime, closure record
const BODY_ARITY: usize = 3; // runtime, environment, capability
const ARGUMENT_VECTOR_SLOT: usize = 4;
const CLAUSE_ARITY: usize = ARGUMENT_VECTOR_SLOT + 1;
const RETURN_ARITY: usize = 4; // runtime, environment, value, state
const VALUE_SLOT: usize = 2;
const STATE_SLOT: usize = 3;
const ADAPTER_WORDS: usize = 2; // wrapper code and wrapped closure
const LATENT_LABEL_PREFIX: &str = "$latent:";
const HANDLE_ARITY: usize = 2;
const PERFORM_ARITY: usize = 5;
const RESUME_ARITY: usize = 4;
const ALLOC_ARITY: usize = 2;
const FAULT_ARITY: usize = 2;
const RUN_ARITY: usize = 3; // entry, product copier, destination
const COPY_ARITY: usize = 2; // arena value, destination
const ACCESS_ARITY: usize = 3; // runtime, root slot, copy path for writing
const BORROW_WORDS: usize = 2; // accessor code and root slot
const BORROW_ROOT: i32 = WORD_BYTES;
const COPY_RESULT: &str = "$copy_result";
pub(super) const ENUM_WORDS: usize = 2;
const TAG: i32 = 0;
const PAYLOAD: i32 = WORD_BYTES;
const RESULT: &str = "Result";
const ERR: &str = "Err";
const FAILURE: &str = "Fail";
const RUNTIME_ERROR: &str = "RuntimeError";
const ZERO_DIVISOR: &str = "DivisionByZero";
use crate::ast::*;
use crate::check::World;
use crate::layout::{Layout, LayoutKind};
use cranelift_codegen::ir::{self, AbiParam, InstBuilder, MemFlags, condcodes::IntCC, types::I64};
use cranelift_codegen::isa::CallConv;
use cranelift_frontend::{FunctionBuilder, FunctionBuilderContext, Variable};
use cranelift_module::{FuncId, Linkage, Module};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

type Result<T> = std::result::Result<T, HandlerAbiError>;

fn unsupported<T>(what: impl Into<String>) -> Result<T> {
    Err(HandlerAbiError::Unsupported(what.into()))
}
fn invalid<T>(what: impl Into<String>) -> Result<T> {
    Err(HandlerAbiError::Invalid(what.into()))
}

fn field_offset(index: usize) -> Result<i32> {
    i32::try_from(index)
        .ok()
        .and_then(|n| n.checked_mul(WORD_BYTES))
        .ok_or_else(|| HandlerAbiError::Unsupported("record exceeds native displacement".into()))
}

pub(super) fn variant_fields(adt: &Adt, variant: &Variant, args: &[Type]) -> Vec<(String, Type)> {
    let vars = adt
        .generics
        .iter()
        .map(|g| g.name.clone())
        .zip(args.iter().cloned())
        .collect();
    variant
        .fields
        .iter()
        .map(|f| (f.name.clone(), substitute(&f.ty, &vars)))
        .collect()
}

pub(super) fn aggregate_fields(world: &World, ty: &Type) -> Result<Vec<(String, Type)>> {
    match ty {
        Type::Tuple(items) => Ok(items
            .iter()
            .enumerate()
            .map(|(i, t)| (i.to_string(), t.clone()))
            .collect()),
        Type::Named(name, args) => {
            let Some(adt) = world
                .adts
                .get(name)
                .filter(|a| !a.is_enum && a.variants.len() == 1)
            else {
                return unsupported(format!("aggregate type {ty}"));
            };
            Ok(variant_fields(adt, &adt.variants[0], args))
        }
        _ => unsupported(format!("aggregate type {ty}")),
    }
}

// Arena products contain one word per field. Native products inline their
// nested products. Copy leaves using the same offsets as native callers.
fn copy_result(
    b: &mut FunctionBuilder<'_>,
    layout: &Layout,
    record: ir::Value,
    out: ir::Value,
    offset: i32,
) -> Result<()> {
    match &layout.kind {
        LayoutKind::Scalar => {
            b.ins().store(MemFlags::trusted(), record, out, offset);
        }
        LayoutKind::Product(fields) => {
            for (i, field) in fields.iter().enumerate() {
                let value = b
                    .ins()
                    .load(I64, MemFlags::trusted(), record, field_offset(i)?);
                let at = offset.checked_add(field.offset).ok_or_else(|| {
                    HandlerAbiError::Unsupported("result exceeds native displacement".into())
                })?;
                copy_result(b, &field.layout, value, out, at)?;
            }
        }
        LayoutKind::Enum(variants) => {
            let tag = b.ins().load(I64, MemFlags::trusted(), record, TAG);
            let payload = b.ins().load(I64, MemFlags::trusted(), record, PAYLOAD);
            b.ins().store(MemFlags::trusted(), tag, out, offset);
            let done = b.create_block();
            for (i, variant) in variants.iter().enumerate() {
                let arm = b.create_block();
                let next = b.create_block();
                let hit = b.ins().icmp_imm(IntCC::Equal, tag, i as i64);
                b.ins().brif(hit, arm, &[], next, &[]);
                b.switch_to_block(arm);
                b.seal_block(arm);
                for (index, field) in variant.fields.iter().enumerate() {
                    let value =
                        b.ins()
                            .load(I64, MemFlags::trusted(), payload, field_offset(index)?);
                    let at = offset.checked_add(field.offset).ok_or_else(|| {
                        HandlerAbiError::Unsupported("variant exceeds native displacement".into())
                    })?;
                    copy_result(b, &field.layout, value, out, at)?;
                }
                b.ins().jump(done, &[]);
                b.switch_to_block(next);
                b.seal_block(next);
            }
            b.ins().trap(ir::TrapCode::unwrap_user(
                crate::native::UNREACHABLE_TRAP_CODE,
            ));
            b.switch_to_block(done);
            b.seal_block(done);
        }
    }
    Ok(())
}

/// The machine reading of a source type.
#[derive(Clone, Debug, PartialEq)]
pub enum Kind {
    I64,
    U64,
    U32,
    U8,
    Bool,
    Unit,
    Never,
    Function(Type),
    /// A record pointer or a generic argument passed through unchanged.
    Opaque(Type),
}
impl Kind {
    pub fn of(t: &Type) -> Kind {
        match t {
            Type::Named(n, a) if a.is_empty() => match n.as_str() {
                "i64" => Kind::I64,
                "u64" => Kind::U64,
                "u32" => Kind::U32,
                "u8" => Kind::U8,
                "bool" => Kind::Bool,
                "Never" => Kind::Never,
                _ => Kind::Opaque(t.clone()),
            },
            Type::Tuple(ts) if ts.is_empty() => Kind::Unit,
            Type::IntLiteral(_) => Kind::I64,
            Type::Function { .. } => Kind::Function(t.clone()),
            _ => Kind::Opaque(t.clone()),
        }
    }
    fn max(&self) -> Option<u64> {
        match self {
            Kind::U8 => Some(u8::MAX.into()),
            Kind::U32 => Some(u32::MAX.into()),
            _ => None,
        }
    }
    fn integer(&self) -> bool {
        matches!(self, Kind::I64 | Kind::U64 | Kind::U32 | Kind::U8)
    }
}

/// The capability key of an effect instance: label, or name and arguments.
pub fn effect_key(e: &Effect) -> String {
    match source_label(&e.label) {
        Some(label) => format!("label:{label}"),
        None => {
            let args: Vec<String> = e.args.iter().map(ToString::to_string).collect();
            format!("{}[{}]", e.name, args.join(","))
        }
    }
}

/// The label a program wrote, ignoring the checker's internal labels
/// (`$latent:origin:label:Name` keeps its written label). Static slots are
/// looked up separately before resolving ambient evidence by instance.
fn source_label(label: &Option<String>) -> Option<String> {
    let label = label.as_ref()?;
    if let Some(rest) = label.strip_prefix(LATENT_LABEL_PREFIX) {
        return rest
            .split(':')
            .nth(1)
            .filter(|l| !l.is_empty())
            .map(str::to_owned);
    }
    (!label.starts_with('$')).then(|| label.clone())
}

/// The effects of a row that are passed as capabilities, in canonical
/// order (capability-only effects such as `Realtime` have no operations
/// and are erased).
pub fn row(world: &World, effects: &Effects) -> Result<Vec<Effect>> {
    if effects.tail.is_some() {
        return unsupported("row-polymorphic effect rows");
    }
    let mut out = vec![];
    for e in &effects.instances {
        if crate::capability_effects::is_capability_effect(&e.name) {
            continue;
        }
        if !world.effects.contains_key(&e.name) {
            return unsupported(format!("effect {}", e.name));
        }
        out.push(e.clone());
    }
    // A closure's type is inferred where it is built and written where it
    // is called, and the two rows need not list effects in the same order:
    // pass capabilities in a canonical order (by instance, not label).
    out.sort_by_cached_key(|e| {
        let args: Vec<String> = e.args.iter().map(ToString::to_string).collect();
        (e.name.clone(), args, source_label(&e.label))
    });
    // An inferred row can list one instance several times under the
    // checker's internal labels; it is one capability.
    out.dedup_by(|a, b| {
        a.name == b.name
            && a.args.len() == b.args.len()
            && a.args
                .iter()
                .zip(&b.args)
                .all(|(x, y)| x.to_string() == y.to_string())
            && source_label(&a.label) == source_label(&b.label)
    });
    Ok(out)
}

/// A function type's parameters, result and effects.
type FunctionParts<'t> = (&'t [(Pass, Type)], &'t Type, &'t Effects);

fn function_type(t: &Type) -> Option<FunctionParts<'_>> {
    match t {
        Type::Function {
            params,
            result,
            effects,
            ..
        } => Some((params, result, effects)),
        _ => None,
    }
}

/// A function body still to be defined.
enum Pending {
    Access {
        name: String,
        path: Vec<Projection>,
        parent: bool,
    },
    Source(String),
    Adapter(String),
    /// A continuation passed to another function as a one-shot closure.
    Resumption {
        name: String,
        capabilities: usize,
        stateful: bool,
    },
    /// A function value whose type gained effects (`fn() eff [A]` passed
    /// as `fn() eff [A, B]`): receives the wider row and calls the wrapped
    /// record (`record[1]`) with the capabilities of its own row.
    Widen {
        name: String,
        /// For each effect of the inner row, its index in the outer row.
        picks: Vec<usize>,
        outer: usize,
        arity: usize,
    },
    Lambda {
        name: String,
        result: Type,
        params: Vec<(String, Pass, Type)>,
        row: Vec<Effect>,
        captures: Vec<(String, Kind)>,
        body: Expr,
    },
    Body {
        name: String,
        captures: Vec<(String, Kind)>,
        caps: Vec<(String, Effect)>,
        own: Effect,
        slot: String,
        body: Expr,
    },
    Clause {
        name: String,
        captures: Vec<(String, Kind)>,
        caps: Vec<(String, Effect)>,
        /// Operation parameter patterns.
        binds: Vec<(Pattern, Kind, Pass)>,
        state: Option<(Pattern, Kind)>,
        resume: Option<String>,
        body: Expr,
    },
    Ret {
        name: String,
        captures: Vec<(String, Kind)>,
        caps: Vec<(String, Effect)>,
        value: (Pattern, Kind),
        state: Option<(Pattern, Kind)>,
        body: Expr,
    },
}

struct Runtime {
    handle: FuncId,
    perform: FuncId,
    resume: FuncId,
    tail_resume: FuncId,
    alloc: FuncId,
    fault: FuncId,
}

pub struct Lowering<'w, M: Module> {
    world: &'w World,
    pub module: M,
    call_conv: CallConv,
    ctx: cranelift_codegen::Context,
    fctx: FunctionBuilderContext,
    declared: BTreeMap<String, FuncId>,
    pending: VecDeque<Pending>,
    runtime: Runtime,
    fresh: usize,
    /// Bytes of machine code per defined function.
    pub sizes: BTreeMap<String, usize>,
    pub clif: Option<String>,
    emitting_object: bool,
}

impl<'w, M: Module> Lowering<'w, M> {
    pub fn new(world: &'w World, mut module: M) -> Result<Self> {
        let call_conv = module.isa().default_call_conv();
        let sig = |n: usize| {
            let mut s = ir::Signature::new(call_conv);
            s.params.extend((0..n).map(|_| AbiParam::new(I64)));
            s.returns.push(AbiParam::new(I64));
            s
        };
        let mut import = |name: &str, n: usize| {
            module
                .declare_function(name, Linkage::Import, &sig(n))
                .map_err(|e| HandlerAbiError::Invalid(e.to_string()))
        };
        let runtime = Runtime {
            handle: import(super::runtime::HANDLE, HANDLE_ARITY)?,
            perform: import(super::runtime::PERFORM, PERFORM_ARITY)?,
            resume: import(super::runtime::RESUME, RESUME_ARITY)?,
            tail_resume: import(super::runtime::TAIL_RESUME, RESUME_ARITY)?,
            alloc: import(super::runtime::ALLOC, ALLOC_ARITY)?,
            fault: import(super::runtime::FAULT, FAULT_ARITY)?,
        };
        Ok(Self {
            world,
            ctx: module.make_context(),
            module,
            call_conv,
            fctx: FunctionBuilderContext::new(),
            declared: BTreeMap::new(),
            pending: VecDeque::new(),
            runtime,
            fresh: 0,
            sizes: BTreeMap::new(),
            clif: None,
            emitting_object: false,
        })
    }

    fn signature(&self, words: usize) -> ir::Signature {
        let mut s = ir::Signature::new(self.call_conv);
        s.params.extend((0..words).map(|_| AbiParam::new(I64)));
        s.returns.push(AbiParam::new(I64));
        s
    }
    fn declare(&mut self, name: &str, words: usize) -> Result<FuncId> {
        if let Some(id) = self.declared.get(name) {
            return Ok(*id);
        }
        let symbol = if self.emitting_object {
            format!("vesper$handler${name}")
        } else {
            name.to_owned()
        };
        let id = self
            .module
            .declare_function(&symbol, Linkage::Local, &self.signature(words))
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
        self.declared.insert(name.to_owned(), id);
        Ok(id)
    }
    fn fresh(&mut self, what: &str) -> String {
        self.fresh += 1;
        format!("{what}${}", self.fresh)
    }

    fn source(&self, name: &str) -> Result<&'w Function> {
        let f = self
            .world
            .functions
            .get(name)
            .ok_or_else(|| HandlerAbiError::Invalid(format!("unknown function {name}")))?;
        // One machine word per argument, including abstract types. A generic
        // function is queued by source name once; call sites instantiate only
        // its capability requirements and parameter types.
        if f.body.is_none() {
            return unsupported(format!("built-in function {name}"));
        }
        Ok(f)
    }
    /// Declare a source function (queued for definition).
    fn source_function(&mut self, name: &str) -> Result<FuncId> {
        if let Some(id) = self.declared.get(name) {
            return Ok(*id);
        }
        let f = self.source(name)?;
        let words = 1 + row(self.world, &f.effects)?.len() + f.params.len();
        let id = self.declare(name, words)?;
        self.pending.push_back(Pending::Source(name.to_owned()));
        Ok(id)
    }
    /// The closure-code adapter of a source function used as a value.
    fn adapter(&mut self, name: &str) -> Result<FuncId> {
        let key = format!("{name}$value");
        if let Some(id) = self.declared.get(&key) {
            return Ok(*id);
        }
        let f = self.source(name)?;
        self.source_function(name)?;
        let words = CLOSURE_PREFIX + row(self.world, &f.effects)?.len() + f.params.len();
        let id = self.declare(&key, words)?;
        self.pending.push_back(Pending::Adapter(name.to_owned()));
        Ok(id)
    }

    /// The exported C entry creates a fresh runtime for each invocation.
    /// All internal symbols, including recursive calls to the entry, retain
    /// the ordinary (rt, caps.., values..) convention.
    pub fn compile_object(&mut self, entry: &str, emit_clif: bool) -> Result<()> {
        self.emitting_object = true;
        self.clif = emit_clif.then(String::new);
        let (inner, layout) = self.compile(entry)?;
        let copier = if layout.aggregate() {
            let id = self.declare(COPY_RESULT, COPY_ARITY)?;
            self.ctx.func.signature = self.signature(COPY_ARITY);
            self.ctx.func.name = ir::UserFuncName::user(0, id.as_u32());
            let mut b = FunctionBuilder::new(&mut self.ctx.func, &mut self.fctx);
            let block = b.create_block();
            b.append_block_params_for_function_params(block);
            b.switch_to_block(block);
            b.seal_block(block);
            let record = b.block_params(block)[0];
            let out = b.block_params(block)[1];
            copy_result(&mut b, &layout, record, out, 0)?;
            let success = b.ins().iconst(I64, 0);
            b.ins().return_(&[success]);
            b.finalize();
            if let Some(text) = &mut self.clif {
                text.push_str(&self.ctx.func.display().to_string());
            }
            self.module
                .define_function(id, &mut self.ctx)
                .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
            self.module.clear_context(&mut self.ctx);
            Some(id)
        } else {
            None
        };
        let runner = self
            .module
            .declare_function(
                super::runtime::RUN,
                Linkage::Import,
                &self.signature(RUN_ARITY),
            )
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
        let signature = self.signature(usize::from(copier.is_some()));
        let wrapper = self
            .module
            .declare_function(entry, Linkage::Export, &signature)
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
        self.ctx.func.signature = signature;
        self.ctx.func.name = ir::UserFuncName::user(0, wrapper.as_u32());
        let mut b = FunctionBuilder::new(&mut self.ctx.func, &mut self.fctx);
        let block = b.create_block();
        b.append_block_params_for_function_params(block);
        b.switch_to_block(block);
        b.seal_block(block);
        let code = self.module.declare_func_in_func(inner, b.func);
        let run = self.module.declare_func_in_func(runner, b.func);
        let entry_ptr = b.ins().func_addr(I64, code);
        let (copy, dest) = if let Some(id) = copier {
            let copy = self.module.declare_func_in_func(id, b.func);
            (b.ins().func_addr(I64, copy), b.block_params(block)[0])
        } else {
            let null = b.ins().iconst(I64, 0);
            (null, null)
        };
        let call = b.ins().call(run, &[entry_ptr, copy, dest]);
        let word = b.inst_results(call)[0];
        b.ins().return_(&[word]);
        b.finalize();
        if let Some(text) = &mut self.clif {
            text.push_str(&self.ctx.func.display().to_string());
        }
        self.module
            .define_function(wrapper, &mut self.ctx)
            .map_err(|e| HandlerAbiError::Invalid(e.to_string()))?;
        Ok(())
    }

    /// Compile `entry` and everything it reaches.
    pub fn compile(&mut self, entry: &str) -> Result<(FuncId, Layout)> {
        let f = self.source(entry)?;
        if !f.params.is_empty() || !row(self.world, &f.effects)?.is_empty() {
            return unsupported("an entry with parameters or effects");
        }
        if !f.generics.is_empty() {
            return unsupported("an entry with unresolved type parameters");
        }
        let layout = super::validate_result(self.world, &f.result)?;
        let id = self.source_function(entry)?;
        while let Some(p) = self.pending.pop_front() {
            self.define(p)?;
        }
        Ok((id, layout))
    }

    fn define(&mut self, p: Pending) -> Result<()> {
        let world = self.world;
        let (name, words) = match &p {
            Pending::Source(n) => {
                let f = self.source(n)?;
                (
                    n.clone(),
                    1 + row(world, &f.effects)?.len() + f.params.len(),
                )
            }
            Pending::Adapter(n) => {
                let f = self.source(n)?;
                (
                    format!("{n}$value"),
                    CLOSURE_PREFIX + row(world, &f.effects)?.len() + f.params.len(),
                )
            }
            Pending::Lambda {
                name, params, row, ..
            } => (name.clone(), CLOSURE_PREFIX + row.len() + params.len()),
            Pending::Resumption {
                name,
                capabilities,
                stateful,
            } => (
                name.clone(),
                CLOSURE_PREFIX + capabilities + 1 + usize::from(*stateful),
            ),
            Pending::Widen {
                name, outer, arity, ..
            } => (name.clone(), CLOSURE_PREFIX + outer + arity),
            Pending::Body { name, .. } => (name.clone(), BODY_ARITY),
            Pending::Access { name, .. } => (name.clone(), ACCESS_ARITY),
            Pending::Clause { name, .. } => (name.clone(), CLAUSE_ARITY),
            Pending::Ret { name, .. } => (name.clone(), RETURN_ARITY),
        };
        let id = self.declare(&name, words)?;
        self.ctx.func.signature = self.signature(words);
        self.ctx.func.name = ir::UserFuncName::user(0, id.as_u32());
        let mut fctx = std::mem::take(&mut self.fctx);
        let mut func = std::mem::replace(&mut self.ctx.func, ir::Function::new());
        let result = {
            let b = FunctionBuilder::new(&mut func, &mut fctx);
            let mut cx = FnCx::new(self, b);
            match cx.body(p) {
                Ok(v) => {
                    cx.finish(v);
                    Ok(())
                }
                Err(e) => Err(e),
            }
        };
        self.fctx = fctx;
        self.ctx.func = func;
        if let Err(e) = result {
            self.ctx.clear();
            return Err(e);
        }
        if let Some(text) = &mut self.clif {
            text.push_str(&self.ctx.func.display().to_string());
        }
        self.module
            .define_function(id, &mut self.ctx)
            .map_err(|e| HandlerAbiError::Invalid(format!("{name}: {e:?}")))?;
        let size = self
            .ctx
            .compiled_code()
            .map(|c| c.code_buffer().len())
            .unwrap_or(0);
        self.sizes.insert(name, size);
        self.module.clear_context(&mut self.ctx);
        Ok(())
    }
}

#[derive(Clone)]
struct Local {
    name: String,
    var: Variable,
    kind: Kind,
    /// Shared slot for a handled body's enclosing local or an inout
    /// parameter. The caller also reads the slot on an abort.
    cell: Option<(Variable, i32)>,
    borrow: Option<Variable>,
    /// An operation pattern borrows a path into the caller's live slot.
    path: Vec<Projection>,
}

impl Local {
    fn direct_cell(&self) -> Option<(Variable, i32)> {
        self.cell.filter(|_| self.path.is_empty())
    }
}

#[derive(Clone, Copy)]
struct Projection {
    fields: usize,
    index: usize,
}

// Only the final value of a clause (or of a selected arm) may be
// returned directly to the driver. Calls inside its arguments are not tail.
fn mark_tail_calls(e: &Expr, calls: &mut BTreeSet<(usize, usize)>) {
    match &e.kind {
        ExprKind::Block { tail: Some(t), .. } => mark_tail_calls(t, calls),
        ExprKind::If {
            then, otherwise, ..
        } => {
            mark_tail_calls(then, calls);
            if let Some(arm) = otherwise {
                mark_tail_calls(arm, calls);
            }
        }
        ExprKind::Match { arms, .. } => {
            for (_, arm) in arms {
                mark_tail_calls(arm, calls);
            }
        }
        ExprKind::Call { .. } => {
            calls.insert((e.span.start, e.span.end));
        }
        _ => {}
    }
}

#[derive(Clone, Copy)]
struct LoopTargets {
    next: ir::Block,
    done: ir::Block,
    has_result: bool,
}

struct FnCx<'l, 'w, 'f, M: Module> {
    l: &'l mut Lowering<'w, M>,
    b: FunctionBuilder<'f>,
    rt: Variable,
    locals: Vec<Local>,
    /// Capabilities in scope, innermost last: (key, effect, variable).
    caps: Vec<(String, Effect, Variable)>,
    /// The `resume` of the clause being compiled: (name, k, stateful).
    resume: Option<(String, Variable, bool)>,
    tail_calls: BTreeSet<(usize, usize)>,
    current_loop: Option<LoopTargets>,
    local_return: Option<Type>,
    /// Returns 0 at once (unwinding).
    bail: ir::Block,
}

impl<'l, 'w, 'f, M: Module> FnCx<'l, 'w, 'f, M> {
    fn new(l: &'l mut Lowering<'w, M>, mut b: FunctionBuilder<'f>) -> Self {
        let rt = b.declare_var(I64);
        let bail = b.create_block();
        Self {
            l,
            b,
            rt,
            locals: vec![],
            caps: vec![],
            resume: None,
            tail_calls: BTreeSet::new(),
            current_loop: None,
            local_return: None,
            bail,
        }
    }
    fn var(&mut self, value: ir::Value) -> Variable {
        let v = self.b.declare_var(I64);
        self.b.def_var(v, value);
        v
    }
    fn bind(&mut self, name: &str, kind: Kind, value: ir::Value) {
        let var = self.var(value);
        self.locals.push(Local {
            name: name.to_owned(),
            var,
            kind,
            cell: None,
            borrow: None,
            path: Vec::new(),
        });
    }
    fn parameter(&mut self, name: &str, pass: Pass, ty: &Type, word: ir::Value) {
        if pass == Pass::Inout {
            let value = self.load(word, 0);
            let ptr = self.var(word);
            self.bind(name, Kind::of(ty), value);
            self.locals.last_mut().expect("parameter").cell = Some((ptr, 0));
        } else {
            self.bind(name, Kind::of(ty), word);
        }
    }

    /// Assign a local, writing through to its cell if it has one.
    fn assign(&mut self, local: &Local, v: ir::Value) -> Result<()> {
        self.b.def_var(local.var, v);
        if let Some((cells, offset)) = self.local_slot(local, true) {
            let mut parents = Vec::new();
            if !local.path.is_empty() {
                let mut base = self.load(cells, offset);
                for field in &local.path {
                    parents.push((base, *field));
                    base = self.load(base, field_offset(field.index)?);
                }
            }
            let mut updated = v;
            for (old, field) in parents.into_iter().rev() {
                updated = self.replace_field(old, field, updated)?;
            }
            self.store(cells, offset, updated);
        }
        Ok(())
    }
    fn replace_field(
        &mut self,
        old: ir::Value,
        field: Projection,
        value: ir::Value,
    ) -> Result<ir::Value> {
        let new = self.alloc(field.fields);
        for i in 0..field.fields {
            let offset = field_offset(i)?;
            let word = if i == field.index {
                value
            } else {
                self.load(old, offset)
            };
            self.store(new, offset, word);
        }
        Ok(new)
    }
    fn cell_address(&mut self, cell: (Variable, i32)) -> ir::Value {
        let base = self.b.use_var(cell.0);
        self.b.ins().iadd_imm(base, i64::from(cell.1))
    }
    fn local_slot(&mut self, local: &Local, write: bool) -> Option<(ir::Value, i32)> {
        if let Some(borrow) = local.borrow {
            let descriptor = self.b.use_var(borrow);
            return Some((self.access(descriptor, write), 0));
        }
        local.cell.map(|(v, offset)| (self.b.use_var(v), offset))
    }

    fn access(&mut self, descriptor: ir::Value, write: bool) -> ir::Value {
        let code = self.load(descriptor, 0);
        let root = self.load(descriptor, BORROW_ROOT);
        let rt = self.b.use_var(self.rt);
        let mode = self.iconst(i64::from(write));
        let sig = self.b.import_signature(self.l.signature(ACCESS_ARITY));
        let call = self.b.ins().call_indirect(sig, code, &[rt, root, mode]);
        self.b.inst_results(call)[0]
    }
    fn slot(&mut self, value: ir::Value) -> ir::Value {
        let ptr = self.alloc(1);
        self.store(ptr, 0, value);
        ptr
    }
    fn lookup(&self, name: &str) -> Option<&Local> {
        self.locals.iter().rev().find(|l| l.name == name)
    }
    fn cap(&self, key: &str) -> Option<Variable> {
        self.caps
            .iter()
            .rev()
            .find(|(k, _, _)| k == key)
            .map(|(_, _, v)| *v)
    }
    fn ty(&self, e: &Expr) -> Option<&'w Type> {
        self.l.world.types.get(&(e.span.start, e.span.end))
    }
    fn iconst(&mut self, v: i64) -> ir::Value {
        self.b.ins().iconst(I64, v)
    }
    fn call_runtime(&mut self, f: FuncId, args: &[ir::Value]) -> ir::Value {
        let fref = self.l.module.declare_func_in_func(f, self.b.func);
        let call = self.b.ins().call(fref, args);
        self.b.inst_results(call)[0]
    }
    fn func_ref(&mut self, f: FuncId) -> ir::FuncRef {
        let fref = self.l.module.declare_func_in_func(f, self.b.func);
        // JIT definitions are not guaranteed to be within ±2 GiB of each
        // other: use absolute references (as the native backend does).
        if !self.l.emitting_object {
            self.b.func.dfg.ext_funcs[fref].colocated = false;
        }
        fref
    }
    fn func_addr(&mut self, f: FuncId) -> ir::Value {
        let fref = self.func_ref(f);
        self.b.ins().func_addr(I64, fref)
    }
    /// Return at once if `rt.unwinding` is set.
    fn check_unwind(&mut self) {
        let rt = self.b.use_var(self.rt);
        let flag = self.b.ins().load(I64, MemFlags::trusted(), rt, 0);
        let next = self.b.create_block();
        self.b.ins().brif(flag, self.bail, &[], next, &[]);
        self.b.switch_to_block(next);
        self.b.seal_block(next);
    }
    fn alloc(&mut self, words: usize) -> ir::Value {
        let rt = self.b.use_var(self.rt);
        let n = self.iconst(words as i64);
        self.call_runtime(self.l.runtime.alloc, &[rt, n])
    }
    fn store(&mut self, base: ir::Value, offset: i32, v: ir::Value) {
        self.b.ins().store(MemFlags::trusted(), v, base, offset);
    }
    fn load(&mut self, base: ir::Value, offset: i32) -> ir::Value {
        self.b.ins().load(I64, MemFlags::trusted(), base, offset)
    }

    /// Entry block with `n` word parameters; the first is `rt`.
    fn entry(&mut self, n: usize) -> Vec<ir::Value> {
        let block = self.b.create_block();
        for _ in 0..n {
            self.b.append_block_param(block, I64);
        }
        self.b.switch_to_block(block);
        self.b.seal_block(block);
        let params = self.b.block_params(block).to_vec();
        self.b.def_var(self.rt, params[0]);
        params
    }
    fn finish(mut self, value: ir::Value) {
        self.b.ins().return_(&[value]);
        self.b.switch_to_block(self.bail);
        self.b.seal_block(self.bail);
        let zero = self.iconst(0);
        self.b.ins().return_(&[zero]);
        self.b.finalize();
    }
    /// Bind captured variables and capabilities from an environment record.
    fn unpack(
        &mut self,
        env: ir::Value,
        captures: &[(String, Kind)],
        caps: &[(String, Effect)],
        first: i32,
    ) {
        let mut offset = first;
        for (name, kind) in captures {
            let v = self.load(env, offset);
            self.bind(name, kind.clone(), v);
            offset += WORD_BYTES;
        }
        for (key, effect) in caps {
            let v = self.load(env, offset);
            let var = self.var(v);
            self.caps.push((key.clone(), effect.clone(), var));
            offset += WORD_BYTES;
        }
    }
    fn bind_row(&mut self, row: &[Effect], values: &[ir::Value]) {
        for (e, v) in row.iter().zip(values) {
            let var = self.var(*v);
            self.caps.push((effect_key(e), e.clone(), var));
        }
    }

    fn body(&mut self, p: Pending) -> Result<ir::Value> {
        let world = self.l.world;
        let (value, done) = match p {
            Pending::Access { path, parent, .. } => {
                let args = self.entry(ACCESS_ARITY);
                let mut slot = args[1];
                if parent {
                    let code = self.load(slot, 0);
                    let root = self.load(slot, BORROW_ROOT);
                    let sig = self.b.import_signature(self.l.signature(ACCESS_ARITY));
                    let call =
                        self.b
                            .ins()
                            .call_indirect(sig, code, &[args[0], root, args[VALUE_SLOT]]);
                    slot = self.b.inst_results(call)[0];
                }
                // Re-resolve from the current root on every access. When writing,
                // copy each parent before exposing the mutable leaf slot.
                for field in path {
                    let old = self.load(slot, 0);
                    let copy = self.b.create_block();
                    let next = self.b.create_block();
                    self.b.ins().brif(args[VALUE_SLOT], copy, &[], next, &[]);
                    self.b.switch_to_block(copy);
                    self.b.seal_block(copy);
                    let offset = field_offset(field.index)?;
                    let leaf = self.load(old, offset);
                    let new = self.replace_field(old, field, leaf)?;
                    self.store(slot, 0, new);
                    self.b.ins().jump(next, &[]);
                    self.b.switch_to_block(next);
                    self.b.seal_block(next);
                    let current = self.load(slot, 0);
                    slot = self.b.ins().iadd_imm(current, i64::from(offset));
                }
                (slot, ())
            }
            Pending::Source(name) => {
                let f = self.l.source(&name)?;
                self.local_return = Some(f.result.clone());
                let row = row(world, &f.effects)?;
                let params = self.entry(1 + row.len() + f.params.len());
                self.bind_row(&row, &params[1..1 + row.len()]);
                for (index, effect) in f.effects.instances.iter().enumerate() {
                    if let Some(var) = self.cap(&effect_key(effect)) {
                        let slot = crate::check::function_capability(&name, index);
                        self.caps.push((slot, effect.clone(), var));
                    }
                }
                for (p, v) in f.params.iter().zip(&params[1 + row.len()..]) {
                    self.parameter(&p.name, p.pass, &p.ty, *v);
                }
                let body = f.body.as_ref().expect("checked by source()");
                (self.expr(body, Some(&f.result))?, ())
            }
            Pending::Adapter(name) => {
                let f = self.l.source(&name)?;
                let n = row(world, &f.effects)?.len() + f.params.len();
                let params = self.entry(CLOSURE_PREFIX + n);
                let id = self.l.source_function(&name)?;
                let fref = self.func_ref(id);
                let mut args = vec![params[0]];
                args.extend(&params[CLOSURE_PREFIX..]);
                let call = self.b.ins().call(fref, &args);
                let v = self.b.inst_results(call)[0];
                self.check_unwind();
                (v, ())
            }
            Pending::Resumption {
                capabilities,
                stateful,
                ..
            } => {
                let first = CLOSURE_PREFIX + capabilities;
                let params = self.entry(first + 1 + usize::from(stateful));
                let token = self.load(params[1], WORD_BYTES);
                let state = if stateful {
                    params[first + 1]
                } else {
                    self.iconst(0)
                };
                let value = self.call_runtime(
                    self.l.runtime.resume,
                    &[params[0], token, params[first], state],
                );
                self.check_unwind();
                (value, ())
            }
            Pending::Widen {
                picks,
                outer,
                arity,
                ..
            } => {
                let params = self.entry(CLOSURE_PREFIX + outer + arity);
                let inner = self.load(params[1], WORD_BYTES);
                let code = self.load(inner, 0);
                let mut values = vec![params[0], inner];
                values.extend(picks.iter().map(|&i| params[CLOSURE_PREFIX + i]));
                values.extend(&params[CLOSURE_PREFIX + outer..]);
                let sig = self.l.signature(values.len());
                let sig = self.b.import_signature(sig);
                let call = self.b.ins().call_indirect(sig, code, &values);
                (self.b.inst_results(call)[0], ())
            }
            Pending::Lambda {
                result,
                params,
                row,
                captures,
                body,
                ..
            } => {
                let values = self.entry(CLOSURE_PREFIX + row.len() + params.len());
                self.unpack(values[1], &captures, &[], WORD_BYTES);
                self.bind_row(&row, &values[CLOSURE_PREFIX..CLOSURE_PREFIX + row.len()]);
                for ((name, pass, ty), v) in
                    params.iter().zip(&values[CLOSURE_PREFIX + row.len()..])
                {
                    self.parameter(name, *pass, ty, *v);
                }
                self.local_return = Some(result.clone());
                (self.expr(&body, Some(&result))?, ())
            }
            Pending::Body {
                captures,
                caps,
                own,
                slot,
                body,
                ..
            } => {
                let values = self.entry(BODY_ARITY);
                self.unpack(values[1], &captures, &caps, 0);
                // The body shares the enclosing locals (as the evaluator's
                // handled bodies share their slots); clauses get snapshots.
                let cells = self.load(values[1], WORD_BYTES * (captures.len() + caps.len()) as i32);
                let cells = self.var(cells);
                let first = self.locals.len() - captures.len();
                for (i, local) in self.locals[first..].iter_mut().enumerate() {
                    local.cell = Some((cells, WORD_BYTES * i as i32));
                }
                let var = self.var(values[VALUE_SLOT]);
                self.caps.push((slot, own.clone(), var));
                self.caps.push((effect_key(&own), own, var));
                (self.expr(&body, None)?, ())
            }
            Pending::Clause {
                captures,
                caps,
                binds,
                state,
                resume,
                body,
                ..
            } => {
                let values = self.entry(CLAUSE_ARITY);
                self.unpack(values[1], &captures, &caps, 0);
                let k = self.var(values[VALUE_SLOT]);
                for (index, (pat, kind, pass)) in binds.iter().enumerate() {
                    let word = self.load(values[ARGUMENT_VECTOR_SLOT], field_offset(index)?);
                    let value = if *pass == Pass::Sink {
                        word
                    } else {
                        let slot = self.access(word, false);
                        self.load(slot, 0)
                    };
                    let slot = (*pass != Pass::Sink).then(|| self.var(word));
                    self.bind_fields(pat, kind.clone(), value, slot, &mut Vec::new())?;
                }
                if let Some((pat, kind)) = &state {
                    self.bind_pattern(pat, kind.clone(), values[STATE_SLOT])?;
                }
                if let Some(name) = resume {
                    mark_tail_calls(&body, &mut self.tail_calls);
                    self.resume = Some((name, k, state.is_some()));
                }
                (self.expr(&body, None)?, ())
            }
            Pending::Ret {
                captures,
                caps,
                value,
                state,
                body,
                ..
            } => {
                let values = self.entry(RETURN_ARITY);
                self.unpack(values[1], &captures, &caps, 0);
                self.bind_pattern(&value.0, value.1, values[VALUE_SLOT])?;
                if let Some((p, k)) = state {
                    self.bind_pattern(&p, k, values[STATE_SLOT])?;
                }
                (self.expr(&body, None)?, ())
            }
        };
        let () = done;
        Ok(value)
    }
}

impl<'l, 'w, 'f, M: Module> FnCx<'l, 'w, 'f, M> {
    /// Tuples and records use one arena word per field, in declaration
    /// order. Record expressions still evaluate their fields in source order.
    /// Publication is immutable, so a copy crossing a parked continuation
    /// cannot observe a later write through a different binding.
    fn aggregate(&mut self, kind: Kind, fields: &[(String, Expr)]) -> Result<ir::Value> {
        let layout = self.layout(&kind)?;
        if fields.len() != layout.len() {
            return unsupported("record update");
        }
        let ptr = self.alloc(layout.len());
        for (name, expr) in fields {
            let Some(i) = layout.iter().position(|(n, _)| n == name) else {
                return unsupported(format!("unknown field {name}"));
            };
            let value = self.expr(expr, Some(&layout[i].1))?;
            self.store(ptr, field_offset(i)?, value);
        }
        Ok(ptr)
    }

    fn layout(&self, kind: &Kind) -> Result<Vec<(String, Type)>> {
        match kind {
            Kind::Opaque(ty) => aggregate_fields(self.l.world, ty),
            Kind::Unit => Ok(Vec::new()),
            _ => unsupported(format!("projection on {kind:?}")),
        }
    }

    fn enum_value(&mut self, tag: usize, payload: ir::Value) -> ir::Value {
        let value = self.alloc(ENUM_WORDS);
        let tag = self.iconst(tag as i64);
        self.store(value, TAG, tag);
        self.store(value, PAYLOAD, payload);
        value
    }

    fn variant(&self, kind: &Kind, name: &str) -> Result<(usize, Vec<(String, Type)>)> {
        let Kind::Opaque(Type::Named(owner, args)) = kind else {
            return unsupported(format!("variant {name} on {kind:?}"));
        };
        let Some(adt) = self.l.world.adts.get(owner).filter(|a| a.is_enum) else {
            return unsupported(format!("enum {owner}"));
        };
        let short = name.rsplit("::").next().unwrap_or(name);
        let Some((tag, variant)) = adt
            .variants
            .iter()
            .enumerate()
            .find(|(_, v)| v.name == short)
        else {
            return unsupported(format!("variant {name} on {owner}"));
        };
        Ok((tag, variant_fields(adt, variant, args)))
    }

    fn project(&mut self, base: &Expr, field: &str) -> Result<ir::Value> {
        let layout = self.layout(&self.kind(base))?;
        let Some(index) = layout.iter().position(|(n, _)| n == field) else {
            return unsupported(format!("projection of {field}"));
        };
        let ptr = self.expr(base, None)?;
        Ok(self.load(ptr, field_offset(index)?))
    }

    // Records crossing a continuation are immutable snapshots. Rebuild
    // just the path being assigned, sharing the other field values.
    fn assign_place(&mut self, place: &Expr, value: ir::Value) -> Result<()> {
        match &place.kind {
            ExprKind::Name(n) => {
                let Some(local) = self.lookup(n).cloned() else {
                    return unsupported(format!("assignment to captured variable {n}"));
                };
                self.assign(&local, value)
            }
            ExprKind::Field(base, name) => {
                let layout = self.layout(&self.kind(base))?;
                let Some(index) = layout.iter().position(|(n, _)| n == name) else {
                    return unsupported(format!("assignment to field {name}"));
                };
                let old = self.expr(base, None)?;
                let new = self.replace_field(
                    old,
                    Projection {
                        fields: layout.len(),
                        index,
                    },
                    value,
                )?;
                self.assign_place(base, new)
            }
            _ => unsupported("assignment to a non-record place"),
        }
    }

    fn bind_pattern(&mut self, p: &Pattern, kind: Kind, v: ir::Value) -> Result<()> {
        self.bind_fields(p, kind, v, None, &mut Vec::new())
    }
    fn bind_fields(
        &mut self,
        p: &Pattern,
        kind: Kind,
        v: ir::Value,
        slot: Option<Variable>,
        path: &mut Vec<Projection>,
    ) -> Result<()> {
        match &p.kind {
            PatternKind::Bind(name) => {
                self.bind(name, kind, v);
                if let Some(ptr) = slot {
                    let local = self.locals.last_mut().expect("pattern binding");
                    local.borrow = Some(ptr);
                    local.path.clone_from(path);
                }
            }
            PatternKind::Wild => (),
            PatternKind::Tuple(items) => {
                let layout = self.layout(&kind)?;
                if items.len() != layout.len() {
                    return invalid("tuple arity");
                }
                for (index, (pat, (_, ty))) in items.iter().zip(layout).enumerate() {
                    let field = self.load(v, field_offset(index)?);
                    path.push(Projection {
                        fields: items.len(),
                        index,
                    });
                    self.bind_fields(pat, Kind::of(&ty), field, slot, path)?;
                    path.pop();
                }
            }
            PatternKind::Constructor { fields, .. } => {
                let layout = self.layout(&kind)?;
                for (name, pat) in fields {
                    let Some(i) = layout.iter().position(|(n, _)| n == name) else {
                        return unsupported(format!("destructuring field {name}"));
                    };
                    let field = self.load(v, field_offset(i)?);
                    path.push(Projection {
                        fields: layout.len(),
                        index: i,
                    });
                    self.bind_fields(pat, Kind::of(&layout[i].1), field, slot, path)?;
                    path.pop();
                }
            }
            _ => return unsupported("refutable destructuring pattern"),
        }
        Ok(())
    }

    /// The kind of an expression's value.
    fn kind(&self, e: &Expr) -> Kind {
        if let ExprKind::Name(n) = &e.kind
            && let Some(l) = self.lookup(n)
        {
            return l.kind.clone();
        }
        // For a place the checker may record only the final projection.
        // Recover intermediate fields from the instantiated local layout.
        if let ExprKind::Field(base, field) = &e.kind
            && let Kind::Opaque(owner) = self.kind(base)
            && let Some(ty) = self.l.world.field(&owner, std::slice::from_ref(field))
        {
            return Kind::of(&ty);
        }
        self.ty(e).map(Kind::of).unwrap_or(Kind::I64)
    }

    fn expr(&mut self, e: &Expr, expected: Option<&Type>) -> Result<ir::Value> {
        let v = self.raw_expr(e, expected)?;
        // Branches and blocks pass the expected type to their individual
        // result expressions. Adapting again at the join would shift arguments twice.
        match expected {
            Some(to)
                if !matches!(
                    e.kind,
                    ExprKind::Block { .. } | ExprKind::If { .. } | ExprKind::Match { .. }
                ) =>
            {
                self.coerce(e, v, to)
            }
            _ => Ok(v),
        }
    }

    fn raw_expr(&mut self, e: &Expr, expected: Option<&Type>) -> Result<ir::Value> {
        match &e.kind {
            ExprKind::Literal(Literal::Int(n)) => {
                let kind = expected.map(Kind::of).unwrap_or_else(|| self.kind(e));
                if !kind.integer() && !matches!(kind, Kind::Opaque(_)) {
                    return invalid("integer literal of a non-integer type");
                }
                Ok(self.iconst(*n as i64))
            }
            ExprKind::Literal(Literal::Bool(b)) => Ok(self.iconst(i64::from(*b))),
            ExprKind::Literal(_) => unsupported("float and string literals"),
            ExprKind::Tuple(es) if es.is_empty() => Ok(self.iconst(0)),
            ExprKind::Tuple(items) => {
                let ptr = self.alloc(items.len());
                for (index, item) in items.iter().enumerate() {
                    let ty = match expected.or_else(|| self.ty(e)) {
                        Some(Type::Tuple(types)) => types.get(index),
                        _ => None,
                    };
                    let value = self.expr(item, ty)?;
                    self.store(ptr, field_offset(index)?, value);
                }
                Ok(ptr)
            }
            ExprKind::Struct { fields, .. } => self.aggregate(self.kind(e), fields),
            ExprKind::Field(base, name) => self.project(base, name),
            ExprKind::Index(..) => unsupported("indexing"),
            ExprKind::Try(value) => {
                let kind = self.kind(value);
                let Kind::Opaque(Type::Named(name, types)) = &kind else {
                    return unsupported("try on non-result");
                };
                let (RESULT, [_, error_type]) = (name.as_str(), types.as_slice()) else {
                    return unsupported("try on non-result");
                };
                let (err, _) = self.variant(&kind, ERR)?;
                let result = self.expr(value, None)?;
                let tag = self.load(result, TAG);
                let payload = self.load(result, PAYLOAD);
                let field = self.load(payload, 0);
                let failed = self.b.ins().icmp_imm(IntCC::Equal, tag, err as i64);
                self.raise_error_if(failed, error_type, Some(field))?;
                Ok(field)
            }
            ExprKind::Name(n) => {
                if self.lookup(n).is_none()
                    && let Some((resume, token, stateful)) = &self.resume
                    && resume == n
                {
                    return self.resumption_value(e, *token, *stateful);
                }
                self.name(n)
            }
            ExprKind::Block { statements, tail } => {
                self.block(statements, tail.as_deref(), expected)
            }
            ExprKind::Unary(op, x) => self.unary(e, op, x),
            ExprKind::Binary(op, a, b) => self.binary(e, op, a, b),
            ExprKind::Assign(op, place, value) => {
                let v = if op == "=" {
                    match self.kind(place) {
                        Kind::Function(t) => self.expr(value, Some(&t))?,
                        _ => self.expr(value, None)?,
                    }
                } else {
                    let arith = op.trim_end_matches('=');
                    let combined = Expr {
                        kind: ExprKind::Binary(arith.into(), place.clone(), value.clone()),
                        span: e.span.clone(),
                    };
                    self.binary(&combined, arith, place, value)?
                };
                self.assign_place(place, v)?;
                Ok(self.iconst(0))
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let c = self.expr(condition, None)?;
                let (yes, no, join) = (
                    self.b.create_block(),
                    self.b.create_block(),
                    self.b.create_block(),
                );
                self.b.append_block_param(join, I64);
                self.b.ins().brif(c, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                self.b.seal_block(yes);
                let depth = self.locals.len();
                let v = self.expr(then, expected)?;
                self.locals.truncate(depth);
                self.b.ins().jump(join, &[v.into()]);
                self.b.switch_to_block(no);
                self.b.seal_block(no);
                let v = match otherwise {
                    Some(e) => self.expr(e, expected)?,
                    None => self.iconst(0),
                };
                self.locals.truncate(depth);
                self.b.ins().jump(join, &[v.into()]);
                self.b.switch_to_block(join);
                self.b.seal_block(join);
                Ok(self.b.block_params(join)[0])
            }
            ExprKind::Match { value, arms } => self.matches(value, arms, expected),
            ExprKind::Call { callee, args, .. } => self.call(e, callee, args),
            ExprKind::Closure { params, body, .. } => self.closure(e, params, body),
            ExprKind::For { pat, iter, body } => self.range_loop(pat, iter, body),
            ExprKind::Loop(body) => self.loop_expr(body),
            ExprKind::Range { .. } => unsupported("range values"),
            ExprKind::Break(result) => {
                let Some(targets) = self.current_loop else {
                    return unsupported("break across a handler boundary");
                };
                if targets.has_result {
                    let v = match result {
                        Some(e) => self.expr(e, None)?,
                        None => self.iconst(0),
                    };
                    self.b.ins().jump(targets.done, &[v.into()]);
                } else {
                    if result.is_some() {
                        return unsupported("value from a for loop");
                    }
                    self.b.ins().jump(targets.done, &[]);
                }
                Ok(self.unreachable_tail())
            }
            ExprKind::Continue => {
                let Some(targets) = self.current_loop else {
                    return unsupported("continue across a handler boundary");
                };
                self.b.ins().jump(targets.next, &[]);
                Ok(self.unreachable_tail())
            }
            ExprKind::Return(result) => {
                let Some(ty) = self.local_return.clone() else {
                    return unsupported("return across a handler boundary");
                };
                let v = match result {
                    Some(e) => self.expr(e, Some(&ty))?,
                    None => self.iconst(0),
                };
                self.b.ins().return_(&[v]);
                Ok(self.unreachable_tail())
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => self.handle(&e.span, effect, state.as_ref(), body, ret, ops),
        }
    }

    // Keep the expression builder compositional after a terminator. This
    // block has no predecessors and disappears during code generation.
    fn unreachable_tail(&mut self) -> ir::Value {
        let dead = self.b.create_block();
        self.b.switch_to_block(dead);
        self.b.seal_block(dead);
        self.iconst(0)
    }

    fn loop_expr(&mut self, body: &Expr) -> Result<ir::Value> {
        let next = self.b.create_block();
        let done = self.b.create_block();
        self.b.append_block_param(done, I64);
        self.b.ins().jump(next, &[]);
        self.b.switch_to_block(next);
        let outer = self.current_loop.replace(LoopTargets {
            next,
            done,
            has_result: true,
        });
        self.expr(body, None)?;
        self.current_loop = outer;
        self.b.ins().jump(next, &[]);
        self.b.seal_block(next);
        self.b.switch_to_block(done);
        self.b.seal_block(done);
        Ok(self.b.block_params(done)[0])
    }

    // A park preserves the loop induction variable and the resume PC on
    // the fiber, even if the clause has pending work after the resumption.
    fn range_loop(&mut self, pat: &Pattern, iter: &Expr, body: &Expr) -> Result<ir::Value> {
        let ExprKind::Range {
            start,
            end,
            inclusive,
        } = &iter.kind
        else {
            return unsupported("non-range iteration");
        };
        let kind = self.operand_kind(start, end);
        if !kind.integer() {
            return unsupported("non-word range");
        }
        let lo = self.expr(start, None)?;
        let hi = self.expr(end, None)?;
        let header = self.b.create_block();
        let step = self.b.create_block();
        let done = self.b.create_block();
        self.b.append_block_param(header, I64);
        self.b.ins().jump(header, &[lo.into()]);
        self.b.switch_to_block(header);
        let index = self.b.block_params(header)[0];
        let compare = match (kind == Kind::I64, inclusive) {
            (true, true) => IntCC::SignedLessThanOrEqual,
            (true, false) => IntCC::SignedLessThan,
            (false, true) => IntCC::UnsignedLessThanOrEqual,
            (false, false) => IntCC::UnsignedLessThan,
        };
        let more = self.b.ins().icmp(compare, index, hi);
        self.b.ins().brif(more, step, &[], done, &[]);
        self.b.switch_to_block(step);
        self.b.seal_block(step);
        let depth = self.locals.len();
        self.bind_pattern(pat, kind, index)?;
        let advance = self.b.create_block();
        let outer = self.current_loop.replace(LoopTargets {
            next: advance,
            done,
            has_result: false,
        });
        self.expr(body, None)?;
        self.current_loop = outer;
        self.locals.truncate(depth);
        self.b.ins().jump(advance, &[]);
        self.b.switch_to_block(advance);
        self.b.seal_block(advance);
        let next = self.b.ins().iadd_imm(index, 1);
        if *inclusive {
            let last = self.b.ins().icmp(IntCC::Equal, index, hi);
            self.b.ins().brif(last, done, &[], header, &[next.into()]);
        } else {
            self.b.ins().jump(header, &[next.into()]);
        }
        self.b.seal_block(header);
        self.b.switch_to_block(done);
        self.b.seal_block(done);
        Ok(self.iconst(0))
    }

    fn name(&mut self, n: &str) -> Result<ir::Value> {
        if let Some(l) = self.lookup(n).cloned() {
            if let Some((base, offset)) = self.local_slot(&l, false) {
                let mut value = self.load(base, offset);
                for field in l.path {
                    value = self.load(value, field_offset(field.index)?);
                }
                return Ok(value);
            }
            let var = l.var;
            return Ok(self.b.use_var(var));
        }
        if let Some((a, variant)) = self.l.world.constructor(n)
            && a.is_enum
            && variant.fields.is_empty()
        {
            let tag = a
                .variants
                .iter()
                .position(|v| v.name == variant.name)
                .expect("variant");
            let payload = self.alloc(0);
            return Ok(self.enum_value(tag, payload));
        }
        if self.l.world.functions.contains_key(n) {
            // A source function as a value: a closure record with no
            // captures whose code forwards to the function.
            let id = self.l.adapter(n)?;
            let record = self.alloc(1);
            let code = self.func_addr(id);
            self.store(record, 0, code);
            return Ok(record);
        }
        unsupported(format!("name {n}"))
    }

    fn block(
        &mut self,
        statements: &[Statement],
        tail: Option<&Expr>,
        expected: Option<&Type>,
    ) -> Result<ir::Value> {
        let depth = self.locals.len();
        for s in statements {
            match s {
                Statement::Let {
                    pat,
                    ty,
                    value,
                    mutable,
                } => {
                    let declared = (!matches!(ty, Type::Infer)).then_some(ty);
                    let v = self.expr(value, declared)?;
                    let kind = match declared {
                        Some(t) => Kind::of(t),
                        None => self.kind(value),
                    };
                    let first = self.locals.len();
                    self.bind_pattern(pat, kind, v)?;
                    // A clause may read a borrowed argument after the
                    // continuation has written it and its frame has exited.
                    if *mutable {
                        for index in first..self.locals.len() {
                            let value = self.b.use_var(self.locals[index].var);
                            let ptr = self.slot(value);
                            self.locals[index].cell = Some((self.var(ptr), 0));
                        }
                    }
                }
                Statement::Expr(e) => {
                    self.expr(e, None)?;
                }
            }
        }
        let v = match tail {
            Some(e) => self.expr(e, expected)?,
            None => self.iconst(0),
        };
        self.locals.truncate(depth);
        Ok(v)
    }

    fn matches(
        &mut self,
        value: &Expr,
        arms: &[(Pattern, Expr)],
        expected: Option<&Type>,
    ) -> Result<ir::Value> {
        let kind = self.kind(value);
        let v = self.expr(value, None)?;
        let join = self.b.create_block();
        self.b.append_block_param(join, I64);
        for (pat, body) in arms {
            let depth = self.locals.len();
            let next = self.b.create_block();
            match &pat.kind {
                PatternKind::Wild | PatternKind::Bind(_) => {
                    self.bind_pattern(pat, kind.clone(), v)?;
                    let r = self.expr(body, expected)?;
                    self.b.ins().jump(join, &[r.into()]);
                }
                PatternKind::Literal(lit) => {
                    let w = match lit {
                        Literal::Int(n) => *n as i64,
                        Literal::Bool(b) => i64::from(*b),
                        _ => return unsupported("float and string patterns"),
                    };
                    let hit = self.b.ins().icmp_imm(IntCC::Equal, v, w);
                    let yes = self.b.create_block();
                    self.b.ins().brif(hit, yes, &[], next, &[]);
                    self.b.switch_to_block(yes);
                    self.b.seal_block(yes);
                    let r = self.expr(body, expected)?;
                    self.b.ins().jump(join, &[r.into()]);
                }
                PatternKind::Constructor { name, fields, .. } => {
                    let (tag, types) = self.variant(&kind, name)?;
                    let actual = self.load(v, TAG);
                    let hit = self.b.ins().icmp_imm(IntCC::Equal, actual, tag as i64);
                    let yes = self.b.create_block();
                    self.b.ins().brif(hit, yes, &[], next, &[]);
                    self.b.switch_to_block(yes);
                    self.b.seal_block(yes);
                    let payload = self.load(v, PAYLOAD);
                    for (name, pat) in fields {
                        let Some(index) = types.iter().position(|(n, _)| n == name) else {
                            return unsupported(format!("variant field {name}"));
                        };
                        let value = self.load(payload, field_offset(index)?);
                        self.bind_pattern(pat, Kind::of(&types[index].1), value)?;
                    }
                    let r = self.expr(body, expected)?;
                    self.b.ins().jump(join, &[r.into()]);
                }
                _ => return unsupported("refutable pattern"),
            }
            self.locals.truncate(depth);
            self.b.switch_to_block(next);
            self.b.seal_block(next);
        }
        // No arm matched: the checker proved this unreachable.
        let rt = self.b.use_var(self.rt);
        let code = self.iconst(NO_MATCH);
        self.call_runtime(self.l.runtime.fault, &[rt, code]);
        self.b.ins().jump(self.bail, &[]);
        self.b.switch_to_block(join);
        self.b.seal_block(join);
        Ok(self.b.block_params(join)[0])
    }

    fn overflow_checked(&self, e: &Expr) -> bool {
        self.l
            .world
            .overflow_ops
            .contains(&(e.span.start, e.span.end))
    }
    fn partial(&self, e: &Expr) -> bool {
        self.l
            .world
            .partial_ops
            .contains(&(e.span.start, e.span.end))
    }

    /// Branch to a `raise` of `Fail[ArithOverflow]` when `cond` is set.
    fn raise_if(&mut self, cond: ir::Value) -> Result<()> {
        self.raise_error_if(cond, &Type::named(crate::numeric::OVERFLOW_TYPE), None)
    }

    fn raise_error_if(
        &mut self,
        cond: ir::Value,
        ty: &Type,
        error: Option<ir::Value>,
    ) -> Result<()> {
        let key = effect_key(&Effect {
            label: None,
            name: FAILURE.into(),
            args: vec![ty.clone()],
        });
        let Some(cap) = self.cap(&key) else {
            return unsupported(format!("no failure capability for {ty}"));
        };
        let (raise, next) = (self.b.create_block(), self.b.create_block());
        self.b.ins().brif(cond, raise, &[], next, &[]);
        self.b.switch_to_block(raise);
        self.b.seal_block(raise);
        let rt = self.b.use_var(self.rt);
        let cap = self.b.use_var(cap);
        let args = self.alloc(1);
        let error = if let Some(value) = error {
            value
        } else if ty.name() == RUNTIME_ERROR {
            let (tag, _) = self.variant(&Kind::of(ty), ZERO_DIVISOR)?;
            let empty = self.alloc(0);
            self.enum_value(tag, empty)
        } else {
            self.alloc(0)
        };
        self.store(args, 0, error);
        let op = self.iconst(0);
        let one = self.iconst(1);
        self.call_runtime(self.l.runtime.perform, &[rt, cap, op, args, one]);
        // `raise` never returns normally: its clause cannot resume.
        let rt = self.b.use_var(self.rt);
        let code = self.iconst(RAISE_RESUMED);
        let flag = self.b.ins().load(I64, MemFlags::trusted(), rt, 0);
        let fault = self.b.create_block();
        self.b.ins().brif(flag, self.bail, &[], fault, &[]);
        self.b.switch_to_block(fault);
        self.b.seal_block(fault);
        self.call_runtime(self.l.runtime.fault, &[rt, code]);
        self.b.ins().jump(self.bail, &[]);
        self.b.switch_to_block(next);
        self.b.seal_block(next);
        Ok(())
    }

    fn unary(&mut self, e: &Expr, op: &str, x: &Expr) -> Result<ir::Value> {
        let kind = self.kind(x);
        let v = self.expr(x, self.ty(e))?;
        match (op, &kind) {
            ("!", Kind::Bool) => Ok(self.b.ins().bxor_imm(v, 1)),
            ("-", Kind::I64) => {
                if self.overflow_checked(e) {
                    let min = self.b.ins().icmp_imm(IntCC::Equal, v, i64::MIN);
                    self.raise_if(min)?;
                }
                Ok(self.b.ins().ineg(v))
            }
            ("-", k) if k.integer() => {
                // Negating an unsigned value overflows unless it is zero.
                if self.overflow_checked(e) {
                    let nonzero = self.b.ins().icmp_imm(IntCC::NotEqual, v, 0);
                    self.raise_if(nonzero)?;
                }
                Ok(self.iconst(0))
            }
            _ => unsupported(format!("unary {op} on {kind:?}")),
        }
    }

    fn operand_kind(&self, a: &Expr, b: &Expr) -> Kind {
        let ka = self.kind(a);
        if matches!(self.ty(a), Some(Type::IntLiteral(_))) && !matches!(a.kind, ExprKind::Name(_)) {
            let kb = self.kind(b);
            if kb.integer() {
                return kb;
            }
        }
        ka
    }

    fn binary(&mut self, e: &Expr, op: &str, a: &Expr, b: &Expr) -> Result<ir::Value> {
        if op == "&&" || op == "||" {
            let x = self.expr(a, None)?;
            let (rhs, join) = (self.b.create_block(), self.b.create_block());
            self.b.append_block_param(join, I64);
            if op == "&&" {
                self.b.ins().brif(x, rhs, &[], join, &[x.into()]);
            } else {
                self.b.ins().brif(x, join, &[x.into()], rhs, &[]);
            }
            self.b.switch_to_block(rhs);
            self.b.seal_block(rhs);
            let y = self.expr(b, None)?;
            self.b.ins().jump(join, &[y.into()]);
            self.b.switch_to_block(join);
            self.b.seal_block(join);
            return Ok(self.b.block_params(join)[0]);
        }
        let kind = self.operand_kind(a, b);
        let operand_ty = match &kind {
            Kind::I64 => Type::named("i64"),
            Kind::U64 => Type::named("u64"),
            Kind::U32 => Type::named("u32"),
            Kind::U8 => Type::named("u8"),
            Kind::Bool => Type::named("bool"),
            k => return unsupported(format!("operator {op} on {k:?}")),
        };
        let x = self.expr(a, Some(&operand_ty))?;
        let y = self.expr(b, Some(&operand_ty))?;
        let signed = kind == Kind::I64;
        let compare = |cc_signed: IntCC, cc_unsigned: IntCC| {
            if signed { cc_signed } else { cc_unsigned }
        };
        let cc = match op {
            "==" => Some(IntCC::Equal),
            "!=" => Some(IntCC::NotEqual),
            "<" => Some(compare(IntCC::SignedLessThan, IntCC::UnsignedLessThan)),
            "<=" => Some(compare(
                IntCC::SignedLessThanOrEqual,
                IntCC::UnsignedLessThanOrEqual,
            )),
            ">" => Some(compare(
                IntCC::SignedGreaterThan,
                IntCC::UnsignedGreaterThan,
            )),
            ">=" => Some(compare(
                IntCC::SignedGreaterThanOrEqual,
                IntCC::UnsignedGreaterThanOrEqual,
            )),
            _ => None,
        };
        if let Some(cc) = cc {
            let c = self.b.ins().icmp(cc, x, y);
            return Ok(self.b.ins().uextend(I64, c));
        }
        if !kind.integer() {
            return unsupported(format!("operator {op} on {kind:?}"));
        }
        let checked = self.overflow_checked(e);
        let max = kind.max();
        match op {
            "+" | "-" | "*" => {
                let (r, ovf) = match (op, &kind) {
                    ("+", Kind::I64) => self.b.ins().sadd_overflow(x, y),
                    ("-", Kind::I64) => self.b.ins().ssub_overflow(x, y),
                    ("*", Kind::I64) => self.b.ins().smul_overflow(x, y),
                    ("+", _) => self.b.ins().uadd_overflow(x, y),
                    ("-", _) => self.b.ins().usub_overflow(x, y),
                    _ => self.b.ins().umul_overflow(x, y),
                };
                if checked {
                    let mut ovf = self.b.ins().uextend(I64, ovf);
                    if let Some(max) = max {
                        let big = self
                            .b
                            .ins()
                            .icmp_imm(IntCC::UnsignedGreaterThan, r, max as i64);
                        let big = self.b.ins().uextend(I64, big);
                        ovf = self.b.ins().bor(ovf, big);
                    }
                    self.raise_if(ovf)?;
                }
                Ok(r)
            }
            "/" | "%" => {
                if self.partial(e) {
                    let zero = self.b.ins().icmp_imm(IntCC::Equal, y, 0);
                    self.raise_error_if(zero, &Type::named(RUNTIME_ERROR), None)?;
                }
                if signed {
                    // MIN / -1 overflows; MIN % -1 is 0. Keep the hardware
                    // from trapping by dividing by 1 instead.
                    let minus_one = self.b.ins().icmp_imm(IntCC::Equal, y, -1);
                    let min = self.b.ins().icmp_imm(IntCC::Equal, x, i64::MIN);
                    let both = self.b.ins().band(minus_one, min);
                    if op == "/" && checked {
                        let both64 = self.b.ins().uextend(I64, both);
                        self.raise_if(both64)?;
                    }
                    let one = self.iconst(1);
                    let safe = self.b.ins().select(both, one, y);
                    if op == "/" {
                        let q = self.b.ins().sdiv(x, safe);
                        let neg = self.b.ins().ineg(q);
                        Ok(self.b.ins().select(both, neg, q))
                    } else {
                        let r = self.b.ins().srem(x, safe);
                        let zero = self.iconst(0);
                        Ok(self.b.ins().select(both, zero, r))
                    }
                } else if op == "/" {
                    Ok(self.b.ins().udiv(x, y))
                } else {
                    Ok(self.b.ins().urem(x, y))
                }
            }
            _ => unsupported(format!("operator {op}")),
        }
    }

    /// The capabilities a callee with row `row` receives from this scope.
    fn pass_caps(&mut self, row: &[Effect]) -> Result<Vec<ir::Value>> {
        let mut out = vec![];
        for e in row {
            let key = effect_key(e);
            if let Some(slot) = e
                .label
                .as_deref()
                .filter(|l| crate::check::is_scoped_capability(l))
                && let Some(var) = self.cap(slot)
            {
                out.push(self.b.use_var(var));
                continue;
            }
            // A higher-order formal keeps its incoming evidence even under
            // another local handler. At the outer call site an anonymous
            // requirement can also be fulfilled by a labelled instance.
            let Some(var) = self.cap(&key).or_else(|| {
                if source_label(&e.label).is_some() {
                    return None;
                }
                self.caps
                    .iter()
                    .rev()
                    .find(|(_, actual, _)| actual.name == e.name && actual.args == e.args)
                    .map(|(_, _, var)| *var)
            }) else {
                return unsupported(format!("no capability for {key} in scope"));
            };
            out.push(self.b.use_var(var));
        }
        Ok(out)
    }

    fn args<'a>(
        &mut self,
        args: &'a [Arg],
        params: &[(Pass, Type)],
        writes: &mut Vec<(&'a Expr, ir::Value)>,
    ) -> Result<Vec<ir::Value>> {
        let mut out = vec![];
        if args.len() != params.len() {
            return unsupported("argument arity");
        }
        for (i, a) in args.iter().enumerate() {
            let (pass, ty) = &params[i];
            let v = self.expr(&a.expr, Some(ty))?;
            if *pass == Pass::Inout {
                let ptr = match &a.expr.kind {
                    ExprKind::Name(n)
                        if let Some(cell) = self.lookup(n).and_then(Local::direct_cell) =>
                    {
                        self.cell_address(cell)
                    }
                    ExprKind::Name(_) | ExprKind::Field(..) => self.slot(v),
                    _ => return unsupported("non-local inout argument"),
                };
                writes.push((&a.expr, ptr));
                out.push(ptr);
            } else if *pass == Pass::Out {
                return unsupported("out parameters");
            } else {
                out.push(v);
            }
        }
        Ok(out)
    }

    fn read_back(&mut self, writes: Vec<(&Expr, ir::Value)>) -> Result<()> {
        // Rebuild each path from the current root so disjoint writes to
        // sibling fields survive, including on an abort.
        for (place, ptr) in writes {
            let value = self.load(ptr, 0);
            self.assign_place(place, value)?;
        }
        Ok(())
    }

    /// A function value used at a type with a wider effect row (the
    /// checker allows the weakening) is wrapped in a record whose code
    /// passes on only the capabilities the value expects.
    fn coerce(&mut self, e: &Expr, v: ir::Value, to: &Type) -> Result<ir::Value> {
        let world = self.l.world;
        let Some((to_params, _, to_effects)) = function_type(to) else {
            return Ok(v);
        };
        let from = match self.kind(e) {
            Kind::Function(t) => t,
            _ => return Ok(v),
        };
        let Some((_, _, from_effects)) = function_type(&from) else {
            return Ok(v);
        };
        let inner = row(world, from_effects)?;
        let outer = row(world, to_effects)?;
        let instance = |e: &Effect| {
            let args: Vec<String> = e.args.iter().map(ToString::to_string).collect();
            (e.name.clone(), args)
        };
        if inner.iter().map(instance).eq(outer.iter().map(instance)) {
            return Ok(v);
        }
        let mut picks = vec![];
        for e in &inner {
            let at = outer
                .iter()
                .position(|o| instance(o) == instance(e))
                .or_else(|| outer.iter().position(|o| o.name == e.name));
            let Some(at) = at else {
                return invalid(format!(
                    "function value with effect {} not in its type",
                    e.name
                ));
            };
            picks.push(at);
        }
        let arity = to_params.len();
        let key = format!("widen${picks:?}${}${arity}", outer.len());
        let id = match self.l.declared.get(&key) {
            Some(id) => *id,
            None => {
                let id = self.l.declare(&key, CLOSURE_PREFIX + outer.len() + arity)?;
                self.l.pending.push_back(Pending::Widen {
                    name: key,
                    picks,
                    outer: outer.len(),
                    arity,
                });
                id
            }
        };
        let record = self.alloc(ADAPTER_WORDS);
        let code = self.func_addr(id);
        self.store(record, 0, code);
        self.store(record, WORD_BYTES, v);
        Ok(record)
    }

    fn call(&mut self, e: &Expr, callee: &Expr, args: &[Arg]) -> Result<ir::Value> {
        let world = self.l.world;
        if let ExprKind::Field(base, method) = &callee.kind
            && let ExprKind::Name(label) = &base.kind
            && self.lookup(label).is_none()
            && let Some((_, effect, cap)) = self
                .caps
                .iter()
                .rev()
                .find(|(_, effect, _)| effect.label.as_ref() == Some(label))
            && let Some(decl) = world.effects.get(&effect.name)
        {
            return self.perform(decl, method, args, &[], Some(*cap));
        }
        if let ExprKind::Field(base, method) = &callee.kind
            && let Kind::Opaque(owner) = self.kind(base)
        {
            let name = format!("{}::{method}", owner.name());
            if world.functions.contains_key(&name) {
                let target = Expr {
                    kind: ExprKind::Name(name),
                    span: callee.span.clone(),
                };
                let mut actuals = vec![Arg {
                    pass: Pass::In,
                    explicit: false,
                    projections: Vec::new(),
                    expr: *base.clone(),
                }];
                actuals.extend_from_slice(args);
                return self.call(e, &target, &actuals);
            }
        }
        if let ExprKind::Name(n) = &callee.kind
            && self.lookup(n).is_none()
        {
            if let Some((r, k, stateful)) = self.resume.clone()
                && &r == n
            {
                let tail = self.tail_calls.contains(&(e.span.start, e.span.end));
                return self.resume_call(k, stateful, args, tail);
            }
            if let Some(v) = self.builtin(n, args)? {
                return Ok(v);
            }
            if let Some((effect, op)) = n.split_once("::")
                && let Some(decl) = world.effects.get(effect)
            {
                let types = match &e.kind {
                    ExprKind::Call { types, .. } => types.as_slice(),
                    _ => &[],
                };
                return self.perform(decl, op, args, types, None);
            }
            if !world.functions.contains_key(n)
                && world.constructor(n).is_some_and(|(a, _)| a.is_enum)
            {
                let (tag, fields) = self.variant(&self.kind(e), n)?;
                if fields.len() != args.len() {
                    return unsupported("variant arity");
                }
                let payload = self.alloc(fields.len());
                for (index, (arg, (_, ty))) in args.iter().zip(fields).enumerate() {
                    let value = self.expr(&arg.expr, Some(&ty))?;
                    self.store(payload, field_offset(index)?, value);
                }
                return Ok(self.enum_value(tag, payload));
            }
            if world.functions.contains_key(n) {
                let f = self.l.source(n)?;
                let vars = world
                    .calls
                    .get(&(e.span.start, e.span.end))
                    .cloned()
                    .unwrap_or_default();
                // Keep the ABI order of the abstract row, including slots
                // which happen to denote the same instance at this call.
                let mut row = row(world, &f.effects)?;
                for effect in &mut row {
                    for ty in &mut effect.args {
                        *ty = substitute(ty, &vars);
                    }
                }
                let params: Vec<_> = f
                    .params
                    .iter()
                    .map(|p| (p.pass, substitute(&p.ty, &vars)))
                    .collect();
                let mut writes = Vec::new();
                let mut values = vec![self.b.use_var(self.rt)];
                values.extend(self.pass_caps(&row)?);
                values.extend(self.args(args, &params, &mut writes)?);
                let id = self.l.source_function(n)?;
                let fref = self.func_ref(id);
                let call = self.b.ins().call(fref, &values);
                let v = self.b.inst_results(call)[0];
                self.read_back(writes)?;
                if !row.is_empty() {
                    self.check_unwind();
                }
                return Ok(v);
            }
        }
        // A function value: call through its closure record.
        let Some(t) = self
            .ty(callee)
            .cloned()
            .or_else(|| match self.kind(callee) {
                Kind::Function(t) => Some(t),
                _ => None,
            })
        else {
            return unsupported("call outside the scalar handler ABI");
        };
        let Some((params, _, effects)) = function_type(&t) else {
            return unsupported(format!("calling a value of type {t}"));
        };
        let row = row(world, effects)?;
        let mut writes = Vec::new();
        let record = self.expr(callee, None)?;
        let mut values = vec![self.b.use_var(self.rt), record];
        values.extend(self.pass_caps(&row)?);
        values.extend(self.args(args, params, &mut writes)?);
        let code = self.load(record, 0);
        let sig = self.l.signature(values.len());
        let sig = self.b.import_signature(sig);
        let call = self.b.ins().call_indirect(sig, code, &values);
        let v = self.b.inst_results(call)[0];
        self.read_back(writes)?;
        if !row.is_empty() {
            self.check_unwind();
        }
        Ok(v)
    }

    fn builtin(&mut self, n: &str, args: &[Arg]) -> Result<Option<ir::Value>> {
        let Some(op) = crate::numeric::wrapping_intrinsic(n) else {
            return Ok(None);
        };
        if self
            .l
            .world
            .functions
            .get(n)
            .is_some_and(|f| f.body.is_some())
        {
            return Ok(None);
        }
        let [a, b] = args else {
            return invalid(format!("{n} takes two arguments"));
        };
        let kind = self.operand_kind(&a.expr, &b.expr);
        let x = self.expr(&a.expr, None)?;
        let y = self.expr(&b.expr, None)?;
        let r = match op {
            "+" => self.b.ins().iadd(x, y),
            "-" => self.b.ins().isub(x, y),
            _ => self.b.ins().imul(x, y),
        };
        Ok(Some(match kind.max() {
            Some(max) => self.b.ins().band_imm(r, max as i64),
            None => r,
        }))
    }

    // A borrowed operation argument outlives the perform call when the
    // clause keeps working after resume. Keep its root and field path live.
    fn operation_borrow(&mut self, e: &Expr, pass: Pass, ty: &Type) -> Result<ir::Value> {
        let mut base = e;
        let mut path = Vec::new();
        while let ExprKind::Field(owner, name) = &base.kind {
            let fields = self.layout(&self.kind(owner))?;
            let Some(index) = fields.iter().position(|(n, _)| n == name) else {
                return unsupported(format!("borrow of field {name}"));
            };
            path.push(Projection {
                fields: fields.len(),
                index,
            });
            base = owner;
        }
        let mut parent = false;
        let root = if let ExprKind::Name(name) = &base.kind
            && let Some(local) = self.lookup(name).cloned()
            && (local.cell.is_some() || local.borrow.is_some())
            && !matches!(ty, Type::Function { .. })
        {
            path.extend(local.path.iter().rev().copied());
            if let Some(descriptor) = local.borrow {
                if path.is_empty() {
                    return Ok(self.b.use_var(descriptor));
                }
                parent = true;
                self.b.use_var(descriptor)
            } else {
                self.cell_address(local.cell.expect("live cell"))
            }
        } else if pass == Pass::In {
            path.clear();
            let v = self.expr(e, Some(ty))?;
            self.slot(v)
        } else {
            return unsupported("operation requires a live inout place");
        };
        path.reverse();
        let name = self.l.fresh("access");
        let id = self.l.declare(&name, ACCESS_ARITY)?;
        self.l
            .pending
            .push_back(Pending::Access { name, path, parent });
        let descriptor = self.alloc(BORROW_WORDS);
        let code = self.func_addr(id);
        self.store(descriptor, 0, code);
        self.store(descriptor, BORROW_ROOT, root);
        Ok(descriptor)
    }

    fn perform(
        &mut self,
        decl: &EffectDecl,
        op: &str,
        args: &[Arg],
        instance: &[Type],
        labelled: Option<Variable>,
    ) -> Result<ir::Value> {
        let effect = decl.name.as_str();
        let Some(index) = decl.ops.iter().position(|o| o.name == op) else {
            return invalid(format!("unknown operation {effect}::{op}"));
        };
        // As the evaluator does: an operation written with type arguments
        // (`Fail::raise[i64](..)`) goes to the innermost handler of that
        // instance, otherwise to the innermost handler of the effect.
        let same_instance = |e: &Effect| {
            e.name == effect
                && e.args.len() == instance.len()
                && e.args
                    .iter()
                    .zip(instance)
                    .all(|(a, b)| a.to_string() == b.to_string())
        };
        let innermost = |pick: &dyn Fn(&Effect) -> bool| {
            self.caps
                .iter()
                .rev()
                .find(|(_, e, _)| pick(e))
                .map(|(_, _, v)| *v)
        };
        let exact = if instance.is_empty() {
            None
        } else {
            innermost(&same_instance)
        };
        let Some(cap) = labelled
            .or(exact)
            .or_else(|| innermost(&|e: &Effect| e.name == effect))
        else {
            return invalid(format!("no handler for {effect} in scope"));
        };
        let params = &decl.ops[index].params;
        if args.len() != params.len() {
            return unsupported("operation argument arity");
        }
        let mut values = Vec::new();
        for (arg, param) in args.iter().zip(params) {
            values.push(match param.pass {
                Pass::Sink => self.expr(&arg.expr, Some(&param.ty))?,
                Pass::In | Pass::Inout => {
                    self.operation_borrow(&arg.expr, param.pass, &param.ty)?
                }
                Pass::Out => return unsupported("out operation parameter"),
                Pass::Escrow => return unsupported("escrow operation parameter"),
            });
        }
        let buffer = self.alloc(values.len());
        for (i, v) in values.iter().enumerate() {
            self.store(buffer, WORD_BYTES * i as i32, *v);
        }
        let rt = self.b.use_var(self.rt);
        let cap = self.b.use_var(cap);
        let op = self.iconst(index as i64);
        let count = self.iconst(values.len() as i64);
        let v = self.call_runtime(self.l.runtime.perform, &[rt, cap, op, buffer, count]);
        self.check_unwind();
        Ok(v)
    }

    fn resumption_value(
        &mut self,
        expr: &Expr,
        token: Variable,
        stateful: bool,
    ) -> Result<ir::Value> {
        let Some((params, _, effects)) = self.ty(expr).and_then(function_type) else {
            return unsupported("missing continuation signature");
        };
        if params.len() != 1 + usize::from(stateful) {
            return invalid("continuation arity");
        }
        let capabilities = row(self.l.world, effects)?.len();
        let name = format!("$resume_{capabilities}_{stateful}");
        let id = if let Some(id) = self.l.declared.get(&name) {
            *id
        } else {
            let id = self
                .l
                .declare(&name, CLOSURE_PREFIX + capabilities + params.len())?;
            self.l.pending.push_back(Pending::Resumption {
                name,
                capabilities,
                stateful,
            });
            id
        };
        let record = self.alloc(ADAPTER_WORDS);
        let code = self.func_addr(id);
        let token = self.b.use_var(token);
        self.store(record, 0, code);
        self.store(record, WORD_BYTES, token);
        Ok(record)
    }

    fn resume_call(
        &mut self,
        k: Variable,
        stateful: bool,
        args: &[Arg],
        tail: bool,
    ) -> Result<ir::Value> {
        let (value, state) = match (stateful, args) {
            (false, [v]) => (self.expr(&v.expr, None)?, self.iconst(0)),
            (true, [v, s]) => {
                let v = self.expr(&v.expr, None)?;
                (v, self.expr(&s.expr, None)?)
            }
            _ => return invalid("resume with the wrong number of arguments"),
        };
        let rt = self.b.use_var(self.rt);
        let k = self.b.use_var(k);
        let target = if tail {
            self.l.runtime.tail_resume
        } else {
            self.l.runtime.resume
        };
        let v = self.call_runtime(target, &[rt, k, value, state]);
        self.check_unwind();
        Ok(v)
    }

    /// Variables of this scope that `exprs` use, with their kinds.
    fn captures(&self, used: &BTreeSet<String>) -> Result<Vec<(String, Kind)>> {
        let mut out = vec![];
        for name in used {
            if let Some(l) = self.lookup(name) {
                out.push((name.clone(), l.kind.clone()));
            } else if self.resume.as_ref().is_some_and(|(r, _, _)| r == name) {
                return unsupported("a continuation captured by a closure or handler");
            }
        }
        Ok(out)
    }

    fn closure(&mut self, e: &Expr, params: &[Param], body: &Expr) -> Result<ir::Value> {
        let world = self.l.world;
        let Some(t) = self.ty(e).cloned() else {
            return invalid("closure without a type");
        };
        let Some((types, result, effects)) = function_type(&t) else {
            return invalid("closure of a non-function type");
        };
        if types.len() != params.len() {
            return invalid("closure arity differs from its type");
        }
        let row = row(world, effects)?;
        let mut used = crate::check::free_names(body);
        for p in params {
            used.remove(&p.name);
        }
        let captures = self.captures(&used)?;
        let name = self.l.fresh("closure");
        let words = CLOSURE_PREFIX + row.len() + params.len();
        let id = self.l.declare(&name, words)?;
        let record = self.alloc(1 + captures.len());
        let code = self.func_addr(id);
        self.store(record, 0, code);
        for (i, (n, _)) in captures.iter().enumerate() {
            let v = self.name(n)?;
            self.store(record, WORD_BYTES * (i as i32 + 1), v);
        }
        self.l.pending.push_back(Pending::Lambda {
            name,
            result: result.clone(),
            // Unannotated parameters take their type from the closure's.
            params: params
                .iter()
                .zip(types)
                .map(|(p, (_, t))| {
                    let ty = if p.ty == Type::Infer { t } else { &p.ty };
                    (p.name.clone(), p.pass, ty.clone())
                })
                .collect(),
            row,
            captures,
            body: body.clone(),
        });
        Ok(record)
    }

    fn handle(
        &mut self,
        span: &Span,
        effect: &Effect,
        state: Option<&(Pattern, Box<Expr>)>,
        body: &Expr,
        ret: &Clause,
        ops: &[Clause],
    ) -> Result<ir::Value> {
        let world = self.l.world;
        let Some(decl) = world.effects.get(&effect.name) else {
            return unsupported(format!("effect {}", effect.name));
        };
        let generics: BTreeMap<String, Type> = decl
            .generics
            .iter()
            .zip(&effect.args)
            .map(|(g, t)| (g.name.clone(), t.clone()))
            .collect();
        let state_value = match state {
            Some((_, init)) => Some(self.expr(init, None)?),
            None => None,
        };
        let state_kind = state.map(|(_, init)| self.kind(init));
        // Everything the body and clauses read from this scope.
        let mut used = crate::check::free_names(body);
        for c in std::iter::once(ret).chain(ops) {
            let mut names = crate::check::free_names(&c.body);
            for p in &c.pats {
                for b in bound(p) {
                    names.remove(&b);
                }
            }
            used.extend(names);
        }
        let captures = self.captures(&used)?;
        let caps: Vec<(String, Effect)> = {
            let mut seen = BTreeSet::new();
            let mut innermost: Vec<(String, Effect)> = self
                .caps
                .iter()
                .rev()
                .filter(|(k, _, _)| seen.insert(k.clone()))
                .map(|(k, e, _)| (k.clone(), e.clone()))
                .collect();
            innermost.reverse();
            innermost
        };
        // `env` is `[captures.., capabilities.., cells]`: the clauses read
        // the captured values as of installation, the body reads and
        // writes `cells`.
        let env = self.alloc(captures.len() + caps.len() + 1);
        let cells = self.alloc(captures.len());
        let mut offset = 0;
        for (i, (n, _)) in captures.iter().enumerate() {
            let v = self.name(n)?;
            self.store(env, offset, v);
            self.store(cells, WORD_BYTES * i as i32, v);
            offset += WORD_BYTES;
        }
        for (key, _) in &caps {
            let var = self.cap(key).expect("in scope");
            let v = self.b.use_var(var);
            self.store(env, offset, v);
            offset += WORD_BYTES;
        }
        self.store(env, offset, cells);
        // Body.
        let own = effect.clone();
        let body_name = self.l.fresh("handled");
        let body_id = self.l.declare(&body_name, BODY_ARITY)?;
        self.l.pending.push_back(Pending::Body {
            name: body_name,
            slot: crate::check::handler_capability(span),
            captures: captures.clone(),
            caps: caps.clone(),
            own,
            body: body.clone(),
        });
        // Return clause.
        let (value_pat, ret_state) = match (&state, ret.pats.as_slice()) {
            (None, [p]) => (p.clone(), None),
            (Some(_), [p]) => match &p.kind {
                PatternKind::Tuple(ps) if let [value, state] = ps.as_slice() => (
                    value.clone(),
                    Some((state.clone(), state_kind.clone().expect("stateful"))),
                ),
                _ => return unsupported("this return clause pattern"),
            },
            _ => return invalid("return clause with the wrong number of patterns"),
        };
        let ret_name = self.l.fresh("return");
        let ret_id = self.l.declare(&ret_name, RETURN_ARITY)?;
        let body_kind = self.kind(body);
        self.l.pending.push_back(Pending::Ret {
            name: ret_name,
            captures: captures.clone(),
            caps: caps.clone(),
            value: (value_pat, body_kind),
            state: ret_state,
            body: ret.body.clone(),
        });
        // Operation clauses, in declaration order.
        let mut clause_ids = vec![];
        for op in &decl.ops {
            let Some(clause) = ops.iter().find(|c| c.name == op.name) else {
                return invalid(format!("no clause for {}", op.name));
            };
            let arity = op.params.len();
            let stateful = state.is_some();
            let expected = arity + usize::from(stateful) + 1;
            if clause.pats.len() != expected {
                return invalid(format!(
                    "clause {} has the wrong number of patterns",
                    op.name
                ));
            }
            let binds = op
                .params
                .iter()
                .zip(&clause.pats)
                .map(|(p, pat)| (pat.clone(), Kind::of(&substitute(&p.ty, &generics)), p.pass))
                .collect();
            let clause_state = stateful.then(|| {
                (
                    clause.pats[arity].clone(),
                    state_kind.clone().expect("stateful"),
                )
            });
            let resume = match &clause.pats[expected - 1].kind {
                PatternKind::Bind(n) => Some(n.clone()),
                _ => None,
            };
            let name = self.l.fresh(&format!("clause_{}", op.name));
            let id = self.l.declare(&name, CLAUSE_ARITY)?;
            clause_ids.push(id);
            self.l.pending.push_back(Pending::Clause {
                name,
                captures: captures.clone(),
                caps: caps.clone(),
                binds,
                state: clause_state,
                resume,
                body: clause.body.clone(),
            });
        }
        // Descriptor.
        let desc = self.alloc(descriptor::HEADER_WORDS + clause_ids.len());
        let code = self.func_addr(body_id);
        self.store(desc, descriptor::BODY, code);
        self.store(desc, descriptor::ENV, env);
        let code = self.func_addr(ret_id);
        self.store(desc, descriptor::RET, code);
        let stateful = self.iconst(i64::from(state.is_some()));
        self.store(desc, descriptor::STATEFUL, stateful);
        let init = match state_value {
            Some(v) => v,
            None => self.iconst(0),
        };
        self.store(desc, descriptor::STATE, init);
        let count = self.iconst(clause_ids.len() as i64);
        self.store(desc, descriptor::CLAUSES, count);
        for (i, id) in clause_ids.into_iter().enumerate() {
            let code = self.func_addr(id);
            self.store(desc, descriptor::CLAUSE0 + WORD_BYTES * i as i32, code);
        }
        let rt = self.b.use_var(self.rt);
        let v = self.call_runtime(self.l.runtime.handle, &[rt, desc]);
        // Read back what the body assigned to the enclosing locals.
        for (i, (n, _)) in captures.iter().enumerate() {
            let local = self.lookup(n).expect("captured").clone();
            let w = self.load(cells, WORD_BYTES * i as i32);
            self.assign(&local, w)?;
        }
        self.check_unwind();
        Ok(v)
    }
}

fn bound(p: &Pattern) -> Vec<String> {
    match &p.kind {
        PatternKind::Bind(n) => vec![n.clone()],
        PatternKind::Tuple(ps) => ps.iter().flat_map(bound).collect(),
        PatternKind::Constructor { fields, .. } => {
            fields.iter().flat_map(|(_, p)| bound(p)).collect()
        }
        _ => vec![],
    }
}
