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
use std::collections::{BTreeMap, BTreeSet};
use vesper::check::World;
use vesper::ir::Program;

/// The package's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Answer {
    /// The value's `Display` text: `Runtime::run`'s `Ok`.
    Value(String),
    /// `Runtime::run`'s `Err`.
    Error(String),
    /// The machine does not run this program (an internal limit); the run
    /// fails. The text says what it lacks.
    Declined(String),
}

/// The generated pinned-buffer type of a `.vsys` import and its `address`
/// method (`ffi_lowering::types::PINNED_TYPE`, `PINNED_ADDRESS`).
const PINNED_TYPE: &str = "Pinned";
const PINNED_ADDRESS: &str = "Pinned::address";

/// Whether `world` carries the generated `Pinned[T]` (declared with an empty
/// span); a source `Pinned` is an ordinary struct.
fn generated_pinned(world: &World) -> bool {
    world
        .adts
        .get(PINNED_TYPE)
        .is_some_and(|a| a.span == (0..0))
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
const SITE_TILED: u64 = 9;
// The `TiledOp`s the machine runs, in a tiled site's code word. (`load_tile_vec`
// builds a vector, so it has no site and the machine declines it.)
const TILED_NEW: u64 = 1;
const TILED_WITH_CAPACITY: u64 = 2;
const TILED_WITH_REGION: u64 = 3;
const TILED_LEN: u64 = 4;
const TILED_TILE_COUNT: u64 = 5;
const TILED_PUSH: u64 = 6;
const TILED_GET: u64 = 7;
const TILED_SET: u64 = 8;
const TILED_COL_GET: u64 = 9;
const TILED_COL_SET: u64 = 10;
const TILED_LOAD_TILE_VEC: u64 = 11;
// A vector operation (`Op::Vector`): the intrinsic, its operation code, the
// lane type and count, the result's, the literal lane indices; or, with
// `SITE_VECTOR_IO`, a vector load or store of a sequence (`SeqOp::Vector`).
const SITE_VECTOR: u64 = 10;
const SITE_VECTOR_IO: u64 = 11;
// A call of the generated `Pinned::address`, which the evaluator refuses.
const SITE_FOREIGN_MEMORY: u64 = 12;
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
///   tiled:   code adt field+1 tile-width row-charge-bytes region-label+1
///   box:     vtable index (a boxed object's vtable; `u64::MAX` when unresolved)
///   dyn call, stub call: see `dyn_call_row`
///   closure: coerce free-count free-name... body-fn+1 param-count
/// canonical-nans  flush-count flush-instruction...
/// atomic-count (function-name code)...
/// vtable-count, per vtable: slot-count, slot function name...
/// slot-label-function-count, per function: name, slot-count, (slot, label name)...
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
                        if callee == PINNED_ADDRESS && generated_pinned(world) =>
                    {
                        rows.push(vec![at, SITE_FOREIGN_MEMORY]);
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
                    Op::Tiled { op, .. } => {
                        if let Some(row) = tiled_row(world, t, at, op) {
                            rows.push(row);
                        }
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
    // The functions whose effect slots a scoped capability fills, which the
    // callee names by the binder's label, or that carry a scoped label of
    // their own (`$fncap:` or `$cap`), which the runtime keys by `$static:`.
    let mut labelled: BTreeMap<&str, BTreeMap<usize, &str>> = BTreeMap::new();
    for (name, slots) in &world.formal_slot_labels {
        let entry = labelled.entry(name).or_default();
        for (index, label) in slots {
            entry.insert(*index, label);
        }
    }
    for (name, function) in &world.functions {
        for (index, effect) in function.effects.instances.iter().enumerate() {
            if let Some(label) = effect.label.as_deref().filter(|l| is_scoped_label(l)) {
                labelled.entry(name).or_default().insert(index, label);
            }
        }
    }
    out.push(labelled.len() as u64);
    for (name, slots) in &labelled {
        out.extend([t.enc.name(name), slots.len() as u64]);
        for (index, label) in slots {
            out.extend([*index as u64, t.enc.name(label)]);
        }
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

/// The site row of a `TiledSeq` operation (`SITE_TILED`): its code, the
/// struct and column it names, the tile width and a row's region charge
/// (`tiled::row_charge_bytes`), and the region label of `with_region`. None
/// for the operations the machine declines, or a struct whose layout fails
/// (`Runtime` fails those at run time, so the machine declines them too).
fn tiled_row(
    world: &World,
    t: &mut Tables,
    at: u64,
    op: &vesper::tiled::TiledOp,
) -> Option<Vec<u64>> {
    use vesper::tiled::TiledOp;
    let (code, adt, field, label) = match op {
        TiledOp::New { adt } => (TILED_NEW, Some(adt), None, None),
        TiledOp::WithCapacity { adt } => (TILED_WITH_CAPACITY, Some(adt), None, None),
        TiledOp::WithRegion { adt, region_label } => {
            (TILED_WITH_REGION, Some(adt), None, Some(region_label))
        }
        TiledOp::Len => (TILED_LEN, None, None, None),
        TiledOp::TileCount { tile_width } => {
            return Some(vec![
                at,
                SITE_TILED,
                TILED_TILE_COUNT,
                0,
                0,
                u64::from(*tile_width),
                0,
                0,
                0,
                0,
            ]);
        }
        TiledOp::Push { adt } => (TILED_PUSH, Some(adt), None, None),
        TiledOp::Get { adt } => (TILED_GET, Some(adt), None, None),
        TiledOp::Set { adt } => (TILED_SET, Some(adt), None, None),
        TiledOp::ColGet { adt, field } => (TILED_COL_GET, Some(adt), Some(field), None),
        TiledOp::ColSet { adt, field } => (TILED_COL_SET, Some(adt), Some(field), None),
        TiledOp::LoadTileVec { adt, field, shape } => {
            let decl = world.adts.get(adt)?;
            let layout = vesper::tiled::layout_of_adt(world, decl).ok()?;
            let is_bool = decl
                .variants
                .first()
                .and_then(|v| v.fields.iter().find(|f| &f.name == field))
                .is_some_and(|f| matches!(&f.ty, vesper::ast::Type::Named(n, a) if n == "bool" && a.is_empty()));
            return Some(vec![
                at,
                SITE_TILED,
                TILED_LOAD_TILE_VEC,
                t.enc.name(adt),
                t.enc.name(field) + 1,
                u64::from(decl.tile_width?),
                vesper::tiled::row_charge_bytes(&layout) as u64,
                0,
                vector_elem_word(shape.elem),
                u64::from(is_bool),
            ]);
        }
    };
    let (mut width, mut charge) = (0, 0);
    let mut adt_name = 0;
    if let Some(adt) = adt {
        let decl = world.adts.get(adt)?;
        width = u64::from(decl.tile_width?);
        let layout = vesper::tiled::layout_of_adt(world, decl).ok()?;
        charge = vesper::tiled::row_charge_bytes(&layout) as u64;
        adt_name = t.enc.name(adt);
    }
    let field = field.map_or(0, |f| t.enc.name(f) + 1);
    let label = label.map_or(0, |l| t.enc.name(l) + 1);
    Some(vec![
        at, SITE_TILED, code, adt_name, field, width, charge, label, 0, 0,
    ])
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

// The intrinsic codes of a vector site (vector.ves's `VI_*`).
const VI_SPLAT: u64 = 1;
const VI_FROM: u64 = 2;
const VI_BINARY: u64 = 3;
const VI_NOT: u64 = 4;
const VI_UNARY: u64 = 5;
const VI_MUL_ADD: u64 = 6;
const VI_CONVERT: u64 = 7;
const VI_SHIFT: u64 = 8;
const VI_COMPARE: u64 = 9;
const VI_SELECT: u64 = 10;
const VI_MASK_BINARY: u64 = 11;
const VI_MASK_NOT: u64 = 12;
const VI_MASK_COUNT: u64 = 13;
const VI_MASK_BITMASK: u64 = 14;
const VI_MASK_ANY: u64 = 15;
const VI_MASK_ALL: u64 = 16;
const VI_REDUCE: u64 = 17;
const VI_EXTRACT: u64 = 18;
const VI_REPLACE: u64 = 19;
const VI_SHUFFLE: u64 = 20;
const VI_LOAD_MASKED: u64 = 21;
const VI_IN_BOUNDS: u64 = 22;
const VI_ACTIVE: u64 = 23;
const VI_ISA_SUPPORTED: u64 = 24;
// The operation codes within an intrinsic (vector.ves's sub-operation codes).
const VB_ADD: u64 = 0;
const VB_SUB: u64 = 1;
const VB_MUL: u64 = 2;
const VB_DIV: u64 = 3;
const VB_MIN: u64 = 4;
const VB_MAX: u64 = 5;
const VB_AND: u64 = 6;
const VB_OR: u64 = 7;
const VB_XOR: u64 = 8;
const VB_SATURATING_ADD: u64 = 9;
const VB_SATURATING_SUB: u64 = 10;
const VU_SQRT: u64 = 0;
const VU_ABS: u64 = 1;
const VU_NEG: u64 = 2;
const VC_TO_BITS: u64 = 0;
const VC_FROM_BITS: u64 = 1;
const VC_WIDEN: u64 = 2;
const VC_NARROW: u64 = 3;
const VS_SHL: u64 = 0;
const VS_SHR: u64 = 1;
const VM_EQ: u64 = 0;
const VM_NE: u64 = 1;
const VM_LT: u64 = 2;
const VM_LE: u64 = 3;
const VM_GT: u64 = 4;
const VM_GE: u64 = 5;
const VK_AND: u64 = 0;
const VK_OR: u64 = 1;
const VK_XOR: u64 = 2;
const VE_U8: u64 = 0;
const VE_U32: u64 = 1;
const VE_U64: u64 = 2;
const VE_I64: u64 = 3;
const VE_F32: u64 = 4;
const VE_F64: u64 = 5;
// The lane type words of a vector site (machine.ves's `VE_*`).
fn vector_elem_word(elem: vesper::vector::Elem) -> u64 {
    use vesper::vector::Elem;
    match elem {
        Elem::U8 => VE_U8,
        Elem::U32 => VE_U32,
        Elem::U64 => VE_U64,
        Elem::I64 => VE_I64,
        Elem::F32 => VE_F32,
        Elem::F64 => VE_F64,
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
                VI_ISA_SUPPORTED,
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
        BinOp::Add => VB_ADD,
        BinOp::Sub => VB_SUB,
        BinOp::Mul => VB_MUL,
        BinOp::Div => VB_DIV,
        BinOp::Min => VB_MIN,
        BinOp::Max => VB_MAX,
        BinOp::And => VB_AND,
        BinOp::Or => VB_OR,
        BinOp::Xor => VB_XOR,
        BinOp::SaturatingAdd => VB_SATURATING_ADD,
        BinOp::SaturatingSub => VB_SATURATING_SUB,
    };
    let mut target = shape;
    let (code, sub) = match intrinsic {
        I::Splat => (VI_SPLAT, 0),
        I::From => (VI_FROM, 0),
        I::Binary(o) => (VI_BINARY, bin(o)),
        I::Not => (VI_NOT, 0),
        I::Unary(o) => (
            VI_UNARY,
            match o {
                UnaryOp::Sqrt => VU_SQRT,
                UnaryOp::Abs => VU_ABS,
                UnaryOp::Neg => VU_NEG,
            },
        ),
        I::MulAdd => (VI_MUL_ADD, 0),
        I::Convert(c) => {
            target = c.result(shape)?;
            (
                VI_CONVERT,
                match c {
                    Conv::ToBits => VC_TO_BITS,
                    Conv::FromBits => VC_FROM_BITS,
                    Conv::Widen => VC_WIDEN,
                    Conv::Narrow => VC_NARROW,
                },
            )
        }
        I::Shift(o) => (
            VI_SHIFT,
            match o {
                ShiftOp::Shl => VS_SHL,
                ShiftOp::Shr => VS_SHR,
            },
        ),
        I::Compare(o) => (
            VI_COMPARE,
            match o {
                CmpOp::Eq => VM_EQ,
                CmpOp::Ne => VM_NE,
                CmpOp::Lt => VM_LT,
                CmpOp::Le => VM_LE,
                CmpOp::Gt => VM_GT,
                CmpOp::Ge => VM_GE,
            },
        ),
        I::Select => (VI_SELECT, 0),
        I::MaskBinary(o) => (
            VI_MASK_BINARY,
            match o {
                MaskOp::And => VK_AND,
                MaskOp::Or => VK_OR,
                MaskOp::Xor => VK_XOR,
            },
        ),
        I::MaskNot => (VI_MASK_NOT, 0),
        I::MaskCount => (VI_MASK_COUNT, 0),
        I::MaskBitmask => (VI_MASK_BITMASK, 0),
        I::MaskAny => (VI_MASK_ANY, 0),
        I::MaskAll => (VI_MASK_ALL, 0),
        I::Reduce(o) => (
            VI_REDUCE,
            bin(match o {
                ReduceOp::Add => BinOp::Add,
                ReduceOp::Xor => BinOp::Xor,
                ReduceOp::Or => BinOp::Or,
                ReduceOp::And => BinOp::And,
                ReduceOp::Min => BinOp::Min,
                ReduceOp::Max => BinOp::Max,
            }),
        ),
        I::Extract => (VI_EXTRACT, 0),
        I::Replace => (VI_REPLACE, 0),
        I::Shuffle => (VI_SHUFFLE, 0),
        I::LoadMasked => (VI_LOAD_MASKED, 0),
        I::InBounds => (VI_IN_BOUNDS, 0),
        I::Active => (VI_ACTIVE, 0),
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

/// The label prefixes of a scoped capability (`is_scoped_capability` in
/// `src/check.rs`): a function slot's and a handler's.
const FUNCTION_CAPABILITY_PREFIX: &str = "$fncap:";
const HANDLER_CAPABILITY_PREFIX: &str = "$cap";

fn is_scoped_label(label: &str) -> bool {
    label.starts_with(FUNCTION_CAPABILITY_PREFIX) || label.starts_with(HANDLER_CAPABILITY_PREFIX)
}
