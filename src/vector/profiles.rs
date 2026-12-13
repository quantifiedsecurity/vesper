//! Specialize the built-in IsaProfile bound before ordinary trait resolution.
//! Only the profile parameter disappears. Nested calls see the same concrete
//! profile, and the normal Isa walker still checks every call and operation.
use super::{Intrinsic, Profile, is_profile_type};
use crate::ast::*;
use crate::check::World;
use crate::regions::generics::{Specialized, item_functions, with_clones};
use std::collections::{BTreeMap, BTreeSet};

const BOUND: &str = "IsaProfile";
const PROFILE_ERROR: &str = "E1404";
const INSTANCE: &str = "$isa$";

/// Pact resolves nested trait arguments by nominal constructor. Keep these
/// declarations private to its prelude so ordinary checking still validates
/// vector shapes and uses the native layout.
pub(crate) fn register_trait_types(module: &Module, prelude: &mut World) {
    fn register(ty: &Type, prelude: &mut World) {
        if let Type::Tuple(args) | Type::Named(_, args) = ty {
            for arg in args {
                register(arg, prelude);
            }
        }
        let name = ty.name();
        let params: &[&str] = match name {
            super::VVEC | super::VMASK => &["P", "T"],
            n if Profile::from_name(n).is_some() => &[],
            _ => return,
        };
        prelude.adts.entry(name.into()).or_insert_with(|| Adt {
            name: name.into(),
            mode: Mode::Copy,
            generics: params
                .iter()
                .map(|s| Generic {
                    name: (*s).into(),
                    bound: Mode::Copy,
                    row: false,
                })
                .collect(),
            variants: vec![],
            is_enum: false,
            tile_width: None,
            wire: false,
            span: 0..0,
        });
    }
    for bound in &module.trait_bounds {
        for arg in &bound.trait_ref.args {
            register(arg, prelude);
        }
    }
    for item in &module.items {
        if let Item::Conformance(c) = item {
            for arg in &c.trait_ref.args {
                register(arg, prelude);
            }
        }
    }
}

fn instance_name(name: &str, profile: Profile) -> String {
    format!("{name}{INSTANCE}{}", profile.name())
}

/// Run a nullary profile-polymorphic entry point on this host. Probe at
/// the JIT boundary only. Cross-compilation and ordinary Isa::supported
/// continue to use the target flags, never the build machine's CPUID.
#[cfg(not(target_arch = "wasm32"))]
pub fn dispatch_simd(
    module: &Module,
    entry: &str,
) -> Result<(Profile, crate::runtime::Value), String> {
    let (profile, world, name) = select_entry(module, entry)?;
    crate::native::jit_simd(&world, &name, profile).map(|value| (profile, value))
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn select_entry(
    module: &Module,
    entry: &str,
) -> Result<(Profile, World, String), String> {
    let profile = [
        Profile::Sve2,
        Profile::Rvv1,
        Profile::Avx512,
        Profile::Avx2,
        Profile::Baseline128,
    ]
    .into_iter()
    .find(|&p| detected(p) && super::host_enabled(p))
    .ok_or("no supported SIMD profile on this host")?;
    let selected = specialize_entry(module, Some((entry, profile)))
        .map_err(|errors| format!("{errors:?}"))?
        .ok_or("entry needs a single IsaProfile type parameter")?;
    let mut checked = crate::check::check(&selected.module);
    selected.relocate(&mut checked.diagnostics);
    if !checked.diagnostics.is_empty() {
        return Err(format!("{:?}", checked.diagnostics));
    }
    let name = instance_name(entry, profile);
    let f = checked
        .world
        .functions
        .get(&name)
        .ok_or("missing SIMD entry")?;
    if !f.generics.is_empty()
        || f.effects.tail.is_some()
        || !matches!(f.effects.instances.as_slice(), [effect] if super::profile_of(effect)==Some(profile))
    {
        return Err("expected fn entry[P: IsaProfile](...) -> R eff [Isa[P]]".into());
    }
    Ok((profile, checked.world, name))
}

#[cfg(not(target_arch = "wasm32"))]
fn detected(profile: Profile) -> bool {
    if profile.is_scalable() {
        return profile.host_lanes().is_some();
    }
    #[cfg(target_arch = "x86_64")]
    {
        let avx2 = std::is_x86_feature_detected!("avx2") && std::is_x86_feature_detected!("fma");
        match profile {
            Profile::Baseline128 => std::is_x86_feature_detected!("sse2"),
            Profile::Avx2 => avx2,
            Profile::Avx512 => {
                avx2 && std::is_x86_feature_detected!("avx512f")
                    && std::is_x86_feature_detected!("avx512vl")
            }
            _ => false,
        }
    }
    #[cfg(target_arch = "aarch64")]
    {
        profile == Profile::Baseline128 && std::arch::is_aarch64_feature_detected!("neon")
    }
    #[cfg(not(any(target_arch = "x86_64", target_arch = "aarch64")))]
    {
        let _ = profile;
        false
    }
}

fn profile_bound(b: &TraitBoundSyntax) -> bool {
    b.trait_ref.package.is_none() && b.trait_ref.name == BOUND
}

struct Kernel<'a> {
    function: &'a Function,
    position: usize,
}

#[derive(Default)]
struct Instances<'a> {
    kernels: BTreeMap<String, Kernel<'a>>,
    seen: BTreeMap<String, BTreeSet<Profile>>,
    pending: Vec<(String, Profile)>,
    errors: Vec<Diagnostic>,
}

impl Instances<'_> {
    fn request(&mut self, name: &str, profile: Profile) -> String {
        if self
            .seen
            .entry(name.to_owned())
            .or_default()
            .insert(profile)
        {
            self.pending.push((name.to_owned(), profile));
        }
        instance_name(name, profile)
    }

    fn calls(&mut self, f: &mut Function, binding: Option<(&str, Profile)>) {
        let Some(body) = &mut f.body else { return };
        crate::parser::walk_exprs(body, &mut |e| {
            let ExprKind::Call { callee, types, .. } = &mut e.kind else {
                return;
            };
            let ExprKind::Name(name) = &mut callee.kind else {
                return;
            };
            if let Some((param, profile)) = binding
                && let Some((prefix, op @ ("active_mask" | "lanes"))) = name.split_once("::")
                && prefix == param
            {
                *name = format!("{}::{op}", profile.name());
            }
            let Some(kernel) = self.kernels.get(name) else {
                return;
            };
            let pos = kernel.position;
            let Some(profile) = types.get(pos).and_then(|ty| match ty {
                Type::Named(n, args) if args.is_empty() => Profile::from_name(n),
                _ => None,
            }) else {
                self.errors.push(Diagnostic::new(
                    PROFILE_ERROR,
                    format!("'{name}' requires an explicit ISA profile"),
                    e.span.clone(),
                ));
                return;
            };
            types.remove(pos);
            *name = self.request(name, profile);
        });
    }
}

pub(crate) fn specialize(module: &Module) -> Result<Option<Specialized>, Vec<Diagnostic>> {
    specialize_entry(module, None)
}

fn specialize_entry(
    module: &Module,
    entry: Option<(&str, Profile)>,
) -> Result<Option<Specialized>, Vec<Diagnostic>> {
    if !module.trait_bounds.iter().any(profile_bound) {
        return Ok(None);
    }
    let mut instances = Instances::default();
    for b in module.trait_bounds.iter().filter(|b| profile_bound(b)) {
        let kernel = module.items.iter().find_map(|item| {
            let Item::Function(f) = item else { return None };
            if f.name != b.owner {
                return None;
            }
            let position = f
                .generics
                .iter()
                .position(|g| !g.row && g.name == b.param)?;
            Some(Kernel {
                function: f,
                position,
            })
        });
        let Some(kernel) = kernel else {
            return Err(vec![Diagnostic::new(
                PROFILE_ERROR,
                "IsaProfile requires a function type parameter",
                b.span.clone(),
            )]);
        };
        if !b.trait_ref.args.is_empty()
            || instances.kernels.insert(b.owner.clone(), kernel).is_some()
        {
            return Err(vec![Diagnostic::new(
                PROFILE_ERROR,
                "a kernel takes one IsaProfile bound without arguments",
                b.span.clone(),
            )]);
        }
    }
    if let Some((entry, profile)) = entry {
        if !instances.kernels.contains_key(entry) {
            return Ok(None);
        }
        instances.request(entry, profile);
    }
    let mut out = module.clone();
    out.items.retain(
        |item| !matches!(item, Item::Function(f) if instances.kernels.contains_key(&f.name)),
    );
    out.trait_bounds
        .retain(|b| !instances.kernels.contains_key(&b.owner));
    for item in &mut out.items {
        for f in item_functions(item) {
            instances.calls(f, None);
        }
    }
    let mut clones = Vec::new();
    // Each pair is enqueued at most once, even for recursive kernels.
    // Uncalled declarations are still checked at the baseline width.
    let origins = instances.kernels.keys().cloned().collect::<Vec<_>>();
    let mut unused = origins.into_iter();
    loop {
        if instances.pending.is_empty() {
            let Some(origin) = unused.find(|n| !instances.seen.contains_key(n)) else {
                break;
            };
            instances.request(&origin, Profile::Baseline128);
        }
        while let Some((name, profile)) = instances.pending.pop() {
            let kernel = &instances.kernels[&name];
            let mut f = kernel.function.clone();
            f.name = instance_name(&name, profile);
            let param = f.generics.remove(kernel.position).name;
            let vars = BTreeMap::from([(param.clone(), Type::named(profile.name()))]);
            crate::pact_frontend::walk_function(&mut f, &mut |t| *t = substitute(t, &vars));
            instances.calls(&mut f, Some((&param, profile)));
            for bound in module
                .trait_bounds
                .iter()
                .filter(|b| b.owner == name && !profile_bound(b))
            {
                let mut bound = bound.clone();
                bound.owner = f.name.clone();
                for arg in &mut bound.trait_ref.args {
                    *arg = substitute(arg, &vars);
                }
                out.trait_bounds.push(bound);
            }
            clones.push(Item::Function(Box::new(f)));
        }
    }
    if !instances.errors.is_empty() {
        return Err(instances.errors);
    }
    Ok(Some(with_clones(out, clones)))
}

pub(crate) fn method_path(ty: &Type, method: &str) -> Option<String> {
    if !is_profile_type(ty) {
        return None;
    }
    let path = format!("{}::{method}", ty.name());
    matches!(Intrinsic::lookup(&path), Some(Ok(_))).then_some(path)
}

/// A method call is sugar for a reserved path only when the checker
/// established a profile vector or mask receiver. Preserve operand spans,
/// evaluation order and unrelated user methods with the same spelling.
pub(crate) fn methods(module: &Module, world: &World) -> Option<Module> {
    if !world.types.values().any(is_profile_type) {
        return None;
    }
    let mut out = module.clone();
    let mut changed = false;
    for item in &mut out.items {
        for f in item_functions(item) {
            let Some(body) = &mut f.body else { continue };
            crate::parser::walk_exprs(body, &mut |e| {
                let ExprKind::Call { callee, args, .. } = &mut e.kind else {
                    return;
                };
                let ExprKind::Field(base, method) = &callee.kind else {
                    return;
                };
                let (receiver, marker) = match &base.kind {
                    ExprKind::Unary(op, inner) if Pass::from_receiver_marker(op).is_some() => {
                        (inner, Pass::from_receiver_marker(op))
                    }
                    _ => (base, None),
                };
                let Some(ty) = world.types.get(&(receiver.span.start, receiver.span.end)) else {
                    return;
                };
                let Some(name) = method_path(ty, method) else {
                    return;
                };
                args.insert(
                    0,
                    Arg {
                        pass: marker.unwrap_or(Pass::In),
                        explicit: marker.is_some(),
                        expr: (**receiver).clone(),
                        projections: vec![],
                    },
                );
                callee.kind = ExprKind::Name(name);
                changed = true;
            });
        }
    }
    changed.then_some(out)
}
