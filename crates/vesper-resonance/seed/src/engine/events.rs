//! The frozen Rust parameter-event codec, ramps and validation, which the
//! Vesper port (`vesper/src/events.ves`) replaced in the package
//! `vesper-resonance` (flip of #3918; speed record in the pull request).

use crate::events::{
    EVENT_WIRE_BYTES, EventError, ParamRamp, ParamTable, RAMP_LANES, RampTile, RtParamEvent,
};

/// `RtParamEvent::encode`: the 16-byte little-endian wire frame.
pub(crate) fn encode(ev: &RtParamEvent) -> [u8; EVENT_WIRE_BYTES] {
    let mut b = [0u8; EVENT_WIRE_BYTES];
    b[0..2].copy_from_slice(&ev.sample_offset.to_le_bytes());
    b[2..4].copy_from_slice(&ev.node_id.to_le_bytes());
    b[4..8].copy_from_slice(&ev.param_id.to_le_bytes());
    b[8..12].copy_from_slice(&ev.target.to_bits().to_le_bytes());
    b[12..16].copy_from_slice(&ev.ramp_samples.to_le_bytes());
    b
}

/// `RtParamEvent::decode`: one wire frame; non-finite targets are rejected.
pub(crate) fn decode(b: &[u8; EVENT_WIRE_BYTES]) -> Result<RtParamEvent, EventError> {
    let target = f32::from_bits(u32::from_le_bytes([b[8], b[9], b[10], b[11]]));
    if !target.is_finite() {
        return Err(EventError::NonFiniteTarget);
    }
    Ok(RtParamEvent {
        sample_offset: u16::from_le_bytes([b[0], b[1]]),
        node_id: u16::from_le_bytes([b[2], b[3]]),
        param_id: u32::from_le_bytes([b[4], b[5], b[6], b[7]]),
        target,
        ramp_samples: u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
    })
}

/// `decode_events`: decode `bytes` into the caller's `out`.
pub(crate) fn decode_events<'a>(
    bytes: &[u8],
    out: &'a mut [RtParamEvent],
) -> Result<&'a [RtParamEvent], EventError> {
    if !bytes.len().is_multiple_of(EVENT_WIRE_BYTES) {
        return Err(EventError::TrailingBytes(bytes.len() % EVENT_WIRE_BYTES));
    }
    let n = bytes.len() / EVENT_WIRE_BYTES;
    if n > out.len() {
        return Err(EventError::OverBudget { max: out.len() });
    }
    let (frames, _) = bytes.as_chunks::<EVENT_WIRE_BYTES>();
    for (slot, frame) in out.iter_mut().zip(frames) {
        *slot = decode(frame)?;
    }
    Ok(&out[..n])
}

/// `ParamRamp::set`.
pub(crate) fn ramp_set(r: &mut ParamRamp, target: f32, ramp_samples: u32) {
    r.target = target;
    if ramp_samples == 0 {
        r.current = target;
        r.step = 0.0;
        r.remaining = 0;
    } else {
        r.step = (target - r.current) / ramp_samples as f32;
        r.remaining = ramp_samples;
    }
}

/// `ParamRamp::next_value`.
pub(crate) fn ramp_next(r: &mut ParamRamp) -> f32 {
    if r.remaining > 0 {
        r.remaining -= 1;
        r.current = if r.remaining == 0 {
            r.target
        } else {
            r.current + r.step
        };
    }
    r.current
}

/// `RampTile::set_lane`.
pub(crate) fn tile_set_lane(t: &mut RampTile, lane: usize, target: f32, ramp_samples: u32) {
    t.target[lane] = target;
    if ramp_samples == 0 {
        t.current[lane] = target;
        t.step[lane] = 0.0;
        t.remaining[lane] = 0;
    } else {
        t.step[lane] = (target - t.current[lane]) / ramp_samples as f32;
        t.remaining[lane] = ramp_samples;
    }
}

/// `RampTile::advance_lane_scalar`.
#[inline]
pub(crate) fn tile_advance_lane(t: &mut RampTile, lane: usize) -> f32 {
    let rem = t.remaining[lane];
    if rem > 0 {
        let next_rem = rem - 1;
        t.remaining[lane] = next_rem;
        t.current[lane] = if next_rem == 0 {
            t.target[lane]
        } else {
            t.current[lane] + t.step[lane]
        };
    }
    t.current[lane]
}

/// `RampTile::scalar_next`.
pub(crate) fn tile_next(t: &mut RampTile) {
    for lane in 0..RAMP_LANES {
        tile_advance_lane(t, lane);
    }
}

/// `validate_events`.
pub(crate) fn validate_events<P: ParamTable>(
    events: &[RtParamEvent],
    block: usize,
    params: &mut P,
) -> Result<(), EventError> {
    let mut prev = 0u16;
    for (k, ev) in events.iter().enumerate() {
        if usize::from(ev.sample_offset) >= block {
            return Err(EventError::OffsetOutOfBlock {
                offset: ev.sample_offset,
                block,
            });
        }
        if ev.sample_offset < prev {
            return Err(EventError::Unsorted { index: k });
        }
        if !ev.target.is_finite() {
            return Err(EventError::NonFiniteTarget);
        }
        prev = ev.sample_offset;
        if !params.has_ramp(ev.node_id, ev.param_id) {
            return Err(EventError::UnknownParam {
                node_id: ev.node_id,
                param_id: ev.param_id,
            });
        }
    }
    Ok(())
}
