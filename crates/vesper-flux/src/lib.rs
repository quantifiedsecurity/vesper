//! Bounded host implementation of relational DBSP, LSM-spine durable
//! checkpoints in a content-addressed store, a durable input log, an
//! exactly-once Quarry sink and a SimPulse-scheduled multi-worker executor
//! with re-shuffled joins, aligned and unaligned barrier checkpoints, whole,
//! partial and coordinator recovery, rescaling and checkpoint GC.
//! Uses allocating BTreeMaps,
//! checked i128 accumulators and i64 stored weights, not SIMD/arena or compiler lowering.
//! Errors are transactional; tick input is borrowed and all prior integrals survive.
//! Representable accepted computations obey integer arithmetic. Intermediate budget
//! or range failures can reject a computation whose final mathematical result fits.
#![deny(unsafe_code)]

// The Vesper port calls the crypto shim (SASL SCRAM).
extern crate vesper_crypto_sys;

mod circuit;
#[cfg(test)]
mod differential;
mod frontier;
/// The adapters to the Vesper library `flux` (vesper/), where the Z-set
/// kernels, the frontier, the accumulator and the CDC decoder run.
mod port;
#[cfg(test)]
mod security_abba;
mod zset;

pub use circuit::{
    BINS, CdcHeader, CdcPolicy, CheckpointLimits, CheckpointMode, CheckpointPhase, Circuit,
    CircuitBuilder, ClusterConfig, ClusterRun, CommitRecord, CommitSink, CommittedCheckpoint,
    CrashMedium, DurableCheckpointer, DurableReport, DurableRestore, EpochSource, Executor, Fault,
    FaultKind, Field, GcReport, GroupOffsetSource, GroupOffsets, GroupPoll, HeldProduce, Ingested,
    InputLog, KafkaBinding, KafkaCompression, KafkaConfig, KafkaConnection, KafkaGroupConfig,
    KafkaGroupSource, KafkaPosition, KafkaProducer, KafkaRecord, KafkaSasl, KafkaSecurity,
    KafkaSink, KafkaSinkConfig, KafkaSinkStats, KafkaSource, KafkaSourceLimits, KafkaSourceStats,
    KafkaTls, LiveMigration, LiveRescale, LogLimits, LogRecovery, MAX_SPINE_LEVELS, MemorySink,
    NodeId, Predicate, PublishFault, QuarrySink, Recovery, Rescale, RescaleRequest, SaslMechanism,
    SinkRecovery, SourceBinding, TickInput, WeightPolicy, cdc_value, kafka_record,
    read_kafka_output, run_cluster, run_cluster_with,
};
#[doc(hidden)]
pub use circuit::{circuit_plan_rounds, kafka_encode_batch, kafka_wire_rounds};
pub use frontier::{Frontier, FrontierTicket, TicketError};

/// Live allocations of the Vesper port's runtime, for leak tests
/// (`tests/port_memory.rs`).
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    port::live_allocations()
}
pub use zset::{Row, ZSet};

/// Every limit is enforced before its associated growth/work operation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Limits {
    pub max_columns: usize,
    pub max_input_entries: usize,
    pub max_rows: usize,
    pub max_nodes: usize,
    pub max_depth: usize,
    pub max_work: usize,
    pub max_product: usize,
    pub max_output: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_columns: 32,
            max_input_entries: 4096,
            max_rows: 4096,
            max_nodes: 1024,
            max_depth: 128,
            max_work: 1_000_000,
            max_product: 100_000,
            max_output: 4096,
        }
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Error {
    Limit(&'static str),
    Overflow,
    Schema,
    InvalidNode,
    InputCount,
    ForeignTicket,
    StaleTicket,
    WatermarkRegression,
    IdentityExhausted,
    Cdc(&'static str),
    SourceMode,
    Checkpoint(&'static str),
    /// Content-addressed storage failure: missing, corrupt, wrong-kind or IO.
    Storage(&'static str),
    /// The circuit cannot be partitioned by the configured key columns.
    Partition(&'static str),
    /// Simulated cluster protocol violation or exhausted step budget.
    Cluster(&'static str),
    /// Kafka broker, transport or topic-content failure (see
    /// `KafkaConnection::last_error` for the client's message).
    Kafka(&'static str),
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for Error {}

/// Bytes of a BLAKE3 digest: content ids, fingerprints and checksums.
pub(crate) const DIGEST_BYTES: usize = 32;
/// Bytes of one encoded cell or weight (an i64).
pub(crate) const CELL_BYTES: usize = size_of::<i64>();

/// SplitMix64's increment (the golden-ratio gamma), its two finalizer
/// multipliers and its three finalizer shifts.
pub(crate) const SPLITMIX_GAMMA: u64 = 0x9e37_79b9_7f4a_7c15;
pub(crate) const SPLITMIX_MUL_1: u64 = 0xbf58_476d_1ce4_e5b9;
pub(crate) const SPLITMIX_MUL_2: u64 = 0x94d0_49bb_1331_11eb;
pub(crate) const SPLITMIX_SHIFT_1: u32 = 30;
pub(crate) const SPLITMIX_SHIFT_2: u32 = 27;
pub(crate) const SPLITMIX_SHIFT_3: u32 = 31;
/// The 64-bit FNV-1a prime and offset basis.
pub(crate) const FNV_PRIME: u64 = 0x100_0000_01b3;
pub(crate) const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;

/// One SplitMix64 step from `z`: the cluster's bin and link-delay hash and
/// the Kafka sink's output partitioner.
pub(crate) fn splitmix64(mut z: u64) -> u64 {
    z = z.wrapping_add(SPLITMIX_GAMMA);
    z = (z ^ (z >> SPLITMIX_SHIFT_1)).wrapping_mul(SPLITMIX_MUL_1);
    z = (z ^ (z >> SPLITMIX_SHIFT_2)).wrapping_mul(SPLITMIX_MUL_2);
    z ^ (z >> SPLITMIX_SHIFT_3)
}

struct Budget {
    remaining: usize,
}
impl Budget {
    fn new(limits: Limits) -> Self {
        Self {
            remaining: limits.max_work,
        }
    }
    fn charge(&mut self, count: usize) -> Result<(), Error> {
        self.remaining = self
            .remaining
            .checked_sub(count)
            .ok_or(Error::Limit("work"))?;
        Ok(())
    }
}
fn identity() -> Result<u64, Error> {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let mut current = NEXT.load(Ordering::Relaxed);
    loop {
        let next = current.checked_add(1).ok_or(Error::IdentityExhausted)?;
        match NEXT.compare_exchange_weak(current, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(current),
            Err(observed) => current = observed,
        }
    }
}
