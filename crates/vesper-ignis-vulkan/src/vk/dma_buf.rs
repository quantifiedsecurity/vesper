//! One-shot display handoff. The file descriptor keeps the external
//! allocation alive after dropping the Vulkan frame, without aliasing a
//! future frame slot or requiring a compositor release fence for reuse.
use super::{Device, GpuTexture, TextureInfo, device::DMA_BUF};
use crate::VulkanError;
use ash::{khr, vk};
use std::os::fd::{FromRawFd, OwnedFd};

/// Single-plane opaque RGBA8. The modifier is DRM_FORMAT_MOD_LINEAR.
#[derive(Debug)]
pub struct DmaBufFrame {
    pub fd: OwnedFd,
    pub width: u32,
    pub height: u32,
    pub offset: u32,
    pub stride: u32,
}

impl DmaBufFrame {
    /// DRM_FORMAT_ABGR8888, little-endian RGBA bytes.
    pub const FOURCC: u32 = u32::from_le_bytes(*b"AB24");
    pub const MODIFIER: u64 = 0;
}

impl Device {
    pub(crate) fn dma_texture(
        &self,
        desc: TextureInfo,
        mesh: bool,
    ) -> Result<GpuTexture, VulkanError> {
        let unsupported = VulkanError::Unsupported("linear RGBA8 DMA-BUF export");
        if !self.info().native.dma_buf {
            return Err(unsupported);
        }
        let usage = vk::ImageUsageFlags::TRANSFER_SRC
            | if mesh {
                vk::ImageUsageFlags::COLOR_ATTACHMENT
            } else {
                vk::ImageUsageFlags::STORAGE
            };
        let mut external =
            vk::PhysicalDeviceExternalImageFormatInfo::default().handle_type(DMA_BUF);
        let query = vk::PhysicalDeviceImageFormatInfo2::default()
            .format(desc.format.vk())
            .ty(vk::ImageType::TYPE_2D)
            .tiling(vk::ImageTiling::LINEAR)
            .usage(usage)
            .push_next(&mut external);
        let mut export = vk::ExternalImageFormatProperties::default();
        let mut props = vk::ImageFormatProperties2::default().push_next(&mut export);
        let inner = &self.inner;
        // SAFETY: query the exact handle type, layout, format and usage before allocating.
        let result = unsafe {
            inner.instance.get_physical_device_image_format_properties2(
                inner.physical,
                &query,
                &mut props,
            )
        };
        if result == Err(vk::Result::ERROR_FORMAT_NOT_SUPPORTED) {
            return Err(unsupported);
        }
        inner.check("vkGetPhysicalDeviceImageFormatProperties2", result)?;
        let extent = props.image_format_properties.max_extent;
        if extent.width < desc.width
            || extent.height < desc.height
            || !export
                .external_memory_properties
                .external_memory_features
                .contains(vk::ExternalMemoryFeatureFlags::EXPORTABLE)
        {
            return Err(unsupported);
        }
        self.allocate_texture(desc, usage, true)
    }
}

type Object = *mut std::ffi::c_void;
type Set = unsafe extern "C" fn(Object, u32);
type SetPlane = unsafe extern "C" fn(Object, u32, u32);
type SetObject = unsafe extern "C" fn(Object, Object);
type Build =
    unsafe extern "C" fn(Object, unsafe extern "C" fn(Object), Object, *mut Object) -> Object;

unsafe extern "C" fn close_plane(data: Object) {
    // SAFETY: the builder receives a single Box<OwnedFd> on success.
    drop(unsafe { Box::from_raw(data.cast::<OwnedFd>()) });
}

impl DmaBufFrame {
    /// Transfer the image into an Aura host's GtkPicture (GTK 4.14+).
    /// On failure the widget keeps its previous paintable. GTK releases
    /// the file descriptor even if the widget outlives the Vulkan device.
    ///
    /// # Safety
    /// Call on the GTK main thread with a live GtkPicture from the process's
    /// libgtk-4.so.1. GTK and this library must outlive the resulting texture.
    pub unsafe fn set_picture(self, picture: Object) -> Result<(), VulkanError> {
        use std::os::fd::AsRawFd;
        const PLANE: u32 = 0;
        const GTK: &str = "libgtk-4.so.1";
        if picture.is_null() || self.width == 0 || self.height == 0 || self.stride == 0 {
            return Err(VulkanError::InvalidDesc("DMA-BUF picture"));
        }
        let error = |e: libloading::Error| VulkanError::Io(e.to_string());
        // SAFETY: the caller already owns a live GTK runtime. Look up all
        // symbols before creating a GObject or transferring the plane.
        unsafe {
            let gtk = libloading::Library::new(GTK).map_err(error)?;
            let new = gtk
                .get::<unsafe extern "C" fn() -> Object>(b"gdk_dmabuf_texture_builder_new")
                .map_err(error)?;
            let unref = gtk
                .get::<unsafe extern "C" fn(Object)>(b"g_object_unref")
                .map_err(error)?;
            let display = gtk
                .get::<unsafe extern "C" fn(Object) -> Object>(b"gtk_widget_get_display")
                .map_err(error)?;
            let set_display = gtk
                .get::<SetObject>(b"gdk_dmabuf_texture_builder_set_display")
                .map_err(error)?;
            let width = gtk
                .get::<Set>(b"gdk_dmabuf_texture_builder_set_width")
                .map_err(error)?;
            let height = gtk
                .get::<Set>(b"gdk_dmabuf_texture_builder_set_height")
                .map_err(error)?;
            let format = gtk
                .get::<Set>(b"gdk_dmabuf_texture_builder_set_fourcc")
                .map_err(error)?;
            let modifier = gtk
                .get::<unsafe extern "C" fn(Object, u64)>(
                    b"gdk_dmabuf_texture_builder_set_modifier",
                )
                .map_err(error)?;
            let planes = gtk
                .get::<Set>(b"gdk_dmabuf_texture_builder_set_n_planes")
                .map_err(error)?;
            let fd = gtk
                .get::<unsafe extern "C" fn(Object, u32, i32)>(b"gdk_dmabuf_texture_builder_set_fd")
                .map_err(error)?;
            let stride = gtk
                .get::<SetPlane>(b"gdk_dmabuf_texture_builder_set_stride")
                .map_err(error)?;
            let offset = gtk
                .get::<SetPlane>(b"gdk_dmabuf_texture_builder_set_offset")
                .map_err(error)?;
            let build = gtk
                .get::<Build>(b"gdk_dmabuf_texture_builder_build")
                .map_err(error)?;
            let paint = gtk
                .get::<SetObject>(b"gtk_picture_set_paintable")
                .map_err(error)?;
            // GTK treats zero as an unset plane, unlike the kernel.
            let plane = if self.fd.as_raw_fd() == 0 {
                self.fd
                    .try_clone()
                    .map_err(|e| VulkanError::Io(e.to_string()))?
            } else {
                self.fd
            };
            let builder = new();
            if builder.is_null() {
                return Err(VulkanError::Unsupported("GDK DMA-BUF builder"));
            }
            set_display(builder, display(picture));
            width(builder, self.width);
            height(builder, self.height);
            format(builder, Self::FOURCC);
            modifier(builder, Self::MODIFIER);
            planes(builder, 1);
            fd(builder, PLANE, plane.as_raw_fd());
            stride(builder, PLANE, self.stride);
            offset(builder, PLANE, self.offset);
            let data = Box::into_raw(Box::new(plane)).cast();
            let texture = build(builder, close_plane, data, std::ptr::null_mut());
            unref(builder);
            if texture.is_null() {
                close_plane(data);
                return Err(VulkanError::Unsupported("display DMA-BUF import"));
            }
            paint(picture, texture);
            unref(texture);
        }
        Ok(())
    }
}

impl GpuTexture {
    pub(crate) fn export_retired(&self) -> Result<DmaBufFrame, VulkanError> {
        if !self.export {
            return Err(VulkanError::InvalidDesc("private image"));
        }
        let inner = &self.inner;
        let api = khr::external_memory_fd::Device::new(&inner.instance, &inner.device);
        let info = vk::MemoryGetFdInfoKHR::default()
            .handle_type(DMA_BUF)
            .memory(self.memory);
        let plane = vk::ImageSubresource::default().aspect_mask(vk::ImageAspectFlags::COLOR);
        // SAFETY: linear image, one color plane. The release to FOREIGN
        // has completed before this call. The returned fd is caller-owned.
        let layout = unsafe { inner.device.get_image_subresource_layout(self.image, plane) };
        let raw = inner.check("vkGetMemoryFdKHR", unsafe { api.get_memory_fd(&info) })?;
        if raw < 0 {
            return Err(VulkanError::Unsupported("invalid DMA-BUF handle"));
        }
        // SAFETY: successful vkGetMemoryFdKHR transfers one descriptor.
        let fd = unsafe { OwnedFd::from_raw_fd(raw) };
        let word = |v| u32::try_from(v).map_err(|_| VulkanError::Limit("DMA-BUF plane layout"));
        Ok(DmaBufFrame {
            fd,
            width: self.info().width,
            height: self.info().height,
            stride: word(layout.row_pitch)?,
            offset: word(layout.offset)?,
        })
    }
}
