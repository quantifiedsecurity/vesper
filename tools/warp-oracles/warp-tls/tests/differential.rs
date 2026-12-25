//! Native @vesper/warp-tls against the existing rustls QUIC driver.
#[cfg(target_os = "linux")]
mod allocation;
#[path = "../../vesper-warp-tls/tests/common/mod.rs"]
mod common;
mod mutual;
mod params;
mod quinn;
mod resumption;

use common::*;
use oracle_warp_tls::port;
#[cfg(target_os = "linux")]
use oracle_warp_tls::warp_udp;
use port::{Phase, vesper__warp_2crypto__Cipher as Cipher};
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
    exchange_named(SERVER_NAME)
}

fn exchange_named(name: &str) -> (port::QuicTls, Peer, Vec<u8>) {
    exchange_with(name, Cipher::Aes128Gcm)
}

fn exchange_with(name: &str, cipher: Cipher) -> (port::QuicTls, Peer, Vec<u8>) {
    exchange_server(name, cipher, new_server())
}

fn exchange_server(
    name: &str,
    cipher: Cipher,
    endpoint: vesper_warp_tls::QuicTls,
) -> (port::QuicTls, Peer, Vec<u8>) {
    let mut hello = vec![];
    let params = client_params().encode(Side::Client).unwrap();
    let client =
        port::QuicTls::client_with_cipher(cipher, name.as_bytes(), ALPN, &params, &mut hello)
            .unwrap();
    exchange_generated(client, hello, endpoint)
}

fn exchange_generated(
    mut client: port::QuicTls,
    hello: Vec<u8>,
    endpoint: vesper_warp_tls::QuicTls,
) -> (port::QuicTls, Peer, Vec<u8>) {
    let mut server = Peer::new(endpoint, CLIENT_SCID);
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
fn rustls_server_of_either_hybrid_preference_needs_no_retry() {
    use rustls::crypto::aws_lc_rs::{
        default_provider,
        kx_group::{X25519, X25519MLKEM768},
    };
    use vesper_warp_tls::{QuicTls, ServerCids, ServerSetup, rustls};
    // A server with one group can only answer with that group, and rustls
    // answers a ClientHello without a share for it with HelloRetryRequest,
    // which `server_hello` rejects.
    for group in [X25519MLKEM768, X25519] {
        let mut provider = default_provider();
        provider.kx_groups = vec![group];
        let config = rustls::ServerConfig::builder_with_provider(std::sync::Arc::new(provider))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(
                vec![rustls::pki_types::CertificateDer::from(SERVER_CERT)],
                rustls::pki_types::PrivateKeyDer::Pkcs8(
                    rustls::pki_types::PrivatePkcs8KeyDer::from(SERVER_KEY),
                ),
            )
            .unwrap();
        let setup = ServerSetup::from_config(config, vec![ALPN.to_vec()]).unwrap();
        for cipher in [
            Cipher::Aes128Gcm,
            Cipher::Aes256Gcm,
            Cipher::ChaCha20Poly1305,
        ] {
            let ids = ServerCids {
                original_dcid: ODCID,
                client_scid: CLIENT_SCID,
                retry_scid: None,
            };
            let endpoint = QuicTls::server(&setup, &server_params(), ids).unwrap();
            let (mut client, mut server, flight) = exchange_server(SERVER_NAME, cipher, endpoint);
            let reply = client
                .verified_server_flight(&flight, TEST_CA, NOW_SECS, SERVER_SCID, ODCID, false, &[])
                .unwrap();
            server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
            assert!(server.tls.is_handshake_confirmed());
            client.close();
        }
    }
}

#[test]
fn rustls_server_selects_from_multiple_protocols_and_ciphers() {
    let mut prefs = port::Preferences::new();
    assert!(prefs.protocol(b"other").unwrap());
    assert!(prefs.protocol(ALPN).unwrap());
    assert!(!prefs.protocol(ALPN).unwrap());
    assert!(!prefs.protocol(&[]).unwrap());
    for cipher in [
        Cipher::Aes256Gcm,
        Cipher::Aes128Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        assert!(prefs.cipher(cipher).unwrap());
        assert!(!prefs.cipher(cipher).unwrap());
    }
    let mut hello = vec![];
    let client = port::QuicTls::negotiate_client(
        &prefs,
        SERVER_NAME.as_bytes(),
        &client_params().encode(Side::Client).unwrap(),
        &mut hello,
    )
    .unwrap();
    let (mut client, mut server, flight) = exchange_generated(client, hello, new_server());
    let reply = client
        .verified_server_flight(&flight, TEST_CA, NOW_SECS, SERVER_SCID, ODCID, false, &[])
        .unwrap();
    server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    assert!(server.tls.is_handshake_confirmed());
    assert_eq!(client.as_ref().alpn().to_vec(), ALPN);
    client.close();
}

#[test]
fn vesper_server_negotiates_preferences_and_rejects_disjoint_offers() {
    use vesper_warp_tls::ConnectionId;
    let mut client = Peer::new(new_client(), SERVER_SCID);
    let hello = client.send().pop().unwrap().2;
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap();
    let mut chain = port::ServerChain::new();
    assert!(chain.add(SERVER_CERT).unwrap());
    let mut prefs = port::Preferences::new();
    assert!(prefs.protocol(b"unavailable").unwrap());
    let negotiate = |prefs: &port::Preferences, initial: &mut Vec<u8>, flight: &mut Vec<u8>| {
        port::QuicTls::negotiate_server(
            prefs,
            &hello,
            &params,
            CLIENT_SCID,
            &chain,
            port::ServerSignature::EcdsaP256,
            SERVER_KEY,
            initial,
            flight,
        )
    };
    let (mut initial, mut flight) = (vec![], vec![]);
    assert!(negotiate(&prefs, &mut initial, &mut flight).is_err());
    assert!(prefs.cipher(Cipher::ChaCha20Poly1305).unwrap());
    assert!(prefs.cipher(Cipher::Aes128Gcm).unwrap());
    assert!(negotiate(&prefs, &mut initial, &mut flight).is_err());
    assert!(initial.is_empty() && flight.is_empty());
    assert!(prefs.protocol(ALPN).unwrap());
    let server = negotiate(&prefs, &mut initial, &mut flight).unwrap();
    assert_eq!(server.as_ref().cipher(), Cipher::ChaCha20Poly1305);
    assert_eq!(server.as_ref().alpn().to_vec(), ALPN);
    client
        .receive(vec![
            (Space::Initial, 0, initial),
            (Space::Handshake, 0, flight),
        ])
        .unwrap();
    let finished = client.send().pop().unwrap().2;
    verify_server((server, client, finished));
}

const RSA_ROOT: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/rsa-ca.der");
const CHAINED: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/p384-chained.der");
const ISSUER: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/issuer.der");
const P384_TEST_KEY: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/p384.key.der");
const RSA: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/rsa.der");
const RSA_TEST_KEY: &[u8] = include_bytes!(concat!(
    env!("VESPER_TEST_ROOT"),
    "/crates/vesper-crypto-sys/tests/fixtures/rsa2048.pk8"
));

#[test]
fn accepts_only_the_ip_or_dns_identity_authenticated_by_rustls() {
    use vesper_warp_tls::{ClientSetup, QuicTls, ServerCids, rustls};
    const SAN: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/ip-san.der");
    let mut store = rustls::RootCertStore::empty();
    store
        .add(rustls::pki_types::CertificateDer::from(RSA_ROOT))
        .unwrap();
    let setup = ClientSetup::with_time(store, vec![ALPN.to_vec()], time(NOW_SECS)).unwrap();
    let server = || {
        QuicTls::server(
            &server_setup_with(SAN, P384_TEST_KEY, ALPN),
            &server_params(),
            ServerCids {
                original_dcid: ODCID,
                client_scid: CLIENT_SCID,
                retry_scid: None,
            },
        )
        .unwrap()
    };
    for (name, expected) in [
        ("127.0.0.1", true),
        ("::1", true),
        ("2001:db8::c000:201", true),
        ("2001:DB8:0:0:0:0:C000:0201", true),
        ("2001:db8::192.0.2.1", true),
        ("warp.test", true),
        ("WaRp.TeSt.", true),
        ("127.0.0.2", false),
        ("::ffff:127.0.0.1", false),
        ("::", false),
        // This string occurs only in a dNSName entry, never an iPAddress.
        ("192.0.2.8", false),
        ("wrong.test", false),
    ] {
        let mut oracle = Peer::new(
            QuicTls::client(&setup, name, &client_params(), ODCID).unwrap(),
            SERVER_SCID,
        );
        let mut peer = Peer::new(server(), CLIENT_SCID);
        peer.receive(oracle.send()).unwrap();
        assert_eq!(
            oracle.receive(peer.send()).is_ok(),
            expected,
            "rustls {name}"
        );
        let (mut client, mut peer, flight) = exchange_server(name, Cipher::Aes128Gcm, server());
        let observed = client.verified_server_flight(
            &flight,
            RSA_ROOT,
            NOW_SECS,
            SERVER_SCID,
            ODCID,
            false,
            &[],
        );
        assert_eq!(observed.is_ok(), expected, "Vesper {name}");
        if let Ok(reply) = observed {
            peer.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
            assert!(peer.tls.is_handshake_confirmed());
        } else {
            assert_eq!(client.phase(), Phase::TlsClosed);
        }
        client.close();
    }
}

#[test]
fn client_identity_syntax_matches_rustls() {
    use vesper_warp_tls::rustls::pki_types::ServerName;
    let params = client_params().encode(Side::Client).unwrap();
    for name in [
        "",
        ".",
        "abc..def",
        "a.",
        "a..",
        "a-.test",
        "-warp.test",
        "api_warp.test",
        "10.255.0.001",
        "00.1.2.3",
        "256.1.2.3",
        "127.1",
        "1234",
        "host.0xff",
        "a.0xg",
        "a.4",
        "one.test.",
        "127.0.0.1.",
        "0.0.0.0",
        "255.255.255.255",
        "1:2:3:4:5:6:7:8",
        "::",
        "::1",
        "::ffff:192.0.2.1",
        "::ffff:192.0.2.256",
        "1:2:3:4:5:6:127.0.0.1",
        "1:2:3:4:5:6::127.0.0.1",
        "127.0.0.1::",
        "fe80::1%lo",
        "::ffff:",
        "[::1]",
        "10000::1",
        "1::2::3",
        "1:::2",
        "1:2:3:4:5:6:7:8::",
        "::1:2:3:4:5:6:7:8",
    ] {
        let mut hello = vec![];
        let attempted = port::QuicTls::client(name.as_bytes(), ALPN, &params, &mut hello);
        assert_eq!(
            attempted.is_ok(),
            ServerName::try_from(name).is_ok(),
            "{name}"
        );
        if let Ok(mut client) = attempted {
            client.close();
        } else {
            assert!(hello.is_empty());
        }
    }
}

#[test]
fn authenticated_peer_chain_preserves_rustls_wire_order() {
    use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
    use vesper_warp_tls::{ClientSetup, QuicTls, ServerCids, ServerSetup, rustls};
    let identity = ServerSetup::new(
        vec![CertificateDer::from(CHAINED), CertificateDer::from(ISSUER)],
        PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(P384_TEST_KEY)),
        vec![ALPN.to_vec()],
    )
    .unwrap();
    let server = || {
        QuicTls::server(
            &identity,
            &server_params(),
            ServerCids {
                original_dcid: ODCID,
                client_scid: CLIENT_SCID,
                retry_scid: None,
            },
        )
        .unwrap()
    };
    let mut anchors = rustls::RootCertStore::empty();
    anchors.add(CertificateDer::from(RSA_ROOT)).unwrap();
    let setup = ClientSetup::with_time(anchors, vec![ALPN.to_vec()], time(NOW_SECS)).unwrap();
    let mut oracle = Peer::new(
        QuicTls::client(&setup, SERVER_NAME, &client_params(), ODCID).unwrap(),
        SERVER_SCID,
    );
    let mut remote = Peer::new(server(), CLIENT_SCID);
    remote.receive(oracle.send()).unwrap();
    oracle.receive(remote.send()).unwrap();
    let chain = oracle.tls.peer_certificates().unwrap();
    assert_eq!(chain.len(), 2);
    let (mut client, mut peer, flight) = exchange_server(SERVER_NAME, Cipher::Aes128Gcm, server());
    assert_eq!(client.peer_certificate_count(), 0);
    assert!(client.peer_certificate(0).is_empty());
    let reply = client
        .verified_server_flight(&flight, RSA_ROOT, NOW_SECS, SERVER_SCID, ODCID, false, &[])
        .unwrap();
    peer.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    assert_eq!(client.peer_certificate_count(), chain.len() as u64);
    for (index, der) in chain.iter().enumerate() {
        assert_eq!(client.peer_certificate(index as u64), der.as_ref());
    }
    assert!(client.peer_certificate(chain.len() as u64).is_empty());
    assert!(client.peer_certificate(u64::MAX).is_empty());
    client.close();
    assert_eq!(client.peer_certificate_count(), 0);
    assert!(client.peer_certificate(0).is_empty());
}

#[test]
fn authenticates_rsa_pss_and_p384_server_flights_under_an_rsa_ca() {
    const P384: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/p384.der");
    for (cert, key) in [(RSA, RSA_TEST_KEY), (P384, P384_TEST_KEY)] {
        for cipher in [
            Cipher::Aes128Gcm,
            Cipher::Aes256Gcm,
            Cipher::ChaCha20Poly1305,
        ] {
            let oracle = vesper_warp_tls::QuicTls::server(
                &server_setup_with(cert, key, ALPN),
                &server_params(),
                vesper_warp_tls::ServerCids {
                    original_dcid: ODCID,
                    client_scid: CLIENT_SCID,
                    retry_scid: None,
                },
            )
            .unwrap();
            let (mut client, mut server, flight) = exchange_server(SERVER_NAME, cipher, oracle);
            let reply = client
                .verified_server_flight(&flight, RSA_ROOT, NOW_SECS, SERVER_SCID, ODCID, false, &[])
                .unwrap();
            server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
            assert!(server.tls.is_handshake_confirmed());
            client.close();
        }
    }
}

#[test]
fn server_trust_store_requires_current_unambiguous_revocation_status() {
    const CLEAN: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/clean-crl.der");
    const REVOKED: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/revoked-crl.der");
    const BEFORE_THIS_UPDATE: u64 = 1_830_297_600;
    const NEXT_UPDATE: u64 = 1_956_528_000;
    let mut store = port::TrustStore::new(false);
    assert!(!store.crl(CLEAN));
    assert!(!store.anchor(&[]));
    let verify = |store: &port::TrustStore, now| {
        let oracle = vesper_warp_tls::QuicTls::server(
            &server_setup_with(RSA, RSA_TEST_KEY, ALPN),
            &server_params(),
            vesper_warp_tls::ServerCids {
                original_dcid: ODCID,
                client_scid: CLIENT_SCID,
                retry_scid: None,
            },
        )
        .unwrap();
        let (mut client, mut server, flight) =
            exchange_server(SERVER_NAME, Cipher::Aes128Gcm, oracle);
        let reply = client.verified_with_store(&flight, store, now, SERVER_SCID, ODCID, false, &[]);
        client.close();
        match reply {
            Ok(bytes) => {
                server.receive(vec![(Space::Handshake, 0, bytes)]).unwrap();
                server.tls.is_handshake_confirmed()
            }
            Err(port::QuicTlsVerifiedWithStoreError::HandshakeError(
                port::HandshakeError::UntrustedCertificate,
            )) => false,
            Err(other) => panic!("unexpected verification failure {other:?}"),
        }
    };
    assert!(!verify(&store, NOW_SECS));
    assert!(store.anchor(TEST_CA));
    assert!(!verify(&store, NOW_SECS));
    assert!(store.anchor(RSA_ROOT));
    assert!(verify(&store, NOW_SECS));

    let mut strict = port::TrustStore::new(true);
    assert!(strict.anchor(TEST_CA));
    assert!(strict.anchor(RSA_ROOT));
    assert!(!verify(&strict, NOW_SECS));
    assert!(strict.crl(CLEAN));
    assert!(verify(&strict, NOW_SECS));
    assert!(!verify(&strict, BEFORE_THIS_UPDATE));
    assert!(!verify(&strict, NEXT_UPDATE));
    assert!(strict.crl(REVOKED));
    assert!(!verify(&strict, NOW_SECS));
    let mut revoked = port::TrustStore::new(true);
    assert!(revoked.anchor(RSA_ROOT));
    assert!(revoked.crl(REVOKED));
    assert!(!verify(&revoked, NOW_SECS));
    let mut bad = port::TrustStore::new(true);
    assert!(bad.anchor(RSA_ROOT));
    let mut damaged = CLEAN.to_vec();
    *damaged.last_mut().unwrap() ^= 1;
    assert!(bad.crl(&damaged));
    assert!(!verify(&bad, NOW_SECS));
}

#[test]
fn validates_aegis_server_path_and_binds_identity_to_original_client_hello() {
    let (mut client, mut server, flight) = exchange_named("WaRp.TeSt");
    let reply = client
        .verified_server_flight(&flight, TEST_CA, NOW_SECS, SERVER_SCID, ODCID, false, &[])
        .unwrap();
    server.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
    assert!(server.tls.is_handshake_confirmed());
    assert_eq!(client.as_ref().phase(), Phase::TlsComplete);
    client.close();

    const AFTER_EXPIRY: u64 = 5_000_000_000;
    for (name, anchor, now) in [
        ("wrong.test", TEST_CA, NOW_SECS),
        ("server", TEST_CA, NOW_SECS),
        (SERVER_NAME, ROGUE_CERT, NOW_SECS),
        (SERVER_NAME, TEST_CA, 0),
        (SERVER_NAME, TEST_CA, AFTER_EXPIRY),
    ] {
        let (mut client, _, flight) = exchange_named(name);
        assert!(
            client
                .verified_server_flight(&flight, anchor, now, SERVER_SCID, ODCID, false, &[])
                .is_err()
        );
        assert_eq!(client.as_ref().phase(), Phase::TlsClosed);
        assert!(client.as_ref().hs().client().iter().all(|b| b == 0));
        assert!(client.as_ref().traffic().client().is_empty());
    }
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
const ED_CERT: &[u8] = include_bytes!("../../vesper-warp-tls/tests/fixtures/ed25519.der");

fn server_exchange() -> (port::QuicTls, Peer, Vec<u8>) {
    server_exchange_with(Cipher::Aes128Gcm)
}

fn server_exchange_with(cipher: Cipher) -> (port::QuicTls, Peer, Vec<u8>) {
    server_exchange_identity(cipher, ED_CERT, None)
}

fn server_exchange_identity(
    cipher: Cipher,
    root: &[u8],
    identity: Option<(&port::ServerChain, port::ServerSignature, &[u8])>,
) -> (port::QuicTls, Peer, Vec<u8>) {
    use vesper_warp_tls::{ClientSetup, rustls};
    let mut store = rustls::RootCertStore::empty();
    store
        .add(rustls::pki_types::CertificateDer::from(root.to_vec()))
        .unwrap();
    let setup = ClientSetup::with_time(store, vec![ALPN.to_vec()], time(NOW_SECS)).unwrap();
    server_with_setup(cipher, &setup, identity)
}

#[test]
fn accepts_each_aws_lc_group_without_a_retry_when_the_share_is_present() {
    use rustls::crypto::aws_lc_rs::{
        default_provider,
        kx_group::{SECP256R1, SECP384R1, X25519, X25519MLKEM768},
    };
    use vesper_warp_tls::{ClientSetup, rustls};
    let mut chain = port::ServerChain::new();
    assert!(chain.add(SERVER_CERT).unwrap());
    for group in [X25519, SECP256R1, SECP384R1, X25519MLKEM768] {
        let mut provider = default_provider();
        provider.kx_groups = vec![group];
        let config = rustls::ClientConfig::builder_with_details(
            std::sync::Arc::new(provider),
            time(NOW_SECS),
        )
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots())
        .with_no_client_auth();
        let setup = ClientSetup::from_config(config, vec![ALPN.to_vec()]).unwrap();
        verify_server(server_with_setup(
            Cipher::Aes128Gcm,
            &setup,
            Some((&chain, port::ServerSignature::EcdsaP256, SERVER_KEY)),
        ));
    }
}

fn server_with_setup(
    cipher: Cipher,
    setup: &vesper_warp_tls::ClientSetup,
    identity: Option<(&port::ServerChain, port::ServerSignature, &[u8])>,
) -> (port::QuicTls, Peer, Vec<u8>) {
    use vesper_warp_tls::{ConnectionId, QuicTls};
    let client = QuicTls::client(setup, SERVER_NAME, &client_params(), ODCID).unwrap();
    let mut client = Peer::new(client, SERVER_SCID);
    let hello = fragmented(&client.send().pop().unwrap().2, false, true);
    let params = TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    };
    let encoded = params.encode(Side::Server).unwrap();
    let (mut initial, mut flight) = (vec![], vec![]);
    let server = if let Some((chain, scheme, key)) = identity {
        port::QuicTls::server_with_chain(
            cipher,
            &hello,
            ALPN,
            &encoded,
            CLIENT_SCID,
            chain,
            scheme,
            key,
            &mut initial,
            &mut flight,
        )
        .unwrap()
    } else {
        port::QuicTls::server_with_cipher(
            cipher,
            &hello,
            ALPN,
            &encoded,
            CLIENT_SCID,
            ED_CERT,
            TEST_SEED,
            &mut initial,
            &mut flight,
        )
        .unwrap()
    };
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
fn rustls_client_accepts_pkcs8_signers_and_intermediate_certificates() {
    use port::ServerSignature;
    for (scheme, root, leaf, key) in [
        (ServerSignature::EcdsaP256, TEST_CA, SERVER_CERT, SERVER_KEY),
        (ServerSignature::EcdsaP384, RSA_ROOT, CHAINED, P384_TEST_KEY),
        (ServerSignature::RsaPssSha256, RSA_ROOT, RSA, RSA_TEST_KEY),
        (ServerSignature::RsaPssSha384, RSA_ROOT, RSA, RSA_TEST_KEY),
        (ServerSignature::RsaPssSha512, RSA_ROOT, RSA, RSA_TEST_KEY),
    ] {
        let mut chain = port::ServerChain::new();
        assert!(!chain.add(&[]).unwrap());
        assert!(chain.add(leaf).unwrap());
        if scheme == ServerSignature::EcdsaP384 {
            assert!(chain.add(ISSUER).unwrap());
        }
        for cipher in [
            Cipher::Aes128Gcm,
            Cipher::Aes256Gcm,
            Cipher::ChaCha20Poly1305,
        ] {
            verify_server(server_exchange_identity(
                cipher,
                root,
                Some((&chain, scheme, key)),
            ));
        }
    }
}

#[test]
fn rustls_client_verifies_ed25519_server() {
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        verify_server(server_exchange_with(cipher));
    }
}

fn verify_server((mut server, client, finished): (port::QuicTls, Peer, Vec<u8>)) {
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
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        phase_wrap(cipher);
    }
}

fn phase_wrap(cipher: Cipher) {
    use vesper_warp_crypto::TAG_LEN;
    const RETIRE_NS: u64 = 1_000_000;
    const SHORT_HEADER: u8 = 0x40;
    const KEY_PHASE: u8 = 0x04;
    const PN_OFFSET: usize = 1; // no destination CID
    const ROUNDS: u8 = 3;
    const DATA: &[u8] = b"phase check";
    let (mut client, mut server, flight) = exchange_with(SERVER_NAME, cipher);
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
