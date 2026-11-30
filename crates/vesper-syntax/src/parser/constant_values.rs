//! Literal values of constant declarations with known dependencies.

use super::{
    CONST_PREFIX, Expr, ExprKind, Function, Item, Literal, Span, Type, const_literal_with,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// Resolves every foldable local constant in a syntax module.
///
/// Both the source name and the parser's synthetic function name may still
/// appear in the initializer, depending on whether name lowering has run.
pub fn local_constant_values(items: &[Item]) -> BTreeMap<String, Literal> {
    let definitions: BTreeMap<_, _> = items
        .iter()
        .filter_map(|item| {
            let Item::Function(f) = item else {
                return None;
            };
            f.name
                .starts_with(CONST_PREFIX)
                .then(|| (f.name.clone(), f.as_ref()))
        })
        .collect();
    constant_values(&definitions, |_, written, _| {
        let target = if written.starts_with(CONST_PREFIX) {
            written.to_owned()
        } else {
            format!("{CONST_PREFIX}{written}")
        };
        definitions.contains_key(&target).then_some(target)
    })
}

/// Folds scalar integer declarations in dependency order. `resolve` maps a
/// reference in the named declaration to another declaration's canonical name.
/// Cycles are left to the ordinary constant checker.
pub fn constant_values(
    definitions: &BTreeMap<String, &Function>,
    resolve: impl Fn(&str, &str, &Span) -> Option<String>,
) -> BTreeMap<String, Literal> {
    let mut ready = VecDeque::new();
    let mut pending = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (name, definition) in definitions {
        let mut references = Vec::new();
        if let Some(body) = &definition.body {
            dependencies(body, &mut references);
        }
        let edges: BTreeSet<_> = references
            .into_iter()
            .filter_map(|(reference, span)| {
                let resolved = resolve(name, reference, span)?;
                let (target, other) = definitions.get_key_value(&resolved)?;
                (other.result == definition.result || other.result == Type::Infer)
                    .then_some(target.as_str())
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
            if other.result != definition.result && other.result != Type::Infer {
                return None;
            }
            let Literal::Int(value) = values.get(&target)? else {
                return None;
            };
            u64::try_from(*value).ok()
        };
        if let Some(value) = const_literal_with(definition, &lookup) {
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

fn dependencies<'a>(expr: &'a Expr, names: &mut Vec<(&'a str, &'a Span)>) {
    match &expr.kind {
        ExprKind::Name(n) => {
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
        ExprKind::Binary(_, left, right) => {
            dependencies(left, names);
            dependencies(right, names);
        }
        ExprKind::Block {
            statements,
            tail: Some(tail),
        } if statements.is_empty() => {
            dependencies(tail, names);
        }
        _ => {}
    }
}
