//! Exercise the native Flux binding in both directions. Compressed bytes
//! may differ, but both decoders must reconstruct the same record payload.
use super::KafkaCompression;
use super::rust_codecs::{compress, decompress};
use crate::port::binding::{self, vesper__flux_2compression__CompressionError as CompressionError};
use std::io::Write;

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

const BLOCK: usize = 64 * 1024;
const BATCH: &[u8] = b"account=422\0Kafka record\x13epoch\x03revision\0";

#[test]
fn native_codecs_preserve_full_kafka_record_batches() {
    use super::{
        BATCH_HEADER_BYTES, KafkaRecord, ProducerStamp, decode_batches, encode_batch,
        encode_records,
    };
    let records: Vec<_> = (0i64..2048)
        .map(|i| KafkaRecord {
            key: Some(i.to_le_bytes().to_vec()),
            value: (i % 13 != 0).then(|| BATCH.repeat(3)),
            headers: [("trace".into(), i.to_be_bytes().to_vec())].into(),
            timestamp: i,
        })
        .collect();
    let bytes = encode_records(&records, 0).unwrap();
    for codec in CODECS {
        let reference = encode_batch(&records, codec.kind, ProducerStamp::NONE).unwrap();
        let raw = (codec.decode)(&reference[BATCH_HEADER_BYTES..], bytes.len() as u64).unwrap();
        assert_eq!(raw, bytes, "{:?}", codec.kind);
        let wire = binding::kw_batch_frame(
            &(codec.encode)(&raw),
            i64::from(codec.kind.code()),
            records.len() as i64,
            0,
            records.last().unwrap().timestamp,
            -1,
            -1,
            -1,
        )
        .unwrap();
        let batches = decode_batches(&wire, bytes.len()).unwrap();
        assert_eq!(batches.len(), 1);
        assert!(
            batches[0]
                .records
                .iter()
                .map(|(_, record)| record)
                .eq(&records)
        );
    }
}

#[test]
fn zstd_multiple_frames_levels_and_entropy_tables() {
    let mut raw = Vec::new();
    for i in 0..15000 {
        writeln!(
            raw,
            "user-{}: read={} time={} tenant={}",
            i % 31,
            i * i,
            i % 511,
            i % 17
        )
        .unwrap();
    }
    let limit = raw.len() as u64;
    for level in [-3, 1, 3, 7, 12] {
        let mut encoder = zstd::stream::Encoder::new(Vec::new(), level).unwrap();
        encoder.include_checksum(true).unwrap();
        encoder.write_all(&raw).unwrap();
        let mut wire = encoder.finish().unwrap();
        let data = binding::kw_zstd_decode(&wire, limit)
            .unwrap_or_else(|e| panic!("level {level}: {e:?}"));
        assert_eq!(data, raw);
        for cut in [0, 1, 4, 8, 15, wire.len() / 2, wire.len() - 1] {
            assert!(binding::kw_zstd_decode(&wire[..cut], limit).is_err());
        }
        *wire.last_mut().unwrap() ^= 1;
        assert_eq!(
            binding::kw_zstd_decode(&wire, limit),
            Err(CompressionError::CorruptBatch)
        );
    }
    let native = binding::kw_zstd_encode(&raw).unwrap();
    assert_eq!(zstd::bulk::decompress(&native, raw.len()).unwrap(), raw);
    let mut wire = zstd::bulk::compress(&raw, 3).unwrap();
    // A skippable frame between compressed members.
    wire.extend_from_slice(&[0x50, 0x2a, 0x4d, 0x18, 2, 0, 0, 0, 1, 2]);
    wire.extend_from_slice(&native);
    assert_eq!(
        binding::kw_zstd_decode(&wire, limit * 2).unwrap(),
        raw.repeat(2)
    );
    assert_eq!(
        binding::kw_zstd_decode(&wire, limit * 2 - 1),
        Err(CompressionError::ExpansionLimit)
    );
}

fn corpus() -> Vec<Vec<u8>> {
    let mut lengths: Vec<usize> = (0..=65).collect();
    lengths.extend([
        127,
        128,
        129,
        255,
        256,
        257,
        1024,
        8191,
        16384,
        32767,
        32768,
        32769,
        BLOCK - 1,
        BLOCK,
        BLOCK + 1,
        BLOCK * 3 + 19,
    ]);
    let mut x = 0xe511_3897_163a_273d_u64;
    let mut rng = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    };
    let mut cases = Vec::new();
    for n in lengths {
        cases.push(vec![0; n]);
        cases.push(BATCH.iter().copied().cycle().take(n).collect());
        cases.push((0..n).map(|_| rng()).collect());
        cases.push((0..n).map(|_| rng() % 9).collect());
    }
    cases
}

#[test]
fn native_compression_matches_rust_in_both_directions() {
    let cases = corpus();
    for codec in CODECS {
        let kind = codec.kind;
        for (index, raw) in cases.iter().enumerate() {
            let wire = (codec.encode)(raw);
            let reference = compress(kind, raw).unwrap();
            let limit = raw.len() as u64;
            let received = decompress(kind.code(), &wire, raw.len()).unwrap();
            assert_eq!(received, *raw, "{kind:?} case {index} Rust decode");
            for encoded in [&reference, &wire] {
                let received = (codec.decode)(encoded, limit)
                    .unwrap_or_else(|e| panic!("{kind:?} case {index} Vesper decode: {e:?}"));
                assert_eq!(received, *raw, "{kind:?} case {index} Vesper decode");
                if limit > 0 {
                    assert_eq!(
                        (codec.decode)(encoded, limit - 1),
                        Err(CompressionError::ExpansionLimit)
                    );
                }
            }
        }
        let repetitive = BATCH.repeat(2048);
        assert!((codec.encode)(&repetitive).len() < repetitive.len() / 2);
    }
}

#[cfg(feature = "vesper-kafka-codecs")]
#[test]
fn client_codecs_match_oracle_payloads_and_limits() {
    let inputs = corpus();
    for codec in CODECS {
        let kind = codec.kind;
        for input in &inputs {
            let sent = super::compress(kind, input).unwrap();
            assert_eq!(sent, (codec.encode)(input));
            assert_eq!(decompress(kind.code(), &sent, input.len()).unwrap(), *input);
            let wire = compress(kind, input).unwrap();
            for limit in [input.len(), input.len().saturating_sub(1)] {
                assert_eq!(
                    super::decompress(kind.code(), &wire, limit).map_err(|e| e.message()),
                    decompress(kind.code(), &wire, limit).map_err(|e| e.message()),
                    "{kind:?} length {} limit {limit}",
                    input.len()
                );
            }
        }
    }
}

#[cfg(feature = "vesper-kafka-codecs")]
#[test]
fn client_matches_xerial_truncation_and_error_precedence() {
    let kind = KafkaCompression::Snappy;
    let raw = BATCH.repeat(2048);
    let mut framed = compress(kind, &raw).unwrap();
    let compare = |payload: &[u8], limit| {
        assert_eq!(
            super::decompress(kind.code(), payload, limit).map_err(|e| e.message()),
            decompress(kind.code(), payload, limit).map_err(|e| e.message()),
            "length {} limit {limit}",
            payload.len()
        );
    };
    for end in 0..=framed.len() {
        compare(&framed[..end], raw.len());
        compare(&framed[..end], 0);
    }
    framed.extend_from_slice(&(-1_i32).to_be_bytes());
    compare(&framed, raw.len());
    compare(&framed, 0);
}

#[test]
fn raw_snappy_and_xerial_boundaries() {
    for raw in corpus() {
        let encoded = snap::raw::Encoder::new().compress_vec(&raw).unwrap();
        assert_eq!(
            binding::kw_snappy_decode(&encoded, raw.len() as u64).unwrap(),
            raw
        );
    }
    // Copy with a four-byte offset, then reject zero / out-of-window offsets.
    assert_eq!(
        binding::kw_snappy_decode(&[5, 0, b'a', 15, 1, 0, 0, 0], 5).unwrap(),
        b"aaaaa"
    );
    for malformed in [
        &[5, 0, b'a', 1, 0][..],
        &[5, 0, b'a', 1, 2],
        &[0xff; 5],
        &[3, 0, 1],
    ] {
        assert_eq!(
            binding::kw_snappy_decode(malformed, 5),
            Err(CompressionError::CorruptBatch)
        );
    }
    let mut wire = binding::kw_snappy_encode(b"first");
    // The second block may not copy from the first block's history.
    wire.extend_from_slice(&[0, 0, 0, 3, 4, 1, 1]);
    assert_eq!(
        binding::kw_snappy_decode(&wire, 9),
        Err(CompressionError::CorruptBatch)
    );
}

#[test]
fn lz4_legacy_blocks_have_independent_histories() {
    const LEGACY_MAGIC: u32 = 0x184c2102;
    let raw = BATCH.repeat(1500);
    let mut frame = LEGACY_MAGIC.to_le_bytes().to_vec();
    for part in raw.chunks(1024) {
        let block = lz4_flex::block::compress(part);
        frame.extend_from_slice(&(block.len() as u32).to_le_bytes());
        frame.extend_from_slice(&block);
    }
    let reference = decompress(KafkaCompression::Lz4.code(), &frame, raw.len()).unwrap();
    assert_eq!(reference, raw);
    assert_eq!(
        binding::kw_lz4_decode(&frame, raw.len() as u64).unwrap(),
        raw
    );
}

#[test]
fn lz4_linked_history_and_checksums() {
    use lz4_flex::frame::{BlockMode, BlockSize, FrameEncoder, FrameInfo};
    let raw = BATCH.repeat(7000);
    let info = FrameInfo::new()
        .block_size(BlockSize::Max64KB)
        .block_mode(BlockMode::Linked)
        .content_size(Some(raw.len() as u64))
        .content_checksum(true)
        .block_checksums(true);
    let mut encoder = FrameEncoder::with_frame_info(info, Vec::new());
    encoder.write_all(&raw).unwrap();
    let wire = encoder.finish().unwrap();
    let decode = |bytes: &[u8]| binding::kw_lz4_decode(bytes, raw.len() as u64);
    assert_eq!(decode(&wire).unwrap(), raw);
    for i in [0, 4, 8, 14, 20, wire.len() - 1] {
        let mut corrupted = wire.clone();
        corrupted[i] ^= 1;
        assert!(decode(&corrupted).is_err());
    }
    for cut in [0, 1, 4, 8, 14, 20, wire.len() / 2, wire.len() - 1] {
        assert!(decode(&wire[..cut]).is_err());
    }
}

#[test]
fn gzip_headers_stored_blocks_and_corruption() {
    let raw = BATCH.repeat(4096);
    for level in [
        flate2::Compression::none(),
        flate2::Compression::fast(),
        flate2::Compression::best(),
    ] {
        let mut writer = flate2::GzBuilder::new()
            .extra(b"broker-id".to_vec())
            .filename("batch.dat")
            .comment("Kafka records")
            .write(Vec::new(), level);
        writer.write_all(&raw).unwrap();
        let wire = writer.finish().unwrap();
        let decode = |bytes: &[u8]| binding::kw_gzip_decode(bytes, raw.len() as u64);
        assert_eq!(decode(&wire).unwrap(), raw);
        for cut in [0, 1, 4, 9, 13, 25, 31, wire.len() / 2, wire.len() - 1] {
            assert!(decode(&wire[..cut]).is_err());
        }
        for i in [0, 1, 2, wire.len() - 8, wire.len() - 1] {
            let mut corrupted = wire.clone();
            corrupted[i] ^= 1;
            assert!(decode(&corrupted).is_err());
        }
    }
}

const REPLAY_CLIENT: &str = "flux-replay";
const REPLAY_TOPIC: &str = "flux-records";
const REPLAY_PARTITION: i32 = 0;
const REPLAY_TIMESTAMP: i64 = 1_797_304_254_000;
const FETCH_BYTES: i32 = 1 << 20;
const LATEST_OFFSET: i64 = -1;
const LENGTH_BYTES: usize = size_of::<i32>();

/// Rebuild each request from its input and decode the captured reply.
fn exercise_broker(mut exchange: impl FnMut(&[u8]) -> Vec<u8>) {
    use super::{Head, KafkaRecord, api, codec, encode_records, version_of};
    let mut correlation = 0;
    let mut call = |key, encode: &dyn Fn(&Head) -> super::KResult<Vec<u8>>| {
        correlation += 1;
        let (version, flexible) = version_of(key).unwrap();
        let header = Head {
            version,
            corr: correlation,
            cid: REPLAY_CLIENT,
        };
        let request = encode(&header).unwrap();
        let response = exchange(&request);
        let bytes = response[LENGTH_BYTES..].to_vec();
        let actual = codec::response_body(bytes.clone(), correlation, flexible).unwrap();
        assert_eq!(
            actual,
            codec::reference::response_body(bytes, correlation, flexible).unwrap()
        );
        actual
    };
    let versions = call(api::API_VERSIONS, &codec::api_versions_request);
    assert_eq!(
        codec::api_versions(&versions).unwrap(),
        codec::reference::api_versions(&versions).unwrap()
    );
    let created = call(api::CREATE_TOPICS, &|h| {
        codec::create_topic_request(h, REPLAY_TOPIC, 1)
    });
    codec::create_topic(&created, REPLAY_TOPIC).unwrap();
    let metadata = call(api::METADATA, &|h| codec::metadata_request(h, REPLAY_TOPIC));
    let leaders = codec::metadata(&metadata, REPLAY_TOPIC);
    leaders.status.unwrap();
    assert_eq!(leaders.leaders, [(REPLAY_PARTITION, 1)]);
    let expected = codec::reference::metadata(&metadata, REPLAY_TOPIC);
    assert_eq!(leaders.brokers, expected.brokers);
    assert_eq!(leaders.leaders, expected.leaders);
    for (index, codec) in CODECS.iter().enumerate() {
        let offset = index as i64;
        let record = KafkaRecord {
            key: Some(vec![index as u8]),
            value: Some(BATCH.repeat(5)),
            timestamp: REPLAY_TIMESTAMP,
            ..Default::default()
        };
        let raw = encode_records(std::slice::from_ref(&record), REPLAY_TIMESTAMP).unwrap();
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
        let produced = call(api::PRODUCE, &|h| {
            codec::produce_request(h, None, REPLAY_TOPIC, REPLAY_PARTITION, &batch)
        });
        assert_eq!(
            codec::produce(&produced, REPLAY_TOPIC, REPLAY_PARTITION).unwrap(),
            offset
        );
        let fetched = call(api::FETCH, &|h| {
            codec::fetch_request(
                h,
                REPLAY_TOPIC,
                REPLAY_PARTITION,
                offset,
                FETCH_BYTES,
                false,
            )
        });
        let records =
            codec::fetch(&fetched, REPLAY_PARTITION, FETCH_BYTES as usize, false).unwrap();
        assert_eq!(records.records, [(offset, record)]);
        let reference =
            codec::reference::fetch(&fetched, REPLAY_PARTITION, FETCH_BYTES as usize, false)
                .unwrap();
        assert_eq!(reference.records, records.records);
        assert_eq!(reference.high_watermark, records.high_watermark);
        // The one-partition Fetch v11 reply ends with the record set.
        assert!(fetched.ends_with(&payload));
        let compressed = &fetched[fetched.len() - payload.len()..];
        assert_eq!((codec.decode)(compressed, raw.len() as u64).unwrap(), raw);
    }
    let latest = call(api::LIST_OFFSETS, &|h| {
        codec::list_offsets_request(h, REPLAY_TOPIC, REPLAY_PARTITION, LATEST_OFFSET, false)
    });
    assert_eq!(
        codec::list_offsets(&latest, REPLAY_PARTITION).unwrap(),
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

#[test]
#[ignore = "manual ABBA timing in an optimized build"]
fn compression_abba() {
    use std::hint::black_box;
    use std::time::Instant;
    const SAMPLES: usize = 7;
    const REPETITIONS: usize = 256;
    const RECORDS: usize = 2048;
    let mut raw = Vec::new();
    for index in 0..RECORDS {
        raw.extend_from_slice(BATCH);
        raw.extend_from_slice(&index.to_le_bytes());
    }
    let rust = |codec: &Codec, input: &[u8]| {
        let payload = compress(codec.kind, input).unwrap();
        decompress(codec.kind.code(), &payload, input.len()).unwrap()
    };
    let native = |codec: &Codec, input: &[u8]| {
        let payload = (codec.encode)(input);
        (codec.decode)(&payload, input.len() as u64).unwrap()
    };
    for codec in CODECS {
        assert_eq!(rust(codec, &raw), native(codec, &raw));
        let measure = |arm: fn(&Codec, &[u8]) -> Vec<u8>| {
            let start = Instant::now();
            for _ in 0..REPETITIONS {
                black_box(arm(codec, black_box(&raw)));
            }
            start.elapsed().as_secs_f64()
        };
        let mut ratios = [0.0; SAMPLES];
        for ratio in &mut ratios {
            let a = measure(rust);
            let b = measure(native);
            let b2 = measure(native);
            let a2 = measure(rust);
            *ratio = (b + b2) / (a + a2);
        }
        ratios.sort_by(f64::total_cmp);
        eprintln!(
            "{:?} Vesper/Rust for {} bytes, median {:.3}x, samples {ratios:?}",
            codec.kind,
            raw.len(),
            ratios[SAMPLES / 2]
        );
    }
}
