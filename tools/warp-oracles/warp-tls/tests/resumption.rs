//! Exchange real TLS 1.3 tickets, binders and protected 0-RTT packets
//! with an independent rustls peer in both roles.
use super::*;
use vesper_warp_crypto::TAG_LEN;
use vesper_warp_tls::{ClientSetup, ConnectionId, QuicTls, ServerCids, ServerSetup, rustls};

const ISSUED_MS: u64 = 1_000;
const RESUME_MS: u64 = ISSUED_MS + 10;
const RETIRE_NS: u64 = 1_000_000;
const LIFETIME: u64 = 60;
const EARLY_PN: u64 = 3;
const STREAM_FIN_WITH_OFFSET: u8 = 0x0f;
const STREAM_WITH_LENGTH: u8 = 0x0a;
const EARLY_SUFFIX: &[u8] = &[STREAM_FIN_WITH_OFFSET, 0, 2, 3, b'l', b'l', b'o'];
const LATER_PREFIX: &[u8] = &[STREAM_WITH_LENGTH, 0, 2, b'h', b'e'];
const PACKET_NUMBER_BYTES: usize = 2;
const EARLY_LENGTH: u8 = (PACKET_NUMBER_BYTES + EARLY_SUFFIX.len() + TAG_LEN) as u8;
const EARLY_HEADER: &[u8] = &[
    0xd1,
    0,
    0,
    0,
    1,
    0,
    0,
    0x40,
    EARLY_LENGTH,
    0,
    EARLY_PN as u8,
];
const PN_OFFSET: usize = EARLY_HEADER.len() - PACKET_NUMBER_BYTES;

fn early_packet() -> Vec<u8> {
    [EARLY_HEADER, EARLY_SUFFIX, &[0; TAG_LEN]].concat()
}

fn server(setup: &ServerSetup, credit: u64) -> Peer {
    let cids = ServerCids {
        original_dcid: ODCID,
        client_scid: CLIENT_SCID,
        retry_scid: None,
    };
    Peer::new(
        QuicTls::server(
            setup,
            &TransportParameters {
                initial_max_streams_bidi: 1,
                initial_max_data: credit,
                initial_max_stream_data_bidi_remote: credit,
                ..server_params()
            },
            cids,
        )
        .unwrap(),
        CLIENT_SCID,
    )
}

const REQUEST: &[u8] = &[0x41; 4000];
const MTU: usize = 1200;
const RTT_NS: u64 = 333_000_000;
const HISTORY: u64 = 16;
const PN_BYTES: u64 = 4;
const SHORT_FLAGS: usize = 1;
const LONG_FLAGS_VERSION_AND_LENGTHS: usize = 7;
const LONG_LENGTH_BYTES: usize = 2;
const ACK: u8 = 0x02;
const STREAM: u64 = 0;
const EARLY_COUNT: u8 = 4;
const LAST_EARLY: u8 = EARLY_COUNT - 1;

// The first packet is lost. A restarted server ignores all four. Retain
// the other three decrypted STREAM frames only after authenticating them
// with the separate rustls key schedule.
fn send_request(
    client: &mut port::QuicTls,
    peer: &mut Peer,
    accepted: bool,
) -> (
    port::vesper__warp_2tls__early__EarlyStream,
    port::vesper__warp_2tls__receive__Receiver,
) {
    let limit = REQUEST.len() as u64;
    let mut early = client
        .begin_early(limit, MTU as u64, RTT_NS, HISTORY)
        .unwrap();
    assert!(
        client
            .begin_early(limit, MTU as u64, RTT_NS, HISTORY)
            .is_err()
    );
    assert!(
        client
            .seal_early(
                EARLY_PN,
                &mut early_packet(),
                PN_OFFSET as u64,
                EARLY_SUFFIX.len() as u64
            )
            .is_err()
    );
    assert_eq!(port::early_stream_offer(&mut early, REQUEST, true), limit);
    let mut frames = port::receiver_new(
        port::vesper__warp__PktType::OneRtt,
        false,
        STREAM,
        limit,
        HISTORY,
    )
    .unwrap();
    let mut opener = accepted.then(|| peer.zero_rtt.take().unwrap().into_opener().unwrap());
    let mut packet = [0; MTU];
    let at = LONG_FLAGS_VERSION_AND_LENGTHS + ODCID.len() + CLIENT_SCID.len() + LONG_LENGTH_BYTES;
    assert!(
        client
            .send_early_stream(&mut early, ODCID, CLIENT_SCID, 0, &mut [])
            .is_err()
    );
    for pn in 0..u64::from(EARLY_COUNT) {
        let n = client
            .send_early_stream(&mut early, ODCID, CLIENT_SCID, pn, &mut packet)
            .unwrap();
        assert!(n > 0);
        if pn > 0
            && let Some(opener) = &mut opener
        {
            let opened = opener
                .open_packet(&mut packet[..n as usize], at, |h| Some(h.truncated_pn))
                .unwrap();
            assert_eq!(opened.packet_number, pn);
            port::receiver_packet(
                &mut frames,
                &packet[opened.header_len..opened.header_len + opened.payload_len],
            )
            .unwrap();
        }
    }
    assert_eq!(
        client
            .send_early_stream(&mut early, ODCID, CLIENT_SCID, RTT_NS, &mut packet)
            .unwrap(),
        0
    );
    assert!(client.finish_early(&mut early).is_err());
    assert!(frames.as_ref().response().to_vec().is_empty());
    (early, frames)
}

fn complete_request(
    client: &mut port::QuicTls,
    peer: &mut Peer,
    accepted: bool,
    mut early: port::vesper__warp_2tls__early__EarlyStream,
    mut frames: port::vesper__warp_2tls__receive__Receiver,
) {
    let mut path = client.finish_early(&mut early).unwrap();
    assert!(client.finish_early(&mut early).is_err());
    assert!(client.first_stream(1, MTU as u64, RTT_NS, HISTORY).is_err());
    let mut keys = client.one_rtt(1, RETIRE_NS).unwrap();
    assert_eq!(keys.as_ref().sealer().next_pn, u64::from(EARLY_COUNT));
    let mut server_keys = peer.keys[Space::Data.index()]
        .take()
        .unwrap()
        .into_one_rtt(RETIRE_NS)
        .unwrap();
    if accepted {
        // ACK 1..=3 triggers packet-threshold loss of packet zero.
        let ack = [ACK, LAST_EARLY, 0, 0, LAST_EARLY - 1];
        port::stream_path_feedback(&mut path, &mut keys, &ack, RTT_NS).unwrap();
        assert!(!port::update_allowed(client, &keys));
    } else {
        // Rejecting 0-RTT can also reset both connection and stream grants.
        const MAX_DATA: u8 = 0x10;
        const MAX_STREAM_DATA: u8 = 0x11;
        const TWO_BYTE_VARINT: u16 = 0x4000;
        let [hi, lo] = (TWO_BYTE_VARINT | u16::try_from(REQUEST.len()).unwrap()).to_be_bytes();
        for grant in [
            &[MAX_DATA, hi, lo][..],
            &[MAX_STREAM_DATA, STREAM as u8, hi, lo][..],
        ] {
            assert_eq!(
                port::stream_path_send(
                    &mut path,
                    &mut keys,
                    SERVER_SCID,
                    PN_BYTES,
                    REQUEST.len() as u64,
                    RTT_NS,
                    &mut [0; MTU]
                )
                .unwrap(),
                0
            );
            port::stream_path_feedback(&mut path, &mut keys, grant, RTT_NS).unwrap();
        }
    }
    assert_eq!(path.as_ref().recovery().state().bytes_in_flight, 0);
    let mut packet = [0; MTU];
    let mut next = EARLY_COUNT;
    loop {
        let n = port::stream_path_send(
            &mut path,
            &mut keys,
            SERVER_SCID,
            PN_BYTES,
            REQUEST.len() as u64,
            RTT_NS,
            &mut packet,
        )
        .unwrap();
        if n == 0 {
            break;
        }
        let opened = server_keys
            .open_packet(
                &mut packet[..n as usize],
                SHORT_FLAGS + SERVER_SCID.len(),
                RTT_NS,
                |h| Some(h.truncated_pn),
            )
            .unwrap();
        assert_eq!(opened.packet_number, u64::from(next));
        port::receiver_packet(
            &mut frames,
            &packet[opened.header_len..opened.header_len + opened.payload_len],
        )
        .unwrap();
        next += 1;
    }
    assert_eq!(next - EARLY_COUNT, if accepted { 1 } else { EARLY_COUNT });
    assert!(frames.as_ref().finished());
    assert_eq!(frames.as_ref().response().to_vec(), REQUEST);
    let ack = [ACK, next - 1, 0, 0, next - EARLY_COUNT - 1];
    port::stream_path_feedback(&mut path, &mut keys, &ack, RTT_NS + 1).unwrap();
    assert!(port::stream_path_finished(&path));
    assert!(port::update_allowed(client, &keys));
    port::close_data_keys(&mut keys);
}

fn finish(client: &mut port::QuicTls, peer: &mut Peer, hello: Vec<u8>, resumed: bool) {
    assert_eq!(client.peer_certificate_count(), 0);
    peer.receive(vec![(Space::Initial, 0, hello)]).unwrap();
    let request = client
        .as_ref()
        .session()
        .offered()
        .then(|| send_request(client, peer, resumed));
    let mut flight = vec![];
    for (space, _, bytes) in peer.send() {
        match space {
            Space::Initial => client.server_hello(&bytes).unwrap(),
            Space::Handshake => flight.extend(bytes),
            Space::Data => panic!("unexpected post-handshake flight"),
        }
    }
    let mut reader = client.handshake_reader().unwrap();
    let mut output = vec![];
    assert!(reader.receive(0, &flight, &mut output).unwrap());
    let reply = client
        .verified_server_flight(&output, TEST_CA, NOW_SECS, SERVER_SCID, ODCID, false, &[])
        .unwrap();
    peer.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    client.confirm().unwrap();
    assert_eq!(peer.tls.is_resumed(), resumed);
    assert_eq!(client.peer_certificate_count(), 1);
    assert_eq!(client.peer_certificate(0), SERVER_CERT);
    assert_eq!(client.as_ref().session().resumed(), resumed);
    assert_eq!(client.as_ref().session().accepted(), resumed);
    let keys = peer.keys[Space::Data.index()].as_ref().unwrap();
    assert_eq!(
        keys.remote().as_bytes(),
        client.as_ref().traffic().client().to_vec()
    );
    if let Some((early, frames)) = request {
        complete_request(client, peer, resumed, early, frames);
    }
}

#[test]
fn accepts_rustls_ticket_and_resumes_with_early_data() {
    for suite in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        let setup = server_setup().with_zero_rtt();
        let mut first = server(&setup, REQUEST.len() as u64);
        let mut hello = vec![];
        let params = client_params().encode(Side::Client).unwrap();
        let mut client = port::QuicTls::client_with_cipher(
            suite,
            SERVER_NAME.as_bytes(),
            ALPN,
            &params,
            &mut hello,
        )
        .unwrap();
        finish(&mut client, &mut first, hello, false);
        let mut tickets = vec![];
        for (space, off, bytes) in first.send() {
            assert_eq!(space, Space::Data);
            assert_eq!(off, tickets.len() as u64);
            tickets.extend(bytes);
        }
        let n = port::handshake_message_len(&tickets, 0).unwrap() as usize;
        assert!(client.store_ticket(&tickets[..n - 1], ISSUED_MS).is_err());
        let end = n + port::handshake_message_len(&tickets, n as u64).unwrap() as usize;
        // Deliver two real rustls messages as encrypted CRYPTO frames.
        // Both copies of the suffix arrive before the first header octet.
        const ACK_DELAY_NS: u64 = 25_000_000;
        const EXPONENT: u8 = 3;
        const CRYPTO: u8 = 6;
        const TWO_BYTE_LENGTH: u16 = 0x4000;
        let mut path = port::mux_new(
            MTU as u64,
            ACK_DELAY_NS,
            EXPONENT,
            RTT_NS,
            HISTORY,
            ACK_DELAY_NS,
        )
        .unwrap();
        assert!(port::mux_enable_tickets(&mut path, &client));
        assert!(!port::mux_enable_tickets(&mut path, &client));
        let mut sender = first.keys[Space::Data.index()]
            .take()
            .unwrap()
            .into_one_rtt(RETIRE_NS)
            .unwrap();
        let mut receiver = client.one_rtt(1, RETIRE_NS).unwrap();
        for (pn, offset, data) in [
            (0, 1, &tickets[1..end]),
            (1, 1, &tickets[1..end]),
            (2, 0, &tickets[..1]),
        ] {
            assert!(!port::mux_ticket_ready(&path));
            let mut frame = vec![CRYPTO, offset];
            let length = TWO_BYTE_LENGTH | u16::try_from(data.len()).unwrap();
            frame.extend(length.to_be_bytes());
            frame.extend_from_slice(data);
            let mut packet = [0; MTU];
            let info =
                port::short_packet(CLIENT_SCID, &frame, pn, PN_BYTES, false, &mut packet).unwrap();
            let grant = sender.ticket(pn).unwrap();
            let count = sender
                .seal(
                    grant,
                    &mut packet,
                    info.pn_offset as usize,
                    info.payload_len as usize,
                )
                .unwrap();
            port::mux_open(
                &mut path,
                &mut receiver,
                &mut packet[..count],
                CLIENT_SCID,
                pn,
            )
            .unwrap();
        }
        assert!(port::mux_ticket_ready(&path));
        let mut ticket = port::mux_take_ticket(&mut path, &client, ISSUED_MS).unwrap();
        assert!(ticket.as_ref().early());
        let mut fallback_ticket = port::mux_take_ticket(&mut path, &client, ISSUED_MS).unwrap();
        assert!(!port::mux_ticket_ready(&path));
        assert!(port::mux_take_ticket(&mut path, &client, ISSUED_MS).is_err());
        port::close_data_keys(&mut receiver);
        client.close();
        let mut offer = vec![];
        let expired = ISSUED_MS + ticket.as_ref().lifetime_ms();
        assert!(
            port::QuicTls::resume_client(
                &mut ticket,
                SERVER_NAME.as_bytes(),
                ALPN,
                &params,
                expired,
                true,
                &mut offer
            )
            .is_err()
        );
        assert!(
            port::QuicTls::resume_client(
                &mut ticket,
                b"other.test",
                ALPN,
                &params,
                RESUME_MS,
                true,
                &mut offer
            )
            .is_err()
        );
        let mut resumed = port::QuicTls::resume_client(
            &mut ticket,
            SERVER_NAME.as_bytes(),
            ALPN,
            &params,
            RESUME_MS,
            true,
            &mut offer,
        )
        .unwrap();
        assert!(
            port::QuicTls::resume_client(
                &mut ticket,
                SERVER_NAME.as_bytes(),
                ALPN,
                &params,
                RESUME_MS,
                true,
                &mut offer
            )
            .is_err()
        );
        let mut second = server(&setup, REQUEST.len() as u64);
        finish(&mut resumed, &mut second, offer, true);
        resumed.close();

        // A server restart loses the state for the next ticket. The client
        // must verify a full certificate flight and discard the early key.
        let mut offer = vec![];
        let mut fallback = port::QuicTls::resume_client(
            &mut fallback_ticket,
            SERVER_NAME.as_bytes(),
            ALPN,
            &params,
            RESUME_MS,
            true,
            &mut offer,
        )
        .unwrap();
        let mut fresh = server(&server_setup(), 0);
        finish(&mut fallback, &mut fresh, offer, false);
        assert!(fallback.as_ref().session().early().is_empty());
        fallback.close();
    }
}

fn client(setup: &ClientSetup) -> Peer {
    Peer::new(
        QuicTls::client(setup, SERVER_NAME, &client_params(), ODCID).unwrap(),
        SERVER_SCID,
    )
}

#[test]
fn rustls_accepts_ticket_and_replay_is_rejected() {
    for early in [true, false] {
        ticket_roundtrip(early);
    }
}

#[test]
fn server_validates_port_rebinding_and_caps_probes_before_path_validation() {
    const ORIGINAL: u64 = 1;
    const REBOUND: u64 = 2;
    const STALE_PATH: u64 = 3;
    const FIRST_CID: u64 = 0;
    const PING: &[u8] = &[1];
    const PATH_RESPONSE: u8 = 0x1b;
    const SMALL_DATAGRAM: u64 = 64;
    const AMPLIFICATION: u64 = 3;
    const TINY_BUDGET: u64 = 1;
    let mut store = rustls::RootCertStore::empty();
    store
        .add(rustls::pki_types::CertificateDer::from(ED_CERT))
        .unwrap();
    let setup = ClientSetup::with_time(store, vec![ALPN.to_vec()], time(NOW_SECS)).unwrap();
    let mut peer = client(&setup);
    let hello = peer.send().pop().unwrap().2;
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let mut server = port::QuicTls::server(
        &hello,
        ALPN,
        &params,
        CLIENT_SCID,
        ED_CERT,
        TEST_SEED,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    peer.receive(vec![
        (Space::Initial, 0, initial),
        (Space::Handshake, 0, flight),
    ])
    .unwrap();
    server
        .client_finished(&peer.send().pop().unwrap().2)
        .unwrap();
    let mut route = server.route(&params, ORIGINAL).unwrap();
    let mut mux = port::mux_new(1200, 25_000_000, 3, 333_000_000, 32, 25_000_000).unwrap();
    let mut keys = server.one_rtt(1, RETIRE_NS).unwrap();
    let mut wire = [0; 1200];
    // Disabled active migration allows a NAT port change, only on the
    // largest packet and only if the payload is non-probing.
    for (payload, port_only, largest) in [
        (PING, false, true),
        (PING, true, false),
        (&[0][..], true, true),
    ] {
        port::route_feedback(
            &mut route,
            &mut mux,
            payload,
            FIRST_CID,
            REBOUND,
            port_only,
            largest,
            SMALL_DATAGRAM,
            0,
        )
        .unwrap();
        assert!(!route.as_ref().probing());
    }
    port::route_feedback(
        &mut route,
        &mut mux,
        PING,
        FIRST_CID,
        REBOUND,
        true,
        true,
        TINY_BUDGET,
        1,
    )
    .unwrap();
    assert!(route.as_ref().probing());
    let blocked = port::route_poll(&mut route, &mut mux, &mut keys, 1, &mut wire).unwrap();
    assert_eq!(blocked.len, 0);
    port::route_feedback(
        &mut route,
        &mut mux,
        PING,
        FIRST_CID,
        REBOUND,
        true,
        true,
        SMALL_DATAGRAM,
        2,
    )
    .unwrap();
    let challenge = port::route_poll(&mut route, &mut mux, &mut keys, 2, &mut wire).unwrap();
    assert!(challenge.len > 0 && challenge.len < wire.len() as u64);
    assert!(challenge.len <= AMPLIFICATION * (TINY_BUDGET + SMALL_DATAGRAM));
    assert_eq!(challenge.path, REBOUND);
    let data = route.as_ref().challenges().to_vec()[0];
    let mut response = vec![PATH_RESPONSE];
    response.extend_from_slice(&data.to_be_bytes());
    port::route_feedback(
        &mut route,
        &mut mux,
        &response,
        FIRST_CID,
        ORIGINAL,
        true,
        true,
        SMALL_DATAGRAM,
        3,
    )
    .unwrap();
    assert_eq!(route.as_ref().current(), ORIGINAL);
    port::route_feedback(
        &mut route,
        &mut mux,
        &response,
        FIRST_CID,
        REBOUND,
        true,
        true,
        SMALL_DATAGRAM,
        4,
    )
    .unwrap();
    // Address-only validation lifts amplification restrictions but a
    // fresh exchange still has to verify the minimum path MTU.
    assert_eq!(route.as_ref().current(), ORIGINAL);
    assert!(route.as_ref().probing());
    let expanded = port::route_poll(&mut route, &mut mux, &mut keys, 4, &mut wire).unwrap();
    assert_eq!(expanded.len, wire.len() as u64);
    assert_eq!(expanded.path, REBOUND);
    let fresh = route.as_ref().challenges().to_vec()[0];
    assert_ne!(fresh, data);
    port::route_feedback(
        &mut route,
        &mut mux,
        &response,
        FIRST_CID,
        REBOUND,
        true,
        true,
        SMALL_DATAGRAM,
        5,
    )
    .unwrap();
    assert_eq!(route.as_ref().current(), ORIGINAL);
    port::route_feedback(
        &mut route,
        &mut mux,
        PING,
        FIRST_CID,
        STALE_PATH,
        true,
        false,
        SMALL_DATAGRAM,
        6,
    )
    .unwrap();
    assert_eq!(route.as_ref().candidate(), REBOUND);
    let mut confirmed = vec![PATH_RESPONSE];
    confirmed.extend_from_slice(&fresh.to_be_bytes());
    port::route_feedback(
        &mut route,
        &mut mux,
        &confirmed,
        FIRST_CID,
        REBOUND,
        true,
        true,
        SMALL_DATAGRAM,
        7,
    )
    .unwrap();
    assert_eq!(route.as_ref().current(), REBOUND);
    assert!(!route.as_ref().probing());
    port::close_data_keys(&mut keys);
    server.close();
}

fn ticket_roundtrip(early: bool) {
    let mut store = rustls::RootCertStore::empty();
    store
        .add(rustls::pki_types::CertificateDer::from(ED_CERT))
        .unwrap();
    let setup = ClientSetup::with_time(store, vec![ALPN.to_vec()], time(NOW_SECS))
        .unwrap()
        .with_zero_rtt();
    let mut first = client(&setup);
    let hello = first.send().pop().unwrap().2;
    let params = TransportParameters {
        initial_max_streams_bidi: 1,
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let mut server = port::QuicTls::server(
        &hello,
        ALPN,
        &params,
        CLIENT_SCID,
        ED_CERT,
        TEST_SEED,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    first
        .receive(vec![
            (Space::Initial, 0, initial),
            (Space::Handshake, 0, flight),
        ])
        .unwrap();
    server
        .client_finished(&first.send().pop().unwrap().2)
        .unwrap();
    first.tls.on_handshake_done_received().unwrap();
    let mut msg = vec![];
    let mut ticket = server
        .issue_ticket(ISSUED_MS, LIFETIME, true, &mut msg)
        .unwrap();
    assert!(server.issue_ticket(ISSUED_MS, 0, true, &mut msg).is_err());
    first.receive(vec![(Space::Data, 0, msg)]).unwrap();
    server.close();
    let mut second = client(&setup);
    let offer = second.send().pop().unwrap().2;
    let mut forged = offer.clone();
    *forged.last_mut().unwrap() ^= 1;
    let (mut initial, mut flight) = (vec![], vec![]);
    assert!(
        port::QuicTls::resume_server(
            &mut ticket,
            &forged,
            ALPN,
            &params,
            CLIENT_SCID,
            RESUME_MS,
            early,
            &mut initial,
            &mut flight
        )
        .is_err()
    );
    assert!(initial.is_empty() && flight.is_empty());
    let mut resumed = port::QuicTls::resume_server(
        &mut ticket,
        &offer,
        ALPN,
        &params,
        CLIENT_SCID,
        RESUME_MS,
        early,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    assert!(
        port::QuicTls::resume_server(
            &mut ticket,
            &offer,
            ALPN,
            &params,
            CLIENT_SCID,
            RESUME_MS,
            early,
            &mut initial,
            &mut flight
        )
        .is_err()
    );
    let mut sealer = second.zero_rtt.take().unwrap().into_sealer().unwrap();
    let mut packet = early_packet();
    let grant = sealer.ticket(EARLY_PN).unwrap();
    sealer
        .seal(grant, &mut packet, PN_OFFSET, EARLY_SUFFIX.len())
        .unwrap();
    let mut numbers = port::receive_space_new(port::vesper__warp__PktType::OneRtt, 0).unwrap();
    let mut replay = packet.clone();
    let mut frames = port::receiver_new(
        port::vesper__warp__PktType::ZeroRtt,
        false,
        STREAM,
        MTU as u64,
        HISTORY,
    )
    .unwrap();
    let result = resumed.receive_early_stream(&mut numbers, &mut frames, &mut packet, &[], 0);
    assert_eq!(result.is_ok(), early);
    assert!(resumed.promote_early(&mut frames).is_err());
    if early {
        assert!(
            resumed
                .receive_early_stream(&mut numbers, &mut frames, &mut replay, &[], 1)
                .is_err()
        );
        assert!(!frames.as_ref().finished());
        assert!(frames.as_ref().response().to_vec().is_empty());
    }
    second
        .receive(vec![
            (Space::Initial, 0, initial),
            (Space::Handshake, 0, flight),
        ])
        .unwrap();
    assert!(second.tls.is_resumed());
    assert_eq!(resumed.as_ref().session().accepted(), early);
    resumed
        .client_finished(&second.send().pop().unwrap().2)
        .unwrap();
    assert_eq!(resumed.phase(), Phase::Confirmed);
    assert_eq!(resumed.promote_early(&mut frames).is_ok(), early);
    assert!(resumed.promote_early(&mut frames).is_err());
    if early {
        let mut keys = resumed.one_rtt(1, RETIRE_NS).unwrap();
        let mut sender = second.keys[Space::Data.index()]
            .take()
            .unwrap()
            .into_one_rtt(RETIRE_NS)
            .unwrap();
        let mut packet = [0; MTU];
        // The accepted early PN remains in the replay window after promotion.
        for pn in [EARLY_PN, EARLY_PN + 1] {
            let info =
                port::short_packet(SERVER_SCID, LATER_PREFIX, pn, PN_BYTES, false, &mut packet)
                    .unwrap();
            let ticket = sender.ticket(pn).unwrap();
            let n = sender
                .seal(
                    ticket,
                    &mut packet,
                    info.pn_offset as usize,
                    info.payload_len as usize,
                )
                .unwrap();
            let opened = port::receive_data(
                &mut numbers,
                &mut keys,
                &mut packet[..n],
                SERVER_SCID,
                RTT_NS,
            );
            if pn == EARLY_PN {
                assert!(opened.is_err());
                continue;
            }
            let opened = opened.unwrap();
            let start = opened.header_len as usize;
            port::receiver_packet(
                &mut frames,
                &packet[start..start + opened.payload_len as usize],
            )
            .unwrap();
        }
        assert!(frames.as_ref().finished());
        assert_eq!(frames.as_ref().response().to_vec(), b"hello");
        port::close_data_keys(&mut keys);
    }
    resumed.close();
}
