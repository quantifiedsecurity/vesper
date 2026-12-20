//! Differential against the OTAP streams emitted by the Arrow Rust writer.
//! Every payload is a fragment of one long-lived stream per schema ID.
use arrow_ipc::MetadataVersion;
use arrow_ipc::reader::StreamReader;
use arrow_ipc::writer::{IpcWriteOptions, StreamWriter};
use beacon_ipc::{ReceiveLimits, Receiver, Stream, Writer};
use core::num::NonZeroU64;
use std::collections::HashMap;
use vesper_beacon::{PrimaryAttribute, SpanPool, SpanSchema, TelemetryRing};
use vesper_beacon_arrow::otap::DecodeLimits;
use vesper_beacon_arrow::otap::proto::{ArrowPayloadType as Kind, BatchArrowRecords};
use vesper_beacon_arrow::otap::{
    EncoderConfig, Exemplar, ExpHistogramPoint, HistogramPoint, IpcCompression, LogRecord,
    LogsEncoder, MetricsEncoder, NumberPoint, NumberValue, OtapSpan, Severity, SpanEvent, SpanLink,
    TraceEncoder,
};
use vesper_beacon_arrow::otap::{IdEncoding, Resource, ResourceGroup, Scope, schema};

const SCHEMA: u64 = 1;
const DICTIONARY: u64 = 2;
const RECORD: u64 = 3;
const EOS: &[u8] = &[255, 255, 255, 255, 0, 0, 0, 0];
const BODY: &str = "telemetry";
const IPC_ALIGNMENT: usize = 8;

const OK: u64 = 0;
const SHAPE: u64 = 1;
const DANGLING: u64 = 2;
const BUDGET: u64 = 3;
const OVERFLOW: u64 = 4;

#[test]
fn nullable_primary_ids_claim_only_present_rows() {
    let mut rows = Vec::new();
    let mut ranges = Vec::new();
    for width in [2usize, 4] {
        let size = width as i64;
        for plain in [false, true] {
            for mask in 0..=u8::MAX {
                let mut lengths = Vec::new();
                let mut cells = Vec::new();
                let mut claims = Vec::new();
                let mut parents = Vec::new();
                let mut last = 0u32;
                let mut budget = 0;
                for bit in 0..u8::BITS {
                    if mask & (1 << bit) == 0 {
                        lengths.push(-1);
                        claims.push(None);
                        continue;
                    }
                    let id = bit / 2;
                    let encoded = if plain { id } else { id - last };
                    last = id;
                    lengths.push(size);
                    cells.extend_from_slice(&encoded.to_le_bytes()[..width]);
                    claims.push(Some(id));
                    if parents.contains(&id) {
                        budget += 1;
                    } else {
                        parents.push(id);
                    }
                }
                parents.reverse();
                assert_eq!(
                    beacon_ipc::related_rows(
                        width as u64,
                        plain,
                        &lengths,
                        &cells,
                        &parents,
                        &vec![1; parents.len()],
                        &mut budget,
                        &mut rows,
                        &mut ranges
                    ),
                    OK
                );
                assert_eq!(budget, 0);
                assert_eq!(ranges.len(), claims.len() * 2);
                for (id, pair) in claims.iter().zip(ranges.as_chunks::<2>().0) {
                    if let Some(id) = id {
                        assert_eq!(pair[1], 1);
                        assert_eq!(parents[rows[pair[0] as usize] as usize], *id);
                    } else {
                        assert_eq!(*pair, [0, 0]);
                    }
                }
            }
        }
        let mut overflow = vec![u8::MAX; width];
        overflow.extend_from_slice(&1u32.to_le_bytes()[..width]);
        for (lengths, cells, expected) in [
            (vec![size, -1, size], overflow, OVERFLOW),
            (vec![size], vec![0; width - 1], SHAPE),
            (vec![-2], vec![], SHAPE),
            (vec![-1], vec![], DANGLING),
            (vec![size, size], vec![0; width * 2], BUDGET),
        ] {
            let mut budget = 1;
            assert_eq!(
                beacon_ipc::related_rows(
                    width as u64,
                    false,
                    &lengths,
                    &cells,
                    &[0],
                    &[2],
                    &mut budget,
                    &mut rows,
                    &mut ranges
                ),
                expected
            );
            assert_eq!(budget, 1);
            assert!(rows.is_empty() && ranges.is_empty());
        }
    }
}

#[test]
fn related_rows_are_stable_and_repeats_are_charged_before_copy() {
    let mut rows = Vec::new();
    let mut ranges = Vec::new();
    let keys = [u32::MAX, 0, 256, 1, 65536, 0xff00_0000, 17];
    for count in 0..=128 {
        let parents: Vec<_> = keys.iter().copied().cycle().take(count).collect();
        let weights: Vec<_> = (1..=count as u64).collect();
        let mut groups = HashMap::<u32, Vec<u64>>::new();
        for (row, &id) in parents.iter().enumerate() {
            groups.entry(id).or_default().push(row as u64);
        }
        let claims = [keys, keys].concat();
        let mut budget = weights.iter().sum();
        assert_eq!(
            beacon_ipc::parent_groups(
                &parents,
                &weights,
                &claims,
                &mut budget,
                &mut rows,
                &mut ranges
            ),
            OK
        );
        assert_eq!(budget, 0);
        assert_eq!(rows.len(), count);
        assert_eq!(ranges.len(), claims.len() * 2);
        for (&id, pair) in claims.iter().zip(ranges.as_chunks::<2>().0) {
            assert_eq!(
                &rows[pair[0] as usize..(pair[0] + pair[1]) as usize],
                groups.get(&id).map_or(&[][..], Vec::as_slice)
            );
        }
    }
    for (parents, weights, claims, expected) in [
        (&[1][..], &[][..], &[1][..], SHAPE),
        (&[1], &[1], &[], DANGLING),
        (&[1], &[9], &[1, 1], BUDGET),
        (&[1, 1], &[u64::MAX, 1], &[1, 1], BUDGET),
        (&[0, 1], &[1, 9], &[1, 1], BUDGET),
    ] {
        let mut budget = 8;
        assert_eq!(
            beacon_ipc::parent_groups(
                parents,
                weights,
                claims,
                &mut budget,
                &mut rows,
                &mut ranges
            ),
            expected
        );
        assert_eq!(budget, 8);
        assert!(rows.is_empty() && ranges.is_empty());
    }
}

#[test]
fn all_beacon_schemas_match_arrow_without_a_peer_template() {
    for mode in [IdEncoding::Transport, IdEncoding::Plain] {
        let plain = mode == IdEncoding::Plain;
        for (kind, expected) in [
            (Kind::ResourceAttrs, schema::attrs16_schema_with(mode)),
            (Kind::ScopeAttrs, schema::attrs16_schema_with(mode)),
            (Kind::UnivariateMetrics, schema::metrics_schema_with(mode)),
            (
                Kind::NumberDataPoints,
                schema::number_points_schema_with(mode),
            ),
            (
                Kind::HistogramDataPoints,
                schema::histogram_points_schema_with(mode),
            ),
            (
                Kind::ExpHistogramDataPoints,
                schema::exp_histogram_points_schema_with(mode),
            ),
            (Kind::NumberDpAttrs, schema::attrs32_schema_with(mode)),
            (Kind::HistogramDpAttrs, schema::attrs32_schema_with(mode)),
            (Kind::ExpHistogramDpAttrs, schema::attrs32_schema_with(mode)),
            (Kind::NumberDpExemplars, schema::exemplars_schema_with(mode)),
            (
                Kind::HistogramDpExemplars,
                schema::exemplars_schema_with(mode),
            ),
            (
                Kind::ExpHistogramDpExemplars,
                schema::exemplars_schema_with(mode),
            ),
            (
                Kind::NumberDpExemplarAttrs,
                schema::attrs32_schema_with(mode),
            ),
            (
                Kind::HistogramDpExemplarAttrs,
                schema::attrs32_schema_with(mode),
            ),
            (
                Kind::ExpHistogramDpExemplarAttrs,
                schema::attrs32_schema_with(mode),
            ),
            (Kind::Logs, schema::logs_schema_with(mode)),
            (Kind::LogAttrs, schema::attrs16_schema_with(mode)),
            (Kind::Spans, schema::spans_schema_with(mode)),
            (Kind::SpanAttrs, schema::attrs16_schema_with(mode)),
            (Kind::SpanEvents, schema::span_events_schema_with(mode)),
            (Kind::SpanLinks, schema::span_links_schema_with(mode)),
            (Kind::SpanEventAttrs, schema::attrs32_schema_with(mode)),
            (Kind::SpanLinkAttrs, schema::attrs32_schema_with(mode)),
        ] {
            let options =
                IpcWriteOptions::try_new(IPC_ALIGNMENT, false, MetadataVersion::V5).unwrap();
            let reference =
                StreamWriter::try_new_with_options(Vec::new(), &expected, options).unwrap();
            let mut stream = Stream::new();
            assert!(stream.schema(kind as u64, plain), "{kind:?} {mode:?}");
            let output = stream.as_ref().wire();
            assert_eq!(output.as_slice(), reference.get_ref(), "{kind:?} {mode:?}");
            let actual = StreamReader::try_new(output.as_slice(), None)
                .unwrap()
                .schema();
            assert_eq!(actual.as_ref(), &expected);
            assert!(!stream.schema(kind as u64, plain));
        }
    }
    for kind in [
        Kind::Unknown,
        Kind::SummaryDataPoints,
        Kind::MultivariateMetrics,
        Kind::MetricAttrs,
    ] {
        let mut stream = Stream::new();
        assert!(!stream.schema(kind as u64, false));
        assert!(stream.schema(Kind::Logs as u64, false));
    }
}

#[derive(Default)]
struct Received {
    signal: u64,
    ends: Vec<u64>,
    lengths: Vec<i64>,
    cells: Vec<u8>,
}
impl Received {
    fn decode(
        &mut self,
        candidate: &mut Receiver,
        l: DecodeLimits,
        batch: &BatchArrowRecords,
    ) -> bool {
        let limits = ReceiveLimits {
            payloads: l.max_payloads as u64,
            streams: l.max_streams as u64,
            schema_bytes: l.max_schema_id_bytes as u64,
            payload_bytes: l.max_payload_bytes as u64,
            rows: l.max_rows as u64,
            decompressed: l.max_decompressed_bytes as u64,
            stream_bytes: l.max_stream_bytes as u64,
        };
        let mut names = Vec::new();
        let mut kinds = Vec::new();
        let mut name_sizes = Vec::new();
        let mut records = Vec::new();
        let mut record_sizes = Vec::new();
        for p in &batch.arrow_payloads {
            kinds.push(p.r#type as u64);
            name_sizes.push(p.schema_id.len() as u64);
            names.extend_from_slice(p.schema_id.as_bytes());
            record_sizes.push(p.record.len() as u64);
            records.extend_from_slice(&p.record);
        }
        candidate.batch(
            limits,
            &kinds,
            &names,
            &name_sizes,
            &records,
            &record_sizes,
            &mut self.signal,
            &mut self.ends,
            &mut self.lengths,
            &mut self.cells,
        )
    }
}

#[derive(Default)]
struct Peer {
    receiver: Option<Receiver>,
    streams: HashMap<String, beacon_ipc::Reader>,
    writers: HashMap<String, Stream>,
    scalar_writers: HashMap<String, Writer>,
    scalar_streams: HashMap<String, Vec<u8>>,
    encoded: HashMap<String, Vec<u8>>,
    original: HashMap<String, Vec<u8>>,
    schemas: usize,
    records: usize,
    dictionaries: usize,
    deltas: usize,
}

impl Peer {
    fn accept(&mut self, batch: BatchArrowRecords, compression: IpcCompression) {
        assert!(!batch.arrow_payloads.is_empty());
        let mut actual = Received::default();
        assert!(actual.decode(
            self.receiver.get_or_insert_with(Receiver::new),
            DecodeLimits::default(),
            &batch
        ));
        let mut start = 0;
        let mut offset = 0;
        for (index, payload) in batch.arrow_payloads.into_iter().enumerate() {
            let s = self
                .streams
                .entry(payload.schema_id.clone())
                .or_insert_with(beacon_ipc::Reader::new);
            let writer = self
                .writers
                .entry(payload.schema_id.clone())
                .or_insert_with(Stream::new);
            let encoded = self.encoded.entry(payload.schema_id.clone()).or_default();
            self.original
                .entry(payload.schema_id.clone())
                .or_default()
                .extend_from_slice(&payload.record);
            let mut input = payload.record.as_slice();
            assert!(!input.is_empty());
            while !input.is_empty() {
                let n = s.next(input) as usize;
                let state = s.as_ref();
                let step = state.stream();
                let kind = step.kind();
                assert!(
                    n > 0,
                    "schema {}, kind {kind}, rows {}, id {}, nodes {:?}, buffers {:?}, {} remaining",
                    payload.schema_id,
                    step.rows(),
                    step.dict_id(),
                    step.nodes().as_slice(),
                    step.ranges().as_slice(),
                    input.len()
                );
                let output = step.wire();
                let wire = output.as_slice();
                if wire != &input[..n] {
                    let at = input
                        .iter()
                        .zip(wire)
                        .position(|(a, b)| a != b)
                        .unwrap_or(n.min(wire.len()));
                    panic!(
                        "schema {}, kind {kind}, wire mismatch at {at}, expected {n} bytes, got {}",
                        payload.schema_id,
                        wire.len()
                    );
                }
                match kind {
                    SCHEMA => {
                        self.schemas += 1;
                        assert!(writer.schema(payload.r#type as u64, false));
                        assert_eq!(writer.as_ref().wire().as_slice(), wire);
                    }
                    DICTIONARY => {
                        self.dictionaries += 1;
                        self.deltas += usize::from(step.delta());
                    }
                    RECORD => {
                        self.records += 1;
                        assert!(!step.values().as_slice().is_empty());
                        assert_eq!(step.nodes().as_slice()[0], step.rows());
                        let mut lengths = Vec::new();
                        let mut cells = Vec::new();
                        assert!(
                            s.columns(&mut lengths, &mut cells),
                            "unpack {}",
                            payload.r#type
                        );
                        let end = actual.ends[index] as usize;
                        assert_eq!(&actual.lengths[start..end], lengths);
                        assert_eq!(&actual.cells[offset..offset + cells.len()], cells);
                        if payload.r#type == Kind::LogAttrs as i32
                            || payload.r#type == Kind::NumberDpAttrs as i32
                        {
                            let (width, expected) = if payload.r#type == Kind::LogAttrs as i32 {
                                (2, vec![0, 1])
                            } else {
                                (4, vec![0])
                            };
                            let mut parents = Vec::new();
                            assert!(beacon_ipc::attribute_parents(
                                width,
                                false,
                                &lengths,
                                &cells,
                                &mut parents
                            ));
                            assert_eq!(parents, expected);
                            let mut budget = 0;
                            let mut rows = Vec::new();
                            let mut ranges = Vec::new();
                            let ids: Vec<_> = expected
                                .iter()
                                .flat_map(|v| v.to_le_bytes().into_iter().take(width as usize))
                                .collect();
                            assert_eq!(
                                beacon_ipc::related_rows(
                                    width,
                                    false,
                                    &vec![width as i64; expected.len()],
                                    &ids,
                                    &parents,
                                    &vec![1; parents.len()],
                                    &mut budget,
                                    &mut rows,
                                    &mut ranges
                                ),
                                OK
                            );
                            assert_eq!(rows, (0..parents.len() as u64).collect::<Vec<_>>());
                            for (i, span) in ranges.as_chunks::<2>().0.iter().enumerate() {
                                assert_eq!(*span, [i as u64, 1]);
                            }
                        }
                        start = end;
                        offset += cells.len();
                        let scalar_writer = self
                            .scalar_writers
                            .entry(payload.schema_id.clone())
                            .or_insert_with(|| {
                                Writer::new(
                                    payload.r#type as u64,
                                    false,
                                    compression == IpcCompression::Zstd,
                                    u16::MAX as u64,
                                )
                            });
                        assert!(
                            scalar_writer.batch(step.rows(), &lengths, &cells),
                            "rebuild {}",
                            payload.r#type
                        );
                        self.scalar_streams
                            .entry(payload.schema_id.clone())
                            .or_default()
                            .extend_from_slice(scalar_writer.as_ref().wire().as_slice());
                    }
                    _ => panic!("unexpected IPC message {kind}"),
                }
                if kind != SCHEMA {
                    assert_eq!(step.compressed(), compression == IpcCompression::Zstd);
                    // Rebuild the entire body from normalized, unpadded
                    // columns. The writer never sees the original batch.
                    assert!(writer.encode(
                        kind,
                        step.rows(),
                        step.dict_id(),
                        step.delta(),
                        step.compressed(),
                        step.nodes().as_slice(),
                        step.ranges().as_slice(),
                        step.values().as_slice()
                    ));
                }
                let result = writer.as_ref().wire();
                if compression == IpcCompression::None {
                    assert_eq!(result.as_slice(), wire);
                }
                encoded.extend_from_slice(result.as_slice());
                input = &input[n..];
            }
        }
    }

    fn finish(mut self) {
        assert_eq!(self.schemas, self.streams.len());
        assert!(self.records >= self.schemas);
        for (id, stream) in &mut self.streams {
            assert_eq!(stream.next(EOS), EOS.len() as u64);
            assert!(stream.as_ref().stream().ended());
            assert_eq!(stream.next(EOS), 0);
            let original = self.original.get_mut(id).unwrap();
            let encoded = self.encoded.get_mut(id).unwrap();
            original.extend_from_slice(EOS);
            encoded.extend_from_slice(EOS);
            let scalar_stream = self.scalar_streams.get_mut(id).unwrap();
            scalar_stream.extend_from_slice(EOS);
            let mut rebuilt = StreamReader::try_new(scalar_stream.as_slice(), None).unwrap();
            let expected = StreamReader::try_new(original.as_slice(), None).unwrap();
            let mut decoded = StreamReader::try_new(encoded.as_slice(), None).unwrap();
            for batch in expected {
                let reference = batch.unwrap();
                assert_eq!(reference, decoded.next().unwrap().unwrap());
                assert_eq!(reference, rebuilt.next().unwrap().unwrap());
            }
            assert!(decoded.next().is_none());
            assert!(rebuilt.next().is_none());
        }
    }
}

fn logs(value: &'static str) -> LogRecord {
    let mut log = LogRecord {
        time_unix_ns: Some(42),
        severity: Severity::INFO,
        ..LogRecord::default()
    };
    log.set_body(BODY);
    log.attributes.insert("route", value).unwrap();
    log
}

fn assert_same(expected: &[u8], actual: &[u8]) {
    if expected != actual {
        let at = expected
            .iter()
            .zip(actual)
            .position(|(a, b)| a != b)
            .unwrap_or(expected.len().min(actual.len()));
        let start = at.saturating_sub(12);
        panic!(
            "first difference at {at}, expected {} bytes {:?}, received {} bytes {:?}",
            expected.len(),
            &expected[start..expected.len().min(at + 20)],
            actual.len(),
            &actual[start..actual.len().min(at + 20)]
        );
    }
}

#[test]
fn payload_requires_one_record_and_never_returns_partial_cells() {
    let batch = LogsEncoder::new(EncoderConfig::default())
        .encode_logs(&[logs("/logs")])
        .unwrap();
    let bytes = &batch.arrow_payloads[0].record;
    let mut stream = Stream::new();
    let mut at = 0;
    let record_start = loop {
        let consumed = stream.next(&bytes[at..]) as usize;
        assert!(consumed > 0);
        if stream.as_ref().kind() == RECORD {
            break at;
        }
        at += consumed;
    };
    let repeated = [bytes.as_slice(), &bytes[record_start..]].concat();
    let ended = [bytes.as_slice(), EOS].concat();
    let mut lengths = vec![1];
    let mut cells = vec![0];
    for input in [
        &bytes[..0],
        &bytes[..record_start],
        &bytes[..bytes.len() - 1],
        &repeated,
        &ended,
    ] {
        let mut reader = beacon_ipc::Reader::new();
        let mut read = |input: &[u8], lengths: &mut Vec<i64>, cells: &mut Vec<u8>| {
            reader.payload(input, u64::MAX, u64::MAX, u64::MAX, lengths, cells)
        };
        assert!(!read(input, &mut lengths, &mut cells));
        assert!(lengths.is_empty() && cells.is_empty());
        assert!(!read(bytes, &mut lengths, &mut cells));
    }
}

#[test]
fn receiver_matches_arrow_stream_replacement_and_recovery() {
    use vesper_beacon_arrow::otap::OtapDecoder;
    const LOG_SIGNAL: u64 = 3;
    for compression in [IpcCompression::None, IpcCompression::Zstd] {
        let config = EncoderConfig {
            ipc_compression: compression,
            ..EncoderConfig::default()
        };
        let mut encoder = LogsEncoder::new(config);
        let first = encoder.encode_logs(&[logs("/one"), logs("/one")]).unwrap();
        let second = encoder.encode_logs(&[logs("/two"), logs("/one")]).unwrap();
        let mut replaced = first.clone();
        for p in &mut replaced.arrow_payloads {
            p.schema_id.push_str("-new");
        }
        let mut duplicate = first.clone();
        duplicate
            .arrow_payloads
            .push(first.arrow_payloads[0].clone());
        let mut bad = first.clone();
        bad.arrow_payloads.last_mut().unwrap().record.pop();
        let mut invalid_name = first.clone();
        invalid_name.arrow_payloads[0].schema_id.clear();
        let mut wrong_kind = first.clone();
        wrong_kind.arrow_payloads[0].r#type = Kind::Spans as i32;
        let mut absent = first.clone();
        absent.arrow_payloads.clear();
        let run = |l: DecodeLimits, batches: &[&BatchArrowRecords]| {
            let mut candidate = Receiver::new();
            let mut oracle = OtapDecoder::new(l);
            let mut out = Received {
                signal: 1,
                ends: vec![1],
                lengths: vec![1],
                cells: vec![1],
            };
            for (step, batch) in batches.iter().enumerate() {
                let expected = oracle.decode(batch);
                let ok = out.decode(&mut candidate, l, batch);
                let Received {
                    signal,
                    ends,
                    lengths,
                    cells,
                } = &out;
                assert_eq!(ok, expected.is_ok(), "step {step} {compression:?} {l:?}");
                assert_eq!(candidate.as_ref().streams().len(), oracle.stream_count());
                if ok && !batch.arrow_payloads.is_empty() {
                    assert_eq!(*signal, LOG_SIGNAL);
                    assert_eq!(ends.len(), batch.arrow_payloads.len());
                    assert_eq!(ends.last().copied(), Some(lengths.len() as u64));
                    assert_eq!(
                        lengths.iter().filter(|n| **n > 0).sum::<i64>() as usize,
                        cells.len()
                    );
                } else {
                    assert_eq!(*signal, 0);
                    assert!(ends.is_empty() && lengths.is_empty() && cells.is_empty());
                }
            }
        };
        let defaults = DecodeLimits::default();
        run(
            defaults,
            &[&first, &second, &absent, &replaced, &second, &first],
        );
        for invalid in [&duplicate, &bad, &invalid_name, &wrong_kind] {
            run(defaults, &[&first, invalid, &second, &first]);
        }
        for limits in [
            DecodeLimits {
                max_streams: 0,
                ..defaults
            },
            DecodeLimits {
                max_schema_id_bytes: 0,
                ..defaults
            },
            DecodeLimits {
                max_payloads: 0,
                ..defaults
            },
            DecodeLimits {
                max_payload_bytes: 0,
                ..defaults
            },
            DecodeLimits {
                max_rows: 1,
                ..defaults
            },
            DecodeLimits {
                max_stream_bytes: 1,
                ..defaults
            },
        ] {
            run(limits, &[&first, &second]);
        }
    }
}

#[test]
fn payload_limits_match_arrow_decoder_including_dictionary_charges() {
    use vesper_beacon_arrow::otap::{DecodeLimits, OtapDecoder};
    for compression in [IpcCompression::None, IpcCompression::Zstd] {
        let mut encoder = LogsEncoder::new(EncoderConfig {
            ipc_compression: compression,
            ..EncoderConfig::default()
        });
        let first = encoder.encode_logs(&[logs("/one"), logs("/one")]).unwrap();
        let second = encoder.encode_logs(&[logs("/two"), logs("/one")]).unwrap();
        let run = |limits: DecodeLimits, batches: &[&BatchArrowRecords]| {
            let mut readers = HashMap::new();
            let mut decoder = OtapDecoder::new(limits);
            let mut lengths = Vec::new();
            let mut cells = Vec::new();
            let mut decompressed = 0;
            let mut lifetime = 0;
            for batch in batches {
                let expected = decoder.decode(batch);
                let mut accepted = true;
                for payload in &batch.arrow_payloads {
                    let reader = readers
                        .entry(payload.schema_id.clone())
                        .or_insert_with(beacon_ipc::Reader::new);
                    let before = reader.as_ref().received();
                    if !reader.payload(
                        &payload.record,
                        limits.max_rows as u64,
                        limits.max_decompressed_bytes as u64,
                        limits.max_stream_bytes as u64,
                        &mut lengths,
                        &mut cells,
                    ) {
                        assert!(cells.is_empty() && lengths.is_empty());
                        accepted = false;
                        break;
                    }
                    assert!(!lengths.is_empty());
                    let after = reader.as_ref().received();
                    decompressed =
                        decompressed.max((after - before) as usize - payload.record.len());
                    lifetime = lifetime.max(after as usize);
                }
                assert_eq!(
                    accepted,
                    expected.is_ok(),
                    "{limits:?}, {:?}",
                    expected.err()
                );
                if !accepted {
                    return None;
                }
            }
            Some((decompressed, lifetime))
        };
        let both = [&first, &second];
        let (decoded, total) = run(DecodeLimits::default(), &both).unwrap();
        assert_eq!(decoded > 0, compression == IpcCompression::Zstd);
        let exact = DecodeLimits {
            max_rows: 2,
            max_decompressed_bytes: decoded,
            max_stream_bytes: total,
            ..DecodeLimits::default()
        };
        assert!(run(exact, &both).is_some());
        assert!(
            run(
                DecodeLimits {
                    max_rows: 1,
                    ..exact
                },
                &both
            )
            .is_none()
        );
        assert!(
            run(
                DecodeLimits {
                    max_stream_bytes: total - 1,
                    ..exact
                },
                &both
            )
            .is_none()
        );
        if decoded > 0 {
            assert!(
                run(
                    DecodeLimits {
                        max_decompressed_bytes: decoded - 1,
                        ..exact
                    },
                    &both
                )
                .is_none()
            );
        }
    }
}

#[test]
fn dictionary_replacement_releases_budget_and_deltas_consume_it() {
    const ENTRY_BYTES: u64 = 16;
    const KEY_DICTIONARY: u64 = 0;
    const LIMIT: u64 = ENTRY_BYTES + 1;
    let mut source = Stream::new();
    assert!(source.schema(Kind::LogAttrs as u64, false));
    let mut reader = beacon_ipc::Reader::bounded(LIMIT);
    let mut small = beacon_ipc::Reader::bounded(LIMIT - 1);
    let schema = source.as_ref().wire().as_slice().to_vec();
    for decoder in [&mut reader, &mut small] {
        assert_eq!(decoder.next(&schema), schema.len() as u64);
    }
    let mut cell = Vec::new();
    for (value, delta) in [(b'a', false), (b'b', false), (b'c', true)] {
        let mut data = vec![0, 0, 0, 0, 1, 0, 0, 0];
        data.push(value);
        assert!(source.encode(
            DICTIONARY,
            1,
            KEY_DICTIONARY,
            delta,
            false,
            &[1, 0],
            &[0, 0, 0, 8, 8, 1],
            &data
        ));
        let bytes = source.as_ref().wire().as_slice().to_vec();
        assert_eq!(small.next(&bytes), 0);
        if delta {
            assert_eq!(reader.next(&bytes), 0);
            assert_eq!(reader.next(EOS), 0);
        } else {
            assert_eq!(reader.next(&bytes), bytes.len() as u64);
            assert_eq!(reader.as_ref().retained(), LIMIT);
        }
        assert_eq!(reader.cell(0, 0, &mut cell), 0);
    }
}

#[test]
fn reader_resolves_dictionary_keys_across_batches_and_schema_rollover() {
    const LIMIT: usize = 2;
    const PARENT: u64 = 0;
    const KEY: u64 = 1;
    const TEXT: u64 = 3;
    const INTEGER: u64 = 4;
    const INVALID: u64 = 0;
    const NULL: u64 = 1;
    const VALUE: u64 = 2;
    for compression in [IpcCompression::None, IpcCompression::Zstd] {
        let mut encoder = LogsEncoder::new(EncoderConfig {
            max_dictionary_entries: LIMIT,
            ipc_compression: compression,
            ..EncoderConfig::default()
        });
        let mut readers = HashMap::new();
        let mut cell = Vec::new();
        for route in ["/a", "", "/a", "/c", "/b", "/c"] {
            let batch = encoder.encode_logs(&[logs(route), logs(route)]).unwrap();
            let payload = batch
                .arrow_payloads
                .iter()
                .find(|p| p.r#type == Kind::LogAttrs as i32)
                .unwrap();
            let reader = readers
                .entry(payload.schema_id.clone())
                .or_insert_with(beacon_ipc::Reader::new);
            let mut input = payload.record.as_slice();
            while !input.is_empty() {
                let consumed = reader.next(input) as usize;
                assert!(consumed > 0);
                input = &input[consumed..];
            }
            assert_eq!(reader.as_ref().stream().kind(), RECORD);
            for row in 0..2 {
                assert_eq!(reader.cell(KEY, row, &mut cell), VALUE);
                assert_eq!(cell, b"route");
                assert_eq!(reader.cell(TEXT, row, &mut cell), VALUE);
                assert_eq!(cell, route.as_bytes());
                assert_eq!(reader.cell(PARENT, row, &mut cell), VALUE);
                assert_eq!(cell, (row as u16).to_le_bytes());
                assert_eq!(reader.cell(INTEGER, row, &mut cell), NULL);
                assert!(cell.is_empty());
            }
            assert_eq!(reader.cell(TEXT, 2, &mut cell), INVALID);
            assert_eq!(reader.cell(u64::MAX, 0, &mut cell), INVALID);
        }
        assert_eq!(readers.len(), 2);
        for reader in readers.values_mut() {
            assert_eq!(reader.next(EOS), EOS.len() as u64);
            assert_eq!(reader.cell(KEY, 0, &mut cell), INVALID);
            assert_eq!(reader.next(EOS), 0);
        }
    }
}

#[test]
fn independent_columns_emit_dictionary_deltas_and_roll_over_together() {
    const CAP: usize = 2;
    const KEY: &[u8] = b"route";
    let mut encoder = LogsEncoder::new(EncoderConfig {
        max_dictionary_entries: CAP,
        ..EncoderConfig::default()
    });
    let mut writer = Writer::new(Kind::LogAttrs as u64, false, false, CAP as u64);
    let mut row_writer = Writer::new(Kind::LogAttrs as u64, false, false, CAP as u64);
    for (generation, route) in [(0, "/a"), (0, "/a"), (0, "/b"), (1, "/c"), (1, "/b")] {
        let batch = encoder.encode_logs(&[logs(route), logs(route)]).unwrap();
        let payload = batch
            .arrow_payloads
            .iter()
            .find(|p| p.r#type == Kind::LogAttrs as i32)
            .unwrap();
        let lengths = [
            2,
            2,
            KEY.len() as i64,
            KEY.len() as i64,
            1,
            1,
            route.len() as i64,
            route.len() as i64,
            -1,
            -1,
            -1,
            -1,
            -1,
            -1,
            -1,
            -1,
            -1,
            -1,
        ];
        let mut cells = Vec::new();
        cells.extend_from_slice(&0u16.to_le_bytes());
        cells.extend_from_slice(&1u16.to_le_bytes());
        cells.extend_from_slice(&KEY.repeat(2));
        cells.extend_from_slice(&[schema::value_type::STR; 2]);
        cells.extend_from_slice(&route.as_bytes().repeat(2));
        assert!(writer.batch(2, &lengths, &cells));
        assert_eq!(writer.as_ref().generation(), generation);
        assert_same(&payload.record, writer.as_ref().wire().as_slice());
        let row = [
            2,
            KEY.len() as i64,
            1,
            route.len() as i64,
            -1,
            -1,
            -1,
            -1,
            -1,
        ];
        let mut raw = Vec::new();
        for id in [0u16, 1] {
            raw.extend_from_slice(&id.to_le_bytes());
            raw.extend_from_slice(KEY);
            raw.push(schema::value_type::STR);
            raw.extend_from_slice(route.as_bytes());
        }
        assert!(row_writer.rows(2, &row.repeat(2), &raw));
        assert_eq!(row_writer.as_ref().generation(), generation);
        assert_same(&payload.record, row_writer.as_ref().wire().as_slice());
    }
}

#[test]
fn invalid_cell_shapes_and_dictionary_overflow_never_emit_partial_records() {
    const CAP: u64 = 1;
    let cells = [0, 0, b'a', 0, 0];
    let lengths = [2, 1, 1, -1, -1, -1, -1, -1, -1];
    let mut writer = Writer::new(Kind::LogAttrs as u64, false, false, CAP);
    assert!(!writer.batch(1, &lengths, &cells));
    assert!(writer.as_ref().wire().as_slice().is_empty());
    assert!(!writer.batch(1, &lengths, &cells[..4]));
    let mut writer = Writer::new(Kind::LogAttrs as u64, false, false, CAP);
    let lengths = [
        2, 2, 1, 1, 1, 1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1, -1,
    ];
    assert!(!writer.batch(2, &lengths, &[0, 0, 1, 0, b'a', b'b', 0, 0]));
    assert!(writer.as_ref().wire().as_slice().is_empty());
}

#[test]
fn attribute_runs_use_typed_equality_and_checked_parent_widths() {
    const COLUMNS: usize = 9;
    const DOUBLE_COLUMN: usize = 5;
    const ROWS: usize = 2;
    for width in [2usize, 4] {
        for (a, b, repeated) in [
            (0.0_f64, -0.0_f64, true),
            (f64::NAN, f64::NAN, false),
            (f64::INFINITY, f64::INFINITY, true),
            (0.5, -0.5, false),
        ] {
            let mut lengths = [-1; ROWS * COLUMNS];
            lengths[..ROWS].fill(width as i64);
            lengths[ROWS..ROWS * 3].fill(1);
            lengths[ROWS * DOUBLE_COLUMN..ROWS * (DOUBLE_COLUMN + 1)].fill(8);
            let mut cells = Vec::new();
            for raw in [7u32, 2] {
                cells.extend_from_slice(&raw.to_le_bytes()[..width]);
            }
            cells.extend_from_slice(b"kk");
            cells.extend_from_slice(&[schema::value_type::DOUBLE; ROWS]);
            cells.extend_from_slice(&a.to_le_bytes());
            cells.extend_from_slice(&b.to_le_bytes());
            let mut parents = Vec::new();
            for plain in [false, true] {
                assert!(beacon_ipc::attribute_parents(
                    width as u64,
                    plain,
                    &lengths,
                    &cells,
                    &mut parents
                ));
                assert_eq!(parents, [7, if repeated && !plain { 9 } else { 2 }]);
            }
            cells[..width].fill(u8::MAX);
            assert_eq!(
                beacon_ipc::attribute_parents(width as u64, false, &lengths, &cells, &mut parents),
                !repeated
            );
            cells.pop();
            assert!(!beacon_ipc::attribute_parents(
                width as u64,
                false,
                &lengths,
                &cells,
                &mut parents
            ));
            assert!(parents.is_empty());
        }
    }
}

// The Rust writer supplies the wire IDs. The input row positions supply
// the independently known absolute IDs, including gaps between parents.
fn check_child_ids(batch: &BatchArrowRecords, kind: Kind, config: EncoderConfig, expected: &[u32]) {
    let plain = config.id_encoding == IdEncoding::Plain;
    let payload = batch
        .arrow_payloads
        .iter()
        .find(|p| p.r#type == kind as i32)
        .unwrap();
    let mut lengths = Vec::new();
    let mut cells = Vec::new();
    assert!(beacon_ipc::Reader::new().payload(
        &payload.record,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        &mut lengths,
        &mut cells
    ));
    let mut parents = Vec::new();
    assert!(beacon_ipc::child_parents(
        kind as u64,
        plain,
        false,
        &lengths,
        &cells,
        &mut parents
    ));
    assert_eq!(parents, expected);
    let n = expected.len();
    let start = lengths[..n]
        .iter()
        .map(|&len| len.max(0) as usize)
        .sum::<usize>();
    let width = lengths[n] as usize;
    let wire = cells[start..start + n * width].to_vec();
    for (i, id) in expected.iter().enumerate() {
        let at = start + i * width;
        cells[at..at + width].copy_from_slice(&id.to_le_bytes()[..width]);
    }
    assert!(beacon_ipc::child_parents(
        kind as u64,
        plain,
        true,
        &lengths,
        &cells,
        &mut parents
    ));
    let encoded: Vec<_> = parents
        .iter()
        .flat_map(|id| id.to_le_bytes().into_iter().take(width))
        .collect();
    assert_eq!(encoded, wire);
    cells[start..start + encoded.len()].copy_from_slice(&encoded);
    let compressed = config.ipc_compression == IpcCompression::Zstd;
    let mut writer = Writer::new(
        kind as u64,
        plain,
        compressed,
        config.max_dictionary_entries as u64,
    );
    assert!(writer.batch(n as u64, &lengths, &cells));
    let output = writer.as_ref().wire();
    if !compressed {
        assert_same(&payload.record, output.as_slice());
    }
    let read = |data: &[u8]| {
        let stream = [data, EOS].concat();
        let mut batches = StreamReader::try_new(stream.as_slice(), None).unwrap();
        let batch = batches.next().unwrap().unwrap();
        assert!(batches.next().is_none());
        batch
    };
    assert_eq!(read(&payload.record), read(output.as_slice()));
    for end in 0..cells.len() {
        assert!(!beacon_ipc::child_parents(
            kind as u64,
            plain,
            false,
            &lengths,
            &cells[..end],
            &mut parents
        ));
        assert!(parents.is_empty());
    }
}

// Read absolute values from the plain Rust stream. The adapter changes only
// the traversal order. The expected stream is a separate Rust encoding.
fn absolute_rows(record: &[u8]) -> (usize, Vec<i64>, Vec<u8>) {
    let mut reader = beacon_ipc::Reader::new();
    let mut lengths = Vec::new();
    let mut bytes = Vec::new();
    assert!(reader.payload(
        record,
        u64::MAX,
        u64::MAX,
        u64::MAX,
        &mut lengths,
        &mut bytes
    ));
    let rows = reader.as_ref().stream().rows() as usize;
    let mut cursor = 0;
    let cells = lengths
        .iter()
        .map(|&len| {
            let start = cursor;
            cursor += len.max(0) as usize;
            &bytes[start..cursor]
        })
        .collect::<Vec<_>>();
    assert_eq!(cursor, bytes.len());
    let mut sizes = Vec::new();
    let mut raw = Vec::new();
    for row in 0..rows {
        for index in (row..lengths.len()).step_by(rows) {
            sizes.push(lengths[index]);
            raw.extend_from_slice(cells[index]);
        }
    }
    (rows, sizes, raw)
}

fn compare_rows(
    plain: &BatchArrowRecords,
    expected: &BatchArrowRecords,
    config: EncoderConfig,
) -> usize {
    assert_eq!(plain.arrow_payloads.len(), expected.arrow_payloads.len());
    for (source, target) in plain.arrow_payloads.iter().zip(&expected.arrow_payloads) {
        assert_eq!(source.r#type, target.r#type);
        let (rows, sizes, raw) = absolute_rows(&source.record);
        let compressed = config.ipc_compression == IpcCompression::Zstd;
        let mut writer = Writer::new(
            target.r#type as u64,
            config.id_encoding == IdEncoding::Plain,
            compressed,
            config.max_dictionary_entries as u64,
        );
        assert!(
            writer.rows(rows as u64, &sizes, &raw),
            "payload {}",
            target.r#type
        );
        let output = writer.as_ref().wire();
        if !compressed {
            assert_same(&target.record, output.as_slice());
        }
        let decode = |data: &[u8]| {
            let stream = [data, EOS].concat();
            StreamReader::try_new(stream.as_slice(), None)
                .unwrap()
                .collect::<Result<Vec<_>, _>>()
                .unwrap()
        };
        assert_eq!(decode(&target.record), decode(output.as_slice()));
    }
    expected.arrow_payloads.len()
}

#[test]
fn planned_rows_match_rust_arrow_batches() {
    let pool = SpanPool::<2>::new(17, NonZeroU64::MIN, 1).unwrap();
    let mut ring = TelemetryRing::<2>::default();
    pool.start_span(None, SpanSchema::Request, 1_000, 10)
        .unwrap()
        .finish_ok(&mut ring, 25, PrimaryAttribute::ItemCount(10))
        .unwrap();
    let mut spans = vec![OtapSpan::from(ring.records().next().unwrap()); 6];
    for (row, name, trace) in [
        (1, "start", 7),
        (1, "start", 7),
        (3, "start", 7),
        (4, "λ", 8),
        (5, "λ", 8),
    ] {
        let mut event = SpanEvent::new(name, 1_001);
        event.attributes.insert("attempt", 3i64).unwrap();
        spans[row].events.push(event);
        let mut link = SpanLink::new(trace, row as u64);
        link.attributes.insert("peer", "λ").unwrap();
        spans[row].links.push(link);
    }
    let histogram = vesper_beacon::FastLogHistogram::default();
    let exponential = vesper_beacon::ExponentialHistogram::default();
    let mut points = Vec::new();
    for value in [
        NumberValue::Int(0),
        NumberValue::Int(0),
        NumberValue::Int(0),
        NumberValue::Double(0.0),
        NumberValue::Double(-0.0),
        NumberValue::Double(f64::NAN),
        NumberValue::Double(f64::NAN),
        NumberValue::Double(f64::INFINITY),
        NumberValue::Double(f64::INFINITY),
    ] {
        let mut point = NumberPoint::gauge("work", "", 20, NumberValue::Int(5));
        let mut exemplar = Exemplar::new(19, value);
        exemplar
            .filtered_attributes
            .insert("region", "west")
            .unwrap();
        point.attributes.insert("name", "work").unwrap();
        point.exemplars.push(exemplar.clone());
        points.push(point.into());
        let mut hist = HistogramPoint::new("latency", "ns", 10, 20, &histogram);
        hist.attributes.insert("name", "latency").unwrap();
        hist.exemplars.push(exemplar.clone());
        points.push(hist.into());
        let mut exp = ExpHistogramPoint::from_histogram("duration", "ns", 10, 20, &exponential);
        exp.attributes.insert("name", "duration").unwrap();
        exp.exemplars.push(exemplar);
        points.push(exp.into());
    }
    let groups = ["a", "b", "c"].map(|name| {
        let mut resource = Resource::default();
        resource.attributes.insert("host", name).unwrap();
        let mut scope = Scope::default();
        scope.attributes.insert("service", "search").unwrap();
        ResourceGroup::single(
            resource,
            scope,
            vec![logs("λ"), LogRecord::default(), logs("λ")],
        )
    });
    let plain = EncoderConfig {
        id_encoding: IdEncoding::Plain,
        ..EncoderConfig::default()
    };
    let trace_rows = TraceEncoder::new(plain).encode_spans(&spans).unwrap();
    let metric_rows = MetricsEncoder::new(plain).encode_points(&points).unwrap();
    let log_rows = LogsEncoder::new(plain).encode(&groups).unwrap();
    const PAYLOAD_KINDS: usize = 23;
    let kinds = [&trace_rows, &metric_rows, &log_rows]
        .into_iter()
        .flat_map(|batch| batch.arrow_payloads.iter().map(|payload| payload.r#type))
        .collect::<std::collections::HashSet<_>>();
    assert_eq!(kinds.len(), PAYLOAD_KINDS);
    let mut cases = 0;
    for id_encoding in [IdEncoding::Plain, IdEncoding::Transport] {
        for ipc_compression in [IpcCompression::None, IpcCompression::Zstd] {
            let config = EncoderConfig {
                id_encoding,
                ipc_compression,
                ..EncoderConfig::default()
            };
            let traces = TraceEncoder::new(config).encode_spans(&spans).unwrap();
            cases += compare_rows(&trace_rows, &traces, config);
            cases += compare_rows(
                &log_rows,
                &LogsEncoder::new(config).encode(&groups).unwrap(),
                config,
            );
            for kind in [Kind::SpanEvents, Kind::SpanLinks] {
                check_child_ids(&traces, kind, config, &[1, 1, 3, 4, 5]);
            }
            let metrics = MetricsEncoder::new(config).encode_points(&points).unwrap();
            cases += compare_rows(&metric_rows, &metrics, config);
            for kind in [
                Kind::NumberDpExemplars,
                Kind::HistogramDpExemplars,
                Kind::ExpHistogramDpExemplars,
            ] {
                check_child_ids(&metrics, kind, config, &[0, 1, 2, 3, 4, 5, 6, 7, 8]);
            }
        }
    }
    println!("\nflip-gate differential differences=0 cases={cases}");
}

#[test]
fn planned_rows_reject_partial_cells_and_backwards_ids() {
    let sizes = [2, 1, 1, 1, -1, -1, -1, -1, -1];
    let mut bytes = [7, 0, b'k', schema::value_type::STR, b'v'];
    let writer = || Writer::new(Kind::LogAttrs as u64, false, false, 8);
    let mut stream = writer();
    assert!(stream.rows(1, &sizes, &bytes));
    assert!(stream.rows(1, &sizes, &bytes));
    for end in 0..bytes.len() {
        assert!(!writer().rows(1, &sizes, &bytes[..end]));
    }
    assert!(!writer().rows(1, &sizes[..sizes.len() - 1], &bytes));
    assert!(!writer().rows(0, &sizes, &bytes));
    let mut both = bytes.to_vec();
    bytes[0] -= 1;
    both.extend_from_slice(&bytes);
    assert!(!stream.rows(2, &sizes.repeat(2), &both));
    assert!(stream.as_ref().failed());
    assert!(stream.as_ref().row_indices().as_slice().is_empty());
    assert!(stream.as_ref().wire().as_slice().is_empty());
    assert!(!stream.rows(1, &sizes, &bytes));
    assert!(Writer::new(Kind::LogAttrs as u64, true, false, 8).rows(2, &sizes.repeat(2), &both));
}

#[test]
#[ignore = "optimized ABBA timing of an uncompressed logs payload"]
fn abba_planned_logs() {
    use std::{hint::black_box, time::Instant};
    const ROWS: usize = 256;
    const WARMUP: usize = 3;
    const PAIRS: usize = 30;
    const WINDOW: usize = 32;
    let logs: Vec<_> = (0..ROWS)
        .map(|i| {
            let mut log = LogRecord {
                time_unix_ns: Some(i as u64),
                severity: Severity::INFO,
                event_name: Some("request"),
                ..LogRecord::default()
            };
            log.set_body(BODY);
            log
        })
        .collect();
    let config = EncoderConfig::default();
    let plain = EncoderConfig {
        id_encoding: IdEncoding::Plain,
        ..config
    };
    let input = LogsEncoder::new(plain).encode_logs(&logs).unwrap();
    assert_eq!(input.arrow_payloads.len(), 1);
    let (rows, sizes, raw) = absolute_rows(&input.arrow_payloads[0].record);
    assert_eq!(rows, ROWS);
    let rust = || {
        LogsEncoder::new(config)
            .encode_logs(black_box(&logs))
            .unwrap()
    };
    let vesper = || {
        let mut writer = Writer::new(
            Kind::Logs as u64,
            false,
            false,
            config.max_dictionary_entries as u64,
        );
        assert!(writer.rows(rows as u64, black_box(&sizes), black_box(&raw)));
        writer
    };
    assert_same(
        &rust().arrow_payloads[0].record,
        vesper().as_ref().wire().as_slice(),
    );
    fn measure<T>(f: &impl Fn() -> T, count: usize) -> u128 {
        let start = Instant::now();
        for _ in 0..count {
            black_box(f());
        }
        start.elapsed().as_nanos()
    }
    measure(&rust, WARMUP);
    measure(&vesper, WARMUP);
    let mut pairs = Vec::with_capacity(PAIRS);
    for _ in 0..PAIRS {
        let first = measure(&rust, WINDOW);
        let middle = measure(&vesper, WINDOW) + measure(&vesper, WINDOW);
        let last = measure(&rust, WINDOW);
        pairs.push(format!("{}:{middle}", first + last));
    }
    println!("\nflip-gate pairs planned_logs {}", pairs.join(" "));
}

#[test]
fn child_parent_failures_leave_no_partial_column() {
    let mut parents = vec![1];
    let events = Kind::SpanEvents as u64;
    let lengths = [-1, -1, 2, 2, -1, -1, 1, 1, -1, -1];
    let cells = [255, 255, 1, 0, b'a', b'a'];
    for encode in [false, true] {
        assert!(!beacon_ipc::child_parents(
            events,
            false,
            encode,
            &lengths,
            &cells,
            &mut parents
        ));
        assert!(parents.is_empty());
        assert!(beacon_ipc::child_parents(
            events,
            true,
            encode,
            &lengths,
            &cells,
            &mut parents
        ));
        assert_eq!(parents, [u16::MAX as u32, 1]);
    }
    for bad in [b"\xffa", b"a\xff"] {
        let mut malformed = cells;
        malformed[4..].copy_from_slice(bad);
        assert!(!beacon_ipc::child_parents(
            events,
            true,
            false,
            &lengths,
            &malformed,
            &mut parents
        ));
        assert!(parents.is_empty());
    }
    for kind in [
        Kind::NumberDpExemplars,
        Kind::HistogramDpExemplars,
        Kind::ExpHistogramDpExemplars,
    ] {
        let missing = [-1, 4, 8, -1, -1, -1, -1];
        assert!(!beacon_ipc::child_parents(
            kind as u64,
            false,
            false,
            &missing,
            &[0; 12],
            &mut parents
        ));
        assert!(parents.is_empty());
        let both = [-1, -1, 4, 4, 8, 8, 8, 8, 8, 8, -1, -1, -1, -1];
        let mut cells = [0; 56];
        cells[..8].copy_from_slice(&[7, 0, 0, 0, 2, 0, 0, 0]);
        cells[48..].copy_from_slice(&1f64.to_le_bytes());
        assert!(beacon_ipc::child_parents(
            kind as u64,
            false,
            false,
            &both,
            &cells,
            &mut parents
        ));
        assert_eq!(parents, [7, 9]);
        cells[..4].fill(255);
        assert!(!beacon_ipc::child_parents(
            kind as u64,
            false,
            false,
            &both,
            &cells,
            &mut parents
        ));
        assert!(parents.is_empty());
    }
}

fn corpus(ipc_compression: IpcCompression) {
    let config = EncoderConfig {
        ipc_compression,
        ..EncoderConfig::default()
    };
    let mut peer = Peer::default();
    let mut encoder = LogsEncoder::new(config);
    for route in ["/home", "/home", "/logs"] {
        let batch = encoder.encode_logs(&[logs(route), logs(route)]).unwrap();
        peer.accept(batch, ipc_compression);
    }
    assert!(peer.dictionaries > 0 && peer.deltas > 0);
    peer.finish();

    let mut peer = Peer::default();
    let mut gauge = NumberPoint::gauge("queue.depth", "1", 50, NumberValue::Int(7));
    gauge.attributes.insert("queue", "fast").unwrap();
    let mut metrics = MetricsEncoder::new(config);
    peer.accept(
        metrics.encode_points(&[gauge.into()]).unwrap(),
        ipc_compression,
    );
    peer.finish();

    let mut peer = Peer::default();
    let mut histogram = vesper_beacon::FastLogHistogram::default();
    for value in [0, 3, 15, 16, 1_000, 1_000, 123_456_789] {
        histogram
            .record_with_exemplar(value, NonZeroU64::MIN)
            .unwrap();
    }
    let empty = vesper_beacon::FastLogHistogram::default();
    let points = [
        vesper_beacon_arrow::otap::HistogramPoint::new("latency", "ns", 10, 20, &histogram),
        vesper_beacon_arrow::otap::HistogramPoint::new("idle", "", 10, 20, &empty),
    ];
    let mut metrics = MetricsEncoder::new(config);
    for _ in 0..2 {
        peer.accept(metrics.encode_histograms(&points).unwrap(), ipc_compression);
    }
    peer.finish();

    let mut peer = Peer::default();
    let pool = SpanPool::<2>::new(17, NonZeroU64::MIN, 1).unwrap();
    let mut ring = TelemetryRing::<2>::default();
    pool.start_span(None, SpanSchema::Request, 1_000, 10)
        .unwrap()
        .finish_ok(&mut ring, 25, PrimaryAttribute::ItemCount(10))
        .unwrap();
    let mut span = OtapSpan::from(ring.records().next().unwrap());
    span.events.push(SpanEvent::new("accepted", 1_001));
    let mut traces = TraceEncoder::new(config);
    peer.accept(traces.encode_spans(&[span]).unwrap(), ipc_compression);
    peer.finish();
}

#[test]
fn v5_streams() {
    corpus(IpcCompression::None);
}

#[test]
fn zstd_streams() {
    corpus(IpcCompression::Zstd);
}

#[test]
fn malformed_metadata_and_wrong_order_poison_the_stream() {
    let batch = LogsEncoder::new(EncoderConfig::default())
        .encode_logs(&[logs("/logs")])
        .unwrap();
    let bytes = &batch.arrow_payloads[0].record;
    let mut s = Stream::new();
    let n = s.next(bytes) as usize;
    assert!(n > 0);
    assert_eq!(s.next(bytes), 0);
    assert!(s.as_ref().failed());
    assert_eq!(s.next(&bytes[n..]), 0);
    assert_eq!(Stream::new().next(&bytes[n..]), 0);
    assert_eq!(Stream::new().next(&bytes[..n - 1]), 0);
    let mut corrupt = bytes.clone();
    let prefix = EOS.len();
    corrupt[prefix..prefix + size_of::<u32>()].fill(u8::MAX);
    assert_eq!(Stream::new().next(&corrupt), 0);
}
