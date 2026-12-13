//! One owned executable mapping for a conservative finite scalar/direct-call subset.
//! Bounds are structural, not hard timeouts, SimPulse isolation or a sandbox.
use super::*;
use vesper_native_link as host;

#[derive(Clone, Copy, Debug)]
pub struct BatchLimits {
    pub max_entries: usize,
    /// Top-level functions reached from the selected entries.
    pub max_functions: usize,
    pub max_ast_nodes: usize,
    pub max_ast_depth: usize,
    pub max_ir_instructions: usize,
    pub max_ir_blocks: usize,
    pub max_call_depth: usize,
    pub max_execution_work: usize,
    pub max_runs: u64,
}
impl Default for BatchLimits {
    fn default() -> Self {
        Self {
            max_entries: 64,
            max_functions: 256,
            max_ast_nodes: 20_000,
            max_ast_depth: 64,
            max_ir_instructions: 50_000,
            max_ir_blocks: 4096,
            max_call_depth: 32,
            max_execution_work: 100_000,
            max_runs: 1_000_000,
        }
    }
}
impl BatchLimits {
    /// The largest limits a caller may configure; `validate` refuses more.
    const CEILING: Self = Self {
        max_entries: 128,
        max_functions: 512,
        max_ast_nodes: 50_000,
        max_ast_depth: 64,
        max_ir_instructions: 100_000,
        max_ir_blocks: 4096,
        max_call_depth: 64,
        max_execution_work: 1_000_000,
        max_runs: 100_000_000,
    };

    fn validate(self) -> Result<(), String> {
        let ceiling = Self::CEILING;
        if self.max_entries == 0
            || self.max_entries > ceiling.max_entries
            || self.max_functions == 0
            || self.max_functions > ceiling.max_functions
            || self.max_ast_nodes == 0
            || self.max_ast_nodes > ceiling.max_ast_nodes
            || self.max_ast_depth == 0
            || self.max_ast_depth > ceiling.max_ast_depth
            || self.max_ir_instructions == 0
            || self.max_ir_instructions > ceiling.max_ir_instructions
            || self.max_ir_blocks == 0
            || self.max_ir_blocks > ceiling.max_ir_blocks
            || self.max_call_depth == 0
            || self.max_call_depth > ceiling.max_call_depth
            || self.max_execution_work == 0
            || self.max_execution_work > ceiling.max_execution_work
            || self.max_runs == 0
            || self.max_runs > ceiling.max_runs
        {
            return Err("native batch limit configuration".into());
        }
        Ok(())
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BatchStats {
    pub module_count: usize,
    pub compilation_count: usize,
    pub defined_functions: usize,
    pub entry_count: usize,
    pub runs: u64,
    pub max_entry_work: usize,
}
fn result_kind(t: &Type) -> Result<BatchResult, String> {
    if *t == Type::unit() || t.name() == "Unit" {
        return Ok(BatchResult::Unit);
    }
    match t {
        Type::Named(n, args) if args.is_empty() => match n.as_str() {
            n if crate::numeric::is_integer_name(n) => {
                let k = crate::numeric::IntegerKind::from_name(n).unwrap();
                Ok(if k.unsigned() {
                    BatchResult::Unsigned(k.bits())
                } else {
                    BatchResult::Signed(k.bits())
                })
            }
            "f64" => Ok(BatchResult::F64),
            "f32" => Ok(BatchResult::F32),
            "bool" => Ok(BatchResult::Bool),
            _ => Err(format!("native batch unsupported scalar type {t}")),
        },
        _ => Err(format!("native batch unsupported scalar type {t}")),
    }
}
fn scalar_value(t: &Type) -> bool {
    matches!(t, Type::IntLiteral(_)) || result_kind(t).is_ok()
}
struct Entry {
    code: *const u8,
    result: BatchResult,
}
/// Code pointers never escape this owner. Calls borrow the owner exclusively;
/// dropping it frees its single module only after all calls have returned.
/// Optimization is deliberately OFF; existing backend lowering is reused.
pub struct NativeBatch {
    _image: host::Executable,
    entries: BTreeMap<String, Entry>,
    stats: BatchStats,
    max_runs: u64,
    _single_thread: std::marker::PhantomData<Rc<()>>,
}
impl NativeBatch {
    pub fn compile(world: &World, entries: &[&str], limits: BatchLimits) -> Result<Self, String> {
        let batch = compile_code(world, entries, limits)?;
        let declarations = batch
            .declarations
            .into_iter()
            .map(super::host::host_declaration)
            .collect::<Vec<_>>();
        let functions = batch
            .functions
            .into_iter()
            .map(super::host::host_function)
            .collect::<Result<Vec<_>, _>>()?;
        let image = host::Executable::link(&declarations, &functions)?;
        let entries = batch
            .entries
            .into_iter()
            .map(|(name, id, result)| {
                let code = image.function(id as usize)?;
                Ok((name, Entry { code, result }))
            })
            .collect::<Result<_, String>>()?;
        Ok(Self {
            _image: image,
            entries,
            stats: batch.stats,
            max_runs: limits.max_runs,
            _single_thread: std::marker::PhantomData,
        })
    }
    pub fn stats(&self) -> BatchStats {
        self.stats
    }
    pub fn run(&mut self, entry: &str) -> Result<crate::runtime::Value, String> {
        let entry = self
            .entries
            .get(entry)
            .ok_or("unknown native batch entry")?;
        if self.stats.runs >= self.max_runs {
            return Err("native batch run limit".into());
        }
        self.stats.runs = self
            .stats
            .runs
            .checked_add(1)
            .ok_or("native batch run overflow")?;
        // SAFETY: compile verifies the complete direct-call scalar closure,
        // absence of imports/pointers/hidden effect/sret arguments, host C ABI,
        // no argument entry and exact return kind. The exclusively borrowed
        // owner keeps executable memory alive; pointers cannot escape this API.
        let value = unsafe {
            if matches!(entry.result, BatchResult::F64) {
                let call: unsafe extern "C" fn() -> f64 = std::mem::transmute(entry.code);
                crate::runtime::Value::Float(call())
            } else if matches!(entry.result, BatchResult::F32) {
                let call: unsafe extern "C" fn() -> f32 = std::mem::transmute(entry.code);
                crate::runtime::Value::Float32(call())
            } else {
                let call: unsafe extern "C" fn() -> i64 = std::mem::transmute(entry.code);
                let n = call();
                match entry.result {
                    BatchResult::Signed(bits) => {
                        if bits < 64 && (n << (64 - bits)) >> (64 - bits) != n {
                            return Err("noncanonical native signed result".into());
                        }
                        crate::runtime::integer_from_word(
                            if bits == 64 {
                                crate::numeric::IntegerKind::I64
                            } else {
                                crate::numeric::IntegerKind::from_name(&format!("i{bits}")).unwrap()
                            },
                            n as u64,
                        )
                    }
                    BatchResult::Unsigned(bits) => {
                        let value = n as u64;
                        if bits < 64 && value >> bits != 0 {
                            return Err("noncanonical native unsigned result".into());
                        }
                        crate::runtime::Value::UInt(value, bits)
                    }
                    BatchResult::Bool => match n {
                        0 => crate::runtime::Value::Bool(false),
                        1 => crate::runtime::Value::Bool(true),
                        _ => return Err("noncanonical native bool result".into()),
                    },
                    BatchResult::Unit => {
                        if n != 0 {
                            return Err("noncanonical native Unit result".into());
                        }
                        crate::runtime::Value::Tuple(vec![])
                    }
                    BatchResult::F64 | BatchResult::F32 => unreachable!(),
                }
            }
        };
        Ok(value)
    }
}
/// The checked, preflighted program of a batch, before any code exists:
/// what [`NativeBatch::compile`] and [`compile_code`] share.
struct BatchPlan {
    program: crate::ir::Program,
    instances: InstanceMap,
    max_work: usize,
    isa: std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>,
}
impl BatchPlan {
    fn new(world: &World, entries: &[&str], limits: BatchLimits) -> Result<Self, String> {
        limits.validate()?;
        if entries.is_empty() || entries.len() > limits.max_entries {
            return Err("native batch entry limit".into());
        }
        let unique: BTreeSet<_> = entries.iter().copied().collect();
        if unique.len() != entries.len() {
            return Err("native batch duplicate entry".into());
        }
        preflight_world(world, limits)?;
        let (mut program, max_work) = lower_batch(world, entries, limits)?;
        let instances: InstanceMap = program
            .functions
            .keys()
            .map(|name| (name.clone(), (name.clone(), BTreeMap::new())))
            .collect();
        crate::ir_opt::fip_reuse_pass(world, &mut program)?;
        crate::fip::elaborate_non_fip_drops(world, &mut program);
        Ok(Self {
            program,
            instances,
            max_work,
            isa: batch_isa(world)?,
        })
    }
    fn stats(&self, entries: &[&str]) -> BatchStats {
        BatchStats {
            module_count: 1,
            compilation_count: 1,
            defined_functions: self.instances.len(),
            entry_count: entries.len(),
            runs: 0,
            max_entry_work: self.max_work,
        }
    }
    /// Declare and define every instance in `module`, then check each
    /// entry's ABI. Returns each entry's function and result kind.
    fn define<M: Module>(
        &self,
        module: &mut M,
        world: &World,
        entries: &[&str],
    ) -> Result<BTreeMap<String, (FuncId, BatchResult)>, String> {
        // Union declared and defined ONCE; shared helpers occur only once.
        let ids = declare_instances(
            module,
            world,
            entries[0],
            &self.instances,
            DefinitionLinkage::Jit,
        )?;
        define_instances(
            module,
            world,
            &self.instances,
            &ids,
            &self.program,
            DefinitionLinkage::Jit,
            false,
        )?;
        let mut compiled = BTreeMap::new();
        for name in entries {
            let f = &world.functions[*name];
            let sig = signature(module, world, f)?;
            let result = result_kind(&f.result)?;
            let expected = if matches!(result, BatchResult::F64) {
                types::F64
            } else if matches!(result, BatchResult::F32) {
                types::F32
            } else {
                types::I64
            };
            if !sig.params.is_empty()
                || sig.returns.len() != 1
                || sig.returns[0].value_type != expected
                || sig.call_conv != module.target_config().default_call_conv
            {
                return Err("native batch ABI mismatch".into());
            }
            compiled.insert((*name).to_string(), (ids[*name], result));
        }
        Ok(compiled)
    }
}

/// The batch JIT's ISA: non-PIC, no colocated libcalls, NaN
/// canonicalization for DetFloat programs, host target. `vesper bench
/// --asm` lists machine code with the same flags.
pub fn batch_isa(
    world: &World,
) -> Result<std::sync::Arc<dyn cranelift_codegen::isa::TargetIsa>, String> {
    let mut flags = settings::builder();
    flags
        .set("use_colocated_libcalls", "false")
        .map_err(|e| e.to_string())?;
    flags.set("is_pic", "false").map_err(|e| e.to_string())?;
    // DetFloat programs promise bit-identical floats across x86-64 and
    // AArch64, as in object emission and the JIT (lane 23, #346).
    if super::needs_nan_canonicalization(world) {
        flags
            .set("enable_nan_canonicalization", "true")
            .map_err(|e| e.to_string())?;
    }
    cranelift_native::builder()
        .map_err(str::to_string)?
        .finish(settings::Flags::new(flags))
        .map_err(|e| e.to_string())
}

pub use vesper_cranelift_sys::host_jit::BatchFunction;

/// A batch compiled to machine code for a loader in another process
/// (`vesper bench`, #2670): the module's declarations in id order, every
/// defined function and the entries. Loading the declarations in the same
/// order into a fresh module gives every function the same id, so the
/// relocations apply unchanged.
pub struct BatchCode {
    /// `(symbol, linkage)` of every declared function, by id.
    pub declarations: Vec<(String, Linkage)>,
    pub functions: Vec<BatchFunction>,
    /// Each entry's function id and result type.
    pub entries: Vec<(String, u32, BatchResult)>,
    pub stats: BatchStats,
}

/// The result an entry returns, as its loader reads it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BatchResult {
    /// A signed integer of the given width, sign-extended in its 64-bit lane.
    Signed(u32),
    /// An unsigned integer of the given width, zero-extended.
    Unsigned(u32),
    F64,
    F32,
    Bool,
    Unit,
}
/// [`NativeBatch::compile`]'s program, compiled with the same ISA and the
/// same lowering, but handed back as code and relocations instead of being
/// loaded into this process.
pub fn compile_code(
    world: &World,
    entries: &[&str],
    limits: BatchLimits,
) -> Result<BatchCode, String> {
    let plan = BatchPlan::new(world, entries, limits)?;
    let mut module = super::host::HostModule::new(plan.isa.clone());
    let ids = plan.define(&mut module, world, entries)?;
    if module.has_data() {
        return Err("native scalar batches cannot carry data definitions".into());
    }
    let declarations = module
        .declarations()
        .get_functions()
        .map(|(id, decl)| (decl.linkage_name(id).into_owned(), decl.linkage))
        .collect();
    let entries_code = entries
        .iter()
        .map(|name| {
            let (id, result) = ids[*name];
            ((*name).to_string(), id.as_u32(), result)
        })
        .collect();
    let stats = plan.stats(entries);
    Ok(BatchCode {
        declarations,
        functions: module.functions,
        entries: entries_code,
        stats,
    })
}

/// The most ADTs a batch world may declare.
const MAX_WORLD_ADTS: usize = 256;
/// The most effects a batch world may declare.
const MAX_WORLD_EFFECTS: usize = 128;
/// The most parameters one batch function may take.
const MAX_FUNCTION_PARAMS: usize = 64;
/// The most generic parameters one batch function may take.
const MAX_FUNCTION_GENERICS: usize = 32;

impl BatchLimits {
    /// Whether a whole-world pass is within the batch's structural budget.
    /// The unit runner uses this before optimizing the evaluator fallback.
    pub fn accepts_world(&self, world: &World) -> bool {
        world.adts.len() <= MAX_WORLD_ADTS
            && world.effects.len() <= MAX_WORLD_EFFECTS
            && world.types.len() <= self.max_ast_nodes
            && world.calls.len() <= self.max_ast_nodes
    }
}

fn preflight_world(world: &World, limits: BatchLimits) -> Result<(), String> {
    if !limits.accepts_world(world) {
        return Err("native batch world limit".into());
    }
    Ok(())
}

/// Iterative source-tree guard before the existing recursive lowering helpers.
fn preflight_ast(f: &Function, limits: BatchLimits, count: &mut usize) -> Result<(), String> {
    if f.params.len() > MAX_FUNCTION_PARAMS || f.generics.len() > MAX_FUNCTION_GENERICS {
        return Err("native batch signature limit".into());
    }
    let mut todo = Vec::new();
    if let Some(body) = &f.body {
        todo.push((body, 1usize));
    }
    while let Some((expr, depth)) = todo.pop() {
        *count = count.checked_add(1).ok_or("native batch AST overflow")?;
        if *count > limits.max_ast_nodes || depth > limits.max_ast_depth {
            return Err("native batch AST limit".into());
        }
        let child_depth = depth
            .checked_add(1)
            .ok_or("native batch AST depth overflow")?;
        let mut add = |e| todo.push((e, child_depth));
        match &expr.kind {
            ExprKind::Tuple(es) => es.iter().for_each(&mut add),
            ExprKind::Struct { fields, .. } => fields.iter().for_each(|(_, e)| add(e)),
            ExprKind::Block { statements, tail } => {
                for s in statements {
                    add(match s {
                        Statement::Let { value, .. } => value,
                        Statement::Expr(e) => e,
                    });
                }
                if let Some(e) = tail {
                    add(e);
                }
            }
            ExprKind::Call { callee, args, .. } => {
                add(callee);
                for a in args {
                    add(&a.expr);
                }
            }
            ExprKind::Unary(_, e) | ExprKind::Field(e, _) | ExprKind::Try(e) => add(e),
            ExprKind::Binary(_, a, b) | ExprKind::Index(a, b) | ExprKind::Assign(_, a, b) => {
                add(a);
                add(b);
            }
            ExprKind::If {
                condition,
                then,
                otherwise,
            } => {
                add(condition);
                add(then);
                if let Some(e) = otherwise {
                    add(e);
                }
            }
            ExprKind::Match { value, arms } => {
                add(value);
                for (_, e) in arms {
                    add(e);
                }
            }
            ExprKind::Closure { body, .. } => add(body),
            ExprKind::Handle {
                state,
                body,
                ret,
                ops,
                ..
            } => {
                if let Some((_, e)) = state {
                    add(e);
                }
                add(body);
                add(&ret.body);
                for c in ops {
                    add(&c.body);
                }
            }
            k @ (ExprKind::Loop(_)
            | ExprKind::For { .. }
            | ExprKind::Range { .. }
            | ExprKind::Break(_)
            | ExprKind::Continue
            | ExprKind::Return(_)) => {
                for c in k.control_children().into_iter().flatten() {
                    add(c);
                }
            }
            _ => {}
        }
    }
    Ok(())
}
fn lower_batch(
    world: &World,
    entries: &[&str],
    limits: BatchLimits,
) -> Result<(crate::ir::Program, usize), String> {
    use crate::ir::{Op, Terminator};
    let mut program = crate::ir::Program::default();
    let mut ast_nodes = 0;
    let mut total_instructions = 0usize;
    let mut total_blocks = 0usize;
    let mut todo: Vec<String> = entries.iter().map(|e| (*e).to_string()).collect();
    let mut calls = BTreeMap::new();
    let mut own_cost = BTreeMap::new();
    while let Some(name) = todo.pop() {
        if program.functions.contains_key(&name) {
            continue;
        }
        if program.functions.len() == limits.max_functions {
            return Err("native batch reachable function limit".into());
        }
        let f = world
            .functions
            .get(&name)
            .ok_or_else(|| format!("unknown native batch function {name}"))?;
        if entries.contains(&name.as_str()) && !f.params.is_empty() {
            return Err("native batch entry must take no arguments".into());
        }
        if f.body.is_none() {
            return Err(format!(
                "native batch rejects ambient/foreign import {name}"
            ));
        }
        // Capability effects (ConstTime, Realtime, DetFloat) have no
        // operations; such functions compile like pure ones (lane 23).
        if !f.generics.is_empty()
            || !f.effects.instances.iter().all(|e| {
                crate::capability_effects::is_capability_effect(&e.name) && e.args.is_empty()
            })
            || f.effects.tail.is_some()
        {
            return Err(format!(
                "native batch requires pure ordinary monomorphic function {name}"
            ));
        }
        result_kind(&f.result)?;
        for p in &f.params {
            result_kind(&p.ty)?;
            if p.pass == Pass::Inout {
                return Err("native batch inout parameters unsupported".into());
            }
        }
        preflight_ast(f, limits, &mut ast_nodes)?;
        let mut lowered = crate::ir::lower_functions(world, [f]);
        for body in lowered.functions.values() {
            total_blocks = total_blocks
                .checked_add(body.blocks.len())
                .ok_or("IR block overflow")?;
            for b in &body.blocks {
                total_instructions = total_instructions
                    .checked_add(b.instructions.len())
                    .ok_or("IR instruction overflow")?;
            }
        }
        if total_instructions > limits.max_ir_instructions || total_blocks > limits.max_ir_blocks {
            return Err("native batch IR volume limit".into());
        }
        let ir = lowered
            .functions
            .remove(&name)
            .ok_or("missing native batch IR")?;
        if ir
            .values
            .values()
            .chain(ir.locals.values())
            .any(|t| !scalar_value(t))
        {
            return Err("native batch aggregate/function values unsupported".into());
        }
        let mut edges = vec![vec![]; ir.blocks.len()];
        let mut local_calls = Vec::new();
        let mut cost = ir.blocks.len();
        for (index, block) in ir.blocks.iter().enumerate() {
            cost = cost
                .checked_add(block.instructions.len())
                .ok_or("native batch work overflow")?;
            for inst in &block.instructions {
                if inst.fallible && !matches!(inst.op, Op::Call { .. }) {
                    return Err("native batch fallible primitive unsupported".into());
                }
                match &inst.op {
                    Op::Call {
                        callee,
                        args,
                        capability,
                        types,
                    } => {
                        if capability.is_some()
                            || !types.is_empty()
                            || args.iter().any(|a| a.pass == Pass::Inout)
                        {
                            return Err("native batch indirect/effect call unsupported".into());
                        }
                        if !world.functions.contains_key(callee) {
                            return Err(format!("native batch unresolved/foreign call {callee}"));
                        }
                        local_calls.push(callee.clone());
                        todo.push(callee.clone());
                    }
                    Op::Constant(Literal::String(_) | Literal::ByteString(_))
                    | Op::Indirect { .. }
                    | Op::Closure { .. }
                    | Op::Handle { .. }
                    | Op::Data(_, _)
                    | Op::Project(_, _)
                    | Op::Index(_, _)
                    | Op::Try(_)
                    | Op::Vector { .. }
                    | Op::Tiled { .. }
                    | Op::Seq { .. }
                    | Op::Fip { .. } => {
                        return Err(
                            "native batch unsupported aggregate/indirect/handler operation".into(),
                        );
                    }
                    Op::Read {
                        path,
                        projections,
                        root,
                        ..
                    } if !path.is_empty()
                        || !projections.is_empty()
                        || world.functions.contains_key(root) =>
                    {
                        return Err("native batch projected/function read unsupported".into());
                    }
                    Op::Tuple(es) if !es.is_empty() => {
                        return Err("native batch aggregate tuple unsupported".into());
                    }
                    _ => {}
                }
            }
            match &block.terminator {
                Terminator::Jump { block, .. } => edges[index].push(*block),
                Terminator::Branch { yes, no, .. } => {
                    edges[index].push(*yes);
                    edges[index].push(*no);
                }
                Terminator::Match { arms, .. } => edges[index].extend(arms.iter().map(|(_, i)| *i)),
                _ => {}
            }
        }
        acyclic(&edges)?;
        own_cost.insert(name.clone(), cost);
        calls.insert(name.clone(), local_calls);
        program.functions.insert(name, ir);
    }
    let mut costs = BTreeMap::<String, (usize, usize)>::new();
    while costs.len() < program.functions.len() {
        let before = costs.len();
        for name in program.functions.keys() {
            if costs.contains_key(name) || calls[name].iter().any(|c| !costs.contains_key(c)) {
                continue;
            }
            let (mut cost, mut depth) = (own_cost[name], 1usize);
            for call in &calls[name] {
                cost = cost
                    .checked_add(costs[call].0)
                    .ok_or("native batch expanded-work overflow")?;
                depth = depth.max(
                    costs[call]
                        .1
                        .checked_add(1)
                        .ok_or("native batch call-depth overflow")?,
                );
            }
            if cost > limits.max_execution_work || depth > limits.max_call_depth {
                return Err("native batch expanded-work/call-depth limit".into());
            }
            costs.insert(name.clone(), (cost, depth));
        }
        if costs.len() == before {
            return Err("native batch recursion/cyclic call graph unsupported".into());
        }
    }
    let maximum = entries.iter().map(|e| costs[*e].0).max().unwrap_or(0);
    Ok((program, maximum))
}
fn acyclic(edges: &[Vec<usize>]) -> Result<(), String> {
    let mut indegree = vec![0usize; edges.len()];
    for successors in edges {
        for &target in successors {
            let degree = indegree
                .get_mut(target)
                .ok_or("native batch invalid CFG target")?;
            *degree = degree.checked_add(1).ok_or("CFG degree overflow")?;
        }
    }
    let mut todo: Vec<_> = indegree
        .iter()
        .enumerate()
        .filter_map(|(i, &d)| (d == 0).then_some(i))
        .collect();
    let mut visited = 0;
    while let Some(i) = todo.pop() {
        visited += 1;
        for &target in &edges[i] {
            indegree[target] -= 1;
            if indegree[target] == 0 {
                todo.push(target);
            }
        }
    }
    if visited != edges.len() {
        return Err("native batch cyclic CFG unsupported".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn cyclic_and_invalid_cfgs_are_rejected() {
        assert!(super::acyclic(&[vec![0]]).is_err());
        assert!(super::acyclic(&[vec![1], vec![0]]).is_err());
        assert!(super::acyclic(&[vec![2], vec![]]).is_err());
        assert!(super::acyclic(&[vec![1, 2], vec![2], vec![]]).is_ok());
    }
}
