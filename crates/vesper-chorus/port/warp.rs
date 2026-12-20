//! The host supplies public test credentials and independent VCS1 bytes.
//! Both peers, the loss schedule and the session monitors run in Vesper.
extern crate vesper_crypto_sys;

const ROOT: &[u8] = include_bytes!("../tests/fixtures/pki/chorus-ca.der");
const CLIENT: &[u8] = include_bytes!("../tests/fixtures/pki/node0.der");
const CLIENT_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node0.key.der");
const SERVER: &[u8] = include_bytes!("../tests/fixtures/pki/node1.der");
const SERVER_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node1.key.der");
const NODE_TWO: &[u8] = include_bytes!("../tests/fixtures/pki/node2.der");
const NODE_TWO_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node2.key.der");
const NODE_THREE: &[u8] = include_bytes!("../tests/fixtures/pki/node3.der");
const NODE_THREE_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node3.key.der");
const NODE_FOUR: &[u8] = include_bytes!("../tests/fixtures/pki/node4.der");
const NODE_FOUR_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node4.key.der");
const NODE_FIVE: &[u8] = include_bytes!("../tests/fixtures/pki/node5.der");
const NODE_FIVE_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node5.key.der");
const NODE_SIX: &[u8] = include_bytes!("../tests/fixtures/pki/node6.der");
const NODE_SIX_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/node6.key.der");
const OTHER_ROOT: &[u8] = include_bytes!("../tests/fixtures/pki/rogue-ca.der");
const OTHER_SERVER: &[u8] = include_bytes!("../tests/fixtures/pki/rogue-node1.der");
const OTHER_KEY: &[u8] = include_bytes!("../tests/fixtures/pki/rogue-node1.key.der");

const HEADER: &[u8] = b"VCS1\x00\x00\x00\x00\x00\x00\x04\xd2\x00\x00\x00\x01";
const FRAME: &[u8] = b"\x01\x00\x00\x00\x00\x00\x00\x00\x00\x03msg\x05bytes\x00\x00\x00\x03abc";
const ABANDON: &[u8] = b"\x02";

fn exchange(body: &[u8], expected: &[u8], malformed: &[u8], send_fin: bool) {
    assert!(
        chorus_warp::exercise(
            ROOT, CLIENT, CLIENT_KEY, SERVER, SERVER_KEY, body, expected, malformed, send_fin,
        )
        .unwrap()
    );
}

#[test]
fn wrong_names_and_unknown_issuers_fail_during_mutual_tls() {
    use chorus_warp::ExerciseError::vesper__warp_2tls__HandshakeError as Tls;
    use chorus_warp::vesper__warp_2tls__HandshakeError::UntrustedCertificate;

    let client = (CLIENT, CLIENT_KEY);
    let server = (SERVER, SERVER_KEY);
    let other = (OTHER_SERVER, OTHER_KEY);
    for (case, root, (c, ck), (s, sk)) in [
        ("wrong client name", ROOT, server, server),
        ("wrong server name", ROOT, client, client),
        ("unknown issuer", ROOT, client, other),
        ("wrong trust anchor", OTHER_ROOT, client, server),
    ] {
        assert_eq!(
            chorus_warp::exercise(root, c, ck, s, sk, &[], &[], &[], true),
            Err(Tls(UntrustedCertificate)),
            "{case}"
        );
    }
}

#[test]
fn enrollment_classifies_configuration_and_reports_the_failed_pair() {
    use chorus_warp::vesper__chorus_2warp__enrollment__EnrollmentStatus as Status;
    const NOW: u64 = 1_893_456_000;
    const EXPIRED: u64 = NOW + 200 * 365 * 86_400;
    const BUDGET: u32 = 300;
    const LOSS_PPM: u64 = 999_999;
    const SERVER_NAME: &str = "node1.chorus.test";
    const INVALID_NAME: &str = "not a dns name!";
    let client = (CLIENT, CLIENT_KEY);
    let server = (SERVER, SERVER_KEY);
    let third = (NODE_TWO, NODE_TWO_KEY);
    let rogue = (OTHER_SERVER, OTHER_KEY);
    let missing: (&[u8], &[u8]) = (&[], &[]);
    let good = (client, server, third);
    let with_bad_client = (rogue, server, third);
    let with_bad_server = (client, rogue, third);
    let wrong_third = (client, server, server);
    let wrong_client = (server, server, third);
    let incomplete = (client, server, missing);
    let valid = (SERVER_NAME, NOW, 0);
    let expired = (SERVER_NAME, EXPIRED, 0);
    let dropped = (SERVER_NAME, NOW, LOSS_PPM);
    let invalid = (INVALID_NAME, NOW, 0);
    for (root, (c, s, t), (name, time, loss), pair, expected) in [
        (ROOT, good, valid, (1, 2), Status::Authenticated),
        (ROOT, with_bad_client, valid, (0, 1), Status::Rejected),
        (ROOT, with_bad_server, valid, (0, 1), Status::Rejected),
        (ROOT, wrong_third, valid, (0, 2), Status::Rejected),
        (ROOT, wrong_client, valid, (0, 1), Status::Rejected),
        (OTHER_ROOT, good, valid, (0, 1), Status::Rejected),
        (ROOT, good, expired, (0, 1), Status::Rejected),
        (ROOT, good, dropped, (0, 1), Status::HandshakeTimeout),
        (ROOT, incomplete, valid, (0, 0), Status::MissingHosts),
        (&[], good, valid, (0, 0), Status::MissingRoots),
        (
            b"not a certificate",
            good,
            valid,
            (0, 0),
            Status::InvalidAnchor,
        ),
        (ROOT, good, invalid, (0, 1), Status::InvalidName),
    ] {
        let report = chorus_warp::enrollment_check(
            root, c.0, c.1, s.0, s.1, t.0, t.1, name, time, loss, BUDGET,
        )
        .unwrap();
        assert_eq!(
            (report.client.get(), report.server.get()),
            pair,
            "{report:?}"
        );
        assert_eq!(report.status.get(), expected, "{report:?}");
        if loss == LOSS_PPM {
            assert_eq!(report.elapsed, u64::from(BUDGET));
        }
    }
}

#[test]
fn vcs1_matches_the_wire_and_delivers_once_before_abandon() {
    exchange(b"abc", &[HEADER, FRAME, ABANDON].concat(), &[], true);
    exchange(&[], &[], &[], true);
}

#[test]
fn credit_limited_frame_survives_a_lost_initial_and_stream_packet() {
    const BODY_LEN: usize = 4096;
    exchange(&[0x5a; BODY_LEN], &[], &[], true);
}

#[test]
fn rejects_bad_header_and_partial_or_malformed_records() {
    for prefix in [b"X".as_slice(), b"VCS1\0\0\0\0\0\0\0\0\0\0\0\0"] {
        exchange(&[], &[], prefix, false);
    }
    const TOO_LONG_LABEL: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x41";
    const INVALID_LABEL: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x01\xff";
    const TOO_LONG_BODY: &[u8] = b"\x01\0\0\0\0\0\0\0\0\0\0\0\0\x20\x01";
    const TRUNCATED: &[u8] = b"\x01\0\0\0\0\0\0\0\0\0\0\0\0\0\x02a";
    for record in [
        b"\xff".as_slice(),
        TOO_LONG_LABEL,
        INVALID_LABEL,
        TOO_LONG_BODY,
        b"\x01\0\0\0\0\0\0\0\0\0\x41",
        b"\x01\0\0\0\0\0\0\0\0\0\x01\xff",
    ] {
        exchange(&[], &[], &[HEADER, record].concat(), false);
    }
    exchange(&[], &[], b"VCS", true);
    exchange(&[], &[], &[HEADER, TRUNCATED].concat(), true);
    exchange(b"abc", &[], &[HEADER, FRAME, b"\xff"].concat(), false);
}

#[test]
fn every_link_is_a_mutually_authenticated_tls_connection() {
    for seed in [1, 2, 3] {
        assert!(
            chorus_warp::four_hosts(
                ROOT,
                CLIENT,
                CLIENT_KEY,
                SERVER,
                SERVER_KEY,
                NODE_TWO,
                NODE_TWO_KEY,
                NODE_THREE,
                NODE_THREE_KEY,
                seed,
            )
            .unwrap(),
            "seed {seed}"
        );
    }
}

#[test]
fn connection_close_fails_sessions_on_both_hosts() {
    assert!(
        chorus_warp::close_session(
            ROOT,
            CLIENT,
            CLIENT_KEY,
            SERVER,
            SERVER_KEY,
            NODE_TWO,
            NODE_TWO_KEY
        )
        .unwrap()
    );
}

#[test]
fn frames_are_bound_to_the_sending_host() {
    for sender in [2, 0] {
        assert!(
            chorus_warp::placed_session(
                sender,
                ROOT,
                CLIENT,
                CLIENT_KEY,
                SERVER,
                SERVER_KEY,
                NODE_TWO,
                NODE_TWO_KEY
            )
            .unwrap(),
            "sender {sender}"
        );
    }
}

#[test]
fn abandoned_peer_is_observed_over_warp() {
    assert!(chorus_warp::abandoned_session(ROOT, CLIENT, CLIENT_KEY, SERVER, SERVER_KEY).unwrap());
}

#[test]
fn nary_choice_loop_over_lossy_warp() {
    // The reference's 20 Get results for the seed-7, 60-operation loop.
    const EXPECTED: &[u8] = &[0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 1, 1, 1];
    let answers = chorus_warp::kv_session(ROOT, CLIENT, CLIENT_KEY, SERVER, SERVER_KEY).unwrap();
    assert_eq!(answers, EXPECTED);
}

#[test]
fn fan_out_and_fan_in_replicate_slots_over_lossy_warp() {
    assert!(
        chorus_warp::replicate_slots(
            ROOT,
            CLIENT,
            CLIENT_KEY,
            SERVER,
            SERVER_KEY,
            NODE_TWO,
            NODE_TWO_KEY,
            NODE_THREE,
            NODE_THREE_KEY,
        )
        .unwrap()
    );
}

#[test]
fn two_buyer_uses_three_monitored_roles_on_a_lossy_mesh() {
    for (seed, price, budget, accepted) in
        [(1, 100, 60, true), (2, 100, 10, false), (3, 80, 40, true)]
    {
        assert!(
            chorus_warp::buyers(
                ROOT,
                CLIENT,
                CLIENT_KEY,
                SERVER,
                SERVER_KEY,
                NODE_TWO,
                NODE_TWO_KEY,
                seed,
                price,
                budget,
                accepted,
            )
            .unwrap(),
            "seed {seed}"
        );
    }
}

#[test]
fn binding_checks_nary_choices_and_fanout_before_opening_a_session() {
    assert!(chorus_warp::binding_shapes().unwrap());
}

#[test]
fn malformed_and_off_protocol_stream_bytes_are_typed_errors() {
    use chorus_warp::Injected::{HeaderDropped, RecordMalformed, WrongBranch, WrongEncoding};

    const KV_HEADER: &[u8] = b"VCS1\0\0\0\0\0\0\0\x05\0\0\0\x01";
    const TAG: &[u8] = b"\x09\x09\x09";
    const LABEL_LENGTH: &[u8] = b"\x01\0\0\0\0\0\0\0\0\xc8";
    const LABEL_UTF8: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x02\xff\xfe";
    const BODY_LENGTH: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x03Get\x03u64\xff\xff\xff\xff";
    const TRUNCATED: &[u8] = b"\x01\0\0";
    const VALUE: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x05Value\x03u64\0\0\0\x08\0\0\0\0\0\0\0\0";
    const GET: &[u8] = b"\x01\0\0\0\0\0\0\0\0\x03Get\x03u64\0\0\0\x02\0\0";
    let inject = |bytes: &[u8], seed| {
        chorus_warp::injected_stream(ROOT, CLIENT, CLIENT_KEY, SERVER, SERVER_KEY, bytes, seed)
            .unwrap()
    };
    for (seed, record, expected) in [
        (100, TAG, RecordMalformed),
        (101, LABEL_LENGTH, RecordMalformed),
        (102, LABEL_UTF8, RecordMalformed),
        (103, BODY_LENGTH, RecordMalformed),
        (104, TRUNCATED, RecordMalformed),
        (105, VALUE, WrongBranch),
        (106, GET, WrongEncoding),
    ] {
        assert_eq!(
            inject(&[KV_HEADER, record].concat(), seed),
            expected,
            "seed {seed}"
        );
    }
    assert_eq!(inject(b"XXXX and then some", 1), HeaderDropped);
}

#[test]
fn all_replica_links_authenticate_both_endpoints() {
    for (nodes, seed, pairs) in [(3, 3, 3), (5, 1, 10), (7, 4, 21)] {
        let observed = chorus_warp::cluster_links(
            ROOT,
            CLIENT,
            CLIENT_KEY,
            SERVER,
            SERVER_KEY,
            NODE_TWO,
            NODE_TWO_KEY,
            NODE_THREE,
            NODE_THREE_KEY,
            NODE_FOUR,
            NODE_FOUR_KEY,
            NODE_FIVE,
            NODE_FIVE_KEY,
            NODE_SIX,
            NODE_SIX_KEY,
            nodes,
            seed,
        )
        .unwrap();
        assert_eq!(observed, pairs, "{nodes} hosts");
    }
}

fn run_log(nodes: u32, seed: u64) -> chorus_warp::LogSummary {
    chorus_warp::replicated_log(
        ROOT,
        CLIENT,
        CLIENT_KEY,
        SERVER,
        SERVER_KEY,
        NODE_TWO,
        NODE_TWO_KEY,
        NODE_THREE,
        NODE_THREE_KEY,
        NODE_FOUR,
        NODE_FOUR_KEY,
        NODE_FIVE,
        NODE_FIVE_KEY,
        NODE_SIX,
        NODE_SIX_KEY,
        nodes,
        seed,
    )
    .unwrap_or_else(|error| panic!("replicated log seed {seed}, {nodes} hosts: {error:?}"))
    .to_value()
}

#[test]
fn replicated_log_converges_over_lossy_partitioned_warp_links() {
    let mut faults = 0;
    let mut rejected = 0;
    let mut dropped = 0;
    let mut retransmitted = 0;
    for (seed, nodes) in [(1, 5), (2, 5), (3, 3), (4, 7), (5, 5), (6, 3)] {
        let r = run_log(nodes, seed);
        assert!(r.checked, "seed {seed}: {r:?}");
        assert!(
            r.checks > 0 && r.leaders > 0 && r.committed > 0,
            "seed {seed}: {r:?}"
        );
        assert!(r.settled, "seed {seed}");
        assert_eq!(r.open_streams, 0, "seed {seed}");
        assert_eq!(r.streams_opened, r.streams_received, "seed {seed}");
        assert_eq!(r.events_dropped, 0, "seed {seed}");
        assert_eq!(r.faults, r.session_errors, "seed {seed}");
        faults += r.faults;
        rejected += r.rejected;
        dropped += r.dropped;
        retransmitted += r.stream_bytes_retransmitted;
    }
    assert!(faults > 0 && rejected > 0 && dropped > 0 && retransmitted > 0);
}

/// Outcomes of the deleted Rust replicated-log driver on the same seeds, host
/// counts and default network (5% loss, 150 per mille partitions), recorded
/// before its deletion. The schedule of terms, votes, appends and partitions
/// follows the shared consensus kernel, so these counts match whenever the
/// packet schedule leaves the same terms won. Which RPCs a lost packet faults
/// depends on the packet schedule, so faults, rejections and datagram counts
/// are not compared.
struct RustOutcome {
    nodes: u32,
    seed: u64,
    elections: u64,
    leaders: u64,
    granted: u64,
    appends: u64,
    proposals: u64,
    partitioned_links: u64,
    committed: u64,
    /// Whether the Vesper run follows the Rust schedule exactly.
    same_schedule: bool,
}

const RUST_OUTCOMES: [RustOutcome; 3] = [
    RustOutcome {
        nodes: 5,
        seed: 1,
        elections: 7,
        leaders: 6,
        granted: 19,
        appends: 180,
        proposals: 42,
        partitioned_links: 22,
        committed: 42,
        same_schedule: true,
    },
    RustOutcome {
        nodes: 7,
        seed: 3,
        elections: 8,
        leaders: 5,
        granted: 27,
        appends: 246,
        proposals: 34,
        partitioned_links: 31,
        committed: 34,
        same_schedule: true,
    },
    // The Vesper packet schedule hands different terms to different
    // candidates here (the Rust run won six terms and committed 42).
    RustOutcome {
        nodes: 5,
        seed: 7,
        elections: 7,
        leaders: 6,
        granted: 21,
        appends: 148,
        proposals: 42,
        partitioned_links: 20,
        committed: 42,
        same_schedule: false,
    },
];

#[test]
fn replicated_log_matches_the_recorded_rust_outcomes() {
    for rust in &RUST_OUTCOMES {
        let r = run_log(rust.nodes, rust.seed);
        let case = format!("seed {} on {} hosts: {r:?}", rust.seed, rust.nodes);
        assert!(r.checked && r.settled, "{case}");
        // Every proposal commits once the network heals, as in the Rust runs.
        assert_eq!(r.committed, r.proposals, "{case}");
        assert!(r.committed > 0 && r.leaders > 0, "{case}");
        if rust.same_schedule {
            assert_eq!(
                (
                    r.elections,
                    r.leaders,
                    r.granted,
                    r.appends,
                    r.proposals,
                    r.partitioned_links,
                    r.committed,
                ),
                (
                    rust.elections,
                    rust.leaders,
                    rust.granted,
                    rust.appends,
                    rust.proposals,
                    rust.partitioned_links,
                    rust.committed,
                ),
                "{case}"
            );
        }
    }
}

#[test]
fn replicated_log_is_deterministic_per_seed() {
    let a = run_log(5, 42);
    assert!(a.checked, "{a:?}");
    let b = run_log(5, 42);
    assert_eq!(a, b);
    let c = run_log(5, 43);
    assert_ne!(a.digest, c.digest);
}

#[test]
fn replicated_log_rejects_bad_configuration() {
    assert!(!chorus_warp::accepts_log_config(2, 32));
    assert!(!chorus_warp::accepts_log_config(8, 32));
    assert!(!chorus_warp::accepts_log_config(3, 0));
    assert!(chorus_warp::accepts_log_config(5, 32));
}
