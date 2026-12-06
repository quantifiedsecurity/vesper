//! Differential and ABBA flip-gate tests for `@vesper/beacon-arrow::proto`,
//! the protobuf wire codec of the OTAP service messages (Rust-exit SH6 lane
//! 18, #1413). The reference is prost: the messages below are the prost
//! derives the crate used before the port, and every case must encode to the
//! same bytes and decode to the same message, or fail on both sides.
use std::hint::black_box;
use std::time::Instant;

use prost::Message;
use vesper_beacon_arrow::otap::proto::{
    ArrowPayload, ArrowPayloadType, BatchArrowRecords, BatchStatus, ProtoDecodeError, ProtoMessage,
    StatusCode,
};

const RANDOM_CASES: usize = 4000;
const MUTATIONS_PER_CASE: usize = 8;
const MAX_PAYLOADS: u64 = 20;
const MAX_FIELD_BYTES: u64 = 300;
/// Above `INITIAL_PAYLOAD_SLOTS` in the crate, so the rescan path runs.
const MANY_PAYLOADS: usize = 40;
/// prost's `RECURSION_LIMIT`.
const RECURSION_LIMIT: usize = 100;

const ABBA_WARMUP_EPOCHS: usize = 2;
const ABBA_EPOCHS: usize = 30;
const ABBA_OPS_PER_WINDOW: usize = 256;
const ABBA_PAYLOADS: usize = 12;
const ABBA_RECORD_BYTES: usize = 4096;

/// The prost messages the crate used before the port.
mod reference {
    #[derive(Clone, PartialEq, prost::Message)]
    pub struct BatchArrowRecords {
        #[prost(int64, tag = "1")]
        pub batch_id: i64,
        #[prost(message, repeated, tag = "2")]
        pub arrow_payloads: Vec<ArrowPayload>,
        #[prost(bytes = "vec", tag = "3")]
        pub headers: Vec<u8>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct ArrowPayload {
        #[prost(string, tag = "1")]
        pub schema_id: String,
        #[prost(int32, tag = "2")]
        pub r#type: i32,
        #[prost(bytes = "vec", tag = "3")]
        pub record: Vec<u8>,
    }

    #[derive(Clone, PartialEq, prost::Message)]
    pub struct BatchStatus {
        #[prost(int64, tag = "1")]
        pub batch_id: i64,
        #[prost(int32, tag = "2")]
        pub status_code: i32,
        #[prost(string, tag = "3")]
        pub status_message: String,
    }
}

fn to_reference(batch: &BatchArrowRecords) -> reference::BatchArrowRecords {
    reference::BatchArrowRecords {
        batch_id: batch.batch_id,
        arrow_payloads: batch
            .arrow_payloads
            .iter()
            .map(|p| reference::ArrowPayload {
                schema_id: p.schema_id.clone(),
                r#type: p.r#type,
                record: p.record.clone(),
            })
            .collect(),
        headers: batch.headers.clone(),
    }
}

fn from_reference(batch: reference::BatchArrowRecords) -> BatchArrowRecords {
    BatchArrowRecords {
        batch_id: batch.batch_id,
        arrow_payloads: batch
            .arrow_payloads
            .into_iter()
            .map(|p| ArrowPayload {
                schema_id: p.schema_id,
                r#type: p.r#type,
                record: p.record,
            })
            .collect(),
        headers: batch.headers,
    }
}

fn status_to_reference(status: &BatchStatus) -> reference::BatchStatus {
    reference::BatchStatus {
        batch_id: status.batch_id,
        status_code: status.status_code,
        status_message: status.status_message.clone(),
    }
}

/// xorshift64*: deterministic cases without a dependency.
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d)
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
    fn bytes(&mut self, max: u64) -> Vec<u8> {
        let n = self.below(max + 1);
        (0..n).map(|_| self.next() as u8).collect()
    }
    fn string(&mut self, max: u64) -> String {
        const PIECES: &[&str] = &["a", "Z", "0", "-", "é", "€", "𝄞", "\u{10ffff}"];
        let n = self.below(max + 1);
        (0..n)
            .map(|_| PIECES[self.below(PIECES.len() as u64) as usize])
            .collect()
    }
    /// Zero, small, extreme and arbitrary integers.
    fn int(&mut self) -> u64 {
        match self.below(5) {
            0 => 0,
            1 => self.below(300),
            2 => u64::MAX - self.below(3),
            3 => 1 << self.below(64),
            _ => self.next(),
        }
    }
}

fn random_batch(rng: &mut Rng) -> BatchArrowRecords {
    let payloads = rng.below(MAX_PAYLOADS + 1);
    BatchArrowRecords {
        batch_id: rng.int() as i64,
        arrow_payloads: (0..payloads)
            .map(|_| ArrowPayload {
                schema_id: rng.string(MAX_FIELD_BYTES / 8),
                r#type: rng.int() as i32,
                record: rng.bytes(MAX_FIELD_BYTES),
            })
            .collect(),
        headers: if rng.below(2) == 0 {
            Vec::new()
        } else {
            rng.bytes(MAX_FIELD_BYTES)
        },
    }
}

fn random_status(rng: &mut Rng) -> BatchStatus {
    BatchStatus {
        batch_id: rng.int() as i64,
        status_code: rng.int() as i32,
        status_message: rng.string(MAX_FIELD_BYTES / 4),
    }
}

/// Flips, drops, inserts or truncates bytes of a valid encoding.
fn mutate(rng: &mut Rng, wire: &[u8]) -> Vec<u8> {
    let mut out = wire.to_vec();
    let edits = 1 + rng.below(3);
    for _ in 0..edits {
        let at = rng.below(out.len() as u64 + 1) as usize;
        match rng.below(4) {
            0 if at < out.len() => out[at] ^= 1 << rng.below(8),
            1 if at < out.len() => {
                out.remove(at);
            }
            2 => out.insert(at, rng.next() as u8),
            _ => out.truncate(at),
        }
    }
    out
}

fn check_batch_decode(wire: &[u8]) {
    let ours = BatchArrowRecords::decode(wire);
    let theirs = reference::BatchArrowRecords::decode(wire).map(from_reference);
    match (&ours, &theirs) {
        (Ok(a), Ok(b)) => assert_eq!(a, b, "decoded batch differs for {wire:02x?}"),
        (Err(_), Err(_)) => {}
        _ => panic!("batch decode disagrees for {wire:02x?}: ours {ours:?}, prost {theirs:?}"),
    }
}

fn check_status_decode(wire: &[u8]) {
    let ours = BatchStatus::decode(wire);
    let theirs = reference::BatchStatus::decode(wire);
    match (&ours, &theirs) {
        (Ok(a), Ok(b)) => assert_eq!(
            status_to_reference(a),
            *b,
            "decoded status differs for {wire:02x?}"
        ),
        (Err(_), Err(_)) => {}
        _ => panic!("status decode disagrees for {wire:02x?}: ours {ours:?}, prost {theirs:?}"),
    }
}

#[test]
fn random_batches_encode_and_decode_as_prost() {
    let mut rng = Rng(0x0dda_7a5e_ed00_1413);
    for _ in 0..RANDOM_CASES {
        let batch = random_batch(&mut rng);
        let wire = batch.encode_to_vec();
        assert_eq!(wire, to_reference(&batch).encode_to_vec());
        assert_eq!(wire.len(), batch.encoded_len());
        assert_eq!(BatchArrowRecords::decode(&wire).unwrap(), batch);
        for _ in 0..MUTATIONS_PER_CASE {
            check_batch_decode(&mutate(&mut rng, &wire));
        }
    }
}

#[test]
fn random_statuses_encode_and_decode_as_prost() {
    let mut rng = Rng(0x5747_0005_1413_0001);
    for _ in 0..RANDOM_CASES {
        let status = random_status(&mut rng);
        let wire = status.encode_to_vec();
        assert_eq!(wire, status_to_reference(&status).encode_to_vec());
        assert_eq!(wire.len(), status.encoded_len());
        assert_eq!(BatchStatus::decode(&wire).unwrap(), status);
        for _ in 0..MUTATIONS_PER_CASE {
            check_status_decode(&mutate(&mut rng, &wire));
        }
    }
}

#[test]
fn random_bytes_decode_as_prost() {
    let mut rng = Rng(0x0b17_e5ee_d000_1413);
    for _ in 0..RANDOM_CASES {
        let wire = rng.bytes(MAX_FIELD_BYTES / 4);
        check_batch_decode(&wire);
        check_status_decode(&wire);
    }
}

/// A varint of `value` as protobuf writes it.
fn varint(mut value: u64) -> Vec<u8> {
    let mut out = Vec::new();
    loop {
        if value < 0x80 {
            out.push(value as u8);
            return out;
        }
        out.push((value as u8 & 0x7f) | 0x80);
        value >>= 7;
    }
}

fn key(field: u64, wire: u64) -> Vec<u8> {
    varint((field << 3) | wire)
}

fn len_field(field: u64, body: &[u8]) -> Vec<u8> {
    [key(field, 2), varint(body.len() as u64), body.to_vec()].concat()
}

/// `depth` nested groups of field `field`.
fn nested_groups(field: u64, depth: usize) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..depth {
        out.extend(key(field, 3));
    }
    for _ in 0..depth {
        out.extend(key(field, 4));
    }
    out
}

#[test]
fn edge_cases_decode_as_prost() {
    let payload = len_field(1, b"s");
    let cases: Vec<Vec<u8>> = vec![
        Vec::new(),
        // Overlong but accepted varints, a ten-byte varint and its limits.
        [key(1, 0), vec![0x81, 0x80, 0x80, 0x00]].concat(),
        [key(1, 0), vec![0xff; 9], vec![0x01]].concat(),
        [key(1, 0), vec![0xff; 9], vec![0x02]].concat(),
        [key(1, 0), vec![0xff; 10], vec![0x00]].concat(),
        [key(1, 0), vec![0x80; 3]].concat(),
        // Keys: field 0, wire types 6 and 7, a key above u32::MAX.
        vec![0x00],
        vec![0x0e],
        vec![0x0f],
        [varint(1 << 32 | 8)].concat(),
        // The last scalar wins; payloads accumulate; headers are replaced.
        [key(1, 0), varint(5), key(1, 0), varint(9)].concat(),
        [len_field(2, &payload), len_field(2, &[])].concat(),
        [len_field(3, b"ab"), len_field(3, b"c")].concat(),
        // A known field with the wrong wire type.
        [key(1, 2), varint(0)].concat(),
        [key(2, 0), varint(0)].concat(),
        [key(3, 5), vec![0; 4]].concat(),
        // Lengths past the end, nested and top-level.
        [key(2, 2), varint(10), vec![0; 3]].concat(),
        len_field(2, &[key(3, 2), varint(10)].concat()),
        // Unknown fields of every wire type, and truncated fixed fields.
        [
            key(9, 0),
            varint(1),
            key(9, 1),
            vec![0; 8],
            key(9, 5),
            vec![0; 4],
        ]
        .concat(),
        [key(9, 1), vec![0; 7]].concat(),
        [key(9, 5), vec![0; 3]].concat(),
        len_field(9, b"skip"),
        // Groups: matched, mismatched, unterminated, a stray end group.
        nested_groups(9, 3),
        [key(9, 3), key(8, 4)].concat(),
        key(9, 3),
        key(9, 4),
        // Groups at prost's recursion limit, top-level and inside a payload.
        nested_groups(9, RECURSION_LIMIT),
        nested_groups(9, RECURSION_LIMIT + 1),
        len_field(2, &nested_groups(9, RECURSION_LIMIT - 1)),
        len_field(2, &nested_groups(9, RECURSION_LIMIT)),
        // Schema ids: valid and invalid UTF-8, an invalid one overwritten.
        len_field(2, &len_field(1, "é€𝄞".as_bytes())),
        len_field(2, &len_field(1, &[0xc0, 0x80])),
        len_field(2, &len_field(1, &[0xed, 0xa0, 0x80])),
        len_field(2, &len_field(1, &[0xf4, 0x90, 0x80, 0x80])),
        len_field(2, &len_field(1, &[0xe2, 0x82])),
        len_field(2, &[len_field(1, &[0xff]), len_field(1, b"ok")].concat()),
        // A negative int32 type and an int32 type above i32::MAX.
        len_field(2, &[key(2, 0), varint(-3i64 as u64)].concat()),
        len_field(2, &[key(2, 0), varint(1 << 33 | 7)].concat()),
    ];
    for wire in &cases {
        check_batch_decode(wire);
        check_status_decode(wire);
    }
}

#[test]
fn many_payloads_take_the_rescan_path() {
    let batch = BatchArrowRecords {
        batch_id: 7,
        arrow_payloads: (0..MANY_PAYLOADS)
            .map(|i| ArrowPayload {
                schema_id: format!("s{i}"),
                r#type: ArrowPayloadType::Spans as i32,
                record: vec![i as u8; i],
            })
            .collect(),
        headers: Vec::new(),
    };
    let wire = batch.encode_to_vec();
    assert_eq!(wire, to_reference(&batch).encode_to_vec());
    assert_eq!(BatchArrowRecords::decode(&wire).unwrap(), batch);
}

#[test]
fn decode_errors_are_typed() {
    assert_eq!(
        BatchArrowRecords::decode(&[0x08, 0x80]),
        Err(ProtoDecodeError::InvalidVarint)
    );
    assert_eq!(
        BatchArrowRecords::decode(&[0x00]),
        Err(ProtoDecodeError::InvalidTag)
    );
    assert_eq!(
        BatchStatus::decode(&len_field(3, &[0xff])),
        Err(ProtoDecodeError::InvalidString)
    );
    assert_eq!(
        BatchStatus::decode(&nested_groups(9, RECURSION_LIMIT + 1)),
        Err(ProtoDecodeError::RecursionLimit)
    );
    assert_eq!(
        StatusCode::try_from(StatusCode::ResourceExhausted as i32),
        Ok(StatusCode::ResourceExhausted)
    );
    assert!(ArrowPayloadType::try_from(3).is_err());
}

fn abba_batch() -> BatchArrowRecords {
    BatchArrowRecords {
        batch_id: 1413,
        arrow_payloads: (0..ABBA_PAYLOADS)
            .map(|i| ArrowPayload {
                schema_id: format!("schema-{i}"),
                r#type: ArrowPayloadType::Spans as i32,
                record: vec![i as u8; ABBA_RECORD_BYTES],
            })
            .collect(),
        headers: Vec::new(),
    }
}

/// Nanoseconds of one window of `ABBA_OPS_PER_WINDOW` runs.
fn window(run: &mut impl FnMut()) -> u128 {
    let start = Instant::now();
    for _ in 0..ABBA_OPS_PER_WINDOW {
        run();
    }
    start.elapsed().as_nanos().max(1)
}

/// ABBA timing of a `BatchArrowRecords` encode and decode round trip, prost
/// (A) against the Vesper codec (B). Run by `aspect ci flip-gate`.
#[test]
#[ignore]
fn abba_otap_proto_roundtrip() {
    let vesper_batch = abba_batch();
    let rust_batch = to_reference(&vesper_batch);
    let mut run_vesper = || {
        let wire = black_box(&vesper_batch).encode_to_vec();
        black_box(BatchArrowRecords::decode(&wire).unwrap());
    };
    let mut run_rust = || {
        let wire = black_box(&rust_batch).encode_to_vec();
        black_box(reference::BatchArrowRecords::decode(wire.as_slice()).unwrap());
    };
    for _ in 0..ABBA_WARMUP_EPOCHS {
        window(&mut run_rust);
        window(&mut run_vesper);
        window(&mut run_vesper);
        window(&mut run_rust);
    }
    let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
    for _ in 0..ABBA_EPOCHS {
        let a1 = window(&mut run_rust);
        let b1 = window(&mut run_vesper);
        let b2 = window(&mut run_vesper);
        let a2 = window(&mut run_rust);
        pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
    }
    println!("flip-gate pairs otap_proto_roundtrip {}", pairs.join(" "));
}
