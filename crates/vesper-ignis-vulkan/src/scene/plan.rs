//! One source of truth for shader bindings and graph accesses. Each input
//! creates both a descriptor binding and a read/write declaration.

use super::*;
use crate::{
    Bind, BindingKind, CompiledShader, FrameResources, PassWork, Stage, TextureInfo, shader,
};
use std::collections::BTreeMap;
use vesper_ignis::scene::{
    SceneBinding, SceneKernel as Kernel, SceneView, scene_steps, scene_views,
};
use vesper_ignis::{
    Access, BufferDesc, BufferHandle, ByteRange, Layout, PassDesc, PassId, Plan, PlanOptions,
    QueueKind, RenderGraph, SubresourceRange, Sync, TextureDesc, TextureHandle,
};

pub(super) const BLOCK: u32 = 8;
pub(super) const HIT_WORDS: u32 = 2;
pub(super) const PARAM_WORDS: u32 = 4;
const RGBA_BYTES: u32 = crate::golden::PIXEL_BYTES as u32;
const ENTRY: &str = "main";

fn source(kernel: Kernel) -> String {
    let mut source = format!("const LANES: u32 = {LANES}u;\nconst BLOCK: u32 = {BLOCK}u;\n");
    if kernel != Kernel::Reduce {
        source.push_str(include_str!("../../vesper/scene/data/tile.wgsl"));
        source.push_str(if matches!(kernel, Kernel::Motion | Kernel::Cull) {
            "@group(0) @binding(1) var<storage, read_write> tiles: array<Tile>;\n"
        } else {
            "@group(0) @binding(1) var<storage, read> tiles: array<Tile>;\n"
        });
        if kernel != Kernel::Cull {
            source.push_str(include_str!("../../vesper/scene/data/geometry.wgsl"));
            if kernel != Kernel::Motion {
                source.push_str(include_str!("../../vesper/scene/data/primary.wgsl"));
            }
        }
    }
    source.push_str(match kernel {
        Kernel::Motion => include_str!("../../vesper/scene/data/motion.wgsl"),
        Kernel::Depth => include_str!("../../vesper/scene/data/depth.wgsl"),
        Kernel::Reduce => include_str!("../../vesper/scene/data/reduce.wgsl"),
        Kernel::Cull => include_str!("../../vesper/scene/data/cull.wgsl"),
        Kernel::Visibility => include_str!("../../vesper/scene/data/visibility.wgsl"),
        Kernel::Lighting => include_str!("../../vesper/scene/data/lighting.wgsl"),
    });
    source
}

// The Vesper encoder emits SPIR-V 1.3 on both supported device profiles.
#[cfg(feature = "vesper-wgsl")]
fn compile(kernel: Kernel, _version: (u8, u8)) -> Result<CompiledShader, VulkanError> {
    Ok(compile_scene_source(kernel, &source(kernel))?)
}

#[cfg(feature = "vesper-wgsl")]
fn compile_scene_source(
    kernel: Kernel,
    source: &str,
) -> Result<CompiledShader, crate::ShaderError> {
    let layout = vesper_ignis::scene::scene_layout(kernel);
    shader::compile_vesper_checked(source, Stage::Compute, ENTRY, Some(&layout))
}

#[cfg(any(test, not(feature = "vesper-wgsl")))]
fn compile_reference(kernel: Kernel, version: (u8, u8)) -> Result<CompiledShader, VulkanError> {
    Ok(shader::compile_checked(
        &source(kernel),
        Stage::Compute,
        ENTRY,
        version,
        |module| wire::check(module, kernel),
    )?)
}

#[cfg(not(feature = "vesper-wgsl"))]
use compile_reference as compile;

struct Buffer {
    handle: BufferHandle,
    bytes: u64,
    initial: Option<[u32; PARAM_WORDS as usize]>,
}

struct Dispatch {
    pass: PassId,
    kernel: Kernel,
    groups: [u32; 3],
    bindings: Vec<Bind>,
}

struct Builder {
    graph: RenderGraph,
    buffers: Vec<Buffer>,
    dispatches: Vec<Dispatch>,
}

impl Builder {
    fn buffer(&mut self, name: &str, bytes: u32) -> Result<BufferHandle, VulkanError> {
        let bytes = u64::from(bytes);
        let handle = self
            .graph
            .add_buffer(BufferDesc {
                name: name.into(),
                size: bytes,
            })
            .map_err(VulkanError::Graph)?;
        self.buffers.push(Buffer {
            handle,
            bytes,
            initial: None,
        });
        Ok(handle)
    }

    fn dispatch(
        &mut self,
        kernel: Kernel,
        groups: [u32; 3],
        desc: PassDesc,
        bindings: Vec<Bind>,
    ) -> Result<(), VulkanError> {
        let pass = self.graph.add_pass(desc).map_err(VulkanError::Graph)?;
        self.dispatches.push(Dispatch {
            pass,
            kernel,
            groups,
            bindings,
        });
        Ok(())
    }
}

fn groups(width: u32, height: u32) -> [u32; 3] {
    [width.div_ceil(BLOCK), height.div_ceil(BLOCK), 1]
}

/// The same GPU-independent plan can be lowered by all three Ignis targets.
/// The Vulkan executor records one copy per ring slot at creation.
pub struct ScenePlan {
    #[cfg(target_os = "linux")]
    pub(super) external: bool,
    pub(super) native: Option<PassId>,
    pub(super) config: SceneConfig,
    plan: Plan,
    buffers: Vec<Buffer>,
    dispatches: Vec<Dispatch>,
    copy: PassId,
    pub(super) params: BufferHandle,
    pub(super) tiles: BufferHandle,
    pub(super) triangles: BufferHandle,
    pub(super) pyramid: BufferHandle,
    pub(super) output: TextureHandle,
    pub(super) readback: Option<BufferHandle>,
}

impl ScenePlan {
    pub fn new(config: SceneConfig) -> Result<Self, VulkanError> {
        Self::build(config, true, false)
    }

    pub(super) fn build(
        config: SceneConfig,
        with_readback: bool,
        mesh: bool,
    ) -> Result<Self, VulkanError> {
        config.validate()?;
        let steps = scene_steps(config.width, config.height, config.max_instances);
        if steps.is_empty() {
            return Err(VulkanError::InvalidDesc("scene extent"));
        }
        let SceneConfig {
            width,
            height,
            max_instances,
            max_triangles,
            ..
        } = config;
        let mut graph = RenderGraph::new();
        let queue = graph.add_queue(QueueKind::Direct);
        let mut b = Builder {
            graph,
            buffers: Vec::new(),
            dispatches: Vec::new(),
        };
        let params = b.buffer("frame", PARAM_WORDS * WORD_BYTES)?;
        let tiles = b.buffer("instances", max_instances.div_ceil(LANES) * TILE_BYTES)?;
        let triangles = b.buffer("triangles", max_triangles * TRIANGLE_BYTES)?;
        let pixels = width * height;
        let hits = (!mesh)
            .then(|| b.buffer("visibility", pixels * HIT_WORDS * WORD_BYTES))
            .transpose()?;
        let readback = with_readback
            .then(|| b.buffer("readback", pixels * RGBA_BYTES))
            .transpose()?;
        let output = b
            .graph
            .add_texture(TextureDesc::simple("lit", Layout::Undefined))
            .map_err(VulkanError::Graph)?;

        let root = steps.iter().map(|step| step.destination).max().unwrap_or(0);
        let pyramid = b.buffer("max depth", (root + 1) * WORD_BYTES)?;
        let read = Access::SHADER_RESOURCE;
        let write = Access::UNORDERED_ACCESS;
        let mut native = None;
        for step in steps {
            if mesh && step.kernel == Kernel::Visibility {
                // The native pass consumes the same Vesper visibility inputs.
                // Its private acceleration structures never escape this pass.
                let pass = PassDesc::new("mesh visibility and ray query lighting", queue)
                    .buffer(tiles, ByteRange::WHOLE, read, Sync::ALL)
                    .buffer(triangles, ByteRange::WHOLE, read, Sync::ALL)
                    .texture(
                        output,
                        SubresourceRange::ALL,
                        Access::RENDER_TARGET,
                        Sync::RENDER_TARGET,
                        Layout::RenderTarget,
                    );
                native = Some(b.graph.add_pass(pass).map_err(VulkanError::Graph)?);
                break;
            }
            let mut desc = PassDesc::new(format!("{:?}", step.kernel), queue);
            let views = scene_views(step.kernel);
            let mut bindings = Vec::with_capacity(views.len());
            for (role, view) in views {
                // Vulkan push descriptors use the same dense slot numbering
                // as the portable table, including interleaved texture views.
                debug_assert_eq!(view.slot() as usize, bindings.len());
                let handle = match role {
                    SceneBinding::Frame => params,
                    SceneBinding::ReadTiles | SceneBinding::WriteTiles => tiles,
                    SceneBinding::Triangles => triangles,
                    SceneBinding::ReadDepth | SceneBinding::WriteDepth => pyramid,
                    SceneBinding::ReadHits | SceneBinding::WriteHits => {
                        hits.ok_or(VulkanError::InvalidDesc("missing visibility buffer"))?
                    }
                    SceneBinding::Level => {
                        let level = b.buffer("reduction parameters", PARAM_WORDS * WORD_BYTES)?;
                        b.buffers.last_mut().unwrap().initial = Some([
                            step.source_width,
                            step.source_height,
                            step.source,
                            step.destination,
                        ]);
                        level
                    }
                    SceneBinding::WriteColor => {
                        let SceneView::WriteTexture(_) = view else {
                            return Err(VulkanError::InvalidDesc("expected a writable color view"));
                        };
                        desc = desc.texture(
                            output,
                            SubresourceRange::ALL,
                            write,
                            Sync::COMPUTE_SHADING,
                            Layout::UnorderedAccess,
                        );
                        bindings.push(Bind::StorageTexture(output));
                        continue;
                    }
                };
                let access = match view {
                    SceneView::ReadBuffer(_) => read,
                    SceneView::WriteBuffer(_) => write,
                    SceneView::WriteTexture(_) => {
                        return Err(VulkanError::InvalidDesc("expected a buffer view"));
                    }
                };
                desc = desc.buffer(handle, ByteRange::WHOLE, access, Sync::COMPUTE_SHADING);
                bindings.push(Bind::StorageBuffer(handle));
            }
            let grid = match step.kernel {
                Kernel::Motion | Kernel::Cull => [step.width.div_ceil(LANES), 1, 1],
                _ => groups(step.width, step.height),
            };
            b.dispatch(step.kernel, grid, desc, bindings)?;
        }
        // Both presentation and readback use the same final image layout.
        // With presentation alone, only the transition is recorded here.
        let mut finish = PassDesc::new("export color", queue).texture(
            output,
            SubresourceRange::ALL,
            Access::COPY_SOURCE,
            Sync::COPY,
            Layout::CopySource,
        );
        if let Some(dst) = readback {
            finish = finish.buffer(dst, ByteRange::WHOLE, Access::COPY_DEST, Sync::COPY);
        }
        let copy = b.graph.add_pass(finish).map_err(VulkanError::Graph)?;
        // Events would have to be reset between executions of the same
        // command buffer. Plain synchronization2 barriers are replayable.
        let plan = b
            .graph
            .plan_with(PlanOptions {
                split_barriers: false,
            })
            .map_err(VulkanError::Plan)?;
        Ok(Self {
            #[cfg(target_os = "linux")]
            external: false,
            native,
            config,
            plan,
            buffers: b.buffers,
            dispatches: b.dispatches,
            copy,
            params,
            tiles,
            triangles,
            pyramid,
            output,
            readback,
        })
    }

    pub fn plan(&self) -> &Plan {
        &self.plan
    }

    pub(super) fn slots(
        &self,
        device: &Device,
        slots: &mut Vec<Slot>,
        native: Option<&Shaders>,
    ) -> Result<(), VulkanError> {
        let mut shaders = BTreeMap::new();
        for dispatch in &self.dispatches {
            if let std::collections::btree_map::Entry::Vacant(entry) =
                shaders.entry(dispatch.kernel)
            {
                entry.insert(compile(dispatch.kernel, device.info().scene_spirv)?);
            }
        }
        for _ in 0..self.config.slots {
            let mut resources = FrameResources::new();
            if let Err(e) = self.bind(device, &shaders, &mut resources) {
                resources.destroy();
                return Err(e);
            }
            let options = self
                .native
                .zip(native)
                .map(|(pass, shaders)| crate::vk::native::Setup {
                    pass,
                    shaders,
                    config: self.config,
                    tiles: self.tiles,
                    triangles: self.triangles,
                    output: self.output,
                });
            let replay = Replay::new(device, &self.plan, resources, options)?;
            slots.push(Slot {
                replay,
                sequence: 0,
                instances: 0,
                resident: 0,
            });
        }
        Ok(())
    }

    fn bind(
        &self,
        device: &Device,
        shaders: &BTreeMap<Kernel, CompiledShader>,
        r: &mut FrameResources,
    ) -> Result<(), VulkanError> {
        for desc in &self.buffers {
            let mut buffer = if self.native.is_some()
                && (desc.handle == self.tiles || desc.handle == self.triangles)
            {
                device.buffer_with(
                    desc.bytes,
                    crate::ash::vk::BufferUsageFlags::SHADER_DEVICE_ADDRESS,
                )?
            } else {
                device.create_buffer(desc.bytes)?
            };
            if let Some(words) = desc.initial
                && let Err(e) = buffer.write(0, words.map(u32::to_le_bytes).as_flattened())
            {
                buffer.destroy();
                return Err(e);
            }
            r.bind_buffer(desc.handle, buffer).map_err(|(owner, e)| {
                owner.destroy();
                e
            })?;
        }
        let info = TextureInfo::new(self.config.width, self.config.height);
        #[cfg(target_os = "linux")]
        let texture = if self.external {
            device.dma_texture(info, self.native.is_some())?
        } else {
            device.create_texture(info)?
        };
        #[cfg(not(target_os = "linux"))]
        let texture = device.create_texture(info)?;
        r.bind_texture(self.output, texture).map_err(|(owner, e)| {
            owner.destroy();
            e
        })?;
        let mut pipelines = BTreeMap::new();
        for (&kernel, shader) in shaders {
            let layout = shader
                .bindings
                .iter()
                .copied()
                .collect::<Option<Vec<BindingKind>>>()
                .ok_or(VulkanError::InvalidDesc("sparse scene bindings"))?;
            let pipeline = device.create_compute_pipeline(shader, &layout)?;
            let id = r.add_pipeline(pipeline).map_err(|(owner, e)| {
                owner.destroy();
                e
            })?;
            pipelines.insert(kernel, id);
        }
        for dispatch in &self.dispatches {
            r.set_pass(
                dispatch.pass,
                PassWork::Dispatch {
                    pipeline: pipelines[&dispatch.kernel],
                    bindings: dispatch.bindings.clone(),
                    groups: dispatch.groups,
                },
            )?;
        }
        let export = match self.readback {
            Some(dst) => PassWork::CopyTextureToBuffer {
                src: self.output,
                dst,
            },
            None => PassWork::Empty,
        };
        r.set_pass(self.copy, export)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use vesper_ignis::multi_backend::{GpuApiTarget, lower_plan};

    #[test]
    fn all_targets_lower_the_same_frame() {
        let scene = ScenePlan::new(SceneConfig::new(33, 17, 17, 16)).unwrap();
        for target in [
            GpuApiTarget::D3D12Agility1620,
            GpuApiTarget::Vulkan14,
            GpuApiTarget::Metal4,
        ] {
            let lowered = lower_plan(target, scene.plan());
            assert_eq!(lowered.order, scene.plan().order);
            assert!(lowered.barrier_count() >= scene.dispatches.len());
        }
    }

    #[test]
    fn shaders_compile_without_a_device() {
        for kernel in [
            Kernel::Motion,
            Kernel::Depth,
            Kernel::Reduce,
            Kernel::Cull,
            Kernel::Visibility,
            Kernel::Lighting,
        ] {
            for version in [shader::SPIRV_VERSION, shader::SPIRV_1_6] {
                let _reference = compile_reference(kernel, version)
                    .unwrap_or_else(|e| panic!("{kernel:?}: {e}"));
                #[cfg(feature = "vesper-wgsl")]
                assert_eq!(
                    compile(kernel, version).unwrap().bindings,
                    _reference.bindings
                );
            }
        }
    }

    #[test]
    fn wire_rejects_drift_before_pipeline_creation() {
        let kernel = Kernel::Depth;
        let valid = source(kernel);
        for invalid in [
            valid.replace("visible: array<u32", "visible: array<i32"),
            valid.replace("vx: array", "@align(256) vx: array"),
            valid.replace("vx: array<f32", "vx: array<u32"),
            valid.replace("vx: array<f32, LANES>", "vx: array<f32, 1>"),
            valid.replace("visible", "flag"),
            valid.replace("binding(3)", "binding(4)"),
            valid.replace("read> tiles", "read_write> tiles"),
            valid.replace("BLOCK, BLOCK", "1, BLOCK"),
        ] {
            let module = naga::front::wgsl::parse_str(&invalid).unwrap();
            assert!(wire::check(&module, kernel).is_err());
            #[cfg(feature = "vesper-wgsl")]
            assert!(compile_scene_source(kernel, &invalid).is_err());
        }
    }
}
