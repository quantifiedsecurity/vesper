# vesper-ignis

GPU-independent render graph and D3D12 enhanced-barrier planner (design
section 19), with multi-backend barrier lowering, the owned command and fence
lifecycle, and a deterministic CPU recording backend.

The former Rust engine was frozen for the [Vesper port](https://github.com/robot-head/vesper/issues/909)
on 2026-11-17. New planner logic belongs in Vesper.

Chapter 41's [scene planner](vesper/src/scene.ves) supplies the ordered
compute passes, depth-pyramid regions and descriptor roles. See the
[Vulkan renderer](../vesper-ignis-vulkan/README.md) for a runnable
meshlet example, Linux streaming, presentation and validation.

The planner, the lowering, the lifecycle fence ledger and the recording model
run in the Vesper library in `vesper/src/` (one library split over several
files, joined in the order `build.rs` lists), called through the generated
`port/binding.rs`; `src/port/` converts between the public types and the
Vesper records. The Rust engine (`src/reference/`) was deleted when the port
flipped to the default ([#4274](https://github.com/robot-head/vesper/issues/4274));
the `vesper-port` feature is kept as a no-op. `aspect crate ignis check` checks that a
deliberately divergent Vesper build fails the tests, and `aspect crate ignis
bench-abba` compares against the last Rust commit (`71ce0cb`).
