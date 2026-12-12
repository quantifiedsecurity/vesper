//! Direct RGBA8 uploads and downloads without an intermediate Vulkan buffer.
//! GENERAL is a required source and destination layout for host image copies.
use super::{Device, GpuTexture, TextureInfo};
use crate::{Format, VulkanError};
use ash::{ext, vk};

const HOST: vk::ImageUsageFlags = vk::ImageUsageFlags::HOST_TRANSFER_EXT;
const LAYOUT: vk::ImageLayout = vk::ImageLayout::GENERAL;
const STRIDE: usize = size_of::<[u8; 4]>();

fn extent(desc: TextureInfo, bytes: usize) -> Result<vk::Extent3D, VulkanError> {
    if desc.width == 0
        || desc.height == 0
        || (desc.width as usize)
            .checked_mul(desc.height as usize)
            .and_then(|n| n.checked_mul(STRIDE))
            != Some(bytes)
    {
        return Err(VulkanError::InvalidDesc("host RGBA8 byte count"));
    }
    Ok(vk::Extent3D {
        width: desc.width,
        height: desc.height,
        depth: 1,
    })
}

fn color() -> vk::ImageSubresourceLayers {
    vk::ImageSubresourceLayers::default()
        .aspect_mask(vk::ImageAspectFlags::COLOR)
        .layer_count(1)
}

impl Device {
    pub(super) fn host_texture(&self, desc: TextureInfo) -> Result<GpuTexture, VulkanError> {
        if !self.info().native.host_image_copy {
            return Err(VulkanError::Unsupported("host image copy"));
        }
        let inner = &self.inner;
        let mut flags = vk::FormatProperties3::default();
        let mut props = vk::FormatProperties2::default().push_next(&mut flags);
        // SAFETY: the format query uses a live physical device and output chain.
        unsafe {
            inner.instance.get_physical_device_format_properties2(
                inner.physical,
                desc.format.vk(),
                &mut props,
            );
        }
        if !flags
            .optimal_tiling_features
            .contains(vk::FormatFeatureFlags2::HOST_IMAGE_TRANSFER_EXT)
        {
            return Err(VulkanError::UnsupportedFormat(desc.format));
        }
        self.texture_with(desc, HOST)
    }

    /// Copy tightly packed RGBA8 pixels directly into an optimal-tiled image.
    /// Returns an initialized, queue-independent texture in GENERAL layout.
    pub fn upload_rgba8(
        &self,
        width: u32,
        height: u32,
        pixels: &[u8],
    ) -> Result<GpuTexture, VulkanError> {
        let desc = TextureInfo::new(width, height);
        let size = extent(desc, pixels.len())?;
        let inner = &self.inner;
        let image = self.host_texture(desc)?;
        let host = ext::host_image_copy::Device::new(&inner.instance, &inner.device);
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::COLOR)
            .level_count(1)
            .layer_count(1);
        let transition = vk::HostImageLayoutTransitionInfoEXT::default()
            .image(image.image)
            .old_layout(vk::ImageLayout::UNDEFINED)
            .new_layout(LAYOUT)
            .subresource_range(range);
        let regions = [vk::MemoryToImageCopyEXT::default()
            .host_pointer(pixels.as_ptr().cast())
            .image_subresource(color())
            .image_extent(size)];
        let info = vk::CopyMemoryToImageInfoEXT::default()
            .dst_image(image.image)
            .dst_image_layout(LAYOUT)
            .regions(&regions);
        // SAFETY: newly allocated single-subresource image, no concurrent access.
        // The borrowed slice covers the complete tightly packed synchronous copy.
        let result = unsafe {
            inner
                .check(
                    "vkTransitionImageLayoutEXT",
                    host.transition_image_layout(&[transition]),
                )
                .and_then(|()| {
                    inner.check("vkCopyMemoryToImageEXT", host.copy_memory_to_image(&info))
                })
        };
        if let Err(e) = result {
            image.destroy();
            return Err(e);
        }
        image.layouts.borrow_mut()[0] = LAYOUT;
        Ok(image)
    }
}

impl GpuTexture {
    /// Synchronous readback into caller storage. Requires a retired host-copy
    /// texture in GENERAL layout, as returned by Device::upload_rgba8.
    pub fn download_rgba8(&self, pixels: &mut [u8]) -> Result<(), VulkanError> {
        if !self.usage.contains(HOST)
            || self.format() != Format::Rgba8Unorm
            || self.layout(0, 0) != Some(LAYOUT)
        {
            return Err(VulkanError::InvalidDesc(
                "host-copy RGBA8 texture in GENERAL layout",
            ));
        }
        let size = extent(self.info(), pixels.len())?;
        let inner = &self.inner;
        inner.ensure_live("vkCopyImageToMemoryEXT")?;
        let host = ext::host_image_copy::Device::new(&inner.instance, &inner.device);
        let regions = [vk::ImageToMemoryCopyEXT::default()
            .host_pointer(pixels.as_mut_ptr().cast())
            .image_subresource(color())
            .image_extent(size)];
        let info = vk::CopyImageToMemoryInfoEXT::default()
            .src_image(self.image)
            .src_image_layout(LAYOUT)
            .regions(&regions);
        // SAFETY: the live image has host transfer usage and the slice covers the entire region.
        inner.check("vkCopyImageToMemoryEXT", unsafe {
            host.copy_image_to_memory(&info)
        })
    }
}
