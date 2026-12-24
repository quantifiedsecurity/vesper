# Ignis on Vulkan

The Vesper packages under `vesper/` render the Ignis meshlet scene on a
Vulkan 1.3 or 1.4 driver, reaching the Vulkan C API through `.vsys` bindings.
Mesa lavapipe works headlessly.

## Packages

| Package directory | What it holds |
| --- | --- |
| `vesper/core` | Device-free logic: formats, barrier translation, ownership, schedules and WGSL compilation. |
| `vesper/device` | Instance, device, buffers, textures, command allocators, compute and graphics pipelines, the backend that submits planned frames, host image copy, GDeflate decompression, material decoding and the mesh shading path. |
| `vesper/presentation` | Swapchains on XCB windows and Wayland surfaces, sync fds with their Pulse waiter and DMA-BUF export. |
| `vesper/scene` | The meshlet scene: host records, compute kernels and the frame declaration the planner orders. |
| `vesper/render` | The renderer: it plans the frame with `@vesper/ignis`, keeps a ring of independently owned frame slots and reads back colors, visibility and the depth pyramid. |
| `vesper/display` | Presents rendered frames to a swapchain, draws one into an image exported as a DMA-BUF and reports a finished frame through a sync fd. |
| `vesper/stream` | Reads scene and compressed page data through Pulse over io_uring or epoll, or into registered 2 MiB pages. |

The `*-probe` directories exercise these packages on a live device.

## Building a frame

1. `open` a device with `config_default()` and inspect what it negotiated.
2. Build a scene with `scene_new` or `scene_read`. Each `Instance` references a
   contiguous range of 1–128 triangles, and instances can share ranges. The
   orthographic camera looks along +Z. X and Y run from −1 to 1, positive Y
   points up, and Z runs from 0 (near) to 1 (far). Albedo is linear RGB in
   [0, 1].
3. Choose a `scene_config` with capacity for at most 65,536 instances and
   1,048,576 triangles and 1–8 frame slots. Each slot owns its resources at
   full capacity.
4. Create the renderer with `renderer_create`, choosing whether frames are read
   back, or with `renderer_create_native` for mesh shading and ray queries.
   `renderer_submit` evaluates position plus velocity times absolute time and
   uploads a scene only when the slot holds a different one.
5. Keep the receipt and call `renderer_wait` with a timeout. Reusing a slot
   invalidates its old receipt, and receipts from other renderers are refused.
6. After retirement, read `renderer_visible`, `renderer_farthest_depth` and
   `renderer_pixels`, or present the frame with `renderer_present`.

## What runs

The [shared planner](../vesper-ignis/vesper/scene-contract/src/lib.ves) defines
the order, dimensions, depth offsets and binding roles. The motion pass updates
16-lane tiles and bounds. An opaque depth pass uses the instances marked
`occluder`. Max-depth reductions preserve odd edges. Frustum and hierarchical
depth tests discard hidden meshlets before the visibility pass finds the
nearest two-sided triangle per pixel. Lighting traces a secondary ray toward a
directional light, so objects outside the camera cast shadows. These compute
passes suit small scenes: the intersection loops scale with meshlet count and
surviving triangles.

The backend uses Vulkan synchronization2, timeline semaphores and
`VK_KHR_push_descriptor`. The
[Lean model](../../lean/IgnisTriBackendEquiv.lean) covers hazard preservation in
the modeled lowerings.

## Native rendering

`renderer_create_native` takes the compiled stages of
`shaders/scene/native.slang`. A compute stage expands instanced geometry into
world-space triangles, including off-screen shadow casters. Each frame rebuilds
the bottom- and top-level acceleration structures, draws visible triangles
through `VK_EXT_mesh_shader` and uses `VK_KHR_ray_query` to test the light ray.
The path needs mesh shaders, ray queries, acceleration structures and
`VK_EXT_descriptor_buffer`; `native_supported` says whether the device has them.
Given the deferred shading stages, on a device with dynamic rendering local
reads (`native_deferred_supported`), the first draw writes albedo and irradiance
into an RGBA16F attachment and a second draw in the same rendering scope lights
it. A validation layer older than 1.3.276 does not know local reads, so the
device does not offer them under it.

## Asset preparation

* `upload_rgba8` and `download_rgba8` use host image copy for tightly packed
  RGBA8 textures.
* `decompress_pages` decodes a batch of raw GDeflate pages with known decoded
  sizes up to 64 KiB each, one workgroup a page, and checks each page's bounds
  and status. Authenticate external files before decoding.
  `decompress_rgba8` writes whole-pixel pages into an image, and
  `scene_from_pages` reads decoded pages as packed triangles.
* `material_tile` reports the subgroup shape a material projection can use, and
  `decode_material` multiplies samples by weights, adds a bias per output and
  clamps to [0, 1].

The kernels these take are the SPIR-V of the Slang sources in `shaders/`.

## Linux integration

* `asset_stream` takes bounded positional file requests through Pulse, choosing
  io_uring and falling back to epoll. Each triangle occupies 48 little-endian
  bytes, three XYZ vertices followed by RGB, all `f32`. A short read is an
  error. `asset_stream_fixed` reads into registered 2 MiB pages and needs a
  kernel with io_uring and a reserved pool of huge pages.
* `frame_notice` exports a submitted frame's timeline point as a sync fd for a
  Pulse waiter. The notice is a wakeup: `renderer_wait` retires the frame.
* `swapchain_new` accepts an XCB window, and `swapchain_from_wayland` a
  connected display, a live surface and its pixel extent, which the caller
  keeps alive until the swapchain is destroyed.
* `render_export` draws into an image for DMA-BUF export, and the presentation
  package hands the descriptor to a GTK 4.14 picture.

## Verification

```
aspect ci test-vulkan-anvil
cargo +1.101.0 test --locked -p vesper-oracles --test ignis_lean
```

The first runs the packages' tests and probes on lavapipe with the validation
layer and synchronization validation. Set
`VESPER_IGNIS_VULKAN_REQUIRE_PRESENT`, `VESPER_IGNIS_VULKAN_REQUIRE_SYNC_FD` or
`VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF` to require a check the machine might
otherwise skip. The second checks the Lean model; set `VESPER_LEAN` to the
pinned Lean executable to run the proof through the kernel.

The Wayland surface path, DMA-BUF handoff to GTK and huge-page registration on
hardware have no live check. No Windows or Metal runtime is included here.
