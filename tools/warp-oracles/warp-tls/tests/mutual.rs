//! RFC 8446 client authentication against an independent rustls QUIC peer.
//! The client uses the same public test PKI as Chorus's WarpNet.
use super::{Cipher, Phase, common::*, exchange, exchange_server};
use crate::port::{self, HandshakeError, QuicTlsVerifiedClientFlightError, ServerSignature};
use std::sync::Arc;
use vesper_warp_tls::rustls::crypto::aws_lc_rs::{default_provider, kx_group::X25519};
use vesper_warp_tls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use vesper_warp_tls::{
    ClientSetup, ConnectionId, QuicTls, ServerCids, ServerSetup, Side, Space, TransportParameters,
    rustls,
};

const CLIENT_CA: &[u8] =
    include_bytes!("../../../../crates/vesper-chorus/tests/fixtures/pki/chorus-ca.der");
const CLIENT_CERT: &[u8] =
    include_bytes!("../../../../crates/vesper-chorus/tests/fixtures/pki/node0.der");
const CLIENT_KEY: &[u8] =
    include_bytes!("../../../../crates/vesper-chorus/tests/fixtures/pki/node0.key.der");
const CLIENT_NAME: &[u8] = b"node0.chorus.test";
const WRONG_NAME: &[u8] = b"node1.chorus.test";
const AFTER_EXPIRY: u64 = 6_000_000_000;
const SIGNATURE: ServerSignature = ServerSignature::EcdsaP256;

fn store(anchor: &[u8]) -> port::TrustStore {
    let mut trust = port::TrustStore::new(false);
    assert!(trust.anchor(anchor));
    trust
}

fn chain(der: &[u8]) -> port::ServerChain {
    let mut result = port::ServerChain::new();
    assert!(result.add(der).unwrap());
    result
}

fn key(der: &'static [u8]) -> PrivateKeyDer<'static> {
    PrivatePkcs8KeyDer::from(der).into()
}

fn verifier() -> Arc<dyn rustls::server::danger::ClientCertVerifier> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(CertificateDer::from(CLIENT_CA)).unwrap();
    rustls::server::WebPkiClientVerifier::builder_with_provider(
        Arc::new(roots),
        Arc::new(default_provider()),
    )
    .build()
    .unwrap()
}

fn rustls_server() -> QuicTls {
    let config =
        rustls::ServerConfig::builder_with_details(Arc::new(default_provider()), time(NOW_SECS))
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_client_cert_verifier(verifier())
            .with_single_cert(vec![CertificateDer::from(SERVER_CERT)], key(SERVER_KEY))
            .unwrap();
    let setup = ServerSetup::from_config(config, vec![ALPN.to_vec()]).unwrap();
    QuicTls::server(
        &setup,
        &server_params(),
        ServerCids {
            original_dcid: ODCID,
            client_scid: CLIENT_SCID,
            retry_scid: None,
        },
    )
    .unwrap()
}

fn params() -> Vec<u8> {
    TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(ODCID).unwrap()),
        ..server_params()
    }
    .encode(Side::Server)
    .unwrap()
}

fn rustls_client(
    cipher: Cipher,
    cert: &'static [u8],
    secret: &'static [u8],
) -> (port::QuicTls, Peer, Vec<u8>) {
    let mut provider = default_provider();
    provider.kx_groups = vec![X25519];
    let builder = rustls::ClientConfig::builder_with_details(Arc::new(provider), time(NOW_SECS))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_root_certificates(roots());
    let config = if cert.is_empty() {
        builder.with_no_client_auth()
    } else {
        builder
            .with_client_auth_cert(vec![CertificateDer::from(cert)], key(secret))
            .unwrap()
    };
    let setup = ClientSetup::from_config(config, vec![ALPN.to_vec()]).unwrap();
    let client = QuicTls::client(&setup, SERVER_NAME, &client_params(), ODCID).unwrap();
    let mut peer = Peer::new(client, SERVER_SCID);
    let hello = peer.send().pop().unwrap().2;
    let (mut initial, mut flight) = (vec![], vec![]);
    let server = port::QuicTls::mutual_server(
        cipher,
        &hello,
        ALPN,
        &params(),
        CLIENT_SCID,
        &chain(SERVER_CERT),
        SIGNATURE,
        SERVER_KEY,
        &mut initial,
        &mut flight,
    )
    .unwrap();
    peer.receive(vec![
        (Space::Initial, 0, initial),
        (Space::Handshake, 0, flight),
    ])
    .unwrap();
    let mut reader = server.handshake_reader().unwrap();
    let bytes = peer.send().pop().unwrap().2;
    let mut reply = vec![];
    assert!(!reader.receive(1, &bytes[1..], &mut reply).unwrap());
    assert!(reader.receive(0, &bytes[..1], &mut reply).unwrap());
    assert!(!reader.receive(0, &bytes, &mut reply).unwrap());
    assert_eq!(reply, bytes);
    (server, peer, reply)
}

#[test]
fn rustls_accepts_vesper_client_proof_and_both_traffic_keys() {
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        let (mut client, mut peer, flight) = exchange_server(SERVER_NAME, cipher, rustls_server());
        let reply = client
            .mutual_server_flight(
                &flight,
                &store(TEST_CA),
                NOW_SECS,
                &chain(CLIENT_CERT),
                SIGNATURE,
                CLIENT_KEY,
                SERVER_SCID,
                ODCID,
                false,
                &[],
            )
            .unwrap();
        peer.receive(vec![(Space::Handshake, 0, reply)]).unwrap();
        assert!(peer.tls.is_handshake_confirmed());
        let app = peer.keys[Space::Data.index()].as_ref().unwrap();
        assert_eq!(
            client.as_ref().traffic().client().to_vec(),
            app.remote().as_bytes()
        );
        assert_eq!(
            client.as_ref().traffic().server().to_vec(),
            app.local().as_bytes()
        );
        client.close();
    }
}

#[test]
fn vesper_accepts_rustls_client_proof_only_after_finished() {
    for cipher in [
        Cipher::Aes128Gcm,
        Cipher::Aes256Gcm,
        Cipher::ChaCha20Poly1305,
    ] {
        let (mut server, peer, reply) = rustls_client(cipher, CLIENT_CERT, CLIENT_KEY);
        assert_eq!(server.peer_certificate_count(), 0);
        server
            .verified_client_flight(&reply, &store(CLIENT_CA), CLIENT_NAME, NOW_SECS)
            .unwrap();
        assert_eq!(server.as_ref().phase(), Phase::Confirmed);
        assert_eq!(server.peer_certificate_count(), 1);
        assert_eq!(server.peer_certificate(0), CLIENT_CERT);
        let app = peer.keys[Space::Data.index()].as_ref().unwrap();
        assert_eq!(
            server.as_ref().traffic().client().to_vec(),
            app.local().as_bytes()
        );
        assert_eq!(
            server.as_ref().traffic().server().to_vec(),
            app.remote().as_bytes()
        );
        assert!(server.issue_ticket(0, 1, false, &mut vec![]).is_err());
        server.close();
        assert_eq!(server.peer_certificate_count(), 0);
    }
}

#[test]
fn rejects_wrong_client_identity_trust_time_and_key_usage() {
    for (cert, secret, root, name, now) in [
        (CLIENT_CERT, CLIENT_KEY, CLIENT_CA, WRONG_NAME, NOW_SECS),
        (CLIENT_CERT, CLIENT_KEY, TEST_CA, CLIENT_NAME, NOW_SECS),
        (CLIENT_CERT, CLIENT_KEY, CLIENT_CA, CLIENT_NAME, 0),
        (
            CLIENT_CERT,
            CLIENT_KEY,
            CLIENT_CA,
            CLIENT_NAME,
            AFTER_EXPIRY,
        ),
        // A trusted, matching SAN with only serverAuth cannot identify a client.
        (
            SERVER_CERT,
            SERVER_KEY,
            TEST_CA,
            SERVER_NAME.as_bytes(),
            NOW_SECS,
        ),
    ] {
        let (mut server, _, reply) = rustls_client(Cipher::Aes128Gcm, cert, secret);
        let error = server
            .verified_client_flight(&reply, &store(root), name, now)
            .unwrap_err();
        assert!(matches!(
            error,
            QuicTlsVerifiedClientFlightError::HandshakeError(HandshakeError::UntrustedCertificate)
        ));
        assert_eq!(server.as_ref().phase(), Phase::TlsClosed);
        assert_eq!(server.peer_certificate_count(), 0);
        assert!(server.as_ref().traffic().client().is_empty());
        server.close();
    }
}

#[test]
fn rejects_modified_client_proof_or_finished() {
    for proof in [true, false] {
        let (mut server, _, mut reply) = rustls_client(Cipher::Aes128Gcm, CLIENT_CERT, CLIENT_KEY);
        let cert = port::handshake_message_len(&reply, 0).unwrap();
        let signed = port::handshake_message_len(&reply, cert).unwrap();
        let end = if proof {
            (cert + signed) as usize
        } else {
            reply.len()
        };
        reply[end - 1] ^= 1;
        let error = server
            .verified_client_flight(&reply, &store(CLIENT_CA), CLIENT_NAME, NOW_SECS)
            .unwrap_err();
        let want = if proof {
            HandshakeError::BadCertificateVerify
        } else {
            HandshakeError::BadFinished
        };
        assert!(matches!(error, QuicTlsVerifiedClientFlightError::HandshakeError(e) if e == want));
        assert_eq!(server.peer_certificate_count(), 0);
        assert!(server.as_ref().traffic().client().is_empty());
        server.close();
    }
}

#[test]
fn required_proof_cannot_be_omitted_or_downgraded() {
    let (mut server, _, empty) = rustls_client(Cipher::Aes128Gcm, &[], &[]);
    let error = server
        .verified_client_flight(&empty, &store(CLIENT_CA), CLIENT_NAME, NOW_SECS)
        .unwrap_err();
    assert!(matches!(
        error,
        QuicTlsVerifiedClientFlightError::HandshakeError(HandshakeError::CertificateRequired)
    ));
    server.close();

    let (mut server, _, reply) = rustls_client(Cipher::Aes128Gcm, CLIENT_CERT, CLIENT_KEY);
    assert!(server.client_finished(&reply).is_err());
    assert_eq!(server.as_ref().phase(), Phase::TlsClosed);
    server.close();

    let (mut client, _, flight) = exchange();
    assert!(
        client
            .mutual_server_flight(
                &flight,
                &store(TEST_CA),
                NOW_SECS,
                &chain(CLIENT_CERT),
                SIGNATURE,
                CLIENT_KEY,
                SERVER_SCID,
                ODCID,
                false,
                &[]
            )
            .is_err()
    );
    assert_eq!(client.as_ref().phase(), Phase::TlsClosed);
    client.close();

    let (mut client, mut peer, flight) =
        exchange_server(SERVER_NAME, Cipher::Aes128Gcm, rustls_server());
    let empty = client
        .verified_server_flight(&flight, TEST_CA, NOW_SECS, SERVER_SCID, ODCID, false, &[])
        .unwrap();
    assert!(!client.as_ref().session().client_auth());
    assert!(!client.as_ref().session().supports_tickets());
    assert!(peer.receive(vec![(Space::Handshake, 0, empty)]).is_err());
    client.close();
}

use port::{
    vesper__warp_2tls__channel__Channel as Channel,
    vesper__warp_2tls__channel__Progress as Progress,
};

const MTU: usize = 1_200;
const RTT_NS: u64 = 333_000_000;
const HISTORY: u64 = 32;
const STEP_NS: u64 = 1_000_000;
const BAD_CERTIFICATE: u64 = 0x12a;
const CERTIFICATE_REQUIRED: u64 = 0x174;

fn transfer(
    from: &mut Channel,
    tx: &port::QuicTls,
    to: &mut Channel,
    rx: &mut port::QuicTls,
    now: &mut u64,
    goal: Progress,
) {
    let mut packet = [0; MTU];
    for _ in 0..HISTORY {
        let n = port::channel_send(from, tx, *now, &mut packet).unwrap();
        assert_ne!(n, 0);
        *now += STEP_NS;
        assert_eq!(
            port::channel_receive(to, rx, &mut packet[..n as usize], *now).unwrap(),
            n
        );
        if to.as_ref().progress() == goal {
            return;
        }
    }
    panic!("did not reach {goal:?}");
}

#[test]
fn scheduled_channel_waits_for_identity_and_closes_on_failure() {
    for (host, failure) in [
        (CLIENT_NAME, None),
        (WRONG_NAME, Some(BAD_CERTIFICATE)),
        (CLIENT_NAME, Some(CERTIFICATE_REQUIRED)),
    ] {
        let mut client = port::QuicTls::client(
            SERVER_NAME.as_bytes(),
            ALPN,
            &client_params().encode(Side::Client).unwrap(),
            &mut vec![],
        )
        .unwrap();
        let mut server = port::channel_listen(Cipher::Aes128Gcm);
        let mut left =
            port::channel_new(&client, ODCID, CLIENT_SCID, MTU as u64, RTT_NS, HISTORY).unwrap();
        let mut right =
            port::channel_new(&server, ODCID, SERVER_SCID, MTU as u64, RTT_NS, HISTORY).unwrap();
        let mut now = 0;
        transfer(
            &mut left,
            &client,
            &mut right,
            &mut server,
            &mut now,
            Progress::AcceptClient,
        );
        port::channel_accept_mutual(
            &mut right,
            &mut server,
            ALPN,
            &params(),
            &chain(SERVER_CERT),
            SIGNATURE,
            SERVER_KEY,
        )
        .unwrap();
        transfer(
            &mut right,
            &server,
            &mut left,
            &mut client,
            &mut now,
            Progress::VerifyServer,
        );
        if failure == Some(CERTIFICATE_REQUIRED) {
            port::channel_verify(&mut left, &mut client, TEST_CA, NOW_SECS).unwrap();
        } else {
            port::channel_verify_mutual(
                &mut left,
                &mut client,
                &store(TEST_CA),
                NOW_SECS,
                &chain(CLIENT_CERT),
                SIGNATURE,
                CLIENT_KEY,
            )
            .unwrap();
        }
        assert_eq!(
            client.as_ref().session().client_auth(),
            failure != Some(CERTIFICATE_REQUIRED)
        );
        transfer(
            &mut left,
            &client,
            &mut right,
            &mut server,
            &mut now,
            Progress::VerifyClient,
        );
        assert_eq!(server.as_ref().phase(), Phase::AwaitClientFinished);
        assert_eq!(server.peer_certificate_count(), 0);
        let result = port::channel_verify_client(
            &mut right,
            &mut server,
            &store(CLIENT_CA),
            host,
            NOW_SECS,
            now,
        );
        if let Some(code) = failure {
            assert!(result.is_err());
            assert_eq!(right.as_ref().progress(), Progress::ChannelFailed);
            assert_eq!(right.as_ref().failure().code, code);
            assert_eq!(server.peer_certificate_count(), 0);
            let mut wire = [0; MTU];
            let n = port::channel_send(&mut right, &server, now, &mut wire).unwrap();
            assert_ne!(n, 0);
            port::channel_receive(
                &mut left,
                &mut client,
                &mut wire[..n as usize],
                now + STEP_NS,
            )
            .unwrap();
            assert_eq!(left.as_ref().failure().code, code);
            assert_eq!(
                left.as_ref().failure().phase,
                port::ConnectionPhase::PeerDraining
            );
        } else {
            result.unwrap();
            assert_eq!(server.peer_certificate(0), CLIENT_CERT);
            assert_eq!(right.as_ref().progress(), Progress::ChannelDone);
            assert_eq!(
                server.as_ref().traffic().client().to_vec(),
                client.as_ref().traffic().client().to_vec()
            );
        }
        port::channel_dispose(&mut left);
        port::channel_dispose(&mut right);
        client.close();
        server.close();
    }
}
