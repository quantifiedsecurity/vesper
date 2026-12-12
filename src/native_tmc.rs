//! Native destination passing for constructor-tail recursion (§4.4).
//! A recursive result may flow through a chain of boxed constructors
//! before reaching a return. Emit the chain outside-in, passing its last
//! destination to the next iteration. No observer, drop or failure can
//! see a partly built spine.
use super::*;
use crate::ir::{Argument, FunctionIr, Op, ValueId};

pub(super) struct Step<'a> {
    pub finish: ValueId,
    pub replaced: BTreeSet<ValueId>,
    arguments: &'a [Argument],
    spine: Vec<Constructor<'a>>,
}

struct Constructor<'a> {
    constructor: &'a str,
    fields: &'a [(String, ValueId)],
    hole: ValueId,
}

pub(super) fn plan<'a>(world: &World, f: &'a FunctionIr) -> Option<BTreeMap<usize, Step<'a>>> {
    let scalar = |ty: &Type| crate::check::is_scalar_type(ty) && ty.name() != "Never";
    if !crate::fip::active(world) || !world.adts.contains_key(f.result.name()) {
        return None;
    }
    // A list map may advance a borrowed input alongside the output
    // cursor. Its pattern bindings borrow the caller's heap, so no
    // iteration frees a box the backedge still references.
    let mut borrowed = false;
    for p in &f.params {
        if p.pass == Pass::Inout {
            return None;
        }
        if !scalar(&p.ty) {
            if borrowed || p.pass != Pass::In || p.ty != f.result {
                return None;
            }
            borrowed = true;
        }
    }
    if !f.bounds.is_empty()
        || !f.effects.instances.is_empty()
        || f.effects.tail.is_some()
        || f.locals
            .values()
            .any(|t| !(scalar(t) || borrowed && *t == f.result))
        || !f.box_drops_before_term.values().all(Vec::is_empty)
        || !f.box_drops_before_inst.values().all(Vec::is_empty)
        || !f.box_drops_after_inst.values().all(Vec::is_empty)
        || !f.fip_call_slots.is_empty()
        || !f.fip_join_slots.is_empty()
    {
        return None;
    }
    let mut steps = BTreeMap::new();
    let mut has_constructor = false;
    let borrowed_matches = if borrowed {
        crate::fip::borrowed_scrutinees(f)
    } else {
        BTreeSet::new()
    };
    for (index, block) in f.blocks.iter().enumerate() {
        let (body, exit) = match block.instructions.as_slice() {
            [body @ .., last]
                if let Op::Exit { owner, value } = &last.op
                    && *owner == f.name =>
            {
                (body, Some(*value))
            }
            all => (all, None),
        };
        let returns =
            |id| exit.map_or_else(|| crate::ir_opt::flows_to_return(f, index, id), |v| v == id);
        for (position, i) in body.iter().enumerate() {
            if i.fallible {
                return None;
            }
            match &i.op {
                Op::Call { callee, args, .. } if callee == &f.name => {
                    if i.ty != f.result {
                        return None;
                    }
                    let mut current = i.dest;
                    let mut spine = vec![];
                    let mut replaced = BTreeSet::from([current]);
                    let mut boxed = None;
                    for inst in &body[position + 1..] {
                        if inst.fallible {
                            return None;
                        }
                        match &inst.op {
                            Op::Fip {
                                op: crate::fip::FipOp::BoxNew,
                                args,
                            } if boxed.is_none()
                                && matches!(args.as_slice(), [a] if a.value == current)
                                && crate::fip::box_inner(world, &inst.ty) == Some(&f.result) =>
                            {
                                boxed = Some(inst.dest);
                            }
                            Op::Data(constructor, fields) if inst.ty == f.result => {
                                let hole = boxed.take()?;
                                if fields.iter().filter(|(_, id)| *id == hole).count() != 1
                                    || fields
                                        .iter()
                                        .any(|(_, id)| *id != hole && !scalar(&f.values[id]))
                                {
                                    return None;
                                }
                                spine.push(Constructor {
                                    constructor,
                                    fields,
                                    hole,
                                });
                                current = inst.dest;
                            }
                            // A constructor may have scalar fields after
                            // the hole. Evaluate only independent, total
                            // operands before starting the next iteration.
                            Op::Read { .. } | Op::Constant(_) | Op::Binary(..) | Op::Unary(..)
                                if scalar(&inst.ty)
                                    && crate::ir_inline::operands(&inst.op)
                                        .iter()
                                        .all(|id| scalar(&f.values[id])) =>
                            {
                                continue;
                            }
                            _ => return None,
                        }
                        replaced.insert(inst.dest);
                    }
                    if boxed.is_some() || body.last()?.dest != current || !returns(current) {
                        return None;
                    }
                    has_constructor |= !spine.is_empty();
                    steps.insert(
                        index,
                        Step {
                            finish: current,
                            replaced,
                            arguments: args,
                            spine,
                        },
                    );
                    break;
                }
                Op::Call { callee, args, .. }
                    if scalar(&i.ty)
                        && args
                            .iter()
                            .all(|a| a.pass != Pass::Inout && scalar(&f.values[&a.value]))
                        && world.functions.get(callee).is_some_and(|g| {
                            g.effects.instances.is_empty() && g.effects.tail.is_none()
                        }) => {}
                Op::Data(_, fields) if fields.iter().all(|(_, id)| scalar(&f.values[id])) => {}
                Op::Read { pass, path, .. }
                    if scalar(&i.ty)
                        || (borrowed
                            && i.ty == f.result
                            && path.is_empty()
                            && (*pass == Pass::In || borrowed_matches.contains(&i.dest))) => {}
                Op::Bind { value, .. }
                    if scalar(&f.values[value]) || borrowed_matches.contains(value) => {}
                Op::Constant(_) | Op::Binary(..) | Op::Unary(..) | Op::Unit => {}
                _ => return None,
            }
        }
    }
    has_constructor.then_some(steps)
}

impl<M: Module> Codegen<'_, '_, M> {
    pub(super) fn tmc_header(&mut self, f: &FunctionIr, root: ir::Value) -> (ir::Block, ir::Value) {
        let header = self.b.create_block();
        let cursor = self
            .b
            .append_block_param(header, self.m.target_config().pointer_type());
        let mut initial = vec![root.into()];
        let mut bindings = vec![];
        for p in &f.params {
            let var = self.vars[&p.name];
            let value = self.use_var(var);
            let next = self
                .b
                .append_block_param(header, self.b.func.dfg.value_type(value));
            initial.push(value.into());
            bindings.push((var, next));
        }
        self.jump(header, &initial);
        self.b.switch_to_block(header);
        for (var, value) in bindings {
            self.def_var(var, value);
        }
        (header, cursor)
    }

    pub(super) fn tmc_step(
        &mut self,
        f: &FunctionIr,
        step: &Step<'_>,
        header: ir::Block,
        cursor: ir::Value,
        registers: &BTreeMap<ValueId, Variable>,
    ) -> Result<(), String> {
        let mut cursor = cursor;
        let layout = Layout::of(self.world, &f.result)?;
        for node in step.spine.iter().rev() {
            let next = self.fip_box_alloc(layout.size)?;
            let mut values = BTreeMap::new();
            for (_, id) in node.fields {
                values.insert(
                    *id,
                    if *id == node.hole {
                        next
                    } else {
                        self.use_var(registers[id])
                    },
                );
            }
            let fields = node
                .fields
                .iter()
                .map(|(name, id)| Ok((name.clone(), self.ir_temp(*id, &values, &f.values)?)))
                .collect::<Result<Vec<_>, String>>()?;
            self.data_into(
                Some(node.constructor),
                fields.iter().map(|(name, e)| (name.clone(), e)).collect(),
                &f.result,
                Some(cursor),
                &BTreeSet::new(),
            )?;
            cursor = next;
        }
        let mut args = vec![cursor.into()];
        for arg in step.arguments {
            args.push(self.use_var(registers[&arg.value]).into());
        }
        self.jump(header, &args);
        Ok(())
    }
}
