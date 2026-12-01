//! Pure-Rust reference for the IOCP driver policy decisions.

use super::{
    BIND_ASSOCIATED, BIND_ASSUME_OWNED, BIND_ERR_ASSOCIATE, BIND_ERR_CANNOT_REBIND,
    BIND_ERR_FOREIGN_PORT, BIND_ERR_OTHER_IN_FLIGHT, BIND_KEEP, BIND_REBIND, IocpResult,
};

const ERROR_HANDLE_EOF: u64 = 38;
const ERROR_BROKEN_PIPE: u64 = 109;
const INFINITE_TIMEOUT_MS: u64 = u32::MAX as u64;
const CANCEL_RETRY_MS: u64 = 5;

pub(crate) fn iocp_result(is_read: bool, ok: bool, bytes: u64, code: u64) -> IocpResult {
    if ok {
        return IocpResult {
            is_ok: true,
            value: bytes,
        };
    }
    if is_read && (code == ERROR_HANDLE_EOF || code == ERROR_BROKEN_PIPE) {
        return IocpResult {
            is_ok: true,
            value: 0,
        };
    }
    IocpResult {
        is_ok: false,
        value: code,
    }
}

pub(crate) fn iocp_can_offload(any_idle: bool, offloaders_len: u64, offload_limit: u64) -> bool {
    any_idle || offloaders_len < offload_limit
}

pub(crate) fn iocp_poll_timeout_ms(wait: bool, retrying: bool) -> u64 {
    if !wait {
        return 0;
    }
    if retrying {
        return CANCEL_RETRY_MS;
    }
    INFINITE_TIMEOUT_MS
}

pub(crate) fn iocp_binding_step(
    known_found: bool,
    known_same_port: bool,
    known_in_flight: u64,
    create_ok: bool,
    create_err_invalid_param: bool,
    can_rebind: bool,
) -> u64 {
    if known_found && known_in_flight > 0 {
        if known_same_port {
            return BIND_KEEP;
        }
        return BIND_ERR_OTHER_IN_FLIGHT;
    }
    if create_ok {
        return BIND_ASSOCIATED;
    }
    if !create_err_invalid_param {
        return BIND_ERR_ASSOCIATE;
    }
    if !known_found {
        return BIND_ERR_FOREIGN_PORT;
    }
    if can_rebind {
        return BIND_REBIND;
    }
    if known_same_port {
        return BIND_ASSUME_OWNED;
    }
    BIND_ERR_CANNOT_REBIND
}
