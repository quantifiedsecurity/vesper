//! The queue order in Vesper (`vesper/src/pool_queue.ves`): Vesper holds the
//! slot numbers in order, a slab holds the values.
use crate::port::pool_queue as port;
use crate::slab::Slab;

pub struct Fifo<T> {
    order: port::IdQueue,
    values: Slab<T>,
}

// SAFETY: `order` owns its heap words exclusively (nothing else points into
// them) and the Vesper object code is thread-safe (malloc and an atomic
// allocation counter, no thread-local state). Each `Fifo` is used only under
// its queue's lock, so no two threads are ever inside one handle at once; the
// values in the slab move between threads exactly as `T: Send` allows.
#[allow(unsafe_code)]
unsafe impl<T: Send> Send for Fifo<T> {}

impl<T> super::Order<T> for Fifo<T> {
    fn new() -> Self {
        Self {
            order: port::id_queue_new(),
            values: Slab::new(),
        }
    }
    fn push_back(&mut self, value: T) {
        let slot = self.values.insert(value);
        port::id_queue_push(&mut self.order, slot);
    }
    fn pop_front(&mut self) -> Option<T> {
        let slot = port::id_queue_pop(&mut self.order)?;
        Some(self.values.remove(slot))
    }
    fn len(&self) -> usize {
        port::id_queue_len(&self.order) as usize
    }
}
