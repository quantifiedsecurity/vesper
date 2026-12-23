//! The Vesper Flux sink (`@vesper/flux-quarry`) against the Rust `QuarrySink`.
//!
//! A script of sink calls (the language of `tests/executable/flux-quarry`) is
//! run on the Rust sink and by the Vesper program, and the transcripts must be
//! equal: the result and error of every call, the recovery report of every
//! open, every output, the simulated device's counters and, once a sink is
//! closed, its files. The scripts cover the sink tests of
//! `tests/sources_sinks.rs` (repeated checkpoints, a crash at every operation,
//! empty deltas, a run over files), the calls a faulted cluster makes, stores
//! holding records no sink writes, and generated calls with limits, crashes
//! and power cuts.
//!
//! `tests/executable/flux-quarry/data` records one such script and the Rust
//! transcript of it; this test checks that the recording is still what the
//! Rust sink does (`VESPER_BLESS=1` rewrites it).
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one the
//! comparison says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use vesper_flux::*;
use vesper_loom_cas::{Digest, Domain, ObjectId, ObjectKind, Store};
use vesper_quarry::device::{CrashChoice, Device, DeviceError, FileId, FsDevice, SimDevice};
use vesper_quarry::durable::{Db, DbLimits};

const COMPILER_ENV: &str = "VESPER_COMPILER";
const BLESS_ENV: &str = "VESPER_BLESS";
const PROGRAM: &str = "tests/executable/flux-quarry";
const RECORDED_SCRIPT: &str = "data/sink.script";
const RECORDED_TRANSCRIPT: &str = "data/sink.golden";
const RANDOM_SCRIPTS: u64 = 150;
const RANDOM_STEPS: u64 = 60;
const SEED_STRIDE: u64 = 7919;
/// The crash points the recorded every-crash-point script walks.
const CRASH_POINTS: u64 = 30;
/// The default store limits as `open` words them, and the columns of a row.
const OPEN: &str = "open 16 4096 67108864 16 32";
const RECORD_STORE_LIMIT: u64 = 40;
/// The columns of a row near the largest a record holds.
const BIG_ROW: usize = 1500;
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_SHIFT_1: u32 = 30;
const SPLITMIX_MUL_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_SHIFT_2: u32 = 27;
const SPLITMIX_MUL_2: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX_SHIFT_3: u32 = 31;
// The stored record layout of the sink: tags, then little-endian fields.
const BENCH_FINGERPRINT: u8 = 7;
const BENCH_WORKERS: u32 = 2;
const RECORD_TAG: u8 = 1;
const OUTPUT_TAG: u8 = 2;
const EPOCH_TAG: u8 = 3;
const RECORD_VERSION: u16 = 1;

/// SplitMix64.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SPLITMIX_GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> SPLITMIX_SHIFT_1)).wrapping_mul(SPLITMIX_MUL_1);
        z = (z ^ (z >> SPLITMIX_SHIFT_2)).wrapping_mul(SPLITMIX_MUL_2);
        z ^ (z >> SPLITMIX_SHIFT_3)
    }
    /// Uniform in `lo..=hi`.
    fn range(&mut self, lo: u64, hi: u64) -> u64 {
        lo + self.next() % (hi - lo + 1)
    }
    fn percent(&mut self, p: u64) -> bool {
        self.range(0, 99) < p
    }
}

// ---- the Rust interpreter ----------------------------------------------------

/// The simulated device, shared so the script keeps it across a failed open
/// and a simulated crash, or the files of a directory.
enum Medium {
    Sim(Rc<RefCell<SimDevice>>),
    Files(FsDevice),
}

impl Device for Medium {
    fn len(&mut self, file: FileId) -> Result<u64, DeviceError> {
        match self {
            Medium::Sim(d) => d.borrow_mut().len(file),
            Medium::Files(d) => d.len(file),
        }
    }
    fn read_at(&mut self, file: FileId, offset: u64, buf: &mut [u8]) -> Result<(), DeviceError> {
        match self {
            Medium::Sim(d) => d.borrow_mut().read_at(file, offset, buf),
            Medium::Files(d) => d.read_at(file, offset, buf),
        }
    }
    fn write_at(&mut self, file: FileId, offset: u64, data: &[u8]) -> Result<(), DeviceError> {
        match self {
            Medium::Sim(d) => d.borrow_mut().write_at(file, offset, data),
            Medium::Files(d) => d.write_at(file, offset, data),
        }
    }
    fn set_len(&mut self, file: FileId, len: u64) -> Result<(), DeviceError> {
        match self {
            Medium::Sim(d) => d.borrow_mut().set_len(file, len),
            Medium::Files(d) => d.set_len(file, len),
        }
    }
    fn sync(&mut self, file: FileId) -> Result<(), DeviceError> {
        match self {
            Medium::Sim(d) => d.borrow_mut().sync(file),
            Medium::Files(d) => d.sync(file),
        }
    }
}

impl CrashMedium for Medium {
    fn after_crash(self) -> Self {
        if let Medium::Sim(d) = &self {
            let medium = d.borrow().crash(CrashChoice::LoseUnsynced);
            *d.borrow_mut() = medium;
        }
        self
    }
}

fn fnv(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(word: &str) -> Vec<u8> {
    (0..word.len() / 2)
        .map(|i| u8::from_str_radix(&word[2 * i..2 * i + 2], 16).unwrap())
        .collect()
}

fn number(word: &str) -> u64 {
    match word.strip_prefix('-') {
        Some(rest) => rest.parse::<u64>().unwrap().wrapping_neg(),
        None => word.parse().unwrap(),
    }
}

fn object(digest: &[u8]) -> ObjectId {
    ObjectId::new(
        Domain::Artifact,
        ObjectKind::Blob,
        Digest(digest.try_into().unwrap()),
    )
}

fn sink_limits(max_columns: u64) -> Limits {
    Limits {
        max_columns: max_columns as usize,
        ..Limits::default()
    }
}

/// `commit FP AFTER WORKERS GLOBAL N DELTA..`
fn parse_commit(words: &[&str]) -> (CommitRecord, Vec<(u64, ZSet)>) {
    let record = CommitRecord {
        fingerprint: unhex(words[1]).try_into().unwrap(),
        after_epoch: number(words[2]),
        workers: number(words[3]) as u32,
        global: object(&unhex(words[4])),
    };
    let mut at = 6;
    let mut outputs = Vec::new();
    for _ in 0..number(words[5]) {
        let epoch = number(words[at]);
        let width = number(words[at + 1]) as usize;
        let rows = number(words[at + 2]);
        at += 3;
        let limits = Limits {
            max_input_entries: usize::MAX,
            max_rows: usize::MAX,
            max_work: usize::MAX,
            ..sink_limits(width as u64)
        };
        let entries: Vec<(Row, i64)> = (0..rows)
            .map(|_| {
                let row: Row = (0..width).map(|i| number(words[at + i]) as i64).collect();
                at += width;
                let weight = number(words[at]) as i64;
                at += 1;
                (row, weight)
            })
            .collect();
        outputs.push((epoch, ZSet::consolidate(width, &entries, limits).unwrap()));
    }
    (record, outputs)
}

fn record_words(record: &CommitRecord) -> String {
    format!(
        " fp={} after={} workers={} global={}",
        fnv(&record.fingerprint),
        record.after_epoch,
        record.workers,
        fnv(record.global.digest.as_bytes())
    )
}

fn output_words(outputs: &[(u64, ZSet)]) -> String {
    let mut text = String::new();
    for (epoch, delta) in outputs {
        write!(text, " {epoch}/{}:", delta.width()).unwrap();
        for (row, weight) in delta.entries() {
            for cell in row {
                write!(text, "{cell},").unwrap();
            }
            write!(text, "{weight},").unwrap();
        }
    }
    text
}

struct Interpreter {
    sink: Option<QuarrySink<Medium>>,
    device: Rc<RefCell<SimDevice>>,
    saved: SimDevice,
    /// Where `files` puts its directories.
    directory: PathBuf,
    files: bool,
}

impl Interpreter {
    fn new(directory: PathBuf) -> Self {
        Interpreter {
            sink: None,
            device: Rc::new(RefCell::new(SimDevice::new())),
            saved: SimDevice::new(),
            directory,
            files: false,
        }
    }

    fn medium(&self) -> Medium {
        if self.files {
            Medium::Files(FsDevice::open(&self.directory).unwrap())
        } else {
            Medium::Sim(self.device.clone())
        }
    }

    fn call(&mut self, words: &[&str]) -> String {
        let name = words[0];
        match name {
            "open" => {
                if self.sink.is_some() {
                    return "open busy".into();
                }
                let limits = DbLimits {
                    pool_frames: number(words[1]) as usize,
                    max_pages: number(words[2]),
                    max_wal_bytes: number(words[3]),
                    max_active_txns: number(words[4]) as usize,
                };
                match QuarrySink::open(self.medium(), limits, sink_limits(number(words[5]))) {
                    Ok((sink, recovery)) => {
                        self.sink = Some(sink);
                        let record = recovery
                            .record
                            .map_or(" norecord".into(), |r| record_words(&r));
                        format!(
                            "open ok rows={} rolled={}{record}",
                            recovery.output_rows, recovery.rolled_back
                        )
                    }
                    Err(e) => format!("open err {e}"),
                }
            }
            "arm" => {
                if self.sink.is_none() && !self.files {
                    self.device.borrow_mut().crash_after(number(words[1]));
                }
                name.into()
            }
            "powercut" => {
                if self.sink.is_none() && !self.files {
                    let choice = match words[1] {
                        "keep" => CrashChoice::KeepUnsynced,
                        "subset" => CrashChoice::Subset {
                            seed: number(words[2]),
                        },
                        _ => CrashChoice::LoseUnsynced,
                    };
                    let medium = self.device.borrow().crash(choice);
                    *self.device.borrow_mut() = medium;
                }
                name.into()
            }
            "save" => {
                if self.sink.is_none() && !self.files {
                    self.saved = self.device.borrow().crash(CrashChoice::LoseUnsynced);
                }
                name.into()
            }
            "restore" => {
                if self.sink.is_none() && !self.files {
                    *self.device.borrow_mut() = self.saved.crash(CrashChoice::LoseUnsynced);
                }
                name.into()
            }
            "seed" => {
                if self.sink.is_none() && !self.files {
                    let (mut db, _) = Db::open(self.device.clone_shared(), DbLimits::default())
                        .expect("seed open");
                    let mut txn = db.begin().unwrap();
                    for word in &words[1..] {
                        db.insert(&mut txn, &unhex(word)).unwrap();
                    }
                    db.commit(txn).unwrap();
                    db.checkpoint().unwrap();
                }
                name.into()
            }
            "reset" | "files" => {
                self.sink = None;
                self.files = name == "files";
                self.device = Rc::new(RefCell::new(SimDevice::new()));
                self.saved = SimDevice::new();
                if self.files {
                    let _ = std::fs::remove_dir_all(&self.directory);
                    std::fs::create_dir_all(&self.directory).unwrap();
                }
                name.into()
            }
            "close" => {
                self.sink = None;
                name.into()
            }
            "bench" | "commit" | "last" | "outputs" | "crash" => {
                let Some(sink) = self.sink.as_mut() else {
                    return format!("{name} closed");
                };
                match name {
                    "bench" => bench(sink, number(words[1]), number(words[2])),
                    "commit" => {
                        let (record, outputs) = parse_commit(words);
                        match sink.commit(&record, &outputs) {
                            Ok(()) => "commit ok".into(),
                            Err(e) => format!("commit err {e}"),
                        }
                    }
                    "last" => match sink.last_commit() {
                        Ok(Some(r)) => format!("last{}", record_words(&r)),
                        Ok(None) => "last none".into(),
                        Err(e) => format!("last err {e}"),
                    },
                    "outputs" => match sink.outputs() {
                        Ok(outputs) => format!("outputs{}", output_words(&outputs)),
                        Err(e) => format!("outputs err {e}"),
                    },
                    _ => match sink.crash() {
                        Ok(()) => "crash ok".into(),
                        Err(e) => format!("crash err {e}"),
                    },
                }
            }
            _ => "unknown".into(),
        }
    }

    fn state(&self) -> Option<String> {
        if self.files {
            return None;
        }
        Some(if self.sink.is_some() {
            let device = self.device.borrow();
            let stats = device.stats();
            format!(
                "  open ops={} writes={} syncs={} crashed={}",
                stats.ops,
                stats.writes,
                stats.syncs,
                device.crashed()
            )
        } else {
            let mut device = self.device.borrow().crash(CrashChoice::KeepUnsynced);
            let mut line = String::from("  closed");
            for (name, file) in [("data", FileId::Data), ("wal", FileId::Wal)] {
                match device.len(file) {
                    Ok(length) => {
                        let mut bytes = vec![0; length as usize];
                        match device.read_at(file, 0, &mut bytes) {
                            Ok(()) => write!(line, " {name}={length}:{}", fnv(&bytes)).unwrap(),
                            Err(_) => write!(line, " {name}={length}:-").unwrap(),
                        }
                    }
                    Err(_) => write!(line, " {name}=-").unwrap(),
                }
            }
            line
        })
    }

    fn line(&mut self, text: &str, number: u64, out: &mut String) {
        let words: Vec<&str> = text.split(' ').filter(|w| !w.is_empty()).collect();
        let result = self.call(&words);
        writeln!(out, "{number} {result}").unwrap();
        if let Some(state) = self.state() {
            writeln!(out, "{state}").unwrap();
        }
    }
}

/// `Db::open` takes the device; the script's copy stays shared with it.
trait CloneShared {
    fn clone_shared(&self) -> Medium;
}
impl CloneShared for Rc<RefCell<SimDevice>> {
    fn clone_shared(&self) -> Medium {
        Medium::Sim(self.clone())
    }
}

fn transcript(script: &str, directory: &Path) -> String {
    let mut interpreter = Interpreter::new(directory.to_path_buf());
    let mut out = String::new();
    let mut number = 0;
    for line in script.lines().filter(|l| !l.trim().is_empty()) {
        number += 1;
        interpreter.line(line, number, &mut out);
    }
    out
}

/// `bench COMMITS ROWS`: one delta of ROWS one-column rows per commit.
fn bench(sink: &mut QuarrySink<Medium>, commits: u64, rows: u64) -> String {
    for epoch in 1..=commits {
        let entries: Vec<(Row, i64)> = (0..rows).map(|row| (vec![row as i64], 1)).collect();
        let record = CommitRecord {
            fingerprint: [BENCH_FINGERPRINT; 32],
            after_epoch: epoch,
            workers: BENCH_WORKERS,
            global: object(&[epoch as u8; 32]),
        };
        let delta = ZSet::consolidate(1, &entries, Limits::default()).unwrap();
        if let Err(e) = sink.commit(&record, &[(epoch, delta)]) {
            return format!("bench err {e}");
        }
    }
    "bench ok".into()
}

// ---- scripts -----------------------------------------------------------------

/// A digest of one repeated byte, in hex.
fn digest(byte: u64) -> String {
    hex(&[byte as u8; 32])
}

/// One commit's delta for an epoch: its width and its rows with weights.
type Delta = (u64, usize, Vec<(Vec<i64>, i64)>);

fn commit_line(
    fingerprint: u64,
    after: u64,
    workers: u64,
    global: u64,
    deltas: &[Delta],
) -> String {
    let mut line = format!(
        "commit {} {after} {workers} {} {}",
        digest(fingerprint),
        digest(global),
        deltas.len()
    );
    for (epoch, width, rows) in deltas {
        write!(line, " {epoch} {width} {}", rows.len()).unwrap();
        for (row, weight) in rows {
            for cell in row {
                write!(line, " {cell}").unwrap();
            }
            write!(line, " {weight}").unwrap();
        }
    }
    line.push('\n');
    line
}

fn one_row(epoch: u64, row: &[i64], weight: i64) -> Delta {
    (epoch, row.len(), vec![(row.to_vec(), weight)])
}

/// `quarry_sink_recovers_across_repeated_checkpoints`.
fn repeated_checkpoints() -> String {
    let mut s = format!("reset\n{OPEN}\n");
    for epoch in 1..=24 {
        s += &commit_line(7, epoch, 2, epoch, &[one_row(epoch, &[epoch as i64, 2], 1)]);
        s += &commit_line(7, epoch - 1, 2, 0, &[]);
        s += "last\n";
    }
    s + "crash\nlast\noutputs\nclose\n"
}

/// `quarry_sink_commits_atomically_at_every_crash_point`, with the ordering
/// errors it checks first.
fn every_crash_point() -> String {
    let mut s = format!("reset\n{OPEN}\n");
    s += &commit_line(
        7,
        1,
        2,
        1,
        &[one_row(0, &[1, 2], 1), one_row(1, &[3, 4], -2)],
    );
    s += &commit_line(7, 0, 2, 2, &[]);
    s += &commit_line(7, 3, 2, 2, &[(1, 2, vec![])]);
    s += &commit_line(9, 3, 2, 2, &[]);
    s += "close\npowercut lose 0\nsave\n";
    let next = commit_line(
        7,
        3,
        2,
        3,
        &[
            (2, 2, vec![(vec![5, 6], 1), (vec![7, 8], 1)]),
            one_row(3, &[1, 2], -1),
        ],
    );
    for ops in 0..CRASH_POINTS {
        for choice in ["lose", "keep"] {
            write!(
                s,
                "restore\narm {ops}\n{OPEN}\n{next}close\npowercut {choice} 0\n"
            )
            .unwrap();
            write!(s, "{OPEN}\noutputs\nlast\nclose\n").unwrap();
        }
    }
    s
}

/// `quarry_sink_keeps_empty_epoch_deltas` and the calls of a run over files
/// that is closed and reopened by a new process.
fn empty_deltas_and_files() -> String {
    let deltas = [(0, 2, vec![]), one_row(1, &[1, 2], 1), (2, 3, vec![])];
    let mut s = format!("reset\n{OPEN}\n");
    s += &commit_line(7, 2, 2, 1, &deltas);
    s += &format!("outputs\nclose\npowercut lose 0\n{OPEN}\noutputs\nclose\n");
    s += &format!("files\n{OPEN}\n");
    s += &commit_line(
        7,
        4,
        2,
        1,
        &[one_row(0, &[1, 2], 1), one_row(4, &[3, 4], 2)],
    );
    s += &format!("crash\nlast\noutputs\nclose\n{OPEN}\n");
    s += &commit_line(
        7,
        8,
        3,
        2,
        &[one_row(5, &[5, 6], -1), one_row(8, &[7, 8], 1)],
    );
    s + "outputs\nclose\n"
}

fn little(value: u64) -> [u8; 8] {
    value.to_le_bytes()
}

fn commit_record_bytes(after: u64) -> Vec<u8> {
    let mut b = vec![RECORD_TAG];
    b.extend_from_slice(&RECORD_VERSION.to_le_bytes());
    b.extend_from_slice(&[7; 32]);
    b.extend_from_slice(&little(after));
    b.extend_from_slice(&2u32.to_le_bytes());
    b.extend_from_slice(&[8; 32]);
    b
}

fn epoch_bytes(epoch: u64, width: u32) -> Vec<u8> {
    let mut b = vec![EPOCH_TAG];
    b.extend_from_slice(&little(epoch));
    b.extend_from_slice(&width.to_le_bytes());
    b
}

fn output_bytes(epoch: u64, weight: i64, row: &[i64]) -> Vec<u8> {
    let mut b = vec![OUTPUT_TAG];
    b.extend_from_slice(&little(epoch));
    b.extend_from_slice(&weight.to_le_bytes());
    b.extend_from_slice(&(row.len() as u32).to_le_bytes());
    for cell in row {
        b.extend_from_slice(&cell.to_le_bytes());
    }
    b
}

/// Stores records no sink writes, so every recovery and output error shows.
fn foreign_stores() -> String {
    let mut bad_version = commit_record_bytes(3);
    bad_version[1] = 9;
    let stores: Vec<Vec<Vec<u8>>> = vec![
        vec![commit_record_bytes(3), commit_record_bytes(4)],
        vec![epoch_bytes(1, 1)],
        vec![commit_record_bytes(1), epoch_bytes(2, 1)],
        vec![
            commit_record_bytes(2),
            epoch_bytes(1, 1),
            output_bytes(1, 1, &[1, 2]),
        ],
        vec![commit_record_bytes(2), output_bytes(1, 1, &[1])],
        vec![commit_record_bytes(2), epoch_bytes(1, 1), epoch_bytes(1, 1)],
        vec![vec![0]],
        vec![bad_version],
        vec![commit_record_bytes(2), vec![EPOCH_TAG, 0]],
        vec![
            commit_record_bytes(2),
            epoch_bytes(1, 1),
            output_bytes(1, 0, &[1]),
        ],
        vec![
            commit_record_bytes(2),
            epoch_bytes(1, 40),
            output_bytes(1, 1, &[1; 40]),
        ],
        // Two output rows whose weights overflow when consolidated.
        vec![
            commit_record_bytes(2),
            epoch_bytes(1, 1),
            output_bytes(1, i64::MAX, &[1]),
            output_bytes(1, i64::MAX, &[1]),
        ],
        // Rows that cancel, and epochs stored out of order and past u63.
        vec![
            output_bytes(u64::MAX, 1, &[3]),
            output_bytes(1, -1, &[2]),
            output_bytes(1, 1, &[2]),
            epoch_bytes(u64::MAX, 1),
            epoch_bytes(1, 1),
            commit_record_bytes(u64::MAX),
        ],
    ];
    let mut s = String::new();
    for records in stores {
        s += "reset\nseed";
        for record in records {
            s += " ";
            s += &hex(&record);
        }
        s += &format!("\n{OPEN}\noutputs\nlast\n");
        s += &commit_line(7, u64::MAX, 1, 1, &[]);
        s += "outputs\nclose\n";
    }
    s
}

/// Rows that cannot be stored, full stores and limits outside their ranges.
fn limits_and_full_stores() -> String {
    let wide = 2050;
    let mut s = String::from("reset\nopen 16 4096 67108864 16 4096\n");
    s += &commit_line(7, 1, 2, 1, &[(1, wide, vec![(vec![5; wide], 1)])]);
    s += "last\noutputs\n";
    s += &commit_line(7, 1, 2, 1, &[one_row(1, &[1, 2], 1)]);
    s += "close\n";
    // Pages evicted from a two-frame pool and not yet synced when a commit
    // fails and the sink crashes.
    let big = |epoch: u64, rows: i64| {
        (
            epoch,
            BIG_ROW,
            (0..rows).map(|i| (vec![i; BIG_ROW], 1)).collect(),
        )
    };
    s += "reset\nopen 2 4096 67108864 16 4096\n";
    s += &commit_line(7, 1, 2, 1, &[big(1, 6)]);
    s += &commit_line(
        7,
        3,
        2,
        1,
        &[big(2, 6), (3, wide, vec![(vec![5; wide], 1)])],
    );
    s += "crash\nlast\noutputs\nclose\n";
    // More than the smallest log holds.
    s += "reset\nopen 4 4096 65536 1 4096\n";
    s += &commit_line(7, 1, 2, 1, &[big(1, 8)]);
    s += "last\ncrash\noutputs\nclose\n";
    // One page, then a log at its smallest.
    for open in ["open 2 1 67108864 4 8", "open 4 4096 65536 1 8"] {
        s += &format!("reset\n{open}\n");
        for epoch in 1..=RECORD_STORE_LIMIT {
            let rows: Vec<(Vec<i64>, i64)> = (0..12).map(|i| (vec![i; 8], 1)).collect();
            s += &commit_line(7, epoch, 1, 1, &[(epoch, 8, rows)]);
        }
        s += &format!("last\noutputs\ncrash\nlast\noutputs\nclose\n{open}\noutputs\nclose\n");
    }
    for open in [
        "open 1 4096 67108864 16 8",
        "open 16 0 67108864 16 8",
        "open 16 4096 100 16 8",
        "open 16 4096 67108864 100 8",
    ] {
        s += &format!(
            "reset\n{open}\nlast\ncommit {} 1 1 {} 0\n",
            digest(7),
            digest(1)
        );
    }
    s
}

/// Calls in any order with random deltas, limits, crashes and power cuts.
fn random_script(seed: u64) -> String {
    let mut rng = Rng(seed);
    let mut s = String::from(if rng.percent(10) {
        "files\n"
    } else {
        "reset\n"
    });
    let mut after = 0;
    for _ in 0..RANDOM_STEPS {
        match rng.range(0, 99) {
            0..=14 => {
                let pool = rng.range(2, 8);
                let pages = if rng.percent(70) {
                    4096
                } else {
                    rng.range(1, 6)
                };
                let wal = [65_536, 131_072, 1_048_576, 67_108_864][rng.range(0, 3) as usize];
                let columns = if rng.percent(90) { 8 } else { rng.range(1, 2) };
                writeln!(s, "open {pool} {pages} {wal} {} {columns}", rng.range(1, 4)).unwrap();
            }
            15..=59 => {
                let fingerprint = if rng.percent(92) { 7 } else { 9 };
                let mut epoch = after;
                let mut deltas = Vec::new();
                for _ in 0..rng.range(0, 3) {
                    epoch = if rng.percent(92) {
                        epoch + rng.range(1, 3)
                    } else {
                        epoch.saturating_sub(rng.range(0, 2))
                    };
                    let width = rng.range(0, 3) as usize;
                    let count = if rng.percent(8) {
                        rng.range(20, 60)
                    } else {
                        rng.range(0, 3)
                    };
                    let mut rows = std::collections::BTreeMap::new();
                    for _ in 0..count {
                        let row: Vec<i64> = (0..width)
                            .map(|_| {
                                if rng.percent(85) {
                                    rng.range(0, 50) as i64 - 25
                                } else {
                                    rng.next() as i64
                                }
                            })
                            .collect();
                        let weight = if rng.percent(10) {
                            i64::MIN
                        } else {
                            rng.range(1, 3) as i64
                        };
                        rows.insert(row, weight);
                    }
                    deltas.push((epoch, width, rows.into_iter().collect::<Vec<_>>()));
                }
                let next = if rng.percent(90) {
                    epoch + rng.range(0, 1)
                } else {
                    rng.range(0, after + 1)
                };
                s += &commit_line(fingerprint, next, rng.range(1, 4), rng.range(0, 3), &deltas);
                after = after.max(next);
            }
            60..=66 => s += "last\n",
            67..=74 => s += "outputs\n",
            75..=78 => s += "crash\n",
            79..=86 => s += "close\n",
            87..=92 => writeln!(s, "arm {}", rng.range(0, 30)).unwrap(),
            93..=97 => {
                let choice = ["lose", "keep", "subset"][rng.range(0, 2) as usize];
                writeln!(s, "powercut {choice} {}", rng.next() % 1000).unwrap();
            }
            _ => s += "save\nrestore\n",
        }
    }
    s + "close\n"
}

// ---- the cluster's calls -----------------------------------------------------

/// A sink that notes every call a cluster makes of it as a script line.
struct Recording {
    inner: QuarrySink<SimDevice>,
    script: String,
}

impl CommitSink for Recording {
    fn last_commit(&mut self) -> Result<Option<CommitRecord>, Error> {
        self.script += "last\n";
        self.inner.last_commit()
    }
    fn commit(&mut self, record: &CommitRecord, outputs: &[(u64, ZSet)]) -> Result<(), Error> {
        write!(
            self.script,
            "commit {} {} {} {} {}",
            hex(&record.fingerprint),
            record.after_epoch,
            record.workers,
            hex(record.global.digest.as_bytes()),
            outputs.len()
        )
        .unwrap();
        for (epoch, delta) in outputs {
            write!(self.script, " {epoch} {} {}", delta.width(), delta.len()).unwrap();
            for (row, weight) in delta.entries() {
                for cell in row {
                    write!(self.script, " {cell}").unwrap();
                }
                write!(self.script, " {weight}").unwrap();
            }
        }
        self.script.push('\n');
        self.inner.commit(record, outputs)
    }
    fn crash(&mut self) -> Result<(), Error> {
        self.script += "crash\n";
        self.inner.crash()
    }
    fn outputs(&mut self) -> Result<Vec<(u64, ZSet)>, Error> {
        self.script += "outputs\n";
        self.inner.outputs()
    }
}

fn set(rows: &[(&[i64], i64)]) -> ZSet {
    let rows: Vec<_> = rows.iter().map(|(r, w)| (r.to_vec(), *w)).collect();
    ZSet::consolidate(2, &rows, Limits::default()).unwrap()
}

fn tick(e: i64) -> TickInput {
    TickInput {
        deltas: vec![
            set(&[(&[e % 5, e * 3], 1), (&[(e + 1) % 5, e], 1)]),
            if e < 2 {
                set(&[(&[e % 5, 7], 1), (&[(e + 2) % 5, 8], 1)])
            } else {
                set(&[])
            },
        ],
    }
}

/// The calls of `cluster_over_a_quarry_sink_survives_faults_at_many_steps`.
fn cluster_calls(directory: &Path) -> String {
    let mut builder = CircuitBuilder::new(Limits::default()).unwrap();
    let x = builder.input(2).unwrap();
    let y = builder.input(2).unwrap();
    let joined = builder.equijoin(x, y, 0, 0).unwrap();
    let circuit = builder.finish(joined).unwrap();
    let store = Store::open(directory.join("cas")).unwrap();
    let ticks: Vec<TickInput> = (0..6).map(tick).collect();
    let config = ClusterConfig {
        seed: 8,
        mode: CheckpointMode::Unaligned,
        ..ClusterConfig::new(3, vec![1, 0])
    };
    let recording = || Recording {
        inner: QuarrySink::open(SimDevice::new(), DbLimits::default(), Limits::default())
            .unwrap()
            .0,
        script: String::new(),
    };
    let base = run_cluster_with(&circuit, &ticks, &mut recording(), &store, &config, &[]).unwrap();
    let mut script = String::new();
    for step in (1..base.steps).step_by(12) {
        for fault in [
            Fault::cluster(step),
            Fault::coordinator(step),
            Fault::worker(step, (step % 3) as usize),
        ] {
            let mut sink = recording();
            run_cluster_with(&circuit, &ticks, &mut sink, &store, &config, &[fault])
                .unwrap_or_else(|e| panic!("{fault:?}: {e}"));
            write!(script, "reset\n{OPEN}\n{}outputs\nclose\n", sink.script).unwrap();
        }
    }
    script
}

fn recorded_script() -> String {
    [
        repeated_checkpoints(),
        every_crash_point(),
        empty_deltas_and_files(),
        foreign_stores(),
        limits_and_full_stores(),
    ]
    .concat()
}

// ---- the tests ---------------------------------------------------------------

/// The repository root: the test runs in the crate (Cargo) or at the root of
/// its runfiles (Bazel).
fn program() -> PathBuf {
    for base in [
        PathBuf::from("."),
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../.."),
    ] {
        let dir = base.join(PROGRAM);
        if dir.is_dir() {
            return std::fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {PROGRAM} beside the test")
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("flux-quarry-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_recorded_transcript_is_what_the_rust_sink_does() {
    let dir = scratch("recorded");
    let script = recorded_script();
    let expected = transcript(&script, &dir.join("files"));
    // Every error the sink can report without a broken disk shows.
    for wording in [
        "sink offset regression",
        "sink output epoch",
        "sink belongs to another circuit",
        "sink crashed",
        "sink full",
        "sink record",
        "sink epoch",
        "sink output",
        "sink row bytes",
        "sink record tag",
        "sink has two commit records",
        "sink epoch named twice",
        "sink outputs without a record",
        "sink output after its record",
        "sink output width",
        "Overflow",
    ] {
        assert!(expected.contains(wording), "no case reaches {wording:?}");
    }
    let data = program();
    if std::env::var_os(BLESS_ENV).is_some() {
        std::fs::write(data.join(RECORDED_SCRIPT), &script).unwrap();
        std::fs::write(data.join(RECORDED_TRANSCRIPT), &expected).unwrap();
    }
    assert_eq!(
        std::fs::read_to_string(data.join(RECORDED_SCRIPT)).unwrap(),
        script,
        "the recorded script is stale: rerun with {BLESS_ENV}=1"
    );
    assert_eq!(
        std::fs::read_to_string(data.join(RECORDED_TRANSCRIPT)).unwrap(),
        expected,
        "the recorded transcript is stale: rerun with {BLESS_ENV}=1"
    );
    let _ = std::fs::remove_dir_all(&dir);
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
        .ok_or_else(|| format!("set {COMPILER_ENV} or put vesper on PATH"))
}

fn compare(program: &Path, scripts: &[(String, String)], dir: &Path) {
    let files = dir.join("vesper-files");
    let rust_files = dir.join("rust-files");
    for (name, script) in scripts {
        let path = dir.join("script.txt");
        std::fs::write(&path, script).unwrap();
        let expected = transcript(script, &rust_files);
        let mut command = Command::new(program);
        command.arg(&path);
        if script.starts_with("files\n") {
            command.arg(&files);
        }
        let output = command.output().unwrap();
        assert!(
            output.status.success(),
            "{name}: {}",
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
                "{name}: transcripts differ at line {line}\nvesper: {:?}\nrust:   {:?}",
                got.lines().nth(line),
                expected.lines().nth(line)
            );
        }
    }
}

#[test]
fn the_vesper_sink_matches_the_rust_sink() {
    let compiler = match compiler() {
        Ok(path) => path,
        Err(why) => {
            assert!(
                std::env::var_os("TEST_SRCDIR").is_none(),
                "no shipped compiler under Bazel: {why}"
            );
            eprintln!("skipped: {why}");
            return;
        }
    };
    let dir = scratch("compare");
    let binary = dir.join(format!("flux-quarry{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(compiler)
        .arg("build")
        .arg(program())
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build {PROGRAM}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let replay = Command::new(&binary).output().unwrap();
    assert!(
        replay.status.success(),
        "replay: {}",
        String::from_utf8_lossy(&replay.stdout)
    );
    // A file script's directory is named once, so it runs on its own.
    let mut scripts = vec![("cluster".to_string(), cluster_calls(&dir))];
    let mut total = 0;
    for n in 0..RANDOM_SCRIPTS {
        let seed = n * SEED_STRIDE + 1;
        let script = random_script(seed);
        total += script.lines().count();
        scripts.push((format!("seed {seed}"), script));
    }
    compare(&binary, &scripts, &dir);
    println!(
        "differential differences=0 scripts={} calls={total}",
        scripts.len()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// The sink's commits, a crash with recovery and a read of every output, on
/// the simulated device and over files: Rust (in process) against Vesper (the
/// program, so its time includes starting it), in ABBA order.
#[test]
#[ignore = "manual ABBA timing in an optimized build"]
fn sink_abba() {
    const SAMPLES: usize = 9;
    const COMMITS: u64 = 256;
    const ROWS: u64 = 8;
    let dir = scratch("abba");
    let binary = dir.join(format!("flux-quarry{}", std::env::consts::EXE_SUFFIX));
    let built = Command::new(compiler().unwrap())
        .arg("build")
        .arg(program())
        .arg("-o")
        .arg(&binary)
        .output()
        .unwrap();
    assert!(built.status.success());
    let body = format!("{OPEN}\nbench {COMMITS} {ROWS}\ncrash\nlast\noutputs\nclose\n");
    for (medium, script) in [
        ("simulated", format!("reset\n{body}")),
        ("files", format!("files\n{body}")),
    ] {
        let path = dir.join("bench.txt");
        std::fs::write(&path, &script).unwrap();
        let rust = || {
            let start = std::time::Instant::now();
            let text = transcript(&script, &dir.join("rust-files"));
            (start.elapsed().as_secs_f64(), text)
        };
        let vesper = || {
            let mut command = Command::new(&binary);
            command.arg(&path);
            if medium == "files" {
                command.arg(dir.join("vesper-files"));
            }
            let start = std::time::Instant::now();
            let output = command.output().unwrap();
            let elapsed = start.elapsed().as_secs_f64();
            (elapsed, String::from_utf8(output.stdout).unwrap())
        };
        let mut ratios = [0.0; SAMPLES];
        let mut pairs = Vec::new();
        for ratio in &mut ratios {
            let (a, expected) = rust();
            let (b, first) = vesper();
            let (b2, second) = vesper();
            let (a2, _) = rust();
            assert_eq!(first, expected);
            assert_eq!(second, expected);
            *ratio = (b + b2) / (a + a2);
            pairs.push(format!("{:.0}:{:.0}", (a + a2) * 500.0, (b + b2) * 500.0));
        }
        ratios.sort_by(f64::total_cmp);
        println!(
            "flip-gate pairs sink-{medium} (ms Rust:Vesper) {}",
            pairs.join(" ")
        );
        println!(
            "sink {medium}: {COMMITS} commits of {ROWS} rows, Vesper/Rust median {:.3}x",
            ratios[SAMPLES / 2]
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}
