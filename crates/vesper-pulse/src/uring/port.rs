//! The io_uring completion driver in Vesper (`vesper/src-linux/lib.ves`,
//! exported by `vesper/uring`), behind the same API as the Rust driver.
//!
//! Vesper maps the rings and calls libc itself; Rust keeps each request's
//! `File`, buffer and continuation in a slab (see [`crate::request_slab`]), and Vesper
//! gets the descriptor, a copy of the bytes (the kernel works on its own
//! allocation) and the slab index as a token.
#![allow(unsafe_code)]
use super::ShutdownError;
use crate::driver::{
    Completion, CompletionDriver, DriverKind, Operation, PollError, Rejected, Request, RequestId,
    queue_full,
};
use crate::port::uring as port;
use crate::request_slab::{Finished, RequestSlab};
use std::{
    cell::{Cell, RefCell},
    io,
    os::fd::{AsRawFd, BorrowedFd, RawFd},
};

/// The Vesper driver's error code as the `io::Error` Rust's reports: an errno,
/// or one of the codes for failures that have none.
fn io_error(code: u32) -> io::Error {
    if code == port::uring_code_queue_full() {
        queue_full()
    } else if code == port::uring_code_ids_exhausted() {
        io::Error::other("I/O request IDs exhausted")
    } else if code == port::uring_code_invalid_length() {
        io::Error::other("kernel returned an invalid I/O length")
    } else if code == port::uring_code_unknown_event() {
        io::Error::other("unknown or duplicate I/O completion")
    } else if code == port::uring_code_invalid_entries() {
        io::Error::new(io::ErrorKind::InvalidInput, "I/O queue must have entries")
    } else if code == port::uring_code_unexpected_cancel() {
        io::Error::other("unexpected cancellation completion")
    } else if code == port::uring_code_unsupported() {
        io::Error::new(
            io::ErrorKind::Unsupported,
            "exact-once I/O requires IORING_FEAT_NODROP",
        )
    } else if code == port::uring_code_buffer_too_long() {
        io::Error::new(io::ErrorKind::InvalidInput, "I/O buffer exceeds u32 length")
    } else {
        io::Error::from_raw_os_error(code as i32)
    }
}

pub struct IoDriver<T> {
    /// In a `RefCell` because the eventfd is made on first use through `&self`.
    inner: RefCell<port::vesper__pulse__UringDriver>,
    eventfd: Cell<Option<RawFd>>,
    slab: RequestSlab<T>,
}

impl<T> IoDriver<T> {
    pub fn new(entries: u32) -> io::Result<Self> {
        let inner = port::uring_open(entries).map_err(|e| io_error(e.errno))?;
        Ok(Self {
            inner: RefCell::new(inner),
            eventfd: Cell::new(None),
            slab: RequestSlab::new(),
        })
    }
    pub fn pending(&self) -> usize {
        port::uring_pending(&self.inner.borrow()) as usize
    }
    /// Immediately available subranges of this ring's registered buffer.
    /// Registration is optional on systems with a low locked-memory limit.
    pub fn fixed_available(&self) -> usize {
        port::uring_fixed_available(&self.inner.borrow()) as usize
    }
    pub fn submit(&mut self, request: Request<T>) -> Result<RequestId, (io::Error, Request<T>)> {
        let token = self.slab.next_token();
        let write = request.operation == Operation::Write;
        let id = port::uring_submit(
            self.inner.get_mut(),
            request.file.as_raw_fd(),
            write,
            &request.buffer,
            request.offset,
            token,
        );
        let id = match id {
            Ok(id) => id,
            Err(e) => return Err((io_error(e.errno), request)),
        };
        self.slab.insert(request);
        Ok(RequestId(id))
    }
    pub fn cancel(&mut self, id: RequestId) -> io::Result<bool> {
        port::uring_cancel(self.inner.get_mut(), id.get()).map_err(|e| io_error(e.errno))
    }
    pub fn cancel_all(&mut self) -> io::Result<()> {
        match port::uring_cancel_all(self.inner.get_mut()) {
            0 => Ok(()),
            code => Err(io_error(code)),
        }
    }
    /// The ring's eventfd, made and registered on first use.
    pub fn eventfd(&self) -> io::Result<BorrowedFd<'_>> {
        let fd = match self.eventfd.get() {
            Some(fd) => fd,
            None => {
                let fd = port::uring_event_fd(&mut self.inner.borrow_mut())
                    .map_err(|e| io_error(e.errno))?;
                self.eventfd.set(Some(fd));
                fd
            }
        };
        // SAFETY: `fd` is the eventfd the Vesper driver owns until this driver
        // is dropped, which the borrow cannot outlive.
        Ok(unsafe { BorrowedFd::borrow_raw(fd) })
    }
    pub fn poll(&mut self, wait: bool) -> Result<Vec<Completion<T>>, PollError<T>> {
        let polled = port::uring_poll(self.inner.get_mut(), wait);
        self.collect(&polled)
            .map_err(|(error, completed)| PollError { error, completed })
    }
    /// Consume the driver after cancelling and harvesting every request. The
    /// scheduler must resume each returned continuation, including ECANCELED.
    pub fn shutdown(mut self) -> Result<Vec<Completion<T>>, ShutdownError<T, Self>> {
        let polled = port::uring_shutdown(self.inner.get_mut());
        match self.collect(&polled) {
            Ok(completed) => Ok(completed),
            Err((error, completed)) => Err(ShutdownError {
                error,
                completed,
                driver: Box::new(self),
            }),
        }
    }
    /// The completions of one poll, or the first driver error with them.
    #[allow(clippy::type_complexity)]
    fn collect(
        &mut self,
        polled: &port::vesper__pulse__UringPoll,
    ) -> Result<Vec<Completion<T>>, (io::Error, Vec<Completion<T>>)> {
        let view = polled.as_ref();
        let data = view.data();
        let data = data.as_slice();
        let completions = view.completions();
        let mut completed = Vec::with_capacity(completions.len());
        for i in 0..completions.len() {
            let c = completions.get(i).expect("index below the length");
            completed.push(self.slab.finish(Finished {
                id: c.id.bits,
                token: c.token,
                ok: c.ok,
                bytes: c.bytes,
                start: c.start,
                error: (!c.ok).then(|| io_error(c.errno)),
                data,
            }));
        }
        match view.error() {
            0 => Ok(completed),
            code => Err((io_error(code), completed)),
        }
    }
}

impl<T> CompletionDriver<T> for IoDriver<T> {
    fn kind(&self) -> DriverKind {
        DriverKind::IoUring
    }
    fn pending(&self) -> usize {
        IoDriver::pending(self)
    }
    fn submit(&mut self, request: Request<T>) -> Result<RequestId, Rejected<T>> {
        IoDriver::submit(self, request)
    }
    fn cancel(&mut self, id: RequestId) -> io::Result<bool> {
        IoDriver::cancel(self, id)
    }
    fn cancel_all(&mut self) -> io::Result<()> {
        IoDriver::cancel_all(self)
    }
    fn poll(&mut self, wait: bool) -> Result<Vec<Completion<T>>, PollError<T>> {
        IoDriver::poll(self, wait)
    }
    fn pollable_fd(&self) -> io::Result<BorrowedFd<'_>> {
        self.eventfd()
    }
}

impl<T> Drop for IoDriver<T> {
    fn drop(&mut self) {
        // Retire each terminal CQE from the slab even if the rest of its
        // batch failed. Delay user destructors until the live owners have
        // been quarantined, in case a destructor unwinds.
        let mut retired = Vec::new();
        let cancelled = self.cancel_all().is_ok();
        while self.pending() != 0 {
            match self.poll(cancelled) {
                Ok(mut batch) => retired.append(&mut batch),
                Err(mut failure) => {
                    retired.append(&mut failure.completed);
                    break;
                }
            }
            if !cancelled {
                break;
            }
        }
        // The Vesper driver owns the actual kernel buffers and keeps any
        // whose original requests are still outstanding on close.
        let inner = self.inner.get_mut();
        let kept = port::uring_close(inner);
        if kept != 0 {
            // Close makes one last drain attempt. Its remaining request
            // table lives in the driver handle, independent of the mappings.
            let pending = inner.as_ref().requests();
            self.slab
                .quarantine_pending(kept, pending.iter().map(|r| r.token));
        }
    }
}
