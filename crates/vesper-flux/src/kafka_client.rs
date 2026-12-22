//! Cluster-level Kafka client over [`super::wire`]: broker routes and retry
//! decisions (held by the `@vesper/flux-client` state), connections (the
//! `@vesper/flux-channel` cluster), the data and admin APIs, an
//! idempotent / transactional producer and classic consumer-group
//! membership.
use super::codec::{self, Head};
use super::producer::ProducerLink;
use super::wire::{
    ConnSettings, Fail, KResult, KafkaRecord, api, channel_fail, code, new_cluster, version_of,
};
use crate::Error;
use crate::port::channel_binding as channel;
use std::collections::BTreeMap;
use std::time::{Duration, Instant};

/// Coordinator kinds (FindCoordinator key_type).
pub(crate) const GROUP: i8 = 0;
pub(crate) const TXN: i8 = 1;

/// How much longer than the rebalance timeout a group join may block.
const JOIN_SLACK: Duration = Duration::from_secs(5);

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
    settings: ConnSettings,
    pub(crate) retry_for: Duration,
    /// One connection per node, dialed on first use.
    cluster: channel::Cluster,
    /// Advertised brokers, partition leaders and coordinators.
    routes: channel::vesper__flux_2client__Client,
    pub(crate) last_error: Option<String>,
}

impl Drop for Client {
    fn drop(&mut self) {
        channel::cluster_close(&mut self.cluster);
    }
}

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
            settings,
            retry_for,
            routes,
            last_error: None,
        }
    }

    pub(crate) fn reachable(&mut self) -> KResult<()> {
        self.retry(|c| c.any().map(|_| ()))
    }

    pub(crate) fn note(&mut self, f: &Fail) {
        self.last_error = Some(f.message());
    }

    fn disconnect(&mut self, node: i32) {
        channel::cluster_disconnect(&mut self.cluster, &mut self.routes, i64::from(node));
    }

    /// Any reachable broker (a connected one first, then the known brokers,
    /// then the bootstrap list).
    fn any(&mut self) -> KResult<i32> {
        let node =
            channel::cluster_any(&mut self.cluster, &mut self.routes).map_err(channel_fail)?;
        i32::try_from(node).map_err(|_| Fail::Proto("node"))
    }

    fn send(
        &mut self,
        node: i32,
        key: i16,
        encode: impl FnOnce(&Head) -> KResult<Vec<u8>>,
    ) -> KResult<Vec<u8>> {
        let (version, _) = version_of(key)?;
        let id = i64::from(node);
        let corr = channel::cluster_next_id(&mut self.cluster, &mut self.routes, id)
            .map_err(channel_fail)?;
        let frame = encode(&Head {
            version,
            corr: i32::try_from(corr).map_err(|_| Fail::Proto("correlation"))?,
            cid: &self.settings.client_id,
        })?;
        channel::cluster_request(&mut self.cluster, id, &frame).map_err(channel_fail)
    }

    /// One request on `node`; a transport failure drops the connection.
    pub(crate) fn call(
        &mut self,
        node: i32,
        key: i16,
        encode: impl FnOnce(&Head) -> KResult<Vec<u8>>,
    ) -> KResult<Vec<u8>> {
        let out = self.send(node, key, encode);
        if let Err(Fail::Io(_) | Fail::Proto(_)) = &out {
            self.disconnect(node);
        }
        out
    }

    /// Run `f` until it succeeds, fails permanently, or `retry_for` passes.
    pub(crate) fn retry<T>(&mut self, mut f: impl FnMut(&mut Self) -> KResult<T>) -> KResult<T> {
        let deadline = Instant::now() + self.retry_for;
        let mut delay = 0;
        loop {
            match f(self) {
                Ok(v) => return Ok(v),
                Err(e) => {
                    self.note(&e);
                    let io = matches!(e, Fail::Io(_));
                    delay = channel::routes_retry(
                        &mut self.routes,
                        io,
                        i64::from(e.code().unwrap_or(code::NONE)),
                        Instant::now() >= deadline,
                        delay,
                    );
                    if delay == 0 {
                        return Err(e);
                    }
                    if io {
                        channel::cluster_close(&mut self.cluster);
                    }
                    std::thread::sleep(Duration::from_millis(delay));
                }
            }
        }
    }

    // ------------------------------------------------------------------
    // Metadata
    // ------------------------------------------------------------------

    fn refresh(&mut self, topic: &str) -> KResult<()> {
        let node = self.any()?;
        let body = self.call(node, api::METADATA, |h| codec::metadata_request(h, topic))?;
        channel::routes_refresh(&mut self.routes, topic.as_bytes(), &body)
            .map_err(|e| codec::route_fail(e, &body, "metadata"))
    }

    fn partition_count(&self, topic: &str) -> u64 {
        channel::routes_partitions(&self.routes, topic.as_bytes())
    }

    fn leader(&mut self, topic: &str, partition: i32) -> KResult<i32> {
        let find =
            |c: &Self| channel::routes_leader(&c.routes, topic.as_bytes(), i64::from(partition));
        let found = match find(self) {
            Some(l) => Some(l),
            None => {
                self.refresh(topic)?;
                find(self)
            }
        };
        let id = found.ok_or_else(|| {
            Fail::Code(
                code::UNKNOWN_TOPIC_OR_PARTITION,
                format!("leader of {topic}/{partition}"),
            )
        })?;
        i32::try_from(id).map_err(|_| Fail::Proto("node"))
    }

    pub(crate) fn partitions(&mut self, topic: &str) -> KResult<i32> {
        self.retry(|c| {
            c.refresh(topic)?;
            let n = c.partition_count(topic);
            if n == 0 {
                return Err(Fail::Code(
                    code::UNKNOWN_TOPIC_OR_PARTITION,
                    format!("partitions of {topic}"),
                ));
            }
            i32::try_from(n).map_err(|_| Fail::Local(Error::Overflow))
        })
    }

    // ------------------------------------------------------------------
    // Admin
    // ------------------------------------------------------------------

    pub(crate) fn create_topic(&mut self, topic: &str, partitions: i32) -> KResult<()> {
        let r = self.retry(|c| {
            let node = c.any()?;
            let body = c.call(node, api::CREATE_TOPICS, |h| {
                codec::create_topic_request(h, topic, partitions)
            })?;
            codec::create_topic(&body, topic)
        });
        r?;
        // Wait until every partition has a leader.
        self.retry(|c| {
            c.refresh(topic)?;
            if c.partition_count(topic) < u64::try_from(partitions).unwrap_or(0) {
                return Err(Fail::Code(
                    code::LEADER_NOT_AVAILABLE,
                    format!("leaders of {topic}"),
                ));
            }
            Ok(())
        })
    }

    pub(crate) fn delete_records(
        &mut self,
        topic: &str,
        partition: i32,
        offset: i64,
    ) -> KResult<()> {
        self.retry(|c| {
            let node = c.leader(topic, partition)?;
            let body = c.call(node, api::DELETE_RECORDS, |h| {
                codec::delete_records_request(h, topic, partition, offset)
            })?;
            codec::delete_records(&body)
        })
    }

    // ------------------------------------------------------------------
    // Offsets and fetch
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
        self.retry(|c| {
            let node = c.leader(topic, partition)?;
            let body = c.call(node, api::LIST_OFFSETS, |h| {
                codec::list_offsets_request(h, topic, partition, ts, committed)
            })?;
            codec::list_offsets(&body, partition)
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
        let max_decoded = self.settings.max_response;
        self.retry(|c| {
            let node = c.leader(topic, partition)?;
            let body = c.call(node, api::FETCH, |h| {
                codec::fetch_request(h, topic, partition, offset, max_bytes, committed)
            })?;
            codec::fetch(&body, partition, max_decoded, committed)
        })
    }

    /// One produce request: the base offset, or the broker's error. A
    /// duplicate sequence number (an idempotent retry the broker already
    /// appended) counts as success with offset -1.
    pub(crate) fn produce_once(
        &mut self,
        topic: &str,
        partition: i32,
        txn: Option<&str>,
        batch: &[u8],
    ) -> KResult<i64> {
        let node = self.leader(topic, partition)?;
        let body = self.call(node, api::PRODUCE, |h| {
            codec::produce_request(h, txn, topic, partition, batch)
        })?;
        codec::produce(&body, topic, partition)
    }

    // ------------------------------------------------------------------
    // Coordinators
    // ------------------------------------------------------------------

    pub(crate) fn coordinator(&mut self, kind: i8, key: &str) -> KResult<i32> {
        let kind_id = i64::from(kind);
        if let Some(n) = channel::routes_coordinator(&self.routes, kind_id, key.as_bytes()) {
            return i32::try_from(n).map_err(|_| Fail::Proto("node"));
        }
        let node = self.any()?;
        let body = self.call(node, api::FIND_COORDINATOR, |h| {
            codec::find_coordinator_request(h, key, kind)
        })?;
        let id = channel::routes_found(&mut self.routes, kind_id, key.as_bytes(), &body)
            .map_err(|e| codec::coordinator_fail(e, &body))?;
        i32::try_from(id).map_err(|_| Fail::Proto("node"))
    }

    /// A request to the coordinator of `key`, looking it up again when it
    /// moved. Not retried here.
    pub(crate) fn coord_call(
        &mut self,
        kind: i8,
        key: &str,
        api_key: i16,
        encode: impl FnOnce(&Head) -> KResult<Vec<u8>>,
    ) -> KResult<Vec<u8>> {
        let node = self.coordinator(kind, key)?;
        let out = self.call(node, api_key, encode);
        if out.is_err() {
            channel::routes_forget_coordinator(&mut self.routes, i64::from(kind), key.as_bytes());
        }
        out
    }

    pub(crate) fn set_read_timeout(&mut self, kind: i8, key: &str, t: Duration) -> KResult<()> {
        let node = self.coordinator(kind, key)?;
        let ms = i32::try_from(t.as_millis()).map_err(|_| Fail::Local(Error::Overflow))?;
        channel::cluster_set_timeout(&mut self.cluster, &mut self.routes, i64::from(node), ms)
            .map_err(channel_fail)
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
        self.retry(|c| {
            let body = c.coord_call(GROUP, group, api::OFFSET_FETCH, |h| {
                codec::offset_fetch_request(h, group, topic, partitions)
            })?;
            codec::offset_fetch(&body)
        })
    }

    // ------------------------------------------------------------------
    // Group membership (classic protocol)
    // ------------------------------------------------------------------

    /// One group protocol request to the coordinator of `group`; `what` names
    /// it if the broker refuses. A transport failure drops the connection and
    /// the cached coordinator. Not retried here.
    fn group_call<T>(
        &mut self,
        group: &str,
        what: &str,
        f: impl FnOnce(
            &mut channel::Cluster,
            &mut channel::vesper__flux_2client__Client,
            i64,
        ) -> Result<T, channel::ChannelError>,
    ) -> KResult<T> {
        let node = self.coordinator(GROUP, group)?;
        let out = f(&mut self.cluster, &mut self.routes, i64::from(node))
            .map_err(|e| codec::group_fail(e, what));
        if let Err(Fail::Io(_) | Fail::Proto(_)) = &out {
            self.disconnect(node);
            channel::routes_forget_coordinator(
                &mut self.routes,
                i64::from(GROUP),
                group.as_bytes(),
            );
        }
        out
    }

    /// JoinGroup once; `true` asks for another call (see
    /// `cluster_group_join`). The reply may wait for the whole rebalance.
    pub(crate) fn join_group(
        &mut self,
        group: &str,
        rebalance_timeout: Duration,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<bool> {
        self.set_read_timeout(GROUP, group, rebalance_timeout + JOIN_SLACK)?;
        self.group_call(group, "join group", |c, r, node| {
            channel::cluster_group_join(c, r, member, node)
        })
    }

    pub(crate) fn sync_group(
        &mut self,
        group: &str,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        self.group_call(group, "sync group", |c, r, node| {
            channel::cluster_group_sync(c, r, member, node)
        })
    }

    /// The broker's rebalance and lost-membership codes set the member's
    /// flags; other codes fail.
    pub(crate) fn heartbeat(
        &mut self,
        group: &str,
        member: &mut channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        self.group_call(group, "heartbeat", |c, r, node| {
            channel::cluster_group_heartbeat(c, r, member, node)
        })
    }

    pub(crate) fn leave_group(
        &mut self,
        group: &str,
        member: &channel::vesper__flux_2client__Member,
    ) -> KResult<()> {
        self.group_call(group, "leave group", |c, r, node| {
            channel::cluster_group_leave(c, r, member, node)
        })
    }

    // ------------------------------------------------------------------
    // Transactions
    // ------------------------------------------------------------------

    /// InitProducerId: (producer id, epoch) and the reply. With a
    /// transactional id this fences every earlier incarnation and completes
    /// (aborts) its open transaction first.
    pub(crate) fn init_producer(
        &mut self,
        txn: Option<&str>,
        timeout: Duration,
    ) -> KResult<((i64, i16), Vec<u8>)> {
        let ms = i32::try_from(timeout.as_millis()).map_err(|_| Fail::Local(Error::Overflow))?;
        self.retry(|c| {
            let body = match txn {
                Some(t) => c.coord_call(TXN, t, api::INIT_PRODUCER_ID, |h| {
                    codec::init_producer_request(h, Some(t), ms)
                })?,
                None => {
                    let node = c.any()?;
                    c.call(node, api::INIT_PRODUCER_ID, |h| {
                        codec::init_producer_request(h, None, ms)
                    })?
                }
            };
            Ok((codec::init_producer(&body)?, body))
        })
    }
}

impl ProducerLink for Client {
    fn init_producer(
        &mut self,
        txn: Option<&str>,
        timeout: Duration,
    ) -> KResult<((i64, i16), Vec<u8>)> {
        Client::init_producer(self, txn, timeout)
    }

    fn coordinated<S>(
        &mut self,
        state: &mut S,
        kind: i8,
        key: &str,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<()>,
    ) -> KResult<()> {
        self.retry(|c| {
            let body = c.coord_call(kind, key, api_key, |h| encode(state, h))?;
            accept(state, &body)
        })
    }

    fn to_leader<S>(
        &mut self,
        state: &mut S,
        topic: &str,
        partition: i32,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<i64>,
    ) -> KResult<i64> {
        self.retry(|c| {
            let node = c.leader(topic, partition)?;
            let body = c.call(node, api_key, |h| encode(state, h))?;
            accept(state, &body)
        })
    }
}
