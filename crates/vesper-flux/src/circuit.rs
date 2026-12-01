#[path = "cdc.rs"]
mod cdc;
#[path = "checkpoint.rs"]
mod checkpoint;
#[cfg(test)]
#[path = "circuit_differential.rs"]
mod differential_tests;
#[path = "circuit_reference.rs"]
mod reference;
pub use cdc::{CdcHeader, CdcPolicy, Ingested, SourceBinding, WeightPolicy};
pub use checkpoint::CheckpointLimits;
pub use checkpoint::durable::{
    DurableCheckpointer, DurableReport, DurableRestore, MAX_SPINE_LEVELS,
};
#[path = "cluster.rs"]
mod cluster;
pub use cluster::{
    BINS, CheckpointMode, CheckpointPhase, ClusterConfig, ClusterRun, CommittedCheckpoint,
    EpochSource, Fault, FaultKind, GcReport, LiveMigration, LiveRescale, Recovery, Rescale,
    RescaleRequest, run_cluster, run_cluster_with,
};
#[path = "kafka_client.rs"]
mod client;
#[path = "kafka_codec.rs"]
mod codec;
#[path = "kafka.rs"]
mod kafka;
#[path = "kafka_bench.rs"]
mod kafka_bench;
pub use kafka::{
    GroupOffsetSource, GroupOffsets, HeldProduce, KafkaBinding, KafkaCompression, KafkaConfig,
    KafkaConnection, KafkaPosition, KafkaProducer, KafkaRecord, KafkaSasl, KafkaSecurity,
    KafkaSink, KafkaSinkConfig, KafkaSinkStats, KafkaSource, KafkaSourceLimits, KafkaSourceStats,
    KafkaTls, PublishFault, SaslMechanism, cdc_value, kafka_record, read_kafka_output,
};
#[path = "kafka_group.rs"]
mod kafka_group;
pub use kafka_group::{GroupPoll, KafkaGroupConfig, KafkaGroupSource};
#[path = "log.rs"]
mod log;
#[path = "kafka_wire.rs"]
mod wire;

/// An uncompressed, non-transactional v2 record batch of `records` (the
/// ABBA benchmark's `kafka_encode` workload, examples/abba.rs).
#[doc(hidden)]
pub fn kafka_encode_batch(records: &[KafkaRecord]) -> Result<Vec<u8>, Error> {
    wire::encode_batch(records, KafkaCompression::None, wire::ProducerStamp::NONE).map_err(|e| {
        match e {
            wire::Fail::Local(e) => e,
            _ => Error::Kafka("encode"),
        }
    })
}
/// `rounds` rounds of a consumer group member's Kafka wire traffic, every
/// request framed and every response decoded (the ABBA benchmark's
/// `kafka_wire` workload); a digest of the results.
#[doc(hidden)]
pub fn kafka_wire_rounds(rounds: u64) -> u64 {
    kafka_bench::kafka_wire_rounds(rounds)
}
pub use log::{InputLog, LogLimits, LogRecovery};
#[path = "sink.rs"]
mod sink;
pub use sink::{CommitRecord, CommitSink, CrashMedium, MemorySink, QuarrySink, SinkRecovery};

use crate::{Budget, Error, Limits, ZSet, identity, zset::union};

/// Typed, total row expressions. Columns are validated when building the DAG.
#[derive(Clone, Debug)]
pub enum Predicate {
    Equal { column: usize, value: i64 },
    AtLeast { column: usize, value: i64 },
}
impl Predicate {
    fn column(&self) -> usize {
        match self {
            Self::Equal { column, .. } | Self::AtLeast { column, .. } => *column,
        }
    }
}
#[derive(Clone, Debug)]
pub enum Field {
    Column(usize),
    Constant(i64),
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodeId {
    origin: u64,
    index: usize,
}
#[derive(Clone, Debug)]
enum Op {
    Input(usize),
    Filter(usize, Predicate),
    Map(usize, Vec<Field>),
    Union(usize, usize),
    Join {
        a: usize,
        b: usize,
        ka: usize,
        kb: usize,
    },
    /// Re-partition by `key`. The identity on one executor; in a cluster the
    /// delta is shuffled so that every row lives on `route(row[key])`.
    /// Inserted only by the cluster planner, never by [`CircuitBuilder`].
    Exchange {
        a: usize,
        key: usize,
    },
}
#[derive(Clone, Debug)]
struct Node {
    op: Op,
    width: usize,
    depth: usize,
}
/// Append-only typed DAG: sharing is explicit through NodeIds, never recursive trees.
pub struct CircuitBuilder {
    origin: u64,
    limits: Limits,
    nodes: Vec<Node>,
    inputs: Vec<usize>,
}
impl CircuitBuilder {
    pub fn new(limits: Limits) -> Result<Self, Error> {
        Ok(Self {
            origin: identity()?,
            limits,
            nodes: Vec::new(),
            inputs: Vec::new(),
        })
    }
    fn get(&self, id: NodeId) -> Result<&Node, Error> {
        if id.origin != self.origin {
            return Err(Error::InvalidNode);
        }
        self.nodes.get(id.index).ok_or(Error::InvalidNode)
    }
    fn push(&mut self, op: Op, width: usize, depth: usize) -> Result<NodeId, Error> {
        if self.nodes.len() >= self.limits.max_nodes {
            return Err(Error::Limit("nodes"));
        }
        if width > self.limits.max_columns {
            return Err(Error::Limit("columns"));
        }
        if depth > self.limits.max_depth {
            return Err(Error::Limit("depth"));
        }
        let id = NodeId {
            origin: self.origin,
            index: self.nodes.len(),
        };
        self.nodes.push(Node { op, width, depth });
        Ok(id)
    }
    pub fn input(&mut self, width: usize) -> Result<NodeId, Error> {
        let slot = self.inputs.len();
        let id = self.push(Op::Input(slot), width, 1)?;
        self.inputs.push(width);
        Ok(id)
    }
    pub fn filter(&mut self, input: NodeId, pred: Predicate) -> Result<NodeId, Error> {
        let n = self.get(input)?;
        if pred.column() >= n.width {
            return Err(Error::Schema);
        }
        self.push(
            Op::Filter(input.index, pred),
            n.width,
            n.depth.checked_add(1).ok_or(Error::Overflow)?,
        )
    }
    pub fn map(&mut self, input: NodeId, fields: Vec<Field>) -> Result<NodeId, Error> {
        let n = self.get(input)?;
        if fields.len() > self.limits.max_columns {
            return Err(Error::Limit("columns"));
        }
        for field in &fields {
            if matches!(field, Field::Column(c) if *c >= n.width) {
                return Err(Error::Schema);
            }
        }
        let depth = n.depth.checked_add(1).ok_or(Error::Overflow)?;
        self.push(Op::Map(input.index, fields.clone()), fields.len(), depth)
    }
    pub fn union(&mut self, a: NodeId, b: NodeId) -> Result<NodeId, Error> {
        let (a_node, b_node) = (self.get(a)?, self.get(b)?);
        if a_node.width != b_node.width {
            return Err(Error::Schema);
        }
        self.push(
            Op::Union(a.index, b.index),
            a_node.width,
            a_node
                .depth
                .max(b_node.depth)
                .checked_add(1)
                .ok_or(Error::Overflow)?,
        )
    }
    /// Concatenates matching rows (including both join-key columns).
    pub fn equijoin(
        &mut self,
        a: NodeId,
        b: NodeId,
        ka: usize,
        kb: usize,
    ) -> Result<NodeId, Error> {
        let (na, nb) = (self.get(a)?, self.get(b)?);
        if ka >= na.width || kb >= nb.width {
            return Err(Error::Schema);
        }
        self.push(
            Op::Join {
                a: a.index,
                b: b.index,
                ka,
                kb,
            },
            na.width.checked_add(nb.width).ok_or(Error::Overflow)?,
            na.depth
                .max(nb.depth)
                .checked_add(1)
                .ok_or(Error::Overflow)?,
        )
    }
    pub fn finish(&self, output: NodeId) -> Result<Circuit, Error> {
        self.get(output)?;
        Circuit::assemble(
            self.nodes.clone(),
            self.inputs.clone(),
            output.index,
            self.limits,
        )
    }
}
#[derive(Clone, Debug)]
enum DOp {
    Delta(usize),
    Previous(usize),
    Apply(Op),
    Sum3(usize, usize, usize),
}
#[derive(Clone, Debug)]
struct DNode {
    op: DOp,
    depth: usize,
}
// The flat word encoding shared with `circuit.ves`: a node is
// `tag, width, args`, a differentiated node `depth, tag, args` (an applied
// operator's tag is its node tag plus `D_APPLY_OFFSET`), a planned node
// `key, depth, tag, width, args`. Integers and constants are one word each.
const TAG_INPUT: u64 = 0;
const TAG_FILTER: u64 = 1;
const TAG_MAP: u64 = 2;
const TAG_UNION: u64 = 3;
const TAG_JOIN: u64 = 4;
const TAG_EXCHANGE: u64 = 5;
const D_DELTA: u64 = 0;
const D_PREVIOUS: u64 = 1;
const D_SUM3: u64 = 2;
const D_APPLY_OFFSET: u64 = 2;
const PREDICATE_EQUAL: u64 = 0;
const PREDICATE_AT_LEAST: u64 = 1;
const FIELD_COLUMN: u64 = 0;
const FIELD_CONSTANT: u64 = 1;
/// Words of one map field: its kind (`FIELD_*`) and its column or constant.
pub(crate) const FIELD_WORDS: usize = 2;
/// A planned key word is the column plus this; 0 is no key.
const KEY_OFFSET: u64 = 1;

fn word(x: usize) -> u64 {
    x as u64
}
fn encode_nodes(nodes: &[Node]) -> Vec<u64> {
    let mut words = Vec::new();
    for n in nodes {
        let width = word(n.width);
        match &n.op {
            Op::Input(slot) => words.extend([TAG_INPUT, width, word(*slot)]),
            Op::Filter(a, p) => {
                let (kind, column, value) = match *p {
                    Predicate::Equal { column, value } => (PREDICATE_EQUAL, column, value),
                    Predicate::AtLeast { column, value } => (PREDICATE_AT_LEAST, column, value),
                };
                words.extend([
                    TAG_FILTER,
                    width,
                    word(*a),
                    kind,
                    word(column),
                    value as u64,
                ]);
            }
            Op::Map(a, fields) => {
                words.extend([TAG_MAP, width, word(*a), word(fields.len())]);
                for f in fields {
                    match f {
                        Field::Column(c) => words.extend([FIELD_COLUMN, word(*c)]),
                        Field::Constant(v) => words.extend([FIELD_CONSTANT, *v as u64]),
                    }
                }
            }
            Op::Union(a, b) => words.extend([TAG_UNION, width, word(*a), word(*b)]),
            Op::Join { a, b, ka, kb } => {
                words.extend([TAG_JOIN, width, word(*a), word(*b), word(*ka), word(*kb)])
            }
            Op::Exchange { a, key } => words.extend([TAG_EXCHANGE, width, word(*a), word(*key)]),
        }
    }
    words
}
/// A cursor over words returned by the Vesper planner.
struct Reader<'a> {
    words: &'a [u64],
}
impl<'a> Reader<'a> {
    fn new(words: &'a [u64]) -> Self {
        Self { words }
    }
    fn done(&self) -> bool {
        self.words.is_empty()
    }
    fn word(&mut self) -> Result<u64, Error> {
        let (first, rest) = self.words.split_first().ok_or(Error::InvalidNode)?;
        self.words = rest;
        Ok(*first)
    }
    fn usize(&mut self) -> Result<usize, Error> {
        Ok(self.word()? as usize)
    }
    /// The operator of node tag `tag`, from its arguments.
    fn op(&mut self, tag: u64) -> Result<Op, Error> {
        Ok(match tag {
            TAG_INPUT => Op::Input(self.usize()?),
            TAG_FILTER => {
                let a = self.usize()?;
                let kind = self.word()?;
                let column = self.usize()?;
                let value = self.word()? as i64;
                Op::Filter(
                    a,
                    if kind == PREDICATE_AT_LEAST {
                        Predicate::AtLeast { column, value }
                    } else {
                        Predicate::Equal { column, value }
                    },
                )
            }
            TAG_MAP => {
                let a = self.usize()?;
                let count = self.usize()?;
                let mut fields = Vec::new();
                for _ in 0..count {
                    let kind = self.word()?;
                    let value = self.word()?;
                    fields.push(if kind == FIELD_CONSTANT {
                        Field::Constant(value as i64)
                    } else {
                        Field::Column(value as usize)
                    });
                }
                Op::Map(a, fields)
            }
            TAG_UNION => Op::Union(self.usize()?, self.usize()?),
            TAG_JOIN => Op::Join {
                a: self.usize()?,
                b: self.usize()?,
                ka: self.usize()?,
                kb: self.usize()?,
            },
            TAG_EXCHANGE => Op::Exchange {
                a: self.usize()?,
                key: self.usize()?,
            },
            _ => return Err(Error::InvalidNode),
        })
    }
}

#[derive(Clone, Debug)]
pub struct Circuit {
    nodes: Vec<Node>,
    inputs: Vec<usize>,
    output: usize,
    limits: Limits,
    diff: Vec<DNode>,
    delta: Vec<usize>,
}
impl Circuit {
    /// Differentiate an append-only node list (shared by the builder and the
    /// cluster planner). The Rust planner is the default until the Vesper
    /// one (`circuit.ves`) clears the flip gate (feature `vesper-planner`).
    fn assemble(
        nodes: Vec<Node>,
        inputs: Vec<usize>,
        output: usize,
        limits: Limits,
    ) -> Result<Self, Error> {
        if cfg!(feature = "vesper-planner") {
            Self::assemble_vesper(nodes, inputs, output, limits)
        } else {
            Self::assemble_ref(nodes, inputs, output, limits)
        }
    }

    /// `assemble` in Vesper (`circuit.ves`).
    fn assemble_vesper(
        nodes: Vec<Node>,
        inputs: Vec<usize>,
        output: usize,
        limits: Limits,
    ) -> Result<Self, Error> {
        let words = encode_nodes(&nodes);
        let out = crate::port::circuit_assemble(&words, nodes.len(), limits)?;
        let (delta, records) = out
            .split_at_checked(nodes.len())
            .ok_or(Error::InvalidNode)?;
        let delta = delta.iter().map(|d| *d as usize).collect();
        let mut reader = Reader::new(records);
        let mut diff = Vec::new();
        while !reader.done() {
            let depth = reader.usize()?;
            let op = match reader.word()? {
                D_DELTA => DOp::Delta(reader.usize()?),
                D_PREVIOUS => DOp::Previous(reader.usize()?),
                D_SUM3 => DOp::Sum3(reader.usize()?, reader.usize()?, reader.usize()?),
                tag => DOp::Apply(
                    reader.op(tag
                        .checked_sub(D_APPLY_OFFSET)
                        .filter(|t| *t != TAG_INPUT)
                        .ok_or(Error::InvalidNode)?)?,
                ),
            };
            diff.push(DNode { op, depth });
        }
        Ok(Circuit {
            nodes,
            inputs,
            output,
            limits,
            diff,
            delta,
        })
    }

    /// Plan this circuit for a cluster partitioned by `cols` (one key column
    /// per input): propagate partition keys and insert an [`Op::Exchange`]
    /// before every join input whose key is not its join key. Returns the
    /// planned circuit and every planned node's partition key (`None` when
    /// rows are not placed by any column). Rust by default, like `assemble`.
    pub(crate) fn plan(&self, cols: &[usize]) -> Result<(Circuit, Vec<Option<usize>>), Error> {
        if cfg!(feature = "vesper-planner") {
            self.plan_vesper(cols)
        } else {
            self.plan_ref(cols)
        }
    }

    /// `plan` in Vesper (`circuit.ves`).
    fn plan_vesper(&self, cols: &[usize]) -> Result<(Circuit, Vec<Option<usize>>), Error> {
        let words = encode_nodes(&self.nodes);
        let widths: Vec<u64> = self.inputs.iter().map(|w| word(*w)).collect();
        let cols: Vec<u64> = cols.iter().map(|c| word(*c)).collect();
        let out = crate::port::circuit_plan(
            &words,
            self.nodes.len(),
            &widths,
            &cols,
            word(self.output),
            self.limits,
        )?;
        let (output, records) = out.split_last().ok_or(Error::InvalidNode)?;
        let mut reader = Reader::new(records);
        let mut nodes = Vec::new();
        let mut keys = Vec::new();
        while !reader.done() {
            let key = reader.word()?;
            keys.push(key.checked_sub(KEY_OFFSET).map(|k| k as usize));
            let depth = reader.usize()?;
            let tag = reader.word()?;
            let width = reader.usize()?;
            nodes.push(Node {
                op: reader.op(tag)?,
                width,
                depth,
            });
        }
        let planned =
            Circuit::assemble_vesper(nodes, self.inputs.clone(), *output as usize, self.limits)?;
        Ok((planned, keys))
    }

    /// Differentiated index and row width of every exchange.
    pub(crate) fn exchange_widths(&self) -> std::collections::BTreeMap<usize, usize> {
        self.nodes
            .iter()
            .enumerate()
            .filter(|(_, n)| matches!(n.op, Op::Exchange { .. }))
            .map(|(i, n)| (self.delta[i], n.width))
            .collect()
    }
    /// Exchange nodes inserted by [`Circuit::plan`].
    pub(crate) fn exchange_count(&self) -> usize {
        self.nodes
            .iter()
            .filter(|n| matches!(n.op, Op::Exchange { .. }))
            .count()
    }

    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }
    pub fn differentiated_node_count(&self) -> usize {
        self.diff.len()
    }
    /// Independent full batch evaluator over the original relational DAG.
    pub fn batch(&self, inputs: &[ZSet]) -> Result<ZSet, Error> {
        self.validate_inputs(inputs)?;
        let mut budget = Budget::new(self.limits);
        let mut values = Vec::new();
        for node in &self.nodes {
            budget.charge(1)?;
            let value = match &node.op {
                Op::Input(slot) => copy(&inputs[*slot], self.limits, &mut budget)?,
                op => apply(op, &values, self.limits, &mut budget)?,
            };
            values.push(value);
        }
        let out = values.swap_remove(self.output);
        self.check_output(out)
    }
    fn check_output(&self, out: ZSet) -> Result<ZSet, Error> {
        if out.len() > self.limits.max_output {
            return Err(Error::Limit("output"));
        }
        Ok(out)
    }
    fn validate_inputs(&self, inputs: &[ZSet]) -> Result<(), Error> {
        if inputs.len() != self.inputs.len() {
            return Err(Error::InputCount);
        }
        for (input, width) in inputs.iter().zip(&self.inputs) {
            if input.width != *width {
                return Err(Error::Schema);
            }
            if input.len() > self.limits.max_rows {
                return Err(Error::Limit("rows"));
            }
        }
        Ok(())
    }
    pub fn executor(self) -> Executor {
        let prior = self
            .nodes
            .iter()
            .map(|n| ZSet::from_rows(n.width, Default::default()))
            .collect();
        let versions = vec![0; self.nodes.len()];
        Executor {
            circuit: self,
            prior,
            ticks: 0,
            source: None,
            lineage: fresh_lineage(),
            versions,
        }
    }
}
/// One canonical delta per declared input, in declaration order.
#[derive(Clone, Debug)]
pub struct TickInput {
    pub deltas: Vec<ZSet>,
}
#[derive(Debug)]
pub struct Executor {
    circuit: Circuit,
    prior: Vec<ZSet>,
    ticks: u64,
    source: Option<cdc::SourceState>,
    /// Process-local identity of this state history; replaced on every restore,
    /// so an incremental checkpointer never trusts change counters across them.
    /// 0 (identity exhausted) disables incremental reuse.
    lineage: u64,
    /// Per-original-node change counters: bumped when a tick's delta for that
    /// node's integral is nonzero. Durable checkpoints rewrite only changed nodes.
    versions: Vec<u64>,
}
fn fresh_lineage() -> u64 {
    identity().unwrap_or(0)
}
impl Executor {
    /// The circuit this executor runs.
    pub fn circuit(&self) -> &Circuit {
        &self.circuit
    }
    pub fn ticks(&self) -> u64 {
        self.ticks
    }
    pub fn materialized(&self) -> &ZSet {
        &self.prior[self.circuit.output]
    }
    /// Commits only after every differentiated operator and integral passes.
    /// Borrowed input remains caller-owned on both success and failure.
    pub fn tick(&mut self, input: &TickInput) -> Result<ZSet, Error> {
        if self.source.is_some() {
            return Err(Error::SourceMode);
        }
        self.tick_inner(input)
    }
    fn tick_inner(&mut self, input: &TickInput) -> Result<ZSet, Error> {
        let mut staged = self.stage(input)?;
        if self.run_stage(&mut staged, false)?.is_some() {
            return Err(Error::InvalidNode);
        }
        self.finish_stage(staged)
    }
    /// Begin a tick whose exchanges may be served by a cluster shuffle.
    pub(crate) fn stage(&self, input: &TickInput) -> Result<Staged, Error> {
        let c = &self.circuit;
        c.validate_inputs(&input.deltas)?;
        let next_tick = self.ticks.checked_add(1).ok_or(Error::Overflow)?;
        Ok(Staged {
            deltas: input.deltas.clone(),
            values: Vec::with_capacity(c.diff.len()),
            budget: Budget::new(c.limits),
            next_tick,
        })
    }
    /// Evaluate differentiated nodes in order. With `remote`, stop before an
    /// exchange and return `(node, key)`: the caller scatters
    /// `staged.local(node)` by `key` and calls [`Executor::provide`] with
    /// the gathered delta. Without it, an exchange is the identity.
    pub(crate) fn run_stage(
        &self,
        st: &mut Staged,
        remote: bool,
    ) -> Result<Option<(usize, usize)>, Error> {
        let c = &self.circuit;
        while st.values.len() < c.diff.len() {
            let node = &c.diff[st.values.len()];
            st.budget.charge(1)?;
            let value = match &node.op {
                DOp::Delta(slot) => copy(&st.deltas[*slot], c.limits, &mut st.budget)?,
                DOp::Previous(node) => copy(&self.prior[*node], c.limits, &mut st.budget)?,
                DOp::Apply(Op::Exchange { a, key }) if remote => {
                    return Ok(Some((*a, *key)));
                }
                DOp::Apply(op) => apply(op, &st.values, c.limits, &mut st.budget)?,
                DOp::Sum3(a, b, d) => union(
                    &[&st.values[*a], &st.values[*b], &st.values[*d]],
                    c.limits,
                    &mut st.budget,
                )?,
            };
            st.values.push(value);
        }
        Ok(None)
    }
    /// Supply the gathered value of the exchange `run_stage` stopped at.
    pub(crate) fn provide(&self, st: &mut Staged, gathered: ZSet) -> Result<(), Error> {
        let c = &self.circuit;
        let node = c.diff.get(st.values.len()).ok_or(Error::InvalidNode)?;
        let DOp::Apply(Op::Exchange { a, .. }) = node.op else {
            return Err(Error::InvalidNode);
        };
        if gathered.width != st.values[a].width {
            return Err(Error::Schema);
        }
        if gathered.len() > c.limits.max_rows {
            return Err(Error::Limit("rows"));
        }
        st.budget.charge(gathered.len())?;
        st.values.push(gathered);
        Ok(())
    }
    pub(crate) fn finish_stage(&mut self, mut st: Staged) -> Result<ZSet, Error> {
        let c = &self.circuit;
        if st.values.len() != c.diff.len() {
            return Err(Error::InvalidNode);
        }
        let values = &st.values;
        let budget = &mut st.budget;
        let mut versions = self.versions.clone();
        for (id, version) in versions.iter_mut().enumerate() {
            if !values[c.delta[id]].is_empty() {
                *version = version.checked_add(1).ok_or(Error::Overflow)?;
            }
        }
        let mut next = Vec::new();
        for (id, prior) in self.prior.iter().enumerate() {
            next.push(union(&[prior, &values[c.delta[id]]], c.limits, budget)?);
        }
        let out = c.check_output(copy(&values[c.delta[c.output]], c.limits, budget)?)?;
        // Bound the materialized output too, before any state mutation.
        if next[c.output].len() > c.limits.max_output {
            return Err(Error::Limit("output"));
        }
        self.prior = next;
        self.ticks = st.next_tick;
        self.versions = versions;
        Ok(out)
    }
    /// Build an executor from integrals computed elsewhere (cluster
    /// rescaling). The state is revalidated as a checkpoint would be.
    pub(crate) fn from_state(
        circuit: Circuit,
        prior: Vec<ZSet>,
        ticks: u64,
        limits: CheckpointLimits,
    ) -> Result<Self, Error> {
        let mut budget = limits.budget(&circuit);
        checkpoint::validate_state(&circuit, &prior, ticks, None, limits, &mut budget)?;
        let versions = vec![0; prior.len()];
        Ok(Executor {
            circuit,
            prior,
            ticks,
            source: None,
            lineage: fresh_lineage(),
            versions,
        })
    }
    /// Integrals of every original node, in node order.
    pub(crate) fn integrals(&self) -> &[ZSet] {
        &self.prior
    }
}
/// A tick in progress (see [`Executor::run_stage`]).
pub(crate) struct Staged {
    deltas: Vec<ZSet>,
    values: Vec<ZSet>,
    budget: Budget,
    next_tick: u64,
}
impl Staged {
    /// Value of an already evaluated differentiated node.
    pub(crate) fn local(&self, node: usize) -> Result<&ZSet, Error> {
        self.values.get(node).ok_or(Error::InvalidNode)
    }
    /// Index of the next differentiated node to evaluate.
    pub(crate) fn position(&self) -> usize {
        self.values.len()
    }
}
fn copy(set: &ZSet, limits: Limits, budget: &mut Budget) -> Result<ZSet, Error> {
    union(&[set], limits, budget)
}
fn apply(op: &Op, values: &[ZSet], limits: Limits, budget: &mut Budget) -> Result<ZSet, Error> {
    // The operators run in the Vesper kernels (src/port.rs).
    match op {
        Op::Input(_) => Err(Error::InvalidNode),
        Op::Union(a, b) => union(&[&values[*a], &values[*b]], limits, budget),
        Op::Exchange { a, .. } => copy(&values[*a], limits, budget),
        Op::Filter(a, p) => {
            let (at_least, column, value) = match *p {
                Predicate::Equal { column, value } => (false, column, value),
                Predicate::AtLeast { column, value } => (true, column, value),
            };
            crate::port::filter(&values[*a], at_least, column, value, limits, budget)
        }
        Op::Map(a, fields) => {
            let mut pairs = Vec::with_capacity(fields.len() * FIELD_WORDS);
            for f in fields {
                match f {
                    Field::Column(c) => pairs.extend([FIELD_COLUMN as i64, *c as i64]),
                    Field::Constant(v) => pairs.extend([FIELD_CONSTANT as i64, *v]),
                }
            }
            crate::port::map(&values[*a], &pairs, limits, budget)
        }
        Op::Join { a, b, ka, kb } => {
            crate::port::join(&values[*a], &values[*b], *ka, *kb, limits, budget)
        }
    }
}

/// Nodes in the `circuit_plan_rounds` benchmark circuit.
const BENCH_STEPS: u64 = 1500;
/// Inputs of the benchmark circuit, and each input's width.
const BENCH_INPUTS: usize = 4;
const BENCH_WIDTH: usize = 3;
/// Limits of the benchmark circuit.
const BENCH_MAX_NODES: usize = 4096;
const BENCH_MAX_DEPTH: usize = 512;
/// Operator kinds the benchmark's builder picks from (filter, map, union,
/// join), and the range of its filter constants.
const BENCH_OPS: u64 = 4;
const BENCH_FILTER_VALUES: u64 = 8;
/// LCG constants of the benchmark's seeded builder.
const BENCH_LCG_MUL: u64 = 6_364_136_223_846_793_005;
const BENCH_LCG_ADD: u64 = 1_442_695_040_888_963_407;
const BENCH_LCG_SHIFT: u32 = 33;

/// `rounds` rounds of differentiating and cluster-planning one large seeded
/// circuit (the ABBA benchmark's `circuit_plan` workload); a digest of the
/// results. The planner is Rust unless the `vesper-planner` feature is on.
#[doc(hidden)]
pub fn circuit_plan_rounds(rounds: u64) -> u64 {
    let limits = Limits {
        max_nodes: BENCH_MAX_NODES,
        max_depth: BENCH_MAX_DEPTH,
        ..Limits::default()
    };
    let mut seed: u64 = 1;
    let mut next = |n: u64| {
        seed = seed.wrapping_mul(BENCH_LCG_MUL).wrapping_add(BENCH_LCG_ADD);
        (seed >> BENCH_LCG_SHIFT) % n
    };
    let mut b = CircuitBuilder::new(limits).expect("builder");
    let mut ids: Vec<(NodeId, usize)> = (0..BENCH_INPUTS)
        .map(|_| (b.input(BENCH_WIDTH).expect("input"), BENCH_WIDTH))
        .collect();
    for _ in 0..BENCH_STEPS {
        let (a, wa) = ids[next(ids.len() as u64) as usize];
        let (c, wc) = ids[next(ids.len() as u64) as usize];
        let made = match next(BENCH_OPS) {
            0 => b
                .filter(
                    a,
                    Predicate::AtLeast {
                        column: next(wa as u64) as usize,
                        value: next(BENCH_FILTER_VALUES) as i64,
                    },
                )
                .map(|n| (n, wa)),
            1 => b
                .map(
                    a,
                    vec![Field::Column(next(wa as u64) as usize); BENCH_WIDTH],
                )
                .map(|n| (n, BENCH_WIDTH)),
            2 if wa == wc => b.union(a, c).map(|n| (n, wa)),
            _ => b
                .equijoin(a, c, next(wa as u64) as usize, next(wc as u64) as usize)
                .map(|n| (n, wa + wc)),
        };
        if let Ok(n) = made {
            ids.push(n);
        }
    }
    let output = ids[ids.len() - 1].0.index;
    let (nodes, inputs) = (b.nodes.clone(), b.inputs.clone());
    let mut h: u64 = 0;
    let mut mix = |x: u64| h = (h ^ x).wrapping_mul(crate::FNV_PRIME);
    for round in 0..rounds {
        #[cfg(feature = "vesper-planner")]
        let c = Circuit::assemble(nodes.clone(), inputs.clone(), output, limits);
        #[cfg(not(feature = "vesper-planner"))]
        let c = Circuit::assemble_ref(nodes.clone(), inputs.clone(), output, limits);
        let Ok(c) = c else {
            mix(u64::MAX);
            continue;
        };
        let cols: Vec<usize> = inputs.iter().map(|w| (round as usize) % *w).collect();
        #[cfg(feature = "vesper-planner")]
        let planned = c.plan(&cols);
        #[cfg(not(feature = "vesper-planner"))]
        let planned = c.plan_ref(&cols);
        mix(c.diff.len() as u64);
        mix(c.delta.iter().map(|d| *d as u64).sum());
        mix(c.diff.iter().map(|d| d.depth as u64).sum());
        if let Ok((p, keys)) = planned {
            mix(p.nodes.len() as u64);
            mix(p.diff.len() as u64);
            mix(keys
                .iter()
                .map(|k| k.map_or(0, |k| k as u64 + KEY_OFFSET))
                .sum());
        }
    }
    h
}
