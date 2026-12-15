//! Real TLS/TCP transport and an independent tonic HTTP/2 peer. The
//! client passes arbitrary read fragments through Vesper TLS and HTTP/2.
extern crate vesper_crypto_sys;
use beacon_grpc::Call;
use beacon_ipc::Stream;
use std::net::{SocketAddr, TcpListener as StdListener, TcpStream};
use std::os::fd::AsRawFd;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};
use tokio::net::TcpListener;
use tokio::sync::oneshot;
use vesper_beacon_arrow::grpc::{
    ARROW_LOGS_PATH, OtapService, ServerConfig, ServerTls, serve_otap_tls,
};
use vesper_beacon_arrow::otap::proto::{BatchStatus, ProtoMessage};
use vesper_beacon_arrow::otap::{
    DecodedValue, EncoderConfig, LogRecord, LogsEncoder, Resource, ResourceGroup, Scope, Severity,
};

const HOST: &str = "localhost";
const ALPN: &[u8] = b"h2";
const IO_TIMEOUT: Duration = Duration::from_secs(10);
const POLL_INTERVAL: Duration = Duration::from_millis(50);
const READ_FRAGMENT: u64 = 17;
const MAX_MESSAGE: u64 = 1 << 20;
const OK: u64 = 0;
const BATCH_ID: i64 = 301;
const BODY: &str = "OTAP from Vesper";
const BAD_WINDOW: u64 = 3;
const BAD_HEADERS: u64 = 4;
const BAD_MESSAGE: u64 = 5;
const IPC_SCHEMA: u64 = 1;
const WAIT_CREDIT: u64 = 8;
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

fn exercise(peer: SocketAddr, der: &[u8], public: &[u8], request: &[u8]) {
    let mut tls = tls::tls_client(HOST.as_bytes(), ALPN, der, public).unwrap();
    let tcp = TcpStream::connect_timeout(&peer, IO_TIMEOUT).unwrap();
    let mut socket =
        pulse::socket_attach(tcp.as_raw_fd(), IO_TIMEOUT.as_millis().try_into().unwrap()).unwrap();
    let mut call = Call::new(MAX_MESSAGE);
    let mut replies = 0;
    loop {
        if call.as_ref().ready() && !call.as_ref().started() {
            assert_eq!(call.start(HOST.as_bytes(), ARROW_LOGS_PATH.as_bytes()), OK);
            assert_eq!(call.send(request, true), OK);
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
        while call.next() {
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
            assert_eq!(call.as_ref().status(), OK);
            break;
        }
    }
    pulse::socket_close(&mut socket);
    assert_eq!(replies, 1);
}

#[tokio::test]
async fn logs_over_tls_to_tonic() {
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
    let (service, mut rx) = OtapService::new(ServerConfig::default());
    let (stop, shutdown) = oneshot::channel();
    let server = tokio::spawn(async move {
        serve_otap_tls(listener, service, Some(&tls), async {
            let _ = shutdown.await;
        })
        .await
        .unwrap();
    });
    let request = log_request();
    tokio::task::spawn_blocking(move || exercise(peer, &der, &public, &request))
        .await
        .unwrap();
    let got = tokio::time::timeout(IO_TIMEOUT, rx.recv())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(got.batch.logs[0].body, Some(DecodedValue::Str(BODY.into())));
    stop.send(()).unwrap();
    server.await.unwrap();
}

fn log_request() -> Vec<u8> {
    let mut record = LogRecord {
        time_unix_ns: Some(5),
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
    for payload in &mut batch.arrow_payloads {
        // The first fragment includes a schema followed by dictionaries
        // and a record batch. Give the writer only the normalized columns.
        let mut decoder = Stream::new();
        let mut encoder = Stream::new();
        let source = std::mem::take(&mut payload.record);
        let mut input = source.as_slice();
        while !input.is_empty() {
            let n = decoder.next(input) as usize;
            assert_ne!(n, 0);
            let step = decoder.as_ref();
            if step.kind() == IPC_SCHEMA {
                assert_eq!(encoder.next(step.wire().as_slice()), n as u64);
            } else {
                assert!(encoder.encode(
                    step.kind(),
                    step.rows(),
                    step.dict_id(),
                    step.delta(),
                    false,
                    step.nodes().as_slice(),
                    step.ranges().as_slice(),
                    step.values().as_slice(),
                ));
            }
            payload
                .record
                .extend_from_slice(encoder.as_ref().wire().as_slice());
            input = &input[n..];
        }
    }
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
    let binary = std::env::var_os("VESPER_OTELCOL").expect("set VESPER_OTELCOL");
    let listener = StdListener::bind(("127.0.0.1", 0)).unwrap();
    let peer = listener.local_addr().unwrap();
    let cert = rcgen::generate_simple_self_signed(vec![HOST.to_owned()]).unwrap();
    let dir = std::env::temp_dir().join(format!("beacon-grpc-peer-{}", std::process::id()));
    std::fs::create_dir(&dir).unwrap();
    std::fs::write(dir.join("cert.pem"), cert.cert.pem()).unwrap();
    std::fs::write(dir.join("key.pem"), cert.signing_key.serialize_pem()).unwrap();
    let config = format!(
        r#"receivers:
  otelarrow:
    protocols:
      grpc:
        endpoint: {peer}
        tls:
          cert_file: cert.pem
          key_file: key.pem
exporters:
  file:
    path: logs.json
    flush_interval: 100ms
service:
  telemetry:
    metrics:
      level: none
  pipelines:
    logs:
      receivers: [otelarrow]
      exporters: [file]
"#
    );
    std::fs::write(dir.join("collector.yaml"), config).unwrap();
    drop(listener);
    let child = Command::new(binary)
        .current_dir(&dir)
        .arg("--config=collector.yaml")
        .spawn()
        .unwrap();
    let mut collector = Collector { dir, child };
    let deadline = Instant::now() + IO_TIMEOUT;
    while TcpStream::connect(peer).is_err() {
        assert!(
            collector.child.try_wait().unwrap().is_none(),
            "collector exited"
        );
        assert!(Instant::now() < deadline, "collector startup timed out");
        std::thread::sleep(POLL_INTERVAL);
    }
    exercise(
        peer,
        cert.cert.der(),
        cert.signing_key.public_key_raw(),
        &log_request(),
    );
    let output = collector.dir.join("logs.json");
    let deadline = Instant::now() + IO_TIMEOUT;
    while !std::fs::read_to_string(&output)
        .unwrap_or_default()
        .contains(BODY)
    {
        assert!(
            Instant::now() < deadline,
            "collector did not export the OTAP record"
        );
        std::thread::sleep(POLL_INTERVAL);
    }
}
