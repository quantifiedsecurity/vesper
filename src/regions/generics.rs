//! Region parameters with renaming at call sites (design §15.2).
//!
//! `fn f[r: Region](..)` declares a region parameter: the parser puts it in
//! the function's row as the capability `r: Region` (see
//! `vesper_syntax::parser`), so inside `f` it is an ordinary lexical region
//! capability, and a call that passes nothing resolves it by name, as for
//! `eff [r: Region]`. A call may instead pass regions explicitly,
//! `f[a: Region](..)`: the region arguments bind the callee's region
//! capabilities in row order, so `a` is passed for `r`.
//!
//! [`specialize`] compiles those calls before checking by specialization:
//! each distinct renaming of a function's regions becomes a private clone
//! (`f$region$a`) whose signature and body name the caller's regions, and
//! the call names the clone. The checker, every backend and the Lean
//! extraction therefore only see functions whose region labels resolve by
//! name, so no IR or World schema changes. Inside a clone, a call that
//! passed one of the renamed regions implicitly passes the new name
//! explicitly, and a nested `region r { .. }` that shadows a parameter
//! keeps the inner `r`.
//!
//! Rejected (E0799): more region arguments than the callee has region
//! capabilities, two arguments naming the same region, and an argument the
//! callee would capture, because the callee already has a capability or
//! opens a region under that name. A callee with effect-row generics keeps
//! the existing meaning of a labelled row argument and is not specialized.
use crate::ast::*;
use crate::regions::{OPERATIONS, REGION_EFFECT};
use std::collections::{BTreeMap, BTreeSet};

/// Diagnostic code of a malformed call-site region argument.
pub const ARGUMENT_ERROR: &str = "E0799";
/// Infix of a specialized clone's name: `f$region$a.b`.
pub const INSTANCE_INFIX: &str = "$region$";
/// Separator of the region labels in a specialized clone's name.
const INSTANCE_LABEL_SEPARATOR: &str = ".";
/// Most specialized clones one module may need; past it the renamings
/// cannot settle (a region-polymorphic recursion that keeps renaming).
pub const MAX_INSTANCES: usize = 4096;

/// A region renaming, from the callee's label to the caller's.
type Renaming = BTreeMap<String, String>;

/// The region a call's type argument `l: Region` passes, if it is one.
pub fn region_argument(t: &Type) -> Option<&str> {
    let Type::Row(Effects {
        instances,
        tail: None,
    }) = t
    else {
        return None;
    };
    match instances.as_slice() {
        [
            Effect {
                label: Some(label),
                name,
                args,
            },
        ] if name == REGION_EFFECT && args.is_empty() => Some(label),
        _ => None,
    }
}

/// The type argument `label: Region`.
fn region_type_argument(label: &str) -> Type {
    Type::Row(Effects {
        instances: vec![Effect {
            label: Some(label.to_owned()),
            name: REGION_EFFECT.into(),
            args: vec![],
        }],
        tail: None,
    })
}

/// A function's region capabilities in row order, when call sites may
/// pass regions to it.
fn region_labels(f: &Function) -> Option<Vec<String>> {
    let labels: Vec<String> = f
        .effects
        .instances
        .iter()
        .filter(|e| e.name == REGION_EFFECT)
        .filter_map(|e| e.label.clone())
        .collect();
    (!labels.is_empty() && !f.generics.iter().any(|g| g.row)).then_some(labels)
}

/// A module whose region-passing calls name specialized clones.
pub struct Specialized {
    pub module: Module,
    /// Each clone's span range (past the source, because checked Worlds key
    /// expression types by span) and the first source span it came from.
    ranges: Vec<(Span, usize)>,
}

impl Specialized {
    /// Reports diagnostics inside a clone at the source it was cloned from,
    /// once each: a clone repeats the errors of the function it copies.
    pub fn relocate(&self, diagnostics: &mut Vec<Diagnostic>) {
        let source = |span: &mut Span| {
            if let Some((range, lo)) = self
                .ranges
                .iter()
                .find(|(r, _)| r.start <= span.start && span.start <= r.end)
            {
                let len = span.end.saturating_sub(span.start);
                span.start = span.start - range.start + lo;
                span.end = span.start + len;
            }
        };
        for d in diagnostics.iter_mut() {
            source(&mut d.span);
            for label in &mut d.related {
                source(&mut label.span);
            }
        }
        let mut seen = Vec::with_capacity(diagnostics.len());
        diagnostics.retain(|d| {
            let fresh = !seen.contains(d);
            if fresh {
                seen.push(d.clone());
            }
            fresh
        });
    }
}

/// Moves `item`'s spans to start at `start`: its range and source start.
/// A handler's capability is named by its span, so the capabilities of the
/// handlers inside the clone that types name (the optimizer writes inferred
/// `let` annotations back into the source) move with them.
fn relocate(item: &mut Item, start: usize) -> (Span, usize) {
    let mut lo = usize::MAX;
    let mut hi = 0;
    item.visit_spans(&mut |span| {
        lo = lo.min(span.start);
        hi = hi.max(span.start).max(span.end);
    });
    let lo = lo.min(hi);
    item.visit_spans(&mut |span| {
        let len = span.end.saturating_sub(span.start);
        span.start = start + (span.start - lo);
        span.end = span.start + len;
    });
    if let Item::Function(f) = item {
        map_labels(f, &mut |label| {
            if let Some(s) = crate::check::handler_capability_start(label)
                && (lo..=hi).contains(&s)
            {
                let at = start + (s - lo);
                *label = crate::check::handler_capability(&(at..at));
            }
        });
    }
    (start..start + (hi - lo), lo)
}

/// Calls `g` on every capability label and row tail of every type in `f`.
fn map_labels(f: &mut Function, g: &mut dyn FnMut(&mut String)) {
    for p in &mut f.params {
        type_labels(&mut p.ty, g);
    }
    type_labels(&mut f.result, g);
    row_labels(&mut f.effects, g);
    let Some(body) = &mut f.body else {
        return;
    };
    crate::parser::walk_exprs(body, &mut |e| match &mut e.kind {
        ExprKind::Block { statements, .. } => {
            for s in statements {
                if let Statement::Let { ty, .. } = s {
                    type_labels(ty, g);
                }
            }
        }
        ExprKind::Closure {
            params,
            result,
            effects,
            ..
        } => {
            params.iter_mut().for_each(|p| type_labels(&mut p.ty, g));
            type_labels(result, g);
            row_labels(effects, g);
        }
        ExprKind::Call { types, .. } => types.iter_mut().for_each(|t| type_labels(t, g)),
        ExprKind::Handle { effect, .. } => {
            effect.args.iter_mut().for_each(|t| type_labels(t, g));
        }
        _ => {}
    });
}

fn type_labels(t: &mut Type, g: &mut dyn FnMut(&mut String)) {
    match t {
        Type::Named(_, args) | Type::Tuple(args) => args.iter_mut().for_each(|a| type_labels(a, g)),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            params.iter_mut().for_each(|(_, p)| type_labels(p, g));
            type_labels(result, g);
            row_labels(effects, g);
        }
        Type::Row(effects) => row_labels(effects, g),
        Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => {}
    }
}

fn row_labels(effects: &mut Effects, g: &mut dyn FnMut(&mut String)) {
    for e in &mut effects.instances {
        if let Some(label) = &mut e.label {
            g(label);
        }
        e.args.iter_mut().for_each(|a| type_labels(a, g));
    }
    if let Some(tail) = &mut effects.tail {
        g(tail);
    }
}

/// The end of the module's spans.
fn span_end_of_items(items: &[Item]) -> usize {
    let mut hi = 0;
    for item in items {
        item.clone()
            .visit_spans(&mut |span| hi = hi.max(span.start).max(span.end));
    }
    hi
}

/// Specializes every call that passes regions explicitly. `Ok(None)` when
/// no call does; the diagnostics of every rejected call otherwise.
pub fn specialize(module: &Module) -> Result<Option<Specialized>, Vec<Diagnostic>> {
    let regional: BTreeMap<String, (Function, Vec<String>)> = module
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Function(f) => region_labels(f).map(|l| (f.name.clone(), ((**f).clone(), l))),
            _ => None,
        })
        .collect();
    if regional.is_empty() || !passes_regions(module, &regional) {
        return Ok(None);
    }
    let mut s = Specializer {
        regional: &regional,
        instances: BTreeMap::new(),
        queue: Vec::new(),
        errors: Vec::new(),
    };
    let mut out = module.clone();
    for item in &mut out.items {
        for f in item_functions(item) {
            if let Some(body) = &mut f.body {
                s.calls(body);
            }
        }
    }
    let mut clones = Vec::new();
    while let Some((name, origin, renaming, site)) = s.queue.pop() {
        if s.instances.len() > MAX_INSTANCES {
            s.errors.push(Diagnostic::new(
                ARGUMENT_ERROR,
                format!("region arguments specialize more than {MAX_INSTANCES} functions"),
                site,
            ));
            break;
        }
        let Some(mut clone) = s.instantiate(&name, &origin, &renaming, &site) else {
            continue;
        };
        if let Some(body) = &mut clone.body {
            s.calls(body);
        }
        for bound in module.trait_bounds.iter().filter(|b| b.owner == origin) {
            let mut bound = bound.clone();
            bound.owner = name.clone();
            out.trait_bounds.push(bound);
        }
        clones.push(Item::Function(Box::new(clone)));
    }
    if !s.errors.is_empty() {
        return Err(s.errors);
    }
    Ok(Some(with_clones(out, clones)))
}

/// Allocate disjoint type-map keys for specialized bodies, retaining the
/// source coordinates for diagnostics from each instance.
pub(crate) fn with_clones(mut out: Module, clones: Vec<Item>) -> Specialized {
    let mut next = span_end_of_items(&out.items).max(span_end_of_items(&clones)) + 1;
    let mut ranges = Vec::with_capacity(clones.len());
    for mut clone in clones {
        let (range, lo) = relocate(&mut clone, next);
        next = range.end + 1;
        ranges.push((range, lo));
        out.items.push(clone);
    }
    Specialized {
        module: out,
        ranges,
    }
}

/// The functions an item declares, with bodies to rewrite.
pub(crate) fn item_functions(item: &mut Item) -> Vec<&mut Function> {
    match item {
        Item::Function(f) => vec![&mut **f],
        Item::Impl { methods, .. } => methods.iter_mut().collect(),
        _ => vec![],
    }
}

/// Whether some call passes a region to a function that takes them.
fn passes_regions(module: &Module, regional: &BTreeMap<String, (Function, Vec<String>)>) -> bool {
    let mut found = false;
    let mut visit = |e: &Expr| {
        if let ExprKind::Call { callee, types, .. } = &e.kind
            && let ExprKind::Name(name) = &callee.kind
            && regional.contains_key(name)
            && types.iter().any(|t| region_argument(t).is_some())
        {
            found = true;
        }
    };
    for item in &module.items {
        let bodies: Vec<&Expr> = match item {
            Item::Function(f) => f.body.iter().collect(),
            Item::Impl { methods, .. } => methods.iter().filter_map(|m| m.body.as_ref()).collect(),
            _ => vec![],
        };
        for body in bodies {
            crate::regions::visit_expr(body, &mut visit);
        }
    }
    found
}

struct Specializer<'a> {
    regional: &'a BTreeMap<String, (Function, Vec<String>)>,
    /// Clone name to the function it specializes.
    instances: BTreeMap<String, String>,
    /// Clones still to build: name, origin, renaming and the first call.
    queue: Vec<(String, String, Renaming, Span)>,
    errors: Vec<Diagnostic>,
}

impl Specializer<'_> {
    /// Rewrites every call in `e` that passes regions to name its clone.
    fn calls(&mut self, e: &mut Expr) {
        let regional = self.regional;
        crate::parser::walk_exprs(e, &mut |e| {
            if let ExprKind::Call { callee, types, .. } = &mut e.kind
                && let ExprKind::Name(name) = &mut callee.kind
                && let Some((_, labels)) = regional.get(name.as_str())
                && types.iter().any(|t| region_argument(t).is_some())
            {
                let arguments: Vec<String> = types
                    .iter()
                    .filter_map(|t| region_argument(t).map(str::to_owned))
                    .collect();
                types.retain(|t| region_argument(t).is_none());
                *name = self.callee(name, labels, &arguments, &e.span);
            }
        });
    }

    /// The function a call passing `arguments` names: the callee itself
    /// when they rename nothing, else its clone for the renaming.
    fn callee(
        &mut self,
        name: &str,
        labels: &[String],
        arguments: &[String],
        span: &Span,
    ) -> String {
        if arguments.len() > labels.len() {
            self.errors.push(
                Diagnostic::new(
                    ARGUMENT_ERROR,
                    format!(
                        "'{name}' takes {} region argument{}, found {}",
                        labels.len(),
                        if labels.len() == 1 { "" } else { "s" },
                        arguments.len()
                    ),
                    span.clone(),
                )
                .with_help("region arguments bind the callee's region capabilities in row order"),
            );
            return name.to_owned();
        }
        let mut seen = BTreeSet::new();
        if let Some(repeated) = arguments.iter().find(|a| !seen.insert(a.as_str())) {
            self.errors.push(Diagnostic::new(
                ARGUMENT_ERROR,
                format!("region '{repeated}' is passed for two region parameters of '{name}'"),
                span.clone(),
            ));
            return name.to_owned();
        }
        let renaming: Renaming = labels
            .iter()
            .zip(arguments)
            .filter(|(from, to)| from != to)
            .map(|(from, to)| (from.clone(), to.clone()))
            .collect();
        if renaming.is_empty() {
            return name.to_owned();
        }
        let renamed: Vec<&str> = labels
            .iter()
            .map(|l| renaming.get(l).unwrap_or(l).as_str())
            .collect();
        let instance = format!(
            "{name}{INSTANCE_INFIX}{}",
            renamed.join(INSTANCE_LABEL_SEPARATOR)
        );
        if !self.instances.contains_key(&instance) {
            self.instances.insert(instance.clone(), name.to_owned());
            self.queue
                .push((instance.clone(), name.to_owned(), renaming, span.clone()));
        }
        instance
    }

    /// The clone of `origin` whose regions `renaming` renames, or `None`
    /// after reporting a capture.
    fn instantiate(
        &mut self,
        name: &str,
        origin: &str,
        renaming: &Renaming,
        site: &Span,
    ) -> Option<Function> {
        let (function, _) = &self.regional[origin];
        // A label the callee keeps, or a value it binds, under a renamed-to
        // name would capture it: `b.get(..)` reads a value `b` before the
        // region `b`.
        let mut bound: BTreeSet<String> = function
            .effects
            .instances
            .iter()
            .filter_map(|e| e.label.clone())
            .filter(|l| !renaming.contains_key(l))
            .collect();
        bound.extend(value_binders(function));
        if let Some(captured) = renaming.values().find(|to| bound.contains(*to)) {
            self.errors.push(capture(origin, captured, site));
            return None;
        }
        let mut clone = function.clone();
        clone.name = name.to_owned();
        for p in &mut clone.params {
            rename_type(&mut p.ty, renaming);
        }
        rename_type(&mut clone.result, renaming);
        rename_row(&mut clone.effects, renaming);
        let mut renamer = Renamer {
            regional: self.regional,
            captured: None,
        };
        if let Some(body) = &mut clone.body {
            renamer.expr(body, renaming);
        }
        if let Some(captured) = renamer.captured {
            self.errors.push(capture(origin, &captured, site));
            return None;
        }
        // The origin's own capabilities, which inferred annotations name,
        // are the clone's.
        let own: Renaming = (0..function.effects.instances.len())
            .map(|i| {
                (
                    crate::check::function_capability(origin, i),
                    crate::check::function_capability(name, i),
                )
            })
            .collect();
        map_labels(&mut clone, &mut |label| {
            if let Some(to) = own.get(label) {
                label.clone_from(to);
            }
        });
        Some(clone)
    }
}

fn capture(origin: &str, captured: &str, site: &Span) -> Diagnostic {
    Diagnostic::new(
        ARGUMENT_ERROR,
        format!("region argument '{captured}' would be captured by '{origin}', which binds a region or value of that name"),
        site.clone(),
    )
    .with_help("rename the region at the call site or the binding inside the callee")
}

/// Every value name a function binds: parameters and pattern bindings.
fn value_binders(f: &Function) -> BTreeSet<String> {
    let mut out: BTreeSet<String> = f.params.iter().map(|p| p.name.clone()).collect();
    let Some(body) = &f.body else {
        return out;
    };
    let binds = crate::regions::pattern_binds;
    crate::regions::visit_expr(body, &mut |e| match &e.kind {
        ExprKind::Block { statements, .. } => {
            for s in statements {
                if let Statement::Let { pat, .. } = s {
                    out.extend(binds(pat));
                }
            }
        }
        ExprKind::Match { arms, .. } => arms.iter().for_each(|(p, _)| out.extend(binds(p))),
        ExprKind::For { pat, .. } => out.extend(binds(pat)),
        ExprKind::Closure { params, .. } => out.extend(params.iter().map(|p| p.name.clone())),
        ExprKind::Handle {
            state, ret, ops, ..
        } => {
            if let Some((p, _)) = state {
                out.extend(binds(p));
            }
            for clause in std::iter::once(&**ret).chain(ops) {
                clause.pats.iter().for_each(|p| out.extend(binds(p)));
            }
        }
        _ => {}
    });
    out
}

fn rename_type(t: &mut Type, renaming: &Renaming) {
    match t {
        Type::Named(_, args) | Type::Tuple(args) => {
            args.iter_mut().for_each(|a| rename_type(a, renaming));
        }
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            params
                .iter_mut()
                .for_each(|(_, p)| rename_type(p, renaming));
            rename_type(result, renaming);
            rename_row(effects, renaming);
        }
        Type::Row(effects) => rename_row(effects, renaming),
        Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => {}
    }
}

fn rename_row(effects: &mut Effects, renaming: &Renaming) {
    for e in &mut effects.instances {
        if let Some(label) = &mut e.label
            && let Some(to) = renaming.get(label)
        {
            label.clone_from(to);
        }
        e.args.iter_mut().for_each(|a| rename_type(a, renaming));
    }
    // `RegionBox[r, T]` spells its region as a row tail.
    if let Some(tail) = &mut effects.tail
        && let Some(to) = renaming.get(tail)
    {
        tail.clone_from(to);
    }
}

/// Renames region labels in a clone's body under lexical shadowing.
struct Renamer<'a> {
    regional: &'a BTreeMap<String, (Function, Vec<String>)>,
    /// A renamed-to label the body binds itself.
    captured: Option<String>,
}

impl Renamer<'_> {
    fn expr(&mut self, e: &mut Expr, renaming: &Renaming) {
        if renaming.is_empty() {
            return;
        }
        match &mut e.kind {
            ExprKind::Literal(_) | ExprKind::Name(_) | ExprKind::Continue => {}
            ExprKind::Tuple(es) => es.iter_mut().for_each(|e| self.expr(e, renaming)),
            ExprKind::Struct { fields, .. } => {
                fields.iter_mut().for_each(|(_, e)| self.expr(e, renaming));
            }
            ExprKind::Block { statements, tail } => {
                for s in statements {
                    match s {
                        Statement::Let { ty, value, .. } => {
                            rename_type(ty, renaming);
                            self.expr(value, renaming);
                        }
                        Statement::Expr(value) => self.expr(value, renaming),
                    }
                }
                if let Some(t) = tail {
                    self.expr(t, renaming);
                }
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => {
                self.call(callee, types, renaming);
                for a in args {
                    self.expr(&mut a.expr, renaming);
                }
            }
            ExprKind::Field(b, _) | ExprKind::Try(b) | ExprKind::Unary(_, b) => {
                self.expr(b, renaming);
            }
            ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
                self.expr(a, renaming);
                self.expr(b, renaming);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition, renaming);
                self.expr(then, renaming);
                if let Some(o) = otherwise {
                    self.expr(o, renaming);
                }
            }
            ExprKind::Match { value, arms } => {
                self.expr(value, renaming);
                arms.iter_mut().for_each(|(_, a)| self.expr(a, renaming));
            }
            ExprKind::Closure {
                params,
                result,
                effects,
                body,
                ..
            } => {
                params
                    .iter_mut()
                    .for_each(|p| rename_type(&mut p.ty, renaming));
                rename_type(result, renaming);
                rename_row(effects, renaming);
                self.expr(body, renaming);
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                effect
                    .args
                    .iter_mut()
                    .for_each(|a| rename_type(a, renaming));
                if let Some((_, s)) = state {
                    self.expr(s, renaming);
                }
                // A handler binds its label in its body and clauses: a
                // renamed label it binds is shadowed there, and one the
                // renaming targets would be captured.
                let mut inner = renaming.clone();
                if let Some(label) = &effect.label {
                    inner.remove(label);
                    if renaming.values().any(|to| to == label) && self.captured.is_none() {
                        self.captured = Some(label.clone());
                    }
                }
                self.expr(body, &inner);
                self.expr(&mut ret.body, &inner);
                ops.iter_mut()
                    .for_each(|op| self.expr(&mut op.body, &inner));
            }
            k @ (ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Return(_)) => {
                for c in k.control_children_mut().into_iter().flatten() {
                    self.expr(c, renaming);
                }
            }
        }
    }

    /// A call's callee and type arguments: a region operation's receiver,
    /// and the regions a call to a region function passes.
    fn call(&mut self, callee: &mut Expr, types: &mut Vec<Type>, renaming: &Renaming) {
        match &mut callee.kind {
            ExprKind::Field(receiver, op) if OPERATIONS.contains(&op.as_str()) => {
                if let ExprKind::Name(label) = &mut receiver.kind
                    && let Some(to) = renaming.get(label)
                {
                    label.clone_from(to);
                } else {
                    self.expr(receiver, renaming);
                }
            }
            ExprKind::Name(name) => {
                // Explicit arguments bind a prefix. Complete any implicit
                // suffix through the last renamed position before applying
                // the substitution once (including permutations).
                if let Some((_, labels)) = self.regional.get(name.as_str())
                    && let Some(last) = labels.iter().rposition(|l| renaming.contains_key(l))
                {
                    let supplied = types.iter().filter_map(region_argument).count();
                    types.extend(
                        labels[..=last]
                            .iter()
                            .skip(supplied)
                            .map(|l| region_type_argument(l)),
                    );
                }
            }
            _ => self.expr(callee, renaming),
        }
        types.iter_mut().for_each(|t| rename_type(t, renaming));
    }
}
