//! Real TLS/TCP transport and an independent tonic HTTP/2 peer. The
//! client passes arbitrary read fragments through Vesper TLS and HTTP/2.
extern crate vesper_crypto_sys;
use beacon_grpc::{BatchInput, BatchPolicy, Call};
use beacon_ipc::{ReceiveLimits, Receiver, Writer};
use beacon_otlp::{Otlp, Signal};
use std::net::{SocketAddr, TcpListener as StdListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use vesper_beacon_arrow::grpc::{
    ARROW_LOGS_PATH, OTLP_LOGS_PATH, OTLP_METRICS_PATH, OTLP_TRACES_PATH, OtapService,
    OtlpReceived, OtlpService, ServerConfig, ServerTls, serve_otap_tls, serve_otlp_tls,
};
use vesper_beacon_arrow::otap::proto::{
    ArrowPayloadType, BatchArrowRecords, BatchStatus, ProtoMessage,
};
use vesper_beacon_arrow::otap::schema::value_type;
use vesper_beacon_arrow::otap::{
    DEFAULT_HPACK_TABLE_BYTES, DecodeError, DecodeLimits, DecodedValue, EncoderConfig,
    HeaderPolicy, LogRecord, LogsEncoder, OtapDecoder, Resource, ResourceGroup, Scope, Severity,
};

const HOST: &str = "localhost";
const ALPN: &[u8] = b"h2";
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const READ_FRAGMENT: u64 = 17;
const MAX_MESSAGE: u64 = 1 << 20;
const OK: u64 = 0;
const BAD_FRAME: u64 = 2;
const PEER_RESET: u64 = 7;
const RECONNECT: u64 = 9;
const WAIT_STATUS: u64 = 10;
const DUPLICATE_BATCH: u64 = 11;
const UNEXPECTED_STATUS: u64 = 12;
const STREAM_CLOSED: u64 = 13;
const BATCH_ID: i64 = 301;
const BODY: &str = "OTAP from Vesper";
const OTLP_BODY: &str = "native export event";
const OTLP_SPAN: &str = "fixture.request";
const OTLP_GAUGE: &str = "fixture.temperature";
const FIELD_LIMIT: u64 = 1024;
const BAD_WINDOW: u64 = 3;
const BAD_HEADERS: u64 = 4;
const BAD_MESSAGE: u64 = 5;
const OVER_LIMIT: u64 = 6;
const HEADERS_UNSUPPORTED: u64 = 17;
const TOO_MANY_PAYLOADS: u64 = 18;
const BAD_SCHEMA_ID: u64 = 19;
const PAYLOAD_TOO_LARGE: u64 = 20;
const INSERT_HEADER: &[u8] = b"\x40\x05x-bin\x03\x00\xffa";
const INDEX_HEADER: &[u8] = b"\xbe";
const DICTIONARY_CAP: u64 = 256;
const LOG_TIMESTAMP: u64 = 5;
const ABSENT: i64 = -1;
const WAIT_CREDIT: u64 = 8;
const RPC_FAILED: u64 = 16;
const SETTINGS_ACK: &[u8] = &[0, 0, 0, 4, 1, 0, 0, 0, 0];
const EMPTY_SETTINGS: &[u8] = &[0, 0, 0, 4, 0, 0, 0, 0, 0];

fn open_call(settings: &[u8]) -> Call {
    let mut call = Call::new(MAX_MESSAGE);
    assert!(
        call.drain()
            .starts_with(b"PRI * HTTP/2.0\r\n\r\nSM\r\n\r\n")
    );
    assert_eq!(call.feed(settings), OK);
    assert_eq!(call.drain(), SETTINGS_ACK);
    assert_eq!(
        call.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        WAIT_CREDIT
    );
    assert_eq!(call.feed(SETTINGS_ACK), OK);
    assert_eq!(call.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()), OK);
    assert!(!call.drain().is_empty());
    call
}

const WAIT_ADMISSION: u64 = 15;
const STATUS_TIMEOUT: u64 = 14;
const RESERVED: u64 = 0;
const CLOSED: u64 = 1;
const FULL: u64 = 2;
const TIMEOUT_NS: u64 = 100;

#[test]
fn exchange_step_retains_unsent_frames_and_times_out_before_credit() {
    use beacon_grpc::{Exchange, Service};
    const TWO_FRAMES: usize = 32_768;
    let mut client = Exchange::new(Service::ArrowLogs, MAX_MESSAGE, TIMEOUT_NS);
    assert_eq!(client.configure(HOST.as_bytes(), b"identity"), OK);
    let batch = BatchArrowRecords {
        batch_id: BATCH_ID,
        arrow_payloads: vec![],
        headers: vec![0; TWO_FRAMES],
    }
    .encode_to_vec();
    assert_eq!(client.step(&batch, &[], 0), WAIT_CREDIT);
    assert!(client.flush(false).is_empty());
    assert_eq!(client.step(&batch, &[], TIMEOUT_NS), STATUS_TIMEOUT);
    assert!(client.flush(true).is_empty());
    assert_eq!(client.step(&batch, &[], 0), RECONNECT);
    assert_eq!(client.reconnect(), OK);

    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(client.step(&batch, &[], 0), WAIT_CREDIT);
    assert!(client.flush(false).is_empty());
    assert_eq!(server.feed(&client.flush(true)), OK);
    assert_eq!(client.step(&batch, &server.drain(), 1), WAIT_STATUS);
    assert_eq!(server.feed(&client.flush(true)), OK);
    assert!(server.next());
    assert_eq!(server.as_ref().message().as_slice(), batch);
    assert_eq!(client.step(&batch, &[], TIMEOUT_NS - 1), WAIT_STATUS);
    assert!(client.flush(true).is_empty());
    assert_eq!(client.step(&batch, &[], TIMEOUT_NS), STATUS_TIMEOUT);
    assert_eq!(client.as_ref().batch_id(), BATCH_ID as u64);
}

#[test]
fn exchange_correlates_and_retires_failed_streams() {
    use beacon_grpc::{Exchange, Service};
    const BAD_STATE: u64 = 1;
    let mut exchange = Exchange::new(Service::ArrowMetrics, MAX_MESSAGE, TIMEOUT_NS);
    assert_eq!(exchange.configure(HOST.as_bytes(), b"gzip"), OK);
    let batch = BatchArrowRecords {
        batch_id: -1,
        arrow_payloads: vec![],
        headers: vec![],
    }
    .encode_to_vec();
    let mut opened = 0;
    for failure in [3, 4, 8, 14, -1] {
        let mut server = Call::listen(MAX_MESSAGE);
        assert_eq!(exchange.submit(&batch), WAIT_CREDIT);
        assert_eq!(server.feed(&exchange.drain()), OK);
        assert_eq!(exchange.feed(&server.drain()), OK);
        opened += 1;
        for status_code in [0, failure] {
            assert_eq!(exchange.submit(&batch), OK);
            assert_eq!(exchange.submit(&batch), WAIT_STATUS);
            assert_eq!(exchange.reconnect(), BAD_STATE);
            assert_eq!(server.feed(&exchange.drain()), OK);
            assert_eq!(server.service(), Service::ArrowMetrics);
            assert!(server.next());
            assert_eq!(server.as_ref().message().as_slice(), batch);
            if status_code == 0 {
                assert_eq!(server.reply(), OK);
            }
            let status = BatchStatus {
                batch_id: -1,
                status_code,
                status_message: format!("result {status_code}"),
            };
            assert_eq!(server.send(&status.encode_to_vec(), false), OK);
            assert_eq!(exchange.poll(TIMEOUT_NS - 1), WAIT_STATUS);
            assert_eq!(exchange.feed(&server.drain()), OK);
            assert_eq!(exchange.poll(TIMEOUT_NS), OK);
            assert_eq!(exchange.as_ref().batch_id(), status.batch_id as u64);
            assert_eq!(exchange.as_ref().status_code() as i32, status.status_code);
            assert_eq!(
                exchange.as_ref().status_message().as_slice(),
                status.status_message.as_bytes()
            );
            assert_eq!(exchange.retryable(), status.is_retryable());
            assert_eq!(exchange.as_ref().streams_opened(), opened);
        }
        assert_eq!(exchange.submit(&batch), RECONNECT);
        assert_eq!(exchange.reconnect(), OK);
        assert_eq!(exchange.as_ref().status_code() as i32, failure);
    }
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&exchange.drain()), OK);
    assert_eq!(exchange.feed(&server.drain()), OK);
    assert_eq!(exchange.submit(&batch), OK);
    assert_eq!(exchange.poll(TIMEOUT_NS), STATUS_TIMEOUT);
    assert_eq!(exchange.submit(&batch), RECONNECT);
    assert_eq!(exchange.reconnect(), OK);
    assert_eq!(exchange.as_ref().batch_id(), u64::MAX);
}

#[test]
fn exchange_distinguishes_terminal_status_from_batch_ack() {
    use beacon_grpc::{Exchange, Service};
    const RPC_ERROR: u64 = 16;
    const UNAVAILABLE: u64 = 14;
    for terminal in [OK, UNAVAILABLE] {
        let mut client = Exchange::new(Service::ArrowTraces, MAX_MESSAGE, TIMEOUT_NS);
        let mut server = Call::listen(MAX_MESSAGE);
        assert_eq!(client.configure(HOST.as_bytes(), b"identity"), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(client.submit(&[]), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(server.service(), Service::ArrowTraces);
        assert_eq!(server.reply(), OK);
        if terminal == OK {
            let ack = BatchStatus::ok(0).encode_to_vec();
            assert_eq!(server.send(&ack, false), OK);
            assert_eq!(client.feed(&server.drain()), OK);
            assert_eq!(client.poll(0), OK);
            assert_eq!(server.send(&ack, false), OK);
            assert_eq!(client.feed(&server.drain()), UNEXPECTED_STATUS);
        } else {
            assert_eq!(server.finish_reason(terminal, b"retry later"), OK);
            assert_eq!(client.feed(&server.drain()), OK);
            assert_eq!(client.poll(0), RPC_ERROR);
            assert_eq!(client.as_ref().call().status(), terminal);
            assert_eq!(client.as_ref().call().reason().as_slice(), b"retry later");
        }
        assert_eq!(client.submit(&[]), RECONNECT);
        assert_eq!(client.reconnect(), OK);
        assert!(client.as_ref().call().pending().to_vec().is_empty());
    }
}

#[test]
fn export_response_waits_for_trailers_and_preserves_partial_success() {
    use beacon_grpc::Service;
    const PARTIAL_SUCCESS: u64 = 1;
    const REJECTED: u64 = 1;
    const WARNING: u64 = 2;
    const BAD_STATE: u64 = 1;
    const UNAVAILABLE: u64 = 14;
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(
        client.export_request(Service::ExportLogs, HOST.as_bytes(), &[]),
        WAIT_CREDIT
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(
        client.export_request(Service::ArrowLogs, HOST.as_bytes(), &[]),
        BAD_STATE
    );
    for (service, rejected, warning, status) in [
        (Service::ExportTraces, 0i64, "", OK),
        (Service::ExportMetrics, 0, "low precision", OK),
        (Service::ExportLogs, 7, "invalid Δ", OK),
        (Service::ExportLogs, -1, "collector", OK),
        (Service::ExportLogs, 1, "discard", UNAVAILABLE),
    ] {
        assert_eq!(client.export_request(service, HOST.as_bytes(), &[]), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(server.service(), service);
        assert!(server.next());
        assert_eq!(server.reply(), OK);
        let mut response = Otlp::new(Signal::Response, MAX_MESSAGE, FIELD_LIMIT);
        let partial = response.child(0, PARTIAL_SUCCESS).unwrap();
        response.number(partial, REJECTED, rejected as u64).unwrap();
        response
            .bytes(partial, WARNING, warning.as_bytes())
            .unwrap();
        assert_eq!(server.send(&response.write().unwrap(), false), OK);
        for byte in server.drain() {
            assert_eq!(client.feed(&[byte]), OK);
            assert_eq!(client.export_response(), WAIT_STATUS);
        }
        assert_eq!(server.finish(status), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        if status != OK {
            assert_eq!(client.export_response(), RPC_FAILED);
            assert_eq!(client.as_ref().status(), status);
            assert_eq!(client.reopen(), OK);
            assert_eq!(server.reopen(), OK);
            continue;
        }
        assert_eq!(client.export_response(), OK);
        let parsed = Otlp::read(
            Signal::Response,
            client.as_ref().message().as_slice(),
            MAX_MESSAGE,
            FIELD_LIMIT,
        )
        .unwrap();
        let result = parsed.export_result().unwrap();
        assert!(result.as_ref().partial());
        assert_eq!(result.as_ref().rejected(), rejected);
        assert_eq!(result.as_ref().warning().as_slice(), warning.as_bytes());
        assert_eq!(client.export_response(), BAD_STATE);
        assert_eq!(client.reopen(), OK);
        assert_eq!(server.reopen(), OK);
    }
    assert_eq!(
        client.export_request(Service::ExportLogs, HOST.as_bytes(), &[]),
        OK
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert!(server.next());
    assert_eq!(server.reply(), OK);
    assert_eq!(server.finish(OK), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(client.export_response(), BAD_MESSAGE);
}

#[test]
fn service_routing_and_unary_cardinality() {
    use beacon_grpc::Service;
    use vesper_beacon_arrow::grpc::{ARROW_METRICS_PATH, ARROW_TRACES_PATH};
    const BAD_STATE: u64 = 1;
    for (path, expected, unary) in [
        (OTLP_LOGS_PATH, Service::ExportLogs, true),
        (OTLP_TRACES_PATH, Service::ExportTraces, true),
        (OTLP_METRICS_PATH, Service::ExportMetrics, true),
        (ARROW_LOGS_PATH, Service::ArrowLogs, false),
        (ARROW_METRICS_PATH, Service::ArrowMetrics, false),
        (ARROW_TRACES_PATH, Service::ArrowTraces, false),
        ("/unknown", Service::UnknownService, false),
    ] {
        for count in 0..=2 {
            let mut client = Call::new(MAX_MESSAGE);
            let mut server = Call::listen(MAX_MESSAGE);
            assert_eq!(server.feed(&client.drain()), OK);
            assert_eq!(client.feed(&server.drain()), OK);
            assert_eq!(client.start(HOST.as_bytes(), path.as_bytes()), OK);
            assert_eq!(server.feed(&client.drain()), OK);
            assert_eq!(server.service(), expected);
            assert_eq!(server.unary(RESERVED, 0, TIMEOUT_NS), BAD_STATE);
            for _ in 0..count {
                assert_eq!(client.send(b"", false), OK);
                assert_eq!(server.feed(&client.drain()), OK);
                assert!(server.next());
            }
            assert_eq!(client.half_close(), OK);
            assert_eq!(server.feed(&client.drain()), OK);
            let result = if !unary {
                BAD_STATE
            } else if count != 1 {
                BAD_MESSAGE
            } else {
                OK
            };
            assert_eq!(server.unary(RESERVED, 0, TIMEOUT_NS), result);
        }
    }
}

#[test]
fn otap_admission_matches_receiver_statuses_and_deadlines() {
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(
        client.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        OK
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(server.reply(), OK);
    let (mut id, mut code) = (0, 0);
    for (batch_id, queue, error, status_code, message) in [
        (0, RESERVED, "", 0, ""),
        (-1, CLOSED, "", 14, "receiver closed"),
        (BATCH_ID, FULL, "", 8, "receiver queue full"),
        (i64::MIN, FULL, "invalid IPC", 3, "invalid IPC"),
    ] {
        let batch = BatchArrowRecords {
            batch_id,
            arrow_payloads: vec![],
            headers: vec![],
        };
        assert_eq!(client.batch(&batch.encode_to_vec(), 1), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert!(server.next());
        assert_eq!(
            client.wait_ack(TIMEOUT_NS - 1, TIMEOUT_NS, &mut id, &mut code),
            WAIT_STATUS
        );
        assert_eq!(
            client.wait_ack(TIMEOUT_NS, TIMEOUT_NS, &mut id, &mut code),
            STATUS_TIMEOUT
        );
        if queue == FULL && error.is_empty() {
            assert_eq!(
                server.admission(batch_id, &[], FULL, TIMEOUT_NS - 1, TIMEOUT_NS),
                WAIT_ADMISSION
            );
        }
        assert_eq!(
            server.admission(batch_id, error.as_bytes(), queue, TIMEOUT_NS, TIMEOUT_NS),
            OK
        );
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(client.wait_ack(0, 0, &mut id, &mut code), OK);
        assert_eq!((id, code), (batch_id as u64, status_code as u64));
        let expected = BatchStatus {
            batch_id,
            status_code,
            status_message: message.into(),
        };
        assert_eq!(
            client.as_ref().message().as_slice(),
            expected.encode_to_vec()
        );
    }
}

#[test]
fn reopening_cannot_discard_unacknowledged_batches() {
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(
        client.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        OK
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(server.reply(), OK);
    let batch = BatchArrowRecords {
        batch_id: BATCH_ID,
        arrow_payloads: vec![],
        headers: vec![],
    }
    .encode_to_vec();
    assert_eq!(client.batch(&batch, 1), OK);
    assert_eq!(client.half_close(), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    assert!(server.next());
    assert_eq!(server.finish(OK), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    let (mut id, mut code) = (0, 0);
    assert_eq!(client.ack(&mut id, &mut code), STREAM_CLOSED);
    assert_eq!(client.reopen(), STREAM_CLOSED);
    assert_eq!(client.as_ref().pending().to_vec(), [BATCH_ID as u64]);
}

#[test]
fn otap_window_correlates_statuses_and_releases_credit() {
    const WINDOW: u64 = 3;
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(
        client.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        OK
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(server.reply(), OK);
    let batch = |batch_id| {
        BatchArrowRecords {
            batch_id,
            arrow_payloads: vec![],
            headers: vec![],
        }
        .encode_to_vec()
    };
    let (mut id, mut code) = (0, 0);
    assert_eq!(client.batch(&[0x80], WINDOW), BAD_MESSAGE);
    assert_eq!(client.batch(&batch(-1), 0), OK);
    assert_eq!(client.batch(&batch(0), 0), WAIT_STATUS);
    assert_eq!(client.batch(&batch(-1), WINDOW), DUPLICATE_BATCH);
    assert_eq!(client.batch(&batch(0), WINDOW), WAIT_CREDIT);
    assert_eq!(server.feed(&client.drain()), OK);
    for next in [0, BATCH_ID] {
        assert_eq!(client.batch(&batch(next), WINDOW), OK);
        assert_eq!(server.feed(&client.drain()), OK);
    }
    assert_eq!(client.batch(&batch(9), WINDOW), WAIT_STATUS);
    assert_eq!(client.half_close(), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    for expected in [-1, 0, BATCH_ID] {
        assert!(server.next());
        assert_eq!(server.as_ref().message().as_slice(), batch(expected));
    }
    assert!(!server.next());
    assert_eq!(client.ack(&mut id, &mut code), WAIT_STATUS);
    for (next, expected) in [
        (0, OK),
        (0, UNEXPECTED_STATUS),
        (9, UNEXPECTED_STATUS),
        (-1, OK),
        (BATCH_ID, OK),
    ] {
        assert_eq!(
            server.send(&BatchStatus::ok(next).encode_to_vec(), false),
            OK
        );
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(client.ack(&mut id, &mut code), expected);
        assert_eq!(id, next as u64);
        assert_eq!(code, OK);
    }
    assert!(client.as_ref().pending().to_vec().is_empty());
    assert_eq!(server.finish(OK), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(client.ack(&mut id, &mut code), STREAM_CLOSED);
    assert_eq!(client.reopen(), OK);
}

#[test]
fn upstream_arrow_levels_decode_standard_zstd_requests() {
    const FRAME_HEADER: usize = 9;
    const LENGTH_BYTES: usize = 3;
    const LITERAL: &[u8] = b"grpc-encoding\x04zstd";
    for level in 0..=11 {
        let mut server = Call::listen(MAX_MESSAGE);
        let mut client = Call::new(MAX_MESSAGE);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.compression(b"zstd"), OK);
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        let mut wire = client.drain();
        let end = wire
            .windows(LITERAL.len())
            .position(|w| w == LITERAL)
            .unwrap()
            + LITERAL.len();
        let suffix = format!("arrow{level}");
        wire[end - b"zstd".len() - 1] += u8::try_from(suffix.len()).unwrap();
        wire.splice(end..end, suffix.bytes());
        let len = (wire.len() - FRAME_HEADER).to_be_bytes();
        wire[..LENGTH_BYTES].copy_from_slice(&len[len.len() - LENGTH_BYTES..]);
        if (1..=10).contains(&level) {
            assert_eq!(server.feed(&wire), OK);
            assert_eq!(client.send(b"batch", true), OK);
            assert_eq!(server.feed(&client.drain()), OK);
            assert!(server.next());
            assert_eq!(server.as_ref().message().as_slice(), b"batch");
        } else {
            assert_eq!(server.feed(&wire), BAD_HEADERS);
        }
    }
}

#[test]
fn compressed_envelopes_require_a_codec_and_bounded_expansion() {
    const SMALL_LIMIT: u64 = 256;
    const UNPACKED: usize = 2048;
    const HTTP2_HEADER_BYTES: usize = 9;
    const FRAME_HEADER_BYTES: usize = 5;
    const FLAG_OFFSET: usize = HTTP2_HEADER_BYTES;
    const COMPRESSED: u8 = 1;
    for encoding in ["gzip", "zstd", "identity"] {
        for corrupt in [false, true] {
            let mut sender = Call::new(MAX_MESSAGE);
            let mut receiver = Call::listen(SMALL_LIMIT);
            assert_eq!(receiver.feed(&sender.drain()), OK);
            assert_eq!(sender.feed(&receiver.drain()), OK);
            assert_eq!(sender.compression(b"unknown"), BAD_HEADERS);
            assert_eq!(sender.compression(encoding.as_bytes()), OK);
            assert_eq!(sender.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
            assert_eq!(receiver.feed(&sender.drain()), OK);
            if encoding == "identity" {
                assert_eq!(sender.send(b"plain", true), OK);
                let mut wire = sender.drain();
                wire[FLAG_OFFSET] = COMPRESSED;
                assert_eq!(receiver.feed(&wire), BAD_MESSAGE);
                break;
            } else {
                let size = if corrupt { 1 } else { UNPACKED };
                assert_eq!(sender.send(&vec![0; size], true), OK);
                let mut wire = sender.drain();
                assert_eq!(wire[FLAG_OFFSET], COMPRESSED);
                if corrupt {
                    const PAYLOAD_OFFSET: usize = FLAG_OFFSET + FRAME_HEADER_BYTES;
                    wire[PAYLOAD_OFFSET] ^= 1;
                }
                assert_eq!(receiver.feed(&wire), OK);
            }
            assert!(!receiver.next());
            assert!(receiver.as_ref().message().as_slice().is_empty());
            assert_eq!(receiver.feed(&[]), BAD_MESSAGE);
        }
    }
}

#[test]
fn bidirectional_server_routes_messages_and_drains_before_trailers() {
    const BAD_STATE: u64 = 1;
    const UNAVAILABLE: u64 = 14;
    const MESSAGE_BYTES: usize = 80_000;
    const FRAGMENT: usize = 4093;
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.reply(), BAD_STATE);
    for byte in client.drain() {
        assert_eq!(server.feed(&[byte]), OK);
    }
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    for (path, status) in [(OTLP_LOGS_PATH, OK), (OTLP_TRACES_PATH, UNAVAILABLE)] {
        assert_eq!(client.start(HOST.as_bytes(), path.as_bytes()), OK);
        assert_eq!(client.send(b"request", true), OK);
        for byte in client.drain() {
            assert_eq!(server.feed(&[byte]), OK);
        }
        assert_eq!(server.as_ref().route().as_slice(), path.as_bytes());
        assert!(server.next());
        assert_eq!(server.as_ref().message().as_slice(), b"request");
        assert_eq!(server.reply(), OK);
        assert_eq!(server.reply(), BAD_STATE);
        let payload = vec![0x5a; MESSAGE_BYTES];
        assert_eq!(server.send(&payload, false), OK);
        assert_eq!(server.finish(status), WAIT_CREDIT);
        loop {
            let wire = server.drain();
            assert!(!wire.is_empty());
            for part in wire.chunks(FRAGMENT) {
                assert_eq!(client.feed(part), OK);
            }
            assert_eq!(server.feed(&client.drain()), OK);
            if client.next() {
                break;
            }
        }
        assert_eq!(client.as_ref().message().as_slice(), payload);
        assert_eq!(server.finish(status), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(client.as_ref().status(), status);
        assert_eq!(client.reopen(), OK);
        assert_eq!(server.reopen(), OK);
        assert!(server.as_ref().route().as_slice().is_empty());
    }
}

#[test]
fn otap_batch_header_table_matches_the_stream_decoder() {
    use beacon_grpc::BatchHeaders;
    use vesper_beacon_arrow::otap::HeaderDecoder;
    const MAX_BYTES: usize = 4096;
    const REPLACE: &[u8] = b"\x7e\x01b";
    let compare_budget = |capacity: usize, budget: usize, blocks: &[&[u8]]| {
        let mut native = BatchHeaders::new(capacity as u64, budget as u64);
        let mut oracle = HeaderDecoder::new(capacity, budget);
        for bytes in blocks {
            let status = native.decode(bytes);
            let data = native.as_ref().bytes().as_slice();
            let ends = native.as_ref().ends().to_vec();
            match oracle.decode(bytes) {
                Ok(fields) => {
                    assert_eq!(status, OK, "{bytes:?}");
                    let mut expected = Vec::new();
                    let mut offsets = Vec::new();
                    for (name, value) in fields {
                        expected.extend_from_slice(name.as_bytes());
                        offsets.push(expected.len() as u64);
                        expected.extend_from_slice(&value);
                        offsets.push(expected.len() as u64);
                    }
                    assert_eq!(data, expected);
                    assert_eq!(ends, offsets);
                }
                Err(err) => {
                    let code = if matches!(err, DecodeError::HeadersTooLarge) {
                        OVER_LIMIT
                    } else {
                        BAD_HEADERS
                    };
                    assert_eq!(status, code, "{bytes:?}");
                    assert!(data.is_empty() && ends.is_empty());
                }
            }
        }
    };
    // Each reference to x-bin costs the decoded name, three binary bytes
    // and the RFC 7541 per-field overhead, even on a one-byte wire index.
    const DECODED_FIELD: usize = 5 + 3 + 32;
    for budget in [DECODED_FIELD - 1, DECODED_FIELD] {
        compare_budget(DEFAULT_HPACK_TABLE_BYTES, budget, &[INSERT_HEADER]);
    }
    for budget in [2 * DECODED_FIELD - 1, 2 * DECODED_FIELD] {
        compare_budget(
            DEFAULT_HPACK_TABLE_BYTES,
            budget,
            &[INSERT_HEADER, &[INDEX_HEADER[0]; 2]],
        );
    }
    let compare = |capacity: usize, blocks: &[&[u8]]| compare_budget(capacity, MAX_BYTES, blocks);
    for capacity in [0, 39, 40, 78, DEFAULT_HPACK_TABLE_BYTES] {
        compare(capacity, &[INSERT_HEADER, INDEX_HEADER]);
    }
    compare(
        DEFAULT_HPACK_TABLE_BYTES,
        &[
            INSERT_HEADER,
            REPLACE,
            &[INDEX_HEADER[0], INDEX_HEADER[0] + 1],
        ],
    );
    compare(
        DEFAULT_HPACK_TABLE_BYTES,
        &[INSERT_HEADER, &[INDEX_HEADER[0]; 103]],
    );
    compare(
        DEFAULT_HPACK_TABLE_BYTES,
        &[INSERT_HEADER, b"\x40\x01\xff\x00"],
    );
    compare(DEFAULT_HPACK_TABLE_BYTES, &[INDEX_HEADER]);
    compare(100, &[&[0x3f, 0xe1, 0x1f]]);
    compare(DEFAULT_HPACK_TABLE_BYTES, &[&[0x20]]);
    for end in 0..INSERT_HEADER.len() {
        compare(DEFAULT_HPACK_TABLE_BYTES, &[&INSERT_HEADER[..end]]);
    }
}

#[test]
fn otap_header_tables_are_private_to_each_stream() {
    use beacon_grpc::BatchHeaders;
    use vesper_beacon_arrow::otap::HeaderDecoder;
    let capacity = DEFAULT_HPACK_TABLE_BYTES;
    let mut first = BatchHeaders::new(capacity as u64, capacity as u64);
    let mut second = BatchHeaders::new(capacity as u64, capacity as u64);
    let mut oracle = HeaderDecoder::new(capacity, capacity);
    assert_eq!(first.decode(INSERT_HEADER), OK);
    assert!(matches!(
        oracle.decode(INDEX_HEADER),
        Err(DecodeError::BadHeaders(_))
    ));
    assert_eq!(second.decode(INDEX_HEADER), BAD_HEADERS);
    assert!(second.as_ref().bytes().as_slice().is_empty());
    assert!(second.as_ref().ends().to_vec().is_empty());
    assert_eq!(first.decode(INDEX_HEADER), OK);
    assert_eq!(first.as_ref().bytes().as_slice(), b"x-bin\x00\xffa");
    assert_eq!(first.as_ref().ends().to_vec(), [5, 8]);
}

#[test]
#[ignore = "release timing for the OTAP header decoder"]
fn abba_otap_header_stream() {
    use beacon_grpc::BatchHeaders;
    use std::hint::black_box;
    use vesper_beacon_arrow::otap::HeaderDecoder;
    const WARMUP: usize = 2;
    const EPOCHS: usize = 30;
    const BLOCKS: usize = 256;
    const INSERT_INTERVAL: usize = 8;
    fn window(mut decode: impl FnMut(&[u8])) -> u128 {
        let start = Instant::now();
        for i in 0..BLOCKS {
            let wire = if i % INSERT_INTERVAL == 0 {
                INSERT_HEADER
            } else {
                INDEX_HEADER
            };
            decode(black_box(wire));
        }
        start.elapsed().as_nanos()
    }
    let capacity = DEFAULT_HPACK_TABLE_BYTES;
    let rust = || {
        let mut decoder = HeaderDecoder::new(capacity, capacity);
        window(|wire| {
            black_box(decoder.decode(wire).unwrap());
        })
    };
    let vesper = || {
        let mut decoder = BatchHeaders::new(capacity as u64, capacity as u64);
        window(|wire| {
            assert_eq!(decoder.decode(wire), OK);
            black_box(decoder.as_ref().bytes().as_slice());
        })
    };
    let mut pairs = Vec::with_capacity(EPOCHS);
    for epoch in 0..WARMUP + EPOCHS {
        let a1 = rust();
        let b1 = vesper();
        let b2 = vesper();
        let a2 = rust();
        if epoch >= WARMUP {
            pairs.push(format!("{}:{}", a1 + a2, b1 + b2));
        }
    }
    println!("flip-gate pairs otap_header_stream {}", pairs.join(" "));
}

fn read_input(input: &mut BatchInput, bytes: &[u8], limits: DecodeLimits) -> u64 {
    input.read(
        bytes,
        limits.max_payloads as u64,
        limits.max_schema_id_bytes as u64,
        limits.max_payload_bytes as u64,
    )
}

fn assert_empty_input(input: &BatchInput) {
    let view = input.as_ref();
    assert_eq!(view.batch_id(), 0);
    assert!(view.raw().as_slice().is_empty());
    assert!(view.headers().bytes().as_slice().is_empty());
    assert!(view.headers().ends().as_slice().is_empty());
    assert!(view.kinds().as_slice().is_empty());
    assert!(view.names().as_slice().is_empty());
    assert!(view.name_sizes().as_slice().is_empty());
    assert!(view.records().as_slice().is_empty());
    assert!(view.record_sizes().as_slice().is_empty());
}

#[test]
fn batch_input_matches_otap_header_policies_and_resets_after_errors() {
    for policy in [
        BatchPolicy::Reject,
        BatchPolicy::KeepRaw,
        BatchPolicy::Decode,
    ] {
        for max_bytes in [
            0,
            1,
            INSERT_HEADER.len() - 1,
            INSERT_HEADER.len(),
            31,
            32,
            33,
            39,
            40,
            80,
        ] {
            let headers = match policy {
                BatchPolicy::Reject => HeaderPolicy::Reject,
                BatchPolicy::KeepRaw => HeaderPolicy::KeepRaw { max_bytes },
                BatchPolicy::Decode => HeaderPolicy::Decode {
                    max_bytes,
                    max_table_size: DEFAULT_HPACK_TABLE_BYTES,
                },
            };
            let limits = DecodeLimits {
                headers,
                ..DecodeLimits::default()
            };
            let mut native =
                BatchInput::new(policy, DEFAULT_HPACK_TABLE_BYTES as u64, max_bytes as u64);
            let mut oracle = OtapDecoder::new(limits);
            for block in [
                INSERT_HEADER,
                b"",
                INDEX_HEADER,
                b"\xbe\xbe",
                b"\x80",
                b"\x00\x00\x00",
                b"\xff",
                INDEX_HEADER,
                INSERT_HEADER,
                b"\x40\x01\xff\x00",
                INDEX_HEADER,
                INSERT_HEADER,
                INDEX_HEADER,
            ] {
                let batch = BatchArrowRecords {
                    batch_id: i64::MIN,
                    arrow_payloads: vec![],
                    headers: block.to_vec(),
                };
                let status = read_input(&mut native, &batch.encode_to_vec(), limits);
                match oracle.decode(&batch) {
                    Ok(decoded) => {
                        assert_eq!(status, OK, "{policy:?} {max_bytes} {block:?}");
                        let view = native.as_ref();
                        assert_eq!(view.batch_id(), decoded.batch_id);
                        assert_eq!(view.raw().as_slice(), decoded.headers);
                        let mut bytes = Vec::new();
                        let mut ends = Vec::new();
                        for (name, value) in decoded.header_fields {
                            bytes.extend_from_slice(name.as_bytes());
                            ends.push(bytes.len() as u64);
                            bytes.extend(value);
                            ends.push(bytes.len() as u64);
                        }
                        assert_eq!(view.headers().bytes().as_slice(), bytes);
                        assert_eq!(view.headers().ends().as_slice(), ends);
                    }
                    Err(err) => {
                        let code = match err {
                            DecodeError::HeadersUnsupported => HEADERS_UNSUPPORTED,
                            DecodeError::HeadersTooLarge => OVER_LIMIT,
                            DecodeError::BadHeaders(_) => BAD_HEADERS,
                            other => panic!("{other:?}"),
                        };
                        assert_eq!(status, code, "{policy:?} {max_bytes} {block:?}");
                        assert_empty_input(&native);
                    }
                }
            }
        }
    }
}

#[test]
fn batch_input_rolls_back_headers_and_partial_payloads() {
    let mut input = BatchInput::new(
        BatchPolicy::Decode,
        DEFAULT_HPACK_TABLE_BYTES as u64,
        MAX_MESSAGE,
    );
    let limits = DecodeLimits::default();
    let make = |headers: &[u8]| {
        BatchArrowRecords {
            batch_id: -1,
            headers: headers.to_vec(),
            arrow_payloads: vec![],
        }
        .encode_to_vec()
    };
    let insert = make(INSERT_HEADER);
    let index = make(INDEX_HEADER);
    assert_eq!(read_input(&mut input, &insert, limits), OK);
    input.reset();
    assert_empty_input(&input);
    assert_eq!(read_input(&mut input, &index, limits), BAD_HEADERS);
    let payload = log_request();
    for (schema, record, count, error) in [
        (0, MAX_MESSAGE, 1, BAD_SCHEMA_ID),
        (MAX_MESSAGE, 0, 1, PAYLOAD_TOO_LARGE),
        (MAX_MESSAGE, MAX_MESSAGE, 0, TOO_MANY_PAYLOADS),
    ] {
        let wire = [payload.as_slice(), &insert].concat();
        assert_eq!(input.read(&wire, count, schema, record), error);
        assert_empty_input(&input);
        assert_eq!(read_input(&mut input, &index, limits), BAD_HEADERS);
    }
    for bad in [b"\x80".as_slice(), b"\x12\x01\x80", b"\x12\x03\x0a\x01\xff"] {
        let wire = [payload.as_slice(), &insert, bad].concat();
        assert_eq!(read_input(&mut input, &wire, limits), BAD_MESSAGE);
        assert_empty_input(&input);
        assert_eq!(read_input(&mut input, &index, limits), BAD_HEADERS);
    }
}

#[test]
fn batch_input_preserves_payload_boundaries_across_range_growth() {
    use vesper_beacon_arrow::otap::proto::ArrowPayload;
    let mut input = BatchInput::new(BatchPolicy::KeepRaw, 0, MAX_MESSAGE);
    for count in [15, 16, 17, 64, 1] {
        let batch = BatchArrowRecords {
            batch_id: i64::MAX,
            headers: vec![0xff],
            arrow_payloads: (0..count)
                .map(|i| ArrowPayload {
                    schema_id: format!("λ:{i}"),
                    r#type: i,
                    record: vec![i as u8; i as usize],
                })
                .collect(),
        };
        let bytes = batch.encode_to_vec();
        assert_eq!(
            input.read(&bytes, count as u64, MAX_MESSAGE, MAX_MESSAGE),
            OK
        );
        let view = input.as_ref();
        assert_eq!(view.raw().as_slice(), batch.headers);
        let mut name = 0;
        let mut record = 0;
        for (i, payload) in batch.arrow_payloads.iter().enumerate() {
            let next_name = name + view.name_sizes().as_slice()[i] as usize;
            let next_record = record + view.record_sizes().as_slice()[i] as usize;
            assert_eq!(view.kinds().as_slice()[i], payload.r#type as u64);
            assert_eq!(
                &view.names().as_slice()[name..next_name],
                payload.schema_id.as_bytes()
            );
            assert_eq!(
                &view.records().as_slice()[record..next_record],
                payload.record
            );
            name = next_name;
            record = next_record;
        }
        assert_eq!(name, view.names().as_slice().len());
        assert_eq!(record, view.records().as_slice().len());
        assert_eq!(
            input.read(&bytes, count as u64 - 1, MAX_MESSAGE, MAX_MESSAGE),
            TOO_MANY_PAYLOADS
        );
        assert_empty_input(&input);
    }
}

#[test]
fn grpc_batches_feed_the_vesper_ipc_receiver_without_host_protobuf_decoding() {
    const LOGS: u64 = 3;
    let l = DecodeLimits::default();
    let mut input = BatchInput::new(
        BatchPolicy::Decode,
        DEFAULT_HPACK_TABLE_BYTES as u64,
        MAX_MESSAGE,
    );
    let mut receiver = Receiver::new();
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(
        client.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        OK
    );
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(server.reply(), OK);
    let mut writer = LogsEncoder::new(EncoderConfig::default());
    for (id, headers) in [(-1, INSERT_HEADER), (BATCH_ID, INDEX_HEADER)] {
        let mut row = LogRecord::default();
        row.set_body(BODY);
        row.attributes.insert("route", "/status").unwrap();
        let mut batch = writer.encode_logs(&[row]).unwrap();
        batch.batch_id = id;
        batch.headers = headers.to_vec();
        assert_eq!(client.batch(&batch.encode_to_vec(), 1), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert!(server.next());
        assert_eq!(
            read_input(&mut input, server.as_ref().message().as_slice(), l),
            OK
        );
        let view = input.as_ref();
        assert_eq!(view.batch_id(), id);
        assert_eq!(view.headers().bytes().as_slice(), b"x-bin\x00\xffa");
        assert_eq!(view.kinds().as_slice().len(), batch.arrow_payloads.len());
        let mut signal = 0;
        let (mut ends, mut lengths, mut cells) = (Vec::new(), Vec::new(), Vec::new());
        assert!(receiver.batch(
            ReceiveLimits {
                payloads: l.max_payloads as u64,
                streams: l.max_streams as u64,
                schema_bytes: l.max_schema_id_bytes as u64,
                payload_bytes: l.max_payload_bytes as u64,
                rows: l.max_rows as u64,
                decompressed: l.max_decompressed_bytes as u64,
                stream_bytes: l.max_stream_bytes as u64,
            },
            view.kinds().as_slice(),
            view.names().as_slice(),
            view.name_sizes().as_slice(),
            view.records().as_slice(),
            view.record_sizes().as_slice(),
            &mut signal,
            &mut ends,
            &mut lengths,
            &mut cells,
        ));
        assert_eq!(signal, LOGS);
        assert!(cells.windows(BODY.len()).any(|s| s == BODY.as_bytes()));
        assert_eq!(
            server.admission(view.batch_id(), &[], RESERVED, 0, TIMEOUT_NS),
            OK
        );
        assert_eq!(client.feed(&server.drain()), OK);
        let (mut ack, mut code) = (0, 0);
        assert_eq!(client.wait_ack(0, 0, &mut ack, &mut code), OK);
        assert_eq!((ack, code), (id as u64, OK));
    }
}

#[test]
fn server_accepts_skipped_odd_stream_ids_only() {
    const STREAM_ID: std::ops::Range<usize> = 5..9;
    for (id, expected) in [
        (0u32, BAD_FRAME),
        (2, BAD_FRAME),
        (5, OK),
        (0x7fff_ffff, OK),
    ] {
        let mut server = Call::listen(MAX_MESSAGE);
        let mut client = Call::new(MAX_MESSAGE);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        let mut wire = client.drain();
        wire[STREAM_ID].copy_from_slice(&id.to_be_bytes());
        assert_eq!(server.feed(&wire), expected, "stream {id}");
        if expected == OK {
            assert_eq!(server.reply(), OK);
            assert_eq!(server.finish(OK), OK);
            assert_eq!(&server.drain()[STREAM_ID], &id.to_be_bytes());
        }
    }
}

#[test]
fn dynamic_encoder_reuses_and_resizes_at_block_boundaries() {
    const RESTORE_TABLE: &[u8] = &[0, 0, 6, 4, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 60];
    const HEADER: usize = 9;
    const CAPACITY: &[u8] = &[0x3f, 0x1d];
    const RESET_AND_RESTORE: &[u8] = &[0x20, 0x3f, 0x1d];
    const INDEXED: u8 = 0xbe;
    let mut client = Call::dynamic(MAX_MESSAGE, false);
    let mut server = Call::dynamic(MAX_MESSAGE, true);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    for prefix in [CAPACITY, &[][..], RESET_AND_RESTORE] {
        if prefix == RESET_AND_RESTORE {
            for settings in [DISABLE_TABLE, RESTORE_TABLE] {
                assert_eq!(client.feed(settings), OK);
                assert_eq!(client.drain(), SETTINGS_ACK);
            }
        }
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        let request = client.drain();
        assert!(request[HEADER..].starts_with(prefix));
        assert_eq!(request[HEADER..].contains(&INDEXED), prefix.is_empty());
        assert_eq!(server.feed(&request), OK);
        assert_eq!(client.half_close(), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(server.reply(), OK);
        let reply = server.drain();
        assert_eq!(reply[HEADER..].contains(&INDEXED), prefix.is_empty());
        assert_eq!(client.feed(&reply), OK);
        if prefix.is_empty() {
            assert_eq!(server.feed(DISABLE_TABLE), OK);
            assert_eq!(server.drain(), SETTINGS_ACK);
        }
        assert_eq!(server.finish(OK), OK);
        let trailers = server.drain();
        assert_eq!(trailers[HEADER] == 0x20, prefix.is_empty());
        assert_eq!(client.feed(&trailers), OK);
        assert_eq!(client.reopen(), OK);
        assert_eq!(server.reopen(), OK);
    }
}

const DISABLE_TABLE: &[u8] = &[0, 0, 6, 4, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];

#[test]
fn dynamic_tables_survive_reopen_in_both_directions() {
    const INSERT: &[u8] = b"\x40\x03x-a\x01v";
    const REUSE: &[u8] = b"\xbe";
    const EVICT: &[u8] = b"\x20";
    const ZERO_UPDATE: u8 = 0x20;
    const HEADER: usize = 9;
    const LENGTH: usize = 3;
    fn indexed(mut wire: Vec<u8>, extra: &[u8], evict: bool) -> Vec<u8> {
        assert_eq!(wire.remove(HEADER), ZERO_UPDATE);
        if evict {
            wire.insert(HEADER, EVICT[0]);
        }
        wire.extend_from_slice(extra);
        let length = u32::try_from(wire.len() - HEADER).unwrap().to_be_bytes();
        wire[..LENGTH].copy_from_slice(&length[1..]);
        wire
    }
    let mut client = Call::dynamic(MAX_MESSAGE, false);
    let mut server = Call::dynamic(MAX_MESSAGE, true);
    let preface = client.drain();
    assert!(preface.ends_with(&[0, 0, 6, 4, 0, 0, 0, 0, 0, 0, 2, 0, 0, 0, 0]));
    assert_eq!(server.feed(&preface), OK);
    let settings = server.drain();
    assert!(settings.starts_with(&[0, 0, 6, 4, 0, 0, 0, 0, 0, 0, 3, 0, 0, 0, 1]));
    assert_eq!(client.feed(&settings), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    // Keep the senders literal so we can inject independent HPACK entries.
    for peer in [&mut client, &mut server] {
        assert_eq!(peer.feed(DISABLE_TABLE), OK);
        assert_eq!(peer.drain(), SETTINGS_ACK);
    }
    for extra in [INSERT, REUSE] {
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        assert_eq!(server.feed(&indexed(client.drain(), extra, false)), OK);
        assert_eq!(client.half_close(), OK);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(server.reply(), OK);
        assert_eq!(client.feed(&indexed(server.drain(), extra, false)), OK);
        assert_eq!(server.finish(OK), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(client.reopen(), OK);
        assert_eq!(server.reopen(), OK);
    }
    assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
    assert_eq!(
        server.feed(&indexed(client.drain(), REUSE, true)),
        BAD_HEADERS
    );
}

#[test]
fn opening_dynamic_entries_before_settings_ack() {
    const FRAME_HEADER: usize = 9;
    const LENGTH_BYTES: usize = 3;
    const ZERO_UPDATE: u8 = 0x20;
    const NEWEST: u8 = 0xbe;
    const MISSING: u8 = 0xbf;
    for (index, expected) in [(NEWEST, OK), (MISSING, BAD_HEADERS)] {
        let mut server = Call::listen(MAX_MESSAGE);
        let mut client = Call::new(MAX_MESSAGE);
        assert_eq!(server.feed(&client.drain()), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        let ack = client.drain();
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        let mut wire = client.drain();
        // Simulate a request in flight before the client saw SETTINGS.
        assert_eq!(wire.remove(FRAME_HEADER), ZERO_UPDATE);
        wire.extend_from_slice(b"\x40\x03x-a\x01v");
        wire.push(index);
        let length = u32::try_from(wire.len() - FRAME_HEADER)
            .unwrap()
            .to_be_bytes();
        wire[..LENGTH_BYTES].copy_from_slice(&length[1..]);
        assert_eq!(server.feed(&wire), expected);
        if expected == OK {
            assert_eq!(
                server.as_ref().route().as_slice(),
                OTLP_LOGS_PATH.as_bytes()
            );
            assert_eq!(server.feed(&ack), OK);
        }
    }
}

#[test]
fn server_checks_first_authorization_field_with_case_sensitive_token() {
    const HEADER: usize = 9;
    const LENGTH: usize = 3;
    const NEVER_INDEX_AUTHORIZATION: &[u8] = &[0x1f, 0x08];
    const UNAUTHENTICATED: u64 = 16;
    for (first, second, accepted) in [
        ("bEaReR abc", "Bearer wrong", true),
        ("Bearer ABC", "Bearer abc", false),
        ("Basic abc", "Bearer abc", false),
        ("Bearer ", "Bearer abc", false),
    ] {
        let mut server = Call::listen(MAX_MESSAGE);
        let mut client = Call::new(MAX_MESSAGE);
        let tokens = b"abc,xyz";
        assert_eq!(server.feed_authorized(&client.drain(), tokens), OK);
        assert_eq!(client.feed(&server.drain()), OK);
        assert_eq!(server.feed_authorized(&client.drain(), tokens), OK);
        assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
        let mut wire = client.drain();
        for value in [first, second] {
            wire.extend_from_slice(NEVER_INDEX_AUTHORIZATION);
            wire.push(u8::try_from(value.len()).unwrap());
            wire.extend_from_slice(value.as_bytes());
        }
        let length = u32::try_from(wire.len() - HEADER).unwrap().to_be_bytes();
        wire[..LENGTH].copy_from_slice(&length[1..]);
        for fragment in wire.chunks(1) {
            assert_eq!(server.feed_authorized(fragment, tokens), OK);
        }
        if accepted {
            assert_eq!(server.reply(), OK);
        } else {
            assert_eq!(client.feed(&server.drain()), OK);
            assert_eq!(client.as_ref().status(), UNAUTHENTICATED);
        }
    }
}

#[test]
fn protected_server_requires_authorization_on_every_fragment() {
    const BAD_STATE: u64 = 1;
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed_authorized(b"P", b"first"), OK);
    assert_eq!(server.feed(b"RI"), BAD_STATE);
    assert_eq!(server.feed_authorized(b"RI", b"first"), BAD_STATE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed_authorized(b"P", b""), BAD_STATE);
    let mut client = Call::new(MAX_MESSAGE);
    assert_eq!(client.feed_authorized(b"", b"first"), BAD_STATE);
}

#[test]
fn server_rejects_bad_preface_and_invalid_request_method() {
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(b"PRX"), BAD_FRAME);
    let mut server = Call::listen(MAX_MESSAGE);
    let mut client = Call::new(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
    let mut wire = client.drain();
    const METHOD_INDEX: usize = 10;
    const GET: u8 = 0x82;
    wire[METHOD_INDEX] = GET;
    assert_eq!(server.feed(&wire), BAD_HEADERS);
    assert!(server.as_ref().route().as_slice().is_empty());
}

#[test]
fn stream_window_splits_prefix_and_reopens_without_replaying_it() {
    let mut call = open_call(&[0, 0, 6, 4, 0, 0, 0, 0, 0, 0, 4, 0, 0, 0, 2]);
    assert_eq!(call.send(b"abc", true), OK);
    assert_eq!(call.drain(), [0, 0, 2, 0, 0, 0, 0, 0, 1, 0, 0]);
    assert!(call.drain().is_empty());
    assert_eq!(call.feed(&[0, 0, 4, 8, 0, 0, 0, 0, 1, 0, 0, 0, 6]), OK);
    assert_eq!(
        call.drain(),
        [0, 0, 6, 0, 1, 0, 0, 0, 1, 0, 0, 3, b'a', b'b', b'c']
    );
    assert_eq!(
        call.feed(&[0, 0, 4, 8, 0, 0, 0, 0, 1, 0, 0, 0, 0]),
        BAD_WINDOW
    );
    assert_eq!(call.feed(EMPTY_SETTINGS), BAD_WINDOW);
}

#[test]
fn goaway_drains_covered_stream_and_excludes_new_calls() {
    const LAST_ONE: &[u8] = &[0, 0, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0];
    const LAST_NONE: &[u8] = &[0, 0, 8, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    let mut call = open_call(EMPTY_SETTINGS);
    assert_eq!(call.send(b"", true), OK);
    assert!(!call.drain().is_empty());
    for byte in LAST_ONE {
        assert_eq!(call.feed(std::slice::from_ref(byte)), OK);
    }
    assert_eq!(
        call.feed(b"\x00\x00\x15\x01\x04\x00\x00\x00\x01\x20\x88\x0f\x10\x10application/grpc"),
        OK
    );
    assert_eq!(
        call.feed(b"\x00\x00\x0f\x01\x05\x00\x00\x00\x01\x00\x0bgrpc-status\x010"),
        OK
    );
    assert_eq!(call.as_ref().status(), OK);
    assert_eq!(call.reopen(), RECONNECT);
    assert_eq!(call.feed(LAST_NONE), BAD_FRAME);
    let mut refused = open_call(EMPTY_SETTINGS);
    assert_eq!(refused.feed(LAST_ONE), OK);
    assert_eq!(refused.feed(LAST_NONE), RECONNECT);
    assert_eq!(refused.feed(EMPTY_SETTINGS), RECONNECT);
    let mut idle = Call::new(MAX_MESSAGE);
    assert_eq!(idle.feed(EMPTY_SETTINGS), OK);
    assert_eq!(idle.feed(LAST_NONE), OK);
    assert_eq!(
        idle.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()),
        RECONNECT
    );
    assert_eq!(idle.feed(LAST_ONE), BAD_FRAME);
}

#[test]
fn reject_malformed_shutdown_and_idle_stream_resets() {
    for frame in [
        &[0, 0, 4, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0][..],
        &[0, 0, 8, 7, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0, 0, 0, 3, 0, 0, 0, 0, 1],
        &[0, 0, 4, 3, 0, 0, 0, 0, 0, 0, 0, 0, 0],
        &[0, 0, 4, 3, 0, 0, 0, 0, 3, 0, 0, 0, 0],
    ] {
        assert_eq!(open_call(EMPTY_SETTINGS).feed(frame), BAD_FRAME);
    }
    assert_eq!(
        open_call(EMPTY_SETTINGS).feed(&[0, 0, 4, 3, 0, 0, 0, 0, 1, 0, 0, 0, 8]),
        PEER_RESET
    );
}

fn status_pair() -> (Call, Call) {
    let mut client = Call::new(MAX_MESSAGE);
    let mut server = Call::listen(MAX_MESSAGE);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    assert_eq!(client.start(HOST.as_bytes(), OTLP_LOGS_PATH.as_bytes()), OK);
    assert_eq!(client.half_close(), OK);
    assert_eq!(server.feed(&client.drain()), OK);
    assert_eq!(server.reply(), OK);
    assert_eq!(client.feed(&server.drain()), OK);
    (client, server)
}

#[test]
fn status_reason_is_bounded_fragmented_and_reset_on_reopen() {
    const OVER_LIMIT: u64 = 6;
    const UNAVAILABLE: u64 = 14;
    const FRAME: usize = 16384;
    const HEADER: usize = 9;
    const MAX_LIST: usize = 65536;
    const ENTRY_OVERHEAD: usize = 32;
    const CAPACITY: usize = MAX_LIST - ENTRY_OVERHEAD * 2 - b"grpc-status14grpc-message".len();
    let (mut client, mut server) = status_pair();
    assert_eq!(server.finish_reason(UNAVAILABLE, b"\xff"), BAD_MESSAGE);
    assert_eq!(
        server.finish_reason(UNAVAILABLE, &vec![b' '; CAPACITY]),
        OVER_LIMIT
    );
    assert_eq!(
        server.finish_reason(UNAVAILABLE, &vec![b'x'; CAPACITY + 1]),
        OVER_LIMIT
    );
    assert!(server.drain().is_empty());
    let mut message = "🌍 %?#+{}\n".as_bytes().to_vec();
    let encoded = b"%F0%9F%8C%8D%20%25%3F%23+%7B%7D%0A";
    message.resize(message.len() + CAPACITY - encoded.len(), b'a');
    assert_eq!(server.finish_reason(UNAVAILABLE, &message), OK);
    let wire = server.drain();
    assert!(wire.windows(encoded.len()).any(|w| w == encoded));
    assert_eq!(wire[3..5], [1, 1]);
    assert_eq!(wire[HEADER + FRAME + 3..HEADER + FRAME + 5], [9, 0]);
    for part in wire.chunks(97) {
        assert_eq!(client.feed(part), OK);
    }
    assert_eq!(client.as_ref().status(), UNAVAILABLE);
    assert_eq!(client.as_ref().reason().as_slice(), message);
    assert_eq!(client.reopen(), OK);
    assert!(client.as_ref().reason().as_slice().is_empty());
}

#[test]
fn status_reason_preserves_bad_escapes_and_reports_utf8_offsets() {
    const UNKNOWN: u64 = 2;
    const UNAVAILABLE: u64 = 14;
    for (encoded, decoded) in [
        ("%ZZ+%a%", b"%ZZ+%a%".as_slice()),
        ("%41%e2%82%AC", "A€".as_bytes()),
        ("ab%ff", b"ab\xff"),
        ("a%e2%82", b"a\xe2\x82"),
        ("a%E2%82x", b"a\xe2\x82x"),
        ("%F0%90%80z", b"\xf0\x90\x80z"),
        ("x%E0%80", b"x\xe0\x80"),
    ] {
        let (mut client, mut server) = status_pair();
        let placeholder = vec![b'x'; encoded.len()];
        assert_eq!(server.finish_reason(UNAVAILABLE, &placeholder), OK);
        let mut wire = server.drain();
        assert!(wire.ends_with(&placeholder));
        let start = wire.len() - encoded.len();
        wire[start..].copy_from_slice(encoded.as_bytes());
        assert_eq!(client.feed(&wire), OK);
        let (code, message) = match std::str::from_utf8(decoded) {
            Ok(text) => (UNAVAILABLE, text.to_owned()),
            Err(e) => (
                UNKNOWN,
                format!("Error deserializing status message header: {e}"),
            ),
        };
        assert_eq!(client.as_ref().status(), code);
        assert_eq!(client.as_ref().reason().as_slice(), message.as_bytes());
    }
}

#[test]
fn reopen_preserves_connection_credit_and_requires_consumed_trailers() {
    const BAD_STATE: u64 = 1;
    const EMPTY_ENVELOPE: u64 = 5;
    let mut call = open_call(EMPTY_SETTINGS);
    let window = call.as_ref().connection();
    assert_eq!(call.reopen(), BAD_STATE);
    assert_eq!(call.send(b"", true), OK);
    assert!(!call.drain().is_empty());
    assert_eq!(call.reopen(), BAD_STATE);
    let headers = b"\x00\x00\x15\x01\x04\x00\x00\x00\x01\x20\x88\x0f\x10\x10application/grpc";
    assert_eq!(call.feed(headers), OK);
    assert_eq!(call.feed(&[0, 0, 5, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0]), OK);
    let trailers = b"\x00\x00\x0f\x01\x05\x00\x00\x00\x01\x00\x0bgrpc-status\x010";
    assert_eq!(call.feed(trailers), OK);
    assert_eq!(call.reopen(), BAD_STATE);
    assert!(call.next());
    assert_eq!(call.reopen(), OK);
    assert_eq!(call.drain(), &[0, 0, 4, 8, 0, 0, 0, 0, 0, 0, 0, 0, 5]);
    assert_eq!(call.as_ref().connection(), window - EMPTY_ENVELOPE);
    assert_eq!(call.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()), OK);
    assert_eq!(&call.drain()[5..9], &[0, 0, 0, 3]);
    assert_eq!(call.feed(&[0, 0, 4, 3, 0, 0, 0, 0, 1, 0, 0, 0, 0]), OK);
    let credit = call.as_ref().credit();
    assert_eq!(call.feed(&[0, 0, 4, 8, 0, 0, 0, 0, 1, 0, 0, 0, 5]), OK);
    assert_eq!(call.as_ref().credit(), credit);
}

#[test]
fn reject_interleaved_continuation_and_truncated_envelope() {
    let mut call = open_call(EMPTY_SETTINGS);
    // Zero table update, :status 200, literal content-type.
    let headers = b"\x00\x00\x15\x01\x00\x00\x00\x00\x01\x20\x88\x0f\x10\x10application/grpc";
    assert_eq!(call.feed(headers), OK);
    assert_eq!(call.feed(EMPTY_SETTINGS), BAD_HEADERS);
    let mut call = open_call(EMPTY_SETTINGS);
    assert_eq!(call.feed(headers), OK);
    assert_eq!(call.feed(&[0, 0, 0, 9, 4, 0, 0, 0, 1]), OK);
    assert_eq!(call.feed(&[0, 0, 3, 0, 0, 0, 0, 0, 1, 0, 0, 0]), OK);
    let trailers = b"\x00\x00\x0f\x01\x05\x00\x00\x00\x01\x00\x0bgrpc-status\x010";
    assert_eq!(call.feed(trailers), BAD_MESSAGE);
    assert!(!call.next());
}

fn exercise(peer: SocketAddr, der: &[u8], public: &[u8], path: &str, request: &[u8]) {
    exercise_streams(
        peer,
        der,
        public,
        &[(path, request.to_vec())],
        false,
        None,
        None,
    );
}

fn exercise_streams(
    peer: SocketAddr,
    der: &[u8],
    public: &[u8],
    streams: &[(&str, Vec<u8>)],
    dynamic: bool,
    token: Option<&str>,
    expected_error: Option<(u64, &[u8])>,
) {
    let mut tls = tls::tls_client(HOST.as_bytes(), ALPN, der, public).unwrap();
    let tcp = TcpStream::connect_timeout(&peer, IO_TIMEOUT).unwrap();
    let mut socket =
        pulse::socket_attach(tcp.as_raw_fd(), IO_TIMEOUT.as_millis().try_into().unwrap()).unwrap();
    let mut call = if dynamic {
        Call::dynamic(MAX_MESSAGE, false)
    } else {
        Call::new(MAX_MESSAGE)
    };
    for (index, &(path, ref request)) in streams.iter().enumerate() {
        if index != 0 {
            assert_eq!(call.reopen(), OK);
            assert!(!call.next());
        }
        let mut replies = 0;
        loop {
            if call.as_ref().ready() && !call.as_ref().started() {
                let coding = match path {
                    OTLP_TRACES_PATH => "gzip",
                    OTLP_METRICS_PATH => "zstd",
                    _ => "identity",
                };
                assert_eq!(call.compression(coding.as_bytes()), OK);
                if path == ARROW_LOGS_PATH {
                    let started = match token {
                        Some(value) => call.start_bearer(
                            HOST.as_bytes(),
                            path.as_bytes(),
                            value.as_bytes(),
                            true,
                            false,
                        ),
                        None => call.start(HOST.as_bytes(), path.as_bytes()),
                    };
                    assert_eq!(started, OK);
                    assert_eq!(call.batch(request, 1), OK);
                    assert_eq!(call.half_close(), OK);
                } else {
                    use beacon_grpc::Service;
                    let service = match path {
                        OTLP_TRACES_PATH => Service::ExportTraces,
                        OTLP_METRICS_PATH => Service::ExportMetrics,
                        OTLP_LOGS_PATH => Service::ExportLogs,
                        _ => panic!("unknown export path {path}"),
                    };
                    if let Some(value) = token {
                        assert_eq!(
                            call.start_bearer(
                                HOST.as_bytes(),
                                path.as_bytes(),
                                value.as_bytes(),
                                true,
                                false
                            ),
                            OK
                        );
                        assert_eq!(call.send(request, true), OK);
                    } else {
                        assert_eq!(call.export_request(service, HOST.as_bytes(), request), OK);
                    }
                }
            }
            while tls::tls_connected(&tls) {
                let frames = call.drain();
                if frames.is_empty() {
                    break;
                }
                tls::tls_send(&mut tls, &frames).unwrap();
            }
            pulse::socket_write(&mut socket, &tls::tls_drain(&mut tls)).unwrap();
            let buf = pulse::socket_read(&mut socket, READ_FRAGMENT).unwrap();
            let plaintext = tls::tls_feed(&mut tls, &buf).unwrap();
            assert!(!tls::tls_closed(&tls));
            if plaintext.is_empty() {
                continue;
            }
            assert_eq!(call.feed(&plaintext), OK);
            while call.as_ref().started() {
                if path == ARROW_LOGS_PATH {
                    let (mut id, mut code) = (0, 0);
                    match call.ack(&mut id, &mut code) {
                        WAIT_STATUS | STREAM_CLOSED => break,
                        OK => {
                            assert_eq!(id, BATCH_ID as u64);
                            assert_eq!(code, OK);
                            assert!(call.as_ref().pending().to_vec().is_empty());
                        }
                        error => panic!("OTAP status error {error}"),
                    }
                } else {
                    match call.export_response() {
                        WAIT_STATUS => break,
                        RPC_FAILED if expected_error.is_some() => break,
                        OK => (),
                        other => panic!("unexpected export result {other}"),
                    }
                }
                if path != ARROW_LOGS_PATH {
                    let response = Otlp::read(
                        Signal::Response,
                        call.as_ref().message().as_slice(),
                        MAX_MESSAGE,
                        FIELD_LIMIT,
                    )
                    .unwrap();
                    assert_eq!(response.export_result().unwrap().as_ref().rejected(), 0);
                    // Any nonzero numeric value is a rejected item count.
                    assert!(
                        response
                            .as_ref()
                            .nodes()
                            .to_vec()
                            .iter()
                            .all(|n| n.value == 0)
                    );
                    replies += 1;
                    break;
                }
                let expected = BatchStatus::ok(BATCH_ID);
                assert_eq!(call.as_ref().message().as_slice(), expected.encode_to_vec());
                let mut id = 0;
                let mut code = 0;
                assert!(call.status(&mut id, &mut code));
                assert_eq!(id, BATCH_ID as u64);
                assert_eq!(code, OK);
                replies += 1;
            }
            if call.as_ref().status() != u64::MAX {
                if let Some((code, reason)) = expected_error {
                    assert_eq!(call.as_ref().status(), code);
                    assert_eq!(call.as_ref().reason().as_slice(), reason);
                } else {
                    assert_eq!(call.as_ref().status(), OK);
                }
                break;
            }
        }
        assert_eq!(replies, usize::from(expected_error.is_none()));
    }
    pulse::socket_close(&mut socket);
}

#[tokio::test]
async fn tonic_exports_to_vesper_server_over_tls() {
    use vesper_beacon_arrow::grpc::GrpcCompression;
    for (encoding, name) in [
        (GrpcCompression::None, "identity"),
        (GrpcCompression::Gzip, "gzip"),
        (GrpcCompression::Zstd, "zstd"),
    ] {
        for dynamic in [false, true] {
            receive_exports(encoding, name, dynamic, None, false).await;
            for token in [None, Some("unknown"), Some("second")] {
                receive_exports(encoding, name, dynamic, token, true).await;
            }
        }
    }
}

async fn receive_exports(
    encoding: vesper_beacon_arrow::grpc::GrpcCompression,
    name: &'static str,
    dynamic: bool,
    token: Option<&'static str>,
    protected: bool,
) {
    use vesper_beacon_arrow::grpc::BearerToken;
    const ALLOWED: &[u8] = b"first,second,third";
    const UNAUTHENTICATED: u64 = 16;
    let rejected = protected && token != Some("second");
    use std::io::{Read, Write};
    use vesper_beacon_arrow::grpc::{ClientTls, ConnectOptions, OtlpClient};
    use vesper_beacon_arrow::otlp::proto::{ExportLogsServiceRequest, ResourceLogs};
    const SCHEMA_URL: &str = "https://example.test/otel/v1";
    let cert = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
    let ca_pem = cert.cert.pem().into_bytes();
    let mut config = rustls::ServerConfig::builder_with_provider(
        rustls::crypto::ring::default_provider().into(),
    )
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![cert.cert.der().clone()],
        rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der()).into(),
    )
    .unwrap();
    config.alpn_protocols = vec![ALPN.to_vec()];
    let listener = StdListener::bind(("127.0.0.1", 0)).unwrap();
    let peer = listener.local_addr().unwrap();
    let server = tokio::task::spawn_blocking(move || {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(IO_TIMEOUT)).unwrap();
        socket.set_write_timeout(Some(IO_TIMEOUT)).unwrap();
        let mut tls = rustls::StreamOwned::new(
            rustls::ServerConnection::new(config.into()).unwrap(),
            socket,
        );
        let mut call = if dynamic {
            Call::dynamic(MAX_MESSAGE, true)
        } else {
            Call::listen(MAX_MESSAGE)
        };
        tls.write_all(&call.drain()).unwrap();
        let mut buf = [0u8; READ_FRAGMENT as usize];
        for (index, queue) in [RESERVED, RESERVED, FULL, CLOSED].into_iter().enumerate() {
            let nonempty = index == 1;
            if index != 0 {
                assert_eq!(call.reopen(), OK);
            }
            while !call.as_ref().reader().ended() {
                let n = tls.read(&mut buf).unwrap();
                assert_ne!(n, 0);
                let result = if protected {
                    call.feed_authorized(&buf[..n], ALLOWED)
                } else {
                    call.feed(&buf[..n])
                };
                assert_eq!(result, OK);
                tls.write_all(&call.drain()).unwrap();
            }
            assert_eq!(tls.conn.alpn_protocol(), Some(ALPN));
            if rejected {
                assert_eq!(call.as_ref().status(), UNAUTHENTICATED);
                assert!(!call.next());
                assert!(call.as_ref().body().as_slice().is_empty());
                continue;
            }
            assert_eq!(call.as_ref().route().as_slice(), OTLP_LOGS_PATH.as_bytes());
            assert!(call.next());
            let mut expected = Otlp::new(Signal::Logs, MAX_MESSAGE, FIELD_LIMIT);
            if nonempty {
                const RESOURCE_GROUP: u64 = 1;
                const SCHEMA: u64 = 3;
                let resource = expected.child(0, RESOURCE_GROUP).unwrap();
                expected
                    .bytes(resource, SCHEMA, SCHEMA_URL.as_bytes())
                    .unwrap();
            }
            let message = call.as_ref().message();
            assert_eq!(message.as_slice(), expected.write().unwrap());
            let parsed =
                Otlp::read(Signal::Logs, message.as_slice(), MAX_MESSAGE, FIELD_LIMIT).unwrap();
            assert_eq!(parsed.write().unwrap(), message.as_slice());
            assert!(!call.next());
            assert_eq!(call.compression(name.as_bytes()), OK);
            assert_eq!(call.service(), beacon_grpc::Service::ExportLogs);
            if queue == FULL {
                assert_eq!(
                    call.unary(queue, TIMEOUT_NS - 1, TIMEOUT_NS),
                    WAIT_ADMISSION
                );
                assert!(call.drain().is_empty());
            }
            assert_eq!(call.unary(queue, TIMEOUT_NS, TIMEOUT_NS), OK);
            tls.write_all(&call.drain()).unwrap();
            if queue == RESERVED {
                assert_eq!(call.finish(OK), OK);
                tls.write_all(&call.drain()).unwrap();
            }
        }
        tls.conn.send_close_notify();
        tls.flush().unwrap();
    });
    let options = ConnectOptions {
        bearer_token: token.map(|t| BearerToken::new(t).unwrap()),
        tls: Some(ClientTls {
            ca_pem,
            domain: Some(HOST.into()),
            identity: None,
        }),
        ..Default::default()
    };
    let mut client = OtlpClient::connect_with(&format!("https://{peer}"), &options, encoding)
        .await
        .unwrap();
    if rejected {
        for _ in [RESERVED, RESERVED, FULL, CLOSED] {
            let error = tokio::time::timeout(
                IO_TIMEOUT,
                client.export_logs(ExportLogsServiceRequest::default()),
            )
            .await
            .unwrap()
            .unwrap_err();
            let vesper_beacon_arrow::grpc::GrpcError::Status(status) = error else {
                panic!("unexpected authorization error {error:?}");
            };
            assert_eq!(status.code() as u64, UNAUTHENTICATED);
        }
        server.await.unwrap();
        return;
    }
    for request in [
        ExportLogsServiceRequest::default(),
        ExportLogsServiceRequest {
            resource_logs: vec![ResourceLogs {
                schema_url: SCHEMA_URL.into(),
                ..Default::default()
            }],
        },
    ] {
        tokio::time::timeout(IO_TIMEOUT, client.export_logs(request))
            .await
            .unwrap()
            .unwrap();
    }
    for (code, reason) in [(8, "receiver queue full"), (14, "receiver closed")] {
        let error = tokio::time::timeout(
            IO_TIMEOUT,
            client.export_logs(ExportLogsServiceRequest::default()),
        )
        .await
        .unwrap()
        .unwrap_err();
        let vesper_beacon_arrow::grpc::GrpcError::Status(status) = error else {
            panic!("unexpected queue error {error:?}");
        };
        assert_eq!(status.code() as i32, code);
        assert_eq!(status.message(), reason);
    }
    server.await.unwrap();
}

fn recover_exchange(
    peer: SocketAddr,
    der: &[u8],
    public: &[u8],
    request: &[u8],
    token: Option<&str>,
) {
    use beacon_grpc::{Exchange, Service};
    const INVALID_ARGUMENT: u64 = 3;
    const BAD_HPACK_INDEX: u8 = 0x80;
    let timeout = IO_TIMEOUT.as_nanos().try_into().unwrap();
    let mut exchange = Exchange::new(Service::ArrowLogs, MAX_MESSAGE, timeout);
    assert_eq!(exchange.configure(HOST.as_bytes(), b"zstd"), OK);
    let mut malformed = BatchArrowRecords::decode(request).unwrap();
    malformed.headers.push(BAD_HPACK_INDEX);
    let rejected = malformed.encode_to_vec();
    for (batch, expected) in [(rejected.as_slice(), INVALID_ARGUMENT), (request, OK)] {
        let tcp = TcpStream::connect_timeout(&peer, IO_TIMEOUT).unwrap();
        let mut transport = channel::stream_attach(
            tcp.as_raw_fd(),
            IO_TIMEOUT.as_millis().try_into().unwrap(),
            HOST.as_bytes(),
            ALPN,
            der,
            public,
        )
        .unwrap();
        if expected == OK {
            assert_eq!(exchange.reconnect(), OK);
        }
        let start = Instant::now();
        let mut plaintext = Vec::new();
        loop {
            let elapsed = start.elapsed().as_nanos().try_into().unwrap();
            let step = match token {
                Some(value) => exchange.step_bearer(batch, &plaintext, elapsed, value.as_bytes()),
                None => exchange.step(batch, &plaintext, elapsed),
            };
            match step {
                WAIT_CREDIT | WAIT_STATUS => (),
                OK => break,
                error => panic!("exchange failed: {error}"),
            }
            let outbound = exchange.flush(channel::stream_connected(&transport));
            plaintext = channel::stream_step(&mut transport, &outbound).unwrap();
        }
        assert_eq!(exchange.as_ref().batch_id(), BATCH_ID as u64);
        assert_eq!(exchange.as_ref().status_code(), expected);
        assert_eq!(
            exchange.as_ref().status_message().as_slice().is_empty(),
            expected == OK
        );
        assert!(!exchange.retryable());
        assert_eq!(exchange.as_ref().retired(), expected != OK);
        channel::channel_close(&mut transport);
    }
    assert_eq!(exchange.as_ref().streams_opened(), 2);
    exchange.disconnect();
    assert_eq!(exchange.submit(request), RECONNECT);
}

#[tokio::test]
async fn logs_over_tls_to_tonic() {
    export_logs(None).await;
    export_logs(Some(SAMPLE_TOKEN)).await;
}

fn auth_config(token: Option<&str>) -> ServerConfig {
    ServerConfig {
        bearer_tokens: token
            .map(|value| vesper_beacon_arrow::grpc::BearerToken::new(value).unwrap())
            .into_iter()
            .collect(),
        ..ServerConfig::default()
    }
}

async fn export_logs(token: Option<&'static str>) {
    let cert = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
    let der = cert.cert.der().to_vec();
    let public = cert.signing_key.public_key_raw().to_vec();
    let tls = ServerTls {
        cert_pem: cert.cert.pem().into_bytes(),
        key_pem: cert.signing_key.serialize_pem().into_bytes(),
        client_ca_pem: None,
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let peer = listener.local_addr().unwrap();
    let (service, mut rx) = OtapService::new(auth_config(token));
    let (stop, shutdown) = oneshot::channel();
    let server = tokio::spawn(async move {
        serve_otap_tls(listener, service, Some(&tls), async {
            let _ = shutdown.await;
        })
        .await
        .unwrap();
    });
    let request = log_request();
    tokio::task::spawn_blocking(move || {
        if token.is_some() {
            exercise_streams(
                peer,
                &der,
                &public,
                &[(ARROW_LOGS_PATH, request.clone())],
                false,
                token,
                None,
            );
        } else {
            exercise(peer, &der, &public, ARROW_LOGS_PATH, &request);
        }
        recover_exchange(peer, &der, &public, &request, token);
    })
    .await
    .unwrap();
    for _ in 0..2 {
        let got = tokio::time::timeout(IO_TIMEOUT, rx.recv())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(got.batch.logs[0].body, Some(DecodedValue::Str(BODY.into())));
    }
    stop.send(()).unwrap();
    server.await.unwrap();
}

#[test]
fn bearer_syntax_matches_the_tonic_client_and_denial_preserves_the_call() {
    use vesper_beacon_arrow::grpc::BearerToken;
    const INVALID_TOKEN: u64 = 17;
    const INSECURE_AUTH: u64 = 18;
    const OVER_LIMIT: u64 = 6;
    const MAX_FRAME: usize = 16_384;
    const NEVER_INDEXED: &[u8] = b"\x10\x0dauthorization";
    let mut call = Call::new(MAX_MESSAGE);
    call.drain();
    assert_eq!(call.feed(EMPTY_SETTINGS), OK);
    call.drain();
    assert_eq!(call.feed(SETTINGS_ACK), OK);
    let start = |call: &mut Call, token: &[u8], tls, allow| {
        call.start_bearer(
            HOST.as_bytes(),
            OTLP_LOGS_PATH.as_bytes(),
            token,
            tls,
            allow,
        )
    };
    for byte in 0..=u8::MAX {
        let raw = [b'a', byte, b'b'];
        let valid = std::str::from_utf8(&raw).is_ok_and(|s| BearerToken::new(s).is_ok());
        assert_eq!(
            start(&mut call, &raw, false, false),
            if valid { INSECURE_AUTH } else { INVALID_TOKEN },
            "byte {byte}"
        );
    }
    for token in ["", "=", "==", "a=b", "a\r\nb", "a b", "é"] {
        assert_eq!(
            start(&mut call, token.as_bytes(), true, false),
            INVALID_TOKEN
        );
    }
    assert_eq!(
        start(&mut call, &vec![b'a'; MAX_FRAME], true, false),
        OVER_LIMIT
    );
    assert!(!call.as_ref().started());
    assert!(call.drain().is_empty());
    assert_eq!(start(&mut call, SAMPLE_TOKEN.as_bytes(), false, true), OK);
    let frames = call.drain();
    assert!(
        frames
            .windows(NEVER_INDEXED.len())
            .any(|w| w == NEVER_INDEXED)
    );
    assert!(frames.ends_with(format!("Bearer {SAMPLE_TOKEN}").as_bytes()));
}

const SAMPLE_TOKEN: &str = "Ac9-._~+/===";

fn otlp_exports(peer: SocketAddr, der: &[u8], public: &[u8], dynamic: bool, token: Option<&str>) {
    const RESOURCE_GROUP: u64 = 1;
    const SCOPE_GROUP: u64 = 2;
    const RECORD: u64 = 2;
    const TRACE_ID: u64 = 1;
    const SPAN_ID: u64 = 2;
    const SPAN_NAME: u64 = 5;
    const SPAN_START: u64 = 7;
    const SPAN_END: u64 = 8;
    const LOG_BODY: u64 = 5;
    const STRING: u64 = 1;
    const METRIC_NAME: u64 = 1;
    const GAUGE: u64 = 5;
    const POINT: u64 = 1;
    const INT_VALUE: u64 = 6;
    let mut streams = Vec::new();
    for (signal, path) in [
        (Signal::Traces, OTLP_TRACES_PATH),
        (Signal::Metrics, OTLP_METRICS_PATH),
        (Signal::Logs, OTLP_LOGS_PATH),
    ] {
        let mut m = Otlp::new(signal, MAX_MESSAGE, FIELD_LIMIT);
        let resource = m.child(0, RESOURCE_GROUP).unwrap();
        let scope = m.child(resource, SCOPE_GROUP).unwrap();
        let item = m.child(scope, RECORD).unwrap();
        match signal {
            Signal::Traces => {
                m.bytes(item, TRACE_ID, &[1; 16]).unwrap();
                m.bytes(item, SPAN_ID, &[2; 8]).unwrap();
                m.bytes(item, SPAN_NAME, OTLP_SPAN.as_bytes()).unwrap();
                m.number(item, SPAN_START, 10).unwrap();
                m.number(item, SPAN_END, 20).unwrap();
            }
            Signal::Metrics => {
                m.bytes(item, METRIC_NAME, OTLP_GAUGE.as_bytes()).unwrap();
                let gauge = m.child(item, GAUGE).unwrap();
                let point = m.child(gauge, POINT).unwrap();
                m.number(point, INT_VALUE, 42).unwrap();
            }
            Signal::Logs => {
                let body = m.child(item, LOG_BODY).unwrap();
                m.bytes(body, STRING, OTLP_BODY.as_bytes()).unwrap();
            }
            Signal::Response => unreachable!(),
        }
        streams.push((path, m.write().unwrap()));
    }
    exercise_streams(peer, der, public, &streams, dynamic, token, None);
}

#[tokio::test]
async fn otlp_all_signals_over_tls_to_tonic() {
    for dynamic in [false, true] {
        export_signals(dynamic, None).await;
        export_signals(dynamic, Some(SAMPLE_TOKEN)).await;
        // Force an HPACK literal length spanning multiple bytes.
        if dynamic {
            export_signals(
                dynamic,
                Some(concat!(
                    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789",
                    "abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789"
                )),
            )
            .await;
        }
    }
}

async fn export_signals(dynamic: bool, token: Option<&'static str>) {
    let cert = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
    let der = cert.cert.der().to_vec();
    let public = cert.signing_key.public_key_raw().to_vec();
    let tls = ServerTls {
        cert_pem: cert.cert.pem().into_bytes(),
        key_pem: cert.signing_key.serialize_pem().into_bytes(),
        client_ca_pem: None,
    };
    let listener = TcpListener::bind(("127.0.0.1", 0)).await.unwrap();
    let peer = listener.local_addr().unwrap();
    let (service, mut rx) = OtlpService::new(auth_config(token));
    let (stop, shutdown) = oneshot::channel();
    let server = tokio::spawn(async move {
        serve_otlp_tls(listener, service, Some(&tls), async {
            let _ = shutdown.await;
        })
        .await
        .unwrap();
    });
    let (der, public) = tokio::task::spawn_blocking(move || {
        if token.is_some() {
            const UNAUTHENTICATED: u64 = 16;
            for denied in [None, Some("different")] {
                exercise_streams(
                    peer,
                    &der,
                    &public,
                    &[(OTLP_LOGS_PATH, Vec::new())],
                    dynamic,
                    denied,
                    Some((UNAUTHENTICATED, b"")),
                );
            }
        }
        otlp_exports(peer, &der, &public, dynamic, token);
        (der, public)
    })
    .await
    .unwrap();
    let OtlpReceived::Traces(traces) = rx.recv().await.unwrap() else {
        panic!("missing spans")
    };
    assert_eq!(
        traces.resource_spans[0].scope_spans[0].spans[0].name,
        OTLP_SPAN
    );
    let OtlpReceived::Metrics(metrics) = rx.recv().await.unwrap() else {
        panic!("missing metrics")
    };
    assert_eq!(
        metrics.resource_metrics[0].scope_metrics[0].metrics[0].name,
        OTLP_GAUGE
    );
    let OtlpReceived::Logs(logs) = rx.recv().await.unwrap() else {
        panic!("missing logs")
    };
    assert_eq!(
        logs.resource_logs[0].scope_logs[0].log_records[0]
            .body
            .as_ref()
            .unwrap()
            .value,
        Some(vesper_beacon_arrow::otlp::proto::any_value::Value::StringValue(OTLP_BODY.into()))
    );
    drop(rx);
    tokio::task::spawn_blocking(move || {
        const UNAVAILABLE: u64 = 14;
        exercise_streams(
            peer,
            &der,
            &public,
            &[(OTLP_LOGS_PATH, Vec::new())],
            dynamic,
            token,
            Some((UNAVAILABLE, b"receiver closed")),
        );
    })
    .await
    .unwrap();
    stop.send(()).unwrap();
    server.await.unwrap();
}

fn log_request() -> Vec<u8> {
    let mut record = LogRecord {
        time_unix_ns: Some(LOG_TIMESTAMP),
        severity: Severity::INFO,
        ..LogRecord::default()
    };
    record.set_body(BODY);
    let mut batch = LogsEncoder::new(EncoderConfig::default())
        .encode(&[ResourceGroup::single(
            Resource::default(),
            Scope::default(),
            vec![record],
        )])
        .unwrap();
    batch.batch_id = BATCH_ID;
    let expected = batch.encode_to_vec();
    // The writer receives only scalar cells. Its schema, dictionary
    // batches, null masks and record buffers must match the Rust oracle.
    let [payload] = batch.arrow_payloads.as_mut_slice() else {
        panic!("one log payload")
    };
    assert_eq!(payload.r#type, ArrowPayloadType::Logs as i32);
    let mut writer = Writer::new(ArrowPayloadType::Logs as u64, false, false, DICTIONARY_CAP);
    let mut cells = vec![0; 3 * size_of::<u16>()]; // log, resource and scope IDs
    cells.extend_from_slice(&LOG_TIMESTAMP.to_le_bytes());
    cells.extend_from_slice(&i32::from(Severity::INFO.number()).to_le_bytes());
    cells.push(value_type::STR);
    cells.extend_from_slice(BODY.as_bytes());
    let lengths = [
        2, // id
        2,
        ABSENT,
        ABSENT, // resource
        2,
        ABSENT,
        ABSENT,
        ABSENT,
        ABSENT, // scope and schema URL
        8,
        ABSENT,
        ABSENT,
        ABSENT, // time and trace context
        4,
        ABSENT, // severity
        1,
        BODY.len() as i64,
        ABSENT,
        ABSENT,
        ABSENT,
        ABSENT,
        ABSENT, // body
        ABSENT,
        ABSENT,
        ABSENT, // dropped attributes, flags and event name
    ];
    assert!(writer.batch(1, &lengths, &cells));
    payload.record = writer.as_ref().wire().to_vec();
    let request = batch.encode_to_vec();
    assert_eq!(request, expected);
    request
}

struct Collector {
    dir: PathBuf,
    child: Child,
}

impl Drop for Collector {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

#[test]
#[ignore = "requires VESPER_OTELCOL pointing to otelcol-contrib"]
fn logs_over_tls_to_collector() {
    collector_exports(None);
    collector_exports(Some(SAMPLE_TOKEN));
}

fn collector_exports(token: Option<&str>) {
    let binary = std::env::var_os("VESPER_OTELCOL").expect("set VESPER_OTELCOL");
    let listener = StdListener::bind(("127.0.0.1", 0)).unwrap();
    let peer = listener.local_addr().unwrap();
    let otlp_listener = StdListener::bind(("127.0.0.1", 0)).unwrap();
    let otlp_peer = otlp_listener.local_addr().unwrap();
    let cert = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
    let dir = std::env::temp_dir().join(format!("beacon-grpc-peer-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("cert.pem"), cert.cert.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), cert.signing_key.serialize_pem()).unwrap();
    let (extensions, auth, enabled) = match token {
        Some(value) => (
            format!("extensions:\n  bearertokenauth/server:\n    token: {value}\n"),
            "\n        auth:\n          authenticator: bearertokenauth/server",
            "\n  extensions: [bearertokenauth/server]",
        ),
        None => (String::new(), "", ""),
    };
    let config = format!(
        r#"{extensions}receivers:
  otlp:
    protocols:
      grpc:
        endpoint: {otlp_peer}{auth}
        tls:
          cert_file: cert.pem
          key_file: key.pem
  otelarrow:
    protocols:
      grpc:
        endpoint: {peer}{auth}
        tls:
          cert_file: cert.pem
          key_file: key.pem
exporters:
  file:
    path: logs.json
    flush_interval: 100ms
service:{enabled}
  telemetry:
    metrics:
      level: none
  pipelines:
    logs:
      receivers: [otelarrow, otlp]
      exporters: [file]
    metrics:
      receivers: [otlp]
      exporters: [file]
    traces:
      receivers: [otlp]
      exporters: [file]
"#
    );
    std::fs::write(dir.join("collector.yaml"), config).unwrap();
    drop(listener);
    drop(otlp_listener);
    let child = Command::new(binary)
        .current_dir(&dir)
        .arg("--config=collector.yaml")
        .spawn()
        .unwrap();
    let mut collector = Collector { dir, child };
    let deadline = Instant::now() + IO_TIMEOUT;
    while TcpStream::connect(peer).is_err() || TcpStream::connect(otlp_peer).is_err() {
        assert!(
            collector.child.try_wait().unwrap().is_none(),
            "collector exited"
        );
        assert!(Instant::now() < deadline, "collector startup timed out");
        std::thread::sleep(POLL_INTERVAL);
    }
    if token.is_some() {
        const UNAUTHENTICATED: u64 = 16;
        for (address, path, request) in [
            (otlp_peer, OTLP_LOGS_PATH, Vec::new()),
            (peer, ARROW_LOGS_PATH, log_request()),
        ] {
            for (denied, reason) in [
                (None, "missing or empty authorization header: Authorization"),
                (
                    Some("wrong"),
                    "provided authorization does not match expected scheme or token",
                ),
            ] {
                exercise_streams(
                    address,
                    cert.cert.der(),
                    cert.signing_key.public_key_raw(),
                    &[(path, request.clone())],
                    false,
                    denied,
                    Some((UNAUTHENTICATED, reason.as_bytes())),
                );
            }
        }
    }
    exercise_streams(
        peer,
        cert.cert.der(),
        cert.signing_key.public_key_raw(),
        &[(ARROW_LOGS_PATH, log_request())],
        false,
        token,
        None,
    );
    otlp_exports(
        otlp_peer,
        cert.cert.der(),
        cert.signing_key.public_key_raw(),
        false,
        token,
    );
    let output = collector.dir.join("logs.json");
    let deadline = Instant::now() + IO_TIMEOUT;
    loop {
        let exported = std::fs::read_to_string(&output).unwrap_or_default();
        if [BODY, OTLP_BODY, OTLP_SPAN, OTLP_GAUGE]
            .iter()
            .all(|v| exported.contains(v))
        {
            break;
        }
        assert!(
            Instant::now() < deadline,
            "collector did not export all four records: {exported}"
        );
        std::thread::sleep(POLL_INTERVAL);
    }
}
