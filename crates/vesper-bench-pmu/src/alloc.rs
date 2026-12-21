//! Counting global allocator for zero-allocation evidence (§41.1 item 4).
//!
//! [`CountingAllocator`] forwards every call to [`std::alloc::System`] and
//! counts allocations, reallocations, deallocations and requested bytes, both
//! process-wide (relaxed atomics) and for the calling thread (a const,
//! destructor-free thread local, which never allocates). A binary opts in
//! with `#[global_allocator] static A: CountingAllocator = CountingAllocator;`.
//! [`AllocationObserver`] reads the calling thread's counters around each
//! benchmark window, so concurrent threads (a test harness, a logger) do not
//! leak into the evidence; work the measured code hands to another thread is
//! not attributed to it either, and the report says so. A process that has
//! not installed the allocator gets [`UnavailableReason::AllocatorNotInstalled`]
//! from a probe allocation instead of a fabricated zero.
#![allow(unsafe_code)]
use crate::{Unavailable, UnavailableReason};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    cell::Cell,
    marker::PhantomData,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};
use vesper_bench::{Invocation, WindowCompletion, WindowObserver};

static ALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static REALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static DEALLOCATIONS: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);
// Slots of this thread's counters in `THREAD`.
const ALLOCATIONS_SLOT: usize = 0;
const REALLOCATIONS_SLOT: usize = 1;
const DEALLOCATIONS_SLOT: usize = 2;
const BYTES_SLOT: usize = 3;
const THREAD_SLOTS: usize = 4;
/// Any byte: the probe only needs one real heap allocation.
const PROBE_VALUE: u8 = 0x5a;
thread_local! {
    static THREAD: Cell<[u64; THREAD_SLOTS]> = const { Cell::new([0; THREAD_SLOTS]) };
}
fn bump(slot: usize, by: u64) {
    // try_with: never panic inside the allocator, even during thread exit.
    let _ = THREAD.try_with(|t| {
        let mut v = t.get();
        v[slot] = v[slot].wrapping_add(by);
        t.set(v);
    });
}

/// `System` plus process-wide counters.
pub struct CountingAllocator;

// SAFETY: every method forwards its arguments unchanged to `System`, which
// upholds the GlobalAlloc contract; the counters are lock-free atomics and
// never allocate.
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        bump(ALLOCATIONS_SLOT, 1);
        bump(BYTES_SLOT, layout.size() as u64);
        // SAFETY: caller's contract is forwarded.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        ALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(layout.size() as u64, Ordering::Relaxed);
        bump(ALLOCATIONS_SLOT, 1);
        bump(BYTES_SLOT, layout.size() as u64);
        // SAFETY: caller's contract is forwarded.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        DEALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        bump(DEALLOCATIONS_SLOT, 1);
        // SAFETY: caller's contract is forwarded.
        unsafe { System.dealloc(ptr, layout) }
    }
    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        REALLOCATIONS.fetch_add(1, Ordering::Relaxed);
        BYTES.fetch_add(new_size as u64, Ordering::Relaxed);
        bump(REALLOCATIONS_SLOT, 1);
        bump(BYTES_SLOT, new_size as u64);
        // SAFETY: caller's contract is forwarded.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Cumulative process-wide counts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AllocationCounts {
    pub allocations: u64,
    pub reallocations: u64,
    pub deallocations: u64,
    pub bytes: u64,
}
impl AllocationCounts {
    /// Counts of the calling thread only.
    pub fn thread_now() -> Self {
        let slots = THREAD.try_with(Cell::get).unwrap_or([0; THREAD_SLOTS]);
        Self {
            allocations: slots[ALLOCATIONS_SLOT],
            reallocations: slots[REALLOCATIONS_SLOT],
            deallocations: slots[DEALLOCATIONS_SLOT],
            bytes: slots[BYTES_SLOT],
        }
    }
    /// Process-wide counts.
    pub fn now() -> Self {
        Self {
            allocations: ALLOCATIONS.load(Ordering::Relaxed),
            reallocations: REALLOCATIONS.load(Ordering::Relaxed),
            deallocations: DEALLOCATIONS.load(Ordering::Relaxed),
            bytes: BYTES.load(Ordering::Relaxed),
        }
    }
    /// Rust reference for [`Self::since`].
    #[cfg(any(not(vesper_port), test))]
    fn since_rust(self, earlier: Self) -> Result<Self, Unavailable> {
        let sub = |a: u64, b: u64| {
            a.checked_sub(b).ok_or(Unavailable::new(
                UnavailableReason::CounterRegression,
                "allocation counters",
            ))
        };
        Ok(Self {
            allocations: sub(self.allocations, earlier.allocations)?,
            reallocations: sub(self.reallocations, earlier.reallocations)?,
            deallocations: sub(self.deallocations, earlier.deallocations)?,
            bytes: sub(self.bytes, earlier.bytes)?,
        })
    }
    /// Counts accumulated since `earlier`; counters only grow (wrapping
    /// after 2^64 events is reported as a regression, not a small delta).
    pub fn since(self, earlier: Self) -> Result<Self, Unavailable> {
        #[cfg(vesper_port)]
        {
            let delta = crate::binding::pmu_alloc_delta(
                earlier.allocations,
                earlier.reallocations,
                earlier.deallocations,
                earlier.bytes,
                self.allocations,
                self.reallocations,
                self.deallocations,
                self.bytes,
            );
            if delta.status.get() != WINDOW_OK {
                return Err(Unavailable::new(
                    UnavailableReason::CounterRegression,
                    "allocation counters",
                ));
            }
            Ok(Self {
                allocations: delta.allocations,
                reallocations: delta.reallocations,
                deallocations: delta.deallocations,
                bytes: delta.bytes,
            })
        }
        #[cfg(not(vesper_port))]
        {
            self.since_rust(earlier)
        }
    }
    /// Rust reference for [`Self::is_zero_allocation`].
    #[cfg(any(not(vesper_port), test))]
    fn is_zero_allocation_rust(&self) -> bool {
        self.allocations == 0 && self.reallocations == 0
    }
    /// No allocation or reallocation (deallocations of earlier blocks are
    /// reported but do not make a window allocate).
    pub fn is_zero_allocation(&self) -> bool {
        #[cfg(vesper_port)]
        {
            crate::binding::pmu_alloc_is_zero(self.allocations, self.reallocations)
        }
        #[cfg(not(vesper_port))]
        {
            self.is_zero_allocation_rust()
        }
    }
}

/// Whether [`CountingAllocator`] is this process's global allocator, by a
/// real probe allocation.
pub fn counting_allocator_installed() -> bool {
    let before = AllocationCounts::thread_now().allocations;
    let probe = std::hint::black_box(Box::new(std::hint::black_box(PROBE_VALUE)));
    let after = AllocationCounts::thread_now().allocations;
    drop(probe);
    after > before
}

/// Allocation counts for one benchmark window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AllocationDelta {
    pub counts: AllocationCounts,
}

/// Reads the calling thread's counters around each window. Not Send/Sync, like the PMU providers.
pub struct AllocationObserver {
    active: bool,
    _thread_bound: PhantomData<Rc<()>>,
}
/// Counts at the start of one window.
pub struct AllocationToken {
    start: AllocationCounts,
    _thread_bound: PhantomData<Rc<()>>,
}
#[cfg(vesper_port)]
const WINDOW_OK: u32 = 0;

impl AllocationObserver {
    pub fn open() -> Result<Self, Unavailable> {
        if !counting_allocator_installed() {
            return Err(Unavailable::new(
                UnavailableReason::AllocatorNotInstalled,
                "counting global allocator",
            ));
        }
        Ok(Self {
            active: false,
            _thread_bound: PhantomData,
        })
    }
    #[cfg(any(not(vesper_port), test))]
    fn check_before_rust(active: bool) -> Result<(), Unavailable> {
        if active {
            return Err(Unavailable::new(
                UnavailableReason::InvalidState,
                "allocation before_window",
            ));
        }
        Ok(())
    }
    #[cfg(any(not(vesper_port), test))]
    fn check_after_rust(active: bool) -> Result<(), Unavailable> {
        if !active {
            return Err(Unavailable::new(
                UnavailableReason::ForeignOrStaleToken,
                "allocation after_window",
            ));
        }
        Ok(())
    }
}
impl WindowObserver for AllocationObserver {
    type Token = AllocationToken;
    type Observation = AllocationDelta;
    type Error = Unavailable;
    fn before_window(&mut self, _: Invocation, _: usize) -> Result<AllocationToken, Unavailable> {
        #[cfg(vesper_port)]
        {
            if crate::binding::pmu_alloc_begin(self.active) != WINDOW_OK {
                return Err(Unavailable::new(
                    UnavailableReason::InvalidState,
                    "allocation before_window",
                ));
            }
        }
        #[cfg(not(vesper_port))]
        Self::check_before_rust(self.active)?;
        self.active = true;
        Ok(AllocationToken {
            start: AllocationCounts::thread_now(),
            _thread_bound: PhantomData,
        })
    }
    fn after_window(
        &mut self,
        token: AllocationToken,
        _: WindowCompletion,
    ) -> Result<AllocationDelta, Unavailable> {
        let end = AllocationCounts::thread_now();
        #[cfg(vesper_port)]
        {
            if crate::binding::pmu_alloc_end(self.active) != WINDOW_OK {
                return Err(Unavailable::new(
                    UnavailableReason::ForeignOrStaleToken,
                    "allocation after_window",
                ));
            }
        }
        #[cfg(not(vesper_port))]
        Self::check_after_rust(self.active)?;
        self.active = false;
        Ok(AllocationDelta {
            counts: end.since(token.start)?,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn without_the_allocator_installed_evidence_is_unavailable_not_zero() {
        // Unit tests run with the default global allocator.
        assert!(!counting_allocator_installed());
        assert_eq!(
            AllocationObserver::open().err().map(|e| e.reason),
            Some(UnavailableReason::AllocatorNotInstalled)
        );
        let a = AllocationCounts {
            allocations: 1,
            ..AllocationCounts::default()
        };
        assert!(AllocationCounts::default().since(a).is_err());
        assert!(
            !a.since(AllocationCounts::default())
                .unwrap()
                .is_zero_allocation()
        );
    }

    #[test]
    fn allocation_delta_and_zero_match_reference() {
        let base = AllocationCounts {
            allocations: 10,
            reallocations: 5,
            deallocations: 7,
            bytes: 1024,
        };
        let cases = [
            base,
            AllocationCounts {
                allocations: 10,
                reallocations: 5,
                deallocations: 12,
                bytes: 1024,
            },
            AllocationCounts {
                allocations: 15,
                reallocations: 8,
                deallocations: 11,
                bytes: 2048,
            },
            AllocationCounts {
                allocations: u64::MAX,
                reallocations: u64::MAX,
                deallocations: u64::MAX,
                bytes: u64::MAX,
            },
            // Individual u64 regressions.
            AllocationCounts {
                allocations: 9,
                ..base
            },
            AllocationCounts {
                reallocations: 4,
                ..base
            },
            AllocationCounts {
                deallocations: 6,
                ..base
            },
            AllocationCounts {
                bytes: 1023,
                ..base
            },
            AllocationCounts::default(),
        ];
        for earlier in cases {
            for later in cases {
                assert_eq!(
                    later.since(earlier),
                    later.since_rust(earlier),
                    "since({later:?}, {earlier:?})"
                );
            }
            assert_eq!(
                earlier.is_zero_allocation(),
                earlier.is_zero_allocation_rust(),
                "is_zero_allocation({earlier:?})"
            );
        }
        // Explicitly cover wrap-like regression from u64::MAX to 0.
        let max_counts = AllocationCounts {
            allocations: u64::MAX,
            reallocations: u64::MAX,
            deallocations: u64::MAX,
            bytes: u64::MAX,
        };
        assert_eq!(
            AllocationCounts::default().since(max_counts),
            Err(Unavailable::new(
                UnavailableReason::CounterRegression,
                "allocation counters"
            ))
        );
        // Deallocations alone remain zero-allocation.
        let free_only = AllocationCounts {
            deallocations: 3,
            ..AllocationCounts::default()
        };
        assert!(free_only.is_zero_allocation());
        assert_eq!(
            free_only.is_zero_allocation(),
            free_only.is_zero_allocation_rust()
        );
    }

    #[test]
    fn observer_window_transitions_match_reference() {
        for active in [false, true] {
            #[cfg(vesper_port)]
            {
                let expected_before = AllocationObserver::check_before_rust(active);
                assert_eq!(
                    crate::binding::pmu_alloc_begin(active) == WINDOW_OK,
                    expected_before.is_ok()
                );
                let expected_after = AllocationObserver::check_after_rust(active);
                assert_eq!(
                    crate::binding::pmu_alloc_end(active) == WINDOW_OK,
                    expected_after.is_ok()
                );
            }
            #[cfg(not(vesper_port))]
            {
                let _ = AllocationObserver::check_before_rust(active);
                let _ = AllocationObserver::check_after_rust(active);
            }
        }
        let mut observer = AllocationObserver {
            active: false,
            _thread_bound: PhantomData,
        };
        let inv = Invocation {
            arm: vesper_bench::Arm::Baseline,
            epoch: 0,
            window: 0,
            operation: 0,
            warmup: false,
            layout_offset_bytes: 0,
        };
        let done = WindowCompletion {
            invocation: inv,
            planned_operations: 1,
            attempted_operations: 1,
            successful_operations: 1,
            body: vesper_bench::BodyStatus::Completed,
            clock: vesper_bench::ClockStatus::Measured(1),
        };
        assert_eq!(
            observer
                .after_window(
                    AllocationToken {
                        start: AllocationCounts::default(),
                        _thread_bound: PhantomData,
                    },
                    done.clone(),
                )
                .err()
                .map(|e| e.reason),
            Some(UnavailableReason::ForeignOrStaleToken)
        );
        let token = observer.before_window(inv, 0).unwrap();
        assert_eq!(
            observer.before_window(inv, 0).err().map(|e| e.reason),
            Some(UnavailableReason::InvalidState)
        );
        assert!(observer.after_window(token, done.clone()).is_ok());
        assert_eq!(
            observer
                .after_window(
                    AllocationToken {
                        start: AllocationCounts::default(),
                        _thread_bound: PhantomData,
                    },
                    done,
                )
                .err()
                .map(|e| e.reason),
            Some(UnavailableReason::ForeignOrStaleToken)
        );
    }
}
