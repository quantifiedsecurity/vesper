//! Read-only io_uring driver for bounded streaming. Each registration is a
//! dedicated 2 MiB hugetlb page. Only an original read CQE frees its slot.
//! The caller can explicitly fall back to a regular driver if setup fails.
#![allow(unsafe_code)]
use crate::driver::{
    self, Completion, CompletionDriver, DriverKind, Operation, PollError, Rejected, Request,
    RequestId,
};
use io_uring::{IoUring, opcode, types};
use std::{io, os::fd::AsRawFd, ptr::NonNull};

pub const PAGE_BYTES: usize = 2 * 1024 * 1024;
const CANCEL: u64 = 1 << 63;
const MAX_PAGES: u32 = 256;
const SQES_PER_PAGE: u32 = 2; // read + optional cancellation

struct Pages {
    base: NonNull<u8>,
    len: usize,
}

impl Pages {
    fn reserve(entries: u32) -> io::Result<Self> {
        let len = entries as usize * PAGE_BYTES;
        let flags =
            libc::MAP_PRIVATE | libc::MAP_ANONYMOUS | libc::MAP_HUGETLB | libc::MAP_HUGE_2MB;
        // SAFETY: no fixed address. This owns the entire new mapping.
        let raw = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                len,
                libc::PROT_READ | libc::PROT_WRITE,
                flags,
                -1,
                0,
            )
        };
        if raw == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        let Some(base) = NonNull::new(raw.cast()) else {
            // SAFETY: even a mapping at address zero must be released.
            unsafe {
                libc::munmap(raw, len);
            }
            return Err(io::Error::other("null hugepage mapping"));
        };
        Ok(Self { base, len })
    }

    fn page(&self, index: usize) -> *mut u8 {
        assert!(index < self.len / PAGE_BYTES);
        self.base.as_ptr().wrapping_add(index * PAGE_BYTES)
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: the ring has closed. Linux retains a pin on registered
        // pages until any in-kernel reference to that registration expires.
        unsafe {
            libc::munmap(self.base.as_ptr().cast(), self.len);
        }
    }
}

struct Read<T> {
    id: RequestId,
    request: Request<T>,
    cancelling: bool,
}

pub struct FixedReads<T> {
    // Drop the ring before unmapping or dropping files and continuations.
    ring: IoUring,
    pages: Pages,
    slots: Vec<Option<Read<T>>>,
    next: u64,
}

impl<T> FixedReads<T> {
    /// Reserve and register one page per simultaneous positional read.
    pub fn new(capacity: u32) -> io::Result<Self> {
        if !(1..=MAX_PAGES).contains(&capacity) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "fixed page count",
            ));
        }
        let ring = IoUring::new(capacity * SQES_PER_PAGE)?;
        if !ring.params().is_feature_nodrop() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "IORING_FEAT_NODROP required",
            ));
        }
        let pages = Pages::reserve(capacity)?;
        let buffers: Vec<_> = (0..capacity as usize)
            .map(|i| libc::iovec {
                iov_base: pages.page(i).cast(),
                iov_len: PAGE_BYTES,
            })
            .collect();
        // SAFETY: disjoint writable mappings outlive all registered reads.
        unsafe {
            ring.submitter().register_buffers(&buffers)?;
        }
        Ok(Self {
            ring,
            pages,
            slots: (0..capacity).map(|_| None).collect(),
            next: 1,
        })
    }
}

impl<T> CompletionDriver<T> for FixedReads<T> {
    fn kind(&self) -> DriverKind {
        DriverKind::IoUring
    }
    fn pending(&self) -> usize {
        self.slots.iter().flatten().count()
    }
    fn submit(&mut self, request: Request<T>) -> Result<RequestId, Rejected<T>> {
        if request.operation != Operation::Read
            || request.buffer.is_empty()
            || request.buffer.len() > PAGE_BYTES
            || request
                .offset
                .checked_add(request.buffer.len() as u64)
                .is_none_or(|end| end > i64::MAX as u64)
        {
            return Err((
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "expected a single fixed page read",
                ),
                request,
            ));
        }
        if self.next == CANCEL {
            return Err((io::Error::other("fixed request ID exhausted"), request));
        }
        let Some(index) = self.slots.iter().position(Option::is_none) else {
            return Err((driver::queue_full(), request));
        };
        let id = RequestId(self.next);
        let op = opcode::ReadFixed::new(
            types::Fd(request.file.as_raw_fd()),
            self.pages.page(index),
            request.buffer.len() as u32,
            index as u16,
        )
        .offset(request.offset)
        .build()
        .user_data(id.get());
        // SAFETY: no SQ polling. The file and slot are installed before
        // entering the kernel, and are held through the original completion.
        if unsafe { self.ring.submission().push(&op) }.is_err() {
            return Err((driver::queue_full(), request));
        }
        self.next += 1;
        self.slots[index] = Some(Read {
            id,
            request,
            cancelling: false,
        });
        Ok(id)
    }

    fn cancel(&mut self, id: RequestId) -> io::Result<bool> {
        let Some(read) = self
            .slots
            .iter_mut()
            .flatten()
            .find(|r| r.id == id && !r.cancelling)
        else {
            return Ok(false);
        };
        let op = opcode::AsyncCancel::new(id.get())
            .build()
            .user_data(id.get() | CANCEL);
        // SAFETY: cancel references only a never-reused integer token.
        unsafe { self.ring.submission().push(&op) }.map_err(|_| driver::queue_full())?;
        read.cancelling = true;
        Ok(true)
    }
    fn cancel_all(&mut self) -> io::Result<()> {
        let ids: Vec<_> = self.slots.iter().flatten().map(|r| r.id).collect();
        for id in ids {
            self.cancel(id)?;
        }
        Ok(())
    }
    fn poll(&mut self, wait: bool) -> Result<Vec<Completion<T>>, PollError<T>> {
        let mut completed = Vec::new();
        loop {
            let block = wait && self.pending() != 0;
            let mut error = self.ring.submit_and_wait(usize::from(block)).err();
            for event in self.ring.completion() {
                let token = event.user_data();
                if token & CANCEL != 0 {
                    continue;
                }
                let Some(i) = self
                    .slots
                    .iter()
                    .position(|s| s.as_ref().is_some_and(|r| r.id.get() == token))
                else {
                    error = Some(io::Error::other("unknown fixed read CQE"));
                    continue;
                };
                let Read {
                    id, mut request, ..
                } = self.slots[i].take().unwrap();
                let n = event.result();
                let result = if n < 0 {
                    Err(io::Error::from_raw_os_error(-n))
                } else if n as usize > request.buffer.len() {
                    Err(io::Error::other("oversized fixed read"))
                } else {
                    let n = n as usize;
                    // SAFETY: the read has completed. This slot is exclusively
                    // owned for this copy and only initialized bytes are read.
                    let data = unsafe { std::slice::from_raw_parts(self.pages.page(i), n) };
                    request.buffer[..n].copy_from_slice(data);
                    request.buffer.truncate(n);
                    Ok(n)
                };
                completed.push(Completion {
                    id,
                    request,
                    result,
                });
            }
            if let Some(error) = error {
                return Err(PollError { error, completed });
            }
            if !block || !completed.is_empty() {
                return Ok(completed);
            }
        }
    }
}
impl<T> Drop for FixedReads<T> {
    fn drop(&mut self) {
        driver::note_abandoned(self.pending());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_reads_and_original_completions() {
        assert!(FixedReads::<()>::new(0).is_err());
        assert!(FixedReads::<()>::new(MAX_PAGES + 1).is_err());
        let mut driver = match FixedReads::new(1) {
            Ok(driver) => driver,
            Err(e)
                if std::env::var_os("VESPER_PULSE_REQUIRE_HUGETLB").is_none()
                    && matches!(
                        e.raw_os_error(),
                        Some(
                            libc::EPERM | libc::EACCES | libc::ENOMEM | libc::ENOSYS | libc::EINVAL
                        )
                    ) =>
            {
                eprintln!("fixed reads unavailable: {e}");
                return;
            }
            Err(e) => panic!("fixed read setup failed: {e}"),
        };
        let request = |len| Request {
            file: std::fs::File::open("/dev/zero").unwrap(),
            buffer: vec![255; len],
            continuation: (),
            operation: Operation::Read,
            offset: 0,
        };
        assert!(driver.submit(request(PAGE_BYTES + 1)).is_err());
        let id = driver.submit(request(4096)).map_err(|(e, _)| e).unwrap();
        assert!(driver.submit(request(1)).is_err());
        let done = driver.poll(true).unwrap().pop().unwrap();
        assert_eq!(done.id, id);
        assert_eq!(done.result.unwrap(), 4096);
        assert!(done.request.buffer.iter().all(|v| *v == 0));
        let next = driver.submit(request(1)).map_err(|(e, _)| e).unwrap();
        assert_ne!(next, id);
        assert!(driver.cancel(next).unwrap());
        assert!(!driver.cancel(next).unwrap());
        let done = driver.poll(true).unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].id, next);
        assert_eq!(driver.pending(), 0);
    }
}
