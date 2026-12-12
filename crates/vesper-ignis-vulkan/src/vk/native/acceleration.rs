use super::*;
use vk::{AccessFlags2 as Access, PipelineStageFlags2 as Stage};

const ALL_RAYS: u8 = 0xff;
const IDENTITY: [f32; 12] = [1., 0., 0., 0., 0., 1., 0., 0., 0., 0., 1., 0.];

struct Build {
    geometry: vk::AccelerationStructureGeometryKHR<'static>,
    kind: vk::AccelerationStructureTypeKHR,
    count: u32,
    handle: vk::AccelerationStructureKHR,
    scratch: vk::DeviceAddress,
    address: vk::DeviceAddress,
}

pub(super) struct SceneBuild {
    bottom: Build,
    top: Build,
    pub(super) address: vk::DeviceAddress,
}

impl Pass {
    fn prepare_build(
        &mut self,
        geometry: vk::AccelerationStructureGeometryKHR<'static>,
        kind: vk::AccelerationStructureTypeKHR,
        count: u32,
        alignment: u64,
    ) -> Result<Build, VulkanError> {
        let geometries = [geometry];
        let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
            .ty(kind)
            .geometries(&geometries)
            .mode(vk::BuildAccelerationStructureModeKHR::BUILD);
        let mut sizes = vk::AccelerationStructureBuildSizesInfoKHR::default();
        // SAFETY: exactly one max-primitive count per geometry.
        unsafe {
            self.acceleration.get_acceleration_structure_build_sizes(
                vk::AccelerationStructureBuildTypeKHR::DEVICE,
                &info,
                &[count],
                &mut sizes,
            );
        }
        let scratch = self
            .allocate(
                sizes.build_scratch_size + alignment - 1,
                vk::BufferUsageFlags::STORAGE_BUFFER,
            )?
            .address
            .next_multiple_of(alignment);
        self.allocate(
            sizes.acceleration_structure_size,
            vk::BufferUsageFlags::ACCELERATION_STRUCTURE_STORAGE_KHR,
        )?;
        let storage = self.buffers.last().unwrap();
        let create = vk::AccelerationStructureCreateInfoKHR::default()
            .ty(kind)
            .buffer(storage.buffer)
            .size(sizes.acceleration_structure_size);
        // SAFETY: the backing buffer is bound, aligned and kept until after destruction.
        let handle = self
            .device
            .inner
            .check("vkCreateAccelerationStructureKHR", unsafe {
                self.acceleration
                    .create_acceleration_structure(&create, None)
            })?;
        self.structures.push(handle);
        let query =
            vk::AccelerationStructureDeviceAddressInfoKHR::default().acceleration_structure(handle);
        // SAFETY: the address remains valid for the lifetime of this structure.
        let address = unsafe {
            self.acceleration
                .get_acceleration_structure_device_address(&query)
        };
        Ok(Build {
            geometry,
            kind,
            count,
            handle,
            scratch,
            address,
        })
    }

    pub(super) fn prepare_acceleration(
        &mut self,
        vertices: vk::DeviceAddress,
    ) -> Result<SceneBuild, VulkanError> {
        let inner = &self.device.inner;
        let mut properties = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
        let mut chain = vk::PhysicalDeviceProperties2::default().push_next(&mut properties);
        // SAFETY: device and instance belong together.
        unsafe {
            inner
                .instance
                .get_physical_device_properties2(inner.physical, &mut chain);
        }
        let alignment = u64::from(properties.min_acceleration_structure_scratch_offset_alignment);
        let triangles = vk::AccelerationStructureGeometryTrianglesDataKHR::default()
            .vertex_data(vk::DeviceOrHostAddressConstKHR {
                device_address: vertices,
            })
            .vertex_format(vk::Format::R32G32B32_SFLOAT)
            .vertex_stride(VERTEX_BYTES)
            .max_vertex(self.count * CORNERS - 1)
            .index_type(vk::IndexType::NONE_KHR);
        let geometry = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::TRIANGLES)
            .flags(vk::GeometryFlagsKHR::OPAQUE)
            .geometry(vk::AccelerationStructureGeometryDataKHR { triangles });
        let bottom = self.prepare_build(
            geometry,
            vk::AccelerationStructureTypeKHR::BOTTOM_LEVEL,
            self.count,
            alignment,
        )?;
        let instance = vk::AccelerationStructureInstanceKHR {
            transform: vk::TransformMatrixKHR { matrix: IDENTITY },
            instance_custom_index_and_mask: vk::Packed24_8::new(0, ALL_RAYS),
            instance_shader_binding_table_record_offset_and_flags: vk::Packed24_8::new(0, 0),
            acceleration_structure_reference: vk::AccelerationStructureReferenceKHR {
                device_handle: bottom.address,
            },
        };
        // SAFETY: VkAccelerationStructureInstanceKHR's fixed ABI consists of the
        // initialized matrix, two packed words and one u64, with no padding.
        let bytes = unsafe {
            std::slice::from_raw_parts(
                std::ptr::from_ref(&instance).cast::<u8>(),
                size_of_val(&instance),
            )
        };
        let table = self.allocate(bytes.len() as u64, INPUT)?;
        self.buffers.last_mut().unwrap().write(0, bytes)?;
        let instances = vk::AccelerationStructureGeometryInstancesDataKHR::default().data(
            vk::DeviceOrHostAddressConstKHR {
                device_address: table.address,
            },
        );
        let geometry = vk::AccelerationStructureGeometryKHR::default()
            .geometry_type(vk::GeometryTypeKHR::INSTANCES)
            .geometry(vk::AccelerationStructureGeometryDataKHR { instances });
        let top = self.prepare_build(
            geometry,
            vk::AccelerationStructureTypeKHR::TOP_LEVEL,
            1,
            alignment,
        )?;
        Ok(SceneBuild {
            address: top.address,
            top,
            bottom,
        })
    }

    pub(super) fn build(&self, scene: &SceneBuild) {
        let build = Stage::ACCELERATION_STRUCTURE_BUILD_KHR;
        let trace = Stage::FRAGMENT_SHADER;
        self.memory_barrier(
            Stage::COMPUTE_SHADER,
            Access::SHADER_STORAGE_WRITE,
            build | Stage::MESH_SHADER_EXT,
            Access::SHADER_READ,
        );
        for (b, consumer) in [(&scene.bottom, build), (&scene.top, trace)] {
            let geometries = [b.geometry];
            let info = vk::AccelerationStructureBuildGeometryInfoKHR::default()
                .ty(b.kind)
                .geometries(&geometries)
                .mode(vk::BuildAccelerationStructureModeKHR::BUILD)
                .dst_acceleration_structure(b.handle)
                .scratch_data(vk::DeviceOrHostAddressKHR {
                    device_address: b.scratch,
                });
            let range =
                vk::AccelerationStructureBuildRangeInfoKHR::default().primitive_count(b.count);
            // SAFETY: these match the capacity and geometry used for the size query.
            unsafe {
                self.acceleration.cmd_build_acceleration_structures(
                    self.command,
                    &[info],
                    &[&[range]],
                );
            }
            self.memory_barrier(
                build,
                Access::ACCELERATION_STRUCTURE_WRITE_KHR,
                consumer | trace,
                Access::ACCELERATION_STRUCTURE_READ_KHR,
            );
        }
    }
}
