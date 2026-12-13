//! Self-hosting SH5 lane 16 (#1339): `@vesper/lsp` (packages/vesper-lsp)
//! against crates/vesper-lsp, and `@vesper/memo` (packages/vesper-memo)
//! against the salsa database of src/database.rs.
//!
//! - `frames_match_rust`: `read_frame` over every recorded session's client
//!   and server streams, the framing cases of crates/vesper-lsp's tests and
//!   every truncation and limit edge of them.
//!
//! - `envelopes_match_rust`: `parse_envelope` on every body of every
//!   recorded session (both directions) and the envelope cases of
//!   crates/vesper-lsp's tests, under their limits.
//! - `responses_match_byte_for_byte`: every envelope the server wrote,
//!   encoded by `@vesper/lsp`, is the server's frame byte for byte; the
//!   encoder cases of crates/vesper-lsp's tests give the same frame or error.
//!
//! - `documents_match_rust`: `DocumentStore` against
//!   `@vesper/lsp-documents` (packages/vesper-lsp/documents) on every
//!   didOpen/didChange/didClose of the recorded sessions and the cases of
//!   crates/vesper-lsp/tests/documents.rs: every result, count, total,
//!   revision, version and text after every op.
//!
//! - `memo_invalidation_matches_salsa`: the salsa events (executions and
//!   validated memos, in order) of src/database.rs's queries on every
//!   recorded session's edits and on `memo_scripts`, against `memo_replay`.
//!
//! - `stdio_loop_matches_server`: `lsp_serve`, the transport half of the
//!   stdio loop (src/lsp.rs `dispatch`), against the same decisions made
//!   with crates/vesper-lsp's functions on every session and framing case;
//!   each refusal it writes is a frame the live server wrote.
//!
//! - `commands_match_rust`: the session's parameter checks
//!   (`validate_input`, `cancel_params`, the `vesper.proofAudit` arguments)
//!   against `lsp_commands`, row for row (#1828 part 10b).
//!
//! The recorded sessions are the stdio sessions of crates/vesper-cli-tests/tests/lsp_cli.rs, run
//! through the actual `vesper lsp` server (`sessions`).

#[path = "common/check_harness.rs"]
mod check_harness;
mod std_io_support;

use check_harness::*;
use serde_json::{Value, json};
use std::sync::OnceLock;
use vesper_lsp::{
    ContentChange, DocumentStore, Envelope, Id, Position, ProtocolErrorKind, ProtocolLimits, Range,
    ResponsePayload, StoreError, StoreLimits,
};

fn documents() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-lsp/documents"))
}

fn memo() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-memo"))
}

fn lsp() -> &'static Package {
    static PACKAGE: OnceLock<Package> = OnceLock::new();
    PACKAGE.get_or_init(|| Package::load("packages/vesper-lsp"))
}

fn optimize() -> bool {
    std::env::var_os("LSP_CORE_NO_OPT").is_none()
}

fn push_word(out: &mut Vec<u8>, w: u64) {
    out.extend_from_slice(&w.to_le_bytes());
}

/// `ProtocolLimits` as the thirteen words of `read_limits` (limits.ves).
fn limit_words(out: &mut Vec<u8>, l: ProtocolLimits) {
    for w in [
        l.max_body_bytes,
        l.max_reply_bytes,
        l.max_header_bytes,
        l.max_header_line_bytes,
        l.max_headers,
        l.max_json_depth,
        l.max_json_nodes,
        l.max_json_string_bytes,
        l.max_json_total_string_bytes,
        l.max_json_index_bytes,
        l.max_json_work,
        l.max_id_bytes,
        l.max_method_bytes,
    ] {
        push_word(out, w as u64);
    }
}

fn kind_index(k: ProtocolErrorKind) -> u64 {
    k as u64
}

// ------------------------------------------------------------------ frames

/// Rust's frames of `stream`, in the words of `lsp_frames` (lib.ves).
fn rust_frames(stream: &[u8], l: ProtocolLimits) -> Vec<u64> {
    let mut cursor = std::io::Cursor::new(stream);
    let mut out = vec![];
    loop {
        let before = cursor.position();
        match vesper_lsp::read_frame(&mut cursor, l) {
            Ok(Some(body)) => {
                let end = cursor.position();
                out.extend([0, end - body.len() as u64, body.len() as u64]);
                let _ = before;
            }
            Ok(None) => {
                out.extend([1, 0, 0]);
                return out;
            }
            Err(e) => {
                out.extend([2, kind_index(e.kind), cursor.position()]);
                return out;
            }
        }
    }
}

fn vesper_frames(stream: &[u8], l: ProtocolLimits) -> Vec<u64> {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    let entry = ENTRY.get_or_init(|| lsp().entry("lsp_frames", optimize()));
    let mut input = vec![];
    limit_words(&mut input, l);
    input.extend_from_slice(stream);
    entry.words(&input)
}

fn frame(body: &[u8]) -> Vec<u8> {
    let mut v = format!("Content-Length: {}\r\n\r\n", body.len()).into_bytes();
    v.extend(body);
    v
}

/// The framing cases of crates/vesper-lsp/tests/transport.rs and
/// crates/vesper-cli-tests/tests/lsp_cli.rs, with their limits.
fn frame_cases() -> Vec<(Vec<u8>, ProtocolLimits)> {
    let d = ProtocolLimits::default();
    let mut cases: Vec<(Vec<u8>, ProtocolLimits)> = vec![];
    let bodies = [
        br#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#.as_slice(),
        br#"{"jsonrpc":"2.0","method":"exit"}"#,
        br#"{"jsonrpc":"2.0","id":1,"result":null}"#,
    ];
    let stream: Vec<u8> = bodies.iter().flat_map(|b| frame(b)).collect();
    cases.push((stream, d));
    let one = frame(bodies[0]);
    for end in 0..one.len() {
        cases.push((one[..end].to_vec(), d));
    }
    for header in [
        "Content-Length: 0\r\ncontent-length: 0\r\n\r\n",
        "Content-Length: 0\r\nContent-Length: 1\r\n\r\n",
        "Content-Length: -1\r\n\r\n",
        "Content-Length: +1\r\n\r\n",
        "Content-Length: 99999999999999999999999999999999\r\n\r\n",
        "Content-Length: 0\n\n",
        " Content-Length: 0\r\n\r\n",
        "X: y\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/vscode-jsonrpc; charset=latin1\r\n\r\n",
        "Content-Length: 0\r\nContent-Encoding: gzip\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json; charset=\"utf-8\r\n\r\n",
        "cOnTeNt-LeNgTh: 0\r\nContent-Type: application/vscode-jsonrpc; charset=utf-8\r\n\r\n",
        "cOnTeNt-LeNgTh: 0\r\nContent-Type: application/vscode-jsonrpc; charset=UTF8\r\n\r\n",
        "cOnTeNt-LeNgTh: 0\r\nContent-Type: application/vscode-jsonrpc; charset=\"utf-8\"\r\n\r\n",
        // Edges of the content type and the header grammar.
        "Content-Length: 0\r\nContent-Type: application/json\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: text/plain\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json; charset=utf-8; charset=utf-8\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json; foo=bar\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json; charset\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json; charset=\"\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json;\r\n\r\n",
        "Content-Length: 0\r\nContent-Type: application/json\r\nContent-Type: application/json\r\n\r\n",
        "Content-Length: 0\r\nContent-Encoding: IDENTITY\r\n\r\n",
        "Content-Length:\t 3 \t\r\n\r\nabc",
        "Content-Length: \r\n\r\n",
        "Content-Length 3\r\n\r\nabc",
        ": 3\r\n\r\n",
        "Content_Length: 3\r\n\r\nabc",
        "Content-Length: 3\r\nX-\u{7f}: y\r\n\r\nabc",
        "Content-Length: 3\r\n\r\nab",
        "Content-Length: 3\r\r\n\r\nabc",
        "Content-Length: 3\r\n\r",
        "\r\n",
        "Content-Length: 0\r\n\r\nContent-Length: 1\r\n\r\nx",
    ] {
        cases.push((header.as_bytes().to_vec(), d));
    }
    cases.push((
        b"Content-Length: 1\r\nContent-Length: 1\r\n\r\nx".to_vec(),
        d,
    ));
    cases.push((b"Content-Length: 9\r\n\r\n{}".to_vec(), d));
    cases.push((vec![b'x'; 8193], d));
    cases.push((
        vec![b'a'; 1_000_000],
        ProtocolLimits {
            max_header_line_bytes: 16,
            ..d
        },
    ));
    cases.push((
        b"X: y\r\nX: y\r\nX: y\r\n\r\n".to_vec(),
        ProtocolLimits {
            max_header_bytes: 10,
            ..d
        },
    ));
    cases.push((
        b"X: y\r\nX: y\r\n\r\n".to_vec(),
        ProtocolLimits {
            max_headers: 1,
            ..d
        },
    ));
    let body = br#"{"jsonrpc":"2.0","method":"x"}"#;
    let f = frame(body);
    let header = f.len() - body.len();
    let tight = ProtocolLimits {
        max_header_bytes: header,
        max_header_line_bytes: header - 2,
        max_headers: 1,
        max_body_bytes: body.len(),
        ..d
    };
    cases.push((f.clone(), tight));
    cases.push((
        f.clone(),
        ProtocolLimits {
            max_body_bytes: body.len() - 1,
            ..tight
        },
    ));
    for (dh, dl) in [(0, 1), (1, 0), (1, 1), (0, 0)] {
        cases.push((
            f.clone(),
            ProtocolLimits {
                max_header_bytes: header - dh,
                max_header_line_bytes: header - 2 - dl,
                ..tight
            },
        ));
    }
    cases.push((
        f.clone(),
        ProtocolLimits {
            max_json_depth: ProtocolLimits::HARD.max_json_depth + 1,
            ..d
        },
    ));
    cases
}

#[test]
fn frames_match_rust() {
    let mut cases = frame_cases();
    for s in sessions() {
        cases.push((s.input.clone(), ProtocolLimits::default()));
        cases.push((s.output.clone(), ProtocolLimits::default()));
    }
    let mut differ = vec![];
    for (i, (stream, l)) in cases.iter().enumerate() {
        let r = rust_frames(stream, *l);
        let v = vesper_frames(stream, *l);
        if r != v {
            differ.push(format!(
                "case {i} {:?}: rust {r:?} vesper {v:?}",
                String::from_utf8_lossy(&stream[..stream.len().min(80)])
            ));
        }
    }
    eprintln!("frames: {} cases, {} differ", cases.len(), differ.len());
    assert!(differ.is_empty(), "{differ:#?}");
}

// --------------------------------------------------------------- envelopes

/// Reads `lsp_envelope`'s packed text: a length word, then the bytes.
fn take_text(words: &[u64], at: &mut usize) -> Vec<u8> {
    let len = words[*at] as usize;
    *at += 1;
    let mut bytes = vec![];
    for _ in 0..len.div_ceil(8) {
        bytes.extend_from_slice(&words[*at].to_le_bytes());
        *at += 1;
    }
    bytes.truncate(len);
    bytes
}

fn vesper_envelope(body: &[u8], l: ProtocolLimits) -> Vec<u64> {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    let entry = ENTRY.get_or_init(|| lsp().entry("lsp_envelope", optimize()));
    let mut input = vec![];
    limit_words(&mut input, l);
    input.extend_from_slice(body);
    entry.words(&input)
}

/// Compares `parse_envelope` with `lsp_envelope`; `None` when they agree.
fn envelope_difference(body: &[u8], l: ProtocolLimits) -> Option<String> {
    let v = vesper_envelope(body, l);
    let r = vesper_lsp::parse_envelope(body, l);
    let env = match r {
        Err(e) => {
            return (v != [1, kind_index(e.kind)])
                .then(|| format!("rust {:?}, vesper {v:?}", e.kind));
        }
        Ok(env) => env,
    };
    if v[0] != 0 {
        return Some(format!("rust {env:?}, vesper error {v:?}"));
    }
    let span = |at: usize| -> Option<Value> {
        (v[at] == 1)
            .then(|| serde_json::from_slice(&body[v[at + 1] as usize..v[at + 2] as usize]).unwrap())
    };
    let mut at = 14;
    let id_text = take_text(&v, &mut at);
    let method = take_text(&v, &mut at);
    let message = take_text(&v, &mut at);
    let id_of = |id: Option<&Id>| -> (u64, u64, Vec<u8>) {
        match id {
            None => (0, 0, vec![]),
            Some(Id::Integer(n)) => (1, *n as i64 as u64, vec![]),
            Some(Id::String(s)) => (2, 0, s.as_bytes().to_vec()),
        }
    };
    let got_id = (v[2], v[3], id_text);
    let same = match &env {
        Envelope::Request {
            id,
            method: m,
            params,
        } => v[1] == 0 && got_id == id_of(Some(id)) && method == m.as_bytes() && span(4) == *params,
        Envelope::Notification { method: m, params } => {
            v[1] == 1 && got_id == id_of(None) && method == m.as_bytes() && span(4) == *params
        }
        Envelope::Response { id, payload } => {
            v[1] == 2
                && got_id == id_of(id.as_ref())
                && match payload {
                    ResponsePayload::Result(value) => span(7).as_ref() == Some(value),
                    ResponsePayload::Error {
                        code,
                        message: m,
                        data,
                    } => {
                        v[7] == 0
                            && v[10] == *code as i64 as u64
                            && message == m.as_bytes()
                            && span(11) == *data
                    }
                }
        }
    };
    (!same).then(|| format!("rust {env:?}, vesper {v:?}"))
}

/// The envelope cases of crates/vesper-lsp/tests/transport.rs, and edges
/// of the same rules.
fn envelope_cases() -> Vec<(Vec<u8>, ProtocolLimits)> {
    let d = ProtocolLimits::default();
    let mut cases: Vec<(Vec<u8>, ProtocolLimits)> = vec![];
    for body in [
        r#"{"jsonrpc":"2.0","method":"x","method":"y"}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":{"x":1,"\u0078":2}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":[{"a":0,"a":1}]}"#,
        r#"[]"#,
        r#"{"jsonrpc":"1.0","method":"x"}"#,
        r#"{"jsonrpc":"2.0","method":"x","id":null}"#,
        r#"{"jsonrpc":"2.0","method":"x","id":1.0}"#,
        r#"{"jsonrpc":"2.0","method":"x","id":1e0}"#,
        r#"{"jsonrpc":"2.0","method":"x","id":2147483648}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":null}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":4}"#,
        r#"{"jsonrpc":"2.0","method":"x","result":1}"#,
        r#"{"jsonrpc":"2.0","id":1,"result":0,"error":{}}"#,
        r#"{"jsonrpc":"2.0","result":0}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":1.1,"message":"bad"}}"#,
        r#"{"jsonrpc":"2.0","method":"x","extension":0}"#,
        r#"{"jsonrpc":"2.0","id":null,"result":null}"#,
        r#"{"jsonrpc":"2.0","id":-2147483648,"error":{"code":-32600,"message":"bad","data":null}}"#,
        r#"{"jsonrpc":"2.0","id":"abc","method":"x","params":[]}"#,
        r#"{"jsonrpc":"2.0","\u006dethod":"x"}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":{"ignored":[1,]}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":["\uD800"]}"#,
        r#"{"jsonrpc":"2.0","method":"x","id":true}"#,
        r#"{"jsonrpc":"2.0","method":"\u00e9"}"#,
        "",
        "{bad JSON",
        r#"{"jsonrpc":"2.0","id":77,"method":"shutdown","\u006dethod":"initialize"}"#,
        // Edges: ids, codes, numbers serde_json refuses, escapes.
        r#"{"jsonrpc":"2.0","method":"x","id":-0}"#,
        r#"{"jsonrpc":"2.0","id":-0,"result":1}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":-0,"message":"m"}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":2147483647,"message":"m","data":{"k":[1,2.5,"s"]}}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":1,"message":2}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":1}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"message":"m"}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":1,"message":"m","x":0}}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":[]}"#,
        r#"{"jsonrpc":"2.0","id":1,"error":{"code":"1","message":"m"}}"#,
        r#"{"jsonrpc":"2.0","id":-2147483649,"result":1}"#,
        r#"{"jsonrpc":"2.0","id":[],"result":1}"#,
        r#"{"jsonrpc":"2.0","method":"","id":1}"#,
        r#"{"jsonrpc":"2.0","method":7}"#,
        r#"{"jsonrpc":2.0,"method":"x"}"#,
        r#"{"method":"x"}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":{"big":1e400}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":{"big":-1.7976931348623159e308}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":{"max":1.7976931348623157e308,"tiny":1e-400}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":[123456789012345678901234567890,-9223372036854775809]}"#,
        r#"{"jsonrpc":"2.0","id":"\ud83d\ude00\n\"\\","method":"a\/b","params":{"\u00e9":"\u2603"}}"#,
        r#"{"jsonrpc":"2.0","method":"x","params":[] , "id" : 5 }"#,
        r#"  {"jsonrpc":"2.0","method":"x"}  "#,
        r#"{"jsonrpc":"2.0","method":"x"} x"#,
    ] {
        cases.push((body.as_bytes().to_vec(), d));
    }
    let mut bad = br#"{"jsonrpc":"2.0","method":"x","params":["X"]}"#.to_vec();
    let i = bad.iter().position(|b| *b == b'X').unwrap();
    bad[i] = 0xff;
    cases.push((bad, d));
    let b = br#"{"jsonrpc":"2.0","method":"x","params":{"a":[0,1]}}"#.to_vec();
    for l in [
        ProtocolLimits {
            max_json_nodes: 5,
            ..d
        },
        ProtocolLimits {
            max_json_depth: 1,
            ..d
        },
        ProtocolLimits {
            max_json_string_bytes: 2,
            ..d
        },
        ProtocolLimits {
            max_json_total_string_bytes: 4,
            ..d
        },
        ProtocolLimits {
            max_json_index_bytes: 1,
            ..d
        },
        ProtocolLimits {
            max_json_work: 1,
            ..d
        },
        ProtocolLimits {
            max_json_work: 100,
            ..d
        },
        ProtocolLimits {
            max_method_bytes: 0,
            ..d
        },
        ProtocolLimits {
            max_body_bytes: 10,
            ..d
        },
        ProtocolLimits {
            max_body_bytes: usize::MAX,
            ..d
        },
    ] {
        cases.push((b.clone(), l));
    }
    cases.push((
        br#"{"jsonrpc":"2.0","method":"x","id":"xx"}"#.to_vec(),
        ProtocolLimits {
            max_id_bytes: 1,
            ..d
        },
    ));
    let mut storm = String::from("{\"jsonrpc\":\"2.0\",\"method\":\"x\",\"params\":[");
    storm.push_str(&vec!["0"; 1000].join(","));
    storm.push_str("]}");
    cases.push((
        storm.clone().into_bytes(),
        ProtocolLimits {
            max_json_nodes: 64,
            ..d
        },
    ));
    cases.push((storm.into_bytes(), d));
    for m in [1, 2] {
        cases.push((
            br#"{"jsonrpc":"2.0","method":"\u00e9"}"#.to_vec(),
            ProtocolLimits {
                max_method_bytes: m,
                ..d
            },
        ));
    }
    for n in number_texts() {
        let body = format!(r#"{{"jsonrpc":"2.0","method":"x","params":[{n}]}}"#);
        cases.push((body.into_bytes(), d));
    }
    cases
}

/// A deterministic xorshift for generated cases.
fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

/// Numbers around serde_json's "number out of range": its reader is not
/// correctly rounded (1.7976931348623158e308 is refused), long integers and
/// fractions overflow its u64 significand, and exponents overflow i32.
fn number_texts() -> Vec<String> {
    let max = "179769313486231570814527423731704356798070567525844996598917476803157260780028538760589558632766878171540458953514382464234321326889464182768467546703537516986049910576551282076245490090389328944075868508455133942304583236903222948165808559332123348274797826204144723168738177180919299881250404026184124858368";
    let mut texts: Vec<String> = [
        "1.7976931348623157e308",
        "1.7976931348623158e308",
        "1.79769313486231580799e308",
        "1.797693134862315807e308",
        "17976931348623157e292",
        "17976931348623158e292",
        "1e308",
        "1e309",
        "10e308",
        "0.1e310",
        "-1e309",
        "1e-400",
        "-1e-400",
        "1e2147483647",
        "1e2147483648",
        "0e2147483648",
        "0.0e99999999999",
        "1e-2147483648",
        "1e-99999999999",
        "123456789012345678901234567890e280",
        "18446744073709551615e289",
        "18446744073709551616e289",
        "184467440737095516150e288",
        "1.0000000000000000000000000000001e308",
        "0.00000000000000000000000000000000000000001e349",
        "4.9e-324",
        "2.2250738585072014e-308",
    ]
    .iter()
    .map(|t| t.to_string())
    .collect();
    texts.push(max.into());
    texts.push(format!("{max}0"));
    texts.push(format!("{max}.99999"));
    texts.push(format!("1{}", "0".repeat(308)));
    texts.push(format!("1{}", "0".repeat(309)));
    texts.push(format!("0.{}1e330", "0".repeat(20)));
    let mut state = 0x9e3779b97f4a7c15;
    for _ in 0..400 {
        let digits = 1 + xorshift(&mut state) % 25;
        let mut t: String = (0..digits)
            .map(|i| {
                let d = xorshift(&mut state) % 10;
                char::from(b'0' + if i == 0 { 1 + d % 9 } else { d } as u8)
            })
            .collect();
        if xorshift(&mut state).is_multiple_of(2) {
            let at = 1 + xorshift(&mut state) % digits;
            if at < digits {
                t.insert(at as usize, '.');
            }
        }
        let e = 270 + xorshift(&mut state) % 60;
        texts.push(format!("{t}e{e}"));
    }
    texts
}

/// Floats whose shortest digits tie (two candidates equally near), and
/// random doubles: serde_json's writer takes the even candidate.
// The ties are exact doubles whose shortest text is shorter than the
// literal, which is the point.
#[allow(clippy::excessive_precision)]
fn float_cases() -> Vec<f64> {
    let mut v = vec![
        1000000000000000.25,
        123456789012345.625,
        2251799813685248.75,
        562949953421312.125,
        0.5,
        1.5,
        2.5,
        9007199254740993.0,
        1e23,
        5e-324,
    ];
    let mut state = 0x2545f4914f6cdd1d;
    for _ in 0..3000 {
        let bits = xorshift(&mut state);
        let f = f64::from_bits(bits);
        if f.is_finite() {
            v.push(f);
        }
    }
    for k in 0..12 {
        for _ in 0..200 {
            let n = xorshift(&mut state) >> (8 + xorshift(&mut state) % 30);
            v.push(n as f64 / (1u64 << k) as f64);
        }
    }
    v
}

#[test]
fn envelopes_match_rust() {
    let mut cases = envelope_cases();
    for s in sessions() {
        for stream in [&s.input, &s.output] {
            let mut cursor = std::io::Cursor::new(stream);
            while let Ok(Some(body)) =
                vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default())
            {
                cases.push((body, ProtocolLimits::default()));
            }
        }
    }
    let mut differ = vec![];
    for (body, l) in &cases {
        if let Some(d) = envelope_difference(body, *l) {
            differ.push(format!(
                "{:?}: {d}",
                String::from_utf8_lossy(&body[..body.len().min(120)])
            ));
        }
    }
    eprintln!("envelopes: {} bodies, {} differ", cases.len(), differ.len());
    assert!(differ.is_empty(), "{differ:#?}");
}

// ----------------------------------------------------------------- encoding

/// A `serde_json::Value` in encode.ves's prefix words, text in `pool`.
fn flatten(value: &Value, words: &mut Vec<u64>, pool: &mut Vec<u8>) {
    let text = |s: &str, words: &mut Vec<u64>, pool: &mut Vec<u8>| {
        words.extend([5, pool.len() as u64, s.len() as u64]);
        pool.extend_from_slice(s.as_bytes());
    };
    match value {
        Value::Null => words.push(0),
        Value::Bool(b) => words.extend([1, *b as u64]),
        Value::Number(n) => {
            if let Some(u) = n.as_u64() {
                words.extend([2, u]);
            } else if let Some(i) = n.as_i64() {
                words.extend([3, i as u64]);
            } else {
                words.extend([4, n.as_f64().unwrap().to_bits()]);
            }
        }
        Value::String(s) => text(s, words, pool),
        Value::Array(values) => {
            words.extend([6, values.len() as u64]);
            for v in values {
                flatten(v, words, pool);
            }
        }
        Value::Object(map) => {
            words.extend([7, map.len() as u64]);
            for (k, v) in map {
                text(k, words, pool);
                flatten(v, words, pool);
            }
        }
    }
}

fn flatten_envelope(env: &Envelope) -> (Vec<u64>, Vec<u8>) {
    let mut words = vec![];
    let mut pool = vec![];
    let id = |id: Option<&Id>, words: &mut Vec<u64>, pool: &mut Vec<u8>| match id {
        None => words.extend([0, 0, 0, 0]),
        Some(Id::Integer(n)) => words.extend([1, *n as i64 as u64, 0, 0]),
        Some(Id::String(s)) => {
            words.extend([2, 0, pool.len() as u64, s.len() as u64]);
            pool.extend_from_slice(s.as_bytes());
        }
    };
    let text = |s: &str, words: &mut Vec<u64>, pool: &mut Vec<u8>| {
        words.extend([pool.len() as u64, s.len() as u64]);
        pool.extend_from_slice(s.as_bytes());
    };
    let params = |p: &Option<Value>, words: &mut Vec<u64>, pool: &mut Vec<u8>| match p {
        None => words.push(0),
        Some(v) => {
            words.push(1);
            flatten(v, words, pool);
        }
    };
    match env {
        Envelope::Request {
            id: i,
            method,
            params: p,
        } => {
            words.push(0);
            id(Some(i), &mut words, &mut pool);
            text(method, &mut words, &mut pool);
            params(p, &mut words, &mut pool);
        }
        Envelope::Notification { method, params: p } => {
            words.push(1);
            text(method, &mut words, &mut pool);
            params(p, &mut words, &mut pool);
        }
        Envelope::Response { id: i, payload } => {
            words.push(2);
            id(i.as_ref(), &mut words, &mut pool);
            match payload {
                ResponsePayload::Result(v) => {
                    words.push(0);
                    flatten(v, &mut words, &mut pool);
                }
                ResponsePayload::Error {
                    code,
                    message,
                    data,
                } => {
                    words.extend([1, *code as i64 as u64]);
                    text(message, &mut words, &mut pool);
                    params(data, &mut words, &mut pool);
                }
            }
        }
    }
    (words, pool)
}

/// `lsp_encode` of `env`: the frame, or the error's index.
fn encode_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| lsp().entry("lsp_encode", optimize()))
}

/// The input of `lsp_encode`.
fn encode_input(env: &Envelope, l: ProtocolLimits) -> Vec<u8> {
    let (words, pool) = flatten_envelope(env);
    let mut input = vec![];
    limit_words(&mut input, l);
    push_word(&mut input, words.len() as u64);
    for w in &words {
        push_word(&mut input, *w);
    }
    input.extend_from_slice(&pool);
    input
}

fn vesper_encode(env: &Envelope, l: ProtocolLimits) -> Result<Vec<u8>, u64> {
    let out = encode_entry().words(&encode_input(env, l));
    if out[0] == 0 {
        let mut at = 1;
        Ok(take_text(&out, &mut at))
    } else {
        Err(out[1])
    }
}

fn encode_difference(env: &Envelope, l: ProtocolLimits) -> Option<String> {
    let r = vesper_lsp::encode_frame(env, l).map_err(|e| kind_index(e.kind));
    let v = vesper_encode(env, l);
    (r != v).then(|| {
        let show = |x: &Result<Vec<u8>, u64>| match x {
            Ok(b) => String::from_utf8_lossy(b).into_owned(),
            Err(k) => format!("error {k}"),
        };
        format!("{env:?}: rust {} vesper {}", show(&r), show(&v))
    })
}

/// The encoder cases of crates/vesper-lsp's tests and src/lsp.rs's, and
/// values that exercise every writer path.
fn encode_cases() -> Vec<(Envelope, ProtocolLimits)> {
    let d = ProtocolLimits::default();
    let mut cases = vec![];
    let unicode = Envelope::Response {
        id: Some(Id::String("😀".into())),
        payload: ResponsePayload::Result(json!({"é":"☃😀"})),
    };
    cases.push((unicode, d));
    for l in [
        ProtocolLimits {
            max_reply_bytes: 1,
            ..d
        },
        ProtocolLimits {
            max_json_work: 1,
            ..d
        },
        ProtocolLimits {
            max_json_nodes: 1,
            ..d
        },
        ProtocolLimits {
            max_header_bytes: 1,
            ..d
        },
        ProtocolLimits {
            max_id_bytes: 1,
            ..d
        },
        ProtocolLimits {
            max_reply_bytes: 40,
            ..d
        },
        ProtocolLimits {
            max_json_work: 30,
            ..d
        },
        ProtocolLimits {
            max_json_work: 60,
            ..d
        },
        ProtocolLimits {
            max_header_line_bytes: 19,
            ..d
        },
        ProtocolLimits {
            max_headers: 0,
            ..d
        },
        ProtocolLimits {
            max_json_string_bytes: 3,
            ..d
        },
        ProtocolLimits {
            max_json_total_string_bytes: 12,
            ..d
        },
        ProtocolLimits {
            max_json_depth: 0,
            ..d
        },
    ] {
        cases.push((
            Envelope::Response {
                id: Some(Id::String("😀".into())),
                payload: ResponsePayload::Result(json!({"é":"☃😀"})),
            },
            l,
        ));
    }
    cases.push((
        Envelope::Notification {
            method: "x".into(),
            params: Some(json!(null)),
        },
        d,
    ));
    cases.push((
        Envelope::Notification {
            method: "".into(),
            params: None,
        },
        d,
    ));
    cases.push((
        Envelope::Notification {
            method: "exit".into(),
            params: None,
        },
        d,
    ));
    let mut deep = json!(null);
    for _ in 0..100 {
        deep = Value::Array(vec![deep]);
    }
    cases.push((
        Envelope::Response {
            id: None,
            payload: ResponsePayload::Result(deep),
        },
        d,
    ));
    let mut deep = json!(null);
    for _ in 0..63 {
        deep = Value::Array(vec![deep]);
    }
    for depth in [64, 63] {
        cases.push((
            Envelope::Response {
                id: None,
                payload: ResponsePayload::Result(deep.clone()),
            },
            ProtocolLimits {
                max_json_depth: depth,
                ..d
            },
        ));
    }
    let pair = Envelope::Notification {
        method: "x".into(),
        params: Some(json!([0, 1])),
    };
    let l = ProtocolLimits {
        max_json_nodes: 9,
        max_json_depth: 2,
        ..d
    };
    for l in [
        l,
        ProtocolLimits {
            max_json_nodes: 8,
            ..l
        },
        ProtocolLimits {
            max_json_depth: 1,
            ..l
        },
    ] {
        cases.push((
            Envelope::Notification {
                method: "x".into(),
                params: Some(json!([0, 1])),
            },
            l,
        ));
    }
    drop(pair);
    for l in [
        ProtocolLimits {
            max_reply_bytes: 256,
            ..d
        },
        d,
    ] {
        cases.push((
            Envelope::Response {
                id: Some(Id::String("request".into())),
                payload: ResponsePayload::Result(json!("x".repeat(2048))),
            },
            l,
        ));
        cases.push((
            Envelope::Notification {
                method: "window/logMessage".into(),
                params: Some(json!({"message": "x".repeat(2048)})),
            },
            l,
        ));
    }
    let floats = json!([
        0.0,
        -0.0,
        1.0,
        -1.5,
        0.1,
        1e15,
        1e16,
        1.5e16,
        123456.789,
        1e-5,
        1e-7,
        0.000123,
        1.7976931348623157e308,
        5e-324,
        2.2250738585072014e-308,
        9007199254740993.0,
        3.0e-10,
        12345678901234567.0
    ]);
    let strings = json!([
        "",
        "plain",
        "q\"b\\s/",
        "\u{0}\u{1}\u{8}\u{9}\u{a}\u{b}\u{c}\u{d}\u{1f}\u{7f}",
        "é☃😀",
        "a\nb\nc"
    ]);
    let ints = json!([0, 1, -1, u64::MAX, i64::MIN, i64::MAX, 4294967296u64]);
    let objects =
        json!({"": {}, "b": [], "a": [{}, [[]], null, true, false], "\n": {"x": {"y": "z"}}});
    for v in [floats, strings, ints, objects] {
        cases.push((
            Envelope::Request {
                id: Id::Integer(-7),
                method: "m".into(),
                params: Some(v.clone()),
            },
            d,
        ));
        cases.push((
            Envelope::Response {
                id: Some(Id::Integer(i32::MIN)),
                payload: ResponsePayload::Error {
                    code: -32603,
                    message: "m\u{1}".into(),
                    data: Some(v),
                },
            },
            d,
        ));
    }
    cases.push((
        Envelope::Response {
            id: Some(Id::Integer(i32::MAX)),
            payload: ResponsePayload::Error {
                code: 0,
                message: "".into(),
                data: None,
            },
        },
        d,
    ));
    cases.push((
        Envelope::Request {
            id: Id::String("".into()),
            method: "m".into(),
            params: Some(json!(7)),
        },
        d,
    ));
    for chunk in float_cases().chunks(100) {
        cases.push((
            Envelope::Notification {
                method: "floats".into(),
                params: Some(Value::Array(chunk.iter().map(|f| json!(f)).collect())),
            },
            d,
        ));
    }
    cases
}

#[test]
fn responses_match_byte_for_byte() {
    let mut differ = vec![];
    let mut frames = 0;
    for s in sessions() {
        let mut cursor = std::io::Cursor::new(&s.output);
        loop {
            let start = cursor.position() as usize;
            let Ok(Some(body)) = vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default())
            else {
                break;
            };
            let end = cursor.position() as usize;
            let env = vesper_lsp::parse_envelope(&body, ProtocolLimits::default()).unwrap();
            frames += 1;
            match vesper_encode(&env, ProtocolLimits::default()) {
                Ok(bytes) if bytes == s.output[start..end] => {}
                other => differ.push(format!(
                    "{}: server {:?}, vesper {:?}",
                    s.name,
                    String::from_utf8_lossy(&s.output[start..end]),
                    other.map(|b| String::from_utf8_lossy(&b).into_owned())
                )),
            }
        }
    }
    let cases = encode_cases();
    for (env, l) in &cases {
        if let Some(d) = encode_difference(env, *l) {
            differ.push(d);
        }
    }
    eprintln!(
        "responses: {frames} server frames, {} encoder cases, {} differ",
        cases.len(),
        differ.len()
    );
    assert!(frames > 0);
    assert!(differ.is_empty(), "{differ:#?}");
}

// ---------------------------------------------------------------- documents

/// One store operation, as lib.ves of @vesper/lsp-documents reads it.
#[derive(Clone, Debug)]
enum Op {
    Open(String, i32, String),
    Change(String, i32, Vec<(Option<Range>, Option<u32>, String)>),
    Close(String),
    Get(String),
    SetRevision(u64),
}

fn span_code(e: vesper_span::Error) -> u64 {
    use vesper_span::Error::*;
    match e {
        InvalidLimits => 0,
        Budget(r) => 20 + r as u64,
        LineOutOfBounds => 2,
        CharacterOutOfBounds => 3,
        ByteOutOfBounds => 4,
        Utf8Boundary => 5,
        SurrogateInterior => 6,
        LineEndingInterior => 7,
        ReversedRange => 8,
        OverlappingEdits => 9,
        SourceMismatch => 10,
        InvalidDiagnostic => 11,
        Allocation => 12,
    }
}

fn store_code(e: StoreError) -> u64 {
    1 + match e {
        StoreError::InvalidLimits => 0,
        StoreError::InvalidUri => 1,
        StoreError::AlreadyOpen => 2,
        StoreError::NotOpen => 3,
        StoreError::Version => 4,
        StoreError::DocumentLimit => 5,
        StoreError::TotalLimit => 6,
        StoreError::ChangeLimit => 7,
        StoreError::WorkLimit => 8,
        StoreError::RevisionOverflow => 9,
        StoreError::RangeLength => 10,
        StoreError::Allocation => 11,
        StoreError::Index(e) => 100 + span_code(e),
    }
}

fn pack_text_words(out: &mut Vec<u64>, bytes: &[u8]) {
    out.push(bytes.len() as u64);
    for chunk in bytes.chunks(8) {
        let mut w = [0u8; 8];
        w[..chunk.len()].copy_from_slice(chunk);
        out.push(u64::from_le_bytes(w));
    }
}

/// Rust's results in the words of `lsp_documents`.
fn rust_documents(l: StoreLimits, ops: &[Op]) -> Vec<u64> {
    let mut s = match DocumentStore::new(l) {
        Ok(s) => s,
        Err(e) => return vec![store_code(e)],
    };
    let mut out = vec![0];
    let state =
        |out: &mut Vec<u64>, s: &DocumentStore, status: u64, doc: Option<(i32, u64, &str)>| {
            out.extend([status, s.len() as u64, s.total_bytes() as u64, s.revision()]);
            match doc {
                Some((version, revision, text)) => {
                    out.extend([1, version as i64 as u64, revision]);
                    pack_text_words(out, text.as_bytes());
                }
                None => out.push(0),
            }
        };
    for op in ops {
        match op {
            Op::Open(uri, version, text) => match s.open(uri, *version, text) {
                Ok(d) => {
                    let d = (d.version(), d.revision(), d.text().to_owned());
                    state(&mut out, &s, 0, Some((d.0, d.1, &d.2)))
                }
                Err(e) => state(&mut out, &s, store_code(e), None),
            },
            Op::Change(uri, version, changes) => {
                let changes: Vec<ContentChange<'_>> = changes
                    .iter()
                    .map(|(range, range_length, text)| ContentChange {
                        range: *range,
                        range_length: *range_length,
                        text,
                    })
                    .collect();
                match s.change(uri, *version, &changes) {
                    Ok(d) => {
                        let d = (d.version(), d.revision(), d.text().to_owned());
                        state(&mut out, &s, 0, Some((d.0, d.1, &d.2)))
                    }
                    Err(e) => state(&mut out, &s, store_code(e), None),
                }
            }
            Op::Close(uri) => match s.close(uri) {
                Ok(d) => state(&mut out, &s, 0, Some((d.version(), d.revision(), d.text()))),
                Err(e) => state(&mut out, &s, store_code(e), None),
            },
            Op::Get(uri) => {
                let d = s
                    .get(uri)
                    .map(|d| (d.version(), d.revision(), d.text().to_owned()));
                match d {
                    Some(d) => state(&mut out, &s, 0, Some((d.0, d.1, &d.2))),
                    None => state(&mut out, &s, 1000, None),
                }
            }
            Op::SetRevision(_) => unreachable!("only the Vesper store can force its revision"),
        }
    }
    out
}

fn vesper_documents(l: StoreLimits, ops: &[Op]) -> Vec<u64> {
    documents_entry().words(&documents_input(l, ops))
}

fn documents_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| documents().entry("lsp_documents", optimize()))
}

/// The input of `lsp_documents`.
fn documents_input(l: StoreLimits, ops: &[Op]) -> Vec<u8> {
    let mut words: Vec<u64> = vec![];
    let mut pool: Vec<u8> = vec![];
    let mut text = |s: &str, words: &mut Vec<u64>| {
        words.extend([pool.len() as u64, s.len() as u64]);
        pool.extend_from_slice(s.as_bytes());
    };
    for op in ops {
        match op {
            Op::Open(uri, version, t) => {
                words.push(1);
                text(uri, &mut words);
                words.push(*version as i64 as u64);
                text(t, &mut words);
            }
            Op::Change(uri, version, changes) => {
                words.push(2);
                text(uri, &mut words);
                words.extend([*version as i64 as u64, changes.len() as u64]);
                for (range, len, t) in changes {
                    let r = range.unwrap_or(Range {
                        start: Position {
                            line: 0,
                            character: 0,
                        },
                        end: Position {
                            line: 0,
                            character: 0,
                        },
                    });
                    words.extend([
                        range.is_some() as u64,
                        r.start.line as u64,
                        r.start.character as u64,
                        r.end.line as u64,
                        r.end.character as u64,
                        len.is_some() as u64,
                        len.unwrap_or(0) as u64,
                    ]);
                    text(t, &mut words);
                }
            }
            Op::Close(uri) => {
                words.push(3);
                text(uri, &mut words);
            }
            Op::Get(uri) => {
                words.push(4);
                text(uri, &mut words);
            }
            Op::SetRevision(r) => words.extend([5, *r]),
        }
    }
    let mut input = vec![];
    let i = l.index_limits;
    for w in [
        l.max_document_bytes,
        l.max_documents,
        l.max_total_bytes,
        l.max_uri_bytes,
        l.max_changes,
        l.max_work,
        i.max_source_bytes,
        i.max_lines,
        i.max_metadata_bytes,
        i.max_work,
        i.max_edits,
        i.max_output_bytes,
        i.max_diagnostics,
        i.max_labels,
        i.max_fixes,
        i.max_text_bytes,
    ] {
        push_word(&mut input, w as u64);
    }
    push_word(&mut input, words.len() as u64);
    for w in &words {
        push_word(&mut input, *w);
    }
    input.extend_from_slice(&pool);
    input
}

fn pos(line: u32, character: u32) -> Position {
    Position { line, character }
}

fn edit(
    start: Position,
    end: Position,
    length: Option<u32>,
    text: &str,
) -> (Option<Range>, Option<u32>, String) {
    (Some(Range { start, end }), length, text.to_string())
}

fn full(text: &str) -> (Option<Range>, Option<u32>, String) {
    (None, None, text.to_string())
}

/// The scripts of crates/vesper-lsp/tests/documents.rs.
fn document_scripts() -> Vec<(StoreLimits, Vec<Op>)> {
    use Op::*;
    let d = StoreLimits::default();
    let s = |x: &str| x.to_string();
    let mut scripts = vec![];
    scripts.push((
        d,
        vec![
            Open(s("untitled:opaque/path"), -3, s("a😀b\r\ncafé\rZ\n")),
            Change(
                s("untitled:opaque/path"),
                0,
                vec![
                    edit(pos(0, 1), pos(0, 3), Some(2), "☃"),
                    edit(pos(1, 3), pos(1, 4), Some(1), "é"),
                    edit(pos(2, 0), pos(3, 0), Some(2), "end"),
                ],
            ),
            Get(s("untitled:opaque/path")),
            Change(
                s("untitled:opaque/path"),
                1,
                vec![full("😀\r\ny"), edit(pos(0, 2), pos(1, 0), Some(2), "!")],
            ),
            Get(s("untitled:opaque/path")),
        ],
    ));
    let mut ops = vec![Open(s("opaque:x"), 10, s("a😀b\r\nc"))];
    for changes in [
        vec![edit(pos(0, 2), pos(0, 3), None, "")],
        vec![edit(pos(0, 3), pos(0, 1), None, "")],
        vec![edit(pos(9, 0), pos(9, 0), None, "")],
        vec![edit(pos(0, 5), pos(1, 0), None, "")],
        vec![edit(pos(0, 1), pos(0, 3), Some(1), "")],
        vec![(None, Some(0), s("new"))],
        vec![
            full("replacement"),
            edit(pos(99, 0), pos(99, 0), None, "bad"),
        ],
        vec![edit(pos(0, 4), pos(0, 6), None, "")],
        vec![edit(pos(1, 0), pos(1, 2), None, "")],
        vec![edit(pos(0, 6), pos(0, 6), None, "")],
    ] {
        ops.push(Change(s("opaque:x"), 11, changes));
        ops.push(Get(s("opaque:x")));
    }
    scripts.push((d, ops));
    scripts.push((
        d,
        vec![
            Change(s("unknown"), 1, vec![]),
            Close(s("unknown")),
            Open(s("file:///does-not-exist"), i32::MIN, s("x")),
            Open(s("file:///does-not-exist"), 0, s("different")),
            Get(s("file:///does-not-exist")),
            Change(s("file:///does-not-exist"), i32::MIN, vec![full("y")]),
            Change(s("file:///does-not-exist"), i32::MAX, vec![]),
            Change(s("file:///does-not-exist"), i32::MAX, vec![]),
            Close(s("file:///does-not-exist")),
            Close(s("file:///does-not-exist")),
            Open(s("file:///does-not-exist"), 1, s("again")),
        ],
    ));
    let caps = StoreLimits {
        max_document_bytes: 4,
        max_documents: 2,
        max_total_bytes: 6,
        max_uri_bytes: 3,
        ..d
    };
    let mut ops = vec![
        Open(s("one"), 1, s("😀")),
        Open(s("two"), 1, s("ab")),
        Open(s("tri"), 1, s("")),
        Change(s("two"), 2, vec![full("abc")]),
        Change(s("one"), 2, vec![full("abcde")]),
        Change(s("two"), 2, vec![full("abc"), full("")]),
        Get(s("two")),
    ];
    for uri in ["", "long", "a\nb", "a\u{85}", "a\u{7f}", "é"] {
        ops.push(Close(s(uri)));
        ops.push(Get(s(uri)));
    }
    ops.extend([Close(s("one")), Change(s("two"), 2, vec![full("abcd")])]);
    scripts.push((caps, ops));
    scripts.push((
        StoreLimits {
            max_changes: 1,
            ..d
        },
        vec![
            Open(s("x"), 1, s("text")),
            Change(s("x"), 2, vec![full("a"), full("b")]),
            Get(s("x")),
        ],
    ));
    scripts.push((
        StoreLimits {
            max_work: 12,
            max_uri_bytes: 1,
            ..d
        },
        vec![
            Open(s("x"), 1, s("abc")),
            Change(s("x"), 2, vec![full("abc")]),
            Get(s("x")),
        ],
    ));
    let mut l = d;
    l.index_limits.max_lines = 1;
    scripts.push((
        l,
        vec![
            Open(s("x"), 1, s("abc")),
            Change(s("x"), 2, vec![full("\n")]),
            Get(s("x")),
            Open(s("y"), 1, s("\n")),
        ],
    ));
    let mut l = d;
    l.index_limits.max_metadata_bytes = 0;
    scripts.push((l, vec![Open(s("x"), 1, s(""))]));
    let mut l = d;
    l.index_limits.max_metadata_bytes = 31;
    scripts.push((l, vec![Open(s("x"), 1, s("a")), Open(s("y"), 1, s("a\nb"))]));
    let mut l = d;
    l.index_limits.max_work = 3;
    scripts.push((
        l,
        vec![
            Open(s("x"), 1, s("ab")),
            Change(s("x"), 2, vec![edit(pos(0, 1), pos(0, 2), None, "z")]),
        ],
    ));
    for l in [
        StoreLimits {
            max_document_bytes: usize::MAX,
            ..d
        },
        StoreLimits {
            max_documents: 257,
            ..d
        },
        StoreLimits {
            max_changes: usize::MAX,
            ..d
        },
        StoreLimits {
            index_limits: vesper_span::Limits {
                max_source_bytes: 1,
                ..vesper_span::Limits::default()
            },
            ..d
        },
        StoreLimits {
            index_limits: vesper_span::Limits {
                max_lines: usize::MAX,
                ..vesper_span::Limits::default()
            },
            ..d
        },
        StoreLimits::HARD,
    ] {
        scripts.push((l, vec![]));
    }
    scripts.push((
        StoreLimits {
            max_document_bytes: 0,
            max_total_bytes: 0,
            ..d
        },
        vec![
            Open(s("x"), 1, s("")),
            Change(s("x"), 2, vec![full("a")]),
            Change(s("x"), 2, vec![]),
            Get(s("x")),
        ],
    ));
    scripts.push((
        StoreLimits {
            max_documents: 0,
            ..d
        },
        vec![Open(s("x"), 1, s(""))],
    ));
    scripts
}

/// Every didOpen, didChange and didClose of a session's client stream, with
/// a `get` after each, read the way src/lsp/session.rs reads them.
fn session_ops(input: &[u8]) -> Vec<Op> {
    let mut ops = vec![];
    let mut cursor = std::io::Cursor::new(input);
    while let Ok(Some(body)) = vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default()) {
        let Ok(Envelope::Notification {
            method,
            params: Some(p),
        }) = vesper_lsp::parse_envelope(&body, ProtocolLimits::default())
        else {
            continue;
        };
        let uri = p["textDocument"]["uri"]
            .as_str()
            .unwrap_or_default()
            .to_string();
        let version = p["textDocument"]["version"].as_i64().unwrap_or_default() as i32;
        match method.as_str() {
            "textDocument/didOpen" => {
                let text = p["textDocument"]["text"]
                    .as_str()
                    .unwrap_or_default()
                    .to_string();
                ops.push(Op::Open(uri.clone(), version, text));
            }
            "textDocument/didChange" => {
                let changes = p["contentChanges"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|c| {
                        let range = c.get("range").filter(|r| !r.is_null()).map(|r| {
                            let p = |v: &Value| {
                                pos(
                                    v["line"].as_u64().unwrap() as u32,
                                    v["character"].as_u64().unwrap() as u32,
                                )
                            };
                            Range {
                                start: p(&r["start"]),
                                end: p(&r["end"]),
                            }
                        });
                        let len = c
                            .get("rangeLength")
                            .and_then(Value::as_u64)
                            .map(|n| n as u32);
                        (
                            range,
                            len,
                            c["text"].as_str().unwrap_or_default().to_string(),
                        )
                    })
                    .collect();
                ops.push(Op::Change(uri.clone(), version, changes));
            }
            "textDocument/didClose" => ops.push(Op::Close(uri.clone())),
            _ => continue,
        }
        ops.push(Op::Get(uri));
    }
    ops
}

#[test]
fn documents_match_rust() {
    let mut scripts = document_scripts();
    for s in sessions() {
        let ops = session_ops(&s.input);
        if !ops.is_empty() {
            scripts.push((StoreLimits::default(), ops));
        }
    }
    let mut differ = vec![];
    let mut ops = 0;
    for (i, (l, script)) in scripts.iter().enumerate() {
        ops += script.len();
        let r = rust_documents(*l, script);
        let v = vesper_documents(*l, script);
        if r != v {
            differ.push(format!(
                "script {i} {script:?}:\n rust {r:?}\n vesper {v:?}"
            ));
        }
    }
    // The revision overflow of document.rs's unit test, through the
    // Vesper store's forced revision: every mutation is refused whole.
    let v = vesper_documents(
        StoreLimits::default(),
        &[
            Op::Open("opaque:a".into(), 1, "x".into()),
            Op::SetRevision(u64::MAX),
            Op::Close("opaque:a".into()),
            Op::Change("opaque:a".into(), 2, vec![]),
            Op::Open("opaque:b".into(), 1, "".into()),
            Op::Get("opaque:a".into()),
        ],
    );
    let overflow = store_code(StoreError::RevisionOverflow);
    let statuses: Vec<u64> = {
        let mut at = 1;
        let mut s = vec![];
        while at < v.len() {
            s.push(v[at]);
            at += 4;
            if v[at] == 1 {
                at += 3;
                let len = v[at] as usize;
                at += 1 + len.div_ceil(8);
            } else {
                at += 1;
            }
        }
        s
    };
    assert_eq!(statuses, [0, 0, overflow, overflow, overflow, 0], "{v:?}");
    eprintln!(
        "documents: {} scripts, {ops} ops, {} differ",
        scripts.len(),
        differ.len()
    );
    assert!(differ.is_empty(), "{differ:#?}");
}

// ---------------------------------------------------------------- sessions

/// A recorded stdio session: the client's bytes and the server's.
struct Session {
    name: String,
    input: Vec<u8>,
    output: Vec<u8>,
}

fn sessions() -> &'static [Session] {
    static SESSIONS: OnceLock<Vec<Session>> = OnceLock::new();
    SESSIONS.get_or_init(record_sessions)
}

fn request(id: i32, method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","id":id,"method":method,"params":params})
}

fn notice(method: &str, params: Value) -> Value {
    json!({"jsonrpc":"2.0","method":method,"params":params})
}

fn stream(messages: &[Value]) -> Vec<u8> {
    messages
        .iter()
        .flat_map(|m| frame(&serde_json::to_vec(m).unwrap()))
        .collect()
}

/// Runs the actual `vesper lsp` server on `input` and returns its stdout.
fn serve(input: &[u8]) -> Vec<u8> {
    use std::io::{Read, Write};
    use std::process::{Command, Stdio};
    let mut child = Command::new(env!("CARGO_BIN_EXE_vesper"))
        .arg("lsp")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_vec();
    let writer = std::thread::spawn(move || {
        let _ = stdin.write_all(&input);
    });
    let mut out = vec![];
    child.stdout.take().unwrap().read_to_end(&mut out).unwrap();
    writer.join().unwrap();
    child.wait().unwrap();
    out
}

fn initialize() -> Value {
    request(
        1,
        "initialize",
        json!({"capabilities":{"general":{"positionEncodings":["utf-16"]},"workspace":{"workspaceEdit":{"documentChanges":true}},"textDocument":{"documentSymbol":{"hierarchicalDocumentSymbolSupport":true},"codeAction":{"codeActionLiteralSupport":{"codeActionKind":{"valueSet":["quickfix","source.fixAll.vesper"]}}}}}}),
    )
}

fn shutdown() -> [Value; 2] {
    [
        request(900, "shutdown", json!({})),
        notice("exit", json!({})),
    ]
}

fn doc(uri: &str) -> Value {
    json!({"textDocument":{"uri":uri}})
}

fn at(uri: &str, line: u32, character: u32) -> Value {
    json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}})
}

/// The client streams of crates/vesper-cli-tests/tests/lsp_cli.rs, message for message.
fn cli_inputs() -> Vec<(String, Vec<u8>)> {
    let mut inputs = vec![];
    let uri = "untitled:stdio/🦀";
    let source = "// 😀\r\nfn first()->u64{1}\r\nfn main()->u64{first()}\r\n";
    let mut messages = vec![
        initialize(),
        notice("initialized", json!({})),
        notice(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"languageId":"vesper","version":1,"text":source}}),
        ),
        request(2, "textDocument/documentSymbol", doc(uri)),
        request(3, "textDocument/hover", at(uri, 1, 16)),
        request(4, "textDocument/definition", at(uri, 2, 15)),
        notice(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"range":{"start":{"line":1,"character":16},"end":{"line":1,"character":17}},"rangeLength":1,"text":"\r\n1\r\n"}]}),
        ),
        request(5, "textDocument/documentSymbol", doc(uri)),
        request(6, "textDocument/definition", at(uri, 4, 15)),
        notice(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[{"range":{"start":{"line":0,"character":4},"end":{"line":0,"character":5}},"text":"x"}]}),
        ),
        notice(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":"fn forged()->u64{9}"}]}),
        ),
        request(7, "textDocument/documentSymbol", doc(uri)),
        notice(
            "textDocument/didChange",
            json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[{"range":{"start":{"line":0,"character":3},"end":{"line":0,"character":5}},"rangeLength":2,"text":"🦀"}]}),
        ),
        request(8, "textDocument/documentSymbol", doc(uri)),
        notice("textDocument/didClose", doc(uri)),
        request(9, "textDocument/hover", at(uri, 1, 3)),
        request(10, "workspace/symbol", json!({"query":"main"})),
    ];
    messages.extend(shutdown());
    inputs.push(("unicode_navigation".to_string(), stream(&messages)));

    let mut bytes = stream(&[
        request(20, "textDocument/hover", at("opaque:x", 0, 0)),
        initialize(),
    ]);
    bytes.extend(frame(
        br#"{"jsonrpc":"2.0","id":77,"method":"shutdown","\u006dethod":"initialize"}"#,
    ));
    bytes.extend(frame(b"{bad JSON"));
    let uri = "opaque:unsupported";
    bytes.extend(stream(&[
        request(21, "unknown/method", json!({})),
        notice(
            "textDocument/didOpen",
            json!({"textDocument":{"uri":uri,"version":1,"text":"fn broken("}}),
        ),
        request(22, "textDocument/hover", at(uri, 0, 3)),
        request(23, "vesper/signatureSearch", json!({})),
        request(24, "shutdown", json!({})),
        request(25, "workspace/symbol", json!({"query":""})),
        notice("exit", json!({})),
    ]));
    inputs.push(("lifecycle_recovery".to_string(), bytes));

    for (i, input) in [
        b"Content-Length: 1\r\nContent-Length: 1\r\n\r\nx".to_vec(),
        b"Content-Length: 9\r\n\r\n{}".to_vec(),
        b"Content-Length: 0\n\n".to_vec(),
        vec![b'x'; 8193],
        stream(&[notice("exit", json!({}))]),
    ]
    .into_iter()
    .enumerate()
    {
        inputs.push((format!("framing_error_{i}"), input));
    }

    for flag in [None, Some(false)] {
        let mut init = initialize();
        match flag {
            None => {
                init["params"]["capabilities"]
                    .as_object_mut()
                    .unwrap()
                    .remove("textDocument");
            }
            Some(flag) => {
                init["params"]["capabilities"]["textDocument"]["documentSymbol"]["hierarchicalDocumentSymbolSupport"] =
                    json!(flag)
            }
        }
        let uri = "opaque:legacy";
        let mut messages = vec![
            init,
            notice(
                "textDocument/didOpen",
                json!({"textDocument":{"uri":uri,"version":1,"text":"fn main()->u64{42}"}}),
            ),
            request(2, "textDocument/documentSymbol", doc(uri)),
        ];
        messages.extend(shutdown());
        inputs.push((format!("legacy_symbols_{flag:?}"), stream(&messages)));
    }

    let literal = json!({"codeAction":{"codeActionLiteralSupport":{"codeActionKind":{"valueSet":["quickfix","source.fixAll.vesper"]}}}});
    let cases = [
        json!({}),
        json!({"workspace":{"workspaceEdit":{"documentChanges":false}},"textDocument":literal}),
        json!({"workspace":{"workspaceEdit":{"documentChanges":true}}}),
        json!({"textDocument":literal}),
        json!({"workspace":{"workspaceEdit":{"documentChanges":true}},"textDocument":{"codeAction":{"codeActionLiteralSupport":false}}}),
    ];
    for (i, caps) in cases.into_iter().enumerate() {
        let uri = "opaque:legacy-actions";
        let source = "effect Audit{fn event();} fn main()->u64 eff[Audit]{42}";
        let mut init = initialize();
        init["params"]["capabilities"] = caps;
        let mut messages = vec![
            init,
            notice(
                "textDocument/didOpen",
                json!({"textDocument":{"uri":uri,"version":1,"text":source}}),
            ),
            request(
                2,
                "textDocument/codeAction",
                json!({"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":source.len()}},"context":{"only":["quickfix"],"diagnostics":[]}}),
            ),
        ];
        messages.extend(shutdown());
        inputs.push((format!("legacy_actions_{i}"), stream(&messages)));
    }
    inputs
}

/// Editing sessions over corpus programs: open each, edit it in several
/// ways (insertions, deletions and replacements at UTF-16 positions, a
/// whole-text change, a stale version, a version-only change), and ask for
/// symbols, hover and formatting between edits.
fn editing_inputs() -> Vec<(String, Vec<u8>)> {
    let files = [
        "examples/checked_math.ves",
        "examples/closures.ves",
        "examples/counter.ves",
        "examples/fail.ves",
        "examples/fibonacci.ves",
        "examples/projections.ves",
        "examples/resumptions.ves",
        "examples/transaction.ves",
    ];
    let mut inputs = vec![];
    let mut sources: Vec<(String, String)> = files
        .iter()
        .filter_map(|f| {
            std::fs::read_to_string(repo().join(f))
                .ok()
                .map(|s| (f.to_string(), s))
        })
        .collect();
    sources.push((
        "inline".into(),
        "// 😀 ünïcödé\nfn helper(x: u64) -> u64 {\n    x + 1\n}\n\nfn main() -> u64 {\n    helper(41)\n}\n".into(),
    ));
    for (name, source) in sources {
        let uri = format!("untitled:{name}");
        let lines: Vec<&str> = source.split('\n').collect();
        let last = (lines.len() - 1) as u32;
        let mut m = vec![
            initialize(),
            notice("initialized", json!({})),
            notice(
                "textDocument/didOpen",
                json!({"textDocument":{"uri":uri,"languageId":"vesper","version":1,"text":source}}),
            ),
            request(2, "textDocument/documentSymbol", doc(&uri)),
            request(3, "textDocument/hover", at(&uri, 1, 4)),
            // A body edit: append a comment at the end of line 1.
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":0}},"text":"// edit\n"}]}),
            ),
            request(4, "textDocument/documentSymbol", doc(&uri)),
            // Two changes in one notification, applied in order.
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[
                    {"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"text":"\n"},
                    {"range":{"start":{"line":0,"character":0},"end":{"line":1,"character":0}},"rangeLength":1,"text":""}
                ]}),
            ),
            // A stale version and an out-of-range edit are refused.
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[{"text":"stale"}]}),
            ),
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":4},"contentChanges":[{"range":{"start":{"line":last + 5,"character":0},"end":{"line":last + 5,"character":0}},"text":"x"}]}),
            ),
            // A version-only change keeps the text.
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":5},"contentChanges":[]}),
            ),
            request(
                5,
                "textDocument/formatting",
                json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}}),
            ),
            // Delete the edit comment again: the text is the opened text.
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":6},"contentChanges":[{"range":{"start":{"line":1,"character":0},"end":{"line":2,"character":0}},"text":""}]}),
            ),
            request(6, "textDocument/documentSymbol", doc(&uri)),
            notice(
                "textDocument/didChange",
                json!({"textDocument":{"uri":uri,"version":7},"contentChanges":[{"text":"fn main() -> u64 { 1 }\n"}]}),
            ),
            request(7, "textDocument/hover", at(&uri, 0, 4)),
            notice("textDocument/didClose", doc(&uri)),
        ];
        m.extend(shutdown());
        inputs.push((format!("editing_{name}"), stream(&m)));
    }
    inputs
}

/// Bodies the transport refuses before the session sees them, between
/// requests, cancellations and a client response.
fn transport_inputs() -> Vec<(String, Vec<u8>)> {
    let mut input = stream(&[initialize(), notice("initialized", json!({}))]);
    for body in [
        &b"{not json"[..],
        b"[1,2]",
        b"{\"jsonrpc\":\"2.0\",\"id\":-0,\"method\":\"x\"}",
        b"{\"jsonrpc\":\"1.0\",\"method\":\"x\"}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"x\",\"method\":\"y\"}",
        b"{\"jsonrpc\":\"2.0\",\"method\":\"\xff\"}",
        b"{\"jsonrpc\":\"2.0\",\"id\":{},\"method\":\"x\"}",
        b"{\"jsonrpc\":\"2.0\",\"id\":7,\"result\":null}",
    ] {
        input.extend(frame(body));
    }
    input.extend(stream(&[
        notice("$/cancelRequest", json!({"id": 99})),
        request(2, "workspace/symbol", json!({"query": ""})),
        notice("$/cancelRequest", json!({"id": 2})),
    ]));
    input.extend(stream(&shutdown()));
    vec![("transport_refusals".into(), input)]
}

fn record_sessions() -> Vec<Session> {
    let mut inputs = cli_inputs();
    inputs.extend(editing_inputs());
    inputs.extend(transport_inputs());
    inputs
        .into_iter()
        .map(|(name, input)| {
            let output = serve(&input);
            Session {
                name,
                input,
                output,
            }
        })
        .collect()
}

// -------------------------------------------------------------------- serve

/// `dispatch`'s transport decisions (src/lsp.rs) in `lsp_serve`'s words,
/// from crates/vesper-lsp's functions.
fn rust_serve(stream: &[u8], l: ProtocolLimits) -> Vec<u64> {
    let mut out = vec![];
    let mut cursor = std::io::Cursor::new(stream);
    loop {
        let body = match vesper_lsp::read_frame(&mut cursor, l) {
            Ok(Some(body)) => body,
            Ok(None) => {
                out.push(6);
                return out;
            }
            Err(e) => {
                out.extend([5, kind_index(e.kind)]);
                return out;
            }
        };
        let end = cursor.position();
        let start = end - body.len() as u64;
        match vesper_lsp::parse_envelope(&body, l) {
            Err(error) => {
                let code = match error.kind {
                    ProtocolErrorKind::Utf8 | ProtocolErrorKind::Json => -32700,
                    _ => -32600,
                };
                let reply = Envelope::Response {
                    id: None,
                    payload: ResponsePayload::Error {
                        code,
                        message: error.to_string(),
                        data: None,
                    },
                };
                match vesper_lsp::encode_frame(&reply, l) {
                    Ok(bytes) => {
                        out.push(0);
                        pack_text_words(&mut out, &bytes);
                    }
                    Err(e) => {
                        out.extend([5, 100 + kind_index(e.kind)]);
                        return out;
                    }
                }
            }
            Ok(Envelope::Request { .. }) => out.extend([1, start, body.len() as u64]),
            Ok(Envelope::Notification { method, .. }) if method == "$/cancelRequest" => {
                out.extend([3, start, body.len() as u64])
            }
            Ok(Envelope::Notification { .. }) => out.extend([2, start, body.len() as u64]),
            Ok(Envelope::Response { .. }) => out.extend([4, start, body.len() as u64]),
        }
    }
}

fn serve_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| lsp().entry("lsp_serve", optimize()))
}

fn serve_input(stream: &[u8], l: ProtocolLimits) -> Vec<u8> {
    let mut input = vec![];
    limit_words(&mut input, l);
    input.extend_from_slice(stream);
    input
}

/// The frames of a server stream.
fn server_frames(output: &[u8]) -> Vec<Vec<u8>> {
    let mut frames = vec![];
    let mut cursor = std::io::Cursor::new(output);
    let mut start = 0;
    while let Ok(Some(_)) = vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default()) {
        let end = cursor.position() as usize;
        frames.push(output[start..end].to_vec());
        start = end;
    }
    frames
}

#[test]
fn stdio_loop_matches_server() {
    let mut differ = vec![];
    let (mut records, mut replies) = (0, 0);
    // (name, client stream, limits, the server's stream if recorded)
    type Stream<'a> = (String, Vec<u8>, ProtocolLimits, Option<&'a [u8]>);
    let mut streams: Vec<Stream<'_>> = sessions()
        .iter()
        .map(|s| {
            (
                s.name.clone(),
                s.input.clone(),
                ProtocolLimits::default(),
                Some(s.output.as_slice()),
            )
        })
        .collect();
    for (i, (stream, l)) in frame_cases().into_iter().enumerate() {
        streams.push((format!("frame case {i}"), stream, l, None));
    }
    for (name, stream, l, output) in &streams {
        let r = rust_serve(stream, *l);
        let v = serve_entry().words(&serve_input(stream, *l));
        if r != v {
            differ.push(format!("{name}:\n rust {r:?}\n vesper {v:?}"));
            continue;
        }
        // Every refusal is the one the live server wrote, byte for byte.
        let mut at = 0;
        while at < v.len() {
            records += 1;
            match v[at] {
                0 => {
                    at += 1;
                    let reply = take_text(&v, &mut at);
                    replies += 1;
                    if let Some(output) = output
                        && !server_frames(output).contains(&reply)
                    {
                        differ.push(format!(
                            "{name}: the server did not write {:?}",
                            String::from_utf8_lossy(&reply)
                        ));
                    }
                }
                5 => at += 2,
                6 => at += 1,
                _ => at += 3,
            }
        }
    }
    eprintln!(
        "serve: {} streams, {records} records, {replies} refusals, {} differ",
        streams.len(),
        differ.len()
    );
    assert!(replies > 0);
    assert!(differ.is_empty(), "{differ:#?}");
}

// --------------------------------------------------------------------- memo

/// The queries of src/database.rs in @vesper/memo's numbering.
const QUERIES: [(&str, bool); 9] = [
    ("parse_file", false),
    ("check_file", false),
    ("diagnostics", true),
    ("guarded_analysis", false),
    ("signature_snapshot", true),
    ("signature_inventory", true),
    ("preview", false),
    ("recovery_input", true),
    ("recovery_query", false),
];
const Q_DIAGNOSTICS: u64 = 2;
const Q_GUARDED: u64 = 3;
const Q_INVENTORY: u64 = 5;
const Q_PREVIEW: u64 = 6;
const Q_RECOVERY: u64 = 8;
/// What a session asks for, in rotation.
const FETCHED: [u64; 5] = [Q_GUARDED, Q_DIAGNOSTICS, Q_INVENTORY, Q_PREVIEW, Q_RECOVERY];

/// A database like src/database.rs's, recording salsa's events.
#[salsa::db]
#[derive(Clone)]
struct Recorder {
    storage: salsa::Storage<Self>,
}
#[salsa::db]
impl salsa::Database for Recorder {}

type Events = std::sync::Arc<std::sync::Mutex<Vec<(u64, String)>>>;

impl Recorder {
    fn new(events: Events) -> Self {
        let callback = move |event: salsa::Event| {
            let record = match event.kind {
                salsa::EventKind::WillExecute { database_key } => (1, format!("{database_key:?}")),
                salsa::EventKind::DidValidateMemoizedValue { database_key } => {
                    (2, format!("{database_key:?}"))
                }
                _ => return,
            };
            events.lock().unwrap().push(record);
        };
        Recorder {
            storage: salsa::Storage::new(Some(Box::new(callback))),
        }
    }
}

/// An input row: a source text or a recovery snapshot, one per state.
enum RowStates {
    Source(Vec<String>),
    Recovery(Vec<std::sync::Arc<vesper_syntax::recovery::RecoverySyntax>>),
}

/// Distinct values of a query that compares them, so that a fingerprint is
/// the index of the first equal value (the value's own `PartialEq`).
#[derive(Default)]
struct Distinct {
    diagnostics: Vec<Vec<vesper::ast::Diagnostic>>,
    snapshots: Vec<vesper::database::SignatureSnapshot>,
    inventories: Vec<vesper::database::SignatureInventory>,
    recovery: Vec<std::sync::Arc<vesper_syntax::recovery::RecoverySyntax>>,
}

fn index_of<T: Clone>(seen: &mut Vec<T>, value: &T, eq: impl Fn(&T, &T) -> bool) -> u64 {
    match seen.iter().position(|v| eq(v, value)) {
        Some(i) => i as u64,
        None => {
            seen.push(value.clone());
            (seen.len() - 1) as u64
        }
    }
}

/// A recorded query result: input row, query, input state, fingerprint and
/// reads (tag, row, query).
type OracleRow = (u64, u64, u64, u64, Vec<[u64; 3]>);

/// One database lifetime of src/lsp/session.rs (it starts over when a
/// document closes and every 64 accepted changes): the inputs, salsa's
/// events, the script for `memo_replay` and the fingerprints fetched.
struct Epoch {
    db: Recorder,
    events: Events,
    files: std::collections::BTreeMap<String, (vesper::database::SourceFile, usize)>,
    recovery: std::collections::BTreeMap<
        String,
        Option<(
            vesper_syntax::incremental::SyntaxDocument,
            vesper::database::RecoveryFile,
            usize,
        )>,
    >,
    ids: std::collections::HashMap<String, usize>,
    rows: Vec<RowStates>,
    ops: Vec<u64>,
    fetches: Vec<(u64, Option<u64>)>,
    accepted: usize,
}

fn salsa_id(id: impl salsa::plumbing::AsId) -> String {
    format!("{:?}", id.as_id())
}

impl Epoch {
    fn new() -> Self {
        let events: Events = Default::default();
        Epoch {
            db: Recorder::new(events.clone()),
            events,
            files: Default::default(),
            recovery: Default::default(),
            ids: Default::default(),
            rows: vec![],
            ops: vec![],
            fetches: vec![],
            accepted: 0,
        }
    }
    fn new_source(&mut self, text: &str) -> (vesper::database::SourceFile, usize) {
        let file = vesper::database::SourceFile::new(&self.db, text.to_owned());
        let row = self.rows.len();
        self.rows.push(RowStates::Source(vec![text.to_owned()]));
        self.ids.insert(salsa_id(file), row);
        self.ops.push(1);
        (file, row)
    }
    fn open_recovery(
        &mut self,
        text: &str,
    ) -> Option<(
        vesper_syntax::incremental::SyntaxDocument,
        vesper::database::RecoveryFile,
        usize,
    )> {
        let document = vesper_syntax::incremental::SyntaxDocument::open(
            text,
            vesper_syntax::recovery::Limits::default(),
        )
        .ok()?;
        let arc = std::sync::Arc::clone(document.snapshot());
        let file = vesper::database::RecoveryFile::new(
            &self.db,
            vesper::database::SyntaxSnapshot::new(std::sync::Arc::clone(&arc)),
        );
        let row = self.rows.len();
        self.rows.push(RowStates::Recovery(vec![arc]));
        self.ids.insert(salsa_id(file), row);
        self.ops.push(1);
        Some((document, file, row))
    }
    /// `Session::accepted` for `uri`'s new text.
    fn accepted(&mut self, uri: &str, text: &str) {
        use salsa::Setter;
        self.accepted += 1;
        if let Some(&(file, row)) = self.files.get(uri) {
            if file.text(&self.db) != text {
                file.set_text(&mut self.db).to(text.to_owned());
                if let RowStates::Source(states) = &mut self.rows[row] {
                    states.push(text.to_owned());
                }
                self.ops.extend([2, row as u64]);
            }
        } else {
            let entry = self.new_source(text);
            self.files.insert(uri.to_owned(), entry);
        }
        let mirror = match self.recovery.remove(uri) {
            Some(Some((mut document, file, row))) => match document.update(text) {
                Ok(_) => {
                    let arc = std::sync::Arc::clone(document.snapshot());
                    file.set_snapshot(&mut self.db)
                        .to(vesper::database::SyntaxSnapshot::new(
                            std::sync::Arc::clone(&arc),
                        ));
                    if let RowStates::Recovery(states) = &mut self.rows[row] {
                        states.push(arc);
                    }
                    self.ops.extend([2, row as u64]);
                    Some((document, file, row))
                }
                Err(_) => None,
            },
            _ => self.open_recovery(text),
        };
        self.recovery.insert(uri.to_owned(), mirror);
    }
    /// What the session's requests ask for after step `k`, in rotation.
    fn fetch(&mut self, k: usize, seen: &mut Distinct) {
        let uris: Vec<String> = self.files.keys().cloned().collect();
        for uri in uris {
            for (j, &q) in FETCHED.iter().enumerate() {
                if (k + j).is_multiple_of(4) {
                    continue;
                }
                let (file, row) = self.files[&uri];
                let fp = match q {
                    Q_GUARDED => {
                        let _ = vesper::database::guarded_analysis(&self.db, file);
                        None
                    }
                    Q_DIAGNOSTICS => Some(index_of(
                        &mut seen.diagnostics,
                        vesper::database::diagnostics(&self.db, file),
                        |a, b| a == b,
                    )),
                    Q_INVENTORY => Some(index_of(
                        &mut seen.inventories,
                        vesper::database::signature_inventory(&self.db, file),
                        |a, b| a == b,
                    )),
                    Q_PREVIEW => {
                        let _ = vesper::database::macro_preview::preview(&self.db, file);
                        None
                    }
                    _ => {
                        let Some(Some((_, rfile, rrow))) = self.recovery.get(&uri) else {
                            continue;
                        };
                        let _ = vesper::database::recovery_diagnostics(&self.db, *rfile);
                        self.ops.extend([3, q, *rrow as u64]);
                        self.fetches.push((q, None));
                        continue;
                    }
                };
                self.ops.extend([3, q, row as u64]);
                self.fetches.push((q, fp));
            }
        }
    }
    /// salsa's events as `memo_replay`'s log records.
    fn log(&self) -> Vec<u64> {
        let mut out = vec![];
        for (kind, key) in self.events.lock().unwrap().iter() {
            let open = key.find('(').unwrap_or_else(|| panic!("event key {key}"));
            let name = key[..open].rsplit("::").next().unwrap();
            let q = QUERIES
                .iter()
                .position(|(n, _)| *n == name)
                .unwrap_or_else(|| panic!("unknown query {key}"));
            let id = &key[open + 1..key.len() - 1];
            let row = *self
                .ids
                .get(id)
                .unwrap_or_else(|| panic!("unknown input {key}"));
            out.extend([*kind, q as u64, row as u64]);
        }
        out
    }
    /// Every query's reads and value fingerprint on every input state, each
    /// from a fresh database (the oracle of memo.ves).
    fn oracle(&self, seen: &mut Distinct) -> Vec<OracleRow> {
        use vesper::database as d;
        let mut out = vec![];
        for (row, states) in self.rows.iter().enumerate() {
            let row = row as u64;
            let input = [0, row, 0];
            let query = |q: u64| [1, row, q];
            match states {
                RowStates::Source(texts) => {
                    // Per query: (state, fingerprint, reads).
                    type Result = (u64, u64, Vec<[u64; 3]>);
                    let mut per_query: Vec<Vec<Result>> = vec![vec![]; 7];
                    for (s, text) in texts.iter().enumerate() {
                        let s = s as u64;
                        let db = d::Database::default();
                        let file = d::SourceFile::new(&db, text.clone());
                        let parsed = d::parse_file(&db, file).diagnostics.is_empty();
                        let diagnostics =
                            index_of(&mut seen.diagnostics, d::diagnostics(&db, file), |a, b| {
                                a == b
                            });
                        let snapshot = index_of(
                            &mut seen.snapshots,
                            d::signature_snapshot(&db, file),
                            |a, b| a == b,
                        );
                        let inventory = index_of(
                            &mut seen.inventories,
                            d::signature_inventory(&db, file),
                            |a, b| a == b,
                        );
                        per_query[0].push((s, 0, vec![input]));
                        per_query[1].push((s, 0, vec![query(0)]));
                        let mut reads = vec![query(0)];
                        if parsed {
                            reads.push(query(1));
                        }
                        per_query[2].push((s, diagnostics, reads));
                        per_query[3].push((s, 0, vec![input]));
                        per_query[4].push((s, snapshot, vec![query(Q_GUARDED)]));
                        per_query[5].push((s, inventory, vec![query(4)]));
                        per_query[6].push((s, 0, vec![input]));
                    }
                    for (q, results) in per_query.into_iter().enumerate() {
                        for (s, fp, reads) in results {
                            out.push((row, q as u64, s, fp, reads));
                        }
                    }
                }
                RowStates::Recovery(arcs) => {
                    let fps: Vec<u64> = arcs
                        .iter()
                        .map(|a| index_of(&mut seen.recovery, a, std::sync::Arc::ptr_eq))
                        .collect();
                    for (s, fp) in fps.iter().enumerate() {
                        out.push((row, 7, s as u64, *fp, vec![input]));
                    }
                    for s in 0..arcs.len() {
                        out.push((row, Q_RECOVERY, s as u64, 0, vec![query(7)]));
                    }
                }
            }
        }
        out
    }
    /// The input of `memo_replay`.
    fn replay_input(&self, seen: &mut Distinct, cutoff: bool) -> Vec<u8> {
        let mut b = vec![];
        push_word(&mut b, QUERIES.len() as u64);
        for (_, eq) in QUERIES {
            push_word(&mut b, (eq && cutoff) as u64);
        }
        let oracle = self.oracle(seen);
        push_word(&mut b, oracle.len() as u64);
        for (f, q, s, fp, reads) in &oracle {
            for w in [*f, *q, *s, *fp, reads.len() as u64] {
                push_word(&mut b, w);
            }
            for r in reads {
                for w in r {
                    push_word(&mut b, *w);
                }
            }
        }
        // Each op is one to three words: count the ops, not the words.
        let mut count = 0;
        let mut at = 0;
        while at < self.ops.len() {
            at += match self.ops[at] {
                1 => 1,
                2 => 2,
                _ => 3,
            };
            count += 1;
        }
        push_word(&mut b, count);
        for w in &self.ops {
            push_word(&mut b, *w);
        }
        b
    }
}

/// salsa's events and fetched fingerprints against `memo_replay`'s, for
/// one epoch: the first difference, if any.
fn memo_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| memo().entry("memo_replay", optimize()))
}

fn memo_difference(epoch: &Epoch, seen: &mut Distinct, cutoff: bool) -> Option<String> {
    let entry = memo_entry();
    let input = epoch.replay_input(seen, cutoff);
    let words = entry.words(&input);
    let log = epoch.log();
    let fetched = epoch.fetches.len();
    if words.len() < fetched + 1 {
        return Some(format!("short result {words:?}"));
    }
    let (vlog, rest) = words.split_at(words.len() - fetched - 1);
    if vlog != log.as_slice() {
        let at = vlog.iter().zip(&log).take_while(|(a, b)| a == b).count();
        return Some(format!(
            "log differs at word {at}:\n salsa  {:?}\n vesper {:?}",
            &log[at.saturating_sub(6)..log.len().min(at + 12)],
            &vlog[at.saturating_sub(6)..vlog.len().min(at + 12)]
        ));
    }
    if rest[0] != fetched as u64 {
        return Some(format!("fetch count {} != {fetched}", rest[0]));
    }
    for (i, (q, fp)) in epoch.fetches.iter().enumerate() {
        if let Some(fp) = fp
            && rest[1 + i] != *fp
        {
            return Some(format!("fetch {i} of query {q}: {} != {fp}", rest[1 + i]));
        }
    }
    None
}

/// Runs a document script the way src/lsp/session.rs does: accepted texts
/// update the inputs, a close (or 64 accepted changes) starts a new
/// database with the open documents.
fn memo_epochs(ops: &[Op], seen: &mut Distinct) -> Vec<Epoch> {
    let mut store = DocumentStore::new(StoreLimits::default()).unwrap();
    let mut epochs = vec![Epoch::new()];
    let reset = |store: &DocumentStore, epochs: &mut Vec<Epoch>, open: &[String]| {
        let mut e = Epoch::new();
        for uri in open {
            if let Some(d) = store.get(uri) {
                let entry = e.new_source(d.text());
                e.files.insert(uri.clone(), entry);
                let mirror = e.open_recovery(d.text());
                e.recovery.insert(uri.clone(), mirror);
            }
        }
        epochs.push(e);
    };
    let mut open: Vec<String> = vec![];
    for (k, op) in ops.iter().enumerate() {
        let accepted = match op {
            Op::Open(uri, version, text) => store
                .open(uri, *version, text)
                .ok()
                .map(|d| (uri, d.text().to_owned())),
            Op::Change(uri, version, changes) => {
                let changes: Vec<ContentChange<'_>> = changes
                    .iter()
                    .map(|(range, range_length, text)| ContentChange {
                        range: *range,
                        range_length: *range_length,
                        text,
                    })
                    .collect();
                store
                    .change(uri, *version, &changes)
                    .ok()
                    .map(|d| (uri, d.text().to_owned()))
            }
            Op::Close(uri) => {
                if store.close(uri).is_ok() {
                    open.retain(|u| u != uri);
                    reset(&store, &mut epochs, &open);
                }
                None
            }
            Op::Get(_) | Op::SetRevision(_) => None,
        };
        if let Some((uri, text)) = accepted {
            if !open.contains(uri) {
                open.push(uri.clone());
            }
            let e = epochs.last_mut().unwrap();
            if e.accepted + 1 >= 64 {
                reset(&store, &mut epochs, &open);
            } else {
                e.accepted(uri, &text);
            }
        }
        epochs.last_mut().unwrap().fetch(k, seen);
    }
    epochs
}

/// Edits that exercise early cutoff across two documents: body-only edits
/// keep the signature (signature_inventory is backdated), comments, an
/// error and its fix, a reverted text, version-only changes and a close.
fn memo_scripts() -> Vec<Vec<Op>> {
    let s = |x: &str| x.to_string();
    let a = "untitled:a";
    let b = "untitled:b";
    let src = "fn helper(x: u64) -> u64 {\n    x + 1\n}\n\nfn main() -> u64 {\n    helper(41)\n}\n";
    let mut ops = vec![
        Op::Open(s(a), 1, s(src)),
        Op::Open(s(b), 1, s("fn b() -> u64 { 2 }\n")),
    ];
    let edits = [
        // A body edit: same signature.
        (a, edit(pos(1, 8), pos(1, 9), None, "2")),
        // A comment.
        (b, edit(pos(0, 0), pos(0, 0), None, "// b\n")),
        // A signature edit.
        (a, edit(pos(0, 13), pos(0, 16), None, "u32")),
        // A parse error, then its fix.
        (b, edit(pos(1, 0), pos(1, 2), None, "fn(")),
        (b, edit(pos(1, 0), pos(1, 3), None, "fn")),
        // Back to the signature, then the opened text.
        (a, edit(pos(0, 13), pos(0, 16), None, "u64")),
        (a, edit(pos(1, 8), pos(1, 9), None, "1")),
        // A version-only change.
        (b, (None, None, s("// b\nfn b() -> u64 { 2 }\n"))),
        // A type error in a body.
        (a, edit(pos(1, 4), pos(1, 5), None, "y")),
    ];
    for (i, (uri, change)) in edits.into_iter().enumerate() {
        ops.push(Op::Change(s(uri), 2 + i as i32, vec![change]));
    }
    ops.push(Op::Close(s(b)));
    ops.push(Op::Change(s(a), 20, vec![full("fn main() -> u64 { 1 }\n")]));
    let mut many = vec![Op::Open(s(a), 1, s(src))];
    // Past 64 accepted changes the session starts a new database.
    for v in 2..80 {
        let text = if v % 2 == 0 {
            "fn main() -> u64 { 1 }\n"
        } else {
            src
        };
        many.push(Op::Change(s(a), v, vec![full(text)]));
    }
    vec![ops, many]
}

#[test]
fn memo_invalidation_matches_salsa() {
    let mut scripts = memo_scripts();
    for s in sessions() {
        let ops = session_ops(&s.input);
        if !ops.is_empty() {
            scripts.push(ops);
        }
    }
    let mut differ = vec![];
    let (mut epochs, mut fetches, mut without_cutoff) = (0, 0, 0);
    let mut kinds = [0usize; 3];
    let mut backdated = 0;
    for (i, script) in scripts.iter().enumerate() {
        let mut seen = Distinct::default();
        for (j, epoch) in memo_epochs(script, &mut seen).iter().enumerate() {
            epochs += 1;
            fetches += epoch.fetches.len();
            let log = epoch.log();
            for r in log.chunks(3) {
                kinds[r[0] as usize] += 1;
            }
            // An equal signature stops propagation: signature_snapshot
            // executes again, signature_inventory is only validated.
            backdated += log
                .chunks(3)
                .zip(log.chunks(3).skip(1))
                .filter(|(a, b)| a[..2] == [1, 4] && b[..2] == [2, 5] && a[2] == b[2])
                .count();
            if let Some(d) = memo_difference(epoch, &mut seen, true) {
                differ.push(format!("script {i} epoch {j}: {d}"));
            }
            // The same replay without early cutoff must differ wherever
            // salsa backdated: the comparison sees cutoff.
            without_cutoff += memo_difference(epoch, &mut seen, false).is_some() as usize;
        }
    }
    eprintln!(
        "memo: {} scripts, {epochs} databases, {} executions, {} validations, {backdated} \
         signature cutoffs, {fetches} fetches, {} differ ({without_cutoff} databases differ \
         without cutoff)",
        scripts.len(),
        kinds[1],
        kinds[2],
        differ.len()
    );
    assert!(backdated > 0 && without_cutoff > 0);
    assert!(differ.is_empty(), "{differ:#?}");
}

// -------------------------------------------------------------------- speed

/// ABBA wall time of each layer over every recorded session, both sides
/// with their inputs built up front: framing (both streams of each
/// session), envelope parsing (every body), encoding (every server
/// response), the document store (every session's edits) and the
/// transport loop (every client stream: framing, parsing, refusals). The memo
/// bookkeeping has no Rust counterpart without salsa's query bodies, so
/// it is timed alone, per fetch. `CHECK_HARNESS_SPEED=1`.
#[test]
#[ignore]
fn lsp_core_speed() {
    if !speed() {
        return;
    }
    let l = ProtocolLimits::default();
    let streams: Vec<&[u8]> = sessions()
        .iter()
        .flat_map(|s| [s.input.as_slice(), s.output.as_slice()])
        .collect();
    let frame_inputs: Vec<Vec<u8>> = streams
        .iter()
        .map(|st| {
            let mut i = vec![];
            limit_words(&mut i, l);
            i.extend_from_slice(st);
            i
        })
        .collect();
    let frames = lsp().entry("lsp_frames", true);
    let mut bodies = vec![];
    let mut envelopes = vec![];
    for (k, st) in streams.iter().enumerate() {
        let mut cursor = std::io::Cursor::new(*st);
        while let Ok(Some(body)) = vesper_lsp::read_frame(&mut cursor, l) {
            if k % 2 == 1
                && let Ok(env) = vesper_lsp::parse_envelope(&body, l)
            {
                envelopes.push(env);
            }
            bodies.push(body);
        }
    }
    let body_inputs: Vec<Vec<u8>> = bodies
        .iter()
        .map(|b| {
            let mut i = vec![];
            limit_words(&mut i, l);
            i.extend_from_slice(b);
            i
        })
        .collect();
    let envelope = lsp().entry("lsp_envelope", true);
    let encode_inputs: Vec<Vec<u8>> = envelopes.iter().map(|e| encode_input(e, l)).collect();
    let encode = lsp().entry("lsp_encode", true);
    let scripts: Vec<Vec<Op>> = sessions()
        .iter()
        .map(|s| session_ops(&s.input))
        .filter(|o| !o.is_empty())
        .collect();
    let store_inputs: Vec<Vec<u8>> = scripts
        .iter()
        .map(|o| documents_input(StoreLimits::default(), o))
        .collect();
    let store = documents().entry("lsp_documents", true);
    let rounds = 20;
    let per = |d: std::time::Duration, n: usize| d / (rounds * n) as u32;
    let (r, v) = abba(
        "frames",
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for st in &streams {
                        std::hint::black_box(rust_frames(st, l));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for i in &frame_inputs {
                        std::hint::black_box(frames.words(i));
                    }
                }
            })
        },
    );
    eprintln!(
        "  {} streams: per stream rust {:?} vesper {:?}",
        streams.len(),
        per(r, streams.len()),
        per(v, streams.len())
    );
    let (r, v) = abba(
        "envelopes",
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for b in &bodies {
                        std::hint::black_box(vesper_lsp::parse_envelope(b, l).ok());
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for i in &body_inputs {
                        std::hint::black_box(envelope.words(i));
                    }
                }
            })
        },
    );
    eprintln!(
        "  {} bodies: per body rust {:?} vesper {:?}",
        bodies.len(),
        per(r, bodies.len()),
        per(v, bodies.len())
    );
    let (r, v) = abba(
        "encode",
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for e in &envelopes {
                        std::hint::black_box(vesper_lsp::encode_frame(e, l).ok());
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for i in &encode_inputs {
                        std::hint::black_box(encode.words(i));
                    }
                }
            })
        },
    );
    eprintln!(
        "  {} responses: per response rust {:?} vesper {:?}",
        envelopes.len(),
        per(r, envelopes.len()),
        per(v, envelopes.len())
    );
    let (r, v) = abba(
        "documents",
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for o in &scripts {
                        std::hint::black_box(rust_documents(StoreLimits::default(), o));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for i in &store_inputs {
                        std::hint::black_box(store.words(i));
                    }
                }
            })
        },
    );
    let ops: usize = scripts.iter().map(Vec::len).sum();
    eprintln!(
        "  {ops} store ops: per op rust {:?} vesper {:?}",
        per(r, ops),
        per(v, ops)
    );
    let clients: Vec<&[u8]> = sessions().iter().map(|s| s.input.as_slice()).collect();
    let serve_inputs: Vec<Vec<u8>> = clients.iter().map(|c| serve_input(c, l)).collect();
    let serve = lsp().entry("lsp_serve", true);
    let (r, v) = abba(
        "serve",
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for c in &clients {
                        std::hint::black_box(rust_serve(c, l));
                    }
                }
            })
        },
        &mut || {
            time(|| {
                for _ in 0..rounds {
                    for i in &serve_inputs {
                        std::hint::black_box(serve.words(i));
                    }
                }
            })
        },
    );
    let messages: usize = clients.iter().map(|c| server_frames(c).len()).sum();
    eprintln!(
        "  {messages} client messages: per message rust {:?} vesper {:?}",
        per(r, messages),
        per(v, messages)
    );
    let mut memo_inputs = vec![];
    let mut fetches = 0;
    for script in memo_scripts().iter().chain(&scripts) {
        let mut seen = Distinct::default();
        for epoch in memo_epochs(script, &mut seen) {
            fetches += epoch.fetches.len();
            memo_inputs.push(epoch.replay_input(&mut seen, true));
        }
    }
    let replay = memo().entry("memo_replay", true);
    let best = (0..6)
        .map(|_| {
            time(|| {
                for _ in 0..rounds {
                    for i in &memo_inputs {
                        std::hint::black_box(replay.words(i));
                    }
                }
            })
        })
        .min()
        .unwrap();
    eprintln!(
        "memo: {fetches} fetches, per fetch {:?} (replay including oracle decoding)",
        per(best, fetches)
    );
}

// ---------------------------------------------------------------- commands

/// The open documents of every `PortCheck::Proof` case: URI and version.
fn command_documents() -> Vec<(String, i32)> {
    [
        ("file:///work/a.ves", 3),
        ("file:///work/b%20c.ves", -7),
        ("file:///work/\u{fc}ber.ves", i32::MAX),
        ("file:///work/min.ves", i32::MIN),
        ("untitled:Untitled-1", 0),
        ("file:///work/minus-one.ves", -1),
    ]
    .into_iter()
    .map(|(u, v)| (u.to_owned(), v))
    .collect()
}

/// `.0` nested `depth` times around `inner` (arrays when `array`).
fn nested(depth: usize, array: bool, inner: &str) -> String {
    let (open, close) = if array { ("[", "]") } else { ("{\"k\":", "}") };
    format!("{}{inner}{}", open.repeat(depth), close.repeat(depth))
}

fn zeros(n: usize) -> String {
    format!("[{}]", vec!["0"; n].join(","))
}

/// A `vesper.proofAudit` call with these argument members (raw JSON).
fn proof_call(members: &str) -> String {
    format!("{{\"command\":\"vesper.proofAudit\",\"arguments\":[{{{members}}}]}}")
}

/// Every check of `commands_match_rust`: kind, method, parameter text.
fn command_cases() -> Vec<(vesper::lsp::PortCheck, String, Option<String>)> {
    use vesper::lsp::PortCheck::{Cancel, Input, Proof};
    let mut cases: Vec<(vesper::lsp::PortCheck, String, Option<String>)> = vec![];
    let input = |cases: &mut Vec<_>, method: &str, params: Option<String>| {
        cases.push((Input, method.to_owned(), params));
    };
    // Method labels.
    for method in [
        "",
        "initialize",
        "textDocument/hover",
        "$/cancelRequest",
        "tab\there",
        "del\u{7f}",
        "c1\u{85}",
        "c1\u{9f}end",
        "not c1 \u{a0}",
        "\u{fc}ber",
        "\u{2028}",
    ] {
        input(&mut cases, method, Some("{}".into()));
    }
    for n in [255, 256, 257] {
        input(&mut cases, &"m".repeat(n), None);
    }
    input(&mut cases, &format!("{}\u{fc}", "m".repeat(255)), None);
    // Depth, node and string bounds, alone and against each other in the
    // order a `BTreeMap` walk meets them.
    for depth in [0, 1, 63, 64, 65, 66, 100] {
        input(&mut cases, "m", Some(nested(depth, true, "1")));
        input(&mut cases, "m", Some(nested(depth, false, "\"s\"")));
        input(&mut cases, "m", Some(nested(depth, true, "[]")));
    }
    for n in [65_534, 65_535, 65_536, 65_537] {
        input(&mut cases, "m", Some(zeros(n)));
    }
    let big = 2 * 1024 * 1024;
    for n in [big - 1, big, big + 1] {
        input(&mut cases, "m", Some(format!("[\"{}\"]", "x".repeat(n))));
        input(
            &mut cases,
            "m",
            Some(format!("{{\"{}\":0}}", "k".repeat(n))),
        );
    }
    input(
        &mut cases,
        "m",
        Some(format!(
            "[\"{}\",\"{}\"]",
            "x".repeat(big / 2),
            "y".repeat(big / 2 + 1)
        )),
    );
    input(
        &mut cases,
        "m",
        Some(format!("[\"{}\"]", "\\u00e9".repeat(big / 2 + 1))),
    );
    let deep = nested(70, true, "0");
    let wide = zeros(65_536);
    for (a, b) in [
        ("a", "b"),
        ("b", "a"),
        ("\\u0062", "a"),
        ("aa", "a"),
        ("A", "a"),
    ] {
        input(
            &mut cases,
            "m",
            Some(format!("{{\"{a}\":{deep},\"{b}\":{wide}}}")),
        );
        input(
            &mut cases,
            "m",
            Some(format!("{{\"{a}\":{wide},\"{b}\":{deep}}}")),
        );
    }
    for n in [1_000, 4_000] {
        let members: Vec<String> = (0..n).rev().map(|k| format!("\"k{k:06}\":{k}")).collect();
        input(&mut cases, "m", Some(format!("{{{}}}", members.join(","))));
        input(
            &mut cases,
            "m",
            Some(format!("{{{},\"z\":{deep}}}", members.join(","))),
        );
    }
    input(&mut cases, "m", Some(format!("[{deep},{wide}]")));
    input(&mut cases, "m", Some(format!("[{wide},{deep}]")));
    input(
        &mut cases,
        "m",
        Some(format!(
            "{{\"z\":\"{}\",\"a\":{deep}}}",
            "x".repeat(big + 1)
        )),
    );
    input(
        &mut cases,
        "m",
        Some(format!("[{deep},\"{}\"]", "x".repeat(big + 1))),
    );
    input(
        &mut cases,
        "m",
        Some(format!("[\"{}\",{deep}]", "x".repeat(big + 1))),
    );
    // Seeded small values: every shape walks without breaking a bound.
    let mut seed = 0x9e37_79b9_7f4a_7c15_u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    fn value(next: &mut dyn FnMut() -> u64, depth: u32) -> String {
        let pick = if depth > 5 { next() % 4 } else { next() % 7 };
        match pick {
            0 => "null".into(),
            1 => ["true", "false", "0", "-0", "1.5e3", "-12"][(next() % 6) as usize].into(),
            2 => format!(
                "\"{}\"",
                ["", "a", "\\n\\u00e9", "\\ud83d\\ude00", "\u{fc}"][(next() % 5) as usize]
            ),
            3 => "[]".into(),
            4 | 5 => {
                let n = next() % 5;
                let items: Vec<String> = (0..n).map(|_| value(next, depth + 1)).collect();
                format!("[{}]", items.join(","))
            }
            _ => {
                let n = next() % 5;
                let keys = ["b", "a", "\\u0061a", "", "Z", "\u{e9}", "ab"];
                let mut used = std::collections::BTreeSet::new();
                let mut members = vec![];
                for _ in 0..n {
                    let k = keys[(next() % keys.len() as u64) as usize];
                    let decoded = k.replace("\\u0061", "a");
                    if used.insert(decoded) {
                        members.push(format!("\"{k}\":{}", value(next, depth + 1)));
                    }
                }
                format!("{{{}}}", members.join(","))
            }
        }
    }
    for _ in 0..400 {
        let v = value(&mut next, 0);
        input(&mut cases, "workspace/symbol", Some(v));
    }
    input(&mut cases, "m", None);
    // `$/cancelRequest` parameters.
    for p in [
        None,
        Some("{\"id\":5}".to_owned()),
        Some("{\"id\":0}".into()),
        Some("{\"id\":-0}".into()),
        Some("{\"id\":-1}".into()),
        Some("{\"id\":2147483647}".into()),
        Some("{\"id\":2147483648}".into()),
        Some("{\"id\":-2147483648}".into()),
        Some("{\"id\":-2147483649}".into()),
        Some("{\"id\":18446744073709551615}".into()),
        Some("{\"id\":1.0}".into()),
        Some("{\"id\":1e2}".into()),
        Some("{\"id\":\"\"}".into()),
        Some("{\"id\":\"req-1\"}".into()),
        Some("{\"id\":\"\\u00e9\\n\"}".into()),
        Some(format!("{{\"id\":\"{}\"}}", "x".repeat(1024))),
        Some(format!("{{\"id\":\"{}\"}}", "x".repeat(1025))),
        Some(format!("{{\"id\":\"{}\\u00e9\"}}", "x".repeat(1022))),
        Some(format!("{{\"id\":\"{}\\u00e9\"}}", "x".repeat(1023))),
        Some("{\"id\":null}".into()),
        Some("{\"id\":true}".into()),
        Some("{\"id\":[1]}".into()),
        Some("{\"id\":{}}".into()),
        Some("{\"ID\":1}".into()),
        Some("{\"\\u0069d\":7}".into()),
        Some("{}".into()),
        Some("[1]".into()),
        Some("[{\"id\":1}]".into()),
        Some("\"id\"".into()),
        Some("{\"id\":3,\"extra\":true}".into()),
    ] {
        cases.push((Cancel, "$/cancelRequest".into(), p));
    }
    // `vesper.proofAudit` arguments.
    let uri = "\"uri\":\"file:///work/a.ves\"";
    let f = "\"function\":\"prove_me\"";
    let mut proof = |p: Option<String>| {
        cases.push((Proof, "workspace/executeCommand".into(), p));
    };
    proof(None);
    for p in [
        "[]".to_owned(),
        "\"x\"".into(),
        "{}".into(),
        "{\"command\":1}".into(),
        "{\"command\":null,\"arguments\":[]}".into(),
        "{\"command\":\"vesper.other\",\"arguments\":[]}".into(),
        "{\"command\":\"vesper.proofaudit\"}".into(),
        "{\"command\":\"vesper.proofAudit\"}".into(),
        "{\"command\":\"vesper.proof\\u0041udit\",\"arguments\":[{}]}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":{}}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":[]}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":[{},{}]}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":[1]}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":[[]]}".into(),
        "{\"command\":\"vesper.proofAudit\",\"arguments\":null}".into(),
        format!("{{\"arguments\":[{{{uri},{f}}}],\"command\":\"vesper.proofAudit\"}}"),
        format!("{{\"command\":\"vesper.proofAudit\",\"arguments\":[{{{uri},{f}}}],\"x\":1}}"),
        format!(
            "{{\"command\":\"vesper.proofAudit\",\"arguments\":[{}]}}",
            nested(70, true, "0")
        ),
        format!(
            "{{\"command\":\"vesper.proofAudit\",\"arguments\":[{{{uri},{f},\"version\":{}}}]}}",
            nested(70, true, "0")
        ),
    ] {
        proof(Some(p));
    }
    let mut members: Vec<String> = vec![
        String::new(),
        f.to_owned(),
        uri.to_owned(),
        format!("{uri},{f}"),
        format!("{f},{uri}"),
        format!("{uri},{f},\"extra\":1"),
        format!("\"Uri\":\"x\",{uri},{f}"),
        format!("\"\\u0075ri\":\"file:///work/a.ves\",{f}"),
        format!("\"uri\":1,{f}"),
        format!("\"uri\":null,{f}"),
        format!("{uri},\"function\":7"),
        format!("{uri},\"function\":[]"),
        "\"uri\":1,\"function\":2".to_owned(),
        format!("{uri},\"function\":\"\""),
        format!("{uri},\"function\":\"{}\"", "f".repeat(1024)),
        format!("{uri},\"function\":\"{}\"", "f".repeat(1025)),
        format!("{uri},\"function\":\"{}\\u00e9\"", "f".repeat(1022)),
        format!("{uri},\"function\":\"{}\\u00e9\"", "f".repeat(1023)),
        format!("{uri},\"function\":\"a\\u0000b\""),
        format!("\"uri\":\"file:///work/missing.ves\",{f}"),
        format!("\"uri\":\"file:///work/A.ves\",{f}"),
        format!("\"uri\":\"file:///work/a.ves\\u0000\",{f}"),
        format!("\"uri\":\"file:///work/b%20c.ves\",{f}"),
        format!("\"uri\":\"file:///work/\\u00fcber.ves\",{f}"),
        format!("\"uri\":\"untitled:Untitled-1\",{f}"),
        format!("\"uri\":\"\",{f}"),
        format!("\"uri\":\"file:///work/missing.ves\",{f},\"version\":\"x\""),
        format!("\"uri\":\"file:///work/missing.ves\",{f},\"obligation\":\"no\""),
    ];
    for o in [
        "\"extraction\"",
        "\"semantic\"",
        "\"Semantic\"",
        "\"sem\\u0061ntic\"",
        "\"\"",
        "null",
        "1",
        "[\"semantic\"]",
    ] {
        members.push(format!("{uri},{f},\"obligation\":{o}"));
        members.push(format!("\"obligation\":{o},{uri},\"function\":3"));
    }
    for (u, current) in [("file:///work/a.ves", 3), ("file:///work/b%20c.ves", -7)] {
        for v in [
            current.to_string(),
            (current + 1).to_string(),
            "-0".into(),
            "0".into(),
            format!("{current}.0"),
            "1e2".into(),
            "2147483648".into(),
            "-2147483649".into(),
            "null".into(),
            format!("\"{current}\""),
            "true".into(),
        ] {
            members.push(format!("\"uri\":\"{u}\",{f},\"version\":{v}"));
            members.push(format!(
                "\"version\":{v},\"uri\":\"{u}\",{f},\"obligation\":\"semantic\""
            ));
            members.push(format!(
                "\"uri\":\"{u}\",{f},\"version\":{v},\"obligation\":\"x\""
            ));
        }
    }
    for (u, v) in [
        ("file:///work/\\u00fcber.ves", i32::MAX.to_string()),
        ("file:///work/min.ves", i32::MIN.to_string()),
        (
            "file:///work/min.ves",
            (i64::from(i32::MIN) + 1).to_string(),
        ),
        ("untitled:Untitled-1", "0".into()),
        ("untitled:Untitled-1", "-0".into()),
        ("file:///work/minus-one.ves", "-1".into()),
        ("file:///work/minus-one.ves", "1".into()),
    ] {
        members.push(format!("\"uri\":\"{u}\",{f},\"version\":{v}"));
    }
    for m in members {
        proof(Some(proof_call(&m)));
    }
    request_cases(&mut cases);
    note_cases(&mut cases);
    cases
}

/// The `PortCheck::Note` rows: every lifecycle state against the
/// notifications and parameter shapes the gate tells apart, then the
/// `didOpen`, `didChange` and `didClose` parameter readings.
fn note_cases(cases: &mut Vec<(vesper::lsp::PortCheck, String, Option<String>)>) {
    use vesper::lsp::PortCheck::Note;
    use vesper::lsp::PortState::{Exited, Running, Shutdown, Uninitialized};
    let open = |doc: &str| format!("{{\"textDocument\":{doc}}}");
    let good_open = open("{\"uri\":\"file:///a.ves\",\"version\":1,\"text\":\"fn main() {}\"}");
    let methods = [
        "exit",
        "initialized",
        "textDocument/didOpen",
        "textDocument/didChange",
        "textDocument/didClose",
        "textDocument/didSave",
        "$/cancelRequest",
        "$/setTrace",
        "",
    ];
    let shapes = [
        None,
        Some("null".to_owned()),
        Some("{}".into()),
        Some("[]".into()),
        Some(good_open.clone()),
        Some(nested(70, true, "0")),
    ];
    for state in [Uninitialized, Running, Shutdown, Exited] {
        for method in methods {
            for p in &shapes {
                cases.push((Note { state }, method.to_owned(), p.clone()));
            }
        }
    }
    let running = Note { state: Running };
    let mut push = |method: &str, p: String| {
        cases.push((running, method.to_owned(), Some(p)));
    };
    // didOpen.
    let mut docs: Vec<String> = vec![
        "1".into(),
        "null".into(),
        "[]".into(),
        "{}".into(),
        "{\"version\":1,\"text\":\"\"}".into(),
        "{\"uri\":1,\"version\":1,\"text\":\"\"}".into(),
        "{\"uri\":\"file:///a.ves\",\"text\":\"\"}".into(),
        "{\"uri\":\"file:///a.ves\",\"version\":1}".into(),
        "{\"uri\":\"file:///a.ves\",\"version\":1,\"text\":7}".into(),
        "{\"uri\":\"file:///a.ves\",\"version\":1,\"text\":null}".into(),
        "{\"version\":\"x\",\"text\":1}".into(),
        "{\"uri\":\"file:///a.ves\",\"version\":1,\"text\":\"a\\nb\\u00e9\\ud83d\\ude00\\\"\"}"
            .into(),
        "{\"\\u0075ri\":\"file:///\\u00fc.ves\",\"version\":1,\"text\":\"x\",\"extra\":[1]}".into(),
    ];
    for v in [
        "0",
        "-0",
        "-1",
        "1.0",
        "1e2",
        "2147483647",
        "2147483648",
        "-2147483648",
        "-2147483649",
        "\"1\"",
        "null",
        "true",
    ] {
        docs.push(format!(
            "{{\"uri\":\"file:///a.ves\",\"version\":{v},\"text\":\"t\"}}"
        ));
    }
    for uri in [
        "file:///w/Loom.toml",
        "Loom.toml",
        "/Loom.toml",
        "file:///w/Loom.toml/",
        "file:///w/loom.toml",
        "file:///w/Loom.tomlx",
        "file:///w/xLoom.toml",
        "untitled:Loom.toml",
        "a/b/Loom.toml",
        "",
        "/",
    ] {
        docs.push(format!(
            "{{\"uri\":\"{uri}\",\"version\":3,\"text\":\"[package]\"}}"
        ));
    }
    docs.push(format!(
        "{{\"uri\":\"file:///big.ves\",\"version\":1,\"text\":\"{}\"}}",
        "x".repeat(200_000)
    ));
    for d in &docs {
        push("textDocument/didOpen", open(d));
        push("textDocument/didClose", open(d));
    }
    push(
        "textDocument/didOpen",
        "{\"textDocument\":{\"uri\":\"a\",\"version\":1,\"text\":\"\"},\"x\":1}".into(),
    );
    push(
        "textDocument/didClose",
        "{\"uri\":\"file:///a.ves\"}".into(),
    );
    // didChange.
    let doc = "\"textDocument\":{\"uri\":\"file:///a.ves\",\"version\":2}";
    let change = |changes: &str| format!("{{{doc},\"contentChanges\":{changes}}}");
    for d in [
        "1",
        "{}",
        "{\"uri\":\"file:///a.ves\"}",
        "{\"uri\":\"file:///w/Loom.toml\",\"version\":-5}",
    ] {
        push(
            "textDocument/didChange",
            format!("{{\"textDocument\":{d},\"contentChanges\":[]}}"),
        );
    }
    push("textDocument/didChange", format!("{{{doc}}}"));
    push("textDocument/didChange", "{\"contentChanges\":[]}".into());
    for c in ["null", "{}", "1", "\"x\""] {
        push("textDocument/didChange", change(c));
    }
    let whole = "{\"text\":\"all\"}";
    for n in [0, 1, 63, 64, 65, 100] {
        push(
            "textDocument/didChange",
            change(&format!("[{}]", vec![whole; n].join(","))),
        );
    }
    push(
        "textDocument/didChange",
        change(&format!("[{},1]", vec![whole; 64].join(","))),
    );
    let pos = |l: &str, c: &str| format!("{{\"line\":{l},\"character\":{c}}}");
    let good = pos("1", "2");
    let ranged = |range: &str, rest: &str| format!("{{\"range\":{range}{rest},\"text\":\"r\"}}");
    let mut items: Vec<String> = vec![
        "1".into(),
        "[]".into(),
        "{}".into(),
        "{\"text\":1}".into(),
        "{\"text\":null}".into(),
        "{\"range\":null,\"text\":\"n\"}".into(),
        "{\"range\":null,\"rangeLength\":3,\"text\":\"n\"}".into(),
        "{\"range\":1,\"text\":\"n\"}".into(),
        "{\"range\":[],\"text\":\"n\"}".into(),
        "{\"range\":{},\"text\":\"n\"}".into(),
        format!("{{\"range\":{{\"start\":{good}}},\"text\":\"n\"}}"),
        format!("{{\"range\":{{\"end\":{good}}},\"text\":\"n\"}}"),
        format!("{{\"range\":{{\"start\":1,\"end\":{good}}},\"text\":\"n\"}}"),
        ranged(
            &format!("{{\"start\":{good},\"end\":{}}}", pos("3", "4")),
            "",
        ),
        ranged(&format!("{{\"start\":{good},\"end\":{good}}}"), ""),
        format!("{{\"range\":{{\"start\":{good},\"end\":{good}}}}}"),
        "{\"text\":\"a\\u0000b\\t\"}".into(),
    ];
    for v in [
        "0",
        "-0",
        "-1",
        "1.0",
        "1e2",
        "4294967295",
        "4294967296",
        "18446744073709551616",
        "\"1\"",
        "null",
    ] {
        items.push(ranged(
            &format!("{{\"start\":{},\"end\":{good}}}", pos(v, "0")),
            "",
        ));
        items.push(ranged(
            &format!("{{\"start\":{good},\"end\":{}}}", pos("0", v)),
            "",
        ));
        items.push(ranged(
            &format!("{{\"start\":{good},\"end\":{good}}}"),
            &format!(",\"rangeLength\":{v}"),
        ));
        items.push(format!("{{\"rangeLength\":{v},\"text\":\"x\"}}"));
    }
    items.push(ranged(
        &format!("{{\"start\":{{\"line\":1}},\"end\":{good}}}"),
        "",
    ));
    items.push(ranged(
        &format!("{{\"start\":{{\"character\":1}},\"end\":{good}}}"),
        "",
    ));
    items.push(ranged(
        &format!("{{\"start\":{{\"line\":-1}},\"end\":{good}}}"),
        ",\"rangeLength\":-1",
    ));
    for item in &items {
        push("textDocument/didChange", change(&format!("[{item}]")));
        push(
            "textDocument/didChange",
            change(&format!("[{whole},{item},{whole}]")),
        );
    }
    push(
        "textDocument/didChange",
        format!(
            "{{\"textDocument\":{{\"uri\":\"file:///w/Loom.toml\",\"version\":7}},\"contentChanges\":[{}]}}",
            items[13]
        ),
    );
}

/// The `PortCheck::Request` rows: every lifecycle state against the
/// methods and parameter shapes the gate tells apart, then `initialize`
/// capability negotiation under each auditor and background setting.
fn request_cases(cases: &mut Vec<(vesper::lsp::PortCheck, String, Option<String>)>) {
    use vesper::lsp::PortCheck::Request;
    use vesper::lsp::PortState::{Running, Shutdown, Uninitialized};
    let plain = |state| Request {
        state,
        auditor: false,
        background_ms: None,
    };
    let methods = [
        "initialize",
        "shutdown",
        "textDocument/hover",
        "textDocument/definition",
        "textDocument/documentSymbol",
        "workspace/symbol",
        "vesper/signatureSearch",
        "vesper/recoveryStatus",
        "vesper/macroPreview",
        "textDocument/formatting",
        "textDocument/codeAction",
        "textDocument/completion",
        "textDocument/inlayHint",
        "textDocument/codeLens",
        "textDocument/hove",
        "textDocument/hoverx",
        "Shutdown",
        "exit",
        "workspace/executeCommand",
        "$/cancelRequest",
        "",
        "tab\there",
    ];
    let shapes = [
        None,
        Some("null".to_owned()),
        Some("{}".into()),
        Some("[]".into()),
        Some("1".into()),
        Some("\"x\"".into()),
        Some("{\"a\":1}".into()),
        Some("{\"textDocument\":{\"uri\":\"file:///a.ves\"}}".into()),
        Some(nested(70, true, "0")),
    ];
    for state in [Uninitialized, Running, Shutdown] {
        for method in methods {
            for p in &shapes {
                cases.push((plain(state), method.to_owned(), p.clone()));
            }
        }
    }
    // `initialize` parameters.
    let mut inits: Vec<Option<String>> = vec![None];
    for p in [
        "null",
        "[]",
        "1",
        "{}",
        "{\"capabilities\":null}",
        "{\"capabilities\":[]}",
    ] {
        inits.push(Some(p.to_owned()));
    }
    let caps = |c: &str| format!("{{\"capabilities\":{c}}}");
    for b in ["true", "false", "1", "\"true\"", "null"] {
        inits.push(Some(caps(&format!(
            "{{\"textDocument\":{{\"publishDiagnostics\":{{\"relatedInformation\":{b}}}}}}}"
        ))));
        inits.push(Some(caps(&format!(
            "{{\"textDocument\":{{\"publishDiagnostics\":{{\"dataSupport\":{b}}}}}}}"
        ))));
        inits.push(Some(caps(&format!(
            "{{\"textDocument\":{{\"documentSymbol\":{{\"hierarchicalDocumentSymbolSupport\":{b}}}}}}}"
        ))));
        inits.push(Some(caps(&format!(
            "{{\"workspace\":{{\"codeLens\":{{\"refreshSupport\":{b}}}}}}}"
        ))));
    }
    for pd in ["[]", "null", "true", "[{\"relatedInformation\":true}]"] {
        inits.push(Some(caps(&format!(
            "{{\"textDocument\":{{\"publishDiagnostics\":{pd}}}}}"
        ))));
    }
    inits.push(Some(caps(
        "{\"textDocument\":[{\"publishDiagnostics\":{\"dataSupport\":true}}]}",
    )));
    inits.push(Some(caps(
        "{\"text\\u0044ocument\":{\"publishDiagnostics\":{\"dataSupport\":true,\"relatedInformation\":true}}}",
    )));
    for changes in ["true", "false", "1", "null"] {
        for literal in ["{}", "{\"a\":1}", "[]", "null", "true"] {
            inits.push(Some(caps(&format!(
                "{{\"workspace\":{{\"workspaceEdit\":{{\"documentChanges\":{changes}}}}},\
                 \"textDocument\":{{\"codeAction\":{{\"codeActionLiteralSupport\":{literal}}}}}}}"
            ))));
        }
        inits.push(Some(caps(&format!(
            "{{\"workspace\":{{\"workspaceEdit\":{{\"documentChanges\":{changes}}}}}}}"
        ))));
    }
    let everything = "{\"workspace\":{\"workspaceEdit\":{\"documentChanges\":true},\
        \"codeLens\":{\"refreshSupport\":true}},\"textDocument\":{\"publishDiagnostics\":\
        {\"relatedInformation\":true,\"dataSupport\":true},\"documentSymbol\":\
        {\"hierarchicalDocumentSymbolSupport\":true},\"codeAction\":{\"codeActionLiteralSupport\":{}}}}";
    inits.push(Some(caps(everything)));
    let options =
        |o: &str| format!("{{\"capabilities\":{everything},\"initializationOptions\":{o}}}");
    for o in [
        "null",
        "[]",
        "1",
        "{}",
        "{\"vesperLens\":null}",
        "{\"vesperLens\":[]}",
    ] {
        inits.push(Some(options(o)));
    }
    for requested in [None, Some("true"), Some("false"), Some("1"), Some("null")] {
        for ms in [
            None,
            Some("0"),
            Some("1"),
            Some("150"),
            Some("60000"),
            Some("60001"),
            Some("-1"),
            Some("-0"),
            Some("1.0"),
            Some("1e3"),
            Some("18446744073709551615"),
            Some("18446744073709551616"),
            Some("99999999999999999999999"),
            Some("\"100\""),
            Some("null"),
        ] {
            let mut members = vec![];
            if let Some(r) = requested {
                members.push(format!("\"backgroundProofs\":{r}"));
            }
            if let Some(ms) = ms {
                members.push(format!("\"debounceMs\":{ms}"));
            }
            inits.push(Some(options(&format!(
                "{{\"vesperLens\":{{{}}}}}",
                members.join(",")
            ))));
        }
    }
    inits.push(Some(options(
        "{\"vesperLens\":{\"background\\u0050roofs\":true,\"debounce\\u004ds\":7}}",
    )));
    inits.push(Some(format!(
        "{{\"capabilities\":{},\"initializationOptions\":{{}}}}",
        nested(70, false, "1")
    )));
    let lenses = [
        (false, None),
        (true, None),
        (true, Some(0)),
        (true, Some(200)),
        (true, Some(60_000)),
        (true, Some(60_001)),
        (false, Some(200)),
    ];
    for (auditor, background_ms) in lenses {
        let check = Request {
            state: Uninitialized,
            auditor,
            background_ms,
        };
        for p in &inits {
            cases.push((check, "initialize".to_owned(), p.clone()));
        }
    }
    for state in [Running, Shutdown] {
        let check = Request {
            state,
            auditor: true,
            background_ms: Some(200),
        };
        cases.push((check, "initialize".to_owned(), Some(caps(everything))));
    }
}

/// The kind word of a `PortCheck::Request` row: the kind in the low byte,
/// the state (0 uninitialized, 1 running, 2 shut down, 3 exited) in the next, an
/// auditor bit, a configured-background bit and its milliseconds in the
/// high half.
const REQUEST_KIND: u64 = 4;
/// The kind of a `PortCheck::Note` row (its state in the same byte).
const NOTE_KIND: u64 = 5;

/// A session state's code in a kind word.
fn state_code(state: vesper::lsp::PortState) -> u64 {
    match state {
        vesper::lsp::PortState::Uninitialized => 0,
        vesper::lsp::PortState::Running => 1,
        vesper::lsp::PortState::Shutdown => 2,
        vesper::lsp::PortState::Exited => 3,
    }
}
const REQUEST_STATE_SHIFT: u64 = 8;
const REQUEST_AUDITOR_BIT: u64 = 16;
const REQUEST_BACKGROUND_BIT: u64 = 17;
const REQUEST_BACKGROUND_MS_SHIFT: u64 = 32;

/// `lsp_commands`' input: the word count W, the rounds, the document and
/// check counts, the server version's start and length, three words per document (URI start and length, version)
/// and five per check (kind, method start and length, parameter start and
/// length, start `u64::MAX` for none), then the blob at byte W * 8.
fn command_checks_input(
    cases: &[(vesper::lsp::PortCheck, String, Option<String>)],
    open: &[(String, i32)],
    rounds: u64,
) -> Vec<u8> {
    use vesper::lsp::PortCheck;
    let mut blob: Vec<u8> = vec![];
    let mut words: Vec<u64> = vec![0, rounds, open.len() as u64, cases.len() as u64];
    let put = |blob: &mut Vec<u8>, s: &str| {
        let at = blob.len() as u64;
        blob.extend_from_slice(s.as_bytes());
        (at, s.len() as u64)
    };
    let (v_at, v_len) = put(&mut blob, vesper::lsp::SERVER_VERSION);
    words.extend([v_at, v_len]);
    for (uri, version) in open {
        let (at, len) = put(&mut blob, uri);
        words.extend([at, len, i64::from(*version) as u64]);
    }
    for (check, method, params) in cases {
        let kind = match check {
            PortCheck::Input => 1,
            PortCheck::Cancel => 2,
            PortCheck::Proof => 3,
            PortCheck::Note { state } => NOTE_KIND | (state_code(*state) << REQUEST_STATE_SHIFT),
            PortCheck::Request {
                state,
                auditor,
                background_ms,
            } => {
                REQUEST_KIND
                    | (state_code(*state) << REQUEST_STATE_SHIFT)
                    | (u64::from(*auditor) << REQUEST_AUDITOR_BIT)
                    | background_ms.map_or(0, |ms| {
                        (1 << REQUEST_BACKGROUND_BIT) | (ms << REQUEST_BACKGROUND_MS_SHIFT)
                    })
            }
        };
        let (m_at, m_len) = put(&mut blob, method);
        let (p_at, p_len) = match params {
            Some(p) => put(&mut blob, p),
            None => (u64::MAX, 0),
        };
        words.extend([kind, m_at, m_len, p_at, p_len]);
    }
    words[0] = words.len() as u64;
    let mut input: Vec<u8> = words.iter().flat_map(|w| w.to_le_bytes()).collect();
    input.extend_from_slice(&blob);
    input
}

type CommandValues = Vec<(vesper::lsp::PortCheck, String, Option<Value>)>;

fn command_values(cases: &[(vesper::lsp::PortCheck, String, Option<String>)]) -> CommandValues {
    cases
        .iter()
        .map(|(check, method, params)| {
            let value = params.as_ref().map(|p| {
                serde_json::from_str::<Value>(p).unwrap_or_else(|e| panic!("{e}: {p:.80}"))
            });
            (*check, method.clone(), value)
        })
        .collect()
}

/// `validate_input`, `cancel_params` and the `vesper.proofAudit` checks
/// of the session against `lsp_commands`, row for row.
#[test]
fn commands_match_rust() {
    let cases = command_cases();
    let open = command_documents();
    let rust = vesper::lsp::command_checks_for_port(&command_values(&cases), &open, 1);
    let entry = lsp().entry("lsp_commands", optimize());
    let vesper = unpack_text(&entry.words(&command_checks_input(&cases, &open, 1)));
    let rows: Vec<&str> = rust.lines().collect();
    let refused = rows.iter().filter(|r| r.starts_with("E ")).count();
    let mut kinds = std::collections::BTreeMap::<String, usize>::new();
    for r in &rows {
        let key: String = if let Some(m) = r.strip_prefix("E ") {
            m.split_once(' ')
                .map_or(m, |(_, m)| m)
                .chars()
                .take(40)
                .collect()
        } else {
            r.chars().take(1).collect()
        };
        *kinds.entry(key).or_default() += 1;
    }
    eprintln!(
        "commands: {} checks, {refused} refused, outcomes {kinds:?}",
        cases.len()
    );
    let differ: Vec<String> = rust
        .lines()
        .zip(vesper.lines())
        .enumerate()
        .filter(|(_, (r, v))| r != v)
        .map(|(i, (r, v))| format!("check {i}: rust {r:.120} vesper {v:.120}"))
        .take(20)
        .collect();
    assert!(differ.is_empty(), "{differ:#?}");
    assert!(rust == vesper, "the texts differ in length");
}

/// Rust (parameters already `serde_json::Value`s) against Vesper (one
/// tape parse per check) over `rounds` checks of each case, best of five
/// ABBA pairs, without the 2 MiB and 65,536-node cases (both sides walk
/// them in time linear in their size, which would swamp the rest).
#[test]
#[ignore]
fn commands_speed() {
    let rounds = 64;
    let cases: Vec<_> = command_cases()
        .into_iter()
        .filter(|(_, _, p)| p.as_ref().is_none_or(|p| p.len() < 4096))
        .collect();
    let open = command_documents();
    let values = command_values(&cases);
    let input = command_checks_input(&cases, &open, rounds);
    let entry = lsp().entry("lsp_commands", true);
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed()
    };
    let rust = || {
        std::hint::black_box(vesper::lsp::command_checks_for_port(&values, &open, rounds));
    };
    let vesper = || {
        std::hint::black_box(entry.words(&input));
    };
    let (mut r, mut v) = (std::time::Duration::MAX, std::time::Duration::MAX);
    for _ in 0..5 {
        r = r.min(time(&rust));
        v = v.min(time(&vesper));
        v = v.min(time(&vesper));
        r = r.min(time(&rust));
    }
    let input1 = command_checks_input(&cases, &open, 1);
    let mut v1 = std::time::Duration::MAX;
    for _ in 0..5 {
        v1 = v1.min(time(&|| {
            std::hint::black_box(entry.words(&input1));
        }));
    }
    for kind in ["Input", "Cancel", "Proof", "Request", "Note"] {
        let sub: Vec<_> = cases
            .iter()
            .filter(|c| format!("{:?}", c.0).starts_with(kind))
            .cloned()
            .collect();
        let sub_values = command_values(&sub);
        let sub_input = command_checks_input(&sub, &open, rounds);
        let (mut a, mut b) = (std::time::Duration::MAX, std::time::Duration::MAX);
        for _ in 0..5 {
            a = a.min(time(&|| {
                std::hint::black_box(vesper::lsp::command_checks_for_port(
                    &sub_values,
                    &open,
                    rounds,
                ));
            }));
            b = b.min(time(&|| {
                std::hint::black_box(entry.words(&sub_input));
            }));
        }
        let per = (sub.len() as u32) * (rounds as u32);
        eprintln!(
            "commands {kind} ({} checks): rust {:?} vesper {:?} per check, ratio {:.2}",
            sub.len(),
            a / per,
            b / per,
            b.as_secs_f64() / a.as_secs_f64()
        );
    }
    let per = (cases.len() as u32) * (rounds as u32);
    eprintln!(
        "commands ({} checks x {rounds}): rust {:?} vesper {:?} per check, ratio {:.2}",
        cases.len(),
        r / per,
        v / per,
        v.as_secs_f64() / r.as_secs_f64()
    );
}

// ------------------------------------------------------------------ server

/// The session behind the Vesper loop's engine seam (`hc_lsp_engine_*`) in this test: a
/// `vesper::lsp::Engine`, what its last frame wrote, how it ended and its
/// error text.
struct HostEngine {
    engine: vesper::lsp::Engine,
    frames: Vec<u8>,
    exit: vesper::lsp::EngineExit,
    error: Vec<u8>,
}

thread_local! {
    static HOST_ENGINE: std::cell::RefCell<Option<HostEngine>> =
        const { std::cell::RefCell::new(None) };
}

/// `lsp_engine_exit`'s answers (lib.ves of @vesper/lsp-server).
const ENGINE_CONTINUE: u64 = 0;
const ENGINE_CLEAN: u64 = 1;
const ENGINE_UNCLEAN: u64 = 2;
const ENGINE_FAILED: u64 = 3;

/// `hc_lsp_engine_start`'s answer for a session that started.
const ENGINE_STARTED: u64 = 0;

fn with_engine<T>(f: impl FnOnce(&mut HostEngine) -> T) -> T {
    HOST_ENGINE.with(|cell| f(cell.borrow_mut().as_mut().expect("an engine")))
}

/// Copy-out: copies `data` when `buf` holds it, and returns its length.
///
/// # Safety
/// `buf` is a writable slice of `len` bytes.
unsafe fn copy_out(data: &[u8], buf: *mut u8, len: usize) -> u64 {
    if data.len() <= len && !buf.is_null() && !data.is_empty() {
        // SAFETY: `buf` holds `len >= data.len()` bytes.
        unsafe { std::ptr::copy_nonoverlapping(data.as_ptr(), buf, data.len()) };
    }
    data.len() as u64
}

/// # Safety
/// `body` is a readable slice of `len` bytes.
unsafe extern "C" fn lsp_engine_frame(body: *const u8, len: usize) -> u64 {
    // SAFETY: the `.vsys` contract lends the body.
    let body = unsafe { std::slice::from_raw_parts(body, len) };
    with_engine(|h| {
        let (frames, exit, error) = h.engine.frame(body);
        h.frames = frames;
        h.exit = exit;
        h.error = error.into_bytes();
        h.frames.len() as u64
    })
}

/// # Safety
/// `buf` is a writable slice of `len` bytes.
unsafe extern "C" fn lsp_engine_take(buf: *mut u8, len: usize) -> u64 {
    // SAFETY: as `copy_out` requires.
    with_engine(|h| unsafe { copy_out(&h.frames, buf, len) })
}

extern "C" fn lsp_engine_exit() -> u64 {
    with_engine(|h| match h.exit {
        vesper::lsp::EngineExit::Continue => ENGINE_CONTINUE,
        vesper::lsp::EngineExit::Clean => ENGINE_CLEAN,
        vesper::lsp::EngineExit::Unclean => ENGINE_UNCLEAN,
        vesper::lsp::EngineExit::Failed => ENGINE_FAILED,
    })
}

/// # Safety
/// `buf` is a writable slice of `len` bytes.
unsafe extern "C" fn lsp_engine_error(buf: *mut u8, len: usize) -> u64 {
    // SAFETY: as `copy_out` requires.
    with_engine(|h| unsafe { copy_out(&h.error, buf, len) })
}

/// A byte slice of the C glue's `(pointer, length)` pair; an empty slice may
/// carry a null pointer.
///
/// # Safety
///
/// `data` must address `len` readable bytes when `len` is not 0.
unsafe fn c_bytes<'a>(data: *const u8, len: usize) -> &'a [u8] {
    if len == 0 {
        &[]
    } else {
        // SAFETY: as the function requires.
        unsafe { std::slice::from_raw_parts(data, len) }
    }
}

/// `vesper_blake3_hash` of @vesper-std/hash-sys's C glue, which formatting
/// reaches through @vesper/fmt once the Vesper session links @vesper/lsp-format.
unsafe extern "C" fn blake3_hash(data: *const u8, len: usize, out: *mut u8, out_len: usize) {
    // SAFETY: the JIT passes live slices of the stated lengths.
    let (data, out) = unsafe {
        (
            c_bytes(data, len),
            std::slice::from_raw_parts_mut(out, out_len),
        )
    };
    blake3::Hasher::new().update(data).finalize_xof().fill(out);
}

/// `vesper_blake3_new`: a heap hasher.
extern "C" fn blake3_new() -> *mut blake3::Hasher {
    Box::into_raw(Box::new(blake3::Hasher::new()))
}

/// `vesper_blake3_new_keyed`: null unless the key is 32 bytes.
unsafe extern "C" fn blake3_new_keyed(key: *const u8, len: usize) -> *mut blake3::Hasher {
    // SAFETY: the JIT passes a live slice of the stated length.
    let key: Result<[u8; blake3::KEY_LEN], _> = unsafe { c_bytes(key, len) }.try_into();
    match key {
        Ok(key) => Box::into_raw(Box::new(blake3::Hasher::new_keyed(&key))),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `vesper_blake3_new_derive_key`: null unless the context is UTF-8.
unsafe extern "C" fn blake3_new_derive_key(context: *const u8, len: usize) -> *mut blake3::Hasher {
    // SAFETY: the JIT passes a live slice of the stated length.
    match std::str::from_utf8(unsafe { c_bytes(context, len) }) {
        Ok(context) => Box::into_raw(Box::new(blake3::Hasher::new_derive_key(context))),
        Err(_) => std::ptr::null_mut(),
    }
}

/// `vesper_blake3_update`.
unsafe extern "C" fn blake3_update(h: *mut blake3::Hasher, data: *const u8, len: usize) {
    // SAFETY: `h` is a live hasher of `blake3_new` and the slice is live.
    unsafe { (*h).update(c_bytes(data, len)) };
}

/// `vesper_blake3_finalize`.
unsafe extern "C" fn blake3_finalize(h: *const blake3::Hasher, out: *mut u8, out_len: usize) {
    // SAFETY: `h` is a live hasher and `out` addresses `out_len` bytes.
    unsafe {
        (*h).finalize_xof()
            .fill(std::slice::from_raw_parts_mut(out, out_len))
    };
}

/// `vesper_blake3_free`.
unsafe extern "C" fn blake3_free(h: *mut blake3::Hasher) {
    // SAFETY: `h` is a live hasher the loop frees once.
    drop(unsafe { Box::from_raw(h) });
}

/// `vesper_blake3_derive_key_hash`: 0 (writing nothing) unless the context is
/// UTF-8, else 1.
unsafe extern "C" fn blake3_derive_key_hash(
    context: *const u8,
    context_len: usize,
    data: *const u8,
    len: usize,
    out: *mut u8,
    out_len: usize,
) -> u32 {
    // SAFETY: the JIT passes live slices of the stated lengths.
    let (context, data, out) = unsafe {
        (
            c_bytes(context, context_len),
            c_bytes(data, len),
            std::slice::from_raw_parts_mut(out, out_len),
        )
    };
    let Ok(context) = std::str::from_utf8(context) else {
        return 0;
    };
    blake3::Hasher::new_derive_key(context)
        .update(data)
        .finalize_xof()
        .fill(out);
    1
}

/// A command engine of `HybridCommands` that the LSP loop never calls.
extern "C" fn not_the_loop() -> u64 {
    panic!("the LSP loop called a command engine")
}

/// The host engine is installed before the loop starts.
extern "C" fn lsp_engine_start() -> u64 {
    ENGINE_STARTED
}

extern "C" fn lsp_engine_deadline() -> i64 {
    with_engine(|h| h.engine.deadline())
}

extern "C" fn lsp_engine_tick() -> u64 {
    with_engine(|h| {
        let (frames, exit, error) = h.engine.tick();
        h.frames = frames;
        h.exit = exit;
        h.error = error.into_bytes();
        h.frames.len() as u64
    })
}

/// The server's Lens configuration on both sides: no auditor, so no
/// background proof runs (the loop arms no timers yet).
fn server_config() -> vesper::lsp::LensConfig {
    vesper::lsp::LensConfig {
        auditor: None,
        background: None,
        ..vesper::lsp::LensConfig::default()
    }
}

/// `lsp_server_run` of @vesper/lsp-server, bound to the host engine.
fn server_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| server_function("lsp_server_run"))
}

/// `lsp_session_run` of @vesper/lsp-server: the Vesper session (#6625), with
/// the publish seam answering as @vesper/cli's override does.
fn session_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| native_function("lsp_session_run"))
}

/// `lsp_server_live` of @vesper/lsp-server, bound to the host engine.
fn live_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| server_function("lsp_server_live"))
}

/// `lsp_server_live` of the loop with the Vesper publish seam: the live
/// session's entry (#6625).
fn native_live_entry() -> &'static Entry {
    static ENTRY: OnceLock<Entry> = OnceLock::new();
    ENTRY.get_or_init(|| native_function("lsp_server_live"))
}

/// The loop with the publish seam of @vesper/cli's override of
/// @vesper/driver-engines (stage2-override), which the Rust loader never
/// reads: the loop's package and @vesper/driver-engines are copied beside
/// each other, the seam's stub in the copy replaced by the override's
/// function and @vesper/lsp-session added to its dependencies.
fn native_root() -> &'static std::path::Path {
    static ROOT: OnceLock<std::path::PathBuf> = OnceLock::new();
    ROOT.get_or_init(|| {
        let root = std::env::temp_dir().join(format!("vesper-lsp-native-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let engines = root.join("driver-engines");
        copy_package(
            &repo().join("packages/vesper-lsp-server"),
            &root.join("lsp-server"),
            Some(("@vesper/driver-engines", &engines)),
        );
        copy_package(
            &repo().join("packages/vesper-driver-engines"),
            &engines,
            None,
        );
        let over = std::fs::read_to_string(repo().join(OVERRIDE_ENGINES)).unwrap();
        let path = engines.join("src/engines.ves");
        let mut patched = std::fs::read_to_string(&path).unwrap();
        for seam_fn in SEAM_FNS {
            let seam = &over[over.find(seam_fn).expect("the override's seam")..];
            let seam = &seam[..seam.find("\n}\n").unwrap() + "\n}\n".len()];
            let from = patched.find(seam_fn).expect("the stub's seam");
            let to = from + patched[from..].find("\n}\n").unwrap() + "\n}\n".len();
            patched = format!("{}{seam}{}", &patched[..from], &patched[to..]);
        }
        let patched = format!("use @vesper/lsp-session::{{{SEAM_IMPORTS}}};\n{patched}");
        std::fs::write(&path, patched).unwrap();
        let manifest = engines.join("Loom.toml");
        let mut text = std::fs::read_to_string(&manifest).unwrap();
        text.push_str(&format!(
            "\"@vesper/lsp-session\" = {{ version = \"^0.1\", path = {:?} }}\n",
            repo().join("packages/vesper-lsp-session")
        ));
        std::fs::write(&manifest, text).unwrap();
        root
    })
}

/// The override of the engines module and the seam's signature line.
const OVERRIDE_ENGINES: &str =
    "packages/vesper-cli/stage2-override/@vesper/driver-engines/engines.ves";
/// The seams the override answers from @vesper/lsp-session: their signature
/// lines, and the names the override imports for them.
const SEAM_FNS: [&str; 2] = [
    "pub fn lsp_publish_diagnostics(",
    "pub fn lsp_session_request(",
];
const SEAM_IMPORTS: &str = "publish_diagnostics, session_request";

/// Copy the package at `from` to `to`, its manifest's dependency paths made
/// absolute, and the dependency `replaced` pointed at another directory.
fn copy_package(
    from: &std::path::Path,
    to: &std::path::Path,
    replaced: Option<(&str, &std::path::Path)>,
) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let (source, target) = (entry.path(), to.join(entry.file_name()));
        if source.is_dir() {
            copy_package(&source, &target, replaced);
        } else if entry.file_name() == "Loom.toml" {
            let text = std::fs::read_to_string(&source).unwrap();
            let text: Vec<String> = text
                .lines()
                .map(|line| match line.split_once("path = \"") {
                    Some((head, rest)) => {
                        let (relative, tail) = rest.split_once('"').unwrap();
                        let dir = match replaced {
                            Some((name, dir)) if head.contains(name) => dir.to_path_buf(),
                            _ => from.join(relative).canonicalize().unwrap(),
                        };
                        format!("{head}path = {:?}{tail}", dir)
                    }
                    None => line.to_string(),
                })
                .collect();
            std::fs::write(&target, text.join("\n") + "\n").unwrap();
        } else {
            std::fs::copy(&source, &target).unwrap();
        }
    }
}

fn native_function(name: &str) -> Entry {
    server_function_in(&native_root().join("lsp-server"), name)
}

fn server_function(name: &str) -> Entry {
    server_function_in(&repo().join("packages/vesper-lsp-server"), name)
}

fn server_function_in(package: &std::path::Path, name: &str) -> Entry {
    let assembled = vesper::packages::load(package).unwrap();
    assert!(assembled.ok(), "{:?}", assembled.diagnostics);
    let imports = assembled.imports(None).unwrap();
    let checked = vesper::ffi_lowering::check_module(&assembled.module, &imports)
        .unwrap_or_else(|e| panic!("{e}"));
    let mut symbols: Vec<(&str, *const u8)> = vec![
        ("hc_lsp_engine_start", lsp_engine_start as *const u8),
        ("hc_lsp_engine_frame", lsp_engine_frame as *const u8),
        ("hc_lsp_engine_take", lsp_engine_take as *const u8),
        ("hc_lsp_engine_exit", lsp_engine_exit as *const u8),
        ("hc_lsp_engine_error", lsp_engine_error as *const u8),
        ("hc_lsp_engine_deadline", lsp_engine_deadline as *const u8),
        ("hc_lsp_engine_tick", lsp_engine_tick as *const u8),
        ("vesper_blake3_hash", blake3_hash as *const u8),
        ("vesper_blake3_new", blake3_new as *const u8),
        ("vesper_blake3_new_keyed", blake3_new_keyed as *const u8),
        (
            "vesper_blake3_new_derive_key",
            blake3_new_derive_key as *const u8,
        ),
        ("vesper_blake3_update", blake3_update as *const u8),
        ("vesper_blake3_finalize", blake3_finalize as *const u8),
        ("vesper_blake3_free", blake3_free as *const u8),
        (
            "vesper_blake3_derive_key_hash",
            blake3_derive_key_hash as *const u8,
        ),
    ];
    // The rest of the `HybridCommands` import: command engines the loop
    // never calls.
    let vsys =
        std::fs::read_to_string(repo().join("packages/vesper-driver-engines/commands-linux.vsys"))
            .unwrap();
    let others: Vec<String> = vsys
        .lines()
        .filter_map(|l| l.trim().strip_prefix("fn hc_"))
        .filter_map(|l| l.split('(').next())
        .map(|name| format!("hc_{name}"))
        .filter(|name| !symbols.iter().any(|(bound, _)| bound == name))
        .collect();
    // The client's streams go through @vesper-std/fs and process (part
    // 16a), bound to the C library's own functions.
    let std = std_io_support::symbols();
    symbols.extend(std.iter().copied());
    symbols.extend(
        others
            .iter()
            .map(|name| (name.as_str(), not_the_loop as *const u8)),
    );
    // Engine-command dependencies (the driver, and Cranelift for WCSD)
    // import more libraries; the loop calls none of them either.
    let mut unbound: Vec<String> = checked
        .calls()
        .iter()
        .map(|call| call.symbol.clone())
        .filter(|name| !symbols.iter().any(|(bound, _)| bound == name))
        .collect();
    unbound.sort();
    unbound.dedup();
    symbols.extend(
        unbound
            .iter()
            .map(|name| (name.as_str(), not_the_loop as *const u8)),
    );
    Entry(
        checked
            .word_function(name, &symbols, optimize())
            .unwrap_or_else(|e| panic!("{e}")),
    )
}

/// Rust's `serve_with` over `stream`: the bytes written and the result.
fn rust_server(stream: &[u8]) -> (Vec<u8>, Result<(), String>) {
    let mut out = Vec::new();
    let result = vesper::lsp::serve_with(
        std::io::Cursor::new(stream.to_vec()),
        &mut out,
        server_config(),
    );
    (out, result)
}

/// The Vesper loop over `stream`, with a fresh Rust session behind it.
fn vesper_server(stream: &[u8]) -> (Vec<u8>, Result<(), String>) {
    host_engine();
    let answer = run_stream(server_entry(), stream);
    HOST_ENGINE.with(|cell| *cell.borrow_mut() = None);
    answer
}

/// The Vesper session over `stream`: no Rust session behind it.
fn vesper_session(stream: &[u8]) -> (Vec<u8>, Result<(), String>) {
    run_stream(session_entry(), stream)
}

/// A task of the loop that takes the limits and the client's byte stream:
/// the bytes written and the result.
fn run_stream(entry: &Entry, stream: &[u8]) -> (Vec<u8>, Result<(), String>) {
    let mut input = Vec::new();
    limit_words(&mut input, ProtocolLimits::default());
    input.extend_from_slice(stream);
    let words = entry.words(&input);
    let out_len = words[1] as usize;
    let out_words = out_len.div_ceil(8);
    let mut out = Vec::new();
    for w in &words[2..2 + out_words] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out.truncate(out_len);
    let error = unpack_text(&words[2 + out_words..]);
    let result = if words[0] == 0 { Ok(()) } else { Err(error) };
    (out, result)
}

/// Install a fresh Rust session as the host engine.
fn host_engine() {
    host_engine_with(server_config());
}

fn host_engine_with(config: vesper::lsp::LensConfig) {
    let engine = vesper::lsp::Engine::new(config).unwrap();
    HOST_ENGINE.with(|cell| {
        *cell.borrow_mut() = Some(HostEngine {
            engine,
            frames: Vec::new(),
            exit: vesper::lsp::EngineExit::Continue,
            error: Vec::new(),
        })
    });
}

/// The most the live loop reads at a time in the differentials: a pipe's
/// buffer, as `vesper lsp` reads.
const LIVE_READ_MAX: usize = 65536;

/// A pipe end as the live loop's `Client` names it: a descriptor, or a
/// `HANDLE` on Windows.
#[cfg(unix)]
fn raw_stream(end: &impl std::os::fd::AsRawFd) -> u64 {
    end.as_raw_fd() as u64
}

#[cfg(windows)]
fn raw_stream(end: &impl std::os::windows::io::AsRawHandle) -> u64 {
    end.as_raw_handle() as u64
}

/// The live Vesper loop as its client: `parts` go down a pipe, an empty
/// part a pause of `PAUSE`, and the loop reads them in `chunk`-byte reads
/// (every other read waiting out a deadline of 0 instead when `ticks`),
/// writing its frames to another pipe. The frames and the result.
fn vesper_client(parts: Vec<Vec<u8>>, chunk: usize, ticks: bool) -> (Vec<u8>, Result<(), String>) {
    vesper_client_with(parts, chunk, ticks, false)
}

/// `vesper_client`, over the Vesper session instead of the Rust one when
/// `native`.
fn vesper_client_with(
    parts: Vec<Vec<u8>>,
    chunk: usize,
    ticks: bool,
    native: bool,
) -> (Vec<u8>, Result<(), String>) {
    // Compile the loop first, so a pause starts once it is reading.
    let entry = if native {
        native_live_entry()
    } else {
        live_entry()
    };
    let (input_rd, mut input_wr) = std::io::pipe().unwrap();
    let (mut output_rd, output_wr) = std::io::pipe().unwrap();
    let feeder = std::thread::spawn(move || {
        for part in parts {
            if part.is_empty() {
                std::thread::sleep(PAUSE);
            } else if std::io::Write::write_all(&mut input_wr, &part).is_err() {
                // The loop stopped reading.
                return;
            }
        }
    });
    let drain = std::thread::spawn(move || {
        let mut out = Vec::new();
        std::io::Read::read_to_end(&mut output_rd, &mut out).unwrap();
        out
    });
    let mut input = Vec::new();
    limit_words(&mut input, ProtocolLimits::default());
    for word in [
        raw_stream(&input_rd),
        raw_stream(&output_wr),
        chunk.min(LIVE_READ_MAX) as u64,
        u64::from(ticks),
        u64::from(native),
    ] {
        input.extend_from_slice(&word.to_le_bytes());
    }
    let words = entry.words(&input);
    HOST_ENGINE.with(|cell| *cell.borrow_mut() = None);
    drop(input_rd);
    drop(output_wr);
    feeder.join().unwrap();
    let out = drain.join().unwrap();
    let error = unpack_text(&words[1..]);
    let result = if words[0] == 0 { Ok(()) } else { Err(error) };
    (out, result)
}

/// The live Vesper loop over `stream`, read in `chunk`-byte pieces (every
/// other read waiting out a deadline of 0 instead when `ticks`).
fn vesper_live(stream: &[u8], chunk: usize, ticks: bool) -> (Vec<u8>, Result<(), String>) {
    host_engine();
    vesper_client(vec![stream.to_vec()], chunk, ticks)
}

/// How long a pause in a timed session lasts: far past its debounce delay
/// and the background run it starts.
const PAUSE: std::time::Duration = std::time::Duration::from_millis(1500);

/// A client stream for Rust's `serve_with` that pauses for `PAUSE` between
/// its parts.
#[cfg(unix)]
struct PausedReader {
    parts: std::collections::VecDeque<Vec<u8>>,
    at: usize,
}

#[cfg(unix)]
impl std::io::Read for PausedReader {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let n = std::io::BufRead::fill_buf(self)?.len().min(buf.len());
        buf[..n].copy_from_slice(&self.parts[0][self.at..self.at + n]);
        std::io::BufRead::consume(self, n);
        Ok(n)
    }
}

#[cfg(unix)]
impl std::io::BufRead for PausedReader {
    fn fill_buf(&mut self) -> std::io::Result<&[u8]> {
        while self.parts.front().is_some_and(|p| self.at >= p.len()) {
            if self.parts.pop_front().is_some_and(|p| p.is_empty()) {
                std::thread::sleep(PAUSE);
            }
            self.at = 0;
        }
        Ok(self.parts.front().map_or(&[], |p| &p[self.at..]))
    }
    fn consume(&mut self, n: usize) {
        self.at += n;
    }
}

/// Background runs need a Lean launcher and an auditor; the system's
/// `false` stands in for both, so every run fails the same way.
#[cfg(unix)]
fn timed_config() -> vesper::lsp::LensConfig {
    let stand_in = "/bin/false";
    vesper::lsp::LensConfig {
        lean: stand_in.into(),
        auditor: Some(stand_in.into()),
        cache: None,
        background: None,
        ..vesper::lsp::LensConfig::default()
    }
}

/// A session with background proof runs on, pausing after the document
/// opens so its debounce timer fires and its run finishes.
#[cfg(unix)]
fn timed_parts() -> Vec<Vec<u8>> {
    let uri = "file:///work/timed.ves";
    let source = "fn inc(x: i64) -> i64 eff [Fail[ArithOverflow]] {\n    if x < 100 {\n        x + 1\n    } else {\n        0\n    }\n}\n";
    let mut shutdown = srv_request(json!(99), "shutdown", Value::Null);
    shutdown.extend(notify("exit", Value::Null));
    vec![
        [
            srv_request(
                json!(1),
                "initialize",
                json!({"capabilities":{},"initializationOptions":{"vesperLens":{"backgroundProofs":true,"debounceMs":0}}}),
            ),
            notify("initialized", json!({})),
            did_open(uri, source),
        ]
        .concat(),
        Vec::new(),
        shutdown,
    ]
}

/// A request frame.
fn srv_request(id: Value, method: &str, params: Value) -> Vec<u8> {
    message(json!({"jsonrpc":"2.0","id":id,"method":method}), params)
}

/// A notification frame.
fn notify(method: &str, params: Value) -> Vec<u8> {
    message(json!({"jsonrpc":"2.0","method":method}), params)
}

/// A message frame, without `params` when they are null (a null `params`
/// is a refused envelope, which Rust answers from its reader thread, out of
/// order with the session's answers).
fn message(mut envelope: Value, params: Value) -> Vec<u8> {
    if !params.is_null() {
        envelope["params"] = params;
    }
    frame(envelope.to_string().as_bytes())
}

fn did_open(uri: &str, text: &str) -> Vec<u8> {
    notify(
        "textDocument/didOpen",
        json!({"textDocument":{"uri":uri,"languageId":"vesper","version":1,"text":text}}),
    )
}

fn srv_initialize(capabilities: Value) -> Vec<u8> {
    srv_request(json!(1), "initialize", json!({"capabilities":capabilities}))
}

/// Run with the compiler and its sibling vesper-bench installed together.
/// The native loop must authorize the snapshot before the runner sees it.
#[test]
#[ignore = "requires VESPER_LENS_COMPILER pointing at a bench-capable vesper"]
fn native_benchmark_lens_runs_checked_snapshot() {
    // As in check_harness, allow for deep checks of the assembled package.
    const CHECK_STACK_BYTES: usize = 256 << 20;
    std::thread::Builder::new()
        .stack_size(CHECK_STACK_BYTES)
        .spawn(check_native_benchmark)
        .unwrap()
        .join()
        .unwrap();
}

fn check_native_benchmark() {
    const COMMAND: &str = "vesper.runBenchmark";
    let compiler = std::env::var_os("VESPER_LENS_COMPILER").unwrap();
    assert!(std::path::Path::new(&compiler).is_absolute());
    let uri = "untitled:kernel.ves";
    let source = "fn kernel()->u64{42}";
    let lenses = json!({"textDocument":{"uri":uri}});
    let params =
        json!({"command":COMMAND,"arguments":[{"uri":uri,"version":1,"function":"kernel"}]});
    let mut stale = params.clone();
    stale["arguments"][0]["version"] = json!(0);
    let stream = [
        srv_initialize(json!({"workspace":{"codeLens":{"refreshSupport":true}}})),
        notify("initialized", json!({})),
        did_open(uri, source),
        srv_request(json!(2), "textDocument/codeLens", lenses.clone()),
        srv_request(json!(3), "workspace/executeCommand", stale),
        srv_request(json!(4), "workspace/executeCommand", params.clone()),
        srv_request(json!(5), "textDocument/codeLens", lenses),
        srv_request(json!(6), "shutdown", Value::Null),
        notify("exit", Value::Null),
    ]
    .concat();
    let (out, status) = vesper_client_with(vec![stream], LIVE_READ_MAX, false, true);
    status.unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&out)));
    let mut cursor = std::io::Cursor::new(out);
    let mut replies = Vec::new();
    while let Some(body) = vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default()).unwrap() {
        replies.push(serde_json::from_slice::<Value>(&body).unwrap());
    }
    let response = |id: i64| replies.iter().find(|r| r["id"] == id).unwrap();
    let lens = |id| {
        &response(id)["result"]
            .as_array()
            .unwrap()
            .iter()
            .find(|l| l["command"]["command"] == COMMAND)
            .unwrap()["command"]
    };
    assert_eq!(lens(2)["arguments"], params["arguments"]);
    assert_eq!(lens(2)["title"], "Run benchmark");
    assert_eq!(response(3)["error"]["code"], -32801);
    let report = &response(4)["result"];
    assert_eq!(report["status"], "measured", "{report}");
    assert_eq!(
        report["candidate"]["source_blake3"],
        blake3::hash(source.as_bytes()).to_hex().as_str()
    );
    assert_eq!(report["signed_rank"]["gate"], "none");
    assert!(
        replies
            .iter()
            .any(|r| r["method"] == "workspace/codeLens/refresh")
    );
    assert!(
        lens(5)["title"]
            .as_str()
            .unwrap()
            .ends_with(" ns/op (rerun)")
    );
}

/// Scripted client sessions: the lifecycle, gate refusals, refused bodies,
/// framing errors, documents and the handlers the session answers. Ids are
/// unique within a session: Rust refuses an id still pending, which only
/// its read-ahead can see. Refused
/// bodies only open a session: Rust answers them from its reader thread,
/// so after other work their order against the session's answers is a
/// race.
fn server_sessions() -> Vec<(&'static str, Vec<u8>)> {
    let source =
        "fn add(a: i64, b: i64) -> i64 {\n    a + b\n}\n\nfn main() -> i64 {\n    add(1, 2)\n}\n";
    let broken = "fn main( -> {\n";
    // A program the checker accepts: `source`'s `a + b` needs `Fail[ArithOverflow]`.
    let clean = "fn add(a: i64, b: i64) -> i64 {\n    wrapping_add(a, b)\n}\n\nfn main() -> i64 {\n    add(1, 2)\n}\n";
    let uri = "file:///work/main.ves";
    let caps = json!({
        "textDocument":{"publishDiagnostics":{"relatedInformation":true},
            "documentSymbol":{"hierarchicalDocumentSymbolSupport":true},
            "codeAction":{"codeActionLiteralSupport":{}}},
        "workspace":{"workspaceEdit":{"documentChanges":true}}
    });
    let position = |line: u32, character: u32| json!({"textDocument":{"uri":uri},"position":{"line":line,"character":character}});
    let shutdown_exit = || {
        let mut v = srv_request(json!(99), "shutdown", Value::Null);
        v.extend(notify("exit", Value::Null));
        v
    };
    let session = |parts: Vec<Vec<u8>>| parts.concat();
    vec![
        ("empty", vec![]),
        (
            "lifecycle",
            session(vec![
                srv_initialize(caps.clone()),
                notify("initialized", json!({})),
                shutdown_exit(),
            ]),
        ),
        (
            "before initialize",
            session(vec![
                srv_request(json!(11), "textDocument/hover", position(0, 0)),
                notify("textDocument/didOpen", json!({})),
                srv_request(json!("s"), "shutdown", Value::Null),
                srv_request(json!(12), "workspace/executeCommand", json!({})),
                srv_initialize(json!({})),
                srv_request(json!(2), "initialize", json!({"capabilities":{}})),
                shutdown_exit(),
            ]),
        ),
        (
            "refused bodies first",
            session(vec![
                frame(b"{not json"),
                frame(b"[]"),
                frame(b"{\"jsonrpc\":\"1.0\",\"id\":1,\"method\":\"x\"}"),
                frame(b"\xff\xfe"),
                srv_initialize(json!({})),
                shutdown_exit(),
            ]),
        ),
        (
            "gate refusals",
            session(vec![
                srv_initialize(json!({})),
                srv_request(json!(2), "textDocument/unknown", json!({})),
                srv_request(json!(3), "textDocument/hover", json!([])),
                srv_request(json!(5), "shutdown", json!({"x":1})),
                srv_request(
                    json!(6),
                    "workspace/executeCommand",
                    json!({"command":"vesper.proofAudit","arguments":[]}),
                ),
                notify("textDocument/didOpen", json!({"textDocument":{"uri":1}})),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":2},"contentChanges":{}}),
                ),
                notify("textDocument/didClose", json!({})),
                notify("$/setTrace", json!({"value":"off"})),
                shutdown_exit(),
            ]),
        ),
        (
            "documents and handlers",
            session(vec![
                srv_initialize(caps.clone()),
                notify("initialized", json!({})),
                did_open(uri, source),
                srv_request(json!(2), "textDocument/hover", position(5, 4)),
                srv_request(json!(3), "textDocument/definition", position(5, 4)),
                srv_request(
                    json!(4),
                    "textDocument/documentSymbol",
                    json!({"textDocument":{"uri":uri}}),
                ),
                srv_request(json!(5), "workspace/symbol", json!({"query":"add"})),
                srv_request(
                    json!(6),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}}),
                ),
                srv_request(json!(7), "textDocument/completion", position(5, 4)),
                srv_request(
                    json!(8),
                    "textDocument/inlayHint",
                    json!({"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":0},"end":{"line":7,"character":0}}}),
                ),
                srv_request(
                    json!(9),
                    "textDocument/codeLens",
                    json!({"textDocument":{"uri":uri}}),
                ),
                srv_request(
                    json!(10),
                    "vesper/recoveryStatus",
                    json!({"textDocument":{"uri":uri}}),
                ),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":broken}]}),
                ),
                srv_request(json!(11), "textDocument/hover", position(0, 3)),
                srv_request(
                    json!(12),
                    "textDocument/codeAction",
                    json!({"textDocument":{"uri":uri},"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":1}},"context":{"diagnostics":[]}}),
                ),
                notify("textDocument/didClose", json!({"textDocument":{"uri":uri}})),
                srv_request(json!(13), "textDocument/hover", position(0, 0)),
                shutdown_exit(),
            ]),
        ),
        (
            "formatting",
            session(vec![
                srv_initialize(caps.clone()),
                notify("initialized", json!({})),
                did_open(uri, "fn main( )->i64{  0 }\n"),
                srv_request(
                    json!(2),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":uri},"options":{"tabSize":4,"insertSpaces":true}}),
                ),
                srv_request(
                    json!(3),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":"file:///work/other.ves"}}),
                ),
                srv_request(json!(4), "textDocument/formatting", json!({})),
                srv_request(
                    json!(5),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":7}}),
                ),
                notify("textDocument/didClose", json!({"textDocument":{"uri":uri}})),
                srv_request(
                    json!(6),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":uri}}),
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "rejected buffer",
            session(vec![
                srv_initialize(caps.clone()),
                notify("initialized", json!({})),
                did_open(uri, "fn main() -> i64 {\n    missing\n}\n"),
                srv_request(
                    json!(2),
                    "textDocument/documentSymbol",
                    json!({"textDocument":{"uri":uri}}),
                ),
                srv_request(json!(3), "textDocument/definition", position(1, 6)),
                srv_request(
                    json!(4),
                    "textDocument/definition",
                    json!({"textDocument":{"uri":uri},"position":{"line":-1,"character":0}}),
                ),
                srv_request(json!(5), "workspace/symbol", json!({"query":"main"})),
                srv_request(json!(6), "workspace/symbol", json!({"query":9})),
                srv_request(
                    json!(7),
                    "textDocument/formatting",
                    json!({"textDocument":{"uri":uri}}),
                ),
                did_open("file:///work/second.ves", clean),
                srv_request(json!(8), "workspace/symbol", json!({"query":"add"})),
                notify("textDocument/didClose", json!({"textDocument":{"uri":uri}})),
                srv_request(json!(9), "workspace/symbol", json!({"query":"add"})),
                srv_request(
                    json!(10),
                    "textDocument/documentSymbol",
                    json!({"textDocument":{"uri":uri}}),
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "manifest",
            session(vec![
                srv_initialize(json!({})),
                did_open(
                    "file:///work/Loom.toml",
                    "[package]\nname = \"@x/y\"\nversion = \"0.1.0\"\n",
                ),
                notify(
                    "textDocument/didClose",
                    json!({"textDocument":{"uri":"file:///work/Loom.toml"}}),
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "cancel and responses",
            session(vec![
                srv_initialize(json!({})),
                // Only ids no request holds: Rust cancels a request still
                // queued behind its reader, which the loop never has.
                notify("$/cancelRequest", json!({"id":555})),
                notify("$/cancelRequest", json!({"id":"nope"})),
                notify("$/cancelRequest", json!({})),
                frame(
                    json!({"jsonrpc":"2.0","id":7,"result":null})
                        .to_string()
                        .as_bytes(),
                ),
                srv_request(json!("str\u{e9}id"), "textDocument/hover", json!({})),
                shutdown_exit(),
            ]),
        ),
        (
            "exit before shutdown",
            session(vec![srv_initialize(json!({})), notify("exit", Value::Null)]),
        ),
        ("exit uninitialized", notify("exit", Value::Null)),
        (
            "after exit",
            session(vec![
                srv_initialize(json!({})),
                shutdown_exit(),
                srv_request(json!(5), "textDocument/hover", json!({})),
            ]),
        ),
        (
            "eof without exit",
            session(vec![srv_initialize(json!({})), did_open(uri, source)]),
        ),
        (
            "requests after shutdown",
            session(vec![
                srv_initialize(json!({})),
                srv_request(json!(2), "shutdown", Value::Null),
                srv_request(json!(3), "textDocument/hover", json!({})),
                notify("textDocument/didOpen", json!({})),
                srv_request(json!(5), "workspace/executeCommand", json!({})),
                srv_request(json!(4), "shutdown", Value::Null),
                notify("exit", Value::Null),
            ]),
        ),
        (
            "edits and proofs",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(uri, source),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[
                        {"range":{"start":{"line":5,"character":8},"end":{"line":5,"character":9}},"text":"7"},
                        {"range":{"start":{"line":0,"character":0},"end":{"line":0,"character":0}},"rangeLength":0,"text":"// x\n"}
                    ]}),
                ),
                srv_request(json!(2), "textDocument/hover", position(6, 4)),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[{"text":"stale"}]}),
                ),
                did_open("file:///work/other.ves", "fn other() -> i64 { 1 }\n"),
                did_open("untitled:Untitled-1", broken),
                srv_request(json!(3), "workspace/symbol", json!({"query":""})),
                // No `vesper.proofAudit` job: Rust answers it from its own
                // thread, after the frames behind it, and the loop (which
                // runs it before the next frame, part 15b) cannot match that
                // order.
                srv_request(
                    json!("command \"4\""),
                    "workspace/executeCommand",
                    json!({"command":"vesper.other","arguments":[]}),
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: valid document",
            session(vec![
                srv_initialize(caps.clone()),
                notify("initialized", json!({})),
                did_open(uri, clean),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: errors with related information and help",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(
                    uri,
                    "fn f() -> i64 { 1 }\nfn f() -> i64 { 2 }\nfn main() -> i64 { missing + f() }\n",
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: editing",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(uri, clean),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":2},"contentChanges":[
                        {"range":{"start":{"line":5,"character":4},"end":{"line":5,"character":7}},"text":"nope"}
                    ]}),
                ),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":3},"contentChanges":[{"text":clean}]}),
                ),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":4},"contentChanges":[
                        {"text":"fn main() -> bool { 1 }\n"},
                        {"range":{"start":{"line":0,"character":13},"end":{"line":0,"character":17}},"text":"i64"}
                    ]}),
                ),
                notify("textDocument/didClose", doc(uri)),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: no publication capabilities",
            session(vec![
                srv_initialize(json!({})),
                did_open(uri, "fn main() -> i64 { missing }\n"),
                did_open("file:///work/two.ves", "fn main() -> i64 { 1 }\n"),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: unicode document and URI",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(
                    "file:///work/\u{fc}n\u{ef}.ves",
                    "// \u{1f600} \u{65e5}\u{672c}\nfn main() -> i64 { missing }\n",
                ),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":"file:///work/\u{fc}n\u{ef}.ves","version":2},"contentChanges":[
                        {"range":{"start":{"line":1,"character":0},"end":{"line":1,"character":2}},"text":"pub fn"}
                    ]}),
                ),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: rejected notifications",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(uri, clean),
                did_open(uri, clean),
                notify(
                    "textDocument/didChange",
                    json!({"textDocument":{"uri":uri,"version":1},"contentChanges":[{"text":"x"}]}),
                ),
                notify("textDocument/didClose", doc("file:///work/never.ves")),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: manifest and parse failure",
            session(vec![
                srv_initialize(caps.clone()),
                did_open("file:///work/Loom.toml", "[package]\nname = \"x\"\n"),
                did_open(uri, broken),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: navigation of an open document",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(uri, clean),
                srv_request(json!(2), "textDocument/documentSymbol", doc(uri)),
                srv_request(json!(3), "textDocument/definition", position(5, 4)),
                srv_request(json!(4), "workspace/symbol", json!({"query":"add"})),
                notify("textDocument/didClose", doc(uri)),
                srv_request(json!(5), "workspace/symbol", json!({"query":"add"})),
                shutdown_exit(),
            ]),
        ),
        (
            "diagnostics: a document the checker leaves to Rust",
            session(vec![
                srv_initialize(caps.clone()),
                did_open(uri, &format!("{}\n", "fn f() -> i64 { 1 }\n".repeat(400))),
                shutdown_exit(),
            ]),
        ),
        (
            "framing error",
            session(vec![
                srv_initialize(json!({})),
                b"Content-Length: x\r\n\r\n".to_vec(),
            ]),
        ),
        (
            "truncated frame",
            session(vec![
                srv_initialize(json!({})),
                b"Content-Length: 50\r\n\r\n{}".to_vec(),
            ]),
        ),
    ]
}

/// `serve_with` (src/lsp.rs) against @vesper/lsp-server's loop over the
/// same Rust session: the bytes written and the result of each session.
#[test]
fn server_loop_matches_rust() {
    let mut differ = vec![];
    let sessions = server_sessions();
    for (name, stream) in &sessions {
        let (rust_out, rust_result) = rust_server(stream);
        let (vesper_out, vesper_result) = vesper_server(stream);
        if rust_out != vesper_out || rust_result != vesper_result {
            let r = String::from_utf8_lossy(&rust_out).into_owned();
            let v = String::from_utf8_lossy(&vesper_out).into_owned();
            differ.push(format!(
                "{name}: rust {rust_result:?} vesper {vesper_result:?}\n{}",
                first_difference(
                    &r.replace("Content-Length", "\nContent-Length"),
                    &v.replace("Content-Length", "\nContent-Length")
                )
                .unwrap_or_else(|| "same frames".into())
            ));
        }
    }
    eprintln!(
        "server: {} sessions, {} differ",
        sessions.len(),
        differ.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// The text a session ends with when the Vesper session declines it
/// (`DECLINED` in @vesper/lsp-server).
const SESSION_DECLINED: &str = "is not available in the Rust-free vesper yet";

/// The fewest of `server_sessions` the Vesper session must answer. A
/// decline is not a difference, so this floor is what keeps a regression
/// from turning answered sessions into declined ones.
const MIN_SESSIONS_ANSWERED: usize = 20;

/// How a replay of one recorded session ended.
enum Replay {
    /// The Vesper session answered and matched Rust byte for byte.
    Answered,
    /// The Vesper session declined after writing this many frames, a prefix
    /// of Rust's output.
    Declined(usize),
    /// A difference, described.
    Differ(String),
}

/// How many frames `bytes` holds.
fn frame_count(bytes: &[u8]) -> usize {
    bytes
        .windows(b"Content-Length".len())
        .filter(|w| *w == b"Content-Length")
        .count()
}

/// Compare the Vesper session's `(out, result)` with Rust's for one session.
fn replay(rust: &(Vec<u8>, Result<(), String>), vesper: &(Vec<u8>, Result<(), String>)) -> Replay {
    let declined = matches!(&vesper.1, Err(text) if text.contains(SESSION_DECLINED));
    if declined {
        return if rust.0.starts_with(&vesper.0) {
            Replay::Declined(frame_count(&vesper.0))
        } else {
            Replay::Differ("declined after frames Rust did not write".into())
        };
    }
    if rust == vesper {
        return Replay::Answered;
    }
    let r = String::from_utf8_lossy(&rust.0).into_owned();
    let v = String::from_utf8_lossy(&vesper.0).into_owned();
    Replay::Differ(format!(
        "rust {:?} vesper {:?}\n{}",
        rust.1,
        vesper.1,
        first_difference(
            &r.replace("Content-Length", "\nContent-Length"),
            &v.replace("Content-Length", "\nContent-Length")
        )
        .unwrap_or_else(|| "same frames".into())
    ))
}

/// The recorded sessions against the Vesper session (#6625): a session the
/// Vesper session answers must match Rust's `serve_with` byte for byte and in
/// its result; one it declines is counted, not compared.
#[test]
fn session_matches_rust() {
    let (mut answered, mut declined) = (0, vec![]);
    let mut differ = vec![];
    let sessions = server_sessions();
    for (name, stream) in &sessions {
        let rust = rust_server(stream);
        match replay(&rust, &vesper_session(stream)) {
            Replay::Answered => answered += 1,
            Replay::Declined(frames) => declined.push((*name, frames)),
            Replay::Differ(text) => differ.push(format!("{name}: {text}")),
        }
    }
    eprintln!(
        "session: {} sessions, {answered} answered, {} differ, {} declined: {declined:?}",
        sessions.len(),
        differ.len(),
        declined.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    assert!(
        answered >= MIN_SESSIONS_ANSWERED,
        "{answered} sessions answered, floor {MIN_SESSIONS_ANSWERED}"
    );
}

/// The live loop over the Vesper session: every session at every chunk
/// size, with and without a timer tick between reads.
#[test]
fn live_session_matches_rust() {
    let (mut answered, mut declined, mut runs) = (0, 0, 0);
    let mut differ = vec![];
    for (name, stream) in &server_sessions() {
        let rust = rust_server(stream);
        for chunk in LIVE_CHUNKS {
            for waits in LIVE_WAITS {
                runs += 1;
                let vesper = vesper_client_with(vec![stream.clone()], chunk, waits, true);
                match replay(&rust, &vesper) {
                    Replay::Answered => answered += 1,
                    Replay::Declined(_) => declined += 1,
                    Replay::Differ(text) => {
                        differ.push(format!("{name} (chunk {chunk}, waits {waits}): {text}"))
                    }
                }
            }
        }
    }
    eprintln!(
        "live session: {runs} runs, {answered} answered, {declined} declined, {} differ",
        differ.len()
    );
    assert!(differ.is_empty(), "{}", differ.join("\n"));
    let floor = MIN_SESSIONS_ANSWERED * LIVE_CHUNKS.len() * LIVE_WAITS.len();
    assert!(answered >= floor, "{answered} runs answered, floor {floor}");
}

/// Chunk sizes the live loop's client is read in: byte by byte, inside a
/// header, across frames, and whole.
/// The read size the live loop's speed is measured at (a pipe's buffer).
const LIVE_SPEED_CHUNK: usize = LIVE_READ_MAX;

const LIVE_CHUNKS: [usize; 5] = [1, 5, 64, 4096, usize::MAX];

/// Whether the live loop's client ticks between reads, as `live_loop_matches_rust`
/// runs it.
const LIVE_WAITS: [bool; 2] = [false, true];

/// `serve_with` against the live loop, which reads the client through the
/// host as its bytes arrive: every session at every chunk size, with and
/// without a timer tick between reads.
#[test]
fn live_loop_matches_rust() {
    let mut differ = vec![];
    let sessions = server_sessions();
    let mut runs = 0;
    for (name, stream) in &sessions {
        let (rust_out, rust_result) = rust_server(stream);
        for chunk in LIVE_CHUNKS {
            for waits in [false, true] {
                runs += 1;
                let (vesper_out, vesper_result) = vesper_live(stream, chunk, waits);
                if rust_out != vesper_out || rust_result != vesper_result {
                    let r = String::from_utf8_lossy(&rust_out).into_owned();
                    let v = String::from_utf8_lossy(&vesper_out).into_owned();
                    differ.push(format!(
                        "{name} (chunk {chunk}, waits {waits}): rust {rust_result:?} vesper {vesper_result:?}\n{}",
                        first_difference(
                            &r.replace("Content-Length", "\nContent-Length"),
                            &v.replace("Content-Length", "\nContent-Length")
                        )
                        .unwrap_or_else(|| "same frames".into())
                    ));
                }
            }
        }
    }
    eprintln!("live: {runs} runs, {} differ", differ.len());
    assert!(differ.is_empty(), "{}", differ.join("\n"));
}

/// Debounce timers and background runs: Rust's `serve_with` and the live
/// loop over a session that pauses once its document is open.
#[test]
#[cfg(unix)]
fn live_loop_runs_timers() {
    let parts = timed_parts();
    let mut rust_out = Vec::new();
    let rust_result = vesper::lsp::serve_with(
        PausedReader {
            parts: parts.clone().into(),
            at: 0,
        },
        &mut rust_out,
        timed_config(),
    );
    host_engine_with(timed_config());
    let (vesper_out, vesper_result) = vesper_client(parts, LIVE_READ_MAX, false);
    // A run's wall time is the one field that differs between runs.
    let messages = |out: &[u8]| -> Vec<Value> {
        let mut cursor = std::io::Cursor::new(out);
        std::iter::from_fn(|| {
            vesper_lsp::read_frame(&mut cursor, ProtocolLimits::default()).unwrap()
        })
        .map(|body| {
            let mut message: Value = serde_json::from_slice(&body).unwrap();
            if let Some(elapsed) = message.pointer_mut("/params/elapsed_ms") {
                *elapsed = json!(0);
            }
            message
        })
        .collect()
    };
    let (rust, vesper) = (messages(&rust_out), messages(&vesper_out));
    let statuses = rust
        .iter()
        .filter(|m| m["method"] == "vesper/proofStatus")
        .count();
    eprintln!(
        "timers: {} messages, {statuses} background status, rust {rust_result:?} vesper {vesper_result:?}",
        rust.len()
    );
    assert_eq!(
        statuses, 1,
        "the background run did not finish in the pause"
    );
    assert_eq!(rust_result, vesper_result);
    assert_eq!(rust, vesper);
}

/// Whole sessions through Rust's `serve_with` and through the Vesper loop
/// over the same Rust session, best of five ABBA pairs. Both sides spend
/// most of their time in the session; the difference is the loop's own
/// framing, envelope and gates against Rust's threads and channels.
#[test]
#[ignore]
fn server_loop_speed() {
    let streams: Vec<Vec<u8>> = server_sessions().into_iter().map(|(_, s)| s).collect();
    let time = |f: &dyn Fn()| {
        let t = std::time::Instant::now();
        f();
        t.elapsed()
    };
    let rust = || {
        for s in &streams {
            let _ = std::hint::black_box(rust_server(s));
        }
    };
    let vesper = || {
        for s in &streams {
            let _ = std::hint::black_box(vesper_server(s));
        }
    };
    let live = || {
        for s in &streams {
            let _ = std::hint::black_box(vesper_live(s, LIVE_SPEED_CHUNK, false));
        }
    };
    live();
    let (mut lr, mut l) = (std::time::Duration::MAX, std::time::Duration::MAX);
    for _ in 0..5 {
        lr = lr.min(time(&rust));
        l = l.min(time(&live));
        l = l.min(time(&live));
        lr = lr.min(time(&rust));
    }
    eprintln!(
        "live ({} sessions, {LIVE_SPEED_CHUNK}-byte reads): rust {lr:?} vesper {l:?}, ratio {:.2}",
        streams.len(),
        l.as_secs_f64() / lr.as_secs_f64()
    );
    vesper();
    let (mut r, mut v) = (std::time::Duration::MAX, std::time::Duration::MAX);
    for _ in 0..5 {
        r = r.min(time(&rust));
        v = v.min(time(&vesper));
        v = v.min(time(&vesper));
        r = r.min(time(&rust));
    }
    eprintln!(
        "server ({} sessions): rust {r:?} vesper {v:?}, ratio {:.2}",
        streams.len(),
        v.as_secs_f64() / r.as_secs_f64()
    );
}
