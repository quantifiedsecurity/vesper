//! Erase the source wrappers for layout and ordinary type checking, retaining
//! obligations keyed by resolved function and declaration identity. Check them
//! on the unoptimized Place CFG, before any forwarding or inlining.
use super::{World, out_dest, refinements};
use crate::{
    ast::*,
    ir::{Op, Program},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) type Site = (usize, usize);
pub(super) fn site(span: &Span) -> Site {
    (span.start, span.end)
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Predicate {
    pub base: Type,
    pub binder: String,
    pub expr: Expr,
}

#[derive(Default, Clone, Debug, PartialEq)]
pub(super) struct Signature {
    pub out: BTreeSet<String>,
    pub transitions: BTreeSet<String>,
    pub selected: BTreeMap<String, BTreeSet<usize>>,
    pub pre: BTreeMap<String, Predicate>,
    pub post: BTreeMap<String, Predicate>,
    pub result: Option<Predicate>,
}

impl Signature {
    pub fn refined(&self) -> bool {
        self.result.is_some() || !self.pre.is_empty() || !self.post.is_empty()
    }
}

#[derive(Default, Clone, Debug, PartialEq)]
pub struct Contracts {
    pub(super) signatures: BTreeMap<String, Signature>,
    pub(super) locals: BTreeMap<Site, Predicate>,
    pub(super) out_args: BTreeSet<Site>,
    storage: bool,
}

fn erase(ty: &mut Type, span: &Span) -> Result<Option<Predicate>, Diagnostic> {
    let Type::Named(name, args) = ty else {
        return Ok(None);
    };
    if name != SUBSET_REFINEMENT_TYPE {
        return Ok(None);
    }
    if let [base, Type::Named(binder, labels), Type::PartITerm(term)] = args.as_slice()
        && labels.is_empty()
        && let PartITerm::Expr(expr) = term.as_ref()
        && matches!(base, Type::Named(..) | Type::Tuple(..))
    {
        let predicate = Predicate {
            base: base.clone(),
            binder: binder.clone(),
            expr: expr.clone(),
        };
        *ty = base.clone();
        return Ok(Some(predicate));
    }
    Err(refinements::error(span, refinements::INVALID_SUBSET))
}

fn signature(f: &mut Function) -> Result<Signature, Diagnostic> {
    let mut sig = Signature {
        result: erase(&mut f.result, &f.span)?,
        ..Default::default()
    };
    for p in &mut f.params {
        if p.pass == Pass::Out && p.projections.is_empty() {
            if p.ty.name() == PARAM_INDEX_SELECTOR {
                sig.selected.insert(p.name.clone(), out_dest::selector(p)?);
            }
            if !crate::seq::is_slice_type(&p.ty) {
                out_dest::lower_slice(&mut p.ty, &p.span)?;
            }
            sig.out.insert(p.name.clone());
            p.pass = Pass::Inout;
            if let Some(post) = erase(&mut p.ty, &p.span)? {
                sig.post.insert(p.name.clone(), post);
            }
        } else if let Type::Named(name, args) = &p.ty
            && name == STRONG_UPDATE_TYPE
        {
            let invalid = || refinements::error(&p.span, refinements::INVALID_UPDATE);
            let [before, after] = args.as_slice() else {
                return Err(invalid());
            };
            let (mut before, mut after) = (before.clone(), after.clone());
            let pre = erase(&mut before, &p.span)?;
            let post = erase(&mut after, &p.span)?;
            if p.pass != Pass::Inout
                || !p.projections.is_empty()
                || before != after
                || post.is_none() && pre.is_none()
            {
                return Err(invalid());
            }
            if let Some(pre) = pre {
                sig.pre.insert(p.name.clone(), pre);
            }
            sig.transitions.insert(p.name.clone());
            if let Some(post) = post {
                sig.post.insert(p.name.clone(), post);
            }
            p.ty = before;
        } else if let Some(pre) = erase(&mut p.ty, &p.span)? {
            if p.pass == Pass::Inout {
                sig.post.insert(p.name.clone(), pre.clone());
            }
            sig.pre.insert(p.name.clone(), pre);
        }
    }
    Ok(sig)
}

pub(super) fn checkpoint(world: &World, i: &crate::ir::Instruction) -> bool {
    i.fallible
        || matches!(i.op, Op::Try(_) | Op::Indirect { .. })
        || matches!(&i.op, Op::Call { callee, .. } if world.functions.get(callee).is_none_or(|c|
            !c.effects.instances.is_empty() || c.effects.tail.is_some()))
}

impl Contracts {
    pub(super) fn prepare<'a>(
        &mut self,
        functions: impl IntoIterator<Item = &'a mut Function>,
        errors: &mut Vec<Diagnostic>,
    ) {
        // A dynamic slice carries a descriptor, whereas a length-indexed
        // destination projects directly into the caller's fixed layout.
        let functions: Vec<_> = functions.into_iter().collect();
        let mut views = BTreeSet::new();
        for f in &functions {
            for (index, p) in f.params.iter().enumerate() {
                if p.pass == Pass::Out && crate::seq::is_slice_type(&p.ty) {
                    views.insert((f.name.clone(), index));
                }
            }
        }
        for f in functions {
            match signature(f) {
                Ok(sig) if sig.refined() || !sig.out.is_empty() => {
                    if f.body.is_none() {
                        errors.push(refinements::error(
                            &f.span,
                            "a source contract requires a checked body",
                        ));
                    }
                    self.signatures.insert(f.name.clone(), sig);
                }
                Err(error) => errors.push(error),
                _ => {}
            }
            let Some(body) = &mut f.body else { continue };
            crate::parser::walk_exprs(body, &mut |e| match &mut e.kind {
                ExprKind::Call { callee, args, .. } => {
                    for (index, arg) in args.iter_mut().enumerate() {
                        if arg.pass == Pass::Out && arg.projections.is_empty() {
                            let view = matches!(&callee.kind, ExprKind::Name(n) if views.contains(&(n.clone(), index)));
                            if !view && let Err(error) = out_dest::project(&mut arg.expr) {
                                errors.push(error);
                            }
                            self.out_args.insert(site(&arg.expr.span));
                            arg.pass = Pass::Inout;
                        }
                    }
                }
                ExprKind::Unary(op, _) if op == OUT_STORAGE => self.storage = true,
                ExprKind::Block { statements, .. } => {
                    for statement in statements {
                        if let Statement::Let {
                            pat, ty, mutable, ..
                        } = statement
                        {
                            match erase(ty, &pat.span) {
                                Ok(Some(pred))
                                    if !*mutable && matches!(pat.kind, PatternKind::Bind(_)) =>
                                {
                                    self.locals.insert(site(&pat.span), pred);
                                }
                                Ok(Some(_)) => errors.push(refinements::error(
                                    &pat.span,
                                    "a refined local requires a single immutable binding",
                                )),
                                Err(error) => errors.push(error),
                                _ => {}
                            }
                        }
                    }
                }
                _ => {}
            });
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.signatures.is_empty()
            && !self.storage
            && self.locals.is_empty()
            && self.out_args.is_empty()
    }

    pub fn has_signature(&self, name: &str) -> bool {
        self.signatures.contains_key(name)
    }

    /// Raw host arguments have no checked call site to establish input
    /// predicates or provide a fresh destination. A refined result alone
    /// is safe since its producer has proved the postcondition.
    pub(crate) fn check_entry(&self, name: &str) -> Result<(), String> {
        if self
            .signatures
            .get(name)
            .is_some_and(|sig| !sig.out.is_empty() || !sig.pre.is_empty() || !sig.post.is_empty())
        {
            return Err(format!("'{name}' requires a checked Vesper caller"));
        }
        Ok(())
    }

    pub(crate) fn out_param(&self, f: &str, name: &str) -> bool {
        self.signatures.get(f).is_some_and(|s| s.out.contains(name))
    }
    pub(crate) fn out_argument(&self, span: &Span) -> bool {
        self.out_args.contains(&site(span))
    }

    pub(super) fn verify(&self, world: &World, program: &Program) -> Vec<Diagnostic> {
        let mut errors = vec![];
        if self.is_empty() {
            return errors;
        }
        for f in program.functions.values() {
            let sig = self.signatures.get(&f.name);
            let mut out = sig.is_some_and(|s| !s.out.is_empty());
            let mut refine = sig.is_some_and(Signature::refined);
            for i in f.blocks.iter().flat_map(|b| &b.instructions) {
                match &i.op {
                    Op::Read { root, .. }
                        if self.has_signature(root) && !f.locals.contains_key(root) =>
                    {
                        errors.push(refinements::error(
                            &i.span,
                            "a function with a source contract must be called directly",
                        ));
                    }
                    Op::Read { .. } if self.out_argument(&i.span) => out = true,
                    Op::Unary(op, _) if op == OUT_STORAGE => out = true,
                    Op::Bind { pattern, .. } if self.locals.contains_key(&site(&pattern.span)) => {
                        refine = true
                    }
                    Op::Call { callee, .. } => {
                        if let Some(called) = self.signatures.get(callee) {
                            out |= !called.out.is_empty();
                            refine |= called.refined();
                        }
                    }
                    _ => {}
                }
            }
            if out && let Err(error) = out_dest::verify(world, f) {
                errors.push(error);
                continue;
            }
            if refine && let Err(error) = refinements::verify(world, f) {
                errors.push(error);
            }
        }
        errors
    }
}
