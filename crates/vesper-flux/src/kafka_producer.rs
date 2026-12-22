//! The idempotent and transactional producer. Its sequence numbers, open
//! transaction, registrations and fencing are a `@vesper/flux-client`
//! producer; [`Client`] makes its requests.
use super::client::{Client, GroupOffsets};
use super::codec;
use super::wire::{Fail, KResult, KafkaCompression, KafkaRecord, Packed};
use crate::Error;
use crate::port::channel_binding as channel;
use std::time::Duration;

/// Producer state: the identity and, in `@vesper/flux-client`, the
/// per-partition sequence numbers and the open transaction.
pub(crate) struct ProducerState {
    pub(crate) txn: Option<String>,
    pub(crate) pid: (i64, i16),
    core: channel::vesper__flux_2client__Producer,
    compression: KafkaCompression,
}

impl ProducerState {
    pub(crate) fn init(
        client: &mut Client,
        txn: Option<String>,
        timeout: Duration,
        compression: KafkaCompression,
    ) -> KResult<Self> {
        let core = client.init_producer(txn.as_deref(), timeout)?;
        let identity = core.as_ref();
        let epoch = i16::try_from(identity.epoch()).map_err(|_| Fail::Proto("producer epoch"))?;
        let pid = (identity.id(), epoch);
        Ok(Self {
            txn,
            pid,
            core,
            compression,
        })
    }

    pub(crate) fn fenced(&self) -> bool {
        channel::transaction_fenced(&self.core)
    }

    pub(crate) fn in_txn(&self) -> bool {
        channel::transaction_active(&self.core)
    }

    pub(crate) fn begin(&mut self) -> KResult<()> {
        channel::transaction_begin(&mut self.core)
            .map_err(|e| codec::producer_fail(e, &[], "producer"))
    }

    /// Encode the next batch for a partition, registering the partition
    /// with the transaction first. The sequence advances: the batch must
    /// then be delivered (and may be retried byte-for-byte).
    pub(crate) fn prepare(
        &mut self,
        client: &mut Client,
        topic: &str,
        partition: i32,
        records: &[KafkaRecord],
    ) -> KResult<Vec<u8>> {
        client.register_partition(&mut self.core, topic, partition)?;
        let count = i64::try_from(records.len()).map_err(|_| Fail::Local(Error::Overflow))?;
        let packed = Packed::new(records)?;
        let codec = i64::from(self.compression.code());
        let refused = |e| codec::producer_fail(e, &[], "producer");
        let payload = channel::payload_of(
            &packed.data,
            &packed.meta,
            &packed.sizes,
            codec,
            packed.base_ts,
        )
        .map_err(refused)?;
        channel::transaction_prepare(
            &mut self.core,
            topic.as_bytes(),
            i64::from(partition),
            &payload,
            codec,
            count,
            packed.base_ts,
            packed.max_ts,
        )
        .map_err(refused)
    }

    /// Deliver a prepared batch.
    pub(crate) fn deliver(
        &mut self,
        client: &mut Client,
        topic: &str,
        partition: i32,
        batch: &[u8],
    ) -> KResult<i64> {
        client.deliver(&mut self.core, topic, partition, batch)
    }

    pub(crate) fn send_offsets(&mut self, client: &mut Client, o: &GroupOffsets) -> KResult<()> {
        client.register_offsets(&mut self.core, &o.group)?;
        client.commit_offsets(&mut self.core, o)
    }

    pub(crate) fn end(&mut self, client: &mut Client, commit: bool) -> KResult<()> {
        client.finish_transaction(&mut self.core, commit)
    }
}
