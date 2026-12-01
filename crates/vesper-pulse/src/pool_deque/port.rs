//! The worker queue in Vesper (`vesper/src/pool_deque.ves`): a bounded
//! lock-free ring of boxed fibers, with a mutex-guarded overflow behind it for
//! the rare push that finds the ring full. Order is first in, first out across
//! both: a push goes behind the overflow while it holds anything.
use crate::port::pool_deque as port;
use std::{
    collections::VecDeque,
    sync::{
        Arc, Mutex, MutexGuard,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
};

/// Slots in a worker's ring (a power of two).
pub const RING_CAPACITY: u64 = 1024;

struct Inner<T> {
    ring: port::Deque,
    overflow: Mutex<VecDeque<T>>,
    overflow_len: AtomicUsize,
}

pub struct Deque<T>(Arc<Inner<T>>);

impl<T> Clone for Deque<T> {
    fn clone(&self) -> Self {
        Self(self.0.clone())
    }
}

impl<T> Default for Deque<T> {
    fn default() -> Self {
        Self::new()
    }
}

/// A boxed value as the nonzero word a slot holds.
fn into_word<T>(value: T) -> u64 {
    Box::into_raw(Box::new(value)) as usize as u64
}

/// The value behind a word taken from a slot.
///
/// # Safety
/// `word` came from [`into_word`] for a `T` and is taken exactly once: the ring's
/// compare-and-swap hands each pushed word to one taker.
#[allow(unsafe_code)]
unsafe fn from_word<T>(word: u64) -> T {
    // SAFETY: forwarded from the caller.
    *unsafe { Box::from_raw(word as usize as *mut T) }
}

impl<T> Inner<T> {
    fn lock(&self) -> MutexGuard<'_, VecDeque<T>> {
        // A poisoned lock only means a fiber panicked while the pool held it;
        // every operation is one push or pop, so the queue is consistent.
        self.overflow.lock().unwrap_or_else(|e| e.into_inner())
    }
    fn take_ring(&self) -> Option<T> {
        let word = port::deque_take(&self.ring).expect("deque_take cannot fail");
        // SAFETY: a nonzero word taken from the ring was pushed by `push`
        // and is taken once.
        #[allow(unsafe_code)]
        (word != 0).then(|| unsafe { from_word(word) })
    }
}

impl<T> Deque<T> {
    pub fn new() -> Self {
        Self(Arc::new(Inner {
            ring: port::deque_new(RING_CAPACITY),
            overflow: Mutex::new(VecDeque::new()),
            overflow_len: AtomicUsize::new(0),
        }))
    }
    /// Push at the back. Owner only.
    pub fn push(&self, value: T) {
        let inner = &*self.0;
        if inner.overflow_len.load(SeqCst) == 0 {
            let word = into_word(value);
            let pushed = port::deque_push(&inner.ring, word).expect("deque_push cannot fail");
            if pushed {
                return;
            }
            // SAFETY: the ring refused the word, so nothing else holds it.
            #[allow(unsafe_code)]
            let value = unsafe { from_word(word) };
            self.push_overflow(value);
        } else {
            self.push_overflow(value);
        }
    }
    fn push_overflow(&self, value: T) {
        let mut q = self.0.lock();
        q.push_back(value);
        self.0.overflow_len.store(q.len(), SeqCst);
    }
    pub fn pop(&self) -> Option<T> {
        let inner = &*self.0;
        if let Some(v) = inner.take_ring() {
            return Some(v);
        }
        if inner.overflow_len.load(SeqCst) == 0 {
            return None;
        }
        let mut q = inner.lock();
        let v = q.pop_front();
        inner.overflow_len.store(q.len(), SeqCst);
        v
    }
    pub fn len(&self) -> usize {
        port::deque_len(&self.0.ring) as usize + self.0.overflow_len.load(SeqCst)
    }
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// Take up to `limit` fibers from the front: return the first and push the
    /// rest to the back of `dest`, which the caller owns.
    pub fn steal_batch_with_limit_and_pop(&self, dest: &Deque<T>, limit: usize) -> Option<T> {
        if Arc::ptr_eq(&self.0, &dest.0) {
            return self.pop();
        }
        let first = self.pop()?;
        for _ in 1..limit {
            match self.pop() {
                Some(v) => dest.push(v),
                None => break,
            }
        }
        Some(first)
    }
}

impl<T> Drop for Inner<T> {
    fn drop(&mut self) {
        while self.take_ring().is_some() {}
    }
}

// SAFETY: the ring's words own boxed `T` values that move between threads
// exactly as `T: Send` allows, and its slots are atomic cells.
#[allow(unsafe_code)]
unsafe impl<T: Send> Send for Inner<T> {}
// SAFETY: as for `Send`; every shared operation goes through atomics or the
// overflow mutex.
#[allow(unsafe_code)]
unsafe impl<T: Send> Sync for Inner<T> {}

/// A worker's LIFO slot in Vesper: one atomic cell holding a boxed value as a
/// nonzero word. `put` and `take` are single swaps.
pub struct LifoSlot<T> {
    slot: port::Slot,
    _value: std::marker::PhantomData<fn(T) -> T>,
}

impl<T> Default for LifoSlot<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> LifoSlot<T> {
    pub fn new() -> Self {
        Self {
            slot: port::slot_new(),
            _value: std::marker::PhantomData,
        }
    }
    /// The value behind a word the slot handed back.
    fn open(word: u64) -> Option<T> {
        // SAFETY: a nonzero word came from `into_word` in `put` and is handed
        // back by exactly one swap.
        #[allow(unsafe_code)]
        (word != 0).then(|| unsafe { from_word(word) })
    }
    /// Put `value` in the slot and return what it held.
    pub fn put(&self, value: T) -> Option<T> {
        Self::open(port::slot_put(&self.slot, into_word(value)))
    }
    /// Empty the slot and return what it held.
    pub fn take(&self) -> Option<T> {
        Self::open(port::slot_take(&self.slot))
    }
    pub fn is_full(&self) -> bool {
        port::slot_is_full(&self.slot)
    }
}

impl<T> Drop for LifoSlot<T> {
    fn drop(&mut self) {
        drop(self.take());
    }
}

// SAFETY: the slot owns at most one boxed `T`, moved between threads as
// `T: Send` allows, through an atomic cell.
#[allow(unsafe_code)]
unsafe impl<T: Send> Send for LifoSlot<T> {}
// SAFETY: as for `Send`; every shared operation is one atomic swap or load.
#[allow(unsafe_code)]
unsafe impl<T: Send> Sync for LifoSlot<T> {}
