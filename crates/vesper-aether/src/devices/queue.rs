//! The virtqueue engine behind the MMIO transport: split (virtio-v1.2 §2.7)
//! and packed (§2.8) rings over [`GuestMemory`], with the ring features of
//! §6: indirect descriptors (`VIRTIO_F_INDIRECT_DESC`, §2.7.5.3 / §2.8.19),
//! used-buffer notification suppression with and without
//! `VIRTIO_F_EVENT_IDX` (§2.7.7, §2.7.10, §2.8.10), in-order batched
//! completion (`VIRTIO_F_IN_ORDER`, §2.7.9 / §2.8.20) and the bounded capture
//! that `VIRTIO_F_NOTIFICATION_DATA` (§2.9) permits.
//!
//! Every descriptor, available-ring entry and indirect table is read from
//! guest memory exactly once, and the device-readable bytes of a chain are
//! copied out once at capture, so a racing guest cannot change a chain
//! between validation and use (no double fetch). Nothing is committed to the
//! queue state until the whole chain has been validated. Chains complete in
//! the order they were captured.
//!
//! Policy beyond the specification, stated so it is not mistaken for it:
//! zero-length buffers are rejected; an indirect descriptor must be the only
//! descriptor of its chain (which is how drivers use it); packed buffer ids
//! must be below the queue size. With `IN_ORDER`, completions are batched
//! into one used entry only while every earlier buffer of the batch was
//! written to its full device-writable length, because a driver infers the
//! lengths of the skipped entries (Linux uses the full length); a partially
//! written buffer always gets its own entry.
#![forbid(unsafe_code)]

use super::mmio::DeviceError;
use crate::guest_mem::GuestMemory;
use crate::virtio::{
    DESC_FLAGS_OFFSET, DESC_ID_OFFSET, DESC_LEN_OFFSET, DESCRIPTOR_BYTES, FLAG_AVAIL, FLAG_USED,
    FLAG_WRITE, PACKED_WRAP_SHIFT, QueueError, QueueLimits,
};
use std::collections::VecDeque;

// The Rust walks the port replaced, for the tests (SH6 lane 14, #1409).
#[cfg(test)]
mod reference;

pub const VIRTIO_F_INDIRECT_DESC: u64 = 1 << 28;
pub const VIRTIO_F_EVENT_IDX: u64 = 1 << 29;
pub const VIRTIO_F_IN_ORDER: u64 = 1 << 35;
pub const VIRTIO_F_NOTIFICATION_DATA: u64 = 1 << 38;
/// Split `avail.flags`: the driver does not want used-buffer notifications.
pub const VIRTQ_AVAIL_F_NO_INTERRUPT: u16 = 1;
/// Packed event suppression `flags` values (§2.8.10).
pub const RING_EVENT_FLAGS_ENABLE: u16 = 0;
pub const RING_EVENT_FLAGS_DISABLE: u16 = 1;
pub const RING_EVENT_FLAGS_DESC: u16 = 2;
/// Largest queue size either format allows.
pub const MAX_QUEUE_SIZE: u16 = 32768;
const DESC: u64 = DESCRIPTOR_BYTES as u64;
/// Descriptor table alignment (§2.7 table, §2.8.10).
const DESC_ALIGN: u64 = 16;
/// Split rings (§2.7.6, §2.7.8): `flags` then `idx` (LE u16 each), the
/// entries, then the trailing event index (`used_event` / `avail_event`).
const SPLIT_IDX_OFFSET: u64 = 2;
const SPLIT_RING_HEADER_BYTES: u64 = 4;
const SPLIT_AVAIL_ENTRY_BYTES: u64 = 2;
/// `struct virtq_used_elem`: `id` (LE u32), then `len` (LE u32).
const SPLIT_USED_ELEM_BYTES: u64 = 8;
const USED_ELEM_LEN_OFFSET: usize = 4;
const SPLIT_EVENT_BYTES: u64 = 2;
const SPLIT_DRIVER_ALIGN: u64 = 2;
const SPLIT_DEVICE_ALIGN: u64 = 4;
/// `struct pvirtq_event_suppress` (§2.8.10): `off_wrap`, then `flags`.
const PACKED_EVENT_BYTES: u64 = 4;
const PACKED_EVENT_FLAGS_OFFSET: u64 = 2;
const PACKED_EVENT_ALIGN: u64 = 4;
/// A packed position in `NOTIFICATION_DATA` and `off_wrap`: the offset in
/// the low 15 bits, the wrap counter in bit 15.
const PACKED_OFF_MASK: u16 = 0x7fff;
const PACKED_WRAP_BIT: u16 = 0x8000;
/// `busy` holds two maps of `size` bytes: `id_busy`, then `desc_busy`.
const BUSY_MAPS: usize = 2;
/// The walks' `hint` argument without a notification hint.
const NO_HINT: u64 = 0;

/// The Vesper walks' answer and output words (`vq_split_walk`,
/// `vq_packed_walk`): a header, four words per buffer, then (split) the
/// descriptor indices.
mod walk {
    /// Answers: nothing available, the ring holds more than the
    /// notification announced (split); otherwise `out` holds a chain.
    pub const NOTHING: u64 = 0;
    pub const HINT_MISMATCH: u64 = 1;
    pub const ID: usize = 0;
    pub const INDIRECT: usize = 1;
    pub const BUFFERS: usize = 2;
    pub const TOTAL: usize = 3;
    pub const WRITABLE: usize = 4;
    /// Split: the descriptor count; packed: the ring slots used.
    pub const DESCRIPTORS_OR_SLOTS: usize = 6;
    /// Packed: the next available position.
    pub const NEXT: usize = 7;
    pub const HEADER_WORDS: usize = 8;
    /// A buffer's words: `gpa`, `len`, `writable`, `tag`.
    pub const WORDS_PER_BUFFER: usize = 4;
    pub const BUF_GPA: usize = 0;
    pub const BUF_LEN: usize = 1;
    pub const BUF_WRITABLE: usize = 2;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RingFormat {
    Split,
    Packed,
}

/// The ring features a queue runs with (negotiated by the transport).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RingFeatures {
    pub indirect: bool,
    pub event_idx: bool,
    pub in_order: bool,
}
impl RingFeatures {
    pub fn from_bits(features: u64) -> Self {
        Self {
            indirect: features & VIRTIO_F_INDIRECT_DESC != 0,
            event_idx: features & VIRTIO_F_EVENT_IDX != 0,
            in_order: features & VIRTIO_F_IN_ORDER != 0,
        }
    }
}

/// Where a queue's three areas live in guest memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RingLayout {
    pub format: RingFormat,
    pub size: u16,
    pub desc: u64,
    pub driver: u64,
    pub device: u64,
}
impl RingLayout {
    /// Bytes of the descriptor, driver and device areas (§2.7, §2.8).
    pub fn area_bytes(format: RingFormat, size: u16) -> (u64, u64, u64) {
        let n = u64::from(size);
        match format {
            // used_event / avail_event are always reserved (6 = flags, idx, event).
            RingFormat::Split => (
                DESC * n,
                SPLIT_RING_HEADER_BYTES + SPLIT_AVAIL_ENTRY_BYTES * n + SPLIT_EVENT_BYTES,
                SPLIT_RING_HEADER_BYTES + SPLIT_USED_ELEM_BYTES * n + SPLIT_EVENT_BYTES,
            ),
            RingFormat::Packed => (DESC * n, PACKED_EVENT_BYTES, PACKED_EVENT_BYTES),
        }
    }
    /// Size, alignment (§2.7 table, §2.8.10) and placement in guest RAM.
    pub fn validate(&self, memory: &GuestMemory) -> Result<(), QueueError> {
        if self.size == 0
            || self.size > MAX_QUEUE_SIZE
            || (self.format == RingFormat::Split && !self.size.is_power_of_two())
        {
            return Err(QueueError::InvalidQueueSize);
        }
        let (d, dr, dv) = Self::area_bytes(self.format, self.size);
        let (driver_align, device_align) = match self.format {
            RingFormat::Split => (SPLIT_DRIVER_ALIGN, SPLIT_DEVICE_ALIGN),
            RingFormat::Packed => (PACKED_EVENT_ALIGN, PACKED_EVENT_ALIGN),
        };
        if !self.desc.is_multiple_of(DESC_ALIGN)
            || !self.driver.is_multiple_of(driver_align)
            || !self.device.is_multiple_of(device_align)
        {
            return Err(QueueError::RingLength);
        }
        if !memory.contains(self.desc, d)
            || !memory.contains(self.driver, dr)
            || !memory.contains(self.device, dv)
        {
            return Err(QueueError::UnauthorizedRange);
        }
        Ok(())
    }
}

/// `NOTIFICATION_DATA`: where the driver says its next available descriptor
/// is. The device captures no chain at or beyond it in this pass.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AvailHint {
    Split { next_idx: u16 },
    Packed { next_off: u16, next_wrap: bool },
}

/// One guest buffer of a captured chain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Buffer {
    pub gpa: u64,
    pub len: u32,
    pub writable: bool,
}

/// A captured, validated chain with its driver-readable bytes copied out
/// once. A non-Clone owner: its only exits are [`super::mmio::QueueIo::complete`]
/// and handing it back with `unpop`.
///
/// ```compile_fail
/// use vesper_aether::devices::queue::Chain;
/// fn duplicate(c: &Chain) -> Chain { c.clone() }
/// ```
#[must_use = "complete the chain or hand it back with QueueIo::unpop"]
#[derive(Debug)]
pub struct Chain {
    origin: u64,
    seq: u64,
    id: u16,
    slots: u16,
    indirect: bool,
    buffers: Vec<Buffer>,
    readable: Vec<u8>,
    writable_len: u64,
}
impl Chain {
    /// The driver-readable part of the chain, concatenated.
    pub fn readable(&self) -> &[u8] {
        &self.readable
    }
    /// Total bytes of the device-writable part.
    pub fn writable_len(&self) -> u64 {
        self.writable_len
    }
    /// Split: the head descriptor index. Packed: the buffer id.
    pub fn buffer_id(&self) -> u16 {
        self.id
    }
    /// The buffers, in chain order (from the indirect table if indirect).
    pub fn buffers(&self) -> &[Buffer] {
        &self.buffers
    }
    pub fn is_indirect(&self) -> bool {
        self.indirect
    }
}

/// Why [`VirtQueue::complete`] failed.
#[derive(Debug)]
pub enum CompleteError {
    /// The chain is not this queue's oldest, or `written` is too long; the
    /// chain is handed back and nothing changed.
    Rejected(QueueError, Chain),
    /// Writing the used ring failed after the chain was retired.
    Device(DeviceError),
}

/// Per-queue counters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct QueueStats {
    pub chains: u64,
    pub indirect_chains: u64,
    /// Used entries (split) or used descriptors (packed) written.
    pub used_entries: u64,
    /// Buffers completed without an entry of their own (IN_ORDER batching).
    pub batched: u64,
    pub interrupts_suppressed: u64,
    /// Split: the available ring held more than a `NOTIFICATION_DATA` value
    /// announced (counted once per notification).
    pub hint_mismatches: u64,
    /// Packed driver event flags that are reserved (or DESC without
    /// EVENT_IDX); treated as ENABLE.
    pub invalid_event_flags: u64,
}

#[derive(Debug)]
struct InFlight {
    seq: u64,
    id: u16,
    slots: u16,
    writable_len: u64,
    descriptors: Vec<u16>,
}
#[derive(Clone, Copy, Debug)]
struct Done {
    id: u16,
    slots: u16,
    written: u32,
    full: bool,
}

/// Device side of one virtqueue.
#[derive(Debug)]
pub struct VirtQueue {
    origin: u64,
    layout: RingLayout,
    features: RingFeatures,
    limits: QueueLimits,
    next_seq: u64,
    in_flight: VecDeque<InFlight>,
    /// `id_busy` (buffer ids in flight) then `desc_busy` (split
    /// descriptors in flight), one byte per entry: `size * 2` bytes.
    busy: Vec<u8>,
    batch: Vec<Done>,
    stats: QueueStats,
    // Split state.
    last_avail: u16,
    used_idx: u16,
    signalled_used: u16,
    // Packed state: (index, wrap counter).
    avail: (u16, bool),
    used: (u16, bool),
    signalled: (u16, bool),
    occupied: usize,
    /// The Vesper walk's output words (`vq_split_walk`):
    /// `8 + 4 * max_chain_descriptors + size`.
    walk_out: Vec<u64>,
}

fn origin() -> u64 {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `vring_need_event` (§2.7.10): true if `event` lies in `[old, new)`
/// modulo 2^16, i.e. the used index moved past the driver's event index.
pub fn vring_need_event(event: u16, new: u16, old: u16) -> bool {
    new.wrapping_sub(event).wrapping_sub(1) < new.wrapping_sub(old)
}

impl VirtQueue {
    pub fn new(
        layout: RingLayout,
        features: RingFeatures,
        limits: QueueLimits,
        memory: &GuestMemory,
    ) -> Result<Self, QueueError> {
        layout.validate(memory)?;
        let size = usize::from(layout.size);
        Ok(Self {
            origin: origin(),
            layout,
            features,
            limits,
            next_seq: 0,
            in_flight: VecDeque::new(),
            busy: vec![0; BUSY_MAPS * size],
            batch: Vec::new(),
            stats: QueueStats::default(),
            last_avail: 0,
            used_idx: 0,
            signalled_used: 0,
            avail: (0, true),
            used: (0, true),
            signalled: (0, true),
            occupied: 0,
            walk_out: vec![
                0;
                walk::HEADER_WORDS
                    + walk::WORDS_PER_BUFFER * limits.max_chain_descriptors
                    + size
            ],
        })
    }
    pub fn layout(&self) -> RingLayout {
        self.layout
    }
    pub fn features(&self) -> RingFeatures {
        self.features
    }
    pub fn stats(&self) -> QueueStats {
        self.stats
    }
    pub fn in_flight(&self) -> usize {
        self.in_flight.len()
    }
    /// Validates a `NOTIFICATION_DATA` value for this queue's format.
    pub fn hint_from_data(&self, data: u16) -> Result<AvailHint, QueueError> {
        Ok(match self.layout.format {
            RingFormat::Split => AvailHint::Split { next_idx: data },
            RingFormat::Packed => {
                let next_off = data & PACKED_OFF_MASK;
                if next_off >= self.layout.size {
                    return Err(QueueError::InvalidNotification);
                }
                AvailHint::Packed {
                    next_off,
                    next_wrap: data & PACKED_WRAP_BIT != 0,
                }
            }
        })
    }

    /// Captures the next available chain, if any. `Ok(None)`: nothing (more)
    /// is available, the ring is full, or the hint bound was reached. On an
    /// error nothing was committed and the queue is unchanged.
    pub fn capture(
        &mut self,
        memory: &GuestMemory,
        hint: Option<AvailHint>,
    ) -> Result<Option<Chain>, QueueError> {
        self.capture_port(memory, hint)
    }

    /// [`Self::capture`] through the Vesper walks (`vesper/virtqueue/src/lib.ves`):
    /// Vesper reads the rings and validates the chain, Rust copies the
    /// readable bytes out and commits.
    fn capture_port(
        &mut self,
        memory: &GuestMemory,
        hint: Option<AvailHint>,
    ) -> Result<Option<Chain>, QueueError> {
        let (mem, regions) = memory.port_view();
        let size = self.layout.size;
        let limits = (
            self.limits.max_chain_descriptors as u64,
            self.limits.max_chain_bytes,
            self.limits.max_work as u64,
        );
        let indirect_ok = u64::from(self.features.indirect);
        let status = match self.layout.format {
            RingFormat::Split => {
                let hint = match hint {
                    Some(AvailHint::Split { next_idx }) => u64::from(next_idx) + 1,
                    _ => NO_HINT,
                };
                crate::binding::vq_split_walk(
                    mem,
                    regions,
                    &self.busy,
                    self.layout.desc,
                    self.layout.driver,
                    u64::from(size),
                    u64::from(self.last_avail),
                    hint,
                    indirect_ok,
                    limits.0,
                    limits.1,
                    limits.2,
                    &mut self.walk_out,
                )
            }
            RingFormat::Packed => {
                let hint = match hint {
                    Some(AvailHint::Packed {
                        next_off,
                        next_wrap,
                    }) => 1 + (u64::from(next_off) | u64::from(next_wrap) << PACKED_WRAP_SHIFT),
                    _ => NO_HINT,
                };
                crate::binding::vq_packed_walk(
                    mem,
                    regions,
                    &self.busy[..usize::from(size)],
                    self.layout.desc,
                    u64::from(size),
                    u64::from(self.avail.0),
                    u64::from(self.avail.1),
                    self.occupied as u64,
                    hint,
                    indirect_ok,
                    limits.0,
                    limits.1,
                    limits.2,
                    &mut self.walk_out,
                )
            }
        }
        .map_err(QueueError::from)?;
        match status {
            walk::NOTHING => return Ok(None),
            walk::HINT_MISMATCH => {
                self.stats.hint_mismatches += 1;
                return Ok(None);
            }
            _ => {}
        }
        let out = &self.walk_out;
        let (id, indirect, count) = (
            out[walk::ID] as u16,
            out[walk::INDIRECT] != 0,
            out[walk::BUFFERS] as usize,
        );
        let writable_len = out[walk::WRITABLE];
        let mut buffers = Vec::with_capacity(count);
        let mut readable = Vec::with_capacity((out[walk::TOTAL] - writable_len) as usize);
        let buffer_words = walk::HEADER_WORDS..walk::HEADER_WORDS + walk::WORDS_PER_BUFFER * count;
        for w in out[buffer_words]
            .as_chunks::<{ walk::WORDS_PER_BUFFER }>()
            .0
        {
            let b = Buffer {
                gpa: w[walk::BUF_GPA],
                len: w[walk::BUF_LEN] as u32,
                writable: w[walk::BUF_WRITABLE] != 0,
            };
            if !b.writable {
                // Single fetch: the walk checked the range, and the bytes
                // are copied out once, here.
                let at = readable.len();
                readable.resize(at + b.len as usize, 0);
                memory
                    .read(b.gpa, &mut readable[at..])
                    .map_err(|_| QueueError::UnauthorizedRange)?;
            }
            buffers.push(b);
        }
        let chain = match self.layout.format {
            RingFormat::Split => {
                let descs =
                    walk::HEADER_WORDS + walk::WORDS_PER_BUFFER * self.limits.max_chain_descriptors;
                let descriptors: Vec<u16> = out
                    [descs..descs + out[walk::DESCRIPTORS_OR_SLOTS] as usize]
                    .iter()
                    .map(|&i| i as u16)
                    .collect();
                for &i in &descriptors {
                    self.busy[usize::from(size) + usize::from(i)] = 1;
                }
                self.busy[usize::from(id)] = 1;
                self.last_avail = self.last_avail.wrapping_add(1);
                self.commit_parts(
                    id,
                    1,
                    indirect,
                    buffers,
                    readable,
                    writable_len,
                    descriptors,
                )
            }
            RingFormat::Packed => {
                let (slots, next) = (out[walk::DESCRIPTORS_OR_SLOTS] as u16, out[walk::NEXT]);
                self.busy[usize::from(id)] = 1;
                self.occupied += usize::from(slots);
                self.avail = (next as u16, next & (1 << PACKED_WRAP_SHIFT) != 0);
                self.commit_parts(
                    id,
                    slots,
                    indirect,
                    buffers,
                    readable,
                    writable_len,
                    Vec::new(),
                )
            }
        };
        Ok(Some(chain))
    }

    fn advance(&self, (index, wrap): (u16, bool), by: u16) -> (u16, bool) {
        let next = u32::from(index) + u32::from(by);
        let size = u32::from(self.layout.size);
        if next >= size {
            ((next - size) as u16, !wrap)
        } else {
            (next as u16, wrap)
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn commit_parts(
        &mut self,
        id: u16,
        slots: u16,
        indirect: bool,
        buffers: Vec<Buffer>,
        readable: Vec<u8>,
        writable_len: u64,
        descriptors: Vec<u16>,
    ) -> Chain {
        let seq = self.next_seq;
        self.next_seq += 1;
        self.stats.chains += 1;
        if indirect {
            self.stats.indirect_chains += 1;
        }
        self.in_flight.push_back(InFlight {
            seq,
            id,
            slots,
            writable_len,
            descriptors,
        });
        Chain {
            origin: self.origin,
            seq,
            id,
            slots,
            indirect,
            buffers,
            readable,
            writable_len,
        }
    }

    /// Checks that `chain` is this queue's oldest in-flight chain and that
    /// `written` fits it. Changes nothing.
    pub fn check_completion(&self, chain: &Chain, written: u32) -> Result<(), QueueError> {
        if chain.origin != self.origin {
            return Err(QueueError::ForeignLease);
        }
        let front = self.in_flight.front().ok_or(QueueError::StaleLease)?;
        if front.seq != chain.seq {
            return Err(if self.in_flight.iter().any(|f| f.seq == chain.seq) {
                QueueError::CompletionOrder
            } else {
                QueueError::StaleLease
            });
        }
        if front.id != chain.id || front.slots != chain.slots {
            return Err(QueueError::StaleLease);
        }
        if u64::from(written) > front.writable_len {
            return Err(QueueError::InvalidWrittenLength);
        }
        Ok(())
    }

    /// Retires the oldest chain with `written` device-written bytes and
    /// publishes its used entry (deferred into a batch under `IN_ORDER`).
    /// The caller has already scattered the bytes into the chain's buffers.
    /// A chain that fails [`VirtQueue::check_completion`] is handed back
    /// with the queue unchanged.
    pub fn complete(
        &mut self,
        memory: &mut GuestMemory,
        chain: Chain,
        written: u32,
    ) -> Result<(), CompleteError> {
        if let Err(e) = self.check_completion(&chain, written) {
            return Err(CompleteError::Rejected(e, chain));
        }
        let f = self.in_flight.pop_front().expect("checked above");
        self.busy[usize::from(f.id)] = 0;
        let size = usize::from(self.layout.size);
        for i in f.descriptors {
            self.busy[size + usize::from(i)] = 0;
        }
        let done = Done {
            id: f.id,
            slots: f.slots,
            written,
            full: u64::from(written) == f.writable_len,
        };
        drop(chain);
        if self.features.in_order {
            self.batch.push(done);
            Ok(())
        } else {
            self.publish(memory, &[done]).map_err(CompleteError::Device)
        }
    }

    /// Publishes one used entry for `batch` (all completed in order): the
    /// entry carries the last buffer's id and length and sits where the
    /// batch's first entry would; the used position skips the whole batch.
    fn publish(&mut self, memory: &mut GuestMemory, batch: &[Done]) -> Result<(), DeviceError> {
        let last = *batch.last().expect("non-empty batch");
        match self.layout.format {
            RingFormat::Split => {
                let slot = u64::from(self.used_idx % self.layout.size);
                let at =
                    self.layout.device + SPLIT_RING_HEADER_BYTES + SPLIT_USED_ELEM_BYTES * slot;
                let mut elem = [0u8; SPLIT_USED_ELEM_BYTES as usize];
                elem[..USED_ELEM_LEN_OFFSET].copy_from_slice(&u32::from(last.id).to_le_bytes());
                elem[USED_ELEM_LEN_OFFSET..].copy_from_slice(&last.written.to_le_bytes());
                memory.write(at, &elem)?;
                self.used_idx = self.used_idx.wrapping_add(batch.len() as u16);
                // The element is written before the index that publishes it.
                memory.write(
                    self.layout.device + SPLIT_IDX_OFFSET,
                    &self.used_idx.to_le_bytes(),
                )?;
            }
            RingFormat::Packed => {
                let wrap = self.used.1;
                let flags = if wrap { FLAG_AVAIL | FLAG_USED } else { 0 }
                    | if last.written != 0 { FLAG_WRITE } else { 0 };
                let at = self.layout.desc + DESC * u64::from(self.used.0);
                let mut d = [0u8; DESCRIPTOR_BYTES];
                d[DESC_LEN_OFFSET..DESC_ID_OFFSET].copy_from_slice(&last.written.to_le_bytes());
                d[DESC_ID_OFFSET..DESC_FLAGS_OFFSET].copy_from_slice(&last.id.to_le_bytes());
                d[DESC_FLAGS_OFFSET..].copy_from_slice(&flags.to_le_bytes());
                // id and length first, flags (which publish it) last.
                memory.write(at, &d[..DESC_FLAGS_OFFSET])?;
                memory.write(at + DESC_FLAGS_OFFSET as u64, &d[DESC_FLAGS_OFFSET..])?;
                let total: u32 = batch.iter().map(|b| u32::from(b.slots)).sum();
                self.occupied -= total as usize;
                let mut cursor = self.used;
                let mut left = total;
                while left > 0 {
                    let step = left.min(u32::from(self.layout.size)) as u16;
                    cursor = self.advance(cursor, step);
                    left -= u32::from(step);
                }
                self.used = cursor;
            }
        }
        self.stats.used_entries += 1;
        self.stats.batched += batch.len() as u64 - 1;
        Ok(())
    }

    /// Ends a processing pass: publishes any `IN_ORDER` batch, writes the
    /// device's notification-suppression area, and reports whether the
    /// driver wants a used-buffer interrupt for what was published.
    pub fn flush(&mut self, memory: &mut GuestMemory) -> Result<bool, DeviceError> {
        let batch = std::mem::take(&mut self.batch);
        let mut start = 0;
        for (i, d) in batch.iter().enumerate() {
            // A partially written buffer closes its batch (see module docs).
            if !d.full || i + 1 == batch.len() {
                self.publish(memory, &batch[start..=i])?;
                start = i + 1;
            }
        }
        match self.layout.format {
            RingFormat::Split => {
                if self.features.event_idx {
                    // avail_event: notify us once the driver passes this index.
                    let at = self.layout.device
                        + SPLIT_RING_HEADER_BYTES
                        + SPLIT_USED_ELEM_BYTES * u64::from(self.layout.size);
                    memory.write(at, &self.last_avail.to_le_bytes())?;
                }
                let (old, new) = (self.signalled_used, self.used_idx);
                self.signalled_used = new;
                if old == new {
                    return Ok(false);
                }
                let want = if self.features.event_idx {
                    let at = self.layout.driver
                        + SPLIT_RING_HEADER_BYTES
                        + SPLIT_AVAIL_ENTRY_BYTES * u64::from(self.layout.size);
                    vring_need_event(memory.read_u16(at)?, new, old)
                } else {
                    memory.read_u16(self.layout.driver)? & VIRTQ_AVAIL_F_NO_INTERRUPT == 0
                };
                if !want {
                    self.stats.interrupts_suppressed += 1;
                }
                Ok(want)
            }
            RingFormat::Packed => {
                // Device event suppression: notifications always enabled.
                memory.write(self.layout.device, &[0; PACKED_EVENT_BYTES as usize])?;
                let (old, new) = (self.signalled, self.used);
                self.signalled = new;
                if old == new {
                    return Ok(false);
                }
                let off_wrap = memory.read_u16(self.layout.driver)?;
                let flags = memory.read_u16(self.layout.driver + PACKED_EVENT_FLAGS_OFFSET)?;
                let want = match flags {
                    RING_EVENT_FLAGS_ENABLE => true,
                    RING_EVENT_FLAGS_DISABLE => false,
                    RING_EVENT_FLAGS_DESC if self.features.event_idx => {
                        let event = (off_wrap & PACKED_OFF_MASK, off_wrap & PACKED_WRAP_BIT != 0);
                        if event.0 >= self.layout.size {
                            self.stats.invalid_event_flags += 1;
                            true
                        } else {
                            self.passed(old, new, event)
                        }
                    }
                    _ => {
                        self.stats.invalid_event_flags += 1;
                        true
                    }
                };
                if !want {
                    self.stats.interrupts_suppressed += 1;
                }
                Ok(want)
            }
        }
    }

    /// Packed: the used position moved from `old` to `new` (at most one ring
    /// length) across `event`, i.e. `event` lies in `[old, new)` on the ring
    /// of `2 * size` (index, wrap) positions.
    fn passed(&self, old: (u16, bool), new: (u16, bool), event: (u16, bool)) -> bool {
        let size = u32::from(self.layout.size);
        let linear = |(i, w): (u16, bool)| u32::from(i) + if w { 0 } else { size };
        let dist = |a, b| (linear(b) + 2 * size - linear(a)) % (2 * size);
        dist(old, event) < dist(old, new)
    }
}
