//! Bounded, chunked bump regions with checked handles.
//!
//! Physical layout: a region owns a list of chunks obtained from its
//! [`ChunkBacking`]. Chunks never move, so pointers into a chunk stay valid
//! until the allocation is rewound, reset, or the region is dropped. Chunks
//! `0..=current` are in use; later chunks are spares retained after a rewind.
//!
//! Logical layout: every tracked allocation has a slot in an allocation-ordered
//! table. A handle names `(region id, slot index, serial)`. Serials are never
//! reused by a region, so a handle to rewound or reset memory is rejected even
//! after its slot index and its bytes are reused by a newer allocation.
//!
//! In the port-backed build (`cfg(vesper_port)`) the bookkeeping, every
//! decision above, is the Vesper port in `vesper/src/lib.ves`, reached
//! through `port.rs`. Only the compiler seed includes the Rust implementation.
use crate::backing::{ChunkBacking, SystemBacking};
use crate::error::{ConfigError, HandleError, RegionError};
#[cfg(test)]
use std::alloc::Layout;
use std::fmt;
use std::marker::PhantomData;
use std::ptr;
use std::sync::atomic::AtomicU64;

mod arena;
mod flat;
#[cfg(vesper_port)]
mod port;
mod string;
mod tiled;
mod vec;

pub use arena::{
    ArenaError, ArenaId, ArenaInsertError, ArenaKey, HARD_MAX_ARENA_ENTRY_BYTES, RegionSlotArena,
};
pub use flat::{
    FLAT_GROUP_WIDTH, FlatConfig, FlatError, FlatInsertError, FlatIter, HARD_MAX_FLAT_GROUP_BYTES,
    HARD_MAX_FLAT_GROUPS, RegionFlatTable,
};
pub use string::{RegionStr, RegionString};
pub use tiled::{HARD_MAX_TILE_BYTES, RegionTiled2, TiledError};
pub use vec::{RegionSlice, RegionVec};

/// Minimum alignment of every chunk base.
pub const CHUNK_ALIGN: usize = 16;

static NEXT_REGION_ID: AtomicU64 = AtomicU64::new(1);

/// Process-unique identity of a region. Identities are never reused.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RegionId(u64);

impl RegionId {
    pub fn bits(self) -> u64 {
        self.0
    }
}

/// Bounds for one region. Every limit is enforced; exceeding one is an error,
/// never an unbounded fallback to more memory.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionConfig {
    /// Capacity of the first chunk. Later chunks double up to `max_chunk_bytes`.
    pub initial_chunk_bytes: usize,
    /// Growth cap for ordinary chunks. A single larger request receives a
    /// dedicated chunk if the reservation permits it.
    pub max_chunk_bytes: usize,
    /// Upper bound on the sum of all chunk capacities held by the region.
    pub max_reserved_bytes: usize,
    /// Largest accepted allocation alignment (a power of two).
    pub max_align: usize,
    /// Upper bound on tracked allocations (live, moved, or released slots that
    /// have not yet been reclaimed by a tail release, rewind, or reset).
    pub max_allocations: usize,
    /// Upper bound on outstanding watermarks.
    pub max_checkpoints: usize,
    /// Chunk capacity retained across `reset` for reuse; the rest is returned
    /// to the backing.
    pub retained_bytes: usize,
}

impl Default for RegionConfig {
    fn default() -> Self {
        Self {
            initial_chunk_bytes: 4096,
            max_chunk_bytes: 1 << 20,
            max_reserved_bytes: 64 << 20,
            max_align: 4096,
            max_allocations: 1 << 20,
            max_checkpoints: 256,
            retained_bytes: 4096,
        }
    }
}

impl RegionConfig {
    /// Default growth policy with a total reservation bound.
    pub fn bounded(max_reserved_bytes: usize) -> Self {
        let initial = max_reserved_bytes.clamp(1, 4096);
        Self {
            initial_chunk_bytes: initial,
            max_reserved_bytes,
            retained_bytes: initial,
            ..Self::default()
        }
    }

    pub fn validate(&self) -> Result<(), ConfigError> {
        port::validate_config(self)
    }

    #[cfg(test)]
    fn validate_reference(&self) -> Result<(), ConfigError> {
        if self.initial_chunk_bytes == 0 {
            return Err(ConfigError::ZeroInitialChunk);
        }
        if self.initial_chunk_bytes > self.max_chunk_bytes {
            return Err(ConfigError::InitialExceedsMaxChunk);
        }
        if self.initial_chunk_bytes > self.max_reserved_bytes {
            return Err(ConfigError::InitialExceedsReservation);
        }
        if !self.max_align.is_power_of_two() {
            return Err(ConfigError::MaxAlignNotPowerOfTwo);
        }
        if Layout::from_size_align(self.max_chunk_bytes, CHUNK_ALIGN.max(self.max_align)).is_err() {
            return Err(ConfigError::ChunkLayout);
        }
        if self.max_allocations > u32::MAX as usize {
            return Err(ConfigError::AllocationLimitTooLarge);
        }
        Ok(())
    }
}

#[cfg(test)]
mod config_tests {
    use super::RegionConfig;

    #[test]
    fn vesper_config_check_matches_reference() {
        let base = RegionConfig::default();
        let cases = [
            base,
            RegionConfig {
                initial_chunk_bytes: 0,
                ..base
            },
            RegionConfig {
                initial_chunk_bytes: 1,
                ..base
            },
            RegionConfig {
                initial_chunk_bytes: base.max_chunk_bytes + 1,
                ..base
            },
            RegionConfig {
                initial_chunk_bytes: base.max_reserved_bytes + 1,
                ..base
            },
            RegionConfig {
                max_align: 0,
                ..base
            },
            RegionConfig {
                max_align: 3,
                ..base
            },
            RegionConfig {
                max_align: 16,
                ..base
            },
            RegionConfig {
                max_align: 1usize << 62,
                ..base
            },
            RegionConfig {
                max_align: 1usize << 63,
                ..base
            },
            RegionConfig {
                max_chunk_bytes: usize::MAX,
                ..base
            },
            RegionConfig {
                max_allocations: u32::MAX as usize,
                ..base
            },
            RegionConfig {
                max_allocations: u32::MAX as usize + 1,
                ..base
            },
        ];
        for cfg in cases {
            assert_eq!(cfg.validate(), cfg.validate_reference(), "cfg={cfg:?}");
        }
    }
}

/// Point-in-time accounting for a region.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RegionStats {
    pub reserved_bytes: usize,
    pub used_bytes: usize,
    pub chunks: usize,
    pub tracked_allocations: usize,
    pub live_linear: usize,
    pub checkpoints: usize,
    /// Incremented by every successful rewind and reset.
    pub epoch: u64,
}

/// Checked handle to a zero-initialized byte allocation (`RegionSlice[r, u8]`).
/// Bytes are a copy payload, so the handle is `Copy`; when the allocation is
/// released, relocated, rewound, or reset, every copy becomes stale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct RegionBytes {
    region: RegionId,
    slot: u32,
    serial: u64,
}

impl RegionBytes {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

/// Owning handle to a `T` stored in region memory (`RegionBox[r, T]`).
/// It is deliberately neither `Clone` nor `Copy`: the payload may be affine or
/// linear. Dropping a `RegionBox` does not drop the payload; the payload is
/// finalized by `take`, rewind, reset, or region drop.
pub struct RegionBox<T> {
    region: RegionId,
    slot: u32,
    serial: u64,
    /// Invariant in `T`: `get_mut` writes through a shared handle reference,
    /// so a covariant handle could store a shorter-lived value under a longer
    /// type (for example a local borrow as `&'static str`).
    _payload: PhantomData<fn(T) -> T>,
}

impl<T> RegionBox<T> {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

impl<T> fmt::Debug for RegionBox<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegionBox")
            .field("region", &self.region)
            .field("slot", &self.slot)
            .field("serial", &self.serial)
            .finish()
    }
}

/// Copyable checked weak reference to a [`RegionBox`] payload
/// (`RegionRef[r, T]`). It does not own the payload: the box (or the region)
/// still decides when it is taken or finalized. Copies can be stored inside
/// other region payloads to build shared and cyclic graphs; every access goes
/// through the region (`&Region` to read, `&mut Region` to write), and a taken,
/// rewound, reset or released payload makes every copy stale.
pub struct RegionRef<T> {
    region: RegionId,
    slot: u32,
    serial: u64,
    _payload: PhantomData<fn(T) -> T>,
}

impl<T> RegionRef<T> {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

impl<T> Clone for RegionRef<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for RegionRef<T> {}
impl<T> PartialEq for RegionRef<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.region, self.slot, self.serial) == (other.region, other.slot, other.serial)
    }
}
impl<T> Eq for RegionRef<T> {}
impl<T> std::hash::Hash for RegionRef<T> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.region, self.slot, self.serial).hash(state);
    }
}
impl<T> fmt::Debug for RegionRef<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegionRef")
            .field("region", &self.region)
            .field("slot", &self.slot)
            .field("serial", &self.serial)
            .finish()
    }
}

/// Failure of [`Region::ref_get_disjoint_mut`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RefPairError {
    Handle(HandleError),
    /// Both references name the same payload.
    Aliased,
}

impl fmt::Display for RefPairError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for RefPairError {}

/// Linear checkpoint token (`Watermark`). It must be passed by value to
/// [`Region::rewind`] or [`Region::commit`]. Rewinding to an older watermark
/// invalidates every newer one.
#[derive(Debug, PartialEq, Eq)]
#[must_use = "a watermark must be rewound or committed"]
pub struct Watermark {
    region: RegionId,
    serial: u64,
}

impl Watermark {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

/// A bounded region (port-backed build). The Vesper `Book` holds the chunk
/// table, the allocation table and the watermarks; this struct holds the
/// backing that supplies the chunk memory and the queue of destructor and
/// chunk-release work the book hands back (see `port.rs`).
#[cfg(vesper_port)]
pub struct Region<B: ChunkBacking = SystemBacking> {
    id: RegionId,
    config: RegionConfig,
    backing: B,
    book: crate::port_binding::Book,
    /// Work taken from the book and not yet done, oldest first. A panicking
    /// destructor leaves the rest here; `Drop` finishes it.
    pending: std::collections::VecDeque<crate::port_binding::Action>,
    /// Confined to the creating shard, like the Rust build (which holds raw
    /// chunk pointers).
    _local: PhantomData<*mut u8>,
}

impl Region<SystemBacking> {
    pub fn new(config: RegionConfig) -> Result<Self, ConfigError> {
        Self::with_backing(config, SystemBacking)
    }

    /// Runs `body` with a fresh region and closes it on return (`Region::scoped`).
    /// The region is also reclaimed if `body` unwinds. Returns
    /// `LinearObligationsLive` if linear payloads were abandoned; they are still
    /// finalized so that their resources are not leaked.
    pub fn scoped<R>(
        config: RegionConfig,
        body: impl FnOnce(&mut Region) -> R,
    ) -> Result<R, RegionError> {
        Self::scoped_in(config, SystemBacking, body)
    }
}

pub(crate) unsafe fn drop_value<T>(ptr: *mut u8) {
    // SAFETY: the region registers this finalizer only for a live, initialized,
    // suitably aligned `T` at `ptr`, and clears it when the value is moved out.
    unsafe { ptr::drop_in_place(ptr.cast::<T>()) }
}
