//! Native fork/join for the standard Pulse scope. Each worker has its
//! own codegen frame. The caller holds both captures and both result
//! places until the worker pool's acquire join.
use super::*;
use crate::ir::Op;

use crate::atomics::{PULSE_CHILDREN, pulse_pair};
const POINTER_BYTES: i32 = 8;

// A worker can run a stateless linear operation whose only action is
// tail resumption with a scalar. Project the argument of the resumption
// into the worker. No caller block, stack address or continuation crosses
// the thread boundary. The return clause still runs once after the join.
#[derive(Clone)]
pub(super) enum Resume {
    Capture(Variable, Type),
    Argument(usize),
    Literal(Box<Expr>),
}

pub(super) type Operations = BTreeMap<String, BTreeMap<String, Resume>>;

fn scalar_value(ty: &Type) -> bool {
    matches!(ty, Type::Named(name, args) if args.is_empty() && crate::numeric::is_scalar_name(name))
        || matches!(ty, Type::Tuple(fields) if fields.is_empty())
}

fn has_callable(info: &NativeInfo) -> bool {
    !info.targets.is_empty() || info.fields.values().any(has_callable)
}

impl<M: Module> Codegen<'_, '_, M> {
    fn worker_handler(&self, h: &Handler) -> Option<BTreeMap<String, Resume>> {
        let decl = self.world.effects.get(&h.effect.name)?;
        if !decl.linear || h.state.is_some() || h.region.is_some() {
            return None;
        }
        let mut operations = BTreeMap::new();
        for clause in &h.ops {
            let sig = decl.ops.iter().find(|op| op.name == clause.name)?;
            if !scalar_value(&sig.result)
                || sig
                    .params
                    .iter()
                    .any(|p| !scalar_value(&p.ty) || matches!(p.pass, Pass::Inout | Pass::Out))
            {
                return None;
            }
            let (last, bindings) = clause.pats.split_last()?;
            let PatternKind::Bind(k) = &last.kind else {
                return None;
            };
            let ExprKind::Call { callee, args, .. } = &clause.body.kind else {
                return None;
            };
            let [arg] = args.as_slice() else { return None };
            if !matches!(&callee.kind, ExprKind::Name(n) if n == k)
                || bindings
                    .iter()
                    .any(|p| !matches!(p.kind, PatternKind::Bind(_) | PatternKind::Wild))
            {
                return None;
            }
            let resume = match &arg.expr.kind {
                ExprKind::Name(n) => {
                    if let Some(i) = bindings
                        .iter()
                        .position(|p| matches!(&p.kind, PatternKind::Bind(arg) if arg == n))
                    {
                        Resume::Argument(i)
                    } else {
                        let ty = h.captured_types.get(n)?;
                        if !scalar_value(ty) {
                            return None;
                        }
                        Resume::Capture(*h.captured.get(n)?, ty.clone())
                    }
                }
                ExprKind::Literal(_) => Resume::Literal(Box::new(arg.expr.clone())),
                ExprKind::Tuple(fields) if fields.is_empty() => {
                    Resume::Literal(Box::new(arg.expr.clone()))
                }
                _ => return None,
            };
            operations.insert(clause.name.clone(), resume);
        }
        Some(operations)
    }

    pub(super) fn worker_operation(
        &mut self,
        identity: &str,
        op: &str,
        values: &[ir::Value],
    ) -> Result<Option<ir::Value>, String> {
        let Some(ops) = self.worker_operations.get(identity) else {
            return Ok(None);
        };
        let resume = ops
            .get(op)
            .ok_or("Pulse worker lacks a handler operation")?;
        Ok(Some(match resume.clone() {
            Resume::Capture(v, _) => self.b.use_var(v),
            Resume::Argument(i) => *values.get(i).ok_or("Pulse operation argument is missing")?,
            Resume::Literal(e) => self.expr(&e)?,
        }))
    }

    fn pulse_child(&self, value: ir::Value) -> Option<(NativeClosure, Operations)> {
        let info = self.info(value);
        let tag = info.targets.first()?.checked_sub(1)?;
        let closure = self.closures.get(tag)?;
        let ClosureTarget::Body {
            name,
            params,
            result,
        } = &closure.target
        else {
            return None;
        };
        let graph = self.program.functions.get(name)?;
        if info.targets.len() != 1
            || !params.is_empty()
            || !self.worker_operations.is_empty()
            || graph.effects.tail.is_some()
            || crate::source_analysis::contains_function(self.world, result)
            || crate::atomics::thread_affine(self.world, name, result)
        {
            return None;
        }
        // Function tags, continuations and per-thread allocation handles
        // cannot be reinterpreted in a worker's frame.
        for (_, ty, _, info) in &closure.captures {
            if crate::source_analysis::contains_function(self.world, ty)
                || has_callable(info)
                || crate::atomics::thread_affine(self.world, name, ty)
            {
                return None;
            }
        }
        for i in graph.blocks.iter().flat_map(|b| &b.instructions) {
            match &i.op {
                Op::Closure { .. } | Op::Handle { .. } | Op::Indirect { .. } => return None,
                Op::Call { callee, .. }
                    if crate::atomics::thread_affine(self.world, callee, &i.ty) =>
                {
                    return None;
                }
                _ => {}
            }
        }
        let mut operations = Operations::new();
        for identity in closure.capabilities.values() {
            if operations.contains_key(identity) {
                continue;
            }
            let handler = self.handlers.iter().find(|h| h.identity == *identity)?;
            operations.insert(identity.clone(), self.worker_handler(handler)?);
        }
        for effect in &graph.effects.instances {
            if !self
                .handlers
                .iter()
                .any(|h| h.effect.name == effect.name && operations.contains_key(&h.identity))
            {
                return None;
            }
        }
        Some((closure.clone(), operations))
    }

    pub(super) fn pulse_scope(
        &mut self,
        f: &Function,
        values: &[ir::Value],
        layout: &Layout,
        into: Option<ir::Value>,
    ) -> Result<Option<ir::Value>, String> {
        // Validate the declaration before its open effect row is bound
        // to this call's lexical capabilities.
        if !self.world.functions.get(&f.name).is_some_and(pulse_pair) || self.session.is_some() {
            return Ok(None);
        }
        let [left, right] = values else {
            return Ok(None);
        };
        let (Some(left), Some(right)) = (self.pulse_child(*left), self.pulse_child(*right)) else {
            return Ok(None);
        };
        let children = [left, right];
        let LayoutKind::Product(fields) = &layout.kind else {
            return Err("Pulse result is not a pair".into());
        };
        let output = self.alloc(layout.size);
        // Each payload word points into the caller's frame. Scalars spill
        // once, including wide integers. Aggregate borrows keep their address.
        let mut pointers = vec![output];
        for (child, operations) in &children {
            for (_, ty, home, _) in &child.captures {
                let pointer = match *home {
                    CaptureHome::Slot(slot) => self.control_stack_addr(slot, 0),
                    CaptureHome::Borrowed(address) => self.b.use_var(address),
                    CaptureHome::Word(var) => {
                        let value = self.b.use_var(var);
                        let capture = Layout::of(self.world, ty)?;
                        if capture.aggregate() {
                            value
                        } else {
                            let ptr = self.alloc(capture.size);
                            self.store(ptr, value, ty)?;
                            ptr
                        }
                    }
                };
                pointers.push(pointer);
            }
            for resume in operations.values().flat_map(|ops| ops.values()) {
                if let Resume::Capture(var, ty) = resume {
                    let value = self.use_var(*var);
                    let ptr = self.alloc(Layout::of(self.world, ty)?.size);
                    self.store(ptr, value, ty)?;
                    pointers.push(ptr);
                }
            }
        }
        let bytes = i32::try_from(pointers.len())
            .ok()
            .and_then(|n| n.checked_mul(POINTER_BYTES))
            .ok_or("Pulse capture frame too large")?;
        let frame = self.alloc(bytes as u32);
        for (offset, ptr) in (0..bytes).step_by(POINTER_BYTES as usize).zip(pointers) {
            self.b.ins().store(ir::MemFlags::new(), ptr, frame, offset);
        }
        let word = AbiParam::new(types::I64);
        let mut ctx = self.m.make_context();
        ctx.func.signature = self.m.make_signature();
        ctx.func.signature.params.extend([word, word]);
        ctx.func.signature.returns.push(word);
        let id = self
            .m
            .declare_anonymous_function(&ctx.func.signature)
            .map_err(|e| e.to_string())?;
        let mut fb = FunctionBuilderContext::new();
        let mut b = FunctionBuilder::new(&mut ctx.func, &mut fb);
        let entry = b.create_block();
        b.append_block_params_for_function_params(entry);
        b.switch_to_block(entry);
        let data = b.block_params(entry)[0];
        let index = b.block_params(entry)[1];
        let dest = b.ins().load(types::I64, ir::MemFlags::new(), data, 0);
        let blocks = [b.create_block(), b.create_block()];
        b.ins().brif(index, blocks[1], &[], blocks[0], &[]);
        let mut worker = Codegen::new(
            b,
            self.m,
            self.world,
            self.ids,
            self.program,
            self.denorm,
            self.source_locations,
            self.operands_only,
            self.abi,
        );
        let mut offset = POINTER_BYTES;
        for ((block, (mut child, mut operations)), field) in
            blocks.into_iter().zip(children).zip(fields)
        {
            worker.b.switch_to_block(block);
            for (_, ty, home, _) in &mut child.captures {
                let ptr = worker
                    .b
                    .ins()
                    .load(types::I64, ir::MemFlags::new(), data, offset);
                offset += POINTER_BYTES;
                if matches!(*home, CaptureHome::Borrowed(_)) {
                    let addr = worker.b.declare_var(worker.b.func.dfg.value_type(ptr));
                    worker.b.def_var(addr, ptr);
                    *home = CaptureHome::Borrowed(addr);
                    continue;
                }
                let value = worker.load(ptr, ty)?;
                let var = worker.b.declare_var(worker.b.func.dfg.value_type(value));
                worker.b.def_var(var, value);
                *home = CaptureHome::Word(var);
            }
            for resume in operations.values_mut().flat_map(|ops| ops.values_mut()) {
                if let Resume::Capture(var, ty) = resume {
                    let ptr = worker
                        .b
                        .ins()
                        .load(types::I64, ir::MemFlags::new(), data, offset);
                    offset += POINTER_BYTES;
                    let value = worker.load(ptr, ty)?;
                    *var = worker.b.declare_var(worker.b.func.dfg.value_type(value));
                    worker.b.def_var(*var, value);
                }
            }
            worker.worker_operations = operations;
            let ClosureTarget::Body { name, params, .. } = &child.target else {
                unreachable!()
            };
            let result = worker.invoke_closure_body(&child, name, params, &[])?;
            let slot = worker.b.ins().iadd_imm(dest, i64::from(field.offset));
            worker.store(slot, result, &field.ty)?;
            let done = worker.zero();
            worker.b.ins().return_(&[done]);
        }
        worker.b.seal_all_blocks();
        worker.b.finalize();
        self.m
            .define_function(id, &mut ctx)
            .map_err(|e| e.to_string())?;
        let fun = self.m.declare_func_in_func(id, self.b.func);
        let pointer = self.b.ins().func_addr(types::I64, fun);
        let count = self.b.ins().iconst(types::I64, PULSE_CHILDREN as i64);
        let mut sig = self.m.make_signature();
        sig.params.extend([word, word, word]);
        sig.returns.push(word);
        let runtime = self
            .m
            .declare_function("vesper_parallel_for", Linkage::Import, &sig)
            .map_err(|e| e.to_string())?;
        let runtime = self.m.declare_func_in_func(runtime, self.b.func);
        self.b.ins().call(runtime, &[pointer, frame, count]);
        if let Some(target) = into {
            self.copy_bytes(output, target, layout.size);
            Ok(Some(target))
        } else {
            Ok(Some(output))
        }
    }
}
