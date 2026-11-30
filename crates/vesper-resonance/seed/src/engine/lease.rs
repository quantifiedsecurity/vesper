//! The frozen Rust lease frame writer and period helpers, which the Vesper
//! port (`vesper/src/lease.ves`) replaced in the package `vesper-resonance`
//! (flip of #3918; speed record in the pull request).

use crate::lease::{LeaseError, RtBufferLease};

/// `RtBufferLease::write_frame`.
pub(crate) fn write_frame(
    lease: &mut RtBufferLease,
    frame: usize,
    samples: &[f32],
) -> Result<(), LeaseError> {
    if lease.written >= lease.frames {
        return Err(LeaseError::Full);
    }
    if frame != lease.written {
        return Err(LeaseError::OutOfOrder {
            expected: lease.written,
            got: frame,
        });
    }
    if samples.len() != lease.channels {
        return Err(LeaseError::ChannelCount {
            expected: lease.channels,
            got: samples.len(),
        });
    }
    if samples.iter().any(|s| !s.is_finite()) {
        return Err(LeaseError::NonFinite);
    }
    let data = lease.data.as_mut().expect("live lease holds its buffer");
    let base = frame * lease.channels;
    data[base..base + lease.channels].copy_from_slice(samples);
    lease.written += 1;
    Ok(())
}

/// The silencing of every unwritten frame of a period.
pub(crate) fn silence(data: &mut [f32], written: usize, channels: usize) {
    data[written * channels..].fill(0.0);
}

/// The copy of a committed period into the driver's buffer.
pub(crate) fn copy_samples(out: &mut [f32], data: &[f32]) {
    out.copy_from_slice(data);
}

/// Whether a lease with `written` of `frames` frames may be committed as
/// rendered.
pub(crate) fn rendered(written: usize, frames: usize) -> bool {
    written == frames
}

/// Whether the driver may take a committed period into `out`.
pub(crate) fn takes(committed: usize, out_len: usize, channels: usize, frames: usize) -> bool {
    committed > 0 && out_len == channels * frames
}
