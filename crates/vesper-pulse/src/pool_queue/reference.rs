//! The queue order in Rust.
use std::collections::VecDeque;

pub struct Fifo<T>(VecDeque<T>);

impl<T> super::Order<T> for Fifo<T> {
    fn new() -> Self {
        Self(VecDeque::new())
    }
    fn push_back(&mut self, value: T) {
        self.0.push_back(value);
    }
    fn pop_front(&mut self) -> Option<T> {
        self.0.pop_front()
    }
    fn len(&self) -> usize {
        self.0.len()
    }
}
