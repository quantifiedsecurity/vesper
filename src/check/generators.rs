use super::*;

fn exhaustion_owner(function: &str) -> Option<&str> {
    let (owner, method) = function.rsplit_once("::")?;
    (method == GENERATOR_EXHAUST_METHOD).then_some(owner)
}

/// A zero-argument drain may discard only items that permit implicit drop.
/// Decide after collecting types so aliases and generic bounds have their
/// ordinary ownership modes, including for types declared in other modules.
pub(super) fn remove_undrainable_methods(world: &mut World) {
    const NEXT_METHOD: &str = "next";
    let methods = world
        .functions
        .keys()
        .filter_map(|name| {
            let owner = exhaustion_owner(name)?;
            let next = world.functions.get(&format!("{owner}::{NEXT_METHOD}"))?;
            let Type::Named(option, args) = &next.result else {
                return None;
            };
            let [item] = args.as_slice() else { return None };
            if option != "Option" {
                return None;
            }
            let bounds = next
                .generics
                .iter()
                .map(|param| (param.name.clone(), param.bound))
                .collect();
            (world.mode(item, &bounds) == Mode::Linear)
                .then(|| format!("{owner}::{GENERATOR_DRAIN_METHOD}"))
        })
        .collect::<Vec<_>>();
    for method in methods {
        world.functions.remove(&method);
    }
}

/// A generated exhaustion witness destructures the idle continuation only.
/// The compiler invokes this unspellable method on the value exchanged for
/// the idle state or after a step returned None. A tag mismatch still traps.
pub(super) fn is_idle_assertion(
    world: &World,
    function: &str,
    arms: &[(Pattern, Expr)],
    ty: &Type,
) -> bool {
    let Some(owner) = exhaustion_owner(function).and_then(|owner| world.adts.get(owner)) else {
        return false;
    };
    let [(pattern, body)] = arms else {
        return false;
    };
    let PatternKind::Constructor { name, fields, .. } = &pattern.kind else {
        return false;
    };
    fields.is_empty()
        && matches!(&body.kind, ExprKind::Tuple(values) if values.is_empty())
        && owner.mode == Mode::Linear
        && owner.variants.first().is_some_and(|variant| {
            variant
                .fields
                .iter()
                .any(|field| field.name == GENERATOR_STATE_FIELD && field.ty.name() == ty.name())
        })
        && world.constructor(name).is_some_and(|(state, variant)| {
            state.name == ty.name()
                && state.mode == Mode::Linear
                && state.is_enum
                && variant.fields.is_empty()
                && state
                    .variants
                    .last()
                    .is_some_and(|last| last.name == variant.name)
        })
}
