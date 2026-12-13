//! Chapter 6. An escrow loan is indexed by its ticket's binding site, so
//! ordinary path-sensitive moves, handler boundaries and joins govern liveness.
use super::*;
pub mod admission;

pub const ESCROW_MEM: &str = "EscrowMem";
pub const IO_REAP: &str = "IoReap";
pub type Site = (usize, usize);

pub fn site(span: &Span) -> Site {
    (span.start, span.end)
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Loan {
    pub place: Place,
    pub ty: Type,
    pub bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct ReapStep {
    pub ticket: String,
    pub acquired: usize,
    pub function: String,
    pub arguments: Vec<Place>,
    pub escrow: Vec<Loan>,
    pub io: u64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize)]
pub struct Grades {
    pub escrow_mem: u64,
    pub io_reap: u64,
}

impl Grades {
    pub fn concurrent(self, other: Self) -> Option<Self> {
        Some(Self {
            escrow_mem: self.escrow_mem.checked_add(other.escrow_mem)?,
            io_reap: self.io_reap.checked_add(other.io_reap)?,
        })
    }

    pub fn join(self, other: Self) -> Self {
        Self {
            escrow_mem: self.escrow_mem.max(other.escrow_mem),
            io_reap: self.io_reap.max(other.io_reap),
        }
    }

    pub fn admits(self, fibers: u64, pool_bytes: u64) -> bool {
        self.escrow_mem
            .checked_mul(fibers)
            .is_some_and(|n| n <= pool_bytes)
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Facts {
    pub slices: BTreeMap<Site, Vec<ReapStep>>,
    pub projections: BTreeSet<Site>,
    pub continuations: BTreeSet<Site>,
    /// Outward aborts which capture a reaper in this function or a callee.
    /// Indexed by effect so an unrelated handler keeps its ordinary type.
    pub outward: BTreeMap<String, BTreeSet<String>>,
    pub grades: BTreeMap<String, Grades>,
}

#[derive(Clone, Default)]
pub(super) struct Analysis {
    pub facts: Facts,
    projections: BTreeSet<Site>,
    tickets: BTreeMap<Site, Vec<Loan>>,
    submissions: BTreeSet<Site>,
    claims: BTreeSet<Site>,
    pub(super) claiming: BTreeSet<Site>,
}

pub fn is_grade(e: &Effect) -> bool {
    matches!(e.name.as_str(), ESCROW_MEM | IO_REAP)
}

fn literal(e: &Expr) -> Option<u64> {
    if let ExprKind::Literal(Literal::Int(n)) = e.kind {
        n.try_into().ok()
    } else {
        None
    }
}

fn bound(effect: &Effect) -> Option<u64> {
    let [Type::Named(op, operands)] = effect.args.as_slice() else {
        return None;
    };
    let [Type::PartITerm(term)] = operands.as_slice() else {
        return None;
    };
    let PartITerm::Expr(e) = &**term else {
        return None;
    };
    if op != BOUNDED_EFFECT_GRADE || effect.label.is_some() {
        return None;
    }
    literal(e)
}

fn limit(row: &Effects, name: &str) -> Option<u64> {
    row.instances
        .iter()
        .find(|e| e.name == name)
        .and_then(bound)
}

pub(super) fn uses_projection(clause: &Clause) -> bool {
    let Some(Pattern {
        kind: PatternKind::Bind(k),
        ..
    }) = clause.pats.last()
    else {
        return false;
    };
    let mut used = false;
    crate::regions::visit_expr(&clause.body, &mut |e| {
        if let ExprKind::Field(base, method) = &e.kind
            && matches!(&base.kind, ExprKind::Name(n) if n == k)
            && matches!(method.as_str(), RESUME_PROJECTION | REAP_PROJECTION)
        {
            used = true;
        }
    });
    used
}

// The PCG's ordinary interval segments are disjoint only after the
// same-call slice proof. Loans surviving a call need a fresh comparison.
pub(crate) fn interval(segment: &str) -> Option<(u64, u64)> {
    let (lo, hi) = segment
        .strip_prefix('[')?
        .strip_suffix(']')?
        .split_once("..")?;
    Some((lo.parse().ok()?, hi.parse().ok()?))
}

pub(crate) fn portable(layout: &crate::layout::Layout) -> bool {
    use crate::layout::{LayoutField, LayoutKind};
    let ty = &layout.ty;
    if crate::strings::is_text(ty)
        || crate::seq::is_seq_or_slice(ty)
        || crate::dyn_trait::is_object(ty)
        || crate::tiled::is_seq_type(ty)
    {
        return false;
    }
    let inline = |field: &LayoutField| portable(&field.layout);
    match &layout.kind {
        LayoutKind::Scalar => {
            crate::numeric::is_scalar_name(ty.name()) || crate::numeric::is_wide_name(ty.name())
        }
        LayoutKind::Product(fields) => fields.iter().all(inline),
        LayoutKind::Enum(variants) => variants.iter().all(|v| v.fields.iter().all(inline)),
    }
}

fn overlaps(a: &Place, b: &Place) -> bool {
    if a.root != b.root {
        return false;
    }
    for (x, y) in a.path.iter().zip(&b.path) {
        if x == y {
            continue;
        }
        if let (Some((l, h)), Some((r, s))) = (interval(x), interval(y)) {
            return l < s && r < h;
        }
        if x.starts_with('[') || y.starts_with('[') {
            return true;
        }
        return false;
    }
    true
}

impl Checker<'_> {
    pub(super) fn mark_fission(&mut self, effect: &str, catcher: Option<usize>) {
        if let Some(index) = catcher {
            self.handler_frames[index].fission = true;
        } else {
            self.fission
                .facts
                .outward
                .entry(self.current.clone())
                .or_default()
                .insert(effect.into());
        }
    }

    pub(super) fn grade_declaration(&mut self, e: &Effect, row: &Effects, span: Span) {
        if bound(e).is_none() || row.instances.iter().filter(|x| x.name == e.name).count() != 1 {
            self.error(
                "E0406",
                format!(
                    "{} requires one nonnegative '@ <= N' byte or operation bound",
                    e.name
                ),
                span,
            );
        }
    }

    fn charge(&mut self, g: Grades, span: &Span) {
        for (name, used) in [(ESCROW_MEM, g.escrow_mem), (IO_REAP, g.io_reap)] {
            let ceiling = limit(&self.allowed, name).unwrap_or_default();
            if used > ceiling {
                self.error(
                    "E0406",
                    format!("{name} requires {used}, exceeding the declared bound {ceiling}"),
                    span.clone(),
                );
            }
        }
        let peak = self
            .fission
            .facts
            .grades
            .entry(self.current.clone())
            .or_default();
        *peak = peak.join(g);
    }

    pub(super) fn require_grade(&mut self, effect: &Effect, env: &Env, span: Span) {
        if self.dead != 0 {
            return;
        }
        let Some(n) = bound(effect) else { return };
        let g = if effect.name == ESCROW_MEM {
            Grades {
                escrow_mem: n,
                ..Grades::default()
            }
        } else {
            Grades {
                io_reap: n,
                ..Grades::default()
            }
        };
        let live = env
            .bindings
            .iter()
            .filter(|(_, b)| b.moved.is_empty())
            .try_fold(g, |peak, (_, b)| {
                let Some(loans) = self.fission.tickets.get(&site(&b.span)) else {
                    return Some(peak);
                };
                let bytes = loans.iter().try_fold(0u64, |n, l| n.checked_add(l.bytes))?;
                let io = self
                    .world
                    .functions
                    .get(&format!("{REAP_PREFIX}{}", b.ty.name()))
                    .and_then(|reaper| limit(&reaper.effects, IO_REAP))
                    .unwrap_or_default();
                peak.concurrent(Grades {
                    escrow_mem: bytes,
                    io_reap: io,
                })
            });
        if let Some(g) = live {
            self.charge(g, &span);
        } else {
            self.error("E0406", "quarantine grade overflow", span);
        }
    }

    pub(super) fn check_reap_declaration(&mut self, f: &Function) {
        let Some(owner) = f.name.strip_prefix(REAP_PREFIX) else {
            return;
        };
        if !self
            .world
            .adts
            .get(owner)
            .is_some_and(|a| a.mode == Mode::Linear && !a.is_enum)
            || !f
                .params
                .first()
                .is_some_and(|p| p.pass == Pass::Sink && p.name == "self" && p.ty.name() == owner)
            || f.params.iter().skip(1).any(|p| {
                !matches!(p.pass, Pass::In | Pass::Inout | Pass::Escrow)
                    || !p.projections.is_empty()
            })
        {
            self.error(
                "E0301",
                "reap needs a linear struct, sink self and only in, inout or escrow places",
                f.span.clone(),
            );
        }
        if f.effects.tail.is_some()
            || f.effects
                .instances
                .iter()
                .any(|e| !is_grade(e) && !self.world.effects.get(&e.name).is_some_and(|d| d.linear))
        {
            self.error(
                "E0402",
                "a reap clause must be infallible and have a closed, non-abortable effect row",
                f.span.clone(),
            );
        }
        if f.params.iter().any(|p| p.pass == Pass::Escrow)
            && limit(&f.effects, IO_REAP).unwrap_or_default() == 0
        {
            self.error(
                "E0406",
                "an asynchronous escrow reaper requires a positive IoReap bound",
                f.span.clone(),
            );
        }
    }

    fn escrow_loan(&mut self, expr: &Expr, env: &Env) -> Option<Loan> {
        let place = Place::from_expr(expr).or_else(|| self.seq_view_place(expr))?;
        let b = env.bindings.get(&place.root)?;
        if !matches!(b.pass, Pass::Sink | Pass::Out) {
            return None;
        }
        let interval = crate::seq::interval(expr);
        let (ty, count) = if let Some((base, lo, hi)) = interval {
            let count = literal(hi)?.checked_sub(literal(lo)?)?;
            let ty = self.peek_type(base, env);
            (crate::seq::elem(&ty)?.clone(), count)
        } else {
            (self.peek_type(expr, env), 1)
        };
        if count == 0 || !portable(&crate::layout::Layout::of(self.world, &ty).ok()?) {
            return None;
        }
        let width = u64::try_from(crate::seq::elem_bytes(self.world, &ty).ok()?).ok()?;
        let ty = if interval.is_some() {
            crate::seq::slice_of(ty)
        } else {
            ty
        };
        Some(Loan {
            place,
            ty,
            bytes: width.checked_mul(count)?,
        })
    }

    pub(super) fn begin_submission(
        &mut self,
        pat: &Pattern,
        value: &Expr,
        env: &Env,
    ) -> Option<Vec<Loan>> {
        let ExprKind::Call { args, .. } = &value.kind else {
            return None;
        };
        if !args.iter().any(|a| a.pass == Pass::Escrow) || self.claim_ticket(args, env).is_some() {
            return None;
        }
        self.fission.submissions.insert(site(&value.span));
        if !matches!(&pat.kind, PatternKind::Bind(n) if !env.bindings.contains_key(n)) {
            self.error(
                "E0301",
                "an escrow submission must bind a fresh ticket name",
                pat.span.clone(),
            );
        }
        let mut loans = Vec::new();
        for arg in args.iter().filter(|a| a.pass == Pass::Escrow) {
            if let Some(loan) = self.escrow_loan(&arg.expr, env) {
                loans.push(loan);
            } else {
                self.error(
                    "E0301",
                    "escrow needs an owned portable place with statically known extent",
                    arg.expr.span.clone(),
                );
            }
        }
        Some(loans)
    }

    pub(super) fn bind_ticket(&mut self, pat: &Pattern, ty: &Type, loans: Vec<Loan>) {
        if self.mode(ty) != Mode::Linear {
            self.error(
                "E0301",
                "escrow submission must return a linear ticket",
                pat.span.clone(),
            );
        }
        self.fission.tickets.insert(site(&pat.span), loans);
    }

    fn claim_ticket<'a>(&self, args: &'a [Arg], env: &Env) -> Option<(&'a Expr, Site)> {
        args.iter().find_map(|a| {
            if a.pass == Pass::Sink
                && let ExprKind::Name(n) = &a.expr.kind
            {
                let key = site(&env.bindings.get(n)?.span);
                if self.fission.tickets.contains_key(&key) {
                    return Some((&a.expr, key));
                }
            }
            None
        })
    }

    pub(super) fn check_escrow_call(
        &mut self,
        callee: &Expr,
        args: &[Arg],
        env: &Env,
        span: &Span,
    ) -> Option<Site> {
        if !args.iter().any(|a| a.pass == Pass::Escrow) {
            return None;
        }
        let forwarded = args.iter().filter(|a| a.pass == Pass::Escrow).all(|a| {
            Place::from_expr(&a.expr)
                .and_then(|p| env.bindings.get(&p.root))
                .is_some_and(|b| b.pass == Pass::Escrow)
        });
        let signature = match &callee.kind {
            ExprKind::Name(n) if !env.bindings.contains_key(n) => self.world.functions.get(n),
            _ => None,
        };
        let valid = signature.is_some_and(|f| {
            f.params.len() == args.len()
                && f.params
                    .iter()
                    .zip(args)
                    .all(|(p, a)| (p.pass == Pass::Escrow) == (a.pass == Pass::Escrow))
        });
        if !valid {
            self.error(
                "E0301",
                "escrow requires a matching submission or claim signature",
                span.clone(),
            );
        }
        if forwarded {
            return None;
        }
        if let Some((ticket, key)) = self.claim_ticket(args, env) {
            let places = args
                .iter()
                .filter(|a| a.pass == Pass::Escrow)
                .map(|a| Place::from_expr(&a.expr).or_else(|| self.seq_view_place(&a.expr)));
            if !places.eq(self.fission.tickets[&key]
                .iter()
                .map(|l| Some(l.place.clone())))
            {
                self.error(
                    "E0301",
                    "claim must return the exact places held by this ticket",
                    span.clone(),
                );
            } else {
                self.fission.claims.insert(site(&ticket.span));
                for a in args.iter().filter(|a| a.pass == Pass::Escrow) {
                    let e = crate::seq::interval(&a.expr).map_or(&a.expr, |(base, _, _)| base);
                    self.fission.claims.insert(site(&e.span));
                }
                // Evaluating the sink argument moves the ticket, but a later
                // argument still cannot read the device's place.
                self.fission.claiming.insert(key);
                return Some(key);
            }
        } else if !self.fission.submissions.contains(&site(span)) {
            self.error(
                "E0301",
                "bind the escrow ticket or claim it with 'sink ticket'",
                span.clone(),
            );
        }
        None
    }

    pub(super) fn check_shadow(&mut self, n: &str, env: &Env, span: &Span) {
        if !self.fission.tickets.is_empty()
            && env.bindings.iter().any(|(_, b)| {
                b.moved.is_empty()
                    && self
                        .fission
                        .tickets
                        .get(&site(&b.span))
                        .is_some_and(|ls| ls.iter().any(|l| l.place.root == n))
            })
        {
            self.error(
                "E0301",
                "cannot shadow a place held in escrow",
                span.clone(),
            );
        }
    }

    pub(super) fn check_custody(&mut self, p: &Place, env: &Env, usage: Usage, span: &Span) {
        let Some(binding) = env.bindings.get(&p.root) else {
            return;
        };
        let key = site(&binding.span);
        if self.fission.facts.continuations.contains(&key)
            && !self.fission.projections.contains(&site(span))
        {
            self.error(
                "E0405",
                "a fission continuation cannot escape or be called directly: use .resume or .reap",
                span.clone(),
            );
        }
        if binding.pass == Pass::Escrow && !matches!(usage, Usage::Borrow(Pass::Escrow)) {
            self.error(
                "E0301",
                "CPU access through an escrow parameter is forbidden",
                span.clone(),
            );
        }
        if self.fission.tickets.is_empty() || self.fission.claims.contains(&site(span)) {
            return;
        }
        if self.fission.tickets.contains_key(&key) && !matches!(usage, Usage::Borrow(Pass::In)) {
            self.error(
                "E0301",
                "a live ticket cannot be replaced or consumed without its escrow places",
                span.clone(),
            );
        }
        for (name, b) in env.bindings.iter() {
            let owner = site(&b.span);
            if (b.moved.is_empty() || self.fission.claiming.contains(&owner))
                && self
                    .fission
                    .tickets
                    .get(&owner)
                    .is_some_and(|ls| ls.iter().any(|l| overlaps(&l.place, p)))
            {
                self.error(
                    "E0301",
                    format!("'{}' is frozen by escrow ticket '{name}'", p.display()),
                    span.clone(),
                );
            }
        }
    }

    pub(super) fn reap_step(
        &mut self,
        n: &str,
        b: &Binding,
        env: &Env,
        span: &Span,
    ) -> Option<ReapStep> {
        let function = format!("{REAP_PREFIX}{}", b.ty.name());
        let f = self.world.functions.get(&function)?;
        if !b.moved.is_empty() {
            return None;
        }
        let escrow = self
            .fission
            .tickets
            .get(&site(&b.span))
            .cloned()
            .unwrap_or_default();
        let mut loans = escrow.iter();
        let mut vars = BTreeMap::new();
        infer(&f.params.first()?.ty, &b.ty, &f.generics, &mut vars);
        let mut arguments = Vec::new();
        for param in f.params.iter().skip(1) {
            let ty = substitute(&param.ty, &vars);
            let place = if param.pass == Pass::Escrow {
                let loan = loans.next()?;
                if !compatible(&loan.ty, &ty) {
                    return None;
                }
                loan.place.clone()
            } else {
                let arg = env.bindings.get(&param.name)?;
                if !arg.moved.is_empty()
                    || arg.pass == Pass::Escrow
                    || self.mode(&arg.ty) == Mode::Linear
                    || !compatible(&arg.ty, &ty)
                    || (param.pass == Pass::Inout && (arg.frozen || arg.pass == Pass::In))
                {
                    return None;
                }
                Place {
                    root: param.name.clone(),
                    path: vec![],
                }
            };
            arguments.push(place);
        }
        if loans.next().is_some() {
            return None;
        }
        let io = limit(&f.effects, IO_REAP).unwrap_or_default();
        for e in &f.effects.instances {
            if !is_grade(e) && self.world.effects.get(&e.name).is_some_and(|d| d.linear) {
                self.require_effect(e, env, span.clone());
            }
        }
        Some(ReapStep {
            ticket: n.into(),
            acquired: b.span.start,
            function,
            arguments,
            escrow,
            io,
        })
    }

    pub(super) fn finish_reap_slice(&mut self, mut slice: Vec<ReapStep>, span: Span) {
        slice.sort_by_key(|s| std::cmp::Reverse(s.acquired));
        let mut accesses = Vec::<(&Place, Pass)>::new();
        let mut grades = Grades::default();
        for step in &slice {
            let f = &self.world.functions[&step.function];
            for (p, param) in step.arguments.iter().zip(f.params.iter().skip(1)) {
                if accesses.iter().any(|(q, pass)| {
                    (*pass != Pass::In || param.pass != Pass::In) && overlaps(p, q)
                }) {
                    self.error(
                        "E0301",
                        "reap clauses have overlapping mutable or escrow footprints",
                        span.clone(),
                    );
                }
                accesses.push((p, param.pass));
            }
            let Some(bytes) = step
                .escrow
                .iter()
                .try_fold(0u64, |n, loan| n.checked_add(loan.bytes))
                .and_then(|n| n.checked_add(limit(&f.effects, ESCROW_MEM).unwrap_or_default()))
            else {
                self.error("E0406", "quarantine footprint overflow", span);
                return;
            };
            let Some(sum) = grades.concurrent(Grades {
                escrow_mem: bytes,
                io_reap: step.io,
            }) else {
                self.error("E0406", "quarantine grade overflow", span);
                return;
            };
            grades = sum;
        }
        self.charge(grades, &span);
        self.fission.facts.slices.insert(site(&span), slice);
    }

    pub(super) fn project_continuation(
        &mut self,
        callee: &Expr,
        types: &[Type],
        args: &[Arg],
        env: &mut Env,
        span: &Span,
        expected: &Type,
    ) -> Option<Type> {
        let ExprKind::Field(base, method) = &callee.kind else {
            return None;
        };
        let ExprKind::Name(k) = &base.kind else {
            return None;
        };
        let binding = env.bindings.get(k)?;
        if !self
            .fission
            .facts
            .continuations
            .contains(&site(&binding.span))
            || !matches!(method.as_str(), REAP_PROJECTION | RESUME_PROJECTION)
        {
            return None;
        }
        self.fission.projections.insert(site(&base.span));
        self.fission.facts.projections.insert(site(span));
        let result = if method == RESUME_PROJECTION {
            self.dispatch_call(base, types, args, env, span.clone(), expected)
        } else {
            if env.bindings.iter().any(|(name, b)| {
                name != k
                    && b.pass == Pass::Sink
                    && self.mode(&b.ty) == Mode::Linear
                    && !b.moved.iter().any(Vec::is_empty)
            }) {
                self.error(
                    "E0301",
                    "discharge the other linear obligations before reaping this continuation",
                    span.clone(),
                );
            }
            if !args.is_empty() || !types.is_empty() {
                self.error(
                    "E0405",
                    "continuation.reap() takes no arguments",
                    span.clone(),
                );
            }
            self.expr(base, env, Usage::Own);
            Type::unit()
        };
        self.fission.projections.remove(&site(&base.span));
        Some(result)
    }
}
