//! The OTAP encoders against recorded Arrow IPC streams. The recording in
//! `tests/goldens/otap_streams.bin` was written by the arrow-rs
//! `StreamWriter` (version 56.2.0), so it is an independent oracle for the
//! stream bytes: schema, dictionary (and delta dictionary) and record
//! messages, and dictionary generation changes.
//!
//! Uncompressed payloads must match byte for byte. Zstd frames are free to
//! differ between compressors, so compressed payloads are compared as the
//! record batches they decode to.

use arrow_array::RecordBatch;
use arrow_ipc::reader::StreamReader;
use core::num::NonZeroU64;
use std::collections::BTreeMap;
use vesper_beacon::*;
use vesper_beacon_arrow::otap::proto::{BatchArrowRecords, ProtoMessage};
use vesper_beacon_arrow::otap::*;

const GOLDEN: &[u8] = include_bytes!("goldens/otap_streams.bin");
/// Writes the recording instead of checking it.
const BLESS_ENV: &str = "VESPER_BLESS_GOLDEN";

fn record(span_id: u64, parent: u64, start: u64, end: u64) -> SpanRecord {
    let pool = SpanPool::<2>::new(
        0xaaaa_0000_0000_0000_0000_0000_0000_0001,
        NonZeroU64::new(span_id).unwrap(),
        1,
    )
    .unwrap();
    let mut ring = TelemetryRing::<2>::default();
    let span = pool
        .start_span(None, SpanSchema::Request, start, 10)
        .unwrap();
    span.finish_ok(&mut ring, end, PrimaryAttribute::ItemCount(end))
        .unwrap();
    let mut r = ring.records().next().unwrap();
    r.parent_span_id = parent;
    r
}

fn attrs(pairs: &[(&'static str, &'static str)]) -> Attributes {
    let mut a = Attributes::new();
    for (k, v) in pairs {
        a.insert(k, *v).unwrap();
    }
    a
}

fn every_value() -> Attributes {
    let mut a = Attributes::new();
    a.insert("a.str", "text").unwrap();
    a.insert("a.int", -5i64).unwrap();
    a.insert("a.double", 2.5f64).unwrap();
    a.insert("a.zero", 0.0f64).unwrap();
    a.insert("a.bool", true).unwrap();
    a.insert_value("a.bytes", AttributeValue::bytes(b"\x00\x01raw"))
        .unwrap();
    a.insert_value(
        "a.slice",
        AttributeValue::slice([AttributeValue::Int(1), AttributeValue::Static("x")]).unwrap(),
    )
    .unwrap();
    a.insert_value(
        "a.map",
        AttributeValue::map([("k", AttributeValue::Bool(false))]).unwrap(),
    )
    .unwrap();
    a
}

/// Two resources and three scopes of spans with events and links. `round`
/// adds new dictionary values so later batches send dictionary deltas.
fn traces(round: usize) -> Vec<ResourceGroup<OtapSpan>> {
    const ROUTES: [&str; 6] = ["/users", "/orders", "/carts", "/items", "/pay", "/search"];
    const EVENTS: [&str; 4] = ["accepted", "parsed", "queued", "sent"];
    let api = Resource {
        attributes: attrs(&[("service.name", "api"), ("deployment.environment", "prod")]),
        schema_url: Some("https://opentelemetry.io/schemas/1.26.0"),
        dropped_attributes_count: 1,
    };
    let http = Scope {
        name: Some("vesper.http"),
        version: Some("0.1.0"),
        attributes: attrs(&[("library.kind", "server")]),
        dropped_attributes_count: 2,
        schema_url: Some("https://opentelemetry.io/schemas/1.25.0"),
    };
    let base = 1_000 * (round as u64 + 1);
    let mut server = OtapSpan::from(record(1, 0, base, 25));
    server.kind = SpanKind::Server;
    server.trace_state = Some(TraceState::parse("vendor=abc, other@tenant=x:1").unwrap());
    server.dropped_attributes_count = 3;
    server.dropped_events_count = 4;
    server.dropped_links_count = 5;
    server
        .attributes
        .insert("http.route", ROUTES[round % ROUTES.len()])
        .unwrap();
    let mut accepted = SpanEvent::new(EVENTS[round % EVENTS.len()], base + 5);
    accepted.attributes = every_value();
    accepted.dropped_attributes_count = 6;
    server.events.push(accepted);
    server.events.push(SpanEvent::new("parsed", base + 7));
    let mut link = SpanLink::new(0xbbbb_0000_0000_0000_0000_0000_0000_0002, 77);
    link.trace_state = Some(TraceState::parse("k=v").unwrap());
    link.flags = Some(0x301);
    link.attributes.insert("link.reason", "retry").unwrap();
    link.dropped_attributes_count = 7;
    server.links.push(link);
    let mut client = OtapSpan::from(record(2, 1, base + 10, 40));
    client.kind = SpanKind::Client;
    client
        .events
        .push(SpanEvent::new(EVENTS[round % EVENTS.len()], base + 11));
    client
        .links
        .push(SpanLink::new(0xbbbb_0000_0000_0000_0000_0000_0000_0002, 78));
    let mut query = OtapSpan::from(record(3, 2, base + 20, 45));
    query.kind = SpanKind::Internal;
    query
        .attributes
        .insert("http.route", ROUTES[(round + 1) % ROUTES.len()])
        .unwrap();
    let job = OtapSpan::from(record(4, 0, base + 30, 50));
    vec![
        ResourceGroup {
            resource: api,
            scopes: vec![
                ScopeGroup {
                    scope: http.clone(),
                    items: vec![server, client],
                },
                ScopeGroup {
                    scope: Scope {
                        name: Some("vesper.db"),
                        ..Scope::default()
                    },
                    items: vec![query],
                },
            ],
        },
        ResourceGroup::single(Resource::default(), http, vec![job]),
    ]
}

fn logs(round: usize) -> Vec<ResourceGroup<LogRecord>> {
    const NAMES: [&str; 5] = ["login", "logout", "refresh", "failed", "locked"];
    let mut a = LogRecord {
        time_unix_ns: Some(100 + round as u64),
        observed_time_unix_ns: Some(101),
        trace_id: Some(0x1234),
        span_id: Some(0x56),
        severity: Severity::ERROR,
        severity_text: Some("ERROR"),
        flags: 1,
        event_name: Some(NAMES[round % NAMES.len()]),
        dropped_attributes_count: 2,
        ..LogRecord::default()
    };
    a.set_body("login failed");
    a.attributes = every_value();
    let mut b = LogRecord {
        severity: Severity::INFO,
        ..LogRecord::default()
    };
    b.set_body(2.5f64);
    let c = LogRecord {
        body: Some(AttributeValue::Int(7)),
        ..LogRecord::default()
    };
    let d = LogRecord {
        body: Some(AttributeValue::map([("n", AttributeValue::Int(round as i64))]).unwrap()),
        ..LogRecord::default()
    };
    vec![ResourceGroup::single(
        Resource {
            attributes: attrs(&[("service.name", "auth")]),
            ..Resource::default()
        },
        Scope::default(),
        vec![a, b, c, d, LogRecord::default()],
    )]
}

fn metrics<'a>(
    histogram: &'a FastLogHistogram,
    exponential: &ExponentialHistogram,
    round: usize,
) -> Vec<ResourceGroup<MetricPoint<'a>>> {
    const UNITS: [&str; 4] = ["ms", "By", "1", "s"];
    let now = 5_000 + round as u64;
    let unit = UNITS[round % UNITS.len()];
    let mut gauge = NumberPoint::gauge("cpu.load", unit, now, NumberValue::Double(0.75));
    gauge.description = Some("load");
    gauge.attributes = attrs(&[("core", "0")]);
    let mut exemplar = Exemplar::new(now - 1, NumberValue::Int(3));
    exemplar.span_id = Some(9);
    exemplar.trace_id = Some(0x99);
    exemplar.filtered_attributes = attrs(&[("why", "sampled")]);
    gauge.exemplars.push(exemplar.clone());
    let mut again = gauge.clone();
    again.time_unix_ns += 1;
    again.value = NumberValue::Int(4);
    let mut sum = NumberPoint::gauge("requests", "1", now, NumberValue::Int(12));
    sum.kind = NumberKind::Sum {
        monotonic: true,
        temporality: Temporality::Delta,
    };
    sum.start_unix_ns = Some(1);
    let mut hist =
        HistogramPoint::new("latency", unit, 1, now, histogram).with_bin_exemplars(now, Some(0x55));
    hist.attributes = attrs(&[("route", "/users")]);
    let mut exp = ExpHistogramPoint::from_histogram("size", unit, 1, now, exponential);
    exp.attributes = attrs(&[("route", "/orders")]);
    exp.exemplars.push(exemplar);
    vec![ResourceGroup::single(
        Resource::default(),
        Scope::default(),
        vec![
            gauge.into(),
            again.into(),
            sum.into(),
            hist.into(),
            exp.into(),
        ],
    )]
}

/// Every batch of one scenario, in order.
fn scenario(config: EncoderConfig) -> Vec<BatchArrowRecords> {
    let mut histogram = FastLogHistogram::default();
    let mut exponential = ExponentialHistogram::default();
    for (span, value) in (1..).zip([0, 1, 7, 900, 65_000, 1 << 40]) {
        histogram
            .record_with_exemplar(value, NonZeroU64::new(span).unwrap())
            .unwrap();
        exponential.record(value).unwrap();
    }
    let mut out = Vec::new();
    let mut spans = TraceEncoder::new(config);
    let mut points = MetricsEncoder::new(config);
    let mut records = LogsEncoder::new(config);
    // Repeated rounds reuse dictionaries, add delta entries and, with a
    // small dictionary cap, move to new stream generations.
    for round in [0, 0, 1, 2, 3, 0] {
        out.push(spans.encode(&traces(round)).unwrap());
        out.push(
            points
                .encode_metrics(&metrics(&histogram, &exponential, round))
                .unwrap(),
        );
        out.push(records.encode(&logs(round)).unwrap());
    }
    out.push(spans.encode_spans(&[]).unwrap());
    out.push(records.encode_logs(&[]).unwrap());
    spans.reset();
    out.extend(spans.encode_split(&traces(1)).unwrap());
    out
}

fn configs() -> Vec<EncoderConfig> {
    let mut configs = Vec::new();
    for id_encoding in [IdEncoding::Transport, IdEncoding::Plain] {
        for ipc_compression in [IpcCompression::None, IpcCompression::Zstd] {
            for max_dictionary_entries in [4096, 8] {
                configs.push(EncoderConfig {
                    id_encoding,
                    ipc_compression,
                    max_dictionary_entries,
                    ..EncoderConfig::default()
                });
            }
        }
    }
    configs
}

fn put(out: &mut Vec<u8>, bytes: &[u8]) {
    out.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
    out.extend_from_slice(bytes);
}
fn take<'a>(rest: &mut &'a [u8]) -> &'a [u8] {
    let (len, tail) = rest.split_at(size_of::<u32>());
    let (bytes, tail) = tail.split_at(u32::from_le_bytes(len.try_into().unwrap()) as usize);
    *rest = tail;
    bytes
}

/// The record batches of every stream, keyed by schema id.
fn decoded(batches: &[BatchArrowRecords]) -> BTreeMap<String, Vec<RecordBatch>> {
    // Each signal's encoder numbers its own generations, so a stream is named
    // by the batch's main payload type too.
    let mut streams = BTreeMap::<String, Vec<u8>>::new();
    for batch in batches {
        for payload in &batch.arrow_payloads {
            streams
                .entry(format!(
                    "{}/{}/{}",
                    batch.arrow_payloads[0].r#type, payload.r#type, payload.schema_id
                ))
                .or_default()
                .extend_from_slice(&payload.record);
        }
    }
    streams
        .into_iter()
        .map(|(id, bytes)| {
            let reader = StreamReader::try_new(bytes.as_slice(), None).unwrap();
            (id, reader.map(Result::unwrap).collect())
        })
        .collect()
}

#[test]
fn encoders_match_the_recorded_arrow_streams() {
    if std::env::var_os(BLESS_ENV).is_some() {
        let mut out = Vec::new();
        for config in configs() {
            let batches = scenario(config);
            out.extend_from_slice(&(batches.len() as u32).to_le_bytes());
            for batch in &batches {
                put(&mut out, &batch.encode_to_vec());
            }
        }
        std::fs::write(
            concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/tests/goldens/otap_streams.bin"
            ),
            out,
        )
        .unwrap();
        return;
    }
    let mut rest = GOLDEN;
    for (index, config) in configs().into_iter().enumerate() {
        let (count, tail) = rest.split_at(size_of::<u32>());
        rest = tail;
        let expected: Vec<BatchArrowRecords> = (0..u32::from_le_bytes(count.try_into().unwrap()))
            .map(|_| BatchArrowRecords::decode(take(&mut rest)).unwrap())
            .collect();
        let actual = scenario(config);
        assert_eq!(actual.len(), expected.len(), "config {index}");
        for (number, (a, e)) in actual.iter().zip(&expected).enumerate() {
            assert_eq!(a.batch_id, e.batch_id, "config {index} batch {number}");
            let heads = |b: &BatchArrowRecords| -> Vec<(i32, String)> {
                b.arrow_payloads
                    .iter()
                    .map(|p| (p.r#type, p.schema_id.clone()))
                    .collect()
            };
            assert_eq!(heads(a), heads(e), "config {index} batch {number}");
            if config.ipc_compression == IpcCompression::None {
                for (x, y) in a.arrow_payloads.iter().zip(&e.arrow_payloads) {
                    assert_eq!(
                        x.record, y.record,
                        "config {index} batch {number} payload {}",
                        x.schema_id
                    );
                }
            }
        }
        assert_eq!(decoded(&actual), decoded(&expected), "config {index}");
    }
    assert!(rest.is_empty());
}
