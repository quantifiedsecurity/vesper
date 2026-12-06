//! Connection lifecycle pieces for [`WarpEndpoint`](crate::endpoint::WarpEndpoint)
//! (wave six, issue #247): addresses, address-validation tokens (Retry and
//! NEW_TOKEN, RFC 9000 §8.1), stateless reset tokens (§10.3), connection
//! ID bookkeeping (§5.1) and path validation state (§8.2, §9).
//!
//! The endpoint is sans-IO and its UMEM frames carry QUIC datagrams only,
//! so the remote address of a datagram is metadata the caller supplies
//! ([`WarpEndpoint::set_rx_source`](crate::endpoint::WarpEndpoint::set_rx_source))
//! and the destination of a sent one is reported to the
//! [`TxTap`](crate::endpoint::TxTap). With no addresses supplied, a
//! connection has no path to validate or migrate and behaves as before.
//!
//! Cryptography: tokens are sealed with AES-256-GCM (`aes-gcm`), reset
//! tokens are HMAC-SHA-256 (`hkdf`'s `hmac` with `sha2`), keys come from
//! rustls's aws-lc-rs CSPRNG; comparisons use `subtle`. Nothing is
//! hand-rolled.

use std::net::{IpAddr, SocketAddr, SocketAddrV4, SocketAddrV6};

use crate::TransportErrorCode;
use crate::frame::{PATH_DATA_LEN, RESET_TOKEN_LEN};
use crate::header::MAX_CID_LEN;

/// A peer's UDP address, supplied by the caller's driver.
pub type PeerAddr = SocketAddr;

/// Fills `out` from rustls's provider CSPRNG (aws-lc-rs).
pub(crate) fn random(out: &mut [u8]) {
    if vesper_warp_tls::config::provider()
        .secure_random
        .fill(out)
        .is_err()
    {
        // aws-lc-rs's RNG does not fail in practice; a zero fill is still
        // safe for nonces under a key that is itself random or caller-set.
        out.fill(0);
    }
}

/// How a server validates client addresses before it commits state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AddressValidation {
    /// Accept every client Initial; the 3× amplification limit protects
    /// until a Handshake packet arrives (or a NEW_TOKEN token validates).
    #[default]
    Handshake,
    /// Answer a client Initial without a valid token with a Retry (RFC 9000
    /// §8.1.2); only a token-bearing Initial opens a connection.
    Retry,
}

/// Lifecycle parameters of an endpoint.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LifecycleConfig {
    /// Server: Retry policy.
    pub address_validation: AddressValidation,
    /// How long a Retry token stays valid.
    pub retry_token_lifetime_ns: u64,
    /// Server: issue a NEW_TOKEN token after confirmation (0 disables),
    /// valid this long.
    pub new_token_lifetime_ns: u64,
    /// Answer short-header packets for unknown connection IDs with a
    /// stateless reset and advertise reset tokens (RFC 9000 §10.3).
    pub stateless_reset: bool,
    /// Our `active_connection_id_limit` (2..=8): connection IDs we accept
    /// from the peer. We issue `min(peer limit, this) - 1` extra IDs.
    pub active_connection_id_limit: u8,
    /// Allow the peer to migrate (we advertise `disable_active_migration`
    /// when false) and allow [`WarpEndpoint::migrate`](crate::endpoint::WarpEndpoint::migrate).
    pub migration: bool,
    /// Datagrams held while the keys to open them are not installed yet
    /// (RFC 9001 §5.7), endpoint-wide. 0 drops them.
    pub buffered_datagrams: u8,
    // Wave seven (issue #330).
    /// Server: advertise these addresses in `preferred_address` (RFC 9000
    /// §9.6, §18.2) with a connection ID of sequence 1, and move a client
    /// that validates one there.
    pub preferred_address: Option<PreferredAddressConfig>,
    /// Client: probe the server's `preferred_address` after the handshake
    /// is confirmed and move there once the path is validated (RFC 9000
    /// §9.6.1). On by default.
    pub follow_preferred_address: bool,
}

/// The server addresses a `preferred_address` transport parameter offers.
/// At least one must be set; an unset family is sent as all zeros.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PreferredAddressConfig {
    pub ipv4: Option<SocketAddrV4>,
    pub ipv6: Option<SocketAddrV6>,
}

impl PreferredAddressConfig {
    /// Is `addr` one of these addresses?
    pub fn contains(&self, addr: PeerAddr) -> bool {
        match addr {
            SocketAddr::V4(a) => self.ipv4 == Some(a),
            SocketAddr::V6(a) => self.ipv6 == Some(a),
        }
    }

    pub(crate) fn encode(
        &self,
        connection_id: vesper_warp_tls::ConnectionId,
        stateless_reset_token: [u8; RESET_TOKEN_LEN],
    ) -> vesper_warp_tls::PreferredAddress {
        let (ipv4, ipv4_port) = self
            .ipv4
            .map_or(([0; IPV4_LEN], 0), |a| (a.ip().octets(), a.port()));
        let (ipv6, ipv6_port) = self
            .ipv6
            .map_or(([0; IPV6_LEN], 0), |a| (a.ip().octets(), a.port()));
        vesper_warp_tls::PreferredAddress {
            ipv4,
            ipv4_port,
            ipv6,
            ipv6_port,
            connection_id,
            stateless_reset_token,
        }
    }
}

/// Client: the address of a received `preferred_address` to probe: the
/// family of the current path when the server offers it, else the other
/// one. An all-zero address or port means the family is not offered
/// (RFC 9000 §18.2). `None` when neither is usable.
pub(crate) fn choose_preferred(
    pa: &vesper_warp_tls::PreferredAddress,
    current: Option<PeerAddr>,
) -> Option<PeerAddr> {
    let v4 = (pa.ipv4 != [0; IPV4_LEN] && pa.ipv4_port != 0)
        .then(|| SocketAddr::V4(SocketAddrV4::new(pa.ipv4.into(), pa.ipv4_port)));
    let v6 = (pa.ipv6 != [0; IPV6_LEN] && pa.ipv6_port != 0)
        .then(|| SocketAddr::V6(SocketAddrV6::new(pa.ipv6.into(), pa.ipv6_port, 0, 0)));
    match crate::ported::binding::lifecycle_choose_preferred(
        v4.is_some(),
        v6.is_some(),
        matches!(current, Some(SocketAddr::V6(_))),
    ) {
        1 => v4,
        2 => v6,
        _ => None,
    }
}

impl Default for LifecycleConfig {
    fn default() -> Self {
        Self {
            address_validation: AddressValidation::Handshake,
            retry_token_lifetime_ns: 10_000_000_000,
            new_token_lifetime_ns: 24 * 3_600_000_000_000,
            stateless_reset: true,
            active_connection_id_limit: 4,
            migration: true,
            buffered_datagrams: 8,
            preferred_address: None,
            follow_preferred_address: true,
        }
    }
}

/// Largest `active_connection_id_limit` we store CIDs for.
pub const MAX_ACTIVE_CIDS: usize = 8;

/// A token's leading kind byte (also the AEAD's associated data).
pub(crate) const TOKEN_KIND_LEN: usize = 1;
pub(crate) const TOKEN_RETRY: u8 = 1;
pub(crate) const TOKEN_NEW: u8 = 2;
pub(crate) const NONCE_LEN: usize = 12;
pub(crate) const TAG_LEN: usize = 16;
/// The address bytes a token binds: family, 16 address bytes and the port.
pub(crate) const ADDR_LEN: usize = ADDR_PORT + PORT_LEN;
/// Offsets in those bytes: the family tag, then the address (an IPv4 one
/// zero-padded to IPv6 length), then the big-endian port.
const ADDR_FAMILY: usize = 0;
const ADDR_IP: usize = ADDR_FAMILY + 1;
const ADDR_PORT: usize = ADDR_IP + IPV6_LEN;
const IPV4_LEN: usize = 4;
const IPV6_LEN: usize = 16;
const PORT_LEN: usize = 2;
/// Family tags of an IPv4 and an IPv6 address (no address leaves all the
/// bytes zero).
const ADDR_FAMILY_V4: u8 = 4;
const ADDR_FAMILY_V6: u8 = 6;
/// The plain text's layout: issued_ns (8 bytes), the address, the ODCID
/// length byte and the ODCID.
pub(crate) const PLAIN_ADDR: usize = 8;
pub(crate) const PLAIN_ODCID_LEN: usize = PLAIN_ADDR + ADDR_LEN;
pub(crate) const PLAIN_ODCID: usize = PLAIN_ODCID_LEN + 1;
/// The longest plain text: the fixed fields and a full-length ODCID.
pub(crate) const TOKEN_PLAIN_MAX: usize = PLAIN_ODCID + MAX_CID_LEN;
/// Longest token this endpoint issues.
pub const MAX_TOKEN_LEN: usize = TOKEN_KIND_LEN + NONCE_LEN + TOKEN_PLAIN_MAX + TAG_LEN;

/// Whether a token claims to come from our Retry (its kind byte is not
/// secret); such a token must validate or the Initial is dropped.
pub(crate) fn is_retry_token(token: &[u8]) -> bool {
    token.first() == Some(&TOKEN_RETRY)
}

/// What a validated token says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TokenKind {
    /// From our Retry: the client's original Destination Connection ID.
    Retry { odcid: [u8; MAX_CID_LEN], len: u8 },
    /// From our NEW_TOKEN.
    NewToken,
}

/// Why a token was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenError {
    /// Not ours, corrupted or forged (AEAD failure).
    Invalid,
    /// Ours, but past its lifetime.
    Expired,
    /// Ours, but issued to another address.
    WrongAddress,
}

/// The [`ADDR_LEN`] address bytes a token binds: family (4, 6 or 0 for none), the
/// address and the port.
pub(crate) fn encode_addr(addr: Option<PeerAddr>, out: &mut [u8; ADDR_LEN]) {
    match addr {
        None => crate::ported::binding::lifecycle_encode_addr(0, &[], 0, out),
        Some(a) => match a.ip() {
            IpAddr::V4(ip) => crate::ported::binding::lifecycle_encode_addr(
                ADDR_FAMILY_V4,
                &ip.octets(),
                u64::from(a.port()),
                out,
            ),
            IpAddr::V6(ip) => crate::ported::binding::lifecycle_encode_addr(
                ADDR_FAMILY_V6,
                &ip.octets(),
                u64::from(a.port()),
                out,
            ),
        },
    }
}

pub(crate) use crate::imp::lifecycle::token_eq;
pub use crate::imp::lifecycle::{ResetKey, TokenKey};

/// Smallest stateless reset we send, and smallest datagram we treat as a
/// possible reset (RFC 9000 §10.3: 5 unpredictable bytes and the token).
pub const MIN_STATELESS_RESET: usize = 21;

/// Sequence number of the connection ID a `preferred_address` carries
/// (RFC 9000 §5.1.1).
pub(crate) const PREFERRED_ADDRESS_CID_SEQ: u64 = 1;

/// A connection ID we issued (RFC 9000 §5.1.1).
#[derive(Debug, Clone, Copy)]
pub(crate) struct LocalCid {
    pub seq: u64,
    pub cid: vesper_warp_shard::ConnectionId,
}

/// A connection ID the peer issued, with its reset token.
#[derive(Debug, Clone, Copy)]
pub(crate) struct PeerCid {
    pub seq: u64,
    pub cid: vesper_warp_shard::ConnectionId,
    pub token: Option<[u8; RESET_TOKEN_LEN]>,
}

/// Connection-ID state of one connection.
#[derive(Debug, Clone)]
pub(crate) struct Cids {
    /// Extra IDs we issued, routed through the endpoint's `alt_cids`; the
    /// one the connection table is keyed by (sequence `table_seq`) is not
    /// listed here.
    pub local: [Option<LocalCid>; MAX_ACTIVE_CIDS],
    /// Sequence number of the ID the connection table is keyed by: 0 (the
    /// handshake ID) until the peer retires it, then the ID that replaced
    /// it in the table (RFC 9000 §5.1.2).
    pub table_seq: u64,
    /// The peer retired the table's ID and no replacement was available
    /// yet; it still routes until one is.
    pub table_retired: bool,
    pub next_local_seq: u64,
    /// IDs the peer issued, including the one in use.
    pub peer: [Option<PeerCid>; MAX_ACTIVE_CIDS],
    /// Sequence number of the peer ID we send to.
    pub active_peer_seq: u64,
    /// The peer's largest Retire Prior To.
    pub peer_retire_prior_to: u64,
    /// How many IDs we may issue (`min(peer limit, ours)`); 1 until the
    /// peer's transport parameters arrive.
    pub issue_limit: u64,
}

impl Cids {
    pub fn new() -> Self {
        Self {
            local: [None; MAX_ACTIVE_CIDS],
            table_seq: 0,
            table_retired: false,
            next_local_seq: 1,
            peer: [None; MAX_ACTIVE_CIDS],
            active_peer_seq: 0,
            peer_retire_prior_to: 0,
            issue_limit: 1,
        }
    }

    pub fn active_local(&self) -> usize {
        crate::ported::binding::lifecycle_cids_active_local(
            self.table_retired,
            self.local.iter().flatten().count() as u64,
        ) as usize
    }

    /// Records a peer ID; `Err` for a RFC 9000 §5.1.1 violation
    /// (CONNECTION_ID_LIMIT_ERROR or PROTOCOL_VIOLATION).
    pub fn add_peer(&mut self, c: PeerCid, limit: usize) -> Result<(), u64> {
        let mut seqs = [0u64; MAX_ACTIVE_CIDS];
        let mut cids_match = [false; MAX_ACTIVE_CIDS];
        let mut n = 0usize;
        for e in self.peer.iter().flatten() {
            seqs[n] = e.seq;
            cids_match[n] = e.cid == c.cid;
            n += 1;
        }
        match crate::ported::binding::lifecycle_cids_add_peer_check(
            &seqs[..n],
            &cids_match[..n],
            c.seq,
            self.peer_retire_prior_to,
            limit as u64,
            MAX_ACTIVE_CIDS as u64,
        ) {
            0 => {}
            1 => return Ok(()),
            2 => return Err(TransportErrorCode::ProtocolViolation.code()),
            _ => return Err(TransportErrorCode::ConnectionIdLimitError.code()),
        }
        if let Some(slot) = self.peer.iter_mut().find(|s| s.is_none()) {
            *slot = Some(c);
            Ok(())
        } else {
            Err(TransportErrorCode::ConnectionIdLimitError.code())
        }
    }

    /// The peer ID with sequence `seq`.
    pub fn peer_cid(&self, seq: u64) -> Option<&PeerCid> {
        self.peer.iter().flatten().find(|p| p.seq == seq)
    }

    /// An unused peer ID other than the active one (lowest sequence).
    pub fn spare_peer(&self) -> Option<PeerCid> {
        let mut seqs = [0u64; MAX_ACTIVE_CIDS];
        let mut peers = [None; MAX_ACTIVE_CIDS];
        let mut n = 0usize;
        for p in self.peer.iter().flatten() {
            seqs[n] = p.seq;
            peers[n] = Some(*p);
            n += 1;
        }
        let idx =
            crate::ported::binding::lifecycle_cids_spare_peer(&seqs[..n], self.active_peer_seq);
        if idx == u64::MAX {
            None
        } else {
            peers[idx as usize]
        }
    }

    /// Forgets the peer ID `seq`.
    pub fn remove_peer(&mut self, seq: u64) {
        for s in &mut self.peer {
            if s.is_some_and(|p| p.seq == seq) {
                *s = None;
            }
        }
    }

    /// Does any active peer ID's reset token match `tail`?
    pub fn reset_matches(&self, tail: &[u8]) -> bool {
        // Every entry is compared so timing does not reveal which matched.
        let mut hit = false;
        for p in self.peer.iter().flatten() {
            if let Some(t) = &p.token {
                hit |= token_eq(t, tail);
            }
        }
        hit
    }
}

/// Path validation in progress (RFC 9000 §8.2).
#[derive(Debug, Clone, Copy)]
pub(crate) struct PathProbe {
    pub addr: Option<PeerAddr>,
    pub challenge: [u8; PATH_DATA_LEN],
    /// When to give up.
    pub deadline_ns: u64,
    /// The validated path to return to if validation fails (server-side
    /// migration), else `None`.
    pub fallback: Option<Option<PeerAddr>>,
    /// When the last PATH_CHALLENGE was sent.
    pub sent_ns: u64,
    // Wave seven (issue #330).
    /// Our local address the challenge leaves from (server: its preferred
    /// address), `None` for the path's own.
    pub local: Option<PeerAddr>,
    /// The peer connection ID the challenge goes to, when not the active
    /// one (client: sequence 1, the preferred address's ID).
    pub dcid_seq: Option<u64>,
    /// Client: a probe of the server's preferred address; on success the
    /// connection moves there (RFC 9000 §9.6.1).
    pub preferred: bool,
    /// A challenge of this probe left below 1200 bytes (amplification
    /// limit): its response validates the address, not the MTU.
    pub unpadded_sent: bool,
    /// This is the expanded re-validation that follows (RFC 9000 §8.2.3).
    pub mtu_check: bool,
}

/// A connection's network path.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Path {
    /// Where we send; `None` when the caller supplies no addresses.
    pub remote: Option<PeerAddr>,
    /// Server: the local address we send from, once a client moved to our
    /// preferred address; `None` for the original one.
    pub local: Option<PeerAddr>,
    /// The path's address is validated (RFC 9000 §8).
    pub validated: bool,
    /// Bytes received on and sent to an unvalidated migrated path, for its
    /// 3× limit (RFC 9000 §9.3).
    pub received: u64,
    pub sent: u64,
}

impl Path {
    pub fn allows(&self, bytes: u64) -> bool {
        crate::ported::binding::handshake_amp_allows(
            self.validated,
            self.sent,
            self.received,
            bytes,
        )
    }
}

/// Does the address change only in its port (a NAT rebinding)? RFC 9000
/// §9.4 then lets the congestion controller and RTT estimate be kept.
pub(crate) fn port_only_change(a: Option<PeerAddr>, b: Option<PeerAddr>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.ip() == b.ip())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn addr(port: u16) -> Option<PeerAddr> {
        Some(SocketAddr::from(([192, 0, 2, 1], port)))
    }

    #[test]
    fn tokens_round_trip_and_refuse_what_they_must() {
        let key = TokenKey::from_bytes(&[7; 32]);
        let mut odcid = [0u8; 20];
        odcid[..8].copy_from_slice(b"original");
        let kind = TokenKind::Retry { odcid, len: 8 };
        let mut t = [0u8; MAX_TOKEN_LEN];
        let n = key.seal(kind, addr(4433), 1_000, &mut t);
        assert_eq!(n, 1 + NONCE_LEN + 28 + 8 + TAG_LEN);
        assert!(is_retry_token(&t[..n]));
        let life = (10_000, 20_000);
        assert_eq!(key.open(&t[..n], addr(4433), 5_000, life), Ok(kind));
        assert_eq!(
            key.open(&t[..n], addr(4433), 11_001, life),
            Err(TokenError::Expired)
        );
        assert_eq!(
            key.open(&t[..n], addr(4434), 5_000, life),
            Err(TokenError::WrongAddress)
        );
        let other = TokenKey::from_bytes(&[8; 32]);
        assert_eq!(
            other.open(&t[..n], addr(4433), 5_000, life),
            Err(TokenError::Invalid)
        );
        let mut forged = t;
        forged[n - 1] ^= 1;
        assert_eq!(
            key.open(&forged[..n], addr(4433), 5_000, life),
            Err(TokenError::Invalid)
        );
        assert_eq!(
            key.open(&t[..n - 1], addr(4433), 5_000, life),
            Err(TokenError::Invalid)
        );

        let n = key.seal(TokenKind::NewToken, None, 1_000, &mut t);
        assert_eq!(n, 1 + NONCE_LEN + 28 + TAG_LEN);
        assert!(!is_retry_token(&t[..n]));
        assert_eq!(
            key.open(&t[..n], None, 20_999, life),
            Ok(TokenKind::NewToken)
        );
        assert_eq!(
            key.open(&t[..n], None, 21_001, life),
            Err(TokenError::Expired)
        );
        assert_eq!(key.open(&[], None, 0, life), Err(TokenError::Invalid));
    }

    #[test]
    fn reset_tokens_are_keyed_and_compared_whole() {
        let a = ResetKey::from_bytes(&[1; 32]);
        let b = ResetKey::from_bytes(&[2; 32]);
        let t = a.token(b"cid-one");
        assert_eq!(t, a.token(b"cid-one"));
        assert_ne!(t, a.token(b"cid-two"));
        assert_ne!(t, b.token(b"cid-one"));
        assert!(token_eq(&t, &t));
        assert!(!token_eq(&t, &t[..15]));
        let mut u = t;
        u[15] ^= 0x80;
        assert!(!token_eq(&t, &u));
    }

    /// `cargo test --release --lib -- --ignored --nocapture measure_tokens`
    /// (with and without `vesper-port`): one Retry token sealed and opened,
    /// and one reset token derived and compared, per iteration.
    #[test]
    #[ignore]
    fn measure_tokens() {
        let key = TokenKey::from_bytes(&[7; 32]);
        let reset = ResetKey::from_bytes(&[1; 32]);
        let kind = TokenKind::Retry {
            odcid: [9; 20],
            len: 20,
        };
        let mut t = [0u8; MAX_TOKEN_LEN];
        let iterations = 100_000u32;
        let mut best = [f64::MAX; 2];
        for _ in 0..7 {
            let start = std::time::Instant::now();
            for i in 0..iterations {
                let n = key.seal(kind, addr(4433), u64::from(i), &mut t);
                let opened = key.open(&t[..n], addr(4433), u64::from(i), (10, 10));
                assert_eq!(opened, Ok(kind));
            }
            best[0] = best[0].min(start.elapsed().as_nanos() as f64 / f64::from(iterations));
            let start = std::time::Instant::now();
            for i in 0..iterations {
                let r = reset.token(&i.to_be_bytes());
                assert!(token_eq(&r, &r));
            }
            best[1] = best[1].min(start.elapsed().as_nanos() as f64 / f64::from(iterations));
        }
        println!(
            "retry token seal+open {:.0} ns, reset token+compare {:.0} ns",
            best[0], best[1]
        );
    }

    #[test]
    fn cids_and_path_helpers_differential() {
        for &retired in &[false, true] {
            for local_count in 0..=8u64 {
                assert_eq!(
                    crate::ported::binding::lifecycle_cids_active_local(retired, local_count),
                    u64::from(!retired) + local_count
                );
            }
        }
        for &(validated, sent, received, bytes) in &[
            (false, 0u64, 0u64, 1u64),
            (false, 0, 100, 300),
            (false, 100, 100, 201),
            (true, 10_000, 0, 1_200),
            (false, u64::MAX - 5, u64::MAX, 10),
        ] {
            let p = Path {
                validated,
                sent,
                received,
                ..Path::default()
            };
            let expected = validated
                || sent.saturating_add(bytes)
                    <= received.saturating_mul(crate::handshake::AMPLIFICATION_FACTOR);
            assert_eq!(p.allows(bytes), expected);
        }
        let cid_a = vesper_warp_shard::ConnectionId::from_slice(&[1, 2, 3, 4]).unwrap();
        let cid_b = vesper_warp_shard::ConnectionId::from_slice(&[5, 6, 7, 8]).unwrap();
        let mut cids = Cids::new();
        assert!(cids.spare_peer().is_none());
        assert_eq!(
            cids.add_peer(
                PeerCid {
                    seq: 0,
                    cid: cid_a,
                    token: None,
                },
                2,
            ),
            Ok(())
        );
        assert_eq!(
            cids.add_peer(
                PeerCid {
                    seq: 0,
                    cid: cid_a,
                    token: None,
                },
                2,
            ),
            Ok(())
        );
        assert_eq!(
            cids.add_peer(
                PeerCid {
                    seq: 0,
                    cid: cid_b,
                    token: None,
                },
                2,
            ),
            Err(TransportErrorCode::ProtocolViolation.code())
        );
        assert_eq!(
            cids.add_peer(
                PeerCid {
                    seq: 2,
                    cid: cid_b,
                    token: None,
                },
                2,
            ),
            Ok(())
        );
        assert_eq!(cids.spare_peer().map(|p| p.seq), Some(2));
        assert_eq!(
            cids.add_peer(
                PeerCid {
                    seq: 3,
                    cid: cid_b,
                    token: None,
                },
                2,
            ),
            Err(TransportErrorCode::ConnectionIdLimitError.code())
        );

        let v4_addr = SocketAddr::from(([192, 0, 2, 10], 4433));
        let v6_addr = SocketAddr::from(([0x2001, 0xdb8, 0, 0, 0, 0, 0, 1], 8443));
        let mut buf_a = [0xffu8; ADDR_LEN];
        encode_addr(None, &mut buf_a);
        assert_eq!(buf_a, [0u8; ADDR_LEN]);
        encode_addr(Some(v4_addr), &mut buf_a);
        assert_eq!(buf_a[0], ADDR_FAMILY_V4);
        assert_eq!(&buf_a[1..5], &[192, 0, 2, 10]);
        assert_eq!(&buf_a[17..19], &4433u16.to_be_bytes());
        encode_addr(Some(v6_addr), &mut buf_a);
        assert_eq!(buf_a[0], ADDR_FAMILY_V6);
        assert_eq!(&buf_a[17..19], &8443u16.to_be_bytes());

        for &has_v4 in &[false, true] {
            for &has_v6 in &[false, true] {
                for &cur_v6 in &[false, true] {
                    let expected = if cur_v6 {
                        if has_v6 {
                            2
                        } else if has_v4 {
                            1
                        } else {
                            0
                        }
                    } else if has_v4 {
                        1
                    } else if has_v6 {
                        2
                    } else {
                        0
                    };
                    assert_eq!(
                        crate::ported::binding::lifecycle_choose_preferred(has_v4, has_v6, cur_v6),
                        expected
                    );
                }
            }
        }
    }
}
