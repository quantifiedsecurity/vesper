//! A bounded slab of reusable default-size, guarded mappings per worker.
//! The lease belongs to the fiber, including while the driver owns it.
use crate::stack::{DEFAULT_STACK_SIZE, FiberStack};
use std::{cell::RefCell, io, ops::Deref};

const MAX_IDLE_STACKS: usize = 4;

thread_local! {
    static IDLE: RefCell<Vec<FiberStack>> = const { RefCell::new(Vec::new()) };
}

pub(super) struct Lease(Option<FiberStack>);

/// Keep the reservation continuously owned when a fixed stack fits at
/// the start of an idle mapping. Releasing it first lets another worker
/// claim the address before the fixed reservation is installed.
#[cfg(unix)]
pub(crate) fn take_covering(start: usize, len: usize) -> Option<FiberStack> {
    IDLE.try_with(|idle| {
        let mut idle = idle.borrow_mut();
        let index = idle.iter().position(|stack| {
            stack.reservation_base() == start && stack.reservation_len() >= len
        })?;
        Some(idle.swap_remove(index))
    })
    .ok()
    .flatten()
}

/// A floating stack can land in a hole left by a checkpoint. Never let an
/// idle mapping block a fixed-address restore. Live leases (including all
/// parked and kernel-owned fibers) are absent from this list.
pub(crate) fn release_overlapping(start: usize, end: usize) {
    let _ = IDLE.try_with(|idle| {
        idle.borrow_mut()
            .retain(|stack| stack.reservation_base() >= end || stack.top() <= start);
    });
}

impl Lease {
    pub(super) fn new(size: usize, fixed: Option<usize>) -> io::Result<Self> {
        if let Some(base) = fixed {
            return FiberStack::with_fixed_base(base, size).map(|s| Self(Some(s)));
        }
        if size == DEFAULT_STACK_SIZE
            && let Ok(Some(stack)) = IDLE.try_with(|idle| idle.borrow_mut().pop())
        {
            return Ok(Self(Some(stack)));
        }
        FiberStack::new(size).map(|s| Self(Some(s)))
    }
}

impl Deref for Lease {
    type Target = FiberStack;
    fn deref(&self) -> &FiberStack {
        self.0.as_ref().expect("active lease")
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let Some(stack) = self.0.take() else { return };
        if stack.context_slot().is_some() || stack.len() != DEFAULT_STACK_SIZE {
            return;
        }
        // During TLS destruction the cache can be gone. Dropping the
        // mapping directly is also correct in that case.
        let _ = IDLE.try_with(|idle| {
            let mut idle = idle.borrow_mut();
            if idle.len() == MAX_IDLE_STACKS {
                return;
            }
            // SAFETY: exclusive ownership after the last possible resume.
            // Only touch the usable range, preserving the guard and reserve.
            #[cfg(target_os = "linux")]
            if unsafe { libc::madvise(stack.base() as *mut _, stack.len(), libc::MADV_DONTNEED) }
                != 0
            {
                return;
            }
            #[cfg(not(target_os = "linux"))]
            unsafe {
                (stack.base() as *mut u8).write_bytes(0, stack.len())
            };
            idle.push(stack);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fixed_reservation_can_displace_only_idle_stacks() {
        let held = Lease::new(DEFAULT_STACK_SIZE, None).unwrap();
        let idle = Lease::new(DEFAULT_STACK_SIZE, None).unwrap();
        let start = idle.reservation_base();
        drop(idle);
        let smaller = DEFAULT_STACK_SIZE / 2;
        let restored = FiberStack::with_fixed_base(start, smaller).unwrap();
        assert_eq!(restored.reservation_base(), start);
        assert_eq!(restored.len(), smaller);
        assert_eq!(restored.context_slot().unwrap() as usize, start);
        assert_eq!(
            restored.base(),
            start + FiberStack::page_size() + restored.guard_len()
        );
        // SAFETY: the header and the last usable byte are exclusively owned.
        unsafe {
            restored.context_slot().unwrap().write_volatile(1);
            ((restored.top() - 1) as *mut u8).write_volatile(1);
        }
        assert!(matches!(
            FiberStack::with_fixed_base(held.reservation_base(), smaller),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists
        ));
        assert!(IDLE.with(|idle| idle.borrow().is_empty()));
    }

    #[test]
    fn idle_mappings_are_bounded_scrubbed_and_worker_local() {
        let live: Vec<_> = (0..=MAX_IDLE_STACKS)
            .map(|_| Lease::new(DEFAULT_STACK_SIZE, None).unwrap())
            .collect();
        let first = live[0].base();
        // SAFETY: the first usable byte is part of an unused, owned stack.
        unsafe { (first as *mut u8).write(42) };
        drop(live);
        IDLE.with(|idle| assert_eq!(idle.borrow().len(), MAX_IDLE_STACKS));
        std::thread::spawn(move || {
            IDLE.with(|idle| assert!(idle.borrow().is_empty()));
            assert_ne!(Lease::new(DEFAULT_STACK_SIZE, None).unwrap().base(), first);
        })
        .join()
        .unwrap();
        let next: Vec<_> = (0..MAX_IDLE_STACKS)
            .map(|_| Lease::new(DEFAULT_STACK_SIZE, None).unwrap())
            .collect();
        assert!(next.iter().any(|s| s.base() == first));
        // SAFETY: the slab returned the still mapped region to this worker.
        assert_eq!(unsafe { (first as *const u8).read() }, 0);
    }
}
