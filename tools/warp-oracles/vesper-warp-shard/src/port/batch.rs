//! The Vesper build of the batch update (`packages/vesper-warp-shard/src/batch.ves`). The
//! descriptors are lent as four words each (slot, generation, event kind,
//! value) from a stack buffer, so a batch allocates nothing.

use crate::batch::{ConnEvent, ConnEventDesc, MAX_BATCH};
use crate::error::BatchError;
use crate::port::table::ConnTable;
use crate::port::types::CoreBatchFault;
use crate::simd::{IsaPath, Kernels};
use std::hash::BuildHasher;

/// Words per lent descriptor: slot, generation, event kind, value.
const DESC_WORDS: usize = 4;

/// Words of the largest batch.
const BATCH_WORDS: usize = MAX_BATCH * DESC_WORDS;

/// The event-kind word of a descriptor (`EV_*` in `packages/vesper-warp-shard/src/batch.ves`).
#[repr(u64)]
#[derive(Clone, Copy)]
enum EventKind {
    PacketReceived = 0,
    PacketSent = 1,
    BytesAcked = 2,
    BytesLost = 3,
    CwndUpdate = 4,
}

fn encode(batch: &[ConnEventDesc], words: &mut [u64; BATCH_WORDS]) {
    for (d, w) in batch.iter().zip(words.as_chunks_mut::<DESC_WORDS>().0) {
        let (kind, value) = match d.event {
            ConnEvent::PacketReceived { pn } => (EventKind::PacketReceived, pn),
            ConnEvent::PacketSent { bytes } => (EventKind::PacketSent, u64::from(bytes)),
            ConnEvent::BytesAcked { bytes } => (EventKind::BytesAcked, u64::from(bytes)),
            ConnEvent::BytesLost { bytes } => (EventKind::BytesLost, u64::from(bytes)),
            ConnEvent::CwndUpdate { cwnd_bytes } => (EventKind::CwndUpdate, u64::from(cwnd_bytes)),
        };
        w.copy_from_slice(&[
            u64::from(d.slot.index()),
            u64::from(d.slot.generation()),
            kind as u64,
            value,
        ]);
    }
}

// Descriptor indices are below MAX_BATCH.
fn fault(e: CoreBatchFault) -> BatchError {
    match e {
        CoreBatchFault::TooLong(len) => BatchError::TooLong { len: len as usize },
        CoreBatchFault::StaleHandle(i) => BatchError::StaleHandle { index: i as usize },
        CoreBatchFault::PacketNumberRange { index, pn } => BatchError::PacketNumberRange {
            index: index as usize,
            pn,
        },
        CoreBatchFault::BytesInFlightUnderflow(i) => {
            BatchError::BytesInFlightUnderflow { index: i as usize }
        }
        CoreBatchFault::BytesInFlightOverflow(i) => {
            BatchError::BytesInFlightOverflow { index: i as usize }
        }
    }
}

impl<S: BuildHasher> ConnTable<S> {
    /// Applies `batch` atomically with the table's kernels.
    pub fn apply_batch(&mut self, batch: &[ConnEventDesc]) -> Result<(), BatchError> {
        self.apply_batch_with(self.kernels, batch)
    }

    /// Applies `batch` atomically with scalar per-connection aggregation (the
    /// reference for [`ConnTable::apply_batch`]).
    pub fn apply_batch_scalar(&mut self, batch: &[ConnEventDesc]) -> Result<(), BatchError> {
        self.apply_batch_with(Kernels::scalar(), batch)
    }

    /// Applies `batch` atomically through per-tile staging with the given
    /// kernels.
    pub fn apply_batch_with(
        &mut self,
        kernels: Kernels,
        batch: &[ConnEventDesc],
    ) -> Result<(), BatchError> {
        if batch.len() > MAX_BATCH {
            return Err(BatchError::TooLong { len: batch.len() });
        }
        let mut words = [0u64; BATCH_WORDS];
        encode(batch, &mut words);
        match self.core.apply_batch(
            &words[..batch.len() * DESC_WORDS],
            kernels.path() != IsaPath::Scalar,
        ) {
            None => Ok(()),
            Some(e) => Err(fault(e)),
        }
    }
}
