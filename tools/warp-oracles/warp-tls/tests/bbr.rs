//! Compare the Vesper scheduler against Warp's existing QuicBbr adapter.
// The crate's link arguments wrap the C allocator in every suite.
#[cfg(target_os = "linux")]
#[allow(dead_code)]
mod allocation;

use oracle_warp_tls::port;

use port::{vesper__warp__PktType as Kind, vesper__warp_2tls__recovery__Recovery as Recovery};
use vesper_warp::{
    PnSpace,
    cc::QuicBbr,
    frame::{AckFrame, AckRange, EcnCounts, Frame},
    recovery::{
        DEFAULT_MAX_ACK_DELAY_NS, HandshakeStatus, K_INITIAL_RTT_NS, LossRecovery, RecoveryConfig,
        SentPacket, TimeoutAction,
    },
};
use vesper_warp_bbr::BbrConfig;

const MTU: u32 = 1200;
const CAPACITY: usize = 16;
const ACK_EXPONENT: u8 = 3;
const MS: u64 = 1_000_000;
const MAX_LEAD_NS: u64 = 1_000;
const DATA: PnSpace = PnSpace::ApplicationData;
const ROUNDS: u64 = 80;

fn kind(space: PnSpace) -> Kind {
    match space {
        PnSpace::Initial => Kind::Initial,
        PnSpace::Handshake => Kind::Handshake,
        DATA => Kind::OneRtt,
    }
}

struct Trace {
    candidate: Recovery,
    recovery: LossRecovery,
    oracle: QuicBbr,
}

impl Trace {
    fn new() -> Self {
        let mut candidate = port::recovery_new(
            MTU.into(),
            DEFAULT_MAX_ACK_DELAY_NS,
            ACK_EXPONENT,
            K_INITIAL_RTT_NS,
            CAPACITY as u64,
        )
        .unwrap();
        assert!(port::recovery_stats(&candidate, 0).is_none());
        port::recovery_bbr(&mut candidate, MAX_LEAD_NS, 0).unwrap();
        assert!(port::recovery_bbr(&mut candidate, MAX_LEAD_NS, 0).is_err());
        let recovery = LossRecovery::new(
            RecoveryConfig {
                max_tracked_per_space: CAPACITY,
                ..RecoveryConfig::default()
            },
            HandshakeStatus::default(),
        );
        let oracle = QuicBbr::new(BbrConfig::quic(MTU), 0, CAPACITY)
            .unwrap()
            .with_max_lead_ns(MAX_LEAD_NS);
        Self {
            candidate,
            recovery,
            oracle,
        }
    }

    fn check(&self, now: u64) {
        let stats = port::recovery_stats(&self.candidate, now);
        let got = stats.as_ref().unwrap();
        let b = self.oracle.controller();
        assert_eq!(got.window, u64::from(self.oracle.cwnd_bytes()));
        assert_eq!(got.pacing_rate, self.oracle.pacing_rate_bytes_per_sec());
        assert_eq!(got.inflight, b.bytes_in_flight());
        assert_eq!(got.inflight, self.recovery.bytes_in_flight());
        assert_eq!(got.delivered, b.delivered_bytes());
        assert_eq!(got.lost, b.lost_bytes());
        assert_eq!(got.max_bw, b.max_bw());
        assert_eq!(got.min_rtt_ns, b.min_rtt_ns().unwrap_or(u64::MAX));
        assert_eq!(got.next_edt_ns, self.oracle.next_edt_ns(now));
        assert_eq!(
            port::recovery_can_send(&self.candidate, MTU.into()),
            b.can_send()
        );
    }

    fn confirm(&mut self, now: u64) {
        self.recovery.set_handshake_status(
            HandshakeStatus {
                confirmed: true,
                peer_completed_address_validation: true,
                ..HandshakeStatus::default()
            },
            now,
        );
        port::recovery_confirm(&mut self.candidate, now).unwrap();
    }

    fn send(&mut self, space: PnSpace, pn: u64, now: u64, flight: bool) {
        if flight {
            assert_eq!(
                port::recovery_schedule(&mut self.candidate, MTU, now),
                self.oracle.schedule_edt_ns(MTU, now)
            );
        }
        let packet = SentPacket {
            pn,
            sent_ns: now,
            bytes: MTU,
            ack_eliciting: flight,
            in_flight: flight,
        };
        let probe = !self.oracle.controller().can_send();
        self.oracle
            .on_packet_sent_in(space, now, packet, probe)
            .unwrap();
        self.recovery.on_packet_sent(space, packet).unwrap();
        port::recovery_sent(
            &mut self.candidate,
            kind(space),
            pn,
            now,
            MTU,
            flight,
            flight,
        )
        .unwrap();
        self.check(now);
    }

    fn ack(&mut self, space: PnSpace, from: u64, through: u64, now: u64, ce: u64) {
        let ranges = [AckRange {
            smallest: from,
            largest: through,
        }];
        let counts = (ce > 0).then_some(EcnCounts {
            ce,
            ..EcnCounts::default()
        });
        let ack = AckFrame::from_ranges(&ranges, 0, counts).unwrap();
        let mut packet = [0; MTU as usize];
        let n = Frame::Ack(ack).encode(&mut packet).unwrap();
        self.oracle.begin_ack();
        let outcome = self
            .recovery
            .on_ack_received(space, &ack, 0, now, &mut |e| {
                self.oracle.on_event_in(space, now, e).unwrap();
            })
            .unwrap();
        self.oracle.end_ack(now, outcome.rtt_sample).unwrap();
        assert_eq!(
            port::recovery_ack(&mut self.candidate, kind(space), &packet[..n], now).unwrap(),
            u64::from(outcome.newly_acked)
        );
        self.check(now);
    }

    fn discard(&mut self, space: PnSpace, now: u64) {
        self.oracle.discard_space(space, now).unwrap();
        let bytes = self.recovery.discard_space(space, now);
        assert_eq!(
            port::recovery_discard(&mut self.candidate, kind(space), now).unwrap(),
            bytes
        );
        self.check(now);
    }
}

#[test]
fn separate_spaces_and_discard_match_quic_bbr() {
    let mut t = Trace::new();
    for pn in 0..4 {
        for space in PnSpace::ALL {
            t.send(space, pn, MS, true);
        }
    }
    t.ack(PnSpace::Handshake, 0, 2, 5 * MS, 0);
    t.discard(PnSpace::Initial, 6 * MS);
    t.discard(PnSpace::Handshake, 7 * MS);
    t.confirm(8 * MS);
    t.ack(DATA, 0, 3, 10 * MS, 0);
    assert_eq!(t.oracle.snapshots_held(), 0);
}

#[test]
fn ack_loss_ecn_and_ring_reuse_match_quic_bbr() {
    let mut t = Trace::new();
    t.confirm(0);
    let mut now = MS;
    let mut pn = 0;
    for round in 0..ROUNDS {
        let start = pn;
        for _ in 0..6 {
            t.send(DATA, pn, now, true);
            pn += 1;
        }
        t.send(DATA, pn, now, false);
        pn += 1;
        now += 5 * MS;
        let first = if round.is_multiple_of(4) {
            start + 1
        } else {
            start
        };
        t.ack(DATA, first, start + 5, now, round / 8);
        t.ack(DATA, first, start + 5, now, round / 8);
        if round.is_multiple_of(5) {
            t.oracle.on_app_limited(now).unwrap();
            port::recovery_limited(&mut t.candidate, now).unwrap();
        }
        now += MS;
    }
    assert!(t.oracle.controller().lost_bytes() > 0);
    assert_eq!(t.oracle.snapshots_held(), 0);
}

#[test]
fn timer_loss_matches_quic_bbr() {
    let mut t = Trace::new();
    t.confirm(0);
    t.send(DATA, 0, MS, true);
    t.send(DATA, 1, MS, true);
    t.ack(DATA, 1, 1, 10 * MS, 0);
    let now = t.recovery.timer().unwrap().deadline_ns;
    let result = t
        .recovery
        .on_timeout(now, &mut |e| t.oracle.on_event(now, e).unwrap());
    assert!(matches!(
        result,
        TimeoutAction::LossDetected { lost: 1, .. }
    ));
    assert_eq!(
        port::recovery_timeout(&mut t.candidate, now)
            .unwrap()
            .lost
            .get(),
        1
    );
    t.check(now);
}
