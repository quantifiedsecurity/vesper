# Vulkan graphics and scene executables

These Vesper packages drive Vulkan directly. `registry` generates the Vulkan command signatures, `present` holds the presentation and scene executables, and `anvil` is a small Vulkan probe test package. The presentation task compares the triangle and depth/stencil output with the images in [`../../goldens`](../../goldens). `aspect ci test-vulkan-anvil` compares every scene mode with the frames recorded in [`../../goldens/scene`](../../goldens/scene), and checks the renderer packages beside this one with their probes. `--scene-syncfd` runs there on hosts with `/dev/udmabuf`, and `--scene-wayland` where `WAYLAND_DISPLAY` is set.

The registry tool reads a trusted Khronos vk.xml and generates 51 Linux LP64 command signatures for WSI, graphics and memory plus 47 compute function pointer types and their typed loader functions. It checks parameter widths and requires every selected command. The GPU compute package owns instance and device selection, queues, buffers, descriptors, compute pipelines and timeline submission. The Xlib, XCB and Wayland profiles request a queue that supports graphics and compute.

Run the built registry tool with `vk.xml wsi.vsys vk.vsys` to generate
both files. Omitting the third argument keeps the WSI-only mode. A fourth and
a fifth argument write the bindings of `../device` and `../presentation`.
Compute commands use the optional dynamic loader. The runtime borrows
scalar outputs and allocates one pipeline, command buffer or descriptor
set per call. Binding descriptor sets passes a const array address.
The acceptance task compares both generated files and checks that a
missing compute command or an unknown by-value type stops generation.

## Reproduce

Use Linux x86-64 with Wasmtime, Xvfb, xauth, spirv-val, libX11-xcb.so.1, X11 and Vulkan development libraries, lavapipe and the Khronos validation layer. Supply an absolute driver path and the matching registry. For an unpacked SDK, set VK_LAYER_PATH, LIBRARY_PATH and LD_LIBRARY_PATH. Set TMPDIR to a writable directory outside the workspace with sufficient space for Wasmtime.

```
bazel build //:cli_wasm
aspect acceptance test-wgsl --stage2 bazel-bin/vesper-cli.wasm
aspect acceptance test-vulkan-present --stage2 bazel-bin/vesper-cli.wasm --registry /usr/share/vulkan/registry/vk.xml --driver /usr/share/vulkan/icd.d/lvp_icd.json
```

Use `--compiler /path/to/vesper` in place of the Stage 2 argument for native compilation. The tasks require a loaded validation layer and fail on Vulkan errors. The tasks are tested with lavapipe on a CPU and Xvfb; physical displays and discrete GPUs are not covered.

The presentation task runs both Xlib and XCB. With the trailing `--xcb`
argument the renderer enables `VK_KHR_xcb_surface`, borrows the window's
XCB connection via `XGetXCBConnection` and uses the 32-bit XID. Xlib retains
ownership of the display and event queue and supplies independent pixel
readback. The XCB run fails if the bridge is unavailable.

## Replay several frames

The scene executable accepts `--scene-sequence` in place of `--scene` with the same input, output and eight shader paths. Each input record begins with a little-endian `u32` payload size followed by a single scene. The first frame fixes the resolution and the maximum instance and triangle counts. The input and output files are each limited to 256 MiB.

The final optional argument to `--scene-sequence` or `--scene-present` sets the slot count from 1 through 8. The default is 2. The renderer records the graph once per slot. Each slot owns the command buffer, descriptors, kernels, reduction parameters, storage image and mapped buffers. The host updates geometry when it changes and writes frame parameters every time. It submits up to one frame per slot before waiting in reverse order. Each receipt must retire before readback or reuse. A zero-time poll checks completion before a bounded wait of up to 30 seconds. Timeout leaves the receipt pending, and a failed run waits for device idle before freeing pending resources. The output concatenates the per-frame RGBA, visibility flags and depth root in input order. A final partial group uses the slots in order from the beginning.

A truncated record, excess instances and a resolution change fail the run, and no partial output is written on a rejected sequence.

Use `--scene-present` for the same framed input with one Xlib FIFO swapchain. After each retired slot, Vulkan blits the lighting texture directly to the acquired BGRA image. The renderer checks that both formats support the transfer, reuses the acquisition fence and waits for the transfer timeline value before presenting. It reads back the X11 window and compares each pixel to the nearest source texel at that destination pixel center. Without DISPLAY it fails and writes no output.

## Stream packed triangles

Use `--scene-stream` in place of `--scene-sequence`. Pass a manifest as the input path, then the usual output and eight shader paths, followed by a regular asset file and the optional slot count. Every manifest record begins with a little-endian `u64` asset offset followed by the ordinary scene header and instance rows. The asset range holds the declared triangles as twelve little-endian `f32` values per triangle. Each record must declare at least one triangle.

Pulse tries io_uring first and uses epoll if the ring cannot be opened. Use `--scene-epoll` to request epoll explicitly. Each batch has at most one outstanding read per frame slot. Request IDs, destination ranges and exact completion lengths are checked before replay. A short read or malformed range fails the batch without writing output. The full reconstructed sequence fits the same 256 MiB input bound and is assembled before GPU submission. This mode does not overlap file reads and rendering.

## Native Linux sync files

In `--scene-syncfd` mode, on devices supporting `VK_KHR_external_semaphore_fd`, the renderer submits a wait for each issued timeline point and signals an exportable binary semaphore. Pulse watches the exported sync files through epoll. An already-signalled export may return −1, in which case Pulse watches an immediately readable pipe. The export fence protects the temporary semaphore. Neither readiness nor the export fence retires a frame. The ordinary ticket wait governs access to the image.

Future timeline points are rejected on the native path.

## One-shot Linux image export

`--scene-opaque-fd` and `--scene-dma-buf` take one unframed scene. The executable checks the exact format, usage, dimensions and external handle type. It creates a dedicated linear RGBA8 image, reads back a comparison copy and releases ownership to the external or foreign queue family. After retirement, it checks the subresource range against the allocation and exports the memory descriptor. The executable verifies that the descriptor survived device teardown, closes it and writes the width, height, offset and stride as little-endian u32 fields followed by the ordinary scene result.

When the device or kernel cannot export a DMA-BUF, the executable exits 77 and writes no output. DMA-BUF handoff and GTK texture import are untested.

## GTK 4 and Wayland

`--scene-wayland` needs a running compositor, a valid `XDG_RUNTIME_DIR`, GTK 4 with its Wayland backend and a Vulkan ICD supporting `VK_KHR_wayland_surface`. The executable loads GTK only in `--scene-wayland` mode. Give it one unframed scene as for `--scene`. GTK owns the connection. The renderer creates a separate `wl_surface`, chooses the scene size within the surface limits, presents the lighting texture, checks the display roundtrip and destroys the surface.
