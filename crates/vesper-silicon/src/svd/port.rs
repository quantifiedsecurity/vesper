//! The port-backed build of the SVD access classification and register
//! classes: the Vesper port (vesper/src/svd.ves) decides, and this wrapper
//! maps the `svd-parser` enums to its codes and builds the same
//! [`SvdError::UnsupportedAccess`] text the Rust build does.

#[cfg(any(not(vesper_port), test))]
use svd_parser::svd::{Access, ModifiedWriteValues, ReadAction};

use super::{
    DeviceModel, FieldAccess, FieldModel, PeripheralModel, RegisterClass, RegisterModel, SvdError,
};
use crate::binding;

/// `Access` codes, as svd.ves numbers them. `ACCESS_NONE` is any code past
/// the five variants (`classify` defaults it to read-write).
#[cfg(any(not(vesper_port), test))]
const ACCESS_READ_ONLY: u64 = 0;
#[cfg(any(not(vesper_port), test))]
const ACCESS_WRITE_ONLY: u64 = 1;
#[cfg(any(not(vesper_port), test))]
const ACCESS_READ_WRITE: u64 = 2;
#[cfg(any(not(vesper_port), test))]
const ACCESS_WRITE_ONCE: u64 = 3;
#[cfg(any(not(vesper_port), test))]
const ACCESS_READ_WRITE_ONCE: u64 = 4;
#[cfg(any(not(vesper_port), test))]
const ACCESS_NONE: u64 = 5;

/// `ModifiedWriteValues` codes, as svd.ves numbers them; `MWV_OTHER` is any
/// variant the model rejects.
#[cfg(any(not(vesper_port), test))]
const MWV_NONE: u64 = 0;
#[cfg(any(not(vesper_port), test))]
const MWV_ONE_TO_CLEAR: u64 = 1;
#[cfg(any(not(vesper_port), test))]
const MWV_ONE_TO_SET: u64 = 2;
#[cfg(any(not(vesper_port), test))]
const MWV_ONE_TO_TOGGLE: u64 = 3;
#[cfg(any(not(vesper_port), test))]
const MWV_ZERO_TO_CLEAR: u64 = 4;
#[cfg(any(not(vesper_port), test))]
const MWV_MODIFY: u64 = 5;
#[cfg(any(not(vesper_port), test))]
const MWV_OTHER: u64 = 6;

/// `ReadAction` codes, as svd.ves numbers them; `READ_ACTION_OTHER` is `set`
/// or `modifyExternal`.
#[cfg(any(not(vesper_port), test))]
const READ_ACTION_NONE: u64 = 0;
#[cfg(any(not(vesper_port), test))]
const READ_ACTION_CLEAR: u64 = 1;
#[cfg(any(not(vesper_port), test))]
const READ_ACTION_MODIFY: u64 = 2;
#[cfg(any(not(vesper_port), test))]
const READ_ACTION_OTHER: u64 = 3;

/// Error codes the port returns in place of a `FieldAccess` code.
#[cfg(any(not(vesper_port), test))]
const ERR_READ_ACTION: u64 = 100;
#[cfg(any(not(vesper_port), test))]
const ERR_READ_ONLY_MWV: u64 = 101;
#[cfg(any(not(vesper_port), test))]
const ERR_WRITE_ONLY_READ_ACTION: u64 = 102;
#[cfg(any(not(vesper_port), test))]
const ERR_WRITE_ONLY_MWV: u64 = 103;
#[cfg(any(not(vesper_port), test))]
const ERR_READ_WRITE_MWV: u64 = 104;
#[cfg(any(not(vesper_port), test))]
const ERR_READ_ACTION_WITH_MWV: u64 = 105;

/// The `FieldAccess` variants in declaration order, which is their code.
const FIELD_ACCESS: [FieldAccess; 10] = [
    FieldAccess::ReadWrite,
    FieldAccess::ReadOnly,
    FieldAccess::WriteOnly,
    FieldAccess::Write1ToClear,
    FieldAccess::ReadToClear,
    FieldAccess::Write1ToSet,
    FieldAccess::Write1ToToggle,
    FieldAccess::Write0ToClear,
    FieldAccess::ReadSideEffect,
    FieldAccess::ReadSideEffectWrite,
];

/// The `RegisterClass` variants in declaration order, which is their code.
const REGISTER_CLASS: [RegisterClass; 6] = [
    RegisterClass::ReadOnly,
    RegisterClass::WriteOnly,
    RegisterClass::ReadToClear,
    RegisterClass::ConsumeWrite,
    RegisterClass::WriteClear,
    RegisterClass::ReadWrite,
];

#[cfg(any(not(vesper_port), test))]
fn access_code(access: Option<Access>) -> u64 {
    match access {
        None => ACCESS_NONE,
        Some(Access::ReadOnly) => ACCESS_READ_ONLY,
        Some(Access::WriteOnly) => ACCESS_WRITE_ONLY,
        Some(Access::ReadWrite) => ACCESS_READ_WRITE,
        Some(Access::WriteOnce) => ACCESS_WRITE_ONCE,
        Some(Access::ReadWriteOnce) => ACCESS_READ_WRITE_ONCE,
    }
}

#[cfg(any(not(vesper_port), test))]
fn mwv_code(mwv: Option<ModifiedWriteValues>) -> u64 {
    match mwv {
        None => MWV_NONE,
        Some(ModifiedWriteValues::OneToClear) => MWV_ONE_TO_CLEAR,
        Some(ModifiedWriteValues::OneToSet) => MWV_ONE_TO_SET,
        Some(ModifiedWriteValues::OneToToggle) => MWV_ONE_TO_TOGGLE,
        Some(ModifiedWriteValues::ZeroToClear) => MWV_ZERO_TO_CLEAR,
        Some(ModifiedWriteValues::Modify) => MWV_MODIFY,
        Some(_) => MWV_OTHER,
    }
}

#[cfg(any(not(vesper_port), test))]
fn read_action_code(read_action: Option<ReadAction>) -> u64 {
    match read_action {
        None => READ_ACTION_NONE,
        Some(ReadAction::Clear) => READ_ACTION_CLEAR,
        Some(ReadAction::Modify) => READ_ACTION_MODIFY,
        Some(_) => READ_ACTION_OTHER,
    }
}

#[cfg(any(not(vesper_port), test))]
pub(super) fn classify(
    register: &str,
    field: &str,
    access: Option<Access>,
    mwv: Option<ModifiedWriteValues>,
    read_action: Option<ReadAction>,
) -> Result<FieldAccess, SvdError> {
    let code = binding::svd_classify(
        access_code(access),
        mwv_code(mwv),
        read_action_code(read_action),
    );
    let detail = match code {
        ERR_READ_ACTION => format!("readAction={:?}", read_action.expect("a rejected action")),
        ERR_READ_ONLY_MWV => "modifiedWriteValues on a read-only field".to_string(),
        ERR_WRITE_ONLY_READ_ACTION => "readAction on a write-only field".to_string(),
        ERR_WRITE_ONLY_MWV => format!(
            "write-only with modifiedWriteValues={:?}",
            mwv.expect("a rejected mode")
        ),
        ERR_READ_WRITE_MWV => format!("modifiedWriteValues={:?}", mwv.expect("a rejected mode")),
        ERR_READ_ACTION_WITH_MWV => "readAction with modifiedWriteValues".to_string(),
        _ => return Ok(FIELD_ACCESS[code as usize]),
    };
    Err(SvdError::UnsupportedAccess {
        register: register.to_string(),
        field: field.to_string(),
        detail,
    })
}

pub(super) fn class(fields: &[FieldModel]) -> RegisterClass {
    let accesses: Vec<u64> = fields.iter().map(|f| f.access as u64).collect();
    REGISTER_CLASS[binding::svd_register_class(&accesses) as usize]
}

const STATUS_OK: u64 = 0;
const STATUS_ERR_PARSE: u64 = 1;
const STATUS_ERR_UNSUPPORTED_ACCESS: u64 = 2;
const STATUS_ERR_MISSING_SIZE: u64 = 3;
const STATUS_ERR_UNSUPPORTED_SIZE: u64 = 4;
const STATUS_ERR_FIELD_OUT_OF_RANGE: u64 = 5;
const STATUS_ERR_FIELD_OVERLAP: u64 = 6;
const STATUS_ERR_DUPLICATE_REGISTER: u64 = 7;
const STATUS_ERR_ADDRESS_OVERFLOW: u64 = 8;

const STR_SYNTH_BIT: u64 = 1 << 63;

fn read_str(xml: &[u8], synth: &[u8], off: u64, len: u64) -> String {
    let slice = if (off & STR_SYNTH_BIT) != 0 {
        let start = (off & !STR_SYNTH_BIT) as usize;
        &synth[start..start + len as usize]
    } else {
        let start = off as usize;
        &xml[start..start + len as usize]
    };
    String::from_utf8_lossy(slice).into_owned()
}

pub(super) fn from_svd(xml: &str) -> Result<DeviceModel, SvdError> {
    let xml_bytes = xml.as_bytes();
    let parsed = binding::svd_parse_model(xml_bytes);
    let view = parsed.as_ref();
    let words = view.words();
    let w = words.as_slice();
    let bytes = view.bytes();
    let b = bytes.as_slice();

    match w[0] {
        STATUS_OK => {}
        STATUS_ERR_PARSE => return Err(SvdError::Parse(read_str(xml_bytes, b, w[1], w[2]))),
        STATUS_ERR_UNSUPPORTED_ACCESS => {
            let register = read_str(xml_bytes, b, w[1], w[2]);
            let field = read_str(xml_bytes, b, w[3], w[4]);
            let detail = format!(
                "classify_code={}, access={}, extra_off={}",
                w[5], w[6], w[7]
            );
            return Err(SvdError::UnsupportedAccess {
                register,
                field,
                detail,
            });
        }
        STATUS_ERR_MISSING_SIZE => {
            return Err(SvdError::MissingSize {
                register: read_str(xml_bytes, b, w[1], w[2]),
            });
        }
        STATUS_ERR_UNSUPPORTED_SIZE => {
            return Err(SvdError::UnsupportedSize {
                register: read_str(xml_bytes, b, w[1], w[2]),
                bits: w[3] as u32,
            });
        }
        STATUS_ERR_FIELD_OUT_OF_RANGE => {
            return Err(SvdError::FieldOutOfRange {
                register: read_str(xml_bytes, b, w[1], w[2]),
                field: read_str(xml_bytes, b, w[3], w[4]),
            });
        }
        STATUS_ERR_FIELD_OVERLAP => {
            return Err(SvdError::FieldOverlap {
                register: read_str(xml_bytes, b, w[1], w[2]),
                field: read_str(xml_bytes, b, w[5], w[6]),
            });
        }
        STATUS_ERR_DUPLICATE_REGISTER => {
            return Err(SvdError::DuplicateRegister {
                path: read_str(xml_bytes, b, w[1], w[2]),
            });
        }
        STATUS_ERR_ADDRESS_OVERFLOW => {
            return Err(SvdError::AddressOverflow {
                register: read_str(xml_bytes, b, w[1], w[2]),
            });
        }
        other => {
            return Err(SvdError::Parse(format!("unknown svd status {other}")));
        }
    }

    let name = read_str(xml_bytes, b, w[1], w[2]);
    let num_periphs = w[3] as usize;
    let mut idx = 4usize;
    let mut peripherals = Vec::with_capacity(num_periphs);
    for _ in 0..num_periphs {
        let pname = read_str(xml_bytes, b, w[idx], w[idx + 1]);
        let base_address = w[idx + 2];
        let num_regs = w[idx + 3] as usize;
        idx += 4;
        let mut registers = Vec::with_capacity(num_regs);
        for _ in 0..num_regs {
            let rpath = read_str(xml_bytes, b, w[idx], w[idx + 1]);
            let rname = read_str(xml_bytes, b, w[idx + 2], w[idx + 3]);
            let offset = w[idx + 4] as u32;
            let address = w[idx + 5];
            let size_bits = w[idx + 6] as u32;
            let reset_value = w[idx + 7];
            let num_fields = w[idx + 8] as usize;
            idx += 9;
            let mut fields = Vec::with_capacity(num_fields);
            for _ in 0..num_fields {
                let fname = read_str(xml_bytes, b, w[idx], w[idx + 1]);
                let foffset = w[idx + 2] as u32;
                let fwidth = w[idx + 3] as u32;
                let faccess = FIELD_ACCESS[w[idx + 4] as usize];
                idx += 5;
                fields.push(FieldModel {
                    name: fname,
                    offset: foffset,
                    width: fwidth,
                    access: faccess,
                });
            }
            registers.push(RegisterModel {
                path: rpath,
                name: rname,
                offset,
                address,
                size_bits,
                reset_value,
                fields,
            });
        }
        peripherals.push(PeripheralModel {
            name: pname,
            base_address,
            registers,
        });
    }
    Ok(DeviceModel { name, peripherals })
}
