//! The Vesper store log (`@vesper/quarry-store-log`) against `StoreLog` and
//! `scan` of this module.
//!
//! A script of log operations (the language of
//! `packages/vesper-quarry-store-log-probe`) is run on the Rust log over a
//! `SimDevice` while it is built, then the Vesper probe runs the finished
//! script. The transcript (the result of each operation, the state of the log
//! and of the device after it, and the log file at the end) must be equal. The
//! scripts cover commit groups of page images, diffs and commits, flushes,
//! region switches, crashes that lose, keep or tear unsynced writes, bit rot,
//! junk and truncation of the log file, recovery scans and the limit errors.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one the
//! test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is set).
use super::{scan, LogScan, LogTail, StoreLog, StoreRecord};
use crate::device::{CrashChoice, Device, FileId, SimDevice};
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-quarry-store-log-probe";
const SCRIPTS: u64 = 150;
const STEPS: u64 = 60;
const SEED_STRIDE: u64 = 7919;
const PATTERN_STRIDE: u64 = 31;
const KIB: u64 = 1024;
const PAGE: u64 = 16384;
const HEAD_BYTES: usize = 128;
const FNV_OFFSET: u64 = 14_695_981_039_346_656_037;
const FNV_PRIME: u64 = 1_099_511_628_211;
const MAX_SEED: u64 = 1_000;
const MAX_CRASH_OPS: u64 = 8;
const MAX_OFFSET: u64 = 70_000;
const MAX_COUNT: u64 = 300;
const MAX_LENGTH: u64 = 90_000;
const REGION_KIBS: [u64; 6] = [1, 2, 4, 16, 40, 64];
const CHOICES: u64 = 100;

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

fn fingerprint(bytes: &[u8]) -> u64 {
    bytes.iter().fold(FNV_OFFSET, |hash, &b| {
        (hash ^ u64::from(b)).wrapping_mul(FNV_PRIME)
    })
}

fn pattern(count: u64, seed: u64) -> Vec<u8> {
    (0..count)
        .map(|i| seed.wrapping_add(PATTERN_STRIDE.wrapping_mul(i)) as u8)
        .collect()
}

/// The records of the group `w[start..]` holds.
fn parse_group(w: &[&str], start: usize) -> Vec<StoreRecord> {
    let num = |i: usize| w[i].parse::<u64>().unwrap();
    let mut group = Vec::new();
    let mut i = start;
    while i < w.len() {
        match w[i] {
            "image" => {
                group.push(StoreRecord::PageImage {
                    page: num(i + 1),
                    bytes: pattern(PAGE, num(i + 2)),
                });
                i += 3;
            }
            "diff" => {
                let count = num(i + 3) as usize;
                let ranges = (0..count)
                    .map(|k| {
                        let at = i + 4 + k * 3;
                        (num(at) as u16, pattern(num(at + 1), num(at + 2)))
                    })
                    .collect();
                group.push(StoreRecord::PageDiff {
                    page: num(i + 1),
                    prev_lsn: num(i + 2),
                    ranges,
                });
                i += 4 + count * 3;
            }
            "commit" => {
                group.push(StoreRecord::Commit {
                    txn: num(i + 1),
                    ts: num(i + 2),
                });
                i += 3;
            }
            other => panic!("unknown record {other}"),
        }
    }
    group
}

fn push_record(text: &mut String, record: &StoreRecord) {
    match record {
        StoreRecord::PageImage { page, bytes } => writeln!(
            text,
            "  rec image {page} {} {}",
            bytes.len(),
            fingerprint(bytes)
        ),
        StoreRecord::PageDiff {
            page,
            prev_lsn,
            ranges,
        } => {
            let shown: String = ranges
                .iter()
                .map(|(offset, bytes)| format!(" {offset}:{}", bytes.len()))
                .collect();
            let all: Vec<u8> = ranges.iter().flat_map(|(_, bytes)| bytes.clone()).collect();
            writeln!(
                text,
                "  rec diff {page} {prev_lsn}{shown} {}",
                fingerprint(&all)
            )
        }
        StoreRecord::Commit { txn, ts } => writeln!(text, "  rec commit {txn} {ts}"),
    }
    .unwrap();
}

fn push_scan(text: &mut String, found: Option<&LogScan>) {
    let Some(scan) = found else {
        text.push_str(" ok found=false\n");
        return;
    };
    let tail = match scan.tail {
        None => "none",
        Some(LogTail::TornHeader) => "TornHeader",
        Some(LogTail::TornPayload) => "TornPayload",
        Some(LogTail::Oversize) => "Oversize",
        Some(LogTail::BadChecksum) => "BadChecksum",
        Some(LogTail::OutOfSequence) => "OutOfSequence",
        Some(LogTail::RegionEnd) => "RegionEnd",
    };
    writeln!(
        text,
        " ok found=true records={} tail={tail} prev={} hseq={} next={} gen={}",
        scan.records.len(),
        scan.prev_needed,
        scan.hseq,
        scan.next_lsn,
        scan.cur_gen
    )
    .unwrap();
    for (_, record) in &scan.records {
        push_record(text, record);
    }
}

/// The Rust log and device and the transcript of the script so far.
struct Run {
    device: SimDevice,
    log: Option<StoreLog>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new() -> Self {
        let mut run = Self {
            device: SimDevice::new(),
            log: None,
            script: String::new(),
            transcript: "0 new ok\n".to_string(),
            steps: 0,
        };
        run.state();
        run
    }

    fn state(&mut self) {
        match &self.log {
            None => self.transcript.push_str("log none\n"),
            Some(log) => {
                let prev = log
                    .prev
                    .map_or("none".to_string(), |(generation, base, end)| {
                        format!("{generation}:{base}:{end}")
                    });
                writeln!(
                    self.transcript,
                    "log next={} durable={} flushes={} used={} region_bytes={} hseq={} region={} gen={} base={} end={} prev={prev} buffer={}",
                    log.next_lsn,
                    log.durable_lsn,
                    log.flushes,
                    log.region_used(),
                    log.region_bytes,
                    log.hseq,
                    log.cur_region,
                    log.cur_gen,
                    log.cur_base,
                    log.cur_end,
                    log.buffer.len(),
                )
                .unwrap();
            }
        }
        let len = self
            .device
            .len(FileId::Wal)
            .map_or_else(|_| "?".to_string(), |n| n.to_string());
        writeln!(
            self.transcript,
            "device wal={len} crashed={}",
            self.device.crashed()
        )
        .unwrap();
    }

    fn done(&mut self, name: &str, result: crate::store::error::StoreResult<()>) {
        match result {
            Ok(()) => writeln!(self.transcript, "{name} ok"),
            Err(e) => writeln!(self.transcript, "{name} err {e}"),
        }
        .unwrap();
    }

    /// Runs one operation of the script language and records it.
    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| w[i].parse::<u64>().unwrap();
        match w[0] {
            "reset" => match StoreLog::reset(&mut self.device, num(1) * KIB, num(2), num(3)) {
                Ok(log) => {
                    self.log = Some(log);
                    self.transcript.push_str("reset ok\n");
                }
                Err(e) => writeln!(self.transcript, "reset err {e}").unwrap(),
            },
            "recover" => {
                self.transcript.push_str("recover");
                match scan(&mut self.device) {
                    Ok(found) => {
                        push_scan(&mut self.transcript, found.as_ref());
                        if let Some(found) = found {
                            self.log = Some(StoreLog::recovering(&found, num(1) * KIB));
                        }
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            "scan" => {
                self.transcript.push_str("scan");
                match scan(&mut self.device) {
                    Ok(found) => push_scan(&mut self.transcript, found.as_ref()),
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            "crash_after" => {
                self.device.crash_after(num(1));
                self.transcript.push_str("crash_after ok\n");
            }
            "crash" => {
                let choice = match w[1] {
                    "keep" => CrashChoice::KeepUnsynced,
                    "subset" => CrashChoice::Subset { seed: num(2) },
                    _ => CrashChoice::LoseUnsynced,
                };
                self.device = self.device.crash(choice);
                self.transcript.push_str("crash ok\n");
            }
            "tear" => {
                self.device = self.device.crash_tearing(FileId::Wal, num(1) as usize);
                self.transcript.push_str("tear ok\n");
            }
            "corrupt" => {
                self.device.corrupt(FileId::Wal, num(1), num(2) as u8);
                self.transcript.push_str("corrupt ok\n");
            }
            "write" => {
                let result = self
                    .device
                    .write_at(FileId::Wal, num(1), &pattern(num(2), num(3)));
                self.transcript.push_str(if result.is_ok() {
                    "write ok\n"
                } else {
                    "write err\n"
                });
            }
            "setlen" => {
                let result = self.device.set_len(FileId::Wal, num(1));
                self.transcript.push_str(if result.is_ok() {
                    "setlen ok\n"
                } else {
                    "setlen err\n"
                });
            }
            other => match self.log.as_mut() {
                None => self.transcript.push_str("nolog\n"),
                Some(log) => match other {
                    "append" => {
                        let group = parse_group(&w, 1);
                        self.transcript.push_str("append");
                        match log.append_group(&group) {
                            Ok(lsns) => {
                                self.transcript.push_str(" ok");
                                for lsn in lsns {
                                    write!(self.transcript, " {lsn}").unwrap();
                                }
                                self.transcript.push('\n');
                            }
                            Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                        }
                    }
                    "flush" => {
                        let result = log.flush(&mut self.device);
                        self.done("flush", result);
                    }
                    "flush_to" => {
                        let result = log.flush_to(&mut self.device, num(1));
                        self.done("flush_to", result);
                    }
                    "switch" => {
                        let result = log.switch(&mut self.device);
                        self.done("switch", result);
                    }
                    "dropprev" => {
                        let result = log.drop_prev(&mut self.device);
                        self.done("dropprev", result);
                    }
                    other => panic!("unknown operation {other}"),
                },
            },
        }
        self.state();
    }

    fn finish(mut self) -> (String, String) {
        self.transcript.push_str("file wal ");
        match self.device.len(FileId::Wal) {
            Ok(len) => {
                let mut bytes = vec![0u8; len as usize];
                self.device.read_at(FileId::Wal, 0, &mut bytes).unwrap();
                write!(
                    self.transcript,
                    "{len} {} {}",
                    fingerprint(&bytes),
                    hex(&bytes[..bytes.len().min(HEAD_BYTES)])
                )
                .unwrap();
            }
            Err(_) => self.transcript.push('?'),
        }
        self.transcript.push('\n');
        (self.script, self.transcript)
    }
}

/// A record group for `append`: up to four records that mostly end in a commit.
fn group(rng: &mut Rng) -> String {
    let mut line = "append".to_string();
    let count = rng.range(1, 4);
    for n in 0..count {
        let last = n + 1 == count;
        match rng.range(0, 9) {
            0 => write!(
                line,
                " image {} {}",
                rng.range(1, 40),
                rng.range(0, MAX_SEED)
            )
            .unwrap(),
            // Two page-sized ranges: a payload past the record limit.
            1 if rng.range(0, 3) == 0 => write!(
                line,
                " diff {} {} 2 0 {PAGE} {} 0 {PAGE} {}",
                rng.range(1, 40),
                rng.range(0, 20),
                rng.range(0, MAX_SEED),
                rng.range(0, MAX_SEED)
            )
            .unwrap(),
            1 => write!(
                line,
                " image {} {}",
                rng.range(1, 40),
                rng.range(0, MAX_SEED)
            )
            .unwrap(),
            2..=5 => {
                let ranges = rng.range(0, 3);
                let mut text = format!(" diff {} {} {ranges}", rng.range(1, 40), rng.range(0, 20));
                let mut at = rng.range(0, 200);
                for _ in 0..ranges {
                    let length = rng.range(1, 120);
                    write!(text, " {at} {length} {}", rng.range(0, MAX_SEED)).unwrap();
                    at += length + rng.range(0, 300);
                }
                line.push_str(&text);
            }
            _ => write!(
                line,
                " commit {} {}",
                rng.range(0, 9),
                rng.range(0, MAX_SEED)
            )
            .unwrap(),
        }
        if last && rng.range(0, 3) != 0 {
            write!(
                line,
                " commit {} {}",
                rng.range(1, 9),
                rng.range(0, MAX_SEED)
            )
            .unwrap();
        }
    }
    line
}

fn region_kib(rng: &mut Rng) -> u64 {
    REGION_KIBS[rng.range(0, REGION_KIBS.len() as u64 - 1) as usize]
}

fn choose(rng: &mut Rng, run: &Run) -> String {
    let pick = rng.range(0, CHOICES - 1);
    let Some(log) = run.log.as_ref() else {
        return match pick {
            0..=59 => reset(rng),
            60..=69 => format!("recover {}", region_kib(rng)),
            70..=79 => "scan".to_string(),
            _ => device_op(rng),
        };
    };
    match pick {
        0..=34 => group(rng),
        35..=46 => "flush".to_string(),
        47..=51 => format!(
            "flush_to {}",
            rng.range(
                log.durable_lsn.saturating_sub(1),
                log.next_lsn.saturating_add(1)
            )
        ),
        52..=57 => "switch".to_string(),
        58..=63 => "dropprev".to_string(),
        64..=66 => "scan".to_string(),
        67..=68 => {
            // Junk just past the last written frame: a torn frame header, a
            // bad checksum or an oversize length.
            let at = super::region_offset(log.cur_region, log.region_bytes) + log.cur_end;
            format!("write {at} {} {}", rng.range(1, 40), rng.range(1, 255))
        }
        69..=73 => format!("recover {}", region_kib(rng)),
        74..=76 => reset(rng),
        _ => device_op(rng),
    }
}

fn reset(rng: &mut Rng) -> String {
    let hseq = match rng.range(0, 9) {
        0 => u64::MAX,
        1 => u64::MAX - 1,
        _ => rng.range(0, 5),
    };
    let lsn = match rng.range(0, 9) {
        0 => u64::MAX - 2,
        1 => u64::MAX,
        _ => rng.range(1, 1_000),
    };
    format!("reset {} {hseq} {lsn}", region_kib(rng))
}

fn device_op(rng: &mut Rng) -> String {
    match rng.range(0, 9) {
        0 => format!("crash_after {}", rng.range(0, MAX_CRASH_OPS)),
        1..=3 => format!(
            "crash {} {}",
            ["lose", "keep", "subset"][rng.range(0, 2) as usize],
            rng.range(0, MAX_SEED)
        ),
        4 => format!("tear {}", rng.range(0, MAX_COUNT)),
        5 => format!("corrupt {} {}", rng.range(0, MAX_OFFSET), rng.range(1, 255)),
        6 => format!(
            "write {} {} {}",
            rng.range(0, MAX_OFFSET),
            rng.range(0, MAX_COUNT),
            rng.range(0, 255)
        ),
        7 => format!("setlen {}", rng.range(0, MAX_LENGTH)),
        _ => "scan".to_string(),
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut rng = Rng(seed);
    let mut run = Run::new();
    for _ in 0..STEPS {
        let line = choose(&mut rng, &run);
        run.step(line);
    }
    run.finish()
}

#[test]
fn vesper_store_log_matches_the_rust_log_on_scripts() {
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
        .join(format!("quarry-vesper-store-log-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-quarry-store-log-probe{}",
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
            "probe failed on seed {seed}: {}",
            String::from_utf8_lossy(&output.stderr)
        );
        let actual = String::from_utf8(output.stdout).unwrap();
        if actual != expected {
            let (line, (want, got)) = expected
                .lines()
                .zip(actual.lines())
                .enumerate()
                .find(|(_, (want, got))| want != got)
                .unwrap_or((0, ("", "")));
            panic!(
                "seed {seed} differs at transcript line {}:\nrust:   {want}\nvesper: {got}\nscript:\n{script}",
                line + 1
            );
        }
    }
    let _ = std::fs::remove_dir_all(&base);
}
