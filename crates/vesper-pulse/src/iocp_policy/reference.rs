//! Pure-Rust reference for the IOCP driver policy decisions.

use super::{
    BIND_ASSOCIATED, BIND_ASSUME_OWNED, BIND_ERR_ASSOCIATE, BIND_ERR_CANNOT_REBIND,
    BIND_ERR_FOREIGN_PORT, BIND_ERR_OTHER_IN_FLIGHT, BIND_KEEP, BIND_REBIND, CANCEL_IO_ERR,
    CANCEL_IO_NOT_FOUND, CANCEL_IO_OK, CANCEL_OFFLOAD_MARK, CANCEL_OFFLOAD_SYNC_IO,
    CANCEL_STATE_KERNEL, CANCEL_STATE_NONE, CANCEL_STATE_OFFLOAD, CANCEL_STATE_SOCKET,
    FINISH_ERR_INVALID_LEN, FINISH_PASS, FINISH_TRUNCATE, IocpResult, POLL_CONTINUE, POLL_ERROR,
    POLL_RETURN, ROUTE_ERR_OFFLOAD_BUSY, ROUTE_OFFLOAD, ROUTE_OVERLAPPED, ROUTE_SYNC_DISK,
    SOCKET_POLL_CANCELLED, SOCKET_POLL_LOCAL_CLOSE, SOCKET_POLL_STATUS_ERR, SOCKET_POLL_TRANSFER,
    SOCKET_WOULD_BLOCK_CANCEL, SOCKET_WOULD_BLOCK_REARM, STATE_KERNEL, STATE_OFFLOADED,
    STATE_SOCKET, SUBMIT_ERR_BUFFER_TOO_LARGE, SUBMIT_ERR_IDS_EXHAUSTED, SUBMIT_ERR_QUEUE_FULL,
    SUBMIT_OK,
};

const ERROR_HANDLE_EOF: u64 = 38;
const ERROR_BROKEN_PIPE: u64 = 109;
const ERROR_IO_PENDING: u64 = 997;
const INFINITE_TIMEOUT_MS: u64 = u32::MAX as u64;
const MAX_BUFFER_BYTES: u64 = u32::MAX as u64;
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

pub(crate) fn iocp_submit_precheck(
    entries_len: u64,
    capacity: u64,
    buffer_len: u64,
    next_id: u64,
) -> u64 {
    if entries_len >= capacity {
        return SUBMIT_ERR_QUEUE_FULL;
    }
    if buffer_len > MAX_BUFFER_BYTES {
        return SUBMIT_ERR_BUFFER_TOO_LARGE;
    }
    if next_id == u64::MAX {
        return SUBMIT_ERR_IDS_EXHAUSTED;
    }
    SUBMIT_OK
}

pub(crate) fn iocp_submit_handle_route(sync: bool, is_disk: bool, can_offload: bool) -> u64 {
    if sync && is_disk {
        return ROUTE_SYNC_DISK;
    }
    if sync {
        if can_offload {
            return ROUTE_OFFLOAD;
        }
        return ROUTE_ERR_OFFLOAD_BUSY;
    }
    ROUTE_OVERLAPPED
}

pub(crate) fn iocp_cancel_io_ex_result(ok: bool, err_not_found: bool) -> u64 {
    if ok {
        return CANCEL_IO_OK;
    }
    if err_not_found {
        return CANCEL_IO_NOT_FOUND;
    }
    CANCEL_IO_ERR
}

pub(crate) fn iocp_start_is_pending(ok: bool, code: u64) -> bool {
    !ok && code == ERROR_IO_PENDING
}

pub(crate) fn iocp_finish_action(ok: bool, is_read: bool, bytes: u64, buffer_len: u64) -> u64 {
    if ok && bytes > buffer_len {
        return FINISH_ERR_INVALID_LEN;
    }
    if ok && is_read {
        return FINISH_TRUNCATE;
    }
    FINISH_PASS
}

pub(crate) fn iocp_cancel_state_action(state: u64) -> u64 {
    if state == STATE_OFFLOADED {
        return CANCEL_STATE_OFFLOAD;
    }
    if state == STATE_SOCKET {
        return CANCEL_STATE_SOCKET;
    }
    if state == STATE_KERNEL {
        return CANCEL_STATE_KERNEL;
    }
    CANCEL_STATE_NONE
}

pub(crate) fn iocp_cancel_offload_action(current_is_request: bool) -> u64 {
    if current_is_request {
        return CANCEL_OFFLOAD_SYNC_IO;
    }
    CANCEL_OFFLOAD_MARK
}

pub(crate) fn iocp_poll_after_batch(had_error: bool, completed_empty: bool, wait: bool) -> u64 {
    if had_error {
        return POLL_ERROR;
    }
    if completed_empty && wait {
        return POLL_CONTINUE;
    }
    POLL_RETURN
}
