//! What Rust keeps for the requests a Vesper-backed driver owns.
//!
//! Vesper owns the logic (readiness or rings, cancellation, completion order)
//! and gets only the descriptor, a copy of the bytes and a token. Each
//! request's `File`, buffer and continuation live here, in a slab indexed by
//! that token, until the completion that names it comes back.
use crate::driver::{Completion, Operation, PollError, Request, RequestId};
use std::{fs::File, io};

struct Slot<T> {
    id: RequestId,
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
    pub(crate) fn insert(&mut self, id: RequestId, request: Request<T>) {
        let slot = Slot {
            id,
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
    /// Keep processing after a bad entry. The driver has already harvested
    /// the whole batch, so none of its other completions can be polled again.
    pub(crate) fn collect<'a>(
        &mut self,
        batch: impl ExactSizeIterator<Item = Finished<'a>>,
        mut error: Option<io::Error>,
    ) -> Result<Vec<Completion<T>>, PollError<T>> {
        let mut completed = Vec::with_capacity(batch.len());
        for entry in batch {
            match self.finish(entry) {
                Ok(item) => completed.push(item),
                Err(invalid) => {
                    error.get_or_insert(invalid);
                }
            }
        }
        match error {
            Some(error) => Err(PollError { error, completed }),
            None => Ok(completed),
        }
    }

    /// A token can be reused. Check the original request ID before taking
    /// any owner or returning a slot to the free list.
    fn take(&mut self, token: u64, id: RequestId) -> io::Result<Slot<T>> {
        let index = usize::try_from(token).map_err(io::Error::other)?;
        let slot = self
            .slots
            .get_mut(index)
            .and_then(|entry| entry.take_if(|slot| slot.id == id))
            .ok_or_else(|| {
                io::Error::new(io::ErrorKind::InvalidData, "unmatched I/O completion")
            })?;
        self.free.push(index);
        Ok(slot)
    }

    /// The completion of the request under `finished.token`. A successful read
    /// takes its bytes from the polled data and is truncated to them.
    fn finish(&mut self, finished: Finished<'_>) -> io::Result<Completion<T>> {
        let Slot {
            id,
            file,
            mut buffer,
            continuation,
            operation,
            offset,
        } = self.take(finished.token, RequestId(finished.id))?;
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
        Ok(Completion {
            id,
            request: Request {
                file,
                buffer,
                continuation,
                operation,
                offset,
            },
            result,
        })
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

#[cfg(test)]
mod completion_tests {
    use super::*;
    use std::os::fd::AsRawFd;

    fn request(label: &str) -> Request<&str> {
        Request {
            file: File::open("/dev/null").unwrap(),
            buffer: vec![0; 3],
            continuation: label,
            operation: Operation::Read,
            offset: 17,
        }
    }

    fn read(id: u64, token: u64) -> Finished<'static> {
        Finished {
            id,
            token,
            ok: true,
            bytes: 2,
            start: 1,
            error: None,
            data: &[0, 7, 9],
        }
    }

    #[test]
    fn reused_token_rejects_the_previous_request_without_releasing_its_successor() {
        let mut slab = RequestSlab::new();
        let token = slab.next_token();
        slab.insert(RequestId(1), request("previous"));
        let first = slab.finish(read(1, token)).unwrap();
        assert_eq!(first.request.continuation, "previous");
        assert_eq!(slab.next_token(), token);
        let next = request("next");
        let fd = next.file.as_raw_fd();
        let address = next.buffer.as_ptr();
        slab.insert(RequestId(2), next);
        let stale = slab.finish(read(1, token)).unwrap_err();
        assert_eq!(stale.kind(), io::ErrorKind::InvalidData);
        assert_ne!(slab.next_token(), token);
        let current = slab.finish(read(2, token)).unwrap();
        assert_eq!(current.id, RequestId(2));
        assert_eq!(current.request.continuation, "next");
        assert_eq!(current.request.file.as_raw_fd(), fd);
        assert_eq!(current.request.buffer.as_ptr(), address);
        assert_eq!(current.request.buffer, [7, 9]);
        assert_eq!(current.request.offset, 17);
        assert_eq!(current.result.unwrap(), 2);
        assert!(slab.finish(read(2, token)).is_err());
        assert_eq!(slab.free.len(), 1);
    }

    #[test]
    fn bad_entries_do_not_hide_valid_completions_before_or_after_them() {
        let mut slab = RequestSlab::new();
        slab.insert(RequestId(1), request("first"));
        slab.insert(RequestId(2), request("second"));
        let cancelled = Finished {
            ok: false,
            error: Some(io::ErrorKind::Interrupted.into()),
            ..read(1, 0)
        };
        let batch = [
            read(2, 1),
            read(2, 1),
            read(1, u64::MAX),
            read(2, 0),
            cancelled,
        ];
        let failure = slab.collect(batch.into_iter(), None).unwrap_err();
        assert_eq!(failure.error.kind(), io::ErrorKind::InvalidData);
        let [second, first] = failure.completed.as_slice() else {
            panic!("expected two valid completions");
        };
        assert_eq!(second.request.continuation, "second");
        assert_eq!(first.request.continuation, "first");
        assert_eq!(first.request.buffer, [0; 3]);
        assert_eq!(
            first.result.as_ref().unwrap_err().kind(),
            io::ErrorKind::Interrupted
        );
        assert_eq!(slab.free, [1, 0]);
    }

    #[test]
    fn empty_batches_and_poll_errors_preserve_the_first_error() {
        let mut slab = RequestSlab::new();
        assert!(slab.collect(std::iter::empty(), None).unwrap().is_empty());
        slab.insert(RequestId(3), request("live"));
        let batch = [read(3, 1), read(3, 0)];
        let poll_error = io::ErrorKind::BrokenPipe.into();
        let failure = slab
            .collect(batch.into_iter(), Some(poll_error))
            .unwrap_err();
        assert_eq!(failure.error.kind(), io::ErrorKind::BrokenPipe);
        assert_eq!(failure.completed.len(), 1);
        assert_eq!(failure.completed[0].request.continuation, "live");
    }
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
