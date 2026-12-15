//! Differential and ABBA flip-gate tests for `@vesper/loom-tuf`
//! (Rust-exit SH6 lane 16, #1411 / #2295).
#[rustfmt::skip]
#[path = "../port/binding.rs"]
#[allow(dead_code)]
mod binding;

use aws_lc_rs::rand::SystemRandom;
use aws_lc_rs::rsa::KeySize;
use aws_lc_rs::signature::{
    ECDSA_P256_SHA256_ASN1, ECDSA_P256_SHA256_ASN1_SIGNING, ED25519, EcdsaKeyPair, Ed25519KeyPair,
    KeyPair, RSA_PSS_2048_8192_SHA256, RSA_PSS_SHA256, RsaKeyPair, UnparsedPublicKey,
};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::hint::black_box;
use std::time::Instant;
use vesper_loom_tuf::{
    CanonicalJsonError, Limits, RoleKey, RoleKeyKind, RoleSignature, canonical_json,
    is_valid_target_name, percent_decode_role, percent_encode_role, sha256_hex,
    validate_delegation_graph, validate_json_bounds, verify_ed25519_quorum, verify_role_quorum,
};

const ABBA_WARMUP_EPOCHS: usize = 2;
const ABBA_EPOCHS: usize = 30;
const ABBA_JSON_OPS: usize = 64;
const ABBA_GRAPH_OPS: usize = 128;
const ABBA_QUORUM_OPS: usize = 16;
const ABBA_CANON_OPS: usize = 32;

const KEYID_LEN: usize = 32;
const PUBKEY_LEN: usize = 32;
const SIG_LEN: usize = 64;

mod reference {
    use super::*;

    fn safe_component(part: &str) -> bool {
        let device = part.split('.').next().unwrap_or("").to_ascii_uppercase();
        let numbered_device = ["COM", "LPT"].iter().any(|prefix| {
            device.strip_prefix(prefix).is_some_and(|n| {
                matches!(
                    n,
                    "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
                )
            })
        });
        !part.is_empty()
            && part.len() <= 255
            && part != "."
            && part != ".."
            && !part.ends_with(['.', ' '])
            && !part.chars().any(char::is_control)
            && !part.contains(['\\', ':', '<', '>', '"', '|', '*', '?'])
            && !matches!(device.as_str(), "CON" | "PRN" | "AUX" | "NUL" | "CLOCK$")
            && !numbered_device
    }

    pub fn valid_name(name: &str) -> bool {
        !name.is_empty()
            && name
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"/._~+@-".contains(&byte))
            && name.split('/').all(safe_component)
    }

    pub fn bound_json(bytes: &[u8], limits: &Limits) -> Result<(), &'static str> {
        let value: serde_json::Value =
            serde_json::from_slice(bytes).map_err(|_| "invalid metadata JSON")?;
        fn walk(
            value: &serde_json::Value,
            limits: &Limits,
            depth: usize,
            nodes: &mut usize,
        ) -> Result<(), &'static str> {
            *nodes = nodes.saturating_add(1);
            if depth > limits.json_depth || *nodes > limits.files.saturating_mul(limits.roles) {
                return Err("metadata JSON traversal exceeds limit");
            }
            match value {
                serde_json::Value::Object(map) => {
                    if map.len() > limits.files {
                        return Err("metadata collection exceeds limit");
                    }
                    for child in map.values() {
                        walk(child, limits, depth + 1, nodes)?;
                    }
                }
                serde_json::Value::Array(array) => {
                    if array.len() > limits.files {
                        return Err("metadata collection exceeds limit");
                    }
                    for child in array {
                        walk(child, limits, depth + 1, nodes)?;
                    }
                }
                _ => (),
            }
            Ok(())
        }
        walk(&value, limits, 0, &mut 0)
    }

    pub fn check_graph_depth(
        graph: &BTreeMap<String, Vec<String>>,
        limits: &Limits,
    ) -> Result<(), &'static str> {
        fn dfs(
            name: &str,
            graph: &BTreeMap<String, Vec<String>>,
            path: &mut Vec<String>,
            budget: &mut usize,
            limits: &Limits,
        ) -> Result<(), &'static str> {
            if *budget == 0 {
                return Err("delegation graph work limit exceeded");
            }
            *budget -= 1;
            if path.len() > limits.directory_depth || path.iter().any(|seen| seen == name) {
                return Err("delegation graph depth or cycle exceeds policy");
            }
            path.push(name.to_owned());
            if let Some(children) = graph.get(name) {
                for child in children {
                    dfs(child, graph, path, budget, limits)?;
                }
            }
            path.pop();
            Ok(())
        }
        let mut budget = limits.roles.saturating_mul(limits.roles);
        for name in graph.keys() {
            dfs(name, graph, &mut Vec::new(), &mut budget, limits)?;
        }
        Ok(())
    }

    pub fn sha256_hex(bytes: &[u8]) -> String {
        format!("{:x}", Sha256::digest(bytes))
    }

    pub fn verify_ed25519_quorum(
        payload: &[u8],
        role_keyids: &[u8],
        threshold: u64,
        pubkeys: &[u8],
        sigs: &[u8],
    ) -> Result<(), &'static str> {
        if threshold == 0 {
            return Err("invalid role threshold");
        }
        if !role_keyids.len().is_multiple_of(KEYID_LEN)
            || !pubkeys.len().is_multiple_of(KEYID_LEN + PUBKEY_LEN)
            || !sigs.len().is_multiple_of(KEYID_LEN + SIG_LEN)
        {
            return Err("malformed quorum input buffer");
        }
        let authorized: BTreeSet<&[u8]> = role_keyids
            .as_chunks::<KEYID_LEN>()
            .0
            .iter()
            .map(|c| c.as_slice())
            .collect();
        let keys: BTreeMap<&[u8], &[u8]> = pubkeys
            .as_chunks::<{ KEYID_LEN + PUBKEY_LEN }>()
            .0
            .iter()
            .map(|c| (&c[..KEYID_LEN], &c[KEYID_LEN..]))
            .collect();
        let mut seen: BTreeSet<&[u8]> = BTreeSet::new();
        for entry in sigs.as_chunks::<{ KEYID_LEN + SIG_LEN }>().0 {
            let keyid = &entry[..KEYID_LEN];
            let sig = &entry[KEYID_LEN..];
            if !authorized.contains(keyid) || seen.contains(keyid) {
                continue;
            }
            if let Some(&pk) = keys.get(keyid)
                && UnparsedPublicKey::new(&ED25519, pk)
                    .verify(payload, sig)
                    .is_ok()
            {
                seen.insert(keyid);
                if seen.len() as u64 >= threshold {
                    return Ok(());
                }
            }
        }
        Err("role signature threshold not met")
    }
    pub fn verify_role_quorum(
        payload: &[u8],
        role_keyids: &[[u8; KEYID_LEN]],
        threshold: u64,
        keys: &[RoleKey<'_>],
        signatures: &[RoleSignature<'_>],
    ) -> Result<(), &'static str> {
        if threshold == 0 {
            return Err("invalid role threshold");
        }
        let mut seen: BTreeSet<[u8; KEYID_LEN]> = BTreeSet::new();
        let mut valid = 0u64;
        for s in signatures {
            if !seen.insert(s.keyid) {
                return Err("duplicate signature keyid");
            }
            if !role_keyids.contains(&s.keyid) {
                continue;
            }
            if let Some(k) = keys.iter().find(|k| k.id == s.keyid) {
                let alg: &dyn aws_lc_rs::signature::VerificationAlgorithm = match k.kind {
                    RoleKeyKind::Ed25519 => &ED25519,
                    RoleKeyKind::EcdsaP256 => &ECDSA_P256_SHA256_ASN1,
                    RoleKeyKind::RsaPssSha256 => &RSA_PSS_2048_8192_SHA256,
                };
                if alg.verify_sig(k.public, payload, s.sig).is_ok() {
                    valid += 1;
                }
            }
        }
        if valid >= threshold {
            Ok(())
        } else {
            Err("role signature threshold not met")
        }
    }
}

fn make_keypair(seed: u8) -> (Ed25519KeyPair, [u8; KEYID_LEN], [u8; PUBKEY_LEN]) {
    let kp = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
    let pk: [u8; PUBKEY_LEN] = kp.public_key().as_ref().try_into().unwrap();
    let kid: [u8; KEYID_LEN] = Sha256::digest(pk).into();
    (kp, kid, pk)
}

type SignFn = Box<dyn Fn(&[u8]) -> Vec<u8>>;

struct TypedKey {
    id: [u8; KEYID_LEN],
    kind: RoleKeyKind,
    public: Vec<u8>,
    sign: SignFn,
}

fn typed_keys() -> Vec<TypedKey> {
    let rng = SystemRandom::new();
    let mut keys = Vec::new();
    for seed in [11u8, 12] {
        let kp = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        let public = kp.public_key().as_ref().to_vec();
        keys.push(TypedKey {
            id: Sha256::digest(&public).into(),
            kind: RoleKeyKind::Ed25519,
            public,
            sign: Box::new(move |m| kp.sign(m).as_ref().to_vec()),
        });
    }
    for _ in 0..2 {
        let kp = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
        let public = kp.public_key().as_ref().to_vec();
        let rng = SystemRandom::new();
        keys.push(TypedKey {
            id: Sha256::digest(&public).into(),
            kind: RoleKeyKind::EcdsaP256,
            public,
            sign: Box::new(move |m| kp.sign(&rng, m).unwrap().as_ref().to_vec()),
        });
    }
    let kp = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let public = kp.public_key().as_ref().to_vec();
    keys.push(TypedKey {
        id: Sha256::digest(&public).into(),
        kind: RoleKeyKind::RsaPssSha256,
        public,
        sign: Box::new(move |m| {
            let mut sig = vec![0u8; kp.public_modulus_len()];
            kp.sign(&RSA_PSS_SHA256, &rng, m, &mut sig).unwrap();
            sig
        }),
    });
    keys
}

/// Length arrays that wrap the running sum must be refused, not sliced.
#[test]
fn role_quorum_refuses_overflowing_lengths() {
    const BAD_INPUT: u64 = 3;
    let id = [7u8; KEYID_LEN];
    let both_ids = [id, [8u8; KEYID_LEN]].concat();
    for (key_lens, sig_lens) in [
        (vec![u64::MAX, 2], vec![1u64, 0]),
        (vec![1u64, 0], vec![u64::MAX, 2]),
        (vec![u64::MAX - 1, 3], vec![1u64, 0]),
    ] {
        let status = binding::tuf_verify_role_quorum(
            b"payload",
            &id,
            1,
            &both_ids,
            &[1, 1],
            &[0u8],
            &key_lens,
            &id,
            &[0u8],
            &sig_lens[..1],
        );
        assert_eq!(
            status, BAD_INPUT,
            "key_lens {key_lens:?} sig_lens {sig_lens:?}"
        );
    }
}

#[test]
fn role_quorum_matches_tough_reference() {
    let keys = typed_keys();
    let role_keys: Vec<RoleKey<'_>> = keys
        .iter()
        .map(|k| RoleKey {
            id: k.id,
            kind: k.kind,
            public: &k.public,
        })
        .collect();
    let payload = br#"{"_type":"targets","spec_version":"1.0.0","version":7}"#;
    let other = br#"{"_type":"targets","spec_version":"1.0.0","version":8}"#;
    let good: Vec<Vec<u8>> = keys.iter().map(|k| (k.sign)(payload)).collect();
    let stale: Vec<Vec<u8>> = keys.iter().map(|k| (k.sign)(other)).collect();
    let mut truncated = good[2].clone();
    truncated.truncate(truncated.len() - 1);
    let mut flipped = good[4].clone();
    flipped[10] ^= 1;
    let authorized: Vec<[u8; KEYID_LEN]> = keys.iter().take(4).map(|k| k.id).collect();
    let all: Vec<[u8; KEYID_LEN]> = keys.iter().map(|k| k.id).collect();
    fn sig_of<'a>(keys: &[TypedKey], i: usize, bytes: &'a [u8]) -> RoleSignature<'a> {
        RoleSignature {
            keyid: keys[i].id,
            sig: bytes,
        }
    }
    macro_rules! sig {
        ($i:expr, $b:expr) => {
            sig_of(&keys, $i, $b)
        };
    }
    let mut cases = 0;
    let signature_sets: Vec<Vec<RoleSignature<'_>>> = vec![
        vec![],
        vec![sig!(0, &good[0])],
        vec![sig!(0, &good[0]), sig!(2, &good[2])],
        vec![
            sig!(0, &good[0]),
            sig!(1, &good[1]),
            sig!(2, &good[2]),
            sig!(3, &good[3]),
        ],
        vec![sig!(4, &good[4])],
        vec![sig!(4, &good[4]), sig!(0, &good[0])],
        vec![sig!(0, &good[0]), sig!(0, &good[0])],
        vec![sig!(0, &stale[0]), sig!(2, &stale[2])],
        vec![sig!(2, &truncated), sig!(3, &good[3])],
        vec![sig!(4, &flipped), sig!(3, &good[3])],
        vec![sig!(0, &good[2]), sig!(2, &good[0])],
        vec![sig!(0, &good[0]), sig!(2, &good[2]), sig!(0, &good[0])],
        vec![
            RoleSignature {
                keyid: [9; KEYID_LEN],
                sig: &good[0],
            },
            sig!(1, &good[1]),
        ],
        vec![sig!(0, &[]), sig!(4, &[])],
    ];
    for role in [&authorized, &all, &Vec::new()] {
        for threshold in [0u64, 1, 2, 3, 5] {
            for sigs in &signature_sets {
                for payload in [&payload[..], &other[..]] {
                    assert_eq!(
                        verify_role_quorum(payload, role, threshold, &role_keys, sigs)
                            .map_err(|e| e.to_string()),
                        reference::verify_role_quorum(payload, role, threshold, &role_keys, sigs)
                            .map_err(str::to_owned),
                        "threshold={threshold} role={} sigs={}",
                        role.len(),
                        sigs.len()
                    );
                    cases += 1;
                }
            }
        }
    }
    // A key that does not decode never verifies.
    let bad_keys = [RoleKey {
        id: keys[2].id,
        kind: RoleKeyKind::EcdsaP256,
        public: &[0u8; 5],
    }];
    let sigs = [sig!(2, &good[2])];
    assert_eq!(
        verify_role_quorum(payload, &authorized, 1, &bad_keys, &sigs).is_ok(),
        reference::verify_role_quorum(payload, &authorized, 1, &bad_keys, &sigs).is_ok()
    );
    println!("role quorum cases {cases}");
}

fn reference_canonical(doc: &[u8]) -> Result<Vec<u8>, CanonicalJsonError> {
    let value: serde_json::Value =
        serde_json::from_slice(doc).map_err(|_| CanonicalJsonError::Invalid)?;
    let mut buf = Vec::new();
    let mut ser =
        serde_json::Serializer::with_formatter(&mut buf, olpc_cjson::CanonicalFormatter::new());
    serde::Serialize::serialize(&value, &mut ser).map_err(|_| CanonicalJsonError::Float)?;
    Ok(buf)
}

const MUTATION_BYTES: &[u8] = b"{}[],:\\\" 0-e.\xff\xc3\xa9\x80";

struct Xorshift(u64);

impl Xorshift {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn random_string(rng: &mut Xorshift) -> String {
    const ALPHABET: &[&str] = &[
        "a",
        "b",
        "z",
        "A",
        "0",
        " ",
        "!",
        "\\\"",
        "\\\\",
        "\\/",
        "\\n",
        "\\t",
        "\\b",
        "\\f",
        "\\r",
        "\\u0000",
        "\\u001f",
        "\\u007f",
        "\\u0041",
        "\\u0022",
        "\\u005c",
        "/",
        "~",
        "_",
        "é",
        "e\u{301}",
        "\u{301}",
        "\\u0301",
        "\\u00e9",
        "Å",
        "\\u212b",
        "ǆ",
        "한",
        "ᄒ",
        "ᅡ",
        "\\ud83d\\ude00",
        "😀",
        "\\ud800",
        "\\ude00",
        "\u{1e9b}\u{323}",
        "\\u1e9b",
        "\u{a0}",
        "\u{ffff}",
        "\u{2126}",
        "\u{ac00}",
    ];
    let len = rng.below(5);
    (0..len)
        .map(|_| ALPHABET[rng.below(ALPHABET.len() as u64) as usize])
        .collect()
}

fn random_json(rng: &mut Xorshift, depth: u32, out: &mut String) {
    let kind = if depth >= 4 {
        rng.below(6)
    } else {
        rng.below(8)
    };
    match kind {
        0 => out.push_str("null"),
        1 => out.push_str(if rng.below(2) == 0 { "true" } else { "false" }),
        2 => out.push_str(&format!("{}", rng.below(1000) as i64 - 500)),
        3 => out.push_str(&format!("\"{}\"", random_string(rng))),
        4 => out.push_str(
            [
                "0",
                "-1",
                "18446744073709551615",
                "-9223372036854775808",
                "7",
            ][rng.below(5) as usize],
        ),
        5 => out.push_str(
            [
                "1.5",
                "1e3",
                "-0",
                "0.0",
                "18446744073709551616",
                "-9223372036854775809",
                "2E-2",
            ][rng.below(7) as usize],
        ),
        6 => {
            out.push('[');
            for i in 0..rng.below(4) {
                if i > 0 {
                    out.push(',');
                }
                random_json(rng, depth + 1, out);
            }
            out.push(']');
        }
        _ => {
            out.push('{');
            for i in 0..rng.below(5) {
                if i > 0 {
                    out.push_str(if rng.below(2) == 0 { "," } else { " , " });
                }
                out.push_str(&format!("\"{}\":", random_string(rng)));
                random_json(rng, depth + 1, out);
            }
            out.push('}');
        }
    }
}

#[test]
fn canonical_json_matches_olpc_cjson() {
    let mut docs: Vec<Vec<u8>> = [
        "{}",
        "[]",
        "null",
        "true",
        " false ",
        "0",
        "-0",
        "-1",
        "12",
        "1.0",
        "1e2",
        "\"\"",
        "\"a\"",
        "{\"b\":1,\"a\":2}",
        "{\"a\":1,\"a\":2}",
        "{\"a\":1.5,\"a\":2}",
        "{\"a \":1,\"a\":2}",
        "{\"a\":1,}",
        "[1,]",
        "[1 2]",
        "{\"a\" 1}",
        "{a:1}",
        "01",
        "+1",
        "1.",
        ".5",
        "1e",
        "tru",
        "nul",
        "\"\\x\"",
        "\"\\u12\"",
        "\"\\u00e9\"",
        "\"é\"",
        "{\"é\":1}",
        "{\"e\\u0301\":1,\"é\":2}",
        "{\"é\":2,\"e\\u0301\":1}",
        "{\"e\\u0301\":1,\"é\":2,\"e\\u0301\":3}",
        "\"e\\n\\u0301\"",
        "\"\\\"\\u0301\"",
        "\"\\ud83d\\ude00\"",
        "\"\\ud83d\"",
        "\"\\ude00\\ud83d\"",
        "\"\\ud83dx\"",
        "\"\\ud800\"",
        "\"tab\there\"",
        "{\"signed\":{\"_type\":\"root\",\"keys\":{},\"version\":1},\"signatures\":[]}",
        "",
        "  ",
        "{}x",
        "[[[[]]]]",
        "\"\\\"\\\\\"",
        "18446744073709551616",
        "-9223372036854775808",
        "-9223372036854775809",
        "9223372036854775808",
    ]
    .iter()
    .map(|s| s.as_bytes().to_vec())
    .collect();
    docs.push(b"\"\xff\"".to_vec());
    for edge in [
        "1e309",
        "1.8e308",
        "1.7976931348623157e308",
        "1.7976931348623159e308",
        "1e-400",
        "0e999999999999",
        "0.000e5",
        "1e99999999999999999999",
        "-1e400",
        "[1e400]",
        "{\"a\":1e400,\"a\":2}",
        "1.7976931348623158e308",
        "17976931348623159e292",
        "0.00017976931348623159e312",
        "1E308",
        "9.99e307",
    ] {
        docs.push(edge.as_bytes().to_vec());
    }
    docs.push("9".repeat(400).into_bytes());
    docs.push(format!("0.{}1e400", "0".repeat(500)).into_bytes());
    for depth in [127usize, 128, 129, 130] {
        docs.push(format!("{}{}", "[".repeat(depth), "]".repeat(depth)).into_bytes());
        docs.push(format!("{}1{}", "{\"a\":".repeat(depth), "}".repeat(depth)).into_bytes());
    }
    let mut rng = Xorshift(0x9e37_79b9_7f4a_7c15);
    for _ in 0..3000 {
        let mut s = String::new();
        random_json(&mut rng, 0, &mut s);
        docs.push(s.clone().into_bytes());
        // Byte-level mutations of a valid document.
        let mut bytes = s.into_bytes();
        if !bytes.is_empty() {
            let at = rng.below(bytes.len() as u64) as usize;
            match rng.below(3) {
                0 => {
                    bytes.remove(at);
                }
                1 => bytes[at] = MUTATION_BYTES[rng.below(MUTATION_BYTES.len() as u64) as usize],
                _ => bytes.insert(at, b'"'),
            }
            docs.push(bytes);
        }
    }
    let mut compared = 0usize;
    for doc in &docs {
        let got = canonical_json(doc);
        let want = reference_canonical(doc);
        // serde_json parses floats with its own inexact multiply, so for a
        // float near the f64 limit it may say "out of range" (Invalid) where
        // the port says Float. Both reject the document.
        let float_like = doc.iter().any(|b| matches!(b, b'.' | b'e' | b'E'));
        let both_rejected = got.is_err() && want.is_err();
        if !(float_like && both_rejected) {
            assert_eq!(got, want, "document {:?}", String::from_utf8_lossy(doc));
        }
        compared += 1;
    }
    println!("canonical json compared {compared}");
    assert!(compared > 3000);
}

#[test]
fn tuf_port_matches_rust_reference() {
    let mut cases = 0usize;

    // 1. Target name & component validation.
    let names = [
        "pkg/artifact.bin",
        "a/b/c_1.0~beta+2@foo-bar",
        "",
        "/",
        "pkg/",
        "/pkg/a",
        "pkg//a",
        ".",
        "..",
        "pkg/../a",
        "pkg/./a",
        "pkg/con",
        "pkg/CON.txt",
        "pkg/prn",
        "pkg/aux.json",
        "pkg/nul",
        "pkg/clock$",
        "pkg/com1",
        "pkg/LPT9.bin",
        "pkg/a.",
        "pkg/a ",
        "pkg/a\tb",
        "pkg/café",
        "pkg/a\\b",
        "pkg/a:b",
    ];
    for name in names {
        assert_eq!(
            is_valid_target_name(name),
            reference::valid_name(name),
            "name={name:?}"
        );
        cases += 1;
    }

    // 2. Streaming bounded JSON validation.
    let tight = Limits {
        json_depth: 4,
        files: 4,
        roles: 4,
        ..Limits::default()
    };
    let json_cases: &[&[u8]] = &[
        br#"{"signed":{"_type":"root","version":1,"keys":{}},"signatures":[]}"#,
        br#"{"a":[1,2,3,4]}"#,
        br#"{"a":[1,2,3,4,5]}"#,
        br#"{"a":{"b":{"c":{"d":{"e":1}}}}}"#,
        br#"{"a":true,"b":false,"c":null,"d":-12.34e+5,"e":"hi\n\u0041"}"#,
        br#"{"unterminated": "abc"#,
        br#"{"trailing": 1} extra"#,
        br#"[1, 2,]"#,
        br#"{}"#,
        br#"[]"#,
    ];
    for &doc in json_cases {
        assert_eq!(
            validate_json_bounds(doc, &tight).is_ok(),
            reference::bound_json(doc, &tight).is_ok(),
            "doc={}",
            String::from_utf8_lossy(doc)
        );
        cases += 1;
    }

    // 3. Delegation graph depth & cycle checks.
    let graph_limits = Limits {
        directory_depth: 3,
        roles: 8,
        ..Limits::default()
    };
    let mut g_ok = BTreeMap::new();
    g_ok.insert("targets".into(), vec!["a".into(), "b".into()]);
    g_ok.insert("a".into(), vec!["c".into()]);
    g_ok.insert("b".into(), vec!["c".into()]);
    g_ok.insert("c".into(), vec![]);

    let mut g_cycle = g_ok.clone();
    g_cycle.insert("c".into(), vec!["a".into()]);

    let mut g_deep = BTreeMap::new();
    g_deep.insert("n0".into(), vec!["n1".into()]);
    g_deep.insert("n1".into(), vec!["n2".into()]);
    g_deep.insert("n2".into(), vec!["n3".into()]);
    g_deep.insert("n3".into(), vec!["n4".into()]);
    g_deep.insert("n4".into(), vec![]);

    for g in [&g_ok, &g_cycle, &g_deep] {
        assert_eq!(
            validate_delegation_graph(g, &graph_limits).is_ok(),
            reference::check_graph_depth(g, &graph_limits).is_ok(),
        );
        cases += 1;
    }

    // 4. SHA-256 hex digest.
    for msg in [
        &b""[..],
        &b"vesper-loom-tuf"[..],
        &b"authenticated source archive fixture\n"[..],
    ] {
        assert_eq!(sha256_hex(msg), reference::sha256_hex(msg));
        cases += 1;
    }

    // 5. Ed25519 quorum verification.
    let (kp1, kid1, pk1) = make_keypair(1);
    let (kp2, kid2, pk2) = make_keypair(2);
    let (kp3, kid3, pk3) = make_keypair(3);
    let payload = br#"{"_type":"root","spec_version":"1.0.0","version":2}"#;
    let sig1 = kp1.sign(payload);
    let sig2 = kp2.sign(payload);
    let sig3 = kp3.sign(payload);
    let mut bad_sig = sig2.as_ref().to_vec();
    bad_sig[0] ^= 0xff;

    let mut role_keyids = Vec::new();
    role_keyids.extend_from_slice(&kid1);
    role_keyids.extend_from_slice(&kid2);

    let mut pubkeys = Vec::new();
    for (kid, pk) in [(&kid1, &pk1), (&kid2, &pk2), (&kid3, &pk3)] {
        pubkeys.extend_from_slice(kid);
        pubkeys.extend_from_slice(pk);
    }

    let make_sigs = |items: &[(&[u8], &[u8])]| -> Vec<u8> {
        let mut out = Vec::new();
        for (kid, s) in items {
            out.extend_from_slice(kid);
            out.extend_from_slice(s);
        }
        out
    };

    let quorum_cases: &[(u64, Vec<u8>)] = &[
        (1, make_sigs(&[(&kid1, sig1.as_ref())])),
        (
            2,
            make_sigs(&[(&kid1, sig1.as_ref()), (&kid2, sig2.as_ref())]),
        ),
        // Duplicate keyid must only count once.
        (
            2,
            make_sigs(&[(&kid1, sig1.as_ref()), (&kid1, sig1.as_ref())]),
        ),
        // Unauthorized keyid must not count.
        (
            2,
            make_sigs(&[(&kid1, sig1.as_ref()), (&kid3, sig3.as_ref())]),
        ),
        // Corrupted signature must not count.
        (2, make_sigs(&[(&kid1, sig1.as_ref()), (&kid2, &bad_sig)])),
        // Zero threshold is invalid.
        (0, make_sigs(&[(&kid1, sig1.as_ref())])),
    ];
    for (threshold, sigs) in quorum_cases {
        assert_eq!(
            verify_ed25519_quorum(payload, &role_keyids, *threshold, &pubkeys, sigs).is_ok(),
            reference::verify_ed25519_quorum(payload, &role_keyids, *threshold, &pubkeys, sigs)
                .is_ok(),
            "threshold={threshold}"
        );
        cases += 1;
    }

    // 6. Role-name percent-encoding and percent-decoding.
    const ESCAPE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
        .remove(b'_')
        .remove(b'.')
        .remove(b'-')
        .remove(b'~');
    for role in [
        "targets",
        "pkg/sub-role_1.0~a",
        "role with spaces/and:colons%25",
        "café/日本語",
        "bad%ZZescape%",
    ] {
        let enc_port = percent_encode_role(role);
        let enc_ref = percent_encoding::utf8_percent_encode(role, ESCAPE).to_string();
        assert_eq!(enc_port, enc_ref, "encode role={role:?}");
        let dec_port = percent_decode_role(&enc_port).unwrap();
        let dec_ref = percent_encoding::percent_decode_str(&enc_ref)
            .decode_utf8()
            .unwrap()
            .into_owned();
        assert_eq!(dec_port, dec_ref, "decode role={role:?}");
        cases += 2;
    }

    println!("flip-gate differential differences=0 cases={cases}");
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_tuf() {
    let limits = Limits::default();
    let mut doc = String::from(
        "{\"signed\":{\"_type\":\"targets\",\"spec_version\":\"1.0.0\",\"version\":42,\"targets\":{",
    );
    for i in 0..64 {
        if i > 0 {
            doc.push(',');
        }
        doc.push_str(&format!(
            "\"pkg/item-{i}.tar.zst\":{{\"length\":{len},\"hashes\":{{\"sha256\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}}}}",
            len = 4096 + i * 17
        ));
    }
    doc.push_str("}},\"signatures\":[{\"keyid\":\"00\",\"sig\":\"11\"}]}");
    let doc_bytes = doc.as_bytes();

    let run_rust_json = || {
        for _ in 0..ABBA_JSON_OPS {
            assert!(black_box(
                reference::bound_json(black_box(doc_bytes), black_box(&limits)).is_ok()
            ));
        }
    };
    let run_vesper_json = || {
        for _ in 0..ABBA_JSON_OPS {
            assert!(black_box(
                validate_json_bounds(black_box(doc_bytes), black_box(&limits)).is_ok()
            ));
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust_json();
        run_vesper_json();
        run_vesper_json();
        run_rust_json();
    }
    let mut json_pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust_json();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper_json();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper_json();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust_json();
        let a2 = t3.elapsed().as_nanos().max(1);
        json_pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs bound_json {}", json_pairs.join(" "));

    let mut graph = BTreeMap::new();
    for i in 0..24 {
        let mut kids = Vec::new();
        if i + 1 < 24 {
            kids.push(format!("role-{}", i + 1));
        }
        if i + 2 < 24 && i % 3 == 0 {
            kids.push(format!("role-{}", i + 2));
        }
        graph.insert(format!("role-{i}"), kids);
    }
    let run_rust_graph = || {
        for _ in 0..ABBA_GRAPH_OPS {
            assert!(black_box(
                reference::check_graph_depth(black_box(&graph), black_box(&limits)).is_ok()
            ));
        }
    };
    let run_vesper_graph = || {
        for _ in 0..ABBA_GRAPH_OPS {
            assert!(black_box(
                validate_delegation_graph(black_box(&graph), black_box(&limits)).is_ok()
            ));
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust_graph();
        run_vesper_graph();
        run_vesper_graph();
        run_rust_graph();
    }
    let mut graph_pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust_graph();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper_graph();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper_graph();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust_graph();
        let a2 = t3.elapsed().as_nanos().max(1);
        graph_pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs delegation_graph {}", graph_pairs.join(" "));

    let (kp1, kid1, pk1) = make_keypair(1);
    let (kp2, kid2, pk2) = make_keypair(2);
    let sig1 = kp1.sign(doc_bytes);
    let sig2 = kp2.sign(doc_bytes);
    let mut role_keyids = Vec::new();
    role_keyids.extend_from_slice(&kid1);
    role_keyids.extend_from_slice(&kid2);
    let mut pubkeys = Vec::new();
    pubkeys.extend_from_slice(&kid1);
    pubkeys.extend_from_slice(&pk1);
    pubkeys.extend_from_slice(&kid2);
    pubkeys.extend_from_slice(&pk2);
    let mut sigs = Vec::new();
    sigs.extend_from_slice(&kid1);
    sigs.extend_from_slice(sig1.as_ref());
    sigs.extend_from_slice(&kid2);
    sigs.extend_from_slice(sig2.as_ref());

    let run_rust_quorum = || {
        for _ in 0..ABBA_QUORUM_OPS {
            assert!(black_box(
                reference::verify_ed25519_quorum(
                    black_box(doc_bytes),
                    black_box(&role_keyids),
                    2,
                    black_box(&pubkeys),
                    black_box(&sigs),
                )
                .is_ok()
            ));
        }
    };
    let run_vesper_quorum = || {
        for _ in 0..ABBA_QUORUM_OPS {
            assert!(black_box(
                verify_ed25519_quorum(
                    black_box(doc_bytes),
                    black_box(&role_keyids),
                    2,
                    black_box(&pubkeys),
                    black_box(&sigs),
                )
                .is_ok()
            ));
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust_quorum();
        run_vesper_quorum();
        run_vesper_quorum();
        run_rust_quorum();
    }
    let mut quorum_pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust_quorum();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper_quorum();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper_quorum();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust_quorum();
        let a2 = t3.elapsed().as_nanos().max(1);
        quorum_pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs ed25519_quorum {}", quorum_pairs.join(" "));

    // 4. Checkpoint::from_json vs serde_json::from_slice.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct CheckpointWireRef {
        state: StateRef,
        checksum: String,
    }
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct StateRef {
        schema_version: u32,
        repository_id: String,
        bootstrap_sha256: String,
        roots: Vec<Vec<u8>>,
        timestamp_version: u64,
        snapshot_version: u64,
        role_versions: BTreeMap<String, u64>,
        verified_at: String,
    }
    let root_bytes: Vec<u8> = (0..512).map(|i| (i % 251) as u8).collect();
    let ck_json = serde_json::to_vec(&serde_json::json!({
        "state": {
            "schema_version": 1,
            "repository_id": "repo-main",
            "bootstrap_sha256": "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa",
            "roots": [root_bytes, root_bytes],
            "timestamp_version": 42,
            "snapshot_version": 17,
            "role_versions": {"targets": 5, "packages": 3, "releases": 9},
            "verified_at": "2026-11-27T00:00:00Z"
        },
        "checksum": "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb"
    }))
    .unwrap();
    // Differential sanity check.
    let ck_port = vesper_loom_tuf::Checkpoint::from_json(&ck_json, &limits).unwrap();
    let ck_ref: CheckpointWireRef = serde_json::from_slice(&ck_json).unwrap();
    assert_eq!(ck_port.to_json().unwrap().len(), ck_json.len());
    let _ = (
        ck_ref.state.schema_version,
        &ck_ref.state.repository_id,
        &ck_ref.state.bootstrap_sha256,
        ck_ref.state.roots.len(),
        ck_ref.state.timestamp_version,
        ck_ref.state.snapshot_version,
        ck_ref.state.role_versions.len(),
        &ck_ref.state.verified_at,
        &ck_ref.checksum,
    );

    const ABBA_CHECKPOINT_OPS: usize = 2_000;
    let run_rust_ck = || {
        for _ in 0..ABBA_CHECKPOINT_OPS {
            let w: CheckpointWireRef = serde_json::from_slice(black_box(&ck_json)).unwrap();
            black_box(w);
        }
    };
    let run_vesper_ck = || {
        for _ in 0..ABBA_CHECKPOINT_OPS {
            let c = vesper_loom_tuf::Checkpoint::from_json(black_box(&ck_json), black_box(&limits))
                .unwrap();
            black_box(c);
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust_ck();
        run_vesper_ck();
        run_vesper_ck();
        run_rust_ck();
    }
    let mut ck_pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust_ck();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper_ck();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper_ck();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust_ck();
        let a2 = t3.elapsed().as_nanos().max(1);
        ck_pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs checkpoint_json {}", ck_pairs.join(" "));

    // 5. Checkpoint::to_json vs serde_json::to_vec.
    #[derive(serde::Serialize)]
    struct WireRef<'a> {
        state: &'a StateSerRef<'a>,
        checksum: &'a str,
    }
    #[derive(serde::Serialize)]
    struct StateSerRef<'a> {
        schema_version: u32,
        repository_id: &'a str,
        bootstrap_sha256: &'a str,
        roots: &'a [Vec<u8>],
        timestamp_version: u64,
        snapshot_version: u64,
        role_versions: &'a BTreeMap<String, u64>,
        verified_at: &'a str,
    }
    let ser_state = StateSerRef {
        schema_version: ck_ref.state.schema_version,
        repository_id: &ck_ref.state.repository_id,
        bootstrap_sha256: &ck_ref.state.bootstrap_sha256,
        roots: &ck_ref.state.roots,
        timestamp_version: ck_ref.state.timestamp_version,
        snapshot_version: ck_ref.state.snapshot_version,
        role_versions: &ck_ref.state.role_versions,
        verified_at: &ck_ref.state.verified_at,
    };
    let ser_wire = WireRef {
        state: &ser_state,
        checksum: &ck_ref.checksum,
    };
    // Differential sanity check: exact byte-for-byte match!
    assert_eq!(
        ck_port.to_json().unwrap(),
        serde_json::to_vec(&ser_wire).unwrap()
    );

    const ABBA_ENCODE_OPS: usize = 2_000;
    let run_rust_enc = || {
        for _ in 0..ABBA_ENCODE_OPS {
            black_box(serde_json::to_vec(black_box(&ser_wire)).unwrap());
        }
    };
    let run_vesper_enc = || {
        for _ in 0..ABBA_ENCODE_OPS {
            black_box(black_box(&ck_port).to_json().unwrap());
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust_enc();
        run_vesper_enc();
        run_vesper_enc();
        run_rust_enc();
    }
    let mut enc_pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust_enc();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper_enc();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper_enc();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust_enc();
        let a2 = t3.elapsed().as_nanos().max(1);
        enc_pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs checkpoint_encode {}", enc_pairs.join(" "));
}

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_role_quorum() {
    let keys = typed_keys();
    let role_keys: Vec<RoleKey<'_>> = keys
        .iter()
        .map(|k| RoleKey {
            id: k.id,
            kind: k.kind,
            public: &k.public,
        })
        .collect();
    let payload = vec![b'{'; 2048];
    let sigs_bytes: Vec<Vec<u8>> = keys.iter().map(|k| (k.sign)(&payload)).collect();
    let signatures: Vec<RoleSignature<'_>> = keys
        .iter()
        .zip(&sigs_bytes)
        .map(|(k, s)| RoleSignature {
            keyid: k.id,
            sig: s,
        })
        .collect();
    let role: Vec<[u8; KEYID_LEN]> = keys.iter().map(|k| k.id).collect();
    let threshold = keys.len() as u64;
    let run_rust = || {
        for _ in 0..ABBA_QUORUM_OPS {
            assert!(
                reference::verify_role_quorum(
                    black_box(&payload),
                    black_box(&role),
                    threshold,
                    black_box(&role_keys),
                    black_box(&signatures)
                )
                .is_ok()
            );
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_QUORUM_OPS {
            assert!(
                verify_role_quorum(
                    black_box(&payload),
                    black_box(&role),
                    threshold,
                    black_box(&role_keys),
                    black_box(&signatures)
                )
                .is_ok()
            );
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs role_quorum {}", pairs.join(" "));
}

fn canonical_abba(workload: &str, unicode: bool) {
    let mut doc = String::from(
        "{\"signed\":{\"_type\":\"targets\",\"spec_version\":\"1.0.0\",\"version\":42,\"expires\":\"2030-01-01T00:00:00Z\",\"targets\":{",
    );
    for i in 0..48 {
        if i > 0 {
            doc.push(',');
        }
        doc.push_str(&format!(
            "\"pkg/item-{i}{}.tar.zst\":{{\"length\":{len},\"hashes\":{{\"sha256\":\"aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa\"}},\"custom\":{{\"z\":1,\"a\\n\":[1,2,3]}}}}",
            if unicode { "-e\u{301}\u{d55c}\u{e9}" } else { "" },
            len = 4096 + i * 17
        ));
    }
    doc.push_str("}},\"signatures\":[{\"keyid\":\"00\",\"sig\":\"11\"}]}");
    let bytes = doc.as_bytes();
    let run_rust = || {
        for _ in 0..ABBA_CANON_OPS {
            assert!(black_box(reference_canonical(black_box(bytes))).is_ok());
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_CANON_OPS {
            assert!(black_box(canonical_json(black_box(bytes))).is_ok());
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs {workload} {}", pairs.join(" "));
}

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_canonical_json() {
    canonical_abba("canonical_json", false);
}

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_canonical_json_unicode() {
    canonical_abba("canonical_json_unicode", true);
}

// ---------------------------------------------------------------------------
// Key decoding: `decode_key` against `tough`'s `Key` and `Key::key_id`.

const KEY_CASES: usize = 20000;
const KEY_SEED: u64 = 0x9e37_79b9_7f4a_7c15;
const PEM_LINE_COLS: usize = 64;
const OID_RSA_ENCRYPTION: &[u8] = &[0x2a, 0x86, 0x48, 0x86, 0xf7, 0x0d, 0x01, 0x01, 0x01];
const OID_EC_PUBLIC_KEY: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x02, 0x01];
const OID_SECP256R1: &[u8] = &[0x2a, 0x86, 0x48, 0xce, 0x3d, 0x03, 0x01, 0x07];
const DER_SEQUENCE: u8 = 0x30;
const DER_OID: u8 = 0x06;
const DER_NULL: u8 = 0x05;
const DER_BIT_STRING: u8 = 0x03;
const DER_SHORT_MAX: usize = 127;
const DER_LEN_BYTE_MASK: usize = 0xff;
const DER_LEN_BYTE_BITS: usize = 8;
const DER_LONG_1: u8 = 0x81;
const DER_LONG_2: u8 = 0x82;

fn der_len(n: usize, style: u8) -> Vec<u8> {
    match style {
        // Non-minimal one-byte long form, then a two-byte form.
        1 if n <= DER_LEN_BYTE_MASK => vec![DER_LONG_1, n as u8],
        2 => vec![
            DER_LONG_2,
            (n >> DER_LEN_BYTE_BITS) as u8,
            (n & DER_LEN_BYTE_MASK) as u8,
        ],
        _ if n <= DER_SHORT_MAX => vec![n as u8],
        _ if n <= DER_LEN_BYTE_MASK => vec![DER_LONG_1, n as u8],
        _ => vec![
            DER_LONG_2,
            (n >> DER_LEN_BYTE_BITS) as u8,
            (n & DER_LEN_BYTE_MASK) as u8,
        ],
    }
}

fn der_tlv(tag: u8, body: &[u8], style: u8) -> Vec<u8> {
    let mut v = vec![tag];
    v.extend(der_len(body.len(), style));
    v.extend_from_slice(body);
    v
}

fn spki(alg_oid: &[u8], param_oid: Option<&[u8]>, key: &[u8], style: u8) -> Vec<u8> {
    let mut alg = der_tlv(DER_OID, alg_oid, 0);
    alg.extend(match param_oid {
        Some(oid) => der_tlv(DER_OID, oid, 0),
        None => der_tlv(DER_NULL, &[], 0),
    });
    let mut bits = vec![0u8];
    bits.extend_from_slice(key);
    let mut body = der_tlv(DER_SEQUENCE, &alg, 0);
    body.extend(der_tlv(DER_BIT_STRING, &bits, style));
    der_tlv(DER_SEQUENCE, &body, style)
}

fn base64_std(data: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut s = String::new();
    for chunk in data.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |a, (i, b)| a | (u32::from(*b) << (16 - 8 * i)));
        for i in 0..4 {
            if i <= chunk.len() {
                s.push(TABLE[((n >> (18 - 6 * i)) & 63) as usize] as char);
            } else {
                s.push('=');
            }
        }
    }
    s
}

fn pem(label: &str, der: &[u8], eol: &str, wrap: bool) -> String {
    let b64 = base64_std(der);
    let mut s = format!("-----BEGIN {label}-----{eol}");
    if wrap {
        for line in b64.as_bytes().chunks(PEM_LINE_COLS) {
            s.push_str(std::str::from_utf8(line).unwrap());
            s.push_str(eol);
        }
    } else {
        s.push_str(&b64);
        s.push_str(eol);
    }
    s.push_str(&format!("-----END {label}-----"));
    s
}

fn json_escape(s: &str) -> String {
    serde_json::to_string(s).unwrap()
}

fn key_doc(keytype: &str, scheme: &str, public: &str) -> String {
    format!(
        "{{\"keytype\":{},\"scheme\":{},\"keyval\":{{\"public\":{}}}}}",
        json_escape(keytype),
        json_escape(scheme),
        json_escape(public)
    )
}

fn mutate_der(rng: &mut Xorshift, der: &mut Vec<u8>) {
    match rng.below(6) {
        0 if !der.is_empty() => {
            let i = rng.below(der.len() as u64) as usize;
            der[i] ^= 1 << rng.below(8);
        }
        1 if !der.is_empty() => {
            let n = rng.below(der.len() as u64) as usize;
            der.truncate(n);
        }
        2 => der.push(rng.below(256) as u8),
        3 if der.len() > 1 => {
            der.remove(rng.below(der.len() as u64) as usize);
        }
        _ => {}
    }
}

fn key_case(rng: &mut Xorshift, rsa_der: &[u8], ec_point: &[u8], ed_public: &[u8]) -> Vec<u8> {
    let style = rng.below(5) as u8 % 3;
    let wrap = rng.below(3) != 0;
    let eol = ["\n", "\r\n", " "][rng.below(3) as usize];
    let label = ["PUBLIC KEY", "PUBLIC KEY", "RSA PUBLIC KEY", ""][rng.below(4) as usize];
    let mut ed = hex::encode(ed_public);
    if rng.below(4) == 0 {
        ed = ed.to_uppercase();
    }
    if rng.below(8) == 0 {
        ed.pop();
    }
    let mut spki_rsa = spki(OID_RSA_ENCRYPTION, None, rsa_der, style);
    let mut spki_ec = spki(OID_EC_PUBLIC_KEY, Some(OID_SECP256R1), ec_point, style);
    if rng.below(3) == 0 {
        mutate_der(rng, &mut spki_rsa);
        mutate_der(rng, &mut spki_ec);
    }
    if rng.below(10) == 0 {
        spki_ec = spki(OID_RSA_ENCRYPTION, None, ec_point, style);
        spki_rsa = spki(OID_EC_PUBLIC_KEY, Some(OID_SECP256R1), rsa_der, style);
    }
    let rsa_pem = pem(label, &spki_rsa, eol, wrap);
    let ec_pem = pem(label, &spki_ec, eol, wrap);
    let (keytype, scheme, public) = match rng.below(7) {
        0 => ("ed25519", "ed25519", ed),
        1 => ("ecdsa", "ecdsa-sha2-nistp256", ec_pem),
        2 => ("ecdsa-sha2-nistp256", "ecdsa-sha2-nistp256", ec_pem),
        3 => ("ecdsa", "ecdsa-sha2-nistp256", hex::encode(ec_point)),
        4 => ("rsa", "rsassa-pss-sha256", rsa_pem),
        5 => (
            "rsa",
            "rsassa-pss-sha256",
            format!("\u{a0}{rsa_pem}\u{2003}"),
        ),
        _ => ("ed25519", "rsassa-pss-sha256", ed),
    };
    let mut doc = key_doc(keytype, scheme, &public);
    match rng.below(14) {
        0 => doc = doc.replacen("keytype", "keytypx", 1),
        1 => doc = doc.replacen("\"scheme\"", "\"schema\"", 1),
        2 => doc = doc.replacen("public", "publik", 1),
        3 => doc = doc.replacen("keyval", "keyvaI", 1),
        4 => doc.insert_str(1, "\"extra\":{\"a\":[1,2,{\"b\":null}]},"),
        5 => doc.insert_str(1, "\"x\":1.5,"),
        6 => doc = doc.replacen("\"public\"", "\"public\":\"00\",\"public\"", 1),
        7 => doc = doc.replacen("\"keyval\":{", "\"keyval\":{\"\u{e9}\":2,", 1),
        8 => {
            let mut bytes = doc.into_bytes();
            let i = rng.below(bytes.len() as u64) as usize;
            bytes[i] = MUTATION_BYTES[rng.below(MUTATION_BYTES.len() as u64) as usize];
            return bytes;
        }
        9 => doc = format!(" {doc} "),
        10 => doc = doc.replacen("\\n", "\\n\\n", 1),
        _ => {}
    }
    doc.into_bytes()
}

mod key_reference {
    use super::*;
    use tough::schema::key::Key;

    pub fn decode(doc: &[u8]) -> Option<(RoleKeyKind, [u8; KEYID_LEN], Vec<u8>)> {
        let key: Key = serde_json::from_slice(doc).ok()?;
        let id: [u8; KEYID_LEN] = key.key_id().ok()?.to_vec().try_into().ok()?;
        let (kind, public) = match &key {
            Key::Ed25519 { keyval, .. } => (RoleKeyKind::Ed25519, keyval.public.to_vec()),
            Key::Ecdsa { keyval, .. } | Key::EcdsaOld { keyval, .. } => {
                (RoleKeyKind::EcdsaP256, keyval.public.to_vec())
            }
            Key::Rsa { keyval, .. } => (RoleKeyKind::RsaPssSha256, keyval.public.to_vec()),
        };
        Some((kind, id, public))
    }
}

#[test]
fn decode_key_matches_tough() {
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let rsa_der = rsa.public_key().as_ref().to_vec();
    let ec = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let ec_point = ec.public_key().as_ref().to_vec();
    let ed = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let ed_public = ed.public_key().as_ref().to_vec();
    let mut rng = Xorshift(KEY_SEED);
    let (mut accepted, mut diffs) = (0usize, 0usize);
    for case in 0..KEY_CASES {
        let doc = key_case(&mut rng, &rsa_der, &ec_point, &ed_public);
        let expected = key_reference::decode(&doc);
        let got = vesper_loom_tuf::decode_key(&doc).map(|k| (k.kind, k.id, k.public));
        if expected.is_some() {
            accepted += 1;
        }
        if expected != got {
            diffs += 1;
            if diffs <= 5 {
                eprintln!(
                    "case {case}: {}\n  tough {:?}\n  port  {:?}",
                    String::from_utf8_lossy(&doc),
                    expected.as_ref().map(|e| (e.0, e.2.len())),
                    got.as_ref().map(|e| (e.0, e.2.len()))
                );
            }
        }
    }
    println!("decode_key cases {KEY_CASES} accepted {accepted} diffs {diffs}");
    assert_eq!(diffs, 0);
    assert!(
        accepted > KEY_CASES / 5,
        "too few accepted keys: {accepted}"
    );
}

const ABBA_KEY_OPS: usize = 8;

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_decode_key() {
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let ec = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let ed = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let docs = [
        key_doc(
            "rsa",
            "rsassa-pss-sha256",
            &pem(
                "PUBLIC KEY",
                &spki(OID_RSA_ENCRYPTION, None, rsa.public_key().as_ref(), 0),
                "\n",
                true,
            ),
        ),
        key_doc(
            "ecdsa",
            "ecdsa-sha2-nistp256",
            &pem(
                "PUBLIC KEY",
                &spki(
                    OID_EC_PUBLIC_KEY,
                    Some(OID_SECP256R1),
                    ec.public_key().as_ref(),
                    0,
                ),
                "\n",
                true,
            ),
        ),
        key_doc("ed25519", "ed25519", &hex::encode(ed.public_key().as_ref())),
    ];
    let run_rust = || {
        for _ in 0..ABBA_KEY_OPS {
            for doc in &docs {
                assert!(black_box(key_reference::decode(black_box(doc.as_bytes()))).is_some());
            }
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_KEY_OPS {
            for doc in &docs {
                assert!(
                    black_box(vesper_loom_tuf::decode_key(black_box(doc.as_bytes()))).is_some()
                );
            }
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs decode_key {}", pairs.join(" "));
}

// ---------------------------------------------------------------------------
// Root parsing: `parse_root_document` against `tough`'s `Signed<Root>`.

const ROOT_CASES: usize = 20000;
const ROOT_SEED: u64 = 0xd1b5_4a32_d192_ed03;
const NORMALIZED_EXPIRES: &str = "2030-01-01T00:00:00Z";

type RootSummary = (
    u64,
    bool,
    jiff::Timestamp,
    BTreeMap<[u8; KEYID_LEN], (RoleKeyKind, Vec<u8>)>,
    BTreeMap<u8, (u64, Vec<[u8; KEYID_LEN]>)>,
);

fn role_code(role: tough::schema::RoleType) -> u8 {
    use tough::schema::RoleType as R;
    match role {
        R::Root => 1,
        R::Snapshot => 2,
        R::Targets => 3,
        R::Timestamp => 4,
        R::DelegatedTargets => 5,
    }
}

fn reference_root(doc: &[u8]) -> Option<(RootSummary, Vec<u8>)> {
    use tough::schema::{Role, Root, Signed, key::Key};
    let signed: Signed<Root> = serde_json::from_slice(doc).ok()?;
    let root = &signed.signed;
    let mut keys = BTreeMap::new();
    for (id, key) in &root.keys {
        let (kind, public) = match key {
            Key::Ed25519 { keyval, .. } => (RoleKeyKind::Ed25519, keyval.public.to_vec()),
            Key::Ecdsa { keyval, .. } | Key::EcdsaOld { keyval, .. } => {
                (RoleKeyKind::EcdsaP256, keyval.public.to_vec())
            }
            Key::Rsa { keyval, .. } => (RoleKeyKind::RsaPssSha256, keyval.public.to_vec()),
        };
        keys.insert(id.to_vec().try_into().ok()?, (kind, public));
    }
    let mut roles = BTreeMap::new();
    for (role, role_keys) in &root.roles {
        let ids: Vec<[u8; KEYID_LEN]> = role_keys
            .keyids
            .iter()
            .filter_map(|id| id.to_vec().try_into().ok())
            .collect();
        roles.insert(role_code(*role), (role_keys.threshold.get(), ids));
    }
    let summary = (
        root.version.get(),
        root.consistent_snapshot,
        root.expires,
        keys,
        roles,
    );
    Some((summary, root.canonical_form().ok()?))
}

fn port_root(doc: &[u8]) -> Option<(RootSummary, Vec<u8>)> {
    use vesper_loom_tuf::RootRole as R;
    let root = vesper_loom_tuf::parse_root_document(doc).ok()?;
    let keys = root
        .keys
        .iter()
        .map(|k| (k.id, (k.kind, k.public.clone())))
        .collect();
    let roles = root
        .roles
        .iter()
        .map(|r| {
            let code = match r.role {
                R::Root => 1,
                R::Snapshot => 2,
                R::Targets => 3,
                R::Timestamp => 4,
                R::DelegatedTargets => 5,
            };
            (code, (r.threshold, r.keyids.clone()))
        })
        .collect();
    Some((
        (
            root.version,
            root.consistent_snapshot,
            root.expires,
            keys,
            roles,
        ),
        root.payload,
    ))
}

fn pick<'a>(rng: &mut Xorshift, items: &'a [&'a str]) -> &'a str {
    items[rng.below(items.len() as u64) as usize]
}

fn root_case(rng: &mut Xorshift, key_docs: &[(String, String)]) -> (Vec<u8>, bool) {
    let clean = rng.below(2) == 0;
    let dice = |rng: &mut Xorshift, n: u64| if clean { n } else { rng.below(n) };
    let mut keys = Vec::new();
    let mut ids = Vec::new();
    for _ in 0..rng.below(4) {
        let (doc, id) = &key_docs[rng.below(key_docs.len() as u64) as usize];
        let declared = match dice(rng, 12) {
            0 => "00".repeat(32),
            1 => id.to_uppercase(),
            2 => id[2..].to_string(),
            3 => format!("{id}zz"),
            _ => id.clone(),
        };
        keys.push(format!("\"{declared}\":{doc}"));
        ids.push(declared);
    }
    let role_names = [
        "root",
        "snapshot",
        "targets",
        "timestamp",
        "delegated-targets",
        "mirrors",
    ];
    let mut roles = Vec::new();
    for name in role_names {
        if rng.below(5) == 0 || (name == "mirrors" && (clean || rng.below(12) != 0)) {
            continue;
        }
        let list: Vec<String> = (0..rng.below(4))
            .map(|_| match dice(rng, 8) {
                0 => "\"abcd\"".to_string(),
                1 => "\"xyz\"".to_string(),
                2 => "7".to_string(),
                _ if !ids.is_empty() => {
                    format!("\"{}\"", ids[rng.below(ids.len() as u64) as usize])
                }
                _ => "\"11\"".to_string(),
            })
            .collect();
        let threshold = pick(
            rng,
            if clean {
                &["1", "2"]
            } else {
                &[
                    "1",
                    "1",
                    "2",
                    "0",
                    "18446744073709551615",
                    "18446744073709551616",
                    "-1",
                    "1.0",
                    "\"1\"",
                ]
            },
        );
        let extra = if !clean && rng.below(6) == 0 {
            ",\"x\":[1]"
        } else {
            ""
        };
        let dup = if !clean && rng.below(25) == 0 {
            ",\"threshold\":2"
        } else {
            ""
        };
        roles.push(format!(
            "\"{name}\":{{\"keyids\":[{}],\"threshold\":{threshold}{dup}{extra}}}",
            list.join(",")
        ));
    }
    let expires = match dice(rng, 12) {
        0 => "2030-01-01T00:00:00+00:00",
        1 => "2030-01-01 00:00:00Z",
        2 => "2030-01-01T00:00:00.5Z",
        3 => "not a time",
        _ => NORMALIZED_EXPIRES,
    };
    let version = pick(
        rng,
        if clean {
            &["7"]
        } else {
            &[
                "1",
                "7",
                "7",
                "0",
                "-3",
                "1.5",
                "\"2\"",
                "18446744073709551615",
            ]
        },
    );
    let consistent = pick(
        rng,
        if clean {
            &["true", "false"]
        } else {
            &["true", "false", "true", "\"true\"", "null"]
        },
    );
    let ty = pick(
        rng,
        if clean {
            &["\"root\""]
        } else {
            &["\"root\"", "\"root\"", "\"root\"", "\"targets\"", "5"]
        },
    );
    let spec = pick(
        rng,
        if clean {
            &["\"1.0.0\""]
        } else {
            &["\"1.0.0\"", "\"1.0.0\"", "1"]
        },
    );
    let extra = match dice(rng, 8) {
        0 => ",\"x\":{\"b\":2,\"a\":1}",
        1 => ",\"version\":9",
        2 => ",\"_type\":\"root\"",
        3 => ",\"\u{e9}\":\"e\u{301}\"",
        _ => "",
    };
    let sigs = pick(
        rng,
        if clean {
            &["[]"]
        } else {
            &["[]", "[]", "[]", "{}", "1"]
        },
    );
    let mut doc = format!(
        "{{\"signed\":{{\"_type\":{ty},\"spec_version\":{spec},\"consistent_snapshot\":{consistent},\"version\":{version},\"expires\":\"{expires}\",\"keys\":{{{}}},\"roles\":{{{}}}{extra}}},\"signatures\":{sigs}}}",
        keys.join(","),
        roles.join(",")
    );
    match dice(rng, 14) {
        0 => doc = doc.replacen("\"keys\"", "\"kays\"", 1),
        1 => doc = doc.replacen("\"roles\"", "\"roles\":{},\"roles\"", 1),
        2 => doc = doc.replacen("\"signatures\"", "\"signatures\":[],\"signatures\"", 1),
        3 => doc = doc.replacen("\"version\"", "\"version\":1,\"version\"", 1),
        4 => doc = doc.replacen("\"keyids\"", "\"keyids\":[],\"keyids\"", 1),
        5 => doc = doc.replacen("\"keytype\"", "\"keytype\":\"rsa\",\"keytype\"", 1),
        6 => {
            let mut bytes = doc.into_bytes();
            let i = rng.below(bytes.len() as u64) as usize;
            bytes[i] = MUTATION_BYTES[rng.below(MUTATION_BYTES.len() as u64) as usize];
            return (bytes, false);
        }
        _ => {}
    }
    (doc.into_bytes(), ty == "\"root\"")
}

#[test]
fn parse_root_matches_tough() {
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let rsa_der = rsa.public_key().as_ref().to_vec();
    let ec = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let ec_point = ec.public_key().as_ref().to_vec();
    let ed = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let ed_public = ed.public_key().as_ref().to_vec();
    let mut key_rng = Xorshift(ROOT_SEED);
    let mut key_docs = Vec::new();
    while key_docs.len() < 12 {
        let doc = key_case(&mut key_rng, &rsa_der, &ec_point, &ed_public);
        if let Some((_, id, _)) = key_reference::decode(&doc) {
            key_docs.push((String::from_utf8(doc).unwrap(), hex::encode(id)));
        }
    }
    let mut rng = Xorshift(ROOT_SEED ^ 1);
    let (mut accepted, mut diffs, mut payload_checked) = (0usize, 0usize, 0usize);
    for case in 0..ROOT_CASES {
        let (doc, normalized) = root_case(&mut rng, &key_docs);
        let expected = reference_root(&doc);
        let got = port_root(&doc);
        let header = binding::tuf_root_header(&doc);
        let view = header.as_ref();
        let projected = if view.version() == 0 {
            assert!(view.expires().as_slice().is_empty());
            assert!(!view.consistent());
            None
        } else {
            std::str::from_utf8(view.expires().as_slice())
                .ok()
                .and_then(|text| text.parse::<jiff::Timestamp>().ok())
                .map(|expiry| (view.version(), view.consistent(), expiry))
        };
        assert_eq!(
            projected,
            got.as_ref().map(|((version, consistent, expires, ..), _)| (
                *version,
                *consistent,
                *expires
            )),
            "root header case {case}"
        );
        let same = match (&expected, &got) {
            (None, None) => true,
            (Some((a, pa)), Some((b, pb))) => {
                accepted += 1;
                if normalized {
                    payload_checked += 1;
                    a == b && pa == pb
                } else {
                    a == b
                }
            }
            _ => false,
        };
        if !same {
            diffs += 1;
            if diffs <= 5 {
                eprintln!(
                    "case {case}: {}\n  tough {:?}\n  port  {:?}",
                    String::from_utf8_lossy(&doc),
                    expected.as_ref().map(|e| &e.0),
                    got.as_ref().map(|e| &e.0)
                );
            }
        }
    }
    println!(
        "parse_root cases {ROOT_CASES} accepted {accepted} payload-checked {payload_checked} diffs {diffs}"
    );
    assert_eq!(diffs, 0);
    assert!(
        accepted > ROOT_CASES / 20,
        "too few accepted roots: {accepted}"
    );
}

const ABBA_ROOT_OPS: usize = 4;

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_parse_root() {
    let rsa = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    let ec = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let ed = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    let key_docs = [
        key_doc(
            "rsa",
            "rsassa-pss-sha256",
            &pem(
                "PUBLIC KEY",
                &spki(OID_RSA_ENCRYPTION, None, rsa.public_key().as_ref(), 0),
                "\n",
                true,
            ),
        ),
        key_doc(
            "ecdsa",
            "ecdsa-sha2-nistp256",
            &hex::encode(ec.public_key().as_ref()),
        ),
        key_doc("ed25519", "ed25519", &hex::encode(ed.public_key().as_ref())),
    ];
    let ids: Vec<String> = key_docs
        .iter()
        .map(|d| hex::encode(key_reference::decode(d.as_bytes()).unwrap().1))
        .collect();
    let keys: Vec<String> = ids
        .iter()
        .zip(&key_docs)
        .map(|(id, doc)| format!("\"{id}\":{doc}"))
        .collect();
    let id_list = ids
        .iter()
        .map(|id| format!("\"{id}\""))
        .collect::<Vec<_>>()
        .join(",");
    let roles: Vec<String> = ["root", "snapshot", "targets", "timestamp"]
        .iter()
        .map(|r| format!("\"{r}\":{{\"keyids\":[{id_list}],\"threshold\":2}}"))
        .collect();
    let doc = format!(
        "{{\"signed\":{{\"_type\":\"root\",\"spec_version\":\"1.0.0\",\"consistent_snapshot\":true,\"version\":3,\"expires\":\"{NORMALIZED_EXPIRES}\",\"keys\":{{{}}},\"roles\":{{{}}}}},\"signatures\":[]}}",
        keys.join(","),
        roles.join(",")
    );
    let bytes = doc.as_bytes();
    let run_rust = || {
        for _ in 0..ABBA_ROOT_OPS {
            assert!(black_box(reference_root(black_box(bytes))).is_some());
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_ROOT_OPS {
            assert!(black_box(vesper_loom_tuf::parse_root_document(black_box(bytes))).is_ok());
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs parse_root {}", pairs.join(" "));
}

// ---------------------------------------------------------------------------
// Signatures and the root chain step against `tough`.

const CHAIN_CASES: usize = 1500;
const CHAIN_SEED: u64 = 0x2545_f491_4f6c_dd1d;

struct SignKey {
    doc: String,
    id: String,
    sign: SignFn,
}

fn sign_keys() -> Vec<SignKey> {
    let rng = SystemRandom::new();
    let mut keys = Vec::new();
    let mut push = |doc: String, sign: SignFn| {
        let id = hex::encode(key_reference::decode(doc.as_bytes()).unwrap().1);
        keys.push(SignKey { doc, id, sign });
    };
    for seed in [21u8, 22, 23] {
        let kp = Ed25519KeyPair::from_seed_unchecked(&[seed; 32]).unwrap();
        push(
            key_doc("ed25519", "ed25519", &hex::encode(kp.public_key().as_ref())),
            Box::new(move |m| kp.sign(m).as_ref().to_vec()),
        );
    }
    let kp = EcdsaKeyPair::generate(&ECDSA_P256_SHA256_ASN1_SIGNING).unwrap();
    let ec_rng = SystemRandom::new();
    push(
        key_doc(
            "ecdsa",
            "ecdsa-sha2-nistp256",
            &pem(
                "PUBLIC KEY",
                &spki(
                    OID_EC_PUBLIC_KEY,
                    Some(OID_SECP256R1),
                    kp.public_key().as_ref(),
                    0,
                ),
                "\n",
                true,
            ),
        ),
        Box::new(move |m| kp.sign(&ec_rng, m).unwrap().as_ref().to_vec()),
    );
    let kp = RsaKeyPair::generate(KeySize::Rsa2048).unwrap();
    push(
        key_doc(
            "rsa",
            "rsassa-pss-sha256",
            &pem(
                "PUBLIC KEY",
                &spki(OID_RSA_ENCRYPTION, None, kp.public_key().as_ref(), 0),
                "\n",
                true,
            ),
        ),
        Box::new(move |m| {
            let mut sig = vec![0u8; kp.public_modulus_len()];
            kp.sign(&RSA_PSS_SHA256, &rng, m, &mut sig).unwrap();
            sig
        }),
    );
    keys
}

fn signed_root_text(
    version: u64,
    key_idx: &[usize],
    root_idx: &[usize],
    threshold: u64,
    pool: &[SignKey],
) -> String {
    let keys: Vec<String> = key_idx
        .iter()
        .map(|&i| format!("\"{}\":{}", pool[i].id, pool[i].doc))
        .collect();
    let ids = |idx: &[usize]| {
        idx.iter()
            .map(|&i| format!("\"{}\"", pool[i].id))
            .collect::<Vec<_>>()
            .join(",")
    };
    format!(
        "{{\"_type\":\"root\",\"spec_version\":\"1.0.0\",\"consistent_snapshot\":true,\"version\":{version},\"expires\":\"{NORMALIZED_EXPIRES}\",\"keys\":{{{}}},\"roles\":{{\"root\":{{\"keyids\":[{}],\"threshold\":{threshold}}},\"snapshot\":{{\"keyids\":[{}],\"threshold\":1}},\"targets\":{{\"keyids\":[{}],\"threshold\":1}},\"timestamp\":{{\"keyids\":[{}],\"threshold\":1}}}}}}",
        keys.join(","),
        ids(root_idx),
        ids(&key_idx[..1]),
        ids(&key_idx[..1]),
        ids(&key_idx[..1]),
    )
}

fn signature_texts(
    rng: &mut Xorshift,
    clean: bool,
    signed: &str,
    signers: &[usize],
    pool: &[SignKey],
) -> Vec<String> {
    use tough::schema::{Role, Root, Signed};
    let probe = format!("{{\"signed\":{signed},\"signatures\":[]}}");
    let parsed: Signed<Root> = serde_json::from_str(&probe).unwrap();
    let payload = parsed.signed.canonical_form().unwrap();
    let mut out = Vec::new();
    for &i in signers {
        let mut sig = (pool[i].sign)(&payload);
        let mut id = pool[i].id.clone();
        match if clean { 99 } else { rng.below(14) } {
            0 => {
                let n = rng.below(sig.len() as u64) as usize;
                sig[n] ^= 1;
            }
            1 => sig.truncate(sig.len() / 2),
            2 => id = id.to_uppercase(),
            3 => id.truncate(id.len() - 2),
            4 => {
                id.pop();
            }
            5 => out.push(format!(
                "{{\"keyid\":\"{id}\",\"sig\":\"{}\"}}",
                hex::encode(&sig)
            )),
            _ => {}
        }
        let mut text = format!("{{\"keyid\":\"{id}\",\"sig\":\"{}\"", hex::encode(&sig));
        match if clean { 99 } else { rng.below(12) } {
            0 => text.push_str(",\"extra\":[1,{\"a\":null}]"),
            1 => text.push_str(",\"sig\":\"00\""),
            2 => text.push_str(",\"keyid\":\"00\""),
            _ => {}
        }
        text.push('}');
        out.push(text);
    }
    if !clean && rng.below(8) == 0 {
        out.push("{\"keyid\":\"abcd\",\"sig\":\"00\"}".into());
    }
    if !clean && rng.below(10) == 0 {
        out.push("{\"keyid\":\"zz\",\"sig\":\"00\"}".into());
    }
    if !clean && rng.below(12) == 0 {
        out.push("7".into());
    }
    out
}

fn subset(rng: &mut Xorshift, n: usize, min: usize) -> Vec<usize> {
    loop {
        let s: Vec<usize> = (0..n).filter(|_| rng.below(2) == 0).collect();
        if s.len() >= min {
            return s;
        }
    }
}

#[test]
fn root_chain_step_matches_tough() {
    use tough::schema::{Root, Signed};
    let pool = sign_keys();
    let mut rng = Xorshift(CHAIN_SEED);
    let (mut accepted, mut diffs, mut sig_checked) = (0usize, 0usize, 0usize);
    for case in 0..CHAIN_CASES {
        let cur_keys = subset(&mut rng, pool.len(), 1);
        let cur_root = subset(&mut rng, cur_keys.len(), 1)
            .into_iter()
            .map(|i| cur_keys[i])
            .collect::<Vec<_>>();
        let cur_threshold = 1 + rng.below(cur_root.len() as u64);
        let version = 1 + rng.below(5);
        let cur_signed = signed_root_text(version, &cur_keys, &cur_root, cur_threshold, &pool);
        let clean = rng.below(2) == 0;
        let cur_sigs = signature_texts(&mut rng, clean, &cur_signed, &cur_root, &pool);
        let cur_doc = format!(
            "{{\"signed\":{cur_signed},\"signatures\":[{}]}}",
            cur_sigs.join(",")
        );

        let new_keys = subset(&mut rng, pool.len(), 1);
        let new_root = subset(&mut rng, new_keys.len(), 1)
            .into_iter()
            .map(|i| new_keys[i])
            .collect::<Vec<_>>();
        let new_threshold = 1 + rng.below(new_root.len() as u64);
        let new_version = match if clean { 9 } else { rng.below(10) } {
            0 => version,
            1 => version + 2,
            _ => version + 1,
        };
        let new_signed = signed_root_text(new_version, &new_keys, &new_root, new_threshold, &pool);
        // Signers: some of the new root keys and some of the current ones.
        let mut signers: Vec<usize> = new_root
            .iter()
            .chain(&cur_root)
            .copied()
            .filter(|_| clean || rng.below(4) != 0)
            .collect();
        if clean || rng.below(6) != 0 {
            signers.sort_unstable();
            signers.dedup();
        }
        let new_sigs = signature_texts(&mut rng, clean, &new_signed, &signers, &pool);
        let mut sigs_text = format!("[{}]", new_sigs.join(","));
        if rng.below(30) == 0 {
            sigs_text = format!("{sigs_text},\"signatures\":[]");
        }
        let new_doc = format!("{{\"signed\":{new_signed},\"signatures\":{sigs_text}}}");

        let expected = (|| {
            let cur: Signed<Root> = serde_json::from_str(&cur_doc).ok()?;
            let new: Signed<Root> = serde_json::from_str(&new_doc).ok()?;
            cur.signed.verify_role(&cur).ok()?;
            cur.signed.verify_role(&new).ok()?;
            new.signed.verify_role(&new).ok()?;
            (cur.signed.version.get() + 1 == new.signed.version.get()).then_some(())
        })()
        .is_some();
        let got = (|| {
            let cur = vesper_loom_tuf::verify_trusted_root(cur_doc.as_bytes()).ok()?;
            vesper_loom_tuf::verify_root_update(&cur, new_doc.as_bytes()).ok()
        })()
        .is_some();
        assert_eq!(
            binding::tuf_root_step(cur_doc.as_bytes(), new_doc.as_bytes()),
            expected,
            "Vesper root rotation, case {case}"
        );
        // Signature arrays parse alike.
        let reference_sigs: Option<Vec<(Vec<u8>, Vec<u8>)>> = {
            #[derive(serde::Deserialize)]
            struct Sigs {
                signatures: Vec<tough::schema::Signature>,
            }
            serde_json::from_str::<Sigs>(&new_doc).ok().map(|s| {
                s.signatures
                    .iter()
                    .map(|g| (g.keyid.to_vec(), g.sig.to_vec()))
                    .collect()
            })
        };
        let port_sigs = vesper_loom_tuf::parse_signatures(new_doc.as_bytes())
            .ok()
            .map(|v| v.into_iter().map(|g| (g.keyid, g.sig)).collect::<Vec<_>>());
        sig_checked += usize::from(reference_sigs.is_some());
        if expected {
            accepted += 1;
        }
        if expected != got || reference_sigs != port_sigs {
            diffs += 1;
            if diffs <= 5 {
                eprintln!(
                    "case {case}: tough {expected} port {got}\n  sigs tough {:?}\n  sigs port  {:?}\n  new {new_doc}",
                    reference_sigs.as_ref().map(Vec::len),
                    port_sigs.as_ref().map(Vec::len)
                );
            }
        }
    }
    println!(
        "root chain cases {CHAIN_CASES} accepted {accepted} signature arrays {sig_checked} diffs {diffs}"
    );
    assert_eq!(diffs, 0);
    assert!(accepted > CHAIN_CASES / 20, "too few accepted: {accepted}");
}

const ABBA_CHAIN_OPS: usize = 2;

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_root_chain_step() {
    measure_root_step("root_chain_step", |current, next| {
        vesper_loom_tuf::verify_trusted_root(current)
            .and_then(|root| vesper_loom_tuf::verify_root_update(&root, next))
            .is_ok()
    });
}

#[test]
#[ignore = "ABBA comparison for the all-Vesper rotation candidate"]
fn abba_vesper_root_step() {
    measure_root_step("vesper_root_step", binding::tuf_root_step);
}

fn measure_root_step(label: &str, verify: impl Fn(&[u8], &[u8]) -> bool) {
    use tough::schema::{Root, Signed};
    let pool = sign_keys();
    let all = [0usize, 1, 3, 4];
    let root_keys = [0usize, 1, 3];
    let mut rng = Xorshift(CHAIN_SEED);
    let doc_for = |version: u64, rng: &mut Xorshift| {
        let signed = signed_root_text(version, &all, &root_keys, 2, &pool);
        let sigs = signature_texts(rng, true, &signed, &root_keys, &pool);
        format!(
            "{{\"signed\":{signed},\"signatures\":[{}]}}",
            sigs.join(",")
        )
    };
    let cur_doc = doc_for(1, &mut rng);
    let new_doc = doc_for(2, &mut rng);
    let run_rust = || {
        for _ in 0..ABBA_CHAIN_OPS {
            let ok = (|| {
                let cur: Signed<Root> = serde_json::from_str(black_box(&cur_doc)).ok()?;
                let new: Signed<Root> = serde_json::from_str(black_box(&new_doc)).ok()?;
                cur.signed.verify_role(&cur).ok()?;
                cur.signed.verify_role(&new).ok()?;
                new.signed.verify_role(&new).ok()?;
                (cur.signed.version.get() + 1 == new.signed.version.get()).then_some(())
            })();
            assert!(black_box(ok).is_some());
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_CHAIN_OPS {
            assert!(black_box(verify(
                black_box(cur_doc.as_bytes()),
                black_box(new_doc.as_bytes())
            )));
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs {label} {}", pairs.join(" "));
}

// ---------------------------------------------------------------------------
// Timestamp and snapshot against `tough`.

const META_CASES: usize = 3000;
const META_SEED: u64 = 0x6c07_8965_a2f1_9d3b;

type MetaSummary = (
    u64,
    jiff::Timestamp,
    BTreeMap<String, (u64, Option<u64>, Option<Vec<u8>>)>,
);

fn meta_entry(rng: &mut Xorshift, clean: bool) -> (String, String) {
    let names = [
        "snapshot.json",
        "targets.json",
        "\u{e9}.json",
        "e\u{301}.json",
        "a/b.json",
        "",
    ];
    let name = if clean {
        names[rng.below(2) as usize]
    } else {
        pick(rng, &names)
    };
    let version = pick(
        rng,
        if clean {
            &["1", "5"]
        } else {
            &["1", "5", "0", "-1", "1.5", "\"2\"", "18446744073709551615"]
        },
    );
    let mut fields = vec![format!("\"version\":{version}")];
    match if clean { rng.below(2) } else { rng.below(8) } {
        0 => {}
        1 => fields.push("\"length\":10".into()),
        2 => fields.push("\"length\":null".into()),
        3 => fields.push("\"length\":-1".into()),
        4 => fields.push("\"length\":1.5".into()),
        5 => fields.push("\"length\":18446744073709551616".into()),
        6 => fields.push("\"length\":0".into()),
        _ => fields.push("\"length\":7,\"length\":8".into()),
    }
    match if clean { rng.below(2) } else { rng.below(9) } {
        0 => {}
        1 => fields.push("\"hashes\":{\"sha256\":\"abcd\"}".into()),
        2 => fields.push("\"hashes\":null".into()),
        3 => fields.push("\"hashes\":{\"sha256\":\"zz\"}".into()),
        4 => fields.push("\"hashes\":{\"sha256\":\"ab\",\"sha512\":\"00\"}".into()),
        5 => fields.push("\"hashes\":{}".into()),
        6 => fields.push("\"hashes\":5".into()),
        7 => fields.push("\"hashes\":{\"sha256\":\"ab\",\"sha256\":\"cd\"}".into()),
        _ => fields.push("\"hashes\":{\"SHA256\":\"ab\"}".into()),
    }
    if !clean && rng.below(8) == 0 {
        fields.push("\"extra\":[1,{\"a\":true}]".into());
    }
    (name.to_string(), format!("{{{}}}", fields.join(",")))
}

fn meta_case(
    rng: &mut Xorshift,
    kind: &str,
    root_sign: &SignKey,
    other: &SignKey,
) -> (Vec<u8>, bool) {
    use tough::schema::{Role, Signed, Snapshot, Timestamp};
    let clean = rng.below(2) == 0;
    let count = if kind == "timestamp" && clean {
        1
    } else {
        rng.below(4)
    };
    let entries: Vec<String> = (0..count)
        .map(|_| {
            let (name, body) = meta_entry(rng, clean);
            format!("{}:{body}", json_escape(&name))
        })
        .collect();
    let version = pick(
        rng,
        if clean {
            &["3"]
        } else {
            &["3", "1", "0", "-2", "1.5", "\"4\""]
        },
    );
    let expires = pick(
        rng,
        if clean {
            &[NORMALIZED_EXPIRES]
        } else {
            &[NORMALIZED_EXPIRES, "2030-01-01T00:00:00.5Z", "nope"]
        },
    );
    let spec = pick(
        rng,
        if clean {
            &["\"1.0.0\""]
        } else {
            &["\"1.0.0\"", "2"]
        },
    );
    let extra = if !clean && rng.below(6) == 0 {
        ",\"x\":{\"b\":1}"
    } else {
        ""
    };
    let signed = format!(
        "{{\"_type\":\"{kind}\",\"spec_version\":{spec},\"version\":{version},\"expires\":\"{expires}\",\"meta\":{{{}}}{extra}}}",
        entries.join(",")
    );
    let probe = format!("{{\"signed\":{signed},\"signatures\":[]}}");
    let payload = if kind == "timestamp" {
        serde_json::from_str::<Signed<Timestamp>>(&probe)
            .ok()
            .and_then(|p| p.signed.canonical_form().ok())
    } else {
        serde_json::from_str::<Signed<Snapshot>>(&probe)
            .ok()
            .and_then(|p| p.signed.canonical_form().ok())
    }
    .unwrap_or_else(|| b"unsignable".to_vec());
    let signer = if !clean && rng.below(8) == 0 {
        other
    } else {
        root_sign
    };
    let mut sig = (signer.sign)(&payload);
    if !clean && rng.below(8) == 0 {
        sig[0] ^= 1;
    }
    let sigs = format!(
        "[{{\"keyid\":\"{}\",\"sig\":\"{}\"}}]",
        signer.id,
        hex::encode(&sig)
    );
    let doc = format!("{{\"signed\":{signed},\"signatures\":{sigs}}}");
    (doc.into_bytes(), true)
}

fn reference_meta(
    root: &tough::schema::Signed<tough::schema::Root>,
    kind: &str,
    doc: &[u8],
) -> Option<(MetaSummary, Vec<u8>)> {
    use tough::schema::{Metafile, Role, Signed, Snapshot, Timestamp};
    let files = |meta: &std::collections::HashMap<String, Metafile>| {
        meta.iter()
            .map(|(name, m)| {
                (
                    name.clone(),
                    (
                        m.version.get(),
                        m.length,
                        m.hashes.as_ref().map(|h| h.sha256.to_vec()),
                    ),
                )
            })
            .collect::<BTreeMap<_, _>>()
    };
    if kind == "timestamp" {
        let t: Signed<Timestamp> = serde_json::from_slice(doc).ok()?;
        root.signed.verify_role(&t).ok()?;
        if t.signed.meta.len() != 1 || !t.signed.meta.contains_key("snapshot.json") {
            return None;
        }
        Some((
            (
                t.signed.version.get(),
                t.signed.expires,
                files(&t.signed.meta),
            ),
            t.signed.canonical_form().ok()?,
        ))
    } else {
        let s: Signed<Snapshot> = serde_json::from_slice(doc).ok()?;
        root.signed.verify_role(&s).ok()?;
        Some((
            (
                s.signed.version.get(),
                s.signed.expires,
                files(&s.signed.meta),
            ),
            s.signed.canonical_form().ok()?,
        ))
    }
}

fn port_meta(
    root: &vesper_loom_tuf::ParsedRoot,
    kind: &str,
    doc: &[u8],
) -> Option<(MetaSummary, Vec<u8>)> {
    let parsed = if kind == "timestamp" {
        vesper_loom_tuf::verify_timestamp(root, doc).ok()?
    } else {
        vesper_loom_tuf::verify_snapshot(root, doc).ok()?
    };
    let files = parsed
        .files
        .iter()
        .map(|f| (f.name.clone(), (f.version, f.length, f.sha256.clone())))
        .collect();
    Some(((parsed.version, parsed.expires, files), parsed.payload))
}

#[test]
fn timestamp_and_snapshot_match_tough() {
    use tough::schema::{Root, Signed};
    let pool = sign_keys();
    let root_text = format!(
        "{{\"signed\":{},\"signatures\":[]}}",
        signed_root_text(1, &[0, 1], &[0], 1, &pool)
    );
    let tough_root: Signed<Root> = serde_json::from_str(&root_text).unwrap();
    let port_root = vesper_loom_tuf::parse_root_document(root_text.as_bytes()).unwrap();
    let mut rng = Xorshift(META_SEED);
    let (mut accepted, mut diffs, mut payloads) = (0usize, 0usize, 0usize);
    for case in 0..META_CASES {
        let kind = if case % 2 == 0 {
            "timestamp"
        } else {
            "snapshot"
        };
        let (doc, normalized) = meta_case(&mut rng, kind, &pool[0], &pool[1]);
        // `tough` keeps the last of two `meta` entries of one name and accepts a
        // `null` length or hashes; the port refuses both.
        let text = String::from_utf8_lossy(&doc).into_owned();
        let repeats_name = [
            "snapshot.json",
            "targets.json",
            "\u{e9}.json",
            "a/b.json",
            "",
        ]
        .iter()
        .any(|n| text.matches(&format!("{}:{{", json_escape(n))).count() > 1);
        if repeats_name || text.contains("null") {
            continue;
        }
        let expected = reference_meta(&tough_root, kind, &doc);
        let got = port_meta(&port_root, kind, &doc);
        let same = match (&expected, &got) {
            (None, None) => true,
            (Some((a, pa)), Some((b, pb))) => {
                accepted += 1;
                if normalized {
                    payloads += 1;
                    a == b && pa == pb
                } else {
                    a == b
                }
            }
            _ => false,
        };
        if !same {
            diffs += 1;
            if diffs <= 5 {
                eprintln!(
                    "case {case} {kind}: {text}\n  tough {:?}\n  port  {:?}",
                    expected.as_ref().map(|e| &e.0),
                    got.as_ref().map(|e| &e.0)
                );
            }
        }
    }
    println!(
        "meta cases {META_CASES} accepted {accepted} payload-checked {payloads} diffs {diffs}"
    );
    assert_eq!(diffs, 0);
    assert!(accepted > META_CASES / 20, "too few accepted: {accepted}");
}

const ABBA_META_OPS: usize = 8;
const ABBA_META_ENTRIES: usize = 48;

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_snapshot() {
    use tough::schema::{Role, Root, Signed, Snapshot};
    let pool = sign_keys();
    let root_text = format!(
        "{{\"signed\":{},\"signatures\":[]}}",
        signed_root_text(1, &[0, 1], &[0], 1, &pool)
    );
    let tough_root: Signed<Root> = serde_json::from_str(&root_text).unwrap();
    let port_root = vesper_loom_tuf::parse_root_document(root_text.as_bytes()).unwrap();
    let entries: Vec<String> = (0..ABBA_META_ENTRIES)
        .map(|i| {
            format!(
                "\"role-{i}.json\":{{\"version\":{},\"length\":{},\"hashes\":{{\"sha256\":\"{}\"}}}}",
                i + 1,
                1000 + i,
                "ab".repeat(32)
            )
        })
        .collect();
    let signed = format!(
        "{{\"_type\":\"snapshot\",\"spec_version\":\"1.0.0\",\"version\":9,\"expires\":\"{NORMALIZED_EXPIRES}\",\"meta\":{{{}}}}}",
        entries.join(",")
    );
    let probe: Signed<Snapshot> =
        serde_json::from_str(&format!("{{\"signed\":{signed},\"signatures\":[]}}")).unwrap();
    let sig = (pool[0].sign)(&probe.signed.canonical_form().unwrap());
    let doc = format!(
        "{{\"signed\":{signed},\"signatures\":[{{\"keyid\":\"{}\",\"sig\":\"{}\"}}]}}",
        pool[0].id,
        hex::encode(sig)
    );
    let bytes = doc.as_bytes();
    let run_rust = || {
        for _ in 0..ABBA_META_OPS {
            assert!(black_box(reference_meta(&tough_root, "snapshot", black_box(bytes))).is_some());
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_META_OPS {
            assert!(black_box(port_meta(&port_root, "snapshot", black_box(bytes))).is_some());
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs snapshot_meta {}", pairs.join(" "));
}

fn reference_targets(
    tough_root: &tough::schema::Signed<tough::schema::Root>,
    doc: &[u8],
) -> Option<(vesper_loom_tuf::ParsedTargets, Vec<u8>)> {
    use tough::schema::{PathSet, Role, Signed, Targets};
    let signed: Signed<Targets> = serde_json::from_slice(doc).ok()?;
    tough_root.signed.verify_role(&signed).ok()?;
    let payload = signed.signed.canonical_form().ok()?;

    let mut targets: Vec<vesper_loom_tuf::TargetEntry> = signed
        .signed
        .targets
        .iter()
        .map(|(name, t)| vesper_loom_tuf::TargetEntry {
            name: name.raw().to_owned(),
            length: t.length,
            sha256: t.hashes.sha256.to_vec(),
        })
        .collect();
    targets.sort_by(|a, b| a.name.cmp(&b.name));

    let delegations = signed.signed.delegations.as_ref().map(|d| {
        let mut dkeys: Vec<vesper_loom_tuf::DecodedKey> = d
            .keys
            .iter()
            .filter_map(|(id, k)| {
                let id_arr: [u8; KEYID_LEN] = id.as_ref().try_into().ok()?;
                let raw = serde_json::to_vec(k).ok()?;
                let decoded = vesper_loom_tuf::decode_key(&raw)?;
                Some(vesper_loom_tuf::DecodedKey {
                    id: id_arr,
                    kind: decoded.kind,
                    public: decoded.public,
                })
            })
            .collect();
        dkeys.sort_by_key(|a| a.id);
        let roles = d
            .roles
            .iter()
            .map(|r| {
                let keyids = r
                    .keyids
                    .iter()
                    .filter_map(|k| k.as_ref().try_into().ok())
                    .collect();
                let to_strings = |v: &serde_json::Value| -> Vec<String> {
                    v.as_array()
                        .map(|a| {
                            a.iter()
                                .filter_map(|x| x.as_str().map(str::to_owned))
                                .collect()
                        })
                        .unwrap_or_default()
                };
                let paths = match &r.paths {
                    PathSet::Paths(p) if !p.is_empty() => vesper_loom_tuf::DelegatedPathSet::Paths(
                        to_strings(&serde_json::to_value(p).unwrap()),
                    ),
                    PathSet::PathHashPrefixes(p) if !p.is_empty() => {
                        vesper_loom_tuf::DelegatedPathSet::PathHashPrefixes(to_strings(
                            &serde_json::to_value(p).unwrap(),
                        ))
                    }
                    _ => vesper_loom_tuf::DelegatedPathSet::None,
                };
                vesper_loom_tuf::ParsedDelegatedRole {
                    name: r.name.clone(),
                    threshold: r.threshold.get(),
                    terminating: r.terminating,
                    keyids,
                    paths,
                }
            })
            .collect();
        vesper_loom_tuf::ParsedDelegations { keys: dkeys, roles }
    });

    let parsed = vesper_loom_tuf::ParsedTargets {
        version: signed.signed.version.get(),
        expires: signed.signed.expires,
        payload: payload.clone(),
        targets,
        delegations,
    };
    Some((parsed, payload))
}

fn port_targets(
    port_root: &vesper_loom_tuf::ParsedRoot,
    doc: &[u8],
) -> Option<(vesper_loom_tuf::ParsedTargets, Vec<u8>)> {
    let mut parsed = vesper_loom_tuf::verify_targets(port_root, doc).ok()?;
    let payload = parsed.payload.clone();
    parsed.targets.sort_by(|a, b| a.name.cmp(&b.name));
    if let Some(d) = &mut parsed.delegations {
        d.keys.sort_by_key(|a| a.id);
    }
    Some((parsed, payload))
}

/// Run on an unpacked Tough fixtures directory, or a collection of TUF
/// repositories. A missing corpus or an empty comparison must fail.
#[test]
#[ignore = "requires TUF_FIXTURES pointed at a local repository corpus"]
fn signed_repository_corpus_matches_tough() {
    use std::{env, fs, path::PathBuf};
    use tough::schema::{Root, Signed};
    use vesper_loom_tuf::{parse_root_document, parse_signatures, verify_trusted_root};

    #[derive(Debug, PartialEq, Eq)]
    enum Rejection {
        Encoding,
        Signature,
    }
    const ROOT: &str = "root.json";
    const ROOT_SUFFIX: &str = ".root.json";
    const TIMESTAMP: &str = "timestamp.json";
    const SNAPSHOT: &str = "snapshot.json";
    const TARGETS: &str = "targets.json";
    let mut dirs = vec![PathBuf::from(
        env::var_os("TUF_FIXTURES").expect("set TUF_FIXTURES"),
    )];
    let mut accepted = 0;
    let mut rejected = 0;
    let mut roles = 0;
    while let Some(dir) = dirs.pop() {
        let mut docs = BTreeMap::new();
        for item in fs::read_dir(&dir).unwrap() {
            let entry = item.unwrap();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                dirs.push(entry.path());
            } else if kind.is_file() {
                let name = entry.file_name().into_string().unwrap();
                if name.ends_with(".json") {
                    docs.insert(name, fs::read(entry.path()).unwrap());
                }
            }
        }
        for (name, raw) in &docs {
            if name != ROOT && !name.ends_with(ROOT_SUFFIX) {
                continue;
            }
            let reference = serde_json::from_slice::<Signed<Root>>(raw)
                .map_err(|_| Rejection::Encoding)
                .and_then(|root| {
                    root.signed
                        .verify_role(&root)
                        .map_err(|_| Rejection::Signature)?;
                    Ok(root)
                });
            let port = parse_root_document(raw)
                .and_then(|_| parse_signatures(raw))
                .map_err(|_| Rejection::Encoding)
                .and_then(|_| verify_trusted_root(raw).map_err(|_| Rejection::Signature));
            assert_eq!(
                reference.as_ref().err(),
                port.as_ref().err(),
                "{dir:?}/{name}"
            );
            let (Ok(reference), Ok(port)) = (reference, port) else {
                rejected += 1;
                continue;
            };
            accepted += 1;
            for (role, bytes) in &docs {
                let base = role
                    .split_once('.')
                    .filter(|(prefix, _)| prefix.parse::<u64>().is_ok())
                    .map_or(role.as_str(), |(_, base)| base);
                match base {
                    TIMESTAMP | SNAPSHOT => {
                        let kind = if base == TIMESTAMP {
                            "timestamp"
                        } else {
                            "snapshot"
                        };
                        assert_eq!(
                            reference_meta(&reference, kind, bytes),
                            port_meta(&port, kind, bytes),
                            "{dir:?}/{role}"
                        );
                    }
                    TARGETS => assert_eq!(
                        reference_targets(&reference, bytes),
                        port_targets(&port, bytes),
                        "{dir:?}/{role}"
                    ),
                    _ => continue,
                }
                roles += 1;
            }
        }
    }
    assert!(
        accepted > 0 && rejected > 0 && roles > 0,
        "incomplete fixture corpus"
    );
    println!(
        "signed repository roots accepted={accepted} rejected={rejected} roles={roles} diffs=0"
    );
}

#[test]
fn targets_matches_tough() {
    use tough::schema::{Root, Signed, Targets};
    let pool = sign_keys();
    let root_text = format!(
        "{{\"signed\":{},\"signatures\":[]}}",
        signed_root_text(1, &[0, 1], &[0], 1, &pool)
    );
    let tough_root: Signed<Root> = serde_json::from_str(&root_text).unwrap();
    let port_root = vesper_loom_tuf::parse_root_document(root_text.as_bytes()).unwrap();

    let mut rng = 0x51a7_9921_u64;
    let mut next = || -> u64 {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1);
        rng >> 32
    };

    const TARGETS_CASES: usize = 600;
    let mut accepted = 0usize;
    let mut diffs = 0usize;

    for case in 0..TARGETS_CASES {
        let ver = (next() % 50) + 1;
        let tcount = (next() % 5) as usize;
        let mut tentries = Vec::new();
        for ti in 0..tcount {
            let len = next() % 100_000;
            let sha = format!("{:064x}", next());
            tentries.push(format!(
                "\"pkg/item-{ti}.tar.zst\":{{\"length\":{len},\"hashes\":{{\"sha256\":\"{sha}\"}}}}"
            ));
        }
        let with_deleg = (next() % 2) == 0;
        let deleg_part = if with_deleg {
            let k = &pool[(next() % pool.len() as u64) as usize];
            let term = if (next() % 2) == 0 { "true" } else { "false" };
            let path_part = match next() % 2 {
                0 => ",\"paths\":[\"pkg/*\",\"lib/*.ves\"]".to_string(),
                _ => ",\"path_hash_prefixes\":[\"00\",\"ff\"]".to_string(),
            };
            format!(
                ",\"delegations\":{{\"keys\":{{\"{}\":{}}},\"roles\":[{{\"name\":\"packages\",\"keyids\":[\"{}\"],\"threshold\":1,\"terminating\":{}{}}}]}}",
                k.id, k.doc, k.id, term, path_part
            )
        } else {
            String::new()
        };
        let signed = format!(
            "{{\"_type\":\"targets\",\"spec_version\":\"1.0.0\",\"version\":{ver},\"expires\":\"{NORMALIZED_EXPIRES}\",\"targets\":{{{}}}{}}}",
            tentries.join(","),
            deleg_part
        );
        let probe: Signed<Targets> =
            serde_json::from_str(&format!("{{\"signed\":{signed},\"signatures\":[]}}")).unwrap();
        use tough::schema::Role as _;
        let sig = (pool[0].sign)(&probe.signed.canonical_form().unwrap());
        let bad_sig = (next() % 10) == 0;
        let doc = if bad_sig {
            format!(
                "{{\"signed\":{signed},\"signatures\":[{{\"keyid\":\"{}\",\"sig\":\"{}\"}}]}}",
                pool[0].id,
                "00".repeat(64)
            )
        } else {
            format!(
                "{{\"signed\":{signed},\"signatures\":[{{\"keyid\":\"{}\",\"sig\":\"{}\"}}]}}",
                pool[0].id,
                hex::encode(sig)
            )
        };
        let expected = reference_targets(&tough_root, doc.as_bytes());
        let got = port_targets(&port_root, doc.as_bytes());
        if expected != got {
            diffs += 1;
            if diffs <= 5 {
                eprintln!("targets case {case} diff:\n  tough: {expected:?}\n  port:  {got:?}");
            }
        } else if expected.is_some() {
            accepted += 1;
        }
    }
    println!("targets cases {TARGETS_CASES} accepted {accepted} diffs {diffs}");
    assert_eq!(diffs, 0);
    assert!(accepted > TARGETS_CASES / 2, "too few accepted: {accepted}");
}

const ABBA_TARGETS_OPS: usize = 8;
const ABBA_TARGETS_ENTRIES: usize = 32;

#[test]
#[ignore = "ABBA flip-gate benchmark; run through aspect ci flip-gate"]
fn abba_targets() {
    use tough::schema::{Role, Root, Signed, Targets};
    let pool = sign_keys();
    let root_text = format!(
        "{{\"signed\":{},\"signatures\":[]}}",
        signed_root_text(1, &[0, 1], &[0], 1, &pool)
    );
    let tough_root: Signed<Root> = serde_json::from_str(&root_text).unwrap();
    let port_root = vesper_loom_tuf::parse_root_document(root_text.as_bytes()).unwrap();
    let entries: Vec<String> = (0..ABBA_TARGETS_ENTRIES)
        .map(|i| {
            format!(
                "\"pkg/item-{i}.tar.zst\":{{\"length\":{},\"hashes\":{{\"sha256\":\"{}\"}}}}",
                4096 + i * 17,
                "ab".repeat(32)
            )
        })
        .collect();
    let signed = format!(
        "{{\"_type\":\"targets\",\"spec_version\":\"1.0.0\",\"version\":9,\"expires\":\"{NORMALIZED_EXPIRES}\",\"targets\":{{{}}},\"delegations\":{{\"keys\":{{\"{}\":{}}},\"roles\":[{{\"name\":\"packages\",\"keyids\":[\"{}\"],\"threshold\":1,\"terminating\":true,\"paths\":[\"pkg/*\"]}}]}}}}",
        entries.join(","),
        pool[1].id,
        pool[1].doc,
        pool[1].id
    );
    let probe: Signed<Targets> =
        serde_json::from_str(&format!("{{\"signed\":{signed},\"signatures\":[]}}")).unwrap();
    let sig = (pool[0].sign)(&probe.signed.canonical_form().unwrap());
    let doc = format!(
        "{{\"signed\":{signed},\"signatures\":[{{\"keyid\":\"{}\",\"sig\":\"{}\"}}]}}",
        pool[0].id,
        hex::encode(sig)
    );
    let bytes = doc.as_bytes();
    let run_rust = || {
        for _ in 0..ABBA_TARGETS_OPS {
            assert!(black_box(reference_targets(&tough_root, black_box(bytes))).is_some());
        }
    };
    let run_vesper = || {
        for _ in 0..ABBA_TARGETS_OPS {
            assert!(black_box(port_targets(&port_root, black_box(bytes))).is_some());
        }
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        run_rust();
        run_vesper();
        run_vesper();
        run_rust();
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let t0 = Instant::now();
        run_rust();
        let a1 = t0.elapsed().as_nanos().max(1);
        let t1 = Instant::now();
        run_vesper();
        let b1 = t1.elapsed().as_nanos().max(1);
        let t2 = Instant::now();
        run_vesper();
        let b2 = t2.elapsed().as_nanos().max(1);
        let t3 = Instant::now();
        run_rust();
        let a2 = t3.elapsed().as_nanos().max(1);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs targets_parse {}", pairs.join(" "));
}
