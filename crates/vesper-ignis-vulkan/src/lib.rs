//! Vesper Ignis Vulkan 1.4 backend (1.3 compatible), developed and tested on
//! Mesa lavapipe (llvmpipe), a CPU implementation of Vulkan.
//!
//! [`VulkanBackend`] implements [`vesper_ignis::lifecycle::Backend`]:
//!
//! * **Barriers.** Each planner [`vesper_ignis::Barrier`] batch (D3D12
//!   enhanced-barrier vocabulary) is translated by [`translate`] to one
//!   `vkCmdPipelineBarrier2` (synchronization2). Texture layouts are tracked
//!   per subresource across submissions; a barrier whose `layout_before`
//!   disagrees with the tracked layout, or a pass whose texture is not in the
//!   layout its work needs, is a typed [`VulkanError::LayoutMismatch`] before
//!   anything is submitted.
//! * **Fences.** Every runtime timeline is a timeline `VkSemaphore`. Planner
//!   waits and signals, and the runtime's terminal signals, are semaphore
//!   operations of `vkQueueSubmit2`; `poll` reads the counters and reports
//!   each original signal once, in submission order, as a
//!   [`vesper_ignis::lifecycle::Completion`]. [`schedule`] orders the queue
//!   batches so that a batch is never submitted before the signal it waits
//!   for (lavapipe has a single queue, so all Ignis queues share it).
//! * **Lifetimes.** Command pools, buffers, textures and pipelines are
//!   linear owners ([`CommandAllocator`], [`GpuBuffer`], [`GpuTexture`],
//!   [`Pipeline`]) moved into the runtime with the frame and returned only on
//!   retirement, after the original fences completed; each stream ends with a
//!   device-to-host memory barrier so retired buffers can be read. Dropping an
//!   owner instead of calling `destroy` leaks it and is counted by
//!   [`leaked_owners`]. Rust ownership is not evidence that the Vesper source
//!   typing rules (§19.9 `linear extern type`s) are implemented; it is host
//!   library discipline only.
//! * **Shaders.** [`shader`] compiles WGSL in process with `naga`. Native
//!   scenes also compile Slang in Wasmtime. They require SPIR-V 1.6.
//! * **Device loss.** `VK_ERROR_DEVICE_LOST` from any call becomes
//!   [`VulkanError::DeviceLost`], after which submissions are rejected and
//!   polls report the error; pending frames never retire.
//!
//! * **Formats and depth/stencil.** [`Format`] covers RGBA8/BGRA8/sRGB,
//!   16- and 32-bit float, R32 and the depth/stencil formats; usage comes
//!   from the format's features and an unsupported format is
//!   [`VulkanError::UnsupportedFormat`]. Depth and stencil are planes 0 and 1
//!   (the D3D12 convention), with layouts tracked per plane.
//! * **Split barriers** become `vkCmdSetEvent2`/`vkCmdWaitEvents2` pairs
//!   ([`split`]); on queues without graphics or compute they are collapsed
//!   to one barrier at the end half.
//! * **Buffer sub-range barriers** cover only the bytes later passes touch
//!   ([`ranges`]); **stage and access masks** are filtered by the queue
//!   family's capabilities ([`translate::QueueCaps`]).
//! * **Queue-family ownership transfers** ([`ownership`]) are recorded as
//!   release/acquire pairs when [`Sharing::Exclusive`] is configured.
//! * **Presentation.** [`Swapchain`] presents to an [`XcbWindow`] or to a
//!   dedicated Wayland surface supplied by the host.
//! * **Sync fds.** [`SyncFd`]s for timeline points are polled from a Pulse
//!   epoll driver ([`pulse`]), natively (`SYNC_FD`) or through a bridge
//!   thread where the extension is missing.
//!
//! [`scene`] provides portable compute and native mesh-shading paths for
//! animated meshlets, depth culling, ray-traced shadows and presentation.
//!
//! Not implemented: DirectX 12 and Metal (this crate is the Vulkan path
//! only), work-graph scratch (D3D12-only, rejected), transform feedback,
//! VRS, windowing systems other than X11/XCB and Wayland, and
//! multisampling. Only lavapipe has been exercised; no hardware GPU was
//! available, and lavapipe has one queue family, so ownership transfers run
//! only as no-ops on the device (the planner is unit-tested).
#![deny(unsafe_code)]

pub mod error;
pub mod format;
pub mod golden;
pub mod ownership;
#[cfg(target_os = "linux")]
pub mod pulse;
pub mod ranges;
pub mod scene;
pub mod schedule;
pub mod shader;
pub mod split;
pub mod translate;
mod vk;

pub use error::VulkanError;
pub use format::Format;
pub use schedule::ScheduleError;
#[cfg(feature = "vesper-wgsl")]
pub use shader::compile_wgsl_vesper;
pub use shader::{BindingKind, CompiledShader, ShaderError, Stage, compile_wgsl};
pub use vk::*;

/// The WGSL shaders used by the examples and tests.
pub mod shaders {
    /// `vs_main`/`fs_main`: one orange triangle, no vertex buffers.
    pub const TRIANGLE: &str = include_str!("../shaders/triangle.wgsl");
    /// `main`: `dst[i] = pack4x8unorm(1 - src[i])` over a 2D texture, 8x8 groups.
    pub const INVERT: &str = include_str!("../shaders/invert.wgsl");
    /// `vs_main`/`fs_main`: a near green and a far red triangle (instances 0
    /// and 1) for depth/stencil tests.
    pub const DEPTH: &str = include_str!("../shaders/depth.wgsl");
    /// `main`: writes `0x01010101` to every word of one storage buffer.
    pub const FILL: &str = include_str!("../shaders/fill.wgsl");
}

/// Re-export of the `ash` version this crate is built against.
pub use ash;
