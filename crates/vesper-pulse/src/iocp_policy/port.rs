//! Vesper-backed IOCP driver policy decisions (`vesper/src/iocp_policy.ves`).

use super::IocpResult;
use crate::port::iocp_policy as ffi;

pub(crate) fn iocp_result(is_read: bool, ok: bool, bytes: u64, code: u64) -> IocpResult {
    let res = ffi::iocp_result(is_read, ok, bytes, code);
    IocpResult {
        is_ok: res.is_ok,
        value: res.value,
    }
}

pub(crate) fn iocp_can_offload(any_idle: bool, offloaders_len: u64, offload_limit: u64) -> bool {
    ffi::iocp_can_offload(any_idle, offloaders_len, offload_limit)
}

pub(crate) fn iocp_poll_timeout_ms(wait: bool, retrying: bool) -> u64 {
    ffi::iocp_poll_timeout_ms(wait, retrying)
}

pub(crate) fn iocp_binding_step(
    known_found: bool,
    known_same_port: bool,
    known_in_flight: u64,
    create_ok: bool,
    create_err_invalid_param: bool,
    can_rebind: bool,
) -> u64 {
    ffi::iocp_binding_step(
        known_found,
        known_same_port,
        known_in_flight,
        create_ok,
        create_err_invalid_param,
        can_rebind,
    )
}

pub(crate) fn iocp_afd_interest(is_read: bool) -> u64 {
    ffi::iocp_afd_interest(is_read)
}

pub(crate) fn iocp_socket_poll_action(
    status_negative: bool,
    status_cancelled: bool,
    number_of_handles: u64,
    events: u64,
) -> u64 {
    ffi::iocp_socket_poll_action(status_negative, status_cancelled, number_of_handles, events)
}

pub(crate) fn iocp_socket_would_block_action(cancelling: bool) -> u64 {
    ffi::iocp_socket_would_block_action(cancelling)
}

pub(crate) fn iocp_submit_precheck(
    entries_len: u64,
    capacity: u64,
    buffer_len: u64,
    next_id: u64,
) -> u64 {
    ffi::iocp_submit_precheck(entries_len, capacity, buffer_len, next_id)
}

pub(crate) fn iocp_submit_handle_route(sync: bool, is_disk: bool, can_offload: bool) -> u64 {
    ffi::iocp_submit_handle_route(sync, is_disk, can_offload)
}

pub(crate) fn iocp_cancel_io_ex_result(ok: bool, err_not_found: bool) -> u64 {
    ffi::iocp_cancel_io_ex_result(ok, err_not_found)
}

pub(crate) fn iocp_start_is_pending(ok: bool, code: u64) -> bool {
    ffi::iocp_start_is_pending(ok, code)
}

pub(crate) fn iocp_finish_action(ok: bool, is_read: bool, bytes: u64, buffer_len: u64) -> u64 {
    ffi::iocp_finish_action(ok, is_read, bytes, buffer_len)
}

pub(crate) fn iocp_cancel_state_action(state: u64) -> u64 {
    ffi::iocp_cancel_state_action(state)
}

pub(crate) fn iocp_cancel_offload_action(current_is_request: bool) -> u64 {
    ffi::iocp_cancel_offload_action(current_is_request)
}

pub(crate) fn iocp_poll_after_batch(had_error: bool, completed_empty: bool, wait: bool) -> u64 {
    ffi::iocp_poll_after_batch(had_error, completed_empty, wait)
}
