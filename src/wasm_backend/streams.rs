//! Closed-world representation of erased streams for the Wasm backends.
//! Each checked conformance supplies one variant with its actual payload type.
//! Ordinary enum lowering thus also describes the payload to heap evacuation.
use super::WasmError;
use crate::{
    ast::*,
    check::{Place, World},
    dyn_trait::{self, VTable},
    ir::{self, Argument, Block, FunctionIr, Instruction, Op, Program, Terminator, ValueId},
};
use std::collections::BTreeMap;
mod generic;

const STREAM: &str = "Stream";
const NEXT: &str = "next";
const PAYLOAD_FIELD: &str = "0";
const RECEIVER: &str = "self";
const PAYLOAD: &str = "$payload";
pub(super) const UPDATE_PAYLOAD: &str = "$wasm_stream_update";
pub(super) const END_BORROW: &str = "$wasm_stream_end_borrow";
pub(super) const STORAGE_PREFIX: &str = "$WasmStream";

/// Preserve the driver's diagnostic for object protocols other than Stream.
pub fn check_dynamic_objects(world: &World) -> Result<(), Diagnostic> {
    if world
        .dyn_objects
        .params
        .values()
        .flatten()
        .all(|(_, tr)| tr.name() == STREAM)
        && world.dyn_objects.stubs.values().all(|(tr, _)| tr == STREAM)
        && world.dyn_objects.vtables.iter().all(|table| {
            dyn_trait::object_trait(&table.object).is_some_and(|tr| tr.name() == STREAM)
        })
    {
        return Ok(());
    }
    dyn_trait::refuse(world, "WebAssembly backend")
}

struct Stream<'a> {
    object: Type,
    storage: Type,
    next: String,
    slot: usize,
    tables: Vec<&'a VTable>,
}

impl Stream<'_> {
    fn variant(&self, index: usize) -> String {
        format!("{}::Impl{index}", self.storage.name())
    }

    fn constructor(&self, ty: &Type) -> Result<String, WasmError> {
        self.tables
            .iter()
            .position(|t| t.self_ty == crate::numeric::default_type(ty))
            .map(|index| self.variant(index))
            .ok_or_else(|| {
                WasmError::Invalid(format!("missing {} conformance for {ty}", self.object))
            })
    }
}

fn pattern(kind: PatternKind) -> Pattern {
    Pattern {
        kind,
        span: 0..0,
        integer_kind: None,
        float_kind: None,
    }
}
fn payload_pattern(variant: String, local: &str) -> Pattern {
    pattern(PatternKind::Constructor {
        name: variant,
        named: false,
        fields: vec![(
            PAYLOAD_FIELD.into(),
            pattern(PatternKind::Bind(local.into())),
        )],
    })
}

fn read(local: &str, pass: Pass) -> Op {
    Op::Read {
        root: local.into(),
        path: vec![],
        pass,
        projections: vec![],
    }
}

fn emit(
    values: &mut BTreeMap<ValueId, Type>,
    code: &mut Vec<Instruction>,
    ty: Type,
    op: Op,
) -> ValueId {
    let dest = values.last_key_value().map_or(0, |(&last, _)| last + 1);
    values.insert(dest, ty.clone());
    code.push(Instruction {
        dest,
        op,
        ty,
        span: 0..0,
        token: None,
        fallible: false,
    });
    dest
}

fn empty_block() -> Block {
    Block {
        entry_token: 0,
        incoming_tokens: vec![],
        outgoing_token: 0,
        params: vec![],
        instructions: vec![],
        terminator: Terminator::Unreachable,
    }
}

fn dispatch(
    stream: &Stream<'_>,
    world: &mut World,
    program: &mut Program,
) -> Result<(), WasmError> {
    let Type::Named(_, args) = dyn_trait::object_trait(&stream.object).unwrap() else {
        unreachable!()
    };
    let result = Type::Named("Option".into(), args.clone());
    let mut variants = vec![];
    let mut arms = vec![];
    let mut blocks = vec![empty_block()];
    let mut values = BTreeMap::new();
    let mut locals = BTreeMap::from([(RECEIVER.into(), stream.storage.clone())]);
    let recv = emit(
        &mut values,
        &mut blocks[0].instructions,
        stream.storage.clone(),
        read(RECEIVER, Pass::In),
    );
    for (index, table) in stream.tables.iter().enumerate() {
        let case = format!("Impl{index}");
        let variant = stream.variant(index);
        let local = format!("{PAYLOAD}{index}");
        locals.insert(local.clone(), table.self_ty.clone());
        variants.push(Variant {
            name: case,
            fields: vec![Field {
                name: PAYLOAD_FIELD.into(),
                ty: table.self_ty.clone(),
                modality: None,
                temperature: None,
            }],
            named: false,
        });
        let pat = payload_pattern(variant.clone(), &local);
        arms.push((pat.clone(), blocks.len()));
        let mut block = empty_block();
        let code = &mut block.instructions;
        emit(
            &mut values,
            code,
            Type::unit(),
            Op::Bind {
                pattern: pat,
                value: recv,
            },
        );
        let payload = emit(
            &mut values,
            code,
            table.self_ty.clone(),
            read(&local, Pass::Inout),
        );
        let (method, vars) = &table.methods[stream.slot];
        let decl = &world.functions[method];
        if decl.params.len() != 1
            || decl.params[0].pass != Pass::Inout
            || !decl.effects.instances.is_empty()
            || decl.effects.tail.is_some()
            || substitute(&decl.result, vars) != result
        {
            return Err(WasmError::unsupported(
                super::Unsupported::Operation,
                method,
                "dynamic stream polling requires a pure inout next returning Option[T]",
            ));
        }
        let types = decl
            .generics
            .iter()
            .map(|g| vars.get(&g.name).cloned().unwrap_or(Type::Infer))
            .collect();
        let item = emit(
            &mut values,
            code,
            result.clone(),
            Op::Call {
                callee: method.clone(),
                args: vec![Argument {
                    pass: Pass::Inout,
                    value: payload,
                    place: Some(Place {
                        root: local.clone(),
                        path: vec![],
                    }),
                }],
                types,
                capability: None,
            },
        );
        let updated = emit(
            &mut values,
            code,
            table.self_ty.clone(),
            read(&local, Pass::Sink),
        );
        // The erased stream is exclusively borrowed and keeps the same
        // concrete variant throughout its lifetime. Updating its payload
        // word in place avoids allocating a fresh wrapper on every poll.
        emit(
            &mut values,
            code,
            Type::unit(),
            Op::Call {
                callee: UPDATE_PAYLOAD.into(),
                args: [recv, updated]
                    .map(|value| Argument {
                        pass: Pass::In,
                        value,
                        place: None,
                    })
                    .into(),
                types: vec![],
                capability: None,
            },
        );
        block.terminator = Terminator::Return(item);
        blocks.push(block);
    }
    blocks[0].terminator = Terminator::Match { value: recv, arms };
    world.adts.insert(
        stream.storage.name().into(),
        Adt {
            name: stream.storage.name().into(),
            mode: Mode::Affine,
            generics: vec![],
            variants,
            is_enum: true,
            tile_width: None,
            wire: false,
            span: 0..0,
        },
    );
    let params = vec![Param {
        name: RECEIVER.into(),
        pass: Pass::Inout,
        projections: vec![],
        projection_passes: vec![],
        ty: stream.storage.clone(),
        span: 0..0,
    }];
    world.functions.insert(
        stream.next.clone(),
        Function {
            name: stream.next.clone(),
            fip: false,
            generics: vec![],
            params: params.clone(),
            result: result.clone(),
            effects: Effects::default(),
            body: None,
            span: 0..0,
        },
    );
    program.functions.insert(
        stream.next.clone(),
        FunctionIr {
            fission: Default::default(),
            name: stream.next.clone(),
            params,
            result,
            effects: Effects::default(),
            bounds: Default::default(),
            external_captures: Default::default(),
            blocks,
            values,
            locals,
            fip_call_slots: Default::default(),
            fip_join_slots: Default::default(),
            box_drops_before_inst: Default::default(),
            box_drops_after_inst: Default::default(),
            box_drops_before_term: Default::default(),
        },
    );
    Ok(())
}

fn representation<'a>(
    ty: &Type,
    hidden: &BTreeMap<String, Type>,
    streams: &'a [Stream<'_>],
) -> Option<&'a Stream<'a>> {
    let object = dyn_trait::boxed_object(ty)
        .or_else(|| hidden.get(ty.name()))
        .unwrap_or(ty);
    streams.iter().find(|s| &s.object == object)
}

fn replace(ty: &mut Type, hidden: &BTreeMap<String, Type>, streams: &[Stream<'_>]) {
    if let Some(s) = representation(ty, hidden, streams) {
        *ty = s.storage.clone();
        return;
    }
    match ty {
        Type::Named(_, args) | Type::Tuple(args) => {
            args.iter_mut().for_each(|t| replace(t, hidden, streams))
        }
        Type::Function { params, result, .. } => {
            for (_, ty) in params {
                replace(ty, hidden, streams);
            }
            replace(result, hidden, streams);
        }
        _ => {}
    }
}

/// Prepare checked dynamic streams for either Wasm emitter. Most programs
/// have no erased streams and borrow their original world and IR unchanged.
pub fn lower_dynamic_streams(
    input: &World,
    ir: &Program,
    max_functions: usize,
) -> Result<Option<(World, Program)>, WasmError> {
    let stub = dyn_trait::stub_name(STREAM, NEXT);
    let Some((_, slot)) = input.dyn_objects.stubs.get(&stub) else {
        return Ok(None);
    };
    let mut streams: Vec<Stream<'_>> = vec![];
    for table in &input.dyn_objects.vtables {
        let Some(tr) = dyn_trait::object_trait(&table.object) else {
            continue;
        };
        if tr.name() != STREAM {
            continue;
        }
        if let Some(s) = streams.iter_mut().find(|s| s.object == table.object) {
            s.tables.push(table);
            continue;
        }
        let name = format!("{STORAGE_PREFIX}{}", streams.len());
        streams.push(Stream {
            storage: Type::named(&name),
            next: format!("{name}$next"),
            object: table.object.clone(),
            slot: *slot,
            tables: vec![table],
        });
    }
    if streams.is_empty() {
        return Ok(None);
    }
    let mut world = input.clone();
    let mut program = ir.clone();
    generic::specialize(&mut world, &mut program, max_functions)?;
    let params = &world.dyn_objects.params;
    let hidden_of = |name: &str| -> BTreeMap<String, Type> {
        params
            .get(name)
            .into_iter()
            .flatten()
            .map(|(k, v)| (k.clone(), dyn_trait::object(v.clone())))
            .collect()
    };
    for adt in world.adts.values_mut() {
        for v in &mut adt.variants {
            for f in &mut v.fields {
                replace(&mut f.ty, &BTreeMap::new(), &streams);
            }
        }
    }
    for (name, f) in &mut program.functions {
        let hidden = hidden_of(name);
        for block in &mut f.blocks {
            let mut code = vec![];
            for mut inst in std::mem::take(&mut block.instructions) {
                let mut after = vec![];
                match &mut inst.op {
                    Op::Fip {
                        op: crate::fip::FipOp::BoxNew,
                        args,
                    } if representation(&inst.ty, &hidden, &streams).is_some() => {
                        let s = representation(&inst.ty, &hidden, &streams).unwrap();
                        let payload = args[0].value;
                        inst.op = Op::Data(
                            s.constructor(&f.values[&payload])?,
                            vec![(PAYLOAD_FIELD.into(), payload)],
                        );
                    }
                    Op::Call { callee, args, .. } if *callee == stub => {
                        if let Some(s) =
                            representation(&f.values[&args[0].value], &hidden, &streams)
                        {
                            *callee = s.next.clone();
                        }
                    }
                    Op::Call {
                        callee,
                        args,
                        types,
                        capability,
                    } if params.contains_key(callee) => {
                        let target = hidden_of(callee);
                        let decl = &world.functions[callee];
                        *types = std::mem::take(types)
                            .into_iter()
                            .zip(&decl.generics)
                            .filter_map(|(t, g)| {
                                representation(&Type::named(&g.name), &target, &streams)
                                    .is_none()
                                    .then_some(t)
                            })
                            .collect();
                        for (arg, param) in args.iter_mut().zip(&decl.params) {
                            let Some(s) = representation(&param.ty, &target, &streams) else {
                                continue;
                            };
                            let actual = f.values[&arg.value].clone();
                            if representation(&actual, &hidden, &streams).is_some() {
                                continue;
                            }
                            let variant = s.constructor(&actual)?;
                            let packed = emit(
                                &mut f.values,
                                &mut code,
                                s.storage.clone(),
                                Op::Data(variant.clone(), vec![(PAYLOAD_FIELD.into(), arg.value)]),
                            );
                            arg.value = packed;
                            if param.pass != Pass::Inout {
                                continue;
                            }
                            let place = arg.place.as_mut().ok_or_else(|| {
                                WasmError::Invalid("inout stream without a place".into())
                            })?;
                            let temp = format!("$dyn{packed}");
                            f.locals.insert(temp.clone(), s.storage.clone());
                            emit(
                                &mut f.values,
                                &mut code,
                                Type::unit(),
                                Op::Bind {
                                    pattern: pattern(PatternKind::Bind(temp.clone())),
                                    value: packed,
                                },
                            );
                            let concrete = format!("$self{packed}");
                            f.locals.insert(concrete.clone(), actual.clone());
                            let updated = emit(
                                &mut f.values,
                                &mut after,
                                s.storage.clone(),
                                read(&temp, Pass::Sink),
                            );
                            emit(
                                &mut f.values,
                                &mut after,
                                Type::unit(),
                                Op::Bind {
                                    pattern: payload_pattern(variant, &concrete),
                                    value: updated,
                                },
                            );
                            let value = emit(
                                &mut f.values,
                                &mut after,
                                actual.clone(),
                                read(&concrete, Pass::Sink),
                            );
                            emit(
                                &mut f.values,
                                &mut after,
                                Type::unit(),
                                Op::Write {
                                    place: place.display(),
                                    op: "=".into(),
                                    value,
                                },
                            );
                            *place = Place {
                                root: temp,
                                path: vec![],
                            };
                        }
                        if !after.is_empty()
                            && (!decl.effects.instances.is_empty() || decl.effects.tail.is_some())
                        {
                            // The direct call copies its ordinary inout cells back on
                            // every exit. Finish the erased-to-concrete writebacks in
                            // this frame before propagating a pending handler abort.
                            *capability = Some(END_BORROW.into());
                            emit(
                                &mut f.values,
                                &mut after,
                                Type::unit(),
                                Op::Call {
                                    callee: END_BORROW.into(),
                                    args: vec![],
                                    types: vec![],
                                    capability: None,
                                },
                            );
                        }
                    }
                    _ => {}
                }
                if let Op::Call { types, .. } = &mut inst.op {
                    for ty in types {
                        replace(ty, &hidden, &streams);
                    }
                }
                replace(&mut inst.ty, &hidden, &streams);
                code.push(inst);
                code.append(&mut after);
            }
            block.instructions = code;
        }
        for p in &mut f.params {
            replace(&mut p.ty, &hidden, &streams);
        }
        f.bounds
            .retain(|g, _| representation(&Type::named(g), &hidden, &streams).is_none());
        replace(&mut f.result, &hidden, &streams);
        for ty in f.locals.values_mut().chain(f.values.values_mut()) {
            replace(ty, &hidden, &streams);
        }
    }
    for (name, decl) in &mut world.functions {
        let hidden = hidden_of(name);
        decl.generics
            .retain(|g| representation(&Type::named(&g.name), &hidden, &streams).is_none());
        for p in &mut decl.params {
            replace(&mut p.ty, &hidden, &streams);
        }
        replace(&mut decl.result, &hidden, &streams);
    }
    for vars in world.calls.values_mut() {
        for ty in vars.values_mut() {
            replace(ty, &BTreeMap::new(), &streams);
        }
    }
    for s in &streams {
        dispatch(s, &mut world, &mut program)?;
    }
    ir::thread_tokens(&mut program);
    Ok(Some((world, program)))
}
