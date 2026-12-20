//! Native Vesper vs Rust on both sides of the RFC 9000 parameter extension.
use crate::{common, port};
use port::vesper__warp_2tls__params__TransportParameterError as PortError;
use vesper_warp_crypto::MAX_CID_LEN;
use vesper_warp_tls::params::{MAX_ACK_DELAY_EXPONENT, MAX_ACK_DELAY_LIMIT_MS, MAX_STREAMS_LIMIT};
use vesper_warp_tls::varint::VARINT_MAX;
use vesper_warp_tls::{
    ConnectionId, PreferredAddress, Side, TransportParameterError as Error, TransportParameters,
};

pub(super) fn port_error(e: PortError) -> Error {
    match e {
        PortError::TruncatedParameter => Error::Truncated,
        PortError::DuplicateParameter { id } => Error::Duplicate(id),
        PortError::InvalidValue { id } => Error::InvalidValue(id),
        PortError::ServerOnly { id } => Error::ServerOnly(id),
        PortError::Missing { id } => Error::Missing(id),
        PortError::ConnectionIdMismatch { id } => Error::ConnectionIdMismatch(id),
        PortError::ParameterCidTooLong { len } => {
            Error::ConnectionIdTooLong(len.try_into().unwrap())
        }
    }
}

/// Compare the exact error (including the offending parameter ID) or all
/// canonical bytes. Arbitrary mutations can yield valid noncanonical lists.
fn compare(bytes: &[u8], side: Side) -> bool {
    let expected = TransportParameters::decode(bytes, side).and_then(|p| p.encode(side));
    let actual = port::canonical_parameters(bytes, side == Side::Server).map_err(port_error);
    assert_eq!(expected, actual, "{side:?} {bytes:02x?}");
    expected.is_ok()
}

fn full_server_params() -> TransportParameters {
    TransportParameters {
        original_destination_connection_id: Some(ConnectionId::new(common::ODCID).unwrap()),
        preferred_address: Some(PreferredAddress {
            ipv4: [192, 0, 2, 1],
            ipv4_port: 4433,
            ipv6: [0x20, 0x01, 0x0d, 0xb8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 1],
            ipv6_port: 4434,
            connection_id: ConnectionId::new(&[1, 2, 3, 4]).unwrap(),
            stateless_reset_token: [0x42; 16],
        }),
        retry_source_connection_id: Some(ConnectionId::new(&[7; 8]).unwrap()),
        max_udp_payload_size: 1452,
        ack_delay_exponent: MAX_ACK_DELAY_EXPONENT,
        max_ack_delay_ms: MAX_ACK_DELAY_LIMIT_MS - 1,
        active_connection_id_limit: 8,
        initial_max_streams_bidi: MAX_STREAMS_LIMIT,
        ..common::server_params()
    }
}

#[test]
fn rfc9221_transport_parameter_is_an_opt_in_extension() {
    const LIMIT: &[u8] = &[0x20, 2, 0x44, 0xb0];
    let base = common::client_params().encode(Side::Client).unwrap();
    let mut encoded = base.clone();
    encoded.extend_from_slice(LIMIT);
    assert_eq!(port::canonical_parameters(&encoded, false).unwrap(), base);
    assert_eq!(
        port::canonical_parameters_rfc9221(&encoded, false).unwrap(),
        encoded
    );
    encoded.extend_from_slice(LIMIT);
    assert!(port::canonical_parameters_rfc9221(&encoded, false).is_err());
}

#[test]
fn varint_and_connection_id_boundaries() {
    const VALUES: [u64; 8] = [0, 63, 64, 16383, 16384, 1073741823, 1073741824, VARINT_MAX];
    let cid = [0xf0; MAX_CID_LEN];
    for len in 0..=cid.len() {
        let scid = ConnectionId::new(&cid[..len]).unwrap();
        for value in VALUES {
            for (side, mut p) in [
                (Side::Client, common::client_params()),
                (Side::Server, full_server_params()),
            ] {
                p.initial_source_connection_id = Some(scid);
                p.max_idle_timeout_ms = value;
                p.initial_max_stream_data_uni = value;
                p.initial_max_data = value;
                p.initial_max_streams_uni = value.min(MAX_STREAMS_LIMIT);
                assert!(compare(&p.encode(side).unwrap(), side));
            }
        }
    }
}

#[test]
fn extensions_and_nonminimal_encodings() {
    // RFC 9000 §7.4.2. Repeated reserved and unknown IDs, a two-byte
    // encoding of 37 with non-minimal ID and length, explicit default.
    let mut wire = vec![0x40, 4, 0x40, 2, 0x40, 37, 10, 1, 3, 15, 0];
    for _ in 0..2 {
        wire.extend_from_slice(&[0x40, 0x78, 3, 1, 2, 3, 0x80, 1, 0, 0, 0]);
    }
    assert!(compare(&wire, Side::Client));
    wire.extend_from_slice(&[4, 1, 37]);
    assert!(!compare(&wire, Side::Client));
}

#[test]
fn every_truncation_and_single_bit_mutation() {
    let mut accepted = 0;
    let mut total = 0;
    for (side, p) in [
        (Side::Client, common::client_params()),
        (Side::Server, full_server_params()),
    ] {
        let mut wire = p.encode(side).unwrap();
        assert!(compare(&wire, side));
        accepted += 1;
        total += 1;
        for at in 0..wire.len() {
            accepted += usize::from(compare(&wire[..at], side));
            total += 1;
            for bit in 0..u8::BITS {
                wire[at] ^= 1 << bit;
                accepted += usize::from(compare(&wire, side));
                total += 1;
                wire[at] ^= 1 << bit;
            }
        }
    }
    eprintln!(
        "Transport parameter fixtures and mutations: {total} compared, {accepted} accepted, {} rejected",
        total - accepted
    );
}

// Time only the shared operation. The full TLS implementations differ
// in certificate policy and currently do not have comparable costs.
#[test]
#[ignore = "manual ABBA timing in an optimized build"]
fn parameter_round_trip_abba() {
    use std::hint::black_box;
    use std::time::Instant;
    const PAIRS: usize = 100_000;
    const SAMPLES: usize = 7;
    const NANOS_PER_SECOND: f64 = 1e9;
    let cases = [
        (
            common::client_params().encode(Side::Client).unwrap(),
            Side::Client,
        ),
        (
            full_server_params().encode(Side::Server).unwrap(),
            Side::Server,
        ),
    ];
    let measure = |f: fn(&[u8], Side) -> Vec<u8>| {
        let start = Instant::now();
        for _ in 0..PAIRS {
            for (bytes, side) in &cases {
                black_box(f(black_box(bytes), *side));
            }
        }
        start.elapsed().as_secs_f64()
    };
    let rust = |b: &[u8], side| {
        TransportParameters::decode(b, side)
            .unwrap()
            .encode(side)
            .unwrap()
    };
    let vesper = |b: &[u8], side| port::canonical_parameters(b, side == Side::Server).unwrap();
    for (bytes, side) in &cases {
        assert_eq!(rust(bytes, *side), vesper(bytes, *side));
    }
    let mut ratios = [0.0; SAMPLES];
    let mut pairs = Vec::with_capacity(SAMPLES);
    for ratio in &mut ratios {
        let a = measure(rust);
        let b = measure(vesper);
        let b2 = measure(vesper);
        let a2 = measure(rust);
        *ratio = (b + b2) / (a + a2);
        pairs.push(format!(
            "{}:{}",
            ((a + a2) * NANOS_PER_SECOND) as u64,
            ((b + b2) * NANOS_PER_SECOND) as u64
        ));
    }
    // The line `aspect ci flip-gate` reads: Rust and Vesper totals in nanoseconds.
    println!("flip-gate pairs parameters {}", pairs.join(" "));
    ratios.sort_by(f64::total_cmp);
    eprintln!(
        "transport parameters Vesper/Rust median {:.3}x, samples {ratios:?}",
        ratios[SAMPLES / 2]
    );
}
