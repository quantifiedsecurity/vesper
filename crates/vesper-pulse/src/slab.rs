//! Slot storage shared by the Vesper-backed queues: the Rust side keeps the
//! values, Vesper holds their slot numbers.

/// Slot storage with stable numbers: a freed slot is reused.
pub(crate) struct Slab<T> {
    slots: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T> Slab<T> {
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
    pub fn insert(&mut self, value: T) -> u64 {
        match self.free.pop() {
            Some(slot) => {
                self.slots[slot] = Some(value);
                slot as u64
            }
            None => {
                self.slots.push(Some(value));
                (self.slots.len() - 1) as u64
            }
        }
    }
    pub fn remove(&mut self, slot: u64) -> T {
        let value = self.slots[slot as usize]
            .take()
            .expect("the scheduler port names a live slot");
        self.free.push(slot as usize);
        value
    }
    pub fn live_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(Option::as_mut)
    }
}
