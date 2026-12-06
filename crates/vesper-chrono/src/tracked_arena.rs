//! Kernel-tracked arena checkpoints (§31.1 item 2).
//!
//! A [`TrackedArena`] is checkpointable memory whose writes are recorded by
//! the MMU, not by an API: it lives in a
//! [`vesper_fiber_abi::write_watch::TrackedRegion`] (`mprotect` faults on
//! Linux and macOS, write watches on Windows), so stores through raw
//! pointers into it, from generated code, FFI or `unsafe` Rust, are seen
//! by the next [`TrackedArena::checkpoint`]. A checkpoint copies only the
//! shards whose pages were written in the epoch and returns them as an
//! [`ArenaDelta`] in the same versioned format as [`crate::ShardArena`], so
//! [`ArenaDelta::apply`], [`crate::arena::rebuild_arena`] and flight-recorder
//! snapshot epochs work unchanged.
//!
//! Unlike [`crate::ShardArena`] this arena does not share shards with its
//! checkpoints copy-on-write: the delta owns copies of the dirty shards
//! (its cost is one copy per written shard per epoch, the same bytes the
//! delta must hold anyway). Shards are whole pages (a power of two, at least
//! the page size and at most 1 MiB).
//!
//! This crate contains no unsafe code; it hands out a raw pointer
//! ([`TrackedArena::as_mut_ptr`]) and the caller's own unsafe stores are what
//! the tracking catches. Rust ownership of the arena is not evidence that
//! the Vesper source rules for region writes are implemented.
use std::io;

use vesper_fiber_abi::write_watch::{Mechanism, TrackedRegion};

use crate::arena::{ArenaDelta, ArenaError, MAX_SHARD_LEN, MIN_SHARD_LEN};
use crate::ring::{FlightRecorder, RecordError};

/// Errors of a [`TrackedArena`].
#[derive(Debug)]
pub enum TrackedArenaError {
    Arena(ArenaError),
    /// The kernel refused to map or (re-)arm the region.
    Os(io::Error),
    /// [`TrackedArena::capture`] ended the epoch but the recorder rejected
    /// its image. The image is handed back so it can still be recorded
    /// (for example `recorder.capture_snapshot(time, &image.encode())` on a
    /// larger recorder); later deltas build on it.
    NotRecorded {
        image: Box<ArenaDelta>,
        error: RecordError,
    },
}

impl std::fmt::Display for TrackedArenaError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Arena(e) => write!(f, "{e}"),
            Self::Os(e) => write!(f, "chrono tracked arena: {e}"),
            Self::NotRecorded { image, error } => write!(
                f,
                "chrono tracked arena: epoch {} image not recorded: {error}",
                image.epoch
            ),
        }
    }
}
impl std::error::Error for TrackedArenaError {}
impl From<ArenaError> for TrackedArenaError {
    fn from(e: ArenaError) -> Self {
        Self::Arena(e)
    }
}
impl From<io::Error> for TrackedArenaError {
    fn from(e: io::Error) -> Self {
        Self::Os(e)
    }
}

/// Checkpointable memory tracked by the kernel. See the module docs.
#[derive(Debug)]
pub struct TrackedArena {
    region: TrackedRegion,
    len: usize,
    shard_len: usize,
    epoch: u64,
    shards: usize,
}

impl TrackedArena {
    /// `len` bytes in shards of `shard_len` (a power of two in
    /// `page..=1 MiB`), zeroed and armed at epoch 0.
    pub fn new(len: usize, shard_len: usize) -> Result<Self, TrackedArenaError> {
        let page = vesper_fiber_abi::write_watch::page_size();
        let count = Self::shard_count_for(len, shard_len, page)?;
        let mut region = TrackedRegion::new(count * shard_len)?;
        region.arm()?;
        Ok(Self {
            region,
            len,
            shard_len,
            epoch: 0,
            shards: count,
        })
    }

    #[cfg(vesper_port)]
    fn check_delta(
        arena_len: usize,
        arena_shard_len: usize,
        arena_shard_count: usize,
        arena_epoch: u64,
        delta: &ArenaDelta,
        require_keyframe: bool,
    ) -> Result<(), ArenaError> {
        const DELTA_OK: u32 = 0;
        const DELTA_NO_KEYFRAME: u32 = 1;
        const DELTA_SHAPE_MISMATCH: u32 = 2;
        const DELTA_EPOCH_MISMATCH: u32 = 3;

        let mut pairs = Vec::with_capacity(delta.shards.len() * 2);
        for (i, bytes) in &delta.shards {
            pairs.push(u64::from(*i));
            pairs.push(bytes.len() as u64);
        }
        let r = crate::port::vesper::chrono_tracked_arena_delta_check(
            arena_len as u64,
            arena_shard_len as u64,
            arena_shard_count as u64,
            arena_epoch,
            delta.len,
            u64::from(delta.shard_len),
            delta.epoch,
            delta.keyframe,
            require_keyframe,
            &pairs,
        );
        match r.status {
            DELTA_OK => Ok(()),
            DELTA_NO_KEYFRAME => Err(ArenaError::NoKeyframe),
            DELTA_SHAPE_MISMATCH => Err(ArenaError::ShapeMismatch),
            DELTA_EPOCH_MISMATCH => Err(ArenaError::EpochMismatch {
                expected: r.expected_epoch,
                found: delta.epoch,
            }),
            _ => Err(ArenaError::BadShard(r.bad_shard)),
        }
    }

    #[cfg(not(vesper_port))]
    fn check_delta(
        arena_len: usize,
        arena_shard_len: usize,
        arena_shard_count: usize,
        arena_epoch: u64,
        delta: &ArenaDelta,
        require_keyframe: bool,
    ) -> Result<(), ArenaError> {
        Self::check_delta_rust(
            arena_len,
            arena_shard_len,
            arena_shard_count,
            arena_epoch,
            delta,
            require_keyframe,
        )
    }

    #[cfg(any(not(vesper_port), test))]
    fn check_delta_rust(
        arena_len: usize,
        arena_shard_len: usize,
        arena_shard_count: usize,
        arena_epoch: u64,
        delta: &ArenaDelta,
        require_keyframe: bool,
    ) -> Result<(), ArenaError> {
        if require_keyframe && !delta.keyframe {
            return Err(ArenaError::NoKeyframe);
        }
        if delta.len != arena_len as u64 || delta.shard_len as usize != arena_shard_len {
            return Err(ArenaError::ShapeMismatch);
        }
        if !require_keyframe {
            let expected = arena_epoch + 1;
            if !delta.keyframe && delta.epoch != expected {
                return Err(ArenaError::EpochMismatch {
                    expected,
                    found: delta.epoch,
                });
            }
            if delta.keyframe && delta.epoch == 0 {
                return Err(ArenaError::EpochMismatch {
                    expected: 1,
                    found: 0,
                });
            }
        }
        for (i, bytes) in &delta.shards {
            if *i as usize >= arena_shard_count || bytes.len() != arena_shard_len {
                return Err(ArenaError::BadShard(*i));
            }
        }
        Ok(())
    }

    #[cfg(vesper_port)]
    pub(crate) fn shard_count_for(
        len: usize,
        shard_len: usize,
        page: usize,
    ) -> Result<usize, ArenaError> {
        let count = crate::port::vesper::chrono_tracked_arena_geometry(
            len as u64,
            shard_len as u64,
            page as u64,
            MIN_SHARD_LEN as u64,
            MAX_SHARD_LEN as u64,
        );
        if count == 0 {
            Err(ArenaError::BadGeometry { len, shard_len })
        } else {
            Ok(count as usize)
        }
    }

    #[cfg(not(vesper_port))]
    pub(crate) fn shard_count_for(
        len: usize,
        shard_len: usize,
        page: usize,
    ) -> Result<usize, ArenaError> {
        Self::shard_count_for_rust(len, shard_len, page)
    }

    #[cfg(any(not(vesper_port), test))]
    pub(crate) fn shard_count_for_rust(
        len: usize,
        shard_len: usize,
        page: usize,
    ) -> Result<usize, ArenaError> {
        if !shard_len.is_power_of_two()
            || shard_len < page.max(MIN_SHARD_LEN)
            || shard_len > MAX_SHARD_LEN
            || len == 0
            || u32::try_from(len.div_ceil(shard_len)).is_err()
        {
            return Err(ArenaError::BadGeometry { len, shard_len });
        }
        Ok(len.div_ceil(shard_len))
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn shard_len(&self) -> usize {
        self.shard_len
    }
    pub fn shard_count(&self) -> usize {
        self.shards
    }
    /// Checkpoints taken so far.
    pub fn epoch(&self) -> u64 {
        self.epoch
    }
    /// How writes are tracked on this host.
    pub fn mechanism(&self) -> Mechanism {
        self.region.mechanism()
    }
    /// Write faults serviced for this arena (Unix; 0 on Windows).
    pub fn serviced_faults(&self) -> u64 {
        self.region.serviced_faults()
    }
    /// The first byte. In-bounds stores through it are tracked (the arena's
    /// mapping spans `shard_count() * shard_len()` bytes).
    pub fn as_mut_ptr(&mut self) -> *mut u8 {
        self.region.as_mut_ptr()
    }
    fn check(&self, offset: usize, len: usize) -> Result<(), ArenaError> {
        match offset.checked_add(len) {
            Some(end) if end <= self.len => Ok(()),
            _ => Err(ArenaError::OutOfBounds {
                offset,
                len,
                arena: self.len,
            }),
        }
    }
    pub fn read(&self, offset: usize, out: &mut [u8]) -> Result<(), TrackedArenaError> {
        self.check(offset, out.len())?;
        Ok(self.region.read(offset, out)?)
    }
    /// A safe write; tracked by the same pages as a raw store.
    pub fn write(&mut self, offset: usize, data: &[u8]) -> Result<(), TrackedArenaError> {
        self.check(offset, data.len())?;
        Ok(self.region.write(offset, data)?)
    }
    /// The shards written since the last checkpoint, without ending the
    /// epoch (the region keeps tracking).
    fn dirty_shards(&mut self) -> Result<Vec<u32>, TrackedArenaError> {
        let per_shard = self.shard_len / self.region.page_size();
        let mut dirty = vec![false; self.shards];
        for page in self.region.take_dirty()? {
            if let Some(d) = dirty.get_mut(page / per_shard) {
                *d = true;
            }
        }
        Ok(dirty
            .iter()
            .enumerate()
            .filter(|(_, d)| **d)
            .map(|(i, _)| i as u32)
            .collect())
    }
    fn shard_bytes(&self, index: u32) -> Result<Vec<u8>, TrackedArenaError> {
        let mut bytes = vec![0; self.shard_len];
        self.region
            .read(index as usize * self.shard_len, &mut bytes)?;
        Ok(bytes)
    }
    /// End the epoch: the delta of every shard written (by any means) since
    /// the previous checkpoint, with its bytes now, ascending by shard.
    pub fn checkpoint(&mut self) -> Result<ArenaDelta, TrackedArenaError> {
        let dirty = self.dirty_shards()?;
        self.epoch += 1;
        let shards = dirty
            .into_iter()
            .map(|i| Ok((i, self.shard_bytes(i)?)))
            .collect::<Result<Vec<_>, TrackedArenaError>>()?;
        Ok(ArenaDelta {
            keyframe: false,
            epoch: self.epoch,
            len: self.len as u64,
            shard_len: self.shard_len as u32,
            shards,
        })
    }
    /// End the epoch with a self-contained image of every shard.
    pub fn keyframe(&mut self) -> Result<ArenaDelta, TrackedArenaError> {
        let mut delta = self.checkpoint()?;
        delta.keyframe = true;
        delta.shards = (0..self.shard_count() as u32)
            .map(|i| Ok((i, self.shard_bytes(i)?)))
            .collect::<Result<Vec<_>, TrackedArenaError>>()?;
        Ok(delta)
    }
    /// Replay a delta (or keyframe) onto this arena, as
    /// [`ArenaDelta::apply`] does for a `ShardArena`: a delta must follow
    /// the arena's epoch, a keyframe applies at any epoch. Writes made in
    /// the current epoch are kept unless the delta overwrites their shard.
    /// The epoch then becomes the delta's.
    pub fn apply(&mut self, delta: &ArenaDelta) -> Result<(), TrackedArenaError> {
        Self::check_delta(
            self.len,
            self.shard_len,
            self.shard_count(),
            self.epoch,
            delta,
            false,
        )?;
        for (i, bytes) in &delta.shards {
            self.region.write(*i as usize * self.shard_len, bytes)?;
        }
        // The replayed state is the delta's epoch; what replay wrote is
        // already in `delta`, so the next delta must not repeat it. Writes
        // of the abandoned epoch that the delta did not overwrite are lost
        // from tracking as well, so a replica should not mix local writes
        // with replay.
        self.region.take_dirty()?;
        self.epoch = delta.epoch;
        Ok(())
    }
    /// Return to the state of `image`, a keyframe, discarding every write
    /// since. Only shards that differ from it are rewritten. The epoch
    /// becomes the image's, so the next delta follows it and carries only
    /// writes made after the restore.
    pub fn restore(&mut self, image: &ArenaDelta) -> Result<(), TrackedArenaError> {
        Self::check_delta(
            self.len,
            self.shard_len,
            self.shard_count(),
            self.epoch,
            image,
            true,
        )?;
        for (i, bytes) in &image.shards {
            if self.shard_bytes(*i)? != *bytes {
                self.region.write(*i as usize * self.shard_len, bytes)?;
            }
        }
        self.region.take_dirty()?;
        self.epoch = image.epoch;
        Ok(())
    }
    /// Store this epoch's checkpoint in `recorder` as a snapshot epoch:
    /// every `keyframe_every`-th epoch (1, 1 + k, …) as a keyframe, the
    /// others as deltas (see [`crate::arena::capture_arena_epoch`]).
    /// Returns the epoch id and the image. If the recorder rejects the
    /// image, the epoch has still ended and the image comes back in
    /// [`TrackedArenaError::NotRecorded`].
    pub fn capture(
        &mut self,
        recorder: &mut FlightRecorder,
        time_ns: u64,
        keyframe_every: u64,
    ) -> Result<(u32, ArenaDelta), TrackedArenaError> {
        if keyframe_every == 0 {
            return Err(ArenaError::NoKeyframe.into());
        }
        let image = if self.epoch.is_multiple_of(keyframe_every) {
            self.keyframe()?
        } else {
            self.checkpoint()?
        };
        match recorder.capture_snapshot(time_ns, &image.encode()) {
            Ok(id) => Ok((id, image)),
            Err(error) => Err(TrackedArenaError::NotRecorded {
                image: Box::new(image),
                error,
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tracked_arena_geometry_matches_rust() {
        let cases = [
            (0, 4096, 4096),
            (4096, 0, 4096),
            (4096, 3000, 4096),
            (4096, 2048, 4096),
            (4096, MAX_SHARD_LEN * 2, 4096),
            (4096, 4096, 4096),
            (4097, 4096, 4096),
            (usize::MAX, 4096, 4096),
        ];
        for (len, shard_len, page) in cases {
            assert_eq!(
                TrackedArena::shard_count_for(len, shard_len, page),
                TrackedArena::shard_count_for_rust(len, shard_len, page),
                "len={len}, shard_len={shard_len}, page={page}"
            );
        }
    }

    #[test]
    fn tracked_arena_delta_check_matches_rust() {
        let base_delta = ArenaDelta {
            epoch: 2,
            keyframe: false,
            len: 8192,
            shard_len: 4096,
            shards: vec![(0, vec![0u8; 4096]), (1, vec![1u8; 4096])],
        };
        let bad_shape = ArenaDelta {
            len: 4096,
            ..base_delta.clone()
        };
        let bad_epoch = ArenaDelta {
            epoch: 5,
            ..base_delta.clone()
        };
        let zero_kf = ArenaDelta {
            keyframe: true,
            epoch: 0,
            ..base_delta.clone()
        };
        let bad_shard_idx = ArenaDelta {
            shards: vec![(2, vec![0u8; 4096])],
            ..base_delta.clone()
        };
        let bad_shard_len = ArenaDelta {
            shards: vec![(0, vec![0u8; 1024])],
            ..base_delta.clone()
        };
        let good_kf = ArenaDelta {
            keyframe: true,
            epoch: 3,
            ..base_delta.clone()
        };
        for delta in [
            &base_delta,
            &bad_shape,
            &bad_epoch,
            &zero_kf,
            &bad_shard_idx,
            &bad_shard_len,
            &good_kf,
        ] {
            for require_keyframe in [false, true] {
                assert_eq!(
                    TrackedArena::check_delta(8192, 4096, 2, 1, delta, require_keyframe),
                    TrackedArena::check_delta_rust(8192, 4096, 2, 1, delta, require_keyframe),
                    "require_keyframe={require_keyframe}, delta={delta:?}"
                );
            }
        }
    }
}
