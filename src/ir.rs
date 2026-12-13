//! Basic-block Place IR. Calls and effects carry ordered tokens. The PCG records
//! field-tree ancestry rather than treating an aggregate as one indivisible loan.
use crate::{
    ast::*,
    check::{Checked, Place, World},
};
use petgraph::{
    Direction,
    graph::{DiGraph, NodeIndex},
};
use serde::Serialize;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet},
};

#[path = "loops/ir.rs"]
mod loop_lowering;
#[path = "seq/ir.rs"]
mod seq_ir;

pub type ValueId = u32;
#[derive(Debug, Clone, Serialize)]
pub struct Argument {
    pub pass: Pass,
    pub value: ValueId,
    pub place: Option<Place>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Instruction {
    pub dest: ValueId,
    pub op: Op,
    pub ty: Type,
    pub span: Span,
    pub token: Option<(u32, u32)>,
    /// The checker could not prove this primitive operation total: it may
    /// raise `Fail[RuntimeError]` or `Fail[ArithOverflow]`. Fallible
    /// operations are ordered state-token actions and abortable frames.
    pub fallible: bool,
}
#[derive(Debug, Clone, Serialize)]
pub enum Op {
    Constant(Literal),
    Unit,
    Read {
        root: String,
        path: Vec<String>,
        pass: Pass,
        projections: Vec<Vec<String>>,
    },
    Bind {
        pattern: Pattern,
        value: ValueId,
    },
    Write {
        place: String,
        op: String,
        value: ValueId,
    },
    Unary(String, ValueId),
    Binary(String, ValueId, ValueId),
    Tuple(Vec<ValueId>),
    Data(String, Vec<(String, ValueId)>),
    /// Consume an owned temporary and transfer its selected field.
    Project(ValueId, String),
    Index(ValueId, ValueId),
    Call {
        callee: String,
        args: Vec<Argument>,
        types: Vec<Type>,
        capability: Option<String>,
    },
    Indirect {
        callee: ValueId,
        args: Vec<Argument>,
    },
    Try(ValueId),
    Closure {
        expr: Expr,
        aliases: BTreeMap<String, String>,
        moves: Vec<Place>,
    },
    Handle {
        state_value: Option<ValueId>,
        expr: Expr,
        aliases: BTreeMap<String, String>,
        moves: Vec<Place>,
    },
    /// A total vector operation (§14.3, lane 28) on its by-value operands.
    /// Backends that do not know an operation reject it with a typed error.
    Vector {
        op: crate::vector::VectorOp,
        args: Vec<ValueId>,
    },
    /// Cache-conscious AoSoA tiled sequence operation (§12.5).
    Tiled {
        op: crate::tiled::TiledOp,
        args: Vec<Argument>,
        capability: Option<String>,
    },
    /// Growable `ChunkSeq[T]` or borrowed `Slice[T]` operation (§13).
    Seq {
        op: crate::seq::SeqOp,
        args: Vec<Argument>,
    },
    /// Zero-RC Functional-But-In-Place `Box[T]` allocation / slot reuse (§12.4).
    Fip {
        op: crate::fip::FipOp,
        args: Vec<Argument>,
    },
    /// The first instruction of a loop header, the target of the loop's
    /// back edges ([`crate::loops`]). Its value is `Unit`. A backend that
    /// needs an acyclic CFG refuses it.
    Loop,
    /// `return value`: leaves the function or closure lowered as `owner`
    /// (this graph, or the one enclosing this handled body) with `value`.
    /// Its block ends `Unreachable`.
    Exit {
        value: ValueId,
        owner: String,
    },
}
#[derive(Debug, Clone, Serialize)]
pub enum Terminator {
    Return(ValueId),
    Jump {
        block: usize,
        args: Vec<ValueId>,
    },
    Branch {
        condition: ValueId,
        yes: usize,
        no: usize,
    },
    Match {
        value: ValueId,
        arms: Vec<(Pattern, usize)>,
    },
    Unreachable,
}

impl Terminator {
    /// Visit control-flow edges in emission order, including repeated targets.
    pub(crate) fn for_each_target(&self, mut visit: impl FnMut(usize)) {
        match self {
            Self::Jump { block, .. } => visit(*block),
            Self::Branch { yes, no, .. } => {
                visit(*yes);
                visit(*no);
            }
            Self::Match { arms, .. } => {
                for (_, target) in arms {
                    visit(*target);
                }
            }
            Self::Return(_) | Self::Unreachable => {}
        }
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct Block {
    pub entry_token: u32,
    pub incoming_tokens: Vec<(usize, u32)>,
    pub outgoing_token: u32,
    pub params: Vec<ValueId>,
    pub instructions: Vec<Instruction>,
    pub terminator: Terminator,
}
#[derive(Debug, Clone, Serialize)]
pub struct FunctionIr {
    #[serde(skip_serializing_if = "FissionFrame::is_empty")]
    pub fission: FissionFrame,
    pub name: String,
    pub params: Vec<Param>,
    pub result: Type,
    pub effects: Effects,
    pub bounds: BTreeMap<String, Mode>,
    pub external_captures: BTreeSet<String>,
    pub blocks: Vec<Block>,
    pub values: BTreeMap<ValueId, Type>,
    pub locals: BTreeMap<String, Type>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fip_call_slots: BTreeMap<ValueId, crate::fip::CallSlot>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub fip_join_slots: BTreeMap<usize, Vec<crate::fip::FipJoinSlot>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub box_drops_before_inst: BTreeMap<usize, Vec<(usize, crate::fip::FipDrop)>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub box_drops_after_inst: BTreeMap<usize, Vec<(usize, crate::fip::FipDrop)>>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub box_drops_before_term: BTreeMap<usize, Vec<crate::fip::FipDrop>>,
}
/// Stage 4. The same bytes can serve disjoint suspension points. Each
/// pad's offsets refer to the aligned subframe, never to CPU stack slots.
#[derive(Debug, Clone, Default, Serialize)]
pub struct FissionFrame {
    pub bytes: u64,
    pub pads: BTreeMap<ValueId, LandingPad>,
}

#[derive(Debug, Clone, Serialize)]
pub struct LandingPad {
    pub steps: Vec<crate::check::fission::ReapStep>,
    pub storage: Vec<EscrowSubFrame>,
}

#[derive(Debug, Clone, Serialize)]
pub struct EscrowSubFrame {
    pub place: Place,
    pub offset: u64,
    pub bytes: u64,
}

impl EscrowSubFrame {
    /// The native place's storage for the lifetime of this lease. A
    /// detached cell has no CPU lease until the terminal completion.
    pub fn project<'a, T>(
        &self,
        cell: &'a mut vesper_fiber_abi::escrow::EscrowCell<T>,
    ) -> Option<&'a mut [u8]> {
        let start = usize::try_from(self.offset).ok()?;
        let end = usize::try_from(self.offset.checked_add(self.bytes)?).ok()?;
        cell.payload().get_mut(start..end)
    }
}

impl LandingPad {
    pub(crate) fn valid_layout(&self, capacity: u64) -> bool {
        let mut end = 0;
        for slot in &self.storage {
            if slot.offset != end || slot.bytes == 0 {
                return false;
            }
            let Some(next) = end.checked_add(slot.bytes) else {
                return false;
            };
            end = next;
        }
        let mut loans = self.steps.iter().flat_map(|s| &s.escrow);
        end <= capacity
            && loans.clone().count() == self.storage.len()
            && loans.all(|loan| {
                self.storage
                    .iter()
                    .any(|s| s.place == loan.place && s.bytes == loan.bytes)
            })
            && self
                .steps
                .windows(2)
                .all(|pair| pair[0].acquired >= pair[1].acquired)
    }
}

impl FissionFrame {
    /// Prologue storage for a worker running this function. Frames with
    /// only synchronous compensation need no cell or ring.
    pub fn admit<T>(
        &self,
        fibers: usize,
        limit: usize,
        init: impl FnMut() -> T,
    ) -> Option<vesper_fiber_abi::escrow::EscrowPool<T>> {
        if !self.pads.values().all(|p| p.valid_layout(self.bytes)) {
            return None;
        }
        vesper_fiber_abi::escrow::EscrowPool::admit(
            self.bytes.try_into().ok()?,
            fibers,
            limit,
            init,
        )
    }

    pub fn is_empty(&self) -> bool {
        self.pads.is_empty()
    }

    fn lower(
        &mut self,
        dest: ValueId,
        slice: &[crate::check::fission::ReapStep],
        names: &BTreeMap<String, String>,
    ) {
        let rename = |n: &mut String| {
            if let Some(slot) = names.get(n) {
                n.clone_from(slot);
            }
        };
        let mut steps = slice.to_vec();
        let mut storage = Vec::new();
        for step in &mut steps {
            rename(&mut step.ticket);
            for arg in &mut step.arguments {
                rename(&mut arg.root);
            }
            for loan in &mut step.escrow {
                rename(&mut loan.place.root);
                storage.push(EscrowSubFrame {
                    place: loan.place.clone(),
                    offset: 0,
                    bytes: loan.bytes,
                });
            }
        }
        // Pack the most aligned ranges first. The size of each inline
        // value is a multiple of its alignment. This keeps the subframe
        // naturally aligned with no padding charged to the byte grade.
        // Compensation order remains independent of storage order.
        storage.sort_by_key(|s| std::cmp::Reverse(s.bytes.trailing_zeros()));
        let mut offset = 0;
        for slot in &mut storage {
            slot.offset = offset;
            offset += slot.bytes;
        }
        self.bytes = self.bytes.max(offset);
        self.pads.insert(dest, LandingPad { steps, storage });
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Program {
    pub functions: BTreeMap<String, FunctionIr>,
}

#[derive(Debug, Clone, Default)]
pub struct PlaceGraph {
    pub graph: DiGraph<String, ()>,
    pub nodes: BTreeMap<String, NodeIndex>,
}
impl PlaceGraph {
    pub fn insert(&mut self, p: &Place) -> NodeIndex {
        let mut name = p.root.clone();
        let mut parent = if let Some(n) = self.nodes.get(&name) {
            *n
        } else {
            let n = self.graph.add_node(name.clone());
            self.nodes.insert(name.clone(), n);
            n
        };
        for field in &p.path {
            name.push('.');
            name.push_str(field);
            let child = if let Some(n) = self.nodes.get(&name) {
                *n
            } else {
                let n = self.graph.add_node(name.clone());
                self.nodes.insert(name.clone(), n);
                self.graph.add_edge(parent, n, ());
                n
            };
            parent = child;
        }
        parent
    }
    pub fn overlaps(&self, a: &Place, b: &Place) -> bool {
        let (Some(a), Some(b)) = (self.nodes.get(&a.display()), self.nodes.get(&b.display()))
        else {
            return a.overlaps(b);
        };
        a == b
            || petgraph::algo::has_path_connecting(&self.graph, *a, *b, None)
            || petgraph::algo::has_path_connecting(&self.graph, *b, *a, None)
    }
    pub fn roots(&self) -> Vec<&str> {
        self.graph
            .node_indices()
            .filter(|n| {
                self.graph
                    .neighbors_directed(*n, Direction::Incoming)
                    .next()
                    .is_none()
            })
            .map(|n| self.graph[n].as_str())
            .collect()
    }
}
pub fn lower(checked: &Checked) -> Program {
    lower_world(&checked.world)
}
pub fn lower_world(world: &World) -> Program {
    lower_functions(world, world.functions.values())
}

/// Lower the selected top-level bodies and the nested functions they create.
/// Name and type lookup still uses the original checked world.
pub(crate) fn lower_functions<'a>(
    world: &World,
    functions: impl IntoIterator<Item = &'a Function>,
) -> Program {
    lower_bodies(
        world,
        functions.into_iter().filter(|function| {
            crate::arrays::scalar_constant(function).is_none()
                && !world
                    .constant_tables
                    .get(&function.name)
                    .is_some_and(|table| table.copy)
        }),
    )
}

/// The Vesper Wasm emitter evaluates table initializers as straight-line IR.
/// Supply just the omitted bodies referenced by its input, including tables
/// referenced by another initializer. They do not become callable exports.
pub fn include_wasm_table_initializers(world: &World, program: &mut Program) {
    fn references(program: &Program) -> BTreeSet<String> {
        program
            .functions
            .values()
            .flat_map(|f| &f.blocks)
            .flat_map(|block| &block.instructions)
            .filter_map(|inst| match &inst.op {
                Op::Call { callee, .. } => crate::arrays::table_function(callee),
                _ => None,
            })
            .collect()
    }
    if world.constant_tables.is_empty() {
        return;
    }
    let mut pending = references(program);
    while let Some(name) = pending.pop_first() {
        if program.functions.contains_key(&name) {
            continue;
        }
        if let Some(function) = world.functions.get(&name) {
            let bodies = lower_bodies(world, [function]);
            pending.extend(references(&bodies));
            program.functions.extend(bodies.functions);
        }
    }
}

fn lower_bodies<'a>(world: &World, functions: impl IntoIterator<Item = &'a Function>) -> Program {
    let mut program = Program::default();
    let mut pending = functions
        .into_iter()
        .cloned()
        .map(|f| {
            let caps = f
                .effects
                .instances
                .iter()
                .filter_map(|e| e.label.clone().map(|l| (l, e.name.clone())))
                .collect();
            (f, BTreeSet::new(), caps)
        })
        .collect::<Vec<_>>();
    let mut owners: BTreeMap<String, String> = BTreeMap::new();
    while let Some((f, external_captures, capabilities)) = pending.pop() {
        if program.functions.contains_key(&f.name) {
            continue;
        }
        if let Some(body) = &f.body {
            let mut l = Lower {
                fission: FissionFrame::default(),
                blocks: vec![block()],
                current: 0,
                next: 0,
                token: 0,
                types: &world.types,
                world,
                values: BTreeMap::new(),
                locals: f
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.ty.clone()))
                    .collect(),
                names: f
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), p.name.clone()))
                    .collect(),
                generics: f.generics.clone(),
                permissions: f
                    .params
                    .iter()
                    .map(|p| (p.name.clone(), (p.pass, p.projections.clone())))
                    .collect(),
                nested: vec![],
                capabilities,
                owner: owners
                    .get(&f.name)
                    .cloned()
                    .unwrap_or_else(|| f.name.clone()),
                loops: vec![],
                owners: BTreeMap::new(),
            };
            let value = l.expr(body);
            l.blocks[l.current].terminator = Terminator::Return(value);
            owners.extend(std::mem::take(&mut l.owners));
            pending.extend(l.nested);
            program.functions.insert(
                f.name.clone(),
                FunctionIr {
                    fission: l.fission,
                    name: f.name.clone(),
                    params: f.params.clone(),
                    result: f.result.clone(),
                    effects: f.effects.clone(),
                    bounds: f
                        .generics
                        .iter()
                        .filter(|g| !g.row)
                        .map(|g| (g.name.clone(), g.bound))
                        .collect(),
                    external_captures,
                    blocks: l.blocks,
                    values: l.values,
                    locals: l.locals,
                    fip_call_slots: BTreeMap::new(),
                    fip_join_slots: BTreeMap::new(),
                    box_drops_before_inst: BTreeMap::new(),
                    box_drops_after_inst: BTreeMap::new(),
                    box_drops_before_term: BTreeMap::new(),
                },
            );
        }
    }
    thread_tokens(&mut program);
    program
}
fn block() -> Block {
    Block {
        entry_token: 0,
        incoming_tokens: vec![],
        outgoing_token: 0,
        params: vec![],
        instructions: vec![],
        terminator: Terminator::Unreachable,
    }
}
/// Whether an instruction consumes and produces state-token evidence: writes,
/// ownership binds, calls, handlers and every potentially failing primitive.
pub fn state_action(i: &Instruction) -> bool {
    matches!(
        i.op,
        Op::Bind { .. }
            | Op::Write { .. }
            | Op::Call { .. }
            | Op::Indirect { .. }
            | Op::Try(_)
            | Op::Handle { .. }
            | Op::Closure { .. }
            | Op::Index(..)
            | Op::Tiled { .. }
            | Op::Seq { .. }
            | Op::Fip { .. }
            | Op::Exit { .. }
    ) || i.fallible
        || matches!(&i.op, Op::Binary(op, ..) if matches!(op.as_str(), "/" | "%" | "<<" | ">>"))
}
/// Give each CFG merge a state-token parameter and attach predecessor evidence.
/// Reads observe a token; writes, ownership binds and calls produce fresh ones.
pub fn thread_tokens(program: &mut Program) {
    let _ = thread_tokens_canonical(program);
}

/// Whether the generated tokens need no additional evidence check. The
/// numbering and incoming edges are canonical by construction, except when
/// a read also changes state or the state-token ID space is exhausted.
pub(crate) fn thread_tokens_canonical(program: &mut Program) -> bool {
    let mut canonical = true;
    for f in program.functions.values_mut() {
        canonical &= u32::try_from(f.blocks.len()).is_ok();
        let mut next = f.blocks.len() as u32;
        for (id, b) in f.blocks.iter_mut().enumerate() {
            b.entry_token = id as u32;
            b.incoming_tokens.clear();
            let mut current = b.entry_token;
            for i in &mut b.instructions {
                let observation = matches!(i.op, Op::Read { .. });
                let action = state_action(i);
                i.token = if action {
                    let output = next;
                    next += 1;
                    canonical &= !observation && next != 0;
                    let input = current;
                    current = output;
                    Some((input, output))
                } else if observation {
                    Some((current, current))
                } else {
                    None
                };
            }
            b.outgoing_token = current;
        }
        for source in 0..f.blocks.len() {
            let (before, rest) = f.blocks.split_at_mut(source);
            let (block, after) = rest.split_first_mut().expect("source block exists");
            let token = block.outgoing_token;
            block.terminator.for_each_target(|target| {
                let incoming = match target.cmp(&source) {
                    Ordering::Less => &mut before[target].incoming_tokens,
                    Ordering::Equal => &mut block.incoming_tokens,
                    Ordering::Greater => &mut after[target - source - 1].incoming_tokens,
                };
                incoming.push((source, token));
            });
        }
    }
    canonical
}
struct Lower<'a> {
    fission: FissionFrame,
    blocks: Vec<Block>,
    current: usize,
    next: u32,
    token: u32,
    types: &'a TypeMap,
    world: &'a World,
    names: BTreeMap<String, String>,
    locals: BTreeMap<String, Type>,
    values: BTreeMap<ValueId, Type>,
    capabilities: BTreeMap<String, String>,
    generics: Vec<Generic>,
    permissions: BTreeMap<String, (Pass, Vec<Vec<String>>)>,
    nested: Vec<(Function, BTreeSet<String>, BTreeMap<String, String>)>,
    /// The function or closure a `return` here leaves (see [`Op::Exit`]).
    owner: String,
    /// Enclosing loops, innermost last.
    loops: Vec<loop_lowering::LoopTarget>,
    /// Owners of the handled bodies nested here.
    owners: BTreeMap<String, String>,
}

/// A source match row as a dispatch arm: like [`Lower::rename_pattern`],
/// a checked literal's integer or float kind is dropped so the arm compares
/// as the plain literal (the IR word format does not carry the kinds).
fn dispatch_pattern(p: &Pattern) -> Pattern {
    let mut p = p.clone();
    clear_literal_kinds(&mut p);
    p
}

fn clear_literal_kinds(p: &mut Pattern) {
    p.integer_kind = None;
    p.float_kind = None;
    match &mut p.kind {
        PatternKind::Tuple(ps) => ps.iter_mut().for_each(clear_literal_kinds),
        PatternKind::Constructor { fields, .. } => {
            fields.iter_mut().for_each(|(_, f)| clear_literal_kinds(f));
        }
        PatternKind::Range { first, last } => {
            clear_literal_kinds(first);
            clear_literal_kinds(last);
        }
        PatternKind::Wild | PatternKind::Bind(_) | PatternKind::Literal(_) => {}
    }
}

impl Lower<'_> {
    fn capture_params(&self, names: BTreeSet<String>, borrowed: bool, span: &Span) -> Vec<Param> {
        names
            .into_iter()
            .filter_map(|name| {
                self.names.get(&name).and_then(|slot| {
                    self.locals.get(slot).map(|ty| {
                        let (pass, projections) = if borrowed {
                            self.permissions
                                .get(slot)
                                .cloned()
                                .unwrap_or((Pass::Sink, vec![]))
                        } else {
                            (Pass::Sink, vec![])
                        };
                        Param {
                            projection_passes: vec![],
                            name,
                            ty: ty.clone(),
                            pass,
                            projections,
                            span: span.clone(),
                        }
                    })
                })
            })
            .collect()
    }
    fn add_nested(
        &mut self,
        kind: &str,
        body: &Expr,
        params: Vec<Param>,
        result: Type,
        effects: Effects,
        external: bool,
    ) {
        let captures = if external {
            params
                .iter()
                .filter(|p| p.pass == Pass::Sink)
                .map(|p| p.name.clone())
                .collect()
        } else {
            BTreeSet::new()
        };
        if kind == "handler_body" {
            self.owners
                .insert(nested_name(kind, &body.span), self.owner.clone());
        }
        self.nested.push((
            Function {
                name: nested_name(kind, &body.span),
                fip: false,
                params,
                result,
                effects,
                generics: self.generics.clone(),
                body: Some(body.clone()),
                span: body.span.clone(),
            },
            captures,
            self.capabilities.clone(),
        ));
    }
    fn prepare_nested(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Closure { params, body, .. } => {
                let mut names = crate::check::free_names(body);
                for p in params {
                    names.remove(&p.name);
                }
                let mut captured = self.capture_params(names, false, &e.span);
                if let Some(Type::Function {
                    params: typed,
                    result,
                    effects,
                    ..
                }) = self.types.get(&(e.span.start, e.span.end))
                {
                    let mut actual = params.clone();
                    for (p, (pass, t)) in actual.iter_mut().zip(typed) {
                        p.pass = *pass;
                        p.ty = t.clone();
                    }
                    captured.extend(actual);
                    self.add_nested(
                        "closure",
                        body,
                        captured,
                        *result.clone(),
                        effects.clone(),
                        false,
                    );
                }
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                let body_type = self
                    .types
                    .get(&(body.span.start, body.span.end))
                    .cloned()
                    .unwrap_or(Type::Infer);
                let output = self
                    .types
                    .get(&(e.span.start, e.span.end))
                    .cloned()
                    .unwrap_or(Type::Infer);
                let outgoing = self
                    .world
                    .handler_effects
                    .get(&(e.span.start, e.span.end))
                    .cloned()
                    .unwrap_or_default();
                let captured =
                    self.capture_params(crate::check::free_names(body), true, &body.span);
                let outer_capabilities = self.capabilities.clone();
                if let Some(label) = &effect.label {
                    self.capabilities.insert(label.clone(), effect.name.clone());
                }
                self.add_nested(
                    "handler_body",
                    body,
                    captured,
                    body_type.clone(),
                    outgoing.clone(),
                    true,
                );
                self.capabilities = outer_capabilities;
                let state_type = state
                    .as_ref()
                    .and_then(|(_, s)| self.types.get(&(s.span.start, s.span.end)))
                    .cloned()
                    .unwrap_or_else(Type::unit);
                let ret_type = if state.is_some() {
                    Type::Tuple(vec![body_type, state_type.clone()])
                } else {
                    body_type
                };
                let mut ret_params = self.capture_params(
                    crate::check::clause_free_names(ret),
                    false,
                    &ret.body.span,
                );
                pattern_params(
                    self.world,
                    &ret.pats[0],
                    &ret_type,
                    Pass::Sink,
                    &mut ret_params,
                );
                self.add_nested(
                    "handler_clause",
                    &ret.body,
                    ret_params,
                    output.clone(),
                    outgoing.clone(),
                    false,
                );
                if let Some(decl) = self.world.effects.get(&effect.name) {
                    let vars = decl
                        .generics
                        .iter()
                        .zip(&effect.args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    for clause in ops {
                        let Some(sig) = decl.ops.iter().find(|f| f.name == clause.name) else {
                            continue;
                        };
                        let mut ps = self.capture_params(
                            crate::check::clause_free_names(clause),
                            false,
                            &clause.body.span,
                        );
                        for (p, param) in clause.pats.iter().zip(&sig.params) {
                            pattern_params(
                                self.world,
                                p,
                                &substitute(&param.ty, &vars),
                                param.pass,
                                &mut ps,
                            );
                            if let PatternKind::Bind(n) = &p.kind
                                && let Some(p) = ps.iter_mut().find(|p| &p.name == n)
                            {
                                p.projections.clone_from(&param.projections);
                                p.projection_passes.clone_from(&param.projection_passes);
                            }
                        }
                        let mut index = sig.params.len();
                        if state.is_some() {
                            if let Some(p) = clause.pats.get(index) {
                                pattern_params(self.world, p, &state_type, Pass::Sink, &mut ps);
                            }
                            index += 1;
                        }
                        let mut kparams = vec![(Pass::Sink, substitute(&sig.result, &vars))];
                        if state.is_some() {
                            kparams.push((Pass::Sink, state_type.clone()));
                        }
                        let ktype = Type::Function {
                            params: kparams,
                            result: Box::new(output.clone()),
                            effects: outgoing.clone(),
                            mode: if decl.linear
                                || clause.pats.get(index).is_some_and(|p| {
                                    self.world
                                        .fission
                                        .continuations
                                        .contains(&crate::check::fission::site(&p.span))
                                }) {
                                Mode::Linear
                            } else {
                                Mode::Affine
                            },
                        };
                        if let Some(p) = clause.pats.get(index) {
                            pattern_params(self.world, p, &ktype, Pass::Sink, &mut ps);
                        }
                        self.add_nested(
                            "handler_clause",
                            &clause.body,
                            ps,
                            output.clone(),
                            outgoing.clone(),
                            false,
                        );
                    }
                }
            }
            _ => {}
        }
    }
    fn fresh(&mut self) -> u32 {
        let n = self.next;
        self.next += 1;
        n
    }
    /// The checked vector operation a reserved path call denotes.
    fn vector_op(
        &self,
        name: &str,
        types: &[Type],
        args: &[Arg],
        e: &Expr,
    ) -> Option<crate::vector::VectorOp> {
        let ty = |e: &Expr| {
            self.types
                .get(&(e.span.start, e.span.end))
                .cloned()
                .unwrap_or(Type::Infer)
        };
        let exprs = args.iter().map(|a| &a.expr).collect::<Vec<_>>();
        let arg_types = exprs.iter().map(|e| ty(e)).collect::<Vec<_>>();
        crate::vector::VectorOp::resolve(name, types, &exprs, &arg_types, &ty(e))
    }
    fn emit(&mut self, op: Op, e: &Expr, effect: bool) -> u32 {
        let dest = self.fresh();
        let token = if effect {
            let old = self.token;
            self.token += 1;
            Some((old, self.token))
        } else {
            None
        };
        let mut ty = crate::numeric::default_type(
            self.types
                .get(&(e.span.start, e.span.end))
                .unwrap_or(&Type::Infer),
        );
        if ty == Type::Infer
            && let Op::Read { root, path, .. } = &op
            && let Some(root_ty) = self.locals.get(root)
            && let Some(t) = self.world.field(root_ty, path)
        {
            ty = crate::numeric::default_type(&t);
        }
        if matches!(op, Op::Bind { .. } | Op::Write { .. } | Op::Loop) {
            ty = Type::unit();
        }
        let key = (e.span.start, e.span.end);
        if effect
            && !matches!(op, Op::Bind { .. } | Op::Read { .. })
            && let Some(slice) = self.world.fission.slices.get(&key)
        {
            self.fission.lower(dest, slice, &self.names);
        }
        let fallible = matches!(
            op,
            Op::Binary(..) | Op::Unary(..) | Op::Write { .. } | Op::Index(..) | Op::Seq { .. }
        ) && (self.world.partial_ops.contains(&key)
            || self.world.overflow_ops.contains(&key));
        self.values.insert(dest, ty.clone());
        self.blocks[self.current].instructions.push(Instruction {
            dest,
            op,
            ty,
            span: e.span.clone(),
            token,
            fallible,
        });
        dest
    }
    fn new_block(&mut self) -> usize {
        let n = self.blocks.len();
        self.blocks.push(block());
        n
    }
    fn place(&self, e: &Expr) -> Option<Place> {
        let mut p = Place::from_expr(e)?;
        p.root = self.names.get(&p.root)?.clone();
        for field in &mut p.path {
            if let Some(name) = crate::check::out_index(field) {
                *field = crate::check::out_indexed(self.names.get(name)?);
            }
        }
        Some(p)
    }
    fn rename_pattern(&mut self, p: &Pattern, ty: &Type) -> Pattern {
        self.rename_pattern_with_slots(p, ty, None)
    }

    fn rename_pattern_with_slots(
        &mut self,
        p: &Pattern,
        ty: &Type,
        slots: Option<&BTreeMap<String, String>>,
    ) -> Pattern {
        let mut p = p.clone();
        // Lower a checked constant to the same IR comparison as a literal.
        p.integer_kind = None;
        p.float_kind = None;
        match &mut p.kind {
            PatternKind::Bind(n) => {
                let source = n.clone();
                let unique = slots
                    .and_then(|slots| slots.get(&source))
                    .cloned()
                    .unwrap_or_else(|| format!("$slot{}_{}", self.fresh(), source));
                self.names.insert(source, unique.clone());
                self.locals
                    .insert(unique.clone(), crate::numeric::default_type(ty));
                *n = unique;
            }
            PatternKind::Tuple(ps) => {
                if let Type::Tuple(ts) = ty {
                    for (p, t) in ps.iter_mut().zip(ts) {
                        *p = self.rename_pattern_with_slots(p, t, slots);
                    }
                }
            }
            PatternKind::Constructor { name, fields, .. } => {
                if let Some((a, v)) = self.world.constructor(name) {
                    let args = if let Type::Named(_, args) = ty {
                        args.as_slice()
                    } else {
                        &[]
                    };
                    let vars = a
                        .generics
                        .iter()
                        .zip(args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    for (n, p) in fields {
                        if let Some(f) = v.fields.iter().find(|f| &f.name == n) {
                            *p =
                                self.rename_pattern_with_slots(p, &substitute(&f.ty, &vars), slots);
                        }
                    }
                }
            }
            _ => {}
        }
        p
    }
    fn argument(&mut self, e: &Expr, pass: Pass, projections: Vec<Vec<String>>) -> Argument {
        let place = self.place(e);
        let value = if let Some(p) = &place {
            self.emit(
                Op::Read {
                    root: p.root.clone(),
                    path: p.path.clone(),
                    pass,
                    projections,
                },
                e,
                false,
            )
        } else {
            self.expr(e)
        };
        Argument { pass, value, place }
    }
    fn guarded_match(
        &mut self,
        expression: &Expr,
        source: &Expr,
        arms: &[(Pattern, Expr)],
    ) -> ValueId {
        let scrutinee = self.expr(source);
        let ty = self.values[&scrutinee].clone();
        let borrow = self
            .world
            .guarded_borrows
            .contains(&(expression.span.start, expression.span.end));
        let outer = self.names.clone();
        let slot = if borrow {
            None
        } else {
            let name = format!("$match{}", self.fresh());
            let pattern = self.rename_pattern(
                &Pattern {
                    kind: PatternKind::Bind(name),
                    span: source.span.clone(),
                    integer_kind: None,
                    float_kind: None,
                },
                &ty,
            );
            let PatternKind::Bind(slot) = &pattern.kind else {
                unreachable!()
            };
            let slot = slot.clone();
            self.emit(
                Op::Bind {
                    pattern,
                    value: scrutinee,
                },
                source,
                false,
            );
            Some(slot)
        };
        let join = self.new_block();
        let out = self.fresh();
        self.values.insert(
            out,
            crate::numeric::default_type(
                self.types
                    .get(&(expression.span.start, expression.span.end))
                    .unwrap_or(&Type::Infer),
            ),
        );
        self.blocks[join].params.push(out);

        let arms = crate::check::or_patterns::arms(arms).expect("checked match rows");
        let mut start = 0;
        let mut unguarded = vec![];
        while start < arms.len() {
            let body_span = &arms[start].1.span;
            let end = start
                + arms[start..]
                    .iter()
                    .take_while(|(_, body)| &body.span == body_span)
                    .count();
            let group = &arms[start..end];
            let arm = group[0].1;
            let guarded = arm.match_guard().is_some();
            let next_group = (end != arms.len() || guarded).then(|| self.new_block());
            let value = self.read_match_slot(slot.as_deref(), scrutinee, source, Pass::In);
            let mut selected =
                self.dispatch_match_group(group, value, next_group, expression, &unguarded);
            if !guarded {
                unguarded.extend(
                    group
                        .iter()
                        .zip(&selected)
                        .map(|((p, _), &block)| (dispatch_pattern(p), block)),
                );
            }
            let body = if let Some((condition, body)) = arm.match_guard() {
                let guard = self.new_block();
                let guard_names =
                    self.bind_match_group(group, &selected, value, &ty, condition, &outer, guard);
                self.current = guard;
                self.names = guard_names;
                let condition = self.expr(condition);
                let accepted = self.new_block();
                self.blocks[self.current].terminator = Terminator::Branch {
                    condition,
                    yes: accepted,
                    no: next_group.expect("guarded arms have a fallthrough"),
                };
                self.current = accepted;
                self.names = outer.clone();
                selected = self.dispatch_match_group(group, value, next_group, expression, &[]);
                body
            } else {
                arm
            };
            let shared_body = self.new_block();
            let mut shared_names = None;
            for ((pattern, _), &block) in group.iter().zip(&selected) {
                self.current = block;
                self.names = outer.clone();
                let owned = self.read_match_slot(slot.as_deref(), scrutinee, source, Pass::Sink);
                let pattern = self.rename_pattern_with_slots(pattern, &ty, shared_names.as_ref());
                if shared_names.is_none() {
                    shared_names = Some(self.names.clone());
                }
                self.emit(
                    Op::Bind {
                        pattern,
                        value: owned,
                    },
                    body,
                    false,
                );
                self.blocks[self.current].terminator = Terminator::Jump {
                    block: shared_body,
                    args: vec![],
                };
            }
            self.current = shared_body;
            self.names = shared_names.expect("nonempty match group");
            let result = self.expr(body);
            self.blocks[self.current].terminator = Terminator::Jump {
                block: join,
                args: vec![result],
            };
            if let Some(next) = next_group {
                self.current = next;
                if end == arms.len() {
                    let value = self.read_match_slot(slot.as_deref(), scrutinee, source, Pass::In);
                    self.blocks[next].terminator = Terminator::Match {
                        value,
                        arms: unguarded.clone(),
                    };
                }
            }
            self.names = outer.clone();
            start = end;
        }
        self.current = join;
        self.names = outer;
        out
    }

    fn dispatch_match_group(
        &mut self,
        group: &[crate::check::or_patterns::Arm<'_>],
        value: ValueId,
        fallback: Option<usize>,
        source: &Expr,
        earlier: &[(Pattern, usize)],
    ) -> Vec<usize> {
        let selected = group.iter().map(|_| self.new_block()).collect::<Vec<_>>();
        let mut arms = group
            .iter()
            .zip(&selected)
            .map(|((p, _), &block)| (dispatch_pattern(p), block))
            .collect::<Vec<_>>();
        if let Some(fallback) = fallback {
            arms.push((
                Pattern {
                    kind: PatternKind::Wild,
                    span: source.span.clone(),
                    integer_kind: None,
                    float_kind: None,
                },
                fallback,
            ));
        } else {
            let rows = arms
                .iter()
                .map(|(p, _)| vec![p.clone()])
                .collect::<Vec<_>>();
            if !crate::check::matrix_covered(
                self.world,
                &rows,
                std::slice::from_ref(&self.values[&value]),
                0,
            ) {
                // Earlier unguarded rows complete the standalone dispatch in Lean.
                arms.splice(..0, earlier.iter().cloned());
            }
        }
        self.blocks[self.current].terminator = Terminator::Match { value, arms };
        selected
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "One matched group shares one set of slots"
    )]
    fn bind_match_group(
        &mut self,
        group: &[crate::check::or_patterns::Arm<'_>],
        selected: &[usize],
        value: ValueId,
        ty: &Type,
        source: &Expr,
        outer: &BTreeMap<String, String>,
        join: usize,
    ) -> BTreeMap<String, String> {
        let mut bindings = None;
        for ((pattern, _), &block) in group.iter().zip(selected) {
            self.current = block;
            self.names = outer.clone();
            let pattern = self.rename_pattern_with_slots(pattern, ty, bindings.as_ref());
            if bindings.is_none() {
                bindings = Some(self.names.clone());
            }
            self.emit(Op::Bind { pattern, value }, source, false);
            self.blocks[self.current].terminator = Terminator::Jump {
                block: join,
                args: vec![],
            };
        }
        bindings.expect("nonempty match group")
    }

    fn read_match_slot(
        &mut self,
        slot: Option<&str>,
        original: ValueId,
        source: &Expr,
        pass: Pass,
    ) -> ValueId {
        match slot {
            Some(root) => self.emit(
                Op::Read {
                    root: root.to_owned(),
                    path: vec![],
                    pass,
                    projections: vec![],
                },
                source,
                false,
            ),
            None => original,
        }
    }

    fn expr(&mut self, e: &Expr) -> u32 {
        if matches!(e.kind, ExprKind::Closure { .. } | ExprKind::Handle { .. }) {
            self.prepare_nested(e);
        }
        if let ExprKind::Handle {
            state: Some((_, initial)),
            ..
        } = &e.kind
        {
            let before = self
                .blocks
                .iter()
                .map(|b| b.instructions.len())
                .collect::<Vec<_>>();
            let state_value = self.expr(initial);
            let mut initialized = vec![];
            for (index, block) in self.blocks.iter().enumerate() {
                for i in block
                    .instructions
                    .iter()
                    .skip(before.get(index).copied().unwrap_or(0))
                {
                    match &i.op {
                        Op::Read {
                            root,
                            path,
                            pass: Pass::Sink,
                            projections,
                        } => {
                            if projections.is_empty() {
                                initialized.push(Place {
                                    root: root.clone(),
                                    path: path.clone(),
                                });
                            } else {
                                for projection in projections {
                                    let mut path = path.clone();
                                    path.extend(projection.clone());
                                    initialized.push(Place {
                                        root: root.clone(),
                                        path,
                                    });
                                }
                            }
                        }
                        Op::Closure { moves, .. } | Op::Handle { moves, .. } => {
                            initialized.extend(moves.clone())
                        }
                        _ => {}
                    }
                }
            }
            let moves = self
                .world
                .moves
                .get(&(e.span.start, e.span.end))
                .into_iter()
                .flatten()
                .filter_map(|p| {
                    self.names.get(&p.root).map(|root| Place {
                        root: root.clone(),
                        path: p.path.clone(),
                    })
                })
                .filter(|p| !initialized.contains(p))
                .collect();
            return self.emit(
                Op::Handle {
                    state_value: Some(state_value),
                    expr: e.clone(),
                    aliases: self.names.clone(),
                    moves,
                },
                e,
                true,
            );
        }
        match &e.kind {
            ExprKind::Literal(l) => self.emit(Op::Constant(l.clone()), e, false),
            ExprKind::Name(_)
                if self
                    .world
                    .uninitialized
                    .contains(&(e.span.start, e.span.end)) =>
            {
                self.emit(Op::Data(crate::check::OUT_STORAGE.into(), vec![]), e, false)
            }
            ExprKind::Name(n) => {
                if !self.names.contains_key(n) && self.world.constructor(n).is_some() {
                    self.emit(Op::Data(n.clone(), vec![]), e, false)
                } else {
                    self.emit(
                        Op::Read {
                            root: self.names.get(n).cloned().unwrap_or_else(|| n.clone()),
                            path: vec![],
                            pass: Pass::Sink,
                            projections: vec![],
                        },
                        e,
                        false,
                    )
                }
            }
            ExprKind::Tuple(es) => {
                let vs = es.iter().map(|e| self.expr(e)).collect();
                self.emit(Op::Tuple(vs), e, false)
            }
            ExprKind::Struct { name, fields } => {
                let fields = fields
                    .iter()
                    .map(|(n, e)| (n.clone(), self.expr(e)))
                    .collect();
                self.emit(Op::Data(name.clone(), fields), e, false)
            }
            ExprKind::Field(base, field) => {
                if let Some(p) = self.place(e) {
                    self.emit(
                        Op::Read {
                            root: p.root,
                            path: p.path,
                            pass: Pass::Sink,
                            projections: vec![],
                        },
                        e,
                        false,
                    )
                } else {
                    let v = self.expr(base);
                    self.emit(Op::Project(v, field.clone()), e, false)
                }
            }
            ExprKind::Index(..) if let Some(v) = self.seq_expr(e) => v,
            ExprKind::Index(base, index) => {
                let b = self.expr(base);
                let i = self.expr(index);
                self.emit(Op::Index(b, i), e, false)
            }
            ExprKind::Unary(op, v)
                if op == "*"
                    && let Some((capability, _)) = self
                        .types
                        .get(&(v.span.start, v.span.end))
                        .and_then(crate::regions::box_parts) =>
            {
                let capability = Some(capability.to_owned());
                let arg = self.argument(v, Pass::In, vec![]);
                self.emit(
                    Op::Call {
                        callee: format!("{}::get", crate::regions::REGION_EFFECT),
                        args: vec![arg],
                        types: vec![],
                        capability,
                    },
                    e,
                    true,
                )
            }
            ExprKind::Unary(op, v) => {
                let v = self.expr(v);
                self.emit(Op::Unary(op.clone(), v), e, false)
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
                })
            }
            ExprKind::Binary(op, a, b) => {
                // String comparisons borrow their operands (§13 strings).
                let text = |l: &Self, x: &Expr| {
                    crate::strings::is_comparison(op)
                        && l.types
                            .get(&(x.span.start, x.span.end))
                            .is_some_and(crate::strings::is_text)
                };
                let a = if text(self, a) {
                    self.argument(a, Pass::In, vec![]).value
                } else {
                    self.expr(a)
                };
                let b = if text(self, b) {
                    self.argument(b, Pass::In, vec![]).value
                } else {
                    self.expr(b)
                };
                let opcode = crate::numeric::wrapping_operator(op).unwrap_or(op);
                self.emit(Op::Binary(opcode.into(), a, b), e, false)
            }
            ExprKind::Assign(op, p, v) => {
                let value = self.expr(v);
                let place = self.place(p).map(|p| p.display()).unwrap_or_default();
                self.emit(
                    Op::Write {
                        place,
                        op: op.to_string(),
                        value,
                    },
                    e,
                    true,
                )
            }
            ExprKind::Block { statements, tail } => {
                let outer = self.names.clone();
                for s in statements {
                    match s {
                        Statement::Let { pat, value, .. } => {
                            let v = self.expr(value);
                            let t = self.values[&v].clone();
                            let p = self.rename_pattern(pat, &t);
                            self.emit(
                                Op::Bind {
                                    pattern: p,
                                    value: v,
                                },
                                value,
                                false,
                            );
                        }
                        Statement::Expr(statement) => {
                            self.expr(statement);
                            if self
                                .types
                                .get(&(statement.span.start, statement.span.end))
                                .is_some_and(|t| t.name() == "Never")
                            {
                                self.names = outer;
                                return self.emit(Op::Unit, e, false);
                            }
                        }
                    }
                }
                let value = if let Some(t) = tail {
                    self.expr(t)
                } else {
                    self.emit(Op::Unit, e, false)
                };
                self.names = outer;
                value
            }
            ExprKind::Call { .. } if let Some(v) = self.seq_expr(e) => v,
            ExprKind::Call {
                callee,
                args,
                types,
            } => {
                let mut receiver = None;
                let mut capability = None;
                // Both projections consume the same one-shot value. A resume
                // always has a result argument, a reap has none.
                let callee = match &callee.kind {
                    ExprKind::Field(base, _)
                        if self
                            .world
                            .fission
                            .projections
                            .contains(&(e.span.start, e.span.end)) =>
                    {
                        base
                    }
                    _ => callee,
                };
                let name = match &callee.kind {
                    ExprKind::Name(n) if !self.names.contains_key(n) => Some(n.clone()),
                    ExprKind::Field(base, method) => {
                        let t = self
                            .types
                            .get(&(base.span.start, base.span.end))
                            .cloned()
                            .unwrap_or(Type::Infer);
                        let method_name = format!("{}::{method}", t.name());
                        if method == "to_bits"
                            && let Some(kind) = crate::numeric::FloatKind::from_type(&t)
                        {
                            let value = self.expr(base);
                            return self.emit(
                                Op::Unary(kind.to_bits_intrinsic().into(), value),
                                e,
                                false,
                            );
                        }
                        if crate::tiled::is_seq_type(&t)
                            || self.world.functions.contains_key(&method_name)
                        {
                            receiver = Some(base.as_ref());
                            Some(method_name)
                        } else if let ExprKind::Name(label) = &base.kind {
                            if let Some(effect) = self.capabilities.get(label) {
                                capability = Some(label.clone());
                                Some(format!("{effect}::{method}"))
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    }
                    _ => None,
                };
                if let Some(name) = name {
                    if receiver.is_none()
                        && args.is_empty()
                        && types.is_empty()
                        && let Some(literal) = self
                            .world
                            .functions
                            .get(&name)
                            .and_then(crate::arrays::scalar_constant)
                    {
                        return self.emit(Op::Constant(literal.clone()), e, false);
                    }
                    if let Some((tiled_op, cap)) = crate::tiled::resolve_ir_call(
                        self.world,
                        self.types,
                        &self.capabilities,
                        &name,
                        receiver,
                        types,
                        args,
                        e,
                    ) {
                        let (recv_pass, recv_projs) = match &tiled_op {
                            crate::tiled::TiledOp::Push { .. }
                            | crate::tiled::TiledOp::Set { .. } => (Pass::Inout, vec![]),
                            crate::tiled::TiledOp::ColSet { field, .. } => {
                                (Pass::Inout, vec![vec![field.clone()]])
                            }
                            crate::tiled::TiledOp::ColGet { field, .. }
                            | crate::tiled::TiledOp::LoadTileVec { field, .. } => {
                                (Pass::In, vec![vec![field.clone()]])
                            }
                            _ => (Pass::In, vec![]),
                        };
                        let mut operands = Vec::new();
                        if let Some(recv) = receiver {
                            operands.push(self.argument(recv, recv_pass, recv_projs));
                            for a in args {
                                operands.push(self.argument(&a.expr, Pass::Sink, vec![]));
                            }
                        } else {
                            let skip_first =
                                matches!(tiled_op, crate::tiled::TiledOp::WithRegion { .. });
                            let is_recv_first = !matches!(
                                tiled_op,
                                crate::tiled::TiledOp::New { .. }
                                    | crate::tiled::TiledOp::WithCapacity { .. }
                                    | crate::tiled::TiledOp::WithRegion { .. }
                            );
                            for (i, a) in args.iter().enumerate() {
                                if skip_first && i == 0 {
                                    continue;
                                }
                                if is_recv_first && i == 0 {
                                    operands.push(self.argument(
                                        &a.expr,
                                        recv_pass,
                                        recv_projs.clone(),
                                    ));
                                } else {
                                    operands.push(self.argument(&a.expr, Pass::Sink, vec![]));
                                }
                            }
                        }
                        return self.emit(
                            Op::Tiled {
                                op: tiled_op,
                                args: operands,
                                capability: cap,
                            },
                            e,
                            true,
                        );
                    }
                    if receiver.is_none()
                        && !self.world.functions.contains_key(&name)
                        && let Some(op) = self.vector_op(&name, types, args, e)
                    {
                        let operands = args
                            .iter()
                            .enumerate()
                            .filter(|(i, _)| crate::vector::is_operand(&name, *i, args.len()))
                            // Lanes are copied by value; a string operand
                            // is a shared `in` borrow.
                            .map(|(_, a)| {
                                let string = self
                                    .types
                                    .get(&(a.expr.span.start, a.expr.span.end))
                                    .is_some_and(|t| t.name() == "String");
                                if string {
                                    self.argument(&a.expr, Pass::In, vec![]).value
                                } else {
                                    self.expr(&a.expr)
                                }
                            })
                            .collect();
                        return self.emit(Op::Vector { op, args: operands }, e, false);
                    }
                    // Wrapping intrinsics are total binary operators in IR.
                    if crate::numeric::wrapping_intrinsic(&name).is_some()
                        && !self.world.functions.contains_key(&name)
                        && args.len() == 2
                    {
                        let a = self.expr(&args[0].expr);
                        let b = self.expr(&args[1].expr);
                        return self.emit(Op::Binary(name, a, b), e, false);
                    }
                    // Bitwise intrinsics of the secret operations
                    // (`capability_effects`) are total operators too.
                    if !self.world.functions.contains_key(&name) {
                        if crate::capability_effects::bit_intrinsic(&name).is_some()
                            && args.len() == 2
                        {
                            let a = self.expr(&args[0].expr);
                            let b = self.expr(&args[1].expr);
                            return self.emit(Op::Binary(name, a, b), e, false);
                        }
                        // Conversions are unary and rotations binary operators.
                        if crate::numeric::conversion(&name).is_some() && args.len() == 1 {
                            let a = self.expr(&args[0].expr);
                            return self.emit(Op::Unary(name, a), e, false);
                        }
                        if crate::numeric::rotate_intrinsic(&name).is_some() && args.len() == 2 {
                            let a = self.expr(&args[0].expr);
                            let b = self.expr(&args[1].expr);
                            return self.emit(Op::Binary(name, a, b), e, false);
                        }
                        // Float intrinsics (`vesper.float.ieee754/1`): one
                        // operand is a unary and two a binary operator; `fma`
                        // stays a call of the intrinsic name.
                        if crate::numeric::float::is_float_intrinsic(&name) {
                            let unary = crate::numeric::float::math_intrinsic(&name)
                                .is_none_or(|op| op.arity() == 1);
                            if unary && args.len() == 1 {
                                let a = self.expr(&args[0].expr);
                                let name = match crate::numeric::float::bits_intrinsic(&name) {
                                    Some((false, kind)) => kind.from_bits_intrinsic().into(),
                                    _ => name,
                                };
                                return self.emit(Op::Unary(name, a), e, false);
                            }
                            if args.len() == 2 {
                                let a = self.expr(&args[0].expr);
                                let b = self.expr(&args[1].expr);
                                return self.emit(Op::Binary(name, a, b), e, false);
                            }
                        }
                    }
                    if receiver.is_none()
                        && crate::fip::active(self.world)
                        && (name == crate::fip::BOX_NEW || name == crate::fip::BOX_NEW_IN_CALLER)
                        && args.len() == 1
                    {
                        let arg = self.argument(&args[0].expr, Pass::Sink, vec![]);
                        let op = if name == crate::fip::BOX_NEW {
                            crate::fip::FipOp::BoxNew
                        } else {
                            crate::fip::FipOp::BoxNewInCaller
                        };
                        return self.emit(
                            Op::Fip {
                                op,
                                args: vec![arg],
                            },
                            e,
                            true,
                        );
                    }
                    if self.world.constructor(&name).is_some() {
                        let fields = args
                            .iter()
                            .enumerate()
                            .map(|(i, a)| (i.to_string(), self.expr(&a.expr)))
                            .collect();
                        return self.emit(Op::Data(name, fields), e, false);
                    }
                    let params = self
                        .world
                        .functions
                        .get(&name)
                        .map(|f| f.params.clone())
                        .or_else(|| {
                            name.split_once("::").and_then(|(effect, op)| {
                                self.world
                                    .effects
                                    .get(effect)
                                    .and_then(|d| d.ops.iter().find(|f| f.name == op))
                                    .map(|f| f.params.clone())
                            })
                        })
                        .unwrap_or_default();
                    let mut es = vec![];
                    if let Some(base) = receiver {
                        es.push(base);
                    }
                    es.extend(args.iter().map(|a| &a.expr));
                    let actual = es
                        .into_iter()
                        .enumerate()
                        .map(|(i, e)| {
                            self.argument(
                                e,
                                params.get(i).map(|p| p.pass).unwrap_or(Pass::In),
                                params
                                    .get(i)
                                    .map(|p| p.projections.clone())
                                    .unwrap_or_default(),
                            )
                        })
                        .collect();
                    self.emit(
                        Op::Call {
                            callee: name,
                            args: actual,
                            types: types.clone(),
                            capability,
                        },
                        e,
                        true,
                    )
                } else {
                    let callable = self.expr(callee);
                    let modes = if let Some(Type::Function { params, .. }) =
                        self.types.get(&(callee.span.start, callee.span.end))
                    {
                        params.iter().map(|(m, _)| *m).collect::<Vec<_>>()
                    } else {
                        vec![]
                    };
                    let actual = args
                        .iter()
                        .enumerate()
                        .map(|(i, a)| {
                            self.argument(&a.expr, modes.get(i).copied().unwrap_or(a.pass), vec![])
                        })
                        .collect();
                    self.emit(
                        Op::Indirect {
                            callee: callable,
                            args: actual,
                        },
                        e,
                        true,
                    )
                }
            }
            ExprKind::Try(v) => {
                let v = self.expr(v);
                self.emit(Op::Try(v), e, true)
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let condition = self.expr(condition);
                let yes = self.new_block();
                let no = self.new_block();
                let join = self.new_block();
                let output = self.fresh();
                self.values.insert(
                    output,
                    crate::numeric::default_type(
                        self.types
                            .get(&(e.span.start, e.span.end))
                            .unwrap_or(&Type::Infer),
                    ),
                );
                self.blocks[join].params.push(output);
                self.blocks[self.current].terminator = Terminator::Branch { condition, yes, no };
                self.current = yes;
                let a = self.expr(then);
                self.blocks[self.current].terminator = Terminator::Jump {
                    block: join,
                    args: vec![a],
                };
                self.current = no;
                let b = if let Some(other) = otherwise {
                    self.expr(other)
                } else {
                    self.emit(Op::Unit, e, false)
                };
                self.blocks[self.current].terminator = Terminator::Jump {
                    block: join,
                    args: vec![b],
                };
                self.current = join;
                output
            }
            ExprKind::Match { value, arms } => {
                if arms
                    .iter()
                    .any(|(p, body)| p.has_alternatives() || body.match_guard().is_some())
                {
                    return self.guarded_match(e, value, arms);
                }
                let value = self.expr(value);
                let join = self.new_block();
                let out = self.fresh();
                self.values.insert(
                    out,
                    crate::numeric::default_type(
                        self.types
                            .get(&(e.span.start, e.span.end))
                            .unwrap_or(&Type::Infer),
                    ),
                );
                self.blocks[join].params.push(out);
                let branches = arms
                    .iter()
                    .map(|(p, _)| (dispatch_pattern(p), self.new_block()))
                    .collect::<Vec<_>>();
                self.blocks[self.current].terminator = Terminator::Match {
                    value,
                    arms: branches.clone(),
                };
                let outer = self.names.clone();
                for ((p, body), (_, b)) in arms.iter().zip(branches) {
                    self.current = b;
                    self.names = outer.clone();
                    let pattern = self.rename_pattern(p, &self.values[&value].clone());
                    self.emit(
                        Op::Bind { pattern, value },
                        &Expr {
                            kind: ExprKind::Tuple(vec![]),
                            span: arms[0].1.span.clone(),
                        },
                        false,
                    );
                    let v = self.expr(body);
                    self.blocks[self.current].terminator = Terminator::Jump {
                        block: join,
                        args: vec![v],
                    };
                }
                self.current = join;
                self.names = outer;
                out
            }
            ExprKind::Closure { .. } => self.emit(
                Op::Closure {
                    expr: e.clone(),
                    aliases: self.names.clone(),
                    moves: self
                        .world
                        .moves
                        .get(&(e.span.start, e.span.end))
                        .into_iter()
                        .flatten()
                        .filter_map(|p| {
                            self.names.get(&p.root).map(|root| Place {
                                root: root.clone(),
                                path: p.path.clone(),
                            })
                        })
                        .collect(),
                },
                e,
                false,
            ),
            ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_) => self.control(e),
            ExprKind::Handle { .. } => self.emit(
                Op::Handle {
                    state_value: None,
                    expr: e.clone(),
                    aliases: self.names.clone(),
                    moves: self
                        .world
                        .moves
                        .get(&(e.span.start, e.span.end))
                        .into_iter()
                        .flatten()
                        .filter_map(|p| {
                            self.names.get(&p.root).map(|root| Place {
                                root: root.clone(),
                                path: p.path.clone(),
                            })
                        })
                        .collect(),
                },
                e,
                true,
            ),
        }
    }
}

pub fn nested_name(kind: &str, span: &Span) -> String {
    format!("${kind}_{}_{}", span.start, span.end)
}
fn pattern_params(world: &World, p: &Pattern, ty: &Type, pass: Pass, out: &mut Vec<Param>) {
    match &p.kind {
        PatternKind::Bind(name) => out.push(Param {
            name: name.clone(),
            ty: ty.clone(),
            pass,
            projections: vec![],
            projection_passes: vec![],
            span: p.span.clone(),
        }),
        PatternKind::Tuple(ps) => {
            if let Type::Tuple(ts) = ty {
                for (p, t) in ps.iter().zip(ts) {
                    pattern_params(world, p, t, pass, out);
                }
            }
        }
        PatternKind::Constructor { name, fields, .. } => {
            if let Some((a, v)) = world.constructor(name) {
                let args = if let Type::Named(_, ts) = ty {
                    ts.clone()
                } else {
                    vec![]
                };
                let vars = a
                    .generics
                    .iter()
                    .zip(args)
                    .map(|(g, t)| (g.name.clone(), t))
                    .collect();
                for (n, p) in fields {
                    if let Some(f) = v.fields.iter().find(|f| &f.name == n) {
                        pattern_params(world, p, &substitute(&f.ty, &vars), pass, out);
                    }
                }
            }
        }
        _ => {}
    }
}
