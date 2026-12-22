//! Congestion-control adapters between the packet core's RFC 9002 recovery
//! and BBRv3 (vesper-warp-bbr), and from TCP (vesper-warp-tcp) to BBRv3.
//!
//! The Warp contract fixes one event vocabulary, but each crate defines its
//! own copy of the types, so this module converts between them and adds
//! what neither crate owns:
//!
//! * the per-packet [`PacketDeliveryState`] snapshot BBR returns on send and
//!   needs back on acknowledgement or loss (the contract assigns its
//!   attachment to integration);
//! * batching: recovery emits one `Acked` event per packet, while BBR's
//!   `GenerateRateSample` wants all packets newly acknowledged by one ACK
//!   frame together with that ACK's RTT sample.
//!
//! Both adapters keep their snapshots in buffers sized at construction, so
//! the steady state performs no heap allocation.

use std::collections::VecDeque;
use std::fmt;

use vesper_warp_bbr::{self as bbr, BbrConfig, BbrError, Bbrv3, PacketDeliveryState};
use vesper_warp_tcp::cc as tcp;

use crate::{PN_SPACES, PnSpace, recovery};

/// Packet core → BBRv3 conversion of a sent packet.
pub const fn bbr_sent(p: recovery::SentPacket) -> bbr::SentPacket {
    bbr::SentPacket {
        pn: p.pn,
        sent_ns: p.sent_ns,
        bytes: p.bytes,
        ack_eliciting: p.ack_eliciting,
        in_flight: p.in_flight,
    }
}

/// Packet core → BBRv3 conversion of an RTT sample.
pub const fn bbr_rtt(s: recovery::RttSample) -> bbr::RttSample {
    bbr::RttSample {
        latest_ns: s.latest_ns,
        min_ns: s.min_ns,
        smoothed_ns: s.smoothed_ns,
        ack_delay_ns: s.ack_delay_ns,
    }
}

/// TCP → BBRv3 conversion of an RTT sample.
pub const fn bbr_rtt_from_tcp(s: tcp::RttSample) -> bbr::RttSample {
    bbr::RttSample {
        latest_ns: s.latest_ns,
        min_ns: s.min_ns,
        smoothed_ns: s.smoothed_ns,
        ack_delay_ns: s.ack_delay_ns,
    }
}

/// Adapter failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CcError {
    /// The controller refused or rejected an input.
    Bbr(BbrError),
    /// More packets in flight than the snapshot buffer was sized for.
    TooManyInFlight { capacity: usize },
    /// More packets acknowledged by one ACK than the batch buffer holds.
    AckBatchFull { capacity: usize },
}

impl fmt::Display for CcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bbr(e) => write!(f, "BBRv3: {e}"),
            Self::TooManyInFlight { capacity } => {
                write!(f, "more than {capacity} packets in flight")
            }
            Self::AckBatchFull { capacity } => {
                write!(f, "more than {capacity} packets acknowledged at once")
            }
        }
    }
}
impl std::error::Error for CcError {}

impl From<BbrError> for CcError {
    fn from(e: BbrError) -> Self {
        Self::Bbr(e)
    }
}

/// A delivery-state snapshot keyed by packet number. `None` once taken.
#[derive(Debug, Clone, Copy)]
struct Snapshot {
    pn: u64,
    sent_ns: u64,
    bytes: u32,
    state: Option<PacketDeliveryState>,
}

/// Snapshots in increasing packet-number order, removed out of order and
/// compacted from the front (the same tombstone discipline as the packet
/// core's sent-packet list, so it never holds more entries than recovery tracks).
#[derive(Debug, Clone)]
struct Snapshots {
    entries: VecDeque<Snapshot>,
    capacity: usize,
}

impl Snapshots {
    fn new(capacity: usize) -> Self {
        Self {
            entries: VecDeque::with_capacity(capacity),
            capacity,
        }
    }

    fn pop_tombstones(&mut self) {
        while self.entries.front().is_some_and(|s| s.state.is_none()) {
            self.entries.pop_front();
        }
    }

    fn push(
        &mut self,
        pn: u64,
        sent_ns: u64,
        bytes: u32,
        state: PacketDeliveryState,
    ) -> Result<(), CcError> {
        self.pop_tombstones();
        if self.entries.len() >= self.capacity {
            return Err(CcError::TooManyInFlight {
                capacity: self.capacity,
            });
        }
        debug_assert!(self.entries.back().is_none_or(|b| b.pn < pn));
        self.entries.push_back(Snapshot {
            pn,
            sent_ns,
            bytes,
            state: Some(state),
        });
        Ok(())
    }

    fn get_mut(&mut self, pn: u64) -> Option<&mut Snapshot> {
        let mut pns = [0u64; 1024];
        let n = self.entries.len();
        if n <= pns.len() {
            for (k, s) in self.entries.iter().enumerate() {
                pns[k] = s.pn;
            }
            let i = crate::ported::binding::warp_find_pn(&pns[..n], pn);
            return if i == u64::MAX {
                None
            } else {
                self.entries.get_mut(i as usize)
            };
        }
        let i = self.entries.partition_point(|s| s.pn < pn);
        self.entries.get_mut(i).filter(|s| s.pn == pn)
    }

    fn take(&mut self, pn: u64) -> Option<PacketDeliveryState> {
        let state = self.get_mut(pn).and_then(|s| s.state.take());
        self.pop_tombstones();
        state
    }

    fn len(&self) -> usize {
        let mut flags = [false; 1024];
        let n = self.entries.len();
        if n <= flags.len() {
            for (i, s) in self.entries.iter().enumerate() {
                flags[i] = s.state.is_some();
            }
            return crate::ported::binding::cc_snapshots_len(&flags[..n]) as usize;
        }
        self.entries.iter().filter(|s| s.state.is_some()).count()
    }
}

/// Default [`QuicBbr::with_max_lead_ns`]: one second.
pub const DEFAULT_MAX_LEAD_NS: u64 = 1_000_000_000;

/// [`QuicBbr`] snapshot buffer of each space; application data comes first.
const APP_SNAPSHOTS: usize = 0;
const INITIAL_SNAPSHOTS: usize = 1;
const HANDSHAKE_SNAPSHOTS: usize = 2;

/// BBRv3 driven by the packet core's [`recovery::LossRecovery`] events.
///
/// Per ACK frame: [`QuicBbr::begin_ack`], every event the recovery sink
/// produced in order through [`QuicBbr::on_event`], then
/// [`QuicBbr::end_ack`] with the ACK's RTT sample. Recovery emits ECN-CE
/// and losses before acknowledgements, so BBR sees `EcnCe` before the same
/// ACK's rate sample, as vesper-warp-bbr requires. Timeout-driven losses go
/// straight through [`QuicBbr::on_event`].
///
/// Initial and Handshake packets are in BBR's flight too, with their own
/// snapshot buffers (their packet numbers overlap the application space's):
/// use the `*_in` methods with their space.
#[derive(Debug, Clone)]
pub struct QuicBbr {
    bbr: Bbrv3,
    /// Application-data, Initial and Handshake snapshots (by `PnSpace`).
    spaces: [Snapshots; PN_SPACES],
    acked: Vec<bbr::Delivered>,
    /// Longest lead BBR's EDT schedule may have over the clock before the
    /// adapter paces from the clock instead (see [`QuicBbr::schedule_edt_ns`]).
    max_lead_ns: u64,
    /// The adapter's own schedule while BBR's is too far ahead.
    local_edt_ns: Option<u64>,
}

impl QuicBbr {
    /// `capacity` bounds packets in flight and packets per ACK; size it like
    /// [`recovery::RecoveryConfig::max_tracked_per_space`].
    pub fn new(config: BbrConfig, now_ns: u64, capacity: usize) -> Result<Self, CcError> {
        Ok(Self {
            bbr: Bbrv3::new(config, now_ns)?,
            spaces: [
                Snapshots::new(capacity),
                Snapshots::new(capacity),
                Snapshots::new(capacity),
            ],
            acked: Vec::with_capacity(capacity),
            max_lead_ns: DEFAULT_MAX_LEAD_NS,
            local_edt_ns: None,
        })
    }

    /// Sets the largest lead of BBR's pacing schedule over the clock (the
    /// endpoint uses its launch-queue horizon).
    #[must_use]
    pub fn with_max_lead_ns(mut self, ns: u64) -> Self {
        self.max_lead_ns = ns;
        self
    }

    /// The earliest departure for the next packet: BBR's, or the adapter's
    /// own schedule while BBR's is stale.
    pub fn next_edt_ns(&self, now_ns: u64) -> u64 {
        crate::ported::binding::cc_bbr_next_edt_ns(
            self.bbr.next_edt_ns(),
            now_ns,
            self.max_lead_ns,
            self.local_edt_ns.is_some(),
            self.local_edt_ns.unwrap_or(now_ns),
        )
    }

    /// The controller.
    pub const fn controller(&self) -> &Bbrv3 {
        &self.bbr
    }

    /// Packets whose snapshot is still held (every space).
    pub fn snapshots_held(&self) -> usize {
        self.spaces.iter().map(Snapshots::len).sum()
    }

    fn snaps(&mut self, space: PnSpace) -> &mut Snapshots {
        // Index 0 is the application space, so the original API keeps it.
        &mut self.spaces[match space {
            PnSpace::ApplicationData => APP_SNAPSHOTS,
            PnSpace::Initial => INITIAL_SNAPSHOTS,
            PnSpace::Handshake => HANDSHAKE_SNAPSHOTS,
        }]
    }

    /// Contract outputs.
    pub fn cwnd_bytes(&self) -> u32 {
        self.bbr.cwnd_bytes()
    }
    pub const fn pacing_rate_bytes_per_sec(&self) -> u64 {
        self.bbr.pacing_rate_bytes_per_sec()
    }
    /// §35.3 `advance_bbrv3_edt`: departure time for `bytes` sent at `now_ns`.
    ///
    /// A packet scheduled while BBR's pacing rate has collapsed (a tiny
    /// bandwidth sample under heavy loss) can push BBR's schedule tens of
    /// seconds ahead. Nothing then fits the launch horizon, nothing is in
    /// flight, no ACK brings a new sample, and the connection stalls until
    /// the clock catches up. While BBR's schedule leads the clock by more
    /// than `max_lead_ns`, the adapter paces from the clock at BBR's
    /// current rate instead, so packets keep flowing and BBR keeps getting
    /// samples.
    pub fn schedule_edt_ns(&mut self, bytes: u32, now_ns: u64) -> u64 {
        if crate::ported::binding::cc_bbr_lead_exceeded(
            self.bbr.next_edt_ns(),
            now_ns,
            self.max_lead_ns,
        ) {
            let delay = bbr::pacing_delay_ns(bytes, self.bbr.pacing_rate_bytes_per_sec());
            let (launch, next) = bbr::edt_step(self.local_edt_ns.unwrap_or(now_ns), now_ns, delay);
            // The adapter's schedule is itself held within `max_lead_ns`,
            // so a rate that collapses further cannot stall it the same way.
            self.local_edt_ns = Some(crate::ported::binding::cc_bbr_clamp_edt(
                next,
                now_ns,
                self.max_lead_ns,
            ));
            return launch;
        }
        self.local_edt_ns = None;
        self.bbr.schedule_edt_ns(bytes, now_ns)
    }
    /// The send guard (`bytes_in_flight < cwnd`).
    pub const fn can_send(&self) -> bool {
        self.bbr.can_send()
    }

    /// Records a send. `probe` packets (RFC 9002 PTO probes) bypass the
    /// congestion window. The snapshot is kept for in-flight packets only.
    pub fn on_packet_sent(
        &mut self,
        now_ns: u64,
        packet: recovery::SentPacket,
        probe: bool,
    ) -> Result<(), CcError> {
        self.on_packet_sent_in(PnSpace::ApplicationData, now_ns, packet, probe)
    }

    /// [`QuicBbr::on_packet_sent`] for a packet of `space`.
    pub fn on_packet_sent_in(
        &mut self,
        space: PnSpace,
        now_ns: u64,
        packet: recovery::SentPacket,
        probe: bool,
    ) -> Result<(), CcError> {
        let snaps = self.snaps(space);
        if packet.in_flight && snaps.entries.len() >= snaps.capacity {
            snaps.pop_tombstones();
            if snaps.entries.len() >= snaps.capacity {
                return Err(CcError::TooManyInFlight {
                    capacity: snaps.capacity,
                });
            }
        }
        let sent = bbr_sent(packet);
        let state = if probe {
            self.bbr.on_probe_packet_sent(now_ns, sent)?
        } else {
            self.bbr.on_packet_sent(now_ns, sent)?
        };
        if packet.in_flight {
            self.snaps(space)
                .push(packet.pn, packet.sent_ns, packet.bytes, state)?;
        }
        Ok(())
    }

    /// Keys for `space` were discarded (RFC 9002 §6.4): its packets leave
    /// BBR's flight. BBRv3 (vesper-warp-bbr) has no input for "removed without
    /// acknowledgement or loss", so they are delivered as one batch with
    /// no RTT sample; a discarded space holds at most a few packets.
    /// Returns how many were released.
    pub fn discard_space(&mut self, space: PnSpace, now_ns: u64) -> Result<usize, CcError> {
        self.acked.clear();
        let cap = self.acked.capacity();
        let mut batch = std::mem::take(&mut self.acked);
        for s in self.snaps(space).entries.drain(..) {
            if let Some(state) = s.state
                && batch.len() < cap
            {
                batch.push(bbr::Delivered {
                    packet: bbr::AckedPacket {
                        pn: s.pn,
                        sent_ns: s.sent_ns.min(now_ns),
                        bytes: s.bytes,
                    },
                    state,
                    previously_lost: false,
                });
            }
        }
        let n = batch.len();
        let result = if n == 0 {
            Ok(())
        } else {
            self.bbr.on_ack(now_ns, &batch, None)
        };
        batch.clear();
        self.acked = batch;
        result?;
        Ok(n)
    }

    /// Starts a new ACK batch.
    pub fn begin_ack(&mut self) {
        self.acked.clear();
    }

    /// One recovery event. `Acked` is buffered until [`QuicBbr::end_ack`];
    /// everything else is applied immediately.
    pub fn on_event(
        &mut self,
        now_ns: u64,
        event: recovery::CongestionEvent,
    ) -> Result<(), CcError> {
        self.on_event_in(PnSpace::ApplicationData, now_ns, event)
    }

    /// [`QuicBbr::on_event`] for an event of `space`.
    pub fn on_event_in(
        &mut self,
        space: PnSpace,
        now_ns: u64,
        event: recovery::CongestionEvent,
    ) -> Result<(), CcError> {
        use recovery::CongestionEvent as E;
        match event {
            E::Acked { packet } => {
                let Some(state) = self.snaps(space).take(packet.pn) else {
                    return Ok(());
                };
                if self.acked.len() == self.acked.capacity() {
                    return Err(CcError::AckBatchFull {
                        capacity: self.acked.capacity(),
                    });
                }
                self.acked.push(bbr::Delivered {
                    packet: bbr::AckedPacket {
                        pn: packet.pn,
                        // A probe leaves at once but is stamped no earlier
                        // than the last paced packet (recovery needs
                        // monotone send times), so its ACK can arrive
                        // "before" its stamp.
                        sent_ns: packet.sent_ns.min(now_ns),
                        bytes: packet.bytes,
                    },
                    state,
                    // The packet core never acknowledges a packet it declared lost.
                    previously_lost: false,
                });
                Ok(())
            }
            E::Lost { packet } => {
                let Some(state) = self.snaps(space).take(packet.pn) else {
                    return Ok(());
                };
                self.bbr.on_packet_lost(
                    now_ns,
                    bbr::LostPacket {
                        pn: packet.pn,
                        sent_ns: packet.sent_ns,
                        bytes: packet.bytes,
                    },
                    state,
                )?;
                Ok(())
            }
            E::EcnCe { count } => Ok(self.bbr.on_ecn_ce(now_ns, count)?),
            E::PersistentCongestion => Ok(self.bbr.on_persistent_congestion(now_ns)?),
            E::AppLimited => Ok(self.bbr.on_app_limited(now_ns)?),
        }
    }

    /// Delivers the batched acknowledgements with the ACK's RTT sample.
    pub fn end_ack(
        &mut self,
        now_ns: u64,
        rtt: Option<recovery::RttSample>,
    ) -> Result<(), CcError> {
        if self.acked.is_empty() && rtt.is_none() {
            return Ok(());
        }
        let result = self.bbr.on_ack(now_ns, &self.acked, rtt.map(bbr_rtt));
        self.acked.clear();
        Ok(result?)
    }

    /// The application ran out of data.
    pub fn on_app_limited(&mut self, now_ns: u64) -> Result<(), CcError> {
        Ok(self.bbr.on_app_limited(now_ns)?)
    }
}

/// A transmission's snapshot on the TCP side.
#[derive(Debug, Clone, Copy)]
struct TcpSnapshot {
    pn: u64,
    sent_ns: u64,
    state: PacketDeliveryState,
    /// Bytes not yet acknowledged (TCP can acknowledge a segment in parts).
    remaining: u32,
    /// Reported lost: its bytes already left BBR's flight.
    lost: bool,
}

/// Counters for inputs the TCP adapter could not apply. The
/// [`tcp::CongestionController`] trait has no error channel, so failures
/// are counted here instead of panicking.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TcpBbrStats {
    /// Inputs BBR rejected.
    pub bbr_errors: u64,
    /// Snapshots dropped because the buffer was full (oldest first).
    pub evicted: u64,
    /// Acknowledgements or losses for transmissions with no snapshot.
    pub unknown: u64,
}

/// BBRv3 behind vesper-warp-tcp's [`tcp::CongestionController`] trait.
///
/// Differences from the QUIC adapter, all forced by the TCP interface:
/// * TCP reports its RTT sample *after* that ACK's `Acked` events, so each
///   acknowledgement is delivered to BBR with the most recent sample seen
///   so far (one ACK late), and that sample is consumed once.
/// * Every acknowledgement is its own one-packet BBR batch.
/// * TCP gates sends on its own window (`pipe < cwnd`, plus forced
///   retransmissions and SYNs), so sends enter BBR without BBR's send
///   guard; otherwise the two flight counts would diverge.
/// * Partial acknowledgements are tracked per transmission and a
///   transmission acknowledged after being reported lost is passed as
///   `previously_lost`.
#[derive(Debug, Clone)]
pub struct TcpBbr {
    bbr: Bbrv3,
    snapshots: VecDeque<TcpSnapshot>,
    capacity: usize,
    rtt: Option<bbr::RttSample>,
    now_ns: u64,
    stats: TcpBbrStats,
    last_error: Option<BbrError>,
}

impl TcpBbr {
    /// `capacity` bounds outstanding transmissions with a snapshot; size it
    /// to the connection's `max_in_flight_segments` or more.
    pub fn new(config: BbrConfig, now_ns: u64, capacity: usize) -> Result<Self, BbrError> {
        Ok(Self {
            bbr: Bbrv3::new(config, now_ns)?,
            snapshots: VecDeque::with_capacity(capacity.max(1)),
            capacity: capacity.max(1),
            rtt: None,
            now_ns,
            stats: TcpBbrStats::default(),
            last_error: None,
        })
    }

    /// TCP defaults: [`BbrConfig::quic`] with the TCP offload budget.
    pub fn tcp_config(smss: u32) -> BbrConfig {
        BbrConfig {
            offload: bbr::OffloadModel::Tcp,
            ..BbrConfig::quic(smss)
        }
    }

    pub const fn controller(&self) -> &Bbrv3 {
        &self.bbr
    }
    pub const fn stats(&self) -> TcpBbrStats {
        self.stats
    }
    pub const fn last_error(&self) -> Option<BbrError> {
        self.last_error
    }

    fn clock(&mut self, now_ns: u64) -> u64 {
        self.now_ns = crate::ported::binding::cc_clock_advance(self.now_ns, now_ns);
        self.now_ns
    }

    fn note(&mut self, r: Result<(), BbrError>) {
        if let Err(e) = r {
            self.stats.bbr_errors += 1;
            self.last_error = Some(e);
        }
    }

    fn find(&self, pn: u64) -> Option<usize> {
        let mut pns = [0u64; 1024];
        let n = self.snapshots.len();
        if n <= pns.len() {
            for (k, s) in self.snapshots.iter().enumerate() {
                pns[k] = s.pn;
            }
            let i = crate::ported::binding::warp_find_pn(&pns[..n], pn);
            return if i == u64::MAX {
                None
            } else {
                Some(i as usize)
            };
        }
        let i = self.snapshots.partition_point(|s| s.pn < pn);
        (self.snapshots.get(i)?.pn == pn).then_some(i)
    }
}

impl tcp::CongestionController for TcpBbr {
    /// BBR's SMSS is fixed at construction; an MSS change is ignored.
    fn on_mss(&mut self, _smss: u32) {}

    fn on_sent(&mut self, p: tcp::SentPacket) {
        let now = self.now_ns;
        let sent = bbr::SentPacket {
            pn: p.pn,
            sent_ns: p.sent_ns,
            bytes: p.bytes,
            ack_eliciting: p.ack_eliciting,
            in_flight: p.in_flight,
        };
        match self.bbr.on_probe_packet_sent(now, sent) {
            Ok(state) if p.in_flight => {
                if self.snapshots.len() == self.capacity {
                    self.snapshots.pop_front();
                    self.stats.evicted += 1;
                }
                self.snapshots.push_back(TcpSnapshot {
                    pn: p.pn,
                    sent_ns: p.sent_ns,
                    state,
                    remaining: p.bytes,
                    lost: false,
                });
            }
            Ok(_) => {}
            Err(e) => self.note(Err(e)),
        }
    }

    fn on_rtt_sample(&mut self, sample: tcp::RttSample) {
        self.rtt = Some(bbr_rtt_from_tcp(sample));
    }

    fn on_event(&mut self, event: tcp::CongestionEvent, now_ns: u64) {
        let now = self.clock(now_ns);
        match event {
            tcp::CongestionEvent::Acked { packet, .. } => {
                let Some(i) = self.find(packet.pn) else {
                    self.stats.unknown += 1;
                    return;
                };
                let snap = self.snapshots[i];
                let mut step = [0u32; 2];
                let remove = crate::ported::binding::cc_tcp_ack_step(
                    packet.bytes,
                    snap.remaining,
                    &mut step,
                );
                let bytes = step[0];
                let delivered = bbr::Delivered {
                    packet: bbr::AckedPacket {
                        pn: packet.pn,
                        // TCP stamps a transmission with its departure time.
                        sent_ns: packet.sent_ns.min(now),
                        bytes,
                    },
                    state: snap.state,
                    previously_lost: snap.lost,
                };
                let rtt = self.rtt.take();
                let r = self.bbr.on_ack(now, &[delivered], rtt);
                self.note(r);
                let remaining = step[1];
                if remove {
                    self.snapshots.remove(i);
                } else {
                    self.snapshots[i].remaining = remaining;
                }
            }
            tcp::CongestionEvent::Lost { packet, .. } => {
                let Some(i) = self.find(packet.pn) else {
                    self.stats.unknown += 1;
                    return;
                };
                let snap = self.snapshots[i];
                if snap.lost {
                    return;
                }
                self.snapshots[i].lost = true;
                let lost = bbr::LostPacket {
                    pn: packet.pn,
                    sent_ns: packet.sent_ns.min(now),
                    bytes: snap.remaining,
                };
                let r = self.bbr.on_packet_lost(now, lost, snap.state);
                self.note(r);
            }
            tcp::CongestionEvent::EcnCe { count } => {
                let r = self.bbr.on_ecn_ce(now, count);
                self.note(r);
            }
            tcp::CongestionEvent::PersistentCongestion => {
                // An RTO: TCP marks every outstanding segment lost without
                // reporting each one and later retransmits them under new
                // transmission ids, so the old ids would never be resolved.
                // Report them lost here, then the RTO itself.
                for i in 0..self.snapshots.len() {
                    let snap = self.snapshots[i];
                    if snap.lost {
                        continue;
                    }
                    self.snapshots[i].lost = true;
                    let lost = bbr::LostPacket {
                        pn: snap.pn,
                        sent_ns: snap.sent_ns.min(now),
                        bytes: snap.remaining,
                    };
                    let r = self.bbr.on_packet_lost(now, lost, snap.state);
                    self.note(r);
                }
                let r = self.bbr.on_persistent_congestion(now);
                self.note(r);
            }
            tcp::CongestionEvent::AppLimited => {
                let r = self.bbr.on_app_limited(now);
                self.note(r);
            }
        }
    }

    fn cwnd_bytes(&self) -> u32 {
        self.bbr.cwnd_bytes()
    }

    fn pacing_rate_bytes_per_sec(&self) -> u64 {
        self.bbr.pacing_rate_bytes_per_sec()
    }

    fn schedule_edt_ns(&mut self, bytes: u32, now_ns: u64) -> u64 {
        let now = self.clock(now_ns);
        self.bbr.schedule_edt_ns(bytes, now)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn cc_bbr_next_edt_ns_differential() {
        for &bbr_edt in &[0u64, 500, 1000, 1500, u64::MAX - 10, u64::MAX] {
            for &now in &[0u64, 500, 1000, u64::MAX - 5] {
                for &lead in &[0u64, 100, 500, u64::MAX] {
                    for &has_local in &[false, true] {
                        for &local_edt in &[0u64, 777, 1234] {
                            let expected = if bbr_edt > now.saturating_add(lead) {
                                if has_local { local_edt } else { now }
                            } else {
                                bbr_edt
                            };
                            let got = crate::ported::binding::cc_bbr_next_edt_ns(
                                bbr_edt, now, lead, has_local, local_edt,
                            );
                            assert_eq!(got, expected);
                        }
                    }
                }
            }
        }
        for flags in [
            &[][..],
            &[true],
            &[false],
            &[true, false, true, true, false],
        ] {
            let expected = flags.iter().filter(|&&b| b).count();
            assert_eq!(
                crate::ported::binding::cc_snapshots_len(flags) as usize,
                expected
            );
        }
    }
}
