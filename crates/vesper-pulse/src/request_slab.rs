//! What Rust keeps for the requests a Vesper-backed driver owns.
//!
//! Vesper owns the logic (readiness or rings, cancellation, completion order)
//! and gets only the descriptor, a copy of the bytes and a token. Each
//! request's `File`, buffer and continuation live here, in a slab indexed by
//! that token, until the completion that names it comes back.
use crate::driver::{Completion, Operation, Request, RequestId};
use std::{fs::File, io};

struct Slot<T> {
    file: File,
    buffer: Vec<u8>,
    continuation: T,
    operation: Operation,
    offset: u64,
}

pub(crate) struct RequestSlab<T> {
    slots: Vec<Option<Slot<T>>>,
    free: Vec<usize>,
}

/// A finished request as Vesper reports it.
pub(crate) struct Finished<'a> {
    pub id: u64,
    pub token: u64,
    pub ok: bool,
    pub bytes: u64,
    pub start: u64,
    /// Why it failed; `None` when `ok`.
    pub error: Option<io::Error>,
    /// The polled bytes `start` indexes.
    pub data: &'a [u8],
}

impl<T> RequestSlab<T> {
    pub(crate) fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
        }
    }
    /// The token the next `insert` will use.
    pub(crate) fn next_token(&self) -> u64 {
        self.free.last().copied().unwrap_or(self.slots.len()) as u64
    }
    /// Final close can consume terminal CQEs after the last Rust poll.
    /// Only the tokens still in the ring's request table need quarantine.
    #[cfg(target_os = "linux")]
    pub(crate) fn quarantine_pending(&mut self, kept: u64, tokens: impl Iterator<Item = u64>) {
        // Suppress all destructors until every live token is accounted for.
        // If the two tables disagree or decoding unwinds, keep the remainder.
        let mut slots = std::mem::ManuallyDrop::new(std::mem::take(&mut self.slots));
        if detach_pending(&mut slots, kept, tokens) {
            self.slots = std::mem::ManuallyDrop::into_inner(slots);
        }
    }
    /// Keep an accepted request under the token `next_token` returned.
    pub(crate) fn insert(&mut self, request: Request<T>) {
        let slot = Slot {
            file: request.file,
            buffer: request.buffer,
            continuation: request.continuation,
            operation: request.operation,
            offset: request.offset,
        };
        match self.free.pop() {
            Some(index) => self.slots[index] = Some(slot),
            None => self.slots.push(Some(slot)),
        }
    }
    /// The completion of the request under `finished.token`. A successful read
    /// takes its bytes from the polled data and is truncated to them.
    pub(crate) fn finish(&mut self, finished: Finished<'_>) -> Completion<T> {
        let index = finished.token as usize;
        let Slot {
            file,
            mut buffer,
            continuation,
            operation,
            offset,
        } = self.slots[index].take().expect("a token names a live slot");
        self.free.push(index);
        let result = if finished.ok {
            let n = finished.bytes as usize;
            if operation == Operation::Read {
                let start = finished.start as usize;
                buffer[..n].copy_from_slice(&finished.data[start..start + n]);
                buffer.truncate(n);
            }
            Ok(n)
        } else {
            Err(finished.error.expect("a failed request has an error"))
        };
        Completion {
            id: RequestId(finished.id),
            request: Request {
                file,
                buffer,
                continuation,
                operation,
                offset,
            },
            result,
        }
    }
}

#[cfg(target_os = "linux")]
fn detach_pending<T>(
    slots: &mut [Option<T>],
    mut kept: u64,
    tokens: impl Iterator<Item = u64>,
) -> bool {
    for token in tokens {
        let Some(owner) = slots.get_mut(token as usize).and_then(Option::take) else {
            return false;
        };
        // The closed ring can no longer report a terminal completion.
        // Running this continuation's destructor could recycle its stack.
        std::mem::forget(owner);
        let Some(remaining) = kept.checked_sub(1) else {
            return false;
        };
        kept = remaining;
    }
    kept == 0
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::detach_pending;
    use std::cell::Cell;

    struct Owner<'a>(&'a Cell<usize>);

    impl Drop for Owner<'_> {
        fn drop(&mut self) {
            self.0.set(self.0.get() + 1);
        }
    }

    #[test]
    fn partial_close_releases_only_the_owners_drained_by_close() {
        let drained = Cell::new(0);
        let pending = Cell::new(0);
        let mut slots = [
            Some(Owner(&drained)),
            Some(Owner(&pending)),
            None, // already returned by poll
            Some(Owner(&drained)),
            Some(Owner(&pending)),
        ];
        assert!(detach_pending(&mut slots, 2, [4, 1].into_iter()));
        assert_eq!(drained.get(), 0);
        drop(slots);
        assert_eq!(drained.get(), 2);
        assert_eq!(pending.get(), 0);
    }

    #[test]
    fn inconsistent_close_tokens_cannot_authorize_release() {
        for (kept, tokens) in [
            (2, [0, 0]),
            (2, [0, 2]),
            (2, [0, 3]),
            (1, [0, 1]),
            (3, [0, 1]),
        ] {
            let mut slots = [Some(()), Some(()), None];
            assert!(!detach_pending(&mut slots, kept, tokens.into_iter()));
        }
    }
}
