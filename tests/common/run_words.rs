//! The input of `@vesper/run` (packages/vesper-run, the `vesper run`
//! evaluator in Vesper; claim #2053) and its result, shared by
//! tests/self_host_run.rs and the hybrid build's `run` swap
//! (crates/vesper-hybrid/src/swap/run.rs).
//!
//! [`program`] builds the program `Runtime::run` evaluates (the drop
//! lowering, then the IR optimizer when `optimize`); [`run_input`] writes
//! check-data's names, types and world, the program section of
//! `ir_words::program_input`, then the fuel and the entry's name index;
//! [`decode`] reads the status and text back.
#![allow(dead_code)]

use super::ir_words::{Tables, encodable_with};
use std::collections::BTreeSet;
use vesper::check::World;
use vesper::ir::Program;

/// The package's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The value's `Display` text: `Runtime::run`'s `Ok`.
    Value(String),
    /// `Runtime::run`'s `Err`.
    Error(String),
    /// The machine does not run this program yet; the Rust evaluator
    /// must. The text says what it lacks.
    Declined(String),
}

/// The world-level features the Vesper machine does not model, which the
/// Rust evaluator reads from the world rather than the program: the generated
/// `Pinned[T]` of a `.vsys` import, whose `address` the evaluator refuses
/// (foreign memory). A source `Pinned` is an ordinary struct, and element
/// views (§13) are lent by the machine as sequence element places. `None`
/// when the program may run.
pub fn world_declines(world: &World) -> Option<&'static str> {
    if world.adts.get("Pinned").is_some_and(|a| a.span == (0..0)) {
        Some("generated pinned buffers")
    } else {
        None
    }
}

/// The program `Runtime::run` evaluates (`Runtime::new` and
/// `run_execution`), or the optimizer's error, which `run` returns.
pub fn program(world: &World, optimize: bool) -> Result<Program, String> {
    let mut program = vesper::ffi_lowering::drops::lower_world(world);
    if optimize {
        vesper::ir_opt::optimize(world, &mut program)?;
    }
    call_constant_functions(world, &mut program);
    Ok(program)
}

/// A read of a constant table is a call of `$table$` + the constant
/// function, which `Runtime` answers from the world's table bytes (a copy
/// table) or by calling the function. The machine calls the function: its
/// lowered body joins the program, and each such call names it directly.
fn call_constant_functions(world: &World, program: &mut Program) {
    use vesper::ir::Op;
    vesper::ir::include_wasm_table_initializers(world, program);
    let present: BTreeSet<String> = program.functions.keys().cloned().collect();
    for function in program.functions.values_mut() {
        for block in &mut function.blocks {
            for instruction in &mut block.instructions {
                let Op::Call { callee, .. } = &mut instruction.op else {
                    continue;
                };
                if let Some(constant) = vesper::arrays::table_function(callee)
                    && present.contains(&constant)
                {
                    *callee = constant;
                }
            }
        }
    }
}

/// The package's input, or `None` when the world or the program has a
/// type the check-data format cannot encode.
pub fn run_input(world: &World, program: &Program, entry: &str, fuel: u64) -> Option<Vec<u8>> {
    if !encodable_with(world, program, true) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();
    let entry = t.enc.name(entry);
    let sites = sites(world, program, &mut t);
    let mut tail = t.section();
    let world_words = t.enc.world(world);
    tail.push(fuel);
    tail.push(entry);
    tail.extend(sites);
    Some(t.enc.finish(&world_words, &tail))
}

// Site kinds of the effect table.
const SITE_HANDLE: u64 = 1;
const SITE_EFFECT_CALL: u64 = 2;
const SITE_TRY: u64 = 3;
const SITE_CLOSURE: u64 = 4;
const SITE_DYN_CALL: u64 = 5;
const SITE_STUB_CALL: u64 = 6;
const SITE_BOX: u64 = 7;
const SITE_ELEMENT_BIND: u64 = 8;
// A vector operation (`Op::Vector`): the intrinsic, its operation code, the
// lane type and count, the result's, the literal lane indices; or, with
// `SITE_VECTOR_IO`, a vector load or store of a sequence (`SeqOp::Vector`).
const SITE_VECTOR: u64 = 9;
const SITE_VECTOR_IO: u64 = 10;
// A boxed object whose vtable the world lacks (`Runtime` fails the box).
const BOX_UNRESOLVED: u64 = u64::MAX;
// An element view's `Some(..)` pattern that is neither a binding nor `_`.
const ELEMENT_VIEW_OTHER: u64 = u64::MAX;
// How a call hands a `dyn` parameter its vtable: unresolved (the machine
// declines), forwarded from the caller's own `dyn` parameter, a vtable of
// the table after the atomics, or the vtable of a lent boxed object (the
// machine declines).
const DYN_UNRESOLVED: u64 = 0;
const DYN_FORWARD: u64 = 1;
const DYN_VTABLE: u64 = 2;
const DYN_BOXED: u64 = 3;
// Handle flags: the expression has a type (a `Frame::Coerce`); a state;
// the state initializer (a `$handler_init` name at span 0..0) has a type.
const FLAG_COERCE: u64 = 1;
const FLAG_STATE: u64 = 2;
const FLAG_INIT_COERCE: u64 = 4;
// Pattern words besides `name + 1`: `_`, and any other pattern.
const PAT_WILD: u64 = 0;
const PAT_OTHER: u64 = u64::MAX;
// A return pattern word for a pair `(a, b)` of `_` or bindings, whose two
// words follow (otherwise both 0).
const PAT_PAIR: u64 = u64::MAX - 1;

/// The effect table after the entry: what `Runtime` reads from the AST and
/// the world at a handler, an effect operation call or a `?`, which the
/// program section does not carry.
///
/// ```text
/// overflow-key+1  runtime-error-key+1      the primitive failures' Fail keys
/// n, then per site: instruction (global index), kind, then
///   handle:  effect label+1 instance-key+1 coerce static-key region-capacity
///            free-count free-name... body-fn+1
///            ret-fn+1 ret-pattern ret-first ret-second
///            op-count (op clause-fn+1 pattern-count pattern...)...
///   effect call: effect op instance-key+1 label+1 region-op payload-size+1
///   try:     instance-key+1
///   element view bind: base value, index value, name+1 (0 for `_`)
///   box:     vtable index (a boxed object's vtable; `u64::MAX` when unresolved)
///   dyn call, stub call: see `dyn_call_row`
///   closure: coerce free-count free-name... body-fn+1 param-count
/// canonical-nans  flush-count flush-instruction...
/// atomic-count (function-name code)...
/// vtable-count, per vtable: slot-count, slot function name...
/// ```
///
/// A pattern word is 0 for `_`, name + 1 for a binding, or `u64::MAX` for
/// any other pattern (the machine declines it); a return pattern may also be
/// `u64::MAX - 1` for a pair. A function word is 0 when
/// the body was not lowered (it would run as an AST expression).
///
/// A region block's capacity in bytes is 0 for any other handler. A region
/// operation (the built-in `Region` effect, `regions::active`) is its index
/// in `regions::OPERATIONS` + 1, else 0; its payload size + 1 is the native
/// layout size of `T` in the call's `RegionBox[r, T]` result type, or 0
/// when that type does not fix it (the machine then sizes the value, as
/// `region_payload_size` does).
///
/// The float modes follow (`FloatMode`): 1 when the program canonicalises
/// NaN results (DetFloat), then the instructions (global indices) whose
/// span is inside `eff [ConstDenorm]` code, whose float operations flush
/// subnormals.
fn sites(world: &World, program: &Program, t: &mut Tables) -> Vec<u64> {
    use vesper::ast::{ExprKind, PatternKind};
    use vesper::ir::Op;
    use vesper::numeric::instance_key;
    use vesper::seq::SeqOp;
    let named = |n: &str| vesper::ast::Type::Named(n.into(), vec![]);
    let mut out = vec![];
    for ty in ["ArithOverflow", "RuntimeError"] {
        let key = instance_key("Fail", &[named(ty)]).map(|k| t.enc.name(&k) + 1);
        out.push(key.unwrap_or(0));
    }
    let mut rows = vec![];
    // The vtables the `dyn` call rows name: their slot functions.
    let mut vtabs: Vec<Vec<u64>> = vec![];
    let mut global = 0u64;
    for f in program.functions.values() {
        for b in &f.blocks {
            for i in &b.instructions {
                let at = global;
                global += 1;
                match &i.op {
                    Op::Handle { expr, .. } => {
                        let ExprKind::Handle {
                            effect,
                            state,
                            body,
                            ret,
                            ops,
                        } = &expr.kind
                        else {
                            continue;
                        };
                        let mut row = vec![at, SITE_HANDLE];
                        row.push(t.enc.name(&effect.name));
                        row.push(t.enc.opt_name(&effect.label));
                        row.push(
                            instance_key(&effect.name, &effect.args)
                                .map_or(0, |k| t.enc.name(&k) + 1),
                        );
                        // `Control::Eval` pushes a `Frame::Coerce` when the
                        // expression has a type (one more step); a state
                        // handler also evaluates its initializer.
                        let coerce = world.types.contains_key(&(expr.span.start, expr.span.end));
                        let mut flags = 0;
                        if coerce {
                            flags |= FLAG_COERCE;
                        }
                        if state.is_some() {
                            flags |= FLAG_STATE;
                        }
                        if world.types.contains_key(&(0, 0)) {
                            flags |= FLAG_INIT_COERCE;
                        }
                        row.push(flags);
                        row.push(t.enc.name(&format!("$static:$cap{}", expr.span.start)));
                        let capacity = if vesper::regions::active(world) {
                            vesper::regions::block_capacity(effect, ret)
                        } else {
                            None
                        };
                        row.push(capacity.map_or(0, |c| c as u64));
                        let mut free = vesper::check::clause_free_names(ret);
                        for op in ops {
                            free.extend(vesper::check::clause_free_names(op));
                        }
                        row.push(free.len() as u64);
                        for n in &free {
                            row.push(t.enc.name(n));
                        }
                        let mut lowered = |kind: &str, e: &vesper::ast::Expr| {
                            let name = vesper::ir::nested_name(kind, &e.span);
                            if program.functions.contains_key(&name) {
                                t.enc.name(&name) + 1
                            } else {
                                0
                            }
                        };
                        row.push(lowered("handler_body", body));
                        row.push(lowered("handler_clause", &ret.body));
                        let mut clause_fns = vec![];
                        for op in ops {
                            clause_fns.push(lowered("handler_clause", &op.body));
                        }
                        let pattern = |t: &mut Tables, p: &vesper::ast::Pattern| match &p.kind {
                            PatternKind::Wild => PAT_WILD,
                            PatternKind::Bind(n) => t.enc.name(n) + 1,
                            _ => PAT_OTHER,
                        };
                        match ret.pats.first().map(|p| &p.kind) {
                            Some(PatternKind::Tuple(pair))
                                if pair.len() == 2
                                    && pair.iter().all(|p| pattern(t, p) != PAT_OTHER) =>
                            {
                                let (first, second) = (pattern(t, &pair[0]), pattern(t, &pair[1]));
                                row.extend([PAT_PAIR, first, second]);
                            }
                            _ => {
                                let first = ret.pats.first().map_or(PAT_OTHER, |p| pattern(t, p));
                                row.extend([first, 0, 0]);
                            }
                        }
                        row.push(ops.len() as u64);
                        for (op, f) in ops.iter().zip(clause_fns) {
                            let name = t.enc.name(&op.name);
                            row.extend([name, f, op.pats.len() as u64]);
                            for p in &op.pats {
                                row.push(pattern(t, p));
                            }
                        }
                        rows.push(row);
                    }
                    Op::Bind { pattern, value } => {
                        // `Some(x)` of an element view's `try_get` (§13): `x` names
                        // the element in its sequence.
                        if world.element_views.is_empty() {
                            continue;
                        }
                        let PatternKind::Constructor { name, fields, .. } = &pattern.kind else {
                            continue;
                        };
                        let (true, Some((_, inner))) = (name.ends_with("Some"), fields.first())
                        else {
                            continue;
                        };
                        let Some(def) = f
                            .blocks
                            .iter()
                            .flat_map(|b| &b.instructions)
                            .find(|d| d.dest == *value)
                        else {
                            continue;
                        };
                        let Op::Seq {
                            op: SeqOp::TryGet | SeqOp::Hoisted(vesper::seq::Access::TryGet),
                            args,
                        } = &def.op
                        else {
                            continue;
                        };
                        if !world
                            .element_views
                            .contains_key(&(def.span.start, def.span.end))
                        {
                            continue;
                        }
                        let (Some(base), Some(index)) = (args.first(), args.get(1)) else {
                            continue;
                        };
                        let bound = match &inner.kind {
                            PatternKind::Wild => 0,
                            PatternKind::Bind(n) => t.enc.name(n) + 1,
                            _ => ELEMENT_VIEW_OTHER,
                        };
                        rows.push(vec![
                            at,
                            SITE_ELEMENT_BIND,
                            u64::from(base.value),
                            u64::from(index.value),
                            bound,
                        ]);
                    }
                    Op::Vector { op, .. } => {
                        if let Some(words) = vector_site(op) {
                            let mut row = vec![at, SITE_VECTOR];
                            row.extend(words);
                            rows.push(row);
                        }
                    }
                    Op::Seq {
                        op: SeqOp::Vector(io),
                        ..
                    } => {
                        rows.push(vec![
                            at,
                            SITE_VECTOR_IO,
                            vector_elem_word(io.shape.elem),
                            u64::from(io.shape.lanes),
                            u64::from(io.store) | u64::from(io.masked) << 1,
                        ]);
                    }
                    Op::Fip { args, .. } => {
                        // A boxed object (§7.3) carries its vtable beside its value.
                        let Some(object) = vesper::dyn_trait::boxed_object(&i.ty) else {
                            continue;
                        };
                        let Some(actual) = args.first().and_then(|a| f.values.get(&a.value)) else {
                            continue;
                        };
                        if vesper::dyn_trait::is_object(actual) {
                            continue;
                        }
                        let index = world.dyn_objects.vtable(object, actual).map_or(
                            BOX_UNRESOLVED,
                            |vtable| {
                                let slots: Vec<u64> =
                                    vtable.methods.iter().map(|(m, _)| t.enc.name(m)).collect();
                                vtab_index(&mut vtabs, slots)
                            },
                        );
                        rows.push(vec![at, SITE_BOX, index]);
                    }
                    Op::Call { callee, .. }
                        if world.dyn_objects.params.contains_key(callee)
                            || world.dyn_objects.stubs.contains_key(callee) =>
                    {
                        rows.push(dyn_call_row(world, t, &mut vtabs, at, callee, &i.span));
                    }
                    Op::Call {
                        callee,
                        types,
                        capability,
                        ..
                    } if !world.functions.contains_key(callee) => {
                        let Some((effect, op)) = callee.split_once("::") else {
                            continue;
                        };
                        let key = instance_key(effect, types).map_or(0, |k| t.enc.name(&k) + 1);
                        // A labelled operation looks up its `$label:` key first.
                        let label = t.enc.opt_name(capability);
                        let region = effect == vesper::regions::REGION_EFFECT
                            && vesper::regions::active(world);
                        let region_op = vesper::regions::OPERATIONS
                            .iter()
                            .position(|o| region && *o == op)
                            .map_or(0, |p| p as u64 + 1);
                        let payload = vesper::regions::box_parts(&i.ty)
                            .and_then(|(_, ty)| vesper::layout::Layout::of(world, ty).ok())
                            .map_or(0, |l| l.size as u64 + 1);
                        let effect = t.enc.name(effect);
                        let op = t.enc.name(op);
                        rows.push(vec![
                            at,
                            SITE_EFFECT_CALL,
                            effect,
                            op,
                            key,
                            label,
                            region_op,
                            payload,
                        ]);
                    }
                    Op::Closure { expr, .. } => {
                        let ExprKind::Closure { params, body, .. } = &expr.kind else {
                            continue;
                        };
                        // `Control::Eval` of the closure: its `Frame::Coerce` when
                        // typed, the captured free names (not its parameters),
                        // and the lowered body `Runtime` calls.
                        let coerce = world.types.contains_key(&(expr.span.start, expr.span.end));
                        let mut row = vec![at, SITE_CLOSURE, u64::from(coerce)];
                        let free: Vec<_> = vesper::check::free_names(body)
                            .into_iter()
                            .filter(|n| !params.iter().any(|p| &p.name == n))
                            .collect();
                        row.push(free.len() as u64);
                        for n in &free {
                            row.push(t.enc.name(n));
                        }
                        let name = vesper::ir::nested_name("closure", &body.span);
                        row.push(if program.functions.contains_key(&name) {
                            t.enc.name(&name) + 1
                        } else {
                            0
                        });
                        row.push(params.len() as u64);
                        rows.push(row);
                    }
                    Op::Try(v) => {
                        let error = f.values.get(v).and_then(|ty| match ty {
                            vesper::ast::Type::Named(n, args)
                                if n == "Result" && args.len() == 2 =>
                            {
                                Some(args[1].clone())
                            }
                            _ => None,
                        });
                        let key = instance_key("Fail", &error.into_iter().collect::<Vec<_>>())
                            .map_or(0, |k| t.enc.name(&k) + 1);
                        rows.push(vec![at, SITE_TRY, key]);
                    }
                    _ => {}
                }
            }
        }
    }
    out.push(rows.len() as u64);
    for r in rows {
        out.extend(r);
    }
    out.push(u64::from(vesper::native::needs_nan_canonicalization(world)));
    let denorm = vesper::capability_effects::const_denorm_spans(world);
    let mut flush = vec![];
    let mut global = 0u64;
    for f in program.functions.values() {
        for b in &f.blocks {
            for i in &b.instructions {
                if vesper::capability_effects::flushes_subnormals(&denorm, &i.span) {
                    flush.push(global);
                }
                global += 1;
            }
        }
    }
    out.push(flush.len() as u64);
    out.extend(flush);
    // The atomic prelude's intercepted functions, each with its `AT_*` code
    // (packages/vesper-run/src/machine.ves).
    let atomics: Vec<_> = world
        .functions
        .keys()
        .filter_map(|name| {
            vesper::atomics::intercepted(world, name).map(|op| (name.clone(), atomic_code(op)))
        })
        .collect();
    out.push(atomics.len() as u64);
    for (name, code) in atomics {
        out.extend([t.enc.name(&name), code]);
    }
    out.push(vtabs.len() as u64);
    for vtab in vtabs {
        out.push(vtab.len() as u64);
        out.extend(vtab);
    }
    out
}

/// The `AT_*` code of an atomic operation.
fn atomic_code(op: vesper::atomics::AtomicOp) -> u64 {
    use vesper::atomics::AtomicOp as A;
    match op {
        A::Load => 1,
        A::Store => 2,
        A::Swap => 3,
        A::CompareExchange => 4,
        A::FetchAdd => 5,
        A::FetchSub => 6,
        A::FetchAnd => 7,
        A::FetchOr => 8,
        A::FetchXor => 9,
    }
}

/// The words `run_words` returns: a status, then the text.
pub fn decode(words: &[u64]) -> Answer {
    let status = words.first().copied().unwrap_or(2);
    let text = words.get(1..).map(text).unwrap_or_default();
    match status {
        0 => Answer::Value(text),
        1 => Answer::Error(text),
        _ => Answer::Declined(text),
    }
}

/// `put_text_words`'s text: a byte length, then the bytes eight per word.
fn text(words: &[u64]) -> String {
    let len = words.first().copied().unwrap_or(0) as usize;
    let mut bytes = Vec::with_capacity(len + 8);
    for w in &words[1..] {
        bytes.extend_from_slice(&w.to_le_bytes());
    }
    bytes.truncate(len);
    String::from_utf8_lossy(&bytes).into_owned()
}

/// The environment key of the vtable of the `dyn` parameter whose hidden
/// type parameter is `generic` (`runtime::dyn_key`).
fn dyn_key(generic: &str) -> String {
    format!("$static:$dyn:{generic}")
}

/// The index in the vtable table of the vtable with these slot functions.
fn vtab_index(vtabs: &mut Vec<Vec<u64>>, slots: Vec<u64>) -> u64 {
    let index = vtabs.iter().position(|v| *v == slots).unwrap_or_else(|| {
        vtabs.push(slots);
        vtabs.len() - 1
    });
    index as u64
}

/// The effect-table row of a call of a function with `dyn` parameters, or of
/// a vtable stub: what `Runtime::invoke_scoped` resolves at the call from
/// the call's type arguments (`world.calls`).
///
/// ```text
/// dyn call: n, then per `dyn` parameter in name order:
///           key+1 (`$static:$dyn:<hidden type parameter>`), how, argument
/// stub call: slot, receiver key + 1 (0 when the call has no receiver type)
/// ```
///
/// `how` is a `DYN_*` word: the argument is the caller's key (forward) or a
/// vtable's index in the table that ends the effect table.
fn dyn_call_row(
    world: &World,
    t: &mut Tables,
    vtabs: &mut Vec<Vec<u64>>,
    at: u64,
    callee: &str,
    span: &vesper::ast::Span,
) -> Vec<u64> {
    use vesper::ast::{Type, substitute};
    use vesper::dyn_trait::{is_boxed, is_dyn_generic, object};
    let vars = world.calls.get(&(span.start, span.end));
    if let Some((_, slot)) = world.dyn_objects.stubs.get(callee) {
        let receiver = vars
            .and_then(|v| v.get("$Self"))
            .map_or(0, |r| t.enc.name(&dyn_key(r.name())) + 1);
        return vec![at, SITE_STUB_CALL, *slot as u64, receiver];
    }
    let params = &world.dyn_objects.params[callee];
    let mut row = vec![at, SITE_DYN_CALL, params.len() as u64];
    for (generic, trait_ty) in params {
        row.push(t.enc.name(&dyn_key(generic)) + 1);
        let (how, argument) = match vars.and_then(|v| v.get(generic)) {
            Some(Type::Named(h, args)) if args.is_empty() && is_dyn_generic(h) => {
                (DYN_FORWARD, t.enc.name(&dyn_key(h)))
            }
            Some(actual) if is_boxed(actual) => (DYN_BOXED, 0),
            Some(actual) => {
                let object = object(substitute(trait_ty, vars.unwrap()));
                match world.dyn_objects.vtable(&object, actual) {
                    Some(vtable) => {
                        let slots: Vec<u64> =
                            vtable.methods.iter().map(|(m, _)| t.enc.name(m)).collect();
                        (DYN_VTABLE, vtab_index(vtabs, slots))
                    }
                    None => (DYN_UNRESOLVED, 0),
                }
            }
            None => (DYN_UNRESOLVED, 0),
        };
        row.extend([how, argument]);
    }
    row
}

// The lane type words of a vector site (machine.ves's `VE_*`).
fn vector_elem_word(elem: vesper::vector::Elem) -> u64 {
    use vesper::vector::Elem;
    match elem {
        Elem::U8 => 0,
        Elem::U32 => 1,
        Elem::U64 => 2,
        Elem::I64 => 3,
        Elem::F32 => 4,
        Elem::F64 => 5,
    }
}

/// The words after the site kind of a vector operation: the intrinsic's
/// code and operation code (vector.ves's `VI_*` and sub-operation codes),
/// the lane type word and count, the result's, the number of literal lane
/// indices and the indices. `IsaSupported` carries the host's answer.
/// `None` for the slice loads and stores, which are sequence operations.
fn vector_site(op: &vesper::vector::VectorOp) -> Option<Vec<u64>> {
    use vesper::vector::{
        BinOp, CmpOp, Conv, Intrinsic as I, MaskOp, ReduceOp, ShiftOp, UnaryOp, VectorOp,
    };
    let (intrinsic, shape, constants) = match op {
        VectorOp::IsaSupported(p) => {
            return Some(vec![
                24,
                u64::from(vesper::vector::host_enabled(*p)),
                0,
                0,
                0,
                0,
                0,
            ]);
        }
        VectorOp::Lanes {
            intrinsic,
            shape,
            constants,
        } => (*intrinsic, *shape, constants),
    };
    let bin = |o: BinOp| match o {
        BinOp::Add => 0,
        BinOp::Sub => 1,
        BinOp::Mul => 2,
        BinOp::Div => 3,
        BinOp::Min => 4,
        BinOp::Max => 5,
        BinOp::And => 6,
        BinOp::Or => 7,
        BinOp::Xor => 8,
        BinOp::SaturatingAdd => 9,
        BinOp::SaturatingSub => 10,
    };
    let mut target = shape;
    let (code, sub) = match intrinsic {
        I::Splat => (1, 0),
        I::From => (2, 0),
        I::Binary(o) => (3, bin(o)),
        I::Not => (4, 0),
        I::Unary(o) => (
            5,
            match o {
                UnaryOp::Sqrt => 0,
                UnaryOp::Abs => 1,
                UnaryOp::Neg => 2,
            },
        ),
        I::MulAdd => (6, 0),
        I::Convert(c) => {
            target = c.result(shape)?;
            (
                7,
                match c {
                    Conv::ToBits => 0,
                    Conv::FromBits => 1,
                    Conv::Widen => 2,
                    Conv::Narrow => 3,
                },
            )
        }
        I::Shift(o) => (
            8,
            match o {
                ShiftOp::Shl => 0,
                ShiftOp::Shr => 1,
            },
        ),
        I::Compare(o) => (
            9,
            match o {
                CmpOp::Eq => 0,
                CmpOp::Ne => 1,
                CmpOp::Lt => 2,
                CmpOp::Le => 3,
                CmpOp::Gt => 4,
                CmpOp::Ge => 5,
            },
        ),
        I::Select => (10, 0),
        I::MaskBinary(o) => (
            11,
            match o {
                MaskOp::And => 0,
                MaskOp::Or => 1,
                MaskOp::Xor => 2,
            },
        ),
        I::MaskNot => (12, 0),
        I::MaskCount => (13, 0),
        I::MaskBitmask => (14, 0),
        I::MaskAny => (15, 0),
        I::MaskAll => (16, 0),
        I::Reduce(o) => (
            17,
            bin(match o {
                ReduceOp::Add => BinOp::Add,
                ReduceOp::Xor => BinOp::Xor,
                ReduceOp::Or => BinOp::Or,
                ReduceOp::And => BinOp::And,
                ReduceOp::Min => BinOp::Min,
                ReduceOp::Max => BinOp::Max,
            }),
        ),
        I::Extract => (18, 0),
        I::Replace => (19, 0),
        I::Shuffle => (20, 0),
        I::LoadMasked => (21, 0),
        I::InBounds => (22, 0),
        I::Active => (23, 0),
        I::Load | I::Store | I::StoreMasked | I::IsaSupported => return None,
    };
    let mut words = vec![
        code,
        sub,
        vector_elem_word(shape.elem),
        u64::from(shape.lanes),
        vector_elem_word(target.elem),
        u64::from(target.lanes),
        constants.len() as u64,
    ];
    words.extend(constants.iter().map(|c| u64::from(*c)));
    Some(words)
}
