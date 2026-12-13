//! Ownership abstract interpretation over basic-block Place IR. Unlike a
//! binding-only check, this accounts for linear temporaries on evaluation edges.
use crate::{
    ast::*,
    check::{Place, World},
    ir::{self, FunctionIr, Instruction, Op, PlaceGraph, Terminator, ValueId},
};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    rc::Rc,
};

/// Exact child calls whose joint ownership is checked at each direct application.
/// The Place IR encoder needs the same witness as the reference validator.
pub fn checked_pulse_sites(f: &Function) -> Option<(&Span, &Span)> {
    if f.effects.tail.is_some()
        && crate::atomics::pulse_pair(f)
        && let Some(ExprKind::Block {
            tail: Some(result), ..
        }) = f.body.as_ref().map(|e| &e.kind)
        && let ExprKind::Tuple(arms) = &result.kind
        && let [left, right] = arms.as_slice()
    {
        Some((&left.span, &right.span))
    } else {
        None
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct SlotState {
    // Shared, because the dataflow copies whole states at every edge and
    // join, and a deep copy of each type was most of that work.
    ty: Rc<Type>,
    pass: Pass,
    projection_modes: Rc<[(Vec<String>, Pass)]>,
    // Snapshots share the path contents; moving or restoring a place only
    // changes membership in the current snapshot.
    moved: BTreeSet<MovedPath>,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum MovedPath {
    Root,
    Fields(Rc<[String]>),
}

impl MovedPath {
    fn new(path: &[String]) -> Self {
        if path.is_empty() {
            Self::Root
        } else {
            Self::Fields(Rc::from(path))
        }
    }

    fn fields(&self) -> &[String] {
        match self {
            Self::Root => &[],
            Self::Fields(fields) => fields,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
struct ValueState {
    ty: Rc<Type>,
    owned: bool,
    consumed: bool,
}
type Loan = Rc<[(Place, Pass)]>;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct State<'f> {
    slots: BTreeMap<&'f str, SlotState>,
    values: BTreeMap<ValueId, ValueState>,
    // Only unconsumed borrows. Key order preserves overlap diagnostic order.
    loans: BTreeMap<ValueId, Loan>,
}
impl State<'_> {
    fn define(&mut self, id: ValueId, value: ValueState, loan: Option<Loan>) {
        let replaced = self.values.insert(id, value).is_some();
        if let Some(loan) = loan {
            self.loans.insert(id, loan);
        } else if replaced {
            self.loans.remove(&id);
        }
    }

    /// Releases a borrow without recording an owned-consumption witness.
    fn release(&mut self, id: ValueId) -> bool {
        let Some(value) = self.values.get_mut(&id) else {
            return false;
        };
        value.consumed = true;
        self.loans.remove(&id);
        true
    }
}
// Diagnostic-only evidence. Never part of State equality, transfer, joins or
// IR serialization. If indexing cannot be completed within these limits, omit
// all optional origins rather than trusting a prefix with unseen duplicates.
const MAX_CAUSE_WORK: usize = 65_536;
const MAX_CAUSE_TEXT_BYTES: usize = 1024 * 1024;
const MAX_CAUSE_NAME_BYTES: usize = 1024;
const MAX_RELATED: usize = 3;
// Dataflow block visits allowed per block (at least `MIN_DATAFLOW_VISITS`).
const DATAFLOW_VISITS_PER_BLOCK: usize = 128;
const MIN_DATAFLOW_VISITS: usize = 32;
#[derive(Clone)]
struct SlotOrigin {
    span: Span,
    parameter: bool,
}
#[derive(Default)]
struct Origins<'f> {
    values: BTreeMap<ValueId, Option<Span>>,
    slots: BTreeMap<&'f str, Option<SlotOrigin>>,
}
impl<'f> Origins<'f> {
    fn build(f: &'f FunctionIr) -> Self {
        Self::try_build(f).unwrap_or_default()
    }
    fn try_build(f: &'f FunctionIr) -> Option<Self> {
        let mut out = Self::default();
        let mut work = MAX_CAUSE_WORK;
        let mut text = MAX_CAUSE_TEXT_BYTES;
        fn charge(work: &mut usize) -> Option<()> {
            *work = work.checked_sub(1)?;
            Some(())
        }
        fn slot<'f>(
            out: &mut Origins<'f>,
            name: &'f str,
            span: &Span,
            parameter: bool,
            text: &mut usize,
        ) -> Option<()> {
            if name.len() > MAX_CAUSE_NAME_BYTES {
                return None;
            }
            *text = text.checked_sub(name.len())?;
            match out.slots.entry(name) {
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert((span.start < span.end).then(|| SlotOrigin {
                        span: span.clone(),
                        parameter,
                    }));
                }
                std::collections::btree_map::Entry::Occupied(mut e) => {
                    e.insert(None);
                }
            }
            Some(())
        }
        fn value(out: &mut Origins<'_>, id: ValueId, span: Option<&Span>) {
            match out.values.entry(id) {
                std::collections::btree_map::Entry::Vacant(e) => {
                    e.insert(span.filter(|s| s.start < s.end).cloned());
                }
                std::collections::btree_map::Entry::Occupied(mut e) => {
                    e.insert(None);
                }
            }
        }
        for p in &f.params {
            charge(&mut work)?;
            slot(&mut out, &p.name, &p.span, true, &mut text)?;
        }
        for block in &f.blocks {
            charge(&mut work)?;
            // Phi/block parameters have no unique instruction source span.
            for id in &block.params {
                charge(&mut work)?;
                value(&mut out, *id, None);
            }
            for i in &block.instructions {
                charge(&mut work)?;
                value(&mut out, i.dest, Some(&i.span));
                if let Op::Bind { pattern, .. } = &i.op {
                    let mut pending = vec![pattern];
                    while let Some(p) = pending.pop() {
                        charge(&mut work)?;
                        match &p.kind {
                            PatternKind::Bind(name) => {
                                slot(&mut out, name, &p.span, false, &mut text)?
                            }
                            PatternKind::Tuple(ps) => {
                                for child in ps {
                                    charge(&mut work)?;
                                    pending.push(child);
                                }
                            }
                            PatternKind::Constructor { fields, .. } => {
                                for (_, child) in fields {
                                    charge(&mut work)?;
                                    pending.push(child);
                                }
                            }
                            _ => {}
                        }
                    }
                }
            }
        }
        Some(out)
    }
    fn value(&self, id: ValueId) -> Option<(Span, &'static str)> {
        self.values
            .get(&id)?
            .as_ref()
            .map(|span| (span.clone(), "this IR temporary is defined here"))
    }
    fn slot(&self, name: &str) -> Option<(Span, &'static str)> {
        self.slots.get(name)?.as_ref().map(|origin| {
            (
                origin.span.clone(),
                if origin.parameter {
                    "source span for this IR parameter"
                } else {
                    "this IR binding is introduced here"
                },
            )
        })
    }
}
/// The ownership and evidence diagnostics of `program`: [`rust_validate`],
/// or the installed [`IrCheckTable`] (the hybrid build's Vesper IR check).
pub fn validate(world: &World, program: &ir::Program) -> Vec<Diagnostic> {
    (IR_CHECK_TABLE.get().unwrap_or(&RUST_IR_CHECK).validate)(world, program)
}

/// [`validate`] as a function table: the swap-in point of this module for
/// the hybrid Stage 2 build (self-hosting SH2 lane 5, #1177), which installs
/// `@vesper/ir-check` here. Nothing in the default compiler installs one, so
/// it always runs [`rust_validate`]. An installed `validate` must return
/// exactly what [`rust_validate`] returns (the hybrid's tests check it).
#[derive(Debug, Clone, Copy)]
pub struct IrCheckTable {
    /// [`validate`].
    pub validate: fn(&World, &ir::Program) -> Vec<Diagnostic>,
}

/// The Rust IR check, the default [`IrCheckTable`].
pub const RUST_IR_CHECK: IrCheckTable = IrCheckTable {
    validate: rust_validate,
};

static IR_CHECK_TABLE: std::sync::OnceLock<IrCheckTable> = std::sync::OnceLock::new();

/// Replace [`RUST_IR_CHECK`] for the rest of the process. Only the first
/// call takes effect; a later one returns its table back.
pub fn install_ir_check(table: IrCheckTable) -> Result<(), IrCheckTable> {
    IR_CHECK_TABLE.set(table)
}

/// [`validate`] by the Rust IR check, whatever table is installed.
pub fn rust_validate(world: &World, program: &ir::Program) -> Vec<Diagnostic> {
    rust_validate_functions(world, program.functions.values(), true)
}

pub(crate) fn installed_validator() -> Option<IrCheckTable> {
    IR_CHECK_TABLE.get().copied()
}

pub(crate) fn rust_validate_functions<'a>(
    world: &World,
    functions: impl Iterator<Item = &'a FunctionIr> + Clone,
    check_evidence: bool,
) -> Vec<Diagnostic> {
    let mut diagnostics = if check_evidence {
        function_evidence(functions.clone())
    } else {
        Vec::new()
    };
    for f in functions {
        let mut checker = Flow {
            world,
            bounds: &f.bounds,
            external_captures: &f.external_captures,
            graph: PlaceGraph::default(),
            diagnostics: vec![],
            function: f,
            origins: OnceCell::new(),
            local_consumes: BTreeMap::new(),
            reservable: BTreeSet::new(),
            projected_calls: BTreeMap::new(),
            scrutinees: BTreeSet::new(),
            callees: BTreeSet::new(),
            views: BTreeMap::new(),
            param_types: BTreeMap::new(),
            result_types: BTreeMap::new(),
        };
        checker.function(f);
        diagnostics.extend(checker.diagnostics);
    }
    let mut seen = BTreeSet::new();
    diagnostics
        .retain(|d| seen.insert((d.code.clone(), d.span.start, d.span.end, d.message.clone())));
    diagnostics
}
/// Token threading numbers block entries and stateful definitions in order.
/// Keep the dense prefix as a single count, even after a sparse ID appears.
#[derive(Default)]
struct TokenDefinitions {
    prefix: u64,
    sparse: BTreeSet<u32>,
}

impl TokenDefinitions {
    fn insert(&mut self, token: u32) -> bool {
        let id = u64::from(token);
        if id < self.prefix {
            false
        } else if id == self.prefix && self.sparse.is_empty() {
            self.prefix += 1;
            true
        } else {
            self.sparse.insert(token)
        }
    }
}

/// Verify state-token SSA independently of ownership. A branch's output is
/// supplied to each successor's token phi; no token from a sibling path can be
/// used as if it were the current state.
pub fn evidence(program: &ir::Program) -> Vec<Diagnostic> {
    function_evidence(program.functions.values())
}

fn function_evidence<'a>(functions: impl Iterator<Item = &'a FunctionIr>) -> Vec<Diagnostic> {
    let mut errors = vec![];
    for f in functions {
        let mut definitions = TokenDefinitions::default();
        let mut matched = vec![Some(0); f.blocks.len()];
        let mut outgoing = Vec::with_capacity(f.blocks.len());
        for b in &f.blocks {
            if !definitions.insert(b.entry_token) {
                errors.push(Diagnostic::new(
                    "E0411",
                    "duplicate state-token parameter",
                    0..0,
                ));
            }
        }
        for (source, b) in f.blocks.iter().enumerate() {
            let mut current = b.entry_token;
            for i in &b.instructions {
                let action = crate::ir::state_action(i);
                let read = matches!(i.op, Op::Read { .. });
                if action || read {
                    if let Some((input, output)) = i.token {
                        if input != current
                            || (action && output == input)
                            || (read && input != output)
                        {
                            errors.push(Diagnostic::new(
                                "E0411",
                                "instruction uses stale or invalid state-token evidence",
                                i.span.clone(),
                            ));
                        }
                        if action && !definitions.insert(output) {
                            errors.push(Diagnostic::new(
                                "E0411",
                                "state token is defined twice",
                                i.span.clone(),
                            ));
                        }
                        current = output;
                    } else {
                        errors.push(Diagnostic::new(
                            "E0411",
                            "stateful instruction lacks evidence",
                            i.span.clone(),
                        ));
                    }
                } else if i.token.is_some() {
                    errors.push(Diagnostic::new(
                        "E0411",
                        "pure instruction unexpectedly defines state evidence",
                        i.span.clone(),
                    ));
                }
            }
            if current != b.outgoing_token {
                errors.push(Diagnostic::new(
                    "E0411",
                    "block returns stale state evidence",
                    0..0,
                ));
            }
            outgoing.push(current);
            b.terminator.for_each_target(|target| {
                if let Some(next) = matched.get_mut(target) {
                    *next = next.and_then(|index| {
                        (f.blocks[target].incoming_tokens.get(index) == Some(&(source, current)))
                            .then_some(index + 1)
                    });
                } else {
                    errors.push(Diagnostic::new(
                        "E0411",
                        "control-flow edge targets a missing block",
                        0..0,
                    ));
                }
            });
        }
        if matched
            .iter()
            .zip(&f.blocks)
            .any(|(&next, block)| next != Some(block.incoming_tokens.len()))
        {
            check_unordered_phis(f, &matched, &outgoing, &mut errors);
        }
    }
    errors
}

/// Token threading emits predecessors in traversal order, which can be
/// checked directly. Other producers may reorder edges but must preserve
/// the multiset, including multiple edges from the same source.
fn check_unordered_phis(
    f: &ir::FunctionIr,
    matched: &[Option<usize>],
    outgoing: &[u32],
    errors: &mut Vec<Diagnostic>,
) {
    let needs_comparison = |id: usize| matched[id] != Some(f.blocks[id].incoming_tokens.len());
    let mut expected = vec![vec![]; f.blocks.len()];
    for (source, (block, &token)) in f.blocks.iter().zip(outgoing).enumerate() {
        block.terminator.for_each_target(|target| {
            if target < f.blocks.len() && needs_comparison(target) {
                expected[target].push((source, token));
            }
        });
    }
    for (id, block) in f.blocks.iter().enumerate() {
        if needs_comparison(id) {
            let mut actual = block.incoming_tokens.clone();
            actual.sort_unstable();
            expected[id].sort_unstable();
            if actual != expected[id] {
                errors.push(Diagnostic::new(
                    "E0411",
                    "state-token phi does not match predecessor evidence",
                    0..0,
                ));
            }
        }
    }
}

struct Flow<'a> {
    world: &'a World,
    bounds: &'a BTreeMap<String, Mode>,
    external_captures: &'a BTreeSet<String>,
    graph: PlaceGraph,
    diagnostics: Vec<Diagnostic>,
    function: &'a FunctionIr,
    origins: OnceCell<Origins<'a>>,
    // A witness is local to one straight-line block visit, never propagated
    // through a join or guessed from the last static assignment/consumption.
    local_consumes: BTreeMap<ValueId, Span>,
    /// The `inout` loans that a call takes as an argument (two-phase borrows).
    reservable: BTreeSet<ValueId>,
    projected_calls: BTreeMap<ValueId, &'a [Pass]>,
    /// The values that a `match` terminator inspects.
    scrutinees: BTreeSet<ValueId>,
    /// The function values called indirectly.
    callees: BTreeSet<ValueId>,
    /// The `try_get` values of element view matches and the pass of their borrow.
    views: BTreeMap<ValueId, Pass>,
    /// Block parameters' and instruction results' types, each made once:
    /// the dataflow visits a block many times, and every visit puts the
    /// same types in the state again. Results are keyed by the instruction's
    /// address in the function being checked, so a value that two
    /// instructions define keeps each one's type.
    param_types: BTreeMap<ValueId, Rc<Type>>,
    result_types: BTreeMap<usize, Rc<Type>>,
}
impl<'a> Flow<'a> {
    fn collect_uses(&mut self, f: &FunctionIr) {
        for block in &f.blocks {
            if let Terminator::Match { value, .. } = &block.terminator {
                self.scrutinees.insert(*value);
            }
            for inst in &block.instructions {
                let args = match &inst.op {
                    Op::Indirect { callee, args, .. } => {
                        self.callees.insert(*callee);
                        args
                    }
                    Op::Seq { args, .. } => {
                        if let Some(&pass) = self
                            .world
                            .element_views
                            .get(&(inst.span.start, inst.span.end))
                        {
                            self.views.insert(inst.dest, pass);
                        }
                        args
                    }
                    Op::Call { callee, args, .. } => {
                        let signature = self.world.functions.get(callee).or_else(|| {
                            let (effect, op) = callee.rsplit_once("::")?;
                            self.world
                                .effects
                                .get(effect)?
                                .ops
                                .iter()
                                .find(|f| f.name == op)
                        });
                        if let Some(signature) = signature {
                            for (argument, p) in args.iter().zip(&signature.params) {
                                if !p.projection_passes.is_empty() {
                                    self.projected_calls
                                        .insert(argument.value, &p.projection_passes);
                                }
                            }
                        }
                        args
                    }
                    Op::Tiled { args, .. } | Op::Fip { args, .. } => args,
                    _ => continue,
                };
                self.reservable.extend(
                    args.iter()
                        .filter(|a| a.pass == Pass::Inout)
                        .map(|a| a.value),
                );
            }
        }
    }

    fn mode(&self, t: &Type) -> Mode {
        self.world.mode(t, self.bounds)
    }
    fn error(&mut self, message: impl Into<String>, span: Span) {
        self.diagnostics
            .push(Diagnostic::new("E0410", message, span));
    }
    fn caused(
        &mut self,
        message: impl Into<String>,
        span: Span,
        causes: impl IntoIterator<Item = (Span, &'static str)>,
        help: &'static str,
    ) {
        let mut diagnostic = Diagnostic::new("E0410", message, span);
        for (span, message) in causes {
            if diagnostic.related.len() == MAX_RELATED {
                break;
            }
            if span.start >= span.end
                || span == diagnostic.span
                || diagnostic.related.iter().any(|label| label.span == span)
            {
                continue;
            }
            diagnostic = diagnostic.with_related(span, message);
        }
        if !diagnostic.related.is_empty() {
            diagnostic = diagnostic.with_help(help);
        }
        self.diagnostics.push(diagnostic);
    }
    fn origins(&self) -> &Origins<'a> {
        self.origins.get_or_init(|| Origins::build(self.function))
    }

    fn note_consume(&mut self, id: ValueId, span: &Span) {
        // Delay checking the defining origin until an error needs a witness.
        // More distinct values than this would exhaust the origin budget.
        if span.start < span.end && self.local_consumes.len() < MAX_CAUSE_WORK {
            self.local_consumes
                .entry(id)
                .or_insert_with(|| span.clone());
        }
    }
    fn consume(&mut self, s: &mut State<'_>, id: ValueId, span: &Span) {
        let Some(v) = s.values.get_mut(&id) else {
            self.error(format!("IR uses undefined value %{id}"), span.clone());
            return;
        };
        if self.mode(&v.ty) == Mode::Copy {
            return;
        }
        if !v.owned {
            self.caused(
                "a borrowed non-copy temporary cannot be moved into an owned value",
                span.clone(),
                self.origins().value(id),
                "A borrowed non-copy temporary cannot transfer ownership to an owned value.",
            );
        }
        if v.consumed {
            let origin = self.origins().value(id);
            let prior = origin.as_ref().and_then(|_| {
                self.local_consumes
                    .get(&id)
                    .cloned()
                    .map(|span| (span, "an earlier consuming use in this block is here"))
            });
            self.caused(
                format!("IR temporary %{id} is consumed more than once"),
                span.clone(),
                origin.into_iter().chain(prior),
                "A non-copy IR temporary may be consumed only once on an execution path.",
            );
        }
        if v.owned && !v.consumed {
            self.note_consume(id, span);
        }
        v.consumed = true;
        s.loans.remove(&id);
    }
    fn access(&mut self, s: &mut State<'_>, p: &Place, pass: Pass, span: &Span) {
        self.graph.insert(p);
        let Some(slot) = s.slots.get(p.root.as_str()) else {
            self.error(
                format!("IR uses undefined place '{}'", p.display()),
                span.clone(),
            );
            return;
        };
        if slot
            .moved
            .iter()
            .any(|q| q.fields().starts_with(&p.path) || p.path.starts_with(q.fields()))
        {
            self.caused(
                format!("IR uses moved place '{}'", p.display()),
                span.clone(),
                self.origins().slot(&p.root),
                "A moved place cannot be used again until ownership is re-established.",
            );
        }
        let moves = pass == Pass::Sink
            && if p.path.is_empty() {
                self.mode(&slot.ty) != Mode::Copy
            } else {
                self.world
                    .field(&slot.ty, &p.path)
                    .is_some_and(|ty| self.mode(&ty) != Mode::Copy)
            };
        let exclusive = pass == Pass::Inout || moves;
        // Two-phase borrows (§4.3): an `inout` argument loan is only
        // reserved until the call that consumes it activates it
        // ([`Flow::activate`]), so while the call's arguments are evaluated
        // it admits shared reads of its place and conflicts only with
        // writes, moves and `inout` loans.
        for (id, loans) in &s.loans {
            let conflicts = loans.iter().any(|(loan, mode)| {
                self.graph.overlaps(p, loan)
                    && (exclusive || (*mode == Pass::Inout && !self.reservable.contains(id)))
            });
            if conflicts {
                self.caused(
                    format!(
                        "IR access to '{}' overlaps active loan '{}'",
                        p.display(),
                        loans.iter()
                            .map(|(place, _)| place.display())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ),
                    span.clone(),
                    self.origins().value(*id).map(|(span,_)|(span,"this IR read requests the conflicting access")).into_iter().chain(self.origins().slot(&p.root)),
                    "Overlapping access must respect the shared or exclusive permission of each active loan.",
                );
            }
        }
        let declared_mode = if slot.projection_modes.is_empty() {
            slot.pass
        } else if let Some((_, mode)) = slot
            .projection_modes
            .iter()
            .find(|(fields, _)| p.path.starts_with(fields))
        {
            *mode
        } else {
            self.error(
                format!(
                    "IR access to '{}' exceeds the declared projections",
                    p.display()
                ),
                span.clone(),
            );
            return;
        };
        if pass == Pass::Inout && declared_mode == Pass::In {
            self.caused(
                "IR mutates a shared parameter",
                span.clone(),
                self.origins().slot(&p.root),
                "Shared parameters do not grant mutation permission.",
            );
        }
        if moves {
            if declared_mode != Pass::Sink {
                self.caused(
                    "IR moves from a borrowed parameter",
                    span.clone(),
                    self.origins().slot(&p.root),
                    "Borrowed parameters do not transfer ownership to this function.",
                );
            }
            if !p.path.is_empty() && self.mode(&slot.ty) == Mode::Linear {
                self.caused(
                    "IR must destructure a linear aggregate before moving fields",
                    span.clone(),
                    self.origins().slot(&p.root),
                    "Consume the full linear aggregate through its supported destructuring rules.",
                );
            }
            s.slots
                .get_mut(p.root.as_str())
                .unwrap()
                .moved
                .insert(MovedPath::new(&p.path));
        }
    }
    /// Activates the reserved `inout` loans among a call's `args`. A shared
    /// read made while the arguments were evaluated has been consumed by its
    /// own operation by then, unless it is itself an argument of this call,
    /// as in `s.extend(in s[..])`: such a loan is still live when the callee
    /// runs, so it may not overlap an activated `inout` loan. (An `inout`
    /// loan taken after another is refused when it is taken, in `access`.)
    fn activate(&mut self, s: &State<'_>, args: &[ir::Argument], span: &Span) {
        for a in args {
            let Some(places) = s
                .loans
                .get(&a.value)
                .filter(|ps| ps.iter().any(|(_, mode)| *mode == Pass::Inout))
            else {
                continue;
            };
            for b in args {
                let Some(loans) = s.loans.get(&b.value) else {
                    continue;
                };
                // A scalar is read into its parameter's word before the call
                // runs (two-phase argument loans, §4.3), so it does not alias
                // the activated `inout` place. Copy aggregates may be lent by
                // address and stay refused.
                if b.pass != Pass::Inout && crate::check::is_scalar_type(&s.values[&b.value].ty) {
                    continue;
                }
                if a.value == b.value {
                    continue;
                }
                if let Some((q, _)) =
                    loans
                        .iter()
                        .filter(|(_, mode)| *mode == Pass::In)
                        .find(|(q, _)| {
                            places
                                .iter()
                                .any(|(p, mode)| *mode == Pass::Inout && self.graph.overlaps(p, q))
                        })
                {
                    self.caused(
                        format!(
                            "IR call activates inout loan '{}' while its argument loan '{}' is live",
                            places
                                .iter()
                                .filter(|(_, mode)| *mode == Pass::Inout)
                                .map(|(place, _)| place.display())
                                .collect::<Vec<_>>()
                                .join(", "),
                            q.display()
                        ),
                        span.clone(),
                        self.origins()
                            .value(b.value)
                            .map(|(span, _)| (span, "the overlapping argument loan is taken here")),
                        "A reserved inout loan becomes exclusive when its call runs, so no argument of the same call may borrow its place.",
                    );
                }
            }
        }
    }
    fn bind(
        &mut self,
        s: &mut State<'a>,
        p: &'a Pattern,
        t: Rc<Type>,
        origin: ValueId,
        pass: Pass,
    ) {
        match &p.kind {
            PatternKind::Bind(n) => {
                s.slots.insert(
                    n,
                    SlotState {
                        ty: t,
                        pass,
                        projection_modes: Rc::from([]),
                        moved: BTreeSet::new(),
                    },
                );
            }
            PatternKind::Wild => {
                if pass == Pass::Sink && self.mode(&t) == Mode::Linear {
                    self.caused(
                        "IR wildcard discards a linear value",
                        p.span.clone(),
                        self.origins().value(origin),
                        "Linear components must be consumed rather than discarded by a wildcard.",
                    );
                }
            }
            PatternKind::Tuple(ps) => {
                if let Type::Tuple(ts) = &*t {
                    for (p, t) in ps.iter().zip(ts) {
                        self.bind(s, p, Rc::new(t.clone()), origin, pass);
                    }
                }
            }
            PatternKind::Constructor { name, fields, .. } => {
                if let Some((a, v)) = self.world.constructor(name) {
                    let args = if let Type::Named(_, args) = &*t {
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
                            self.bind(s, p, Rc::new(substitute(&f.ty, &vars)), origin, pass);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    fn frame(&mut self, s: &State<'_>, instruction: &Instruction) {
        let span = &instruction.span;
        let pad = self.function.fission.pads.get(&instruction.dest);
        if let Some(pad) = pad
            && (!pad.valid_layout(self.function.fission.bytes)
                || pad.steps.iter().any(|step| {
                    !s.slots.get(step.ticket.as_str()).is_some_and(|slot| {
                        slot.moved.is_empty()
                            && slot.pass == Pass::Sink
                            && step.function.strip_prefix(REAP_PREFIX) == Some(slot.ty.name())
                    })
                }))
        {
            self.error("invalid reaper slice or escrow subframe", span.clone());
        }
        for (n, v) in &s.slots {
            // A handler body's external captures live in the enclosing
            // frame. An abort that escapes the handler is checked there at
            // the `Handle` instruction; one the handler catches leaves them
            // in place (the checker requires the body not to consume them).
            if v.pass == Pass::Sink
                && self.mode(&v.ty) == Mode::Linear
                && !v.moved.contains(&MovedPath::Root)
                && !self.external_captures.contains(*n)
                && !pad.is_some_and(|p| {
                    p.steps.iter().any(|step| {
                        step.ticket == *n
                            && self
                                .world
                                .functions
                                .get(&step.function)
                                .and_then(|f| f.params.first())
                                .is_some_and(|p| p.ty.name() == v.ty.name())
                    })
                })
            {
                self.caused(
                    format!("abortable effect may abandon linear place '{n}'"),
                    span.clone(),
                    self.origins().slot(n),
                    "An abortable operation must not abandon a live owned linear place.",
                );
            }
        }
        for (id, v) in &s.values {
            if v.owned && !v.consumed && self.mode(&v.ty) == Mode::Linear {
                // The first result's mode depends on the same scope
                // instantiation as the second child's open effect row.
                // check::apply verifies that pair at every direct call.
                // Match the two exact occurrences, never other temporaries.
                if let Some(f) = self.world.functions.get(&self.function.name)
                    && let Some((left, right)) = checked_pulse_sites(f)
                    && span == right
                    && self
                        .origins()
                        .value(*id)
                        .is_some_and(|(site, _)| site == *left)
                {
                    continue;
                }
                self.caused(
                    format!("abortable effect may abandon linear temporary %{id}"),
                    span.clone(),
                    self.origins().value(*id),
                    "An abortable operation must not abandon a live owned linear temporary.",
                );
            }
            // An `inout` loan may cross an abort (keep-writes, manuscript
            // §4.3 `PostCall_abort`): the loaned place stays in this frame.
        }
    }
    fn end(&mut self, s: &State<'_>, span: &Span) {
        for (n, v) in &s.slots {
            if v.pass == Pass::Sink
                && self.mode(&v.ty) == Mode::Linear
                && !v.moved.contains(&MovedPath::Root)
                && !self.external_captures.contains(*n)
            {
                self.caused(
                    format!("linear place '{n}' remains live at IR return"),
                    span.clone(),
                    self.origins().slot(n),
                    "Each owned linear place must be consumed on every returning path.",
                );
            }
        }
        for (id, v) in &s.values {
            if v.owned && !v.consumed && self.mode(&v.ty) == Mode::Linear {
                self.caused(
                    format!("linear temporary %{id} remains live at IR return"),
                    span.clone(),
                    self.origins().value(*id),
                    "Each owned linear temporary must be consumed on every returning path.",
                );
            }
        }
    }
    fn element_view(&self, value: ValueId) -> Option<Pass> {
        self.views.get(&value).copied()
    }
    fn instruction(&mut self, s: &mut State<'a>, i: &'a Instruction) {
        let mut owned = true;
        let mut loan = None;
        match &i.op {
            Op::Read {
                root,
                path,
                pass,
                projections,
            } => {
                let p = Place {
                    root: root.clone(),
                    path: path.clone(),
                };
                let read_pass = pass;
                let mut pass = *pass;
                if pass == Pass::Sink
                    && self.scrutinees.contains(&i.dest)
                    && s.slots
                        .get(root.as_str())
                        .is_some_and(|slot| slot.pass != Pass::Sink)
                    && self.mode(&i.ty) != Mode::Copy
                {
                    pass = Pass::In;
                }
                if pass == Pass::Sink
                    && path.is_empty()
                    && self.callees.contains(&i.dest)
                    && s.slots
                        .get(root.as_str())
                        .is_some_and(|slot| slot.pass != Pass::Sink)
                    && matches!(&i.ty, Type::Function { mode, .. } if *mode != Mode::Copy)
                {
                    pass = Pass::In;
                }
                let declared = self
                    .projected_calls
                    .get(&i.dest)
                    .copied()
                    .unwrap_or_default();
                let places: Loan = if projections.is_empty() {
                    Rc::from([(p, pass)])
                } else {
                    projections
                        .iter()
                        .enumerate()
                        .map(|(index, fields)| {
                            let mut place = p.clone();
                            place.path.extend(fields.clone());
                            (place, declared.get(index).copied().unwrap_or(pass))
                        })
                        .collect()
                };
                if s.slots.contains_key(root.as_str()) || !self.world.functions.contains_key(root) {
                    for (p, mode) in places.iter() {
                        self.access(s, p, *mode, &i.span);
                    }
                }
                if pass != Pass::Sink {
                    owned = false;
                    // A borrowed scrutinee lends its place to the arms'
                    // bindings, which the checker keeps from conflicting
                    // with any write (§4.3); it takes no value loan.
                    if *read_pass != Pass::Sink
                        && (*read_pass != Pass::In || !self.scrutinees.contains(&i.dest))
                    {
                        loan = Some(places);
                    }
                }
            }
            Op::Bind { pattern, value } => {
                let t = s
                    .values
                    .get(value)
                    .map(|v| v.ty.clone())
                    .unwrap_or_else(|| Rc::new(Type::Infer));
                // A borrowed scrutinee binds borrows of its payloads.
                let view = self.element_view(*value);
                let pass = if let Some(pass) = view {
                    pass
                } else if self.scrutinees.contains(value)
                    && s.values.get(value).is_some_and(|v| !v.owned)
                {
                    Pass::In
                } else {
                    self.consume(s, *value, &i.span);
                    Pass::Sink
                };
                self.bind(s, pattern, t, *value, pass);
            }
            Op::Write { place, op, value } => {
                self.consume(s, *value, &i.span);
                let mut path = place.split('.');
                let p = Place {
                    root: path.next().unwrap_or("").into(),
                    path: path.map(str::to_owned).collect(),
                };
                // A plain assignment re-initializes a place whose old value
                // was moved out (the drop of an overwritten `.vsys` handle
                // moves it into its drop import first, §16.3).
                if op == "="
                    && let Some(slot) = s.slots.get_mut(p.root.as_str())
                {
                    slot.moved.retain(|q| !q.fields().starts_with(&p.path));
                }
                self.access(s, &p, Pass::Inout, &i.span);
                if let Some(slot) = s.slots.get(p.root.as_str()) {
                    let t = self.world.field(&slot.ty, &p.path).unwrap_or(Type::Infer);
                    // An initialization store was proved disjoint and
                    // write-only by the checker. It has no old obligation.
                    let initialization = op == "="
                        && self
                            .world
                            .initializers
                            .contains(&(i.span.start, i.span.end));
                    if !initialization
                        && self.mode(&t) == Mode::Linear
                        && !self.world.contracts.out_param(&self.function.name, &p.root)
                    {
                        self.caused(
                            "IR assignment overwrites a linear obligation",
                            i.span.clone(),
                            self.origins().slot(&p.root),
                            "Overwriting an owned linear obligation would discard it.",
                        );
                    }
                }
            }
            Op::Unary(_, v) | Op::Exit { value: v, .. } => self.consume(s, *v, &i.span),
            Op::Loop => {}
            Op::Binary(op, a, b) => {
                for v in [a, b] {
                    // A string comparison borrows its operands (§13 strings):
                    // it releases their loans instead of consuming them.
                    if crate::strings::is_comparison(op)
                        && let Some(x) = s.values.get(v)
                        && !x.owned
                        && crate::strings::is_text(&x.ty)
                    {
                        s.release(*v);
                    } else {
                        self.consume(s, *v, &i.span);
                    }
                }
            }
            Op::Tuple(vs) => {
                for v in vs {
                    self.consume(s, *v, &i.span)
                }
            }
            Op::Vector { args, .. } => {
                // Operands are `in` reads (lanes are copy, a string is a
                // shared borrow): the operation releases their loans.
                for v in args {
                    if !s.release(*v) {
                        self.consume(s, *v, &i.span)
                    }
                }
            }
            Op::Tiled { args, .. } | Op::Seq { args, .. } | Op::Fip { args, .. } => {
                // An element view's `try_get` (§13) names an element its
                // sequence keeps owning.
                if matches!(i.op, Op::Seq { .. })
                    && self
                        .world
                        .element_views
                        .contains_key(&(i.span.start, i.span.end))
                {
                    owned = false;
                }
                self.activate(s, args, &i.span);
                for a in args {
                    if a.pass == Pass::Sink {
                        self.consume(s, a.value, &i.span);
                    } else {
                        s.release(a.value);
                    }
                }
            }
            Op::Data(_, fs) => {
                for (_, v) in fs {
                    self.consume(s, *v, &i.span)
                }
            }
            Op::Project(v, _) => {
                if s.values
                    .get(v)
                    .is_some_and(|v| self.mode(&v.ty) == Mode::Linear)
                {
                    self.caused("projection would abandon a temporary linear aggregate", i.span.clone(), self.origins().value(*v), "A linear aggregate must retain all of its ownership obligations when destructured.");
                }
                self.consume(s, *v, &i.span);
            }
            Op::Index(v, n) => {
                self.consume(s, *v, &i.span);
                self.consume(s, *n, &i.span);
            }
            Op::Call { callee, args, .. } => {
                self.activate(s, args, &i.span);
                for a in args {
                    if a.pass == Pass::Sink {
                        self.consume(s, a.value, &i.span);
                    } else {
                        s.release(a.value);
                    }
                }
                let effectful = if let Some(f) = self.world.functions.get(callee) {
                    let vars = self
                        .world
                        .calls
                        .get(&(i.span.start, i.span.end))
                        .cloned()
                        .unwrap_or_default();
                    let row = substitute_effects(&f.effects, &vars);
                    row.tail.is_some()
                        || row
                            .instances
                            .iter()
                            .any(|e| self.world.effects.get(&e.name).is_some_and(|d| !d.linear))
                } else {
                    callee
                        .split_once("::")
                        .and_then(|(e, _)| self.world.effects.get(e))
                        .is_some_and(|e| !e.linear)
                };
                if effectful {
                    self.frame(s, i);
                }
            }
            Op::Indirect { callee, args } => {
                let row = s.values.get(callee).and_then(|v| {
                    if let Type::Function { effects, .. } = &*v.ty {
                        Some(effects.clone())
                    } else {
                        None
                    }
                });
                if let Some(v) = s.values.get(callee)
                    && !v.owned
                    && matches!(&*v.ty, Type::Function { mode, .. } if *mode != Mode::Copy)
                {
                    // A lent function parameter is read by its call (§4.2).
                    s.release(*callee);
                } else {
                    self.consume(s, *callee, &i.span);
                }
                self.activate(s, args, &i.span);
                for a in args {
                    if a.pass == Pass::Sink {
                        self.consume(s, a.value, &i.span);
                    } else {
                        s.release(a.value);
                    }
                }
                if row.is_some_and(|r| {
                    r.tail.is_some()
                        || r.instances
                            .iter()
                            .any(|e| self.world.effects.get(&e.name).is_some_and(|d| !d.linear))
                }) {
                    self.frame(s, i);
                }
            }
            Op::Try(v) => {
                self.consume(s, *v, &i.span);
                self.frame(s, i);
            }
            Op::Closure { moves, .. } | Op::Handle { moves, .. } => {
                for p in moves {
                    self.access(s, p, Pass::Sink, &i.span);
                }
            }
            Op::Constant(_) | Op::Unit => {}
        }
        // Primitive failures (RuntimeError and ArithOverflow) abort like Fail.
        if i.fallible
            || self.world.partial_ops.contains(&(i.span.start, i.span.end))
            || self
                .world
                .overflow_ops
                .contains(&(i.span.start, i.span.end))
        {
            self.frame(s, i);
        }
        if let Op::Handle {
            state_value: Some(value),
            ..
        } = &i.op
        {
            self.consume(s, *value, &i.span);
        }
        if let Op::Handle { expr, .. } = &i.op
            && self
                .world
                .handler_effects
                .get(&(expr.span.start, expr.span.end))
                .is_some_and(|row| {
                    row.tail.is_some()
                        || row
                            .instances
                            .iter()
                            .any(|e| self.world.effects.get(&e.name).is_some_and(|e| !e.linear))
                })
        {
            self.frame(s, i);
        }
        // Bind/Write have Unit results regardless of the expression used for their ranges.
        let ty = if matches!(i.op, Op::Bind { .. } | Op::Write { .. }) {
            Rc::new(Type::unit())
        } else {
            let at = std::ptr::from_ref(i) as usize;
            Rc::clone(
                self.result_types
                    .entry(at)
                    .or_insert_with(|| Rc::new(i.ty.clone())),
            )
        };
        s.define(
            i.dest,
            ValueState {
                ty,
                owned,
                consumed: false,
            },
            loan,
        );
    }
    /// Joins `b` into `out` at a CFG join, and says whether `out` changed.
    /// It works in place because the dataflow in [`Self::function`] calls
    /// it on every edge: copying a large function's whole state to build
    /// the join, then comparing it with the old one, was most of checking
    /// its package.
    fn merge(&mut self, out: &mut State<'a>, b: &State<'a>, span: &Span) -> bool {
        let mut changed = false;
        for (n, slot) in &b.slots {
            if let Some(old) = out.slots.get_mut(n) {
                // The cheap tests come first: `mode` is pure, so the order
                // does not change the answer (#1331).
                let x = old.pass == Pass::Sink
                    && !old.moved.contains(&MovedPath::Root)
                    && self.mode(&old.ty) == Mode::Linear;
                let y = slot.pass == Pass::Sink
                    && !slot.moved.contains(&MovedPath::Root)
                    && self.mode(&slot.ty) == Mode::Linear;
                if x != y {
                    self.caused(format!("linear place '{n}' has inconsistent ownership at a CFG join"), span.clone(), self.origins().slot(n), "Ownership of a linear place must agree on the incoming control-flow edges.");
                }
                for path in &slot.moved {
                    if !old.moved.contains(path) {
                        old.moved.insert(path.clone());
                        changed = true;
                    }
                }
            } else {
                if slot.pass == Pass::Sink
                    && !slot.moved.contains(&MovedPath::Root)
                    && self.mode(&slot.ty) == Mode::Linear
                {
                    self.caused(format!("linear place '{n}' survives only one CFG edge"), span.clone(), self.origins().slot(n), "An owned linear place cannot disappear on another incoming control-flow edge.");
                }
                out.slots.insert(n, slot.clone());
                changed = true;
            }
        }
        // Both maps are in key order, so walk them together instead of
        // looking each of `b`'s values up in `out`: in a large function,
        // those lookups were most of the dataflow's time. Values that are
        // new to `out` are added after the walk.
        let mut added = Vec::new();
        let mut olds = out.values.iter_mut().peekable();
        for (id, value) in &b.values {
            while olds.next_if(|o| o.0 < id).is_some() {}
            if let Some((_, old)) = olds.next_if(|o| o.0 == id) {
                if old.owned && old.consumed != value.consumed && self.mode(&old.ty) == Mode::Linear
                {
                    self.caused(format!("linear temporary %{id} has inconsistent ownership at a CFG join"), span.clone(), self.origins().value(*id), "Ownership of a linear temporary must agree on incoming control-flow edges.");
                }
                if value.consumed && !old.consumed {
                    old.consumed = true;
                    out.loans.remove(id);
                    changed = true;
                }
            } else {
                added.push((*id, value.clone()));
                if let Some(loan) = b.loans.get(id) {
                    out.loans.insert(*id, loan.clone());
                }
                changed = true;
            }
        }
        out.values.extend(added);
        changed
    }
    fn function(&mut self, f: &'a FunctionIr) {
        if f.blocks.is_empty() {
            return;
        }
        self.collect_uses(f);
        let terminal_entry = f.blocks.len() == 1
            && matches!(
                f.blocks[0].terminator,
                Terminator::Return(_) | Terminator::Unreachable
            );
        let mut initial = State::default();
        // A lent closure's body (§4.2) borrows its captures `in`.
        let lent = self.world.lent_closures.get(&f.name);
        for p in &f.params {
            let borrowed =
                p.pass == Pass::Sink && lent.is_some_and(|names| names.contains(&p.name));
            initial.slots.insert(
                &p.name,
                SlotState {
                    ty: Rc::new(p.ty.clone()),
                    pass: if self
                        .world
                        .scoped_writes
                        .get(&f.name)
                        .is_some_and(|names| names.contains(&p.name))
                    {
                        Pass::Inout
                    } else if borrowed {
                        Pass::In
                    } else {
                        p.pass
                    },
                    projection_modes: p
                        .projections
                        .iter()
                        .cloned()
                        .zip(p.projection_passes.iter().copied())
                        .collect(),
                    moved: BTreeSet::new(),
                },
            );
        }
        let mut incoming = vec![None; f.blocks.len()];
        incoming[0] = Some(initial);
        let mut queue = VecDeque::from([0]);
        // Which blocks are in `queue`, so that queueing a block does not
        // scan the whole queue.
        let mut queued = vec![false; f.blocks.len().max(1)];
        queued[0] = true;
        let mut visits = 0;
        while let Some(block) = queue.pop_front() {
            queued[block] = false;
            visits += 1;
            if visits
                > f.blocks
                    .len()
                    .saturating_mul(DATAFLOW_VISITS_PER_BLOCK)
                    .max(MIN_DATAFLOW_VISITS)
            {
                self.error("IR ownership dataflow did not converge", 0..0);
                break;
            }
            // A terminal entry cannot be revisited, so it can take its input.
            let mut state = if terminal_entry {
                incoming[block].take()
            } else {
                incoming[block].clone()
            }
            .expect("queued block has input");
            self.local_consumes.clear();
            let b = &f.blocks[block];
            let mut diverges = false;
            for i in &b.instructions {
                self.instruction(&mut state, i);
                if i.ty.name() == "Never" {
                    diverges = true;
                    break;
                }
            }
            if diverges {
                continue;
            }
            let span = b
                .instructions
                .last()
                .map(|i| i.span.clone())
                .unwrap_or(0..0);
            let edges: Vec<(usize, &[ValueId])> = match &b.terminator {
                Terminator::Return(v) => {
                    self.consume(&mut state, *v, &span);
                    self.end(&state, &span);
                    vec![]
                }
                Terminator::Jump { block, args } => vec![(*block, args)],
                Terminator::Branch { yes, no, .. } => vec![(*yes, &[]), (*no, &[])],
                Terminator::Match { arms, .. } => arms.iter().map(|&(_, b)| (b, &[][..])).collect(),
                Terminator::Unreachable => vec![],
            };
            let last = edges.len().saturating_sub(1);
            for (k, (target, args)) in edges.into_iter().enumerate() {
                // The last edge takes the block's state instead of a copy.
                let mut edge = if k == last {
                    std::mem::take(&mut state)
                } else {
                    state.clone()
                };
                for (arg, param) in args.iter().zip(&f.blocks[target].params) {
                    self.consume(&mut edge, *arg, &span);
                    edge.define(
                        *param,
                        ValueState {
                            ty: Rc::clone(
                                self.param_types
                                    .entry(*param)
                                    .or_insert_with(|| Rc::new(f.values[param].clone())),
                            ),
                            owned: true,
                            consumed: false,
                        },
                        None,
                    );
                }
                let changed = match &mut incoming[target] {
                    Some(old) => self.merge(old, &edge, &span),
                    slot @ None => {
                        *slot = Some(edge);
                        true
                    }
                };
                if changed && !queued[target] {
                    queued[target] = true;
                    queue.push_back(target);
                }
            }
        }
    }
}
