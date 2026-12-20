//! The Vesper transaction table (`packages/vesper-quarry-txn`) against
//! [`Txns`].
//!
//! A generated script of table operations (the language of
//! `packages/vesper-quarry-txn-probe`) is run on the Rust table while it is
//! generated; then the Vesper probe runs the finished script. The transcript
//! (the result of each operation and the whole table after it) must be equal.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one the
//! test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is set).
use super::txns::{Lock, Reads, TxnFault, TxnResult, Txns};
use super::Isolation;
use crate::Value;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const RUNFILES_DIR_ENV: &str = "TEST_SRCDIR";
const RUNFILES_WORKSPACE_ENV: &str = "TEST_WORKSPACE";
const PROBE: &str = "packages/vesper-quarry-txn-probe";
const SCRIPTS: u64 = 400;
const STEPS: u64 = 120;
const SEED_STRIDE: u64 = 7919;
const DEFAULT_MAX_ACTIVE: usize = 64;
const DEFAULT_MAX_WRITES: usize = 10_000;
const TABLES: u64 = 2;
const ROWS: u64 = 4;
const COLUMNS: u64 = 2;
const SMALL_NUMBERS: u64 = 5;
const NEXT_TXN: u64 = 1;
const MIN_SERIALIZATION_FAILURES: usize = 50;
const MIN_CONFLICTS: usize = 50;
const MIN_EDGES: usize = 200;

// The script vocabulary, shared by the interpreter and the generator (and
// by the probe's decoder).
const CMD_LIMITS: &str = "limits";
const CMD_NEXT: &str = "next";
const CMD_SLACK: &str = "slack";
const CMD_VISIBLE: &str = "visible";
const CMD_BEGIN: &str = "begin";
const CMD_INSERT: &str = "insert";
const CMD_WRITE: &str = "write";
const CMD_SIREAD: &str = "siread";
const CMD_EDGES: &str = "edges";
const CMD_COMMIT: &str = "commit";
const CMD_ABORT: &str = "abort";
const CMD_REFRESH: &str = "refresh";
const CMD_PRUNE: &str = "prune";
const MODE_SSI: &str = "ssi";
const MODE_SNAP: &str = "snap";
const OP_PUT: &str = "put";
const OP_DEL: &str = "del";
const TARGET_ROW: &str = "row";
const TARGET_TABLE: &str = "table";
const TARGET_RANGE: &str = "range";
const WORD_OK: &str = "ok";
const WORD_FAIL: &str = "fail";
const WORD_NONE: &str = "-";

// Word positions of the script commands, counted from the command word at 0.
const ARG_VALUE: usize = 1;
const LIMITS_ACTIVE: usize = 1;
const LIMITS_WRITES: usize = 2;
const BEGIN_MODE: usize = 1;
const INSERT_TXN: usize = 1;
const INSERT_TABLE: usize = 2;
const INSERT_ROW: usize = 3;
const WRITE_TXN: usize = 1;
const WRITE_TABLE: usize = 2;
const WRITE_ROW: usize = 3;
const WRITE_OP: usize = 4;
const WRITE_PAYLOAD: usize = 5;
const WRITE_CHECK_AFTER_PUT: usize = 6;
const SIREAD_TXN: usize = 1;
const SIREAD_KIND: usize = 2;
const SIREAD_TABLE: usize = 3;
const SIREAD_ROW: usize = 4;
const SIREAD_COL: usize = 4;
const SIREAD_LO: usize = 5;
const SIREAD_HI: usize = 6;
const EDGES_READER: usize = 1;
const EDGES_NEWER: usize = 2;
const EDGES_LOCKED: usize = 3;
const COMMIT_TXN: usize = 1;
const COMMIT_TS: usize = 2;
const COMMIT_LSN: usize = 3;
const COMMIT_END: usize = 4;
const COMMIT_GROUP: usize = 5;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.range(1, 100) <= percent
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

// ---- values -----------------------------------------------------------------

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Vec<u8> {
    (0..text.len() / 2)
        .map(|i| u8::from_str_radix(&text[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

/// A cell token: `n`, `u5`, `i-3`, `b1`, `f<bits>`, `t<text>`, `x<hex>`.
fn parse_cell(token: &str) -> Value {
    let (kind, rest) = token.split_at(1);
    match kind {
        "n" => Value::Null,
        "u" => Value::U64(rest.parse().unwrap()),
        "i" => Value::I64(rest.parse().unwrap()),
        "b" => Value::Bool(rest != "0"),
        "f" => Value::F64(f64::from_bits(rest.parse().unwrap())),
        "t" => Value::Text(rest.to_string()),
        "x" => Value::Bytes(unhex(rest)),
        other => panic!("cell kind {other}"),
    }
}

fn parse_row(token: &str) -> Vec<Value> {
    if token == "_" {
        return Vec::new();
    }
    token.split(',').map(parse_cell).collect()
}

fn cell(v: &Value) -> String {
    match v {
        Value::Null => "n".to_string(),
        Value::U64(x) => format!("u{x}"),
        Value::I64(x) => format!("i{x}"),
        Value::F64(x) => format!("f{}", x.to_bits()),
        Value::Bool(b) => format!("b{}", u64::from(*b)),
        Value::Text(s) => format!("t{s}"),
        Value::Bytes(b) => format!("x{}", hex(b)),
    }
}

fn row(values: &[Value]) -> String {
    if values.is_empty() {
        return "_".to_string();
    }
    values.iter().map(cell).collect::<Vec<_>>().join(",")
}

// ---- the table under the script language ------------------------------------

fn group<I: IntoIterator<Item = String>>(name: &str, items: I) -> String {
    let mut out = format!(" {name}{{");
    for item in items {
        write!(out, " {item}").unwrap();
    }
    out.push_str(" }");
    out
}

fn fault_text(f: TxnFault) -> String {
    match f {
        TxnFault::State => "err state".to_string(),
        TxnFault::Limit(_) => "err limit".to_string(),
        TxnFault::Overflow(_) => "err overflow".to_string(),
        TxnFault::Conflict(owner) => format!("err conflict {owner}"),
        TxnFault::Deleted => "err notfound".to_string(),
        TxnFault::Serialization => "err serialization".to_string(),
    }
}

fn outcome<T>(r: TxnResult<T>, ok: impl FnOnce(T) -> String) -> String {
    match r {
        Ok(v) => ok(v),
        Err(f) => fault_text(f),
    }
}

/// The table, the limits and the transcript of the script so far.
struct Run {
    txns: Txns,
    max_active: usize,
    max_writes: usize,
    transcript: String,
}

impl Run {
    fn new() -> Self {
        Self {
            txns: Txns {
                next_txn: NEXT_TXN,
                ..Txns::default()
            },
            max_active: DEFAULT_MAX_ACTIVE,
            max_writes: DEFAULT_MAX_WRITES,
            transcript: String::new(),
        }
    }

    fn digest(&self) -> String {
        let t = &self.txns;
        let mut out = format!("  vis={} next={}", t.visible_ts, t.next_txn);
        let ids: BTreeSet<u64> = t.active.keys().chain(t.done.keys()).copied().collect();
        for id in ids {
            let ssi = if let Some(state) = t.active.get(&id) {
                let kind = if state.ssi.is_some() { 's' } else { 'a' };
                write!(out, " T{id} {kind} snap={}", state.snapshot).unwrap();
                state.ssi.as_ref()
            } else {
                let d = &t.done[&id];
                write!(out, " T{id} d end={}", d.end).unwrap();
                Some(&d.ssi)
            };
            let writes = t.active.get(&id).map(|s| {
                s.writes.iter().map(|(&(tid, rowid), new)| {
                    let mut item = format!("{tid}:{rowid}");
                    match new {
                        Some(r) => write!(item, "=p:{}", row(r)).unwrap(),
                        None => item.push_str("=d"),
                    }
                    if let Some(old) = s.old_rows.get(&(tid, rowid)) {
                        write!(item, "/o:{}", row(old)).unwrap();
                    }
                    item
                })
            });
            out.push_str(&group("w", writes.into_iter().flatten()));
            let empty = Reads::default();
            let reads = ssi.map_or(&empty, |s| &s.reads);
            out.push_str(&group(
                "r",
                reads.rows.iter().map(|(t, r)| format!("{t}:{r}")),
            ));
            out.push_str(&group("t", reads.tables.iter().map(u32::to_string)));
            out.push_str(&group(
                "g",
                reads
                    .ranges
                    .iter()
                    .map(|(t, c, lo, hi)| format!("{t}:{c}:{}..{}", cell(lo), cell(hi))),
            ));
            out.push_str(&group(
                "i",
                ssi.into_iter()
                    .flat_map(|s| s.ins.iter().map(u64::to_string)),
            ));
            out.push_str(&group(
                "o",
                ssi.into_iter()
                    .flat_map(|s| s.outs.iter().map(u64::to_string)),
            ));
        }
        out.push_str(&group(
            "L",
            t.locks
                .iter()
                .map(|(&(tid, r), owner)| format!("{tid}:{r}={owner}")),
        ));
        out.push_str(&group(
            "D",
            t.done_by_ts.iter().map(|(ts, id)| format!("{ts}:{id}")),
        ));
        out.push_str(&group(
            "P",
            t.pending.iter().map(|(lsn, ts)| format!("{lsn}:{ts}")),
        ));
        out.push_str(&group(
            "N",
            t.next_rowid.iter().map(|(tid, n)| format!("{tid}:{n}")),
        ));
        out.push_str(&group("S", t.snapshots().iter().map(u64::to_string)));
        out
    }

    /// Runs one script line and appends its transcript entry.
    fn step(&mut self, n: u64, line: &str) {
        let words: Vec<&str> = line.split_whitespace().collect();
        let num = |i: usize| -> u64 { words[i].parse().unwrap() };
        let result = match words[0] {
            CMD_LIMITS => {
                self.max_active = num(LIMITS_ACTIVE) as usize;
                self.max_writes = num(LIMITS_WRITES) as usize;
                "ok".to_string()
            }
            CMD_NEXT => {
                self.txns.next_txn = num(ARG_VALUE);
                "ok".to_string()
            }
            // The Vesper table's arena rebuild threshold: no Rust counterpart.
            CMD_SLACK => "ok".to_string(),
            CMD_VISIBLE => {
                self.txns.visible_ts = num(ARG_VALUE);
                "ok".to_string()
            }
            CMD_BEGIN => {
                let isolation = if words[BEGIN_MODE] == MODE_SSI {
                    Isolation::Serializable
                } else {
                    Isolation::Snapshot
                };
                outcome(self.txns.begin(isolation, self.max_active), |(id, snap)| {
                    format!("ok {id}:{snap}")
                })
            }
            CMD_INSERT => outcome(
                self.txns.insert_row(
                    num(INSERT_TXN),
                    num(INSERT_TABLE) as u32,
                    &parse_row(words[INSERT_ROW]),
                    self.max_writes,
                ),
                |rowid| format!("ok {rowid}"),
            ),
            CMD_WRITE => self.write(&words),
            CMD_SIREAD => {
                let id = num(SIREAD_TXN);
                let r = match words[SIREAD_KIND] {
                    TARGET_ROW => {
                        let (tid, rowid) = (num(SIREAD_TABLE) as u32, num(SIREAD_ROW));
                        self.txns.siread(id, |r: &mut Reads| {
                            r.rows.insert((tid, rowid));
                        })
                    }
                    TARGET_TABLE => {
                        let tid = num(SIREAD_TABLE) as u32;
                        self.txns.siread(id, |r: &mut Reads| {
                            r.tables.insert(tid);
                        })
                    }
                    _ => {
                        let (tid, col) = (num(SIREAD_TABLE) as u32, num(SIREAD_COL) as usize);
                        let (lo, hi) = (parse_cell(words[SIREAD_LO]), parse_cell(words[SIREAD_HI]));
                        self.txns
                            .siread(id, |r: &mut Reads| r.ranges.push((tid, col, lo, hi)))
                    }
                };
                outcome(r, |ser| format!("ok {}", if ser { "ser" } else { "snap" }))
            }
            CMD_EDGES => {
                let newer: BTreeSet<u64> = if words[EDGES_NEWER] == WORD_NONE {
                    BTreeSet::new()
                } else {
                    words[EDGES_NEWER]
                        .split(',')
                        .map(|w| w.parse().unwrap())
                        .collect()
                };
                let locked: Vec<(u32, u64)> = if words[EDGES_LOCKED] == WORD_NONE {
                    Vec::new()
                } else {
                    words[EDGES_LOCKED]
                        .split(',')
                        .map(|w| {
                            let (t, r) = w.split_once(':').unwrap();
                            (t.parse().unwrap(), r.parse().unwrap())
                        })
                        .collect()
                };
                self.txns.read_edges(num(EDGES_READER), &newer, &locked);
                "ok".to_string()
            }
            CMD_COMMIT => self.commit(&words),
            CMD_ABORT => outcome(self.txns.abort(num(ARG_VALUE)), |()| "ok".to_string()),
            CMD_REFRESH => {
                self.txns.refresh_visible(num(ARG_VALUE));
                "ok".to_string()
            }
            CMD_PRUNE => {
                self.txns.prune();
                "ok".to_string()
            }
            other => panic!("operation {other}"),
        };
        writeln!(self.transcript, "{n} {} {result}", words[0]).unwrap();
        writeln!(self.transcript, "{}", self.digest()).unwrap();
    }

    fn write(&mut self, words: &[&str]) -> String {
        let num = |i: usize| -> u64 { words[i].parse().unwrap() };
        let (id, tid, rowid) = (num(WRITE_TXN), num(WRITE_TABLE) as u32, num(WRITE_ROW));
        let put = words[WRITE_OP] == OP_PUT;
        let (new, check) = if put {
            (Some(parse_row(words[WRITE_PAYLOAD])), WRITE_CHECK_AFTER_PUT)
        } else {
            (None, WRITE_PAYLOAD)
        };
        match self.txns.lock_write(id, tid, rowid, &new, self.max_writes) {
            Err(f) => fault_text(f),
            Ok(Lock::Done) => "ok done".to_string(),
            Ok(Lock::Check(_)) => {
                if words[check] == WORD_OK {
                    self.txns
                        .finish_write(id, tid, rowid, new, parse_row(words[check + 1]));
                    "ok written".to_string()
                } else {
                    self.txns.release_lock(tid, rowid);
                    "err check".to_string()
                }
            }
        }
    }

    fn commit(&mut self, words: &[&str]) -> String {
        let num = |i: usize| -> u64 { words[i].parse().unwrap() };
        let (id, ts, lsn, end) = (
            num(COMMIT_TXN),
            num(COMMIT_TS),
            num(COMMIT_LSN),
            num(COMMIT_END),
        );
        let group_ok = words[COMMIT_GROUP] == WORD_OK;
        match self.txns.is_read_only(id) {
            Err(f) => fault_text(f),
            Ok(true) => outcome(self.txns.commit_read_only(id, end), |snap| {
                format!("ok ts={snap}")
            }),
            Ok(false) => {
                let serializable = self.txns.active[&id].ssi.is_some();
                match self.txns.commit_begin(id, ts) {
                    Err(f) => fault_text(f),
                    Ok(_) if group_ok => {
                        self.txns.commit_finish(id, lsn, ts);
                        format!("ok ts={ts} lsn={lsn}")
                    }
                    Ok(_) => {
                        self.txns.commit_failed(id, serializable);
                        "err group".to_string()
                    }
                }
            }
        }
    }
}

// ---- generation ----------------------------------------------------------------

fn small_cell(rng: &mut Rng) -> String {
    match rng.range(0, 6) {
        0 => format!("u{}", rng.range(0, SMALL_NUMBERS)),
        1 => format!("u{}", rng.range(0, SMALL_NUMBERS)),
        2 => format!("i{}", rng.range(0, SMALL_NUMBERS) as i64 - 2),
        3 => format!("t{}", ["a", "ab", "b", "abc", ""][rng.range(0, 4) as usize]),
        4 => format!("x{}", ["", "00", "0a", "ff00"][rng.range(0, 3) as usize]),
        5 => {
            let bits = [
                0u64,
                1.5f64.to_bits(),
                (-2.0f64).to_bits(),
                f64::NAN.to_bits(),
            ];
            format!("f{}", bits[rng.range(0, 3) as usize])
        }
        _ => "n".to_string(),
    }
}

/// A row of the table width (the store validates it): `Reads::hit` indexes
/// the column of every range.
fn small_row(rng: &mut Rng) -> String {
    (0..COLUMNS)
        .map(|_| small_cell(rng))
        .collect::<Vec<_>>()
        .join(",")
}

/// A row of unsigned integers in the first two columns, so ranges meet it.
fn number_row(rng: &mut Rng) -> String {
    format!(
        "u{},u{}",
        rng.range(0, SMALL_NUMBERS),
        rng.range(0, SMALL_NUMBERS)
    )
}

struct Generator {
    rng: Rng,
    began: u64,
    ts: u64,
    lsn: u64,
}

impl Generator {
    fn id(&mut self) -> u64 {
        if self.began == 0 || self.rng.chance(5) {
            return self.rng.range(1, self.began + 2);
        }
        self.rng.range(1, self.began)
    }
    fn tid(&mut self) -> u64 {
        self.rng.range(1, TABLES)
    }
    fn rowid(&mut self) -> u64 {
        self.rng.range(1, ROWS)
    }
    fn row(&mut self) -> String {
        if self.rng.chance(70) {
            number_row(&mut self.rng)
        } else {
            small_row(&mut self.rng)
        }
    }
    fn line(&mut self) -> String {
        match self.rng.range(0, 99) {
            0 if self.rng.chance(50) => format!("{CMD_SLACK} {}", self.rng.range(0, 24)),
            0 => format!(
                "{CMD_LIMITS} {} {}",
                self.rng.range(1, DEFAULT_MAX_ACTIVE as u64),
                self.rng.range(1, 6)
            ),
            1..=14 => {
                self.began += 1;
                let iso = if self.rng.chance(75) {
                    MODE_SSI
                } else {
                    MODE_SNAP
                };
                format!("{CMD_BEGIN} {iso}")
            }
            15..=24 => format!("{CMD_INSERT} {} {} {}", self.id(), self.tid(), self.row()),
            25..=44 => {
                let (id, tid, rowid) = (self.id(), self.tid(), self.rowid());
                let check = if self.rng.chance(85) {
                    format!("{WORD_OK} {}", self.row())
                } else {
                    WORD_FAIL.to_string()
                };
                if self.rng.chance(75) {
                    format!(
                        "{CMD_WRITE} {id} {tid} {rowid} {OP_PUT} {} {check}",
                        self.row()
                    )
                } else {
                    format!("{CMD_WRITE} {id} {tid} {rowid} {OP_DEL} {check}")
                }
            }
            45..=54 => format!(
                "{CMD_SIREAD} {} {TARGET_ROW} {} {}",
                self.id(),
                self.tid(),
                self.rowid()
            ),
            55..=58 => format!("{CMD_SIREAD} {} {TARGET_TABLE} {}", self.id(), self.tid()),
            59..=66 => {
                let lo = self.rng.range(0, SMALL_NUMBERS);
                let hi = self.rng.range(lo, SMALL_NUMBERS);
                let col = self.rng.range(0, COLUMNS - 1);
                format!(
                    "{CMD_SIREAD} {} {TARGET_RANGE} {} {col} u{lo} u{hi}",
                    self.id(),
                    self.tid()
                )
            }
            67..=72 => {
                let newer: Vec<String> = (0..self.rng.range(0, 3))
                    .map(|_| self.rng.range(0, self.ts + 1).to_string())
                    .collect();
                let locked: Vec<String> = (0..self.rng.range(0, 3))
                    .map(|_| format!("{}:{}", self.tid(), self.rowid()))
                    .collect();
                let join = |v: Vec<String>| {
                    if v.is_empty() {
                        WORD_NONE.to_string()
                    } else {
                        v.join(",")
                    }
                };
                format!("{CMD_EDGES} {} {} {}", self.id(), join(newer), join(locked))
            }
            73..=88 => {
                self.ts += 1;
                self.lsn += self.rng.range(1, 3);
                let group = if self.rng.chance(90) {
                    WORD_OK
                } else {
                    WORD_FAIL
                };
                format!(
                    "{CMD_COMMIT} {} {} {} {} {group}",
                    self.id(),
                    self.ts,
                    self.lsn,
                    self.ts - 1
                )
            }
            89..=93 => format!("{CMD_ABORT} {}", self.id()),
            94..=97 => format!("{CMD_REFRESH} {}", self.rng.range(0, self.lsn + 1)),
            _ => CMD_PRUNE.to_string(),
        }
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut generator = Generator {
        rng: Rng(seed),
        began: 0,
        ts: 0,
        lsn: 0,
    };
    let mut run = Run::new();
    let mut script = String::new();
    for n in 1..=STEPS {
        let line = generator.line();
        run.step(n, &line);
        script.push_str(&line);
        script.push('\n');
    }
    (script, run.transcript)
}

#[test]
fn vesper_txns_match_the_rust_table_on_scripts() {
    let compiler = match compiler() {
        Ok(path) => path,
        Err(why) => {
            assert!(
                std::env::var_os(RUNFILES_DIR_ENV).is_none(),
                "no shipped compiler under Bazel: {why}"
            );
            eprintln!("skipped: {why}");
            return;
        }
    };
    let base = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("quarry-vesper-txns-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-txn-probe{}",
        std::env::consts::EXE_SUFFIX
    ));
    let built = Command::new(compiler)
        .arg("build")
        .arg(package())
        .arg("-o")
        .arg(&probe)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build {PROBE}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let (mut serialization, mut conflicts, mut edges) = (0, 0, 0);
    for n in 0..SCRIPTS {
        let seed = n * SEED_STRIDE + 1;
        let (script, expected) = generate(seed);
        serialization += expected.matches("err serialization").count();
        conflicts += expected.matches("err conflict").count();
        edges += expected
            .split(" i{ ")
            .skip(1)
            .filter(|rest| !rest.starts_with('}'))
            .count();
        let path = base.join("script.txt");
        std::fs::write(&path, &script).unwrap();
        let output = Command::new(&probe).arg(&path).output().unwrap();
        assert!(
            output.status.success(),
            "seed {seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let got = String::from_utf8(output.stdout).unwrap();
        if got != expected {
            let line = got
                .lines()
                .zip(expected.lines())
                .position(|(a, b)| a != b)
                .unwrap_or(0);
            panic!(
                "seed {seed}: transcripts differ at line {line}\nvesper: {:?}\nrust:   {:?}\nscript:\n{script}",
                got.lines().nth(line),
                expected.lines().nth(line)
            );
        }
    }
    eprintln!(
        "{SCRIPTS} scripts of {STEPS} steps: {serialization} serialization failures, {conflicts} conflicts, {edges} dependency rows"
    );
    assert!(
        serialization >= MIN_SERIALIZATION_FAILURES,
        "{serialization}"
    );
    assert!(conflicts >= MIN_CONFLICTS, "{conflicts}");
    assert!(edges >= MIN_EDGES, "{edges}");
    let _ = std::fs::remove_dir_all(&base);
}
