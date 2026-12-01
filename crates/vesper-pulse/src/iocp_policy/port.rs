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
