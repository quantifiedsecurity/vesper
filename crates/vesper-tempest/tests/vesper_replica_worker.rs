//! The Vesper replica worker (`packages/vesper-tempest-replica`) against the
//! Rust one (`vesper-tempest --replica`).
//!
//! A cluster of three workers of each kind is driven in lockstep by one
//! script of Chorus requests: campaigns, votes, elections, proposals, batches,
//! appends and acknowledgements, with frames that are cut short or damaged and
//! peers that are not in the cluster. A request a worker refuses ends its
//! process with a message; both workers must refuse the same requests. Every
//! reply, the way each worker starts and the way each one ends must be equal.
//!
//! The compiler is `VESPER_COMPILER`, else `vesper` on `PATH`. Without one
//! the test says so and passes, unless it runs under Bazel (`TEST_SRCDIR` is
//! set).
use serde::Serialize;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{Ipv4Addr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::Duration;
use vesper_chorus::simnet::SplitMix;

const REPLICA_NAME: &str = env!("CARGO_BIN_EXE_vesper-tempest");
const COMPILER_ENV: &str = "VESPER_COMPILER";
const PACKAGE: &str = "packages/vesper-tempest-replica";
const WORKER_FLAG: &str = "--replica";
const NODES: u32 = 3;
const SCRIPTS: u64 = 40;
const STEPS: u64 = 80;
const SEED_STRIDE: u64 = 7919;
const TIMEOUT: Duration = Duration::from_secs(30);
const LENGTH_BYTES: usize = 4;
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
const PEER_STEP_FIRST: u64 = 1;
const PEER_STEP_LAST: u64 = 2;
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
/// A cut at this length keeps every frame whole.
const NO_CUT: u64 = u64::MAX;
const FRAME_KINDS: u64 = 3;
const VOTE_FRAME: u64 = 0;
const BATCH_FRAME: u64 = 1;
/// The frames a request names: the last RequestVote, AppendEntries batch and
/// AppendEntries reply.
#[derive(Clone, Copy, Debug)]
enum Frame {
    Vote,
    Batch,
    Reply,
}

/// What the coordinator asks of a worker. The variants and fields are those
/// of `Request` in `src/transport.rs`, so that `serde_json` writes the same
/// JSON.
#[derive(Serialize, Clone, Debug)]
enum Request {
    Campaign(u64),
    Vote(Vec<u8>),
    Elect {
        votes: u64,
        now: u64,
    },
    Propose(u64),
    Prepare(u32),
    Append(Vec<u8>),
    Acknowledge {
        peer: u32,
        last: u64,
        now: u64,
        frame: Vec<u8>,
    },
    Shutdown,
}

/// One step of a script, before the frames it uses are known.
#[derive(Clone, Copy, Debug)]
enum Step {
    Campaign { node: usize, term: u64 },
    Vote { node: usize },
    Elect { node: usize, votes: u64, now: u64 },
    Propose { node: usize, cmd: u64 },
    Prepare { node: usize, peer: u64 },
    Append { node: usize },
    Acknowledge { node: usize, peer: u64, now: u64 },
    Cut { frame: Frame, len: u64 },
    Flip { frame: Frame, at: u64, xor: u64 },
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

/// The Rust worker's path. Under Bazel the name has no directory and is
/// found on `PATH`.
fn rust_worker() -> PathBuf {
    let name = Path::new(REPLICA_NAME);
    if name.components().count() > 1 {
        return std::fs::canonicalize(name).unwrap();
    }
    std::env::split_paths(&std::env::var_os("PATH").unwrap())
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("no {REPLICA_NAME} on PATH"))
}

fn package() -> PathBuf {
    for base in [
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."),
        PathBuf::from("."),
    ] {
        let dir = base.join(PACKAGE);
        if dir.is_dir() {
            return std::fs::canonicalize(dir).unwrap();
        }
    }
    panic!("no {PACKAGE} beside the test")
}

/// A worker process and its connection.
struct Worker {
    child: Child,
    socket: TcpStream,
    hello: Value,
}

impl Worker {
    fn start(exe: &Path, id: u32, dir: &Path) -> Self {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let child = Command::new(exe)
            .arg(WORKER_FLAG)
            .arg(listener.local_addr().unwrap().port().to_string())
            .arg(id.to_string())
            .arg(NODES.to_string())
            .arg(dir)
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        socket.set_write_timeout(Some(TIMEOUT)).unwrap();
        let mut worker = Self {
            child,
            socket,
            hello: Value::Null,
        };
        worker.hello = worker.recv().expect("the worker's first message");
        worker
    }

    fn send(&mut self, request: &Request) {
        let bytes = serde_json::to_vec(request).unwrap();
        let length = u32::try_from(bytes.len()).unwrap();
        // A refused request closes the connection: the write may fail then.
        let _ = self.socket.write_all(&length.to_be_bytes());
        let _ = self.socket.write_all(&bytes);
    }

    fn recv(&mut self) -> Option<Value> {
        let mut header = [0; LENGTH_BYTES];
        self.socket.read_exact(&mut header).ok()?;
        let mut bytes = vec![0; u32::from_be_bytes(header) as usize];
        self.socket.read_exact(&mut bytes).ok()?;
        Some(serde_json::from_slice(&bytes).unwrap())
    }

    /// The reply, or `None` once the worker has ended; the exit code is
    /// then `Err`.
    fn call(&mut self, request: &Request) -> Result<Value, Option<i32>> {
        self.send(request);
        self.recv()
            .ok_or_else(|| self.child.wait().ok().and_then(|status| status.code()))
    }
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Three workers of one kind and the frames the script holds.
struct Cluster {
    workers: Vec<Worker>,
    vote: Vec<u8>,
    batch: Vec<u8>,
    batch_last: u64,
    reply: Vec<u8>,
    ended: Vec<Option<i32>>,
}

impl Cluster {
    fn start(exe: &Path, root: &Path) -> Self {
        Self {
            workers: (0..NODES)
                .map(|id| {
                    let dir = root.join(id.to_string());
                    Worker::start(exe, id, &dir)
                })
                .collect(),
            vote: Vec::new(),
            batch: Vec::new(),
            batch_last: 0,
            reply: Vec::new(),
            ended: vec![None; NODES as usize],
        }
    }

    fn frame_mut(&mut self, frame: Frame) -> &mut Vec<u8> {
        match frame {
            Frame::Vote => &mut self.vote,
            Frame::Batch => &mut self.batch,
            Frame::Reply => &mut self.reply,
        }
    }

    /// Runs one step. The result is what each request returned: a reply, an
    /// exit code of a worker that refused it, or nothing for a step with no
    /// request.
    fn step(&mut self, step: Step) -> Option<Result<Value, Option<i32>>> {
        let (node, request) = match step {
            Step::Campaign { node, term } => (node, Request::Campaign(term)),
            Step::Vote { node } => (node, Request::Vote(self.vote.clone())),
            Step::Elect { node, votes, now } => (node, Request::Elect { votes, now }),
            Step::Propose { node, cmd } => (node, Request::Propose(cmd)),
            Step::Prepare { node, peer } => (node, Request::Prepare(peer as u32)),
            Step::Append { node } => (node, Request::Append(self.batch.clone())),
            Step::Acknowledge { node, peer, now } => (
                node,
                Request::Acknowledge {
                    peer: peer as u32,
                    last: self.batch_last,
                    now,
                    frame: self.reply.clone(),
                },
            ),
            Step::Cut { frame, len } => {
                let bytes = self.frame_mut(frame);
                if (len as usize) < bytes.len() {
                    bytes.truncate(len as usize);
                }
                return None;
            }
            Step::Flip { frame, at, xor } => {
                if let Some(byte) = self.frame_mut(frame).get_mut(at as usize) {
                    *byte ^= xor as u8;
                }
                return None;
            }
        };
        if self.ended[node].is_some() {
            return None;
        }
        let outcome = self.workers[node].call(&request);
        match (&step, &outcome) {
            (Step::Campaign { .. }, Ok(frame)) => self.vote = bytes_of(frame),
            (Step::Append { .. }, Ok(frame)) => self.reply = bytes_of(frame),
            (Step::Prepare { .. }, Ok(pair)) => {
                self.batch_last = pair[0].as_u64().unwrap();
                self.batch = bytes_of(&pair[1]);
            }
            (_, Err(code)) => self.ended[node] = Some(code.unwrap_or(i32::MIN)),
            _ => {}
        }
        Some(outcome)
    }
}

fn bytes_of(value: &Value) -> Vec<u8> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|b| b.as_u64().unwrap() as u8)
        .collect()
}

/// One step chosen from what the script has done so far.
fn choose(rng: &mut SplitMix, clock: u64, term: &mut u64, prepared: (usize, u64)) -> Step {
    let node = rng.range(0, u64::from(NODES) - 1) as usize;
    match rng.range(0, CHOICES - 1) {
        CAMPAIGN_FIRST..=CAMPAIGN_LAST => {
            *term += rng.range(0, MAX_TERM_STEP);
            Step::Campaign { node, term: *term }
        }
        VOTE_FIRST..=VOTE_LAST => Step::Vote { node },
        ELECT_CHOICE => Step::Elect {
            node,
            votes: rng.range(0, MAX_VOTES),
            now: clock,
        },
        PROPOSE_FIRST..=PROPOSE_LAST => Step::Propose {
            node,
            cmd: rng.range(0, MAX_COMMAND),
        },
        PREPARE_FIRST..=PREPARE_LAST => {
            let peer = if rng.chance(RARE_CHANCE) {
                rng.range(0, MAX_PEER)
            } else {
                (node as u64 + rng.range(PEER_STEP_FIRST, PEER_STEP_LAST)) % u64::from(NODES)
            };
            Step::Prepare { node, peer }
        }
        APPEND_FIRST..=APPEND_LAST => Step::Append {
            node: if rng.chance(LIKELY_CHANCE) {
                prepared.1 as usize % NODES as usize
            } else {
                node
            },
        },
        ACK_FIRST..=ACK_LAST => {
            let (node, peer) = if rng.chance(LIKELY_CHANCE) {
                prepared
            } else {
                (node, rng.range(0, MAX_PEER))
            };
            Step::Acknowledge {
                node,
                peer,
                now: clock,
            }
        }
        DAMAGE_CHOICE => {
            let frame = match rng.range(0, FRAME_KINDS - 1) {
                VOTE_FRAME => Frame::Vote,
                BATCH_FRAME => Frame::Batch,
                _ => Frame::Reply,
            };
            if rng.chance(EVEN_CHANCE) {
                Step::Cut {
                    frame,
                    len: rng.range(0, MAX_FRAME_LEN),
                }
            } else {
                Step::Flip {
                    frame,
                    at: rng.range(0, MAX_FRAME_LEN),
                    xor: rng.range(1, MAX_FLIP),
                }
            }
        }
        // Nothing to do: the frames stay as they are.
        _ => Step::Cut {
            frame: Frame::Vote,
            len: NO_CUT,
        },
    }
}

/// What the script did on one cluster: every outcome in order.
fn run_script(seed: u64, exe: &Path, root: &Path) -> Vec<String> {
    let mut cluster = Cluster::start(exe, root);
    let mut log = Vec::new();
    for worker in &cluster.workers {
        // The first message holds the process id, which differs.
        let hello = worker.hello.as_array().unwrap();
        log.push(format!("hello {} {}", hello[1], hello[2]));
    }
    let mut rng = SplitMix(seed);
    let mut clock = 0;
    let mut term = 0;
    let mut prepared = (0, 0);
    for index in 0..STEPS {
        clock += rng.range(0, MAX_TICK);
        let step = choose(&mut rng, clock, &mut term, prepared);
        if let Step::Prepare { node, peer } = step {
            prepared = (node, peer);
        }
        let outcome = cluster.step(step);
        log.push(format!("{index} {step:?} {outcome:?}"));
    }
    for node in 0..NODES as usize {
        if cluster.ended[node].is_none() {
            let outcome = cluster.workers[node].call(&Request::Shutdown);
            let code = cluster.workers[node].child.wait().unwrap().code();
            log.push(format!("shutdown {node} {outcome:?} {code:?}"));
        }
    }
    log
}

#[test]
fn vesper_worker_matches_the_rust_worker_on_chorus_requests() {
    // The worker's system bindings are the Linux ones.
    if !cfg!(target_os = "linux") {
        eprintln!("skipped: the worker binds Linux system calls");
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
    let scratch = tempfile::tempdir().unwrap();
    let vesper_worker = scratch.path().join("vesper-tempest-replica");
    let built = Command::new(compiler)
        .arg("build")
        .arg(package())
        .arg("-o")
        .arg(&vesper_worker)
        .output()
        .unwrap();
    assert!(
        built.status.success(),
        "vesper build {PACKAGE}: {}",
        String::from_utf8_lossy(&built.stderr)
    );
    let rust_worker = rust_worker();
    let mut refused = 0;
    for n in 0..SCRIPTS {
        let seed = n * SEED_STRIDE + 1;
        let rust_root = scratch.path().join(format!("rust-{n}"));
        let vesper_root = scratch.path().join(format!("vesper-{n}"));
        let expected = run_script(seed, &rust_worker, &rust_root);
        let got = run_script(seed, &vesper_worker, &vesper_root);
        for (line, (a, b)) in expected.iter().zip(&got).enumerate() {
            assert_eq!(a, b, "seed {seed}: outcomes differ at line {line}");
        }
        assert_eq!(expected.len(), got.len(), "seed {seed}: lengths differ");
        refused += expected.iter().filter(|line| line.contains("Err")).count();
    }
    assert!(refused > 0, "no request was refused");
}
