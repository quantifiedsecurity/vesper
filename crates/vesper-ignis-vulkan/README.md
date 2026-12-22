# Ignis on Vulkan

[Run the meshlet example](examples/meshlets.rs) from the repository root with
a Vulkan loader and a Vulkan 1.3 or 1.4 driver. Mesa lavapipe works headlessly.

```
cargo +1.100.0 run --locked -p vesper-ignis-vulkan --example meshlets -- /tmp/ignis.pam
```

This writes a 512 × 512 RGBA image of three moving and stationary crystals
over a shadow receiver. The sample uses a fixed time, so it can run without
a window, event loop or system clock. Netpbm and ImageMagick can open PAM.

## Native rendering

Build the [WASI Slang guest](../vesper-ignis-shader/README.md) and pass
`--native` after the output path.

```
aspect crate ignis slang
env VESPER_IGNIS_SLANG_WASM=target/ignis/slang-2026.wasm cargo +1.100.0 run --locked -p vesper-ignis-vulkan --example meshlets -- target/ignis-native.pam --native
```

`Renderer::native(&device, config, &compiler, readback)` uses the shared
motion, depth and culling passes. A Slang compute kernel expands instanced
geometry into world-space triangles, including off-screen shadow casters.
Each frame rebuilds the bottom- and top-level acceleration structures,
draws visible triangles through `VK_EXT_mesh_shader`, and uses
`VK_KHR_ray_query` to test the light ray. The capacity must include
**all instances** of shared triangles and fit the device's mesh dispatch
and acceleration structure limits. Command buffers, descriptors, pipelines
and scratch storage are created once per frame slot.

Inspect `device.info().native` before selecting a path. Native rendering
requires mesh shaders, ray queries, acceleration structures and one of
the following descriptor paths.

* On Vulkan 1.4 with descriptor heaps and untyped pointers, Ignis writes
  buffer and acceleration structure descriptors directly into a resource
  heap. It pushes five 32-bit indices and shades in one pass.
* With `VK_EXT_descriptor_buffer`, the renderer writes an immutable table
  per slot. When dynamic rendering local reads are available, the first
  pass writes albedo and irradiance into an RGBA16F attachment. A regional
  barrier makes it available to a second lighting draw in the same rendering
  scope. The intermediate image is discarded at the end of the scope.
  Other devices shade directly into the color image.

Use `Renderer::new` or `Renderer::for_presentation` when the native
requirements are unavailable. The explicit native constructor reports
unsupported configurations to the caller.

## Building a frame

1. Create a `Device` and inspect `device.info()` for the negotiated API,
   scene SPIR-V version, presentation extensions and sync-file support.
2. Build an immutable `scene::Scene` with `Scene::new` or `Scene::read`.
   Each `Instance` references a contiguous range of 1–128 triangles.
   Instances can share ranges. The orthographic camera looks along +Z.
   X and Y run from −1 to 1, positive Y points up, and Z runs from 0
   (near) to 1 (far). Albedo is linear RGB in [0, 1].
3. Choose a `SceneConfig` with nonzero dimensions up to 4096 on each axis,
   capacity for at most 65,536 instances and 1,048,576 triangles, and 1–8
   frame slots (two by default). Each slot owns its resources at full
   capacity. Size these for the workload and available device memory.
4. Use `Renderer::new` for readback, or `Renderer::for_presentation` on Linux
   to omit the color staging buffer and GPU-to-host image copy. Both record
   the graph once per slot. `submit(&scene, seconds)` evaluates position
   plus velocity times **absolute** time. It uploads a scene only when
   the next slot holds different data.
5. Keep the returned `Frame` and call `wait(frame, timeout_ns)`. A zero timeout
   polls once. A busy next slot or an expired wait budget returns
   `VulkanError::Pending`. Retire the original frame and retry. Reusing its
   slot invalidates the old receipt. Frames from other renderers are rejected.
6. After retirement, inspect `visible` and `farthest_depth`, borrow tightly
   packed, top-first RGBA8 with `pixels`, or call `present` with a swapchain.
   The presentation path blits and scales on the GPU. Destroy the swapchain
   before closing the host window. Retire outstanding frames before dropping
   the renderer. A timeout or device loss during teardown can quarantine
   resources that may still be in use.

## What runs

The [shared Vesper planner](../vesper-ignis/vesper/scene-contract/src/lib.ves) defines
the order, dimensions, depth offsets and binding roles. The graph and the
shader layout checker use the same typed four-byte SRV and UAV indices.
They identify slots in each kernel's local push-descriptor table. Before
pipeline creation, Naga checks WGSL and Ignis checks record fields, offsets,
strides, scalar types, storage access and workgroup sizes.

The motion pass updates 16-lane tiles and bounds. An opaque depth pass uses
the instances marked `occluder`. Max-depth reductions preserve odd edges.
Frustum and hierarchical depth tests discard hidden meshlets before the
visibility pass finds the nearest two-sided triangle per pixel. Lighting
traces a secondary ray toward a directional light. Even objects outside
the camera can cast shadows. These compute passes suit small scenes.
The intersection loops scale with meshlet count and surviving triangles.

The graph can be lowered to D3D12, Vulkan and Metal barrier plans. This
executor uses Vulkan synchronization2, timeline semaphores and
`VK_KHR_push_descriptor`. Scene shaders target SPIR-V 1.6 when maintenance4
is available and 1.3 otherwise. The [Lean model](../../lean/IgnisTriBackendEquiv.lean)
covers hazard preservation in the modeled lowerings. The [mask test](tests/model.rs)
checks its tables against the linked emitters.

## Asset preparation

* `Device::upload_rgba8` uses host image copy for a tightly packed,
  optimal-tiled RGBA8 texture. `download_rgba8` accepts a caller-owned
  destination and requires GENERAL layout. Destroy the image after use.
* `Device::decompress_pages` accepts 1–128 raw GDeflate pages with known
  decoded sizes up to 64 KiB each. Pass the payload after parsing the
  container directory. One Vulkan workgroup decodes each page and checks
  its bounds and status. The decoder serializes the 32 logical
  lanes within each page. Authenticate external files before decoding.
* `Device::decompress_rgba8` writes whole-pixel pages in order directly
  into an optimal-tiled image. Only the page status words are inspected
  on the CPU. The image is returned in GENERAL layout after the GPU
  finishes. Release it with `destroy()` after its last use.
* `Device::material_tile` reports a supported subgroup shape for a material
  projection. `decode_material` multiplies samples and weights using FP16
  inputs and FP32 accumulation, adds a per-output bias and clamps to [0, 1].
  It decodes one tile at a time. These preparation calls wait for retirement
  and allocate storage outside the steady-state frame loop.

## Linux integration

* `scene::stream::AssetStream` takes bounded positional file requests through
  Pulse. Each triangle occupies 48 little-endian bytes, three XYZ vertices
  followed by RGB, all f32. Supply instance ranges separately. Poll through
  cancellation and process the completions even when a batch reports an
  error. A short read yields an error before any resident scene is changed.
  `Preference::Auto` tries io_uring and falls back to epoll with inline
  regular-file reads. Inspect `report()` to see the chosen driver.
* `AssetStream::fixed` requires a kernel that permits io_uring, pinned
  memory and a preconfigured pool of 2 MiB hugetlb pages. It registers
  one page per slot, up to 256, and limits each read to one page. Only
  the original completion returns the slot. The driver copies completed
  bytes into the owned Pulse request before reuse.
* Use `request_page` to read compressed ranges. Collect `LoadBatch.pages`
  in asset order using the request IDs. Pass the borrowed `compressed()`
  views to `Scene::from_pages` for packed triangles or
  `Device::decompress_rgba8` for images. Use `Device::decompress_pages`
  to return arbitrary decoded bytes. A short read cannot produce
  a complete page.
* `Renderer::watch` can register a frame with `pulse::SyncFdWaiter`.
  The notification uses a native sync file when supported and a bridge
  thread otherwise. The token is a wakeup. Always call `wait` to retire
  the actual timeline point.
* `Swapchain::new` accepts an XCB window. For Wayland, give
  `Swapchain::from_wayland` a connected display, a dedicated live surface
  and its physical pixel extent. The toolkit owns both handles and must
  keep them alive through swapchain destruction. See the [GTK 4
  integration test](tests/wayland.rs). Recreate an out-of-date swapchain.
* `Renderer::dma_buf` renders into a dedicated linear image and releases
  ownership to the display before exporting an owned file descriptor.
  Pass the resulting `DmaBufFrame` to `set_picture` on the GTK main thread
  for an existing GtkPicture in the Aura host. GTK 4.14 or later must
  support the linear ABGR8888 plane. Each call creates a fresh frame,
  avoiding reuse while GTK owns the plane. Use Wayland WSI when the
  device or compositor cannot share this format.

## Vesper packages

`vesper/core` holds the device-free logic and `vesper/device` the Vulkan
instance, device, buffers, textures, command allocators, compute and graphics
pipelines and the backend that submits planned frames. `vesper/scene`
holds the meshlet scene: host records, compute kernels and the frame
declaration the planner orders. `vesper/stream` reads scene and compressed
page data through Pulse over io_uring or epoll, or into registered 2 MiB
pages. `vesper/presentation` holds swapchains, sync fds with their Pulse
waiter and DMA-BUF export. Their tests and the device, stream and
presentation probes run under `aspect ci test-vulkan-anvil` on lavapipe.

## Verification

```
bazel test //crates/vesper-ignis/...
cargo +1.100.0 test --locked -p vesper-ignis -p vesper-ignis-vulkan
cargo +1.100.0 test --locked -p vesper-oracles --test ignis_lean
```

Use `VESPER_IGNIS_VULKAN_REQUIRE=1` and
`VESPER_IGNIS_VULKAN_VALIDATION=required` to require Vulkan and the
Khronos validation layer. Set `VESPER_IGNIS_VULKAN_REQUIRE_PRESENT=1`
with a running X display to include the allocation check for presentation.
The Wayland test is opt-in with a running compositor, GTK 4,
`GDK_BACKEND=wayland` and `VESPER_IGNIS_VULKAN_REQUIRE_WAYLAND=1`.
`VESPER_IGNIS_VULKAN_REQUIRE_SYNC_FD=1` additionally requires native
sync-file export. Set `VESPER_LEAN` to the pinned Lean executable to
run the proof through the kernel.

The allocation test counts Rust global allocations in warmed-up submit,
retire, borrowed readback and X11 presentation loops. Driver allocations,
initialization, streaming, optional notifications and image encoding are
outside that measurement.

The native test suite compares every pixel against the portable renderer
across motion, scene replacement and slot reuse. It also exercises host
copies, GDeflate, streamed pages and cooperative projection when supported.

```
env VESPER_IGNIS_SLANG_WASM=target/ignis/slang-2026.wasm VESPER_IGNIS_VULKAN_REQUIRE_NATIVE=1 VESPER_IGNIS_VULKAN_VALIDATION=required cargo +1.100.0 test --locked -p vesper-ignis-vulkan
```

Set `VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF=1` to require a successful
export and, with the Wayland test enabled, GTK import. Set
`VESPER_PULSE_REQUIRE_HUGETLB=1` when testing the Pulse fixed-read
driver on a configured Linux host. Capability-dependent tests otherwise
skip unavailable facilities.

The tests run on Mesa lavapipe. Descriptor heaps, direct DMA-BUF handoff
and hugepage registration are untested on hardware. The compiler tests shader invocation
reordering on a ray-generation entry. The renderer uses inline ray queries.
No Windows or Metal runtime is included in this crate.

The renderer is Rust over ash. The Vesper packages under `vesper/` drive
Vulkan directly and are checked against it; see
[Vulkan graphics and scene acceptance](vesper/present/README.md).
