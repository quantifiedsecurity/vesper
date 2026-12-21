//! The `query` commands of the store scripts: random statements over the
//! scripts' tables, and their run on the Rust store.
use super::{
    bound, shown, type_code, word_value, Rng, Run, CMD_QUERY, ROW_MARK, TEXT_BOUNDS, TXN_SLOT,
};
use crate::vector::VectorEngine;
use crate::{Limits, ParamDef, ScalarType, Value};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The columns of the scripts' tables.
const SCHEMAS: [(&str, &[(&str, ScalarType)]); 4] = [
    (
        "a",
        &[
            ("k", ScalarType::U64),
            ("v", ScalarType::Text),
            ("f", ScalarType::F64),
        ],
    ),
    ("b", &[("k", ScalarType::I64), ("flag", ScalarType::Bool)]),
    ("c", &[("x", ScalarType::U64), ("y", ScalarType::Text)]),
    ("d", &[("z", ScalarType::Bytes), ("w", ScalarType::F64)]),
];
/// Tables are drawn from this list, so that `a` and `b`, which always exist
/// at the start, are the common ones.
const FROM_TABLES: [usize; 7] = [0, 0, 0, 1, 1, 2, 3];
const TYPES: [ScalarType; 6] = [
    ScalarType::U64,
    ScalarType::I64,
    ScalarType::F64,
    ScalarType::Bool,
    ScalarType::Text,
    ScalarType::Bytes,
];
const COMPARISONS: [&str; 6] = ["=", "!=", "<", "<=", ">", ">="];
const JOINS: [&str; 5] = [
    "JOIN",
    "INNER JOIN",
    "LEFT JOIN",
    "RIGHT JOIN",
    "FULL OUTER JOIN",
];
/// Statements that fail to prepare.
const BROKEN: [&str; 6] = [
    "SELECT nosuch FROM a",
    "SELECT * FROM nosuchtable",
    "SELECT * FROM",
    "SELECT k FROM a WHERE",
    "SELECT k FROM a t0 JOIN a t1 ON t0.k = t1.k",
    "SELECT k FROM a WHERE k = 'abc",
];
/// Batch sizes of the vectorized executor; the last one is out of range.
const BATCHES: [usize; 8] = [1, 2, 3, 7, 64, 1024, 65536, 65537];
const ROW_EXECUTOR_PERCENT: u64 = 50;
const BAD_BATCH_PERCENT: u64 = 2;
const BROKEN_PERCENT: u64 = 5;
const SMALL_ROWS_PERCENT: u64 = 6;
const SMALL_ROWS: u64 = 12;
const SMALL_BYTES_PERCENT: u64 = 4;
const MIN_SMALL_BYTES: u64 = 100;
const SMALL_BYTES: u64 = 2000;
const TWO_TABLE_PERCENT: u64 = 30;
const THREE_TABLE_PERCENT: u64 = 10;
const STAR_PERCENT: u64 = 25;
const MAX_PROJECTIONS: u64 = 3;
const EXPRESSION_PERCENT: u64 = 10;
const ALIAS_PERCENT: u64 = 20;
const WHERE_PERCENT: u64 = 70;
const MAX_DEPTH: u32 = 2;
const COMBINE_PERCENT: u64 = 35;
const NOT_PERCENT: u64 = 10;
const NULL_TEST_PERCENT: u64 = 15;
const BOOL_ALONE_PERCENT: u64 = 30;
const PARAM_PERCENT: u64 = 55;
const COLUMN_PERCENT: u64 = 15;
const NULL_LITERAL_PERCENT: u64 = 5;
const MISMATCH_PERCENT: u64 = 3;
const NULLABLE_PARAM_PERCENT: u64 = 30;
const NULL_BIND_PERCENT: u64 = 5;
const OMIT_BIND_PERCENT: u64 = 3;
const EXTRA_BIND_PERCENT: u64 = 2;
const UPPER_PARAM_PERCENT: u64 = 3;
const UNUSED_PARAM_PERCENT: u64 = 2;
const JOIN_RESIDUAL_PERCENT: u64 = 20;
const LITERAL_RANGE: u64 = 40;
const LITERAL_OFFSET: i64 = 10;
/// Word positions of a `query` command: the batch size (0 is the row
/// executor), the input row and byte limits (0 keeps the default) and the
/// number of parameter declarations, which follow it.
const BATCH: usize = 2;
const INPUT_ROWS: usize = 3;
const INPUT_BYTES: usize = 4;
const DECLARATIONS: usize = 5;
/// A declaration is a name, a type code and a nullability flag; a binding is
/// a name and a value.
const DECLARATION_WORDS: usize = 3;
const DECLARATION_TYPE: usize = 1;
const DECLARATION_NULLABLE: usize = 2;
const BINDING_WORDS: usize = 2;
const BINDING_VALUE: usize = 1;

struct Statement<'a> {
    /// The tables in `FROM` order, each known as `t0`, `t1`, ...
    from: Vec<usize>,
    declarations: Vec<(String, ScalarType, bool)>,
    bindings: Vec<(String, Value)>,
    inserted: &'a [(&'a str, Vec<Value>)],
}

impl Statement<'_> {
    fn column(&self, rng: &mut Rng) -> (String, usize, usize) {
        let alias = rng.below(self.from.len() as u64) as usize;
        let table = self.from[alias];
        let column = rng.below(SCHEMAS[table].1.len() as u64) as usize;
        let name = SCHEMAS[table].1[column].0;
        (format!("t{alias}.{name}"), table, column)
    }

    /// A column of one of `aliases` with type `ty`.
    fn column_of(&self, rng: &mut Rng, aliases: usize, ty: ScalarType) -> Option<String> {
        let mut found = Vec::new();
        for (alias, &table) in self.from.iter().enumerate().take(aliases) {
            for (name, t) in SCHEMAS[table].1 {
                if *t == ty {
                    found.push(format!("t{alias}.{name}"));
                }
            }
        }
        if found.is_empty() {
            return None;
        }
        Some(found.swap_remove(rng.below(found.len() as u64) as usize))
    }

    fn param(&mut self, rng: &mut Rng, table: usize, column: usize) -> String {
        let n = self.declarations.len();
        let ty = SCHEMAS[table].1[column].1;
        let name = format!("p{n}");
        let declared = if rng.chance(UPPER_PARAM_PERCENT) {
            name.to_uppercase()
        } else {
            name.clone()
        };
        let nullable = rng.chance(NULLABLE_PARAM_PERCENT);
        self.declarations.push((declared, ty, nullable));
        if !rng.chance(OMIT_BIND_PERCENT) {
            let value = if rng.chance(NULL_BIND_PERCENT) {
                Value::Null
            } else {
                bound(rng, SCHEMAS[table].0, column, self.inserted)
            };
            self.bindings.push((name.clone(), value));
        }
        format!(":{name}")
    }

    fn literal(rng: &mut Rng, ty: ScalarType) -> Option<String> {
        if rng.chance(NULL_LITERAL_PERCENT) {
            return Some("NULL".into());
        }
        let ty = if rng.chance(MISMATCH_PERCENT) {
            rng.pick(&TYPES)
        } else {
            ty
        };
        match ty {
            ScalarType::I64 => Some((rng.below(LITERAL_RANGE) as i64 - LITERAL_OFFSET).to_string()),
            ScalarType::Text => Some(format!("'{}'", rng.pick(&TEXT_BOUNDS))),
            ScalarType::Bool => Some(if rng.below(2) == 0 { "TRUE" } else { "FALSE" }.into()),
            _ => None,
        }
    }

    fn atom(&mut self, rng: &mut Rng) -> String {
        let (name, table, column) = self.column(rng);
        let ty = SCHEMAS[table].1[column].1;
        if rng.chance(NULL_TEST_PERCENT) {
            let not = if rng.below(2) == 0 { "" } else { "NOT " };
            return format!("{name} IS {not}NULL");
        }
        if ty == ScalarType::Bool && rng.chance(BOOL_ALONE_PERCENT) {
            return name;
        }
        let op = rng.pick(&COMPARISONS);
        let roll = rng.below(100);
        let other = if roll < PARAM_PERCENT {
            None
        } else if roll < PARAM_PERCENT + COLUMN_PERCENT {
            self.column_of(rng, self.from.len(), ty)
        } else {
            Self::literal(rng, ty)
        };
        let other = match other {
            Some(other) => other,
            None => self.param(rng, table, column),
        };
        format!("{name} {op} {other}")
    }

    fn predicate(&mut self, rng: &mut Rng, depth: u32) -> String {
        if depth < MAX_DEPTH && rng.chance(COMBINE_PERCENT) {
            let op = if rng.below(2) == 0 { "AND" } else { "OR" };
            let lhs = self.predicate(rng, depth + 1);
            let rhs = self.predicate(rng, depth + 1);
            return format!("({lhs} {op} {rhs})");
        }
        if rng.chance(NOT_PERCENT) {
            return format!("NOT ({})", self.atom(rng));
        }
        self.atom(rng)
    }

    fn sql(&mut self, rng: &mut Rng) -> String {
        let list = if rng.chance(STAR_PERCENT) {
            "*".to_string()
        } else {
            let mut list = Vec::new();
            for i in 0..1 + rng.below(MAX_PROJECTIONS) {
                if rng.chance(EXPRESSION_PERCENT) {
                    let atom = self.atom(rng);
                    list.push(format!("{atom} AS e{i}"));
                    continue;
                }
                let (name, _, _) = self.column(rng);
                if rng.chance(ALIAS_PERCENT) {
                    list.push(format!("{name} AS n{i}"));
                } else {
                    list.push(name);
                }
            }
            list.join(", ")
        };
        let mut sql = format!("SELECT {list} FROM {} t0", SCHEMAS[self.from[0]].0);
        for alias in 1..self.from.len() {
            let table = self.from[alias];
            let column = rng.below(SCHEMAS[table].1.len() as u64) as usize;
            let (name, ty) = SCHEMAS[table].1[column];
            let on = match self.column_of(rng, alias, ty) {
                Some(earlier) => format!("{earlier} = t{alias}.{name}"),
                None => "TRUE".to_string(),
            };
            let join = rng.pick(&JOINS);
            write!(sql, " {join} {} t{alias} ON {on}", SCHEMAS[table].0).unwrap();
            if rng.chance(JOIN_RESIDUAL_PERCENT) {
                let atom = self.atom(rng);
                write!(sql, " AND {atom}").unwrap();
            }
        }
        if rng.chance(WHERE_PERCENT) {
            let predicate = self.predicate(rng, 0);
            write!(sql, " WHERE {predicate}").unwrap();
        }
        sql
    }
}

/// Appends a `query` command of transaction `slot` to the script.
pub(super) fn query_command(
    rng: &mut Rng,
    s: &mut String,
    slot: u64,
    inserted: &[(&str, Vec<Value>)],
) {
    let tables = match rng.below(100) {
        n if n < THREE_TABLE_PERCENT => 3,
        n if n < THREE_TABLE_PERCENT + TWO_TABLE_PERCENT => 2,
        _ => 1,
    };
    let mut statement = Statement {
        from: (0..tables).map(|_| rng.pick(&FROM_TABLES)).collect(),
        declarations: Vec::new(),
        bindings: Vec::new(),
        inserted,
    };
    let sql = if rng.chance(BROKEN_PERCENT) {
        rng.pick(&BROKEN).to_string()
    } else {
        statement.sql(rng)
    };
    if rng.chance(UNUSED_PARAM_PERCENT) {
        let name = "unused".to_string();
        statement.declarations.push((name, ScalarType::U64, false));
    }
    if rng.chance(EXTRA_BIND_PERCENT) {
        statement
            .bindings
            .push(("extra".to_string(), Value::U64(1)));
    }
    // A name is bound once.
    let bindings: BTreeMap<String, Value> = statement.bindings.into_iter().collect();
    let batch = if rng.chance(ROW_EXECUTOR_PERCENT) {
        0
    } else if rng.chance(BAD_BATCH_PERCENT) {
        BATCHES[BATCHES.len() - 1]
    } else {
        BATCHES[rng.below(BATCHES.len() as u64 - 1) as usize]
    };
    let rows = if rng.chance(SMALL_ROWS_PERCENT) {
        1 + rng.below(SMALL_ROWS)
    } else {
        0
    };
    let bytes = if rng.chance(SMALL_BYTES_PERCENT) {
        MIN_SMALL_BYTES + rng.below(SMALL_BYTES)
    } else {
        0
    };
    write!(
        s,
        "{CMD_QUERY} {slot} {batch} {rows} {bytes} {}",
        statement.declarations.len()
    )
    .unwrap();
    for (name, ty, nullable) in &statement.declarations {
        write!(s, " {name} {} {}", type_code(*ty), u64::from(*nullable)).unwrap();
    }
    write!(s, " {}", bindings.len()).unwrap();
    for (name, value) in &bindings {
        write!(s, " {name} {}", super::value_word(value)).unwrap();
    }
    writeln!(s, " {sql}").unwrap();
}

impl Run {
    /// A `query` command of the transaction at `at`.
    pub(super) fn query_step(&mut self, at: usize, words: &[&str]) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        debug_assert_eq!(words[TXN_SLOT], self.txns[at].0.to_string());
        let number = |i: usize| -> usize { words[i].parse().unwrap() };
        let mut next = DECLARATIONS + 1;
        let mut params = Vec::new();
        for _ in 0..number(DECLARATIONS) {
            let ty = TYPES
                .into_iter()
                .find(|t| type_code(*t) == number(next + DECLARATION_TYPE) as u64)
                .unwrap();
            params.push(ParamDef {
                name: words[next].to_string(),
                ty,
                nullable: number(next + DECLARATION_NULLABLE) != 0,
            });
            next += DECLARATION_WORDS;
        }
        let mut binds = BTreeMap::new();
        let count = number(next);
        next += 1;
        for _ in 0..count {
            binds.insert(
                words[next].to_string(),
                word_value(words[next + BINDING_VALUE]),
            );
            next += BINDING_WORDS;
        }
        let sql = words[next..].join(" ");
        let mut limits = Limits::default();
        if number(INPUT_ROWS) != 0 {
            limits.input_rows = number(INPUT_ROWS);
        }
        if number(INPUT_BYTES) != 0 {
            limits.input_bytes = number(INPUT_BYTES);
        }
        let txn = &self.txns[at].1;
        let batch = number(BATCH);
        let result = if batch == 0 {
            store.query(txn, &sql, &params, &binds, limits)
        } else {
            VectorEngine::portable()
                .with_batch(batch)
                .map_err(super::super::StoreError::from)
                .and_then(|engine| {
                    store.query_vectorized(txn, &sql, &params, &binds, limits, &engine)
                })
        };
        match result {
            Ok(result) => {
                if batch == 0 {
                    self.queried += 1;
                } else {
                    self.vectorized += 1;
                }
                self.result_rows += result.rows.len();
                if sql.contains("JOIN") {
                    self.joined_rows += result.rows.len();
                }
                write!(
                    self.transcript,
                    "ok work={} rows={}",
                    result.work,
                    result.rows.len()
                )
                .unwrap();
                for column in &result.columns {
                    write!(
                        self.transcript,
                        " {} type={} null={}",
                        column.name,
                        type_code(column.ty),
                        u64::from(column.nullable)
                    )
                    .unwrap();
                }
                for row in &result.rows {
                    self.transcript.push_str(ROW_MARK);
                    for value in row {
                        write!(self.transcript, " {}", shown(value)).unwrap();
                    }
                }
                self.transcript.push('\n');
            }
            Err(e) => self.error(&e),
        }
    }
}
