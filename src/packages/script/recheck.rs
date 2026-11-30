//! Declaration-only planning for a native package graph whose full check can
//! be composed from independent unit checks.

use super::*;
use crate::{
    ast::{Expr, ExprKind, Literal},
    check::World,
    native::export::{self, LibraryInterface},
};

/// Inputs to the same checked-object derivations used by the full-world path.
/// Planning alone is insufficient to accept a program. The caller must have
/// an existing receipt and every library must have a receipt or pass a check.
pub struct NativeRecheck {
    pub context: World,
    pub libraries: LibraryInterface,
    pub interfaces: BTreeMap<String, Vec<u8>>,
    pub caller_input: Vec<u8>,
    pub leaf_modules: BTreeMap<String, NativePackageUnit>,
}

impl NativeDependencies {
    pub fn recheck_plan(&self, module: &Module, sources: &SourceMap) -> Option<NativeRecheck> {
        if self.separate_leaves.is_empty() {
            return None;
        }
        let Module {
            items,
            source_layout: _,
            type_aliases,
            symbolic_array_lengths,
            sugar_origins,
            model_uses,
            trait_bounds,
            uses,
            public_items,
        } = module;
        if *symbolic_array_lengths
            || !type_aliases.is_empty()
            || !sugar_origins.is_empty()
            || !model_uses.is_empty()
            || !trait_bounds.is_empty()
            || !uses.is_empty()
        {
            return None;
        }

        let mut context = World::default();
        let mut implementations = Vec::new();
        let mut declarations = BTreeMap::new();
        let mut caller = Module {
            public_items: public_items.clone(),
            ..Default::default()
        };
        for item in items {
            let Item::Function(f) = item else {
                return None;
            };
            if !separate_signature(f) || f.fip || f.name.starts_with(CONST_PREFIX) {
                return None;
            }
            let owner = &sources.files[sources.file_at(f.span.start)?]
                .id
                .as_ref()?
                .package;
            let mut declaration = f.as_ref().clone();
            declaration.body = None;
            if context
                .functions
                .insert(f.name.clone(), declaration.clone())
                .is_some()
            {
                return None;
            }
            if let Some(leaf) = self.separate_leaves.get(owner) {
                if !leaf.functions.contains(&f.name) {
                    return None;
                }
                if self.dependency_exports[owner].contains(&f.name) {
                    declarations.insert(f.name.clone(), declaration);
                }
                implementations.push(item.clone());
            } else {
                caller.items.push(item.clone());
            }
        }
        // Interprocedural result-range inference may make an operation valid
        // only for a particular dependency body. Permit just the total scalar
        // forms below, with no range-sensitive operations or elaboration.
        let mut callees = BTreeMap::new();
        for item in items {
            let Item::Function(f) = item else {
                return None;
            };
            let mut calls = BTreeSet::new();
            if !scalar_body(f.body.as_ref()?, f, &context, &mut calls) {
                return None;
            }
            callees.insert(f.name.clone(), calls);
        }

        let public: BTreeSet<_> = declarations.keys().cloned().collect();
        let libraries = export::plan_native(
            &context,
            &public,
            NATIVE_SCRIPT_LIBRARY,
            &Default::default(),
        )
        .ok()?;
        if libraries.is_v2() || libraries.functions.len() != public.len() {
            return None;
        }
        let symbols = libraries
            .functions
            .iter()
            .map(|f| (f.name.clone(), f.symbol.clone()))
            .collect();
        caller.items.extend(
            declarations
                .values()
                .map(|f| Item::Function(Box::new(f.clone()))),
        );
        let caller_input = caller_fingerprint_input(&mut caller)?;
        let interfaces = self.leaf_headers(&context, &libraries)?;
        let leaf_modules =
            self.leaf_modules(sources, implementations, &callees, &symbols, &declarations)?;
        Some(NativeRecheck {
            context,
            libraries,
            interfaces,
            caller_input,
            leaf_modules,
        })
    }
}

fn scalar_body(
    expr: &Expr,
    function: &Function,
    context: &World,
    calls: &mut BTreeSet<String>,
) -> bool {
    let mut value = |expr| scalar_body(expr, function, context, calls);
    match &expr.kind {
        ExprKind::Literal(Literal::Int(_) | Literal::Bool(_) | Literal::Float(_)) => true,
        ExprKind::Name(name) => function.params.iter().any(|p| p.name == *name),
        ExprKind::Tuple(fields) => fields.is_empty(),
        ExprKind::Block { statements, tail } => {
            statements.is_empty() && tail.as_deref().is_none_or(value)
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => value(condition) && value(then) && otherwise.as_deref().is_none_or(value),
        ExprKind::Binary(op, left, right) => {
            matches!(
                op.as_str(),
                "+%" | "-%" | "*%" | "==" | "!=" | "<" | "<=" | ">" | ">=" | "&&" | "||"
            ) && value(left)
                && value(right)
        }
        ExprKind::Call {
            callee,
            types,
            args,
        } => {
            let ExprKind::Name(name) = &callee.kind else {
                return false;
            };
            if !context.functions.contains_key(name)
                || function.params.iter().any(|p| p.name == *name)
                || !types.is_empty()
                || !args
                    .iter()
                    .all(|arg| arg.pass == Pass::In && value(&arg.expr))
            {
                return false;
            }
            calls.insert(name.clone());
            true
        }
        _ => false,
    }
}
