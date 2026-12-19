//! Elaborate module-local effect-row aliases into ordinary effect rows.
use super::{ParseLimits, walk_exprs};
use crate::ast::*;
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct Alias {
    pub name: String,
    pub row: Effects,
    pub span: Span,
}

pub(super) fn expand(
    module: &mut Module,
    aliases: Vec<Alias>,
    limits: ParseLimits,
) -> Result<(), Diagnostic> {
    let mut resolver = Resolver {
        definitions: BTreeMap::new(),
        resolved: BTreeMap::new(),
        active: BTreeSet::new(),
        limits,
        expanded: 0,
    };
    let effects = module
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Effect(effect) => Some(effect.name.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for alias in aliases {
        if alias.row.tail.is_some() {
            return Err(invalid(
                "an effect-row alias requires a closed row",
                &alias.span,
            ));
        }
        if effects.contains(alias.name.as_str()) || resolver.definitions.contains_key(&alias.name) {
            return Err(invalid(
                format!("duplicate effect name '{}'", alias.name),
                &alias.span,
            ));
        }
        resolver.definitions.insert(alias.name.clone(), alias);
    }
    for name in resolver.definitions.keys().cloned().collect::<Vec<_>>() {
        resolver.resolve(&name)?;
    }
    for alias in &mut module.type_aliases {
        resolver.ty(&mut alias.ty, &alias.span)?;
    }
    for item in &mut module.items {
        match item {
            Item::Adt(adt) => {
                resolver.generics(&mut adt.generics, &adt.span)?;
                for variant in &mut adt.variants {
                    for field in &mut variant.fields {
                        resolver.ty(&mut field.ty, &adt.span)?;
                    }
                }
            }
            Item::Function(function) => resolver.function(function)?,
            Item::Constant(constant) => {
                resolver.ty(&mut constant.ty, &constant.span)?;
                resolver.walk_expr(&mut constant.value)?;
            }
            Item::Effect(effect) => {
                resolver.generics(&mut effect.generics, &effect.span)?;
                for operation in &mut effect.ops {
                    resolver.function(operation)?;
                }
            }
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                let span = methods.first().map_or(0..0, |m| m.span.clone());
                resolver.generics(generics, &span)?;
                resolver.ty(ty, &span)?;
                for method in methods {
                    resolver.function(method)?;
                }
            }
            Item::Trait(trait_decl) => {
                resolver.generics(&mut trait_decl.generics, &trait_decl.span)?;
                for method in &mut trait_decl.methods {
                    resolver.function(method)?;
                }
            }
            Item::Conformance(conformance) => {
                resolver.generics(&mut conformance.generics, &conformance.span)?;
                resolver.ty(&mut conformance.self_ty, &conformance.span)?;
                resolver.trait_ref(&mut conformance.trait_ref)?;
                for bound in &mut conformance.where_clauses {
                    resolver.ty(&mut bound.ty, &bound.span)?;
                    resolver.trait_ref(&mut bound.trait_ref)?;
                }
                for binding in &mut conformance.assoc {
                    resolver.ty(&mut binding.ty, &binding.span)?;
                }
                for method in &mut conformance.methods {
                    resolver.function(method)?;
                }
            }
        }
    }
    for bound in &mut module.trait_bounds {
        resolver.trait_ref(&mut bound.trait_ref)?;
    }
    Ok(())
}

fn invalid(message: impl Into<String>, span: &Span) -> Diagnostic {
    Diagnostic::new("E0002", message, span.clone())
}

/// Counts the full tree that cloning a resolved row will duplicate.
#[derive(Clone, Copy, Default)]
struct Size {
    nodes: usize,
    depth: usize,
}

impl Size {
    fn add(&mut self, child: Self) {
        self.nodes = self.nodes.saturating_add(child.nodes);
        self.depth = self.depth.max(child.depth);
    }

    fn parent(self) -> Self {
        Self {
            nodes: self.nodes.saturating_add(1),
            depth: self.depth.saturating_add(1),
        }
    }
}

struct Resolver {
    definitions: BTreeMap<String, Alias>,
    resolved: BTreeMap<String, (Effects, Size)>,
    active: BTreeSet<String>,
    limits: ParseLimits,
    expanded: usize,
}

impl Resolver {
    fn resolve(&mut self, name: &str) -> Result<(), Diagnostic> {
        if self.resolved.contains_key(name) {
            return Ok(());
        }
        let alias = &self.definitions[name];
        let span = alias.span.clone();
        if self.active.len() >= self.limits.max_depth {
            return Err(invalid(
                "effect-row alias nesting exceeds the parse depth limit",
                &span,
            ));
        }
        if !self.active.insert(name.into()) {
            return Err(invalid(
                format!("recursive effect-row alias '{name}'"),
                &span,
            ));
        }
        let mut row = alias.row.clone();
        let size = self.row(&mut row, &span)?;
        self.active.remove(name);
        self.resolved.insert(name.into(), (row, size));
        Ok(())
    }

    fn row(&mut self, row: &mut Effects, span: &Span) -> Result<Size, Diagnostic> {
        let mut instances = Vec::new();
        let mut size = Size::default();
        for mut effect in std::mem::take(&mut row.instances) {
            if self.definitions.contains_key(&effect.name) {
                if effect.label.is_some() || !effect.args.is_empty() {
                    return Err(invalid(
                        "an effect-row alias takes no label or type arguments",
                        span,
                    ));
                }
                self.resolve(&effect.name)?;
                let (members, cost) = &self.resolved[&effect.name];
                self.expanded = self.expanded.saturating_add(cost.nodes);
                if self.expanded > self.limits.max_tokens {
                    return Err(invalid(
                        "effect-row alias expansion exceeds the token limit",
                        span,
                    ));
                }
                size.add(*cost);
                instances.extend_from_slice(&members.instances);
            } else {
                let mut member = Size::default();
                for ty in &mut effect.args {
                    member.add(self.ty(ty, span)?);
                }
                size.add(member.parent());
                instances.push(effect);
            }
        }
        if size.depth > self.limits.max_depth {
            return Err(invalid(
                "effect-row alias nesting exceeds the parse depth limit",
                span,
            ));
        }
        row.instances = instances;
        Ok(size)
    }

    fn ty(&mut self, ty: &mut Type, span: &Span) -> Result<Size, Diagnostic> {
        let mut size = Size::default();
        match ty {
            Type::Named(_, args) | Type::Tuple(args) => {
                for arg in args {
                    size.add(self.ty(arg, span)?);
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, kind) in params {
                    size.add(self.ty(kind, span)?);
                }
                size.add(self.ty(result, span)?);
                size.add(self.row(effects, span)?);
            }
            Type::Row(row) => size.add(self.row(row, span)?),
            Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => {}
        }
        Ok(size.parent())
    }

    fn trait_ref(&mut self, trait_ref: &mut TraitRef) -> Result<(), Diagnostic> {
        for ty in &mut trait_ref.args {
            self.ty(ty, &trait_ref.span)?;
        }
        Ok(())
    }

    fn generics(&mut self, generics: &mut [Generic], span: &Span) -> Result<(), Diagnostic> {
        for generic in generics {
            if let Some(default) = &mut generic.default_effects {
                self.row(default, span)?;
            }
            if let Some(default_ty) = &mut generic.default_type {
                self.ty(default_ty, span)?;
            }
        }
        Ok(())
    }

    fn function(&mut self, function: &mut Function) -> Result<(), Diagnostic> {
        self.generics(&mut function.generics, &function.span)?;
        for param in &mut function.params {
            self.ty(&mut param.ty, &param.span)?;
        }
        self.ty(&mut function.result, &function.span)?;
        self.row(&mut function.effects, &function.span)?;
        if let Some(body) = &mut function.body {
            self.walk_expr(body)?;
        }
        Ok(())
    }

    fn walk_expr(&mut self, expr: &mut Expr) -> Result<(), Diagnostic> {
        let mut result = Ok(());
        walk_exprs(expr, &mut |node| {
            if result.is_ok() {
                result = self.expression(node);
            }
        });
        result
    }

    fn expression(&mut self, expr: &mut Expr) -> Result<(), Diagnostic> {
        match &mut expr.kind {
            ExprKind::Block { statements, .. } => {
                for statement in statements {
                    if let Statement::Let { ty, value, .. } = statement {
                        self.ty(ty, &value.span)?;
                    }
                }
            }
            ExprKind::Call { types, .. } => {
                for ty in types {
                    self.ty(ty, &expr.span)?;
                }
            }
            ExprKind::Closure {
                params,
                result,
                effects,
                ..
            } => {
                for param in params {
                    self.ty(&mut param.ty, &param.span)?;
                }
                self.ty(result, &expr.span)?;
                self.row(effects, &expr.span)?;
            }
            ExprKind::Handle { effect, .. } => {
                if self.definitions.contains_key(&effect.name) {
                    return Err(invalid("an effect-row alias names a row", &expr.span));
                }
                for ty in &mut effect.args {
                    self.ty(ty, &expr.span)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}
