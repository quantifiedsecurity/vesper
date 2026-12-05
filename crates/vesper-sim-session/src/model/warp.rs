//! The Vesper Warp simulation model (scenario version 3): source-level
//! `XdpNic` frames on the Warp software NIC ([`umem`](super::umem), backed by
//! `vesper-warp-umem`) and adversarial WAN links over [`link`](super::link).
//!
//! A NIC belongs to one process. Its **ingress** link carries datagrams from
//! scenario flows to the NIC's RX ring; its **egress** link carries the
//! replies source submits with `submit_paced_tx`. Flows emit seeded bulk
//! micro-bursts: every packet's kind (valid, unknown CID, truncated, long
//! header), packet number and source address are recorded. A NAT rebinding
//! event changes a flow's source address mid-flow.
//!
//! A submitted reply waits in the EDT launch queue and is posted to the NIC's
//! TX ring at its launch time (`max(edt, now)`), where it enters the egress
//! link, so egress queueing follows launch order. Each parked lease gets a
//! PTO timer at launch plus `pto_ns`. ACKs come back one of two ways:
//! - **timer ACK path** (no `ack_path`): an ACK timer per delivered copy of
//!   the reply, at its egress arrival plus `ack_return_ns`; the model retires
//!   the lease. ACKs cannot be lost or aggregated on this path.
//! - **datagram ACK path** (`ack_path`): the flow's peer records every reply
//!   it receives and aggregates them (an ACK after `ack_every` ack-eliciting
//!   packets or `max_ack_delay_ns` after the first unacknowledged one). Each
//!   ACK frame carries the peer's most recent `max_ranges` ranges and crosses
//!   the `ack_path.link` back to the NIC as a real datagram, where it can be
//!   lost, duplicated, reordered or tail-dropped, and lands in the RX ring
//!   like any other datagram. Leases retire only when source harvests the ACK
//!   and calls `on_ack` (or by PTO); a lost ACK is covered by a later one
//!   carrying the same ranges, or the PTO fires.
//!
//! A delivered egress copy counts against `max_in_flight` until its ACK timer
//! fires (timer path) or the peer receives it (datagram path). Whichever of
//! ACK and PTO comes first returns the frame to the fill ring; later ones are
//! recorded as stale timers. Retransmission is not modelled.
//!
//! Every choice is a [`WarpEvent`] in the model trace and is checked on
//! replay before it takes effect. UMEM conservation is checked after every
//! step.
use super::{
    link::{Fate, Link, LinkSpec, SplitMix64, Transmission, name_seed},
    umem::{
        self, Accounting, Datagram, FrameDesc, HostBug, LeaseDesc, RxDrop, SharedUmem, UmemError,
        UmemParams, ViewDesc,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::{Value as Json, json};
use std::collections::{BTreeMap, BTreeSet, VecDeque};

pub const MAX_NICS: usize = 4;
pub const MAX_LINKS: usize = 8;
pub const MAX_FLOWS: usize = 16;
pub const MAX_WARP_EVENTS: usize = 256;
pub const MAX_FRAMES: u32 = 4096;
/// The software NIC's largest chunk (`vesper_warp_umem::MAX_FRAME_SIZE`).
pub const MAX_FRAME_BYTES: u32 = vesper_warp_umem::MAX_FRAME_SIZE;
pub const MAX_ACK_RANGES: u32 = 64;
pub const MAX_ACK_EVERY: u32 = 1024;
pub const MAX_FLOW_PACKETS: u64 = 1 << 20;
pub const MAX_IN_FLIGHT: u64 = 1 << 16;

/// `sim_validate_warp_bounds` failure for the limits; any other code is a
/// NIC, link, flow or event count bound.
const WARP_BOUNDS_LIMITS: u8 = 1;
/// `sim_validate_warp_link_params` failure for a probability; any other code
/// is the bottleneck.
const LINK_PARAMS_PROBABILITY: u8 = 1;

/// Salt (`"WARP"` in ASCII) mixed into the scenario seed for flow generators.
const FLOW_SEED_SALT: u64 = 0x5741_5250;
/// Packet kind codes returned by `sim_warp_burst_packet`.
const PACKET_KIND_VALID: u8 = 0;
const PACKET_KIND_UNKNOWN_CID: u8 = 1;
const PACKET_KIND_TRUNCATED: u8 = 2;
const PACKET_KIND_LONG_HEADER: u8 = 3;
/// Action codes returned by `warp_peer_on_recv`.
const PEER_ACTION_NONE: u8 = 0;
const PEER_ACTION_SEND_ACK: u8 = 1;
const PEER_ACTION_ARM_DELAY: u8 = 2;
const PEER_ACTION_DELAY_OVERFLOW: u8 = 3;
/// Codes returned by `sim_validate_warp_ack_path`.
const ACK_PATH_OK: u8 = 0;
const ACK_PATH_BOUNDS: u8 = 1;
const ACK_PATH_TOO_LARGE: u8 = 2;
/// Codes returned by `sim_validate_warp_flow`.
const FLOW_OK: u8 = 0;
const FLOW_ERR_PPM: u8 = 1;
const FLOW_ERR_FRAME_OR_BURSTS: u8 = 2;
const FLOW_ERR_COUNT_OVERFLOW: u8 = 3;
const FLOW_ERR_LAST_BURST: u8 = 4;
const FLOW_ERR_PN_RANGE: u8 = 5;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarpSpec {
    pub limits: WarpLimits,
    pub nics: Vec<NicSpec>,
    pub links: Vec<LinkSpec>,
    #[serde(default)]
    pub flows: Vec<FlowSpec>,
    #[serde(default)]
    pub events: Vec<TimedWarpEvent>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WarpLimits {
    /// Datagrams in flight on all links together.
    pub max_in_flight: u64,
    /// Leases (submitted, not yet retired) per NIC.
    pub max_leases: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NicSpec {
    pub name: String,
    pub process: String,
    pub frames: u32,
    pub frame_bytes: u32,
    pub headroom: u32,
    pub rx_ring: u32,
    pub ingress: String,
    pub egress: String,
    /// Timer ACK path only: egress arrival to ACK.
    pub ack_return_ns: u64,
    pub pto_ns: u64,
    /// The datagram ACK path; absent means the timer ACK path.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ack_path: Option<AckPathSpec>,
}

/// Peers acknowledge replies with ACK datagrams over a lossy link.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AckPathSpec {
    /// The link ACK datagrams cross from the peer to this NIC.
    pub link: String,
    /// ACK after this many ack-eliciting packets (RFC 9000 §13.2.2 uses 2).
    pub ack_every: u32,
    /// Or this long after the first unacknowledged one.
    pub max_ack_delay_ns: u64,
    /// Ranges per ACK frame, most recent first.
    pub max_ranges: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FlowSpec {
    pub name: String,
    pub nic: String,
    pub cid: u64,
    pub src_addr: u32,
    pub src_port: u32,
    pub start_ns: u64,
    pub bursts: u64,
    /// Datagrams sent back to back in each burst.
    pub burst_packets: u32,
    pub burst_interval_ns: u64,
    pub payload_bytes: u32,
    pub first_pn: u64,
    #[serde(default)]
    pub malformed_ppm: u32,
    #[serde(default)]
    pub unknown_cid_ppm: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TimedWarpEvent {
    pub at_ns: u64,
    pub event: WarpFault,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WarpFault {
    /// The flow's NAT binding changes: later datagrams carry this source.
    NatRebind { flow: String, addr: u32, port: u32 },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PacketKind {
    Valid,
    UnknownCid,
    Truncated,
    LongHeader,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LeaseTimer {
    /// The timer ACK path.
    Ack,
    Pto,
    /// Source harvested an ACK datagram and called `on_ack`.
    SourceAck,
}

/// One Warp model transition or choice.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum WarpEvent {
    Emitted {
        flow: String,
        packet: u64,
        pkt_num: u64,
        kind: PacketKind,
        src_addr: u32,
        src_port: u32,
        len: u32,
        at_ns: u64,
    },
    Transmitted {
        link: String,
        packet: u64,
        duplicate_of: Option<u64>,
        transmission: Transmission,
        at_ns: u64,
    },
    RxArrived {
        nic: String,
        packet: u64,
        chunk: u32,
        at_ns: u64,
    },
    RxDropped {
        nic: String,
        packet: u64,
        reason: RxDrop,
        at_ns: u64,
    },
    Harvested {
        nic: String,
        task: String,
        chunk: u32,
        packet: u64,
        at_ns: u64,
    },
    Recycled {
        nic: String,
        task: String,
        chunk: u32,
        at_ns: u64,
    },
    TurnedAround {
        nic: String,
        task: String,
        chunk: u32,
        tx_len: u32,
        at_ns: u64,
    },
    Submitted {
        nic: String,
        task: String,
        lease: u64,
        chunk: u32,
        pkt_num_full: u64,
        edt_ns: u64,
        launch_ns: u64,
        pto_at_ns: u64,
        at_ns: u64,
    },
    /// The reply was posted to the TX ring, transmitted and completed, and
    /// entered the egress link; one timer ACK per delivered copy, or (on the
    /// datagram ACK path) one peer arrival per delivered copy.
    Launched {
        nic: String,
        lease: u64,
        ack_at_ns: Vec<u64>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        peer_at_ns: Vec<u64>,
        at_ns: u64,
    },
    /// A copy of a reply reached the flow's peer.
    PeerReceived {
        flow: String,
        pkt_num: u64,
        at_ns: u64,
    },
    /// The peer sent an ACK datagram for these inclusive ranges.
    AckSent {
        flow: String,
        packet: u64,
        pkt_num: u64,
        ranges: Vec<(u64, u64)>,
        len: u32,
        at_ns: u64,
    },
    /// Source passed a harvested datagram to `on_ack`.
    AckObserved {
        nic: String,
        task: String,
        chunk: u32,
        /// `Err` code when it was not a valid ACK.
        result: Result<(u64, u64), u32>,
        at_ns: u64,
    },
    Parked {
        nic: String,
        task: String,
        lease: u64,
        at_ns: u64,
    },
    Retired {
        nic: String,
        lease: u64,
        chunk: u32,
        by: LeaseTimer,
        at_ns: u64,
    },
    StaleTimer {
        nic: String,
        lease: u64,
        timer: LeaseTimer,
        at_ns: u64,
    },
    RxWaiting {
        nic: String,
        task: String,
        request: u64,
        timeout_at_ns: u64,
        at_ns: u64,
    },
    RxWoken {
        nic: String,
        request: u64,
        rx_len: u32,
        at_ns: u64,
    },
    RxWaitTimedOut {
        nic: String,
        request: u64,
        at_ns: u64,
    },
    RxWaitStale {
        nic: String,
        request: u64,
        at_ns: u64,
    },
    NatRebound {
        flow: String,
        from: (u32, u32),
        to: (u32, u32),
        at_ns: u64,
    },
}

/// A Warp model-internal timer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WarpTimer {
    Burst {
        flow: usize,
        burst: u64,
    },
    Arrive {
        packet: u64,
    },
    Fault(usize),
    Launch {
        nic: String,
        lease: u64,
    },
    Lease {
        nic: String,
        lease: u64,
        timer: LeaseTimer,
    },
    WaitTimeout {
        nic: String,
        request: u64,
    },
    /// A delivered reply copy reaches its flow's peer (datagram ACK path).
    PeerRecv {
        flow: usize,
        pkt_num: u64,
    },
    /// The peer's `max_ack_delay` expires.
    AckDelay {
        flow: usize,
        generation: u64,
    },
}
impl WarpTimer {
    pub fn describe(&self) -> String {
        match self {
            Self::Burst { flow, burst } => format!("warp:flow#{flow}:burst#{burst}"),
            Self::Arrive { packet } => format!("warp:arrive#{packet}"),
            Self::Fault(i) => format!("warp:event#{i}"),
            Self::Launch { nic, lease } => format!("warp:{nic}:launch#{lease}"),
            Self::Lease { nic, lease, timer } => format!("warp:{nic}:{timer:?}#{lease}"),
            Self::WaitTimeout { nic, request } => format!("warp:{nic}:wait#{request}"),
            Self::PeerRecv { flow, pkt_num } => format!("warp:flow#{flow}:peer#{pkt_num}"),
            Self::AckDelay { flow, generation } => {
                format!("warp:flow#{flow}:ack_delay#{generation}")
            }
        }
    }
}

/// The `XdpNic` (and helper) operations a binding may name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WarpOp {
    Harvest,
    View,
    Recycle,
    TurnAround,
    Submit,
    Park,
    SplitShortHeader,
    WaitRx,
    OnAck,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum WarpError {
    /// A forged, stale or misused value; the operation does not happen.
    Misuse(String),
    /// A budget would be exceeded.
    Budget(String),
    /// A frame is missing or duplicated: the host binding lost track of it.
    Conservation(String),
}

/// What a timer or operation asks the session to do after committing.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum WarpEffect {
    Spawn(WarpTimer, u64),
    /// Complete the parked `wait_rx` request with this RX occupancy.
    Wake {
        request: u64,
        rx_len: u32,
    },
}

pub(crate) struct OpResult {
    pub events: Vec<WarpEvent>,
    pub effects: Vec<WarpEffect>,
    /// `Some(response)` resumes at once; `None` parks on `park`.
    pub response: Option<Json>,
    pub park: Option<(WarpTimer, u64)>,
}

#[derive(Debug, Clone)]
pub(crate) struct NicState {
    /// Shared by every copy of the model state; see [`SharedUmem`].
    pub umem: SharedUmem,
    pub process: usize,
    pub ingress: String,
    pub egress: String,
    pub ack_return_ns: u64,
    pub pto_ns: u64,
    pub ack_path: Option<AckPathSpec>,
    pub waiters: VecDeque<u64>,
}
/// A flow's peer on the datagram ACK path.
#[derive(Debug)]
pub(crate) struct PeerState(crate::port::WarpPeerState);

impl Default for PeerState {
    fn default() -> Self {
        Self(crate::port::warp_peer_new())
    }
}

impl Clone for PeerState {
    fn clone(&self) -> Self {
        Self(crate::port::warp_peer_clone(&self.0))
    }
}
#[derive(Debug, Clone)]
pub(crate) struct FlowState {
    pub rng: SplitMix64,
    pub src: (u32, u32),
    pub next_pn: u64,
}
#[derive(Debug, Clone)]
pub(crate) struct WarpState {
    pub nics: BTreeMap<String, NicState>,
    pub links: BTreeMap<String, Link>,
    pub flows: Vec<FlowState>,
    pub peers: Vec<PeerState>,
    /// Ingress datagrams in flight, with their NIC.
    pub in_flight: BTreeMap<u64, (String, Datagram)>,
    pub next_packet: u64,
    pub max_in_flight: u64,
    /// Delivered egress copies whose ACK has not fired yet.
    pub egress_in_flight: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NicSnapshot {
    pub process: String,
    pub accounting: Accounting,
    pub leases: u64,
    pub waiting: Vec<u64>,
    /// Counters of the software NIC and its driver.
    pub softnic: SoftNicCounters,
}

/// What the `vesper-warp-umem` device and driver counted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SoftNicCounters {
    pub rx_delivered: u64,
    pub rx_dropped_no_buffer: u64,
    pub rx_dropped_ring_full: u64,
    pub tx_consumed: u64,
    pub completions_posted: u64,
    pub harvested: u64,
    pub tx_submitted: u64,
    pub completions: u64,
    pub retired: u64,
    pub leaks_detected: u64,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WarpSnapshot {
    pub nics: BTreeMap<String, NicSnapshot>,
    pub in_flight: u64,
    /// The Gilbert–Elliott state of each link.
    pub links_bad: BTreeMap<String, bool>,
}

fn fail<T>(message: impl Into<String>) -> Result<T, String> {
    Err(message.into())
}

/// A typed UMEM error: misuse by source, a budget, or (when the driver
/// refuses a call the adapter validated) a conservation failure.
fn umem_error(nic: &str, e: UmemError) -> WarpError {
    match e {
        UmemError::LeaseLimit { .. } => WarpError::Budget(format!("{nic}: {e:?}")),
        UmemError::Driver(_) => WarpError::Conservation(format!("{nic}: {e:?}")),
        e => WarpError::Misuse(format!("{nic}: {e:?}")),
    }
}

/// Check the Warp section. `crashing` names processes with crash faults.
pub(crate) fn validate(
    spec: &WarpSpec,
    process_index: &BTreeMap<String, usize>,
    crashing: &BTreeSet<String>,
    max_virtual_ns: u64,
) -> Result<(), String> {
    let l = &spec.limits;
    match crate::port::sim_validate_warp_bounds(
        l.max_in_flight,
        l.max_leases,
        spec.nics.len() as u64,
        spec.links.len() as u64,
        spec.flows.len() as u64,
        spec.events.len() as u64,
    ) {
        super::PORT_OK => {}
        WARP_BOUNDS_LIMITS => {
            return fail(format!(
                "warp limits must be positive, in-flight <= {MAX_IN_FLIGHT}, leases <= {MAX_FRAMES}"
            ));
        }
        _ => return fail("warp needs 1..=4 NICs and at most 8 links, 16 flows, 256 events"),
    }
    let mut links = BTreeSet::new();
    for link in &spec.links {
        if link.name.is_empty() || !links.insert(link.name.as_str()) {
            return fail(format!("link names must be unique: {:?}", link.name));
        }
        {
            let reorder_ppm = link.reorder.map_or(0, |r| u64::from(r.ppm));
            let [good_to_bad, bad_to_good, loss_good, loss_bad] =
                link.gilbert_elliott.map_or([0u64; 4], |g| {
                    [
                        u64::from(g.good_to_bad_ppm),
                        u64::from(g.bad_to_good_ppm),
                        u64::from(g.loss_good_ppm),
                        u64::from(g.loss_bad_ppm),
                    ]
                });
            match crate::port::sim_validate_warp_link_params(
                u64::from(link.loss_ppm),
                u64::from(link.duplicate_ppm),
                reorder_ppm,
                good_to_bad,
                bad_to_good,
                loss_good,
                loss_bad,
                u64::from(link.bottleneck.buffer_packets),
                link.bottleneck.rate_bytes_per_sec,
            ) {
                super::PORT_OK => {}
                LINK_PARAMS_PROBABILITY => {
                    return fail(format!("link {}: probabilities are ppm <= 10^6", link.name));
                }
                _ => {
                    return fail(format!(
                        "link {}: the bottleneck needs a positive buffer and rate",
                        link.name
                    ));
                }
            }
        }
    }
    let mut nics: BTreeMap<&str, &NicSpec> = BTreeMap::new();
    for nic in &spec.nics {
        if nic.name.is_empty() || nics.insert(&nic.name, nic).is_some() {
            return fail(format!("NIC names must be unique: {:?}", nic.name));
        }
        if !process_index.contains_key(&nic.process) {
            return fail(format!(
                "NIC {} names unknown process {}",
                nic.name, nic.process
            ));
        }
        if crashing.contains(&nic.process) {
            return fail(format!(
                "umem-softnic-v1 does not model a crash of NIC-owning process {}",
                nic.process
            ));
        }
        if nic.frames == 0 || nic.frames > MAX_FRAMES || nic.pto_ns == 0 {
            return fail(format!(
                "NIC {}: frames 1..={MAX_FRAMES}, pto > 0",
                nic.name
            ));
        }
        params(nic, l.max_leases)
            .validate()
            .map_err(|e| format!("NIC {}: {e}", nic.name))?;
        for link in [&nic.ingress, &nic.egress] {
            if !links.contains(link.as_str()) {
                return fail(format!("NIC {} names unknown link {link}", nic.name));
            }
        }
        if let Some(ack) = &nic.ack_path {
            if !links.contains(ack.link.as_str()) {
                return fail(format!(
                    "NIC {} names unknown ACK link {}",
                    nic.name, ack.link
                ));
            }
            match crate::port::sim_validate_warp_ack_path(
                ack.ack_every,
                ack.max_ack_delay_ns,
                ack.max_ranges,
                nic.frame_bytes,
                nic.headroom,
            ) {
                ACK_PATH_OK => {}
                ACK_PATH_BOUNDS => {
                    return fail(format!(
                        "NIC {}: ack_every 1..={MAX_ACK_EVERY}, max_ack_delay_ns > 0, max_ranges 1..={MAX_ACK_RANGES}",
                        nic.name
                    ));
                }
                ACK_PATH_TOO_LARGE => {
                    return fail(format!(
                        "NIC {}: an ACK datagram with {} ranges must fit a frame after the headroom",
                        nic.name, ack.max_ranges
                    ));
                }
                other => panic!("unexpected ack_path validation code {other}"),
            }
        }
    }
    for nic in spec.nics.iter().filter(|n| n.ack_path.is_some()) {
        let mut cids = BTreeSet::new();
        for flow in spec.flows.iter().filter(|f| f.nic == nic.name) {
            if !cids.insert(flow.cid) {
                return fail(format!(
                    "NIC {}: flows on a datagram ACK path need distinct connection IDs",
                    nic.name
                ));
            }
        }
    }
    let mut flows = BTreeSet::new();
    let mut packets = 0u64;
    for flow in &spec.flows {
        if flow.name.is_empty() || !flows.insert(flow.name.as_str()) {
            return fail(format!("flow names must be unique: {:?}", flow.name));
        }
        let nic = nics
            .get(flow.nic.as_str())
            .ok_or_else(|| format!("flow {} names unknown NIC {}", flow.name, flow.nic))?;
        let (flow_code, next_packets) = crate::port::sim_validate_warp_flow(
            flow.malformed_ppm,
            flow.unknown_cid_ppm,
            flow.payload_bytes,
            nic.frame_bytes,
            nic.headroom,
            flow.bursts,
            flow.burst_packets,
            flow.burst_interval_ns,
            flow.start_ns,
            flow.first_pn,
            max_virtual_ns,
            packets,
        );
        match flow_code {
            FLOW_OK => packets = next_packets,
            FLOW_ERR_PPM => {
                return fail(format!("flow {}: probabilities are ppm <= 10^6", flow.name));
            }
            FLOW_ERR_FRAME_OR_BURSTS => {
                return fail(format!(
                    "flow {}: needs bursts and packets, and datagrams must fit a frame after the headroom",
                    flow.name
                ));
            }
            FLOW_ERR_COUNT_OVERFLOW => return fail("flow packet count overflows"),
            FLOW_ERR_LAST_BURST => {
                return fail(format!(
                    "flow {}: its last burst exceeds max_virtual_ns",
                    flow.name
                ));
            }
            FLOW_ERR_PN_RANGE => {
                return fail(format!(
                    "flow {}: packet numbers must stay below 2^62",
                    flow.name
                ));
            }
            other => panic!("unexpected flow validation code {other}"),
        }
    }
    if packets > MAX_FLOW_PACKETS {
        return fail(format!(
            "flows emit {packets} datagrams, more than {MAX_FLOW_PACKETS}"
        ));
    }
    for event in &spec.events {
        if event.at_ns > max_virtual_ns {
            return fail(format!(
                "warp event at {} ns exceeds max_virtual_ns",
                event.at_ns
            ));
        }
        let WarpFault::NatRebind { flow, .. } = &event.event;
        if !flows.contains(flow.as_str()) {
            return fail(format!("NAT rebinding names unknown flow {flow}"));
        }
    }
    Ok(())
}

fn params(nic: &NicSpec, max_leases: u64) -> UmemParams {
    UmemParams {
        frames: nic.frames,
        frame_bytes: nic.frame_bytes,
        headroom: nic.headroom,
        rx_ring: nic.rx_ring,
        max_leases,
    }
}

/// Bytes of an ACK datagram carrying `ranges` ranges.
pub fn ack_datagram_len(ranges: u32) -> u32 {
    crate::port::ack_datagram_len(ranges)
}

impl WarpState {
    pub fn new(spec: &WarpSpec, process_index: &BTreeMap<String, usize>, seed: u64) -> Self {
        Self {
            nics: spec
                .nics
                .iter()
                .map(|n| {
                    (
                        n.name.clone(),
                        NicState {
                            umem: SharedUmem::new(params(n, spec.limits.max_leases)),
                            process: process_index[&n.process],
                            ingress: n.ingress.clone(),
                            egress: n.egress.clone(),
                            ack_return_ns: n.ack_return_ns,
                            pto_ns: n.pto_ns,
                            ack_path: n.ack_path.clone(),
                            waiters: VecDeque::new(),
                        },
                    )
                })
                .collect(),
            links: spec
                .links
                .iter()
                .map(|l| (l.name.clone(), Link::new(l.clone(), seed)))
                .collect(),
            flows: spec
                .flows
                .iter()
                .map(|f| FlowState {
                    rng: SplitMix64::new(name_seed(seed ^ FLOW_SEED_SALT, &f.name)),
                    src: (f.src_addr, f.src_port),
                    next_pn: f.first_pn,
                })
                .collect(),
            peers: vec![PeerState::default(); spec.flows.len()],
            in_flight: BTreeMap::new(),
            next_packet: 1,
            max_in_flight: spec.limits.max_in_flight,
            egress_in_flight: 0,
        }
    }

    pub fn set_bug(&mut self, bug: Option<HostBug>) {
        for nic in self.nics.values_mut() {
            nic.umem.set_bug(bug);
        }
    }

    /// The step that changed the shared NICs is committed.
    pub fn commit(&self) {
        for nic in self.nics.values() {
            nic.umem.commit();
        }
    }
    /// The step failed: undo its NIC calls (see [`SharedUmem`]).
    pub fn rollback(&self) {
        for nic in self.nics.values() {
            nic.umem.rollback();
        }
    }
    /// `task` finished holding frames: drop their owners (the audit then
    /// reports the leak) and return the conservation error.
    pub fn leak_task(&self, task: &str) -> Result<(), WarpError> {
        for nic in self.nics.values() {
            nic.umem.leak_task(task);
        }
        self.check_conservation()
    }

    /// Initial timers: the first burst of every flow and every timed event.
    pub fn initial_timers(spec: &WarpSpec) -> Vec<(WarpTimer, u64)> {
        let mut timers: Vec<_> = spec
            .flows
            .iter()
            .enumerate()
            .map(|(flow, f)| (WarpTimer::Burst { flow, burst: 0 }, f.start_ns))
            .collect();
        timers.extend(
            spec.events
                .iter()
                .enumerate()
                .map(|(i, e)| (WarpTimer::Fault(i), e.at_ns)),
        );
        timers
    }

    pub fn snapshot(&self, process_names: &[String]) -> WarpSnapshot {
        WarpSnapshot {
            nics: self
                .nics
                .iter()
                .map(|(name, n)| {
                    (
                        name.clone(),
                        NicSnapshot {
                            process: process_names[n.process].clone(),
                            accounting: n.umem.accounting(),
                            leases: n.umem.lease_count() as u64,
                            waiting: n.waiters.iter().copied().collect(),
                            softnic: n.umem.with(|u| {
                                let (nic, drv) = (u.nic_stats(), u.driver_stats());
                                SoftNicCounters {
                                    rx_delivered: nic.rx_delivered,
                                    rx_dropped_no_buffer: nic.rx_dropped_no_buffer,
                                    rx_dropped_ring_full: nic.rx_dropped_ring_full,
                                    tx_consumed: nic.tx_consumed,
                                    completions_posted: nic.completions_posted,
                                    harvested: drv.rx_harvested,
                                    tx_submitted: drv.tx_submitted,
                                    completions: drv.completions,
                                    retired: drv.retired,
                                    leaks_detected: drv.leaks_detected,
                                }
                            }),
                        },
                    )
                })
                .collect(),
            in_flight: self.in_flight.len() as u64 + self.egress_in_flight,
            links_bad: self
                .links
                .iter()
                .map(|(n, l)| (n.clone(), l.in_bad_state()))
                .collect(),
        }
    }

    /// Frames `task` still holds on any NIC.
    pub fn held_by(&self, task: &str) -> Vec<(String, u32)> {
        self.nics
            .iter()
            .flat_map(|(n, s)| s.umem.held_by(task).into_iter().map(|c| (n.clone(), c)))
            .collect()
    }

    pub fn check_conservation(&self) -> Result<(), WarpError> {
        for (name, nic) in &self.nics {
            nic.umem
                .check_conservation()
                .map_err(|e| WarpError::Conservation(format!("{name}: {e:?}")))?;
        }
        Ok(())
    }

    /// Transmit one datagram on a link: draw duplication, then the fate of
    /// the original and of any copy. Returns the transmissions with their
    /// packet ids (the copy gets a fresh id).
    fn send_on_link(
        &mut self,
        link: &str,
        packet: u64,
        now_ns: u64,
        at_ns: u64,
        len: u32,
        events: &mut Vec<WarpEvent>,
    ) -> Result<Vec<(u64, Transmission)>, WarpError> {
        let state = self.links.get_mut(link).expect("validated link");
        let duplicate = state.duplicates();
        let overflow = |_| WarpError::Budget(format!("{link}: virtual clock overflow"));
        let mut out = vec![(
            packet,
            state.transmit(now_ns, at_ns, len).map_err(overflow)?,
        )];
        if duplicate {
            let copy = self.next_packet;
            self.next_packet += 1;
            let state = self.links.get_mut(link).expect("validated link");
            out.push((copy, state.transmit(now_ns, at_ns, len).map_err(overflow)?));
        }
        for (id, transmission) in &out {
            events.push(WarpEvent::Transmitted {
                link: link.into(),
                packet: *id,
                duplicate_of: (*id != packet).then_some(packet),
                transmission: *transmission,
                at_ns,
            });
        }
        Ok(out)
    }

    /// Admit the delivered transmissions of an ingress datagram: each copy
    /// is in flight until it arrives at `nic`. Checked against the budget
    /// before anything is retained.
    fn admit(
        &mut self,
        nic: &str,
        datagram: Datagram,
        sent: Vec<(u64, Transmission)>,
        effects: &mut Vec<WarpEffect>,
    ) -> Result<(), WarpError> {
        for (id, t) in sent {
            if let Fate::Delivered { arrive_at_ns, .. } = t.fate {
                let allowed = crate::port::sim_warp_admit_allows(
                    self.in_flight.len() as u64,
                    self.egress_in_flight,
                    self.max_in_flight,
                );
                if !allowed {
                    return Err(WarpError::Budget(format!(
                        "more than {} datagrams in flight",
                        self.max_in_flight
                    )));
                }
                let copy = Datagram {
                    id,
                    ..datagram.clone()
                };
                self.in_flight.insert(id, (nic.into(), copy));
                effects.push(WarpEffect::Spawn(
                    WarpTimer::Arrive { packet: id },
                    arrive_at_ns,
                ));
            }
        }
        Ok(())
    }

    /// The peer of `flow` sends an ACK datagram for its recorded ranges over
    /// the NIC's ACK link. The ACK uses the flow's packet-number space.
    fn send_ack(
        &mut self,
        spec: &WarpSpec,
        flow: usize,
        now_ns: u64,
        events: &mut Vec<WarpEvent>,
        effects: &mut Vec<WarpEffect>,
    ) -> Result<(), WarpError> {
        let f = &spec.flows[flow];
        let link = self.nics[&f.nic]
            .ack_path
            .as_ref()
            .expect("ACKs imply an ACK path")
            .link
            .clone();
        let state = &mut self.flows[flow];
        let pkt_num = state.next_pn;
        if pkt_num > umem::MAX_PACKET_NUMBER {
            return Err(WarpError::Budget(format!(
                "flow {}: packet numbers exhausted",
                f.name
            )));
        }
        state.next_pn += 1;
        let src = state.src;
        let peer = &mut self.peers[flow];
        let (range_words, head) =
            crate::port::warp_peer_begin_ack(&mut peer.0, f.cid, pkt_num, now_ns);
        let ranges = range_words
            .as_chunks::<{ super::PAIR_WORDS }>()
            .0
            .iter()
            .map(|&[lo, hi]| (lo, hi))
            .collect();
        let len = head.len() as u32;
        let packet = self.next_packet;
        self.next_packet += 1;
        events.push(WarpEvent::AckSent {
            flow: f.name.clone(),
            packet,
            pkt_num,
            ranges,
            len,
            at_ns: now_ns,
        });
        let sent = self.send_on_link(&link, packet, now_ns, now_ns, len, events)?;
        let datagram = Datagram {
            id: packet,
            src_addr: src.0,
            src_port: src.1,
            len,
            head_hex: umem::hex(&head),
            flow: Some(flow as u32),
        };
        self.admit(&f.nic, datagram, sent, effects)
    }

    /// A Warp timer fired.
    pub fn fire(
        &mut self,
        spec: &WarpSpec,
        timer: &WarpTimer,
        now_ns: u64,
    ) -> Result<(Vec<WarpEvent>, Vec<WarpEffect>), WarpError> {
        let mut events = vec![];
        let mut effects = vec![];
        match timer {
            WarpTimer::Burst { flow, burst } => {
                let f = &spec.flows[*flow];
                for _ in 0..f.burst_packets {
                    let state = &mut self.flows[*flow];
                    let pkt_num = state.next_pn;
                    state.next_pn += 1;
                    let (kind_code, len, head) = crate::port::sim_warp_burst_packet(
                        state.rng.state_mut(),
                        f.cid,
                        pkt_num,
                        f.malformed_ppm,
                        f.unknown_cid_ppm,
                        f.payload_bytes,
                    );
                    let kind = match kind_code {
                        PACKET_KIND_VALID => PacketKind::Valid,
                        PACKET_KIND_UNKNOWN_CID => PacketKind::UnknownCid,
                        PACKET_KIND_TRUNCATED => PacketKind::Truncated,
                        PACKET_KIND_LONG_HEADER => PacketKind::LongHeader,
                        other => panic!("unexpected packet kind code {other}"),
                    };
                    let packet = self.next_packet;
                    self.next_packet += 1;
                    let src = state.src;
                    events.push(WarpEvent::Emitted {
                        flow: f.name.clone(),
                        packet,
                        pkt_num,
                        kind,
                        src_addr: src.0,
                        src_port: src.1,
                        len,
                        at_ns: now_ns,
                    });
                    let ingress = self.nics[&f.nic].ingress.clone();
                    let sent =
                        self.send_on_link(&ingress, packet, now_ns, now_ns, len, &mut events)?;
                    let datagram = Datagram {
                        id: packet,
                        src_addr: src.0,
                        src_port: src.1,
                        len,
                        head_hex: umem::hex(&head),
                        flow: Some(*flow as u32),
                    };
                    self.admit(&f.nic, datagram, sent, &mut effects)?;
                }
                if burst + 1 < f.bursts {
                    let next = f.start_ns + (burst + 1) * f.burst_interval_ns;
                    effects.push(WarpEffect::Spawn(
                        WarpTimer::Burst {
                            flow: *flow,
                            burst: burst + 1,
                        },
                        next,
                    ));
                }
            }
            WarpTimer::Arrive { packet } => {
                let (nic, datagram) = self
                    .in_flight
                    .remove(packet)
                    .expect("arrival timers name in-flight datagrams");
                let state = self.nics.get_mut(&nic).expect("validated NIC");
                match state
                    .umem
                    .arrive(datagram)
                    .map_err(|e| umem_error(&nic, e))?
                {
                    Ok(chunk) => {
                        events.push(WarpEvent::RxArrived {
                            nic: nic.clone(),
                            packet: *packet,
                            chunk,
                            at_ns: now_ns,
                        });
                        if let Some(request) = state.waiters.pop_front() {
                            let rx_len = state.umem.rx_len();
                            events.push(WarpEvent::RxWoken {
                                nic,
                                request,
                                rx_len,
                                at_ns: now_ns,
                            });
                            effects.push(WarpEffect::Wake { request, rx_len });
                        }
                    }
                    Err(reason) => events.push(WarpEvent::RxDropped {
                        nic,
                        packet: *packet,
                        reason,
                        at_ns: now_ns,
                    }),
                }
            }
            WarpTimer::Fault(index) => {
                let WarpFault::NatRebind { flow, addr, port } = &spec.events[*index].event;
                let i = spec
                    .flows
                    .iter()
                    .position(|f| f.name == *flow)
                    .expect("validated flow");
                let from = self.flows[i].src;
                self.flows[i].src = (*addr, *port);
                events.push(WarpEvent::NatRebound {
                    flow: flow.clone(),
                    from,
                    to: (*addr, *port),
                    at_ns: now_ns,
                });
            }
            WarpTimer::Launch { nic, lease } => {
                let state = &self.nics[nic];
                let (egress, ack_return) = (state.egress.clone(), state.ack_return_ns);
                let datagram_acks = state.ack_path.is_some();
                let l = state
                    .umem
                    .lease(*lease)
                    .expect("a lease launches before its PTO");
                let parked = l.state == umem::LeaseState::Parked;
                let packet = self.next_packet;
                self.next_packet += 1;
                let sent =
                    self.send_on_link(&egress, packet, now_ns, now_ns, l.tx_len, &mut events)?;
                let arrivals: Vec<u64> = sent
                    .iter()
                    .filter_map(|(_, t)| match t.fate {
                        Fate::Delivered { arrive_at_ns, .. } => Some(arrive_at_ns),
                        _ => None,
                    })
                    .collect();
                let outstanding = self.in_flight.len() as u64 + self.egress_in_flight;
                if outstanding + arrivals.len() as u64 > self.max_in_flight {
                    return Err(WarpError::Budget(format!(
                        "more than {} datagrams in flight",
                        self.max_in_flight
                    )));
                }
                self.egress_in_flight += arrivals.len() as u64;
                let (ack_at_ns, peer_at_ns) = if datagram_acks {
                    let flow = l.flow.expect("every datagram comes from a flow") as usize;
                    for at in &arrivals {
                        effects.push(WarpEffect::Spawn(
                            WarpTimer::PeerRecv {
                                flow,
                                pkt_num: l.pkt_num_full,
                            },
                            *at,
                        ));
                    }
                    (vec![], arrivals)
                } else {
                    let mut acks = vec![];
                    for at in arrivals {
                        acks.push(at.checked_add(ack_return).ok_or_else(|| {
                            WarpError::Budget(format!("{nic}: ACK time overflows"))
                        })?);
                    }
                    if parked {
                        for at in &acks {
                            effects.push(WarpEffect::Spawn(
                                WarpTimer::Lease {
                                    nic: nic.clone(),
                                    lease: *lease,
                                    timer: LeaseTimer::Ack,
                                },
                                *at,
                            ));
                        }
                    }
                    (acks, vec![])
                };
                let state = &self.nics[nic];
                state
                    .umem
                    .launch(*lease, ack_at_ns.clone())
                    .map_err(|e| umem_error(nic, e))?;
                events.push(WarpEvent::Launched {
                    nic: nic.clone(),
                    lease: *lease,
                    ack_at_ns,
                    peer_at_ns,
                    at_ns: now_ns,
                });
            }
            WarpTimer::PeerRecv { flow, pkt_num } => {
                // This copy reached the peer: it no longer counts as in flight.
                self.egress_in_flight = self
                    .egress_in_flight
                    .checked_sub(1)
                    .expect("each delivered egress copy has one peer arrival");
                let f = &spec.flows[*flow];
                let ack = self.nics[&f.nic]
                    .ack_path
                    .clone()
                    .expect("peer timers imply an ACK path");
                let peer = &mut self.peers[*flow];
                let (action, generation, at) = crate::port::warp_peer_on_recv(
                    &mut peer.0,
                    *pkt_num,
                    now_ns,
                    u64::from(ack.max_ranges),
                    ack.ack_every,
                    ack.max_ack_delay_ns,
                );
                events.push(WarpEvent::PeerReceived {
                    flow: f.name.clone(),
                    pkt_num: *pkt_num,
                    at_ns: now_ns,
                });
                match action {
                    PEER_ACTION_SEND_ACK => {
                        self.send_ack(spec, *flow, now_ns, &mut events, &mut effects)?;
                    }
                    PEER_ACTION_ARM_DELAY => {
                        effects.push(WarpEffect::Spawn(
                            WarpTimer::AckDelay {
                                flow: *flow,
                                generation,
                            },
                            at,
                        ));
                    }
                    PEER_ACTION_DELAY_OVERFLOW => {
                        return Err(WarpError::Budget(format!(
                            "{}: ACK delay overflows",
                            f.name
                        )));
                    }
                    PEER_ACTION_NONE => {}
                    other => panic!("unexpected peer recv action {other}"),
                }
            }
            WarpTimer::AckDelay { flow, generation } => {
                let peer = &self.peers[*flow];
                if crate::port::warp_peer_delay_due(&peer.0, *generation) {
                    self.send_ack(spec, *flow, now_ns, &mut events, &mut effects)?;
                }
            }
            WarpTimer::Lease { nic, lease, timer } => {
                if *timer == LeaseTimer::Ack {
                    // This copy's ACK arrived: it no longer counts as in flight.
                    self.egress_in_flight = self
                        .egress_in_flight
                        .checked_sub(1)
                        .expect("each delivered egress copy has one ACK timer");
                }
                let state = self.nics.get_mut(nic).expect("validated NIC");
                match state.umem.retire(*lease).map_err(|e| umem_error(nic, e))? {
                    Some(l) => events.push(WarpEvent::Retired {
                        nic: nic.clone(),
                        lease: *lease,
                        chunk: l.chunk,
                        by: *timer,
                        at_ns: now_ns,
                    }),
                    None => events.push(WarpEvent::StaleTimer {
                        nic: nic.clone(),
                        lease: *lease,
                        timer: *timer,
                        at_ns: now_ns,
                    }),
                }
            }
            WarpTimer::WaitTimeout { nic, request } => {
                let state = self.nics.get_mut(nic).expect("validated NIC");
                match state.waiters.iter().position(|r| r == request) {
                    Some(i) => {
                        state.waiters.remove(i);
                        events.push(WarpEvent::RxWaitTimedOut {
                            nic: nic.clone(),
                            request: *request,
                            at_ns: now_ns,
                        });
                        effects.push(WarpEffect::Wake {
                            request: *request,
                            rx_len: 0,
                        });
                    }
                    None => events.push(WarpEvent::RxWaitStale {
                        nic: nic.clone(),
                        request: *request,
                        at_ns: now_ns,
                    }),
                }
            }
        }
        self.check_conservation()?;
        Ok((events, effects))
    }

    /// One source operation on `nic` by `task`. `request` is the id a parked
    /// `wait_rx` uses.
    pub fn op(
        &mut self,
        nic: &str,
        op: WarpOp,
        task: &str,
        args: &[Json],
        now_ns: u64,
        request: u64,
    ) -> Result<OpResult, WarpError> {
        let misuse = |e: UmemError| umem_error(nic, e);
        let arg = |i: usize| -> Result<Json, WarpError> {
            args.get(i)
                .cloned()
                .ok_or_else(|| WarpError::Misuse(format!("{nic}: missing argument {i}")))
        };
        let parse = |json: Json| -> Result<FrameDesc, WarpError> {
            serde_json::from_value(json)
                .map_err(|e| WarpError::Misuse(format!("{nic}: frame: {e}")))
        };
        let u64_arg = |i: usize| -> Result<u64, WarpError> {
            arg(i)?
                .as_u64()
                .ok_or_else(|| WarpError::Misuse(format!("{nic}: argument {i} is not a u64")))
        };
        let mut events = vec![];
        let mut effects = vec![];
        let mut park = None;
        let response = {
            let state = self.nics.get_mut(nic).expect("validated NIC");
            let umem = &state.umem;
            match op {
                WarpOp::Harvest => match umem.harvest(task).map_err(misuse)? {
                    None => Some(json!("None")),
                    Some((frame, datagram)) => {
                        events.push(WarpEvent::Harvested {
                            nic: nic.into(),
                            task: task.into(),
                            chunk: frame.chunk_idx,
                            packet: datagram.id,
                            at_ns: now_ns,
                        });
                        Some(json!({ "Some": frame }))
                    }
                },
                WarpOp::View => {
                    let view = umem.view(task, parse(arg(0)?)?).map_err(misuse)?;
                    Some(serde_json::to_value(view).expect("serializable"))
                }
                WarpOp::SplitShortHeader => {
                    let view: ViewDesc = serde_json::from_value(arg(0)?)
                        .map_err(|e| WarpError::Misuse(format!("{nic}: view: {e}")))?;
                    match umem.split_short_header(task, view).map_err(misuse)? {
                        Ok(header) => Some(json!({ "Ok": header })),
                        Err(code) => Some(json!({ "Err": code })),
                    }
                }
                WarpOp::Recycle => {
                    let frame = parse(arg(0)?)?;
                    umem.recycle(task, frame).map_err(misuse)?;
                    events.push(WarpEvent::Recycled {
                        nic: nic.into(),
                        task: task.into(),
                        chunk: frame.chunk_idx,
                        at_ns: now_ns,
                    });
                    Some(Json::Null)
                }
                WarpOp::TurnAround => {
                    let frame = parse(arg(0)?)?;
                    let tx_len = u32::try_from(u64_arg(1)?)
                        .map_err(|_| WarpError::Misuse(format!("{nic}: tx_len exceeds u32")))?;
                    let tx = umem.turn_around(task, frame, tx_len).map_err(misuse)?;
                    events.push(WarpEvent::TurnedAround {
                        nic: nic.into(),
                        task: task.into(),
                        chunk: frame.chunk_idx,
                        tx_len,
                        at_ns: now_ns,
                    });
                    Some(serde_json::to_value(tx).expect("serializable"))
                }
                WarpOp::Park => {
                    let desc: LeaseDesc = serde_json::from_value(arg(0)?)
                        .map_err(|e| WarpError::Misuse(format!("{nic}: lease: {e}")))?;
                    let (lease, retired) = umem.park(task, desc).map_err(misuse)?;
                    events.push(WarpEvent::Parked {
                        nic: nic.into(),
                        task: task.into(),
                        lease,
                        at_ns: now_ns,
                    });
                    match retired {
                        // A source-observed ACK already covered it.
                        Some(chunk) => events.push(WarpEvent::Retired {
                            nic: nic.into(),
                            lease,
                            chunk,
                            by: LeaseTimer::SourceAck,
                            at_ns: now_ns,
                        }),
                        None => {
                            let l = umem.lease(lease).expect("parked lease");
                            let launched_acks: &[u64] = if l.launched { &l.ack_at_ns } else { &[] };
                            for at in launched_acks {
                                effects.push(WarpEffect::Spawn(
                                    WarpTimer::Lease {
                                        nic: nic.into(),
                                        lease,
                                        timer: LeaseTimer::Ack,
                                    },
                                    (*at).max(now_ns),
                                ));
                            }
                            effects.push(WarpEffect::Spawn(
                                WarpTimer::Lease {
                                    nic: nic.into(),
                                    lease,
                                    timer: LeaseTimer::Pto,
                                },
                                l.pto_at_ns.max(now_ns),
                            ));
                        }
                    }
                    Some(Json::Null)
                }
                WarpOp::WaitRx => {
                    let timeout = u64_arg(0)?;
                    let rx_len = umem.rx_len();
                    if rx_len > 0 || timeout == 0 {
                        Some(json!(rx_len))
                    } else {
                        let timeout_at_ns = now_ns.checked_add(timeout).ok_or_else(|| {
                            WarpError::Budget(format!("{nic}: wait timeout overflows"))
                        })?;
                        state.waiters.push_back(request);
                        events.push(WarpEvent::RxWaiting {
                            nic: nic.into(),
                            task: task.into(),
                            request,
                            timeout_at_ns,
                            at_ns: now_ns,
                        });
                        park = Some((
                            WarpTimer::WaitTimeout {
                                nic: nic.into(),
                                request,
                            },
                            timeout_at_ns,
                        ));
                        None
                    }
                }
                WarpOp::OnAck => {
                    let view: ViewDesc = serde_json::from_value(arg(0)?)
                        .map_err(|e| WarpError::Misuse(format!("{nic}: view: {e}")))?;
                    match umem.on_ack(task, view).map_err(misuse)? {
                        Ok((summary, _, retired)) => {
                            events.push(WarpEvent::AckObserved {
                                nic: nic.into(),
                                task: task.into(),
                                chunk: view.chunk_idx,
                                result: Ok((summary.largest_acked, summary.retired)),
                                at_ns: now_ns,
                            });
                            for l in retired {
                                events.push(WarpEvent::Retired {
                                    nic: nic.into(),
                                    lease: l.id,
                                    chunk: l.chunk,
                                    by: LeaseTimer::SourceAck,
                                    at_ns: now_ns,
                                });
                            }
                            Some(json!({ "Ok": summary }))
                        }
                        Err(code) => {
                            events.push(WarpEvent::AckObserved {
                                nic: nic.into(),
                                task: task.into(),
                                chunk: view.chunk_idx,
                                result: Err(code),
                                at_ns: now_ns,
                            });
                            Some(json!({ "Err": code }))
                        }
                    }
                }
                WarpOp::Submit => None,
            }
        };
        let response = if op == WarpOp::Submit {
            let frame = parse(arg(0)?)?;
            let pkt_num_full = u64_arg(1)?;
            let edt_ns = u64_arg(2)?;
            let state = &self.nics[nic];
            state
                .umem
                .check_submit(task, frame, pkt_num_full)
                .map_err(misuse)?;
            let pto = state.pto_ns;
            let launch_ns = edt_ns.max(now_ns);
            let pto_at_ns = launch_ns
                .checked_add(pto)
                .ok_or_else(|| WarpError::Budget(format!("{nic}: PTO time overflows")))?;
            let state = &self.nics[nic];
            let (lease, desc) = state
                .umem
                .submit(task, frame, pkt_num_full, edt_ns, pto_at_ns)
                .map_err(misuse)?;
            events.push(WarpEvent::Submitted {
                nic: nic.into(),
                task: task.into(),
                lease,
                chunk: frame.chunk_idx,
                pkt_num_full,
                edt_ns,
                launch_ns,
                pto_at_ns,
                at_ns: now_ns,
            });
            // The reply enters the egress link at its launch time.
            effects.push(WarpEffect::Spawn(
                WarpTimer::Launch {
                    nic: nic.into(),
                    lease,
                },
                launch_ns,
            ));
            Some(serde_json::to_value(desc).expect("serializable"))
        } else {
            response
        };
        self.check_conservation()?;
        Ok(OpResult {
            events,
            effects,
            response,
            park,
        })
    }
}

#[cfg(test)]
mod port_differential {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;

    const DIFF_CASES: usize = 5_000;
    const SHORT_HEADER_FIRST_BYTE: u8 = 0x43;
    const LONG_HEADER_FIRST_BYTE: u8 = 0xc3;
    const TRUNCATED_DATAGRAM_BYTES: u32 = 7;

    #[derive(Default, Clone)]
    struct RustPeerState {
        ranges: Vec<(u64, u64)>,
        unacked: u32,
        first_unacked_ns: u64,
        armed: Option<u64>,
        generation: u64,
    }

    fn rust_peer_on_recv(
        peer: &mut RustPeerState,
        pkt_num: u64,
        now_ns: u64,
        max_ranges: u64,
        ack_every: u32,
        max_ack_delay_ns: u64,
    ) -> (u8, u64, u64) {
        let words: Vec<u64> = peer.ranges.iter().flat_map(|&(lo, hi)| [lo, hi]).collect();
        peer.ranges = crate::port::record_pn(&words, pkt_num, max_ranges)
            .as_chunks::<{ super::super::PAIR_WORDS }>()
            .0
            .iter()
            .map(|&[lo, hi]| (lo, hi))
            .collect();
        if peer.unacked == 0 {
            peer.first_unacked_ns = now_ns;
        }
        peer.unacked += 1;
        if peer.unacked >= ack_every {
            (PEER_ACTION_SEND_ACK, 0, 0)
        } else if peer.armed.is_none() {
            peer.generation += 1;
            peer.armed = Some(peer.generation);
            match now_ns.checked_add(max_ack_delay_ns) {
                Some(at) => (PEER_ACTION_ARM_DELAY, peer.generation, at),
                None => (PEER_ACTION_DELAY_OVERFLOW, 0, 0),
            }
        } else {
            (PEER_ACTION_NONE, 0, 0)
        }
    }

    fn rust_peer_begin_ack(
        peer: &mut RustPeerState,
        cid: u64,
        pkt_num: u64,
        now_ns: u64,
    ) -> (Vec<u64>, Vec<u8>) {
        peer.unacked = 0;
        peer.armed = None;
        let ranges = peer.ranges.clone();
        let delay = now_ns.saturating_sub(peer.first_unacked_ns);
        let mut head = umem::short_header(SHORT_HEADER_FIRST_BYTE, cid, pkt_num);
        head.extend(umem::ack_frame_bytes(&ranges, delay));
        let words = ranges.into_iter().flat_map(|(lo, hi)| [lo, hi]).collect();
        (words, head)
    }

    #[test]
    fn peer_state_matches_rust_reference() {
        let mut rng = SplitMix64::new(0x9e37_79b9_7f4a_7c15);
        let mut rust_peer = RustPeerState::default();
        let mut port_peer = crate::port::warp_peer_new();
        let mut now_ns = 1_000_u64;
        for i in 0..DIFF_CASES {
            now_ns = now_ns.saturating_add((rng.next_u64() % 500) + 1);
            let pn = rng.next_u64() % 64;
            let ack_every = ((i % 5) + 1) as u32;
            let max_ranges = 8_u64;
            let max_ack_delay_ns = 2_000_u64;

            let r_act = rust_peer_on_recv(
                &mut rust_peer,
                pn,
                now_ns,
                max_ranges,
                ack_every,
                max_ack_delay_ns,
            );
            let p_act = crate::port::warp_peer_on_recv(
                &mut port_peer,
                pn,
                now_ns,
                max_ranges,
                ack_every,
                max_ack_delay_ns,
            );
            assert_eq!(p_act, r_act, "step {i} action");

            let check_gen = (i as u64 % 5) + 1;
            assert_eq!(
                crate::port::warp_peer_delay_due(&port_peer, check_gen),
                rust_peer.armed == Some(check_gen) && rust_peer.unacked > 0,
                "step {i} delay_due"
            );

            if p_act.0 == PEER_ACTION_SEND_ACK || i % 7 == 0 {
                let r_ack = rust_peer_begin_ack(&mut rust_peer, 0x1234_5678, i as u64, now_ns + 50);
                let p_ack = crate::port::warp_peer_begin_ack(
                    &mut port_peer,
                    0x1234_5678,
                    i as u64,
                    now_ns + 50,
                );
                assert_eq!(p_ack, r_ack, "step {i} begin_ack");
            }
        }
        // Check overflow case explicitly.
        let mut r_ov = RustPeerState::default();
        let mut p_ov = crate::port::warp_peer_new();
        assert_eq!(
            crate::port::warp_peer_on_recv(&mut p_ov, 1, u64::MAX - 5, 4, 4, 10),
            rust_peer_on_recv(&mut r_ov, 1, u64::MAX - 5, 4, 4, 10)
        );
    }

    #[test]
    #[ignore]
    fn abba_warp_peer_state() {
        const ROUNDS: usize = 40;
        const ITERS: usize = 1_000;
        let (med, lo, hi) = measure_abba(
            ROUNDS,
            || {
                let mut peer = crate::port::warp_peer_new();
                for i in 0..ITERS {
                    let act = crate::port::warp_peer_on_recv(
                        &mut peer,
                        (i as u64) * 2,
                        (i as u64) * 100,
                        8,
                        4,
                        2_000,
                    );
                    if act.0 == PEER_ACTION_SEND_ACK {
                        black_box(crate::port::warp_peer_begin_ack(
                            &mut peer,
                            0x1234,
                            i as u64,
                            (i as u64) * 100 + 10,
                        ));
                    }
                }
            },
            || {
                let mut peer = RustPeerState::default();
                for i in 0..ITERS {
                    let act =
                        rust_peer_on_recv(&mut peer, (i as u64) * 2, (i as u64) * 100, 8, 4, 2_000);
                    if act.0 == PEER_ACTION_SEND_ACK {
                        black_box(rust_peer_begin_ack(
                            &mut peer,
                            0x1234,
                            i as u64,
                            (i as u64) * 100 + 10,
                        ));
                    }
                }
            },
        );
        eprintln!("warp_peer_state port/rust median {med:.3}x [{lo:.3}, {hi:.3}]");
    }

    fn rust_validate_warp_ack_path(
        ack_every: u32,
        max_ack_delay_ns: u64,
        max_ranges: u32,
        frame_bytes: u32,
        headroom: u32,
    ) -> u8 {
        if ack_every == 0
            || ack_every > MAX_ACK_EVERY
            || max_ack_delay_ns == 0
            || max_ranges == 0
            || max_ranges > MAX_ACK_RANGES
        {
            ACK_PATH_BOUNDS
        } else if ack_datagram_len(max_ranges) > frame_bytes - headroom {
            ACK_PATH_TOO_LARGE
        } else {
            ACK_PATH_OK
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn rust_validate_warp_flow(
        malformed_ppm: u32,
        unknown_cid_ppm: u32,
        payload_bytes: u32,
        frame_bytes: u32,
        headroom: u32,
        bursts: u64,
        burst_packets: u32,
        burst_interval_ns: u64,
        start_ns: u64,
        first_pn: u64,
        max_virtual_ns: u64,
        acc_packets: u64,
    ) -> (u8, u64) {
        if malformed_ppm > super::super::link::PPM || unknown_cid_ppm > super::super::link::PPM {
            return (FLOW_ERR_PPM, acc_packets);
        }
        let len = payload_bytes
            .checked_add(umem::SHORT_HEADER_BYTES)
            .filter(|len| *len <= frame_bytes - headroom);
        if len.is_none() || bursts == 0 || burst_packets == 0 {
            return (FLOW_ERR_FRAME_OR_BURSTS, acc_packets);
        }
        let Some(count) = bursts.checked_mul(u64::from(burst_packets)) else {
            return (FLOW_ERR_COUNT_OVERFLOW, acc_packets);
        };
        let Some(next_acc) = acc_packets.checked_add(count) else {
            return (FLOW_ERR_COUNT_OVERFLOW, acc_packets);
        };
        let last = (bursts - 1)
            .checked_mul(burst_interval_ns)
            .and_then(|t| t.checked_add(start_ns));
        if last.is_none_or(|t| t > max_virtual_ns) {
            return (FLOW_ERR_LAST_BURST, acc_packets);
        }
        if first_pn
            .checked_add(count)
            .is_none_or(|end| end > umem::MAX_PACKET_NUMBER)
        {
            return (FLOW_ERR_PN_RANGE, acc_packets);
        }
        (FLOW_OK, next_acc)
    }

    #[test]
    fn validate_ack_path_and_flow_match_rust_reference() {
        let mut rng = SplitMix64::new(0x1357_9bdf_2468_ace0);
        for i in 0..DIFF_CASES {
            let ack_every = if i % 7 == 0 {
                0
            } else if i % 11 == 0 {
                MAX_ACK_EVERY + 1
            } else {
                ((rng.next_u64() % u64::from(MAX_ACK_EVERY)) + 1) as u32
            };
            let max_ack_delay_ns = if i % 13 == 0 {
                0
            } else {
                (rng.next_u64() % 10_000) + 1
            };
            let max_ranges = if i % 5 == 0 {
                0
            } else if i % 17 == 0 {
                MAX_ACK_RANGES + 1
            } else {
                ((rng.next_u64() % u64::from(MAX_ACK_RANGES)) + 1) as u32
            };
            let frame_bytes = 256 + ((rng.next_u64() % 1024) as u32);
            let headroom = (rng.next_u64() % 128) as u32;
            assert_eq!(
                crate::port::sim_validate_warp_ack_path(
                    ack_every,
                    max_ack_delay_ns,
                    max_ranges,
                    frame_bytes,
                    headroom,
                ),
                rust_validate_warp_ack_path(
                    ack_every,
                    max_ack_delay_ns,
                    max_ranges,
                    frame_bytes,
                    headroom,
                ),
                "ack_path case {i}"
            );

            let malformed_ppm = if i % 19 == 0 {
                super::super::link::PPM + 1
            } else {
                (rng.next_u64() % u64::from(super::super::link::PPM + 1)) as u32
            };
            let unknown_cid_ppm = if i % 23 == 0 {
                super::super::link::PPM + 1
            } else {
                (rng.next_u64() % u64::from(super::super::link::PPM + 1)) as u32
            };
            let payload_bytes = if i % 29 == 0 {
                u32::MAX - 2
            } else {
                (rng.next_u64() % 1500) as u32
            };
            let bursts = if i % 31 == 0 {
                0
            } else if i % 37 == 0 {
                u64::MAX / 2
            } else {
                (rng.next_u64() % 100) + 1
            };
            let burst_packets = if i % 41 == 0 {
                0
            } else {
                ((rng.next_u64() % 32) + 1) as u32
            };
            let burst_interval_ns = if i % 43 == 0 {
                u64::MAX / 2
            } else {
                rng.next_u64() % 10_000
            };
            let start_ns = rng.next_u64() % 1_000_000;
            let first_pn = if i % 47 == 0 {
                umem::MAX_PACKET_NUMBER - 5
            } else {
                rng.next_u64() % 10_000
            };
            let max_virtual_ns = 2_000_000;
            let acc_packets = if i % 53 == 0 { u64::MAX - 5 } else { i as u64 };
            assert_eq!(
                crate::port::sim_validate_warp_flow(
                    malformed_ppm,
                    unknown_cid_ppm,
                    payload_bytes,
                    frame_bytes,
                    headroom,
                    bursts,
                    burst_packets,
                    burst_interval_ns,
                    start_ns,
                    first_pn,
                    max_virtual_ns,
                    acc_packets,
                ),
                rust_validate_warp_flow(
                    malformed_ppm,
                    unknown_cid_ppm,
                    payload_bytes,
                    frame_bytes,
                    headroom,
                    bursts,
                    burst_packets,
                    burst_interval_ns,
                    start_ns,
                    first_pn,
                    max_virtual_ns,
                    acc_packets,
                ),
                "flow case {i}"
            );
        }
    }

    #[test]
    #[ignore]
    fn abba_validate_warp_ack_path_and_flow() {
        const ROUNDS: usize = 40;
        const ITERS: usize = 2_000;
        let (ack_med, ack_lo, ack_hi) = measure_abba(
            ROUNDS,
            || {
                for i in 0..ITERS {
                    black_box(crate::port::sim_validate_warp_ack_path(
                        4,
                        1_000,
                        8,
                        2048,
                        64 + (i as u32 & 15),
                    ));
                }
            },
            || {
                for i in 0..ITERS {
                    black_box(rust_validate_warp_ack_path(
                        4,
                        1_000,
                        8,
                        2048,
                        64 + (i as u32 & 15),
                    ));
                }
            },
        );
        eprintln!(
            "warp_ack_path_validate port/rust median {ack_med:.3}x [{ack_lo:.3}, {ack_hi:.3}]"
        );

        let (flow_med, flow_lo, flow_hi) = measure_abba(
            ROUNDS,
            || {
                for i in 0..ITERS {
                    black_box(crate::port::sim_validate_warp_flow(
                        10_000, 20_000, 1200, 2048, 64, 10, 8, 1000, 100, i as u64, 100_000, 0,
                    ));
                }
            },
            || {
                for i in 0..ITERS {
                    black_box(rust_validate_warp_flow(
                        10_000, 20_000, 1200, 2048, 64, 10, 8, 1000, 100, i as u64, 100_000, 0,
                    ));
                }
            },
        );
        eprintln!(
            "warp_flow_validate port/rust median {flow_med:.3}x [{flow_lo:.3}, {flow_hi:.3}]"
        );
    }

    fn rust_hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn rust_burst_packet(
        rng: &mut SplitMix64,
        cid: u64,
        pkt_num: u64,
        malformed_ppm: u32,
        unknown_cid_ppm: u32,
        payload_bytes: u32,
    ) -> (PacketKind, u32, Vec<u8>) {
        let malformed = rng.chance(malformed_ppm);
        let which = rng.next_u64();
        let unknown = rng.chance(unknown_cid_ppm);
        let (kind, first, dcid) = if malformed {
            if which.is_multiple_of(2) {
                (PacketKind::Truncated, SHORT_HEADER_FIRST_BYTE, cid)
            } else {
                (PacketKind::LongHeader, LONG_HEADER_FIRST_BYTE, cid)
            }
        } else if unknown {
            let mut other = which;
            if other == cid {
                other ^= 1;
            }
            (PacketKind::UnknownCid, SHORT_HEADER_FIRST_BYTE, other)
        } else {
            (PacketKind::Valid, SHORT_HEADER_FIRST_BYTE, cid)
        };
        let mut head = umem::short_header(first, dcid, pkt_num);
        let len = if kind == PacketKind::Truncated {
            head.truncate(TRUNCATED_DATAGRAM_BYTES as usize);
            TRUNCATED_DATAGRAM_BYTES
        } else {
            payload_bytes + umem::SHORT_HEADER_BYTES
        };
        (kind, len, head)
    }

    #[test]
    fn burst_packet_and_hex_match_rust_reference() {
        let mut driver = SplitMix64::new(0x5eed_cafe_1234_5678);
        let ppm_choices = [0_u32, 100_000, 500_000, 1_000_000];
        for i in 0..DIFF_CASES {
            let seed = driver.next_u64();
            let cid = driver.next_u64();
            let pkt_num = driver.next_u64() & umem::MAX_PACKET_NUMBER;
            let malformed_ppm = ppm_choices[i % ppm_choices.len()];
            let unknown_cid_ppm = ppm_choices[(i / ppm_choices.len()) % ppm_choices.len()];
            let payload_bytes = ((driver.next_u64() % 1200) + 16) as u32;

            let mut rust_rng = SplitMix64::new(seed);
            let (r_kind, r_len, r_head) = rust_burst_packet(
                &mut rust_rng,
                cid,
                pkt_num,
                malformed_ppm,
                unknown_cid_ppm,
                payload_bytes,
            );

            let mut port_state = seed;
            let (p_kind_code, p_len, p_head) = crate::port::sim_warp_burst_packet(
                &mut port_state,
                cid,
                pkt_num,
                malformed_ppm,
                unknown_cid_ppm,
                payload_bytes,
            );
            let p_kind = match p_kind_code {
                PACKET_KIND_VALID => PacketKind::Valid,
                PACKET_KIND_UNKNOWN_CID => PacketKind::UnknownCid,
                PACKET_KIND_TRUNCATED => PacketKind::Truncated,
                PACKET_KIND_LONG_HEADER => PacketKind::LongHeader,
                other => panic!("unexpected packet kind code {other}"),
            };

            assert_eq!(p_kind, r_kind, "case {i} kind");
            assert_eq!(p_len, r_len, "case {i} len");
            assert_eq!(p_head, r_head, "case {i} head");
            assert_eq!(port_state, *rust_rng.state_mut(), "case {i} rng state");
            assert_eq!(umem::hex(&p_head), rust_hex(&r_head), "case {i} hex");
        }
        assert_eq!(umem::hex(&[]), rust_hex(&[]));
        assert_eq!(umem::hex(&[0x00, 0x0f, 0xa5, 0xff]), "000fa5ff");
    }

    fn measure_abba(
        rounds: usize,
        mut port_fn: impl FnMut(),
        mut rust_fn: impl FnMut(),
    ) -> (f64, f64, f64) {
        let mut ratios = Vec::with_capacity(rounds * 2);
        for _ in 0..rounds {
            let t0 = Instant::now();
            port_fn();
            let a1 = t0.elapsed().as_nanos().max(1) as f64;
            let t1 = Instant::now();
            rust_fn();
            let b1 = t1.elapsed().as_nanos().max(1) as f64;
            ratios.push(a1 / b1);

            let t2 = Instant::now();
            rust_fn();
            let b2 = t2.elapsed().as_nanos().max(1) as f64;
            let t3 = Instant::now();
            port_fn();
            let a2 = t3.elapsed().as_nanos().max(1) as f64;
            ratios.push(a2 / b2);
        }
        ratios.sort_by(f64::total_cmp);
        let n = ratios.len();
        let med = ratios[n / 2];
        let lo = ratios[(n * 25) / 1000];
        let hi = ratios[(n * 975) / 1000];
        (med, lo, hi)
    }

    #[test]
    #[ignore]
    fn abba_burst_packet_and_hex() {
        const ROUNDS: usize = 40;
        const ITERS: usize = 2000;
        let sample = [
            0x43u8, 0x12, 0x34, 0x56, 0x78, 0x9a, 0xbc, 0xde, 0xf0, 1, 2, 3, 4,
        ];

        let (hex_med, hex_lo, hex_hi) = measure_abba(
            ROUNDS,
            || {
                for _ in 0..ITERS {
                    black_box(umem::hex(black_box(&sample)));
                }
            },
            || {
                for _ in 0..ITERS {
                    black_box(rust_hex(black_box(&sample)));
                }
            },
        );
        eprintln!("umem_hex port/rust median {hex_med:.3}x [{hex_lo:.3}, {hex_hi:.3}]");

        let (burst_med, burst_lo, burst_hi) = measure_abba(
            ROUNDS,
            || {
                let mut state = 0x1234_5678_9abc_def0_u64;
                for i in 0..ITERS {
                    black_box(crate::port::sim_warp_burst_packet(
                        &mut state,
                        0xfeed_face_cafe_babe,
                        i as u64,
                        100_000,
                        100_000,
                        1200,
                    ));
                }
            },
            || {
                let mut rng = SplitMix64::new(0x1234_5678_9abc_def0_u64);
                for i in 0..ITERS {
                    black_box(rust_burst_packet(
                        &mut rng,
                        0xfeed_face_cafe_babe,
                        i as u64,
                        100_000,
                        100_000,
                        1200,
                    ));
                }
            },
        );
        eprintln!(
            "warp_burst_packet port/rust median {burst_med:.3}x [{burst_lo:.3}, {burst_hi:.3}]"
        );
    }
}
