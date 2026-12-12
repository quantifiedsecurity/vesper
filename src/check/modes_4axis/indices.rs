//! Refinement arguments occupy generic positions in source, but are values.
//! Reify function indices as ordinary scalar parameters in the proof world.
//! Runtime projection removes both the binders and their applications.
use super::*;

pub(super) fn invalid(span: &Span) -> Diagnostic {
    Diagnostic::new(ghost::CODE, ghost::INDEX_MESSAGE, span.clone())
}

pub(super) fn term(t: &Type, span: &Span) -> Option<Expr> {
    match t {
        Type::Named(n, args) if n == GHOST_INDEX_EXPR => {
            if let [Type::PartITerm(expr)] = args.as_slice()
                && let PartITerm::Expr(x) = expr.as_ref()
            {
                Some(x.clone())
            } else {
                None
            }
        }
        Type::Named(n, args) if args.is_empty() => {
            let kind = if let Ok(v) = n.parse::<i128>() {
                ExprKind::Literal(Literal::Int(v))
            } else {
                ExprKind::Name(n.clone())
            };
            Some(Expr {
                kind,
                span: span.clone(),
            })
        }
        _ => None,
    }
}

pub(super) fn check_term(s: &Schema<'_>, owner: &str, ty: &Type, e: &Expr) -> bool {
    match &e.kind {
        ExprKind::Name(n) => {
            s.indices.get(&(owner, n)).is_some_and(|k| *k == ty)
                || s.functions.get(owner).is_some_and(|f| {
                    f.params
                        .iter()
                        .any(|p| p.name == *n && base(&p.ty) == ty && p.pass != Pass::Inout)
                })
        }
        ExprKind::Literal(Literal::Int(i)) => {
            crate::numeric::IntegerKind::from_type(ty).is_some_and(|k| k.fits(*i))
        }
        ExprKind::Literal(Literal::Bool(_)) => ty.name() == "bool",
        ExprKind::Binary(op, l, r) => {
            matches!(op.as_str(), "+" | "-" | "*" | "&" | "|" | "^")
                && crate::numeric::is_integer_name(ty.name())
                && check_term(s, owner, ty, l)
                && check_term(s, owner, ty, r)
        }
        ExprKind::Call { callee, args, .. } if args.len() == 1 => {
            let ExprKind::Name(name) = &callee.kind else {
                return false;
            };
            s.functions.get(name.as_str()).is_some_and(|m|
                m.result.name() == GHOST_MEASURE_TYPE && base(&m.result) == ty &&
                matches!(&args[0].expr.kind, ExprKind::Name(n) if s.functions.get(owner).is_some_and(|f|
                    f.params.iter().any(|p| &p.name == n && base(&p.ty) == base(&m.params[0].ty)))))
        }
        _ => false,
    }
}

pub(super) fn instantiate(ty: &Type, vars: &BTreeMap<String, Type>) -> Type {
    match ty {
        Type::PartITerm(term_expr) => {
            let PartITerm::Expr(x) = term_expr.as_ref() else {
                return ty.clone();
            };
            let mut x = x.clone();
            crate::parser::walk_exprs(&mut x, &mut |e| {
                if let ExprKind::Name(n) = &e.kind
                    && let Some(t) = vars.get(n)
                    && let Some(value) = term(t, &e.span)
                {
                    *e = value;
                }
            });
            Type::part_i_expr(x)
        }
        Type::Named(n, args) if !args.is_empty() => Type::Named(
            n.clone(),
            args.iter().map(|t| instantiate(t, vars)).collect(),
        ),
        Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| instantiate(t, vars)).collect()),
        _ => substitute(ty, vars),
    }
}

fn canonical(t: &Type) -> Type {
    let mut value = t.clone();
    if let Type::Named(name, args) = &mut value
        && name == GHOST_INDEX_EXPR
        && let [Type::PartITerm(term)] = args.as_mut_slice()
        && let PartITerm::Expr(x) = term.as_mut()
    {
        crate::parser::walk_exprs(x, &mut |e| {
            e.span.start = 0;
            e.span.end = 0;
        });
        match &x.kind {
            ExprKind::Name(n) => return Type::named(n),
            ExprKind::Literal(Literal::Int(n)) => return Type::named(&n.to_string()),
            _ => {}
        }
    }
    value
}

impl Schema<'_> {
    // Equality of index expressions is independent of source offsets.
    // At a call the formal indices have already been instantiated.
    pub(super) fn compatible(&self, expected: &Type, actual: &Type) -> bool {
        if !self.indexed {
            return true;
        }
        match (base(expected), base(actual)) {
            (Type::Named(n, left), Type::Named(m, right)) if n == m => {
                left.iter().enumerate().all(|(i, l)| {
                    if self.index_at(n, i).is_some() {
                        right.get(i).is_some_and(|r| canonical(l) == canonical(r))
                    } else {
                        right.get(i).is_none_or(|r| self.compatible(l, r))
                    }
                })
            }
            (Type::Tuple(left), Type::Tuple(right)) => {
                left.iter().zip(right).all(|(a, b)| self.compatible(a, b))
            }
            _ => true,
        }
    }

    pub(super) fn index_at(&self, name: &str, i: usize) -> Option<&Type> {
        if name == crate::seq::SLICE_TYPE && i == 1 {
            static LENGTH: std::sync::LazyLock<Type> =
                std::sync::LazyLock::new(|| Type::named("usize"));
            return Some(&LENGTH);
        }
        let param = self
            .adts
            .get(name)
            .and_then(|a| a.generics.get(i))
            .or_else(|| self.functions.get(name).and_then(|f| f.generics.get(i)))?;
        self.indices.get(&(name, param.name.as_str())).copied()
    }

    pub(super) fn check_index_type(
        &self,
        owner: &str,
        t: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        match base(t) {
            Type::Named(name, args) => {
                if let Some(adt) = self.adts.get(name.as_str())
                    && adt
                        .generics
                        .iter()
                        .any(|p| self.indices.contains_key(&(name, &p.name)))
                    && args.len() != adt.generics.len()
                {
                    return Err(invalid(span));
                }
                for (i, arg) in args.iter().enumerate() {
                    if let Some(ty) = self.index_at(name, i) {
                        if !term(arg, span).is_some_and(|x| check_term(self, owner, ty, &x)) {
                            return Err(invalid(span));
                        }
                    } else {
                        if arg.name() == GHOST_INDEX_EXPR {
                            return Err(invalid(span));
                        }
                        self.check_index_type(owner, arg, span)?;
                    }
                }
            }
            Type::Function { params, result, .. } => {
                for (_, p) in params {
                    self.check_index_type(owner, p, span)?;
                }
                self.check_index_type(owner, result, span)?;
            }
            Type::Tuple(ts) => {
                for ty in ts {
                    self.check_index_type(owner, ty, span)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

pub(super) fn validate(s: &Schema<'_>) -> Result<(), Diagnostic> {
    if !s.indexed {
        return Ok(());
    }
    for (&(owner, _), ty) in &s.indices {
        if !crate::numeric::is_integer_name(ty.name()) && ty.name() != "bool" {
            if let Some(f) = s.functions.get(owner) {
                return Err(invalid(&f.span));
            }
            if let Some(adt) = s.adts.get(owner) {
                return Err(invalid(&adt.span));
            }
        }
    }
    for adt in s.adts.values() {
        for field in adt.variants.iter().flat_map(|v| &v.fields) {
            s.check_index_type(&adt.name, &field.ty, &adt.span)?;
        }
    }
    for f in s.functions.values() {
        let mut names = BTreeSet::new();
        for p in &f.generics {
            if !names.insert(&p.name) {
                return Err(invalid(&f.span));
            }
        }
        for p in &f.params {
            if s.indices.contains_key(&(&f.name, &p.name)) {
                return Err(invalid(&p.span));
            }
            s.check_index_type(&f.name, &p.ty, &p.span)?;
        }
        s.check_index_type(&f.name, &f.result, &f.span)?;
    }
    Ok(())
}

fn strip_type(s: &Schema<'_>, t: &mut Type) {
    match t {
        Type::Named(name, args) => {
            let mut i = 0;
            args.retain_mut(|arg| {
                let keep = s.index_at(name, i).is_none();
                i += 1;
                if keep {
                    strip_type(s, arg);
                }
                keep
            });
        }
        Type::Tuple(ts) => ts.iter_mut().for_each(|t| strip_type(s, t)),
        Type::Function { params, result, .. } => {
            for (_, ty) in params {
                strip_type(s, ty);
            }
            strip_type(s, result);
        }
        _ => {}
    }
}

pub(in crate::check) fn project(m: &mut Module, s: &Schema<'_>, runtime: bool) {
    for item in &mut m.items {
        let fs = match item {
            Item::Adt(a) => {
                a.generics
                    .retain(|p| !s.indices.contains_key(&(&a.name, &p.name)));
                for field in a.variants.iter_mut().flat_map(|v| &mut v.fields) {
                    strip_type(s, &mut field.ty);
                }
                continue;
            }
            Item::Function(f) => std::slice::from_mut(f.as_mut()),
            Item::Impl { methods, .. } => methods.as_mut_slice(),
            Item::Trait(t) => t.methods.as_mut_slice(),
            Item::Conformance(c) => c.methods.as_mut_slice(),
            Item::Effect(e) => e.ops.as_mut_slice(),
        };
        for f in fs {
            f.generics.retain(|g| {
                let Some(ty) = s.indices.get(&(&f.name, &g.name)) else {
                    return true;
                };
                if !runtime {
                    f.params.push(Param {
                        name: g.name.clone(),
                        ty: (*ty).clone(),
                        pass: Pass::In,
                        projections: vec![],
                        projection_passes: vec![],
                        span: f.span.clone(),
                    });
                }
                false
            });
            for p in &mut f.params {
                strip_type(s, &mut p.ty);
            }
            strip_type(s, &mut f.result);
            let Some(body) = &mut f.body else { continue };
            crate::parser::walk_exprs(body, &mut |e| match &mut e.kind {
                ExprKind::Block { statements, .. } => {
                    for st in statements {
                        if let Statement::Let { ty, .. } = st {
                            strip_type(s, ty);
                        }
                    }
                }
                ExprKind::Closure { params, result, .. } => {
                    for p in params {
                        strip_type(s, &mut p.ty);
                    }
                    strip_type(s, result);
                }
                ExprKind::Call {
                    callee,
                    types,
                    args,
                } => {
                    let name = match &callee.kind {
                        ExprKind::Name(n) | ExprKind::Field(_, n) => n.as_str(),
                        _ => "",
                    };
                    let mut i = 0;
                    types.retain_mut(|t| {
                        let index = s.index_at(name, i).is_some();
                        i += 1;
                        if index {
                            // Bare indices are represented as type names, with
                            // no span. Give each its own typing site inside the
                            // brackets, distinct from the call's result type.
                            let site = callee.span.end..callee.span.end + i;
                            if !runtime && let Some(expr) = term(t, &site) {
                                args.push(Arg {
                                    pass: Pass::In,
                                    explicit: true,
                                    expr,
                                    projections: vec![],
                                });
                            }
                        } else {
                            strip_type(s, t);
                        }
                        !index
                    });
                }
                _ => {}
            });
        }
    }
}
