//! The epoll completion driver in Vesper (`vesper/src-linux/lib.ves`, exported
//! by `vesper/epoll`), behind the same API as the Rust driver.
//!
//! Vesper owns the logic (readiness, `EPERM` fallback, re-arm, cancellation,
//! completion order) and calls libc itself. Rust keeps what Vesper cannot hold:
//! each request's `File`, buffer and continuation live in a slab, and Vesper
//! gets the descriptor, a copy of the bytes and the slab index as a token.
#![allow(unsafe_code)]
use crate::driver::{
    Completion, CompletionDriver, DriverKind, Operation, PollError, Rejected, Request, RequestId,
    queue_full,
};
use crate::port::epoll as port;
use std::{
    fs::File,
    io,
    os::fd::{AsRawFd, BorrowedFd, RawFd},
};

/// The Vesper driver's error code as the `io::Error` Rust's reports: an errno,
/// or one of the codes for failures that have none.
fn io_error(code: u32) -> io::Error {
    if code == port::epoll_code_queue_full() {
        queue_full()
    } else if code == port::epoll_code_ids_exhausted() {
        io::Error::other("I/O request IDs exhausted")
    } else if code == port::epoll_code_invalid_length() {
        io::Error::other("kernel returned an invalid I/O length")
    } else if code == port::epoll_code_unknown_event() {
        io::Error::other("unknown or duplicate readiness event")
    } else if code == port::epoll_code_invalid_entries() {
        io::Error::new(io::ErrorKind::InvalidInput, "I/O queue must have entries")
    } else {
        io::Error::from_raw_os_error(code as i32)
    }
}

/// What Rust keeps for a request the driver owns.
struct Slot<T> {
    file: File,
    buffer: Vec<u8>,
    continuation: T,
    operation: Operation,
    offset: u64,
}

/// The epoll completion driver.
pub struct EpollDriver<T> {
    inner: port::vesper__pulse__EpollDriver,
    fd: RawFd,
    slots: Vec<Option<Slot<T>>>,
    free: Vec<usize>,
}

impl<T> EpollDriver<T> {
    /// `entries` bounds the requests the driver owns at once (in flight plus
    /// completed-but-unpolled), like an io_uring queue size.
    pub fn new(entries: u32) -> io::Result<Self> {
        let inner = port::epoll_open(entries).map_err(|e| io_error(e.errno))?;
        let fd = port::epoll_instance_fd(&inner);
        Ok(Self {
            inner,
            fd,
            slots: Vec::new(),
            free: Vec::new(),
        })
    }
    /// Requests registered with epoll and not yet fired.
    pub fn in_flight(&self) -> usize {
        port::epoll_in_flight(&self.inner) as usize
    }
    fn take(&mut self, token: u64) -> Slot<T> {
        let index = token as usize;
        let slot = self.slots[index].take().expect("a token names a live slot");
        self.free.push(index);
        slot
    }
}

impl<T> CompletionDriver<T> for EpollDriver<T> {
    fn kind(&self) -> DriverKind {
        DriverKind::Epoll
    }
    fn pending(&self) -> usize {
        port::epoll_pending(&self.inner) as usize
    }
    fn submit(&mut self, request: Request<T>) -> Result<RequestId, Rejected<T>> {
        let token = self.free.last().copied().unwrap_or(self.slots.len());
        let write = request.operation == Operation::Write;
        let id = port::epoll_submit(
            &mut self.inner,
            request.file.as_raw_fd(),
            write,
            &request.buffer,
            request.offset,
            token as u64,
        );
        let id = match id {
            Ok(id) => id,
            Err(e) => return Err((io_error(e.errno), request)),
        };
        let slot = Slot {
            file: request.file,
            buffer: request.buffer,
            continuation: request.continuation,
            operation: request.operation,
            offset: request.offset,
        };
        if token == self.slots.len() {
            self.slots.push(Some(slot));
        } else {
            self.free.pop();
            self.slots[token] = Some(slot);
        }
        Ok(RequestId(id))
    }
    fn cancel(&mut self, id: RequestId) -> io::Result<bool> {
        port::epoll_cancel(&mut self.inner, id.get()).map_err(|e| io_error(e.errno))
    }
    fn cancel_all(&mut self) -> io::Result<()> {
        match port::epoll_cancel_all(&mut self.inner) {
            0 => Ok(()),
            code => Err(io_error(code)),
        }
    }
    fn poll(&mut self, wait: bool) -> Result<Vec<Completion<T>>, PollError<T>> {
        let polled = port::epoll_poll(&mut self.inner, wait);
        let view = polled.as_ref();
        let data = view.data();
        let data = data.as_slice();
        let completions = view.completions();
        let mut completed = Vec::with_capacity(completions.len());
        for i in 0..completions.len() {
            let c = completions.get(i).expect("index below the length");
            let Slot {
                file,
                mut buffer,
                continuation,
                operation,
                offset,
            } = self.take(c.token);
            let result = if c.ok {
                let n = c.bytes as usize;
                if operation == Operation::Read {
                    let start = c.start as usize;
                    buffer[..n].copy_from_slice(&data[start..start + n]);
                    buffer.truncate(n);
                }
                Ok(n)
            } else {
                Err(io_error(c.errno))
            };
            completed.push(Completion {
                id: RequestId(c.id.bits),
                request: Request {
                    file,
                    buffer,
                    continuation,
                    operation,
                    offset,
                },
                result,
            });
        }
        match view.error() {
            0 => Ok(completed),
            code => Err(PollError {
                error: io_error(code),
                completed,
            }),
        }
    }
    fn pollable_fd(&self) -> io::Result<BorrowedFd<'_>> {
        // SAFETY: `fd` is the epoll instance the Vesper driver owns until this
        // driver is dropped, which the borrow cannot outlive.
        Ok(unsafe { BorrowedFd::borrow_raw(self.fd) })
    }
    fn has_ready(&self) -> bool {
        port::epoll_has_ready(&self.inner)
    }
}

impl<T> Drop for EpollDriver<T> {
    fn drop(&mut self) {
        crate::driver::note_abandoned(port::epoll_shut(&self.inner) as usize);
    }
}
