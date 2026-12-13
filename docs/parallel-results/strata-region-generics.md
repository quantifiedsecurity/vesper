# Source regions and allocator validation

This branch carries the work through `9acf1fcf9` onto `6a091156d`,
includes `main` through `365bdc78a` and
tracks [#7354](https://github.com/robot-head/vesper/issues/7354),
[#588](https://github.com/robot-head/vesper/issues/588),
[#610](https://github.com/robot-head/vesper/issues/610) and SYS-02.

## Using region storage

The existing `fn read[r: Region](...)` syntax binds a capability. Calling
`read[a: Region](...)` specializes it for the caller's region. Explicit
region arguments bind a prefix of the formal labels. Omitted labels flow
through an enclosing specialization by name. The package checker now runs
the same pass and maps errors in clones back to the original source.
Both type checkers resolve lexical brands before binding explicitly
written type arguments. This also applies at enum constructors and
`ChunkSeq::new`, where losing the element brand would hide mutations
from the rewind check.

An explicit region label in a closed effect row must resolve in the
caller, even if the caller has exactly one region. An unrelated label
cannot provide it. This also applies to the unspecialized suffix of a
partially specialized call. A missing region on a call produces E0401
at that call. A label used there does not declare the name for types
elsewhere in the function.

An ordinary user effect named `Region` keeps its own handler clauses.
The Stage 2 run and verifier replay inputs inspect the declaration's
linearity, generic count and complete operation list before assigning
any built-in semantics. A user operation called `used` still dispatches
to the user clause. Replay continues to decline built-in storage because
it cannot supply the required layout key.

The [executable example](../../tests/regions/storage.ves) uses all three
storage types. The following choices define the supported source operations.

| Expression | Result or effect |
| --- | --- |
| `r.ref(x)` | A fresh `RegionRef[r, T]` |
| `r.slice(x, ...)` | A nonempty, fixed `RegionSlice[r, T]` |
| `r.slots(x, ...)` | A fixed `SlotArena[r, T]` of initialized slots |
| `r.len(c)` | Fixed position count as `u64`, including vacancies |
| `r.at(c, i)` | Checked alias of a copy element as `RegionRef[r, T]` |
| `r.key(arena, i)` | Current generation as a `NodeId[r]` |
| `r.lookup(arena, key)` | Checked reference to an occupied copy slot |
| `r.remove(arena, key)` | Return the copy payload and invalidate the key and aliases |
| `r.insert(arena, i, x)` | Populate a vacant slot in place and return its new key |
| `r.get(h)`, `r.set(h, x)` | Read or replace a copy payload. On collections these select the first element. |
| `*h` | Read a copy payload through a box or reference. |
| `r.take(sink h)` | Consume a unique handle and return the payload. |

The name `r` brands the handle. The payload determines its mode.
[Unique collections](../../tests/regions/unique.ves) encode multiple
elements in a product, for example `RegionSlice[r, (Ticket, Ticket)]`.
One consuming take transfers all components to the caller. Exhaustion
then applies to each component. Indexing and incremental mutation require
copy elements. Payloads are allocated consecutively in a single chunk
after argument evaluation. The table costs a length word plus one handle
per copy element or one handle for the entire unique product. A packed
byte slice and arbitrary contiguous borrowed subviews remain open.

[Slot reuse](../../tests/regions/slots.ves) works with no spare space.
The allocation index locates the candidate entry. Checking the entire
handle rejects prior generations and keys from other arenas of the same
region. Access to a vacant slot and insertion into an occupied slot fault.
The [cycle example](../../tests/regions/cycle.ves) follows two links back
to the original slot and verifies that an update is visible through it.

## Rewind safety

The source checker requires a directly bound and consumed checkpoint in
one block. It tracks aliases and tuple components, conservatively classifies
other branded results created under the checkpoint, and rejects uses after
rewind or writes that could make a discarded allocation reachable (E0796).
A closure may capture a branded handle even if its own type has an empty
effect row. The checker treats such a hidden capture under a checkpoint
as a possible write to escaping state. It also rejects a rewind with a
live linear handle of the region (E0795).
This can reject safe programs, including some calls and indirect transfers
of a watermark. The former runtime case `fault_stale.ves` now fails checking.

In [StrataRegions.lean](../../lean/StrataRegions.lean), `checkCut_sound`
derives the three local rewind obligations from a finite summary of root,
edge and linear payload ages. The summary must cover the concrete graph.
`rewind_safety` proves by induction that every reachable cell remains
reachable with its contents unchanged, including through cycles. Roots
include results, remaining locals, mutable outputs and handler state.
`rewind_preserves_linear` covers even unreferenced linear obligations.
The model also checks consuming a cell, storing a young handle and renaming
labels injectively. `compileCut_covers` derives the coverage condition
from a well-formed checkpoint and the execution rules for the modeled
analysis. It covers aliases, simultaneous bindings, captures, both arms
of a branch, arbitrary loop iterations, publication and collection growth,
nested rewinds and scoped linear consumption. `checked_rewind` applies
this result to the reachable graph.

`plan_sound` projects an execution of a lexical block to the summary
pass. Each statement interleaves heap effects with simultaneous bindings.
`classify_sound` justifies retaining exact aliases and treating other
brand-carrying expressions conservatively. `accepts_iff_checkCut` proves
the single-pass verdict equivalent to the summary check.
`reachable_covered` covers the age of every concrete reachable address
even for rejected blocks. `accepted_block_safe` then preserves all live
reads and linear obligations.

`report_iff_free` proves that removing shadowed names on scope entry yields
the same verdict as collecting free names. `reads_covered` covers external
reads on any branch and across arbitrary loop iterations. `flow_covers`
projects those reads into the heap summary and `flow_reachable_covered`
extends the result to all reachable addresses. `flow_rewind_safe` then
establishes preservation of reachable reads and linear obligations for a
successful scan.

`bind_rows_eq` projects the Stage 2 table of live rows for all active
marks to the per-mark set used by Rust. It accounts for shadowing
and a pending batch of tuple components read in the old scope.
`bindCut_perm` makes this result independent of pattern traversal
order, even when a name repeats. If either binding might refer to
discarded storage, the read fails. `interval_scan_eq` proves the same
verdict across the whole interval while other marks come and go.
`interval_rewind_safe` applies the result to a mark that stays bound.

The CLI audit compares 24 concrete source verdicts with
kernel reduction of the corresponding Lean scans. `typed_covers` derives
the root summary for simultaneous source bindings from typed values.
`typed_reachable_covered` covers the age of every reachable address and
`typed_interval_safe` gives the rewind guarantee for a live checkpoint.
`CapShape` traverses payloads, products, parameters, results and latent
effect arguments. Its two predicates must agree with the Rust classifiers
on the types assigned by the checker in the source fixtures. The model
also classifies writes through
assignments, handler state, closure captures and calls. `observed_store`
establishes that publishing an edge into the region through any of the
modeled channels triggers a write observation. `checked_reachable_covered`
and `checked_block_preserves` combine the binding and publication proofs.

The pattern proof starts from the two sides of a binding separately.
`matched_components_safe` covers nested tuple projections, including
destructuring a name that denotes a whole aggregate. Each selection
may carry only a subset of the addresses in that aggregate.

`walk_free` proves that extending a trail of bound names on descent in
Stage 2 finds the same free uses as subtracting locals on return in Rust.
The two visitors use these different algorithms to inspect the suffix
of a rewind. `closure_read_covered` derives coverage for an actual
external read from typed occurrences, even if the name is shadowed
elsewhere in the closure. Either the visible signature carries the
region or the hidden-capture check fires.

`visitors_agree` relates Rust's running set of writes to Stage 2's second
pass over the interval. Both check the reads of each later initializer
before removing names shadowed by its pattern. `lexical_rewind_safe`
applies the preservation theorem if either visitor accepts.

The audit supplies the whole prefix of each enclosing block. Lean selects
the interval itself. `resolve_iff` proves that a mark is found exactly when
a direct acquisition precedes the rewind with no intervening close or
shadow of that binding. A later acquisition starts with an empty history.
`source_agreement` establishes agreement of the verdicts for the selected
interval. `source_reachable_covered` and `source_rewind_safe` start from
runtime pattern matching and give the coverage and preservation results
for this interval. All four kinds of roots may draw from the same suffix.

The heap trace in `Balanced` can spend many statements between allocation
and take. It tracks outstanding linear addresses separately from the list
of write sites. Taking a cell removes only its address. A nested rewind
has to retain the tracked cells. Finishing requires an empty list.
`crossing_takes` exercises two overlapping lifetimes that end in allocation
order. `balanced_reachable_covered` and `balanced_rewind_safe` apply the
coverage and preservation results to such traces, including writes that
grow a collection or create a cycle.

`ScopedExpr` retains the types and modes of call arguments, the receiver,
scopes, branch arms and loop bodies. The audit constructs this tree
independently of Rust's write visitor. Lean computes free names and
captures, selects the last argument of a storing method, and derives
the ordered list of reported locations. The audit compares this list
with the executable visitor, including duplicates. It also checks both
inclusions against Rust's free-name set for each function body.

`publication_site` derives a write site from an operation that publishes
an edge. `performs_prepend` and `scoped_trace` derive the whole-block
trace from expression evaluation, even when one arm is skipped or
the same loop body runs repeatedly. `scoped_reachable_covered` and
`scoped_rewind_safe` give coverage and preservation for this execution.
They derive membership of executed writes in the list the scan computes.

`owners_agree` compares the Rust environment of visible bindings with
the Stage 2 lookup of the most recent binding. A move at the empty
path consumes a whole owner. Moving a field still leaves the binding
visible. `performs_region` proves the brand of pending addresses by
induction on execution.

`performs_tracked` follows each new linear address through local bindings
and temporary operands. A whole move hides the old value. Pair formation,
destructuring and taking a cell keep the owners of the remaining fields.
`shadow_clear` and `spent_clear` use the move paths and the erased type
to exclude loss of a live cell on rebinding and scope exit. At a statement
boundary there are no temporaries, so `at_boundary` derives `OwnedBy`
for the rows computed from the surviving locals. `owners_exhausted` gives
an empty pending list when either ownership scan accepts. The execution
rules no longer assume `OwnedBy` at the cut.

`CutTrace` retains outstanding obligations when the owner scan reports
E0795. The root and edge checks still apply. `scoped_all_covers` and
`scoped_reachable_covered` therefore cover rejected rewinds without an
assumption that the owner table is clear. `decideRewind` selects the
checkpoint and combines both scans. `decision_agrees` relates the result
to the two visitor algorithms. `decision_safe` derives `CanRewind` from
the combined decision and the scoped execution. The audit interns names
once per source module and joins each typed interval with the owner
table captured at its span for the same region. A universal proof that
the executable compilers translate every AST to these rules and satisfy
their typing and execution premises remains open.

`blockTable` maintains all checkpoint columns together. As in Stage 2,
the index counts only checkpoint openings. The saved start of the
interval counts all statements. `table_height` and `table_position`
prove both counts, and `table_index` bounds each live index and its
saved position. Each step binds against the
old table before installing simultaneous shadows. `table_fresh` and
`table_projects` show that a new column starts empty and that looking up
a live one yields the same young names as a scan from its own checkpoint.
`tableDecision` scans writes from that position and checks the remaining
reads and linear owners. `table_decides` proves equality to `decideRewind`
on every modeled prefix, including a missing mark. `table_safe` derives
the originating checkpoint, its interval and safe rewind from acceptance
and a scoped execution. `table_reaches` covers every reachable address
even if the owner check would reject. A direct commit retires the
column in both the model and the Stage 2 block scan.

The Rust audit now passes the method name, direct binder, argument
names, nominal type heads and effect rows to Lean. The kernel computes
which calls open and close columns. `mark_code_eq` relates the Rust
optional label to the Stage 2 encoding of absence as zero and a present
label as its successor. It checks the type arity, row tail, effect count,
name, arguments and label. `typed_decisions`, `typed_safe` and
`typed_reaches` lift the decision, safety and coverage results to those
statement inputs. Inference of the supplied types and the correctness
of the projection from the original compiler data are outside the proof.

The compilers keep one set of discarded names for the entire block.
When two rewinds invalidate the same name, a subsequent read yields
one diagnostic pointing to the later rewind. Its absence at the first
rewind cannot establish that the earlier cut was safe. `flowScan`
checks reads before clearing shadows and combines all invalidations.
`flow_split` separates the influence of earlier and later discards
without a disjointness assumption. `flow_direct` and `flow_at` derive
the individual table decisions from a successful scan, with the suffix
computed from the same typed statements. `flow_safe` then proves the
rewind guarantee at each direct site, and `flow_reaches` proves that
any reachable young address forces rejection of the whole block.

The Rust visitor maintains a map from each live mark to its region,
young names and ordered write spans. `rustScan` updates that map after
each initializer. `cut_invariant` proves that every live entry has the
region and young names of its own interval and that an empty write list
means precisely that the interval has no publishing write. `close_agrees`
relates consuming a cut to inspecting a Stage 2 column. `scans_agree`
then proves equal whole-block decisions for every common typed input.
`rust_rewind_safe` and `rust_reaches` lift safety and coverage to the
incremental visitor under the same execution premises. In test builds
the Rust visitor can export each actual cut immediately before consuming
it. The kernel compares its brand, membership of every interned name
and the entire list of spans. This checks the projection on the corpus.
The correspondence of arbitrary ASTs and inferred types to those inputs
still requires proof.

The evaluator and JIT register linear byte allocations and detect outstanding
obligations on rewind, close and abandoned execution. Native lowering
unwinds open regions in reverse order on non-resuming handler exits and
clears each closed identity so a resumed path cannot double free. A
negative fixture elicits E0402 and E0410. Feeding its typed world into the
unoptimized evaluator, JIT and linked executable independently detects
the outstanding obligation, including exit status 70 from object output.

## Stage 2

The AST pass specializes the original function body at each distinct
combination of region arguments. It substitutes labels simultaneously,
retains implicit suffixes and diagnoses capture or repeated targets with
E0799. The standalone checker and Stage 2 now share the post-check in
`@vesper/check-lower-input`. It scans nested writes, including calls with
mutable arguments, and computes the ages of all tuple sources before
shadowing any of their names. The pass records the original locations of
specialized expressions before removing unreferenced bodies. This keeps
both spans in E0796 and avoids duplicate reports for identical instances.
Both compilers also track regions inside a function's effect arguments.
[An escaping latent brand](../../tests/regions/reject_effect_brand.ves)
now gives E0791.

For an unsupported output contract, the checker can still prove that
[a call writes a discarded handle to its destination](../../tests/regions/reject_out.ves).
It uses a private AST, retaining the annotated type of uninitialized
storage and treating output arguments as mutable places. Only a
rejection can escape this probe. An empty rewind scan alone cannot
certify the contract.

The finite contract verifier now evaluates scalar assignments across
checkpoint, commit and rewind on an empty region. It matches the
receiver against the lexical label and stores the handler expression
identity in the mark. Core typing and the ownership walk still check
its use. Typed integer literals must match the verifier's width.
The verifier distinguishes ordinary locals from output storage and
reports overlapping initialization at the second call. For an early
read it finds the unique Place IR read with the same source span and
uses the lowered root name in E1595. When a lifted region body passes an
outer destination as `out`, the body reports the missing fresh storage
before the caller reports the handler boundary. Even an unused visible
destination is in the handler's aliases. A mark in an enclosing region
does not by itself prevent a local destination in the inner body.
Unsupported storage types, ambiguous reads and deeper captures can
still cause `source-contracts` declines.

The block scan retires the matching watermark column on either
`commit` or `rewind`. Only a rewind invalidates its young handles.
A commit inside an outer checkpoint leaves the outer ages intact.

Core typing defers rewinds that may retain linear storage to the ownership
walk. It checks the enclosing function's mode bounds and remembers the
types of live bindings, including nested products. A move of the whole
collection discharges its obligation. A [live nested
arena](../../tests/regions/reject_live.ves) yields E0795. Checked lowering
requires a successful ownership proof for each deferred site.

At an abortable operation the ownership walk now reports the initializer
and full type of every linear handler state crossed on the way to the
catching handler. The handler that catches the request keeps its state.
Calls to a continuation check the effects inferred for the suspended
body and return clause. Clause bindings start fresh while the depths
of enclosing handlers stay in scope. An unresolved effect still causes
the walk to decline if state might be lost.

The evaluator, JIT, Wasm component and Linux native executable returned 42
for [storage](../../tests/regions/storage.ves), [unique](../../tests/regions/unique.ves),
[slots](../../tests/regions/slots.ves), [cycle](../../tests/regions/cycle.ves),
[partial specialization](../../tests/regions/partial.ves),
[first-element access](../../tests/regions/first.ves),
[nested aggregates](../../tests/regions/nested.ves),
[closure reads](../../tests/regions/captured.ves),
[generic copy payloads](../../tests/regions/generic_copy.ves),
[explicit type arguments](../../tests/regions/explicit.ves),
[sequence growth](../../tests/regions/growth.ves),
[consuming both sides of a checkpoint](../../tests/regions/consumed.ves),
[nested tuple moves](../../tests/regions/nested_take.ves),
[a pure closure crossing shadowed regions](../../tests/regions/identity.ves),
[repeated slot updates in a loop](../../tests/regions/churn.ves),
[slot reuse above byte 2,048](../../tests/regions/wide.ves),
[four permuted frames](../../tests/regions/weighted.ves) and
[reusing a frame after rewind](../../tests/regions/reuse.ves).
Rewind restores the saved cursor exactly. It cannot reclaim an older slot
just because taking newer elements exposed it at the end of the region.
Both evaluators consult the enclosing Place IR function's mode bounds
before grouping unique products or recording linear obligations. This
distinction matters even when the layout comes from the runtime value.
The Stage 2 CLI routes source-file `jit` through its evaluator. The
Rust JIT, Wasm components and standalone native objects give independent
execution results. A [retired key](../../tests/regions/stale_key.ves),
a [captured reference to a retired slot](../../tests/regions/stale_capture.ves)
and a [reference in a sequence after slot reuse](../../tests/regions/stale_growth.ves)
produce a stale-handle diagnostic in the evaluator and JIT, an
`unreachable` trap in Wasm, and status 70 from the Stage 2 native object.
The latter reports status only.

The loop test exposed an ordinary Wasm return that reset the heap while
the free list still pointed into the discarded range. A second region
could overwrite a recycled slot with its own allocation table. The
backend now removes those entries before restoring the cursor. Older
free slots remain available. The smaller `region-scalar-reclamation`
case and the loop program both trapped before this change and return
42 with the rebuilt Wasm backend.

Standalone native objects encode an aligned payload offset and the
generation word index in 21 bits, leaving 42 bits for the epoch and one
for vacancy. The indexed-reference tag uses the low bit of the payload
offset. This addresses the full 4 KiB frame. The target still checks the
combined size of the region, stack homes, alignment and spills. The
wide example failed to compile with the earlier 2 KiB limit. Passing its
retired key to lookup after reuse gives status 70.

The native compiler passes the requested region pointers in effect-row
order. A lifted body stores its own frame and borrows the outer frames
it uses. The call graph distinguishes the ordered labels and brands
when reusing a compiled target. The planner follows each owner through
calls and nested regions independently, charging it for all allocation
sites. The four-region test permutes the arguments twice and weights
the four loads differently. Limiting the third lexical region to one byte
forces a rejection. On AArch64 an excess hidden argument uses the same
stack-load prefix as an ordinary integer argument.

Reclamation requires a statically replayable timeline. The planner tracks allocation
identities through nested tuple operands and destructuring. It reserves
the peak live prefix of a proven timeline. The reuse example allocates
three 1,416-byte collections successively while preserving an older box.
Summing all sites used to reject this example. For shared frames the
planner follows each charging block's successors and propagates the
possibility of repetition through borrowed calls. With no repetition
it reserves the sum of the allocation charges. A loop can update a
preallocated arena without increasing its reservation.

For [repeated allocations](../../tests/regions/repeated.ves), the
native backend reserves all whole words in the declared bound. The
header holds the byte cursor in the low 12 bits and the usable limit
above it. A helper receives this header by address. Before touching
the payload, both single and collection allocations compare the
unpacked sum with that frame's limit. The full-frame case cannot
wrap into the limit bits. The example keeps its first reference live
across two helper calls and a loop allocating two slices, then reads
back the exact charge of 104 bytes. A bound of 103 bytes faults.
[Exhaustion in a helper](../../tests/regions/loop_bound.ves) also exits
with status 70. The default 1 MiB bound cannot be reserved on this
stack. A shared frame with repeated charges and a consuming take still
declines because reclaiming a suffix can change which allocations fit.

For [local reclamation in a loop](../../tests/regions/balanced.ves),
the native compiler replays the entry block once. Each other basic
block may push, release and rewind local allocations if it restores
the original stack of allocation identities before the next edge.
The top identity distinguishes zero-byte checkpoints at the same
cursor. Bindings and temporary identities start empty at every block.
Writes clear binding identities before any subsequent read. A take
or rewind whose origin is unknown still declines. The example keeps
an older reference live while each iteration rewinds a two-element
slice and consumes both linear tickets from a new slot arena.

The backend can inline a
local copy closure reading an integer through a region handle, checking
the generation on invocation. Indirect calls in shared frames require
a closed empty effect row after this expansion. A pure identity closure
can thus return a handle to its caller without accessing the frame.
A nested region with the same name routes reads of the outer handle
by its normalized brand. Sequences of copy handles retain the full
generation word.
Pure helpers without mutable arguments can select a handle without
changing the cursor. The backend does not infer an allocation identity
for their results. Its support does not extend to all
dynamic call graphs. Target frame, ABI and proof budgets still apply. Cross-target corpus object
generation alone establishes no native execution result on those hosts.

## Allocator and host checks

The default `vesper-alloc` build uses Vesper for monomorphic region and
vector bookkeeping. Rust bookkeeping lives in the compiler bootstrap seed.
Typed wrappers, memory access, destructors, host collections, virtual
memory and the atomic remote queue still use Rust.

`aspect ci flip-gate -- vesper-alloc` passed both Cargo suites and found
zero differences on 5,380 trace observations. The traces exercise byte
growth, release, stale handles, nested marks, failed linear rewinds,
vector growth and allocation limits. Nine ABBA epochs per workload on
Linux x86-64 with `-C target-cpu=native` gave these median Vesper/Rust
time ratios on a shared host. [#7365](https://github.com/robot-head/vesper/issues/7365)
tracks the regressions.

| ABBA workload | #7365 baseline | First run | Single resize | Slot reuse | Fewer reads | Other tests paused |
| --- | ---: | ---: | ---: | ---: | ---: | ---: |
| Vector push | 4.42× | 1.14× | 1.19× | 1.27× | 1.02× | 1.16× |
| Values | 2.98× | 2.48× | 2.33× | 2.40× | 2.18× | 2.24× |
| Bytes | 5.49× | 3.95× | 3.61× | 3.16× | 2.40× | 2.70× |

Each column after the baseline used
`aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-gate.json`,
then the same command with `/tmp/alloc-repeat.json`, `/tmp/alloc-fast.json`,
`/tmp/alloc-placement.json` and `/tmp/alloc-isolated.json` respectively.
All five runs passed both suites with zero differences. The last two runs
used identical allocator code. Pausing the concurrent compiler checks
for the last run gave intervals of 1.08–1.21×, 1.54–2.88× and 2.36–4.80×.
Vector push was below the 1.50× reference. Values and bytes remain slower.
A sixth run with the shared lookup below,
`aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-ranges.json`,
passed both suites with 0 differences on 5,380 cases. It measured
1.28× [1.06, 1.38] for vector push, 2.18× [1.93, 2.33] for values
and 2.78× [2.70, 2.99] for bytes. The host was shared, so small
differences between runs are inconclusive.
An additional experiment omitted reads of unused element counts. It
passed the gate (`/tmp/alloc-views.json`) but gave 1.27×, 2.32× and
3.46×. Five paired repeats on CPU 3 gave median candidate/current
ratios of 1.023 for values and 1.014 for bytes. The experiment was
discarded.

The common read path returns a two-word range after the same slot,
generation, kind and liveness checks. A null address requests the full
fault from the existing lookup. The backing only supplies non-null
addresses. Previously the host decoded a tagged result containing five
fields on every byte read, including element capacity and flags. Separate
value and byte lookups and a shared range lookup both matched the seed
on 5,380 cases. Repeating the paired measurements against the previous
port gave the following median ratios.

| Candidate / previous port | Values | Bytes |
| --- | ---: | ---: |
| Separate lookups | 1.006 | 0.819 |
| Shared range | 1.004 | 0.824 |

The shared implementation keeps one new ABI entry. To reproduce,
build `region_abba` with `RUSTFLAGS="-C target-cpu=native" cargo +1.100.0 build --locked --release -p vesper-alloc --example region_abba`
at `66bc29ceb` and with the change. Save the binaries as `previous` and
`candidate`. Run `taskset --cpu-list 3 ./candidate driver ./previous ./candidate bytes`
and the same command for `values`. Alternate argument order over five
runs and orient all 45 paired observations as candidate over previous.

The vector fast path avoids a tagged growth request for one element.
Rewind skips destructor-free suffixes when no linear obligations remain.
Slot insertion reuses initialized word storage. Only a previous element
buffer or frozen slice can leave element fields to clear, including a
relocated vector whose ownership bit was cleared. The allocating call
returns the serial and address it just assigned. The current chunk's
cursor also comes from the fit check. A separate slow path searches
spare chunks. `cargo +1.100.0 test --locked -p vesper-alloc -p vesper-alloc-seed --test region --test collections`
passed on both implementations, including a finalizer test that reuses
a relocated buffer and its frozen successor for different kinds of payload.

The current-chunk fast path for bytes and values has no finalizer or
linear obligation. Vesper checks the maximum allocation count, next
serial, alignment, size and available space before advancing the cursor.
It uses the same slot publication code as the normal allocation path.
A miss leaves the book unchanged and requests a full allocation. That
path also handles outstanding actions, spares and new backing storage.
The warmed-chunk test checks failure atomicity, the allocation limit,
rewind and typed-handle invalidation after reuse by a byte allocation.

To compare with the previous port, repeat the CPU 3 paired procedure
above using `ba3bf032b` as the previous version. The candidate took
0.752× as long for values and 0.704× for bytes (45 pairs each, other
compiler jobs running). For the two gate runs below those jobs were
paused. Each command passed both allocator suites and the differential
with zero differences on 5,380 cases. Each workload ran nine ABBA epochs.

| Workload | `aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-bump.json` | `taskset --cpu-list 3 aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-bump-pin.json` |
| --- | ---: | ---: |
| Vector push | 1.31× [1.06, 1.58] | 1.34× [1.02, 1.46] |
| Values | 1.37× [0.92, 1.64] | 1.21× [1.01, 1.31] |
| Bytes | 1.41× [1.09, 1.86] | 1.60× [1.41, 1.84] |

The next experiment replaced the shared book argument with a borrowed
slice of its slot table. The generated wrapper stopped copying the book
but had to prepare a slice descriptor. This took 1.059× as long on
values and 1.041× on bytes over 45 pairs each. The branch retains the
book argument.

The typed Rust wrapper now calls a cold helper for full error details
only if the short range lookup fails. The byte accessor can inline into
its caller. All lifetime, serial and kind checks still run in Vesper.
Repeat the paired procedure with `bb5dafbed` as the previous version
and seven runs per workload. The candidate took 0.911× as long for values
and 0.889× for bytes, with 63 pairs per workload.

All four subsequent runs passed both test suites and all 5,380
differential observations with zero differences. Run
`aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-cold.json`,
then `taskset --cpu-list 3 aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-cold-pin.json`.
Repeat the second command twice with `alloc-cold-pin2.json` and
`alloc-cold-pin3.json`. Each entry is a nine-epoch ABBA median relative
to the Rust seed, followed by the gate's interval.

| Run | Vector push | Values | Bytes |
| --- | ---: | ---: | ---: |
| Unpinned | 0.98× [0.62, 1.60] | 1.13× [0.88, 2.01] | 1.13× [0.91, 1.76] |
| CPU 3 | 1.26× [1.05, 1.49] | 1.15× [1.07, 1.25] | 1.37× [1.22, 1.64] |
| CPU 3 repeat 1 | 1.26× [0.97, 1.52] | 1.10× [1.03, 1.22] | 1.42× [1.23, 1.84] |
| CPU 3 repeat 2 | 1.04× [0.87, 1.42] | 1.07× [1.03, 1.37] | 1.48× [1.22, 1.59] |

All three pinned byte medians fell below the 1.50× reference. Their
intervals still cross it.

The next change keeps the full placement call, error buffers and retry
outside the inlined path for a warmed chunk. Repeat the paired procedure
with `31c406399` as the previous version, alternating order over seven
runs per workload. The candidate took 0.922× as long for values and
0.925× for bytes over 63 pairs each. The Vesper book still performs
the same allocation checks and the default implementation is unchanged.

Run `taskset --cpu-list 3 aspect ci flip-gate -- vesper-alloc --json /tmp/alloc-inline-pin.json`
and repeat with `alloc-inline-pin2.json` and `alloc-inline-pin3.json`.
Each run passed both test suites with zero differences on 5,380 cases.
Each cell gives a nine-epoch median and interval relative to the Rust
seed with `RUSTFLAGS="-C target-cpu=native"` on Linux x86-64.

| Run | Vector push | Values | Bytes |
| --- | ---: | ---: | ---: |
| CPU 3 | 1.14× [1.06, 1.33] | 1.46× [1.29, 1.70] | 1.38× [1.26, 1.58] |
| CPU 3 repeat 1 | 1.28× [1.17, 1.35] | 0.99× [0.95, 1.09] | 1.30× [1.22, 1.41] |
| CPU 3 repeat 2 | 1.25× [1.20, 1.28] | 1.01× [0.98, 1.03] | 1.28× [1.22, 1.37] |

The census uses the median of the three run medians for each workload.
Compiler tests ran concurrently on the shared host. The first run's
intervals for values and bytes still cross 1.50×. Keep #7365 open.

Remote frees publish batches with release compare-and-swap. The owner
detaches a list with an acquire swap. Pools retain nodes until heap teardown
and reuse them for both claimed and unbound senders. Claiming and parking a
shard still take a mutex. Counting allocator tests cover warmed steady state.
The concurrent drain and recycle test passed Miri, including a run with
strict provenance and an increased preemption rate.

The Windows reservation keeps its original release address, aligns the
usable base to 2 MiB when requested, and places the optional guard at the
usable end. `AlignedOnly` makes no physical large-page guarantee. Both
allocator packages passed all-target Clippy for `x86_64-pc-windows-msvc`.
The automatic Windows job now runs the arena, sharded and allocation-counting
suites against their shared host implementation. A separate invocation of
`cargo test --locked -p vesper-alloc-seed --lib windows_reservation_page_states`
uses `VirtualQuery` to observe the reserved suffix, 64 KiB commit step,
partial decommit, zero on recommit, guard protection and release at both
the original and guard addresses. Native execution remains pending on
[PR #7395](https://github.com/robot-head/vesper/pull/7395).

## Focused verification

- `cargo +1.100.0 test --locked -p vesper --test regions --test regions_backends --test source_contracts --no-fail-fast`
  passed 56 region tests, including evaluator, JIT and executable comparisons
  with the four-region, repeated allocation, local reclamation and loop exhaustion programs,
  and 21 source-contract tests. With `VESPER_LEAN` set as below,
  `cargo +1.100.0 test --locked -p vesper --lib -- --test-threads=1 --nocapture`
  passed all 188 library tests in 43.25 seconds with the whole-block audit.
- `VESPER_LEAN=/tmp/lean-4.35.0-linux/bin/lean cargo +1.100.0 test --locked -p vesper --lib regions::proof::checked_type_trees_agree_with_lean -- --exact --nocapture`
  passed in 73.30 seconds for 4,717 checked type and label pairs with
  479 distinct reductions, 100 ownership tables (two E0795 rejections),
  71 scoped bodies, 301 ordered lists of diagnostic locations,
  500 distinct write decisions and 50 rewind sites. Twenty-one passed
  the interval scan, twenty-four failed a write or use check and five
  had no direct live mark. Both decision procedures matched all 50
  expected results by kernel reduction, including one rejection by
  ownership alone. Both classifiers agreed with Rust on 116 distinct
  type heads, eight of them watermarks. The CLI audit checked 170 theorems
  against the permitted standard axioms. Both CLIs also agreed byte for
  byte on twelve scope-exit and shadowing checks for linear refs, slices
  and slots. Six rejected with E0302. Kernel reduction checked the
  corresponding `canBind` and `spent` decisions.
  The library rerun with `balanced.ves` covered 4,777 type and label
  pairs, 120 type heads (nine watermarks), 114 owner tables, 72 scoped
  bodies, 302 ordered location lists, 500 write decisions, 51 combined
  decisions and 46 complete blocks. Fourteen blocks passed. The overlap
  cases cover a read after two rewinds, a shadow that restores an
  older reference, and an invalid read in the shadowing initializer.
  Running `vesper check <file> --json` on the three overlap cases in
  both CLIs gave byte-identical results. The two E0796 diagnostics
  pointed to the second rewind at 188..204. Only the older reference
  passed. The inputs used the same source layout as the audit with
  each statement on a separate line.
  At `59d502c11` the full library test took 52.78 seconds. It matched
  the incremental scan on the 46 resolved cuts, the five missing cuts
  and all 46 blocks. The block comparisons check both scans against the
  compiler, including overlapping rewinds.
- With `VESPER` set to the absolute path of `target/debug/vesper` and
  `VESPER_LEAN` set as above, the following passed all 48 tests.

  ```text
  cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_regions --test converted_regions_backends --test regions_backends -- --test-threads=1
  ```

  The rerun at `59d502c11` passed all 48 tests and audited 177 theorems.
  `/tmp/lean-4.35.0-linux/bin/lean -DwarningAsError=true lean/StrataRegions.lean`
  passed separately.
  All 36 sources in `converted_regions` passed with the rebuilt Rust-free
  CLI too. None needs an expected decline for #2922. In a separate
  comparison, `vesper check <file> --json` matched Rust on 41 sources.
  The encoded checker fields also matched byte for byte in two Wasm
  batches of 23 and 18 sources. The single batch exhausted host memory.
  The explicit region argument for an effect-row binder from
  [#7002](https://github.com/robot-head/vesper/issues/7002) now passes
  both CLIs. Each returned 1 with a same-named region in scope.
  `cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_regions --test converted_stage2_gaps -- --test-threads=1`
  passed all 37 active cases. The two unrelated ignored tests remain.
- `cargo +1.100.0 test --locked -p vesper-alloc -p vesper-alloc-seed --lib --tests --no-fail-fast -- --test-threads=1`
  passed all 466 tests across 28 Linux test binaries, including the
  default port and bootstrap seed.
- `cargo +1.100.0 test --locked -p vesper-alloc --no-default-features --test implementation --test region --test arenas --test sharded --test zero_alloc`
  passed with the Vesper implementation selected.
- `cargo +nightly miri test --locked -p vesper-alloc-seed --test sharded concurrent_senders_race_with_detach_and_recycle`
  passed. The Linux seed run also passed all 62 tests in `arenas`, `sharded`
  and `zero_alloc`.
- `aspect crate alloc check` passed and detected the deliberately divergent
  placement, watermark and vector builds.
- `cargo +1.100.0 test --locked -p vesper --test self_host_run region_payloads_match_rust -- --exact --nocapture`
  passed all 150 comparisons of the Rust and Vesper evaluators on 25
  programs with six optimizer and fuel configurations in 119.79 seconds.
  The rerun at `a7390b8ac` passed all 156 comparisons on 26 programs
  in 77.98 seconds, including the loop with two kinds of reclamation.
  Concurrent JIT and CLI builds exceeded the host memory limit. The
  evaluator test uses the smaller Place IR harness and the separate
  source checks exercise the full compiler.
- `cargo +1.100.0 test --locked -p vesper --test self_host_checked_diagnostics region_argument_diagnostics_match_rust -- --exact --nocapture`
  passed both E0799 examples, comparing the full rendered rows and encoded
  field data. `region_ownership_diagnostics_match_rust` matched all
  twelve sources, including 22 diagnostics. The older test for nine
  operation errors permitted one decline. A rejected `get` on a linear
  payload had an argument error, a discarded result and an outstanding
  owner. The ownership pass now preserves the two core errors before
  reporting the owner at scope exit. Rust and Stage 2 matched on all
  nine JSON results and all nine encoded field blocks. The test now
  requires both comparisons and allows no declines.
  Nine additional watermark probes matched Rust's encoded fields. These
  include a moved mark, repeated consumption, reuse after commit and
  shadowing an unconsumed watermark. Stage 2 now tracks restrictions on
  jumps through a region or handler separately from outstanding argument
  loans. The previous test declined shadowing even outside an argument.
  The self-hosted checks `region_rewinds_match_rust` and
  `ownership_programs_certify` also passed.
- The merged checker matched all 15 region ownership cases, including
  26 diagnostics and 17 help texts, with no declines. The two E0799
  cases and nine operation cases still passed. The same run caught a
  stale expectation after #7434 added linear handler state. A Wasm
  probe of `checked_fields` passed valid state on to post-checks and
  matched Rust's E0302 and E0303 for dropping and moving state twice.
  It declined an abort that Rust diagnosed with E0402.
  The updated `scalar_handler_state_preserves_linear_obligations` test
  in `self_host_checked_diagnostics` checks all four cases. The rerun
  passed all six tests in 1,254 seconds with
  `cargo +1.100.0 test --locked -p vesper --test self_host_checked_diagnostics -- ownership_rules_certify_or_decline linear_sources_match_or_decline scalar_handler_state_preserves_linear_obligations region_ownership_diagnostics_match_rust region_argument_diagnostics_match_rust region_operation_errors_match_rust --test-threads=1 --nocapture`.
  At `9f78ede30` all nine tests passed in 1,487.55 seconds with
  `cargo +1.100.0 test --locked -p vesper --test self_host_checked_diagnostics -- ownership_rules_certify_or_decline linear_sources_match_or_decline scalar_handler_state_preserves_linear_obligations region_ownership_diagnostics_match_rust region_argument_diagnostics_match_rust region_operation_errors_match_rust handler_abort_and_unknown_operation_rows_match_rust_or_decline bindings_kept_by_a_catching_handler_match_rust_or_decline unresolved_method_preserves_the_linear_receiver --test-threads=1 --nocapture`.
  The checker now matches E0402, including the state initializer and
  suspended operation. The strict region tests all matched. The broader
  handler, linearity and ownership tests allowed declines.
  The nine-test rerun during the label fix passed in 945.77 seconds.
  On the checker sources at `6b8a6ce1f` the command
  `cargo +1.100.0 test --locked -p vesper --test self_host_checked_diagnostics -- region_operation_errors_match_rust a_missing_region_at_a_call_does_not_bind_the_name_in_a_type region_argument_diagnostics_match_rust region_ownership_diagnostics_match_rust --test-threads=1 --nocapture`
  passed all four tests in 962.94 seconds. The 17 operation inputs
  require exact agreement on diagnostic rows and structured fields.
  Eight cover missing labels, including a wrong single label, an omitted
  suffix, two absent arguments and a branded result. The 15 ownership
  cases again matched all 26 diagnostics and 17 help texts. The separate
  input using the missing label in a local type must either match both
  Rust errors or decline at type validation. The probe declined there.
- `cargo +1.100.0 test --locked -p vesper --test self_host_check_post_checks output_rewinds_report_only_proven_rejections -- --exact --nocapture`
  passed in 1,312 seconds. A Wasm probe of `checked_all` matched all
  171 bytes for the E0796 output publication and 129 bytes for a missing
  assignment (E1595). The two CLIs reported E0796 at 195..221 with
  the related rewind at 231..250 in `reject_out.ves`.
  On `17d5e04bd` the expanded scalar cases also passed in 1,220.49
  seconds.
- `cargo +1.100.0 test --locked -p vesper --test self_host_check_post_checks -- output_rewinds_report_only_proven_rejections committed_marks_retire_without_discarding_their_handles --test-threads=1 --nocapture`
  passed both tests in 1,138.25 seconds. The checks compare all packed
  diagnostic fields with Rust, including the generated slot name after
  inserting a binding and both errors for a captured output. They also
  cover reuse of a consumed mark, commit followed by shadowing and a
  nested commit that leaves a handle young for the outer rewind.
- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test seed_runner stage2_preserves_region_runtime_across_reclamation_and_copy_reads -- --exact --nocapture`
  passed with seventeen valid programs, fourteen [rewind
  rejections](../../tests/regions/rewind_cases.txt), three extra E0796
  cases for sequence growth, publication and state, malformed `NodeId`
  arity (E0797), a cross-brand argument (E0792), a live nested payload
  (E0795), a latent brand (E0791), two E0799 rejections and three
  stale handle traps. The new consuming example initially
  returned a signed 42 to the unsigned Wasm gate. It now uses the same
  unsigned result type as the other fixtures. All seventeen examples passed
  Stage 2 `vesper check <file> --json`, `vesper run <file>` and
  `vesper jit <file>`. Running
  `vesper build <file> --target wasm32-wasip2 -o <out.wasm>`
  and `wasmtime run --invoke 'main()' <out.wasm>` reproduced all
  sixteen results and all three traps before the Wasm return fix. The
  seventeenth program, `churn.ves`, passed the rebuilt seed gate and
  a direct Stage 2 build. The smaller scalar-return test also passed
  a direct build. At `9f78ede30` the full region gate passed again in
  256.52 seconds, including `region-scalar-reclamation`. The rebuilt
  CLI at `31c406399` compiled `churn.ves` to a component that returned
  42 under Wasmtime. The same CLI checked `weighted.ves`, returned
  42 from both `run` and `jit`, and built a `wasm32-wasip2` component
  whose `main()` returned 42. On the sources at `17d5e04bd` the expanded
  gate passed with 18 valid programs in 291.68 seconds.
  The next run took 181.97 seconds with 19 valid programs and four traps.
  The Rust-free CLI also checked `repeated.ves` and `loop_bound.ves`.
  Its evaluator returned 42 and a capacity error respectively.
  Under Wasmtime the components returned 42 and trapped on `unreachable`.
  For `balanced.ves`, the CLI component built by the test-engine run
  returned `[]` for `check --json` and 42 for both `run` and `jit`.
  Its Wasm build returned 42 from `main()` under Wasmtime.
  The expanded seed gate at `a7390b8ac` took 167.87 seconds and
  passed with 20 valid programs, four traps, the scalar-return test
  and all the expected rejections. The rerun on the checker sources
  at `6b8a6ce1f` passed in 177.79 seconds. The evaluator comparison
  `region_payloads_match_rust` passed again in 81.45 seconds.
- `WASMTIME_BIN=/tmp/wasmtime/wasmtime cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_native_objects -- --exact --nocapture`
  passed. The native corpus compiled 164/164 objects per target on
  x86-64 and arm64 Linux, x86-64 and arm64 macOS and x86-64 Windows MSVC.
  The new region objects were linked and executed on x86-64 Linux.
  `aspect ci qualify-cranelift-replacements` passed in 6 minutes 38 seconds
  with the loop changes. All seventeen positive region fixtures, two
  additional closure and lexical identity cases and four fault cases
  ran on Linux. Two attempts to repeat an allocation in a loop were
  declined, including a call charging the caller's frame. All 9,600 AArch64
  comparisons passed under QEMU. This required `binutils-aarch64-linux-gnu`
  and `qemu-user` in addition to Wasmtime. Repeating the qualification
  on `17d5e04bd` took 9 minutes 55 seconds. It included the four-region
  fixture and the additional capacity refusal. Two scratch probes with
  seven and nine borrowed region pointers plus an integer argument
  returned 31 and 48 respectively in the evaluator and on Linux x86-64.
  For the nine-pointer case the AArch64 Linux object linked with a
  minimal exit stub and returned 48 under QEMU.
  With the bounded cursor and native checker fixes, qualification
  passed in 8 minutes 35 seconds. The region fixture loop linked and
  ran 22 successes and seven faults, including the one-byte shortfall
  for the two slices, a full 32-byte loop and exhaustion after 16
  bytes through either a direct allocation or a helper. Both repeated
  allocations with the default 1 MiB capacity declined. The separate
  bound-fault check also verified stderr. The AArch64 scanner passed
  all 9,600 comparisons. Additional AArch64 Linux objects under QEMU
  returned 42 for the 104-byte case, 70 for 103 bytes, and 32 and 70
  for the direct and borrowed loops at 32 and 16 bytes respectively.
  The x86-64 Linux executions gave identical results.
  After converting the region header shift count to `u32`, qualification
  at `7c63b82f8` passed again in 6 minutes 4 seconds, including all
  164 objects on each of the five targets and 9,600 QEMU comparisons.
  The earlier native compiler declined `balanced.ves`. With the
  basic-block replay change, the combined test and its take-only and
  rewind-only variants returned 42 on x86-64 Linux and AArch64 QEMU.
  Both targets declined the 47-byte bound and the variant that
  committed the slice instead of rewinding it in a 512-byte region.
  The qualification at `a7390b8ac` took 8 minutes, including a pause
  of about 143 seconds during the CLI corpus run to stay within the
  host's memory budget. The Linux region loop ran 23 successes and
  seven faults. The five corpus totals were again 164/164 each and
  the AArch64 scanner passed all 9,600 comparisons.
  The rerun at `6b8a6ce1f` passed in 5 minutes 8 seconds with the
  same five corpus totals and 9,600 AArch64 comparisons.
- `target/debug/vesper check packages/vesper-stage2-native --json`
  returned `[]` at `7c63b82f8` and again after the block replay change
  at `a7390b8ac`. The original run found 26 errors.
  The region changes specify the operation arity and failure route types
  and compute the element stride from the payload layout. The other
  native modules now initialize the sequence owner fields, check the
  buffer size before multiplying and use checked lookups for string
  metadata. The Rust checker also required the explicit type for the
  output-read slot in `@vesper/check-lower-input`.
- The expanded Stage 2 CLI runs caught several failures. The `generic.ves`
  evaluator case now passes `vesper test tests/vesper/regions_backends/generic.ves --no-cache --json`.
  The recording for `fault_stale.ves` included progress output. Running
  `VESPER_BUILD_UI=simple vesper build tests/fixtures/regions/fault_stale.ves --target wasm32-wasip2 -o out.wasm`
  gives identical E0796 stderr in both CLIs. The recorder now shares this
  setting with the Stage 2 harness. A further difference in the recorded
  output of `vesper migrate --call-modes <file> --write` came from the
  sink marker. Both CLIs report E0796 and leave the unmarked input
  byte-for-byte unchanged. The recording now reflects that result.
  Thirteen `tool-facts` recordings also changed. The two CLIs matched
  byte for byte on `publish`, `chroma` and `shot` for all 18 affected
  region and verified-codegen inputs before updating the snapshots.
  The next run reached 21,587 front-end answers, with 36 differences
  in emitted Lean and package interfaces. For each of the twelve changed
  inputs, Rust and Stage 2 matched byte for byte on
  `vesper emit <file> --emit lean` with and without `--no-ast-opt`, and
  `vesper emit <file> --emit interface --package @demo/corpus`.
  The three recordings now use those verified results. The rerun of
  `cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front cli_front_answers_as_recorded -- --exact --nocapture --test-threads=1`
  matched all 21,587 answers with 908 declines over 1,106 sources.
  The subsequent full run with
  `WASMTIME_BIN=/tmp/wasmtime/wasmtime cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front -- --nocapture --test-threads=1`
  passed all five tests in 1,963.69 seconds. Both CLI components built
  from `31c406399` had SHA-256
  `3cd78d04c85ffc4fa7e9bfe94f7b276e3d48eab19fa1810b9f01bf1ff722ad64`.
  They matched 21,627 answers with zero differences and 908 declines
  over 1,108 sources. The checkout incorporated `a1b185afa` after the
  second component loaded its sources and before corpus execution.
  At `7c63b82f8` the full rerun passed in 1,315.04 seconds with
  21,627 answers, zero differences and 908 declines over 1,108 sources.
  The wide build reported `front_reset=ok` at 1,566 MiB. The CLI used
  for this comparison and the subsequent test-engine run had SHA-256
  `664e064448442508028231795188d571cabf1ad28ea55b699814d126f65062f2`.
  The two CLI builds for the front-end rerun used the same compiler
  as the fixed-point test at `21e840b43`. Both produced SHA-256
  `cee94fddb178290f250ac6553a52f4c703088c8ce4eb3d21e12612af59040eac`.
  All five tests passed in 2,409.05 seconds, including a pause of
  approximately 18 minutes to limit peak host memory. The 1,108 sources
  yielded 21,627 answers, zero differences and 908 declines.
- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_test_engine -- --test-threads=1`
  found four mismatches in 1,807 answers, plus 756 declines. Both
  plain text and JSON failed for `closure_region_annotation.ves` and
  `lexical_evidence.ves`. The first fix normalizes written closure
  parameters and results in the enclosing lexical scope. The second
  resolves the normalized capability of a dereference before looking
  up an inner handler with the same spelling. Both programs passed
  `vesper test <file> --no-cache` with and without `--json` on the rebuilt
  CLI, as well as `run`, `jit` and Wasm component execution. The results
  were 5 and 42 respectively. No test-engine recordings changed.
  The merged CLI exceeded its front-end reservation. The entry and
  library lowerers now measure live tables before copying them into a
  reserved range. Wide entry builds reserve 512 MiB. The CLI log went
  from `front_reset=OVERFLOW` at 3,710 MiB to `front_reset=ok` at
  1,565 MiB before type checking. The front-end gate checks the reset.
  The test-engine rerun passed all four tests in 2,378 seconds with
  1,823 answers, zero differences and 740 declines. All four examples
  from [#7487](https://github.com/robot-head/vesper/issues/7487) passed
  `vesper check <file> --json` in both CLIs and
  `vesper test <file> --no-cache --json` in the rebuilt Stage 2 CLI.
  The run at `7c63b82f8` of
  `WASMTIME_BIN=/tmp/wasmtime/wasmtime cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_test_engine -- --test-threads=1 --nocapture`
  passed all four tests in 1,055.78 seconds with 1,833 answers,
  zero differences and 732 declines.
  With the CLI from that run, `vesper check <file> --json` matched
  Rust on all 68 Vesper sources under `tests/regions`,
  `tests/vesper/regions` and `tests/vesper/regions_backends`. Comparing
  the exit status and SHA-256 of each output stream independently gave
  57 acceptances and 11 rejections. `vesper test <file> --no-cache --json`
  passed 31 of the 33 files with embedded tests. The two declines were
  `allocation_needs_row.ves` (an isolated E0401 test) and
  `own_region_effect.ves` (an ordinary user-defined effect). Isolating
  the first case also exposed incorrect acceptances when the caller
  declared just one region with a different label.
  The next CLI build at `6b8a6ce1f` matched Rust on all 68 files and
  eleven additional missing-label examples, including a call with a
  missing suffix in a two-region specialization. The isolated test in
  `allocation_needs_row.ves` now matched E0401. The test-engine gate
  passed in 860.21 seconds with 1,835 answers, zero differences and
  730 declines. The remaining embedded
  decline ran successfully when only the effect name changed from
  `Region` to `UserChannel`. Both spellings passed `check`.
  At `21e840b43`,
  `cargo +1.100.0 test --locked -p vesper --test self_host_run_input a_user_region_dispatches_ordinary_clauses_even_for_a_builtin_operation_name -- --exact --nocapture`
  passed in 730.17 seconds. A separate Wasm probe returned 3 for the
  user-defined `touch`, 42 for an ordinary `used` clause and 3 for a
  built-in region read. `run_unsigned_source` replay returned
  `Some(42)` for the user clause and `None` for built-in `r.used()`.
  The rebuilt CLI matched Rust's exit code and both output streams
  for all 68 files and all eleven extra missing-label examples. All
  33 files with embedded tests passed `vesper test <file> --no-cache --json`.
  Both `run` and the evaluator-backed `jit` returned 3 and 42 for the
  two user effects. The separate malformed local type example still
  declined with #2922.
  The complete test-engine rerun at `21e840b43` required both formerly
  declined tests to answer. All four tests passed in 812.75 seconds with
  1,837 answers, zero differences and 728 declines. The CLI component
  matched both front-end builds byte for byte.
- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_breadth -- --test-threads=1`
  passed all 18 tests in 536 seconds. The empty Place IR now serializes
  86 words. A standalone evaluator run over the same
  `place_ir_round_trip` call confirmed the result. `RegionRef`,
  `RegionSlice` and `SlotArena` contribute three words each, and
  `NodeId` contributes two.
- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test wasm_seed_package_io -- --test-threads=1`
  completed with 71 passes and 16 generator failures as part of the
  broader run. In `stage2_borrows_push_generator_sources_through_consumers`,
  both indexed and stepped
  generators report E0320 before their consumers are checked, even for
  a valid read. Compiling the six inputs with the Stage 2 sources from
  `4b5f9655b` and with this branch produced the same E0320 messages and
  spans on both compilers. The shared sequence parameter enters an owning frame
  instead of the push path. The guard in `generators.ves` dates to
  `2466fce8a` and is also changed in [PR #7436](https://github.com/robot-head/vesper/pull/7436).
  All sixteen failing tests also failed in a 466-second control run
  against the Stage 2 packages at `4b5f9655b`. No generator changes
  from that branch are included here.
  A fresh run at `7c63b82f8` took 659.85 seconds and again recorded
  71 passes and 16 failures. The same 16 tests failed with the packages
  from `a1b185afa`. For this control, the test executable used the
  same seed and test sources with the package directory from
  `git archive a1b185afa packages`. The filter `generator --test-threads=1`
  had 22 passes and 14 failures. The complementary
  `--skip generator --test-threads=1` had 48 passes, both push-style
  failures and one missing corpus directory. After supplying `examples`
  from the same revision, `front_end_parses_under_wasmtime_and_vwasm --exact`
  passed in 136.75 seconds. There were no additional PR failures.
  The rerun at `6b8a6ce1f` took 487.55 seconds and had 71 passes.
  Comparing the sorted failure lists gave exactly the same 16 tests.
- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_self_compilation_fixed_point -- --exact --nocapture`
  passed in 2,253 seconds on stable inputs at `186745bd2`. Both raw
  and precompiled Wasmtime reproduced the 18,697,356-byte compiler,
  including the package comparisons. Earlier attempts spanned source
  edits. A later run also passed in 4,815 seconds and reproduced
  18,734,314 bytes with SHA-256
  `74844020ac90dc01fdf60c7175c51f9a4e35502c3196b42a4ad834aca3725b31`.
  Some source edits overlapped its package probes. Another run passed
  in 5,318 seconds across edits. On the stable compiler sources at
  `4aa7dd06b`, the full test passed in 1,781 seconds, including all
  package probes. B and C matched at 18,752,473 bytes with SHA-256
  `734b40f51ac070b09e12e9e304a58c5fff63c2298beb3e1c166cd74ea644172f`.
  On the merged compiler sources at `9f78ede30`, B and C both had
  19,250,706 bytes with SHA-256
  `613063521a995a4ba48645243a5fe5886ff4dc8814bfdf6a8c8425def5002d25`.
  The raw and precompiled Wasmtime and package probes passed in
  2,117.96 seconds. On `17d5e04bd`, B and C again matched at
  19,250,706 bytes, SHA-256
  `723fe81e5ca1cdc0fcb5ddd0d521b3e16f33af6cfa8fe3bad90697bf425c2fa0`.
  The raw, precompiled and package comparisons passed in 2,299.20 seconds.
  After the output and watermark changes at `6efe785ac`, B and C
  matched at 19,251,334 bytes with SHA-256
  `40e4d738b485f53114e46465ab095f789de23fe7b8c8431b8e2f5c50969afbeb`.
  The full fixed-point gate passed in 1,805.44 seconds, including
  both Wasmtime runs and the package comparisons. As on the earlier
  runs the gate noted a stale committed seed. It built a fresh stage A
  of 18,769,483 bytes. This branch leaves the committed seed unchanged.
  On the stable sources at `6b8a6ce1f` the gate passed again in
  1,333.22 seconds, including both Wasmtime paths and all package
  comparisons. The fresh stage A measured 18,771,205 bytes. B and C
  matched at 19,253,138 bytes with SHA-256
  `7a22d44cdcc5857cf6eb7f432da8f988d0fd871bad97578adfaf8e4de9606cdf`.
  The full rerun at `21e840b43` also passed in 1,266.26 seconds.
  Stage A measured 18,770,651 bytes. B and C both measured 19,252,245
  bytes with SHA-256
  `5481a8cee9e82816d61c436ed61b0b6ed97805a39fc33523fecdd2c9b3b81cd6`.
- `vesper check crates/vesper-alloc/vesper` passed. Splitting the allocator
  into eleven modules cleared the token and recursion limits. Stage 2
  `vesper lint <file> --json` reported eighteen checked and 86 partial results
  without findings across 115 files. Eight intentional
  rejection cases produced E0402, E0791, E0792, E0796 or E0799.
  The linter declines composite tuple construction for `nested_take.ves`
  even with an explicit type, as well as two negative fixtures.
  Both CLIs report E0796 at bytes 117..125 with a related
  span of 95..111 for `reject_tuple_generic.ves` and E0795 at bytes
  168..187 with a related span of 79..83 for `reject_live.ves`. Partial results
  include syntax-only lint for the allocator and `reject_out.ves`.
  No lint exclusion was added. The CLI used for this run linked the
  Cranelift component and `tools/receipt-component/vesper-receipt-checker.wasm`.
  For the rerun using the front-end CLI, the two link steps were
  `wac plug --plug tools/receipt-component/vesper-receipt-checker.wasm vesper-cli.wasm -o cli18-linked.wasm`
  and `wac plug --plug target/wasm32-wasip2/release/vesper_cranelift_component.wasm cli18-linked.wasm -o cli18-full.wasm`.
  The receipt component alone leaves an unresolved Cranelift import.
- Focused strict Clippy on Linux and the Windows cross-target, Rust and
  Vesper formatting, Bazel package sync and the repository automation
  policy were checked locally. Full workspace and platform validation
  remain outstanding.

## Verification after merging main at `a6fa49943`

The merge keeps the active #7002 row-label example in `converted_regions`
and the new closure, linear temporary and floating-point cases from
`main` in `converted_stage2_gaps`. The same focused commands above
passed 56 region tests, 21 source contracts and 188 library tests,
including the 51 cut comparisons and 46 blocks. Adding
`--test converted_stage2_gaps` to the CLI and Lean command passed 51
tests with none ignored. All four region diagnostic tests passed in
999.48 seconds. The Wasm region gate passed in 167.20 seconds.
`aspect ci qualify-cranelift-replacements` passed in 4 minutes 38 seconds
with 164/164 objects on each target and 9,600 AArch64 comparisons.

The full fixed-point check with `WASMTIME_BIN=/tmp/wasmtime/wasmtime`
passed both Wasmtime paths and package comparisons in 1,479.38 seconds.
Stage A measured 18,775,603 bytes. B and C each measured 19,257,190
bytes with SHA-256
`c4608ea97f8baab8f2ff09f21860a1793c07d92dfe6971fb72f27de267ab17c5`.
The package I/O suite ran in 527.07 seconds with 71 passes and the
same 16 generator failures as the earlier controls.

The full `cli_test_engine` gate passed in 820.29 seconds with 1,837
answers, zero differences and 728 declines. The full `cli_front` gate
passed in 1,263.83 seconds with 21,627 answers, zero differences and
908 declines over 1,108 sources. All three CLI builds had SHA-256
`cc4148589cf9abbb8e4f38fdad48fe576757f53242638ebc41ce688c84788688`.
Linking the same two components as above into the rebuilt test-engine
CLI reproduced all 68 region checks, the eleven additional E0401 cases
and all 33 embedded test files. In both CLIs, `run` returned 42 for
the lent closure, 15 for the floating-point case and 1 for the renamed
row label. `check --json` reported E0302 at 86..95 on the borrowed
linear temporary. The fresh Stage 2 lint counts remained 18 complete,
86 partial, eight expected rejections and three unsupported tuple inputs.
The native Windows checks still await automatic CI.
