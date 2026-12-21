//! The idempotent and transactional producer. Its sequence numbers, open
//! transaction, registrations and fencing are a `@vesper/flux-client`
//! producer; [`ProducerLink`] carries the requests.
use super::client::{GROUP, GroupOffsets, TXN};
use super::codec::{self, Head};
use super::wire::{Fail, KResult, KafkaCompression, KafkaRecord, api, compress, encode_records};
use crate::Error;
use crate::port::channel_binding as channel;
use std::time::Duration;

#[cfg(test)]
#[path = "kafka_producer_reference.rs"]
mod reference;

/// The cluster requests a producer makes. Each retries while its failure
/// allows, building the frame again for every attempt.
pub(crate) trait ProducerLink {
    /// InitProducerId: (producer id, epoch) and the reply.
    fn init_producer(
        &mut self,
        txn: Option<&str>,
        timeout: Duration,
    ) -> KResult<((i64, i16), Vec<u8>)>;

    /// A request to the coordinator of `key`, until `accept` takes a reply.
    fn coordinated<S>(
        &mut self,
        state: &mut S,
        kind: i8,
        key: &str,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<()>,
    ) -> KResult<()>;

    /// A request to the leader of a partition, until `accept` takes a reply.
    fn to_leader<S>(
        &mut self,
        state: &mut S,
        topic: &str,
        partition: i32,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<i64>,
    ) -> KResult<i64>;
}

/// Producer state: the identity and, in `@vesper/flux-client`, the
/// per-partition sequence numbers and the open transaction.
pub(crate) struct ProducerState {
    pub(crate) txn: Option<String>,
    pub(crate) pid: (i64, i16),
    core: channel::vesper__flux_2client__Producer,
    compression: KafkaCompression,
}

/// The registration key of a consumer group (partitions are nonnegative).
const GROUP_KEY: i64 = -1;

/// A correlation id for a frame that is built only to learn whether a
/// request is needed, and never sent.
const UNSENT: i64 = 0;

impl ProducerState {
    pub(crate) fn init(
        client: &mut impl ProducerLink,
        txn: Option<String>,
        timeout: Duration,
        compression: KafkaCompression,
    ) -> KResult<Self> {
        let (pid, reply) = client.init_producer(txn.as_deref(), timeout)?;
        let core = channel::transaction_resume(
            txn.is_some(),
            txn.as_deref().unwrap_or("").as_bytes(),
            &reply,
        )
        .map_err(|e| codec::producer_fail(e, &reply, "init producer id"))?;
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

    /// Register a partition with the open transaction, unless it already is.
    fn add_partition(
        &mut self,
        client: &mut impl ProducerLink,
        topic: &str,
        partition: i32,
    ) -> KResult<()> {
        let (name, index) = (topic.as_bytes(), i64::from(partition));
        let needed = channel::transaction_add_partition(&self.core, UNSENT, b"", name, index)
            .map_err(|e| codec::producer_fail(e, &[], "producer"))?;
        if needed.is_empty() {
            return Ok(());
        }
        let txn = self.txn.clone().unwrap_or_default();
        client.coordinated(
            &mut self.core,
            TXN,
            &txn,
            api::ADD_PARTITIONS_TO_TXN,
            |core, h| {
                channel::transaction_add_partition(
                    core,
                    i64::from(h.corr),
                    h.cid.as_bytes(),
                    name,
                    index,
                )
                .map_err(|e| codec::producer_fail(e, &[], "producer"))
            },
            |core, body| {
                channel::transaction_registered(core, name, index, body)
                    .map_err(|e| codec::producer_fail(e, body, "add partitions to txn"))
            },
        )
    }

    /// Encode the next batch for a partition, registering the partition
    /// with the transaction first. The sequence advances: the batch must
    /// then be delivered (and may be retried byte-for-byte).
    pub(crate) fn prepare(
        &mut self,
        client: &mut impl ProducerLink,
        topic: &str,
        partition: i32,
        records: &[KafkaRecord],
    ) -> KResult<Vec<u8>> {
        self.add_partition(client, topic, partition)?;
        let count = i64::try_from(records.len()).map_err(|_| Fail::Local(Error::Overflow))?;
        let base_ts = records.iter().map(|r| r.timestamp).min().unwrap_or(0);
        let max_ts = records.iter().map(|r| r.timestamp).max().unwrap_or(0);
        let payload = if records.is_empty() {
            Vec::new()
        } else {
            compress(self.compression, &encode_records(records, base_ts)?)?
        };
        channel::transaction_prepare(
            &mut self.core,
            topic.as_bytes(),
            i64::from(partition),
            &payload,
            i64::from(self.compression.code()),
            count,
            base_ts,
            max_ts,
        )
        .map_err(|e| codec::producer_fail(e, &[], "producer"))
    }

    /// Deliver a prepared batch, retrying the identical bytes: the broker
    /// deduplicates by (producer id, epoch, sequence), so a retry after a
    /// lost response never appends twice.
    pub(crate) fn deliver(
        &mut self,
        client: &mut impl ProducerLink,
        topic: &str,
        partition: i32,
        batch: &[u8],
    ) -> KResult<i64> {
        let (name, index) = (topic.as_bytes(), i64::from(partition));
        client.to_leader(
            &mut self.core,
            topic,
            partition,
            api::PRODUCE,
            |core, h| {
                channel::transaction_deliver(
                    core,
                    i64::from(h.corr),
                    h.cid.as_bytes(),
                    name,
                    index,
                    batch,
                )
                .map_err(|e| codec::producer_fail(e, &[], "producer"))
            },
            |core, body| {
                channel::transaction_ack(core, body, index)
                    .map_err(|e| codec::produce_fail(e, body, topic, partition))
            },
        )
    }

    pub(crate) fn send_offsets(
        &mut self,
        client: &mut impl ProducerLink,
        o: &GroupOffsets,
    ) -> KResult<()> {
        let group = o.group.as_bytes();
        let needed = channel::transaction_add_offsets(&self.core, UNSENT, b"", group)
            .map_err(|e| codec::producer_fail(e, &[], "producer"))?;
        let txn = self.txn.clone().unwrap_or_default();
        if !needed.is_empty() {
            client.coordinated(
                &mut self.core,
                TXN,
                &txn,
                api::ADD_OFFSETS_TO_TXN,
                |core, h| {
                    channel::transaction_add_offsets(
                        core,
                        i64::from(h.corr),
                        h.cid.as_bytes(),
                        group,
                    )
                    .map_err(|e| codec::producer_fail(e, &[], "producer"))
                },
                |core, body| {
                    channel::transaction_registered(core, group, GROUP_KEY, body)
                        .map_err(|e| codec::producer_fail(e, body, "add offsets to txn"))
                },
            )?;
        }
        let pid = self.pid;
        client.coordinated(
            &mut self.core,
            GROUP,
            &o.group,
            api::TXN_OFFSET_COMMIT,
            |_, h| {
                codec::txn_offset_commit_request(
                    h,
                    &txn,
                    &o.group,
                    pid,
                    o.generation,
                    &o.member_id,
                    o.instance_id.as_deref(),
                    &o.offsets,
                )
            },
            |core, body| {
                channel::transaction_complete(core, body, true)
                    .map_err(|e| codec::producer_fail(e, body, "txn offset commit"))
            },
        )
    }

    pub(crate) fn end(&mut self, client: &mut impl ProducerLink, commit: bool) -> KResult<()> {
        // Nothing registered: the coordinator has no transaction, and the
        // call closes it here.
        let needed = channel::transaction_end(&mut self.core, UNSENT, b"", commit)
            .map_err(|e| codec::producer_fail(e, &[], "producer"))?;
        if needed.is_empty() {
            return Ok(());
        }
        let txn = self.txn.clone().unwrap_or_default();
        client.coordinated(
            &mut self.core,
            TXN,
            &txn,
            api::END_TXN,
            |core, h| {
                channel::transaction_end(core, i64::from(h.corr), h.cid.as_bytes(), commit)
                    .map_err(|e| codec::producer_fail(e, &[], "producer"))
            },
            |core, body| {
                channel::transaction_complete(core, body, false)
                    .map_err(|e| codec::producer_fail(e, body, "end txn"))
            },
        )
    }
}
