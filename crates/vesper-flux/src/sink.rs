//! Transactional output sinks for the cluster's exactly-once commit.
//!
//! A commit makes three things visible together: the output deltas of every
//! epoch the checkpoint covers, the source offset (the last covered epoch of
//! the input log) and the handle of the global checkpoint manifest. Recovery
//! and coordinator failover read the last [`CommitRecord`] back from the sink,
//! so the sink is the single durable source of truth for "how far did we get".
//!
//! [`QuarrySink`] stores the record and the outputs in one Vesper Quarry
//! write transaction (`Db::begin` .. `Db::commit`, which syncs the WAL before
//! returning), so after any crash either the old record and none of the new
//! outputs, or the new record and all of them, are visible. [`MemorySink`]
//! keeps the same protocol in memory and survives simulated crashes, for
//! tests and for [`super::run_cluster`].
#[cfg(test)]
use crate::CELL_BYTES;
#[cfg(test)]
use crate::Row;
use crate::{DIGEST_BYTES, Error, Limits, ZSet};
#[cfg(test)]
use std::collections::BTreeMap;
use std::ops::Range;
use vesper_loom_cas::ObjectId;
use vesper_quarry::device::{Device, FsDevice, SimDevice};
use vesper_quarry::durable::{Db, DbError, DbErrorKind, DbLimits, MAX_VALUE, RecordId, Txn};

use super::checkpoint::durable::blob_id;

/// The durable commit record: source offset plus global checkpoint handle.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommitRecord {
    /// Execution identity of the (unplanned) circuit this sink belongs to.
    pub fingerprint: [u8; DIGEST_BYTES],
    /// Last input-log epoch covered: the committed source offset.
    pub after_epoch: u64,
    /// Workers of the checkpoint the record names.
    pub workers: u32,
    /// Global checkpoint manifest.
    pub global: ObjectId,
}

/// A sink that commits outputs and a [`CommitRecord`] atomically.
pub trait CommitSink {
    /// The last durable commit record, if any.
    fn last_commit(&mut self) -> Result<Option<CommitRecord>, Error>;
    /// Atomically publish `outputs` (epoch, delta) and replace the record.
    /// Epochs must be increasing, after the previous record and at most
    /// `record.after_epoch`; the new record must not move backwards.
    fn commit(&mut self, record: &CommitRecord, outputs: &[(u64, ZSet)]) -> Result<(), Error>;
    /// Simulated crash of the process holding the sink: lose volatile state
    /// and recover from durable state.
    fn crash(&mut self) -> Result<(), Error>;
    /// Every committed output delta, in epoch order.
    fn outputs(&mut self) -> Result<Vec<(u64, ZSet)>, Error>;
}

fn check_commit(
    previous: Option<&CommitRecord>,
    record: &CommitRecord,
    outputs: &[(u64, ZSet)],
) -> Result<(), Error> {
    let epochs: Vec<u64> = outputs.iter().map(|(e, _)| *e).collect();
    let (has_prev, prev_fp, prev_after) = match previous {
        Some(p) => (true, p.fingerprint.as_slice(), p.after_epoch),
        None => (false, [].as_slice(), 0),
    };
    crate::port::sink_check_commit(
        has_prev,
        prev_fp,
        prev_after,
        &record.fingerprint,
        record.after_epoch,
        &epochs,
    )
}

#[cfg(test)]
fn check_commit_ref(
    previous: Option<&CommitRecord>,
    record: &CommitRecord,
    outputs: &[(u64, ZSet)],
) -> Result<(), Error> {
    if let Some(p) = previous {
        if p.fingerprint != record.fingerprint {
            return Err(Error::Checkpoint("sink belongs to another circuit"));
        }
        if record.after_epoch < p.after_epoch {
            return Err(Error::Checkpoint("sink offset regression"));
        }
    }
    let floor = previous.map(|p| p.after_epoch);
    let mut last = floor;
    for (epoch, _) in outputs {
        if last.is_some_and(|l| *epoch <= l) || *epoch > record.after_epoch {
            return Err(Error::Checkpoint("sink output epoch"));
        }
        last = Some(*epoch);
    }
    Ok(())
}

/// In-memory sink whose contents survive [`CommitSink::crash`].
#[derive(Debug, Default)]
pub struct MemorySink {
    record: Option<CommitRecord>,
    outputs: Vec<(u64, ZSet)>,
}
impl MemorySink {
    pub fn new() -> Self {
        Self::default()
    }
}
impl CommitSink for MemorySink {
    fn last_commit(&mut self) -> Result<Option<CommitRecord>, Error> {
        Ok(self.record)
    }
    fn commit(&mut self, record: &CommitRecord, outputs: &[(u64, ZSet)]) -> Result<(), Error> {
        check_commit(self.record.as_ref(), record, outputs)?;
        self.outputs.extend(outputs.iter().cloned());
        self.record = Some(*record);
        Ok(())
    }
    fn crash(&mut self) -> Result<(), Error> {
        Ok(())
    }
    fn outputs(&mut self) -> Result<Vec<(u64, ZSet)>, Error> {
        Ok(self.outputs.clone())
    }
}

/// How a device behaves when the process holding it crashes.
pub trait CrashMedium: Device + Sized {
    /// The device as the next incarnation finds it.
    fn after_crash(self) -> Self;
}
/// A process crash: the OS keeps every completed write, so the files are
/// reopened as they are (Quarry recovery still runs).
impl CrashMedium for FsDevice {
    fn after_crash(self) -> Self {
        self
    }
}
/// The stricter power-loss model: only synced bytes survive.
impl CrashMedium for SimDevice {
    fn after_crash(self) -> Self {
        self.crash(vesper_quarry::device::CrashChoice::LoseUnsynced)
    }
}

/// A borrowed simulated device (lets a test keep it across a failed open).
impl CrashMedium for &mut SimDevice {
    fn after_crash(self) -> Self {
        *self = self.crash(vesper_quarry::device::CrashChoice::LoseUnsynced);
        self
    }
}

/// What [`QuarrySink::open`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SinkRecovery {
    pub record: Option<CommitRecord>,
    pub output_rows: usize,
    /// Transactions Quarry rolled back during recovery.
    pub rolled_back: usize,
}

#[cfg(test)]
const RECORD_TAG: u8 = 1;
#[cfg(test)]
const OUTPUT_TAG: u8 = 2;
/// One per committed epoch, carrying the delta's width, so an empty delta
/// round-trips and every committed epoch stays visible.
#[cfg(test)]
const EPOCH_TAG: u8 = 3;
#[cfg(test)]
const EPOCH_BYTES: usize = 1 + 8 + 4;
#[cfg(test)]
const RECORD_VERSION: u16 = 1;
const RECORD_BYTES: usize = 1 + 2 + DIGEST_BYTES + 8 + 4 + DIGEST_BYTES;
/// A commit record's fields after its tag: version, fingerprint, epoch,
/// workers and the global manifest's digest.
#[cfg(test)]
const RECORD_VERSION_AT: Range<usize> = 1..3;
const RECORD_FINGERPRINT_AT: Range<usize> = 3..35;
#[cfg(test)]
const RECORD_EPOCH_AT: Range<usize> = 35..43;
#[cfg(test)]
const RECORD_WORKERS_AT: Range<usize> = 43..47;
const RECORD_GLOBAL_AT: Range<usize> = 47..RECORD_BYTES;
/// An epoch or output record's epoch after its tag, then an epoch record's
/// width; an output record's weight and width, then its cells.
#[cfg(test)]
const EPOCH_AT: Range<usize> = 1..9;
#[cfg(test)]
const EPOCH_WIDTH_AT: Range<usize> = 9..EPOCH_BYTES;
#[cfg(test)]
const OUTPUT_WEIGHT_AT: Range<usize> = 9..17;
#[cfg(test)]
const OUTPUT_WIDTH_AT: Range<usize> = 17..OUTPUT_HEAD_BYTES;
#[cfg(test)]
const OUTPUT_HEAD_BYTES: usize = 1 + 8 + 8 + 4;
/// Commits between Quarry checkpoints (which truncate the log).
const CHECKPOINT_EVERY: u64 = 8;

fn dberr(e: DbError) -> Error {
    Error::Storage(match e.kind {
        DbErrorKind::Io => "sink io",
        DbErrorKind::Crashed => "sink crashed",
        DbErrorKind::Corrupt => "sink corrupt",
        DbErrorKind::Limit | DbErrorKind::LogFull | DbErrorKind::Full => "sink full",
        _ => "sink",
    })
}

fn encode_record(r: &CommitRecord) -> Vec<u8> {
    crate::port::sink_encode_record(
        &r.fingerprint,
        r.after_epoch,
        r.workers,
        r.global.digest.as_bytes(),
    )
}
fn decode_record(b: &[u8]) -> Result<CommitRecord, Error> {
    let (after_epoch, workers) = crate::port::sink_decode_record(b)?;
    Ok(CommitRecord {
        fingerprint: b[RECORD_FINGERPRINT_AT]
            .try_into()
            .map_err(|_| Error::Storage("sink record"))?,
        after_epoch,
        workers,
        global: blob_id(
            b[RECORD_GLOBAL_AT]
                .try_into()
                .map_err(|_| Error::Storage("sink record"))?,
        ),
    })
}
#[cfg(test)]
fn encode_output(epoch: u64, row: &Row, weight: i64) -> Result<Vec<u8>, Error> {
    crate::port::sink_encode_output(epoch, row, weight, MAX_VALUE)
}
#[cfg(test)]
fn encode_epoch(epoch: u64, width: usize) -> Result<Vec<u8>, Error> {
    crate::port::sink_encode_epoch(epoch, width)
}
#[cfg(test)]
fn decode_epoch(b: &[u8], limits: Limits) -> Result<(u64, usize), Error> {
    crate::port::sink_decode_epoch(b, limits.max_columns)
}
#[cfg(test)]
fn decode_output(b: &[u8], limits: Limits) -> Result<(u64, Row, i64), Error> {
    crate::port::sink_decode_output(b, limits.max_columns)
}

#[cfg(test)]
fn encode_record_ref(r: &CommitRecord) -> Vec<u8> {
    let mut b = Vec::with_capacity(RECORD_BYTES);
    b.push(RECORD_TAG);
    b.extend_from_slice(&RECORD_VERSION.to_le_bytes());
    b.extend_from_slice(&r.fingerprint);
    b.extend_from_slice(&r.after_epoch.to_le_bytes());
    b.extend_from_slice(&r.workers.to_le_bytes());
    b.extend_from_slice(r.global.digest.as_bytes());
    b
}
#[cfg(test)]
fn decode_record_ref(b: &[u8]) -> Result<CommitRecord, Error> {
    if b.len() != RECORD_BYTES
        || b[0] != RECORD_TAG
        || b[RECORD_VERSION_AT] != RECORD_VERSION.to_le_bytes()
    {
        return Err(Error::Storage("sink record"));
    }
    let arr = |r: std::ops::Range<usize>| -> Result<&[u8], Error> {
        b.get(r).ok_or(Error::Storage("sink record"))
    };
    Ok(CommitRecord {
        fingerprint: arr(RECORD_FINGERPRINT_AT)?
            .try_into()
            .map_err(|_| Error::Storage("sink record"))?,
        after_epoch: u64::from_le_bytes(
            arr(RECORD_EPOCH_AT)?
                .try_into()
                .map_err(|_| Error::Storage("sink record"))?,
        ),
        workers: u32::from_le_bytes(
            arr(RECORD_WORKERS_AT)?
                .try_into()
                .map_err(|_| Error::Storage("sink record"))?,
        ),
        global: blob_id(
            arr(RECORD_GLOBAL_AT)?
                .try_into()
                .map_err(|_| Error::Storage("sink record"))?,
        ),
    })
}
#[cfg(test)]
fn encode_output_ref(epoch: u64, row: &Row, weight: i64) -> Result<Vec<u8>, Error> {
    let len = OUTPUT_HEAD_BYTES + CELL_BYTES * row.len();
    if len > MAX_VALUE {
        return Err(Error::Limit("sink row bytes"));
    }
    let mut b = Vec::with_capacity(len);
    b.push(OUTPUT_TAG);
    b.extend_from_slice(&epoch.to_le_bytes());
    b.extend_from_slice(&weight.to_le_bytes());
    b.extend_from_slice(
        &u32::try_from(row.len())
            .map_err(|_| Error::Overflow)?
            .to_le_bytes(),
    );
    for c in row {
        b.extend_from_slice(&c.to_le_bytes());
    }
    Ok(b)
}
#[cfg(test)]
fn encode_epoch_ref(epoch: u64, width: usize) -> Result<Vec<u8>, Error> {
    let mut b = Vec::with_capacity(EPOCH_BYTES);
    b.push(EPOCH_TAG);
    b.extend_from_slice(&epoch.to_le_bytes());
    b.extend_from_slice(
        &u32::try_from(width)
            .map_err(|_| Error::Overflow)?
            .to_le_bytes(),
    );
    Ok(b)
}
#[cfg(test)]
fn decode_epoch_ref(b: &[u8], limits: Limits) -> Result<(u64, usize), Error> {
    let bad = || Error::Storage("sink epoch");
    if b.len() != EPOCH_BYTES || b[0] != EPOCH_TAG {
        return Err(bad());
    }
    let epoch = u64::from_le_bytes(b[EPOCH_AT].try_into().map_err(|_| bad())?);
    let width = usize::try_from(u32::from_le_bytes(
        b[EPOCH_WIDTH_AT].try_into().map_err(|_| bad())?,
    ))
    .map_err(|_| Error::Overflow)?;
    if width > limits.max_columns {
        return Err(bad());
    }
    Ok((epoch, width))
}
#[cfg(test)]
fn decode_output_ref(b: &[u8], limits: Limits) -> Result<(u64, Row, i64), Error> {
    let bad = || Error::Storage("sink output");
    if b.len() < OUTPUT_HEAD_BYTES || b[0] != OUTPUT_TAG {
        return Err(bad());
    }
    let epoch = u64::from_le_bytes(b[EPOCH_AT].try_into().map_err(|_| bad())?);
    let weight = i64::from_le_bytes(b[OUTPUT_WEIGHT_AT].try_into().map_err(|_| bad())?);
    let width = usize::try_from(u32::from_le_bytes(
        b[OUTPUT_WIDTH_AT].try_into().map_err(|_| bad())?,
    ))
    .map_err(|_| Error::Overflow)?;
    if width > limits.max_columns
        || b.len() != OUTPUT_HEAD_BYTES + CELL_BYTES * width
        || weight == 0
    {
        return Err(bad());
    }
    let row = b[OUTPUT_HEAD_BYTES..]
        .as_chunks::<CELL_BYTES>()
        .0
        .iter()
        .map(|c| i64::from_le_bytes(*c))
        .collect();
    Ok((epoch, row, weight))
}

/// Exactly-once sink in a Vesper Quarry durable store (see the module docs).
/// One output record per (epoch, row, weight) plus one commit record, all
/// written in one Quarry transaction per checkpoint commit.
pub struct QuarrySink<D: CrashMedium> {
    db: Option<Db<D>>,
    db_limits: DbLimits,
    limits: Limits,
    record: Option<(RecordId, CommitRecord)>,
    commits: u64,
}
impl<D: CrashMedium> std::fmt::Debug for QuarrySink<D> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("QuarrySink")
            .field("record", &self.record)
            .finish()
    }
}
impl<D: CrashMedium> QuarrySink<D> {
    /// Open (creating if empty) and recover the store, then read the record.
    /// `limits` bound the decoded output rows (columns per row).
    pub fn open(
        dev: D,
        db_limits: DbLimits,
        limits: Limits,
    ) -> Result<(Self, SinkRecovery), Error> {
        let (db, report) = Db::open(dev, db_limits).map_err(dberr)?;
        let mut sink = Self {
            db: Some(db),
            db_limits,
            limits,
            record: None,
            commits: 0,
        };
        let rows = sink.load()?;
        let record = sink.record.map(|(_, r)| r);
        Ok((
            sink,
            SinkRecovery {
                record,
                output_rows: rows,
                rolled_back: report.rolled_back.len(),
            },
        ))
    }
    fn db(&mut self) -> Result<&mut Db<D>, Error> {
        self.db.as_mut().ok_or(Error::Storage("sink unavailable"))
    }
    /// Scan for the single commit record; check every output record decodes
    /// and lies at or before the record's offset.
    fn load(&mut self) -> Result<usize, Error> {
        let limits = self.limits;
        let rows = self.db()?.scan().map_err(dberr)?;
        let recovered = scan_candidate(&rows, limits);
        #[cfg(test)]
        assert_eq!(recovered, scan_records(&rows, limits));
        let (record, outputs) = recovered?;
        self.record = record;
        Ok(outputs)
    }
    /// The device, for crash tests.
    pub fn device(&self) -> Option<&D> {
        self.db.as_ref().map(|d| d.device())
    }
    /// Give up the store without writing anything more.
    pub fn into_device(self) -> Option<D> {
        self.db.map(|d| d.into_device())
    }
    fn write_planned(
        cursor: &mut crate::port::binding::repr::SinkCursor,
        db: &mut Db<D>,
        txn: &mut Txn,
        at: Option<RecordId>,
        record: &CommitRecord,
        outputs: &[(u64, ZSet)],
    ) -> Result<RecordId, Error> {
        use crate::port::binding::{self, SinkWrite};
        let mut bytes = Vec::new();
        loop {
            let (epoch, width, cells) = outputs
                .get(cursor.delta as usize)
                .map_or((0, 0, &[][..]), |(epoch, delta)| {
                    (*epoch, delta.width as u64, delta.cells.as_slice())
                });
            let action = binding::sk_write(
                cursor,
                outputs.len() as u64,
                at.is_some(),
                epoch,
                width,
                cells,
                MAX_VALUE as u64,
                &mut bytes,
            )
            .map_err(crate::port::sink_error)?;
            match action {
                SinkWrite::Append => {
                    db.insert(txn, &bytes).map_err(dberr)?;
                    bytes.clear();
                }
                SinkWrite::ReplaceCommit => {
                    let id = at.ok_or(Error::Storage("sink record"))?;
                    db.update(txn, id, &encode_record(record)).map_err(dberr)?;
                    return Ok(id);
                }
                SinkWrite::InsertCommit => {
                    return db.insert(txn, &encode_record(record)).map_err(dberr);
                }
            }
        }
    }

    /// Vesper plans every write and decides between commit, abort and
    /// checkpoint.
    fn plan_vesper(
        db: &mut Db<D>,
        txn: &mut Txn,
        at: Option<RecordId>,
        record: &CommitRecord,
        outputs: &[(u64, ZSet)],
        next_count: &mut u64,
    ) -> (Result<RecordId, Error>, bool) {
        use crate::port::binding::{self, SinkDecision};
        let mut cursor = binding::sk_begin();
        let written = Self::write_planned(&mut cursor, db, txn, at, record, outputs);
        let decision = binding::sk_settle(&cursor, written.is_ok(), CHECKPOINT_EVERY, next_count);
        let result = match decision {
            SinkDecision::Abort => written.and(Err(Error::Storage("sink record"))),
            _ => written,
        };
        (result, decision == SinkDecision::CommitThenCheckpoint)
    }

    /// The Rust reference the differential tests and the timing test
    /// compare the plan with.
    #[cfg(test)]
    fn plan_reference(
        db: &mut Db<D>,
        txn: &mut Txn,
        at: Option<RecordId>,
        record: &CommitRecord,
        outputs: &[(u64, ZSet)],
        next_count: &mut u64,
    ) -> (Result<RecordId, Error>, bool) {
        let result = Self::commit_txn(db, txn, at, record, outputs);
        *next_count += 1;
        (result, next_count.is_multiple_of(CHECKPOINT_EVERY))
    }

    #[cfg(test)]
    fn commit_txn(
        db: &mut Db<D>,
        txn: &mut Txn,
        at: Option<RecordId>,
        record: &CommitRecord,
        outputs: &[(u64, ZSet)],
    ) -> Result<RecordId, Error> {
        for (epoch, delta) in outputs {
            db.insert(txn, &encode_epoch(*epoch, delta.width)?)
                .map_err(dberr)?;
            for (row, weight) in delta.entries() {
                db.insert(txn, &encode_output(*epoch, row, weight)?)
                    .map_err(dberr)?;
            }
        }
        let bytes = encode_record(record);
        match at {
            Some(id) => {
                db.update(txn, id, &bytes).map_err(dberr)?;
                Ok(id)
            }
            None => db.insert(txn, &bytes).map_err(dberr),
        }
    }

    fn commit_with_plan(
        &mut self,
        record: &CommitRecord,
        outputs: &[(u64, ZSet)],
        plan: PlanFn<D>,
    ) -> Result<(), Error> {
        let previous = self.record;
        check_commit(previous.as_ref().map(|(_, r)| r), record, outputs)?;
        let mut next_count = self.commits;
        let db = self.db()?;
        let mut txn = db.begin().map_err(dberr)?;
        let at = previous.map(|(id, _)| id);
        let (written, checkpoint) = plan(db, &mut txn, at, record, outputs, &mut next_count);
        let id = match written {
            Ok(id) => id,
            Err(e) => {
                // Preserve the first failure even if rollback also fails.
                let _ = db.abort(txn);
                return Err(e);
            }
        };
        db.commit(txn).map_err(dberr)?;
        self.record = Some((id, *record));
        self.commits = next_count;
        if checkpoint {
            self.db()?.checkpoint().map_err(dberr)?;
        }
        Ok(())
    }
}
impl<D: CrashMedium> CommitSink for QuarrySink<D> {
    fn last_commit(&mut self) -> Result<Option<CommitRecord>, Error> {
        self.db()?;
        Ok(self.record.map(|(_, r)| r))
    }
    fn commit(&mut self, record: &CommitRecord, outputs: &[(u64, ZSet)]) -> Result<(), Error> {
        self.commit_with_plan(record, outputs, Self::plan_vesper)
    }
    fn crash(&mut self) -> Result<(), Error> {
        let dev = self
            .db
            .take()
            .ok_or(Error::Storage("sink unavailable"))?
            .into_device()
            .after_crash();
        let (db, _) = Db::open(dev, self.db_limits).map_err(dberr)?;
        self.db = Some(db);
        self.record = None;
        self.load()?;
        Ok(())
    }
    fn outputs(&mut self) -> Result<Vec<(u64, ZSet)>, Error> {
        let limits = self.limits;
        let rows = self.db()?.scan().map_err(dberr)?;
        let outputs = output_candidate(&rows, limits);
        #[cfg(test)]
        assert_eq!(outputs, output_records(&rows, limits));
        outputs
    }
}

fn output_candidate<I>(rows: &[(I, Vec<u8>)], limits: Limits) -> Result<Vec<(u64, ZSet)>, Error> {
    const HEADER_WORDS: usize = 3;
    let mut bytes = Vec::new();
    let mut ends = Vec::with_capacity(rows.len());
    for (_, row) in rows {
        bytes.extend_from_slice(row);
        ends.push(bytes.len() as u64);
    }
    let mut headers = Vec::new();
    let cells =
        crate::port::binding::sk_outputs(&bytes, &ends, limits.max_columns as u64, &mut headers)
            .map_err(crate::port::sink_error)?;
    let (entries, tail) = headers.as_chunks::<HEADER_WORDS>();
    if !tail.is_empty() {
        return Err(Error::Storage("sink record"));
    }
    let mut result = Vec::with_capacity(entries.len());
    let mut start = 0;
    for &[epoch, width, end] in entries {
        let end = end as usize;
        result.push((
            epoch,
            ZSet::from_cells(width as usize, cells[start..end].to_vec()),
        ));
        start = end;
    }
    Ok(result)
}

#[cfg(test)]
fn output_records<I>(rows: &[(I, Vec<u8>)], limits: Limits) -> Result<Vec<(u64, ZSet)>, Error> {
    let mut by_epoch: BTreeMap<u64, (usize, Vec<(Row, i64)>)> = BTreeMap::new();
    for (_, bytes) in rows {
        if bytes.first() == Some(&EPOCH_TAG) {
            let (epoch, width) = decode_epoch(bytes, limits)?;
            by_epoch.entry(epoch).or_default().0 = width;
        }
    }
    for (_, bytes) in rows {
        if bytes.first() == Some(&OUTPUT_TAG) {
            let (epoch, row, weight) = decode_output(bytes, limits)?;
            match by_epoch.get_mut(&epoch) {
                Some((width, rows)) if *width == row.len() => rows.push((row, weight)),
                _ => return Err(Error::Storage("sink output width")),
            }
        }
    }
    let unbounded = Limits {
        max_input_entries: usize::MAX,
        max_rows: usize::MAX,
        max_work: usize::MAX,
        ..limits
    };
    by_epoch
        .into_iter()
        .map(|(e, (width, rows))| Ok((e, ZSet::consolidate(width, &rows, unbounded)?)))
        .collect()
}

type Recovered<I> = (Option<(I, CommitRecord)>, usize);

/// One transaction's writes and its commit or abort and checkpoint decision.
type PlanFn<D> = fn(
    &mut Db<D>,
    &mut Txn,
    Option<RecordId>,
    &CommitRecord,
    &[(u64, ZSet)],
    &mut u64,
) -> (Result<RecordId, Error>, bool);

#[cfg(test)]
fn scan_records<I: Copy>(rows: &[(I, Vec<u8>)], limits: Limits) -> Result<Recovered<I>, Error> {
    let mut record = None;
    let mut outputs = 0usize;
    let mut max_epoch = None;
    let mut widths = BTreeMap::new();
    let mut row_widths = Vec::new();
    for (id, bytes) in rows {
        match bytes.first() {
            Some(&RECORD_TAG) => {
                if record.replace((*id, decode_record(bytes)?)).is_some() {
                    return Err(Error::Storage("sink has two commit records"));
                }
            }
            Some(&OUTPUT_TAG) => {
                let (epoch, row, _) = decode_output(bytes, limits)?;
                max_epoch = max_epoch.max(Some(epoch));
                row_widths.push((epoch, row.len()));
                outputs += 1;
            }
            Some(&EPOCH_TAG) => {
                let (epoch, width) = decode_epoch(bytes, limits)?;
                if widths.insert(epoch, width).is_some() {
                    return Err(Error::Storage("sink epoch named twice"));
                }
                max_epoch = max_epoch.max(Some(epoch));
            }
            _ => return Err(Error::Storage("sink record tag")),
        }
    }
    match (record, max_epoch) {
        (None, Some(_)) => return Err(Error::Storage("sink outputs without a record")),
        (Some((_, r)), Some(e)) if e > r.after_epoch => {
            return Err(Error::Storage("sink output after its record"));
        }
        _ => {}
    }
    for (epoch, width) in row_widths {
        if widths.get(&epoch) != Some(&width) {
            return Err(Error::Storage("sink output width"));
        }
    }
    Ok((record, outputs))
}

fn scan_candidate<I: Copy>(rows: &[(I, Vec<u8>)], limits: Limits) -> Result<Recovered<I>, Error> {
    use crate::port::{binding, sink_error};
    let mut scan = binding::sk_scan_new();
    for (_, bytes) in rows {
        binding::sk_scan_row(&mut scan, bytes, limits.max_columns as u64).map_err(sink_error)?;
    }
    let (has_record, index, outputs) = binding::sk_scan_finish(&scan).map_err(sink_error)?;
    let record = if has_record {
        let (id, bytes) = &rows[index as usize];
        Some((*id, decode_record(bytes)?))
    } else {
        None
    };
    Ok((record, outputs as usize))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_completed_writes_advance_checkpoint_cadence() {
        use crate::port::binding::{self, SinkDecision, SinkWrite};
        let mut count = 0;
        for commit in 1..=3 * CHECKPOINT_EVERY {
            let before = count;
            let mut cursor = binding::sk_begin();
            assert_eq!(
                binding::sk_settle(&cursor, true, CHECKPOINT_EVERY, &mut count),
                SinkDecision::Abort
            );
            assert_eq!(count, before);
            assert_eq!(
                binding::sk_write(
                    &mut cursor,
                    0,
                    false,
                    0,
                    0,
                    &[],
                    MAX_VALUE as u64,
                    &mut Vec::new()
                ),
                Ok(SinkWrite::InsertCommit)
            );
            for (written, interval) in [(false, CHECKPOINT_EVERY), (true, 0)] {
                assert_eq!(
                    binding::sk_settle(&cursor, written, interval, &mut count),
                    SinkDecision::Abort
                );
                assert_eq!(count, before);
            }
            let expected = if commit.is_multiple_of(CHECKPOINT_EVERY) {
                SinkDecision::CommitThenCheckpoint
            } else {
                SinkDecision::CommitOnly
            };
            assert_eq!(
                binding::sk_settle(&cursor, true, CHECKPOINT_EVERY, &mut count),
                expected
            );
            assert_eq!(count, commit % CHECKPOINT_EVERY);
        }
    }

    #[test]
    fn transaction_writes_match_epoch_and_row_order() {
        use crate::port::binding::{self, SinkWrite};
        for replace in [false, true] {
            for width in 0..=12 {
                for rows in 0..=16 {
                    let mut cursor = binding::sk_begin();
                    let mut bytes = Vec::new();
                    let mut cells = Vec::new();
                    let mut expected = vec![encode_epoch_ref(1, width).unwrap()];
                    for row in 0..rows {
                        let data = vec![row; width];
                        let weight = -1 - row;
                        expected.push(encode_output_ref(1, &data, weight).unwrap());
                        cells.extend(data);
                        cells.push(weight);
                    }
                    for entry in expected {
                        assert_eq!(
                            binding::sk_write(
                                &mut cursor,
                                1,
                                replace,
                                1,
                                width as u64,
                                &cells,
                                MAX_VALUE as u64,
                                &mut bytes
                            ),
                            Ok(SinkWrite::Append)
                        );
                        assert_eq!(bytes, entry);
                        bytes.clear();
                    }
                    assert_eq!(cursor.delta, 1);
                    let final_write = if replace {
                        SinkWrite::ReplaceCommit
                    } else {
                        SinkWrite::InsertCommit
                    };
                    assert_eq!(
                        binding::sk_write(
                            &mut cursor,
                            1,
                            replace,
                            0,
                            0,
                            &[],
                            MAX_VALUE as u64,
                            &mut bytes
                        ),
                        Ok(final_write)
                    );
                    assert!(bytes.is_empty());
                    assert!(
                        binding::sk_write(
                            &mut cursor,
                            1,
                            replace,
                            0,
                            0,
                            &[],
                            MAX_VALUE as u64,
                            &mut bytes
                        )
                        .is_err()
                    );
                }
            }
        }
    }

    #[test]
    fn recovery_matches_scan_order_and_error_precedence() {
        let limits = Limits::default();
        let cases = [
            encode_record_ref(&sample_record(1, 5, 2)),
            encode_record_ref(&sample_record(2, u64::MAX, 1)),
            encode_epoch_ref(5, 1).unwrap(),
            encode_epoch_ref(5, 0).unwrap(),
            encode_epoch_ref(u64::MAX, 1).unwrap(),
            encode_output_ref(5, &vec![7], 1).unwrap(),
            encode_output_ref(u64::MAX, &vec![4], -1).unwrap(),
            vec![],
            vec![RECORD_TAG],
            vec![OUTPUT_TAG],
            vec![EPOCH_TAG],
        ];
        let mut scans = 0;
        for len in 0..=4 {
            for mut code in 0..cases.len().pow(len) {
                let rows: Vec<_> = (0..len)
                    .map(|id| {
                        let bytes = cases[code % cases.len()].clone();
                        code /= cases.len();
                        (id, bytes)
                    })
                    .collect();
                assert_eq!(
                    output_candidate(&rows, limits),
                    output_records(&rows, limits),
                    "{rows:?}"
                );
                assert_eq!(
                    scan_candidate(&rows, limits),
                    scan_records(&rows, limits),
                    "{rows:?}"
                );
                scans += 1;
            }
        }
        println!("flip-gate differential differences=0 cases={scans}");
    }

    #[test]
    #[ignore = "manual ABBA timing in an optimized build"]
    fn output_abba() {
        compare_quarry("outputs", output_records, output_candidate);
    }

    #[test]
    fn output_epochs_preserve_unsigned_order_empty_sets_and_wide_weights() {
        let mut rows = Vec::new();
        for epoch in [u64::MAX, 0, 1 << 63, 1] {
            for weight in [i64::MAX, 1, -1] {
                rows.push(((), encode_output_ref(epoch, &vec![5], weight).unwrap()));
            }
            for weight in [1, -1] {
                rows.push(((), encode_output_ref(epoch, &vec![-2], weight).unwrap()));
            }
            rows.push(((), encode_epoch_ref(epoch, 1).unwrap()));
        }
        rows.push(((), encode_epoch_ref(2, 0).unwrap()));
        let limits = Limits::default();
        let expected = output_records(&rows, limits).unwrap();
        assert_eq!(output_candidate(&rows, limits).unwrap(), expected);
        rows.push(((), encode_output_ref(0, &vec![5], 1).unwrap()));
        assert_eq!(output_candidate(&rows, limits), Err(Error::Overflow));
        rows.push(((), vec![OUTPUT_TAG]));
        assert_eq!(
            output_candidate(&rows, limits),
            Err(Error::Storage("sink output"))
        );
    }

    #[test]
    #[ignore = "manual ABBA timing in an optimized build"]
    fn recovery_abba() {
        compare_quarry("recovery", scan_records, scan_candidate);
    }

    type Scan<T> = fn(&[(usize, Vec<u8>)], Limits) -> Result<T, Error>;

    fn compare_quarry<T: PartialEq + std::fmt::Debug>(
        operation: &str,
        reference: Scan<T>,
        candidate: Scan<T>,
    ) {
        use std::hint::black_box;
        use std::time::Instant;
        const EPOCHS: u64 = 512;
        const ROWS: i64 = 8;
        const SAMPLES: usize = 9;
        const REPETITIONS: usize = 8;
        let mut rows = Vec::new();
        for epoch in 0..EPOCHS {
            for value in 0..ROWS {
                rows.push((
                    rows.len(),
                    encode_output_ref(epoch, &vec![value], 1).unwrap(),
                ));
            }
            rows.push((rows.len(), encode_epoch_ref(epoch, 1).unwrap()));
        }
        rows.push((rows.len(), encode_record_ref(&sample_record(1, EPOCHS, 2))));
        let limits = Limits::default();
        let expected = reference(&rows, limits).unwrap();
        assert_eq!(candidate(&rows, limits).unwrap(), expected);
        let measure = |scan: Scan<T>| {
            let start = Instant::now();
            for _ in 0..REPETITIONS {
                black_box(scan(black_box(&rows), limits).unwrap());
            }
            start.elapsed().as_nanos()
        };
        let mut ratios = [0.0; SAMPLES];
        let mut pairs = Vec::with_capacity(SAMPLES);
        for ratio in &mut ratios {
            let a = measure(reference);
            let b = measure(candidate);
            let b2 = measure(candidate);
            let a2 = measure(reference);
            let rust = a + a2;
            let vesper = b + b2;
            *ratio = vesper as f64 / rust as f64;
            pairs.push(format!("{rust}:{vesper}"));
        }
        println!("flip-gate pairs {operation} {}", pairs.join(" "));
        ratios.sort_by(f64::total_cmp);
        eprintln!(
            "Quarry {operation} over {} entries, Vesper/Rust median {:.3}x, samples {ratios:?}",
            rows.len(),
            ratios[SAMPLES / 2]
        );
    }

    #[test]
    #[ignore = "manual ABBA timing in an optimized build"]
    fn transaction_abba() {
        const EPOCHS: u64 = 4 * CHECKPOINT_EVERY;
        const ROWS: i64 = 8;
        const SAMPLES: usize = 9;
        let outputs: Vec<_> = (1..=EPOCHS)
            .map(|epoch| {
                let cells = (0..ROWS).flat_map(|row| [row, 1]).collect();
                (epoch, ZSet::from_cells(1, cells))
            })
            .collect();
        fn measure(outputs: &[(u64, ZSet)], plan: PlanFn<SimDevice>) -> f64 {
            let (mut sink, _) =
                QuarrySink::open(SimDevice::new(), DbLimits::default(), Limits::default()).unwrap();
            let start = std::time::Instant::now();
            for entry in outputs {
                sink.commit_with_plan(
                    &sample_record(1, entry.0, 2),
                    std::slice::from_ref(entry),
                    plan,
                )
                .unwrap();
            }
            let elapsed = start.elapsed().as_secs_f64();
            sink.crash().unwrap();
            assert_eq!(
                sink.last_commit().unwrap(),
                Some(sample_record(1, EPOCHS, 2))
            );
            assert_eq!(sink.outputs().unwrap(), outputs);
            elapsed
        }
        let mut ratios = [0.0; SAMPLES];
        for ratio in &mut ratios {
            let a = measure(&outputs, QuarrySink::<SimDevice>::plan_reference);
            let b = measure(&outputs, QuarrySink::<SimDevice>::plan_vesper);
            let b2 = measure(&outputs, QuarrySink::<SimDevice>::plan_vesper);
            let a2 = measure(&outputs, QuarrySink::<SimDevice>::plan_reference);
            *ratio = (b + b2) / (a + a2);
        }
        ratios.sort_by(f64::total_cmp);
        eprintln!(
            "Quarry commits Vesper/Rust median {:.3}x, samples {ratios:?}",
            ratios[SAMPLES / 2]
        );
    }

    fn sample_record(fp_byte: u8, after_epoch: u64, workers: u32) -> CommitRecord {
        CommitRecord {
            fingerprint: [fp_byte; DIGEST_BYTES],
            after_epoch,
            workers,
            global: blob_id([fp_byte.wrapping_add(1); DIGEST_BYTES]),
        }
    }

    #[test]
    fn sink_codecs_match_reference() {
        let limits = Limits::default();
        let rec = sample_record(0x2a, 42, 7);
        let bytes = encode_record(&rec);
        assert_eq!(bytes, encode_record_ref(&rec));
        assert_eq!(decode_record(&bytes), decode_record_ref(&bytes));

        for mut bad in [bytes.clone(), vec![0; 10], vec![RECORD_TAG; RECORD_BYTES]] {
            if bad.len() == RECORD_BYTES && bad[0] == RECORD_TAG {
                bad[1] ^= 1;
            }
            assert_eq!(decode_record(&bad), decode_record_ref(&bad));
        }

        for width in [0usize, 1, 5, limits.max_columns + 1] {
            let enc = encode_epoch(99, width);
            assert_eq!(enc, encode_epoch_ref(99, width));
            if let Ok(buf) = enc {
                assert_eq!(decode_epoch(&buf, limits), decode_epoch_ref(&buf, limits));
            }
        }
        assert_eq!(decode_epoch(&[], limits), decode_epoch_ref(&[], limits));

        let rows = [vec![], vec![-1, 0, i64::MAX, i64::MIN], vec![42; 16]];
        for row in &rows {
            for weight in [-3i64, 0, 1, 99] {
                let enc = encode_output(123, row, weight);
                assert_eq!(enc, encode_output_ref(123, row, weight));
                if let Ok(buf) = enc {
                    assert_eq!(decode_output(&buf, limits), decode_output_ref(&buf, limits));
                }
            }
        }
        let oversized = vec![1i64; MAX_VALUE];
        assert_eq!(
            encode_output(1, &oversized, 1),
            encode_output_ref(1, &oversized, 1)
        );
    }

    #[test]
    fn sink_check_commit_matches_reference() {
        let prev = sample_record(1, 10, 2);
        let next_ok = sample_record(1, 15, 2);
        let next_diff_fp = sample_record(2, 15, 2);
        let next_reg = sample_record(1, 9, 2);

        let empty: Vec<(u64, ZSet)> = Vec::new();
        assert_eq!(
            check_commit(None, &next_ok, &empty),
            check_commit_ref(None, &next_ok, &empty)
        );
        assert_eq!(
            check_commit(Some(&prev), &next_ok, &empty),
            check_commit_ref(Some(&prev), &next_ok, &empty)
        );
        assert_eq!(
            check_commit(Some(&prev), &next_diff_fp, &empty),
            check_commit_ref(Some(&prev), &next_diff_fp, &empty)
        );
        assert_eq!(
            check_commit(Some(&prev), &next_reg, &empty),
            check_commit_ref(Some(&prev), &next_reg, &empty)
        );

        let z = ZSet::from_cells(1, Vec::new());
        let cases = [
            vec![(11, z.clone()), (15, z.clone())],
            vec![(10, z.clone())],
            vec![(12, z.clone()), (12, z.clone())],
            vec![(16, z.clone())],
        ];
        for outputs in &cases {
            assert_eq!(
                check_commit(Some(&prev), &next_ok, outputs),
                check_commit_ref(Some(&prev), &next_ok, outputs)
            );
            assert_eq!(
                check_commit(None, &next_ok, outputs),
                check_commit_ref(None, &next_ok, outputs)
            );
        }
    }
}
