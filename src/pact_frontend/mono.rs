//! Bounded generics by monomorphization (port wave P0, lane 5; F7a).
//!
//! A function, inherent method or conformance with trait bounds
//! (`fn max[T: Ord]`, `impl[K: Ord, V] Tree[K, V]`, `impl[T] Ord for
//! Pair[T] where T: Ord`) is checked once, generically. In the first pass a
//! call on a bounded parameter (`a.cmp(b)` with `a: T`) is discharged by the
//! bound's Pact assumption and becomes an ordinary call of the bound's
//! *stub*: a private generic function `bound$Trait$method[$Self, ...]` with
//! the trait method's signature. The checker therefore types bounded bodies
//! with the ordinary generic rules and records each call's type arguments.
//!
//! After the second rewrite, [`Elaborator::monomorphize`]:
//!
//! 1. checks every call of a bounded function: each bound, instantiated with
//!    the call's type arguments, must be provable at the call (under the
//!    caller's own bounds); a missing conformance is E0608 at the call, an
//!    ambiguous one E0609. Types whose parameters carry bounds are checked
//!    the same way wherever a function mentions them.
//! 2. starting from every unbounded function, instantiates each bounded
//!    callee at its concrete type arguments. The bound's evidence is chosen
//!    at the instance site (so a lexical `use model` there applies) and is
//!    passed down to nested instances that use the same bound. Each
//!    instance is a private clone `f$mono$<types>` whose stub calls name the
//!    selected conformance's generated function (itself instantiated when
//!    that conformance is bounded). Polymorphic recursion that would create
//!    unboundedly many instances is E0615.
//! 3. drops the generic originals and the stubs, so no backend, the Lean
//!    extractor included, ever sees a bounded generic or a dictionary.
//!
//! Every clone gets its own span range (see [`SpanMap`]), because checked
//! Worlds key expression types by span. Diagnostics are mapped back to the
//! source span they were cloned from.
use super::*;

/// Name prefix of bound stubs.
const STUB: &str = "bound$";
/// Instances allowed per package, and nesting depth of one instance chain.
const MAX_INSTANCES: usize = 4096;
const MAX_DEPTH: usize = 64;
/// Type nodes allowed in one instance's type arguments.
const MAX_TYPE_SIZE: usize = 256;

fn type_size(t: &Type) -> usize {
    match t {
        Type::Named(_, args) | Type::Tuple(args) => 1 + args.iter().map(type_size).sum::<usize>(),
        Type::Function { params, result, .. } => {
            1 + params.iter().map(|(_, t)| type_size(t)).sum::<usize>() + type_size(result)
        }
        _ => 1,
    }
}

// ---------------------------------------------------------------------------
// Span ranges

/// Span ranges past the end of the user's source, for builtin declarations,
/// stubs and clones, and the way back to the source span.
pub(super) struct SpanMap {
    regions: RefCell<Vec<Region>>,
    next: RefCell<usize>,
    /// Spans of the bodiless stub declarations.
    stubs: RefCell<BTreeSet<(usize, usize)>>,
}

#[derive(Clone, Copy)]
struct Region {
    start: usize,
    end: usize,
    /// Where `start` came from; `None` for builtin source.
    base: Option<usize>,
}

fn extent(value: &mut impl VisitSpans) -> Span {
    let mut lo = None;
    let mut hi = 0;
    value.visit_spans(&mut |span| {
        lo = Some(lo.map_or(span.start, |previous: usize| previous.min(span.start)));
        hi = hi.max(span.start).max(span.end);
    });
    lo.unwrap_or_default()..hi
}

impl SpanMap {
    pub(super) fn new(module: &Module) -> Self {
        SpanMap {
            regions: RefCell::new(vec![]),
            next: RefCell::new(extent(&mut module.clone()).end + 1),
            stubs: RefCell::new(BTreeSet::new()),
        }
    }

    /// Moves the allocator past every span of `module`. The desugarings that
    /// run between elaboration and instantiation (`for`, `?`, struct updates)
    /// draw fresh spans from the same point the allocator started at, so
    /// without this a clone's range overlaps theirs and the world's span-keyed
    /// types answer for the wrong expression.
    pub(super) fn advance_past(&self, module: &mut Module) {
        let end = extent(module).end + 1;
        let mut next = self.next.borrow_mut();
        *next = (*next).max(end);
    }

    /// Moves `x` into a fresh range; `base` is where its spans came from
    /// (`None`: builtin source).
    fn relocate_value<T: VisitSpans>(&self, mut out: T, builtin: bool) -> T {
        let extent = extent(&mut out);
        let lo = extent.start;
        let start = *self.next.borrow();
        out.visit_spans(&mut |span| {
            span.start = start + (span.start - lo);
            // Recovery can leave an empty or inverted range.
            span.end = start
                .checked_add_signed(span.end as isize - lo as isize)
                .unwrap_or(span.end);
        });
        let end = start + (extent.end - lo);
        self.regions.borrow_mut().push(Region {
            start,
            end,
            base: (!builtin).then_some(lo),
        });
        *self.next.borrow_mut() = end + 1;
        out
    }

    /// `module` with the builtin trait declarations appended (in their own
    /// span range).
    /// `module` with the builtin `items` appended. A derived conformance
    /// keeps the span of the empty impl that asked for it (`owners`), so it
    /// counts as package source; its method bodies stay builtin.
    pub(super) fn with_builtins(
        &self,
        module: &Module,
        items: Vec<Item>,
        owners: &[Option<Span>],
    ) -> Module {
        let mut out = module.clone();
        let mut items = self.relocate_value(items, true);
        for (item, owner) in items.iter_mut().zip(owners) {
            if let (Item::Conformance(c), Some(span)) = (item, owner) {
                c.span = span.clone();
            }
        }
        out.items.extend(items);
        out
    }

    /// Whether `span` lies in builtin source (prelude declarations, stubs
    /// and their clones).
    pub(super) fn is_builtin(&self, span: &Span) -> bool {
        let mut s = span.start;
        loop {
            let Some(r) = self.region(s) else {
                return false;
            };
            match r.base {
                None => return true,
                Some(b) => s = s - r.start + b,
            }
        }
    }

    fn region(&self, s: usize) -> Option<Region> {
        self.regions
            .borrow()
            .iter()
            .find(|r| r.start <= s && s <= r.end)
            .copied()
    }

    /// Maps a span inside a clone back to the source span it was cloned
    /// from (builtin source maps to `0..0`).
    pub(super) fn source_span(&self, span: &Span) -> Span {
        let (mut s, mut e) = (span.start, span.end);
        while let Some(r) = self.region(s) {
            match r.base {
                None => return 0..0,
                Some(b) => {
                    let len = e.saturating_sub(s);
                    s = s - r.start + b;
                    e = s + len;
                }
            }
        }
        s..e
    }

    /// Drops the checker's "requires a body" errors for stub declarations
    /// (stubs only provide signatures and are removed before backends).
    pub(super) fn drop_stub_errors(&self, diagnostics: &mut Vec<Diagnostic>) {
        let stubs = self.stubs.borrow();
        diagnostics.retain(|d| !(d.code == "E0103" && stubs.contains(&(d.span.start, d.span.end))));
    }

    pub(super) fn relocate(&self, diagnostics: &mut [Diagnostic]) {
        for d in diagnostics {
            if self.region(d.span.start).is_some() {
                d.span = self.source_span(&d.span);
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Expression walking

/// Visits every expression of `e` in pre-order, children after the parent
/// (so a visitor may rewrite a node before its children are visited).
pub(crate) fn each_expr(e: &mut Expr, f: &mut dyn FnMut(&mut Expr)) {
    f(e);
    match &mut e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) => {}
        ExprKind::Tuple(es) => es.iter_mut().for_each(|e| each_expr(e, f)),
        ExprKind::Struct { fields, .. } => fields.iter_mut().for_each(|(_, e)| each_expr(e, f)),
        ExprKind::Block { statements, tail } => {
            for s in statements {
                match s {
                    Statement::Let { value, .. } => each_expr(value, f),
                    Statement::Expr(e) => each_expr(e, f),
                }
            }
            if let Some(t) = tail {
                each_expr(t, f);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            each_expr(callee, f);
            for a in args {
                each_expr(&mut a.expr, f);
            }
        }
        ExprKind::Field(b, _) | ExprKind::Try(b) | ExprKind::Unary(_, b) => each_expr(b, f),
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            each_expr(a, f);
            each_expr(b, f);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            each_expr(condition, f);
            each_expr(then, f);
            if let Some(o) = otherwise {
                each_expr(o, f);
            }
        }
        ExprKind::Match { value, arms } => {
            each_expr(value, f);
            for (_, a) in arms {
                each_expr(a, f);
            }
        }
        ExprKind::Closure { body, .. } => each_expr(body, f),
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            if let Some((_, s)) = state {
                each_expr(s, f);
            }
            each_expr(body, f);
            each_expr(&mut ret.body, f);
            for o in ops {
                each_expr(&mut o.body, f);
            }
        }
        ExprKind::Loop(_)
        | ExprKind::For { .. }
        | ExprKind::Range { .. }
        | ExprKind::Break(_)
        | ExprKind::Continue
        | ExprKind::Return(_) => {
            for c in e.kind.control_children_mut().into_iter().flatten() {
                each_expr(c, f);
            }
        }
    }
}

fn each_body_expr(func: &mut Function, f: &mut dyn FnMut(&mut Expr)) {
    if let Some(b) = &mut func.body {
        each_expr(b, f);
    }
}

/// Names referenced by `func` (callees and values).
fn referenced_names(func: &Function) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    let mut func = func.clone();
    each_body_expr(&mut func, &mut |e| {
        if let ExprKind::Name(n) = &e.kind {
            out.insert(n.clone());
        }
    });
    out
}

fn closed(t: &Type) -> bool {
    !has_infer(t) && !matches!(t, Type::IntLiteral(_))
}

/// A vtable's trait arguments are fixed by the boxed or borrowed receiver.
pub(crate) fn specialize_dyn_stub(
    f: &mut Function,
    receiver: &Type,
    world: &World,
    owner: &str,
) -> BTreeMap<String, Type> {
    let trait_ty = crate::dyn_trait::boxed_trait(receiver)
        .or_else(|| world.dyn_objects.params.get(owner)?.get(receiver.name()));
    let Some(Type::Named(tr, args)) = trait_ty else {
        return BTreeMap::new();
    };
    if args.is_empty()
        || f.body.is_some()
        || !f
            .name
            .strip_prefix(&crate::dyn_trait::stub_name(tr, ""))
            .is_some_and(|m| !m.is_empty())
        || f.generics.first().is_none_or(|g| g.name != "$Self")
    {
        return BTreeMap::new();
    }
    let vars: BTreeMap<String, Type> = f.generics[1..]
        .iter()
        .zip(args)
        .map(|(g, a)| (g.name.clone(), a.clone()))
        .collect();
    substitute_function(f, &vars);
    vars
}

fn substitute_function(f: &mut Function, vars: &BTreeMap<String, Type>) {
    walk_function(f, &mut |t| *t = substitute(t, vars));
    f.effects = substitute_effects(&f.effects, vars);
    let mut body_effects = |e: &mut Expr| {
        if let ExprKind::Closure { effects, .. } = &mut e.kind {
            *effects = substitute_effects(effects, vars);
        }
    };
    each_body_expr(f, &mut body_effects);
    f.generics.retain(|g| !vars.contains_key(&g.name));
}

// ---------------------------------------------------------------------------
// Stubs

/// Whether `b` is the bound of a `dyn` parameter's hidden type parameter.
fn is_dyn_bound(b: &Bound) -> bool {
    matches!(&b.ty, Type::Named(n, a) if a.is_empty() && crate::dyn_trait::is_dyn_generic(n))
}

fn stub_name(key: &TraitKey, method: &str) -> String {
    format!("{STUB}{}${method}", key.1)
}

/// One instance: origin, type arguments in generic order (as injective
/// key segments), evidence (a conformance index per bound of the origin).
type InstanceKey = (String, Vec<String>, Vec<usize>);

/// The context a body is instantiated in.
struct Ctx {
    origin: String,
    vars: BTreeMap<String, Type>,
    evidence: Vec<usize>,
    depth: usize,
}

struct Mono<'a> {
    el: &'a Elaborator,
    world: &'a World,
    capability_sources: std::cell::OnceCell<BTreeMap<String, Option<String>>>,
    /// Every checked function of the module by World name (inherent
    /// methods as `Type::m`, with the impl's generics and `self` type).
    funcs: BTreeMap<String, Function>,
    /// Functions instantiated by monomorphization: bounded functions and
    /// generic functions that pass their own parameters to one.
    bounded: BTreeSet<String>,
    instances: BTreeMap<InstanceKey, String>,
    names: BTreeSet<String>,
    clones: Vec<(String, Function)>,
    errors: Vec<Diagnostic>,
    record_rewrites: bool,
    rewrites: Vec<(String, usize, usize, String)>,
    /// The type arguments of each instance, in creation order (recorded
    /// with the rewrites, for the differential probes).
    instance_vars: Vec<(String, Vec<(String, Type)>)>,
}

fn collect_mono_funcs(module: &Module) -> BTreeMap<String, Function> {
    let mut funcs = BTreeMap::new();
    for item in &module.items {
        match item {
            Item::Function(f) => {
                funcs.insert(f.name.clone(), (**f).clone());
            }
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                for m in methods {
                    let mut f = m.clone();
                    f.name = format!("{}::{}", ty.name(), m.name);
                    f.generics.splice(0..0, generics.clone());
                    for p in &mut f.params {
                        if p.name == "self" && p.ty == Type::Infer {
                            p.ty = ty.clone();
                        }
                    }
                    funcs.insert(f.name.clone(), f);
                }
            }
            _ => {}
        }
    }
    funcs
}

#[doc(hidden)]
pub struct MonoAdtInput {
    pub name: String,
    pub generics: Vec<String>,
}

#[doc(hidden)]
pub struct MonoTypeBoundInput {
    pub adt_name: String,
    pub entries: Vec<(usize, String, Vec<Type>)>,
}

#[doc(hidden)]
pub struct MonoCallInput {
    pub span: Span,
    pub callee_idx: usize,
    pub vars: Vec<(String, Type)>,
    pub scopes: Vec<Vec<String>>,
}

#[doc(hidden)]
pub struct MonoBoundInput {
    pub trait_name: String,
    pub ty: Type,
    pub args: Vec<Type>,
}

#[doc(hidden)]
pub struct MonoFuncInput {
    pub name: String,
    pub span: Span,
    pub generics: Vec<Generic>,
    pub scopes: Vec<Vec<String>>,
    pub is_conf_generated: bool,
    pub has_dyn: bool,
    pub all_bounds: Vec<MonoBoundInput>,
    pub bounds: Vec<MonoBoundInput>,
    pub calls: Vec<MonoCallInput>,
    pub fn_val_uses: Vec<(Span, usize)>,
    pub walked_types: Vec<Type>,
}

#[doc(hidden)]
pub struct MonoCheckOutcome {
    pub module: Arc<Module>,
    pub base_world: Arc<World>,
    pub adts: Vec<MonoAdtInput>,
    pub type_bounds: Vec<MonoTypeBoundInput>,
    pub funcs: Vec<MonoFuncInput>,
    pub bounded: Vec<bool>,
    pub errors: Vec<Diagnostic>,
}

#[doc(hidden)]
pub struct MonoPlanOutcome {
    pub check: MonoCheckOutcome,
    pub clones: Vec<(String, String)>,
    pub rewrites: Vec<(String, usize, usize, String)>,
    /// `(instance name, type arguments)` in creation order.
    pub instance_vars: Vec<(String, Vec<(String, Type)>)>,
    pub errors: Vec<Diagnostic>,
}

impl Elaborator {
    /// The static (monomorphized) bounds of `function`: a `dyn`
    /// parameter's bound is discharged by a vtable instead.
    fn bounds_of(&self, function: &str) -> Vec<Bound> {
        self.fe
            .bounds
            .get(function)
            .map(|bs| bs.iter().filter(|b| !is_dyn_bound(b)).cloned().collect())
            .unwrap_or_default()
    }

    /// Whether a call of `function` takes a `dyn` parameter.
    fn dyn_params_of(&self, function: &str) -> Option<&BTreeMap<String, Type>> {
        self.dyn_params.get(function)
    }

    /// The stub a call of `method` on a parameter bounded by `key` names.
    pub(super) fn bound_stub(
        &self,
        key: &TraitKey,
        method: &str,
        span: &Span,
    ) -> Result<String, Diagnostic> {
        let t = &self.fe.traits[key].decl;
        let Some(m) = t.methods.iter().find(|m| m.name == method) else {
            return Err(d(
                "E0608",
                format!("trait '{}' has no method '{method}'", key.1),
                span,
            ));
        };
        let mut probe = m.clone();
        let mut projection = false;
        walk_function(&mut probe, &mut |t| projection |= contains_projection(t));
        if projection {
            return Err(d(
                "E0607",
                format!(
                    "'{}::{method}' mentions an associated type; calling it on a bounded type parameter is not supported yet",
                    key.1
                ),
                span,
            ));
        }
        Ok(stub_name(key, method))
    }

    /// Stub declarations for every method of every local trait named by a
    /// bound (only their signatures matter: they never reach a World).
    pub(super) fn stubs(&self) -> Vec<Function> {
        let keys: BTreeSet<&TraitKey> = self
            .fe
            .bounds
            .values()
            .flatten()
            .filter(|b| !is_dyn_bound(b))
            .map(|b| &b.key)
            .filter(|k| k.0 == self.fe.identity)
            .collect();
        self.stub_declarations(keys, stub_name)
    }

    /// Vtable stub declarations for every trait a `dyn` parameter names
    /// ([`crate::dyn_trait`]): they stay bodiless in the World, and native
    /// code calls them through the object's vtable.
    pub(super) fn dyn_stubs(&self) -> Vec<Function> {
        let keys: BTreeSet<&TraitKey> = self
            .fe
            .bounds
            .values()
            .flatten()
            .filter(|b| is_dyn_bound(b))
            .map(|b| &b.key)
            .chain(
                self.fe
                    .traits
                    .keys()
                    .filter(|k| self.dyn_boxed.contains(&k.1)),
            )
            .filter(|k| k.0 == self.fe.identity)
            .collect();
        self.stub_declarations(keys, |key, method| {
            crate::dyn_trait::stub_name(&key.1, method)
        })
    }

    fn stub_declarations(
        &self,
        keys: BTreeSet<&TraitKey>,
        name_of: impl Fn(&TraitKey, &str) -> String,
    ) -> Vec<Function> {
        let mut out = vec![];
        for key in keys {
            let t = &self.fe.traits[key].decl;
            for m in &t.methods {
                let mut f = m.clone();
                let mut projection = false;
                walk_function(&mut f, &mut |t| projection |= contains_projection(t));
                if projection || !m.generics.is_empty() {
                    continue;
                }
                let name = name_of(key, &m.name);
                let vars: BTreeMap<String, Type> =
                    [("Self".to_owned(), Type::named("$Self"))].into();
                f.name = name.clone();
                f.generics = std::iter::once(Generic {
                    name: "$Self".into(),
                    bound: Mode::Linear,
                    row: false,
                })
                .chain(t.generics.iter().cloned())
                .collect();
                if let Some(p) = f.params.first_mut()
                    && p.ty == Type::Infer
                {
                    p.ty = Type::named("$Self");
                }
                walk_function(&mut f, &mut |t| *t = substitute(t, &vars));
                // A declaration only: the checker types calls by the
                // signature, and stubs never reach a World.
                f.body = None;
                let f = self.spans.relocate_value(f, true);
                self.spans
                    .stubs
                    .borrow_mut()
                    .insert((f.span.start, f.span.end));
                out.push(f);
            }
        }
        out
    }

    /// Differential probe for `Mono::close_bounded` and `Mono::check_obligations` (`#1659`).
    pub(super) fn probe_mono_check_step(&self, module: &Module, world: &World) -> MonoCheckOutcome {
        let funcs = collect_mono_funcs(module);
        let mut m = Mono {
            el: self,
            world,
            capability_sources: Default::default(),
            bounded: funcs
                .keys()
                .filter(|n| !self.bounds_of(n).is_empty() || n.starts_with(STUB))
                .cloned()
                .collect(),
            funcs,
            instances: BTreeMap::new(),
            names: BTreeSet::new(),
            clones: vec![],
            errors: vec![],
            record_rewrites: false,
            rewrites: vec![],
            instance_vars: vec![],
        };
        let mut outcome = m.proof_input();
        m.close_bounded();
        m.check_obligations();
        outcome.bounded = m.funcs.keys().map(|n| m.bounded.contains(n)).collect();
        outcome.errors = m.errors;
        outcome
    }
}

impl Mono<'_> {
    /// The Vesper obligation checker consumes source slot identities, while
    /// the instantiation planner needs the original lexical identities.
    fn proof_input(&self) -> MonoCheckOutcome {
        let mut input = self.build_input();
        for f in &mut input.funcs {
            for call in &mut f.calls {
                for (_, ty) in &mut call.vars {
                    self.restore_slot_labels(ty);
                }
            }
            for ty in &mut f.walked_types {
                self.restore_slot_labels(ty);
            }
        }
        input
    }

    fn build_input(&self) -> MonoCheckOutcome {
        let fn_names: Vec<String> = self.funcs.keys().cloned().collect();
        let fn_index: BTreeMap<String, usize> = fn_names
            .iter()
            .enumerate()
            .map(|(i, n)| (n.clone(), i))
            .collect();
        let mut func_inputs = Vec::with_capacity(fn_names.len());
        for name in &fn_names {
            let f = &self.funcs[name];
            let scopes = scopes_at(&self.el.fe.module, f.span.start)
                .into_iter()
                .map(|layer| layer.into_iter().map(|r| r.name).collect::<Vec<_>>())
                .collect();
            let is_conf_generated = self
                .el
                .fe
                .confs
                .iter()
                .any(|c| c.local && c.generated.values().any(|g| g == name));
            let all_bounds = self
                .el
                .fe
                .bounds
                .get(name)
                .map(|bs| {
                    bs.iter()
                        .map(|b| MonoBoundInput {
                            trait_name: b.key.1.clone(),
                            ty: b.ty.clone(),
                            args: b.args.clone(),
                        })
                        .collect()
                })
                .unwrap_or_default();
            let bounds = self
                .el
                .bounds_of(name)
                .into_iter()
                .map(|b| MonoBoundInput {
                    trait_name: b.key.1,
                    ty: b.ty,
                    args: b.args,
                })
                .collect();
            let calls = self
                .calls_in(f)
                .into_iter()
                .filter_map(|(span, callee, vars)| {
                    let callee_idx = *fn_index.get(&callee)?;
                    let scopes = scopes_at(&self.el.fe.module, span.start)
                        .into_iter()
                        .map(|layer| layer.into_iter().map(|r| r.name).collect::<Vec<_>>())
                        .collect();
                    Some(MonoCallInput {
                        span,
                        callee_idx,
                        vars: vars.into_iter().collect(),
                        scopes,
                    })
                })
                .collect();
            let mut callees = BTreeSet::new();
            let mut probe = f.clone();
            each_body_expr(&mut probe, &mut |e| {
                if let ExprKind::Call { callee, .. } = &e.kind {
                    callees.insert((callee.span.start, callee.span.end));
                }
            });
            let mut fn_val_uses = vec![];
            each_body_expr(&mut probe, &mut |e| {
                if let ExprKind::Name(n) = &e.kind
                    && let Some(&target) = fn_index.get(n)
                    && !callees.contains(&(e.span.start, e.span.end))
                    && matches!(
                        self.world.types.get(&(e.span.start, e.span.end)),
                        Some(Type::Function { .. })
                    )
                {
                    fn_val_uses.push((e.span.clone(), target));
                }
            });
            let mut walked_types = vec![];
            walk_function(&mut probe, &mut |t| walked_types.push(t.clone()));
            if !self.el.spans.is_builtin(&f.span) {
                walked_types.extend(
                    self.world
                        .types
                        .range((f.span.start, 0)..=(f.span.end, usize::MAX))
                        .map(|(_, t)| t.clone()),
                );
            }
            func_inputs.push(MonoFuncInput {
                name: name.clone(),
                span: f.span.clone(),
                generics: f.generics.clone(),
                scopes,
                is_conf_generated,
                has_dyn: self.el.dyn_params_of(name).is_some(),
                all_bounds,
                bounds,
                calls,
                fn_val_uses,
                walked_types,
            });
        }
        let adts = self
            .el
            .fe
            .base_world
            .adts
            .iter()
            .map(|(name, a)| MonoAdtInput {
                name: name.clone(),
                generics: a.generics.iter().map(|g| g.name.clone()).collect(),
            })
            .collect();
        let type_bounds = self
            .el
            .fe
            .type_bounds
            .iter()
            .map(|(adt_name, entries)| MonoTypeBoundInput {
                adt_name: adt_name.clone(),
                entries: entries
                    .iter()
                    .map(|(idx, b)| (*idx, b.key.1.clone(), b.args.clone()))
                    .collect(),
            })
            .collect();
        MonoCheckOutcome {
            module: self.el.fe.module.clone(),
            base_world: self.el.fe.base_world.clone(),
            adts,
            type_bounds,
            funcs: func_inputs,
            bounded: vec![],
            errors: vec![],
        }
    }
}

impl Elaborator {
    /// Differential probe for `Mono::evidence`, `Mono::instance`, and
    /// `Mono::instantiate_body` (`#1668`).
    pub(super) fn probe_mono_plan_step(&self, module: &Module, world: &World) -> MonoPlanOutcome {
        let funcs = collect_mono_funcs(module);
        let mut m = Mono {
            el: self,
            world,
            capability_sources: Default::default(),
            bounded: funcs
                .keys()
                .filter(|n| !self.bounds_of(n).is_empty() || n.starts_with(STUB))
                .cloned()
                .collect(),
            funcs,
            instances: BTreeMap::new(),
            names: BTreeSet::new(),
            clones: vec![],
            errors: vec![],
            record_rewrites: true,
            rewrites: vec![],
            instance_vars: vec![],
        };
        m.close_bounded();
        m.check_obligations();
        let mut check = m.build_input();
        check.bounded = m.funcs.keys().map(|n| m.bounded.contains(n)).collect();
        check.errors = m.errors.clone();
        if m.errors.is_empty() {
            let roots: Vec<String> = m
                .funcs
                .keys()
                .filter(|n| !m.bounded.contains(*n))
                .cloned()
                .collect();
            for root in roots {
                let mut f = m.funcs[&root].clone();
                let cx = Ctx {
                    origin: root,
                    vars: BTreeMap::new(),
                    evidence: vec![],
                    depth: 0,
                };
                m.instantiate_body(&mut f, &cx);
            }
        }
        let clones = m
            .clones
            .iter()
            .map(|(origin, f)| (origin.clone(), f.name.clone()))
            .collect();
        MonoPlanOutcome {
            check,
            clones,
            rewrites: m.rewrites,
            instance_vars: m.instance_vars,
            errors: m.errors,
        }
    }

    /// Replaces bounded generics by their instances (see the module docs).
    pub(super) fn monomorphize(
        &self,
        mut module: Module,
        world: &World,
    ) -> Result<Module, Vec<Diagnostic>> {
        self.spans.advance_past(&mut module);
        let funcs = collect_mono_funcs(&module);
        if self.fe.bounds.is_empty() && self.fe.type_bounds.is_empty() && self.dyn_boxed.is_empty()
        {
            return Ok(self.prune(module));
        }
        let mut m = Mono {
            el: self,
            world,
            capability_sources: Default::default(),
            bounded: funcs
                .keys()
                .filter(|n| !self.bounds_of(n).is_empty() || n.starts_with(STUB))
                .cloned()
                .collect(),
            funcs,
            instances: BTreeMap::new(),
            names: BTreeSet::new(),
            clones: vec![],
            errors: vec![],
            record_rewrites: false,
            rewrites: vec![],
            instance_vars: vec![],
        };
        let vesper_bounded = if let SessionBackend::Vesper(vs) = &self.session {
            let input = m.proof_input();
            match vs.mono_check(&input) {
                Some(Ok(flags)) => {
                    m.bounded = input
                        .funcs
                        .into_iter()
                        .zip(flags)
                        .filter_map(|(f, is_b)| is_b.then_some(f.name))
                        .collect();
                    true
                }
                Some(Err(errors)) => return Err(errors),
                None => false,
            }
        } else {
            false
        };
        if !vesper_bounded {
            m.close_bounded();
            m.check_obligations();
            if !m.errors.is_empty() {
                return Err(m.errors);
            }
        }
        // Instantiate from every unbounded function.
        let roots: Vec<String> = m
            .funcs
            .keys()
            .filter(|n| !m.bounded.contains(*n))
            .cloned()
            .collect();
        let mut bodies = BTreeMap::new();
        for root in roots {
            let mut f = m.funcs[&root].clone();
            let cx = Ctx {
                origin: root.clone(),
                vars: BTreeMap::new(),
                evidence: vec![],
                depth: 0,
            };
            m.instantiate_body(&mut f, &cx);
            bodies.insert(root, f.body);
        }
        if !m.errors.is_empty() {
            return Err(m.errors);
        }
        let bounded = m.bounded.clone();
        let mut items = vec![];
        for mut item in std::mem::take(&mut module.items) {
            match &mut item {
                Item::Function(f) => {
                    if bounded.contains(&f.name) {
                        continue;
                    }
                    if let Some(b) = bodies.remove(&f.name) {
                        f.body = b;
                    }
                }
                Item::Impl { ty, methods, .. } => {
                    let head = ty.name().to_owned();
                    methods.retain(|f| !bounded.contains(&format!("{head}::{}", f.name)));
                    for f in methods.iter_mut() {
                        if let Some(b) = bodies.remove(&format!("{head}::{}", f.name)) {
                            f.body = b;
                        }
                    }
                }
                _ => {}
            }
            items.push(item);
        }
        items.extend(
            self.dyn_thunks
                .borrow_mut()
                .drain(..)
                .map(|f| Item::Function(Box::new(f))),
        );
        let mut instances = self.instances.borrow_mut();
        for (origin, f) in std::mem::take(&mut m.clones) {
            instances.insert(f.name.clone(), origin);
            items.push(Item::Function(Box::new(
                self.spans.relocate_value(f, false),
            )));
        }
        drop(instances);
        module.items = items;
        Ok(self.prune(module))
    }

    /// Drops builtin functions (builtin conformances, helpers and their
    /// instances) that no package function reaches.
    fn prune(&self, mut module: Module) -> Module {
        let mut builtin: BTreeSet<String> = self
            .fe
            .confs
            .iter()
            .filter(|c| c.local && self.spans.is_builtin(&c.decl.span))
            .flat_map(|c| c.generated.values().cloned())
            .collect();
        for item in &module.items {
            if let Item::Function(f) = item
                && f.name.starts_with(builtin_traits::HELPER)
                && self.spans.is_builtin(&f.span)
            {
                builtin.insert(f.name.clone());
            }
        }
        let instances = self.instances.borrow();
        for (clone, origin) in instances.iter() {
            if builtin.contains(origin) {
                builtin.insert(clone.clone());
            }
        }
        drop(instances);
        let mut bodies: BTreeMap<String, &Function> = BTreeMap::new();
        for item in &module.items {
            match item {
                Item::Function(f) => {
                    bodies.insert(f.name.clone(), f);
                }
                Item::Impl { ty, methods, .. } => {
                    for f in methods {
                        bodies.insert(format!("{}::{}", ty.name(), f.name), f);
                    }
                }
                _ => {}
            }
        }
        let mut reached: BTreeSet<String> = BTreeSet::new();
        let mut todo: Vec<String> = bodies
            .keys()
            .filter(|n| !builtin.contains(*n))
            .cloned()
            .collect();
        while let Some(n) = todo.pop() {
            if !reached.insert(n.clone()) {
                continue;
            }
            if let Some(f) = bodies.get(&n) {
                for r in referenced_names(f) {
                    if bodies.contains_key(&r) && !reached.contains(&r) {
                        todo.push(r);
                    }
                }
            }
        }
        module.items.retain(|i| match i {
            Item::Function(f) => !builtin.contains(&f.name) || reached.contains(&f.name),
            _ => true,
        });
        module
    }

    /// The vtable slot function of method `m` of `decl` for `self_ty`
    /// (object trait arguments `args`): a private function with the trait
    /// method's signature that calls the conformance function `target`.
    /// Every slot of one method therefore has one calling convention,
    /// whatever effects the implementation leaves out.
    fn dyn_thunk(
        &self,
        decl: &TraitDecl,
        m: &Function,
        args: &[Type],
        self_ty: &Type,
        target: &str,
    ) -> String {
        let mut vars: BTreeMap<String, Type> = decl
            .generics
            .iter()
            .zip(args)
            .map(|(g, a)| (g.name.clone(), a.clone()))
            .collect();
        vars.insert("Self".into(), self_ty.clone());
        let mut thunks = self.dyn_thunks.borrow_mut();
        let mut name = format!(
            "{}${}",
            crate::dyn_trait::stub_name(&decl.name, &m.name),
            key_segment(self_ty)
        );
        if thunks.iter().any(|f| f.name == name) {
            name = format!("{name}${}", thunks.len());
        }
        let mut next = 0usize;
        let mut span = || {
            next += 1;
            next - 1..next
        };
        let mut f = m.clone();
        f.name = name.clone();
        f.generics = vec![];
        for (i, p) in f.params.iter_mut().enumerate() {
            p.ty = if i == 0 {
                self_ty.clone()
            } else {
                substitute(&p.ty, &vars)
            };
            p.span = span();
        }
        f.result = substitute(&f.result, &vars);
        f.effects = substitute_effects(&f.effects, &vars);
        let call_args = f
            .params
            .iter()
            .map(|p| Arg {
                pass: p.pass,
                explicit: true,
                projections: Vec::new(),
                expr: Expr {
                    kind: ExprKind::Name(p.name.clone()),
                    span: span(),
                },
            })
            .collect();
        let callee = Expr {
            kind: ExprKind::Name(target.to_owned()),
            span: span(),
        };
        let call = span();
        f.body = Some(Expr {
            kind: ExprKind::Call {
                callee: Box::new(callee),
                types: vec![],
                args: call_args,
            },
            span: call,
        });
        f.span = 0..next;
        thunks.push(self.spans.relocate_value(f, true));
        name
    }

    /// The `dyn` metadata native code needs ([`crate::dyn_trait::DynObjects`]).
    ///
    /// Refuses a vtable whose slot passes a function value (E0630): native
    /// code specializes such a function into each caller, so no slot could
    /// hold it.
    pub(super) fn dyn_metadata(&self, world: &mut World) -> Vec<Diagnostic> {
        if self.dyn_params.is_empty() && self.dyn_boxed.is_empty() {
            return vec![];
        }
        let mut objects = crate::dyn_trait::DynObjects::default();
        let instances = self.instances.borrow();
        let instance_params = self.dyn_instance_params.borrow();
        for name in world.functions.keys() {
            if let Some(p) = instance_params.get(name) {
                objects.params.insert(name.clone(), p.clone());
                continue;
            }
            let origin = instances.get(name).unwrap_or(name);
            if let Some(p) = self.dyn_params.get(origin) {
                objects.params.insert(name.clone(), p.clone());
            }
        }
        let mut errors = vec![];
        for v in self.dyn_vtables.borrow().iter() {
            let carries_function = v.methods.iter().any(|(slot, _)| {
                world.functions.get(slot).is_some_and(|f| {
                    crate::source_analysis::contains_function(world, &f.result)
                        || f.params
                            .iter()
                            .any(|p| crate::source_analysis::contains_function(world, &p.ty))
                })
            });
            if carries_function {
                errors.push(d(
                    "E0630",
                    format!(
                        "cannot build the vtable of {} as `{}`: a method passes a function value (in `self` or another parameter or its result), which a vtable slot cannot carry yet",
                        v.self_ty, v.object
                    ),
                    &v.span,
                ));
            }
        }
        if !errors.is_empty() {
            return errors;
        }
        for (key, t) in &self.fe.traits {
            for (slot, m) in t.decl.methods.iter().enumerate() {
                let stub = crate::dyn_trait::stub_name(&key.1, &m.name);
                if world.functions.contains_key(&stub) {
                    objects.stubs.insert(stub, (key.1.clone(), slot));
                }
            }
        }
        objects.vtables = self.dyn_vtables.borrow().clone();
        world.dyn_objects = objects;
        vec![]
    }

    /// Records each instance as a private generated function.
    pub(super) fn instance_metadata(&self, world: &mut World) {
        for (clone, origin) in self.instances.borrow().iter() {
            if !world.functions.contains_key(clone) {
                continue;
            }
            let (conformance, trait_name) = self
                .fe
                .confs
                .iter()
                .find(|c| c.local && c.generated.values().any(|g| g == origin))
                .map(|c| (c.path.to_string(), c.trait_key.1.clone()))
                .unwrap_or_default();
            world.elaboration.generated.insert(
                clone.clone(),
                GeneratedFunction {
                    conformance,
                    trait_name,
                    method: origin.clone(),
                    public: false,
                },
            );
        }
    }
}

impl Mono<'_> {
    /// The checked function a call expression applies, if it is a
    /// function of the module.
    fn callee(&self, e: &Expr) -> Option<String> {
        let ExprKind::Call { callee, .. } = &e.kind else {
            return None;
        };
        let name = match &callee.kind {
            ExprKind::Name(n) => n.clone(),
            ExprKind::Field(base, method) => {
                let receiver = match &base.kind {
                    ExprKind::Unary(marker, operand)
                        if Pass::from_receiver_marker(marker).is_some() =>
                    {
                        operand
                    }
                    _ => base,
                };
                let t = self
                    .world
                    .types
                    .get(&(receiver.span.start, receiver.span.end))?;
                format!("{}::{method}", t.name())
            }
            _ => return None,
        };
        (self.funcs.contains_key(&name)
            && self.world.calls.contains_key(&(e.span.start, e.span.end)))
        .then_some(name)
    }

    fn call_vars(&self, e: &Expr) -> BTreeMap<String, Type> {
        self.world
            .calls
            .get(&(e.span.start, e.span.end))
            .cloned()
            .unwrap_or_default()
    }

    /// Calls of module functions in `f`: (call span, callee, type args).
    fn calls_in(&self, f: &Function) -> Vec<(Span, String, BTreeMap<String, Type>)> {
        let mut out = vec![];
        let mut f = f.clone();
        each_body_expr(&mut f, &mut |e| {
            if let Some(c) = self.callee(e) {
                out.push((e.span.clone(), c, self.call_vars(e)));
            }
        });
        out
    }

    /// Adds generic functions that call an instantiated function with their
    /// own type parameters (they must be instantiated as well), and rejects
    /// instantiated functions used as values.
    fn close_bounded(&mut self) {
        loop {
            let mut added = vec![];
            for (name, f) in &self.funcs {
                if self.bounded.contains(name) || f.generics.is_empty() {
                    continue;
                }
                let open = self.calls_in(f).into_iter().any(|(_, c, vars)| {
                    self.bounded.contains(&c)
                        && vars
                            .iter()
                            .filter(|(k, _)| !crate::dyn_trait::is_dyn_generic(k))
                            .any(|(_, t)| {
                                f.generics.iter().any(|g| {
                                    !crate::dyn_trait::is_dyn_generic(&g.name)
                                        && mentions(t, &g.name)
                                })
                            })
                });
                if open {
                    added.push(name.clone());
                }
            }
            if added.is_empty() {
                break;
            }
            self.bounded.extend(added);
        }
        let mut errors = vec![];
        for f in self.funcs.values() {
            let mut callees = BTreeSet::new();
            let mut probe = f.clone();
            each_body_expr(&mut probe, &mut |e| {
                if let ExprKind::Call { callee, .. } = &e.kind {
                    callees.insert((callee.span.start, callee.span.end));
                }
            });
            each_body_expr(&mut probe, &mut |e| {
                if let ExprKind::Name(n) = &e.kind
                    && self.bounded.contains(n)
                    && !callees.contains(&(e.span.start, e.span.end))
                    && matches!(
                        self.world.types.get(&(e.span.start, e.span.end)),
                        Some(Type::Function { .. })
                    )
                {
                    errors.push(d(
                        "E0607",
                        format!(
                            "'{n}' has trait-bounded type parameters and cannot be used as a function value; call it directly (dictionary passing is not supported)"
                        ),
                        &e.span,
                    ));
                }
            });
        }
        self.errors.extend(errors);
    }

    /// Bounds instantiated at each call, and bounded types wherever they
    /// occur, must be provable where they appear.
    fn check_obligations(&mut self) {
        let funcs: Vec<Function> = self
            .funcs
            .iter()
            .filter(|(n, _)| !n.starts_with(STUB))
            .map(|(_, f)| f.clone())
            .collect();
        let mut seen = BTreeSet::new();
        for f in &funcs {
            for (span, callee, vars) in self.calls_in(f) {
                let vars: BTreeMap<String, Type> = vars
                    .into_iter()
                    .map(|(k, v)| (k, crate::numeric::default_type(&v)))
                    .collect();
                for b in self.el.bounds_of(&callee) {
                    let ty = substitute(&b.ty, &vars);
                    let args: Vec<Type> = b.args.iter().map(|a| substitute(a, &vars)).collect();
                    let what = format!("'{}' requires {ty}: {}", callee, b.key.1);
                    if !closed(&ty) {
                        self.errors.push(d(
                            "E0607",
                            format!("{what}, but the type argument cannot be inferred; annotate the arguments"),
                            &span,
                        ));
                        continue;
                    }
                    self.obligation(&b.key, &ty, &args, f, &span, &what, &mut seen);
                }
            }
            // Types with bounded parameters.
            let mut types = vec![];
            let mut probe = f.clone();
            walk_function(&mut probe, &mut |t| types.push(t.clone()));
            if !self.el.spans.is_builtin(&f.span) {
                types.extend(
                    self.world
                        .types
                        .range((f.span.start, 0)..=(f.span.end, usize::MAX))
                        .map(|(_, t)| t.clone()),
                );
            }
            for t in types {
                self.type_obligations(&t, f, &mut seen);
            }
        }
    }

    fn type_obligations(
        &mut self,
        t: &Type,
        f: &Function,
        seen: &mut BTreeSet<((usize, usize), String)>,
    ) {
        match t {
            Type::Named(n, args) => {
                for a in args {
                    self.type_obligations(a, f, seen);
                }
                let Some(bounds) = self.el.fe.type_bounds.get(n).cloned() else {
                    return;
                };
                for (i, b) in bounds {
                    let Some(arg) = args.get(i) else { continue };
                    let arg = crate::numeric::default_type(arg);
                    if !closed(&arg) {
                        continue;
                    }
                    let what = format!("type '{t}' requires {arg}: {}", b.key.1);
                    let vars: BTreeMap<String, Type> = self
                        .el
                        .fe
                        .base_world
                        .adts
                        .get(n)
                        .map(|a| {
                            a.generics
                                .iter()
                                .zip(args)
                                .map(|(g, a)| (g.name.clone(), a.clone()))
                                .collect()
                        })
                        .unwrap_or_default();
                    let targs: Vec<Type> = b.args.iter().map(|a| substitute(a, &vars)).collect();
                    let span = f.span.clone();
                    self.obligation(&b.key, &arg, &targs, f, &span, &what, seen);
                }
            }
            Type::Tuple(ts) => ts.iter().for_each(|a| self.type_obligations(a, f, seen)),
            Type::Function { params, result, .. } => {
                for (_, p) in params {
                    self.type_obligations(p, f, seen);
                }
                self.type_obligations(result, f, seen);
            }
            _ => {}
        }
    }

    /// Pact keys use the source slot declared at the capability binder. Keep
    /// the generative identity in the checked call and specialization cache.
    fn restore_slot_labels(&self, ty: &mut Type) {
        self.world.restore_slot_labels(ty, &self.capability_sources);
    }

    fn evidence_types(&self, ty: &Type, args: &[Type]) -> (Type, Vec<Type>) {
        let mut receiver = ty.clone();
        let mut args = args.to_vec();
        self.restore_slot_labels(&mut receiver);
        for arg in &mut args {
            self.restore_slot_labels(arg);
        }
        (receiver, args)
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "The inputs mirror one obligation and where it is reported"
    )]
    fn obligation(
        &mut self,
        key: &TraitKey,
        ty: &Type,
        args: &[Type],
        f: &Function,
        span: &Span,
        what: &str,
        seen: &mut BTreeSet<((usize, usize), String)>,
    ) {
        let (receiver, proof_args) = self.evidence_types(ty, args);
        match self.el.select(
            key,
            &receiver,
            None,
            &proof_args,
            &f.generics,
            &f.name,
            span,
        ) {
            Ok(_) | Err((5, _)) => {}
            Err(e) => {
                let generic = f.generics.iter().any(|g| mentions(ty, &g.name));
                let mut diag = self.el.failure(&key.1, ty, e, span);
                diag.message = if generic && matches!(diag.code.as_str(), "E0607" | "E0608") {
                    diag.code = "E0608".into();
                    format!(
                        "{what}: {}; add the bound `{ty}: {}` to '{}'",
                        diag.message, key.1, f.name
                    )
                } else {
                    format!("{what}: {}", diag.message)
                };
                if seen.insert(((diag.span.start, diag.span.end), diag.message.clone())) {
                    self.errors.push(diag);
                }
            }
        }
    }

    /// The conformance that discharges `ty: key[args]` inside `cx`: the
    /// evidence of a matching bound of the instance's origin, otherwise the
    /// one selected at `span` (under its lexical `use model` scopes).
    fn evidence(
        &mut self,
        cx: &Ctx,
        key: &TraitKey,
        ty: &Type,
        args: &[Type],
        span: &Span,
    ) -> Option<usize> {
        for (i, b) in self.el.bounds_of(&cx.origin).iter().enumerate() {
            if b.key == *key
                && let Some(ev) = cx.evidence.get(i)
                && crate::numeric::default_type(&substitute(&b.ty, &cx.vars)) == *ty
                && b.args
                    .iter()
                    .zip(args)
                    .all(|(a, x)| same_type(&substitute(a, &cx.vars), x))
            {
                return Some(*ev);
            }
        }
        let (receiver, proof_args) = self.evidence_types(ty, args);
        match self
            .el
            .select(key, &receiver, None, &proof_args, &[], "", span)
        {
            Ok((index, _, _)) => Some(index),
            Err(e) => {
                let diag = self.el.failure(&key.1, ty, e, span);
                self.errors.push(diag);
                None
            }
        }
    }

    /// The instance of `origin` at closed `vars` with `evidence`, created on
    /// first use.
    fn instance(
        &mut self,
        origin: &str,
        vars: BTreeMap<String, Type>,
        evidence: Vec<usize>,
        depth: usize,
        span: &Span,
    ) -> String {
        let f = self.funcs[origin].clone();
        let types: Vec<Type> = f
            .generics
            .iter()
            .filter_map(|g| vars.get(&g.name).cloned())
            .collect();
        let segments: Vec<String> = types.iter().map(key_segment).collect();
        // `key_segment` is lossy (every function type is "5"), so the cache
        // keys on the full structural identity; names stay readable and
        // collisions get a numeric suffix below.
        let identities: Vec<String> = types
            .iter()
            .map(|t| serde_json::to_string(t).unwrap_or_default())
            .collect();
        let key = (origin.to_owned(), identities, evidence.clone());
        if let Some(n) = self.instances.get(&key) {
            return n.clone();
        }
        if depth > MAX_DEPTH
            || self.instances.len() >= MAX_INSTANCES
            || types.iter().map(type_size).sum::<usize>() > MAX_TYPE_SIZE
        {
            self.errors.push(d(
                "E0615",
                format!(
                    "instantiating '{origin}' recursively creates unboundedly many instances (polymorphic recursion); monomorphization stops after {MAX_DEPTH} nested instances or type arguments of {MAX_TYPE_SIZE} nodes"
                ),
                span,
            ));
            return origin.to_owned();
        }
        let mut name = format!("{origin}$mono${}", segments.join("."));
        for ev in &evidence {
            if let ConformanceKind::Model { name: model, .. } = &self.el.fe.confs[*ev].decl.kind {
                name.push('$');
                name.push_str(model);
            }
        }
        if self.names.contains(&name) {
            name = format!("{name}${}", self.instances.len());
        }
        self.names.insert(name.clone());
        self.instances.insert(key, name.clone());
        if let Some(params) = self.el.dyn_params_of(origin) {
            let params = params
                .iter()
                .map(|(g, t)| {
                    (
                        g.clone(),
                        crate::numeric::default_type(&substitute(t, &vars)),
                    )
                })
                .collect();
            self.el
                .dyn_instance_params
                .borrow_mut()
                .insert(name.clone(), params);
        }
        if self.record_rewrites {
            self.instance_vars.push((
                name.clone(),
                vars.iter().map(|(g, t)| (g.clone(), t.clone())).collect(),
            ));
        }
        let mut clone = f;
        substitute_function(&mut clone, &vars);
        clone.name = name.clone();
        let cx = Ctx {
            origin: origin.to_owned(),
            vars,
            evidence,
            depth,
        };
        self.instantiate_body(&mut clone, &cx);
        self.clones.push((origin.to_owned(), clone));
        name
    }

    /// Rewrites the calls of a body (of `cx.origin`, already substituted)
    /// to instances.
    fn instantiate_body(&mut self, f: &mut Function, cx: &Ctx) {
        let mut rewrites: Vec<(Span, String)> = vec![];
        // Spans of `f` are still the origin's, so the probe World's call
        // records apply.
        let origin = self.funcs[&cx.origin].clone();
        for (span, callee, vars) in self.calls_in(&origin) {
            let mut vars: BTreeMap<String, Type> = vars
                .into_iter()
                .map(|(k, v)| (k, crate::numeric::default_type(&substitute(&v, &cx.vars))))
                .collect();
            if let Some(params) = self.el.dyn_params_of(&callee).cloned() {
                self.dyn_coercions(cx, &params, &vars, &span);
                // A `dyn` parameter is not instantiated: the instance keeps
                // it generic, and the second check infers it again.
                vars.retain(|k, _| !crate::dyn_trait::is_dyn_generic(k));
            }
            if let Some(rest) = callee.strip_prefix(STUB) {
                let Some((trait_name, method)) = rest.split_once('$') else {
                    continue;
                };
                let key = (self.el.fe.identity.clone(), trait_name.to_owned());
                let Some(ty) = vars.get("$Self").cloned() else {
                    continue;
                };
                let tr = self.el.fe.traits[&key].decl.clone();
                let args: Vec<Type> = tr
                    .generics
                    .iter()
                    .map(|g| vars.get(&g.name).cloned().unwrap_or(Type::Infer))
                    .collect();
                let Some(index) = self.evidence(cx, &key, &ty, &args, &span) else {
                    continue;
                };
                let generated = match self.el.conformance_function(index, method, &span) {
                    Ok(g) => g,
                    Err(e) => {
                        self.errors.push(e);
                        continue;
                    }
                };
                let c = self.el.fe.confs[index].clone();
                let mut cvars = BTreeMap::new();
                match_type(&c.decl.self_ty, &ty, &c.decl.generics, &mut cvars);
                // Conformance parameters may appear only in the trait
                // arguments (`impl[T] Pick[T] for i64`).
                for (pattern, actual) in c.decl.trait_ref.args.iter().zip(&args) {
                    if !closed(actual) {
                        continue;
                    }
                    match_type(pattern, actual, &c.decl.generics, &mut cvars);
                }
                let target = if self.bounded.contains(&generated) {
                    let evidence = self.callee_evidence(cx, &generated, &cvars, &span);
                    self.instance(&generated, cvars, evidence, cx.depth + 1, &span)
                } else {
                    generated
                };
                rewrites.push((span, target));
            } else if self.bounded.contains(&callee) {
                if vars.values().any(|t| !closed(t)) {
                    self.errors.push(d(
                        "E0607",
                        format!(
                            "cannot infer the type arguments of '{callee}' here; annotate them"
                        ),
                        &span,
                    ));
                    continue;
                }
                let evidence = self.callee_evidence(cx, &callee, &vars, &span);
                let target = self.instance(&callee, vars, evidence, cx.depth + 1, &span);
                rewrites.push((span, target));
            }
        }
        for (span, ty, tr) in self.box_coercions_in(&origin) {
            let ty = crate::numeric::default_type(&substitute(&ty, &cx.vars));
            let tr = crate::numeric::default_type(&substitute(&tr, &cx.vars));
            self.dyn_vtable(cx, ty, tr, &span);
        }
        if rewrites.is_empty() {
            return;
        }
        if self.record_rewrites {
            for (s, n) in &rewrites {
                self.rewrites
                    .push((f.name.clone(), s.start, s.end, n.clone()));
            }
        }
        let rewrites: BTreeMap<(usize, usize), String> = rewrites
            .into_iter()
            .map(|(s, n)| ((s.start, s.end), n))
            .collect();
        let passes: BTreeMap<String, Pass> = self
            .funcs
            .iter()
            .filter_map(|(n, f)| Some((n.clone(), f.params.first()?.pass)))
            .collect();
        let instances = &self.instances;
        each_body_expr(f, &mut |e| {
            let Some(target) = rewrites.get(&(e.span.start, e.span.end)) else {
                return;
            };
            let ExprKind::Call {
                callee,
                args,
                types,
            } = &mut e.kind
            else {
                return;
            };
            // The instance is monomorphic: explicit type arguments of the
            // generic call (`max[i64](1, 2)`) no longer apply.
            types.clear();
            if let ExprKind::Field(base, _) = &callee.kind {
                // An inherent method call: the receiver is the first argument.
                let origin = instances
                    .iter()
                    .find(|(_, n)| *n == target)
                    .map(|(k, _)| k.0.clone())
                    .unwrap_or_else(|| target.clone());
                let (pass, explicit, operand) = match &base.kind {
                    ExprKind::Unary(marker, operand)
                        if let Some(pass) = Pass::from_receiver_marker(marker) =>
                    {
                        (pass, true, &**operand)
                    }
                    _ => (
                        passes.get(&origin).copied().unwrap_or_default(),
                        false,
                        &**base,
                    ),
                };
                crate::check::call_markers::exclude_receiver(
                    (e.span.start, e.span.end),
                    &operand.span,
                );
                args.insert(
                    0,
                    Arg {
                        pass,
                        explicit,
                        projections: Vec::new(),
                        expr: operand.clone(),
                    },
                );
            }
            let span = callee.span.clone();
            **callee = Expr {
                kind: ExprKind::Name(target.clone()),
                span,
            };
        });
    }

    /// Selects the vtable of each concrete type a call passes to a `dyn`
    /// parameter (`params`, the callee's), with the conformance chosen in
    /// `cx` at `span`, and instantiates its methods.
    fn dyn_coercions(
        &mut self,
        cx: &Ctx,
        params: &BTreeMap<String, Type>,
        vars: &BTreeMap<String, Type>,
        span: &Span,
    ) {
        for (g, tr) in params {
            let Some(ty) = vars.get(g).cloned() else {
                continue;
            };
            let tr = crate::numeric::default_type(&substitute(tr, vars));
            if let Type::Named(n, a) = &ty
                && a.is_empty()
                && crate::dyn_trait::is_dyn_generic(n)
            {
                // Forwarding a `dyn` parameter: its caller chose the vtable,
                // which fits only the same instantiated trait.
                let source = self
                    .el
                    .dyn_params_of(&cx.origin)
                    .and_then(|p| p.get(n))
                    .map(|t| crate::numeric::default_type(&substitute(t, &cx.vars)));
                if source.as_ref() != Some(&tr) {
                    let source = source.map_or_else(|| "?".to_owned(), |t| t.to_string());
                    self.errors.push(d(
                        "E0608",
                        format!(
                            "cannot pass `dyn {source}` as `dyn {tr}`: a forwarded object keeps its vtable, so the traits must be the same"
                        ),
                        span,
                    ));
                }
                continue;
            }
            if let Some(source) = crate::dyn_trait::boxed_trait(&ty) {
                // Lending a boxed object: it carries its own vtable, which
                // fits only the same instantiated trait.
                if crate::numeric::default_type(source) != tr {
                    self.errors.push(d(
                        "E0608",
                        format!(
                            "cannot pass {ty} as `dyn {tr}`: a boxed object keeps its vtable, so the traits must be the same"
                        ),
                        span,
                    ));
                }
                continue;
            }
            self.dyn_vtable(cx, ty, tr, span);
        }
    }

    /// The boxed-object coercions of `f`'s body (§7.3): each `Box::new`
    /// call typed `Box[dyn Trait]` whose argument is a concrete value, as
    /// (call span, value type, trait).
    fn box_coercions_in(&self, f: &Function) -> Vec<(Span, Type, Type)> {
        let mut out = vec![];
        let mut f = f.clone();
        each_body_expr(&mut f, &mut |e| {
            let ExprKind::Call { callee, args, .. } = &e.kind else {
                return;
            };
            if !matches!(&callee.kind, ExprKind::Name(n) if n == crate::fip::BOX_NEW) {
                return;
            }
            let Some(tr) = self
                .world
                .types
                .get(&(e.span.start, e.span.end))
                .and_then(crate::dyn_trait::boxed_trait)
            else {
                return;
            };
            let Some(arg) = args.first() else { return };
            let Some(actual) = self
                .world
                .types
                .get(&(arg.expr.span.start, arg.expr.span.end))
            else {
                return;
            };
            if crate::dyn_trait::is_object(actual) {
                return;
            }
            out.push((e.span.clone(), actual.clone(), tr.clone()));
        });
        out
    }

    /// Selects the vtable of `ty` as `dyn tr` with the conformance chosen in
    /// `cx` at `span`, and instantiates its methods (once per program).
    fn dyn_vtable(&mut self, cx: &Ctx, ty: Type, tr: Type, span: &Span) {
        let origin_generics = &self.funcs[&cx.origin].generics;
        let open = !closed(&ty)
            || !closed(&tr)
            || origin_generics
                .iter()
                .filter(|g| !cx.vars.contains_key(&g.name))
                .any(|g| mentions(&ty, &g.name) || mentions(&tr, &g.name));
        if open {
            self.errors.push(d(
                "E0633",
                format!(
                    "cannot build the vtable of {ty} as `dyn {tr}` here: the type is not known before instantiation; bound the type parameter by the trait so the function is monomorphized"
                ),
                span,
            ));
            return;
        }
        let Type::Named(trait_name, args) = &tr else {
            return;
        };
        let key = (self.el.fe.identity.clone(), trait_name.clone());
        let Some(decl) = self.el.fe.traits.get(&key).map(|t| t.decl.clone()) else {
            return;
        };
        let object = crate::dyn_trait::object(tr.clone());
        let Some(index) = self.evidence(cx, &key, &ty, args, span) else {
            return;
        };
        let existing = self
            .el
            .dyn_vtables
            .borrow()
            .iter()
            .find(|v| v.object == object && v.self_ty == ty)
            .map(|v| v.conformance);
        if let Some(selected) = existing {
            if selected != index {
                self.errors.push(d(
                    "E0633",
                    format!(
                        "cannot build a second vtable of {ty} as `dyn {tr}` under another model: a program has one vtable per object type and type"
                    ),
                    span,
                ));
            }
            return;
        }
        let c = self.el.fe.confs[index].clone();
        let mut cvars = BTreeMap::new();
        match_type(&c.decl.self_ty, &ty, &c.decl.generics, &mut cvars);
        for (pattern, actual) in c.decl.trait_ref.args.iter().zip(args) {
            match_type(pattern, actual, &c.decl.generics, &mut cvars);
        }
        let mut methods = vec![];
        for m in &decl.methods {
            let generated = match self.el.conformance_function(index, &m.name, span) {
                Ok(g) => g,
                Err(e) => {
                    self.errors.push(e);
                    return;
                }
            };
            let target = if self.bounded.contains(&generated) {
                let evidence = self.callee_evidence(cx, &generated, &cvars, span);
                self.instance(&generated, cvars.clone(), evidence, cx.depth + 1, span)
            } else {
                generated
            };
            let thunk = self.el.dyn_thunk(&decl, m, args, &ty, &target);
            methods.push((thunk, BTreeMap::new()));
        }
        self.el
            .dyn_vtables
            .borrow_mut()
            .push(crate::dyn_trait::VTable {
                object,
                self_ty: ty,
                methods,
                conformance: index,
                span: span.clone(),
            });
    }

    /// Evidence for each bound of `callee` instantiated at `vars`.
    fn callee_evidence(
        &mut self,
        cx: &Ctx,
        callee: &str,
        vars: &BTreeMap<String, Type>,
        span: &Span,
    ) -> Vec<usize> {
        let mut out = vec![];
        for b in self.el.bounds_of(callee) {
            let ty = crate::numeric::default_type(&substitute(&b.ty, vars));
            let args: Vec<Type> = b.args.iter().map(|a| substitute(a, vars)).collect();
            match self.evidence(cx, &b.key, &ty, &args, span) {
                Some(e) => out.push(e),
                None => return out,
            }
        }
        out
    }
}
