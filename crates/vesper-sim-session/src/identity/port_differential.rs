//! The Vesper canonical JSON and SHA-256 hex digests (port/src/json.ves and
//! part 10 of port/src/lib.ves) against the Rust they replaced.
use super::canonical_sha256;
use crate::model::link::SplitMix64;
use crate::program::sha256_hex;
use crate::scenario::canonical;
use serde_json::{Map, Value as Json, json};
use sha2::{Digest, Sha256};
use std::hint::black_box;
use std::time::Instant;

const DIFF_CASES: usize = 5_000;
/// Deepest nesting of a generated value.
const MAX_DEPTH: u32 = 4;
/// Most members or elements of a generated container.
const MAX_CHILDREN: u64 = 6;
/// Longest generated key or string, in pieces of [`KEY_PIECES`].
const MAX_STRING_PIECES: u64 = 5;
/// Longest SHA-256 input in the differential, past several 64-byte blocks.
const MAX_HASH_BYTES: u64 = 300;
/// The arms of [`random_scalar`].
const SCALAR_KINDS: u64 = 7;
/// What [`shuffled_text`] puts between tokens (JSON's four whitespace
/// characters, or nothing).
const WHITESPACE: &[&str] = &[" ", "", "\n", "\t", "", "\r\n "];
/// Pieces keys and strings are built from: escapes serde_json writes
/// (quote, backslash, control characters), characters it leaves alone
/// (slash, non-ASCII up to four UTF-8 bytes) and ASCII on either side of
/// them in byte order.
const KEY_PIECES: &[&str] = &[
    "a",
    "b",
    "z",
    "A",
    "_",
    "0",
    "#",
    "\"",
    "\\",
    "/",
    "\n",
    "\t",
    "\u{1}",
    "\u{1f}",
    "\u{7f}",
    "é",
    "ÿ",
    "\u{fffd}",
    "\u{ffff}",
    "😀",
    "\u{10000}",
    " ",
];
/// Fixture scenarios whose canonical form the port must reproduce.
const FIXTURE_SCENARIOS: &[&str] = &[
    include_str!("../../fixtures/kv_ack_first.json"),
    include_str!("../../fixtures/pipeline.json"),
    include_str!("../../fixtures/warp_ack.json"),
    include_str!("../../fixtures/warp_wan.json"),
];

/// The Rust `canonical` the port replaced (src/scenario.rs before part 10).
fn rust_canonical(json: &Json) -> String {
    fn write(json: &Json, out: &mut String) {
        match json {
            Json::Object(map) => {
                out.push('{');
                let mut keys: Vec<_> = map.keys().collect();
                keys.sort();
                for (i, key) in keys.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    out.push_str(&Json::String(key.clone()).to_string());
                    out.push(':');
                    write(&map[key], out);
                }
                out.push('}');
            }
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(item, out);
                }
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
    }
    let mut out = String::new();
    write(json, &mut out);
    out
}

fn rust_sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn below(rng: &mut SplitMix64, n: u64) -> u64 {
    rng.next_u64() % n
}

fn random_string(rng: &mut SplitMix64) -> String {
    (0..below(rng, MAX_STRING_PIECES + 1))
        .map(|_| KEY_PIECES[below(rng, KEY_PIECES.len() as u64) as usize])
        .collect()
}

fn random_scalar(rng: &mut SplitMix64) -> Json {
    match below(rng, SCALAR_KINDS) {
        0 => Json::Null,
        1 => Json::Bool(rng.next_u64() & 1 == 1),
        2 => json!(rng.next_u64()),
        3 => json!(rng.next_u64() as i64),
        4 => {
            let f = f64::from_bits(rng.next_u64());
            if f.is_finite() { json!(f) } else { json!(0.5) }
        }
        5 => json!(below(rng, 1000) as f64 / 8.0),
        _ => Json::String(random_string(rng)),
    }
}

fn random_value(rng: &mut SplitMix64, depth: u32) -> Json {
    if depth >= MAX_DEPTH || below(rng, 3) == 0 {
        return random_scalar(rng);
    }
    let n = below(rng, MAX_CHILDREN + 1);
    if rng.next_u64() & 1 == 0 {
        Json::Array((0..n).map(|_| random_value(rng, depth + 1)).collect())
    } else {
        let mut map = Map::new();
        for _ in 0..n {
            map.insert(random_string(rng), random_value(rng, depth + 1));
        }
        Json::Object(map)
    }
}

/// `json` as JSON text with every object's members in a random order and
/// random whitespace between tokens, so the port has to sort.
fn shuffled_text(rng: &mut SplitMix64, json: &Json) -> String {
    fn space(rng: &mut SplitMix64, out: &mut String) {
        out.push_str(WHITESPACE[below(rng, WHITESPACE.len() as u64) as usize]);
    }
    fn write(rng: &mut SplitMix64, json: &Json, out: &mut String) {
        space(rng, out);
        match json {
            Json::Object(map) => {
                let mut members: Vec<_> = map.iter().collect();
                for i in (1..members.len()).rev() {
                    members.swap(i, below(rng, i as u64 + 1) as usize);
                }
                out.push('{');
                for (i, (key, value)) in members.into_iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    space(rng, out);
                    out.push_str(&Json::String(key.clone()).to_string());
                    space(rng, out);
                    out.push(':');
                    write(rng, value, out);
                }
                space(rng, out);
                out.push('}');
            }
            Json::Array(items) => {
                out.push('[');
                for (i, item) in items.iter().enumerate() {
                    if i > 0 {
                        out.push(',');
                    }
                    write(rng, item, out);
                }
                space(rng, out);
                out.push(']');
            }
            other => out.push_str(&other.to_string()),
        }
        space(rng, out);
    }
    let mut out = String::new();
    write(rng, json, &mut out);
    out
}

fn port_canonical_text(text: &str) -> Option<String> {
    let (is_json, bytes) = crate::port::sim_canonical_json(text);
    is_json.then(|| String::from_utf8(bytes).expect("canonical JSON is UTF-8"))
}

#[test]
fn canonical_json_matches_rust_reference() {
    let mut rng = SplitMix64::new(0x4a53_4f4e_2d63_616e);
    for i in 0..DIFF_CASES {
        let value = random_value(&mut rng, 0);
        let expected = rust_canonical(&value);
        assert_eq!(canonical(&value), expected, "case {i}: {value}");
        let shuffled = shuffled_text(&mut rng, &value);
        assert_eq!(
            port_canonical_text(&shuffled).as_deref(),
            Some(expected.as_str()),
            "shuffled case {i}: {shuffled:?}"
        );
        assert_eq!(
            canonical_sha256(&value),
            rust_sha256_hex(expected.as_bytes()),
            "digest case {i}"
        );
    }
}

#[test]
fn canonical_json_matches_rust_on_the_fixture_scenarios() {
    for text in FIXTURE_SCENARIOS {
        let value: Json = serde_json::from_str(text).expect("fixture scenarios are JSON");
        let expected = rust_canonical(&value);
        assert_eq!(canonical(&value), expected);
        // Pretty-printed with keys in file order: whitespace and order differ.
        assert_eq!(
            port_canonical_text(text).as_deref(),
            Some(expected.as_str())
        );
    }
}

#[test]
fn surrogate_pair_escapes_sort_as_the_code_points_they_stand_for() {
    // U+1F600 (an escaped surrogate pair) sorts after U+FFFF and U+E000, as
    // Rust's `String` order has it, and `A` sorts as `A`.
    let text = r#"{"\ud83d\ude00":1,"\uffff":2,"":3,"\ue000":4,"\u0041":5}"#;
    let value: Json = serde_json::from_str(text).unwrap();
    let rust = rust_canonical(&value);
    let port = port_canonical_text(text).expect("JSON");
    assert_eq!(serde_json::from_str::<Json>(&port).unwrap(), value);
    let port_order: Vec<_> = port
        .match_indices(':')
        .map(|(at, _)| &port[at + 1..at + 2])
        .collect();
    assert_eq!(port_order, ["3", "5", "4", "2", "1"]);
    assert_eq!(port_canonical_text(&rust).as_deref(), Some(rust.as_str()));
}

#[test]
fn text_that_is_not_json_or_repeats_a_key_is_refused() {
    for text in [
        "",
        " ",
        "{",
        "[1,]",
        "[1 2]",
        "{\"a\":1,}",
        "{\"a\" 1}",
        "{a:1}",
        "{\"a\":1,\"a\":2}",
        "{\"a\":1,\"\\u0061\":2}",
        "\"unterminated",
        "\"bad \\x escape\"",
        "\"bad \\u12 escape\"",
        "\"raw \n newline\"",
        "tru",
        "nul",
        "+1",
        "1 2",
        "{} []",
    ] {
        assert_eq!(port_canonical_text(text), None, "{text:?}");
    }
    for (text, expected) in [
        (" null ", "null"),
        ("[ ]", "[]"),
        ("{ }", "{}"),
        (
            "{\"b\":[true,false],\"a\":-1.5e3}",
            "{\"a\":-1.5e3,\"b\":[true,false]}",
        ),
    ] {
        assert_eq!(
            port_canonical_text(text).as_deref(),
            Some(expected),
            "{text:?}"
        );
    }
}

#[test]
fn sha256_hex_matches_rust_reference() {
    let mut rng = SplitMix64::new(0x5348_412d_3235_3678);
    for i in 0..DIFF_CASES {
        let len = below(&mut rng, MAX_HASH_BYTES + 1) as usize;
        let bytes: Vec<u8> = (0..len).map(|_| rng.next_u64() as u8).collect();
        assert_eq!(sha256_hex(&bytes), rust_sha256_hex(&bytes), "case {i}");
    }
}

fn time(f: &mut dyn FnMut()) -> f64 {
    let t = Instant::now();
    f();
    t.elapsed().as_nanos().max(1) as f64
}

/// Median and 95% range of port/Rust time ratios over `rounds` ABBA rounds.
fn measure_abba(
    rounds: usize,
    mut port_fn: impl FnMut(),
    mut rust_fn: impl FnMut(),
) -> (f64, f64, f64) {
    let mut ratios = Vec::with_capacity(rounds * 2);
    for _ in 0..rounds {
        let a1 = time(&mut port_fn);
        let b1 = time(&mut rust_fn);
        let b2 = time(&mut rust_fn);
        let a2 = time(&mut port_fn);
        ratios.push(a1 / b1);
        ratios.push(a2 / b2);
    }
    ratios.sort_by(f64::total_cmp);
    let n = ratios.len();
    (
        ratios[n / 2],
        ratios[(n * 25) / 1000],
        ratios[(n * 975) / 1000],
    )
}

#[test]
#[ignore]
fn abba_canonical_json_and_sha256_hex() {
    const ROUNDS: usize = 40;
    const ITERS: usize = 200;
    let scenarios: Vec<Json> = FIXTURE_SCENARIOS
        .iter()
        .map(|text| serde_json::from_str(text).unwrap())
        .collect();
    let (med, lo, hi) = measure_abba(
        ROUNDS,
        || {
            for _ in 0..ITERS {
                for s in &scenarios {
                    black_box(canonical(black_box(s)));
                }
            }
        },
        || {
            for _ in 0..ITERS {
                for s in &scenarios {
                    black_box(rust_canonical(black_box(s)));
                }
            }
        },
    );
    eprintln!("canonical_json port/rust median {med:.3}x [{lo:.3}, {hi:.3}]");

    let (med, lo, hi) = measure_abba(
        ROUNDS,
        || {
            for _ in 0..ITERS {
                for s in &scenarios {
                    black_box(canonical_sha256(black_box(s)));
                }
            }
        },
        || {
            for _ in 0..ITERS {
                for s in &scenarios {
                    let text = rust_canonical(black_box(s));
                    black_box(
                        crate::port::sha256(text.as_bytes())
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>(),
                    );
                }
            }
        },
    );
    eprintln!("canonical_json_sha256 port/rust median {med:.3}x [{lo:.3}, {hi:.3}]");

    let source = include_str!("../../fixtures/warp_ack.ves").as_bytes();
    let (med, lo, hi) = measure_abba(
        ROUNDS,
        || {
            for _ in 0..ITERS {
                black_box(sha256_hex(black_box(source)));
            }
        },
        || {
            for _ in 0..ITERS {
                black_box(
                    crate::port::sha256(black_box(source))
                        .iter()
                        .map(|b| format!("{b:02x}"))
                        .collect::<String>(),
                );
            }
        },
    );
    eprintln!("sha256_hex port/rust median {med:.3}x [{lo:.3}, {hi:.3}]");
}
