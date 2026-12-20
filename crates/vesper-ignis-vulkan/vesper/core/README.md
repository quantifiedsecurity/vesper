# @vesper/ignis-vulkan

Device-free logic of the Ignis Vulkan backend, written in Vesper.

| Module | What it holds |
| --- | --- |
| `format.ves` | texture formats with their Vulkan values, planes, aspects and copy sizes |
| `golden.ves` | PAM golden images: encode, strict bounded decode, BGRA to RGBA, channel diff |
| `translate.ves` | D3D12 enhanced-barrier sync, access and layout vocabulary to Vulkan synchronization2, and queue-capability filtering |
| `ranges.ves` | buffer barrier sub-range narrowing |
| `split.ves` | pairing of split-barrier halves within a queue stream |
| `ownership.ves` | queue-family ownership transfer planning |
| `schedule.ves` | submission segmentation and in-order batch scheduling over timeline fences |
| `stream.ves` | the flat command and barrier records the last four consume |
| `shader.ves` | WGSL to SPIR-V through `@vesper/ignis-wgsl`, descriptor reflection, layout checks |

Bit sets cross module boundaries as the planner's raw `u32` patterns and layouts as its enum positions, so the modules need no dependency on the planner package. The `*_tests.ves` files hold the unit tests.

```
vesper test crates/vesper-ignis-vulkan/vesper/core
```

`aspect ci test-vulkan-anvil` runs them in the Ignis Vulkan (lavapipe) workflow.
