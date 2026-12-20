//! OTLP protobufs built by the Vesper API and independent prost messages.
use beacon_otlp::{Error, Otlp, Signal};
use prost::Message;
use vesper_beacon_arrow::otlp::proto::*;

const MAX_BYTES: u64 = 1 << 20;
const MAX_FIELDS: u64 = 4096;
const ROOT: u64 = 0;
const RESOURCE_GROUPS: u64 = 1;
const SCOPE_GROUPS: u64 = 2;
const RECORDS: u64 = 2;
const LOG_TIME: u64 = 1;
const LOG_SEVERITY: u64 = 2;
const LOG_BODY: u64 = 5;
const LOG_FLAGS: u64 = 8;
const VALUE_STRING: u64 = 1;
const VALUE_INT: u64 = 3;

fn compare<M: Message + Default>(signal: Signal, bytes: &[u8]) {
    let reference = M::decode(bytes);
    let port = Otlp::read(signal, bytes, MAX_BYTES, MAX_FIELDS);
    assert_eq!(reference.is_ok(), port.is_ok(), "input {bytes:?}");
    if let (Ok(expected), Ok(parsed)) = (reference, port) {
        if matches!(signal, Signal::Response) {
            let reference = ExportLogsServiceResponse::decode(bytes)
                .unwrap()
                .partial_success;
            let result = parsed.export_result().unwrap();
            let view = result.as_ref();
            assert_eq!(view.partial(), reference.is_some());
            let partial = reference.unwrap_or_default();
            assert_eq!(view.rejected(), partial.rejected_log_records);
            assert_eq!(view.warning().as_slice(), partial.error_message.as_bytes());
        } else {
            assert_eq!(parsed.export_result().err(), Some(Error::WrongField));
        }
        let wire = parsed.write().unwrap();
        assert_eq!(expected.encode_to_vec(), wire, "input {bytes:?}");
        assert!(M::decode(wire.as_slice()).is_ok());
    }
}

fn corpus<M: Message + Default>(signal: Signal, message: &M) {
    let mut bytes = message.encode_to_vec();
    for end in 0..=bytes.len() {
        compare::<M>(signal, &bytes[..end]);
    }
    for i in 0..bytes.len() {
        for bit in [1, 0x80] {
            bytes[i] ^= bit;
            compare::<M>(signal, &bytes);
            bytes[i] ^= bit;
        }
    }
}

fn value(x: any_value::Value) -> AnyValue {
    AnyValue { value: Some(x) }
}

fn attributes() -> Vec<KeyValue> {
    use any_value::Value::*;
    let strings = KeyValueList {
        values: vec![
            KeyValue {
                key: "route".into(),
                value: Some(value(StringValue("/api/λ".into()))),
            },
            KeyValue {
                key: "data".into(),
                value: Some(value(BytesValue(vec![0, 0xff]))),
            },
        ],
    };
    let array = vesper_beacon_arrow::otlp::proto::ArrayValue {
        values: vec![
            value(BoolValue(false)),
            value(IntValue(i64::MIN)),
            value(DoubleValue(-0.0)),
            value(KvlistValue(strings)),
            value(StringValue(String::new())),
            AnyValue::default(),
        ],
    };
    vec![KeyValue {
        key: "array".into(),
        value: Some(value(ArrayValue(array))),
    }]
}

#[test]
fn builder_sorts_tags_keeps_explicit_zero_and_replaces_oneof() {
    let mut tree = Otlp::new(Signal::Logs, MAX_BYTES, MAX_FIELDS);
    let resource = tree.child(ROOT, RESOURCE_GROUPS).unwrap();
    let scope = tree.child(resource, SCOPE_GROUPS).unwrap();
    let log = tree.child(scope, RECORDS).unwrap();
    tree.number(log, LOG_FLAGS, u64::MAX).unwrap();
    let body = tree.child(log, LOG_BODY).unwrap();
    tree.bytes(body, VALUE_STRING, b"replaced").unwrap();
    tree.number(body, VALUE_INT, 0).unwrap();
    tree.number(log, LOG_SEVERITY, (-42i32) as u64).unwrap();
    tree.number(log, LOG_TIME, 64).unwrap();
    tree.number(log, LOG_TIME, 91).unwrap();
    let expected = ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            scope_logs: vec![ScopeLogs {
                log_records: vec![LogRecord {
                    flags: u32::MAX,
                    time_unix_nano: 91,
                    severity_number: -42,
                    body: Some(value(any_value::Value::IntValue(0))),
                    ..Default::default()
                }],
                ..Default::default()
            }],
            ..Default::default()
        }],
    };
    assert_eq!(tree.write().unwrap(), expected.encode_to_vec());
    assert_eq!(tree.number(log, LOG_BODY, 1), Err(Error::WrongField));
    assert_eq!(
        tree.bytes(body, VALUE_STRING, &[0xff]),
        Err(Error::InvalidMessage)
    );
    assert_eq!(
        tree.child(u64::MAX, RESOURCE_GROUPS),
        Err(Error::WrongField)
    );
}

fn nested_log() -> ExportLogsServiceRequest {
    ExportLogsServiceRequest {
        resource_logs: vec![ResourceLogs {
            resource: Some(Resource {
                attributes: attributes(),
                dropped_attributes_count: u32::MAX,
            }),
            scope_logs: vec![ScopeLogs {
                scope: Some(InstrumentationScope {
                    name: "worker".into(),
                    version: "v1".into(),
                    attributes: attributes(),
                    dropped_attributes_count: 7,
                }),
                log_records: vec![LogRecord {
                    time_unix_nano: u64::MAX,
                    observed_time_unix_nano: 12,
                    severity_number: 9,
                    severity_text: "INFO".into(),
                    body: Some(value(any_value::Value::StringValue("hello".into()))),
                    attributes: attributes(),
                    dropped_attributes_count: 1,
                    flags: 0xff,
                    trace_id: vec![17; 16],
                    span_id: vec![18; 8],
                    event_name: "ready".into(),
                }],
                schema_url: "scope".into(),
            }],
            schema_url: "resource".into(),
        }],
    }
}

#[test]
fn nested_log_values_and_all_truncations_match_prost() {
    corpus(Signal::Logs, &nested_log());
}

#[test]
fn grouped_log_rows_match_rust_arrow_cells() {
    use vesper_beacon_arrow::otap::proto::ArrowPayloadType as Kind;
    use vesper_beacon_arrow::otap::{
        self, AttributeValue as V, EncoderConfig, IdEncoding, LogsEncoder, ResourceGroup,
        ScopeGroup,
    };
    let nested = V::map([
        (
            "λ",
            V::slice([
                V::Int(i64::MIN),
                V::Double(-0.0),
                V::Bool(true),
                V::Bytes(b"\0x"),
            ])
            .unwrap(),
        ),
        ("empty", V::Static("")),
    ])
    .unwrap();
    let mut resource = otap::Resource {
        schema_url: Some("resource"),
        dropped_attributes_count: 2,
        ..Default::default()
    };
    resource.attributes.insert("service.name", "api").unwrap();
    let mut scope = otap::Scope {
        name: Some("scope"),
        version: Some("1"),
        schema_url: Some("scope-url"),
        dropped_attributes_count: 4,
        ..Default::default()
    };
    scope
        .attributes
        .insert_value("nested", nested.clone())
        .unwrap();
    let values = [
        V::Static(""),
        V::Bytes(b"\xFF"),
        V::Bool(false),
        V::Double(-1.5),
        V::Int(-42),
        V::slice([nested.clone()]).unwrap(),
        nested,
    ];
    let mut items = vec![otap::LogRecord::default()];
    for body in values {
        let mut record = otap::LogRecord {
            time_unix_ns: Some(100),
            observed_time_unix_ns: Some(200),
            trace_id: Some(u128::MAX),
            span_id: Some(22),
            severity: otap::Severity::INFO,
            severity_text: Some("info"),
            body: Some(body.clone()),
            dropped_attributes_count: 2,
            flags: u32::MAX,
            event_name: Some("request"),
            ..Default::default()
        };
        record.attributes.insert_value("attr", body).unwrap();
        items.push(record);
    }
    let groups = [
        ResourceGroup::single(resource.clone(), scope.clone(), Vec::new()),
        ResourceGroup {
            resource: resource.clone(),
            scopes: vec![
                ScopeGroup {
                    scope: scope.clone(),
                    items,
                },
                ScopeGroup::default(),
                ScopeGroup {
                    scope: scope.clone(),
                    items: vec![otap::LogRecord::default()],
                },
            ],
        },
        ResourceGroup::single(resource, scope, vec![otap::LogRecord::default()]),
    ];
    let request = vesper_beacon_arrow::otlp::logs_request(&groups).encode_to_vec();
    let parsed = Otlp::read(Signal::Logs, &request, MAX_BYTES, MAX_FIELDS).unwrap();
    let rows = parsed.log_rows(MAX_FIELDS, MAX_BYTES).unwrap();
    let view = rows.as_ref();
    let mut encoder = LogsEncoder::new(EncoderConfig {
        id_encoding: IdEncoding::Plain,
        ..Default::default()
    });
    let batch = encoder.encode(&groups).unwrap();
    let mut cost = 0;
    for (kind, table) in [
        (Kind::Logs, view.logs()),
        (Kind::ResourceAttrs, view.resources()),
        (Kind::ScopeAttrs, view.scopes()),
        (Kind::LogAttrs, view.attributes()),
    ] {
        let record = &batch
            .arrow_payloads
            .iter()
            .find(|p| p.r#type == kind as i32)
            .unwrap()
            .record;
        let mut reader = beacon_ipc::Reader::new();
        let mut lengths = Vec::new();
        let mut bytes = Vec::new();
        assert!(reader.payload(
            record,
            MAX_FIELDS,
            MAX_BYTES,
            MAX_BYTES,
            &mut lengths,
            &mut bytes
        ));
        assert_eq!(table.rows(), reader.as_ref().stream().rows());
        let n = table.rows() as usize;
        let mut cursor = 0;
        let cells: Vec<_> = lengths
            .iter()
            .map(|&size| {
                let start = cursor;
                cursor += size.max(0) as usize;
                &bytes[start..cursor]
            })
            .collect();
        let mut offset = 0;
        let mut index = 0;
        for row in 0..n {
            for col in (row..cells.len()).step_by(n) {
                let end = offset + cells[col].len();
                assert_eq!(
                    table.sizes().as_slice()[index],
                    lengths[col],
                    "{kind:?} row {row} cell {index}"
                );
                assert_eq!(
                    &table.bytes().as_slice()[offset..end],
                    cells[col],
                    "{kind:?} row {row} cell {index}"
                );
                offset = end;
                index += 1;
            }
        }
        assert_eq!(index, table.sizes().as_slice().len());
        assert_eq!(offset, table.bytes().as_slice().len());
        cost += (offset + index * size_of::<i64>()) as u64;
    }
    let count = view.logs().rows();
    assert!(parsed.log_rows(count, cost).is_ok());
    assert_eq!(
        parsed.log_rows(count, cost - 1).err(),
        Some(Error::TooLarge)
    );
    assert_eq!(
        parsed.log_rows(count - 1, cost).err(),
        Some(Error::TooLarge)
    );
}

#[test]
fn log_projection_rejects_wrong_signals_and_unrepresentable_fields() {
    assert_eq!(
        Otlp::new(Signal::Metrics, MAX_BYTES, MAX_FIELDS)
            .log_rows(0, 0)
            .err(),
        Some(Error::WrongField)
    );
    let empty = Otlp::new(Signal::Logs, MAX_BYTES, MAX_FIELDS)
        .log_rows(0, 0)
        .unwrap();
    assert_eq!(empty.as_ref().logs().rows(), 0);
    for log in [
        LogRecord {
            time_unix_nano: u64::MAX,
            ..Default::default()
        },
        LogRecord {
            severity_number: -1,
            ..Default::default()
        },
        LogRecord {
            trace_id: vec![1],
            ..Default::default()
        },
        LogRecord {
            span_id: vec![1],
            ..Default::default()
        },
        LogRecord {
            body: Some(AnyValue::default()),
            ..Default::default()
        },
        LogRecord {
            attributes: vec![KeyValue::default()],
            ..Default::default()
        },
    ] {
        let mut request = nested_log();
        request.resource_logs[0].scope_logs[0].log_records = vec![LogRecord::default(), log];
        let parsed = Otlp::read(
            Signal::Logs,
            &request.encode_to_vec(),
            MAX_BYTES,
            MAX_FIELDS,
        )
        .unwrap();
        assert_eq!(
            parsed.log_rows(MAX_FIELDS, MAX_BYTES).err(),
            Some(Error::InvalidMessage)
        );
    }
}

#[test]
#[ignore = "run with optimized Rust and standalone Vesper objects for ABBA timing"]
fn abba_otlp_nested_log() {
    use std::hint::black_box;

    let bytes = nested_log().encode_to_vec();
    let rust = || {
        ExportLogsServiceRequest::decode(black_box(bytes.as_slice()))
            .unwrap()
            .encode_to_vec()
    };
    let vesper = || {
        Otlp::read(
            Signal::Logs,
            black_box(bytes.as_slice()),
            MAX_BYTES,
            MAX_FIELDS,
        )
        .unwrap()
        .write()
        .unwrap()
    };
    assert_eq!(rust(), bytes);
    assert_eq!(vesper(), bytes);
    measure("otlp_nested_log", rust, vesper);
}

#[test]
#[ignore = "run with optimized Rust and standalone Vesper objects for ABBA timing"]
fn abba_otlp_export_result() {
    use std::hint::black_box;
    let bytes = ExportLogsServiceResponse {
        partial_success: Some(ExportLogsPartialSuccess {
            rejected_log_records: 7,
            error_message: "dropped malformed records".into(),
        }),
    }
    .encode_to_vec();
    let rust = || {
        ExportLogsServiceResponse::decode(black_box(bytes.as_slice()))
            .unwrap()
            .partial_success
            .unwrap()
    };
    let vesper = || {
        Otlp::read(
            Signal::Response,
            black_box(bytes.as_slice()),
            MAX_BYTES,
            MAX_FIELDS,
        )
        .unwrap()
        .export_result()
        .unwrap()
    };
    let expected = rust();
    let result = vesper();
    assert_eq!(result.as_ref().rejected(), expected.rejected_log_records);
    assert_eq!(
        result.as_ref().warning().as_slice(),
        expected.error_message.as_bytes()
    );
    measure("otlp_export_result", rust, vesper);
}

fn measure<A, B>(name: &str, rust: impl Fn() -> A + Copy, vesper: impl Fn() -> B + Copy) {
    use std::hint::black_box;
    use std::time::Instant;
    const WARMUP: usize = 2;
    const EPOCHS: usize = 30;
    const OPS_PER_WINDOW: usize = 256;

    fn window<T>(run: impl Fn() -> T) -> u128 {
        let start = Instant::now();
        for _ in 0..OPS_PER_WINDOW {
            black_box(run());
        }
        start.elapsed().as_nanos()
    }

    let mut pairs = Vec::with_capacity(EPOCHS);
    for epoch in 0..WARMUP + EPOCHS {
        let a1 = window(rust);
        let b1 = window(vesper);
        let b2 = window(vesper);
        let a2 = window(rust);
        if epoch >= WARMUP {
            pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
        }
    }
    println!("flip-gate pairs {name} {}", pairs.join(" "));
}

#[test]
fn span_event_link_status_and_all_truncations_match_prost() {
    let span = Span {
        trace_id: vec![1; 16],
        span_id: vec![2; 8],
        trace_state: "k=v".into(),
        parent_span_id: vec![3; 8],
        flags: 0x1234,
        name: "request".into(),
        kind: 3,
        start_time_unix_nano: 900,
        end_time_unix_nano: 1900,
        attributes: attributes(),
        dropped_attributes_count: 3,
        events: vec![span::Event {
            time_unix_nano: 932,
            name: "send".into(),
            attributes: attributes(),
            dropped_attributes_count: 1,
        }],
        dropped_events_count: 5,
        links: vec![span::Link {
            trace_id: vec![7; 16],
            span_id: vec![6; 8],
            trace_state: "k=w".into(),
            attributes: attributes(),
            dropped_attributes_count: 4,
            flags: 0xffff,
        }],
        dropped_links_count: 8,
        status: Some(Status {
            message: "ok".into(),
            code: 1,
        }),
    };
    corpus(
        Signal::Traces,
        &ExportTraceServiceRequest {
            resource_spans: vec![ResourceSpans {
                scope_spans: vec![ScopeSpans {
                    spans: vec![span],
                    ..Default::default()
                }],
                ..Default::default()
            }],
        },
    );
}

#[test]
fn all_metric_types_packed_vectors_and_exemplars_match_prost() {
    let exemplar = Exemplar {
        filtered_attributes: attributes(),
        time_unix_nano: 15,
        value: Some(exemplar::Value::AsInt(-7)),
        span_id: vec![4; 8],
        trace_id: vec![8; 16],
    };
    let point = NumberDataPoint {
        attributes: attributes(),
        start_time_unix_nano: 1,
        time_unix_nano: 2,
        value: Some(number_data_point::Value::AsInt(i64::MIN)),
        exemplars: vec![exemplar.clone()],
        flags: 8,
    };
    let histogram = HistogramDataPoint {
        attributes: attributes(),
        start_time_unix_nano: 2,
        time_unix_nano: 3,
        count: 12,
        sum: Some(0.0),
        bucket_counts: vec![0, 2, 10],
        explicit_bounds: vec![-1.25, 0.0],
        exemplars: vec![exemplar.clone()],
        flags: 3,
        min: Some(-0.0),
        max: Some(1234.5),
    };
    let exp = ExponentialHistogramDataPoint {
        attributes: attributes(),
        start_time_unix_nano: 4,
        time_unix_nano: 5,
        count: 12,
        sum: Some(-1.0),
        scale: i32::MIN,
        zero_count: 2,
        positive: Some(Buckets {
            offset: -123,
            bucket_counts: vec![127, 128, 0, u64::MAX],
        }),
        negative: Some(Buckets {
            offset: i32::MAX,
            bucket_counts: vec![0, 1],
        }),
        flags: 3,
        exemplars: vec![exemplar],
        min: Some(0.0),
        max: Some(9.0),
        zero_threshold: 0.5,
    };
    let metrics = [
        metric::Data::Gauge(Gauge {
            data_points: vec![point.clone()],
        }),
        metric::Data::Sum(Sum {
            data_points: vec![point],
            aggregation_temporality: 2,
            is_monotonic: true,
        }),
        metric::Data::Histogram(Histogram {
            data_points: vec![histogram],
            aggregation_temporality: 1,
        }),
        metric::Data::ExponentialHistogram(ExponentialHistogram {
            data_points: vec![exp],
            aggregation_temporality: 2,
        }),
    ];
    for data in metrics {
        let metric = Metric {
            name: "metric".into(),
            description: "counter".into(),
            unit: "1".into(),
            data: Some(data),
        };
        corpus(
            Signal::Metrics,
            &ExportMetricsServiceRequest {
                resource_metrics: vec![ResourceMetrics {
                    scope_metrics: vec![ScopeMetrics {
                        metrics: vec![metric],
                        ..Default::default()
                    }],
                    ..Default::default()
                }],
            },
        );
    }
}

#[test]
fn nested_length_prefixes_grow_only_within_the_output_budget() {
    const PARTIAL_SUCCESS: u64 = 1;
    const ERROR_MESSAGE: u64 = 2;
    // The inner string tag and length put the enclosing message exactly
    // before and after the 128-byte and 16,384-byte varint boundaries.
    for len in [125, 126, 16_380, 16_381] {
        let message = "x".repeat(len);
        let expected = ExportLogsServiceResponse {
            partial_success: Some(ExportLogsPartialSuccess {
                error_message: message.clone(),
                ..Default::default()
            }),
        }
        .encode_to_vec();
        let encode = |limit| {
            let mut tree = Otlp::new(Signal::Response, limit, MAX_FIELDS);
            let child = tree.child(ROOT, PARTIAL_SUCCESS).unwrap();
            tree.bytes(child, ERROR_MESSAGE, message.as_bytes())
                .unwrap();
            tree.write()
        };
        let exact = expected.len() as u64;
        assert_eq!(encode(exact).unwrap(), expected);
        assert_eq!(encode(exact - 1).err(), Some(Error::TooLarge));
    }
}

#[test]
fn partial_success_merge_unknown_groups_and_resource_limits() {
    let response = ExportLogsServiceResponse {
        partial_success: Some(ExportLogsPartialSuccess {
            rejected_log_records: -1,
            error_message: "failed".into(),
        }),
    };
    corpus(Signal::Response, &response);
    let wire = response.encode_to_vec();
    compare::<ExportMetricsServiceResponse>(Signal::Response, &wire);
    compare::<ExportTraceServiceResponse>(Signal::Response, &wire);
    for input in [
        &[10, 2, 8, 1, 10, 3, 18, 1, b'x'][..],
        &[10, 0, 19, 24, 1, 20],
        &[10, 0, 19, 24, 1, 28],
        &[10, 3, 18, 1, 255],
        &[10, 0, 8, 0],
    ] {
        compare::<ExportLogsServiceResponse>(Signal::Response, input);
    }
    assert_eq!(
        Otlp::read(Signal::Response, &wire, wire.len() as u64 - 1, MAX_FIELDS).err(),
        Some(Error::TooLarge)
    );
    assert_eq!(
        Otlp::read(Signal::Response, &wire, MAX_BYTES, 1).err(),
        Some(Error::TooLarge)
    );
}
