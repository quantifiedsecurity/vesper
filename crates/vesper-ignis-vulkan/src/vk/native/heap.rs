//! Vulkan 1.4 heap ABI. Only this extension uses headers newer than ash.
//! Both crates expose repr(C) Vulkan structs. Device and command-buffer
//! handles are converted through their public raw-handle APIs.
use super::{Pass, Region, VulkanError, pipeline::TABLE_BUFFERS};
use ash::vk::{self, Handle as _};
use vulkanalia_sys::{self as raw, Handle as _};

// Match the Slang guest's heap128 profile. Vulkan buffer descriptor sizes
// and alignments are powers of two no greater than this maximum.
const STRIDE: u64 = 128;
const SLOTS: usize = TABLE_BUFFERS + 1;
const ROOT_BYTES: usize = size_of::<[u32; SLOTS]>();
const USAGE: vk::BufferUsageFlags =
    vk::BufferUsageFlags::from_raw(raw::BufferUsageFlags::DESCRIPTOR_HEAP_EXT.bits());

pub(super) fn pipeline_flag() -> vk::PipelineCreateFlags2CreateInfoKHR<'static> {
    vk::PipelineCreateFlags2CreateInfoKHR::default().flags(vk::PipelineCreateFlags2KHR::from_raw(
        raw::PipelineCreateFlags2::DESCRIPTOR_HEAP_EXT.bits(),
    ))
}

impl Pass {
    pub(super) fn bind_heap(
        &mut self,
        buffers: &[Region; TABLE_BUFFERS],
        world: u64,
    ) -> Result<(), VulkanError> {
        let inner = self.device.inner.clone();
        let mut props = raw::PhysicalDeviceDescriptorHeapPropertiesEXT::default();
        let mut chain = vk::PhysicalDeviceProperties2 {
            p_next: std::ptr::from_mut(&mut props).cast(),
            ..Default::default()
        };
        // SAFETY: this method only runs when the heap extension is enabled.
        unsafe {
            inner
                .instance
                .get_physical_device_properties2(inner.physical, &mut chain);
        }
        if props.buffer_descriptor_size > STRIDE
            || props.buffer_descriptor_size == 0
            || props.max_push_data_size < ROOT_BYTES as u64
            || !props.resource_heap_alignment.is_power_of_two()
        {
            return Err(VulkanError::Unsupported("descriptor heap geometry"));
        }
        let align = props.resource_heap_alignment.max(STRIDE);
        let limit = VulkanError::Limit("descriptor heap range");
        let reserved = (SLOTS as u64 * STRIDE)
            .checked_next_multiple_of(align)
            .ok_or_else(|| limit.clone())?;
        let size = reserved
            .checked_add(props.min_resource_heap_reserved_range)
            .and_then(|n| n.checked_next_multiple_of(align))
            .filter(|n| *n <= props.max_resource_heap_size)
            .ok_or(limit)?;
        let region = self.allocate(size, USAGE)?;
        if !region.address.is_multiple_of(align) {
            return Err(VulkanError::Unsupported("descriptor heap alignment"));
        }
        let device = inner.device.handle();
        let load = |name: &std::ffi::CStr| {
            // SAFETY: the extension and device are live, names are static.
            unsafe { inner.instance.get_device_proc_addr(device, name.as_ptr()) }
                .ok_or(VulkanError::Unsupported("descriptor heap entry point"))
        };
        // SAFETY: these are the exact PFN declarations for the named commands.
        let (write, bind, push): (
            raw::PFN_vkWriteResourceDescriptorsEXT,
            raw::PFN_vkCmdBindResourceHeapEXT,
            raw::PFN_vkCmdPushDataEXT,
        ) = unsafe {
            (
                std::mem::transmute::<
                    unsafe extern "system" fn(),
                    raw::PFN_vkWriteResourceDescriptorsEXT,
                >(load(c"vkWriteResourceDescriptorsEXT")?),
                std::mem::transmute::<unsafe extern "system" fn(), raw::PFN_vkCmdBindResourceHeapEXT>(
                    load(c"vkCmdBindResourceHeapEXT")?,
                ),
                std::mem::transmute::<unsafe extern "system" fn(), raw::PFN_vkCmdPushDataEXT>(
                    load(c"vkCmdPushDataEXT")?,
                ),
            )
        };
        let ranges: [_; SLOTS] = std::array::from_fn(|i| {
            let range = buffers.get(i).copied().unwrap_or(Region {
                address: world,
                size: 0,
            });
            raw::DeviceAddressRangeEXT {
                address: range.address,
                size: range.size,
            }
        });
        let descriptors: [_; SLOTS] = std::array::from_fn(|i| raw::ResourceDescriptorInfoEXT {
            type_: if i < TABLE_BUFFERS {
                raw::DescriptorType::STORAGE_BUFFER
            } else {
                raw::DescriptorType::ACCELERATION_STRUCTURE_KHR
            },
            data: raw::ResourceDescriptorDataEXT {
                address_range: &ranges[i],
            },
            ..Default::default()
        });
        #[repr(align(128))]
        struct Staging([u8; SLOTS * STRIDE as usize]);
        let mut staging = Staging([0; SLOTS * STRIDE as usize]);
        let destinations: Vec<_> = staging
            .0
            .as_chunks_mut::<{ STRIDE as usize }>()
            .0
            .iter_mut()
            .map(|bytes| raw::HostAddressRangeEXT {
                address: bytes.as_mut_ptr().cast(),
                size: props.buffer_descriptor_size as usize,
            })
            .collect();
        // SAFETY: the arrays have the same length, pointers are stable and
        // each writable aligned slice covers exactly one resource descriptor.
        let result = unsafe {
            write(
                raw::Device::from_raw(device.as_raw() as usize),
                SLOTS as u32,
                descriptors.as_ptr(),
                destinations.as_ptr(),
            )
        };
        if result != raw::Result::SUCCESS {
            return inner.check(
                "vkWriteResourceDescriptorsEXT",
                Err(vk::Result::from_raw(result.as_raw())),
            );
        }
        self.buffers.last_mut().unwrap().write(0, &staging.0)?;
        let info = raw::BindHeapInfoEXT {
            heap_range: raw::DeviceAddressRangeEXT {
                address: region.address,
                size,
            },
            reserved_range_offset: reserved,
            reserved_range_size: size - reserved,
            ..Default::default()
        };
        let slots: [u32; SLOTS] = std::array::from_fn(|i| i as u32);
        let data = raw::PushDataInfoEXT {
            data: raw::HostAddressRangeConstEXT {
                address: slots.as_ptr().cast(),
                size: ROOT_BYTES,
            },
            ..Default::default()
        };
        let cb = raw::CommandBuffer::from_raw(self.command.as_raw() as usize);
        // SAFETY: the command buffer is recording, owns its bindings and
        // copies push data immediately. The heap is retained with this slot.
        unsafe {
            bind(cb, &info);
            push(cb, &data);
        }
        Ok(())
    }
}
