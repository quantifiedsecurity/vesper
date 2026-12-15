//! Vesper owns the UDP sockets and mapped replay queues. The fixture
//! supplies the certificates and application bytes for each transport.
extern crate vesper_crypto_sys;

use std::net::{Ipv4Addr, Ipv6Addr};
use std::sync::RwLock;

use h3_live::{LiveError, vesper__warp_2tls__HandshakeError as HandshakeError};

// The generated object counts live allocations process-wide. Only the
// teardown check requires exclusive access. All other tests may overlap.
static LIVE: RwLock<()> = RwLock::new(());

const ROOT: &[u8] = include_bytes!(concat!(
    env!("VESPER_TEST_ROOT"),
    "/crates/vesper-warp-tls/tests/fixtures/test-ca.der"
));
const CERT: &[u8] = include_bytes!(concat!(
    env!("VESPER_TEST_ROOT"),
    "/crates/vesper-warp-tls/tests/fixtures/server.der"
));
const KEY: &[u8] = include_bytes!(concat!(
    env!("VESPER_TEST_ROOT"),
    "/crates/vesper-warp-tls/tests/fixtures/server.key.der"
));

fn exchange(
    ip: &[u8],
    root: &[u8],
    body: &[u8],
    datagram: &[u8],
    replay: bool,
) -> Result<bool, LiveError> {
    let a = h3_live::bind_loopback(ip).unwrap();
    let b = h3_live::bind_loopback(ip).unwrap();
    let left = h3_live::open_replay().unwrap();
    let right = h3_live::open_replay().unwrap();
    let mut links = h3_live::links(a, b, left, right, replay);
    let outcome = h3_live::live(&mut links, CERT, KEY, root, body, datagram);
    h3_live::close_links(links);
    outcome
}

#[test]
fn protected_http_echo_and_webtransport_datagrams_after_verified_handshake() {
    let _guard = LIVE.read().unwrap();
    for (body_len, datagram_len) in [(1, 1), (256, 63), (257, 64), (2048, 1024)] {
        let body: Vec<_> = (0..=u8::MAX).cycle().take(body_len).collect();
        let datagram: Vec<_> = (0..=u8::MAX).rev().cycle().take(datagram_len).collect();
        for ip in [
            Ipv4Addr::LOCALHOST.octets().as_slice(),
            Ipv6Addr::LOCALHOST.octets().as_slice(),
        ] {
            for replay in [false, true] {
                let outcome = exchange(ip, ROOT, &body, &datagram, replay);
                assert!(
                    matches!(outcome, Ok(true)),
                    "{ip:?} {body_len} {datagram_len} replay={replay} {outcome:?}"
                );
            }
        }
    }
}

#[test]
fn handshake_rejects_a_leaf_in_place_of_the_issuing_ca() {
    let _guard = LIVE.read().unwrap();
    assert!(matches!(
        exchange(
            &Ipv4Addr::LOCALHOST.octets(),
            CERT,
            b"never sent",
            b"never sent",
            false
        ),
        Err(LiveError::vesper__warp_2tls__HandshakeError(
            HandshakeError::UntrustedCertificate
        ))
    ));
}

#[test]
fn scheduled_channels_exchange_datagrams_over_udp_and_mapped_queues() {
    let _guard = LIVE.write().unwrap();
    for ip in [
        Ipv4Addr::LOCALHOST.octets().as_slice(),
        Ipv6Addr::LOCALHOST.octets().as_slice(),
    ] {
        for replay in [false, true] {
            let before = h3_live::live_allocations();
            let a = h3_live::bind_loopback(ip).unwrap();
            let b = h3_live::bind_loopback(ip).unwrap();
            let mut left = h3_live::open_replay().unwrap();
            let mut right = h3_live::open_replay().unwrap();
            let outcome =
                h3_live::scheduled(&a, &b, &mut left, &mut right, replay, CERT, KEY, ROOT);
            h3_live::close_replay(right);
            h3_live::close_replay(left);
            h3_live::close_loopback(b);
            h3_live::close_loopback(a);
            assert!(matches!(outcome, Ok(true)), "{ip:?} {replay} {outcome:?}");
            assert_eq!(h3_live::live_allocations(), before, "{ip:?} {replay}");
        }
    }
}

// Replay the deterministic cases in vesper-warp/tests/handshake_endpoint.rs.
// Each direction checks every byte and the FIN in the Vesper harness.
#[test]
fn scheduled_handshake_and_streams_tolerate_loss_and_reordering() {
    let _guard = LIVE.read().unwrap();
    const NO_SINGLE_DROP: u64 = 0;
    const HEAVY_LOSS: u64 = 400_000;
    const REORDER: u64 = 200_000;
    const FIRST_PACKETS: u64 = 6;
    let run = |seed, loss, reorder, victim, bytes| {
        let report = h3_live::lossy(seed, loss, reorder, victim, bytes, CERT, KEY, ROOT)
            .unwrap_or_else(|e| panic!("seed {seed}, drop {victim}, {e:?}"));
        assert!(
            report.confirmed,
            "handshake seed {seed}, drop {victim}, sent {}, lost {}",
            report.sent, report.dropped
        );
        assert!(
            report.complete,
            "stream seed {seed}, drop {victim}, {report:?}"
        );
        report
    };
    for victim in 1..=FIRST_PACKETS {
        let r = run(victim - 1, 0, 0, victim, 3_000);
        assert_eq!(r.dropped, 1);
    }
    let mut lost = 0;
    for seed in 100..140 {
        let r = run(seed, HEAVY_LOSS, REORDER, NO_SINGLE_DROP, 2_000);
        lost += r.handshake_drops;
    }
    assert!(lost > 40);
    for (seed, ppm) in [(11, 100_000), (12, 200_000), (13, 300_000), (14, 150_000)] {
        let r = run(seed, ppm, 100_000, NO_SINGLE_DROP, 60_000);
        assert!(r.dropped > 0 && r.delayed > 0);
    }
}

#[test]
fn retry_and_resumed_streams_survive_the_lifecycle_sweep() {
    let _guard = LIVE.read().unwrap();
    const LOSS_REORDER_PPM: [(u64, u64); 3] =
        [(50_000, 50_000), (150_000, 100_000), (250_000, 200_000)];
    const BODY: u64 = 8_000;
    const SEEDS: u64 = 12;
    const BOTH_CONNECTIONS: u64 = 2;
    let mut coalesced = 0;
    for seed in 0..SEEDS {
        let (loss, reorder) = LOSS_REORDER_PPM[seed as usize % LOSS_REORDER_PPM.len()];
        let retry = seed.is_multiple_of(2);
        let report = h3_live::lossy_lifecycle(seed, loss, reorder, retry, BODY, CERT, KEY, ROOT)
            .unwrap_or_else(|e| panic!("lifecycle seed {seed}: {e:?}"));
        assert!(
            report.confirmed && report.complete,
            "lifecycle seed {seed}: {report:?}"
        );
        assert!(
            report.resumed && report.early_sent,
            "early seed {seed}: {report:?}"
        );
        assert_eq!(report.retries, if retry { BOTH_CONNECTIONS } else { 0 });
        assert!(report.dropped > 0 && report.delayed > 0);
        coalesced += report.coalesced;
    }
    assert!(coalesced > 0);
}

#[test]
fn confirmation_and_superseded_packet_spaces() {
    let _guard = LIVE.read().unwrap();
    use h3_live::Rule;
    for rule in [Rule::LateInitial, Rule::LateHandshake, Rule::ConfirmWithAck] {
        assert!(
            h3_live::channel_rules(rule, CERT, KEY, ROOT).unwrap(),
            "{rule:?}"
        );
    }
}

#[test]
fn authenticated_stream_violations_close_with_the_offending_frame() {
    let _guard = LIVE.read().unwrap();
    use h3_live::Rule;
    for rule in [
        Rule::FlowViolation,
        Rule::StreamViolation,
        Rule::UnopenedStream,
        Rule::FinalSizeConflict,
        Rule::TruncatedStream,
        Rule::InvalidStreamCount,
    ] {
        assert!(
            h3_live::channel_rules(rule, CERT, KEY, ROOT).unwrap(),
            "{rule:?}"
        );
    }
}
