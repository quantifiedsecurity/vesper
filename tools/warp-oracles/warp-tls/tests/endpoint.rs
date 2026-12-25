//! Exchange in-memory and live datagrams with a real Quinn endpoint. The test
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
use crate::{Cipher, SERVER_PUBLIC, common::*, port};

#[cfg(target_os = "linux")]
#[path = "udp.rs"]
mod udp;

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

#[test]
fn malformed_rustls_parameters_close_the_scheduled_channel() {
    use super::CRYPTO;
    use vesper_warp_tls::{
        ConnectionId, TransportParameters,
        params::{CidExpectations, id},
        rustls::quic,
        varint,
    };

    const RX_NS: u64 = 1;
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    };
    let good = params.encode(Side::Server).unwrap();
    let append = |id, value| {
        let mut bytes = good.clone();
        assert!(varint::write(&mut bytes, id));
        assert!(varint::write(&mut bytes, 1));
        bytes.push(value);
        bytes
    };
    let wrong_dcid = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(CLIENT_SCID).unwrap()),
        ..server_params()
    };
    let observed = CidExpectations {
        peer_initial_scid: SERVER_SCID,
        original_dcid: Some(ODCID),
        retry_scid: None,
    };
    for raw in [
        good[..good.len() - 1].to_vec(),
        append(id::INITIAL_MAX_DATA, 1),
        append(id::ACTIVE_CONNECTION_ID_LIMIT, 0),
        client_params().encode(Side::Client).unwrap(),
        vec![0xff; 9],
        wrong_dcid.encode(Side::Server).unwrap(),
    ] {
        let expected = TransportParameters::decode(&raw, Side::Server)
            .and_then(|p| p.authenticate_cids(Side::Server, &observed))
            .unwrap_err();
        let mut server =
            quic::ServerConnection::new(server_setup().config().clone(), quic::Version::V1, raw)
                .unwrap();
        let mut hello = vec![];
        let mut client = port::QuicTls::client(
            SERVER_NAME.as_bytes(),
            ALPN,
            &client_params().encode(Side::Client).unwrap(),
            &mut hello,
        )
        .unwrap();
        let mut path = port::channel_new(
            &client,
            ODCID,
            CLIENT_SCID,
            MIN_INITIAL as u64,
            INITIAL_RTT_NS,
            HISTORY,
        )
        .unwrap();
        let mut packet = [0; MIN_INITIAL];
        assert_eq!(
            port::channel_send(&mut path, &client, 0, &mut packet).unwrap(),
            MIN_INITIAL as u64
        );
        server
            .read_hs_in_space(&hello, vesper_warp_tls::rustls::quic::Space::Initial)
            .unwrap();
        for space in [Space::Initial, Space::Handshake] {
            let mut bytes = vec![];
            assert!(server.write_hs(&mut bytes).is_some());
            let secret = if space == Space::Initial {
                port::initial_keys(ODCID)
                    .unwrap()
                    .as_ref()
                    .server()
                    .to_vec()
            } else {
                client.as_ref().hs().server().to_vec()
            };
            let mut wire =
                PlainPacket::new(space, CLIENT_SCID, SERVER_SCID, &bytes, 0, MAX_PN_BYTES)
                    .seal(&secret);
            assert_eq!(
                port::channel_receive(&mut path, &mut client, &mut wire, RX_NS).unwrap(),
                wire.len() as u64
            );
        }
        let error = port::channel_verify(&mut path, &mut client, TEST_CA, NOW_SECS).unwrap_err();
        let port::ChannelVerifyError::vesper__warp_2tls__params__TransportParameterError(actual) =
            error
        else {
            panic!("unexpected verification error {error:?}")
        };
        assert_eq!(crate::params::port_error(actual), expected);
        assert_eq!(
            path.as_ref().failure().phase,
            port::ConnectionPhase::Closing
        );
        let n = port::channel_send(&mut path, &client, RX_NS, &mut packet).unwrap() as usize;
        let mut peer = port::receive_space_new(PacketType::Handshake, 0).unwrap();
        port::receive_long(
            &mut peer,
            &client.as_ref().hs().client().to_vec(),
            &mut packet[..n],
            SERVER_SCID,
            RX_NS,
        )
        .unwrap();
        let close = peer.as_ref().peer_close().unwrap();
        assert_eq!(close.code, expected.quic_error_code());
        assert!(!close.application);
        assert_eq!(close.frame_type, u64::from(CRYPTO));
        client.close();
    }
}

fn connected_keys() -> (DataKeys, DataKeys, port::vesper__warp_2tls__route__Route) {
    connected_keys_with(Cipher::Aes256Gcm)
}

fn connected_keys_with(
    cipher: Cipher,
) -> (DataKeys, DataKeys, port::vesper__warp_2tls__route__Route) {
    use vesper_warp_tls::{ConnectionId, TransportParameters};
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap();
    let mut prefs = port::Preferences::new();
    assert!(prefs.protocol(ALPN).unwrap());
    assert!(prefs.cipher(cipher).unwrap());
    let mut chain = port::ServerChain::new();
    assert!(
        chain
            .add(include_bytes!(
                "../../vesper-warp-tls/tests/fixtures/p384-chained.der"
            ))
            .unwrap()
    );
    assert!(
        chain
            .add(include_bytes!(
                "../../vesper-warp-tls/tests/fixtures/issuer.der"
            ))
            .unwrap()
    );
    let mut hello = vec![];
    let mut client = port::QuicTls::negotiate_client(
        &prefs,
        SERVER_NAME.as_bytes(),
        &client_params().encode(Side::Client).unwrap(),
        &mut hello,
    )
    .unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let mut server = port::QuicTls::negotiate_server(
        &prefs,
        &hello,
        &params,
        CLIENT_SCID,
        &chain,
        port::ServerSignature::EcdsaP384,
        crate::P384_TEST_KEY,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    client.server_hello(&initial).unwrap();
    let reply = client
        .verified_server_flight(
            &flight,
            crate::RSA_ROOT,
            NOW_SECS,
            SERVER_SCID,
            ODCID,
            false,
            &[],
        )
        .unwrap();
    server.client_finished(&reply).unwrap();
    client.confirm().unwrap();
    let pair = (
        client.one_rtt(1, RETIRE_NS).unwrap(),
        server.one_rtt(1, RETIRE_NS).unwrap(),
        client
            .route(
                &client_params().encode(Side::Client).unwrap(),
                ORIGINAL_PATH,
            )
            .unwrap(),
    );
    client.close();
    server.close();
    pair
}

fn raw(responder: port::Responder) -> port::RawPath {
    const CAPACITY: u64 = 2;
    const MAX_LEAD_NS: u64 = INITIAL_RTT_NS;
    port::raw_new(
        responder,
        MIN_INITIAL as u64,
        ACK_DELAY_NS,
        ACK_DELAY_EXPONENT,
        ACK_DELAY_EXPONENT,
        INITIAL_RTT_NS,
        HISTORY,
        CAPACITY,
        MAX_LEAD_NS,
        0,
    )
    .unwrap()
}

fn raw_packet(raw: &mut port::RawPath, keys: &mut DataKeys, cid: &[u8], now: u64) -> Vec<u8> {
    let mut buf = vec![0; MIN_INITIAL];
    let n = port::raw_send(raw, keys, cid, now, &mut buf).unwrap();
    buf.truncate(n as usize);
    buf
}

#[cfg(target_os = "linux")]
#[test]
fn warmed_raw_endpoint_allocation_count() {
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        measured_exchange(cipher);
    }
}

#[cfg(target_os = "linux")]
fn measured_exchange(cipher: Cipher) {
    use crate::allocation::measure;
    const DATA: &[u8] = &[0x5a; 512];
    const WARMUP: u64 = 100;
    const ROUNDS: u64 = 1_200;
    const STEP_NS: u64 = 10_000_000;
    let (mut client, mut server, _) = connected_keys_with(cipher);
    let (mut tx, allocations) = measure(|| raw(port::Responder::Discard));
    assert!(allocations > 0, "native allocator probe failed");
    let mut rx = raw(port::Responder::Echo);
    let mut wire = [0; MIN_INITIAL];
    let mut now = 0;
    // crypto-sys boxes one AEAD per operation and one AES block key
    // for header protection. ChaCha masks use the stack.
    const AEAD_HANDLES: u64 = 1;
    let allocation_limit = AEAD_HANDLES + u64::from(cipher != Cipher::ChaCha20Poly1305);
    for i in 0..WARMUP + ROUNDS {
        let offset = i * DATA.len() as u64;
        let (ok, offered) = measure(|| port::raw_offer(&mut tx, STREAM_ID, offset, false, DATA));
        assert!(ok.unwrap());
        let (n, request) =
            measure(|| port::raw_send(&mut tx, &mut client, SERVER_SCID, now, &mut wire));
        now += STEP_NS;
        let packet = &mut wire[..n.unwrap() as usize];
        let (result, received) =
            measure(|| port::raw_open(&mut rx, &mut server, packet, SERVER_SCID, now));
        result.unwrap();
        let (n, response) =
            measure(|| port::raw_send(&mut rx, &mut server, CLIENT_SCID, now, &mut wire));
        now += STEP_NS;
        let packet = &mut wire[..n.unwrap() as usize];
        let (result, echoed) =
            measure(|| port::raw_open(&mut tx, &mut client, packet, CLIENT_SCID, now));
        result.unwrap();
        let (n, ack) =
            measure(|| port::raw_send(&mut tx, &mut client, SERVER_SCID, now, &mut wire));
        now += STEP_NS;
        let packet = &mut wire[..n.unwrap() as usize];
        let (result, settled) =
            measure(|| port::raw_open(&mut rx, &mut server, packet, SERVER_SCID, now));
        result.unwrap();
        if i >= WARMUP {
            assert_eq!(offered, 0);
            for (operation, count) in [
                ("request", request),
                ("receive", received),
                ("echo", response),
                ("receive echo", echoed),
                ("ACK", ack),
                ("settle", settled),
            ] {
                assert!(
                    count <= allocation_limit,
                    "{cipher:?} {operation} allocated {count} times"
                );
            }
        }
    }
    assert_eq!(tx.as_ref().report().stream_frames, WARMUP + ROUNDS);
    assert_eq!(rx.as_ref().report().acked, WARMUP + ROUNDS);
}

#[test]
fn raw_echo_and_ack_retire_only_ack_eliciting_packets() {
    const STREAM: u64 = 12;
    const OFFSET: u64 = 4096;
    const DATA: &[u8] = b"raw echo";
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Echo);
    assert!(port::raw_offer(&mut tx, STREAM, OFFSET, true, DATA).unwrap());
    assert!(port::raw_send(&mut tx, &mut client, SERVER_SCID, 0, &mut []).is_err());
    assert_eq!(tx.as_ref().queued(), 1);
    let mut request = raw_packet(&mut tx, &mut client, SERVER_SCID, 0);
    let mut damaged = request.clone();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(port::raw_open(&mut rx, &mut server, &mut damaged, SERVER_SCID, 1).is_err());
    assert_eq!(rx.as_ref().report().stream_frames, 0);
    assert_eq!(rx.as_ref().queued(), 0);
    let mut duplicate = request.clone();
    let got = port::raw_open(&mut rx, &mut server, &mut request, SERVER_SCID, 1).unwrap();
    assert_eq!(got.packet_number, 0);
    assert!(port::raw_open(&mut rx, &mut server, &mut duplicate, SERVER_SCID, 1).is_err());
    assert_eq!(rx.as_ref().report().echoed_bytes, DATA.len() as u64);
    let mut response = raw_packet(&mut rx, &mut server, CLIENT_SCID, 1);
    let echo = port::raw_open(&mut tx, &mut client, &mut response, CLIENT_SCID, 2).unwrap();
    let data = &response[echo.header_len as usize..][..echo.payload_len as usize];
    // The echoed STREAM, including ID, offset, length and FIN, follows the ACK.
    let original = &request[got.header_len as usize..][..got.payload_len as usize];
    assert!(data.len() > original.len() && data.ends_with(original));
    assert_eq!(tx.as_ref().report().received_bytes, DATA.len() as u64);
    assert_eq!(tx.as_ref().report().acked, 1);
    let mut ack = raw_packet(&mut tx, &mut client, SERVER_SCID, 2);
    port::raw_open(&mut rx, &mut server, &mut ack, SERVER_SCID, 3).unwrap();
    assert!(raw_packet(&mut rx, &mut server, CLIENT_SCID, 3).is_empty());
    assert_eq!(tx.as_ref().report().ack_only, 1);
    assert_eq!(rx.as_ref().report().ack_only, 0);
    for path in [&tx, &rx] {
        let stats = path.as_ref().report();
        assert_eq!(stats.parked, 1);
        assert_eq!(stats.acked, 1);
        assert_eq!(stats.lost, 0);
        let bbr = port::raw_stats(path, 3).get().unwrap();
        assert_eq!(bbr.inflight, 0);
        assert!(bbr.delivered > 0);
    }
}

#[test]
fn raw_custom_dispatch_empty_implicit_fin_and_bounded_writes() {
    const PING: u8 = 1;
    const STREAM_FIN: u8 = 0x09;
    const ID: u8 = 4;
    const MAX_OFFSET: u64 = (1 << 62) - 1;
    const MARKER: u8 = 0xa5;
    const PAYLOAD: &[u8] = b"response";
    let input = [PING, STREAM_FIN, ID];
    let item = port::raw_next(&input, 0).unwrap().get().unwrap();
    assert_eq!(item.start, input.len() as u64);
    assert_eq!(item.end, item.start);
    assert!(!item.has_length.get());
    assert!(item.fin.get());
    assert_eq!(item.stream_id, u64::from(ID));
    assert!(port::raw_next(&input, item.end).unwrap().get().is_none());
    assert!(port::raw_next(&input[..input.len() - 1], 0).is_err());
    let mut encoded = [MARKER; MIN_INITIAL];
    let size = port::raw_encode(&mut encoded, item.stream_id, 0, true, PAYLOAD).unwrap() as usize;
    assert!(size > PAYLOAD.len());
    let mut short = [MARKER; MIN_INITIAL];
    for len in 0..size {
        assert_eq!(
            port::raw_encode(&mut short[..len], item.stream_id, 0, true, PAYLOAD).unwrap(),
            0
        );
        assert_eq!(short, [MARKER; MIN_INITIAL]);
    }
    assert!(port::raw_encode(&mut short, item.stream_id, MAX_OFFSET, false, PAYLOAD).is_err());
    assert_eq!(short, [MARKER; MIN_INITIAL]);
    let mut tx = raw(port::Responder::Discard);
    for _ in 0..tx.as_ref().queue().len() {
        assert!(port::raw_reply(&mut tx, &encoded[..size]).unwrap());
    }
    assert!(!port::raw_reply(&mut tx, &encoded[..size]).unwrap());
}

#[test]
fn raw_custom_dispatch_preserves_overlaps_fin_and_coalesces_replies() {
    const ID: u64 = 4096;
    const OFFSET: u64 = 123;
    const DATA: &[u8] = b"custom";
    const RESPONSE: &[u8] = b"CUSTOM";
    const PING: u8 = 1;
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Discard);
    let mut frames = [0; MIN_INITIAL];
    let mut used = port::raw_encode(&mut frames, ID, OFFSET, false, DATA).unwrap() as usize;
    let end = OFFSET + DATA.len() as u64;
    used += port::raw_encode(&mut frames[used..], ID, OFFSET, false, DATA).unwrap() as usize;
    used += port::raw_encode(&mut frames[used..], ID, end, true, &[]).unwrap() as usize;
    assert!(port::raw_reply(&mut tx, &[]).is_err());
    assert!(port::raw_reply(&mut tx, &frames[..used - 1]).is_err());
    frames[used] = PING;
    assert!(port::raw_reply(&mut tx, &frames[..=used]).is_err());
    assert_eq!(tx.as_ref().queued(), 0);
    assert!(port::raw_reply(&mut tx, &frames[..used]).unwrap());
    let mut wire = raw_packet(&mut tx, &mut client, SERVER_SCID, 0);
    let got = port::raw_open(&mut rx, &mut server, &mut wire, SERVER_SCID, 1).unwrap();
    let input = &wire[got.header_len as usize..][..got.payload_len as usize];
    let mut at = 0;
    let mut produced = 0;
    for fin in [false, false, true] {
        let item = port::raw_next(input, at).unwrap().get().unwrap();
        assert_eq!(item.stream_id, ID);
        assert_eq!(item.offset, if fin { end } else { OFFSET });
        assert_eq!(item.fin.get(), fin);
        assert!(item.has_length.get());
        assert_eq!(
            &input[item.start as usize..item.end as usize],
            if fin { &[] } else { DATA }
        );
        at = item.end;
        produced += port::raw_encode(
            &mut frames[produced..],
            item.stream_id,
            item.offset,
            fin,
            if fin { &[] } else { RESPONSE },
        )
        .unwrap() as usize;
    }
    assert!(port::raw_next(input, at).unwrap().get().is_none());
    assert!(port::raw_reply(&mut rx, &frames[..produced]).unwrap());
    assert_eq!(rx.as_ref().queued(), 1);
    let mut answer = raw_packet(&mut rx, &mut server, CLIENT_SCID, 1);
    let opened = port::raw_open(&mut tx, &mut client, &mut answer, CLIENT_SCID, 2).unwrap();
    let payload = &answer[opened.header_len as usize..][..opened.payload_len as usize];
    let first = port::raw_next(payload, 0).unwrap().get().unwrap();
    assert_eq!(&payload[first.start as usize..first.end as usize], RESPONSE);
    assert_eq!(tx.as_ref().report().acked, 1);
    assert_eq!(tx.as_ref().report().stream_frames, 3);
    assert_eq!(rx.as_ref().report().echoed_bytes, 0);
    assert!(payload.ends_with(&frames[..produced]));
}

#[test]
fn raw_oversized_reply_falls_back_to_ack_only() {
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Echo);
    let data = [7u8; MIN_INITIAL];
    // Find the exact largest frame the path accepts. A response cannot
    // fit the same STREAM and an ACK under the negotiated packet budget.
    let largest = (1..=MIN_INITIAL)
        .rev()
        .find(|&len| port::raw_offer(&mut tx, STREAM_ID, 0, false, &data[..len]).is_ok_and(|ok| ok))
        .unwrap();
    assert_eq!(tx.as_ref().queued(), 1);
    let mut request = raw_packet(&mut tx, &mut client, SERVER_SCID, 0);
    port::raw_open(&mut rx, &mut server, &mut request, SERVER_SCID, 1).unwrap();
    let mut ack = raw_packet(&mut rx, &mut server, CLIENT_SCID, 1);
    port::raw_open(&mut tx, &mut client, &mut ack, CLIENT_SCID, 2).unwrap();
    assert_eq!(rx.as_ref().report().received_bytes, largest as u64);
    assert_eq!(rx.as_ref().report().oversize_replies, 1);
    assert_eq!(rx.as_ref().report().ack_only, 1);
    assert_eq!(tx.as_ref().report().received_bytes, 0);
    assert_eq!(tx.as_ref().report().acked, 1);
    assert_eq!(rx.as_ref().queued(), 0);
}

#[test]
fn raw_failed_probe_preserves_one_slot_history_and_late_ack() {
    const SINGLE: u64 = 1;
    let (mut client, mut server, _) = connected_keys();
    let mut tx = port::raw_new(
        port::Responder::Discard,
        MIN_INITIAL as u64,
        ACK_DELAY_NS,
        ACK_DELAY_EXPONENT,
        ACK_DELAY_EXPONENT,
        INITIAL_RTT_NS,
        SINGLE,
        SINGLE,
        INITIAL_RTT_NS,
        0,
    )
    .unwrap();
    let mut rx = raw(port::Responder::Discard);
    assert!(port::raw_offer(&mut tx, STREAM_ID, 0, false, b"held").unwrap());
    let mut packet = raw_packet(&mut tx, &mut client, SERVER_SCID, 0);
    port::raw_open(&mut rx, &mut server, &mut packet, SERVER_SCID, 1).unwrap();
    let mut ack = raw_packet(&mut rx, &mut server, CLIENT_SCID, 1);
    let now = port::raw_deadline(&tx);
    assert!(
        port::raw_timeout(&mut tx, &mut client, now)
            .unwrap()
            .packets
            .get()
            > 0
    );
    let mut out = [0; MIN_INITIAL];
    assert!(port::raw_send(&mut tx, &mut client, SERVER_SCID, now, &mut out).is_err());
    assert_eq!(tx.as_ref().path().next_pn(), 1);
    assert_eq!(tx.as_ref().report().parked, 1);
    assert!(port::raw_stats(&tx, now).get().unwrap().inflight > 0);
    port::raw_open(&mut tx, &mut client, &mut ack, CLIENT_SCID, now).unwrap();
    assert_eq!(tx.as_ref().report().acked, 1);
    assert_eq!(port::raw_stats(&tx, now).get().unwrap().inflight, 0);
    assert!(raw_packet(&mut tx, &mut client, SERVER_SCID, now).is_empty());
}

#[test]
fn raw_lost_echo_fires_pto_without_replaying_stream_bytes() {
    const DATA: &[u8] = b"first";
    const LOST: u8 = 1;
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Echo);
    assert!(port::raw_offer(&mut tx, STREAM_ID, 0, false, DATA).unwrap());
    let mut request = raw_packet(&mut tx, &mut client, SERVER_SCID, 0);
    port::raw_open(&mut rx, &mut server, &mut request, SERVER_SCID, 1).unwrap();
    assert!(!raw_packet(&mut rx, &mut server, CLIENT_SCID, 1).is_empty());
    // Drop the complete response, including its ACK.
    let now = port::raw_deadline(&rx);
    assert!(now > INITIAL_RTT_NS && now < u64::MAX);
    assert!(
        port::raw_timeout(&mut rx, &mut server, now)
            .unwrap()
            .packets
            .get()
            > 0
    );
    let mut probe = raw_packet(&mut rx, &mut server, CLIENT_SCID, now);
    port::raw_open(&mut tx, &mut client, &mut probe, CLIENT_SCID, now + 1).unwrap();
    assert_eq!(tx.as_ref().report().stream_frames, 0);
    let mut ack = raw_packet(&mut tx, &mut client, SERVER_SCID, now + 1);
    let end = now + 2;
    port::raw_open(&mut rx, &mut server, &mut ack, SERVER_SCID, end).unwrap();
    let report = rx.as_ref().report();
    assert_eq!(report.lost, 1);
    assert_eq!(report.parked, report.acked + report.lost);
    let events = rx.as_ref().path().recovery().state().n_events;
    assert!((0..events).any(|i| {
        let e = port::raw_event(&rx, i).unwrap();
        e.kind.get() == LOST && e.pn == 0
    }));
    let bbr = port::raw_stats(&rx, end).get().unwrap();
    assert!(bbr.lost > 0);
    assert_eq!(bbr.inflight, 0);
    assert!(raw_packet(&mut rx, &mut server, CLIENT_SCID, end).is_empty());
}

#[test]
fn raw_key_updates_require_an_ack_and_retire_on_idle_timeout() {
    const STEP_NS: u64 = 10_000_000;
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        let (mut client, mut server, _) = connected_keys_with(cipher);
        let mut tx = raw(port::Responder::Discard);
        let mut rx = raw(port::Responder::Echo);
        let mut now = 0;
        for generation in [0, 1] {
            if generation > 0 {
                port::raw_update_keys(&mut tx, &mut client).unwrap();
            }
            assert!(port::raw_update_keys(&mut tx, &mut client).is_err());
            assert!(port::raw_offer(&mut tx, STREAM_ID, generation, false, b"x").unwrap());
            let mut request = raw_packet(&mut tx, &mut client, SERVER_SCID, now);
            now += STEP_NS;
            port::raw_open(&mut rx, &mut server, &mut request, SERVER_SCID, now).unwrap();
            let mut echo = raw_packet(&mut rx, &mut server, CLIENT_SCID, now);
            now += STEP_NS;
            port::raw_open(&mut tx, &mut client, &mut echo, CLIENT_SCID, now).unwrap();
            let mut ack = raw_packet(&mut tx, &mut client, SERVER_SCID, now);
            now += STEP_NS;
            port::raw_open(&mut rx, &mut server, &mut ack, SERVER_SCID, now).unwrap();
            for keys in [&client, &server] {
                assert_eq!(keys.as_ref().state().recv_generation, generation);
                assert_eq!(keys.as_ref().sealer().generation, generation);
            }
        }
        assert_eq!(tx.as_ref().report().key_updates, 1);
        assert_eq!(rx.as_ref().report().key_updates, 0);
        for (path, keys) in [(&mut tx, &mut client), (&mut rx, &mut server)] {
            let expiry = keys.as_ref().state().previous_deadline;
            assert_eq!(port::raw_deadline(path), expiry);
            port::raw_timeout(path, keys, expiry - 1).unwrap();
            assert!(keys.as_ref().state().has_previous);
            port::raw_timeout(path, keys, expiry).unwrap();
            assert!(!keys.as_ref().state().has_previous);
            assert_eq!(port::raw_deadline(path), u64::MAX);
            port::close_data_keys(keys);
        }
    }
}

#[test]
fn shared_launch_queue_orders_owners_defers_acks_and_reclaims_stale_slots() {
    const SLOTS: u64 = 2;
    const CAPACITY: u64 = 2;
    const OTHER: &[u8] = b"peer";
    const DATA: &[u8] = &[7; 1_000];
    const NEXT: u64 = DATA.len() as u64;
    let width = CLIENT_SCID.len() as u64;
    assert_eq!(width, OTHER.len() as u64);
    assert!(port::launch_new(SLOTS, width, 0).is_err());
    let mut q = port::launch_new(SLOTS, width, CAPACITY).unwrap();
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Echo);
    let a = port::launch_register(&mut q, &mut tx, CLIENT_SCID).unwrap();
    let b = port::launch_register(&mut q, &mut rx, OTHER).unwrap();
    assert!(port::launch_offer(&mut q, &a, &mut tx, STREAM_ID, 0, false, DATA).unwrap());
    assert!(port::launch_offer(&mut q, &b, &mut rx, STREAM_ID, 0, false, DATA).unwrap());
    assert!(!port::launch_offer(&mut q, &a, &mut tx, STREAM_ID, NEXT, true, DATA).unwrap());
    assert_eq!(tx.as_ref().queued(), 1);
    assert_eq!(q.as_ref().used(), CAPACITY);
    let first = port::launch_poll(&mut q, 0).unwrap().get().unwrap();
    assert_eq!(first.owner, a);
    let mut packet = [0; MIN_INITIAL];
    let len = port::launch_send(&mut q, &a, &mut tx, &mut client, OTHER, 0, &mut packet).unwrap();
    assert!(len > 0);
    assert!(port::launch_offer(&mut q, &a, &mut tx, STREAM_ID, NEXT, true, DATA).unwrap());
    let input = &mut packet[..len as usize];
    assert_eq!(port::launch_dispatch(&q, input).unwrap().owner, b);
    assert!(port::launch_open(&mut q, &a, &mut tx, &mut client, input, 1).is_err());
    port::launch_open(&mut q, &b, &mut rx, &mut server, input, 1).unwrap();
    assert_eq!(rx.as_ref().report().refused_replies, 1);
    assert_eq!(rx.as_ref().queued(), 1);
    let second = port::launch_poll(&mut q, 1).unwrap().get().unwrap();
    assert_eq!(second.owner, b);
    let len = port::launch_send(
        &mut q,
        &b,
        &mut rx,
        &mut server,
        CLIENT_SCID,
        1,
        &mut packet,
    )
    .unwrap();
    assert!(len > 0);
    assert!(port::launch_offer(&mut q, &b, &mut rx, STREAM_ID, NEXT, true, DATA).unwrap());
    port::launch_open(
        &mut q,
        &a,
        &mut tx,
        &mut client,
        &mut packet[..len as usize],
        2,
    )
    .unwrap();
    assert_eq!(tx.as_ref().report().acked, 1);
    assert_eq!(
        port::launch_poll(&mut q, 2).unwrap().get().unwrap().owner,
        a
    );
    let due = port::raw_stats(&tx, 2).get().unwrap().next_edt_ns;
    assert!(due > 2);
    assert_eq!(
        port::launch_send(&mut q, &a, &mut tx, &mut client, OTHER, 2, &mut packet).unwrap(),
        0
    );
    assert_eq!(q.as_ref().deferred_acks(), 1);
    assert_eq!(q.as_ref().used(), CAPACITY);
    assert!(port::launch_release(&mut q, &b, &mut rx));
    assert_eq!(port::launch_deadline(&q), due);
    assert!(port::launch_poll(&mut q, due - 1).unwrap().get().is_none());
    let expired = port::launch_poll(&mut q, due).unwrap().get().unwrap();
    assert!(expired.timeout.get());
    assert_eq!(expired.owner, a);
    port::raw_timeout(&mut tx, &mut client, due).unwrap();
    let len = port::launch_send(&mut q, &a, &mut tx, &mut client, OTHER, due, &mut packet).unwrap();
    assert!(len > 0);
    port::raw_open(
        &mut rx,
        &mut server,
        &mut packet[..len as usize],
        OTHER,
        due + 1,
    )
    .unwrap();
    assert_eq!(rx.as_ref().report().acked, 1);
    assert_eq!(q.as_ref().used(), 0);
    assert_eq!(q.as_ref().refused(), 2);
    assert_eq!(q.as_ref().abandoned(), 1);
    assert_eq!(
        q.as_ref().reserved(),
        q.as_ref().abandoned() + q.as_ref().released()
    );
    assert!(port::launch_poll(&mut q, due - 1).is_err());
    assert!(port::launch_release(&mut q, &a, &mut tx));
    assert_eq!(port::launch_deadline(&q), u64::MAX);
    let mut fresh = raw(port::Responder::Discard);
    let replacement = port::launch_register(&mut q, &mut fresh, CLIENT_SCID).unwrap();
    assert_eq!(a.index, replacement.index);
    assert_ne!(a.epoch, replacement.epoch);
    assert!(port::launch_offer(&mut q, &a, &mut fresh, STREAM_ID, 0, false, DATA).is_err());
    assert!(!port::launch_release(&mut q, &a, &mut fresh));
    assert!(port::launch_release(&mut q, &replacement, &mut fresh));
    port::close_data_keys(&mut client);
    port::close_data_keys(&mut server);
}

#[test]
fn raw_bulk_stream_obeys_bbr_and_backpressures_a_full_queue() {
    const CHUNKS: u64 = 300;
    const DATA: &[u8] = &[7; 1_000];
    const MAX_STEPS: u64 = 10_000;
    const STEP_NS: u64 = 1_000_000;
    let (mut client, mut server, _) = connected_keys();
    let mut tx = raw(port::Responder::Discard);
    let mut rx = raw(port::Responder::Echo);
    const KEY_INTERVAL: u64 = 16;
    port::raw_set_key_interval(&mut tx, KEY_INTERVAL);
    port::raw_set_key_interval(&mut rx, KEY_INTERVAL);
    let mut sent = 0;
    let mut deferred = 0;
    let mut paced = 0;
    let mut now = 0;
    for _ in 0..MAX_STEPS {
        while sent < CHUNKS {
            let offset = sent * DATA.len() as u64;
            if !port::raw_offer(&mut tx, STREAM_ID, offset, false, DATA).unwrap() {
                deferred += 1;
                break;
            }
            sent += 1;
        }
        let earliest = port::raw_stats(&tx, now).get().unwrap().next_edt_ns;
        let before = tx.as_ref().report().parked;
        let mut request = raw_packet(&mut tx, &mut client, SERVER_SCID, now);
        if tx.as_ref().report().parked > before {
            assert!(now >= earliest);
            if tx.as_ref().queued() > 0 {
                let next = port::raw_stats(&tx, now).get().unwrap().next_edt_ns;
                if next > now {
                    assert!(raw_packet(&mut tx, &mut client, SERVER_SCID, now).is_empty());
                    assert_eq!(port::raw_deadline(&tx), next);
                    paced += 1;
                }
            }
        }
        now += STEP_NS;
        if !request.is_empty() {
            port::raw_open(&mut rx, &mut server, &mut request, SERVER_SCID, now).unwrap();
        }
        let mut response = raw_packet(&mut rx, &mut server, CLIENT_SCID, now);
        now += STEP_NS;
        if !response.is_empty() {
            port::raw_open(&mut tx, &mut client, &mut response, CLIENT_SCID, now).unwrap();
        }
        if tx.as_ref().report().stream_frames == CHUNKS && rx.as_ref().report().acked == CHUNKS {
            break;
        }
    }
    assert_eq!(sent, CHUNKS);
    assert!(deferred > 0 && paced > 0);
    assert!(tx.as_ref().report().key_updates + rx.as_ref().report().key_updates > 1);
    for keys in [&client, &server] {
        assert!(keys.as_ref().state().recv_generation > 1);
        assert!(keys.as_ref().sealer().generation > 1);
    }
    for path in [&tx, &rx] {
        let report = path.as_ref().report();
        assert_eq!(report.stream_frames, CHUNKS);
        assert_eq!(report.received_bytes, CHUNKS * DATA.len() as u64);
        assert_eq!(report.parked, CHUNKS);
        assert_eq!(report.acked, CHUNKS);
        assert_eq!(report.lost, 0);
        assert_eq!(path.as_ref().queued(), 0);
        let bbr = port::raw_stats(path, now).get().unwrap();
        assert!(bbr.max_bw > 0);
        assert_eq!(bbr.inflight, 0);
    }
}

fn new_mux() -> port::vesper__warp_2tls__mux__Mux {
    port::mux_new(
        MIN_INITIAL as u64,
        ACK_DELAY_NS,
        ACK_DELAY_EXPONENT,
        INITIAL_RTT_NS,
        HISTORY,
        ACK_DELAY_NS,
    )
    .unwrap()
}

#[test]
fn pending_ack_uses_spare_space_and_never_enters_the_reliable_queue() {
    const MAX_DATA: &[u8] = &[0x10, 1];
    const STREAM_TO_END: &[u8] = &[0x08, 0];
    for full in [false, true] {
        let (mut client, mut server, _) = connected_keys();
        let (mut tx, mut rx) = (new_mux(), new_mux());
        let mut wire = [0; MIN_INITIAL];
        let start = 1;
        assert!(port::mux_offer(&mut tx, MAX_DATA).unwrap());
        let n = port::mux_send(
            &mut tx,
            &mut client,
            SERVER_SCID,
            ACK_DELAY_EXPONENT,
            start,
            &mut wire,
        )
        .unwrap();
        port::mux_open(
            &mut rx,
            &mut server,
            &mut wire[..n as usize],
            SERVER_SCID,
            start,
        )
        .unwrap();
        let deadline = port::mux_deadline(&rx);
        assert!(deadline > start);
        let mut response = STREAM_TO_END.to_vec();
        if full {
            response.resize(port::mux_capacity(&rx) as usize, 1);
        }
        assert!(port::mux_offer(&mut rx, &response).unwrap());
        let mut deliver =
            |path: &mut port::vesper__warp_2tls__mux__Mux, keys: &mut DataKeys, now| {
                let n = port::mux_send(path, keys, CLIENT_SCID, ACK_DELAY_EXPONENT, now, &mut wire)
                    .unwrap();
                let opened = port::mux_open(
                    &mut tx,
                    &mut client,
                    &mut wire[..n as usize],
                    CLIENT_SCID,
                    now,
                )
                .unwrap();
                let end = (opened.header_len + opened.payload_len) as usize;
                (
                    wire[opened.header_len as usize..end].to_vec(),
                    tx.as_ref().delivered().len(),
                )
            };
        let now = if full { deadline } else { start };
        let (payload, delivered) = deliver(&mut rx, &mut server, now);
        assert_eq!(payload[0], ACK_FRAME_TYPE);
        assert_eq!(delivered, 1);
        if full {
            assert!(!payload.ends_with(&response));
            assert_eq!(deliver(&mut rx, &mut server, now).0, response);
        } else {
            assert!(payload.ends_with(&response));
        }
        let retry = port::mux_deadline(&rx);
        assert!(retry > now && retry != u64::MAX);
        port::mux_timeout(&mut rx, &mut server, retry).unwrap();
        assert_eq!(deliver(&mut rx, &mut server, retry).0, response);
        port::close_data_keys(&mut client);
        port::close_data_keys(&mut server);
    }
}

#[test]
fn idle_timeout_uses_three_pto_floor_and_only_the_first_eliciting_send() {
    let (mut keys, mut peer, _) = connected_keys();
    let mut path = new_mux();
    let mut wire = [0; MIN_INITIAL];
    let start = 1;
    assert!(port::mux_idle(&mut path, 1, 100, start));
    assert!(!port::mux_idle(&mut path, 0, 0, start));
    let expires = port::mux_deadline(&path);
    assert!(expires >= start + 3 * INITIAL_RTT_NS);
    for now in [start + 1, start + 2] {
        let n = port::mux_datagram(
            &mut path,
            &mut keys,
            SERVER_SCID,
            MIN_INITIAL as u64,
            b"data",
            now,
            &mut wire,
        )
        .unwrap();
        assert!(n > 0);
        assert_eq!(path.as_ref().life().expires_ns, expires + 1);
    }
    port::mux_timeout(&mut path, &mut keys, expires + 1).unwrap();
    assert_eq!(path.as_ref().life().phase, port::ConnectionPhase::TimedOut);
    assert_eq!(port::mux_deadline(&path), u64::MAX);
    assert_eq!(port::mux_capacity(&path), 0);
    port::close_data_keys(&mut keys);
    port::close_data_keys(&mut peer);
}

#[test]
fn close_repeats_only_after_authenticated_input_and_peer_drains_silently() {
    use port::ConnectionPhase;
    let (mut local, mut remote, _) = connected_keys();
    let (mut a, mut b) = (new_mux(), new_mux());
    let mut wire = [0; MIN_INITIAL];
    let now = 1;
    let error = 4;
    let offending_frame = 8;
    assert!(port::mux_close(&mut a, false, error, offending_frame, b"stream", now).unwrap());
    let dropped = port::mux_send(
        &mut a,
        &mut local,
        SERVER_SCID,
        ACK_DELAY_EXPONENT,
        now,
        &mut wire,
    )
    .unwrap();
    assert!(dropped > 0);
    assert_eq!(a.as_ref().life().phase, ConnectionPhase::Closing);
    assert!(
        port::mux_open(
            &mut a,
            &mut local,
            &mut wire[..dropped as usize],
            CLIENT_SCID,
            now
        )
        .is_err()
    );
    assert!(!a.as_ref().life().close_pending);
    let n = port::mux_datagram(
        &mut b,
        &mut remote,
        CLIENT_SCID,
        MIN_INITIAL as u64,
        b"late",
        now,
        &mut wire,
    )
    .unwrap();
    assert!(
        port::mux_open(
            &mut a,
            &mut local,
            &mut wire[..n as usize],
            CLIENT_SCID,
            now
        )
        .is_err()
    );
    assert!(a.as_ref().life().close_pending);
    let retry = port::mux_deadline(&a);
    assert!(retry > now);
    assert_eq!(
        port::mux_send(
            &mut a,
            &mut local,
            SERVER_SCID,
            ACK_DELAY_EXPONENT,
            retry - 1,
            &mut wire
        )
        .unwrap(),
        0
    );
    let n = port::mux_send(
        &mut a,
        &mut local,
        SERVER_SCID,
        ACK_DELAY_EXPONENT,
        retry,
        &mut wire,
    )
    .unwrap();
    assert!(n > 0);
    let opened = port::mux_open(
        &mut b,
        &mut remote,
        &mut wire[..n as usize],
        SERVER_SCID,
        retry,
    )
    .unwrap();
    assert_eq!(opened.packet_number, 1);
    let signal = b.as_ref().numbers().peer_close().unwrap();
    assert!(!signal.application);
    assert_eq!((signal.code, signal.frame_type), (error, offending_frame));
    assert_eq!(b.as_ref().life().phase, ConnectionPhase::PeerDraining);
    assert_eq!(
        port::mux_send(
            &mut b,
            &mut remote,
            CLIENT_SCID,
            ACK_DELAY_EXPONENT,
            retry,
            &mut wire
        )
        .unwrap(),
        0
    );
    let end = port::mux_deadline(&b);
    port::mux_timeout(&mut b, &mut remote, end).unwrap();
    assert_eq!(b.as_ref().life().phase, ConnectionPhase::Terminated);
    port::close_data_keys(&mut local);
    port::close_data_keys(&mut remote);
}

const ORIGINAL_PATH: u64 = 1;

#[test]
fn listener_deadlines_match_a_stable_sort_across_rearm_and_slot_reuse() {
    const SLOTS: usize = 257;
    const DISTINCT: usize = 19;
    const STRIDE: usize = 79;
    const CANCEL_INTERVAL: usize = 13;
    const REPLACE_INTERVAL: usize = 11;
    const NEVER: u64 = u64::MAX;
    const NOW: u64 = 1_000;
    let mut table =
        port::listener_new(SLOTS as u64, SLOTS as u64, size_of::<u64>() as u64).unwrap();
    let mut expected = Vec::new();
    for i in 0..SLOTS {
        let cid = (i as u64).to_le_bytes();
        let mut slot = port::listener_register(&mut table, &cid, &[]).unwrap();
        // Alternate moving across several parents and several children.
        let initial = if i.is_multiple_of(2) { 0 } else { NOW };
        port::listener_arm(&mut table, &slot, initial, false).unwrap();
        if i.is_multiple_of(REPLACE_INTERVAL) {
            assert!(port::listener_release(&mut table, &slot));
            let stale = slot;
            slot = port::listener_register(&mut table, &cid, &[]).unwrap();
            assert!(port::listener_arm(&mut table, &stale, 0, true).is_err());
        }
        if i.is_multiple_of(CANCEL_INTERVAL) {
            port::listener_arm(&mut table, &slot, NEVER, false).unwrap();
        } else {
            let deadline = 1 + (i * STRIDE % DISTINCT) as u64;
            port::listener_arm(&mut table, &slot, deadline, false).unwrap();
            expected.push((deadline, slot));
        }
    }
    expected.sort_by_key(|&(deadline, _)| deadline);
    for &(deadline, slot) in &expected {
        assert_eq!(port::listener_deadline(&table), deadline);
        let work = port::listener_poll(&mut table, NOW).unwrap().get().unwrap();
        assert_eq!(work.owner, slot);
        assert!(work.timeout.get() && !work.ready.get());
        // A busy connection can queue at most one extra turn.
        port::listener_arm(&mut table, &slot, NEVER, true).unwrap();
        port::listener_arm(&mut table, &slot, NEVER, true).unwrap();
    }
    for (_, slot) in expected {
        let work = port::listener_poll(&mut table, NOW).unwrap().get().unwrap();
        assert_eq!(work.owner, slot);
        assert!(work.ready.get() && !work.timeout.get());
    }
    assert_eq!(port::listener_deadline(&table), NEVER);
    assert!(port::listener_poll(&mut table, NOW - 1).is_err());
    assert!(
        port::listener_poll(&mut table, NOW)
            .unwrap()
            .get()
            .is_none()
    );
}

#[test]
fn listener_dispatch_distinguishes_all_cid_bytes_and_rejects_stale_slots() {
    use port::DispatchAction::{DeliverPacket, ResetCandidate};
    const MAX_CID: usize = 20;
    const SHORT_FIXED_BIT: u8 = 0x40;
    const SAMPLE_AND_NUMBER: usize = 20;
    let packet = |cid: &[u8]| {
        let mut wire = vec![SHORT_FIXED_BIT];
        wire.extend_from_slice(cid);
        wire.extend([0; SAMPLE_AND_NUMBER]);
        wire
    };
    for len in 1..=MAX_CID {
        let mut table = port::listener_new(2, 3, len as u64).unwrap();
        let first = vec![0; len];
        let mut second = first.clone();
        second[len - 1] = 1;
        let a = port::listener_register(&mut table, &second, &[]).unwrap();
        assert!(port::listener_register(&mut table, &second, &[]).is_err());
        assert!(port::listener_register(&mut table, &first, &second).is_err());
        let b = port::listener_register(&mut table, &first, &[]).unwrap();
        assert!(port::listener_register(&mut table, &vec![2; len], &[]).is_err());
        for (owner, cid) in [(a, &second), (b, &first)] {
            let dispatch = port::listener_dispatch(&table, &packet(cid)).unwrap();
            assert_eq!(dispatch.action.get(), DeliverPacket);
            assert_eq!(dispatch.owner, owner);
        }
        assert!(port::listener_release(&mut table, &b));
        assert_eq!(
            port::listener_dispatch(&table, &packet(&first))
                .unwrap()
                .action
                .get(),
            ResetCandidate
        );
        let next = port::listener_register(&mut table, &first, &[]).unwrap();
        assert_eq!(next.index, b.index);
        assert_ne!(next.epoch, b.epoch);
        assert!(!port::listener_release(&mut table, &b));
        assert!(port::listener_live(&table, &next));
        assert_eq!(
            port::listener_dispatch(&table, &packet(&second))
                .unwrap()
                .owner,
            a
        );
        assert!(port::listener_dispatch(&table, &[SHORT_FIXED_BIT]).is_err());
    }
}

#[test]
fn protected_new_token_replaces_the_previous_address_grant() {
    use port::DispatchAction::{DeliverPacket, ResetCandidate};
    const NEXT_CID: &[u8] = b"next";
    const RETIRE_ORIGINAL: &[u8] = &[0x19, 0];
    let (mut client, mut server, mut route) = connected_keys();
    let mut table = port::listener_new(2, 4, CLIENT_SCID.len() as u64).unwrap();
    let owner = port::listener_register(&mut table, CLIENT_SCID, &[]).unwrap();
    let other = port::listener_register(&mut table, NEXT_CID, &[]).unwrap();
    port::route_issue(&mut route, NEXT_CID, &[7; 16]).unwrap();
    assert!(port::listener_sync(&mut table, &owner, &route).is_err());
    let (mut tx, mut rx) = (new_mux(), new_mux());
    let mut frame = [0; MIN_INITIAL];
    let mut wire = [0; MIN_INITIAL];
    let mut original = vec![];
    for (now, cid) in [(1, CLIENT_SCID), (2, NEXT_CID)] {
        let token = port::address_token(&[7; 32], &[127, 0, 0, 1], 4433, false, &[], now).unwrap();
        let mut size = port::new_token_frame(&token, &mut frame).unwrap() as usize;
        if cid == NEXT_CID {
            assert!(port::listener_release(&mut table, &other));
            port::listener_sync(&mut table, &owner, &route).unwrap();
            frame[size..size + RETIRE_ORIGINAL.len()].copy_from_slice(RETIRE_ORIGINAL);
            size += RETIRE_ORIGINAL.len();
        }
        assert!(port::mux_offer(&mut tx, &frame[..size]).unwrap());
        let n = port::mux_send(
            &mut tx,
            &mut server,
            cid,
            ACK_DELAY_EXPONENT,
            now,
            &mut wire,
        )
        .unwrap();
        let dispatch = port::listener_dispatch(&table, &wire[..n as usize]).unwrap();
        assert_eq!(dispatch.action.get(), DeliverPacket);
        assert_eq!(dispatch.owner, owner);
        if cid == CLIENT_SCID {
            original.extend_from_slice(&wire[..n as usize]);
        }
        port::route_open(
            &mut route,
            &mut rx,
            &mut client,
            &mut wire[..n as usize],
            ORIGINAL_PATH,
            false,
            now,
        )
        .unwrap();
        assert_eq!(route.as_ref().saved_token().to_vec(), token);
    }
    port::listener_sync(&mut table, &owner, &route).unwrap();
    assert_eq!(
        port::listener_dispatch(&table, &original)
            .unwrap()
            .action
            .get(),
        ResetCandidate
    );
    port::close_data_keys(&mut client);
    port::close_data_keys(&mut server);
}

#[test]
fn retry_and_new_tokens_are_tied_to_address_kind_time_and_key() {
    use port::AddressValidateError::vesper__warp_2tls__address__AddressError as Rejected;
    use port::vesper__warp_2tls__address__AddressError as AddressError;
    const KEY: &[u8; 32] = &[7; 32];
    const PORT: u16 = 4433;
    const ISSUED: u64 = 100;
    const RETRY_AGE: u64 = 20;
    const NEW_AGE: u64 = 40;
    let validate = |key: &[u8], ip: &[u8], port, token: &[u8], at| {
        port::address_validate(key, ip, port, token, at, RETRY_AGE, NEW_AGE)
    };
    for ip in [&[192, 0, 2, 1][..], &std::net::Ipv6Addr::LOCALHOST.octets()] {
        for (retry, cid, age) in [(true, ODCID, RETRY_AGE), (false, &[][..], NEW_AGE)] {
            let token = port::address_token(KEY, ip, PORT, retry, cid, ISSUED).unwrap();
            let again = port::address_token(KEY, ip, PORT, retry, cid, ISSUED).unwrap();
            assert_ne!(token, again);
            let grant = validate(KEY, ip, PORT, &token, ISSUED + age).unwrap();
            assert_eq!(grant.as_ref().retry(), retry);
            assert_eq!(grant.as_ref().original_dcid().to_vec(), cid);
            let wrong = validate(KEY, ip, PORT + 1, &token, ISSUED).unwrap_err();
            assert_eq!(wrong, Rejected(AddressError::WrongPeerAddress));
            for at in [ISSUED - 1, ISSUED + age + 1] {
                assert_eq!(
                    validate(KEY, ip, PORT, &token, at).unwrap_err(),
                    Rejected(AddressError::ExpiredToken)
                );
            }
            assert_eq!(
                validate(&[8; 32], ip, PORT, &token, ISSUED).unwrap_err(),
                Rejected(AddressError::InvalidToken)
            );
            for i in 0..token.len() {
                let mut changed = token.clone();
                changed[i] ^= 1;
                assert_eq!(
                    validate(KEY, ip, PORT, &changed, ISSUED).unwrap_err(),
                    Rejected(AddressError::InvalidToken)
                );
            }
            let mut frame = [0; MIN_INITIAL];
            let size = if retry {
                port::retry_packet(cid, CLIENT_SCID, SERVER_SCID, &token, &mut frame).unwrap()
            } else {
                port::new_token_frame(&token, &mut frame).unwrap()
            };
            assert!(
                frame[..size as usize]
                    .windows(token.len())
                    .any(|w| w == token)
            );
            if retry {
                vesper_warp_crypto::verify_retry_integrity(cid, &frame[..size as usize]).unwrap();
            }
        }
    }
}

#[test]
fn stateless_reset_is_shorter_and_uses_truncated_hmac_sha256() {
    // RFC 4231 case 1 with the HMAC key zero-padded to 32 bytes.
    let mut key = [0; 32];
    key[..20].fill(0x0b);
    const CID: &[u8] = b"Hi There";
    const EXPECTED: &[u8] = &[
        0xb0, 0x34, 0x4c, 0x61, 0xd8, 0xdb, 0x38, 0x53, 0x5c, 0xa8, 0xaf, 0xce, 0xaf, 0x0b, 0xf1,
        0x2b,
    ];
    assert_eq!(port::reset_secret(&key, CID).unwrap(), EXPECTED);
    let mut wire = [0; MIN_INITIAL];
    for (received, expected) in [(21, 0), (22, 21), (44, 43), (1200, 43)] {
        let n = port::stateless_reset(&key, CID, received, &mut wire).unwrap() as usize;
        assert_eq!(n, expected);
        if n > 0 {
            assert_eq!(wire[0] & 0xc0, 0x40);
            assert!(wire[..n].ends_with(EXPECTED));
        }
    }
}

#[test]
fn retry_integrity_binds_original_destination_and_token() {
    let mut packet = [0; MIN_INITIAL];
    let len = port::retry_packet(ODCID, CLIENT_SCID, SERVER_SCID, b"address", &mut packet).unwrap()
        as usize;
    let retry = &mut packet[..len];
    vesper_warp_crypto::verify_retry_integrity(ODCID, retry).unwrap();
    assert!(vesper_warp_crypto::verify_retry_integrity(SERVER_SCID, retry).is_err());
    *retry.last_mut().unwrap() ^= 1;
    assert!(vesper_warp_crypto::verify_retry_integrity(ODCID, retry).is_err());
    assert!(port::retry_packet(ODCID, CLIENT_SCID, ODCID, b"address", &mut packet).is_err());
}

struct Server {
    endpoint: Endpoint,
    handle: ConnectionHandle,
    conn: Connection,
    client: SocketAddr,
    now: Instant,
}

impl Server {
    fn accept(initial: &[u8]) -> Self {
        Self::accept_from(initial, CLIENT_ADDR.parse().unwrap())
    }

    fn accept_from(initial: &[u8], client: SocketAddr) -> Self {
        let now = Instant::now();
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
        self.deliver_packet(packet);
        assert!(!self.conn.is_closed());
    }

    fn deliver_packet(&mut self, packet: &[u8]) {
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
    }

    fn drain(&mut self, packets: &mut Vec<Packet>) {
        self.drain_through(packets, |bytes| BytesMut::from(bytes));
    }

    fn drain_through(&mut self, packets: &mut Vec<Packet>, transmit: impl Fn(&[u8]) -> BytesMut) {
        while let Some(event) = self.conn.poll_endpoint_events() {
            if let Some(response) = self.endpoint.handle_event(self.handle, event) {
                self.conn.handle_event(response);
            }
        }
        let mut buf = vec![];
        while let Some(tx) = self.conn.poll_transmit(self.now, 1, &mut buf) {
            assert_eq!(tx.destination, self.client);
            let mut datagram = transmit(&buf[..tx.size]);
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
