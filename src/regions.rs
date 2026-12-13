//! Source Strata regions: lexical `region` blocks, region-scoped allocation
//! and the §15.2 lifetime and alias rules (design §15).
//!
//! # Surface
//!
//! ```text
//! region r { body }          // default bound: 1 MiB of region memory
//! region r(4096) { body }    // explicit bound in bytes (1 B ..= 1 GiB)
//!
//! r.box(value)      -> RegionBox[r, T]   allocate `value` in region r
//! r.ref(value)      -> RegionRef[r, T]   allocate a reference
//! r.slice(x, ...)   -> RegionSlice[r, T] fixed homogeneous sequence
//! r.slots(x, ...)   -> SlotArena[r, T]   fixed arena of initialized slots
//! r.len(c)          -> u64               number of positions
//! r.at(c, index)    -> RegionRef[r, T]   checked reference to a copy element
//! r.key(c, i)       -> NodeId[r]         current generation of a slot
//! r.lookup(c, key)  -> RegionRef[r, T]   validate arena and generation
//! r.remove(c, key)  -> T                 vacate a slot, invalidate aliases
//! r.insert(c, i, x) -> NodeId[r]         fill a vacant position
//! A take of a unique collection moves all elements out together, as a
//! tuple for two or more elements. For copy collections get/set operate on
//! the first element or an indexed reference.
//! r.get(b)          -> T                 read a copy payload
//! r.set(b, value)   -> Unit              overwrite a copy payload in place
//! r.take(b)         -> T                 move an affine/linear payload out
//! r.checkpoint()    -> Watermark[r]      linear watermark
//! r.rewind(mark)    -> Unit              discard every allocation after mark
//! r.commit(mark)    -> Unit              drop a watermark without rewinding
//! r.used()          -> u64               bytes currently allocated in r
//!
//! fn f(x: i64) -> RegionBox[r, i64] eff [r: Region] { r.box(x) }
//! fn g[r: Region](x: i64) -> RegionBox[r, i64] { r.box(x) }  // same row
//! g[a: Region](1)   // pass region a for g's region r
//! ```
//!
//! A region block is the source form of `Region::scoped(λr. body)`. It binds
//! the lexical capability `r : Cap_linear[Region]` in Σ for its body and is
//! encoded, without new expression or IR schema, as a handler of the built-in
//! linear effect [`REGION_EFFECT`] labelled `r` whose return clause binds the
//! reserved [`REGION_MARKER`] (see `vesper_syntax::parser`). Functions that
//! allocate in a caller's region name it in their row, `eff [r: Region]`,
//! exactly like any other lexical capability; no `'a` lifetime appears.
//! A region parameter `fn g[r: Region](..)` is that row entry written as a
//! generic: it is a region capability, not an effect-row variable. A call
//! passes the caller's region of the same name unless it passes regions
//! explicitly, `g[a: Region](..)`, which [`generics`] compiles by
//! specializing `g` to the caller's region names before checking.
//!
//! # Typing (checked by `check.rs` hooks into this module)
//!
//! * `RegionBox[r, T]` is represented as `RegionBox[eff [r: Region], T]`: its
//!   first argument is the region capability itself, so every existing
//!   capability rule applies to it. **[T-RegionScope]**: a region block whose
//!   result type mentions its own capability is rejected (E0791); this covers
//!   boxes, watermarks, closures that capture `r`, and tuples or results that
//!   contain any of them. A box therefore never outlives its block, and once
//!   the block ends no expression can name `r`, so no box can be read after
//!   its region ends.
//! * **[T-RegionAlloc]**: `r.box(e)` requires `r` in Σ and records `r` in the
//!   effect row; a function that allocates in `r` must declare `eff [r:
//!   Region]`, and the block discharges `r` from the enclosing row.
//! * Every access goes through the capability: a box of region `a` is
//!   rejected by an operation of region `b` (E0792), including through
//!   function parameters, whose region labels are instantiated per call.
//! * Modes (§15.2 "Substructural Modal Preservation"): `RegionBox[r, T]` has
//!   the mode of `T`. Copy payloads give copy handles that may alias freely
//!   (DAGs inside the region) and are read with `get` and written with `set`;
//!   affine and linear payloads give unique handles that are consumed by
//!   `take` (E0793, E0794). A linear payload must be taken before the region
//!   ends, by the ordinary linear exhaustion rule (E0302), and `rewind` is
//!   rejected while a linear box of the same region is live (E0795).
//! * Watermarks are linear and region-branded; they must be rewound or
//!   committed. A rewind needs a local checkpoint and proof that no value
//!   reachable afterwards depends on a discarded allocation (E0796).
//!
//! # Runtime
//!
//! Each region block owns a [`vesper_alloc::Region`] of one chunk bounded by
//! its capacity, and every backend charges it the same bytes (the native
//! layout size of each payload, `vesper.region.accounting/1` in [`store`]).
//! The evaluator keeps payload values beside their byte allocations; the
//! native JIT stores payloads of any layout (scalars, tuples, structs,
//! enums) word by word through the `vesper_region_*` calls in
//! [`native_runtime`]; object output (`vesper build`) defines the same calls
//! in generated code (`src/regions/aot_runtime.rs`) that needs only the C
//! library. All of them close the region when the block returns. Handles
//! that outlive their allocation by any path the static rules do not cover
//! are caught by region/serial checks and reported as runtime errors, never
//! as reads of reclaimed memory.
//!
//! # Model
//!
//! `lean/StrataRegions.lean` models the escape and lifetime rules for a
//! first-order fragment and proves soundness (well-typed programs never
//! touch a freed or foreign region) and escape freedom. It is a theorem
//! about that model, not about this checker.
use crate::ast::*;
use std::collections::BTreeMap;

pub use vesper_syntax::parser::{MAX_REGION_CAPACITY, REGION_EFFECT, REGION_MARKER};

/// `RegionBox[r, T]`.
pub const BOX_TYPE: &str = "RegionBox";
pub const REF_TYPE: &str = "RegionRef";
pub const SLICE_TYPE: &str = "RegionSlice";
pub const ARENA_TYPE: &str = "SlotArena";
pub const NODE_TYPE: &str = "NodeId";
pub(crate) const BOX_OPERATION: &str = "box";
pub(crate) const GET_OPERATION: &str = "get";
pub(crate) const SET_OPERATION: &str = "set";
pub(crate) const CHECKPOINT_OPERATION: &str = "checkpoint";
pub(crate) const REWIND_OPERATION: &str = "rewind";
pub(crate) const COMMIT_OPERATION: &str = "commit";
pub(crate) const USED_OPERATION: &str = "used";
pub(crate) const REF_OPERATION: &str = "ref";
pub(crate) const SLICE_OPERATION: &str = "slice";
pub(crate) const SLOTS_OPERATION: &str = "slots";
pub(crate) const AT_OPERATION: &str = "at";
pub(crate) const LEN_OPERATION: &str = "len";
pub(crate) const KEY_OPERATION: &str = "key";
pub(crate) const LOOKUP_OPERATION: &str = "lookup";
pub(crate) const REMOVE_OPERATION: &str = "remove";
pub(crate) const INSERT_OPERATION: &str = "insert";
pub(crate) const RUNTIME_SYMBOLS: usize = 12;
pub(crate) const OPEN_SYMBOL: &str = "vesper_region_open";
pub(crate) const CLOSE_SYMBOL: &str = "vesper_region_close";
pub(crate) const ALLOC_SYMBOL: &str = "vesper_region_alloc";
pub(crate) const ALLOC_LINEAR_SYMBOL: &str = "vesper_region_alloc_linear";
pub(crate) const LOAD_SYMBOL: &str = "vesper_region_load";
pub(crate) const STORE_SYMBOL: &str = "vesper_region_store";
pub(crate) const RELEASE_SYMBOL: &str = "vesper_region_release";
pub(crate) const REKEY_SYMBOL: &str = "vesper_region_rekey";
pub(crate) const CHECKPOINT_SYMBOL: &str = "vesper_region_checkpoint";
pub(crate) const REWIND_SYMBOL: &str = "vesper_region_rewind";
pub(crate) const COMMIT_SYMBOL: &str = "vesper_region_commit";
pub(crate) const USED_SYMBOL: &str = "vesper_region_used";
/// Collection handles name a word table: length, then checked child handles.
pub(crate) const LENGTH_WORD: u64 = 0;
pub(crate) const FIRST_ELEMENT: u64 = 1;
/// The sign bit is never set in a live handle. Removing an element rotates
/// its generation and reserves that handle in the table until insertion.
pub(crate) const VACANT: u64 = 1 << (u64::BITS - 1);
pub(crate) const INDEX_BITS: i64 = 21;
pub(crate) const INDEX_MASK: u64 = (1 << INDEX_BITS) - 1;
pub(crate) const INVALID_HANDLE: u64 = u64::MAX;
pub(crate) fn table_size(len: usize) -> usize {
    (len + FIRST_ELEMENT as usize) * store::SLOT_ALIGN
}

pub(crate) fn collection(name: &str) -> bool {
    matches!(name, SLICE_TYPE | ARENA_TYPE)
}

pub(crate) fn allocation_type(op: &str) -> Option<&'static str> {
    match op {
        BOX_OPERATION => Some(BOX_TYPE),
        REF_OPERATION => Some(REF_TYPE),
        SLICE_OPERATION => Some(SLICE_TYPE),
        SLOTS_OPERATION => Some(ARENA_TYPE),
        _ => None,
    }
}
/// `Watermark[r]`.
pub const WATERMARK_TYPE: &str = "Watermark";
/// Bound of a `region r { ... }` block without an explicit capacity.
pub const DEFAULT_CAPACITY: usize = 1 << 20;
pub(crate) const TAKE_OPERATION: &str = "take";

/// Region operations, in declaration order.
pub const OPERATIONS: [&str; 17] = [
    BOX_OPERATION,
    GET_OPERATION,
    SET_OPERATION,
    TAKE_OPERATION,
    CHECKPOINT_OPERATION,
    REWIND_OPERATION,
    COMMIT_OPERATION,
    USED_OPERATION,
    REF_OPERATION,
    SLICE_OPERATION,
    SLOTS_OPERATION,
    AT_OPERATION,
    LEN_OPERATION,
    KEY_OPERATION,
    LOOKUP_OPERATION,
    REMOVE_OPERATION,
    INSERT_OPERATION,
];

/// Declaration of the built-in effect, added to a module's World when the
/// module uses regions. Its operation signatures fix argument passing modes
/// for the Place IR; their types are placeholders that the checker replaces
/// with the generic region typing rules.
pub const PRELUDE: &str = include_str!("../packages/vesper-preludes/preludes/regions.ves");

/// Whether the World's `Region` effect is the built-in one (a module that
/// declares its own `effect Region` and uses no region syntax keeps it).
pub fn active(world: &crate::check::World) -> bool {
    world.effects.get(REGION_EFFECT).is_some_and(|d| {
        d.linear && d.generics.is_empty() && d.ops.iter().map(|f| f.name.as_str()).eq(OPERATIONS)
    })
}

/// Whether the module needs the built-in region prelude: it uses region
/// syntax or region types, or names `Region` in a row without declaring an
/// effect of that name itself.
pub fn needs_prelude(module: &Module) -> bool {
    let declares = module
        .items
        .iter()
        .any(|i| matches!(i, Item::Effect(e) if e.name == REGION_EFFECT));
    if !declares {
        return uses_regions(module);
    }
    module.items.iter().any(|item| match item {
        Item::Function(f) => f.body.as_ref().is_some_and(syntax_uses) || signature_types_use(f),
        Item::Impl { methods, .. } => methods
            .iter()
            .any(|f| f.body.as_ref().is_some_and(syntax_uses) || signature_types_use(f)),
        _ => false,
    })
}
fn signature_types_use(f: &Function) -> bool {
    fn handle_types(t: &Type) -> bool {
        match t {
            Type::Named(n, args) => is_handle_name(n) || args.iter().any(handle_types),
            Type::Tuple(ts) => ts.iter().any(handle_types),
            Type::Function { params, result, .. } => {
                params.iter().any(|(_, t)| handle_types(t)) || handle_types(result)
            }
            _ => false,
        }
    }
    handle_types(&f.result) || f.params.iter().any(|p| handle_types(&p.ty))
}
/// Region blocks in an expression.
fn syntax_uses(e: &Expr) -> bool {
    let mut found = false;
    visit_expr(e, &mut |e| {
        if let ExprKind::Handle { effect, ret, .. } = &e.kind {
            found |= block_capacity(effect, ret).is_some();
        }
    });
    found
}

/// Items of the built-in region prelude.
pub(crate) fn prelude() -> &'static [Item] {
    static ITEMS: std::sync::LazyLock<Vec<Item>> =
        std::sync::LazyLock::new(|| crate::parser::parse(PRELUDE).module.items);
    &ITEMS
}

/// The capacity of a region block, or `None` when the handler is not one.
pub fn block_capacity(effect: &Effect, ret: &Clause) -> Option<usize> {
    if effect.name != REGION_EFFECT {
        return None;
    }
    let [
        Pattern {
            kind: PatternKind::Bind(name),
            ..
        },
    ] = ret.pats.as_slice()
    else {
        return None;
    };
    let rest = name.strip_prefix(REGION_MARKER)?;
    if rest.is_empty() {
        return Some(DEFAULT_CAPACITY);
    }
    rest.strip_prefix(':')?.parse().ok()
}

/// Whether the module mentions regions anywhere, so that the built-in
/// [`REGION_EFFECT`] must be declared in its World.
pub fn uses_regions(module: &Module) -> bool {
    module.items.iter().any(|item| match item {
        Item::Function(f) => function_uses(f),
        Item::Impl { methods, .. } => methods.iter().any(function_uses),
        Item::Adt(a) => a
            .variants
            .iter()
            .flat_map(|v| &v.fields)
            .any(|f| type_uses(&f.ty)),
        Item::Effect(e) => e.ops.iter().any(function_uses),
        Item::Trait(_) | Item::Conformance(_) => false,
    })
}
fn function_uses(f: &Function) -> bool {
    effects_use(&f.effects)
        || type_uses(&f.result)
        || f.params.iter().any(|p| type_uses(&p.ty))
        || f.body.as_ref().is_some_and(expr_uses)
}
fn effects_use(e: &Effects) -> bool {
    e.instances
        .iter()
        .any(|e| e.name == REGION_EFFECT || e.args.iter().any(type_uses))
}
fn type_uses(t: &Type) -> bool {
    match t {
        Type::Named(n, args) => {
            is_handle_name(n)
                || (n == crate::tiled::TILED_SEQ_TYPE && args.len() == 2)
                || args.iter().any(type_uses)
        }
        Type::Tuple(ts) => ts.iter().any(type_uses),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => params.iter().any(|(_, t)| type_uses(t)) || type_uses(result) || effects_use(effects),
        Type::Row(e) => effects_use(e),
        Type::IntLiteral(_) | Type::Infer | Type::PartITerm(_) => false,
    }
}
fn expr_uses(e: &Expr) -> bool {
    let mut found = false;
    visit_expr(e, &mut |e| {
        found |= match &e.kind {
            ExprKind::Handle { effect, .. } => effect.name == REGION_EFFECT,
            ExprKind::Closure {
                params,
                result,
                effects,
                ..
            } => {
                effects_use(effects) || type_uses(result) || params.iter().any(|p| type_uses(&p.ty))
            }
            ExprKind::Block { statements, .. } => statements
                .iter()
                .any(|s| matches!(s, Statement::Let { ty, .. } if type_uses(ty))),
            ExprKind::Call { types, .. } => types.iter().any(type_uses),
            _ => false,
        };
    });
    found
}

/// Calls `f` on `e` and every nested expression, outermost first.
pub fn visit_expr(e: &Expr, f: &mut dyn FnMut(&Expr)) {
    f(e);
    match &e.kind {
        ExprKind::Literal(_) | ExprKind::Name(_) => {}
        ExprKind::Tuple(es) => es.iter().for_each(|e| visit_expr(e, f)),
        ExprKind::Struct { fields, .. } => fields.iter().for_each(|(_, e)| visit_expr(e, f)),
        ExprKind::Block { statements, tail } => {
            for s in statements {
                match s {
                    Statement::Let { value, .. } => visit_expr(value, f),
                    Statement::Expr(e) => visit_expr(e, f),
                }
            }
            if let Some(t) = tail {
                visit_expr(t, f);
            }
        }
        ExprKind::Call { callee, args, .. } => {
            visit_expr(callee, f);
            args.iter().for_each(|a| visit_expr(&a.expr, f));
        }
        ExprKind::Field(e, _) | ExprKind::Try(e) | ExprKind::Unary(_, e) => visit_expr(e, f),
        ExprKind::Index(a, b) | ExprKind::Binary(_, a, b) | ExprKind::Assign(_, a, b) => {
            visit_expr(a, f);
            visit_expr(b, f);
        }
        ExprKind::If {
            condition,
            then,
            otherwise,
        } => {
            visit_expr(condition, f);
            visit_expr(then, f);
            if let Some(o) = otherwise {
                visit_expr(o, f);
            }
        }
        ExprKind::Match { value, arms } => {
            visit_expr(value, f);
            arms.iter().for_each(|(_, e)| visit_expr(e, f));
        }
        k @ (ExprKind::Loop(_)
        | ExprKind::For { .. }
        | ExprKind::Range { .. }
        | ExprKind::Break(_)
        | ExprKind::Continue
        | ExprKind::Return(_)) => {
            for c in k.control_children().into_iter().flatten() {
                visit_expr(c, f);
            }
        }
        ExprKind::Closure { body, .. } => visit_expr(body, f),
        ExprKind::Handle {
            state,
            body,
            ret,
            ops,
            ..
        } => {
            if let Some((_, s)) = state {
                visit_expr(s, f);
            }
            visit_expr(body, f);
            visit_expr(&ret.body, f);
            ops.iter().for_each(|c| visit_expr(&c.body, f));
        }
    }
}

// ----- type representation ---------------------------------------------------

/// The capability argument `eff [label: Region]` of a region type.
pub fn region_row(label: &str) -> Type {
    Type::Row(Effects {
        instances: vec![Effect {
            label: Some(label.into()),
            name: REGION_EFFECT.into(),
            args: vec![],
        }],
        tail: None,
    })
}
/// `RegionBox[label, payload]`.
pub fn box_type(label: &str, payload: Type) -> Type {
    Type::Named(BOX_TYPE.into(), vec![region_row(label), payload])
}
/// `Watermark[label]`.
pub fn watermark_type(label: &str) -> Type {
    Type::Named(WATERMARK_TYPE.into(), vec![region_row(label)])
}
/// The capability label of a normalized region argument.
pub fn row_label(t: &Type) -> Option<&str> {
    match t {
        Type::Row(Effects {
            instances,
            tail: None,
        }) => match instances.as_slice() {
            [
                Effect {
                    label: Some(l),
                    name,
                    args,
                },
            ] if name == REGION_EFFECT && args.is_empty() => Some(l),
            _ => None,
        },
        _ => None,
    }
}
/// `(region label, payload)` of a dereferenceable box or reference.
pub fn box_parts(t: &Type) -> Option<(&str, &Type)> {
    matches!(t.name(), BOX_TYPE | REF_TYPE)
        .then(|| payload_parts(t))
        .flatten()
}
/// Normalized, region-branded storage. A watermark carries no payload.
pub fn payload_parts(t: &Type) -> Option<(&str, &Type)> {
    match t {
        Type::Named(n, args) if is_payload_name(n) => match args.as_slice() {
            [r, payload] => Some((row_label(r)?, payload)),
            _ => None,
        },
        _ => None,
    }
}
/// The region label of a normalized `Watermark`.
pub fn watermark_label(t: &Type) -> Option<&str> {
    handle_label(t, WATERMARK_TYPE)
}
fn handle_label<'a>(t: &'a Type, name: &str) -> Option<&'a str> {
    match t {
        Type::Named(n, args) if n == name => match args.as_slice() {
            [r] => row_label(r),
            _ => None,
        },
        _ => None,
    }
}
/// Region handle types are one machine word in every backend.
pub fn is_handle_type(t: &Type) -> bool {
    matches!(t, Type::Named(n, _) if is_handle_name(n))
}
pub fn is_handle_name(n: &str) -> bool {
    is_payload_name(n) || matches!(n, WATERMARK_TYPE | NODE_TYPE)
}
pub fn is_payload_name(n: &str) -> bool {
    matches!(n, BOX_TYPE | REF_TYPE | SLICE_TYPE | ARENA_TYPE)
}

/// Rewrites source region arguments (`RegionBox[r, T]`, `Watermark[r]`,
/// where `r` is a lexical capability label) to their capability form, using
/// `labels` from source labels to capability identities. Other types are
/// unchanged; an unknown label is left in source form and rejected by
/// [`validate_type`].
pub fn normalize(t: &Type, labels: &BTreeMap<String, String>) -> Type {
    match t {
        Type::Named(n, args) if is_handle_name(n) => {
            let mut args: Vec<Type> = args.iter().map(|t| normalize(t, labels)).collect();
            if let Some(cap) = args
                .first()
                .and_then(source_name)
                .and_then(|l| labels.get(l))
            {
                args[0] = region_row(cap);
            }
            Type::Named(n.clone(), args)
        }
        Type::Named(n, args) if n == crate::tiled::TILED_SEQ_TYPE && args.len() == 2 => {
            let mut args: Vec<Type> = args.iter().map(|t| normalize(t, labels)).collect();
            if let Some(cap) = args
                .get(1)
                .and_then(source_name)
                .and_then(|l| labels.get(l))
            {
                args[1] = region_row(cap);
            }
            Type::Named(n.clone(), args)
        }
        Type::Named(n, args) => Type::Named(
            n.clone(),
            args.iter().map(|t| normalize(t, labels)).collect(),
        ),
        Type::Tuple(ts) => Type::Tuple(ts.iter().map(|t| normalize(t, labels)).collect()),
        Type::Function {
            params,
            result,
            effects,
            mode,
        } => Type::Function {
            params: params
                .iter()
                .map(|(p, t)| (*p, normalize(t, labels)))
                .collect(),
            result: Box::new(normalize(result, labels)),
            effects: normalize_effects(effects, labels),
            mode: *mode,
        },
        Type::Row(effects) => Type::Row(normalize_effects(effects, labels)),
        _ => t.clone(),
    }
}

fn normalize_effects(row: &Effects, labels: &BTreeMap<String, String>) -> Effects {
    let mut row = row.clone();
    for effect in &mut row.instances {
        for arg in &mut effect.args {
            *arg = normalize(arg, labels);
        }
    }
    row
}

/// A region argument as written in source: the parser reads the lower-case
/// `r` of `RegionBox[r, T]` as a row variable (or, in other positions, as a
/// type name).
fn source_name(t: &Type) -> Option<&str> {
    match t {
        Type::Named(l, a) if a.is_empty() => Some(l),
        Type::Row(Effects {
            instances,
            tail: Some(l),
        }) if instances.is_empty() => Some(l),
        _ => None,
    }
}

/// Validates a region type; `None` when `t` is not one.
pub fn validate_type(t: &Type, span: Span) -> Option<Vec<Diagnostic>> {
    let Type::Named(n, args) = t else {
        return None;
    };
    if n == crate::tiled::TILED_SEQ_TYPE && args.len() == 2 {
        let mut out = vec![];
        if row_label(&args[1]).is_none() {
            out.push(
                Diagnostic::new(
                    "E0797",
                    format!(
                        "the second argument of {n} must name a region capability in scope, found {}",
                        display(&args[1])
                    ),
                    span,
                )
                .with_help("bind one with `region r { ... }` or declare `eff [r: Region]`"),
            );
        }
        return Some(out);
    }
    if !is_handle_name(n) {
        return None;
    }
    let arity = if is_payload_name(n) { 2 } else { 1 };
    let mut out = vec![];
    if args.len() != arity {
        out.push(
            Diagnostic::new(
                "E0797",
                format!("{n} expects {arity} type arguments, found {}", args.len()),
                span,
            )
            .with_help(if is_payload_name(n) {
                "supply the region label followed by the payload type"
            } else if n == NODE_TYPE {
                "write NodeId[r] for a slot key in region r"
            } else {
                "write Watermark[r] for a checkpoint of region r"
            }),
        );
    } else if row_label(&args[0]).is_none() {
        out.push(
            Diagnostic::new(
                "E0797",
                format!(
                    "the first argument of {n} must name a region capability in scope, found {}",
                    display(&args[0])
                ),
                span,
            )
            .with_help("bind one with `region r { ... }` or declare `eff [r: Region]`"),
        );
    }
    Some(out)
}

/// Readable rendering of a type with region capabilities.
pub fn display(t: &Type) -> String {
    if let Some(label) = row_label(t) {
        return source_label(label);
    }
    if let Some(name) = source_name(t).filter(|_| matches!(t, Type::Row(_))) {
        return name.into();
    }
    match t {
        Type::Named(n, args) if !args.is_empty() => format!(
            "{n}[{}]",
            args.iter().map(display).collect::<Vec<_>>().join(", ")
        ),
        Type::Tuple(ts) => format!(
            "({})",
            ts.iter().map(display).collect::<Vec<_>>().join(", ")
        ),
        _ => t.to_string(),
    }
}
/// Human-readable name of a capability identity.
fn source_label(label: &str) -> String {
    if let Some(start) = label.strip_prefix("$cap") {
        format!("region@{start}")
    } else if let Some(rest) = label.strip_prefix("$fncap:") {
        let (function, _) = rest.rsplit_once(':').unwrap_or((rest, ""));
        format!("region of {function}")
    } else if label.starts_with('$') {
        "region".into()
    } else {
        label.into()
    }
}

/// Whether either side of a type mismatch involves regions, with a
/// region-specific diagnostic when it does.
pub fn mismatch(expected: &Type, actual: &Type, span: Span) -> Option<Diagnostic> {
    fn mentions(t: &Type) -> bool {
        match t {
            Type::Named(n, args) => {
                is_handle_name(n)
                    || (n == crate::tiled::TILED_SEQ_TYPE && args.len() == 2)
                    || args.iter().any(mentions)
            }
            Type::Tuple(ts) => ts.iter().any(mentions),
            _ => false,
        }
    }
    if !mentions(expected) && !mentions(actual) {
        return None;
    }
    let cross = matches!(
        (payload_parts(expected), payload_parts(actual)),
        (Some((a, _)), Some((b, _))) if a != b
    ) || matches!(
        (handle_label(expected, NODE_TYPE), handle_label(actual, NODE_TYPE)),
        (Some(a), Some(b)) if a != b
    ) || matches!(
        (watermark_label(expected), watermark_label(actual)),
        (Some(a), Some(b)) if a != b
    ) || matches!(
        (
            crate::tiled::seq_region_label(expected),
            crate::tiled::seq_region_label(actual)
        ),
        (Some(a), Some(b)) if a != b
    );
    Some(if cross {
        Diagnostic::new(
            "E0792",
            format!(
                "expected {}, found {}: a region reference belongs to the region that allocated it",
                display(expected),
                display(actual)
            ),
            span,
        )
    } else {
        Diagnostic::new(
            "E0200",
            format!("expected {}, found {}", display(expected), display(actual)),
            span,
        )
    })
}

// ----- post-check flow rule ---------------------------------------------------

/// Require a local proof for every rewind, including callees and closures.
pub fn check_world(world: &crate::check::World) -> Vec<Diagnostic> {
    if !active(world) {
        return vec![];
    }
    let mut out = vec![];
    for f in world.functions.values() {
        if let Some(body) = &f.body {
            let mut proven = std::collections::BTreeSet::new();
            visit_expr(body, &mut |e| {
                if let ExprKind::Block { statements, tail } = &e.kind {
                    rewind_flow(world, statements, tail.as_deref(), &mut proven, &mut out);
                }
                if let Some((REWIND_OPERATION, _)) = mark_operation(world, e)
                    && !proven.contains(&e.span.start)
                {
                    out.push(Diagnostic::new("E0796",
                        "rewind requires a checkpoint acquired and consumed directly in the same block",
                        e.span.clone()));
                }
            });
        }
    }
    out
}
fn ty_of<'a>(world: &'a crate::check::World, e: &Expr) -> Option<&'a Type> {
    world.types.get(&(e.span.start, e.span.end))
}
fn mark_operation<'a>(world: &crate::check::World, e: &'a Expr) -> Option<(&'a str, &'a Expr)> {
    let ExprKind::Call { callee, args, .. } = &e.kind else {
        return None;
    };
    let ExprKind::Field(_, op) = &callee.kind else {
        return None;
    };
    let [arg] = args.as_slice() else { return None };
    watermark_label(ty_of(world, &arg.expr)?)?;
    Some((op, &arg.expr))
}

/// A cut in a lexical block. Values created between the cut and the rewind
/// that can reach the region are treated as young unless proven aliases of
/// an older binding. Reject writes through which they could escape the cut.
#[cfg_attr(test, derive(Clone))]
struct Cut {
    cap: Effect,
    young: std::collections::BTreeSet<String>,
    writes: Vec<Span>,
}

impl Cut {
    fn branded(&self, world: &crate::check::World, value: &Expr) -> bool {
        ty_of(world, value).is_some_and(|ty| crate::check::contains_capability(ty, &self.cap))
    }

    fn observe(&mut self, world: &crate::check::World, value: &Expr) {
        visit_expr(value, &mut |e| {
            // A pure closure can retain a handle without reading through
            // it. Its function type then hides the brand, even if that
            // closure later escapes inside an otherwise plain aggregate.
            if let ExprKind::Closure { body, .. } = &e.kind
                && !self.branded(world, e)
            {
                let free = crate::check::free_names(e);
                let mut captures = false;
                visit_expr(body, &mut |use_site| {
                    if let ExprKind::Name(name) = &use_site.kind
                        && free.contains(name)
                        && self.branded(world, use_site)
                    {
                        captures = true;
                    }
                });
                if captures {
                    self.writes.push(e.span.clone());
                }
            }
            let can_escape = match &e.kind {
                ExprKind::Assign(_, _, rhs) => self.branded(world, rhs),
                ExprKind::Call { callee, args, .. } => {
                    let stores = matches!(&callee.kind, ExprKind::Field(_, op)
                        if matches!(op.as_str(), SET_OPERATION | INSERT_OPERATION));
                    // A closure may already capture an older cell. Method
                    // receivers can carry an implicit mutable borrow.
                    let captured = self.branded(world, callee)
                        && !matches!(&callee.kind, ExprKind::Name(n) if world.functions.contains_key(n))
                        && !matches!(callee.kind, ExprKind::Field(..));
                    let receiver = matches!(&callee.kind, ExprKind::Field(object, _) if self.branded(world, object));
                    captured
                        || args.iter().enumerate().any(|(i, a)| {
                            if !self.branded(world, &a.expr) {
                                return false;
                            }
                            // An inout call may replace its argument. A callee
                            // receiving a handle to branded storage may also
                            // mutate that storage through the region capability.
                            a.pass == Pass::Inout
                                || receiver
                                || (stores && i + 1 == args.len())
                                || (matches!(callee.kind, ExprKind::Name(_))
                                    && ty_of(world, &a.expr)
                                        .is_some_and(|t| contains_storage_of(t, &self.cap)))
                        })
                }
                ExprKind::Handle {
                    state: Some((_, init)),
                    ..
                } => self.branded(world, init),
                _ => false,
            };
            if can_escape {
                self.writes.push(e.span.clone());
            }
        });
    }

    // All pattern components see the same pre-binding scope.
    fn bindings(
        &self,
        world: &crate::check::World,
        pat: &Pattern,
        value: &Expr,
        out: &mut Vec<(String, bool)>,
    ) {
        if let (PatternKind::Tuple(ps), ExprKind::Tuple(vs)) = (&pat.kind, &value.kind) {
            for (p, v) in ps.iter().zip(vs) {
                self.bindings(world, p, v, out);
            }
            return;
        }
        let young = match &value.kind {
            ExprKind::Name(source) => self.young.contains(source),
            _ => self.branded(world, value),
        };
        out.extend(pattern_binds(pat).into_iter().map(|name| (name, young)));
    }

    fn bind(&mut self, world: &crate::check::World, pat: &Pattern, value: &Expr) {
        let mut bindings = Vec::new();
        self.bindings(world, pat, value, &mut bindings);
        // Shadow the old scope before installing any component. If the
        // pattern repeats a name, keep every possible young origin, as
        // Stage 2 does when it appends the pending rows in rewind.ves.
        for (name, _) in &bindings {
            self.young.remove(name);
        }
        self.young.extend(
            bindings
                .into_iter()
                .filter_map(|(name, young)| young.then_some(name)),
        );
    }
}

fn contains_storage_of(t: &Type, cap: &Effect) -> bool {
    if let Some((_, payload)) = payload_parts(t) {
        return crate::check::contains_capability(payload, cap);
    }
    match t {
        Type::Tuple(ts) | Type::Named(_, ts) => ts.iter().any(|t| contains_storage_of(t, cap)),
        Type::Function { .. } => crate::check::contains_capability(t, cap),
        _ => false,
    }
}

fn rewind_flow(
    world: &crate::check::World,
    statements: &[Statement],
    tail: Option<&Expr>,
    proven: &mut std::collections::BTreeSet<usize>,
    out: &mut Vec<Diagnostic>,
) {
    let mut marks: BTreeMap<String, Cut> = BTreeMap::new();
    let mut dead: BTreeMap<String, Span> = BTreeMap::new();
    let report = |e: &Expr, dead: &BTreeMap<String, Span>, out: &mut Vec<Diagnostic>| {
        if dead.is_empty() {
            return;
        }
        let used = crate::check::free_names(e);
        for (name, rewind) in dead {
            if used.contains(name) {
                out.push(
                    Diagnostic::new(
                        "E0796",
                        format!(
                            "region box '{name}' is used after a rewind discarded its allocation"
                        ),
                        e.span.clone(),
                    )
                    .with_related(rewind.clone(), "rewound past the allocation here")
                    .with_help(
                        "read the value before rewinding, or allocate it before the checkpoint",
                    ),
                );
            }
        }
    };
    let values = statements
        .iter()
        .map(|s| match s {
            Statement::Let { pat, value, .. } => (Some(pat), value),
            Statement::Expr(e) => (None, e),
        })
        .chain(tail.map(|e| (None, e)));
    for (pat, e) in values {
        report(e, &dead, out);
        let operation = mark_operation(world, e);
        if let Some((COMMIT_OPERATION, arg)) = operation
            && let ExprKind::Name(mark) = &arg.kind
        {
            marks.remove(mark);
        }
        if let Some((REWIND_OPERATION, arg)) = operation
            && let ExprKind::Name(mark) = &arg.kind
            && let Some(cut) = marks.remove(mark)
        {
            proven.insert(e.span.start);
            #[cfg(test)]
            proof::record_cut(&cut);
            for write in cut.writes {
                out.push(
                    Diagnostic::new(
                        "E0796",
                        "a write may retain a post-checkpoint region handle",
                        write,
                    )
                    .with_related(e.span.clone(), "rewind discards this storage"),
                );
            }
            for name in cut.young {
                dead.insert(name, e.span.clone());
            }
        }
        for cut in marks.values_mut() {
            cut.observe(world, e);
            if let Some(pat) = pat {
                cut.bind(world, pat, e);
            }
        }
        let Some(pat) = pat else { continue };
        for n in pattern_binds(pat) {
            dead.remove(&n);
            marks.remove(&n);
        }
        if let PatternKind::Bind(name) = &pat.kind
            && let Some(label) = ty_of(world, e).and_then(watermark_label)
            && let ExprKind::Call { callee, .. } = &e.kind
            && matches!(&callee.kind, ExprKind::Field(_, op) if op == CHECKPOINT_OPERATION)
        {
            marks.insert(
                name.clone(),
                Cut {
                    cap: Effect {
                        label: Some(label.into()),
                        name: REGION_EFFECT.into(),
                        args: vec![],
                    },
                    young: Default::default(),
                    writes: vec![],
                },
            );
        }
    }
}
pub(crate) fn pattern_binds(p: &Pattern) -> Vec<String> {
    match &p.kind {
        PatternKind::Bind(n) => vec![n.clone()],
        PatternKind::Tuple(ps) => ps.iter().flat_map(pattern_binds).collect(),
        PatternKind::Constructor { fields, .. } => {
            fields.iter().flat_map(|(_, p)| pattern_binds(p)).collect()
        }
        PatternKind::Wild | PatternKind::Literal(_) | PatternKind::Range { .. } => vec![],
    }
}

pub mod generics;
pub mod native_runtime;
#[cfg(test)]
pub(crate) mod proof;
pub mod store;
