//! Portable compute and native Vulkan renderers for orthographic meshlet scenes (§41.8–10).
//!
//! Meshlets share immutable triangle ranges. A scene can be replaced while
//! an earlier frame is in flight. Each slot owns its uploads, command pool,
//! pyramid, visibility and output. Recording and allocation happen at setup.
//! Submit with absolute time, then wait for the returned frame before reading
//! or presenting it. A full ring applies backpressure instead of blocking.

mod plan;
#[cfg(target_os = "linux")]
pub mod stream;
#[cfg(any(test, not(feature = "vesper-wgsl")))]
mod wire;
pub use plan::ScenePlan;

use crate::vk::native::Shaders;
use crate::{Device, VulkanError, vk::Replay};
use std::io::Read;
use std::sync::atomic::{AtomicU64, Ordering};
pub use vesper_ignis_shader::Compiler;

pub(crate) const LANES: u32 = 16;
const WORD_BYTES: u32 = size_of::<u32>() as u32;
const COLUMN_BYTES: u32 = LANES * WORD_BYTES;
pub(crate) const TILE_COLUMNS: u32 = 19;
const TILE_BYTES: u32 = TILE_COLUMNS * COLUMN_BYTES;
pub(crate) const VISIBLE_COLUMN: u32 = TILE_COLUMNS - 1;
pub(crate) const WORLD_X_COLUMN: u32 = 9;
const VECTOR_WORDS: u32 = 4;
const TRIANGLE_VECTORS: u32 = 4;
const XYZ_COMPONENTS: u32 = 3;
const PACKED_TRIANGLE_BYTES: u32 = TRIANGLE_VECTORS * XYZ_COMPONENTS * WORD_BYTES;
const TRIANGLE_BYTES: u32 = TRIANGLE_VECTORS * VECTOR_WORDS * WORD_BYTES;
const DEFAULT_SLOTS: usize = 2;
const MAX_SLOTS: usize = 8;
const MAX_INSTANCES: u32 = 1 << 16;
const MAX_TRIANGLES: u32 = 1 << 20;
/// Maximum number of triangles in a single instance's contiguous range.
pub const MAX_MESHLET_TRIANGLES: u32 = 128;

static NEXT_ID: AtomicU64 = AtomicU64::new(1);
fn next_id() -> Result<u64, VulkanError> {
    NEXT_ID
        .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map_err(|_| VulkanError::Limit("scene identifiers"))
}

/// Fixed capacities. Storage is reserved per slot, including the final
/// partial instance tile. A scene may use fewer elements than the capacity.
#[derive(Clone, Copy, Debug)]
pub struct SceneConfig {
    pub width: u32,
    pub height: u32,
    pub max_instances: u32,
    pub max_triangles: u32,
    pub slots: usize,
}

impl SceneConfig {
    pub fn new(width: u32, height: u32, max_instances: u32, max_triangles: u32) -> Self {
        Self {
            width,
            height,
            max_instances,
            max_triangles,
            slots: DEFAULT_SLOTS,
        }
    }

    fn validate(self) -> Result<(), VulkanError> {
        if !(1..=MAX_SLOTS).contains(&self.slots)
            || !(1..=MAX_INSTANCES).contains(&self.max_instances)
            || !(1..=MAX_TRIANGLES).contains(&self.max_triangles)
        {
            return Err(VulkanError::InvalidDesc("scene capacity"));
        }
        Ok(())
    }
}

/// Local-space, two-sided triangle. Albedo is linear RGB in [0, 1].
#[derive(Clone, Copy, Debug)]
pub struct Triangle {
    pub vertices: [[f32; 3]; 3],
    pub albedo: [f32; 3],
}

/// Meshlet instance in an orthographic view. X and Y span [-1, 1], Z spans
/// [0, 1] with smaller values nearer. Set `occluder` for large opaque meshes
/// that should contribute to the depth prepass. All meshes cast shadows.
#[derive(Clone, Copy, Debug)]
pub struct Instance {
    pub position: [f32; 3],
    pub velocity: [f32; 3],
    pub first: u32,
    pub count: u32,
    pub occluder: bool,
}

/// A validated upload. No native work is submitted until the entire stream
/// has been read and every meshlet range checked.
#[derive(Debug)]
pub struct Scene {
    ranges: Vec<std::ops::Range<u32>>,
    primitives: u32,
    id: u64,
    tile_bytes: Vec<u8>,
    triangle_bytes: Vec<u8>,
    instances: u32,
    triangles: u32,
}

fn lane_offset(index: u32, column: u32) -> usize {
    (index / LANES * TILE_BYTES + column * COLUMN_BYTES + (index % LANES) * WORD_BYTES) as usize
}

impl Scene {
    pub fn new(instances: &[Instance], triangles: &[Triangle]) -> Result<Self, VulkanError> {
        let count = u32::try_from(triangles.len()).map_err(|_| VulkanError::Limit("triangles"))?;
        Self::encode(instances, count, triangles.iter().copied().map(Ok))
    }

    /// Decode packed meshlet pages in file order. No scene is made resident
    /// when even one page fails validation or a triangle is malformed.
    pub fn from_pages(
        device: &Device,
        compiler: &Compiler,
        instances: &[Instance],
        pages: &[crate::CompressedPage<'_>],
    ) -> Result<Self, VulkanError> {
        let data = device.decompress_pages(compiler, pages)?;
        if !data.len().is_multiple_of(PACKED_TRIANGLE_BYTES as usize) {
            return Err(VulkanError::InvalidDesc("partial GDeflate triangle"));
        }
        let count = u32::try_from(data.len() / PACKED_TRIANGLE_BYTES as usize)
            .map_err(|_| VulkanError::Limit("GDeflate triangles"))?;
        Self::read(instances, count, &mut data.as_slice())
    }

    /// Read exactly `count` densely packed little-endian triangles. Each is
    /// three XYZ vertices and one RGB albedo (twelve f32 values). Subsequent
    /// data in the reader is left untouched.
    pub fn read(
        instances: &[Instance],
        count: u32,
        input: &mut impl Read,
    ) -> Result<Self, VulkanError> {
        let triangles = (0..count).map(|_| {
            let mut bytes = [0; PACKED_TRIANGLE_BYTES as usize];
            input
                .read_exact(&mut bytes)
                .map_err(|e| VulkanError::Io(e.to_string()))?;
            let mut vertices = [[0.0; 3]; 3];
            let mut albedo = [0.0; 3];
            let components = vertices.iter_mut().flatten().chain(&mut albedo);
            for (component, &word) in components.zip(bytes.as_chunks::<{ size_of::<f32>() }>().0) {
                *component = f32::from_le_bytes(word);
            }
            Ok(Triangle { vertices, albedo })
        });
        Self::encode(instances, count, triangles)
    }

    fn encode(
        instances: &[Instance],
        count: u32,
        triangles: impl Iterator<Item = Result<Triangle, VulkanError>>,
    ) -> Result<Self, VulkanError> {
        if instances.len() > MAX_INSTANCES as usize || count > MAX_TRIANGLES {
            return Err(VulkanError::Limit("scene dimensions"));
        }
        let n = instances.len() as u32;
        let mut tile_bytes = vec![0; (n.div_ceil(LANES) * TILE_BYTES) as usize];
        for (i, mesh) in instances.iter().enumerate() {
            if !(1..=MAX_MESHLET_TRIANGLES).contains(&mesh.count)
                || mesh
                    .first
                    .checked_add(mesh.count)
                    .is_none_or(|end| end > count)
            {
                return Err(VulkanError::OutOfBounds("meshlet triangle range"));
            }
            if !mesh
                .position
                .iter()
                .chain(&mesh.velocity)
                .all(|x| x.is_finite())
            {
                return Err(VulkanError::InvalidDesc("non-finite motion"));
            }
            let words = mesh
                .position
                .into_iter()
                .chain(mesh.velocity)
                .map(f32::to_bits)
                .chain([mesh.first, mesh.count, u32::from(mesh.occluder)]);
            for (column, word) in words.enumerate() {
                let start = lane_offset(i as u32, column as u32);
                tile_bytes[start..start + size_of::<u32>()].copy_from_slice(&word.to_le_bytes());
            }
        }
        let mut triangle_bytes = Vec::with_capacity((count * TRIANGLE_BYTES) as usize);
        for triangle in triangles {
            let triangle = triangle?;
            if !triangle.albedo.iter().all(|x| (0.0..=1.0).contains(x))
                || !triangle.vertices.iter().flatten().all(|x| x.is_finite())
            {
                return Err(VulkanError::InvalidDesc("invalid triangle"));
            }
            for vector in triangle.vertices.into_iter().chain([triangle.albedo]) {
                for component in vector.into_iter().chain([0.0]) {
                    triangle_bytes.extend_from_slice(&component.to_le_bytes());
                }
            }
        }
        Ok(Self {
            ranges: instances
                .iter()
                .map(|i| i.first..i.first + i.count)
                .collect(),
            primitives: instances.iter().map(|i| i.count).sum(),
            id: next_id()?,
            tile_bytes,
            triangle_bytes,
            instances: n,
            triangles: count,
        })
    }
}

struct Slot {
    replay: Replay,
    sequence: u64,
    instances: u32,
    resident: u64,
}

/// A receipt identifies a specific use of a slot. It expires on slot reuse.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Frame {
    slot: usize,
    sequence: u64,
}

/// A bounded ring of independently owned, pre-recorded compute frames.
pub struct Renderer {
    graph: ScenePlan,
    slots: Vec<Slot>,
    next: usize,
}

impl Renderer {
    /// Render to a texture and a CPU-readable copy of every frame.
    pub fn new(device: &Device, config: SceneConfig) -> Result<Self, VulkanError> {
        Self::from_graph(device, ScenePlan::new(config)?, None)
    }

    /// Keep color on the GPU. This avoids a full-frame transfer and the
    /// per-slot RGBA staging buffer. Use [`Self::present`] after retirement.
    #[cfg(target_os = "linux")]
    pub fn for_presentation(device: &Device, config: SceneConfig) -> Result<Self, VulkanError> {
        Self::from_graph(device, ScenePlan::build(config, false, false)?, None)
    }

    /// Render directly into a fresh linear Linux DMA-BUF. The foreign
    /// owner can keep it indefinitely. No CPU readback or blit is involved.
    /// Pass a compiler for native mesh shading, or None for compute.
    #[cfg(target_os = "linux")]
    pub fn dma_buf(
        device: &Device,
        mut config: SceneConfig,
        scene: &Scene,
        time: f32,
        compiler: Option<&Compiler>,
        timeout_ns: u64,
    ) -> Result<crate::DmaBufFrame, VulkanError> {
        config.slots = 1;
        let mut graph = ScenePlan::build(config, false, compiler.is_some())?;
        graph.external = true;
        let shaders = compiler
            .map(|c| Shaders::compile(device, c, config))
            .transpose()?;
        let mut renderer = Self::from_graph(device, graph, shaders.as_ref())?;
        let frame = renderer.submit(scene, time)?;
        renderer.wait(frame, timeout_ns)?;
        let output = renderer.graph.output;
        renderer
            .slot(frame)?
            .replay
            .resources()?
            .texture(output)
            .ok_or(VulkanError::UnboundResource(output.into()))?
            .export_retired()
    }

    /// Mesh shaders plus inline ray queries. Each frame slot reserves space
    /// for `max_triangles` triangles after instancing, including shadow casters.
    /// This explicit constructor reports missing capabilities without switching
    /// execution paths. Use [`Self::new`] for the portable implementation.
    pub fn native(
        device: &Device,
        config: SceneConfig,
        compiler: &Compiler,
        readback: bool,
    ) -> Result<Self, VulkanError> {
        let graph = ScenePlan::build(config, readback, true)?;
        let shaders = Shaders::compile(device, compiler, config)?;
        Self::from_graph(device, graph, Some(&shaders))
    }

    fn from_graph(
        device: &Device,
        graph: ScenePlan,
        shaders: Option<&Shaders>,
    ) -> Result<Self, VulkanError> {
        let mut renderer = Self {
            slots: Vec::with_capacity(graph.config.slots),
            graph,
            next: 0,
        };
        renderer.graph.slots(device, &mut renderer.slots, shaders)?;
        Ok(renderer)
    }

    pub fn graph(&self) -> &ScenePlan {
        &self.graph
    }

    /// Nonblocking. A busy slot returns `Pending` until explicitly retired
    /// with [`Self::wait`]. Unchanged scene data stays resident between uses.
    pub fn submit(&mut self, scene: &Scene, time: f32) -> Result<Frame, VulkanError> {
        let config = self.graph.config;
        if !time.is_finite() {
            return Err(VulkanError::InvalidDesc("non-finite scene time"));
        }
        if scene.instances > config.max_instances
            || scene.triangles > config.max_triangles
            || self.graph.native.is_some() && scene.primitives > config.max_triangles
        {
            return Err(VulkanError::Limit("scene exceeds ring capacity"));
        }
        let slot = &mut self.slots[self.next];
        slot.replay.resources()?;
        let sequence = next_id()?;
        // Invalidate the old receipt before any write, even on submit failure.
        slot.sequence = 0;
        if slot.resident != scene.id {
            slot.resident = 0;
            slot.replay.write_primitives(&scene.ranges)?;
            slot.replay.write(self.graph.tiles, &scene.tile_bytes)?;
            slot.replay
                .write(self.graph.triangles, &scene.triangle_bytes)?;
            slot.resident = scene.id;
        }
        let params = [config.width, config.height, scene.instances, time.to_bits()];
        slot.replay.write(
            self.graph.params,
            params.map(u32::to_le_bytes).as_flattened(),
        )?;
        slot.replay.submit()?;
        slot.instances = scene.instances;
        slot.sequence = sequence;
        let frame = Frame {
            slot: self.next,
            sequence,
        };
        self.next = (self.next + 1) % self.slots.len();
        Ok(frame)
    }

    fn slot(&self, frame: Frame) -> Result<&Slot, VulkanError> {
        self.slots
            .get(frame.slot)
            .filter(|s| s.sequence == frame.sequence)
            .ok_or(VulkanError::StaleFrame)
    }

    /// Wait for the original timeline value. A zero budget polls once.
    /// A timeout leaves the slot and its receipt in flight.
    pub fn wait(&mut self, frame: Frame, timeout_ns: u64) -> Result<(), VulkanError> {
        self.slot(frame)?;
        self.slots[frame.slot].replay.wait(timeout_ns)
    }

    /// Arm a Pulse notification for a submitted frame. After receiving the
    /// token call [`Self::wait`] to verify and retire the original timeline.
    /// If registration fails, retry on a waiter with available capacity.
    /// Direct waits do not export a descriptor or allocate a watcher.
    #[cfg(target_os = "linux")]
    pub fn watch(
        &mut self,
        frame: Frame,
        waiter: &mut crate::pulse::SyncFdWaiter,
        token: u64,
    ) -> Result<crate::SyncFdKind, VulkanError> {
        self.slot(frame)?;
        self.slots[frame.slot].replay.watch(waiter, token)
    }

    fn bytes(
        &self,
        frame: Frame,
        handle: vesper_ignis::BufferHandle,
    ) -> Result<&[u8], VulkanError> {
        self.slot(frame)?
            .replay
            .resources()?
            .buffer(handle)
            .map(crate::GpuBuffer::mapped_bytes)
            .ok_or(VulkanError::UnboundResource(handle.into()))
    }

    /// Borrow tightly packed RGBA8 rows without allocating or copying.
    /// A presentation-only renderer returns [`VulkanError::Unsupported`].
    pub fn pixels(&self, frame: Frame) -> Result<&[u8], VulkanError> {
        let handle = self
            .graph
            .readback
            .ok_or(VulkanError::Unsupported("color readback disabled"))?;
        self.bytes(frame, handle)
    }

    /// Was the meshlet accepted by the conservative visibility pass?
    pub fn visible(&self, frame: Frame, instance: u32) -> Result<bool, VulkanError> {
        if instance >= self.slot(frame)?.instances {
            return Err(VulkanError::OutOfBounds("instance"));
        }
        let bytes = self.bytes(frame, self.graph.tiles)?;
        Ok(bytes[lane_offset(instance, VISIBLE_COLUMN)] != 0)
    }

    /// Root of the max-depth pyramid. A clear pixel has depth 1.
    pub fn farthest_depth(&self, frame: Frame) -> Result<f32, VulkanError> {
        let depth = self.bytes(frame, self.graph.pyramid)?;
        Ok(f32::from_le_bytes(*depth.last_chunk().expect("root texel")))
    }

    /// Present the actual lighting output of a retired frame.
    #[cfg(target_os = "linux")]
    pub fn present(
        &mut self,
        frame: Frame,
        swapchain: &mut crate::Swapchain,
    ) -> Result<u32, VulkanError> {
        self.slot(frame)?;
        self.slots[frame.slot]
            .replay
            .present(self.graph.output, swapchain)
    }
}

impl Drop for Renderer {
    fn drop(&mut self) {
        for slot in self.slots.drain(..) {
            slot.replay.destroy();
        }
    }
}
