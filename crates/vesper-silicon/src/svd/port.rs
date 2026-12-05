//! The port-backed build of the SVD access classification and register
//! classes: the Vesper port (vesper/src/svd.ves) decides, and this wrapper
//! maps the `svd-parser` enums to its codes and builds the same
//! [`SvdError::UnsupportedAccess`] text the Rust build does.

use svd_parser::svd::{Access, ModifiedWriteValues, ReadAction};

use super::{FieldAccess, FieldModel, RegisterClass, SvdError};
use crate::binding;

/// `Access` codes, as svd.ves numbers them. `ACCESS_NONE` is any code past
/// the five variants (`classify` defaults it to read-write).
const ACCESS_READ_ONLY: u64 = 0;
const ACCESS_WRITE_ONLY: u64 = 1;
const ACCESS_READ_WRITE: u64 = 2;
const ACCESS_WRITE_ONCE: u64 = 3;
const ACCESS_READ_WRITE_ONCE: u64 = 4;
const ACCESS_NONE: u64 = 5;

/// `ModifiedWriteValues` codes, as svd.ves numbers them; `MWV_OTHER` is any
/// variant the model rejects.
const MWV_NONE: u64 = 0;
const MWV_ONE_TO_CLEAR: u64 = 1;
const MWV_ONE_TO_SET: u64 = 2;
const MWV_ONE_TO_TOGGLE: u64 = 3;
const MWV_ZERO_TO_CLEAR: u64 = 4;
const MWV_MODIFY: u64 = 5;
const MWV_OTHER: u64 = 6;

/// `ReadAction` codes, as svd.ves numbers them; `READ_ACTION_OTHER` is `set`
/// or `modifyExternal`.
const READ_ACTION_NONE: u64 = 0;
const READ_ACTION_CLEAR: u64 = 1;
const READ_ACTION_MODIFY: u64 = 2;
const READ_ACTION_OTHER: u64 = 3;

/// Error codes the port returns in place of a `FieldAccess` code.
const ERR_READ_ACTION: u64 = 100;
const ERR_READ_ONLY_MWV: u64 = 101;
const ERR_WRITE_ONLY_READ_ACTION: u64 = 102;
const ERR_WRITE_ONLY_MWV: u64 = 103;
const ERR_READ_WRITE_MWV: u64 = 104;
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

fn read_action_code(read_action: Option<ReadAction>) -> u64 {
    match read_action {
        None => READ_ACTION_NONE,
        Some(ReadAction::Clear) => READ_ACTION_CLEAR,
        Some(ReadAction::Modify) => READ_ACTION_MODIFY,
        Some(_) => READ_ACTION_OTHER,
    }
}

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
