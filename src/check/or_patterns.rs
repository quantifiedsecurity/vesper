//! Expand just the pattern rows for coverage and dispatch. The arm body is
//! retained once, independent of the product of its nested alternatives.
use crate::ast::{Expr, Pattern, PatternKind};
use crate::parser::OR_PATTERN_EXPANSION;
use std::borrow::Cow;

pub(crate) type Arm<'a> = (Cow<'a, Pattern>, &'a Expr);

pub(crate) fn arms(arms: &[(Pattern, Expr)]) -> Option<Vec<Arm<'_>>> {
    let mut rows = Vec::with_capacity(arms.len());
    let mut remaining = OR_PATTERN_EXPANSION;
    for (pattern, body) in arms {
        if pattern.has_alternatives() {
            remaining = remaining.checked_sub(cost(pattern).1)?;
            rows.extend(expand(pattern).into_iter().map(|p| (Cow::Owned(p), body)));
        } else {
            rows.push((Cow::Borrowed(pattern), body));
        }
    }
    Some(rows)
}

// Number of choices and their total pattern nodes. A product repeats each
// child's nodes once for every choice of its siblings.
fn cost(pattern: &Pattern) -> (usize, usize) {
    if let Some(branches) = pattern.alternatives() {
        return branches
            .iter()
            .map(|(_, p)| cost(p))
            .fold((0usize, 0usize), |a, b| {
                (a.0.saturating_add(b.0), a.1.saturating_add(b.1))
            });
    }
    let product = |children: &mut dyn Iterator<Item = &Pattern>| {
        let (count, nodes) = children.map(cost).fold((1usize, 0usize), |a, b| {
            (
                a.0.saturating_mul(b.0),
                a.1.saturating_mul(b.0)
                    .saturating_add(b.1.saturating_mul(a.0)),
            )
        });
        (count, nodes.saturating_add(count))
    };
    match &pattern.kind {
        PatternKind::Tuple(children) => product(&mut children.iter()),
        PatternKind::Constructor { fields, .. } => product(&mut fields.iter().map(|(_, p)| p)),
        _ => (1, 1),
    }
}

fn expand(pattern: &Pattern) -> Vec<Pattern> {
    if let Some(branches) = pattern.alternatives() {
        return branches
            .iter()
            .flat_map(|(_, branch)| expand(branch))
            .collect();
    }
    let make = |kind| Pattern {
        kind,
        span: pattern.span.clone(),
        integer_kind: pattern.integer_kind,
        float_kind: pattern.float_kind,
    };
    match &pattern.kind {
        PatternKind::Tuple(children) => choices(children.iter())
            .into_iter()
            .map(|row| make(PatternKind::Tuple(row)))
            .collect(),
        PatternKind::Constructor {
            name,
            fields,
            named,
        } => choices(fields.iter().map(|(_, p)| p))
            .into_iter()
            .map(|row| {
                make(PatternKind::Constructor {
                    name: name.clone(),
                    named: *named,
                    fields: fields
                        .iter()
                        .map(|(name, _)| name.clone())
                        .zip(row)
                        .collect(),
                })
            })
            .collect(),
        _ => vec![pattern.clone()],
    }
}

fn choices<'a>(children: impl Iterator<Item = &'a Pattern>) -> Vec<Vec<Pattern>> {
    let mut rows = vec![vec![]];
    for child in children {
        let mut expanded = expand(child);
        if expanded.len() == 1 {
            let child = expanded.pop().expect("one pattern choice");
            for row in &mut rows {
                row.push(child.clone());
            }
            continue;
        }
        rows = rows
            .into_iter()
            .flat_map(|prefix| {
                expanded.iter().map(move |child| {
                    let mut row = prefix.clone();
                    row.push(child.clone());
                    row
                })
            })
            .collect();
    }
    rows
}
