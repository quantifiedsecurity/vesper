//! The Vesper replicated-log endpoint (`replica` in `@vesper/chorus`) against
//! `Replica` in `src/replog.rs`.
//!
//! A script of operations (the language of
//! `packages/vesper-chorus-replica-probe`) is built against three Rust
//! replicas of one cluster, one step at a time, so that most operations
//! follow the protocol: a campaign, the votes it draws, an election, proposals,
//! a batch for a peer, the peer's append and the reply that comes back. The
//! rest are the faults: stale terms, frames cut short or with a byte flipped,
//! peers that are not in the cluster, and rebuilds from a replica's own state
//! with membership or compaction the endpoint refuses. The Vesper probe then
//! runs the finished script on three replicas of its own. Its transcript (the
//! result of every operation, and the term, vote, commit index and log of
//! every replica after it) must equal the Rust one.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::Command;
use vesper_chorus::durable::PersistentState;
use vesper_chorus::raft::WireError;
use vesper_chorus::replog::{Replica, ReplogError};
use vesper_chorus::simnet::SplitMix;

const COMPILER_ENV: &str = "VESPER_COMPILER";
const PROBE: &str = "packages/vesper-chorus-replica-probe";
const SCRIPTS: u64 = 300;
const STEPS: u64 = 60;
const SEED_STRIDE: u64 = 7919;
const NODES: u32 = 3;
const RARE_CHANCE: u32 = 100;
const EVEN_CHANCE: u32 = 500;
const LIKELY_CHANCE: u32 = 700;
const MAX_TERM_STEP: u64 = 2;
const MAX_VOTES: u64 = NODES as u64;
const MAX_PEER: u64 = NODES as u64 + 1;
const MAX_TICK: u64 = 1_000;
const MAX_COMMAND: u64 = 1_000;
const MAX_FLIP: u64 = 255;
const MAX_FRAME_LEN: u64 = 80;
const MAX_NODES: u64 = 5;
const NO_SNAPSHOT: u64 = 0;
const SOME_SNAPSHOT: u64 = 1;
// The choices of `choose`; the last one is the fallback arm.
const CAMPAIGN_FIRST: u64 = 0;
const CAMPAIGN_LAST: u64 = 1;
const VOTE_FIRST: u64 = 2;
const VOTE_LAST: u64 = 3;
const ELECT_CHOICE: u64 = 4;
const PROPOSE_FIRST: u64 = 5;
const PROPOSE_LAST: u64 = 6;
const PREPARE_FIRST: u64 = 7;
const PREPARE_LAST: u64 = 9;
const APPEND_FIRST: u64 = 10;
const APPEND_LAST: u64 = 11;
const ACK_FIRST: u64 = 12;
const ACK_LAST: u64 = 13;
const DAMAGE_CHOICE: u64 = 14;
const CHOICES: u64 = 16;
const PEER_STEP_FIRST: u64 = 1;
const PEER_STEP_LAST: u64 = 2;
const TEXT_ERR: &str = " err ";
const TEXT_OK: &str = " ok";
const TEXT_NONE: &str = " none";
const TEXT_MEMBERSHIP: &str = " err membership";
const TEXT_COMPACTED: &str = " err compacted";
const CONFIG_MEMBERSHIP: &str = "invalid replica membership";
const KIND_LENGTH: u64 = 0;
const KIND_TOO_MANY_ENTRIES: u64 = 1;
const KIND_BAD_FLAG: u64 = 2;
const NO_VOTE_TEXT: &str = "-";
const FRAME_VOTE: &str = "V";
const FRAME_BATCH: &str = "B";
const FRAME_REPLY: &str = "A";
const VERB_CAMPAIGN: &str = "campaign";
const VERB_VOTE: &str = "vote";
const VERB_ELECT: &str = "elect";
const VERB_PROPOSE: &str = "propose";
const VERB_PREPARE: &str = "prepare";
const VERB_APPEND: &str = "append";
const VERB_ACK: &str = "ack";
const VERB_CUT: &str = "cut";
const VERB_FLIP: &str = "flip";
const VERB_RECOVER: &str = "recover";
const RESULT_OK: &str = "ok";
const RESULT_ERR: &str = "err";
/// Results the generated scripts must reach, so that a differential that
/// only compares refusals cannot pass.
const REQUIRED_OUTCOMES: [&str; 14] = [
    "campaign ok",
    "campaign none",
    "vote ok 1",
    "vote ok 0",
    "vote err 0",
    "elect ok 1",
    "prepare ok",
    "append ok",
    "append err 0",
    "ack ok 1",
    "ack ok 0",
    "recover ok",
    "recover err membership",
    "recover err compacted",
];

/// One operation of the script language.
#[derive(Clone, Debug)]
enum Op {
    Campaign {
        replica: usize,
        term: u64,
    },
    Vote {
        replica: usize,
    },
    Elect {
        replica: usize,
        votes: u64,
        now: u64,
    },
    Propose {
        replica: usize,
        cmd: u64,
    },
    Prepare {
        replica: usize,
        peer: u64,
    },
    Append {
        replica: usize,
    },
    Ack {
        replica: usize,
        peer: u64,
        now: u64,
    },
    Cut {
        frame: &'static str,
        len: u64,
    },
    Flip {
        frame: &'static str,
        at: u64,
        xor: u64,
    },
    Recover {
        replica: usize,
        applied: u64,
        nodes: u64,
        id: u64,
        snapshot: u64,
    },
}

impl Op {
    /// The line of the probe's script.
    fn line(&self) -> String {
        match self {
            Op::Campaign { replica, term } => format!("{VERB_CAMPAIGN} {replica} {term}"),
            Op::Vote { replica } => format!("{VERB_VOTE} {replica}"),
            Op::Elect {
                replica,
                votes,
                now,
            } => format!("{VERB_ELECT} {replica} {votes} {now}"),
            Op::Propose { replica, cmd } => format!("{VERB_PROPOSE} {replica} {cmd}"),
            Op::Prepare { replica, peer } => format!("{VERB_PREPARE} {replica} {peer}"),
            Op::Append { replica } => format!("{VERB_APPEND} {replica}"),
            Op::Ack { replica, peer, now } => format!("{VERB_ACK} {replica} {peer} {now}"),
            Op::Cut { frame, len } => format!("{VERB_CUT} {frame} {len}"),
            Op::Flip { frame, at, xor } => format!("{VERB_FLIP} {frame} {at} {xor}"),
            Op::Recover {
                replica,
                applied,
                nodes,
                id,
                snapshot,
            } => format!("{VERB_RECOVER} {replica} {applied} {nodes} {id} {snapshot}"),
        }
    }

    fn verb(&self) -> &'static str {
        match self {
            Op::Campaign { .. } => VERB_CAMPAIGN,
            Op::Vote { .. } => VERB_VOTE,
            Op::Elect { .. } => VERB_ELECT,
            Op::Propose { .. } => VERB_PROPOSE,
            Op::Prepare { .. } => VERB_PREPARE,
            Op::Append { .. } => VERB_APPEND,
            Op::Ack { .. } => VERB_ACK,
            Op::Cut { .. } => VERB_CUT,
            Op::Flip { .. } => VERB_FLIP,
            Op::Recover { .. } => VERB_RECOVER,
        }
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

fn flag(value: bool) -> u8 {
    u8::from(value)
}

/// The three Rust replicas, the frames the script holds, and the transcript.
struct Run {
    replicas: Vec<Replica>,
    vote: Vec<u8>,
    batch: Vec<u8>,
    batch_last: u64,
    reply: Vec<u8>,
    /// The replica and peer of the last batch prepared.
    prepared: (usize, u64),
    clock: u64,
    script: String,
    transcript: String,
    steps: u64,
}

impl Run {
    fn new() -> Self {
        let empty = PersistentState::default();
        Self {
            replicas: (0..NODES)
                .map(|id| Replica::recover(NODES, id, 0, &empty).unwrap())
                .collect(),
            vote: Vec::new(),
            batch: Vec::new(),
            batch_last: 0,
            reply: Vec::new(),
            prepared: (0, 0),
            clock: 0,
            script: String::new(),
            transcript: String::new(),
            steps: 0,
        }
    }

    fn wire_error(&mut self, e: &WireError) {
        let (kind, first, second) = match e {
            WireError::Length { expected, found } => (KIND_LENGTH, *expected as u64, *found as u64),
            WireError::TooManyEntries(n) => (KIND_TOO_MANY_ENTRIES, u64::from(*n), 0),
            WireError::BadFlag(b) => (KIND_BAD_FLAG, u64::from(*b), 0),
        };
        write!(self.transcript, "{TEXT_ERR}{kind} {first} {second}").unwrap();
    }

    fn state(&mut self) {
        for (k, replica) in self.replicas.iter().enumerate() {
            let s = replica.persistent();
            let vote = s
                .voted_for
                .map_or(NO_VOTE_TEXT.to_string(), |v| v.to_string());
            let log: Vec<String> = s
                .log
                .iter()
                .map(|e| format!("{}:{}", e.term, e.cmd))
                .collect();
            writeln!(
                self.transcript,
                "r{k} term={} vote={vote} commit={} log={}",
                s.term,
                replica.committed(),
                log.join(",")
            )
            .unwrap();
        }
    }

    fn frame_mut(&mut self, name: &str) -> &mut Vec<u8> {
        match name {
            FRAME_VOTE => &mut self.vote,
            FRAME_BATCH => &mut self.batch,
            _ => &mut self.reply,
        }
    }

    /// Runs one operation against the Rust replicas and records it.
    fn step(&mut self, op: Op) {
        self.steps += 1;
        self.script.push_str(&op.line());
        self.script.push('\n');
        write!(self.transcript, "{} {}", self.steps, op.verb()).unwrap();
        match op {
            Op::Campaign { replica, term } => match self.replicas[replica].campaign(term) {
                Some(frame) => {
                    write!(self.transcript, "{TEXT_OK} {}", hex(&frame)).unwrap();
                    self.vote = frame;
                }
                None => self.transcript.push_str(TEXT_NONE),
            },
            Op::Vote { replica } => {
                let frame = self.vote.clone();
                match self.replicas[replica].vote(&frame) {
                    Ok((term, grant)) => {
                        write!(self.transcript, "{TEXT_OK} {term} {}", flag(grant)).unwrap()
                    }
                    Err(e) => self.wire_error(&e),
                }
            }
            Op::Elect {
                replica,
                votes,
                now,
            } => {
                let won = self.replicas[replica].elect(votes, now);
                write!(self.transcript, "{TEXT_OK} {}", flag(won)).unwrap();
            }
            Op::Propose { replica, cmd } => {
                self.replicas[replica].propose(cmd);
                self.transcript.push_str(TEXT_OK);
            }
            Op::Prepare { replica, peer } => match self.replicas[replica].prepare(peer as u32) {
                Some((last, frame)) => {
                    write!(self.transcript, "{TEXT_OK} {last} {}", hex(&frame)).unwrap();
                    self.batch_last = last;
                    self.batch = frame;
                }
                None => self.transcript.push_str(TEXT_NONE),
            },
            Op::Append { replica } => {
                let frame = self.batch.clone();
                match self.replicas[replica].append(&frame) {
                    Ok(reply) => {
                        write!(self.transcript, "{TEXT_OK} {}", hex(&reply)).unwrap();
                        self.reply = reply;
                    }
                    Err(e) => self.wire_error(&e),
                }
            }
            Op::Ack { replica, peer, now } => {
                let frame = self.reply.clone();
                match self.replicas[replica].acknowledge(peer as u32, self.batch_last, now, &frame)
                {
                    Ok(keep) => write!(self.transcript, "{TEXT_OK} {}", flag(keep)).unwrap(),
                    Err(e) => self.wire_error(&e),
                }
            }
            Op::Cut { frame, len } => {
                let bytes = self.frame_mut(frame);
                if (len as usize) < bytes.len() {
                    bytes.truncate(len as usize);
                }
                self.transcript.push_str(TEXT_OK);
            }
            Op::Flip { frame, at, xor } => {
                if let Some(byte) = self.frame_mut(frame).get_mut(at as usize) {
                    *byte ^= xor as u8;
                }
                self.transcript.push_str(TEXT_OK);
            }
            Op::Recover {
                replica,
                applied,
                nodes,
                id,
                snapshot,
            } => {
                let mut own = self.replicas[replica].persistent();
                own.snapshot_index = snapshot;
                match Replica::recover(nodes as u32, id as u32, applied as usize, &own) {
                    Ok(fresh) => {
                        self.transcript.push_str(TEXT_OK);
                        self.replicas[replica] = fresh;
                    }
                    Err(ReplogError::Config(CONFIG_MEMBERSHIP)) => {
                        self.transcript.push_str(TEXT_MEMBERSHIP)
                    }
                    Err(_) => self.transcript.push_str(TEXT_COMPACTED),
                }
            }
        }
        self.transcript.push('\n');
        self.state();
    }
}

fn pick_replica(rng: &mut SplitMix) -> usize {
    rng.range(0, u64::from(NODES) - 1) as usize
}

/// One operation chosen from the state of the Rust replicas.
fn choose(run: &Run, rng: &mut SplitMix) -> Op {
    let replica = pick_replica(rng);
    let state = run.replicas[replica].persistent();
    let (prepared, prepared_peer) = run.prepared;
    match rng.range(0, CHOICES - 1) {
        CAMPAIGN_FIRST..=CAMPAIGN_LAST => Op::Campaign {
            replica,
            term: state.term + rng.range(0, MAX_TERM_STEP),
        },
        VOTE_FIRST..=VOTE_LAST => Op::Vote { replica },
        ELECT_CHOICE => Op::Elect {
            replica,
            votes: rng.range(0, MAX_VOTES),
            now: run.clock,
        },
        PROPOSE_FIRST..=PROPOSE_LAST => Op::Propose {
            replica,
            cmd: rng.range(0, MAX_COMMAND),
        },
        PREPARE_FIRST..=PREPARE_LAST => {
            let peer = if rng.chance(RARE_CHANCE) {
                rng.range(0, MAX_PEER)
            } else {
                (replica as u64 + rng.range(PEER_STEP_FIRST, PEER_STEP_LAST)) % u64::from(NODES)
            };
            Op::Prepare { replica, peer }
        }
        APPEND_FIRST..=APPEND_LAST => Op::Append {
            replica: if rng.chance(LIKELY_CHANCE) {
                prepared_peer as usize % NODES as usize
            } else {
                replica
            },
        },
        ACK_FIRST..=ACK_LAST => {
            let (who, peer) = if rng.chance(LIKELY_CHANCE) {
                (prepared, prepared_peer)
            } else {
                (replica, rng.range(0, MAX_PEER))
            };
            Op::Ack {
                replica: who,
                peer,
                now: run.clock,
            }
        }
        DAMAGE_CHOICE => {
            let frame = match rng.range(0, 2) {
                0 => FRAME_VOTE,
                1 => FRAME_BATCH,
                _ => FRAME_REPLY,
            };
            if rng.chance(EVEN_CHANCE) {
                Op::Cut {
                    frame,
                    len: rng.range(0, MAX_FRAME_LEN),
                }
            } else {
                Op::Flip {
                    frame,
                    at: rng.range(0, MAX_FRAME_LEN),
                    xor: rng.range(1, MAX_FLIP),
                }
            }
        }
        _ => {
            // A rebuild from the replica's own state, sometimes with a
            // membership or a snapshot the endpoint refuses.
            let log = state.log.len() as u64;
            let applied = if rng.chance(RARE_CHANCE) {
                log + 1
            } else {
                rng.range(0, log)
            };
            let nodes = if rng.chance(RARE_CHANCE) {
                rng.range(0, MAX_NODES)
            } else {
                u64::from(NODES)
            };
            let id = if rng.chance(RARE_CHANCE) {
                rng.range(0, MAX_NODES)
            } else {
                replica as u64
            };
            let snapshot = if rng.chance(RARE_CHANCE) {
                SOME_SNAPSHOT
            } else {
                NO_SNAPSHOT
            };
            Op::Recover {
                replica,
                applied,
                nodes,
                id,
                snapshot,
            }
        }
    }
}

fn generate(seed: u64) -> (String, String) {
    let mut rng = SplitMix(seed);
    let mut run = Run::new();
    for _ in 0..STEPS {
        run.clock += rng.range(0, MAX_TICK);
        let op = choose(&run, &mut rng);
        if let Op::Prepare { replica, peer } = op {
            run.prepared = (replica, peer);
        }
        run.step(op);
    }
    (run.script, run.transcript)
}

/// The verb and the shape of the result of a transcript line, such as
/// `vote ok 1` or `ack err`.
fn outcome(rest: &str) -> String {
    let mut words = rest.split(' ');
    let verb = words.next().unwrap_or_default();
    let result = words.next().unwrap_or_default();
    let detail = match (verb, result) {
        (VERB_VOTE | VERB_ELECT | VERB_ACK, RESULT_OK) => words.next_back().unwrap_or_default(),
        (_, RESULT_ERR) => words.next().unwrap_or_default(),
        _ => "",
    };
    format!("{verb} {result} {detail}").trim_end().to_string()
}

#[test]
fn vesper_replica_matches_the_rust_replica_on_scripts() {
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
        .join(format!("chorus-vesper-replica-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&base);
    std::fs::create_dir_all(&base).unwrap();
    let probe = base.join(format!(
        "vesper-chorus-replica-probe{}",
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
    let mut outcomes = std::collections::BTreeMap::<String, u64>::new();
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
        for line in expected.lines() {
            // The lines of operations begin with their step number.
            if line.starts_with(|c: char| c.is_ascii_digit())
                && let Some((_, rest)) = line.split_once(' ')
            {
                *outcomes.entry(outcome(rest)).or_default() += 1;
            }
        }
    }
    eprintln!("{outcomes:#?}");
    for needed in REQUIRED_OUTCOMES {
        assert!(
            outcomes.contains_key(needed),
            "the scripts never reach `{needed}`"
        );
    }
    let _ = std::fs::remove_dir_all(&base);
}
