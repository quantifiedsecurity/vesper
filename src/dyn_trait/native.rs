//! Native (Cranelift JIT and object) lowering of second-class trait objects
//! ([`crate::dyn_trait`], manuscript §7.1): the `{data, vtable}` pair a
//! coercion builds on the caller's stack, the vtable data objects, the
//! indirect slot call, and the drop of an unconsumed `sink dyn` parameter.
use super::*;
use crate::dyn_trait::{BOXED_HEADER, VTABLE_HEADER, VTable};
use cranelift_codegen::ir::{self, AbiParam, InstBuilder, MemFlags, condcodes::IntCC, types};
use cranelift_module::{DataDescription, FuncOrDataId, Linkage, Module};

impl<M: Module> Codegen<'_, '_, M> {
    /// The object a `dyn` parameter of type `object` receives for `arg` of
    /// the concrete type `actual`, passed `pass`: a 16-byte stack pair of
    /// the argument's address and its vtable. Nothing is allocated on the
    /// heap. A scalar `inout` local is stored to memory for the call and
    /// reloaded after it (`restores`), as for any `inout` scalar.
    pub(super) fn dyn_coerce(
        &mut self,
        arg: &Arg,
        pass: Pass,
        actual: &Type,
        object: &Type,
        restores: &mut Vec<(Variable, ir::Value, Type)>,
    ) -> Result<ir::Value, String> {
        let actual = crate::numeric::default_type(actual);
        let vtable = self
            .world
            .dyn_objects
            .vtable(object, &actual)
            .cloned()
            .ok_or_else(|| format!("no vtable of {actual} as `{object}`"))?;
        let layout = Layout::of(self.world, &actual)?;
        let data = if pass == Pass::Inout {
            let ptr = self.address(&arg.expr)?;
            if !layout.aggregate()
                && let ExprKind::Name(n) = &arg.expr.kind
            {
                let var = *self.vars.get(n).ok_or("unknown mutable scalar")?;
                let value = self.use_var(var);
                if self
                    .control_words::<0>(
                        crate::codegen_swap::control::DYN_STORE_WORD,
                        &[
                            crate::codegen_swap::word(ptr),
                            crate::codegen_swap::word(value),
                        ],
                    )
                    .is_none()
                {
                    self.b.ins().store(MemFlags::new(), value, ptr, 0);
                }
                restores.push((var, ptr, actual.clone()));
            }
            ptr
        } else if layout.aggregate() {
            if pass == Pass::In && crate::check::Place::from_expr(&arg.expr).is_some() {
                self.address(&arg.expr)?
            } else {
                self.expr(&arg.expr)?
            }
        } else {
            let value = self.expr(&arg.expr)?;
            let slot = self.alloc_uninit(8);
            if self
                .control_words::<0>(
                    crate::codegen_swap::control::DYN_STORE_WORD,
                    &[
                        crate::codegen_swap::word(slot),
                        crate::codegen_swap::word(value),
                    ],
                )
                .is_none()
            {
                self.b.ins().store(MemFlags::new(), value, slot, 0);
            }
            slot
        };
        let table = self.dyn_vtable(&vtable)?;
        let pair = self.alloc_uninit(16);
        if self
            .control_words::<0>(
                crate::codegen_swap::control::DYN_PAIR_INIT,
                &[
                    crate::codegen_swap::word(pair),
                    crate::codegen_swap::word(data),
                    crate::codegen_swap::word(table),
                ],
            )
            .is_none()
        {
            self.b.ins().store(MemFlags::new(), data, pair, 0);
            self.b.ins().store(MemFlags::new(), table, pair, 8);
        }
        Ok(pair)
    }

    /// A call through slot `slot`: replaces the receiver's object pair
    /// (`values[0]`) by its data pointer and returns the slot's function.
    pub(super) fn dyn_dispatch(
        &mut self,
        values: &mut [ir::Value],
        slot: usize,
    ) -> Result<ir::Value, String> {
        let pair = *values.first().ok_or("a vtable call lacks its receiver")?;
        let offset = VTABLE_HEADER + 8 * i32::try_from(slot).map_err(|e| e.to_string())?;
        if let Some([data, target]) = self.control_words(
            crate::codegen_swap::control::DYN_DISPATCH,
            &[crate::codegen_swap::word(pair), offset as i64 as u64],
        ) {
            values[0] = ir::Value::from_u32(data as u32);
            return Ok(ir::Value::from_u32(target as u32));
        }
        let data = self.b.ins().load(types::I64, MemFlags::trusted(), pair, 0);
        let table = self.b.ins().load(types::I64, MemFlags::trusted(), pair, 8);
        values[0] = data;
        Ok(self.b.ins().load(
            types::I64,
            MemFlags::trusted().with_readonly(),
            table,
            offset,
        ))
    }

    /// A call through slot `slot` on a boxed receiver (§7.3): replaces the
    /// receiver (the box's block, whatever the method's pass) by the
    /// value's address and returns the slot's function and the block.
    pub(super) fn dyn_dispatch_boxed(
        &mut self,
        values: &mut [ir::Value],
        slot: usize,
    ) -> Result<(ir::Value, ir::Value), String> {
        let block = *values.first().ok_or("a vtable call lacks its receiver")?;
        let offset = VTABLE_HEADER + 8 * i32::try_from(slot).map_err(|e| e.to_string())?;
        if let Some([data, target]) = self.control_words(
            crate::codegen_swap::control::DYN_DISPATCH_BOXED,
            &[
                crate::codegen_swap::word(block),
                BOXED_HEADER as u64,
                offset as i64 as u64,
            ],
        ) {
            values[0] = ir::Value::from_u32(data as u32);
            return Ok((ir::Value::from_u32(target as u32), block));
        }
        let table = self.b.ins().load(types::I64, MemFlags::trusted(), block, 0);
        values[0] = self.b.ins().iadd_imm(block, BOXED_HEADER);
        let target = self.b.ins().load(
            types::I64,
            MemFlags::trusted().with_readonly(),
            table,
            offset,
        );
        Ok((target, block))
    }

    /// The object pair a boxed object `arg` lends to a `dyn` parameter
    /// (§7.3): `{value address, vtable}` on the caller's stack, and the
    /// box's block. Nothing is allocated.
    pub(super) fn dyn_lend_boxed(
        &mut self,
        arg: &Arg,
        _pass: Pass,
    ) -> Result<(ir::Value, ir::Value), String> {
        let block = self.expr(&arg.expr)?;
        let (data, table) = if let Some([data, table]) = self.control_words(
            crate::codegen_swap::control::DYN_BOXED_PARTS,
            &[crate::codegen_swap::word(block), BOXED_HEADER as u64],
        ) {
            (
                ir::Value::from_u32(data as u32),
                ir::Value::from_u32(table as u32),
            )
        } else {
            let table = self.b.ins().load(types::I64, MemFlags::trusted(), block, 0);
            let data = self.b.ins().iadd_imm(block, BOXED_HEADER);
            (data, table)
        };
        let pair = self.alloc_uninit(16);
        if self
            .control_words::<0>(
                crate::codegen_swap::control::DYN_PAIR_INIT,
                &[
                    crate::codegen_swap::word(pair),
                    crate::codegen_swap::word(data),
                    crate::codegen_swap::word(table),
                ],
            )
            .is_none()
        {
            self.b.ins().store(MemFlags::new(), data, pair, 0);
            self.b.ins().store(MemFlags::new(), table, pair, 8);
        }
        Ok((pair, block))
    }

    /// `Box::new(value)` typed `Box[dyn Trait]` (§7.3): one heap block
    /// holding the vtable address and then the value of type `actual`.
    pub(super) fn dyn_box_new(
        &mut self,
        value: ir::Value,
        actual: &Type,
        object: &Type,
    ) -> Result<ir::Value, String> {
        let actual = crate::numeric::default_type(actual);
        let vtable = self
            .world
            .dyn_objects
            .vtable(object, &actual)
            .cloned()
            .ok_or_else(|| format!("no vtable of {actual} as `{object}`"))?;
        let layout = Layout::of(self.world, &actual)?;
        let block = self.fip_box_alloc(layout.size + BOXED_HEADER as u32)?;
        let table = self.dyn_vtable(&vtable)?;
        let data = if let Some([data]) = self.control_words(
            crate::codegen_swap::control::DYN_BOX_INIT,
            &[
                crate::codegen_swap::word(block),
                crate::codegen_swap::word(table),
                BOXED_HEADER as u64,
            ],
        ) {
            ir::Value::from_u32(data as u32)
        } else {
            self.b.ins().store(MemFlags::new(), table, block, 0);
            self.b.ins().iadd_imm(block, BOXED_HEADER)
        };
        self.store(data, value, &actual)?;
        Ok(block)
    }

    /// A call through slot `slot` whose trait method performs handler
    /// effects (§7.3, #1063). Handlers are specialized into the code that
    /// reaches them, so such a slot is not a compiled function: the call
    /// compares the receiver's vtable with every vtable the program has for
    /// the object type and, in the matching branch, calls the selected
    /// conformance method under the caller's handlers, exactly as a static
    /// call would. `stub` is the vtable stub at the call's type arguments;
    /// a receiver whose vtable is none of them traps.
    pub(super) fn dyn_call_effectful(
        &mut self,
        slot: usize,
        stub: &Function,
        args: &[Arg],
        site: &Expr,
        into: Option<ir::Value>,
    ) -> Result<ir::Value, String> {
        let receiver = stub
            .params
            .first()
            .ok_or("a vtable call lacks its receiver")?;
        let receiver_arg = args.first().ok_or("a vtable call lacks its receiver")?;
        let boxed = crate::dyn_trait::is_boxed(&receiver.ty);
        let object = if boxed {
            crate::dyn_trait::boxed_object(&receiver.ty)
                .cloned()
                .ok_or("a boxed receiver lacks its object type")?
        } else {
            receiver.ty.clone()
        };
        let object = crate::numeric::default_type(&object);
        // The receiver: the box's block, or the object's `{data, vtable}`
        // pair (an `in`/`inout` place or a `sink` value).
        let (data, table, block) = if boxed {
            let block = self.expr(&receiver_arg.expr)?;
            let (data, table) = if let Some([data, table]) = self.control_words(
                crate::codegen_swap::control::DYN_BOXED_PARTS,
                &[crate::codegen_swap::word(block), BOXED_HEADER as u64],
            ) {
                (
                    ir::Value::from_u32(data as u32),
                    ir::Value::from_u32(table as u32),
                )
            } else {
                let table = self.b.ins().load(types::I64, MemFlags::trusted(), block, 0);
                let data = self.b.ins().iadd_imm(block, BOXED_HEADER);
                (data, table)
            };
            (data, table, Some(block))
        } else {
            let pair = if receiver.pass != Pass::Sink
                && crate::check::Place::from_expr(&receiver_arg.expr).is_some()
            {
                self.address(&receiver_arg.expr)?
            } else {
                self.expr(&receiver_arg.expr)?
            };
            let (data, table) = if let Some([data, table]) = self.control_words(
                crate::codegen_swap::control::DYN_PAIR_PARTS,
                &[crate::codegen_swap::word(pair)],
            ) {
                (
                    ir::Value::from_u32(data as u32),
                    ir::Value::from_u32(table as u32),
                )
            } else {
                let data = self.b.ins().load(types::I64, MemFlags::trusted(), pair, 0);
                let table = self.b.ins().load(types::I64, MemFlags::trusted(), pair, 8);
                (data, table)
            };
            (data, table, None)
        };
        // The other arguments are evaluated once, before the dispatch; an
        // `inout` argument stays a place each branch lends.
        let mut rest = vec![];
        for (index, (arg, param)) in args.iter().zip(&stub.params).enumerate().skip(1) {
            if param.pass == Pass::Inout {
                rest.push(arg.clone());
                continue;
            }
            let value = if Layout::of(self.world, &param.ty)?.aggregate()
                && param.pass == Pass::In
                && crate::check::Place::from_expr(&arg.expr).is_some()
            {
                self.address(&arg.expr)?
            } else {
                self.expr(&arg.expr)?
            };
            let name = format!("$dyn_arg{}_{}", value.as_u32(), index);
            let variable = self.b.declare_var(self.b.func.dfg.value_type(value));
            self.def_var(variable, value);
            self.vars.insert(name.clone(), variable);
            self.local_types.insert(name.clone(), param.ty.clone());
            rest.push(Arg {
                pass: arg.pass,
                explicit: arg.explicit,
                projections: arg.projections.clone(),
                expr: Expr {
                    kind: ExprKind::Name(name),
                    span: 0..0,
                },
            });
        }
        let result_layout = Layout::of(self.world, &stub.result)?;
        let join_ty = if result_layout.aggregate() {
            self.m.target_config().pointer_type()
        } else {
            scalar(&stub.result, &[])?
        };
        let join = self.control_join_block(join_ty);
        let vtables = self
            .world
            .dyn_objects
            .vtables
            .iter()
            .filter(|v| crate::numeric::default_type(&v.object) == object)
            .cloned()
            .collect::<Vec<_>>();
        // Only vtables this program builds can reach the receiver: one whose
        // slot functions were never discovered from the entry is skipped.
        let mut reachable = vec![];
        for vtable in vtables {
            let mut built = true;
            for (name, vars) in &vtable.methods {
                if !specialized_function(self.world, &concrete(self.world, name, vars)?)
                    && !self.ids.contains_key(&instance_key(name, vars))
                {
                    built = false;
                    break;
                }
            }
            if built {
                reachable.push(vtable);
            }
        }
        let vtables = reachable;
        let scope = self.vars.clone();
        let types_scope = self.local_types.clone();
        for vtable in &vtables {
            let (method, vars) = vtable
                .methods
                .get(slot)
                .cloned()
                .ok_or("a vtable lacks the called slot")?;
            let address = self.dyn_vtable(vtable)?;
            let no = if let Some([_yes, no]) = self.control_words(
                crate::codegen_swap::control::DYN_CANDIDATE,
                &[
                    crate::codegen_swap::word(table),
                    crate::codegen_swap::word(address),
                ],
            ) {
                ir::Block::from_u32(no as u32)
            } else {
                let yes = self.b.create_block();
                let no = self.b.create_block();
                let matches = self.b.ins().icmp(IntCC::Equal, table, address);
                self.branch(matches, yes, &[], no, &[]);
                self.b.switch_to_block(yes);
                no
            };
            let self_ty = crate::numeric::default_type(&vtable.self_ty);
            let name = format!("$dyn_self{}", data.as_u32());
            let mut value_at = data;
            if let Some(block) = block
                && receiver.pass == Pass::Sink
            {
                // `sink self` moves the value out of the box, and the block
                // is freed before the call: a handler that never resumes
                // leaves nothing behind.
                let size = Layout::of(self.world, &self_ty)?.size.div_ceil(8) * 8;
                let copy = self.alloc_uninit(size);
                self.copy_bytes(data, copy, size);
                self.fip_box_free(block)?;
                value_at = copy;
            }
            self.bind_alias(
                &Pattern {
                    integer_kind: None,
                    float_kind: None,
                    kind: PatternKind::Bind(name.clone()),
                    span: 0..0,
                },
                value_at,
                &self_ty,
            )?;
            self.local_types.insert(name.clone(), self_ty);
            let mut call_args = vec![Arg {
                pass: receiver.pass,
                explicit: true,
                projections: Vec::new(),
                expr: Expr {
                    kind: ExprKind::Name(name),
                    span: 0..0,
                },
            }];
            call_args.extend(rest.iter().cloned());
            self.forced_call_vars = Some(vars);
            let value = self.call_function_into(&method, &call_args, site, None);
            self.forced_call_vars = None;
            let value = value?;
            self.control_jump(join, &[value.into()]);
            self.vars = scope.clone();
            self.local_types = types_scope.clone();
            self.control_switch_block(no);
        }
        self.control_trap(3);
        let result = self.control_switch_param(join, 0);
        Ok(match into {
            Some(out) if result_layout.aggregate() => {
                self.copy_bytes(result, out, result_layout.size);
                out
            }
            _ => result,
        })
    }

    /// The vtable words of a `body` request (#3987): for each
    /// `Box::new` typed `Box[dyn T]` of the body, in instruction order, a
    /// [`VTABLE_SITE`](crate::codegen_swap::body::VTABLE_SITE) word holding
    /// the vtable's slot count, then each slot's function id (with
    /// [`SLOT_BY_VALUE`](crate::codegen_swap::body::SLOT_BY_VALUE) when its
    /// `self` is a by-value scalar), or `NO_CALLEE` for a slot the walk
    /// reaches another way. A site with no vtable lists no slots.
    pub(super) fn dyn_box_slot_words(&self, body: &crate::ir::FunctionIr) -> Vec<u64> {
        use crate::codegen_swap::body::{NO_CALLEE, SLOT_BY_VALUE, VTABLE_SITE};
        let mut out = Vec::new();
        for inst in body.blocks.iter().flat_map(|b| &b.instructions) {
            let crate::ir::Op::Fip { op, args } = &inst.op else {
                continue;
            };
            if !matches!(op, crate::fip::FipOp::BoxNew) {
                continue;
            }
            let ty = crate::numeric::default_type(&substitute(&inst.ty, &self.generic_vars));
            let Some(object) = crate::dyn_trait::boxed_object(&ty) else {
                continue;
            };
            let Some(actual) = args
                .first()
                .and_then(|a| body.values.get(&a.value))
                .map(|t| crate::numeric::default_type(&substitute(t, &self.generic_vars)))
                .filter(|t| !crate::dyn_trait::is_object(t))
            else {
                continue;
            };
            let Some(vtable) = self.world.dyn_objects.vtable(object, &actual) else {
                out.push(VTABLE_SITE);
                continue;
            };
            out.push(VTABLE_SITE | vtable.methods.len() as u64);
            for (name, vars) in &vtable.methods {
                let word = (|| {
                    let f = concrete(self.world, name, vars).ok()?;
                    if specialized_function(self.world, &f) {
                        return None;
                    }
                    let id = self.ids.get(&instance_key(name, vars))?;
                    let receiver = f.params.first()?;
                    let by_value = !(Layout::of(self.world, &receiver.ty).ok()?.aggregate()
                        || receiver.pass == Pass::Inout);
                    Some(u64::from(id.as_u32()) | if by_value { SLOT_BY_VALUE } else { 0 })
                })();
                out.push(word.unwrap_or(NO_CALLEE));
            }
        }
        out
    }

    /// The callee word of a call of vtable stub `callee` (slot `slot`) with
    /// arguments `args`: [`DYN_CALL`] and the slot when the body hook can
    /// emit the call (a boxed receiver, scalar `in` arguments and a scalar
    /// result, no failure or handler effect), else `None`.
    pub(super) fn dyn_call_word(
        &self,
        callee: &str,
        slot: usize,
        args: &[crate::ir::Argument],
        capability: Option<&str>,
        span: &crate::ast::Span,
    ) -> Option<u64> {
        let source = self.world.functions.get(callee)?;
        if capability.is_some()
            || source.effects.tail.is_some()
            || !source.effects.instances.is_empty()
            || args.len() != source.params.len()
        {
            return None;
        }
        let site = Expr {
            kind: ExprKind::Tuple(vec![]),
            span: span.clone(),
        };
        let raw_vars = call_vars(self.world, &site, &self.generic_vars);
        let vars = self.world.dyn_objects.erase(callee, &raw_vars);
        let f = concrete(self.world, callee, &vars).ok()?;
        if specialized_function(self.world, &f)
            || fail_only(self.world, &f)
            || crate::fip::uses_caller_slot(self.world, &f)
        {
            return None;
        }
        let scalar_type = |t: &Type| {
            !crate::seq::is_seq_type(t)
                && !crate::seq::is_slice_type(t)
                && !matches!(t, Type::Function { .. })
                && !contains_function(self.world, t)
                && Layout::of(self.world, t).is_ok_and(|l| !l.aggregate())
                && scalar(t, &[]).is_ok()
        };
        let (receiver, rest) = f.params.split_first()?;
        let (receiver_arg, rest_args) = args.split_first()?;
        if !crate::dyn_trait::is_boxed(&receiver.ty)
            || !matches!(receiver.pass, Pass::In | Pass::Inout)
            || receiver_arg.pass != receiver.pass
            || !scalar_type(&f.result)
            || !rest
                .iter()
                .zip(rest_args)
                .all(|(p, a)| p.pass == Pass::In && a.pass == Pass::In && scalar_type(&p.ty))
        {
            return None;
        }
        Some(crate::codegen_swap::body::DYN_CALL | slot as u64)
    }

    /// The address of `vtable`'s data object, emitted once per compilation
    /// (layout in [`crate::dyn_trait`]).
    fn dyn_vtable(&mut self, vtable: &VTable) -> Result<ir::Value, String> {
        let symbol = format!(
            "__vesper_vtable_{:016x}",
            fnv1a64(&format!("{:?}|{:?}", vtable.object, vtable.self_ty))
        );
        let words = 4 + vtable.methods.len();
        let existing = match self.m.get_name(&symbol) {
            Some(FuncOrDataId::Data(id)) => Some(id),
            Some(_) => return Err(format!("{symbol} collides with a function symbol")),
            None => None,
        };
        if crate::codegen_swap::hook(crate::codegen_swap::Family::Control).is_some() {
            let (self_size, drop, entries) = if existing.is_none() {
                let layout = Layout::of(self.world, &vtable.self_ty)?;
                let drop = if crate::fip::elem_needs_drop(self.world, &vtable.self_ty) {
                    Some(dyn_drop_helper(self.m, self.world, &vtable.self_ty)?)
                } else {
                    None
                };
                let mut entries = Vec::new();
                for (slot, (name, vars)) in vtable.methods.iter().enumerate() {
                    if specialized_function(self.world, &concrete(self.world, name, vars)?) {
                        continue;
                    }
                    entries.push((slot as u64, self.dyn_slot_entry(vtable, name, vars)?));
                }
                (u64::from(layout.size), drop, entries)
            } else {
                (0, None, Vec::new())
            };
            let mut req = Vec::with_capacity(6 + entries.len() * 2 + symbol.len().div_ceil(8));
            req.push(words as u64);
            req.push(self_size);
            req.push(u64::from(drop.is_some()));
            req.push(drop.map_or(0, |d| u64::from(d.as_u32())));
            req.push(entries.len() as u64);
            for (slot, func) in entries {
                req.push(slot);
                req.push(u64::from(func.as_u32()));
            }
            crate::codegen_swap::pack_bytes_words(symbol.as_bytes(), &mut req);
            if let Some([addr]) = self.control_words(crate::codegen_swap::control::DYN_VTABLE, &req)
            {
                return Ok(ir::Value::from_u32(addr as u32));
            }
        }
        let id = match existing {
            Some(id) => id,
            None => {
                let mut bytes = vec![0u8; words * 8];
                let layout = Layout::of(self.world, &vtable.self_ty)?;
                bytes[16..24].copy_from_slice(&u64::from(layout.size).to_le_bytes());
                bytes[24..32].copy_from_slice(&8u64.to_le_bytes());
                let mut description = DataDescription::new();
                description.define(bytes.into_boxed_slice());
                description.set_align(8);
                if crate::fip::elem_needs_drop(self.world, &vtable.self_ty) {
                    let drop = dyn_drop_helper(self.m, self.world, &vtable.self_ty)?;
                    let reference = self.m.declare_func_in_data(drop, &mut description);
                    description.write_function_addr(0, reference);
                }
                for (slot, (name, vars)) in vtable.methods.iter().enumerate() {
                    if specialized_function(self.world, &concrete(self.world, name, vars)?) {
                        // Reached by `dyn_call_effectful`, never through
                        // the slot: its handler effects are specialized.
                        continue;
                    }
                    let entry = self.dyn_slot_entry(vtable, name, vars)?;
                    let reference = self.m.declare_func_in_data(entry, &mut description);
                    description.write_function_addr(32 + 8 * slot as u32, reference);
                }
                let id = self
                    .m
                    .declare_data(&symbol, Linkage::Local, false, false)
                    .map_err(|e| e.to_string())?;
                self.m
                    .define_data(id, &description)
                    .map_err(|e| e.to_string())?;
                id
            }
        };
        let global = self.m.declare_data_in_func(id, self.b.func);
        let pointer = self.m.target_config().pointer_type();
        Ok(self.b.ins().symbol_value(pointer, global))
    }

    /// The function a vtable slot holds: the slot function (`name` at
    /// `vars`) itself when it takes `self` by address, or an adapter that
    /// loads a by-value scalar `self` first.
    fn dyn_slot_entry(
        &mut self,
        vtable: &VTable,
        name: &str,
        vars: &BTreeMap<String, Type>,
    ) -> Result<FuncId, String> {
        let key = instance_key(name, vars);
        let id = *self
            .ids
            .get(&key)
            .ok_or_else(|| format!("missing vtable slot function '{key}'"))?;
        let f = concrete(self.world, name, vars)?;
        let receiver = f.params.first().ok_or("a vtable slot lacks `self`")?;
        let by_value =
            !(Layout::of(self.world, &receiver.ty)?.aggregate() || receiver.pass == Pass::Inout);
        let abi = self.abi.of(&key);
        let mut expected = f.clone();
        expected.params[0].ty = crate::dyn_trait::object(
            crate::dyn_trait::object_trait(&vtable.object)
                .cloned()
                .unwrap_or(Type::Infer),
        );
        let slot_abi = self.abi.slot(self.world, &expected)?;
        if abi != slot_abi {
            return Err(format!(
                "vtable slot '{key}' has another calling convention than its trait method"
            ));
        }
        if !by_value {
            return Ok(id);
        }
        let symbol = format!("__vesper_dyn_adapt_{:016x}", fnv1a64(&key));
        if let Some(FuncOrDataId::Func(adapter)) = self.m.get_name(&symbol) {
            return Ok(adapter);
        }
        let target = signature_with_abi(&*self.m, self.world, &f, false, abi)?;
        let mut sig = target.clone();
        let receiver_index = usize::from(
            Layout::of(self.world, &f.result)?.aggregate() && abi.result_words.is_none(),
        );
        let loaded = sig.params[receiver_index].value_type;
        let ptr_ty = self.m.target_config().pointer_type();
        sig.params[receiver_index] = AbiParam::new(ptr_ty);
        if crate::codegen_swap::hook(crate::codegen_swap::Family::Control).is_some() {
            let mut req = Vec::with_capacity(
                7 + sig.params.len() + sig.returns.len() + symbol.len().div_ceil(8),
            );
            req.push(u64::from(id.as_u32()));
            req.push(receiver_index as u64);
            req.push(crate::codegen_swap::ty_code(loaded));
            req.push(crate::codegen_swap::ty_code(ptr_ty));
            req.push(sig.params.len() as u64);
            for p in &sig.params {
                req.push(crate::codegen_swap::ty_code(p.value_type));
            }
            req.push(sig.returns.len() as u64);
            for r in &sig.returns {
                req.push(crate::codegen_swap::ty_code(r.value_type));
            }
            crate::codegen_swap::pack_bytes_words(symbol.as_bytes(), &mut req);
            if let Some([adapter]) =
                self.control_words(crate::codegen_swap::control::DYN_SLOT_ADAPTER, &req)
            {
                return Ok(FuncId::from_u32(adapter as u32));
            }
        }
        let jit = crate::native::is_host_module::<M>();
        let linkage = if jit {
            Linkage::Preemptible
        } else {
            Linkage::Local
        };
        let adapter = self
            .m
            .declare_function(&symbol, linkage, &sig)
            .map_err(|e| e.to_string())?;
        let mut ctx = self.m.make_context();
        ctx.func.signature = sig;
        let mut fb_ctx = FunctionBuilderContext::new();
        {
            let mut h = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
            let entry = h.create_block();
            h.append_block_params_for_function_params(entry);
            h.switch_to_block(entry);
            let mut args = h.block_params(entry).to_vec();
            args[receiver_index] =
                h.ins()
                    .load(loaded, MemFlags::trusted(), args[receiver_index], 0);
            let callee = self.m.declare_func_in_func(id, h.func);
            let call = h.ins().call(callee, &args);
            let results = h.inst_results(call).to_vec();
            h.ins().return_(&results);
            h.seal_all_blocks();
            h.finalize();
        }
        if jit {
            DefinitionLinkage::Jit.normalize_references(&mut ctx.func);
        }
        self.m
            .define_function(adapter, &mut ctx)
            .map_err(|e| e.to_string())?;
        self.m.clear_context(&mut ctx);
        Ok(adapter)
    }
}

/// `__vesper_dyn_drop_*(data)`: drops the `ty` stored at `data` (word 0 of
/// its vtables).
fn dyn_drop_helper<M: Module>(m: &mut M, world: &World, ty: &Type) -> Result<FuncId, String> {
    let symbol = format!("__vesper_dyn_drop_{:016x}", fnv1a64(&format!("{ty:?}")));
    if let Some(FuncOrDataId::Func(id)) = m.get_name(&symbol) {
        return Ok(id);
    }
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    let jit = crate::native::is_host_module::<M>();
    let linkage = if jit {
        Linkage::Preemptible
    } else {
        Linkage::Local
    };
    let id = m
        .declare_function(&symbol, linkage, &sig)
        .map_err(|e| e.to_string())?;
    let mut ctx = m.make_context();
    ctx.func.signature = sig;
    let mut fb_ctx = FunctionBuilderContext::new();
    {
        let mut h = FunctionBuilder::new(&mut ctx.func, &mut fb_ctx);
        let scalar_ty_code = if Layout::of(world, ty)?.aggregate() {
            0
        } else {
            crate::codegen_swap::ty_code(scalar(ty, &[])?)
        };
        let head = if crate::codegen_swap::hook(crate::codegen_swap::Family::Control).is_some() {
            crate::codegen_swap::request_or_record(
                crate::codegen_swap::Family::Control,
                &mut h,
                m,
                world,
                &crate::ir::Program::default(),
                crate::codegen_swap::control::DYN_DROP_HELPER_HEAD,
                &[scalar_ty_code],
            )
            .and_then(|r| crate::codegen_swap::value_or_record(&r))
        } else {
            None
        };
        crate::codegen_swap::take_error()?;
        let value = if let Some(v) = head {
            v
        } else {
            let entry = h.create_block();
            h.append_block_params_for_function_params(entry);
            h.switch_to_block(entry);
            let data = h.block_params(entry)[0];
            helper_load(&mut h, world, data, ty)?
        };
        // `elements`: the Box drop elaboration cannot see through the erased
        // parameter, so the vtable drop frees the boxes too.
        seq_native::emit_drop_glue(&mut h, m, world, value, ty, true)?;
        if !crate::codegen_swap::request_control_builder(
            &mut h,
            m,
            crate::codegen_swap::control::DYN_DROP_HELPER_TAIL,
            &[],
        )? {
            h.ins().return_(&[]);
            h.seal_all_blocks();
        }
        h.finalize();
    }
    if jit {
        DefinitionLinkage::Jit.normalize_references(&mut ctx.func);
    }
    m.define_function(id, &mut ctx).map_err(|e| e.to_string())?;
    m.clear_context(&mut ctx);
    Ok(id)
}

/// Drops the object whose pair is at `pair` through its vtable's drop word.
/// A moved-from object (its pair zeroed) and a type that owns nothing (drop
/// word 0) drop nothing.
pub(super) fn emit_drop_object<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    pair: ir::Value,
) -> Result<(), String> {
    if crate::codegen_swap::request_control_builder(
        b,
        m,
        crate::codegen_swap::control::DYN_DROP_OBJECT,
        &[crate::codegen_swap::word(pair)],
    )? {
        return Ok(());
    }
    let table = b.ins().load(types::I64, MemFlags::trusted(), pair, 8);
    let has_table = b.ins().icmp_imm(IntCC::NotEqual, table, 0);
    let load_drop = b.create_block();
    let call = b.create_block();
    let done = b.create_block();
    b.ins().brif(has_table, load_drop, &[], done, &[]);
    b.switch_to_block(load_drop);
    let drop = b
        .ins()
        .load(types::I64, MemFlags::trusted().with_readonly(), table, 0);
    let has_drop = b.ins().icmp_imm(IntCC::NotEqual, drop, 0);
    b.ins().brif(has_drop, call, &[], done, &[]);
    b.switch_to_block(call);
    let data = b.ins().load(types::I64, MemFlags::trusted(), pair, 0);
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    let sig = b.import_signature(sig);
    b.ins().call_indirect(sig, drop, &[data]);
    b.ins().jump(done, &[]);
    b.switch_to_block(done);
    Ok(())
}

/// Drops the boxed object (§7.3) whose block is `block`: the value through
/// its vtable's drop word, then the block. A null block (moved from) drops
/// nothing.
pub(super) fn emit_drop_boxed<M: Module>(
    b: &mut FunctionBuilder<'_>,
    m: &mut M,
    block: ir::Value,
) -> Result<(), String> {
    if crate::codegen_swap::hook(crate::codegen_swap::Family::Control).is_some() {
        let free_id = super::fip_box_free_id(m)?;
        if crate::codegen_swap::request_control_builder(
            b,
            m,
            crate::codegen_swap::control::DYN_DROP_BOXED,
            &[
                crate::codegen_swap::word(block),
                BOXED_HEADER as u64,
                u64::from(free_id.as_u32()),
            ],
        )? {
            return Ok(());
        }
    }
    let live = b.ins().icmp_imm(IntCC::NotEqual, block, 0);
    let load_drop = b.create_block();
    let call = b.create_block();
    let free = b.create_block();
    let done = b.create_block();
    b.ins().brif(live, load_drop, &[], done, &[]);
    b.switch_to_block(load_drop);
    let table = b.ins().load(types::I64, MemFlags::trusted(), block, 0);
    let drop = b
        .ins()
        .load(types::I64, MemFlags::trusted().with_readonly(), table, 0);
    let has_drop = b.ins().icmp_imm(IntCC::NotEqual, drop, 0);
    b.ins().brif(has_drop, call, &[], free, &[]);
    b.switch_to_block(call);
    let data = b.ins().iadd_imm(block, BOXED_HEADER);
    let mut sig = m.make_signature();
    sig.params.push(AbiParam::new(types::I64));
    let sig = b.import_signature(sig);
    b.ins().call_indirect(sig, drop, &[data]);
    b.ins().jump(free, &[]);
    b.switch_to_block(free);
    emit_fip_box_free(b, m, block)?;
    b.ins().jump(done, &[]);
    b.switch_to_block(done);
    Ok(())
}
