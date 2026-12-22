//! A recorded broker session through the request encoders. The codecs' and
//! the reply decoders' answers are replayed by tests/executable/flux-compression,
//! flux-zstd and flux-fetch.
use super::KafkaCompression;
use crate::port::binding::{self, vesper__flux_2compression__CompressionError as CompressionError};

type Decode = fn(&[u8], u64) -> Result<Vec<u8>, CompressionError>;
struct Codec {
    kind: KafkaCompression,
    encode: fn(&[u8]) -> Vec<u8>,
    decode: Decode,
}

const CODECS: &[Codec] = &[
    Codec {
        kind: KafkaCompression::Zstd,
        encode: |raw| binding::kw_zstd_encode(raw).unwrap(),
        decode: binding::kw_zstd_decode,
    },
    Codec {
        kind: KafkaCompression::Gzip,
        encode: binding::kw_gzip_encode,
        decode: binding::kw_gzip_decode,
    },
    Codec {
        kind: KafkaCompression::Snappy,
        encode: binding::kw_snappy_encode,
        decode: binding::kw_snappy_decode,
    },
    Codec {
        kind: KafkaCompression::Lz4,
        encode: binding::kw_lz4_encode,
        decode: binding::kw_lz4_decode,
    },
];

const BATCH: &[u8] = b"account=422\0Kafka record\x13epoch\x03revision\0";

const REPLAY_CLIENT: &str = "flux-replay";
const REPLAY_TOPIC: &str = "flux-records";
const REPLAY_PARTITION: i32 = 0;
const REPLAY_TIMESTAMP: i64 = 1_797_304_254_000;
const FETCH_BYTES: i32 = 1 << 20;
const LATEST_OFFSET: i64 = -1;
const LENGTH_BYTES: usize = size_of::<i32>();
/// The base offset among `kw_resp_produce`'s words.
const PRODUCE_BASE_OFFSET: usize = 2;

// The (api key version, flexible reply header) of each request in the trace.
const API_VERSIONS: (i64, bool) = (0, false);
const CREATE_TOPICS: (i64, bool) = (4, false);
const METADATA: (i64, bool) = (8, false);
const PRODUCE: (i64, bool) = (8, false);
const FETCH: (i64, bool) = (11, false);
const LIST_OFFSETS: (i64, bool) = (5, false);
const REPLAY_LEADER: i64 = 1;

/// Rebuild each request from its input and read the captured reply.
fn exercise_broker(mut exchange: impl FnMut(&[u8]) -> Vec<u8>) {
    use super::{KafkaRecord, Packed};
    use crate::port::channel_binding as channel;
    let cid = REPLAY_CLIENT.as_bytes();
    let topic = REPLAY_TOPIC.as_bytes();
    let partition = i64::from(REPLAY_PARTITION);
    let mut correlation = 0;
    let mut call = |(version, flexible): (i64, bool), encode: &dyn Fn(i64, i64) -> Vec<u8>| {
        correlation += 1;
        let request = encode(version, correlation);
        let response = exchange(&request);
        let mut body = response[LENGTH_BYTES..].to_vec();
        let at = binding::kw_resp_header(&body, correlation, flexible).unwrap();
        body.drain(..usize::try_from(at).unwrap());
        body
    };
    let versions = call(API_VERSIONS, &|v, c| {
        binding::kw_req_api_versions(v, c, cid).unwrap()
    });
    assert!(!binding::kw_resp_api_versions(&versions).unwrap().is_empty());
    let created = call(CREATE_TOPICS, &|v, c| {
        binding::kw_req_create_topic(v, c, cid, topic, 1).unwrap()
    });
    binding::kw_resp_create_topic(&created).unwrap();
    let metadata = call(METADATA, &|v, c| {
        binding::kw_req_metadata(v, c, cid, topic).unwrap()
    });
    let mut routes = channel::routes_new();
    channel::routes_refresh(&mut routes, topic, &metadata).unwrap();
    assert_eq!(channel::routes_partitions(&routes, topic), 1);
    assert_eq!(
        channel::routes_leader(&routes, topic, partition),
        Some(REPLAY_LEADER)
    );
    for (index, codec) in CODECS.iter().enumerate() {
        let offset = index as i64;
        let record = KafkaRecord {
            key: Some(vec![index as u8]),
            value: Some(BATCH.repeat(5)),
            timestamp: REPLAY_TIMESTAMP,
            ..Default::default()
        };
        let packed = Packed::new(std::slice::from_ref(&record)).unwrap();
        let raw = channel::payload_of(
            &packed.data,
            &packed.meta,
            &packed.sizes,
            i64::from(super::KafkaCompression::None.code()),
            REPLAY_TIMESTAMP,
        )
        .unwrap();
        let payload = (codec.encode)(&raw);
        let batch = binding::kw_batch_frame(
            &payload,
            i64::from(codec.kind.code()),
            1,
            REPLAY_TIMESTAMP,
            REPLAY_TIMESTAMP,
            -1,
            -1,
            -1,
        )
        .unwrap();
        let produced = call(PRODUCE, &|v, c| {
            binding::kw_req_produce(v, c, cid, false, b"", topic, partition, &batch).unwrap()
        });
        let produced = binding::kw_resp_produce(&produced, partition).unwrap();
        assert_eq!(produced[PRODUCE_BASE_OFFSET], offset);
        let fetched = call(FETCH, &|v, c| {
            binding::kw_req_fetch(
                v,
                c,
                cid,
                topic,
                partition,
                offset,
                i64::from(FETCH_BYTES),
                false,
            )
            .unwrap()
        });
        // The one-partition Fetch v11 reply ends with the record set.
        assert!(fetched.ends_with(&payload));
        let compressed = &fetched[fetched.len() - payload.len()..];
        assert_eq!((codec.decode)(compressed, raw.len() as u64).unwrap(), raw);
    }
    let latest = call(LIST_OFFSETS, &|v, c| {
        binding::kw_req_list_offsets(v, c, cid, topic, partition, LATEST_OFFSET, false).unwrap()
    });
    assert_eq!(
        binding::kw_resp_list_offsets(&latest, partition).unwrap()[1],
        CODECS.len() as i64
    );
}

// Apache Kafka 4.3.2, single KRaft node on loopback. The trace alternates
// complete requests and replies, each with Kafka's big-endian i32 length.
// The broker accepted a Vesper-compressed batch in each codec. The
// replies include the exact metadata, offsets and record sets it returned.
#[test]
fn replay_apache_kafka_4_3_2() {
    fn frame<'a>(trace: &mut &'a [u8]) -> &'a [u8] {
        let len = i32::from_be_bytes(trace[..LENGTH_BYTES].try_into().unwrap());
        let (message, rest) = trace.split_at(LENGTH_BYTES + usize::try_from(len).unwrap());
        *trace = rest;
        message
    }
    let mut trace = include_bytes!("../port/kafka-4.3.2.wire").as_slice();
    exercise_broker(|request| {
        assert_eq!(request, frame(&mut trace));
        frame(&mut trace).to_vec()
    });
    assert!(trace.is_empty());
}
