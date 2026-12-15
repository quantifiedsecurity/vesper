//! Native @vesper/warp-tls against the existing rustls QUIC driver.
#[path = "../tests/common/mod.rs"]
mod common;
mod params;
mod quinn;

use common::*;
use port::{self, Phase};
use vesper_warp_tls::{CryptoBufferError, CryptoReassembler, Side, Space, TransportParameters};

// SEC1 uncompressed public key of tests/fixtures/server.der.
const SERVER_PUBLIC: &[u8] = &[
    0x04, 0xf3, 0x1b, 0xb2, 0xcf, 0x57, 0x2c, 0xfe, 0x63, 0xb6, 0xe4, 0x74, 0x68, 0xcf, 0x93, 0xcd,
    0x50, 0x10, 0xfb, 0x79, 0x2f, 0x47, 0xb9, 0xae, 0x25, 0x51, 0xc3, 0x6f, 0x01, 0x9a, 0xf2, 0x98,
    0xc6, 0x4d, 0x3d, 0xce, 0x8e, 0x90, 0xd4, 0xd3, 0x40, 0x9c, 0xbb, 0x5c, 0xd5, 0x0c, 0x19, 0x10,
    0x8a, 0xe3, 0x61, 0xf4, 0x18, 0x1c, 0xd2, 0x92, 0x51, 0x05, 0x2b, 0xa6, 0xa5, 0xeb, 0x4b, 0x9f,
    0xbf,
];

// Split inside the first handshake header. Deliver the suffix before
// the gap closes, then replay the entire flight as a retransmission.
fn fragmented(bytes: &[u8], server: bool, initial: bool) -> Vec<u8> {
    let mut reader = port::FlightReader::new(server, initial).unwrap();
    let mut output = vec![];
    assert!(!reader.receive(0, &bytes[..1], &mut output).unwrap());
    assert!(!reader.receive(2, &bytes[2..], &mut output).unwrap());
    assert!(!reader.receive(2, &bytes[2..], &mut output).unwrap());
    assert!(output.is_empty());
    assert!(reader.receive(1, &bytes[1..2], &mut output).unwrap());
    assert!(!reader.receive(0, bytes, &mut output).unwrap());
    assert_eq!(output, bytes);
    assert!(
        reader
            .receive(bytes.len() as u64, &[0], &mut output)
            .is_err()
    );
    output
}

fn exchange() -> (port::QuicTls, Peer, Vec<u8>) {
    let mut hello = vec![];
    let params = client_params().encode(Side::Client).unwrap();
    let mut client =
        port::QuicTls::client(SERVER_NAME.as_bytes(), ALPN, &params, &mut hello).unwrap();
    let mut server = Peer::new(new_server(), CLIENT_SCID);
    server.receive(vec![(Space::Initial, 0, hello)]).unwrap();
    let mut flight = vec![];
    for (space, offset, bytes) in server.send() {
        match space {
            Space::Initial => client
                .server_hello(&fragmented(&bytes, true, true))
                .unwrap(),
            Space::Handshake => {
                assert_eq!(offset as usize, flight.len());
                flight.extend(bytes);
            }
            Space::Data => panic!("unexpected application data"),
        }
    }
    let hs = server.keys[Space::Handshake.index()].as_ref().unwrap();
    assert_eq!(
        client.as_ref().hs().client().to_vec(),
        hs.remote().as_bytes()
    );
    assert_eq!(
        client.as_ref().hs().server().to_vec(),
        hs.local().as_bytes()
    );
    (client, server, fragmented(&flight, true, false))
}

#[test]
fn rustls_server_accepts_client_finished_and_agrees_on_every_secret() {
    let (mut client, mut server, flight) = exchange();
    let reply = client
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
    assert_eq!(client.as_ref().phase(), Phase::TlsComplete);
    server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    assert!(server.tls.is_handshake_confirmed());
    assert_eq!(server.peer_params, Some(client_params()));
    let peer =
        TransportParameters::decode(&client.as_ref().peer_params().to_vec(), Side::Server).unwrap();
    assert_eq!(
        peer.initial_source_connection_id,
        server_params().initial_source_connection_id
    );
    let app = server.keys[Space::Data.index()].as_ref().unwrap();
    assert_eq!(
        client.as_ref().traffic().client().to_vec(),
        app.remote().as_bytes()
    );
    assert_eq!(
        client.as_ref().traffic().server().to_vec(),
        app.local().as_bytes()
    );
    assert!(server.send_handshake_done);
    client.confirm().unwrap();
    assert_eq!(client.as_ref().phase(), Phase::Confirmed);
    assert!(client.as_ref().hs().client().iter().all(|b| b == 0));
    client.close();
    assert!(client.as_ref().traffic().server().iter().all(|b| b == 0));
}

#[test]
fn rejects_modified_or_untrusted_server_flights_permanently() {
    for (cert, key, cid, corrupt_mac) in [
        (ROGUE_CERT, SERVER_PUBLIC, SERVER_SCID, false),
        (SERVER_CERT, &[0; 65][..], SERVER_SCID, false),
        (SERVER_CERT, SERVER_PUBLIC, CLIENT_SCID, false),
        (SERVER_CERT, SERVER_PUBLIC, SERVER_SCID, true),
    ] {
        let (mut client, _, mut flight) = exchange();
        if corrupt_mac {
            *flight.last_mut().unwrap() ^= 1;
        }
        assert!(
            client
                .server_flight(&flight, cert, key, cid, ODCID, false, &[])
                .is_err()
        );
        assert_eq!(client.as_ref().phase(), Phase::TlsClosed);
        assert!(client.as_ref().traffic().client().is_empty());
        assert!(
            client
                .server_flight(
                    &flight,
                    SERVER_CERT,
                    SERVER_PUBLIC,
                    SERVER_SCID,
                    ODCID,
                    false,
                    &[]
                )
                .is_err()
        );
        client.close();
    }
}

fn compare_error(e: port::BufferError) -> CryptoBufferError {
    match e {
        port::BufferError::InvalidBounds => panic!("invalid test bounds"),
        port::BufferError::BufferExceeded { end, limit } => {
            CryptoBufferError::BufferExceeded { end, limit }
        }
        port::BufferError::ConflictingData { offset } => {
            CryptoBufferError::ConflictingData { offset }
        }
        port::BufferError::TooFragmented => CryptoBufferError::TooFragmented,
        port::BufferError::CryptoOffsetOverflow => CryptoBufferError::OffsetOverflow,
    }
}

#[test]
fn crypto_stream_reordering_conflicts_and_wraparound() {
    const CAPACITY: usize = 16;
    const MAX_RANGES: usize = 3;
    const ROUNDS: u64 = 64;
    let mut reference = CryptoReassembler::new(CAPACITY, MAX_RANGES);
    let mut actual = port::Reassembler::new(CAPACITY as u64, MAX_RANGES as u64).unwrap();
    for round in 0..ROUNDS {
        let base = reference.delivered();
        let data = b"abcdefghijklmnop";
        for (offset, bytes) in [
            (u64::MAX, &data[..1]),
            (base + 1, &data[..]),
            (base + 1, &data[1..2]),
            (base, &b"aX"[..]),
            (base + 3, &data[3..4]),
            (base + 5, &data[5..6]),
            (base + 7, &data[7..8]),
            (base + 2, &data[2..6]),
            (base, &data[..6]),
            (base, &data[..6]),
        ] {
            assert_eq!(
                reference.insert(offset, bytes),
                actual.insert(offset, bytes).map_err(compare_error)
            );
            assert_eq!(reference.buffered(), actual.as_ref().buffered());
            assert_eq!(reference.highest_end(), actual.as_ref().highest_end());
            assert_eq!(reference.readable() as u64, actual.readable());
        }
        let (mut left, mut right) = (vec![], vec![]);
        assert_eq!(
            reference.read_into(&mut left) as u64,
            actual.read_into(&mut right)
        );
        assert_eq!(left, right, "round {round}");
        assert_eq!(reference.delivered(), actual.as_ref().delivered());
    }
}

// Test-only key corresponding to ed25519.der (self-signed, warp.test).
const TEST_SEED: &[u8] = &[
    19, 67, 37, 23, 195, 72, 158, 212, 188, 128, 147, 7, 38, 2, 71, 77, 43, 16, 157, 62, 213, 1,
    236, 0, 134, 78, 49, 43, 18, 227, 113, 117,
];
const ED_CERT: &[u8] = include_bytes!("../tests/fixtures/ed25519.der");

fn server_exchange() -> (port::QuicTls, Peer, Vec<u8>) {
    use vesper_warp_tls::{ClientSetup, ConnectionId, QuicTls, rustls};
    let mut store = rustls::RootCertStore::empty();
    store
        .add(rustls::pki_types::CertificateDer::from(ED_CERT))
        .unwrap();
    let setup = ClientSetup::with_time(store, vec![ALPN.to_vec()], time(NOW_SECS)).unwrap();
    let client = QuicTls::client(&setup, SERVER_NAME, &client_params(), ODCID).unwrap();
    let mut client = Peer::new(client, SERVER_SCID);
    let hello = fragmented(&client.send().pop().unwrap().2, false, true);
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    };
    let encoded = params.encode(Side::Server).unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let server = port::QuicTls::server(
        &hello,
        ALPN,
        &encoded,
        CLIENT_SCID,
        ED_CERT,
        TEST_SEED,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    client
        .receive(vec![
            (Space::Initial, 0, initial),
            (Space::Handshake, 0, flight),
        ])
        .unwrap();
    assert_eq!(client.peer_params, Some(params));
    let keys = client.keys[Space::Handshake.index()].as_ref().unwrap();
    assert_eq!(
        server.as_ref().hs().client().to_vec(),
        keys.local().as_bytes()
    );
    assert_eq!(
        server.as_ref().hs().server().to_vec(),
        keys.remote().as_bytes()
    );
    let finished = client.send().pop().unwrap().2;
    (server, client, fragmented(&finished, false, false))
}

#[test]
fn rustls_client_verifies_ed25519_server() {
    let (mut server, client, finished) = server_exchange();
    server.client_finished(&finished).unwrap();
    assert_eq!(server.as_ref().phase(), Phase::Confirmed);
    let keys = client.keys[Space::Data.index()].as_ref().unwrap();
    assert_eq!(
        server.as_ref().traffic().client().to_vec(),
        keys.local().as_bytes()
    );
    assert_eq!(
        server.as_ref().traffic().server().to_vec(),
        keys.remote().as_bytes()
    );
    server.close();
}

#[test]
fn server_rejects_changed_client_finished() {
    let (mut server, _, mut finished) = server_exchange();
    *finished.last_mut().unwrap() ^= 1;
    assert!(server.client_finished(&finished).is_err());
    assert_eq!(server.as_ref().phase(), Phase::TlsClosed);
    assert!(server.as_ref().traffic().server().is_empty());
    server.close();
}

#[test]
fn rust_peer_follows_key_updates_and_phase_wrap() {
    use vesper_warp_crypto::TAG_LEN;
    const RETIRE_NS: u64 = 1_000_000;
    const SHORT_HEADER: u8 = 0x40;
    const KEY_PHASE: u8 = 0x04;
    const PN_OFFSET: usize = 1; // no destination CID
    const ROUNDS: u8 = 3;
    const DATA: &[u8] = b"phase check";
    let (mut client, mut server, flight) = exchange();
    let reply = client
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
    let mut keys = client.one_rtt(1, RETIRE_NS).unwrap();
    assert!(client.one_rtt(1, RETIRE_NS).is_err());
    server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    let mut peer = server.keys[Space::Data.index()]
        .take()
        .unwrap()
        .into_one_rtt(RETIRE_NS)
        .unwrap();
    for generation in 0..ROUNDS {
        let pn = u64::from(generation);
        let mut request = vec![
            SHORT_HEADER
                | if port::data_send_phase(&keys) {
                    KEY_PHASE
                } else {
                    0
                },
            generation,
        ];
        request.extend_from_slice(DATA);
        request.extend_from_slice(&[0; TAG_LEN]);
        port::seal_data(
            &mut keys,
            pn,
            &mut request,
            PN_OFFSET as u64,
            DATA.len() as u64,
        )
        .unwrap();
        let opened = peer
            .open_packet(&mut request, PN_OFFSET, pn, |_| Some(pn))
            .unwrap();
        assert_eq!(opened.generation, pn);
        assert_eq!(
            &request[opened.header_len..opened.header_len + opened.payload_len],
            DATA
        );

        let mut reply = vec![
            SHORT_HEADER | if peer.send_key_phase() { KEY_PHASE } else { 0 },
            generation,
        ];
        reply.extend_from_slice(DATA);
        reply.extend_from_slice(&[0; TAG_LEN]);
        let ticket = peer.ticket(pn).unwrap();
        peer.seal(ticket, &mut reply, PN_OFFSET, DATA.len())
            .unwrap();
        let header = port::peek_data(&keys, &mut reply, PN_OFFSET as u64)
            .unwrap()
            .to_value();
        assert_eq!(header.truncated_pn, pn);
        let opened = port::open_data(&mut keys, pn, &mut reply, PN_OFFSET as u64, pn)
            .unwrap()
            .to_value();
        assert_eq!(opened.generation, pn);
        let start = opened.header_len as usize;
        assert_eq!(&reply[start..start + opened.payload_len as usize], DATA);
        assert!(!port::update_allowed(&client, &keys));
        port::data_acked(&mut keys, pn);
        if generation == 0 {
            assert!(port::update_keys(&client, &mut keys).is_err());
            client.confirm().unwrap();
        }
        assert!(port::update_allowed(&client, &keys));
        port::update_keys(&client, &mut keys).unwrap();
    }
    port::close_data_keys(&mut keys);
    client.close();
}

#[test]
fn empty_crypto_at_window_edge_counts_as_a_range_until_joined() {
    const CAPACITY: usize = 8;
    const MAX_RANGES: usize = 2;
    let mut reference = CryptoReassembler::new(CAPACITY, MAX_RANGES);
    let mut actual = port::Reassembler::new(CAPACITY as u64, MAX_RANGES as u64).unwrap();
    for (offset, bytes) in [
        (8, &b""[..]),
        (8, b""),
        (4, b""),
        (0, b"a"),
        (4, b"e"),
        (3, b"d"),
        (4, b""),
        (5, b""),
        (5, b"fgh"),
        (0, b"abc"),
        (16, b""),
        (8, b"ijklmnop"),
    ] {
        assert_eq!(
            reference.insert(offset, bytes),
            actual.insert(offset, bytes).map_err(compare_error)
        );
        assert_eq!(reference.buffered(), actual.as_ref().buffered());
        assert_eq!(reference.highest_end(), actual.as_ref().highest_end());
        let (mut left, mut right) = (vec![], vec![]);
        reference.read_into(&mut left);
        actual.read_into(&mut right);
        assert_eq!(left, right);
    }
    assert_eq!(reference.delivered(), 16);
}
