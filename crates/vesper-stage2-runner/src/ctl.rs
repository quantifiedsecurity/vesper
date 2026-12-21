//! The `ThreadCtl` page: the first 4 KiB of the world memory, shared by the
//! host and every thread of the guest.
//!
//! Every word sits on its own cache line so that the futex words the workers
//! park on do not share a line with the work-stealing cursor.

/// Pages of 64 KiB: the WebAssembly page size.
pub const WASM_PAGE_BYTES: usize = 65_536;
/// A 32-bit memory's page limit: 4 GiB of address space, which costs no
/// resident memory until a page is touched.
pub const MAX_32BIT_PAGES: u32 = 65_536;
/// The pages Stage 2's slab pool is cut into: 2 MiB slabs.
pub const SLAB_PAGES: u32 = 32;

/// Where the packed sources start in the world memory: right after the
/// control page.
pub const SOURCE_ARENA_START: usize = 4096;

/// u32: 0 = uninitialised, 1 = initialising, 2 = ready. Thread 0
/// compare-exchanges it, so a start function that every thread's fresh
/// instance would run does its work once.
pub const CTL_INIT_STATE: usize = 0;
/// u32: the futex word that wakes parked workers when a job is posted.
pub const CTL_EPOCH: usize = 64;
/// u32: the futex word that wakes thread 0 at the barrier.
pub const CTL_ACTIVE_WORKERS: usize = 128;
/// u32: 1 once any thread trapped. Guest code polls it between work items.
pub const CTL_TRAP_FLAG: usize = 192;
/// u32: 1 once thread 0 returned: parked workers must return too.
pub const CTL_SHUTDOWN: usize = 200;
/// u64: the work-stealing cursor of a `parallel_for`.
pub const CTL_NEXT_IDX: usize = 256;
/// u32: the funcref table index of a `parallel_for` body.
pub const CTL_JOB_FN_ELEM: usize = 320;
/// u32: the `in data` pointer shared by a job's iterations.
pub const CTL_JOB_DATA_PTR: usize = 324;
/// u64: a job's iteration count.
pub const CTL_JOB_TOTAL_N: usize = 328;
/// Words the wasm backend's own worker pool uses (#6877): the job callable,
/// the job data pointer, whether the pool started, and the stop request.
/// The host does not touch them.
pub const CTL_POOL_JOB_CALLABLE: usize = 384;
pub const CTL_POOL_JOB_DATA: usize = 392;
pub const CTL_POOL_STARTED: usize = 400;
pub const CTL_POOL_STOP: usize = 408;
/// The worker pool's optional output sequence and bounds of the arenas
/// reserved by the caller. These are private to the Wasm backend.
pub const CTL_MAP_SLOTS: usize = 416;
pub const CTL_MAP_BASE: usize = 424;
pub const CTL_MAP_BYTES: usize = 432;
pub const CTL_MAP_WIDTH: usize = 440;
/// Optional sequence of jobs consumed in slot order.
pub const CTL_MAP_ITEMS: usize = 448;
/// u32: where the packed source table starts in the world memory.
pub const CTL_SOURCE_DIR_OFF: usize = 336;
/// u32: how many source files are packed.
pub const CTL_SOURCE_DIR_COUNT: usize = 340;
/// u32: the first free byte after the packed sources.
pub const CTL_WORLD_HEAP_BASE: usize = 344;

/// `CTL_INIT_STATE` values.
pub const INIT_UNINIT: u32 = 0;
pub const INIT_RUNNING: u32 = 1;
pub const INIT_READY: u32 = 2;

/// One packed-source directory entry: path offset, path length, source
/// offset, source length, each a u32.
pub const SOURCE_ENTRY_BYTES: usize = 16;
/// Offsets inside a [`SOURCE_ENTRY_BYTES`] entry.
pub const SOURCE_ENTRY_PATH_OFF: usize = 0;
pub const SOURCE_ENTRY_PATH_LEN: usize = 4;
pub const SOURCE_ENTRY_SRC_OFF: usize = 8;
pub const SOURCE_ENTRY_SRC_LEN: usize = 12;
/// The slack after the last source, and each source's alignment.
pub const SOURCE_TAIL_SLACK: usize = 64;
pub const SOURCE_ALIGN: usize = 8;
