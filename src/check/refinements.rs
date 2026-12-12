use super::{
    Binding, Checker, IntRange, World,
    bitwuzla::{Names, Query, Sort, Term, binary, predicate, unary},
    contracts::{Predicate, Signature, site},
    out_dest::{Counters, Indices},
};
use crate::{
    ast::{
        Diagnostic, ENSURES_TYPE, Expr, ExprKind, Literal, PATTERN_REFINEMENT_TYPE, Pass,
        PatternKind, STRONG_UPDATE_TYPE, SUBSET_REFINEMENT_TYPE, Span, TraitBoundSyntax, Type,
        WHERE_PREDICATE,
    },
    ir::{Argument, FunctionIr, Instruction, Op, Terminator, ValueId},
    numeric::{self, Conversion, IntegerKind},
};
use std::collections::BTreeMap;

const MAX_BLOCK_VISITS: usize = 1024;
const MAX_PROOFS: usize = 128;

// Also supply simple, unconditional consequences to the existing overflow
// checker. Never carry the previous mutation's range into a post-state.
pub(super) fn seed(binding: &mut Binding, pred: &Predicate) {
    fn visit(e: &Expr, pred: &Predicate, lo: &mut i128, hi: &mut i128, nonzero: &mut bool) {
        let ExprKind::Binary(op, l, r) = &e.kind else {
            return;
        };
        if op == "&&" {
            visit(l, pred, lo, hi, nonzero);
            visit(r, pred, lo, hi, nonzero);
        } else if matches!(&l.kind, ExprKind::Name(n) if n == &pred.binder)
            && let ExprKind::Literal(Literal::Int(n)) = r.kind
            && IntegerKind::from_type(&pred.base).is_some_and(|kind| kind.fits(n))
        {
            match op.as_str() {
                "==" => {
                    *lo = (*lo).max(n);
                    *hi = (*hi).min(n);
                }
                "!=" if n == 0 => *nonzero = true,
                "<" => *hi = (*hi).min(n.saturating_sub(1)),
                "<=" => *hi = (*hi).min(n),
                ">" => *lo = (*lo).max(n.saturating_add(1)),
                ">=" => *lo = (*lo).max(n),
                _ => {}
            }
        }
    }
    let Some(kind) = IntegerKind::from_type(&pred.base) else {
        return;
    };
    if kind == IntegerKind::U128 {
        return;
    }
    let (mut lo, mut hi, mut nonzero) = (kind.min(), kind.max(), false);
    visit(&pred.expr, pred, &mut lo, &mut hi, &mut nonzero);
    if lo <= hi {
        binding.range = Some(IntRange {
            lo,
            hi,
            at: binding.mutation,
            looped: false,
        });
        binding.integer = (lo == hi).then_some(lo);
        binding.nonzero = nonzero || lo > 0 || hi < 0;
    }
}

fn sort(ty: &Type) -> Option<Sort> {
    if ty.name() == "bool" {
        Some(Sort::Bool)
    } else {
        IntegerKind::from_type(ty).map(Sort::Bits)
    }
}

#[derive(Clone, Default)]
struct Path {
    query: Query,
    counters: Counters,
    places: Names,
    values: BTreeMap<ValueId, Term>,
}

// The symbolic heap uses the same exclusive root and projection paths as
// loan checking. Values are immutable snapshots. Replacing one field leaves
// sibling terms and every copy made before the write intact.
impl Path {
    fn unpack(&mut self, pattern: &crate::ast::Pattern, value: Option<&Term>) {
        match &pattern.kind {
            PatternKind::Bind(name) => self.update(name, &[], value.cloned()),
            PatternKind::Constructor { fields, .. } => {
                for (name, field) in fields {
                    self.unpack(field, value.and_then(|t| t.fields.get(name)));
                }
            }
            PatternKind::Tuple(fields) => {
                for (i, field) in fields.iter().enumerate() {
                    self.unpack(field, value.and_then(|t| t.fields.get(&i.to_string())));
                }
            }
            _ => {}
        }
    }

    fn update(&mut self, root: &str, fields: &[String], value: Option<Term>) {
        // Never leave a partial product in the heap. Its field count is
        // also the bounds used by array reads on the normal successor.
        let Some(value) = value else {
            self.places.remove(root);
            return;
        };
        let resolved;
        let fields = if fields.iter().any(|s| crate::check::out_index(s).is_some()) {
            resolved = fields
                .iter()
                .map(|s| {
                    crate::check::out_index(s)
                        .and_then(|name| self.counters.get(name))
                        .map_or_else(|| s.clone(), |i| i.to_string())
                })
                .collect::<Vec<_>>();
            resolved.as_slice()
        } else {
            fields
        };
        let Some(fields) = super::out_dest::absolute_path(fields) else {
            self.places.remove(root);
            return;
        };
        let mut current = &mut self.places;
        let mut name = root;
        for field in fields.iter() {
            if crate::check::out_index(field).is_some() {
                self.places.remove(root);
                return;
            }
            let Some(parent) = current.get_mut(name) else {
                return;
            };
            if let Some(view) = super::out_dest::bounded_slice(field, parent.fields.len()) {
                if view.len() == value.fields.len() && fields.last() == Some(field) {
                    for (position, index) in view.enumerate() {
                        parent.fields.insert(
                            index.to_string(),
                            value.fields[&position.to_string()].clone(),
                        );
                    }
                } else {
                    self.places.remove(root);
                }
                return;
            }
            current = &mut parent.fields;
            name = field;
        }
        current.insert(name.into(), value);
    }
}

fn fresh_value(world: &World, query: &mut Query, ty: &Type) -> Option<Term> {
    fn build(
        world: &World,
        query: &mut Query,
        ty: &Type,
        depth: usize,
        fuel: &mut usize,
    ) -> Option<Term> {
        let limits = vesper_core::out_tree::Limits::default();
        if depth > limits.max_depth {
            return None;
        }
        *fuel = fuel.checked_sub(1)?;
        if let Some(sort) = sort(ty) {
            return Some(query.fresh(sort));
        }
        if let Some(inner) = crate::fip::box_inner(world, ty) {
            return Some(Term::boxed(build(world, query, inner, depth + 1, fuel)?));
        }
        let mut fields = Names::new();
        if let Type::Tuple(items) = ty {
            for (i, item) in items.iter().enumerate() {
                fields.insert(i.to_string(), build(world, query, item, depth + 1, fuel)?);
            }
        } else {
            let adt = world.adts.get(ty.name())?;
            if adt.is_enum || ty.name() == crate::fip::BOX_TYPE {
                return None;
            }
            for field in &adt.variants.first()?.fields {
                let child = world.field(ty, std::slice::from_ref(&field.name))?;
                fields.insert(
                    field.name.clone(),
                    build(world, query, &child, depth + 1, fuel)?,
                );
            }
        }
        Some(Term::product(fields))
    }
    let mut fuel = vesper_core::out_tree::Limits::default().max_nodes;
    build(world, query, ty, 0, &mut fuel)
}

fn assigned(
    query: &mut Query,
    op: &str,
    old: &Term,
    rhs: &Term,
    guard: Option<&str>,
) -> Result<Term, &'static str> {
    if op == "=" {
        return Ok(rhs.clone());
    }
    let (expr, defined) = binary(op.trim_end_matches('='), old, rhs)?;
    if let Some(condition) = defined {
        if let Some(guard) = guard {
            query.assume(&format!("(=> {guard} {condition})"));
        } else {
            query.assume(&condition);
        }
    }
    Ok(query.bind(expr))
}

struct Proofs<'a> {
    world: &'a World,
    sig: &'a Signature,
    entry: &'a Names,
    remaining: usize,
}

impl Proofs<'_> {
    fn check(
        &mut self,
        path: &Path,
        pred: &Predicate,
        value: Option<&Term>,
        old: &Names,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        let value = value.ok_or_else(|| error(span, "unknown refined value"))?;
        let goal = predicate(pred, value, old).map_err(|msg| error(&pred.expr.span, msg))?;
        self.remaining = self
            .remaining
            .checked_sub(1)
            .ok_or_else(|| error(span, "refinement proof limit exceeded"))?;
        path.query.prove(&goal).map_err(|msg| {
            error(span, msg).with_related(pred.expr.span.clone(), "required refinement")
        })
    }

    fn exit(&mut self, path: &Path, result: ValueId, span: &Span) -> Result<(), Diagnostic> {
        for (name, pred) in &self.sig.post {
            self.check(path, pred, path.places.get(name), self.entry, span)?;
        }
        if let Some(pred) = &self.sig.result {
            self.check(path, pred, path.values.get(&result), self.entry, span)?;
        }
        Ok(())
    }

    fn call(
        &mut self,
        path: &mut Path,
        callee: &str,
        args: &[Argument],
        result: Option<&Term>,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        let sig = self.world.contracts.signatures.get(callee);
        let target = self.world.functions.get(callee);
        // Evaluate every precondition against the same immutable snapshot.
        // Old terms survive in all sibling predicates and branch assumptions.
        let mut old = Names::new();
        if let (Some(target), Some(sig)) = (target, sig) {
            for (p, arg) in target.params.iter().zip(args) {
                if !sig.out.contains(&p.name)
                    && let Some(value) = path.values.get(&arg.value)
                {
                    old.insert(p.name.clone(), value.clone());
                }
            }
            for (name, pre) in &sig.pre {
                self.check(path, pre, old.get(name), &old, span)?;
            }
        }
        for (index, arg) in args
            .iter()
            .enumerate()
            .filter(|(_, a)| a.pass == Pass::Inout)
        {
            let Some(place) = &arg.place else {
                return Err(error(span, "unknown mutable refinement target"));
            };
            let post = target
                .and_then(|f| f.params.get(index))
                .and_then(|p| sig?.post.get(&p.name));
            let new = if let Some(pred) = post {
                let new = fresh_value(self.world, &mut path.query, &pred.base)
                    .ok_or_else(|| error(span, INVALID_SUBSET))?;
                let fact = predicate(pred, &new, &old).map_err(|msg| error(span, msg))?;
                path.query.assume(&fact);
                Some(new)
            } else {
                target
                    .and_then(|f| f.params.get(index))
                    .and_then(|p| fresh_value(self.world, &mut path.query, &p.ty))
            };
            path.update(&place.root, &place.path, new);
        }
        if let Some(pred) = sig.and_then(|s| s.result.as_ref()) {
            let fact = predicate(
                pred,
                result.ok_or_else(|| error(span, "unknown result type"))?,
                &old,
            )
            .map_err(|msg| error(span, msg))?;
            path.query.assume(&fact);
        }
        Ok(())
    }

    fn step(&mut self, path: &mut Path, i: &Instruction) -> Result<(), Diagnostic> {
        let span = &i.span;
        // Keep-writes on unwind. A stationary parameter must already
        // satisfy its invariant at every possible abort, before the
        // normal successor gets any new facts from this instruction.
        if super::contracts::checkpoint(self.world, i) {
            for (name, pred) in &self.sig.post {
                if !self.sig.out.contains(name) && !self.sig.transitions.contains(name) {
                    self.check(path, pred, path.places.get(name), self.entry, span)?;
                    if let Op::Call { args, .. } = &i.op
                        && args.iter().any(|arg| {
                            arg.pass == Pass::Inout
                                && arg.place.as_ref().is_some_and(|p| &p.root == name)
                        })
                    {
                        return Err(error(
                            span,
                            "cannot establish refined inout invariant after an abortable loan",
                        ));
                    }
                }
            }
        }
        let ty = sort(&i.ty);
        let mut term = match &i.op {
            Op::Constant(Literal::Int(n)) if let Some(Sort::Bits(kind)) = ty => {
                Some(Term::literal(kind, *n).map_err(|msg| error(span, msg))?)
            }
            Op::Constant(Literal::WideInt(n)) if ty == Some(Sort::Bits(IntegerKind::U128)) => {
                Some(Term::wide(*n))
            }
            Op::Constant(Literal::Bool(b)) => Some(Term::boolean(b.to_string())),
            Op::Read {
                root, path: fields, ..
            } => path
                .places
                .get(root)
                .and_then(|t| t.project(fields))
                .cloned(),
            Op::Project(value, field) => path
                .values
                .get(value)
                .and_then(|t| t.fields.get(field))
                .cloned(),
            Op::Index(base, index)
                if let (Some(array), Some(index)) =
                    (path.values.get(base), path.values.get(index)) =>
            {
                Some(
                    path.query
                        .read_index(array, index)
                        .map_err(|msg| error(span, msg))?,
                )
            }
            Op::Fip { args, .. }
                if let [arg] = args.as_slice()
                    && crate::fip::box_inner(self.world, &i.ty).is_some() =>
            {
                path.values.get(&arg.value).cloned().map(Term::boxed)
            }
            Op::Data(_, fields)
                if i.ty.name() != crate::fip::BOX_TYPE
                    && self
                        .world
                        .adts
                        .get(i.ty.name())
                        .is_some_and(|adt| !adt.is_enum) =>
            {
                fields
                    .iter()
                    .map(|(name, id)| Some((name.clone(), path.values.get(id)?.clone())))
                    .collect::<Option<Names>>()
                    .map(Term::product)
            }
            Op::Tuple(items) => items
                .iter()
                .enumerate()
                .map(|(n, id)| Some((n.to_string(), path.values.get(id)?.clone())))
                .collect::<Option<Names>>()
                .map(Term::product),
            Op::Binary(op, a, b)
                if let (Some(a), Some(b)) = (path.values.get(a), path.values.get(b)) =>
            {
                let (expr, defined) = binary(op, a, b).map_err(|msg| error(span, msg))?;
                if let Some(condition) = defined {
                    path.query.assume(&condition);
                }
                Some(path.query.bind(expr))
            }
            Op::Unary(op, value)
                if let Some((Conversion::Widen, target)) = numeric::conversion(op)
                    && let Some(v) = path.values.get(value) =>
            {
                Some(
                    path.query
                        .bind(v.widen(target).map_err(|msg| error(span, msg))?),
                )
            }
            Op::Unary(op, value)
                if matches!(op.as_str(), "!" | "~" | "-")
                    && let Some(v) = path.values.get(value) =>
            {
                let (expr, defined) = unary(op, v).map_err(|msg| error(span, msg))?;
                if let Some(condition) = defined {
                    path.query.assume(&condition);
                }
                Some(path.query.bind(expr))
            }
            Op::Bind { pattern, value } if let PatternKind::Bind(name) = &pattern.kind => {
                if let Some(pred) = self.world.contracts.locals.get(&site(&pattern.span)) {
                    self.check(path, pred, path.values.get(value), self.entry, span)?;
                }
                path.update(name, &[], path.values.get(value).cloned());
                None
            }
            Op::Bind { pattern, value } => {
                let source = path.values.get(value).cloned();
                path.unpack(pattern, source.as_ref());
                None
            }
            Op::Write { place, op, value } => {
                let mut parts = place.split('.');
                let root = parts.next().unwrap();
                let fields: Vec<_> = parts.map(str::to_owned).collect();
                let current = path.places.get(root).and_then(|t| t.project(&fields));
                let next = match (current, path.values.get(value)) {
                    (_, Some(rhs)) if op == "=" => Some(rhs.clone()),
                    (Some(array), Some(pair))
                        if let Some(op) = op.strip_prefix(crate::arrays::WRITE_PREFIX) =>
                    {
                        // Array lowering packs the index and RHS in one pair.
                        let [index, rhs] = &pair.fields.values().collect::<Vec<_>>()[..] else {
                            return Err(error(span, "invalid indexed assignment"));
                        };
                        let mut next = array.clone();
                        for (key, guard) in path
                            .query
                            .indices(array, index)
                            .map_err(|msg| error(span, msg))?
                        {
                            let old = &array.fields[&key];
                            let updated = assigned(&mut path.query, op, old, rhs, Some(&guard))
                                .map_err(|msg| error(span, msg))?;
                            let merged = path
                                .query
                                .choose(&guard, &updated, old)
                                .map_err(|msg| error(span, msg))?;
                            next.fields.insert(key, merged);
                        }
                        Some(next)
                    }
                    (Some(old), Some(rhs)) => Some(
                        assigned(&mut path.query, op, old, rhs, None)
                            .map_err(|msg| error(span, msg))?,
                    ),
                    _ => None,
                };
                path.update(root, &fields, next);
                None
            }
            Op::Handle { .. } | Op::Indirect { .. } | Op::Closure { .. } => {
                return Err(error(span, "unsupported control flow in refinement proof"));
            }
            Op::Exit { value, .. } => {
                self.exit(path, *value, span)?;
                None
            }
            _ => None,
        };
        if term.is_none() {
            term = fresh_value(self.world, &mut path.query, &i.ty);
        }
        if let Op::Call { callee, args, .. } = &i.op {
            self.call(path, callee, args, term.as_ref(), span)?;
        }
        if let Some(v) = term {
            path.values.insert(i.dest, v);
        } else {
            path.values.remove(&i.dest);
        }
        path.query.bounded().map_err(|msg| error(span, msg))
    }
}

// Enumerate paths, including block arguments and concrete loop iterations.
// Separate path formulas avoid inventing a common value at joins. Reject
// exhausted work, never widen a proof into an assumption.
pub(super) fn verify(world: &World, f: &FunctionIr) -> Result<(), Diagnostic> {
    let empty = Signature::default();
    let sig = world.contracts.signatures.get(&f.name).unwrap_or(&empty);
    let mut path = Path::default();
    for p in &f.params {
        if let Some(term) = fresh_value(world, &mut path.query, &p.ty) {
            path.places.insert(p.name.clone(), term);
        }
    }
    let mut entry = path.places.clone();
    entry.retain(|name, _| !sig.out.contains(name));
    for (name, pred) in &sig.pre {
        let input = entry
            .get(name)
            .ok_or_else(|| error(&pred.expr.span, INVALID_SUBSET))?;
        let fact = predicate(pred, input, &entry).map_err(|msg| error(&pred.expr.span, msg))?;
        path.query.assume(&fact);
    }
    // A diverging body still needs a well-formed signature.
    for pred in sig.post.values().chain(&sig.result) {
        let placeholder = fresh_value(world, &mut Query::default(), &pred.base)
            .ok_or_else(|| error(&pred.expr.span, INVALID_SUBSET))?;
        predicate(pred, &placeholder, &entry).map_err(|msg| error(&pred.expr.span, msg))?;
    }
    let mut proofs = Proofs {
        world,
        sig,
        entry: &entry,
        remaining: MAX_PROOFS,
    };
    let mut pending = vec![(0, path)];
    let mut visits = MAX_BLOCK_VISITS;
    let span = world
        .functions
        .get(&f.name)
        .map(|f| f.span.clone())
        .unwrap_or_default();
    while let Some((index, mut path)) = pending.pop() {
        visits = visits
            .checked_sub(1)
            .ok_or_else(|| error(&span, "refinement CFG work limit exceeded"))?;
        let block = &f.blocks[index];
        let mut stopped = false;
        let mut indices = Indices::default();
        for i in &block.instructions {
            indices.observe(i.dest, &i.op, &mut path.counters);
            proofs.step(&mut path, i)?;
            if i.ty.name() == "Never" {
                stopped = true;
                break;
            }
        }
        if stopped {
            continue;
        }
        match &block.terminator {
            Terminator::Return(id) => proofs.exit(&path, *id, &span)?,
            Terminator::Jump { block, args } => {
                for (&param, arg) in f.blocks[*block].params.iter().zip(args) {
                    if let Some(term) = path.values.get(arg) {
                        path.values.insert(param, term.clone());
                    } else {
                        path.values.remove(&param);
                    }
                }
                pending.push((*block, path));
            }
            Terminator::Branch { condition, yes, no } => {
                if let Some(&test) = indices.conditions.get(condition) {
                    pending.push((if test { *yes } else { *no }, path));
                    continue;
                }
                let mut left = path.clone();
                if let Some(c) = path.values.get(condition) {
                    left.query.assume(&c.text);
                    path.query.assume(&format!("(not {})", c.text));
                }
                pending.push((*yes, left));
                pending.push((*no, path));
            }
            Terminator::Match { value, arms } => {
                if arms.len() + pending.len() > visits {
                    return Err(error(&span, "refinement CFG work limit exceeded"));
                }
                for (pattern, next) in arms {
                    let mut branch = path.clone();
                    branch.unpack(pattern, path.values.get(value));
                    pending.push((*next, branch));
                }
            }
            Terminator::Unreachable => {}
        }
    }
    Ok(())
}

const REFINEMENT: &str = "E1599";
pub(super) const INVALID_UPDATE: &str =
    "a strong update requires a whole inout parameter, a refinement, and the same storage type";
pub(super) const INVALID_SUBSET: &str =
    "expected an integer or product refinement on a parameter, result or immutable local";

pub(super) fn error(span: &Span, message: impl Into<String>) -> Diagnostic {
    Diagnostic::new(REFINEMENT, message, span.clone())
}

pub(super) fn check_where_predicate(bound: &TraitBoundSyntax) -> Option<Diagnostic> {
    (bound.trait_ref.name == WHERE_PREDICATE).then(|| {
        Diagnostic::new(
            REFINEMENT,
            "where predicates are not supported yet",
            bound.span.clone(),
        )
    })
}

impl Checker<'_> {
    pub(super) fn check_refinements(&mut self, ty: &Type, span: &Span) -> bool {
        let message = match ty.name() {
            STRONG_UPDATE_TYPE => INVALID_UPDATE,
            ENSURES_TYPE => "ensures clauses are not supported yet",
            SUBSET_REFINEMENT_TYPE => INVALID_SUBSET,
            PATTERN_REFINEMENT_TYPE => "refinement types are not supported yet",
            _ => return false,
        };
        self.error(REFINEMENT, message, span.clone());
        true
    }
}
