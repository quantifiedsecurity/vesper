# Region sequence migration pilots

Keep all three production worklists on their current storage. The local stack in
`lane_repair` has a byte bound, but its ordinary allocation failure and the
candidate region's provisioning failure have no demonstrated equivalence.
The graph and planning functions also accept inputs with no suitable fixed
local maximum. None of these measurements justifies a rewrite or a lint waiver.

## Site inventory

The comparison CLI from worktree 5e64 (SHA-256
`eb56e07bfb125f37ee2929ef19f3e2319e80e8161ded832b0b8fab0acdd41d32`)
ran `vesper lint <package> --json` against the pilot checkout. All 47 files
reported checked with zero partial files. There were 54, 1,503 and 1,040
diagnostics in graph, lint-engine and wasm-backend respectively. The inventory
below selects the 5, 57 and 115 L0204 diagnostics, all local growth candidates
with no automatic edit. These counts differ from a constructor search, which
also includes returned results, test programs and containers that never grow.
The feature checkout's composed CLI (`cli7.cwasm`) refused 5, 14 and 27 files
respectively. For example, it rejected `reach.ves` at the recursive-expression
token budget. The comparison does not qualify that artifact.

| Package | Source | Element and constructor lines |
| --- | --- | --- |
| graph | `reach.ves` | `u32` 9, 18, 54, 79 · `u64` 80 |
| lint-engine | `comprehension.ves` | `u32` 367 |
| lint-engine | `flow_lints.ves` | `u32` 392, 810, 846, 1638, 3083 · `u64` 2625 |
| lint-engine | `idioms.ves` | `u32` 810, 858, 1492, 1673, 2841 · `u64` 543, 598, 1616, 1741, 2369, 2385 |
| lint-engine | `lib.ves` | `u64` 3840, 3903, 4231 · `u8` 3888, 4060 |
| lint-engine | `perf_lints.ves` | `u32` 495, 2076, 2796, 3054 · `ExprNode` 1746 · `u64` 1900 |
| lint-engine | `scoped.ves` | `u64` 147 |
| lint-engine | `substructural_lints.ves` | `u64` 525, 536, 537, 538, 615, 718, 1038, 1173, 1935, 1936, 3063, 3163, 3699, 3826, 3847, 4188, 4592, 4985, 4989, 5044, 5281 · `u32` 3218, 3219 · `bool` 873 · `u8` 4815 |
| lint-engine | `sugar_import.ves` | `SugarAction` 815 · `u8` 2455 |
| wasm-backend | `cfg.ves` | `u64` 22, 24, 98, 112, 114 · `u8` 14 |
| wasm-backend | `component.ves` | `u32` 492, 1705, 1747 · `u8` 163, 391, 407, 414, 423, 427, 1052, 1055, 1243 |
| wasm-backend | `cps.ves` | `u64` 30, 70 |
| wasm-backend | `handlers.ves` | `u32` 461, 530, 760, 846 |
| wasm-backend | `host.ves` | `u32` 982, 1005, 1524 |
| wasm-backend | `ir.ves` | `u32` 626 · `u64` 627 |
| wasm-backend | `lib.ves` | `u8` 95, 260 |
| wasm-backend | `lower.ves` | `u32` 979, 1110, 1482, 1489, 1504, 2738, 3086, 3087, 3088, 3089, 3164, 3165, 4211, 4213, 4262, 4534, 4535, 4552, 5028, 5068, 5118, 5150, 5235, 5396, 5471, 5531, 5601, 5602, 5603, 5900, 5902, 5919, 5921 · `bool` 4536 · `u64` 1111, 2351, 2392, 2466, 3090 · `u8` 1221, 1786, 1797, 5027, 5117, 5136, 5530 · `Cell` 2704, 4953, 4972 |
| wasm-backend | `module.ves` | `u8` 691, 954, 1018 |
| wasm-backend | `plan.ves` | `u32` 379, 1646, 1647, 1648, 1649, 1666, 1802, 1818, 1888, 2490 · `u64` 838, 839, 840, 2569, 2919, 2940, 3032 · `u8` 1675 |
| wasm-backend | `simd.ves` | `u8` 362, 1048 · `u64` 373, 1336 · `u32` 615 |
| wasm-backend | `tables.ves` | `u64` 116, 117, 139, 171, 183, 413 · `u32` 412, 414 · `u8` 92 |

Scalar entries are copy elements. Treat the three named record types as
pending layout and mode review. Unless analyzed below, each row remains
open for a byte bound, interleaving proof, API audit and failure comparison.
Locality alone proves none of those properties. Check output buffers for
direct emission and inspection-only temporaries for borrowed slices before
considering replacement storage. The three selected worklists need mutation,
and the result sequences (`seen`, postorder output, `proven`) leave the
function or live independently. They must keep ownership.

## Worklist bounds

Use logical payload bytes. A single growing sequence with no other allocation
in its region starts at offset zero. Doubling from one to capacity C, the
next power of two at least as large as the peak length, needs one allocation
record and no padding or dead ranges. An empty sequence needs no record.
Each pilot uses a fresh region per pass, zero checkpoints and zero unrelated
region users. The descriptor is outside the charge. The record limit is
1,048,576 per region. The Wasm backend can allocate additional physical
storage even on logical in-place growth.

* **Graph** — In `reach.ves`, `mark` sets the seen bit before enqueue.
  Even repeated roots and parallel edges therefore push each vertex at most
  once. The LIFO worklist needs at most 4C bytes aligned to 4 for N vertices
  and C rounded from N. The one-element `roots` adapter could instead
  seed the traversal directly, subject to the same allocation-failure review.
  Both reachability functions need push and pop. Graph construction allows a
  u32 node count, so a literal region capped at 1 GiB cannot cover all calls.
* **Lint** — `perf_lints.ves::lane_repair` starts with one u64 and performs
  at most 127 iterations. Each successful pop precedes at most two pushes,
  even if operands repeat. The peak is 128, or 1,024 bytes aligned to 8.
  Keep right-then-left push order because the first rejected operand ends
  the search. The analogous `extremum_repair` stores whole expression nodes,
  so the same element count does not establish the same byte budget.
* **Wasm** — `Plan::non_aborting` appends each unsafe instance once. Later
  propagation clears the proven flag before appending, so duplicate incoming
  edges cannot enqueue an instance twice. The queue retains the read prefix
  and needs 8C bytes aligned to 8 for C rounded from the instance count.
  It requires push and indexed read. Keep heads, callers, next and proven
  separate. Sharing the arena would interleave edge-indexed arrays with the
  queue. In particular, this argument says nothing about `plan`'s distinct
  specialization queue or its variable-length labels and type arguments.
* **Alternating graph stacks** — A depth-N chain in `postorder` grows the
  u32 node and u64 edge stacks in that order. For power-of-two N at least 2,
  every growth relocates both buffers. Their retained payload totals
  12(2N − 1) bytes, including 12(N − 1) dead bytes, plus four padding bytes
  before the first edge buffer. At N = 8,192 that is 196,600 charged bytes
  and 28 records. Only 98,304 payload bytes are active at maximum depth.

## Physical measurements

These are isolated operation replays, not end-to-end compiler timings.
Stage 2B (`stage2_compiler_stage2b.cwasm`, SHA-256
`7046abd8d09462e633fb453731a8b5d46866e7bee2c31da7c5d7d95a9615f295`)
compiled each Vesper main for Wasm. Wasmtime 51.0.1 precompiled each component
with its default settings. The host was an AMD EPYC 4344P. Measure each
`main()` invocation with `taskset -c 4 perf stat -x , -e cycles` preceding
`wasmtime run --allow-precompiled --invoke 'main()' <component.cwasm>`.
Each invocation starts a fresh process. Each of five rounds runs fresh,
reuse, region, region, reuse, fresh. Values are median within-round pair
means in millions of CPU cycles, including startup. Host load varied.
Small cold differences should be treated as noise.

| Trace | Width × passes | Fresh | Reuse | Region | Matching ordered checksum |
| --- | ---: | ---: | ---: | ---: | ---: |
| Graph | 512 × 1 | 12.35 | 12.34 | 12.31 | 9625181926029385472 |
| Graph | 512 × 2,048 | 70.35 | 69.22 | 46.33 | 12321550384915546112 |
| Graph | 262,144 × 4 | 74.70 | 73.67 | 57.22 | 6583388173818658816 |
| Lint | 128 × 1 | 12.46 | 12.57 | 12.60 | 428255580778364992 |
| Lint | 128 × 8,192 | 73.76 | 69.04 | 55.39 | 9999119032239783936 |
| Wasm | 512 × 1 | 12.61 | 12.57 | 12.57 | 14525111468732588288 |
| Wasm | 512 × 2,048 | 64.28 | 60.18 | 45.62 | 12874783593876422656 |
| Wasm | 262,144 × 4 | 70.92 | 69.96 | 59.78 | 18112245518402322432 |
| Alternating | 8,192 × 128 | 106.77 | 100.72 | 76.63 | 9686688409447301120 |

### Replay specification

Start a u64 checksum at zero, keeping it across passes. Fold each visited
value v as 31 × checksum + v modulo 2⁶⁴. Fresh uses a new `ChunkSeq` inside
each pass. Reuse hoists construction outside the loop and calls `clear` at
the start of every pass. Region uses a fresh `r.seq` inside the pass with
exactly the budget proved above and ordinary push growth. No pre-reservation.

* Graph pushes u32 indices 0 through width − 1 and folds every pop.
* Lint pushes 1, then repeats 127 times, folding popped v before pushing
  v + 2 followed by v + 1. This stresses the rejecting, still-nonempty case.
* Wasm pushes 1, then reads and folds each element in ascending index order,
  appending v + 1 if v is less than width.
* Alternating pushes each index to both stacks in node then edge order,
  then folds paired pops in the same stack order. This models the growth
  pattern only. Production unwinding uses truncate and emits node IDs.

All three variants produced identical checksums and no diagnostics on each
successful trace. The replays do not emit production diagnostics, so they
cannot prove diagnostic ordering after a migration. With one byte less than
the stated budget, the region variants trapped at Wasm `unreachable` for
all four traces (widths 512, 128, 512 and 8,192 respectively). The original
and reused variants succeed on those inputs. A successful exact fit is not
evidence of equal behavior under host memory pressure.

### Space and growth

Separate instrumented builds sampled the decrease in `stage2_heap_room()`
from main entry immediately after each pass's sequence operations, inside
the scope, and again after the loop. The table gives the maximum sampled
in-scope delta in bytes. It includes runtime objects and unused storage.
It does not measure RSS or transient peaks within an operation. Fresh and
region retained zero bytes after the loop. Reuse retained the entire listed
heap delta until main exit. Repeated passes did not increase these deltas.

| Trace | Width | Live payload at peak | Fresh or reuse | Region | Heap growths | Region growths / records |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Graph | 512 | 2,048 | 4,112 | 12,656 | 8 | 10 / 1 |
| Graph | 262,144 | 1,048,576 | 2,097,168 | 6,291,824 | 17 | 19 / 1 |
| Lint | 128 | 1,024 | 1,080 | 4,832 | 6 | 8 / 1 |
| Wasm | 512 | 4,096 | 4,152 | 17,264 | 8 | 10 / 1 |
| Wasm | 262,144 | 2,097,152 | 2,097,208 | 8,390,064 | 17 | 19 / 1 |
| Alternating | 8,192 | 98,304 | 262,288 | 527,984 | 24 | 28 / 28 |

Growth counts are derived from capacity changes, including the first
allocation. Heap starts at four elements and region at one. Multiply by
passes for fresh and region. Reuse grows on the first pass only. Records
count logical region allocations, distinct from physical allocator calls.
Region reduced repeated-run cycles but increased sampled heap usage in every
case. The cold lint trace also took slightly more cycles. The space regression
and unproved failure behavior both weigh against adopting these substitutions.
