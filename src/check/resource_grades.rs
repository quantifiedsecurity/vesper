//! Check the finite source cost model before stripping grade annotations.
//! Grades are contracts, never extra type arguments or runtime capabilities.
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};
use vesper_core::resource_grade::{GradeKind, MAX_TERM_DEPTH, MAX_TERM_NODES};

const CODE: &str = "E1594";
const STACK: &str = "Stack";
const FUEL: &str = "Fuel";
const PLAIN_ASSIGN: &str = "=";
const REGION: &str = "Region";
const TIME: &str = crate::capability_effects::CONST_TIME;
const BAD_BOUND: &str = "resource grade needs a finite nonnegative bound";
const BAD_COST: &str = "cannot infer a finite resource grade";
const EXCEEDED: &str = "inferred resource grade violates the declared contract";

fn error(message: &str, span: &Span) -> Diagnostic {
    Diagnostic::new(CODE, message, span.clone())
}

// A cost is a nonnegative affine function of immutable unsigned parameters.
// Positions are local to the function. Calls substitute actual arguments,
// never an identically spelled name from the caller. Arithmetic and the
// maximum over the entire input domain must fit in a grade word.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Cost {
    base: u64,
    slopes: BTreeMap<usize, u64>,
}

fn maximum(param: &Param) -> Option<u64> {
    let kind = vesper_core::numeric::IntegerKind::from_name(param.ty.name())?;
    if kind.signed() || kind.bits() > u64::BITS || param.pass == Pass::Inout {
        return None;
    }
    Some(u64::MAX >> (u64::BITS - kind.bits()))
}

impl Cost {
    fn constant(base: u64) -> Self {
        Self {
            base,
            ..Self::default()
        }
    }

    fn variable(index: usize) -> Self {
        Self {
            base: 0,
            slopes: BTreeMap::from([(index, 1)]),
        }
    }

    fn add(mut self, other: Self) -> Option<Self> {
        self.base = self.base.checked_add(other.base)?;
        for (index, value) in other.slopes {
            let old = self.slopes.entry(index).or_default();
            *old = old.checked_add(value)?;
        }
        Some(self)
    }

    fn minus(mut self, other: Self) -> Option<Self> {
        self.base = self.base.checked_sub(other.base)?;
        for (index, value) in other.slopes {
            let old = self.slopes.get_mut(&index)?;
            *old = old.checked_sub(value)?;
        }
        self.slopes.retain(|_, v| *v != 0);
        Some(self)
    }

    fn scale(mut self, n: u64) -> Option<Self> {
        if n == 0 {
            return Some(Self::default());
        }
        self.base = self.base.checked_mul(n)?;
        for v in self.slopes.values_mut() {
            *v = v.checked_mul(n)?;
        }
        Some(self)
    }

    fn product(self, other: Self) -> Option<Self> {
        if other.slopes.is_empty() {
            self.scale(other.base)
        } else if self.slopes.is_empty() {
            other.scale(self.base)
        } else {
            None
        }
    }

    fn join(mut self, other: Self) -> Self {
        self.base = self.base.max(other.base);
        for (index, value) in other.slopes {
            let old = self.slopes.entry(index).or_default();
            *old = (*old).max(value);
        }
        self
    }

    fn peak(&self, params: &[Param]) -> Option<u64> {
        self.slopes.iter().try_fold(self.base, |v, (&i, &n)| {
            v.checked_add(n.checked_mul(maximum(params.get(i)?)?)?)
        })
    }

    fn admitted(&self, limit: &Self, params: &[Param], exact: bool) -> bool {
        if exact {
            return self == limit;
        }
        // Supremum of (observed - limit) over the input box. A constant
        // allowance can cover a coefficient that is larger than declared.
        let mut excess = self.base;
        for (&i, &coefficient) in &self.slopes {
            let extra = coefficient.saturating_sub(*limit.slopes.get(&i).unwrap_or(&0));
            let Some(next) = maximum(&params[i])
                .and_then(|m| m.checked_mul(extra))
                .and_then(|amount| excess.checked_add(amount))
            else {
                return false;
            };
            excess = next;
        }
        excess <= limit.base
    }
}

fn term(e: &Expr, params: &[Param], depth: usize) -> Option<Cost> {
    if depth >= MAX_TERM_DEPTH {
        return None;
    }
    let value = match &e.kind {
        ExprKind::Literal(Literal::Int(v)) => Cost::constant(u64::try_from(*v).ok()?),
        ExprKind::Name(name) => Cost::variable(params.iter().position(|p| p.name == *name)?),
        ExprKind::Binary(op, a, b) => {
            let x = term(a, params, depth + 1)?;
            let y = term(b, params, depth + 1)?;
            match op.as_str() {
                "+" => x.add(y)?,
                "-" => x.minus(y)?,
                "*" => x.product(y)?,
                _ => return None,
            }
        }
        _ => return None,
    };
    value.peak(params)?;
    Some(value)
}

fn grade(e: &Effect) -> Option<&Type> {
    e.args.last().filter(|t| is_effect_grade(t.name()))
}

fn bound(t: &Type, params: &[Param]) -> Option<Cost> {
    let Type::Named(_, args) = t else { return None };
    let [Type::PartITerm(node)] = args.as_slice() else {
        return None;
    };
    let PartITerm::Expr(expr) = &**node else {
        return None;
    };
    term(expr, params, 0)
}

#[derive(Clone, Copy)]
struct Meter<'a> {
    effect: &'a Effect,
    kind: GradeKind,
}
impl Meter<'_> {
    fn primitive(self) -> u64 {
        u64::from(matches!(self.effect.name.as_str(), FUEL | TIME))
    }
    fn seq(self, a: Cost, b: Cost) -> Option<Cost> {
        if self.kind == GradeKind::TropicalStack {
            Some(a.join(b))
        } else {
            a.add(b)
        }
    }
    fn branch(self, a: Cost, b: Cost) -> Option<Cost> {
        if self.kind == GradeKind::ExactEquality && a != b {
            None
        } else {
            Some(a.join(b))
        }
    }
}

#[derive(Clone, Copy)]
struct Scope<'a> {
    function: &'a Function,
    first_binding: usize,
    meter: Meter<'a>,
    decreasing: Option<usize>,
    resume: Option<&'a str>,
}

impl Scope<'_> {
    fn bind(self, pat: &Pattern, bindings: &mut Vec<(String, Option<String>)>) -> Option<()> {
        let names = pattern_names(pat);
        // A shadowed parameter is no longer an input size. Refuse to use
        // the old coefficient underneath the new binder.
        if self.function.params.iter().any(|p| names.contains(&p.name))
            || self.resume.is_some_and(|name| names.contains(name))
        {
            return None;
        }
        bindings.extend(names.into_iter().map(|n| (n, None)));
        Some(())
    }

    fn step(self, args: &[Arg]) -> Option<()> {
        let index = self.decreasing?;
        if args.len() != self.function.params.len() {
            return None;
        }
        for (i, (param, arg)) in self.function.params.iter().zip(args).enumerate() {
            let mut expr = &arg.expr;
            if i == index {
                let ExprKind::Binary(op, lhs, rhs) = &expr.kind else {
                    return None;
                };
                if !matches!(op.as_str(), "-%" | "-")
                    || !matches!(rhs.kind, ExprKind::Literal(Literal::Int(1)))
                {
                    return None;
                }
                expr = lhs;
            }
            if !matches!(&expr.kind, ExprKind::Name(n) if n == &param.name) {
                return None;
            }
        }
        Some(())
    }
}

// A guarded countdown has a finite call tree. Only the nonzero branch
// admits a recursive edge, with the same inputs except for its predecessor.
fn countdown(f: &Function) -> Option<(usize, &Expr, &Expr, &Expr)> {
    let ExprKind::Block {
        statements,
        tail: Some(tail),
    } = &f.body.as_ref()?.kind
    else {
        return None;
    };
    if !statements.is_empty() {
        return None;
    }
    let ExprKind::If {
        condition,
        then,
        otherwise: Some(no),
    } = &tail.kind
    else {
        return None;
    };
    let ExprKind::Binary(op, a, b) = &condition.kind else {
        return None;
    };
    let ExprKind::Name(name) = &a.kind else {
        return None;
    };
    if op != "==" || !matches!(b.kind, ExprKind::Literal(Literal::Int(0))) {
        return None;
    }
    let index = f
        .params
        .iter()
        .position(|p| &p.name == name && maximum(p).is_some())?;
    Some((index, condition, then, no))
}

struct Inference<'a> {
    // A value binding shadows a lexical operation receiver. Only declared
    // capabilities can turn a field call into a primitive operation.
    bindings: Vec<(String, Option<String>)>,
    functions: &'a BTreeMap<&'a str, &'a Function>,
    declared: &'a BTreeSet<String>,
    linear: &'a BTreeSet<String>,
    active: BTreeSet<String>,
    remaining: usize,
    edges: usize,
}

impl Inference<'_> {
    fn function(&mut self, f: &Function, meter: Meter<'_>, depth: usize) -> Option<Cost> {
        if depth >= MAX_TERM_DEPTH
            || !self.active.insert(f.name.clone())
            || f.effects.tail.is_some()
        {
            return None;
        }
        let scope = Scope {
            function: f,
            first_binding: self.bindings.len(),
            meter,
            decreasing: None,
            resume: None,
        };
        for e in &f.effects.instances {
            if let Some(label) = &e.label {
                self.bindings.push((label.clone(), Some(e.name.clone())));
            }
        }
        let mut cost = if let Some((index, test, zero, step)) = countdown(f) {
            let test = self.expr(scope, test, depth + 1)?;
            let mut base = self.expr(scope, zero, depth + 1)?;
            let previous = self.edges;
            self.edges = 0;
            let increment = self.expr(
                Scope {
                    decreasing: Some(index),
                    ..scope
                },
                step,
                depth + 1,
            )?;
            let edges = std::mem::replace(&mut self.edges, previous);
            if edges == 0 {
                meter.seq(test, meter.branch(base, increment)?)?
            } else {
                base.slopes.remove(&index);
                let count = Cost::variable(index);
                match meter.kind {
                    GradeKind::Additive => {
                        let mut step = increment.add(test.clone())?;
                        // A step depending on the current count or other
                        // inputs would require a nonlinear recurrence.
                        if !step.slopes.is_empty() {
                            step = Cost::constant(step.peak(&f.params)?);
                        }
                        base.add(test)?.add(count.product(step)?)?
                    }
                    GradeKind::TropicalStack => base.join(increment).join(test).add(count)?,
                    GradeKind::ExactEquality => return None,
                }
            }
        } else {
            self.expr(scope, f.body.as_ref()?, depth)?
        };
        if meter.kind == GradeKind::TropicalStack {
            cost = cost.add(Cost::constant(1))?;
        }
        cost.peak(&f.params)?;
        self.active.remove(&f.name);
        self.bindings.truncate(scope.first_binding);
        Some(cost)
    }

    fn is_local(&self, scope: Scope<'_>, name: &str) -> bool {
        scope.function.params.iter().any(|p| p.name == name)
            || self.bindings[scope.first_binding..]
                .iter()
                .any(|(n, effect)| n == name && effect.is_none())
    }

    fn call(&mut self, scope: Scope<'_>, name: &str, args: &[Arg], depth: usize) -> Option<Cost> {
        let meter = scope.meter;
        if Some(name) == scope.resume {
            // The body charge already includes the resumed continuation.
            return Some(Cost::default());
        }
        if self.is_local(scope, name) {
            return None;
        }
        if name == scope.function.name {
            scope.step(args)?;
            if self.edges != 0 {
                return None;
            }
            self.edges += 1;
            return Some(Cost::default());
        }
        if let Some(f) = self.functions.get(name).copied() {
            let mut observed = self.function(f, meter, depth)?;
            for entry in &f.effects.instances {
                if entry.name != meter.effect.name || entry.label != meter.effect.label {
                    continue;
                }
                if let Some(t) = grade(entry) {
                    if meter.kind == GradeKind::ExactEquality && t.name() == BOUNDED_EFFECT_GRADE {
                        return None;
                    }
                    if t.name() != EXACT_EFFECT_GRADE {
                        observed = bound(t, &f.params)?;
                    }
                }
            }
            let mut total = Cost::constant(observed.base);
            for (i, n) in observed.slopes {
                let actual = term(&args.get(i)?.expr, &scope.function.params, 0);
                let value = match actual {
                    Some(v) => v,
                    None if meter.kind != GradeKind::ExactEquality => {
                        Cost::constant(maximum(&f.params[i])?)
                    }
                    None => return None,
                };
                total = total.add(value.scale(n)?)?;
            }
            return Some(total);
        }
        if let Some((owner, _)) = name.rsplit_once("::") {
            let key = meter.effect.name.as_str();
            // Nominal dispatch can select a labeled instance. Bound all
            // potential recipients, but do not infer an exact split.
            if owner == key
                && meter.effect.label.is_some()
                && meter.kind == GradeKind::ExactEquality
            {
                return None;
            }
            if owner != key && !self.declared.contains(owner) {
                return None;
            }
            return Some(Cost::constant(if owner == key {
                1
            } else {
                meter.primitive()
            }));
        }
        if name.starts_with("wrapping_") || name.starts_with("widen_") || name.starts_with("bit_") {
            return Some(Cost::constant(meter.primitive()));
        }
        None
    }

    fn expr(&mut self, scope: Scope<'_>, e: &Expr, depth: usize) -> Option<Cost> {
        self.remaining = self.remaining.checked_sub(1)?;
        if depth >= MAX_TERM_DEPTH {
            return None;
        }
        let next = depth + 1;
        let meter = scope.meter;
        let params = &scope.function.params;
        let primitive = Cost::constant(meter.primitive());
        match &e.kind {
            ExprKind::Literal(_) | ExprKind::Name(_) => Some(Cost::default()),
            ExprKind::Call { callee, args, .. } => {
                let mut total = match &callee.kind {
                    ExprKind::Name(name) => self.call(scope, name, args, next)?,
                    ExprKind::Field(base, _) => {
                        let ExprKind::Name(label) = &base.kind else {
                            return None;
                        };
                        if self.is_local(scope, label) {
                            return None;
                        }
                        let (_, target) = self.bindings[scope.first_binding..]
                            .iter()
                            .rev()
                            .find(|(n, _)| n == label)?;
                        let target = target.as_ref()?;
                        if !self.declared.contains(target) {
                            return None;
                        }
                        Cost::constant(
                            if meter.effect.label.as_ref() == Some(label)
                                && &meter.effect.name == target
                            {
                                1
                            } else {
                                meter.primitive()
                            },
                        )
                    }
                    _ => return None,
                };
                for a in args {
                    total = meter.seq(total, self.expr(scope, &a.expr, next)?)?;
                }
                Some(total)
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let condition = self.expr(scope, condition, next)?;
                let yes = self.expr(scope, then, next)?;
                let no = match otherwise {
                    Some(no) => self.expr(scope, no, next)?,
                    None => Cost::default(),
                };
                meter.seq(condition, meter.branch(yes, no)?)
            }
            ExprKind::Match { value, arms } => {
                let mut best = None;
                for (pat, arm) in arms {
                    let mark = self.bindings.len();
                    scope.bind(pat, &mut self.bindings)?;
                    let n = self.expr(scope, arm, next)?;
                    self.bindings.truncate(mark);
                    best = Some(match best {
                        Some(b) => meter.branch(b, n)?,
                        None => n,
                    });
                }
                meter.seq(self.expr(scope, value, next)?, best?)
            }
            ExprKind::For { pat, iter, body } => {
                let ExprKind::Range {
                    start,
                    end,
                    inclusive,
                } = &iter.kind
                else {
                    return None;
                };
                let start = term(start, params, 0)?;
                let end = term(end, params, 0)?;
                let trips =
                    if end.slopes.is_empty() && start.slopes.is_empty() && end.base < start.base {
                        Cost::default()
                    } else {
                        end.minus(start)?
                            .add(Cost::constant(u64::from(*inclusive)))?
                    };
                let count = trips.peak(params)?;
                let setup = self.expr(scope, iter, next)?;
                let mark = self.bindings.len();
                scope.bind(pat, &mut self.bindings)?;
                let body = self.expr(
                    Scope {
                        decreasing: None,
                        ..scope
                    },
                    body,
                    next,
                )?;
                self.bindings.truncate(mark);
                let scaled = if meter.kind == GradeKind::TropicalStack && count != 0 {
                    body
                } else {
                    body.product(trips)?
                };
                meter.seq(setup, scaled)
            }
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => {
                let exact = meter.kind == GradeKind::ExactEquality;
                // An abort may skip the continuation and the return clause.
                // Exact composition needs one resumption on every path.
                if !self.declared.contains(&effect.name)
                    || (exact
                        && (!self.linear.contains(&effect.name)
                            || (meter.effect.name == effect.name
                                && meter.effect.label == effect.label)))
                {
                    return None;
                }
                let scope = Scope {
                    decreasing: None,
                    ..scope
                };
                let start = if let Some((pattern, init)) = state {
                    let n = self.expr(scope, init, next)?;
                    let mark = self.bindings.len();
                    scope.bind(pattern, &mut self.bindings)?;
                    self.bindings.truncate(mark);
                    n
                } else {
                    Cost::default()
                };
                let mark = self.bindings.len();
                if let Some(label) = &effect.label {
                    self.bindings
                        .push((label.clone(), Some(effect.name.clone())));
                }
                let work = self.expr(scope, body, next)?;
                let counter = Meter {
                    effect,
                    kind: if exact {
                        GradeKind::ExactEquality
                    } else {
                        GradeKind::Additive
                    },
                };
                let count = self.expr(
                    Scope {
                        meter: counter,
                        ..scope
                    },
                    body,
                    next,
                )?;
                self.bindings.truncate(mark);
                let mut overhead = None;
                for clause in ops {
                    for pat in &clause.pats {
                        scope.bind(pat, &mut self.bindings)?;
                    }
                    let resume = match &clause.pats.last()?.kind {
                        PatternKind::Bind(n) => Some(n.as_str()),
                        _ => None,
                    };
                    let local = self.expr(Scope { resume, ..scope }, &clause.body, next)?;
                    self.bindings.truncate(mark);
                    overhead = Some(match overhead {
                        Some(old) => meter.branch(old, local)?,
                        None => local,
                    });
                }
                for pat in &ret.pats {
                    scope.bind(pat, &mut self.bindings)?;
                }
                let returned = self.expr(scope, &ret.body, next)?;
                self.bindings.truncate(mark);
                let overhead = overhead.unwrap_or_default();
                if meter.kind == GradeKind::TropicalStack {
                    // In a non-tail clause all previous resumptions may still
                    // be live. Reserve a frame for each, the handled body
                    // and the return clause. The initial state is a sibling.
                    let frame = Cost::constant(1);
                    let clauses = count.product(overhead.add(frame.clone())?)?;
                    let body = work.add(frame.clone())?.add(clauses)?;
                    return Some(start.join(body.add(returned)?.add(frame)?));
                }
                start
                    .add(work)?
                    .add(count.product(overhead)?)?
                    .add(returned)
            }
            ExprKind::Block { statements, tail } => {
                let mark = self.bindings.len();
                let mut total = Cost::default();
                for statement in statements {
                    let (Statement::Let { value, .. } | Statement::Expr(value)) = statement;
                    total = meter.seq(total, self.expr(scope, value, next)?)?;
                    if let Statement::Let { pat, .. } = statement {
                        scope.bind(pat, &mut self.bindings)?;
                    }
                }
                if let Some(tail) = tail {
                    total = meter.seq(total, self.expr(scope, tail, next)?)?;
                }
                self.bindings.truncate(mark);
                Some(total)
            }
            ExprKind::Binary(op, a, b) | ExprKind::Assign(op, a, b) => {
                let mut right = self.expr(scope, b, next)?;
                if op == "&&" || op == "||" {
                    right = meter.branch(Cost::default(), right)?;
                }
                let operands = meter.seq(self.expr(scope, a, next)?, right)?;
                if op == PLAIN_ASSIGN {
                    Some(operands)
                } else {
                    meter.seq(primitive, operands)
                }
            }
            ExprKind::Unary(_, a) => meter.seq(primitive, self.expr(scope, a, next)?),
            ExprKind::Field(a, _) => self.expr(scope, a, next),
            ExprKind::Range {
                start: a, end: b, ..
            }
            | ExprKind::Index(a, b) => {
                meter.seq(self.expr(scope, a, next)?, self.expr(scope, b, next)?)
            }
            ExprKind::Tuple(items) => items.iter().try_fold(Cost::default(), |n, item| {
                meter.seq(n, self.expr(scope, item, next)?)
            }),
            ExprKind::Struct { fields, .. } => {
                fields.iter().try_fold(Cost::default(), |n, (_, item)| {
                    meter.seq(n, self.expr(scope, item, next)?)
                })
            }
            _ => None,
        }
    }
}

pub(super) fn present(module: &Module) -> bool {
    module.items.iter().any(|item| {
        matches!(item, Item::Function(f)
        if f.effects.instances.iter().any(|e| grade(e).is_some()))
    })
}

pub(super) fn elaborate(module: &mut Module) -> Result<(), Diagnostic> {
    let mut functions = BTreeMap::new();
    let mut declared = BTreeSet::new();
    let mut linear = BTreeSet::new();
    for item in &module.items {
        match item {
            Item::Function(f) => {
                functions.insert(f.name.as_str(), &**f);
            }
            Item::Effect(e) => {
                declared.insert(e.name.clone());
                if e.linear {
                    linear.insert(e.name.clone());
                }
            }
            _ => {}
        }
    }
    for f in functions.values() {
        let mut keys = BTreeSet::new();
        for effect in &f.effects.instances {
            let Some(annotation) = grade(effect) else {
                continue;
            };
            let name = effect.name.as_str();
            let upper = annotation.name() == BOUNDED_EFFECT_GRADE;
            if !keys.insert((&effect.name, &effect.label))
                || (name == TIME && upper)
                || (name == STACK && !upper)
                || (!declared.contains(name)
                    && matches!(name, STACK | FUEL | REGION)
                    && effect.args.len() != 1)
            {
                return Err(error("invalid or duplicate resource grade", &f.span));
            }
            let kind = if name == STACK {
                GradeKind::TropicalStack
            } else if upper {
                GradeKind::Additive
            } else {
                GradeKind::ExactEquality
            };
            let expected = if annotation.name() == EXACT_EFFECT_GRADE {
                None
            } else {
                Some(bound(annotation, &f.params).ok_or_else(|| error(BAD_BOUND, &f.span))?)
            };
            let observed = Inference {
                bindings: Vec::new(),
                functions: &functions,
                declared: &declared,
                linear: &linear,
                active: BTreeSet::new(),
                edges: 0,
                remaining: MAX_TERM_NODES,
            }
            .function(f, Meter { effect, kind }, 0)
            .ok_or_else(|| error(BAD_COST, &f.span))?;
            if expected.is_some_and(|limit| {
                !observed.admitted(&limit, &f.params, kind == GradeKind::ExactEquality)
            }) {
                return Err(error(EXCEEDED, &f.span));
            }
        }
    }
    for item in &mut module.items {
        if let Item::Function(f) = item {
            f.effects.instances.retain_mut(|effect| {
                if grade(effect).is_none() {
                    return true;
                }
                effect.args.pop();
                declared.contains(&effect.name)
                    || !matches!(effect.name.as_str(), STACK | FUEL | REGION)
            });
        }
    }
    Ok(())
}
