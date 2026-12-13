# vesper-alloc (Strata)

The Strata host allocators of manuscript chapter 13 include bounded regions with
checked handles, region collections (`RegionVec`, `RegionString`,
`RegionFlatTable`, `RegionSlotArena`, `RegionTiled2`), `CacheBTree`, `Tiled`,
slabs and virtual arenas. `ARENA.md`, `FLAT.md` and `TILED.md` describe the
collections.

The library runs the monomorphic region and vector bookkeeping in
`vesper/src/lib.ves`. The compiler bootstraps with `vesper-alloc-seed`,
whose Rust implementation lives in `seed/src/`. The `vesper-port` feature
remains available for compatibility. Run `aspect ci flip-gate -- vesper-alloc`
to test both builds, compare their allocation traces and measure ABBA
timings. Issue #7365 tracks the performance cost.

On Windows, the 2 MiB hint aligns the usable base within a lazily committed
reservation. `AlignedOnly` makes no claim about the physical page size.
Remote frees publish batches to the owner with an atomic compare and swap.
The owner detaches the list and sends empty nodes back to the sending shards.
