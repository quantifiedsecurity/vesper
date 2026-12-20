//! The Vesper durable log (`@vesper/chorus-durable`) against
//! `DurableLog<FsDisk>`.
//!
//! A script of operations (the language of
//! `packages/vesper-chorus-durable-probe`) is built against the Rust log, one
//! step at a time, so that most operations are valid: terms and votes that
//! advance, appends, truncations, snapshot installs, `persist` targets, and
//! crashes made of torn tails, garbage, damaged bytes and reopenings. The
//! Vesper probe then runs the finished script on an empty directory. Its
//! transcript (the result, the state and the counters after every step, and
//! the bytes of the three files at the end) must equal the Rust one.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::fmt::Write as _;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_chorus::durable::{DurableLog, FsDisk, PersistentState};
use vesper_chorus::raft::Entry;
use vesper_chorus::simnet::SplitMix;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-chorus-durable-probe";
const FILES: [&str; 3] = ["meta", "snapshot", "log"];
const SCRIPTS: u64 = 150;
const STEPS: u64 = 60;
const VOTES: u64 = 3;
const MAX_BATCH: u64 = 3;
const PER_MILLE: u32 = 1000;
const REOPEN_CHANCE: u32 = 80;
const EVEN_CHANCE: u32 = 500;
const LIKELY_CHANCE: u32 = 300;
const RARE_CHANCE: u32 = 100;
const TERM_FIRST: u64 = 0;
const TERM_LAST: u64 = 1;
const APPEND_FIRST: u64 = 2;
const APPEND_LAST: u64 = 4;
const TRUNCATE_CHOICE: u64 = 5;
const SYNC_CHOICE: u64 = 6;
const INSTALL_CHOICE: u64 = 7;
const PERSIST_FIRST: u64 = 8;
const PERSIST_LAST: u64 = 9;
// Choice 10 is the crash that damages a file; it is the fallback arm.
const STASH_FIRST: u64 = 11;
const STASH_LAST: u64 = 12;
const CHOICES: u64 = STASH_LAST + 1;
const TEAR_KIND: u64 = 0;
const GARBAGE_KIND: u64 = 1;
const DAMAGE_KINDS: u64 = 3;
const GARBAGE_BYTE: u8 = 0xab;
const MAX_GARBAGE: u64 = 40;
const SEED_STRIDE: u64 = 7919;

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

fn entries(list: &[Entry]) -> String {
    let items: Vec<String> = list
        .iter()
        .map(|e| format!("{}:{}", e.term, e.cmd))
        .collect();
    format!("[{}]", items.join(","))
}

fn words(list: &[Entry]) -> String {
    list.iter()
        .map(|e| format!(" {}:{}", e.term, e.cmd))
        .collect::<String>()
}

/// The Rust log and the transcript of the script so far.
struct Run {
    dir: PathBuf,
    log: DurableLog<FsDisk>,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new(dir: &Path) -> Self {
        let _ = std::fs::remove_dir_all(dir);
        let (log, recovery) = DurableLog::open(FsDisk::new(dir).unwrap()).unwrap();
        let mut run = Self {
            dir: dir.to_path_buf(),
            log,
            script: "open\n".to_string(),
            transcript: "0 open ok\n".to_string(),
            steps: 0,
        };
        run.recovery(&recovery);
        run.state();
        run
    }

    fn recovery(&mut self, r: &vesper_chorus::durable::Recovery) {
        writeln!(
            self.transcript,
            "recovery fresh={} records={} torn={} covered={} conflicting={} rewrote={}",
            u8::from(r.fresh),
            r.records,
            r.torn_bytes,
            r.covered_entries,
            r.conflicting_entries,
            u8::from(r.rewrote_log)
        )
        .unwrap();
    }

    fn state(&mut self) {
        let s = self.log.state();
        let vote = s.voted_for.map_or("-".to_string(), |v| v.to_string());
        writeln!(
            self.transcript,
            "state term={} vote={vote} snap={},{} image={} log={} dirty={}",
            s.term,
            s.snapshot_index,
            s.snapshot_term,
            entries(&s.snapshot_image),
            entries(&s.log),
            u8::from(self.log.dirty())
        )
        .unwrap();
        let t = self.log.stats;
        writeln!(
            self.transcript,
            "stats appended={} truncations={} truncated={} snapshots={} rewrites={} meta={} syncs={}",
            t.appended,
            t.truncations,
            t.truncated_entries,
            t.snapshots,
            t.log_rewrites,
            t.meta_writes,
            t.syncs
        )
        .unwrap();
    }

    fn result<E: std::fmt::Display>(&mut self, name: &str, outcome: Result<(), E>) {
        match outcome {
            Ok(()) => writeln!(self.transcript, "{name} ok"),
            Err(e) => writeln!(self.transcript, "{name} err {e}"),
        }
        .unwrap();
    }

    fn file(&self, name: &str) -> PathBuf {
        self.dir.join(name)
    }

    /// Runs one operation of the script language and records it.
    fn step(&mut self, line: String) {
        self.steps += 1;
        self.script.push_str(&line);
        self.script.push('\n');
        write!(self.transcript, "{} ", self.steps).unwrap();
        let w: Vec<&str> = line.split(' ').collect();
        let num = |i: usize| w[i].parse::<u64>().unwrap();
        let vote = |i: usize| (w[i] != "-").then(|| w[i].parse::<u32>().unwrap());
        let list = |from: usize| -> (Vec<Entry>, usize) {
            let mut out = Vec::new();
            let mut i = from;
            while i < w.len() {
                if w[i] == "|" {
                    i += 1;
                    break;
                }
                let (t, c) = w[i].split_once(':').unwrap();
                out.push(Entry {
                    term: t.parse().unwrap(),
                    cmd: c.parse().unwrap(),
                });
                i += 1;
            }
            (out, i)
        };
        match w[0] {
            "open" => {
                self.transcript.push_str("open");
                match DurableLog::open(FsDisk::new(&self.dir).unwrap()) {
                    Ok((log, recovery)) => {
                        self.transcript.push_str(" ok\n");
                        self.recovery(&recovery);
                        self.log = log;
                    }
                    Err(e) => writeln!(self.transcript, " err {e}").unwrap(),
                }
            }
            "corrupt" => {
                self.transcript.push_str("corrupt");
                let path = self.file(w[1]);
                let done = std::fs::read(&path).map(|mut bytes| {
                    if let Some(byte) = bytes.get_mut(num(2) as usize) {
                        *byte ^= num(3) as u8;
                    }
                    std::fs::write(&path, bytes).unwrap();
                });
                self.result("", done.map_err(|_| "no such file"));
            }
            "tear" => {
                self.transcript.push_str("tear");
                let path = self.file(w[1]);
                let done = std::fs::read(&path).map(|bytes| {
                    std::fs::write(&path, &bytes[..bytes.len().min(num(2) as usize)]).unwrap();
                });
                self.result("", done.map_err(|_| "no such file"));
            }
            "garbage" => {
                self.transcript.push_str("garbage");
                let junk = vec![GARBAGE_BYTE; num(2) as usize];
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(self.file(w[1]))
                    .unwrap()
                    .write_all(&junk)
                    .unwrap();
                self.result::<&str>("", Ok(()));
            }
            "stash" | "restore" => {
                let path = self.file(w[1]);
                let mut stash = path.clone().into_os_string();
                stash.push(".stash");
                let stash = PathBuf::from(stash);
                let (from, to) = if w[0] == "stash" {
                    (&path, &stash)
                } else {
                    (&stash, &path)
                };
                self.transcript.push_str(w[0]);
                let done = std::fs::read(from).map(|bytes| std::fs::write(to, bytes).unwrap());
                self.result("", done.map_err(|_| "no such file"));
            }
            "term" => {
                let outcome = self.log.set_term_vote(num(1), vote(2));
                self.result("term", outcome);
            }
            "append" => {
                let (list, _) = list(1);
                let outcome = self.log.append(&list);
                self.result("append", outcome);
            }
            "truncate" => {
                let outcome = self.log.truncate_after(num(1));
                self.result("truncate", outcome);
            }
            "sync" => {
                let outcome = self.log.sync();
                self.result("sync", outcome);
            }
            "install" => {
                let (image, next) = list(3);
                let (suffix, _) = list(next);
                let outcome = self.log.install(num(1), num(2), &image, &suffix);
                self.result("install", outcome);
            }
            name @ ("persist" | "persist_unsynced") => {
                let (image, next) = list(5);
                let (suffix, _) = list(next);
                let target = PersistentState {
                    term: num(1),
                    voted_for: vote(2),
                    snapshot_index: num(3),
                    snapshot_term: num(4),
                    snapshot_image: image,
                    log: suffix,
                };
                let outcome = if name == "persist" {
                    self.log.persist(&target)
                } else {
                    self.log.persist_unsynced(&target)
                };
                self.result(name, outcome);
            }
            other => panic!("unknown operation {other}"),
        }
        self.state();
    }

    /// The bytes of the three files, as the probe prints them.
    fn finish(mut self) -> (String, String) {
        for name in FILES {
            match std::fs::read(self.file(name)) {
                Ok(bytes) => {
                    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                    writeln!(self.transcript, "file {name} {} {hex}", bytes.len()).unwrap();
                }
                Err(_) => writeln!(self.transcript, "file {name} missing").unwrap(),
            }
        }
        (self.script, self.transcript)
    }
}

fn vote_word(vote: Option<u32>) -> String {
    vote.map_or("-".to_string(), |v| v.to_string())
}

/// One operation chosen from the state of the Rust log.
fn choose(run: &Run, rng: &mut SplitMix) -> String {
    let s = run.log.state().clone();
    let last = s.last_index();
    let tail_term = s.log.last().map_or(s.snapshot_term, |e| e.term);
    let batch = |rng: &mut SplitMix, floor: u64| -> Vec<Entry> {
        (0..rng.range(1, MAX_BATCH))
            .map(|_| Entry {
                term: floor + rng.range(0, 1),
                cmd: rng.next_u64() % PER_MILLE as u64,
            })
            .collect()
    };
    match rng.range(0, CHOICES - 1) {
        TERM_FIRST..=TERM_LAST => {
            let term = s.term + rng.range(0, 2);
            let vote = if rng.chance(EVEN_CHANCE) {
                None
            } else {
                Some(rng.range(0, VOTES - 1) as u32)
            };
            format!("term {term} {}", vote_word(vote))
        }
        APPEND_FIRST..=APPEND_LAST => {
            format!("append{}", words(&batch(rng, tail_term.max(s.term))))
        }
        TRUNCATE_CHOICE => format!("truncate {}", rng.range(0, last + 1)),
        SYNC_CHOICE => "sync".to_string(),
        INSTALL_CHOICE => {
            let full = s.full_log();
            let at = rng.range(s.snapshot_index, last);
            let image = &full[..at as usize];
            let mut term = image.last().map_or(0, |e| e.term);
            if rng.chance(RARE_CHANCE) {
                term += 1;
            }
            let suffix = &full[at as usize..];
            format!("install {at} {term}{} |{}", words(image), words(suffix))
        }
        PERSIST_FIRST..=PERSIST_LAST => {
            let name = if rng.chance(EVEN_CHANCE) {
                "persist"
            } else {
                "persist_unsynced"
            };
            let full = s.full_log();
            let mut target = s.clone();
            if rng.chance(LIKELY_CHANCE) {
                target.term += rng.range(1, 2);
                target.voted_for = None;
            }
            if rng.chance(LIKELY_CHANCE) {
                let at = rng.range(s.snapshot_index, last);
                target.snapshot_index = at;
                target.snapshot_image = full[..at as usize].to_vec();
                target.snapshot_term = target.snapshot_image.last().map_or(0, |e| e.term);
                target.log = full[at as usize..].to_vec();
            }
            if rng.chance(EVEN_CHANCE) {
                let keep = rng.range(0, target.log.len() as u64) as usize;
                target.log.truncate(keep);
                let floor = target.log.last().map_or(target.snapshot_term, |e| e.term);
                target.log.extend(batch(rng, floor.max(target.term)));
            }
            format!(
                "{name} {} {} {} {}{} |{}",
                target.term,
                vote_word(target.voted_for),
                target.snapshot_index,
                target.snapshot_term,
                words(&target.snapshot_image),
                words(&target.log)
            )
        }
        STASH_FIRST..=STASH_LAST => {
            // What a crash between two writes of one operation leaves: the
            // file as it was before, put back later.
            let name = FILES[rng.range(0, FILES.len() as u64 - 1) as usize];
            let verb = if rng.chance(EVEN_CHANCE) {
                "stash"
            } else {
                "restore"
            };
            format!("{verb} {name}")
        }
        _ => {
            // A crash, then a reopening.
            let name = FILES[rng.range(0, FILES.len() as u64 - 1) as usize];
            let len = std::fs::metadata(run.file(name)).map_or(0, |m| m.len());
            match rng.range(0, DAMAGE_KINDS - 1) {
                TEAR_KIND => format!("tear {name} {}", rng.range(0, len)),
                GARBAGE_KIND => format!("garbage {name} {}", rng.range(1, MAX_GARBAGE)),
                _ => format!(
                    "corrupt {name} {} {}",
                    rng.range(0, len.max(1) - 1),
                    rng.range(1, 255)
                ),
            }
        }
    }
}

fn generate(seed: u64, dir: &Path) -> (String, String) {
    let mut rng = SplitMix(seed);
    let mut run = Run::new(dir);
    for _ in 0..STEPS {
        let line = choose(&run, &mut rng);
        let damage =
            line.starts_with("tear") || line.starts_with("garbage") || line.starts_with("corrupt");
        run.step(line);
        if damage || rng.chance(REOPEN_CHANCE) {
            run.step("open".to_string());
        }
    }
    run.finish()
}

#[test]
fn vesper_log_matches_the_rust_log_on_scripts() {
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
        .join(format!("chorus-vesper-durable-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-chorus-durable-probe{}",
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
        let (script, expected) = generate(seed, &base.join("rust"));
        let path = base.join("script.txt");
        std::fs::write(&path, &script).unwrap();
        let _ = std::fs::remove_dir_all(base.join("vesper"));
        let output = Command::new(&probe)
            .arg(base.join("vesper"))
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
