//! Per-thread size-class shards with batched remote-free queues (§15.3, Tier 1).
//!
//! A [`ShardedSlab`] is a process-shareable heap made of a fixed number of
//! shards. A thread claims one shard as a [`Shard`] handle, which owns that
//! shard's slabs and size-class free lists outright: same-shard allocation and
//! free pop or push a preallocated free stack and touch no lock, atomic or
//! global allocator once the class has a provisioned slab with a free slot.
//!
//! A [`ShardBlock`] is `Send`. When a thread that holds a different shard frees
//! it, the free is appended to a per-target outgoing batch owned by the freeing
//! shard. Full batches are published by release CAS and the origin acquires
//! the entire list on its slow path or an explicit drain. Empty nodes travel
//! back to their sender on a second stack. Only claiming and parking a shard
//! require the bookkeeping mutex.
//!
//! Blocks are linear owners: their only exits are [`Shard::free`],
//! [`ShardedSlab::free_unbound`] and the [`crate::Alloc`] trait. Dropping one
//! is detected, never silently released: the slot stays allocated, the drop is
//! counted process-wide ([`dropped_shard_blocks`]) and [`ShardedSlab::close`]
//! keeps reporting it as live.
//!
//! A claimed shard can move to another thread but cannot be shared:
//!
//! ```compile_fail
//! fn shared<T: Sync>(_: &T) {}
//! let heap = vesper_alloc::ShardedSlab::new(Default::default()).unwrap();
//! let shard = heap.claim(0).unwrap();
//! shared(&shard);
//! ```
//!
//! Blocks are unique owners:
//!
//! ```compile_fail
//! let heap = vesper_alloc::ShardedSlab::new(Default::default()).unwrap();
//! let mut shard = heap.claim(0).unwrap();
//! let block = shard.allocate(8, 8).unwrap();
//! let copy = block.clone();
//! ```
use super::{SLAB_BYTES, SLAB_SIZE_CLASSES, SlabError, SlabOwnerError, class_for};
use std::alloc::{self, Layout};
use std::cell::Cell;
use std::fmt;
use std::marker::PhantomData;
use std::ops::{Deref, DerefMut};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicPtr, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};

/// Default number of remote frees batched per target shard before a flush.
pub const REMOTE_FREE_BATCH: usize = 64;
/// Largest shard count a heap accepts.
pub const MAX_SHARDS: usize = crate::port_binding::SHARDED_MAX_SHARDS as usize;

static NEXT_HEAP: AtomicU64 = AtomicU64::new(1);
static DROPPED_BLOCKS: AtomicU64 = AtomicU64::new(0);

/// Process-wide count of [`ShardBlock`]s dropped without an explicit free.
pub fn dropped_shard_blocks() -> u64 {
    DROPPED_BLOCKS.load(Ordering::Relaxed)
}

/// Limits of a sharded heap. Every limit is checked before memory is reserved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ShardedSlabConfig {
    /// Number of shards (1..=256); one per worker thread.
    pub shards: usize,
    /// Physical 64 KiB slabs each shard may provision (1..=4096).
    pub max_slabs_per_shard: usize,
    /// Remote frees batched per target before publication (1..=4096).
    pub remote_batch: usize,
}

impl Default for ShardedSlabConfig {
    fn default() -> Self {
        Self {
            shards: 4,
            max_slabs_per_shard: 16,
            remote_batch: REMOTE_FREE_BATCH,
        }
    }
}

use crate::port_binding::{
    SHARDED_CFG_BAD_SHARDS, SHARDED_CFG_BAD_SLABS_PER_SHARD, SHARDED_CFG_OK,
};

impl ShardedSlabConfig {
    pub fn validate(self) -> Result<(), SlabError> {
        match crate::port_binding::sharded_slab_config_validate(
            self.shards as u64,
            self.max_slabs_per_shard as u64,
            self.remote_batch as u64,
        ) {
            SHARDED_CFG_OK => Ok(()),
            SHARDED_CFG_BAD_SHARDS => Err(SlabError::InvalidConfig("shards must be 1..=256")),
            SHARDED_CFG_BAD_SLABS_PER_SHARD => Err(SlabError::InvalidConfig(
                "max_slabs_per_shard must be 1..=4096",
            )),
            _ => Err(SlabError::InvalidConfig("remote_batch must be 1..=4096")),
        }
    }

    #[cfg(test)]
    fn validate_reference(self) -> Result<(), SlabError> {
        if self.shards == 0 || self.shards > MAX_SHARDS {
            return Err(SlabError::InvalidConfig("shards must be 1..=256"));
        }
        if self.max_slabs_per_shard == 0 || self.max_slabs_per_shard > 4096 {
            return Err(SlabError::InvalidConfig(
                "max_slabs_per_shard must be 1..=4096",
            ));
        }
        if self.remote_batch == 0 || self.remote_batch > 4096 {
            return Err(SlabError::InvalidConfig("remote_batch must be 1..=4096"));
        }
        Ok(())
    }
}

/// Process-unique heap identity.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ShardedSlabId(u64);

impl ShardedSlabId {
    pub fn bits(self) -> u64 {
        self.0
    }
}

/// Counters of one heap. `live_blocks` excludes frees still queued remotely.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShardedSlabStats {
    pub slabs: usize,
    pub reserved_bytes: usize,
    pub live_blocks: usize,
    pub local_frees: u64,
    pub remote_frees: u64,
    pub remote_batches: u64,
    pub queued_remote_frees: usize,
}

#[derive(Clone, Copy, Debug, Default)]
struct RemoteFree {
    slab: u32,
    slot: u32,
    generation: u64,
}

struct Batch {
    next: *mut Batch,
    sender: Option<usize>,
    len: usize,
    entries: [RemoteFree; REMOTE_FREE_BATCH],
}

/// Keep the original allocation pointer through every reuse. A producer
/// can observe head A, pause while A is detached and republished, then
/// successfully link to A. No published allocation is freed until the last
/// heap handle is gone, and we never reconstruct a Box during recycling.
struct OwnedBatch(NonNull<Batch>);

impl OwnedBatch {
    fn try_empty() -> Option<Self> {
        // SAFETY: Batch has nonzero size. Initialize before exposing the node.
        let node = NonNull::new(unsafe { alloc::alloc(Layout::new::<Batch>()) }.cast::<Batch>())?;
        let empty = Batch {
            next: std::ptr::null_mut(),
            sender: None,
            len: 0,
            entries: [RemoteFree::default(); REMOTE_FREE_BATCH],
        };
        // SAFETY: node is uniquely owned and has the layout of Batch.
        unsafe { node.write(empty) };
        Some(Self(node))
    }
}

impl Deref for OwnedBatch {
    type Target = Batch;
    fn deref(&self) -> &Batch {
        // SAFETY: only a detached node has an owner.
        unsafe { self.0.as_ref() }
    }
}

impl DerefMut for OwnedBatch {
    fn deref_mut(&mut self) -> &mut Batch {
        // SAFETY: the owner is unique until publication.
        unsafe { self.0.as_mut() }
    }
}

impl Drop for OwnedBatch {
    fn drop(&mut self) {
        // SAFETY: allocated by try_empty, now exclusively owned.
        unsafe { drop(Box::from_raw(self.0.as_ptr())) };
    }
}

/// Producers never dereference the old head, even when retrying a CAS.
/// Taking *all* nodes by swap avoids a pop CAS based on a stale next link.
#[derive(Default)]
struct BatchStack(AtomicPtr<Batch>);

impl BatchStack {
    fn push(&self, batch: OwnedBatch) {
        let node = batch.0.as_ptr();
        std::mem::forget(batch);
        let mut head = self.0.load(Ordering::Relaxed);
        loop {
            // SAFETY: until publication this producer exclusively owns node.
            unsafe { (*node).next = head };
            match self
                .0
                .compare_exchange_weak(head, node, Ordering::Release, Ordering::Relaxed)
            {
                Ok(_) => return,
                Err(current) => head = current,
            }
        }
    }

    fn detach(&self) -> Batches {
        Batches(self.0.swap(std::ptr::null_mut(), Ordering::Acquire))
    }

    /// Unbound senders need one spare at a time. Restore the rest in a
    /// single publication unless another sender has replenished the pool.
    fn take_spare(&self) -> Option<OwnedBatch> {
        let mut list = self.detach();
        let node = list.next()?;
        if !list.0.is_null() {
            if self
                .0
                .compare_exchange(
                    std::ptr::null_mut(),
                    list.0,
                    Ordering::Release,
                    Ordering::Relaxed,
                )
                .is_ok()
            {
                list.0 = std::ptr::null_mut();
            } else {
                for spare in list {
                    self.push(spare);
                }
            }
        }
        Some(node)
    }
}

impl Drop for BatchStack {
    fn drop(&mut self) {
        drop(self.detach());
    }
}

/// A private list detached from a stack. Each node is owned exactly once.
#[derive(Default)]
struct Batches(*mut Batch);

// SAFETY: only the owner of the detached list can traverse or reuse it.
unsafe impl Send for Batches {}

impl Iterator for Batches {
    type Item = OwnedBatch;
    fn next(&mut self) -> Option<Self::Item> {
        // The acquire swap transferred every published node to this
        // list. Read the link before handing the node back for reuse.
        let node = OwnedBatch(NonNull::new(self.0)?);
        self.0 = node.next;
        Some(node)
    }
}

impl Drop for Batches {
    fn drop(&mut self) {
        self.by_ref().for_each(drop);
    }
}

struct SlabMem {
    ptr: NonNull<u8>,
    class: usize,
    /// Generation of the current owner of each slot; 0 means vacant.
    slots: Vec<u64>,
}

struct ClassList {
    /// Free `(slab, slot)` pairs. Capacity always covers every slot of every
    /// slab of this class, so pushes on free never allocate.
    free: Vec<(u32, u32)>,
}

struct LocalShard {
    slabs: Vec<SlabMem>,
    classes: Vec<ClassList>,
    live: usize,
    next_generation: u64,
    local_frees: u64,
    remote_frees: u64,
    remote_batches: u64,
}

// SAFETY: `LocalShard` uniquely owns its slab allocations; the raw pointers
// are not shared with any other `LocalShard`, and block owners only touch the
// disjoint slot bytes they own. Moving the bookkeeping between threads is
// sound because it is reachable from exactly one claimant at a time.
unsafe impl Send for LocalShard {}

fn slab_layout() -> Layout {
    // 64 KiB slabs aligned to 16 KiB, matching the local ShardSlab.
    Layout::from_size_align(SLAB_BYTES, SLAB_SIZE_CLASSES[47]).expect("constant layout")
}

impl LocalShard {
    fn new() -> Result<Self, SlabError> {
        let mut classes = Vec::new();
        classes
            .try_reserve_exact(SLAB_SIZE_CLASSES.len())
            .map_err(|_| SlabError::OutOfMemory)?;
        for _ in SLAB_SIZE_CLASSES {
            classes.push(ClassList { free: Vec::new() });
        }
        Ok(Self {
            slabs: Vec::new(),
            classes,
            live: 0,
            next_generation: 1,
            local_frees: 0,
            remote_frees: 0,
            remote_batches: 0,
        })
    }

    fn release(&mut self, slab: u32, slot: u32, generation: u64) -> Result<(), SlabError> {
        let mem = self.slabs.get_mut(slab as usize).ok_or(SlabError::Stale)?;
        let current = mem.slots.get_mut(slot as usize).ok_or(SlabError::Stale)?;
        use crate::port_binding::SLAB_SLOT_OK;
        if crate::port_binding::slab_validate_slot(0, 0, true, *current != 0, *current, generation)
            != SLAB_SLOT_OK
        {
            return Err(SlabError::Stale);
        }
        *current = 0;
        let list = &mut self.classes[mem.class];
        debug_assert!(list.free.len() < list.free.capacity());
        list.free.push((slab, slot));
        self.live -= 1;
        Ok(())
    }

    fn provision(&mut self, class: usize, max_slabs: usize) -> Result<(), SlabError> {
        if self.slabs.len() >= max_slabs {
            return Err(SlabError::CapacityExceeded { max_slabs });
        }
        let class_slabs = self.slabs.iter().filter(|s| s.class == class).count();
        let plan = crate::port_binding::sharded_provision_plan(class as u64, class_slabs as u64);
        if !plan.ok {
            return Err(SlabError::SizeOverflow);
        }
        let count = plan.count as usize;
        let mut slots = Vec::new();
        slots
            .try_reserve_exact(count)
            .map_err(|_| SlabError::OutOfMemory)?;
        slots.resize(count, 0);
        self.slabs
            .try_reserve(1)
            .map_err(|_| SlabError::OutOfMemory)?;
        // The free stack must hold every slot of every slab of this class,
        // including slots currently allocated, so frees never allocate.
        let total = plan.total_slots as usize;
        let free = &mut self.classes[class].free;
        free.try_reserve(total - free.len())
            .map_err(|_| SlabError::OutOfMemory)?;
        // SAFETY: the layout has a nonzero size.
        let ptr =
            NonNull::new(unsafe { alloc::alloc(slab_layout()) }).ok_or(SlabError::OutOfMemory)?;
        let index = u32::try_from(self.slabs.len()).map_err(|_| SlabError::SizeOverflow)?;
        self.slabs.push(SlabMem { ptr, class, slots });
        // Push in reverse so slot 0 is handed out first.
        let list = &mut self.classes[class].free;
        for slot in (0..count as u32).rev() {
            list.push((index, slot));
        }
        Ok(())
    }

    /// Returns every slab to the global allocator. Only called when no block
    /// of this shard is live (no owner can reach the memory).
    fn deallocate_all(&mut self) {
        for slab in self.slabs.drain(..) {
            // SAFETY: allocated in `provision` with `slab_layout()`, freed once.
            unsafe { alloc::dealloc(slab.ptr.as_ptr(), slab_layout()) };
        }
    }
}

struct ShardShared {
    claimed: AtomicBool,
    /// Parked bookkeeping while no thread claims this shard.
    parked: Mutex<Option<LocalShard>>,
    remote: BatchStack,
    returned: BatchStack,
    queued: AtomicUsize,
}

struct Shared {
    id: ShardedSlabId,
    config: ShardedSlabConfig,
    shards: Box<[ShardShared]>,
    unbound: BatchStack,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    // A panic while the parking lock is held leaves only plain data behind.
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

impl Shared {
    fn push_remote(
        &self,
        shard: usize,
        sender: usize,
        spares: &mut Batches,
        frees: &mut Vec<RemoteFree>,
    ) {
        let target = &self.shards[shard];
        for chunk in frees.chunks(REMOTE_FREE_BATCH) {
            if spares.0.is_null() {
                *spares = self.shards[sender].returned.detach();
            }
            let mut batch = spares
                .next()
                .or_else(OwnedBatch::try_empty)
                .unwrap_or_else(|| alloc::handle_alloc_error(Layout::new::<Batch>()));
            batch.sender = Some(sender);
            batch.len = chunk.len();
            batch.entries[..chunk.len()].copy_from_slice(chunk);
            // Account before publishing, since a racing drain can consume
            // this batch as soon as the CAS succeeds.
            target.queued.fetch_add(chunk.len(), Ordering::Relaxed);
            target.remote.push(batch);
        }
        frees.clear();
    }
}

impl Drop for Shared {
    fn drop(&mut self) {
        for shard in self.shards.iter_mut() {
            let Some(mut local) = shard
                .parked
                .get_mut()
                .unwrap_or_else(|p| p.into_inner())
                .take()
            else {
                continue;
            };
            for batch in shard.remote.detach() {
                for f in &batch.entries[..batch.len] {
                    let _ = local.release(f.slab, f.slot, f.generation);
                }
            }
            if local.live == 0 {
                local.deallocate_all();
            }
            // Otherwise live (or dropped) owners may still reach the slab
            // bytes: dropping `local` frees only its metadata and keeps the
            // slabs allocated rather than free memory in use.
        }
    }
}

/// A shareable sharded heap. Clones name the same heap.
#[derive(Clone)]
pub struct ShardedSlab {
    shared: Arc<Shared>,
}

impl fmt::Debug for ShardedSlab {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShardedSlab")
            .field("id", &self.shared.id)
            .field("config", &self.shared.config)
            .finish()
    }
}

/// `close` failure: the heap is returned so the caller can free and retry.
#[derive(Debug)]
pub struct ShardedCloseError {
    pub heap: ShardedSlab,
    pub error: SlabError,
}

impl fmt::Display for ShardedCloseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.error.fmt(f)
    }
}
impl std::error::Error for ShardedCloseError {}

impl ShardedSlab {
    pub fn new(config: ShardedSlabConfig) -> Result<Self, SlabError> {
        config.validate()?;
        let id = {
            let mut id = NEXT_HEAP.load(Ordering::Relaxed);
            loop {
                let next = id.checked_add(1).ok_or(SlabError::ExhaustedIdentities)?;
                match NEXT_HEAP.compare_exchange_weak(
                    id,
                    next,
                    Ordering::Relaxed,
                    Ordering::Relaxed,
                ) {
                    Ok(_) => break ShardedSlabId(id),
                    Err(current) => id = current,
                }
            }
        };
        let mut shards = Vec::new();
        shards
            .try_reserve_exact(config.shards)
            .map_err(|_| SlabError::OutOfMemory)?;
        for _ in 0..config.shards {
            shards.push(ShardShared {
                claimed: AtomicBool::new(false),
                parked: Mutex::new(Some(LocalShard::new()?)),
                remote: BatchStack::default(),
                returned: BatchStack::default(),
                queued: AtomicUsize::new(0),
            });
        }
        Ok(Self {
            shared: Arc::new(Shared {
                id,
                config,
                shards: shards.into_boxed_slice(),
                unbound: BatchStack::default(),
            }),
        })
    }

    pub fn id(&self) -> ShardedSlabId {
        self.shared.id
    }

    pub fn config(&self) -> ShardedSlabConfig {
        self.shared.config
    }

    /// Claims shard `index` for the calling thread. A shard has at most one
    /// claimant; dropping the [`Shard`] flushes its outgoing batches and parks
    /// its bookkeeping for the next claimant.
    pub fn claim(&self, index: usize) -> Result<Shard, SlabError> {
        let shard = self
            .shared
            .shards
            .get(index)
            .ok_or(SlabError::InvalidConfig("shard index out of range"))?;
        if shard
            .claimed
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .is_err()
        {
            return Err(SlabError::Busy);
        }
        let local = lock(&shard.parked).take();
        let Some(local) = local else {
            shard.claimed.store(false, Ordering::Release);
            return Err(SlabError::Busy);
        };
        let mut outgoing = Vec::new();
        let reserved = outgoing
            .try_reserve_exact(self.shared.shards.len())
            .map_err(|_| SlabError::OutOfMemory)
            .and_then(|()| {
                for _ in 0..self.shared.shards.len() {
                    let mut batch = Vec::new();
                    batch
                        .try_reserve_exact(self.shared.config.remote_batch)
                        .map_err(|_| SlabError::OutOfMemory)?;
                    outgoing.push(batch);
                }
                Ok(())
            });
        if let Err(e) = reserved {
            *lock(&shard.parked) = Some(local);
            shard.claimed.store(false, Ordering::Release);
            return Err(e);
        }
        Ok(Shard {
            shared: self.shared.clone(),
            index,
            local: Some(local),
            outgoing,
            spares: Batches::default(),
            _not_sync: PhantomData,
        })
    }

    /// Frees a block from a thread that holds no shard: one publication to
    /// the origin's remote queue. A foreign block is returned unchanged.
    pub fn free_unbound(&self, block: ShardBlock) -> Result<(), SlabOwnerError<ShardBlock>> {
        if block.heap != self.shared.id {
            let error = SlabError::ForeignHeap {
                expected: self.shared.id.0,
                found: block.heap.0,
            };
            return Err(SlabOwnerError {
                owner: block,
                error,
            });
        }
        let Some(mut batch) = self
            .shared
            .unbound
            .take_spare()
            .or_else(OwnedBatch::try_empty)
        else {
            return Err(SlabOwnerError {
                owner: block,
                error: SlabError::OutOfMemory,
            });
        };
        let target = &self.shared.shards[block.shard as usize];
        batch.entries[0] = block.disarm();
        batch.len = 1;
        target.queued.fetch_add(1, Ordering::Relaxed);
        target.remote.push(batch);
        Ok(())
    }

    /// Statistics over parked shards. Claimed shards are reported by
    /// [`Shard::stats`]; their slabs are omitted here (returns `Busy` if any
    /// shard is claimed, since its counters are owned by another thread).
    pub fn stats(&self) -> Result<ShardedSlabStats, SlabError> {
        let mut stats = ShardedSlabStats::default();
        for shard in self.shared.shards.iter() {
            let parked = lock(&shard.parked);
            let local = parked.as_ref().ok_or(SlabError::Busy)?;
            let queued = shard.queued.load(Ordering::Acquire);
            accumulate(&mut stats, local, queued);
        }
        Ok(stats)
    }

    /// Drains every remote queue and reports success only when no block is
    /// live (dropped owners count as live). On failure the heap is returned.
    pub fn close(self) -> Result<ShardedSlabStats, ShardedCloseError> {
        let result = (|| {
            let mut live = 0;
            for shard in self.shared.shards.iter() {
                let mut parked = lock(&shard.parked);
                let local = parked.as_mut().ok_or(SlabError::Busy)?;
                drain_queue(&self.shared, shard, local);
                live += local.live;
            }
            if live != 0 {
                return Err(SlabError::LiveBlocks { count: live });
            }
            self.stats()
        })();
        match result {
            Ok(stats) => Ok(stats),
            Err(error) => Err(ShardedCloseError { heap: self, error }),
        }
    }
}

fn accumulate(stats: &mut ShardedSlabStats, local: &LocalShard, queued: usize) {
    let acc = crate::port_binding::sharded_stats_accumulate(
        crate::port_binding::ShardedStats {
            slabs: stats.slabs as u64,
            reserved_bytes: stats.reserved_bytes as u64,
            live_blocks: stats.live_blocks as u64,
            local_frees: stats.local_frees,
            remote_frees: stats.remote_frees,
            remote_batches: stats.remote_batches,
            queued_remote_frees: stats.queued_remote_frees as u64,
        },
        local.slabs.len() as u64,
        local.live as u64,
        local.local_frees,
        local.remote_frees,
        local.remote_batches,
        queued as u64,
    );
    stats.slabs = acc.slabs as usize;
    stats.reserved_bytes = acc.reserved_bytes as usize;
    stats.live_blocks = acc.live_blocks as usize;
    stats.local_frees = acc.local_frees;
    stats.remote_frees = acc.remote_frees;
    stats.remote_batches = acc.remote_batches;
    stats.queued_remote_frees = acc.queued_remote_frees as usize;
}

fn drain_queue(shared: &Shared, shard: &ShardShared, local: &mut LocalShard) -> usize {
    let mut n = 0;
    for batch in shard.remote.detach() {
        for f in &batch.entries[..batch.len] {
            let ok = local.release(f.slab, f.slot, f.generation).is_ok();
            debug_assert!(ok, "remote free of a non-live slot");
        }
        n += batch.len;
        if let Some(sender) = batch.sender {
            shared.shards[sender].returned.push(batch);
        } else {
            shared.unbound.push(batch);
        }
    }
    if n > 0 {
        shard.queued.fetch_sub(n, Ordering::Release);
        local.remote_frees += n as u64;
        local.remote_batches += 1;
    }
    n
}

/// A claimed shard: the thread-local allocation handle. `Send` (it can be
/// moved to the worker that will use it) but not `Sync`.
pub struct Shard {
    shared: Arc<Shared>,
    index: usize,
    local: Option<LocalShard>,
    outgoing: Vec<Vec<RemoteFree>>,
    spares: Batches,
    _not_sync: PhantomData<Cell<()>>,
}

impl fmt::Debug for Shard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shard")
            .field("heap", &self.shared.id)
            .field("index", &self.index)
            .finish_non_exhaustive()
    }
}

impl Shard {
    fn local(&mut self) -> &mut LocalShard {
        self.local.as_mut().expect("claimed shard bookkeeping")
    }

    pub fn heap(&self) -> ShardedSlabId {
        self.shared.id
    }

    pub fn index(&self) -> usize {
        self.index
    }

    /// Allocates `size` zeroed bytes aligned to `align` from this shard.
    pub fn allocate(&mut self, size: usize, align: usize) -> Result<ShardBlock, SlabError> {
        let class = class_for(size, align)?;
        let max_slabs = self.shared.config.max_slabs_per_shard;
        if self.local().classes[class].free.is_empty() {
            let shard = &self.shared.shards[self.index];
            let local = self.local.as_mut().expect("claimed shard bookkeeping");
            drain_queue(&self.shared, shard, local);
            if local.classes[class].free.is_empty() {
                local.provision(class, max_slabs)?;
            }
        }
        let heap = self.shared.id;
        let shard = self.index as u16;
        let local = self.local();
        let generation = local.next_generation;
        let next = crate::port_binding::arena_successor(generation)
            .ok_or(SlabError::ExhaustedGenerations)?;
        let (slab, slot) = local.classes[class].free.pop().ok_or(SlabError::Stale)?;
        let mem = &mut local.slabs[slab as usize];
        mem.slots[slot as usize] = generation;
        let stride = SLAB_SIZE_CLASSES[class];
        debug_assert!(size <= stride);
        let loc = crate::port_binding::slab_slot_offset(slot as u64, stride as u64, stride as u64);
        debug_assert!(loc.ok);
        let offset = loc.offset as usize;
        // SAFETY: slots partition the slab; `offset + size <= offset + stride <= SLAB_BYTES`.
        let ptr = unsafe { NonNull::new_unchecked(mem.ptr.as_ptr().add(offset)) };
        // SAFETY: the slot is exclusively owned by the new block.
        unsafe { ptr.as_ptr().write_bytes(0, size) };
        local.next_generation = next;
        local.live += 1;
        Ok(ShardBlock {
            heap,
            shard,
            slab,
            slot,
            generation,
            ptr,
            len: size,
            capacity: stride,
            armed: true,
        })
    }

    /// Frees a block. A block of this shard is pushed on the local free stack;
    /// a block of another shard joins that shard's outgoing batch, which is
    /// appended to its remote queue once it holds `remote_batch` frees.
    pub fn free(&mut self, block: ShardBlock) -> Result<(), SlabOwnerError<ShardBlock>> {
        // Mirrors `vesper/src/slab.ves` (`export-abi/2` does not emit `pub const`).
        const SHARDED_FREE_FOREIGN_HEAP: u32 = 1;
        const SHARDED_FREE_LOCAL: u32 = 2;
        const SHARDED_FREE_REMOTE_FLUSH: u32 = 4;
        let target = block.shard as usize;
        let batch = self.shared.config.remote_batch;
        let route = crate::port_binding::sharded_free_route(
            self.shared.id.0,
            block.heap.0,
            self.index as u64,
            target as u64,
            if target < self.outgoing.len() {
                self.outgoing[target].len().saturating_add(1) as u64
            } else {
                0
            },
            batch as u64,
        );
        if route == SHARDED_FREE_FOREIGN_HEAP {
            let error = SlabError::ForeignHeap {
                expected: self.shared.id.0,
                found: block.heap.0,
            };
            return Err(SlabOwnerError {
                owner: block,
                error,
            });
        }
        if route == SHARDED_FREE_LOCAL {
            let local = self.local();
            if let Err(error) = local.release(block.slab, block.slot, block.generation) {
                return Err(SlabOwnerError {
                    owner: block,
                    error,
                });
            }
            local.local_frees += 1;
            block.disarm();
            return Ok(());
        }
        let out = &mut self.outgoing[target];
        out.push(block.disarm());
        if route == SHARDED_FREE_REMOTE_FLUSH {
            self.shared
                .push_remote(target, self.index, &mut self.spares, out);
        }
        Ok(())
    }

    /// Appends every partially filled outgoing batch to its target queue.
    pub fn flush_remote(&mut self) {
        for (target, out) in self.outgoing.iter_mut().enumerate() {
            self.shared
                .push_remote(target, self.index, &mut self.spares, out);
        }
    }

    /// Applies the frees other shards queued for this one; returns how many.
    pub fn drain_remote(&mut self) -> usize {
        let shard = &self.shared.shards[self.index];
        let local = self.local.as_mut().expect("claimed shard bookkeeping");
        drain_queue(&self.shared, shard, local)
    }

    /// Frees sitting in this shard's outgoing batches, not yet sent.
    pub fn pending_outgoing(&self) -> usize {
        self.outgoing.iter().map(Vec::len).sum()
    }

    pub fn stats(&self) -> ShardedSlabStats {
        let mut stats = ShardedSlabStats::default();
        let queued = self.shared.shards[self.index]
            .queued
            .load(Ordering::Acquire);
        accumulate(
            &mut stats,
            self.local.as_ref().expect("claimed shard bookkeeping"),
            queued,
        );
        stats
    }
}

impl Drop for Shard {
    fn drop(&mut self) {
        self.flush_remote();
        let shard = &self.shared.shards[self.index];
        for spare in &mut self.spares {
            shard.returned.push(spare);
        }
        *lock(&shard.parked) = self.local.take();
        shard.claimed.store(false, Ordering::Release);
    }
}

/// A unique, initialized byte allocation of a sharded heap (`RawBlock`).
/// `Send + Sync` like `Box<[u8]>`; neither `Clone` nor `Copy`.
#[must_use = "a ShardBlock must be freed; dropping it leaks its slot"]
pub struct ShardBlock {
    heap: ShardedSlabId,
    shard: u16,
    slab: u32,
    slot: u32,
    generation: u64,
    ptr: NonNull<u8>,
    len: usize,
    capacity: usize,
    armed: bool,
}

// SAFETY: a block uniquely owns its slot bytes, which stay allocated until the
// block is consumed by a free (or forever, if the heap is dropped while it is
// live). Shared references only expose `&[u8]`.
unsafe impl Send for ShardBlock {}
// SAFETY: see above; `&ShardBlock` grants read-only access to plain bytes.
unsafe impl Sync for ShardBlock {}

impl ShardBlock {
    fn disarm(mut self) -> RemoteFree {
        self.armed = false;
        RemoteFree {
            slab: self.slab,
            slot: self.slot,
            generation: self.generation,
        }
    }

    pub fn heap(&self) -> ShardedSlabId {
        self.heap
    }

    /// The shard this block must return to.
    pub fn shard(&self) -> usize {
        self.shard as usize
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Size-class stride backing this block.
    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Inspect the address; dereferencing a retained raw pointer is unsafe.
    pub fn as_ptr(&self) -> *const u8 {
        self.ptr.as_ptr()
    }
}

impl Deref for ShardBlock {
    type Target = [u8];
    fn deref(&self) -> &[u8] {
        // SAFETY: `len` initialized bytes owned by this block.
        unsafe { std::slice::from_raw_parts(self.ptr.as_ptr(), self.len) }
    }
}

impl DerefMut for ShardBlock {
    fn deref_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, with unique access through `&mut self`.
        unsafe { std::slice::from_raw_parts_mut(self.ptr.as_ptr(), self.len) }
    }
}

impl Drop for ShardBlock {
    fn drop(&mut self) {
        if self.armed {
            // Detected leak: the slot stays allocated and is reported by close.
            DROPPED_BLOCKS.fetch_add(1, Ordering::Relaxed);
        }
    }
}

impl fmt::Debug for ShardBlock {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ShardBlock")
            .field("heap", &self.heap)
            .field("shard", &self.shard)
            .field("generation", &self.generation)
            .field("len", &self.len)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vesper_sharded_config_matches_reference() {
        for shards in [0usize, 1, 4, 256, 257] {
            for max_slabs_per_shard in [0usize, 1, 16, 4096, 4097] {
                for remote_batch in [0usize, 1, 64, 4096, 4097] {
                    let cfg = ShardedSlabConfig {
                        shards,
                        max_slabs_per_shard,
                        remote_batch,
                    };
                    assert_eq!(cfg.validate(), cfg.validate_reference(), "{cfg:?}");
                }
            }
        }
    }

    #[test]
    fn vesper_sharded_provision_plan_matches_reference() {
        for (class, &class_bytes) in SLAB_SIZE_CLASSES.iter().enumerate() {
            for class_slabs in [0usize, 1, 2, 16, 4096] {
                let got =
                    crate::port_binding::sharded_provision_plan(class as u64, class_slabs as u64);
                let count = SLAB_BYTES / class_bytes;
                let expected = (class_slabs + 1).checked_mul(count).map(|t| (count, t));
                assert_eq!(
                    got.ok
                        .then_some((got.count as usize, got.total_slots as usize)),
                    expected,
                    "class={class} class_slabs={class_slabs}"
                );
            }
        }
        assert!(!crate::port_binding::sharded_provision_plan(48, 0).ok);
        assert!(!crate::port_binding::sharded_provision_plan(0, u64::MAX).ok);
    }
}
