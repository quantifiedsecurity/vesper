//! Lower typed struct updates to ordinary bindings and construction.
//! User-written operands keep their spans and evaluation order.
use crate::ast::*;
use crate::check::World;
use crate::parser::{ParseLimits, walk_exprs};

pub(super) fn desugar(
    module: &Module,
    world: &World,
    after: usize,
) -> Result<Option<Module>, Diagnostic> {
    let mut module = module.clone();
    let mut rewriter = Rewriter {
        world,
        next: after,
        remaining: ParseLimits::default().max_tokens,
        error: None,
        changed: false,
    };
    for item in &mut module.items {
        let functions: &mut [Function] = match item {
            Item::Function(f) => std::slice::from_mut(f.as_mut()),
            Item::Impl { methods, .. } => methods,
            Item::Trait(declaration) => &mut declaration.methods,
            Item::Conformance(declaration) => &mut declaration.methods,
            Item::Adt(_) | Item::Effect(_) => continue,
        };
        for function in functions {
            if let Some(body) = &mut function.body {
                walk_exprs(body, &mut |expr| rewriter.rewrite(expr));
            }
        }
    }
    rewriter
        .error
        .map_or_else(|| Ok(rewriter.changed.then_some(module)), Err)
}

struct Rewriter<'a> {
    world: &'a World,
    next: usize,
    remaining: usize,
    error: Option<Diagnostic>,
    changed: bool,
}

impl Rewriter<'_> {
    fn span(&mut self) -> Span {
        let start = self.next;
        self.next += 1;
        start..self.next
    }

    fn rewrite(&mut self, expr: &mut Expr) {
        let ExprKind::Struct { name, fields } = &mut expr.kind else {
            return;
        };
        if self.error.is_some() || fields.last().is_none_or(|(field, _)| field != STRUCT_BASE) {
            return;
        }
        let Some((adt, variant)) = self.world.constructor(name) else {
            return;
        };
        let Some(Type::Named(_, arguments)) =
            self.world.types.get(&(expr.span.start, expr.span.end))
        else {
            // A diverging expression earlier in a block can leave this
            // expression unreachable and without a checked type.
            return;
        };
        let Some(remaining) = self.remaining.checked_sub(variant.fields.len()) else {
            self.error = Some(Diagnostic::new(
                "E0204",
                "struct update expansion exceeds the token limit",
                expr.span.clone(),
            ));
            return;
        };
        self.remaining = remaining;
        let bindings = adt
            .generics
            .iter()
            .zip(arguments)
            .map(|(g, ty)| (g.name.clone(), ty.clone()))
            .collect();
        let name = name.clone();
        let mut fields = std::mem::take(fields);
        let (_, base) = fields.pop().expect("update has a base");
        let mut statements = Vec::with_capacity(fields.len() + 1);
        let mut updated = std::collections::BTreeMap::new();
        for (name, value) in fields {
            let field = variant
                .fields
                .iter()
                .find(|field| field.name == name)
                .expect("checked field");
            let span = self.span();
            let temporary = format!("$update{}", span.start);
            statements.push(Statement::Let {
                pat: Pattern {
                    kind: PatternKind::Bind(temporary.clone()),
                    span,
                    integer_kind: None,
                    float_kind: None,
                },
                value,
                ty: substitute(&field.ty, &bindings),
                mutable: false,
            });
            updated.insert(name, temporary);
        }
        let mut pattern_fields = Vec::with_capacity(variant.fields.len());
        let mut result_fields = Vec::with_capacity(variant.fields.len());
        for field in &variant.fields {
            let span = self.span();
            let (binding, pattern) = match updated.remove(&field.name) {
                Some(binding) => (binding, PatternKind::Wild),
                None => {
                    let binding = format!("$update{}", span.start);
                    (binding.clone(), PatternKind::Bind(binding))
                }
            };
            pattern_fields.push((
                field.name.clone(),
                Pattern {
                    kind: pattern,
                    span,
                    integer_kind: None,
                    float_kind: None,
                },
            ));
            result_fields.push((
                field.name.clone(),
                Expr {
                    kind: ExprKind::Name(binding),
                    span: self.span(),
                },
            ));
        }
        let base_span = base.span.clone();
        statements.push(Statement::Let {
            pat: Pattern {
                kind: PatternKind::Constructor {
                    name: name.clone(),
                    fields: pattern_fields,
                    named: true,
                },
                span: base_span,
                integer_kind: None,
                float_kind: None,
            },
            ty: Type::Infer,
            value: base,
            mutable: false,
        });
        self.changed = true;
        expr.kind = ExprKind::Block {
            statements,
            tail: Some(Box::new(Expr {
                kind: ExprKind::Struct {
                    name,
                    fields: result_fields,
                },
                span: self.span(),
            })),
        };
    }
}
