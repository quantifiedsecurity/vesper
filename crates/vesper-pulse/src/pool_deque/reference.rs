//! The worker queue in Rust: the pool's mutex-guarded first-in first-out queue.
pub use crate::pool_queue::Queue as Deque;

use std::sync::{
    Mutex,
    atomic::{AtomicBool, Ordering::SeqCst},
};

/// A worker's LIFO slot in Rust: one value behind a mutex, with a flag so the
/// empty case does not lock.
pub struct LifoSlot<T> {
    value: Mutex<Option<T>>,
    full: AtomicBool,
}

impl<T> Default for LifoSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> LifoSlot<T> {
    pub fn new() -> Self {
        Self {
            value: Mutex::new(None),
            full: AtomicBool::new(false),
        }
    }
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<T>> {
        self.value.lock().unwrap_or_else(|e| e.into_inner())
    }
    /// Put `value` in the slot and return what it held.
    pub fn put(&self, value: T) -> Option<T> {
        let mut slot = self.lock();
        self.full.store(true, SeqCst);
        slot.replace(value)
    }
    /// Empty the slot and return what it held.
    pub fn take(&self) -> Option<T> {
        if !self.full.load(SeqCst) {
            return None;
        }
        let mut slot = self.lock();
        self.full.store(false, SeqCst);
        slot.take()
    }
    pub fn is_full(&self) -> bool {
        self.full.load(SeqCst)
    }
}
