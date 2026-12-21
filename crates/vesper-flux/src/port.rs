//! The Vesper build of the Z-set kernels, the frontier, the accumulator
//! and the CDC decoder: thin adapters
//! from the crate's types to the Vesper library `flux` (`vesper/`) through
//! the generated binding (`port/binding.rs`).
//! A set's cells are lent in place; each kernel returns the new set's cells.

use crate::zset::ZSet;
use crate::{Budget, CELL_BYTES, DIGEST_BYTES, Error, Limits};

/// Words per CDC binding passed to the record loop: schema, input, unit
/// weights flag and input width.
const CDC_BINDING_WORDS: usize = 4;
/// The record loop's stats words: the record count and the largest event
/// time.
const CDC_STATS: usize = 2;
const CDC_STAT_RECORDS: usize = 0;
const CDC_STAT_MAX_TS: usize = 1;
/// A log payload's epoch number and each input's row count, in bytes.
const LOG_EPOCH_BYTES: usize = size_of::<u64>();
const LOG_COUNT_BYTES: usize = size_of::<u32>();

// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod binding;

// The Kafka client's SASL and TLS libraries, each with its own object and
// binding.
#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[path = "../port/sasl_binding.rs"]
pub(crate) mod sasl_binding;

#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[path = "../port/tls_binding.rs"]
pub(crate) mod tls_binding;

#[allow(unsafe_code, missing_docs, clippy::all)]
#[rustfmt::skip]
#[cfg_attr(
    any(target_os = "macos", target_os = "windows"),
    path = "../port/channel_binding_poll.rs"
)]
#[cfg_attr(
    not(any(target_os = "macos", target_os = "windows")),
    path = "../port/channel_binding.rs"
)]
pub(crate) mod channel_binding;

use binding::{CdcErr, CircErr, ClErr, CpErr, FrErr, LogErr, SinkErr, ZErr};

fn zset_error(e: ZErr) -> Error {
    match e {
        ZErr::Work => Error::Limit("work"),
        ZErr::Rows => Error::Limit("rows"),
        ZErr::Overflow => Error::Overflow,
        ZErr::Product => Error::Limit("join product"),
        ZErr::Columns => Error::Limit("columns"),
        ZErr::InputEntries => Error::Limit("input entries"),
    }
}

pub(crate) fn frontier_error(e: FrErr) -> Error {
    match e {
        FrErr::Regression => Error::WatermarkRegression,
        FrErr::Holds => Error::Limit("frontier holds"),
        FrErr::Exhausted => Error::IdentityExhausted,
        FrErr::Stale => Error::StaleTicket,
    }
}

fn w(x: usize) -> u64 {
    x as u64
}

/// Runs a kernel on the budget's remaining work, keeping its charges.
fn charged<T>(
    budget: &mut Budget,
    f: impl FnOnce(&mut u64) -> Result<T, ZErr>,
) -> Result<T, Error> {
    let mut left = w(budget.remaining);
    let out = f(&mut left);
    budget.remaining = left as usize;
    out.map_err(zset_error)
}

/// `ZSet::consolidate` over `n` entries of the right width, as cells.
pub(crate) fn consolidate(
    width: usize,
    cells: &[i64],
    n: usize,
    limits: Limits,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let out = charged(budget, |b| {
        binding::zs_consolidate(
            w(width),
            cells,
            w(n),
            w(limits.max_columns),
            w(limits.max_rows),
            b,
        )
    })?;
    Ok(ZSet::from_cells(width, out))
}

/// The sum of one to three sets of `width`.
pub(crate) fn union(
    width: usize,
    sets: &[&ZSet],
    limits: Limits,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let (cols, rows) = (w(limits.max_columns), w(limits.max_rows));
    let mut nonempty = sets.iter().filter(|s| !s.is_empty());
    let first = nonempty.next();
    if nonempty.next().is_none() {
        // At most one set has rows: the sum is a copy of it. The kernel
        // charges it, and the cells are copied here.
        let n = first.map_or(0, |s| s.len());
        charged(budget, |b| {
            binding::zs_copy_check(w(width), w(n), cols, rows, b)
        })?;
        return Ok(match first {
            Some(s) => (*s).clone(),
            None => ZSet::from_cells(width, Vec::new()),
        });
    }
    let empty: &[i64] = &[];
    let cells = |i: usize| sets.get(i).map_or(empty, |s| s.cells.as_slice());
    let len = |i: usize| sets.get(i).map_or(0, |s| w(s.len()));
    let out = charged(budget, |b| {
        binding::zs_union3(
            w(width),
            cells(0),
            len(0),
            cells(1),
            len(1),
            cells(2),
            len(2),
            cols,
            rows,
            b,
        )
    })?;
    Ok(ZSet::from_cells(width, out))
}

/// The `Filter` operator: `at_least` is `Predicate::AtLeast`.
pub(crate) fn filter(
    a: &ZSet,
    at_least: bool,
    column: usize,
    value: i64,
    limits: Limits,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let out = charged(budget, |b| {
        binding::zs_filter(
            w(a.width),
            &a.cells,
            w(a.len()),
            u64::from(at_least),
            w(column),
            value,
            w(limits.max_columns),
            w(limits.max_rows),
            b,
        )
    })?;
    Ok(ZSet::from_cells(a.width, out))
}

/// The `Map` operator: `fields` holds (0, column) or (1, constant) pairs.
pub(crate) fn map(
    a: &ZSet,
    fields: &[i64],
    limits: Limits,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let nf = fields.len() / crate::circuit::FIELD_WORDS;
    let out = charged(budget, |b| {
        binding::zs_map(
            w(a.width),
            &a.cells,
            w(a.len()),
            fields,
            w(nf),
            w(limits.max_columns),
            w(limits.max_rows),
            b,
        )
    })?;
    Ok(ZSet::from_cells(nf, out))
}

/// The `Join` operator.
pub(crate) fn join(
    a: &ZSet,
    b: &ZSet,
    ka: usize,
    kb: usize,
    limits: Limits,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let out = charged(budget, |left| {
        binding::zs_join(
            w(a.width),
            &a.cells,
            w(a.len()),
            w(b.width),
            &b.cells,
            w(b.len()),
            w(ka),
            w(kb),
            w(limits.max_columns),
            w(limits.max_product),
            w(limits.max_rows),
            left,
        )
    })?;
    Ok(ZSet::from_cells(a.width + b.width, out))
}

/// The Vesper accumulator of every input's rows (`zset::Accumulator`).
pub(crate) struct Acc(pub(crate) binding::ZAcc);
impl Acc {
    pub(crate) fn new(widths: &[usize], max_rows: usize) -> Self {
        use std::hash::BuildHasher;
        let widths: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
        // A random key for the row table, as `HashMap` draws one, so that
        // rows chosen to collide cannot slow lookups down. Results do not
        // depend on it: `finish` returns rows in order.
        let key = std::hash::RandomState::new();
        Self(binding::zacc_new(
            &widths,
            w(max_rows),
            key.hash_one(0u64),
            key.hash_one(1u64),
        ))
    }
    pub(crate) fn add(&mut self, input: usize, row: &[i64], weight: i128) -> Result<(), Error> {
        binding::zacc_add(
            &mut self.0,
            w(input),
            row,
            (weight >> u64::BITS) as i64,
            weight as u64,
        )
        .map_err(zset_error)
    }
    pub(crate) fn durable_batch(
        &mut self,
        set: &ZSet,
        subtract: bool,
        budget: &mut Budget,
    ) -> Result<(), Error> {
        charged(budget, |left| {
            binding::dur_accumulate(&mut self.0, &set.cells, subtract, left)
        })
    }

    pub(crate) fn finish(&self, input: usize) -> Result<Vec<i64>, Error> {
        binding::zacc_finish(&self.0, w(input)).map_err(zset_error)
    }
}

/// `Executor::ingest_cdc`'s record loop over a nonempty batch within the
/// byte limit: every record is checked and added to `acc`, and `next`
/// advances. Returns the record count and the largest event time.
pub(crate) fn cdc_ingest(
    acc: &mut crate::zset::Accumulator,
    bytes: &[u8],
    policy: &crate::CdcPolicy,
    inputs: &[usize],
    next: &mut Vec<u64>,
    budget: &mut Budget,
) -> Result<(usize, i64), Error> {
    let parts: Vec<u64> = policy
        .bindings
        .iter()
        .map(|b| u64::from(b.partition_id))
        .collect();
    let mut binds = Vec::with_capacity(CDC_BINDING_WORDS * policy.bindings.len());
    for b in &policy.bindings {
        binds.extend([
            u64::from(b.schema_id),
            w(b.input),
            u64::from(b.weights == crate::WeightPolicy::Unit),
            w(inputs[b.input]),
        ]);
    }
    let mut left = w(budget.remaining);
    let mut stats = Vec::with_capacity(CDC_STATS);
    let out = binding::cdc_ingest(
        &mut acc.acc.0,
        bytes,
        &parts,
        &binds,
        next,
        w(policy.max_records),
        &mut left,
        &mut stats,
    );
    budget.remaining = left as usize;
    out.map_err(cdc_error)?;
    Ok((stats[CDC_STAT_RECORDS] as usize, stats[CDC_STAT_MAX_TS]))
}

fn cdc_error(e: CdcErr) -> Error {
    match e {
        CdcErr::Work => Error::Limit("work"),
        CdcErr::Rows => Error::Limit("rows"),
        CdcErr::Overflow => Error::Overflow,
        CdcErr::Records => Error::Limit("CDC records"),
        CdcErr::TruncatedHeader => Error::Cdc("truncated header"),
        CdcErr::Partition => Error::Cdc("partition"),
        CdcErr::Schema => Error::Cdc("schema"),
        CdcErr::Flags => Error::Cdc("reserved flags"),
        CdcErr::Weight => Error::Cdc("weight"),
        CdcErr::Offset => Error::Cdc("source offset"),
        CdcErr::TruncatedRow => Error::Cdc("truncated row"),
        CdcErr::PolicyLimit => Error::Limit("CDC policy"),
        CdcErr::PolicySchema => Error::Schema,
        CdcErr::PartitionOrder => Error::Cdc("partition order"),
        CdcErr::HeaderLength => Error::Cdc("header length"),
        CdcErr::GroupOffsetMeta => Error::Kafka("group offset metadata"),
        CdcErr::RecordLength => Error::Cdc("record length"),
        CdcErr::OutputProgress => Error::Kafka("output progress"),
        CdcErr::OutputCircuit => Error::Kafka("output topic belongs to another circuit"),
    }
}

fn log_error(e: LogErr) -> Error {
    match e {
        LogErr::Overflow => Error::Overflow,
        LogErr::Schema => Error::Schema,
        LogErr::Rows => Error::Limit("log rows"),
        LogErr::FrameBytes => Error::Limit("log frame bytes"),
        LogErr::Frame => Error::Storage("log frame"),
        LogErr::Epoch => Error::Storage("log epoch"),
        LogErr::Noncanonical => Error::Storage("noncanonical log rows"),
    }
}

/// The input log's header for inputs of these widths (each fits a u32).
pub(crate) fn log_header(widths: &[usize]) -> Vec<u8> {
    let widths: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
    binding::log_header(&widths)
}

/// One whole frame (length, payload, checksum) of `epoch`.
pub(crate) fn log_frame(
    epoch: u64,
    deltas: &[ZSet],
    widths: &[usize],
    limits: crate::LogLimits,
) -> Result<Vec<u8>, Error> {
    let schema_at = deltas
        .iter()
        .zip(widths)
        .position(|(d, w)| d.width != *w)
        .unwrap_or(deltas.len());
    let mut cells = Vec::new();
    let mut counts = Vec::with_capacity(deltas.len());
    let ws: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
    // Copy only what the codec reaches: it fails at the first input whose
    // rows overflow or exceed the limit (before its cells), or after the
    // first input that takes the payload over the byte limit. Inputs past
    // that point, and the input of another width, are only counted as 0.
    let (mut rows, mut bytes) = (0usize, LOG_EPOCH_BYTES);
    for d in &deltas[..schema_at] {
        counts.push(w(d.len()));
        match rows.checked_add(d.len()) {
            Some(total) if total <= limits.max_rows_per_frame => rows = total,
            _ => break,
        }
        cells.extend_from_slice(&d.cells);
        bytes = bytes.saturating_add(LOG_COUNT_BYTES + d.cells.len().saturating_mul(CELL_BYTES));
        if bytes > limits.max_frame_bytes {
            break;
        }
    }
    counts.resize(deltas.len(), 0);
    binding::log_frame(
        epoch,
        w(schema_at),
        &cells,
        &counts,
        &ws,
        w(limits.max_rows_per_frame),
        w(limits.max_frame_bytes),
    )
    .map_err(log_error)
}

/// Whether `body` (a payload of `len` bytes and its checksum) checks.
pub(crate) fn log_frame_ok(body: &[u8], len: u32) -> bool {
    binding::log_frame_ok(body, u64::from(len))
}

/// The sets of a checked payload of `epoch`.
pub(crate) fn log_decode(
    payload: &[u8],
    epoch: u64,
    widths: &[usize],
    limits: crate::LogLimits,
) -> Result<Vec<ZSet>, Error> {
    let ws: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
    let out = binding::log_decode(payload, epoch, &ws, w(limits.max_rows_per_frame))
        .map_err(log_error)?;
    let mut at = 0;
    Ok(widths
        .iter()
        .map(|width| {
            let n = out[at] as usize * (width + 1);
            let set = ZSet::from_cells(*width, out[at + 1..at + 1 + n].to_vec());
            at += 1 + n;
            set
        })
        .collect())
}

fn cp_error(e: CpErr) -> Error {
    match e {
        CpErr::Work => Error::Limit("work"),
        CpErr::Overflow => Error::Overflow,
        CpErr::Bytes => Error::Limit("checkpoint bytes"),
        CpErr::Truncated => Error::Checkpoint("truncated"),
        CpErr::Checksum => Error::Checkpoint("checksum"),
        CpErr::Version => Error::Checkpoint("version"),
        CpErr::Identity => Error::Checkpoint("identity"),
        CpErr::SourceTag => Error::Checkpoint("source tag"),
        CpErr::Sources => Error::Limit("checkpoint sources"),
        CpErr::WeightPolicy => Error::Checkpoint("weight policy"),
        CpErr::NodeCount => Error::Checkpoint("node count"),
        CpErr::RowSchema => Error::Checkpoint("row schema"),
        CpErr::State => Error::Limit("checkpoint state"),
        CpErr::Noncanonical => Error::Checkpoint("noncanonical rows"),
        CpErr::Trailing => Error::Checkpoint("trailing bytes"),
        CpErr::ManifestVersion => Error::Checkpoint("manifest version"),
        CpErr::BatchVersion => Error::Checkpoint("batch version"),
        CpErr::BatchIdentity => Error::Checkpoint("batch identity"),
        CpErr::BatchHeader => Error::Checkpoint("batch header"),
        CpErr::SpineLevels => Error::Checkpoint("spine levels"),
        CpErr::SpineRanges => Error::Checkpoint("spine ranges"),
        CpErr::BatchRows => Error::Checkpoint("batch rows"),
        CpErr::NamedTwice => Error::Checkpoint("batch named twice"),
        CpErr::ParentTag => Error::Checkpoint("parent tag"),
        CpErr::OffsetCount => Error::Checkpoint("offset count"),
        CpErr::OffsetRegression => Error::Checkpoint("offset regression"),
        CpErr::OffsetTickCount => Error::Checkpoint("offset tick count"),
    }
}

/// Runs `f` on the budget's remaining work as a word, and stores it back.
fn with_budget<T>(
    budget: &mut Budget,
    f: impl FnOnce(&mut u64) -> Result<T, CpErr>,
) -> Result<T, Error> {
    let mut left = w(budget.remaining);
    let out = f(&mut left).map_err(cp_error);
    budget.remaining = left as usize;
    out
}

/// The execution identity digest of a circuit's flattened words, charging
/// one unit of work per word.
pub(crate) fn cp_identity(words: &[u64], budget: &mut Budget) -> Result<[u8; DIGEST_BYTES], Error> {
    let d = with_budget(budget, |left| binding::cp_identity(words, left))?;
    d.try_into().map_err(|_| Error::Checkpoint("identity"))
}

/// A whole checkpoint image of `sets` (see `vesper/src/image.ves`).
/// `source` is empty for no source, else the batch byte limit, the record
/// limit, the binding count and six words per binding.
pub(crate) fn cp_image(
    id: &[u8; DIGEST_BYTES],
    ticks: u64,
    source: &[u64],
    sets: &[ZSet],
    limit: usize,
    budget: &mut Budget,
) -> Result<Vec<u8>, Error> {
    let widths: Vec<u64> = sets.iter().map(|s| w(s.width)).collect();
    let counts: Vec<u64> = sets.iter().map(|s| w(s.len())).collect();
    let mut cells = Vec::with_capacity(sets.iter().map(|s| s.cells.len()).sum());
    for s in sets {
        cells.extend_from_slice(&s.cells);
    }
    with_budget(budget, |left| {
        binding::cp_image(id, ticks, source, &widths, &counts, &cells, w(limit), left)
    })
}

/// Checks an image's trailing digest.
pub(crate) fn cp_check(image: &[u8]) -> Result<(), Error> {
    binding::cp_check(image).map_err(cp_error)
}

/// A checked body's head through its source: the cursor after it, the
/// ticks, the source tag, and for tag 1 the two policy limits, the binding
/// count and six words per binding.
pub(crate) fn cp_head(
    body: &[u8],
    expected: &[u8; DIGEST_BYTES],
    max_sources: usize,
    budget: &mut Budget,
) -> Result<Vec<u64>, Error> {
    with_budget(budget, |left| {
        binding::cp_head(body, expected, w(max_sources), left)
    })
}

/// A checked body's node sets from `cursor`, for nodes of `widths`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn cp_sets(
    body: &[u8],
    cursor: u64,
    widths: &[usize],
    max_rows: usize,
    max_nodes: usize,
    max_total_rows: usize,
    max_total_cells: usize,
    budget: &mut Budget,
) -> Result<Vec<ZSet>, Error> {
    let ws: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
    let out = with_budget(budget, |left| {
        binding::cp_sets(
            body,
            cursor,
            &ws,
            w(max_rows),
            w(max_nodes),
            w(max_total_rows),
            w(max_total_cells),
            left,
        )
    })?;
    let mut at = 0;
    Ok(widths
        .iter()
        .map(|width| {
            let n = out[at] as usize * (width + 1);
            let set = ZSet::from_cells(*width, out[at + 1..at + 1 + n].to_vec());
            at += 1 + n;
            set
        })
        .collect())
}

/// One durable spine batch blob of `set` (see `vesper/src/spine.ves`).
pub(crate) fn dur_batch(
    fingerprint: &[u8; DIGEST_BYTES],
    node: usize,
    lo: u64,
    hi: u64,
    set: &ZSet,
    limit: usize,
) -> Result<Vec<u8>, Error> {
    binding::dur_batch(
        fingerprint,
        w(node),
        w(set.width),
        lo,
        hi,
        w(set.len()),
        &set.cells,
        w(limit),
    )
    .map_err(cp_error)
}

/// The set a batch blob holds, checked against its manifest reference.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dur_batch_read(
    blob: &[u8],
    fingerprint: &[u8; DIGEST_BYTES],
    node: usize,
    width: usize,
    lo: u64,
    hi: u64,
    rows: usize,
    budget: &mut Budget,
) -> Result<ZSet, Error> {
    let cells = with_budget(budget, |left| {
        binding::dur_batch_read(blob, fingerprint, w(node), w(width), lo, hi, w(rows), left)
    })?;
    Ok(ZSet::from_cells(width, cells))
}

/// A whole manifest blob: `spines` holds per node its batch count, then
/// per batch its digest (four little-endian words), lo, hi and row count;
/// `parent` is empty or the parent manifest's digest words.
#[allow(clippy::too_many_arguments)]
pub(crate) fn dur_manifest(
    fingerprint: &[u8; DIGEST_BYTES],
    ticks: u64,
    source: &[u64],
    sets: &[ZSet],
    spines: &[u64],
    parent: &[u64],
    limit: usize,
    budget: &mut Budget,
) -> Result<Vec<u8>, Error> {
    let widths: Vec<u64> = sets.iter().map(|s| w(s.width)).collect();
    let counts: Vec<u64> = sets.iter().map(|s| w(s.len())).collect();
    with_budget(budget, |left| {
        binding::dur_manifest(
            fingerprint,
            ticks,
            source,
            &widths,
            &counts,
            spines,
            parent,
            w(limit),
            left,
        )
    })
}

/// A manifest's head through its source (as [`cp_head`]).
pub(crate) fn dur_head(
    body: &[u8],
    expected: &[u8; DIGEST_BYTES],
    max_sources: usize,
    budget: &mut Budget,
) -> Result<Vec<u64>, Error> {
    with_budget(budget, |left| {
        binding::dur_head(body, expected, w(max_sources), left)
    })
}

/// A manifest's nodes and parent from `cursor`, as words (see
/// `manifest_nodes` in `vesper/src/spine.ves`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn dur_nodes(
    body: &[u8],
    cursor: u64,
    widths: &[usize],
    ticks: u64,
    max_rows: usize,
    max_nodes: usize,
    max_total_rows: usize,
    max_total_cells: usize,
    budget: &mut Budget,
) -> Result<Vec<u64>, Error> {
    use std::hash::BuildHasher;
    let keys = std::hash::RandomState::new();
    let ws: Vec<u64> = widths.iter().map(|x| w(*x)).collect();
    with_budget(budget, |left| {
        binding::dur_nodes(
            body,
            cursor,
            &ws,
            ticks,
            w(max_rows),
            w(max_nodes),
            w(max_total_rows),
            w(max_total_cells),
            keys.hash_one(0u64),
            keys.hash_one(1u64),
            left,
        )
    })
}

/// Live allocations of the port's runtime (leak checks).
pub(crate) fn live_allocations() -> i64 {
    binding::live_allocations()
}

fn circuit_error(e: CircErr) -> Error {
    match e {
        CircErr::DiffNodes => Error::Limit("differentiated nodes"),
        CircErr::DiffDepth => Error::Limit("differentiated depth"),
        CircErr::Overflow => Error::Overflow,
        CircErr::InvalidNode => Error::InvalidNode,
        CircErr::PartitionCount => Error::Partition("partition column count"),
        CircErr::PartitionRange => Error::Partition("partition column out of range"),
        CircErr::Nodes => Error::Limit("nodes"),
        CircErr::Depth => Error::Limit("depth"),
    }
}

/// Differentiates `n` flattened node records (`vesper/src/circuit.ves`): each
/// node's differentiated index, then the differentiated node records.
pub(crate) fn circuit_assemble(nodes: &[u64], n: usize, limits: Limits) -> Result<Vec<u64>, Error> {
    binding::ci_assemble(nodes, w(n), w(limits.max_nodes), w(limits.max_depth))
        .map_err(circuit_error)
}

/// The cluster plan of `n` flattened node records: each planned node's
/// record, then the planned index of the circuit's output.
pub(crate) fn circuit_plan(
    nodes: &[u64],
    n: usize,
    inputs: &[u64],
    cols: &[u64],
    output: u64,
    limits: Limits,
) -> Result<Vec<u64>, Error> {
    binding::ci_plan(
        nodes,
        w(n),
        inputs,
        cols,
        output,
        w(limits.max_nodes),
        w(limits.max_depth),
    )
    .map_err(circuit_error)
}

pub(crate) fn sink_error(e: SinkErr) -> Error {
    match e {
        SinkErr::AnotherCircuit => Error::Checkpoint("sink belongs to another circuit"),
        SinkErr::OffsetRegression => Error::Checkpoint("sink offset regression"),
        SinkErr::OutputEpoch => Error::Checkpoint("sink output epoch"),
        SinkErr::Record => Error::Storage("sink record"),
        SinkErr::Epoch => Error::Storage("sink epoch"),
        SinkErr::Output => Error::Storage("sink output"),
        SinkErr::RowBytes => Error::Limit("sink row bytes"),
        SinkErr::UnknownRecord => Error::Storage("sink record tag"),
        SinkErr::DuplicateRecord => Error::Storage("sink has two commit records"),
        SinkErr::DuplicateEpoch => Error::Storage("sink epoch named twice"),
        SinkErr::MissingRecord => Error::Storage("sink outputs without a record"),
        SinkErr::FutureOutput => Error::Storage("sink output after its record"),
        SinkErr::WidthMismatch => Error::Storage("sink output width"),
        SinkErr::Overflow => Error::Overflow,
    }
}

pub(crate) fn sink_check_commit(
    has_prev: bool,
    prev_fp: &[u8],
    prev_after: u64,
    rec_fp: &[u8],
    rec_after: u64,
    epochs: &[u64],
) -> Result<(), Error> {
    binding::sk_check_commit(has_prev, prev_fp, prev_after, rec_fp, rec_after, epochs)
        .map_err(sink_error)
}

pub(crate) fn sink_encode_record(
    fingerprint: &[u8; DIGEST_BYTES],
    after_epoch: u64,
    workers: u32,
    global: &[u8; DIGEST_BYTES],
) -> Vec<u8> {
    binding::sk_encode_record(fingerprint, after_epoch, u64::from(workers), global)
}

pub(crate) fn sink_decode_record(b: &[u8]) -> Result<(u64, u32), Error> {
    let (after_epoch, workers) = binding::sk_decode_record(b).map_err(sink_error)?;
    let workers = u32::try_from(workers).map_err(|_| Error::Overflow)?;
    Ok((after_epoch, workers))
}

#[cfg(test)]
pub(crate) fn sink_encode_output(
    epoch: u64,
    row: &[i64],
    weight: i64,
    max_value: usize,
) -> Result<Vec<u8>, Error> {
    binding::sk_encode_output(epoch, row, weight, w(max_value)).map_err(sink_error)
}

#[cfg(test)]
pub(crate) fn sink_encode_epoch(epoch: u64, width: usize) -> Result<Vec<u8>, Error> {
    binding::sk_encode_epoch(epoch, w(width)).map_err(sink_error)
}

#[cfg(test)]
pub(crate) fn sink_decode_epoch(b: &[u8], max_columns: usize) -> Result<(u64, usize), Error> {
    let (epoch, width) = binding::sk_decode_epoch(b, w(max_columns)).map_err(sink_error)?;
    let width = usize::try_from(width).map_err(|_| Error::Overflow)?;
    Ok((epoch, width))
}

#[cfg(test)]
pub(crate) fn sink_decode_output(
    b: &[u8],
    max_columns: usize,
) -> Result<(u64, Vec<i64>, i64), Error> {
    const DECODE_HEAD: usize = 2;
    let words = binding::sk_decode_output(b, w(max_columns)).map_err(sink_error)?;
    let epoch = words[0].cast_unsigned();
    let weight = words[1];
    let row = words[DECODE_HEAD..].to_vec();
    Ok((epoch, row, weight))
}

pub(crate) fn cp_count_rows(
    set_dims: &[u64],
    max_total_rows: usize,
    max_total_cells: usize,
) -> Result<(), Error> {
    binding::cp_count_rows(set_dims, w(max_total_rows), w(max_total_cells)).map_err(cp_error)
}

pub(crate) fn cp_validate_offsets(
    first_lsns: &[u64],
    nexts: &[u64],
    ticks: u64,
    max_records: usize,
) -> Result<(), Error> {
    binding::cp_validate_offsets(first_lsns, nexts, ticks, w(max_records)).map_err(cp_error)
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cdc_validate_policy(
    max_records: usize,
    max_batch_bytes: usize,
    max_input_entries: usize,
    circuit_inputs: usize,
    binding_inputs: &[u64],
    binding_partitions: &[u64],
    max_bindings: usize,
    max_batch_records: usize,
    max_batch_bytes_limit: usize,
) -> Result<(), Error> {
    binding::cdc_validate_policy(
        w(max_records),
        w(max_batch_bytes),
        w(max_input_entries),
        w(circuit_inputs),
        binding_inputs,
        binding_partitions,
        w(max_bindings),
        w(max_batch_records),
        w(max_batch_bytes_limit),
    )
    .map_err(cdc_error)
}

pub(crate) fn cdc_encode_header(
    source_lsn: u64,
    event_ts_ms: i64,
    z_weight: i64,
    partition_id: u32,
    schema_id: u16,
    flags: u16,
) -> [u8; crate::CdcHeader::BYTES] {
    let bytes = binding::cdc_encode_header(
        source_lsn,
        event_ts_ms,
        z_weight,
        u64::from(partition_id),
        u64::from(schema_id),
        u64::from(flags),
    );
    let mut out = [0u8; crate::CdcHeader::BYTES];
    out.copy_from_slice(&bytes);
    out
}

pub(crate) fn cdc_decode_header(bytes: &[u8]) -> Result<crate::CdcHeader, Error> {
    const IDX_LSN: usize = 0;
    const IDX_TS: usize = 1;
    const IDX_WEIGHT: usize = 2;
    const IDX_PART: usize = 3;
    const IDX_SCHEMA: usize = 4;
    const IDX_FLAGS: usize = 5;
    let words = binding::cdc_decode_header(bytes).map_err(cdc_error)?;
    Ok(crate::CdcHeader {
        source_lsn: words[IDX_LSN].cast_unsigned(),
        event_ts_ms: words[IDX_TS],
        z_weight: words[IDX_WEIGHT],
        partition_id: words[IDX_PART].cast_unsigned() as u32,
        schema_id: words[IDX_SCHEMA].cast_unsigned() as u16,
        flags: words[IDX_FLAGS].cast_unsigned() as u16,
    })
}

pub(crate) fn kg_input_metadata(lsn: u64) -> String {
    String::from_utf8(binding::kg_input_metadata(lsn)).expect("metadata is ASCII")
}

pub(crate) fn kg_parse_input_metadata(m: &str) -> Result<u64, Error> {
    binding::kg_parse_input_metadata(m.as_bytes()).map_err(cdc_error)
}

pub(crate) fn kg_decode_record(
    bytes: &[u8],
    width: usize,
) -> Result<(crate::CdcHeader, Vec<i64>), Error> {
    const IDX_LSN: usize = 0;
    const IDX_TS: usize = 1;
    const IDX_WEIGHT: usize = 2;
    const IDX_PART: usize = 3;
    const IDX_SCHEMA: usize = 4;
    const IDX_FLAGS: usize = 5;
    const HEADER_WORDS: usize = 6;
    let words = binding::kg_decode_record(bytes, w(width)).map_err(cdc_error)?;
    let header = crate::CdcHeader {
        source_lsn: words[IDX_LSN].cast_unsigned(),
        event_ts_ms: words[IDX_TS],
        z_weight: words[IDX_WEIGHT],
        partition_id: words[IDX_PART].cast_unsigned() as u32,
        schema_id: words[IDX_SCHEMA].cast_unsigned() as u16,
        flags: words[IDX_FLAGS].cast_unsigned() as u16,
    };
    Ok((header, words[HEADER_WORDS..].to_vec()))
}

pub(crate) fn kf_cdc_value(header: crate::CdcHeader, row: &[i64]) -> Vec<u8> {
    binding::kf_cdc_value(
        header.source_lsn,
        header.event_ts_ms,
        header.z_weight,
        u64::from(header.partition_id),
        u64::from(header.schema_id),
        u64::from(header.flags),
        row,
    )
}

pub(crate) struct OutputPlan<'a> {
    set: &'a ZSet,
    parts: usize,
    words: Vec<u64>,
}

impl<'a> OutputPlan<'a> {
    pub(crate) fn new(
        set: &'a ZSet,
        key: usize,
        parts: usize,
        batch_limit: usize,
    ) -> Result<Self, Error> {
        let words =
            binding::kf_output_plan(&set.cells, w(set.width), w(key), w(parts), w(batch_limit))
                .map_err(cdc_error)?;
        Ok(Self { set, parts, words })
    }

    pub(crate) fn partition(&self, p: usize) -> impl Iterator<Item = (&[i64], i64, bool)> {
        const BATCH_END: u64 = 1;
        const ROW_SHIFT: u32 = 1;
        let (ends, entries) = self.words.split_at(self.parts);
        let start = if p == 0 { 0 } else { ends[p - 1] as usize };
        entries[start..ends[p] as usize].iter().map(|entry| {
            let width = self.set.width;
            let at = (entry >> ROW_SHIFT) as usize * (width + 1);
            let row = &self.set.cells[at..=at + width];
            (&row[..width], row[width], entry & BATCH_END != 0)
        })
    }
}

#[cfg(test)]
pub(crate) fn kf_splitmix64(key: i64) -> u64 {
    binding::kf_splitmix64(key)
}

#[cfg(test)]
pub(crate) fn kf_hex(b: &[u8]) -> String {
    String::from_utf8(binding::kf_hex(b)).expect("hex is ASCII")
}

pub(crate) fn kf_recover_progress(
    partitions: usize,
    tag: &[u8],
    got: &std::collections::BTreeMap<i32, (i64, String)>,
) -> Result<(Option<u64>, Vec<u64>), Error> {
    let mut ids = Vec::with_capacity(got.len());
    let mut offsets = Vec::with_capacity(got.len());
    let mut ends = Vec::with_capacity(got.len());
    let mut metadata = Vec::new();
    for (&id, (offset, field)) in got {
        ids.push(i64::from(id));
        offsets.push(*offset);
        metadata.extend_from_slice(field.as_bytes());
        ends.push(w(metadata.len()));
    }
    let mut lsns =
        binding::kf_recover_progress(w(partitions), tag, &ids, &offsets, &ends, &metadata)
            .map_err(cdc_error)?;
    let epoch = if lsns.len() > partitions {
        lsns.pop()
    } else {
        None
    };
    Ok((epoch, lsns))
}

pub(crate) fn kf_progress_metadata(epoch: u64, tag: &[u8]) -> String {
    String::from_utf8(binding::kf_progress_metadata(epoch, tag)).expect("progress is ASCII")
}

#[cfg(test)]
pub(crate) fn kf_parse_progress(
    meta: &str,
    expected_tag_hex_len: usize,
) -> Result<(u64, String), Error> {
    let (epoch, tag_start, tag_len) =
        binding::kf_parse_progress(meta.as_bytes(), w(expected_tag_hex_len)).map_err(cdc_error)?;
    let start = usize::try_from(tag_start).map_err(|_| Error::Overflow)?;
    let len = usize::try_from(tag_len).map_err(|_| Error::Overflow)?;
    let tag = meta
        .as_bytes()
        .get(start..start + len)
        .and_then(|s| std::str::from_utf8(s).ok())
        .ok_or(Error::Kafka("output progress"))?;
    Ok((epoch, tag.to_owned()))
}

pub(crate) fn cl_bin_of(key: i64) -> usize {
    binding::cl_bin_of(key) as usize
}

pub(crate) fn cl_layout_uniform(workers: usize) -> [u8; crate::BINS] {
    let bytes = binding::cl_layout_uniform(w(workers));
    let mut owner = [0u8; crate::BINS];
    owner.copy_from_slice(&bytes);
    owner
}

fn cl_error(e: ClErr) -> Error {
    match e {
        ClErr::Workers => Error::Limit("workers"),
        ClErr::RescaleSchedule => Error::Cluster("live rescale schedule"),
        ClErr::Overflow => Error::Overflow,
        ClErr::Truncated => Error::Checkpoint("truncated"),
        ClErr::ChannelSchema => Error::Checkpoint("channel schema"),
        ClErr::StateLimit => Error::Limit("checkpoint state"),
        ClErr::Noncanonical => Error::Checkpoint("noncanonical rows"),
        ClErr::GlobalVersion => Error::Checkpoint("global manifest version"),
        ClErr::GlobalIdentity => Error::Checkpoint("global manifest identity"),
        ClErr::GlobalWorkers => Error::Checkpoint("global manifest workers"),
        ClErr::GlobalColumns => Error::Checkpoint("global manifest columns"),
        ClErr::GlobalChannelTag => Error::Checkpoint("global manifest channel tag"),
        ClErr::GlobalBinOwner => Error::Checkpoint("global manifest bin owner"),
        ClErr::GlobalDecisions => Error::Checkpoint("global manifest decisions"),
        ClErr::TrailingBytes => Error::Checkpoint("trailing bytes"),
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cl_schedule_push(
    from_workers: usize,
    from_owner: &[u8; crate::BINS],
    last_barrier: Option<u64>,
    after: u64,
    m: usize,
    per_step: usize,
    interval: u64,
    max_workers: usize,
) -> Result<Vec<(u64, usize, [u8; crate::BINS])>, Error> {
    const STEP_AT_BYTES: usize = 8;
    const STEP_WORKERS_BYTES: usize = 8;
    const STEP_META_BYTES: usize = STEP_AT_BYTES + STEP_WORKERS_BYTES;
    let bytes = binding::cl_schedule_push(
        w(from_workers),
        from_owner,
        last_barrier.is_some(),
        last_barrier.unwrap_or(0),
        after,
        w(m),
        w(per_step),
        interval,
        w(max_workers),
    )
    .map_err(cl_error)?;
    let step_bytes = STEP_META_BYTES + crate::BINS;
    let mut steps = Vec::with_capacity(bytes.len() / step_bytes);
    for chunk in bytes.chunks_exact(step_bytes) {
        let at = u64::from_le_bytes(chunk[0..STEP_AT_BYTES].try_into().unwrap());
        let workers =
            u64::from_le_bytes(chunk[STEP_AT_BYTES..STEP_META_BYTES].try_into().unwrap()) as usize;
        let mut owner = [0u8; crate::BINS];
        owner.copy_from_slice(&chunk[STEP_META_BYTES..]);
        steps.push((at, workers, owner));
    }
    Ok(steps)
}

pub(crate) fn cl_encode_set(set: &ZSet) -> Result<Vec<u8>, Error> {
    binding::cl_encode_set(w(set.width), &set.cells, w(set.len())).map_err(cl_error)
}

pub(crate) fn cl_decode_set(
    b: &[u8],
    at: &mut usize,
    width: usize,
    rows_left: &mut usize,
) -> Result<ZSet, Error> {
    const DECODE_HEAD: usize = 2;
    let words = binding::cl_decode_set(b, w(*at), w(width), w(*rows_left)).map_err(cl_error)?;
    let new_at = usize::try_from(words[0].cast_unsigned()).map_err(|_| Error::Overflow)?;
    let new_left = usize::try_from(words[1].cast_unsigned()).map_err(|_| Error::Overflow)?;
    *at = new_at;
    *rows_left = new_left;
    Ok(ZSet::from_cells(width, words[DECODE_HEAD..].to_vec()))
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn cl_encode_global(
    base_fp: &[u8; DIGEST_BYTES],
    plan_fp: &[u8; DIGEST_BYTES],
    workers: usize,
    columns: &[usize],
    after_epoch: u64,
    entries: &[([u8; DIGEST_BYTES], Option<[u8; DIGEST_BYTES]>)],
    owner: &[u8; crate::BINS],
    channel_workers: usize,
    decisions: &[(u64, usize)],
) -> Result<Vec<u8>, Error> {
    let cols: Vec<u64> = columns.iter().map(|c| w(*c)).collect();
    let mut entry_m = Vec::with_capacity(entries.len() * DIGEST_BYTES);
    let mut entry_has_ch = Vec::with_capacity(entries.len());
    let mut entry_ch = Vec::with_capacity(entries.len() * DIGEST_BYTES);
    for (m, ch) in entries {
        entry_m.extend_from_slice(m);
        match ch {
            Some(ch) => {
                entry_has_ch.push(1);
                entry_ch.extend_from_slice(ch);
            }
            None => {
                entry_has_ch.push(0);
                entry_ch.extend_from_slice(&[0u8; DIGEST_BYTES]);
            }
        }
    }
    let mut dec_words = Vec::with_capacity(decisions.len() * 2);
    for &(after, workers_count) in decisions {
        dec_words.push(after);
        dec_words.push(w(workers_count));
    }
    binding::cl_encode_global(
        base_fp,
        plan_fp,
        w(workers),
        &cols,
        after_epoch,
        &entry_m,
        &entry_has_ch,
        &entry_ch,
        owner,
        w(channel_workers),
        &dec_words,
    )
    .map_err(cl_error)
}

pub(crate) struct DecodedGlobal {
    pub(crate) plan_fp: [u8; DIGEST_BYTES],
    pub(crate) workers: usize,
    pub(crate) columns: Vec<usize>,
    pub(crate) after_epoch: u64,
    pub(crate) entries: Vec<([u8; DIGEST_BYTES], Option<[u8; DIGEST_BYTES]>)>,
    pub(crate) owner: [u8; crate::BINS],
    pub(crate) channel_workers: usize,
    pub(crate) decisions: Vec<(u64, usize)>,
}

pub(crate) fn cl_decode_global(
    bytes: &[u8],
    expected_base_fp: &[u8; DIGEST_BYTES],
    expected_cols: usize,
    max_workers: usize,
    max_decisions: usize,
) -> Result<DecodedGlobal, Error> {
    const HEAD_WORDS: usize = 7;
    const ENTRY_STRIDE: usize = 3;
    const IDX_PLAN_FP: usize = 0;
    const IDX_WORKERS: usize = 1;
    const IDX_COLS: usize = 2;
    const IDX_AFTER: usize = 3;
    const IDX_OWNER: usize = 4;
    const IDX_CHAN_WORKERS: usize = 5;
    const IDX_DEC_COUNT: usize = 6;

    let words = binding::cl_decode_global(
        bytes,
        expected_base_fp,
        w(expected_cols),
        w(max_workers),
        w(max_decisions),
    )
    .map_err(cl_error)?;

    let plan_fp_at = words[IDX_PLAN_FP] as usize;
    let workers = words[IDX_WORKERS] as usize;
    let cols = words[IDX_COLS] as usize;
    let after_epoch = words[IDX_AFTER];
    let owner_at = words[IDX_OWNER] as usize;
    let channel_workers = words[IDX_CHAN_WORKERS] as usize;
    let count = words[IDX_DEC_COUNT] as usize;

    let plan_fp: [u8; DIGEST_BYTES] = bytes[plan_fp_at..plan_fp_at + DIGEST_BYTES]
        .try_into()
        .map_err(|_| Error::Overflow)?;
    let mut owner = [0u8; crate::BINS];
    owner.copy_from_slice(&bytes[owner_at..owner_at + crate::BINS]);

    let col_start = HEAD_WORDS;
    let entry_start = col_start + cols;
    let dec_start = entry_start + workers * ENTRY_STRIDE;

    let columns: Vec<usize> = words[col_start..entry_start]
        .iter()
        .map(|&c| usize::try_from(c).map_err(|_| Error::Overflow))
        .collect::<Result<_, _>>()?;

    let mut entries = Vec::with_capacity(workers);
    for i in 0..workers {
        let base = entry_start + i * ENTRY_STRIDE;
        let m_at = words[base] as usize;
        let has_ch = words[base + 1] != 0;
        let ch_at = words[base + 2] as usize;
        let m: [u8; DIGEST_BYTES] = bytes[m_at..m_at + DIGEST_BYTES]
            .try_into()
            .map_err(|_| Error::Overflow)?;
        let ch = if has_ch {
            let ch_digest: [u8; DIGEST_BYTES] = bytes[ch_at..ch_at + DIGEST_BYTES]
                .try_into()
                .map_err(|_| Error::Overflow)?;
            Some(ch_digest)
        } else {
            None
        };
        entries.push((m, ch));
    }

    let mut decisions = Vec::with_capacity(count);
    for i in 0..count {
        let base = dec_start + i * 2;
        let after = words[base];
        let w_val = usize::try_from(words[base + 1]).map_err(|_| Error::Overflow)?;
        decisions.push((after, w_val));
    }

    Ok(DecodedGlobal {
        plan_fp,
        workers,
        columns,
        after_epoch,
        entries,
        owner,
        channel_workers,
        decisions,
    })
}
