//! Literal values of constant declarations with known dependencies.

use super::{
    CONST_PREFIX, Expr, ExprKind, Function, Item, Literal, Pattern, PatternKind, Span, Statement,
    Type, TypedConstantLiteral, const_literal_with,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// The scope resolver supplies each declaration's canonical key separately
/// from the type and initializer the constant evaluator needs.
#[derive(Clone, Copy)]
pub struct ConstantDefinition<'a> {
    pub declared_type: &'a Type,
    pub initializer: &'a Expr,
}

impl<'a> ConstantDefinition<'a> {
    pub fn from_constant(constant: &'a crate::ast::ConstantDecl) -> Self {
        Self {
            declared_type: &constant.ty,
            initializer: &constant.value,
        }
    }

    pub fn from_function(function: &'a Function) -> Option<Self> {
        Some(Self {
            declared_type: &function.result,
            initializer: function.body.as_ref()?,
        })
    }
}

/// Resolves every foldable local constant in a syntax module.
///
/// Direct `Item::Constant` declarations are indexed by their source name;
/// legacy `CONST_PREFIX` function adapters remain supported as a fallback.
pub fn local_constant_values(items: &[Item]) -> BTreeMap<String, Literal> {
    let definitions: BTreeMap<_, _> = items
        .iter()
        .filter_map(|item| match item {
            Item::Constant(constant) => Some((
                constant.name.clone(),
                ConstantDefinition::from_constant(constant),
            )),
            Item::Function(f) if f.name.starts_with(CONST_PREFIX) => {
                Some((f.name.clone(), ConstantDefinition::from_function(f)?))
            }
            _ => None,
        })
        .collect();
    constant_values(&definitions, |_, written, _| {
        if definitions.contains_key(written) {
            return Some(written.to_owned());
        }
        if let Some(stripped) = written.strip_prefix(CONST_PREFIX)
            && definitions.contains_key(stripped)
        {
            return Some(stripped.to_owned());
        }
        let prefixed = format!("{CONST_PREFIX}{written}");
        definitions.contains_key(&prefixed).then_some(prefixed)
    })
}

/// Folds scalar declarations in dependency order. `resolve` maps a
/// reference in the named declaration to another declaration's canonical name.
/// Cycles are left to the ordinary constant checker.
pub fn constant_values(
    definitions: &BTreeMap<String, ConstantDefinition<'_>>,
    resolve: impl Fn(&str, &str, &Span) -> Option<String>,
) -> BTreeMap<String, Literal> {
    let mut ready = VecDeque::new();
    let mut pending = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, definition) in definitions {
        let mut references = Vec::new();
        dependencies(definition.initializer, &BTreeSet::new(), &mut references);
        let edges: BTreeSet<_> = references
            .into_iter()
            .filter_map(|(reference, span)| {
                let resolved = resolve(name, reference, span)?;
                definitions
                    .get_key_value(&resolved)
                    .map(|(target, _)| target.as_str())
            })
            .collect();
        if edges.is_empty() {
            ready.push_back(name.as_str());
        } else {
            pending.insert(name.as_str(), edges.len());
            for edge in edges {
                dependents.entry(edge).or_default().push(name);
            }
        }
    }

    let mut values = BTreeMap::new();
    while let Some(name) = ready.pop_front() {
        let definition = definitions[name];
        let lookup = |reference: &str, span: &Span| {
            let target = resolve(name, reference, span)?;
            let other = definitions.get(&target)?;
            let literal = values.get(&target).cloned()?;
            Some(TypedConstantLiteral::new(literal, other.declared_type))
        };
        if let Some(value) =
            const_literal_with(definition.declared_type, definition.initializer, &lookup)
        {
            values.insert(name.to_owned(), value);
        }
        for dependent in dependents.remove(name).into_iter().flatten() {
            let count = pending.get_mut(dependent).expect("known dependent");
            *count -= 1;
            if *count == 0 {
                ready.push_back(dependent);
            }
        }
    }
    values
}

fn dependencies<'a>(
    expr: &'a Expr,
    bound: &BTreeSet<&'a str>,
    names: &mut Vec<(&'a str, &'a Span)>,
) {
    match &expr.kind {
        ExprKind::Name(n) if !bound.contains(n.as_str()) => {
            names.push((n, &expr.span));
        }
        ExprKind::Call {
            callee,
            types,
            args,
        } if types.is_empty()
            && args.is_empty()
            && callee.span.is_empty()
            && let ExprKind::Name(n) = &callee.kind
            && n.starts_with(CONST_PREFIX) =>
        {
            names.push((n, &expr.span));
        }
        ExprKind::Unary(_, value) => dependencies(value, bound, names),
        ExprKind::Binary(_, left, right) => {
            dependencies(left, bound, names);
            dependencies(right, bound, names);
        }
        ExprKind::Block {
            statements,
            tail: Some(tail),
        } => {
            let mut bound = bound.clone();
            for statement in statements {
                let Statement::Let {
                    pat:
                        Pattern {
                            kind: PatternKind::Bind(name),
                            ..
                        },
                    value,
                    ..
                } = statement
                else {
                    return;
                };
                dependencies(value, &bound, names);
                bound.insert(name);
            }
            dependencies(tail, &bound, names);
        }
        _ => {}
    }
}
