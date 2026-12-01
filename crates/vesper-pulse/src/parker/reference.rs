//! The parker in Rust: a Mutex-guarded epoch and a Condvar.
use super::Park;
use std::{
    sync::{Condvar, Mutex},
    time::Duration,
};

pub struct Parker {
    epoch: Mutex<u32>,
    sleepers: Condvar,
}

impl Parker {
    fn lock(&self) -> std::sync::MutexGuard<'_, u32> {
        // The epoch is a plain counter, so a poisoned lock is still valid.
        self.epoch.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl Park for Parker {
    fn new() -> Self {
        Self {
            epoch: Mutex::new(0),
            sleepers: Condvar::new(),
        }
    }
    fn epoch(&self) -> u32 {
        *self.lock()
    }
    fn wait(&self, seen: u32, timeout: Duration) {
        let guard = self.lock();
        if *guard != seen {
            return;
        }
        let _ = self.sleepers.wait_timeout(guard, timeout);
    }
    fn wake_all(&self) {
        let mut guard = self.lock();
        *guard = guard.wrapping_add(1);
        drop(guard);
        self.sleepers.notify_all();
    }
}
