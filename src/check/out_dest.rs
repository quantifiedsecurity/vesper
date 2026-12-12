use super::{Checker, Env, Place, World};
use crate::ast::{Expr, ExprKind, Literal, PARAM_INDEX_RANGE, PartITerm};
use crate::{
    ast::{
        Diagnostic, Mode, OUT_STORAGE, PARAM_INDEX_SELECTOR, Param, Pass, PatternKind, Span, Type,
    },
    ir::{FunctionIr, Op, Terminator, ValueId},
};
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::ops::Range;
use std::rc::Rc;
use vesper_core::out_tree::{FieldId, FieldSchema, Limits, OutInitTree};

pub(super) const DESTINATION: &str = "E1595";

fn error(span: &Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(DESTINATION, message, span.clone())
}

// Unlike sequence loans these views point inside a fixed tuple. Keep the
// segment free of dots since Place IR also serializes paths as dotted names.
const SLICE: &str = "$out_slice:";
const OPEN_END: usize = usize::MAX;
const INDEX: &str = "$out_index:";
pub(crate) fn index(segment: &str) -> Option<&str> {
    segment.strip_prefix(INDEX)
}

pub(crate) fn indexed(name: &str) -> String {
    format!("{INDEX}{name}")
}

pub(crate) fn slice(segment: &str) -> Option<Range<usize>> {
    let (lo, hi) = segment.strip_prefix(SLICE)?.split_once(':')?;
    Some(lo.parse().ok()?..hi.parse().ok()?)
}

pub(crate) fn bounded_slice(segment: &str, len: usize) -> Option<Range<usize>> {
    let mut range = slice(segment)?;
    if range.end == OPEN_END {
        range.end = len;
    }
    Some(range)
}

/// Translate a projection through a view to the caller's index space.
/// The original path is still type-checked one projection at a time so
/// that narrowing a view can never hide an out-of-bounds intermediate.
pub(super) fn absolute_path(path: &[String]) -> Option<Cow<'_, [String]>> {
    if !path
        .split_last()
        .is_some_and(|(_, prefix)| prefix.iter().any(|p| p.starts_with(SLICE)))
    {
        return Some(Cow::Borrowed(path));
    }
    let mut result = Vec::<String>::with_capacity(path.len());
    for part in path {
        if let Some(outer) = result.last().and_then(|s| slice(s)) {
            let offset = |pos| outer.start.checked_add(pos);
            result.pop();
            if let Some(inner) = bounded_slice(part, outer.len()) {
                if inner.is_empty() || inner.end > outer.len() {
                    return None;
                }
                result.push(format!(
                    "{SLICE}{}:{}",
                    offset(inner.start)?,
                    offset(inner.end)?
                ));
            } else {
                let index = part.parse::<usize>().ok()?;
                if index >= outer.len() {
                    return None;
                }
                result.push(offset(index)?.to_string());
            }
        } else {
            result.push(part.clone());
        }
    }
    Some(Cow::Owned(result))
}

fn literal(e: &Expr) -> Option<usize> {
    match e.kind {
        ExprKind::Literal(Literal::Int(n)) => n.try_into().ok(),
        _ => None,
    }
}

/// Lower proven index and half-open slice arguments to checked places.
/// The checker validates their extent against the instantiated array.
pub(super) fn project(e: &mut Expr) -> Result<(), Diagnostic> {
    let ExprKind::Index(base, index) = &mut e.kind else {
        if let ExprKind::Field(base, _) = &mut e.kind {
            project(base)?;
        }
        return Ok(());
    };
    project(base)?;
    let invalid = || {
        error(
            &index.span,
            "out requires a proven index or bounded half-open interval",
        )
    };
    let segment = if let ExprKind::Binary(op, lo, hi) = &index.kind
        && op == ".."
    {
        let start = literal(lo).ok_or_else(invalid)?;
        // The parser spells an omitted upper bound as a synthetic
        // `base.len()`. Resolve it from the fixed layout, never by reading
        // the uninitialized destination.
        let end = if let ExprKind::Call {
            callee,
            types,
            args,
        } = &hi.kind
            && types.is_empty()
            && args.is_empty()
            && let ExprKind::Field(receiver, method) = &callee.kind
            && method == "len"
            && super::Place::from_expr(receiver).is_some()
            && super::Place::from_expr(receiver) == super::Place::from_expr(base)
        {
            OPEN_END
        } else {
            let n = literal(hi).ok_or_else(invalid)?;
            if n > Limits::default().max_nodes {
                return Err(invalid());
            }
            n
        };
        if start >= end {
            return Err(invalid());
        }
        format!("{SLICE}{start}:{end}")
    } else if let ExprKind::Name(name) = &index.kind {
        indexed(name)
    } else {
        literal(index).ok_or_else(invalid)?.to_string()
    };
    e.kind = ExprKind::Field(base.clone(), segment);
    Ok(())
}

// A length-indexed destination has no initialized Slice header in the
// caller. Its ABI is the address of the first element, with the extent
// fixed by the signature. Reuse the array layout and coverage rules.
pub(super) fn lower_slice(ty: &mut Type, span: &Span) -> Result<(), Diagnostic> {
    let Type::Named(name, args) = ty else {
        return Ok(());
    };
    if name != crate::seq::SLICE_TYPE {
        return Ok(());
    }
    let invalid = || {
        error(
            span,
            "out Slice needs a positive constant extent within destination limits",
        )
    };
    let [element, Type::Named(extent, arg)] = args.as_slice() else {
        return Err(invalid());
    };
    let len = match arg.as_slice() {
        [] => extent.parse::<usize>().ok(),
        [Type::PartITerm(term)]
            if extent == crate::ast::GHOST_INDEX_EXPR
                && let PartITerm::Expr(expr) = term.as_ref() =>
        {
            literal(expr)
        }
        _ => None,
    }
    .ok_or_else(invalid)?;
    if len == 0
        || len.saturating_mul(crate::parser::type_leaves(element)) >= Limits::default().max_nodes
    {
        return Err(invalid());
    }
    *ty = Type::Tuple(vec![element.clone(); len]);
    Ok(())
}

/// A selector on a parameter narrows its obligations, keeping the original
/// array layout and index space in the callee.
pub(super) fn selector(p: &mut Param) -> Result<BTreeSet<usize>, Diagnostic> {
    let invalid = || {
        error(
            &p.span,
            "out selector requires distinct in-bounds constant array indices",
        )
    };
    let Type::Named(_, args) = &mut p.ty else {
        return Err(invalid());
    };
    let [array, selector] = args.as_mut_slice() else {
        return Err(invalid());
    };
    lower_slice(array, &p.span)?;
    let (_, len) = crate::arrays::element(array).ok_or_else(invalid)?;
    if len > Limits::default().max_nodes {
        return Err(invalid());
    }
    let bound = |ty: &Type, default| match ty {
        Type::Infer => Ok(default),
        Type::PartITerm(t) if let PartITerm::Expr(e) = t.as_ref() => literal(e).ok_or_else(invalid),
        _ => Err(invalid()),
    };
    let mut indices = BTreeSet::new();
    match selector {
        Type::Named(n, limits)
            if n == PARAM_INDEX_RANGE
                && let [lo, hi] = limits.as_slice() =>
        {
            let (start, end) = (bound(lo, 0)?, bound(hi, len)?);
            if start >= end || end > len {
                return Err(invalid());
            }
            indices.extend(start..end);
        }
        Type::Tuple(items) if !items.is_empty() => {
            for item in items {
                let index = bound(item, len)?;
                if index >= len || !indices.insert(index) {
                    return Err(invalid());
                }
            }
        }
        _ => return Err(invalid()),
    }
    p.ty = array.clone();
    Ok(indices)
}

struct CfgSlot {
    schema: FieldSchema,
    paths: Paths,
    parameter: bool,
    restricted: bool,
    span: Span,
}

type Paths = BTreeMap<Vec<String>, Vec<FieldId>>;

// Propagate declared mode floors. A linear struct can have only Copy fields,
// and a product with a linear child can still have droppable siblings.
fn schema(
    world: &World,
    ty: &Type,
    span: &Span,
    floor: Mode,
    names: &mut Vec<String>,
    ids: &mut Vec<FieldId>,
    paths: &mut Paths,
) -> Result<FieldSchema, Diagnostic> {
    let limits = Limits::default();
    let too_large = || error(span, "out destination exceeds field-tree limits");
    if ids.len() > limits.max_depth || paths.len() >= limits.max_nodes {
        return Err(too_large());
    }
    paths.insert(names.clone(), ids.clone());
    let mut children = BTreeMap::new();
    let mut add = |index, name, child: &Type, mode| {
        let id = FieldId(u16::try_from(index).map_err(|_| too_large())?);
        names.push(name);
        ids.push(id);
        children.insert(
            id,
            schema(world, child, span, floor.join(mode), names, ids, paths)?,
        );
        ids.pop();
        names.pop();
        Ok::<_, Diagnostic>(())
    };
    if let Type::Tuple(items) = ty {
        for (index, child) in items.iter().enumerate() {
            add(index, index.to_string(), child, Mode::Copy)?;
        }
    } else if let Some(adt) = world.adts.get(ty.name())
        && !adt.is_enum
        && ty.name() != crate::fip::BOX_TYPE
        && let [variant] = adt.variants.as_slice()
    {
        for (index, field) in variant.fields.iter().enumerate() {
            let child = world
                .field(ty, std::slice::from_ref(&field.name))
                .ok_or_else(|| error(span, "unknown out field"))?;
            add(
                index,
                field.name.clone(),
                &child,
                adt.mode.join(field.modality.unwrap_or(Mode::Copy)),
            )?;
        }
    } else if !super::is_scalar_type(ty) || ty.name() == "Never" {
        return Err(error(span, format!("unsupported out storage type {ty}")));
    }
    if children.is_empty() {
        Ok(FieldSchema::Leaf {
            mode: floor.join(world.mode(ty, &BTreeMap::new())),
        })
    } else {
        Ok(FieldSchema::Struct(children))
    }
}

impl CfgSlot {
    fn new(world: &World, ty: &Type, span: &Span, parameter: bool) -> Result<Self, Diagnostic> {
        let mut paths = Paths::new();
        Ok(Self {
            schema: schema(
                world,
                ty,
                span,
                Mode::Copy,
                &mut vec![],
                &mut vec![],
                &mut paths,
            )?,
            paths,
            parameter,
            restricted: false,
            span: span.clone(),
        })
    }

    fn write(
        &self,
        state: &mut OutInitTree,
        path: &[String],
        span: &Span,
    ) -> Result<(), Diagnostic> {
        if self.restricted && path.is_empty() {
            return Err(error(span, "whole-array write exceeds out selector"));
        }
        if let Some((last, prefix)) = path.split_last()
            && let Some(mut range) = slice(last)
        {
            if range.end == OPEN_END {
                range.end = self
                    .paths
                    .keys()
                    .filter(|p| p.len() == prefix.len() + 1 && p.starts_with(prefix))
                    .count();
            }
            for index in range {
                let mut child = prefix.to_vec();
                child.push(index.to_string());
                self.write(state, &child, span)?;
            }
            return Ok(());
        }
        let ids = self
            .paths
            .get(path)
            .ok_or_else(|| error(span, "invalid out projection"))?;
        state
            .initialize_path(ids, &self.schema, Limits::default())
            .map_err(|e| error(span, format!("overlapping out initialization ({e:?})")))
    }
}

type State = BTreeMap<String, OutInitTree>;

// Preserve concrete range indices across loop backedges. Iterations with
// distinct counters cannot meet at a join. Unknown bounds still visit both
// successors, so neither a zero-trip loop nor an early break proves coverage.
pub(super) type Counters = BTreeMap<String, usize>;
const MAX_CFG_NODES: usize = 1 << 20;

#[derive(Default)]
pub(super) struct Indices {
    values: BTreeMap<ValueId, usize>,
    pub(super) conditions: BTreeMap<ValueId, bool>,
}

impl Indices {
    pub(super) fn observe(&mut self, id: ValueId, op: &Op, locals: &mut Counters) {
        let assign = |locals: &mut Counters, name: &str, source: Option<ValueId>| {
            if let Some(value) = source.and_then(|v| self.values.get(&v)) {
                locals.insert(name.to_owned(), *value);
            } else {
                locals.remove(name);
            }
        };
        match op {
            Op::Constant(Literal::Int(n)) if let Ok(v) = usize::try_from(*n) => {
                self.values.insert(id, v);
            }
            Op::Read { root, path, .. }
                if path.is_empty()
                    && let Some(v) = locals.get(root) =>
            {
                self.values.insert(id, *v);
            }
            Op::Bind { pattern, value } if let PatternKind::Bind(name) = &pattern.kind => {
                assign(locals, name, Some(*value));
            }
            Op::Write { place, op, value } => assign(locals, place, (op == "=").then_some(*value)),
            Op::Call { args, .. } => {
                for arg in args {
                    if arg.pass == Pass::Inout
                        && let Some(place) = &arg.place
                    {
                        locals.remove(&place.root);
                    }
                }
            }
            Op::Indirect { .. } | Op::Handle { .. } | Op::Closure { .. } => locals.clear(),
            Op::Binary(op, a, b)
                if let (Some(&a), Some(&b)) = (self.values.get(a), self.values.get(b)) =>
            {
                let test = match op.as_str() {
                    "<" => a < b,
                    "<=" => a <= b,
                    "==" => a == b,
                    "+" => {
                        if let Some(sum) = a.checked_add(b) {
                            self.values.insert(id, sum);
                        }
                        return;
                    }
                    _ => return,
                };
                self.conditions.insert(id, test);
            }
            _ => {}
        }
    }
}

pub(super) fn verify(world: &World, f: &FunctionIr) -> Result<(), Diagnostic> {
    let mut slots = BTreeMap::new();
    for p in &f.params {
        // Indexed destinations need the CFG's counted-loop and selector
        // proofs. Named fields, generic leaves and dynamic views retain
        // their full binding identity in the source checker.
        if world.contracts.out_param(&f.name, &p.name) && matches!(p.ty, Type::Tuple(_)) {
            let mut slot = CfgSlot::new(world, &p.ty, &p.span, true)?;
            if let Some(indices) = world.contracts.signatures[&f.name].selected.get(&p.name)
                && let FieldSchema::Struct(fields) = &mut slot.schema
            {
                slot.restricted = fields.len() != indices.len();
                fields.retain(|id, _| indices.contains(&usize::from(id.0)));
            }
            slots.insert(p.name.clone(), slot);
        }
    }
    let instructions = || f.blocks.iter().flat_map(|block| &block.instructions);
    let storage: BTreeSet<_> = instructions()
        .filter_map(|i| matches!(&i.op, Op::Unary(op, _) if op == OUT_STORAGE).then_some(i.dest))
        .collect();
    // Pulse children and uninit expressions carry the source proof across
    // the closure boundary. The ordinary CFG proof still checks every
    // fixed-layout destination and every explicit storage declaration.
    let mut source_writes: BTreeSet<_> = instructions()
        .filter_map(|i| {
            (matches!(i.op, Op::Read { .. })
                && world
                    .initializers
                    .contains(&super::contracts::site(&i.span)))
            .then_some(i.dest)
        })
        .collect();
    let mut destinations = BTreeMap::new();
    let mut pairs = BTreeMap::new();
    // The backend forms addresses at the call. Only immutable integer
    // bindings can be used for indexed loans, so evaluating the remaining
    // arguments cannot change the selected address.
    let mut written = BTreeSet::new();
    for i in instructions() {
        match &i.op {
            Op::Read {
                root,
                pass: Pass::Inout,
                ..
            } => {
                written.insert(root.as_str());
            }
            Op::Write { place, .. } => {
                written.insert(place.as_str());
            }
            Op::Tuple(values) if let [index, _] = values.as_slice() => {
                pairs.insert(i.dest, *index);
            }
            Op::Bind { pattern, value } if storage.contains(value) => {
                let PatternKind::Bind(name) = &pattern.kind else {
                    return Err(error(&i.span, "expected a destination binding"));
                };
                slots.insert(
                    name.clone(),
                    CfgSlot::new(world, &f.values[value], &pattern.span, false)?,
                );
            }
            Op::Call { callee, args, .. } => {
                if let Some(target) = world.functions.get(callee) {
                    for (arg, param) in args.iter().zip(&target.params) {
                        if world.contracts.out_param(callee, &param.name) {
                            if crate::seq::is_slice_type(&param.ty) {
                                source_writes.insert(arg.value);
                                continue;
                            }
                            if source_writes.contains(&arg.value) {
                                continue;
                            }
                            if arg.place.is_none() {
                                return Err(error(&i.span, "out requires a destination place"));
                            }
                            let selected =
                                world.contracts.signatures[callee].selected.get(&param.name);
                            destinations.insert(arg.value, selected);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    // Only the resolved argument's address can be taken, never its contents.
    for i in instructions() {
        if matches!(i.op, Op::Read { .. })
            && (destinations.contains_key(&i.dest) || source_writes.contains(&i.dest))
                != world.contracts.out_argument(&i.span)
        {
            return Err(error(&i.span, "out marker must match an out parameter"));
        }
    }
    let complete = |state: &State| {
        for (name, slot) in &slots {
            if slot.parameter && !state[name].is_complete(&slot.schema) {
                return Err(error(
                    &slot.span,
                    format!("UninitializedOutSlotAtReturn: '{name}' is not fully initialized"),
                ));
            }
        }
        Ok(())
    };
    let initial: State = slots
        .keys()
        .map(|n| (n.clone(), OutInitTree::new()))
        .collect();
    let start = (0, Counters::new());
    let mut inputs = BTreeMap::from([(start.clone(), initial)]);
    let mut work = VecDeque::from([start]);
    let mut budget = MAX_CFG_NODES;
    while let Some(key) = work.pop_front() {
        let mut state = inputs[&key].clone();
        let (index, mut counters) = key;
        let mut indices = Indices::default();
        let block = &f.blocks[index];
        let mut returns = true;
        for i in &block.instructions {
            indices.observe(i.dest, &i.op, &mut counters);
            if super::contracts::checkpoint(world, i) {
                for (name, slot) in &slots {
                    state[name].check_unwind_safety(&slot.schema).map_err(|_| {
                        error(
                            &i.span,
                            format!("unwind with live linear out field in '{name}'"),
                        )
                    })?;
                }
            }
            match &i.op {
                Op::Bind { pattern, value } if storage.contains(value) => {
                    if let PatternKind::Bind(name) = &pattern.kind {
                        state.insert(name.clone(), OutInitTree::new());
                    }
                }
                Op::Read { root, .. } if !destinations.contains_key(&i.dest) => {
                    if let Some(slot) = slots.get(root)
                        && (slot.parameter || !state[root].is_complete(&slot.schema))
                    {
                        return Err(error(
                            &i.span,
                            format!("cannot read write-only or uninitialized destination '{root}'"),
                        ));
                    }
                }
                Op::Write { place, op, value } => {
                    let mut parts = place.split('.');
                    let root = parts.next().unwrap();
                    if let Some(slot) = slots.get(root)
                        && (slot.parameter || !state[root].is_complete(&slot.schema))
                    {
                        let mut path: Vec<_> = parts.map(str::to_owned).collect();
                        let assignment =
                            if let Some(op) = op.strip_prefix(crate::arrays::WRITE_PREFIX) {
                                let index = pairs
                                    .get(value)
                                    .and_then(|id| indices.values.get(id))
                                    .ok_or_else(|| {
                                        error(&i.span, "out write needs a proven constant index")
                                    })?;
                                path.push(index.to_string());
                                op
                            } else {
                                op
                            };
                        if assignment != "=" {
                            return Err(error(
                                &i.span,
                                "out initialization cannot read the previous value",
                            ));
                        }
                        slot.write(state.get_mut(root).unwrap(), &path, &i.span)?;
                    }
                }
                Op::Call { args, .. } => {
                    for arg in args.iter().filter(|a| destinations.contains_key(&a.value)) {
                        let mut place = arg.place.clone().unwrap();
                        for segment in &mut place.path {
                            if let Some(name) = self::index(segment) {
                                let Some(value) = counters.get(name) else {
                                    return Err(error(
                                        &i.span,
                                        "out argument needs a proven index",
                                    ));
                                };
                                if slots.contains_key(name)
                                    || written.contains(name)
                                    || !f
                                        .locals
                                        .get(name)
                                        .and_then(crate::numeric::IntegerKind::from_type)
                                        .is_some_and(|k| k.bits() <= u64::BITS)
                                {
                                    return Err(error(
                                        &i.span,
                                        "out index must be an immutable integer",
                                    ));
                                }
                                *segment = value.to_string();
                            }
                        }
                        let slot = slots.get(&place.root).ok_or_else(|| {
                            error(&i.span, "out requires fresh storage or an out parameter")
                        })?;
                        let tree = state.get_mut(&place.root).unwrap();
                        let destination = absolute_path(&place.path)
                            .ok_or_else(|| error(&i.span, "out index beyond slice"))?;
                        if let Some(selected) = destinations[&arg.value] {
                            for index in selected {
                                let mut path = destination.to_vec();
                                let index = if let Some(view) = path.last().and_then(|s| slice(s)) {
                                    path.pop();
                                    view.start + index
                                } else {
                                    *index
                                };
                                path.push(index.to_string());
                                slot.write(tree, &path, &i.span)?;
                            }
                        } else {
                            slot.write(tree, &destination, &i.span)?;
                        }
                    }
                }
                Op::Handle { aliases, .. } | Op::Closure { aliases, .. }
                    if aliases.values().any(|n| slots.contains_key(n)) =>
                {
                    return Err(error(
                        &i.span,
                        "out destinations cannot cross a closure or handler boundary",
                    ));
                }
                Op::Exit { .. } => complete(&state)?,
                _ => {}
            }
            if i.ty.name() == "Never" {
                returns = false;
                break;
            }
        }
        if !returns {
            continue;
        }
        if matches!(block.terminator, Terminator::Return(_)) {
            complete(&state)?;
        }
        let mut targets = vec![];
        if let Terminator::Branch { condition, yes, no } = block.terminator
            && let Some(&test) = indices.conditions.get(&condition)
        {
            targets.push(if test { yes } else { no });
        } else {
            block.terminator.for_each_target(|b| targets.push(b));
        }
        for target in targets {
            let cost =
                1 + counters.len() + state.values().map(OutInitTree::node_count).sum::<usize>();
            budget = budget.checked_sub(cost).ok_or_else(|| {
                let span = world
                    .functions
                    .get(&f.name)
                    .map(|f| f.span.clone())
                    .unwrap_or_default();
                error(&span, "out coverage work limit exceeded")
            })?;
            let key = (target, counters.clone());
            let mut next = state.clone();
            if let Some(old) = inputs.get(&key) {
                for (name, tree) in &mut next {
                    let slot = &slots[name];
                    *tree = old[name].join(tree, &slot.schema).map_err(|e| {
                        error(
                            &slot.span,
                            format!("inconsistent initialization of '{name}' ({e:?})"),
                        )
                    })?;
                }
                if old == &next {
                    continue;
                }
            }
            inputs.insert(key.clone(), next);
            work.push_back(key);
        }
    }
    Ok(())
}

pub(super) fn out_parameter(parameter: &Param) -> bool {
    parameter.pass == Pass::Out
        || parameter.projection_passes.contains(&Pass::Out)
        || parameter.ty.name() == PARAM_INDEX_SELECTOR
}

impl Checker<'_> {
    pub(super) fn check_out_dest(&mut self, span: Span) -> Type {
        self.error(
            DESTINATION,
            "expected a direct out parameter or destination argument",
            span,
        );
        Type::Infer
    }
}

pub(super) const UNINIT: &str = "uninit";
pub(super) const OUT_ERROR: &str = DESTINATION;

// The descriptor of an out slice already exists. Its *elements* are
// write-only. An immutable binding identity is a valid cut even when
// the caller supplies its numeric value at run time.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) enum Bound {
    Index(i128),
    Capture(String, Span),
    Length,
}

impl Env {
    fn cut(&self, name: &str) -> Option<Bound> {
        if let Ok(i) = name.parse::<u64>() {
            return Some(Bound::Index(i.into()));
        }
        let b = self.bindings.get(name)?;
        (b.frozen || b.pass == Pass::In).then(|| Bound::Capture(name.to_owned(), b.span.clone()))
    }

    pub(super) fn refine_cuts(&mut self, a: &Expr, op: &str, b: &Expr) {
        if op == "!="
            || !(matches!(&a.kind, ExprKind::Name(_)) || matches!(&b.kind, ExprKind::Name(_)))
        {
            return;
        }
        let operand = |e: &Expr| match &e.kind {
            ExprKind::Name(n) if self.bindings.get(n)?.ty.name() == "u64" => self.cut(n),
            ExprKind::Literal(Literal::Int(n)) if u64::try_from(*n).is_ok() => {
                Some(Bound::Index(*n))
            }
            _ => None,
        };
        let Some((x, y)) = operand(a).zip(operand(b)) else {
            return;
        };
        if matches!(op, "==" | "<" | "<=") {
            self.cuts.push((x.clone(), y.clone()));
        }
        if matches!(op, "==" | ">" | ">=") {
            self.cuts.push((y, x));
        }
    }

    fn ordered(&self, start: &Bound, end: &Bound) -> bool {
        start == end
            || matches!((start, end), (Bound::Index(i),Bound::Index(j)) if i <= j)
            || self.cuts.iter().any(|(a, b)| a == start && b == end)
    }

    pub(super) fn cut_before(&self, start: &str, end: &str) -> bool {
        self.cut(start)
            .zip(self.cut(end))
            .is_some_and(|(a, b)| self.ordered(&a, &b))
    }
}

fn bound(e: &Expr, root: &str, env: &Env) -> Option<Bound> {
    match &e.kind {
        ExprKind::Literal(Literal::Int(n)) => Some(Bound::Index(*n)),
        ExprKind::Name(n) => env.cut(n),
        ExprKind::Call { callee, args, .. }
            if args.is_empty()
                && matches!(&callee.kind,ExprKind::Field(base,m)
            if m=="len" && matches!(&base.kind,ExprKind::Name(n) if n==root)) =>
        {
            Some(Bound::Length)
        }
        _ => None,
    }
}

/// An argument can return before the call, and the call itself can abort.
/// Only its normal continuation owns the newly initialized destinations.
pub(super) struct Initialized<'a> {
    pub(super) intervals: Vec<&'a Expr>,
    pub(super) places: Vec<(Place, Span)>,
}

impl Initialized<'_> {
    pub(super) fn commit(self, checker: &mut Checker<'_>, env: &mut Env) {
        for interval in self.intervals {
            checker.init_interval(env, interval);
        }
        for (destination, site) in self.places {
            checker.init_out(env, &destination, &site);
        }
    }
}

/// Branches share the fixed field layout, but fork initialization state.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(super) struct Slot {
    schema: Rc<FieldSchema>,
    tree: OutInitTree,
    pub(super) local: bool,
    interval: Option<(Bound, Bound)>,
}

impl Slot {
    pub(super) fn complete(&self) -> bool {
        self.tree.is_complete(&self.schema)
    }
    pub(super) fn join(&self, other: &Self) -> Option<Self> {
        if self.interval != other.interval {
            return None;
        }
        Some(Self {
            interval: self.interval.clone(),
            schema: self.schema.clone(),
            local: self.local,
            tree: self.tree.join(&other.tree, &self.schema).ok()?,
        })
    }
}

impl Checker<'_> {
    fn out_schema(&self, ty: &Type, depth: usize, remaining: &mut usize) -> Option<FieldSchema> {
        if depth > Limits::default().max_depth {
            return None;
        }
        *remaining = remaining.checked_sub(1)?;
        let fields = self
            .world
            .adts
            .get(ty.name())
            .filter(|a| !a.is_enum)
            .and_then(|a| a.variants.first())
            .map(|v| &v.fields);
        let Some(fields) = fields.filter(|fs| !fs.is_empty()) else {
            return Some(FieldSchema::Leaf {
                mode: self.mode(ty),
            });
        };
        let mut result = BTreeMap::new();
        for (i, field) in fields.iter().enumerate() {
            let child = self.world.field(ty, std::slice::from_ref(&field.name))?;
            let id = FieldId(u16::try_from(i).ok()?);
            result.insert(id, self.out_schema(&child, depth + 1, remaining)?);
        }
        Some(FieldSchema::Struct(result))
    }

    pub(super) fn out_slot(&mut self, p: &Param) -> Option<Box<Slot>> {
        if !self.world.contracts.out_param(&self.current, &p.name) || matches!(p.ty, Type::Tuple(_))
        {
            return None;
        }
        self.destination_slot(&p.ty, p.span.clone(), false)
    }

    pub(super) fn destination_slot(
        &mut self,
        ty: &Type,
        span: Span,
        local: bool,
    ) -> Option<Box<Slot>> {
        if local && crate::seq::is_slice_type(ty) {
            self.error(OUT_ERROR, "a slice destination needs backing storage", span);
            return None;
        }
        let mut remaining = Limits::default().max_nodes;
        let Some(schema) = self.out_schema(ty, 0, &mut remaining) else {
            self.error(
                OUT_ERROR,
                "out destination exceeds field layout limits",
                span,
            );
            return None;
        };
        Some(Box::new(Slot {
            schema: Rc::new(schema),
            tree: OutInitTree::new(),
            interval: None,
            local,
        }))
    }

    fn out_path(&self, mut ty: Type, place: &Place) -> Option<Vec<FieldId>> {
        let mut ids = Vec::with_capacity(place.path.len());
        for name in &place.path {
            let adt = self.world.adts.get(ty.name())?;
            let index = adt
                .variants
                .first()?
                .fields
                .iter()
                .position(|f| f.name == *name)?;
            ids.push(FieldId(u16::try_from(index).ok()?));
            ty = self.world.field(&ty, std::slice::from_ref(name))?;
        }
        Some(ids)
    }

    pub(super) fn initialized_field(&self, slot: &Slot, ty: &Type, place: &Place) -> bool {
        if !slot.local || place.path.is_empty() {
            return false;
        }
        let Some(path) = self.out_path(ty.clone(), place) else {
            return false;
        };
        let mut tree = &slot.tree;
        let mut schema = slot.schema.as_ref();
        for id in path {
            if tree.is_complete(schema) {
                return true;
            }
            let (OutInitTree::Fields(values), FieldSchema::Struct(fields)) = (tree, schema) else {
                return false;
            };
            let (Some(next), Some(layout)) = (values.get(&id), fields.get(&id)) else {
                return false;
            };
            tree = next;
            schema = layout;
        }
        tree.is_complete(schema)
    }

    // A split is discharged only when the subcalls together cover [0,len).
    // Evaluate their arguments (and check bounds) before committing them.
    pub(super) fn init_interval(&mut self, env: &mut Env, expr: &Expr) {
        let Some((base, lo, hi)) = crate::seq::interval(expr) else {
            return;
        };
        let Some(p) = Place::from_expr(base) else {
            return;
        };
        if !env
            .bindings
            .get(&p.root)
            .is_some_and(|b| b.slot.is_some() && crate::seq::is_slice_type(&b.ty))
        {
            return;
        }
        let Some((mut start, mut end)) = bound(lo, &p.root, env).zip(bound(hi, &p.root, env))
        else {
            self.error(
                OUT_ERROR,
                "out slice needs stable interval bounds",
                expr.span.clone(),
            );
            return;
        };
        if matches!((&start, &end), (Bound::Index(i), Bound::Index(j)) if i > j) {
            self.error(
                OUT_ERROR,
                "out slice bounds are reversed",
                expr.span.clone(),
            );
            return;
        }
        let slot = env.binding_mut(&p.root).unwrap().slot.as_mut().unwrap();
        if slot.complete() {
            self.error(
                OUT_ERROR,
                "out slice is already initialized",
                expr.span.clone(),
            );
            return;
        }
        if let Some((a, b)) = slot.interval.take() {
            // Out requires exact coverage. A single inequality only proves
            // disjointness and could leave a gap between the two writes.
            let equal = |x: &Bound, y: &Bound| env.ordered(x, y) && env.ordered(y, x);
            if equal(&b, &start) {
                start = a;
            } else if equal(&end, &a) {
                end = b;
            } else {
                self.error(
                    OUT_ERROR,
                    "out slice writes must cover adjacent intervals",
                    expr.span.clone(),
                );
                return;
            }
        }
        if start == Bound::Index(0) && end == Bound::Length {
            self.init_out(env, &p, &expr.span);
        } else {
            env.binding_mut(&p.root)
                .unwrap()
                .slot
                .as_mut()
                .unwrap()
                .interval = Some((start, end));
        }
    }

    /// Only commit the write after evaluating the RHS. An effect during
    /// evaluation still sees the previous initialization state.
    pub(super) fn init_out(&mut self, env: &mut Env, place: &Place, span: &Span) -> bool {
        let Some(binding) = env.bindings.get(&place.root).filter(|b| b.slot.is_some()) else {
            return false;
        };
        if self.dead != 0 {
            return true;
        }
        let Some(path) = self.out_path(binding.ty.clone(), place) else {
            self.error(OUT_ERROR, "invalid out destination field", span.clone());
            return true;
        };
        let slot = env.binding_mut(&place.root).unwrap().slot.as_mut().unwrap();
        if slot.interval.is_some()
            || slot
                .tree
                .initialize_path(&path, &slot.schema, Limits::default())
                .is_err()
        {
            self.error(
                OUT_ERROR,
                format!(
                    "out destination '{}' is already initialized",
                    place.display()
                ),
                span.clone(),
            );
        } else if slot.local && slot.tree.is_complete(&slot.schema) {
            // Completion transfers ownership to the local. A parameter
            // remains write-only until control returns to its caller.
            env.binding_mut(&place.root).unwrap().slot = None;
        }
        true
    }

    pub(super) fn out_return(&mut self, env: &Env, span: &Span) {
        if self.dead != 0 {
            return;
        }
        for (name, b) in env.bindings.iter() {
            if let Some(slot) = &b.slot
                && !slot.tree.is_complete(&slot.schema)
            {
                self.error(
                    OUT_ERROR,
                    format!("out destination '{name}' is not fully initialized at return"),
                    span.clone(),
                );
                self.related(b.span.clone(), "write-only destination declared here");
            }
        }
    }

    // A nominally linear record can consist solely of copy fields. Once
    // it is complete, the record itself also carries a linear obligation.
    fn owns_linear_record(&self, ty: &Type, tree: &OutInitTree, schema: &FieldSchema) -> bool {
        if matches!(tree, OutInitTree::Uninit) {
            return false;
        }
        if (tree.is_complete(schema) || matches!(tree, OutInitTree::MaybeInit))
            && self.mode(ty) == Mode::Linear
        {
            return true;
        }
        let FieldSchema::Struct(fields) = schema else {
            return false;
        };
        let Some(variant) = self
            .world
            .adts
            .get(ty.name())
            .and_then(|a| a.variants.first())
        else {
            return false;
        };
        fields.iter().any(|(id, branch)| {
            let child = match tree {
                OutInitTree::Fields(rows) => match rows.get(id) {
                    Some(child) => child,
                    None => return false,
                },
                _ => tree,
            };
            let field = &variant.fields[usize::from(id.0)];
            self.world
                .field(ty, std::slice::from_ref(&field.name))
                .is_some_and(|inner| self.owns_linear_record(&inner, child, branch))
        })
    }

    pub(super) fn out_unwind(&mut self, env: &Env, span: &Span, catcher: Option<usize>) {
        for (name, b) in env.bindings.iter() {
            if let Some(slot) = &b.slot
                && !catcher.is_some_and(|i| self.handler_frames[i].outer.get(name) == Some(&b.span))
                && (slot.tree.check_unwind_safety(&slot.schema).is_err()
                    || self.owns_linear_record(&b.ty, &slot.tree, &slot.schema))
            {
                // A declared linear owner has its own continuation
                // obligation. A plain product containing linear fields
                // instead fails the destination's unwind-safety proof.
                let code = if self
                    .world
                    .adts
                    .get(b.ty.name())
                    .is_some_and(|adt| adt.mode == Mode::Linear)
                {
                    "E0402"
                } else {
                    OUT_ERROR
                };
                self.error(
                    code,
                    format!("unwinding would discard a linear field of '{name}'"),
                    span.clone(),
                );
            }
        }
    }
}

/// After checking, a destination uses the exclusive place ABI. The caller
/// supplies storage and each assignment lowers to a store into that place.
pub(super) fn lower_destinations(world: &mut World) {
    for f in world.functions.values_mut() {
        for param in &mut f.params {
            if param.pass == Pass::Out {
                param.pass = Pass::Inout;
            }
        }
    }
}
