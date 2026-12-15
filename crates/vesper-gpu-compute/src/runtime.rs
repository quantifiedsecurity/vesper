//! The Vulkan compute runtime (SH6 lane 15, #1410). Every Vulkan call is made
//! by the Vesper library in `vesper/` (`vesper/src/lib.ves`), which opens the
//! loader at run time (`dlopen`) and calls it and libc through `.vsys` with no
//! Rust in between. The Rust runtime over `ash` it replaced is deleted. This
//! module keeps the crate's public API and its ownership rules on top of it:
//!
//! * every Vulkan object is owned through an [`Arc`], and each owner holds an
//!   `Arc` of the device, so the device outlives all its objects;
//! * a [`Recording`] holds an `Arc` of every buffer and kernel it binds until
//!   its command pool is freed, which happens only after the GPU signalled the
//!   submission's timeline value (or never, if the [`Submission`] is leaked);
//! * host access to mapped memory is only by copying ([`Buffer::read`],
//!   [`Buffer::write`]), in Vesper, under the queue lock, after waiting for
//!   the last submission that bound the buffer.
//!
//! Kernels are SPIR-V modules ([`crate::shader`]); the Vesper library reads
//! their binding interface and creates the pipelines.
use std::marker::PhantomData;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use crate::error::GpuError;
use crate::shader;

#[allow(unsafe_code)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
pub(crate) mod binding;
use binding::{Buf, Dev, GpuErr, Kern, Rec};

/// Number of [`Submission`]s dropped without [`Submission::wait`] in this
/// process. The drop still waits for the GPU (so no memory is freed while in
/// use), but the missed obligation is counted, never silently ignored.
pub fn leaked_submissions() -> usize {
    LEAKED_SUBMISSIONS.load(Ordering::Relaxed)
}
static LEAKED_SUBMISSIONS: AtomicUsize = AtomicUsize::new(0);

/// Upper bound on the bytes of one buffer (1 GiB). Larger requests are a
/// typed [`GpuError::Limit`].
pub const MAX_BUFFER_BYTES: u64 = 1 << 30;
/// Upper bound on the storage buffers one kernel binds.
pub const MAX_BINDINGS: u32 = 8;
/// Upper bound on a kernel's immediate (push-constant) block, the Vulkan
/// guaranteed minimum.
pub const MAX_IMMEDIATE_BYTES: u32 = 128;

/// Bytes of one buffer word (a `u32` or `f32`): buffers are sized in whole
/// words.
pub(crate) const WORD_BYTES: usize = size_of::<u32>();

/// The timeline value of no submission: the semaphore's initial value, which
/// is signalled from the start and needs no wait.
pub(crate) const NO_SUBMISSION: u64 = 0;

/// Names only the devices whose name contains its value.
const DEVICE_VAR: &str = "VESPER_GPU_DEVICE";

/// Separates the name, driver name and driver info in `device_strings`.
const STRING_SEPARATOR: u8 = b'\0';

/// The error table entry for a detail the table does not name.
const UNKNOWN: &str = "?";

/// Why a Vesper call failed (`GpuErr.kind`, `Kind` in vesper/src/lib.ves).
pub(crate) mod kind {
    /// No failure (`no_error`).
    pub(crate) const NONE: u32 = 0;
    pub(crate) const UNAVAILABLE: u32 = 1;
    pub(crate) const VULKAN: u32 = 2;
    pub(crate) const SHAPE: u32 = 3;
    pub(crate) const LIMIT: u32 = 4;
    pub(crate) const SHADER: u32 = 6;
}

/// `Kind::Unavailable` details (`Unavailable` in vesper/src/lib.ves).
mod unavailable {
    pub(super) const NO_LOADER: u32 = 1;
    pub(super) const OLD_INSTANCE: u32 = 2;
    pub(super) const CREATE_INSTANCE: u32 = 3;
    pub(super) const MISSING_ENTRY_POINT: u32 = 5;
}

/// `VkPhysicalDeviceType` values other than `OTHER`.
mod physical_device_type {
    pub(super) const INTEGRATED_GPU: u64 = 1;
    pub(super) const DISCRETE_GPU: u64 = 2;
    pub(super) const VIRTUAL_GPU: u64 = 3;
    pub(super) const CPU: u64 = 4;
}

/// The fields of a packed Vulkan API version (`VK_API_VERSION_MAJOR`,
/// `_MINOR` and `_PATCH`).
const API_MAJOR_SHIFT: u32 = 22;
const API_MAJOR_MASK: u32 = 0x7f;
const API_MINOR_SHIFT: u32 = 12;
const API_MINOR_MASK: u32 = 0x3ff;
const API_PATCH_MASK: u32 = 0xfff;

/// Errors and panics shared by several calls.
const QUEUE_POISONED: &str = "queue mutex poisoned";
const ALREADY_SUBMITTED: &str = "recording already submitted";
const INTERNAL_FAILURE: &str = "the Vesper GPU runtime failed internally";

/// What the runtime found when it opened the device.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeviceInfo {
    pub name: String,
    /// `VkPhysicalDeviceDriverProperties::driverName`, e.g. `llvmpipe`.
    pub driver_name: String,
    /// `VkPhysicalDeviceDriverProperties::driverInfo`, e.g. `Mesa 25.2.8 (LLVM 20.1.2)`.
    pub driver_info: String,
    /// `major.minor.patch` of the device's Vulkan API version.
    pub api_version: (u32, u32, u32),
    pub device_type: DeviceType,
    pub max_workgroup_invocations: u32,
    pub max_storage_buffer_range: u32,
}

impl DeviceInfo {
    /// Whether this is Mesa's software rasterizer (lavapipe / llvmpipe).
    pub fn is_lavapipe(&self) -> bool {
        self.device_type == DeviceType::Cpu
            && (self.name.contains("llvmpipe") || self.driver_name.contains("llvmpipe"))
    }
}

/// `VkPhysicalDeviceType`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeviceType {
    Other,
    IntegratedGpu,
    DiscreteGpu,
    VirtualGpu,
    Cpu,
}

/// The Vulkan calls the Vesper library reports by index (`c_*` in
/// vesper/src/lib.ves).
const CALLS: [&str; 23] = [
    UNKNOWN,
    "vkEnumerateInstanceVersion",
    "vkEnumeratePhysicalDevices",
    "vkCreateDevice",
    "vkCreateSemaphore",
    "vkGetSemaphoreCounterValue",
    "vkWaitSemaphores",
    "vkCreateBuffer",
    "vkAllocateMemory",
    "vkBindBufferMemory",
    "vkMapMemory",
    "vkCreateDescriptorSetLayout",
    "vkCreatePipelineLayout",
    "vkCreateShaderModule",
    "vkCreateComputePipelines",
    "vkCreateCommandPool",
    "vkAllocateCommandBuffers",
    "vkBeginCommandBuffer",
    "vkCreateDescriptorPool",
    "vkAllocateDescriptorSets",
    "vkEndCommandBuffer",
    "vkQueueSubmit",
    "vkDeviceWaitIdle",
];
/// `s_*` details.
const SHAPES: [&str; 32] = [
    UNKNOWN,
    "zero-sized buffer",
    "buffer range",
    "dispatch buffer count differs from the kernel",
    "dispatch immediates differ from the kernel",
    "dispatch with zero workgroups",
    "descriptor pool",
    "kernel entry point contains NUL",
    // The tensor kernels' checks (`TensorShape` in vesper/src/lib.ves).
    "matmul a",
    "matmul w",
    "matmul out",
    "rms_norm epsilon",
    "rms_norm x",
    "rms_norm out",
    "rms_norm weight",
    "rope needs whole heads of even width",
    "rope x",
    "rope frequencies",
    "swiglu gate",
    "swiglu up",
    "kv_write k",
    "kv_write v",
    "kv_write position beyond the page table",
    "kv_write keys",
    "kv_write values",
    "attention over an empty sequence",
    "attention q",
    "attention out",
    "attention page table too short",
    "attention keys",
    "attention values",
    "recording cannot be modified or submitted in this state",
];
/// `l_*` details.
const LIMITS: [&str; 25] = [
    UNKNOWN,
    "buffer size",
    "kernel storage bindings",
    "kernel immediate bytes",
    "workgroup count",
    // The tensor kernels' checks (`TensorLimit`).
    "operand size",
    "m * k",
    "n * k",
    "m * n",
    "rows * n",
    "attention head_dim",
    "attention tokens",
    "attention width",
    "m",
    "n",
    "k",
    "matmul rows",
    "rms_norm rows",
    "len",
    "head_dim",
    "position",
    "kv_dim",
    "query_heads",
    "kv_heads",
    "tokens",
];

fn api_parts(v: u64) -> (u32, u32, u32) {
    let v = v as u32;
    (
        (v >> API_MAJOR_SHIFT) & API_MAJOR_MASK,
        (v >> API_MINOR_SHIFT) & API_MINOR_MASK,
        v & API_PATCH_MASK,
    )
}

/// The entry points `@vesper/gpu-compute` looks up, in `Fns` order
/// (`Unavailable::MissingEntryPoint` codes).
const ENTRY_POINTS: [&str; 47] = [
    "vkEnumerateInstanceVersion",
    "vkCreateInstance",
    "vkDestroyInstance",
    "vkEnumeratePhysicalDevices",
    "vkGetPhysicalDeviceProperties2",
    "vkGetPhysicalDeviceFeatures2",
    "vkGetPhysicalDeviceQueueFamilyProperties",
    "vkGetPhysicalDeviceMemoryProperties",
    "vkCreateDevice",
    "vkDestroyDevice",
    "vkDeviceWaitIdle",
    "vkGetDeviceQueue",
    "vkCreateSemaphore",
    "vkDestroySemaphore",
    "vkGetSemaphoreCounterValue",
    "vkWaitSemaphores",
    "vkCreateBuffer",
    "vkDestroyBuffer",
    "vkGetBufferMemoryRequirements",
    "vkAllocateMemory",
    "vkFreeMemory",
    "vkBindBufferMemory",
    "vkMapMemory",
    "vkUnmapMemory",
    "vkCreateDescriptorSetLayout",
    "vkDestroyDescriptorSetLayout",
    "vkCreatePipelineLayout",
    "vkDestroyPipelineLayout",
    "vkCreateShaderModule",
    "vkDestroyShaderModule",
    "vkCreateComputePipelines",
    "vkDestroyPipeline",
    "vkCreateCommandPool",
    "vkDestroyCommandPool",
    "vkAllocateCommandBuffers",
    "vkBeginCommandBuffer",
    "vkEndCommandBuffer",
    "vkCreateDescriptorPool",
    "vkDestroyDescriptorPool",
    "vkAllocateDescriptorSets",
    "vkUpdateDescriptorSets",
    "vkCmdBindPipeline",
    "vkCmdBindDescriptorSets",
    "vkCmdPushConstants",
    "vkCmdDispatch",
    "vkCmdPipelineBarrier",
    "vkQueueSubmit",
];

fn gpu_error(e: GpuErr, wanted: Option<&str>) -> GpuError {
    let pick = |table: &[&'static str], i: u32| table.get(i as usize).copied().unwrap_or(UNKNOWN);
    match e.kind {
        kind::UNAVAILABLE => GpuError::Unavailable(match e.detail {
            unavailable::NO_LOADER => "no Vulkan loader: none of libvulkan.so.1, libvulkan.so, libvulkan.1.dylib, libvulkan.dylib or libMoltenVK.dylib could be opened".into(),
            unavailable::OLD_INSTANCE => {
                let (major, minor, _) = api_parts(e.code as u64);
                format!("Vulkan instance version {major}.{minor} is below 1.2")
            }
            unavailable::CREATE_INSTANCE => format!("vkCreateInstance failed: VkResult {}", e.code),
            unavailable::MISSING_ENTRY_POINT => format!(
                "the Vulkan loader lacks {}",
                pick(&ENTRY_POINTS, u32::try_from(e.code).unwrap_or(u32::MAX))
            ),
            _ => match wanted {
                Some(w) => format!("no Vulkan 1.2 compute device whose name contains {w:?}"),
                None => "no Vulkan 1.2 compute device with timeline semaphores".into(),
            },
        }),
        kind::VULKAN => GpuError::Vulkan {
            call: pick(&CALLS, e.detail),
            code: e.code as i32,
        },
        kind::SHAPE => GpuError::Shape(pick(&SHAPES, e.detail)),
        kind::LIMIT => GpuError::Limit(pick(&LIMITS, e.detail)),
        _ => GpuError::Unsupported("no host-visible coherent memory type for storage buffers"),
    }
}

/// A Vesper `GpuErr` from another module of the crate as the crate's error.
pub(crate) fn port_error(e: GpuErr) -> GpuError {
    gpu_error(e, None)
}

/// Converts a Vesper failure. Arithmetic or indexing failures inside the
/// library are bugs of the port, not input errors.
macro_rules! vesper {
    ($call:expr, $err:ident) => {
        vesper!($call, $err, None)
    };
    ($call:expr, $err:ident, $wanted:expr) => {
        $call.map_err(|e| match e {
            binding::$err::GpuErr(g) => gpu_error(g, $wanted),
            other => panic!("{INTERNAL_FAILURE}: {other:?}"),
        })
    };
}

struct DeviceInner {
    dev: Dev,
    queue: Mutex<()>,
    /// Last timeline value handed to a submission.
    issued: AtomicU64,
    info: DeviceInfo,
}

impl Drop for DeviceInner {
    fn drop(&mut self) {
        // Every child object holds an `Arc<DeviceInner>`, so they have all
        // been destroyed by now; `close` waits idle first.
        binding::close(self.dev);
    }
}

/// An open Vulkan device with one compute queue.
#[derive(Clone)]
pub struct Context {
    inner: Arc<DeviceInner>,
}

impl std::fmt::Debug for Context {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Context")
            .field("info", &self.inner.info)
            .finish()
    }
}

fn wait_error(e: binding::WaitValueError) -> GpuError {
    match e {
        binding::WaitValueError::GpuErr(g) => gpu_error(g, None),
        other => panic!("{INTERNAL_FAILURE}: {other:?}"),
    }
}

impl Context {
    /// Creates an instance and opens the first physical device that has a
    /// compute queue and supports Vulkan 1.2 timeline semaphores. If
    /// `VESPER_GPU_DEVICE` is set, only a device whose name contains it is
    /// accepted.
    ///
    /// No instance or no suitable device is [`GpuError::Unavailable`];
    /// callers (and the tests) report that instead of claiming a result.
    /// The loader is opened at run time, so a host without one gets
    /// [`GpuError::Unavailable`] too.
    pub fn new() -> Result<Self, GpuError> {
        let wanted = std::env::var(DEVICE_VAR).ok();
        let dev = vesper!(
            binding::open(wanted.as_deref().unwrap_or("")),
            OpenError,
            wanted.as_deref()
        )?;
        let strings = match binding::device_strings(dev) {
            Ok(s) => s,
            Err(e) => {
                binding::close(dev);
                panic!("{INTERNAL_FAILURE}: {e:?}");
            }
        };
        let mut parts = strings
            .split(|b| *b == STRING_SEPARATOR)
            .map(|s| String::from_utf8_lossy(s).into_owned());
        let name = parts.next().unwrap_or_default();
        let driver_name = parts.next().unwrap_or_default();
        let driver_info = parts.next().unwrap_or_default();
        let device_type = match dev.device_type {
            physical_device_type::INTEGRATED_GPU => DeviceType::IntegratedGpu,
            physical_device_type::DISCRETE_GPU => DeviceType::DiscreteGpu,
            physical_device_type::VIRTUAL_GPU => DeviceType::VirtualGpu,
            physical_device_type::CPU => DeviceType::Cpu,
            _ => DeviceType::Other,
        };
        let info = DeviceInfo {
            name,
            driver_name,
            driver_info,
            api_version: api_parts(dev.api_version),
            device_type,
            max_workgroup_invocations: dev.max_invocations as u32,
            max_storage_buffer_range: dev.max_range as u32,
        };
        Ok(Self {
            inner: Arc::new(DeviceInner {
                dev,
                queue: Mutex::new(()),
                issued: AtomicU64::new(NO_SUBMISSION),
                info,
            }),
        })
    }

    /// The opened device.
    pub fn info(&self) -> &DeviceInfo {
        &self.inner.info
    }

    /// The timeline value of the last completed submission.
    pub fn completed_value(&self) -> Result<u64, GpuError> {
        binding::completed(self.inner.dev).map_err(|g| gpu_error(g, None))
    }

    /// The timeline value of the last submission handed out.
    pub fn issued_value(&self) -> u64 {
        self.inner.issued.load(Ordering::Acquire)
    }

    /// A zero-filled storage buffer of `bytes` bytes (rounded up to 4).
    pub fn buffer(&self, bytes: u64) -> Result<Buffer, GpuError> {
        Buffer::new(self, bytes)
    }

    /// A storage buffer holding `data`.
    pub fn buffer_from<T: bytemuck::Pod>(&self, data: &[T]) -> Result<Buffer, GpuError> {
        let bytes = std::mem::size_of_val(data) as u64;
        let mut buffer = Buffer::new(self, bytes.max(WORD_BYTES as u64))?;
        buffer.write(0, data)?;
        Ok(buffer)
    }

    /// Uploads tensor values without changing their bit patterns.
    pub fn buffer_from_floats(&self, data: &[f32]) -> Result<Buffer, GpuError> {
        let bytes = std::mem::size_of_val(data) as u64;
        let mut buffer = Buffer::new(self, bytes.max(WORD_BYTES as u64))?;
        buffer.write_floats(0, data)?;
        Ok(buffer)
    }

    /// Creates a compute pipeline for one of the crate's bundled kernels.
    /// Both sets of SPIR-V modules use the same binding interface.
    pub(crate) fn kernel(&self, spec: &shader::KernelSpec) -> Result<Kernel, GpuError> {
        self.create_kernel(spec.spirv, spec.entry, spec.bindings, spec.immediate_bytes)
    }

    /// Creates a compute pipeline for entry point `entry` of the SPIR-V 1.3
    /// module `spirv` (little-endian words, as `include_bytes!` of a `.spv`
    /// file gives them). The module must bind exactly `bindings` storage
    /// buffers at set 0, bindings `0..bindings`, and may declare one
    /// immediate block of at most `immediate_bytes` bytes
    /// ([`shader::interface`] reads what it declares, and a module that
    /// differs is a typed error). The device is created with
    /// `robustBufferAccess`, so a valid module without bounds checks of its
    /// own still cannot reach memory outside the buffers it binds.
    ///
    /// # Safety
    ///
    /// `spirv` must be a valid SPIR-V module for this device, as
    /// `vkCreateShaderModule` requires: it passes `spirv-val
    /// --target-env vulkan1.2`, and it declares only capabilities and
    /// extensions the device supports. The interface check reads
    /// declarations only, not function bodies. naga's SPIR-V output for
    /// WGSL it has validated meets this (`tests/support/wgsl.rs`).
    #[allow(unsafe_code)]
    pub unsafe fn kernel_from_spirv(
        &self,
        spirv: &[u8],
        entry: &str,
        bindings: u32,
        immediate_bytes: u32,
    ) -> Result<Kernel, GpuError> {
        self.create_kernel(spirv, entry, bindings, immediate_bytes)
    }

    fn create_kernel(
        &self,
        spirv: &[u8],
        entry: &str,
        bindings: u32,
        immediate_bytes: u32,
    ) -> Result<Kernel, GpuError> {
        let kern = binding::kernel_new(
            self.inner.dev,
            spirv,
            entry,
            u64::from(bindings),
            u64::from(immediate_bytes),
        )
        .map_err(|e| match e {
            binding::KernelNewError::GpuErr(g) if g.kind == kind::SHADER => {
                GpuError::Shader(shader::shader_error(g.detail, g.code, entry))
            }
            binding::KernelNewError::GpuErr(g) => gpu_error(g, None),
            other => panic!("{INTERNAL_FAILURE}: {other:?}"),
        })?;
        Ok(Kernel {
            inner: Arc::new(KernelInner {
                ctx: self.inner.clone(),
                kern,
                name: entry.to_owned(),
            }),
        })
    }

    /// Runs a whole submission made by another Vesper-driven module of the
    /// crate (`run` records, submits and waits inside the Vesper library).
    /// Under the queue lock, once every submission that bound `buffers` has
    /// completed, `run` gets the device and the last issued timeline value,
    /// and returns the value it signalled (0 if it submitted nothing). That
    /// value becomes the issued value and every buffer's busy value, so the
    /// runtime's ordering holds as for [`Recording::submit`], also when
    /// `run` fails after submitting (it returns that value with its error).
    /// Every buffer
    /// and kernel `run` uses must be one of `buffers` or owned by the caller
    /// for the whole call, and `run` must not return before its submission
    /// completed.
    pub(crate) fn submit_with<R>(
        &self,
        buffers: &[&Buffer],
        run: impl FnOnce(Dev, u64) -> (u64, Result<R, GpuError>),
    ) -> Result<R, GpuError> {
        let inner = &self.inner;
        if buffers.iter().any(|b| !b.same_device(self)) {
            return Err(GpuError::ForeignObject);
        }
        let _queue = inner
            .queue
            .lock()
            .map_err(|_| GpuError::Shape(QUEUE_POISONED))?;
        for b in buffers {
            let value = b.inner.busy_until.load(Ordering::Acquire);
            if value != NO_SUBMISSION {
                binding::wait_value(inner.dev, value).map_err(wait_error)?;
            }
        }
        let previous = inner.issued.load(Ordering::Acquire);
        let (value, result) = run(inner.dev, previous);
        if value != NO_SUBMISSION {
            for b in buffers {
                b.inner.busy_until.fetch_max(value, Ordering::AcqRel);
            }
            inner.issued.store(value, Ordering::Release);
        }
        result
    }

    /// Starts recording a command buffer.
    pub fn record(&self) -> Result<Recording<'_>, GpuError> {
        let rec = vesper!(binding::rec_new(self.inner.dev), RecNewError)?;
        Ok(Recording {
            ctx: self,
            commands: Commands {
                ctx: self.inner.clone(),
                rec: Some(rec),
                buffers: Vec::new(),
                kernels: Vec::new(),
            },
            dispatches: 0,
            _borrows: PhantomData,
        })
    }
}

/// A host-visible, host-coherent storage buffer, mapped for its lifetime.
///
/// Every submission that binds the buffer keeps a reference to its storage
/// until the GPU has signalled that submission's timeline value, so the
/// memory stays allocated even if a [`Submission`] is leaked with
/// `mem::forget`. Host access copies in and out ([`Buffer::read`],
/// [`Buffer::write`]) and first waits until every submission that bound the
/// buffer has completed, so the host never reads or writes it while the
/// device may. No reference into the mapped memory is ever handed out.
pub struct Buffer {
    inner: Arc<BufferInner>,
}

struct BufferInner {
    ctx: Arc<DeviceInner>,
    buf: Buf,
    /// Highest timeline value of a submission that bound this buffer.
    busy_until: AtomicU64,
}

impl std::fmt::Debug for Buffer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Buffer")
            .field("len", &self.inner.buf.len)
            .finish()
    }
}

impl Buffer {
    fn new(ctx: &Context, bytes: u64) -> Result<Self, GpuError> {
        let buf = vesper!(binding::buffer_new(ctx.inner.dev, bytes), BufferNewError)?;
        Ok(Self {
            inner: Arc::new(BufferInner {
                ctx: ctx.inner.clone(),
                buf,
                busy_until: AtomicU64::new(NO_SUBMISSION),
            }),
        })
    }

    /// Size in bytes (a multiple of 4).
    pub fn len(&self) -> u64 {
        self.inner.buf.len
    }

    /// Always false: zero-sized buffers are rejected at creation.
    pub fn is_empty(&self) -> bool {
        self.inner.buf.len == 0
    }

    /// Runs `copy` once every submission that bound this buffer has
    /// completed. The queue lock is held throughout, so no submission can
    /// start between the check and the copy.
    fn with_idle(&self, copy: impl FnOnce(Buf) -> Result<(), GpuError>) -> Result<(), GpuError> {
        let ctx = &self.inner.ctx;
        let _queue = ctx
            .queue
            .lock()
            .map_err(|_| GpuError::Shape(QUEUE_POISONED))?;
        let value = self.inner.busy_until.load(Ordering::Acquire);
        if value != NO_SUBMISSION {
            binding::wait_value(ctx.dev, value).map_err(wait_error)?;
        }
        copy(self.inner.buf)
    }

    /// Copies `data` to byte offset `offset`, after waiting for every
    /// submission that bound this buffer.
    pub fn write<T: bytemuck::Pod>(&mut self, offset: u64, data: &[T]) -> Result<(), GpuError> {
        let src: &[u8] = bytemuck::cast_slice(data);
        self.with_idle(|b| binding::buffer_write(b, offset, src).map_err(port_error))
    }

    /// Copies from byte offset `offset` into `out`, after waiting for every
    /// submission that bound this buffer.
    pub fn read<T: bytemuck::Pod>(&self, offset: u64, out: &mut [T]) -> Result<(), GpuError> {
        let dst: &mut [u8] = bytemuck::cast_slice_mut(out);
        self.with_idle(|b| binding::buffer_read(b, offset, dst).map_err(port_error))
    }

    /// Reads complete u32 words starting at a byte offset. A range error
    /// leaves the entire destination untouched.
    pub fn read_words(&self, offset: u64, out: &mut [u32]) -> Result<(), GpuError> {
        #[cfg(feature = "vesper-wgsl")]
        {
            self.with_idle(|b| {
                vesper!(
                    binding::buffer_read_words(b, offset, out),
                    BufferReadWordsError
                )
            })
        }
        #[cfg(not(feature = "vesper-wgsl"))]
        {
            self.read(offset, out)
        }
    }

    /// Copies f32 values to a byte offset after pending submissions complete.
    pub fn write_floats(&mut self, offset: u64, data: &[f32]) -> Result<(), GpuError> {
        #[cfg(feature = "vesper-wgsl")]
        {
            self.with_idle(|b| {
                vesper!(
                    binding::buffer_write_floats(b, offset, data),
                    BufferWriteFloatsError
                )
            })
        }
        #[cfg(not(feature = "vesper-wgsl"))]
        {
            self.write(offset, data)
        }
    }

    /// Copies f32 values from a byte offset after pending submissions complete.
    pub fn read_floats(&self, offset: u64, out: &mut [f32]) -> Result<(), GpuError> {
        #[cfg(feature = "vesper-wgsl")]
        {
            self.with_idle(|b| {
                vesper!(
                    binding::buffer_read_floats(b, offset, out),
                    BufferReadFloatsError
                )
            })
        }
        #[cfg(not(feature = "vesper-wgsl"))]
        {
            self.read(offset, out)
        }
    }

    pub(crate) fn write_word(&mut self, offset: u64, value: u32) -> Result<(), GpuError> {
        #[cfg(feature = "vesper-wgsl")]
        {
            self.with_idle(|b| {
                vesper!(
                    binding::buffer_write_word(b, offset, value),
                    BufferWriteWordError
                )
            })
        }
        #[cfg(not(feature = "vesper-wgsl"))]
        {
            self.write(offset, &[value])
        }
    }

    /// The whole buffer as `u32` words.
    pub fn to_u32(&self) -> Result<Vec<u32>, GpuError> {
        let mut out = vec![0u32; (self.inner.buf.len / WORD_BYTES as u64) as usize];
        self.read_words(0, &mut out)?;
        Ok(out)
    }

    /// The Vesper library's handle, for the crate's other Vesper-driven
    /// modules (the buffer stays owned by this `Buffer`).
    pub(crate) fn raw(&self) -> Buf {
        self.inner.buf
    }

    fn same_device(&self, ctx: &Context) -> bool {
        Arc::ptr_eq(&self.inner.ctx, &ctx.inner)
    }
}

impl Drop for BufferInner {
    fn drop(&mut self) {
        // Every recording that bound this buffer holds an `Arc` to it until
        // its submission completed (or was never submitted), so the device
        // no longer uses it.
        binding::buffer_free(self.ctx.dev, self.buf);
    }
}

/// A compute pipeline with `bindings` storage buffers and an optional
/// immediate block. Submissions that use it keep its pipeline alive until
/// they complete.
pub struct Kernel {
    inner: Arc<KernelInner>,
}

struct KernelInner {
    ctx: Arc<DeviceInner>,
    kern: Kern,
    name: String,
}

impl std::fmt::Debug for Kernel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Kernel")
            .field("name", &self.inner.name)
            .field("bindings", &self.inner.kern.bindings)
            .finish()
    }
}

impl Kernel {
    pub fn name(&self) -> &str {
        &self.inner.name
    }

    /// The Vesper library's handle, for the crate's other Vesper-driven
    /// modules (the handle stays owned by this kernel).
    pub(crate) fn raw(&self) -> Kern {
        self.inner.kern
    }
}

impl Drop for KernelInner {
    fn drop(&mut self) {
        // Every recording that used this kernel holds an `Arc` to it until
        // its submission completed, so no pending work uses it.
        binding::kernel_free(self.ctx.dev, self.kern);
    }
}

/// Command-buffer resources owned by one recording, freed when its
/// submission completes.
struct Commands {
    ctx: Arc<DeviceInner>,
    rec: Option<Rec>,
    /// Everything the command buffer references, kept alive until the
    /// commands are freed (after completion, or never if leaked).
    buffers: Vec<Arc<BufferInner>>,
    kernels: Vec<Arc<KernelInner>>,
}

impl Drop for Commands {
    fn drop(&mut self) {
        // Only reached once the command buffer is not pending (never
        // submitted, or its timeline value was waited for).
        if let Some(rec) = self.rec.take()
            && let Err(e) = binding::rec_free(self.ctx.dev, &rec)
        {
            panic!("{INTERNAL_FAILURE}: {e:?}");
        }
    }
}

/// A command buffer being recorded. It keeps a reference to every buffer and
/// kernel it binds (the `'a` borrows are a convenience, not what memory
/// safety rests on). A full compute-to-compute memory barrier follows each
/// dispatch, so dispatches observe their predecessors' writes in order.
#[must_use = "a recording does nothing until it is submitted"]
pub struct Recording<'a> {
    ctx: &'a Context,
    commands: Commands,
    dispatches: usize,
    _borrows: PhantomData<&'a Buffer>,
}

impl<'a> Recording<'a> {
    /// Dispatches recorded so far.
    pub fn dispatches(&self) -> usize {
        self.dispatches
    }

    /// Records `kernel` over `groups` workgroups with `buffers` bound to
    /// bindings `0..` and `immediates` as its immediate block, followed by a
    /// compute-to-compute (and compute-to-host) memory barrier.
    pub fn dispatch(
        &mut self,
        kernel: &'a Kernel,
        buffers: &[&'a Buffer],
        immediates: &[u32],
        groups: [u32; 3],
    ) -> Result<(), GpuError> {
        let k = &kernel.inner;
        if !Arc::ptr_eq(&k.ctx, &self.ctx.inner) || buffers.iter().any(|b| !b.same_device(self.ctx))
        {
            return Err(GpuError::ForeignObject);
        }
        let handles: Vec<u64> = buffers.iter().map(|b| b.inner.buf.buffer).collect();
        let rec = self
            .commands
            .rec
            .as_mut()
            .ok_or(GpuError::Shape(ALREADY_SUBMITTED))?;
        #[cfg(not(feature = "vesper-wgsl"))]
        vesper!(
            binding::rec_dispatch(
                self.ctx.inner.dev,
                rec,
                k.kern,
                &handles,
                bytemuck::cast_slice(immediates),
                groups[0],
                groups[1],
                groups[2],
            ),
            RecDispatchError
        )?;
        #[cfg(feature = "vesper-wgsl")]
        vesper!(
            binding::rec_dispatch_words(
                self.ctx.inner.dev,
                rec,
                k.kern,
                &handles,
                immediates,
                groups[0],
                groups[1],
                groups[2],
            ),
            RecDispatchWordsError
        )?;
        self.commands.kernels.push(kernel.inner.clone());
        self.commands
            .buffers
            .extend(buffers.iter().map(|b| b.inner.clone()));
        self.dispatches += 1;
        Ok(())
    }

    /// Records `dispatches` dispatches made by another Vesper-driven module
    /// of the crate: `record` gets the device, the command buffer and `dry`,
    /// and may bind only `kernels` and `buffers`, which the recording then
    /// keeps alive as [`Recording::dispatch`] does. It is called first with
    /// `dry` set, to make every check of its own without recording, so its
    /// shape errors come before an ownership error as they did in Rust; then
    /// once to record.
    pub(crate) fn record_with(
        &mut self,
        kernels: &[&'a Kernel],
        buffers: &[&'a Buffer],
        dispatches: usize,
        record: impl Fn(Dev, &mut Rec, bool) -> Result<(), GpuError>,
    ) -> Result<(), GpuError> {
        let dev = self.ctx.inner.dev;
        if let Some(rec) = self.commands.rec.as_mut() {
            // A dry run records nothing, so nothing is retained on failure.
            record(dev, rec, true)?;
        }
        if kernels
            .iter()
            .any(|k| !Arc::ptr_eq(&k.inner.ctx, &self.ctx.inner))
            || buffers.iter().any(|b| !b.same_device(self.ctx))
        {
            return Err(GpuError::ForeignObject);
        }
        let rec = self
            .commands
            .rec
            .as_mut()
            .ok_or(GpuError::Shape(ALREADY_SUBMITTED))?;
        let recorded = record(dev, rec, false);
        // Kept even when `record` failed part way: the command buffer may
        // already name them.
        self.commands
            .kernels
            .extend(kernels.iter().map(|k| k.inner.clone()));
        self.commands
            .buffers
            .extend(buffers.iter().map(|b| b.inner.clone()));
        recorded?;
        self.dispatches += dispatches;
        Ok(())
    }

    /// Ends recording and submits to the queue. The submission waits for the
    /// previous timeline value (so submissions complete in order and see each
    /// other's writes) and signals a new one.
    pub fn submit(self) -> Result<Submission<'a>, GpuError> {
        let inner = &self.ctx.inner;
        let queue = inner
            .queue
            .lock()
            .map_err(|_| GpuError::Shape(QUEUE_POISONED))?;
        let previous = inner.issued.load(Ordering::Acquire);
        let rec = self
            .commands
            .rec
            .as_ref()
            .ok_or(GpuError::Shape(ALREADY_SUBMITTED))?;
        // On failure nothing was handed to the device; the recording's
        // resources are freed when `self` drops.
        let value = vesper!(
            binding::rec_submit(inner.dev, rec, previous),
            RecSubmitError
        )?;
        // Marked under the queue lock, before any host copy can observe the
        // buffer again (`Buffer::with_idle` takes the same lock).
        for b in &self.commands.buffers {
            b.busy_until.fetch_max(value, Ordering::AcqRel);
        }
        inner.issued.store(value, Ordering::Release);
        drop(queue);
        Ok(Submission {
            ctx: self.ctx,
            commands: Some(self.commands),
            value,
            _borrows: PhantomData,
        })
    }
}

/// Work in flight on the queue, identified by its timeline value. Its only
/// intended exit is [`Submission::wait`]. Dropping it without waiting is
/// counted by [`leaked_submissions`] (the drop still blocks until the GPU is
/// done); `mem::forget` leaks its command buffer and the buffer and kernel
/// references it holds, which is a leak, never a use after free.
#[must_use = "a submission must be waited for with Submission::wait"]
pub struct Submission<'a> {
    ctx: &'a Context,
    commands: Option<Commands>,
    value: u64,
    _borrows: PhantomData<&'a Buffer>,
}

impl std::fmt::Debug for Submission<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Submission")
            .field("value", &self.value)
            .finish()
    }
}

/// Proof that a submission completed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Completed {
    pub value: u64,
}

impl Submission<'_> {
    /// The timeline value this submission signals.
    pub fn value(&self) -> u64 {
        self.value
    }

    /// Whether the GPU has signalled this submission's value.
    pub fn is_complete(&self) -> Result<bool, GpuError> {
        Ok(self.ctx.completed_value()? >= self.value)
    }

    fn block(&self) -> Result<(), GpuError> {
        binding::wait_value(self.ctx.inner.dev, self.value).map_err(wait_error)
    }

    /// Blocks until the GPU signals this submission's timeline value, then
    /// frees its command buffer and descriptor sets and releases its references.
    pub fn wait(mut self) -> Result<Completed, GpuError> {
        let result = self.block();
        if result.is_err() {
            // Device lost or similar: wait for idle before anything is freed.
            binding::wait_idle(self.ctx.inner.dev);
        }
        self.commands = None;
        let value = self.value;
        std::mem::forget(self);
        result.map(|()| Completed { value })
    }
}

impl Drop for Submission<'_> {
    fn drop(&mut self) {
        LEAKED_SUBMISSIONS.fetch_add(1, Ordering::Relaxed);
        if self.block().is_err() {
            binding::wait_idle(self.ctx.inner.dev);
        }
        self.commands = None;
    }
}

#[test]
fn timed_wait_does_not_retire_or_advance_a_submission() {
    const TIMEOUT_NS: u64 = 30_000_000_000;
    const POLL: u64 = 0;
    let Some(ctx) = crate::test_context() else {
        return;
    };
    let dev = ctx.inner.dev;
    let initial = ctx.completed_value().unwrap();
    let ticket = initial + 1;
    assert!(!binding::wait_timeout(dev, ticket, POLL).unwrap());
    assert_eq!(ctx.completed_value().unwrap(), initial);

    let submission = ctx.record().unwrap().submit().unwrap();
    assert_eq!(submission.value(), ticket);
    assert!(binding::wait_timeout(dev, ticket, TIMEOUT_NS).unwrap());
    assert!(binding::wait_timeout(dev, ticket, POLL).unwrap());
    assert!(!binding::wait_timeout(dev, ticket + 1, POLL).unwrap());
    assert_eq!(submission.wait().unwrap().value, ticket);
}
