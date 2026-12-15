# Vulkan window and presentation test

The registry tool reads a trusted Khronos vk.xml and emits the Linux LP64 WSI imports used here. It selects fifteen commands, rejects unknown parameter widths and requires every command. The existing GPU compute package owns device selection, queues, memory, descriptors, compute pipeline and submission. Its Xlib constructor enables the surface and swapchain extensions.

The presentation test opens a 64 × 64 X11 window, creates a FIFO swapchain, acquires an image with a fence and dispatches the Vesper-compiled triangle shader. It transfers BGRA8 pixels to the image with explicit barriers and presents it. A bounded X11 read waits for the black window background to change. The test then compares every displayed RGB pixel and the full compute buffer with the existing ash triangle golden. The shader evaluates coverage at pixel centers. This exercises compute and WSI, leaving the graphics pipeline, scene renderer and descriptor heap path on ash.

```
bazel build //:cli_wasm
aspect acceptance test-vulkan-present --stage2 bazel-bin/vesper-cli.wasm --registry /usr/share/vulkan/registry/vk.xml --driver /usr/share/vulkan/icd.d/lvp_icd.json
```

Run on Linux x86-64 with Wasmtime, Xvfb, xauth, spirv-val, X11 and Vulkan development libraries, lavapipe and the Khronos validation layer. Use `--compiler /path/to/vesper` to test a native compiler. For an unpacked SDK, set VK_LAYER_PATH, LIBRARY_PATH and LD_LIBRARY_PATH and pass the matching registry and validator paths. The task compares the regenerated descriptor byte for byte, validates the shader and checks for active validation and a complete readback. A real display or discrete GPU was not exercised.
