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
