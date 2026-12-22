//! Vectorized (column-batch) execution of checked [`PreparedQuery`] plans:
//! single-table scans, filters, projections and aggregates, hash joins
//! (equality conjuncts of `ON` as keys, the rest as a residual predicate
//! evaluated over candidate-pair batches), vectorized nested-loop joins
//! when `ON` has no equality between the two sides, and chains of three or
//! more inner joins reordered by a greedy cost model over the measured
//! input sizes and key distinct counts, with their result put back into
//! written order. Results can be written into AoSoA tiles ([`TileSet`])
//! that are reused across executions.
//!
//! The executor runs in Vesper (`vesper/src/vector.ves`): rows are kept as
//! tuples of input row positions, so no value is copied, predicates run as
//! whole-batch loops producing SQL three-valued masks, and the selected rows
//! of each batch are counted to answer `COUNT` aggregates.
//!
//! Output order equals the row executor's: left-major, matches in right
//! order, an unmatched left row right after its (absent) matches, unmatched
//! right rows at the end.
use crate::execute::{DataSet, QueryResult};
use crate::plan::PreparedQuery;
use crate::port::{self, VMode};
use crate::{Error, ErrorKind, HermeticCatalog, Result, Value};
use std::collections::BTreeMap;

mod tiles;
pub use tiles::{Tile, TileSet, TILE_LANES};

/// Rows per column batch unless configured otherwise.
pub const DEFAULT_BATCH: usize = 1024;
const MAX_BATCH: usize = 1 << 16;

/// The vectorized executor's configuration: its batch size.
#[derive(Debug)]
pub struct VectorEngine {
    batch: usize,
}
impl Default for VectorEngine {
    fn default() -> Self {
        Self::new()
    }
}
impl VectorEngine {
    /// An engine with [`DEFAULT_BATCH`] rows per batch.
    pub fn new() -> Self {
        Self {
            batch: DEFAULT_BATCH,
        }
    }
    /// Batch size 1..=65,536 rows.
    pub fn with_batch(mut self, rows: usize) -> Result<Self> {
        if rows == 0 || rows > MAX_BATCH {
            return Err(Error::new(ErrorKind::Limit, "batch size out of range"));
        }
        self.batch = rows;
        Ok(self)
    }
    pub fn batch(&self) -> usize {
        self.batch
    }
}

/// SQL aggregates over output column indexes of a query.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aggregate {
    /// `COUNT(*)`.
    CountRows,
    /// `COUNT(col)`: non-null values.
    Count(usize),
    /// `SUM(col)` over U64, I64 or F64. Integer sums are exact and fail with
    /// `Overflow` iff the exact total does not fit; F64 sums add in row order.
    Sum(usize),
    /// Smallest non-null value; the first one wins among equals (+0/-0).
    Min(usize),
    Max(usize),
}

/// Reference row-at-a-time aggregation over a materialized result (for
/// example from the row executor). Same semantics as the vectorized path.
pub fn aggregate_rows(result: &QueryResult, aggs: &[Aggregate]) -> Result<Vec<Value>> {
    port::aggregate_rows(result, aggs)
}

impl PreparedQuery {
    /// The input orders the vectorized executor chooses for each chain of
    /// three or more inner joins (table names in execution order). Runs the
    /// plan's joins (not the projection) to measure input sizes.
    pub fn vectorized_join_orders(
        &self,
        catalog: &HermeticCatalog,
        data: &DataSet,
        params: &BTreeMap<String, Value>,
        engine: &VectorEngine,
    ) -> Result<Vec<Vec<String>>> {
        port::vexecute(self, catalog, data, params, engine.batch, VMode::Orders).orders()
    }

    /// Vectorized execution. Rows, order and column definitions equal
    /// [`PreparedQuery::execute`]; `work` counts batch cells and is not
    /// comparable with the row executor's counter.
    pub fn execute_vectorized(
        &self,
        catalog: &HermeticCatalog,
        data: &DataSet,
        params: &BTreeMap<String, Value>,
        engine: &VectorEngine,
    ) -> Result<QueryResult> {
        port::vexecute(self, catalog, data, params, engine.batch, VMode::Rows).rows(self)
    }

    /// Vectorized aggregates over the query's output columns, without
    /// materializing output rows.
    pub fn aggregate_vectorized(
        &self,
        catalog: &HermeticCatalog,
        data: &DataSet,
        params: &BTreeMap<String, Value>,
        engine: &VectorEngine,
        aggs: &[Aggregate],
    ) -> Result<Vec<Value>> {
        port::vexecute(
            self,
            catalog,
            data,
            params,
            engine.batch,
            VMode::Aggregates(aggs),
        )
        .aggregates(aggs.len())
    }
}
