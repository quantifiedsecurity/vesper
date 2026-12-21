//! Windows IOCP driver policy decisions: the Rust reference (also the
//! in-crate differential reference and what the compiler's seed copy runs),
//! or the Vesper port (`vesper/src-windows/iocp_policy.ves`) when `build.rs` sets
//! `cfg(vesper_port)`.

pub(crate) const BIND_KEEP: u64 = 0;
pub(crate) const BIND_ERR_OTHER_IN_FLIGHT: u64 = 1;
pub(crate) const BIND_ASSOCIATED: u64 = 2;
pub(crate) const BIND_ERR_ASSOCIATE: u64 = 3;
pub(crate) const BIND_ERR_FOREIGN_PORT: u64 = 4;
pub(crate) const BIND_REBIND: u64 = 5;
pub(crate) const BIND_ERR_CANNOT_REBIND: u64 = 6;
pub(crate) const BIND_ASSUME_OWNED: u64 = 7;

pub(crate) const SOCKET_POLL_STATUS_ERR: u64 = 0;
pub(crate) const SOCKET_POLL_CANCELLED: u64 = 1;
pub(crate) const SOCKET_POLL_LOCAL_CLOSE: u64 = 2;
pub(crate) const SOCKET_POLL_TRANSFER: u64 = 3;

pub(crate) const SOCKET_WOULD_BLOCK_CANCEL: u64 = 0;
pub(crate) const SOCKET_WOULD_BLOCK_REARM: u64 = 1;

pub(crate) const SUBMIT_OK: u64 = 0;
pub(crate) const SUBMIT_ERR_QUEUE_FULL: u64 = 1;
pub(crate) const SUBMIT_ERR_BUFFER_TOO_LARGE: u64 = 2;
pub(crate) const SUBMIT_ERR_IDS_EXHAUSTED: u64 = 3;

pub(crate) const ROUTE_SYNC_DISK: u64 = 0;
pub(crate) const ROUTE_OFFLOAD: u64 = 1;
pub(crate) const ROUTE_ERR_OFFLOAD_BUSY: u64 = 2;
pub(crate) const ROUTE_OVERLAPPED: u64 = 3;

pub(crate) const CANCEL_IO_OK: u64 = 0;
pub(crate) const CANCEL_IO_NOT_FOUND: u64 = 1;
pub(crate) const CANCEL_IO_ERR: u64 = 2;

pub(crate) const FINISH_ERR_INVALID_LEN: u64 = 0;
pub(crate) const FINISH_TRUNCATE: u64 = 1;
pub(crate) const FINISH_PASS: u64 = 2;

pub(crate) const STATE_KERNEL: u64 = 0;
pub(crate) const STATE_POSTED: u64 = 1;
pub(crate) const STATE_SOCKET: u64 = 2;
pub(crate) const STATE_OFFLOADED: u64 = 3;

pub(crate) const CANCEL_STATE_NONE: u64 = 0;
pub(crate) const CANCEL_STATE_OFFLOAD: u64 = 1;
pub(crate) const CANCEL_STATE_SOCKET: u64 = 2;
pub(crate) const CANCEL_STATE_KERNEL: u64 = 3;

pub(crate) const CANCEL_OFFLOAD_SYNC_IO: u64 = 0;
pub(crate) const CANCEL_OFFLOAD_MARK: u64 = 1;

pub(crate) const POLL_RETURN: u64 = 0;
pub(crate) const POLL_CONTINUE: u64 = 1;
pub(crate) const POLL_ERROR: u64 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct IocpResult {
    pub is_ok: bool,
    pub value: u64,
}

#[cfg_attr(vesper_port, allow(dead_code))]
mod reference;
#[cfg(all(windows, not(vesper_port)))]
pub(crate) use reference::{
    iocp_afd_interest, iocp_binding_step, iocp_can_offload, iocp_cancel_io_ex_result,
    iocp_cancel_offload_action, iocp_cancel_state_action, iocp_finish_action,
    iocp_poll_after_batch, iocp_poll_timeout_ms, iocp_result, iocp_socket_poll_action,
    iocp_socket_would_block_action, iocp_start_is_pending, iocp_submit_handle_route,
    iocp_submit_precheck,
};

#[cfg(vesper_port)]
mod port;
#[cfg(all(windows, vesper_port))]
pub(crate) use port::{
    iocp_afd_interest, iocp_binding_step, iocp_can_offload, iocp_cancel_io_ex_result,
    iocp_cancel_offload_action, iocp_cancel_state_action, iocp_finish_action,
    iocp_poll_after_batch, iocp_poll_timeout_ms, iocp_result, iocp_socket_poll_action,
    iocp_socket_would_block_action, iocp_start_is_pending, iocp_submit_handle_route,
    iocp_submit_precheck,
};

#[cfg(all(test, vesper_port))]
mod port_differential;
