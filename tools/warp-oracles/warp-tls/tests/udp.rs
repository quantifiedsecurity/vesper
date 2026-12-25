//! Linux loopback. The candidate binds IPv4 and IPv6 listeners. The Quinn
//! tests lend a connected client socket for every Vesper UDP read and write.
use super::*;
use crate::warp_udp::{
    DatagramError, udp_bind, udp_close, udp_descriptor, udp_ip, udp_local, udp_peer, udp_receive,
    udp_receive_from, udp_same_peer, udp_send, udp_send_to, xdp_receive, xdp_slot, xdp_transmit,
};
use port::vesper__warp_2crypto__Cipher as Cipher;
use port::vesper__warp_2tls__crypto_1path__CryptoPath as CryptoPath;
use port::vesper__warp_2tls__mux__Mux as Mux;
use port::vesper__warp_2tls__route__Route as Route;
use std::{net::UdpSocket, os::fd::AsRawFd};

const TIMEOUT: Duration = Duration::from_secs(5);
const LOOPBACK: &str = "127.0.0.1:0";
const MAX_UDP: usize = 65535;
const PROBE_COUNT: u8 = 2;
const ORIGINAL: u64 = 1;
const REBOUND: u64 = 2;
const FIRST_CID: u64 = 0;
const RESET_TOKEN_LEN: usize = 16;
const CHUNK: usize = 4096;
const HEADROOM: usize = 256;
const DESC_BYTES: usize = 16;
const RING_ENTRIES: u32 = 8;
const CLIENT_V4: &[u8] = b"CLIENT\x11\x51\x7f\x00\x00\x01";
const SERVER_V4: &[u8] = b"SERVER\x01\xbb\x7f\x00\x00\x01";
const CLIENT_V6: &[u8] = b"CLIENT\x11\x51\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01";
const SERVER_V6: &[u8] = b"SERVER\x01\xbb\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01";

fn xdp_roundtrip(local: &[u8], remote: &[u8], data: &[u8], expected: Option<&[u8]>) -> Vec<u8> {
    let mut ring = [0; RING_ENTRIES as usize * DESC_BYTES];
    let mut umem = [0; CHUNK];
    let slot = xdp_slot(RING_ENTRIES, u32::MAX, u32::MAX, true);
    let n = xdp_transmit(
        &mut ring,
        slot,
        &mut umem,
        HEADROOM as u64,
        CHUNK as u64,
        local,
        remote,
        data,
    ) as usize;
    assert!(n > data.len());
    if let Some(frame) = expected {
        assert_eq!(&umem[HEADROOM..HEADROOM + n], frame);
    }
    assert_eq!(xdp_slot(RING_ENTRIES, 0, u32::MAX, false), slot);
    let mut peer = vec![0; local.len()];
    let mut body = vec![0; data.len()];
    assert_eq!(
        xdp_receive(
            &ring,
            slot,
            &umem,
            CHUNK as u64,
            remote,
            &mut peer,
            &mut body
        ),
        body.len() as u64
    );
    assert_eq!(peer, local);
    assert_eq!(body, data);
    umem[HEADROOM + n - 1] ^= 1;
    let mut untouched = vec![0; data.len()];
    assert_eq!(
        xdp_receive(
            &ring,
            slot,
            &umem,
            CHUNK as u64,
            remote,
            &mut peer,
            &mut untouched
        ),
        0
    );
    assert!(untouched.iter().all(|&byte| byte == 0));
    body
}

#[test]
fn xdp_udp_matches_ipv4_and_ipv6_checksum_vectors_and_wraps_queue_counters() {
    let v4 = b"SERVERCLIENT\x08\x00\x45\x00\x00\x21\x00\x00\x40\x00\x40\x11\x3c\xca\x7f\0\0\x01\x7f\0\0\x01\x11\x51\x01\xbb\0\x0d\xaa\xf3hello";
    let v6 = b"SERVERCLIENT\x86\xdd\x60\0\0\0\0\x0d\x11\x40\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\0\0\x01\x11\x51\x01\xbb\0\x0d\xa8\xf4hello";
    xdp_roundtrip(CLIENT_V4, SERVER_V4, b"hello", Some(v4));
    xdp_roundtrip(CLIENT_V6, SERVER_V6, b"hello", Some(v6));
    assert_eq!(xdp_slot(RING_ENTRIES, RING_ENTRIES, 0, true), u64::MAX);
    assert_eq!(xdp_slot(RING_ENTRIES, 0, 0, false), u64::MAX);
}

struct Link {
    client: UdpSocket,
    peer: UdpSocket,
}

impl Link {
    fn new() -> Self {
        let client = UdpSocket::bind(LOOPBACK).unwrap();
        let peer = UdpSocket::bind(LOOPBACK).unwrap();
        client.connect(peer.local_addr().unwrap()).unwrap();
        peer.connect(client.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        peer.set_read_timeout(Some(TIMEOUT)).unwrap();
        Self { client, peer }
    }

    fn to_quinn(&self, bytes: &[u8]) -> Vec<u8> {
        assert_eq!(
            udp_send(self.client.as_raw_fd(), bytes).unwrap() as usize,
            bytes.len()
        );
        let mut result = vec![0; MAX_UDP];
        let n = self.peer.recv(&mut result).unwrap();
        result.truncate(n);
        assert_eq!(result, bytes);
        result
    }

    fn rebind(&self) -> Self {
        let client = UdpSocket::bind(LOOPBACK).unwrap();
        let peer = self.peer.try_clone().unwrap();
        client.connect(peer.local_addr().unwrap()).unwrap();
        peer.connect(client.local_addr().unwrap()).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        Self { client, peer }
    }

    fn to_vesper(&self, bytes: &[u8]) -> BytesMut {
        assert_eq!(self.peer.send(bytes).unwrap(), bytes.len());
        let mut result = BytesMut::zeroed(MAX_UDP);
        let n = udp_receive(self.client.as_raw_fd(), &mut result).unwrap();
        result.truncate(n as usize);
        assert_eq!(&result[..], bytes);
        result
    }

    // Lose a whole flight after it reached the network, before the peer
    // processes it. Only the recovery timer may release a replacement, and
    // its probes carry the whole flight again. A ClientHello with both key
    // shares is a flight of two datagrams; the probes of one timeout cover
    // no more than that.
    fn drop_and_retry(
        &self,
        path: &mut CryptoPath,
        space: PacketType,
        dcid: &[u8],
        secret: &[u8],
        now: &mut u64,
    ) -> Vec<Vec<u8>> {
        let send = |path: &mut CryptoPath, time| {
            let mut wire = vec![0; MIN_INITIAL];
            let n = port::crypto_path_send(
                path,
                space,
                secret,
                dcid,
                CLIENT_SCID,
                &[],
                time,
                &mut wire,
            )
            .unwrap();
            wire.truncate(n as usize);
            wire
        };
        let mut first = vec![];
        loop {
            let datagram = send(path, *now);
            if datagram.is_empty() {
                break;
            }
            first.push(self.to_quinn(&datagram));
        }
        assert!(!first.is_empty() && first.len() <= usize::from(PROBE_COUNT));
        let sent: usize = first.iter().map(Vec::len).sum();
        let state = path.as_ref().recovery().state();
        assert_eq!(state.bytes_in_flight, sent as u64);
        assert!(state.has_timer && state.timer_pto);
        *now = state.timer_deadline_ns;
        assert_eq!(
            port::crypto_path_timeout(path, *now - 1)
                .unwrap()
                .packets
                .get(),
            0
        );
        let timeout = port::crypto_path_timeout(path, *now).unwrap();
        assert_eq!(timeout.packets.get(), PROBE_COUNT);
        assert_eq!(timeout.lost.get(), 0);
        let replacement: Vec<_> = first
            .iter()
            .map(|_| self.to_quinn(&send(path, *now)))
            .collect();
        assert_ne!(first, replacement);
        let resent: usize = replacement.iter().map(Vec::len).sum();
        assert_eq!(
            path.as_ref().recovery().state().bytes_in_flight,
            (sent + resent) as u64
        );
        replacement
    }
}

#[test]
fn unconnected_listener_replies_to_the_sender_on_both_address_families() {
    const IPV6: &str = "[::1]:0";
    const ADDRESS_CAPACITY: usize = 16;
    let peers = [b"client-A", b"client-B"];
    for endpoint in [LOOPBACK, IPV6] {
        let mut target: SocketAddr = endpoint.parse().unwrap();
        let requested = match target.ip() {
            std::net::IpAddr::V4(ip) => udp_peer(&ip.octets(), 0, 0).unwrap(),
            std::net::IpAddr::V6(ip) => udp_peer(&ip.octets(), 0, 0).unwrap(),
        };
        let listener = udp_bind(&requested, true).unwrap();
        let fd = udp_descriptor(&listener);
        let bound = udp_local(fd).unwrap();
        target.set_port(bound.port.get());
        assert!(matches!(
            udp_bind(&bound, true),
            Err(DatagramError::SocketFailure { .. })
        ));
        let sockets = peers.map(|_| {
            let s = UdpSocket::bind(endpoint).unwrap();
            s.set_read_timeout(Some(TIMEOUT)).unwrap();
            s
        });
        let mut table = port::listener_new(
            peers.len() as u64,
            peers.len() as u64,
            peers[0].len() as u64,
        )
        .unwrap();
        let mut owners = vec![];
        let mut wire = [0; MIN_INITIAL];
        // Send independent protected packets to the same listening port
        // before reading either of them. Dispatch uses the destination CID.
        for (s, cid) in sockets.iter().zip(peers) {
            const PING: u8 = 1;
            let owner = port::listener_register(&mut table, cid, &[]).unwrap();
            let (mut client, server, _) = connected_keys();
            let info =
                port::short_packet(cid, &[PING], 0, MAX_PN_BYTES as u64, false, &mut wire).unwrap();
            let n = port::seal_data(&mut client, 0, &mut wire, info.pn_offset, info.payload_len)
                .unwrap();
            s.send_to(&wire[..n as usize], target).unwrap();
            port::close_data_keys(&mut client);
            owners.push((owner, server));
        }
        const ARRIVAL_NS: u64 = 1;
        const REPLY_NS: u64 = ARRIVAL_NS + ACK_DELAY_NS;
        let mut replies = vec![];
        for _ in peers {
            let frame = udp_receive_from(fd, &mut wire).unwrap();
            let bytes = &mut wire[..frame.size as usize];
            let dispatch = port::listener_dispatch(&table, bytes).unwrap();
            assert_eq!(dispatch.action.get(), port::DispatchAction::DeliverPacket);
            let pos = owners
                .iter()
                .position(|(owner, _)| *owner == dispatch.owner)
                .unwrap();
            let (owner, keys) = &mut owners[pos];
            let expected = sockets[pos].local_addr().unwrap();
            let mut ip = [0; ADDRESS_CAPACITY];
            let n = udp_ip(&frame.peer, &mut ip).unwrap() as usize;
            let peer = udp_peer(&ip[..n], expected.port(), 0).unwrap();
            assert!(udp_same_peer(
                &peer,
                &udp_local(sockets[pos].as_raw_fd()).unwrap()
            ));
            assert_eq!(frame.peer, peer);
            let mut numbers = port::receive_space_new(PacketType::OneRtt, ACK_DELAY_NS).unwrap();
            port::receive_data(&mut numbers, keys, bytes, peers[pos], ARRIVAL_NS).unwrap();
            port::listener_arm(&mut table, owner, REPLY_NS, false).unwrap();
            replies.push((*owner, pos, peer));
            port::close_data_keys(keys);
        }
        assert_eq!(port::listener_deadline(&table), REPLY_NS);
        assert!(
            port::listener_poll(&mut table, REPLY_NS - 1)
                .unwrap()
                .get()
                .is_none()
        );
        for (owner, pos, peer) in replies {
            let turn = port::listener_poll(&mut table, REPLY_NS)
                .unwrap()
                .get()
                .unwrap();
            assert_eq!(turn.owner, owner);
            assert!(turn.timeout.get() && !turn.ready.get());
            assert!(port::listener_release(&mut table, &owner));
            assert_eq!(
                udp_send_to(fd, &peer, peers[pos]).unwrap() as usize,
                peers[pos].len()
            );
        }
        for (s, cid) in sockets.iter().zip(peers) {
            let (n, source) = s.recv_from(&mut wire).unwrap();
            assert_eq!(source, target);
            assert_eq!(&wire[..n], cid);
        }
        let data = b"truncated";
        sockets[0].send_to(data, target).unwrap();
        assert_eq!(
            udp_receive_from(fd, &mut wire[..1]),
            Err(DatagramError::TruncatedDatagram {
                size: data.len() as u64
            })
        );
        sockets[1].send_to(&[], target).unwrap();
        let empty = udp_receive_from(fd, &mut wire).unwrap();
        assert_eq!(empty.size, 0);
        assert_eq!(empty.peer, udp_local(sockets[1].as_raw_fd()).unwrap());
        assert_eq!(
            udp_receive_from(fd, &mut wire),
            Err(DatagramError::WouldBlock)
        );
        udp_close(listener);
        let rebound = udp_bind(&bound, false).unwrap();
        udp_close(rebound);
    }
}

#[test]
fn udp_scope_and_address_length_are_checked_before_delivery() {
    const IP: [u8; 16] = [
        0xfe, 0x80, 0, 0, 0, 0, 0, 0, 0x44, 0x33, 0x22, 0x11, 1, 2, 3, 4,
    ];
    let a = udp_peer(&IP, 443, 1).unwrap();
    let b = udp_peer(&IP, 443, 2).unwrap();
    assert!(!udp_same_peer(&a, &b));
    let mut actual = [0; IP.len()];
    assert_eq!(udp_ip(&a, &mut actual).unwrap() as usize, IP.len());
    assert_eq!(actual, IP);
    assert_eq!(udp_ip(&b, &mut actual[..1]), Err(DatagramError::BadAddress));
    assert_eq!(
        udp_peer(&[127, 0, 0, 1], 443, 2),
        Err(DatagramError::BadAddress)
    );
    assert_eq!(udp_peer(&[], 443, 0), Err(DatagramError::BadAddress));
}

#[test]
fn datagram_boundaries_and_truncation() {
    let link = Link::new();
    let fd = link.client.as_raw_fd();
    let bytes = b"datagram";
    link.peer.send(bytes).unwrap();
    link.peer.send(&[]).unwrap();
    assert_eq!(
        udp_receive(fd, &mut [0; 1]),
        Err(DatagramError::TruncatedDatagram {
            size: bytes.len() as u64
        })
    );
    assert_eq!(udp_receive(fd, &mut [0; 1]), Ok(0));
    link.client.set_nonblocking(true).unwrap();
    assert_eq!(udp_receive(fd, &mut [0; 1]), Err(DatagramError::WouldBlock));
}

#[test]
fn quinn_handshake_and_stream_survive_initial_and_finished_loss() {
    roundtrip(false, Cipher::Aes128Gcm, false);
}

#[test]
fn quinn_udp_rebind_switches_cid_and_validates_the_new_path_before_delivery() {
    roundtrip(false, Cipher::Aes128Gcm, true);
}

#[test]
fn quinn_retry_after_initial_loss_rekeys_and_replays_the_original_client_hello() {
    roundtrip(true, Cipher::Aes128Gcm, false);
}

#[test]
fn quinn_accepts_sha384_and_chacha_across_retry_and_key_installation() {
    roundtrip(true, Cipher::Aes256Gcm, false);
    roundtrip(true, Cipher::ChaCha20Poly1305, false);
}

fn retry_with_quinn(
    link: &Link,
    first: &[Vec<u8>],
    path: &mut CryptoPath,
    now_ns: u64,
) -> (Server, Vec<u8>) {
    let client = link.client.local_addr().unwrap();
    let now = Instant::now();
    let config = QuicServerConfig::try_from(server_setup().config().clone()).unwrap();
    let server = ServerConfig::with_crypto(Arc::new(config));
    let mut endpoint = Endpoint::new(Arc::default(), Some(Arc::new(server)), false, None);
    let mut buf = vec![];
    let event = endpoint.handle(now, client, None, None, first[0][..].into(), &mut buf);
    let Some(DatagramEvent::NewConnection(incoming)) = event else {
        panic!("Quinn did not receive the original Initial");
    };
    assert!(!incoming.remote_address_validated());
    buf.clear();
    let tx = endpoint.retry(incoming, &mut buf).unwrap();
    let retry = link.to_vesper(&buf[..tx.size]);
    let mut bad = retry.clone();
    *bad.last_mut().unwrap() ^= 1;
    let pn = path.as_ref().initial().next_pn();
    let outstanding = path.as_ref().recovery().state().bytes_in_flight;
    assert!(port::crypto_path_retry(path, &bad, now_ns).is_err());
    assert_eq!(
        path.as_ref().recovery().state().bytes_in_flight,
        outstanding
    );
    let keys = port::crypto_path_retry(path, &retry, now_ns).unwrap();
    assert!(port::crypto_path_retry(path, &retry, now_ns).is_err());
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    assert_eq!(path.as_ref().initial().next_pn(), pn);
    let scid = path.as_ref().retry_scid().to_vec();
    let token = path.as_ref().retry_token().to_vec();
    let mut second = vec![];
    loop {
        let mut wire = vec![0; MIN_INITIAL];
        let size = port::crypto_path_send(
            path,
            PacketType::Initial,
            &keys.as_ref().client().to_vec(),
            &scid,
            CLIENT_SCID,
            &token,
            now_ns,
            &mut wire,
        )
        .unwrap();
        if size == 0 {
            break;
        }
        assert_eq!(size, MIN_INITIAL as u64);
        second.push(link.to_quinn(&wire));
    }
    assert_eq!(second.len(), first.len());
    assert_eq!(path.as_ref().initial().next_pn(), pn + second.len() as u64);
    buf.clear();
    let event = endpoint.handle(now, client, None, None, second[0][..].into(), &mut buf);
    let Some(DatagramEvent::NewConnection(incoming)) = event else {
        panic!("Quinn rejected the retried Initial");
    };
    assert!(incoming.remote_address_validated());
    let (handle, conn) = endpoint.accept(incoming, now, &mut buf, None).unwrap();
    let mut server = Server {
        endpoint,
        handle,
        conn,
        client,
        now,
    };
    for datagram in &second[1..] {
        server.deliver(datagram);
    }
    (server, keys.as_ref().server().to_vec())
}

fn roundtrip(with_retry: bool, cipher: Cipher, migrate: bool) {
    let link = Link::new();
    let mut now = 1;
    let mut path =
        port::crypto_path_new(MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY, false).unwrap();
    let mut hello = vec![];
    let mut local_params = client_params();
    if migrate {
        local_params.active_connection_id_limit = 8;
    }
    let params = local_params.encode(Side::Client).unwrap();
    let mut prefs = port::Preferences::new();
    assert!(prefs.protocol(b"unused-protocol").unwrap());
    assert!(prefs.protocol(ALPN).unwrap());
    assert!(prefs.cipher(cipher).unwrap());
    if migrate {
        assert!(prefs.cipher(Cipher::Aes256Gcm).unwrap());
        assert!(prefs.cipher(Cipher::ChaCha20Poly1305).unwrap());
    }
    let mut tls =
        port::QuicTls::negotiate_client(&prefs, SERVER_NAME.as_bytes(), &params, &mut hello)
            .unwrap();
    let initial = port::initial_keys(ODCID).unwrap();
    assert_eq!(
        port::crypto_path_offer(&mut path, PacketType::Initial, &hello).unwrap(),
        hello.len() as u64
    );
    let flight = link.drop_and_retry(
        &mut path,
        PacketType::Initial,
        ODCID,
        &initial.as_ref().client().to_vec(),
        &mut now,
    );
    // A listener accepts a new Initial once. Replays observed before
    // confirmation route to that same connection via its original DCID.
    let mut listener = port::listener_new(1, 2, SERVER_SCID.len() as u64).unwrap();
    let incoming = port::listener_dispatch(&listener, &flight[0]).unwrap();
    assert_eq!(incoming.action.get(), port::DispatchAction::AcceptInitial);
    assert_eq!(incoming.dcid.len, ODCID.len() as u64);
    let owner = port::listener_register(&mut listener, SERVER_SCID, ODCID).unwrap();
    for datagram in &flight {
        let again = port::listener_dispatch(&listener, datagram).unwrap();
        assert_eq!(again.action.get(), port::DispatchAction::DeliverPacket);
        assert_eq!(again.owner, owner);
    }
    let (mut server, secret) = if with_retry {
        retry_with_quinn(&link, &flight, &mut path, now)
    } else {
        let mut server = Server::accept_from(&flight[0], link.client.local_addr().unwrap());
        for datagram in &flight[1..] {
            server.deliver(datagram);
        }
        (server, initial.as_ref().server().to_vec())
    };
    let mut packets = vec![];
    server.drain_through(&mut packets, |bytes| link.to_vesper(bytes));
    let scid = packets
        .iter()
        .find(|p| p.space == PacketType::Initial)
        .unwrap()
        .scid
        .clone();
    let mut rx = Input::new(PacketType::Initial);
    for packet in packets
        .iter_mut()
        .filter(|p| p.space == PacketType::Initial)
    {
        now += 1;
        port::crypto_path_receive(
            &mut path,
            &mut rx.numbers,
            &mut rx.frames,
            &secret,
            &mut packet.wire,
            CLIENT_SCID,
            now,
        )
        .unwrap();
    }
    assert_eq!(
        path.as_ref().initial().tx().state().base,
        hello.len() as u64
    );
    let before = path.as_ref().recovery().state().bytes_in_flight;
    let token = path.as_ref().retry_token().to_vec();
    let initial_client = if with_retry {
        port::initial_keys(&path.as_ref().retry_scid().to_vec())
            .unwrap()
            .as_ref()
            .client()
            .to_vec()
    } else {
        initial.as_ref().client().to_vec()
    };
    let mut ack = [0; MIN_INITIAL];
    let len = port::crypto_path_ack(
        &mut path,
        &mut rx.numbers,
        &initial_client,
        &scid,
        CLIENT_SCID,
        &token,
        now,
        &mut ack,
    )
    .unwrap();
    assert_eq!(len, MIN_INITIAL as u64);
    assert_eq!(
        path.as_ref().recovery().state().bytes_in_flight,
        before + len
    );
    server.deliver(&link.to_quinn(&ack));
    tls.server_hello(&rx.frames.as_ref().crypto().to_vec())
        .unwrap();
    let negotiated = tls.as_ref().cipher();
    if !migrate {
        assert_eq!(cipher, negotiated);
    }
    assert!(port::crypto_path_select(&mut path, negotiated));
    let mut hs = Input::new(PacketType::Handshake);
    hs.numbers =
        port::receive_space_with_cipher(PacketType::Handshake, ACK_DELAY_NS, negotiated).unwrap();
    for packet in packets
        .iter_mut()
        .filter(|p| p.space == PacketType::Handshake)
    {
        now += 1;
        port::crypto_path_receive(
            &mut path,
            &mut hs.numbers,
            &mut hs.frames,
            &tls.as_ref().hs().server().to_vec(),
            &mut packet.wire,
            CLIENT_SCID,
            now,
        )
        .unwrap();
    }
    let reply = tls
        .verified_server_flight(
            &hs.frames.as_ref().crypto().to_vec(),
            TEST_CA,
            NOW_SECS,
            &scid,
            ODCID,
            with_retry,
            &path.as_ref().retry_scid().to_vec(),
        )
        .unwrap();
    assert_eq!(
        port::crypto_path_offer(&mut path, PacketType::Handshake, &reply).unwrap(),
        reply.len() as u64
    );
    let secret = tls.as_ref().hs().client().to_vec();
    let mut ack = vec![0; MIN_INITIAL];
    let len = port::crypto_path_ack(
        &mut path,
        &mut hs.numbers,
        &secret,
        &scid,
        CLIENT_SCID,
        &[],
        now,
        &mut ack,
    )
    .unwrap();
    assert!(len != 0);
    server.deliver(&link.to_quinn(&ack[..len as usize]));
    assert!(!port::crypto_path_select(&mut path, negotiated));
    port::crypto_path_discard(&mut path, PacketType::Initial, now).unwrap();
    assert!(port::crypto_path_offer(&mut path, PacketType::Initial, &hello).is_err());
    assert!(server.conn.is_handshaking());
    let retransmit =
        link.drop_and_retry(&mut path, PacketType::Handshake, &scid, &secret, &mut now);
    for datagram in &retransmit {
        server.deliver(datagram);
    }
    assert!(!server.conn.is_handshaking());
    // Quinn may coalesce NEW_CONNECTION_ID with its handshake flight.
    packets.retain(|packet| packet.space == PacketType::OneRtt);
    server.drain_through(&mut packets, |bytes| link.to_vesper(bytes));
    let mut keys = tls.one_rtt(1, RETIRE_NS).unwrap();
    let mut inbound = Input::new(PacketType::OneRtt);
    let mut mux = port::mux_new(
        MIN_INITIAL as u64,
        ACK_DELAY_NS,
        ACK_DELAY_EXPONENT,
        INITIAL_RTT_NS,
        HISTORY,
        ACK_DELAY_NS,
    )
    .unwrap();
    let mut authenticated = vec![];
    if migrate {
        inbound.receive(&mut packets, |_, wire, at| {
            let opened = port::mux_open(&mut mux, &mut keys, wire, CLIENT_SCID, at).unwrap();
            let end = (opened.header_len + opened.payload_len) as usize;
            authenticated.push((wire[opened.header_len as usize..end].to_vec(), wire.len()));
            opened
        });
    } else {
        inbound.data(&mut packets, &mut keys, None);
    }
    assert!(inbound.frames.as_ref().confirmed());
    tls.confirm().unwrap();
    port::crypto_path_discard(&mut path, PacketType::Handshake, now).unwrap();
    assert!(!path.as_ref().recovery().state().has_timer);
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    let body = b"udp";
    let mut rebound = None;
    if migrate {
        let mut route = tls.route(&params, ORIGINAL).unwrap();
        for (payload, size) in authenticated {
            port::route_feedback(
                &mut route,
                &mut mux,
                &payload,
                FIRST_CID,
                ORIGINAL,
                false,
                true,
                size as u64,
                now,
            )
            .unwrap();
        }
        assert_eq!(port::route_destination(&route).unwrap(), scid);
        let limit = tls.datagram_limit().unwrap();
        let mut wire = [0; MIN_INITIAL];
        let message = b"unreliable payload";
        let n =
            port::mux_datagram(&mut mux, &mut keys, &scid, limit, message, now, &mut wire).unwrap();
        assert_ne!(n, 0);
        server.deliver(&link.to_quinn(&wire[..n as usize]));
        assert_eq!(server.conn.datagrams().recv().unwrap().as_ref(), message);
        let next = mux.as_ref().next_pn();
        assert!(
            port::mux_datagram(&mut mux, &mut keys, &scid, 0, message, now, &mut wire).is_err()
        );
        assert_eq!(mux.as_ref().next_pn(), next);
        // Withhold Quinn's ACK. PTO must elicit a response without
        // replaying the unreliable payload, including at the second probe.
        now = mux.as_ref().recovery().state().timer_deadline_ns;
        let timeout = port::mux_timeout(&mut mux, &mut keys, now).unwrap();
        assert!(timeout.packets.get() > 0);
        for _ in 0..=timeout.packets.get() {
            if mux.as_ref().probes() == 0 {
                break;
            }
            let len = port::mux_send(
                &mut mux,
                &mut keys,
                &scid,
                ACK_DELAY_EXPONENT,
                now,
                &mut wire,
            )
            .unwrap();
            assert_ne!(len, 0);
            server.deliver(&link.to_quinn(&wire[..len as usize]));
        }
        assert_eq!(mux.as_ref().probes(), 0);
        assert!(server.conn.datagrams().recv().is_none());
        let peer = vesper_warp_tls::TransportParameters::decode(
            &tls.as_ref().peer_params().to_vec(),
            Side::Server,
        )
        .unwrap();
        rebound = Some(rebind(
            &link,
            &mut server,
            &mut route,
            &mut mux,
            &mut keys,
            peer.stateless_reset_token.unwrap(),
            now,
        ));
    } else {
        let mut stream = tls
            .first_stream(STREAM_LIMIT, MIN_INITIAL as u64, INITIAL_RTT_NS, HISTORY)
            .unwrap();
        assert_eq!(
            port::stream_path_offer(&mut stream, body, true),
            body.len() as u64
        );
        server.deliver(&link.to_quinn(&request_packet(&mut stream, &scid, &mut keys, inbound.now)));
    }
    let id = server.conn.streams().accept(Dir::Bi).unwrap();
    let mut stream = server.conn.recv_stream(id);
    let mut chunks = stream.read(true).unwrap();
    assert_eq!(
        &chunks.next(STREAM_LIMIT as usize).unwrap().unwrap().bytes[..],
        body
    );
    assert!(chunks.next(STREAM_LIMIT as usize).unwrap().is_none());
    let _ = chunks.finalize();
    if let Some((link, cid, sent)) = rebound {
        const DONE: u64 = 0x1234;
        let mut wire = [0; MIN_INITIAL];
        let close_at = sent + 1;
        assert!(port::mux_close(&mut mux, true, DONE, 0, b"done", close_at).unwrap());
        let n = port::mux_send(
            &mut mux,
            &mut keys,
            &cid,
            ACK_DELAY_EXPONENT,
            close_at,
            &mut wire,
        )
        .unwrap();
        assert!(n > 0);
        server.deliver_packet(&link.to_quinn(&wire[..n as usize]));
        assert!(server.conn.is_closed());
        assert_eq!(port::mux_capacity(&mux), 0);
        assert_eq!(
            port::mux_send(
                &mut mux,
                &mut keys,
                &cid,
                ACK_DELAY_EXPONENT,
                close_at,
                &mut wire
            )
            .unwrap(),
            0
        );
        let deadline = port::mux_deadline(&mux);
        assert!(deadline > close_at);
        port::mux_timeout(&mut mux, &mut keys, deadline).unwrap();
        assert_eq!(mux.as_ref().life().phase, port::ConnectionPhase::Terminated);
    }
    port::close_data_keys(&mut keys);
    tls.close();
}

fn rebind(
    link: &Link,
    server: &mut Server,
    route: &mut Route,
    mux: &mut Mux,
    keys: &mut DataKeys,
    token: [u8; RESET_TOKEN_LEN],
    mut now: u64,
) -> (Link, Vec<u8>, u64) {
    const STREAM: &[u8] = b"\x0b\x00\x03udp";
    const MAX_POLLS: usize = 8;
    let initial = port::route_destination(route).unwrap();
    let mut wire = [0; MIN_INITIAL];
    assert!(!route.as_ref().disabled());
    assert!(route.as_ref().migration());
    assert!(route.as_ref().peer().entries().len() > 1);
    // The token belongs to the initial server CID. It must stop
    // matching as soon as a validated path retires that destination.
    const MIN_STATELESS_RESET_LEN: usize = 21;
    let mut reset = vec![0; MIN_STATELESS_RESET_LEN - RESET_TOKEN_LEN];
    reset.extend_from_slice(&token);
    assert!(port::route_stateless_reset(route, &reset));
    assert!(!port::route_stateless_reset(route, &reset[1..]));
    port::route_migrate(route, mux, REBOUND, now).unwrap();
    // Drop the first probe. A retry gets a new challenge and PN.
    let dropped = port::route_poll(route, mux, keys, now, &mut wire).unwrap();
    assert_eq!(dropped.path, REBOUND);
    assert_eq!(dropped.len, MIN_INITIAL as u64);
    const VALIDATION_ATTEMPTS: u64 = 3;
    now += (route.as_ref().deadline_ns() - now) / VALIDATION_ATTEMPTS;
    let retry = port::route_poll(route, mux, keys, now, &mut wire).unwrap();
    assert_eq!(retry.len, dropped.len);
    let challenges = route.as_ref().challenges().to_vec();
    assert_eq!(challenges.len(), PROBE_COUNT as usize);
    assert_ne!(challenges[0], challenges[1]);
    assert_eq!(route.as_ref().current(), ORIGINAL);
    let rebound = link.rebind();
    let old = server.client;
    server.client = rebound.client.local_addr().unwrap();
    assert_ne!(old, server.client);
    // Preserve real, protected QUIC bytes through both transport paths.
    let datagram = xdp_roundtrip(CLIENT_V6, SERVER_V6, &wire, None);
    server.deliver(&rebound.to_quinn(&datagram));
    let mut buf = vec![];
    while let Some(tx) = server.conn.poll_transmit(server.now, 1, &mut buf) {
        if tx.destination == server.client {
            let datagram = xdp_roundtrip(SERVER_V4, CLIENT_V4, &buf[..tx.size], None);
            let mut packet = rebound.to_vesper(&datagram);
            now += 1;
            port::route_open(route, mux, keys, &mut packet, REBOUND, true, now).unwrap();
        } else {
            assert_eq!(tx.destination, old);
        }
        buf.clear();
    }
    assert_eq!(route.as_ref().current(), REBOUND);
    assert!(!port::route_stateless_reset(route, &reset));
    assert_eq!(
        port::route_issue(route, b"next", &[7; RESET_TOKEN_LEN]).unwrap(),
        1
    );
    let cid = port::route_destination(route).unwrap();
    assert_ne!(cid, initial);
    let mut queued = false;
    for _ in 0..MAX_POLLS {
        now += 1;
        let item = port::route_poll(route, mux, keys, now, &mut wire).unwrap();
        assert_eq!(item.path, REBOUND);
        let len = if item.len == 0 {
            if !queued {
                queued = port::mux_offer(mux, STREAM).unwrap();
            }
            port::mux_send(mux, keys, &cid, ACK_DELAY_EXPONENT, now, &mut wire).unwrap()
        } else {
            item.len
        };
        if len == 0 {
            break;
        }
        server.deliver(&rebound.to_quinn(&wire[..len as usize]));
    }
    assert!(queued);
    assert_eq!(server.conn.remote_address(), server.client);
    (rebound, cid, now)
}
