//! One-shot storage-buffer kernels for asset preparation. Reuse frame
//! retirement, layout checks, and queue synchronization from the renderer.
use super::{Bind, Device, FrameParts, FrameResources, GpuTexture, PassWork, Replay, TextureInfo};
use crate::{BindingKind, CompiledShader, ShaderError, Stage, VulkanError};
use vesper_ignis::{
    Access, BufferDesc, ByteRange, Layout, PassDesc, PlanOptions, QueueKind, RenderGraph,
    SubresourceRange, Sync, TextureDesc,
};
use vesper_ignis_shader::{Compiler, Targets};

const TIMEOUT_NS: u64 = 30_000_000_000;

pub(super) struct Output {
    pub bytes: usize,
    pub image: Option<TextureInfo>,
}

pub(super) struct Retired(Option<FrameParts>);

impl Retired {
    pub fn data(&self) -> &[u8] {
        self.0
            .as_ref()
            .unwrap()
            .buffers
            .last()
            .unwrap()
            .1
            .mapped_bytes()
    }
    pub fn image(mut self) -> GpuTexture {
        self.0.as_mut().unwrap().textures.pop().unwrap().1
    }
}

impl Drop for Retired {
    fn drop(&mut self) {
        if let Some(parts) = self.0.take() {
            parts.destroy();
        }
    }
}

/// Only call this with embedded kernels. Their ABI is a dense list of
/// read-only storage buffers, one writable buffer and an optional RGBA8 image.
pub(super) fn dispatch(
    device: &Device,
    compiler: &Compiler,
    entry: &str,
    source: &str,
    inputs: &[&[u8]],
    output: Output,
    groups: u32,
) -> Result<Retired, VulkanError> {
    let error =
        |e: vesper_ignis_shader::Error| VulkanError::Shader(ShaderError::Emit(e.to_string()));
    let bundle = compiler
        .compile(source, &[entry], Targets::Vulkan)
        .map_err(error)?;
    let mut bindings = vec![BindingKind::StorageBuffer; inputs.len() + 1];
    if output.image.is_some() {
        bindings.push(BindingKind::StorageTexture);
    }
    let shader = CompiledShader {
        stage: Stage::Compute,
        entry_point: entry.into(),
        spirv: bundle.spirv(entry).map_err(error)?,
        bindings: bindings.iter().copied().map(Some).collect(),
    };
    let mut graph = RenderGraph::new();
    let queue = graph.add_queue(QueueKind::Direct);
    let mut desc = PassDesc::new(entry, queue);
    let mut buffers = Vec::new();
    for (index, bytes) in inputs
        .iter()
        .map(|b| b.len())
        .chain([output.bytes])
        .enumerate()
    {
        let size = bytes as u64;
        let handle = graph
            .add_buffer(BufferDesc {
                name: format!("{entry}.{index}"),
                size,
            })
            .map_err(VulkanError::Graph)?;
        let access = if index == inputs.len() {
            Access::UNORDERED_ACCESS
        } else {
            Access::SHADER_RESOURCE
        };
        desc = desc.buffer(handle, ByteRange::WHOLE, access, Sync::COMPUTE_SHADING);
        buffers.push((handle, size));
    }
    let image = if let Some(info) = output.image {
        let texture = graph
            .add_texture(TextureDesc::simple("decoded RGBA8", Layout::Undefined))
            .map_err(VulkanError::Graph)?;
        desc = desc.texture(
            texture,
            SubresourceRange::ALL,
            Access::UNORDERED_ACCESS,
            Sync::COMPUTE_SHADING,
            Layout::UnorderedAccess,
        );
        Some((texture, info))
    } else {
        None
    };
    let pass = graph.add_pass(desc).map_err(VulkanError::Graph)?;
    let plan = graph
        .plan_with(PlanOptions {
            split_barriers: false,
        })
        .map_err(VulkanError::Plan)?;
    let mut resources = FrameResources::new();
    let mut prepare = || {
        for &(handle, bytes) in &buffers {
            let owner = device.create_buffer(bytes)?;
            resources.bind_buffer(handle, owner).map_err(|(owner, e)| {
                owner.destroy();
                e
            })?;
        }
        let mut views: Vec<_> = buffers
            .iter()
            .map(|&(handle, _)| Bind::StorageBuffer(handle))
            .collect();
        if let Some((handle, info)) = image {
            let texture = match device.host_texture(info) {
                Ok(t) => t,
                Err(VulkanError::Unsupported(_) | VulkanError::UnsupportedFormat(_)) => {
                    device.create_texture(info)?
                }
                Err(e) => return Err(e),
            };
            resources
                .bind_texture(handle, texture)
                .map_err(|(owner, e)| {
                    owner.destroy();
                    e
                })?;
            views.push(Bind::StorageTexture(handle));
        }
        let owner = device.create_compute_pipeline(&shader, &bindings)?;
        let pipeline = resources.add_pipeline(owner).map_err(|(owner, e)| {
            owner.destroy();
            e
        })?;
        resources.set_pass(
            pass,
            PassWork::Dispatch {
                pipeline,
                groups: [groups, 1, 1],
                bindings: views,
            },
        )
    };
    if let Err(e) = prepare() {
        resources.destroy();
        return Err(e);
    }
    let mut replay = Replay::new(device, &plan, resources, None)?;
    let result = (|| {
        for (&(handle, _), input) in buffers.iter().zip(inputs) {
            replay.write(handle, input)?;
        }
        replay.submit()
    })();
    if let Err(error) = result {
        replay.destroy();
        return Err(error);
    }
    Ok(Retired(Some(replay.finish(TIMEOUT_NS)?)))
}
