//! The parker over futexes, with the system calls made from Vesper
//! (`vesper/src-linux/lib.ves`): the epoch is an atomic word Rust owns, and
//! Vesper is handed its address to sleep on and to wake.
use super::Park;
use crate::port::epoll as port;
use std::{
    sync::atomic::{AtomicU32, Ordering::SeqCst},
    time::Duration,
};

pub struct Parker {
    word: AtomicU32,
}

impl Parker {
    fn address(&self) -> u64 {
        &self.word as *const AtomicU32 as u64
    }
}

impl Park for Parker {
    fn new() -> Self {
        Self {
            word: AtomicU32::new(0),
        }
    }
    fn epoch(&self) -> u32 {
        self.word.load(SeqCst)
    }
    fn wait(&self, seen: u32, timeout: Duration) {
        let nanos = u64::try_from(timeout.as_nanos()).unwrap_or(u64::MAX);
        // The result (woken, changed, timed out, interrupted) all mean the
        // same to the caller: look again.
        let _ = port::pool_futex_wait(self.address(), seen, nanos);
    }
    fn wake_all(&self) {
        self.word.fetch_add(1, SeqCst);
        let _ = port::pool_futex_wake_all(self.address());
    }
}
