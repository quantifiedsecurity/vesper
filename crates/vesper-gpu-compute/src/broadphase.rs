//! The Kinetic broadphase (design §36.3) as compute kernels: sort and sweep
//! on the device, giving exactly the pair set of an exhaustive pairwise
//! comparison of the boxes.
//!
//! The device sorts boxes by minimum x with a bitonic network over
//! `(key, index)` (a strict total order, so the sorted sequence is unique),
//! counts each box's overlaps with the boxes after it in that order, takes
//! an exclusive prefix sum of the counts, and writes every pair at its
//! offset. The output order is therefore a function of the input alone, and
//! every comparison is an integer comparison of order-preserving encodings
//! of the f32 bounds, so there is no floating-point arithmetic on the device
//! at all. [`GpuBroadphase::overlapping_pairs`] then returns the pairs sorted
//! ascending.
//!
//! The checks, the schedule and the submission are the Vesper library's
//! (`bp_check`, `bp_run` in `vesper/src/lib.ves`); this module owns the buffers
//! and kernels and keeps the crate's API.
use crate::error::GpuError;
use crate::runtime::binding::{self, BpBuffers, BpKernels};
use crate::runtime::{Buffer, Context, Kernel, NO_SUBMISSION, WORD_BYTES, kind, port_error};
use crate::shader::KernelSpec;

/// Largest number of boxes one broadphase accepts. With 65,536 boxes the
/// pair count stays below 2^31, so `u32` counts and offsets cannot overflow.
pub const MAX_PRIMITIVES: usize = 1 << 16;
/// Largest pair capacity (2^24 pairs, 128 MiB of output).
pub const MAX_PAIRS: usize = 1 << 24;

/// `f32` bounds per box: min xyz, then max xyz.
const BOX_WORDS: usize = 6;
/// Boxes in a pair; the pair output holds one `u32` index word per box.
const PAIR_BOXES: usize = 2;
/// What `bp_check` returns when every box is valid (otherwise 1 + the index
/// of the first invalid box).
const ALL_VALID: u64 = 0;
/// The immediate block of every broadphase kernel: four `u32`s (`Params` in
/// `shaders/broadphase.wgsl`).
const IMMEDIATE_BYTES: u32 = 16;

const KEYS: &str = concat!(
    include_str!("shaders/broadphase.wgsl"),
    include_str!("shaders/bp_keys.wgsl")
);
const SORT: &str = concat!(
    include_str!("shaders/broadphase.wgsl"),
    include_str!("shaders/bp_sort.wgsl")
);
const SWEEP: &str = concat!(
    include_str!("shaders/broadphase.wgsl"),
    include_str!("shaders/bp_sweep.wgsl")
);
const SCAN: &str = concat!(
    include_str!("shaders/broadphase.wgsl"),
    include_str!("shaders/bp_scan.wgsl")
);

/// Every WGSL source of this module with its entry point: the sources the
/// committed SPIR-V is compiled from (`tests/spirv.rs`).
pub const SOURCES: [(&str, &str); 4] = [
    (KEYS_KERNEL.entry, KEYS),
    (SORT_KERNEL.entry, SORT),
    (SWEEP_KERNEL.entry, SWEEP),
    (SCAN_KERNEL.entry, SCAN),
];

const KEYS_SPV: &[u8] = bundled_shader!("keys_main.spv");
const SORT_SPV: &[u8] = bundled_shader!("sort_main.spv");
const SWEEP_SPV: &[u8] = bundled_shader!("sweep_main.spv");
const SCAN_SPV: &[u8] = bundled_shader!("scan_main.spv");

const KEYS_KERNEL: KernelSpec = KernelSpec {
    entry: "keys_main",
    spirv: KEYS_SPV,
    bindings: 3,
    immediate_bytes: IMMEDIATE_BYTES,
};
const SORT_KERNEL: KernelSpec = KernelSpec {
    entry: "sort_main",
    spirv: SORT_SPV,
    bindings: 2,
    immediate_bytes: IMMEDIATE_BYTES,
};
const SWEEP_KERNEL: KernelSpec = KernelSpec {
    entry: "sweep_main",
    spirv: SWEEP_SPV,
    bindings: 6,
    immediate_bytes: IMMEDIATE_BYTES,
};
const SCAN_KERNEL: KernelSpec = KernelSpec {
    entry: "scan_main",
    spirv: SCAN_SPV,
    bindings: 2,
    immediate_bytes: IMMEDIATE_BYTES,
};

/// The committed SPIR-V of every kernel of this module with its entry point,
/// in the order of [`SOURCES`].
pub const SPIRV: [(&str, &[u8]); 4] = [
    (KEYS_KERNEL.entry, KEYS_KERNEL.spirv),
    (SORT_KERNEL.entry, SORT_KERNEL.spirv),
    (SWEEP_KERNEL.entry, SWEEP_KERNEL.spirv),
    (SCAN_KERNEL.entry, SCAN_KERNEL.spirv),
];

/// Axis-aligned bounding box (inclusive).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Aabb {
    pub min: [f32; 3],
    pub max: [f32; 3],
}

/// Typed input failures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InputError {
    /// Box `index` has a non-finite or inverted bound.
    InvalidBox { index: usize },
    /// More boxes than the capacity reserved at construction.
    CapacityExceeded { primitives: usize, capacity: usize },
    /// More overlapping pairs than the output capacity.
    PairOverflow { capacity: usize },
}

impl std::fmt::Display for InputError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidBox { index } => write!(f, "box {index} is non-finite or inverted"),
            Self::CapacityExceeded {
                primitives,
                capacity,
            } => write!(f, "{primitives} boxes exceed capacity {capacity}"),
            Self::PairOverflow { capacity } => {
                write!(f, "more than {capacity} overlapping pairs")
            }
        }
    }
}

impl std::error::Error for InputError {}

/// Broadphase failures: a typed input error, or a device error.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BroadphaseError {
    Input(InputError),
    Gpu(GpuError),
}

impl std::fmt::Display for BroadphaseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Input(e) => write!(f, "{e}"),
            Self::Gpu(e) => write!(f, "{e}"),
        }
    }
}

impl std::error::Error for BroadphaseError {}

impl From<GpuError> for BroadphaseError {
    fn from(e: GpuError) -> Self {
        Self::Gpu(e)
    }
}

/// A failure inside the Vesper library that is not a device error is a bug
/// of the port, not an input error.
fn internal(e: impl std::fmt::Debug) -> ! {
    panic!("the Vesper GPU broadphase failed internally: {e:?}")
}

/// Device buffers and kernels for up to `capacity` boxes and `max_pairs`
/// overlapping pairs.
#[derive(Debug)]
pub struct GpuBroadphase {
    ctx: Context,
    keys_kernel: Kernel,
    sort_kernel: Kernel,
    sweep_kernel: Kernel,
    scan_kernel: Kernel,
    capacity: usize,
    max_pairs: usize,
    boxes: Buffer,
    keys: Buffer,
    ids: Buffer,
    counts: Buffer,
    offsets: Buffer,
    pairs: Buffer,
    last: Vec<(u32, u32)>,
}

impl GpuBroadphase {
    pub fn new(ctx: &Context, capacity: usize, max_pairs: usize) -> Result<Self, BroadphaseError> {
        if capacity == 0 || capacity > MAX_PRIMITIVES {
            return Err(GpuError::Limit("broadphase capacity").into());
        }
        if max_pairs == 0 || max_pairs > MAX_PAIRS {
            return Err(GpuError::Limit("broadphase pair capacity").into());
        }
        let padded = capacity.next_power_of_two();
        let words = |n: usize| ctx.buffer((n * WORD_BYTES) as u64);
        Ok(Self {
            ctx: ctx.clone(),
            keys_kernel: ctx.kernel(&KEYS_KERNEL)?,
            sort_kernel: ctx.kernel(&SORT_KERNEL)?,
            sweep_kernel: ctx.kernel(&SWEEP_KERNEL)?,
            scan_kernel: ctx.kernel(&SCAN_KERNEL)?,
            capacity,
            max_pairs,
            boxes: words(capacity * BOX_WORDS)?,
            keys: words(padded)?,
            ids: words(padded)?,
            counts: words(capacity)?,
            offsets: words(capacity + 1)?,
            pairs: words(max_pairs * PAIR_BOXES)?,
            last: Vec::new(),
        })
    }

    pub fn capacity(&self) -> usize {
        self.capacity
    }

    /// Every pair `(a, b)`, `a < b`, of boxes that overlap (closed
    /// intervals on all three axes), in ascending order: the same set and
    /// order as an exhaustive pairwise comparison. A
    /// non-finite or inverted box, more boxes than the capacity, or more
    /// pairs than `max_pairs` are typed errors (and
    /// `out` is cleared).
    pub fn overlapping_pairs(
        &mut self,
        boxes: &[Aabb],
        out: &mut Vec<(u32, u32)>,
    ) -> Result<(), BroadphaseError> {
        out.clear();
        self.last.clear();
        if boxes.len() > self.capacity {
            return Err(BroadphaseError::Input(InputError::CapacityExceeded {
                primitives: boxes.len(),
                capacity: self.capacity,
            }));
        }
        let n = boxes.len();
        let mut words = Vec::with_capacity(n * BOX_WORDS * WORD_BYTES);
        for b in boxes {
            for v in b.min.iter().chain(&b.max) {
                words.extend_from_slice(&v.to_bits().to_le_bytes());
            }
        }
        let bad = binding::bp_check(&words, n as u64).unwrap_or_else(|e| internal(e));
        if bad != ALL_VALID {
            return Err(BroadphaseError::Input(InputError::InvalidBox {
                index: (bad - 1) as usize,
            }));
        }
        if n < PAIR_BOXES {
            return Ok(());
        }
        let kernels = BpKernels {
            keys: self.keys_kernel.raw(),
            sort: self.sort_kernel.raw(),
            sweep: self.sweep_kernel.raw(),
            scan: self.scan_kernel.raw(),
        };
        let buffers = [
            &self.boxes,
            &self.keys,
            &self.ids,
            &self.counts,
            &self.offsets,
            &self.pairs,
        ];
        let raw = BpBuffers {
            boxes: self.boxes.raw(),
            keys: self.keys.raw(),
            ids: self.ids.raw(),
            counts: self.counts.raw(),
            offsets: self.offsets.raw(),
            pairs: self.pairs.raw(),
        };
        let max_pairs = self.max_pairs as u64;
        let total = self.ctx.submit_with(&buffers, |dev, previous| {
            match binding::bp_run(dev, kernels, raw, &words, n as u64, max_pairs, previous) {
                // A failed wait still reports the value it submitted.
                Ok(run) if run.err.kind != kind::NONE => (run.value, Err(port_error(run.err))),
                Ok(run) => (run.value, Ok(run.total)),
                // Raised only before anything was submitted.
                Err(binding::BpRunError::GpuErr(g)) => (NO_SUBMISSION, Err(port_error(g))),
                Err(e) => internal(e),
            }
        })?;
        let total = total as usize;
        if total > self.max_pairs {
            return Err(BroadphaseError::Input(InputError::PairOverflow {
                capacity: self.max_pairs,
            }));
        }
        let mut raw = vec![0u32; total * PAIR_BOXES];
        self.pairs.read_words(0, &mut raw)?;
        self.last
            .extend(raw.as_chunks::<PAIR_BOXES>().0.iter().map(|p| (p[0], p[1])));
        out.extend_from_slice(&self.last);
        out.sort_unstable();
        Ok(())
    }

    /// The pairs of the last successful call in the order the device wrote
    /// them (sweep order), before the final sort. Used to check that the
    /// device output itself is deterministic.
    pub fn device_order(&self) -> &[(u32, u32)] {
        &self.last
    }

    /// The sorted `(key, index)` sequence of the last call, as computed on
    /// the device (exposed for tests of the bitonic sort).
    pub fn sorted_keys(&self, n: usize) -> Result<Vec<(u32, u32)>, GpuError> {
        if n > self.capacity {
            return Err(GpuError::Shape("more keys than the capacity"));
        }
        let mut keys = vec![0u32; n];
        let mut ids = vec![0u32; n];
        self.keys.read_words(0, &mut keys)?;
        self.ids.read_words(0, &mut ids)?;
        Ok(keys.into_iter().zip(ids).collect())
    }
}

/// The order-preserving `u32` encoding of a finite `f32` that the kernels
/// compare (with `-0` encoded as `+0`).
pub fn order_key(v: f32) -> u32 {
    binding::order_key(v.to_bits())
}
