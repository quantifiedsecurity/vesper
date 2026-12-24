# @vesper/ignis-vulkan-presentation

How rendered images leave the Ignis Vulkan backend, written in Vesper on top of `@vesper/ignis-vulkan-device`. It calls the Vulkan loader through `sys/ignis_wsi.vsys`. It looks up XCB and GTK 4 at run time through `sys/ignis_host.vsys`, so programs link and start without either library.

| Module | What it holds |
| --- | --- |
| `xcb.ves` | an X11 window on its own XCB connection, and reading its pixels back |
| `swapchain.ves` | `VK_KHR_swapchain` presentation on an XCB window or a Wayland surface |
| `syncfd.ves` | pollable file descriptors for timeline points: native `SYNC_FD`, or a bridge thread |
| `waiter.ves` | those descriptors on a Pulse epoll driver |
| `dma_buf.ves` | linear RGBA8 textures exported as DMA-BUFs and given to a `GtkPicture` |
| `error.ves` | the failures this package adds to the device layer's `VkError` |
| `layout.ves` | Vulkan structure offsets and flag values for LP64 |

The window, swapchain, sync fd, waiter and DMA-BUF frame are linear values, each released by its consuming function. The device must outlive them.

`sys/ignis_wsi.vsys` is generated from `vk.xml`:

```
registry-bin vk.xml wsi.vsys vk.vsys ignis_vk.vsys ignis_wsi.vsys
```

`aspect acceptance test-vulkan-present` regenerates it and compares it with the checked-in file.

`aspect ci test-vulkan-anvil` runs `../presentation-probe` under Xvfb on Mesa lavapipe, with the validation layer and synchronization validation required to stay silent. A check that the machine cannot run is skipped unless its variable requires it: `VESPER_IGNIS_VULKAN_REQUIRE_PRESENT`, `VESPER_IGNIS_VULKAN_REQUIRE_SYNC_FD` (native `SYNC_FD` export, which lavapipe offers with `/dev/udmabuf`) and `VESPER_IGNIS_VULKAN_REQUIRE_DMA_BUF`. The Wayland surface path and the `GtkPicture` hand-off have no live check.
