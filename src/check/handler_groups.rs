use crate::ast::{
    Clause, Diagnostic, Effect, EffectDecl, Expr, ExprKind, HANDLER_HEAD, HANDLER_SELECTION,
};
use std::collections::{BTreeMap, BTreeSet};

use super::World;

pub(super) fn expand(world: &mut World, errors: &mut Vec<Diagnostic>) {
    for function in world.functions.values_mut() {
        if let Some(body) = &mut function.body {
            crate::parser::walk_exprs(body, &mut |expr| assign(expr, &world.effects, errors));
        }
    }
}

fn heads(expr: &Expr) -> Vec<&Effect> {
    let ExprKind::Handle { effect, body, .. } = &expr.kind else {
        return vec![];
    };
    let mut result = vec![effect];
    let mut next = body.as_ref();
    while let ExprKind::Handle {
        effect, body, ret, ..
    } = &next.kind
    {
        if ret.name != HANDLER_HEAD {
            break;
        }
        result.push(effect);
        next = body;
    }
    result
}

fn owner(
    operation: &str,
    heads: &[&Effect],
    declarations: &BTreeMap<String, EffectDecl>,
) -> Result<(usize, String), String> {
    let declares = |effect: &Effect, name: &str| {
        declarations
            .get(&effect.name)
            .is_some_and(|decl| decl.ops.iter().any(|op| op.name == name))
    };
    if let Some((index, name)) = operation
        .strip_prefix(HANDLER_SELECTION)
        .and_then(|selection| selection.split_once("::"))
    {
        return index
            .parse::<usize>()
            .ok()
            .filter(|&i| heads.get(i).is_some_and(|effect| declares(effect, name)))
            .map(|i| (i, name.to_owned()))
            .ok_or_else(|| format!("the selected handler effect has no operation '{name}'"));
    }
    let mut candidates = heads
        .iter()
        .enumerate()
        .filter(|(_, effect)| declares(effect, operation));
    let Some((index, _)) = candidates.next() else {
        return Err(format!("no handler head declares operation '{operation}'"));
    };
    if candidates.next().is_some() {
        return Err(format!(
            "ambiguous handler operation '{operation}'; qualify it with a head's name or label"
        ));
    }
    Ok((index, operation.to_owned()))
}

fn assign(
    expr: &mut Expr,
    declarations: &BTreeMap<String, EffectDecl>,
    errors: &mut Vec<Diagnostic>,
) {
    let ExprKind::Handle { ret, ops, .. } = &expr.kind else {
        return;
    };
    if ret.name == HANDLER_HEAD {
        return;
    }
    let heads = heads(expr);
    if heads.len() == 1 && !ops.iter().any(|op| op.name.starts_with(HANDLER_SELECTION)) {
        return;
    }
    let mut labels = BTreeSet::new();
    for effect in &heads {
        if let Some(label) = &effect.label
            && !labels.insert(label)
        {
            errors.push(Diagnostic::new(
                "E0400",
                format!("duplicate label '{label}' in handler head"),
                expr.span.clone(),
            ));
        }
    }
    let mut groups = vec![Vec::new(); heads.len()];
    let owners: Vec<_> = ops
        .iter()
        .map(|op| owner(&op.name, &heads, declarations))
        .collect();
    let ExprKind::Handle { ops, .. } = &mut expr.kind else {
        unreachable!("checked handler");
    };
    for (mut op, selected) in std::mem::take(ops).into_iter().zip(owners) {
        match selected {
            Ok((index, name)) => {
                op.name = name;
                groups[index].push(op);
            }
            Err(message) => errors.push(Diagnostic::new("E0400", message, op.body.span.clone())),
        }
    }
    let mut explicit = None;
    let mut current = expr;
    let count = groups.len();
    for (index, group) in groups.into_iter().enumerate() {
        let ExprKind::Handle {
            body,
            state,
            ret,
            ops,
            ..
        } = &mut current.kind
        else {
            unreachable!("one handler per group");
        };
        *ops = group;
        if index == 0 && count > 1 {
            // The source return handles normal completion at the innermost
            // boundary. The other boundaries forward the resulting value.
            let identity = Clause::identity_handler_return(
                "$handler_return".into(),
                current.span.start.saturating_add(1),
                state.is_some(),
            );
            explicit = Some(std::mem::replace(ret.as_mut(), identity));
        } else if index + 1 == count {
            if let Some(original) = explicit.take() {
                **ret = original;
            }
        } else {
            ret.name = "return".into();
        }
        current = body;
    }
}
