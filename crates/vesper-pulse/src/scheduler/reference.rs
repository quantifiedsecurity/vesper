//! The scheduler's queues in Rust: the in-crate differential reference and
//! what the compiler's seed copy runs.
use super::{Event, IoEvent};
use std::collections::VecDeque;

/// Every queue transition moves the owned continuation and event.
pub struct Queues<C> {
    ready: VecDeque<(C, Event)>,
    completed: VecDeque<Vec<u8>>,
    failures: VecDeque<String>,
}

impl<C> Queues<C> {
    pub fn new() -> Self {
        Self {
            ready: VecDeque::new(),
            completed: VecDeque::new(),
            failures: VecDeque::new(),
        }
    }
    pub fn spawn(&mut self, continuation: C) {
        self.ready.push_back((continuation, Event::Start));
    }
    pub fn yielded(&mut self, continuation: C) {
        self.ready.push_back((continuation, Event::Yield));
    }
    pub fn io(&mut self, continuation: C, event: IoEvent) {
        self.ready.push_back((continuation, Event::Io(event)));
    }
    pub fn pop_ready(&mut self) -> Option<(C, Event)> {
        self.ready.pop_front()
    }
    pub fn ready_is_empty(&self) -> bool {
        self.ready.is_empty()
    }
    /// Wrap every queued event, once, so its owned data reaches cleanup.
    pub fn cancel_ready(&mut self) {
        for (_, event) in &mut self.ready {
            if !matches!(event, Event::Cancelled(_)) {
                let owned = std::mem::replace(event, Event::Yield);
                *event = Event::Cancelled(Box::new(owned));
            }
        }
    }
    pub fn push_completed(&mut self, value: Vec<u8>) {
        self.completed.push_back(value);
    }
    pub fn take_completed(&mut self) -> Option<Vec<u8>> {
        self.completed.pop_front()
    }
    pub fn push_failure(&mut self, error: String) {
        self.failures.push_back(error);
    }
    pub fn take_failure(&mut self) -> Option<String> {
        self.failures.pop_front()
    }
    #[allow(clippy::type_complexity)]
    pub fn into_parts(self) -> (VecDeque<(C, Event)>, VecDeque<Vec<u8>>, VecDeque<String>) {
        (self.ready, self.completed, self.failures)
    }
}
