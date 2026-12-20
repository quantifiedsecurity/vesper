//! Replay the Apache Kafka trace over real loopback sockets. The Rust
//! host tests both borrowed descriptors and Vesper-owned connections. Pulse performs every client read and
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
#[cfg(unix)]
use std::os::fd::AsRawFd;
#[cfg(windows)]
use std::os::windows::io::AsRawSocket;
use std::time::Duration;

const TRACE: &[u8] = include_bytes!("kafka-4.3.2.wire");
const TIMEOUT_MS: i32 = 10000;
const TIMEOUT: Duration = Duration::from_secs(10);
const PREFIX: usize = size_of::<i32>();
const MAX_REPLY: u64 = 1 << 20;
const FRAGMENT: u64 = 71;
const PAIRS: usize = 12;
const REPLAY_CLIENT: &[u8] = b"flux-replay";

fn frame<'a>(trace: &mut &'a [u8]) -> &'a [u8] {
    let size = i32::from_be_bytes(trace[..PREFIX].try_into().unwrap());
    let (body, rest) = trace.split_at(PREFIX + usize::try_from(size).unwrap());
    *trace = rest;
    body
}

/// The descriptor a Vesper stream wraps: a file descriptor, or a SOCKET's value
/// (a kernel handle that fits 32 bits).
fn raw(stream: &TcpStream) -> i32 {
    #[cfg(unix)]
    {
        stream.as_raw_fd()
    }
    #[cfg(windows)]
    {
        i32::try_from(stream.as_raw_socket()).unwrap()
    }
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
    let mut socket = pulse::socket_attach(raw(&stream), TIMEOUT_MS).unwrap();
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
        raw(&stream),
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
        raw(&stream),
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
fn dial_replays_both_address_families_and_releases_its_socket() {
    use std::net::{Ipv4Addr, Ipv6Addr};
    for (addr, octets) in [
        ("127.0.0.1", Ipv4Addr::LOCALHOST.octets().to_vec()),
        ("::1", Ipv6Addr::LOCALHOST.octets().to_vec()),
    ] {
        let listener = TcpListener::bind((addr, 0)).unwrap();
        let port = listener.local_addr().unwrap().port();
        let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
        let worker = std::thread::spawn(move || {
            let (server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(TIMEOUT)).unwrap();
            broker(rustls::StreamOwned::new(peer.server, server));
        });
        let mut channel = channel::channel_dial(
            &octets,
            port,
            0,
            TIMEOUT_MS,
            HOST.as_bytes(),
            &peer.der,
            &peer.public,
        )
        .unwrap();
        // Linux shows which socket a descriptor names, so closing is visible.
        #[cfg(target_os = "linux")]
        let path = format!("/proc/self/fd/{}", channel.as_ref().owned_fd());
        #[cfg(target_os = "linux")]
        let socket = std::fs::read_link(&path).unwrap();
        let mut trace = TRACE;
        for _ in 0..PAIRS {
            let response =
                channel::channel_call(&mut channel, frame(&mut trace), MAX_REPLY).unwrap();
            assert_eq!(response, &frame(&mut trace)[PREFIX..]);
        }
        channel::channel_close(&mut channel);
        #[cfg(target_os = "linux")]
        assert_ne!(std::fs::read_link(&path).ok(), Some(socket));
        channel::channel_close(&mut channel);
        worker.join().unwrap();
    }
}

fn local_endpoint(endpoints: &mut channel::Endpoints) -> TcpListener {
    let ip = std::net::Ipv4Addr::LOCALHOST;
    let listener = TcpListener::bind((ip, 0)).unwrap();
    endpoints
        .add(&ip.octets(), listener.local_addr().unwrap().port(), 0)
        .unwrap();
    listener
}

fn connect(
    endpoints: &channel::Endpoints,
    der: &[u8],
    public: &[u8],
) -> Result<channel::Channel, ChannelError> {
    channel::channel_connect(
        endpoints,
        TIMEOUT_MS,
        HOST.as_bytes(),
        der,
        public,
        REPLAY_CLIENT,
        None,
        &[],
        &[],
        0,
        MAX_REPLY,
    )
}

#[test]
fn coordinator_retry_obeys_budget_and_publishes_only_success() {
    const OFFSET_FETCH: i16 = 9;
    const OFFSET_VERSION: i16 = 7;
    const UNSTABLE: i16 = 88;
    const PARTITION: i32 = 3;
    const OFFSET: i64 = 91;
    const METADATA: &[u8] = b"stable";
    const FIND_COORDINATOR: i16 = 10;
    const VERSION: i16 = 2;
    const LOADING: i16 = 14;
    const GROUP: u8 = 0;
    const TRANSACTION: u8 = 1;
    const PREVIOUS_NODE: i64 = 4;
    const TX_TIMEOUT_MS: i64 = 30_000;
    const NODE: i32 = 7;
    const KEY: &[u8] = b"events";
    let mut endpoints = channel::endpoints_new();
    let listener = local_endpoint(&mut endpoints);
    let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
    let worker = std::thread::spawn(move || {
        let (server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(TIMEOUT)).unwrap();
        let mut io = rustls::StreamOwned::new(peer.server, server);
        let mut trace = TRACE;
        let discovery = frame(&mut trace);
        let mut actual = vec![0; discovery.len()];
        io.read_exact(&mut actual).unwrap();
        assert_eq!(actual, discovery);
        io.write_all(frame(&mut trace)).unwrap();
        io.flush().unwrap();
        for (id, code, kind) in [
            (2_i32, LOADING, GROUP),
            (3, LOADING, GROUP),
            (4, 0, GROUP),
            (5, 0, TRANSACTION),
        ] {
            let mut expected = FIND_COORDINATOR.to_be_bytes().to_vec();
            expected.extend(VERSION.to_be_bytes());
            expected.extend(id.to_be_bytes());
            for field in [REPLAY_CLIENT, KEY] {
                expected.extend((field.len() as i16).to_be_bytes());
                expected.extend(field);
            }
            expected.push(kind);
            let mut len = [0; PREFIX];
            io.read_exact(&mut len).unwrap();
            assert_eq!(i32::from_be_bytes(len), expected.len() as i32);
            actual.resize(expected.len(), 0);
            io.read_exact(&mut actual).unwrap();
            assert_eq!(actual, expected);
            let mut reply = id.to_be_bytes().to_vec();
            reply.extend(0_i32.to_be_bytes()); // throttle
            reply.extend(code.to_be_bytes());
            reply.extend((-1_i16).to_be_bytes()); // null message
            reply.extend(NODE.to_be_bytes());
            reply.extend((HOST.len() as i16).to_be_bytes());
            reply.extend(HOST.as_bytes());
            reply.extend(9092_i32.to_be_bytes());
            io.write_all(&(reply.len() as i32).to_be_bytes()).unwrap();
            io.write_all(&reply).unwrap();
            io.flush().unwrap();
        }
        for (id, code) in [(6_i32, UNSTABLE), (7, UNSTABLE), (8, 0)] {
            let mut len = [0; PREFIX];
            io.read_exact(&mut len).unwrap();
            actual.resize(u32::from_be_bytes(len) as usize, 0);
            io.read_exact(&mut actual).unwrap();
            let mut expected = OFFSET_FETCH.to_be_bytes().to_vec();
            expected.extend(OFFSET_VERSION.to_be_bytes());
            expected.extend(id.to_be_bytes());
            expected.extend((REPLAY_CLIENT.len() as i16).to_be_bytes());
            expected.extend(REPLAY_CLIENT);
            expected.push(0); // header tags
            expected.push((KEY.len() + 1) as u8);
            expected.extend(KEY);
            expected.push(2); // compact array of one topic
            expected.push((KEY.len() + 1) as u8);
            expected.extend(KEY);
            expected.push(2); // one partition
            expected.extend(PARTITION.to_be_bytes());
            expected.extend([0, 1, 0]); // tags, require stable offsets, tags
            assert_eq!(actual, expected);

            let mut reply = id.to_be_bytes().to_vec();
            reply.push(0);
            reply.extend(0_i32.to_be_bytes());
            reply.push(2);
            reply.push((KEY.len() + 1) as u8);
            reply.extend(KEY);
            reply.push(2);
            reply.extend(PARTITION.to_be_bytes());
            reply.extend(OFFSET.to_be_bytes());
            reply.extend((-1_i32).to_be_bytes());
            reply.push((METADATA.len() + 1) as u8);
            reply.extend(METADATA);
            reply.extend(code.to_be_bytes());
            reply.extend([0, 0]); // partition and topic tags
            reply.extend(0_i16.to_be_bytes());
            reply.push(0);
            io.write_all(&(reply.len() as i32).to_be_bytes()).unwrap();
            io.write_all(&reply).unwrap();
            io.flush().unwrap();
        }
    });
    let mut session = connect(&endpoints, &peer.der, &peer.public).unwrap();
    let mut routes = channel::routes_new();
    let group = i64::from(GROUP);
    assert!(matches!(
        channel::channel_coordinator(&mut session, &mut routes, REPLAY_CLIENT, KEY, group, MAX_REPLY, 0),
        Err(ChannelError::ChannelWire {
            error: channel::vesper__flux_2wire__KwErr::BrokerCode { code, .. }
        }) if code == i64::from(LOADING)
    ));
    assert!(channel::routes_candidates(&routes).is_empty());
    let found = channel::channel_coordinator(
        &mut session,
        &mut routes,
        REPLAY_CLIENT,
        KEY,
        group,
        MAX_REPLY,
        TIMEOUT_MS as u64,
    )
    .unwrap();
    assert_eq!(found, i64::from(NODE));
    assert_eq!(channel::routes_candidates(&routes), [found]);
    // A spent budget must send nothing. A changed coordinator must stop
    // after discovery, before InitProducerId reaches the previous node.
    assert!(matches!(
        session.init_transaction(
            &mut routes,
            KEY,
            TX_TIMEOUT_MS,
            PREVIOUS_NODE,
            REPLAY_CLIENT,
            MAX_REPLY,
            0
        ),
        Err(ChannelError::ChannelTransport {
            error: channel::vesper__flux_2pulse__SocketError::SocketTimeout
        })
    ));
    assert!(matches!(
        session.init_transaction(
            &mut routes,
            KEY,
            TX_TIMEOUT_MS,
            PREVIOUS_NODE,
            REPLAY_CLIENT,
            MAX_REPLY,
            TIMEOUT_MS as u64
        ),
        Err(ChannelError::DiscoveryRequired)
    ));
    let mut response = vec![1, 2, 3];
    assert!(matches!(
        session.offset_fetch(&mut routes, REPLAY_CLIENT, KEY, KEY, &[PARTITION.into()], MAX_REPLY, 0, &mut response),
        Err(ChannelError::ChannelWire {
            error: channel::vesper__flux_2wire__KwErr::BrokerCode { code, .. }
        }) if code == i64::from(UNSTABLE)
    ));
    assert!(response.is_empty());
    let offsets = session
        .offset_fetch(
            &mut routes,
            REPLAY_CLIENT,
            KEY,
            KEY,
            &[PARTITION.into()],
            MAX_REPLY,
            TIMEOUT_MS as u64,
            &mut response,
        )
        .unwrap();
    let [partition, offset, start, len] = offsets.as_slice() else {
        panic!("expected one offset")
    };
    assert_eq!((*partition, *offset), (PARTITION.into(), OFFSET));
    assert_eq!(
        &response[*start as usize..(*start + *len) as usize],
        METADATA
    );
    session.close();
    worker.join().unwrap();
}

#[test]
fn session_negotiates_before_replaying_requests_without_sasl() {
    let mut endpoints = channel::endpoints_new();
    let listener = local_endpoint(&mut endpoints);
    let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
    let worker = std::thread::spawn(move || {
        let (server, _) = listener.accept().unwrap();
        server.set_read_timeout(Some(TIMEOUT)).unwrap();
        broker(rustls::StreamOwned::new(peer.server, server));
    });
    let mut session = connect(&endpoints, &peer.der, &peer.public).unwrap();
    replay_session(&mut session);
    worker.join().unwrap();
}

#[test]
fn trusted_session_negotiates_and_replays_kafka() {
    let mut endpoints = channel::endpoints_new();
    let listener = local_endpoint(&mut endpoints);
    let (server, anchor) = peer::chain(&PKCS_ECDSA_P256_SHA256);
    let worker = std::thread::spawn(move || {
        let (tcp, _) = listener.accept().unwrap();
        tcp.set_read_timeout(Some(TIMEOUT)).unwrap();
        broker(rustls::StreamOwned::new(server, tcp));
    });
    let mut trust = channel::trust_store_new(false);
    assert!(channel::trust_store_anchor(&mut trust, anchor.der()));
    let mut session = channel::channel_connect_trusted(
        &endpoints,
        TIMEOUT_MS,
        HOST.as_bytes(),
        &mut trust,
        peer::VALID_TIME,
        REPLAY_CLIENT,
        None,
        &[],
        &[],
        0,
        MAX_REPLY,
    )
    .unwrap();
    replay_session(&mut session);
    worker.join().unwrap();
}

fn replay_session(session: &mut channel::Channel) {
    let mut trace = TRACE;
    // Discovery has already exchanged the first pair.
    frame(&mut trace);
    frame(&mut trace);
    for _ in 1..PAIRS {
        let response = session.request(frame(&mut trace), MAX_REPLY).unwrap();
        let header = PREFIX + size_of::<i32>();
        assert_eq!(response, &frame(&mut trace)[header..]);
    }
    assert!(trace.is_empty());
    session.close();
}

#[test]
fn failed_session_setup_closes_tcp_without_trying_the_next_peer() {
    let empty = channel::endpoints_new();
    assert!(matches!(
        connect(&empty, &[], &[]),
        Err(ChannelError::InvalidEndpoint)
    ));
    for bad_pin in [false, true] {
        let mut endpoints = channel::endpoints_new();
        let listener = local_endpoint(&mut endpoints);
        let fallback = local_endpoint(&mut endpoints);
        fallback.set_nonblocking(true).unwrap();
        let peer = peer(&PKCS_ECDSA_P256_SHA256, &[]);
        let worker = std::thread::spawn(move || {
            let (server, _) = listener.accept().unwrap();
            server.set_read_timeout(Some(TIMEOUT)).unwrap();
            let mut io = rustls::StreamOwned::new(peer.server, server);
            if !bad_pin {
                let mut trace = TRACE;
                let expected = frame(&mut trace);
                let mut request = vec![0; expected.len()];
                io.read_exact(&mut request).unwrap();
                assert_eq!(request, expected);
                // Correlation ID only, missing the ApiVersions payload.
                io.write_all(&[0, 0, 0, 4, 0, 0, 0, 1]).unwrap();
                io.flush().unwrap();
            }
            match io.read(&mut [0]) {
                Ok(0) => (),
                Err(error)
                    if matches!(
                        error.kind(),
                        std::io::ErrorKind::UnexpectedEof
                            | std::io::ErrorKind::ConnectionReset
                            | std::io::ErrorKind::BrokenPipe
                    ) => {}
                other => panic!("expected peer shutdown, got {other:?}"),
            }
        });
        let pin: &[u8] = if bad_pin { b"wrong" } else { &peer.der };
        let error = connect(&endpoints, pin, &peer.public).err().unwrap();
        if bad_pin {
            assert_eq!(
                error,
                ChannelError::ChannelTls {
                    error: ChannelTlsError::CertificateMismatch
                }
            );
        } else {
            assert!(matches!(error, ChannelError::ChannelWire { .. }));
        }
        worker.join().unwrap();
        assert_eq!(
            fallback.accept().unwrap_err().kind(),
            std::io::ErrorKind::WouldBlock
        );
    }
}

#[test]
fn dial_rejects_invalid_endpoints_and_reports_connect_errors() {
    let ip = std::net::Ipv4Addr::LOCALHOST.octets();
    let dial = |addr: &[u8], scope, timeout| {
        channel::channel_dial(addr, 0, scope, timeout, HOST.as_bytes(), &[], &[]).err()
    };
    for (addr, scope, timeout) in [
        (&ip[..3], 0, TIMEOUT_MS),
        (&ip[..], 1, TIMEOUT_MS),
        (&ip[..], 0, -1),
    ] {
        assert_eq!(
            dial(addr, scope, timeout),
            Some(ChannelError::InvalidEndpoint)
        );
    }
    let Some(ChannelError::ChannelTransport {
        error: ChannelSocketError::SocketIo { errno },
    }) = dial(&ip, 0, TIMEOUT_MS)
    else {
        panic!("expected TCP refusal before TLS");
    };
    assert_eq!(
        std::io::Error::from_raw_os_error(errno as i32).kind(),
        std::io::ErrorKind::ConnectionRefused
    );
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
            raw(&stream),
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
        channel::channel_open(raw(&stream), 0, HOST.as_bytes(), &peer.der, &peer.public),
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
            raw(&stream),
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
    let mut socket = pulse::socket_attach(raw(&stream), 0).unwrap();
    assert_eq!(
        pulse::socket_read(&mut socket, FRAGMENT),
        Err(SocketError::SocketTimeout)
    );
    drop(server);
    let mut socket = pulse::socket_attach(raw(&stream), TIMEOUT_MS).unwrap();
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
        let mut socket = pulse::socket_attach(raw(&stream), TIMEOUT_MS).unwrap();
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
