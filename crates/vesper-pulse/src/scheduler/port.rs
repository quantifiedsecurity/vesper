//! The scheduler's queues in Vesper (`vesper/src/scheduler.ves`), behind the
//! same API. Vesper owns the order and the counts; continuations, events and
//! result payloads stay in Rust slabs, and Vesper holds their slot numbers.
use super::{Event, IoEvent};
use crate::port::scheduler as port;
use std::collections::VecDeque;

/// Slot storage with stable numbers: a freed slot is reused.
struct Slab<T> {
    slots: Vec<Option<T>>,
    free: Vec<usize>,
}

impl<T> Slab<T> {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
    fn insert(&mut self, value: T) -> u64 {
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
    fn remove(&mut self, slot: u64) -> T {
        let value = self.slots[slot as usize]
            .take()
            .expect("the scheduler port names a live slot");
        self.free.push(slot as usize);
        value
    }
    fn live_mut(&mut self) -> impl Iterator<Item = &mut T> {
        self.slots.iter_mut().filter_map(Option::as_mut)
    }
}

/// Boxed, so a `Scheduler` (and the `JoinError` that returns one) stays as
/// small as with the Rust queues.
pub struct Queues<C>(Box<Inner<C>>);

pub struct Inner<C> {
    state: port::SchedulerState,
    ready: Slab<(C, Event)>,
    completed: Slab<Vec<u8>>,
    failures: Slab<String>,
}

fn failure_slot(slot: u64) -> u32 {
    u32::try_from(slot).expect("failure slots fit the port's u32 code")
}

impl<C> Inner<C> {
    fn new() -> Self {
        Self {
            state: port::scheduler_new(),
            ready: Slab::new(),
            completed: Slab::new(),
            failures: Slab::new(),
        }
    }
    pub fn spawn(&mut self, continuation: C) {
        let slot = self.ready.insert((continuation, Event::Start));
        port::scheduler_spawn(&mut self.state, slot);
    }
    pub fn yielded(&mut self, continuation: C) {
        let slot = self.ready.insert((continuation, Event::Yield));
        port::scheduler_apply_step(&mut self.state, port::StepKind::Yield(slot));
    }
    pub fn io(&mut self, continuation: C, event: IoEvent) {
        let (ok, bytes, errno) = match &event.result {
            Ok(bytes) => (true, *bytes as u64, 0),
            Err(error) => (false, 0, error.raw_os_error().unwrap_or(0) as u32),
        };
        let slot = self.ready.insert((continuation, Event::Io(event)));
        port::scheduler_enqueue_io(&mut self.state, slot, ok, bytes, errno);
    }
    pub fn pop_ready(&mut self) -> Option<(C, Event)> {
        let entry = port::scheduler_pop_ready(&mut self.state)?;
        let (continuation, event) = self.ready.remove(entry.fiber_id);
        debug_assert!(
            matches!(
                (&entry.event, &event),
                (port::FiberEvent::Start, Event::Start)
                    | (port::FiberEvent::Yield, Event::Yield)
                    | (port::FiberEvent::IoOk(_), Event::Io(_))
                    | (port::FiberEvent::IoErr(_), Event::Io(_))
                    | (port::FiberEvent::Cancelled, Event::Cancelled(_))
            ),
            "the Vesper entry and the Rust event disagree"
        );
        Some((continuation, event))
    }
    pub fn ready_is_empty(&self) -> bool {
        port::scheduler_ready_count(&self.state) == 0
    }
    /// Wrap every queued event, once, so its owned data reaches cleanup.
    pub fn cancel_ready(&mut self) {
        port::scheduler_cancel_all(&mut self.state);
        for (_, event) in self.ready.live_mut() {
            if !matches!(event, Event::Cancelled(_)) {
                let owned = std::mem::replace(event, Event::Yield);
                *event = Event::Cancelled(Box::new(owned));
            }
        }
    }
    pub fn push_completed(&mut self, value: Vec<u8>) {
        let slot = self.completed.insert(value);
        port::scheduler_apply_step(&mut self.state, port::StepKind::Complete(slot));
    }
    pub fn take_completed(&mut self) -> Option<Vec<u8>> {
        let slot = port::scheduler_take_completed(&mut self.state)?;
        Some(self.completed.remove(slot))
    }
    pub fn push_failure(&mut self, error: String) {
        let slot = self.failures.insert(error);
        port::scheduler_apply_step(&mut self.state, port::StepKind::Failed(failure_slot(slot)));
    }
    pub fn take_failure(&mut self) -> Option<String> {
        let slot = port::scheduler_take_failure(&mut self.state)?;
        Some(self.failures.remove(u64::from(slot)))
    }
    #[allow(clippy::type_complexity)]
    pub fn into_parts(mut self) -> (VecDeque<(C, Event)>, VecDeque<Vec<u8>>, VecDeque<String>) {
        let mut ready = VecDeque::new();
        while let Some(entry) = self.pop_ready() {
            ready.push_back(entry);
        }
        let mut completed = VecDeque::new();
        while let Some(value) = self.take_completed() {
            completed.push_back(value);
        }
        let mut failures = VecDeque::new();
        while let Some(error) = self.take_failure() {
            failures.push_back(error);
        }
        (ready, completed, failures)
    }
}

impl<C> Queues<C> {
    pub fn new() -> Self {
        Self(Box::new(Inner::new()))
    }
    #[allow(clippy::type_complexity)]
    pub fn into_parts(self) -> (VecDeque<(C, Event)>, VecDeque<Vec<u8>>, VecDeque<String>) {
        (*self.0).into_parts()
    }
}

impl<C> std::ops::Deref for Queues<C> {
    type Target = Inner<C>;
    fn deref(&self) -> &Inner<C> {
        &self.0
    }
}

impl<C> std::ops::DerefMut for Queues<C> {
    fn deref_mut(&mut self) -> &mut Inner<C> {
        &mut self.0
    }
}
