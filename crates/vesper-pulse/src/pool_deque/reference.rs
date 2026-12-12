//! Lock-free queues for the compiler seed. The same FIFO order and batch
//! limits as the Vesper ring keep seeded executions reproducible.
use crossbeam_queue::{ArrayQueue, SegQueue};
use std::sync::Arc;

pub struct Deque<T>(Arc<SegQueue<T>>);

impl<T> Clone for Deque<T> {
    fn clone(&self) -> Self {
        Self(Arc::clone(&self.0))
    }
}

impl<T> Deque<T> {
    pub fn new() -> Self {
        Self(Arc::default())
    }
    pub fn push(&self, value: T) {
        self.0.push(value);
    }
    pub fn pop(&self) -> Option<T> {
        self.0.pop()
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn steal_batch_with_limit_and_pop(&self, dest: &Self, limit: usize) -> Option<T> {
        let first = self.pop()?;
        if !Arc::ptr_eq(&self.0, &dest.0) {
            for _ in 1..limit {
                let Some(next) = self.pop() else { break };
                dest.push(next);
            }
        }
        Some(first)
    }
}

pub struct LifoSlot<T>(ArrayQueue<T>);
impl<T> LifoSlot<T> {
    pub fn new() -> Self {
        Self(ArrayQueue::new(1))
    }
    pub fn put(&self, value: T) -> Option<T> {
        self.0.force_push(value)
    }
    pub fn take(&self) -> Option<T> {
        self.0.pop()
    }
    pub fn is_full(&self) -> bool {
        self.0.is_full()
    }
}
