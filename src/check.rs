//! Bidirectional type/mode inference and path-sensitive place capability checking.
mod bindings;
mod bitwuzla;
mod clock_ops;
mod clock_quotient;
mod contracts;
pub use contracts::Contracts;
pub mod fission;
mod ghost;
pub(crate) mod modes_4axis;
mod out_dest;
pub(crate) use out_dest::{
    bounded_slice as bounded_out_slice, index as out_index, indexed as out_indexed,
    slice as out_slice,
};
mod refinements;
mod resource_grades;
use self::bindings::Bindings;
use self::out_dest::{OUT_ERROR, UNINIT, out_parameter};
pub(crate) use crate::ast::OUT_STORAGE;
pub use crate::ast::free_names;
pub(crate) use crate::ast::pattern_names;
use crate::ast::*;
use std::borrow::Cow;
use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};
use std::rc::Rc;
use std::sync::{
    LazyLock,
    atomic::{AtomicU64, Ordering},
};
#[path = "vector/check.rs"]
mod vector_check;

#[path = "regions/check.rs"]
mod region_rules;

#[path = "float_math/check.rs"]
mod float_math_rules;
#[path = "integer_widths/check.rs"]
mod integer_widths_rules;
#[path = "tiled/check.rs"]
mod tiled_rules;

#[path = "check/or_patterns.rs"]
pub(crate) mod or_patterns;

#[path = "check/struct_updates.rs"]
mod struct_updates;

#[path = "arrays/check.rs"]
mod array_rules;
#[path = "check/call_facts.rs"]
mod call_facts;
#[path = "loops/for_sequences.rs"]
mod for_sequences;
mod generators;
#[path = "check/handler_groups.rs"]
mod handler_groups;
#[path = "check/layered.rs"]
mod layered;
#[path = "integer_widths/literal_typing.rs"]
mod literal_typing;
#[path = "loops/check.rs"]
mod loop_rules;
#[path = "check/script_ops.rs"]
mod script_ops;
#[path = "check/sugar.rs"]
mod sugar;
#[path = "loops/try_option.rs"]
mod try_option;
#[path = "check/world_mode.rs"]
mod world_mode;
pub use world_mode::AdtTable;

#[path = "check/call_markers.rs"]
pub mod call_markers;

const TRY_OPERAND: &str = "'?' requires Result[T, E], or Option[T] in a function returning Option";
const STRUCT_UPDATE_PROBE_LIMIT: usize = 64;
#[path = "seq/check.rs"]
mod seq_rules;
#[path = "strings/check.rs"]
mod string_rules;

#[derive(Debug, Clone, Default, PartialEq)]
pub struct World {
    /// Source contracts kept separately from the layout types of the checked ABI.
    pub contracts: Contracts,
    /// The already checked proof-bearing projection for Lean extraction.
    /// Executable backends only traverse the outer world's definitions.
    pub proof_world: Option<Box<World>>,
    pub adts: AdtTable,
    pub functions: BTreeMap<String, Function>,
    /// Checked constant aggregates laid out as immutable native data.
    pub constant_tables: BTreeMap<String, crate::arrays::StaticConstant>,
    pub effects: BTreeMap<String, EffectDecl>,
    pub types: TypeMap,
    pub moves: BTreeMap<(usize, usize), Vec<Place>>,
    pub function_results: BTreeMap<String, Type>,
    pub handler_effects: BTreeMap<(usize, usize), Effects>,
    pub fission: fission::Facts,
    /// Primitive operations which can raise Fail[RuntimeError].
    pub partial_ops: BTreeSet<(usize, usize)>,
    /// Checked integer operations which can raise Fail[ArithOverflow]. Spans
    /// absent here were proved in range (see `vesper.arith.checked/1`).
    pub overflow_ops: BTreeSet<(usize, usize)>,
    /// Typed storage declarations, disambiguated from bindings named uninit.
    pub uninitialized: BTreeSet<(usize, usize)>,
    pub initializers: BTreeSet<(usize, usize)>,
    /// `try_get`/`try_get_mut` calls that are the scrutinee of an element
    /// view `match` (§13): their `Some` binding names the element in place
    /// instead of a copy of it.
    pub element_views: BTreeMap<(usize, usize), Pass>,
    pub guarded_borrows: BTreeSet<(usize, usize)>,
    /// Lent closures (§4.2), by the name of their body's function
    /// ([`crate::ir::nested_name`]): the names each borrows `in` from its
    /// enclosing scope for the call it is lent to.
    pub lent_closures: BTreeMap<String, BTreeSet<String>>,
    /// Joined children whose captured records are borrowed exclusively
    /// on one or more paths. Checked by scope and binding identity.
    pub scoped_writes: BTreeMap<String, BTreeSet<String>>,
    pub string_capacity: usize,
    pub calls: SourceTable<BTreeMap<String, Type>>,
    /// Source labels of uniquely identifiable lexical slots passed to a
    /// monomorphized function, indexed by function name and effect position.
    pub formal_slot_labels: BTreeMap<String, BTreeMap<usize, String>>,
    /// Source trait/model elaboration metadata (empty without traits).
    pub elaboration: Elaboration,
    /// Names of the generated transcendental prelude functions this module
    /// uses (`vesper.float.ieee754/1`); a user definition of the same name
    /// is not one.
    pub float_prelude: BTreeSet<String>,
    /// Names of the string prelude functions this module received
    /// (`String::push_char`, `Str::next_char`, ...; §13 strings).
    pub string_prelude: BTreeSet<String>,
    /// Whether the module received the atomic prelude (`Atomic[T]`,
    /// `MemoryOrder`; [`crate::atomics`]).
    pub atomic_prelude: bool,
    /// Whether the module received the scoped-worker prelude
    /// (`parallel_for`; [`crate::atomics`]).
    pub workers_prelude: bool,
    /// Second-class trait objects: `dyn` parameters, vtable stubs and the
    /// vtables the program needs (empty without `dyn`; §7.1).
    pub dyn_objects: crate::dyn_trait::DynObjects,
}
impl World {
    pub fn collect(module: &Module) -> (Self, Vec<Diagnostic>) {
        let mut w = Self::default();
        let mut errors = vec![];
        static BUILTINS: LazyLock<Vec<Item>> = LazyLock::new(|| {
            crate::parser::parse(&format!("copy enum Option[T] {{ None, Some(T) }} copy enum Result[T, E] {{ Ok(T), Err(E) }} copy enum RuntimeError {{ DivisionByZero, IndexOutOfBounds }} {} effect Fail[E] {{ fn raise(sink error: E) -> Never; }}", crate::numeric::OVERFLOW_DECLARATION)).module.items
        });
        let regions = crate::regions::needs_prelude(module).then(crate::regions::prelude);
        let fip = crate::fip::needs_prelude(module).then(crate::fip::prelude);
        let builtins = BUILTINS
            .iter()
            .chain(regions.iter().flat_map(|items| items.iter()))
            .chain(fip.iter().flat_map(|items| items.iter()));
        let builtin_count =
            BUILTINS.len() + regions.map_or(0, <[Item]>::len) + fip.as_ref().map_or(0, Vec::len);
        // Built-in secret operations used by the module (§23.2).
        let secret_prelude = crate::capability_effects::secret_prelude(module);
        // Byte-order intrinsics used by the module (`vesper.arith.checked/1`).
        let width_prelude = crate::integer_widths::prelude(
            module,
            crate::integer_widths::module_end(&secret_prelude),
        );
        // Transcendental functions used by the module (`vesper.float.ieee754/1`).
        let float_prelude = crate::float_math::prelude(
            module,
            crate::integer_widths::module_end(&secret_prelude)
                .max(crate::integer_widths::module_end(&width_prelude)),
        );
        // UTF-8 string operations used by the module (§13 strings).
        let string_prelude = crate::strings::prelude(
            module,
            crate::integer_widths::module_end(&secret_prelude)
                .max(crate::integer_widths::module_end(&width_prelude))
                .max(crate::integer_widths::module_end(&float_prelude)),
        );
        // Atomic cells and memory orders used by the module (`atomics`).
        let atomic_prelude = crate::atomics::prelude(
            module,
            crate::integer_widths::module_end(&secret_prelude)
                .max(crate::integer_widths::module_end(&width_prelude))
                .max(crate::integer_widths::module_end(&float_prelude))
                .max(crate::integer_widths::module_end(&string_prelude)),
        );
        // `Option` methods used by the module (`x.unwrap_or(0)`).
        let option_prelude = crate::option_methods::prelude(
            module,
            crate::integer_widths::module_end(&secret_prelude)
                .max(crate::integer_widths::module_end(&width_prelude))
                .max(crate::integer_widths::module_end(&float_prelude))
                .max(crate::integer_widths::module_end(&string_prelude))
                .max(crate::integer_widths::module_end(&atomic_prelude)),
        );
        w.atomic_prelude = atomic_prelude
            .items
            .iter()
            .any(|i| matches!(i, Item::Adt(a) if a.name == crate::atomics::ATOMIC_TYPE));
        w.workers_prelude = atomic_prelude
            .items
            .iter()
            .any(|i| matches!(i, Item::Function(f) if f.name == crate::atomics::PARALLEL_FOR));
        w.string_prelude = crate::strings::prelude_function_names(&string_prelude);
        w.float_prelude = float_prelude
            .items
            .iter()
            .filter_map(|item| match item {
                Item::Function(f) => Some(f.name.clone()),
                _ => None,
            })
            .collect();
        for (index, item) in builtins
            .chain(module.items.iter())
            .chain(secret_prelude.items.iter())
            .chain(width_prelude.items.iter())
            .chain(float_prelude.items.iter())
            .chain(string_prelude.items.iter())
            .chain(atomic_prelude.items.iter())
            .chain(option_prelude.items.iter())
            .enumerate()
        {
            match item {
                Item::Adt(a) => {
                    if matches!(a.name.as_str(), "Unit" | "Never" | "String" | "Str") {
                        errors.push(Diagnostic::new(
                            "E0100",
                            format!("'{}' is a reserved builtin type", a.name),
                            a.span.clone(),
                        ));
                    }
                    if w.adts.insert(a.name.clone(), a.clone()).is_some() {
                        errors.push(Diagnostic::new(
                            "E0100",
                            format!("duplicate type '{}'", a.name),
                            a.span.clone(),
                        ));
                    }
                }
                Item::Effect(e) => {
                    if index >= builtin_count
                        && e.name == crate::regions::REGION_EFFECT
                        && builtin_count > 0
                        && crate::regions::needs_prelude(module)
                    {
                        errors.push(
                            Diagnostic::new(
                                "E0797",
                                "'Region' is the built-in Strata region effect",
                                e.span.clone(),
                            )
                            .with_help("open a lexical region with `region r { ... }`"),
                        );
                        continue;
                    }
                    if crate::capability_effects::is_capability_effect(&e.name) {
                        errors.push(crate::capability_effects::reserved_declaration(
                            &e.name,
                            e.span.clone(),
                        ));
                        continue;
                    }
                    if w.effects.insert(e.name.clone(), e.clone()).is_some() {
                        errors.push(Diagnostic::new(
                            "E0100",
                            format!("duplicate effect '{}'", e.name),
                            e.span.clone(),
                        ));
                    }
                }
                Item::Function(f) => {
                    if crate::numeric::wrapping_intrinsic(&f.name).is_some()
                        || ((f.name == crate::integer_widths::MUL_WIDE
                            || crate::integer_widths::bit_builtin(&f.name).is_some()
                            || crate::integer_widths::checked_builtin(&f.name).is_some())
                            && (builtin_count..builtin_count + module.items.len()).contains(&index))
                    {
                        errors.push(Diagnostic::new(
                            "E0100",
                            format!("'{}' is a reserved arithmetic intrinsic", f.name),
                            f.span.clone(),
                        ));
                    }
                    if w.functions.insert(f.name.clone(), (**f).clone()).is_some() {
                        errors.push(Diagnostic::new(
                            "E0100",
                            format!("duplicate function '{}'", f.name),
                            f.span.clone(),
                        ));
                    }
                }
                // Elaborated by `pact_frontend` into generated functions.
                Item::Trait(_) | Item::Conformance(_) => {}
                Item::Impl {
                    ty,
                    generics,
                    methods,
                } => {
                    for method in methods {
                        let mut f = method.clone();
                        f.name = format!("{}::{}", ty.name(), f.name);
                        f.generics.splice(0..0, generics.clone());
                        for p in &mut f.params {
                            if p.name == "self" && p.ty == Type::Infer {
                                p.ty = ty.clone();
                            }
                        }
                        if w.functions.insert(f.name.clone(), f.clone()).is_some() {
                            errors.push(Diagnostic::new(
                                "E0100",
                                format!("duplicate method '{}'", f.name),
                                f.span.clone(),
                            ));
                        }
                    }
                }
            }
        }
        if crate::regions::active(&w) {
            // Region labels in signatures name the function's own capabilities.
            for f in w.functions.values_mut() {
                let labels = f
                    .effects
                    .instances
                    .iter()
                    .enumerate()
                    .filter(|(_, e)| e.name == crate::regions::REGION_EFFECT)
                    .filter_map(|(i, e)| Some((e.label.clone()?, function_capability(&f.name, i))))
                    .collect();
                for p in &mut f.params {
                    p.ty = crate::regions::normalize(&p.ty, &labels);
                }
                f.result = crate::regions::normalize(&f.result, &labels);
            }
        }
        generators::remove_undrainable_methods(&mut w);
        handler_groups::expand(&mut w, &mut errors);
        w.formal_slot_labels = w.specialized_slot_labels();
        (w, errors)
    }
    fn capability_sources(&self) -> BTreeMap<String, Option<String>> {
        let mut labels = BTreeMap::new();
        for f in self.functions.values() {
            for (index, effect) in f.effects.instances.iter().enumerate() {
                labels.insert(function_capability(&f.name, index), effect.label.clone());
            }
            if let Some(body) = &f.body {
                crate::regions::visit_expr(body, &mut |e| {
                    if let ExprKind::Handle { effect, .. } = &e.kind {
                        labels.insert(handler_capability(&e.span), effect.label.clone());
                    }
                });
            }
        }
        labels
    }

    pub(crate) fn restore_slot_labels(
        &self,
        ty: &mut Type,
        sources: &std::cell::OnceCell<BTreeMap<String, Option<String>>>,
    ) {
        if !bound_capabilities(ty).is_empty() {
            *ty = rename_capabilities(ty, sources.get_or_init(|| self.capability_sources()));
        }
    }

    fn specialized_slot_labels(&self) -> BTreeMap<String, BTreeMap<usize, String>> {
        let sources = std::cell::OnceCell::new();
        let mut out = BTreeMap::new();
        for f in self.functions.values() {
            let mut slots = BTreeMap::new();
            for (index, effect) in f.effects.instances.iter().enumerate() {
                let Some(id) = effect.label.as_deref().filter(|l| is_scoped_capability(l)) else {
                    continue;
                };
                let labels = sources.get_or_init(|| self.capability_sources());
                if let Some(Some(label)) = labels.get(id)
                    && !label.starts_with('$')
                    && !f
                        .effects
                        .instances
                        .iter()
                        .any(|e| e.label.as_ref() == Some(label))
                {
                    // Two shadowed binders with the same spelling cannot
                    // supply a uniquely named slot inside the callee.
                    slots
                        .entry(label.clone())
                        .and_modify(|i| *i = None)
                        .or_insert(Some(index));
                }
            }
            let by_index: BTreeMap<_, _> = slots
                .into_iter()
                .filter_map(|(l, i)| Some((i?, l)))
                .collect();
            if !by_index.is_empty() {
                out.insert(f.name.clone(), by_index);
            }
        }
        out
    }
    pub fn constructor(&self, name: &str) -> Option<(&Adt, &Variant)> {
        // The checker has no namespace resolution for multi-component paths.
        if name.matches("::").count() > 1 {
            return None;
        }
        let short = name.rsplit("::").next().unwrap_or(name);
        self.adts.values().find_map(|a| {
            a.variants
                .iter()
                .find(|v| {
                    v.name == short
                        && (!name.contains("::") || name.starts_with(&format!("{}::", a.name)))
                })
                .map(|v| (a, v))
        })
    }
    /// The mode of `ty` in this world, with `bounds` giving the modes of
    /// type parameters. ADT expansions are memoized per declaration snapshot
    /// ([`world_mode`]); the answer is the original algorithm's
    /// ([`world_mode::reference`]).
    pub fn mode(&self, ty: &Type, bounds: &BTreeMap<String, Mode>) -> Mode {
        world_mode::mode(self, ty, bounds)
    }
    /// The original, unmemoized `mode` (for differential tests and benches).
    #[doc(hidden)]
    pub fn mode_reference(&self, ty: &Type, bounds: &BTreeMap<String, Mode>) -> Mode {
        world_mode::reference(self, ty, bounds)
    }
    /// How many ADT expansions the mode memo holds.
    #[doc(hidden)]
    pub fn mode_cache_len(&self) -> usize {
        world_mode::cached(self)
    }
    pub fn field(&self, ty: &Type, path: &[String]) -> Option<Type> {
        let mut ty = Cow::Borrowed(ty);
        for name in path {
            ty = Cow::Owned(match ty.as_ref() {
                // An interval loan `s[a..b]` of a sequence or slice place.
                Type::Named(n, args)
                    if crate::seq::is_segment(name)
                        && (n == crate::seq::CHUNK_SEQ_TYPE || n == crate::seq::SLICE_TYPE) =>
                {
                    crate::seq::slice_of(args.first()?.clone())
                }
                // A view loan `s[a..b]` or `s.as_str()` of a string place.
                Type::Named(n, args)
                    if crate::seq::is_segment(name)
                        && args.is_empty()
                        && (n == crate::strings::STRING_TYPE || n == crate::strings::STR_TYPE) =>
                {
                    Type::named(crate::strings::STR_TYPE)
                }
                Type::Named(n, args) if n == crate::tiled::TILED_SEQ_TYPE => {
                    let Type::Named(elem_name, elem_args) = args.first()? else {
                        return None;
                    };
                    let a = self.adts.get(elem_name)?;
                    if a.is_enum || a.tile_width.is_none() {
                        return None;
                    }
                    let f = a.variants[0].fields.iter().find(|f| &f.name == name)?;
                    substitute(
                        &f.ty,
                        &a.generics
                            .iter()
                            .zip(elem_args)
                            .map(|(p, t)| (p.name.clone(), t.clone()))
                            .collect(),
                    )
                }
                Type::Named(n, args) => {
                    let a = self.adts.get(n)?;
                    if a.is_enum {
                        return None;
                    }
                    let f = a.variants[0].fields.iter().find(|f| &f.name == name)?;
                    substitute(
                        &f.ty,
                        &a.generics
                            .iter()
                            .zip(args)
                            .map(|(p, t)| (p.name.clone(), t.clone()))
                            .collect(),
                    )
                }
                Type::Tuple(_) if out_index(name).is_some() => {
                    crate::arrays::element(&ty)?.0.clone()
                }
                Type::Tuple(ts) if let Some(interval) = out_dest::bounded_slice(name, ts.len()) => {
                    crate::arrays::element(&ty)?;
                    if interval.is_empty() {
                        return None;
                    }
                    Type::Tuple(ts.get(interval)?.to_vec())
                }
                Type::Tuple(ts) => ts.get(name.parse::<usize>().ok()?)?.clone(),
                _ => return None,
            });
        }
        Some(ty.into_owned())
    }

    /// Forks this checked [`World`], registers or replaces `func` in the clone,
    /// and runs the exact function-checking pass for `func` alone (body, modes,
    /// linear obligations, effects, and place capabilities) without re-checking
    /// unrelated sibling items in the module.
    ///
    /// Designed for `< 1 ms` in-memory negative tests (`@test(expect_error = ...)`)
    /// and speculative mutant filtering.
    pub fn check_isolated_item(&self, func: &Function) -> Vec<Diagnostic> {
        self.check_isolated_with_ceilings(func, &sugar::Ceilings::default())
    }

    /// Keep expansion permissions when a negative test is reinserted into
    /// the checked world. Its source positions still refer to this module.
    pub fn check_isolated_test(&self, func: &Function, module: &Module) -> Vec<Diagnostic> {
        let ceilings = sugar::Ceilings::new(&module.sugar_origins, &module.source_layout);
        self.check_isolated_with_ceilings(func, &ceilings)
    }

    fn check_isolated_with_ceilings(
        &self,
        func: &Function,
        sugar: &sugar::Ceilings<'_>,
    ) -> Vec<Diagnostic> {
        let mut world = self.clone();
        let mut func_norm = func.clone();
        let mut receiver_modes = BTreeMap::new();
        extract_receiver_modes(&mut func_norm, &mut receiver_modes);
        let mut errors = Vec::new();
        world.contracts.prepare([&mut func_norm], &mut errors);
        if !errors.is_empty() {
            return errors;
        }
        if crate::regions::active(&world) {
            let labels = func_norm
                .effects
                .instances
                .iter()
                .enumerate()
                .filter(|(_, e)| e.name == crate::regions::REGION_EFFECT)
                .filter_map(|(i, e)| {
                    Some((e.label.clone()?, function_capability(&func_norm.name, i)))
                })
                .collect();
            for p in &mut func_norm.params {
                p.ty = crate::regions::normalize(&p.ty, &labels);
            }
            func_norm.result = crate::regions::normalize(&func_norm.result, &labels);
        }
        world
            .functions
            .insert(func_norm.name.clone(), func_norm.clone());
        world.function_results.remove(&func_norm.name);

        let mut diagnostics;
        let mut early_tries;
        let mut types;
        let mut for_plans;
        let mut view_args;
        let mut iteration = 0usize;
        let capability_sources = std::cell::OnceCell::new();
        loop {
            iteration += 1;
            let mut c = Checker {
                capability_sources: &capability_sources,
                receiver_modes: &receiver_modes,
                sugar,
                timer_scope: None,
                world: &world,
                diagnostics: vec![],
                types: Default::default(),
                calls: Default::default(),
                moves: BTreeMap::new(),
                results: world.function_results.clone(),
                handler_effects: world.handler_effects.clone(),
                fission: Default::default(),
                observations: vec![],
                state_guards: vec![],
                partial_ops: BTreeSet::new(),
                overflow_ops: BTreeSet::new(),
                uninitialized: BTreeSet::new(),
                initializers: BTreeSet::new(),
                element_views: BTreeMap::new(),
                guarded_borrows: BTreeSet::new(),
                element_view: None,
                dead: 0,
                string_capacity: 0,
                static_text: false,
                bounds: BTreeMap::new(),
                generics: vec![],
                allowed: Effects::default(),
                caps: vec![],
                cap_aliases: BTreeMap::new(),
                loans: vec![],
                match_borrows: vec![],
                reserved_loans: BTreeSet::new(),
                checked_argument_projections: BTreeSet::new(),
                lent_closures: BTreeMap::new(),
                scoped_writes: BTreeMap::new(),
                child_loans: vec![],
                lent_captures: vec![],
                lent_bodies: BTreeMap::new(),
                handler_frames: vec![],
                slice_args: BTreeMap::new(),
                effect_inference: vec![],
                traits: None,
                current: String::new(),
                resolved: SourceTable::new(),
                control: vec![],
                shadowed: vec![],
                literals: Default::default(),
                early_tries: BTreeMap::new(),
                for_sequences: BTreeMap::new(),
                loop_borrows: vec![],
                view_sources: vec![],
                result_ranges: Default::default(),
                total_operands: 0,
                script_pipes: None,
                os_view_params: None,
                view_args: BTreeMap::new(),
                struct_updates: false,
                struct_update_probes: None,
            };
            c.function_with_literal_typing(&func_norm);
            let Checker {
                diagnostics: errors,
                results,
                handler_effects,
                early_tries: tries,
                types: checked_types,
                for_sequences: plans,
                view_args: borrowed,
                ..
            } = c;
            early_tries = tries;
            types = checked_types.into_map();
            for_plans = plans;
            view_args = borrowed;
            let changed =
                world.function_results != results || world.handler_effects != handler_effects;
            world.function_results = results;
            world.handler_effects = handler_effects;
            diagnostics = errors;
            if !changed {
                break;
            }
            if iteration > world.handler_effects.len() * 2 + 4 {
                diagnostics.push(Diagnostic::new(
                    "E0408",
                    "capability and continuation effect inference did not converge; add explicit type/effect annotations",
                    func_norm.span.clone(),
                ));
                break;
            }
        }

        if !for_plans.is_empty() {
            // Check the index loop a `for` over a sequence means instead.
            let after = func_norm
                .span
                .end
                .max(world.types.keys().map(|k| k.1).max().unwrap_or(0))
                + 1;
            let single = Module {
                items: vec![Item::Function(Box::new(func_norm))],
                ..Module::default()
            };
            let desugared = for_sequences::desugar(&single, &for_plans, after);
            if let Some(Item::Function(desugared_fn)) = desugared.items.into_iter().next() {
                return self.check_isolated_with_ceilings(&desugared_fn, sugar);
            }
            return diagnostics;
        }
        if !early_tries.is_empty() {
            let after = func_norm
                .span
                .end
                .max(world.types.keys().map(|k| k.1).max().unwrap_or(0))
                + 1;
            let single = Module {
                items: vec![Item::Function(Box::new(func_norm.clone()))],
                ..Module::default()
            };
            let desugared = try_option::desugar(&single, &early_tries, after);
            if let Some(Item::Function(desugared_fn)) = desugared.items.into_iter().next() {
                return self.check_isolated_with_ceilings(&desugared_fn, sugar);
            }
        }
        let after = func_norm
            .span
            .end
            .max(types.keys().map(|k| k.1).max().unwrap_or(0))
            + 1;
        if !view_args.is_empty() {
            let single = Module {
                items: vec![Item::Function(Box::new(func_norm.clone()))],
                ..Module::default()
            };
            if let Some(Item::Function(rewritten)) =
                script_ops::lower_view_args(&single, &view_args, after)
                    .and_then(|m| m.items.into_iter().next())
            {
                return self.check_isolated_with_ceilings(&rewritten, sugar);
            }
        }
        if let Some(rewritten) =
            crate::seq::element_paths::desugar_function(&func_norm, &world, &types, after)
        {
            return self.check_isolated_with_ceilings(&rewritten, sugar);
        }

        if diagnostics.is_empty() && !world.contracts.is_empty() {
            world.types.extend(types);
            let program = crate::ir::lower_functions(&world, [&func_norm]);
            diagnostics.extend(world.contracts.verify(&world, &program));
        }
        let mut seen = BTreeSet::new();
        diagnostics
            .retain(|d| seen.insert((d.code.clone(), d.span.start, d.span.end, d.message.clone())));
        diagnostics
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, serde::Serialize)]
pub struct Place {
    pub root: String,
    pub path: Vec<String>,
}
impl Place {
    pub fn from_expr(e: &Expr) -> Option<Self> {
        match &e.kind {
            ExprKind::Name(n) => Some(Self {
                root: n.clone(),
                path: vec![],
            }),
            ExprKind::Field(e, f) => {
                let mut p = Self::from_expr(e)?;
                p.path.push(f.clone());
                Some(p)
            }
            _ => None,
        }
    }
    /// The place of element `index` of the sequence place `base` (§13): a
    /// path segment `[n]` for an integer literal, `[$ixK_m]` for an index
    /// the element-path rewrite bound and checked distinct
    /// ([`crate::seq::element_paths`]), and `[_]` for any other index.
    pub fn element(base: &Expr, index: &Expr) -> Option<Self> {
        let mut p = Self::from_expr(base)?;
        p.path.push(element_segment(index));
        Some(p)
    }
    pub fn overlaps(&self, other: &Self) -> bool {
        if self.root != other.root {
            return false;
        }
        let (Some(left), Some(right)) = (
            out_dest::absolute_path(&self.path),
            out_dest::absolute_path(&other.path),
        ) else {
            return true;
        };
        left.iter()
            .zip(right.iter())
            .all(|(a, b)| a == b || !disjoint_segments(a, b))
    }
    // Slice loans in the same call are compared by seq_call_slices. Two
    // children can lend the same buffer at different call sites, where
    // distinct spellings alone say nothing about disjointness.
    fn child_overlap(&self, other: &Self, env: &Env) -> bool {
        if self.root != other.root {
            return false;
        }
        for (a, b) in self.path.iter().zip(&other.path) {
            if a == b {
                continue;
            }
            if let (Some((lo, hi)), Some((start, end))) = (a.split_once(".."), b.split_once("..")) {
                let ordered = |upper: &str, lower: &str| {
                    let x = upper.trim_end_matches(']');
                    let y = lower.trim_start_matches('[');
                    (!x.is_empty() && !x.starts_with('#') && x == y) || env.cut_before(x, y)
                };
                return !(ordered(hi, start) || ordered(end, lo));
            }
            return !disjoint_segments(a, b);
        }
        true
    }
    pub fn display(&self) -> String {
        let mut out = self.root.clone();
        for segment in &self.path {
            if !is_element_segment(segment) {
                out.push('.');
            }
            out.push_str(segment);
        }
        out
    }
}
/// The path segment of an element index (see [`Place::element`]).
fn element_segment(index: &Expr) -> String {
    match &index.kind {
        ExprKind::Literal(Literal::Int(n)) => format!("[{n}]"),
        ExprKind::Name(n) if crate::seq::element_paths::is_distinct_index(n) => format!("[{n}]"),
        _ => "[_]".into(),
    }
}
/// Whether `segment` is an element segment of a place path ([`Place::element`]),
/// as opposed to a field or an interval loan (`crate::seq::interval_segment`).
pub fn is_element_segment(segment: &str) -> bool {
    segment.starts_with('[') && !segment.contains("..")
}
/// Whether two different path segments name disjoint parts: two fields, two
/// interval loans (proved disjoint by `seq_call_slices`), or two elements
/// known to differ (distinct literals, or two indices of one checked
/// group). An unknown index `[_]` may be any element, and an element may be
/// inside any interval.
fn disjoint_segments(a: &str, b: &str) -> bool {
    if out_index(a).is_some() || out_index(b).is_some() {
        return false;
    }
    if out_slice(a).is_some() || out_slice(b).is_some() {
        let interval = |name: &str| {
            out_slice(name).or_else(|| {
                let index = name.parse::<usize>().ok()?;
                Some(index..index.checked_add(1)?)
            })
        };
        return matches!((interval(a), interval(b)), (Some(left), Some(right))
            if left.end <= right.start || right.end <= left.start);
    }
    match (is_element_segment(a), is_element_segment(b)) {
        (false, false) => a.starts_with('[') == b.starts_with('['),
        (true, true) => {
            let inner = |s: &str| s[1..s.len() - 1].to_string();
            let (a, b) = (inner(a), inner(b));
            if a == "_" || b == "_" {
                return false;
            }
            match (a.parse::<i128>(), b.parse::<i128>()) {
                (Ok(x), Ok(y)) => x != y,
                (Err(_), Err(_)) => crate::seq::element_paths::distinct_indices(&a, &b),
                _ => false,
            }
        }
        _ => false,
    }
}
impl Place {
    /// Whether the place goes through a sequence element.
    pub fn through_element(&self) -> bool {
        self.path.iter().any(|s| is_element_segment(s))
    }
}
// Diagnostic-only evidence. This is deliberately excluded from ownership state
// comparisons and all published World/IR schemas. Missing/capped evidence stays
// absent rather than inventing a last use. Each binding retains at most four
// source events and only bounded place paths.
const MAX_MOVE_CAUSES: usize = 4;
#[derive(Debug, Clone, PartialEq)]
struct MoveCause {
    path: Vec<String>,
    span: Span,
}
/// Inclusive bounds of an integer binding, tied to the write identity
/// (`Binding::mutation`) they hold for: any write or invalidation renews that
/// identity and so drops the range, as it drops exact facts.
#[derive(Debug, Clone, PartialEq)]
struct IntRange {
    lo: i128,
    hi: i128,
    at: u64,
    /// The range of a `for` loop index (#1091), whose arithmetic may use
    /// its bounds to rule out overflow.
    looped: bool,
}
#[derive(Debug, Clone)]
struct Binding {
    resumption: bool,
    slot: Option<Box<out_dest::Slot>>,
    ty: Type,
    pass: Pass,
    projections: Vec<Vec<String>>,
    projection_passes: Vec<Pass>,
    moved: Vec<Vec<String>>,
    move_causes: Vec<MoveCause>,
    span: Span,
    integer: Option<i128>,
    nonzero: bool,
    /// Inclusive bounds from a dominating comparison or a write, valid only
    /// while `mutation` is the identity they were taken under.
    range: Option<IntRange>,
    // Identity changes on actual writes/invalidation, never on branch refinement.
    mutation: u64,
    /// Bound by `let` without `mut`: assignment and `inout` borrows are
    /// rejected (E0313).
    frozen: bool,
}
impl Binding {
    fn pass_at(&self, fields: &[String]) -> Pass {
        if self.projection_passes.is_empty() {
            return self.pass;
        }
        self.projections
            .iter()
            .position(|path| fields.starts_with(path))
            .and_then(|index| self.projection_passes.get(index).copied())
            .unwrap_or(self.pass)
    }
}

fn remember_move(causes: &mut Vec<MoveCause>, path: &[String], span: Span) {
    if causes.len() >= MAX_MOVE_CAUSES
        || path.len() > 64
        || path
            .iter()
            .try_fold(0usize, |n, p| n.checked_add(p.len()))
            .is_none_or(|n| n > 1024)
        || causes.iter().any(|c| c.path == path && c.span == span)
    {
        return;
    }
    causes.push(MoveCause {
        path: path.to_vec(),
        span,
    });
}
#[derive(Debug, Clone)]
struct HandlerFrame {
    fission: bool,
    cap: usize,
    outer: BTreeMap<String, Span>,
    kept: BTreeMap<String, Span>,
}
#[derive(Debug, Clone, Default)]
struct Env {
    bindings: Bindings,
    // Branch-local <= facts, keyed by immutable binding identities.
    cuts: Vec<(out_dest::Bound, out_dest::Bound)>,
}
enum BranchJoin<'a> {
    If { then: &'a Env, otherwise: &'a Env },
    ShortCircuit { skipped: &'a Env },
    AnotherExit { exit: &'a Env },
}
// Forked environments share stamps until their bindings are reassigned.
fn mutation_stamp() -> u64 {
    static NEXT_STAMP: AtomicU64 = AtomicU64::new(0);
    NEXT_STAMP.fetch_add(1, Ordering::Relaxed)
}
impl Env {
    fn binding_mut(&mut self, name: &str) -> Option<&mut Binding> {
        self.bindings.get_mut(name).map(Rc::make_mut)
    }

    fn edit_where(
        &mut self,
        keep: impl Fn(&str, &Binding) -> bool,
        mut edit: impl FnMut(&mut Binding),
    ) {
        let before = self.bindings.clone();
        for (name, binding) in before.iter() {
            if keep(name, binding) {
                edit(self.binding_mut(name).expect("existing binding"));
            }
        }
    }

    fn invalidate_borrowed_facts(&mut self) {
        self.edit_where(
            |_, binding| binding.pass != Pass::Sink,
            |binding| {
                binding.mutation = mutation_stamp();
                binding.integer = None;
                binding.nonzero = false;
            },
        );
    }
}
#[derive(Clone, Default)]
struct ChildLoans {
    bindings: BTreeMap<String, Span>,
    accesses: Vec<(Place, Pass, Span)>,
}

#[derive(Clone, Copy)]
enum Usage {
    Own,
    Borrow(Pass),
}
#[derive(Debug, Clone, PartialEq)]
pub struct Checked {
    pub world: World,
    pub diagnostics: Vec<Diagnostic>,
    pub expression_types: TypeMap,
}
/// Checks a module. Source `trait`/`impl ... for`/`model` declarations,
/// projections and `use model` scopes are elaborated by
/// [`crate::pact_frontend`] into ordinary core functions and calls first;
/// the returned World then contains only the existing core schema.
pub fn check(module: &Module) -> Checked {
    call_markers::require(|| check_module(module, None))
}

/// A check result and, when available, the Place IR validated against this world.
/// The world is immutable for the lifetime of the retained IR.
pub struct CheckedCompilation {
    checked: Checked,
    ir: Option<crate::ir::Program>,
}

/// Only the check that owns both values can attach a validated body.
pub struct IrInput<'a> {
    world: &'a World,
    retained: Option<crate::ir::Program>,
}

impl<'a> IrInput<'a> {
    /// Lower and validate this world through the backend's ordinary path.
    pub fn from_world(world: &'a World) -> Self {
        Self {
            world,
            retained: None,
        }
    }

    pub fn world(&self) -> &'a World {
        self.world
    }

    pub(crate) fn into_parts(self) -> (&'a World, Option<crate::ir::Program>) {
        (self.world, self.retained)
    }
}

impl std::ops::Deref for CheckedCompilation {
    type Target = Checked;

    fn deref(&self) -> &Checked {
        &self.checked
    }
}

impl CheckedCompilation {
    pub fn new(module: &Module, retain_ir: bool) -> Self {
        let mut ir = None;
        let checked = call_markers::require(|| check_module(module, retain_ir.then_some(&mut ir)));
        Self { checked, ir }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub fn take_ir(&mut self, optimize: bool) -> Result<crate::ir::Program, String> {
        crate::ir_opt_policy::prepare(self.ir_input(), optimize)
    }

    /// Take the lowering once, paired with the immutable world that validated it.
    pub fn ir_input(&mut self) -> IrInput<'_> {
        IrInput {
            world: &self.checked.world,
            retained: self.ir.take(),
        }
    }
}

fn check_module(module: &Module, retained: Option<&mut Option<crate::ir::Program>>) -> Checked {
    if clock_quotient::present(module) || resource_grades::present(module) {
        let mut prepared = module.clone();
        let result = clock_quotient::elaborate(&mut prepared)
            .and_then(|()| resource_grades::elaborate(&mut prepared));
        return match result {
            Ok(()) => check_module(&prepared, retained),
            Err(diagnostic) => Checked {
                world: World::default(),
                diagnostics: vec![diagnostic],
                expression_types: TypeMap::new(),
            },
        };
    }
    if let Some(diagnostic) = module
        .trait_bounds
        .iter()
        .find_map(refinements::check_where_predicate)
    {
        return Checked {
            world: World::default(),
            diagnostics: vec![diagnostic],
            expression_types: TypeMap::new(),
        };
    }
    if module.symbolic_array_lengths || !module.type_aliases.is_empty() {
        return match crate::type_aliases::expand(module) {
            Ok(expanded) => check_module(&expanded, retained),
            Err(diagnostic) => Checked {
                world: World::default(),
                diagnostics: vec![diagnostic],
                expression_types: TypeMap::new(),
            },
        };
    }
    // Untyped value enum members are literals at every use (§2.2).
    if let Some((module, diagnostics)) = crate::arrays::untyped_members(module) {
        let mut checked = check_module(&module, retained);
        checked.diagnostics.extend(diagnostics);
        return checked;
    }
    // Source tensor types (§28.2): a module that uses them is checked and
    // elaborated by `tensor_types`, which runs the core checker itself.
    if let Some(checked) = crate::tensor_types::check(module) {
        return checked;
    }
    let beacon = crate::trace_effects::with_prelude(module);
    let mut checked = crate::pact_frontend::check_source_module(beacon.module(), retained);
    beacon.check(&mut checked);
    // `use` imports resolve only through the package loader (lane F0).
    for u in &module.uses {
        checked.diagnostics.push(
            Diagnostic::new(
                USE_OUTSIDE_PACKAGE,
                "`use` imports need a package; check the package directory instead of one file",
                u.span.clone(),
            )
            .with_help("a package is a directory with a Loom.toml and src/**/*.ves"),
        );
    }
    checked
}

thread_local! {
    // These declarations have ordinary Vesper signatures and a separately
    // linked native definition. Source callers cannot opt into this scope.
    static NATIVE_IMPORTS: std::cell::RefCell<BTreeSet<String>> = const {
        std::cell::RefCell::new(BTreeSet::new())
    };
}

pub(crate) fn with_native_imports<R>(names: BTreeSet<String>, check: impl FnOnce() -> R) -> R {
    struct Restore(BTreeSet<String>);
    impl Drop for Restore {
        fn drop(&mut self) {
            NATIVE_IMPORTS.with(|imports| {
                imports.replace(std::mem::take(&mut self.0));
            });
        }
    }
    let _restore = Restore(NATIVE_IMPORTS.with(|imports| imports.replace(names)));
    check()
}

/// Whether `t` is a builtin scalar (an integer, float, `bool` or `Unit`),
/// which every backend passes as one word by value. Two-phase argument
/// loans (§4.3) let such a value be read from a reserved `inout` place.
pub(crate) fn is_scalar_type(t: &Type) -> bool {
    matches!(crate::numeric::default_type(t), Type::Named(n, a) if a.is_empty() && crate::numeric::is_scalar_name(&n))
}

/// Static resolution of trait method calls during the frontend's first
/// checking pass. Implemented by `pact_frontend`.
pub(crate) trait TraitCalls {
    /// `None` when `call` is not a trait call; otherwise the generated
    /// function the coherent Pact session selected, or a diagnostic.
    fn resolve(&self, call: &TraitCall<'_>) -> Option<Result<String, Diagnostic>>;
}
/// A receiver (`x.m(...)`) or path (`Trait::m(...)`, `Model::m(...)`) call.
pub(crate) struct TraitCall<'a> {
    /// Method name of a receiver call, or the full path of a path call.
    pub callee: &'a str,
    pub path: bool,
    /// Type of the receiver or first argument (`Infer` when unknown).
    pub receiver: Type,
    /// Generic parameters in scope at the call.
    pub generics: &'a [Generic],
    /// Name of the function containing the call.
    pub function: &'a str,
    pub span: Span,
}

pub(crate) fn nominal_type_arity(world: &World, name: &str, generic: bool) -> Option<usize> {
    world.adts.get(name).map(|a| a.generics.len()).or_else(|| {
        (generic
            || crate::numeric::is_scalar_name(name)
            || name == crate::strings::STRING_TYPE
            || name == crate::strings::STR_TYPE)
            .then_some(0)
    })
}

fn extract_receiver_modes(function: &mut Function, modes: &mut BTreeMap<(usize, usize), Pass>) {
    let Some(body) = &mut function.body else {
        return;
    };
    crate::parser::walk_exprs(body, &mut |expr| {
        if let ExprKind::Call { callee, .. } = &mut expr.kind
            && let ExprKind::Field(base, _) = &mut callee.kind
            && let ExprKind::Unary(marker, operand) = &base.kind
            && let Some(pass) = Pass::from_receiver_marker(marker)
        {
            **base = (**operand).clone();
            modes.insert((base.span.start, base.span.end), pass);
        }
    });
}

/// The core checker. With `traits`, unresolved trait calls are resolved
/// through it and recorded by call span; the Place-IR validation is then
/// skipped because the module still contains surface trait calls.
pub(crate) fn check_core(
    module: &Module,
    traits: Option<&dyn TraitCalls>,
) -> (Checked, SourceTable<String>) {
    check_core_with_ir(module, traits, None)
}

/// One round of [`check_core_with_ir`]: the result, or the module a
/// desugaring rewrote it into, to check next.
enum Round {
    Done(Box<(Checked, SourceTable<String>)>),
    Again(Module),
}

/// Checks `module`, re-checking each desugared rewrite of it until none
/// applies. Each round's world and checker state are dropped before the
/// next round starts, so only one round is live at a time.
pub(crate) fn check_core_with_ir(
    module: &Module,
    traits: Option<&dyn TraitCalls>,
    retained: Option<&mut Option<crate::ir::Program>>,
) -> (Checked, SourceTable<String>) {
    check_core_after_desugaring(std::borrow::Cow::Borrowed(module), traits, retained, None).0
}

/// Keep the desugared module for Pact so call evidence created by a rewrite
/// can be applied to the corresponding generated expressions.
pub(crate) fn check_core_for_pact(
    module: Module,
    traits: &dyn TraitCalls,
    params: &crate::dyn_trait::DynParams,
) -> (Checked, SourceTable<String>, Module) {
    let ((checked, resolved), lowered) = check_core_after_desugaring(
        std::borrow::Cow::Owned(module),
        Some(traits),
        None,
        Some(params),
    );
    (checked, resolved, lowered.into_owned())
}

pub(crate) fn check_elaborated(module: &Module, params: &crate::dyn_trait::DynParams) -> Checked {
    check_core_after_desugaring(std::borrow::Cow::Borrowed(module), None, None, Some(params))
        .0
        .0
}

fn check_core_after_desugaring<'a>(
    mut module: std::borrow::Cow<'a, Module>,
    traits: Option<&dyn TraitCalls>,
    mut retained: Option<&mut Option<crate::ir::Program>>,
    params: Option<&crate::dyn_trait::DynParams>,
) -> ((Checked, SourceTable<String>), std::borrow::Cow<'a, Module>) {
    loop {
        match check_core_round(&module, traits, retained.as_deref_mut(), params) {
            Round::Done(result) => return (*result, module),
            Round::Again(next) => module = std::borrow::Cow::Owned(next),
        }
    }
}

fn check_core_round(
    module: &Module,
    traits: Option<&dyn TraitCalls>,
    retained: Option<&mut Option<crate::ir::Program>>,
    params: Option<&crate::dyn_trait::DynParams>,
) -> Round {
    // Module constants (§2.2): every use is a call of the constant.
    let with_consts = crate::arrays::lower_consts(module);
    let module = with_consts.as_ref().unwrap_or(module);
    let views = script_ops::prepare_views(module);
    let ceilings = sugar::Ceilings::new(&module.sugar_origins, &module.source_layout);
    let (mut world, mut collection_errors) =
        World::collect(views.as_ref().map_or(module, |(view, _)| view));
    world
        .contracts
        .prepare(world.functions.values_mut(), &mut collection_errors);
    if let Some(params) = params {
        world.dyn_objects.params.clone_from(params);
    }
    let mut receiver_modes = BTreeMap::new();
    for function in world.functions.values_mut() {
        extract_receiver_modes(function, &mut receiver_modes);
    }
    crate::rest_patterns::expand(&mut world, &mut collection_errors);
    let mut resolved;
    let mut diagnostics = vec![];
    let mut iteration = 0;
    let mut early_tries: BTreeMap<(usize, usize), try_option::EarlyTry>;
    let mut for_plans: BTreeMap<(usize, usize), for_sequences::Plan>;
    let mut script_pipes;
    let mut view_args;
    let mut struct_updates;
    let capability_sources = std::cell::OnceCell::new();
    loop {
        iteration += 1;
        let mut c = Checker {
            capability_sources: &capability_sources,
            receiver_modes: &receiver_modes,
            sugar: &ceilings,
            timer_scope: None,
            world: &world,
            diagnostics: collection_errors.clone(),
            types: layered::Layered::new(module.source_layout.clone()),
            calls: layered::Layered::new(module.source_layout.clone()),
            moves: BTreeMap::new(),
            results: BTreeMap::new(),
            handler_effects: BTreeMap::new(),
            fission: Default::default(),
            observations: vec![],
            state_guards: vec![],
            partial_ops: BTreeSet::new(),
            overflow_ops: BTreeSet::new(),
            uninitialized: BTreeSet::new(),
            initializers: BTreeSet::new(),
            element_views: BTreeMap::new(),
            guarded_borrows: BTreeSet::new(),
            element_view: None,
            dead: 0,
            string_capacity: 0,
            static_text: false,
            bounds: BTreeMap::new(),
            generics: vec![],
            allowed: Effects::default(),
            caps: vec![],
            cap_aliases: BTreeMap::new(),
            loans: vec![],
            match_borrows: vec![],
            reserved_loans: BTreeSet::new(),
            checked_argument_projections: BTreeSet::new(),
            lent_closures: BTreeMap::new(),
            scoped_writes: BTreeMap::new(),
            child_loans: vec![],
            lent_captures: vec![],
            lent_bodies: BTreeMap::new(),
            handler_frames: vec![],
            slice_args: BTreeMap::new(),
            effect_inference: vec![],
            traits,
            current: String::new(),
            resolved: SourceTable::with_layout(module.source_layout.clone()),
            control: vec![],
            shadowed: vec![],
            literals: Default::default(),
            early_tries: BTreeMap::new(),
            for_sequences: BTreeMap::new(),
            loop_borrows: vec![],
            view_sources: vec![],
            result_ranges: Default::default(),
            total_operands: 0,
            script_pipes: Some(BTreeMap::new()),
            os_view_params: views.as_ref().map(|(_, sites)| sites),
            view_args: BTreeMap::new(),
            struct_updates: false,
            struct_update_probes: None,
        };
        c.declarations();
        for f in world.functions.values() {
            c.function_with_literal_typing(f);
        }
        let Checker {
            diagnostics: errors,
            types,
            calls,
            moves,
            results,
            handler_effects,
            fission,
            partial_ops,
            overflow_ops,
            uninitialized,
            initializers,
            element_views,
            guarded_borrows,
            lent_bodies,
            scoped_writes,
            string_capacity,
            resolved: trait_calls,
            early_tries: tries,
            for_sequences: plans,
            script_pipes: pipes,
            view_args: borrowed,
            struct_updates: updates,
            ..
        } = c;
        script_pipes = pipes;
        view_args = borrowed;
        struct_updates = updates;
        early_tries = tries;
        for_plans = plans;
        resolved = trait_calls;
        let changed = world.function_results != results
            || world.handler_effects != handler_effects
            || world.fission.outward != fission.facts.outward;
        world.types = types.into_map();
        world.calls = calls.into_map();
        world.moves = moves;
        world.function_results = results;
        world.handler_effects = handler_effects;
        world.fission = fission.facts;
        world.partial_ops = partial_ops;
        world.overflow_ops = overflow_ops;
        world.uninitialized = uninitialized;
        world.initializers = initializers;
        world.element_views = element_views;
        world.guarded_borrows = guarded_borrows;
        world.lent_closures = lent_bodies;
        world.scoped_writes = scoped_writes;
        world.string_capacity = string_capacity;
        diagnostics = errors;
        if !changed {
            break;
        }
        if iteration > world.functions.len() + world.handler_effects.len() * 2 + 4 {
            diagnostics.push(Diagnostic::new("E0408","capability and continuation effect inference did not converge; add explicit type/effect annotations",0..0));
            break;
        }
    }
    // Rewriting a loop or an element view creates synthetic spans. Keep a
    // violation already established against the original expansion evidence.
    if diagnostics
        .iter()
        .any(|d| matches!(d.code.as_str(), "E0143" | "E0144"))
    {
        return Round::Done(Box::new((finish_check(world, diagnostics), resolved)));
    }
    if !for_plans.is_empty() {
        // Check the lowered loops over sequences and streams (`for_sequences`).
        let after = world
            .functions
            .values()
            .map(|f| f.span.end)
            .chain(world.types.keys().map(|k| k.1))
            .max()
            .unwrap_or(0)
            + 1;
        return Round::Again(for_sequences::desugar(module, &for_plans, after));
    }
    if let Some(module) = script_pipes
        .as_ref()
        .and_then(|sites| script_ops::lower_pipes(module, sites))
    {
        return Round::Again(module);
    }
    if !view_args.is_empty() {
        let after = world
            .functions
            .values()
            .map(|f| f.span.end)
            .chain(world.types.keys().map(|k| k.1))
            .max()
            .unwrap_or(0)
            + 1;
        if let Some(module) = script_ops::lower_view_args(module, &view_args, after) {
            return Round::Again(module);
        }
    }
    if !early_tries.is_empty() {
        // Recheck the early-return branches with the ordinary ownership rules.
        let after = world
            .functions
            .values()
            .map(|f| f.span.end)
            .chain(world.types.keys().map(|k| k.1))
            .max()
            .unwrap_or(0)
            + 1;
        return Round::Again(try_option::desugar(module, &early_tries, after));
    }
    // Field paths through sequence elements and calls that borrow two
    // elements of one sequence mean element views (§13): check those
    // instead (`crate::seq::element_paths`).
    let after = world
        .functions
        .values()
        .map(|f| f.span.end)
        .chain(world.types.keys().map(|k| k.1))
        .max()
        .unwrap_or(0)
        + 1;
    if struct_updates && diagnostics.is_empty() {
        match struct_updates::desugar(module, &world, after) {
            Ok(Some(rewritten)) => return Round::Again(rewritten),
            Ok(None) => diagnostics.push(Diagnostic::new(
                "E0204",
                "struct update could not be lowered",
                0..0,
            )),
            Err(error) => diagnostics.push(error),
        }
    }
    if let Some(rewritten) = crate::vector::profiles::methods(module, &world) {
        return Round::Again(rewritten);
    }
    if let Some(rewritten) = crate::seq::element_paths::desugar(module, &world, &world.types, after)
    {
        return Round::Again(rewritten);
    }
    if traits.is_none() {
        out_dest::lower_destinations(&mut world);
        {
            let _inputs = crate::swap_input::open(&world);
            if diagnostics.is_empty() {
                diagnostics.extend(crate::capability_effects::check_world(&world));
                diagnostics.extend(crate::vector::check_world(&world));
                diagnostics.extend(crate::tiled::check_world_adts(&world));
            }
            // Slice placement is independent of every other judgment.
            diagnostics.extend(crate::seq::check_world(&world));
            diagnostics.extend(crate::strings::check_world(&world));
            diagnostics.extend(crate::atomics::check_world(&world));
            if diagnostics.is_empty() {
                diagnostics.extend(crate::regions::check_world(&world));
                diagnostics.extend(crate::fip::check_world(&world));
            }
            diagnostics.extend(crate::arrays::check_world(&world));
        }
        // Array writes and `len` in the forms Place IR carries (§5).
        crate::arrays::lower_world(&mut world);
        if diagnostics.is_empty() {
            let _inputs = crate::swap_input::open(&world);
            let program = crate::ir::lower_world(&world);
            diagnostics.extend(crate::ir_check::validate(&world, &program));
            if diagnostics.is_empty() {
                diagnostics.extend(world.contracts.verify(&world, &program));
            }
            diagnostics.extend(crate::atomics::check_program(&world, &program));
            if diagnostics.is_empty()
                && let Some(slot) = retained
            {
                *slot = Some(program);
            }
        }
    }
    Round::Done(Box::new((finish_check(world, diagnostics), resolved)))
}

fn finish_check(world: World, mut diagnostics: Vec<Diagnostic>) -> Checked {
    let mut seen = BTreeSet::new();
    diagnostics
        .retain(|d| seen.insert((d.code.clone(), d.span.start, d.span.end, d.message.clone())));
    Checked {
        expression_types: world.types.clone(),
        world,
        diagnostics,
    }
}
#[derive(Clone)]
struct Checker<'a> {
    capability_sources: &'a std::cell::OnceCell<BTreeMap<String, Option<String>>>,
    receiver_modes: &'a BTreeMap<(usize, usize), Pass>,
    sugar: &'a sugar::Ceilings<'a>,
    timer_scope: Option<Span>,
    world: &'a World,
    diagnostics: Vec<Diagnostic>,
    struct_updates: bool,
    struct_update_probes: Option<Rc<Cell<usize>>>,
    types: layered::Layered<Type>,
    calls: layered::Layered<BTreeMap<String, Type>>,
    moves: BTreeMap<(usize, usize), Vec<Place>>,
    results: BTreeMap<String, Type>,
    handler_effects: BTreeMap<(usize, usize), Effects>,
    fission: fission::Analysis,
    observations: Vec<(usize, Effects)>,
    state_guards: Vec<(usize, usize, Type, Span)>,
    partial_ops: BTreeSet<(usize, usize)>,
    overflow_ops: BTreeSet<(usize, usize)>,
    uninitialized: BTreeSet<(usize, usize)>,
    initializers: BTreeSet<(usize, usize)>,
    element_views: BTreeMap<(usize, usize), Pass>,
    guarded_borrows: BTreeSet<(usize, usize)>,
    /// Set while the scrutinee of an element view `match` is checked: how
    /// the view borrows the element (§13).
    element_view: Option<Pass>,
    dead: usize,
    string_capacity: usize,
    /// Checking the body of a `-> Str` function: string literals the
    /// result expects are static `Str` text.
    static_text: bool,
    bounds: BTreeMap<String, Mode>,
    generics: Vec<Generic>,
    allowed: Effects,
    caps: Vec<Effect>,
    cap_aliases: BTreeMap<String, String>,
    loans: Vec<(Place, Pass, Span)>,
    /// Places that an enclosing borrowed `match` lends to its arms' `in`
    /// bindings (§4.3), with the scrutinee's span: inside the arms they may
    /// be read but not written, lent `inout` or moved.
    match_borrows: Vec<(Place, Span, Pass)>,
    /// Origin spans of the `inout` argument loans in `loans` (receivers and
    /// plain arguments): two-phase borrows (§4.3) reserve them while the
    /// call's other arguments are evaluated, so those arguments may read the
    /// loaned place.
    reserved_loans: BTreeSet<(usize, usize)>,
    /// Argument sites checked against a projected parameter by call dispatch.
    checked_argument_projections: BTreeSet<(usize, usize)>,
    /// Spans of closure literals lent to a function parameter (§4.2, lent
    /// closures): written directly as the argument for an `in` parameter
    /// whose function type is not `copy`. Such a closure borrows the names
    /// it uses `in` for the call instead of capturing them.
    lent_closures: BTreeMap<(usize, usize), bool>,
    scoped_writes: BTreeMap<String, BTreeSet<String>>,
    child_loans: Vec<ChildLoans>,
    /// The places the lent closure just checked borrows, with its span: the
    /// call adds them to its argument loans.
    lent_captures: Vec<(Place, Pass, Span)>,
    /// What becomes [`World::lent_closures`].
    lent_bodies: BTreeMap<String, BTreeSet<String>>,
    /// Lexical handlers being checked: the capability index each installs,
    /// the declaration span of every binding declared outside it, and the
    /// outer linear bindings that were live at an abortable checkpoint this
    /// handler catches.
    handler_frames: Vec<HandlerFrame>,
    /// Spans of call arguments that may be slice views (`s[a..b]`).
    slice_args: BTreeMap<(usize, usize), Pass>,
    effect_inference: Vec<(bool, usize, Effects, String)>,
    traits: Option<&'a dyn TraitCalls>,
    current: String,
    resolved: SourceTable<String>,
    script_pipes: Option<BTreeMap<(usize, usize), String>>,
    os_view_params: Option<&'a BTreeSet<(usize, usize)>>,
    view_args: script_ops::ViewSites,
    /// Loop, function and handler boundaries for `break`/`return`.
    control: Vec<loop_rules::ControlFrame>,
    /// Bindings each enclosing block has shadowed, innermost last.
    shadowed: Vec<BTreeMap<String, Rc<Binding>>>,
    /// Literal-initialized bindings typed from their uses.
    literals: literal_typing::LiteralTyping,
    /// Typed early-return forms of postfix `?`, rewritten after checking.
    early_tries: BTreeMap<(usize, usize), try_option::EarlyTry>,
    /// `for` loops over arrays and sequences by the span of their iterable
    /// ([`for_sequences`]), rewritten to index loops after checking.
    for_sequences: BTreeMap<(usize, usize), for_sequences::Plan>,
    /// Places an enclosing `for` loop iterates: its body may read them but
    /// not write, lend `inout` or move them ([`for_sequences`]).
    loop_borrows: Vec<(Place, Span)>,
    /// Bound views of owned or `inout` places: the viewed place, the span
    /// of its binding (so a nested binding that shadows the name is not
    /// frozen), the view binding's name and declaration span. While the
    /// view is in scope the place cannot be written, lent `inout` or moved
    /// (`E1531`).
    view_sources: Vec<(Place, Span, String, Span)>,
    /// Result-range summaries of called functions ([`call_facts`]).
    result_ranges: std::cell::RefCell<call_facts::ResultRanges>,
    /// Nonzero while a shift amount or a divisor is checked: its `+`, `-`
    /// and `*` may be proven in range by range facts
    /// ([`crate::integer_widths`] check rules).
    total_operands: usize,
}
impl Checker<'_> {
    /// Project only the receiver supplied to Pact. The call itself keeps
    /// its concrete receiver for inout, escape checks and code generation.
    fn trait_receiver(&self, ty: &Type) -> Type {
        let mut receiver = ty.clone();
        self.world
            .restore_slot_labels(&mut receiver, self.capability_sources);
        receiver
    }

    fn error(&mut self, code: &str, msg: impl Into<String>, span: Span) {
        self.diagnostics.push(Diagnostic::new(code, msg, span));
    }
    // Called immediately after the unchanged primary producer. Fixed messages
    // and at most eight labels bound new metadata independently of source names.
    fn related(&mut self, span: Span, message: &'static str) {
        if let Some(d) = self.diagnostics.last_mut()
            && d.related.len() < 8
        {
            d.related.push(DiagnosticLabel {
                span,
                message: message.into(),
            });
        }
    }
    fn help(&mut self, message: &'static str) {
        if let Some(d) = self.diagnostics.last_mut() {
            d.help = Some(message.into());
        }
    }
    fn mode(&self, t: &Type) -> Mode {
        self.world.mode(t, &self.bounds)
    }
    /// Whether `t` is an opaque `.vsys` extern-type handle (§16.3), which
    /// `crate::ffi_lowering` generates as a struct whose one field no source
    /// identifier can spell.
    /// Whether a value of `t` holds an opaque `.vsys` handle anywhere:
    /// directly, or through type arguments, tuple items or ADT fields.
    fn extern_handle(&self, t: &Type) -> bool {
        self.holds_extern_handle(t, &mut BTreeSet::new())
    }
    /// Whether a value of `t` holds an affine `.vsys` handle whose type
    /// declares a drop import (`crate::ffi_lowering::drops`).
    fn droppable_handle(&self, t: &Type) -> bool {
        fn visit(c: &Checker, t: &Type, seen: &mut BTreeSet<String>) -> bool {
            match t {
                Type::Named(n, args) => {
                    if args.iter().any(|a| visit(c, a, seen)) {
                        return true;
                    }
                    if !seen.insert(n.clone()) {
                        return false;
                    }
                    if c.world
                        .functions
                        .contains_key(&format!("{}{n}", FOREIGN_DROP_PREFIX))
                    {
                        return true;
                    }
                    c.world.adts.get(n).is_some_and(|a| {
                        a.variants
                            .iter()
                            .any(|v| v.fields.iter().any(|f| visit(c, &f.ty, seen)))
                    })
                }
                Type::Tuple(items) => items.iter().any(|i| visit(c, i, seen)),
                _ => false,
            }
        }
        visit(self, t, &mut BTreeSet::new())
    }
    /// [`Self::droppable_handle`] for the parts of a binding of `t` at
    /// `path` that `moved` has not moved out.
    fn droppable_remaining(&self, t: &Type, path: &mut Vec<String>, moved: &[Vec<String>]) -> bool {
        if moved.iter().any(|m| path.starts_with(m)) {
            return false;
        }
        if !moved.iter().any(|m| m.starts_with(path)) {
            return self.droppable_handle(t);
        }
        match t {
            Type::Tuple(items) => items.iter().enumerate().any(|(i, item)| {
                path.push(i.to_string());
                let found = self.droppable_remaining(item, path, moved);
                path.pop();
                found
            }),
            Type::Named(n, args) => match self.world.adts.get(n) {
                Some(a) if !a.is_enum && a.variants.len() == 1 => {
                    let vars: BTreeMap<String, Type> = a
                        .generics
                        .iter()
                        .zip(args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    a.variants[0].fields.iter().any(|f| {
                        path.push(f.name.clone());
                        let found =
                            self.droppable_remaining(&substitute(&f.ty, &vars), path, moved);
                        path.pop();
                        found
                    })
                }
                _ => self.droppable_handle(t),
            },
            _ => false,
        }
    }
    fn holds_extern_handle(&self, t: &Type, seen: &mut BTreeSet<String>) -> bool {
        match t {
            Type::Named(n, args) => {
                if args.iter().any(|a| self.holds_extern_handle(a, seen)) {
                    return true;
                }
                if !seen.insert(n.clone()) {
                    return false;
                }
                self.world.adts.get(n).is_some_and(|a| {
                    a.variants.iter().any(|v| {
                        v.fields.iter().any(|f| {
                            f.name == FOREIGN_HANDLE_FIELD || self.holds_extern_handle(&f.ty, seen)
                        })
                    })
                })
            }
            Type::Tuple(items) => items.iter().any(|i| self.holds_extern_handle(i, seen)),
            _ => false,
        }
    }
    fn declarations(&mut self) {
        for a in self.world.adts.values() {
            self.valid_generics(&a.generics, a.span.clone());
            self.bounds = a
                .generics
                .iter()
                .filter(|g| !g.row)
                .map(|g| (g.name.clone(), g.bound))
                .collect();
            let mut names = BTreeSet::new();
            for v in &a.variants {
                let affine_generator = a.mode == Mode::Affine
                    && v.fields.iter().any(|f| f.name == GENERATOR_STATE_FIELD);
                if !names.insert(v.name.clone()) {
                    self.error("E0100", "duplicate variant", a.span.clone());
                }
                let mut fields = BTreeSet::new();
                for f in &v.fields {
                    if !fields.insert(&f.name) {
                        self.error("E0100", "duplicate field", a.span.clone());
                    }
                    self.valid_type(&f.ty, &a.generics, a.span.clone());
                    if affine_generator && self.mode(&f.ty) == Mode::Linear {
                        self.error(
                            "E0321",
                            "an affine generator cannot suspend with a linear obligation",
                            a.span.clone(),
                        );
                    }
                    if let Some(modality) = f.modality
                        && self.mode(&f.ty) > modality
                    {
                        self.error(
                            "E0105",
                            format!(
                                "field '{}' cannot relax {:?} ownership to {:?}",
                                f.name,
                                self.mode(&f.ty),
                                modality
                            ),
                            a.span.clone(),
                        );
                    }
                }
            }
        }
        for effect in self.world.effects.values() {
            self.valid_generics(&effect.generics, effect.span.clone());
            self.bounds = effect
                .generics
                .iter()
                .filter(|g| !g.row)
                .map(|g| (g.name.clone(), g.bound))
                .collect();
            let mut names = BTreeSet::new();
            for op in &effect.ops {
                if !names.insert(&op.name) {
                    self.error("E0100", "duplicate effect operation", op.span.clone());
                }
                for p in &op.params {
                    if out_parameter(p) {
                        self.check_out_dest(p.span.clone());
                    } else {
                        self.valid_type(&p.ty, &effect.generics, p.span.clone());
                    }
                }
                self.valid_type(&op.result, &effect.generics, op.span.clone());
            }
        }
    }
    fn valid_type(&mut self, t: &Type, g: &[Generic], span: Span) {
        if matches!(t.name(), GHOST_TYPE | GHOST_INDEX_EXPR | GHOST_MEASURE_TYPE) {
            self.check_ghost(span);
            return;
        }
        if self.check_refinements(t, &span)
            || self.check_clock_quotient(t, g, &span)
            || self.check_modes_4axis(t, &span)
        {
            return;
        }
        if crate::vector::is_vector_spelling(t) {
            if let Some(message) = crate::vector::type_error(t) {
                self.error("E1401", message, span);
            }
            return;
        }
        if crate::regions::active(self.world)
            && let Some(errors) = crate::regions::validate_type(t, span.clone())
        {
            self.diagnostics.extend(errors);
            // The capability argument is checked by `validate_type` itself.
            if let Type::Named(n, args) = t {
                if n == crate::tiled::TILED_SEQ_TYPE {
                    if let Some(elem) = args.first() {
                        self.valid_type(elem, g, span.clone());
                        self.check_tiled_record_type(elem, span);
                    }
                } else {
                    for a in args.iter().skip(1) {
                        self.valid_type(a, g, span.clone());
                    }
                }
            }
            return;
        }
        match t {
            Type::Named(n, args)
                if n == crate::seq::CHUNK_SEQ_TYPE || n == crate::seq::SLICE_TYPE =>
            {
                self.valid_seq_type(n, args, g, span);
            }
            // `dyn Trait[args]`, admitted by the frontend only as
            // `Box[dyn Trait[args]]` (§7.3); the trait is resolved there.
            Type::Named(n, args) if n == crate::ast::DYN_TYPE => {
                if let Some(Type::Named(_, targs)) = args.first() {
                    for a in targs {
                        self.valid_type(a, g, span.clone());
                    }
                }
            }
            Type::Named(n, args) if n == crate::tiled::TILED_SEQ_TYPE => {
                if !matches!(args.len(), 1 | 2) {
                    self.error(
                        "E0101",
                        format!("{n} expects 1 or 2 type arguments, found {}", args.len()),
                        span.clone(),
                    );
                }
                if args.len() == 2 {
                    self.error(
                        "E0797",
                        format!("{n}[T, r] requires a region capability in scope"),
                        span.clone(),
                    );
                }
                if let Some(elem) = args.first() {
                    self.valid_type(elem, g, span.clone());
                    self.check_tiled_record_type(elem, span);
                }
            }
            Type::Named(n, args) => {
                let generic = g.iter().any(|p| &p.name == n && !p.row);
                let expected = nominal_type_arity(self.world, n, generic);
                if let Some(arity) = expected {
                    if args.len() != arity {
                        self.error(
                            "E0101",
                            format!("{n} expects {arity} type arguments, found {}", args.len()),
                            span.clone(),
                        );
                    }
                } else if !crate::numeric::is_scalar_name(n)
                    && n != "String"
                    && n != crate::strings::STR_TYPE
                    && !g.iter().any(|p| &p.name == n)
                {
                    self.error("E0101", format!("unknown type '{n}'"), span.clone());
                }
                if let Some(decl) = self.world.adts.get(n) {
                    let vars = decl
                        .generics
                        .iter()
                        .zip(args)
                        .map(|(g, t)| (g.name.clone(), t.clone()))
                        .collect();
                    self.generic_bounds(&decl.generics, &vars, span.clone());
                }
                for a in args {
                    self.valid_type(a, g, span.clone());
                }
            }
            Type::Tuple(ts) => {
                for t in ts {
                    self.valid_type(t, g, span.clone());
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                if params.iter().any(|(pass, _)| *pass == Pass::Out) {
                    self.check_out_dest(span);
                    return;
                }
                for (_, t) in params {
                    self.valid_type(t, g, span.clone());
                }
                self.valid_type(result, g, span.clone());
                self.valid_effects(effects, g, span);
            }
            Type::Row(effects) => self.valid_effects(effects, g, span),
            _ => {}
        }
    }
    fn valid_generics(&mut self, gs: &[Generic], span: Span) {
        let mut seen = BTreeSet::new();
        for g in gs {
            if !seen.insert(&g.name) {
                self.error("E0100", "duplicate generic parameter", span.clone());
            }
        }
    }
    fn valid_effects(&mut self, effects: &Effects, gs: &[Generic], span: Span) {
        if effects.instances.iter().any(|effect| {
            !fission::is_grade(effect)
                && effect
                    .args
                    .last()
                    .is_some_and(|grade| is_effect_grade(grade.name()))
        }) {
            self.error("E1594", "resource grade requires a function body", span);
            return;
        }
        if let Some(row) = &effects.tail
            && !gs.iter().any(|g| g.row && &g.name == row)
        {
            self.error("E0406", format!("unknown effect row '{row}'"), span.clone());
        }
        let mut labels = BTreeSet::new();
        for e in &effects.instances {
            if fission::is_grade(e) {
                self.grade_declaration(e, effects, span.clone());
                continue;
            }
            if let Some(label) = &e.label
                && !labels.insert(label)
            {
                self.error("E0400", "duplicate lexical capability label", span.clone());
            }
            if crate::capability_effects::is_capability_effect(&e.name) {
                self.diagnostics
                    .extend(crate::capability_effects::row_entry(e, span.clone()));
                continue;
            }
            if let Some(decl) = self.world.effects.get(&e.name) {
                if e.args.len() != decl.generics.len() {
                    self.error(
                        "E0400",
                        format!(
                            "effect '{}' expects {} type arguments",
                            e.name,
                            decl.generics.len()
                        ),
                        span.clone(),
                    );
                }
                let vars = decl
                    .generics
                    .iter()
                    .zip(&e.args)
                    .map(|(g, t)| (g.name.clone(), t.clone()))
                    .collect();
                self.generic_bounds(&decl.generics, &vars, span.clone());
                for t in &e.args {
                    self.valid_type(t, gs, span.clone());
                }
            } else {
                self.error(
                    "E0400",
                    format!("unknown effect '{}'", e.name),
                    span.clone(),
                );
            }
        }
    }
    fn function_body(&mut self, f: &Function) {
        if f.result.name() == GHOST_MEASURE_TYPE {
            self.check_ghost(f.span.clone());
            return;
        }
        if f.result.name() == ENSURES_TYPE {
            self.check_refinements(&f.result, &f.span);
            return;
        }
        if let Some(parameter) = f.params.iter().find(|p| {
            out_parameter(p)
                && (p.pass != Pass::Out
                    || !p.projections.is_empty()
                    || p.ty.name() == PARAM_INDEX_SELECTOR
                    || f.body.is_none())
        }) {
            self.check_out_dest(parameter.span.clone());
            return;
        }
        self.current = f.name.clone();
        self.bounds = f
            .generics
            .iter()
            .filter(|g| !g.row)
            .map(|g| (g.name.clone(), g.bound))
            .collect();
        self.generics = f.generics.clone();
        self.valid_generics(&f.generics, f.span.clone());
        self.allowed = f.effects.clone();
        self.check_reap_declaration(f);
        self.caps = f
            .effects
            .instances
            .iter()
            .enumerate()
            .map(|(i, e)| {
                let mut e = e.clone();
                e.label = Some(function_capability(&f.name, i));
                e
            })
            .collect();
        self.cap_aliases = f
            .effects
            .instances
            .iter()
            .enumerate()
            .filter_map(|(i, e)| {
                e.label
                    .clone()
                    .map(|label| (label, function_capability(&f.name, i)))
            })
            .collect();
        if let Some(slots) = self.world.formal_slot_labels.get(&f.name) {
            for (index, label) in slots {
                self.cap_aliases
                    .insert(label.clone(), function_capability(&f.name, *index));
            }
        }
        self.loans.clear();
        self.reserved_loans.clear();
        self.valid_type(&f.result, &f.generics, f.span.clone());
        let captures = f
            .body
            .as_ref()
            .filter(|body| {
                matches!(&body.kind, ExprKind::Struct { fields, .. }
                if fields.iter().any(|(name, _)| name == GENERATOR_STATE_FIELD))
            })
            .map(free_names);
        let mut env = Env::default();
        for p in &f.params {
            if p.ty == Type::Infer {
                self.error(
                    "E0102",
                    "function parameters require a type",
                    p.span.clone(),
                );
            }
            self.valid_type(&p.ty, &f.generics, p.span.clone());
            if p.pass == Pass::In
                && captures
                    .as_ref()
                    .is_some_and(|names| names.contains(&p.name))
                && self.mode(&p.ty) != Mode::Copy
            {
                self.error(
                    "E0320",
                    "a generator cannot capture a shared borrow of a non-copy parameter",
                    p.span.clone(),
                );
            }
            for path in &p.projections {
                if self.world.field(&p.ty, path).is_none() {
                    self.error(
                        "E0300",
                        format!("invalid projection '{}.{}'", p.name, path.join(".")),
                        p.span.clone(),
                    );
                }
            }
            for (i, a) in p.projections.iter().enumerate() {
                for b in &p.projections[i + 1..] {
                    if a.starts_with(b) || b.starts_with(a) {
                        self.error("E0301", "overlapping parameter projections", p.span.clone());
                    }
                }
            }
            if env
                .bindings
                .insert(
                    p.name.clone(),
                    Rc::new(Binding {
                        resumption: false,
                        slot: self.out_slot(p),
                        ty: bind_signature_capabilities(&p.ty, f),
                        pass: p.pass,
                        projections: p.projections.clone(),
                        projection_passes: p.projection_passes.clone(),
                        moved: vec![],
                        move_causes: vec![],
                        span: p.span.clone(),
                        mutation: mutation_stamp(),
                        frozen: false,
                        integer: None,
                        nonzero: false,
                        range: None,
                    }),
                )
                .is_some()
            {
                self.error("E0100", "duplicate parameter", p.span.clone());
            }
        }
        self.valid_effects(&f.effects, &f.generics, f.span.clone());
        if let Some(sig) = self.world.contracts.signatures.get(&f.name) {
            for (name, pre) in &sig.pre {
                if let Some(binding) = env.binding_mut(name) {
                    refinements::seed(binding, pre);
                }
            }
        }
        if let Some(body) = &f.body {
            let outer = self.enter_function(&f.result);
            let static_text = std::mem::replace(
                &mut self.static_text,
                crate::strings::is_str_type(&f.result),
            );
            let actual = self.expr_expected(body, &mut env, Usage::Own, &f.result);
            if actual.name() != "Never"
                && f.params
                    .iter()
                    .any(|p| self.world.contracts.out_param(&f.name, &p.name))
            {
                self.out_return(&env, &body.span);
            }
            self.static_text = static_text;
            let actual = self.leave_function(outer, actual, body.span.clone());
            self.expect_type(&f.result, &actual, body.span.clone());
            self.results
                .insert(f.name.clone(), refine_annotation(&f.result, &actual));
            self.exhaust(
                &env,
                env.bindings.keys().cloned().collect(),
                body.span.clone(),
            );
        } else if !NATIVE_IMPORTS.with(|imports| imports.borrow().contains(&f.name)) {
            self.error(
                "E0103",
                "a function outside an effect declaration requires a body",
                f.span.clone(),
            );
        }
    }
    fn join_types(&mut self, a: &Type, b: &Type, span: Span) -> Type {
        join_types(a, b, &span, &mut self.diagnostics)
    }
    fn expect_type(&mut self, expected: &Type, actual: &Type, span: Span) {
        if !compatible(expected, actual) {
            if let Some(d) = clock_ops::mismatch(expected, actual, span.clone()) {
                self.diagnostics.push(d);
                return;
            }
            if let Some(d) = crate::regions::mismatch(expected, actual, span.clone()) {
                self.diagnostics.push(d);
                return;
            }
            self.error(
                "E0200",
                format!("expected {expected}, found {actual}"),
                span,
            );
        }
    }
    fn exhaust(&mut self, env: &Env, names: Vec<String>, span: Span) {
        for n in names {
            if let Some(b) = env.bindings.get(&n)
                && b.slot.as_ref().is_some_and(|s| s.local)
            {
                self.error(
                    OUT_ERROR,
                    format!("local destination '{n}' is not fully initialized"),
                    span.clone(),
                );
                self.related(b.span.clone(), "write-only destination declared here");
                continue;
            }
            if let Some(b) = env.bindings.get(&n)
                && b.pass == Pass::Sink
                && self.mode(&b.ty) == Mode::Linear
                && !b.moved.iter().any(Vec::is_empty)
            {
                self.error("E0302",format!("linear value '{n}' must be consumed exactly once; destructure it or pass it to a sink parameter"),span.clone());
                self.related(b.span.clone(), "linear binding introduced here");
                self.help("Every owned linear binding must be consumed exactly once on every returning path.");
            }
        }
    }
    /// The type at `path` inside a value of type `ty`: fields, and the
    /// elements of sequences (`[..]` segments, [`Place::element`]).
    fn place_type(&self, ty: &Type, path: &[String]) -> Option<Type> {
        let mut ty = Cow::Borrowed(ty);
        let mut fields_start = 0;
        for (index, segment) in path.iter().enumerate() {
            if is_element_segment(segment) {
                if fields_start < index {
                    ty = Cow::Owned(self.world.field(ty.as_ref(), &path[fields_start..index])?);
                }
                ty = Cow::Owned(crate::seq::elem(ty.as_ref())?.clone());
                fields_start = index + 1;
            }
        }
        if fields_start == path.len() {
            Some(ty.into_owned())
        } else {
            self.world.field(ty.as_ref(), &path[fields_start..])
        }
    }
    fn place(&mut self, p: &Place, env: &mut Env, usage: Usage, span: Span) -> Type {
        self.check_place(p, env, usage, span, false)
    }

    fn check_place(
        &mut self,
        p: &Place,
        env: &mut Env,
        usage: Usage,
        span: Span,
        initialize: bool,
    ) -> Type {
        self.check_custody(p, env, usage, &span);
        let Some(b) = env.bindings.get(&p.root) else {
            self.error("E0201", format!("unknown binding '{}'", p.root), span);
            return Type::Infer;
        };
        if let Some(slot) = &b.slot
            && !initialize
            && !(matches!(usage, Usage::Borrow(Pass::In)) && self.initialized_field(slot, &b.ty, p))
        {
            self.error(
                OUT_ERROR,
                format!("out destination '{}' is write-only", p.display()),
                span.clone(),
            );
        }
        if b.frozen && matches!(usage, Usage::Borrow(Pass::Inout)) {
            self.error(
                "E0313",
                format!(
                    "cannot mutate '{}': it is bound by 'let' without 'mut'",
                    p.root
                ),
                span.clone(),
            );
            self.related(b.span.clone(), "binding introduced here");
            self.help("Declare the binding with 'let mut' to assign to it or pass it 'inout'.");
        }
        let mut transfer_allowed = true;
        if b.moved
            .iter()
            .any(|path| path.starts_with(&p.path) || p.path.starts_with(path))
        {
            transfer_allowed = false;
            self.error(
                "E0303",
                format!("use of moved place '{}'", p.display()),
                span.clone(),
            );
            self.related(b.span.clone(), "binding introduced here");
            for cause in &b.move_causes {
                if cause.path.starts_with(&p.path) || p.path.starts_with(&cause.path) {
                    self.related(
                        cause.span.clone(),
                        "earlier ownership-taking use of this place",
                    );
                }
            }
            self.help("A moved non-copy place cannot be used again, including through an overlapping projection.");
        }
        if !b.projections.is_empty() && !b.projections.iter().any(|path| p.path.starts_with(path)) {
            transfer_allowed = false;
            self.error(
                "E0304",
                format!(
                    "'{}' is outside the parameter's declared projections",
                    p.display()
                ),
                span.clone(),
            );
        }
        let ty = self.place_type(&b.ty, &p.path).unwrap_or_else(|| {
            transfer_allowed = false;
            if self.private_representation(&b.ty, &p.path) {
                self.error(
                    clock_quotient::CODE,
                    clock_quotient::PRIVATE_ACCESS,
                    span.clone(),
                );
                return Type::Infer;
            }
            self.error(
                "E0202",
                format!("unknown field in '{}'", p.display()),
                span.clone(),
            );
            Type::Infer
        });
        if !self.sugar.is_empty() {
            let requested = match usage {
                Usage::Borrow(Pass::Inout) if initialize => SugarPass::Out,
                Usage::Borrow(Pass::Inout) => SugarPass::Inout,
                Usage::Borrow(Pass::Sink) => SugarPass::Sink,
                Usage::Own if self.mode(&ty) != Mode::Copy => SugarPass::Sink,
                _ => SugarPass::In,
            };
            if let Some(d) = self.sugar.captured_access(&span, requested) {
                self.diagnostics.push(d);
            }
        }
        let writes = matches!(usage, Usage::Borrow(Pass::Inout | Pass::Escrow))
            || (matches!(usage, Usage::Own) && self.mode(&ty) != Mode::Copy);
        // Check the places the child actually uses. The declaration span
        // distinguishes shadowing bindings, even across nested scopes.
        for child in &mut self.child_loans {
            if child.bindings.get(&p.root) == Some(&b.span) {
                let mode = if writes { Pass::Inout } else { Pass::In };
                child.accesses.push((p.clone(), mode, span.clone()));
            }
        }
        for (loan, mode, origin) in &self.loans {
            let reserved =
                *mode == Pass::Inout && self.reserved_loans.contains(&(origin.start, origin.end));
            let exclusive = (*mode != Pass::In && !reserved) || writes;
            if exclusive && loan.overlaps(p) {
                transfer_allowed = false;
                self.diagnostics.push(Diagnostic::new(
                    "E0301",
                    format!(
                        "access to '{}' conflicts with active argument loan '{}'",
                        p.display(),
                        loan.display()
                    ),
                    span.clone(),
                )
                .with_related(origin.clone(), "conflicting argument access requested here")
                .with_related(b.span.clone(), "accessed binding introduced here")
                .with_help("An exclusive argument loan cannot overlap another access while the call's arguments are evaluated."));
            }
        }
        if writes && !self.loop_borrows.is_empty() && !self.check_loop_borrows(p, &span) {
            transfer_allowed = false;
        }
        if writes
            && !self.view_sources.is_empty()
            && !self.check_view_sources(
                p,
                env,
                &span,
                if matches!(usage, Usage::Borrow(Pass::Inout)) {
                    "write or lend 'inout'"
                } else {
                    "move"
                },
            )
        {
            transfer_allowed = false;
        }
        for (borrowed, origin, lent) in &self.match_borrows {
            // An `inout` element view (§13) lends its sequence
            // exclusively: the arms cannot even read it.
            if (writes || *lent == Pass::Inout) && borrowed.overlaps(p) {
                transfer_allowed = false;
                self.diagnostics.push(Diagnostic::new(
                    "E0301",
                    format!(
                        "access to '{}' conflicts with the borrow of '{}' by an enclosing match",
                        p.display(),
                        borrowed.display()
                    ),
                    span.clone(),
                )
                .with_related(origin.clone(), "this match lends the place to its arms")
                .with_help("The bindings of a match on a borrowed place borrow its payloads; the place cannot be written, lent `inout` or moved until the match ends."));
            }
        }
        match usage {
            Usage::Own if writes => {
                if b.pass != Pass::Sink {
                    transfer_allowed = false;
                    self.error(
                        "E0305",
                        format!("cannot move '{}' through a borrowed parameter", p.display()),
                        span.clone(),
                    );
                    self.related(b.span.clone(), "borrowed parameter declared here");
                    self.help("Borrowed parameters do not transfer ownership of non-copy values; exchange the value in place with swap(inout a, inout b) or replace(inout a, v).");
                }
                if !p.path.is_empty() && self.mode(&b.ty) == Mode::Linear {
                    transfer_allowed = false;
                    self.error(
                        "E0306",
                        "destructure a linear aggregate before moving its fields",
                        span.clone(),
                    );
                    self.related(b.span.clone(), "linear aggregate binding introduced here");
                }
                if let Some(b) = env.binding_mut(&p.root) {
                    b.moved.push(p.path.clone());
                    // Keep error recovery unchanged, but failed move attempts
                    // are not witnesses of a preceding ownership transfer.
                    if transfer_allowed {
                        remember_move(&mut b.move_causes, &p.path, span.clone());
                        // Seal admission needs a positive witness *after* the
                        // projection, loan, live view and ownership checks.
                        // Recovery also marks failed transfers as moved.
                        if self.world.functions.contains_key(modes_4axis::SEAL) {
                            self.moves.insert((span.start, span.end), vec![p.clone()]);
                        }
                    }
                }
            }
            Usage::Borrow(Pass::Inout) if b.pass_at(&p.path) == Pass::In => {
                let (role, declaration) = if b.frozen {
                    ("view", "shared view bound here")
                } else {
                    ("parameter", "shared parameter declared here")
                };
                self.error(
                    "E0307",
                    format!("cannot mutate shared {role} '{}'", p.root),
                    span,
                );
                self.related(b.span.clone(), declaration);
            }
            _ => {}
        }
        ty
    }
    fn expr(&mut self, e: &Expr, env: &mut Env, usage: Usage) -> Type {
        self.expr_expected(e, env, usage, &Type::Infer)
    }
    fn expr_expected(&mut self, e: &Expr, env: &mut Env, usage: Usage, expected: &Type) -> Type {
        if let ExprKind::Assign(op, lhs, _) = &e.kind {
            let pass = if op == "=" {
                SugarPass::Out
            } else {
                SugarPass::Inout
            };
            if let Some(d) = self.sugar.access(&e.span, lhs, pass) {
                self.diagnostics.push(d);
            }
        }
        let before = if matches!(e.kind, ExprKind::Handle { .. } | ExprKind::Closure { .. }) {
            Some(env.clone())
        } else {
            None
        };
        let ty = match &e.kind {
            ExprKind::Literal(l) => {
                if matches!(l, Literal::ByteString(_))
                    && !matches!(usage, Usage::Borrow(Pass::In))
                    && !(matches!(usage, Usage::Own)
                        && self.slice_args.get(&(e.span.start, e.span.end)) == Some(&Pass::In))
                {
                    self.error(
                        "E1531",
                        "a byte string is a read-only slice; bind it with let or borrow it in",
                        e.span.clone(),
                    );
                }
                if let Literal::String(s) = l {
                    self.string_capacity = self.string_capacity.max(s.len());
                }
                let t = literal_type(l);
                if let Type::IntLiteral(n) = t {
                    if let Some(kind) = crate::numeric::IntegerKind::from_type(expected) {
                        if !kind.fits(n) {
                            self.error(
                                "E0209",
                                format!("integer literal {n} is outside the range of {expected}"),
                                e.span.clone(),
                            );
                        }
                        kind.ty()
                    } else {
                        if !crate::numeric::IntegerKind::default_for(n).fits(n) {
                            self.error(
                                "E0209",
                                "integer literal is outside the supported ranges",
                                e.span.clone(),
                            );
                        }
                        t
                    }
                } else if matches!(l, Literal::String(_))
                    && self.static_text
                    && crate::strings::is_str_type(expected)
                {
                    // A literal is static text: a `-> Str` function returns
                    // it as a view of its static bytes.
                    expected.clone()
                } else if matches!(l, Literal::Float(_))
                    && crate::numeric::FloatKind::from_type(expected)
                        == Some(crate::numeric::FloatKind::F32)
                {
                    // An unsuffixed float literal in f32 context
                    // (`vesper.float.ieee754/1`).
                    expected.clone()
                } else {
                    t
                }
            }
            ExprKind::Name(n) => {
                if env.bindings.contains_key(n) {
                    let t = self.place(
                        &Place {
                            root: n.clone(),
                            path: vec![],
                        },
                        env,
                        usage,
                        e.span.clone(),
                    );
                    self.literal_use(n, &e.span, env, expected, t)
                } else if let Some(f) = self.world.functions.get(n) {
                    if crate::atomics::pulse_pair(f) && f.effects.tail.is_some() {
                        self.error("E0310","a polymorphic Pulse scope must be called directly so that its children can be checked together",e.span.clone());
                    }
                    function_value_type(f, self.world.function_results.get(&f.name))
                } else if let Some((a, v)) = self.world.constructor(n) {
                    if v.fields.is_empty() {
                        if let Type::Named(name, _) = expected
                            && name == &a.name
                        {
                            expected.clone()
                        } else {
                            Type::Named(
                                a.name.clone(),
                                a.generics.iter().map(|_| Type::Infer).collect(),
                            )
                        }
                    } else {
                        self.error("E0203", "constructor requires arguments", e.span.clone());
                        Type::Infer
                    }
                } else if n.starts_with("self::") || n.starts_with("super::") || n.starts_with('@')
                {
                    // Qualified paths resolve only through the package
                    // loader (`crate::packages`), like `use` imports.
                    self.error(
                        USE_OUTSIDE_PACKAGE,
                        format!("the qualified path '{n}' needs a package; check the package directory instead of one file"),
                        e.span.clone(),
                    );
                    Type::Infer
                } else {
                    self.error("E0201", format!("unknown name '{n}'"), e.span.clone());
                    Type::Infer
                }
            }
            ExprKind::Tuple(es) => Type::Tuple(
                es.iter()
                    .enumerate()
                    .map(|(i, e)| {
                        // Float elements, also in nested tuples, take their
                        // kind from the context (`vesper.float.ieee754/1`);
                        // integer literals
                        // settle later (`constrain_literals`).
                        let goal = match expected {
                            Type::Tuple(ts)
                                if ts.len() == es.len()
                                    && (crate::numeric::FloatKind::from_type(&ts[i]).is_some()
                                        || matches!(ts[i], Type::Tuple(_))) =>
                            {
                                ts[i].clone()
                            }
                            _ => Type::Infer,
                        };
                        self.expr_expected(e, env, Usage::Own, &goal)
                    })
                    .collect(),
            ),
            ExprKind::Struct { name, fields } => self.construct(
                name,
                fields.iter().map(|(n, e)| (n.clone(), e)).collect(),
                env,
                e.span.clone(),
                expected,
            ),
            ExprKind::Field(_, _) => {
                let ExprKind::Field(base, f) = &e.kind else {
                    unreachable!()
                };
                if crate::tiled::is_seq_type(&self.peek_type(base, env)) {
                    self.error(
                        "E0202",
                        format!(
                            "cannot access TiledSeq column '{f}' directly; use col_get[@{f}], col_set[@{f}], or load_tile_vec[@{f}]"
                        ),
                        e.span.clone(),
                    );
                    self.expr(base, env, usage);
                    Type::Infer
                } else if let Some(p) = Place::from_expr(e) {
                    self.place(&p, env, usage, e.span.clone())
                } else {
                    let t = self.expr(base, env, Usage::Own);
                    if self.mode(&t) == Mode::Linear {
                        self.error(
                            "E0306",
                            "destructure a temporary linear aggregate before projecting its fields",
                            e.span.clone(),
                        );
                    }
                    self.world
                        .field(&t, std::slice::from_ref(f))
                        .unwrap_or_else(|| {
                            if self.private_representation(&t, std::slice::from_ref(f)) {
                                self.error(
                                    clock_quotient::CODE,
                                    clock_quotient::PRIVATE_ACCESS,
                                    e.span.clone(),
                                );
                                return Type::Infer;
                            }
                            self.error("E0202", "unknown field", e.span.clone());
                            Type::Infer
                        })
                }
            }
            ExprKind::Index(..) if let Some(t) = self.string_interval(e, env) => t,
            ExprKind::Index(base, index) if self.seq_index_applies(e, base, env) => self
                .seq_index(e, base, index, env, usage)
                .unwrap_or(Type::Infer),
            ExprKind::Index(base, index) => {
                let t = self.expr(base, env, Usage::Borrow(Pass::In));
                let i = self.expr(index, env, Usage::Own);
                if !integer(&i) {
                    self.error("E0200", "index must be an integer", index.span.clone());
                }
                match t {
                    Type::Tuple(ts) => {
                        if ts.is_empty() {
                            self.error("E0200", "cannot index an empty tuple", e.span.clone());
                        }
                        if !self
                            .integer_fact(index, env)
                            .is_some_and(|n| n >= 0 && n < ts.len() as i128)
                            && !self.array_index_total(index, env, ts.len())
                        {
                            self.primitive_failure(env, e.span.clone());
                        }
                        let mut ty = Type::Infer;
                        for t in &ts {
                            ty = self.join_types(&ty, t, e.span.clone());
                        }
                        if ts.iter().any(|t| !compatible(&ty, t)) || self.mode(&ty) != Mode::Copy {
                            self.error("E0311", "dynamic indexing requires homogeneous copy elements; destructure owned aggregates", e.span.clone());
                        }
                        for t in &ts {
                            self.expect_type(&ty, t, e.span.clone());
                        }
                        self.constrain_literals(base, &Type::Tuple(vec![ty.clone(); ts.len()]));
                        self.integer_fact(index, env)
                            .and_then(|n| usize::try_from(n).ok())
                            .and_then(|n| ts.get(n))
                            .cloned()
                            .unwrap_or(ty)
                    }
                    _ => {
                        self.error("E0200", "indexing requires a tuple", base.span.clone());
                        Type::Infer
                    }
                }
            }
            ExprKind::Block { statements, tail } => {
                let incoming: BTreeMap<_, _> = env
                    .bindings
                    .iter()
                    .map(|(name, binding)| (name.clone(), binding.span.clone()))
                    .collect();
                self.shadowed.push(BTreeMap::new());
                let mut result = Type::unit();
                // A diverging initializer makes a block without a tail
                // Never. Still type every later binding and any explicit
                // tail, including the ones generated by let-else.
                let mut initializer_diverged = false;
                for s in statements {
                    if result.name() == "Never" {
                        break;
                    }
                    match s {
                        Statement::Let {
                            pat,
                            ty,
                            value,
                            mutable,
                            ..
                        } => {
                            let hinted = if *ty == Type::Infer {
                                self.literal_annotation(pat)
                            } else {
                                None
                            };
                            let ty = &self.region_annotation(hinted.as_ref().unwrap_or(ty));
                            self.valid_type(ty, &self.generics.clone(), value.span.clone());
                            let bound_view = !*mutable
                                && matches!(pat.kind, PatternKind::Bind(_))
                                && self.bind_view(value, env, true);
                            let submission = self.begin_submission(pat, value, env);
                            let storage = matches!(&value.kind, ExprKind::Name(n)
                                if n == UNINIT && !env.bindings.contains_key(n) && !self.world.functions.contains_key(n));
                            let mut destination = None;
                            let actual = if storage {
                                if !*mutable
                                    || *ty == Type::Infer
                                    || !matches!(pat.kind, PatternKind::Bind(_))
                                {
                                    self.error(
                                        OUT_ERROR,
                                        "uninit requires a typed mutable local",
                                        value.span.clone(),
                                    );
                                } else {
                                    destination =
                                        self.destination_slot(ty, value.span.clone(), true);
                                }
                                let site = (value.span.start, value.span.end);
                                self.uninitialized.insert(site);
                                self.types.insert(site, ty.clone());
                                ty.clone()
                            } else {
                                let actual = self.expr_expected(value, env, Usage::Own, ty);
                                initializer_diverged |= actual.name() == "Never";
                                actual
                            };
                            self.expect_type(ty, &actual, value.span.clone());
                            // An array literal bound with an annotation takes its
                            // element kind (`let t: [u32; 4] = [1, 2, 3, 4]`), as
                            // Stage 2 types it (#2691).
                            if integer_array_literal(value, ty) {
                                self.constrain_literals(value, ty);
                                self.types.insert(
                                    (value.span.start, value.span.end),
                                    refine_annotation(ty, &actual),
                                );
                            }
                            let t = if *ty == Type::Infer {
                                crate::numeric::default_type(&actual)
                            } else if hinted.is_some() {
                                let t =
                                    crate::numeric::default_type(&refine_annotation(ty, &actual));
                                // The value has the binding's type (later passes
                                // annotate unannotated lets from it).
                                self.types
                                    .insert((value.span.start, value.span.end), t.clone());
                                t
                            } else {
                                refine_annotation(ty, &actual)
                            };
                            if *ty == Type::Infer {
                                self.open_literal_bindings(pat, &actual);
                            }
                            if unresolved(&t) && !gated_ghost(value) {
                                self.error("E0208", "cannot infer an ownership-relevant type; add a type annotation", value.span.clone());
                            }
                            if !self.irrefutable(pat, &t) {
                                self.error(
                                    "E0210",
                                    "let pattern must be irrefutable; use match",
                                    pat.span.clone(),
                                );
                            }
                            for n in pattern_names(pat) {
                                if let (Some(before), Some(current)) =
                                    (incoming.get(&n), env.bindings.get(&n))
                                    && *before == current.span
                                    && let Some(shadowed) = self.shadowed.last_mut()
                                {
                                    shadowed.insert(n, current.clone());
                                }
                            }
                            let fact = self.integer_fact(value, env);
                            let nonzero = self.nonzero(value, env);
                            let bounds = self.integer_bounds(value, env);
                            // Rebinding a name bound earlier in this block
                            // drops its value, so a bound view of it must
                            // have ended (a nested block's shadow keeps the
                            // outer binding alive and is not a rebinding).
                            if bound_view
                                && let PatternKind::Bind(n) = &pat.kind
                                && self.view_shadows_source(value, n, env)
                            {
                                self.error(
                                    "E1531",
                                    format!("cannot rebind '{n}' to a view of itself: the view would outlive the value it reads"),
                                    pat.span.clone(),
                                );
                                self.help("Bind the view to a new name; the source then stays alive until the view's block ends.");
                            }
                            if !self.view_sources.is_empty() {
                                for n in pattern_names(pat) {
                                    let outer = incoming
                                        .get(&n)
                                        .zip(env.bindings.get(&n))
                                        .is_some_and(|(a, b)| *a == b.span);
                                    if env.bindings.contains_key(&n) && !outer {
                                        let p = Place {
                                            root: n,
                                            path: vec![],
                                        };
                                        self.check_view_sources(&p, env, &pat.span, "rebind");
                                    }
                                }
                            }
                            self.bind(pat, &t, env);
                            if let Some(loans) = submission {
                                self.bind_ticket(pat, &t, loans);
                            }
                            if let PatternKind::Bind(n) = &pat.kind {
                                let binding = env.binding_mut(n).unwrap();
                                binding.slot = destination;
                                if bound_view {
                                    // A bound view shares its source.
                                    binding.pass = Pass::In;
                                }
                                binding.integer = fact;
                                binding.nonzero = nonzero;
                                binding.range = bounds.map(|(lo, hi)| IntRange {
                                    lo,
                                    hi,
                                    at: binding.mutation,
                                    looped: false,
                                });
                                if bound_view {
                                    let span = binding.span.clone();
                                    self.record_view_source(value, n, span, env);
                                }
                            }
                            for n in pattern_names(pat) {
                                if let Some(binding) = env.binding_mut(&n) {
                                    binding.frozen = !*mutable;
                                }
                            }
                        }
                        Statement::Expr(e) => {
                            let t = self.expr(e, env, Usage::Own);
                            if self.mode(&t) == Mode::Linear {
                                self.error(
                                    "E0302",
                                    "unused linear result must be consumed",
                                    e.span.clone(),
                                );
                            }
                            if t.name() == "Never" {
                                result = t;
                            }
                        }
                    }
                }
                if result.name() != "Never" {
                    if let Some(tail) = tail {
                        result = self.expr_expected(tail, env, Usage::Own, expected);
                    } else if initializer_diverged {
                        result = Type::named("Never");
                    }
                }
                let locals = env
                    .bindings
                    .iter()
                    .filter(|(n, b)| incoming.get(*n).is_none_or(|old| *old != b.span))
                    .map(|(n, _)| n.clone())
                    .collect::<Vec<_>>();
                self.exhaust(env, locals.clone(), e.span.clone());
                for n in locals {
                    env.bindings.remove(&n);
                }
                for (n, b) in self.shadowed.pop().unwrap_or_default() {
                    env.bindings.insert(n, b);
                }
                result
            }
            ExprKind::Call {
                callee,
                types,
                args,
            } => self.call(callee, types, args, env, e.span.clone(), expected),
            ExprKind::Unary(op, unit) if op == OUT_STORAGE => {
                self.expr(unit, env, Usage::Own);
                self.valid_type(expected, &self.generics.clone(), e.span.clone());
                expected.clone()
            }
            ExprKind::Unary(op, _) if Pass::from_receiver_marker(op) == Some(Pass::Out) => {
                self.check_out_dest(e.span.clone())
            }
            ExprKind::Unary(op, _) if Pass::from_receiver_marker(op).is_some() => {
                self.error(
                    "E0308",
                    "a parenthesized pass mode needs a method call",
                    e.span.clone(),
                );
                Type::Infer
            }
            ExprKind::Unary(op, v) if op == "*" => self.region_deref(v, env, e.span.clone()),
            ExprKind::Unary(op, _)
                if matches!(
                    op.as_str(),
                    GHOST_EXPR_OPERATOR | GHOST_LET_OPERATOR | GHOST_ARG_OPERATOR
                ) =>
            {
                self.check_ghost(e.span.clone())
            }
            ExprKind::Unary(op, v) if let Some(conversion) = crate::numeric::conversion(op) => {
                self.conversion_expr(op, conversion, v, env, e.span.clone())
            }
            ExprKind::Unary(op, v)
                if let Some(conversion) = crate::numeric::float::float_conversion(op) =>
            {
                self.float_conversion_expr(op, conversion, v, env)
            }
            ExprKind::Unary(op, v) => {
                let t = self.expr_expected(v, env, Usage::Own, expected);
                let t = crate::numeric::default_type(&t);
                if op == "~" {
                    self.check_complement(&t, e.span.clone());
                    t
                } else if op == "!" {
                    self.expect_type(&Type::named("bool"), &t, e.span.clone());
                    Type::named("bool")
                } else {
                    if !numeric(&t) {
                        self.error("E0200", "negation requires a number", e.span.clone());
                    }
                    if let Some(kind) = crate::numeric::IntegerKind::from_type(&t)
                        && self
                            .integer_fact(v, env)
                            .and_then(|n| integer_widths_rules::fact_neg(kind, n))
                            .is_none()
                    {
                        self.overflow_failure(env, e.span.clone());
                    }
                    t
                }
            }
            ExprKind::Binary(op, l, r)
                if crate::strings::is_comparison(op)
                    && (self.text_operand(l, env) || self.text_operand(r, env)) =>
            {
                self.string_comparison(l, r, env)
            }
            ExprKind::Binary(op, l, r)
                if crate::numeric::is_shift(op) || crate::numeric::wrapping_shift(op).is_some() =>
            {
                self.shift_expr(op, l, r, env, e.span.clone(), expected)
            }
            ExprKind::Binary(op, l, r)
                if crate::numeric::wrapping_operator(op).is_some()
                    || crate::numeric::saturating_operator(op).is_some() =>
            {
                self.total_integer_operands(
                    op,
                    [l.as_ref(), r.as_ref()].into_iter(),
                    env,
                    e.span.clone(),
                    expected,
                )
            }
            ExprKind::Binary(op, _, _) if op == MODE_SPEC_TYPE => {
                self.reject_four_axis_modes(e.span.clone());
                Type::Infer
            }
            ExprKind::Binary(op, l, r) => 'binary: {
                let bit = crate::numeric::is_bit_operator(op);
                let arithmetic = bit || matches!(op.as_str(), "+" | "-" | "*" | "/" | "%");
                let goal = if matches!(op.as_str(), "&&" | "||") {
                    Type::named("bool")
                } else if arithmetic && numeric(expected) && *expected != Type::Infer {
                    expected.clone()
                } else {
                    Type::Infer
                };
                let a = self.expr_expected(l, env, Usage::Own, &goal);
                // The dividend's fact is the value already evaluated: the right
                // operand may reassign a binding the left one read.
                let left_fact = self.integer_fact(l, env);
                let left_bounds = self.integer_bounds(l, env);
                let left_index = Self::loop_index(l, env);
                let left_operand = self.total_operand_bounds(l, env);
                let pipe = (op == script_ops::PIPE_OPERATOR && self.script_pipes.is_some())
                    .then(|| script_ops::pipe_function(self.world, &a))
                    .flatten();
                let right_goal = if goal != Type::Infer {
                    goal
                } else if let Some(pipe) = pipe {
                    pipe.params[1].ty.clone()
                } else if float_math_rules::float_literal_tree(l) {
                    // `2.0 * x`: the right operand decides the float kind.
                    Type::Infer
                } else if !matches!(a, Type::IntLiteral(_)) {
                    a.clone()
                } else {
                    Type::Infer
                };
                let b = if matches!(op.as_str(), "&&" | "||") {
                    let before = env.clone();
                    let dead = matches!(
                        (&l.kind, op.as_str()),
                        (ExprKind::Literal(Literal::Bool(false)), "&&")
                            | (ExprKind::Literal(Literal::Bool(true)), "||")
                    );
                    self.dead += usize::from(dead);
                    let b = self.expr_expected(r, env, Usage::Own, &right_goal);
                    self.dead -= usize::from(dead);
                    if dead {
                        *env = before;
                    } else {
                        self.merge(
                            env,
                            BranchJoin::ShortCircuit { skipped: &before },
                            e.span.clone(),
                        );
                    }
                    b
                } else if matches!(op.as_str(), "/" | "%") {
                    self.divisor(r, env, &right_goal)
                } else {
                    self.expr_expected(r, env, Usage::Own, &right_goal)
                };
                if let (Some(pipe), Some(sites)) = (pipe, &mut self.script_pipes)
                    && b == pipe.params[1].ty
                {
                    sites.insert((e.span.start, e.span.end), pipe.name.clone());
                    break 'binary pipe.result.clone();
                }
                // A float literal left operand takes an f32 right operand's
                // kind (`2.0 * x`).
                let a = self.retype_float_literal(l, env, &a, &b);
                let common = match (&a, &b) {
                    (Type::IntLiteral(x), Type::IntLiteral(y)) => {
                        crate::numeric::IntegerKind::default_for((*x).max(*y)).ty()
                    }
                    (Type::IntLiteral(_), t) => t.clone(),
                    (t, _) => t.clone(),
                };
                self.expect_type(&common, &a, l.span.clone());
                self.expect_type(&common, &b, r.span.clone());
                if matches!(a, Type::IntLiteral(_)) {
                    self.types
                        .insert((l.span.start, l.span.end), common.clone());
                }
                if matches!(b, Type::IntLiteral(_)) {
                    self.types
                        .insert((r.span.start, r.span.end), common.clone());
                }
                if bit {
                    self.check_bit_operands(op, &common, e.span.clone());
                } else if (arithmetic || matches!(op.as_str(), "<" | "<=" | ">" | ">="))
                    && !numeric(&common)
                {
                    self.error(
                        "E0200",
                        "this operator requires numeric operands",
                        e.span.clone(),
                    );
                }
                if matches!(op.as_str(), "==" | "!=") && self.mode(&common) == Mode::Linear {
                    self.error("E0302","equality cannot discharge linear obligations; compare copy fields and explicitly consume their owners",e.span.clone());
                } else if matches!(op.as_str(), "==" | "!=") && self.extern_handle(&common) {
                    self.error(
                        "E0200",
                        "extern type handles are opaque and cannot be compared; ask their library",
                        e.span.clone(),
                    );
                }
                if matches!(op.as_str(), "/" | "%")
                    && integer(&common)
                    && !self.nonzero(r, env)
                    && !self.nonzero_divisor(r, env)
                {
                    self.primitive_failure(env, e.span.clone());
                }
                if let Some(kind) = crate::numeric::IntegerKind::from_type(&common)
                    && crate::numeric::may_overflow(op, kind)
                    && !self.in_range(op, kind, left_fact, self.integer_fact(r, env))
                    && !Self::quotient_in_range(op, kind, left_bounds, self.integer_bounds(r, env))
                    && !self.total_operation(op, kind, left_operand, r, env)
                    && !((left_index
                        || Self::loop_index(r, env)
                        || self
                            .world
                            .contracts
                            .signatures
                            .get(&self.current)
                            .is_some_and(contracts::Signature::refined))
                        && Self::bounds_in_range(
                            op,
                            kind,
                            left_bounds,
                            self.integer_bounds(r, env),
                        ))
                {
                    self.overflow_failure(env, e.span.clone());
                }
                if matches!(
                    op.as_str(),
                    "&&" | "||" | "==" | "!=" | "<" | "<=" | ">" | ">="
                ) {
                    Type::named("bool")
                } else {
                    common
                }
            }
            ExprKind::Assign(op, l, r) if let Some(t) = self.array_assign(e, op, l, r, env) => t,
            ExprKind::Assign(op, l, r) => {
                let Some(p) = Place::from_expr(l) else {
                    // A field path through a sequence element is rewritten
                    // to an element view (`crate::seq::element_paths`),
                    // which needs the sequence's type.
                    self.note_element_bases(l, env);
                    self.error("E0300", "assignment requires a place", l.span.clone());
                    return Type::Infer;
                };
                if let ExprKind::Field(base, f) = &l.kind
                    && crate::tiled::is_seq_type(&self.peek_type(base, env))
                {
                    self.error(
                        "E0202",
                        format!(
                            "cannot assign TiledSeq column '{f}' directly; use col_set[{f}](index, value)"
                        ),
                        l.span.clone(),
                    );
                    self.expr(r, env, Usage::Own);
                    return Type::unit();
                }
                if op != "="
                    && self.world.contracts.out_param(&self.current, &p.root)
                    && env
                        .bindings
                        .get(&p.root)
                        .is_some_and(|b| b.pass == Pass::Inout)
                {
                    self.error(
                        out_dest::DESTINATION,
                        "out initialization cannot read the previous value",
                        l.span.clone(),
                    );
                }
                let expected = self.check_place(
                    &p,
                    env,
                    Usage::Borrow(Pass::Inout),
                    l.span.clone(),
                    op == "=",
                );
                self.types
                    .insert((l.span.start, l.span.end), expected.clone());
                let target_fact = |env: &Env| {
                    env.bindings
                        .get(&p.root)
                        .filter(|_| p.path.is_empty())
                        .and_then(|b| b.integer)
                };
                let before = target_fact(env);
                let target_state = |env: &Env| {
                    env.bindings
                        .get(&p.root)
                        .filter(|_| p.path.is_empty())
                        .map(|b| b.mutation)
                };
                let state_before = target_state(env);
                let bounds_before = state_before
                    .as_ref()
                    .and_then(|_| self.integer_bounds(l, env));
                let base_op = op.strip_suffix('=').unwrap_or(op);
                if crate::numeric::is_shift(base_op) {
                    self.check_shift_assignment_amount(base_op, &expected, r, env, e.span.clone());
                } else {
                    let goal = self.literal_assignment(&p, r, env, &expected);
                    let actual = self.expr_expected(r, env, Usage::Own, &goal);
                    self.expect_type(&expected, &actual, r.span.clone());
                    if bound_capabilities(&expected) != bound_capabilities(&actual) {
                        self.error(
                            "E0403",
                            "assignment cannot change a place's lexical capability scope",
                            r.span.clone(),
                        );
                    }
                }
                let initializing = op == "=" && self.init_out(env, &p, &l.span);
                if initializing {
                    self.initializers.insert((e.span.start, e.span.end));
                }
                if !initializing
                    && self.mode(&expected) == Mode::Linear
                    && !env.bindings.get(&p.root).is_some_and(|b| {
                        self.world.contracts.out_param(&self.current, &p.root)
                            && b.pass == Pass::Inout
                    })
                {
                    self.error(
                        "E0302",
                        "assignment cannot discard an existing linear value",
                        l.span.clone(),
                    );
                }
                self.check_compound_operands(op, &expected, l.span.clone());
                if matches!(op.as_str(), "/=" | "%=") && integer(&expected) && !self.nonzero(r, env)
                {
                    self.primitive_failure(env, e.span.clone());
                }
                // If the right side reassigns the target, either value may be
                // the one combined, so only an unchanged fact is trusted.
                let old = target_fact(env).filter(|_| target_fact(env) == before);
                let value = self.integer_fact(r, env);
                let value_bounds = self.integer_bounds(r, env);
                let old_bounds = bounds_before.filter(
                    |_| matches!((&state_before, target_state(env)), (Some(a), Some(b)) if *a == b),
                );
                let kind = crate::numeric::IntegerKind::from_type(&expected);
                if let Some(kind) = kind
                    && op != "="
                    && crate::numeric::may_overflow(op, kind)
                    && !self.in_range(base_op, kind, old, value)
                    && !Self::quotient_in_range(base_op, kind, old_bounds, value_bounds)
                {
                    self.overflow_failure(env, e.span.clone());
                }
                let fact = if op == "=" {
                    value
                } else {
                    kind.zip(old).zip(value).and_then(|((k, a), b)| {
                        integer_widths_rules::fact_checked(k, base_op, a, b).ok()
                    })
                };
                let nonzero = fact.is_some_and(|n| n != 0) || (op == "=" && self.nonzero(r, env));
                // A write to a field never establishes a fact about its root.
                let range = value_bounds.filter(|_| op == "=" && p.path.is_empty());
                if let Some(binding) = env.binding_mut(&p.root) {
                    binding.mutation = mutation_stamp();
                    binding.integer = fact.filter(|_| p.path.is_empty());
                    binding.nonzero = nonzero && p.path.is_empty();
                    binding.range = range.map(|(lo, hi)| IntRange {
                        lo,
                        hi,
                        at: binding.mutation,
                        looped: false,
                    });
                }
                Type::unit()
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                let t = self.expr(condition, env, Usage::Own);
                self.expect_type(&Type::named("bool"), &t, condition.span.clone());
                let mut left = env.clone();
                self.refine_condition(condition, &mut left, true);
                let a = self.expr_expected(then, &mut left, Usage::Own, expected);
                let mut right = env.clone();
                self.refine_condition(condition, &mut right, false);
                let b = otherwise
                    .as_ref()
                    .map(|e| self.expr_expected(e, &mut right, Usage::Own, expected))
                    .unwrap_or_else(Type::unit);
                let result = self.join_types(&a, &b, e.span.clone());
                self.expect_type(&result, &a, then.span.clone());
                self.expect_type(&result, &b, e.span.clone());
                self.constrain_literals(then, &result);
                if let Some(otherwise) = otherwise {
                    self.constrain_literals(otherwise, &result);
                }
                if a.name() == "Never" {
                    *env = right;
                } else if b.name() == "Never" {
                    *env = left;
                } else {
                    self.merge(
                        env,
                        BranchJoin::If {
                            then: &left,
                            otherwise: &right,
                        },
                        e.span.clone(),
                    );
                }
                result
            }
            ExprKind::Match { value, arms } => {
                // Matching a place of a borrowed (`in`/`inout`) binding whose
                // type is not copy borrows it: the pattern's bindings are
                // `in` borrows of its payloads, `Box` contents included, so a
                // borrowed tree can be walked any number of times (§4.3).
                let Some(rows) = or_patterns::arms(arms) else {
                    self.error(
                        "E0214",
                        "or-pattern alternatives exceed the coverage limit",
                        e.span.clone(),
                    );
                    return Type::Infer;
                };
                let view = self.element_view_scrutinee(value, &rows, env);
                let borrowed = view
                    .as_ref()
                    .map(|(pass, _)| *pass)
                    .or_else(|| self.borrowed_scrutinee(value, env));
                if borrowed.is_some()
                    && arms.iter().any(|(pattern, body)| {
                        pattern.has_alternatives() || body.match_guard().is_some()
                    })
                {
                    self.guarded_borrows.insert((e.span.start, e.span.end));
                }
                let usage = borrowed.map_or(Usage::Own, |_| Usage::Borrow(Pass::In));
                self.element_view = view.as_ref().map(|(pass, _)| *pass);
                let t = self.expr(value, env, usage);
                self.element_view = None;
                if !generators::is_idle_assertion(self.world, &self.current, arms, &t) {
                    self.coverage(&rows, &t, e.span.clone());
                }
                let borrow_base = self.match_borrows.len();
                match view {
                    // An element view (§13) borrows its sequence for the
                    // whole match: `in` lets the arms read it, `inout`
                    // lends it exclusively.
                    Some((pass, p)) => self.match_borrows.push((p, value.span.clone(), pass)),
                    None => {
                        if borrowed.is_some()
                            && let Some(p) = Place::from_expr(value)
                        {
                            self.match_borrows.push((p, value.span.clone(), Pass::In));
                        }
                    }
                }
                let original = &*env;
                let mut branches = vec![];
                let mut result = Type::named("Never");
                let bindings = |env: &Env| {
                    env.bindings
                        .iter()
                        .filter(|(name, binding)| {
                            original
                                .bindings
                                .get(name)
                                .is_none_or(|old| old.span != binding.span)
                        })
                        .map(|(name, binding)| (name.clone(), binding.ty.clone(), binding.pass))
                        .collect::<Vec<_>>()
                };
                for group in rows.chunk_by(|a, b| a.1.span == b.1.span) {
                    let (pat, body) = &group[0];
                    let mut arm = (*original).clone();
                    let pass = borrowed.unwrap_or(Pass::Sink);
                    self.bind_mode(pat, &t, &mut arm, pass);
                    let typed = bindings(&arm);
                    for (alternative, _) in &group[1..] {
                        let mut alt = (*original).clone();
                        self.bind_mode(alternative, &t, &mut alt, pass);
                        if bindings(&alt) != typed {
                            self.error(
                                "E0214",
                                "every alternative of an or-pattern must bind the same names, types and modes",
                                alternative.span.clone(),
                            );
                        }
                    }
                    let names = typed
                        .into_iter()
                        .map(|(name, _, _)| name)
                        .collect::<Vec<_>>();
                    let arm_body = if let Some((condition, guarded)) = body.match_guard() {
                        let mut guard_env = arm.clone();
                        guard_env.edit_where(
                            |name, binding| {
                                original
                                    .bindings
                                    .get(name)
                                    .is_none_or(|old| old.span != binding.span)
                            },
                            |binding| binding.pass = Pass::In,
                        );
                        self.expr_expected(
                            condition,
                            &mut guard_env,
                            Usage::Own,
                            &Type::named("bool"),
                        );
                        if arm.bindings.iter().any(|(name, before)| {
                            guard_env.bindings.get(name).is_none_or(|after| {
                                before.span != after.span
                                    || before.moved != after.moved
                                    || before.mutation != after.mutation
                            })
                        }) {
                            self.error(
                                "E0215",
                                "a match guard cannot move or modify a binding from its arm or surrounding scope",
                                condition.span.clone(),
                            );
                        }
                        guarded
                    } else {
                        body
                    };
                    let arm_type = self.expr_expected(arm_body, &mut arm, Usage::Own, expected);
                    self.exhaust(&arm, names.clone(), body.span.clone());
                    for n in names {
                        arm.bindings.remove(&n);
                        if let Some(old) = original.bindings.get(&n) {
                            arm.bindings.insert(n, old.clone());
                        }
                    }
                    if result.name() == "Never" {
                        result = arm_type.clone();
                    } else {
                        let common = self.join_types(&result, &arm_type, body.span.clone());
                        self.expect_type(&common, &result, body.span.clone());
                        self.expect_type(&common, &arm_type, body.span.clone());
                        result = common;
                    }
                    if arm_type.name() != "Never" {
                        branches.push(arm);
                    }
                }
                self.match_borrows.truncate(borrow_base);
                for (_, body) in arms {
                    self.constrain_literals(
                        body.match_guard().map_or(body, |(_, arm)| arm),
                        &result,
                    );
                }
                let mut branches = branches.into_iter();
                if let Some(first) = branches.next() {
                    *env = first;
                    for branch in branches {
                        self.merge(
                            env,
                            BranchJoin::AnotherExit { exit: &branch },
                            e.span.clone(),
                        );
                    }
                }
                result
            }
            ExprKind::Try(value) => {
                let target = if *expected != Type::Infer {
                    Type::Named("Result".into(), vec![expected.clone(), Type::Infer])
                } else {
                    Type::Infer
                };
                let t = self.expr_expected(value, env, Usage::Own, &target);
                if let Type::Named(n, args) = &t
                    && n == "Option"
                    && args.len() == 1
                {
                    return self.try_option(e, &args[0]);
                }
                if let Type::Named(n, args) = t {
                    if n == "Result" && args.len() == 2 {
                        self.try_result(e, value, env, &args[0], &args[1])
                    } else {
                        self.error("E0200", TRY_OPERAND, e.span.clone());
                        Type::Infer
                    }
                } else {
                    self.error("E0200", TRY_OPERAND, e.span.clone());
                    Type::Infer
                }
            }
            ExprKind::Closure {
                params,
                mode,
                result,
                effects,
                infer_effects,
                body,
            } => {
                let mut params = params.clone();
                let mut result = result.clone();
                if let Type::Function {
                    params: expected_params,
                    result: expected_result,
                    ..
                } = expected
                {
                    if params.len() != expected_params.len() {
                        self.error(
                            "E0207",
                            "closure parameter count differs from expected function type",
                            e.span.clone(),
                        );
                    }
                    for (p, (pass, t)) in params.iter_mut().zip(expected_params) {
                        if p.pass != *pass {
                            self.error("E0308","closure parameter passing mode differs from expected function type",p.span.clone());
                        }
                        if p.ty == Type::Infer {
                            p.ty = t.clone();
                        }
                    }
                    if result == Type::Infer {
                        result = *expected_result.clone();
                    }
                }
                self.closure(
                    &params,
                    *mode,
                    &result,
                    effects,
                    *infer_effects,
                    body,
                    env,
                    e.span.clone(),
                )
            }
            ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_) => self
                .control_expr(e, env, expected)
                .expect("loop-family expression"),
            ExprKind::Handle {
                effect,
                state,
                body,
                ret,
                ops,
            } => self.handle(effect, state, body, ret, ops, env, e.span.clone(), expected),
        };
        let ty = if matches!(usage, Usage::Borrow(Pass::In))
            && crate::seq::is_slice_type(expected)
            && crate::seq::is_seq_type(&ty)
            && Place::from_expr(e).is_some()
            && let Some(element) = crate::seq::elem(&ty)
        {
            self.view_args
                .insert((e.span.start, e.span.end), script_ops::BorrowedView::Slice);
            crate::seq::slice_of(element.clone())
        } else {
            instantiate_latent_effects(&ty, expected)
        };
        if *expected != Type::Infer {
            self.expect_type(expected, &ty, e.span.clone());
            // A literal in an aggregate takes its 128-bit field's kind, whose
            // layout is two words (SH2 lane 2, #1174). Only types holding
            // `i128` or `u128` change.
            if crate::integer_widths::holds_wide(expected) {
                self.constrain_literals(e, expected);
            }
        }
        if let Some(before) = before {
            let mut moved = vec![];
            for (n, b) in env.bindings.iter() {
                if let Some(old) = before.bindings.get(n)
                    && b.span == old.span
                {
                    for path in &b.moved {
                        if !old.moved.contains(path) {
                            moved.push(Place {
                                root: n.clone(),
                                path: path.clone(),
                            });
                        }
                    }
                }
            }
            self.moves.insert((e.span.start, e.span.end), moved);
        }
        self.types.insert((e.span.start, e.span.end), ty.clone());
        ty
    }
    fn construct(
        &mut self,
        name: &str,
        mut fields: Vec<(String, &Expr)>,
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        let Some((a, v)) = self.world.constructor(name) else {
            self.error("E0201", format!("unknown constructor '{name}'"), span);
            return Type::Infer;
        };
        if v.fields
            .iter()
            .any(|f| f.name == clock_quotient::REPRESENTATION)
            && !matches!(fields.as_slice(), [(n, _)] if n == clock_quotient::REPRESENTATION)
        {
            self.error(
                clock_quotient::CODE,
                clock_quotient::PRIVATE_CONSTRUCTOR,
                span,
            );
            return Type::Infer;
        }
        if crate::fip::active(self.world) && a.name == crate::fip::BOX_TYPE {
            self.error(
                "E0800",
                "Box[T] must be constructed with Box::new or Box::new_in_caller",
                span.clone(),
            );
        }
        let base = fields
            .last()
            .is_some_and(|(field, _)| field == STRUCT_BASE)
            .then(|| fields.pop().expect("base field").1);
        if let Some(base) = base {
            self.struct_updates = true;
            if a.is_enum || !v.named {
                self.error(
                    "E0204",
                    "struct update requires a named struct",
                    base.span.clone(),
                );
            }
        }
        let mut vars = BTreeMap::new();
        if *expected != Type::Infer {
            self.valid_type(expected, &self.generics.clone(), span.clone());
        }
        if let Type::Named(n, args) = expected
            && n == &a.name
        {
            vars.extend(
                a.generics
                    .iter()
                    .zip(args)
                    .filter(|(_, ty)| **ty != Type::Infer)
                    .map(|(g, t)| (g.name.clone(), t.clone())),
            );
        }
        if let Some(base) = base {
            let mut ty = self.peek_type(base, env);
            if ty == Type::Infer
                && !fields.is_empty()
                && a.generics.iter().any(|g| !vars.contains_key(&g.name))
            {
                // Discover the base's type while preserving the real check's
                // replacement-first evaluation and ownership order. Nested
                // probes share the same budget.
                let budget = self
                    .struct_update_probes
                    .clone()
                    .unwrap_or_else(|| Rc::new(Cell::new(STRUCT_UPDATE_PROBE_LIMIT)));
                if let Some(remaining) = budget.get().checked_sub(1) {
                    budget.set(remaining);
                    let mut probe = self.clone();
                    probe.struct_update_probes = Some(Rc::clone(&budget));
                    let mut probe_env = env.clone();
                    ty = call_markers::collect(|| {
                        let before = probe.diagnostics.len();
                        let base_ty =
                            probe.expr_expected(base, &mut probe_env, Usage::Own, expected);
                        if budget.get() == 0 || probe.diagnostics.len() != before {
                            return Type::Infer;
                        }
                        if let Type::Named(owner, args) = &base_ty
                            && owner == &a.name
                        {
                            let mut context_vars = vars.clone();
                            for (generic, ty) in a.generics.iter().zip(args) {
                                context_vars
                                    .entry(generic.name.clone())
                                    .or_insert_with(|| ty.clone());
                            }
                            probe_env = env.clone();
                            for (name, expr) in &fields {
                                if let Some(field) =
                                    v.fields.iter().find(|field| field.name == *name)
                                {
                                    let target = substitute(&field.ty, &context_vars);
                                    probe.expr_expected(expr, &mut probe_env, Usage::Own, &target);
                                }
                            }
                            if budget.get() == 0 || probe.diagnostics.len() != before {
                                // An unconstrained base can default its generic arguments.
                                // Let incompatible replacements contextualize that base.
                                return Type::Infer;
                            }
                        }
                        base_ty
                    })
                    .0;
                }
            }
            if let Type::Named(owner, args) = ty
                && owner == a.name
            {
                for (generic, ty) in a.generics.iter().zip(args) {
                    if ty != Type::Infer {
                        vars.entry(generic.name.clone()).or_insert(ty);
                    }
                }
            }
        }
        let mut seen = BTreeSet::new();
        for (n, e) in &fields {
            let mut context_vars = vars.clone();
            for g in &a.generics {
                context_vars.entry(g.name.clone()).or_insert(Type::Infer);
            }
            let target = v
                .fields
                .iter()
                .find(|f| f.name == *n)
                .map(|f| substitute(&f.ty, &context_vars))
                .unwrap_or(Type::Infer);
            let t = self.expr_expected(e, env, Usage::Own, &target);
            if !seen.insert(n.clone()) {
                self.error("E0204", "duplicate constructor field", e.span.clone());
            }
            if let Some(f) = v.fields.iter().find(|f| f.name == *n) {
                infer(&f.ty, &t, &a.generics, &mut vars);
                self.expect_type(&substitute(&f.ty, &vars), &t, e.span.clone());
            } else {
                self.error("E0202", format!("unknown field '{n}'"), e.span.clone());
            }
        }
        if let Some(base) = base {
            let applied = Type::Named(
                a.name.clone(),
                a.generics
                    .iter()
                    .map(|p| vars.get(&p.name).cloned().unwrap_or(Type::Infer))
                    .collect(),
            );
            let base_ty = self.expr_expected(base, env, Usage::Own, &applied);
            if let Type::Named(owner, arguments) = base_ty
                && owner == a.name
            {
                for (generic, ty) in a.generics.iter().zip(arguments) {
                    vars.insert(generic.name.clone(), ty);
                }
            }
            for (name, expr) in &fields {
                if let Some(field) = v.fields.iter().find(|field| field.name == *name) {
                    let ty = substitute(&field.ty, &vars);
                    if field.modality == Some(Mode::Linear) || self.mode(&ty) == Mode::Linear {
                        self.error(
                            "E0302",
                            "struct update cannot discard a linear field",
                            expr.span.clone(),
                        );
                    }
                    self.constrain_literals(expr, &ty);
                    let actual = self.peek_type(expr, env);
                    self.expect_type(&ty, &actual, expr.span.clone());
                }
            }
        } else if seen.len() != v.fields.len() {
            self.error(
                "E0204",
                format!("constructor '{name}' requires {} fields", v.fields.len()),
                span.clone(),
            );
        }
        self.generic_bounds(&a.generics, &vars, span);
        Type::Named(
            a.name.clone(),
            a.generics
                .iter()
                .map(|g| vars.get(&g.name).cloned().unwrap_or(Type::Infer))
                .collect(),
        )
    }
    fn generic_bounds(&mut self, params: &[Generic], vars: &BTreeMap<String, Type>, span: Span) {
        for g in params {
            if let Some(t) = vars.get(&g.name)
                && *t != Type::Infer
                && g.row != matches!(t, Type::Row(_))
            {
                self.error(
                    "E0205",
                    "generic type and effect-row arguments have different kinds",
                    span.clone(),
                );
            }
            if let Some(t) = vars.get(&g.name)
                && !g.row
                && self.mode(t) > g.bound
            {
                self.error(
                    "E0205",
                    format!(
                        "type {t} has mode {:?}, exceeding {:?} bound for {}",
                        self.mode(t),
                        g.bound,
                        g.name
                    ),
                    span.clone(),
                );
            }
        }
    }
    fn call(
        &mut self,
        callee: &Expr,
        types: &[Type],
        args: &[Arg],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        if let Some(argument) = args.iter().find(|argument| {
            argument
                .projections
                .iter()
                .any(|(_, pass)| *pass == Pass::Out)
        }) {
            return self.check_out_dest(argument.expr.span.clone());
        }
        if let ExprKind::Field(receiver, _) = &callee.kind
            && matches!(&receiver.kind, ExprKind::Unary(op, _)
                if Pass::from_receiver_marker(op) == Some(Pass::Out))
        {
            return self.check_out_dest(receiver.span.clone());
        }
        // A type argument can itself contain a region handle. Resolve its
        // lexical brand before constructing or inferring the callee's types.
        let normalized;
        let types = if !types.is_empty() && !self.cap_aliases.is_empty() {
            normalized = types
                .iter()
                .map(|ty| self.region_annotation(ty))
                .collect::<Vec<_>>();
            normalized.as_slice()
        } else {
            types
        };
        if let Some(ty) = self.project_continuation(callee, types, args, env, &span, expected) {
            return ty;
        }
        let claim = self.check_escrow_call(callee, args, env, &span);
        let result = self.dispatch_call(callee, types, args, env, span, expected);
        if let Some(key) = claim {
            self.fission.claiming.remove(&key);
        }
        for arg in args.iter().filter(|arg| !arg.projections.is_empty()) {
            let site = &arg.expr.span;
            if !self
                .checked_argument_projections
                .remove(&(site.start, site.end))
            {
                self.error(
                    "E0308",
                    "a projected argument requires a resolved projected parameter",
                    site.clone(),
                );
            }
        }
        result
    }

    fn dispatch_call(
        &mut self,
        callee: &Expr,
        types: &[Type],
        args: &[Arg],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        if let ExprKind::Name(name) = &callee.kind
            && !env.bindings.contains_key(name)
        {
            if crate::fip::active(self.world)
                && matches!(
                    name.as_str(),
                    crate::fip::BOX_NEW | crate::fip::BOX_NEW_IN_CALLER
                )
            {
                return self.fip_box_call(name, types, args, env, span, expected);
            }
            if self.world.constructor(name).is_some() {
                let t = self.construct(
                    name,
                    args.iter()
                        .enumerate()
                        .map(|(i, a)| (i.to_string(), &a.expr))
                        .collect(),
                    env,
                    span.clone(),
                    &if types.is_empty() {
                        expected.clone()
                    } else {
                        Type::Named(
                            self.world.constructor(name).unwrap().0.name.clone(),
                            types.to_vec(),
                        )
                    },
                );
                if !types.is_empty()
                    && let Type::Named(n, actual) = &t
                {
                    let expected = Type::Named(n.clone(), types.to_vec());
                    self.expect_type(&expected, &Type::Named(n.clone(), actual.clone()), span);
                    return expected;
                }
                return t;
            }
            if crate::numeric::wrapping_intrinsic(name).is_some() {
                return self.wrapping_call(name, types, args, env, span, expected);
            }
            if !self.world.functions.contains_key(name)
                && let Some(t) = self.vector_call(name, types, args, env, span.clone(), expected)
            {
                return t;
            }
            if !self.world.functions.contains_key(name)
                && let Some(t) = self.tiled_call(name, types, args, env, span.clone(), expected)
            {
                return t;
            }
            if !self.world.functions.contains_key(name)
                && let Some(t) = self.seq_call(name, types, args, env, span.clone(), expected)
            {
                return t;
            }
            if let Some(f) = self.world.functions.get(name) {
                if name.starts_with(crate::dyn_trait::VTABLE_STUB)
                    && let Some(receiver) = args.first()
                {
                    // Elaboration rewrites the virtual method into a direct
                    // stub call. Its result still uses the box's trait args.
                    let receiver = self.receiver_type(&receiver.expr, env);
                    let mut stub = f.clone();
                    let trait_args = crate::pact_frontend::specialize_dyn_stub(
                        &mut stub,
                        &receiver,
                        self.world,
                        &self.current,
                    );
                    let key = (span.start, span.end);
                    let result = self.apply(&stub, types, args, None, env, span, expected);
                    if !trait_args.is_empty() {
                        let mut call_args = self.calls.get(&key).cloned().unwrap_or_default();
                        call_args.extend(trait_args);
                        self.calls.insert(key, call_args);
                    }
                    return result;
                }
                return self.apply(f, types, args, None, env, span, expected);
            }
            // Bitwise intrinsics behind the built-in secret operations
            // (`capability_effects`); user functions take precedence.
            if crate::capability_effects::bit_intrinsic(name).is_some() {
                return self.wrapping_call(name, types, args, env, span, expected);
            }
            // Integer conversions and rotations (`vesper.arith.checked/1`);
            // user functions take precedence.
            if let Some(conversion) = crate::numeric::conversion(name) {
                return self.conversion_call(name, conversion, types, args, env, span);
            }
            if crate::numeric::rotate_intrinsic(name).is_some() {
                return self.rotate_call(name, types, args, env, span, expected);
            }
            // Float intrinsics and conversions (`vesper.float.ieee754/1`);
            // user functions take precedence.
            if let Some(op) = crate::numeric::float::math_intrinsic(name) {
                return self.math_call(op, types, args, env, span, expected);
            }
            if let Some(c) = crate::numeric::float::float_conversion(name) {
                return self.float_conversion_call(name, c, types, args, env, span);
            }
            if let Some(k) = crate::numeric::float::saturating_conversion(name) {
                return self.saturating_call(name, k, types, args, env, span);
            }
            if let Some(b) = crate::numeric::float::bits_intrinsic(name) {
                return self.bits_call(name, b, types, args, env, span);
            }
            if name
                .split_once("::")
                .is_some_and(|(e, _)| e == crate::regions::REGION_EFFECT)
                && crate::regions::active(self.world)
            {
                self.error(
                    "E0790",
                    "region operations are called through their capability, as in `r.box(value)`",
                    span,
                );
                for a in args {
                    self.expr(&a.expr, env, Usage::Own);
                }
                return Type::Infer;
            }
            if let Some((eff, op)) = name.split_once("::")
                && let Some(decl) = self.world.effects.get(eff)
                && let Some(f) = decl.ops.iter().find(|f| f.name == op)
            {
                let f = f.clone();
                let mut vars = BTreeMap::new();
                let mut f = f;
                f.generics = decl.generics.clone();
                let context = self
                    .active_effect(&Effect {
                        label: None,
                        name: eff.into(),
                        args: vec![],
                    })
                    .or_else(|| {
                        self.allowed
                            .instances
                            .iter()
                            .rev()
                            .find(|e| e.name == eff)
                            .cloned()
                    });
                let inferred_types = if types.is_empty() {
                    context.map(|e| e.args).unwrap_or_default()
                } else {
                    types.to_vec()
                };
                let (result, initialized) = self.apply_args(
                    &f,
                    &inferred_types,
                    args,
                    None,
                    env,
                    span.clone(),
                    &mut vars,
                );
                let effect = Effect {
                    label: None,
                    name: eff.into(),
                    args: decl
                        .generics
                        .iter()
                        .map(|g| vars.get(&g.name).cloned().unwrap_or(Type::Infer))
                        .collect(),
                };
                self.require_effect(&effect, env, span);
                initialized.commit(self, env);
                return result;
            }
            if name.contains("::")
                && let Some(f) =
                    self.trait_call(name, true, args.first().map(|a| &a.expr), env, &span)
            {
                return match f {
                    Some(f) => self.apply(&f, types, args, None, env, span, expected),
                    None => Type::Infer,
                };
            }
        }
        if let ExprKind::Field(base, method) = &callee.kind {
            if let ExprKind::Name(label) = &base.kind
                && !env.bindings.contains_key(label)
                && let Some(effect) = self.region_capability(label)
            {
                self.check_receiver_mode(base, Pass::In);
                return self.region_op(&effect, method, args, env, span, expected);
            }
            if let ExprKind::Name(label) = &base.kind
                && !env.bindings.contains_key(label)
                && let Some(effect) = self
                    .caps
                    .iter()
                    .rev()
                    .chain(self.allowed.instances.iter())
                    .find(|e| {
                        e.label.as_ref() == Some(self.cap_aliases.get(label).unwrap_or(label))
                    })
                    .cloned()
                && let Some(decl) = self.world.effects.get(&effect.name)
                && let Some(f) = decl.ops.iter().find(|f| &f.name == method)
            {
                self.check_receiver_mode(base, Pass::In);
                let mut f = f.clone();
                f.generics = decl.generics.clone();
                let mut vars = BTreeMap::new();
                let (result, initialized) =
                    self.apply_args(&f, &effect.args, args, None, env, span.clone(), &mut vars);
                self.require_effect(&effect, env, span);
                initialized.commit(self, env);
                return result;
            }
            if let Some(t) =
                self.tiled_method_call(base, method, types, args, env, span.clone(), expected)
            {
                return t;
            }
            if let Some(t) = self.string_method_call(base, method, types, args, env, span.clone()) {
                return t;
            }
            if let Some(t) = self.seq_method_call(base, method, types, args, env, span.clone()) {
                return t;
            }
            if let Some(t) = self.array_method_call(base, method, args, env, span.clone()) {
                return t;
            }
            let mut t = self.peek_type(base, env);
            if t == Type::Infer && crate::check::Place::from_expr(base).is_none() {
                // A literal or call receiver (`"a".concat(b)`).
                t = self.receiver_type(base, env);
            }
            // Record the receiver type for the vector method rewrite.
            // A place normally records only the entire field path.
            if crate::vector::profiles::method_path(&t, method).is_some() {
                self.check_receiver_mode(base, Pass::In);
                self.expr(base, env, Usage::Own);
                return Type::Infer;
            }
            if method == "to_bits"
                && (crate::numeric::FloatKind::from_type(&t).is_some()
                    || t == Type::Infer && Place::from_expr(base).is_none())
            {
                self.check_receiver_mode(base, Pass::In);
                self.by_value_operands("to_bits", types, args, 0, &span);
                let ty = self.expr(base, env, Usage::Own);
                if let Some(kind) = crate::numeric::FloatKind::from_type(&ty) {
                    return kind.bits_kind().ty();
                }
                self.error(
                    "E0200",
                    format!("'to_bits' requires a float, found {ty}"),
                    span,
                );
                return Type::Infer;
            }
            let name = format!("{}::{method}", t.name());
            if let Some(f) = self.world.functions.get(&name) {
                return self.apply(f, types, args, Some(base), env, span, expected);
            }
            if let Some(f) = self.trait_call(method, false, Some(base), env, &span) {
                return match f {
                    Some(f) => self.apply(&f, types, args, Some(base), env, span, expected),
                    None => Type::Infer,
                };
            }
        }
        // Calling a lent function parameter (`f: fn(..)` passed `in` with a
        // function type that is not `copy`, §4.2) reads it: it may be
        // called any number of times and is never consumed.
        let lent_callee = matches!(&callee.kind, ExprKind::Name(n)
            if env.bindings.get(n).is_some_and(|b| b.pass != Pass::Sink
                && b.projections.is_empty()
                && matches!(&b.ty, Type::Function { mode, .. } if *mode != Mode::Copy)));
        let t = self.expr(
            callee,
            env,
            if lent_callee {
                Usage::Borrow(Pass::In)
            } else {
                Usage::Own
            },
        );
        if let Type::Function {
            params,
            result,
            effects,
            mode,
        } = t
        {
            let resuming = matches!(&callee.kind, ExprKind::Name(n)
                if env.bindings.get(n).is_some_and(|b| b.resumption &&
                    self.sugar.continuation(&span, &b.span)));
            let f = Function {
                name: if resuming {
                    sugar::RESUMPTION
                } else {
                    "<closure>"
                }
                .into(),
                fip: false,
                generics: vec![],
                params: params
                    .iter()
                    .enumerate()
                    .map(|(i, (pass, ty))| Param {
                        name: i.to_string(),
                        pass: *pass,
                        ty: ty.clone(),
                        projections: vec![],
                        projection_passes: vec![],
                        span: span.clone(),
                    })
                    .collect(),
                result: *result,
                effects,
                body: None,
                span: span.clone(),
            };
            let result = self.apply(&f, types, args, None, env, span, expected);
            if mode != Mode::Copy {
                env.invalidate_borrowed_facts();
            }
            result
        } else {
            self.error("E0206", format!("{t} is not callable"), span);
            Type::Infer
        }
    }
    fn fip_box_call(
        &mut self,
        name: &str,
        types: &[Type],
        args: &[Arg],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        if types.len() > 1 {
            self.error(
                "E0207",
                format!(
                    "'{name}' expects at most 1 type argument, found {}",
                    types.len()
                ),
                span.clone(),
            );
        }
        if args.len() != 1 {
            self.error(
                "E0207",
                format!("'{name}' expects 1 argument, found {}", args.len()),
                span.clone(),
            );
            for a in args {
                self.expr(&a.expr, env, Usage::Own);
            }
            return Type::Named(crate::fip::BOX_TYPE.into(), vec![Type::Infer]);
        }
        let arg = &args[0];
        if arg.explicit && arg.pass != Pass::Sink {
            self.error(
                "E0308",
                format!("argument mode {:?} does not match Sink parameter", arg.pass),
                arg.expr.span.clone(),
            );
        }
        let inner_expected = if let Some(t) = types.first() {
            self.valid_type(t, &self.generics.clone(), span.clone());
            t.clone()
        } else if let Type::Named(n, a) = expected
            && n == crate::fip::BOX_TYPE
            && a.len() == 1
        {
            a[0].clone()
        } else {
            Type::Infer
        };
        let boxing_object =
            crate::dyn_trait::is_object(&inner_expected) && name == crate::fip::BOX_NEW;
        let value_expected = if boxing_object {
            Type::Infer
        } else {
            inner_expected.clone()
        };
        let actual = self.expr_expected(&arg.expr, env, Usage::Own, &value_expected);
        if !arg.explicit {
            self.record_place_marker(&arg.expr, &span, Pass::Sink, &actual, env);
        }
        if boxing_object {
            // A boxed trait object (§7.3): the box holds the concrete value,
            // whose conformance the frontend selects at this call.
            let actual = crate::numeric::default_type(&actual);
            if crate::dyn_trait::is_object(&actual)
                || matches!(&actual, Type::Named(g, a) if a.is_empty() && crate::dyn_trait::is_dyn_generic(g))
            {
                self.error(
                    "E0631",
                    format!("cannot box a `dyn` value as {inner_expected}: box the concrete value"),
                    arg.expr.span.clone(),
                );
            } else if self.mode(&actual) > Mode::Affine {
                self.error(
                    "E0205",
                    format!("cannot box the linear type {actual} as {inner_expected}: a trait object may be dropped, so its type must be at most affine"),
                    arg.expr.span.clone(),
                );
            }
            return Type::Named(crate::fip::BOX_TYPE.into(), vec![inner_expected]);
        }
        let inner = if inner_expected != Type::Infer {
            self.expect_type(&inner_expected, &actual, arg.expr.span.clone());
            refine_annotation(&inner_expected, &actual)
        } else {
            crate::numeric::default_type(&actual)
        };
        self.constrain_literals(&arg.expr, &inner);
        Type::Named(crate::fip::BOX_TYPE.into(), vec![inner])
    }
    /// The place an `inout` boxed object (§7.3) held by a sequence
    /// element `s[i]` lends: the whole sequence `s`. The element's box
    /// itself is only read; the call mutates the object it points to.
    fn boxed_element_place(&mut self, e: &Expr, env: &Env, param: &Param) -> Option<Place> {
        let ExprKind::Index(base, index) = &e.kind else {
            return None;
        };
        if matches!(index.kind, ExprKind::Range { .. }) {
            return None;
        }
        let element = self.receiver_type(e, env);
        if !crate::dyn_trait::is_boxed(&element) {
            // An element whose type is not copy is lent in place (an
            // element view, §13), and so is any element lent `inout`: the
            // call borrows the element's place in the sequence, which
            // overlaps the whole sequence and every element that may be the
            // same one ([`Place::element`]).
            if element == Type::Infer
                || (self.mode(&element) == Mode::Copy
                    && (param.pass != Pass::Inout
                        || !crate::seq::is_seq_or_slice(&self.peek_type(base, env))))
            {
                return None;
            }
            return Place::element(base, index);
        }
        // An `inout` lend may only reach the object: a vtable stub's
        // receiver or a `dyn` parameter. A callee taking the box itself
        // `inout` could replace it, and the element is not a place.
        if param.pass == Pass::Inout
            && !matches!(&param.ty, Type::Named(g, a)
                if a.is_empty() && (g == "$Self" || crate::dyn_trait::is_dyn_generic(g)))
        {
            return None;
        }
        Place::element(base, index)
    }
    /// Resolves a trait call through the frontend. `None`: not a trait call.
    /// `Some(None)`: a trait call that failed (diagnosed). `Some(Some(f))`:
    /// the selected generated function, recorded for elaboration.
    /// The static type of a trait-call receiver, determined without
    /// checking the expression (its ownership and effects are checked once,
    /// when the call is applied). Chained method calls are typed through
    /// the inherent method or the trait conformance their own receiver
    /// selects.
    fn receiver_type(&mut self, e: &Expr, env: &Env) -> Type {
        if let ExprKind::Literal(l) = &e.kind {
            return crate::numeric::default_type(&literal_type(l));
        }
        let t = self.peek_type(e, env);
        if t != Type::Infer {
            return t;
        }
        if let Some(t) = self.world.types.get(&(e.span.start, e.span.end))
            && *t != Type::Infer
        {
            return t.clone();
        }
        // Receivers that are not places: calls and struct literals have a
        // declared type, and a sequence element its sequence's.
        match &e.kind {
            ExprKind::Index(base, index) if !matches!(index.kind, ExprKind::Range { .. }) => {
                match self.receiver_type(base, env) {
                    Type::Named(n, args)
                        if (n == crate::seq::CHUNK_SEQ_TYPE || n == crate::seq::SLICE_TYPE)
                            && args.len() == 1 =>
                    {
                        args[0].clone()
                    }
                    _ => Type::Infer,
                }
            }
            ExprKind::Call { callee, .. } => match &callee.kind {
                ExprKind::Name(n) if !env.bindings.contains_key(n) => self
                    .world
                    .functions
                    .get(n)
                    .filter(|f| f.generics.is_empty())
                    .map(|f| f.result.clone())
                    .or_else(|| {
                        let (false, kind) = crate::numeric::float::bits_intrinsic(n)? else {
                            return None;
                        };
                        Some(kind.ty())
                    })
                    .unwrap_or(Type::Infer),
                ExprKind::Field(base, method) => {
                    let base_ty = self.receiver_type(base, env);
                    if base_ty == Type::Infer {
                        return Type::Infer;
                    }
                    let inherent = format!("{}::{method}", base_ty.name());
                    let f = match self.world.functions.get(&inherent) {
                        Some(f) => Some(f.clone()),
                        None => self.traits.and_then(|traits| {
                            let generics = self.generics.clone();
                            let current = self.current.clone();
                            let call = TraitCall {
                                callee: method,
                                path: false,
                                receiver: self.trait_receiver(&base_ty),
                                generics: &generics,
                                function: &current,
                                span: e.span.clone(),
                            };
                            match traits.resolve(&call)? {
                                Ok(name) => {
                                    self.world.functions.get(&name).cloned().map(|mut f| {
                                        crate::pact_frontend::specialize_dyn_stub(
                                            &mut f,
                                            &base_ty,
                                            self.world,
                                            &self.current,
                                        );
                                        f
                                    })
                                }
                                Err(_) => None,
                            }
                        }),
                    };
                    let Some(f) = f else {
                        return Type::Infer;
                    };
                    let Some(first) = f.params.first() else {
                        return Type::Infer;
                    };
                    let mut vars = BTreeMap::new();
                    infer(&first.ty, &base_ty, &f.generics, &mut vars);
                    if f.generics.iter().any(|g| !vars.contains_key(&g.name)) {
                        return Type::Infer;
                    }
                    substitute(&f.result, &vars)
                }
                _ => Type::Infer,
            },
            ExprKind::Struct { name, .. } => self
                .world
                .adts
                .get(name)
                .filter(|a| a.generics.is_empty() && !a.is_enum)
                .map(|a| Type::named(&a.name))
                .unwrap_or(Type::Infer),
            _ => Type::Infer,
        }
    }
    fn trait_call(
        &mut self,
        callee: &str,
        path: bool,
        receiver: Option<&Expr>,
        env: &Env,
        span: &Span,
    ) -> Option<Option<Function>> {
        let traits = self.traits?;
        let receiver = match receiver {
            Some(e) => self.receiver_type(e, env),
            None => Type::Infer,
        };
        let generics = self.generics.clone();
        let current = self.current.clone();
        let call = TraitCall {
            callee,
            path,
            receiver: self.trait_receiver(&receiver),
            generics: &generics,
            function: &current,
            span: span.clone(),
        };
        match traits.resolve(&call)? {
            Ok(name) => match self.world.functions.get(&name) {
                Some(f) => {
                    self.resolved.insert((span.start, span.end), name);
                    let mut f = f.clone();
                    crate::pact_frontend::specialize_dyn_stub(
                        &mut f,
                        &receiver,
                        self.world,
                        &self.current,
                    );
                    Some(Some(f))
                }
                None => {
                    self.error(
                        "E0610",
                        format!("trait call resolved to missing function '{name}'"),
                        span.clone(),
                    );
                    Some(None)
                }
            },
            Err(d) => {
                self.diagnostics.push(d);
                Some(None)
            }
        }
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The inputs mirror the call typing judgment"
    )]
    fn apply(
        &mut self,
        f: &Function,
        types: &[Type],
        args: &[Arg],
        receiver: Option<&Expr>,
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        let mut vars = BTreeMap::new();
        if *expected != Type::Infer {
            infer(&f.result, expected, &f.generics, &mut vars);
        }
        let (_, initialized) =
            self.apply_args(f, types, args, receiver, env, span.clone(), &mut vars);
        // The serial schedule holds the first result across the second
        // invocation. Discharge this conditional obligation at each
        // instantiation, where both the result mode and row are known.
        if crate::atomics::pulse_pair(f) && f.effects.tail.is_some() {
            let row = substitute_effects(&f.effects, &vars);
            let abortable = row.tail.is_some()
                || row
                    .instances
                    .iter()
                    .any(|e| self.world.effects.get(&e.name).is_none_or(|d| !d.linear));
            let first = substitute(&f.params[0].ty, &vars);
            if abortable
                && !matches!(first,Type::Function{ref result,..}
                if **result != Type::Infer && self.mode(result)!=Mode::Linear)
            {
                self.error(
                    "E0402",
                    "an abortable child may abandon its sibling's linear result",
                    span.clone(),
                );
            }
        }
        let mut labels = BTreeMap::new();
        for (i, e) in f.effects.instances.iter().enumerate() {
            let mut e = e.clone();
            e.args = e.args.iter().map(|t| substitute(t, &vars)).collect();
            let bound = self.resolve_effect(&e);
            self.require_call_effect(&e, env, span.clone(), f.name == sugar::RESUMPTION);
            if self.dead == 0
                && self
                    .world
                    .fission
                    .outward
                    .get(&f.name)
                    .is_some_and(|row| row.contains(&e.name))
            {
                let target = self.caps.iter().rposition(|c| Some(c) == bound.as_ref());
                let catcher =
                    target.and_then(|t| self.handler_frames.iter().rposition(|h| h.cap == t));
                self.mark_fission(&e.name, catcher);
            }
            let target = bound.and_then(|e| e.label);
            labels.insert(function_capability(&f.name, i), target.clone());
            if let Some(label) = e.label
                && label.starts_with("$latent:")
            {
                labels.insert(label, target);
            }
        }
        if let Some(row) = &f.effects.tail {
            if let Some(Type::Row(effects)) = vars.get(row).cloned() {
                let mut resolved = effects.clone();
                let delegated = types.is_empty() && self.sugar.child_row(f, args, &span);
                for e in &mut resolved.instances {
                    let old = e.label.clone();
                    let bound = self.resolve_effect(e);
                    self.require_call_effect(e, env, span.clone(), delegated);
                    if let Some(bound) = bound {
                        e.label = bound.label;
                    }
                    if let Some(label) = old
                        && label.starts_with("$latent:")
                    {
                        labels.insert(label, e.label.clone());
                    }
                }
                if effects.tail.is_some() {
                    self.observe(&Effects {
                        instances: vec![],
                        tail: effects.tail.clone(),
                    });
                    self.check_abort_frame(env, row, span.clone());
                    if effects.tail != self.allowed.tail {
                        self.error(
                            "E0406",
                            "unresolved effect row cannot escape this call",
                            span.clone(),
                        );
                    }
                }
                vars.insert(row.clone(), Type::Row(resolved));
            } else if self.allowed.tail.as_ref() == Some(row) {
                self.observe(&Effects {
                    instances: vec![],
                    tail: Some(row.clone()),
                });
                self.check_abort_frame(env, row, span.clone());
            } else {
                self.error(
                    "E0406",
                    format!("cannot infer effect row '{row}'"),
                    span.clone(),
                );
            }
        }
        initialized.commit(self, env);
        let result = self
            .world
            .function_results
            .get(&f.name)
            .unwrap_or(&f.result);
        rename_capabilities(&substitute(result, &vars), &labels)
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The inputs mirror the call typing judgment"
    )]
    fn apply_args<'a>(
        &mut self,
        f: &Function,
        types: &[Type],
        args: &'a [Arg],
        receiver: Option<&'a Expr>,
        env: &mut Env,
        span: Span,
        vars: &mut BTreeMap<String, Type>,
    ) -> (Type, out_dest::Initialized<'a>) {
        let loan_base = self.loans.len();
        let mut fixed_rows = BTreeMap::new();
        let mut explicit = types.iter().peekable();
        for (index, g) in f.generics.iter().enumerate() {
            let Some(t) = explicit.next() else {
                break;
            };
            let t = if g.row {
                let mut row = match t {
                    Type::Row(e) => e.clone(),
                    Type::Named(n, args) if self.world.effects.contains_key(n) => Effects {
                        instances: vec![Effect {
                            label: None,
                            name: n.clone(),
                            args: args.clone(),
                        }],
                        tail: None,
                    },
                    _ => {
                        self.error(
                            "E0205",
                            "effect-row argument requires effects or a row variable",
                            span.clone(),
                        );
                        Effects::default()
                    }
                };
                // Effect and data names are resolved using the formal kind.
                // A sequence of effects belongs to this row until the next
                // explicitly typed formal parameter or row argument.
                while explicit.len() > f.generics.len() - index - 1 {
                    let Some(next) = explicit.peek() else {
                        break;
                    };
                    if let Type::Named(n, args) = next
                        && self.world.effects.contains_key(n)
                    {
                        row.instances.push(Effect {
                            label: None,
                            name: n.clone(),
                            args: args.clone(),
                        });
                        explicit.next();
                        continue;
                    }
                    break;
                }
                for e in &mut row.instances {
                    if let Some(bound) = self.resolve_effect(e) {
                        *e = bound;
                    }
                }
                fixed_rows.insert(g.name.clone(), row.clone());
                Type::Row(row)
            } else {
                t.clone()
            };
            self.valid_type(&t, &self.generics.clone(), span.clone());
            vars.insert(g.name.clone(), t);
        }
        if explicit.next().is_some() {
            self.error("E0205", "too many type arguments", span.clone());
        }
        let mut actuals = vec![];
        if let Some(e) = receiver {
            actuals.push((
                e,
                self.receiver_modes
                    .get(&(e.span.start, e.span.end))
                    .copied(),
            ));
        }
        actuals.extend(
            args.iter()
                .map(|a| (&a.expr, if a.explicit { Some(a.pass) } else { None })),
        );
        if actuals.len() != f.params.len() {
            self.error(
                "E0207",
                format!(
                    "'{}' expects {} arguments, found {}",
                    f.name,
                    f.params.len(),
                    actuals.len()
                ),
                span.clone(),
            );
        }
        let mut loans: Vec<(Place, Pass, Span)> = vec![];
        let mut pending_out = Vec::new();
        let mut pending_intervals = Vec::new();
        let mut constraints = vec![];
        self.seq_call_slices(
            &actuals
                .iter()
                .zip(&f.params)
                .map(|((e, _), p)| {
                    (
                        *e,
                        if self.world.contracts.out_param(&f.name, &p.name) {
                            Pass::Out
                        } else {
                            p.pass
                        },
                    )
                })
                .collect::<Vec<_>>(),
            env,
        );
        for (index, ((expr, explicit), param)) in actuals.into_iter().zip(&f.params).enumerate() {
            let out = self.world.contracts.out_param(&f.name, &param.name);
            if out != self.world.contracts.out_argument(&expr.span) {
                self.error(
                    out_dest::DESTINATION,
                    "out marker must match an out parameter",
                    expr.span.clone(),
                );
            }
            if param.pass == Pass::Escrow && explicit.is_none() {
                self.error(
                    "E0314",
                    "escrow argument needs an explicit 'escrow' marker",
                    expr.span.clone(),
                );
            }
            let pass = match param.pass {
                Pass::In => SugarPass::In,
                Pass::Inout if out => SugarPass::Out,
                Pass::Inout => SugarPass::Inout,
                Pass::Sink => SugarPass::Sink,
                Pass::Escrow => SugarPass::Inout,
                Pass::Out => SugarPass::Out,
            };
            if let Some(d) = self.sugar.access(&span, expr, pass) {
                self.diagnostics.push(d);
            }
            // Two-phase reservations (§4.3) allow a copied scalar to read an
            // inout place. An out place uses the same ABI but is write-only
            // and must be exclusive from the start of argument evaluation.
            if param.pass == Pass::Inout && !out {
                self.reserved_loans.insert((expr.span.start, expr.span.end));
            }
            if let Some(pass) = explicit
                && pass != param.pass
            {
                self.error(
                    "E0308",
                    format!(
                        "argument mode {pass:?} does not match {:?} parameter",
                        param.pass
                    ),
                    expr.span.clone(),
                );
            }
            let place = Place::from_expr(expr)
                .or_else(|| self.seq_view_place(expr))
                .or_else(|| self.boxed_element_place(expr, env, param));
            if let Some(arg) = index
                .checked_sub(usize::from(receiver.is_some()))
                .and_then(|i| args.get(i))
                .filter(|arg| !arg.projections.is_empty())
            {
                self.checked_argument_projections
                    .insert((expr.span.start, expr.span.end));
                let written: BTreeMap<_, _> = arg
                    .projections
                    .iter()
                    .map(|(path, pass)| (path, *pass))
                    .collect();
                if written.len() != arg.projections.len()
                    || written.len() != param.projections.len()
                    || param.projections.iter().enumerate().any(|(index, path)| {
                        written.get(path) != Some(&param.projection_pass(index))
                    })
                {
                    self.error(
                        "E0308",
                        "argument projection paths and modes must match the parameter",
                        expr.span.clone(),
                    );
                }
                if place.is_none() && param.pass != Pass::Inout {
                    self.error(
                        "E0300",
                        "projected argument requires a place",
                        expr.span.clone(),
                    );
                }
            }
            if out && (place.is_none() || explicit != Some(Pass::Inout)) {
                self.error(
                    OUT_ERROR,
                    "out argument requires an explicit 'out' place",
                    expr.span.clone(),
                );
            }
            if param.pass == Pass::Inout && place.is_none() {
                self.error(
                    "E0300",
                    "inout argument requires a place",
                    expr.span.clone(),
                );
            }
            if let Some(p) = &place {
                let paths = if param.projections.is_empty() {
                    vec![(p.clone(), param.pass)]
                } else {
                    param
                        .projections
                        .iter()
                        .enumerate()
                        .map(|(index, path)| {
                            let mut p = p.clone();
                            p.path.extend(path.clone());
                            (p, param.projection_pass(index))
                        })
                        .collect()
                };
                // A scalar passed to an `in` or by-value parameter is read
                // into a word before the call, so it may read the place of a
                // reserved `inout` argument loan (two-phase borrows, §4.3).
                // Copy aggregates may be lent by address and stay refused.
                let copied = !matches!(param.pass, Pass::Inout | Pass::Out)
                    && param.projections.is_empty()
                    && is_scalar_type(&self.peek_type(expr, env));
                for (p, pass) in paths {
                    for (old, mode, origin) in &loans {
                        let reserved = *mode == Pass::Inout
                            && copied
                            && self.reserved_loans.contains(&(origin.start, origin.end));
                        if p.overlaps(old) && !reserved && !(pass == Pass::In && *mode == Pass::In)
                        {
                            self.error("E0301",format!("overlapping arguments '{}' and '{}' violate alias XOR mutability",old.display(),p.display()),expr.span.clone());
                            self.related(
                                origin.clone(),
                                if origin == &expr.span {
                                    "overlapping projection of this argument introduced here"
                                } else {
                                    "earlier overlapping argument evaluated here"
                                },
                            );
                            if (pass == Pass::In || *mode == Pass::In)
                                && p.path.len() != old.path.len()
                                && !p.through_element()
                                && !old.through_element()
                            {
                                // A field of a lent receiver (§13): the
                                // shared borrow reaches every field.
                                let (whole, part) = if p.path.len() < old.path.len() {
                                    (p.display(), old.display())
                                } else {
                                    (old.display(), p.display())
                                };
                                if let Some(d) = self.diagnostics.last_mut() {
                                    d.help = Some(format!(
                                        "An 'in' borrow of '{whole}' reaches every field, including '{part}', so the callee could read it while it is written. Pass the fields the callee reads instead of '{whole}'."
                                    ));
                                }
                            } else {
                                self.help("Overlapping argument places are allowed only when both arguments use shared in passing.");
                            }
                        }
                    }
                    loans.push((p, pass, expr.span.clone()));
                }
            }
            let usage = if param.pass == Pass::Sink {
                Usage::Own
            } else {
                Usage::Borrow(param.pass)
            };
            let mut context_vars = vars.clone();
            for g in &f.generics {
                // An inferred row of the first child is a lower bound.
                // Leave the second child's row open until infer unions
                // the two. An explicit ceiling remains fixed.
                if g.row && !fixed_rows.contains_key(&g.name) && crate::atomics::pulse_pair(f) {
                    context_vars.remove(&g.name);
                }
                context_vars.entry(g.name.clone()).or_insert(Type::Infer);
            }
            let mut cap_labels = BTreeMap::new();
            for (i, e) in f.effects.instances.iter().enumerate() {
                let mut e = e.clone();
                e.args = e
                    .args
                    .iter()
                    .map(|t| substitute(t, &context_vars))
                    .collect();
                cap_labels.insert(
                    function_capability(&f.name, i),
                    self.resolve_effect(&e).and_then(|e| e.label),
                );
            }
            let target = rename_capabilities(
                &substitute(&bind_signature_capabilities(&param.ty, f), &context_vars),
                &cap_labels,
            );
            // A closure literal for a lent function parameter is a lent
            // closure (§4.2); any other argument must be a copy function
            // value or a lent function parameter passed on.
            let lending = param.pass == Pass::In
                && param.projections.is_empty()
                && matches!(&target, Type::Function { mode, .. } if *mode != Mode::Copy);
            let lent_closure = lending && matches!(expr.kind, ExprKind::Closure { .. });
            if lent_closure {
                self.lent_closures.insert(
                    (expr.span.start, expr.span.end),
                    crate::atomics::pulse_pair(f),
                );
            }
            let captures_base = self.lent_captures.len();
            let timer_scope = self.timer_scope.clone();
            if self.sugar.timer(f, expr, &span) {
                self.timer_scope = Some(span.clone());
            }
            let os_view = self
                .os_view_params
                .is_some_and(|sites| sites.contains(&(param.span.start, param.span.end)));
            let mut actual = if out && crate::seq::interval(expr).is_some() {
                pending_intervals.push(expr);
                let view = self.expr_expected(expr, env, Usage::Borrow(Pass::Inout), &target);
                if !crate::seq::elem(&view).is_some_and(|elem| self.mode(elem) == Mode::Copy) {
                    self.error(
                        OUT_ERROR,
                        "out cannot overwrite non-copy slice elements",
                        expr.span.clone(),
                    );
                }
                view
            } else if out && let Some(p) = &place {
                let actual =
                    self.check_place(p, env, Usage::Borrow(Pass::Inout), expr.span.clone(), true);
                self.types
                    .insert((expr.span.start, expr.span.end), actual.clone());
                if env.bindings.get(&p.root).is_some_and(|b| b.slot.is_some()) {
                    self.initializers.insert(contracts::site(&expr.span));
                    pending_out.push((p.clone(), expr.span.clone()));
                }
                actual
            } else if !param.projections.is_empty() {
                if let Some(p) = &place {
                    for (index, path) in param.projections.iter().enumerate() {
                        let mut q = p.clone();
                        q.path.extend(path.clone());
                        let pass = param.projection_pass(index);
                        let projected_usage = if pass == Pass::Sink {
                            Usage::Own
                        } else {
                            Usage::Borrow(pass)
                        };
                        self.place(&q, env, projected_usage, expr.span.clone());
                    }
                    self.peek_type(expr, env)
                } else {
                    self.expr_expected(expr, env, usage, &target)
                }
            } else {
                if param.pass == Pass::Inout {
                    self.expr(expr, env, usage)
                } else if os_view || crate::strings::is_str_type(&target) {
                    // A String argument is coerced to its view below.
                    self.expr(expr, env, usage)
                } else {
                    self.expr_expected(expr, env, usage, &target)
                }
            };
            self.timer_scope = timer_scope;
            if explicit.is_none() && (receiver.is_none() || index != 0) {
                let bound = place
                    .as_ref()
                    .is_some_and(|place| env.bindings.contains_key(&place.root));
                self.record_call_marker(expr, &span, param.pass, &actual, bound);
            }
            if lent_closure {
                self.lent_closures.remove(&(expr.span.start, expr.span.end));
                let captured = self.lent_captures.split_off(captures_base);
                let prior = loans.len();
                let joined = crate::atomics::pulse_pair(f);
                for (p, pass, origin) in captured {
                    for (old, mode, old_origin) in &loans[..prior] {
                        // Unreserved loans were checked when the closure
                        // borrowed the name; a reserved (two-phase) `inout`
                        // loan stays active for the whole call.
                        let reserved = *mode == Pass::Inout
                            && self
                                .reserved_loans
                                .contains(&(old_origin.start, old_origin.end));
                        if (reserved && p.overlaps(old))
                            || (joined
                                && (pass != Pass::In || *mode != Pass::In)
                                && p.child_overlap(old, env))
                        {
                            self.error(
                                "E0301",
                                format!(
                                    "lent closure borrows '{}', which overlaps the '{}' argument loan",
                                    p.display(),
                                    old.display()
                                ),
                                origin.clone(),
                            );
                            self.related(old_origin.clone(), "overlapping argument passed here");
                            self.help("A lent closure borrows the names it uses `in` for the whole call, so they cannot also be lent `inout` or moved by it.");
                        }
                    }
                    loans.push((p, pass, origin));
                }
                if let Type::Function { mode, .. } = &target
                    && let Type::Function { mode: m, .. } = &mut actual
                {
                    *m = *mode;
                }
            } else if lending
                && matches!(&actual, Type::Function { mode, .. } if *mode != Mode::Copy)
                && !matches!(&expr.kind, ExprKind::Name(n)
                    if env.bindings.get(n).is_some_and(|b| b.pass != Pass::Sink))
            {
                self.error(
                    "E0310",
                    "a function parameter that is not `copy` is lent: pass a closure literal, a `copy` function or a lent function parameter",
                    expr.span.clone(),
                );
            }
            // A lent closure owns nothing (§4.2): its mode is the
            // parameter's, so it is no linear temporary.
            if param.pass != Pass::Sink
                && place.is_none()
                && !lent_closure
                && self.mode(&actual) == Mode::Linear
            {
                self.error(
                    "E0302",
                    "bind a temporary linear value before borrowing it, then consume it explicitly",
                    expr.span.clone(),
                );
            }
            self.loans.truncate(loan_base);
            self.loans.extend(
                loans
                    .iter()
                    .filter(|(_, mode, _)| *mode != Pass::Sink)
                    .cloned(),
            );
            if matches!(param.pass, Pass::Inout | Pass::Out) {
                if let Some(place) = &place
                    && let Some(binding) = env.binding_mut(&place.root)
                {
                    binding.mutation = mutation_stamp();
                    binding.integer = None;
                    binding.nonzero = false;
                }
            } else {
                actual = instantiate_latent_effects(&actual, &target);
            }
            // A String passes to an `in` Str parameter as its whole view.
            if param.pass == Pass::In
                && crate::strings::is_str_type(&target)
                && crate::strings::is_string_type(&actual)
            {
                actual = target.clone();
            }
            if os_view && crate::strings::is_text(&actual) {
                self.view_args.insert(
                    (expr.span.start, expr.span.end),
                    script_ops::BorrowedView::Bytes,
                );
                actual = target.clone();
            }
            infer(&param.ty, &actual, &f.generics, vars);
            for (row, fixed) in &fixed_rows {
                if let Some(Type::Row(inferred)) = vars.get(row) {
                    let closed = Effects {
                        instances: fixed.instances.clone(),
                        tail: None,
                    };
                    if !effects_include(
                        &closed,
                        &Effects {
                            instances: inferred.instances.clone(),
                            tail: None,
                        },
                    ) || inferred.tail.is_some() && inferred.tail != fixed.tail
                    {
                        self.error(
                            "E0406",
                            "argument effects exceed the explicitly supplied effect row",
                            expr.span.clone(),
                        );
                    }
                }
                vars.insert(row.clone(), Type::Row(fixed.clone()));
            }
            constraints.push((expr, param, actual.clone()));
            let inferred = rename_capabilities(
                &substitute(&bind_signature_capabilities(&param.ty, f), vars),
                &cap_labels,
            );
            if matches!(param.pass, Pass::Inout | Pass::Out)
                && (bound_capabilities(&actual) != bound_capabilities(&inferred)
                    || !compatible(&actual, &inferred))
            {
                self.error(
                    "E0403",
                    "inout arguments must preserve the place's capability scope and value type",
                    expr.span.clone(),
                );
            }
            self.expect_type(&inferred, &actual, expr.span.clone());
            if let (
                Type::Function {
                    effects: expected, ..
                },
                Type::Function {
                    effects: actual, ..
                },
            ) = (&target, &actual)
                && expected.tail.is_none()
            {
                for e in &actual.instances {
                    if !expected
                        .instances
                        .iter()
                        .any(|x| x.name == e.name && (x.label.is_none() || x.label == e.label))
                    {
                        self.error(
                            "E0401",
                            "function argument has unpermitted effects",
                            expr.span.clone(),
                        );
                    }
                }
            }
        }
        self.loans.truncate(loan_base);
        let initialized = out_dest::Initialized {
            intervals: pending_intervals,
            places: pending_out,
        };
        // A unique argument may contain a suspended continuation. Resuming it
        // can change the caller places aliased by this frame's borrowed inputs.
        if constraints
            .iter()
            .any(|(_, _, ty)| self.mode(ty) != Mode::Copy)
        {
            env.invalidate_borrowed_facts();
        }
        for ty in vars.values_mut() {
            *ty = crate::numeric::default_type(ty);
        }
        for (expr, param, actual) in constraints {
            if let Some(post) = self
                .world
                .contracts
                .signatures
                .get(&f.name)
                .and_then(|s| s.post.get(&param.name))
                && let ExprKind::Name(n) = &expr.kind
                && let Some(binding) = env.binding_mut(n)
            {
                refinements::seed(binding, post);
            }
            let target = substitute(&param.ty, vars);
            let typed_target = bind_signature_capabilities(&target, f);
            let mut allowed_caps = bound_capabilities(&typed_target);
            // Region arguments of parameter types (`RegionBox[r, T]`) name the
            // callee's capabilities; they are instantiated like its row.
            let mut region_labels = BTreeMap::new();
            // Function-row binders are instantiated to the caller's evidence.
            for (index, effect) in f.effects.instances.iter().enumerate() {
                allowed_caps.remove(&function_capability(&f.name, index));
                let resolved = self.resolve_effect(effect).and_then(|e| e.label);
                if let Some(label) = &resolved {
                    allowed_caps.insert(label.clone());
                }
                region_labels.insert(function_capability(&f.name, index), resolved);
            }
            let target = rename_capabilities(&target, &region_labels);
            if !bound_capabilities(&actual).is_subset(&allowed_caps) {
                self.error("E0403","this parameter would erase a captured lexical capability; preserve it with an effect row or generic value type",expr.span.clone());
            }
            self.expect_type(&target, &actual, expr.span.clone());
            self.constrain_literals(expr, &target);
        }
        self.calls.insert((span.start, span.end), vars.clone());
        self.generic_bounds(&f.generics, vars, span);
        (substitute(&f.result, vars), initialized)
    }
    fn check_receiver_mode(&mut self, base: &Expr, expected: Pass) {
        if let Some(&pass) = self.receiver_modes.get(&(base.span.start, base.span.end))
            && pass != expected
        {
            self.error(
                "E0308",
                format!("receiver mode {pass:?} does not match {expected:?} parameter"),
                base.span.clone(),
            );
        }
    }
    fn constrain_literals(&mut self, e: &Expr, target: &Type) {
        let key = (e.span.start, e.span.end);
        if let Some(actual) = self.types.get(&key).cloned() {
            if matches!(actual, Type::IntLiteral(_))
                && crate::numeric::IntegerKind::from_type(target).is_some()
            {
                self.types.insert(key, target.clone());
            } else if matches!(actual, Type::Named(..) | Type::Tuple(..))
                && compatible(target, &actual)
            {
                self.types.insert(key, refine_annotation(target, &actual));
            }
        }
        match &e.kind {
            ExprKind::Tuple(es) => {
                if let Type::Tuple(ts) = target {
                    for (e, t) in es.iter().zip(ts) {
                        self.constrain_literals(e, t);
                    }
                }
            }
            ExprKind::Struct { name, fields } => {
                if let Some((a, v)) = self.world.constructor(name) {
                    let vars = if let Type::Named(_, ts) = target {
                        a.generics
                            .iter()
                            .zip(ts)
                            .map(|(g, t)| (g.name.clone(), t.clone()))
                            .collect()
                    } else {
                        BTreeMap::new()
                    };
                    for (n, e) in fields {
                        if let Some(f) = v.fields.iter().find(|f| &f.name == n) {
                            self.constrain_literals(e, &substitute(&f.ty, &vars));
                        }
                    }
                }
            }
            ExprKind::Call { callee, args, .. } => {
                if let ExprKind::Name(n) = &callee.kind {
                    if crate::fip::active(self.world)
                        && matches!(
                            n.as_str(),
                            crate::fip::BOX_NEW | crate::fip::BOX_NEW_IN_CALLER
                        )
                        && let Type::Named(_, ts) = target
                        && let (Some(arg), Some(inner_t)) = (args.first(), ts.first())
                    {
                        self.constrain_literals(&arg.expr, inner_t);
                    } else if let Some((a, v)) = self.world.constructor(n) {
                        let vars = if let Type::Named(_, ts) = target {
                            a.generics
                                .iter()
                                .zip(ts)
                                .map(|(g, t)| (g.name.clone(), t.clone()))
                                .collect()
                        } else {
                            BTreeMap::new()
                        };
                        for (a, f) in args.iter().zip(&v.fields) {
                            self.constrain_literals(&a.expr, &substitute(&f.ty, &vars));
                        }
                    }
                }
            }
            ExprKind::Block { tail: Some(t), .. } => self.constrain_literals(t, target),
            ExprKind::If {
                then, otherwise, ..
            } => {
                self.constrain_literals(then, target);
                if let Some(e) = otherwise {
                    self.constrain_literals(e, target);
                }
            }
            ExprKind::Match { arms, .. } => {
                for (_, e) in arms {
                    self.constrain_literals(e, target);
                }
            }
            _ => {}
        }
    }
    fn peek_type(&self, e: &Expr, env: &Env) -> Type {
        if let ExprKind::Literal(l @ Literal::ByteString(_)) = &e.kind {
            literal_type(l)
        } else if let Some(p) = Place::from_expr(e) {
            env.bindings
                .get(&p.root)
                .and_then(|b| self.world.field(&b.ty, &p.path))
                .unwrap_or(Type::Infer)
        } else {
            self.types
                .get(&(e.span.start, e.span.end))
                .cloned()
                .unwrap_or(Type::Infer)
        }
    }
    fn active_effect(&self, effect: &Effect) -> Option<Effect> {
        let request = required_label(&effect.label);
        let label = request
            .as_ref()
            .map(|l| self.cap_aliases.get(l).unwrap_or(l));
        let mut candidates =
            self.caps.iter().rev().filter(|e| {
                e.name == effect.name && (label.is_none() || e.label.as_ref() == label)
            });
        // Typed instance selection: an unlabeled request with concrete
        // arguments prefers the innermost capability with exactly those
        // arguments. Every backend mirrors this with the same instance key.
        if label.is_none()
            && let Some(key) = crate::numeric::instance_key(&effect.name, &effect.args)
            && let Some(cap) = candidates
                .clone()
                .find(|c| crate::numeric::instance_key(&c.name, &c.args).as_ref() == Some(&key))
        {
            return Some(cap.clone());
        }
        candidates.next().cloned()
    }
    fn resolve_effect(&self, effect: &Effect) -> Option<Effect> {
        if let Some(cap) = self.active_effect(effect) {
            return Some(cap);
        }
        let label = required_label(&effect.label);
        if label.as_ref().is_some_and(|l| l.starts_with('$')) {
            return None;
        }
        if let Some((infer, _, _, prefix)) = self.effect_inference.last() {
            let allowed = self.allowed.instances.iter().any(|e| {
                e.name == effect.name
                    && required_label(&e.label) == label
                    && e.args.len() == effect.args.len()
                    && e.args
                        .iter()
                        .zip(&effect.args)
                        .all(|(a, b)| compatible(a, b))
            });
            if *infer || allowed {
                let mut e = effect.clone();
                e.label = label;
                e.label = Some(latent_capability(prefix, &e));
                return Some(e);
            }
        }
        None
    }
    fn observe(&mut self, row: &Effects) {
        let depth = self.effect_inference.len();
        if let Some((boundary, observed)) = self.observations.last_mut()
            && *boundary == depth
        {
            union_effects(observed, row);
        }
    }
    fn start_observing(&mut self) {
        self.observations
            .push((self.effect_inference.len(), Effects::default()));
    }
    fn finish_observing(&mut self) -> Effects {
        self.observations.pop().unwrap().1
    }
    fn require_effect(&mut self, effect: &Effect, env: &Env, span: Span) {
        self.require_call_effect(effect, env, span, false);
    }
    fn require_call_effect(&mut self, effect: &Effect, env: &Env, span: Span, delegated: bool) {
        if fission::is_grade(effect) {
            self.require_grade(effect, env, span);
            return;
        }
        if self.dead == 0
            && !delegated
            && let Some(d) = self.sugar.effect(&span, effect, self.timer_scope.as_ref())
        {
            self.diagnostics.push(d);
        }
        // Built-in capability effects constrain callees, not callers: they are
        // never requested from the caller's row (see `capability_effects`).
        if self.dead != 0 || crate::capability_effects::is_capability_effect(&effect.name) {
            return;
        }
        let resolved = self.resolve_effect(effect);
        self.observe(&Effects {
            instances: vec![resolved.clone().unwrap_or_else(|| effect.clone())],
            tail: None,
        });
        let cap_index = self.caps.iter().rposition(|c| Some(c) == resolved.as_ref());
        let infer = self
            .effect_inference
            .last()
            .is_some_and(|(infer, _, _, _)| *infer);
        if let Some((_, boundary, observed, _)) = self.effect_inference.last_mut()
            && cap_index.is_none_or(|i| i < *boundary)
        {
            let effect = resolved.clone().unwrap_or_else(|| effect.clone());
            if !observed.instances.contains(&effect) {
                observed.instances.push(effect);
            }
        }
        if let Some(cap) = &resolved
            && (cap.args.len() != effect.args.len()
                || cap.args.iter().zip(&effect.args).any(|(a, b)| {
                    !compatible(a, b) || bound_capabilities(a) != bound_capabilities(b)
                }))
        {
            self.error(
                "E0400",
                format!(
                    "effect '{}' type arguments do not match its lexical capability",
                    effect.name
                ),
                span.clone(),
            );
        }
        if !infer
            && resolved.is_none()
            && !self.allowed.instances.iter().any(|e| {
                e.name == effect.name
                    && e.label == effect.label
                    && e.args.len() == effect.args.len()
                    && e.args
                        .iter()
                        .zip(&effect.args)
                        .all(|(a, b)| compatible(a, b))
            })
        {
            self.error("E0401",format!("unhandled effect '{}'{}; add it to the effect row or install a lexical handler",effect.name,effect.label.as_ref().map(|l|format!(" at '{l}'")).unwrap_or_default()),span.clone());
        }
        if self
            .world
            .effects
            .get(&effect.name)
            .is_some_and(|decl| !decl.linear)
        {
            self.check_abort_frame_for(env, &effect.name, span, cap_index);
        }
    }
    fn check_abort_frame(&mut self, env: &Env, effect: &str, span: Span) {
        if self.dead == 0
            && let Some(d) = self.sugar.open_row(&span, effect)
        {
            self.diagnostics.push(d);
        }
        self.check_abort_frame_for(env, effect, span, None);
    }
    fn check_abort_frame_for(
        &mut self,
        env: &Env,
        effect: &str,
        span: Span,
        target: Option<usize>,
    ) {
        let catcher = target.and_then(|t| self.handler_frames.iter().rposition(|h| h.cap == t));
        self.out_unwind(env, &span, catcher);
        for (index, depth, state, origin) in self.state_guards.clone() {
            if depth == self.effect_inference.len() && target.is_none_or(|target| index > target) {
                self.error(
                    "E0402",
                    format!("abortable effect '{effect}' may discard linear handler state {state}"),
                    span.clone(),
                );
                self.related(origin, "linear handler state initializer");
                self.help("An abortable checkpoint may discard the suspended continuation and its owned linear state.");
            }
        }
        // Keep-writes (manuscript §4.3, `PostCall_abort`): an abortable effect
        // may cross a stationary `inout` loan or parameter. The borrowed place
        // stays in the caller and holds the last value written before the
        // abort. A sibling argument that aborts before the callee is entered
        // (`f(inout x, g()?)`) has written nothing yet. What stays rejected is
        // a borrowed place with an open move-out hole. Non-stationary
        // parameters also need a normal return to establish the new type.
        let torn = self
            .loans
            .iter()
            .filter(|(place, mode, _)| {
                *mode == Pass::Inout
                    && env.bindings.get(&place.root).is_some_and(|b| {
                        b.moved
                            .iter()
                            .any(|m| m.starts_with(&place.path) || place.path.starts_with(m))
                    })
            })
            .take(8)
            .map(|(_, _, origin)| origin.clone())
            .collect::<Vec<_>>();
        if !torn.is_empty() {
            self.error(
                "E0402",
                "abortable effect crosses an inout argument loan with a moved-out part",
                span.clone(),
            );
            for origin in torn {
                self.related(origin, "inout argument access requested here");
            }
            self.help("Reinitialize the moved part before an abortable checkpoint: an abort keeps the borrowed place, so it must be whole.");
        }
        // An abort caught by a lexical handler in this frame does not unwind
        // bindings declared outside that handler: control continues after
        // the `handle` expression with them still in scope. The handler
        // checks afterwards that the body did not consume them.
        if catcher.is_none()
            && let Some(sig) = self.world.contracts.signatures.get(&self.current)
            && let Some(name) = sig.transitions.first()
        {
            self.error(
                "E0402",
                format!(
                    "abortable effect '{effect}' crosses non-stationary inout parameter '{name}'"
                ),
                span.clone(),
            );
        }
        let mut slice = Vec::new();
        for (n, b) in env.bindings.iter() {
            if b.slot.is_some() {
                continue;
            }
            // An abort skips the drop of an affine `.vsys` handle with a
            // drop import (§16.3), so such a handle is kept off abortable
            // checkpoints as a linear value is.
            let droppable = b.pass == Pass::Sink
                && !b.moved.iter().any(Vec::is_empty)
                && self.droppable_remaining(&b.ty, &mut vec![], &b.moved);
            if b.pass == Pass::Sink
                && (self.mode(&b.ty) == Mode::Linear || droppable)
                && !b.moved.iter().any(Vec::is_empty)
                && let Some(frame) = catcher
                && self.handler_frames[frame].outer.get(n) == Some(&b.span)
            {
                self.handler_frames[frame]
                    .kept
                    .entry(n.clone())
                    .or_insert_with(|| span.clone());
                continue;
            }
            if b.pass == Pass::Sink
                && self.mode(&b.ty) == Mode::Linear
                && !b.moved.iter().any(Vec::is_empty)
            {
                if let Some(step) = self.reap_step(n, b, env, &span) {
                    if let Some(frame) = catcher
                        && step.escrow.iter().any(|loan| {
                            let root = &loan.place.root;
                            env.bindings.get(root).is_some_and(|binding| {
                                self.handler_frames[frame].outer.get(root) == Some(&binding.span)
                            })
                        })
                    {
                        self.error("E0301", "detaching this loan would expose a quarantined place outside the handler", span.clone());
                    }
                    slice.push(step);
                    continue;
                }
                if catcher.is_some_and(|index| self.handler_frames[index].fission) {
                    self.error("E0301", format!("cannot form the reaper slice for '{effect}': '{n}' has no applicable reap clause"), span.clone());
                } else {
                    self.error("E0402",format!("potentially abortable effect '{effect}' may discard live linear value '{n}'"),span.clone());
                }
                self.related(b.span.clone(), "live linear binding introduced here");
                self.help("An abortable checkpoint may discard a continuation that still owns this linear binding.");
            }
            if droppable && self.mode(&b.ty) != Mode::Linear {
                self.error("E0402",format!("potentially abortable effect '{effect}' may skip the drop import of live handle '{n}'"),span.clone());
                self.related(b.span.clone(), "live handle binding introduced here");
                self.help("A handle whose type declares a drop import is released when it is dropped; an abort would skip that call. Finalize or move the handle before the checkpoint, or catch the abort in this function.");
            }
            if b.pass == Pass::Inout && !b.moved.is_empty() {
                self.error("E0402",format!("potentially abortable effect '{effect}' crosses inout parameter '{n}' while part of it is moved out"),span.clone());
                self.related(b.span.clone(), "inout parameter declared here");
                self.help(
                    "An abort keeps the caller's place (keep-writes), so every inout parameter must be whole at an abortable checkpoint.",
                );
            }
        }
        if !slice.is_empty() {
            self.mark_fission(effect, catcher);
            self.finish_reap_slice(slice, span);
        }
    }
    fn merge(&mut self, env: &mut Env, branches: BranchJoin<'_>, span: Span) {
        let before = env.bindings.clone();
        for (n, binding) in before.iter() {
            let (left, right) = match branches {
                BranchJoin::If { then, otherwise } => {
                    (then.bindings.get(n), otherwise.bindings.get(n))
                }
                BranchJoin::ShortCircuit { skipped } => (skipped.bindings.get(n), Some(binding)),
                BranchJoin::AnotherExit { exit } => (Some(binding), exit.bindings.get(n)),
            };
            if let (Some(x), Some(y)) = (left, right) {
                // A shared, unmoved binding retains all its facts except that a
                // join materializes the hull of its bounds under its current stamp.
                if Rc::ptr_eq(binding, x)
                    && Rc::ptr_eq(binding, y)
                    && binding.moved.is_empty()
                    && binding.move_causes.is_empty()
                {
                    let range = Self::binding_bounds(binding).map(|(lo, hi)| IntRange {
                        lo,
                        hi,
                        at: binding.mutation,
                        looped: Self::loop_range(binding),
                    });
                    if range != binding.range {
                        env.binding_mut(n).expect("existing binding").range = range;
                    }
                    continue;
                }
                if x.moved != y.moved && self.mode(&binding.ty) == Mode::Linear {
                    self.error(
                        "E0309",
                        format!("linear value '{n}' is consumed on only some control-flow paths"),
                        span.clone(),
                    );
                    self.related(binding.span.clone(), "linear binding introduced here");
                    for branch in [x, y] {
                        if branch.span == binding.span {
                            for cause in &branch.move_causes {
                                // Incoming history is shared by both branches;
                                // it is not a branch-specific transfer witness.
                                if !binding.move_causes.iter().any(|before| {
                                    before.path == cause.path && before.span == cause.span
                                }) {
                                    self.related(
                                        cause.span.clone(),
                                        "ownership-taking use on one control-flow path",
                                    );
                                }
                            }
                        }
                    }
                    self.help(
                        "Returning control-flow paths must agree on linear ownership state; borrowed parameters do not transfer ownership.",
                    );
                }
                let mut moved: Vec<_> = x.moved.iter().chain(&y.moved).cloned().collect();
                moved.sort();
                moved.dedup();
                let mut move_causes = Vec::new();
                for branch in [x, y] {
                    if branch.span == binding.span {
                        for cause in &branch.move_causes {
                            remember_move(&mut move_causes, &cause.path, cause.span.clone());
                        }
                    }
                }
                let mutation = if x.span == y.span && x.mutation == y.mutation {
                    x.mutation
                } else {
                    mutation_stamp()
                };
                // Each branch's bounds hold where it ends, so their hull
                // holds after the join, under the joined identity.
                let looped = Self::loop_range(x) && Self::loop_range(y);
                let range = (x.span == y.span)
                    .then(|| Self::binding_bounds(x).zip(Self::binding_bounds(y)))
                    .flatten()
                    .map(|((a, b), (c, d))| IntRange {
                        lo: a.min(c),
                        hi: b.max(d),
                        at: mutation,
                        looped,
                    });
                let integer = x.integer.filter(|n| Some(*n) == y.integer).or_else(|| {
                    // The destination of an if join is still the incoming
                    // environment. Pure branch refinements may disagree even
                    // though both paths kept the same actual integer value.
                    if matches!(branches, BranchJoin::If { .. })
                        && x.span == binding.span
                        && y.span == binding.span
                        && x.mutation == binding.mutation
                        && y.mutation == binding.mutation
                    {
                        binding.integer
                    } else {
                        None
                    }
                });
                let nonzero = x.nonzero && y.nonzero;
                let slot = match (&x.slot, &y.slot) {
                    (Some(left), Some(right)) => match left.join(right) {
                        Some(joined) => Some(Box::new(joined)),
                        None => {
                            self.error(OUT_ERROR, format!("inconsistent initialization of linear destination '{n}' across branches"), span.clone());
                            binding.slot.clone()
                        }
                    },
                    (None, None) => None,
                    _ => {
                        self.error(OUT_ERROR, format!("inconsistent initialization of local destination '{n}' across branches"), span.clone());
                        binding.slot.clone()
                    }
                };
                if binding.moved == moved
                    && binding.slot == slot
                    && binding.move_causes == move_causes
                    && binding.mutation == mutation
                    && binding.range == range
                    && binding.integer == integer
                    && binding.nonzero == nonzero
                {
                    continue;
                }
                let binding = env.binding_mut(n).expect("existing binding");
                binding.slot = slot;
                binding.moved = moved;
                binding.move_causes = move_causes;
                binding.mutation = mutation;
                binding.range = range;
                binding.integer = integer;
                binding.nonzero = nonzero;
            } else {
                // A missing branch binding cannot certify an unchanged value.
                env.binding_mut(n).expect("existing binding").mutation = mutation_stamp();
            }
        }
    }
    fn primitive_failure(&mut self, env: &Env, span: Span) {
        if self.dead != 0 {
            return;
        }
        self.partial_ops.insert((span.start, span.end));
        self.require_effect(
            &Effect {
                label: None,
                name: "Fail".into(),
                args: vec![Type::named("RuntimeError")],
            },
            env,
            span,
        );
    }
    /// Record a checked operation that may raise Fail[ArithOverflow].
    fn overflow_failure(&mut self, env: &Env, span: Span) {
        if self.dead != 0 {
            return;
        }
        self.overflow_ops.insert((span.start, span.end));
        self.require_effect(
            &Effect {
                label: None,
                name: "Fail".into(),
                args: vec![Type::named(crate::numeric::OVERFLOW_TYPE)],
            },
            env,
            span,
        );
    }
    /// Constant facts which prove a checked operation cannot overflow. A
    /// known divisor other than -1 (or dividend other than MIN) also proves
    /// signed division in range; zero divisors are RuntimeError's concern.
    fn in_range(
        &self,
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: Option<i128>,
        b: Option<i128>,
    ) -> bool {
        match (a, b) {
            (Some(a), Some(b)) => {
                integer_widths_rules::fact_checked(kind, op, a, b)
                    != Err(crate::numeric::ArithFailure::Overflow)
            }
            _ if op == "/" => b.is_some_and(|b| b != -1) || a.is_some_and(|a| a != kind.min()),
            _ => false,
        }
    }
    /// Bounds which prove `+`, `-` or `*` in range: every corner of the
    /// operands' bounds fits the kind, such as `i + 1` for a `for i in 0..n`
    /// index with a constant `n` (#1091). The caller restricts this rule to
    /// loop indices and functions with checked refinement contracts, which
    /// are outside the Lean reference fragment of tests/lockstep.rs.
    fn bounds_in_range(
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: Option<(i128, i128)>,
        b: Option<(i128, i128)>,
    ) -> bool {
        let (Some((alo, ahi)), Some((blo, bhi))) = (a, b) else {
            return false;
        };
        let f = match op {
            "+" => i128::checked_add,
            "-" => i128::checked_sub,
            "*" => i128::checked_mul,
            _ => return false,
        };
        [(alo, blo), (alo, bhi), (ahi, blo), (ahi, bhi)]
            .into_iter()
            .all(|(x, y)| f(x, y).is_some_and(|v| v >= kind.min() && v <= kind.max()))
    }
    /// Typecheck `wrapping_add`, `wrapping_sub` or `wrapping_mul`: two
    /// by-value operands of one integer kind, with contextual literal typing.
    fn wrapping_call(
        &mut self,
        name: &str,
        types: &[Type],
        args: &[Arg],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        if !types.is_empty() {
            self.error(
                "E0207",
                format!("'{name}' does not take type arguments"),
                span.clone(),
            );
        }
        if args.len() != 2 {
            self.error(
                "E0207",
                format!("'{name}' expects 2 arguments, found {}", args.len()),
                span.clone(),
            );
        }
        for a in args {
            if a.pass != Pass::In {
                self.error(
                    "E0308",
                    format!("'{name}' takes its operands by value"),
                    a.expr.span.clone(),
                );
            }
        }
        self.total_integer_operands(name, args.iter().map(|arg| &arg.expr), env, span, expected)
    }

    fn total_integer_operands<'a>(
        &mut self,
        spelling: &str,
        operands: impl Iterator<Item = &'a Expr> + Clone,
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        let goal = if crate::numeric::IntegerKind::from_type(expected).is_some()
            && !matches!(expected, Type::IntLiteral(_))
        {
            expected.clone()
        } else {
            Type::Infer
        };
        let mut common = goal.clone();
        let mut actual = vec![];
        for operand in operands.clone() {
            let goal = if matches!(common, Type::IntLiteral(_)) {
                Type::Infer
            } else {
                common.clone()
            };
            let t = self.expr_expected(operand, env, Usage::Own, &goal);
            if matches!(common, Type::Infer | Type::IntLiteral(_)) {
                common = match (&common, &t) {
                    (Type::IntLiteral(x), Type::IntLiteral(y)) => Type::IntLiteral((*x).max(*y)),
                    _ => t.clone(),
                };
            }
            actual.push(t);
        }
        let common = crate::numeric::default_type(&common);
        if crate::numeric::IntegerKind::from_type(&common).is_none() {
            self.error(
                "E0200",
                format!("'{spelling}' requires integer operands of one kind, found {common}"),
                span.clone(),
            );
            return Type::Infer;
        }
        for (operand, ty) in operands.zip(&actual) {
            self.expect_type(&common, ty, operand.span.clone());
            if matches!(ty, Type::IntLiteral(_)) {
                self.types
                    .insert((operand.span.start, operand.span.end), common.clone());
            }
        }
        common
    }
    fn nonzero(&self, e: &Expr, env: &Env) -> bool {
        self.integer_fact(e, env).is_some_and(|n| n != 0)
            || matches!(&e.kind, ExprKind::Name(n) if env.bindings.get(n).is_some_and(|b| b.nonzero))
            || self
                .integer_bounds(e, env)
                .is_some_and(|(lo, hi)| lo > 0 || hi < 0)
    }
    /// The exact value of a pure integer expression, under checked semantics:
    /// an operation that would overflow or fail has no fact.
    fn integer_fact(&self, e: &Expr, env: &Env) -> Option<i128> {
        let kind = |e: &Expr| {
            self.types
                .get(&(e.span.start, e.span.end))
                .and_then(crate::numeric::IntegerKind::from_type)
        };
        let n = match &e.kind {
            ExprKind::Literal(Literal::Int(n)) => *n,
            ExprKind::Name(n) => env.bindings.get(n)?.integer?,
            ExprKind::Unary(op, v) if op == "-" => {
                let k = kind(v).or_else(|| kind(e))?;
                integer_widths_rules::fact_neg(k, self.integer_fact(v, env)?)?
            }
            ExprKind::Binary(op, a, b) => {
                let k = kind(a).or_else(|| kind(e))?;
                let (a, b) = (self.integer_fact(a, env)?, self.integer_fact(b, env)?);
                if let Some(op) = crate::numeric::wrapping_operator(op)
                    .and_then(crate::numeric::wrapping_intrinsic)
                {
                    k.wrapping(op, a, b)
                } else if let Some(base) = crate::numeric::saturating_operator(op) {
                    k.saturating(base, a, b)?
                } else if crate::numeric::wrapping_shift(op).is_some() {
                    k.shift(op, a, b).ok()?
                } else {
                    integer_widths_rules::fact_checked(k, op, a, b).ok()?
                }
            }
            ExprKind::Call { callee, args, .. } => {
                let ExprKind::Name(name) = &callee.kind else {
                    return None;
                };
                // A module constant whose initializer is an integer literal
                // (manuscript §2.2) has that value.
                if args.is_empty()
                    && crate::arrays::is_const_function(name)
                    && !env.bindings.contains_key(name)
                {
                    let mut body = self.world.functions.get(name)?.body.as_ref()?;
                    while let ExprKind::Block {
                        statements,
                        tail: Some(tail),
                    } = &body.kind
                        && statements.is_empty()
                    {
                        body = tail;
                    }
                    return match body.kind {
                        ExprKind::Literal(Literal::Int(n)) => Some(n),
                        _ => None,
                    };
                }
                let op = crate::numeric::wrapping_intrinsic(name)?;
                if env.bindings.contains_key(name) || args.len() != 2 {
                    return None;
                }
                let (a, b) = (
                    self.integer_fact(&args[0].expr, env)?,
                    self.integer_fact(&args[1].expr, env)?,
                );
                kind(e)?.wrapping(op, a, b)
            }
            _ => return None,
        };
        match kind(e) {
            Some(k) if !integer_widths_rules::fact_fits(k, n) => None,
            _ => Some(n),
        }
    }
    fn refine_condition(&self, e: &Expr, env: &mut Env, truth: bool) {
        self.refine_bounds(e, env, truth);
        if let ExprKind::Binary(op, a, b) = &e.kind {
            let n = match (&a.kind, &b.kind) {
                (ExprKind::Name(n), ExprKind::Literal(Literal::Int(0)))
                | (ExprKind::Literal(Literal::Int(0)), ExprKind::Name(n)) => n,
                _ => return,
            };
            if let Some(binding) = env.binding_mut(n) {
                match (op.as_str(), truth) {
                    ("!=", true) | ("==", false) => binding.nonzero = true,
                    ("==", true) | ("!=", false) => {
                        binding.integer = Some(0);
                        binding.nonzero = false;
                    }
                    _ => (),
                }
            }
        }
    }
    /// Narrow the bounds of the integer names a branch condition compares,
    /// on the side where the condition is `truth`. Only a condition built
    /// from comparisons of pure operands, `&&`, `||` and `!` refines: no part
    /// of it can write a name another part read.
    fn refine_bounds(&self, e: &Expr, env: &mut Env, truth: bool) {
        if Self::pure_condition(e) {
            self.refine_pure(e, env, truth);
        }
    }
    fn pure_condition(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Literal(Literal::Bool(_)) => true,
            ExprKind::Unary(op, v) if op == "!" => Self::pure_condition(v),
            ExprKind::Binary(op, a, b) if matches!(op.as_str(), "&&" | "||") => {
                Self::pure_condition(a) && Self::pure_condition(b)
            }
            ExprKind::Binary(op, a, b) if crate::strings::is_comparison(op) => {
                Self::pure_integer(a) && Self::pure_integer(b)
            }
            _ => false,
        }
    }
    /// An integer expression that cannot write a name.
    fn pure_integer(e: &Expr) -> bool {
        match &e.kind {
            ExprKind::Literal(Literal::Int(_)) | ExprKind::Name(_) => true,
            ExprKind::Unary(op, v) if matches!(op.as_str(), "-" | "~") => Self::pure_integer(v),
            ExprKind::Binary(_, a, b) => Self::pure_integer(a) && Self::pure_integer(b),
            _ => false,
        }
    }
    fn refine_pure(&self, e: &Expr, env: &mut Env, truth: bool) {
        let ExprKind::Binary(op, a, b) = &e.kind else {
            if let ExprKind::Unary(op, v) = &e.kind
                && op == "!"
            {
                self.refine_pure(v, env, !truth);
            }
            return;
        };
        match (op.as_str(), truth) {
            ("&&", true) | ("||", false) => {
                self.refine_pure(a, env, truth);
                self.refine_pure(b, env, truth);
                return;
            }
            ("&&" | "||", _) => return,
            _ => (),
        }
        // `a op b` holds; normalize to `name op' bound`.
        let op = if truth {
            op.as_str()
        } else {
            match op.as_str() {
                "<" => ">=",
                "<=" => ">",
                ">" => "<=",
                ">=" => "<",
                "==" => "!=",
                "!=" => "==",
                _ => return,
            }
        };
        env.refine_cuts(a, op, b);
        let flipped = match op {
            "<" => ">",
            "<=" => ">=",
            ">" => "<",
            ">=" => "<=",
            other => other,
        };
        let (left, right) = (self.integer_bounds(a, env), self.integer_bounds(b, env));
        for (name, op, other) in [(a, op, right), (b, flipped, left)] {
            let (ExprKind::Name(n), Some((olo, ohi))) = (&name.kind, other) else {
                continue;
            };
            let Some((mut lo, mut hi)) = self.integer_bounds(name, env) else {
                continue;
            };
            match op {
                "<" => hi = hi.min(ohi.saturating_sub(1)),
                "<=" => hi = hi.min(ohi),
                ">" => lo = lo.max(olo.saturating_add(1)),
                ">=" => lo = lo.max(olo),
                "==" => (lo, hi) = (lo.max(olo), hi.min(ohi)),
                "!=" if olo == ohi => {
                    if lo == olo {
                        lo = lo.saturating_add(1);
                    }
                    if hi == olo {
                        hi = hi.saturating_sub(1);
                    }
                }
                _ => continue,
            }
            if let Some(binding) = env.binding_mut(n) {
                let looped = Self::loop_range(binding);
                binding.range = Some(IntRange {
                    lo,
                    hi,
                    at: binding.mutation,
                    looped,
                });
            }
        }
    }
    /// The bounds a binding's range and kind give it, while the range is
    /// current.
    /// Whether `b` holds a `for` loop index's current range.
    fn loop_range(b: &Binding) -> bool {
        b.range
            .as_ref()
            .is_some_and(|r| r.looped && r.at == b.mutation)
    }
    /// Whether `e` names a `for` loop index in its range.
    fn loop_index(e: &Expr, env: &Env) -> bool {
        matches!(&e.kind, ExprKind::Name(n) if env.bindings.get(n).is_some_and(|b| Self::loop_range(b)))
    }
    fn binding_bounds(b: &Binding) -> Option<(i128, i128)> {
        let (mut lo, mut hi) = match &b.ty {
            Type::IntLiteral(_) => (i128::MIN, i128::MAX),
            t => {
                let k = crate::numeric::IntegerKind::from_type(t)?;
                // `u128` values pass the exact domain's `i128::MAX`: no
                // bounds (SH2 lane 2, #1174).
                if k == crate::numeric::IntegerKind::U128 {
                    return None;
                }
                (k.min(), k.max())
            }
        };
        if let Some(r) = b.range.as_ref().filter(|r| r.at == b.mutation) {
            lo = lo.max(r.lo);
            hi = hi.min(r.hi);
        }
        Some((lo, hi))
    }
    /// Inclusive bounds of an integer expression: its exact fact, a name's
    /// kind and current range, `x & m` with `m >= 0` in `0..=m`, a
    /// nonnegative `x % m` with `m > 0` in `0..m`, and a call's result range.
    fn integer_bounds(&self, e: &Expr, env: &Env) -> Option<(i128, i128)> {
        if let Some(n) = self.integer_fact(e, env) {
            // A `u128` fact above `i128::MAX` is a bit pattern, not a bound.
            return (n >= 0 || !self.u128_expr(e, env)).then_some((n, n));
        }
        match &e.kind {
            ExprKind::Name(n) => Self::binding_bounds(env.bindings.get(n)?),
            ExprKind::Binary(op, a, b) if op == "&" && Self::pure_integer(e) => {
                let mask = |x: &Expr| {
                    self.integer_bounds(x, env)
                        .filter(|(lo, _)| *lo >= 0)
                        .map(|(_, hi)| hi)
                };
                let m = match (mask(a), mask(b)) {
                    (Some(x), Some(y)) => x.min(y),
                    (x, y) => x.or(y)?,
                };
                Some((0, m))
            }
            ExprKind::Binary(op, a, b) if op == "%" && Self::pure_integer(e) => {
                let (alo, ahi) = self.integer_bounds(a, env)?;
                let (blo, bhi) = self.integer_bounds(b, env)?;
                (alo >= 0 && blo > 0).then(|| (0, ahi.min(bhi - 1)))
            }
            // A call of a function whose returns are bounded ([`call_facts`]).
            ExprKind::Call { callee, .. } => match &callee.kind {
                ExprKind::Name(n) if !env.bindings.contains_key(n) => self.call_range(n)?,
                _ => None,
            },
            _ => None,
        }
    }
    /// Bounds which prove a signed quotient in range: a divisor that cannot
    /// be -1 or a dividend that cannot be the kind's minimum.
    fn quotient_in_range(
        op: &str,
        kind: crate::numeric::IntegerKind,
        a: Option<(i128, i128)>,
        b: Option<(i128, i128)>,
    ) -> bool {
        op == "/"
            && (b.is_some_and(|(lo, hi)| lo > -1 || hi < -1)
                || a.is_some_and(|(lo, _)| lo > kind.min()))
    }
    /// `Some(Pass::In)` when `value` is a place of an `in` or `inout`
    /// binding and its type is not copy: `match` then borrows the place
    /// instead of moving it, and binds its payloads as `in` borrows.
    fn borrowed_scrutinee(&self, value: &Expr, env: &Env) -> Option<Pass> {
        let p = Place::from_expr(value)?;
        let b = env.bindings.get(&p.root)?;
        if b.pass == Pass::Sink {
            return None;
        }
        let ty = self.world.field(&b.ty, &p.path)?;
        (self.mode(&ty) != Mode::Copy).then_some(Pass::In)
    }
    fn bind(&mut self, p: &Pattern, ty: &Type, env: &mut Env) {
        self.bind_mode(p, ty, env, Pass::Sink);
    }
    fn bind_mode(&mut self, p: &Pattern, ty: &Type, env: &mut Env, pass: Pass) {
        match &p.kind {
            PatternKind::Wild => {
                if pass == Pass::Sink && self.mode(ty) == Mode::Linear {
                    self.error(
                        "E0302",
                        "wildcard cannot discard a linear value",
                        p.span.clone(),
                    );
                }
            }
            PatternKind::Bind(n) => {
                if env.bindings.get(n).is_some_and(|b| b.slot.is_some()) {
                    self.error(
                        OUT_ERROR,
                        format!("cannot shadow out destination '{n}'"),
                        p.span.clone(),
                    );
                }
                self.check_shadow(n, env, &p.span);
                if let Some(old) = env.bindings.get(n)
                    && old.pass == Pass::Sink
                    && self.mode(&old.ty) == Mode::Linear
                    && old.moved.is_empty()
                {
                    self.error(
                        "E0302",
                        format!("shadowing would discard linear value '{n}'"),
                        p.span.clone(),
                    );
                    self.related(old.span.clone(), "unconsumed linear binding being shadowed");
                    self.help(
                        "A new binding does not consume the linear value with the same name.",
                    );
                }
                env.bindings.insert(
                    n.clone(),
                    Rc::new(Binding {
                        resumption: false,
                        slot: None,
                        ty: ty.clone(),
                        pass,
                        projections: vec![],
                        projection_passes: vec![],
                        moved: vec![],
                        move_causes: vec![],
                        span: p.span.clone(),
                        mutation: mutation_stamp(),
                        frozen: false,
                        integer: None,
                        nonzero: false,
                        range: None,
                    }),
                );
            }
            PatternKind::Literal(l) => {
                if matches!(l, Literal::ByteString(_)) {
                    self.error("E0210", "a byte string cannot be a pattern", p.span.clone());
                    return;
                }
                if let Literal::String(s) = l {
                    self.string_capacity = self.string_capacity.max(s.len());
                }
                let lt = if let Some(kind) = p.integer_kind {
                    let out_of_range = match l {
                        Literal::Int(n) if !kind.fits(*n) => Some(n.to_string()),
                        Literal::WideInt(n) if kind != crate::numeric::IntegerKind::U128 => {
                            Some(n.to_string())
                        }
                        _ => None,
                    };
                    if let Some(n) = out_of_range {
                        self.error(
                            "E0209",
                            format!(
                                "integer literal {n} is outside the range of {}",
                                kind.name()
                            ),
                            p.span.clone(),
                        );
                    }
                    kind.ty()
                } else if let Some(kind) = p.float_kind {
                    kind.ty()
                } else if matches!(l, Literal::Float(_))
                    && crate::numeric::FloatKind::from_type(ty)
                        == Some(crate::numeric::FloatKind::F32)
                {
                    ty.clone()
                } else {
                    literal_type(l)
                };
                self.expect_type(ty, &lt, p.span.clone());
            }
            PatternKind::Range { first, last } => {
                self.check_pattern_range(first, last, ty, p.span.clone());
            }
            PatternKind::Tuple(ps) => {
                if let Type::Tuple(ts) = ty {
                    if ps.len() != ts.len() {
                        self.error("E0211", "tuple pattern arity mismatch", p.span.clone());
                    }
                    for (p, t) in ps.iter().zip(ts) {
                        self.bind_mode(p, t, env, pass);
                    }
                } else {
                    self.error("E0211", "tuple pattern requires tuple type", p.span.clone());
                }
            }
            PatternKind::Constructor { name, fields, .. } => {
                if crate::dyn_trait::is_boxed(ty) {
                    self.error(
                        "E0631",
                        format!("cannot unpack the boxed object {ty}: its value's type is known only to its vtable; call its methods or lend it to a `dyn` parameter"),
                        p.span.clone(),
                    );
                    return;
                }
                let Some((a, v)) = self.world.constructor(name) else {
                    self.error(
                        "E0211",
                        format!("unknown pattern constructor '{name}'"),
                        p.span.clone(),
                    );
                    return;
                };
                let args = if let Type::Named(n, args) = ty {
                    if n != &a.name {
                        self.error(
                            "E0211",
                            format!("pattern '{name}' does not match {ty}"),
                            p.span.clone(),
                        );
                    }
                    args.clone()
                } else {
                    self.error(
                        "E0211",
                        "constructor pattern requires an algebraic data type",
                        p.span.clone(),
                    );
                    vec![]
                };
                let vars = a
                    .generics
                    .iter()
                    .zip(args)
                    .map(|(g, t)| (g.name.clone(), t))
                    .collect();
                let mut seen = BTreeSet::new();
                for (n, p) in fields {
                    if !seen.insert(n) {
                        self.error("E0211", "duplicate pattern field", p.span.clone());
                    }
                    if let Some(f) = v.fields.iter().find(|f| &f.name == n) {
                        if pass == Pass::Sink
                            && f.modality == Some(Mode::Linear)
                            && matches!(p.kind, PatternKind::Wild)
                        {
                            self.error(
                                "E0302",
                                "wildcard cannot discard a linear field",
                                p.span.clone(),
                            );
                        } else {
                            self.bind_mode(p, &substitute(&f.ty, &vars), env, pass);
                        }
                    } else {
                        self.error("E0211", "unknown pattern field", p.span.clone());
                    }
                }
                if seen.len() != v.fields.len() {
                    self.error("E0211", "pattern must name every field", p.span.clone());
                }
            }
        }
    }
    fn check_pattern_range(&mut self, first: &Pattern, last: &Pattern, ty: &Type, span: Span) {
        use crate::numeric::{IntegerKind, default_type, wide::compare};
        let Some(kind) = IntegerKind::from_type(&default_type(ty)) else {
            if *ty != Type::Infer {
                self.error("E0211", "range patterns require an integer value", span);
            }
            return;
        };
        let bound = |this: &mut Self, pattern: &Pattern| {
            let value = pattern.integer_value();
            if value.is_none() {
                this.error(
                    "E0211",
                    "range bound must be an integer literal or folded constant",
                    pattern.span.clone(),
                );
            } else if value.is_some_and(|v| !v.fits(kind))
                || pattern.integer_kind.is_some_and(|k| k != kind)
            {
                this.error(
                    "E0211",
                    format!("range bound must fit {}", kind.name()),
                    pattern.span.clone(),
                );
                return None;
            }
            value
        };
        if let (Some(a), Some(b)) = (bound(self, first), bound(self, last))
            && compare(kind, a.pattern, b.pattern).is_gt()
        {
            self.error("E0211", "range start exceeds its end", span);
        }
    }

    fn irrefutable(&self, p: &Pattern, t: &Type) -> bool {
        matrix_covered(self.world, &[vec![p.clone()]], std::slice::from_ref(t), 0)
    }
    fn coverage(&mut self, arms: &[or_patterns::Arm<'_>], t: &Type, span: Span) {
        let rows = arms
            .iter()
            .filter(|(_, body)| body.match_guard().is_none())
            .map(|(p, _)| vec![p.as_ref().clone()])
            .collect::<Vec<_>>();
        if !matrix_covered(self.world, &rows, std::slice::from_ref(t), 0) {
            self.error(
                "E0212",
                "non-exhaustive match; cover every variant and payload or add a wildcard",
                span,
            );
        }
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The inputs mirror the closure typing judgment"
    )]
    fn closure(
        &mut self,
        params: &[Param],
        mode: Option<Mode>,
        result: &Type,
        effects: &Effects,
        infer_effects: bool,
        body: &Expr,
        env: &mut Env,
        span: Span,
    ) -> Type {
        if let Some(parameter) = params.iter().find(|p| out_parameter(p)) {
            return self.check_out_dest(parameter.span.clone());
        }
        self.valid_effects(effects, &self.generics.clone(), span.clone());
        let mut free = free_names(body);
        for p in params {
            free.remove(&p.name);
        }
        let mut captured = Env::default();
        let mut inferred = Mode::Copy;
        let loan = self.lent_closures.remove(&(span.start, span.end));
        let lent = loan.is_some();
        let joined = loan == Some(true);
        if joined {
            captured.cuts.clone_from(&env.cuts);
        }
        if lent {
            self.lent_bodies
                .entry(crate::ir::nested_name("closure", &body.span))
                .or_default();
        }
        for name in free {
            if let Some(b) = env.bindings.get(&name).cloned() {
                if lent {
                    // A lent closure (§4.2) borrows what it uses `in` for
                    // the call it is lent to, as an `in` argument would:
                    // nothing is moved, a borrowed parameter may be used,
                    // and inside the body the name is read-only.
                    let place = Place {
                        root: name.clone(),
                        path: vec![],
                    };
                    let mut inner = b;
                    if joined {
                        // The scope calls each literal exactly once and
                        // joins it before release. Preserve the caller's
                        // projection permissions, without moving ownership.
                        let binding = Rc::make_mut(&mut inner);
                        if binding.pass == Pass::Sink {
                            binding.pass = if binding.frozen {
                                Pass::In
                            } else {
                                Pass::Inout
                            };
                        }
                        if let Some(slot) = &mut binding.slot {
                            slot.local = false;
                        }
                    } else {
                        self.place(&place, env, Usage::Borrow(Pass::In), span.clone());
                        self.lent_captures.push((place, Pass::In, span.clone()));
                    }
                    if !joined && inner.pass != Pass::In {
                        let inner = Rc::make_mut(&mut inner);
                        inner.pass = Pass::In;
                        inner.projections.clear();
                        inner.projection_passes.clear();
                    }
                    self.lent_bodies
                        .entry(crate::ir::nested_name("closure", &body.span))
                        .or_default()
                        .insert(name.clone());
                    captured.bindings.insert(name, inner);
                    continue;
                }
                // A copy value lent `in` is captured as a copy (§4.2).
                if b.pass != Pass::Sink && !(b.pass == Pass::In && self.mode(&b.ty) == Mode::Copy) {
                    self.error(
                        "E0310",
                        format!("closure cannot capture borrowed parameter '{name}'"),
                        span.clone(),
                    );
                }
                inferred = inferred.join(self.mode(&b.ty));
                self.place(
                    &Place {
                        root: name.clone(),
                        path: vec![],
                    },
                    env,
                    Usage::Own,
                    span.clone(),
                );
                captured.bindings.insert(name, b);
            }
        }
        let mode = mode.unwrap_or(inferred);
        if inferred > mode {
            self.error(
                "E0310",
                "closure mode cannot weaken its captured values",
                span.clone(),
            );
        }
        let result = &self.region_annotation(result);
        let param_types = params
            .iter()
            .map(|p| self.region_annotation(&p.ty))
            .collect::<Vec<_>>();
        self.valid_type(result, &self.generics.clone(), span.clone());
        for (p, ty) in params.iter().zip(&param_types) {
            self.valid_type(ty, &self.generics.clone(), p.span.clone());
            if unresolved(ty) {
                self.error(
                    "E0102",
                    "closure parameters need a type annotation when no expected type is available",
                    p.span.clone(),
                );
            }
            captured.bindings.insert(
                p.name.clone(),
                Rc::new(Binding {
                    resumption: false,
                    slot: None,
                    ty: ty.clone(),
                    pass: p.pass,
                    projections: p.projections.clone(),
                    projection_passes: p.projection_passes.clone(),
                    moved: vec![],
                    move_causes: vec![],
                    span: p.span.clone(),
                    mutation: mutation_stamp(),
                    frozen: false,
                    integer: None,
                    nonzero: false,
                    range: None,
                }),
            );
        }
        let prefix = closure_effect_origin(&span);
        let mut resolved_effects = effects.clone();
        for e in &mut resolved_effects.instances {
            e.label = self
                .active_effect(e)
                .and_then(|e| e.label)
                .or_else(|| Some(latent_capability(&prefix, e)));
        }
        let allowed = std::mem::replace(&mut self.allowed, effects.clone());
        let cap_base = self.caps.len();
        self.caps.extend(resolved_effects.instances.iter().cloned());
        self.effect_inference
            .push((infer_effects, cap_base, Effects::default(), prefix));
        let outer = self.enter_function(result);
        if joined {
            self.child_loans.push(ChildLoans {
                bindings: captured
                    .bindings
                    .iter()
                    .map(|(n, b)| (n.clone(), b.span.clone()))
                    .collect(),
                accesses: vec![],
            });
        }
        let actual = self.expr_expected(body, &mut captured, Usage::Own, result);
        let actual = self.leave_function(outer, actual, body.span.clone());
        if joined {
            let child = self.child_loans.pop().expect("matching scoped child");
            let graph = crate::ir::nested_name("closure", &body.span);
            for (p, pass, site) in &child.accesses {
                if *pass != Pass::Inout {
                    continue;
                }
                let Some(capture) = captured.bindings.get(&p.root) else {
                    self.error(
                        "E0301",
                        "borrowed place is no longer in the child scope",
                        site.clone(),
                    );
                    continue;
                };
                self.scoped_writes
                    .entry(graph.clone())
                    .or_default()
                    .insert(p.root.clone());
                if let Some(binding) = env.binding_mut(&p.root) {
                    binding.mutation = mutation_stamp();
                    binding.integer = None;
                    binding.nonzero = false;
                    binding.range = None;
                    if binding.slot.is_some() {
                        let mut updated = capture.slot.clone();
                        if let Some(slot) = &mut updated {
                            slot.local = binding.slot.as_ref().unwrap().local;
                            if slot.local && slot.complete() {
                                updated = None;
                            }
                        }
                        binding.slot = updated;
                    }
                }
            }
            self.lent_captures.extend(child.accesses);
        }
        let (_, _, observed, _) = self.effect_inference.pop().unwrap();
        self.caps.truncate(cap_base);
        if infer_effects {
            resolved_effects = observed;
        } else if !effects_include(&resolved_effects, &observed) {
            self.error(
                "E0401",
                "closure body uses a capability absent from its declared effect row",
                body.span.clone(),
            );
        }
        self.allowed = allowed;
        self.expect_type(result, &actual, body.span.clone());
        self.exhaust(&captured, captured.bindings.keys().cloned().collect(), span);
        Type::Function {
            params: params
                .iter()
                .zip(param_types)
                .map(|(p, ty)| (p.pass, ty))
                .collect(),
            result: Box::new(if *result == Type::Infer {
                crate::numeric::default_type(&actual)
            } else {
                refine_annotation(result, &actual)
            }),
            effects: resolved_effects,
            mode,
        }
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "The inputs mirror the stateful handler typing judgment"
    )]
    fn handle(
        &mut self,
        effect: &Effect,
        state: &Option<(Pattern, Box<Expr>)>,
        body: &Expr,
        ret: &Clause,
        ops: &[Clause],
        env: &mut Env,
        span: Span,
        expected: &Type,
    ) -> Type {
        self.valid_effects(
            &Effects {
                instances: vec![effect.clone()],
                tail: None,
            },
            &self.generics.clone(),
            span.clone(),
        );
        if crate::capability_effects::is_capability_effect(&effect.name) {
            self.diagnostics
                .push(crate::capability_effects::handler_rejected(effect, span));
            return Type::Infer;
        }
        let Ok(region) = self.region_block(effect, ret, span.clone()) else {
            return Type::Infer;
        };
        let Some(decl) = self.world.effects.get(&effect.name) else {
            self.error("E0400", "unknown handled effect", span);
            return Type::Infer;
        };
        if effect.args.len() != decl.generics.len() {
            self.error(
                "E0400",
                format!(
                    "handler for '{}' requires {} type arguments",
                    effect.name,
                    decl.generics.len()
                ),
                span.clone(),
            );
        }
        let state_type = state
            .as_ref()
            .map(|(_, e)| self.expr(e, env, Usage::Own))
            .unwrap_or_else(Type::unit);
        let outer = env.clone();
        let mut cap = effect.clone();
        cap.label = Some(handler_capability(&span));
        let aliases = self.cap_aliases.clone();
        if let Some(label) = &effect.label {
            self.cap_aliases
                .insert(label.clone(), cap.label.clone().unwrap());
        }
        self.caps.push(cap.clone());
        self.handler_frames.push(HandlerFrame {
            fission: ops.iter().any(fission::uses_projection),
            cap: self.caps.len() - 1,
            outer: env
                .bindings
                .iter()
                .map(|(n, b)| (n.clone(), b.span.clone()))
                .collect(),
            kept: BTreeMap::new(),
        });
        let guarded = self.mode(&state_type) == Mode::Linear;
        if guarded {
            self.state_guards.push((
                self.caps.len() - 1,
                self.effect_inference.len(),
                state_type.clone(),
                state
                    .as_ref()
                    .map_or_else(|| span.clone(), |(_, e)| e.span.clone()),
            ));
        }
        self.start_observing();
        self.enter_control(loop_rules::ControlFrame::HandledBody {
            region: region.is_some(),
        });
        let body_type = self.expr(body, env, Usage::Own);
        self.leave_control();
        let mut outgoing = self.finish_observing();
        outgoing.instances.retain(|e| e.label != cap.label);
        if guarded {
            self.state_guards.pop();
        }
        // The catch edge keeps an outer linear value as it was at the
        // checkpoint; the normal edge sees what the body did with it. They
        // agree only if the body left it as it found it.
        let frame = self.handler_frames.pop().expect("handler frame");
        let fission = frame.fission;
        if fission && decl.linear {
            self.error(
                "E0405",
                "continuation fission requires an abortable handler",
                span.clone(),
            );
        }
        for (n, checkpoint) in frame.kept {
            if let (Some(before), Some(after)) = (outer.bindings.get(&n), env.bindings.get(&n))
                && before.moved != after.moved
            {
                self.error(
                    "E0402",
                    format!(
                        "{} '{n}' is consumed inside a handled body that may abort before consuming it",
                        if self.mode(&before.ty) == Mode::Linear { "linear value" } else { "handle" }
                    ),
                    checkpoint,
                );
                self.related(before.span.clone(), "live linear binding introduced here");
                self.help("Consume the linear value after the handle expression, where the normal and the abort paths join.");
            }
        }
        self.caps.pop();
        self.cap_aliases = aliases;
        if contains_capability(&body_type, &cap) {
            if region.is_some() {
                self.diagnostics.push(
                    Diagnostic::new(
                        "E0791",
                        format!(
                            "a reference into region '{}' escapes its block as {}",
                            effect.label.as_deref().unwrap_or("r"),
                            crate::regions::display(&body_type)
                        ),
                        span.clone(),
                    )
                    .with_help("[T-RegionScope] requires r not to occur in the block's result type; copy the payload out with get or take"),
                );
            } else {
                self.error(
                    "E0403",
                    "lexical effect capability escapes its handler",
                    span.clone(),
                );
            }
        }
        // Handler clauses capture snapshots taken at handler entry, so their
        // facts stay valid. After an abortable handler, though, the code that
        // follows joins the normal edge with the catch edge, and an abort may
        // skip writes the body made after its checkpoint (or keep a write an
        // `inout` callee made before it): forget the body's facts about every
        // place the body wrote.
        if !decl.linear {
            env.edit_where(
                |n, b| {
                    outer
                        .bindings
                        .get(n)
                        .is_some_and(|o| o.mutation != b.mutation)
                },
                |b| {
                    b.integer = None;
                    b.nonzero = false;
                    b.range = None;
                },
            );
        }
        let mut clause_env = Env::default();
        let mut free = clause_free_names(ret);
        for op in ops {
            free.extend(clause_free_names(op));
        }
        for (name, b) in outer.bindings.iter() {
            if free.contains(name) {
                // A `copy` value read through an `in` borrow is stable for
                // the whole handler, so its snapshot is a plain copy
                // (§ handler state threading; SH5 lane 6, #1329).
                if self.mode(&b.ty) != Mode::Copy || !matches!(b.pass, Pass::Sink | Pass::In) {
                    self.error("E0404",format!("handler clause capture '{name}' must be owned copy; thread unique resources through state"),span.clone());
                }
                clause_env.bindings.insert(name.clone(), b.clone());
            }
        }
        let mut ret_env = clause_env.clone();
        let return_ty = if state.is_some() {
            Type::Tuple(vec![body_type, state_type.clone()])
        } else {
            body_type
        };
        if !self.irrefutable(&ret.pats[0], &return_ty) {
            self.error(
                "E0210",
                "handler return pattern must be irrefutable",
                ret.pats[0].span.clone(),
            );
        }
        self.bind(&ret.pats[0], &return_ty, &mut ret_env);
        self.start_observing();
        self.enter_control(loop_rules::ControlFrame::Clause);
        let returned = self.expr_expected(&ret.body, &mut ret_env, Usage::Own, expected);
        self.leave_control();
        union_effects(&mut outgoing, &self.finish_observing());
        let mut resume_effects = outgoing.clone();
        if let Some(previous) = self.world.handler_effects.get(&(span.start, span.end)) {
            union_effects(&mut resume_effects, previous);
        }
        let mut out = if returned.name() == "Never" && *expected != Type::Infer {
            expected.clone()
        } else {
            returned
        };
        self.exhaust(
            &ret_env,
            ret_env.bindings.keys().cloned().collect(),
            ret.body.span.clone(),
        );
        let vars = decl
            .generics
            .iter()
            .zip(&effect.args)
            .map(|(g, t)| (g.name.clone(), t.clone()))
            .collect::<BTreeMap<_, _>>();
        let mut seen = BTreeSet::new();
        for op in ops {
            if !seen.insert(&op.name) {
                self.error("E0405", "duplicate handler clause", op.body.span.clone());
            }
            let Some(sig) = decl.ops.iter().find(|f| f.name == op.name) else {
                self.error(
                    "E0405",
                    format!("unknown operation '{}'", op.name),
                    op.body.span.clone(),
                );
                continue;
            };
            let mut local = clause_env.clone();
            let mut ts = sig
                .params
                .iter()
                .map(|p| substitute(&p.ty, &vars))
                .collect::<Vec<_>>();
            if state.is_some() {
                ts.push(state_type.clone());
            }
            let mut resume_params = vec![(Pass::Sink, substitute(&sig.result, &vars))];
            if state.is_some() {
                resume_params.push((Pass::Sink, state_type.clone()));
            }
            ts.push(Type::Function {
                params: resume_params,
                result: Box::new(out.clone()),
                effects: resume_effects.clone(),
                mode: if decl.linear || fission {
                    Mode::Linear
                } else {
                    Mode::Affine
                },
            });
            if op.pats.len() != ts.len() {
                self.error("E0405",format!("operation '{}' clause expects {} patterns (arguments, optional state, continuation)",op.name,ts.len()),op.body.span.clone());
            }
            for (i, (p, t)) in op.pats.iter().zip(ts).enumerate() {
                if fission && i + 1 == op.pats.len() {
                    self.fission
                        .facts
                        .continuations
                        .insert(fission::site(&p.span));
                }
                let pass = sig.params.get(i).map_or(Pass::Sink, |p| p.pass);
                if !self.irrefutable(p, &t) {
                    self.error(
                        "E0210",
                        "handler operation patterns must be irrefutable",
                        p.span.clone(),
                    );
                }
                self.bind_mode(p, &t, &mut local, pass);
                if i + 1 == op.pats.len()
                    && let PatternKind::Bind(name) = &p.kind
                    && let Some(b) = local.binding_mut(name)
                {
                    b.resumption = true;
                }
                if let Some(param) = sig.params.get(i) {
                    if let PatternKind::Bind(name) = &p.kind {
                        if let Some(b) = local.binding_mut(name) {
                            b.projections.clone_from(&param.projections);
                            b.projection_passes.clone_from(&param.projection_passes);
                        }
                    } else if !param.projections.is_empty() {
                        self.error("E0300", "bind a projected operation argument before destructuring its accessible fields", p.span.clone());
                    }
                }
            }
            self.start_observing();
            self.enter_control(loop_rules::ControlFrame::Clause);
            let actual = self.expr_expected(&op.body, &mut local, Usage::Own, &out);
            self.leave_control();
            union_effects(&mut outgoing, &self.finish_observing());
            self.expect_type(&out, &actual, op.body.span.clone());
            // Complementary variants can determine generic arguments that
            // the return clause alone leaves open (Ok(v) versus Err(e)).
            if unresolved(&out) {
                out = self.join_types(&out, &actual, op.body.span.clone());
            }
            if crate::integer_widths::holds_wide(&out) {
                self.constrain_literals(&op.body, &out);
            }
            self.exhaust(
                &local,
                local.bindings.keys().cloned().collect(),
                op.body.span.clone(),
            );
        }
        for op in decl.ops.iter().filter(|_| region.is_none()) {
            if !seen.contains(&op.name) {
                self.error(
                    "E0405",
                    format!("missing handler clause '{}'", op.name),
                    span.clone(),
                );
            }
        }
        outgoing
            .instances
            .sort_by(|a, b| (&a.name, &a.label).cmp(&(&b.name, &b.label)));
        self.observe(&outgoing);
        self.handler_effects
            .insert((span.start, span.end), outgoing);
        out
    }
}
/// Whether `e` is a tuple literal checked against an array type
/// ([`crate::arrays::element`]) of one integer kind.
fn integer_array_literal(e: &Expr, expected: &Type) -> bool {
    matches!(e.kind, ExprKind::Tuple(_))
        && crate::arrays::element(expected)
            .is_some_and(|(t, _)| crate::numeric::IntegerKind::from_type(t).is_some())
}
pub fn literal_type(l: &Literal) -> Type {
    match l {
        Literal::Int(n) => Type::IntLiteral(*n),
        // Above `i128::MAX` only `u128` holds the literal.
        Literal::WideInt(_) => Type::named("u128"),
        Literal::Float(_) => Type::named("f64"),
        Literal::Bool(_) => Type::named("bool"),
        Literal::String(_) => Type::named("String"),
        Literal::ByteString(_) => crate::seq::slice_of(Type::named("u8")),
    }
}
pub fn integer(t: &Type) -> bool {
    crate::numeric::is_integer_name(t.name()) || matches!(t, Type::IntLiteral(_) | Type::Infer)
}
pub fn numeric(t: &Type) -> bool {
    integer(t) || crate::numeric::is_float_name(t.name())
}
pub fn compatible(a: &Type, b: &Type) -> bool {
    if *a == Type::Infer || *b == Type::Infer || b.name() == "Never" {
        return true;
    }
    match (a, b) {
        (Type::IntLiteral(_), Type::IntLiteral(_)) => true,
        (Type::IntLiteral(n), t) | (t, Type::IntLiteral(n)) => {
            crate::numeric::IntegerKind::from_type(t).is_some_and(|k| k.fits(*n))
        }
        (Type::Named(a, aa), Type::Named(b, bb)) => {
            (a == b) && aa.len() == bb.len() && aa.iter().zip(bb).all(|(a, b)| compatible(a, b))
        }
        (Type::Tuple(a), Type::Tuple(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| compatible(a, b))
        }
        (Type::Named(n, _), Type::Tuple(t)) | (Type::Tuple(t), Type::Named(n, _)) => {
            n == "Unit" && t.is_empty()
        }
        // Capability arguments of region types (`RegionBox[r, T]`).
        (Type::Row(a), Type::Row(b)) => a == b,
        (
            Type::Function {
                params: a,
                result: ar,
                mode: am,
                effects: ae,
            },
            Type::Function {
                params: b,
                result: br,
                mode: bm,
                effects: be,
            },
        ) => {
            effects_include(ae, be)
                && bm <= am
                && a.len() == b.len()
                && a.iter()
                    .zip(b)
                    .all(|((ap, a), (bp, b))| ap == bp && compatible(b, a))
                && compatible(ar, br)
        }
        _ => false,
    }
}
fn infer(expected: &Type, actual: &Type, generics: &[Generic], vars: &mut BTreeMap<String, Type>) {
    match (expected, actual) {
        (Type::Row(formal), Type::Row(actual)) => {
            // Row arguments of nominal types (including generator frames)
            // carry the remainder just as function effect rows do.
            if let Some(tail) = &formal.tail
                && generics.iter().any(|g| g.row && g.name == *tail)
                && !vars.contains_key(tail)
            {
                let fixed = substitute_effects(formal, vars);
                if fixed.instances.iter().all(|e| actual.instances.contains(e)) {
                    vars.insert(
                        tail.clone(),
                        Type::Row(Effects {
                            instances: actual
                                .instances
                                .iter()
                                .filter(|e| !fixed.instances.contains(e))
                                .cloned()
                                .collect(),
                            tail: actual.tail.clone(),
                        }),
                    );
                }
            }
        }
        (Type::Named(n, a), _) if a.is_empty() && generics.iter().any(|g| &g.name == n) => {
            if !vars.contains_key(n) || vars[n] == Type::Infer {
                vars.insert(n.clone(), actual.clone());
            } else if let Type::IntLiteral(previous) = vars[n] {
                if let Type::IntLiteral(next) = actual {
                    let representative = if *next > i64::MAX as i128 || previous > i64::MAX as i128
                    {
                        previous.max(*next)
                    } else if previous < 0 || *next < 0 {
                        previous.min(*next)
                    } else {
                        previous.max(*next)
                    };
                    vars.insert(n.clone(), Type::IntLiteral(representative));
                } else if compatible(&vars[n], actual) {
                    vars.insert(n.clone(), actual.clone());
                }
            } else if compatible(&vars[n], actual) {
                vars.insert(n.clone(), refine_annotation(&vars[n], actual));
            }
        }
        (Type::Named(_, a), Type::Named(_, b)) | (Type::Tuple(a), Type::Tuple(b)) => {
            for (a, b) in a.iter().zip(b) {
                infer(a, b, generics, vars)
            }
        }
        (
            Type::Function {
                params: a,
                result: ar,
                effects: ae,
                ..
            },
            Type::Function {
                params: b,
                result: br,
                effects: be,
                ..
            },
        ) => {
            for ((_, a), (_, b)) in a.iter().zip(b) {
                infer(a, b, generics, vars);
            }
            infer(ar, br, generics, vars);
            if let Some(row) = &ae.tail {
                let remainder = Effects {
                    instances: be
                        .instances
                        .iter()
                        .filter(|e| {
                            // An inferred closure's latent capability is a
                            // request, not a second instance of a fixed
                            // effect that escapes through the open tail.
                            !ae.instances.iter().any(|x| {
                                x.name == e.name
                                    && x.args == e.args
                                    && required_label(&x.label) == required_label(&e.label)
                            })
                        })
                        .cloned()
                        .collect(),
                    tail: be.tail.clone(),
                };
                if let Some(Type::Row(previous)) = vars.get_mut(row) {
                    for e in remainder.instances {
                        if !previous.instances.contains(&e) {
                            previous.instances.push(e);
                        }
                    }
                    if previous.tail.is_none() {
                        previous.tail = remainder.tail;
                    }
                } else {
                    vars.insert(row.clone(), Type::Row(remainder));
                }
            }
        }
        _ => {}
    }
}

// Constructor-specialization coverage matrix, including nested enum payloads.
fn is_uninhabited(world: &World, ty: &Type, seen: &mut BTreeSet<String>) -> bool {
    match ty {
        Type::Named(n, _) if n == "Never" => true,
        Type::Tuple(ts) => ts.iter().any(|t| is_uninhabited(world, t, seen)),
        Type::Named(n, args) => {
            let Some(a) = world.adts.get(n) else {
                return false;
            };
            if a.variants.is_empty() {
                return true;
            }
            if !seen.insert(n.clone()) {
                return false;
            }
            let vars: BTreeMap<String, Type> = a
                .generics
                .iter()
                .zip(args)
                .map(|(g, t)| (g.name.clone(), t.clone()))
                .collect();
            let uninhabited = a.variants.iter().all(|v| {
                v.fields
                    .iter()
                    .any(|f| is_uninhabited(world, &substitute(&f.ty, &vars), seen))
            });
            seen.remove(n);
            uninhabited
        }
        _ => false,
    }
}
pub(crate) fn matrix_covered(
    world: &World,
    rows: &[Vec<Pattern>],
    types: &[Type],
    depth: usize,
) -> bool {
    if types.is_empty() {
        return !rows.is_empty();
    }
    if rows.is_empty() {
        return types
            .iter()
            .any(|t| is_uninhabited(world, t, &mut BTreeSet::new()));
    }
    if depth > 64 {
        return false;
    }
    let wildcard = |p: &Pattern| matches!(p.kind, PatternKind::Wild | PatternKind::Bind(_));
    if rows
        .iter()
        .any(|r| r.len() == types.len() && r.iter().all(wildcard))
    {
        return true;
    }
    type Constructors = Vec<(String, Vec<(String, Type)>)>;
    let constructors: Option<Constructors> = match &types[0] {
        Type::Named(n, _) if n == "bool" => {
            Some(vec![("true".into(), vec![]), ("false".into(), vec![])])
        }
        Type::Named(n, args) => world.adts.get(n).map(|a| {
            let vars = a
                .generics
                .iter()
                .zip(args)
                .map(|(g, t)| (g.name.clone(), t.clone()))
                .collect();
            a.variants
                .iter()
                .map(|v| {
                    (
                        v.name.clone(),
                        v.fields
                            .iter()
                            .map(|f| (f.name.clone(), substitute(&f.ty, &vars)))
                            .collect(),
                    )
                })
                .collect()
        }),
        Type::Tuple(ts) => Some(vec![(
            "tuple".into(),
            ts.iter()
                .enumerate()
                .map(|(i, t)| (i.to_string(), t.clone()))
                .collect(),
        )]),
        _ => None,
    };
    let Some(constructors) = constructors else {
        let rest = rows
            .iter()
            .filter(|r| r.first().is_some_and(wildcard))
            .map(|r| r[1..].to_vec())
            .collect::<Vec<_>>();
        return matrix_covered(world, &rest, &types[1..], depth + 1);
    };
    constructors.into_iter().all(|(tag, fields)| {
        let mut specialized = vec![];
        for row in rows {
            let Some(p) = row.first() else {
                continue;
            };
            let mut ps = if wildcard(p) {
                fields
                    .iter()
                    .map(|_| Pattern {
                        integer_kind: None,
                        float_kind: None,
                        kind: PatternKind::Wild,
                        span: p.span.clone(),
                    })
                    .collect::<Vec<_>>()
            } else {
                match &p.kind {
                    PatternKind::Constructor {
                        name, fields: ps, ..
                    } if name.rsplit("::").next() == Some(tag.as_str()) => {
                        let mut result = vec![];
                        for (n, _) in &fields {
                            if let Some((_, p)) = ps.iter().find(|(f, _)| f == n) {
                                result.push(p.clone());
                            } else {
                                return false;
                            }
                        }
                        result
                    }
                    PatternKind::Tuple(ps) if tag == "tuple" && ps.len() == fields.len() => {
                        ps.clone()
                    }
                    PatternKind::Literal(Literal::Bool(b)) if tag == b.to_string() => vec![],
                    _ => continue,
                }
            };
            ps.extend_from_slice(&row[1..]);
            specialized.push(ps);
        }
        let mut ts = fields.into_iter().map(|(_, t)| t).collect::<Vec<_>>();
        ts.extend_from_slice(&types[1..]);
        matrix_covered(world, &specialized, &ts, depth + 1)
    })
}

/// The common type of two branches; an `E0200` for integer literals no
/// integer kind holds both of (`Checker::join_types`).
fn join_types(a: &Type, b: &Type, span: &Span, diagnostics: &mut Vec<Diagnostic>) -> Type {
    if a.name() == "Never" || *a == Type::Infer {
        return b.clone();
    }
    if b.name() == "Never" || *b == Type::Infer {
        return a.clone();
    }
    match (a, b) {
        (Type::IntLiteral(x), Type::IntLiteral(y)) => {
            let n = if (*x).max(*y) > i64::MAX as i128 {
                (*x).max(*y)
            } else if (*x).min(*y) < 0 {
                (*x).min(*y)
            } else {
                (*x).max(*y)
            };
            let kind = crate::numeric::IntegerKind::default_for(n);
            if !kind.fits(*x) || !kind.fits(*y) {
                diagnostics.push(Diagnostic::new(
                    "E0200",
                    "branches have no common integer type",
                    span.clone(),
                ));
            }
            Type::IntLiteral(n)
        }
        (Type::IntLiteral(_), _) => b.clone(),
        (_, Type::IntLiteral(_)) => a.clone(),
        (Type::Named(n, aa), Type::Named(m, bb)) if n == m && aa.len() == bb.len() => Type::Named(
            n.clone(),
            aa.iter()
                .zip(bb)
                .map(|(a, b)| join_types(a, b, span, diagnostics))
                .collect(),
        ),
        (Type::Tuple(aa), Type::Tuple(bb)) if aa.len() == bb.len() => Type::Tuple(
            aa.iter()
                .zip(bb)
                .map(|(a, b)| join_types(a, b, span, diagnostics))
                .collect(),
        ),
        (
            Type::Function {
                params,
                result,
                effects,
                mode,
            },
            Type::Function {
                result: br,
                effects: be,
                mode: bm,
                ..
            },
        ) => {
            let mut row = effects.clone();
            union_effects(&mut row, be);
            Type::Function {
                params: params.clone(),
                result: Box::new(join_types(result, br, span, diagnostics)),
                effects: row,
                mode: mode.join(*bm),
            }
        }
        _ => a.clone(),
    }
}
/// A ghost value: gated with E1597 and typed `_`, so its binding's
/// type needs no E0208 as well.
fn gated_ghost(e: &Expr) -> bool {
    matches!(
        &e.kind,
        ExprKind::Unary(op, _)
            if matches!(
                op.as_str(),
                GHOST_EXPR_OPERATOR | GHOST_LET_OPERATOR | GHOST_ARG_OPERATOR
            )
    )
}
fn unresolved(t: &Type) -> bool {
    match t {
        Type::Infer => true,
        Type::Named(_, ts) | Type::Tuple(ts) => ts.iter().any(unresolved),
        Type::Function { params, result, .. } => {
            params.iter().any(|(_, t)| unresolved(t)) || unresolved(result)
        }
        _ => false,
    }
}
fn union_effects(into: &mut Effects, from: &Effects) {
    for e in &from.instances {
        if !into.instances.contains(e) {
            into.instances.push(e.clone());
        }
    }
    if into.tail.is_none() {
        into.tail = from.tail.clone();
    }
}
fn bound_capabilities(t: &Type) -> BTreeSet<String> {
    fn collect(t: &Type, caps: &mut BTreeSet<String>) {
        match t {
            Type::Named(_, ts) | Type::Tuple(ts) => {
                for t in ts {
                    collect(t, caps);
                }
            }
            Type::Row(effects) => {
                for e in &effects.instances {
                    if let Some(label) = &e.label
                        && is_scoped_capability(label)
                    {
                        caps.insert(label.clone());
                    }
                    for t in &e.args {
                        collect(t, caps);
                    }
                }
            }
            Type::Function {
                params,
                result,
                effects,
                ..
            } => {
                for e in &effects.instances {
                    if let Some(label) = &e.label
                        && is_scoped_capability(label)
                    {
                        caps.insert(label.clone());
                    }
                    for t in &e.args {
                        collect(t, caps);
                    }
                }
                for (_, t) in params {
                    collect(t, caps);
                }
                collect(result, caps);
            }
            _ => {}
        }
    }
    let mut caps = BTreeSet::new();
    collect(t, &mut caps);
    caps
}
pub(crate) fn contains_capability(t: &Type, cap: &Effect) -> bool {
    match t {
        Type::Row(effects) => effects
            .instances
            .iter()
            .any(|e| e.label == cap.label || e.args.iter().any(|t| contains_capability(t, cap))),
        Type::Named(_, ts) | Type::Tuple(ts) => ts.iter().any(|t| contains_capability(t, cap)),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            effects
                .instances
                .iter()
                .any(|e| e.label == cap.label || e.args.iter().any(|t| contains_capability(t, cap)))
                || params.iter().any(|(_, t)| contains_capability(t, cap))
                || contains_capability(result, cap)
        }
        _ => false,
    }
}

fn effects_include(expected: &Effects, actual: &Effects) -> bool {
    (actual.tail.is_none() || expected.tail.is_some())
        && actual.instances.iter().all(|e| {
            expected.tail.is_some()
                || expected.instances.iter().any(|x| {
                    x.name == e.name
                        && (x.label.is_none() || x.label == e.label)
                        && x.args.len() == e.args.len()
                        && x.args.iter().zip(&e.args).all(|(a, b)| compatible(a, b))
                })
        })
}
fn refine_annotation(expected: &Type, actual: &Type) -> Type {
    match (expected, actual) {
        (Type::Named(n, a), Type::Named(m, b)) if n == m => Type::Named(
            n.clone(),
            a.iter()
                .zip(b)
                .map(|(a, b)| refine_annotation(a, b))
                .collect(),
        ),
        (Type::Tuple(a), Type::Tuple(b)) => Type::Tuple(
            a.iter()
                .zip(b)
                .map(|(a, b)| refine_annotation(a, b))
                .collect(),
        ),
        (
            Type::Function {
                params,
                result,
                effects,
                mode,
            },
            Type::Function {
                result: ar,
                effects: ae,
                ..
            },
        ) => {
            let mut row = ae.clone();
            for e in &effects.instances {
                if !row.instances.iter().any(|x| x.name == e.name) {
                    row.instances.push(e.clone());
                }
            }
            if row.tail.is_none() {
                row.tail = effects.tail.clone();
            }
            Type::Function {
                params: params.clone(),
                result: Box::new(refine_annotation(result, ar)),
                effects: row,
                mode: *mode,
            }
        }
        _ => expected.clone(),
    }
}

pub fn clause_free_names(c: &Clause) -> BTreeSet<String> {
    let mut free = free_names(&c.body);
    for p in &c.pats {
        for n in pattern_names(p) {
            free.remove(&n);
        }
    }
    free
}

const FUNCTION_CAPABILITY_PREFIX: &str = "$fncap:";
const HANDLER_CAPABILITY_PREFIX: &str = "$cap";

pub(crate) fn is_scoped_capability(label: &str) -> bool {
    label.starts_with(FUNCTION_CAPABILITY_PREFIX) || label.starts_with(HANDLER_CAPABILITY_PREFIX)
}
pub(crate) fn function_capability(name: &str, index: usize) -> String {
    format!("{FUNCTION_CAPABILITY_PREFIX}{name}:{index}")
}
pub(crate) fn handler_capability(span: &Span) -> String {
    format!("{HANDLER_CAPABILITY_PREFIX}{}", span.start)
}
/// The span start of the handler a [`handler_capability`] names.
pub(crate) fn handler_capability_start(label: &str) -> Option<usize> {
    label.strip_prefix(HANDLER_CAPABILITY_PREFIX)?.parse().ok()
}
fn required_label(label: &Option<String>) -> Option<String> {
    label.as_ref().and_then(|s| {
        if s.starts_with("$latent:") {
            s.split(':')
                .nth(2)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        } else {
            Some(s.clone())
        }
    })
}
pub(crate) fn closure_effect_origin(span: &Span) -> String {
    format!("c{}", span.start)
}
pub(crate) fn latent_capability(origin: &str, e: &Effect) -> String {
    format!(
        "$latent:{origin}:{}:{}",
        required_label(&e.label).unwrap_or_default(),
        e.name
    )
}
fn rename_capabilities(t: &Type, labels: &BTreeMap<String, Option<String>>) -> Type {
    match t {
        Type::Named(n, ts) => Type::Named(
            n.clone(),
            ts.iter().map(|t| rename_capabilities(t, labels)).collect(),
        ),
        Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| rename_capabilities(t, labels)).collect()),
        Type::Row(effects) => {
            let mut effects = effects.clone();
            for e in &mut effects.instances {
                if let Some(label) = e.label.as_ref().and_then(|l| labels.get(l)) {
                    e.label = label.clone();
                }
                e.args = e
                    .args
                    .iter()
                    .map(|t| rename_capabilities(t, labels))
                    .collect();
            }
            Type::Row(effects)
        }
        Type::Function {
            params,
            result,
            effects,
            mode,
        } => {
            let mut effects = effects.clone();
            for e in &mut effects.instances {
                if let Some(label) = e.label.as_ref().and_then(|l| labels.get(l)) {
                    e.label = label.clone();
                }
                e.args = e
                    .args
                    .iter()
                    .map(|t| rename_capabilities(t, labels))
                    .collect();
            }
            Type::Function {
                params: params
                    .iter()
                    .map(|(m, t)| (*m, rename_capabilities(t, labels)))
                    .collect(),
                result: Box::new(rename_capabilities(result, labels)),
                effects,
                mode: *mode,
            }
        }
        _ => t.clone(),
    }
}
fn bind_signature_capabilities(t: &Type, f: &Function) -> Type {
    fn collect(t: &Type, f: &Function) -> Type {
        match t {
            Type::Function {
                params,
                result,
                effects,
                mode,
            } => {
                let mut row = effects.clone();
                for e in &mut row.instances {
                    if let Some((i, _)) = f.effects.instances.iter().enumerate().find(|(_, x)| {
                        x.name == e.name
                            && x.args == e.args
                            && (e.label.is_none() || e.label == x.label)
                    }) {
                        e.label = Some(function_capability(&f.name, i));
                    }
                }
                Type::Function {
                    params: params.iter().map(|(m, t)| (*m, collect(t, f))).collect(),
                    result: Box::new(collect(result, f)),
                    effects: row,
                    mode: *mode,
                }
            }
            Type::Named(n, ts) => {
                Type::Named(n.clone(), ts.iter().map(|t| collect(t, f)).collect())
            }
            Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| collect(t, f)).collect()),
            _ => t.clone(),
        }
    }
    collect(t, f)
}
fn function_value_type(f: &Function, inferred: Option<&Type>) -> Type {
    let mut effects = f.effects.clone();
    let mut labels = BTreeMap::new();
    for (i, e) in effects.instances.iter_mut().enumerate() {
        let label = latent_capability(&format!("f{}_{}", f.name.replace(':', "_"), i), e);
        labels.insert(function_capability(&f.name, i), Some(label.clone()));
        e.label = Some(label);
    }
    Type::Function {
        params: f.params.iter().map(|p| (p.pass, p.ty.clone())).collect(),
        result: Box::new(rename_capabilities(inferred.unwrap_or(&f.result), &labels)),
        effects,
        mode: Mode::Copy,
    }
}
fn instantiate_latent_effects(actual: &Type, target: &Type) -> Type {
    let mut labels = BTreeMap::new();
    fn collect(a: &Type, b: &Type, labels: &mut BTreeMap<String, Option<String>>) {
        if let (
            Type::Function {
                params: a,
                result: ar,
                effects: ae,
                ..
            },
            Type::Function {
                params: b,
                result: br,
                effects: be,
                ..
            },
        ) = (a, b)
        {
            if be.tail.is_none() {
                for e in &ae.instances {
                    if let Some(label) = &e.label
                        && label.starts_with("$latent:")
                        && let Some(want) = be
                            .instances
                            .iter()
                            .find(|x| x.name == e.name && x.args == e.args)
                        && want.label.is_some()
                    {
                        labels.insert(label.clone(), want.label.clone());
                    }
                }
            }
            for ((_, a), (_, b)) in a.iter().zip(b) {
                collect(a, b, labels);
            }
            collect(ar, br, labels);
        }
    }
    collect(actual, target, &mut labels);
    rename_capabilities(actual, &labels)
}

/// The core-typing relations and the exhaustiveness matrix, unchanged, for
/// the differential of their Vesper port (self-hosting SH2 lane 7, #1179,
/// `tests/self_host_check_core_typing.rs`). Not an API.
#[doc(hidden)]
pub mod core_typing_probe {
    use super::*;
    pub fn matrix_covered(world: &World, rows: &[Vec<Pattern>], types: &[Type]) -> bool {
        super::matrix_covered(world, rows, types, 0)
    }
    pub fn is_uninhabited(world: &World, ty: &Type) -> bool {
        super::is_uninhabited(world, ty, &mut BTreeSet::new())
    }
    pub fn infer(
        expected: &Type,
        actual: &Type,
        generics: &[Generic],
        vars: &mut BTreeMap<String, Type>,
    ) {
        super::infer(expected, actual, generics, vars)
    }
    pub fn refine_annotation(expected: &Type, actual: &Type) -> Type {
        super::refine_annotation(expected, actual)
    }
    pub fn unresolved(t: &Type) -> bool {
        super::unresolved(t)
    }
    /// The joined type and the number of `E0200` diagnostics.
    pub fn join_types(a: &Type, b: &Type) -> (Type, usize) {
        let mut diagnostics = vec![];
        let t = super::join_types(a, b, &(0..0), &mut diagnostics);
        (t, diagnostics.len())
    }
}
pub const USE_OUTSIDE_PACKAGE: &str = "E0110";
pub(crate) const FOREIGN_DROP_PREFIX: &str = "$drop$";
pub(crate) const FOREIGN_HANDLE_FIELD: &str = "$handle";

#[cfg(test)]
mod isolated_item_tests {
    use super::*;
    use std::time::Instant;

    fn extract_fn(source: &str, name: &str) -> Function {
        let parsed = crate::parser::parse(source);
        assert!(
            parsed.diagnostics.is_empty(),
            "parse errors: {:?}",
            parsed.diagnostics
        );
        parsed
            .module
            .items
            .into_iter()
            .find_map(|item| match item {
                Item::Function(f) if f.name == name => Some(*f),
                _ => None,
            })
            .unwrap_or_else(|| panic!("function '{name}' not found"))
    }

    #[test]
    fn test_attrs_parse_cleanly_in_root_parser() {
        let src = r#"
@test(cases = 64)
@test_case(1, 2)
@test_case(a = 3, b = 4)
fn add_ok(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] {
    a + b
}
"#;
        let parsed = crate::parser::parse(src);
        assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
        let checked = check(&parsed.module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let attrs = vesper_syntax::test_attrs::extract_test_attrs(src);
        assert_eq!(attrs.len(), 1);
        assert_eq!(attrs[0].fn_name, "add_ok");
        assert_eq!(attrs[0].test.as_ref().unwrap().cases, Some(64));
        assert_eq!(attrs[0].test_cases.len(), 2);
    }

    #[test]
    fn check_isolated_item_catches_e0302_and_e0301_with_related_spans() {
        let base_src = r#"
linear struct Tx { id: i64 }
copy struct Counter { val: i64 }

fn consume_tx(sink tx: Tx) -> i64 {
    let Tx { id } = tx;
    id
}

fn swap_counters(inout a: Counter, inout b: Counter) -> i64 {
    let t = a.val;
    a.val = b.val;
    b.val = t;
    a.val
}
"#;
        let base_parsed = crate::parser::parse(base_src);
        assert!(
            base_parsed.diagnostics.is_empty(),
            "{:?}",
            base_parsed.diagnostics
        );
        let base_checked = check(&base_parsed.module);
        assert!(
            base_checked.diagnostics.is_empty(),
            "{:?}",
            base_checked.diagnostics
        );
        let world = &base_checked.world;
        let orig_fn_count = world.functions.len();

        let neg_e0302_src = r#"
@test(expect_error = E0302, primary = "tx", related = "linear binding introduced here")
fn leak_tx() -> i64 {
    let tx = Tx { id: 7 };
    0
}
"#;
        let leak_fn = extract_fn(neg_e0302_src, "leak_tx");

        let neg_e0301_src = r#"
@test(expect_error = E0301, related = "introduced here")
fn alias_mut() -> i64 {
    let mut c = Counter { val: 1 };
    swap_counters(c, c)
}
"#;
        let alias_fn = extract_fn(neg_e0301_src, "alias_mut");

        let ok_src = r#"
@test
fn ok_tx() -> i64 {
    let tx = Tx { id: 9 };
    consume_tx(tx)
}
"#;
        let ok_fn = extract_fn(ok_src, "ok_tx");

        // Warm up once, then measure isolated checks.
        let t0 = Instant::now();
        let e0302_diags = world.check_isolated_item(&leak_fn);
        let d_e0302 = t0.elapsed();

        let t1 = Instant::now();
        let e0301_diags = world.check_isolated_item(&alias_fn);
        let d_e0301 = t1.elapsed();

        assert!(
            e0302_diags
                .iter()
                .any(|d| d.code == "E0302" && !d.related.is_empty()),
            "expected E0302 with related span, got: {e0302_diags:?}"
        );
        assert!(
            e0301_diags
                .iter()
                .any(|d| d.code == "E0301" && !d.related.is_empty()),
            "expected E0301 with related span, got: {e0301_diags:?}"
        );
        assert!(
            world.check_isolated_item(&ok_fn).is_empty(),
            "expected ok_tx to pass isolated check"
        );
        assert!(
            !world.check_isolated_item(&leak_fn).is_empty(),
            "expected leak_tx to fail isolated check"
        );
        // Parent world must remain unmodified.
        assert_eq!(world.functions.len(), orig_fn_count);
        assert!(!world.functions.contains_key("leak_tx"));
        assert!(!world.functions.contains_key("alias_mut"));
        // Sanity check latency: sub-millisecond in release and a few ms in
        // debug, but a loaded CI runner (BuildBuddy, #1353) has taken 87 ms
        // for one check, so the bound only catches a pathological slowdown.
        assert!(
            d_e0302.as_millis() < 2000 && d_e0301.as_millis() < 2000,
            "isolated checks unexpectedly slow: e0302={d_e0302:?}, e0301={d_e0301:?}"
        );
    }
}
