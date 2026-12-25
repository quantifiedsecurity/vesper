//! The oracle controls only the rustls endpoint. A connected Linux UDP
//! socket carries the retry messages while Vesper retains the private key.
#![cfg(target_os = "linux")]

// The crate's link arguments wrap the C allocator in every suite.
#[allow(dead_code)]
mod allocation;
#[path = "../../vesper-warp-tls/tests/common/mod.rs"]
mod common;

use common::*;
use oracle_warp_tls::retry_driver::{self as client, vesper__warp_2crypto__Cipher as Cipher};
use rustls::{
    crypto::{SupportedKxGroup, aws_lc_rs},
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer},
};
use std::{net::UdpSocket, os::fd::AsRawFd, sync::Arc, time::Duration};
use vesper_warp_tls::{QuicTls, ServerCids, ServerSetup, Side, Space, TransportParameters, rustls};

const LOOPBACK: &str = "127.0.0.1:0";
const MAX_UDP: usize = 65535;
const TIMEOUT: Duration = Duration::from_secs(3);
const ELAPSED_MS: u64 = 1;

fn server(group: &'static dyn SupportedKxGroup) -> ServerSetup {
    let mut provider = aws_lc_rs::default_provider();
    provider.kx_groups = vec![group];
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(provider))
        .with_protocol_versions(&[&rustls::version::TLS13])
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![CertificateDer::from(SERVER_CERT)],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(SERVER_KEY)),
        )
        .unwrap();
    ServerSetup::from_config(config, vec![ALPN.to_vec()])
        .unwrap()
        .with_zero_rtt()
}

fn peer(setup: &ServerSetup) -> Peer {
    let params = TransportParameters {
        initial_max_streams_bidi: 1,
        ..server_params()
    };
    let ids = ServerCids {
        original_dcid: ODCID,
        client_scid: CLIENT_SCID,
        retry_scid: None,
    };
    Peer::new(QuicTls::server(setup, &params, ids).unwrap(), CLIENT_SCID)
}

fn loopback() -> (UdpSocket, UdpSocket) {
    let a = UdpSocket::bind(LOOPBACK).unwrap();
    let b = UdpSocket::bind(LOOPBACK).unwrap();
    for (local, peer) in [(&a, &b), (&b, &a)] {
        local.connect(peer.local_addr().unwrap()).unwrap();
        local.set_read_timeout(Some(TIMEOUT)).unwrap();
    }
    (a, b)
}

fn fresh(peer: &mut Peer, cipher: Cipher, repeat: bool) -> client::QuicTls {
    let mut first = vec![];
    let mut tls = client::quic_tls_client_with_cipher(
        cipher,
        SERVER_NAME.as_bytes(),
        ALPN,
        &client_params().encode(Side::Client).unwrap(),
        &mut first,
    )
    .unwrap();
    run(&mut tls, peer, first, repeat);
    tls
}

fn run(tls: &mut client::QuicTls, peer: &mut Peer, first: Vec<u8>, repeat: bool) {
    let offset = first.len() as u64;
    peer.receive(vec![(Space::Initial, 0, first)]).unwrap();
    let mut retry = peer.send();
    assert_eq!(retry.len(), 1);
    let (kind, start, hrr) = retry.pop().unwrap();
    assert_eq!((kind, start), (Space::Initial, 0));
    let (client_fd, server_fd) = loopback();
    let mut flight = vec![];
    let result = std::thread::scope(|scope| {
        let exchange = scope.spawn(|| client::retry(tls, &hrr, client_fd.as_raw_fd(), ELAPSED_MS));
        let mut packet = vec![0; MAX_UDP];
        let n = server_fd.recv(&mut packet).unwrap();
        packet.truncate(n);
        peer.receive(vec![(Space::Initial, offset, packet)])
            .unwrap();
        for (space, at, data) in peer.send() {
            match space {
                Space::Initial => {
                    assert_eq!(at, hrr.len() as u64);
                    let reply = if repeat { &hrr } else { &data };
                    assert_eq!(server_fd.send(reply).unwrap(), reply.len());
                }
                Space::Handshake => {
                    assert_eq!(at, flight.len() as u64);
                    flight.extend(data);
                }
                Space::Data => panic!("unexpected post-handshake message"),
            }
        }
        exchange.join().unwrap()
    });
    if repeat {
        assert!(result.is_err());
    } else {
        assert!(result.unwrap());
        let finished = client::quic_tls_verified_server_flight(
            tls,
            &flight,
            TEST_CA,
            NOW_SECS,
            SERVER_SCID,
            ODCID,
            false,
            &[],
        )
        .unwrap();
        peer.receive(vec![(Space::Handshake, 0, finished)]).unwrap();
        assert!(peer.tls.is_handshake_confirmed());
        client::quic_tls_confirm(tls).unwrap();
    }
}

#[test]
fn rustls_requests_each_alternative_group() {
    use aws_lc_rs::kx_group::{SECP256R1, SECP384R1};
    // The first ClientHello has no share for these groups.
    for group in [SECP256R1, SECP384R1] {
        for cipher in [
            Cipher::Aes128Gcm,
            Cipher::Aes256Gcm,
            Cipher::ChaCha20Poly1305,
        ] {
            let mut tls = fresh(&mut peer(&server(group)), cipher, false);
            client::quic_tls_close(&mut tls);
        }
    }
}

#[test]
fn second_hello_retry_request_is_rejected() {
    let mut tls = fresh(
        &mut peer(&server(aws_lc_rs::kx_group::SECP256R1)),
        Cipher::Aes128Gcm,
        true,
    );
    client::quic_tls_close(&mut tls);
}

#[test]
fn resumed_retry_updates_binder_and_requeues_rejected_early_data() {
    const ISSUED_MS: u64 = 1_000;
    const RESUME_MS: u64 = ISSUED_MS + 10;
    const REQUEST: &[u8] = b"replayable request";
    const RTT_NS: u64 = 333_000_000;
    const MTU: usize = 1200;
    const HISTORY: u64 = 16;

    let setup = server(aws_lc_rs::kx_group::SECP384R1);
    let mut first = peer(&setup);
    let mut initial = fresh(&mut first, Cipher::Aes256Gcm, false);
    let mut tickets = vec![];
    for (space, at, data) in first.send() {
        assert_eq!(space, Space::Data);
        assert_eq!(at, tickets.len() as u64);
        tickets.extend(data);
    }
    let n = client::handshake_message_len(&tickets, 0).unwrap() as usize;
    let mut ticket = client::quic_tls_store_ticket(&initial, &tickets[..n], ISSUED_MS).unwrap();
    client::quic_tls_close(&mut initial);

    let mut hello = vec![];
    let mut tls = client::quic_tls_resume_client(
        &mut ticket,
        SERVER_NAME.as_bytes(),
        ALPN,
        &client_params().encode(Side::Client).unwrap(),
        RESUME_MS,
        true,
        &mut hello,
    )
    .unwrap();
    let len = REQUEST.len() as u64;
    let mut stream =
        client::quic_tls_begin_early(&mut tls, len, MTU as u64, RTT_NS, HISTORY).unwrap();
    assert_eq!(client::early_stream_offer(&mut stream, REQUEST, true), len);
    let bytes = client::quic_tls_send_early_stream(
        &mut tls,
        &mut stream,
        ODCID,
        CLIENT_SCID,
        0,
        &mut [0; MTU],
    )
    .unwrap();
    assert!(bytes > len);

    let mut second = peer(&setup);
    run(&mut tls, &mut second, hello, false);
    assert!(second.tls.is_resumed());
    let session = tls.as_ref().session();
    assert!(session.resumed());
    assert!(!session.accepted());
    assert!(session.early().is_empty());
    let path = client::quic_tls_finish_early(&tls, &mut stream).unwrap();
    assert_eq!(path.as_ref().next_pn(), 1);
    let send = path.as_ref().tx().state();
    assert_eq!((send.next, send.end), (0, len));
    client::quic_tls_close(&mut tls);
}
