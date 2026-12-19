//! MMIO access-hazard checks against a [`DeviceModel`] (§26.1 item 4).
//!
//! [`check_ops`] checks a driver's register-operation trace ([`MmioOp`]).
//! The Cranelift twin, which checks a function's constant-address loads and
//! stores with the same rules, is `tools/cranelift-oracles/silicon-clif`.
//!
//! Rules: read-modify-write of a register that has a W1C, W1T or W0C field;
//! a plain read of a register with a read-to-clear or read-side-effect
//! (`readAction=modify`) field outside an explicit consume; a write that sets bits of a read-only field (or any write to a
//! fully read-only register); a read of a write-only register; a value wider
//! than the register.

use crate::VerifierFinding;
use crate::svd::{DeviceModel, RegisterClass, RegisterModel};

// The port-backed build of check_ops (hazard.ves).
#[cfg(vesper_port)]
#[path = "hazard/port.rs"]
mod port;

pub const RULE_RMW_W1C: &str = "silicon.mmio.rmw_of_write_clear_register";
pub const RULE_RC_READ: &str = "silicon.mmio.read_to_clear_outside_consume";
pub const RULE_WRITE_RO: &str = "silicon.mmio.write_to_read_only";
pub const RULE_READ_WO: &str = "silicon.mmio.read_of_write_only";
pub const RULE_RANGE: &str = "silicon.mmio.value_out_of_range";
pub const RULE_UNKNOWN: &str = "silicon.mmio.unknown_register";

/// One register operation of a driver trace. `reg` is `PERIPHERAL.REGISTER`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MmioOp {
    Read {
        reg: String,
    },
    /// An explicit consuming read of a read-to-clear register.
    Consume {
        reg: String,
    },
    Write {
        reg: String,
        value: u64,
    },
    /// `reg = (reg & !clear) | set`.
    Modify {
        reg: String,
        clear: u64,
        set: u64,
    },
}

fn ro_mask(r: &RegisterModel) -> u64 {
    r.mask_where(|a| !a.writable())
}

fn msg_value_range(r: &RegisterModel, value: u64) -> String {
    format!("value {value:#x} wider than {}-bit {}", r.size_bits, r.path)
}

fn msg_write_register(r: &RegisterModel) -> String {
    format!("write to read-only register {}", r.path)
}

fn msg_write_bits(r: &RegisterModel, bits: u64) -> String {
    format!("write sets read-only bits {bits:#x} of {}", r.path)
}

fn msg_modify_bits(r: &RegisterModel) -> String {
    format!("modify sets read-only bits of {}", r.path)
}

fn msg_mask_range(r: &RegisterModel) -> String {
    format!("mask wider than {}", r.path)
}

fn msg_read_wo(r: &RegisterModel) -> String {
    format!("read of write-only register {}", r.path)
}

fn msg_rc_read(r: &RegisterModel) -> Option<String> {
    let consuming: Vec<&str> = r
        .fields
        .iter()
        .filter(|f| f.access.consuming_read())
        .map(|f| f.name.as_str())
        .collect();
    (!consuming.is_empty()).then(|| {
        format!(
            "plain read of {} whose read has a side effect on field(s) {}; use an explicit consume",
            r.path,
            consuming.join(", ")
        )
    })
}

/// The findings of a write of `value` to a register, shared with the Cranelift oracle.
pub fn write_findings(r: &RegisterModel, value: u64, out: &mut Vec<(&'static str, String)>) {
    if value & !r.width_mask() != 0 {
        out.push((RULE_RANGE, msg_value_range(r, value)));
    }
    if !r.fields.iter().any(|f| f.access.writable()) {
        out.push((RULE_WRITE_RO, msg_write_register(r)));
    } else if value & ro_mask(r) != 0 {
        out.push((RULE_WRITE_RO, msg_write_bits(r, value & ro_mask(r))));
    }
}

/// The finding of a read-modify-write of a register, shared with the Cranelift oracle.
pub fn rmw_finding(r: &RegisterModel) -> Option<(&'static str, String)> {
    let hazard: Vec<&str> = r
        .fields
        .iter()
        .filter(|f| f.access.rmw_hazard())
        .map(|f| f.name.as_str())
        .collect();
    (!hazard.is_empty()).then(|| {
        (
            RULE_RMW_W1C,
            format!(
                "read-modify-write of {} writes back pending bits of write-clear field(s) {}",
                r.path,
                hazard.join(", ")
            ),
        )
    })
}

/// The findings of a read of a register, shared with the Cranelift oracle.
pub fn read_findings(r: &RegisterModel, consume: bool, out: &mut Vec<(&'static str, String)>) {
    if r.class() == RegisterClass::WriteOnly {
        out.push((RULE_READ_WO, msg_read_wo(r)));
    }
    if !consume && let Some(message) = msg_rc_read(r) {
        out.push((RULE_RC_READ, message));
    }
}

/// Checks a register-operation trace. `inst` in findings is the op index.
pub fn check_ops(model: &DeviceModel, function: &str, ops: &[MmioOp]) -> Vec<VerifierFinding> {
    #[cfg(vesper_port)]
    {
        port::check_ops(model, function, ops)
    }
    #[cfg(not(vesper_port))]
    {
        check_ops_rust(model, function, ops)
    }
}
