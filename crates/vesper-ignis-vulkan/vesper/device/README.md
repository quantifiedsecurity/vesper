# @vesper/ignis-vulkan-device

The Vulkan instance, logical device and owned GPU objects of the Ignis Vulkan backend, written in Vesper. It calls the Vulkan loader directly through `ignis_vk.vsys` and C memory through `libc.vsys`.

| Module | What it holds |
| --- | --- |
| `device.ves` | instance creation with the optional Khronos validation and synchronization-validation layers, the window-system and external-handle extensions the device offers, physical-device selection (Vulkan 1.3, timeline semaphores, synchronization2, dynamic rendering, push descriptors), queue families and device creation |
| `objects.ves` | linear `GpuBuffer`, `GpuTexture` with per-subresource layout tracking, and `CommandAllocator` with its buffers and split-barrier events |
| `host_copy.ves` | RGBA8 uploads and downloads with `VK_EXT_host_image_copy`, where the device has it |
| `kernel.ves` | one waited dispatch of a compute kernel over storage buffers and an optional storage image |
| `gdeflate.ves` | GDeflate pages decoded on the GPU into bytes or an RGBA8 texture, with the SPIR-V of `../../shaders/scene/gdeflate.slang` that the caller passes |
| `material.ves` | one cooperative-matrix tile of latent samples decoded in FP16 on a subgroup, with the device's tile size, the SPIR-V of `../../shaders/scene/material.slang` that the caller passes, and typed refusal where the device has no tile |
| `native.ves` | `NativePass`: instances expanded on compute, drawn with mesh shading and lit with ray-queried shadows, with the SPIR-V of `../../shaders/scene/native.slang` that the caller passes, where the device has mesh shading, ray query and descriptor buffers |
| `acceleration.ves` | acceleration structure sizes, creation, builds and device addresses |
| `native_pipeline.ves`, `native_table.ves`, `native_record.ves`, `native_layout.ves` | the native pass's mesh pipeline, descriptor buffer, command recording and structure offsets |
| `pipeline.ves` | compute pipelines with a push-descriptor set layout built from a shader's reflected bindings |
| `graphics.ves` | graphics pipelines for dynamic rendering with color, depth and stencil attachments, and the recording of one draw |
| `queue.ves` | timeline semaphores, recordings of dispatches, draws, fills, copies, buffer and image dependencies and split-barrier events, submission with waits and signals, and waiting |
| `work.ves` | `Frame`: the buffers, textures, pipelines and passes a plan names by index, and the recording of one pass's dispatch, draw, fill or copy |
| `backend.ves` | `Backend`: one timeline per planner queue, submission of a `Submission` of planner streams with its barriers, split events and queue family ownership transfers, and the report of completed signals |
| `error.ves` | `VkError` and its kinds |
| `layout.ves` | Vulkan structure offsets and flag values for LP64 |
| `cmem.ves` | byte-addressed C memory blocks used to build Vulkan structures |

`ignis_vk.vsys` is generated from `vk.xml`:

```
registry-bin vk.xml wsi.vsys vk.vsys ignis_vk.vsys
```

`aspect acceptance test-vulkan-present` builds `../registry`, regenerates the bindings from `vk.xml` and compares them with the checked-in `wsi.vsys`, `vk.vsys` and `ignis_vk.vsys`.

`aspect ci test-vulkan-anvil` runs `../device-probe` on Mesa lavapipe with the validation layer required to stay silent. It compiles the GDeflate and native mesh shading kernels for the probe with the pinned Slang release.
