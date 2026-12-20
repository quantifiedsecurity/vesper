//! The stream layer's configuration and transport-parameter checks, and
//! the receive-side final-size checks, which run in the Vesper port
//! (`packages/vesper-warp/src/stream.ves`): every refusal reason, and the edges where a
//! value is just accepted.

use vesper_warp::frame::{Frame, MAX_STREAM_COUNT, StreamFrame};
use vesper_warp::stream::{
    MAX_FRAMES_PER_PACKET, PeerParams, RecvState, Role, SendState, StreamConfig, StreamSet,
};
use vesper_warp::{TransportErrorCode, varint};

/// RFC 9000 §7.5's smallest CRYPTO buffer.
const MIN_CRYPTO_BUFFER: u32 = 4096;
/// The most concurrent streams per direction a configuration may allow.
const MAX_CONCURRENT_STREAMS: u64 = 1 << 16;

fn validate(f: impl FnOnce(&mut StreamConfig)) -> Result<(), &'static str> {
    let mut cfg = StreamConfig::default();
    f(&mut cfg);
    cfg.validate()
}

#[test]
fn the_default_configuration_is_valid() {
    assert_eq!(StreamConfig::default().validate(), Ok(()));
}

#[test]
fn empty_stream_buffers_are_refused() {
    let empty = Err("stream buffers must be non-empty");
    assert_eq!(validate(|c| c.stream_window = 0), empty);
    assert_eq!(validate(|c| c.send_buffer = 0), empty);
}

#[test]
fn the_crypto_buffer_holds_at_least_4096_bytes() {
    assert!(validate(|c| c.crypto_buffer = MIN_CRYPTO_BUFFER - 1).is_err());
    assert_eq!(validate(|c| c.crypto_buffer = MIN_CRYPTO_BUFFER), Ok(()));
}

#[test]
fn stream_limits_and_the_connection_window_fit_their_frames() {
    let out = Err("stream limits out of range");
    assert_eq!(validate(|c| c.max_streams_bidi = MAX_STREAM_COUNT + 1), out);
    assert_eq!(validate(|c| c.max_streams_uni = MAX_STREAM_COUNT + 1), out);
    assert_eq!(validate(|c| c.conn_window = varint::MAX + 1), out);
    assert_eq!(validate(|c| c.conn_window = varint::MAX), Ok(()));
}

#[test]
fn concurrent_streams_are_bounded_per_direction() {
    let half = MAX_CONCURRENT_STREAMS / 2;
    assert_eq!(
        validate(|c| {
            c.max_streams_bidi = half;
            c.max_streams_uni = half;
        }),
        Ok(())
    );
    assert_eq!(
        validate(|c| {
            c.max_streams_bidi = half;
            c.max_streams_uni = half + 1;
        }),
        Err("at most 65536 concurrent streams per direction")
    );
}

#[test]
fn tracked_frames_hold_one_packet() {
    assert!(validate(|c| c.tracked_frames = MAX_FRAMES_PER_PACKET - 1).is_err());
    assert_eq!(
        validate(|c| c.tracked_frames = MAX_FRAMES_PER_PACKET),
        Ok(())
    );
}

fn client() -> StreamSet {
    let cfg = StreamConfig::default();
    StreamSet::new(Role::Client, cfg, cfg.local_params()).unwrap()
}

#[test]
fn peer_stream_limits_must_fit_max_streams() {
    let mut peer = StreamConfig::default().local_params();
    peer.initial_max_streams_uni = MAX_STREAM_COUNT + 1;
    let out = Err("peer stream limits out of range");
    assert_eq!(client().set_peer_params(peer), out);
    assert_eq!(client().reset_streams(peer), out);
    assert_eq!(client().raise_peer_params(peer), out);
}

#[test]
fn accepted_0rtt_parameters_may_not_shrink() {
    let old = StreamConfig::default().local_params();
    let fields: [fn(&mut PeerParams); 6] = [
        |p| p.initial_max_data -= 1,
        |p| p.initial_max_stream_data_bidi_local -= 1,
        |p| p.initial_max_stream_data_bidi_remote -= 1,
        |p| p.initial_max_stream_data_uni -= 1,
        |p| p.initial_max_streams_bidi -= 1,
        |p| p.initial_max_streams_uni -= 1,
    ];
    for shrink in fields {
        let mut peer = old;
        shrink(&mut peer);
        assert_eq!(
            client().raise_peer_params(peer),
            Err("the server reduced a remembered transport parameter")
        );
    }
    assert_eq!(client().raise_peer_params(old), Ok(()));
}

#[test]
fn raised_parameters_raise_the_credit_of_open_streams() {
    let mut c = client();
    let bidi = c.open(false).unwrap();
    let uni = c.open(true).unwrap();
    let mut peer = *c.peer_params();
    peer.initial_max_stream_data_bidi_remote += 1;
    peer.initial_max_stream_data_uni += 2;
    c.raise_peer_params(peer).unwrap();
    let credit = |id| c.send_stream(id).unwrap().max_data();
    assert_eq!(credit(bidi), peer.initial_max_stream_data_bidi_remote);
    assert_eq!(credit(uni), peer.initial_max_stream_data_uni);
}

#[test]
fn a_peer_bidi_stream_takes_the_bidi_local_credit() {
    let cfg = StreamConfig::default();
    let mut peer = cfg.local_params();
    peer.initial_max_stream_data_bidi_local = 1000;
    let mut s = StreamSet::new(Role::Server, cfg, peer).unwrap();
    // Client-initiated bidirectional stream 0.
    let data = [0u8; 1];
    s.on_frame(&stream(0, 0, &data, false)).unwrap();
    assert_eq!(s.send_stream(0).unwrap().max_data(), 1000);
    assert_eq!(s.send_state(0), Some(SendState::Ready));
}

fn stream(id: u64, offset: u64, data: &[u8], fin: bool) -> Frame<'_> {
    Frame::Stream(StreamFrame {
        stream_id: id,
        offset,
        data,
        fin,
        has_length: true,
    })
}

#[test]
fn final_size_checks_cover_every_edge() {
    let cfg = StreamConfig::default();
    let mut s = StreamSet::new(Role::Server, cfg, cfg.local_params()).unwrap();
    let data = [7u8; 4];
    s.on_frame(&stream(0, 0, &data, true)).unwrap();
    assert_eq!(s.recv_state(0), Some(RecvState::DataRecvd));
    // A repeat of the same final frame is fine.
    s.on_frame(&stream(0, 0, &data, true)).unwrap();
    // Data past the final size, or a different final size.
    let code = |r: Result<(), vesper_warp::stream::TransportError>| r.unwrap_err().code;
    assert_eq!(
        code(s.on_frame(&stream(0, 4, &data, false))),
        TransportErrorCode::FinalSizeError
    );
    assert_eq!(
        code(s.on_frame(&stream(0, 0, &data[..3], true))),
        TransportErrorCode::FinalSizeError
    );
    // A RESET_STREAM with another final size.
    assert_eq!(
        code(s.on_frame(&Frame::ResetStream {
            stream_id: 0,
            error_code: 0,
            final_size: 5,
        })),
        TransportErrorCode::FinalSizeError
    );
    // A FIN below data already received on another stream.
    s.on_frame(&stream(4, 0, &data, false)).unwrap();
    let err = s.on_frame(&stream(4, 0, &data[..2], true)).unwrap_err();
    assert_eq!(err.code, TransportErrorCode::FinalSizeError);
}

#[test]
fn an_offset_overflow_is_a_frame_encoding_error() {
    let cfg = StreamConfig::default();
    let mut s = StreamSet::new(Role::Server, cfg, cfg.local_params()).unwrap();
    let data = [0u8; 2];
    let err = s.on_frame(&stream(0, u64::MAX, &data, false)).unwrap_err();
    assert_eq!(err.code, TransportErrorCode::FrameEncodingError);
}
