//! The Vesper store (`packages/vesper-quarry-store`) against [`Store`]:
//! open with recovery, checkpoints, flush and close over crash images.
//!
//! A seeded workload runs on the Rust store over a [`SimDevice`] that crashes
//! at a random operation (two tables with secondary indexes, interleaved
//! transactions, deferred commits, fuzzy checkpoints, vacuum, a small pool
//! and log regions). The medium after the crash (lose, keep or tear the
//! unsynced writes) is saved as two files. A script (the language of
//! `packages/vesper-quarry-store-probe`) loads the files into a fresh device,
//! opens the store, runs transactions that write and read rows, steps its
//! checkpoints, flushes and closes it. The Rust
//! store runs the script while the transcript is written, then the Vesper
//! probe runs it. The transcripts (the result of each operation, the stats,
//! the meta page and free list of the store, and a digest of both files
//! after every operation) must be equal.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one the
//! test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is set).
use super::{Store, StoreLimits, StoreRecovery, LOG_HEADER_BYTES};
use crate::device::{CrashChoice, Device, DeviceError, FileId, SimDevice};
use crate::wal::{FRAME_HEADER, FRAME_LEN};
use crate::{ScalarType, Value};
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;

mod query;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const RUNFILES_DIR_ENV: &str = "TEST_SRCDIR";
const RUNFILES_WORKSPACE_ENV: &str = "TEST_WORKSPACE";
const PROBE: &str = "packages/vesper-quarry-store-probe";
const SCENARIOS: u64 = 450;
/// Every `CLEAN_STRIDE`th scenario opens an intact medium, so that its
/// transactions reach the store.
const CLEAN_STRIDE: u64 = 3;
const SEED_STRIDE: u64 = 7919;
const WORKLOAD_STEPS: u64 = 160;
const MAX_ACTIVE: usize = 2;
const CRASH_PERCENT: u64 = 80;
const MIN_CRASH_OPS: u64 = 20;
const MAX_CRASH_OPS: u64 = 700;
const RECOVERY_CRASH_PERCENT: u64 = 20;
const MAX_RECOVERY_CRASH_OPS: u64 = 60;
const POOL_FRAMES: [u64; 3] = [4, 6, 64];
const OPEN_PAGES: [u64; 4] = [16384, 16384, 16384, 40];
const LOG_REGION_BYTES: [u64; 3] = [65536, 131072, 524288];
const MAX_STEP_PAGES: u64 = 4;
const CUT_PERCENT: u64 = 60;
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const LARGE_TEXT_LENGTHS: [usize; 5] = [0, 5, 40, 300, 1200];
const ROW_VALUE_RANGE: u64 = 1_000_000;
const FLOAT_DIVISOR: f64 = 7.0;
const CREATE_TABLES: &str = "CREATE TABLE a (k U64 NOT NULL, v TEXT NULL, f F64 NULL); \
                             CREATE TABLE b (k I64 NOT NULL, flag BOOL NULL)";
const MIN_CREATED: usize = 1;
const MIN_IMAGES: usize = 20;
const MIN_REDONE: usize = 15;
const MIN_INCOMPLETE: usize = 3;
const MIN_PREVIOUS: usize = 5;
const MIN_TAILS: usize = 5;
const MIN_ERRORS: usize = 5;
const MIN_CHECKPOINTS: usize = 20;
const MIN_COMMITS: usize = 500;
const TXN_STEPS: u64 = 220;
const MAX_LIVE_TXNS: usize = 3;
const SMALL_FANOUT: u64 = 3;
const SMALL_LEAF_VERSIONS: u64 = 4;
/// Percent of openings that keep the node limits of the default store.
const DEFAULT_NODES_PERCENT: u64 = 25;
/// Percent of inserts that give a row of the wrong width.
const BAD_ROW_PERCENT: u64 = 3;
const UNKNOWN_TABLE_PERCENT: u64 = 3;
const UNKNOWN_TABLE: &str = "nosuchtable";
const ISOLATIONS: [&str; 2] = ["si", "ssi"];
/// Row ids the scripts name; rows of the workload and of the script's own
/// inserts fall in this range.
const ROW_ID_RANGE: u64 = 24;
/// Percent of lookups that take a value the script inserted.
const KNOWN_VALUE_PERCENT: u64 = 50;
/// Percent of lookups with a bound of the wrong type.
const WRONG_TYPE_PERCENT: u64 = 3;
const INDEX_A: &str = "a_v";
const INDEX_B: &str = "b_k";
const INDEX_A_UPPER: &str = "A_V";
const UNKNOWN_INDEX: &str = "nosuchindex";
const CREATE_C: &str = "CREATE TABLE c (x U64 NOT NULL, y TEXT NULL)";
const CREATE_D: &str = "CREATE TABLE d (z BYTES NULL, w F64 NOT NULL)";
/// Script slots of the transactions of [`index_over_versions`].
const VERSION_SLOTS: [u64; 2] = [900, 901];
/// Longer than an index prefix.
const SHARED_PREFIX_LENGTH: usize = 12;
const FIRST_ROW: u64 = 1;
/// The rows of [`vacuum_after_updates`], their first value length and how much
/// shorter each updated value is than the one before.
const COMPACTED_ROWS: usize = 10;
const COMPACTED_LENGTH: usize = 60;
const COMPACTED_STEP: usize = 5;
/// Percent of index creations that first create the table or free the name.
const PREPARE_PERCENT: u64 = 60;
/// The schema changes the scripts apply: new tables, drops, duplicates of a
/// table and of an index, malformed statements and several in one.
const STATEMENTS: [&str; 17] = [
    CREATE_C,
    CREATE_D,
    "DROP TABLE a",
    "DROP TABLE b",
    "DROP TABLE c",
    "DROP TABLE d",
    "DROP TABLE nosuchtable",
    "create table E (n I64 not null); DROP TABLE e",
    "CREATE TABLE a (k U64)",
    "CREATE TABLE a_v (k U64)",
    "CREATE TABLE f (x U64, x TEXT)",
    "CREATE TABLE f (x U9)",
    "SELECT 1",
    "CREATE TABLE",
    "CREATE TABLE g (x U64); DROP TABLE g; CREATE TABLE g (y BOOL)",
    "DROP TABLE a; DROP TABLE b",
    "CREATE TABLE a (k U64 NOT NULL, v TEXT NULL, f F64 NULL); \
     CREATE TABLE b (k I64 NOT NULL, flag BOOL NULL)",
];
/// `(index, table, column)` of the indexes the scripts create; the last ones
/// fail. A `_` in a table name stands for a space.
const NEW_INDEXES: [(&str, &str, &str); 12] = [
    ("c_x", "c", "x"),
    ("c_y", "c", "y"),
    ("d_z", "d", "z"),
    ("d_w", "d", "w"),
    ("a_v", "a", "v"),
    ("b_k", "B", "k"),
    ("A_V", "a", "v"),
    ("c_x", "a", "nosuchcolumn"),
    ("d_z", "nosuchtable", "z"),
    ("b_k", "a", "v"),
    ("1bad", "a", "v"),
    ("c_y", "no_table", "y"),
];
const TABLES: [&str; 6] = ["a", "a", "a", "b", "c", "d"];
/// Percent of schema changes that first end the live transactions.
const IDLE_PERCENT: u64 = 80;
const MIN_SCHEMA_CHANGES: usize = 100;
const MIN_NEW_INDEXES: usize = 25;
const MIN_VERSIONS_VACUUMED: usize = 100;
const MIN_CHECKS: usize = 100;
const MIN_LEAVES_COMPACTED: usize = 1;
/// Vacuums that compact several leaves, which must not carry bytes from one
/// leaf into the next.
const MIN_MULTI_LEAF_VACUUMS: usize = 1;
const MIN_QUERIES: usize = 200;
const MIN_VECTOR_QUERIES: usize = 200;
const MIN_RESULT_ROWS: usize = 500;
const MIN_JOINED_ROWS: usize = 100;
/// The kinds of transaction step; those from `QUERY_STEP` up are queries.
const STEP_KINDS: u64 = 37;
const QUERY_STEP: u64 = 31;
const U64_BOUNDS: [u64; 4] = [0, 1 << 62, 1 << 63, u64::MAX];
const F64_BOUNDS: [f64; 4] = [-1.0, 0.0, 70000.0, 1e9];
const BYTES_BOUNDS: [&[u8]; 3] = [b"", b"m", b"{"];
const TEXT_BOUNDS: [&str; 4] = ["", "abc", "m", "{"];
const I64_BOUNDS: [i64; 5] = [i64::MIN, -(1 << 62), 0, 1 << 62, i64::MAX];
const DIGEST_MARK: char = '#';
const ROW_MARK: &str = " | ";
const MIN_UPDATES: usize = 100;
const MIN_DELETES: usize = 50;
const MIN_FOUND_GETS: usize = 50;
const MIN_ROWS_SCANNED: usize = 500;
const MIN_ROWS_LOOKED_UP: usize = 100;

const CMD_IMAGE: &str = "image";
const CMD_OPEN: &str = "open";
const CMD_CHECKPOINT: &str = "checkpoint";
const CMD_BEGIN: &str = "begin";
const CMD_STEP: &str = "step";
const CMD_FLUSH: &str = "flush";
const CMD_CLOSE: &str = "close";
const CMD_CRASH_AFTER: &str = "crash_after";
const CMD_TXN: &str = "txn";
const CMD_INSERT: &str = "insert";
const CMD_COMMIT: &str = "commit";
const CMD_DEFER: &str = "defer";
const CMD_ABORT: &str = "abort";
const CMD_UPDATE: &str = "update";
const CMD_DELETE: &str = "delete";
const CMD_GET: &str = "get";
const CMD_SCAN: &str = "scan";
const CMD_LOOKUP: &str = "lookup";
const CMD_RANGE: &str = "range";
const CMD_DDL: &str = "ddl";
const CMD_INDEX: &str = "index";
const CMD_UNINDEX: &str = "unindex";
const CMD_VACUUM: &str = "vacuum";
const CMD_CHECK: &str = "check";
const CMD_QUERY: &str = "query";
const WORD_NONE: &str = "-";
// Word positions of the script commands, counted from the command word at 0.
const IMAGE_DATA: usize = 1;
const IMAGE_WAL: usize = 2;
const OPEN_POOL: usize = 1;
const OPEN_PAGES_WORD: usize = 2;
const OPEN_LOG_BYTES: usize = 3;
const OPEN_FANOUT: usize = 4;
const OPEN_LEAF_VERSIONS: usize = 5;
const ARG_VALUE: usize = 1;
const TXN_SLOT: usize = 1;
const TXN_ISOLATION: usize = 2;
const INSERT_TABLE: usize = 2;
const INSERT_VALUES: usize = 3;
const ROW_ID: usize = 3;
const UPDATE_VALUES: usize = 4;
const INDEX_NAME: usize = 2;
const LOOKUP_VALUE: usize = 3;
const RANGE_LOW: usize = 3;
const RANGE_HIGH: usize = 4;
const DDL_SQL: usize = 1;
const NEW_INDEX: usize = 1;
const NEW_INDEX_TABLE: usize = 2;
const NEW_INDEX_COLUMN: usize = 3;
const ISOLATION_SSI: &str = "ssi";
const VALUE_SPLIT: char = ':';
/// Value words are `TAG:PAYLOAD`; a null is `NULL_WORD`.
const NULL_WORD: &str = "n";
const U64_TAG: &str = "u";
const I64_TAG: &str = "i";
const F64_TAG: &str = "f";
const BOOL_TAG: &str = "b";
const TEXT_TAG: &str = "t";
const BYTES_TAG: &str = "x";
const HEX_DIGITS_PER_BYTE: usize = 2;
const HEX_RADIX: u32 = 16;

/// SplitMix64 increment, multipliers and shifts.
const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_MUL_A: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_MUL_B: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX_SHIFT_A: u32 = 30;
const SPLITMIX_SHIFT_B: u32 = 27;
const SPLITMIX_SHIFT_C: u32 = 31;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SPLITMIX_GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> SPLITMIX_SHIFT_A)).wrapping_mul(SPLITMIX_MUL_A);
        z = (z ^ (z >> SPLITMIX_SHIFT_B)).wrapping_mul(SPLITMIX_MUL_B);
        z ^ (z >> SPLITMIX_SHIFT_C)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.below(100) < percent
    }
    fn pick<T: Copy>(&mut self, items: &[T]) -> T {
        items[self.below(items.len() as u64) as usize]
    }
}

fn compiler() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os(COMPILER_ENV).filter(|path| !path.is_empty()) {
        return Ok(PathBuf::from(path));
    }
    let name = format!("vesper{}", std::env::consts::EXE_SUFFIX);
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|dir| dir.join(&name))
                .find(|candidate| candidate.is_file())
        })
        .ok_or_else(|| format!("no `vesper` on PATH and {COMPILER_ENV} is unset"))
}

fn package() -> PathBuf {
    let mut bases = vec![
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
        PathBuf::from("../.."),
    ];
    // Under Bazel the data files sit in the runfiles tree.
    if let (Some(dir), Some(workspace)) = (
        std::env::var_os(RUNFILES_DIR_ENV),
        std::env::var_os(RUNFILES_WORKSPACE_ENV),
    ) {
        bases.push(Path::new(&dir).join(workspace));
    }
    for base in bases {
        let dir = base.join(PROBE);
        if dir.is_dir() {
            return std::fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {PROBE} beside the test")
}

// ---- a device two owners can hold ----------------------------------------

/// The simulated device, shared so that a failed open leaves it readable.
#[derive(Clone)]
struct Shared(Rc<RefCell<SimDevice>>);

impl Device for Shared {
    fn len(&mut self, file: FileId) -> Result<u64, DeviceError> {
        self.0.borrow_mut().len(file)
    }
    fn read_at(&mut self, file: FileId, offset: u64, buf: &mut [u8]) -> Result<(), DeviceError> {
        self.0.borrow_mut().read_at(file, offset, buf)
    }
    fn write_at(&mut self, file: FileId, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        self.0.borrow_mut().write_at(file, offset, data)
    }
    fn set_len(&mut self, file: FileId, len: u64) -> Result<(), DeviceError> {
        self.0.borrow_mut().set_len(file, len)
    }
    fn sync(&mut self, file: FileId) -> Result<(), DeviceError> {
        self.0.borrow_mut().sync(file)
    }
}

/// The bytes of `file` as a reader sees them (the device may be crashed).
fn visible_bytes(dev: &mut SimDevice, file: FileId) -> Vec<u8> {
    let probe = dev.crash(CrashChoice::KeepUnsynced);
    let mut probe = probe;
    let len = probe.len(file).unwrap() as usize;
    let mut bytes = vec![0u8; len];
    if len > 0 {
        probe.read_at(file, 0, &mut bytes).unwrap();
    }
    bytes
}

// ---- the workload that makes the images ----------------------------------

fn workload_limits(rng: &mut Rng) -> StoreLimits {
    StoreLimits {
        pool_frames: 6,
        log_region_bytes: rng.pick(&LOG_REGION_BYTES),
        btree_fanout: 3,
        leaf_max_versions: 4,
        checkpoint_step_pages: 2,
        max_group_pages: 256,
        ..StoreLimits::default()
    }
}

fn random_row(rng: &mut Rng, table: &str) -> Vec<Value> {
    if table == "a" {
        let len = rng.pick(&LARGE_TEXT_LENGTHS);
        let text: String = (0..len)
            .map(|i| (b'a' + ((i as u64 + rng.0) % 26) as u8) as char)
            .collect();
        vec![
            Value::U64(rng.next()),
            if rng.below(4) == 0 {
                Value::Null
            } else {
                Value::Text(text)
            },
            if rng.below(3) == 0 {
                Value::Null
            } else {
                Value::F64((rng.below(ROW_VALUE_RANGE) as f64) / FLOAT_DIVISOR)
            },
        ]
    } else if table == "c" {
        vec![
            Value::U64(rng.next()),
            if rng.below(4) == 0 {
                Value::Null
            } else {
                Value::Text(rng.pick(&TEXT_BOUNDS).repeat(1 + rng.below(8) as usize))
            },
        ]
    } else if table == "d" {
        vec![
            if rng.below(4) == 0 {
                Value::Null
            } else {
                Value::Bytes(rng.pick(&BYTES_BOUNDS).repeat(1 + rng.below(8) as usize))
            },
            Value::F64((rng.below(ROW_VALUE_RANGE) as f64) / FLOAT_DIVISOR),
        ]
    } else {
        vec![
            Value::I64(rng.next() as i64),
            if rng.below(3) == 0 {
                Value::Null
            } else {
                Value::Bool(rng.below(2) == 1)
            },
        ]
    }
}

struct Open {
    txn: super::Txn,
    rows: Vec<(String, u64)>,
}

/// Runs the workload on `dev` until it ends or the device crashes.
fn workload(dev: &mut SimDevice, seed: u64) {
    let mut rng = Rng(seed);
    let limits = workload_limits(&mut rng);
    let Ok((mut s, _)) = Store::open(&mut *dev, limits) else {
        return;
    };
    if s.execute_ddl(CREATE_TABLES).is_err()
        || s.create_index("a_v", "a", "v").is_err()
        || s.create_index("b_k", "b", "k").is_err()
    {
        return;
    }
    let mut active: Vec<Open> = Vec::new();
    for _ in 0..WORKLOAD_STEPS {
        let r: Result<(), super::StoreError> = (|| {
            match rng.below(100) {
                0..=14 if active.len() < MAX_ACTIVE => {
                    let txn = s.begin()?;
                    active.push(Open {
                        txn,
                        rows: Vec::new(),
                    });
                }
                0..=49 if !active.is_empty() => {
                    let i = rng.below(active.len() as u64) as usize;
                    let table = if rng.below(3) == 0 { "b" } else { "a" };
                    let a = &mut active[i];
                    let known: Vec<u64> = a
                        .rows
                        .iter()
                        .filter(|(t, _)| t == table)
                        .map(|(_, r)| *r)
                        .collect();
                    let op = rng.below(10);
                    if op < 5 || known.is_empty() {
                        let row = random_row(&mut rng, table);
                        let id = s.insert(&mut a.txn, table, &row)?;
                        a.rows.push((table.to_string(), id));
                    } else {
                        let id = known[rng.below(known.len() as u64) as usize];
                        let result = if op < 8 {
                            let row = random_row(&mut rng, table);
                            s.update(&mut a.txn, table, id, &row)
                        } else {
                            s.delete(&mut a.txn, table, id)
                        };
                        match result {
                            Ok(()) => {}
                            Err(e) if e.kind == super::StoreErrorKind::Conflict => {}
                            Err(e) if e.kind == super::StoreErrorKind::NotFound => {}
                            Err(e) => return Err(e),
                        }
                    }
                }
                50..=69 if !active.is_empty() => {
                    let a = active.remove(rng.below(active.len() as u64) as usize);
                    if rng.below(3) == 0 {
                        s.commit_deferred(a.txn)?;
                    } else {
                        s.commit(a.txn)?;
                    }
                }
                70..=74 if !active.is_empty() => {
                    let a = active.remove(0);
                    s.abort(a.txn)?;
                }
                75..=79 => {
                    s.flush()?;
                }
                80..=86 => {
                    if s.stats().checkpoint_running {
                        s.checkpoint_step(1 + rng.below(3) as usize)?;
                    } else {
                        s.checkpoint_begin()?;
                    }
                }
                87..=89 => {
                    s.vacuum()?;
                }
                _ => {}
            }
            Ok(())
        })();
        if r.is_err() {
            break;
        }
    }
    for a in active {
        std::mem::forget(a.txn);
    }
}

/// Offsets just after each frame of the log regions that parse (the frames
/// of both regions, from the headers' lengths alone).
fn frame_boundaries(wal: &[u8], region_bytes: u64) -> Vec<usize> {
    let mut out = Vec::new();
    for region in 0..2usize {
        let start = LOG_HEADER_BYTES as usize + region * region_bytes as usize;
        let end = (start + region_bytes as usize).min(wal.len());
        let mut at = start;
        while at + FRAME_HEADER <= end {
            let len = u32::from_le_bytes(wal[at..at + FRAME_HEADER][FRAME_LEN].try_into().unwrap())
                as usize;
            if len == 0 || at + FRAME_HEADER + len > end {
                break;
            }
            at += FRAME_HEADER + len;
            out.push(at);
        }
    }
    out
}

/// The two files of a medium after a crash at a random operation.
fn medium_of(seed: u64, clean: bool) -> (Vec<u8>, Vec<u8>) {
    let mut rng = Rng(seed ^ 0x5851_F42D_4C95_7F2D);
    let mut dev = SimDevice::new();
    if !clean && rng.chance(CRASH_PERCENT) {
        dev.crash_after(MIN_CRASH_OPS + rng.below(MAX_CRASH_OPS - MIN_CRASH_OPS));
    }
    workload(&mut dev, seed);
    let choice = match if clean { 1 } else { rng.below(3) } {
        0 => CrashChoice::LoseUnsynced,
        1 => CrashChoice::KeepUnsynced,
        _ => CrashChoice::Subset { seed: rng.next() },
    };
    let mut medium = dev.crash(choice);
    let data = visible_bytes(&mut medium, FileId::Data);
    let mut wal = visible_bytes(&mut medium, FileId::Wal);
    // The log ends at a frame boundary: complete groups, then frames of a
    // group without its commit.
    if !clean && rng.chance(CUT_PERCENT) {
        let region_bytes = workload_limits(&mut Rng(seed)).log_region_bytes;
        let cuts = frame_boundaries(&wal, region_bytes);
        if !cuts.is_empty() {
            wal.truncate(cuts[rng.below(cuts.len() as u64) as usize]);
        }
    }
    (data, wal)
}

// ---- the script ------------------------------------------------------------

fn script_of(seed: u64, data: &Path, wal: &Path, clean: bool) -> String {
    let mut rng = Rng(seed ^ 0x1405_7B7E_F767_814F);
    let mut s = String::new();
    // Some media lose a file: no data file recovers from the log, no log is
    // refused beside data, and neither is a new store.
    let (data, wal) = match if clean { 99 } else { rng.below(100) } {
        0..=5 => (WORD_NONE.to_string(), WORD_NONE.to_string()),
        6..=10 => (WORD_NONE.to_string(), wal.display().to_string()),
        11..=15 => (data.display().to_string(), WORD_NONE.to_string()),
        _ => (data.display().to_string(), wal.display().to_string()),
    };
    writeln!(s, "{CMD_IMAGE} {data} {wal}").unwrap();
    if !clean && rng.chance(RECOVERY_CRASH_PERCENT) {
        writeln!(
            s,
            "{CMD_CRASH_AFTER} {}",
            1 + rng.below(MAX_RECOVERY_CRASH_OPS)
        )
        .unwrap();
    }
    let (fanout, leaf) = if rng.chance(DEFAULT_NODES_PERCENT) {
        (0, 0)
    } else {
        (SMALL_FANOUT, SMALL_LEAF_VERSIONS)
    };
    writeln!(
        s,
        "{CMD_OPEN} {} {} {} {fanout} {leaf}",
        rng.pick(&POOL_FRAMES),
        rng.pick(&OPEN_PAGES),
        rng.pick(&LOG_REGION_BYTES)
    )
    .unwrap();
    transactions(&mut rng, &mut s);
    if rng.chance(70) {
        writeln!(s, "{CMD_CLOSE}").unwrap();
    }
    s
}

/// A table name, sometimes an unknown one.
fn named<'a>(rng: &mut Rng, table: &'a str) -> &'a str {
    if rng.chance(UNKNOWN_TABLE_PERCENT) {
        UNKNOWN_TABLE
    } else {
        table
    }
}

/// A row of `table`, sometimes of the wrong width.
fn script_row(rng: &mut Rng, table: &str) -> Vec<Value> {
    let mut row = random_row(rng, table);
    if rng.chance(BAD_ROW_PERCENT) {
        row.pop();
    } else if rng.chance(BAD_ROW_PERCENT) && !row.is_empty() {
        // A value of another type, or a null where none is allowed.
        let at = rng.below(row.len() as u64) as usize;
        row[at] = if rng.below(2) == 0 {
            Value::Null
        } else {
            Value::U64(rng.next())
        };
    }
    row
}

fn push_words(s: &mut String, values: &[Value]) {
    for value in values {
        write!(s, " {}", value_word(value)).unwrap();
    }
    s.push('\n');
}

/// The indexes of `table`, as `(name, column)`.
fn indexes_of(table: &str) -> &'static [(&'static str, usize)] {
    match table {
        "a" => &[
            (INDEX_A, 1),
            (INDEX_A, 1),
            (INDEX_A_UPPER, 1),
            (UNKNOWN_INDEX, 1),
        ],
        "b" => &[(INDEX_B, 0)],
        "c" => &[("c_x", 0), ("c_y", 1)],
        _ => &[("d_z", 0), ("d_w", 1)],
    }
}

/// A bound for a lookup in the index on `column` of `table`: a value the
/// script inserted, or one that splits the range of the column.
fn bound(rng: &mut Rng, table: &str, column: usize, inserted: &[(&str, Vec<Value>)]) -> Value {
    if rng.chance(WRONG_TYPE_PERCENT) {
        return if rng.below(2) == 0 {
            Value::Null
        } else {
            Value::U64(rng.next())
        };
    }
    let known: Vec<&Value> = inserted
        .iter()
        .filter(|(t, _)| *t == table)
        .filter_map(|(_, row)| row.get(column))
        .collect();
    if !known.is_empty() && rng.chance(KNOWN_VALUE_PERCENT) {
        return known[rng.below(known.len() as u64) as usize].clone();
    }
    match (table, column) {
        ("a", _) | ("c", 1) => Value::Text(rng.pick(&TEXT_BOUNDS).to_string()),
        ("b", _) => Value::I64(rng.pick(&I64_BOUNDS)),
        ("c", _) => Value::U64(rng.pick(&U64_BOUNDS)),
        ("d", 0) => Value::Bytes(rng.pick(&BYTES_BOUNDS).to_vec()),
        _ => Value::F64(rng.pick(&F64_BOUNDS)),
    }
}

/// A schema change, mostly with no transaction active.
fn schema_change(rng: &mut Rng, s: &mut String, live: &mut Vec<u64>) {
    if rng.chance(IDLE_PERCENT) {
        for slot in live.drain(..) {
            writeln!(s, "{CMD_ABORT} {slot}").unwrap();
        }
    }
    match rng.below(10) {
        9 => vacuum_after_updates(s),
        8 => index_over_versions(s),
        0..=2 => writeln!(s, "{CMD_DDL} {}", rng.pick(&STATEMENTS)).unwrap(),
        3..=6 => {
            let (name, table, column) = rng.pick(&NEW_INDEXES);
            // An index needs its table, and a free name.
            if rng.chance(PREPARE_PERCENT) {
                match table {
                    "c" => writeln!(s, "{CMD_DDL} {CREATE_C}").unwrap(),
                    "d" => writeln!(s, "{CMD_DDL} {CREATE_D}").unwrap(),
                    _ => writeln!(s, "{CMD_UNINDEX} {name}").unwrap(),
                }
            }
            writeln!(s, "{CMD_INDEX} {name} {table} {column}").unwrap();
        }
        _ => {
            let (name, _, _) = rng.pick(&NEW_INDEXES);
            writeln!(s, "{CMD_UNINDEX} {name}").unwrap();
        }
    }
}

/// An index built while a row keeps two versions whose values share their
/// index prefix: the first value met must be the stored one. A transaction
/// holds the older version while the row is replaced.
fn index_over_versions(s: &mut String) {
    let row = |length: usize| {
        let text = "a".repeat(length);
        format!(
            "{} {}",
            value_word(&Value::U64(length as u64)),
            value_word(&Value::Text(text))
        )
    };
    let [writer, holder] = VERSION_SLOTS;
    writeln!(s, "{CMD_DDL} DROP TABLE c").unwrap();
    writeln!(s, "{CMD_DDL} {CREATE_C}").unwrap();
    writeln!(s, "{CMD_TXN} {writer} {}", ISOLATIONS[0]).unwrap();
    writeln!(s, "{CMD_INSERT} {writer} c {}", row(SHARED_PREFIX_LENGTH)).unwrap();
    writeln!(s, "{CMD_COMMIT} {writer}").unwrap();
    writeln!(s, "{CMD_TXN} {holder} {}", ISOLATIONS[0]).unwrap();
    writeln!(s, "{CMD_TXN} {writer} {}", ISOLATIONS[0]).unwrap();
    writeln!(
        s,
        "{CMD_UPDATE} {writer} c {FIRST_ROW} {}",
        row(SHARED_PREFIX_LENGTH + 1)
    )
    .unwrap();
    writeln!(s, "{CMD_COMMIT} {writer}").unwrap();
    writeln!(s, "{CMD_ABORT} {holder}").unwrap();
    writeln!(s, "{CMD_INDEX} c_y c y").unwrap();
}

/// A vacuum that compacts several leaves, each keeping fewer value bytes than
/// the one before it, so that bytes carried from one into the next show.
fn vacuum_after_updates(s: &mut String) {
    let row = |length: usize| {
        format!(
            "{} {}",
            value_word(&Value::U64(length as u64)),
            value_word(&Value::Text("v".repeat(length)))
        )
    };
    let [writer, _] = VERSION_SLOTS;
    writeln!(s, "{CMD_DDL} DROP TABLE c").unwrap();
    writeln!(s, "{CMD_DDL} {CREATE_C}").unwrap();
    writeln!(s, "{CMD_TXN} {writer} {}", ISOLATIONS[0]).unwrap();
    for _ in 0..COMPACTED_ROWS {
        writeln!(s, "{CMD_INSERT} {writer} c {}", row(COMPACTED_LENGTH)).unwrap();
    }
    writeln!(s, "{CMD_COMMIT} {writer}").unwrap();
    writeln!(s, "{CMD_TXN} {writer} {}", ISOLATIONS[0]).unwrap();
    for i in 0..COMPACTED_ROWS {
        writeln!(
            s,
            "{CMD_UPDATE} {writer} c {} {}",
            FIRST_ROW + i as u64,
            row(COMPACTED_LENGTH - i * COMPACTED_STEP)
        )
        .unwrap();
    }
    writeln!(s, "{CMD_COMMIT} {writer}").unwrap();
    writeln!(s, "{CMD_VACUUM}").unwrap();
}

/// Interleaved transactions, checkpoints and flushes.
fn transactions(rng: &mut Rng, s: &mut String) {
    let mut live: Vec<u64> = Vec::new();
    let mut next = 0u64;
    let mut inserted: Vec<(&str, Vec<Value>)> = Vec::new();
    for _ in 0..rng.below(TXN_STEPS + 1) {
        let step = rng.below(STEP_KINDS);
        let slot = if live.is_empty() {
            None
        } else {
            Some(live[rng.below(live.len() as u64) as usize])
        };
        let table: &str = rng.pick(&TABLES);
        match (step, slot) {
            (0 | 1, _) if live.len() < MAX_LIVE_TXNS => {
                writeln!(s, "{CMD_TXN} {next} {}", rng.pick(&ISOLATIONS)).unwrap();
                live.push(next);
                next += 1;
            }
            (2..=7, Some(slot)) => {
                let row = script_row(rng, table);
                let name = named(rng, table);
                inserted.push((table, row.clone()));
                write!(s, "{CMD_INSERT} {slot} {name}").unwrap();
                push_words(s, &row);
            }
            (8..=10, Some(slot)) => {
                live.retain(|x| *x != slot);
                let command = [CMD_COMMIT, CMD_DEFER, CMD_ABORT][rng.below(3) as usize];
                writeln!(s, "{command} {slot}").unwrap();
            }
            (11, _) => writeln!(s, "{CMD_CHECKPOINT}").unwrap(),
            (12, _) => writeln!(s, "{CMD_BEGIN}").unwrap(),
            (13, _) => writeln!(s, "{CMD_STEP} {}", 1 + rng.below(MAX_STEP_PAGES)).unwrap(),
            (14, _) => writeln!(s, "{CMD_FLUSH}").unwrap(),
            (15..=17, Some(slot)) => {
                let row = script_row(rng, table);
                let name = named(rng, table);
                let id = rng.below(ROW_ID_RANGE);
                write!(s, "{CMD_UPDATE} {slot} {name} {id}").unwrap();
                push_words(s, &row);
            }
            (18 | 19, Some(slot)) => {
                let name = named(rng, table);
                let id = rng.below(ROW_ID_RANGE);
                writeln!(s, "{CMD_DELETE} {slot} {name} {id}").unwrap();
            }
            (20..=22, Some(slot)) => {
                let name = named(rng, table);
                let id = rng.below(ROW_ID_RANGE);
                writeln!(s, "{CMD_GET} {slot} {name} {id}").unwrap();
            }
            (23, Some(slot)) => {
                let name = named(rng, table);
                writeln!(s, "{CMD_SCAN} {slot} {name}").unwrap();
            }
            (24 | 25, Some(slot)) => {
                let (name, column) = rng.pick(indexes_of(table));
                let value = bound(rng, table, column, &inserted);
                write!(s, "{CMD_LOOKUP} {slot} {name}").unwrap();
                push_words(s, &[value]);
            }
            (26 | 27, Some(slot)) => {
                let (name, column) = rng.pick(indexes_of(table));
                let low = bound(rng, table, column, &inserted);
                let high = bound(rng, table, column, &inserted);
                write!(s, "{CMD_RANGE} {slot} {name}").unwrap();
                push_words(s, &[low, high]);
            }
            (28, _) => schema_change(rng, s, &mut live),
            (29, _) => writeln!(s, "{CMD_VACUUM}").unwrap(),
            (30, _) => writeln!(s, "{CMD_CHECK}").unwrap(),
            (QUERY_STEP.., Some(slot)) => query::query_command(rng, s, slot, &inserted),
            _ => {}
        }
    }
}

/// A value as the transcript prints it.
fn shown(v: &Value) -> String {
    let digest =
        |tag: &str, b: &[u8]| format!("{tag}{DIGEST_MARK}{}{VALUE_SPLIT}{}", b.len(), fnv(b));
    match v {
        Value::Text(t) => digest(TEXT_TAG, t.as_bytes()),
        Value::Bytes(b) => digest(BYTES_TAG, b),
        other => value_word(other),
    }
}

fn shown_row(values: &[Value]) -> String {
    values.iter().map(|v| format!(" {}", shown(v))).collect()
}

fn shown_rows(rows: &[(u64, Vec<Value>)]) -> String {
    let body: String = rows
        .iter()
        .map(|(id, row)| format!("{ROW_MARK}{id}{}", shown_row(row)))
        .collect();
    format!("ok rows={}{body}", rows.len())
}

/// The script word for a value: a tag letter and the payload.
fn value_word(v: &Value) -> String {
    let hex = |bytes: &[u8]| bytes.iter().map(|b| format!("{b:02x}")).collect::<String>();
    let word = |tag: &str, payload: String| format!("{tag}{VALUE_SPLIT}{payload}");
    match v {
        Value::Null => NULL_WORD.to_string(),
        Value::U64(x) => word(U64_TAG, x.to_string()),
        Value::I64(x) => word(I64_TAG, (*x as u64).to_string()),
        Value::F64(x) => word(F64_TAG, x.to_bits().to_string()),
        Value::Bool(x) => word(BOOL_TAG, u64::from(*x).to_string()),
        Value::Text(t) => word(TEXT_TAG, hex(t.as_bytes())),
        Value::Bytes(b) => word(BYTES_TAG, hex(b)),
    }
}

/// The value a script word names.
fn word_value(word: &str) -> Value {
    let Some((tag, payload)) = word.split_once(VALUE_SPLIT) else {
        return Value::Null;
    };
    let number = payload.parse::<u64>().unwrap_or(0);
    let bytes = || {
        payload
            .as_bytes()
            .chunks(HEX_DIGITS_PER_BYTE)
            .map(|p| u8::from_str_radix(std::str::from_utf8(p).unwrap(), HEX_RADIX).unwrap())
            .collect::<Vec<u8>>()
    };
    match tag {
        U64_TAG => Value::U64(number),
        I64_TAG => Value::I64(number as i64),
        F64_TAG => Value::F64(f64::from_bits(number)),
        BOOL_TAG => Value::Bool(number == 1),
        TEXT_TAG => Value::Text(String::from_utf8(bytes()).unwrap()),
        _ => Value::Bytes(bytes()),
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

/// Scalar-type codes of the transcript's `m{...}` line: the codes the Vesper
/// catalog (`meta_column_type`) reports for a column.
const SCALAR_CODE_U64: u64 = 0;
const SCALAR_CODE_I64: u64 = 1;
const SCALAR_CODE_F64: u64 = 2;
const SCALAR_CODE_BOOL: u64 = 3;
const SCALAR_CODE_TEXT: u64 = 4;
const SCALAR_CODE_BYTES: u64 = 5;

fn type_code(t: ScalarType) -> u64 {
    match t {
        ScalarType::U64 => SCALAR_CODE_U64,
        ScalarType::I64 => SCALAR_CODE_I64,
        ScalarType::F64 => SCALAR_CODE_F64,
        ScalarType::Bool => SCALAR_CODE_BOOL,
        ScalarType::Text => SCALAR_CODE_TEXT,
        ScalarType::Bytes => SCALAR_CODE_BYTES,
    }
}

/// What the script has done so far, and what the transcript counts.
struct Run {
    dev: Shared,
    store: Option<Store<Shared>>,
    transcript: String,
    recoveries: Vec<StoreRecovery>,
    txns: Vec<(u64, super::Txn)>,
    errors: usize,
    checkpoints: usize,
    commits: usize,
    updates: usize,
    deletes: usize,
    found_gets: usize,
    scanned: usize,
    looked_up: usize,
    schema_changes: usize,
    new_indexes: usize,
    vacuumed: usize,
    checks: usize,
    compacted: usize,
    multi_compacted: usize,
    queried: usize,
    vectorized: usize,
    result_rows: usize,
    joined_rows: usize,
}

impl Run {
    fn new() -> Self {
        Self {
            dev: Shared(Rc::new(RefCell::new(SimDevice::new()))),
            store: None,
            transcript: String::new(),
            recoveries: Vec::new(),
            txns: Vec::new(),
            errors: 0,
            checkpoints: 0,
            commits: 0,
            updates: 0,
            deletes: 0,
            found_gets: 0,
            scanned: 0,
            looked_up: 0,
            schema_changes: 0,
            new_indexes: 0,
            vacuumed: 0,
            checks: 0,
            compacted: 0,
            multi_compacted: 0,
            queried: 0,
            vectorized: 0,
            result_rows: 0,
            joined_rows: 0,
        }
    }

    fn file(&self, file: FileId) -> Vec<u8> {
        visible_bytes(&mut self.dev.0.borrow_mut(), file)
    }

    fn error(&mut self, e: &super::StoreError) {
        self.errors += 1;
        writeln!(self.transcript, "err {:?}: {}", e.kind, e.message).unwrap();
    }

    fn files(&mut self) {
        for (name, file) in [("data", FileId::Data), ("wal", FileId::Wal)] {
            let bytes = self.file(file);
            write!(self.transcript, " {name}={}:{}", bytes.len(), fnv(&bytes)).unwrap();
        }
        self.transcript.push('\n');
    }

    fn state(&mut self) {
        self.transcript.push_str("  ");
        let Some(store) = self.store.as_ref() else {
            self.transcript.push_str("not open");
            self.files();
            return;
        };
        let s = store.stats();
        let view = store.view();
        let w = store.writer();
        let m = &view.meta;
        let t = &mut self.transcript;
        write!(
            t,
            " pages={} free={} resident={} dirty={} used={} region={} flushes={} next_lsn={} durable={} evictions={} writes={} active={} locks={} last_ts={} visible={} pending={} groups={} ckpt={} begun={} done={} retained={} poisoned={}",
            s.pages,
            s.free_pages,
            s.resident,
            s.dirty,
            s.log_region_used,
            s.log_region_bytes,
            s.log_flushes,
            s.next_lsn,
            s.durable_lsn,
            s.evictions,
            s.page_writes,
            s.active_txns,
            s.locks,
            s.last_ts,
            s.visible_ts,
            s.pending_commits,
            s.groups,
            u64::from(s.checkpoint_running),
            s.checkpoints_begun,
            s.checkpoints_done,
            s.ssi_retained,
            u64::from(store.poisoned()),
        )
        .unwrap();
        write!(
            t,
            " m{{ ts={} pages={} rev={} next={}",
            m.last_ts, m.page_count, m.catalog_revision, m.next_table_id
        )
        .unwrap();
        for (name, table) in &m.tables {
            write!(
                t,
                " T:{name},{},{},{}",
                table.id, table.root, table.next_rowid
            )
            .unwrap();
            for c in &table.columns {
                write!(
                    t,
                    ";{}:{}:{}",
                    c.name,
                    type_code(c.ty),
                    u64::from(c.nullable)
                )
                .unwrap();
            }
        }
        for (name, index) in &m.indexes {
            write!(
                t,
                " I:{name},{},{},{},{}",
                index.table, index.id, index.column, index.root
            )
            .unwrap();
        }
        t.push_str(" }");
        t.push_str(" free[");
        for page in &w.free {
            write!(t, " {page}").unwrap();
        }
        t.push_str(" ]");
        drop(w);
        self.files();
    }

    fn report(&mut self, r: &StoreRecovery) {
        let tail = r.tail.map_or("none".to_string(), |t| format!("{t:?}"));
        writeln!(
            self.transcript,
            " created={} records={} groups={} incomplete={} previous={} tail={tail} images={} redone={} skipped={} last_ts={}",
            u64::from(r.created),
            r.records,
            r.groups,
            r.incomplete,
            u64::from(r.previous_region),
            r.images_restored,
            r.redone,
            r.skipped,
            r.last_ts,
        )
        .unwrap();
    }

    fn load(&mut self, file: FileId, path: &str) {
        if path == WORD_NONE {
            return;
        }
        match std::fs::read(path) {
            Ok(bytes) => {
                let mut dev = self.dev.clone();
                if !bytes.is_empty() {
                    let _ = dev.write_at(file, 0, &bytes);
                }
                let _ = dev.sync(file);
            }
            Err(_) => self.transcript.push_str("unreadable "),
        }
    }

    fn step(&mut self, words: &[&str]) {
        let num = |i: usize| -> u64 { words.get(i).map_or(0, |w| w.parse().unwrap_or(0)) };
        match words[0] {
            CMD_IMAGE => {
                let data = words.get(IMAGE_DATA).copied().unwrap_or("");
                let wal = words.get(IMAGE_WAL).copied().unwrap_or("");
                self.load(FileId::Data, data);
                self.load(FileId::Wal, wal);
                self.transcript.push_str("ok\n");
            }
            CMD_CRASH_AFTER => {
                self.dev.0.borrow_mut().crash_after(num(ARG_VALUE));
                self.transcript.push_str("ok\n");
            }
            CMD_OPEN => {
                // The device a previous open holds is released first.
                self.store = None;
                let mut limits = StoreLimits {
                    pool_frames: num(OPEN_POOL) as usize,
                    max_pages: num(OPEN_PAGES_WORD),
                    log_region_bytes: num(OPEN_LOG_BYTES),
                    ..StoreLimits::default()
                };
                if num(OPEN_FANOUT) != 0 {
                    limits.btree_fanout = num(OPEN_FANOUT) as usize;
                    limits.leaf_max_versions = num(OPEN_LEAF_VERSIONS) as usize;
                }
                match Store::open(self.dev.clone(), limits) {
                    Ok((store, report)) => {
                        self.transcript.push_str("ok");
                        self.report(&report);
                        self.recoveries.push(report);
                        self.store = Some(store);
                    }
                    Err(e) => self.error(&e),
                }
            }
            CMD_TXN | CMD_INSERT | CMD_COMMIT | CMD_DEFER | CMD_ABORT | CMD_UPDATE | CMD_DELETE
            | CMD_GET | CMD_SCAN | CMD_LOOKUP | CMD_RANGE | CMD_QUERY => {
                self.txn_step(words);
            }
            other => {
                let Some(store) = self.store.as_mut() else {
                    self.transcript.push_str("err State: not open\n");
                    return;
                };
                let r: Result<String, super::StoreError> = match other {
                    CMD_CHECKPOINT => store.checkpoint().map(|()| "ok".to_string()),
                    CMD_BEGIN => store.checkpoint_begin().map(|()| "ok".to_string()),
                    CMD_STEP => store
                        .checkpoint_step(num(ARG_VALUE) as usize)
                        .map(|done| format!("ok done={}", u64::from(done))),
                    CMD_FLUSH => store.flush().map(|v| format!("ok visible={v}")),
                    CMD_VACUUM => store.vacuum().map(|report| {
                        self.vacuumed += report.versions_removed as usize;
                        self.compacted += report.leaves_compacted as usize;
                        self.multi_compacted += usize::from(report.leaves_compacted > 1);
                        format!(
                            "ok removed={} compacted={} groups={}",
                            report.versions_removed, report.leaves_compacted, report.groups
                        )
                    }),
                    CMD_CHECK => store.check().map(|trees| {
                        self.checks += 1;
                        let shapes: String = trees
                            .iter()
                            .map(|(name, t)| {
                                format!(
                                    " {name} height={} leaves={} internal={} versions={}",
                                    t.height, t.leaves, t.internal, t.versions
                                )
                            })
                            .collect();
                        format!("ok{shapes}")
                    }),
                    CMD_DDL => store.execute_ddl(&words[DDL_SQL..].join(" ")).map(|()| {
                        self.schema_changes += 1;
                        "ok".to_string()
                    }),
                    CMD_INDEX => store
                        .create_index(
                            words[NEW_INDEX],
                            &words[NEW_INDEX_TABLE].replace('_', " "),
                            words[NEW_INDEX_COLUMN],
                        )
                        .map(|()| {
                            self.new_indexes += 1;
                            "ok".to_string()
                        }),
                    CMD_UNINDEX => store
                        .drop_index(words[NEW_INDEX])
                        .map(|()| "ok".to_string()),
                    CMD_CLOSE => {
                        // Checkpoints like `close`, but keeps the store to
                        // show its state.
                        close_in_place(store).map(|()| "ok".to_string())
                    }
                    _ => Ok("?".to_string()),
                };
                match r {
                    Ok(text) => {
                        if other == CMD_CHECKPOINT || other == CMD_CLOSE || other == CMD_STEP {
                            self.checkpoints += 1;
                        }
                        writeln!(self.transcript, "{text}").unwrap();
                    }
                    Err(e) => self.error(&e),
                }
            }
        }
    }
}

impl Run {
    fn txn_step(&mut self, words: &[&str]) {
        let Some(store) = self.store.as_ref() else {
            self.transcript.push_str("err State: not open\n");
            return;
        };
        let slot: u64 = words[TXN_SLOT].parse().unwrap();
        if words[0] == CMD_TXN {
            let isolation = if words[TXN_ISOLATION] == ISOLATION_SSI {
                super::Isolation::Serializable
            } else {
                super::Isolation::Snapshot
            };
            match store.begin_with(isolation) {
                Ok(txn) => {
                    writeln!(
                        self.transcript,
                        "ok id={} snapshot={}",
                        txn.id(),
                        txn.snapshot()
                    )
                    .unwrap();
                    self.txns.push((slot, txn));
                }
                Err(e) => self.error(&e),
            }
            return;
        }
        let Some(at) = self.txns.iter().position(|(s, _)| *s == slot) else {
            self.transcript.push_str("no transaction\n");
            return;
        };
        if words[0] == CMD_INSERT {
            let row: Vec<Value> = words[INSERT_VALUES..]
                .iter()
                .map(|w| word_value(w))
                .collect();
            match store.insert(&mut self.txns[at].1, words[INSERT_TABLE], &row) {
                Ok(rowid) => writeln!(self.transcript, "ok rowid={rowid}").unwrap(),
                Err(e) => self.error(&e),
            }
            return;
        }
        if words[0] == CMD_QUERY {
            self.query_step(at, words);
            return;
        }
        if matches!(
            words[0],
            CMD_UPDATE | CMD_DELETE | CMD_GET | CMD_SCAN | CMD_LOOKUP | CMD_RANGE
        ) {
            self.row_step(at, words);
            return;
        }
        let (_, txn) = self.txns.remove(at);
        let result = match words[0] {
            CMD_ABORT => store.abort(txn).map(|()| None),
            CMD_COMMIT => store.commit(txn).map(Some),
            _ => store.commit_deferred(txn).map(Some),
        };
        match result {
            Ok(None) => self.transcript.push_str("ok\n"),
            Ok(Some(c)) => {
                self.commits += 1;
                writeln!(
                    self.transcript,
                    "ok ts={} lsn={} durable={}",
                    c.ts,
                    c.lsn,
                    u64::from(c.durable)
                )
                .unwrap();
            }
            Err(e) => self.error(&e),
        }
    }
}

impl Run {
    /// The row reads and writes of the transaction at `at`.
    fn row_step(&mut self, at: usize, words: &[&str]) {
        let Some(store) = self.store.as_ref() else {
            return;
        };
        let txn = &mut self.txns[at].1;
        let number = |i: usize| -> u64 { words[i].parse().unwrap() };
        let row_of =
            |from: usize| -> Vec<Value> { words[from..].iter().map(|w| word_value(w)).collect() };
        let (mut updates, mut deletes) = (0, 0);
        let (mut found, mut scanned, mut looked_up) = (0, 0, 0);
        let result: Result<String, super::StoreError> = match words[0] {
            CMD_UPDATE => store
                .update(
                    txn,
                    words[INSERT_TABLE],
                    number(ROW_ID),
                    &row_of(UPDATE_VALUES),
                )
                .map(|()| {
                    updates = 1;
                    "ok".to_string()
                }),
            CMD_DELETE => store
                .delete(txn, words[INSERT_TABLE], number(ROW_ID))
                .map(|()| {
                    deletes = 1;
                    "ok".to_string()
                }),
            CMD_GET => store
                .get(txn, words[INSERT_TABLE], number(ROW_ID))
                .map(|row| match row {
                    Some(row) => {
                        found = 1;
                        format!("ok row{}", shown_row(&row))
                    }
                    None => "ok none".to_string(),
                }),
            CMD_SCAN => store.scan(txn, words[INSERT_TABLE]).map(|rows| {
                scanned = rows.len();
                shown_rows(&rows)
            }),
            CMD_LOOKUP => store
                .lookup(txn, words[INDEX_NAME], &word_value(words[LOOKUP_VALUE]))
                .map(|rows| {
                    looked_up = rows.len();
                    shown_rows(&rows)
                }),
            _ => store
                .lookup_range(
                    txn,
                    words[INDEX_NAME],
                    &word_value(words[RANGE_LOW]),
                    &word_value(words[RANGE_HIGH]),
                )
                .map(|rows| {
                    looked_up = rows.len();
                    shown_rows(&rows)
                }),
        };
        self.updates += updates;
        self.deletes += deletes;
        self.found_gets += found;
        self.scanned += scanned;
        self.looked_up += looked_up;
        match result {
            Ok(text) => writeln!(self.transcript, "{text}").unwrap(),
            Err(e) => self.error(&e),
        }
    }
}

/// `Store::close` without consuming the store.
fn close_in_place(store: &mut Store<Shared>) -> super::StoreResult<()> {
    store.flush()?;
    let running = store.writer().ckpt.is_some();
    store.checkpoint()?;
    if running {
        store.checkpoint()?;
    }
    Ok(())
}

/// Runs `script` on the Rust store and returns the transcript.
fn run_rust(script: &str) -> Run {
    let mut run = Run::new();
    for (n, line) in script.lines().enumerate() {
        let words: Vec<&str> = line.split_whitespace().collect();
        if words.is_empty() {
            continue;
        }
        write!(run.transcript, "{} {} ", n + 1, words[0]).unwrap();
        run.step(&words);
        run.state();
    }
    run
}

#[test]
fn vesper_store_matches_the_rust_store_on_crash_images() {
    let compiler = match compiler() {
        Ok(compiler) => compiler,
        Err(why) => {
            assert!(
                std::env::var_os(RUNFILES_DIR_ENV).is_none(),
                "no shipped compiler under Bazel: {why}"
            );
            eprintln!("skipped: {why}");
            return;
        }
    };
    let dir = std::env::temp_dir().join(format!("vesper-store-diff-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let probe = dir.join(format!("probe{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(&compiler)
        .arg("build")
        .arg(package())
        .arg("-o")
        .arg(&probe)
        .output()
        .expect("run the compiler");
    assert!(
        built.status.success(),
        "vesper build {PROBE}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let mut created = 0;
    let mut images = 0;
    let mut redone = 0;
    let mut incomplete = 0;
    let mut previous = 0;
    let mut tails = 0;
    let mut errors = 0;
    let mut checkpoints = 0;
    let mut commits = 0;
    let mut updates = 0;
    let mut deletes = 0;
    let mut found_gets = 0;
    let mut scanned = 0;
    let mut looked_up = 0;
    let mut schema_changes = 0;
    let mut new_indexes = 0;
    let mut vacuumed = 0;
    let mut checks = 0;
    let mut compacted = 0;
    let mut multi_compacted = 0;
    let mut queried = 0;
    let mut vectorized = 0;
    let mut result_rows = 0;
    let mut joined_rows = 0;
    for scenario in 0..SCENARIOS {
        let seed = scenario * SEED_STRIDE + 1;
        let clean = scenario % CLEAN_STRIDE == 0;
        let (data, wal) = medium_of(seed, clean);
        let data_path = dir.join(format!("{seed}.data"));
        let wal_path = dir.join(format!("{seed}.wal"));
        std::fs::write(&data_path, &data).unwrap();
        std::fs::write(&wal_path, &wal).unwrap();
        let script = script_of(seed, &data_path, &wal_path, clean);
        let run = run_rust(&script);
        let script_path = dir.join(format!("{seed}.script"));
        std::fs::write(&script_path, &script).unwrap();
        let out = Command::new(&probe)
            .arg(&script_path)
            .output()
            .expect("run the probe");
        assert!(out.status.success(), "seed {seed}: the probe failed");
        let got = String::from_utf8(out.stdout).unwrap();
        for r in &run.recoveries {
            created += usize::from(r.created);
            images += usize::from(r.images_restored > 0);
            redone += usize::from(r.redone > 0);
            incomplete += usize::from(r.incomplete > 0);
            previous += usize::from(r.previous_region);
            tails += usize::from(r.tail.is_some());
        }
        errors += run.errors;
        checkpoints += run.checkpoints;
        commits += run.commits;
        updates += run.updates;
        deletes += run.deletes;
        found_gets += run.found_gets;
        scanned += run.scanned;
        looked_up += run.looked_up;
        schema_changes += run.schema_changes;
        new_indexes += run.new_indexes;
        vacuumed += run.vacuumed;
        checks += run.checks;
        compacted += run.compacted;
        multi_compacted += run.multi_compacted;
        queried += run.queried;
        vectorized += run.vectorized;
        result_rows += run.result_rows;
        joined_rows += run.joined_rows;
        if got != run.transcript {
            let line = got
                .lines()
                .zip(run.transcript.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            panic!(
                "seed {seed}: transcripts differ at line {line}\nvesper: {:?}\nrust:   {:?}\nscript:\n{script}",
                got.lines().nth(line),
                run.transcript.lines().nth(line),
            );
        }
        let _ = std::fs::remove_file(&data_path);
        let _ = std::fs::remove_file(&wal_path);
        let _ = std::fs::remove_file(&script_path);
    }
    let _ = std::fs::remove_dir_all(&dir);
    eprintln!(
        "commits {commits} updates {updates} deletes {deletes} got {found_gets} \
         scanned {scanned} looked up {looked_up} errors {errors} \
         schema changes {schema_changes} new indexes {new_indexes} \
         vacuumed {vacuumed} checks {checks} compacted {compacted}"
    );
    assert!(created >= MIN_CREATED, "only {created} creations");
    assert!(
        images >= MIN_IMAGES,
        "only {images} recoveries restored images"
    );
    assert!(redone >= MIN_REDONE, "only {redone} recoveries redid diffs");
    assert!(
        incomplete >= MIN_INCOMPLETE,
        "only {incomplete} incomplete groups"
    );
    assert!(previous >= MIN_PREVIOUS, "only {previous} previous regions");
    assert!(tails >= MIN_TAILS, "only {tails} damaged tails");
    assert!(errors >= MIN_ERRORS, "only {errors} errors");
    assert!(
        checkpoints >= MIN_CHECKPOINTS,
        "only {checkpoints} checkpoints"
    );
    assert!(commits >= MIN_COMMITS, "only {commits} commits");
    assert!(updates >= MIN_UPDATES, "only {updates} updates");
    assert!(deletes >= MIN_DELETES, "only {deletes} deletes");
    assert!(found_gets >= MIN_FOUND_GETS, "only {found_gets} rows got");
    assert!(scanned >= MIN_ROWS_SCANNED, "only {scanned} rows scanned");
    assert!(
        looked_up >= MIN_ROWS_LOOKED_UP,
        "only {looked_up} rows looked up"
    );
    assert!(
        schema_changes >= MIN_SCHEMA_CHANGES,
        "only {schema_changes} schema changes"
    );
    assert!(
        new_indexes >= MIN_NEW_INDEXES,
        "only {new_indexes} new indexes"
    );
    assert!(
        vacuumed >= MIN_VERSIONS_VACUUMED,
        "only {vacuumed} versions vacuumed"
    );
    assert!(checks >= MIN_CHECKS, "only {checks} checks");
    assert!(
        compacted >= MIN_LEAVES_COMPACTED,
        "only {compacted} leaves compacted"
    );
    assert!(
        multi_compacted >= MIN_MULTI_LEAF_VACUUMS,
        "no vacuum compacted several leaves"
    );
    assert!(queried >= MIN_QUERIES, "only {queried} queries");
    assert!(
        vectorized >= MIN_VECTOR_QUERIES,
        "only {vectorized} vectorized queries"
    );
    assert!(
        result_rows >= MIN_RESULT_ROWS,
        "only {result_rows} result rows"
    );
    assert!(
        joined_rows >= MIN_JOINED_ROWS,
        "only {joined_rows} joined rows"
    );
    eprintln!(
        "{queried} queries, {vectorized} vectorized, {result_rows} result rows, \
         {joined_rows} from joins"
    );
}
