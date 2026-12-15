//! Native TLS records over arbitrary TCP boundaries, driven by a rustls peer.
extern crate vesper_crypto_sys;

mod peer;
use peer::{HOST, Peer, peer};
use rcgen::{PKCS_ECDSA_P256_SHA256, PKCS_ED25519};
use rustls::ServerConnection;
use std::io::{Read, Write};
use tls::{TlsClient, TlsError};

const H2: &[u8] = b"h2";
const RECORD_BYTES: usize = 16384;

#[test]
fn broker_chain_requires_matching_identity_time_and_anchor() {
    use peer::VALID_TIME;
    const BEFORE_VALIDITY: u64 = 1_500_000_000;
    const AFTER_VALIDITY: u64 = 2_000_000_000;
    for algorithm in [&PKCS_ED25519, &PKCS_ECDSA_P256_SHA256] {
        let (_, other) = peer::chain(algorithm);
        for (name, time, wrong_root, valid) in [
            (HOST, VALID_TIME, false, true),
            ("127.0.0.1", VALID_TIME, false, true),
            ("127.0.0.2", VALID_TIME, false, false),
            ("wrong.example", VALID_TIME, false, false),
            (HOST, VALID_TIME, true, false),
            (HOST, BEFORE_VALIDITY, false, false),
            (HOST, AFTER_VALIDITY, false, false),
        ] {
            let (mut server, anchor) = peer::chain(algorithm);
            let ca = if wrong_root { &other } else { &anchor };
            let mut trust = tls::trust_store_new(false);
            assert!(tls::trust_store_anchor(&mut trust, ca.der()));
            let mut client =
                tls::tls_client_trusted(name.as_bytes(), &[], &mut trust, time).unwrap();
            deliver(&mut server, &mut client);
            let reply = flight(&mut server);
            let result = reply.chunks(17).try_for_each(|chunk| {
                tls::tls_feed(&mut client, chunk).map(|data| assert!(data.is_empty()))
            });
            if valid {
                result.unwrap();
                assert!(tls::tls_connected(&client));
                deliver(&mut server, &mut client);
                assert!(!server.is_handshaking());
                assert_eq!(server.server_name(), (name == HOST).then_some(HOST));
            } else {
                assert_eq!(
                    result,
                    Err(TlsError::CertificateMismatch),
                    "{name} at {time}"
                );
                assert!(tls::tls_closed(&client));
                assert!(tls::tls_drain(&mut client).is_empty());
            }
        }
    }
}

fn deliver(server: &mut ServerConnection, client: &mut TlsClient) -> bool {
    let bytes = tls::tls_drain(client);
    let mut remaining = bytes.as_slice();
    let mut closed = false;
    while !remaining.is_empty() {
        assert_ne!(server.read_tls(&mut remaining).unwrap(), 0);
        closed = server.process_new_packets().unwrap().peer_has_closed();
    }
    closed
}

fn flight(server: &mut ServerConnection) -> Vec<u8> {
    let mut wire = Vec::new();
    while server.wants_write() {
        server.write_tls(&mut wire).unwrap();
    }
    wire
}

fn handshake(peer: &mut Peer, alpn: &[u8], split: usize) -> TlsClient {
    let mut client = tls::tls_client(HOST.as_bytes(), alpn, &peer.der, &peer.public).unwrap();
    assert_eq!(
        tls::tls_send(&mut client, b"early"),
        Err(TlsError::WrongTlsPhase)
    );
    deliver(&mut peer.server, &mut client);
    let wire = flight(&mut peer.server);
    assert!(!wire.is_empty());
    for part in wire.chunks(split) {
        assert!(tls::tls_feed(&mut client, part).unwrap().is_empty());
    }
    assert!(tls::tls_connected(&client));
    deliver(&mut peer.server, &mut client);
    assert!(!peer.server.is_handshaking());
    assert_eq!(peer.server.server_name(), Some(HOST));
    assert_eq!(peer.server.alpn_protocol().unwrap_or_default(), alpn);
    let tickets = flight(&mut peer.server);
    assert!(tls::tls_feed(&mut client, &tickets).unwrap().is_empty());
    client
}

#[test]
fn stream_tls_matches_rustls_for_both_signature_schemes() {
    for algorithm in [&PKCS_ED25519, &PKCS_ECDSA_P256_SHA256] {
        for alpn in [H2, &[]] {
            let mut peer = peer(algorithm, alpn);
            let mut client = handshake(&mut peer, alpn, 1);
            let payload: Vec<_> = (0..RECORD_BYTES * 2 + 7).map(|i| i as u8).collect();
            tls::tls_send(&mut client, &payload).unwrap();
            deliver(&mut peer.server, &mut client);
            let mut read = vec![0; payload.len()];
            peer.server.reader().read_exact(&mut read).unwrap();
            assert_eq!(read, payload);
            peer.server.refresh_traffic_keys().unwrap();
            peer.server.writer().write_all(&payload).unwrap();
            let mut plain = Vec::new();
            for part in flight(&mut peer.server).chunks(173) {
                plain.extend(tls::tls_feed(&mut client, part).unwrap());
            }
            assert_eq!(plain, payload);
            tls::tls_send(&mut client, b"updated").unwrap();
            deliver(&mut peer.server, &mut client);
            let mut updated = [0; b"updated".len()];
            peer.server.reader().read_exact(&mut updated).unwrap();
            assert_eq!(&updated, b"updated");
            peer.server.send_close_notify();
            let close = flight(&mut peer.server);
            assert!(tls::tls_feed(&mut client, &close).unwrap().is_empty());
            assert!(tls::tls_closed(&client));
            assert!(deliver(&mut peer.server, &mut client));
        }
    }
}

#[test]
fn corrupted_records_and_incorrect_pins_abort_the_connection() {
    for (wrong_cert, wrong_key) in [(true, false), (false, true), (false, false)] {
        let mut peer = peer(&PKCS_ECDSA_P256_SHA256, H2);
        if wrong_cert {
            peer.der[0] ^= 1;
        }
        if wrong_key {
            peer.public[0] ^= 1;
        }
        let mut client = tls::tls_client(HOST.as_bytes(), H2, &peer.der, &peer.public).unwrap();
        deliver(&mut peer.server, &mut client);
        let mut wire = flight(&mut peer.server);
        if !wrong_cert && !wrong_key {
            *wire.last_mut().unwrap() ^= 1;
        }
        assert!(tls::tls_feed(&mut client, &wire).is_err());
        assert!(tls::tls_closed(&client));
        assert!(tls::tls_drain(&mut client).is_empty());
        assert!(tls::tls_send(&mut client, b"late").is_err());
    }
}

#[test]
fn exhausted_record_key_cannot_publish_plaintext() {
    let mut peer = peer(&PKCS_ED25519, &[]);
    let client = handshake(&mut peer, &[], 4096);
    let mut state = client.decode();
    state.send.number = u64::MAX;
    let mut exhausted = TlsClient::encode(&state);
    assert_eq!(
        tls::tls_send(&mut exhausted, b"private payload"),
        Err(TlsError::RecordLimit)
    );
    assert!(tls::tls_drain(&mut exhausted).is_empty());
    assert_eq!(tls::tls_close(&mut exhausted), Err(TlsError::RecordLimit));
    assert!(tls::tls_closed(&exhausted));
    assert!(exhausted.as_ref().send().secret().to_vec().is_empty());
}

#[test]
fn record_replay_and_oversized_headers_fail_closed() {
    for replay in [true, false] {
        let mut peer = peer(&PKCS_ED25519, &[]);
        let mut client = handshake(&mut peer, &[], 4096);
        if replay {
            peer.server.writer().write_all(b"one").unwrap();
            let bytes = flight(&mut peer.server);
            assert_eq!(tls::tls_feed(&mut client, &bytes).unwrap(), b"one");
            assert_eq!(tls::tls_feed(&mut client, &bytes), Err(TlsError::BadRecord));
        } else {
            let oversized = [23, 3, 3, 255, 255];
            assert_eq!(
                tls::tls_feed(&mut client, &oversized),
                Err(TlsError::BadHeader)
            );
        }
        assert!(tls::tls_closed(&client));
    }
}
