//! Bounded, local byte slabs. Allocation owners retain their originating pool.
//!
//! A block is unique and initialized; a copyable key is diagnostic metadata,
//! never permission to dereference or free memory. Pool and block are `!Send`
//! and `!Sync` through `Rc`, so remote frees are rejected by Rust's type system.
//! This slice uses non-atomic reference counts, not source-level linear proofs.
use crate::{ChunkBacking, SystemBacking};
use std::alloc::Layout;
use std::cell::RefCell;
use std::fmt;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};

mod sharded;
pub use sharded::{
    MAX_SHARDS, REMOTE_FREE_BATCH, Shard, ShardBlock, ShardedCloseError, ShardedSlab,
    ShardedSlabConfig, ShardedSlabId, ShardedSlabStats, dropped_shard_blocks,
};

/// Default slab reservation; there is no hugepage, DMA or MPK registration.
pub const SLAB_BYTES: usize = 64 * 1024;
/// Forty-eight explicit classes, in bytes. Requests also obey their alignment.
pub const SLAB_SIZE_CLASSES: [usize; 48] = [
    8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 144, 160, 176, 192, 208,
    224, 240, 256, 320, 384, 448, 512, 640, 768, 896, 1024, 1280, 1536, 1792, 2048, 2560, 3072,
    3584, 4096, 5120, 6144, 7168, 8192, 10240, 12288, 14336, 16384,
];

/// Explicit reservation/live-owner limits. Metadata is bounded as well:
/// at most 4096 slabs, 8192 slots per slab, and `max_live_blocks` deferred frees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlabConfig {
    pub max_slabs: usize,
    pub max_live_blocks: usize,
}
impl Default for SlabConfig {
    fn default() -> Self {
        Self {
            max_slabs: 16,
            max_live_blocks: 65536,
        }
    }
}
const SLAB_CFG_OK: u32 = 0;
const SLAB_CFG_TOO_MANY_SLABS: u32 = 1;
const SLAB_CFG_SIZE_OVERFLOW: u32 = 2;

const SLAB_CLASS_OK: u32 = 0;
const SLAB_CLASS_INVALID_ALIGN: u32 = 1;
const SLAB_CLASS_SIZE_OVERFLOW: u32 = 2;

impl SlabConfig {
    pub fn validate(self) -> Result<(), SlabError> {
        match crate::port_binding::slab_config_validate(
            self.max_slabs as u64,
            self.max_live_blocks as u64,
            size_of::<SlabKey>() as u64,
            align_of::<SlabKey>() as u64,
            isize::MAX as u64,
        ) {
            SLAB_CFG_OK => Ok(()),
            SLAB_CFG_TOO_MANY_SLABS => Err(SlabError::InvalidConfig("max_slabs exceeds 4096")),
            SLAB_CFG_SIZE_OVERFLOW => Err(SlabError::SizeOverflow),
            _ => Err(SlabError::InvalidConfig(
                "max_live_blocks exceeds possible slab slots",
            )),
        }
    }

    #[cfg(test)]
    fn validate_reference(self) -> Result<(), SlabError> {
        if self.max_slabs > 4096 {
            return Err(SlabError::InvalidConfig("max_slabs exceeds 4096"));
        }
        let slots = self
            .max_slabs
            .checked_mul(SLAB_BYTES / SLAB_SIZE_CLASSES[0])
            .ok_or(SlabError::SizeOverflow)?;
        if self.max_live_blocks > slots {
            return Err(SlabError::InvalidConfig(
                "max_live_blocks exceeds possible slab slots",
            ));
        }
        Layout::array::<SlabKey>(self.max_live_blocks).map_err(|_| SlabError::SizeOverflow)?;
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlabId(u64);

/// Snapshot identity. Reusing an address/slot never revalidates an old key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SlabKey {
    pool: SlabId,
    slab: u32,
    slot: u32,
    generation: u64,
}
impl SlabKey {
    pub fn pool(self) -> SlabId {
        self.pool
    }
    pub fn generation(self) -> u64 {
        self.generation
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlabError {
    InvalidConfig(&'static str),
    InvalidAlignment {
        align: usize,
    },
    UnsupportedLayout {
        size: usize,
        align: usize,
    },
    SizeOverflow,
    CapacityExceeded {
        max_slabs: usize,
    },
    LiveLimit {
        limit: usize,
    },
    OutOfMemory,
    ExhaustedIdentities,
    ExhaustedGenerations,
    Foreign {
        expected: SlabId,
        found: SlabId,
    },
    /// A [`ShardBlock`] presented to a different [`ShardedSlab`] (heap ids).
    ForeignHeap {
        expected: u64,
        found: u64,
    },
    Stale,
    Busy,
    LiveBlocks {
        count: usize,
    },
}
impl fmt::Display for SlabError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for SlabError {}

/// A rejected consuming operation always returns the unchanged block owner.
pub struct SlabOwnerError<T> {
    pub owner: T,
    pub error: SlabError,
}
impl<T> fmt::Debug for SlabOwnerError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlabOwnerError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}
impl<T> fmt::Display for SlabOwnerError<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}
impl<T> std::error::Error for SlabOwnerError<T> {}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SlabStats {
    pub slabs: usize,
    pub reserved_bytes: usize,
    pub live_blocks: usize,
    pub requested_bytes: usize,
    pub occupied_bytes: usize,
    pub successful_allocations: u64,
}

struct Slot {
    next: Option<u32>,
    generation: u64,
    live: bool,
    requested: usize,
}
struct Slab {
    ptr: NonNull<u8>,
    layout: Layout,
    class: usize,
    slots: Vec<Slot>,
    free: Option<u32>,
}
struct Class {
    bytes: usize,
    available: Vec<usize>,
    slabs: usize,
}
struct State<B: ChunkBacking> {
    backing: B,
    slabs: Vec<Slab>,
    classes: Vec<Class>,
    stats: SlabStats,
    next_generation: u64,
}
struct Inner<B: ChunkBacking> {
    id: SlabId,
    config: SlabConfig,
    state: RefCell<State<B>>,
    // Custom unsafe ChunkBacking implementations may invoke local callbacks.
    // Dropping a block during provisioning must not reborrow `state` or panic.
    // This queue is reserved to the live-owner limit when the pool is created.
    deferred: RefCell<Vec<SlabKey>>,
}
impl<B: ChunkBacking> Drop for Inner<B> {
    fn drop(&mut self) {
        let state = self.state.get_mut();
        for slab in state.slabs.drain(..) {
            // SAFETY: every slab was allocated by this backing with this exact
            // layout. Last Rc means no byte owner or borrowed byte slice lives.
            unsafe { state.backing.deallocate(slab.ptr, slab.layout) };
        }
    }
}

static NEXT_POOL: AtomicU64 = AtomicU64::new(1);
fn allocate_id(counter: &AtomicU64) -> Result<SlabId, SlabError> {
    let mut id = counter.load(Ordering::Relaxed);
    loop {
        let next = id.checked_add(1).ok_or(SlabError::ExhaustedIdentities)?;
        match counter.compare_exchange_weak(id, next, Ordering::Relaxed, Ordering::Relaxed) {
            Ok(_) => return Ok(SlabId(id)),
            Err(current) => id = current,
        }
    }
}
fn fresh_id() -> Result<SlabId, SlabError> {
    allocate_id(&NEXT_POOL)
}
pub(crate) fn class_for(size: usize, align: usize) -> Result<usize, SlabError> {
    let lookup = crate::port_binding::slab_class_for(size as u64, align as u64, isize::MAX as u64);
    match lookup.status {
        SLAB_CLASS_OK => Ok(lookup.class_index as usize),
        SLAB_CLASS_INVALID_ALIGN => Err(SlabError::InvalidAlignment { align }),
        SLAB_CLASS_SIZE_OVERFLOW => Err(SlabError::SizeOverflow),
        _ => Err(SlabError::UnsupportedLayout { size, align }),
    }
}

#[cfg(test)]
fn class_for_reference(size: usize, align: usize) -> Result<usize, SlabError> {
    if !align.is_power_of_two() {
        return Err(SlabError::InvalidAlignment { align });
    }
    Layout::from_size_align(size, align).map_err(|_| SlabError::SizeOverflow)?;
    SLAB_SIZE_CLASSES
        .iter()
        .position(|class| *class >= size.max(1) && *class % align == 0)
        .ok_or(SlabError::UnsupportedLayout { size, align })
}
const SLAB_SLOT_FOREIGN: u32 = 1;
const SLAB_SLOT_STALE: u32 = 2;

fn validate<B: ChunkBacking>(id: SlabId, state: &State<B>, key: SlabKey) -> Result<(), SlabError> {
    let slot = state
        .slabs
        .get(key.slab as usize)
        .and_then(|slab| slab.slots.get(key.slot as usize));
    let (slot_exists, slot_live, slot_generation) = match slot {
        Some(s) => (true, s.live, s.generation),
        None => (false, false, 0),
    };
    match crate::port_binding::slab_validate_slot(
        id.0,
        key.pool.0,
        slot_exists,
        slot_live,
        slot_generation,
        key.generation,
    ) {
        SLAB_SLOT_FOREIGN => Err(SlabError::Foreign {
            expected: id,
            found: key.pool,
        }),
        SLAB_SLOT_STALE => Err(SlabError::Stale),
        _ => Ok(()),
    }
}

#[cfg(test)]
fn validate_reference<B: ChunkBacking>(
    id: SlabId,
    state: &State<B>,
    key: SlabKey,
) -> Result<(), SlabError> {
    if id != key.pool {
        return Err(SlabError::Foreign {
            expected: id,
            found: key.pool,
        });
    }
    let slot = state
        .slabs
        .get(key.slab as usize)
        .and_then(|slab| slab.slots.get(key.slot as usize))
        .ok_or(SlabError::Stale)?;
    if !slot.live || slot.generation != key.generation || key.generation == 0 {
        return Err(SlabError::Stale);
    }
    Ok(())
}

fn release<B: ChunkBacking>(
    id: SlabId,
    state: &mut State<B>,
    key: SlabKey,
) -> Result<(), SlabError> {
    validate(id, state, key)?;
    let slab_index = key.slab as usize;
    let slab = &mut state.slabs[slab_index];
    let was_full = slab.free.is_none();
    let slot = &mut slab.slots[key.slot as usize];
    slot.live = false;
    slot.next = slab.free;
    slab.free = Some(key.slot);
    let stats = crate::port_binding::slab_release_stats(
        state.stats.live_blocks as u64,
        state.stats.requested_bytes as u64,
        state.stats.occupied_bytes as u64,
        slot.requested as u64,
        state.classes[slab.class].bytes as u64,
    );
    state.stats.live_blocks = stats.live_blocks as usize;
    state.stats.requested_bytes = stats.requested_bytes as usize;
    state.stats.occupied_bytes = stats.occupied_bytes as usize;
    if was_full {
        // Provisioning reserves for *all* this class's slabs; local free never
        // grows this vector and never invokes the backing/global allocator.
        state.classes[slab.class].available.push(slab_index);
    }
    Ok(())
}
impl<B: ChunkBacking> Inner<B> {
    fn drain_deferred(&self, state: &mut State<B>) {
        for key in self.deferred.borrow_mut().drain(..) {
            // Only the unique block Drop enqueues keys. Explicit free disarms
            // Drop first; each enqueued key therefore names one live slot.
            let result = release(self.id, state, key);
            debug_assert!(result.is_ok());
        }
    }
    fn drop_block(&self, key: SlabKey) {
        if let Ok(mut state) = self.state.try_borrow_mut() {
            self.drain_deferred(&mut state);
            let result = release(self.id, &mut state, key);
            debug_assert!(result.is_ok());
        } else {
            let mut deferred = self.deferred.borrow_mut();
            debug_assert!(deferred.len() < deferred.capacity());
            deferred.push(key);
        }
    }
}

/// A core-local bounded pool. Every block owns a non-atomic share of its
/// backing memory, so dropping this handle cannot invalidate a block.
///
/// ```compile_fail
/// use vesper_alloc::{ShardSlab, SlabConfig};
/// let pool = ShardSlab::new(SlabConfig::default()).unwrap();
/// std::thread::spawn(move || drop(pool)); // pool is !Send
/// ```
pub struct ShardSlab<B: ChunkBacking = SystemBacking> {
    inner: Rc<Inner<B>>,
}
impl<B: ChunkBacking> fmt::Debug for ShardSlab<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShardSlab")
            .field("id", &self.inner.id)
            .field("config", &self.inner.config)
            .finish_non_exhaustive()
    }
}
impl ShardSlab<SystemBacking> {
    pub fn new(config: SlabConfig) -> Result<Self, SlabError> {
        Self::with_backing(config, SystemBacking)
    }
}
impl<B: ChunkBacking> ShardSlab<B> {
    pub fn with_backing(config: SlabConfig, backing: B) -> Result<Self, SlabError> {
        config.validate()?;
        let mut deferred = Vec::new();
        deferred
            .try_reserve_exact(config.max_live_blocks)
            .map_err(|_| SlabError::OutOfMemory)?;
        let mut classes = Vec::new();
        classes
            .try_reserve_exact(SLAB_SIZE_CLASSES.len())
            .map_err(|_| SlabError::OutOfMemory)?;
        for bytes in SLAB_SIZE_CLASSES {
            classes.push(Class {
                bytes,
                available: vec![],
                slabs: 0,
            });
        }
        Ok(Self {
            inner: Rc::new(Inner {
                id: fresh_id()?,
                config,
                deferred: RefCell::new(deferred),
                state: RefCell::new(State {
                    backing,
                    slabs: vec![],
                    classes,
                    stats: SlabStats::default(),
                    next_generation: 1,
                }),
            }),
        })
    }
    pub fn id(&self) -> SlabId {
        self.inner.id
    }
    pub fn config(&self) -> SlabConfig {
        self.inner.config
    }
    pub fn stats(&self) -> Result<SlabStats, SlabError> {
        let mut state = self
            .inner
            .state
            .try_borrow_mut()
            .map_err(|_| SlabError::Busy)?;
        self.inner.drain_deferred(&mut state);
        Ok(state.stats)
    }
    /// Validate diagnostic origin/generation only. Keys never yield references.
    pub fn validate(&self, key: SlabKey) -> Result<(), SlabError> {
        let mut state = self
            .inner
            .state
            .try_borrow_mut()
            .map_err(|_| SlabError::Busy)?;
        self.inner.drain_deferred(&mut state);
        validate(self.id(), &state, key)
    }
    /// Allocate initialized bytes. Zero-sized requests own one smallest slot.
    /// No request falls back to a non-slab allocation.
    pub fn allocate(&self, size: usize, align: usize) -> Result<SlabBlock<B>, SlabError> {
        let class = class_for(size, align)?;
        let mut state = self
            .inner
            .state
            .try_borrow_mut()
            .map_err(|_| SlabError::Busy)?;
        self.inner.drain_deferred(&mut state);
        if state.stats.live_blocks >= self.inner.config.max_live_blocks {
            return Err(SlabError::LiveLimit {
                limit: self.inner.config.max_live_blocks,
            });
        }
        let next = crate::port_binding::arena_successor(state.next_generation)
            .ok_or(SlabError::ExhaustedGenerations)?;
        if state.classes[class].available.is_empty() {
            if state.slabs.len() >= self.inner.config.max_slabs {
                return Err(SlabError::CapacityExceeded {
                    max_slabs: self.inner.config.max_slabs,
                });
            }
            let plan = crate::port_binding::sharded_provision_plan(
                class as u64,
                state.classes[class].slabs as u64,
            );
            if !plan.ok {
                return Err(SlabError::SizeOverflow);
            }
            let count = plan.count as usize;
            let mut slots = Vec::new();
            slots
                .try_reserve_exact(count)
                .map_err(|_| SlabError::OutOfMemory)?;
            for i in 0..count {
                slots.push(Slot {
                    next: (i + 1 < count).then_some((i + 1) as u32),
                    generation: 0,
                    live: false,
                    requested: 0,
                });
            }
            state
                .slabs
                .try_reserve(1)
                .map_err(|_| SlabError::OutOfMemory)?;
            let class_info = &mut state.classes[class];
            let needed = crate::port_binding::slab_available_reserve(
                class_info.slabs as u64,
                class_info.available.len() as u64,
            )
            .ok_or(SlabError::SizeOverflow)? as usize;
            class_info
                .available
                .try_reserve(needed)
                .map_err(|_| SlabError::OutOfMemory)?;
            let layout = Layout::from_size_align(SLAB_BYTES, SLAB_SIZE_CLASSES[47])
                .map_err(|_| SlabError::SizeOverflow)?;
            let ptr = state
                .backing
                .allocate(layout)
                .ok_or(SlabError::OutOfMemory)?;
            // All fallible metadata reservations precede backing allocation.
            let index = state.slabs.len();
            state.slabs.push(Slab {
                ptr,
                layout,
                class,
                slots,
                free: Some(0),
            });
            state.classes[class].available.push(index);
            state.classes[class].slabs += 1;
            state.stats.slabs += 1;
            state.stats.reserved_bytes += SLAB_BYTES;
        }
        self.inner.drain_deferred(&mut state);
        let slab_index = *state.classes[class]
            .available
            .last()
            .ok_or(SlabError::Stale)?;
        let generation = state.next_generation;
        let slab = &mut state.slabs[slab_index];
        let slot_index = slab.free.ok_or(SlabError::Stale)?;
        let stride = SLAB_SIZE_CLASSES[class];
        debug_assert!(size <= stride);
        let slot_loc =
            crate::port_binding::slab_slot_offset(slot_index as u64, stride as u64, stride as u64);
        if !slot_loc.ok {
            return Err(SlabError::SizeOverflow);
        }
        let offset = slot_loc.offset as usize;
        let slot = &mut slab.slots[slot_index as usize];
        slab.free = slot.next;
        slot.live = true;
        slot.generation = generation;
        slot.requested = size;
        // SAFETY: class slots partition this slab. Requested size <= stride,
        // and the stride is a multiple of the requested power-of-two alignment.
        let ptr = unsafe { NonNull::new_unchecked(slab.ptr.as_ptr().add(offset)) };
        if slab.free.is_none() {
            state.classes[class].available.pop();
        }
        state.next_generation = next;
        let stats = crate::port_binding::slab_alloc_stats(
            state.stats.successful_allocations,
            state.stats.live_blocks as u64,
            state.stats.requested_bytes as u64,
            state.stats.occupied_bytes as u64,
            size as u64,
            stride as u64,
        );
        state.stats.successful_allocations = stats.successful_allocations;
        state.stats.live_blocks = stats.live_blocks as usize;
        state.stats.requested_bytes = stats.requested_bytes as usize;
        state.stats.occupied_bytes = stats.occupied_bytes as usize;
        // SAFETY: uniquely allocated nonoverlapping live slot, valid size.
        unsafe { ptr.as_ptr().write_bytes(0, size) };
        Ok(SlabBlock {
            inner: self.inner.clone(),
            key: Some(SlabKey {
                pool: self.id(),
                slab: slab_index as u32,
                slot: slot_index,
                generation,
            }),
            ptr,
            len: size,
            align,
            capacity: stride,
        })
    }
    pub fn allocate_copy(&self, bytes: &[u8], align: usize) -> Result<SlabBlock<B>, SlabError> {
        let mut block = self.allocate(bytes.len(), align)?;
        block.copy_from_slice(bytes);
        Ok(block)
    }
    /// Explicit local free. Foreign/stale/busy failures return the whole owner.
    pub fn free(&self, mut block: SlabBlock<B>) -> Result<(), SlabOwnerError<SlabBlock<B>>> {
        let result = (|| {
            let mut state = self
                .inner
                .state
                .try_borrow_mut()
                .map_err(|_| SlabError::Busy)?;
            self.inner.drain_deferred(&mut state);
            release(self.id(), &mut state, block.key())
        })();
        match result {
            Ok(()) => {
                block.key = None;
                Ok(())
            }
            Err(error) => Err(SlabOwnerError {
                owner: block,
                error,
            }),
        }
    }
    /// Failure-atomic resize; shrinking keeps the existing slot. Newly visible
    /// bytes are zeroed. A larger replacement gets a fresh generation/key.
    pub fn resize(
        &self,
        mut block: SlabBlock<B>,
        size: usize,
        align: usize,
    ) -> Result<SlabBlock<B>, SlabOwnerError<SlabBlock<B>>> {
        let checked = class_for(size, align).and_then(|_| self.validate(block.key()));
        if let Err(error) = checked {
            return Err(SlabOwnerError {
                owner: block,
                error,
            });
        }
        if crate::port_binding::slab_resize_in_place_ok(
            size as u64,
            block.capacity as u64,
            block.ptr.as_ptr().addr() as u64,
            align as u64,
        ) {
            let result = (|| {
                let mut state = self
                    .inner
                    .state
                    .try_borrow_mut()
                    .map_err(|_| SlabError::Busy)?;
                let key = block.key();
                validate(self.id(), &state, key)?;
                let old = state.slabs[key.slab as usize].slots[key.slot as usize].requested;
                state.stats.requested_bytes = crate::port_binding::slab_resize_requested_bytes(
                    state.stats.requested_bytes as u64,
                    old as u64,
                    size as u64,
                )
                .ok_or(SlabError::SizeOverflow)?
                    as usize;
                state.slabs[key.slab as usize].slots[key.slot as usize].requested = size;
                Ok(())
            })();
            if let Err(error) = result {
                return Err(SlabOwnerError {
                    owner: block,
                    error,
                });
            }
            if size > block.len {
                // SAFETY: exclusive owner, extension remains inside its slot.
                unsafe {
                    block
                        .ptr
                        .as_ptr()
                        .add(block.len)
                        .write_bytes(0, size - block.len)
                };
            }
            block.len = size;
            block.align = align;
            return Ok(block);
        }
        let mut replacement = match self.allocate(size, align) {
            Ok(replacement) => replacement,
            Err(error) => {
                return Err(SlabOwnerError {
                    owner: block,
                    error,
                });
            }
        };
        let copy = block.len.min(size);
        replacement[..copy].copy_from_slice(&block[..copy]);
        drop(block);
        Ok(replacement)
    }
    /// Local copy-transfer to this pool. Allocation failure returns the
    /// unchanged source owner; success frees the old slot only after copying.
    /// This does not make either pool or block Send or migrate a worker.
    pub fn transfer_from<C: ChunkBacking>(
        &self,
        block: SlabBlock<C>,
    ) -> Result<SlabBlock<B>, SlabOwnerError<SlabBlock<C>>> {
        let replacement = match self.allocate_copy(&block, block.align) {
            Ok(replacement) => replacement,
            Err(error) => {
                return Err(SlabOwnerError {
                    owner: block,
                    error,
                });
            }
        };
        drop(block);
        Ok(replacement)
    }
    /// Fail without destroying the pool when live owners remain. Dropping
    /// the returned pool is nevertheless memory-safe: blocks retain its slabs.
    pub fn close(self) -> Result<SlabStats, SlabCloseError<B>> {
        match self.stats() {
            Ok(stats) if stats.live_blocks == 0 => Ok(stats),
            Ok(stats) => Err(SlabCloseError {
                pool: self,
                error: SlabError::LiveBlocks {
                    count: stats.live_blocks,
                },
            }),
            Err(error) => Err(SlabCloseError { pool: self, error }),
        }
    }
}

pub struct SlabCloseError<B: ChunkBacking> {
    pub pool: ShardSlab<B>,
    pub error: SlabError,
}
impl<B: ChunkBacking> fmt::Debug for SlabCloseError<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlabCloseError")
            .field("error", &self.error)
            .finish_non_exhaustive()
    }
}
impl<B: ChunkBacking> fmt::Display for SlabCloseError<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}
impl<B: ChunkBacking> std::error::Error for SlabCloseError<B> {}

/// Unique initialized byte allocation. No typed values, raw ownership
/// conversion, public constructors, Clone or Copy are provided.
///
/// ```compile_fail
/// use vesper_alloc::{ShardSlab, SlabConfig};
/// let pool = ShardSlab::new(SlabConfig::default()).unwrap();
/// let block = pool.allocate(8, 8).unwrap();
/// std::thread::spawn(move || drop(block)); // remote free is unsupported
/// ```
pub struct SlabBlock<B: ChunkBacking = SystemBacking> {
    inner: Rc<Inner<B>>,
    key: Option<SlabKey>,
    ptr: NonNull<u8>,
    len: usize,
    align: usize,
    capacity: usize,
}
impl<B: ChunkBacking> SlabBlock<B> {
    pub fn key(&self) -> SlabKey {
        self.key.expect("live block has a key")
    }
    pub fn alignment(&self) -> usize {
        self.align
    }
    pub fn capacity(&self) -> usize {
        self.capacity
    }
    /// Inspect the address; dereferencing a retained raw pointer remains unsafe.
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }
}
impl<B: ChunkBacking> Deref for SlabBlock<B> {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: unique owner keeps backing alive. The requested byte range
        // was zeroed/copied; safe shared borrowing precludes mutating this block.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}
impl<B: ChunkBacking> DerefMut for SlabBlock<B> {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: one non-Clone owner per slot and exclusive Rust borrow.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}
impl<B: ChunkBacking> Drop for SlabBlock<B> {
    fn drop(&mut self) {
        if let Some(key) = self.key.take() {
            self.inner.drop_block(key);
        }
    }
}
impl<B: ChunkBacking> fmt::Debug for SlabBlock<B> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SlabBlock")
            .field("key", &self.key)
            .field("len", &self.len)
            .field("align", &self.align)
            .field("capacity", &self.capacity)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identities_and_generations_exhaust_without_wrapping_or_changing_owners() {
        let ids = AtomicU64::new(u64::MAX - 1);
        assert_eq!(allocate_id(&ids).unwrap(), SlabId(u64::MAX - 1));
        assert_eq!(allocate_id(&ids), Err(SlabError::ExhaustedIdentities));
        assert_eq!(ids.load(Ordering::Relaxed), u64::MAX);
        let pool = ShardSlab::new(SlabConfig {
            max_slabs: 1,
            max_live_blocks: 4,
        })
        .unwrap();
        let owner = pool.allocate_copy(b"live", 8).unwrap();
        let before = pool.stats().unwrap();
        pool.inner.state.borrow_mut().next_generation = u64::MAX;
        assert_eq!(
            pool.allocate(8, 8).unwrap_err(),
            SlabError::ExhaustedGenerations
        );
        assert_eq!(pool.stats().unwrap(), before);
        assert_eq!(&*owner, b"live");
        pool.free(owner).unwrap();
    }

    #[test]
    fn vesper_slab_layout_matches_reference() {
        for (idx, &bytes) in SLAB_SIZE_CLASSES.iter().enumerate() {
            assert_eq!(
                crate::port_binding::slab_class_bytes(idx as u64),
                bytes as u64,
                "class {idx}"
            );
        }
        assert_eq!(
            crate::port_binding::slab_class_bytes(SLAB_SIZE_CLASSES.len() as u64),
            0
        );
        assert_eq!(crate::port_binding::slab_class_bytes(u64::MAX), 0);

        let sizes = [
            0usize,
            1,
            7,
            8,
            9,
            16,
            63,
            64,
            128,
            129,
            256,
            1024,
            4096,
            8192,
            16384,
            16385,
            isize::MAX as usize - 7,
            isize::MAX as usize,
            usize::MAX,
        ];
        let aligns = [0usize, 1, 2, 3, 4, 6, 8, 16, 64, 4096, 16384, 32768];
        for size in sizes {
            for align in aligns {
                assert_eq!(
                    class_for(size, align),
                    class_for_reference(size, align),
                    "class_for({size}, {align})"
                );
            }
        }

        let configs = [
            (0usize, 0usize),
            (1, 0),
            (1, 4),
            (1, 8192),
            (1, 8193),
            (16, 65536),
            (4096, 4096 * 8192),
            (4096, 4096 * 8192 + 1),
            (4097, 0),
            (usize::MAX, 0),
        ];
        for (max_slabs, max_live_blocks) in configs {
            let cfg = SlabConfig {
                max_slabs,
                max_live_blocks,
            };
            assert_eq!(
                cfg.validate(),
                cfg.validate_reference(),
                "validate({max_slabs}, {max_live_blocks})"
            );
        }

        // slab_validate_slot
        for expected_pool in [0u64, 1, 2] {
            for key_pool in [0u64, 1] {
                for slot_exists in [false, true] {
                    for slot_live in [false, true] {
                        for (slot_gen, key_gen) in [(0, 0), (1, 1), (1, 2), (u64::MAX, u64::MAX)] {
                            let got = crate::port_binding::slab_validate_slot(
                                expected_pool,
                                key_pool,
                                slot_exists,
                                slot_live,
                                slot_gen,
                                key_gen,
                            );
                            let expected = if expected_pool != key_pool {
                                SLAB_SLOT_FOREIGN
                            } else if !slot_exists
                                || !slot_live
                                || slot_gen != key_gen
                                || key_gen == 0
                            {
                                SLAB_SLOT_STALE
                            } else {
                                0
                            };
                            assert_eq!(got, expected);
                        }
                    }
                }
            }
        }
        // Keep validate_reference exercised via a live ShardSlab pool.
        let pool = ShardSlab::new(SlabConfig::default()).unwrap();
        let block = pool.allocate(16, 8).unwrap();
        {
            let state = pool.inner.state.borrow();
            assert_eq!(
                validate(pool.id(), &state, block.key()),
                validate_reference(pool.id(), &state, block.key())
            );
        }
        drop(block);

        // slab_slot_offset
        for slot_index in [0usize, 1, 7, 4096, usize::MAX] {
            for stride in [8usize, 64, 16384, usize::MAX] {
                for size in [0usize, 1, 8, stride.min(16384), usize::MAX] {
                    let got = crate::port_binding::slab_slot_offset(
                        slot_index as u64,
                        stride as u64,
                        size as u64,
                    );
                    let expected = slot_index
                        .checked_mul(stride)
                        .and_then(|off| off.checked_add(size).map(|end| (off, end)))
                        .filter(|&(_, end)| end <= SLAB_BYTES);
                    let got_opt = got.ok.then_some((got.offset as usize, got.end as usize));
                    assert_eq!(got_opt, expected, "si={slot_index} st={stride} sz={size}");
                }
            }
        }

        // slab_alloc_stats & slab_release_stats (wrapping semantics documented in slab.ves)
        for &(succ, live, req, occ, sz, stride) in &[
            (0u64, 0, 0, 0, 0, 8),
            (5, 2, 32, 64, 24, 32),
            (u64::MAX, u64::MAX, u64::MAX, u64::MAX, 1, 8),
            (u64::MAX, 0, u64::MAX - 10, 100, 20, 64),
        ] {
            let a = crate::port_binding::slab_alloc_stats(succ, live, req, occ, sz, stride);
            assert_eq!(
                (
                    a.successful_allocations,
                    a.live_blocks,
                    a.requested_bytes,
                    a.occupied_bytes
                ),
                (
                    succ.wrapping_add(1),
                    live.wrapping_add(1),
                    req.wrapping_add(sz),
                    occ.wrapping_add(stride),
                ),
                "alloc succ={succ} live={live} req={req} occ={occ} sz={sz} stride={stride}"
            );
        }
        for &(live, req, occ, old_req, class_bytes) in &[
            (0u64, 0, 0, 0, 0),
            (3, 56, 96, 24, 32),
            (0, 0, 0, 1, 8),
            (u64::MAX, u64::MAX, u64::MAX, 24, 32),
        ] {
            let r = crate::port_binding::slab_release_stats(live, req, occ, old_req, class_bytes);
            assert_eq!(
                (r.live_blocks, r.requested_bytes, r.occupied_bytes),
                (
                    live.wrapping_sub(1),
                    req.wrapping_sub(old_req),
                    occ.wrapping_sub(class_bytes),
                ),
                "release live={live} req={req} occ={occ} old={old_req} cls={class_bytes}"
            );
        }

        // slab_available_reserve
        for slabs in [0u64, 1, 4, u64::MAX - 1, u64::MAX] {
            for avail in [0u64, 1, 2, 10, u64::MAX] {
                let expected = slabs.checked_add(1).map(|t| t.saturating_sub(avail));
                assert_eq!(
                    crate::port_binding::slab_available_reserve(slabs, avail),
                    expected,
                    "slabs={slabs} avail={avail}"
                );
            }
        }

        // slab_resize_requested_bytes
        for req in [0u64, 16, 100, u64::MAX - 10, u64::MAX] {
            for old in [0u64, 16, 50, u64::MAX] {
                for new_sz in [0u64, 8, 20, u64::MAX] {
                    let expected = req.checked_sub(old).and_then(|b| b.checked_add(new_sz));
                    assert_eq!(
                        crate::port_binding::slab_resize_requested_bytes(req, old, new_sz),
                        expected,
                        "req={req} old={old} new={new_sz}"
                    );
                }
            }
        }

        // sharded_free_route
        const SHARDED_FREE_FOREIGN_HEAP: u32 = 1;
        const SHARDED_FREE_LOCAL: u32 = 2;
        const SHARDED_FREE_REMOTE_PUSH: u32 = 3;
        const SHARDED_FREE_REMOTE_FLUSH: u32 = 4;
        assert_eq!(
            crate::port_binding::sharded_free_route(1, 2, 0, 0, 0, 4),
            SHARDED_FREE_FOREIGN_HEAP
        );
        assert_eq!(
            crate::port_binding::sharded_free_route(1, 1, 3, 3, 0, 4),
            SHARDED_FREE_LOCAL
        );
        assert_eq!(
            crate::port_binding::sharded_free_route(1, 1, 3, 2, 3, 4),
            SHARDED_FREE_REMOTE_PUSH
        );
        assert_eq!(
            crate::port_binding::sharded_free_route(1, 1, 3, 2, 4, 4),
            SHARDED_FREE_REMOTE_FLUSH
        );

        // sharded_stats_accumulate
        let acc = crate::port_binding::sharded_stats_accumulate(
            crate::port_binding::ShardedStats {
                slabs: 1,
                reserved_bytes: SLAB_BYTES as u64,
                live_blocks: 2,
                local_frees: 3,
                remote_frees: 4,
                remote_batches: 5,
                queued_remote_frees: 6,
            },
            2,
            7,
            8,
            9,
            10,
            11,
        );
        assert_eq!(
            (
                acc.slabs,
                acc.reserved_bytes,
                acc.live_blocks,
                acc.local_frees,
                acc.remote_frees,
                acc.remote_batches,
                acc.queued_remote_frees,
            ),
            (3, 3 * SLAB_BYTES as u64, 9, 11, 13, 15, 17)
        );

        // slab_resize_in_place_ok
        for size in [0usize, 16, 32, 33] {
            for cap in [16usize, 32] {
                for addr in [0usize, 8, 16, 24] {
                    for align in [1usize, 8, 16, 32] {
                        assert_eq!(
                            crate::port_binding::slab_resize_in_place_ok(
                                size as u64,
                                cap as u64,
                                addr as u64,
                                align as u64,
                            ),
                            size <= cap && addr.is_multiple_of(align),
                            "sz={size} cap={cap} addr={addr} al={align}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_slab_layout() {
        const EPOCHS: usize = 9;
        const PASSES: usize = 50_000;
        const SIZES: [usize; 8] = [0, 8, 24, 64, 192, 512, 4096, 16384];
        const ALIGNS: [usize; 4] = [1, 8, 16, 64];
        let cfg = SlabConfig::default();
        let run_rust = || {
            let start = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..PASSES {
                for &s in &SIZES {
                    for &a in &ALIGNS {
                        if let Ok(c) = class_for_reference(s, a) {
                            acc = acc.wrapping_add(c);
                        }
                    }
                }
                if cfg.validate_reference().is_ok() {
                    acc = acc.wrapping_add(1);
                }
            }
            std::hint::black_box(acc);
            start.elapsed().as_nanos() as f64
        };
        let run_vesper = || {
            let start = std::time::Instant::now();
            let mut acc = 0usize;
            for _ in 0..PASSES {
                for &s in &SIZES {
                    for &a in &ALIGNS {
                        if let Ok(c) = class_for(s, a) {
                            acc = acc.wrapping_add(c);
                        }
                    }
                }
                if cfg.validate().is_ok() {
                    acc = acc.wrapping_add(1);
                }
            }
            std::hint::black_box(acc);
            start.elapsed().as_nanos() as f64
        };
        let _ = run_rust();
        let _ = run_vesper();
        let mut ratios = Vec::with_capacity(EPOCHS);
        for _ in 0..EPOCHS {
            let a1 = run_rust();
            let b1 = run_vesper();
            let b2 = run_vesper();
            let a2 = run_rust();
            ratios.push((b1 + b2) / (a1 + a2));
        }
        ratios.sort_by(|x, y| x.total_cmp(y));
        let median = ratios[EPOCHS / 2];
        println!("slab_layout ABBA median={median:.3}x ratios={ratios:?}");
    }
}
