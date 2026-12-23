# Quarry: SQL, page core and durable stores

`@vesper/quarry` is a bounded library for the catalog, query checking,
relational optimization, row and vectorized execution and access planning of
[manuscript §35](../../docs/manuscript/README.md), plus the page, log, pool and
tree kernels of the storage packages. It is a library, not a source `@sql`
macro, a WASI component or a compiler integration: `@sql` is a Forge-macro step
that this package does not provide.

## Packages

| Package | Contents |
| --- | --- |
| `@vesper/quarry` | SQL front end, optimizer, executors, access planner, storage kernels |
| [`@vesper/quarry-os`](../vesper-quarry-os) | System calls of the file device |
| [`@vesper/quarry-device`](../vesper-quarry-device) | File device and simulated crash device |
| [`@vesper/quarry-wal`](../vesper-quarry-wal) | Write-ahead log of the record store |
| [`@vesper/quarry-pool`](../vesper-quarry-pool) | Slotted page and buffer pool |
| [`@vesper/quarry-durable`](../vesper-quarry-durable) | Durable record store |
| [`@vesper/quarry-store`](../vesper-quarry-store) | Transactional table store |
| [`@vesper/quarry-shared-store`](../vesper-quarry-shared-store) | A table store shared by threads |
| [`@vesper/quarry-tree`](../vesper-quarry-tree) | B+Tree and page layouts of the table store |
| [`@vesper/quarry-store-log`](../vesper-quarry-store-log) | Log of the table store |
| [`@vesper/quarry-catalog`](../vesper-quarry-catalog) | Catalog and free-space map |
| [`@vesper/quarry-txn`](../vesper-quarry-txn) | Transaction table |
| [`@vesper/quarry-error`](../vesper-quarry-error) | Error type of the stores |

## SQL API

The `sql` module of `@vesper/quarry` is the typed interface over SQL text.

1. Describe the tables with `sql_catalog` and, in name order,
   `sql_catalog_table` and `sql_catalog_column`.
2. Declare and bind the parameters with `sql_params`, `sql_declare` and
   `sql_bind`. A name is bound once, without the `:`.
3. `sql_prepare` parses, checks and optimizes one statement. A failure is in the
   statement's `err` and `msg`.
4. For each table the plan reads (`sql_table_count`, `sql_table_name`), add its
   rows with `sql_data_table`, `sql_data_row`, `sql_data_value` and
   `sql_data_end`.
5. `sql_run` executes on the row executor and `sql_run_vectorized` on the
   vectorized executor. Both return `SqlRows`.

The package root exports the lower-level entry points the module is built on:
`ddl_apply` (replays `CREATE TABLE` and `DROP TABLE` on a catalog, atomically),
`prepare`, `optimize`, `execute`, `vexecute`, `vaggregate_rows`, `set_rows` and
`access_paths`. Each returns one `Q` handle of words and text ranges, described
at the head of [`src/lib.ves`](src/lib.ves).

## Grammar

Keywords and unquoted identifiers are ASCII case-insensitive. Identifiers match
`[A-Za-z_][A-Za-z0-9_]*`, have at most 128 bytes, and cannot use reserved SQL
keywords. Text literals preserve UTF-8 and use doubled single quotes (`'O''Neil'`).
Whitespace is ASCII. Comments, quoted identifiers and backslash escapes are not
part of this dialect.

```text
migration := (CREATE TABLE ident '(' column (',' column)* ')'
            | DROP TABLE ident) (';' migration)? ';'?
column    := ident scalar_type (NULL | NOT NULL)?
scalar_type := U64 | I64 | BIGINT | F64 | DOUBLE | BOOL | BOOLEAN
             | TEXT | BYTES | BLOB

query     := SELECT selection (',' selection)* FROM table
             (join_kind? JOIN table ON expr)* (WHERE expr)? ';'?
table     := ident ((AS)? ident)?
join_kind := INNER | LEFT OUTER? | RIGHT OUTER? | FULL OUTER?
selection := '*' | expr (AS ident)?
expr      := expr OR expr | expr AND expr | NOT expr
           | atom compare atom | atom IS NOT? NULL | atom
atom      := ident | ident '.' ident | ':' ident
           | signed_i64 | string | TRUE | FALSE | NULL | '(' expr ')'
compare   := '=' | '<>' | '!=' | '<' | '<=' | '>' | '>='
```

Precedence is parentheses, comparison/IS NULL, NOT, AND, OR. Comparisons do not
chain. There is no arithmetic or implicit cast: comparison operands have exactly
the same scalar type, with contextual typing only for NULL. Integer literals are
checked i64; u64, f64 and bytes values are supplied through typed parameters or
tables. A non-column projection requires `AS name`, a bare NULL projection is
rejected, and output names are unique. `*` expands the columns of the FROM
bindings in order. Parameters have explicit types and nullability; duplicate,
unknown and unused declarations are errors, and dotted parameters such as
`:grant.org_id` are unsupported. Repeated use of one table requires distinct
aliases.

Aggregates, functions, casts, DISTINCT, ORDER BY, LIMIT, OFFSET, GROUP BY,
HAVING, UNION, subqueries, IN, LIKE, CROSS and NATURAL JOIN, USING, qualified
stars, INSERT, UPDATE, DELETE, ALTER, DDL constraints, defaults and keys, and
implicit transactions are not part of the dialect. Trailing or multiple query
statements fail.

## Relational and NULL semantics

The checked plan holds typed column, parameter and literal nodes and Boolean
operators; no SQL text survives checking. Output types and conservative
nullability are inferred from the expressions, the base declarations and the
null extension of every left, right and full outer join. WHERE does not refine
output nullability.

The optimizer splits AND predicates and pushes single-side selections into
scans, including across nested inner joins. A WHERE predicate crosses a left
outer join only into its preserved left side, a right join only into its
preserved right side, and never crosses a full join. Predicates on nullable
sides stay above the join, even `IS NULL` ones. OR is not distributed and ON
predicates are not moved.

Execution keeps duplicate rows (bag semantics), null-extends unmatched rows and
evaluates three-valued Boolean logic: WHERE and ON keep only TRUE. NULL never
equals NULL in a join. Text compares in UTF-8 byte order, bytes
lexicographically, false sorts before true, and f64 compares finite IEEE values
with `+0` equal to `-0`. SQL result order is unspecified without ORDER BY; the
executors emit source order with left-major join order, then unmatched right
rows.

## Bounds and failure behavior

`SqlLimits` may be lowered but not raised past `sql_default_limits`:

| Resource | Ceiling |
| --- | ---: |
| SQL bytes per operation | 65,536 |
| Lexed tokens | 8,192 |
| Expression nodes, DDL statements, bind definitions, expanded outputs | 512 each |
| Parenthesis and NOT depth | 32 |
| Catalog tables | 64 |
| Columns per table | 128 |
| FROM bindings, including self-joins | 16 |
| Total data rows | 10,000 |
| Total data and parameter bytes | 4,194,304 |
| Logical execution work | 1,000,000 |
| Cumulative intermediate rows | 10,000 |
| Cumulative intermediate bytes | 8,388,608 |
| Output rows | 10,000 |
| Output bytes | 4,194,304 |

A value counts as 32 bytes plus its text or blob payload, and a row as 24
bytes. Work charges validation cells, expression visits, candidate-pair width
and materialization. Candidate rows that ON or scan predicates reject still use
the intermediate and work budgets. A failure returns a categorized error and no
partial result. Optimization changes work totals, so a small budget can fail one
form of a query and pass another.

## Vectorized execution

`sql_run_vectorized` runs a checked plan over batches of rows (1 to 65,536;
`DEFAULT_BATCH` is 1,024). A relation is a list of tuples of input row
positions, one per binding, so cells are read in place. Predicates run as
whole-batch loops over three-valued masks. A join with equality conjuncts in its
ON clause hashes the right side's keys and probes from the left in row order,
with the other conjuncts as a residual; without one it is a nested loop. Chains
of three or more inner joins are reordered by estimated result size and their
result is put back into written order.

Rows, their order, column definitions, errors and the `work` counter equal the
row executor's. `vexecute` also answers the aggregates `COUNT(*)`, `COUNT`,
`SUM`, `MIN` and `MAX` over a query's output columns; SQL has no aggregate
syntax. `src/vector.ves` also holds the layout kernels of 16-row tiled output
(§35.3).

## Slotted pages and buffer pool (§35.2)

A page is 16,384 bytes with a little-endian header and a CRC32C (Castagnoli)
that treats its own four bytes as zero and covers every other byte.

| Header offset | Field | Width |
| --- | --- | --- |
| 0 | page_lsn | u64 |
| 8 | page_id | u64 |
| 16 | checksum_crc32c | u32 |
| 20 | slot_count | u16 |
| 22 | free_space_offset | u16 |
| 24 | page_kind_tag | u8 |
| 25 | level | u8 |
| 26 | flags | u16 |
| 28 | right_sibling_page | u32 |

Slots start at byte 32, each `(offset: u16, length: u16)`. The directory grows
up and record payloads grow down. Records are nonempty and disjoint; holes are
reclaimed on update. A record is at most 16,348 bytes. Slot indices survive
updates, and a failed mutation leaves the page unchanged.

`@vesper/quarry-pool` holds `SlottedPage` and `BufferPool`: 1 to 256 frames,
1 to 4,096 pins, no implicit eviction, several shared pins or one exclusive pin
per frame. An exclusive pin writes a staged copy that becomes the page only when
the pin is released dirty at a larger LSN.

## Durable record store

`Db` in `@vesper/quarry-durable` stores opaque records of up to 16,347 bytes in
slotted pages over a data file and a write-ahead log.

**Devices.** A `Device` is positional read, write, set_len and sync over two
files. The file device (`quarry.data`, `quarry.wal`) holds an exclusive lock on
`quarry.lock` and syncs the directories it creates. It calls the C library on
Linux and macOS (`fsync`, `F_FULLFSYNC`) and `kernel32` on Windows
(`LockFileEx`, `FlushFileBuffers`). With `DirectMode::Prefer` or `Require`,
`open_with` also reads and writes block-aligned data through `O_DIRECT`. The
simulated device makes writes visible at once and durable after `sync`; its
crash choices keep, lose, or partly keep and tear unsynced writes. It models a
page cache and says nothing about whether a real disk honours `fsync`.

**Log.** Two 32-byte header slots (`QRYWAL01`, generation, base LSN, CRC32C),
of which the valid one with the larger generation wins, then frames
`[len u32][lsn u64][crc u32][payload]` whose CRC covers the generation. Scanning
stops at the first torn, oversize, corrupt or out-of-sequence frame, and
recovery cuts the log there. A frame that checks but does not decode is
`Corrupt`. Records are `PageImage`, `Insert`, `Update`, `Compensation`,
`Commit` and `End`.

**Protocol.**

- Steal, no-force. A dirty page is written only after the log is flushed
  through its page LSN.
- The first change of a page after a checkpoint logs its full image, which redo
  restores over a missing or torn page. A corrupt page that no image covers is
  reported, not repaired.
- `db_commit` syncs the log, and success means durable. `db_abort` undoes the
  transaction with compensation records.
- `db_open` cuts the log tail, redoes history, rolls back unfinished
  transactions and checkpoints. Recovery is itself crash-safe.
- A checkpoint is sharp: it requires no active transaction.
- Up to 64 transactions. A page changed by an active transaction is locked to
  it, and others get `Conflict` at once. There is no MVCC here.
- Each change reserves log room for its compensation, so `LogFull` is reported
  before a rollback could run out.
- An I/O, crash or corruption error poisons the handle until it is reopened.
- `db_commit` and `db_abort` consume the transaction. `db_leak` gives one up:
  it keeps its locks until the next open rolls it back.

Limits (`DbLimits`): 2 to 256 frames, up to 65,536 pages, 64 KiB to 256 MiB of
log and 1 to 64 active transactions. Deletes leave tombstones, and slots are not
reused.

## Transactional table store

[`@vesper/quarry-store`](../vesper-quarry-store) keeps SQL tables in B+Trees
over 16 KiB pages, on the same device model, with its own log.

- **DDL.** `store_execute_ddl` applies `CREATE TABLE` and `DROP TABLE`;
  `store_create_index` and `store_drop_index` manage secondary indexes. Schema
  changes require that no transaction is active.
- **Pages.** Internal pages are key and child arrays. Leaves use a PAX layout
  with versioned keys and tombstones. A free-space map records free pages.
- **Transactions.** `store_begin` takes a snapshot at the newest durable commit;
  `store_begin_with` chooses snapshot or serializable isolation. Writes are
  buffered per transaction under no-wait record locks.
- **Commit groups.** A commit applies its operations to copies of the pages,
  appends one log group and then installs the pages. `store_commit` syncs;
  `store_commit_deferred` leaves the sync to a later `store_flush`.
- **Fuzzy checkpoints.** The log has two regions, so commits continue while a
  checkpoint writes back.
- **SQL.** `store_query` and `store_query_vectorized` run a statement over a
  transaction's snapshot.

One thread uses a store value at a time. Threads share a store through
[`@vesper/quarry-shared-store`](../vesper-quarry-shared-store), which locks it
for each operation and syncs the log once for commits that wait together.

## Planner and online DDL specification

[`spec/planner-ddl.md`](spec/planner-ddl.md) specifies index selection and
online DDL. Access-path selection is `access_paths`; online DDL is not
implemented.

## Tests

The tests replay recorded calls and transcripts, and run with the other golden
packages under `aspect acceptance test-goldens`:

- [`tests/executable/quarry-sql`](../../tests/executable/quarry-sql): SQL,
  planner, executors and slotted pages.
- [`tests/executable/quarry-storage`](../../tests/executable/quarry-storage):
  device, log, pool and record store, including crash scripts.
- [`tests/executable/quarry-store`](../../tests/executable/quarry-store): the
  table store and its parts, including crash images.
- [`tests/executable/quarry-shared-store`](../../tests/executable/quarry-shared-store):
  the shared store under threads.
- [`tests/platform/quarry-device`](../../tests/platform/quarry-device): the file
  device and recovery on macOS and Windows.

`lean/QuarryWal.lean`, checked by `aspect ci check-quarry-lean-model`, proves
properties of small models only: redo by page LSN from a WAL-consistent disk
yields the full history and is idempotent, recovery ignores a torn trailing
group, undo of losers under strict record locks restores the winners' state, and
pin conservation holds for a reference pool scan. It is not a proof about the
code.
