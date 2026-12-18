//! Portable stale-completion guard for the Windows IOCP driver: which
//! completion key a packet for request `expected_id` must carry, and the
//! checks that reject a packet whose slot or key does not belong to it.
//! `lean/FiberLease.lean` decodes the items below directly from this file
//! (`Vesper.FiberLease.IocpGuard`), so keep their spelling.
//!
//! The functions are plain integer logic and build on every host, so the
//! tests run off Windows. The driver in `iocp.rs` does not call them yet.

pub(crate) const KEY_KERNEL: usize = 1;
/// A posted packet carries its request id shifted left by this much, so the
/// low bit is always clear and never equals `KEY_KERNEL`.
pub(crate) const KEY_POSTED_SHIFT: u32 = 1;
/// The largest request id whose posted key still fits in a `usize`.
pub(crate) const MAX_REQUEST_ID: u64 = (1u64 << 63) - 1;

pub(crate) fn posted_key(id: u64) -> usize {
    (id as usize) << KEY_POSTED_SHIFT
}

/// Whether a dequeued packet with completion `key` belongs to the live request
/// `expected_id`, whose slot records `slot_id`; `expects_kernel` says whether
/// the request still waits on the kernel (otherwise it waits on a post).
pub(crate) fn packet_matches(
    key: usize,
    expects_kernel: bool,
    expected_id: u64,
    slot_id: u64,
) -> bool {
    if slot_id != expected_id || expected_id > MAX_REQUEST_ID {
        return false;
    }
    if expects_kernel {
        key == KEY_KERNEL
    } else {
        key == posted_key(expected_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn posted_keys_never_collide_with_the_kernel_key() {
        for id in [0, 1, 2, 3, 1 << 20, MAX_REQUEST_ID] {
            assert_ne!(posted_key(id), KEY_KERNEL);
        }
    }

    #[test]
    fn posted_keys_are_injective_below_the_limit() {
        assert_ne!(posted_key(5), posted_key(6));
        assert_eq!(posted_key(7) >> KEY_POSTED_SHIFT, 7);
    }

    #[test]
    fn a_packet_must_match_slot_key_and_bound() {
        assert!(packet_matches(KEY_KERNEL, true, 9, 9));
        assert!(packet_matches(posted_key(9), false, 9, 9));
        assert!(!packet_matches(KEY_KERNEL, true, 9, 8));
        assert!(!packet_matches(posted_key(9), true, 9, 9));
        assert!(!packet_matches(KEY_KERNEL, false, 9, 9));
        assert!(!packet_matches(posted_key(8), false, 9, 9));
        assert!(!packet_matches(KEY_KERNEL, true, u64::MAX, u64::MAX));
    }
}
