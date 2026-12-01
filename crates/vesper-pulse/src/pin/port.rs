//! Pinning with the system calls made from Vesper
//! (`vesper/src-linux/lib.ves`): Vesper reads the allowed cores, chooses the
//! `i`th and pins the calling thread.
use crate::port::epoll as port;

/// What Vesper returns when the allowed set cannot be read or the pin fails.
const NO_CORE: u64 = u64::MAX;

pub(crate) fn pin_current_thread(i: usize) -> Option<usize> {
    let core = port::pool_pin_current_thread(i as u64);
    (core != NO_CORE).then_some(core as usize)
}
