//! Instances from the installed Pact session's plan (self-hosting SH2 lane
//! 13, #1185).
//!
//! When the hybrid build's Vesper session answers
//! `VesperPactSession::mono_plan`, it decides what `Mono::instance` and
//! `Mono::instantiate_body` decide: which functions are bounded, every
//! instance (origin, name and type arguments, in creation order) and the
//! call each rewrite retargets. `Elaborator::instantiate_planned` then
//! only substitutes the type arguments into each instance's clone and
//! rewrites the planned calls, the same way `Mono::instantiate_body` does.
//! A module with `dyn` parameters or boxed objects stays on the Rust path:
//! its vtables and thunks are not part of the plan.

use super::*;

impl Mono<'_> {
    /// The installed session's instance plan for this module, or `None`
    /// when Rust plans it: the session is Rust's, the module has `dyn`
    /// parameters or boxed objects, a capability slot label needs
    /// restoring for the obligations (the plan checks the lexical ones),
    /// or the session declines or answers an instance of an unknown
    /// function.
    pub(super) fn planned_instances(&self) -> Option<MonoInstancePlan> {
        let SessionBackend::Vesper(vs) = &self.el.session else {
            return None;
        };
        if !self.el.dyn_params.is_empty() || !self.el.dyn_boxed.is_empty() {
            return None;
        }
        let input = self.build_input();
        if self.restores_slot_labels(&input) {
            return None;
        }
        let plan = vs.mono_plan(&input)?;
        plan.instances
            .iter()
            .all(|i| self.funcs.contains_key(&i.origin))
            .then_some(plan)
    }

    /// Whether `Mono::proof_input` would differ from `input`: a call's
    /// type argument or a walked type carries a capability slot label.
    fn restores_slot_labels(&self, input: &MonoCheckOutcome) -> bool {
        input.funcs.iter().any(|f| {
            f.calls
                .iter()
                .flat_map(|c| c.vars.iter().map(|(_, t)| t))
                .chain(&f.walked_types)
                .any(|t| {
                    let mut restored = t.clone();
                    self.restore_slot_labels(&mut restored);
                    restored != *t
                })
        })
    }
}

impl Elaborator {
    /// The monomorphized module of `module` (whose functions are `funcs`,
    /// by World name) under `plan`.
    pub(super) fn instantiate_planned(
        &self,
        module: Module,
        funcs: &BTreeMap<String, Function>,
        plan: MonoInstancePlan,
    ) -> Module {
        let bounded: BTreeSet<String> = plan.bounded.into_iter().collect();
        let mut rewrites: BTreeMap<&str, BTreeMap<(usize, usize), String>> = BTreeMap::new();
        for r in &plan.rewrites {
            rewrites
                .entry(r.caller.as_str())
                .or_default()
                .insert((r.span.start, r.span.end), r.target.clone());
        }
        let origins: BTreeMap<&str, &str> = plan
            .instances
            .iter()
            .map(|i| (i.name.as_str(), i.origin.as_str()))
            .collect();
        let origin_of = |target: &str| origins.get(target).map(|o| (*o).to_owned());
        let passes = receiver_passes(funcs);
        let mut bodies = BTreeMap::new();
        for (name, f) in funcs {
            if bounded.contains(name) {
                continue;
            }
            if let Some(calls) = rewrites.get(name.as_str()) {
                let mut f = f.clone();
                apply_rewrites(&mut f, calls, &passes, &origin_of);
                bodies.insert(name.clone(), f.body);
            }
        }
        let mut clones = Vec::with_capacity(plan.instances.len());
        for instance in &plan.instances {
            let mut clone = funcs[&instance.origin].clone();
            let vars: BTreeMap<String, Type> = instance.vars.iter().cloned().collect();
            substitute_function(&mut clone, &vars);
            clone.name = instance.name.clone();
            if let Some(calls) = rewrites.get(instance.name.as_str()) {
                apply_rewrites(&mut clone, calls, &passes, &origin_of);
            }
            clones.push((instance.origin.clone(), clone));
        }
        self.assemble(module, &bounded, bodies, clones)
    }
}

/// The pass of each function's first parameter (an inherent method's
/// receiver), by World name.
pub(super) fn receiver_passes(funcs: &BTreeMap<String, Function>) -> BTreeMap<String, Pass> {
    funcs
        .iter()
        .filter_map(|(n, f)| Some((n.clone(), f.params.first()?.pass)))
        .collect()
}

/// Makes each call of `f` at a span of `rewrites` call its target by name.
/// An inherent method call passes its receiver as the first argument, with
/// the receiver pass of the target's origin (`origin_of` names the function
/// an instance instantiates; any other target is its own origin).
pub(super) fn apply_rewrites(
    f: &mut Function,
    rewrites: &BTreeMap<(usize, usize), String>,
    passes: &BTreeMap<String, Pass>,
    origin_of: &dyn Fn(&str) -> Option<String>,
) {
    each_body_expr(f, &mut |e| {
        let Some(target) = rewrites.get(&(e.span.start, e.span.end)) else {
            return;
        };
        let ExprKind::Call {
            callee,
            args,
            types,
        } = &mut e.kind
        else {
            return;
        };
        // The instance is monomorphic: explicit type arguments of the
        // generic call (`max[i64](1, 2)`) no longer apply.
        types.clear();
        if let ExprKind::Field(base, _) = &callee.kind {
            // An inherent method call: the receiver is the first argument.
            let origin = origin_of(target).unwrap_or_else(|| target.clone());
            let (pass, explicit, operand) = match &base.kind {
                ExprKind::Unary(marker, operand)
                    if let Some(pass) = Pass::from_receiver_marker(marker) =>
                {
                    (pass, true, &**operand)
                }
                _ => (
                    passes.get(&origin).copied().unwrap_or_default(),
                    false,
                    &**base,
                ),
            };
            crate::check::call_markers::exclude_receiver((e.span.start, e.span.end), &operand.span);
            args.insert(
                0,
                Arg {
                    pass,
                    explicit,
                    projections: Vec::new(),
                    expr: operand.clone(),
                },
            );
        }
        let span = callee.span.clone();
        **callee = Expr {
            kind: ExprKind::Name(target.clone()),
            span,
        };
    });
}
