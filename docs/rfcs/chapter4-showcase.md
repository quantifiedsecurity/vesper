# The §4.6 showcase

The manuscript's §4.6 program stages a packet for parallel DMA with ghost
permissions. `tests/vesper/chapter4_showcase/` holds the parts of it that the
compiler accepts, as three programs. Each passes `vesper test`, and its `main`
runs on the evaluator.

| File | Manuscript constructs it covers |
| --- | --- |
| `dma_destinations_ghost.ves` | Disjoint `out` destinations that must be fully written (`out pkt.hdr`, `out pkt.body`), a scratch `region`, and a `ghost` permission spent by a ghost destructuring `let` |
| `dma_refined_update.ves` | A refined scalar proved aligned by the solver (`n > 0 && (n & 63) == 0 && n <= 4096`), a refined count with a derived budget bound, and a `~>` strong update that advances the packet count by one |
| `dma_stage_full.ves` | The staging function in one module: it writes `inout stats`, spends a ghost permission, returns a ghost receipt, carries the `~>` update on its statistics and takes a refined count. Breaking the update (`+ 2`) or the count (`33`) is `E1599` |

The header comment of each file lists the manuscript forms it replaces and
what stands in for them. Some stand-ins are for library and language features
that do not exist in the compiler or standard library:

- `AlignedByteArray[N]` and its `out` slices; the program uses a struct of two
  `out` halves.
- `Region::scoped_exact[N]` and `RegionVec`; the program uses
  `region r(cap = N)` with boxed values.
- `simd_hash64`; the program uses a wrapping mix.
- A `Pulse::scope` handle with `spawn` and `join`; the standard library has
  the two-closure `Pulse::scope(|| a, || b)` and `par`, so the two halves run
  one after the other.

When a stand-in's feature lands, replace it in the file. The goal is one
program that follows the manuscript line for line.

The source-contract rules these programs exercise are described in
[source contracts](source-contracts.md).
