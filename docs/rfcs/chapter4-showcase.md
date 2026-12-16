# The §4.6 showcase on Stage 2 (#8150, tracking #8145)

This note records what the manuscript's §4.6 program (parallel DMA staging
with ghost permissions) needs from the toolchain, which part of it compiles
today, and which slice of #8145 or which other chapter removes each
replacement. The manuscript is the specification and is not edited here.

Method: every row below was run with a Stage 2 `vesper` built locally from
main (`vesper check`, `run`, `test`, `emit`, `build`), on 2026-12-16.

## What compiles today

`tests/vesper/chapter4_showcase/` holds the program in three files. Each
passes `vesper test` and its `main` runs on the evaluator. The refined half
also compiles to a native object that returns the same value.

| File | Manuscript constructs it keeps |
|---|---|
| `dma_destinations_ghost.ves` | disjoint `out` destinations that must be fully written (`out pkt.hdr`, `out pkt.body`), a scratch `region`, a `ghost sink` permission spent by a ghost destructuring `let` |
| `dma_refined_update.ves` | a refined scalar proved aligned by the solver (`n > 0 && (n & 63) == 0 && n <= 4096`), a refined count with a derived budget bound, a `~>` strong update that advances the packet count by one |
| `dma_stage_full.ves` | the staging function of the manuscript in one module with the contracts: it writes `inout stats`, spends a `ghost sink` permission and returns a `ghost` receipt, its statistics carry the `~>` strong update, and its caller passes a refined count. Breaking the update (`+ 2`) or the count (`33`) is E1599 |

The destinations half stays separate because the combination in row 10
still declines.

## What each replacement stands for

| # | Manuscript form | Today | Owner |
|---|---|---|---|
| 1 | `type AlignedLen64 = { n: usize \| ... }` | the checker declines any type alias (`type-validity`) | #8154 (slice D.1) |
| 2 | `usize` in a refinement predicate | `{ n: usize \| n > 0 }` declines in the solver pass (`source-contracts`); `u64` proves and rejects correctly | slice B (#8146) |
| 3 | `where count <= 32` | E1599 "where predicates are not supported yet" | slice A (#8152) |
| 4 | `let mid: usize is 64..=64 = 64` | E1599 "refinement types are not supported yet" | slice A |
| 5 | `inout stats: ShardStats[@slot, @prev] ~> ShardStats[@slot, @(prev + 1)]` and `DmaSlotPerm[@slot]` at a call | an indexed ghost parameter type at a call site is E1597 "invalid or incompatible refinement index", even with an annotated argument; value-level `~>` works | slice A |
| 6 | `-> ghost DmaStagedReceipt[@slot]` on a function that writes `inout` | resolved (#8176, owner decision 2026-12-16): the function runs, only its ghost result is erased, and `let ghost R = f(..)` still performs the call. Still open: `out` parameters on such a function, an early `return ghost ..`, method-form calls, and the indexed `[@slot]` form (row 5) | #8140 for the indices |
| 7 | `out dst_pkt: AlignedByteArray[4096]` split as `out dst_pkt[0..mid]` and `out dst_pkt[mid..4096]` | `AlignedByteArray` does not exist, and every fixed-array `out` destination (`[u8; N]` parameters and `let mut xs: [u8; N];` locals) declines with `source-contracts`, including the examples of `source-contracts.md` that the Rust checker accepted. `layout` in `out_dest.ves` stops at 4096 nodes, so a 4096-byte destination needs a larger limit or a per-array node | #8149 (slice G) accepted this |
| 8 | two uninitialized struct locals in one function | resolved (#8172): the implicit initializer marker no longer counts as a move | done |
| 9 | ghost values together with any source contract in one module | resolved (#8176): ghost parameters, ghost results and `~>` or refined types share a module, and the prover treats ghost parameters, statements and tails as values it does not model (a contracted call inside one still owes its obligations) | done |
| 10 | a contract-carrying call in the function that owns a local `out` destination | declines with `source-contracts` when the same function holds `let mut a: T;` and itself calls a function with `~>` or a refined parameter; the same call from a callee with `out` parameters passes | #8149 and slice B |
| 11 | `Region::scoped_exact[2048](\|cap scratch\| eff [...] { ... })` | parse error at `\|cap scratch\|`; `Region::scoped_exact`, `RegionVec::with_exact_cap`, `push_unchecked_refined`, `xor_fold` do not exist. `region r(cap = N)` with boxed values is the only scratch form. A `region` block does not build natively (`emit ir`: "lowering input was not produced") | chapter 5 (graded regions); the exact-budget proof `64 * count <= 2048` is slice B |
| 12 | `for i in 0..count` with a refined `count`, bounds check elided | a loop whose range is a refined parameter declines in the prover (`source-contracts`) | slice B (bounded invariants) |
| 13 | `Pulse::scope(\|inout s\| ... s.spawn(...) ... f.join())` writing `out` slices from two tasks | std has only the two-closure `Pulse::scope(\|\| a, \|\| b)` and `par`; there is no `spawn`/`join` scope handle, and destinations captured by closures are outside the destination pass | #8149 (captured destinations) and chapter 15 |
| 14 | `pub affine quotient ZSet[K: Ord] = repr TiledSeq[...] modulo ...` | does not parse | chapter 5 (quotients) |
| 15 | `simd_hash64[P]`, `IsaProfile`, `Isa[P]` | not part of this cut; a wrapping mix stands in | chapter 13 |
| 16 | native `build` of a ghost program | `ghost` parameters make `build` decline at the world collector ("collector declined the module") although `run` and `test` work | #8140 |

Rows 1 to 6 and 12 are the refinement work of slices A, B and D. Rows 7, 8,
10 and 13 are slice G. Rows 11, 14 and 15 belong to later chapters; the
showcase cannot be written in full until they land, so the cut keeps the
chapter 4 constructs and nothing else.

## What this lane fixed

Before this change a program holding a source contract (`{ v: T \| phi }` or
`~>`) could be checked but never run, emitted, tested or built: the checker
verified it and erased the contracts for its own later passes, but the
lowering paths parsed the original module and declined with "the lowering
declined the module" (`run`, `emit ir`, `test`) or "native layout is not
defined for $subset_refinement" (`build`). `erased_contracts` in
`@vesper/check-diagnostics::source_contracts` now returns the module with the
contracts erased once the solver has proved every obligation. `run` and `emit`
(`driver-front/host.ves`), `test` (`test-engine/evaluate.ves`) and package
builds (`vesper-stage2` `prepare_modules`, through
`lower_package_contracts`) lower that module.

## Next steps once the rows above land

Replace each row's stand-in in the files and merge the destinations half
into `dma_stage_full.ves` so one program follows the manuscript line for
line. Re-run the probes in this
note after each slice merges: the order that unblocks most is #8154 and row
2 (the alias and `usize`), then slice G's array destinations, then row 9.
