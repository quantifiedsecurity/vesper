//! Replay the Apache Kafka trace over real loopback sockets. The Rust
//! host supplies a connected fd. Pulse performs every client read and
//! write, including the TLS handshake and encrypted application records.
extern crate vesper_crypto_sys;

mod peer;
use channel::{
    ChannelError, vesper__flux_2pulse__SocketError as ChannelSocketError,
    vesper__flux_2tls__TlsError as ChannelTlsError,
};
use peer::{HOST, peer};
use pulse::SocketError;
use rcgen::PKCS_ECDSA_P256_SHA256;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::fd::AsRawFd;
use std::time::Duration;

const TRACE: &[u8] = include_bytes!("kafka-4.3.2.wire");
const TIMEOUT_MS: i32 = 10000;
const TIMEOUT: Duration = Duration::from_secs(10);
const PREFIX: usize = size_of::<i32>();
const MAX_REPLY: u64 = 1 << 20;
const FRAGMENT: u64 = 71;
const PAIRS: usize = 12;

fn frame<'a>(trace: &mut &'a [u8]) -> &'a [u8] {
    let size = i32::from_be_bytes(trace[..PREFIX].try_into().unwrap());
    let (body, rest) = trace.split_at(PREFIX + usize::try_from(size).unwrap());
    *trace = rest;
    body
}

fn loopback() -> (TcpStream, TcpStream) {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let stream = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
    let (server, _) = listener.accept().unwrap();
    server.set_read_timeout(Some(TIMEOUT)).unwrap();
    server.set_write_timeout(Some(TIMEOUT)).unwrap();
    server.set_nodelay(true).unwrap();
    (stream, server)
}

fn broker(mut io: impl Read + Write) {
    let mut trace = TRACE;
    for _ in 0..PAIRS {
        let expected = frame(&mut trace);
        let mut request = vec![0; expected.len()];
        io.read_exact(&mut request).unwrap();
        assert_eq!(request, expected);
        let reply = frame(&mut trace);
        for part in reply.chunks(FRAGMENT as usize) {
            io.write_all(part).unwrap();
            io.flush().unwrap();
        }
    }
    assert!(trace.is_empty());
}

#[test]
fn pulse_kafka_replay() {
    let (stream, server) = loopback();
    let worker = std::thread::spawn(|| broker(server));
    let mut socket = pulse::socket_attach(stream.as_raw_fd(), TIMEOUT_MS).unwrap();
    let mut trace = TRACE;
    for _ in 0..PAIRS {
        let request = frame(&mut trace);
        let response = pulse::kafka_exchange(&mut socket, request, MAX_REPLY).unwrap();
        assert_eq!(response, &frame(&mut trace)[PREFIX..]);
    }
    pulse::socket_close(&mut socket);
    worker.join().unwrap();
}

#[test]
fn pulse_kafka_tls_replay() {
    let (stream, server) = loopback();
    let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
    let worker = std::thread::spawn(move || broker(rustls::StreamOwned::new(peer.server, server)));
    let mut channel = channel::channel_open(
        stream.as_raw_fd(),
        TIMEOUT_MS,
        HOST.as_bytes(),
        &peer.der,
        &peer.public,
    )
    .unwrap();
    let mut trace = TRACE;
    for _ in 0..PAIRS {
        let response = channel::channel_call(&mut channel, frame(&mut trace), MAX_REPLY).unwrap();
        assert_eq!(response, &frame(&mut trace)[PREFIX..]);
    }
    channel::channel_close(&mut channel);
    worker.join().unwrap();
}

#[test]
fn stream_preserves_server_first_data_and_closes_after_peer_shutdown() {
    const H2: &[u8] = b"h2";
    const SETTINGS: &[u8] = &[0, 0, 0, 4, 0, 0, 0, 0, 0];
    const ACK: &[u8] = &[0, 0, 0, 4, 1, 0, 0, 0, 0];
    let (stream, server) = loopback();
    let mut peer = peer(&PKCS_ECDSA_P256_SHA256, H2);
    let worker = std::thread::spawn(move || {
        // Queue SETTINGS before rustls processes the ClientHello.
        peer.server.writer().write_all(SETTINGS).unwrap();
        let mut io = rustls::StreamOwned::new(peer.server, server);
        let mut ack = [0; ACK.len()];
        io.read_exact(&mut ack).unwrap();
        assert_eq!(ack, ACK);
        io.conn.send_close_notify();
        io.flush().unwrap();
        let mut end = [0];
        assert_eq!(io.read(&mut end).unwrap(), 0);
    });
    let mut transport = channel::stream_attach(
        stream.as_raw_fd(),
        TIMEOUT_MS,
        HOST.as_bytes(),
        H2,
        &peer.der,
        &peer.public,
    )
    .unwrap();
    assert!(!channel::stream_connected(&transport));
    let mut data = Vec::new();
    while data.len() < SETTINGS.len() {
        data.extend(channel::stream_step(&mut transport, &[]).unwrap());
    }
    assert_eq!(data, SETTINGS);
    assert!(channel::stream_connected(&transport));
    let mut outgoing = ACK;
    loop {
        match channel::stream_step(&mut transport, outgoing) {
            Ok(bytes) => assert!(bytes.is_empty()),
            Err(ChannelError::ChannelTransport {
                error: ChannelSocketError::SocketEof,
            }) => break,
            Err(error) => panic!("{error:?}"),
        }
        outgoing = &[];
    }
    channel::channel_close(&mut transport);
    worker.join().unwrap();
}

#[test]
fn channel_rejects_bad_responses_and_stops_reusing_the_connection() {
    use ChannelSocketError::{BadResponse, OversizedResponse, SocketEof};
    for (reply, error) in [
        (&[0x7f, 0xff, 0xff, 0xff][..], OversizedResponse),
        (&[0, 0, 0, 4, 0, 0, 0, 100], BadResponse),
        (&[0, 0, 0, 4, 0, 0, 0, 1, 0], BadResponse),
        (&[0, 0, 0, 4, 0], SocketEof),
    ] {
        let (stream, server) = loopback();
        let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
        let mut trace = TRACE;
        let request = frame(&mut trace);
        let worker = std::thread::spawn(move || {
            let mut io = rustls::StreamOwned::new(peer.server, server);
            let mut got = vec![0; request.len()];
            io.read_exact(&mut got).unwrap();
            assert_eq!(got, request);
            // Split the prefix between authenticated application records.
            io.write_all(&reply[..1]).unwrap();
            io.flush().unwrap();
            io.write_all(&reply[1..]).unwrap();
            io.flush().unwrap();
        });
        let mut channel = channel::channel_open(
            stream.as_raw_fd(),
            TIMEOUT_MS,
            HOST.as_bytes(),
            &peer.der,
            &peer.public,
        )
        .unwrap();
        assert_eq!(
            channel::channel_call(&mut channel, request, MAX_REPLY),
            Err(ChannelError::ChannelTransport { error })
        );
        assert_eq!(
            channel::channel_call(&mut channel, request, MAX_REPLY),
            Err(ChannelError::ChannelTls {
                error: ChannelTlsError::WrongTlsPhase
            })
        );
        channel::channel_close(&mut channel);
        worker.join().unwrap();
    }
}

#[test]
fn channel_handshake_propagates_timeout_and_pin_mismatch() {
    let (stream, _idle_server) = loopback();
    let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
    assert!(matches!(
        channel::channel_open(
            stream.as_raw_fd(),
            0,
            HOST.as_bytes(),
            &peer.der,
            &peer.public
        ),
        Err(ChannelError::ChannelTransport {
            error: ChannelSocketError::SocketTimeout
        })
    ));
    let (stream, server) = loopback();
    let worker = std::thread::spawn(move || {
        let mut io = rustls::StreamOwned::new(peer.server, server);
        // The client must abort before sending any application data.
        assert!(!matches!(io.read(&mut [0]), Ok(1)));
    });
    assert!(matches!(
        channel::channel_open(
            stream.as_raw_fd(),
            TIMEOUT_MS,
            HOST.as_bytes(),
            b"wrong",
            &peer.public
        ),
        Err(ChannelError::ChannelTls {
            error: ChannelTlsError::CertificateMismatch
        })
    ));
    drop(stream);
    worker.join().unwrap();
}

#[test]
fn pulse_timeout_eof_and_invalid_frames() {
    let (stream, server) = loopback();
    let mut socket = pulse::socket_attach(stream.as_raw_fd(), 0).unwrap();
    assert_eq!(
        pulse::socket_read(&mut socket, FRAGMENT),
        Err(SocketError::SocketTimeout)
    );
    drop(server);
    let mut socket = pulse::socket_attach(stream.as_raw_fd(), TIMEOUT_MS).unwrap();
    assert_eq!(
        pulse::socket_read(&mut socket, FRAGMENT),
        Err(SocketError::SocketEof)
    );
    for (response, error) in [
        (
            &[0x7f, 0xff, 0xff, 0xff][..],
            SocketError::OversizedResponse,
        ),
        (&[0, 0, 0, 4, 0, 0, 0, 100], SocketError::BadResponse),
    ] {
        let (stream, mut server) = loopback();
        let mut socket = pulse::socket_attach(stream.as_raw_fd(), TIMEOUT_MS).unwrap();
        server.write_all(response).unwrap();
        let mut trace = TRACE;
        assert_eq!(
            pulse::kafka_exchange(&mut socket, frame(&mut trace), MAX_REPLY),
            Err(error)
        );
        assert_eq!(
            pulse::socket_read(&mut socket, FRAGMENT),
            Err(SocketError::SocketEof)
        );
        pulse::socket_close(&mut socket);
    }
}
