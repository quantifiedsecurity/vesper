//! Differential against the OTAP streams emitted by the Arrow Rust writer.
//! Every payload is a fragment of one long-lived stream per schema ID.
use arrow_ipc::reader::StreamReader;
use beacon_ipc::Stream;
use core::num::NonZeroU64;
use std::collections::HashMap;
use vesper_beacon::{PrimaryAttribute, SpanPool, SpanSchema, TelemetryRing};
use vesper_beacon_arrow::otap::proto::BatchArrowRecords;
use vesper_beacon_arrow::otap::{
    EncoderConfig, IpcCompression, LogRecord, LogsEncoder, MetricsEncoder, NumberPoint,
    NumberValue, OtapSpan, Severity, SpanEvent, TraceEncoder,
};

const SCHEMA: u64 = 1;
const DICTIONARY: u64 = 2;
const RECORD: u64 = 3;
const EOS: &[u8] = &[255, 255, 255, 255, 0, 0, 0, 0];
const BODY: &str = "telemetry";

#[derive(Default)]
struct Peer {
    streams: HashMap<String, Stream>,
    writers: HashMap<String, Stream>,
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
        for payload in batch.arrow_payloads {
            let s = self
                .streams
                .entry(payload.schema_id.clone())
                .or_insert_with(Stream::new);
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
                let step = s.as_ref();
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
                        assert_eq!(writer.next(wire), n as u64);
                    }
                    DICTIONARY => {
                        self.dictionaries += 1;
                        self.deltas += usize::from(step.delta());
                    }
                    RECORD => {
                        self.records += 1;
                        assert!(!step.values().as_slice().is_empty());
                        assert_eq!(step.nodes().as_slice()[0], step.rows());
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
            assert!(stream.as_ref().ended());
            assert_eq!(stream.next(EOS), 0);
            let original = self.original.get_mut(id).unwrap();
            let encoded = self.encoded.get_mut(id).unwrap();
            original.extend_from_slice(EOS);
            encoded.extend_from_slice(EOS);
            let expected = StreamReader::try_new(original.as_slice(), None).unwrap();
            let mut decoded = StreamReader::try_new(encoded.as_slice(), None).unwrap();
            for batch in expected {
                assert_eq!(batch.unwrap(), decoded.next().unwrap().unwrap());
            }
            assert!(decoded.next().is_none());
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
