//! The Vesper durable store (`@vesper/quarry-durable`) against the Rust `Db`
//! over the simulated device.
//!
//! A script of operations (the language of
//! `packages/vesper-quarry-durable-probe`) is run on the Rust store while it is
//! built, then the Vesper probe runs the finished script. The transcript (the
//! result of each operation, the recovery report of each open, the store's
//! statistics and the device's lengths and counters after each operation, and
//! the final files) must be equal. The scripts open stores with small buffer
//! pools, page counts and logs, so eviction, the log limit and the page limit
//! are reached; they crash the device at counted operations, drop the store
//! and keep, lose or tear unsynced writes, corrupt files and reopen, so redo,
//! undo, page images and every corruption check run.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::cell::RefCell;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::rc::Rc;
use vesper_quarry::device::{CrashChoice, Device, DeviceError, FileId, SimDevice};
use vesper_quarry::durable::{Db, DbLimits, RecordId, Txn};

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-durable-probe";
const SCRIPTS: u64 = 120;
const STEPS: u64 = 70;
const SEED_STRIDE: u64 = 7919;
const PATTERN_STRIDE: u64 = 31;
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_SHIFT_1: u32 = 30;
const SPLITMIX_MUL_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_SHIFT_2: u32 = 27;
const SPLITMIX_MUL_2: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX_SHIFT_3: u32 = 31;
/// The operations the generator picks among.
const CHOICES: u64 = 100;
const MAX_SEED: u64 = 1_000;
const MAX_CRASH_OPS: u64 = 14;
const MAX_TEAR: u64 = 300;
const PAGE_SIZE: u64 = 16_384;
/// Percent of the targets that name a record the script inserted.
const KNOWN_TARGET_PERCENT: u64 = 85;
/// Percent of the opens that use limits outside the allowed ranges.
const INVALID_LIMIT_PERCENT: u64 = 3;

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
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        let dir = base.join(PROBE);
        if dir.is_dir() {
            return std::fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {PROBE} beside the test")
}

/// The simulated device, shared so the script can crash and corrupt it while
/// a store is open or after a failed open.
#[derive(Clone, Default)]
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

fn fold_byte(hash: u64, byte: u8) -> u64 {
    (hash ^ u64::from(byte)).wrapping_mul(FNV_PRIME)
}

/// FNV-1a over `bytes`.
fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |h, &b| fold_byte(h, b))
}

/// FNV-1a over the eight little-endian bytes of `value`.
fn fold_word(hash: u64, value: u64) -> u64 {
    value
        .to_le_bytes()
        .iter()
        .fold(hash, |h, &b| fold_byte(h, b))
}

/// Byte `i` is `seed + 31 * i`.
fn pattern(count: u64, seed: u64) -> Vec<u8> {
    (0..count)
        .map(|i| (seed.wrapping_add(PATTERN_STRIDE.wrapping_mul(i)) & 0xff) as u8)
        .collect()
}

fn file_word(file: FileId) -> &'static str {
    match file {
        FileId::Data => "data",
        FileId::Wal => "wal",
    }
}

fn list(values: &[u64]) -> String {
    if values.is_empty() {
        return "-".to_string();
    }
    values
        .iter()
        .map(u64::to_string)
        .collect::<Vec<_>>()
        .join(",")
}

/// The Rust store, its device and the transcript of the script so far.
struct Run {
    device: Shared,
    db: Option<Db<Shared>>,
    txns: Vec<Txn>,
    /// Records the script inserted, in order.
    ids: Vec<(u64, u64)>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new() -> Self {
        let mut run = Self {
            device: Shared::default(),
            db: None,
            txns: Vec::new(),
            ids: Vec::new(),
            script: String::new(),
            transcript: "0 new ok\n".to_string(),
            steps: 0,
        };
        run.state();
        run
    }

    fn length(&self, file: FileId) -> String {
        self.device
            .0
            .borrow_mut()
            .len(file)
            .map_or_else(|_| "?".to_string(), |n| n.to_string())
    }

    fn state(&mut self) {
        let mut line = "state".to_string();
        if let Some(db) = &self.db {
            let s = db.stats();
            write!(
                line,
                " pages={} resident={} pinned={} wal_bytes={} wal_reserved={} next_lsn={} \
                 durable_lsn={} evictions={} page_writes={} active={} poisoned={} leaked={}",
                s.pages,
                s.resident,
                s.pinned,
                s.wal_bytes,
                s.wal_reserved,
                s.next_lsn,
                s.durable_lsn,
                s.evictions,
                s.page_writes,
                s.active_txns,
                db.poisoned(),
                db.leaked_txns(),
            )
            .unwrap();
        } else {
            line.push_str(" closed");
        }
        let (stats, crashed, data, wal) = {
            let device = self.device.0.borrow();
            (
                device.stats(),
                device.crashed(),
                device.pending(FileId::Data),
                device.pending(FileId::Wal),
            )
        };
        write!(
            line,
            " data={} wal={} ops={} writes={} syncs={} crashed={crashed} pend_data={data} pend_wal={wal}",
            self.length(FileId::Data),
            self.length(FileId::Wal),
            stats.ops,
            stats.writes,
            stats.syncs,
        )
        .unwrap();
        self.transcript.push_str(&line);
        self.transcript.push('\n');
    }

    fn put(&mut self, text: &str) {
        self.transcript.push_str(text);
    }

    fn failure(&mut self, e: &vesper_quarry::durable::DbError) {
        writeln!(self.transcript, " err {e}").unwrap();
    }

    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let words: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| words[i].parse::<u64>().unwrap();
        match words[0] {
            "open" => self.open(&words),
            "crash_after" => {
                self.device.0.borrow_mut().crash_after(num(1));
                self.put("crash_after ok\n");
            }
            "crash" | "tear" => {
                self.db = None;
                self.txns.clear();
                let medium = if words[0] == "tear" {
                    let file = if words[1] == "data" {
                        FileId::Data
                    } else {
                        FileId::Wal
                    };
                    self.put("tear ok\n");
                    self.device.0.borrow().crash_tearing(file, num(2) as usize)
                } else {
                    let choice = match words[1] {
                        "keep" => CrashChoice::KeepUnsynced,
                        "subset" => CrashChoice::Subset { seed: num(2) },
                        _ => CrashChoice::LoseUnsynced,
                    };
                    self.put("crash ok\n");
                    self.device.0.borrow().crash(choice)
                };
                *self.device.0.borrow_mut() = medium;
            }
            "corrupt" => {
                self.put("corrupt");
                if self.db.is_some() {
                    self.put(" busy\n");
                } else {
                    let file = if words[1] == "data" {
                        FileId::Data
                    } else {
                        FileId::Wal
                    };
                    self.device
                        .0
                        .borrow_mut()
                        .corrupt(file, num(2), num(3) as u8);
                    self.put(" ok\n");
                }
            }
            _ if self.db.is_none() => self.put("closed\n"),
            "begin" => {
                self.put("begin");
                let result = self.db.as_mut().unwrap().begin();
                match result {
                    Ok(txn) => {
                        writeln!(self.transcript, " ok t={} id={}", self.txns.len(), txn.id())
                            .unwrap();
                        self.txns.push(txn);
                    }
                    Err(e) => self.failure(&e),
                }
            }
            "insert" => {
                self.put("insert");
                let t = num(1) as usize;
                let value = pattern(num(2), num(3));
                let result = self.db.as_mut().unwrap().insert(&mut self.txns[t], &value);
                match result {
                    Ok(id) => {
                        writeln!(self.transcript, " ok page={} slot={}", id.page, id.slot).unwrap();
                        self.ids.push((id.page, u64::from(id.slot)));
                    }
                    Err(e) => self.failure(&e),
                }
            }
            "update" => {
                self.put("update");
                let id = RecordId {
                    page: num(2),
                    slot: num(3) as u16,
                };
                let value = pattern(num(4), num(5));
                let result =
                    self.db
                        .as_mut()
                        .unwrap()
                        .update(&mut self.txns[num(1) as usize], id, &value);
                self.done(result);
            }
            "delete" => {
                self.put("delete");
                let id = RecordId {
                    page: num(2),
                    slot: num(3) as u16,
                };
                let result = self
                    .db
                    .as_mut()
                    .unwrap()
                    .delete(&mut self.txns[num(1) as usize], id);
                self.done(result);
            }
            "get" => {
                self.put("get");
                let id = RecordId {
                    page: num(2),
                    slot: num(3) as u16,
                };
                let result = if words[1] == "n" {
                    self.db.as_mut().unwrap().get(None, id)
                } else {
                    self.db
                        .as_mut()
                        .unwrap()
                        .get(Some(&self.txns[num(1) as usize]), id)
                };
                match result {
                    Ok(Some(bytes)) => writeln!(
                        self.transcript,
                        " ok len={} hash={}",
                        bytes.len(),
                        fingerprint(&bytes)
                    )
                    .unwrap(),
                    Ok(None) => self.put(" ok none\n"),
                    Err(e) => self.failure(&e),
                }
            }
            "scan" => {
                self.put("scan");
                match self.db.as_mut().unwrap().scan() {
                    Ok(rows) => {
                        let mut hash = FNV_OFFSET;
                        for (id, value) in &rows {
                            hash = fold_word(hash, id.page);
                            hash = fold_word(hash, u64::from(id.slot));
                            hash = fold_word(hash, value.len() as u64);
                            hash = value.iter().fold(hash, |h, &b| fold_byte(h, b));
                        }
                        writeln!(self.transcript, " ok rows={} hash={hash}", rows.len()).unwrap();
                    }
                    Err(e) => self.failure(&e),
                }
            }
            "checkpoint" => {
                self.put("checkpoint");
                let result = self.db.as_mut().unwrap().checkpoint();
                self.done(result);
            }
            "close" => {
                self.put("close");
                let db = self.db.take().unwrap();
                self.txns.clear();
                match db.close() {
                    Ok(_) => self.put(" ok\n"),
                    Err(e) => self.failure(&e),
                }
            }
            "commit" => {
                self.put("commit");
                let txn = self.txns.remove(num(1) as usize);
                match self.db.as_mut().unwrap().commit(txn) {
                    Ok(lsn) => writeln!(self.transcript, " ok lsn={lsn}").unwrap(),
                    Err(e) => self.failure(&e),
                }
            }
            "abort" => {
                self.put("abort");
                let txn = self.txns.remove(num(1) as usize);
                let result = self.db.as_mut().unwrap().abort(txn);
                self.done(result);
            }
            "leak" => {
                self.put("leak");
                drop(self.txns.remove(num(1) as usize));
                self.put(" ok\n");
            }
            other => panic!("unknown operation {other}"),
        }
        self.state();
    }

    fn done(&mut self, result: Result<(), vesper_quarry::durable::DbError>) {
        match result {
            Ok(()) => self.put(" ok\n"),
            Err(e) => self.failure(&e),
        }
    }

    fn open(&mut self, words: &[&str]) {
        self.put("open");
        if self.db.is_some() {
            self.put(" busy\n");
            return;
        }
        let num = |i: usize| words[i].parse::<u64>().unwrap();
        let limits = DbLimits {
            pool_frames: num(1) as usize,
            max_pages: num(2),
            max_wal_bytes: num(3),
            max_active_txns: num(4) as usize,
        };
        match Db::open(self.device.clone(), limits) {
            Ok((db, report)) => {
                writeln!(
                    self.transcript,
                    " ok created={} base={} records={} tail={} images={} redone={} skipped={} \
                     committed={} rolled={} compensations={}",
                    report.created,
                    report.base_lsn,
                    report.records,
                    report
                        .tail
                        .map_or_else(|| "none".to_string(), |t| format!("{t:?}")),
                    report.images_restored,
                    report.redone,
                    report.skipped,
                    list(&report.committed),
                    list(&report.rolled_back),
                    report.compensations,
                )
                .unwrap();
                self.db = Some(db);
            }
            Err(e) => self.failure(&e),
        }
    }

    fn finish(mut self) -> (String, String) {
        self.db = None;
        self.txns.clear();
        for file in [FileId::Data, FileId::Wal] {
            let mut device = self.device.clone();
            match device.len(file) {
                Ok(len) => {
                    let mut bytes = vec![0u8; len as usize];
                    match device.read_at(file, 0, &mut bytes) {
                        Ok(()) => writeln!(
                            self.transcript,
                            "file {} {len} {}",
                            file_word(file),
                            fingerprint(&bytes)
                        ),
                        Err(e) => writeln!(self.transcript, "file {} {e}", file_word(file)),
                    }
                }
                Err(e) => writeln!(self.transcript, "file {} {e}", file_word(file)),
            }
            .unwrap();
        }
        (self.script, self.transcript)
    }

    /// A record the script inserted, or (a few times) one that does not
    /// exist.
    fn target(&self, rng: &mut Rng) -> (u64, u64) {
        if !self.ids.is_empty() && rng.percent(KNOWN_TARGET_PERCENT) {
            return self.ids[rng.range(0, self.ids.len() as u64 - 1) as usize];
        }
        (rng.range(0, 6), rng.range(0, 9))
    }
}

/// A value length: mostly small, sometimes near a page.
fn length(rng: &mut Rng) -> u64 {
    match rng.range(0, 99) {
        0..=49 => rng.range(0, 60),
        50..=74 => rng.range(61, 800),
        75..=89 => rng.range(801, 4_000),
        90..=96 => rng.range(4_001, 16_347),
        _ => rng.range(16_348, 16_500),
    }
}

fn limits(rng: &mut Rng) -> String {
    if rng.percent(INVALID_LIMIT_PERCENT) {
        return match rng.range(0, 3) {
            0 => "1 4096 67108864 16".to_string(),
            1 => "16 0 67108864 16".to_string(),
            2 => "16 4096 1000 16".to_string(),
            _ => "16 4096 67108864 65".to_string(),
        };
    }
    let pool = if rng.percent(70) {
        rng.range(2, 6)
    } else {
        rng.range(7, 32)
    };
    let pages = if rng.percent(40) {
        rng.range(1, 12)
    } else {
        4096
    };
    let wal = match rng.range(0, 3) {
        0 => 65_536,
        1 => rng.range(65_536, 200_000),
        _ => 67_108_864,
    };
    let txns = if rng.percent(40) { rng.range(1, 4) } else { 16 };
    format!("{pool} {pages} {wal} {txns}")
}

fn choose(run: &Run, rng: &mut Rng) -> String {
    let file = if rng.range(0, 1) == 0 { "data" } else { "wal" };
    if run.db.is_none() {
        return match rng.range(0, 19) {
            0 => format!("crash_after {}", rng.range(0, MAX_CRASH_OPS)),
            1 => format!(
                "corrupt {file} {} {}",
                if file == "wal" {
                    rng.range(0, 64 + 300)
                } else {
                    rng.range(0, PAGE_SIZE + 300)
                },
                rng.range(1, 255)
            ),
            2 => format!(
                "crash {} {}",
                ["lose", "keep", "subset"][rng.range(0, 2) as usize],
                rng.range(0, MAX_SEED)
            ),
            _ => format!("open {}", limits(rng)),
        };
    }
    let live = run.txns.len() as u64;
    let some_txn = |rng: &mut Rng| rng.range(0, live - 1);
    let choice = rng.range(0, CHOICES - 1);
    if live == 0 && matches!(choice, 30..=70 | 86..=95) {
        return "begin".to_string();
    }
    match choice {
        0..=29 => "begin".to_string(),
        30..=51 => format!(
            "insert {} {} {}",
            some_txn(rng),
            length(rng),
            rng.range(0, 255)
        ),
        52..=63 => {
            let (page, slot) = run.target(rng);
            format!(
                "update {} {page} {slot} {} {}",
                some_txn(rng),
                length(rng),
                rng.range(0, 255)
            )
        }
        64..=70 => {
            let (page, slot) = run.target(rng);
            format!("delete {} {page} {slot}", some_txn(rng))
        }
        71..=79 => {
            let (page, slot) = run.target(rng);
            if live == 0 || rng.percent(40) {
                format!("get n {page} {slot}")
            } else {
                format!("get {} {page} {slot}", some_txn(rng))
            }
        }
        80..=82 => "scan".to_string(),
        83..=85 => "checkpoint".to_string(),
        86..=91 => format!("commit {}", some_txn(rng)),
        92..=94 => format!("abort {}", some_txn(rng)),
        95 => format!("leak {}", some_txn(rng)),
        96 => format!("crash_after {}", rng.range(0, MAX_CRASH_OPS)),
        97 => format!(
            "crash {} {}",
            ["lose", "keep", "subset"][rng.range(0, 2) as usize],
            rng.range(0, MAX_SEED)
        ),
        98 => format!("tear {file} {}", rng.range(0, MAX_TEAR)),
        _ => "close".to_string(),
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut rng = Rng(seed);
    let mut run = Run::new();
    for _ in 0..STEPS {
        let line = choose(&run, &mut rng);
        run.step(line);
    }
    run.finish()
}

#[test]
fn vesper_durable_matches_the_rust_store_on_scripts() {
    // The probe's system bindings are the Linux ones.
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the probe binds Linux system calls");
        return;
    }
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
    let base = std::env::var_os("TEST_TMPDIR")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir)
        .join(format!("quarry-vesper-durable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-durable-probe{}",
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
    for n in 0..SCRIPTS {
        let seed = n * SEED_STRIDE + 1;
        let (script, expected) = generate(seed);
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
    let _ = std::fs::remove_dir_all(&base);
}
