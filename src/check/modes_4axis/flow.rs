use super::*;
mod calls;
use vesper_core::lifo::{BindingId, LifoState};

#[derive(Clone)]
struct Local {
    name: String,
    ty: Type,
    mode: ModeVec,
    ghost: bool,
    borrowed: bool,
    // A binding can strengthen the usage of an otherwise copyable type.
    // Nominal ownership is still checked by the place checker.
    restricted: bool,
    moved: bool,
    id: BindingId,
}

#[derive(Clone)]
struct Flow<'a> {
    schema: &'a Schema<'a>,
    checked: &'a Checked,
    locals: Vec<Local>,
    stack: LifoState,
    returned: bool,
    owner: &'a Function,
    result: i128,
    result_ty: Type,
    loop_entry: Option<LifoState>,
    loop_floor: usize,
    capture_from: usize,
    closed_ghost: bool,
    breaks: ModeVec,
    source_types: BTreeMap<(usize, usize), Type>,
}

fn signature(params: &[Param], result: &Type, effects: &Effects) -> Type {
    Type::Function {
        params: params.iter().map(|p| (p.pass, p.ty.clone())).collect(),
        result: Box::new(result.clone()),
        effects: effects.clone(),
        mode: Mode::Copy,
    }
}

fn restrictions(m: ModeVec) -> i128 {
    let mut bits = 0;
    if !m.is_portable() {
        bits |= MODE_PINNED;
    }
    if m.is_contended() {
        bits |= MODE_CONTENDED;
    }
    if m.is_lifo() {
        bits |= MODE_LIFO;
    }
    bits
}

fn order(span: &Span) -> Diagnostic {
    Diagnostic::new(ORDER_CODE, ORDER_ERROR, span.clone())
}

fn unconsumed(span: &Span) -> Diagnostic {
    const CODE: &str = "E0302";
    Diagnostic::new(
        CODE,
        "linear binding must be consumed on every path",
        span.clone(),
    )
}

fn reused(span: &Span) -> Diagnostic {
    const CODE: &str = "E0303";
    Diagnostic::new(CODE, "binding is unavailable for this use", span.clone())
}

fn mismatch(span: &Span) -> Diagnostic {
    Diagnostic::new(CODE, MISMATCH, span.clone())
}

fn leak(span: &Span) -> Diagnostic {
    Diagnostic::new(ghost::CODE, ghost::LEAK, span.clone())
}

fn effect(span: &Span) -> Diagnostic {
    Diagnostic::new(ghost::CODE, ghost::EFFECT, span.clone())
}

pub(super) fn validate(
    schema: &Schema<'_>,
    checked: &Checked,
    f: &Function,
) -> Result<(), Diagnostic> {
    let ghost = ghost::erased(&f.result);
    if ghost
        && (f.body.is_none()
            || f.effects != Effects::default()
            || f.params.iter().any(|p| p.pass == Pass::Inout))
    {
        return Err(effect(&f.span));
    }
    let Some(body) = &f.body else { return Ok(()) };
    let mut flow = Flow {
        schema,
        checked,
        locals: vec![],
        stack: LifoState::new(usize::MAX),
        returned: false,
        owner: f,
        result: schema.requirements(f, &f.result),
        result_ty: f.result.clone(),
        loop_entry: None,
        loop_floor: 0,
        capture_from: 0,
        closed_ghost: false,
        breaks: ModeVec::BOTTOM,
        source_types: BTreeMap::new(),
    };
    for g in &f.generics {
        if let Some(t) = schema.indices.get(&(&f.name, &g.name)) {
            flow.bind(&g.name, t, schema.mode(t), true, true, &f.span)?;
        }
    }
    for p in &f.params {
        let proof = ghost::erased(&p.ty);
        if !ghost && !proof && schema.ghost.contains(base(&p.ty).name()) {
            return Err(leak(&p.span));
        }
        let mode = schema.parameter_mode(f, &p.ty);
        if mode.is_lifo() && p.pass == Pass::Inout {
            return Err(order(&p.span));
        }
        flow.bind(
            &p.name,
            &p.ty,
            mode,
            ghost || proof,
            p.pass != Pass::Sink,
            &p.span,
        )?;
    }
    let mode = flow.expr(body, ghost, Pass::Sink)?;
    if !flow.returned {
        flow.exhaust(0, &body.span)?;
    }
    if !flow.stack.active().is_empty() {
        return Err(order(&body.span));
    }
    flow.check_type(body, &f.result)?;
    if conflict(mode, flow.result) {
        return Err(mismatch(&body.span));
    }
    Ok(())
}

impl Flow<'_> {
    fn check_type(&self, e: &Expr, expected: &Type) -> Result<(), Diagnostic> {
        if let ExprKind::Unary(op, x) = &e.kind
            && matches!(op.as_str(), GHOST_LET_OPERATOR | GHOST_ARG_OPERATOR)
        {
            return self.check_type(x, expected);
        }
        // A fresh constructor takes its indices from its target type.
        if matches!(e.kind, ExprKind::Struct { .. }) {
            return Ok(());
        }
        let actual = self.ty(e);
        if !self.schema.compatible(expected, actual) {
            return Err(indices::invalid(&e.span));
        }
        self.check_signature(expected, actual, &e.span)
    }

    fn check_signature(
        &self,
        expected: &Type,
        actual: &Type,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        if let (
            Type::Function {
                params: l,
                result: lr,
                ..
            },
            Type::Function {
                params: r,
                result: rr,
                ..
            },
        ) = (base(expected), base(actual))
        {
            if ghost::erased(lr) != ghost::erased(rr)
                || l.iter()
                    .zip(r)
                    .any(|((_, a), (_, b))| ghost::erased(a) != ghost::erased(b))
            {
                return Err(leak(span));
            }
            if conflict(self.schema.mode(rr), defaults(self.schema.mode(lr)))
                || l.iter().zip(r).any(|((_, a), (_, b))| {
                    conflict(self.schema.mode(a), defaults(self.schema.mode(b)))
                })
            {
                return Err(mismatch(span));
            }
        }
        Ok(())
    }

    fn ty(&self, e: &Expr) -> &Type {
        if let Some(t) = self.source_types.get(&(e.span.start, e.span.end)) {
            return t;
        }
        // The ordinary checker records a place as a whole, so a base like
        // `p` in `p.field` need not have an expression table entry.
        if let ExprKind::Name(n) = &e.kind
            && let Some(local) = self.local(n)
            && !matches!(local.ty, Type::Infer)
        {
            return &local.ty;
        }
        if let ExprKind::Field(parent, key) = &e.kind
            && let Some(field) = self.field(self.ty(parent).name(), key)
        {
            return field;
        }
        let site = (e.span.start, e.span.end);
        self.checked
            .expression_types
            .get(&site)
            .or_else(|| self.checked.world.types.get(&site))
            .unwrap_or(&Type::Infer)
    }

    fn bind(
        &mut self,
        name: &str,
        ty: &Type,
        mode: ModeVec,
        ghost: bool,
        borrowed: bool,
        span: &Span,
    ) -> Result<(), Diagnostic> {
        let id = BindingId(self.locals.len() as u32);
        if mode.is_lifo() && !borrowed {
            self.stack.acquire(id).map_err(|_| order(span))?;
        }
        self.locals.push(Local {
            name: name.to_owned(),
            ty: base(ty).clone(),
            mode,
            ghost,
            borrowed,
            restricted: !borrowed && annotation(ty) & (MODE_LINEAR | MODE_AFFINE) != 0,
            moved: false,
            id,
        });
        Ok(())
    }

    fn pattern(
        &mut self,
        pat: &Pattern,
        ty: &Type,
        mode: ModeVec,
        ghost: bool,
    ) -> Result<(), Diagnostic> {
        match &pat.kind {
            PatternKind::Bind(n) => self.bind(n, ty, mode, ghost, false, &pat.span)?,
            PatternKind::Constructor { name, fields, .. } => {
                for (key, p) in fields {
                    let field = self
                        .projected_field(ty, key)
                        .or_else(|| self.field(name, key).cloned())
                        .unwrap_or(Type::Infer);
                    let mut field_mode = self.schema.mode(&field);
                    if matches!(field, Type::Infer) {
                        // The prelude's tuple variants have no source ADT.
                        // Carry the restrictions of the injected payload.
                        field_mode = field_mode.join(axes(restrictions(mode)));
                    }
                    // A runtime match may bind a witness for later ghost use,
                    // but testing its value would choose a runtime arm.
                    if !ghost
                        && ghost::erased(&field)
                        && !matches!(p.kind, PatternKind::Wild | PatternKind::Bind(_))
                    {
                        return Err(leak(&p.span));
                    }
                    self.pattern(p, &field, field_mode, ghost || ghost::erased(&field))?;
                }
            }
            PatternKind::Tuple(parts) => {
                for (i, p) in parts.iter().enumerate() {
                    let ty = match base(ty) {
                        Type::Tuple(ts) => ts.get(i).unwrap_or(&Type::Infer),
                        _ => &Type::Infer,
                    };
                    self.pattern(p, ty, mode, ghost)?;
                }
            }
            _ if mode.is_lifo() => return Err(order(&pat.span)),
            _ => {}
        }
        Ok(())
    }

    fn field(&self, name: &str, key: &str) -> Option<&Type> {
        self.schema
            .adts
            .get(name)?
            .variants
            .iter()
            .flat_map(|v| &v.fields)
            .find(|f| f.name == key)
            .map(|f| &f.ty)
    }

    fn projected_field(&self, owner: &Type, key: &str) -> Option<Type> {
        let Type::Named(name, args) = base(owner) else {
            return None;
        };
        let adt = self.schema.adts.get(name.as_str())?;
        let vars = adt
            .generics
            .iter()
            .map(|p| p.name.clone())
            .zip(args.iter().cloned())
            .collect();
        Some(substitute(self.field(name, key)?, &vars))
    }

    fn local(&self, n: &str) -> Option<&Local> {
        self.locals.iter().rev().find(|l| l.name == n)
    }

    fn exhaust(&self, from: usize, span: &Span) -> Result<(), Diagnostic> {
        if self.locals[from..]
            .iter()
            .any(|l| l.restricted && !l.moved && l.mode.usage() == Usage::Linear)
        {
            return Err(unconsumed(span));
        }
        Ok(())
    }

    fn close(&mut self, mark: usize, span: &Span) -> Result<(), Diagnostic> {
        if !self.returned {
            self.exhaust(mark, span)?;
        }
        if self.stack.active().iter().any(|id| id.0 as usize >= mark) {
            return Err(order(span));
        }
        self.locals.truncate(mark);
        Ok(())
    }

    fn join(&mut self, paths: Vec<Self>, span: &Span) -> Result<(), Diagnostic> {
        for path in &paths {
            self.breaks = self.breaks.join(path.breaks);
        }
        let mut live = paths.into_iter().filter(|p| !p.returned);
        if let Some(first) = live.next() {
            for (l, a) in self.locals.iter_mut().zip(&first.locals) {
                l.moved = a.moved;
            }
            for p in live {
                if !first.stack.can_join(&p.stack) {
                    return Err(order(span));
                }
                for (l, b) in self.locals.iter_mut().zip(p.locals) {
                    if l.restricted && l.moved != b.moved && l.mode.usage() == Usage::Linear {
                        return Err(unconsumed(span));
                    }
                    l.moved |= b.moved;
                }
            }
            self.stack = first.stack;
        } else {
            self.returned = true;
            self.stack = LifoState::new(usize::MAX);
        }
        Ok(())
    }

    fn seal(&self, arg: &Arg, mode: ModeVec, span: &Span) -> Result<(), Diagnostic> {
        // Preserve the ownership checker's specific cause and related
        // locations when a live alias or an earlier move blocked transfer.
        const VIEW_ALIAS: &str = "E1531";
        const ALREADY_MOVED: &str = "E0303";
        const OVERLAP: &str = "E0301";
        if let Some(d) = self.checked.diagnostics.iter().find(|d| {
            d.span == arg.expr.span
                && matches!(d.code.as_str(), VIEW_ALIAS | ALREADY_MOVED | OVERLAP)
        }) {
            return Err(d.clone());
        }
        let mut heap = Heap::default();
        let root = self.schema.reachable(self.ty(&arg.expr), &mut heap);
        heap.nodes[root].mode = heap.nodes[root].mode.join(mode);
        let unique = arg.pass == Pass::Sink && mode.usage() != Usage::Copy;
        if let Some(place) = super::super::Place::from_expr(&arg.expr)
            && (self.local(&place.root).is_some_and(|l| l.borrowed)
                || !self
                    .checked
                    .world
                    .moves
                    .get(&(arg.expr.span.start, arg.expr.span.end))
                    .is_some_and(|moves| moves.contains(&place)))
        {
            heap.aliases.push(root);
        }
        if capsule::seal(&heap.nodes, root, unique, &heap.aliases).is_err() {
            return Err(Diagnostic::new(CODE, ISOLATION, span.clone()));
        }
        Ok(())
    }

    fn total(&self, name: &str, active: &mut BTreeSet<String>) -> bool {
        let Some(f) = self.schema.functions.get(name) else {
            return crate::numeric::wrapping_intrinsic(name).is_some();
        };
        let Some(body) = &f.body else { return false };
        if f.effects != Effects::default() || !active.insert(name.to_owned()) {
            return false;
        }
        let mut ok = true;
        crate::regions::visit_expr(body, &mut |e| {
            if !ok {
                return;
            }
            let site = (e.span.start, e.span.end);
            if self.checked.world.partial_ops.contains(&site)
                || self.checked.world.overflow_ops.contains(&site)
            {
                ok = false;
                return;
            }
            match &e.kind {
                ExprKind::Call { callee, .. } => {
                    ok = matches!(&callee.kind,ExprKind::Name(n) if self.total(n,active));
                }
                ExprKind::Try(_)
                | ExprKind::Handle { .. }
                | ExprKind::Loop(_)
                | ExprKind::For { .. }
                | ExprKind::Assign(..)
                | ExprKind::Index(..) => ok = false,
                _ => {}
            }
        });
        active.remove(name);
        ok
    }

    fn expr(&mut self, e: &Expr, ghost: bool, pass: Pass) -> Result<ModeVec, Diagnostic> {
        use ExprKind::*;
        let span = &e.span;
        let mut mode = self.schema.mode(self.ty(e));
        let site = (span.start, span.end);
        if ghost
            && (self.checked.world.partial_ops.contains(&site)
                || self.checked.world.overflow_ops.contains(&site)
                || matches!(
                    &e.kind,
                    Try(_)
                        | Handle { .. }
                        | Loop(_)
                        | For { .. }
                        | Assign(..)
                        | Index(..)
                        | Break(_)
                        | Continue
                )
                || matches!(&e.kind, Return(_)) && !ghost::erased(&self.result_ty))
        {
            return Err(effect(span));
        }
        match &e.kind {
            Literal(_) => {}
            Name(n) => {
                if matches!(n.as_str(), SEAL | OPEN) {
                    return Err(Diagnostic::new(CODE, ISOLATION, span.clone()));
                }
                if let Some(f) = self.schema.functions.get(n.as_str())
                    && self.local(n).is_none()
                {
                    if !ghost && ghost::erased(&f.result) {
                        return Err(leak(span));
                    }
                    self.source_types
                        .insert(site, signature(&f.params, &f.result, &f.effects));
                }
                if let Some(l) = self.local(n).cloned() {
                    mode = mode.join(l.mode);
                    if l.ghost && !ghost {
                        return Err(leak(span));
                    }
                    if ghost
                        && !l.ghost
                        && (self.closed_ghost
                            || pass == Pass::Inout
                            || pass == Pass::Sink
                                && (mode.usage() != Usage::Copy || mode.is_lifo()))
                    {
                        return Err(effect(span));
                    }
                    if mode.is_lifo() && !l.borrowed && !self.stack.active().contains(&l.id) {
                        return Err(order(span));
                    }
                    if mode.is_lifo() && pass != Pass::In {
                        if l.borrowed || pass != Pass::Sink {
                            return Err(order(span));
                        }
                        let id = l.id;
                        self.stack.release(id).map_err(|_| order(span))?;
                    }
                    if mode.is_contended() && pass == Pass::Inout {
                        return Err(mismatch(span));
                    }
                    if l.restricted {
                        let id = l.id.0 as usize;
                        if l.moved
                            || pass == Pass::Sink && id < self.loop_floor.max(self.capture_from)
                        {
                            return Err(reused(span));
                        }
                        if pass == Pass::Sink {
                            self.locals[id].moved = true;
                        }
                    }
                }
            }
            Block { statements, tail } => {
                let mark = self.locals.len();
                for st in statements {
                    match st {
                        Statement::Let {
                            pat,
                            ty,
                            value,
                            mutable,
                        } => {
                            let proof = ghost || ghost::marked(value, GHOST_LET_OPERATOR);
                            let actual = self.expr(value, proof, Pass::Sink)?;
                            self.schema.application(ty, &value.span)?;
                            self.schema
                                .check_index_type(&self.owner.name, ty, &value.span)?;
                            self.check_type(value, ty)?;
                            let m = actual.join(self.schema.mode(ty));
                            if conflict(m, annotation(ty)) {
                                return Err(mismatch(&value.span));
                            }
                            if *mutable && m.is_lifo() {
                                return Err(order(&value.span));
                            }
                            let binding_ty = if matches!(ty, Type::Infer) {
                                self.ty(value).clone()
                            } else {
                                ty.clone()
                            };
                            self.pattern(pat, &binding_ty, m, proof)?;
                        }
                        Statement::Expr(x) => {
                            // A standalone ghost block has its own ownership
                            // scope. Only witnesses can cross into it.
                            let outer = self.closed_ghost;
                            self.closed_ghost |= ghost::marked(x, GHOST_EXPR_OPERATOR);
                            let m = self.expr(x, ghost || self.closed_ghost, Pass::Sink)?;
                            self.closed_ghost = outer;
                            if m.is_lifo() {
                                return Err(order(&x.span));
                            }
                        }
                    }
                    if self.returned {
                        break;
                    }
                }
                if !self.returned
                    && let Some(t) = tail
                {
                    mode = mode.join(self.expr(t, ghost, pass)?);
                    self.source_types.insert(site, self.ty(t).clone());
                }
                self.close(mark, span)?;
            }
            Unary(op, x) => {
                if op == GHOST_EXPR_OPERATOR && !ghost {
                    return Err(leak(span));
                }
                mode = mode.join(self.expr(x, ghost, pass)?);
                self.source_types.insert(site, self.ty(x).clone());
            }
            Binary(op, x, bits) if op == MODE_SPEC_TYPE => {
                let m = self.expr(x, ghost, pass)?;
                if let Literal(crate::ast::Literal::Int(mask)) = bits.kind {
                    if conflict(m, mask) {
                        return Err(mismatch(span));
                    }
                    mode = m.join(axes(mask));
                    self.source_types.insert(site, self.ty(x).clone());
                }
            }
            Call {
                callee,
                types,
                args,
            } => {
                mode = mode.join(self.call(e, callee, types, args, ghost)?);
            }
            Struct { name, fields } => {
                if name == CAPSULE {
                    return Err(Diagnostic::new(CODE, ISOLATION, span.clone()));
                }
                if !ghost && self.schema.ghost.contains(name.as_str()) {
                    return Err(leak(span));
                }
                mode = mode.join(self.schema.mode(&Type::named(name)));
                for (key, x) in fields {
                    let field = self.field(name, key);
                    let proof = field.is_some_and(ghost::erased);
                    let required =
                        field.map_or(0, |t| annotation(t) | defaults(self.schema.mode(t)));
                    let m = self.expr(x, ghost || proof, Pass::Sink)?;
                    if m.is_lifo() || conflict(m, required) {
                        return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, span.clone()));
                    }
                    if !proof {
                        mode = mode.join(m);
                    }
                }
            }
            Tuple(items) => {
                for item in items {
                    let m = self.expr(item, ghost, Pass::Sink)?;
                    if m.is_lifo() {
                        return Err(Diagnostic::new(FIELD_CODE, FIELD_ERROR, span.clone()));
                    }
                    mode = mode.join(m);
                }
            }
            Field(x, key) => {
                let m = self.expr(x, ghost, Pass::In)?;
                if m.is_contended() {
                    if pass == Pass::Inout {
                        return Err(mismatch(span));
                    }
                    if mode.usage() != Usage::Copy {
                        mode = mode.as_contended();
                    }
                }
                if let Some(field) = self.projected_field(self.ty(x), key) {
                    if !ghost && ghost::erased(&field) {
                        return Err(leak(span));
                    }
                    mode = mode.join(self.schema.mode(&field));
                    self.source_types.insert(site, field);
                }
            }
            Assign(_, x, y) => {
                let dest = self.expr(x, ghost, Pass::Inout)?;
                let actual = self.expr(y, ghost, Pass::Sink)?;
                if actual.is_lifo() {
                    return Err(order(span));
                }
                if conflict(actual, defaults(dest)) {
                    return Err(mismatch(span));
                }
                self.check_type(y, self.ty(x))?;
            }
            Binary(op, x, y) if matches!(op.as_str(), "&&" | "||") => {
                self.expr(x, ghost, Pass::In)?;
                let mut right = self.clone();
                right.expr(y, ghost, Pass::In)?;
                self.join(vec![self.clone(), right], span)?;
            }
            Index(x, y) => {
                self.expr(
                    x,
                    ghost,
                    if pass == Pass::Inout {
                        Pass::Inout
                    } else {
                        Pass::In
                    },
                )?;
                self.expr(y, ghost, Pass::In)?;
                if let Some(element) = crate::seq::elem(base(self.ty(x))) {
                    mode = mode.join(self.schema.mode(element));
                }
            }
            Binary(_, x, y)
            | Range {
                start: x, end: y, ..
            } => {
                self.expr(x, ghost, Pass::In)?;
                self.expr(y, ghost, Pass::In)?;
            }
            If {
                condition,
                then,
                otherwise,
            } => {
                self.expr(condition, ghost, Pass::In)?;
                let mut yes = self.clone();
                let mut no = self.clone();
                mode = mode.join(yes.expr(then, ghost, pass)?);
                if let Some(other) = otherwise {
                    mode = mode.join(no.expr(other, ghost, pass)?);
                    if !yes.returned && !no.returned {
                        yes.check_type(then, no.ty(other))?;
                        no.check_signature(yes.ty(then), no.ty(other), &other.span)?;
                    }
                    let t = if yes.returned {
                        no.ty(other)
                    } else {
                        yes.ty(then)
                    };
                    self.source_types.insert(site, t.clone());
                }
                self.join(vec![yes, no], span)?;
            }
            Match { value, arms } => {
                let m = self.expr(value, ghost, Pass::Sink)?;
                let mut paths = vec![];
                let mut first = None;
                for (pat, arm) in arms {
                    let mut path = self.clone();
                    path.pattern(pat, self.ty(value), m, ghost)?;
                    mode = mode.join(path.expr(arm, ghost, pass)?);
                    if !path.returned {
                        if let Some((t, previous)) = &first {
                            path.check_signature(path.ty(arm), t, previous)?;
                            path.check_type(arm, t)?;
                        } else {
                            first = Some((path.ty(arm).clone(), arm.span.clone()));
                        }
                        self.source_types.insert(site, path.ty(arm).clone());
                    }
                    path.close(self.locals.len(), span)?;
                    paths.push(path);
                }
                self.join(paths, span)?;
            }
            Closure {
                params,
                body,
                result,
                ..
            } => {
                let mut nested = self.clone();
                nested.stack = LifoState::new(usize::MAX);
                nested.result = self.schema.requirements(self.owner, result);
                nested.result_ty = result.clone();
                nested.loop_entry = None;
                nested.capture_from = self.locals.len();
                nested.loop_floor = 0;
                for name in free_names(e) {
                    if let Some(l) = self.local(&name) {
                        if l.mode.is_lifo() && !l.borrowed {
                            return Err(order(span));
                        }
                        mode = mode.join(l.mode);
                    }
                }
                for p in params {
                    nested.bind(
                        &p.name,
                        &p.ty,
                        self.schema.mode(&p.ty),
                        ghost || ghost::erased(&p.ty),
                        p.pass != Pass::Sink,
                        &p.span,
                    )?;
                }
                let actual = nested.expr(body, ghost || ghost::erased(result), Pass::Sink)?;
                if !nested.returned {
                    nested.exhaust(nested.capture_from, &body.span)?;
                }
                let ret = if matches!(result, Type::Infer) {
                    nested.ty(body)
                } else {
                    result
                };
                let mut ret = ret.clone();
                if matches!(result, Type::Infer) {
                    let bits = restrictions(actual);
                    if bits != 0 {
                        ret = Type::Named(MODE_SPEC_TYPE.into(), vec![ret, Type::IntLiteral(bits)]);
                    }
                }
                self.source_types
                    .insert(site, signature(params, &ret, &Effects::default()));
                if conflict(actual, nested.result) {
                    return Err(mismatch(span));
                }
                if !nested.stack.active().is_empty() {
                    return Err(order(span));
                }
            }
            Try(x) => {
                self.expr(x, ghost, Pass::Sink)?;
                self.exhaust(self.capture_from, span)?;
                if !self.stack.active().is_empty() {
                    return Err(order(span));
                }
            }
            Return(x) => {
                if let Some(x) = x {
                    let actual = self.expr(x, ghost, Pass::Sink)?;
                    if conflict(actual, self.result) {
                        return Err(mismatch(span));
                    }
                    self.check_type(x, &self.result_ty)?;
                }
                self.exhaust(self.capture_from, span)?;
                if !self.stack.active().is_empty() {
                    return Err(order(span));
                }
                self.returned = true;
            }
            Break(_) | Continue => {
                if let Break(Some(x)) = &e.kind {
                    let m = self.expr(x, ghost, Pass::Sink)?;
                    if m.is_lifo() {
                        return Err(order(span));
                    }
                    self.breaks = self.breaks.join(m);
                }
                self.exhaust(self.loop_floor, span)?;
                if self
                    .loop_entry
                    .as_ref()
                    .is_some_and(|entry| !entry.can_join(&self.stack))
                {
                    return Err(order(span));
                }
                self.returned = true;
            }
            Loop(body) | For { body, .. } => {
                if let For { iter, .. } = &e.kind {
                    self.expr(iter, ghost, Pass::In)?;
                }
                let mut path = self.clone();
                path.loop_entry = Some(self.stack.clone());
                path.loop_floor = self.locals.len();
                path.breaks = ModeVec::BOTTOM;
                path.expr(body, ghost, Pass::Sink)?;
                mode = mode.join(path.breaks);
                if !path.returned && !path.stack.can_join(&self.stack) {
                    return Err(order(span));
                }
            }
            Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => {
                if let Some((_, x)) = state {
                    self.expr(x, ghost, Pass::Sink)?;
                }
                self.expr(body, ghost, Pass::Sink)?;
                let mut paths = vec![];
                for clause in std::iter::once(ret.as_ref()).chain(ops) {
                    let mut path = self.clone();
                    mode = mode.join(path.expr(&clause.body, ghost, pass)?);
                    paths.push(path);
                }
                self.join(paths, span)?;
            }
        }
        Ok(mode)
    }
}
