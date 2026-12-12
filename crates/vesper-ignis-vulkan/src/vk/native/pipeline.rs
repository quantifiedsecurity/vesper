use super::*;
use std::ffi::CString;

pub(super) const TABLE_BUFFERS: usize = 4;
const WORLD_SLOT: u32 = TABLE_BUFFERS as u32;
const INPUT_SLOT: u32 = WORLD_SLOT + 1;
const MATERIAL: vk::Format = vk::Format::R16G16B16A16_SFLOAT;
const LOCAL: vk::ImageLayout = vk::ImageLayout::RENDERING_LOCAL_READ_KHR;
const PIPELINE_FLAGS: vk::PipelineCreateFlags = vk::PipelineCreateFlags::DESCRIPTOR_BUFFER_EXT;
const DEPTH: vk::Format = vk::Format::D32_SFLOAT;
const COLOR: vk::Format = vk::Format::R8G8B8A8_UNORM;

impl Pass {
    fn module(&mut self, code: &[u32]) -> Result<vk::ShaderModule, VulkanError> {
        let inner = &self.device.inner;
        let info = vk::ShaderModuleCreateInfo::default().code(code);
        // SAFETY: the native path only compiles the embedded Slang program.
        let module = inner.check("vkCreateShaderModule", unsafe {
            inner.device.create_shader_module(&info, None)
        })?;
        self.modules.push(module);
        Ok(module)
    }

    fn own_pipeline(
        &mut self,
        result: Result<Vec<vk::Pipeline>, (Vec<vk::Pipeline>, vk::Result)>,
    ) -> Result<vk::Pipeline, VulkanError> {
        let (handles, status) = match result {
            Ok(handles) => (handles, Ok(())),
            Err((handles, e)) => (handles, Err(e)),
        };
        self.pipelines.extend(handles);
        self.device.inner.check("native pipeline", status)?;
        Ok(*self.pipelines.last().unwrap())
    }

    pub(super) fn create_pipelines(
        &mut self,
        extent: vk::Extent2D,
        code: &Shaders,
    ) -> Result<(vk::Pipeline, vk::Pipeline), VulkanError> {
        let inner = self.device.inner.clone();
        let d = &inner.device;
        let heap = self.device.info().native.descriptor_heap;
        let flags = if heap {
            vk::PipelineCreateFlags::empty()
        } else {
            PIPELINE_FLAGS
        };
        if !heap {
            let stages = vk::ShaderStageFlags::COMPUTE | vk::ShaderStageFlags::MESH_EXT;
            let mut bindings: Vec<_> = (0..WORLD_SLOT)
                .map(|i| {
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(i)
                        .descriptor_type(vk::DescriptorType::STORAGE_BUFFER)
                        .descriptor_count(1)
                        .stage_flags(stages)
                })
                .collect();
            bindings.push(
                vk::DescriptorSetLayoutBinding::default()
                    .binding(WORLD_SLOT)
                    .descriptor_type(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                    .descriptor_count(1)
                    .stage_flags(vk::ShaderStageFlags::FRAGMENT),
            );
            if code.local.is_some() {
                bindings.push(
                    vk::DescriptorSetLayoutBinding::default()
                        .binding(INPUT_SLOT)
                        .descriptor_type(vk::DescriptorType::INPUT_ATTACHMENT)
                        .descriptor_count(1)
                        .stage_flags(vk::ShaderStageFlags::FRAGMENT),
                );
            }
            let set = vk::DescriptorSetLayoutCreateInfo::default()
                .flags(vk::DescriptorSetLayoutCreateFlags::DESCRIPTOR_BUFFER_EXT)
                .bindings(&bindings);
            // SAFETY: all stages and descriptor types were enabled on this device.
            self.set = inner.check("vkCreateDescriptorSetLayout", unsafe {
                d.create_descriptor_set_layout(&set, None)
            })?;
            let sets = [self.set];
            let layout = vk::PipelineLayoutCreateInfo::default().set_layouts(&sets);
            // SAFETY: this pass owns both layouts.
            self.layout = inner.check("vkCreatePipelineLayout", unsafe {
                d.create_pipeline_layout(&layout, None)
            })?;
        }
        let expand = CString::new(EXPAND).unwrap();
        let mesh = CString::new(MESH).unwrap();
        let fragment = CString::new(FRAGMENT).unwrap();
        let stage = |kind, module| {
            vk::PipelineShaderStageCreateInfo::default()
                .stage(kind)
                .module(module)
        };
        let cs = stage(vk::ShaderStageFlags::COMPUTE, self.module(&code.expand)?).name(&expand);
        let compute = vk::ComputePipelineCreateInfo::default()
            .flags(flags)
            .stage(cs)
            .layout(self.layout);
        let mut heap_flag = super::heap::pipeline_flag();
        let compute = if heap {
            compute.push_next(&mut heap_flag)
        } else {
            compute
        };
        // SAFETY: module and source name are valid for the duration of pipeline creation.
        let compute = self.own_pipeline(unsafe {
            d.create_compute_pipelines(vk::PipelineCache::null(), &[compute], None)
        })?;
        let stages = [
            stage(vk::ShaderStageFlags::MESH_EXT, self.module(&code.mesh)?).name(&mesh),
            stage(vk::ShaderStageFlags::FRAGMENT, self.module(&code.fragment)?).name(&fragment),
        ];
        let viewports = [vk::Viewport::default()
            .width(extent.width as f32)
            .height(extent.height as f32)
            .max_depth(1.)];
        let scissors = [vk::Rect2D::default().extent(extent)];
        let viewport = vk::PipelineViewportStateCreateInfo::default()
            .viewports(&viewports)
            .scissors(&scissors);
        let raster = vk::PipelineRasterizationStateCreateInfo::default().line_width(1.);
        let samples = vk::PipelineMultisampleStateCreateInfo::default()
            .rasterization_samples(vk::SampleCountFlags::TYPE_1);
        let depth = vk::PipelineDepthStencilStateCreateInfo::default()
            .depth_test_enable(true)
            .depth_write_enable(true)
            .depth_compare_op(vk::CompareOp::LESS_OR_EQUAL);
        let write = vk::PipelineColorBlendAttachmentState::default()
            .color_write_mask(vk::ColorComponentFlags::RGBA);
        let skip = vk::PipelineColorBlendAttachmentState::default();
        let masks = [write, skip];
        let formats: &[vk::Format] = if code.local.is_some() {
            &[MATERIAL, COLOR]
        } else {
            &[COLOR]
        };
        let blend =
            vk::PipelineColorBlendStateCreateInfo::default().attachments(&masks[..formats.len()]);
        let mut rendering = vk::PipelineRenderingCreateInfo::default()
            .color_attachment_formats(formats)
            .depth_attachment_format(DEPTH);
        let pipeline = vk::GraphicsPipelineCreateInfo::default()
            .flags(flags)
            .stages(&stages)
            .viewport_state(&viewport)
            .rasterization_state(&raster)
            .multisample_state(&samples)
            .depth_stencil_state(&depth)
            .color_blend_state(&blend)
            .layout(self.layout)
            .push_next(&mut rendering);
        let mut heap_flag = super::heap::pipeline_flag();
        let pipeline = if heap {
            pipeline.push_next(&mut heap_flag)
        } else {
            pipeline
        };
        // SAFETY: mesh shading has no vertex/input-assembly state. The dynamic
        // rendering attachment formats match the color and depth views.
        let graphics = self.own_pipeline(unsafe {
            d.create_graphics_pipelines(vk::PipelineCache::null(), &[pipeline], None)
        })?;
        if let Some((vertex, light)) = &code.local {
            let cover = CString::new(COVER).unwrap();
            let resolve = CString::new(RESOLVE).unwrap();
            let stages = [
                stage(vk::ShaderStageFlags::VERTEX, self.module(vertex)?).name(&cover),
                stage(vk::ShaderStageFlags::FRAGMENT, self.module(light)?).name(&resolve),
            ];
            let masks = [skip, write];
            let blend = vk::PipelineColorBlendStateCreateInfo::default().attachments(&masks);
            let input = vk::PipelineVertexInputStateCreateInfo::default();
            let assembly = vk::PipelineInputAssemblyStateCreateInfo::default()
                .topology(vk::PrimitiveTopology::TRIANGLE_LIST);
            let depth = vk::PipelineDepthStencilStateCreateInfo::default();
            let lighting = pipeline
                .stages(&stages)
                .color_blend_state(&blend)
                .depth_stencil_state(&depth)
                .vertex_input_state(&input)
                .input_assembly_state(&assembly);
            // SAFETY: this pipeline reads attachment zero and only writes attachment one.
            self.lighting = Some(self.own_pipeline(unsafe {
                d.create_graphics_pipelines(vk::PipelineCache::null(), &[lighting], None)
            })?);
        }
        Ok((compute, graphics))
    }

    pub(super) fn bind_table(
        &mut self,
        buffers: &[Region; TABLE_BUFFERS],
        world: u64,
    ) -> Result<(), VulkanError> {
        let inner = self.device.inner.clone();
        let ext = ext::descriptor_buffer::Device::new(&inner.instance, &inner.device);
        let mut properties = vk::PhysicalDeviceDescriptorBufferPropertiesEXT::default();
        let mut chain = vk::PhysicalDeviceProperties2::default().push_next(&mut properties);
        // SAFETY: descriptor buffer is enabled and the layout uses its creation flag.
        unsafe {
            inner
                .instance
                .get_physical_device_properties2(inner.physical, &mut chain);
        }
        let size = unsafe { ext.get_descriptor_set_layout_size(self.set) };
        let region = self.allocate(size, DESCRIPTORS)?;
        if !region
            .address
            .is_multiple_of(properties.descriptor_buffer_offset_alignment)
        {
            return Err(VulkanError::Unsupported("descriptor buffer alignment"));
        }
        let mut bytes = vec![0u8; size as usize];
        let mut write =
            |slot, len, info: vk::DescriptorGetInfoEXT<'_>| -> Result<(), VulkanError> {
                // SAFETY: each slot is declared by create_pipelines. Use the exact
                // descriptor size for this device and a checked destination slice.
                let offset = unsafe { ext.get_descriptor_set_layout_binding_offset(self.set, slot) }
                    as usize;
                let dst = bytes
                    .get_mut(offset..)
                    .and_then(|b| b.get_mut(..len))
                    .ok_or(VulkanError::OutOfBounds("native descriptor layout"))?;
                unsafe {
                    ext.get_descriptor(&info, dst);
                }
                Ok(())
            };
        for (i, b) in buffers.iter().enumerate() {
            let address = vk::DescriptorAddressInfoEXT::default()
                .address(b.address)
                .range(b.size);
            let data = vk::DescriptorDataEXT {
                p_storage_buffer: &address,
            };
            write(
                i as u32,
                properties.storage_buffer_descriptor_size,
                vk::DescriptorGetInfoEXT::default()
                    .ty(vk::DescriptorType::STORAGE_BUFFER)
                    .data(data),
            )?;
        }
        let data = vk::DescriptorDataEXT {
            acceleration_structure: world,
        };
        write(
            WORLD_SLOT,
            properties.acceleration_structure_descriptor_size,
            vk::DescriptorGetInfoEXT::default()
                .ty(vk::DescriptorType::ACCELERATION_STRUCTURE_KHR)
                .data(data),
        )?;
        if let Some(t) = &self.material {
            let image = vk::DescriptorImageInfo::default()
                .image_view(t.view)
                .image_layout(LOCAL);
            let data = vk::DescriptorDataEXT {
                p_input_attachment_image: &image,
            };
            write(
                INPUT_SLOT,
                properties.input_attachment_descriptor_size,
                vk::DescriptorGetInfoEXT::default()
                    .ty(vk::DescriptorType::INPUT_ATTACHMENT)
                    .data(data),
            )?;
        }
        self.buffers.last_mut().unwrap().write(0, &bytes)?;
        let binding = vk::DescriptorBufferBindingInfoEXT::default()
            .address(region.address)
            .usage(DESCRIPTORS);
        // SAFETY: the table is immutable and stays alive for all replays.
        unsafe {
            ext.cmd_bind_descriptor_buffers(self.command, &[binding]);
            for bind in [
                vk::PipelineBindPoint::COMPUTE,
                vk::PipelineBindPoint::GRAPHICS,
            ] {
                ext.cmd_set_descriptor_buffer_offsets(
                    self.command,
                    bind,
                    self.layout,
                    0,
                    &[0],
                    &[0],
                );
            }
        }
        Ok(())
    }

    pub(super) fn draw(&self, extent: vk::Extent2D, color: vk::ImageView, pipeline: vk::Pipeline) {
        let inner = &self.device.inner;
        let d = &inner.device;
        let cb = self.command;
        let mesh = ext::mesh_shader::Device::new(&inner.instance, d);
        let depth = self.depth.as_ref().unwrap();
        let depth_layout = vk::ImageLayout::DEPTH_STENCIL_ATTACHMENT_OPTIMAL;
        let range = vk::ImageSubresourceRange::default()
            .aspect_mask(vk::ImageAspectFlags::DEPTH)
            .level_count(1)
            .layer_count(1);
        let mut barriers = vec![
            vk::ImageMemoryBarrier2::default()
                .image(depth.image)
                .subresource_range(range)
                .old_layout(vk::ImageLayout::UNDEFINED)
                .new_layout(depth_layout)
                .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                .dst_stage_mask(
                    vk::PipelineStageFlags2::EARLY_FRAGMENT_TESTS
                        | vk::PipelineStageFlags2::LATE_FRAGMENT_TESTS,
                )
                .dst_access_mask(
                    vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_WRITE
                        | vk::AccessFlags2::DEPTH_STENCIL_ATTACHMENT_READ,
                ),
        ];
        let mut colors = vec![
            vk::RenderingAttachmentInfo::default()
                .image_view(color)
                .image_layout(vk::ImageLayout::COLOR_ATTACHMENT_OPTIMAL)
                .load_op(vk::AttachmentLoadOp::CLEAR)
                .store_op(vk::AttachmentStoreOp::STORE)
                .clear_value(vk::ClearValue {
                    color: vk::ClearColorValue {
                        float32: BACKGROUND,
                    },
                }),
        ];
        if let Some(t) = &self.material {
            barriers.push(
                vk::ImageMemoryBarrier2::default()
                    .image(t.image)
                    .subresource_range(range.aspect_mask(vk::ImageAspectFlags::COLOR))
                    .old_layout(vk::ImageLayout::UNDEFINED)
                    .new_layout(LOCAL)
                    .src_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_queue_family_index(vk::QUEUE_FAMILY_IGNORED)
                    .dst_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .dst_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE),
            );
            colors.insert(
                0,
                colors[0]
                    .image_view(t.view)
                    .image_layout(LOCAL)
                    .store_op(vk::AttachmentStoreOp::DONT_CARE),
            );
        }
        let z = vk::RenderingAttachmentInfo::default()
            .image_view(depth.view)
            .image_layout(depth_layout)
            .load_op(vk::AttachmentLoadOp::CLEAR)
            .store_op(vk::AttachmentStoreOp::DONT_CARE)
            .clear_value(vk::ClearValue {
                depth_stencil: vk::ClearDepthStencilValue {
                    depth: 1.,
                    stencil: 0,
                },
            });
        let info = vk::RenderingInfo::default()
            .layer_count(1)
            .render_area(vk::Rect2D::default().extent(extent))
            .color_attachments(&colors)
            .depth_attachment(&z);
        // SAFETY: the graph transitions the color image. Depth is private,
        // discarded and fully cleared on each retired use of this slot.
        unsafe {
            d.cmd_pipeline_barrier2(
                cb,
                &vk::DependencyInfo::default().image_memory_barriers(&barriers),
            );
            d.cmd_begin_rendering(cb, &info);
            d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, pipeline);
            mesh.cmd_draw_mesh_tasks(cb, self.count, 1, 1);
            if let Some(lighting) = self.lighting {
                let dependency = [vk::MemoryBarrier2::default()
                    .src_stage_mask(vk::PipelineStageFlags2::COLOR_ATTACHMENT_OUTPUT)
                    .src_access_mask(vk::AccessFlags2::COLOR_ATTACHMENT_WRITE)
                    .dst_stage_mask(vk::PipelineStageFlags2::FRAGMENT_SHADER)
                    .dst_access_mask(vk::AccessFlags2::INPUT_ATTACHMENT_READ)];
                d.cmd_pipeline_barrier2(
                    cb,
                    &vk::DependencyInfo::default()
                        .dependency_flags(vk::DependencyFlags::BY_REGION)
                        .memory_barriers(&dependency),
                );
                d.cmd_bind_pipeline(cb, vk::PipelineBindPoint::GRAPHICS, lighting);
                d.cmd_draw(cb, CORNERS, 1, 0, 0);
            }
            d.cmd_end_rendering(cb);
        }
    }
}
