# vesper-ignis

GPU-independent render graph and D3D12 enhanced-barrier planner (design
section 19), with multi-backend barrier lowering, the owned command and fence
lifecycle, and a deterministic CPU recording backend.

Chapter 41's [scene planner](vesper/src/scene.ves) supplies the ordered
compute passes, depth-pyramid regions and descriptor roles. See the
[Vulkan renderer](../vesper-ignis-vulkan/README.md) for a runnable
meshlet example, Linux streaming, presentation and validation.

## Layout

- `vesper/src/`: the planner, the lowering, the lifecycle fence ledger and
  the recording model, written in Vesper. It is one library split over
  several files; `build.rs` and `BUILD.bazel` join them in the order
  `build.rs` lists.
- `port/binding.rs`: the generated binding the Rust crate calls through.
- `src/`: the public Rust types and trait glue; `src/port/` converts
  between those types and the Vesper records.
- `vesper/shader*`, `vesper/storage`, `vesper/windows*`: further Vesper
  packages (`@vesper/ignis-shader`, `@vesper/ignis-storage`,
  `@vesper/ignis-windows` and their acceptance packages).

The `vesper-port` feature changes nothing and is kept for dependents.

## Checks

`bazel test //crates/vesper-ignis:port_divergence_detected` links deliberately
divergent Vesper libraries (one edit per module, see `BUILD.bazel`) into the
test binaries and checks that the guarding tests fail.
`aspect crate ignis bench-abba` runs the ABBA speed comparison.
