//! Evaluator support for region blocks. A child module of `runtime.rs`: the
//! region of a block is opened on its first operation, keyed by the block's
//! runtime capability identity, and closed when the block's handler frame
//! returns. Payloads are evaluator values held beside a byte allocation in a
//! [`vesper_alloc::Region`] bounded by the block's capacity; the allocation
//! has the payload's native layout size, so `used()` and the bound agree with
//! the native backends (`vesper.region.accounting/1`, see
//! [`crate::regions::store`]).
use super::*;
use crate::regions::{self, BOX_TYPE, WATERMARK_TYPE};

fn handle(ty: &str, region: u64, index: u64) -> Value {
    Value::Data {
        ty: ty.into(),
        constructor: ty.into(),
        fields: BTreeMap::from([
            ("region".into(), Value::UInt(region, 64)),
            ("index".into(), Value::UInt(index, 64)),
        ]),
        resource_identity: None,
    }
}
fn handle_index(value: &Value, ty: &str, region: u64) -> Result<u64, String> {
    match value {
        Value::Data { ty: t, fields, .. } if t == ty => {
            match (fields.get("region"), fields.get("index")) {
                (Some(Value::UInt(r, _)), Some(Value::UInt(i, _))) if *r == region => Ok(*i),
                (Some(Value::UInt(_, _)), Some(Value::UInt(_, _))) => {
                    Err("region handle belongs to another region".into())
                }
                _ => Err("malformed region handle".into()),
            }
        }
        _ => Err(format!("region operation expects a {ty}")),
    }
}

impl Runtime<'_> {
    pub(super) fn region_deref_value(&mut self, value: Value) -> Result<Control, String> {
        let Value::Data { ty, fields, .. } = &value else {
            return Err("dereference requires a RegionBox".into());
        };
        let Some(Value::UInt(id, _)) = fields
            .get("region")
            .filter(|_| matches!(ty.as_str(), BOX_TYPE | regions::REF_TYPE))
        else {
            return Err("dereference requires a RegionBox".into());
        };
        let id = *id;
        self.region_perform(regions::GET_OPERATION, vec![value], Some(id))
    }

    pub(super) fn region_capacity_for(&self, id: u64) -> Option<usize> {
        self.stack.iter().rev().find_map(|f| match f {
            Frame::Handler(h) if h.id == id => crate::regions::block_capacity(&h.effect, &h.ret),
            _ => None,
        })
    }

    /// Performs `r.op(args)` on the region block whose capability is `target`.
    pub(super) fn region_perform(
        &mut self,
        op: &str,
        mut args: Vec<Value>,
        target: Option<u64>,
    ) -> Result<Control, String> {
        let id = target.ok_or("region capability is not active")?;
        if !self.regions.is_open(id) {
            let capacity = self
                .region_capacity_for(id)
                .ok_or("region capability is no longer active")?;
            self.regions.open(id, capacity).map_err(|e| e.to_string())?;
        }
        let fault = |e: crate::regions::store::RegionFault| e.to_string();
        if let Some(name) = regions::allocation_type(op) {
            let len = args.len();
            if len > 1 && self.unique_region_payload(&args[0])? {
                args = vec![Value::Tuple(args)];
            }
            let mut items = Vec::with_capacity(args.len());
            for payload in args {
                let (size, linear) = self.region_payload_layout(&payload)?;
                items.push(
                    self.regions
                        .alloc_payload(id, size, Some(payload), linear)
                        .map_err(fault)?,
                );
            }
            let storage = if regions::collection(name) {
                let table = self
                    .regions
                    .alloc(id, regions::table_size(items.len()), None)
                    .map_err(fault)?;
                self.regions
                    .store(id, table, regions::LENGTH_WORD, len as u64)
                    .map_err(fault)?;
                for (i, item) in items.into_iter().enumerate() {
                    self.regions
                        .store(id, table, regions::FIRST_ELEMENT + i as u64, item)
                        .map_err(fault)?;
                }
                table
            } else {
                *items.first().ok_or("missing region payload")?
            };
            return Ok(Control::Return(handle(name, id, storage)));
        }
        let mut arg = |i: usize| {
            args.get_mut(i)
                .map(|v| std::mem::replace(v, Value::Tuple(vec![])))
                .ok_or_else(|| format!("region operation '{op}' lacks an argument"))
        };
        let value = match op {
            regions::GET_OPERATION
            | regions::SET_OPERATION
            | regions::TAKE_OPERATION
            | regions::LEN_OPERATION
            | regions::KEY_OPERATION
            | regions::LOOKUP_OPERATION
            | regions::REMOVE_OPERATION
            | regions::INSERT_OPERATION
            | regions::AT_OPERATION => {
                let storage = arg(0)?;
                let Value::Data { ty, .. } = &storage else {
                    return Err("expected region storage".into());
                };
                let raw = handle_index(&storage, ty, id)?;
                if op == regions::LEN_OPERATION {
                    let len = self
                        .regions
                        .load(id, raw, regions::LENGTH_WORD)
                        .map_err(fault)?;
                    return Ok(Control::Return(Value::UInt(len, 64)));
                }
                let mut offset = regions::FIRST_ELEMENT;
                let index = if regions::collection(ty) {
                    let key = if matches!(op, regions::LOOKUP_OPERATION | regions::REMOVE_OPERATION)
                    {
                        let key = handle_index(&arg(1)?, regions::NODE_TYPE, id)?;
                        let len = self
                            .regions
                            .load(id, raw, regions::LENGTH_WORD)
                            .map_err(fault)?;
                        // The table immediately follows its children. Recover
                        // the candidate position, then compare the entire key.
                        let distance = raw.wrapping_sub(key) & regions::INDEX_MASK;
                        if distance == 0 || distance > len {
                            return Err(fault(regions::store::RegionFault::Stale));
                        }
                        offset = len + regions::FIRST_ELEMENT - distance;
                        Some(key)
                    } else if matches!(
                        op,
                        regions::AT_OPERATION | regions::KEY_OPERATION | regions::INSERT_OPERATION
                    ) {
                        let Value::UInt(i, _) = arg(1)? else {
                            return Err("expected a u64 index".into());
                        };
                        offset = i.saturating_add(regions::FIRST_ELEMENT);
                        None
                    } else {
                        None
                    };
                    let item = self.regions.load(id, raw, offset).map_err(fault)?;
                    if key.is_some_and(|k| item != k)
                        || (item & regions::VACANT != 0) != (op == regions::INSERT_OPERATION)
                    {
                        return Err(fault(regions::store::RegionFault::Stale));
                    }
                    item & !regions::VACANT
                } else {
                    raw
                };
                match op {
                    regions::AT_OPERATION | regions::LOOKUP_OPERATION => {
                        handle(regions::REF_TYPE, id, index)
                    }
                    regions::KEY_OPERATION => handle(regions::NODE_TYPE, id, index),
                    regions::INSERT_OPERATION => {
                        self.regions.set(id, index, arg(2)?).map_err(fault)?;
                        self.regions.store(id, raw, offset, index).map_err(fault)?;
                        handle(regions::NODE_TYPE, id, index)
                    }
                    regions::REMOVE_OPERATION => {
                        let value = self.regions.get(id, index).map_err(fault)?.clone();
                        let fresh = self.regions.rekey(id, index).map_err(fault)?;
                        self.regions
                            .store(id, raw, offset, fresh | regions::VACANT)
                            .map_err(fault)?;
                        value
                    }
                    regions::GET_OPERATION => self.regions.get(id, index).map_err(fault)?.clone(),
                    regions::SET_OPERATION => {
                        self.regions.set(id, index, arg(1)?).map_err(fault)?;
                        Value::Tuple(vec![])
                    }
                    _ => {
                        if regions::collection(ty) {
                            self.regions.take(id, raw).map_err(fault)?;
                        }
                        self.regions
                            .take(id, index)
                            .map_err(fault)?
                            .ok_or("region payload has no value")?
                    }
                }
            }
            regions::CHECKPOINT_OPERATION => handle(
                WATERMARK_TYPE,
                id,
                self.regions.checkpoint(id).map_err(fault)?,
            ),
            regions::REWIND_OPERATION => {
                let index = handle_index(&arg(0)?, WATERMARK_TYPE, id)?;
                self.regions.rewind(id, index).map_err(fault)?;
                Value::Tuple(vec![])
            }
            regions::COMMIT_OPERATION => {
                let index = handle_index(&arg(0)?, WATERMARK_TYPE, id)?;
                self.regions.commit(id, index).map_err(fault)?;
                Value::Tuple(vec![])
            }
            regions::USED_OPERATION => Value::UInt(self.regions.used(id).map_err(fault)?, 64),
            _ => return Err(format!("unknown region operation '{op}'")),
        };
        Ok(Control::Return(value))
    }

    /// The allocating function's generic bounds decide how to pack the
    /// collection even when the payload needs a dynamic layout.
    fn declared_region_payload(&self) -> Option<(&Type, Mode)> {
        let Frame::IrResume { ty, state, .. } = self.stack.last()? else {
            return None;
        };
        let (_, payload) = regions::payload_parts(ty)?;
        let bounds = &self.program.functions.get(&state.function)?.bounds;
        Some((payload, self.world.mode(payload, bounds)))
    }

    fn unique_region_payload(&self, first: &Value) -> Result<bool, String> {
        if let Some((_, mode)) = self.declared_region_payload() {
            return Ok(mode != Mode::Copy);
        }
        let ty = value_type(self.world, first).ok_or("cannot determine the region payload mode")?;
        Ok(self.world.mode(&ty, &BTreeMap::new()) != Mode::Copy)
    }

    /// Native layout size of a payload: from the call's checked result type
    /// `RegionBox[r, T]` when `T` is concrete, otherwise from the value
    /// (inside generic functions, whose instantiation the evaluator does not
    /// track). A generic argument the value does not determine counts as one
    /// word, so such a payload may be charged less than natively.
    fn region_payload_layout(&self, payload: &Value) -> Result<(usize, bool), String> {
        let declared = self.declared_region_payload();
        if let Some((ty, mode)) = declared
            && let Ok(layout) = crate::layout::Layout::of(self.world, ty)
        {
            return Ok((layout.size as usize, mode == Mode::Linear));
        }
        let ty = value_type(self.world, payload)
            .ok_or("the size of this region payload is not known")?;
        let layout = crate::layout::Layout::of(self.world, &ty)?;
        let mode =
            declared.map_or_else(|| self.world.mode(&ty, &BTreeMap::new()), |(_, mode)| mode);
        Ok((layout.size as usize, mode == Mode::Linear))
    }

    /// Closes the region of a block whose handler frame returned.
    pub(super) fn region_end(&mut self, h: &Handler) -> Result<(), String> {
        if crate::regions::block_capacity(&h.effect, &h.ret).is_some() {
            self.regions.close(h.id).map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// `(opened, closed, open now)` region counters of this runtime.
    pub fn region_counts(&self) -> (u64, u64, usize) {
        self.regions.counts()
    }
}

/// The type of a value, for its layout. Type arguments of generic data are
/// recovered from the fields the value holds; an argument the value does not
/// determine (the `T` of `Option::None`) is taken as one machine word.
fn value_type(world: &crate::check::World, v: &Value) -> Option<Type> {
    Some(match v {
        Value::Int(_) => Type::named("i64"),
        Value::UInt(_, 8) => Type::named("u8"),
        Value::UInt(_, 16) => Type::named("u16"),
        Value::UInt(_, 32) => Type::named("u32"),
        Value::UInt(..) => Type::named("u64"),
        Value::SInt(_, bits) => Type::named(&format!("i{bits}")),
        Value::Float(_) => Type::named("f64"),
        Value::Float32(_) => Type::named("f32"),
        Value::Bool(_) => Type::named("bool"),
        Value::String(_) => Type::named("String"),
        Value::Tuple(vs) if vs.is_empty() => Type::unit(),
        Value::Tuple(vs) => Type::Tuple(
            vs.iter()
                .map(|v| value_type(world, v))
                .collect::<Option<_>>()?,
        ),
        Value::Data {
            ty,
            constructor,
            fields,
            ..
        } => {
            let adt = world.adts.get(ty)?;
            let mut bound = BTreeMap::new();
            let short = constructor.rsplit("::").next().unwrap_or(constructor);
            if let Some(variant) = adt.variants.iter().find(|v| v.name == short) {
                for field in &variant.fields {
                    if let Some(value) = fields.get(&field.name)
                        && let Some(actual) = value_type(world, value)
                    {
                        bind_generics(&field.ty, &actual, &adt.generics, &mut bound);
                    }
                }
            }
            Type::Named(
                ty.clone(),
                adt.generics
                    .iter()
                    .map(|g| {
                        bound
                            .get(&g.name)
                            .cloned()
                            .unwrap_or_else(|| Type::named("u64"))
                    })
                    .collect(),
            )
        }
        // Functions, closures and capabilities are one machine word.
        _ => Type::named("u64"),
    })
}

/// Binds the generic parameters of `declared` that `actual` determines.
fn bind_generics(
    declared: &Type,
    actual: &Type,
    generics: &[Generic],
    bound: &mut BTreeMap<String, Type>,
) {
    match (declared, actual) {
        (Type::Named(n, args), _) if args.is_empty() && generics.iter().any(|g| g.name == *n) => {
            bound.entry(n.clone()).or_insert_with(|| actual.clone());
        }
        (Type::Named(n, a), Type::Named(m, b)) if n == m && a.len() == b.len() => {
            for (d, x) in a.iter().zip(b) {
                bind_generics(d, x, generics, bound);
            }
        }
        (Type::Tuple(a), Type::Tuple(b)) if a.len() == b.len() => {
            for (d, x) in a.iter().zip(b) {
                bind_generics(d, x, generics, bound);
            }
        }
        _ => {}
    }
}
