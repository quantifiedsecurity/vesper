# vesper-ignis

GPU-independent render graph and D3D12 enhanced-barrier planner (design
section 19), with multi-backend barrier lowering, the owned command and fence
lifecycle, and a deterministic CPU recording backend, written in Vesper.

Chapter 41's [scene planner](vesper/scene-contract/src/lib.ves) supplies the ordered
compute passes, depth-pyramid regions and descriptor roles. See the
[Vulkan packages](../vesper-ignis-vulkan/README.md) for the renderer that runs them.

## Layout

- `vesper/src/`: `@vesper/ignis`, the planner, the lowering, the lifecycle fence
  ledger and the recording model.
- `replay/`: recorded calls of the library and the glue that replays them.
- `vesper/shader*`, `vesper/storage`, `vesper/windows*`: further packages
  (`@vesper/ignis-shader`, `@vesper/ignis-storage`, `@vesper/ignis-windows` and
  their acceptance packages).

## Checks

`aspect acceptance test-goldens` replays [`replay/`](replay/): each recorded call
into the library with the result it must give (`data/ignis.calls`). It also
applies the edits of `replay/mutants.json`, one per module, and requires each to
fail the replay. See
[record and replay](../../docs/maintenance/record-and-replay.md).
