//! Functional state passing from the same basic-block IR as both executors.
//! Live slots become block arguments; mutable call results restore only the
//! declared projections, preserving updates to disjoint parts of one root.
use crate::{
    ast::*,
    check::{Place, World},
    ir::{Argument, Block, FunctionIr, Instruction, Op, Terminator, ValueId},
    lean_nodes as nodes,
    numeric::{Conversion, IntegerKind},
    seq::SeqOp,
};
use std::collections::{BTreeMap, BTreeSet};
use syntax::{
    Binder, BinderKind, Declaration, Definition, DefinitionKind, DoStatement, LetBinding, Term,
};
use vesper_lean_syntax as syntax;

pub(crate) const GENERATOR_NEXT: &str = "next";
const RESULT_TYPE: &str = "Result";

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Local {
    Slot(String),
    Value(ValueId),
}
impl Local {
    fn raw_name(&self) -> String {
        match self {
            Self::Slot(n) => n.clone(),
            Self::Value(v) => format!("$value{v}"),
        }
    }
    fn term(&self) -> Result<Term, String> {
        nodes::source_ref(&self.raw_name())
    }
    fn ty<'a>(&self, f: &'a FunctionIr) -> &'a Type {
        match self {
            Self::Slot(n) => &f.locals[n],
            Self::Value(v) => &f.values[v],
        }
    }
}
fn value(v: ValueId) -> Result<Term, String> {
    Local::Value(v).term()
}
fn slots(p: &Pattern, result: &mut BTreeSet<Local>) {
    match &p.kind {
        PatternKind::Bind(n) => {
            result.insert(Local::Slot(n.clone()));
        }
        PatternKind::Tuple(ps) => {
            for p in ps {
                slots(p, result);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, p) in fields {
                slots(p, result);
            }
        }
        _ => {}
    }
}
fn call_states<'a>(
    world: &'a World,
    callee: &str,
    args: &'a [Argument],
) -> Vec<(&'a Param, &'a Argument)> {
    world
        .functions
        .get(callee)
        .into_iter()
        .flat_map(|f| f.params.iter().zip(args))
        .filter(|(p, _)| p.pass == Pass::Inout)
        .collect()
}
fn uses_defs(world: &World, f: &FunctionIr, op: &Op) -> (BTreeSet<Local>, BTreeSet<Local>) {
    let mut uses = BTreeSet::new();
    let mut defs = BTreeSet::new();
    match op {
        Op::Read { root, .. } => {
            // A slot can shadow a global function. Match the read emitter's
            // resolution so every local read is passed into its block.
            if f.locals.contains_key(root) || !world.functions.contains_key(root) {
                uses.insert(Local::Slot(root.clone()));
            }
        }
        Op::Bind { pattern, value } => {
            uses.insert(Local::Value(*value));
            slots(pattern, &mut defs);
        }
        Op::Write { place, op, value } => {
            uses.insert(Local::Value(*value));
            let root = place.split('.').next().unwrap().to_owned();
            if place.contains('.') || op != "=" {
                uses.insert(Local::Slot(root.clone()));
            }
            defs.insert(Local::Slot(root));
        }
        Op::Unary(_, v) | Op::Project(v, _) | Op::Try(v) => {
            uses.insert(Local::Value(*v));
        }
        Op::Binary(_, a, b) | Op::Index(a, b) => {
            uses.extend([Local::Value(*a), Local::Value(*b)]);
        }
        Op::Tuple(vs) | Op::Vector { args: vs, .. } => {
            uses.extend(vs.iter().map(|v| Local::Value(*v)));
        }
        Op::Data(_, fs) => {
            uses.extend(fs.iter().map(|(_, v)| Local::Value(*v)));
        }
        Op::Closure { expr, aliases, .. } => {
            if let ExprKind::Closure { params, body, .. } = &expr.kind {
                let mut free = crate::check::free_names(body);
                for p in params {
                    free.remove(&p.name);
                }
                uses.extend(
                    free.into_iter()
                        .filter_map(|n| aliases.get(&n).cloned().map(Local::Slot)),
                );
            }
        }
        Op::Indirect { callee, args } => {
            uses.insert(Local::Value(*callee));
            uses.extend(args.iter().map(|a| Local::Value(a.value)));
            for arg in args.iter().filter(|a| a.pass == Pass::Inout) {
                if let Some(p) = &arg.place {
                    uses.insert(Local::Slot(p.root.clone()));
                    defs.insert(Local::Slot(p.root.clone()));
                }
            }
        }
        Op::Call { callee, args, .. } => {
            uses.extend(args.iter().map(|a| Local::Value(a.value)));
            for (_, arg) in call_states(world, callee, args) {
                if let Some(p) = &arg.place {
                    uses.insert(Local::Slot(p.root.clone()));
                    defs.insert(Local::Slot(p.root.clone()));
                }
            }
        }
        Op::Tiled { args, .. } | Op::Seq { args, .. } | Op::Fip { args, .. } => {
            uses.extend(args.iter().map(|a| Local::Value(a.value)));
            for arg in args.iter().filter(|a| a.pass == Pass::Inout) {
                if let Some(p) = &arg.place {
                    uses.insert(Local::Slot(p.root.clone()));
                    defs.insert(Local::Slot(p.root.clone()));
                }
            }
        }
        _ => {}
    }
    (uses, defs)
}
fn arm_bindings(f: &FunctionIr) -> BTreeMap<usize, &Pattern> {
    f.blocks
        .iter()
        .filter_map(|b| {
            if let Terminator::Match { arms, .. } = &b.terminator {
                Some(arms)
            } else {
                None
            }
        })
        .flatten()
        .filter_map(|(_, target)| {
            f.blocks[*target].instructions.first().and_then(|i| {
                if let Op::Bind { pattern, .. } = &i.op {
                    Some((*target, pattern))
                } else {
                    None
                }
            })
        })
        .collect()
}

fn local_exit(f: &FunctionIr, block: &Block) -> Option<Terminator> {
    let last = block.instructions.last()?;
    match &last.op {
        Op::Exit { value, owner }
            if owner == &f.name && matches!(block.terminator, Terminator::Unreachable) =>
        {
            Some(Terminator::Return(*value))
        }
        _ => None,
    }
}

fn liveness(world: &World, f: &FunctionIr) -> Vec<BTreeSet<Local>> {
    let arms = arm_bindings(f);
    let mut live = vec![BTreeSet::new(); f.blocks.len()];
    loop {
        let mut changed = false;
        for (id, block) in f.blocks.iter().enumerate().rev() {
            let mut required = BTreeSet::new();
            let exit = local_exit(f, block);
            match exit.as_ref().unwrap_or(&block.terminator) {
                Terminator::Return(v) => {
                    required.insert(Local::Value(*v));
                    required.extend(
                        f.params
                            .iter()
                            .filter(|p| p.pass == Pass::Inout)
                            .map(|p| Local::Slot(p.name.clone())),
                    );
                }
                Terminator::Jump { block, args } => {
                    required.extend(live[*block].clone());
                    for (param, arg) in f.blocks[*block].params.iter().zip(args) {
                        if required.remove(&Local::Value(*param)) {
                            required.insert(Local::Value(*arg));
                        }
                    }
                }
                Terminator::Branch { condition, yes, no } => {
                    required.insert(Local::Value(*condition));
                    required.extend(live[*yes].clone());
                    required.extend(live[*no].clone());
                }
                Terminator::Match { value, arms } => {
                    required.insert(Local::Value(*value));
                    for (_, b) in arms {
                        let mut incoming = live[*b].clone();
                        if let Some(pattern) = arm_bindings(f).get(b) {
                            let mut bindings = BTreeSet::new();
                            slots(pattern, &mut bindings);
                            for binding in bindings {
                                incoming.remove(&binding);
                            }
                        }
                        required.extend(incoming);
                    }
                }
                Terminator::Unreachable => {}
            }
            let instruction_count = block.instructions.len() - usize::from(exit.is_some());
            for (index, i) in block.instructions[..instruction_count]
                .iter()
                .enumerate()
                .rev()
            {
                required.remove(&Local::Value(i.dest));
                if index == 0 && arms.contains_key(&id) {
                    continue;
                }
                let (uses, defs) = uses_defs(world, f, &i.op);
                for d in defs {
                    required.remove(&d);
                }
                required.extend(uses);
            }
            if live[id] != required {
                live[id] = required;
                changed = true;
            }
        }
        if !changed {
            return live;
        }
    }
}

fn reachable_blocks(f: &FunctionIr) -> Vec<bool> {
    let mut reached = vec![false; f.blocks.len()];
    let mut pending = vec![0];
    while let Some(block) = pending.pop() {
        if std::mem::replace(&mut reached[block], true) {
            continue;
        }
        match &f.blocks[block].terminator {
            Terminator::Jump { block, .. } => pending.push(*block),
            Terminator::Branch { yes, no, .. } => pending.extend([*yes, *no]),
            Terminator::Match { arms, .. } => pending.extend(arms.iter().map(|(_, b)| *b)),
            Terminator::Return(_) | Terminator::Unreachable => {}
        }
    }
    reached
}

fn failure_payload<'a>(world: &World, f: &'a FunctionIr, i: &Instruction) -> Option<&'a Type> {
    if f.effects.instances.is_empty() {
        return None;
    }
    let key = (i.span.start, i.span.end);
    let expected = if let Op::Try(value) = i.op {
        let Type::Named(name, args) = f.values.get(&value)? else {
            return None;
        };
        let [_, error] = args.as_slice() else {
            return None;
        };
        (name == RESULT_TYPE).then_some(error.clone())?
    } else if world.partial_ops.contains(&key) {
        Type::named(crate::lean::RUNTIME_ERROR_TYPE)
    } else if world.overflow_ops.contains(&key) {
        Type::named(crate::numeric::OVERFLOW_TYPE)
    } else {
        return None;
    };
    f.effects
        .instances
        .iter()
        .rev()
        .find_map(|effect| match effect.args.as_slice() {
            [error] if effect.name == crate::lean::FAIL_EFFECT && *error == expected => Some(error),
            _ => None,
        })
}

fn has_effects(row: &Effects) -> bool {
    row.tail.is_some() || !row.instances.is_empty()
}

fn slot_matches(
    world: &World,
    f: &FunctionIr,
    i: usize,
    slot: &Effect,
    label: Option<&str>,
) -> bool {
    label.is_none_or(|required| {
        slot.label.as_deref() == Some(required)
            || world
                .formal_slot_labels
                .get(&f.name)
                .and_then(|slots| slots.get(&i))
                .is_some_and(|alias| alias == required)
    })
}

fn row_operation<'a>(
    world: &World,
    f: &FunctionIr,
    callee: &'a str,
    label: Option<&str>,
) -> Option<(&'a str, &'a str, usize)> {
    let (effect, op) = callee.rsplit_once("::")?;
    f.effects
        .instances
        .iter()
        .enumerate()
        .rposition(|(i, e)| e.name == effect && slot_matches(world, f, i, e, label))
        .map(|index| (effect, op, index))
}

fn evidence_index(world: &World, parent: &FunctionIr, required: &Effect) -> Option<usize> {
    parent
        .effects
        .instances
        .iter()
        .enumerate()
        .rposition(|(i, e)| {
            e.name == required.name
                && e.args == required.args
                && slot_matches(world, parent, i, e, required.label.as_deref())
        })
}

fn evidence_arg(index: usize, source: usize) -> Result<syntax::Argument, String> {
    Ok(syntax::Argument::Named {
        name: nodes::ident(&format!("$cap{index}"))?,
        value: nodes::source_ref(&format!("$cap{source}"))?,
    })
}

pub(crate) fn is_generator_next(world: &World, name: &str, params: &[Param]) -> bool {
    let [receiver] = params else {
        return false;
    };
    // Pact records the original method on each concrete trait-bound instance.
    let name = world
        .elaboration
        .generated
        .get(name)
        .map_or(name, |origin| origin.method.as_str());
    receiver.pass == Pass::Inout
        && name.rsplit_once("::").is_some_and(|(owner, method)| {
            receiver.ty.name() == owner
                && method == GENERATOR_NEXT
                && world.adts.get(owner).is_some_and(|adt| {
                    adt.variants
                        .iter()
                        .flat_map(|variant| &variant.fields)
                        .any(|field| field.name == GENERATOR_STATE_FIELD)
                })
        })
}

// An owned child has no observable inout write on its abort edge. The
// enclosing generator must still publish its own current frame before
// delegating so an outer handler observes the fused continuation.
fn owned_generator_poll(
    f: &FunctionIr,
    callee: &Function,
    args: &[Argument],
    world: &World,
) -> bool {
    let [argument] = args else {
        return false;
    };
    argument.pass == Pass::Inout
        && argument
            .place
            .as_ref()
            .is_some_and(|place| place.root != f.params[0].name && place.path.is_empty())
        && is_generator_next(world, &callee.name, &callee.params)
        && callee.params[0].projections.is_empty()
}

fn supported_effect_call(
    world: &World,
    f: &FunctionIr,
    callee: &Function,
    args: &[Argument],
    instruction: &Instruction,
) -> bool {
    if callee.params.iter().any(|p| p.pass == Pass::Inout)
        && !owned_generator_poll(f, callee, args, world)
    {
        return false;
    }
    let solved = world
        .calls
        .get(&(instruction.span.start, instruction.span.end));
    let effects = solved.map_or_else(
        || callee.effects.clone(),
        |vars| substitute_effects(&callee.effects, vars),
    );
    (effects.tail.is_none() || effects.tail == f.effects.tail)
        && effects
            .instances
            .iter()
            .all(|effect| evidence_index(world, f, effect).is_some())
}

// A marked zero-divisor check can use the generator's Fail instance.
// Signed division with a separately reachable overflow uses a different
// error type, so this path only admits a divisor check on its own.
fn checked_zero_divisor(
    world: &World,
    instruction: &Instruction,
    failure: Option<&Type>,
) -> Option<ValueId> {
    let Op::Binary(op, _, divisor) = &instruction.op else {
        return None;
    };
    let key = (instruction.span.start, instruction.span.end);
    (matches!(op.as_str(), "/" | "%")
        && checked_machine_kind(instruction).is_some()
        && fails_with(failure, crate::lean::RUNTIME_ERROR_TYPE)
        && world.partial_ops.contains(&key)
        && !world.overflow_ops.contains(&key))
    .then_some(*divisor)
}

fn checked_machine_kind(instruction: &Instruction) -> Option<IntegerKind> {
    if !instruction.fallible {
        return None;
    }
    machine_kind(&instruction.ty)
}

fn machine_kind(ty: &Type) -> Option<IntegerKind> {
    let Type::Named(name, args) = ty else {
        return None;
    };
    if !args.is_empty() {
        return None;
    }
    IntegerKind::from_name(name).filter(|kind| !kind.wide())
}

fn fails_with(failure: Option<&Type>, expected: &str) -> bool {
    matches!(failure, Some(Type::Named(name, args)) if name == expected && args.is_empty())
}

fn overflow_kind(
    world: &World,
    instruction: &Instruction,
    failure: Option<&Type>,
) -> Option<IntegerKind> {
    let key = (instruction.span.start, instruction.span.end);
    if !fails_with(failure, crate::numeric::OVERFLOW_TYPE)
        || world.partial_ops.contains(&key)
        || !world.overflow_ops.contains(&key)
    {
        return None;
    }
    checked_machine_kind(instruction)
}

fn checked_arithmetic_overflow(
    world: &World,
    instruction: &Instruction,
    failure: Option<&Type>,
) -> Option<IntegerKind> {
    let kind = overflow_kind(world, instruction, failure)?;
    match &instruction.op {
        Op::Binary(op, ..) if matches!(op.as_str(), "+" | "-" | "*") => Some(kind),
        Op::Binary(op, ..) if crate::numeric::is_shift(op) => Some(kind),
        Op::Unary(op, _) if op == "-" && kind.signed() => Some(kind),
        _ => None,
    }
}

fn checked_narrowing(
    world: &World,
    f: &FunctionIr,
    instruction: &Instruction,
    failure: Option<&Type>,
) -> Option<(IntegerKind, IntegerKind, ValueId)> {
    let (Conversion::Narrow, source, target, operand) = machine_integer_conversion(f, instruction)?
    else {
        return None;
    };
    (overflow_kind(world, instruction, failure)? == target).then_some((source, target, operand))
}

fn machine_integer_conversion(
    f: &FunctionIr,
    instruction: &Instruction,
) -> Option<(Conversion, IntegerKind, IntegerKind, ValueId)> {
    let Op::Unary(operation, operand) = &instruction.op else {
        return None;
    };
    let (conversion, target) = crate::numeric::conversion(operation)?;
    if machine_kind(&instruction.ty)? != target {
        return None;
    }
    let source = machine_kind(f.values.get(operand)?)?;
    Some((conversion, source, target, *operand))
}

fn total_machine_conversion(
    f: &FunctionIr,
    instruction: &Instruction,
) -> Option<(Conversion, IntegerKind, IntegerKind, ValueId)> {
    if instruction.fallible {
        return None;
    }
    let (conversion, source, target, operand) = machine_integer_conversion(f, instruction)?;
    (matches!(conversion, Conversion::Wrapping | Conversion::Saturating)
        || (conversion == Conversion::Widen && source.widens_to(target)))
    .then_some((conversion, source, target, operand))
}

/// Return structured declarations, leaving rendering to the module boundary.
pub(crate) fn extract_function_nodes(
    world: &World,
    f: &FunctionIr,
) -> Option<Result<Vec<Declaration>, String>> {
    if f.values.values().any(nodes::effectful_arrow)
        || (has_effects(&f.effects) && !is_generator_next(world, &f.name, &f.params))
        || f.blocks.iter().flat_map(|b| &b.instructions).any(|i| {
            let failure = failure_payload(world, f, i);
            if let Op::Try(operand) = &i.op {
                return !matches!((failure, f.values.get(operand)),
                    (Some(error), Some(Type::Named(name, args)))
                    if name == RESULT_TYPE && matches!(args.as_slice(), [item, declared_error]
                        if item == &i.ty && declared_error == error));
            }
            if checked_zero_divisor(world, i, failure).is_some()
                || checked_arithmetic_overflow(world, i, failure).is_some()
                || checked_narrowing(world, f, i, failure).is_some()
            {
                return false;
            }
            // Match-arm binds can share the first arm expression's source
            // span. Their own instruction never evaluates that expression.
            let key = (i.span.start, i.span.end);
            let source_failure = !matches!(i.op, Op::Bind { .. })
                && (world.partial_ops.contains(&key) || world.overflow_ops.contains(&key));
            i.fallible
                || source_failure
                || match &i.op {
                    Op::Handle { .. } | Op::Index(..) => true,
                    Op::Closure { .. } => has_effects(&f.effects),
                    Op::Seq { op, .. } => *op != SeqOp::Replace,
                    Op::Call {
                        callee,
                        args,
                        capability,
                        ..
                    } => world.functions.get(callee).map_or_else(
                        || {
                            args.iter().any(|arg| arg.pass == Pass::Inout)
                                || row_operation(world, f, callee, capability.as_deref()).is_none()
                        },
                        |callee| {
                            has_effects(&callee.effects)
                                && !(capability.is_none()
                                    && has_effects(&f.effects)
                                    && supported_effect_call(world, f, callee, args, i))
                        },
                    ),
                    _ => false,
                }
        })
    {
        return None;
    }
    extract_closures(world, f).transpose()
}

struct Lifted {
    name: String,
    captures: Vec<String>,
    params: Vec<(Pass, Type)>,
}
fn extract_closures(world: &World, f: &FunctionIr) -> Result<Option<Vec<Declaration>>, String> {
    let mut definitions = vec![];
    let mut closures = BTreeMap::new();
    let reachable = reachable_blocks(f);
    for i in f
        .blocks
        .iter()
        .zip(&reachable)
        .filter(|(_, reached)| **reached)
        .flat_map(|(b, _)| &b.instructions)
    {
        if let Op::Closure { expr, aliases, .. } = &i.op {
            let ExprKind::Closure { params, body, .. } = &expr.kind else {
                return Err("invalid closure IR".into());
            };
            let Type::Function {
                params: typed_params,
                result,
                effects,
                ..
            } = &i.ty
            else {
                return Err("closure lacks type".into());
            };
            let mut free = crate::check::free_names(body);
            for p in params {
                free.remove(&p.name);
            }
            let mut captured = vec![];
            let mut captures = vec![];
            for n in free {
                if let Some(slot) = aliases.get(&n) {
                    captured.push(Param {
                        name: n,
                        ty: f.locals[slot].clone(),
                        pass: Pass::Sink,
                        projections: vec![],
                        projection_passes: vec![],
                        span: expr.span.clone(),
                    });
                    captures.push(slot.clone());
                }
            }
            let mut actual = params.clone();
            for (p, (pass, ty)) in actual.iter_mut().zip(typed_params) {
                p.pass = *pass;
                p.ty = ty.clone();
            }
            captured.extend(actual);
            let name = format!("$lambda_{}_{}", f.name, i.dest);
            let function = Function {
                name: name.clone(),
                fip: false,
                params: captured,
                result: *result.clone(),
                effects: effects.clone(),
                generics: world.functions[&f.name].generics.clone(),
                body: Some(*body.clone()),
                span: expr.span.clone(),
            };
            let mut extended = world.clone();
            extended.functions.insert(name.clone(), function);
            let program = crate::ir::lower_world(&extended);
            let Some(body) = extract_function_nodes(&extended, &program.functions[&name]) else {
                return Ok(None);
            };
            definitions.extend(body?);
            closures.insert(
                i.dest,
                Lifted {
                    name,
                    captures,
                    params: typed_params.clone(),
                },
            );
        }
    }
    let mut live = liveness(world, f);
    if has_effects(&f.effects) {
        // Lean uses the incoming frame to inhabit a recursive block's result.
        // It also gives the failure operation the current frame to publish.
        let receiver = Local::Slot(f.params[0].name.clone());
        for block in &mut live {
            block.insert(receiver.clone());
        }
    }
    definitions.extend(
        Emitter {
            world,
            f,
            live,
            closures,
            fip_active: crate::fip::active(world),
            rec_structs: nodes::recursive_structs(world),
        }
        .emit(&reachable)?,
    );
    Ok(Some(definitions))
}
fn apply(function: Term, arguments: Vec<syntax::Argument>) -> Term {
    Term::App {
        function: Box::new(function),
        arguments,
    }
}
fn tuple(mut values: Vec<Term>) -> Term {
    if values.len() == 1 {
        values.remove(0)
    } else {
        Term::Tuple(values)
    }
}
fn tuple_pattern(mut values: Vec<syntax::Pattern>) -> syntax::Pattern {
    if values.len() == 1 {
        values.remove(0)
    } else {
        syntax::Pattern::Tuple(values)
    }
}
fn let_value(pattern: syntax::Pattern, ty: Option<Term>, value: Term) -> DoStatement {
    DoStatement::Let {
        binding: LetBinding {
            pattern,
            ty: ty.map(Box::new),
            value,
        },
        mutable: false,
    }
}
fn named_path(parts: &[&str], rooted: bool) -> Result<syntax::Name, String> {
    let name = syntax::Name::qualified(
        parts
            .iter()
            .map(|s| nodes::ident(s))
            .collect::<Result<Vec<_>, _>>()?,
    )
    .map_err(|e| e.to_string())?;
    Ok(if rooted { name.rooted() } else { name })
}
struct Emitter<'a> {
    world: &'a World,
    f: &'a FunctionIr,
    live: Vec<BTreeSet<Local>>,
    closures: BTreeMap<ValueId, Lifted>,
    fip_active: bool,
    rec_structs: BTreeSet<String>,
}
impl Emitter<'_> {
    fn monadic(&self) -> bool {
        has_effects(&self.f.effects)
    }
    fn labelled_row(&self) -> bool {
        self.f.effects.instances.iter().any(|e| e.label.is_some())
    }
    fn needs_sync(&self) -> bool {
        crate::lean::takes_sync(self.world, &self.world.functions[&self.f.name])
    }
    fn ty(&self, t: &Type) -> Result<Term, String> {
        nodes::ty_with_fip(t, self.fip_active)
    }
    fn block_name(&self, b: usize) -> Result<syntax::Name, String> {
        nodes::source_name(&format!("$block_{}_{}", self.f.name, b))
    }
    fn type_params(&self) -> Result<Vec<Binder>, String> {
        let mut binders = self.world.functions[&self.f.name]
            .generics
            .iter()
            .filter(|g| !g.row)
            .map(|g| {
                Ok(Binder {
                    name: Some(nodes::ident(&g.name)?),
                    ty: Box::new(Term::Sort(syntax::Sort::Type(0))),
                    kind: BinderKind::Implicit,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if self.monadic() {
            let sort = || Term::Sort(syntax::Sort::Type(0));
            let monad = nodes::source_ref("m")?;
            binders.extend([
                Binder {
                    name: Some(nodes::ident("m")?),
                    ty: Box::new(Term::Arrow(Box::new(sort()), Box::new(sort()))),
                    kind: BinderKind::Implicit,
                },
                Binder {
                    name: None,
                    ty: Box::new(Term::app(nodes::global(&["Monad"]), [monad.clone()])),
                    kind: BinderKind::Instance,
                },
            ]);
            for (index, effect) in self.f.effects.instances.iter().enumerate() {
                let mut args = effect
                    .args
                    .iter()
                    .map(|t| self.ty(t))
                    .collect::<Result<Vec<_>, _>>()?;
                args.push(monad.clone());
                binders.push(Binder {
                    name: Some(nodes::ident(&format!("$cap{index}"))?),
                    ty: Box::new(Term::app(crate::lean::effect_ref(&effect.name)?, args)),
                    kind: BinderKind::Instance,
                });
            }
        }
        Ok(binders)
    }
    fn generic_args(&self) -> Result<Vec<syntax::Argument>, String> {
        let mut args = self.world.functions[&self.f.name]
            .generics
            .iter()
            .filter(|g| !g.row)
            .map(|g| {
                Ok(syntax::Argument::Named {
                    name: nodes::ident(&g.name)?,
                    value: nodes::source_ref(&g.name)?,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        if self.monadic() {
            args.push(syntax::Argument::Named {
                name: nodes::ident("m")?,
                value: nodes::source_ref("m")?,
            });
            if self.labelled_row() {
                for index in 0..self.f.effects.instances.len() {
                    args.push(evidence_arg(index, index)?);
                }
            }
        }
        Ok(args)
    }
    fn result_type(&self) -> Result<Term, String> {
        let mut types = vec![self.ty(&self.f.result)?];
        types.extend(
            self.f
                .params
                .iter()
                .filter(|p| p.pass == Pass::Inout)
                .map(|p| self.ty(&p.ty))
                .collect::<Result<Vec<_>, _>>()?,
        );
        let result = if types.len() == 1 {
            types.remove(0)
        } else {
            Term::ProductType(types)
        };
        Ok(if self.monadic() {
            Term::app(nodes::source_ref("m")?, [result])
        } else {
            result
        })
    }

    fn sync_binder(&self, optional: bool) -> Result<Binder, String> {
        let unit = nodes::global(&["Unit"]);
        let arrow = Term::Arrow(
            Box::new(self.ty(&self.f.params[0].ty)?),
            Box::new(Term::app(nodes::source_ref("m")?, [unit])),
        );
        let ty = if optional {
            let default = Term::Lambda {
                binders: vec![Binder {
                    name: Some(nodes::ident("$ignored")?),
                    ty: Box::new(Term::Infer),
                    kind: BinderKind::Explicit,
                }],
                body: Box::new(Term::app(
                    nodes::global(&["Pure", "pure"]),
                    [Term::Tuple(vec![])],
                )),
            };
            Term::app(nodes::global(&["optParam"]), [arrow, default])
        } else {
            arrow
        };
        Ok(Binder::explicit(nodes::ident(crate::lean::SYNC)?, ty))
    }

    fn call_block(
        &self,
        b: usize,
        replacements: &BTreeMap<ValueId, ValueId>,
    ) -> Result<Term, String> {
        let mut args = self.generic_args()?;
        for local in &self.live[b] {
            let term = if let Local::Value(v) = local
                && let Some(arg) = replacements.get(v)
            {
                value(*arg)?
            } else {
                local.term()?
            };
            args.push(syntax::Argument::Positional(term));
        }
        if self.needs_sync() {
            args.push(syntax::Argument::Positional(nodes::source_ref(
                crate::lean::SYNC,
            )?));
        }
        Ok(apply(Term::Ref(self.block_name(b)?), args))
    }

    fn jump_block(
        &self,
        b: usize,
        replacements: &BTreeMap<ValueId, ValueId>,
    ) -> Result<Term, String> {
        let call = self.call_block(b, replacements)?;
        Ok(if self.monadic() {
            call
        } else {
            Term::app(nodes::global(&["Pure", "pure"]), [call])
        })
    }

    fn sync_frame(&self, out: &mut Vec<DoStatement>) -> Result<(), String> {
        out.push(DoStatement::Bind {
            pattern: syntax::Pattern::Wildcard,
            action: Term::app(
                nodes::source_ref(crate::lean::SYNC)?,
                [nodes::source_ref(&self.f.params[0].name)?],
            ),
        });
        Ok(())
    }

    fn emit(&self, reachable: &[bool]) -> Result<Vec<Declaration>, String> {
        let mut out = vec![];
        let arms = arm_bindings(self.f);
        for (b, block) in self.f.blocks.iter().enumerate() {
            if !reachable[b] {
                continue;
            }
            let mut binders = self.type_params()?;
            for local in &self.live[b] {
                binders.push(Binder::explicit(
                    nodes::ident(&local.raw_name())?,
                    self.ty(local.ty(self.f))?,
                ));
            }
            if self.needs_sync() {
                binders.push(self.sync_binder(false)?);
            }
            let mut statements = vec![];
            let exit = local_exit(self.f, block);
            let instruction_count = block.instructions.len() - usize::from(exit.is_some());
            let mut abort = None;
            for (index, i) in block.instructions[..instruction_count].iter().enumerate() {
                if index == 0 && arms.contains_key(&b) {
                    statements.push(let_value(
                        syntax::Pattern::Bind(nodes::ident(&Local::Value(i.dest).raw_name())?),
                        Some(nodes::global(&["Unit"])),
                        Term::Tuple(vec![]),
                    ));
                } else {
                    self.instruction(i, &mut statements)?;
                    if self.monadic() && matches!(i.op, Op::Call { .. }) && i.ty.name() == "Never" {
                        abort = Some(Term::app(
                            nodes::global(&["Empty", "elim"]),
                            [value(i.dest)?],
                        ));
                        break;
                    }
                }
            }
            let result = match (abort, exit.as_ref().unwrap_or(&block.terminator)) {
                (Some(abort), _) => abort,
                (_, Terminator::Return(v)) => {
                    let mut values = vec![value(*v)?];
                    values.extend(
                        self.f
                            .params
                            .iter()
                            .filter(|p| p.pass == Pass::Inout)
                            .map(|p| nodes::source_ref(&p.name))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                    Term::app(nodes::global(&["Pure", "pure"]), [tuple(values)])
                }
                (_, Terminator::Jump { block, args }) => {
                    let replacements = self.f.blocks[*block]
                        .params
                        .iter()
                        .copied()
                        .zip(args.iter().copied())
                        .collect();
                    self.jump_block(*block, &replacements)?
                }
                (_, Terminator::Branch { condition, yes, no }) => Term::If {
                    condition: Box::new(value(*condition)?),
                    yes: Box::new(self.jump_block(*yes, &BTreeMap::new())?),
                    no: Box::new(self.jump_block(*no, &BTreeMap::new())?),
                },
                (
                    _,
                    Terminator::Match {
                        value: v,
                        arms: matches,
                    },
                ) => {
                    let mut match_arms = matches
                        .iter()
                        .map(|(pattern, target)| {
                            Ok(syntax::MatchArm {
                                pattern: self
                                    .pattern(arms.get(target).copied().unwrap_or(pattern))?,
                                body: self.jump_block(*target, &BTreeMap::new())?,
                            })
                        })
                        .collect::<Result<Vec<_>, String>>()?;
                    // The private exhaustion witness checks the idle variant.
                    // Checked generator calls only use it in the idle state,
                    // but Lean still needs a failure arm for raw frame values.
                    if matches.len() == 1
                        && self.f.result == Type::unit()
                        && self
                            .f
                            .name
                            .rsplit_once("::")
                            .is_some_and(|(_, method)| method == GENERATOR_EXHAUST_METHOD)
                    {
                        match_arms.push(syntax::MatchArm {
                            pattern: syntax::Pattern::Wildcard,
                            body: Term::app(
                                nodes::global(&["Pure", "pure"]),
                                [Term::app(
                                    nodes::global(&["panic"]),
                                    [Term::String("generator continuation is not idle".into())],
                                )],
                            ),
                        });
                    }
                    Term::Match {
                        scrutinee: Box::new(value(*v)?),
                        arms: match_arms,
                    }
                }
                (_, Terminator::Unreachable) => {
                    return Err("unreachable control flow has no pure Lean value".into());
                }
            };
            let body = Term::Do {
                statements,
                result: Box::new(result),
            };
            let body = if self.monadic() {
                body
            } else {
                Term::app(nodes::global(&["Id", "run"]), [body])
            };
            out.push(Declaration::Definition(Definition {
                name: self.block_name(b)?,
                binders,
                result: self.result_type()?,
                body,
                kind: DefinitionKind::PartialDef,
            }));
        }
        let mut binders = self.type_params()?;
        for p in &self.f.params {
            binders.push(Binder::explicit(nodes::ident(&p.name)?, self.ty(&p.ty)?));
        }
        if self.needs_sync() {
            binders.push(self.sync_binder(true)?);
        }
        out.push(Declaration::Definition(Definition {
            name: nodes::source_name(&self.f.name)?,
            binders,
            result: self.result_type()?,
            body: self.call_block(0, &BTreeMap::new())?,
            kind: DefinitionKind::PartialDef,
        }));
        Ok(out)
    }
    fn constructor(&self, n: &str) -> Result<syntax::Name, String> {
        let (adt, variant) = self
            .world
            .constructor(n)
            .ok_or("unknown Lean constructor")?;
        match (adt.name.as_str(), variant.name.as_str()) {
            ("Option", "Some") => named_path(&["Option", "some"], true),
            ("Option", "None") => named_path(&["Option", "none"], true),
            (RESULT_TYPE, "Ok") => named_path(&["Except", "ok"], true),
            (RESULT_TYPE, "Err") => named_path(&["Except", "error"], true),
            _ => named_path(
                &[&adt.name, if adt.is_enum { &variant.name } else { "mk" }],
                false,
            ),
        }
    }
    fn pattern(&self, p: &Pattern) -> Result<syntax::Pattern, String> {
        if crate::fip::is_box_pattern(self.world, p) {
            let PatternKind::Constructor { fields, .. } = &p.kind else {
                unreachable!();
            };
            return self.pattern(&fields[0].1);
        }
        Ok(match &p.kind {
            PatternKind::Bind(n) => syntax::Pattern::Bind(nodes::ident(n)?),
            PatternKind::Wild => syntax::Pattern::Wildcard,
            PatternKind::Range { .. } => {
                return Err("Lean lowering of integer range patterns".into());
            }
            PatternKind::Literal(Literal::Int(n)) => syntax::Pattern::Int(*n),
            PatternKind::Literal(Literal::Bool(b)) => syntax::Pattern::Bool(*b),
            PatternKind::Literal(Literal::String(s)) => syntax::Pattern::String(s.clone()),
            PatternKind::Literal(Literal::ByteString(_)) => {
                return Err("byte string pattern".into());
            }
            PatternKind::Literal(Literal::Float(_)) => {
                return Err("floating-point patterns are unsupported in Lean extraction".into());
            }
            PatternKind::Literal(Literal::WideInt(_)) => {
                return Err("128-bit literal patterns are unsupported in Lean extraction".into());
            }
            PatternKind::Tuple(ps) => tuple_pattern(
                ps.iter()
                    .map(|p| self.pattern(p))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            PatternKind::Constructor {
                name: n, fields, ..
            } => {
                let (_, variant) = self.world.constructor(n).ok_or("unknown Lean pattern")?;
                let arguments = variant
                    .fields
                    .iter()
                    .map(|field| {
                        self.pattern(
                            &fields
                                .iter()
                                .find(|(name, _)| name == &field.name)
                                .ok_or("missing pattern field")?
                                .1,
                        )
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                syntax::Pattern::Constructor {
                    name: self.constructor(n)?,
                    arguments,
                }
            }
        })
    }
    fn instruction(&self, i: &Instruction, out: &mut Vec<DoStatement>) -> Result<(), String> {
        let mut narrowed = None;
        let failure = failure_payload(self.world, self.f, i);
        if let Some(divisor) = checked_zero_divisor(self.world, i, failure) {
            self.sync_frame(out)?;
            out.push(crate::lean::zero_divisor_check(value(divisor)?));
        } else if let Some(kind) = checked_arithmetic_overflow(self.world, i, failure) {
            let in_range = match &i.op {
                Op::Unary(_, operand) => {
                    nodes::in_range("neg", kind, value(*operand)?, Term::Tuple(vec![]))
                }
                Op::Binary(op, _, b) if crate::numeric::is_shift(op) => {
                    Some(nodes::shift_count_in_range(
                        Some(kind),
                        self.f.values.get(b).and_then(IntegerKind::from_type),
                        value(*b)?,
                    )?)
                }
                Op::Binary(op, a, b) => nodes::in_range(op, kind, value(*a)?, value(*b)?),
                _ => None,
            }
            .ok_or("missing Lean range check for generator arithmetic")?;
            self.sync_frame(out)?;
            out.push(crate::lean::overflow_check(in_range));
        } else if let Some((source, target, operand)) =
            checked_narrowing(self.world, self.f, i, failure)
        {
            let (fits, converted) = nodes::narrow_machine_integer(source, target, value(operand)?)?;
            self.sync_frame(out)?;
            out.push(crate::lean::overflow_check(fits));
            narrowed = Some(converted);
        }
        let rhs = match &i.op {
            Op::Constant(l) => Term::Ascribe {
                value: Box::new(nodes::typed_literal(l, &i.ty)?),
                ty: Box::new(self.ty(&i.ty)?),
            },
            // The CFG terminators carry every dispatch edge. The loop
            // marker produces unit and has no separate state transition.
            Op::Unit | Op::Loop => Term::Tuple(vec![]),
            Op::Try(operand) => {
                self.sync_frame(out)?;
                out.push(DoStatement::Bind {
                    pattern: syntax::Pattern::Bind(nodes::ident(&Local::Value(i.dest).raw_name())?),
                    action: crate::lean::try_action(value(*operand)?),
                });
                return Ok(());
            }
            Op::Read { root, path, .. } => {
                if let Some(function) = self
                    .world
                    .functions
                    .get(root)
                    .filter(|_| !self.f.locals.contains_key(root))
                {
                    if function.params.is_empty() {
                        Term::Lambda {
                            binders: vec![Binder {
                                name: None,
                                ty: Box::new(nodes::global(&["Unit"])),
                                kind: BinderKind::Explicit,
                            }],
                            body: Box::new(nodes::source_ref(root)?),
                        }
                    } else {
                        nodes::source_ref(root)?
                    }
                } else {
                    project(nodes::source_ref(root)?, path, self.f.locals.get(root))?
                }
            }
            Op::Closure { .. } => {
                let closure = &self.closures[&i.dest];
                let mut arguments = self.generic_args()?;
                arguments.extend(
                    closure
                        .captures
                        .iter()
                        .map(|capture| nodes::source_ref(capture).map(syntax::Argument::Positional))
                        .collect::<Result<Vec<_>, _>>()?,
                );
                let binders = if closure.params.is_empty() {
                    vec![Binder {
                        name: None,
                        ty: Box::new(nodes::global(&["Unit"])),
                        kind: BinderKind::Explicit,
                    }]
                } else {
                    closure
                        .params
                        .iter()
                        .enumerate()
                        .map(|(index, (_, ty))| {
                            Ok(Binder::explicit(
                                nodes::ident(&format!("$arg{index}"))?,
                                self.ty(ty)?,
                            ))
                        })
                        .collect::<Result<Vec<_>, String>>()?
                };
                for (index, _) in closure.params.iter().enumerate() {
                    arguments.push(syntax::Argument::Positional(nodes::source_ref(&format!(
                        "$arg{index}"
                    ))?));
                }
                Term::Lambda {
                    binders,
                    body: Box::new(apply(nodes::source_ref(&closure.name)?, arguments)),
                }
            }
            Op::Indirect { callee, args } => {
                let values = if args.is_empty() {
                    vec![Term::Tuple(vec![])]
                } else {
                    args.iter()
                        .map(|arg| value(arg.value))
                        .collect::<Result<Vec<_>, _>>()?
                };
                let call = Term::app(value(*callee)?, values);
                let states = args
                    .iter()
                    .filter(|arg| arg.pass == Pass::Inout)
                    .collect::<Vec<_>>();
                if states.is_empty() {
                    call
                } else {
                    let names = (0..states.len())
                        .map(|index| format!("$state{}_{}", i.dest, index))
                        .collect::<Vec<_>>();
                    let mut ps = vec![syntax::Pattern::Bind(nodes::ident(
                        &Local::Value(i.dest).raw_name(),
                    )?)];
                    ps.extend(
                        names
                            .iter()
                            .map(|name| nodes::ident(name).map(syntax::Pattern::Bind))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                    out.push(let_value(tuple_pattern(ps), None, call));
                    for (arg, new) in states.into_iter().zip(names) {
                        let place = arg
                            .place
                            .as_ref()
                            .ok_or("mutable indirect argument requires place")?;
                        out.push(let_value(
                            syntax::Pattern::Bind(nodes::ident(&place.root)?),
                            None,
                            nodes::update_place_typed(
                                self.world,
                                place,
                                nodes::source_ref(&new)?,
                                self.f.locals.get(&place.root),
                                &self.rec_structs,
                            )?,
                        ));
                    }
                    return Ok(());
                }
            }
            Op::Unary(op, _) | Op::Binary(op, _, _)
                if crate::float_math::lean_refusal(op).is_some() =>
            {
                return Err(crate::float_math::lean_refusal(op).unwrap());
            }
            Op::Unary(..) if let Some(converted) = narrowed => converted,
            Op::Unary(..)
                if let Some((conversion, source, target, operand)) =
                    total_machine_conversion(self.f, i) =>
            {
                let operand = value(operand)?;
                if conversion == Conversion::Saturating {
                    nodes::saturating_machine_integer(source, target, operand)?
                } else {
                    nodes::total_machine_integer(source, target, operand)?
                }
            }
            Op::Unary(op, v) => Term::Unary {
                op: match op.as_str() {
                    "-" => syntax::UnaryOp::Neg,
                    "!" => syntax::UnaryOp::BoolNot,
                    _ => return Err(format!("unsupported Lean unary operator {op}")),
                },
                value: Box::new(value(*v)?),
            },
            Op::Binary(op, a, b) => {
                let op = crate::numeric::wrapping_intrinsic(op).unwrap_or(op);
                if let Some(direction) = crate::numeric::wrapping_shift(op)
                    .or_else(|| crate::numeric::is_shift(op).then_some(op))
                {
                    let kind = self
                        .f
                        .values
                        .get(a)
                        .and_then(crate::numeric::IntegerKind::from_type);
                    let count_kind = self
                        .f
                        .values
                        .get(b)
                        .and_then(crate::numeric::IntegerKind::from_type);
                    nodes::shift_term(direction, kind, count_kind, value(*a)?, value(*b)?)?
                } else if let Some(op) = match op {
                    "<" => Some(syntax::BinaryOp::Lt),
                    "<=" => Some(syntax::BinaryOp::Le),
                    ">" => Some(syntax::BinaryOp::Gt),
                    ">=" => Some(syntax::BinaryOp::Ge),
                    _ => None,
                } {
                    Term::app(
                        nodes::global(&["Decidable", "decide"]),
                        [Term::binary(op, value(*a)?, value(*b)?)],
                    )
                } else {
                    let kind = self
                        .f
                        .values
                        .get(a)
                        .and_then(crate::numeric::IntegerKind::from_type);
                    nodes::arith_term(op, kind, value(*a)?, value(*b)?)?
                }
            }
            Op::Tuple(vs) => tuple(
                vs.iter()
                    .map(|v| value(*v))
                    .collect::<Result<Vec<_>, _>>()?,
            ),
            Op::Data(name, fields) => {
                let (_, variant) = self.world.constructor(name).ok_or("unknown Lean data")?;
                let values = variant
                    .fields
                    .iter()
                    .map(|field| {
                        fields
                            .iter()
                            .find(|(name, _)| name == &field.name)
                            .map(|(_, v)| value(*v))
                            .ok_or("missing Lean field")?
                    })
                    .collect::<Result<Vec<_>, _>>()?;
                Term::app(Term::Ref(self.constructor(name)?), values)
            }
            Op::Project(v, field) => project(
                value(*v)?,
                std::slice::from_ref(field),
                self.f.values.get(v),
            )?,
            Op::Bind { pattern, value: v } => {
                out.push(let_value(self.pattern(pattern)?, None, value(*v)?));
                Term::Tuple(vec![])
            }
            Op::Write {
                place,
                op,
                value: v,
            } => {
                let mut parts = place.split('.');
                let place = Place {
                    root: parts.next().ok_or("empty Lean write place")?.into(),
                    path: parts.map(str::to_owned).collect(),
                };
                let new = if op == "=" {
                    value(*v)?
                } else {
                    let kind = self
                        .f
                        .values
                        .get(v)
                        .and_then(crate::numeric::IntegerKind::from_type);
                    nodes::arith_term(
                        op.strip_suffix('=')
                            .ok_or("invalid Lean compound operator")?,
                        kind,
                        project(
                            nodes::source_ref(&place.root)?,
                            &place.path,
                            self.f.locals.get(&place.root),
                        )?,
                        value(*v)?,
                    )?
                };
                out.push(let_value(
                    syntax::Pattern::Bind(nodes::ident(&place.root)?),
                    None,
                    nodes::update_place_typed(
                        self.world,
                        &place,
                        new,
                        self.f.locals.get(&place.root),
                        &self.rec_structs,
                    )?,
                ));
                Term::Tuple(vec![])
            }
            Op::Call {
                callee,
                args,
                capability,
                ..
            } => {
                if let Some(refusal) = crate::float_math::lean_refusal(callee)
                    && !self.world.functions.contains_key(callee)
                {
                    return Err(refusal);
                }
                let Some(function) = self.world.functions.get(callee) else {
                    let (effect, op, index) =
                        row_operation(self.world, self.f, callee, capability.as_deref())
                            .ok_or("unknown effect operation")?;
                    if self.needs_sync() && self.world.effects.get(effect).is_none_or(|e| !e.linear)
                    {
                        self.sync_frame(out)?;
                    }
                    let mut arguments = Vec::new();
                    if capability.is_some() {
                        arguments.push(syntax::Argument::Named {
                            name: nodes::ident("self")?,
                            value: nodes::source_ref(&format!("$cap{index}"))?,
                        });
                    }
                    arguments.extend(
                        args.iter()
                            .map(|arg| value(arg.value).map(syntax::Argument::Positional))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                    out.push(DoStatement::Bind {
                        pattern: syntax::Pattern::Bind(nodes::ident(
                            &Local::Value(i.dest).raw_name(),
                        )?),
                        action: apply(crate::lean::effect_operation(effect, op)?, arguments),
                    });
                    return Ok(());
                };
                let delegate = has_effects(&function.effects);
                let vars = self.world.calls.get(&(i.span.start, i.span.end));
                let mut arguments = function
                    .generics
                    .iter()
                    .filter(|g| !g.row)
                    .filter_map(|g| {
                        vars.and_then(|v| v.get(&g.name)).map(|ty| {
                            Ok(syntax::Argument::Named {
                                name: nodes::ident(&g.name)?,
                                value: self.ty(ty)?,
                            })
                        })
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                if delegate {
                    if self.needs_sync()
                        && crate::lean::abortable_row(self.world, &function.effects)
                    {
                        self.sync_frame(out)?;
                    }
                    arguments.push(syntax::Argument::Named {
                        name: nodes::ident("m")?,
                        value: nodes::source_ref("m")?,
                    });
                    if self.labelled_row() {
                        for (index, requirement) in function.effects.instances.iter().enumerate() {
                            let mut req = requirement.clone();
                            if let Some(vars) = vars {
                                req.args = req.args.iter().map(|ty| substitute(ty, vars)).collect();
                            }
                            let source = evidence_index(self.world, self.f, &req)
                                .ok_or("effect requirement has no matching generator capability")?;
                            arguments.push(evidence_arg(index, source)?);
                        }
                    }
                }
                arguments.extend(
                    args.iter()
                        .map(|arg| value(arg.value).map(syntax::Argument::Positional))
                        .collect::<Result<Vec<_>, _>>()?,
                );
                let call = apply(nodes::source_ref(callee)?, arguments);
                let states = call_states(self.world, callee, args);
                if states.is_empty() {
                    if delegate {
                        out.push(DoStatement::Bind {
                            pattern: syntax::Pattern::Bind(nodes::ident(
                                &Local::Value(i.dest).raw_name(),
                            )?),
                            action: call,
                        });
                        return Ok(());
                    }
                    call
                } else {
                    let names = (0..states.len())
                        .map(|index| format!("$state{}_{}", i.dest, index))
                        .collect::<Vec<_>>();
                    let mut ps = vec![syntax::Pattern::Bind(nodes::ident(
                        &Local::Value(i.dest).raw_name(),
                    )?)];
                    ps.extend(
                        names
                            .iter()
                            .map(|name| nodes::ident(name).map(syntax::Pattern::Bind))
                            .collect::<Result<Vec<_>, _>>()?,
                    );
                    let pattern = tuple_pattern(ps);
                    if delegate {
                        out.push(DoStatement::Bind {
                            pattern,
                            action: call,
                        });
                    } else {
                        out.push(let_value(pattern, None, call));
                    }
                    for ((param, arg), state) in states.iter().zip(names) {
                        let place = arg
                            .place
                            .as_ref()
                            .ok_or("mutable Lean argument requires a place")?;
                        let paths = if param.projections.is_empty() {
                            vec![vec![]]
                        } else {
                            param.projections.clone()
                        };
                        for path in paths {
                            let new = project(nodes::source_ref(&state)?, &path, Some(&param.ty))?;
                            let mut projected = place.clone();
                            projected.path.extend(path);
                            out.push(let_value(
                                syntax::Pattern::Bind(nodes::ident(&projected.root)?),
                                None,
                                nodes::update_place_typed(
                                    self.world,
                                    &projected,
                                    new,
                                    self.f.locals.get(&projected.root),
                                    &self.rec_structs,
                                )?,
                            ));
                        }
                    }
                    return Ok(());
                }
            }
            Op::Tiled { op, args, .. } => {
                let arg_terms = args
                    .iter()
                    .map(|a| value(a.value))
                    .collect::<Result<Vec<_>, _>>()?;
                let (mutates, term) = nodes::tiled_op_term(op, &arg_terms)?;
                if mutates {
                    let place = args
                        .iter()
                        .find(|a| a.pass == Pass::Inout)
                        .and_then(|a| a.place.as_ref())
                        .ok_or("mutable TiledSeq argument requires a place")?;
                    out.push(let_value(
                        syntax::Pattern::Bind(nodes::ident(&place.root)?),
                        None,
                        nodes::update_place_typed(
                            self.world,
                            place,
                            term,
                            self.f.locals.get(&place.root),
                            &self.rec_structs,
                        )?,
                    ));
                    Term::Tuple(vec![])
                } else {
                    term
                }
            }
            Op::Fip { args, .. } => {
                let [arg] = args.as_slice() else {
                    return Err("Box op expects 1 argument".into());
                };
                value(arg.value)?
            }
            Op::Seq {
                op: SeqOp::Replace,
                args,
            } => {
                let [target, replacement] = args.as_slice() else {
                    return Err("replace needs two operands".into());
                };
                let place = target.place.as_ref().ok_or("replace requires a place")?;
                // Both operands are SSA values evaluated before the write.
                out.push(let_value(
                    syntax::Pattern::Bind(nodes::ident(&place.root)?),
                    None,
                    nodes::update_place_typed(
                        self.world,
                        place,
                        value(replacement.value)?,
                        self.f.locals.get(&place.root),
                        &self.rec_structs,
                    )?,
                ));
                value(target.value)?
            }
            Op::Exit { .. } => return Err(crate::loops::LEAN_REFUSAL.into()),
            _ => return Err("unsupported operation in Lean CFG extraction".into()),
        };
        out.push(let_value(
            syntax::Pattern::Bind(nodes::ident(&Local::Value(i.dest).raw_name())?),
            Some(self.ty(&i.ty)?),
            rhs,
        ));
        Ok(())
    }
}
fn project(mut base: Term, path: &[String], ty: Option<&Type>) -> Result<Term, String> {
    let mut current = ty;
    for field in path {
        if let Some(Type::Tuple(types)) = current
            && let Ok(index) = field.parse::<usize>()
        {
            if index >= types.len() {
                return Err("tuple projection is outside Lean tuple type".into());
            }
            for _ in 0..index {
                base = Term::Project {
                    base: Box::new(base),
                    projection: syntax::Projection::Tuple(std::num::NonZeroU32::new(2).unwrap()),
                };
            }
            if index + 1 < types.len() {
                base = Term::Project {
                    base: Box::new(base),
                    projection: syntax::Projection::Tuple(std::num::NonZeroU32::new(1).unwrap()),
                };
            }
            current = types.get(index);
        } else {
            base = Term::Project {
                base: Box::new(base),
                projection: syntax::Projection::Field(nodes::ident(field)?),
            };
            current = None;
        }
    }
    Ok(base)
}
