use super::*;

impl Flow<'_> {
    pub(super) fn call(
        &mut self,
        e: &Expr,
        callee: &Expr,
        types: &[Type],
        args: &[Arg],
        ghost: bool,
    ) -> Result<ModeVec, Diagnostic> {
        let span = &e.span;
        for t in types {
            self.schema.application(t, span)?;
        }
        let site = (span.start, span.end);
        let mut receiver = None;
        let (name, f) = match &callee.kind {
            ExprKind::Name(n) if self.local(n).is_none() => {
                (n.as_str(), self.schema.functions.get(n.as_str()).copied())
            }
            ExprKind::Field(x, n) => {
                let method = self
                    .schema
                    .methods
                    .get(&(base(self.ty(x)).name(), n.as_str()))
                    .copied();
                if method.is_some() {
                    receiver = Some(x.as_ref());
                }
                (n.as_str(), method)
            }
            _ => ("", None),
        };
        if ghost && !self.total(name, &mut BTreeSet::new()) {
            return Err(effect(span));
        }
        use crate::seq::SeqOp;
        let constructor = f.is_none() && self.checked.world.constructor(name).is_some();
        let mut mode = ModeVec::BOTTOM;
        let mut element = None;
        if let ExprKind::Field(x, method) = &callee.kind
            && f.is_none()
            && let Some(op) = crate::seq::resolve(method, Some(base(self.ty(x))))
        {
            self.expr(x, ghost, op.receiver_pass())?;
            if matches!(
                op,
                SeqOp::Get
                    | SeqOp::SliceGet
                    | SeqOp::TryGet
                    | SeqOp::Last
                    | SeqOp::Pop
                    | SeqOp::AsSlice
                    | SeqOp::SubSlice
            ) && let Some(t) = crate::seq::elem(base(self.ty(x)))
            {
                mode = mode.join(axes(restrictions(self.schema.mode(t))));
            }
            if matches!(
                op,
                SeqOp::Push
                    | SeqOp::Set
                    | SeqOp::SliceSet
                    | SeqOp::TrySet
                    | SeqOp::Resize
                    | SeqOp::Fill
                    | SeqOp::Extend
            ) {
                element = crate::seq::elem(base(self.ty(x))).map(|t| self.schema.mode(t));
            }
        } else if receiver.is_none() && !matches!(name, SEAL | OPEN) {
            self.expr(callee, ghost, Pass::In)?;
        }
        let primitive = if f.is_none() {
            crate::seq::resolve(name, None)
        } else {
            None
        };
        let mut destination = ModeVec::BOTTOM;
        let mut vars = self
            .checked
            .world
            .calls
            .get(&site)
            .cloned()
            .unwrap_or_default();
        if let Some(f) = f {
            for (i, p) in f.generics.iter().enumerate() {
                if let Some(index) = self.schema.index_at(name, i) {
                    let t = types.get(i).ok_or_else(|| indices::invalid(span))?;
                    let term = indices::term(t, span).ok_or_else(|| indices::invalid(span))?;
                    let local = matches!(&term.kind,ExprKind::Name(n) if self.local(n).is_some_and(|l|l.ghost && base(&l.ty)==index));
                    if !local && !indices::check_term(self.schema, &self.owner.name, index, &term) {
                        return Err(indices::invalid(span));
                    }
                    self.expr(&term, true, Pass::In)?;
                    vars.insert(p.name.clone(), t.clone());
                } else if let Some(t) = types.get(i) {
                    vars.insert(p.name.clone(), t.clone());
                }
                if let Some(t) = vars.get(&p.name)
                    && conflict(
                        self.schema.parameter_mode(self.owner, t),
                        self.schema.bound(name, &p.name),
                    )
                {
                    let site = if i < types.len() {
                        span
                    } else {
                        f.params
                            .iter()
                            .skip(usize::from(receiver.is_some()))
                            .zip(args)
                            .find(|(formal, _)| type_mentions(&formal.ty, &p.name))
                            .map_or(span, |(_, a)| &a.expr.span)
                    };
                    return Err(mismatch(site));
                }
            }
        }
        let signature = if let Some(f) = f {
            signature(&f.params, &f.result, &f.effects)
        } else {
            self.ty(callee).clone()
        };
        let (params, result) = match base(&signature) {
            Type::Function { params, result, .. } => (params.as_slice(), Some(result.as_ref())),
            _ => (&[][..], None),
        };
        for (i, (arg, x)) in receiver
            .map(|x| (None, x))
            .into_iter()
            .chain(args.iter().map(|a| (Some(a), &a.expr)))
            .enumerate()
        {
            let p = params.get(i);
            let proof = ghost::marked(x, GHOST_ARG_OPERATOR);
            if proof != p.is_some_and(|(_, t)| ghost::erased(t)) {
                return Err(leak(&x.span));
            }
            let pass = if constructor {
                Pass::Sink
            } else {
                p.map_or_else(|| arg.map_or(Pass::In, |a| a.pass), |(pass, _)| *pass)
            };
            let m = self.expr(x, ghost || proof, pass)?;
            if let Some(elem) = element
                && i + 1 == args.len()
                && conflict(m, defaults(elem))
            {
                return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, x.span.clone()));
            }
            if matches!(primitive, Some(SeqOp::Swap | SeqOp::Replace)) {
                if i == 0 {
                    destination = m;
                    if primitive == Some(SeqOp::Replace) {
                        mode = mode.join(m);
                    }
                } else if conflict(m, defaults(destination))
                    || (primitive == Some(SeqOp::Swap) && conflict(destination, defaults(m)))
                {
                    return Err(mismatch(&x.span));
                }
            }
            if constructor || matches!(name, crate::fip::BOX_NEW | crate::fip::BOX_NEW_IN_CALLER) {
                if m.is_lifo() {
                    return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, x.span.clone()));
                }
                mode = mode.join(m);
            }
            if name == SEAL
                && let Some(arg) = arg
            {
                self.seal(arg, m, span)?;
            }
            if name == OPEN
                && let Type::Named(_, payload) = base(self.ty(x))
                && let Some(t) = payload.first()
            {
                mode = mode.join(self.schema.mode(t));
                self.source_types.insert(site, t.clone());
            }
            let Some((_, formal)) = p else {
                if pass == Pass::Sink && m.is_lifo() {
                    return Err(order(span));
                }
                continue;
            };
            let required = f.map_or_else(
                || annotation(formal) | defaults(self.schema.mode(formal)),
                |f| self.schema.requirements(f, formal),
            );
            if pass == Pass::Sink
                && m.is_lifo()
                && !(self.schema.mode(formal).is_lifo() || required & MODE_LIFO != 0)
            {
                return Err(order(span));
            }
            if conflict(m, required) {
                return Err(mismatch(&x.span));
            }
            if let Some(f) = f {
                for g in &f.generics {
                    if type_mentions(formal, &g.name) && type_mentions(&f.result, &g.name) {
                        mode = mode.join(m);
                    }
                }
            }
            self.check_type(x, &indices::instantiate(formal, &vars))?;
        }
        if let Some(result) = result {
            if !ghost && ghost::erased(result) {
                return Err(leak(span));
            }
            let t = indices::instantiate(result, &vars);
            mode = mode.join(self.schema.mode(&t));
            if let Some(f) = f {
                mode = mode.join(axes(self.schema.bound(name, base(&f.result).name())));
            }
            self.source_types.insert(site, t);
        }
        Ok(mode)
    }
}
