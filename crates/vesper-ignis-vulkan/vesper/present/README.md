# Vulkan graphics and scene acceptance

The registry tool reads a trusted Khronos vk.xml and generates 51 Linux LP64 command signatures for WSI, graphics and memory plus 47 compute callbacks and their typed loader functions. It checks parameter widths and requires every selected command. The GPU compute package owns instance and device selection, queues, buffers, descriptors, compute pipelines and timeline submission. The Xlib, XCB and Wayland profiles request a queue that supports graphics and compute.

Run the built registry tool with `vk.xml wsi.vsys vk.vsys` to generate
both files. Omitting the third argument keeps the WSI-only mode.
Compute commands use the optional dynamic loader. The runtime borrows
scalar outputs and allocates one pipeline, command buffer or descriptor
set per call. Binding descriptor sets passes a const array address.
The acceptance task compares both generated files and checks that a
missing compute command or an unknown by-value type stops generation.

## Reproduce

Use Linux x86-64 with Wasmtime, Xvfb, xauth, spirv-val, libX11-xcb.so.1, X11 and Vulkan development libraries, lavapipe and the Khronos validation layer. Supply an absolute driver path and the matching registry. For an unpacked SDK, set VK_LAYER_PATH, LIBRARY_PATH and LD_LIBRARY_PATH. The Rust oracle needs the repository Cargo port compiler or prebuilt objects and the dependencies for offline builds. Set TMPDIR to a writable directory outside the workspace with sufficient space for Wasmtime and Cargo.

```
bazel build //:cli_wasm
aspect acceptance test-wgsl --stage2 bazel-bin/vesper-cli.wasm --driver /usr/share/vulkan/icd.d/lvp_icd.json
aspect acceptance test-vulkan-present --stage2 bazel-bin/vesper-cli.wasm --registry /usr/share/vulkan/registry/vk.xml --driver /usr/share/vulkan/icd.d/lvp_icd.json
aspect acceptance test-vulkan-scene --stage2 bazel-bin/vesper-cli.wasm --driver /usr/share/vulkan/icd.d/lvp_icd.json
```

Use `--compiler /path/to/vesper` in place of the Stage 2 argument for native compilation. The tasks require a loaded validation layer and fail on Vulkan errors. Tests here used lavapipe on a CPU and Xvfb. Physical display and discrete GPU results remain unqualified.

The presentation task runs both Xlib and XCB. With the trailing `--xcb`
argument the renderer enables `VK_KHR_xcb_surface`, borrows the window's
XCB connection via `XGetXCBConnection` and uses the 32-bit XID. Xlib retains
ownership of the display and event queue and supplies independent pixel
readback. The XCB run fails if the bridge is unavailable.

## Replay several frames

The scene executable accepts `--scene-sequence` in place of `--scene` with the same input, output and eight shader paths. Each input record begins with a little-endian `u32` payload size followed by a single scene. The first frame fixes the resolution and the maximum instance and triangle counts. The input and output files are each limited to 256 MiB.

The final optional argument to `--scene-sequence` or `--scene-present` sets the slot count from 1 through 8. The default is 2. The renderer records the graph once per slot. Each slot owns the command buffer, descriptors, kernels, reduction parameters, storage image and mapped buffers. The host updates geometry when it changes and writes frame parameters every time. It submits up to one frame per slot before waiting in reverse order. Each receipt must retire before readback or reuse. A zero-time poll checks completion before a bounded wait of up to 30 seconds. Timeout leaves the receipt pending, and a failed run waits for device idle before freeing pending resources. The output concatenates the per-frame RGBA, visibility flags and depth root in input order. A final partial group uses the slots in order from the beginning.

The acceptance test compares the seven-frame sequence to 15,823 bytes from ash. It then repeats the sequence three times for every ring size and checks all 47,469 output bytes each time. It rejects zero, oversized and non-numeric slot counts. A truncated second frame, excess instances and a resolution change are each tested while the previous frame has an outstanding receipt. An invalid albedo must fail before submission. No partial output is written on a rejected sequence. The test requests synchronization validation with `VK_LAYER_VALIDATE_SYNC=1`.

Use `--scene-present` for the same framed input with one Xlib FIFO swapchain. After each retired slot, Vulkan blits the lighting texture directly to the acquired BGRA image. The renderer checks that both formats support the transfer, reuses the acquisition fence and waits for the transfer timeline value before presenting. It reads back the X11 window and compares each pixel to the nearest source texel at that destination pixel center. The scene test verifies 28,672 displayed pixels across seven 64 × 64 frames and compares the original 33 × 17 output to ash again. It also runs the executable without DISPLAY and requires failure with no output file.

## Stream packed triangles

Use `--scene-stream` in place of `--scene-sequence`. Pass a manifest as the input path, then the usual output and eight shader paths, followed by a regular asset file and the optional slot count. Every manifest record begins with a little-endian `u64` asset offset followed by the ordinary scene header and instance rows. The asset range holds the declared triangles as twelve little-endian `f32` values per triangle. Each record must declare at least one triangle.

Pulse tries io_uring first and uses epoll if the ring cannot be opened. Use `--scene-epoll` to request epoll explicitly. Each batch has at most one outstanding read per frame slot. Request IDs, destination ranges and exact completion lengths are checked before replay. A short read or malformed range fails the batch without writing output. The full reconstructed sequence fits the same 256 MiB input bound and is assembled before GPU submission. This mode does not overlap file reads and rendering.

The test compares all 13,558 output bytes for six streamed frames against ash in both modes. It rejects overflowing file offsets, incomplete metadata and a shortened final asset, then retries with the restored file. Native Linux x86-64 testing observed io_uring registration of a 16 KiB buffer and three two-read submissions on the automatic path. Vulkan still used CPU lavapipe.

## Native Linux sync files

Set `VESPER_IGNIS_VULKAN_REQUIRE_SYNC_FD=1` for `test-vulkan-scene` on devices supporting `VK_KHR_external_semaphore_fd`. The task requires the Vesper notification check and the native ash oracle. In `--scene-syncfd` mode the renderer submits a wait for each issued timeline point and signals an exportable binary semaphore. Pulse watches the exported sync files through epoll. An already-signalled export may return −1, in which case Pulse watches an immediately readable pipe. The export fence protects the temporary semaphore. Neither readiness nor the export fence retires a frame. The ordinary ticket wait still governs access to the image.

Both compiler paths matched the seven-frame sequence with SYNC_FD enabled on CPU lavapipe. All three ash sync-fd tests ran as well. Vesper rejects future timeline points on the native path. The Rust implementation also offers a separate worker-thread bridge for future points and devices without native exports.

## One-shot Linux image export

Set `VESPER_IGNIS_VULKAN_CHECK_EXPORTS=1` for `test-vulkan-scene` to exercise `--scene-opaque-fd` and compare `--scene-dma-buf` with the ash implementation. Both modes use one unframed scene. The executable checks the exact format, usage, dimensions and external handle type. It creates a dedicated linear RGBA8 image, reads back a comparison copy and releases ownership to the external or foreign queue family. After retirement, it checks the subresource range against the allocation and exports the memory descriptor. The test consumer verifies that the descriptor survived device teardown, closes it and writes the width, height, offset and stride as little-endian u32 fields followed by the ordinary scene result.

On this CPU lavapipe host OPAQUE_FD succeeded and 2,265 scene bytes matched ash. The kernel denied access to `/dev/udmabuf`. Both implementations reported the DMA-BUF combination as unsupported, with Vesper exiting 77 and writing no output. The task accepts that refusal only when ash also rejects the requested export. Set `VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF=1` to require actual DMA-BUF export with matching layout and scene data. Successful DMA-BUF handoff and GTK texture import remain unverified.

## GTK 4 and Wayland

With a running compositor and a valid `XDG_RUNTIME_DIR`, add `--wayland-display wayland-0` to `test-vulkan-scene`, substituting your compositor socket. The test requires GTK 4 with its Wayland backend and a Vulkan ICD supporting `VK_KHR_wayland_surface`. The Vesper executable loads GTK only in `--scene-wayland` mode. Give it one unframed scene as for `--scene`. GTK owns the connection. The renderer creates a separate `wl_surface`, chooses the scene size within the surface limits, presents the lighting texture, checks the display roundtrip and destroys the surface.

The test runs both ash and Vesper through one 64 × 48 empty scene. It compares the 12,292 bytes of lighting readback and depth against ash and rejects a missing compositor socket. This covers an embedded viewport without a shell role. It does not verify compositor screenshots or DMA-BUF import. Testing used Weston 14's headless backend and kiosk shell.

## Coverage inventory

| Rust tests and consumers | Vesper or differential coverage | Remaining work |
| --- | --- | --- |
| GPU compute kernels, broadphase and generation | Six tensor and four broadphase modules run through the original GPU tests. A short-circuit shader counts writes on taken and skipped branches. All seven runtime tests include lifecycle, descriptor and nested-array clamping checks. Four SPIR-V tests cover interfaces and workgroup layout. | Naga supplies the unchecked robustness fixture, unsupported interface examples and the committed byte reference. |
| Ignis shaders and Vulkan shader compilation | Vesper compiles triangle, depth, fill, invert and all six assembled scene stages. spirv-val checks Vulkan 1.1 output. The acceptance task checks the entry, workgroup dimensions, descriptor slots, permissions, row offsets, strides and member names against independent host layouts before using the generated modules. Seven layout drift cases must fail. | Full validation, arbitrary shader interfaces and error compatibility, Slang compilation and `vesper-ignis-shader/tests/compile.rs` remain open. |
| Vulkan `present.rs`, `depth.rs`, `lavapipe.rs` | Three 64 × 64 FIFO frames on each of Xlib and XCB exercise compute transfer, vertex and fragment rendering, and two overlapping instances with LESS depth and REPLACE stencil. Each frame checks all 4,096 colors against the ash PAM and X11. All depth and stencil samples are verified against the winning color. | Other formats, layout reuse across frames, lost-device errors, retirement and negative synchronization tests. |
| Vulkan `scene.rs` | The explicit `vesper_scene_matches_ash` oracle compares six 33 × 17 inputs, including a partial second tile, motion, shadow and empty geometry. It checks all 3,366 RGBA pixels, 70 visibility flags and six depth-pyramid roots. Every input is also truncated and must be rejected. Fill and sampled-image inversion are independently checked for every pixel. | X11 replay covers two slots and one swapchain. Overlapped streaming, fixed huge-page reads and allocation checks in `scene_alloc.rs` remain with ash. |
| `barriers.rs`, `schedule.rs`, `model.rs`, `syncfd.rs` | One compute queue uses per-pass barriers and timeline completion. Graphics uses explicit layout transitions and a swapchain acquisition fence. | Multi-queue ownership, split barriers and events, scheduling diagnostics, model checks and the worker-thread bridge for sync-fd export. |
| `native.rs`, `wayland.rs` | The GTK 4 Wayland viewport presents a retired frame on its own surface. A one-shot external memory export checks descriptor lifetime and row layout. | Descriptor heaps, mesh and ray workloads, material projection, GDeflate, DMA-BUF import, host image copy, compressed streaming and standalone XCB window ownership. |

The production defaults and checked-in compute SPIR-V still use the original implementations. Full differential gates, ABBA measurements and Rust removal remain outstanding.
