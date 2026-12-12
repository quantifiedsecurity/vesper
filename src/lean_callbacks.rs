//! Represent a suspended callback by a code tag and its immutable captures. Invocation
//! dictionaries are supplied at poll time, so moving a frame across handlers
//! does not capture the construction-time effect environment.
use crate::{
    ast::*,
    check::World,
    ir::{self, Op},
};
use std::collections::{BTreeMap, BTreeSet};

pub(super) const INVOKE: &str = "$generator_invoke_";
pub(super) const NAMED: &str = "$generator_named_";
pub(super) const CALL: &str = "call";
pub(super) const CODE: &str = "$generator_code_";

type Site = (usize, usize);

struct Carrier {
    row: Effects,
    name: String,
    functions: BTreeSet<String>,
}

struct Capture {
    constructor: String,
    frame: String,
    row: String,
    parameter: usize,
    arrow: Type,
    result: Type,
    slot: String,
    /// The frame holds the callback itself rather than an `Option` of it.
    direct: bool,
    carriers: Vec<Carrier>,
    lifted: BTreeMap<String, Function>,
    construction: BTreeMap<Site, (usize, String)>,
    indirect: BTreeSet<Site>,
}

fn site(s: &Span) -> Site {
    (s.start, s.end)
}
fn has_open_or_function_type(t: &Type) -> bool {
    match t {
        Type::Function { .. } | Type::Infer | Type::Row(_) => true,
        Type::Tuple(ts) | Type::Named(_, ts) => ts.iter().any(has_open_or_function_type),
        _ => false,
    }
}

impl Capture {
    fn carries_arrow(&self, t: &Type) -> bool {
        t == &self.arrow
            || matches!(t, Type::Named(_, ts) | Type::Tuple(ts) if ts.iter().any(|t|self.carries_arrow(t)))
    }
    /// Trace the callback through the slot take, tuple pattern and local
    /// bindings. Another function with the same arrow type is not its code.
    fn validate_poll(&self, world: &World, f: &ir::FunctionIr) -> Result<(), String> {
        let receiver = &f.params[0].name;
        let instructions = f.blocks.iter().flat_map(|b| &b.instructions);
        let mut values = BTreeSet::new();
        let mut locals = BTreeSet::new();
        loop {
            let before = (values.len(), locals.len());
            for i in instructions.clone() {
                if let Op::Bind { pattern, value } = &i.op
                    && values.contains(value)
                {
                    locals.extend(pattern_names(pattern));
                }
                if !self.carries_arrow(&i.ty) {
                    continue;
                }
                let from_slot = match &i.op {
                    Op::Read { root, path, .. } => {
                        (root == receiver && path.as_slice() == std::slice::from_ref(&self.slot))
                            || (path.is_empty() && locals.contains(root))
                    }
                    Op::Seq {
                        op: crate::seq::SeqOp::Replace,
                        args,
                    } => {
                        matches!(args.as_slice(), [old,new] if values.contains(&old.value) && values.contains(&new.value))
                    }
                    Op::Data(name, fields) => {
                        matches!(name.as_str(), "Option::None" | "Option::Some")
                            && fields.iter().all(|(_, v)| values.contains(v))
                    }
                    Op::Tuple(items) => items
                        .iter()
                        .all(|v| !self.carries_arrow(&f.values[v]) || values.contains(v)),
                    _ => false,
                };
                if from_slot {
                    values.insert(i.dest);
                }
            }
            if before == (values.len(), locals.len()) {
                break;
            }
        }
        for i in instructions {
            let supported = match &i.op {
                Op::Write { place, value, .. } if self.carries_arrow(&f.values[value]) => {
                    values.contains(value) && place == &format!("{receiver}.{}", self.slot)
                }
                Op::Indirect { callee, .. } if f.values.get(callee) == Some(&self.arrow) => {
                    values.contains(callee)
                }
                Op::Call { callee, args, .. } => {
                    !args
                        .iter()
                        .any(|arg| self.carries_arrow(&f.values[&arg.value]))
                        && !self.carries_arrow(&i.ty)
                        && world.functions.get(callee).is_none_or(|target| {
                            world.calls.get(&site(&i.span)).map_or_else(
                                || target.effects.tail.is_none(),
                                |vars| substitute_effects(&target.effects, vars).tail.is_none(),
                            )
                        })
                }
                _ => !self.carries_arrow(&i.ty) || values.contains(&i.dest),
            };
            if !supported {
                return Err(format!(
                    "Lean extraction cannot trace the residual callback in {} to its saved frame slot",
                    f.name
                ));
            }
        }
        Ok(())
    }
    fn find(world: &World, f: &Function) -> Option<Self> {
        let [generic] = f.generics.as_slice() else {
            return None;
        };
        let frame = world.adts.get(f.result.name())?;
        if !matches!(frame.generics.as_slice(),[row] if row.row && row.name==generic.name) {
            return None;
        }
        if !matches!(&f.body,Some(Expr{kind:ExprKind::Struct{name,..},..}) if name == &frame.name)
            || !generic.row
            || !frame
                .variants
                .iter()
                .flat_map(|v| &v.fields)
                .any(|field| field.name == GENERATOR_STATE_FIELD)
        {
            return None;
        }
        let mut callbacks = f
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(p.ty, Type::Function { .. }));
        let (parameter, callback) = callbacks.next()?;
        let Type::Function {
            params,
            result,
            effects,
            ..
        } = &callback.ty
        else {
            return None;
        };
        // A Copy callback parameter is captured directly under its own name;
        // older frames saved it in an `Option` slot.
        let mut slots = frame.variants.iter().flat_map(|v| &v.fields).filter(|field| {
            (field.name == callback.name && field.ty == callback.ty)
                || matches!(&field.ty, Type::Named(n,args) if n == "Option" && matches!(args.as_slice(), [item] if item == &callback.ty))
        });
        let slot = slots.next()?;
        if slots.next().is_some()
            || callbacks.next().is_some()
            || !params.is_empty()
            || !effects.instances.is_empty()
            || effects.tail.as_deref() != Some(&generic.name)
        {
            return None;
        }
        Some(Self {
            constructor: f.name.clone(),
            frame: frame.name.clone(),
            row: generic.name.clone(),
            parameter,
            arrow: callback.ty.clone(),
            result: result.as_ref().clone(),
            slot: slot.name.clone(),
            direct: slot.ty == callback.ty,
            carriers: vec![],
            lifted: BTreeMap::new(),
            construction: BTreeMap::new(),
            indirect: BTreeSet::new(),
        })
    }
    fn frame_row<'a>(&self, t: &'a Type) -> Option<&'a Effects> {
        let Type::Named(n, args) = t else { return None };
        let [Type::Row(row)] = args.as_slice() else {
            return None;
        };
        (n == &self.frame).then_some(row)
    }
    fn carrier(&self, row: &Effects) -> Option<Type> {
        if row.tail.as_ref() == Some(&self.row) && row.instances.is_empty() {
            return Some(Type::named(&self.row));
        }
        self.carriers
            .iter()
            .find(|c| &c.row == row)
            .map(|c| Type::named(&c.name))
    }
    fn lift_literal(
        &self,
        world: &World,
        program: &ir::Program,
        expr: &Expr,
        row: &Effects,
    ) -> Option<Function> {
        let ExprKind::Closure { params, body, .. } = &expr.kind else {
            return None;
        };
        if !params.is_empty() {
            return None;
        }
        // These are the exact environment fields the checked IR uses to build
        // this closure. Its latent effects get their evidence at invocation.
        let nested = program
            .functions
            .get(&ir::nested_name("closure", &body.span))?;
        // The lifted function is closed. An enclosing type parameter can also
        // appear in the body without occurring in a capture's type.
        if !nested.bounds.is_empty() {
            return None;
        }
        let mut latent = nested.effects.clone();
        let origin = crate::check::closure_effect_origin(&expr.span);
        for (effect, required) in latent.instances.iter_mut().zip(&row.instances) {
            let ambient = crate::check::latent_capability(&origin, required);
            if effect.label.as_deref() == Some(ambient.as_str()) {
                effect.label = None;
            }
        }
        if latent != *row || nested.result != self.result {
            return None;
        }
        let captures: BTreeSet<_> = nested.params.iter().map(|p| p.name.as_str()).collect();
        if nested.params.iter().any(|p| {
            p.pass != Pass::Sink
                || world.mode(&p.ty, &BTreeMap::new()) != Mode::Copy
                || has_open_or_function_type(&p.ty)
                || crate::source_analysis::contains_function(world, &p.ty)
        }) {
            return None;
        }
        let mut writes = BTreeSet::new();
        for i in nested.blocks.iter().flat_map(|b| &b.instructions) {
            match &i.op {
                Op::Write { place, .. } => {
                    writes.insert(place.split('.').next()?);
                }
                Op::Call { args, .. }
                | Op::Indirect { args, .. }
                | Op::Seq { args, .. }
                | Op::Fip { args, .. }
                | Op::Tiled { args, .. } => {
                    writes.extend(
                        args.iter()
                            .filter(|arg| arg.pass == Pass::Inout)
                            .filter_map(|arg| arg.place.as_ref().map(|p| p.root.as_str())),
                    );
                }
                // Nested handlers can write copied captures through their own
                // external environment. Leave that case to environment lowering.
                Op::Handle { .. } | Op::Closure { .. } => return None,
                _ => {}
            }
        }
        if !captures.is_disjoint(&writes) {
            return None;
        }
        Some(Function {
            name: format!("$generator_callback_{}_{}", self.constructor, nested.name),
            fip: false,
            generics: vec![],
            params: nested.params.clone(),
            result: nested.result.clone(),
            effects: row.clone(),
            body: Some(body.as_ref().clone()),
            span: body.span.clone(),
        })
    }
    fn collect(&mut self, world: &World, program: &ir::Program) -> Result<(), String> {
        let poll = format!("{}::{}", self.frame, crate::lean_ir::GENERATOR_NEXT);
        let poll_ir = program
            .functions
            .get(&poll)
            .ok_or("missing generator poll")?;
        self.validate_poll(world, poll_ir)?;
        for f in program.functions.values() {
            let instructions = f.blocks.iter().flat_map(|b| &b.instructions);
            let definitions: BTreeMap<_, _> = instructions.clone().map(|i| (i.dest, i)).collect();
            if f.name == self.constructor {
                let input = &f.params[self.parameter].name;
                let stores: Vec<_> = instructions
                    .clone()
                    .filter_map(|i| match &i.op {
                        Op::Data(n, fields) if n == &self.frame => fields
                            .iter()
                            .find(|(name, _)| name == &self.slot)
                            .map(|(_, v)| *v),
                        _ => None,
                    })
                    .collect();
                let reads_input = |value: &ir::ValueId| matches!(&definitions[value].op, Op::Read { root, path, .. } if root == input && path.is_empty());
                let initialized = matches!(stores.as_slice(), [slot] if if self.direct {
                    reads_input(slot)
                } else {
                    matches!(&definitions[slot].op,
                        Op::Data(n,fields) if n=="Option::Some" && matches!(fields.as_slice(), [(_,value)] if reads_input(value)))
                });
                if !initialized {
                    return Err(format!(
                        "Lean extraction could not trace the constructor input to {}.{}",
                        self.frame, self.slot
                    ));
                }
            }
            for i in instructions {
                match &i.op {
                    Op::Read { root, .. }
                        if root == &self.constructor && !f.locals.contains_key(root) =>
                    {
                        return Err(format!(
                            "Lean extraction cannot pass generator constructor {} as a callback value",
                            self.constructor
                        ));
                    }
                    Op::Call { callee, args, .. } if callee == &self.constructor => {
                        let fail = || {
                            format!(
                                "Lean extraction of {} requires a statically named callback or an immutable Copy closure literal, and a closed, unlabelled residual row",
                                self.constructor
                            )
                        };
                        let value = args
                            .get(self.parameter)
                            .and_then(|arg| definitions.get(&arg.value))
                            .ok_or_else(fail)?;
                        let row = self.frame_row(&i.ty).ok_or_else(fail)?;
                        if row.tail.is_some() || row.instances.iter().any(|e| e.label.is_some()) {
                            return Err(fail());
                        }
                        let root = match &value.op {
                            Op::Read { root, path, .. }
                                if path.is_empty() && !f.locals.contains_key(root) =>
                            {
                                let callback = world.functions.get(root).ok_or_else(fail)?;
                                if !callback.generics.is_empty()
                                    || !callback.params.is_empty()
                                    || callback.result != self.result
                                    || callback.effects != *row
                                {
                                    return Err(fail());
                                }
                                root.clone()
                            }
                            Op::Closure { expr, .. } => {
                                let callback = self
                                    .lift_literal(world, program, expr, row)
                                    .ok_or_else(fail)?;
                                let name = callback.name.clone();
                                if let Some(prior) =
                                    self.lifted.insert(name.clone(), callback.clone())
                                    && prior != callback
                                {
                                    return Err(fail());
                                }
                                name
                            }
                            _ => return Err(fail()),
                        };
                        let index = self
                            .carriers
                            .iter()
                            .position(|c| c.row == *row)
                            .unwrap_or_else(|| {
                                let index = self.carriers.len();
                                self.carriers.push(Carrier {
                                    row: row.clone(),
                                    name: format!("{CODE}{}_{index}", self.constructor),
                                    functions: BTreeSet::new(),
                                });
                                index
                            });
                        self.carriers[index].functions.insert(root.clone());
                        self.construction
                            .insert(site(&i.span), (index, root.clone()));
                    }
                    Op::Indirect { callee, .. }
                        if f.name == poll && f.values.get(callee) == Some(&self.arrow) =>
                    {
                        self.indirect.insert(site(&i.span));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
    fn ty(&self, t: &mut Type, inside: bool) {
        if inside && *t == self.arrow {
            *t = Type::named(&self.row);
            return;
        }
        if let Some(code) = self.frame_row(t).and_then(|row| self.carrier(row)) {
            *t = Type::Named(self.frame.clone(), vec![code]);
            return;
        }
        match t {
            Type::Named(_, args) | Type::Tuple(args) => {
                for t in args {
                    self.ty(t, inside)
                }
            }
            Type::Function { params, result, .. } => {
                for (_, p) in params {
                    self.ty(p, inside);
                }
                self.ty(result, inside);
            }
            _ => {}
        }
    }
    fn prepare(&self, world: &mut World) -> Result<(), String> {
        let frame = world.adts.get_mut(&self.frame).unwrap();
        let span = frame.span.clone();
        let code_generic = Generic {
            name: self.row.clone(),
            bound: Mode::Copy,
            row: false,
        };
        frame.generics = vec![code_generic.clone()];
        for field in frame.variants.iter_mut().flat_map(|v| &mut v.fields) {
            self.ty(&mut field.ty, true)
        }
        for c in &self.carriers {
            let code = Adt {
                name: c.name.clone(),
                mode: Mode::Copy,
                generics: vec![],
                variants: c
                    .functions
                    .iter()
                    .map(|n| Variant {
                        name: format!("{NAMED}{n}"),
                        fields: self
                            .lifted
                            .get(n)
                            .into_iter()
                            .flat_map(|f| &f.params)
                            .enumerate()
                            .map(|(i, p)| Field {
                                name: i.to_string(),
                                ty: p.ty.clone(),
                                modality: None,
                                temperature: None,
                            })
                            .collect(),
                        named: false,
                    })
                    .collect(),
                is_enum: true,
                tile_width: None,
                wire: false,
                span: span.clone(),
            };
            world.adts.insert(code.name.clone(), code);
        }
        let invoke = format!("{INVOKE}{}", self.constructor);
        let code_type = Type::named(&self.row);
        let operation = Function {
            name: CALL.into(),
            generics: vec![],
            params: vec![Param {
                name: "code".into(),
                pass: Pass::In,
                projections: vec![],
                projection_passes: vec![],
                ty: code_type.clone(),
                span: span.clone(),
            }],
            result: self.result.clone(),
            effects: Effects::default(),
            body: None,
            fip: false,
            span: span.clone(),
        };
        world.effects.insert(
            invoke.clone(),
            EffectDecl {
                name: invoke.clone(),
                linear: false,
                generics: vec![code_generic.clone()],
                ops: vec![operation],
                span,
            },
        );
        let mut inside_sites = BTreeSet::new();
        let mut outside_sites = BTreeSet::new();
        let mut next_site = world
            .types
            .keys()
            .map(|key| key.1)
            .max()
            .unwrap_or_default();
        let mut tags = Vec::new();
        let mut call_sites = self
            .construction
            .iter()
            .map(|(s, (index, _))| (*s, Type::named(&self.carriers[*index].name)))
            .collect::<BTreeMap<_, _>>();
        let poll = format!("{}::{}", self.frame, crate::lean_ir::GENERATOR_NEXT);
        let mut affected = BTreeSet::from([self.constructor.clone(), poll.clone()]);
        for f in world.functions.values() {
            if affected.contains(&f.name)
                || !f
                    .params
                    .iter()
                    .any(|p| self.frame_row(&p.ty).is_some_and(|row| row.tail.is_some()))
            {
                continue;
            }
            if world.elaboration.generated.contains_key(&f.name)
                && matches!(f.body.as_ref().map(|e|&e.kind),
                Some(ExprKind::Call{callee,..}) if matches!(&callee.kind,ExprKind::Field(_,name) if name==crate::lean_ir::GENERATOR_NEXT) || matches!(&callee.kind,ExprKind::Name(name) if name==&poll))
            {
                affected.insert(f.name.clone());
            } else {
                return Err(format!(
                    "Lean extraction cannot forward an open callback frame through {}",
                    f.name
                ));
            }
        }
        for f in world.functions.values_mut() {
            let inside = affected.contains(&f.name);
            if inside {
                let generic = f
                    .generics
                    .iter_mut()
                    .find(|g| g.row && g.name == self.row)
                    .ok_or("missing generator callback row binder")?;
                *generic = code_generic.clone();
                if f.effects.tail.as_deref() == Some(&self.row) {
                    f.effects.tail = None;
                    f.effects.instances.push(Effect {
                        name: invoke.clone(),
                        label: None,
                        args: vec![code_type.clone()],
                    });
                }
            }
            crate::pact_frontend::walk_function(f, &mut |t| self.ty(t, inside));
            let Some(body) = &mut f.body else { continue };
            crate::parser::walk_exprs(body, &mut |e| {
                let key = site(&e.span);
                if inside {
                    inside_sites.insert(key);
                } else {
                    outside_sites.insert(key);
                }
                if let ExprKind::Call {
                    callee,
                    types,
                    args,
                } = &mut e.kind
                {
                    if matches!(&callee.kind,ExprKind::Name(n) if n==&self.constructor)
                        && let Some((index, target)) = self.construction.get(&key)
                        && let Some(arg) = args.get_mut(self.parameter)
                        && (matches!(&arg.expr.kind,ExprKind::Name(n) if n==target)
                            || matches!(&arg.expr.kind,ExprKind::Closure{body,..} if self.lifted.get(target).is_some_and(|f| f.span==body.span)))
                    {
                        let code = &self.carriers[*index].name;
                        let variant = ExprKind::Name(format!("{code}::{NAMED}{target}"));
                        let captures = self
                            .lifted
                            .get(target)
                            .map(|f| f.params.as_slice())
                            .unwrap_or_default();
                        arg.expr.kind = if captures.is_empty() {
                            variant
                        } else {
                            let mut fields = vec![];
                            for p in captures {
                                next_site += 1;
                                let e = Expr {
                                    kind: ExprKind::Name(p.name.clone()),
                                    span: next_site..next_site,
                                };
                                tags.push((site(&e.span), p.ty.clone()));
                                fields.push(Arg {
                                    pass: Pass::Sink,
                                    explicit: false,
                                    expr: e,
                                    projections: vec![],
                                });
                            }
                            next_site += 1;
                            ExprKind::Call {
                                callee: Box::new(Expr {
                                    kind: variant,
                                    span: next_site..next_site,
                                }),
                                args: fields,
                                types: vec![],
                            }
                        };
                        next_site += 1;
                        arg.expr.span = next_site..next_site;
                        tags.push((site(&arg.expr.span), Type::named(code)));
                    }
                    if f.name == poll && self.indirect.contains(&key) {
                        let code = callee.as_ref().clone();
                        callee.kind = ExprKind::Name(format!("{invoke}::{CALL}"));
                        args.insert(
                            0,
                            Arg {
                                pass: Pass::In,
                                explicit: false,
                                expr: code,
                                projections: vec![],
                            },
                        );
                        types.clear();
                    } else if matches!(&callee.kind,ExprKind::Name(n) if affected.contains(n))
                        || matches!(&callee.kind,ExprKind::Field(base,method) if method==crate::lean_ir::GENERATOR_NEXT && world.types.get(&site(&base.span)).is_some_and(|t|self.frame_row(t).is_some()))
                    {
                        if let Some(Type::Row(row)) =
                            world.calls.get(&key).and_then(|vars| vars.get(&self.row))
                            && let Some(t) = self.carrier(row)
                        {
                            call_sites.insert(key, t);
                        }
                        for t in types {
                            if let Type::Row(row) = t
                                && let Some(code) = self.carrier(row)
                            {
                                *t = code
                            }
                        }
                    }
                }
            });
        }
        if inside_sites
            .intersection(&outside_sites)
            .any(|key| world.types.get(key).is_some_and(|t| self.carries_arrow(t)))
        {
            return Err("Lean extraction encountered overlapping callback spans in independently specialized bodies".into());
        }
        world.types.retain(|key, t| {
            self.ty(t, inside_sites.contains(key));
            true
        });
        for (site, ty) in tags {
            world.types.insert(site, ty);
        }
        for (name, t) in &mut world.function_results {
            self.ty(t, affected.contains(name));
        }
        for (name, callback) in &self.lifted {
            world.functions.insert(name.clone(), callback.clone());
            world
                .function_results
                .insert(name.clone(), callback.result.clone());
        }
        world.calls.retain(|key, vars| {
            for t in vars.values_mut() {
                self.ty(t, inside_sites.contains(key));
            }
            if let Some(code) = call_sites.get(key) {
                vars.insert(self.row.clone(), code.clone());
            }
            true
        });
        Ok(())
    }
}

pub(super) fn prepare(world: &World) -> Result<Option<World>, String> {
    let mut captures: Vec<_> = world
        .functions
        .values()
        .filter_map(|f| Capture::find(world, f))
        .collect();
    if captures.is_empty() {
        return Ok(None);
    }
    let ir = ir::lower_world(world);
    let mut result = world.clone();
    for capture in &mut captures {
        capture.collect(world, &ir)?;
        capture.prepare(&mut result)?;
    }
    Ok(Some(result))
}
