//! Explicit, stack-safe CEK evaluator. Effect continuations own their suspended
//! frame segment and can be resumed once. No polling or Rust stack capture.
use crate::{ast::*, check::World};
use std::{
    cell::RefCell,
    collections::{BTreeMap, VecDeque},
    fmt,
    rc::Rc,
    task::Poll,
};
use vesper_fiber_abi::escrow::{EscrowCell, EscrowPool};

#[path = "regions/eval.rs"]
mod regions;
pub mod resource_trace;
#[cfg(test)]
mod resource_trace_acceptance;
#[path = "seq/eval.rs"]
mod seq;
#[path = "tiled/eval.rs"]
mod tiled;
use resource_trace::{
    ResourceConsume, ResourceIdentity, ResourceTraceCompletion, ResourceTraceConfig,
    ResourceTraceEngine, ResourceTraceError, ResourceTraceFailure, ResourceTraceLimits,
    ResourceTraceObserver,
};

type Env = BTreeMap<String, Slot>;

// A place needs the product shape for field writes, but its leaves have no
// value until initialized. Destination arguments pass the Slot itself.
fn out_storage(world: &World, ty: &Type) -> Result<Value, String> {
    if let Type::Tuple(items) = ty {
        return Ok(Value::Tuple(
            items
                .iter()
                .map(|t| out_storage(world, t))
                .collect::<Result<_, _>>()?,
        ));
    }
    if let Some(adt) = world.adts.get(ty.name()) {
        let variant = &adt.variants[0];
        let mut fields = BTreeMap::new();
        for field in &variant.fields {
            let child = world
                .field(ty, std::slice::from_ref(&field.name))
                .ok_or("unknown out field")?;
            fields.insert(field.name.clone(), out_storage(world, &child)?);
        }
        return Ok(Value::Data {
            ty: adt.name.clone(),
            constructor: variant.name.clone(),
            fields,
            resource_identity: None,
        });
    }
    Ok(Value::Tuple(Vec::new()))
}
#[derive(Clone)]
struct Slot {
    cell: Rc<RefCell<Value>>,
    path: Vec<String>,
}
impl Slot {
    fn new(v: Value) -> Self {
        Self {
            cell: Rc::new(RefCell::new(v)),
            path: vec![],
        }
    }
    fn get(&self) -> Result<Value, String> {
        let cell = self
            .cell
            .try_borrow()
            .map_err(|_| "runtime value is mutably borrowed")?;
        slot_get(&cell, &self.path)
    }
    fn set(&self, value: Value) -> Result<(), String> {
        let mut cell = self
            .cell
            .try_borrow_mut()
            .map_err(|_| "runtime value is already borrowed")?;
        slot_set(&mut cell, &self.path, value)
    }
}
/// The path segment of sequence element `i` in a [`Slot`] path: an element
/// view (§13) lent to an `inout` parameter names the element in place.
fn element_segment(i: usize) -> String {
    format!("#{i}")
}
fn element_index(segment: &str) -> Option<usize> {
    segment.strip_prefix('#')?.parse().ok()
}
// Reserve the place tree for destination stores. The evaluator needs
// field names for projections but must not invoke constructors or mint
// resource identities for fields whose initializer has yet to run.
fn destination_storage(world: &World, ty: &Type) -> Result<Value, String> {
    if let Some(adt) = world.adts.get(ty.name())
        && !adt.is_enum
        && let Some(v) = adt.variants.first()
    {
        let mut fields = BTreeMap::new();
        for f in &v.fields {
            let child = world
                .field(ty, std::slice::from_ref(&f.name))
                .ok_or("invalid destination field")?;
            fields.insert(f.name.clone(), destination_storage(world, &child)?);
        }
        Ok(Value::Data {
            ty: adt.name.clone(),
            constructor: v.name.clone(),
            fields,
            resource_identity: None,
        })
    } else {
        // Only Slot::set can reach a vacant leaf. No user value exists yet.
        Ok(Value::Tuple(Vec::new()))
    }
}

fn slot_get(v: &Value, path: &[String]) -> Result<Value, String> {
    let Some((f, rest)) = path.split_first() else {
        return Ok(v.clone());
    };
    match v {
        Value::Data { fields, .. } => slot_get(
            fields
                .get(f)
                .ok_or_else(|| format!("unknown field '{f}'"))?,
            rest,
        ),
        Value::Tuple(v) => slot_get(
            v.get(f.parse::<usize>().map_err(|_| "invalid tuple index")?)
                .ok_or("tuple index out of bounds")?,
            rest,
        ),
        Value::Seq(cell) if element_index(f).is_some() => {
            let items = cell
                .try_borrow()
                .map_err(|_| "sequence is mutably borrowed")?;
            let i = element_index(f).unwrap_or(usize::MAX);
            slot_get(items.get(i).ok_or("element view out of bounds")?, rest)
        }
        _ => Err("field access requires aggregate".into()),
    }
}
fn slot_set(v: &mut Value, path: &[String], value: Value) -> Result<(), String> {
    let Some((f, rest)) = path.split_first() else {
        *v = value;
        return Ok(());
    };
    match v {
        Value::Data { fields, .. } => {
            slot_set(fields.get_mut(f).ok_or("unknown field")?, rest, value)
        }
        Value::Tuple(v) if let Some(view) = crate::check::bounded_out_slice(f, v.len()) => {
            let mut items = v.get_mut(view).ok_or("out slice beyond storage")?;
            let mut path = rest;
            while let Some((part, suffix)) = path.split_first() {
                if let Some(range) = crate::check::bounded_out_slice(part, items.len()) {
                    items = items
                        .get_mut(range)
                        .ok_or("nested out slice beyond storage")?;
                    path = suffix;
                } else {
                    let index = part.parse::<usize>().map_err(|_| "invalid out index")?;
                    return slot_set(
                        items.get_mut(index).ok_or("out index beyond storage")?,
                        suffix,
                        value,
                    );
                }
            }
            let Value::Tuple(values) = value else {
                return Err("out slice needs an array".into());
            };
            if values.len() != items.len() {
                return Err("out slice length mismatch".into());
            }
            for (dst, src) in items.iter_mut().zip(values) {
                *dst = src;
            }
            Ok(())
        }
        Value::Tuple(v) => slot_set(
            v.get_mut(f.parse::<usize>().map_err(|_| "invalid index")?)
                .ok_or("index out of bounds")?,
            rest,
            value,
        ),
        Value::Seq(cell) if element_index(f).is_some() => {
            let cell = cell.clone();
            let mut items = cell
                .try_borrow_mut()
                .map_err(|_| "sequence is already borrowed")?;
            let i = element_index(f).unwrap_or(usize::MAX);
            slot_set(
                items.get_mut(i).ok_or("element view out of bounds")?,
                rest,
                value,
            )
        }
        _ => Err("assignment requires aggregate".into()),
    }
}
#[derive(Clone)]
pub enum Value {
    Int(i64),
    UInt(u64, u32),
    /// A narrow signed integer (`i8`, `i16`, `i32`) and its width.
    SInt(i64, u32),
    /// An `i128` (`signed`) or `u128` value as its bit pattern (SH2 lane 2,
    /// #1174; `crate::numeric::wide`).
    Wide {
        pattern: u128,
        signed: bool,
    },
    Float(f64),
    /// An `f32` (`vesper.float.ieee754/1`).
    Float32(f32),
    Bool(bool),
    String(String),
    Tuple(Vec<Value>),
    Data {
        ty: String,
        constructor: String,
        fields: BTreeMap<String, Value>,
        resource_identity: Option<ResourceIdentity>,
    },
    Function(String),
    Constructor(String),
    Capability(u64),
    EffectOp {
        target: Option<u64>,
        effect: String,
        label: Option<String>,
        op: String,
    },
    Closure(Rc<Closure>),
    Bound(Rc<BoundCallable>),
    Continuation(Rc<RefCell<Option<Continuation>>>),
    TiledSeq(Rc<RefCell<tiled::TiledSeqState>>),
    /// A `ChunkSeq[T]` (§13).
    Seq(seq::SeqCell),
    /// A boxed trait object `Box[dyn Trait]` (§7.3): its value, in a cell a
    /// call through it mutates in place, and its vtable.
    Object {
        value: Rc<RefCell<Value>>,
        vtable: Rc<Value>,
    },
    /// A `Slice[T]` view `[start, start + len)` of a sequence (§13).
    Slice {
        seq: seq::SeqCell,
        start: usize,
        len: usize,
    },
}
#[derive(Clone)]
pub struct Closure {
    params: Vec<Param>,
    body: Expr,
    ir_body: Option<String>,
    env: Env,
}
#[derive(Clone)]
pub struct BoundCallable {
    function: Value,
    evidence: Env,
}
#[derive(Clone)]
pub struct Continuation {
    frames: Vec<Frame>,
    handler: Handler,
    inline: Vec<ReapJob>,
    detached: Vec<(usize, ReapJob)>,
}
impl fmt::Debug for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(self, f)
    }
}
impl fmt::Display for Value {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Int(v) => write!(f, "{v}"),
            Self::UInt(v, _) => write!(f, "{v}"),
            Self::SInt(v, _) => write!(f, "{v}"),
            Self::Wide { pattern, signed } => {
                if *signed {
                    write!(f, "{}", *pattern as i128)
                } else {
                    write!(f, "{pattern}")
                }
            }
            Self::Float(v) => write!(f, "{v}"),
            Self::Float32(v) => write!(f, "{v}"),
            Self::Bool(v) => write!(f, "{v}"),
            Self::String(v) => write!(f, "{v:?}"),
            Self::Tuple(v) => write!(
                f,
                "({})",
                v.iter()
                    .map(ToString::to_string)
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
            Self::Data {
                constructor,
                fields,
                ..
            } => {
                if fields.is_empty() {
                    write!(f, "{constructor}")
                } else if fields.keys().all(|k| k.parse::<usize>().is_ok()) {
                    let mut pairs = fields.iter().collect::<Vec<_>>();
                    pairs.sort_by_key(|(k, _)| k.parse::<usize>().unwrap());
                    write!(
                        f,
                        "{constructor}({})",
                        pairs
                            .iter()
                            .map(|(_, v)| v.to_string())
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                } else {
                    write!(
                        f,
                        "{constructor} {{ {} }}",
                        fields
                            .iter()
                            .map(|(k, v)| format!("{k}: {v}"))
                            .collect::<Vec<_>>()
                            .join(", ")
                    )
                }
            }
            Self::Bound(b) => write!(f, "{}", b.function),
            Self::Capability(_) => write!(f, "<lexical capability>"),
            Self::Function(n) => write!(f, "<fn {n}>"),
            Self::Constructor(n) => write!(f, "<constructor {n}>"),
            Self::EffectOp { effect, op, .. } => write!(f, "<{effect}::{op}>"),
            Self::Closure(_) => write!(f, "<closure>"),
            Self::Continuation(_) => write!(f, "<one-shot continuation>"),
            Self::TiledSeq(seq) => {
                let state = seq.borrow();
                write!(f, "<TiledSeq[{}] len={}>", state.adt, state.rows.len())
            }
            Self::Seq(cell) => write!(f, "<ChunkSeq len={}>", cell.borrow().len()),
            Self::Object { value, .. } => write!(f, "Box({})", value.borrow()),
            Self::Slice { start, len, .. } => write!(f, "<Slice {start}..{}>", start + len),
        }
    }
}
#[derive(Clone)]
struct Handler {
    id: u64,
    effect: Effect,
    state: Option<Value>,
    ret: Clause,
    ops: Vec<Clause>,
    env: Env,
}
#[derive(Clone)]
enum Frame {
    Reap {
        remaining: std::vec::IntoIter<ReapJob>,
        result: Value,
    },
    IrResume {
        state: Box<IrState>,
        dest: crate::ir::ValueId,
        ty: Type,
    },
    Block {
        rest: Vec<Statement>,
        tail: Option<Box<Expr>>,
        env: Env,
        bind: Option<Pattern>,
    },
    Aggregate {
        name: Option<String>,
        done: Vec<(String, Value)>,
        rest: Vec<(String, Expr)>,
        field: String,
        env: Env,
        site: Span,
    },
    Coerce(Type, Env),
    /// The operator, whether it flushes subnormals (ConstDenorm code), and
    /// the evidence environment.
    Unary(String, FloatMode, Env),
    BinaryLeft {
        op: InfixOperator,
        flush: FloatMode,
        right: Expr,
        env: Env,
    },
    BinaryRight {
        op: InfixOperator,
        flush: FloatMode,
        left: Value,
        evidence: Env,
    },
    Assign {
        slot: Slot,
        op: InfixOperator,
        flush: FloatMode,
        evidence: Env,
    },
    Field(String),
    IndexBase {
        index: Expr,
        env: Env,
    },
    IndexValue(Value),
    If {
        then: Expr,
        otherwise: Option<Expr>,
        env: Env,
    },
    Match {
        arms: Vec<(Pattern, Expr)>,
        env: Env,
        borrowed: bool,
    },
    MatchGuard {
        original: Value,
        next: std::vec::IntoIter<(Pattern, Expr)>,
        checked_arm: Span,
        pattern: Pattern,
        body: Expr,
        env: Env,
        borrowed: bool,
        local: Env,
    },
    Callee {
        args: Vec<Arg>,
        env: Env,
    },
    Arguments {
        callee: Value,
        done: Vec<Value>,
        refs: Vec<Option<Slot>>,
        rest: Vec<Arg>,
        env: Env,
        current: Option<Slot>,
    },
    Handler(Handler),
    HandleState {
        static_label: String,
        effect: Effect,
        body: Expr,
        ret: Clause,
        ops: Vec<Clause>,
        env: Env,
    },
    Try(Option<u64>),
}
#[derive(Clone)]
struct IrState {
    escrow: Option<usize>,
    function: String,
    block: usize,
    ip: usize,
    values: BTreeMap<crate::ir::ValueId, Value>,
    env: Env,
}

// Each live evaluator activation is a single fiber. The interpreter keeps
// typed Vesper slots as the cell's state instead of serializing host values
// (which can include a shared sequence) into native memory.
type ReapBatch = VecDeque<ReapJob>;
struct WorkerSlot {
    bytes: u64,
    pool: EscrowPool<ReapBatch>,
    active: Option<Box<EscrowCell<ReapBatch>>>,
}

#[derive(Default)]
struct ReapWorker {
    slots: Vec<WorkerSlot>,
    pending: VecDeque<usize>,
}

impl ReapWorker {
    fn enter(&mut self, frame: &crate::ir::FissionFrame) -> Result<usize, String> {
        let count = frame
            .pads
            .values()
            .map(|p| p.steps.len())
            .max()
            .unwrap_or_default();
        for (index, slot) in self.slots.iter_mut().enumerate() {
            if slot.bytes == frame.bytes
                && let Some(mut cell) = slot.pool.acquire()
            {
                cell.state.reserve(count);
                slot.active = Some(cell);
                return Ok(index);
            }
        }
        let index = self.slots.len();
        let limit = usize::try_from(frame.bytes)
            .map_err(|_| "escrow footprint exceeds host address space")?;
        let mut pool = frame
            .admit(1, limit, || VecDeque::with_capacity(count))
            .ok_or("invalid escrow subframe size")?;
        let active = pool.acquire();
        self.slots.push(WorkerSlot {
            bytes: frame.bytes,
            pool,
            active,
        });
        self.pending.reserve(self.slots.len() - self.pending.len());
        Ok(index)
    }

    fn leave(&mut self, index: usize) {
        let slot = &mut self.slots[index];
        let cell = slot
            .active
            .take()
            .expect("one live escrow lease per activation");
        if cell.state.is_empty() {
            slot.pool.claim(cell);
        } else {
            slot.pool.detach(cell, |cell| {
                if cell.state.is_empty() {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            });
            self.pending.push_back(index);
        }
    }

    // Called only when the CEK stack is empty. If an external operation
    // suspends, its cell stays queued until that operation has returned.
    fn next(&mut self) -> Option<ReapJob> {
        while let Some(&index) = self.pending.front() {
            let pool = &mut self.slots[index].pool;
            if let Some(job) = pool.pending_state()?.pop_front() {
                return Some(job);
            }
            assert_eq!(pool.poll_one(), Some(Poll::Ready(())));
            self.pending.pop_front();
        }
        None
    }
}
/// The evaluator retains only the ticket, the declared places and the
/// capability evidence needed to run its body. No suspended CPU frames.
#[derive(Clone)]
struct ReapJob {
    function: String,
    args: Vec<Value>,
    refs: Vec<Option<Slot>>,
    evidence: Env,
}

impl ReapJob {
    fn capture(step: &crate::check::fission::ReapStep, env: &Env) -> Result<Self, String> {
        let ticket = env
            .get(&step.ticket)
            .ok_or("missing live reap ticket")?
            .get()?;
        let mut args = vec![ticket];
        let mut refs = vec![None];
        for p in &step.arguments {
            let mut slot = env.get(&p.root).ok_or("missing reaper place")?.clone();
            slot.path.extend(p.path.iter().cloned());
            if let Some((lo, hi)) = slot
                .path
                .last()
                .and_then(|s| crate::check::fission::interval(s))
            {
                slot.path.pop();
                let Value::Seq(seq) = slot.get()? else {
                    return Err("expected sequence in escrow".into());
                };
                let start = usize::try_from(lo).map_err(|_| "escrow offset overflow")?;
                let end = usize::try_from(hi).map_err(|_| "escrow end overflow")?;
                if start > end || end > seq.borrow().len() {
                    return Err("invalid escrow interval".into());
                }
                slot = Slot::new(Value::Slice {
                    seq,
                    start,
                    len: end - start,
                });
            }
            args.push(slot.get()?);
            refs.push(Some(slot));
        }
        Ok(Self {
            function: step.function.clone(),
            args,
            refs,
            evidence: evidence_environment(env),
        })
    }
}
enum Control {
    Ir(Box<IrState>),
    Eval(Expr, Env),
    Return(Value),
    External(ExternalRequest),
}
pub struct ExternalRequest {
    pub effect: Effect,
    pub operation: String,
    pub arguments: Vec<Value>,
    references: Vec<Option<Slot>>,
}
enum Outcome {
    Complete(Value),
    Suspended(ExternalRequest),
}
pub enum Execution<'a> {
    Complete(Value),
    Suspended(Suspension<'a>),
}
/// The whole machine moves into this non-Clone token. Resuming consumes it.
pub struct Suspension<'a> {
    machine: Runtime<'a>,
    request: ExternalRequest,
}
impl<'a> Suspension<'a> {
    pub fn request(&self) -> &ExternalRequest {
        &self.request
    }
    pub fn resume(self, value: Value) -> Result<Execution<'a>, String> {
        let declaration = &self.machine.world.effects[&self.request.effect.name];
        let operation = declaration
            .ops
            .iter()
            .find(|f| f.name == self.request.operation)
            .ok_or("unknown external operation")?;
        let substitutions = declaration
            .generics
            .iter()
            .zip(&self.request.effect.args)
            .map(|(g, t)| (g.name.clone(), t.clone()))
            .collect();
        let value = coerce_value(value, &substitute(&operation.result, &substitutions));
        self.machine.continue_external(Control::Return(value))
    }
    /// The host implementation may update an inout argument before resuming.
    /// Host implementations must uphold the operation's declared value types.
    pub fn write_argument(&mut self, index: usize, value: Value) -> Result<(), String> {
        let operation = self.machine.world.effects[&self.request.effect.name]
            .ops
            .iter()
            .find(|f| f.name == self.request.operation)
            .ok_or("unknown external operation")?;
        if operation
            .params
            .get(index)
            .is_none_or(|p| p.pass != Pass::Inout)
        {
            return Err("external argument is not mutable".into());
        }
        self.request
            .references
            .get(index)
            .and_then(Option::as_ref)
            .ok_or("external mutable argument lacks a place")?
            .set(value)
    }
}
pub struct Runtime<'a> {
    reaper: Option<Box<ReapWorker>>,
    world: &'a World,
    stack: Vec<Frame>,
    program: crate::ir::Program,
    next_capability: u64,
    pub fuel: u64,
    pub optimize: bool,
    optimized: bool,
    external: BTreeMap<u64, Effect>,
    /// The checked call site of the function being invoked, used to
    /// instantiate generic effect arguments for typed instance selection.
    call_site: Option<(usize, usize)>,
    resource_trace: Option<Box<ResourceTraceEngine>>,
    resource_fuel_exhausted: bool,
    /// Spans of `eff [ConstDenorm]` code, whose float operations flush
    /// subnormal operands and results to zero.
    /// Shared: `Suspension` moves the whole machine by value, so this stays
    /// one pointer wide.
    denorm: std::sync::Arc<Vec<Span>>,
    /// The program has an `eff [DetFloat]` function, so NaN results of
    /// canonicalising float operations are the canonical NaN, as in the
    /// native backend (`vesper.float.ieee754/1`).
    canonical_nans: bool,
    /// Open source region blocks (`region r { ... }`, design §15).
    regions: Box<crate::regions::store::Regions<Value>>,
}
impl<'a> Runtime<'a> {
    /// The float environment of the operation at `span`.
    fn float_mode(&self, span: &Span) -> FloatMode {
        FloatMode {
            flush: crate::capability_effects::flushes_subnormals(&self.denorm, span),
            canonical: self.canonical_nans,
        }
    }
    pub fn new(world: &'a World) -> Self {
        Self {
            reaper: None,
            world,
            stack: vec![],
            #[cfg(not(target_arch = "wasm32"))]
            program: crate::ffi_lowering::drops::lower_world(world),
            #[cfg(target_arch = "wasm32")]
            program: crate::ir::lower_world(world),
            next_capability: 1,
            fuel: 10_000_000,
            optimize: true,
            optimized: false,
            external: BTreeMap::new(),
            call_site: None,
            resource_trace: None,
            resource_fuel_exhausted: false,
            denorm: std::sync::Arc::new(crate::capability_effects::const_denorm_spans(world)),
            canonical_nans: crate::source_analysis::needs_nan_canonicalization(world),
            regions: Default::default(),
        }
    }
    /// Observe selected empty linear data carriers without changing evaluation
    /// or optimizer selection. Every public run starts a new observation epoch.
    pub fn observe_resources(
        &mut self,
        config: ResourceTraceConfig,
    ) -> Result<ResourceTraceObserver, ResourceTraceError> {
        if self.resource_trace.is_some() {
            return Err(ResourceTraceError::new(
                ResourceTraceFailure::Reconfigured,
                None,
            ));
        }
        config.validate_world(self.world)?;
        let engine = ResourceTraceEngine::new(config)?;
        let observer = engine.observer();
        self.resource_trace = Some(Box::new(engine));
        Ok(observer)
    }
    /// Active lexical handler effect names currently installed on the runtime stack.
    pub fn active_effects(&self) -> Vec<String> {
        self.stack
            .iter()
            .filter_map(|frame| match frame {
                Frame::Handler(handler) => Some(handler.effect.name.clone()),
                _ => None,
            })
            .collect()
    }
    fn construct_data(
        &mut self,
        ty: String,
        constructor: String,
        fields: BTreeMap<String, Value>,
        site: Option<Span>,
    ) -> Result<Value, String> {
        let resource_identity = if let Some(trace) = &mut self.resource_trace {
            if trace.is_selected(&ty) {
                let site = site.ok_or_else(|| {
                    trace
                        .fail(ResourceTraceFailure::MissingSite, None)
                        .to_string()
                })?;
                trace
                    .mint(&ty, &constructor, fields.len(), site)
                    .map_err(|e| e.to_string())?
            } else {
                None
            }
        } else {
            None
        };
        Ok(Value::Data {
            ty,
            constructor,
            fields,
            resource_identity,
        })
    }
    fn match_arm(
        &mut self,
        original: Value,
        mut arms: std::vec::IntoIter<(Pattern, Expr)>,
        env: Env,
        borrowed: bool,
    ) -> Result<Control, String> {
        while let Some((pattern, arm)) = arms.next() {
            let mut local = env.clone();
            if let Some((condition, body)) = arm.match_guard() {
                if !bind_pattern(&pattern, &original, &mut local) {
                    continue;
                }
                let condition = condition.clone();
                self.stack.push(Frame::MatchGuard {
                    original,
                    next: arms,
                    checked_arm: arm.span.clone(),
                    pattern,
                    body: body.clone(),
                    env,
                    borrowed,
                    local: local.clone(),
                });
                return Ok(Control::Eval(condition, local));
            }
            let matched = if borrowed {
                bind_pattern(&pattern, &original, &mut local)
            } else {
                self.bind_owned_pattern(&pattern, &original, &mut local)?
            };
            if matched {
                return Ok(Control::Eval(arm, local));
            }
        }
        Err("non-exhaustive match at runtime".into())
    }

    fn bind_owned_pattern(
        &mut self,
        pattern: &Pattern,
        value: &Value,
        env: &mut Env,
    ) -> Result<bool, String> {
        // Existing matching may tentatively bind a prefix. Stage those bindings
        // locally: no terminal event or caller binding commits on a failed match.
        let mut bindings = Env::new();
        if !bind_pattern(pattern, value, &mut bindings) {
            return Ok(false);
        }
        self.consume_owned_patterns(&[(pattern, value)])?;
        env.extend(bindings);
        Ok(true)
    }
    fn consume_owned_patterns(&mut self, roots: &[(&Pattern, &Value)]) -> Result<(), String> {
        if let Some(trace) = &mut self.resource_trace {
            let best_effort = trace.is_best_effort();
            let limits = trace.limits();
            let mut pending = Vec::new();
            if !roots.is_empty() && limits.max_value_depth == 0 {
                if best_effort {
                    trace.mark_truncated();
                    return Ok(());
                }
                return Err(trace
                    .fail(ResourceTraceFailure::ValueDepthLimit, None)
                    .to_string());
            }
            for &(pattern, value) in roots.iter().rev() {
                if let Err(reason) = trace_push(
                    &mut pending,
                    (pattern, value, 1usize),
                    limits.max_value_nodes,
                ) {
                    if best_effort {
                        trace.mark_truncated();
                        return Ok(());
                    }
                    return Err(trace.fail(reason, Some(pattern.span.clone())).to_string());
                }
            }
            let mut consumes = Vec::new();
            let mut nodes = 0usize;
            while let Some((pattern, value, depth)) = pending.pop() {
                let pattern = if let Some(choices) = pattern.alternatives() {
                    let Some((_, selected)) = choices
                        .iter()
                        .find(|(_, candidate)| bind_pattern(candidate, value, &mut Env::new()))
                    else {
                        continue;
                    };
                    selected
                } else {
                    pattern
                };
                let Some(next_nodes) = nodes.checked_add(1) else {
                    if best_effort {
                        trace.mark_truncated();
                        break;
                    }
                    return Err(trace
                        .fail(
                            ResourceTraceFailure::ValueNodeLimit,
                            Some(pattern.span.clone()),
                        )
                        .to_string());
                };
                nodes = next_nodes;
                if nodes > limits.max_value_nodes {
                    if best_effort {
                        trace.mark_truncated();
                        break;
                    }
                    return Err(trace
                        .fail(
                            ResourceTraceFailure::ValueNodeLimit,
                            Some(pattern.span.clone()),
                        )
                        .to_string());
                }
                if depth > limits.max_value_depth {
                    if best_effort {
                        trace.mark_truncated();
                        break;
                    }
                    return Err(trace
                        .fail(
                            ResourceTraceFailure::ValueDepthLimit,
                            Some(pattern.span.clone()),
                        )
                        .to_string());
                }
                match (&pattern.kind, value) {
                    (PatternKind::Tuple(patterns), Value::Tuple(values)) => {
                        let next_depth = match trace_child_depth(
                            limits,
                            nodes,
                            pending.len(),
                            patterns.len(),
                            depth,
                        ) {
                            Ok(d) => d,
                            Err(reason) => {
                                if best_effort {
                                    trace.mark_truncated();
                                    break;
                                }
                                return Err(trace
                                    .fail(reason, Some(pattern.span.clone()))
                                    .to_string());
                            }
                        };
                        let mut overflowed = false;
                        for (p, v) in patterns.iter().zip(values).rev() {
                            if let Err(reason) =
                                trace_push(&mut pending, (p, v, next_depth), limits.max_value_nodes)
                            {
                                if best_effort {
                                    trace.mark_truncated();
                                    overflowed = true;
                                    break;
                                }
                                return Err(trace.fail(reason, Some(p.span.clone())).to_string());
                            }
                        }
                        if overflowed {
                            break;
                        }
                    }
                    (
                        PatternKind::Constructor {
                            name,
                            fields: patterns,
                            ..
                        },
                        Value::Data {
                            ty,
                            constructor,
                            fields,
                            resource_identity,
                        },
                    ) => {
                        let expected = self
                            .world
                            .constructor(name)
                            .map(|(adt, _)| adt.name.as_str());
                        if (trace.is_selected(ty)
                            || expected.is_some_and(|ty| trace.is_selected(ty)))
                            && expected != Some(ty.as_str())
                        {
                            return Err(trace
                                .fail(ResourceTraceFailure::WrongKind, Some(pattern.span.clone()))
                                .to_string());
                        }
                        if trace.is_selected(ty) {
                            if consumes.len() >= limits.max_events {
                                if best_effort {
                                    trace.mark_truncated();
                                    break;
                                }
                                return Err(trace
                                    .fail(
                                        ResourceTraceFailure::EventLimit,
                                        Some(pattern.span.clone()),
                                    )
                                    .to_string());
                            }
                            if let Err(reason) = trace_push(
                                &mut consumes,
                                ResourceConsume {
                                    ty,
                                    constructor,
                                    field_count: fields.len(),
                                    identity: *resource_identity,
                                    site: pattern.span.clone(),
                                },
                                limits.max_events,
                            ) {
                                if best_effort {
                                    trace.mark_truncated();
                                    break;
                                }
                                return Err(trace
                                    .fail(reason, Some(pattern.span.clone()))
                                    .to_string());
                            }
                        } else {
                            let next_depth = match trace_child_depth(
                                limits,
                                nodes,
                                pending.len(),
                                patterns.len(),
                                depth,
                            ) {
                                Ok(d) => d,
                                Err(reason) => {
                                    if best_effort {
                                        trace.mark_truncated();
                                        break;
                                    }
                                    return Err(trace
                                        .fail(reason, Some(pattern.span.clone()))
                                        .to_string());
                                }
                            };
                            let mut overflowed = false;
                            for (name, p) in patterns.iter().rev() {
                                let v = fields.get(name).ok_or_else(|| {
                                    trace
                                        .fail(
                                            ResourceTraceFailure::MalformedCarrier,
                                            Some(p.span.clone()),
                                        )
                                        .to_string()
                                })?;
                                if let Err(reason) = trace_push(
                                    &mut pending,
                                    (p, v, next_depth),
                                    limits.max_value_nodes,
                                ) {
                                    if best_effort {
                                        trace.mark_truncated();
                                        overflowed = true;
                                        break;
                                    }
                                    return Err(trace
                                        .fail(reason, Some(p.span.clone()))
                                        .to_string());
                                }
                            }
                            if overflowed {
                                break;
                            }
                        }
                    }
                    _ => {}
                }
            }
            trace.consume_batch(&consumes).map_err(|e| e.to_string())?;
        }
        Ok(())
    }
    // A deliberately closed public boundary profile. Borrow actual checked
    // field types and actual values; no substitution, type cloning, or carrier
    // coercion can repair malformed host inputs or outputs.
    fn validate_resource_boundary(
        &mut self,
        entry: &str,
        values: &[Value],
        result: bool,
    ) -> Result<(), String> {
        let Some(trace) = &mut self.resource_trace else {
            return Ok(());
        };
        if trace.is_best_effort() {
            return Ok(());
        }
        let function = self.world.functions.get(entry).ok_or_else(|| {
            trace
                .fail(ResourceTraceFailure::UnsupportedValue, None)
                .to_string()
        })?;
        if !function.generics.is_empty()
            || values.len() != if result { 1 } else { function.params.len() }
        {
            return Err(trace
                .fail(ResourceTraceFailure::UnsupportedValue, None)
                .to_string());
        }
        let limits = trace.limits();
        let mut pending = Vec::new();
        if !values.is_empty() && limits.max_value_depth == 0 {
            return Err(trace
                .fail(ResourceTraceFailure::ValueDepthLimit, None)
                .to_string());
        }
        if result {
            let ty = self
                .world
                .function_results
                .get(entry)
                .unwrap_or(&function.result);
            trace_push(
                &mut pending,
                (ty, &values[0], 1usize),
                limits.max_value_nodes,
            )
            .map_err(|reason| trace.fail(reason, None).to_string())?;
        } else {
            for (param, value) in function.params.iter().zip(values).rev() {
                trace_push(
                    &mut pending,
                    (&param.ty, value, 1usize),
                    limits.max_value_nodes,
                )
                .map_err(|reason| trace.fail(reason, None).to_string())?;
            }
        }
        let mut nodes = 0usize;
        while let Some((ty, value, depth)) = pending.pop() {
            nodes = nodes.checked_add(1).ok_or_else(|| {
                trace
                    .fail(ResourceTraceFailure::ValueNodeLimit, None)
                    .to_string()
            })?;
            if nodes > limits.max_value_nodes {
                return Err(trace
                    .fail(ResourceTraceFailure::ValueNodeLimit, None)
                    .to_string());
            }
            if depth > limits.max_value_depth {
                return Err(trace
                    .fail(ResourceTraceFailure::ValueDepthLimit, None)
                    .to_string());
            }
            match ty {
                Type::Tuple(types) => {
                    let Value::Tuple(values) = value else {
                        return Err(trace
                            .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                            .to_string());
                    };
                    if types.len() != values.len() {
                        return Err(trace
                            .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                            .to_string());
                    }
                    let next_depth =
                        trace_child_depth(limits, nodes, pending.len(), types.len(), depth)
                            .map_err(|reason| trace.fail(reason, None).to_string())?;
                    for (ty, value) in types.iter().zip(values).rev() {
                        trace_push(
                            &mut pending,
                            (ty, value, next_depth),
                            limits.max_value_nodes,
                        )
                        .map_err(|reason| trace.fail(reason, None).to_string())?;
                    }
                }
                Type::Named(name, args) if args.is_empty() => {
                    let scalar = match name.as_str() {
                        n if crate::numeric::is_integer_name(n) => {
                            let kind = crate::numeric::IntegerKind::from_name(n).unwrap();
                            Some(if kind.wide() {
                                wide_kind(value).is_some_and(|(k, _)| k == kind)
                            } else {
                                value_kind(value).is_some_and(|(k, v)| {
                                    k.bits() == kind.bits()
                                        && k.unsigned() == kind.unsigned()
                                        && kind.fits(v)
                                })
                            })
                        }
                        "f64" => Some(matches!(value, Value::Float(_))),
                        "f32" => Some(matches!(value, Value::Float32(_))),
                        "bool" => Some(matches!(value, Value::Bool(_))),
                        "String" | "Str" => Some(matches!(value, Value::String(_))),
                        "Unit" => Some(matches!(value, Value::Tuple(values) if values.is_empty())),
                        _ => None,
                    };
                    if let Some(valid) = scalar {
                        if !valid {
                            return Err(trace
                                .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                                .to_string());
                        }
                        continue;
                    }
                    let adt = self
                        .world
                        .adts
                        .get(name)
                        .filter(|adt| adt.generics.is_empty())
                        .ok_or_else(|| {
                            trace
                                .fail(ResourceTraceFailure::UnsupportedValue, None)
                                .to_string()
                        })?;
                    let Value::Data {
                        ty: actual,
                        constructor,
                        fields,
                        ..
                    } = value
                    else {
                        return Err(trace
                            .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                            .to_string());
                    };
                    if actual != name {
                        return Err(trace
                            .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                            .to_string());
                    }
                    let variant = adt
                        .variants
                        .iter()
                        .find(|variant| variant.name == *constructor)
                        .ok_or_else(|| {
                            trace
                                .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                                .to_string()
                        })?;
                    if fields.len() != variant.fields.len() {
                        return Err(trace
                            .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                            .to_string());
                    }
                    let next_depth = trace_child_depth(
                        limits,
                        nodes,
                        pending.len(),
                        variant.fields.len(),
                        depth,
                    )
                    .map_err(|reason| trace.fail(reason, None).to_string())?;
                    for field in variant.fields.iter().rev() {
                        let value = fields.get(&field.name).ok_or_else(|| {
                            trace
                                .fail(ResourceTraceFailure::BoundaryTypeMismatch, None)
                                .to_string()
                        })?;
                        trace_push(
                            &mut pending,
                            (&field.ty, value, next_depth),
                            limits.max_value_nodes,
                        )
                        .map_err(|reason| trace.fail(reason, None).to_string())?;
                    }
                }
                _ => {
                    return Err(trace
                        .fail(ResourceTraceFailure::UnsupportedValue, None)
                        .to_string());
                }
            }
        }
        Ok(())
    }
    pub fn run(&mut self, entry: &str, args: Vec<Value>) -> Result<Value, String> {
        self.world.contracts.check_entry(entry)?;
        self.resource_fuel_exhausted = false;
        if let Some(trace) = &mut self.resource_trace {
            trace.begin_run().map_err(|e| e.to_string())?;
            trace.validate_values(&args).map_err(|e| e.to_string())?;
        }
        let mut result = match self.validate_resource_boundary(entry, &args, false) {
            Ok(()) => self.run_execution(entry, args),
            Err(error) => Err(error),
        };
        // A non-resuming handler can abandon a region without returning
        // through its handler frame. Preserve the first execution fault.
        if let Err(fault) = self.regions.close_all()
            && result.is_ok()
        {
            result = Err(fault.to_string());
        }
        if let Ok(value) = &result
            && let Some(trace) = &mut self.resource_trace
            && let Err(e) = trace.validate_values(std::slice::from_ref(value))
        {
            result = Err(e.to_string());
        }
        if let Ok(value) = &result
            && let Err(error) =
                self.validate_resource_boundary(entry, std::slice::from_ref(value), true)
        {
            result = Err(error);
        }
        if let Some(trace) = &mut self.resource_trace {
            let completion = if self.resource_fuel_exhausted {
                ResourceTraceCompletion::FuelExhausted
            } else if result.is_ok() {
                ResourceTraceCompletion::Completed
            } else {
                ResourceTraceCompletion::RuntimeError
            };
            if let Err(error) = trace.finish(completion) {
                let mut message = format!("resource trace finalization failed: {error}");
                if let Err(original) = &result {
                    message.push_str("; original runtime error: ");
                    let mut end = original.len().min(4096usize.saturating_sub(message.len()));
                    while !original.is_char_boundary(end) {
                        end -= 1;
                    }
                    message.push_str(&original[..end]);
                }
                return Err(message);
            }
        }
        result
    }
    fn run_execution(&mut self, entry: &str, args: Vec<Value>) -> Result<Value, String> {
        self.stack.clear();
        self.external.clear();
        if self.optimize && !self.optimized {
            #[cfg(not(target_arch = "wasm32"))]
            crate::ir_opt::optimize(self.world, &mut self.program)?;
            self.optimized = true;
        }
        let control = self.invoke(Value::Function(entry.into()), args, vec![])?;
        match self.drive(control)? {
            Outcome::Complete(value) => Ok(value),
            Outcome::Suspended(request) => Err(format!(
                "unhandled external effect {}::{}",
                request.effect.name, request.operation
            )),
        }
    }
    /// Install the entry function's linear effects at the host boundary. The
    /// host must resume each operation, including I/O errors and cancellation.
    pub fn begin_external(self, entry: &str, args: Vec<Value>) -> Result<Execution<'a>, String> {
        self.begin_external_for(entry, args, |_| true)
    }

    /// Install only the entry effects handled by this host. Other effects
    /// follow ordinary evaluation and fail if performed without a handler.
    pub(crate) fn begin_external_for(
        mut self,
        entry: &str,
        args: Vec<Value>,
        handles: impl Fn(&str) -> bool,
    ) -> Result<Execution<'a>, String> {
        if let Some(trace) = &mut self.resource_trace {
            trace.begin_run().map_err(|e| e.to_string())?;
            return Err(trace
                .fail(ResourceTraceFailure::UnsupportedExternal, None)
                .to_string());
        }
        self.stack.clear();
        self.external.clear();
        if self.optimize && !self.optimized {
            #[cfg(not(target_arch = "wasm32"))]
            crate::ir_opt::optimize(self.world, &mut self.program)?;
            self.optimized = true;
        }
        let function = self
            .world
            .functions
            .get(entry)
            .ok_or("missing entry function")?;
        if function.effects.tail.is_some() {
            return Err("external entry requires a concrete effect row".into());
        }
        let mut caller = Env::new();
        for effect in &function.effects.instances {
            if crate::check::fission::is_grade(effect) || !handles(&effect.name) {
                continue;
            }
            if !self.world.effects[&effect.name].linear {
                return Err("external effects must guarantee one-shot resumption".into());
            }
            let id = self.next_capability;
            self.next_capability += 1;
            self.external.insert(id, effect.clone());
            caller.insert(
                format!("$effect:{}", effect.name),
                Slot::new(Value::Capability(id)),
            );
            if let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args) {
                caller.insert(key, Slot::new(Value::Capability(id)));
            }
            if let Some(label) = &effect.label {
                caller.insert(format!("$label:{label}"), Slot::new(Value::Capability(id)));
            }
        }
        let control = self.invoke_scoped(Value::Function(entry.into()), args, vec![], &caller)?;
        self.continue_external(control)
    }
    fn continue_external(mut self, control: Control) -> Result<Execution<'a>, String> {
        match self.drive(control)? {
            Outcome::Complete(value) => Ok(Execution::Complete(value)),
            Outcome::Suspended(request) => Ok(Execution::Suspended(Suspension {
                machine: self,
                request,
            })),
        }
    }
    fn lowered_control(&self, kind: &str, body: Expr, env: Env) -> Control {
        let function = crate::ir::nested_name(kind, &body.span);
        if self.program.functions.contains_key(&function) {
            Control::Ir(Box::new(IrState {
                escrow: None,
                function,
                block: 0,
                ip: 0,
                values: BTreeMap::new(),
                env,
            }))
        } else {
            Control::Eval(body, env)
        }
    }
    /// `return` from the IR function `current` to the caller of `owner`
    /// ([`crate::ir::Op::Exit`]): abandons every frame up to and including
    /// the suspended `owner` activation (its handlers and their clauses).
    fn exit_to(&mut self, current: &str, owner: &str, value: Value) -> Result<Control, String> {
        if current != owner {
            loop {
                match self.stack.pop() {
                    Some(Frame::IrResume { state, .. }) => {
                        self.release_frame(&state);
                        if state.function == owner {
                            break;
                        }
                    }
                    Some(_) => {}
                    None => return Err(format!("'return' target '{owner}' is not active")),
                }
            }
        }
        Ok(Control::Return(value))
    }
    fn release_frame(&mut self, state: &IrState) {
        if let Some(index) = state.escrow {
            self.reaper.as_mut().unwrap().leave(index);
        }
    }
    fn ir_step(&mut self, mut state: IrState) -> Result<Control, String> {
        use crate::ir::{Op, Terminator};
        if state.block == 0 && state.ip == 0 && state.escrow.is_none() {
            let frame = &self.program.functions[&state.function].fission;
            if frame.bytes != 0 {
                state.escrow = Some(
                    self.reaper
                        .get_or_insert_with(Default::default)
                        .enter(frame)?,
                );
            }
        }
        let block = self
            .program
            .functions
            .get(&state.function)
            .and_then(|f| f.blocks.get(state.block))
            .ok_or("invalid IR block")?;
        if state.ip >= block.instructions.len() {
            let term = block.terminator.clone();
            match term {
                Terminator::Return(v) => {
                    self.release_frame(&state);
                    return Ok(Control::Return(
                        state
                            .values
                            .get(&v)
                            .cloned()
                            .ok_or("missing IR return value")?,
                    ));
                }
                Terminator::Jump { block, args } => {
                    let values = args
                        .iter()
                        .map(|v| {
                            state
                                .values
                                .get(v)
                                .cloned()
                                .ok_or("missing IR edge argument")
                        })
                        .collect::<Result<Vec<_>, _>>()?;
                    let params = &self.program.functions[&state.function].blocks[block].params;
                    for (id, value) in params.iter().zip(values) {
                        state.values.insert(*id, value);
                    }
                    state.block = block;
                }
                Terminator::Branch { condition, yes, no } => {
                    let value = state.values.get(&condition).ok_or("missing IR condition")?;
                    state.block = match value {
                        Value::Bool(true) => yes,
                        Value::Bool(false) => no,
                        _ => return Err("IR branch condition must be bool".into()),
                    };
                }
                Terminator::Match { value, arms } => {
                    let value = state.values.get(&value).ok_or("missing IR match value")?;
                    let selected = arms
                        .iter()
                        .find(|(p, _)| bind_pattern(p, value, &mut Env::new()))
                        .map(|(_, b)| *b)
                        .ok_or("non-exhaustive IR match")?;
                    state.block = selected;
                }
                Terminator::Unreachable => return Err("reached an unreachable IR block".into()),
            }
            state.ip = 0;
            return Ok(Control::Ir(Box::new(state)));
        }
        let instruction = block.instructions[state.ip].clone();
        state.ip += 1;
        let get = |id| {
            state
                .values
                .get(&id)
                .cloned()
                .ok_or_else(|| format!("undefined IR value %{id}"))
        };
        let handler_state = if let Op::Handle { state_value, .. } = &instruction.op {
            *state_value
        } else {
            None
        };
        let flush = self.float_mode(&instruction.span);
        let result = match instruction.op {
            Op::Loop => Value::Tuple(vec![]),
            Op::Exit { value, owner } => {
                let value = get(value)?;
                self.release_frame(&state);
                return self.exit_to(&state.function, &owner, value);
            }
            Op::Constant(l) => literal_value(l, &instruction.ty),
            Op::Unit => Value::Tuple(vec![]),
            Op::Read {
                pass: Pass::Inout, ..
            } if self.world.contracts.out_argument(&instruction.span) => Value::Tuple(Vec::new()),
            Op::Read { root, path, .. } => {
                if path.is_empty()
                    && self.world.functions.contains_key(&root)
                    && !state.env.contains_key(&root)
                {
                    Value::Function(root)
                } else {
                    let mut slot = state
                        .env
                        .get(&root)
                        .cloned()
                        .ok_or_else(|| format!("undefined IR place '{root}'"))?;
                    slot.path.extend(path);
                    slot.get()?
                }
            }
            Op::Bind { pattern, value }
                if self.element_view_bind(
                    &state.function,
                    &state.values,
                    &mut state.env,
                    &pattern,
                    value,
                )? =>
            {
                Value::Tuple(vec![])
            }
            Op::Bind { pattern, value } => {
                let borrowed = self.resource_trace.is_some()
                    && crate::fip::borrowed_scrutinees(&self.program.functions[&state.function])
                        .contains(&value);
                let value = get(value)?;
                let matched = if borrowed {
                    bind_pattern(&pattern, &value, &mut state.env)
                } else {
                    self.bind_owned_pattern(&pattern, &value, &mut state.env)?
                };
                if !matched {
                    return Err("IR binding pattern mismatch".into());
                }
                Value::Tuple(vec![])
            }
            Op::Write { place, op, value } => {
                let value = get(value)?;
                let mut path = place.split('.');
                let root = path.next().ok_or("empty IR place")?;
                let mut slot = state
                    .env
                    .get(root)
                    .cloned()
                    .ok_or("undefined IR assignment place")?;
                slot.path.extend(path.map(str::to_owned));
                // An array element write `a[i] op= v` (§5, `crate::arrays`):
                // the value is the pair `(i, v)`.
                if let Some(assign) = op.strip_prefix(crate::arrays::WRITE_PREFIX) {
                    let Value::Tuple(pair) = value else {
                        return Err("IR array write requires an (index, value) pair".into());
                    };
                    let [index, value] = <[Value; 2]>::try_from(pair)
                        .map_err(|_| "IR array write requires an (index, value) pair")?;
                    let index = match index {
                        Value::Int(n) => usize::try_from(n).ok(),
                        Value::UInt(n, _) => usize::try_from(n).ok(),
                        Value::SInt(n, _) => usize::try_from(n).ok(),
                        _ => return Err("IR index must be integer".into()),
                    };
                    let Some(index) = index else {
                        return self.primitive_failure(
                            state,
                            instruction.dest,
                            instruction.ty,
                            Failure::IndexOutOfBounds,
                        );
                    };
                    slot.path.push(index.to_string());
                    // A plain store can initialize an out element. It must
                    // never read the old value, even just to test the bounds.
                    if assign == "=" {
                        if slot.set(value).is_err() {
                            return self.primitive_failure(
                                state,
                                instruction.dest,
                                instruction.ty,
                                Failure::IndexOutOfBounds,
                            );
                        }
                    } else {
                        let Ok(old) = slot.get() else {
                            return self.primitive_failure(
                                state,
                                instruction.dest,
                                instruction.ty,
                                Failure::IndexOutOfBounds,
                            );
                        };
                        let value = match binary_at(flush, assign.trim_end_matches('='), old, value)
                        {
                            Err(Fault::Raise(failure)) => {
                                return self.primitive_failure(
                                    state,
                                    instruction.dest,
                                    instruction.ty,
                                    failure,
                                );
                            }
                            result => result?,
                        };
                        slot.set(value)?;
                    }
                } else {
                    // A failing compound assignment raises before its write.
                    let value = if op == "=" {
                        value
                    } else {
                        match binary_at(flush, op.trim_end_matches('='), slot.get()?, value) {
                            Err(Fault::Raise(failure)) => {
                                return self.primitive_failure(
                                    state,
                                    instruction.dest,
                                    instruction.ty,
                                    failure,
                                );
                            }
                            result => result?,
                        }
                    };
                    slot.set(value)?;
                }
                Value::Tuple(vec![])
            }
            Op::Unary(op, _) if op == OUT_STORAGE => out_storage(self.world, &instruction.ty)?,
            Op::Unary(op, v) => match unary_at(flush, &op, get(v)?) {
                Err(Fault::Raise(failure)) => {
                    return self.primitive_failure(
                        state,
                        instruction.dest,
                        instruction.ty,
                        failure,
                    );
                }
                result => result?,
            },
            Op::Binary(op, a, b) => match binary_at(flush, &op, get(a)?, get(b)?) {
                Err(Fault::Raise(failure)) => {
                    return self.primitive_failure(
                        state,
                        instruction.dest,
                        instruction.ty,
                        failure,
                    );
                }
                result => result?,
            },
            Op::Tuple(ids) => {
                Value::Tuple(ids.into_iter().map(get).collect::<Result<Vec<_>, _>>()?)
            }
            Op::Vector { op, args } => crate::vector::evaluate(
                &op,
                &args.into_iter().map(get).collect::<Result<Vec<_>, _>>()?,
            )?,
            Op::Tiled { op, args, .. } => {
                let values = args
                    .into_iter()
                    .map(|a| get(a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                self.tiled_op(&op, values, &state.env)?
            }
            Op::Seq { op, args } if op.place_primitive() => {
                // `swap(inout a, inout b)` and `replace(inout a, v)` write
                // their places (`inout` parameters share them).
                let slot_of = |place: Option<crate::check::Place>| {
                    let place = place.ok_or("swap and replace require places")?;
                    let mut slot = state
                        .env
                        .get(&place.root)
                        .cloned()
                        .ok_or("undefined swap or replace place")?;
                    slot.path.extend(place.path);
                    Ok::<_, String>(slot)
                };
                let mut args = args.into_iter();
                let (Some(a), Some(b)) = (args.next(), args.next()) else {
                    return Err(format!("{} needs two operands", op.name()));
                };
                let first = get(a.value)?;
                let second = get(b.value)?;
                // An element view (§13) names its element in place.
                let a_element = self.element_ref(&state, &a);
                let b_element = self.element_ref(&state, &b);
                let a = match a_element {
                    Some(slot) => slot,
                    None => slot_of(a.place)?,
                };
                if op == crate::seq::SeqOp::Swap {
                    let b = match b_element {
                        Some(slot) => slot,
                        None => slot_of(b.place)?,
                    };
                    a.set(second)?;
                    b.set(first)?;
                    Value::Tuple(vec![])
                } else {
                    a.set(second)?;
                    first
                }
            }
            Op::Seq { op, args } => {
                let receiver = args.first().and_then(|a| a.place.clone());
                let values = args
                    .into_iter()
                    .map(|a| get(a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                match self.seq_op(op, values, &instruction.span)? {
                    seq::SeqOutcome::Value(v) => v,
                    seq::SeqOutcome::Update(updated, result) => {
                        // A string update writes the new string back to the
                        // receiver's place (`inout` parameters share it).
                        let place = receiver.ok_or("string update requires a place")?;
                        let mut slot = state
                            .env
                            .get(&place.root)
                            .cloned()
                            .ok_or("undefined string receiver place")?;
                        slot.path.extend(place.path);
                        slot.set(updated)?;
                        result
                    }
                    seq::SeqOutcome::OutOfBounds => {
                        return self.primitive_failure(
                            state,
                            instruction.dest,
                            instruction.ty,
                            Failure::IndexOutOfBounds,
                        );
                    }
                }
            }
            Op::Fip { args, .. } => {
                // A boxed object (§7.3) carries its vtable beside its value.
                let vtable = match (
                    crate::dyn_trait::boxed_object(&instruction.ty),
                    args.first()
                        .and_then(|a| self.program.functions[&state.function].values.get(&a.value)),
                ) {
                    (Some(object), Some(actual)) if !crate::dyn_trait::is_object(actual) => {
                        let vtable = self
                            .world
                            .dyn_objects
                            .vtable(object, actual)
                            .ok_or_else(|| format!("no vtable of {actual} as `{object}`"))?;
                        Some(vtable_value(vtable))
                    }
                    _ => None,
                };
                let inner = args
                    .into_iter()
                    .next()
                    .map(|a| get(a.value))
                    .transpose()?
                    .ok_or("Box constructor requires 1 argument")?;
                match vtable {
                    Some(vtable) => Value::Object {
                        value: Rc::new(RefCell::new(inner)),
                        vtable: Rc::new(vtable),
                    },
                    None => Value::Data {
                        ty: crate::fip::BOX_TYPE.into(),
                        constructor: crate::fip::BOX_TYPE.into(),
                        fields: BTreeMap::from([("0".into(), inner)]),
                        resource_identity: None,
                    },
                }
            }
            Op::Data(name, _) if name == crate::check::OUT_STORAGE => {
                destination_storage(self.world, &instruction.ty)?
            }
            Op::Data(name, fields) => {
                let (a, v) = self
                    .world
                    .constructor(&name)
                    .ok_or("unknown IR constructor")?;
                let ty = a.name.clone();
                let constructor = v.name.clone();
                let fields = fields
                    .into_iter()
                    .map(|(n, v)| Ok((n, get(v)?)))
                    .collect::<Result<_, String>>()?;
                self.construct_data(ty, constructor, fields, Some(instruction.span.clone()))?
            }
            Op::Project(base, field) => match get(base)? {
                Value::Data { mut fields, .. } => {
                    fields.remove(&field).ok_or("unknown IR field")?
                }
                Value::Tuple(values) => values
                    .get(
                        field
                            .parse::<usize>()
                            .map_err(|_| "invalid IR tuple field")?,
                    )
                    .cloned()
                    .ok_or("IR tuple field out of bounds")?,
                _ => return Err("IR projection requires data".into()),
            },
            Op::Index(base, index) => {
                let i = match get(index)? {
                    Value::Int(n) => usize::try_from(n).ok(),
                    Value::UInt(n, _) => usize::try_from(n).ok(),
                    Value::SInt(n, _) => usize::try_from(n).ok(),
                    _ => return Err("IR index must be integer".into()),
                };
                match get(base)? {
                    Value::Tuple(values) => match i.and_then(|i| values.get(i)).cloned() {
                        Some(value) => value,
                        None => {
                            return self.primitive_failure(
                                state,
                                instruction.dest,
                                instruction.ty,
                                Failure::IndexOutOfBounds,
                            );
                        }
                    },
                    _ => return Err("IR index requires tuple".into()),
                }
            }
            Op::Call {
                callee,
                args,
                capability,
                types,
            } => {
                let values = args
                    .iter()
                    .map(|a| get(a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                let refs = args
                    .iter()
                    .map(|a| {
                        let mut slot = a
                            .place
                            .as_ref()
                            .and_then(|p| {
                                state.env.get(&p.root).cloned().map(|mut s| {
                                    s.path.extend(p.path.clone());
                                    s
                                })
                            })
                            .or_else(|| self.element_ref(&state, a));
                        if let Some(slot) = &mut slot {
                            for part in &mut slot.path {
                                if let Some(name) = crate::check::out_index(part) {
                                    let index =
                                        state.env.get(name).ok_or("unknown out index")?.get()?;
                                    *part = match index {
                                        Value::Int(n) | Value::SInt(n, _) => n.to_string(),
                                        Value::UInt(n, _) => n.to_string(),
                                        _ => return Err("expected an integer out index".to_owned()),
                                    };
                                }
                            }
                        }
                        Ok(slot)
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                let callee = if self.world.functions.contains_key(&callee) {
                    self.call_site = Some((instruction.span.start, instruction.span.end));
                    Value::Function(callee)
                } else if let Some(constant) = crate::arrays::table_function(&callee) {
                    let table = self
                        .world
                        .constant_tables
                        .get(&constant)
                        .ok_or("unknown constant table")?;
                    if table.copy {
                        let value =
                            crate::layout::decode_constant(self.world, &table.ty, &table.bytes)?;
                        state.values.insert(instruction.dest, value);
                        return Ok(Control::Ir(Box::new(state)));
                    }
                    // Construct owned values with the normal resource accounting.
                    self.call_site = Some((instruction.span.start, instruction.span.end));
                    Value::Function(constant)
                } else if let Some(op) = crate::numeric::float::math_intrinsic(&callee) {
                    // `fma` (the only ternary float intrinsic) stays a call.
                    let value = math_at(flush, op, values)?;
                    state.values.insert(instruction.dest, value);
                    return Ok(Control::Ir(Box::new(state)));
                } else if let Some((effect, op)) = callee.split_once("::") {
                    let target = match capability.as_deref() {
                        Some(label) if label.starts_with('$') => {
                            crate::runtime::capability(&state.env, &format!("$static:{label}"))
                        }
                        Some(label) => {
                            crate::runtime::capability(&state.env, &format!("$label:{label}"))
                                .or_else(|| instance_capability(&state.env, effect, &types))
                        }
                        None => instance_capability(&state.env, effect, &types),
                    };
                    Value::EffectOp {
                        target,
                        effect: effect.into(),
                        label: capability,
                        op: op.into(),
                    }
                } else {
                    return Err("unknown IR callee".into());
                };
                let caller = evidence_environment(&state.env);
                self.stack.push(Frame::IrResume {
                    state: Box::new(state),
                    dest: instruction.dest,
                    ty: instruction.ty,
                });
                return self.invoke_scoped(callee, values, refs, &caller);
            }
            Op::Indirect { callee, args } => {
                let callee = get(callee)?;
                let values = args
                    .iter()
                    .map(|a| get(a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                let refs = args
                    .iter()
                    .map(|a| {
                        a.place
                            .as_ref()
                            .and_then(|p| {
                                state.env.get(&p.root).cloned().map(|mut s| {
                                    s.path.extend(p.path.clone());
                                    s
                                })
                            })
                            .or_else(|| self.element_ref(&state, a))
                    })
                    .collect();
                let caller = evidence_environment(&state.env);
                self.stack.push(Frame::IrResume {
                    state: Box::new(state),
                    dest: instruction.dest,
                    ty: instruction.ty,
                });
                return self.invoke_scoped(callee, values, refs, &caller);
            }
            Op::Try(v) => {
                let value = get(v)?;
                let error = self.program.functions[&state.function]
                    .values
                    .get(&v)
                    .and_then(result_error);
                let target =
                    instance_capability(&state.env, "Fail", &error.into_iter().collect::<Vec<_>>());
                self.stack.push(Frame::IrResume {
                    state: Box::new(state),
                    dest: instruction.dest,
                    ty: instruction.ty,
                });
                self.stack.push(Frame::Try(target));
                return Ok(Control::Return(value));
            }
            Op::Closure {
                mut expr, aliases, ..
            }
            | Op::Handle {
                mut expr, aliases, ..
            } => {
                let mut env: Env = aliases
                    .into_iter()
                    .filter_map(|(name, slot)| state.env.get(&slot).cloned().map(|s| (name, s)))
                    .collect();
                env.extend(evidence_environment(&state.env));
                if let Some(id) = handler_state {
                    let name = format!("$handler_init{}", instruction.dest);
                    env.insert(name.clone(), Slot::new(get(id)?));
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
                self.stack.push(Frame::IrResume {
                    state: Box::new(state),
                    dest: instruction.dest,
                    ty: instruction.ty,
                });
                return Ok(Control::Eval(expr, env));
            }
        };
        state.values.insert(
            instruction.dest,
            coerce_value(
                self.qualify_value(result, &instruction.ty, &state.env, false),
                &instruction.ty,
            ),
        );
        Ok(Control::Ir(Box::new(state)))
    }
    fn drive(&mut self, mut control: Control) -> Result<Outcome, String> {
        loop {
            if self.fuel == 0 {
                self.resource_fuel_exhausted = true;
                return Err("execution fuel exhausted".into());
            }
            self.fuel -= 1;
            control = match control {
                Control::External(request) => return Ok(Outcome::Suspended(request)),
                Control::Ir(state) => self.ir_step(*state)?,
                Control::Eval(e, env) => {
                    let operation_site = e.span.clone();
                    if let Some(ty) = self.world.types.get(&(e.span.start, e.span.end)) {
                        self.stack
                            .push(Frame::Coerce(ty.clone(), evidence_environment(&env)));
                    }
                    match e.kind {
                        ExprKind::Loop(_)
                        | ExprKind::For { .. }
                        | ExprKind::Range { .. }
                        | ExprKind::Break(_)
                        | ExprKind::Continue
                        | ExprKind::Return(_) => {
                            return Err("loops and early exits run only as lowered Place IR".into());
                        }
                        ExprKind::Literal(l) => Control::Return(match l {
                            Literal::Int(n) => int_literal_value(n),
                            Literal::WideInt(n) => wide_value(crate::numeric::IntegerKind::U128, n),
                            Literal::Float(n) => Value::Float(n),
                            Literal::Bool(b) => Value::Bool(b),
                            Literal::String(s) => Value::String(s),
                            Literal::ByteString(bytes) => seq::byte_string(&bytes),
                        }),
                        ExprKind::Name(_)
                            if self
                                .world
                                .uninitialized
                                .contains(&(e.span.start, e.span.end)) =>
                        {
                            let ty = &self.world.types[&(e.span.start, e.span.end)];
                            Control::Return(destination_storage(self.world, ty)?)
                        }
                        ExprKind::Name(n) => {
                            let value = if let Some(slot) = env.get(&n) {
                                slot.get()?
                            } else if crate::fip::active(self.world)
                                && (n == crate::fip::BOX_NEW || n == crate::fip::BOX_NEW_IN_CALLER)
                            {
                                Value::Constructor(crate::fip::BOX_TYPE.into())
                            } else if self.world.functions.contains_key(&n) {
                                Value::Function(n)
                            } else if let Some((a, v)) = self.world.constructor(&n) {
                                if v.fields.is_empty() {
                                    let ty = a.name.clone();
                                    let constructor = v.name.clone();
                                    self.construct_data(
                                        ty,
                                        constructor,
                                        BTreeMap::new(),
                                        Some(operation_site),
                                    )?
                                } else {
                                    Value::Constructor(n)
                                }
                            } else if let Some((eff, op)) = n.split_once("::") {
                                Value::EffectOp {
                                    target: capability(&env, &format!("$effect:{eff}")),
                                    effect: eff.into(),
                                    label: None,
                                    op: op.into(),
                                }
                            } else {
                                return Err(format!("unknown runtime name '{n}'"));
                            };
                            Control::Return(value)
                        }
                        ExprKind::Tuple(es) => self.aggregate(
                            None,
                            es.into_iter()
                                .enumerate()
                                .map(|(i, e)| (i.to_string(), e))
                                .collect(),
                            env,
                            operation_site,
                        )?,
                        ExprKind::Struct { name, fields } => {
                            self.aggregate(Some(name), fields, env, operation_site)?
                        }
                        ExprKind::Block { statements, tail } => {
                            self.block(statements, tail, env)?
                        }
                        ExprKind::Unary(op, v) => {
                            let flush = self.float_mode(&operation_site);
                            self.stack
                                .push(Frame::Unary(op, flush, evidence_environment(&env)));
                            Control::Eval(*v, env)
                        }
                        ExprKind::Binary(op, left, right) => {
                            self.stack.push(Frame::BinaryLeft {
                                op,
                                flush: self.float_mode(&operation_site),
                                right: *right,
                                env: env.clone(),
                            });
                            Control::Eval(*left, env)
                        }
                        ExprKind::Assign(op, left, right) => {
                            let slot = place_slot(&left, &env)?;
                            self.stack.push(Frame::Assign {
                                slot,
                                op,
                                flush: self.float_mode(&operation_site),
                                evidence: evidence_environment(&env),
                            });
                            Control::Eval(*right, env)
                        }
                        ExprKind::Field(base, field) => {
                            if let ExprKind::Name(label) = &base.kind
                                && !env.contains_key(label)
                                && let Some(id) = capability(&env, &format!("$label:{label}"))
                            {
                                let effect = self
                                    .stack
                                    .iter()
                                    .rev()
                                    .find_map(|frame| {
                                        if let Frame::Handler(h) = frame {
                                            if h.id == id {
                                                Some(h.effect.name.clone())
                                            } else {
                                                None
                                            }
                                        } else {
                                            None
                                        }
                                    })
                                    .ok_or("lexical capability is no longer active")?;
                                control = Control::Return(Value::EffectOp {
                                    target: Some(id),
                                    effect,
                                    label: Some(label.clone()),
                                    op: field,
                                });
                                continue;
                            }
                            let v = place_slot(&base, &env).and_then(|s| s.get());
                            if let Ok(Value::Data { ty, .. }) = v {
                                let name = format!("{ty}::{field}");
                                if self.world.functions.contains_key(&name) {
                                    return Err(
                                        "method values are second-class; call the method directly"
                                            .into(),
                                    );
                                }
                            }
                            self.stack.push(Frame::Field(field));
                            Control::Eval(*base, env)
                        }
                        ExprKind::Index(base, index) => {
                            self.stack.push(Frame::IndexBase {
                                index: *index,
                                env: env.clone(),
                            });
                            Control::Eval(*base, env)
                        }
                        ExprKind::If {
                            condition,
                            then,
                            otherwise,
                        } => {
                            self.stack.push(Frame::If {
                                then: *then,
                                otherwise: otherwise.map(|b| *b),
                                env: env.clone(),
                            });
                            Control::Eval(*condition, env)
                        }
                        ExprKind::Match { value, arms } => {
                            self.stack.push(Frame::Match {
                                arms,
                                env: env.clone(),
                                borrowed: self
                                    .world
                                    .guarded_borrows
                                    .contains(&(e.span.start, e.span.end)),
                            });
                            Control::Eval(*value, env)
                        }
                        ExprKind::Try(v) => {
                            let error = self
                                .world
                                .types
                                .get(&(v.span.start, v.span.end))
                                .and_then(result_error);
                            self.stack.push(Frame::Try(instance_capability(
                                &env,
                                "Fail",
                                &error.into_iter().collect::<Vec<_>>(),
                            )));
                            Control::Eval(*v, env)
                        }
                        ExprKind::Closure {
                            mut params, body, ..
                        } => {
                            if let Some(Type::Function { params: typed, .. }) =
                                self.world.types.get(&(e.span.start, e.span.end))
                            {
                                for (p, (pass, t)) in params.iter_mut().zip(typed) {
                                    p.pass = *pass;
                                    p.ty = t.clone();
                                }
                            }
                            let names = crate::check::free_names(&body);
                            let key = crate::ir::nested_name("closure", &body.span);
                            let shared = self.world.lent_closures.get(&key);
                            let mut captured = env
                                .iter()
                                .filter(|(n, _)| {
                                    (names.contains(*n)
                                        || n.starts_with("$effect:")
                                        || n.starts_with("$label:")
                                        || n.starts_with("$static:"))
                                        && !params.iter().any(|p| &p.name == *n)
                                })
                                .map(|(n, s)| {
                                    Ok((
                                        n.clone(),
                                        if shared.is_some_and(|names| names.contains(n)) {
                                            s.clone()
                                        } else {
                                            Slot::new(s.get()?)
                                        },
                                    ))
                                })
                                .collect::<Result<Env, String>>()?;
                            if let Some(Type::Function { effects, .. }) =
                                self.world.types.get(&(e.span.start, e.span.end))
                            {
                                for effect in &effects.instances {
                                    if let Some(label) = &effect.label
                                        && let Some(id) =
                                            capability(&env, &format!("$static:{label}"))
                                    {
                                        captured.insert(
                                            format!("$effect:{}", effect.name),
                                            Slot::new(Value::Capability(id)),
                                        );
                                    }
                                }
                            }
                            let ir_body = self.program.functions.contains_key(&key).then_some(key);
                            Control::Return(Value::Closure(Rc::new(Closure {
                                params,
                                body: *body,
                                ir_body,
                                env: captured,
                            })))
                        }
                        ExprKind::Call { callee, args, .. } => {
                            if let ExprKind::Field(base, method) = &callee.kind
                                && method == "to_bits"
                                && let Some(kind) = self
                                    .world
                                    .types
                                    .get(&(base.span.start, base.span.end))
                                    .and_then(crate::numeric::FloatKind::from_type)
                            {
                                let flush = self.float_mode(&operation_site);
                                self.stack.push(Frame::Unary(
                                    kind.to_bits_intrinsic().into(),
                                    flush,
                                    evidence_environment(&env),
                                ));
                                control = Control::Eval(*base.clone(), env);
                                continue;
                            }
                            if let ExprKind::Field(base, method) = &callee.kind
                                && let Ok(slot) = place_slot(base, &env)
                                && let Value::Data { ty, .. } = slot.get()?
                            {
                                let name = format!("{ty}::{method}");
                                if self.world.functions.contains_key(&name) {
                                    let mut actuals = vec![Arg {
                                        pass: Pass::In,
                                        explicit: false,
                                        projections: Vec::new(),
                                        expr: *base.clone(),
                                    }];
                                    actuals.extend(args);
                                    control = self.arguments(
                                        Value::Function(name),
                                        vec![],
                                        vec![],
                                        actuals,
                                        env,
                                    )?;
                                    continue;
                                }
                            }
                            self.stack.push(Frame::Callee {
                                args,
                                env: env.clone(),
                            });
                            Control::Eval(*callee, env)
                        }
                        ExprKind::Handle {
                            effect,
                            state,
                            body,
                            ret,
                            ops,
                        } => {
                            if let Some((_, init)) = state {
                                self.stack.push(Frame::HandleState {
                                    static_label: format!("$cap{}", e.span.start),
                                    effect,
                                    body: *body,
                                    ret: *ret,
                                    ops,
                                    env: env.clone(),
                                });
                                Control::Eval(*init, env)
                            } else {
                                let captured = handler_environment(&env, &ret, &ops)?;
                                let id = self.next_capability;
                                self.next_capability = self
                                    .next_capability
                                    .checked_add(1)
                                    .ok_or("capability identity space exhausted")?;
                                let env = handler_body_environment(
                                    env,
                                    &effect,
                                    id,
                                    &format!("$cap{}", e.span.start),
                                );
                                self.stack.push(Frame::Handler(Handler {
                                    id,
                                    effect,
                                    state: None,
                                    ret: *ret,
                                    ops,
                                    env: captured,
                                }));
                                self.lowered_control("handler_body", *body, env)
                            }
                        }
                    }
                }
                Control::Return(value) => {
                    let Some(frame) = self.stack.pop() else {
                        // At worker quiescence the evaluator drains detached
                        // jobs. A suspended external operation retains its
                        // escrow values until the host resumes it.
                        if let Some(job) = self.reaper.as_deref_mut().and_then(ReapWorker::next) {
                            self.stack.push(Frame::Reap {
                                remaining: Vec::new().into_iter(),
                                result: value,
                            });
                            control = self.invoke_scoped(
                                Value::Function(job.function),
                                job.args,
                                job.refs,
                                &job.evidence,
                            )?;
                            continue;
                        }
                        return Ok(Outcome::Complete(value));
                    };
                    match frame {
                        Frame::Reap { remaining, result } => self.run_reapers(remaining, result)?,
                        Frame::IrResume {
                            mut state,
                            dest,
                            ty,
                        } => {
                            state.values.insert(
                                dest,
                                coerce_value(
                                    self.qualify_value(value, &ty, &state.env, false),
                                    &ty,
                                ),
                            );
                            Control::Ir(state)
                        }
                        Frame::Block {
                            rest,
                            tail,
                            mut env,
                            bind,
                        } => {
                            if let Some(p) = bind
                                && !self.bind_owned_pattern(&p, &value, &mut env)?
                            {
                                return Err("let pattern did not match".into());
                            }
                            self.block(rest, tail, env)?
                        }
                        Frame::Aggregate {
                            name,
                            mut done,
                            rest,
                            field,
                            env,
                            site,
                        } => {
                            done.push((field, value));
                            self.aggregate_next(name, done, rest, env, site)?
                        }
                        Frame::Coerce(ty, env) => Control::Return(coerce_value(
                            self.qualify_value(value, &ty, &env, false),
                            &ty,
                        )),
                        Frame::Unary(op, _, _) if op == "*" => self.region_deref_value(value)?,
                        Frame::Unary(op, flush, evidence) => match unary_at(flush, &op, value) {
                            Err(Fault::Raise(failure)) => {
                                self.raise_primitive(&evidence, failure)?
                            }
                            result => Control::Return(result?),
                        },
                        Frame::BinaryLeft {
                            op,
                            flush,
                            right,
                            env,
                        } => {
                            if (op == "&&" && matches!(value, Value::Bool(false)))
                                || (op == "||" && matches!(value, Value::Bool(true)))
                            {
                                Control::Return(value)
                            } else {
                                self.stack.push(Frame::BinaryRight {
                                    op,
                                    flush,
                                    left: value,
                                    evidence: evidence_environment(&env),
                                });
                                Control::Eval(right, env)
                            }
                        }
                        Frame::BinaryRight {
                            op,
                            flush,
                            left,
                            evidence,
                        } => match binary_at(flush, &op, left, value) {
                            Err(Fault::Raise(failure)) => {
                                self.raise_primitive(&evidence, failure)?
                            }
                            result => Control::Return(result?),
                        },
                        Frame::Assign {
                            slot,
                            op,
                            flush,
                            evidence,
                        } => {
                            let value = if op == "=" {
                                Ok(value)
                            } else {
                                binary_at(flush, op.trim_end_matches('='), slot.get()?, value)
                            };
                            match value {
                                Err(Fault::Raise(failure)) => {
                                    self.raise_primitive(&evidence, failure)?
                                }
                                value => {
                                    slot.set(value?)?;
                                    Control::Return(Value::Tuple(vec![]))
                                }
                            }
                        }
                        Frame::Field(field) => Control::Return(match value {
                            Value::Data { mut fields, .. } => {
                                fields.remove(&field).ok_or("unknown field")?
                            }
                            _ => return Err("field access requires data value".into()),
                        }),
                        Frame::IndexBase { index, env } => {
                            self.stack.push(Frame::IndexValue(value));
                            Control::Eval(index, env)
                        }
                        Frame::IndexValue(base) => {
                            let Value::Int(i) = value else {
                                return Err("index requires integer".into());
                            };
                            Control::Return(match base {
                                Value::Tuple(v) => v
                                    .get(usize::try_from(i).map_err(|_| "negative index")?)
                                    .cloned()
                                    .ok_or("index out of bounds")?,
                                _ => return Err("index requires tuple".into()),
                            })
                        }
                        Frame::If {
                            then,
                            otherwise,
                            env,
                        } => match value {
                            Value::Bool(true) => Control::Eval(then, env),
                            Value::Bool(false) => {
                                if let Some(e) = otherwise {
                                    Control::Eval(e, env)
                                } else {
                                    Control::Return(Value::Tuple(vec![]))
                                }
                            }
                            _ => return Err("condition requires bool".into()),
                        },
                        Frame::Match {
                            arms,
                            env,
                            borrowed,
                        } => self.match_arm(value, arms.into_iter(), env, borrowed)?,
                        Frame::MatchGuard {
                            original,
                            mut next,
                            checked_arm,
                            pattern,
                            body,
                            env,
                            borrowed,
                            local,
                        } => match value {
                            Value::Bool(true) => {
                                if !borrowed {
                                    self.consume_owned_patterns(&[(&pattern, &original)])?;
                                }
                                Control::Eval(body, local)
                            }
                            Value::Bool(false) => {
                                while next
                                    .as_slice()
                                    .first()
                                    .is_some_and(|(_, body)| body.span == checked_arm)
                                {
                                    next.next();
                                }
                                self.match_arm(original, next, env, borrowed)?
                            }
                            _ => return Err("match guard requires bool".into()),
                        },
                        Frame::Callee { args, env } => {
                            self.arguments(value, vec![], vec![], args, env)?
                        }
                        Frame::Arguments {
                            callee,
                            mut done,
                            mut refs,
                            rest,
                            env,
                            current,
                        } => {
                            done.push(value);
                            refs.push(current);
                            self.arguments(callee, done, refs, rest, env)?
                        }
                        Frame::HandleState {
                            static_label,
                            effect,
                            body,
                            ret,
                            ops,
                            env,
                        } => {
                            let captured = handler_environment(&env, &ret, &ops)?;
                            let id = self.next_capability;
                            self.next_capability = self
                                .next_capability
                                .checked_add(1)
                                .ok_or("capability identity space exhausted")?;
                            let env = handler_body_environment(env, &effect, id, &static_label);
                            self.stack.push(Frame::Handler(Handler {
                                id,
                                effect,
                                state: Some(value),
                                ret,
                                ops,
                                env: captured,
                            }));
                            self.lowered_control("handler_body", body, env)
                        }
                        Frame::Handler(h) => {
                            self.region_end(&h)?;
                            let mut env = h.env.clone();
                            let v = if let Some(state) = h.state {
                                Value::Tuple(vec![value, state])
                            } else {
                                value
                            };
                            if !self.bind_owned_pattern(&h.ret.pats[0], &v, &mut env)? {
                                return Err("handler return pattern mismatch".into());
                            }
                            self.lowered_control("handler_clause", h.ret.body, env)
                        }
                        Frame::Try(target) => match value {
                            Value::Data {
                                constructor,
                                mut fields,
                                ..
                            } if constructor == "Ok" => {
                                Control::Return(fields.remove("0").ok_or("missing Ok payload")?)
                            }
                            Value::Data {
                                constructor,
                                mut fields,
                                ..
                            } if constructor == "Err" => self.perform(
                                "Fail",
                                None,
                                "raise",
                                vec![fields.remove("0").ok_or("missing Err payload")?],
                                vec![],
                                target,
                            )?,
                            _ => return Err("'?' requires Result".into()),
                        },
                    }
                }
            };
        }
    }
    fn block(
        &mut self,
        mut rest: Vec<Statement>,
        tail: Option<Box<Expr>>,
        env: Env,
    ) -> Result<Control, String> {
        if rest.is_empty() {
            return Ok(if let Some(tail) = tail {
                Control::Eval(*tail, env)
            } else {
                Control::Return(Value::Tuple(vec![]))
            });
        }
        let first = rest.remove(0);
        let (bind, value) = match first {
            Statement::Let { pat, value, .. } => (Some(pat), value),
            Statement::Expr(e) => (None, e),
        };
        self.stack.push(Frame::Block {
            rest,
            tail,
            env: env.clone(),
            bind,
        });
        Ok(Control::Eval(value, env))
    }
    fn aggregate(
        &mut self,
        name: Option<String>,
        fields: Vec<(String, Expr)>,
        env: Env,
        site: Span,
    ) -> Result<Control, String> {
        self.aggregate_next(name, vec![], fields, env, site)
    }
    fn aggregate_next(
        &mut self,
        name: Option<String>,
        done: Vec<(String, Value)>,
        mut rest: Vec<(String, Expr)>,
        env: Env,
        site: Span,
    ) -> Result<Control, String> {
        if rest.is_empty() {
            let v = if let Some(name) = name {
                let (a, v) = self.world.constructor(&name).ok_or("unknown constructor")?;
                let ty = a.name.clone();
                let constructor = v.name.clone();
                self.construct_data(ty, constructor, done.into_iter().collect(), Some(site))?
            } else {
                Value::Tuple(done.into_iter().map(|(_, v)| v).collect())
            };
            return Ok(Control::Return(v));
        }
        let (field, expr) = rest.remove(0);
        self.stack.push(Frame::Aggregate {
            name,
            done,
            rest,
            field,
            env: env.clone(),
            site,
        });
        Ok(Control::Eval(expr, env))
    }
    fn arguments(
        &mut self,
        callee: Value,
        done: Vec<Value>,
        refs: Vec<Option<Slot>>,
        mut rest: Vec<Arg>,
        env: Env,
    ) -> Result<Control, String> {
        if rest.is_empty() {
            return self.invoke_scoped(callee, done, refs, &env);
        }
        let arg = rest.remove(0);
        let current = place_slot(&arg.expr, &env).ok();
        self.stack.push(Frame::Arguments {
            callee,
            done,
            refs,
            rest,
            env: env.clone(),
            current,
        });
        Ok(Control::Eval(arg.expr, env))
    }
    fn run_reapers(
        &mut self,
        mut remaining: std::vec::IntoIter<ReapJob>,
        result: Value,
    ) -> Result<Control, String> {
        let Some(job) = remaining.next() else {
            return Ok(Control::Return(result));
        };
        self.stack.push(Frame::Reap { remaining, result });
        self.invoke_scoped(
            Value::Function(job.function),
            job.args,
            job.refs,
            &job.evidence,
        )
    }

    // Snapshot exactly the proven slice while installing the suspension.
    // Selecting the abort edge only transfers already prepared jobs.
    fn suspend_continuation(
        &self,
        frames: Vec<Frame>,
        handler: Handler,
    ) -> Result<Continuation, String> {
        let mut inline = Vec::new();
        let mut detached = Vec::new();
        for frame in frames.iter().rev() {
            let Frame::IrResume { state, dest, .. } = frame else {
                continue;
            };
            if let Some(pad) = self.program.functions[&state.function]
                .fission
                .pads
                .get(dest)
            {
                for step in &pad.steps {
                    let job = ReapJob::capture(step, &state.env)?;
                    if step.escrow.is_empty() {
                        inline.push(job);
                    } else {
                        let index = state.escrow.ok_or("missing escrow subframe")?;
                        detached.push((index, job));
                    }
                }
            }
        }
        Ok(Continuation {
            frames,
            handler,
            inline,
            detached,
        })
    }

    fn reap_continuation(&mut self, continuation: Continuation) -> Result<Control, String> {
        for (index, job) in continuation.detached {
            let slot = &mut self.reaper.as_mut().unwrap().slots[index];
            slot.active.as_mut().unwrap().state.push_back(job);
        }
        for frame in continuation.frames.into_iter().rev() {
            if let Frame::IrResume { state, .. } = frame {
                self.release_frame(&state);
            }
        }
        self.run_reapers(continuation.inline.into_iter(), Value::Tuple(vec![]))
    }

    fn invoke(
        &mut self,
        callee: Value,
        args: Vec<Value>,
        refs: Vec<Option<Slot>>,
    ) -> Result<Control, String> {
        self.invoke_scoped(callee, args, refs, &Env::new())
    }
    fn invoke_scoped(
        &mut self,
        callee: Value,
        args: Vec<Value>,
        refs: Vec<Option<Slot>>,
        caller: &Env,
    ) -> Result<Control, String> {
        match callee {
            #[cfg(not(target_arch = "wasm32"))]
            Value::Function(ref name)
                if name == crate::ffi_lowering::types::PINNED_ADDRESS
                    && crate::ffi_lowering::types::is_generated_pinned(self.world) =>
            {
                Err("foreign memory is unsupported in the evaluator".into())
            }
            Value::Function(name) if crate::atomics::intercepted(self.world, &name).is_some() => {
                // An atomic operation (`atomics`): one update of the shared cell.
                self.call_site = None;
                let op = crate::atomics::intercepted(self.world, &name).unwrap();
                Ok(Control::Return(atomic_call(op, &args)?))
            }
            Value::Function(name) if self.world.dyn_objects.stubs.contains_key(&name) => {
                // A vtable stub: the receiver's slot function (§7.1). A
                // boxed receiver (§7.3) is called with its value, through
                // its own vtable; an `inout` one by a reference into its box.
                let mut args = args;
                let mut refs = refs;
                let receiver_ref = refs.first().cloned().flatten();
                let receiver = match &receiver_ref {
                    Some(r) => Some(r.get()?),
                    None => args.first().cloned(),
                };
                let Some((inner, table, cell)) = receiver.as_ref().and_then(boxed_parts) else {
                    let slot = self.dyn_slot(&name, caller)?;
                    return self.invoke_scoped(Value::Function(slot), args, refs, caller);
                };
                self.call_site = None;
                let (_, index) = self.world.dyn_objects.stubs[&name].clone();
                let slot = match &table {
                    Value::Tuple(slots) => match slots.get(index) {
                        Some(Value::Function(f)) => f.clone(),
                        _ => return Err("a vtable lacks a slot".into()),
                    },
                    _ => return Err("a vtable is not a table".into()),
                };
                if let Some(a) = args.first_mut() {
                    *a = inner;
                }
                if refs.is_empty() {
                    refs.push(None);
                }
                refs[0] = Some(cell);
                self.invoke_scoped(Value::Function(slot), args, refs, caller)
            }
            Value::Function(name) => {
                let f = self
                    .world
                    .functions
                    .get(&name)
                    .ok_or_else(|| format!("unknown function '{name}'"))?;
                if args.len() != f.params.len() {
                    return Err("argument arity mismatch".into());
                }
                let mut env = if f.effects.tail.is_some() {
                    evidence_environment(caller)
                } else {
                    Env::new()
                };
                let vars = self
                    .call_site
                    .take()
                    .and_then(|site| self.world.calls.get(&site))
                    .cloned()
                    .unwrap_or_default();
                for (index, effect) in f.effects.instances.iter().enumerate() {
                    let target = if let Some(label) = &effect.label {
                        let key = if crate::check::is_scoped_capability(label) {
                            format!("$static:{label}")
                        } else {
                            format!("$label:{label}")
                        };
                        capability(caller, &key)
                    } else {
                        let args = effect
                            .args
                            .iter()
                            .map(|t| substitute(t, &vars))
                            .collect::<Vec<_>>();
                        instance_capability(caller, &effect.name, &args)
                    };
                    if let Some(id) = target {
                        env.insert(
                            format!("$static:$fncap:{name}:{index}"),
                            Slot::new(Value::Capability(id)),
                        );
                        env.insert(
                            format!("$effect:{}", effect.name),
                            Slot::new(Value::Capability(id)),
                        );
                        if let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args)
                        {
                            env.insert(key, Slot::new(Value::Capability(id)));
                        }
                        if let Some(label) = &effect.label {
                            env.insert(format!("$label:{label}"), Slot::new(Value::Capability(id)));
                            if crate::check::is_scoped_capability(label) {
                                env.insert(
                                    format!("$static:{label}"),
                                    Slot::new(Value::Capability(id)),
                                );
                            }
                        }
                        if let Some(label) = self
                            .world
                            .formal_slot_labels
                            .get(&name)
                            .and_then(|s| s.get(&index))
                        {
                            env.insert(format!("$label:{label}"), Slot::new(Value::Capability(id)));
                        }
                    }
                }
                // Each `dyn` parameter's vtable, by its hidden type
                // parameter: the caller's own when it forwards one.
                for (g, tr) in self
                    .world
                    .dyn_objects
                    .params
                    .get(&name)
                    .into_iter()
                    .flatten()
                {
                    let key = dyn_key(g);
                    let slot = match vars.get(g) {
                        Some(Type::Named(h, a))
                            if a.is_empty() && crate::dyn_trait::is_dyn_generic(h) =>
                        {
                            caller
                                .get(&dyn_key(h))
                                .cloned()
                                .ok_or("a forwarded `dyn` argument lacks its vtable")?
                        }
                        Some(actual) if crate::dyn_trait::is_boxed(actual) => {
                            // A lent boxed object (§7.3): its own vtable.
                            let index = f
                                .params
                                .iter()
                                .position(|p| matches!(&p.ty, Type::Named(n, a) if a.is_empty() && n == g))
                                .ok_or("a `dyn` parameter is missing")?;
                            let value = match refs.get(index).cloned().flatten() {
                                Some(r) => r.get()?,
                                None => args
                                    .get(index)
                                    .cloned()
                                    .ok_or("a `dyn` argument is missing")?,
                            };
                            let (_, table, _) = boxed_parts(&value)
                                .ok_or("a lent boxed object lacks its vtable")?;
                            Slot::new(table)
                        }
                        Some(actual) => {
                            let object = crate::dyn_trait::object(substitute(tr, &vars));
                            let vtable =
                                self.world.dyn_objects.vtable(&object, actual).ok_or_else(
                                    || format!("no vtable of {actual} as `{object}`"),
                                )?;
                            Slot::new(Value::Tuple(
                                vtable
                                    .methods
                                    .iter()
                                    .map(|(m, _)| Value::Function(m.clone()))
                                    .collect(),
                            ))
                        }
                        None => return Err("a `dyn` argument's type is unknown".into()),
                    };
                    env.insert(key, slot);
                }
                for (i, (p, v)) in f.params.iter().zip(args).enumerate() {
                    let v = self.qualify_value(v, &p.ty, &env, true);
                    let slot = if p.pass == Pass::Inout {
                        match refs.get(i).cloned().flatten() {
                            Some(slot) => slot,
                            // A slice view shares its sequence's cell, and a
                            // lent boxed object its value's (§7.3).
                            None if matches!(v, Value::Slice { .. } | Value::Object { .. }) => {
                                Slot::new(v)
                            }
                            None => return Err("inout argument requires place".into()),
                        }
                    } else {
                        Slot::new(v)
                    };
                    env.insert(p.name.clone(), slot);
                }
                if !self.program.functions.contains_key(&name) {
                    return Err("function has no lowered body".into());
                }
                Ok(Control::Ir(Box::new(IrState {
                    escrow: None,
                    function: name,
                    block: 0,
                    ip: 0,
                    values: BTreeMap::new(),
                    env,
                })))
            }
            Value::Constructor(name) => {
                let (a, v) = self.world.constructor(&name).ok_or("unknown constructor")?;
                let ty = a.name.clone();
                let constructor = v.name.clone();
                let fields = args
                    .into_iter()
                    .enumerate()
                    .map(|(i, v)| (i.to_string(), v))
                    .collect();
                Ok(Control::Return(self.construct_data(
                    ty,
                    constructor,
                    fields,
                    None,
                )?))
            }
            Value::Closure(c) => {
                if args.len() != c.params.len() {
                    return Err("closure argument arity mismatch".into());
                }
                let mut env = evidence_environment(caller);
                env.extend(snapshot_environment(&c.env)?);
                if let Some(names) = c
                    .ir_body
                    .as_ref()
                    .and_then(|id| self.world.lent_closures.get(id))
                {
                    for name in names {
                        if let Some(slot) = c.env.get(name) {
                            env.insert(name.clone(), slot.clone());
                        }
                    }
                }
                for (i, (p, v)) in c.params.iter().zip(args).enumerate() {
                    let v = self.qualify_value(v, &p.ty, &env, true);
                    let slot = if p.pass == Pass::Inout {
                        match refs.get(i).cloned().flatten() {
                            Some(slot) => slot,
                            // A slice view shares its sequence's cell, and a
                            // lent boxed object its value's (§7.3).
                            None if matches!(v, Value::Slice { .. } | Value::Object { .. }) => {
                                Slot::new(v)
                            }
                            None => return Err("inout argument requires place".into()),
                        }
                    } else {
                        Slot::new(v)
                    };
                    env.insert(p.name.clone(), slot);
                }
                Ok(if let Some(function) = &c.ir_body {
                    Control::Ir(Box::new(IrState {
                        escrow: None,
                        function: function.clone(),
                        block: 0,
                        ip: 0,
                        values: BTreeMap::new(),
                        env,
                    }))
                } else {
                    Control::Eval(c.body.clone(), env)
                })
            }
            Value::Bound(bound) => {
                let mut evidence = evidence_environment(caller);
                evidence.extend(bound.evidence.clone());
                self.invoke_scoped(bound.function.clone(), args, refs, &evidence)
            }
            Value::EffectOp {
                effect,
                label,
                op,
                target,
            } => self.perform(&effect, label.as_deref(), &op, args, refs, target),
            Value::Continuation(k) => {
                let mut k = k
                    .try_borrow_mut()
                    .map_err(|_| "continuation is already borrowed")?
                    .take()
                    .ok_or("one-shot continuation was resumed twice")?;
                if args.is_empty() {
                    return self.reap_continuation(k);
                }
                let expected = if k.handler.state.is_some() { 2 } else { 1 };
                if args.len() != expected {
                    return Err(format!("continuation expects {expected} arguments"));
                }
                if expected == 2 {
                    k.handler.state = Some(args[1].clone());
                }
                self.stack.push(Frame::Handler(k.handler));
                self.stack.extend(k.frames);
                Ok(Control::Return(args[0].clone()))
            }
            _ => Err("value is not callable".into()),
        }
    }
    fn qualify_value(&self, value: Value, ty: &Type, env: &Env, ambient: bool) -> Value {
        match (value, ty) {
            (Value::Tuple(values), Type::Tuple(types)) => Value::Tuple(
                values
                    .into_iter()
                    .zip(types)
                    .map(|(v, t)| self.qualify_value(v, t, env, ambient))
                    .collect(),
            ),
            (
                Value::Data {
                    ty: name,
                    constructor,
                    mut fields,
                    resource_identity,
                },
                Type::Named(n, args),
            ) => {
                if let Some(a) = self.world.adts.get(n) {
                    let vars = a
                        .generics
                        .iter()
                        .zip(args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    if let Some(variant) = a.variants.iter().find(|v| v.name == constructor) {
                        for f in &variant.fields {
                            if let Some(v) = fields.remove(&f.name) {
                                fields.insert(
                                    f.name.clone(),
                                    self.qualify_value(v, &substitute(&f.ty, &vars), env, ambient),
                                );
                            }
                        }
                    }
                }
                Value::Data {
                    ty: name,
                    constructor,
                    fields,
                    resource_identity,
                }
            }
            (value, Type::Function { effects, .. }) => {
                self.bind_callable_evidence(value, effects, env, ambient)
            }
            (value, _) => value,
        }
    }
    fn bind_callable_evidence(
        &self,
        value: Value,
        effects: &Effects,
        env: &Env,
        ambient: bool,
    ) -> Value {
        let mut evidence = if ambient && effects.tail.is_some() {
            evidence_environment(env)
        } else {
            Env::new()
        };
        for e in &effects.instances {
            let bound = e
                .label
                .as_deref()
                .is_some_and(crate::check::is_scoped_capability);
            if !ambient && !bound {
                continue;
            }
            let key = if bound {
                format!("$static:{}", e.label.as_ref().unwrap())
            } else if let Some(label) = e.label.as_ref().filter(|l| !l.starts_with("$latent:")) {
                format!("$label:{label}")
            } else {
                format!("$effect:{}", e.name)
            };
            if let Some(id) = capability(env, &key) {
                evidence.insert(
                    format!("$effect:{}", e.name),
                    Slot::new(Value::Capability(id)),
                );
                if bound {
                    evidence.insert(key, Slot::new(Value::Capability(id)));
                } else if let Some(label) = &e.label {
                    evidence.insert(format!("$label:{label}"), Slot::new(Value::Capability(id)));
                }
                if let Value::Function(name) = &value
                    && let Some(f) = self.world.functions.get(name)
                {
                    for source in &f.effects.instances {
                        if source.name == e.name
                            && let Some(label) = &source.label
                        {
                            evidence.insert(
                                format!("$label:{label}"),
                                Slot::new(Value::Capability(id)),
                            );
                        }
                    }
                }
            }
        }
        if evidence.is_empty() {
            return value;
        }
        match value {
            Value::Closure(c) => {
                let mut c = (*c).clone();
                for (key, value) in evidence {
                    c.env.entry(key).or_insert(value);
                }
                Value::Closure(Rc::new(c))
            }
            Value::Function(_) => Value::Bound(Rc::new(BoundCallable {
                function: value,
                evidence,
            })),
            Value::Bound(bound) => {
                evidence.extend(bound.evidence.clone());
                Value::Bound(Rc::new(BoundCallable {
                    function: bound.function.clone(),
                    evidence,
                }))
            }
            _ => value,
        }
    }
    fn primitive_failure(
        &mut self,
        state: IrState,
        dest: u32,
        ty: Type,
        failure: Failure,
    ) -> Result<Control, String> {
        let env = evidence_environment(&state.env);
        self.stack.push(Frame::IrResume {
            state: Box::new(state),
            dest,
            ty,
        });
        self.raise_primitive(&env, failure)
    }
    /// Raise a primitive failure through the typed Fail instance in scope.
    fn raise_primitive(&mut self, env: &Env, failure: Failure) -> Result<Control, String> {
        let (ty, constructor) = match failure {
            Failure::Arith(crate::numeric::ArithFailure::Overflow) => {
                (crate::numeric::OVERFLOW_TYPE, crate::numeric::OVERFLOW_TYPE)
            }
            Failure::Arith(crate::numeric::ArithFailure::DivisionByZero) => {
                ("RuntimeError", "DivisionByZero")
            }
            Failure::IndexOutOfBounds => ("RuntimeError", "IndexOutOfBounds"),
        };
        let target = instance_capability(env, "Fail", &[Type::named(ty)]);
        self.perform(
            "Fail",
            None,
            "raise",
            vec![Value::Data {
                ty: ty.into(),
                constructor: constructor.into(),
                fields: BTreeMap::new(),
                resource_identity: None,
            }],
            vec![None],
            target,
        )
    }
    fn perform(
        &mut self,
        effect: &str,
        label: Option<&str>,
        op: &str,
        args: Vec<Value>,
        refs: Vec<Option<Slot>>,
        target: Option<u64>,
    ) -> Result<Control, String> {
        if effect == crate::regions::REGION_EFFECT && crate::regions::active(self.world) {
            return self.region_perform(op, args, target);
        }
        let index = self.stack.iter().rposition(|f| matches!(f, Frame::Handler(h) if h.effect.name == effect && target.map(|id|h.id == id).unwrap_or_else(|| label.is_none() || h.effect.label.as_deref() == label)));
        let Some(index) = index else {
            if let Some(effect) = target.and_then(|id| self.external.get(&id)).cloned() {
                return Ok(Control::External(ExternalRequest {
                    effect,
                    operation: op.into(),
                    arguments: args,
                    references: refs,
                }));
            }
            return Err(format!("unhandled effect {effect}::{op}"));
        };
        let frames = self.stack.split_off(index + 1);
        let Frame::Handler(h) = self.stack.pop().unwrap() else {
            unreachable!()
        };
        let clause = h
            .ops
            .iter()
            .find(|c| c.name == op)
            .cloned()
            .ok_or("handler lacks operation")?;
        let mut env = snapshot_environment(&h.env)?;
        let argument_count = args.len();
        let passes = self.world.effects[effect]
            .ops
            .iter()
            .find(|f| f.name == op)
            .ok_or("unknown effect operation")?
            .params
            .iter()
            .map(|p| p.pass)
            .collect::<Vec<_>>();
        let mut values = args;
        if let Some(state) = &h.state {
            values.push(state.clone());
        }
        values.push(Value::Continuation(Rc::new(RefCell::new(Some(
            self.suspend_continuation(frames, h)?,
        )))));
        if values.len() != clause.pats.len() {
            return Err("operation handler pattern arity mismatch".into());
        }
        let mut bindings = Env::new();
        let mut owned = Vec::new();
        for (i, (p, v)) in clause.pats.iter().zip(&values).enumerate() {
            let borrowed = i < argument_count && passes[i] != Pass::Sink;
            let bound = if borrowed {
                let slot = refs
                    .get(i)
                    .cloned()
                    .flatten()
                    .unwrap_or_else(|| Slot::new(v.clone()));
                bind_pattern_slot(p, &slot, &mut bindings)?
            } else {
                if let Some(trace) = &mut self.resource_trace {
                    trace_push(&mut owned, (p, v), trace.limits().max_value_nodes)
                        .map_err(|reason| trace.fail(reason, Some(p.span.clone())).to_string())?;
                }
                bind_pattern(p, v, &mut bindings)
            };
            if !bound {
                return Err("operation handler pattern mismatch".into());
            }
        }
        self.consume_owned_patterns(&owned)?;
        env.extend(bindings);
        Ok(self.lowered_control("handler_clause", clause.body, env))
    }
}
// Prepay every scheduled visit and depth before growing a traversal stack.
fn trace_child_depth(
    limits: ResourceTraceLimits,
    visited: usize,
    pending: usize,
    children: usize,
    depth: usize,
) -> Result<usize, ResourceTraceFailure> {
    if visited
        .checked_add(pending)
        .and_then(|n| n.checked_add(children))
        .is_none_or(|n| n > limits.max_value_nodes)
    {
        return Err(ResourceTraceFailure::ValueNodeLimit);
    }
    if children == 0 {
        return Ok(depth);
    }
    depth
        .checked_add(1)
        .filter(|d| *d <= limits.max_value_depth)
        .ok_or(ResourceTraceFailure::ValueDepthLimit)
}
fn trace_push<T>(values: &mut Vec<T>, value: T, max: usize) -> Result<(), ResourceTraceFailure> {
    if values.len() >= max {
        return Err(ResourceTraceFailure::ValueNodeLimit);
    }
    if values.len() == values.capacity() {
        let capacity = values
            .capacity()
            .checked_mul(2)
            .unwrap_or(max)
            .max(1)
            .min(max);
        values
            .try_reserve_exact(capacity - values.len())
            .map_err(|_| ResourceTraceFailure::Allocation)?;
    }
    values.push(value);
    Ok(())
}
fn place_slot(e: &Expr, env: &Env) -> Result<Slot, String> {
    match &e.kind {
        ExprKind::Name(n) => env
            .get(n)
            .cloned()
            .ok_or_else(|| format!("unknown place '{n}'")),
        ExprKind::Field(base, field) => {
            let mut s = place_slot(base, env)?;
            s.path.push(field.clone());
            Ok(s)
        }
        _ => Err("expression is not a place".into()),
    }
}
fn bind_pattern(p: &Pattern, value: &Value, env: &mut Env) -> bool {
    if let Some(choices) = p.alternatives() {
        for (_, choice) in choices {
            let mut bindings = Env::new();
            if bind_pattern(choice, value, &mut bindings) {
                env.extend(bindings);
                return true;
            }
        }
        return false;
    }
    match &p.kind {
        PatternKind::Wild => true,
        PatternKind::Bind(n) => {
            env.insert(n.clone(), Slot::new(value.clone()));
            true
        }
        PatternKind::Literal(l) => match (l, value) {
            (Literal::Int(a), Value::Int(b)) => *a == *b as i128,
            (Literal::Int(a), Value::UInt(b, _)) => *a == *b as i128,
            (Literal::Int(a), Value::SInt(b, _)) => *a == *b as i128,
            (Literal::Int(a), Value::Wide { .. }) => exact_of(value)
                .is_some_and(|(_, e)| e == crate::numeric::wide::Exact::from_i128(*a)),
            (Literal::WideInt(a), Value::Wide { .. }) => exact_of(value).is_some_and(|(_, e)| {
                e == crate::numeric::wide::Exact::of(crate::numeric::IntegerKind::U128, *a)
            }),
            (Literal::Float(a), Value::Float(b)) => a == b,
            (Literal::Float(a), Value::Float32(b)) => (*a as f32) == *b,
            (Literal::Bool(a), Value::Bool(b)) => a == b,
            (Literal::String(a), Value::String(b)) => a == b,
            _ => false,
        },
        PatternKind::Range { first, last } => {
            if let (Some(a), Some(b), Some((kind, v))) =
                (first.integer_value(), last.integer_value(), exact_of(value))
            {
                use crate::numeric::wide::compare;
                !compare(kind, v.pattern, a.pattern).is_lt()
                    && !compare(kind, v.pattern, b.pattern).is_gt()
            } else {
                false
            }
        }
        PatternKind::Tuple(ps) => {
            if let Value::Tuple(vs) = value {
                ps.len() == vs.len() && ps.iter().zip(vs).all(|(p, v)| bind_pattern(p, v, env))
            } else {
                false
            }
        }
        PatternKind::Constructor { name, fields, .. } => {
            if let Value::Data {
                constructor,
                fields: values,
                ..
            } = value
            {
                name.rsplit("::").next() == Some(constructor.as_str())
                    && fields
                        .iter()
                        .all(|(name, p)| values.get(name).is_some_and(|v| bind_pattern(p, v, env)))
            } else {
                false
            }
        }
    }
}
fn bind_pattern_slot(p: &Pattern, slot: &Slot, env: &mut Env) -> Result<bool, String> {
    if let Some(choices) = p.alternatives() {
        for (_, choice) in choices {
            let mut bindings = Env::new();
            if bind_pattern_slot(choice, slot, &mut bindings)? {
                env.extend(bindings);
                return Ok(true);
            }
        }
        return Ok(false);
    }
    let value = slot.get()?;
    if !bind_pattern(p, &value, &mut Env::new()) {
        return Ok(false);
    }
    match &p.kind {
        PatternKind::Bind(n) => {
            env.insert(n.clone(), slot.clone());
        }
        PatternKind::Tuple(ps) => {
            for (i, p) in ps.iter().enumerate() {
                let mut field = slot.clone();
                field.path.push(i.to_string());
                if !bind_pattern_slot(p, &field, env)? {
                    return Ok(false);
                }
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (n, p) in fields {
                let mut field = slot.clone();
                field.path.push(n.clone());
                if !bind_pattern_slot(p, &field, env)? {
                    return Ok(false);
                }
            }
        }
        _ => {}
    }
    Ok(true)
}
/// A primitive operation either fails with a raisable source failure or with
/// an internal evaluator error.
enum Fault {
    Raise(Failure),
    Error(String),
}
#[derive(Clone, Copy)]
enum Failure {
    Arith(crate::numeric::ArithFailure),
    IndexOutOfBounds,
}
impl From<String> for Fault {
    fn from(e: String) -> Self {
        Self::Error(e)
    }
}
impl From<&str> for Fault {
    fn from(e: &str) -> Self {
        Self::Error(e.into())
    }
}
impl From<Fault> for String {
    fn from(f: Fault) -> Self {
        match f {
            Fault::Error(e) => e,
            Fault::Raise(_) => "unraised primitive failure".into(),
        }
    }
}
/// The integer kind carried by a coerced runtime value.
/// `usize` and `isize` values are carried as `u64` and `i64` values: they
/// have the same width and semantics, and the checker keeps them apart.
fn value_kind(v: &Value) -> Option<(crate::numeric::IntegerKind, i128)> {
    use crate::numeric::IntegerKind as K;
    Some(match v {
        Value::Int(n) => (K::I64, *n as i128),
        Value::UInt(n, 8) => (K::U8, *n as i128),
        Value::UInt(n, 16) => (K::U16, *n as i128),
        Value::UInt(n, 32) => (K::U32, *n as i128),
        Value::UInt(n, _) => (K::U64, *n as i128),
        Value::SInt(n, 8) => (K::I8, *n as i128),
        Value::SInt(n, 16) => (K::I16, *n as i128),
        Value::SInt(n, 32) => (K::I32, *n as i128),
        Value::SInt(n, _) => (K::I64, *n as i128),
        _ => return None,
    })
}
/// An atomic operation `op` on `args` (the `Atomic[T]` receiver, then the
/// operands and orders): the cell's one element is updated in place, so
/// every copy of the receiver's sequence cell observes it.
fn atomic_call(op: crate::atomics::AtomicOp, args: &[Value]) -> Result<Value, String> {
    use crate::atomics::AtomicOp as A;
    let Some(Value::Data { fields, .. }) = args.first() else {
        return Err("atomic operation without an Atomic receiver".into());
    };
    let Some(Value::Seq(cell)) = fields.get("cell") else {
        return Err("atomic operation on a malformed Atomic cell".into());
    };
    let mut elements = cell.borrow_mut();
    let slot = elements
        .first_mut()
        .ok_or("atomic operation on an empty Atomic cell")?;
    let old = slot.clone();
    let operand = args.get(1).cloned().unwrap_or(Value::Bool(false));
    match op {
        A::Load => return Ok(old),
        A::Store => {
            *slot = operand;
            return Ok(Value::Tuple(vec![]));
        }
        A::CompareExchange => {
            let new = args
                .get(2)
                .cloned()
                .ok_or("compare_exchange without a new value")?;
            let same = match (value_kind(&old), value_kind(&operand)) {
                (Some((_, a)), Some((_, b))) => a == b,
                _ => matches!((&old, &operand), (Value::Bool(a), Value::Bool(b)) if a == b),
            };
            if same {
                *slot = new;
            }
            let constructor = if same { "Ok" } else { "Err" };
            return Ok(Value::Data {
                ty: "Result".into(),
                constructor: constructor.into(),
                fields: BTreeMap::from([("0".to_string(), old)]),
                resource_identity: None,
            });
        }
        _ => {}
    }
    *slot = match (&old, &operand) {
        (Value::Bool(a), Value::Bool(b)) => Value::Bool(match op {
            A::Swap => *b,
            A::FetchAnd => *a && *b,
            A::FetchOr => *a || *b,
            A::FetchXor => *a != *b,
            _ => return Err("arithmetic atomic operation on a bool cell".into()),
        }),
        _ => {
            let (Some((kind, a)), Some((_, b))) = (value_kind(&old), value_kind(&operand)) else {
                return Err("atomic operation on a non-integer cell".into());
            };
            integer_value(kind, op.rmw(kind, a, b).ok_or("not a read-modify-write")?)
        }
    };
    Ok(old)
}
/// The value of an untyped integer literal `n`: `i64` where it fits, then
/// `u64`, then a 128-bit pattern (only an `i128` or `u128` holds it; the
/// evaluator's coercion to the literal's checked type fixes the kind).
fn int_literal_value(n: i128) -> Value {
    if n > u64::MAX as i128 {
        Value::Wide {
            pattern: n as u128,
            signed: true,
        }
    } else if n > i64::MAX as i128 {
        Value::UInt(n as u64, 64)
    } else if n < i64::MIN as i128 {
        // Only an `i128` holds it (SH2 lane 2, #1174).
        Value::Wide {
            pattern: n as u128,
            signed: true,
        }
    } else {
        Value::Int(n as i64)
    }
}
/// The 128-bit kind and bit pattern of a `Value::Wide`.
fn wide_kind(v: &Value) -> Option<(crate::numeric::IntegerKind, u128)> {
    use crate::numeric::IntegerKind as K;
    match v {
        Value::Wide { pattern, signed } => {
            Some((if *signed { K::I128 } else { K::U128 }, *pattern))
        }
        _ => None,
    }
}
/// The kind and exact value of any integer value, 128-bit ones included.
fn exact_of(v: &Value) -> Option<(crate::numeric::IntegerKind, crate::numeric::wide::Exact)> {
    use crate::numeric::wide::Exact;
    if let Some((k, p)) = wide_kind(v) {
        return Some((k, Exact::of(k, p)));
    }
    value_kind(v).map(|(k, n)| (k, Exact::from_i128(n)))
}
/// The value of a 128-bit `kind` with bit pattern `pattern`.
fn wide_value(kind: crate::numeric::IntegerKind, pattern: u128) -> Value {
    Value::Wide {
        pattern,
        signed: kind.signed(),
    }
}
/// A value of `kind` from its exact value (or, for the 128-bit kinds, any
/// `i128` whose bit pattern is the value's).
fn integer_value(kind: crate::numeric::IntegerKind, n: i128) -> Value {
    if kind.wide() {
        wide_value(kind, n as u128)
    } else if kind.unsigned() {
        Value::UInt(n as u64, kind.bits())
    } else if kind.bits() < 64 {
        Value::SInt(n as i64, kind.bits())
    } else {
        Value::Int(n as i64)
    }
}
/// The value of `kind` whose 64-bit lane (or memory word) is `word`: its
/// low `bits(kind)` bits, read in `kind`'s representation.
pub fn integer_from_word(kind: crate::numeric::IntegerKind, word: u64) -> Value {
    integer_value(kind, kind.wrap(word as i128))
}
/// The value of `kind` whose bit pattern (zero-extended) is `pattern`: the
/// two words of an `i128` or `u128` (SH2 lane 2, #1174), or one word.
pub fn integer_from_pattern(kind: crate::numeric::IntegerKind, pattern: u128) -> Value {
    if kind.wide() {
        wide_value(kind, pattern)
    } else {
        integer_from_word(kind, pattern as u64)
    }
}
fn arith_fault(f: crate::numeric::ArithFailure) -> Fault {
    Fault::Raise(Failure::Arith(f))
}
/// The float environment of one operation (`vesper.float.ieee754/1`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct FloatMode {
    /// `eff [ConstDenorm]` code: subnormal operands and results flush to
    /// zero.
    flush: bool,
    /// A DetFloat program: canonicalising operations return the canonical
    /// NaN.
    canonical: bool,
}
/// Software flush-to-zero for `eff [ConstDenorm]` code: a subnormal float
/// becomes a zero of the same sign.
fn flush_value(mode: FloatMode, v: Value) -> Value {
    match v {
        Value::Float(x) if mode.flush => {
            Value::Float(crate::capability_effects::flush_subnormal(x))
        }
        Value::Float32(x) if mode.flush => {
            Value::Float32(crate::capability_effects::flush_subnormal_f32(x))
        }
        v => v,
    }
}
/// Whether the float operator or intrinsic `op` canonicalises a NaN result
/// in a DetFloat program, as Cranelift's NaN canonicalisation does: the
/// arithmetic operators, the math intrinsics but `abs`, and float-to-float
/// conversions. `%` (a library call), `-x` and bit reinterpretation do not.
fn canonicalizes(op: &str, operand: &Value) -> bool {
    use crate::numeric::float::{FloatConversion, FloatKind, float_conversion, math_intrinsic};
    match (op, operand) {
        ("+" | "-" | "*" | "/", Value::Float(_) | Value::Float32(_)) => true,
        _ if math_intrinsic(op).is_some() => math_intrinsic(op).is_some_and(|m| m.canonicalizes()),
        _ => match float_conversion(op) {
            Some((FloatConversion::Nearest | FloatConversion::Widen, to)) => match operand {
                Value::Float32(_) => to == FloatKind::F64,
                Value::Float(_) => to == FloatKind::F32,
                _ => false,
            },
            None => false,
        },
    }
}
fn canonical_value(mode: FloatMode, op: &str, operand: &Value, v: Value) -> Value {
    if !mode.canonical || !canonicalizes(op, operand) {
        return v;
    }
    match v {
        Value::Float(x) if x.is_nan() => Value::Float(f64::from_bits(0x7ff8_0000_0000_0000)),
        Value::Float32(x) if x.is_nan() => Value::Float32(f32::from_bits(0x7fc0_0000)),
        v => v,
    }
}
/// [`unary`], flushing subnormal operands and results when the mode says so
/// and canonicalising a NaN result in a DetFloat program.
fn unary_at(mode: FloatMode, op: &str, v: Value) -> Result<Value, Fault> {
    // Bit reinterpretation is exact: no flushing, as in native code.
    if crate::numeric::float::bits_intrinsic(op).is_some() {
        return unary(op, v);
    }
    let v = flush_value(mode, v);
    let result = unary(op, v.clone())?;
    // A unary minus of a value is a sign-bit operation.
    let result = if op == "-" {
        result
    } else {
        canonical_value(mode, op, &v, result)
    };
    Ok(flush_value(mode, result))
}
/// [`binary`], flushing subnormal operands and results when the mode says
/// so and canonicalising a NaN result in a DetFloat program.
fn binary_at(mode: FloatMode, op: &str, a: Value, b: Value) -> Result<Value, Fault> {
    let a = flush_value(mode, a);
    let result = binary(op, a.clone(), flush_value(mode, b))?;
    Ok(flush_value(mode, canonical_value(mode, op, &a, result)))
}
/// A math intrinsic applied to its operands (`fma` reaches it as a call).
fn math_at(
    mode: FloatMode,
    op: crate::numeric::float::MathOp,
    args: Vec<Value>,
) -> Result<Value, String> {
    let args: Vec<Value> = args.into_iter().map(|v| flush_value(mode, v)).collect();
    let floats = args
        .iter()
        .map(float_of)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| format!("'{}' requires float operands", op.name()))?;
    let result = op
        .apply(&floats)
        .ok_or_else(|| format!("invalid operands of '{}'", op.name()))?;
    let result = if mode.canonical && op.canonicalizes() {
        result.canonical()
    } else {
        result
    };
    Ok(flush_value(mode, value_of_float(result)))
}
fn float_of(v: &Value) -> Option<crate::numeric::float::Float> {
    use crate::numeric::float::Float;
    match v {
        Value::Float(x) => Some(Float::F64(*x)),
        Value::Float32(x) => Some(Float::F32(*x)),
        _ => None,
    }
}
fn value_of_float(f: crate::numeric::float::Float) -> Value {
    use crate::numeric::float::Float;
    match f {
        Float::F64(x) => Value::Float(x),
        Float::F32(x) => Value::Float32(x),
    }
}
/// The float intrinsics and conversions of one operand
/// (`vesper.float.ieee754/1`).
fn float_unary(op: &str, v: &Value) -> Option<Result<Value, Fault>> {
    use crate::numeric::float::*;
    if let Some(m) = math_intrinsic(op) {
        return Some(
            float_of(v)
                .and_then(|f| m.apply(&[f]))
                .map(value_of_float)
                .ok_or_else(|| Fault::from("invalid float intrinsic operand")),
        );
    }
    if let Some((_, to)) = float_conversion(op) {
        return Some(match (float_of(v), value_kind(v)) {
            (Some(f), _) => Ok(value_of_float(nearest_float(to, f))),
            (None, Some((_, n))) => Ok(value_of_float(integer_to_float(to, n))),
            _ => Err("invalid float conversion operand".into()),
        });
    }
    if let Some(k) = saturating_conversion(op) {
        return Some(
            float_of(v)
                .map(|f| integer_value(k, float_to_integer_saturating(k, f)))
                .ok_or_else(|| Fault::from("invalid saturating conversion operand")),
        );
    }
    if let Some((to_bits, kind)) = bits_intrinsic(op) {
        return Some(if to_bits {
            float_of(v)
                .map(|f| integer_value(kind.bits_kind(), f.to_bits() as i128))
                .ok_or_else(|| Fault::from("invalid to_bits operand"))
        } else {
            value_kind(v)
                .map(|(_, n)| value_of_float(Float::from_bits(kind, n as u64)))
                .ok_or_else(|| Fault::from("invalid from_bits operand"))
        });
    }
    if let Some((conversion, kind)) = crate::numeric::conversion(op)
        && let Some(f) = float_of(v)
    {
        return match conversion {
            crate::numeric::Conversion::Narrow => Some(
                float_to_integer_checked(kind, f)
                    .map(|n| integer_value(kind, n))
                    .map_err(arith_fault),
            ),
            crate::numeric::Conversion::Saturating => Some(Ok(integer_value(
                kind,
                float_to_integer_saturating(kind, f),
            ))),
            _ => None,
        };
    }
    None
}
fn unary(op: &str, v: Value) -> Result<Value, Fault> {
    if let Some(result) = float_unary(op, &v) {
        return result;
    }
    Ok(match (op, v) {
        ("-", Value::Float(n)) => Value::Float(-n),
        ("-", Value::Float32(n)) => Value::Float32(-n),
        ("!", Value::Bool(b)) => Value::Bool(!b),
        ("~", Value::Wide { pattern, signed }) => Value::Wide {
            pattern: !pattern,
            signed,
        },
        ("-", Value::Wide { pattern, signed }) => {
            let kind = wide_kind(&Value::Wide { pattern, signed }).unwrap().0;
            wide_value(
                kind,
                crate::numeric::wide::checked_neg(kind, pattern).ok_or(Fault::Raise(
                    Failure::Arith(crate::numeric::ArithFailure::Overflow),
                ))?,
            )
        }
        (name, v)
            if crate::numeric::conversion(name).is_some()
                && (wide_kind(&v).is_some()
                    || crate::numeric::conversion(name).unwrap().1.wide()) =>
        {
            let (conversion, to) = crate::numeric::conversion(name).unwrap();
            let (_, from) = exact_of(&v).ok_or("invalid conversion operand")?;
            let pattern =
                crate::numeric::wide::convert(conversion, to, from).map_err(arith_fault)?;
            if to.wide() {
                wide_value(to, pattern)
            } else {
                integer_value(
                    to,
                    crate::numeric::wide::Exact::of(to, pattern)
                        .to_i128()
                        .unwrap(),
                )
            }
        }
        ("~", v) => {
            let (kind, n) = value_kind(&v).ok_or("invalid unary operands")?;
            integer_value(kind, kind.not(n))
        }
        (name, v) if crate::numeric::conversion(name).is_some() => {
            let (conversion, to) = crate::numeric::conversion(name).unwrap();
            let (_, n) = value_kind(&v).ok_or("invalid conversion operand")?;
            integer_value(to, conversion.apply(to, n).map_err(arith_fault)?)
        }
        ("-", v) => {
            let (kind, n) = value_kind(&v).ok_or("invalid unary operands")?;
            integer_value(
                kind,
                kind.checked_neg(n).ok_or(Fault::Raise(Failure::Arith(
                    crate::numeric::ArithFailure::Overflow,
                )))?,
            )
        }
        _ => return Err("invalid unary operands".into()),
    })
}
/// Binary operators under `vesper.arith.checked/1`. Integer operands share a
/// kind; an untyped `Int` operand adopts its unsigned partner's kind.
fn binary(op: &str, a: Value, b: Value) -> Result<Value, Fault> {
    let op = crate::numeric::wrapping_operator(op).unwrap_or(op);
    if wide_kind(&a).is_some() || wide_kind(&b).is_some() {
        return wide_binary(op, &a, &b);
    }
    if let (Some((ak, x)), Some((bk, y))) = (value_kind(&a), value_kind(&b)) {
        // The amount of a shift or rotation keeps its own kind.
        if crate::numeric::is_shift(op) || crate::numeric::wrapping_shift(op).is_some() {
            return Ok(integer_value(ak, ak.shift(op, x, y).map_err(arith_fault)?));
        }
        if let Some(left) = crate::numeric::rotate_intrinsic(op) {
            return Ok(integer_value(ak, ak.rotate(left, x, y)));
        }
        let kind = if ak != crate::numeric::IntegerKind::I64 {
            ak
        } else {
            bk
        };
        let (x, y) = (kind.wrap(x), kind.wrap(y));
        return Ok(match op {
            "+" | "-" | "*" | "/" | "%" => integer_value(
                kind,
                kind.checked(op, x, y)
                    .map_err(|f| Fault::Raise(Failure::Arith(f)))?,
            ),
            _ if let Some(base) = crate::numeric::saturating_operator(op) => integer_value(
                kind,
                kind.saturating(base, x, y)
                    .ok_or("invalid saturating operator")?,
            ),
            _ if crate::numeric::wrapping_intrinsic(op).is_some() => integer_value(
                kind,
                kind.wrapping(crate::numeric::wrapping_intrinsic(op).unwrap(), x, y),
            ),
            _ if crate::capability_effects::bit_intrinsic(op).is_some() => integer_value(
                kind,
                crate::capability_effects::bitwise(op, kind, x, y).unwrap_or_default(),
            ),
            "&" | "|" | "^" => integer_value(kind, kind.bit(op, x, y).unwrap_or_default()),
            "==" => Value::Bool(x == y),
            "!=" => Value::Bool(x != y),
            "<" => Value::Bool(x < y),
            "<=" => Value::Bool(x <= y),
            ">" => Value::Bool(x > y),
            ">=" => Value::Bool(x >= y),
            _ => return Err("invalid integer operator".into()),
        });
    }
    if let Some(m) = crate::numeric::float::math_intrinsic(op)
        && let (Some(x), Some(y)) = (float_of(&a), float_of(&b))
    {
        return m
            .apply(&[x, y])
            .map(value_of_float)
            .ok_or_else(|| "invalid float intrinsic operands".into());
    }
    Ok(match (a, b) {
        (Value::Float32(a), Value::Float32(b)) => match op {
            "+" => Value::Float32(a + b),
            "-" => Value::Float32(a - b),
            "*" => Value::Float32(a * b),
            "/" => Value::Float32(a / b),
            "%" => Value::Float32(a % b),
            "==" => Value::Bool(a == b),
            "!=" => Value::Bool(a != b),
            "<" => Value::Bool(a < b),
            "<=" => Value::Bool(a <= b),
            ">" => Value::Bool(a > b),
            ">=" => Value::Bool(a >= b),
            _ => return Err("invalid float operator".into()),
        },
        (Value::Float(a), Value::Float(b)) => match op {
            "+" => Value::Float(a + b),
            "-" => Value::Float(a - b),
            "*" => Value::Float(a * b),
            "/" => Value::Float(a / b),
            "%" => Value::Float(a % b),
            "==" => Value::Bool(a == b),
            "!=" => Value::Bool(a != b),
            "<" => Value::Bool(a < b),
            "<=" => Value::Bool(a <= b),
            ">" => Value::Bool(a > b),
            ">=" => Value::Bool(a >= b),
            _ => return Err("invalid float operator".into()),
        },
        (Value::Bool(a), Value::Bool(b)) => match op {
            "&&" => Value::Bool(a && b),
            "||" => Value::Bool(a || b),
            "==" => Value::Bool(a == b),
            "!=" => Value::Bool(a != b),
            _ => return Err("invalid boolean operator".into()),
        },
        // Strings compare in byte order (§13 strings).
        (Value::String(a), Value::String(b)) => match op {
            "==" => Value::Bool(a == b),
            "!=" => Value::Bool(a != b),
            "<" => Value::Bool(a < b),
            "<=" => Value::Bool(a <= b),
            ">" => Value::Bool(a > b),
            ">=" => Value::Bool(a >= b),
            _ => return Err("invalid string operator".into()),
        },
        (a, b) if op == "==" || op == "!=" => {
            let eq = equal(&a, &b);
            Value::Bool(if op == "==" { eq } else { !eq })
        }
        _ => return Err("incompatible binary operands".into()),
    })
}
/// [`binary`] when an operand is an `i128` or `u128` (`numeric::wide`).
/// The amount of a shift or rotation keeps its own kind; an untyped `Int`
/// operand adopts its 128-bit partner's kind.
fn wide_binary(op: &str, a: &Value, b: &Value) -> Result<Value, Fault> {
    use crate::numeric::wide;
    let ((ak, ae), (bk, be)) = match (exact_of(a), exact_of(b)) {
        (Some(x), Some(y)) => (x, y),
        _ => return Err("invalid 128-bit operands".into()),
    };
    if crate::numeric::wrapping_shift(op).is_some() {
        // The low bits determine the residue for every supported width.
        let amount = (be.pattern % u128::from(ak.bits())) as i128;
        return Ok(match wide_kind(a) {
            Some((k, p)) => wide_value(
                k,
                k.shift(op, p as i128, amount).map_err(arith_fault)? as u128,
            ),
            None => {
                let (k, n) = value_kind(a).ok_or("invalid shift operand")?;
                integer_value(k, k.shift(op, n, amount).map_err(arith_fault)?)
            }
        });
    }
    if crate::numeric::is_shift(op) || crate::numeric::rotate_intrinsic(op).is_some() {
        // A rotation reads its amount modulo the width, which divides 128,
        // so the pattern's remainder mod 128 is exact for every kind (and
        // for every sign, two's complement being modulo 2^128).
        if let Some(left) = crate::numeric::rotate_intrinsic(op) {
            let amount = (be.pattern % 128) as i128;
            return Ok(match wide_kind(a) {
                Some((k, p)) => wide_value(k, wide::rotate(left, p, amount)),
                None => {
                    let (k, n) = value_kind(a).ok_or("invalid rotation operand")?;
                    integer_value(k, k.rotate(left, n, amount))
                }
            });
        }
        // A shift amount past the i128 domain is out of range either way.
        let amount = be.to_i128().unwrap_or(i128::MAX);
        return Ok(match wide_kind(a) {
            Some((k, p)) => {
                if !(0..128).contains(&amount) {
                    return Err(arith_fault(crate::numeric::ArithFailure::Overflow));
                }
                wide_value(
                    k,
                    wide::shift(k, op, p, amount as u32).map_err(arith_fault)?,
                )
            }
            None => {
                let (k, n) = value_kind(a).ok_or("invalid shift operand")?;
                integer_value(k, k.shift(op, n, amount).map_err(arith_fault)?)
            }
        });
    }
    let kind = if ak.wide() { ak } else { bk };
    let (x, y) = (ae.wrap(kind), be.wrap(kind));
    Ok(match op {
        "+" | "-" | "*" | "/" | "%" => {
            wide_value(kind, wide::checked(kind, op, x, y).map_err(arith_fault)?)
        }
        _ if let Some(base) = crate::numeric::saturating_operator(op) => wide_value(
            kind,
            kind.saturating(base, x as i128, y as i128)
                .ok_or("invalid saturating operator")? as u128,
        ),
        _ if crate::numeric::wrapping_intrinsic(op).is_some() => wide_value(
            kind,
            wide::wrapping(crate::numeric::wrapping_intrinsic(op).unwrap(), x, y),
        ),
        "&" | "|" | "^" => wide_value(kind, wide::bit(op, x, y).unwrap_or_default()),
        "==" => Value::Bool(x == y),
        "!=" => Value::Bool(x != y),
        "<" => Value::Bool(wide::compare(kind, x, y).is_lt()),
        "<=" => Value::Bool(wide::compare(kind, x, y).is_le()),
        ">" => Value::Bool(wide::compare(kind, x, y).is_gt()),
        ">=" => Value::Bool(wide::compare(kind, x, y).is_ge()),
        _ => return Err("invalid 128-bit integer operator".into()),
    })
}
fn equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Wide { .. }, Value::Wide { .. }) => wide_kind(a) == wide_kind(b),
        (Value::Int(a), Value::Int(b)) => a == b,
        // Aggregate elements can retain an untyped literal. Compare it in
        // its partner's kind, just as scalar equality does.
        (Value::Int(n), other) | (other, Value::Int(n)) => {
            if wide_kind(other).is_some() {
                return matches!(wide_binary("==", a, b), Ok(Value::Bool(true)));
            }
            value_kind(other).is_some_and(|(kind, x)| kind.wrap(i128::from(*n)) == x)
        }
        (Value::UInt(a, ab), Value::UInt(b, bb)) => a == b && ab == bb,
        (Value::SInt(a, ab), Value::SInt(b, bb)) => a == b && ab == bb,
        (Value::Float(a), Value::Float(b)) => a == b,
        (Value::Float32(a), Value::Float32(b)) => a == b,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Tuple(a), Value::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equal(a, b))
        }
        (
            Value::Data {
                constructor: a,
                fields: af,
                ..
            },
            Value::Data {
                constructor: b,
                fields: bf,
                ..
            },
        ) => {
            a == b
                && af.len() == bf.len()
                && af
                    .iter()
                    .all(|(n, a)| bf.get(n).is_some_and(|b| equal(a, b)))
        }
        _ => false,
    }
}

fn coerce_value(v: Value, t: &Type) -> Value {
    // An unsuffixed float literal checked as an f32 evaluates as an f64
    // and takes its f32 value here (`vesper.float.ieee754/1`).
    if let Value::Float(x) = v
        && crate::numeric::FloatKind::from_type(t) == Some(crate::numeric::FloatKind::F32)
    {
        return Value::Float32(x as f32);
    }
    let Some(kind) = crate::numeric::IntegerKind::from_type(t) else {
        return v;
    };
    if kind.wide() {
        return match exact_of(&v) {
            Some((_, e)) => wide_value(kind, e.wrap(kind)),
            None => v,
        };
    }
    match value_kind(&v) {
        Some((_, n)) => integer_value(kind, kind.wrap(n)),
        None => v,
    }
}

fn literal_value(literal: Literal, ty: &Type) -> Value {
    match literal {
        // A 128-bit constant takes the kind of its type, so i128 and
        // u128 literals keep their signedness.
        Literal::Int(n) => match crate::numeric::IntegerKind::from_type(ty) {
            Some(kind) if kind.wide() => integer_value(kind, n),
            _ => int_literal_value(n),
        },
        Literal::WideInt(n) => wide_value(crate::numeric::IntegerKind::U128, n),
        Literal::Float(n) => Value::Float(n),
        Literal::Bool(b) => Value::Bool(b),
        Literal::String(s) => Value::String(s),
        Literal::ByteString(bytes) => seq::byte_string(&bytes),
    }
}

/// Fold a checked scalar operation using the evaluator's width and
/// rounding rules. Arithmetic produces a canonical NaN when permitted.
pub(crate) fn constant_operation(
    op: &str,
    left: (Literal, &Type),
    right: Option<(Literal, &Type)>,
) -> Option<Literal> {
    let (literal, ty) = left;
    let left = coerce_value(literal_value(literal, ty), ty);
    let mode = FloatMode {
        flush: false,
        canonical: true,
    };
    let result = match right {
        Some((literal, ty)) => {
            let right = coerce_value(literal_value(literal, ty), ty);
            binary_at(mode, op, left, right)
        }
        None => unary_at(mode, op, left),
    }
    .ok()?;
    match result {
        Value::Int(n) | Value::SInt(n, _) => Some(Literal::Int(n.into())),
        Value::UInt(n, _) => Some(Literal::Int(n.into())),
        Value::Wide { pattern, signed } => Some(if signed {
            Literal::Int(pattern as i128)
        } else {
            Literal::int(pattern)
        }),
        Value::Float(n) => Some(Literal::Float(n)),
        Value::Float32(n) => Some(Literal::Float(n.into())),
        Value::Bool(b) => Some(Literal::Bool(b)),
        _ => None,
    }
}

fn snapshot_environment(env: &Env) -> Result<Env, String> {
    env.iter()
        .map(|(n, s)| Ok((n.clone(), Slot::new(s.get()?))))
        .collect()
}
fn handler_environment(env: &Env, ret: &Clause, ops: &[Clause]) -> Result<Env, String> {
    let mut free = crate::check::clause_free_names(ret);
    for op in ops {
        free.extend(crate::check::clause_free_names(op));
    }
    env.iter()
        .filter(|(n, _)| {
            free.contains(*n)
                || n.starts_with("$effect:")
                || n.starts_with("$label:")
                || n.starts_with("$static:")
        })
        .map(|(n, s)| Ok((n.clone(), Slot::new(s.get()?))))
        .collect()
}

fn capability(env: &Env, key: &str) -> Option<u64> {
    env.get(key).and_then(|s| s.get().ok()).and_then(|v| {
        if let Value::Capability(id) = v {
            Some(id)
        } else {
            None
        }
    })
}
/// A vtable as an evaluator value: its slot functions.
fn vtable_value(vtable: &crate::dyn_trait::VTable) -> Value {
    Value::Tuple(
        vtable
            .methods
            .iter()
            .map(|(m, _)| Value::Function(m.clone()))
            .collect(),
    )
}
/// The value, vtable and value cell of a boxed object (§7.3).
fn boxed_parts(v: &Value) -> Option<(Value, Value, Slot)> {
    match v {
        Value::Object { value, vtable } => Some((
            value.borrow().clone(),
            (**vtable).clone(),
            Slot {
                cell: value.clone(),
                path: vec![],
            },
        )),
        _ => None,
    }
}
/// The environment entry holding the vtable of the `dyn` parameter whose
/// hidden type parameter is `generic` (passed on like static evidence).
fn dyn_key(generic: &str) -> String {
    format!("$static:$dyn:{generic}")
}
impl Runtime<'_> {
    /// The slot function a call of vtable stub `stub` reaches from `caller`.
    fn dyn_slot(&mut self, stub: &str, caller: &Env) -> Result<String, String> {
        let (_, slot) = self.world.dyn_objects.stubs[stub].clone();
        let receiver = self
            .call_site
            .take()
            .and_then(|site| self.world.calls.get(&site))
            .and_then(|vars| vars.get("$Self").cloned())
            .ok_or("a vtable call lacks its receiver type")?;
        let table = caller
            .get(&dyn_key(receiver.name()))
            .ok_or("a vtable call lacks its object's vtable")?
            .get()?;
        match table {
            Value::Tuple(slots) => match slots.get(slot) {
                Some(Value::Function(f)) => Ok(f.clone()),
                _ => Err("a vtable lacks a slot".into()),
            },
            _ => Err("a vtable is not a table".into()),
        }
    }
}
fn evidence_environment(env: &Env) -> Env {
    env.iter()
        .filter(|(n, _)| {
            n.starts_with("$effect:") || n.starts_with("$label:") || n.starts_with("$static:")
        })
        .map(|(n, s)| (n.clone(), s.clone()))
        .collect()
}
fn handler_body_environment(mut env: Env, effect: &Effect, id: u64, static_label: &str) -> Env {
    env.insert(
        format!("$static:{static_label}"),
        Slot::new(Value::Capability(id)),
    );
    env.insert(
        format!("$effect:{}", effect.name),
        Slot::new(Value::Capability(id)),
    );
    if let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args) {
        env.insert(key, Slot::new(Value::Capability(id)));
    }
    if let Some(label) = &effect.label {
        env.insert(format!("$label:{label}"), Slot::new(Value::Capability(id)));
    }
    env
}
/// Typed instance selection (`vesper.arith.checked/1`): prefer the innermost
/// capability with exactly these concrete arguments, else the innermost by name.
fn instance_capability(env: &Env, effect: &str, args: &[Type]) -> Option<u64> {
    crate::numeric::instance_key(effect, args)
        .and_then(|key| capability(env, &key))
        .or_else(|| capability(env, &format!("$effect:{effect}")))
}
fn result_error(t: &Type) -> Option<Type> {
    match t {
        Type::Named(n, args) if n == "Result" && args.len() == 2 => Some(args[1].clone()),
        _ => None,
    }
}

impl Runtime<'_> {
    /// The slot of the sequence element an `inout` argument lends in place
    /// (an element view, §13): `arg` is the value of `s[i]` (`Get` or
    /// `SliceGet` of a sequence place), and the slot names element `i` of
    /// that sequence's cell, so the callee's writes reach the element.
    /// Binds `Some(x)` of an element view `match` (§13): `x` names the
    /// element in its sequence's cell, so an `inout` view's writes reach it.
    /// `false` when `value` is not an element view's `try_get`.
    fn element_view_bind(
        &self,
        function: &str,
        values: &BTreeMap<crate::ir::ValueId, Value>,
        env: &mut Env,
        pattern: &Pattern,
        value: crate::ir::ValueId,
    ) -> Result<bool, String> {
        use crate::seq::SeqOp;
        if self.world.element_views.is_empty() {
            return Ok(false);
        }
        let Some(f) = self.program.functions.get(function) else {
            return Ok(false);
        };
        let Some(def) = f
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .find(|i| i.dest == value)
        else {
            return Ok(false);
        };
        let crate::ir::Op::Seq {
            op: SeqOp::TryGet | SeqOp::Hoisted(crate::seq::Access::TryGet),
            args,
        } = &def.op
        else {
            return Ok(false);
        };
        if !self
            .world
            .element_views
            .contains_key(&(def.span.start, def.span.end))
        {
            return Ok(false);
        }
        let PatternKind::Constructor { name, fields, .. } = &pattern.kind else {
            return Ok(false);
        };
        let (true, Some((_, inner))) = (name.ends_with("Some"), fields.first()) else {
            return Ok(false);
        };
        let (Some(base), Some(index)) = (args.first(), args.get(1)) else {
            return Ok(false);
        };
        let index = match values.get(&index.value) {
            Some(Value::UInt(i, _)) => usize::try_from(*i).ok(),
            Some(Value::Int(i)) => usize::try_from(*i).ok(),
            _ => None,
        }
        .ok_or("an element view's index is not an integer")?;
        let (cell, start) = match values.get(&base.value) {
            Some(Value::Seq(cell)) => (cell.clone(), 0),
            Some(Value::Slice { seq, start, .. }) => (seq.clone(), *start),
            _ => return Err("an element view's receiver is not a sequence".into()),
        };
        let slot = Slot {
            cell: Rc::new(RefCell::new(Value::Seq(cell))),
            path: vec![element_segment(start + index)],
        };
        if !bind_pattern_slot(inner, &slot, env)? {
            return Err("IR binding pattern mismatch".into());
        }
        Ok(true)
    }
    fn element_ref(&self, state: &IrState, arg: &crate::ir::Argument) -> Option<Slot> {
        use crate::seq::SeqOp;
        if arg.pass != Pass::Inout {
            return None;
        }
        let f = self.program.functions.get(&state.function)?;
        let def = f
            .blocks
            .iter()
            .flat_map(|b| &b.instructions)
            .find(|i| i.dest == arg.value)?;
        let crate::ir::Op::Seq {
            op: SeqOp::Get | SeqOp::SliceGet | SeqOp::Hoisted(crate::seq::Access::Get),
            args,
        } = &def.op
        else {
            return None;
        };
        let (Some(base), Some(index)) = (args.first(), args.get(1)) else {
            return None;
        };
        let index = match state.values.get(&index.value)? {
            Value::UInt(i, _) => usize::try_from(*i).ok()?,
            Value::Int(i) => usize::try_from(*i).ok()?,
            _ => return None,
        };
        let (cell, start) = match state.values.get(&base.value)? {
            Value::Seq(cell) => (cell.clone(), 0),
            Value::Slice { seq, start, .. } => (seq.clone(), *start),
            _ => return None,
        };
        Some(Slot {
            cell: Rc::new(RefCell::new(Value::Seq(cell))),
            path: vec![element_segment(start + index)],
        })
    }
}
