//! Pure-Rust reference for the IOCP driver policy decisions.

use super::{
    BIND_ASSOCIATED, BIND_ASSUME_OWNED, BIND_ERR_ASSOCIATE, BIND_ERR_CANNOT_REBIND,
    BIND_ERR_FOREIGN_PORT, BIND_ERR_OTHER_IN_FLIGHT, BIND_KEEP, BIND_REBIND, IocpResult,
    SOCKET_POLL_CANCELLED, SOCKET_POLL_LOCAL_CLOSE, SOCKET_POLL_STATUS_ERR, SOCKET_POLL_TRANSFER,
    SOCKET_WOULD_BLOCK_CANCEL, SOCKET_WOULD_BLOCK_REARM,
};

const ERROR_HANDLE_EOF: u64 = 38;
const ERROR_BROKEN_PIPE: u64 = 109;
const INFINITE_TIMEOUT_MS: u64 = u32::MAX as u64;
const CANCEL_RETRY_MS: u64 = 5;

const AFD_POLL_RECEIVE: u64 = 0x0001;
const AFD_POLL_SEND: u64 = 0x0004;
const AFD_POLL_DISCONNECT: u64 = 0x0008;
const AFD_POLL_ABORT: u64 = 0x0010;
const AFD_POLL_LOCAL_CLOSE: u64 = 0x0020;
const AFD_POLL_CONNECT_FAIL: u64 = 0x0100;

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

pub(crate) fn iocp_afd_interest(is_read: bool) -> u64 {
    let failure = AFD_POLL_ABORT | AFD_POLL_LOCAL_CLOSE | AFD_POLL_CONNECT_FAIL;
    if is_read {
        return AFD_POLL_RECEIVE | AFD_POLL_DISCONNECT | failure;
    }
    AFD_POLL_SEND | failure
}

pub(crate) fn iocp_socket_poll_action(
    status_negative: bool,
    status_cancelled: bool,
    number_of_handles: u64,
    events: u64,
) -> u64 {
    if status_negative {
        if status_cancelled {
            return SOCKET_POLL_CANCELLED;
        }
        return SOCKET_POLL_STATUS_ERR;
    }
    if number_of_handles == 1 && (events & AFD_POLL_LOCAL_CLOSE) != 0 {
        return SOCKET_POLL_LOCAL_CLOSE;
    }
    SOCKET_POLL_TRANSFER
}

pub(crate) fn iocp_socket_would_block_action(cancelling: bool) -> u64 {
    if cancelling {
        return SOCKET_WOULD_BLOCK_CANCEL;
    }
    SOCKET_WOULD_BLOCK_REARM
}
