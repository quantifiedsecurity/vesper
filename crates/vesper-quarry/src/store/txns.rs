//! The transaction table of the store: active transactions with their row
//! locks and buffered writes, the SIREAD predicates and rw-antidependency
//! edges of serializable ones, and the committed serializable transactions
//! still relevant to them. The Vesper twin is `packages/vesper-quarry-txn`;
//! `txns_diff` runs both on the same scripts.

use super::index;
use super::Isolation;
use crate::Value;
use std::collections::{BTreeMap, BTreeSet, VecDeque};

/// SIREAD predicates of a serializable transaction: rows read, tables
/// scanned (any change to the table conflicts) and index ranges looked up
/// (`(table, column, lo, hi)`: a write whose old or new value is in the
/// range conflicts).
#[derive(Clone, Debug, Default)]
pub(super) struct Reads {
    pub(super) rows: BTreeSet<(u32, u64)>,
    pub(super) tables: BTreeSet<u32>,
    pub(super) ranges: Vec<(u32, usize, Value, Value)>,
}
impl Reads {
    /// Whether writing `(tid, rowid)` from `old` to `new` changes something
    /// these predicates read.
    pub(super) fn hit(
        &self,
        tid: u32,
        rowid: u64,
        old: Option<&[Value]>,
        new: Option<&[Value]>,
    ) -> bool {
        self.tables.contains(&tid)
            || self.rows.contains(&(tid, rowid))
            || self.ranges.iter().any(|(t, col, lo, hi)| {
                *t == tid
                    && [old, new]
                        .into_iter()
                        .flatten()
                        .any(|row| index::within(&row[*col], lo, hi))
            })
    }
}
/// Conflict-graph state of a serializable transaction: its predicates and
/// rw-antidependency edges (`ins`: transactions that read what this one
/// writes; `outs`: transactions that wrote what this one read).
#[derive(Clone, Debug, Default)]
pub(super) struct Ssi {
    pub(super) reads: Reads,
    pub(super) ins: BTreeSet<u64>,
    pub(super) outs: BTreeSet<u64>,
}
/// A committed serializable transaction kept while a transaction that did
/// not see it may still create an edge to it. `end` is its commit
/// timestamp (for a read-only one, the newest timestamp at its commit):
/// a transaction with `snapshot < end` is concurrent with it.
#[derive(Clone, Debug)]
pub(super) struct Done {
    pub(super) end: u64,
    pub(super) ssi: Ssi,
}

#[derive(Debug, Default)]
pub(super) struct TxnState {
    pub(super) snapshot: u64,
    /// `Some` for a serializable transaction.
    pub(super) ssi: Option<Ssi>,
    /// Row values this transaction's snapshot saw for rows it updates or
    /// deletes (for index-range conflicts).
    pub(super) old_rows: BTreeMap<(u32, u64), Vec<Value>>,
    /// (table id, row id) -> new row, or `None` for a delete.
    pub(super) writes: BTreeMap<(u32, u64), Option<Vec<Value>>>,
}

/// The transaction table, guarded by its own mutex (taken last: nothing
/// else is acquired while it is held).
#[derive(Debug, Default)]
pub(super) struct Txns {
    pub(super) active: BTreeMap<u64, TxnState>,
    pub(super) locks: BTreeMap<(u32, u64), u64>,
    /// Next row id per table id (ahead of the meta page while uncommitted
    /// inserts exist; aborted ids are never reused).
    pub(super) next_rowid: BTreeMap<u32, u64>,
    pub(super) next_txn: u64,
    pub(super) visible_ts: u64,
    /// Deferred commits not yet durable: (commit LSN, ts).
    pub(super) pending: VecDeque<(u64, u64)>,
    /// Committed serializable transactions still relevant, by id, and the
    /// writers among them by commit timestamp.
    pub(super) done: BTreeMap<u64, Done>,
    pub(super) done_by_ts: BTreeMap<u64, u64>,
}
impl Txns {
    pub(super) fn ssi_mut(&mut self, id: u64) -> Option<&mut Ssi> {
        match self.active.get_mut(&id) {
            Some(s) => s.ssi.as_mut(),
            None => self.done.get_mut(&id).map(|d| &mut d.ssi),
        }
    }
    /// Records the rw-antidependency `from -> to` (from read what to
    /// writes) between two serializable transactions.
    pub(super) fn edge(&mut self, from: u64, to: u64) {
        if from == to || self.ssi_mut(from).is_none() || self.ssi_mut(to).is_none() {
            return;
        }
        self.ssi_mut(from).expect("tracked").outs.insert(to);
        self.ssi_mut(to).expect("tracked").ins.insert(from);
    }
    /// Cahill's rule: a pivot (an incoming and an outgoing edge) must not
    /// commit, and a transaction next to a committed pivot must abort.
    pub(super) fn dangerous(&self, ssi: &Ssi) -> bool {
        let has_in = !ssi.ins.is_empty();
        let has_out = !ssi.outs.is_empty();
        if has_in && has_out {
            return crate::port::binding::store_ssi_dangerous(true, true, &[]);
        }
        const SSI_NEIGHBOR_STRIDE: usize = 2;
        const SSI_STACK_NEIGHBORS: usize = 32;
        let mut stack = [0u64; SSI_STACK_NEIGHBORS * SSI_NEIGHBOR_STRIDE];
        let mut heap = Vec::new();
        let mut count = 0usize;
        for n in ssi.ins.iter().chain(&ssi.outs) {
            if let Some(d) = self.done.get(n) {
                let pair = [
                    u64::from(!d.ssi.ins.is_empty()),
                    u64::from(!d.ssi.outs.is_empty()),
                ];
                if count < SSI_STACK_NEIGHBORS && heap.is_empty() {
                    let base = count * SSI_NEIGHBOR_STRIDE;
                    stack[base] = pair[0];
                    stack[base + 1] = pair[1];
                } else {
                    if heap.is_empty() {
                        heap.extend_from_slice(&stack[..count * SSI_NEIGHBOR_STRIDE]);
                    }
                    heap.extend_from_slice(&pair);
                }
                count += 1;
            }
        }
        let edges = if heap.is_empty() {
            &stack[..count * SSI_NEIGHBOR_STRIDE]
        } else {
            heap.as_slice()
        };
        crate::port::binding::store_ssi_dangerous(has_in, has_out, edges)
    }
    /// Removes an aborted serializable transaction and its edges.
    pub(super) fn forget(&mut self, id: u64) {
        self.done.remove(&id);
        self.done_by_ts.retain(|_, t| *t != id);
        for ssi in self
            .active
            .values_mut()
            .filter_map(|s| s.ssi.as_mut())
            .chain(self.done.values_mut().map(|d| &mut d.ssi))
        {
            ssi.ins.remove(&id);
            ssi.outs.remove(&id);
        }
    }
    pub(super) fn prunable_ids(&self, visible_ts: u64, oldest: Option<u64>) -> Vec<u64> {
        const SSI_DONE_STRIDE: usize = 2;
        const SSI_STACK_DONE: usize = 32;
        if self.done.is_empty() {
            return Vec::new();
        }
        let (has_oldest, oldest_ts) = match oldest {
            Some(o) => (true, o),
            None => (false, 0),
        };
        let mut stack = [0u64; SSI_STACK_DONE * SSI_DONE_STRIDE];
        let mut heap = Vec::new();
        let n = self.done.len();
        let pairs: &[u64] = if n <= SSI_STACK_DONE {
            for (idx, (&id, d)) in self.done.iter().enumerate() {
                let base = idx * SSI_DONE_STRIDE;
                stack[base] = id;
                stack[base + 1] = d.end;
            }
            &stack[..n * SSI_DONE_STRIDE]
        } else {
            heap.reserve(n * SSI_DONE_STRIDE);
            for (&id, d) in &self.done {
                heap.push(id);
                heap.push(d.end);
            }
            heap.as_slice()
        };
        crate::port::binding::store_ssi_prunable(visible_ts, has_oldest, oldest_ts, pairs)
    }
    /// Drops committed records no transaction can still be concurrent with.
    pub(super) fn prune(&mut self) {
        let oldest = self
            .active
            .values()
            .filter(|s| s.ssi.is_some())
            .map(|s| s.snapshot)
            .min();
        let gone = self.prunable_ids(self.visible_ts, oldest);
        for id in gone {
            self.done.remove(&id);
        }
        let done = &self.done;
        self.done_by_ts.retain(|_, id| done.contains_key(id));
    }
    /// After a serializable read: edges to the writers of versions newer
    /// than the snapshot and to serializable holders of write locks.
    pub(super) fn read_edges(&mut self, reader: u64, newer: &BTreeSet<u64>, locked: &[(u32, u64)]) {
        let mut writers: BTreeSet<u64> = newer
            .iter()
            .filter_map(|ts| self.done_by_ts.get(ts).copied())
            .collect();
        for k in locked {
            if let Some(&owner) = self.locks.get(k) {
                writers.insert(owner);
            }
        }
        for w in writers {
            self.edge(reader, w);
        }
    }
}

/// Why a transaction-table operation refused; the store maps each to its
/// error with the operation's message.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum TxnFault {
    /// The transaction is not active.
    State,
    Limit(&'static str),
    Overflow(&'static str),
    /// Another transaction holds the row's lock.
    Conflict(u64),
    /// The transaction already deleted the row.
    Deleted,
    /// A pivot of the conflict graph: the commit must abort.
    Serialization,
}
pub(super) type TxnResult<T> = Result<T, TxnFault>;

/// What the first half of a row write leaves to the caller.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Lock {
    /// The transaction had written the row: its buffered write is replaced.
    Done,
    /// The row is locked; check the committed versions against this snapshot.
    Check(u64),
}

pub(super) const ACTIVE_LIMIT_MESSAGE: &str = "too many active transactions";
pub(super) const WRITE_LIMIT_MESSAGE: &str = "transaction write limit";
pub(super) const TXN_ID_OVERFLOW_MESSAGE: &str = "transaction ids";
pub(super) const ROW_ID_OVERFLOW_MESSAGE: &str = "row ids";

impl Txns {
    /// Starts a transaction reading the newest visible snapshot: its id and
    /// snapshot.
    pub(super) fn begin(
        &mut self,
        isolation: Isolation,
        max_active: usize,
    ) -> TxnResult<(u64, u64)> {
        if self.active.len() >= max_active {
            return Err(TxnFault::Limit(ACTIVE_LIMIT_MESSAGE));
        }
        let id = self.next_txn;
        self.next_txn = id
            .checked_add(1)
            .ok_or(TxnFault::Overflow(TXN_ID_OVERFLOW_MESSAGE))?;
        let snapshot = self.visible_ts;
        self.active.insert(
            id,
            TxnState {
                snapshot,
                ssi: (isolation == Isolation::Serializable).then(Ssi::default),
                ..TxnState::default()
            },
        );
        Ok((id, snapshot))
    }

    /// Buffers an insert: takes the next row id of `tid` and locks it.
    pub(super) fn insert_row(
        &mut self,
        id: u64,
        tid: u32,
        row: &[Value],
        max_writes: usize,
    ) -> TxnResult<u64> {
        let state = self.active.get_mut(&id).ok_or(TxnFault::State)?;
        if state.writes.len() >= max_writes {
            return Err(TxnFault::Limit(WRITE_LIMIT_MESSAGE));
        }
        let next = self.next_rowid.entry(tid).or_insert(1);
        let rowid = *next;
        *next = rowid
            .checked_add(1)
            .ok_or(TxnFault::Overflow(ROW_ID_OVERFLOW_MESSAGE))?;
        self.locks.insert((tid, rowid), id);
        state.writes.insert((tid, rowid), Some(row.to_vec()));
        Ok(rowid)
    }

    /// Takes the record lock first (no-wait), then looks at the buffered
    /// writes: a row this transaction wrote is replaced in place.
    pub(super) fn lock_write(
        &mut self,
        id: u64,
        tid: u32,
        rowid: u64,
        row: &Option<Vec<Value>>,
        max_writes: usize,
    ) -> TxnResult<Lock> {
        let state = self.active.get_mut(&id).ok_or(TxnFault::State)?;
        if let Some(&owner) = self.locks.get(&(tid, rowid)) {
            if owner != id {
                return Err(TxnFault::Conflict(owner));
            }
        }
        match state.writes.get(&(tid, rowid)).map(Option::is_some) {
            Some(false) => return Err(TxnFault::Deleted),
            Some(true) => {
                state.writes.insert((tid, rowid), row.clone());
                return Ok(Lock::Done);
            }
            None => {}
        }
        if state.writes.len() >= max_writes {
            return Err(TxnFault::Limit(WRITE_LIMIT_MESSAGE));
        }
        self.locks.insert((tid, rowid), id);
        Ok(Lock::Check(state.snapshot))
    }

    /// The committed versions allow the write: buffers it with the row the
    /// snapshot sees.
    pub(super) fn finish_write(
        &mut self,
        id: u64,
        tid: u32,
        rowid: u64,
        row: Option<Vec<Value>>,
        old: Vec<Value>,
    ) {
        let state = self.active.get_mut(&id).expect("active");
        state.writes.insert((tid, rowid), row);
        state.old_rows.insert((tid, rowid), old);
    }

    /// The committed versions refused the write: releases its lock.
    pub(super) fn release_lock(&mut self, tid: u32, rowid: u64) {
        self.locks.remove(&(tid, rowid));
    }

    /// Registers a SIREAD predicate for a serializable transaction; returns
    /// whether it is serializable.
    pub(super) fn siread(&mut self, id: u64, add: impl FnOnce(&mut Reads)) -> TxnResult<bool> {
        let state = self.active.get_mut(&id).ok_or(TxnFault::State)?;
        match state.ssi.as_mut() {
            Some(ssi) => {
                add(&mut ssi.reads);
                Ok(true)
            }
            None => Ok(false),
        }
    }

    /// Whether the transaction has buffered no write.
    pub(super) fn is_read_only(&self, id: u64) -> TxnResult<bool> {
        let state = self.active.get(&id).ok_or(TxnFault::State)?;
        Ok(state.writes.is_empty())
    }

    /// Discards the writes and releases the locks of an active transaction.
    pub(super) fn abort(&mut self, id: u64) -> TxnResult<()> {
        if self.active.remove(&id).is_none() {
            return Err(TxnFault::State);
        }
        self.locks.retain(|_, owner| *owner != id);
        self.forget(id);
        self.prune();
        Ok(())
    }

    /// Commits a transaction without writes: its snapshot. `end` is the
    /// newest committed timestamp.
    pub(super) fn commit_read_only(&mut self, id: u64, end: u64) -> TxnResult<u64> {
        let state = self.active.remove(&id).ok_or(TxnFault::State)?;
        if let Some(ssi) = state.ssi {
            self.done.insert(id, Done { end, ssi });
            if self.dangerous(&self.done[&id].ssi) {
                self.forget(id);
                self.prune();
                return Err(TxnFault::Serialization);
            }
            self.prune();
        }
        Ok(state.snapshot)
    }

    /// The serialization check of a transaction with writes committing at
    /// `ts`; on success the transaction's state, whose writes the commit
    /// group applies.
    pub(super) fn commit_begin(&mut self, id: u64, ts: u64) -> TxnResult<TxnState> {
        let mut state = self.active.remove(&id).ok_or(TxnFault::State)?;
        if let Some(ssi) = state.ssi.take() {
            // The committer joins the retained set before its versions can be
            // seen, so readers find it by timestamp or lock.
            self.done.insert(id, Done { end: ts, ssi });
            self.done_by_ts.insert(ts, id);
            let readers: Vec<u64> = self
                .active
                .iter()
                .filter(|(_, a)| {
                    a.ssi.as_ref().is_some_and(|ssi| {
                        state.writes.iter().any(|(&(tid, rowid), new)| {
                            let old = state.old_rows.get(&(tid, rowid));
                            ssi.reads
                                .hit(tid, rowid, old.map(Vec::as_slice), new.as_deref())
                        })
                    })
                })
                .map(|(&other, _)| other)
                .chain(
                    self.done
                        .iter()
                        .filter(|(&other, d)| {
                            other != id
                                && state.snapshot < d.end
                                && state.writes.iter().any(|(&(tid, rowid), new)| {
                                    let old = state.old_rows.get(&(tid, rowid));
                                    d.ssi.reads.hit(
                                        tid,
                                        rowid,
                                        old.map(Vec::as_slice),
                                        new.as_deref(),
                                    )
                                })
                        })
                        .map(|(&other, _)| other),
                )
                .collect();
            for r in readers {
                self.edge(r, id);
            }
            if self.dangerous(&self.done[&id].ssi) {
                self.forget(id);
                self.locks.retain(|_, owner| *owner != id);
                self.prune();
                return Err(TxnFault::Serialization);
            }
        }
        Ok(state)
    }

    /// The group is installed: releases the locks (so a later writer of the
    /// same row sees the commit's version) and queues the commit.
    pub(super) fn commit_finish(&mut self, id: u64, lsn: u64, ts: u64) {
        self.locks.retain(|_, owner| *owner != id);
        self.pending.push_back((lsn, ts));
    }

    /// Building the commit group failed.
    pub(super) fn commit_failed(&mut self, id: u64, serializable: bool) {
        if serializable {
            self.forget(id);
        }
        self.locks.retain(|_, owner| *owner != id);
        self.prune();
    }

    /// Commits that became durable advance the visible snapshot.
    pub(super) fn refresh_visible(&mut self, durable: u64) {
        while let Some(&(lsn, ts)) = self.pending.front() {
            if lsn > durable {
                break;
            }
            self.visible_ts = ts;
            self.pending.pop_front();
        }
        self.prune();
    }

    /// Every snapshot a present or future transaction can read.
    pub(super) fn snapshots(&self) -> BTreeSet<u64> {
        let mut out: BTreeSet<u64> = self.active.values().map(|s| s.snapshot).collect();
        out.insert(self.visible_ts);
        out
    }
}
