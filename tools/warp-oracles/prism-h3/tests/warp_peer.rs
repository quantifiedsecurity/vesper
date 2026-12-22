//! Independent WebTransport peer for the Vesper Warp stream adapter.
//! The peer supplies and parses HTTP/3 bytes, without importing the
//! Rust Prism connection or its in-memory transport.
#![cfg(peer_binding)]
// The oracle library links the Vesper server that build.rs compiles, and
// `vesper-crypto-sys` resolves its crypto imports.
extern crate oracle_prism_h3;
extern crate vesper_crypto_sys;

#[allow(clippy::all, unused, dead_code, non_snake_case, non_camel_case_types)]
mod h3_peer {
    include!(concat!(env!("OUT_DIR"), "/peer_binding.rs"));
}

use wtransport_proto::{
    bytes::BufferReader,
    datagram::Datagram,
    frame::Frame,
    headers::Headers,
    session::{SessionRequest, SessionResponse},
    settings::{SettingId, Settings},
    stream_header::{StreamHeader, StreamKind},
    varint::VarInt,
};

const MAX_STREAM: usize = 256;
const PAYLOAD_LIMITS: [u64; 7] = [12, 13, 19, 63, 64, 128, 1200];

fn control_stream() -> Vec<u8> {
    let mut control = Vec::new();
    StreamHeader::new_control().write(&mut control).unwrap();
    Settings::builder()
        .qpack_max_table_capacity(VarInt::from_u32(0))
        .qpack_blocked_streams(VarInt::from_u32(0))
        .enable_webtransport()
        .enable_connect_protocol()
        .enable_h3_datagrams()
        .webtransport_max_sessions(VarInt::from_u32(1))
        .build()
        .generate_frame()
        .write(&mut control)
        .unwrap();
    control
}

fn request(path: &str) -> Vec<u8> {
    let mut req = SessionRequest::new(format!("https://prism.test:4433/{path}")).unwrap();
    req.insert("origin", "https://app.test").unwrap();
    let mut payload = Vec::new();
    req.headers().generate_frame().write(&mut payload).unwrap();
    payload
}

#[test]
fn webtransport_connect_over_warp_streams() {
    let control = control_stream();
    for path in ["", "chat?room=1", "a/b/c", "chat?q=%20"] {
        let req = request(path);
        for limit in PAYLOAD_LIMITS {
            let mut settings = [0; MAX_STREAM];
            let mut response = [0; MAX_STREAM];
            let mut lengths = [0; 2];
            assert!(
                h3_peer::exchange(
                    &control,
                    &req,
                    limit,
                    &mut settings,
                    &mut response,
                    &mut lengths,
                    &[],
                    &mut []
                ),
                "CONNECT {path:?}, payload limit {limit}"
            );
            let mut ctl = BufferReader::new(&settings[..lengths[0] as usize]);
            let h = StreamHeader::read_from_buffer(&mut ctl).unwrap().unwrap();
            assert!(matches!(h.kind(), StreamKind::Control));
            let frame = Frame::read_from_buffer(&mut ctl).unwrap().unwrap();
            let advertised = Settings::with_frame(&frame).unwrap();
            for key in [
                SettingId::EnableConnectProtocol,
                SettingId::EnableWebTransport,
                SettingId::WebTransportMaxSessions,
            ] {
                assert_eq!(advertised.get(key), Some(VarInt::from_u32(1)));
            }
            // This transport carries datagrams on the CONNECT stream using
            // capsules. Advertising an unreliable QUIC path would be wrong.
            assert_eq!(advertised.get(SettingId::H3Datagram), None);
            assert_eq!(ctl.capacity(), 0);
            let mut stream = BufferReader::new(&response[..lengths[1] as usize]);
            let headers = Frame::read_from_buffer(&mut stream).unwrap().unwrap();
            let response =
                SessionResponse::try_from(Headers::with_frame(&headers).unwrap()).unwrap();
            assert_eq!(response.code().into_inner(), 200);
            assert_eq!(stream.capacity(), 0);
        }
    }
}

#[test]
fn truncated_connect_is_not_accepted() {
    let request = request("chat");
    let control = control_stream();
    for end in 0..request.len() {
        assert!(!h3_peer::exchange(
            &control,
            &request[..end],
            19,
            &mut [0; MAX_STREAM],
            &mut [0; MAX_STREAM],
            &mut [0; 2],
            &[],
            &mut []
        ));
    }
}

#[test]
fn webtransport_datagrams_on_a_confirmed_session() {
    const FIRST_SESSION: &[u8] = &[0];
    const RECORDS: usize = 3;
    let first = Datagram::read(FIRST_SESSION).unwrap().qstream_id();
    for n in [0, 1, 63, 64, 127, 255, 1_100] {
        let bytes = vec![0x81; n];
        let data = Datagram::new(first, &bytes);
        let mut wire = vec![0; data.write_size()];
        data.write(&mut wire).unwrap();
        let mut echo = vec![0; wire.len()];
        let mut settings = [0; MAX_STREAM];
        let mut lengths = [0; RECORDS];
        assert!(h3_peer::exchange(
            &control_stream(),
            &request("datagrams"),
            64,
            &mut settings,
            &mut [0; MAX_STREAM],
            &mut lengths,
            &wire,
            &mut echo
        ));
        let mut ctl = BufferReader::new(&settings[..lengths[0] as usize]);
        StreamHeader::read_from_buffer(&mut ctl).unwrap().unwrap();
        let frame = Frame::read_from_buffer(&mut ctl).unwrap().unwrap();
        let advertised = Settings::with_frame(&frame).unwrap();
        assert_eq!(
            advertised.get(SettingId::H3Datagram),
            Some(VarInt::from_u32(1))
        );
        assert_eq!(lengths[2] as usize, wire.len());
        let received = Datagram::read(&echo).unwrap();
        assert_eq!(received.qstream_id(), first);
        assert_eq!(received.payload(), bytes);
    }
}
