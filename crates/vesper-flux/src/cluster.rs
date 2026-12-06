//! Deterministic multi-worker Flux execution under SimPulse, with durable
//! sources and sinks, partial recovery, coordinator failover, aligned and
//! unaligned checkpoints, rescaling and checkpoint garbage collection.
//!
//! # Execution
//!
//! [`run_cluster_with`] runs a circuit on N workers plus a checkpoint
//! coordinator, each a SimPulse task, over an [`EpochSource`] (a replayable
//! input log: an [`super::InputLog`] on disk, or a slice). In every epoch each
//! worker reads its split of the epoch (rows at positions `i % N == worker`),
//! routes every row by the partition column of its input and sends one data
//! message per destination (possibly empty: it doubles as that link's
//! end-of-epoch marker).
//!
//! The circuit is *planned* first (`Circuit::plan`): partition keys are
//! propagated through filters, column-preserving maps and key-agreeing
//! unions, and every join input whose key is not its join key gets an
//! exchange that re-shuffles its delta by the join key. A worker evaluates an
//! epoch's differentiated program in order; at an exchange it scatters its
//! local delta to the workers that own each key and waits for all N parts.
//! Linear operators distribute over the partition sum and every join pairs
//! rows on the worker that owns their key, so the summed worker outputs equal
//! the single-executor outputs at every epoch.
//!
//! # Checkpoints and the sink
//!
//! Barrier epochs are fixed by the log position (every `checkpoint_interval`
//! epochs and after the last one). After sending its data for a barrier
//! epoch, a worker sends a barrier on every link.
//!
//! * Aligned: a worker snapshots once barriers from all N peers arrived and
//!   it has processed exactly the barrier epoch, and processes no later epoch
//!   before that.
//! * Unaligned: a worker snapshots its executor as soon as the first barrier
//!   arrives, whatever epoch it reached, and keeps processing. Every message
//!   for an epoch between its snapshot and the barrier epoch (received before
//!   or after the snapshot) is recorded as channel state; once the worker has
//!   processed the barrier epoch it writes the channel state as a blob next to
//!   the snapshot. Restore replays the channel state locally to reach the
//!   barrier epoch.
//!
//! Snapshots are durable, incremental LSM spines in the CAS
//! ([`super::DurableCheckpointer`]). A worker's acknowledgement carries its
//! manifest, its channel blob and the outputs of the epochs it computed since
//! the last commit it knows of. The coordinator then, in three separate
//! steps, (1) writes the global manifest to the CAS, (2) commits the covered
//! outputs together with the source offset and the global manifest handle in
//! one sink transaction ([`super::CommitSink`], e.g. a Quarry `WriteTxn`) and
//! (3) tells every worker, and collects the objects only the superseded
//! checkpoint referenced. Visible output therefore never rolls back
//! (exactly-once output), and the sink's commit record is the only durable
//! "how far" state.
//!
//! # Faults
//!
//! * Whole cluster ([`FaultKind::Cluster`]): every worker, the coordinator,
//!   all in-flight messages and staged outputs are lost. All workers restore
//!   from the sink's last commit and replay the log from the next epoch.
//! * One worker ([`FaultKind::Worker`]): only that worker's memory and the
//!   messages addressed to it are lost. It restores from the last commit;
//!   every peer resends the messages it buffered for it (upstream backup:
//!   each worker keeps what it sent since the last commit it knows of), and
//!   its regenerated sends are deduplicated by the receivers, which check
//!   that a duplicate equals the original (replay must be deterministic).
//!   Peers keep running; nothing else rolls back.
//! * Coordinator ([`FaultKind::Coordinator`]): pending acknowledgements,
//!   staged outputs and an uncommitted global manifest are lost. The new
//!   coordinator reopens the sink, reads the last commit and asks every
//!   worker to resend its acknowledgements.
//!
//! # Rescaling
//!
//! Keys hash into [`BINS`] bins, and a layout assigns every bin an owner by
//! rendezvous hashing, so going from `n` to `m` workers moves only the bins
//! whose winner changes (about `|n - m| / max(n, m)` of them).
//!
//! If the last commit was made under a different layout or different
//! partition columns, the run first rescales offline: it restores every old
//! worker, sums their input integrals, routes them to the new workers,
//! recomputes every derived integral (gathering exchange inputs globally),
//! checkpoints the new workers, and commits the rescaled global manifest
//! with no outputs.
//!
//! A live rescale ([`LiveRescale`]) happens after a barrier while the job
//! runs, Megaphone-style, one bin at a time: once the barrier commits, every
//! old owner sends each new owner the rows of the bins moving between them
//! and drops them; a new owner adds them to the rows it keeps, rebuilds its
//! derived integrals, checkpoints and reports; the coordinator commits the
//! new layout with no outputs. Workers whose bins do not change switch
//! layouts without waiting and the new manifest reuses their checkpoints.
//! With `migration_bins_per_step` a rescale runs as several such steps at
//! consecutive barriers, each moving a bounded number of bins (grouped by
//! old and new owner, so a step disturbs few workers).
//!
//! A rescale can also be requested at run time ([`RescaleRequest`]). Workers
//! read source epochs only up to a lease of two checkpoint intervals past
//! the last commit they know of. The coordinator turns a request into a live
//! rescale after the first barrier at or past the lease granted before its
//! next commit and records the decision in that commit's global manifest,
//! so no worker has read past the barrier under the old layout, and the
//! decision survives a coordinator failover or a restart (a request waiting
//! for its commit stays queued).
//!
//! A worker or coordinator fault inside a reconfiguration window (between
//! the commit at the barrier and the commit of the new layout) is recovered
//! partially, like any other: a replaced worker restores the commit at the
//! barrier and rejoins the migration (its peers resend migrated bins from
//! upstream backup, and receivers check that a resent part equals the
//! original); a replaced coordinator announces the barrier again and workers
//! that already migrated resend their reports. Only a whole-cluster crash in
//! the window rescales offline.
//!
//! # Scope
//!
//! This is a protocol model on one host. SimPulse orders task steps
//! deterministically and a seeded generator picks link delays; no real
//! network, process isolation or concurrency is involved. The frontier
//! tracker is modelled as a service that survives a coordinator failover (a
//! whole-cluster crash rebuilds it). Garbage collection deletes object files
//! directly; it assumes one cluster per circuit fingerprint writes a store.
use super::checkpoint::durable::{
    BATCH_MAGIC, DurableCheckpointer, MANIFEST_MAGIC, blob_id, parse_manifest, read_blob, storage,
};
use super::checkpoint::{CheckpointLimits, identity};
use super::sink::{CommitRecord, CommitSink, MemorySink};
use super::{Circuit, Executor, Op, Staged, TickInput, apply};
#[cfg(test)]
use crate::CELL_BYTES;
use crate::{DIGEST_BYTES, Error, Frontier, FrontierTicket, Limits, Row, ZSet, splitmix64 as mix};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use vesper_loom_cas::{Domain, ObjectId, Store};
use vesper_simpulse::{Journal, Simulator};

const GLOBAL_MAGIC: &[u8; 8] = b"VFLUXGM3";
const CHANNEL_MAGIC: &[u8; 8] = b"VFLUXCH1";
const BLOB_VERSION: u16 = 1;
/// The reserved u16 after a blob's version.
const BLOB_RESERVED: u16 = 0;
/// Where every Flux blob of a circuit (global and channel blobs, durable
/// manifests and batches) holds its fingerprint: after the magic, the
/// version and the reserved u16. The garbage collector reads this head.
const BLOB_FINGERPRINT_AT: usize = GLOBAL_MAGIC.len() + 2 * size_of::<u16>();
const BLOB_HEAD_BYTES: usize = BLOB_FINGERPRINT_AT + DIGEST_BYTES;
/// A global manifest's per-worker channel tag: no channel blob, or its id.
#[cfg(test)]
const CHANNEL_ABSENT: u8 = 0;
#[cfg(test)]
const CHANNEL_PRESENT: u8 = 1;
/// A channel blob entry's kind: an input data part or an exchange shuffle.
const PART_DATA: u8 = 0;
const PART_SHUFFLE: u8 = 1;
/// Salts of the bin-ownership hash ("bins") and the link-delay generator
/// ("fluxnet").
#[cfg(test)]
const BIN_SALT: u64 = 0x6269_6e73;
const NET_SALT: u64 = 0x666c_7578_6e65_7400;
/// Checkpoint intervals a worker's read lease spans.
const LEASE_INTERVALS: u64 = 2;
const MAX_WORKERS: usize = 64;
/// Runtime rescale decisions one global manifest may record.
const MAX_DECISIONS: usize = 4096;

/// How workers take their part of a checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckpointMode {
    /// Barrier alignment: snapshot exactly at the barrier epoch, blocking.
    Aligned,
    /// Snapshot at the first barrier and persist the channel state.
    Unaligned,
}

/// Cluster shape, checkpoint cadence and simulation bounds.
#[derive(Clone, Debug)]
pub struct ClusterConfig {
    /// 1..=64 workers.
    pub workers: usize,
    /// Partition key column of each circuit input, in declaration order.
    pub partition_columns: Vec<usize>,
    /// Epochs between barriers (>= 1). A barrier always follows the last epoch.
    pub checkpoint_interval: u64,
    /// SimPulse scheduling seed; also seeds link delays.
    pub seed: u64,
    /// Link delays are drawn uniformly from 1..=max_link_delay_ns (>= 1).
    pub max_link_delay_ns: u64,
    /// Scheduled task dispatches before the run fails with a limit error.
    pub max_steps: u64,
    pub checkpoint_limits: CheckpointLimits,
    pub mode: CheckpointMode,
    /// Delete objects only superseded checkpoints reference.
    pub collect_garbage: bool,
    /// Parallelism changes made while the job runs, in increasing epoch
    /// order. `workers` is the parallelism before the first of them.
    pub live_rescales: Vec<LiveRescale>,
    /// Key bins a live rescale moves per reconfiguration step. `0` moves
    /// every bin that changes owner at once; otherwise a rescale runs as a
    /// sequence of steps at consecutive barriers (Megaphone-style gradual
    /// migration), each moving at most this many bins.
    pub migration_bins_per_step: usize,
    /// Rescales requested while the job runs (an operator's request arriving
    /// at a scheduler step). The coordinator turns each into a live rescale
    /// at the first barrier no worker may have read past (see the module
    /// docs on leases) and records the decision in the next commit.
    pub rescale_requests: Vec<RescaleRequest>,
}

/// Change the number of workers after a barrier epoch without stopping the
/// job: from `after_epoch + 1` on, `workers` workers run it. The keyed state
/// moves between running workers as messages, one key bin at a time; nothing
/// is restored from storage unless a fault hits the reconfiguration (see the
/// module docs).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveRescale {
    /// A barrier epoch: `(after_epoch + 1) % checkpoint_interval == 0`.
    pub after_epoch: u64,
    /// 1..=64 workers.
    pub workers: usize,
}

/// A rescale an operator asks for while the job runs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RescaleRequest {
    /// Scheduler step at which the request reaches the cluster.
    pub at_step: u64,
    /// 1..=64 workers.
    pub workers: usize,
}

/// Key bins: the unit of keyed-state ownership and migration. A key's bin is
/// fixed; a layout assigns every bin an owner.
pub const BINS: usize = 256;

fn bin_of(key: i64) -> usize {
    crate::port::cl_bin_of(key)
}
#[cfg(test)]
fn bin_of_ref(key: i64) -> usize {
    (mix(u64::from_le_bytes(key.to_le_bytes())) % BINS as u64) as usize
}

/// A bin-to-worker assignment and the number of workers that take part.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Layout {
    workers: usize,
    owner: [u8; BINS],
}
impl Layout {
    /// Rendezvous (highest random weight) hashing over `n` workers: going
    /// from `n` to `m` workers moves only the bins whose winner changes.
    fn uniform(n: usize) -> Self {
        Self {
            workers: n,
            owner: crate::port::cl_layout_uniform(n),
        }
    }
    #[cfg(test)]
    fn uniform_ref(n: usize) -> Self {
        let mut owner = [0u8; BINS];
        for (bin, o) in owner.iter_mut().enumerate() {
            let best = (0..n)
                .max_by_key(|&w| mix(((bin as u64) << u8::BITS | w as u64) ^ BIN_SALT))
                .unwrap_or(0);
            // n <= 64.
            *o = best as u8;
        }
        Self { workers: n, owner }
    }
    fn route(&self, key: i64) -> usize {
        usize::from(self.owner[bin_of(key)])
    }
    fn owner(&self, bin: usize) -> usize {
        usize::from(self.owner[bin])
    }
}

/// The layout generations of a run: generation `g + 1` starts after the
/// barrier `steps[g].0`.
#[derive(Clone, Debug)]
struct Schedule {
    initial: Layout,
    steps: Vec<(u64, Layout)>,
    /// One entry per rescale: the index of its first step and the step count.
    rescales: Vec<(usize, usize)>,
}
impl Schedule {
    fn new(workers: usize) -> Self {
        Self {
            initial: Layout::uniform(workers),
            steps: Vec::new(),
            rescales: Vec::new(),
        }
    }
    fn last(&self) -> &Layout {
        self.steps.last().map_or(&self.initial, |(_, l)| l)
    }
    /// Append a rescale to `m` workers after barrier `after`, split into
    /// steps of at most `per_step` bins (0: one step) at barriers `interval`
    /// apart.
    fn push(&mut self, after: u64, m: usize, per_step: usize, interval: u64) -> Result<(), Error> {
        let from = self.last();
        let last_barrier = self.steps.last().map(|(b, _)| *b);
        let new_steps = crate::port::cl_schedule_push(
            from.workers,
            &from.owner,
            last_barrier,
            after,
            m,
            per_step,
            interval,
            MAX_WORKERS,
        )?;
        let first = self.steps.len();
        let count = new_steps.len();
        for (at, workers, owner) in new_steps {
            self.steps.push((at, Layout { workers, owner }));
        }
        self.rescales.push((first, count));
        Ok(())
    }
    #[cfg(test)]
    fn push_ref(
        &mut self,
        after: u64,
        m: usize,
        per_step: usize,
        interval: u64,
    ) -> Result<(), Error> {
        if m == 0 || m > MAX_WORKERS {
            return Err(Error::Limit("workers"));
        }
        let from = self.last().clone();
        if self.steps.last().is_some_and(|(b, _)| *b >= after) || from.workers == m {
            return Err(Error::Cluster("live rescale schedule"));
        }
        let target = Layout::uniform(m);
        // Move one (old owner, new owner) pair's bins after another, so a
        // step disturbs as few workers as possible.
        let mut moved: Vec<usize> = (0..BINS)
            .filter(|&b| from.owner[b] != target.owner[b])
            .collect();
        moved.sort_by_key(|&b| (from.owner[b], target.owner[b], b));
        let chunk = if per_step == 0 {
            moved.len().max(1)
        } else {
            per_step
        };
        let count = moved.len().div_ceil(chunk).max(1);
        let first = self.steps.len();
        let mut layout = from.clone();
        layout.workers = from.workers.max(m);
        for k in 0..count {
            for &b in moved.iter().skip(k * chunk).take(chunk) {
                layout.owner[b] = target.owner[b];
            }
            let at = (k as u64)
                .checked_mul(interval)
                .and_then(|d| after.checked_add(d))
                .ok_or(Error::Overflow)?;
            let step = if k + 1 == count {
                target.clone()
            } else {
                layout.clone()
            };
            self.steps.push((at, step));
        }
        self.rescales.push((first, count));
        Ok(())
    }
    /// Live rescale steps applied before `epoch` (the layout generation).
    fn gen_at(&self, epoch: u64) -> usize {
        self.steps.iter().take_while(|(b, _)| *b < epoch).count()
    }
    fn layout(&self, generation: usize) -> &Layout {
        match generation {
            0 => &self.initial,
            g => &self.steps[g - 1].1,
        }
    }
    fn layout_at(&self, epoch: u64) -> &Layout {
        self.layout(self.gen_at(epoch))
    }
    fn n_at(&self, epoch: u64) -> usize {
        self.layout_at(epoch).workers
    }
    fn max_workers(&self) -> usize {
        self.steps
            .iter()
            .map(|(_, l)| l.workers)
            .fold(self.initial.workers, usize::max)
    }
    /// The first epoch at or after `from` that worker `w` runs, if any.
    fn activation(&self, w: usize, from: u64) -> Option<u64> {
        if w < self.n_at(from) {
            return Some(from);
        }
        self.steps
            .iter()
            .filter(|(b, l)| *b >= from && w < l.workers)
            .map(|(b, _)| b + 1)
            .next()
    }
    /// The rescale (index) and step number of generation `g`'s transition.
    fn step_of(&self, step: usize) -> (usize, usize, usize) {
        for (i, &(first, count)) in self.rescales.iter().enumerate() {
            if (first..first + count).contains(&step) {
                return (i, step - first, count);
            }
        }
        (0, 0, 1)
    }
}

impl ClusterConfig {
    pub fn new(workers: usize, partition_columns: Vec<usize>) -> Self {
        Self {
            workers,
            partition_columns,
            checkpoint_interval: 2,
            seed: 0,
            max_link_delay_ns: 5_000,
            max_steps: 1_000_000,
            checkpoint_limits: CheckpointLimits::default(),
            mode: CheckpointMode::Aligned,
            collect_garbage: true,
            live_rescales: Vec::new(),
            migration_bins_per_step: 0,
            rescale_requests: Vec::new(),
        }
    }
    /// Reject bad shapes and circuits that cannot be planned.
    pub fn validate(&self, circuit: &Circuit) -> Result<(), Error> {
        if self.workers == 0 || self.workers > MAX_WORKERS {
            return Err(Error::Limit("workers"));
        }
        if self.checkpoint_interval == 0 || self.max_link_delay_ns == 0 || self.max_steps == 0 {
            return Err(Error::Cluster("configuration"));
        }
        for r in &self.rescale_requests {
            if r.workers == 0 || r.workers > MAX_WORKERS {
                return Err(Error::Limit("workers"));
            }
        }
        self.schedule(&[])?;
        circuit.plan(&self.partition_columns).map(|_| ())
    }
    /// The static schedule plus rescales decided at run time (`decided`).
    fn schedule(&self, decided: &[(u64, usize)]) -> Result<Schedule, Error> {
        let mut s = Schedule::new(self.workers);
        for r in &self.live_rescales {
            if r.workers == 0 || r.workers > MAX_WORKERS {
                return Err(Error::Limit("workers"));
            }
            let barrier = r
                .after_epoch
                .checked_add(1)
                .ok_or(Error::Overflow)?
                .is_multiple_of(self.checkpoint_interval);
            if !barrier {
                return Err(Error::Cluster("live rescale schedule"));
            }
            s.push(
                r.after_epoch,
                r.workers,
                self.migration_bins_per_step,
                self.checkpoint_interval,
            )?;
        }
        for &(after, workers) in decided {
            s.push(
                after,
                workers,
                self.migration_bins_per_step,
                self.checkpoint_interval,
            )?;
        }
        Ok(s)
    }
    /// Endpoints the run needs: every worker slot any layout can use.
    fn max_workers(&self) -> Result<usize, Error> {
        Ok(self
            .rescale_requests
            .iter()
            .map(|r| r.workers)
            .fold(self.schedule(&[])?.max_workers(), usize::max))
    }
    /// Exchanges the planner inserts for this configuration.
    pub fn exchanges(&self, circuit: &Circuit) -> Result<usize, Error> {
        Ok(circuit.plan(&self.partition_columns)?.0.exchange_count())
    }
}

/// A replayable, epoch-indexed input source.
pub trait EpochSource {
    fn epochs(&self) -> u64;
    fn read(&self, epoch: u64) -> Result<TickInput, Error>;
}
impl EpochSource for Vec<TickInput> {
    fn epochs(&self) -> u64 {
        self.as_slice().epochs()
    }
    fn read(&self, epoch: u64) -> Result<TickInput, Error> {
        self.as_slice().read(epoch)
    }
}
struct Slice<'a>(&'a [TickInput]);
impl EpochSource for Slice<'_> {
    fn epochs(&self) -> u64 {
        self.0.epochs()
    }
    fn read(&self, epoch: u64) -> Result<TickInput, Error> {
        self.0.read(epoch)
    }
}
impl EpochSource for [TickInput] {
    fn epochs(&self) -> u64 {
        self.len() as u64
    }
    fn read(&self, epoch: u64) -> Result<TickInput, Error> {
        let i = usize::try_from(epoch).map_err(|_| Error::Overflow)?;
        self.get(i).cloned().ok_or(Error::InputCount)
    }
}
impl EpochSource for super::InputLog {
    fn epochs(&self) -> u64 {
        self.len()
    }
    fn read(&self, epoch: u64) -> Result<TickInput, Error> {
        super::InputLog::read(self, epoch)
    }
}

/// What fails.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum FaultKind {
    Cluster,
    Worker(usize),
    Coordinator,
}
/// A fault injected at a scheduler step (which it consumes).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Fault {
    pub step: u64,
    pub kind: FaultKind,
}
impl Fault {
    pub fn cluster(step: u64) -> Self {
        Self {
            step,
            kind: FaultKind::Cluster,
        }
    }
    pub fn worker(step: u64, worker: usize) -> Self {
        Self {
            step,
            kind: FaultKind::Worker(worker),
        }
    }
    pub fn coordinator(step: u64) -> Self {
        Self {
            step,
            kind: FaultKind::Coordinator,
        }
    }
}

/// Progress of the oldest uncommitted checkpoint when a fault hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CheckpointPhase {
    /// No barrier past the last commit is anywhere in the cluster.
    Idle,
    /// Barriers are in flight or partly received; nobody has snapshotted.
    Injected,
    /// Some workers snapshotted (or acknowledged), not all acknowledged.
    Snapshotting,
    /// The coordinator holds every acknowledgement.
    Acknowledged,
    /// The global manifest is in the CAS; the sink has not committed it.
    ManifestWritten,
    /// The sink committed; workers have not been told.
    Committed,
}

/// One committed global checkpoint.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommittedCheckpoint {
    /// Last epoch included in the checkpoint.
    pub after_epoch: u64,
    /// Content identity of the global manifest.
    pub manifest: ObjectId,
    /// Scheduler step at which the sink committed it (0: before this run).
    pub step: u64,
}

/// One fault and its recovery.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Recovery {
    pub step: u64,
    pub kind: FaultKind,
    /// Checkpoint restored, or `None` for the initial state. The coordinator
    /// restores no worker state; it reports the commit it read.
    pub restored: Option<CommittedCheckpoint>,
    pub phase: CheckpointPhase,
    /// The fault hit a live reconfiguration (between the commit at its
    /// barrier and the commit of the new layout). A worker or coordinator
    /// fault there is still recovered partially: the replacement rejoins the
    /// migration from the commit at the barrier.
    pub in_reconfiguration: bool,
}

/// A live rescale performed during the run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LiveMigration {
    pub after_epoch: u64,
    /// Workers taking part before and after this step.
    pub from_workers: usize,
    pub to_workers: usize,
    /// Which live rescale (in schedule order, runtime decisions last) this
    /// step belongs to, the step number within it and its step count.
    pub rescale: usize,
    pub step: usize,
    pub steps_total: usize,
    /// Key bins whose owner changed in this step.
    pub bins_moved: usize,
    /// Workers whose bins did not change: they kept running without
    /// re-checkpointing, and the new layout reuses their checkpoints.
    pub untouched: usize,
    /// Keyed rows (input and exchange integrals) that changed owner.
    pub rows_moved: usize,
    /// Keyed rows in total at the barrier.
    pub rows_total: usize,
    /// Global manifest of the new layout, committed with no outputs.
    pub manifest: ObjectId,
    /// Scheduler steps from the commit at the barrier to the commit of the
    /// new layout. Workers that finished migrating kept processing.
    pub steps: u64,
}

/// A rescale performed before the run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rescale {
    pub from_workers: usize,
    pub to_workers: usize,
    pub from_columns: Vec<usize>,
    pub after_epoch: u64,
    pub manifest: ObjectId,
}

/// Objects deleted by checkpoint garbage collection.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct GcReport {
    /// Collected when a commit superseded a checkpoint.
    pub superseded: usize,
    /// Collected by the final sweep (orphans of failed incarnations and
    /// uncommitted checkpoints).
    pub swept: usize,
    pub bytes: u64,
}

#[derive(Clone, Debug)]
pub struct ClusterRun {
    /// First epoch this run processed.
    pub start_epoch: u64,
    /// Output delta of every epoch from `start_epoch`, summed over workers.
    pub outputs: Vec<ZSet>,
    /// The full materialized view (summed worker views), checked against the
    /// sum of every output the sink holds.
    pub materialized: ZSet,
    pub steps: u64,
    pub messages: u64,
    pub recoveries: Vec<Recovery>,
    pub committed: Vec<CommittedCheckpoint>,
    pub rescale: Option<Rescale>,
    /// Live rescale steps completed in this run (not counting ones a
    /// whole-cluster recovery redid offline: see `recovery_rescales`).
    pub migrations: Vec<LiveMigration>,
    /// Runtime rescale requests turned into live rescales, as
    /// `(after_epoch, workers)`, and requests dropped (no change, or no
    /// barrier left).
    pub decided_rescales: Vec<(u64, usize)>,
    pub dropped_requests: usize,
    /// Offline rescales done by whole-cluster recoveries that restored a
    /// commit made under a layout the schedule had already left.
    pub recovery_rescales: usize,
    /// Exchange nodes in the plan (re-shuffled join inputs).
    pub exchanges: usize,
    /// Spine batches written and reused, and compaction merges, of all
    /// durable worker checkpoints.
    pub arrangements_written: usize,
    pub arrangements_reused: usize,
    pub batches_merged: usize,
    /// Rows written into spine batches by worker checkpoints.
    pub rows_written: usize,
    /// Channel-state blobs written by unaligned checkpoints.
    pub channel_blobs: usize,
    /// Messages resent from upstream buffers to recovering workers.
    pub resent: u64,
    /// Duplicate messages and acknowledgements dropped.
    pub duplicates: u64,
    pub gc: GcReport,
    /// Final cluster watermark (first epoch not processed by every worker).
    pub watermark: i64,
    /// SimPulse scheduling journal of the run.
    pub journal: Journal,
}

/// Split a canonical set by the owner of `row[col]`.
fn split(set: &ZSet, col: usize, layout: &Layout) -> Vec<ZSet> {
    let mut parts: Vec<BTreeMap<Row, i64>> = (0..layout.workers).map(|_| BTreeMap::new()).collect();
    for (row, w) in set.iter() {
        parts[layout.route(row[col])].insert(row.to_vec(), w);
    }
    parts
        .into_iter()
        .map(|rows| ZSet::from_rows(set.width, rows))
        .collect()
}

#[derive(Clone, Debug, PartialEq)]
enum Part {
    Data(Vec<ZSet>),
    Shuffle(usize, ZSet),
}

#[derive(Clone, Debug)]
enum Msg {
    Data {
        epoch: u64,
        from: usize,
        deltas: Vec<ZSet>,
    },
    Shuffle {
        epoch: u64,
        exchange: usize,
        from: usize,
        delta: ZSet,
    },
    Barrier {
        after_epoch: u64,
        from: usize,
    },
    Ack {
        after_epoch: u64,
        worker: usize,
        manifest: ObjectId,
        channel: Option<ObjectId>,
        outputs: Vec<(u64, ZSet)>,
    },
    Committed {
        after_epoch: u64,
    },
    Resync {
        committed: Option<u64>,
    },
    /// Coordinator to every worker: the barrier `after_epoch` of a live
    /// rescale is committed; move keyed state to the new layout.
    Reconfigure {
        after_epoch: u64,
    },
    /// Old owner `from` to new owner: the rows of its keyed integrals
    /// (inputs and exchanges, in node order) in the bins the step moves from
    /// `from` to the receiver. Kept in upstream backup until a later commit,
    /// so a receiver replaced inside the window gets it again.
    Migrate {
        after_epoch: u64,
        from: usize,
        parts: Vec<ZSet>,
    },
    /// New worker to coordinator: its migrated state is checkpointed.
    Migrated {
        after_epoch: u64,
        worker: usize,
        manifest: ObjectId,
    },
}
impl Msg {
    /// Epoch an upstream-buffered message belongs to.
    fn epoch(&self) -> u64 {
        match self {
            Msg::Data { epoch, .. } | Msg::Shuffle { epoch, .. } => *epoch,
            Msg::Barrier { after_epoch, .. } => *after_epoch,
            Msg::Migrate { after_epoch, .. } => after_epoch.saturating_add(1),
            _ => u64::MAX,
        }
    }
}

/// FIFO links with seeded delays: a link's delivery times never decrease and
/// equal times keep send order, so per-link order is preserved.
struct Net {
    queue: BTreeMap<(usize, u64, u64), (usize, Msg)>,
    link_clock: BTreeMap<(usize, usize), u64>,
    rng: u64,
    seq: u64,
    max_delay: u64,
    sent: u64,
}
impl Net {
    fn send(&mut self, now: u64, from: usize, to: usize, msg: Msg) -> Result<(), Error> {
        self.rng = self.rng.wrapping_add(1);
        let delay = 1 + mix(self.rng) % self.max_delay;
        let earliest = now.checked_add(delay).ok_or(Error::Overflow)?;
        let clock = self.link_clock.entry((from, to)).or_insert(0);
        let at = earliest.max(*clock);
        *clock = at;
        self.seq = self.seq.checked_add(1).ok_or(Error::Overflow)?;
        self.sent = self.sent.checked_add(1).ok_or(Error::Overflow)?;
        self.queue.insert((to, at, self.seq), (from, msg));
        Ok(())
    }
    fn recv(&mut self, to: usize, now: u64) -> Vec<Msg> {
        let keys: Vec<_> = self
            .queue
            .range((to, 0, 0)..=(to, now, u64::MAX))
            .map(|(k, _)| *k)
            .collect();
        keys.into_iter()
            .filter_map(|k| self.queue.remove(&k).map(|(_, m)| m))
            .collect()
    }
    fn next_delivery(&self, to: usize) -> Option<u64> {
        self.queue
            .range((to, 0, 0)..=(to, u64::MAX, u64::MAX))
            .next()
            .map(|((_, at, _), _)| *at)
    }
    /// Lose every message addressed to `to`.
    fn drop_to(&mut self, to: usize) {
        self.queue.retain(|(dest, _, _), _| *dest != to);
    }
    fn clear(&mut self) {
        self.queue.clear();
        self.link_clock.clear();
    }
    fn barriers_in_flight(&self, after: Option<u64>) -> bool {
        self.queue.values().any(|(_, m)| {
            matches!(m, Msg::Barrier { after_epoch, .. } if after.is_none_or(|c| *after_epoch > c))
        })
    }
}

#[derive(Default)]
struct Inbox {
    data: BTreeMap<usize, Vec<ZSet>>,
    shuffles: BTreeMap<(usize, usize), ZSet>,
}
struct Capture {
    /// First epoch not in the snapshot (its tick count).
    start: u64,
    manifest: ObjectId,
    parts: Vec<(u64, usize, Part)>,
}
struct Worker {
    exec: Executor,
    ckpt: DurableCheckpointer,
    next_epoch: u64,
    next_source: u64,
    inbox: BTreeMap<u64, Inbox>,
    /// The tick of `next_epoch`, paused at an exchange already scattered.
    staged: Option<Staged>,
    barriers: BTreeMap<u64, Vec<bool>>,
    last_snapshot: Option<u64>,
    captures: BTreeMap<u64, Capture>,
    acked: BTreeMap<u64, (ObjectId, Option<ObjectId>)>,
    outputs: BTreeMap<u64, ZSet>,
    /// Upstream backup: messages sent since the last commit this worker knows of.
    sent: Vec<(usize, Msg)>,
    known: Option<u64>,
    resend: Vec<usize>,
    ticket: Option<FrontierTicket>,
    /// Live rescale steps applied to `exec`'s layout (see `Schedule`).
    generation: usize,
    /// Live rescale barriers whose reconfiguration notice arrived (or are
    /// implied: a worker restored inside a window rejoins it).
    reconfigure: BTreeSet<u64>,
    /// The checkpoint this worker reported for the new layout at a barrier,
    /// resent when a recovered coordinator announces the barrier again.
    migrated: Option<(u64, ObjectId)>,
    /// Barrier whose keyed state this worker already sent out.
    migrated_out: Option<u64>,
    /// Migrated parts received, per barrier and old worker.
    migration_in: BTreeMap<u64, BTreeMap<usize, Vec<ZSet>>>,
}

/// A worker's part of a global checkpoint: its manifest and channel blob.
type WorkerCheckpoint = (ObjectId, Option<ObjectId>);

enum Pending {
    Idle,
    Written {
        after: u64,
        global: ObjectId,
        /// Workers of the layout the record names.
        workers: usize,
        /// A runtime rescale this commit decides, as `(after_epoch, workers)`.
        decision: Option<(u64, usize)>,
    },
    Committed {
        after: u64,
        previous: Option<ObjectId>,
    },
}
struct Coordinator {
    acks: BTreeMap<u64, Vec<Option<WorkerCheckpoint>>>,
    staged: BTreeMap<(u64, usize), ZSet>,
    pending: Pending,
    committed: Option<CommitRecord>,
    resync: bool,
    /// Checkpoints of the new layout's changed workers during a live rescale.
    migrated: BTreeMap<usize, ObjectId>,
    /// Reconfiguration notices sent for this barrier (and at which step).
    reconfiguring: Option<(u64, u64)>,
}
impl Coordinator {
    fn new(committed: Option<CommitRecord>, resync: bool) -> Self {
        Self {
            acks: BTreeMap::new(),
            staged: BTreeMap::new(),
            pending: Pending::Idle,
            committed,
            resync,
            migrated: BTreeMap::new(),
            reconfiguring: None,
        }
    }
    fn epoch(&self) -> Option<u64> {
        self.committed.map(|c| c.after_epoch)
    }
}

#[derive(Clone, Copy, Debug)]
enum Role {
    Worker(usize),
    Coordinator,
}

/// A parsed global manifest.
struct Global {
    plan_fp: [u8; DIGEST_BYTES],
    workers: usize,
    columns: Vec<usize>,
    after_epoch: u64,
    entries: Vec<(ObjectId, Option<ObjectId>)>,
    layout: Layout,
    /// Workers of the barrier epoch's layout, which sent the messages in the
    /// entries' channel state (a new-layout manifest reuses untouched
    /// workers' entries from the commit at the barrier).
    channel_workers: usize,
    /// Runtime rescale decisions committed so far.
    decisions: Vec<(u64, usize)>,
}

/// One planned layout: the planned circuit, its fingerprint and node keys.
struct Plan {
    circuit: Circuit,
    fingerprint: [u8; DIGEST_BYTES],
    keys: Vec<Option<usize>>,
    columns: Vec<usize>,
}
impl Plan {
    fn new(base: &Circuit, columns: &[usize], limits: CheckpointLimits) -> Result<Self, Error> {
        let (circuit, keys) = base.plan(columns)?;
        let mut budget = limits.budget(&circuit);
        let fingerprint = identity(&circuit, None, limits, &mut budget)?;
        Ok(Self {
            circuit,
            fingerprint,
            keys,
            columns: columns.to_vec(),
        })
    }
}

struct State<'a> {
    base: &'a Circuit,
    base_fp: [u8; DIGEST_BYTES],
    plan: Plan,
    source: &'a dyn EpochSource,
    sink: &'a mut dyn CommitSink,
    cfg: &'a ClusterConfig,
    sched: Schedule,
    /// Runtime rescale decisions committed so far (in the global manifest).
    decided: Vec<(u64, usize)>,
    /// Operator requests that reached the cluster and await a decision. They
    /// stay queued until a commit records the decision, so a coordinator
    /// failover does not lose them.
    requests: Vec<usize>,
    dropped_requests: usize,
    /// Layout of every global manifest this run wrote or read.
    layouts: RefCell<BTreeMap<ObjectId, Layout>>,
    store: &'a Store,
    epochs: u64,
    workers: Vec<Worker>,
    net: Net,
    frontier: Frontier,
    coord: Coordinator,
    done: bool,
    visible: Vec<ZSet>,
    recoveries: Vec<Recovery>,
    history: Vec<CommittedCheckpoint>,
    /// Plan fingerprints whose objects the final sweep may collect.
    sweep_fps: Vec<[u8; DIGEST_BYTES]>,
    written: usize,
    reused: usize,
    merged: usize,
    rows_written: usize,
    channels: usize,
    resent: u64,
    duplicates: u64,
    gc: GcReport,
    /// Endpoint of the coordinator: one past the largest worker index.
    coord_id: usize,
    migrations: Vec<LiveMigration>,
    recovery_rescales: usize,
    /// Keyed rows moved / in total per (barrier, old worker) of the open
    /// reconfiguration.
    moving: BTreeMap<(u64, usize), (usize, usize)>,
}

fn timestamp(epoch: u64) -> Result<i64, Error> {
    i64::try_from(epoch).map_err(|_| Error::Overflow)
}
fn next(epoch: Option<u64>) -> Result<u64, Error> {
    epoch.map_or(Ok(0), |e| e.checked_add(1).ok_or(Error::Overflow))
}

struct Bytes<'a> {
    b: &'a [u8],
    at: usize,
}
impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], Error> {
        let end = self.at.checked_add(n).ok_or(Error::Overflow)?;
        let s = self
            .b
            .get(self.at..end)
            .ok_or(Error::Checkpoint("truncated"))?;
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> Result<u8, Error> {
        Ok(self.take(size_of::<u8>())?[0])
    }
    fn u32(&mut self) -> Result<u32, Error> {
        Ok(u32::from_le_bytes(
            self.take(size_of::<u32>())?
                .try_into()
                .map_err(|_| Error::Overflow)?,
        ))
    }
    fn u64(&mut self) -> Result<u64, Error> {
        Ok(u64::from_le_bytes(
            self.take(size_of::<u64>())?
                .try_into()
                .map_err(|_| Error::Overflow)?,
        ))
    }
    fn usize32(&mut self) -> Result<usize, Error> {
        usize::try_from(self.u32()?).map_err(|_| Error::Overflow)
    }
    fn digest(&mut self) -> Result<[u8; DIGEST_BYTES], Error> {
        self.take(DIGEST_BYTES)?
            .try_into()
            .map_err(|_| Error::Overflow)
    }
}
fn put_u32(out: &mut Vec<u8>, n: usize) -> Result<(), Error> {
    out.extend_from_slice(&u32::try_from(n).map_err(|_| Error::Overflow)?.to_le_bytes());
    Ok(())
}
fn put_set(out: &mut Vec<u8>, set: &ZSet) -> Result<(), Error> {
    out.extend_from_slice(&crate::port::cl_encode_set(set)?);
    Ok(())
}
fn read_set(r: &mut Bytes<'_>, width: usize, rows_left: &mut usize) -> Result<ZSet, Error> {
    crate::port::cl_decode_set(r.b, &mut r.at, width, rows_left)
}
#[cfg(test)]
fn put_set_ref(out: &mut Vec<u8>, set: &ZSet) -> Result<(), Error> {
    put_u32(out, set.width)?;
    put_u32(out, set.len())?;
    for (row, w) in set.entries() {
        for c in row {
            out.extend_from_slice(&c.to_le_bytes());
        }
        out.extend_from_slice(&w.to_le_bytes());
    }
    Ok(())
}
#[cfg(test)]
fn read_set_ref(r: &mut Bytes<'_>, width: usize, rows_left: &mut usize) -> Result<ZSet, Error> {
    if r.usize32()? != width {
        return Err(Error::Checkpoint("channel schema"));
    }
    let count = r.usize32()?;
    *rows_left = rows_left
        .checked_sub(count)
        .ok_or(Error::Limit("checkpoint state"))?;
    let mut rows = BTreeMap::new();
    for _ in 0..count {
        let bytes = r.take((width + 1) * CELL_BYTES)?;
        let cells = bytes.as_chunks::<CELL_BYTES>().0;
        let row: Vec<i64> = cells[..width]
            .iter()
            .map(|c| i64::from_le_bytes(*c))
            .collect();
        let w = i64::from_le_bytes(cells[width]);
        if w == 0 || rows.last_key_value().is_some_and(|(l, _)| l >= &row) {
            return Err(Error::Checkpoint("noncanonical rows"));
        }
        rows.insert(row, w);
    }
    Ok(ZSet::from_rows(width, rows))
}

fn remove_object(store: &Store, id: &ObjectId) -> Result<u64, Error> {
    let path = store.object_path(id);
    let meta = match std::fs::symlink_metadata(&path) {
        Ok(m) => m,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(0),
        Err(_) => return Err(Error::Storage("io")),
    };
    if !meta.is_file() {
        return Err(Error::Storage("wrong object kind"));
    }
    // Objects are read-only; Windows refuses to delete read-only files.
    let mut perms = meta.permissions();
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    let _ = std::fs::set_permissions(&path, perms);
    match std::fs::remove_file(&path) {
        Ok(()) => Ok(meta.len()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(0),
        Err(_) => Err(Error::Storage("io")),
    }
}

impl State<'_> {
    /// Workers that run `epoch`.
    fn n_at(&self, epoch: u64) -> usize {
        self.sched.n_at(epoch)
    }
    fn gen_at(&self, epoch: u64) -> usize {
        self.sched.gen_at(epoch)
    }
    /// The last epoch workers may read while `known` is the last commit they
    /// know of. A runtime rescale decided at a commit takes effect after the
    /// lease that was granted before that commit, so no worker has read past
    /// its barrier under the old layout.
    fn lease(&self, known: Option<u64>) -> u64 {
        let span = self.cfg.checkpoint_interval.saturating_mul(LEASE_INTERVALS);
        known.map_or(span - 1, |c| c.saturating_add(span))
    }
    /// Whether barrier `b` starts a live rescale inside this run.
    fn rescales_after(&self, b: u64) -> bool {
        b < self.last_epoch() && self.gen_at(b + 1) > self.gen_at(b)
    }
    /// Inside a live reconfiguration: the last commit is a rescale barrier
    /// still made under the old layout.
    fn in_reconfiguration(&self, record: Option<CommitRecord>) -> Option<u64> {
        let r = record?;
        let b = r.after_epoch;
        if !self.rescales_after(b) {
            return None;
        }
        let old = match self.layouts.borrow().get(&r.global) {
            Some(l) => l == self.sched.layout_at(b),
            None => r.workers as usize == self.n_at(b),
        };
        old.then_some(b)
    }
    /// Whether worker `w` holds valid state to run `epoch`.
    fn runs(&self, w: usize, epoch: u64) -> bool {
        w < self.n_at(epoch) && self.workers[w].generation == self.gen_at(epoch)
    }
    fn limits(&self) -> Limits {
        self.plan.circuit.limits
    }
    fn last_epoch(&self) -> u64 {
        self.epochs - 1
    }
    fn is_barrier(&self, epoch: u64) -> bool {
        (epoch + 1).is_multiple_of(self.cfg.checkpoint_interval) || epoch == self.last_epoch()
    }

    // ------------------------------------------------------------------
    // Global manifests and channel blobs
    // ------------------------------------------------------------------

    fn write_global(
        &self,
        plan: &Plan,
        layout: &Layout,
        after_epoch: u64,
        entries: &[(ObjectId, Option<ObjectId>)],
        channel_workers: usize,
        decision: Option<(u64, usize)>,
    ) -> Result<ObjectId, Error> {
        let decisions: Vec<_> = self.decided.iter().copied().chain(decision).collect();
        let raw_entries: Vec<([u8; DIGEST_BYTES], Option<[u8; DIGEST_BYTES]>)> = entries
            .iter()
            .map(|(m, ch)| {
                (
                    *m.digest.as_bytes(),
                    ch.as_ref().map(|c| *c.digest.as_bytes()),
                )
            })
            .collect();
        let b = crate::port::cl_encode_global(
            &self.base_fp,
            &plan.fingerprint,
            layout.workers,
            &plan.columns,
            after_epoch,
            &raw_entries,
            &layout.owner,
            channel_workers,
            &decisions,
        )?;
        let id = self
            .store
            .put_blob(Domain::Artifact, &b)
            .map_err(storage)?
            .id;
        self.layouts.borrow_mut().insert(id, layout.clone());
        Ok(id)
    }

    fn read_global(&self, id: &ObjectId) -> Result<Global, Error> {
        let bytes = read_blob(self.store, id, self.cfg.checkpoint_limits.max_bytes)?;
        let decoded = crate::port::cl_decode_global(
            &bytes,
            &self.base_fp,
            self.plan.circuit.inputs.len(),
            MAX_WORKERS,
            MAX_DECISIONS,
        )?;
        let layout = Layout {
            workers: decoded.workers,
            owner: decoded.owner,
        };
        let entries = decoded
            .entries
            .into_iter()
            .map(|(m, ch)| (blob_id(m), ch.map(blob_id)))
            .collect();
        self.layouts.borrow_mut().insert(*id, layout.clone());
        Ok(Global {
            plan_fp: decoded.plan_fp,
            workers: decoded.workers,
            columns: decoded.columns,
            after_epoch: decoded.after_epoch,
            entries,
            layout,
            channel_workers: decoded.channel_workers,
            decisions: decoded.decisions,
        })
    }

    fn write_channel(&self, w: usize, b: u64, cap: &Capture) -> Result<ObjectId, Error> {
        let mut out = Vec::new();
        out.extend_from_slice(CHANNEL_MAGIC);
        out.extend_from_slice(&BLOB_VERSION.to_le_bytes());
        out.extend_from_slice(&BLOB_RESERVED.to_le_bytes());
        out.extend_from_slice(&self.plan.fingerprint);
        put_u32(&mut out, w)?;
        put_u32(&mut out, self.n_at(b))?;
        out.extend_from_slice(&cap.start.to_le_bytes());
        out.extend_from_slice(&b.to_le_bytes());
        put_u32(&mut out, cap.parts.len())?;
        for (epoch, from, part) in &cap.parts {
            match part {
                Part::Data(deltas) => {
                    out.push(PART_DATA);
                    out.extend_from_slice(&epoch.to_le_bytes());
                    put_u32(&mut out, *from)?;
                    put_u32(&mut out, 0)?;
                    put_u32(&mut out, deltas.len())?;
                    for d in deltas {
                        put_set(&mut out, d)?;
                    }
                }
                Part::Shuffle(x, delta) => {
                    out.push(PART_SHUFFLE);
                    out.extend_from_slice(&epoch.to_le_bytes());
                    put_u32(&mut out, *from)?;
                    put_u32(&mut out, *x)?;
                    put_u32(&mut out, 1)?;
                    put_set(&mut out, delta)?;
                }
            }
        }
        if out.len() > self.cfg.checkpoint_limits.max_bytes {
            return Err(Error::Limit("checkpoint bytes"));
        }
        Ok(self
            .store
            .put_blob(Domain::Artifact, &out)
            .map_err(storage)?
            .id)
    }

    /// Parse a channel blob into per-epoch inboxes, checking completeness.
    fn read_channel(
        &self,
        plan: &Plan,
        workers: usize,
        id: &ObjectId,
        w: usize,
        start: u64,
        b: u64,
    ) -> Result<BTreeMap<u64, Inbox>, Error> {
        let limits = self.cfg.checkpoint_limits;
        let bytes = read_blob(self.store, id, limits.max_bytes)?;
        let mut r = Bytes { b: &bytes, at: 0 };
        if r.take(CHANNEL_MAGIC.len())? != CHANNEL_MAGIC
            || r.take(size_of::<u16>())? != BLOB_VERSION.to_le_bytes()
            || r.take(size_of::<u16>())? != BLOB_RESERVED.to_le_bytes()
        {
            return Err(Error::Checkpoint("channel version"));
        }
        if r.digest()? != plan.fingerprint {
            return Err(Error::Checkpoint("channel identity"));
        }
        if r.usize32()? != w || r.usize32()? != workers || r.u64()? != start || r.u64()? != b {
            return Err(Error::Checkpoint("channel header"));
        }
        if start > b {
            return Err(Error::Checkpoint("channel range"));
        }
        let count = r.usize32()?;
        let mut rows_left = limits.max_total_rows;
        let c = &plan.circuit;
        let exchanges = c.exchange_widths();
        let mut inboxes: BTreeMap<u64, Inbox> = BTreeMap::new();
        for _ in 0..count {
            let kind = r.u8()?;
            let epoch = r.u64()?;
            let from = r.usize32()?;
            let x = r.usize32()?;
            let sets = r.usize32()?;
            if epoch < start || epoch > b || from >= workers {
                return Err(Error::Checkpoint("channel entry"));
            }
            let inbox = inboxes.entry(epoch).or_default();
            match kind {
                PART_DATA => {
                    if x != 0 || sets != c.inputs.len() {
                        return Err(Error::Checkpoint("channel entry"));
                    }
                    let mut deltas = Vec::with_capacity(sets);
                    for width in &c.inputs {
                        deltas.push(read_set(&mut r, *width, &mut rows_left)?);
                    }
                    if inbox.data.insert(from, deltas).is_some() {
                        return Err(Error::Checkpoint("channel duplicate"));
                    }
                }
                PART_SHUFFLE => {
                    let width = *exchanges
                        .get(&x)
                        .ok_or(Error::Checkpoint("channel exchange"))?;
                    if sets != 1 {
                        return Err(Error::Checkpoint("channel entry"));
                    }
                    let delta = read_set(&mut r, width, &mut rows_left)?;
                    if inbox.shuffles.insert((x, from), delta).is_some() {
                        return Err(Error::Checkpoint("channel duplicate"));
                    }
                }
                _ => return Err(Error::Checkpoint("channel entry kind")),
            }
        }
        if r.at != bytes.len() {
            return Err(Error::Checkpoint("trailing bytes"));
        }
        for epoch in start..=b {
            let inbox = inboxes.get(&epoch);
            let complete = inbox.is_some_and(|i| {
                i.data.len() == workers
                    && exchanges
                        .keys()
                        .all(|x| (0..workers).all(|f| i.shuffles.contains_key(&(*x, f))))
                    && i.shuffles.len() == exchanges.len() * workers
            });
            if !complete {
                return Err(Error::Checkpoint("channel state incomplete"));
            }
        }
        Ok(inboxes)
    }

    // ------------------------------------------------------------------
    // Restore, rescale and garbage collection
    // ------------------------------------------------------------------

    /// Restore worker `w` of `global` (made by `workers` workers under
    /// `plan`) at the checkpoint epoch, replaying channel state if any.
    fn restore_executor(
        &self,
        plan: &Plan,
        global: &Global,
        w: usize,
    ) -> Result<(Executor, DurableCheckpointer), Error> {
        let limits = self.cfg.checkpoint_limits;
        let (manifest, channel) = global.entries[w];
        let mut exec = plan.circuit.clone().executor();
        let mut ckpt = DurableCheckpointer::new();
        let restored = ckpt.restore(&mut exec, self.store, &manifest, limits)?;
        let target = global.after_epoch.checked_add(1).ok_or(Error::Overflow)?;
        match channel {
            None if restored.ticks == target => {}
            None => return Err(Error::Checkpoint("worker checkpoint epoch")),
            Some(ch) => {
                if restored.ticks >= target {
                    return Err(Error::Checkpoint("worker checkpoint epoch"));
                }
                // Channel state holds messages of epochs up to the barrier,
                // sent under the barrier's layout (a new-layout manifest
                // reuses only untouched workers' entries from it).
                let inboxes = self.read_channel(
                    plan,
                    global.channel_workers,
                    &ch,
                    w,
                    restored.ticks,
                    global.after_epoch,
                )?;
                for (_, inbox) in inboxes {
                    let mut deltas = Vec::with_capacity(plan.circuit.inputs.len());
                    for (slot, width) in plan.circuit.inputs.iter().enumerate() {
                        let mut sum = ZSet::empty(*width, plan.circuit.limits)?;
                        for parts in inbox.data.values() {
                            sum = sum.plus(&parts[slot], plan.circuit.limits)?;
                        }
                        deltas.push(sum);
                    }
                    let mut st = exec.stage(&TickInput { deltas })?;
                    while exec.run_stage(&mut st, true)?.is_some() {
                        let x = st.position();
                        let mut sum: Option<ZSet> = None;
                        for ((ex, _), part) in &inbox.shuffles {
                            if *ex == x {
                                sum = Some(match sum {
                                    None => part.clone(),
                                    Some(s) => s.plus(part, plan.circuit.limits)?,
                                });
                            }
                        }
                        exec.provide(&mut st, sum.ok_or(Error::Checkpoint("channel exchange"))?)?;
                    }
                    exec.finish_stage(st)?;
                }
            }
        }
        if exec.ticks() != target {
            return Err(Error::Checkpoint("worker checkpoint epoch"));
        }
        // Received integrals must hold exactly the rows this worker owns.
        for (node, set) in exec.integrals().iter().enumerate() {
            let key = match plan.circuit.nodes[node].op {
                Op::Input(_) | Op::Exchange { .. } => plan.keys[node],
                _ => None,
            };
            if let Some(k) = key
                && set.rows().any(|row| global.layout.route(row[k]) != w)
            {
                return Err(Error::Checkpoint("rows on the wrong worker"));
            }
        }
        Ok((exec, ckpt))
    }

    fn fresh_worker(
        &mut self,
        exec: Executor,
        ckpt: DurableCheckpointer,
        known: Option<u64>,
    ) -> Result<Worker, Error> {
        let start = next(known)?;
        Ok(Worker {
            exec,
            ckpt,
            next_epoch: start,
            next_source: start,
            inbox: BTreeMap::new(),
            staged: None,
            barriers: BTreeMap::new(),
            last_snapshot: known,
            captures: BTreeMap::new(),
            acked: BTreeMap::new(),
            outputs: BTreeMap::new(),
            sent: Vec::new(),
            known,
            resend: Vec::new(),
            ticket: None,
            generation: self.gen_at(start),
            reconfigure: BTreeSet::new(),
            migrated_out: None,
            migration_in: BTreeMap::new(),
            migrated: None,
        })
    }

    /// A worker slot that runs no epoch from `next(known)` on: it waits for
    /// the live rescale that activates it, if any, and holds no state.
    fn idle_worker(&mut self, w: usize, known: Option<u64>) -> Result<Worker, Error> {
        let exec = self.plan.circuit.clone().executor();
        let mut worker = self.fresh_worker(exec, DurableCheckpointer::new(), known)?;
        match self.sched.activation(w, next(known)?) {
            Some(at) => {
                worker.next_epoch = at;
                worker.next_source = at;
                // State arrives by migration at the barrier before `at`.
                worker.generation = self.gen_at(at).saturating_sub(1);
            }
            None => {
                worker.next_epoch = u64::MAX;
                worker.next_source = u64::MAX;
            }
        }
        Ok(worker)
    }

    /// A worker restored from the sink's last commit (or initial).
    fn restored_worker(&mut self, record: Option<CommitRecord>, w: usize) -> Result<Worker, Error> {
        let start = next(record.map(|r| r.after_epoch))?;
        // Inside a live reconfiguration the commit still has the old layout:
        // restore it, and the worker then takes part in the migration.
        let window = self.in_reconfiguration(record);
        let layout = match window {
            Some(b) => self.sched.layout_at(b).clone(),
            None => self.sched.layout_at(start).clone(),
        };
        let mut worker = self.restore_slot(record, w, &layout, window)?;
        // The commit at the barrier is durable, so the reconfiguration
        // notice is implied: the replacement rejoins the migration.
        if let Some(b) = window {
            worker.reconfigure.insert(b);
        }
        Ok(worker)
    }

    fn restore_slot(
        &mut self,
        record: Option<CommitRecord>,
        w: usize,
        layout: &Layout,
        window: Option<u64>,
    ) -> Result<Worker, Error> {
        if w >= layout.workers {
            return self.idle_worker(w, record.map(|r| r.after_epoch));
        }
        match record {
            None => {
                let exec = self.plan.circuit.clone().executor();
                self.fresh_worker(exec, DurableCheckpointer::new(), None)
            }
            Some(r) => {
                let global = self.read_global(&r.global)?;
                if global.plan_fp != self.plan.fingerprint
                    || global.layout != *layout
                    || global.after_epoch != r.after_epoch
                {
                    return Err(Error::Checkpoint("global manifest layout"));
                }
                let (exec, ckpt) = self.restore_executor(&self.plan, &global, w)?;
                let mut worker = self.fresh_worker(exec, ckpt, Some(r.after_epoch))?;
                if let Some(b) = window {
                    worker.generation = self.gen_at(b);
                }
                Ok(worker)
            }
        }
    }

    fn restored_checkpoint(&self, record: Option<CommitRecord>) -> Option<CommittedCheckpoint> {
        record.map(|r| {
            self.history
                .iter()
                .rev()
                .find(|c| c.manifest == r.global)
                .copied()
                .unwrap_or(CommittedCheckpoint {
                    after_epoch: r.after_epoch,
                    manifest: r.global,
                    step: 0,
                })
        })
    }

    /// Every object a global manifest references, including itself.
    fn refs(&self, id: &ObjectId) -> Result<BTreeSet<ObjectId>, Error> {
        let global = self.read_global(id)?;
        if global.plan_fp == self.plan.fingerprint {
            return refs_with(self, &self.plan, id);
        }
        let plan = Plan::new(self.base, &global.columns, self.cfg.checkpoint_limits)?;
        refs_with(self, &plan, id)
    }

    /// Delete what `previous` references and `current` does not.
    fn collect(&mut self, previous: &ObjectId, current: &ObjectId) -> Result<(), Error> {
        if !self.cfg.collect_garbage || previous == current {
            return Ok(());
        }
        let keep = self.refs(current)?;
        let old = self.refs(previous)?;
        for id in old.difference(&keep) {
            let bytes = remove_object(self.store, id)?;
            if bytes > 0 {
                self.gc.superseded += 1;
                self.gc.bytes += bytes;
            }
        }
        Ok(())
    }

    /// Quiescent sweep: delete every Flux object of this circuit's plans that
    /// the current commit does not reference.
    fn sweep(&mut self, current: Option<ObjectId>) -> Result<(), Error> {
        if !self.cfg.collect_garbage {
            return Ok(());
        }
        let keep = match current {
            Some(c) => self.refs(&c)?,
            None => BTreeSet::new(),
        };
        let probe = self.store.object_path(&blob_id([0; DIGEST_BYTES]));
        let Some(base) = probe.parent().and_then(|p| p.parent()) else {
            return Ok(());
        };
        let Ok(dirs) = std::fs::read_dir(base) else {
            return Ok(());
        };
        let mut victims = Vec::new();
        for dir in dirs.flatten() {
            let Ok(files) = std::fs::read_dir(dir.path()) else {
                continue;
            };
            for file in files.flatten() {
                let name = file.file_name();
                let Some(digest) = name.to_str().and_then(vesper_loom_cas::Digest::from_hex) else {
                    continue;
                };
                let id = blob_id(digest.0);
                if keep.contains(&id) {
                    continue;
                }
                let mut head = [0u8; BLOB_HEAD_BYTES];
                let ok = std::fs::File::open(file.path())
                    .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut head));
                if ok.is_err() {
                    continue;
                }
                let magic = &head[..GLOBAL_MAGIC.len()];
                let fp: [u8; DIGEST_BYTES] = head[BLOB_FINGERPRINT_AT..]
                    .try_into()
                    .map_err(|_| Error::Overflow)?;
                let ours = (magic == GLOBAL_MAGIC && fp == self.base_fp)
                    || ([&MANIFEST_MAGIC[..], &BATCH_MAGIC[..], &CHANNEL_MAGIC[..]]
                        .contains(&magic)
                        && self.sweep_fps.contains(&fp));
                if ours {
                    victims.push(id);
                }
            }
        }
        for id in victims {
            let bytes = remove_object(self.store, &id)?;
            if bytes > 0 {
                self.gc.swept += 1;
                self.gc.bytes += bytes;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Faults
    // ------------------------------------------------------------------

    fn phase(&self) -> CheckpointPhase {
        match self.coord.pending {
            Pending::Written { .. } => return CheckpointPhase::ManifestWritten,
            Pending::Committed { .. } => return CheckpointPhase::Committed,
            Pending::Idle => {}
        }
        let committed = self.coord.epoch();
        if self
            .coord
            .acks
            .values()
            .any(|a| a.iter().all(Option::is_some))
        {
            return CheckpointPhase::Acknowledged;
        }
        let snapshotting = !self.coord.acks.is_empty()
            || self.workers.iter().any(|w| {
                !w.captures.is_empty() || w.acked.keys().any(|b| committed.is_none_or(|c| *b > c))
            })
            || self
                .net
                .queue
                .values()
                .any(|(_, m)| matches!(m, Msg::Ack { .. }));
        if snapshotting {
            return CheckpointPhase::Snapshotting;
        }
        if self.workers.iter().any(|w| !w.barriers.is_empty())
            || self.net.barriers_in_flight(committed)
        {
            return CheckpointPhase::Injected;
        }
        CheckpointPhase::Idle
    }

    fn fault(&mut self, kind: FaultKind, step: u64) -> Result<(), Error> {
        let phase = self.phase();
        if let FaultKind::Worker(w) = kind
            && w >= self.coord_id
        {
            return Err(Error::Cluster("fault worker"));
        }
        let durable = self.sink.last_commit()?;
        let in_reconfiguration = self.in_reconfiguration(durable).is_some();
        let restored = {
            match kind {
                FaultKind::Cluster => self.recover_cluster()?,
                FaultKind::Worker(w) => {
                    self.net.drop_to(w);
                    let record = self.sink.last_commit()?;
                    let mut worker = self.restored_worker(record, w)?;
                    // The failed incarnation's hold stays until the replacement
                    // passes it again, so the watermark never regresses.
                    worker.ticket = self.workers[w].ticket.take();
                    self.workers[w] = worker;
                    for (p, peer) in self.workers.iter_mut().enumerate() {
                        if p != w {
                            peer.resend.push(w);
                        }
                    }
                    record
                }
                FaultKind::Coordinator => {
                    self.net.drop_to(self.coord_id);
                    self.sink.crash()?;
                    let record = self.sink.last_commit()?;
                    self.coord = Coordinator::new(record, true);
                    record
                }
            }
        };
        self.recoveries.push(Recovery {
            step,
            kind,
            restored: self.restored_checkpoint(restored),
            phase,
            in_reconfiguration,
        });
        Ok(())
    }

    /// Whole-cluster recovery from the sink's last commit. A commit made
    /// under a layout the schedule has already left (the barrier of an
    /// interrupted live rescale) is rescaled offline first.
    fn recover_cluster(&mut self) -> Result<Option<CommitRecord>, Error> {
        self.net.clear();
        // Recovery reclaims the failed incarnation's holds before replacing it.
        self.retire_all()?;
        self.sink.crash()?;
        let mut record = self.sink.last_commit()?;
        let start = next(record.map(|r| r.after_epoch))?;
        let mut moved = None;
        if let Some(r) = record {
            let global = self.read_global(&r.global)?;
            let target = self.sched.layout_at(start).clone();
            if global.layout != target {
                let (m, _) = rescale_from(self, self.base, &r, &global, &target)?;
                self.recovery_rescales += 1;
                record = self.sink.last_commit()?;
                moved = Some(m);
            }
        }
        self.coord = Coordinator::new(record, false);
        self.frontier = Frontier::new(timestamp(start)?, self.coord_id)?;
        let workers = self.start_workers(record, moved)?;
        self.workers = workers;
        Ok(record)
    }

    /// Every worker slot for a run from `record`: restored (or moved by an
    /// offline rescale) when it runs the next epoch, idle otherwise. Running
    /// workers get a frontier hold.
    fn start_workers(
        &mut self,
        record: Option<CommitRecord>,
        moved: Option<Vec<(Executor, DurableCheckpointer)>>,
    ) -> Result<Vec<Worker>, Error> {
        let known = record.map(|r| r.after_epoch);
        let start = next(known)?;
        let mut moved = moved.map(|m| m.into_iter());
        let mut workers = Vec::with_capacity(self.coord_id);
        for w in 0..self.coord_id {
            let mut worker = match moved.as_mut() {
                Some(m) if w < self.n_at(start) => {
                    let (exec, ckpt) = m.next().ok_or(Error::Cluster("rescale"))?;
                    self.fresh_worker(exec, ckpt, known)?
                }
                _ => self.restored_worker(record, w)?,
            };
            if w < self.n_at(start) {
                worker.ticket = Some(self.frontier.acquire(timestamp(start)?)?);
            }
            workers.push(worker);
        }
        Ok(workers)
    }

    fn retire_all(&mut self) -> Result<(), Error> {
        for w in &mut self.workers {
            if let Some(t) = w.ticket.take() {
                self.frontier.retire(t).map_err(|e| e.error)?;
            }
        }
        Ok(())
    }

    // ------------------------------------------------------------------
    // Workers
    // ------------------------------------------------------------------

    /// Send from worker `w`, keeping data, shuffles, barriers and migrated
    /// bins for replay.
    fn send(&mut self, now: u64, w: usize, to: usize, msg: Msg) -> Result<(), Error> {
        if matches!(
            msg,
            Msg::Data { .. } | Msg::Shuffle { .. } | Msg::Barrier { .. } | Msg::Migrate { .. }
        ) {
            self.workers[w].sent.push((to, msg.clone()));
        }
        self.net.send(now, w, to, msg)
    }

    fn ack(&mut self, now: u64, w: usize, after: u64) -> Result<(), Error> {
        let worker = &self.workers[w];
        let (manifest, channel) = *worker
            .acked
            .get(&after)
            .ok_or(Error::Cluster("missing acknowledgement"))?;
        let outputs: Vec<(u64, ZSet)> = worker
            .outputs
            .range(next(worker.known)?..=after)
            .map(|(e, z)| (*e, z.clone()))
            .collect();
        let coordinator = self.coord_id;
        self.net.send(
            now,
            w,
            coordinator,
            Msg::Ack {
                after_epoch: after,
                worker: w,
                manifest,
                channel,
                outputs,
            },
        )
    }

    fn trim(worker: &mut Worker, committed: u64) {
        if worker.known.is_some_and(|k| k >= committed) {
            return;
        }
        worker.known = Some(committed);
        worker.sent.retain(|(_, m)| m.epoch() > committed);
        worker.outputs.retain(|e, _| *e > committed);
        worker.acked.retain(|b, _| *b > committed);
        worker.captures.retain(|b, _| *b > committed);
        worker.barriers.retain(|b, _| *b > committed);
    }

    /// Record a message for every open unaligned capture it belongs to.
    fn capture(worker: &mut Worker, epoch: u64, from: usize, part: &Part) {
        for (b, cap) in &mut worker.captures {
            if cap.start <= epoch && epoch <= *b {
                cap.parts.push((epoch, from, part.clone()));
            }
        }
    }

    fn deliver(&mut self, w: usize, now: u64, msg: Msg) -> Result<bool, Error> {
        let sched = &self.sched;
        let n_at = |e: u64| sched.n_at(e);
        let worker = &mut self.workers[w];
        match msg {
            Msg::Data {
                epoch,
                from,
                deltas,
            } => {
                if from >= n_at(epoch)
                    || w >= n_at(epoch)
                    || deltas.len() != self.plan.circuit.inputs.len()
                {
                    return Err(Error::Cluster("malformed data"));
                }
                if epoch < worker.next_epoch {
                    self.duplicates += 1;
                    return Ok(false);
                }
                let inbox = worker.inbox.entry(epoch).or_default();
                if let Some(old) = inbox.data.get(&from) {
                    if *old != deltas {
                        return Err(Error::Cluster("nondeterministic replay"));
                    }
                    self.duplicates += 1;
                    return Ok(false);
                }
                let part = Part::Data(deltas.clone());
                inbox.data.insert(from, deltas);
                Self::capture(worker, epoch, from, &part);
                Ok(false)
            }
            Msg::Shuffle {
                epoch,
                exchange,
                from,
                delta,
            } => {
                if from >= n_at(epoch) || w >= n_at(epoch) {
                    return Err(Error::Cluster("malformed shuffle"));
                }
                if epoch < worker.next_epoch {
                    self.duplicates += 1;
                    return Ok(false);
                }
                let inbox = worker.inbox.entry(epoch).or_default();
                if let Some(old) = inbox.shuffles.get(&(exchange, from)) {
                    if *old != delta {
                        return Err(Error::Cluster("nondeterministic replay"));
                    }
                    self.duplicates += 1;
                    return Ok(false);
                }
                let part = Part::Shuffle(exchange, delta.clone());
                inbox.shuffles.insert((exchange, from), delta);
                Self::capture(worker, epoch, from, &part);
                Ok(false)
            }
            Msg::Barrier { after_epoch, from } => {
                let n = n_at(after_epoch);
                if from >= n || w >= n {
                    return Err(Error::Cluster("malformed barrier"));
                }
                if worker.last_snapshot.is_some_and(|s| s >= after_epoch) {
                    self.duplicates += 1;
                    return Ok(false);
                }
                let seen = worker
                    .barriers
                    .entry(after_epoch)
                    .or_insert_with(|| vec![false; n]);
                if std::mem::replace(&mut seen[from], true) {
                    self.duplicates += 1;
                }
                Ok(false)
            }
            Msg::Committed { after_epoch } => {
                Self::trim(worker, after_epoch);
                self.fast_forward(w, after_epoch)
            }
            Msg::Resync { committed } => {
                if let Some(c) = committed {
                    Self::trim(worker, c);
                    if self.fast_forward(w, c)? {
                        return Ok(true);
                    }
                }
                let pending: Vec<u64> = self.workers[w].acked.keys().copied().collect();
                for b in pending {
                    self.ack(now, w, b)?;
                }
                Ok(true)
            }
            Msg::Reconfigure { after_epoch } => {
                let next = after_epoch.checked_add(1).ok_or(Error::Overflow)?;
                if worker.generation >= sched.gen_at(next) {
                    // Already migrated: a recovered coordinator lost the
                    // report, so send it again.
                    if let Some((b, manifest)) = worker.migrated
                        && b == after_epoch
                    {
                        let coordinator = self.coord_id;
                        self.net.send(
                            now,
                            w,
                            coordinator,
                            Msg::Migrated {
                                after_epoch,
                                worker: w,
                                manifest,
                            },
                        )?;
                        return Ok(true);
                    }
                    return Ok(false);
                }
                worker.reconfigure.insert(after_epoch);
                Ok(false)
            }
            Msg::Migrate {
                after_epoch,
                from,
                parts,
            } => {
                let next = after_epoch.checked_add(1).ok_or(Error::Overflow)?;
                if from >= n_at(after_epoch) || w >= n_at(next) {
                    return Err(Error::Cluster("malformed migration"));
                }
                if worker.generation >= sched.gen_at(next) {
                    self.duplicates += 1;
                    return Ok(false);
                }
                let got = worker.migration_in.entry(after_epoch).or_default();
                match got.get(&from) {
                    // Resent from upstream backup after a fault.
                    Some(old) if *old == parts => self.duplicates += 1,
                    Some(_) => return Err(Error::Cluster("nondeterministic migration")),
                    None => {
                        got.insert(from, parts);
                    }
                }
                Ok(false)
            }
            Msg::Ack { .. } | Msg::Migrated { .. } => {
                Err(Error::Cluster("misrouted acknowledgement"))
            }
        }
    }

    /// A worker still replaying epochs that a newer commit covers restores
    /// from that commit instead: peers no longer buffer those epochs.
    fn fast_forward(&mut self, w: usize, committed: u64) -> Result<bool, Error> {
        if self.workers[w].next_epoch > committed {
            return Ok(false);
        }
        let record = self.sink.last_commit()?;
        if record.is_none_or(|r| r.after_epoch < committed) {
            return Err(Error::Cluster("commit notice ahead of the sink"));
        }
        let mut worker = self.restored_worker(record, w)?;
        worker.ticket = self.workers[w].ticket.take();
        self.workers[w] = worker;
        for (p, peer) in self.workers.iter_mut().enumerate() {
            if p != w && !peer.resend.contains(&w) {
                peer.resend.push(w);
            }
        }
        Ok(true)
    }

    fn worker_step(&mut self, w: usize, now: u64) -> Result<bool, Error> {
        // 0. Resend buffered messages to a recovering peer.
        if let Some(peer) = self.workers[w].resend.pop() {
            let msgs: Vec<Msg> = self.workers[w]
                .sent
                .iter()
                .filter(|(to, _)| *to == peer)
                .map(|(_, m)| m.clone())
                .collect();
            for msg in msgs {
                self.resent += 1;
                self.net.send(now, w, peer, msg)?;
            }
            return Ok(true);
        }
        let mut acted = false;
        for msg in self.net.recv(w, now) {
            acted |= self.deliver(w, now, msg)?;
        }
        if acted {
            return Ok(true);
        }
        if self.try_migrate(w, now)? {
            return Ok(true);
        }
        if self.try_snapshot(w, now)? {
            return Ok(true);
        }
        if self.try_capture_ack(w, now)? {
            return Ok(true);
        }
        if self.try_process(w, now)? {
            return Ok(true);
        }
        // Read and scatter the next source epoch, at most one epoch ahead.
        let worker = &self.workers[w];
        if worker.next_source < self.epochs
            && worker.next_source <= worker.next_epoch.saturating_add(1)
            && worker.next_source <= self.lease(worker.known)
            && w < self.n_at(worker.next_source)
        {
            let epoch = worker.next_source;
            let layout = self.sched.layout_at(epoch).clone();
            let n = layout.workers;
            let input = self.source.read(epoch)?;
            let c = &self.plan.circuit;
            if input.deltas.len() != c.inputs.len() {
                return Err(Error::InputCount);
            }
            let mut parts: Vec<Vec<BTreeMap<Row, i64>>> = Vec::with_capacity(n);
            for _ in 0..n {
                let mut v = Vec::with_capacity(c.inputs.len());
                for width in &c.inputs {
                    ZSet::empty(*width, c.limits)?;
                    v.push(BTreeMap::new());
                }
                parts.push(v);
            }
            for (slot, delta) in input.deltas.iter().enumerate() {
                if delta.width != c.inputs[slot] || delta.len() > c.limits.max_input_entries {
                    return Err(Error::Schema);
                }
                let col = self.plan.columns[slot];
                for (i, (row, weight)) in delta.iter().enumerate() {
                    if i % n == w {
                        parts[layout.route(row[col])][slot].insert(row.to_vec(), weight);
                    }
                }
            }
            let parts: Vec<Vec<ZSet>> = parts
                .into_iter()
                .map(|deltas| {
                    deltas
                        .into_iter()
                        .zip(&c.inputs)
                        .map(|(rows, width)| ZSet::from_rows(*width, rows))
                        .collect()
                })
                .collect();
            for (dest, deltas) in parts.into_iter().enumerate() {
                self.send(
                    now,
                    w,
                    dest,
                    Msg::Data {
                        epoch,
                        from: w,
                        deltas,
                    },
                )?;
            }
            if self.is_barrier(epoch) {
                for dest in 0..n {
                    self.send(
                        now,
                        w,
                        dest,
                        Msg::Barrier {
                            after_epoch: epoch,
                            from: w,
                        },
                    )?;
                }
            }
            // A worker the next layout does not include stops reading
            // until a later rescale activates it again.
            self.workers[w].next_source = self.sched.activation(w, epoch + 1).unwrap_or(u64::MAX);
            return Ok(true);
        }
        Ok(false)
    }

    /// Keyed nodes of the planned circuit and their key columns.
    fn keyed(&self) -> Vec<(usize, usize)> {
        self.plan
            .circuit
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, node)| match node.op {
                Op::Input(slot) => Some((i, self.plan.columns[slot])),
                Op::Exchange { key, .. } => Some((i, key)),
                _ => None,
            })
            .collect()
    }

    /// Whether worker `w`'s bins change in the step after generation `g`
    /// (a worker outside either layout counts as changed when it is in one).
    fn touched(&self, g: usize, w: usize) -> bool {
        let (old, new) = (self.sched.layout(g), self.sched.layout(g + 1));
        if w >= old.workers || w >= new.workers {
            return true;
        }
        (0..BINS).any(|b| (old.owner(b) == w) != (new.owner(b) == w))
    }

    /// Per-bin live migration (Megaphone-style) for the step at barrier `b`
    /// (generation `g` to `g + 1`).
    ///
    /// * A worker whose bins do not change switches layouts as soon as it has
    ///   processed and snapshotted `b`: it moves nothing, writes no new
    ///   checkpoint and never waits.
    /// * Once the commit at `b` is announced, an old owner sends each new
    ///   owner the rows of its keyed integrals (inputs and exchanges) in the
    ///   bins that move between them, and drops them. A worker the new
    ///   layout leaves out then retires.
    /// * A new owner that has every part it gains keeps its own rows in the
    ///   bins it keeps, adds the received ones, rebuilds its derived
    ///   integrals locally, checkpoints and reports to the coordinator, then
    ///   runs `b + 1`.
    fn try_migrate(&mut self, w: usize, now: u64) -> Result<bool, Error> {
        let g = self.workers[w].generation;
        let Some(&(b, _)) = self.sched.steps.get(g) else {
            return Ok(false);
        };
        if b >= self.last_epoch() {
            return Ok(false);
        }
        let after = b.checked_add(1).ok_or(Error::Overflow)?;
        let old = self.sched.layout(g).clone();
        let new = self.sched.layout(g + 1).clone();
        let holds = w < old.workers;
        if !holds && w >= new.workers {
            return Ok(false);
        }
        self.workers[w].reconfigure.retain(|x| *x >= b);
        let worker = &self.workers[w];
        // An old worker takes part once it processed (and snapshotted) `b`.
        let ready = !holds
            || (worker.next_epoch == after
                && worker.staged.is_none()
                && worker.last_snapshot.is_some_and(|s| s >= b));
        if !ready {
            return Ok(false);
        }
        let keyed = self.keyed();
        if !self.touched(g, w) {
            let total = keyed
                .iter()
                .map(|&(node, _)| worker.exec.integrals()[node].len())
                .sum();
            self.moving.insert((b, w), (0, total));
            self.workers[w].generation = g + 1;
            return Ok(true);
        }
        if !worker.reconfigure.contains(&b) {
            return Ok(false);
        }
        if holds && worker.migrated_out != Some(b) {
            // Send the bins this worker loses, one message per new owner.
            let integrals = worker.exec.integrals();
            let mut maps: Vec<Vec<(usize, BTreeMap<Row, i64>)>> =
                vec![Vec::with_capacity(keyed.len()); new.workers];
            let (mut moved, mut total) = (0, 0);
            for &(node, key) in &keyed {
                let set = &integrals[node];
                total += set.len();
                for p in &mut maps {
                    p.push((set.width, BTreeMap::new()));
                }
                for (row, weight) in set.iter() {
                    let dest = new.route(row[key]);
                    if dest != w {
                        moved += 1;
                        let last = maps[dest].len() - 1;
                        maps[dest][last].1.insert(row.to_vec(), weight);
                    }
                }
            }
            let parts: Vec<Vec<ZSet>> = maps
                .into_iter()
                .map(|p| {
                    p.into_iter()
                        .map(|(width, rows)| ZSet::from_rows(width, rows))
                        .collect()
                })
                .collect();
            self.moving.insert((b, w), (moved, total));
            let gains_from =
                |dest: usize| (0..BINS).any(|x| old.owner(x) == w && new.owner(x) == dest);
            for (dest, parts) in parts.into_iter().enumerate() {
                if dest == w || !gains_from(dest) {
                    continue;
                }
                self.send(
                    now,
                    w,
                    dest,
                    Msg::Migrate {
                        after_epoch: b,
                        from: w,
                        parts,
                    },
                )?;
            }
            self.workers[w].migrated_out = Some(b);
            if w >= new.workers {
                // Retire: everything this worker computed is in the commit at
                // `b`. Keep what peers already sent for a later activation,
                // and the migration parts for receivers replaced in the window.
                let mut idle = self.idle_worker(w, Some(b))?;
                let old_worker = &mut self.workers[w];
                idle.reconfigure = std::mem::take(&mut old_worker.reconfigure);
                idle.reconfigure.remove(&b);
                idle.inbox = std::mem::take(&mut old_worker.inbox);
                idle.inbox.retain(|e, _| *e > b);
                idle.barriers = std::mem::take(&mut old_worker.barriers);
                idle.barriers.retain(|e, _| *e > b);
                idle.migration_in = std::mem::take(&mut old_worker.migration_in);
                idle.migration_in.retain(|e, _| *e > b);
                idle.sent = std::mem::take(&mut old_worker.sent);
                idle.sent.retain(|(_, m)| m.epoch() > b);
                idle.resend = std::mem::take(&mut old_worker.resend);
                if let Some(t) = self.workers[w].ticket.take() {
                    self.frontier.retire(t).map_err(|e| e.error)?;
                }
                self.workers[w] = idle;
            }
            return Ok(true);
        }
        if w >= new.workers {
            return Ok(false);
        }
        // Receive: every old owner of a bin this worker gains sends once.
        let senders: BTreeSet<usize> = (0..BINS)
            .filter(|&x| new.owner(x) == w && old.owner(x) != w)
            .map(|x| old.owner(x))
            .collect();
        let got = self.workers[w].migration_in.get(&b);
        if senders
            .iter()
            .any(|s| got.is_none_or(|got| !got.contains_key(s)))
        {
            return Ok(false);
        }
        let got = self.workers[w].migration_in.remove(&b).unwrap_or_default();
        let c = &self.plan.circuit;
        let lim = c.limits;
        let limits = self.cfg.checkpoint_limits;
        let mut budget = limits.budget(c);
        let own = holds && self.workers[w].generation == g;
        let mut sums: Vec<ZSet> = Vec::with_capacity(keyed.len());
        for (k, &(node, key)) in keyed.iter().enumerate() {
            let mut own_rows = BTreeMap::new();
            if own {
                for (row, weight) in self.workers[w].exec.integrals()[node].iter() {
                    if new.route(row[key]) == w {
                        own_rows.insert(row.to_vec(), weight);
                    }
                }
            }
            let mut sum = ZSet::from_rows(c.nodes[node].width, own_rows);
            for (from, parts) in &got {
                let part = parts.get(k).ok_or(Error::Cluster("malformed migration"))?;
                if part.width != sum.width
                    || part.rows().any(|row| {
                        let x = bin_of(row[key]);
                        old.owner(x) != *from || new.owner(x) != w
                    })
                {
                    return Err(Error::Cluster("malformed migration"));
                }
                sum = sum.plus(part, lim)?;
            }
            sums.push(sum);
        }
        if got.values().any(|p| p.len() != keyed.len()) || got.keys().any(|f| !senders.contains(f))
        {
            return Err(Error::Cluster("malformed migration"));
        }
        let mut sums = sums.into_iter();
        let mut prior: Vec<ZSet> = Vec::with_capacity(c.nodes.len());
        for node in &c.nodes {
            match &node.op {
                Op::Input(_) | Op::Exchange { .. } => {
                    prior.push(sums.next().ok_or(Error::Cluster("migration"))?);
                }
                op => {
                    let value = apply(op, &prior, lim, &mut budget)?;
                    prior.push(value);
                }
            }
        }
        let exec = Executor::from_state(c.clone(), prior, after, limits)?;
        let mut ckpt = DurableCheckpointer::new();
        let report = ckpt.checkpoint(&exec, self.store, limits)?;
        self.tally(&report);
        let ticket = match self.workers[w].ticket.take() {
            Some(t) => t,
            None => self.frontier.acquire(timestamp(after)?)?,
        };
        let worker = &mut self.workers[w];
        if !holds {
            // An idle slot (possibly activated by a runtime decision).
            worker.next_epoch = after;
            worker.next_source = after;
        }
        worker.exec = exec;
        worker.ckpt = ckpt;
        worker.generation = g + 1;
        worker.ticket = Some(ticket);
        worker.reconfigure.remove(&b);
        worker.last_snapshot = Some(b);
        worker.migrated = Some((b, report.manifest));
        Self::trim(worker, b);
        let coordinator = self.coord_id;
        self.net.send(
            now,
            w,
            coordinator,
            Msg::Migrated {
                after_epoch: b,
                worker: w,
                manifest: report.manifest,
            },
        )?;
        Ok(true)
    }

    fn try_snapshot(&mut self, w: usize, now: u64) -> Result<bool, Error> {
        let limits = self.cfg.checkpoint_limits;
        let generation = match self.workers[w].barriers.first_key_value() {
            Some((&b, _)) => self.gen_at(b),
            None => return Ok(false),
        };
        let worker = &mut self.workers[w];
        let Some((&b, seen)) = worker.barriers.first_key_value() else {
            return Ok(false);
        };
        // A worker waiting for migrated state has nothing to snapshot yet.
        if worker.generation != generation {
            return Ok(false);
        }
        match self.cfg.mode {
            CheckpointMode::Aligned => {
                if !(seen.iter().all(|s| *s)
                    && worker.next_epoch == b + 1
                    && worker.staged.is_none())
                {
                    return Ok(false);
                }
                let report = worker.ckpt.checkpoint(&worker.exec, self.store, limits)?;
                worker.barriers.remove(&b);
                worker.last_snapshot = Some(b);
                worker.acked.insert(b, (report.manifest, None));
                self.tally(&report);
                self.ack(now, w, b)?;
                Ok(true)
            }
            CheckpointMode::Unaligned => {
                if worker.next_epoch > b + 1 {
                    return Err(Error::Cluster("barrier overtaken"));
                }
                let report = worker.ckpt.checkpoint(&worker.exec, self.store, limits)?;
                let start = worker.next_epoch;
                let mut parts = Vec::new();
                for (epoch, inbox) in worker.inbox.range(start..=b) {
                    for (from, deltas) in &inbox.data {
                        parts.push((*epoch, *from, Part::Data(deltas.clone())));
                    }
                    for ((x, from), delta) in &inbox.shuffles {
                        parts.push((*epoch, *from, Part::Shuffle(*x, delta.clone())));
                    }
                }
                worker.captures.insert(
                    b,
                    Capture {
                        start,
                        manifest: report.manifest,
                        parts,
                    },
                );
                worker.barriers.remove(&b);
                worker.last_snapshot = Some(b);
                self.tally(&report);
                Ok(true)
            }
        }
    }

    fn tally(&mut self, report: &super::DurableReport) {
        self.written += report.written;
        self.reused += report.reused;
        self.merged += report.merged;
        self.rows_written += report.rows_written;
    }

    fn try_capture_ack(&mut self, w: usize, now: u64) -> Result<bool, Error> {
        let worker = &self.workers[w];
        let Some((&b, cap)) = worker.captures.first_key_value() else {
            return Ok(false);
        };
        if worker.next_epoch <= b {
            return Ok(false);
        }
        let channel = if cap.start <= b {
            self.channels += 1;
            Some(self.write_channel(w, b, cap)?)
        } else {
            None
        };
        let worker = &mut self.workers[w];
        let cap = worker
            .captures
            .remove(&b)
            .ok_or(Error::Cluster("capture"))?;
        worker.acked.insert(b, (cap.manifest, channel));
        self.ack(now, w, b)?;
        Ok(true)
    }

    fn try_process(&mut self, w: usize, now: u64) -> Result<bool, Error> {
        let epoch = self.workers[w].next_epoch;
        if !self.runs(w, epoch) {
            return Ok(false);
        }
        let layout = self.sched.layout_at(epoch);
        let n = layout.workers;
        let limits = self.limits();
        let aligned = self.cfg.mode == CheckpointMode::Aligned;
        let worker = &mut self.workers[w];
        if aligned
            && worker
                .barriers
                .first_key_value()
                .is_some_and(|(&b, _)| b < worker.next_epoch)
        {
            return Ok(false);
        }
        let Some(inbox) = worker.inbox.get(&epoch) else {
            return Ok(false);
        };
        let mut st = match worker.staged.take() {
            None => {
                if inbox.data.len() != n {
                    return Ok(false);
                }
                let mut deltas = Vec::with_capacity(self.plan.circuit.inputs.len());
                for (slot, width) in self.plan.circuit.inputs.iter().enumerate() {
                    let mut sum = ZSet::empty(*width, limits)?;
                    for parts in inbox.data.values() {
                        sum = sum.plus(&parts[slot], limits)?;
                    }
                    deltas.push(sum);
                }
                worker.exec.stage(&TickInput { deltas })?
            }
            Some(mut st) => {
                let x = st.position();
                let parts: Vec<&ZSet> = inbox
                    .shuffles
                    .range((x, 0)..(x, n))
                    .map(|(_, z)| z)
                    .collect();
                if parts.len() != n {
                    worker.staged = Some(st);
                    return Ok(false);
                }
                let mut sum = parts[0].clone();
                for p in &parts[1..] {
                    sum = sum.plus(p, limits)?;
                }
                worker.exec.provide(&mut st, sum)?;
                st
            }
        };
        match worker.exec.run_stage(&mut st, true)? {
            Some((a, key)) => {
                let x = st.position();
                let pieces = split(st.local(a)?, key, layout);
                worker.staged = Some(st);
                for (dest, delta) in pieces.into_iter().enumerate() {
                    self.send(
                        now,
                        w,
                        dest,
                        Msg::Shuffle {
                            epoch,
                            exchange: x,
                            from: w,
                            delta,
                        },
                    )?;
                }
            }
            None => {
                let out = worker.exec.finish_stage(st)?;
                let next_epoch = epoch.checked_add(1).ok_or(Error::Overflow)?;
                if worker.known.is_none_or(|k| epoch > k) {
                    worker.outputs.insert(epoch, out);
                }
                worker.inbox.remove(&epoch);
                worker.next_epoch = next_epoch;
                let ticket = worker
                    .ticket
                    .take()
                    .ok_or(Error::Cluster("missing ticket"))?;
                if timestamp(next_epoch)? > ticket.timestamp() {
                    match self.frontier.advance(ticket, timestamp(next_epoch)?) {
                        Ok(t) => self.workers[w].ticket = Some(t),
                        Err(e) => {
                            self.workers[w].ticket = Some(e.ticket);
                            return Err(e.error);
                        }
                    }
                } else {
                    worker.ticket = Some(ticket);
                }
            }
        }
        Ok(true)
    }

    // ------------------------------------------------------------------
    // Coordinator
    // ------------------------------------------------------------------

    fn coordinator_step(&mut self, now: u64, step: u64) -> Result<bool, Error> {
        let me = self.coord_id;
        let received = self.net.recv(me, now);
        let got = !received.is_empty();
        for msg in received {
            let (after_epoch, worker, manifest, channel, outputs) = match msg {
                Msg::Ack {
                    after_epoch,
                    worker,
                    manifest,
                    channel,
                    outputs,
                } => (after_epoch, worker, manifest, channel, outputs),
                Msg::Migrated {
                    after_epoch,
                    worker,
                    manifest,
                } => {
                    if self.in_reconfiguration(self.coord.committed) != Some(after_epoch) {
                        self.duplicates += 1;
                        continue;
                    }
                    let g = self.gen_at(after_epoch);
                    if worker >= self.n_at(after_epoch + 1) || !self.touched(g, worker) {
                        return Err(Error::Cluster("malformed acknowledgement"));
                    }
                    // A worker replaced inside the window migrates again and
                    // may report a second checkpoint of the same state; the
                    // first one wins.
                    match self.coord.migrated.entry(worker) {
                        std::collections::btree_map::Entry::Occupied(_) => self.duplicates += 1,
                        std::collections::btree_map::Entry::Vacant(v) => {
                            v.insert(manifest);
                        }
                    }
                    continue;
                }
                _ => return Err(Error::Cluster("misrouted message")),
            };
            let n = self.n_at(after_epoch);
            if worker >= n {
                return Err(Error::Cluster("malformed acknowledgement"));
            }
            let committed = self.coord.epoch();
            for (epoch, out) in outputs {
                if committed.is_some_and(|c| epoch <= c) {
                    continue;
                }
                match self.coord.staged.get(&(epoch, worker)) {
                    Some(old) if *old != out => {
                        return Err(Error::Cluster("nondeterministic output"));
                    }
                    Some(_) => {}
                    None => {
                        self.coord.staged.insert((epoch, worker), out);
                    }
                }
            }
            if committed.is_some_and(|c| after_epoch <= c) {
                self.duplicates += 1;
                continue;
            }
            let slot = &mut self
                .coord
                .acks
                .entry(after_epoch)
                .or_insert_with(|| vec![None; n])[worker];
            match slot {
                None => *slot = Some((manifest, channel)),
                Some(old) if *old == (manifest, channel) => self.duplicates += 1,
                // An unaligned snapshot point depends on timing, so a
                // replaced worker may acknowledge a different, equally valid
                // checkpoint. The first one wins.
                Some(_) if self.cfg.mode == CheckpointMode::Unaligned => self.duplicates += 1,
                Some(_) => return Err(Error::Cluster("nondeterministic checkpoint")),
            }
        }
        if got {
            return Ok(true);
        }
        if self.coord.resync {
            self.coord.resync = false;
            let committed = self.coord.epoch();
            for dest in 0..me {
                self.net.send(now, me, dest, Msg::Resync { committed })?;
            }
            if committed == Some(self.last_epoch()) {
                self.done = true;
            }
            return Ok(true);
        }
        match std::mem::replace(&mut self.coord.pending, Pending::Idle) {
            Pending::Committed { after, previous } => {
                for dest in 0..me {
                    self.net
                        .send(now, me, dest, Msg::Committed { after_epoch: after })?;
                }
                let current = self.coord.committed.map(|c| c.global);
                if let (Some(p), Some(c)) = (previous, current) {
                    self.collect(&p, &c)?;
                }
                if self.in_reconfiguration(self.coord.committed) == Some(after) {
                    self.reconfigure(now, after, step)?;
                }
                if after == self.last_epoch() {
                    self.done = true;
                }
                Ok(true)
            }
            Pending::Written {
                after,
                global,
                workers,
                decision,
            } => {
                if self.frontier.watermark() <= timestamp(after)? {
                    return Err(Error::Cluster("checkpoint ahead of frontier"));
                }
                let width = self.plan.circuit.nodes[self.plan.circuit.output].width;
                let mut outputs = Vec::new();
                for epoch in next(self.coord.epoch())?..=after {
                    let mut sum = ZSet::empty(width, self.limits())?;
                    for w in 0..self.n_at(epoch) {
                        let out = self
                            .coord
                            .staged
                            .get(&(epoch, w))
                            .ok_or(Error::Cluster("missing staged output"))?;
                        sum = sum.plus(out, self.limits())?;
                    }
                    outputs.push((epoch, sum));
                }
                let record = CommitRecord {
                    fingerprint: self.base_fp,
                    after_epoch: after,
                    workers: u32::try_from(workers).map_err(|_| Error::Overflow)?,
                    global,
                };
                let migration = self.in_reconfiguration(self.coord.committed) == Some(after);
                self.sink.commit(&record, &outputs)?;
                // Commit point: nothing fallible follows until the next step.
                let previous = self.coord.committed.map(|c| c.global);
                self.coord.committed = Some(record);
                self.coord.staged.retain(|(e, _), _| *e > after);
                self.coord.acks.retain(|b, _| *b > after);
                self.visible.extend(outputs.into_iter().map(|(_, z)| z));
                self.history.push(CommittedCheckpoint {
                    after_epoch: after,
                    manifest: global,
                    step,
                });
                if let Some((b, m)) = decision {
                    // The decision is durable now; later leases cover it.
                    self.sched.push(
                        b,
                        m,
                        self.cfg.migration_bins_per_step,
                        self.cfg.checkpoint_interval,
                    )?;
                    self.decided.push((b, m));
                    self.requests.remove(0);
                    // The decision reaches every worker with this commit's
                    // notice; idle slots it activates start waiting for it.
                    for w in 0..self.coord_id {
                        if self.workers[w].next_epoch == u64::MAX
                            && let Some(at) = self.sched.activation(w, next(Some(after))?)
                        {
                            let g = self.gen_at(at).saturating_sub(1);
                            let worker = &mut self.workers[w];
                            worker.next_epoch = at;
                            worker.next_source = at;
                            worker.generation = g;
                        }
                    }
                }
                if migration {
                    let started = self.coord.reconfiguring.map_or(step, |(_, s)| s);
                    let g = self.gen_at(after);
                    let (old, new) = (self.sched.layout(g), self.sched.layout(g + 1));
                    let bins_moved = (0..BINS).filter(|&x| old.owner[x] != new.owner[x]).count();
                    let untouched = (0..workers).filter(|&w| !self.touched(g, w)).count();
                    let (rescale, part, parts) = self.sched.step_of(g);
                    let (mut moved, mut total) = (0, 0);
                    for ((b, _), (m, t)) in &self.moving {
                        if *b == after {
                            moved += m;
                            total += t;
                        }
                    }
                    self.moving.retain(|(b, _), _| *b > after);
                    self.migrations.push(LiveMigration {
                        after_epoch: after,
                        from_workers: self.n_at(after),
                        to_workers: workers,
                        rescale,
                        step: part,
                        steps_total: parts,
                        bins_moved,
                        untouched,
                        rows_moved: moved,
                        rows_total: total,
                        manifest: global,
                        steps: step.saturating_sub(started),
                    });
                    self.coord.migrated.clear();
                    self.coord.reconfiguring = None;
                }
                self.coord.pending = Pending::Committed { after, previous };
                Ok(true)
            }
            Pending::Idle => {
                if self.coord.epoch() == Some(self.last_epoch()) {
                    // A recovered coordinator finds everything committed.
                    self.done = true;
                    return Ok(true);
                }
                if let Some(b) = self.in_reconfiguration(self.coord.committed) {
                    // The new layout commits before any later checkpoint.
                    if self.coord.reconfiguring.is_none() {
                        self.reconfigure(now, b, step)?;
                        return Ok(true);
                    }
                    let g = self.gen_at(b);
                    let layout = self.sched.layout(g + 1).clone();
                    let touched: Vec<usize> = (0..layout.workers)
                        .filter(|&w| self.touched(g, w))
                        .collect();
                    if touched.iter().any(|w| !self.coord.migrated.contains_key(w)) {
                        return Ok(false);
                    }
                    // Untouched workers keep their checkpoint at `b`.
                    let committed = self.coord.committed.ok_or(Error::Cluster("migration"))?;
                    let old = self.read_global(&committed.global)?;
                    let mut entries = Vec::with_capacity(layout.workers);
                    for w in 0..layout.workers {
                        entries.push(match self.coord.migrated.get(&w) {
                            Some(m) => (*m, None),
                            None => *old.entries.get(w).ok_or(Error::Cluster("migration"))?,
                        });
                    }
                    let global = self.write_global(
                        &self.plan,
                        &layout,
                        b,
                        &entries,
                        self.sched.layout(g).workers,
                        None,
                    )?;
                    self.coord.pending = Pending::Written {
                        after: b,
                        global,
                        workers: layout.workers,
                        decision: None,
                    };
                    return Ok(true);
                }
                let Some((&after, acks)) = self.coord.acks.first_key_value() else {
                    return Ok(false);
                };
                if acks.iter().any(Option::is_none) {
                    return Ok(false);
                }
                let n = acks.len();
                let entries: Vec<_> = acks.iter().flatten().copied().collect();
                let decision = self.decide(after);
                let layout = self.sched.layout_at(after).clone();
                let global = self.write_global(
                    &self.plan,
                    &layout,
                    after,
                    &entries,
                    layout.workers,
                    decision,
                )?;
                self.coord.pending = Pending::Written {
                    after,
                    global,
                    workers: n,
                    decision,
                };
                Ok(true)
            }
        }
    }

    /// Turn the oldest queued rescale request into a decision recorded by the
    /// commit at `after`: a live rescale after the first barrier that is past
    /// both the lease granted before this commit (no worker has read beyond
    /// it) and the last scheduled step. Requests that change nothing, or
    /// find no barrier before the last epoch, or exceed `MAX_DECISIONS`, are
    /// dropped.
    fn decide(&mut self, after: u64) -> Option<(u64, usize)> {
        loop {
            let &m = self.requests.first()?;
            let interval = self.cfg.checkpoint_interval;
            let mut b = self.lease(self.coord.epoch()).max(after);
            if let Some(&(last, _)) = self.sched.steps.last() {
                b = b.max(last.saturating_add(interval));
            }
            // A manifest records at most MAX_DECISIONS decisions (the
            // reader's limit), so a job past it rejects further requests.
            if m != self.sched.last().workers
                && b < self.last_epoch()
                && self.decided.len() < MAX_DECISIONS
            {
                return Some((b, m));
            }
            self.requests.remove(0);
            self.dropped_requests += 1;
        }
    }

    /// Announce the live rescale at the committed barrier `b`.
    fn reconfigure(&mut self, now: u64, b: u64, step: u64) -> Result<(), Error> {
        let me = self.coord_id;
        for dest in 0..me {
            self.net
                .send(now, me, dest, Msg::Reconfigure { after_epoch: b })?;
        }
        self.coord.reconfiguring = Some((b, step));
        Ok(())
    }
}

fn sim_error<E>(_: E) -> Error {
    Error::Cluster("simulator")
}

/// Run `inputs` (one tick per epoch) on a simulated cluster with an in-memory
/// sink, crashing the whole cluster at each scheduler step in `crash_steps`
/// and recovering from the last committed checkpoint.
pub fn run_cluster(
    circuit: &Circuit,
    inputs: &[TickInput],
    cfg: &ClusterConfig,
    crash_steps: &[u64],
    store: &Store,
) -> Result<ClusterRun, Error> {
    let faults: Vec<Fault> = crash_steps.iter().map(|s| Fault::cluster(*s)).collect();
    let mut sink = MemorySink::new();
    run_cluster_with(circuit, &Slice(inputs), &mut sink, store, cfg, &faults)
}

/// Run every epoch of `source` that `sink` has not committed yet, on a
/// simulated cluster with the given faults (see the module docs).
/// Deterministic for a fixed configuration, seed, input, sink state and
/// fault schedule.
pub fn run_cluster_with(
    circuit: &Circuit,
    source: &dyn EpochSource,
    sink: &mut dyn CommitSink,
    store: &Store,
    cfg: &ClusterConfig,
    faults: &[Fault],
) -> Result<ClusterRun, Error> {
    cfg.validate(circuit)?;
    let limits = cfg.checkpoint_limits;
    limits.validate()?;
    let mut budget = limits.budget(circuit);
    let base_fp = identity(circuit, None, limits, &mut budget)?;
    let plan = Plan::new(circuit, &cfg.partition_columns, limits)?;
    let width = circuit.nodes[circuit.output].width;
    let epochs = source.epochs();
    let record = sink.last_commit()?;
    if let Some(r) = record
        && r.fingerprint != base_fp
    {
        return Err(Error::Checkpoint("sink belongs to another circuit"));
    }
    let exchanges = plan.circuit.exchange_count();
    let sweep_fps = vec![plan.fingerprint];
    let max_workers = cfg.max_workers()?;
    let mut state = State {
        base: circuit,
        base_fp,
        plan,
        source,
        sink,
        cfg,
        sched: cfg.schedule(&[])?,
        decided: Vec::new(),
        requests: Vec::new(),
        dropped_requests: 0,
        layouts: RefCell::new(BTreeMap::new()),
        store,
        epochs,
        workers: Vec::new(),
        net: Net {
            queue: BTreeMap::new(),
            link_clock: BTreeMap::new(),
            rng: mix(cfg.seed ^ NET_SALT),
            seq: 0,
            max_delay: cfg.max_link_delay_ns,
            sent: 0,
        },
        frontier: Frontier::new(0, max_workers)?,
        coord: Coordinator::new(record, false),
        done: false,
        visible: Vec::new(),
        recoveries: Vec::new(),
        history: Vec::new(),
        sweep_fps,
        written: 0,
        reused: 0,
        merged: 0,
        rows_written: 0,
        channels: 0,
        resent: 0,
        duplicates: 0,
        gc: GcReport::default(),
        coord_id: max_workers,
        migrations: Vec::new(),
        recovery_rescales: 0,
        moving: BTreeMap::new(),
    };
    let start = next(record.map(|r| r.after_epoch))?;
    if record.is_some_and(|r| r.after_epoch >= epochs) {
        return Err(Error::Checkpoint("sink is ahead of the source"));
    }
    // Rescale when the committed layout differs from the configured one.
    let mut rescale = None;
    let mut prepared: Option<Vec<(Executor, DurableCheckpointer)>> = None;
    if let Some(r) = record {
        let global = state.read_global(&r.global)?;
        // Runtime rescales an earlier run decided are part of the schedule.
        state.sched = cfg.schedule(&global.decisions)?;
        state.decided = global.decisions.clone();
        state.coord_id = state.coord_id.max(state.sched.max_workers());
        let to = state.sched.layout_at(start).clone();
        if global.layout != to || global.columns != cfg.partition_columns {
            let (moved, manifest) = rescale_from(&mut state, circuit, &r, &global, &to)?;
            rescale = Some(Rescale {
                from_workers: global.workers,
                to_workers: to.workers,
                from_columns: global.columns.clone(),
                after_epoch: r.after_epoch,
                manifest,
            });
            prepared = Some(moved);
        }
    }
    let empty_run = |state: State<'_>, rescale| -> Result<ClusterRun, Error> {
        // Nothing left to run: the view is what the sink already committed.
        let mut materialized = ZSet::empty(width, circuit.limits)?;
        for (_, out) in state.sink.outputs()? {
            materialized = materialized.plus(&out, circuit.limits)?;
        }
        Ok(ClusterRun {
            start_epoch: start,
            outputs: Vec::new(),
            materialized,
            steps: 0,
            messages: 0,
            recoveries: Vec::new(),
            committed: Vec::new(),
            rescale,
            migrations: Vec::new(),
            decided_rescales: Vec::new(),
            dropped_requests: 0,
            recovery_rescales: 0,
            exchanges,
            arrangements_written: state.written,
            arrangements_reused: state.reused,
            batches_merged: state.merged,
            rows_written: state.rows_written,
            channel_blobs: 0,
            resent: 0,
            duplicates: 0,
            gc: state.gc,
            watermark: timestamp(start)?,
            journal: Simulator::<()>::new(cfg.seed).journal().clone(),
        })
    };
    if start >= epochs {
        return empty_run(state, rescale);
    }
    state.frontier = Frontier::new(timestamp(start)?, state.coord_id)?;
    let record = state.sink.last_commit()?;
    state.coord = Coordinator::new(record, false);
    state.workers = state.start_workers(record, prepared)?;
    let mut sim = Simulator::new(cfg.seed);
    for w in 0..state.coord_id {
        sim.spawn(Role::Worker(w)).map_err(sim_error)?;
    }
    sim.spawn(Role::Coordinator).map_err(sim_error)?;
    let mut steps = 0u64;
    while let Some(token) = sim.next_task().map_err(sim_error)? {
        if state.done {
            sim.finish(token).map_err(sim_error)?;
            continue;
        }
        steps = steps.checked_add(1).ok_or(Error::Overflow)?;
        if steps > cfg.max_steps {
            return Err(Error::Limit("simulation steps"));
        }
        let now = sim.now_ns();
        let role = *token.payload();
        for r in cfg.rescale_requests.iter().filter(|r| r.at_step == steps) {
            state.requests.push(r.workers);
        }
        let mut faulted = false;
        for f in faults.iter().filter(|f| f.step == steps) {
            state.fault(f.kind, steps)?;
            faulted = true;
        }
        let acted = faulted
            || match role {
                Role::Worker(w) => state.worker_step(w, now)?,
                Role::Coordinator => state.coordinator_step(now, steps)?,
            };
        if acted {
            sim.yield_task(token).map_err(sim_error)?;
        } else {
            let endpoint = match role {
                Role::Worker(w) => w,
                Role::Coordinator => state.coord_id,
            };
            let wait = state
                .net
                .next_delivery(endpoint)
                .map_or(cfg.max_link_delay_ns, |at| at.saturating_sub(now).max(1));
            sim.sleep(token, wait).map_err(sim_error)?;
        }
    }
    if !state.done || !sim.is_complete() {
        return Err(Error::Cluster("quiescent before completion"));
    }
    // A worker replaced after acknowledging the final checkpoint may still be
    // replaying: deliver the final commit notice, which fast-forwards it.
    let last = state.last_epoch();
    for w in 0..state.coord_id {
        state.fast_forward(w, last)?;
    }
    let watermark = state.frontier.watermark();
    // Cross-check: the sink's outputs integrate to the workers' summed views.
    let mut materialized = ZSet::empty(width, circuit.limits)?;
    for w in &state.workers[..state.n_at(last)] {
        materialized = materialized.plus(w.exec.materialized(), circuit.limits)?;
    }
    let mut committed_total = ZSet::empty(width, circuit.limits)?;
    for (_, out) in state.sink.outputs()? {
        committed_total = committed_total.plus(&out, circuit.limits)?;
    }
    if committed_total != materialized {
        return Err(Error::Cluster("materialized view mismatch"));
    }
    state.retire_all()?;
    if state.frontier.live_holds() != 0 {
        return Err(Error::Cluster("leaked frontier hold"));
    }
    let current = state.coord.committed.map(|c| c.global);
    state.sweep(current)?;
    Ok(ClusterRun {
        start_epoch: start,
        outputs: state.visible,
        materialized,
        steps,
        messages: state.net.sent,
        recoveries: state.recoveries,
        committed: state.history,
        rescale,
        migrations: state.migrations,
        decided_rescales: state.decided,
        dropped_requests: state.dropped_requests + state.requests.len(),
        recovery_rescales: state.recovery_rescales,
        exchanges,
        arrangements_written: state.written,
        arrangements_reused: state.reused,
        batches_merged: state.merged,
        rows_written: state.rows_written,
        channel_blobs: state.channels,
        resent: state.resent,
        duplicates: state.duplicates,
        gc: state.gc,
        watermark,
        journal: sim.journal().clone(),
    })
}

/// Restore every worker of `global`, redistribute their state over
/// `cfg.workers` workers under the configured columns, checkpoint the new
/// workers and commit the rescaled manifest (no outputs).
fn rescale_from(
    state: &mut State<'_>,
    circuit: &Circuit,
    record: &CommitRecord,
    global: &Global,
    to: &Layout,
) -> Result<(Vec<(Executor, DurableCheckpointer)>, ObjectId), Error> {
    let limits = state.cfg.checkpoint_limits;
    let old_plan = Plan::new(circuit, &global.columns, limits)?;
    if old_plan.fingerprint != global.plan_fp || global.after_epoch != record.after_epoch {
        return Err(Error::Checkpoint("global manifest layout"));
    }
    if !state.sweep_fps.contains(&old_plan.fingerprint) {
        state.sweep_fps.push(old_plan.fingerprint);
    }
    let lim = circuit.limits;
    // Gathered (global) sets are bounded by the whole checkpoint's row
    // budget, not one worker's; `Executor::from_state` enforces the
    // per-worker limits again after redistribution.
    let eval = Limits {
        max_rows: lim.max_rows.max(limits.max_total_rows),
        max_input_entries: lim.max_input_entries.max(limits.max_total_rows),
        ..lim
    };
    // Global input integrals: the disjoint union of every old worker's.
    let mut inputs: Vec<ZSet> = circuit
        .inputs
        .iter()
        .map(|w| ZSet::empty(*w, eval))
        .collect::<Result<_, _>>()?;
    for w in 0..global.workers {
        let (exec, _) = state.restore_executor(&old_plan, global, w)?;
        for (node, set) in exec.integrals().iter().enumerate() {
            if let Op::Input(slot) = old_plan.circuit.nodes[node].op {
                inputs[slot] = inputs[slot].plus(set, eval)?;
            }
        }
    }
    let n = to.workers;
    let plan = &state.plan;
    let mut budget = limits.budget(&plan.circuit);
    let mut locals: Vec<Vec<ZSet>> = vec![Vec::new(); n];
    for node in &plan.circuit.nodes {
        match &node.op {
            Op::Input(slot) => {
                for (j, part) in split(&inputs[*slot], plan.columns[*slot], to)
                    .into_iter()
                    .enumerate()
                {
                    locals[j].push(part);
                }
            }
            Op::Exchange { a, key } => {
                let mut whole = ZSet::empty(node.width, eval)?;
                for l in &locals {
                    whole = whole.plus(&l[*a], eval)?;
                }
                for (j, part) in split(&whole, *key, to).into_iter().enumerate() {
                    locals[j].push(part);
                }
            }
            op => {
                for l in &mut locals {
                    let value = apply(op, l, eval, &mut budget)?;
                    l.push(value);
                }
            }
        }
    }
    let ticks = record.after_epoch.checked_add(1).ok_or(Error::Overflow)?;
    let planned = plan.circuit.clone();
    let mut moved = Vec::with_capacity(n);
    let mut entries = Vec::with_capacity(n);
    for prior in locals {
        let exec = Executor::from_state(planned.clone(), prior, ticks, limits)?;
        let mut ckpt = DurableCheckpointer::new();
        let report = ckpt.checkpoint(&exec, state.store, limits)?;
        state.tally(&report);
        entries.push((report.manifest, None));
        moved.push((exec, ckpt));
    }
    let manifest = state.write_global(
        &state.plan,
        to,
        record.after_epoch,
        &entries,
        to.workers,
        None,
    )?;
    let new_record = CommitRecord {
        fingerprint: state.base_fp,
        after_epoch: record.after_epoch,
        workers: u32::try_from(n).map_err(|_| Error::Overflow)?,
        global: manifest,
    };
    state.sink.commit(&new_record, &[])?;
    if state.cfg.collect_garbage {
        // The old layout's objects are referenced by nothing now.
        let keep = state.refs(&manifest)?;
        let old = refs_with(state, &old_plan, &record.global)?;
        for id in old.difference(&keep) {
            let bytes = remove_object(state.store, id)?;
            if bytes > 0 {
                state.gc.superseded += 1;
                state.gc.bytes += bytes;
            }
        }
    }
    Ok((moved, manifest))
}

/// Objects of a global manifest made under `plan`.
fn refs_with(state: &State<'_>, plan: &Plan, id: &ObjectId) -> Result<BTreeSet<ObjectId>, Error> {
    let global = state.read_global(id)?;
    let mut out = BTreeSet::from([*id]);
    let mut budget = state.cfg.checkpoint_limits.budget(&plan.circuit);
    for (m, ch) in &global.entries {
        out.insert(*m);
        if let Some(ch) = ch {
            out.insert(*ch);
        }
        let parsed = parse_manifest(
            state.store,
            m,
            &plan.circuit,
            &plan.fingerprint,
            state.cfg.checkpoint_limits,
            &mut budget,
        )?;
        out.extend(parsed.batches());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cluster_rendezvous_matches_reference() {
        for key in [0i64, -1, 1, 42, i64::MIN, i64::MAX] {
            assert_eq!(bin_of(key), bin_of_ref(key));
        }
        for workers in [1usize, 2, 3, 7, 16, 64] {
            assert_eq!(Layout::uniform(workers), Layout::uniform_ref(workers));
        }
    }

    #[test]
    fn schedule_push_matches_reference() {
        for (init, ops) in [
            (2usize, vec![(10u64, 4usize, 16usize, 5u64), (50, 2, 0, 1)]),
            (4, vec![(0, 0, 1, 1)]),
            (4, vec![(0, MAX_WORKERS + 1, 1, 1)]),
            (4, vec![(0, 4, 1, 1)]),
            (2, vec![(10, 4, 8, u64::MAX)]),
            (2, vec![(10, 4, 32, 2), (12, 3, 16, 1)]),
        ] {
            let mut a = Schedule::new(init);
            let mut b = Schedule::new(init);
            for (after, m, per_step, interval) in ops {
                let ra = a.push(after, m, per_step, interval);
                let rb = b.push_ref(after, m, per_step, interval);
                assert_eq!(ra, rb);
                if ra.is_ok() {
                    assert_eq!(a.steps, b.steps);
                    assert_eq!(a.rescales, b.rescales);
                }
            }
        }
    }

    #[test]
    fn set_codecs_match_reference() {
        let empty = ZSet::from_cells(2, Vec::new());
        let non_empty = ZSet::from_cells(2, vec![1, 10, 3, 2, -5, -1]);
        for set in [&empty, &non_empty] {
            let mut a = Vec::new();
            let mut b = Vec::new();
            assert_eq!(put_set(&mut a, set), put_set_ref(&mut b, set));
            assert_eq!(a, b);
            for (width, limit) in [(2usize, 10usize), (1, 10), (2, 0)] {
                let mut ra = Bytes { b: &a, at: 0 };
                let mut rb = Bytes { b: &b, at: 0 };
                let mut la = limit;
                let mut lb = limit;
                let res_a = read_set(&mut ra, width, &mut la);
                let res_b = read_set_ref(&mut rb, width, &mut lb);
                assert_eq!(res_a, res_b);
                if res_a.is_ok() {
                    assert_eq!(ra.at, rb.at);
                    assert_eq!(la, lb);
                }
            }
        }
        let mut zero_w = Vec::new();
        put_set(&mut zero_w, &non_empty).unwrap();
        let w_pos = 8 + 2 * CELL_BYTES;
        zero_w[w_pos..w_pos + CELL_BYTES].fill(0);
        for buf in [zero_w, vec![0u8; 3], vec![2, 0, 0, 0, 1, 0, 0, 0]] {
            let mut ra = Bytes { b: &buf, at: 0 };
            let mut rb = Bytes { b: &buf, at: 0 };
            let mut la = 10;
            let mut lb = 10;
            assert_eq!(
                read_set(&mut ra, 2, &mut la),
                read_set_ref(&mut rb, 2, &mut lb)
            );
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn encode_global_ref(
        base_fp: &[u8; DIGEST_BYTES],
        plan_fp: &[u8; DIGEST_BYTES],
        layout: &Layout,
        columns: &[usize],
        after_epoch: u64,
        entries: &[(ObjectId, Option<ObjectId>)],
        channel_workers: usize,
        decisions: &[(u64, usize)],
    ) -> Result<Vec<u8>, Error> {
        let mut b = Vec::new();
        b.extend_from_slice(GLOBAL_MAGIC);
        b.extend_from_slice(&BLOB_VERSION.to_le_bytes());
        b.extend_from_slice(&BLOB_RESERVED.to_le_bytes());
        b.extend_from_slice(base_fp);
        b.extend_from_slice(plan_fp);
        put_u32(&mut b, layout.workers)?;
        put_u32(&mut b, columns.len())?;
        for c in columns {
            put_u32(&mut b, *c)?;
        }
        b.extend_from_slice(&after_epoch.to_le_bytes());
        for (m, ch) in entries {
            b.extend_from_slice(m.digest.as_bytes());
            match ch {
                Some(ch) => {
                    b.push(CHANNEL_PRESENT);
                    b.extend_from_slice(ch.digest.as_bytes());
                }
                None => b.push(CHANNEL_ABSENT),
            }
        }
        b.extend_from_slice(&layout.owner);
        put_u32(&mut b, channel_workers)?;
        put_u32(&mut b, decisions.len())?;
        for &(after, w) in decisions {
            b.extend_from_slice(&after.to_le_bytes());
            put_u32(&mut b, w)?;
        }
        Ok(b)
    }

    #[allow(clippy::type_complexity)]
    fn decode_global_ref(
        bytes: &[u8],
        base_fp: &[u8; DIGEST_BYTES],
        expected_cols: usize,
    ) -> Result<
        (
            [u8; DIGEST_BYTES],
            usize,
            Vec<usize>,
            u64,
            Vec<(ObjectId, Option<ObjectId>)>,
            [u8; BINS],
            usize,
            Vec<(u64, usize)>,
        ),
        Error,
    > {
        let mut r = Bytes { b: bytes, at: 0 };
        if r.take(GLOBAL_MAGIC.len())? != GLOBAL_MAGIC
            || r.take(size_of::<u16>())? != BLOB_VERSION.to_le_bytes()
            || r.take(size_of::<u16>())? != BLOB_RESERVED.to_le_bytes()
        {
            return Err(Error::Checkpoint("global manifest version"));
        }
        if r.digest()? != *base_fp {
            return Err(Error::Checkpoint("global manifest identity"));
        }
        let plan_fp = r.digest()?;
        let workers = r.usize32()?;
        if workers == 0 || workers > MAX_WORKERS {
            return Err(Error::Checkpoint("global manifest workers"));
        }
        let cols = r.usize32()?;
        if cols != expected_cols {
            return Err(Error::Checkpoint("global manifest columns"));
        }
        let mut columns = Vec::with_capacity(cols);
        for _ in 0..cols {
            columns.push(r.usize32()?);
        }
        let after_epoch = r.u64()?;
        let mut entries = Vec::with_capacity(workers);
        for _ in 0..workers {
            let m = blob_id(r.digest()?);
            let ch = match r.u8()? {
                CHANNEL_ABSENT => None,
                CHANNEL_PRESENT => Some(blob_id(r.digest()?)),
                _ => return Err(Error::Checkpoint("global manifest channel tag")),
            };
            entries.push((m, ch));
        }
        let mut owner = [0u8; BINS];
        owner.copy_from_slice(r.take(BINS)?);
        if owner.iter().any(|o| usize::from(*o) >= workers) {
            return Err(Error::Checkpoint("global manifest bin owner"));
        }
        let channel_workers = r.usize32()?;
        if channel_workers == 0 || channel_workers > MAX_WORKERS {
            return Err(Error::Checkpoint("global manifest workers"));
        }
        let count = r.usize32()?;
        if count > MAX_DECISIONS {
            return Err(Error::Checkpoint("global manifest decisions"));
        }
        let mut decisions = Vec::with_capacity(count);
        for _ in 0..count {
            let after = r.u64()?;
            let w = r.usize32()?;
            if w == 0 || w > MAX_WORKERS {
                return Err(Error::Checkpoint("global manifest decisions"));
            }
            decisions.push((after, w));
        }
        if r.at != bytes.len() {
            return Err(Error::Checkpoint("trailing bytes"));
        }
        Ok((
            plan_fp,
            workers,
            columns,
            after_epoch,
            entries,
            owner,
            channel_workers,
            decisions,
        ))
    }

    #[test]
    fn global_manifest_codecs_match_reference() {
        let base_fp = [0x11u8; DIGEST_BYTES];
        let plan_fp = [0x22u8; DIGEST_BYTES];
        let layout = Layout::uniform(2);
        let columns = [0usize, 1];
        let entries = vec![
            (
                blob_id([0x33u8; DIGEST_BYTES]),
                Some(blob_id([0x44u8; DIGEST_BYTES])),
            ),
            (blob_id([0x55u8; DIGEST_BYTES]), None),
        ];
        let decisions = vec![(5u64, 2usize), (10, 3)];
        let raw_entries: Vec<([u8; DIGEST_BYTES], Option<[u8; DIGEST_BYTES]>)> = entries
            .iter()
            .map(|(m, ch)| {
                (
                    *m.digest.as_bytes(),
                    ch.as_ref().map(|c| *c.digest.as_bytes()),
                )
            })
            .collect();
        let bytes = crate::port::cl_encode_global(
            &base_fp,
            &plan_fp,
            layout.workers,
            &columns,
            12,
            &raw_entries,
            &layout.owner,
            2,
            &decisions,
        )
        .unwrap();
        let ref_bytes = encode_global_ref(
            &base_fp, &plan_fp, &layout, &columns, 12, &entries, 2, &decisions,
        )
        .unwrap();
        assert_eq!(bytes, ref_bytes);

        let dec =
            crate::port::cl_decode_global(&bytes, &base_fp, 2, MAX_WORKERS, MAX_DECISIONS).unwrap();
        let dec_entries: Vec<(ObjectId, Option<ObjectId>)> = dec
            .entries
            .into_iter()
            .map(|(m, ch)| (blob_id(m), ch.map(blob_id)))
            .collect();
        let ref_dec = decode_global_ref(&bytes, &base_fp, 2).unwrap();
        assert_eq!(
            (
                dec.plan_fp,
                dec.workers,
                dec.columns,
                dec.after_epoch,
                dec_entries,
                dec.owner,
                dec.channel_workers,
                dec.decisions,
            ),
            ref_dec
        );

        let mut bad_ver = bytes.clone();
        bad_ver[0] = b'X';
        let mut bad_id = bytes.clone();
        bad_id[12] ^= 1;
        let mut bad_trailing = bytes.clone();
        bad_trailing.push(0);
        for bad in [bad_ver, bad_id, bad_trailing, bytes[..20].to_vec()] {
            let a = crate::port::cl_decode_global(&bad, &base_fp, 2, MAX_WORKERS, MAX_DECISIONS)
                .map(|_| ());
            let b = decode_global_ref(&bad, &base_fp, 2).map(|_| ());
            assert_eq!(a, b);
        }
    }
}
