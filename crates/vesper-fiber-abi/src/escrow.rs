//! Chapter 6 split frame ABI. Only the worker owns the free list and
//! completion ring. The allocation made during admission never moves.
// lean/FiberLease.lean checks the pool of vesper/src/escrow.ves, not this one.
mod finish;
mod policy;

use std::{
    cell::{Cell, RefCell, UnsafeCell},
    collections::VecDeque,
    rc::Rc,
    task::Poll,
};

pub const CACHE_LINE_BYTES: usize = 64;
pub const LANDING_PAD_BYTES: usize = 2 * size_of::<u64>();

/// The two relocated instruction addresses in the suspension descriptor.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LandingPads {
    pub resume_ip: u64,
    pub reap_ip: u64,
}
const _: () = assert!(size_of::<LandingPads>() == LANDING_PAD_BYTES);

impl LandingPads {
    pub fn little_endian(self) -> [u8; LANDING_PAD_BYTES] {
        let mut pair = [0; LANDING_PAD_BYTES];
        let (resume, reap) = pair.split_at_mut(size_of::<u64>());
        resume.copy_from_slice(&self.resume_ip.to_le_bytes());
        reap.copy_from_slice(&self.reap_ip.to_le_bytes());
        pair
    }
}

#[repr(C, align(64))]
#[derive(Clone, Copy)]
struct Line([u8; CACHE_LINE_BYTES]);
const _: () = assert!(align_of::<Line>() == CACHE_LINE_BYTES);

// One contiguous shard-local allocation. A lease keeps the slab alive
// independently of its worker, even during a failed shutdown.
struct Slab(Box<[UnsafeCell<Line>]>);

/// A non-cloneable lease. Neither a normal return nor detachment copies
/// the payload. The queue owns the lease until the final completion.
#[repr(C, align(64))]
pub struct EscrowCell<T> {
    owner: Rc<Slab>,
    first_line: usize,
    bytes: usize,
    pub state: T,
}

impl<T> EscrowCell<T> {
    pub fn payload(&mut self) -> &mut [u8] {
        // SAFETY: admission allocates these disjoint, initialized ranges
        // once. No other cell can name this stride. No shared reference
        // to a Line is ever formed and the lease cannot be cloned.
        unsafe {
            let base = self.owner.0.as_ptr().add(self.first_line);
            std::slice::from_raw_parts_mut(UnsafeCell::raw_get(base).cast(), self.bytes)
        }
    }
}

/// One pointer and one step function. A pending step retains the entire
/// cell, including any device-owned ranges the worker may not yet read.
#[repr(C)]
struct ReapEntry<T> {
    cell: Box<EscrowCell<T>>,
    step: fn(&mut EscrowCell<T>) -> Poll<()>,
}
const _: () = assert!(size_of::<ReapEntry<()>>() == 2 * size_of::<usize>());

pub struct EscrowPool<T> {
    free: Vec<Box<EscrowCell<T>>>,
    reap_ring: VecDeque<ReapEntry<T>>,
    // The worker identity is allocated once, never cloned on unwind.
    owner: Rc<Slab>,
}

impl<T> EscrowPool<T> {
    /// Stage 4 admission. The byte limit covers the payload; cache-line
    /// padding is part of the slab stride, never part of a loan's range.
    pub fn admit(
        bytes: usize,
        fibers: usize,
        limit: usize,
        mut init: impl FnMut() -> T,
    ) -> Option<Self> {
        Self::try_admit(bytes, fibers, limit, || Some(init()))
    }

    fn try_admit(
        bytes: usize,
        fibers: usize,
        limit: usize,
        mut init: impl FnMut() -> Option<T>,
    ) -> Option<Self> {
        if bytes == 0 || fibers == 0 || bytes.checked_mul(fibers)? > limit {
            return None;
        }
        let stride = bytes.checked_next_multiple_of(CACHE_LINE_BYTES)?;
        let line_count = stride.checked_mul(fibers)? / CACHE_LINE_BYTES;
        let mut lines = Vec::new();
        lines.try_reserve_exact(line_count).ok()?;
        lines.resize_with(line_count, || UnsafeCell::new(Line([0; CACHE_LINE_BYTES])));
        let mut pool = Self {
            free: Vec::new(),
            reap_ring: VecDeque::new(),
            owner: Rc::new(Slab(lines.into_boxed_slice())),
        };
        pool.free.try_reserve_exact(fibers).ok()?;
        pool.reap_ring.try_reserve_exact(fibers).ok()?;
        for index in 0..fibers {
            let cell = Box::new(EscrowCell {
                owner: Rc::clone(&pool.owner),
                first_line: index * (stride / CACHE_LINE_BYTES),
                bytes,
                state: init()?,
            });
            pool.free.push(cell);
        }
        Some(pool)
    }

    pub fn acquire(&mut self) -> Option<Box<EscrowCell<T>>> {
        self.free.pop()
    }

    pub fn claim(&mut self, cell: Box<EscrowCell<T>>) {
        assert!(Rc::ptr_eq(&cell.owner, &self.owner));
        self.free.push(cell);
    }

    pub fn detach(&mut self, cell: Box<EscrowCell<T>>, step: fn(&mut EscrowCell<T>) -> Poll<()>) {
        assert!(Rc::ptr_eq(&cell.owner, &self.owner));
        self.reap_ring.push_back(ReapEntry { cell, step });
    }

    pub fn pending(&self) -> usize {
        self.reap_ring.len()
    }

    /// Deliver completion evidence or schedule the next operation. The
    /// worker can mutate the state, but cannot reclaim or access the payload.
    pub fn pending_state(&mut self) -> Option<&mut T> {
        self.reap_ring
            .front_mut()
            .map(|entry| &mut entry.cell.state)
    }

    /// One nonblocking worker tick. A pending cell goes to the tail so
    /// that a delayed CQE cannot block unrelated completions.
    pub fn poll_one(&mut self) -> Option<Poll<()>> {
        let mut entry = self.reap_ring.pop_front()?;
        let result = (entry.step)(&mut entry.cell);
        self.finish_poll(entry, result);
        Some(result)
    }

    fn finish_poll(&mut self, entry: ReapEntry<T>, result: Poll<()>) {
        assert!(Rc::ptr_eq(&entry.cell.owner, &self.owner));
        if result.is_ready() {
            self.free.push(entry.cell);
        } else {
            self.reap_ring.push_back(entry);
        }
    }
}

/// Completion handles are issued once per submission. A stale CQE must
/// never complete a second operation using the same slice of the slab.
struct CompletionSlot {
    generation: Cell<u64>,
    remaining: Cell<usize>,
    terminal: Box<[Cell<Option<u64>>]>,
}

#[derive(Clone)]
pub struct ReapToken {
    slot: Rc<CompletionSlot>,
    generation: u64,
    operations: usize,
    // Driver ownership outlives a worker lost during teardown. A stale
    // token can retain the allocation, but can never access the payload.
    _slab: Rc<Slab>,
}

impl ReapToken {
    /// Number of live tickets at this particular cut, in reaper order.
    pub fn operations(&self) -> usize {
        self.operations
    }

    /// The owning worker calls this only for a *terminal* device CQE.
    /// A cancellation request or an acknowledgement is insufficient.
    pub fn complete(&self, result: u64) -> bool {
        self.operations == 1 && self.complete_at(0, result)
    }

    /// Each ticket needs its own terminal CQE. An old, repeated or
    /// out-of-range index cannot advance the current generation's barrier.
    pub fn complete_at(&self, index: usize, result: u64) -> bool {
        let Some(terminal) = self.slot.terminal.get(index) else {
            return false;
        };
        let Some(remaining) = policy::remaining_after(
            self.slot.generation.get(),
            self.generation,
            index,
            self.operations,
            terminal.get().is_some(),
            self.slot.remaining.get(),
        ) else {
            return false;
        };
        terminal.set(Some(result));
        self.slot.remaining.set(remaining);
        true
    }
}

pub struct NativeLease(Box<EscrowCell<ReapStatus>>);
pub type ReapStep = fn(&mut [u8], u64) -> Poll<()>;

struct ReapStatus {
    slot: Rc<CompletionSlot>,
    step: ReapStep,
}

// Only an unsubmitted reservation may hand its payload to a preparation
// callback. The callback consumes that capability before issuing the token.
struct ReservedLease(Box<EscrowCell<ReapStatus>>);

impl ReservedLease {
    fn prepare(self, prepare: impl FnOnce(&mut [u8]) -> usize) -> (NativeLease, ReapToken) {
        let mut cell = self.0;
        let operations = prepare(cell.payload());
        let slot = Rc::clone(&cell.state.slot);
        assert!(
            operations <= slot.terminal.len(),
            "unadmitted escrow ticket count"
        );
        slot.remaining.set(operations);
        for terminal in &slot.terminal[..operations.max(1)] {
            terminal.set(None);
        }
        let token = ReapToken {
            generation: slot.generation.get(),
            slot,
            operations,
            _slab: Rc::clone(&cell.owner),
        };
        (NativeLease(cell), token)
    }
}

/// Only the worker can transfer a live lease to its ring. Device-owned
/// bytes are withheld from the generated reaper until the CQE arrives.
pub struct PulseWorkerShard {
    pool: EscrowPool<ReapStatus>,
    max_tickets: usize,
}

impl PulseWorkerShard {
    pub fn admit(bytes: usize, fibers: usize, limit: usize) -> Option<Self> {
        Self::admit_batch(bytes, fibers, limit, 1)
    }

    /// Reserve completion evidence for the widest suspension before
    /// starting the first fiber. No bitmap or queue grows on cancellation.
    pub fn admit_batch(
        bytes: usize,
        fibers: usize,
        limit: usize,
        max_tickets: usize,
    ) -> Option<Self> {
        if max_tickets == 0 {
            return None;
        }
        max_tickets
            .checked_mul(fibers)?
            .checked_mul(size_of::<Cell<Option<u64>>>())?;
        let pool = EscrowPool::try_admit(bytes, fibers, limit, || {
            let mut terminal = Vec::new();
            terminal.try_reserve_exact(max_tickets).ok()?;
            terminal.resize_with(max_tickets, Cell::default);
            Some(ReapStatus {
                slot: Rc::new(CompletionSlot {
                    generation: Cell::default(),
                    remaining: Cell::default(),
                    terminal: terminal.into_boxed_slice(),
                }),
                step: |_, _| unreachable!("free escrow cell"),
            })
        })?;
        Some(Self { pool, max_tickets })
    }

    pub fn acquire(
        &mut self,
        step: ReapStep,
        prepare: impl FnOnce(&mut [u8]),
    ) -> Option<(NativeLease, ReapToken)> {
        self.acquire_batch(step, |bytes| {
            prepare(bytes);
            1
        })
    }

    /// Preparation returns the number of outstanding operations. A
    /// normal exit may have claimed all of them already. On detachment
    /// the step sees the first ticket's result after the entire batch
    /// completes, independently of the order of arriving CQEs.
    pub fn acquire_batch(
        &mut self,
        step: ReapStep,
        prepare: impl FnOnce(&mut [u8]) -> usize,
    ) -> Option<(NativeLease, ReapToken)> {
        Some(self.reserve(step)?.prepare(prepare))
    }

    fn reserve(&mut self, step: ReapStep) -> Option<ReservedLease> {
        let mut cell = self.pool.acquire()?;
        let slot = &cell.state.slot;
        let Some(generation) = slot.generation.get().checked_add(1) else {
            self.pool.claim(cell);
            return None;
        };
        slot.generation.set(generation);
        cell.state.step = step;
        Some(ReservedLease(cell))
    }

    /// A normal claim consumes the matching completion evidence. On a
    /// premature claim the caller keeps the lease and can still detach it.
    pub fn claim(&mut self, lease: NativeLease) -> Result<(), NativeLease> {
        if !policy::can_claim(true, false, lease.0.state.slot.remaining.get()) {
            return Err(lease);
        }
        self.pool.claim(lease.0);
        Ok(())
    }

    pub fn detach(&mut self, lease: NativeLease) {
        self.pool.detach(lease.0, |cell| {
            let slot = &cell.state.slot;
            let Some(result) = policy::poll_argument(slot.remaining.get(), slot.terminal[0].get())
            else {
                return Poll::Pending;
            };
            (cell.state.step)(cell.payload(), result)
        });
    }

    pub fn pending(&self) -> usize {
        self.pool.pending()
    }

    pub fn poll_one(&mut self) -> Option<Poll<()>> {
        self.pool.poll_one()
    }
}

/// Worker-local handle shared by the seed and standalone scheduler adapters.
/// No mutable borrow crosses an application callback. Neither a reserved
/// cell nor a partially polled queue entry can escape to the adapter.
#[derive(Clone)]
pub struct SharedWorker(Rc<RefCell<PulseWorkerShard>>);

impl SharedWorker {
    pub fn new(shard: PulseWorkerShard) -> Self {
        Self(Rc::new(RefCell::new(shard)))
    }

    /// Reject oversize batches before calling `prepare` or reserving a cell.
    pub fn prepare_batch(
        &self,
        tickets: usize,
        step: ReapStep,
        prepare: impl FnOnce(&mut [u8]),
    ) -> Option<(NativeLease, ReapToken)> {
        let reserved = {
            let mut shard = self.0.borrow_mut();
            if tickets > shard.max_tickets {
                return None;
            }
            shard.reserve(step)?
        };
        Some(reserved.prepare(|payload| {
            prepare(payload);
            tickets
        }))
    }

    pub fn detach(&self, lease: NativeLease) {
        self.0.borrow_mut().detach(lease);
    }

    pub fn pending(&self) -> usize {
        self.0.borrow().pending()
    }

    pub fn poll_one(&self) -> Option<Poll<()>> {
        let mut entry = self.0.borrow_mut().pool.reap_ring.pop_front()?;
        let result = (entry.step)(&mut entry.cell);
        self.0.borrow_mut().pool.finish_poll(entry, result);
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quarantined_cell_cannot_be_reused_until_terminal_completion() {
        let mut pool = EscrowPool::admit(4096, 1, 4096, || false).unwrap();
        let mut cell = pool.acquire().unwrap();
        let p = cell.payload().as_ptr();
        assert!(p.addr().is_multiple_of(CACHE_LINE_BYTES));
        pool.detach(cell, |cell| {
            if std::mem::replace(&mut cell.state, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        });
        assert_eq!(pool.poll_one(), Some(Poll::Pending));
        assert!(pool.acquire().is_none());
        assert_eq!(pool.poll_one(), Some(Poll::Ready(())));
        let mut cell = pool.acquire().unwrap();
        assert_eq!(cell.payload().as_ptr(), p);
        pool.claim(cell);
        assert!(pool.acquire().is_some());
        assert!(pool.poll_one().is_none());
    }

    #[test]
    fn no_heap_fallback_when_admission_fails() {
        assert!(EscrowPool::admit(4096, 2, 8191, || ()).is_none());
        assert!(EscrowPool::admit(usize::MAX, 2, usize::MAX, || ()).is_none());
        assert!(EscrowPool::admit(0, 1, 0, || ()).is_none());
    }

    #[test]
    fn outstanding_driver_token_pins_the_slab_across_worker_loss() {
        let mut worker = PulseWorkerShard::admit(1, 1, 1).unwrap();
        let storage = Rc::downgrade(&worker.pool.owner);
        let (lease, token) = worker.acquire(|_, _| Poll::Ready(()), |_| {}).unwrap();
        worker.detach(lease);
        drop(worker);
        assert!(storage.upgrade().is_some());
        assert!(token.complete(0));
        drop(token);
        assert!(storage.upgrade().is_none());
    }

    #[test]
    fn normal_claim_needs_the_matching_generation_and_never_runs_compensation() {
        let mut worker = PulseWorkerShard::admit(1, 1, 1).unwrap();
        let (lease, token) = worker
            .acquire(|_, _| panic!("normal claim"), |_| {})
            .unwrap();
        let lease = worker.claim(lease).err().unwrap();
        assert!(token.complete(0));
        assert!(worker.claim(lease).is_ok());
        let (lease, next) = worker
            .acquire(|_, _| panic!("normal claim"), |_| {})
            .unwrap();
        assert!(!token.complete(0));
        assert!(next.complete(0));
        assert!(worker.claim(lease).is_ok());
        assert_eq!(worker.poll_one(), None);
    }
}
