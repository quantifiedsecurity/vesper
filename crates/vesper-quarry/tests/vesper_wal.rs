//! The Vesper write-ahead log (`@vesper/quarry-wal`) against `Wal`.
//!
//! A script of log operations (the language of
//! `packages/vesper-quarry-wal-probe`) is run on the Rust log over `FsDevice`
//! while it is built, then the Vesper probe runs the finished script in a new
//! nested directory. The transcript (the result of each operation, the
//! counters of the log, the scans and the bytes of the log file at the end)
//! must be equal. The script appends every kind of record, flushes,
//! truncates, reserves and releases space, edits the file under the log
//! (torn tails, damaged frames and headers, exhausted counters), scans and
//! resumes, and decodes payloads.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_quarry::device::{Device, FileId, FsDevice};
use vesper_quarry::page::crc32c;
use vesper_quarry::wal::{scan, LogRecord, Scan, TailDefect, Wal};

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-wal-probe";
const CMD_COMMIT: &str = "commit";
const CMD_COMP: &str = "comp";
const CMD_CREATE: &str = "create";
const CMD_DECODE: &str = "decode";
const CMD_END: &str = "end";
const CMD_FLUSH: &str = "flush";
const CMD_FLUSHTO: &str = "flushto";
const CMD_HEADER: &str = "header";
const CMD_INSERT: &str = "insert";
const CMD_PAGEIMAGE: &str = "pageimage";
const CMD_RELEASE: &str = "release";
const CMD_RESERVE: &str = "reserve";
const CMD_RESUME: &str = "resume";
const CMD_SCAN: &str = "scan";
const CMD_SETLEN: &str = "setlen";
const CMD_TRUNCATE: &str = "truncate";
const CMD_UPDATE: &str = "update";
const CMD_WRITE: &str = "write";
const SCRIPTS: u64 = 120;
const STEPS: u64 = 60;
const SEED_STRIDE: u64 = 7919;
const PATTERN_STRIDE: u64 = 31;
const PAGE_BYTES: u64 = 16384;
const HEADER_SLOT: u64 = 32;
const HEADER_MAGIC: &[u8; 8] = b"QRYWAL01";
const HEADER_MAGIC_LEN: usize = HEADER_MAGIC.len();
const HEADER_SEQ_AT: usize = HEADER_MAGIC_LEN;
const HEADER_BASE_AT: usize = HEADER_SEQ_AT + WORD_BYTES;
const HEADER_CRC_AT: usize = HEADER_BASE_AT + WORD_BYTES;
const WORD_BYTES: usize = 8;
const CRC_BYTES: usize = 4;
const MAX_LOG_BYTES: [u64; 4] = [600, 4_000, 100_000, 1 << 40];
const MAX_SMALL_IMAGE: u64 = 90;
const MAX_ID: u64 = 6;
const MAX_SLOT: u64 = 70_000;
const MAX_FILE_OFFSET: u64 = 700;
const MAX_FILE_WRITE: u64 = 40;
const MAX_FILE_LENGTH: u64 = 900;
const OVERSIZE_IMAGE: u64 = 16_400;
const NEAR_END: u64 = u64::MAX - 1;
const CHOICES: u64 = 40;

const SPLITMIX_GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const SPLITMIX_SHIFT_1: u32 = 30;
const SPLITMIX_MUL_1: u64 = 0xBF58_476D_1CE4_E5B9;
const SPLITMIX_SHIFT_2: u32 = 27;
const SPLITMIX_MUL_2: u64 = 0x94D0_49BB_1331_11EB;
const SPLITMIX_SHIFT_3: u32 = 31;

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

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// `count` bytes: byte i is `seed + 31 * i`.
fn pattern(count: u64, seed: u64) -> Vec<u8> {
    (0..count)
        .map(|i| (seed.wrapping_add(PATTERN_STRIDE.wrapping_mul(i)) & 0xff) as u8)
        .collect()
}

/// A valid header slot.
fn header(seq: u64, base: u64) -> Vec<u8> {
    let mut h = vec![0u8; HEADER_SLOT as usize];
    h[..HEADER_MAGIC_LEN].copy_from_slice(HEADER_MAGIC);
    h[HEADER_SEQ_AT..HEADER_BASE_AT].copy_from_slice(&seq.to_le_bytes());
    h[HEADER_BASE_AT..HEADER_CRC_AT].copy_from_slice(&base.to_le_bytes());
    let crc = crc32c(&h[..HEADER_CRC_AT]);
    h[HEADER_CRC_AT..HEADER_CRC_AT + CRC_BYTES].copy_from_slice(&crc.to_le_bytes());
    h
}

fn kind_name(record: &LogRecord) -> &'static str {
    match record {
        LogRecord::PageImage { .. } => "PageImage",
        LogRecord::Insert { .. } => "Insert",
        LogRecord::Update { .. } => "Update",
        LogRecord::Compensation { .. } => "Compensation",
        LogRecord::Commit { .. } => "Commit",
        LogRecord::End { .. } => "End",
    }
}

/// `Kind txn=.. prev=.. page=.. slot=.. undo=.. first=.. second=..`.
fn record_text(record: &LogRecord) -> String {
    let (txn, prev, page, slot, undo, first, second): (u64, u64, u64, u64, u64, &[u8], &[u8]) =
        match record {
            LogRecord::PageImage { page, bytes } => (0, 0, *page, 0, 0, bytes, &[]),
            LogRecord::Insert {
                txn,
                prev,
                page,
                slot,
                after,
            } => (*txn, *prev, *page, u64::from(*slot), 0, after, &[]),
            LogRecord::Update {
                txn,
                prev,
                page,
                slot,
                before,
                after,
            } => (*txn, *prev, *page, u64::from(*slot), 0, before, after),
            LogRecord::Compensation {
                txn,
                prev,
                page,
                slot,
                image,
                undo_next,
            } => (*txn, *prev, *page, u64::from(*slot), *undo_next, image, &[]),
            LogRecord::Commit { txn, prev } | LogRecord::End { txn, prev } => {
                (*txn, *prev, 0, 0, 0, &[], &[])
            }
        };
    format!(
        "{} txn={txn} prev={prev} page={page} slot={slot} undo={undo} first={} second={}",
        kind_name(record),
        hex(first),
        hex(second)
    )
}

fn tail_name(defect: TailDefect) -> &'static str {
    match defect {
        TailDefect::TornHeader => "TornHeader",
        TailDefect::TornPayload => "TornPayload",
        TailDefect::Oversize => "Oversize",
        TailDefect::BadChecksum => "BadChecksum",
        TailDefect::OutOfSequence => "OutOfSequence",
    }
}

/// The Rust log and the transcript of the script so far.
struct Run {
    device: FsDevice,
    wal: Option<Wal>,
    last: Option<Scan>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new(dir: &Path) -> Self {
        let device = FsDevice::open(dir).unwrap();
        let mut run = Self {
            device,
            wal: None,
            last: None,
            script: String::new(),
            transcript: "0 open ok\n".to_string(),
            steps: 0,
        };
        run.length();
        run
    }

    fn length(&mut self) {
        let wal = self.device.len(FileId::Wal).unwrap();
        writeln!(self.transcript, "wal_len={wal}").unwrap();
    }

    fn state(&mut self) {
        match &self.wal {
            Some(w) => writeln!(
                self.transcript,
                "state next={} base={} durable={} used={} reserved={}",
                w.next_lsn(),
                w.base_lsn(),
                w.durable_lsn(),
                w.used(),
                w.reserved()
            ),
            None => writeln!(self.transcript, "state none"),
        }
        .unwrap();
    }

    fn outcome<T, E: std::fmt::Display>(&mut self, result: Result<T, E>, extra: String) {
        match result {
            Ok(_) => writeln!(self.transcript, " ok{extra}"),
            Err(e) => writeln!(self.transcript, " err {e}"),
        }
        .unwrap();
    }

    fn scan_text(&mut self, found: Option<&Scan>) {
        let Some(s) = found else {
            self.transcript.push_str(" ok none\n");
            return;
        };
        writeln!(
            self.transcript,
            " ok seq={} base={} records={} valid_end={} file_len={} tail={}",
            s.seq,
            s.base_lsn,
            s.records.len(),
            s.valid_end,
            s.file_len,
            s.tail.map_or("none", tail_name)
        )
        .unwrap();
        for (lsn, record) in &s.records {
            writeln!(self.transcript, "rec {lsn} {}", record_text(record)).unwrap();
        }
    }

    /// Runs one operation of the script language and records it.
    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| w[i].parse::<u64>().unwrap();
        let name = w[0];
        match name {
            CMD_CREATE => {
                write!(self.transcript, "{CMD_CREATE}").unwrap();
                let result = Wal::create(&mut self.device, num(1));
                match result {
                    Ok(wal) => {
                        self.wal = Some(wal);
                        self.transcript.push_str(" ok\n");
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            CMD_SCAN => {
                write!(self.transcript, "{CMD_SCAN}").unwrap();
                match scan(&mut self.device, num(1)) {
                    Ok(found) => {
                        self.scan_text(found.as_ref());
                        self.last = found;
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            CMD_RESUME => {
                write!(self.transcript, "{CMD_RESUME}").unwrap();
                match &self.last {
                    Some(s) => {
                        self.wal = Some(Wal::resume(s, num(1)));
                        self.transcript.push_str(" ok\n");
                    }
                    None => self.transcript.push_str(" err no scan\n"),
                }
            }
            CMD_DECODE => {
                write!(self.transcript, "{CMD_DECODE}").unwrap();
                let payload: Vec<u8> = (0..w.get(1).map_or(0, |h| h.len()) / 2)
                    .map(|i| u8::from_str_radix(&w[1][2 * i..2 * i + 2], 16).unwrap())
                    .collect();
                match LogRecord::decode(&payload) {
                    Ok(r) => writeln!(self.transcript, " ok {}", record_text(&r)).unwrap(),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            CMD_HEADER => {
                write!(self.transcript, "{CMD_HEADER}").unwrap();
                let result = self.device.write_at(
                    FileId::Wal,
                    num(1) * HEADER_SLOT,
                    &header(num(2), num(3)),
                );
                self.outcome(result, String::new());
            }
            CMD_WRITE => {
                write!(self.transcript, "{CMD_WRITE}").unwrap();
                let result = self
                    .device
                    .write_at(FileId::Wal, num(1), &pattern(num(2), num(3)));
                self.outcome(result, String::new());
            }
            CMD_SETLEN => {
                write!(self.transcript, "{CMD_SETLEN}").unwrap();
                let result = self.device.set_len(FileId::Wal, num(1));
                self.outcome(result, String::new());
            }
            _ => self.log_step(name, &w),
        }
        self.state();
        self.length();
    }

    /// The operations that need a log.
    fn log_step(&mut self, name: &str, w: &[&str]) {
        let num = |i: usize| w[i].parse::<u64>().unwrap();
        write!(self.transcript, "{name}").unwrap();
        let Some(wal) = self.wal.as_mut() else {
            self.transcript.push_str(" err no log\n");
            return;
        };
        let record = match name {
            CMD_PAGEIMAGE => Some(LogRecord::PageImage {
                page: num(1),
                bytes: pattern(num(3), num(2)),
            }),
            CMD_INSERT => Some(LogRecord::Insert {
                txn: num(1),
                prev: num(2),
                page: num(3),
                slot: num(4) as u16,
                after: pattern(num(6), num(5)),
            }),
            CMD_UPDATE => Some(LogRecord::Update {
                txn: num(1),
                prev: num(2),
                page: num(3),
                slot: num(4) as u16,
                before: pattern(num(6), num(5)),
                after: pattern(num(8), num(7)),
            }),
            CMD_COMP => Some(LogRecord::Compensation {
                txn: num(1),
                prev: num(2),
                page: num(3),
                slot: num(4) as u16,
                image: pattern(num(6), num(5)),
                undo_next: num(7),
            }),
            CMD_COMMIT => Some(LogRecord::Commit {
                txn: num(1),
                prev: num(2),
            }),
            CMD_END => Some(LogRecord::End {
                txn: num(1),
                prev: num(2),
            }),
            _ => None,
        };
        if let Some(record) = record {
            match wal.append(&record) {
                Ok(lsn) => writeln!(self.transcript, " ok {lsn}").unwrap(),
                Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
            }
            return;
        }
        let result = match name {
            CMD_RESERVE => wal.reserve(num(1), num(2)),
            CMD_RELEASE => {
                wal.release(num(1));
                Ok(())
            }
            CMD_FLUSH => wal.flush(&mut self.device),
            CMD_FLUSHTO => wal.flush_to(&mut self.device, num(1)),
            CMD_TRUNCATE => wal.truncate(&mut self.device),
            other => panic!("unknown operation {other}"),
        };
        self.outcome(result, String::new());
    }

    fn finish(mut self) -> (String, String) {
        let len = self.device.len(FileId::Wal).unwrap();
        let mut bytes = vec![0u8; len as usize];
        self.device.read_at(FileId::Wal, 0, &mut bytes).unwrap();
        writeln!(self.transcript, "file wal {len} {}", hex(&bytes)).unwrap();
        (self.script, self.transcript)
    }
}

/// A byte image of `len` bytes for a record of the given weight.
fn image_len(rng: &mut Rng) -> u64 {
    match rng.range(0, 9) {
        0 => PAGE_BYTES,
        1 => 0,
        _ => rng.range(1, MAX_SMALL_IMAGE),
    }
}

fn record_line(rng: &mut Rng) -> String {
    let (txn, prev, page) = (
        rng.range(0, MAX_ID),
        rng.range(0, MAX_ID),
        rng.range(0, MAX_ID),
    );
    let slot = if rng.range(0, 9) == 0 {
        rng.range(0, MAX_SLOT)
    } else {
        rng.range(0, 9)
    };
    let seed = rng.range(0, 255);
    match rng.range(0, 5) {
        0 => {
            let len = if rng.range(0, 3) == 0 {
                rng.range(1, MAX_SMALL_IMAGE)
            } else {
                PAGE_BYTES
            };
            format!("{CMD_PAGEIMAGE} {page} {seed} {len}")
        }
        1 => {
            let len = if rng.range(0, 19) == 0 {
                OVERSIZE_IMAGE * 2
            } else {
                image_len(rng)
            };
            format!("{CMD_INSERT} {txn} {prev} {page} {slot} {seed} {len}")
        }
        2 => {
            let (before, after) = if rng.range(0, 19) == 0 {
                (OVERSIZE_IMAGE, OVERSIZE_IMAGE)
            } else {
                (image_len(rng), image_len(rng))
            };
            format!(
                "{CMD_UPDATE} {txn} {prev} {page} {slot} {seed} {before} {} {after}",
                seed + 1
            )
        }
        3 => {
            let len = image_len(rng);
            format!(
                "{CMD_COMP} {txn} {prev} {page} {slot} {seed} {len} {}",
                rng.range(0, MAX_ID)
            )
        }
        4 => format!("{CMD_COMMIT} {txn} {prev}"),
        _ => format!("{CMD_END} {txn} {prev}"),
    }
}

/// The payload of a random record, as hex (a valid one, or damaged).
fn payload_hex(rng: &mut Rng) -> String {
    let record = match rng.range(0, 5) {
        0 => LogRecord::PageImage {
            page: rng.range(0, MAX_ID),
            bytes: pattern(if rng.range(0, 1) == 0 { PAGE_BYTES } else { 7 }, 3),
        },
        1 => LogRecord::Insert {
            txn: 1,
            prev: 0,
            page: 2,
            slot: 3,
            after: pattern(rng.range(0, MAX_SMALL_IMAGE), 9),
        },
        2 => LogRecord::Update {
            txn: 1,
            prev: 2,
            page: 3,
            slot: 4,
            before: pattern(rng.range(0, MAX_SMALL_IMAGE), 1),
            after: pattern(rng.range(0, MAX_SMALL_IMAGE), 2),
        },
        3 => LogRecord::Compensation {
            txn: 5,
            prev: 4,
            page: 3,
            slot: 2,
            image: pattern(rng.range(0, MAX_SMALL_IMAGE), 4),
            undo_next: 1,
        },
        4 => LogRecord::Commit { txn: 8, prev: 7 },
        _ => LogRecord::End { txn: 9, prev: 8 },
    };
    let mut bytes = record.encode();
    match rng.range(0, 5) {
        0 => {
            let keep = rng.range(0, bytes.len() as u64) as usize;
            bytes.truncate(keep);
        }
        1 => bytes.push(rng.range(0, 255) as u8),
        2 => {
            let at = rng.range(0, bytes.len() as u64 - 1) as usize;
            bytes[at] = rng.range(0, 255) as u8;
        }
        3 => bytes[0] = rng.range(0, 9) as u8,
        _ => {}
    }
    if bytes.is_empty() {
        return "00".to_string();
    }
    hex(&bytes)
}

fn choose(rng: &mut Rng, steps: u64) -> String {
    let limit = MAX_LOG_BYTES[rng.range(0, MAX_LOG_BYTES.len() as u64 - 1) as usize];
    match rng.range(0, CHOICES - 1) {
        0..=17 => record_line(rng),
        18..=21 => CMD_FLUSH.to_string(),
        22 => format!("{CMD_FLUSHTO} {}", rng.range(0, steps + 2)),
        23 | 24 => CMD_TRUNCATE.to_string(),
        25 => format!("{CMD_RESERVE} {} {}", rng.range(0, 300), rng.range(0, 300)),
        26 => format!("{CMD_RELEASE} {}", rng.range(0, 400)),
        27..=29 => format!("{CMD_SCAN} {limit}"),
        30 => format!("{CMD_RESUME} {limit}"),
        31 => format!(
            "{CMD_WRITE} {} {} {}",
            rng.range(0, MAX_FILE_OFFSET),
            rng.range(0, MAX_FILE_WRITE),
            rng.range(0, 255)
        ),
        32 => format!("{CMD_SETLEN} {}", rng.range(0, MAX_FILE_LENGTH)),
        33 => format!("{CMD_CREATE} {limit}"),
        34 => format!("{CMD_DECODE} {}", payload_hex(rng)),
        35 => format!(
            "{CMD_HEADER} {} {} {}",
            rng.range(0, 1),
            rng.range(0, 9),
            rng.range(0, 9)
        ),
        36 => format!(
            "{CMD_HEADER} {} {} {}",
            rng.range(0, 1),
            NEAR_END,
            rng.range(0, 1) + NEAR_END
        ),
        37 => format!(
            "{CMD_HEADER} {} {} {}",
            rng.range(0, 1),
            u64::MAX,
            rng.range(1, 3)
        ),
        38 => format!(
            "{CMD_HEADER} {} {} {}",
            rng.range(0, 1),
            rng.range(1, 3),
            NEAR_END
        ),
        _ => format!(
            "{CMD_RESERVE} {} {}",
            u64::MAX - rng.range(0, 3),
            rng.range(0, 5)
        ),
    }
}

fn generate(seed: u64, dir: &Path) -> (String, String) {
    let mut rng = Rng(seed);
    let mut run = Run::new(dir);
    run.step(format!(
        "{CMD_CREATE} {}",
        MAX_LOG_BYTES[rng.range(0, MAX_LOG_BYTES.len() as u64 - 1) as usize]
    ));
    for step in 0..STEPS {
        let line = choose(&mut rng, step);
        run.step(line);
    }
    run.step(CMD_FLUSH.to_string());
    run.step(format!("{CMD_SCAN} {}", MAX_LOG_BYTES[2]));
    run.finish()
}

#[test]
fn vesper_wal_matches_the_rust_wal_on_scripts() {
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
        .join(format!("quarry-vesper-wal-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-wal-probe{}",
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
        let rust_dir = base.join("rust").join("outer").join("store");
        let vesper_dir = base.join("vesper").join("outer").join("store");
        let _ = std::fs::remove_dir_all(base.join("rust"));
        let _ = std::fs::remove_dir_all(base.join("vesper"));
        let (script, expected) = generate(seed, &rust_dir);
        let path = base.join("script.txt");
        std::fs::write(&path, &script).unwrap();
        let output = Command::new(&probe)
            .arg(&vesper_dir)
            .arg(&path)
            .output()
            .unwrap();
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
