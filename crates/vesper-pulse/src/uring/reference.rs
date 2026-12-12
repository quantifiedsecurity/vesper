//! Owned io_uring requests for the runtime's completion table. No request buffer
//! or file descriptor is released while the kernel can still access it. Request
//! IDs are never reused; cancellation CQEs cannot masquerade as I/O completions.
//!
//! `T` is the scheduler's owned one-shot continuation. `shutdown` returns every
//! outstanding continuation for resumption with its completion/cancellation
//! result. Native tasks can retain a parked fiber in that continuation.
#![allow(unsafe_code)]
use super::ShutdownError;
use crate::driver::{
    Completion, CompletionDriver, DriverKind, Operation, PollError, Rejected, Request, RequestId,
};
use io_uring::{IoUring, opcode, squeue, types};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    io,
    os::fd::{AsFd, AsRawFd, BorrowedFd, FromRawFd, OwnedFd},
};

const CANCEL_BIT: u64 = 1 << 63;
struct Ledger<T> {
    next: u64,
    requests: BTreeMap<RequestId, Request<T>>,
    cancellations: BTreeSet<RequestId>,
    /// Requests whose cancellation was issued, until their own CQE. A
    /// cancelled operation that io-wq was running may complete with `EINTR`
    /// rather than `ECANCELED`; for these requests both mean "cancelled".
    cancel_requested: BTreeSet<RequestId>,
}
impl<T> Ledger<T> {
    fn new() -> Self {
        Self {
            next: 1,
            requests: BTreeMap::new(),
            cancellations: BTreeSet::new(),
            cancel_requested: BTreeSet::new(),
        }
    }
    fn insert(&mut self, request: Request<T>) -> Result<RequestId, (io::Error, Request<T>)> {
        if self.next >= CANCEL_BIT {
            return Err((io::Error::other("I/O request IDs exhausted"), request));
        }
        let id = RequestId(self.next);
        self.next += 1;
        self.requests.insert(id, request);
        Ok(id)
    }
    fn harvest(
        &mut self,
        events: impl IntoIterator<Item = (u64, i32, u32)>,
    ) -> Result<Vec<Completion<T>>, PollError<T>> {
        let mut completed = vec![];
        let mut error = None;
        for (id, result, flags) in events {
            // SYS-01: F_MORE leaves the kernel free to use the same buffer
            // again. Even a successful partial result is not a handoff.
            if io_uring::cqueue::more(flags) {
                let request = RequestId(id & !CANCEL_BIT);
                let known = if id & CANCEL_BIT != 0 {
                    self.cancellations.contains(&request)
                } else {
                    self.requests.contains_key(&request)
                };
                if !known {
                    error.get_or_insert_with(|| io::Error::other("unknown nonterminal completion"));
                }
                continue;
            }
            match self.complete(id, result) {
                Ok(Some(completion)) => completed.push(completion),
                Ok(None) => {}
                Err(e) => {
                    if error.is_none() {
                        error = Some(e);
                    }
                }
            }
        }
        if let Some(error) = error {
            Err(PollError { error, completed })
        } else {
            Ok(completed)
        }
    }
    fn complete(&mut self, user_data: u64, result: i32) -> io::Result<Option<Completion<T>>> {
        if user_data & CANCEL_BIT != 0 {
            let id = RequestId(user_data & !CANCEL_BIT);
            if !self.cancellations.remove(&id) {
                return Err(io::Error::other("unexpected cancellation completion"));
            }
            return Ok(None);
        }
        let id = RequestId(user_data);
        let mut request = self
            .requests
            .remove(&id)
            .ok_or_else(|| io::Error::other("unknown or duplicate I/O completion"))?;
        let interrupted_by_cancel = self.cancel_requested.remove(&id) && result == -libc::EINTR;
        let result = if interrupted_by_cancel {
            Err(crate::driver::cancelled_error())
        } else if result < 0 {
            Err(match result.checked_neg() {
                Some(errno) => io::Error::from_raw_os_error(errno),
                None => io::Error::other("invalid io_uring errno"),
            })
        } else if result as usize > request.buffer.len() {
            Err(io::Error::other("kernel returned an invalid I/O length"))
        } else {
            Ok(result as usize)
        };
        if request.operation == Operation::Read
            && let Ok(n) = result
        {
            request.buffer.truncate(n);
        }
        Ok(Some(Completion {
            id,
            request,
            result,
        }))
    }
}
pub struct IoDriver<T> {
    ring: IoUring,
    ledger: Ledger<T>,
    /// An eventfd registered with the ring, made on the first
    /// [`pollable_fd`](CompletionDriver::pollable_fd) call; the kernel
    /// signals it for every posted completion.
    eventfd: OnceCell<OwnedFd>,
}
impl<T> IoDriver<T> {
    pub fn new(entries: u32) -> io::Result<Self> {
        crate::driver::check_entries(entries)?;
        let ring = IoUring::new(entries)?;
        if !ring.params().is_feature_nodrop() {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "exact-once I/O requires IORING_FEAT_NODROP",
            ));
        }
        Ok(Self {
            ring,
            ledger: Ledger::new(),
            eventfd: OnceCell::new(),
        })
    }
    pub fn pending(&self) -> usize {
        self.ledger.requests.len()
    }
    pub fn submit(&mut self, request: Request<T>) -> Result<RequestId, (io::Error, Request<T>)> {
        if request.buffer.len() > u32::MAX as usize {
            return Err((
                io::Error::new(io::ErrorKind::InvalidInput, "I/O buffer exceeds u32 length"),
                request,
            ));
        }
        // Check/flush the queue before transferring ownership. On failure the
        // caller receives its file, allocation and continuation unchanged.
        if self.ring.submission().is_full() {
            if let Err(e) = self.ring.submit() {
                return Err((e, request));
            }
            if self.ring.submission().is_full() {
                return Err((
                    io::Error::new(io::ErrorKind::WouldBlock, "I/O submission queue is full"),
                    request,
                ));
            }
        }
        let id = self.ledger.insert(request)?;
        let owned = self.ledger.requests.get_mut(&id).unwrap();
        let len = owned.buffer.len() as u32;
        let entry = match owned.operation {
            Operation::Read => opcode::Read::new(
                types::Fd(owned.file.as_raw_fd()),
                owned.buffer.as_mut_ptr(),
                len,
            )
            .offset(owned.offset)
            .build(),
            Operation::Write => opcode::Write::new(
                types::Fd(owned.file.as_raw_fd()),
                owned.buffer.as_ptr(),
                len,
            )
            .offset(owned.offset)
            .build(),
        }
        .user_data(id.0);
        // SAFETY: owned is installed in the table before publication. Its file
        // and Vec allocation remain alive and inaccessible to users until CQE.
        if unsafe { self.ring.submission().push(&entry) }.is_err() {
            let request = self.ledger.requests.remove(&id).unwrap();
            return Err((
                io::Error::new(io::ErrorKind::WouldBlock, "I/O submission queue is full"),
                request,
            ));
        }
        self.flush_for_outside_loop();
        Ok(id)
    }
    /// With an outside loop waiting on the eventfd, nothing else would hand
    /// queued entries to the kernel before it waits: submit them now. If
    /// that fails the entries stay queued, and the eventfd is signalled so
    /// the loop's next `poll` submits them again and reports the error.
    fn flush_for_outside_loop(&mut self) {
        let Some(fd) = self.eventfd.get() else {
            return;
        };
        if self.ring.submit().is_err() || !self.ring.submission().is_empty() {
            signal(fd);
        }
    }
    fn push(&mut self, entry: &squeue::Entry) -> io::Result<()> {
        if self.ring.submission().is_full() {
            self.ring.submit()?;
        }
        // SAFETY: cancellation entries contain only IDs, no borrowed pointers.
        unsafe { self.ring.submission().push(entry) }
            .map_err(|_| io::Error::new(io::ErrorKind::WouldBlock, "I/O submission queue is full"))
    }
    pub fn cancel(&mut self, id: RequestId) -> io::Result<bool> {
        if !self.ledger.requests.contains_key(&id) || self.ledger.cancel_requested.contains(&id) {
            return Ok(false);
        }
        let entry = opcode::AsyncCancel::new(id.0)
            .build()
            .user_data(id.0 | CANCEL_BIT);
        self.push(&entry)?;
        self.ledger.cancellations.insert(id);
        self.ledger.cancel_requested.insert(id);
        self.flush_for_outside_loop();
        Ok(true)
    }
    pub fn cancel_all(&mut self) -> io::Result<()> {
        for id in self.ledger.requests.keys().copied().collect::<Vec<_>>() {
            self.cancel(id)?;
        }
        Ok(())
    }
    /// The ring's eventfd, made and registered on first use.
    pub fn eventfd(&self) -> io::Result<BorrowedFd<'_>> {
        if let Some(fd) = self.eventfd.get() {
            return Ok(fd.as_fd());
        }
        // SAFETY: eventfd returns a new descriptor or -1.
        let raw = unsafe { libc::eventfd(0, libc::EFD_CLOEXEC | libc::EFD_NONBLOCK) };
        if raw < 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `raw` is a fresh descriptor this driver now owns.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        self.ring.submitter().register_eventfd(fd.as_raw_fd())?;
        // Completions posted before registration never signal it, so the
        // first wait returns at once; a spurious wake-up only costs the
        // outside loop one empty `poll(false)`.
        signal(&fd);
        Ok(self.eventfd.get_or_init(|| fd).as_fd())
    }
    pub fn poll(&mut self, wait: bool) -> Result<Vec<Completion<T>>, PollError<T>> {
        if let Some(fd) = self.eventfd.get() {
            // Reset the counter before harvesting, so a completion posted
            // after this point signals the descriptor again.
            drain(fd);
        }
        let wait = usize::from(
            wait && (!self.ledger.requests.is_empty() || !self.ledger.cancellations.is_empty()),
        );
        loop {
            match self.ring.submit_and_wait(wait) {
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                result => {
                    result.map_err(|error| PollError {
                        error,
                        completed: vec![],
                    })?;
                    break;
                }
            }
        }
        // A short submit can leave an SQE (including a cancellation)
        // unpublished. Re-arm external pollers even if no CQE is due yet.
        if let Some(fd) = self.eventfd.get()
            && !self.ring.submission().is_empty()
        {
            signal(fd);
        }
        let events = self
            .ring
            .completion()
            .map(|e| (e.user_data(), e.result(), e.flags()))
            .collect::<Vec<_>>();
        self.ledger.harvest(events)
    }
    /// Consume the driver after cancelling and harvesting every request. The
    /// scheduler must resume each returned continuation, including ECANCELED.
    pub fn shutdown(mut self) -> Result<Vec<Completion<T>>, ShutdownError<T, Self>> {
        let ids = self.ledger.requests.keys().copied().collect::<Vec<_>>();
        let mut completed = vec![];
        for id in ids {
            if let Err(error) = self.cancel(id) {
                return Err(ShutdownError {
                    error,
                    completed,
                    driver: Box::new(self),
                });
            }
        }
        while !self.ledger.requests.is_empty() || !self.ledger.cancellations.is_empty() {
            match self.poll(true) {
                Ok(mut batch) => completed.append(&mut batch),
                Err(mut e) => {
                    completed.append(&mut e.completed);
                    return Err(ShutdownError {
                        error: e.error,
                        completed,
                        driver: Box::new(self),
                    });
                }
            }
        }
        Ok(completed)
    }
}
fn signal(fd: &OwnedFd) {
    let one = 1u64.to_ne_bytes();
    // SAFETY: writes 8 bytes from a live buffer to an owned eventfd.
    let _ = unsafe { libc::write(fd.as_raw_fd(), one.as_ptr().cast(), 8) };
}

fn drain(fd: &OwnedFd) {
    let mut counter = [0u8; 8];
    // SAFETY: reads at most 8 bytes into a live buffer from an owned,
    // non-blocking eventfd; EAGAIN (nothing signalled) is ignored.
    let _ = unsafe { libc::read(fd.as_raw_fd(), counter.as_mut_ptr().cast(), 8) };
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
        // Native typed owners will call shutdown explicitly. This defensive
        // path also makes ordinary Rust embedding memory safe on early errors.
        // Defer arbitrary continuation destructors until every other buffer
        // is either returned or quarantined. A panicking destructor must
        // never unwind through a ledger of live kernel pointers.
        let mut retired = Vec::new();
        let cancelled = self.cancel_all().is_ok();
        while !self.ledger.requests.is_empty() {
            match self.poll(cancelled) {
                Ok(mut batch) => retired.append(&mut batch),
                Err(mut e) => {
                    retired.append(&mut e.completed);
                    break;
                }
            }
            // An unsubmitted cancellation may leave a read blocked forever.
            if !cancelled {
                break;
            }
        }
        if !self.ledger.requests.is_empty() {
            std::mem::forget(std::mem::take(&mut self.ledger.requests));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs::File;
    fn request(token: u64) -> Request<u64> {
        Request {
            file: File::open("/dev/null").unwrap(),
            buffer: vec![0; 16],
            continuation: token,
            operation: Operation::Read,
            offset: 0,
        }
    }
    #[test]
    fn completion_owns_resources_exactly_once() {
        let mut ledger = Ledger::new();
        let id = ledger
            .insert(request(42))
            .unwrap_or_else(|_| panic!("insert failed"));
        let completed = ledger.complete(id.0, 3).unwrap().unwrap();
        assert_eq!(completed.request.continuation, 42);
        assert_eq!(completed.request.buffer.len(), 3);
        assert_eq!(completed.result.unwrap(), 3);
        assert!(ledger.complete(id.0, 3).is_err());
    }
    #[test]
    fn cancellation_completion_cannot_release_a_buffer() {
        let mut ledger = Ledger::new();
        let id = ledger
            .insert(request(42))
            .unwrap_or_else(|_| panic!("insert failed"));
        ledger.cancellations.insert(id);
        assert!(ledger.complete(id.0 | CANCEL_BIT, 0).unwrap().is_none());
        assert!(ledger.requests.contains_key(&id));
        let completed = ledger.complete(id.0, -125).unwrap().unwrap();
        assert_eq!(completed.request.continuation, 42);
        assert_eq!(completed.result.unwrap_err().raw_os_error(), Some(125));
    }
    #[test]
    fn eintr_after_cancellation_reads_as_cancelled() {
        let mut ledger = Ledger::new();
        let a = ledger.insert(request(1)).unwrap_or_else(|_| panic!());
        let b = ledger.insert(request(2)).unwrap_or_else(|_| panic!());
        ledger.cancel_requested.insert(a);
        let a = ledger.complete(a.0, -4).unwrap().unwrap();
        assert!(crate::driver::is_cancelled(a.result.as_ref().unwrap_err()));
        // Without a cancellation, EINTR is reported as it is.
        let b = ledger.complete(b.0, -4).unwrap().unwrap();
        assert_eq!(b.result.unwrap_err().raw_os_error(), Some(4));
    }
    #[test]
    fn ids_are_not_reused_after_completion() {
        let mut ledger = Ledger::new();
        let a = ledger.insert(request(1)).unwrap_or_else(|_| panic!());
        ledger.complete(a.0, 0).unwrap();
        let b = ledger.insert(request(2)).unwrap_or_else(|_| panic!());
        assert_ne!(a, b);
        assert!(ledger.complete(a.0, 0).is_err());
        assert!(ledger.requests.contains_key(&b));
    }
    #[test]
    fn failed_batch_keeps_all_harvested_continuations() {
        let mut ledger = Ledger::new();
        let id = ledger.insert(request(42)).unwrap_or_else(|_| panic!());
        let failed = match ledger.harvest([(u64::MAX, 0, 0), (id.0, 3, 0)]) {
            Err(e) => e,
            Ok(_) => panic!("expected batch error"),
        };
        assert_eq!(failed.completed.len(), 1);
        assert_eq!(failed.completed[0].request.continuation, 42);
        assert!(ledger.requests.is_empty());
    }
    #[test]
    fn only_terminal_io_releases_the_continuation_in_either_cancel_order() {
        const IORING_CQE_F_MORE: u32 = 1 << 1;
        for ack_first in [true, false] {
            let mut ledger = Ledger::new();
            let id = ledger.insert(request(42)).unwrap_or_else(|_| panic!());
            ledger.cancellations.insert(id);
            ledger.cancel_requested.insert(id);
            let ack = (id.0 | CANCEL_BIT, -libc::ENOENT, 0);
            let more = (id.0, 3, IORING_CQE_F_MORE);
            if ack_first {
                assert!(ledger.harvest([ack]).unwrap().is_empty());
            }
            assert!(ledger.harvest([more, more]).unwrap().is_empty());
            assert_eq!(ledger.requests[&id].buffer.len(), 16);
            assert!(ledger.cancel_requested.contains(&id));
            let done = ledger.harvest([(id.0, 5, 0)]).unwrap();
            assert_eq!(done.len(), 1);
            assert_eq!(done[0].request.continuation, 42);
            assert_eq!(done[0].request.buffer.len(), 5);
            if !ack_first {
                assert!(ledger.harvest([ack]).unwrap().is_empty());
            }
            assert!(ledger.cancellations.is_empty());
            assert!(ledger.cancel_requested.is_empty());
            assert!(ledger.harvest([more]).is_err());
        }
    }
    fn kernel_driver() -> Option<IoDriver<u64>> {
        match IoDriver::new(8) {
            Ok(driver) => Some(driver),
            Err(e)
                if matches!(
                    e.raw_os_error(),
                    Some(libc::EPERM | libc::ENOSYS | libc::EOPNOTSUPP)
                ) =>
            {
                eprintln!("kernel io_uring validation unavailable: {e}");
                None
            }
            Err(e) => panic!("io_uring setup failed: {e}"),
        }
    }

    #[test]
    fn kernel_partial_submission_shutdown_reclaims_each_owner_once() {
        use std::os::unix::net::UnixStream;
        let Some(mut driver) = kernel_driver() else {
            return;
        };
        let (reader, _writer) = UnixStream::pair().unwrap();
        let mut reads = Vec::new();
        for token in [1, 2] {
            let mut owner = request(token);
            owner.file = File::from(OwnedFd::from(reader.try_clone().unwrap()));
            reads.push(driver.submit(owner).map_err(|(e, _)| e).unwrap());
        }
        // Hand the kernel only the first SQE. Shutdown must also submit
        // and cancel the second one, which still references its owner.
        // SAFETY: both SQEs are live and the signal mask is null.
        let submitted = unsafe {
            driver
                .ring
                .submitter()
                .enter::<libc::sigset_t>(1, 0, 0, None)
        }
        .unwrap();
        assert_eq!(submitted, 1);
        assert_eq!(driver.ring.submission().len(), 1);
        assert!(driver.cancel(reads[0]).unwrap());
        assert_eq!(driver.pending(), 2);
        let mut done = driver.shutdown().unwrap();
        done.sort_by_key(|c| c.request.continuation);
        assert_eq!(done.len(), 2);
        for (c, token) in done.into_iter().zip([1, 2]) {
            assert_eq!(c.request.continuation, token);
            assert!(crate::driver::is_cancelled(&c.result.unwrap_err()));
        }
    }

    #[test]
    fn kernel_cancel_after_completion_reports_no_match_and_keeps_the_result() {
        let Some(mut driver) = kernel_driver() else {
            return;
        };
        let id = driver.submit(request(7)).map_err(|(e, _)| e).unwrap();
        driver.ring.submit_and_wait(1).unwrap();
        // The read completed, but the scheduler has not harvested it yet.
        assert!(driver.cancel(id).unwrap());
        driver.ring.submit_and_wait(2).unwrap();
        let events: Vec<_> = driver
            .ring
            .completion()
            .map(|c| (c.user_data(), c.result(), c.flags()))
            .collect();
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].0, id.0);
        assert_eq!(
            (events[1].0, events[1].1),
            (id.0 | CANCEL_BIT, -libc::ENOENT)
        );
        let done = driver.ledger.harvest(events).unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].request.continuation, 7);
        assert_eq!(done[0].result.as_ref().unwrap(), &0);
        assert!(driver.shutdown().unwrap().is_empty());
    }

    #[test]
    fn kernel_multishot_poll_keeps_its_owner_until_cancelled() {
        use std::{io::Write, os::unix::net::UnixStream};
        let Some(mut driver) = kernel_driver() else {
            return;
        };
        let (reader, mut writer) = UnixStream::pair().unwrap();
        let mut owner = request(42);
        owner.file = File::from(OwnedFd::from(reader));
        let fd = types::Fd(owner.file.as_raw_fd());
        let id = driver
            .ledger
            .insert(owner)
            .unwrap_or_else(|_| panic!("ledger insert"));
        let entry = opcode::PollAdd::new(fd, libc::POLLIN as u32)
            .multi(true)
            .build()
            .user_data(id.0);
        driver.push(&entry).unwrap();
        writer.write_all(b"x").unwrap();
        driver.ring.submit_and_wait(1).unwrap();
        let first = driver.ring.completion().next().unwrap();
        if first.result() == -libc::EINVAL {
            driver
                .ledger
                .complete(first.user_data(), first.result())
                .unwrap();
            eprintln!("kernel lacks multishot poll");
            return;
        }
        assert!(io_uring::cqueue::more(first.flags()));
        assert!(first.result() & i32::from(libc::POLLIN) != 0);
        assert!(
            driver
                .ledger
                .harvest([(first.user_data(), first.result(), first.flags())])
                .unwrap()
                .is_empty()
        );
        assert_eq!(driver.pending(), 1);
        assert!(driver.cancel(id).unwrap());
        assert!(!driver.cancel(id).unwrap());
        let done = driver.shutdown().unwrap();
        assert_eq!(done.len(), 1);
        assert_eq!(done[0].request.continuation, 42);
        assert_eq!(
            done[0].result.as_ref().unwrap_err().raw_os_error(),
            Some(libc::ECANCELED)
        );
    }

    #[test]
    fn kernel_roundtrip_when_available() {
        let Some(mut driver) = kernel_driver() else {
            return;
        };
        let path = std::env::temp_dir().join(format!("vesper-uring-{}", std::process::id()));
        let file = std::fs::OpenOptions::new()
            .create_new(true)
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        driver
            .submit(Request {
                file,
                buffer: b"vesper".to_vec(),
                continuation: 42,
                operation: Operation::Write,
                offset: 0,
            })
            .unwrap_or_else(|_| panic!("write submission failed"));
        let mut writes = driver.poll(true).unwrap();
        let written = writes.pop().unwrap();
        assert_eq!(written.result.unwrap(), 6);
        driver
            .submit(Request {
                file: written.request.file,
                buffer: vec![0; 16],
                continuation: written.request.continuation,
                operation: Operation::Read,
                offset: 0,
            })
            .unwrap_or_else(|_| panic!("read submission failed"));
        let mut reads = driver.poll(true).unwrap();
        let read = reads.pop().unwrap();
        assert_eq!(read.request.buffer, b"vesper");
        assert_eq!(read.request.continuation, 42);
        assert_eq!(driver.pending(), 0);
        assert!(driver.shutdown().unwrap().is_empty());
        std::fs::remove_file(path).unwrap();
    }
}
