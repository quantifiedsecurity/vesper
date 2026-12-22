//! The Kafka cluster client. Broker connections, routing, the requests and
//! their retries are the `@vesper/flux-channel` `cluster_*` operations;
//! this module decodes their replies and names their failures.
use super::codec;
use super::wire::{ConnSettings, Fail, KResult, KafkaRecord, channel_fail, new_cluster};
use crate::Error;
use crate::port::channel_binding as channel;
use std::collections::BTreeMap;
use std::time::Duration;

/// One partition's fetch result.
#[derive(Debug)]
pub(crate) struct Fetched {
    pub(crate) high_watermark: i64,
    pub(crate) last_stable: i64,
    pub(crate) log_start: i64,
    pub(crate) records: Vec<(i64, KafkaRecord)>,
    /// Offset after the last returned batch, if any.
    pub(crate) end: Option<i64>,
}

/// Offsets committed for a group (`TxnOffsetCommit` / `OffsetCommit`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GroupOffsets {
    pub group: String,
    /// Generation and member of a joined group, or `-1` / empty for a
    /// group nobody joins (the sink's progress group).
    pub generation: i32,
    pub member_id: String,
    pub instance_id: Option<String>,
    /// (topic, partition, next offset, metadata).
    pub offsets: Vec<(String, i32, i64, String)>,
}

/// A committed group offset.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Committed {
    pub(crate) offset: i64,
    pub(crate) metadata: String,
}

pub(crate) struct Client {
    /// The largest decoded size of one Fetch reply's record batches.
    max_decoded: usize,
    /// How long an operation retries while its failure allows.
    retry_ms: u64,
    /// One connection per node, dialed on first use.
    cluster: channel::Cluster,
    /// Advertised brokers, partition leaders and coordinators.
    routes: channel::vesper__flux_2client__Client,
    /// Which request of the last operation failed, and the broker's message.
    refusal: channel::Refusal,
    pub(crate) last_error: Option<String>,
}

impl Drop for Client {
    fn drop(&mut self) {
        channel::cluster_close(&mut self.cluster);
    }
}

/// No retries: one attempt.
const ONCE: u64 = 0;

impl Client {
    pub(crate) fn new(settings: ConnSettings, bootstrap: Vec<String>, retry_for: Duration) -> Self {
        let mut routes = channel::routes_new();
        // Bootstrap ids count down in configured order; a bootstrap route
        // holds the whole `host:port`.
        for addr in &bootstrap {
            channel::routes_bootstrap(&mut routes, addr.as_bytes(), 0);
        }
        Self {
            cluster: new_cluster(&settings),
            max_decoded: settings.max_response,
            retry_ms: u64::try_from(retry_for.as_millis()).unwrap_or(u64::MAX),
            routes,
            refusal: channel::refusal_new(),
            last_error: None,
        }
    }

    pub(crate) fn note(&mut self, f: &Fail) {
        self.last_error = Some(f.message());
    }

    /// The failure of the last operation. `subject` is the topic or partition
    /// it was about; `request` names the request itself, given the broker's
    /// message.
    fn refused(
        &self,
        e: channel::ChannelError,
        subject: &str,
        request: impl FnOnce(&str) -> String,
    ) -> Fail {
        use channel::ClusterStage as S;
        let code = match channel_fail(e) {
            Fail::Code(code, _) => code,
            other => return other,
        };
        let refusal = self.refusal.as_ref();
        let text = refusal.message();
        let message = String::from_utf8_lossy(text.as_slice());
        let what = match refusal.stage() {
            S::Request => request(&message),
            S::Metadata => "metadata".to_string(),
            S::Leader => format!("leader of {subject}"),
            S::Partitions => format!("partitions of {subject}"),
            S::Leaders => format!("leaders of {subject}"),
            S::FindCoordinator => format!("find coordinator: {message}"),
        };
        Fail::Code(code, what)
    }

    /// As [`Self::refused`], for a producer operation, which the producer
    /// itself can also refuse.
    fn producer_refused(
        &self,
        e: channel::ChannelError,
        subject: &str,
        request: impl FnOnce(&str) -> String,
    ) -> Fail {
        use channel::vesper__flux_2wire__KwErr as W;
        match e {
            channel::ChannelError::ChannelWire {
                error: error @ W::WireProtocol(_),
            } => codec::producer_fail(error, &[], "producer"),
            e => self.refused(e, subject, request),
        }
    }

    pub(crate) fn reachable(&mut self) -> KResult<()> {
        channel::cluster_reachable(&mut self.cluster, &mut self.routes, self.retry_ms)
            .map_err(channel_fail)
    }

    // ------------------------------------------------------------------
    // Metadata and admin
    // ------------------------------------------------------------------

    pub(crate) fn partitions(&mut self, topic: &str) -> KResult<i32> {
        let count = channel::cluster_partitions(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.refused(e, topic, |_| "partitions".to_string()))?;
        i32::try_from(count).map_err(|_| Fail::Local(Error::Overflow))
    }

    /// Create a topic and wait until every partition has a leader.
    pub(crate) fn create_topic(&mut self, topic: &str, partitions: i32) -> KResult<()> {
        channel::cluster_request_topic(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partitions),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.refused(e, topic, |m| format!("create topic {topic}: {m}")))?;
        channel::cluster_leaders(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            u64::try_from(partitions).unwrap_or(0),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.refused(e, topic, |_| "leaders".to_string()))
    }

    pub(crate) fn delete_records(
        &mut self,
        topic: &str,
        partition: i32,
        offset: i64,
    ) -> KResult<()> {
        channel::cluster_delete_records(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partition),
            offset,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| {
            self.refused(e, &format!("{topic}/{partition}"), |_| {
                "delete records".to_string()
            })
        })
    }

    // ------------------------------------------------------------------
    // Offsets, fetch and produce
    // ------------------------------------------------------------------

    /// Offset for timestamp `ts` (-2 earliest, -1 latest; latest is the last
    /// stable offset when `committed`).
    pub(crate) fn list_offset(
        &mut self,
        topic: &str,
        partition: i32,
        ts: i64,
        committed: bool,
    ) -> KResult<i64> {
        channel::cluster_list_offset(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partition),
            ts,
            committed,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| {
            self.refused(e, &format!("{topic}/{partition}"), |_| {
                "list offsets".to_string()
            })
        })
    }

    pub(crate) fn fetch(
        &mut self,
        topic: &str,
        partition: i32,
        offset: i64,
        max_bytes: i32,
        committed: bool,
    ) -> KResult<Fetched> {
        let body = channel::cluster_fetch(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partition),
            offset,
            i64::from(max_bytes),
            committed,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.refused(e, &format!("{topic}/{partition}"), |_| "fetch".to_string()))?;
        codec::fetch(&body, partition, self.max_decoded, committed)
    }

    /// Produce a batch: the base offset. A duplicate sequence number (an
    /// idempotent retry the broker already appended) counts as success with
    /// offset -1.
    pub(crate) fn produce(
        &mut self,
        topic: &str,
        partition: i32,
        txn: Option<&str>,
        batch: &[u8],
    ) -> KResult<i64> {
        self.send_batch(topic, partition, txn, batch, self.retry_ms)
    }

    /// [`Self::produce`] with one attempt.
    pub(crate) fn produce_once(
        &mut self,
        topic: &str,
        partition: i32,
        txn: Option<&str>,
        batch: &[u8],
    ) -> KResult<i64> {
        self.send_batch(topic, partition, txn, batch, ONCE)
    }

    fn send_batch(
        &mut self,
        topic: &str,
        partition: i32,
        txn: Option<&str>,
        batch: &[u8],
        retry_ms: u64,
    ) -> KResult<i64> {
        let body = channel::cluster_produce(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partition),
            txn.is_some(),
            txn.unwrap_or("").as_bytes(),
            batch,
            &mut self.refusal,
            retry_ms,
        )
        .map_err(|e| {
            let subject = format!("{topic}/{partition}");
            self.refused(e, &subject, |m| format!("produce {subject}: {m}"))
        })?;
        codec::produce(&body, topic, partition)
    }

    // ------------------------------------------------------------------
    // Group offsets
    // ------------------------------------------------------------------

    /// Committed offsets of `group` for `partitions` (stable: waits out
    /// pending transactional commits).
    pub(crate) fn offset_fetch(
        &mut self,
        group: &str,
        topic: &str,
        partitions: &[i32],
    ) -> KResult<BTreeMap<i32, Committed>> {
        let wanted: Vec<i64> = partitions.iter().map(|p| i64::from(*p)).collect();
        let body = channel::cluster_offset_fetch(
            &mut self.cluster,
            &mut self.routes,
            group.as_bytes(),
            topic.as_bytes(),
            &wanted,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.refused(e, topic, |_| "offset fetch".to_string()))?;
        codec::offset_fetch(&body)
    }

    // ------------------------------------------------------------------
    // Group membership (classic protocol)
    // ------------------------------------------------------------------

    /// A group request's failure; `what` names the request a broker refused.
    fn group_refused(&self, e: channel::ChannelError, what: &str) -> Fail {
        match self.refusal.as_ref().stage() {
            channel::ClusterStage::FindCoordinator => self.refused(e, "", |_| what.to_string()),
            _ => codec::group_fail(e, what),
        }
    }

    /// JoinGroup once; `true` asks for another call (see
    /// `cluster_group_join`). The reply may wait for the whole rebalance.
    pub(crate) fn join_group(
        &mut self,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<bool> {
        channel::cluster_group_join(
            &mut self.cluster,
            &mut self.routes,
            member,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.group_refused(e, "join group"))
    }

    pub(crate) fn sync_group(
        &mut self,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        channel::cluster_group_sync(
            &mut self.cluster,
            &mut self.routes,
            member,
            &mut self.refusal,
            ONCE,
        )
        .map_err(|e| self.group_refused(e, "sync group"))
    }

    /// The broker's rebalance and lost-membership codes set the member's
    /// flags; other codes fail.
    pub(crate) fn heartbeat(
        &mut self,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        channel::cluster_group_heartbeat(
            &mut self.cluster,
            &mut self.routes,
            member,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.group_refused(e, "heartbeat"))
    }

    pub(crate) fn leave_group(
        &mut self,
        member: &channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        channel::cluster_group_leave(
            &mut self.cluster,
            &mut self.routes,
            member,
            &mut self.refusal,
            ONCE,
        )
        .map_err(|e| self.group_refused(e, "leave group"))
    }

    // ------------------------------------------------------------------
    // The producer and its transactions
    // ------------------------------------------------------------------

    /// InitProducerId. With a transactional id this fences every earlier
    /// incarnation and completes (aborts) its open transaction first.
    pub(crate) fn init_producer(
        &mut self,
        txn: Option<&str>,
        timeout: Duration,
    ) -> KResult<channel::vesper__flux_2client__Producer> {
        let ms = i32::try_from(timeout.as_millis()).map_err(|_| Fail::Local(Error::Overflow))?;
        channel::cluster_init_producer(
            &mut self.cluster,
            &mut self.routes,
            txn.is_some(),
            txn.unwrap_or("").as_bytes(),
            i64::from(ms),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.producer_refused(e, "", |_| "init producer id".to_string()))
    }

    /// Register a partition with the open transaction, unless it already is.
    pub(crate) fn register_partition(
        &mut self,
        producer: &mut channel::vesper__flux_2client__Producer,
        topic: &str,
        partition: i32,
    ) -> KResult<()> {
        channel::cluster_register_partition(
            &mut self.cluster,
            &mut self.routes,
            producer,
            topic.as_bytes(),
            i64::from(partition),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.producer_refused(e, "", |_| "add partitions to txn".to_string()))
    }

    /// Register a consumer group with the open transaction, unless it already
    /// is.
    pub(crate) fn register_offsets(
        &mut self,
        producer: &mut channel::vesper__flux_2client__Producer,
        group: &str,
    ) -> KResult<()> {
        channel::cluster_register_offsets(
            &mut self.cluster,
            &mut self.routes,
            producer,
            group.as_bytes(),
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.producer_refused(e, "", |_| "add offsets to txn".to_string()))
    }

    /// Commit a group's offsets inside the open transaction.
    pub(crate) fn commit_offsets(
        &mut self,
        producer: &mut channel::vesper__flux_2client__Producer,
        o: &GroupOffsets,
    ) -> KResult<()> {
        // Each offset is its topic and metadata text, their lengths, and the
        // partition and offset.
        let mut data = Vec::new();
        let mut lengths = Vec::new();
        let mut numbers = Vec::new();
        for (topic, partition, offset, metadata) in &o.offsets {
            data.extend_from_slice(topic.as_bytes());
            data.extend_from_slice(metadata.as_bytes());
            lengths.push(topic.len() as u64);
            lengths.push(metadata.len() as u64);
            numbers.push(i64::from(*partition));
            numbers.push(*offset);
        }
        let instance = o.instance_id.as_deref();
        channel::cluster_offset_commit(
            &mut self.cluster,
            &mut self.routes,
            producer,
            o.group.as_bytes(),
            i64::from(o.generation),
            o.member_id.as_bytes(),
            instance.is_some(),
            instance.unwrap_or("").as_bytes(),
            &data,
            &lengths,
            &numbers,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.producer_refused(e, "", |_| "txn offset commit".to_string()))
    }

    /// EndTxn, unless nothing was registered.
    pub(crate) fn finish_transaction(
        &mut self,
        producer: &mut channel::vesper__flux_2client__Producer,
        commit: bool,
    ) -> KResult<()> {
        channel::cluster_finish_transaction(
            &mut self.cluster,
            &mut self.routes,
            producer,
            commit,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| self.producer_refused(e, "", |_| "end txn".to_string()))
    }

    /// Deliver a prepared batch, retrying the identical bytes: the broker
    /// deduplicates by (producer id, epoch, sequence), so a retry after a
    /// lost response never appends twice.
    pub(crate) fn deliver(
        &mut self,
        producer: &mut channel::vesper__flux_2client__Producer,
        topic: &str,
        partition: i32,
        batch: &[u8],
    ) -> KResult<i64> {
        channel::cluster_deliver(
            &mut self.cluster,
            &mut self.routes,
            topic.as_bytes(),
            i64::from(partition),
            producer,
            batch,
            &mut self.refusal,
            self.retry_ms,
        )
        .map_err(|e| {
            let subject = format!("{topic}/{partition}");
            self.producer_refused(e, &subject, |m| format!("produce {subject}: {m}"))
        })
    }
}
