//! The only module that calls Vulkan (through `ash`), and the only one where
//! `unsafe` is allowed.
#![allow(unsafe_code)]

mod backend;
pub(crate) use backend::Replay;
mod device;
#[cfg(target_os = "linux")]
mod dma_buf;
#[cfg(target_os = "linux")]
pub use dma_buf::DmaBufFrame;
mod gdeflate;
pub use gdeflate::CompressedPage;
mod host_copy;
mod kernel;
mod material;
pub use material::MaterialTile;
pub(crate) mod native;
#[cfg(target_os = "linux")]
mod present;
#[cfg(unix)]
mod syncfd;

pub use backend::{
    Bind, ColorTarget, DepthTarget, FrameParts, FrameResources, MAX_FRAME_OBJECTS,
    MAX_PENDING_SIGNALS, NoScratch, PassWork, PipelineId, SubmitStats, VulkanBackend,
};
pub use device::{
    CommandAllocator, Device, DeviceConfig, DeviceInfo, GpuBuffer, GpuTexture, GraphicsDesc,
    NativeFeatures, Pipeline, Sharing, StencilDesc, TextureInfo, Validation, ValidationMessage,
    leaked_owners,
};
#[cfg(target_os = "linux")]
pub use present::{Swapchain, SwapchainDesc, XcbWindow};
#[cfg(unix)]
pub use syncfd::{CloseError, SyncFd, SyncFdExporter, SyncFdKind, SyncFdMode};
