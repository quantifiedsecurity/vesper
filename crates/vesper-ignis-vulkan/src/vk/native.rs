//! Native visibility and lighting. The graph places this secondary buffer
//! between culling and color export. All private owners live for the slot.
mod acceleration;
mod heap;
mod pipeline;

use super::{Device, FrameResources, GpuBuffer, GpuTexture, TextureInfo};
use crate::Format;
use crate::scene::{Compiler, LANES, SceneConfig, TILE_COLUMNS, VISIBLE_COLUMN, WORLD_X_COLUMN};
use crate::{ShaderError, VulkanError};
use ash::{ext, khr, vk};
use vesper_ignis::{BufferHandle, PassId, TextureHandle};
use vesper_ignis_shader::Targets;

const EXPAND: &str = "expand";
const MESH: &str = "meshMain";
const FRAGMENT: &str = "illuminate";
const COVER: &str = "cover";
const RESOLVE: &str = "resolveLight";
const THREADS: u32 = 64;
const CORNERS: u32 = 3;
const VERTEX_BYTES: u64 = size_of::<[f32; 4]>() as u64;
const PAIR_BYTES: u64 = size_of::<[u32; 2]>() as u64;
const INACTIVE: [u32; 2] = [u32::MAX, 0];
const BACKGROUND: [f32; 4] = [0.02, 0.04, 0.08, 1.0];
const ADDRESS: vk::BufferUsageFlags = vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS;
const INPUT: vk::BufferUsageFlags =
    vk::BufferUsageFlags::ACCELERATION_STRUCTURE_BUILD_INPUT_READ_ONLY_KHR;
const DESCRIPTORS: vk::BufferUsageFlags = vk::BufferUsageFlags::RESOURCE_DESCRIPTOR_BUFFER_EXT;

pub(crate) struct Shaders {
    expand: Vec<u32>,
    mesh: Vec<u32>,
    fragment: Vec<u32>,
    local: Option<(Vec<u32>, Vec<u32>)>,
}

impl Shaders {
    pub(crate) fn compile(
        device: &Device,
        compiler: &Compiler,
        config: SceneConfig,
    ) -> Result<Self, VulkanError> {
        let features = device.info().native;
        if !(features.mesh_shader
            && features.ray_query
            && (features.descriptor_buffer || features.descriptor_heap))
        {
            return Err(VulkanError::Unsupported(
                "native mesh shaders, ray queries and descriptor heaps or buffers",
            ));
        }
        let mut mesh = vk::PhysicalDeviceMeshShaderPropertiesEXT::default();
        let mut acc = vk::PhysicalDeviceAccelerationStructurePropertiesKHR::default();
        let mut properties = vk::PhysicalDeviceProperties2::default()
            .push_next(&mut mesh)
            .push_next(&mut acc);
        let inner = &device.inner;
        // SAFETY: both extensions were queried during device creation.
        unsafe {
            inner
                .instance
                .get_physical_device_properties2(inner.physical, &mut properties);
        }
        if config.max_triangles > mesh.max_mesh_work_group_total_count
            || config.max_triangles > mesh.max_mesh_work_group_count[0]
            || u64::from(config.max_triangles) > acc.max_primitive_count
            || mesh.max_mesh_output_vertices < CORNERS
        {
            return Err(VulkanError::Limit("native mesh capacity"));
        }
        Self::emit(
            compiler,
            features.descriptor_heap,
            features.local_read && !features.descriptor_heap,
        )
    }

    fn emit(compiler: &Compiler, heap: bool, local: bool) -> Result<Self, VulkanError> {
        let y = WORLD_X_COLUMN + 1;
        let z = y + 1;
        let source = format!(
            concat!(
                "#define LANES {}\n#define COLUMNS {}\n#define BLOCK {}\n",
                "#define WORLD_X {}\n#define WORLD_Y {}\n#define WORLD_Z {}\n#define VISIBLE {}\n#define LOCAL_LIGHTING {}\n#define HEAP {}\n{}"
            ),
            LANES,
            TILE_COLUMNS,
            THREADS,
            WORLD_X_COLUMN,
            y,
            z,
            VISIBLE_COLUMN,
            u8::from(local),
            u8::from(heap),
            include_str!("../../shaders/scene/native.slang")
        );
        let error =
            |e: vesper_ignis_shader::Error| VulkanError::Shader(ShaderError::Emit(e.to_string()));
        let mut entries = vec![EXPAND, MESH, FRAGMENT];
        if local {
            entries.extend([COVER, RESOLVE]);
        }
        let target = if heap {
            Targets::VulkanHeap
        } else {
            Targets::Vulkan
        };
        let bundle = compiler.compile(&source, &entries, target).map_err(error)?;
        Ok(Self {
            local: if local {
                Some((
                    bundle.spirv(COVER).map_err(error)?,
                    bundle.spirv(RESOLVE).map_err(error)?,
                ))
            } else {
                None
            },
            expand: bundle.spirv(EXPAND).map_err(error)?,
            mesh: bundle.spirv(MESH).map_err(error)?,
            fragment: bundle.spirv(FRAGMENT).map_err(error)?,
        })
    }
}

pub(crate) struct Setup<'a> {
    pub pass: PassId,
    pub shaders: &'a Shaders,
    pub config: SceneConfig,
    pub tiles: BufferHandle,
    pub triangles: BufferHandle,
    pub output: TextureHandle,
}

pub(crate) struct Pass {
    pub pass: PassId,
    pub command: vk::CommandBuffer,
    device: Device,
    count: u32,
    depth: Option<GpuTexture>,
    material: Option<GpuTexture>,
    lighting: Option<vk::Pipeline>,
    pairs: Option<GpuBuffer>,
    buffers: Vec<GpuBuffer>,
    acceleration: khr::acceleration_structure::Device,
    structures: Vec<vk::AccelerationStructureKHR>,
    set: vk::DescriptorSetLayout,
    layout: vk::PipelineLayout,
    modules: Vec<vk::ShaderModule>,
    pipelines: Vec<vk::Pipeline>,
}

impl Drop for Pass {
    fn drop(&mut self) {
        // SAFETY: setup failed before submission or the owning replay has
        // retired. An uncertain replay quarantines this whole object.
        unsafe {
            let d = &self.device.inner.device;
            for p in self.pipelines.drain(..) {
                d.destroy_pipeline(p, None);
            }
            for m in self.modules.drain(..) {
                d.destroy_shader_module(m, None);
            }
            d.destroy_pipeline_layout(self.layout, None);
            d.destroy_descriptor_set_layout(self.set, None);
            for a in self.structures.drain(..).rev() {
                self.acceleration.destroy_acceleration_structure(a, None);
            }
        }
        for b in self.buffers.drain(..).chain(self.pairs.take()) {
            b.destroy();
        }
        for t in self.depth.take().into_iter().chain(self.material.take()) {
            t.destroy();
        }
    }
}

#[derive(Clone, Copy)]
struct Region {
    address: vk::DeviceAddress,
    size: u64,
}

impl Pass {
    fn region(&self, buffer: &GpuBuffer) -> Region {
        let info = vk::BufferDeviceAddressInfo::default().buffer(buffer.buffer);
        // SAFETY: setup allocates each of these buffers with address support.
        let address = unsafe { self.device.inner.device.get_buffer_device_address(&info) };
        Region {
            address,
            size: buffer.size(),
        }
    }

    fn allocate(&mut self, size: u64, usage: vk::BufferUsageFlags) -> Result<Region, VulkanError> {
        let buffer = self.device.buffer_with(size, usage | ADDRESS)?;
        let region = self.region(&buffer);
        self.buffers.push(buffer);
        Ok(region)
    }

    pub(crate) fn upload(&mut self, ranges: &[std::ops::Range<u32>]) -> Result<(), VulkanError> {
        let buffer = self.pairs.as_mut().expect("native primitive table");
        let mut iter = ranges
            .iter()
            .enumerate()
            .flat_map(|(i, range)| range.clone().map(move |triangle| [i as u32, triangle]));
        for index in 0..self.count {
            let words = iter.next().unwrap_or(INACTIVE).map(u32::to_le_bytes);
            buffer.write(u64::from(index) * PAIR_BYTES, words.as_flattened())?;
        }
        if iter.next().is_some() {
            return Err(VulkanError::Limit("native primitives"));
        }
        Ok(())
    }

    fn memory_barrier(
        &self,
        src: vk::PipelineStageFlags2,
        writes: vk::AccessFlags2,
        dst: vk::PipelineStageFlags2,
        reads: vk::AccessFlags2,
    ) {
        let barriers = [vk::MemoryBarrier2::default()
            .src_stage_mask(src)
            .src_access_mask(writes)
            .dst_stage_mask(dst)
            .dst_access_mask(reads)];
        let info = vk::DependencyInfo::default().memory_barriers(&barriers);
        // SAFETY: this call is outside rendering on the private command buffer.
        unsafe {
            self.device
                .inner
                .device
                .cmd_pipeline_barrier2(self.command, &info);
        }
    }
}

impl Setup<'_> {
    pub(crate) fn record(
        self,
        device: &Device,
        r: &FrameResources,
        pool: vk::CommandPool,
    ) -> Result<Pass, VulkanError> {
        let inner = &device.inner;
        let d = &inner.device;
        let count = self.config.max_triangles;
        let extent = vk::Extent2D {
            width: self.config.width,
            height: self.config.height,
        };
        let allocate = vk::CommandBufferAllocateInfo::default()
            .command_pool(pool)
            .level(vk::CommandBufferLevel::SECONDARY)
            .command_buffer_count(1);
        // SAFETY: this slot exclusively owns the command pool.
        let command = inner.check("vkAllocateCommandBuffers", unsafe {
            d.allocate_command_buffers(&allocate)
        })?[0];
        let mut pass = Pass {
            pass: self.pass,
            command,
            device: device.clone(),
            count,
            depth: None,
            lighting: None,
            material: None,
            pairs: None,
            buffers: Vec::new(),
            structures: Vec::new(),
            modules: Vec::new(),
            pipelines: Vec::new(),
            acceleration: khr::acceleration_structure::Device::new(&inner.instance, d),
            set: vk::DescriptorSetLayout::null(),
            layout: vk::PipelineLayout::null(),
        };
        pass.depth = Some(device.create_texture(
            TextureInfo::new(extent.width, extent.height).with_format(Format::Depth32Float),
        )?);
        if self.shaders.local.is_some() {
            pass.material = Some(device.texture_with(
                TextureInfo::new(extent.width, extent.height).with_format(Format::Rgba16Float),
                vk::ImageUsageFlags::INPUT_ATTACHMENT,
            )?);
        }
        pass.pairs = Some(device.buffer_with(u64::from(count) * PAIR_BYTES, ADDRESS)?);
        let vertices =
            pass.allocate(u64::from(count) * u64::from(CORNERS) * VERTEX_BYTES, INPUT)?;
        let source = |handle: BufferHandle| {
            r.buffer(handle)
                .ok_or(VulkanError::UnboundResource(handle.into()))
        };
        let regions = [
            pass.region(source(self.tiles)?),
            pass.region(source(self.triangles)?),
            pass.region(pass.pairs.as_ref().unwrap()),
            vertices,
        ];
        let color = r
            .texture(self.output)
            .ok_or(VulkanError::UnboundResource(self.output.into()))?;
        let inheritance = vk::CommandBufferInheritanceInfo::default();
        let begin = vk::CommandBufferBeginInfo::default().inheritance_info(&inheritance);
        // SAFETY: fresh secondary, with rendering begun and ended in this buffer.
        inner.check("vkBeginCommandBuffer", unsafe {
            d.begin_command_buffer(command, &begin)
        })?;
        let (compute, graphics) = pass.create_pipelines(extent, self.shaders)?;
        let scene = pass.prepare_acceleration(vertices.address)?;
        if device.info().native.descriptor_heap {
            pass.bind_heap(&regions, scene.address)?;
        } else {
            pass.bind_table(&regions, scene.address)?;
        }
        // SAFETY: the compute module writes all vertices, with a guard on the last workgroup.
        unsafe {
            d.cmd_bind_pipeline(command, vk::PipelineBindPoint::COMPUTE, compute);
            d.cmd_dispatch(command, count.div_ceil(THREADS), 1, 1);
        }
        pass.build(&scene);
        pass.draw(extent, color.view, graphics);
        // SAFETY: all rendering scopes have ended.
        inner.check("vkEndCommandBuffer", unsafe {
            d.end_command_buffer(command)
        })?;
        Ok(pass)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn emit_heap_shaders_without_heap_hardware() {
        if std::env::var_os("VESPER_IGNIS_SLANG_WASM").is_none() {
            return;
        }
        let compiler = Compiler::from_env().unwrap();
        let shaders = Shaders::emit(&compiler, true, false).unwrap();
        let extension = b"SPV_EXT_descriptor_heap";
        for words in [shaders.expand, shaders.mesh, shaders.fragment] {
            let bytes: Vec<u8> = words.into_iter().flat_map(u32::to_le_bytes).collect();
            assert!(bytes.windows(extension.len()).any(|v| v == extension));
        }
    }
}
