//! The Vesper descriptor decoder and renderer against the serde_json ones they
//! replaced: the same descriptors accepted and refused, and for every one they
//! accept the same output, exit status and failure text on the same frames.
use super::{Outputs, finish, reference};
use crate::pulse::Completed;
use serde_json::{Value, json};
use std::fmt::Write as _;
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};
use vesper_fiber_abi::abi::{OutputShape, OutputSlot, SessionOutputs, exit};

const SEEDS: u64 = 1_500;
const MUTATIONS_PER_SEED: u64 = 24;
const FRAMES_PER_DESCRIPTOR: u64 = 6;
const SEED_SPREAD: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX_A: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX_B: u64 = 0x94D0_49BB_1331_11EB;
const MIX_SHIFT_A: u32 = 30;
const MIX_SHIFT_B: u32 = 27;
const MIX_SHIFT_C: u32 = 31;
const MAX_SHAPE_DEPTH: u64 = 4;
const MAX_FIELDS: u64 = 4;
const MAX_VARIANTS: u64 = 3;
const MAX_FAILURES: u64 = 3;
const MAX_FRAME_WORDS: u64 = 12;
const WORD_BYTES: u64 = 8;
const MAX_OFFSET_WORDS: u64 = 10;
const BIT_WIDTHS: [u32; 9] = [1, 7, 8, 16, 31, 32, 33, 63, 64];
/// Widths a descriptor may carry that no integer has.
const BAD_WIDTHS: [u32; 3] = [0, 65, u32::MAX];
const STATUSES: [u64; 5] = [
    exit::COMPLETE,
    exit::COMPLETE,
    exit::FAILED,
    exit::CANCELLED,
    exit::ABI_VIOLATION,
];
const FRAME_WORDS: [u64; 8] = [
    0,
    1,
    2,
    3,
    0x80,
    0xFFFF_FFFF,
    0x8000_0000_0000_0000,
    u64::MAX,
];
const RESULT_WORDS: [u64; 7] = [0, 1, 2, 3, 0xFFFF_FFFF, 0x1_0000_0001, u64::MAX];
const SPACES: [&str; 5] = ["", "", " ", "\n", "\t \r\n"];
/// Names that exercise the writer's escapes, the sort and duplicate keys.
const NAMES: [&str; 14] = [
    "a",
    "b",
    "ab",
    "Z",
    "x\"y",
    "back\\slash",
    "line\nbreak",
    "tab\there",
    "bell\u{7}",
    "del\u{7f}",
    "é",
    "日本",
    "snow\u{1F600}man",
    "",
];

pub(crate) struct Rng(u64);

impl Rng {
    pub(crate) fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(SEED_SPREAD))
    }

    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(SEED_SPREAD);
        let mut z = self.0;
        z = (z ^ (z >> MIX_SHIFT_A)).wrapping_mul(MIX_A);
        z = (z ^ (z >> MIX_SHIFT_B)).wrapping_mul(MIX_B);
        z ^ (z >> MIX_SHIFT_C)
    }

    pub(crate) fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }

    pub(crate) fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
        &items[self.below(items.len() as u64) as usize]
    }

    pub(crate) fn chance(&mut self, one_in: u64) -> bool {
        self.below(one_in) == 0
    }
}

fn slot(rng: &mut Rng, depth: u64) -> OutputSlot {
    let offset = if rng.chance(40) {
        rng.next() as u32
    } else {
        (rng.below(MAX_OFFSET_WORDS) * WORD_BYTES) as u32
    };
    OutputSlot {
        name: (*rng.pick(&NAMES)).to_string(),
        offset,
        shape: shape(rng, depth),
    }
}

fn slots(rng: &mut Rng, depth: u64) -> Vec<OutputSlot> {
    (0..rng.below(MAX_FIELDS + 1))
        .map(|_| slot(rng, depth))
        .collect()
}

fn shape(rng: &mut Rng, depth: u64) -> OutputShape {
    let kinds = if depth >= MAX_SHAPE_DEPTH { 3 } else { 5 };
    match rng.below(kinds) {
        0 => OutputShape::Integer {
            signed: rng.chance(2),
            bits: if rng.chance(30) {
                *rng.pick(&BAD_WIDTHS)
            } else {
                *rng.pick(&BIT_WIDTHS)
            },
        },
        1 => OutputShape::Bool,
        2 => OutputShape::Unit,
        3 => OutputShape::Product(slots(rng, depth + 1)),
        _ => OutputShape::Enum(
            (0..rng.below(MAX_VARIANTS + 1))
                .map(|_| ((*rng.pick(&NAMES)).to_string(), slots(rng, depth + 1)))
                .collect(),
        ),
    }
}

pub(crate) fn outputs(rng: &mut Rng) -> SessionOutputs {
    SessionOutputs {
        result: if rng.chance(4) {
            None
        } else {
            Some(slot(rng, 0))
        },
        failures: (0..rng.below(MAX_FAILURES + 1))
            .map(|_| slot(rng, 0))
            .collect(),
    }
}

fn frame(rng: &mut Rng) -> Vec<u8> {
    let words = rng.below(MAX_FRAME_WORDS + 1);
    let mut bytes = Vec::new();
    for _ in 0..words {
        let word = if rng.chance(3) {
            rng.next()
        } else {
            *rng.pick(&FRAME_WORDS)
        };
        bytes.extend_from_slice(&word.to_le_bytes());
    }
    // A ragged tail, so a word can be cut short.
    if rng.chance(4) {
        bytes.truncate(bytes.len().saturating_sub(rng.below(WORD_BYTES) as usize));
    }
    bytes
}

fn completion(rng: &mut Rng) -> Completed {
    Completed {
        status: *rng.pick(&STATUSES),
        result: *rng.pick(&RESULT_WORDS),
        data: frame(rng),
    }
}

/// How a finished session ends: its status, what it printed, its error.
type Ending = (Result<i32, String>, Vec<u8>);

fn rust_ending(done: &Completed, outputs: Option<&SessionOutputs>) -> Ending {
    let mut out = Vec::new();
    let status = reference::finish(done, outputs, &mut out);
    (status, out)
}

fn port_ending(done: &Completed, outputs: Option<&Outputs>) -> Ending {
    let mut out = Vec::new();
    let status = finish(done, outputs, &mut out);
    (status, out)
}

/// A random JSON value that is not a descriptor member, to ignore.
fn extra(rng: &mut Rng, depth: u64) -> Value {
    match rng.below(if depth > 2 { 5 } else { 7 }) {
        0 => Value::Null,
        1 => Value::Bool(rng.chance(2)),
        2 => Value::from(-(rng.below(1000) as i64)),
        3 => Value::from(rng.below(1000) as f64 / 8.0),
        4 => Value::String((*rng.pick(&NAMES)).to_string()),
        5 => Value::Array((0..rng.below(3)).map(|_| extra(rng, depth + 1)).collect()),
        _ => Value::Object(
            (0..rng.below(3))
                .map(|i| (format!("k{i}"), extra(rng, depth + 1)))
                .collect(),
        ),
    }
}

/// Write `text` as a JSON string, escaping some of it the long way.
fn string(rng: &mut Rng, text: &str, out: &mut String) {
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => write!(out, "\\u{:04x}", c as u32).unwrap(),
            c if !c.is_ascii() && rng.chance(2) => {
                let mut units = [0u16; 2];
                for unit in c.encode_utf16(&mut units) {
                    write!(out, "\\u{unit:04X}").unwrap();
                }
            }
            c if c.is_ascii_alphabetic() && rng.chance(12) => {
                write!(out, "\\u{:04x}", c as u32).unwrap()
            }
            '/' if rng.chance(2) => out.push_str("\\/"),
            c => out.push(c),
        }
    }
    out.push('"');
}

fn space(rng: &mut Rng, out: &mut String) {
    out.push_str(rng.pick(&SPACES));
}

/// Write `value` with its members in a random order, spaces between tokens,
/// escaped strings and, when `noisy`, members the descriptor does not know.
fn emit(rng: &mut Rng, value: &Value, noisy: bool, out: &mut String) {
    match value {
        Value::Object(map) => {
            let mut members: Vec<(String, Value)> =
                map.iter().map(|(k, v)| (k.clone(), v.clone())).collect();
            if noisy && !map.is_empty() && map.keys().any(|k| k == "name" || k == "failures") {
                members.push(("x-note".into(), extra(rng, 0)));
            }
            for i in (1..members.len()).rev() {
                members.swap(i, rng.below(i as u64 + 1) as usize);
            }
            out.push('{');
            space(rng, out);
            for (i, (key, member)) in members.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    space(rng, out);
                }
                string(rng, key, out);
                space(rng, out);
                out.push(':');
                space(rng, out);
                emit(rng, member, noisy, out);
                space(rng, out);
            }
            out.push('}');
        }
        Value::Array(items) => {
            out.push('[');
            space(rng, out);
            for (i, item) in items.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                    space(rng, out);
                }
                emit(rng, item, noisy, out);
                space(rng, out);
            }
            out.push(']');
        }
        Value::String(text) => string(rng, text, out),
        other => out.push_str(&other.to_string()),
    }
}

/// Rewrite nodes of a serialized descriptor into the other forms serde reads:
/// a struct as a sequence of its fields, a unit variant under its own key as
/// null. Each node changes with one chance in two, so the forms mix.
fn other_forms(rng: &mut Rng, value: &Value) -> Value {
    match value {
        Value::Array(items) => Value::Array(items.iter().map(|v| other_forms(rng, v)).collect()),
        Value::String(name) if (name == "Bool" || name == "Unit") && rng.chance(2) => {
            json!({ name.as_str(): null })
        }
        Value::Object(map) => {
            let members: Vec<(String, Value)> = map
                .iter()
                .map(|(k, v)| (k.clone(), other_forms(rng, v)))
                .collect();
            let keys: Vec<&str> = members.iter().map(|(k, _)| k.as_str()).collect();
            let field = |name: &str| {
                members
                    .iter()
                    .find(|(k, _)| k == name)
                    .map(|(_, v)| v.clone())
                    .unwrap_or(Value::Null)
            };
            if rng.chance(2) {
                if keys.len() == 2 && keys.contains(&"result") && keys.contains(&"failures") {
                    return json!([field("result"), field("failures")]);
                }
                if keys.len() == 3 && keys.contains(&"name") && keys.contains(&"shape") {
                    return json!([field("name"), field("offset"), field("shape")]);
                }
                if keys.len() == 2 && keys.contains(&"signed") && keys.contains(&"bits") {
                    return json!([field("signed"), field("bits")]);
                }
            }
            Value::Object(members.into_iter().collect())
        }
        other => other.clone(),
    }
}

/// The ways a descriptor is written: as serde_json writes it, pretty, and
/// shuffled with escapes and members of no meaning.
fn renderings(rng: &mut Rng, outputs: &SessionOutputs) -> Vec<Vec<u8>> {
    let value = serde_json::to_value(outputs).unwrap();
    let mut shuffled = String::new();
    space(rng, &mut shuffled);
    emit(rng, &value, false, &mut shuffled);
    space(rng, &mut shuffled);
    let mut noisy = String::new();
    emit(rng, &value, true, &mut noisy);
    let mut mixed = String::new();
    let other = other_forms(rng, &value);
    space(rng, &mut mixed);
    emit(rng, &other, false, &mut mixed);
    vec![
        serde_json::to_vec(outputs).unwrap(),
        serde_json::to_vec_pretty(outputs).unwrap(),
        shuffled.into_bytes(),
        noisy.into_bytes(),
        serde_json::to_vec(&other).unwrap(),
        mixed.into_bytes(),
    ]
}

fn mutate(rng: &mut Rng, text: &[u8]) -> Vec<u8> {
    const INTERESTING: &[u8] = b"{}[],:\" \\0-1.eEntfu\n\x01\x7f\xc3\xff";
    let mut bytes = text.to_vec();
    if bytes.is_empty() {
        return bytes;
    }
    let at = rng.below(bytes.len() as u64) as usize;
    match rng.below(5) {
        0 => bytes[at] = *rng.pick(INTERESTING),
        1 => {
            bytes.remove(at);
        }
        2 => bytes.insert(at, *rng.pick(INTERESTING)),
        3 => bytes.truncate(at),
        _ => {
            let end = (at + rng.below(24) as usize + 1).min(bytes.len());
            let piece = bytes[at..end].to_vec();
            bytes.splice(at..at, piece);
        }
    }
    bytes
}

#[derive(Default)]
struct Tally {
    cases: u64,
    differences: u64,
    accepted: u64,
    refused: u64,
    printed: u64,
    failed: u64,
}

impl Tally {
    fn differ(&mut self, what: &str, detail: &dyn std::fmt::Debug) {
        self.differences += 1;
        if self.differences <= 8 {
            eprintln!("{what}: {detail:?}");
        }
    }

    /// One descriptor text: accepted by both or refused by both, and when
    /// accepted the same ending on frames.
    fn descriptor(&mut self, rng: &mut Rng, text: &[u8]) {
        self.cases += 1;
        let rust = reference::parse(text);
        let port = Outputs::parse(text);
        match (&rust, &port) {
            (Ok(rust), Ok(port)) => {
                self.accepted += 1;
                if port.has_failures() != !rust.failures.is_empty() {
                    self.differ("failure count", &String::from_utf8_lossy(text));
                }
                for _ in 0..FRAMES_PER_DESCRIPTOR {
                    self.cases += 1;
                    let done = completion(rng);
                    let expected = rust_ending(&done, Some(rust));
                    let actual = port_ending(&done, Some(port));
                    self.ending(&expected, &actual, text, &done);
                    if expected.0.is_err() {
                        self.failed += 1;
                    } else if !expected.1.is_empty() {
                        self.printed += 1;
                    }
                }
            }
            (Err(_), Err(_)) => self.refused += 1,
            _ => self.differ(
                "accepted by one only",
                &(
                    rust.is_ok(),
                    port.is_ok(),
                    String::from_utf8_lossy(text).into_owned(),
                ),
            ),
        }
    }

    fn ending(&mut self, expected: &Ending, actual: &Ending, text: &[u8], done: &Completed) {
        if expected != actual {
            self.differ(
                "ending",
                &(
                    expected,
                    actual,
                    String::from_utf8_lossy(text).into_owned(),
                    done.status,
                    done.result,
                    &done.data,
                ),
            );
        }
    }
}

#[test]
fn port_matches_the_rust_renderer() {
    let mut tally = Tally::default();
    for seed in 0..SEEDS {
        let mut rng = Rng::new(seed);
        let descriptor = outputs(&mut rng);
        // Without a descriptor a session's result word is its status.
        for _ in 0..FRAMES_PER_DESCRIPTOR {
            tally.cases += 1;
            let done = completion(&mut rng);
            let expected = rust_ending(&done, None);
            let actual = port_ending(&done, None);
            tally.ending(&expected, &actual, b"", &done);
        }
        for text in renderings(&mut rng, &descriptor) {
            tally.descriptor(&mut rng, &text);
            for _ in 0..MUTATIONS_PER_SEED {
                let mutant = mutate(&mut rng, &text);
                tally.descriptor(&mut rng, &mutant);
            }
        }
    }
    // `aspect ci flip-gate` reads exactly this four-word line.
    println!(
        "flip-gate differential differences={} cases={}",
        tally.differences, tally.cases
    );
    println!(
        "descriptor outcomes accepted={} refused={} printed={} failed={}",
        tally.accepted, tally.refused, tally.printed, tally.failed
    );
    assert_eq!(tally.differences, 0, "the Vesper renderer differs");
    // The run must reach every outcome, or it checks less than it says.
    assert!(tally.accepted > 0 && tally.refused > 0 && tally.printed > 0 && tally.failed > 0);
}

/// Descriptors nested to the depth where serde_json gives up.
#[test]
fn port_refuses_at_the_rust_nesting_limit() {
    let mut tally = Tally::default();
    let mut rng = Rng::new(0);
    for levels in 1..60 {
        let mut shape = OutputShape::Unit;
        for _ in 0..levels {
            shape = OutputShape::Product(vec![OutputSlot {
                name: "n".into(),
                offset: 0,
                shape,
            }]);
        }
        let descriptor = SessionOutputs {
            result: Some(OutputSlot {
                name: "r".into(),
                offset: 0,
                shape,
            }),
            failures: Vec::new(),
        };
        let text = serde_json::to_vec(&descriptor).unwrap_or_default();
        // serde_json refuses to serialize past its own limit too.
        if text.is_empty() {
            continue;
        }
        tally.descriptor(&mut rng, &text);
    }
    assert!(tally.accepted > 0 && tally.refused > 0, "limit not reached");
    assert_eq!(tally.differences, 0);
}

/// Unknown members wrapping a value in many containers, at the top, in a
/// slot, and below a stack of products: serde_json skips them without its
/// typed nesting limit, so the Vesper skipper must not apply the limit either.
#[test]
fn port_skips_deep_unknown_members_like_serde() {
    let mut diffs = 0;
    let mut accepted = 0;
    for wrap in [("[", "]"), ("{\"k\":", "}")] {
        for levels in (0..300).chain([1000, 5000]) {
            let deep = format!("{}null{}", wrap.0.repeat(levels), wrap.1.repeat(levels));
            for products in [0usize, 1, 20, 60, 100, 126] {
                let mut shape = String::from("\"Unit\"");
                for _ in 0..products {
                    shape = format!(
                        "{{\"Product\":[{{\"name\":\"n\",\"offset\":0,\"shape\":{shape}}}]}}"
                    );
                }
                for text in [
                    format!("{{\"failures\":[],\"x\":{deep}}}"),
                    format!(
                        "{{\"result\":{{\"name\":\"r\",\"offset\":0,\"shape\":{shape},\"x\":{deep}}},\"failures\":[]}}"
                    ),
                    format!(
                        "{{\"result\":{{\"name\":\"r\",\"offset\":0,\"shape\":{{\"Integer\":{{\"signed\":true,\"bits\":8,\"x\":{deep}}}}}}},\"failures\":[]}}"
                    ),
                ] {
                    let rust = reference::parse(text.as_bytes()).is_ok();
                    let port = Outputs::parse(text.as_bytes()).is_ok();
                    accepted += usize::from(rust);
                    if rust != port {
                        diffs += 1;
                        if diffs < 6 {
                            eprintln!(
                                "diff levels={levels} products={products} rust={rust} port={port}"
                            );
                        }
                    }
                }
            }
        }
    }
    println!("deep unknown members: differences={diffs} accepted={accepted}");
    assert_eq!(diffs, 0);
}

/// Forms serde_json reads that the compiler never writes: a struct as a
/// sequence, a unit variant as `{"Bool":null}`. The random renderings mix
/// them in; these name the plain cases.
#[test]
fn port_reads_the_forms_no_producer_writes() {
    for text in [
        &br#"{"result":null,"failures":[]}"#[..],
        br#"[null,[]]"#,
        br#" [ null , [ ] ] "#,
        br#"{"result":["r",0,"Bool"],"failures":[]}"#,
        br#"{"result":{"name":"r","offset":0,"shape":{"Bool":null}},"failures":[]}"#,
        br#"{"result":{"name":"r","offset":0,"shape":{"Unit":null}},"failures":[]}"#,
        br#"{"result":["r",0,{"Integer":[true,32]}],"failures":[]}"#,
        br#"{"result":["r",0,{"Integer":{"signed":true,"bits":32}}],"failures":[]}"#,
        br#"[["r",0,{"Product":[["a",0,"Unit"]]}],[["f",8,{"Enum":[["V",[]]]}]]]"#,
        // Refused by serde as well: too few, too many, wrong null.
        br#"[null]"#,
        br#"[null,[],1]"#,
        br#"{"result":["r",0],"failures":[]}"#,
        br#"{"result":["r",0,"Bool",1],"failures":[]}"#,
        br#"{"result":{"name":"r","offset":0,"shape":{"Bool":1}},"failures":[]}"#,
        br#"{"result":["r",0,{"Integer":[true]}],"failures":[]}"#,
        br#"{"result":["r",0,{"Integer":[true,32,1]}],"failures":[]}"#,
    ] {
        let rust = reference::parse(text).is_ok();
        let port = Outputs::parse(text).is_ok();
        assert_eq!(port, rust, "{}", String::from_utf8_lossy(text));
    }
}

const BENCH_FIELDS: u64 = 24;
const BENCH_EPOCHS: usize = 30;
const BENCH_WARMUP_EPOCHS: usize = 2;
const BENCH_OPERATIONS_PER_WINDOW: usize = 8;
const BENCH_MAX_TOTAL_CALLS: usize = 100_000;
const BENCH_MAX_ELAPSED_NANOS: u64 = 600_000_000_000;
// Speed is recorded, not enforced (AGENTS.md): the 1.50x bar is reported only.
const BENCH_MAX_REGRESSION_BP: i64 = 5_000;

/// A session result the size of a typical one: a product of integers, a flag
/// and an enum, read from a frame of that many words.
fn bench_case() -> (SessionOutputs, Completed) {
    let fields = (0..BENCH_FIELDS)
        .map(|i| OutputSlot {
            name: format!("field_{i:02}"),
            offset: (i * WORD_BYTES) as u32,
            shape: match i % 4 {
                0 => OutputShape::Integer {
                    signed: true,
                    bits: 32,
                },
                1 => OutputShape::Integer {
                    signed: false,
                    bits: 64,
                },
                2 => OutputShape::Bool,
                _ => OutputShape::Enum(vec![
                    ("None".into(), Vec::new()),
                    (
                        "Some".into(),
                        vec![OutputSlot {
                            name: "value".into(),
                            offset: 0,
                            shape: OutputShape::Integer {
                                signed: false,
                                bits: 16,
                            },
                        }],
                    ),
                ]),
            },
        })
        .collect();
    let descriptor = SessionOutputs {
        result: Some(OutputSlot {
            name: "Report".into(),
            offset: 0,
            shape: OutputShape::Product(fields),
        }),
        failures: Vec::new(),
    };
    let data = (0..BENCH_FIELDS)
        .flat_map(|i| (i * 0x0101_0101).to_le_bytes())
        .collect();
    let done = Completed {
        status: exit::COMPLETE,
        result: 0,
        data,
    };
    (descriptor, done)
}

struct Arm<F: FnMut() -> usize>(F);

impl<F: FnMut() -> usize> BenchCase for Arm<F> {
    type Input = ();
    type Output = usize;
    type Error = ();
    fn setup(&mut self, _: Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<usize, ()> {
        Ok((self.0)())
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_session_finish() {
    let (descriptor, done) = bench_case();
    let text = serde_json::to_vec(&descriptor).unwrap();
    let port = Outputs::parse(&text).unwrap();
    assert_eq!(
        rust_ending(&done, Some(&descriptor)),
        port_ending(&done, Some(&port))
    );
    let run = RunConfig {
        epochs: BENCH_EPOCHS,
        warmup_epochs: BENCH_WARMUP_EPOCHS,
        operations_per_window: BENCH_OPERATIONS_PER_WINDOW,
        max_total_calls: BENCH_MAX_TOTAL_CALLS,
        max_elapsed_nanos: BENCH_MAX_ELAPSED_NANOS,
        layout_seed: 1,
    };
    // Each arm decodes the descriptor and renders the result, as a session
    // does once at its end.
    let report = run_abba(
        run,
        &mut Arm(|| {
            let parsed = reference::parse(black_box(&text)).unwrap();
            rust_ending(black_box(&done), Some(&parsed)).1.len()
        }),
        &mut Arm(|| {
            let parsed = Outputs::parse(black_box(&text)).unwrap();
            port_ending(black_box(&done), Some(&parsed)).1.len()
        }),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let line: Vec<String> = pairs
        .iter()
        .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
        .collect();
    println!("flip-gate pairs session_finish {}", line.join(" "));
    let analysis = analyze_pairs(pairs, BENCH_MAX_REGRESSION_BP).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "session_finish: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
