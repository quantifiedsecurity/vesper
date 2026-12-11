//! Transparent type aliases are resolved after package names and before
//! checking, so backends see the same types as if the alias body were written
//! at the use site.

use crate::ast::{
    Diagnostic, Effects, Function, Generic, Item, Literal, Module, Span, Type, TypeAlias,
};
use crate::check::{World, nominal_type_arity};
use crate::parser::{
    ARRAY_LENGTH_MARKER, CONST_PREFIX, MAX_ARRAY_LENGTH, local_constant_values, type_leaves,
};
use std::collections::{BTreeMap, BTreeSet};

const MAX_DEPTH: usize = 256;
const MAX_EXPANDED_NODES: usize = 1 << 20;
const ERROR: &str = "E0221";

// A bound name hides the module alias of the same name. A bound alias
// parameter additionally has an already-resolved argument to substitute.
type Bindings<'a> = BTreeMap<&'a str, Option<&'a Type>>;

struct Expander<'a> {
    aliases: BTreeMap<&'a str, &'a TypeAlias>,
    lengths: BTreeMap<String, usize>,
    world: &'a World,
    active: BTreeSet<&'a str>,
    remaining: usize,
}

fn generic_names(generics: &[Generic]) -> Vec<String> {
    generics.iter().map(|g| g.name.clone()).collect()
}

fn bind_names(names: &[String]) -> Bindings<'_> {
    names.iter().map(|n| (n.as_str(), None)).collect()
}

impl Expander<'_> {
    fn check_depth(depth: usize, span: &Span) -> Result<(), Diagnostic> {
        if depth >= MAX_DEPTH {
            return Err(Diagnostic::new(
                ERROR,
                "type alias expansion is too deep",
                span.clone(),
            ));
        }
        Ok(())
    }

    fn charge(&mut self, span: &Span) -> Result<(), Diagnostic> {
        self.remaining = self.remaining.checked_sub(1).ok_or_else(|| {
            Diagnostic::new(
                ERROR,
                "expanded type aliases exceed the node limit",
                span.clone(),
            )
        })?;
        Ok(())
    }

    fn copy_argument(&mut self, ty: &Type, span: &Span, depth: usize) -> Result<(), Diagnostic> {
        Self::check_depth(depth, span)?;
        self.charge(span)?;
        match ty {
            Type::Named(_, args) | Type::Tuple(args) => {
                for arg in args {
                    self.copy_argument(arg, span, depth + 1)?;
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, ty) in params {
                    self.copy_argument(ty, span, depth + 1)?;
                }
                self.copy_argument(result, span, depth + 1)?;
                self.copy_effects(effects, span, depth + 1)?;
            }
            Type::Row(effects) => self.copy_effects(effects, span, depth + 1)?,
            Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => {}
        }
        Ok(())
    }

    fn copy_effects(
        &mut self,
        effects: &Effects,
        span: &Span,
        depth: usize,
    ) -> Result<(), Diagnostic> {
        for effect in &effects.instances {
            for arg in &effect.args {
                self.copy_argument(arg, span, depth)?;
            }
        }
        Ok(())
    }

    // Type arguments are part of an alias application even when alias
    // substitution erases them. Check their names and arities in the source
    // scope before expanding the application.
    fn validate_argument(
        &self,
        ty: &Type,
        bound: &Bindings<'_>,
        span: &Span,
        depth: usize,
    ) -> Result<(), Diagnostic> {
        Self::check_depth(depth, span)?;
        let next = |child: &Type| self.validate_argument(child, bound, span, depth + 1);
        if let Some(projection) = crate::ast::as_projection(ty) {
            next(projection.self_ty)?;
            return projection.trait_args.iter().try_for_each(next);
        }
        if crate::vector::is_vector_spelling(ty) {
            return crate::vector::type_error(ty).map_or(Ok(()), |message| {
                Err(Diagnostic::new(ERROR, message, span.clone()))
            });
        }
        match ty {
            Type::Named(name, args)
                if name == ARRAY_LENGTH_MARKER
                    && let [element, _] = args.as_slice() =>
            {
                next(element)
            }
            Type::Named(name, args) => {
                // These source shapes use type nodes for labels, trait
                // references or dimensions as well as ordinary types.
                if name == crate::ast::DYN_TYPE {
                    if let [Type::Named(_, args)] = args.as_slice() {
                        return args.iter().try_for_each(next);
                    }
                } else if let Some(errors) = crate::regions::validate_type(ty, span.clone()) {
                    if let Some(error) = errors.into_iter().next() {
                        return Err(error);
                    }
                    if name == crate::tiled::TILED_SEQ_TYPE {
                        return args.first().map_or(Ok(()), next);
                    }
                    return args.iter().skip(1).try_for_each(next);
                } else if crate::tensor_types::RESERVED.contains(&name.as_str()) {
                    return Ok(());
                }
                let expected = if bound.contains_key(name.as_str()) {
                    Some(0)
                } else if let Some(alias) = self.aliases.get(name.as_str()) {
                    Some(alias.params.len())
                } else {
                    match name.as_str() {
                        crate::seq::CHUNK_SEQ_TYPE
                        | crate::seq::SLICE_TYPE
                        | crate::fip::BOX_TYPE
                        | crate::atomics::ATOMIC_TYPE
                        | crate::tiled::TILED_SEQ_TYPE => Some(1),
                        _ => nominal_type_arity(self.world, name, false),
                    }
                };
                match expected {
                    None => Err(Diagnostic::new(
                        ERROR,
                        format!("unknown type '{name}' in type alias argument"),
                        span.clone(),
                    )),
                    Some(arity) if arity != args.len() => Err(Diagnostic::new(
                        ERROR,
                        format!(
                            "{name} expects {arity} type arguments, found {}",
                            args.len()
                        ),
                        span.clone(),
                    )),
                    Some(_) => args.iter().try_for_each(next),
                }
            }
            Type::Tuple(items) => items.iter().try_for_each(next),
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for (_, param) in params {
                    next(param)?;
                }
                next(result)?;
                Self::validate_effect_arguments(effects, next)
            }
            Type::Row(effects) => Self::validate_effect_arguments(effects, next),
            Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => Ok(()),
        }
    }

    fn validate_effect_arguments(
        effects: &Effects,
        mut validate: impl FnMut(&Type) -> Result<(), Diagnostic>,
    ) -> Result<(), Diagnostic> {
        for effect in &effects.instances {
            if !crate::capability_effects::is_capability_effect(&effect.name) {
                effect.args.iter().try_for_each(&mut validate)?;
            }
        }
        Ok(())
    }

    fn resolve(
        &mut self,
        ty: &Type,
        bound: &Bindings<'_>,
        span: &Span,
        depth: usize,
    ) -> Result<Type, Diagnostic> {
        Self::check_depth(depth, span)?;
        if !self.active.is_empty() {
            self.charge(span)?;
        }
        match ty {
            Type::Named(name, args)
                if name == ARRAY_LENGTH_MARKER
                    && let [element, length] = args.as_slice() =>
            {
                let n = match length {
                    Type::Named(name, args) if args.is_empty() => {
                        self.lengths.get(name.as_str()).copied()
                    }
                    Type::IntLiteral(value) => usize::try_from(*value).ok(),
                    _ => None,
                };
                let element = self.resolve(element, bound, span, depth + 1)?;
                let Some(n) = n.filter(|n| {
                    *n <= MAX_ARRAY_LENGTH
                        && type_leaves(&element).saturating_mul(*n) <= MAX_ARRAY_LENGTH
                }) else {
                    return Err(Diagnostic::new(
                        ERROR,
                        format!(
                            "array length '{length}' must be a compile-time integer within the {MAX_ARRAY_LENGTH}-element limit"
                        ),
                        span.clone(),
                    ));
                };
                for _ in 0..n {
                    self.copy_argument(&element, span, depth + 1)?;
                }
                Ok(Type::Tuple(vec![element; n]))
            }
            Type::Named(name, args) => {
                if let Some(argument) = bound.get(name.as_str()) {
                    if let Some(argument) = argument
                        && args.is_empty()
                    {
                        self.copy_argument(argument, span, depth)?;
                        return Ok((*argument).clone());
                    }
                    let args = args
                        .iter()
                        .map(|ty| self.resolve(ty, bound, span, depth + 1))
                        .collect::<Result<Vec<_>, _>>()?;
                    return Ok(Type::Named(name.clone(), args));
                }
                let alias = self.aliases.get(name.as_str()).copied();
                if alias.is_some() {
                    for arg in args {
                        self.validate_argument(arg, bound, span, depth + 1)?;
                    }
                }
                let args = args
                    .iter()
                    .map(|ty| self.resolve(ty, bound, span, depth + 1))
                    .collect::<Result<Vec<_>, _>>()?;
                let Some(alias) = alias else {
                    return Ok(Type::Named(name.clone(), args));
                };
                if alias.params.len() != args.len() {
                    return Err(Diagnostic::new(
                        ERROR,
                        format!(
                            "type alias '{}' expects {} type arguments, found {}",
                            alias.name,
                            alias.params.len(),
                            args.len()
                        ),
                        span.clone(),
                    )
                    .with_related(alias.span.clone(), "alias declared here"));
                }
                if !self.active.insert(&alias.name) {
                    return Err(Diagnostic::new(
                        ERROR,
                        format!("cycle in type alias '{}'", alias.name),
                        span.clone(),
                    )
                    .with_related(alias.span.clone(), "alias declared here"));
                }
                let bound = alias
                    .params
                    .iter()
                    .zip(&args)
                    .map(|(n, ty)| (n.as_str(), Some(ty)))
                    .collect();
                let result = self.resolve(&alias.ty, &bound, span, depth + 1);
                self.active.remove(alias.name.as_str());
                result
            }
            Type::Tuple(items) => Ok(Type::Tuple(
                items
                    .iter()
                    .map(|ty| self.resolve(ty, bound, span, depth + 1))
                    .collect::<Result<_, _>>()?,
            )),
            Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                let params = params
                    .iter()
                    .map(|(pass, ty)| Ok((*pass, self.resolve(ty, bound, span, depth + 1)?)))
                    .collect::<Result<_, Diagnostic>>()?;
                let result = Box::new(self.resolve(result, bound, span, depth + 1)?);
                let mut effects = effects.clone();
                self.effects(&mut effects, bound, span, depth + 1)?;
                Ok(Type::Function {
                    params,
                    result,
                    effects,
                    mode: *mode,
                })
            }
            Type::Row(effects) => {
                let mut effects = effects.clone();
                self.effects(&mut effects, bound, span, depth + 1)?;
                Ok(Type::Row(effects))
            }
            Type::Infer | Type::IntLiteral(_) | Type::PartITerm(_) => Ok(ty.clone()),
        }
    }

    fn effects(
        &mut self,
        effects: &mut Effects,
        bound: &Bindings<'_>,
        span: &Span,
        depth: usize,
    ) -> Result<(), Diagnostic> {
        for effect in &mut effects.instances {
            for arg in &mut effect.args {
                *arg = self.resolve(arg, bound, span, depth)?;
            }
        }
        Ok(())
    }

    fn function(
        &mut self,
        function: &mut Function,
        inherited: &[String],
    ) -> Result<(), Diagnostic> {
        let mut names = inherited.to_vec();
        names.extend(generic_names(&function.generics));
        let bound = bind_names(&names);
        let mut result = Ok(());
        crate::pact_frontend::walk_function_spans(function, &mut |ty, span| {
            if result.is_ok() {
                result = self
                    .resolve(ty, &bound, span, 0)
                    .map(|expanded| *ty = expanded);
            }
        });
        result
    }

    fn item(&mut self, item: &mut Item) -> Result<(), Diagnostic> {
        match item {
            Item::Adt(adt) => {
                let names = generic_names(&adt.generics);
                let bound = bind_names(&names);
                for variant in &mut adt.variants {
                    for field in &mut variant.fields {
                        field.ty = self.resolve(&field.ty, &bound, &adt.span, 0)?;
                    }
                }
            }
            Item::Function(function) => self.function(function, &[])?,
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                let names = generic_names(generics);
                let bound = bind_names(&names);
                let span = methods.first().map_or(0..0, |f| f.span.clone());
                *ty = self.resolve(ty, &bound, &span, 0)?;
                for method in methods {
                    self.function(method, &names)?;
                }
            }
            Item::Trait(decl) => {
                let mut names = generic_names(&decl.generics);
                names.push("Self".into());
                for method in &mut decl.methods {
                    self.function(method, &names)?;
                }
            }
            Item::Conformance(decl) => {
                let mut names = generic_names(&decl.generics);
                names.push("Self".into());
                let bound = bind_names(&names);
                decl.self_ty = self.resolve(&decl.self_ty, &bound, &decl.span, 0)?;
                for arg in &mut decl.trait_ref.args {
                    *arg = self.resolve(arg, &bound, &decl.trait_ref.span, 0)?;
                }
                for clause in &mut decl.where_clauses {
                    clause.ty = self.resolve(&clause.ty, &bound, &clause.span, 0)?;
                    for arg in &mut clause.trait_ref.args {
                        *arg = self.resolve(arg, &bound, &clause.trait_ref.span, 0)?;
                    }
                }
                for binding in &mut decl.assoc {
                    binding.ty = self.resolve(&binding.ty, &bound, &binding.span, 0)?;
                }
                for method in &mut decl.methods {
                    self.function(method, &names)?;
                }
            }
            Item::Effect(decl) => {
                let names = generic_names(&decl.generics);
                for operation in &mut decl.ops {
                    self.function(operation, &names)?;
                }
            }
        }
        Ok(())
    }
}

pub(crate) fn expand(module: &Module) -> Result<Module, Diagnostic> {
    let mut aliases = BTreeMap::new();
    let nominal = module
        .items
        .iter()
        .filter_map(|item| match item {
            Item::Adt(adt) => Some(adt.name.as_str()),
            Item::Effect(effect) => Some(effect.name.as_str()),
            Item::Trait(trait_) => Some(trait_.name.as_str()),
            _ => None,
        })
        .collect::<BTreeSet<_>>();
    for alias in &module.type_aliases {
        if alias.params.iter().collect::<BTreeSet<_>>().len() != alias.params.len() {
            return Err(Diagnostic::new(
                ERROR,
                format!("duplicate parameter in type alias '{}'", alias.name),
                alias.span.clone(),
            ));
        }
        if nominal.contains(alias.name.as_str())
            || aliases.insert(alias.name.as_str(), alias).is_some()
        {
            return Err(Diagnostic::new(
                ERROR,
                format!(
                    "type alias '{}' conflicts with another declaration",
                    alias.name
                ),
                alias.span.clone(),
            ));
        }
    }
    let lengths = if module.symbolic_array_lengths {
        local_constant_values(&module.items)
            .into_iter()
            .filter_map(|(name, literal)| {
                let name = name.strip_prefix(CONST_PREFIX)?.to_owned();
                let Literal::Int(n) = literal else {
                    return None;
                };
                Some((name, usize::try_from(n).ok()?))
            })
            .collect()
    } else {
        BTreeMap::new()
    };
    let world = if aliases.is_empty() {
        World::default()
    } else {
        World::collect(module).0
    };
    let mut expander = Expander {
        aliases,
        lengths,
        world: &world,
        active: BTreeSet::new(),
        remaining: MAX_EXPANDED_NODES,
    };
    for alias in &module.type_aliases {
        expander.active.insert(&alias.name);
        expander.resolve(&alias.ty, &bind_names(&alias.params), &alias.span, 0)?;
        expander.active.remove(alias.name.as_str());
    }
    let mut expanded = module.clone();
    expanded.type_aliases.clear();
    expanded.symbolic_array_lengths = false;
    for item in &mut expanded.items {
        expander.item(item)?;
    }
    let scopes = generic_scopes(&expanded.items);
    for bound in &mut expanded.trait_bounds {
        let locals = scopes.get(&bound.owner).map_or(&[][..], Vec::as_slice);
        let bindings = bind_names(locals);
        for ty in &mut bound.trait_ref.args {
            *ty = expander.resolve(ty, &bindings, &bound.trait_ref.span, 0)?;
        }
    }
    for region in &mut expanded.sugar_origins {
        expander.effects(&mut region.emits, &Bindings::new(), &region.expanded, 0)?;
    }
    Ok(expanded)
}

/// The generic parameters in scope for each trait-bound owner of a module,
/// keyed as the parser writes `TraitBoundSyntax::owner`: a function `f`, an
/// inherent method `Type::m` (the impl's parameters, then the method's) or a
/// type `Type`.
pub(crate) fn generic_scopes(items: &[Item]) -> BTreeMap<String, Vec<String>> {
    let names = |gs: &[Generic]| gs.iter().map(|g| g.name.clone()).collect::<Vec<_>>();
    let mut out = BTreeMap::new();
    for item in items {
        match item {
            Item::Function(f) => {
                out.insert(f.name.clone(), names(&f.generics));
            }
            Item::Adt(a) => {
                out.insert(a.name.clone(), names(&a.generics));
            }
            Item::Impl {
                ty,
                generics,
                methods,
            } => {
                for m in methods {
                    let mut params = names(generics);
                    params.extend(names(&m.generics));
                    out.insert(format!("{}::{}", ty.name(), m.name), params);
                }
            }
            Item::Effect(_) | Item::Trait(_) | Item::Conformance(_) => {}
        }
    }
    out
}
