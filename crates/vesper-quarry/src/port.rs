//! The `vesper-port` build: the SQL front end, catalog DDL replay,
//! optimizer and row executor run in Vesper (`vesper/src/lib.ves`), reached
//! through the generated `port/binding.rs` (port wave P1 lane 7, #904).
//!
//! The crate's types stay in Rust (the vectorized executor and the store
//! read them), so this module only encodes inputs as flat word streams plus
//! one text pool, and rebuilds the crate's types from the streams the port
//! returns. Every text field is an `(offset, length)` range of a pool.
//!
//! Encodings (shared with the comments in `vesper/src/lib.ves`):
//! * scalar type: its index (`U64` 0 .. `Bytes` 5); a type word is 0 for
//!   none and the index plus one otherwise;
//! * value: `[tag, a, b]` with tags `Null` 0, `U64` 1, `I64` 2, `F64` 3
//!   (`a` = bits), `Bool` 4, `Text` 5 and `Bytes` 6 (`a, b` = pool range);
//! * catalog: `[ntables, (name, ncols, (name, ty, nullable)*)*]`;
//! * typed expression: `[tag, type word, nullable, payload..]`, see
//!   [`Dec::expr`];
//! * plan: `Scan [0, table, binding, nslots, slots.., npreds, preds..]`,
//!   `Filter [1, predicate, input]`, `Join [2, kind, lhs, rhs, on]`.
//!
//! `prepare` passes its catalog as slices of the Vesper build's own
//! `CTab`/`CCol` mirrors instead (export ABI v3 lends them in place; port
//! parity lane 7, #955).
//!
//! `Q` handles own their Vesper allocations and are freed on drop.
#![allow(unsafe_code)]

use crate::execute::{rows_bytes, validate_rows, DataSet, QueryResult};
use crate::parse::Cmp;
use crate::plan::{
    AccessPath, AccessPlan, BindingPath, BoundColumn, ExprNode, IndexBound, JoinKind,
    PreparedQuery, RelPlan, TypedExpr,
};
use crate::vector::Aggregate;
use crate::{
    bound, identifier, ColumnDef, DdlChange, Error, ErrorKind, HermeticCatalog, Limits, ParamDef,
    Result, ScalarType, Value,
};
use std::collections::BTreeMap;
use std::mem::size_of;
use vesper_port_abi::Word;

#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod binding;

const KINDS: [ErrorKind; 10] = [
    ErrorKind::Syntax,
    ErrorKind::Unknown,
    ErrorKind::Duplicate,
    ErrorKind::Ambiguous,
    ErrorKind::Type,
    ErrorKind::Limit,
    ErrorKind::Stale,
    ErrorKind::Data,
    ErrorKind::Overflow,
    ErrorKind::Unsupported,
];
const TYPES: [ScalarType; 6] = [
    ScalarType::U64,
    ScalarType::I64,
    ScalarType::F64,
    ScalarType::Bool,
    ScalarType::Text,
    ScalarType::Bytes,
];

fn ty_index(ty: ScalarType) -> u64 {
    TYPES.iter().position(|t| *t == ty).unwrap_or(0) as u64
}
fn cmp_index(c: Cmp) -> u64 {
    CMPS.iter().position(|x| *x == c).unwrap_or(0) as u64
}
const CMPS: [Cmp; 6] = [Cmp::Eq, Cmp::Ne, Cmp::Lt, Cmp::Le, Cmp::Gt, Cmp::Ge];
fn kind_index(k: JoinKind) -> u64 {
    JOINS.iter().position(|x| *x == k).unwrap_or(0) as u64
}
const JOINS: [JoinKind; 4] = [
    JoinKind::Inner,
    JoinKind::Left,
    JoinKind::Right,
    JoinKind::Full,
];
/// Index bounds by their word in an access path.
const BOUNDS: [IndexBound; 4] = [
    IndexBound::Eq,
    IndexBound::Range,
    IndexBound::Lower,
    IndexBound::Upper,
];

// Value triple tags (`[tag, a, b]`, see the module docs).
pub(crate) const VAL_NULL: u64 = 0;
const VAL_U64: u64 = 1;
const VAL_I64: u64 = 2;
const VAL_F64: u64 = 3;
const VAL_BOOL: u64 = 4;
pub(crate) const VAL_TEXT: u64 = 5;
pub(crate) const VAL_BYTES: u64 = 6;
/// Words of a value triple.
pub(crate) const VALUE_WORDS: usize = 3;
/// The type word of an untyped expression; a type is its index plus one.
const TYPE_WORD_NONE: u64 = 0;

// Typed expression tags (see [`Dec::expr`]).
const EXPR_COLUMN: u64 = 0;
const EXPR_PARAM: u64 = 1;
const EXPR_LITERAL: u64 = 2;
const EXPR_COMPARE: u64 = 3;
const EXPR_AND: u64 = 4;
const EXPR_OR: u64 = 5;
const EXPR_NOT: u64 = 6;
const EXPR_IS_NULL: u64 = 7;

// Plan node tags.
const PLAN_SCAN: u64 = 0;
const PLAN_FILTER: u64 = 1;
const PLAN_JOIN: u64 = 2;

/// The tag of a created table among the applied DDL changes (any other
/// tag drops one).
const DDL_CREATE: u64 = 0;

// What a vectorized execution returns (`VMode`).
const VMODE_ROWS: u64 = 0;
const VMODE_AGGREGATES: u64 = 1;
const VMODE_ORDERS: u64 = 2;

// Aggregate tags (each followed by its column).
const AGG_COUNT_ROWS: u64 = 0;
const AGG_COUNT: u64 = 1;
const AGG_SUM: u64 = 2;
const AGG_MIN: u64 = 3;
const AGG_MAX: u64 = 4;

// Access path kinds (any other kind is an index join).
const PATH_SCAN: u64 = 0;
const PATH_INDEX: u64 = 1;
/// Words of one binding's access path: kind, index name (offset and
/// length), bound, outer binding, slot, rows and cost.
const ACCESS_PATH_WORDS: usize = 8;

/// Where the values of an `Aggregates` result start (after the work
/// counter).
const AGGREGATES_AT: usize = 1;
/// Where the cells of a `Rows` result start (after the work counter and
/// the row count).
const CELLS_AT: usize = 2;

/// Words of the limits input: every [`Limits`] field, then the sizes of a
/// `Value` and a row.
const LIMIT_WORDS: usize = 16;

// Initial encoder capacities (words, text bytes) for typical calls.
const PREPARE_WORDS: usize = 16;
const PREPARE_TEXT: usize = 64;
const PLAN_WORDS: usize = 64;
/// Execution input words besides the data.
const EXEC_FIXED_WORDS: usize = 64;
/// Execution input text bytes besides the data's text and bytes.
const EXEC_TEXT_SLACK: usize = 256;

fn limit_words(l: Limits) -> [u64; LIMIT_WORDS] {
    [
        l.sql_bytes,
        l.tokens,
        l.nodes,
        l.nesting,
        l.tables,
        l.columns_per_table,
        l.relations,
        l.input_rows,
        l.input_bytes,
        l.work,
        l.intermediate_rows,
        l.intermediate_bytes,
        l.output_rows,
        l.output_bytes,
        size_of::<Value>(),
        size_of::<Vec<Value>>(),
    ]
    .map(|x| x as u64)
}

/// An input under construction: words plus the text pool they point into.
#[derive(Default)]
struct Enc {
    words: Vec<u64>,
    text: Vec<u8>,
    /// The position of the data in `words` (`exec_input`).
    data_at: usize,
}
impl Enc {
    /// An encoder with room for a typical call, so that small inputs do not
    /// grow the buffers word by word.
    fn sized(words: usize, text: usize) -> Self {
        Self {
            words: Vec::with_capacity(words),
            text: Vec::with_capacity(text),
            data_at: 0,
        }
    }
    fn w(&mut self, x: u64) {
        self.words.push(x);
    }
    fn bytes(&mut self, b: &[u8]) {
        let off = self.text.len() as u64;
        self.text.extend_from_slice(b);
        self.w(off);
        self.w(b.len() as u64);
    }
    fn s(&mut self, s: &str) {
        self.bytes(s.as_bytes());
    }
    fn value(&mut self, v: &Value) {
        match v {
            Value::Null => self.words.extend([VAL_NULL, 0, 0]),
            Value::U64(x) => self.words.extend([VAL_U64, *x, 0]),
            Value::I64(x) => self.words.extend([VAL_I64, *x as u64, 0]),
            Value::F64(x) => self.words.extend([VAL_F64, x.to_bits(), 0]),
            Value::Bool(x) => self.words.extend([VAL_BOOL, u64::from(*x), 0]),
            Value::Text(s) => {
                self.w(VAL_TEXT);
                self.s(s);
            }
            Value::Bytes(b) => {
                self.w(VAL_BYTES);
                self.bytes(b);
            }
        }
    }
    /// A value whose text or bytes are only counted, not copied (the port
    /// reads nothing but their length).
    fn value_len(&mut self, v: &Value) {
        match v {
            Value::Text(s) => self.words.extend([VAL_TEXT, 0, s.len() as u64]),
            Value::Bytes(b) => self.words.extend([VAL_BYTES, 0, b.len() as u64]),
            v => self.value(v),
        }
    }
    fn rows(&mut self, rows: &[Vec<Value>], counted: bool) {
        self.w(rows.len() as u64);
        for row in rows {
            self.w(row.len() as u64);
            for v in row {
                if counted {
                    self.value_len(v);
                } else {
                    self.value(v);
                }
            }
        }
    }
    fn catalog(&mut self, c: &HermeticCatalog) {
        self.w(c.tables.len() as u64);
        for (name, cols) in &c.tables {
            self.s(name);
            self.w(cols.len() as u64);
            for col in cols {
                self.s(&col.name);
                self.w(ty_index(col.ty));
                self.w(u64::from(col.nullable));
            }
        }
    }
    /// The catalog as the Vesper build's own `CTab`/`CCol` storage (export
    /// ABI v3 lends both slices in place), with the names in the text pool.
    fn catalog_mirrors(
        &mut self,
        c: &HermeticCatalog,
    ) -> (Vec<binding::repr::CTab>, Vec<binding::repr::CCol>) {
        let mut tabs = Vec::with_capacity(c.tables.len());
        let mut cols = Vec::with_capacity(c.tables.values().map(Vec::len).sum());
        for (name, defs) in &c.tables {
            let (noff, nlen) = self.range(name.as_bytes());
            tabs.push(binding::repr::CTab {
                noff,
                nlen,
                start: cols.len() as u64,
                n: defs.len() as u64,
            });
            for col in defs {
                let (noff, nlen) = self.range(col.name.as_bytes());
                cols.push(binding::repr::CCol {
                    noff,
                    nlen,
                    ty: ty_index(col.ty),
                    nullable: Word::new(col.nullable),
                    used: Word::new(false),
                });
            }
        }
        (tabs, cols)
    }
    /// Appends `b` to the text pool and returns its range.
    fn range(&mut self, b: &[u8]) -> (u64, u64) {
        let off = self.text.len() as u64;
        self.text.extend_from_slice(b);
        (off, b.len() as u64)
    }
    fn expr(&mut self, e: &TypedExpr) {
        let tag = match &e.node {
            ExprNode::Column { .. } => EXPR_COLUMN,
            ExprNode::Param(_) => EXPR_PARAM,
            ExprNode::Literal(_) => EXPR_LITERAL,
            ExprNode::Compare(..) => EXPR_COMPARE,
            ExprNode::And(..) => EXPR_AND,
            ExprNode::Or(..) => EXPR_OR,
            ExprNode::Not(_) => EXPR_NOT,
            ExprNode::IsNull(..) => EXPR_IS_NULL,
        };
        self.w(tag);
        self.w(e.ty.map_or(TYPE_WORD_NONE, |t| ty_index(t) + 1));
        self.w(u64::from(e.nullable));
        match &e.node {
            ExprNode::Column { slot, binding } => {
                self.w(*slot as u64);
                self.w(*binding as u64);
            }
            ExprNode::Param(name) => self.s(name),
            ExprNode::Literal(v) => self.value(v),
            ExprNode::Compare(op, a, b) => {
                self.w(cmp_index(*op));
                self.expr(a);
                self.expr(b);
            }
            ExprNode::And(a, b) | ExprNode::Or(a, b) => {
                self.expr(a);
                self.expr(b);
            }
            ExprNode::Not(x) => self.expr(x),
            ExprNode::IsNull(x, negated) => {
                self.w(u64::from(*negated));
                self.expr(x);
            }
        }
    }
    fn plan(&mut self, p: &RelPlan) {
        match p {
            RelPlan::Scan {
                table,
                binding,
                columns,
                predicates,
            } => {
                self.w(PLAN_SCAN);
                self.s(table);
                self.w(*binding as u64);
                self.w(columns.len() as u64);
                for &c in columns {
                    self.w(c as u64);
                }
                self.w(predicates.len() as u64);
                for e in predicates {
                    self.expr(e);
                }
            }
            RelPlan::Filter { predicate, input } => {
                self.w(PLAN_FILTER);
                self.expr(predicate);
                self.plan(input);
            }
            RelPlan::Join { kind, lhs, rhs, on } => {
                self.w(PLAN_JOIN);
                self.w(kind_index(*kind));
                self.plan(lhs);
                self.plan(rhs);
                self.expr(on);
            }
        }
    }
}

/// A reader over a returned word stream and its pool.
struct Dec<'a> {
    words: &'a [u64],
    pool: &'a [u8],
    at: usize,
}
impl Dec<'_> {
    fn w(&mut self) -> u64 {
        let x = self.words.get(self.at).copied().unwrap_or(0);
        self.at += 1;
        x
    }
    fn n(&mut self) -> usize {
        self.w() as usize
    }
    fn b(&mut self) -> bool {
        self.w() != 0
    }
    fn bytes(&mut self) -> &[u8] {
        let off = self.n();
        let len = self.n();
        self.pool.get(off..off + len).unwrap_or_default()
    }
    fn raw(&mut self) -> Vec<u8> {
        self.bytes().to_vec()
    }
    /// One allocation per string: the port only returns valid UTF-8, so
    /// the lossy conversion borrows and `into_owned` copies once.
    fn s(&mut self) -> String {
        String::from_utf8_lossy(self.bytes()).into_owned()
    }
    fn ty(&mut self) -> ScalarType {
        TYPES[self.n().min(TYPES.len() - 1)]
    }
    fn value(&mut self) -> Value {
        match self.w() {
            VAL_U64 => {
                let x = self.w();
                self.w();
                Value::U64(x)
            }
            VAL_I64 => {
                let x = self.w();
                self.w();
                Value::I64(x as i64)
            }
            VAL_F64 => {
                let x = self.w();
                self.w();
                Value::F64(f64::from_bits(x))
            }
            VAL_BOOL => {
                let x = self.b();
                self.w();
                Value::Bool(x)
            }
            VAL_TEXT => Value::Text(self.s()),
            VAL_BYTES => Value::Bytes(self.raw()),
            _ => {
                self.w();
                self.w();
                Value::Null
            }
        }
    }
    /// `[tag, type word, nullable, payload..]`: Column 0 `slot, binding`,
    /// Param 1 `name`, Literal 2 `value`, Compare 3 `cmp, lhs, rhs`, And 4
    /// and Or 5 `lhs, rhs`, Not 6 `operand`, IsNull 7 `negated, operand`.
    fn expr(&mut self) -> TypedExpr {
        let tag = self.w();
        let ty = match self.w() {
            TYPE_WORD_NONE => None,
            t => Some(TYPES[(t as usize - 1).min(TYPES.len() - 1)]),
        };
        let nullable = self.b();
        let node = match tag {
            EXPR_COLUMN => {
                let slot = self.n();
                let binding = self.n();
                ExprNode::Column { slot, binding }
            }
            EXPR_PARAM => ExprNode::Param(self.s()),
            EXPR_LITERAL => ExprNode::Literal(self.value()),
            EXPR_COMPARE => {
                let op = CMPS[self.n().min(CMPS.len() - 1)];
                let a = self.expr();
                let b = self.expr();
                ExprNode::Compare(op, Box::new(a), Box::new(b))
            }
            EXPR_AND => {
                let a = self.expr();
                ExprNode::And(Box::new(a), Box::new(self.expr()))
            }
            EXPR_OR => {
                let a = self.expr();
                ExprNode::Or(Box::new(a), Box::new(self.expr()))
            }
            EXPR_NOT => ExprNode::Not(Box::new(self.expr())),
            _ => {
                let negated = self.b();
                ExprNode::IsNull(Box::new(self.expr()), negated)
            }
        };
        TypedExpr { node, ty, nullable }
    }
    fn plan(&mut self) -> RelPlan {
        match self.w() {
            PLAN_SCAN => {
                let table = self.s();
                let binding = self.n();
                let columns = (0..self.n()).map(|_| self.n()).collect();
                let predicates = (0..self.n()).map(|_| self.expr()).collect();
                RelPlan::Scan {
                    table,
                    binding,
                    columns,
                    predicates,
                }
            }
            PLAN_FILTER => {
                let predicate = self.expr();
                RelPlan::Filter {
                    predicate,
                    input: Box::new(self.plan()),
                }
            }
            _ => {
                let kind = JOINS[self.n().min(JOINS.len() - 1)];
                let lhs = Box::new(self.plan());
                let rhs = Box::new(self.plan());
                RelPlan::Join {
                    kind,
                    lhs,
                    rhs,
                    on: self.expr(),
                }
            }
        }
    }
}

/// The error of a failed call, or the handle of a successful one.
fn checked(q: binding::Q) -> Result<binding::Q> {
    let r = q.as_ref();
    match r.err() {
        0 => Ok(q),
        k => Err(Error::new(
            KINDS[(k as usize - 1).min(KINDS.len() - 1)],
            String::from_utf8_lossy(&r.msg().to_vec()).into_owned(),
        )),
    }
}

/// `HermeticCatalog::apply_ddl_changes` through the port.
pub(crate) fn apply_ddl(
    catalog: &mut HermeticCatalog,
    sql: &str,
    limits: Limits,
) -> Result<Vec<DdlChange>> {
    let mut e = Enc::default();
    e.catalog(catalog);
    let q = checked(binding::ddl_apply(
        &e.words,
        &e.text,
        catalog.revision,
        sql.as_bytes(),
        &limit_words(limits),
    ))?;
    let r = q.as_ref();
    let (words, pool) = (r.words().to_vec(), r.pool().to_vec());
    let mut d = Dec {
        words: &words,
        pool: &pool,
        at: 0,
    };
    let mut next = catalog.clone();
    let mut changes = Vec::new();
    for _ in 0..d.n() {
        if d.w() == DDL_CREATE {
            let name = d.s();
            let cols: Vec<ColumnDef> = (0..d.n())
                .map(|_| ColumnDef {
                    name: d.s(),
                    ty: d.ty(),
                    nullable: d.b(),
                })
                .collect();
            next.tables.insert(name.clone(), cols.clone());
            changes.push(DdlChange::Create(name, cols));
        } else {
            let name = d.s();
            next.tables.remove(&name);
            changes.push(DdlChange::Drop(name));
        }
        // The port has already rejected a revision overflow.
        next.revision = next.revision.wrapping_add(1);
    }
    *catalog = next;
    Ok(changes)
}

/// `HermeticCatalog::prepare` through the port.
pub(crate) fn prepare(
    catalog: &HermeticCatalog,
    sql: &str,
    params: &[ParamDef],
    limits: Limits,
) -> Result<PreparedQuery> {
    let mut e = Enc::sized(PREPARE_WORDS, PREPARE_TEXT);
    let (tabs, cols) = e.catalog_mirrors(catalog);
    e.w(params.len() as u64);
    for p in params {
        e.s(&p.name);
        e.w(ty_index(p.ty));
        e.w(u64::from(p.nullable));
    }
    let q = checked(binding::prepare(
        &tabs,
        &cols,
        &e.words,
        &e.text,
        sql.as_bytes(),
        &limit_words(limits),
    ))?;
    let r = q.as_ref();
    let (words, pool) = (r.words().to_vec(), r.pool().to_vec());
    let mut d = Dec {
        words: &words,
        pool: &pool,
        at: 0,
    };
    let plan = d.plan();
    let columns = (0..d.n())
        .map(|_| BoundColumn {
            alias: d.s(),
            column: d.s(),
            binding: d.n(),
            slot: d.n(),
            ty: d.ty(),
            nullable: d.b(),
        })
        .collect();
    let projection = (0..d.n()).map(|_| d.expr()).collect();
    let output = (0..d.n())
        .map(|_| ColumnDef {
            name: d.s(),
            ty: d.ty(),
            nullable: d.b(),
        })
        .collect();
    let params = (0..d.n())
        .map(|_| {
            let def = ParamDef {
                name: d.s(),
                ty: d.ty(),
                nullable: d.b(),
            };
            (def.name.clone(), def)
        })
        .collect();
    Ok(PreparedQuery {
        catalog: catalog.clone(),
        limits,
        plan,
        columns,
        projection,
        output,
        params,
    })
}

/// `RelPlan::optimize` through the port.
pub(crate) fn optimize(plan: &RelPlan) -> RelPlan {
    let mut e = Enc::sized(PLAN_WORDS, 0);
    e.plan(plan);
    let q = binding::optimize(&e.words);
    let words = q.as_ref().words().to_vec();
    Dec {
        words: &words,
        pool: &e.text,
        at: 0,
    }
    .plan()
}

/// `DataSet::set_rows` checks through the port; returns the normalized
/// table name.
pub(crate) fn set_rows(
    data: &DataSet,
    table: &str,
    rows: &[Vec<Value>],
    limits: Limits,
) -> Result<String> {
    // Input over its own budget is rejected on borrowed data before
    // anything is copied into the ABI, with the Rust build's checks in its
    // order (every path below returns an error for such input).
    let own_bytes = rows_bytes(rows);
    if rows.len() > limits.input_rows
        || own_bytes.as_ref().map_or(true, |&b| b > limits.input_bytes)
    {
        limits.validate()?;
        let table = identifier(table)?;
        bound(rows.len(), limits.input_rows, "input row limit")?;
        validate_rows(&data.catalog, &table, rows)?;
        bound(own_bytes?, limits.input_bytes, "input byte limit")?;
    }
    set_rows_encoded(data, table, rows, limits)
}

fn set_rows_encoded(
    data: &DataSet,
    table: &str,
    rows: &[Vec<Value>],
    limits: Limits,
) -> Result<String> {
    let mut e = Enc::default();
    e.words.extend(limit_words(limits));
    e.s(table);
    e.catalog(&data.catalog);
    e.rows(rows, false);
    e.w(data.tables.len() as u64);
    for (name, existing) in &data.tables {
        e.s(name);
        e.rows(existing, true);
    }
    let q = checked(binding::set_rows(&e.words, &e.text))?;
    let r = q.as_ref();
    let (words, pool) = (r.words().to_vec(), r.pool().to_vec());
    Ok(Dec {
        words: &words,
        pool: &pool,
        at: 0,
    }
    .s())
}

/// The execution input of `execute` and `vexecute`: limits, the plan, the
/// projection, the parameter declarations and bindings, the catalog and the
/// data.
fn exec_input(
    query: &PreparedQuery,
    catalog: &HermeticCatalog,
    data: &DataSet,
    params: &BTreeMap<String, Value>,
) -> Enc {
    // Room for the data, so that it is encoded without growing.
    let (mut words, mut text) = (EXEC_FIXED_WORDS, 0);
    for rows in data.tables.values() {
        for row in rows {
            words += 1 + VALUE_WORDS * row.len();
            for v in row {
                if let Value::Text(s) = v {
                    text += s.len();
                } else if let Value::Bytes(b) = v {
                    text += b.len();
                }
            }
        }
    }
    let mut e = Enc::sized(words, text + EXEC_TEXT_SLACK);
    e.words.extend(limit_words(query.limits));
    e.w(query.columns.len() as u64);
    e.plan(&query.plan);
    e.w(query.projection.len() as u64);
    for p in &query.projection {
        e.expr(p);
    }
    e.w(query.params.len() as u64);
    for def in query.params.values() {
        e.s(&def.name);
        e.w(ty_index(def.ty));
        e.w(u64::from(def.nullable));
    }
    e.w(params.len() as u64);
    for (name, v) in params {
        e.s(name);
        e.value(v);
    }
    e.catalog(catalog);
    e.data_at = e.words.len();
    e.w(data.tables.len() as u64);
    for (name, rows) in &data.tables {
        e.s(name);
        e.rows(rows, false);
    }
    e
}

/// `PreparedQuery::execute` (after the snapshot check) through the port.
pub(crate) fn execute(
    query: &PreparedQuery,
    catalog: &HermeticCatalog,
    data: &DataSet,
    params: &BTreeMap<String, Value>,
) -> Result<QueryResult> {
    let e = exec_input(query, catalog, data, params);
    let q = checked(binding::execute(&e.words, &e.text))?;
    let words = q.as_ref().words().to_vec();
    let mut d = Dec {
        words: &words,
        pool: &e.text,
        at: 0,
    };
    let work = d.n();
    let width = query.projection.len();
    let rows = (0..d.n())
        .map(|_| (0..width).map(|_| d.value()).collect())
        .collect();
    Ok(QueryResult {
        columns: query.output.clone(),
        rows,
        work,
    })
}

/// What a vectorized execution returns.
pub(crate) enum VMode<'a> {
    Rows,
    Aggregates(&'a [Aggregate]),
    Orders,
}

/// The words a vectorized execution returned, the input text its values
/// point into and its own pool (inner-chain input names), with its error.
pub(crate) struct VOut {
    pub(crate) err: Option<Error>,
    pub(crate) words: Vec<u64>,
    pub(crate) text: Vec<u8>,
    pub(crate) pool: Vec<u8>,
}

fn agg_words(a: Aggregate) -> [u64; 2] {
    match a {
        Aggregate::CountRows => [AGG_COUNT_ROWS, 0],
        Aggregate::Count(i) => [AGG_COUNT, i as u64],
        Aggregate::Sum(i) => [AGG_SUM, i as u64],
        Aggregate::Min(i) => [AGG_MIN, i as u64],
        Aggregate::Max(i) => [AGG_MAX, i as u64],
    }
}

/// The vectorized executor (vesper/src/vector.ves) through the port.
pub(crate) fn vexecute(
    query: &PreparedQuery,
    catalog: &HermeticCatalog,
    data: &DataSet,
    params: &BTreeMap<String, Value>,
    batch: usize,
    mode: VMode<'_>,
) -> VOut {
    let stale = catalog != &query.catalog || data.catalog != query.catalog;
    // A stale call fails before the input is read: only the aggregates'
    // checks precede it.
    let e = if stale {
        Enc::default()
    } else {
        exec_input(query, catalog, data, params)
    };
    let mut extra = vec![
        u64::from(stale),
        match mode {
            VMode::Rows => VMODE_ROWS,
            VMode::Aggregates(_) => VMODE_AGGREGATES,
            VMode::Orders => VMODE_ORDERS,
        },
        batch as u64,
        e.data_at as u64,
        query.columns.len() as u64,
    ];
    extra.extend(query.columns.iter().map(|c| ty_index(c.ty)));
    let aggs: &[Aggregate] = match mode {
        VMode::Aggregates(a) => a,
        _ => &[],
    };
    extra.push(aggs.len() as u64);
    for a in aggs {
        extra.extend(agg_words(*a));
    }
    extra.push(query.output.len() as u64);
    extra.extend(query.output.iter().map(|c| ty_index(c.ty)));
    let q = binding::vexecute(&e.words, &e.text, &extra);
    let (words, pool) = {
        let r = q.as_ref();
        let pool = if matches!(mode, VMode::Orders) {
            r.pool().to_vec()
        } else {
            Vec::new()
        };
        (r.words().to_vec(), pool)
    };
    let err = checked(q).err();
    VOut {
        err,
        words,
        text: e.text,
        pool,
    }
}

impl VOut {
    fn ok(self) -> Result<Self> {
        match self.err {
            Some(e) => Err(e),
            None => Ok(self),
        }
    }
    /// The result rows of a `Rows` execution.
    pub(crate) fn rows(self, query: &PreparedQuery) -> Result<QueryResult> {
        let out = self.ok()?;
        let mut d = Dec {
            words: &out.words,
            pool: &out.text,
            at: 0,
        };
        let work = d.n();
        let width = query.projection.len();
        let rows = (0..d.n())
            .map(|_| (0..width).map(|_| d.value()).collect())
            .collect();
        Ok(QueryResult {
            columns: query.output.clone(),
            rows,
            work,
        })
    }
    /// The aggregate values of an `Aggregates` execution.
    pub(crate) fn aggregates(self, n: usize) -> Result<Vec<Value>> {
        let out = self.ok()?;
        let mut d = Dec {
            words: &out.words,
            pool: &out.text,
            at: AGGREGATES_AT,
        };
        Ok((0..n).map(|_| d.value()).collect())
    }
    /// The inner-chain input orders of an `Orders` execution.
    pub(crate) fn orders(self) -> Result<Vec<Vec<String>>> {
        let out = self.ok()?;
        let mut d = Dec {
            words: &out.words,
            pool: &out.pool,
            at: 0,
        };
        Ok((0..d.n())
            .map(|_| (0..d.n()).map(|_| d.s()).collect())
            .collect())
    }
    /// The emitted rows of a `Rows` execution, also after a failure (the
    /// rows before it): `(work, rows)`, each cell a value triple.
    pub(crate) fn cells(&self) -> (usize, &[u64]) {
        let work = self.words.first().copied().unwrap_or(0) as usize;
        (work, self.words.get(CELLS_AT..).unwrap_or_default())
    }
}

/// `vector::aggregate_rows` through the port.
pub(crate) fn aggregate_rows(result: &QueryResult, aggs: &[Aggregate]) -> Result<Vec<Value>> {
    let mut e = Enc::default();
    e.w(aggs.len() as u64);
    for a in aggs {
        e.words.extend(agg_words(*a));
    }
    e.w(result.columns.len() as u64);
    for c in &result.columns {
        e.w(ty_index(c.ty));
    }
    e.rows(&result.rows, false);
    let q = checked(binding::vaggregate_rows(&e.words, &e.text))?;
    let words = q.as_ref().words().to_vec();
    let mut d = Dec {
        words: &words,
        pool: &e.text,
        at: 0,
    };
    Ok((0..aggs.len()).map(|_| d.value()).collect())
}

/// `PreparedQuery::access_plan` through the port.
pub(crate) fn access_plan(
    query: &PreparedQuery,
    data: &DataSet,
    indexes: &BTreeMap<String, (String, String)>,
    params: &BTreeMap<String, Value>,
) -> Result<AccessPlan> {
    let mut e = Enc::default();
    e.plan(&optimize(&query.plan));
    e.w(params.len() as u64);
    for (name, v) in params {
        e.s(name);
        e.value(v);
    }
    e.catalog(&query.catalog);
    e.w(data.tables.len() as u64);
    for (name, rows) in &data.tables {
        e.s(name);
        e.rows(rows, false);
    }
    e.w(indexes.len() as u64);
    for (name, (table, column)) in indexes {
        e.s(name);
        e.s(table);
        e.s(column);
    }
    let q = checked(binding::access_paths(&e.words, &e.text))?;
    let words = q.as_ref().words().to_vec();
    let mut d = Dec {
        words: &words,
        pool: &e.text,
        at: 0,
    };
    let alias = |binding: usize| {
        query
            .columns
            .iter()
            .find(|c| c.binding == binding)
            .map_or_else(String::new, |c| c.alias.clone())
    };
    let mut bindings = Vec::new();
    for b in 0..words.len() / ACCESS_PATH_WORDS {
        let kind = d.w();
        let index = d.s();
        let bound = BOUNDS[d.n().min(BOUNDS.len() - 1)];
        let outer = d.n();
        let slot = d.n();
        let path = match kind {
            PATH_SCAN => AccessPath::Scan,
            PATH_INDEX => AccessPath::Index { index, bound },
            _ => AccessPath::IndexJoin {
                index,
                outer: alias(outer),
                column: query
                    .columns
                    .get(slot)
                    .map_or_else(String::new, |c| c.column.clone()),
            },
        };
        bindings.push(BindingPath {
            alias: alias(b),
            path,
            rows: d.w(),
            cost: d.w(),
        });
    }
    Ok(AccessPlan { bindings })
}

/// Live Vesper allocations (for leak tests).
pub(crate) fn live_allocations() -> i64 {
    binding::live_allocations()
}
