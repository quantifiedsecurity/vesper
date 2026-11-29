//! Elaborate named pattern rests before checking ownership and coverage.
use crate::{
    ast::{Diagnostic, ExprKind, PATTERN_REST, Pattern, PatternKind, Statement},
    check::World,
    parser::{ParseLimits, walk_exprs},
};

pub(crate) fn expand(world: &mut World, diagnostics: &mut Vec<Diagnostic>) {
    let mut functions = std::mem::take(&mut world.functions);
    let mut remaining = ParseLimits::default().max_tokens;
    for function in functions.values_mut() {
        let Some(body) = &mut function.body else {
            continue;
        };
        walk_exprs(body, &mut |expr| {
            let mut pattern =
                |pat: &mut Pattern| expand_pattern(pat, world, &mut remaining, diagnostics);
            match &mut expr.kind {
                ExprKind::Block { statements, .. } => {
                    for statement in statements {
                        if let Statement::Let { pat, .. } = statement {
                            pattern(pat);
                        }
                    }
                }
                ExprKind::Match { arms, .. } => {
                    for (pat, _) in arms {
                        pattern(pat);
                    }
                }
                ExprKind::For { pat, .. } => pattern(pat),
                ExprKind::Handle {
                    state, ret, ops, ..
                } => {
                    if let Some((pat, _)) = state {
                        pattern(pat);
                    }
                    for clause in std::iter::once(ret.as_mut()).chain(ops) {
                        for pat in &mut clause.pats {
                            pattern(pat);
                        }
                    }
                }
                _ => {}
            }
        });
    }
    world.functions = functions;
}

fn expand_pattern(
    pat: &mut Pattern,
    world: &World,
    remaining: &mut usize,
    diagnostics: &mut Vec<Diagnostic>,
) {
    match &mut pat.kind {
        PatternKind::Tuple(parts) => {
            for part in parts {
                expand_pattern(part, world, remaining, diagnostics);
            }
        }
        PatternKind::Constructor { name, fields, .. } => {
            for (_, field) in &mut *fields {
                expand_pattern(field, world, remaining, diagnostics);
            }
            if fields.last().is_none_or(|(field, _)| field != PATTERN_REST) {
                return;
            }
            let (_, wildcard) = fields.pop().expect("the rest marker was present");
            let Some((_, variant)) = world.constructor(name) else {
                return;
            };
            if !variant.named {
                diagnostics.push(Diagnostic::new(
                    "E0211",
                    "a rest pattern requires a constructor with named fields",
                    wildcard.span,
                ));
                return;
            }
            let explicit: std::collections::BTreeSet<&str> =
                fields.iter().map(|(field, _)| field.as_str()).collect();
            let omitted: Vec<_> = variant
                .fields
                .iter()
                .filter(|field| !explicit.contains(field.name.as_str()))
                .collect();
            let Some(budget) = remaining.checked_sub(omitted.len()) else {
                diagnostics.push(Diagnostic::new(
                    "E0211",
                    "rest pattern expansion exceeds the token limit",
                    wildcard.span,
                ));
                return;
            };
            *remaining = budget;
            fields.extend(
                omitted
                    .into_iter()
                    .map(|field| (field.name.clone(), wildcard.clone())),
            );
        }
        _ => {}
    }
}
