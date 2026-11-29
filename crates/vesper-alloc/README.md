# vesper-alloc (Strata)

The Strata host allocators of manuscript section 15: bounded regions with
checked handles, region collections (`RegionVec`, `RegionString`,
`RegionFlatTable`, `RegionSlotArena`, `RegionTiled2`), `CacheBTree`, `Tiled`,
slabs and virtual arenas. `ARENA.md`, `FLAT.md` and `TILED.md` describe the
collections.

**Port freeze (port wave P1 lane 6, #903):** the Rust code takes bug fixes
only. The region bookkeeping is ported to Vesper in `vesper/` (package
`@vesper/alloc`); this package, `vesper-alloc`, runs it with the `vesper-port`
feature. The port is 3-4.7x the Rust build, above the 1.5x flip bar, so the
default build runs the Rust code. Library dependents (`vesper-crucible`,
`vesper-kinetic`) link this package; the compiler links the Rust seed copy in
`seed/` (`vesper-alloc-seed`) until the Stage 2 retirement. Report:
`docs/parallel-results/port-p1-strata-alloc.md`.
