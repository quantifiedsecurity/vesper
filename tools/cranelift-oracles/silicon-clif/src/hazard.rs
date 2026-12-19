//! MMIO access-hazard checks over Cranelift functions: the Rust twin of the
//! constant-address load/store pass of `@vesper/backend-checks`.
//!
//! [`check_function`] checks a Cranelift function whose loads and stores use
//! constant addresses (an `iconst`, optionally plus `iadd_imm`/`iadd` of
//! constants, plus the memory op's offset) against a [`DeviceModel`] with the
//! rules of [`vesper_silicon::hazard`]. Addresses that are not constant are
//! not MMIO as far as this pass can tell and are skipped; the report counts
//! them so a caller can see what was not analysed.

use std::collections::{BTreeMap, HashMap, HashSet};

use cranelift_codegen::ir::{Block, BlockArg, Function, InstructionData, Opcode, Value, ValueDef};

use vesper_silicon::VerifierFinding;
use vesper_silicon::hazard::{
    RULE_UNKNOWN, RULE_WRITE_RO, read_findings, rmw_finding, write_findings,
};
use vesper_silicon::svd::DeviceModel;

/// Which functions may perform consuming reads of which registers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MmioPolicy {
    /// Register path -> functions allowed to read it as a consume.
    pub consumers: BTreeMap<String, Vec<String>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MmioReport {
    pub findings: Vec<VerifierFinding>,
    /// Loads/stores whose address resolved to a modelled register.
    pub mmio_accesses: usize,
    /// Loads/stores whose address was not a constant (not analysed).
    pub non_constant_accesses: usize,
}

/// Deepest chain of instructions [`const_value`] folds before giving up.
const MAX_CONST_DEPTH: u32 = 16;

fn const_value(func: &Function, v: Value, depth: u32) -> Option<i64> {
    if depth > MAX_CONST_DEPTH {
        return None;
    }
    let ValueDef::Result(inst, _) = func.dfg.value_def(func.dfg.resolve_aliases(v)) else {
        return None;
    };
    match &func.dfg.insts[inst] {
        InstructionData::UnaryImm {
            opcode: Opcode::Iconst,
            imm,
        } => Some(imm.bits()),
        InstructionData::BinaryImm64 {
            opcode: Opcode::IaddImm,
            arg,
            imm,
        } => const_value(func, *arg, depth + 1)?.checked_add(imm.bits()),
        InstructionData::Binary {
            opcode: Opcode::Iadd,
            args,
        } => const_value(func, args[0], depth + 1)?.checked_add(const_value(
            func,
            args[1],
            depth + 1,
        )?),
        _ => None,
    }
}

/// Incoming branch arguments of every block parameter.
fn block_param_sources(func: &Function) -> HashMap<(Block, usize), Vec<Value>> {
    let mut map: HashMap<(Block, usize), Vec<Value>> = HashMap::new();
    for block in func.layout.blocks() {
        for inst in func.layout.block_insts(block) {
            let dests = func.dfg.insts[inst]
                .branch_destination(&func.dfg.jump_tables, &func.dfg.exception_tables);
            for call in dests {
                let target = call.block(&func.dfg.value_lists);
                for (i, arg) in call.args(&func.dfg.value_lists).enumerate() {
                    if let BlockArg::Value(v) = arg {
                        map.entry((target, i)).or_default().push(v);
                    }
                }
            }
        }
    }
    map
}

/// Registers whose loaded values flow into `v` (through arithmetic and
/// block parameters).
fn loaded_sources(
    func: &Function,
    v: Value,
    loads: &HashMap<Value, u64>,
    params: &HashMap<(Block, usize), Vec<Value>>,
    out: &mut HashSet<u64>,
) {
    let mut stack = vec![v];
    let mut seen = HashSet::new();
    while let Some(v) = stack.pop() {
        let v = func.dfg.resolve_aliases(v);
        if !seen.insert(v) {
            continue;
        }
        if let Some(&addr) = loads.get(&v) {
            out.insert(addr);
            continue;
        }
        match func.dfg.value_def(v) {
            ValueDef::Result(inst, _) if !func.dfg.insts[inst].opcode().can_load() => {
                stack.extend(func.dfg.inst_args(inst).iter().copied());
            }
            ValueDef::Param(block, i) => {
                if let Some(vs) = params.get(&(block, i)) {
                    stack.extend(vs.iter().copied());
                }
            }
            _ => {}
        }
    }
}

/// A memory access: every load and store opcode, including extending loads
/// and truncating stores, with the width actually accessed.
struct Access {
    store: Option<Value>,
    address: Option<u64>,
    bits: u32,
}

fn access(func: &Function, inst: cranelift_codegen::ir::Inst) -> Option<Access> {
    let resolve = |base: Value, offset: i32| {
        const_value(func, base, 0)
            .and_then(|a| a.checked_add(i64::from(offset)))
            .map(|a| a as u64)
    };
    match &func.dfg.insts[inst] {
        InstructionData::Load {
            opcode,
            arg,
            offset,
            ..
        } => {
            let bits = match opcode {
                Opcode::Uload8 | Opcode::Sload8 => 8,
                Opcode::Uload16 | Opcode::Sload16 => 16,
                Opcode::Uload32 | Opcode::Sload32 => 32,
                _ => func.dfg.value_type(func.dfg.first_result(inst)).bits(),
            };
            Some(Access {
                store: None,
                address: resolve(*arg, i32::from(*offset)),
                bits,
            })
        }
        InstructionData::Store {
            opcode,
            args,
            offset,
            ..
        } => {
            let bits = match opcode {
                Opcode::Istore8 => 8,
                Opcode::Istore16 => 16,
                Opcode::Istore32 => 32,
                _ => func.dfg.value_type(args[0]).bits(),
            };
            Some(Access {
                store: Some(args[0]),
                address: resolve(args[1], i32::from(*offset)),
                bits,
            })
        }
        _ => None,
    }
}

/// Checks the constant-address loads and stores of one Cranelift function.
pub fn check_function(func: &Function, model: &DeviceModel, policy: &MmioPolicy) -> MmioReport {
    let name = crate::stack::symbol_of_user_func(&func.name);
    let mut report = MmioReport::default();
    let params = block_param_sources(func);
    // All constant-address loads first, so dependencies through blocks that
    // come later in the layout are seen too.
    let mut loads: HashMap<Value, u64> = HashMap::new();
    for block in func.layout.blocks() {
        for inst in func.layout.block_insts(block) {
            if let Some(Access {
                store: None,
                address: Some(a),
                ..
            }) = access(func, inst)
            {
                loads.insert(func.dfg.first_result(inst), a);
            }
        }
    }
    for block in func.layout.blocks() {
        for inst in func.layout.block_insts(block) {
            let Some(acc) = access(func, inst) else {
                continue;
            };
            let idx = Some(inst.as_u32());
            let mut out = Vec::new();
            let Some(addr) = acc.address else {
                report.non_constant_accesses += 1;
                continue;
            };
            let what = if acc.store.is_some() {
                "store to"
            } else {
                "load from"
            };
            let Some(r) = model.register_at(addr) else {
                out.push((RULE_UNKNOWN, format!("{what} unmodelled address {addr:#x}")));
                push(&mut report, &name, idx, out);
                continue;
            };
            report.mmio_accesses += 1;
            match acc.store {
                None => {
                    let consumer = policy
                        .consumers
                        .get(&r.path)
                        .is_some_and(|fs| fs.contains(&name));
                    read_findings(r, consumer, &mut out);
                }
                Some(value) => {
                    let mut sources = HashSet::new();
                    loaded_sources(func, value, &loads, &params, &mut sources);
                    if sources.contains(&addr) {
                        out.extend(rmw_finding(r));
                    }
                    if let Some(v) = const_value(func, value, 0) {
                        let v = if acc.bits >= u64::BITS {
                            v as u64
                        } else {
                            (v as u64) & ((1u64 << acc.bits) - 1)
                        };
                        write_findings(r, v, &mut out);
                    } else if !r.fields.iter().any(|f| f.access.writable()) {
                        out.push((
                            RULE_WRITE_RO,
                            format!("write to read-only register {}", r.path),
                        ));
                    }
                }
            }
            push(&mut report, &name, idx, out);
        }
    }
    report
}

fn push(report: &mut MmioReport, name: &str, inst: Option<u32>, out: Vec<(&'static str, String)>) {
    report
        .findings
        .extend(out.into_iter().map(|(rule, message)| VerifierFinding {
            function: name.to_string(),
            inst,
            rule,
            message,
        }));
}
