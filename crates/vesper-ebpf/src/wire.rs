//! §27.2 wire structs with exact byte layouts and XDP return codes.

use std::fmt;

/// A padding-free wire struct with a fixed size (the `WireFrame` bound).
pub trait WireFrame: Sized {
    const SIZE: usize;
    fn encode(&self) -> Vec<u8>;
    fn decode(bytes: &[u8]) -> Result<Self, WireError>;
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum WireError {
    Short { need: usize, got: usize },
}

impl fmt::Display for WireError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            WireError::Short { need, got } => write!(f, "need {need} bytes, got {got}"),
        }
    }
}

impl std::error::Error for WireError {}

/// `copy enum XdpAction`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u32)]
pub enum XdpAction {
    Aborted = 0,
    Drop = 1,
    Pass = 2,
    Tx = 3,
    Redirect = 4,
}

impl XdpAction {
    /// Every action, in code order.
    const ALL: [XdpAction; 5] = [
        XdpAction::Aborted,
        XdpAction::Drop,
        XdpAction::Pass,
        XdpAction::Tx,
        XdpAction::Redirect,
    ];

    pub fn from_u64(v: u64) -> Option<XdpAction> {
        Self::ALL.into_iter().find(|&a| a as u64 == v)
    }
}

/// `ETH_ALEN`: bytes in a MAC address.
pub(crate) const ETH_ALEN: usize = 6;
pub const ETH_P_IPV4: u16 = 0x0800;
pub const IPPROTO_TCP: u8 = 6;
pub const TCP_FLAG_SYN: u16 = 0x0002;
pub const TCP_FLAG_ACK: u16 = 0x0010;

/// Ethernet + IPv4 (no options) + TCP header: 14 + 20 + 20 = 54 bytes
/// (432 bits), no implicit padding. Multi-byte fields are big-endian on the
/// wire; this struct holds them as host integers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct EthIpv4TcpWire {
    pub dst_mac: [u8; ETH_ALEN],
    pub src_mac: [u8; ETH_ALEN],
    pub ether_type: u16,
    pub ver_ihl: u8,
    pub tos: u8,
    pub total_len: u16,
    pub ident: u16,
    pub frag_off: u16,
    pub ttl: u8,
    pub proto: u8,
    pub ip_checksum: u16,
    pub src_ipv4: u32,
    pub dst_ipv4: u32,
    pub src_port: u16,
    pub dst_port: u16,
    pub seq_num: u32,
    pub ack_num: u32,
    pub data_offset_flags: u16,
    pub window_size: u16,
    pub tcp_checksum: u16,
    pub urgent_ptr: u16,
}

/// Field byte offsets of [`EthIpv4TcpWire`].
pub mod eth_ipv4_tcp {
    pub const DST_MAC: usize = 0;
    pub const SRC_MAC: usize = 6;
    pub const ETHER_TYPE: usize = 12;
    pub const VER_IHL: usize = 14;
    pub const TOS: usize = 15;
    pub const TOTAL_LEN: usize = 16;
    pub const IDENT: usize = 18;
    pub const FRAG_OFF: usize = 20;
    pub const TTL: usize = 22;
    pub const PROTO: usize = 23;
    pub const IP_CHECKSUM: usize = 24;
    pub const SRC_IPV4: usize = 26;
    pub const DST_IPV4: usize = 30;
    pub const SRC_PORT: usize = 34;
    pub const DST_PORT: usize = 36;
    pub const SEQ_NUM: usize = 38;
    pub const ACK_NUM: usize = 42;
    pub const DATA_OFFSET_FLAGS: usize = 46;
    pub const WINDOW_SIZE: usize = 48;
    pub const TCP_CHECKSUM: usize = 50;
    pub const URGENT_PTR: usize = 52;
}

impl WireFrame for EthIpv4TcpWire {
    const SIZE: usize = eth_ipv4_tcp::URGENT_PTR + size_of::<u16>();

    fn encode(&self) -> Vec<u8> {
        crate::port::eth_encode(self)
    }

    fn decode(b: &[u8]) -> Result<Self, WireError> {
        crate::port::eth_decode(b)
    }
}

/// Kernel-to-user SYN drop alert: 4 + 2 + 2 + 8 = 16 bytes, no padding.
/// `src_ipv4`, `dst_port` and `tcp_flags` are big-endian; `observed_pps`
/// is little-endian, as §27.2 states.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SynDropAlertWire {
    pub src_ipv4: u32,
    pub dst_port: u16,
    pub tcp_flags: u16,
    pub observed_pps: u64,
}

pub mod syn_drop_alert {
    pub const SRC_IPV4: usize = 0;
    pub const DST_PORT: usize = 4;
    pub const TCP_FLAGS: usize = 6;
    pub const OBSERVED_PPS: usize = 8;
}

impl WireFrame for SynDropAlertWire {
    const SIZE: usize = syn_drop_alert::OBSERVED_PPS + size_of::<u64>();

    fn encode(&self) -> Vec<u8> {
        let mut out = [0; Self::SIZE];
        crate::port::ffi::wire_alert_encode_into(*self, &mut out);
        out.to_vec()
    }

    fn decode(b: &[u8]) -> Result<Self, WireError> {
        crate::port::ffi::wire_alert_decode(b)
    }
}
