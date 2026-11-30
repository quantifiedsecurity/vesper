//! The frozen Rust slab geometry and delay-line ring code, which the Vesper
//! port (`vesper/src/slab.ves`) replaced in the package `vesper-resonance`
//! (flip of #3918; speed record in the pull request).

use crate::slab::{DelaySlab, SlabError, TILE_BYTES, TILE_SAMPLES, TiledSlab};

/// One delay line's ring metadata.
#[derive(Clone, Copy, Debug)]
pub(crate) struct DelaySlotMeta {
    pub(crate) offset: usize,
    pub(crate) delay: usize,
    pub(crate) cap: usize,
    pub(crate) stride: usize,
    pub(crate) head: usize,
}

/// `TiledSlab::new`.
pub(crate) fn tiled_new(buffers: usize, block: usize) -> Result<TiledSlab, SlabError> {
    let too_large = SlabError::TooLarge { buffers, block };
    let stride =
        block.checked_add(TILE_SAMPLES - 1).ok_or(too_large)? / TILE_SAMPLES * TILE_SAMPLES;
    let len = buffers
        .checked_mul(stride)
        .and_then(|n| n.checked_add(TILE_SAMPLES - 1))
        .ok_or(too_large)?;
    len.checked_mul(std::mem::size_of::<f32>())
        .filter(|&b| b <= isize::MAX as usize)
        .ok_or(too_large)?;
    let data = vec![0.0f32; len];
    // `align_offset` counts elements; at most 15 for a 4-byte-aligned
    // pointer and a 64-byte target.
    let base = data.as_ptr().align_offset(TILE_BYTES);
    if base >= TILE_SAMPLES {
        return Err(SlabError::Unalignable);
    }
    Ok(TiledSlab {
        data,
        base,
        stride,
        buffers,
        block,
    })
}

/// `DelaySlab::new`.
pub(crate) fn delay_new(delays: &[u32], block: usize) -> Result<DelaySlab, SlabError> {
    let too_large = SlabError::TooLarge {
        buffers: delays.len(),
        block,
    };
    if block == 0 {
        return Err(too_large);
    }
    if delays.is_empty() {
        return Ok(DelaySlab {
            data: Vec::new(),
            base: 0,
            slots: Vec::new(),
            block,
            total_stride: 0,
        });
    }
    let mut slots = Vec::with_capacity(delays.len());
    let mut total_stride = 0usize;
    for &d in delays {
        let delay = d as usize;
        let cap = delay.checked_add(block).ok_or(too_large)?;
        let stride =
            cap.checked_add(TILE_SAMPLES - 1).ok_or(too_large)? / TILE_SAMPLES * TILE_SAMPLES;
        slots.push(DelaySlotMeta {
            offset: total_stride,
            delay,
            cap,
            stride,
            head: 0,
        });
        total_stride = total_stride.checked_add(stride).ok_or(too_large)?;
    }
    let len = total_stride
        .checked_add(TILE_SAMPLES - 1)
        .ok_or(too_large)?;
    len.checked_mul(std::mem::size_of::<f32>())
        .filter(|&b| b <= isize::MAX as usize)
        .ok_or(too_large)?;
    let data = vec![0.0f32; len];
    let base = data.as_ptr().align_offset(TILE_BYTES);
    if base >= TILE_SAMPLES {
        return Err(SlabError::Unalignable);
    }
    Ok(DelaySlab {
        data,
        base,
        slots,
        block,
        total_stride,
    })
}

/// `DelaySlab::line_delay`.
pub(crate) fn line_delay(s: &DelaySlab, line: usize) -> Option<usize> {
    s.slots.get(line).map(|s| s.delay)
}

/// `DelaySlab::line_stride`.
pub(crate) fn line_stride(s: &DelaySlab, line: usize) -> Option<usize> {
    s.slots.get(line).map(|s| s.stride)
}

/// `DelaySlab::line_addresses`.
pub(crate) fn line_addresses(s: &DelaySlab) -> impl Iterator<Item = usize> + '_ {
    s.slots
        .iter()
        .map(|m| s.data[s.base + m.offset..].as_ptr() as usize)
}

/// `DelaySlab::write`.
pub(crate) fn write(s: &mut DelaySlab, line: usize, input: &[f32]) {
    let Some(&slot) = s.slots.get(line) else {
        return;
    };
    let ring = &mut s.data[s.base + slot.offset..s.base + slot.offset + slot.cap];
    if input.len() <= slot.cap {
        let first = input.len().min(slot.cap - slot.head);
        ring[slot.head..slot.head + first].copy_from_slice(&input[..first]);
        if first < input.len() {
            ring[..input.len() - first].copy_from_slice(&input[first..]);
        }
    } else {
        for (k, &x) in input.iter().enumerate() {
            ring[(slot.head + k) % slot.cap] = x;
        }
    }
}

/// `DelaySlab::read`.
pub(crate) fn read(s: &DelaySlab, line: usize, out: &mut [f32]) {
    let Some(&slot) = s.slots.get(line) else {
        return;
    };
    let ring = &s.data[s.base + slot.offset..s.base + slot.offset + slot.cap];
    let start = if slot.head >= slot.delay {
        slot.head - slot.delay
    } else if slot.delay <= slot.cap {
        slot.head + slot.cap - slot.delay
    } else {
        (slot.head + slot.cap - (slot.delay % slot.cap)) % slot.cap
    };
    let n = out.len();
    if n <= slot.cap {
        let first = n.min(slot.cap - start);
        out[..first].copy_from_slice(&ring[start..start + first]);
        if first < n {
            out[first..].copy_from_slice(&ring[..n - first]);
        }
    } else {
        for (k, y) in out.iter_mut().enumerate() {
            *y = ring[(start + k) % slot.cap];
        }
    }
}

/// `DelaySlab::advance_all`.
pub(crate) fn advance_all(s: &mut DelaySlab, block: usize) {
    for slot in &mut s.slots {
        let next = slot.head + block;
        slot.head = if next < slot.cap {
            next
        } else {
            next % slot.cap
        };
    }
}
