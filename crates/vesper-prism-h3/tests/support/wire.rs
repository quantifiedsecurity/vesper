//! Single-datagram UDP link for the opt-in endpoint tests.
use std::{net::UdpSocket, time::Duration};
use vesper_prism_h3::endpoint::{EndpointConfig, binding as tls};

pub const ADDRESS_KEY: &[u8] = &[0x63; 32];
pub const CLIENT_IP: &[u8] = &[127, 0, 0, 1];
pub const RETRY_ID: &[u8] = b"retry";
pub const RETRY_NS: u64 = 500 * MS;
pub const NEW_NS: u64 = 60_000 * MS;
pub const NAME: &[u8] = b"warp.test";
pub const ALPN: &[u8] = b"h3";
pub const ORIGINAL: &[u8] = b"original";
pub const SERVER: &[u8] = b"server01";
pub const CLIENT: &[u8] = b"client01";
pub const MTU: usize = 1200;
pub const MS: u64 = 1_000_000;
pub const MAX_PACING_LEAD_NS: u64 = 1_000 * MS;
pub const MAX_IDLE_MS: u64 = 60_000;
pub const STREAM_LIMIT: u64 = 16;
pub const HISTORY: u64 = 64;
pub const PKT_QUEUE: usize = HISTORY as usize;
pub const WINDOW: u64 = 1024;

pub fn params(scid: &[u8], server: bool) -> Vec<u8> {
    params_with_migration(scid, server, true)
}

pub fn params_with_migration(scid: &[u8], server: bool, enabled: bool) -> Vec<u8> {
    params_with_reset(scid, server, enabled, &[])
}

pub fn params_with_reset(scid: &[u8], server: bool, enabled: bool, token: &[u8]) -> Vec<u8> {
    use tls::repr::vesper__warp_2tls__params__ParamSpan as Span;
    let mut p = tls::params_default();
    p.initial_source_connection_id = Span {
        present: vesper_port_abi::Word::new(true),
        start: 0,
        len: scid.len() as u64,
    };
    let mut source = scid.to_vec();
    if server {
        p.original_destination_connection_id = Span {
            present: vesper_port_abi::Word::new(true),
            start: scid.len() as u64,
            len: ORIGINAL.len() as u64,
        };
        source.extend(ORIGINAL);
        if !token.is_empty() {
            p.stateless_reset_token = Span {
                present: vesper_port_abi::Word::new(true),
                start: source.len() as u64,
                len: token.len() as u64,
            };
            source.extend(token);
        }
    }
    p.disable_active_migration = vesper_port_abi::Word::new(!enabled);
    p.max_idle_timeout_ms = MAX_IDLE_MS;
    p.initial_max_streams_bidi = STREAM_LIMIT;
    p.initial_max_streams_uni = STREAM_LIMIT;
    p.initial_max_stream_data_bidi_local = WINDOW;
    p.initial_max_stream_data_bidi_remote = WINDOW;
    p.initial_max_stream_data_uni = WINDOW;
    p.initial_max_data = WINDOW * STREAM_LIMIT;
    p.max_datagram_frame_size = MTU as u64;
    tls::params_encode(&p, &source, server).unwrap()
}

const LOOPBACK: &str = "127.0.0.1:0";
const TIMEOUT: Duration = Duration::from_secs(2);
pub const RTT_NS: u64 = 10 * MS;

pub struct Wire {
    pub(crate) a: UdpSocket,
    b: UdpSocket,
}

impl Wire {
    pub fn new() -> Self {
        let a = UdpSocket::bind(LOOPBACK).unwrap();
        let b = UdpSocket::bind(LOOPBACK).unwrap();
        for (socket, peer) in [(&a, &b), (&b, &a)] {
            socket.connect(peer.local_addr().unwrap()).unwrap();
            socket.set_read_timeout(Some(TIMEOUT)).unwrap();
        }
        Self { a, b }
    }

    pub fn transfer(&self, buf: &mut [u8], to_server: bool) {
        let (tx, rx) = if to_server {
            (&self.a, &self.b)
        } else {
            (&self.b, &self.a)
        };
        assert_eq!(tx.send(buf).unwrap(), buf.len());
        buf.fill(0);
        assert_eq!(rx.recv(buf).unwrap(), buf.len());
    }
}

pub fn config() -> EndpointConfig {
    EndpointConfig {
        slots: STREAM_LIMIT * 4,
        history: HISTORY,
        mtu: MTU as u64,
        initial_rtt_ns: RTT_NS,
        retire_window_ns: 100 * MS,
        key_id: 1,
    }
}
