//! Resolve ordinary generic arguments before choosing the erased stream representation.
//! Both concrete implementations of `Stream[i64]` share the same polling function.
use crate::{
    ast::{Span, Type, substitute, substitute_effects},
    check::World,
    dyn_trait,
    ir::{Op, Program},
    verified_codegen::mono::instantiate,
    wasm_backend::{
        WasmError,
        analysis::{Vars, concrete, instance_name},
    },
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

fn boxed_stream(ty: &Type) -> bool {
    match ty {
        Type::Named(_, args) | Type::Tuple(args) => {
            dyn_trait::boxed_trait(ty).is_some_and(|tr| tr.name() == super::STREAM)
                || args.iter().any(boxed_stream)
        }
        _ => false,
    }
}

/// Generic helpers that can construct, take, or forward an erased stream.
fn stream_functions(world: &World, program: &Program) -> BTreeSet<String> {
    let mut selected = BTreeSet::new();
    let mut callers = BTreeMap::<&str, Vec<&str>>::new();
    let mut pending: Vec<_> = world
        .dyn_objects
        .params
        .keys()
        .map(String::as_str)
        .collect();
    for (name, f) in &program.functions {
        if f.values.values().any(boxed_stream) {
            pending.push(name);
        }
        for inst in f.blocks.iter().flat_map(|b| &b.instructions) {
            if let Op::Call { callee, .. } = &inst.op {
                callers.entry(callee).or_default().push(name);
            }
        }
    }
    while let Some(name) = pending.pop() {
        if selected.insert(name.to_owned())
            && let Some(sites) = callers.get(name)
        {
            pending.extend(sites);
        }
    }
    selected.retain(|name| {
        world.functions.get(name).is_some_and(|f| {
            let hidden = world.dyn_objects.params.get(name);
            f.generics
                .iter()
                .any(|g| !g.row && hidden.is_none_or(|h| !h.contains_key(&g.name)))
        })
    });
    selected
}

/// Checked and explicit call arguments use the caller's type parameter scope.
/// Hidden receiver parameters remain erased, including when forwarded from another helper.
fn call_arguments(
    world: &World,
    callee: &str,
    span: &Span,
    explicit: &[Type],
    outer: &Vars,
) -> Vars {
    let found = world.calls.get(&(span.start, span.end));
    let hidden = world.dyn_objects.params.get(callee);
    let mut vars = Vars::new();
    for (index, generic) in world.functions[callee].generics.iter().enumerate() {
        if generic.row || hidden.is_some_and(|h| h.contains_key(&generic.name)) {
            continue;
        }
        let Some(actual) = found
            .and_then(|v| v.get(&generic.name))
            .or_else(|| explicit.get(index))
        else {
            return Vars::new();
        };
        let actual = substitute(actual, outer);
        if !concrete(world, &actual) {
            return Vars::new();
        }
        vars.insert(generic.name.clone(), crate::numeric::default_type(&actual));
    }
    vars
}

pub(super) fn specialize(
    world: &mut World,
    program: &mut Program,
    limit: usize,
) -> Result<(), WasmError> {
    let selected = stream_functions(world, program);
    if selected.is_empty() {
        return Ok(());
    }
    let mut pending: VecDeque<_> = program
        .functions
        .keys()
        .map(|n| (n.clone(), Vars::new()))
        .collect();
    let mut instances = 0;
    while let Some((caller, outer)) = pending.pop_front() {
        let mut calls = Vec::new();
        for (b, block) in program.functions[&caller].blocks.iter().enumerate() {
            for (i, instruction) in block.instructions.iter().enumerate() {
                if let Op::Call { callee, types, .. } = &instruction.op
                    && selected.contains(callee)
                {
                    let vars = call_arguments(world, callee, &instruction.span, types, &outer);
                    if !vars.is_empty() {
                        calls.push((b, i, callee.clone(), vars));
                    }
                }
            }
        }
        for (b, i, base, vars) in calls {
            let name = instance_name(&base, &vars);
            if !program.functions.contains_key(&name) {
                if instances >= limit {
                    return Err(WasmError::Limit(format!(
                        "more than {limit} stream function instances"
                    )));
                }
                instances += 1;
                let graph = instantiate(&program.functions[&base], name.clone(), &vars);
                let mut decl = world.functions[&base].clone();
                decl.name.clone_from(&name);
                decl.params.clone_from(&graph.params);
                decl.result.clone_from(&graph.result);
                decl.effects = substitute_effects(&decl.effects, &vars);
                world.functions.insert(name.clone(), decl);
                if let Some(hidden) = world.dyn_objects.params.get(&base) {
                    let concrete = hidden
                        .iter()
                        .map(|(key, tr)| (key.clone(), substitute(tr, &vars)))
                        .collect();
                    world.dyn_objects.params.insert(name.clone(), concrete);
                }
                program.functions.insert(name.clone(), graph);
                pending.push_back((name.clone(), vars));
            }
            let instruction =
                &mut program.functions.get_mut(&caller).unwrap().blocks[b].instructions[i];
            if let Op::Call { callee, .. } = &mut instruction.op {
                *callee = name;
            }
        }
    }
    Ok(())
}
