//! Manual ABBA timing of the Vesper TLS 1.3 client and SCRAM exchange against
//! rustls and rsasl: `cargo test --release -p vesper-flux --lib security_abba
//! -- --ignored --nocapture --test-threads=1`. The differential tests that
//! check the answers are `port/tls.rs` and `port/sasl.rs` (Bazel).
#![allow(dead_code, unused_imports)]

#[path = "../port/abba.rs"]
mod abba;
#[path = "../port/peer.rs"]
mod peer;
use crate::port::{sasl_binding as port, tls_binding as tls};

use peer::HOST;
use rcgen::PKCS_ECDSA_P256_SHA256;
use rsasl::prelude::{Mechname, SASLClient, SASLConfig};
use rustls::ServerConnection;
use std::io::{Read, Write};
use tls::TlsClient;

const RECORD_BYTES: usize = 16384;
const SCRAM256: &[u8] = b"SCRAM-SHA-256";
const SCRAM512: &[u8] = b"SCRAM-SHA-512";
const NONCE_FIELD: &str = ",r=";
const ROUNDS: u64 = 4096;
const USER: &str = "user";
const PASSWORD: &str = "pencil";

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

/// The records a server writes for `payload`, a record's worth at a time so
/// its send buffer never fills.
fn serve(server: &mut ServerConnection, payload: &[u8]) -> Vec<u8> {
    let mut wire = Vec::new();
    for part in payload.chunks(RECORD_BYTES) {
        server.writer().write_all(part).unwrap();
        wire.extend(flight(server));
    }
    wire
}

/// Bulk payload per ABBA sample.
const BULK_BYTES: usize = 4 * 1024 * 1024;

/// Client-side time of a trusted-chain handshake and of bulk transfer in both
/// directions, Vesper against a rustls client with the same trust anchor and
/// the same rustls server. Only the client's calls are timed. Run with
/// `--ignored --nocapture`.
#[test]
#[ignore = "manual ABBA timing in an optimized build"]
fn tls_abba() {
    use std::sync::Arc;
    use std::time::{Duration, Instant};
    let payload: Vec<u8> = (0..BULK_BYTES).map(|i| i as u8).collect();
    let vesper = |bulk: bool| {
        let (mut server, anchor) = peer::chain(&PKCS_ECDSA_P256_SHA256);
        let mut trust = tls::trust_store_new(false);
        assert!(tls::trust_store_anchor(&mut trust, anchor.der()));
        let mut spent = Duration::ZERO;
        let start = Instant::now();
        let mut client =
            tls::tls_client_trusted(HOST.as_bytes(), &[], &mut trust, peer::VALID_TIME).unwrap();
        spent += start.elapsed();
        deliver(&mut server, &mut client);
        let reply = flight(&mut server);
        let start = Instant::now();
        assert!(tls::tls_feed(&mut client, &reply).unwrap().is_empty());
        spent += start.elapsed();
        assert!(tls::tls_connected(&client));
        deliver(&mut server, &mut client);
        if !bulk {
            return spent;
        }
        spent = Duration::ZERO;
        let wire = serve(&mut server, &payload);
        let start = Instant::now();
        let mut received = 0;
        for part in wire.chunks(RECORD_BYTES + 64) {
            received += tls::tls_feed(&mut client, part).unwrap().len();
        }
        spent += start.elapsed();
        assert_eq!(received, payload.len());
        let start = Instant::now();
        tls::tls_send(&mut client, &payload).unwrap();
        let sent = tls::tls_drain(&mut client);
        spent += start.elapsed();
        std::hint::black_box(sent);
        spent
    };
    let reference = |bulk: bool| {
        let (mut server, anchor) = peer::chain(&PKCS_ECDSA_P256_SHA256);
        let mut roots = rustls::RootCertStore::empty();
        roots.add(anchor.der().clone()).unwrap();
        let provider = rustls::crypto::aws_lc_rs::default_provider();
        let config = rustls::ClientConfig::builder_with_provider(provider.into())
            .with_protocol_versions(&[&rustls::version::TLS13])
            .unwrap()
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = rustls::pki_types::ServerName::try_from(HOST).unwrap();
        let mut spent = Duration::ZERO;
        let start = Instant::now();
        let mut client = rustls::ClientConnection::new(Arc::new(config), name).unwrap();
        let mut hello = Vec::new();
        client.write_tls(&mut hello).unwrap();
        spent += start.elapsed();
        let mut remaining = hello.as_slice();
        while !remaining.is_empty() {
            server.read_tls(&mut remaining).unwrap();
            server.process_new_packets().unwrap();
        }
        let reply = flight(&mut server);
        let start = Instant::now();
        let mut remaining = reply.as_slice();
        while !remaining.is_empty() {
            client.read_tls(&mut remaining).unwrap();
            client.process_new_packets().unwrap();
        }
        let mut finished = Vec::new();
        client.write_tls(&mut finished).unwrap();
        spent += start.elapsed();
        assert!(!client.is_handshaking());
        let mut remaining = finished.as_slice();
        while !remaining.is_empty() {
            server.read_tls(&mut remaining).unwrap();
            server.process_new_packets().unwrap();
        }
        if !bulk {
            return spent;
        }
        spent = Duration::ZERO;
        let wire = serve(&mut server, &payload);
        let start = Instant::now();
        let mut received = 0;
        let mut buffer = vec![0; RECORD_BYTES];
        for part in wire.chunks(RECORD_BYTES + 64) {
            let mut remaining = part;
            while !remaining.is_empty() {
                client.read_tls(&mut remaining).unwrap();
                client.process_new_packets().unwrap();
            }
            while let Ok(n) = client.reader().read(&mut buffer) {
                if n == 0 {
                    break;
                }
                received += n;
            }
        }
        spent += start.elapsed();
        assert_eq!(received, payload.len());
        let start = Instant::now();
        let mut sent = Vec::new();
        for part in payload.chunks(RECORD_BYTES) {
            client.writer().write_all(part).unwrap();
            while client.wants_write() {
                client.write_tls(&mut sent).unwrap();
            }
        }
        spent += start.elapsed();
        std::hint::black_box(sent);
        spent
    };
    abba::compare("handshake", || vesper(false), || reference(false));
    abba::compare(
        "4 MiB receive and send",
        || vesper(true),
        || reference(true),
    );
}

/// ABBA timing of the SCRAM client-final computation against rsasl (the
/// PBKDF2 and HMAC work for one challenge). Run with `--ignored --nocapture`.
#[test]
#[ignore = "manual ABBA timing in an optimized build"]
fn scram_abba() {
    use std::time::Instant;
    for (mech, label) in [(SCRAM256, "SCRAM-SHA-256"), (SCRAM512, "SCRAM-SHA-512")] {
        let challenge_for =
            |nonce: &str| format!("r={nonce}server123,s=W22ZaJ0SNY7soEsUEjb6gQ==,i={ROUNDS}");
        let vesper = || {
            let nonce = port::scram_nonce().unwrap();
            let challenge = challenge_for(std::str::from_utf8(&nonce).unwrap());
            let start = Instant::now();
            let proof = port::scram_respond(
                mech == SCRAM512,
                USER.as_bytes(),
                PASSWORD.as_bytes(),
                &nonce,
                challenge.as_bytes(),
                ROUNDS,
            )
            .unwrap();
            let elapsed = start.elapsed();
            std::hint::black_box(proof);
            elapsed
        };
        let reference = || {
            let config = SASLConfig::with_credentials(None, USER.into(), PASSWORD.into()).unwrap();
            let mut session = SASLClient::new(config)
                .start_suggested(&[Mechname::parse(mech).unwrap()])
                .unwrap();
            let mut first = Vec::new();
            session.step(None, &mut first).unwrap();
            let (_, nonce) = std::str::from_utf8(&first)
                .unwrap()
                .rsplit_once(NONCE_FIELD)
                .unwrap();
            let challenge = challenge_for(nonce);
            let mut out = Vec::new();
            let start = Instant::now();
            session.step(Some(challenge.as_bytes()), &mut out).unwrap();
            let elapsed = start.elapsed();
            std::hint::black_box(out);
            elapsed
        };
        abba::compare(label, vesper, reference);
    }
}
