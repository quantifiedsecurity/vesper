//! Allocation regression benchmark. Run with --nocapture to report timings.
//! The counter covers the detachment edge, independently of the test runner.
use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::task::Poll;
use std::time::Instant;
use vesper_fiber_abi::abi::exit;
use vesper_fiber_abi::escrow::{CACHE_LINE_BYTES, PulseWorkerShard, SharedWorker};

struct CountAlloc;

thread_local! {
    static ALLOCS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every request, including its original layout, is forwarded to System.
unsafe impl GlobalAlloc for CountAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCS.with(|n| n.set(n.get() + 1));
        // SAFETY: System has the same layout preconditions as this allocator.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: all allocations above come from System.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountAlloc = CountAlloc;

#[test]
fn shared_worker_claims_only_an_uncancelled_complete_batch() {
    const TICKETS: usize = 3;
    const POLLS_BEFORE_READY: usize = 3;
    const FIRST: u64 = u64::MAX;
    const EXITS: [u64; 5] = [
        exit::COMPLETE,
        exit::FAILED,
        exit::CANCELLED,
        exit::ABI_VIOLATION,
        u64::MAX,
    ];
    thread_local! {
        static CALLS: Cell<usize> = const { Cell::new(0) };
        static ARGUMENT: Cell<u64> = const { Cell::new(0) };
    }
    fn compensate(_: &mut [u8], argument: u64) -> Poll<()> {
        assert_eq!(argument, ARGUMENT.get());
        let calls = CALLS.get();
        CALLS.set(calls + 1);
        if calls == POLLS_BEFORE_READY {
            Poll::Ready(())
        } else {
            Poll::Pending
        }
    }

    let worker = SharedWorker::new(PulseWorkerShard::admit_batch(1, 1, 1, TICKETS).unwrap());
    let before = ALLOCS.get();
    assert!(
        worker
            .prepare_batch(TICKETS + 1, compensate, |_| panic!("oversize"))
            .is_none()
    );
    let mut previous = None;
    for status in EXITS {
        for cancelled in [true, false] {
            for count in (0..=TICKETS).rev() {
                for at_exit in 0..=count {
                    CALLS.set(0);
                    ARGUMENT.set(if count == 0 { 0 } else { FIRST });
                    let (lease, token) = worker.prepare_batch(count, compensate, |_| {}).unwrap();
                    if let Some(stale) = previous.replace(token.clone()) {
                        assert!(!stale.complete_at(0, 0));
                    }
                    assert!(!token.complete_at(usize::MAX, 0));
                    for index in (0..at_exit).rev() {
                        assert!(token.complete_at(index, FIRST - index as u64));
                        assert!(!token.complete_at(index, 0));
                    }
                    worker.finish(lease, status, cancelled);
                    if status == exit::COMPLETE && !cancelled && at_exit == count {
                        assert_eq!(worker.poll_one(), None);
                        assert_eq!(CALLS.get(), 0);
                        continue;
                    }
                    for index in (at_exit..count).rev() {
                        assert_eq!(worker.poll_one(), Some(Poll::Pending));
                        assert_eq!(CALLS.get(), 0);
                        assert!(token.complete_at(index, FIRST - index as u64));
                    }
                    for _ in 0..POLLS_BEFORE_READY {
                        assert_eq!(worker.poll_one(), Some(Poll::Pending));
                        assert_eq!(worker.pending(), 1);
                        assert!(
                            worker
                                .prepare_batch(0, compensate, |_| panic!("premature reuse"))
                                .is_none()
                        );
                    }
                    assert_eq!(worker.poll_one(), Some(Poll::Ready(())));
                    assert_eq!(worker.pending(), 0);
                    assert_eq!(worker.poll_one(), None);
                    assert_eq!(CALLS.get(), POLLS_BEFORE_READY + 1);
                }
            }
        }
    }
    assert_eq!(ALLOCS.get(), before);
}

#[test]
fn every_ticket_needs_a_distinct_terminal_completion() {
    const TICKETS: usize = 3;
    const ROUNDS: usize = 4096;
    assert!(PulseWorkerShard::admit_batch(1, 1, 1, 0).is_none());
    assert!(PulseWorkerShard::admit_batch(1, 2, 2, usize::MAX).is_none());
    let mut shard = PulseWorkerShard::admit_batch(1, 1, 1, TICKETS).unwrap();
    let mut previous = None;
    let before = ALLOCS.get();
    for i in 0..ROUNDS {
        let count = 1 + i % TICKETS;
        let (lease, token) = shard
            .acquire_batch(
                |_, result| {
                    assert_eq!(result, 42);
                    Poll::Ready(())
                },
                |_| count,
            )
            .unwrap();
        assert_eq!(token.operations(), count);
        assert!(!token.complete_at(count, 0));
        if count > 1 {
            assert!(!token.complete(0));
        }
        if let Some(stale) = previous.take() {
            assert!(!vesper_fiber_abi::escrow::ReapToken::complete_at(
                &stale, 0, 0
            ));
        }
        for index in (1..count).rev() {
            assert!(token.complete_at(index, 0));
            assert!(!token.complete_at(index, 0));
        }
        let lease = shard.claim(lease).err().unwrap();
        shard.detach(lease);
        assert_eq!(shard.poll_one(), Some(Poll::Pending));
        assert!(shard.acquire(|_, _| Poll::Ready(()), |_| {}).is_none());
        assert!(token.complete_at(0, 42));
        assert_eq!(shard.poll_one(), Some(Poll::Ready(())));
        previous = Some(token);
    }
    assert_eq!(ALLOCS.get(), before);
}

#[test]
fn storm_detaches_without_allocating_and_waits_for_terminal_completion() {
    const CELLS: usize = 256;
    const ROUNDS: usize = 256;
    const BYTES: usize = CACHE_LINE_BYTES + 1;
    const STRIDE: usize = BYTES.next_multiple_of(CACHE_LINE_BYTES);
    let mut shard = PulseWorkerShard::admit(BYTES, CELLS, BYTES * CELLS).unwrap();
    let mut leases = Vec::with_capacity(CELLS);
    let mut tokens = Vec::with_capacity(CELLS);
    let mut previous = Vec::with_capacity(CELLS);
    let mut elapsed = std::time::Duration::ZERO;
    for round in 0..ROUNDS {
        let mut addresses = Vec::with_capacity(CELLS);
        for index in 0..CELLS {
            let (lease, token) = shard
                .acquire(
                    |bytes, result| {
                        assert_eq!(u64::from(bytes[0]), result);
                        if bytes[1] == 0 {
                            bytes[1] = 1;
                            Poll::Pending
                        } else {
                            Poll::Ready(())
                        }
                    },
                    |bytes| {
                        addresses.push(bytes.as_ptr().addr());
                        bytes[0] = index as u8;
                        bytes[1] = 0;
                    },
                )
                .unwrap();
            leases.push(shard.claim(lease).err().unwrap());
            tokens.push(token);
        }
        addresses.sort_unstable();
        assert!(addresses.windows(2).all(|a| a[1] - a[0] == STRIDE));
        for stale in previous.drain(..) {
            assert!(!vesper_fiber_abi::escrow::ReapToken::complete(&stale, 0));
        }
        let start = Instant::now();
        let before = ALLOCS.get();
        while let Some(lease) = leases.pop() {
            shard.detach(lease);
        }
        assert_eq!(ALLOCS.get(), before);
        elapsed += start.elapsed();
        for _ in 0..CELLS {
            assert_eq!(shard.poll_one(), Some(Poll::Pending));
        }
        for index in 0..CELLS {
            let i = (index + round) % CELLS;
            assert!(tokens[i].complete(i as u64));
        }
        for _ in 0..CELLS {
            assert_eq!(shard.poll_one(), Some(Poll::Pending));
        }
        assert!(shard.acquire(|_, _| Poll::Ready(()), |_| {}).is_none());
        for _ in 0..CELLS {
            assert_eq!(shard.poll_one(), Some(Poll::Ready(())));
        }
        assert_eq!(shard.pending(), 0);
        std::mem::swap(&mut tokens, &mut previous);
    }
    eprintln!(
        "{} detachments in {elapsed:?}, zero allocations",
        CELLS * ROUNDS
    );
}
