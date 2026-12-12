//! The pool's pinned queue and the differential oracle for run queues.
//! The order lives in a [`Fifo`]: the Rust one (also the in-crate differential
//! reference and what the compiler's seed copy runs), or the Vesper port
//! (vesper/src/pool_queue.ves) when build.rs sets cfg(vesper_port).
//!
//! The differential tests share a locked queue as a FIFO oracle. Stealable
//! work in the pool itself uses the atomic ring and segmented overflow.
#[cfg_attr(vesper_port, allow(dead_code))]
mod reference;
#[cfg(not(vesper_port))]
pub(super) use reference::Fifo;
#[cfg(vesper_port)]
mod port;
#[cfg(vesper_port)]
pub(super) use port::Fifo;
#[cfg(all(test, vesper_port))]
mod port_differential;

/// The order a queue keeps; [`Fifo`] is the selected implementation, and the
/// differential benchmark builds queues over both.
pub trait Order<T> {
    fn new() -> Self;
    fn push_back(&mut self, value: T);
    fn pop_front(&mut self) -> Option<T>;
    fn len(&self) -> usize;
}

#[cfg(all(test, vesper_port))]
pub use differential::Queue;

#[cfg(all(test, vesper_port))]
mod differential {
    use super::{Fifo, Order};
    use std::sync::{Arc, Mutex, MutexGuard};
    pub struct Queue<T, F: Order<T> = Fifo<T>>(Arc<Mutex<F>>, std::marker::PhantomData<fn(T)>);

    impl<T, F: Order<T>> Clone for Queue<T, F> {
        fn clone(&self) -> Self {
            Self(self.0.clone(), std::marker::PhantomData)
        }
    }

    impl<T, F: Order<T>> Default for Queue<T, F> {
        fn default() -> Self {
            Self::new()
        }
    }

    impl<T, F: Order<T>> Queue<T, F> {
        pub fn new() -> Self {
            Self(Arc::new(Mutex::new(F::new())), std::marker::PhantomData)
        }
        fn lock(&self) -> MutexGuard<'_, F> {
            // A poisoned lock only means a fiber panicked while the pool held
            // it; every operation is one push or pop, so the queue is consistent.
            self.0.lock().unwrap_or_else(|e| e.into_inner())
        }
        pub fn push(&self, value: T) {
            self.lock().push_back(value);
        }
        pub fn pop(&self) -> Option<T> {
            self.lock().pop_front()
        }
        pub fn len(&self) -> usize {
            self.lock().len()
        }
        pub fn is_empty(&self) -> bool {
            self.len() == 0
        }
        /// Take up to `limit` fibers from the front: return the first and move
        /// the rest to the back of `dest`. Never holds both locks, so two
        /// workers stealing from each other cannot deadlock.
        pub fn steal_batch_with_limit_and_pop(
            &self,
            dest: &Queue<T, F>,
            limit: usize,
        ) -> Option<T> {
            if Arc::ptr_eq(&self.0, &dest.0) {
                return self.pop();
            }
            let mut taken = {
                let mut q = self.lock();
                let mut taken = Vec::with_capacity(limit.min(q.len()));
                while taken.len() < limit {
                    match q.pop_front() {
                        Some(v) => taken.push(v),
                        None => break,
                    }
                }
                taken
            }
            .into_iter();
            let first = taken.next()?;
            let mut d = dest.lock();
            for v in taken {
                d.push_back(v);
            }
            Some(first)
        }
    }
}
