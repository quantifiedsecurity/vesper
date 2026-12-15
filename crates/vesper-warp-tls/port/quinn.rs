//! Compare Vesper header, CRYPTO frame and packet protection bytes against
//! an independent encoder and Quinn's QUIC v1 keys.
use std::sync::Arc;

use bytes::BytesMut;
use quinn_proto::crypto::{
    Keys, ServerConfig,
    rustls::{HandshakeData, QuicServerConfig},
};
use quinn_proto::{Side as QuinnSide, transport_parameters::TransportParameters as QuinnParams};
use vesper_warp_crypto::TAG_LEN;
use vesper_warp_tls::{ConnectionId, Side, Space, TransportParameters, varint};

use crate::{SERVER_PUBLIC, common::*, port};
use port::vesper__warp__PktType as PacketType;

const VERSION: u32 = 1;
const INITIAL: u8 = 0xc0;
const HANDSHAKE: u8 = 0xe0;
const SHORT: u8 = 0x40;
const EMPTY_TOKEN: u8 = 0;
const CRYPTO: u8 = 0x06;
const HANDSHAKE_DONE: u8 = 0x1e;
const PING: u8 = 0x01;
const PADDING: u8 = 0;
const MIN_INITIAL: usize = 1200;
const MAX_PN_BYTES: usize = size_of::<u32>();

#[path = "endpoint.rs"]
mod endpoint;

struct PlainPacket {
    wire: Vec<u8>,
    pn_offset: usize,
    header_len: usize,
    payload: Vec<u8>,
    data_start: usize,
    pn: u64,
}

impl PlainPacket {
    fn new(space: Space, dcid: &[u8], scid: &[u8], data: &[u8], pn: u64, width: usize) -> Self {
        assert!((1..=MAX_PN_BYTES).contains(&width));
        let first = match space {
            Space::Initial => INITIAL,
            Space::Handshake => HANDSHAKE,
            Space::Data => SHORT,
        };
        let mut payload = vec![];
        if space != Space::Data {
            payload.push(CRYPTO);
            assert!(varint::write(&mut payload, 0));
            assert!(varint::write(&mut payload, data.len() as u64));
        }
        let data_start = payload.len();
        payload.extend_from_slice(data);
        let mut wire = vec![first | (width - 1) as u8];
        if space == Space::Data {
            wire.extend_from_slice(dcid);
        } else {
            wire.extend_from_slice(&VERSION.to_be_bytes());
            for cid in [dcid, scid] {
                wire.push(cid.len() as u8);
                wire.extend_from_slice(cid);
            }
            if space == Space::Initial {
                wire.push(EMPTY_TOKEN);
                let overhead = wire.len() + size_of::<u16>() + width + TAG_LEN;
                payload.resize(payload.len().max(MIN_INITIAL - overhead), PADDING);
            }
            assert!(varint::write(
                &mut wire,
                (width + payload.len() + TAG_LEN) as u64
            ));
        }
        let pn_offset = wire.len();
        let pn_bytes = pn.to_be_bytes();
        wire.extend_from_slice(&pn_bytes[pn_bytes.len() - width..]);
        let header_len = wire.len();
        wire.extend_from_slice(&payload);
        wire.resize(wire.len() + TAG_LEN, 0);

        let (ty, pad_to) = match space {
            Space::Initial => (PacketType::Initial, MIN_INITIAL),
            Space::Handshake => (PacketType::Handshake, 0),
            Space::Data => (PacketType::OneRtt, 0),
        };
        let mut actual = vec![0; wire.len()];
        let info = port::plain_packet(
            ty,
            dcid,
            scid,
            &[],
            data,
            pn,
            width as u64,
            0,
            pad_to as u64,
            &mut actual,
        )
        .unwrap();
        assert_eq!(info.pn_offset as usize, pn_offset);
        assert_eq!(info.header_len as usize, header_len);
        assert_eq!(info.payload_len as usize, payload.len());
        assert_eq!(info.data_start as usize, data_start);
        assert_eq!(info.packet_len as usize, wire.len());
        assert_eq!(actual, wire);

        Self {
            wire: actual,
            pn_offset,
            header_len,
            payload,
            data_start,
            pn,
        }
    }

    fn seal(&self, secret: &[u8]) -> Vec<u8> {
        let mut sealer = port::packet_sealer(1);
        let mut wire = self.wire.clone();
        let len = port::seal_packet(
            &mut sealer,
            secret,
            self.pn,
            &mut wire,
            self.pn_offset as u64,
            self.payload.len() as u64,
        )
        .unwrap();
        assert_eq!(len as usize, wire.len());
        wire
    }
}

// Each direction sends exactly one packet in each packet number space.
// The keys change with each space, so the packet number always starts at 0.
fn transfer(space: Space, from: Side, keys: &Keys, secret: &[u8], data: &[u8]) -> Vec<u8> {
    compare_packet(space, from, keys, secret, data, 0, MAX_PN_BYTES)
}

fn compare_packet(
    space: Space,
    from: Side,
    keys: &Keys,
    secret: &[u8],
    data: &[u8],
    pn: u64,
    width: usize,
) -> Vec<u8> {
    let (packet, header, dcid, scid) = match from {
        Side::Client => (
            &keys.packet.remote,
            &keys.header.remote,
            if space == Space::Initial {
                ODCID
            } else {
                SERVER_SCID
            },
            CLIENT_SCID,
        ),
        Side::Server => (
            &keys.packet.local,
            &keys.header.local,
            CLIENT_SCID,
            SERVER_SCID,
        ),
    };
    let plain = PlainPacket::new(space, dcid, scid, data, pn, width);
    let mut wire = plain.seal(secret);
    let PlainPacket {
        wire: mut reference,
        pn_offset,
        header_len,
        payload,
        data_start,
        ..
    } = plain;
    assert_eq!(packet.tag_len(), TAG_LEN);
    packet.encrypt(pn, &mut reference, header_len);
    header.encrypt(pn_offset, &mut reference);
    assert_eq!(wire, reference, "{space:?} from {from:?}");

    // Feed only authenticated plaintext into the receiving TLS driver.
    let received = match from {
        Side::Client => {
            header.decrypt(pn_offset, &mut wire);
            let mut encrypted = BytesMut::from(&wire[header_len..]);
            packet
                .decrypt(pn, &wire[..header_len], &mut encrypted)
                .unwrap();
            encrypted.to_vec()
        }
        Side::Server => {
            let mut opener = port::packet_opener();
            let mut damaged = reference.clone();
            *damaged.last_mut().unwrap() ^= 1;
            let before = damaged.clone();
            assert!(
                port::open_packet(&mut opener, secret, pn, &mut damaged, pn_offset as u64).is_err()
            );
            assert_eq!(damaged, before, "rejected ciphertext must be restored");
            let opened =
                port::open_packet(&mut opener, secret, pn, &mut reference, pn_offset as u64)
                    .unwrap();
            assert_eq!(opened.packet_number, pn);
            assert_eq!(opened.header_len as usize, header_len);
            assert_eq!(opened.payload_len as usize, payload.len());
            reference[header_len..header_len + payload.len()].to_vec()
        }
    };
    assert_eq!(received, payload);
    received[data_start..data_start + data.len()].to_vec()
}

#[test]
fn deterministic_initial_packets_cover_every_packet_number_width() {
    let config = QuicServerConfig::try_from(server_setup().config().clone()).unwrap();
    let initial = config
        .initial_keys(VERSION, &quinn_proto::ConnectionId::new(ODCID))
        .unwrap();
    let secrets = port::initial_keys(ODCID).unwrap();
    // The first bytes of the RFC 9001 Appendix A.2 and A.3 CRYPTO streams.
    let client = [0x01, 0, 0, 0xed, 3, 3];
    let server = [0x02, 0, 0, 0x56, 3, 3];
    for (side, secret, prefix) in [
        (Side::Client, secrets.as_ref().client().to_vec(), client),
        (Side::Server, secrets.as_ref().server().to_vec(), server),
    ] {
        for (width, pn) in [
            (1, 0x25),
            (2, 0x1234),
            (3, 0x123456),
            (4, varint::VARINT_MAX),
        ] {
            let received =
                compare_packet(Space::Initial, side, &initial, &secret, &prefix, pn, width);
            assert_eq!(received, prefix);
        }
    }
}

#[test]
fn quinn_session_and_vesper_client_exchange_protected_flights() {
    let config = QuicServerConfig::try_from(server_setup().config().clone()).unwrap();
    let initial = config
        .initial_keys(VERSION, &quinn_proto::ConnectionId::new(ODCID))
        .unwrap();
    let secrets = port::initial_keys(ODCID).unwrap();
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    };
    let bytes = params.encode(Side::Server).unwrap();
    // Quinn decodes from the receiving endpoint's perspective.
    let server_params = QuinnParams::read(QuinnSide::Client, &mut bytes.as_slice()).unwrap();
    let mut peer = Arc::new(config).start_session(VERSION, &server_params);
    let mut hello = vec![];
    let client_bytes = client_params().encode(Side::Client).unwrap();
    let mut client =
        port::QuicTls::client(SERVER_NAME.as_bytes(), ALPN, &client_bytes, &mut hello).unwrap();
    let hello = transfer(
        Space::Initial,
        Side::Client,
        &initial,
        &secrets.as_ref().client().to_vec(),
        &hello,
    );
    assert!(peer.read_handshake(&hello).unwrap());
    let info = peer
        .handshake_data()
        .unwrap()
        .downcast::<HandshakeData>()
        .unwrap();
    assert_eq!(info.protocol.as_deref(), Some(ALPN));
    assert_eq!(info.server_name.as_deref(), Some(SERVER_NAME));
    let mut seen = vec![];
    peer.transport_parameters()
        .unwrap()
        .unwrap()
        .write(&mut seen);
    assert_eq!(
        TransportParameters::decode(&seen, Side::Client).unwrap(),
        client_params()
    );

    let mut response = vec![];
    let handshake = peer.write_handshake(&mut response).unwrap();
    let response = transfer(
        Space::Initial,
        Side::Server,
        &initial,
        &secrets.as_ref().server().to_vec(),
        &response,
    );
    client.server_hello(&response).unwrap();
    let mut flight = vec![];
    let data = peer.write_handshake(&mut flight).unwrap();
    let flight = transfer(
        Space::Handshake,
        Side::Server,
        &handshake,
        &client.as_ref().hs().server().to_vec(),
        &flight,
    );
    let finished = client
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
    assert_eq!(
        TransportParameters::decode(&client.as_ref().peer_params().to_vec(), Side::Server).unwrap(),
        params
    );
    let finished = transfer(
        Space::Handshake,
        Side::Client,
        &handshake,
        &client.as_ref().hs().client().to_vec(),
        &finished,
    );
    peer.read_handshake(&finished).unwrap();
    assert!(!peer.is_handshaking());

    let done = transfer(
        Space::Data,
        Side::Server,
        &data,
        &client.as_ref().traffic().server().to_vec(),
        &[HANDSHAKE_DONE],
    );
    assert_eq!(done, [HANDSHAKE_DONE]);
    client.confirm().unwrap();
    assert_eq!(client.as_ref().phase(), port::Phase::Confirmed);
    let ping = transfer(
        Space::Data,
        Side::Client,
        &data,
        &client.as_ref().traffic().client().to_vec(),
        &[PING],
    );
    assert_eq!(ping, [PING]);
    client.close();
}

// Drive two Vesper peers without reading any private TLS state. Use a
// different packet number in each direction to catch dispatch mistakes.
fn protected_handshake(
    sender: &port::QuicTls,
    receiver: &port::QuicTls,
    dcid: &[u8],
    scid: &[u8],
    pn: u64,
    data: &[u8],
) -> Vec<u8> {
    let packet = PlainPacket::new(Space::Handshake, dcid, scid, data, pn, MAX_PN_BYTES);
    let mut wire = packet.wire;
    let at = packet.pn_offset as u64;
    let mut sealer = port::packet_sealer(pn);
    sender
        .seal_handshake(&mut sealer, pn, &mut wire, at, packet.payload.len() as u64)
        .unwrap();
    let hdr = receiver.peek_handshake(&mut wire, at).unwrap();
    assert_eq!(hdr.truncated_pn, pn);
    let mut opener = port::packet_opener();
    let opened = receiver
        .open_handshake(&mut opener, pn, &mut wire, at)
        .unwrap();
    assert_eq!(opened.header_len as usize, packet.header_len);
    let start = packet.header_len + packet.data_start;
    wire[start..start + data.len()].to_vec()
}

#[test]
fn native_peers_gate_parameters_and_discard_handshake_keys() {
    const ED_PUBLIC: &[u8] = &[
        31, 210, 49, 111, 52, 56, 122, 127, 223, 186, 218, 139, 113, 232, 38, 204, 124, 205, 93,
        232, 148, 54, 247, 6, 198, 41, 6, 166, 94, 113, 86, 229,
    ];
    let mut hello = vec![];
    let client_bytes = client_params().encode(Side::Client).unwrap();
    let mut client =
        port::QuicTls::client(SERVER_NAME.as_bytes(), ALPN, &client_bytes, &mut hello).unwrap();
    let server_bytes = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let mut server = port::QuicTls::server(
        &hello,
        ALPN,
        &server_bytes,
        CLIENT_SCID,
        crate::ED_CERT,
        crate::TEST_SEED,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    assert!(server.peer_parameters().is_err());
    assert!(client.peer_parameters().is_err());
    client.server_hello(&initial).unwrap();
    let flight = protected_handshake(&server, &client, CLIENT_SCID, SERVER_SCID, 1, &flight);
    let finished = client
        .server_flight(
            &flight,
            crate::ED_CERT,
            ED_PUBLIC,
            SERVER_SCID,
            ODCID,
            false,
            &[],
        )
        .unwrap();
    assert_eq!(client.peer_parameters().unwrap(), server_bytes);
    let finished = protected_handshake(&client, &server, SERVER_SCID, CLIENT_SCID, 2, &finished);
    server.client_finished(&finished).unwrap();
    assert_eq!(server.peer_parameters().unwrap(), client_bytes);
    client.confirm().unwrap();
    for peer in [&mut client, &mut server] {
        assert_eq!(peer.phase(), port::Phase::Confirmed);
        assert!(matches!(
            peer.peek_handshake(&mut [], 0),
            Err(port::QuicTlsPeekHandshakeError::HandshakeError(
                port::HandshakeError::WrongPhase
            ))
        ));
        peer.close();
        assert!(peer.peer_parameters().is_err());
    }
}
