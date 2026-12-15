//! Exchange in-memory datagrams with a real Quinn endpoint. The test
//! delivers packets and drives the client's transitions between spaces.
use std::{
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use bytes::BytesMut;
use port::{
    vesper__warp_2tls__path__StreamPath as StreamPath,
    vesper__warp_2tls__receive__Receiver as Receiver,
    vesper__warp_2tls__space__ReceiveSpace as ReceiveSpace,
    vesper__warp_2tls__update__OneRtt as DataKeys,
};
use quinn_proto::{
    Connection, ConnectionHandle, DatagramEvent, Dir, Endpoint, ServerConfig, Side as QuinnSide,
    StreamId, crypto::rustls::QuicServerConfig,
};
use vesper_warp_tls::{Side, Space};

use super::{MAX_PN_BYTES, MIN_INITIAL, PacketType, PlainPacket};
use crate::{SERVER_PUBLIC, common::*, port};

const INITIAL_RTT_NS: u64 = 333_000_000;
const HISTORY: u64 = 32;
const STREAM_ID: u64 = 0;
const STREAM_LIMIT: u64 = 65536;
const MAX_RANGES: u64 = 32;
const ACK_DELAY_NS: u64 = 25_000_000;
const ACK_DELAY_EXPONENT: u8 = 3;
const ACK_FRAME_TYPE: u8 = 0x02;
const RETIRE_NS: u64 = 1_000_000_000;
const CLIENT_ADDR: &str = "127.0.0.1:44330";

struct Server {
    endpoint: Endpoint,
    handle: ConnectionHandle,
    conn: Connection,
    client: SocketAddr,
    now: Instant,
}

impl Server {
    fn accept(initial: &[u8]) -> Self {
        let now = Instant::now();
        let client = CLIENT_ADDR.parse().unwrap();
        let config = QuicServerConfig::try_from(server_setup().config().clone()).unwrap();
        let server = ServerConfig::with_crypto(Arc::new(config));
        let mut endpoint = Endpoint::new(Arc::default(), Some(Arc::new(server)), false, None);
        let mut buf = vec![];
        let event = endpoint.handle(now, client, None, None, initial.into(), &mut buf);
        let Some(DatagramEvent::NewConnection(incoming)) = event else {
            panic!("Quinn did not accept the client's protected Initial");
        };
        let (handle, conn) = endpoint.accept(incoming, now, &mut buf, None).unwrap();
        Self {
            endpoint,
            handle,
            conn,
            client,
            now,
        }
    }

    fn deliver(&mut self, packet: &[u8]) {
        let event = self.endpoint.handle(
            self.now,
            self.client,
            None,
            None,
            packet.into(),
            &mut vec![],
        );
        let Some(DatagramEvent::ConnectionEvent(handle, event)) = event else {
            panic!("packet did not reach the connection");
        };
        assert_eq!(handle, self.handle);
        self.conn.handle_event(event);
        assert!(!self.conn.is_closed());
    }

    fn drain(&mut self, packets: &mut Vec<Packet>) {
        while let Some(event) = self.conn.poll_endpoint_events() {
            if let Some(response) = self.endpoint.handle_event(self.handle, event) {
                self.conn.handle_event(response);
            }
        }
        let mut buf = vec![];
        while let Some(tx) = self.conn.poll_transmit(self.now, 1, &mut buf) {
            assert_eq!(tx.destination, self.client);
            let mut datagram = BytesMut::from(&buf[..tx.size]);
            while !datagram.is_empty() {
                let header = port::boundary(&datagram, CLIENT_SCID).unwrap();
                let wire = datagram.split_to(header.packet_len as usize);
                let start = header.scid_start as usize;
                let scid = wire[start..start + header.scid_len as usize].to_vec();
                packets.push(Packet {
                    space: header.space.get(),
                    scid,
                    wire,
                });
            }
            buf.clear();
        }
    }
}

struct Packet {
    space: PacketType,
    scid: Vec<u8>,
    wire: BytesMut,
}

struct Input {
    space: PacketType,
    numbers: ReceiveSpace,
    frames: Receiver,
    now: u64,
}

impl Input {
    fn new(space: PacketType) -> Self {
        Self {
            space,
            numbers: port::receive_space_new(space, ACK_DELAY_NS).unwrap(),
            frames: port::receiver_new(space, true, STREAM_ID, STREAM_LIMIT, MAX_RANGES).unwrap(),
            now: 0,
        }
    }

    fn receive(
        &mut self,
        packets: &mut [Packet],
        mut open: impl FnMut(
            &mut ReceiveSpace,
            &mut [u8],
            u64,
        ) -> port::repr::vesper__warp_2crypto__Opened,
    ) {
        for packet in packets.iter_mut().filter(|p| p.space == self.space) {
            self.now += 1;
            let opened = open(&mut self.numbers, &mut packet.wire, self.now);
            let end = (opened.header_len + opened.payload_len) as usize;
            port::receiver_packet(
                &mut self.frames,
                &packet.wire[opened.header_len as usize..end],
            )
            .unwrap();
        }
    }

    fn flight(space: PacketType, packets: &mut [Packet], secret: &[u8]) -> Vec<u8> {
        let mut input = Self::new(space);
        input.receive(packets, |rx, wire, now| {
            port::receive_long(rx, secret, wire, CLIENT_SCID, now).unwrap()
        });
        let rx = input.frames.as_ref();
        assert_eq!(rx.fragments().buffered(), 0);
        rx.crypto().to_vec()
    }

    fn data(
        &mut self,
        packets: &mut [Packet],
        keys: &mut DataKeys,
        sender: Option<&mut StreamPath>,
    ) {
        if let Some(path) = sender {
            for packet in packets.iter_mut().filter(|p| p.space == self.space) {
                self.now += 1;
                port::stream_path_receive(
                    path,
                    keys,
                    &mut self.numbers,
                    &mut self.frames,
                    &mut packet.wire,
                    CLIENT_SCID,
                    self.now,
                )
                .unwrap();
            }
        } else {
            self.receive(packets, |rx, wire, now| {
                port::receive_data(rx, keys, wire, CLIENT_SCID, now).unwrap()
            });
        }
    }
}

fn request_packet(path: &mut StreamPath, dcid: &[u8], keys: &mut DataKeys, now: u64) -> Vec<u8> {
    const FRAGMENT_BYTES: u64 = 3;
    let mut wire = vec![0; MIN_INITIAL];
    let len = port::stream_path_send(
        path,
        keys,
        dcid,
        MAX_PN_BYTES as u64,
        FRAGMENT_BYTES,
        now,
        &mut wire,
    )
    .unwrap();
    assert!(len > 0);
    wire.truncate(len as usize);
    wire
}

fn client_packet(space: Space, dcid: &[u8], secret: &[u8], data: &[u8]) -> Vec<u8> {
    PlainPacket::new(space, dcid, CLIENT_SCID, data, 0, MAX_PN_BYTES).seal(secret)
}

#[test]
fn authenticated_packet_numbers_cross_a_truncation_boundary() {
    use port::{
        vesper__warp__AckErr as AckError, vesper__warp_2tls__space__SpaceError as SpaceError,
    };

    let secret = port::initial_keys(ODCID)
        .unwrap()
        .as_ref()
        .server()
        .to_vec();
    let mut rx = port::receive_space_new(PacketType::Initial, ACK_DELAY_NS).unwrap();
    // Establish a full number, then receive one-octet numbers spanning
    // the wrap. The old packet arrives after two in the new window.
    for (tick, (pn, width)) in [(254, 2), (256, 1), (257, 1), (255, 1)]
        .into_iter()
        .enumerate()
    {
        let now = tick as u64;
        let plain = PlainPacket::new(
            Space::Initial,
            CLIENT_SCID,
            SERVER_SCID,
            b"hello",
            pn,
            width,
        );
        let wire = plain.seal(&secret);
        let mut damaged = wire.clone();
        *damaged.last_mut().unwrap() ^= 1;
        let before = rx.as_ref().state();
        assert!(port::receive_long(&mut rx, &secret, &mut damaged, CLIENT_SCID, now).is_err());
        assert_eq!(rx.as_ref().state(), before);
        let opened =
            port::receive_long(&mut rx, &secret, &mut wire.clone(), CLIENT_SCID, now).unwrap();
        assert_eq!(opened.packet_number, pn);
        let mut replay = wire.clone();
        assert!(matches!(
            port::receive_long(&mut rx, &secret, &mut replay, CLIENT_SCID, now),
            Err(port::ReceiveLongError::vesper__warp_2tls__space__SpaceError(
                SpaceError::Tracking { error: AckError::Duplicate { pn: seen } }
            )) if seen == pn
        ));
        assert_eq!(replay, wire);
    }
    assert_eq!(rx.as_ref().state().largest, 257);
    let mut buf = [0; 16];
    assert!(port::ack_frame(&rx, ACK_DELAY_NS, ACK_DELAY_EXPONENT, false, &mut buf[..1]).is_err());
    let len = port::ack_frame(&rx, ACK_DELAY_NS, ACK_DELAY_EXPONENT, false, &mut buf).unwrap();
    // Largest 257, zero Initial ACK delay, one contiguous range 254..=257.
    assert_eq!(&buf[..len as usize], &[ACK_FRAME_TYPE, 0x41, 1, 0, 0, 3]);
    port::ack_sent(&mut rx);
    assert_eq!(
        port::ack_frame(&rx, ACK_DELAY_NS, ACK_DELAY_EXPONENT, false, &mut buf).unwrap(),
        0
    );
    port::ack_delivered(&mut rx, 257);
    assert_eq!(rx.as_ref().state().len, 0);
}

#[test]
fn probe_timeout_preserves_original_flight_until_acknowledged() {
    const PROBE_COUNT: u8 = 2;
    const SHORT_FLAGS: usize = 1;
    let (mut tls, mut peer, flight) = crate::exchange();
    let finished = tls
        .server_flight(
            &flight,
            SERVER_CERT,
            SERVER_PUBLIC,
            SERVER_SCID,
            ODCID,
            false,
            &[],
        )
        .unwrap();
    peer.receive(vec![(Space::Handshake, 0, finished)]).unwrap();
    tls.confirm().unwrap();
    // The rustls fixture grants only unidirectional streams. A local
    // buffer budget must never grant bidirectional transport credit.
    assert!(matches!(
        tls.first_stream(STREAM_LIMIT, MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY),
        Err(port::QuicTlsFirstStreamError::HandshakeError(
            port::HandshakeError::NoBidirectionalCredit
        ))
    ));
    let secret = tls.as_ref().traffic().client().to_vec();
    let mut keys = tls.one_rtt(1, RETIRE_NS).unwrap();
    // A single data slot plus the two reserved probe slots.
    let mut path = port::stream_path_new(
        STREAM_ID,
        STREAM_LIMIT,
        STREAM_LIMIT,
        STREAM_LIMIT,
        MIN_INITIAL as u64,
        ACK_DELAY_NS,
        ACK_DELAY_EXPONENT,
        INITIAL_RTT_NS,
        1 + u64::from(PROBE_COUNT),
    )
    .unwrap();
    let request = b"pto";
    assert_eq!(
        port::stream_path_offer(&mut path, request, true),
        request.len() as u64
    );
    let original = request_packet(&mut path, SERVER_SCID, &mut keys, 0);
    let timer = path.as_ref().recovery().state();
    assert!(timer.has_timer && timer.timer_pto);
    let deadline = timer.timer_deadline_ns;
    let early = port::stream_path_timeout(&mut path, &mut keys, deadline - 1).unwrap();
    assert_eq!(early.packets.get(), 0);
    let due = port::stream_path_timeout(&mut path, &mut keys, deadline).unwrap();
    assert_eq!(due.packets.get(), PROBE_COUNT);
    assert_eq!(due.lost.get(), 0);
    assert_eq!(
        path.as_ref().recovery().state().bytes_in_flight,
        original.len() as u64
    );
    let mut opener = port::packet_opener();
    for pn in 1..=u64::from(PROBE_COUNT) {
        let mut wire = vec![0; MIN_INITIAL];
        let n = port::stream_path_probe(
            &mut path,
            &mut keys,
            SERVER_SCID,
            MAX_PN_BYTES as u64,
            deadline,
            &mut wire,
        )
        .unwrap();
        wire.truncate(n as usize);
        let opened = port::open_packet(
            &mut opener,
            &secret,
            pn,
            &mut wire,
            (SHORT_FLAGS + SERVER_SCID.len()) as u64,
        )
        .unwrap();
        assert_eq!(opened.payload_len, 1);
        assert_eq!(wire[opened.header_len as usize], super::PING);
    }
    assert_eq!(
        port::stream_path_probe(
            &mut path,
            &mut keys,
            SERVER_SCID,
            MAX_PN_BYTES as u64,
            deadline,
            &mut [0; MIN_INITIAL]
        )
        .unwrap(),
        0
    );
    // With no return traffic the next PTO fires when the bounded sent
    // history is full. Report exhaustion without consuming a number.
    let retry_at = path.as_ref().recovery().state().timer_deadline_ns;
    assert!(retry_at > deadline);
    let retry = port::stream_path_timeout(&mut path, &mut keys, retry_at).unwrap();
    assert_eq!(retry.packets.get(), PROBE_COUNT);
    let next = path.as_ref().next_pn();
    assert!(matches!(
        port::stream_path_probe(
            &mut path,
            &mut keys,
            SERVER_SCID,
            MAX_PN_BYTES as u64,
            retry_at,
            &mut [0; MIN_INITIAL]
        ),
        Err(
            port::StreamPathProbeError::vesper__warp_2tls__recovery__RecoveryError(
                port::vesper__warp_2tls__recovery__RecoveryError::RecoveryKernel {
                    error: port::vesper__warp__RecErr::TooManyTracked
                }
            )
        )
    ));
    assert_eq!(path.as_ref().next_pn(), next);
    // A delayed ACK can still release the tracked packets.
    let ack = [ACK_FRAME_TYPE, PROBE_COUNT, 0, 0, PROBE_COUNT];
    assert_eq!(
        port::stream_path_feedback(&mut path, &mut keys, &ack, retry_at + 1).unwrap(),
        1 + u64::from(PROBE_COUNT)
    );
    assert!(port::stream_path_finished(&path));
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    port::close_data_keys(&mut keys);
    tls.close();
}

#[test]
fn quinn_endpoint_confirms_and_exchanges_bidirectional_stream() {
    let mut hello = vec![];
    let params = client_params().encode(Side::Client).unwrap();
    let mut tls = port::QuicTls::client(SERVER_NAME.as_bytes(), ALPN, &params, &mut hello).unwrap();
    let initial = port::initial_keys(ODCID).unwrap();
    let mut server = Server::accept(&client_packet(
        Space::Initial,
        ODCID,
        &initial.as_ref().client().to_vec(),
        &hello,
    ));
    let mut packets = vec![];
    server.drain(&mut packets);
    let scid = packets
        .iter()
        .find(|p| p.space == PacketType::Initial)
        .unwrap()
        .scid
        .clone();
    let hello = Input::flight(
        PacketType::Initial,
        &mut packets,
        &initial.as_ref().server().to_vec(),
    );
    tls.server_hello(&hello).unwrap();
    let flight = Input::flight(
        PacketType::Handshake,
        &mut packets,
        &tls.as_ref().hs().server().to_vec(),
    );
    let reply = tls
        .server_flight(
            &flight,
            SERVER_CERT,
            SERVER_PUBLIC,
            &scid,
            ODCID,
            false,
            &[],
        )
        .unwrap();
    server.deliver(&client_packet(
        Space::Handshake,
        &scid,
        &tls.as_ref().hs().client().to_vec(),
        &reply,
    ));
    assert!(!server.conn.is_handshaking());
    server.drain(&mut packets);
    let mut keys = tls.one_rtt(1, RETIRE_NS).unwrap();
    let mut inbound = Input::new(PacketType::OneRtt);
    inbound.data(&mut packets, &mut keys, None);
    assert!(inbound.frames.as_ref().confirmed());
    assert!(matches!(
        tls.first_stream(STREAM_LIMIT, MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY),
        Err(port::QuicTlsFirstStreamError::HandshakeError(
            port::HandshakeError::WrongPhase
        ))
    ));
    tls.confirm().unwrap();
    assert_eq!(tls.as_ref().phase(), port::Phase::Confirmed);

    // Drop packet zero. The ACK for packets one through three must
    // drive loss detection and a retransmission with a fresh number.
    let request = b"Warp to peer";
    let mut path = tls
        .first_stream(STREAM_LIMIT, MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY)
        .unwrap();
    assert!(
        tls.first_stream(STREAM_LIMIT, MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY)
            .is_err()
    );
    let initial_window = path.as_ref().recovery().cc().window;
    assert_eq!(
        port::stream_path_offer(&mut path, request, true),
        request.len() as u64
    );
    let dropped = request_packet(&mut path, &scid, &mut keys, inbound.now);
    let first = request_packet(&mut path, &scid, &mut keys, inbound.now);
    let second = request_packet(&mut path, &scid, &mut keys, inbound.now);
    let last = request_packet(&mut path, &scid, &mut keys, inbound.now);
    server.deliver(&last);
    server.deliver(&last);
    server.deliver(&second);
    server.deliver(&first);
    packets.clear();
    server.drain(&mut packets);
    inbound.data(&mut packets, &mut keys, Some(&mut path));
    assert!(path.as_ref().recovery().cc().window < initial_window);
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    assert!(!port::stream_path_finished(&path));
    let retry = request_packet(&mut path, &scid, &mut keys, inbound.now);
    assert_ne!(dropped, retry);
    server.deliver(&retry);
    let id = server.conn.streams().accept(Dir::Bi).unwrap();
    assert_eq!(id, StreamId::new(QuinnSide::Client, Dir::Bi, 0));
    let mut stream = server.conn.recv_stream(id);
    let mut chunks = stream.read(true).unwrap();
    let mut received = vec![];
    while let Some(chunk) = chunks.next(STREAM_LIMIT as usize).unwrap() {
        received.extend_from_slice(&chunk.bytes);
    }
    assert_eq!(received, request);
    let _ = chunks.finalize();
    let response = b"Quinn to warp".repeat(256);
    let mut stream = server.conn.send_stream(id);
    assert_eq!(stream.write(&response).unwrap(), response.len());
    stream.finish().unwrap();
    packets.clear();
    server.drain(&mut packets);
    assert!(packets.len() > 1);
    packets.reverse();
    let (last, rest) = packets.split_at_mut(1);
    let mut replay = last[0].wire.clone();
    inbound.data(last, &mut keys, Some(&mut path));
    assert!(!inbound.frames.as_ref().finished());
    assert!(inbound.frames.as_ref().response().to_vec().is_empty());
    assert!(
        port::receive_data(
            &mut inbound.numbers,
            &mut keys,
            &mut replay,
            CLIENT_SCID,
            inbound.now
        )
        .is_err()
    );
    inbound.data(rest, &mut keys, Some(&mut path));
    assert!(inbound.frames.as_ref().finished());
    assert_eq!(inbound.frames.as_ref().response().to_vec(), response);
    let mut wire = vec![0; MIN_INITIAL];
    let len = port::stream_path_ack(
        &mut path,
        &mut keys,
        &mut inbound.numbers,
        &scid,
        MAX_PN_BYTES as u64,
        ACK_DELAY_EXPONENT,
        inbound.now,
        &mut wire,
    )
    .unwrap();
    assert!(len > 0);
    server.deliver(&wire[..len as usize]);
    assert!(!inbound.numbers.as_ref().state().has_deadline);
    // A solitary retransmission can be acknowledged on Quinn's delayed
    // ACK timer. Advance the simulated clocks, without sleeping.
    if !port::stream_path_finished(&path) {
        server.now += Duration::from_nanos(ACK_DELAY_NS);
        server.conn.handle_timeout(server.now);
        packets.clear();
        server.drain(&mut packets);
        inbound.now += ACK_DELAY_NS;
        inbound.data(&mut packets, &mut keys, Some(&mut path));
    }
    assert!(port::stream_path_finished(&path));
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    port::close_data_keys(&mut keys);
    tls.close();
}
