//! One admitted Linux read batch per Pulse worker. The host supplies offsets
//! in reaper order and takes the abort projection while reads are in flight.
//! Only terminal read CQEs advance the generated reaper.
use super::PulseEntry;
use crate::check::fission::admission::Admission;
use io_uring::{IoUring, opcode, types};
use std::{
    io,
    os::fd::{AsRawFd, OwnedFd},
    ptr::NonNull,
    task::Poll,
};
use vesper_fiber_abi::escrow::ReapToken;

const CANCEL: u64 = 1 << 63;
const EVENTS_PER_READ: u32 = 2;
pub const PAGE_BYTES: usize = 4096;

// Fixed-buffer reads pin these anonymous pages independently of the
// mapping. On teardown the kernel drops the pins after the last I/O. No
// allocator can reuse a still-pinned page through its old virtual address.
struct Pages(NonNull<u8>, usize);

impl Pages {
    fn new(bytes: usize) -> io::Result<Self> {
        // SAFETY: a fresh anonymous mapping, with no requested address.
        let p = unsafe {
            libc::mmap(
                std::ptr::null_mut(),
                bytes,
                libc::PROT_READ | libc::PROT_WRITE,
                libc::MAP_PRIVATE | libc::MAP_ANONYMOUS,
                -1,
                0,
            )
        };
        if p == libc::MAP_FAILED {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(
            NonNull::new(p.cast()).ok_or_else(|| io::Error::other("null mapping"))?,
            bytes,
        ))
    }

    fn page(&self, index: usize) -> *mut u8 {
        self.0.as_ptr().wrapping_add(index * PAGE_BYTES)
    }
}

impl Drop for Pages {
    fn drop(&mut self) {
        // SAFETY: exactly the mapping returned by Pages::new.
        unsafe {
            libc::munmap(self.0.as_ptr().cast(), self.1);
        }
    }
}

#[derive(Default)]
struct Slot {
    result: Option<i32>,
    cancelling: bool,
}

pub struct PulseReads<L> {
    ring: IoUring,
    pages: Pages,
    file: OwnedFd,
    worker: PulseEntry<L>,
    slots: Vec<Slot>,
    active: usize,
    remaining: usize,
    acks: usize,
    token: Option<ReapToken>,
    poisoned: bool,
}

impl<L> PulseReads<L> {
    /// Reserve an independent device-page budget in addition to the worker's
    /// inline captures. The file is held until the ring closes.
    pub fn new(worker: PulseEntry<L>, file: OwnedFd, slots: u16, budget: u64) -> io::Result<Self> {
        if slots == 0 || worker.pending() != 0 {
            return Err(io::Error::other(
                "expected a fresh worker and nonempty batch",
            ));
        }
        Admission::prove(slots.into(), PAGE_BYTES as u64, budget).map_err(io::Error::other)?;
        let ring = IoUring::new(u32::from(slots) * EVENTS_PER_READ)?;
        if !ring.params().is_feature_nodrop() {
            return Err(io::Error::other("Pulse requires IORING_FEAT_NODROP"));
        }
        let pages = Pages::new(usize::from(slots) * PAGE_BYTES)?;
        let buffers: Vec<_> = (0..usize::from(slots))
            .map(|i| libc::iovec {
                iov_base: pages.page(i).cast(),
                iov_len: PAGE_BYTES,
            })
            .collect();
        // SAFETY: disjoint, page-aligned ranges. The ring drops before pages.
        unsafe {
            ring.submitter().register_buffers(&buffers)?;
        }
        Ok(Self {
            ring,
            pages,
            file,
            worker,
            slots: (0..slots).map(|_| Slot::default()).collect(),
            active: 0,
            remaining: 0,
            acks: 0,
            token: None,
            poisoned: false,
        })
    }

    fn submit(&mut self, args: &[u64], offsets: &[u64]) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::other("quarantined batch"));
        }
        if self.remaining != 0 || self.acks != 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        // Reject invalid calls before consuming input, even on a pipe.
        self.worker.arguments(args).map_err(io::Error::other)?;
        if offsets.is_empty() || offsets.len() > self.slots.len() {
            return Err(io::ErrorKind::InvalidInput.into());
        }
        self.poisoned = true;
        self.active = offsets.len();
        self.remaining = offsets.len();
        for (i, &offset) in offsets.iter().enumerate() {
            self.slots[i] = Slot::default();
            let op = opcode::ReadFixed::new(
                types::Fd(self.file.as_raw_fd()),
                self.pages.page(i),
                PAGE_BYTES as u32,
                i as u16,
            )
            .offset(offset)
            .build()
            .user_data(i as u64);
            // SAFETY: one exclusive registered page per outstanding read.
            unsafe {
                self.ring.submission().push(&op).map_err(io::Error::other)?;
            }
        }
        self.flush()?;
        self.poisoned = false;
        Ok(())
    }

    fn flush(&mut self) -> io::Result<()> {
        while !self.ring.submission().is_empty() {
            if self.ring.submit()? == 0 {
                return Err(io::ErrorKind::WriteZero.into());
            }
        }
        Ok(())
    }

    /// Submit before entering the cancellation handler. The arguments must
    /// select a detaching cut with exactly one ticket per offset. A protocol
    /// mismatch or submission failure quarantines this batch until teardown.
    pub fn start(&mut self, args: &[u64], offsets: &[u64]) -> io::Result<u64> {
        self.submit(args, offsets)?;
        self.poisoned = true;
        let (value, token) = self
            .worker
            .run(args)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("no worker cell"))?;
        self.token = Some(
            token
                .filter(|t| t.operations() == self.active)
                .ok_or_else(|| io::Error::other("read batch does not match detached tickets"))?,
        );
        self.poisoned = false;
        Ok(value)
    }

    /// Normal projection. Wait for the entire batch before allowing the
    /// worker to claim its loans. Propagate read failures without resuming.
    pub fn read_and_claim(&mut self, args: &[u64], offsets: &[u64]) -> io::Result<u64> {
        self.submit(args, offsets)?;
        while self.poll(true)?.is_pending() {}
        for i in 0..self.active {
            self.page(i)?;
        }
        self.poisoned = true;
        let (value, ticket) = self
            .worker
            .run(args)
            .map_err(io::Error::other)?
            .ok_or_else(|| io::Error::other("no worker cell"))?;
        if let Some(ticket) = ticket {
            // A caller selected the wrong projection. Still reap the
            // completed batch before reporting the protocol error.
            if ticket.operations() == self.active {
                for (i, slot) in self.slots[..self.active].iter().enumerate() {
                    if !ticket.complete_at(i, slot.result.unwrap() as u64) {
                        return Err(io::Error::other("invalid completed ticket"));
                    }
                }
                self.poisoned = self.worker.poll_one() != Some(Poll::Ready(()));
            }
            return Err(io::Error::other("expected a normal claim"));
        }
        self.poisoned = false;
        Ok(value)
    }

    /// Asking for cancellation never gives the CPU custody of the page.
    pub fn cancel(&mut self) -> io::Result<()> {
        if self.poisoned {
            return Err(io::Error::other("quarantined batch"));
        }
        for (i, slot) in self.slots[..self.active].iter_mut().enumerate() {
            if slot.result.is_some() || slot.cancelling {
                continue;
            }
            let op = opcode::AsyncCancel::new(i as u64)
                .build()
                .user_data(CANCEL | i as u64);
            // SAFETY: the cancel entry contains only an outstanding request ID.
            unsafe {
                self.ring.submission().push(&op).map_err(io::Error::other)?;
            }
            slot.cancelling = true;
            self.acks += 1;
        }
        self.flush()
    }

    /// Orderly shutdown drains both kinds of CQE and runs pending cleanup.
    /// Dropping without shutdown only closes the ring and releases mappings.
    pub fn shutdown(mut self) -> io::Result<()> {
        self.cancel()?;
        while self.poll(true)?.is_pending() {}
        Ok(())
    }

    /// Consume at most one CQE. Drain cancellation replies before reusing IDs.
    pub fn poll(&mut self, wait: bool) -> io::Result<Poll<()>> {
        if self.poisoned {
            return Err(io::Error::other("quarantined batch"));
        }
        if self.remaining == 0 && self.acks == 0 {
            return Ok(Poll::Ready(()));
        }
        self.ring.submit_and_wait(usize::from(wait))?;
        let Some(event) = self.ring.completion().next() else {
            return Ok(Poll::Pending);
        };
        self.poisoned = true;
        let tag = event.user_data();
        let i = (tag & !CANCEL) as usize;
        let slot = self.slots[..self.active]
            .get_mut(i)
            .ok_or_else(|| io::Error::other("unknown read"))?;
        if tag & CANCEL != 0 {
            if !std::mem::take(&mut slot.cancelling) {
                return Err(io::Error::other("unexpected cancel reply"));
            }
            self.acks -= 1;
        } else {
            let result = event.result();
            if result > PAGE_BYTES as i32
                || slot.result.is_some()
                || self
                    .token
                    .as_ref()
                    .is_some_and(|t| !t.complete_at(i, result as u64))
            {
                return Err(io::Error::other("invalid terminal read"));
            }
            slot.result = Some(result);
            self.remaining -= 1;
            if self.remaining == 0 && self.token.is_some() {
                if self.worker.poll_one() != Some(Poll::Ready(())) {
                    return Err(io::Error::other("generated reaper did not finish"));
                }
                self.token = None;
            }
        }
        self.poisoned = false;
        Ok(if self.remaining == 0 && self.acks == 0 {
            Poll::Ready(())
        } else {
            Poll::Pending
        })
    }

    /// Expose only initialized bytes, after every read and the generated step.
    pub fn page(&self, index: usize) -> io::Result<&[u8]> {
        if self.poisoned || self.remaining != 0 || self.acks != 0 {
            return Err(io::ErrorKind::WouldBlock.into());
        }
        let result = self.slots[..self.active]
            .get(index)
            .and_then(|s| s.result)
            .ok_or(io::ErrorKind::InvalidInput)?;
        if result < 0 {
            return Err(io::Error::from_raw_os_error(-result));
        }
        // SAFETY: terminal CQE checked the length. A new submission needs &mut self.
        Ok(unsafe { std::slice::from_raw_parts(self.pages.page(index), result as usize) })
    }
}
