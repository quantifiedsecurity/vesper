//! The port-backed build of [`check_ops`](super::check_ops): the Vesper port
//! (vesper/src/hazard.ves) makes every decision over flat tables of the
//! device model and the trace, and this wrapper formats the findings the
//! same way the Rust build does.

use std::collections::HashMap;

use super::{
    MmioOp, RULE_RANGE, RULE_RC_READ, RULE_READ_WO, RULE_UNKNOWN, RULE_WRITE_RO, msg_mask_range,
    msg_modify_bits, msg_rc_read, msg_read_wo, msg_value_range, msg_write_bits, msg_write_register,
    rmw_finding,
};
use crate::VerifierFinding;
use crate::binding;
use crate::svd::{DeviceModel, RegisterModel};

/// Words per operation in the trace table (kind, register, a, b).
const OP_WORDS: usize = 4;
/// Words per finding the port returns (operation, rule, detail, mask).
const FINDING_WORDS: usize = 4;
/// Words per field in the field table (offset, width, access).
const FIELD_WORDS: usize = 3;
/// The register index of a path the model does not contain.
const UNKNOWN_REGISTER: u64 = u64::MAX;

/// Operation kinds, as hazard.ves numbers them.
const OP_READ: u64 = 0;
const OP_CONSUME: u64 = 1;
const OP_WRITE: u64 = 2;
const OP_MODIFY: u64 = 3;

/// Rule codes, as hazard.ves numbers them.
const RULE_CODE_UNKNOWN: u64 = 0;
const RULE_CODE_RMW_W1C: u64 = 1;
const RULE_CODE_RC_READ: u64 = 2;
const RULE_CODE_WRITE_RO: u64 = 3;
const RULE_CODE_READ_WO: u64 = 4;
const RULE_CODE_RANGE: u64 = 5;

/// Detail codes, as hazard.ves numbers them.
const DETAIL_WRITE_REGISTER: u64 = 1;
const DETAIL_WRITE_BITS: u64 = 2;
const DETAIL_MODIFY_BITS: u64 = 3;
const DETAIL_RANGE_VALUE: u64 = 4;

/// The flat tables the port reads, and the registers they index.
struct Tables<'m> {
    regs: Vec<u64>,
    fields: Vec<u64>,
    models: Vec<&'m RegisterModel>,
    index: HashMap<&'m str, u64>,
}

fn tables(model: &DeviceModel) -> Tables<'_> {
    let mut t = Tables {
        regs: Vec::new(),
        fields: Vec::new(),
        models: Vec::new(),
        index: HashMap::new(),
    };
    for r in model.peripherals.iter().flat_map(|p| p.registers.iter()) {
        let at = t.models.len() as u64;
        // `DeviceModel::register` returns the first register of a path.
        t.index.entry(r.path.as_str()).or_insert(at);
        t.regs.push(u64::from(r.size_bits));
        t.regs.push((t.fields.len() / FIELD_WORDS) as u64);
        t.regs.push(r.fields.len() as u64);
        for f in &r.fields {
            t.fields.push(u64::from(f.offset));
            t.fields.push(u64::from(f.width));
            t.fields.push(f.access as u64);
        }
        t.models.push(r);
    }
    t
}

pub(super) fn check_ops(
    model: &DeviceModel,
    function: &str,
    ops: &[MmioOp],
) -> Vec<VerifierFinding> {
    let t = tables(model);
    let mut trace = Vec::with_capacity(ops.len() * OP_WORDS);
    for op in ops {
        let (kind, reg, a, b) = match op {
            MmioOp::Read { reg } => (OP_READ, reg, 0, 0),
            MmioOp::Consume { reg } => (OP_CONSUME, reg, 0, 0),
            MmioOp::Write { reg, value } => (OP_WRITE, reg, *value, 0),
            MmioOp::Modify { reg, clear, set } => (OP_MODIFY, reg, *clear, *set),
        };
        trace.extend([
            kind,
            t.index
                .get(reg.as_str())
                .copied()
                .unwrap_or(UNKNOWN_REGISTER),
            a,
            b,
        ]);
    }
    let raw = binding::hazard_check(&t.regs, &t.fields, &trace);
    raw.as_chunks::<FINDING_WORDS>()
        .0
        .iter()
        .map(|w| {
            let i = w[0] as usize;
            let (rule, message) = describe(model, &t, &ops[i], w[1], w[2], w[3]);
            VerifierFinding {
                function: function.to_string(),
                inst: u32::try_from(i).ok(),
                rule,
                message,
            }
        })
        .collect()
}

/// The rule and message of one finding the port reported.
fn describe(
    model: &DeviceModel,
    t: &Tables<'_>,
    op: &MmioOp,
    rule: u64,
    detail: u64,
    mask: u64,
) -> (&'static str, String) {
    let reg = match op {
        MmioOp::Read { reg }
        | MmioOp::Consume { reg }
        | MmioOp::Write { reg, .. }
        | MmioOp::Modify { reg, .. } => reg,
    };
    if rule == RULE_CODE_UNKNOWN {
        return (RULE_UNKNOWN, format!("no register {reg} in {}", model.name));
    }
    let r = t.models[t.index[reg.as_str()] as usize];
    match (rule, detail) {
        (RULE_CODE_RMW_W1C, _) => rmw_finding(r).expect("the port reported a write-clear field"),
        (RULE_CODE_RC_READ, _) => (
            RULE_RC_READ,
            msg_rc_read(r).expect("the port reported a consuming field"),
        ),
        (RULE_CODE_READ_WO, _) => (RULE_READ_WO, msg_read_wo(r)),
        (RULE_CODE_WRITE_RO, DETAIL_WRITE_REGISTER) => (RULE_WRITE_RO, msg_write_register(r)),
        (RULE_CODE_WRITE_RO, DETAIL_WRITE_BITS) => (RULE_WRITE_RO, msg_write_bits(r, mask)),
        (RULE_CODE_WRITE_RO, DETAIL_MODIFY_BITS) => (RULE_WRITE_RO, msg_modify_bits(r)),
        (RULE_CODE_RANGE, DETAIL_RANGE_VALUE) => {
            let MmioOp::Write { value, .. } = op else {
                unreachable!("only a write reports a value range");
            };
            (RULE_RANGE, msg_value_range(r, *value))
        }
        (RULE_CODE_RANGE, _) => (RULE_RANGE, msg_mask_range(r)),
        _ => unreachable!("rule code {rule} detail {detail} from hazard.ves"),
    }
}
