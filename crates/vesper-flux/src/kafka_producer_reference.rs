//! The Rust producer state that `@vesper/flux-client` replaced, the
//! reference of the differential test and the ABBA timing below. Both
//! producers drive the same scripted broker, and every request frame,
//! result, error and state flag must match.
use super::{ProducerLink, ProducerState};
use crate::Error;
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use super::super::client::{GROUP, GroupOffsets, TXN};
use super::super::codec::{self, Head};
use super::super::wire::{
    Fail, KResult, KafkaCompression, KafkaRecord, ProducerStamp, VERSIONS, api, code, encode_batch,
};

struct Reference {
    txn: Option<String>,
    pid: (i64, i16),
    seqs: BTreeMap<(String, i32), i32>,
    in_txn: bool,
    partitions: BTreeSet<(String, i32)>,
    groups: BTreeSet<String>,
    compression: KafkaCompression,
    fenced: bool,
}

fn fenced_code(e: &Fail) -> bool {
    matches!(
        e.code(),
        Some(code::INVALID_PRODUCER_EPOCH | code::PRODUCER_FENCED | code::FENCED_INSTANCE_ID)
    )
}

impl Reference {
    fn init(
        link: &mut impl ProducerLink,
        txn: Option<String>,
        timeout: Duration,
        compression: KafkaCompression,
    ) -> KResult<Self> {
        let (pid, _) = link.init_producer(txn.as_deref(), timeout)?;
        Ok(Self {
            txn,
            pid,
            seqs: BTreeMap::new(),
            in_txn: false,
            partitions: BTreeSet::new(),
            groups: BTreeSet::new(),
            compression,
            fenced: false,
        })
    }

    fn guard(&self) -> KResult<()> {
        if self.fenced {
            return Err(Fail::Code(code::PRODUCER_FENCED, "producer".into()));
        }
        Ok(())
    }

    fn open_txn(&self) -> KResult<String> {
        self.txn
            .clone()
            .ok_or(Fail::Local(Error::Kafka("not a transactional producer")))
    }

    fn require_open(&self) -> KResult<()> {
        if !self.in_txn {
            return Err(Fail::Local(Error::Kafka("no open transaction")));
        }
        Ok(())
    }

    fn fence_on<T>(&mut self, r: KResult<T>) -> KResult<T> {
        if let Err(e) = &r
            && fenced_code(e)
        {
            self.fenced = true;
        }
        r
    }

    fn begin(&mut self) -> KResult<()> {
        self.guard()?;
        self.open_txn()?;
        if self.in_txn {
            return Err(Fail::Local(Error::Kafka("transaction already open")));
        }
        self.in_txn = true;
        self.partitions.clear();
        self.groups.clear();
        Ok(())
    }

    fn prepare(
        &mut self,
        link: &mut impl ProducerLink,
        topic: &str,
        partition: i32,
        records: &[KafkaRecord],
    ) -> KResult<Vec<u8>> {
        self.guard()?;
        if self.txn.is_some() {
            self.require_open()?;
        }
        let key = (topic.to_string(), partition);
        if let Some(txn) = self.txn.clone()
            && !self.partitions.contains(&key)
        {
            let pid = self.pid;
            let r = link.coordinated(
                &mut (),
                TXN,
                &txn,
                api::ADD_PARTITIONS_TO_TXN,
                |_, h| codec::add_partitions_request(h, &txn, pid, topic, partition),
                |_, body| codec::add_partitions(body),
            );
            self.fence_on(r)?;
            self.partitions.insert(key.clone());
        }
        let seq = self.seqs.get(&key).copied().unwrap_or(0);
        let n = i32::try_from(records.len()).map_err(|_| Fail::Local(Error::Overflow))?;
        let batch = encode_batch(
            records,
            self.compression,
            ProducerStamp {
                id: self.pid.0,
                epoch: self.pid.1,
                sequence: seq,
                transactional: self.txn.is_some(),
            },
        )?;
        let next = if seq > i32::MAX - n {
            n - (i32::MAX - seq) - 1
        } else {
            seq + n
        };
        self.seqs.insert(key, next);
        Ok(batch)
    }

    fn deliver(
        &mut self,
        link: &mut impl ProducerLink,
        topic: &str,
        partition: i32,
        batch: &[u8],
    ) -> KResult<i64> {
        let txn = self.txn.clone();
        let r = link.to_leader(
            &mut (),
            topic,
            partition,
            api::PRODUCE,
            |_, h| codec::produce_request(h, txn.as_deref(), topic, partition, batch),
            |_, body| codec::produce(body, topic, partition),
        );
        self.fence_on(r)
    }

    fn send_offsets(&mut self, link: &mut impl ProducerLink, o: &GroupOffsets) -> KResult<()> {
        self.guard()?;
        let txn = self.open_txn()?;
        self.require_open()?;
        let pid = self.pid;
        if !self.groups.contains(&o.group) {
            let r = link.coordinated(
                &mut (),
                TXN,
                &txn,
                api::ADD_OFFSETS_TO_TXN,
                |_, h| codec::add_offsets_request(h, &txn, pid, &o.group),
                |_, body| codec::code(body, "add offsets to txn"),
            );
            self.fence_on(r)?;
            self.groups.insert(o.group.clone());
        }
        let r = link.coordinated(
            &mut (),
            GROUP,
            &o.group,
            api::TXN_OFFSET_COMMIT,
            |_, h| {
                codec::txn_offset_commit_request(
                    h,
                    &txn,
                    &o.group,
                    pid,
                    o.generation,
                    &o.member_id,
                    o.instance_id.as_deref(),
                    &o.offsets,
                )
            },
            |_, body| codec::offset_errors(body, true, "txn offset commit"),
        );
        self.fence_on(r)
    }

    fn end(&mut self, link: &mut impl ProducerLink, commit: bool) -> KResult<()> {
        self.guard()?;
        let txn = self.open_txn()?;
        self.require_open()?;
        if self.partitions.is_empty() && self.groups.is_empty() {
            self.in_txn = false;
            return Ok(());
        }
        let pid = self.pid;
        let r = link.coordinated(
            &mut (),
            TXN,
            &txn,
            api::END_TXN,
            |_, h| codec::end_txn_request(h, &txn, pid, commit),
            |_, body| codec::code(body, "end txn"),
        );
        let r = self.fence_on(r);
        if r.is_ok() {
            self.in_txn = false;
        }
        r
    }
}

/// A seeded xorshift generator: the same script for both producers.
struct Rng(u64);
impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % n
    }
}

/// The attempts the scripted broker allows a retriable failure.
const ATTEMPTS: usize = 3;
/// One reply in this many carries an error.
const ERROR_ONE_IN: u64 = 6;
/// One reply in this many is cut short.
const TRUNCATED_ONE_IN: u64 = 23;
/// Broker error codes: retriable, fencing, duplicate and permanent ones.
const ERRORS: &[i16] = &[
    code::UNKNOWN_TOPIC_OR_PARTITION,
    code::NOT_LEADER_OR_FOLLOWER,
    code::NOT_COORDINATOR,
    code::CONCURRENT_TRANSACTIONS,
    code::INVALID_PRODUCER_EPOCH,
    code::PRODUCER_FENCED,
    code::FENCED_INSTANCE_ID,
    code::DUPLICATE_SEQUENCE_NUMBER,
    code::CORRUPT_MESSAGE,
];
const PRODUCER_ID: i64 = 4000;
const EPOCH: i16 = 3;
const CLIENT_ID: &str = "producer";

/// A broker that answers from a seeded script and records every frame.
struct Script {
    rng: Rng,
    corr: i32,
    errors: bool,
    log: Vec<Vec<u8>>,
}

fn put_string(out: &mut Vec<u8>, text: &str) {
    out.extend_from_slice(&(text.len() as i16).to_be_bytes());
    out.extend_from_slice(text.as_bytes());
}

impl Script {
    fn new(seed: u64, errors: bool) -> Self {
        Self {
            rng: Rng::new(seed),
            corr: 0,
            errors,
            log: Vec::new(),
        }
    }

    fn head(&mut self, api_key: i16) -> Head<'static> {
        self.corr += 1;
        let version = VERSIONS
            .iter()
            .find(|(k, _, _)| *k == api_key)
            .expect("spoken API")
            .1;
        Head {
            version,
            corr: self.corr,
            cid: CLIENT_ID,
        }
    }

    fn reply(&mut self, api_key: i16, partition: i32) -> Vec<u8> {
        let error = if self.errors && self.rng.below(ERROR_ONE_IN) == 0 {
            ERRORS[self.rng.below(ERRORS.len() as u64) as usize]
        } else {
            code::NONE
        };
        let throttle = 0i32.to_be_bytes();
        let mut out = Vec::new();
        match api_key {
            api::INIT_PRODUCER_ID => {
                out.extend_from_slice(&throttle);
                out.extend_from_slice(&error.to_be_bytes());
                out.extend_from_slice(&PRODUCER_ID.to_be_bytes());
                out.extend_from_slice(&EPOCH.to_be_bytes());
            }
            api::ADD_PARTITIONS_TO_TXN => {
                out.extend_from_slice(&throttle);
                out.extend_from_slice(&1i32.to_be_bytes());
                put_string(&mut out, "t");
                out.extend_from_slice(&1i32.to_be_bytes());
                out.extend_from_slice(&partition.to_be_bytes());
                out.extend_from_slice(&error.to_be_bytes());
            }
            api::TXN_OFFSET_COMMIT => {
                // Flexible: compact arrays and strings, empty tag buffers.
                out.extend_from_slice(&throttle);
                out.extend_from_slice(&[2, 2, b't', 2]);
                out.extend_from_slice(&partition.to_be_bytes());
                out.extend_from_slice(&error.to_be_bytes());
                out.extend_from_slice(&[0, 0, 0]);
            }
            api::PRODUCE => {
                out.extend_from_slice(&1i32.to_be_bytes());
                put_string(&mut out, "t");
                out.extend_from_slice(&1i32.to_be_bytes());
                out.extend_from_slice(&partition.to_be_bytes());
                out.extend_from_slice(&error.to_be_bytes());
                out.extend_from_slice(&i64::from(self.corr).to_be_bytes());
                out.extend_from_slice(&(-1i64).to_be_bytes());
                out.extend_from_slice(&0i64.to_be_bytes());
                out.extend_from_slice(&0i32.to_be_bytes());
                put_string(&mut out, "refused");
                out.extend_from_slice(&throttle);
            }
            _ => {
                out.extend_from_slice(&throttle);
                out.extend_from_slice(&error.to_be_bytes());
            }
        }
        if self.errors && self.rng.below(TRUNCATED_ONE_IN) == 0 {
            let keep = self.rng.below(out.len() as u64) as usize;
            out.truncate(keep);
        }
        out
    }

    fn exchange<S, T>(
        &mut self,
        state: &mut S,
        api_key: i16,
        partition: i32,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<T>,
    ) -> KResult<T> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let head = self.head(api_key);
            let frame = encode(state, &head)?;
            self.log.push(frame);
            let body = self.reply(api_key, partition);
            match accept(state, &body) {
                Err(e) if e.retriable() && attempt < ATTEMPTS => {}
                other => return other,
            }
        }
    }
}

impl ProducerLink for Script {
    fn init_producer(
        &mut self,
        txn: Option<&str>,
        _timeout: Duration,
    ) -> KResult<((i64, i16), Vec<u8>)> {
        const TIMEOUT_MS: i32 = 60_000;
        let head = self.head(api::INIT_PRODUCER_ID);
        self.log
            .push(codec::init_producer_request(&head, txn, TIMEOUT_MS)?);
        let body = self.reply(api::INIT_PRODUCER_ID, 0);
        Ok((codec::init_producer(&body)?, body))
    }

    fn coordinated<S>(
        &mut self,
        state: &mut S,
        _kind: i8,
        _key: &str,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<()>,
    ) -> KResult<()> {
        self.exchange(state, api_key, 0, encode, accept)
    }

    fn to_leader<S>(
        &mut self,
        state: &mut S,
        _topic: &str,
        partition: i32,
        api_key: i16,
        encode: impl Fn(&mut S, &Head) -> KResult<Vec<u8>>,
        accept: impl Fn(&mut S, &[u8]) -> KResult<i64>,
    ) -> KResult<i64> {
        self.exchange(state, api_key, partition, encode, accept)
    }
}

#[derive(Debug)]
enum Op {
    Begin,
    Send(&'static str, i32, usize),
    Offsets(&'static str),
    End(bool),
}

const TOPICS: &[&str] = &["a", "bb"];
const GROUPS: &[&str] = &["g", "h"];
const PARTITIONS: u64 = 3;
/// A batch has fewer records than this; zero is the empty batch.
const BATCH_RECORDS: u64 = 4;
const CODECS: &[KafkaCompression] = &[
    KafkaCompression::None,
    KafkaCompression::Gzip,
    KafkaCompression::Snappy,
    KafkaCompression::Lz4,
    KafkaCompression::Zstd,
];

fn next_op(rng: &mut Rng) -> Op {
    let pick = |rng: &mut Rng, of: &[&'static str]| of[rng.below(of.len() as u64) as usize];
    match rng.below(8) {
        0 => Op::Begin,
        1 => Op::Offsets(pick(rng, GROUPS)),
        2 => Op::End(rng.below(2) == 0),
        _ => Op::Send(
            pick(rng, TOPICS),
            rng.below(PARTITIONS) as i32,
            rng.below(BATCH_RECORDS) as usize,
        ),
    }
}

fn records(count: usize) -> Vec<KafkaRecord> {
    (0..count)
        .map(|i| KafkaRecord {
            key: Some(vec![i as u8]),
            value: Some(vec![i as u8; 16]),
            headers: BTreeMap::new(),
            timestamp: 1_000 + i as i64,
        })
        .collect()
}

fn offsets(group: &str) -> GroupOffsets {
    GroupOffsets {
        group: group.into(),
        generation: -1,
        member_id: String::new(),
        instance_id: None,
        offsets: vec![("a".into(), 0, 7, "meta".into())],
    }
}

fn shown<T: std::fmt::Debug>(r: KResult<T>) -> String {
    format!("{r:?}")
}

fn run_rust(p: &mut Reference, link: &mut Script, op: &Op) -> String {
    match *op {
        Op::Begin => shown(p.begin()),
        Op::Send(topic, partition, count) => shown(
            p.prepare(link, topic, partition, &records(count))
                .and_then(|batch| p.deliver(link, topic, partition, &batch)),
        ),
        Op::Offsets(group) => shown(p.send_offsets(link, &offsets(group))),
        Op::End(commit) => shown(p.end(link, commit)),
    }
}

fn run_vesper(p: &mut ProducerState, link: &mut Script, op: &Op) -> String {
    match *op {
        Op::Begin => shown(p.begin()),
        Op::Send(topic, partition, count) => shown(
            p.prepare(link, topic, partition, &records(count))
                .and_then(|batch| p.deliver(link, topic, partition, &batch)),
        ),
        Op::Offsets(group) => shown(p.send_offsets(link, &offsets(group))),
        Op::End(commit) => shown(p.end(link, commit)),
    }
}

#[test]
fn vesper_producer_matches_the_rust_producer() {
    const SCRIPTS: u64 = 600;
    const OPS: usize = 60;
    let (mut cases, mut succeeded) = (0u64, 0u64);
    for seed in 0..SCRIPTS {
        let txn = (seed % 4 != 0).then(|| "txn".to_string());
        let codec = CODECS[(seed as usize / 4) % CODECS.len()];
        // Every eighth script's broker never fails.
        let errors = seed % 8 != 1;
        let (mut a, mut b) = (Script::new(seed, errors), Script::new(seed, errors));
        let timeout = Duration::from_secs(60);
        let rust = Reference::init(&mut a, txn.clone(), timeout, codec);
        let vesper = ProducerState::init(&mut b, txn, timeout, codec);
        cases += 1;
        let (mut rust, mut vesper) = match (rust, vesper) {
            (Ok(r), Ok(v)) => (r, v),
            (r, v) => {
                assert_eq!(
                    shown(r.map(|_| ())),
                    shown(v.map(|_| ())),
                    "seed {seed} init"
                );
                continue;
            }
        };
        assert_eq!(rust.pid, vesper.pid);
        let mut ops = Rng::new(!seed);
        for step in 0..OPS {
            let op = next_op(&mut ops);
            let expected = run_rust(&mut rust, &mut a, &op);
            let actual = run_vesper(&mut vesper, &mut b, &op);
            assert_eq!(expected, actual, "seed {seed} step {step} {op:?}");
            assert_eq!(a.log, b.log, "seed {seed} step {step} {op:?} frames");
            assert_eq!(
                rust.fenced,
                vesper.fenced(),
                "seed {seed} step {step} {op:?}"
            );
            assert_eq!(
                rust.in_txn,
                vesper.in_txn(),
                "seed {seed} step {step} {op:?}"
            );
            cases += 1;
            succeeded += u64::from(expected.starts_with("Ok"));
        }
    }
    // The scripts reach the success paths, not only the refusals.
    assert!(succeeded > cases / 10, "{succeeded} of {cases} succeeded");
    println!("flip-gate differential differences=0 cases={cases}");
}

/// Batches each ABBA sample prepares and delivers.
const ABBA_BATCHES: usize = 2_000;
const ABBA_RECORDS: usize = 100;
const ABBA_SAMPLES: usize = 9;

#[test]
#[ignore = "timing"]
fn producer_abba() {
    let batch = records(ABBA_RECORDS);
    let timeout = Duration::from_secs(60);
    let rust = || {
        let mut link = Script::new(0, false);
        let mut p = Reference::init(&mut link, None, timeout, KafkaCompression::None).unwrap();
        let start = Instant::now();
        for i in 0..ABBA_BATCHES {
            let partition = (i as u64 % PARTITIONS) as i32;
            let b = p.prepare(&mut link, "a", partition, &batch).unwrap();
            p.deliver(&mut link, "a", partition, &b).unwrap();
            link.log.clear();
        }
        start.elapsed().as_nanos()
    };
    let vesper = || {
        let mut link = Script::new(0, false);
        let mut p = ProducerState::init(&mut link, None, timeout, KafkaCompression::None).unwrap();
        let start = Instant::now();
        for i in 0..ABBA_BATCHES {
            let partition = (i as u64 % PARTITIONS) as i32;
            let b = p.prepare(&mut link, "a", partition, &batch).unwrap();
            p.deliver(&mut link, "a", partition, &b).unwrap();
            link.log.clear();
        }
        start.elapsed().as_nanos()
    };
    let pairs: Vec<(u128, u128)> = (0..ABBA_SAMPLES)
        .map(|_| {
            let (a1, b1, b2, a2) = (rust(), vesper(), vesper(), rust());
            ((a1 + a2) / 2, (b1 + b2) / 2)
        })
        .collect();
    let mut ratios: Vec<f64> = pairs.iter().map(|(r, v)| *v as f64 / *r as f64).collect();
    ratios.sort_by(f64::total_cmp);
    let text: Vec<String> = pairs.iter().map(|(r, v)| format!("{r}:{v}")).collect();
    println!("flip-gate pairs producer {}", text.join(" "));
    println!(
        "producer median Vesper/Rust {:.3}",
        ratios[ABBA_SAMPLES / 2]
    );
}
