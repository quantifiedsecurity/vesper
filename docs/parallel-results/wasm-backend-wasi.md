# Wasm components and the Stage 2 CLI

This work covers [#590](https://github.com/robot-head/vesper/issues/590) and
[#6590](https://github.com/robot-head/vesper/issues/6590) from base
`ae16813fa2b20a1622e6c6a5aecf7bba3a989b6f` under
[#7355](https://github.com/robot-head/vesper/issues/7355). The implementation is in the
Vesper compiler and component encoder. The legacy Rust backend remains a
comparison point.

## Building and running

`vesper build --target wasm32-wasip2 program.ves -o app.wasm` builds a
component. A directory containing `Loom.toml` can replace `program.ves`.
The default output is `a.wasm`. Both paths replace the requested output
only after the component has been encoded successfully.

For a single file using a dynamic stream or a sequence of sequences, the
CLI creates a temporary package for the full Stage 2 checker. It also
uses that checker if the standalone checker declines a file, for example
a borrowed generator loop inside a handler. A diagnostic or a checker
panic still stops the build. When running
the compiler itself under WASI, grant it a writable scratch directory.
For example, use `--dir ./scratch::/tmp` or set `TMPDIR` to a writable
preopen. The guest program has its own separate directory grants.

For a command with no arguments, run `wasmtime run app.wasm`. To call the
typed entry directly, use the component invocation syntax, for example
`wasmtime run --invoke 'main([4,6,7],[2,-1])' app.wasm` for this source.

```vesper
fn main(in values: Slice[u8], in numbers: ChunkSeq[i64]) -> u64 {
    wrapping_add(values.len(), numbers.len())
}
```

The entry returns 5. The canonical ABI passes each list as a pointer and
length. If all parameters together exceed 16 flat values, the host passes
a single pointer to the parameter record. The adapter reads each element
at its canonical alignment and converts it to Vesper's internal storage.
A byte slice can borrow the input for the call. An owned sequence gets its
own storage. Returned lists use the WIT element layout, including the
tag and aligned payload of a variant, nested lists and UTF-8 strings.
For pure single-threaded entries with list types, canonical post-return
reclaims the guest allocations after the host lifts the result.

`inout` entry parameters are rejected. A component with a memory64 heap
uses the same WIT signatures as the memory32 build. The canonical ABI
uses a separate memory32 window. The adapter copies input payloads,
including borrowed byte slices, into the wide heap before a host call
can reuse that window. It writes results and their nested payloads
back into the window and releases them at canonical post-return.
Pure entries start with the pages required for static data. The adapter
rounds the bump pointer to an eight-byte boundary, checks the end in
64 bits and grows the exported memory by the missing 64 KiB pages.
The 32-bit canonical addresses limit a call to 4 GiB including static
data, alignment and nested payloads. Failed growth traps. Post-return
resets the allocation cursor so subsequent calls reuse the pages.
WebAssembly has no instruction for shrinking a linear memory.

For an entry that also uses host I/O, input lifting and output lowering
can use the same 4 GiB address space. Single-threaded components now
grow the canonical memory on demand even when the guest uses host I/O.
Single-threaded heaps reserve no payload mirror. Staged arguments go
directly to canonical memory. The filesystem and stdio shims mirror
only fixed host records. Nested pointers in preopens, directory entries,
poll results, environment and argument lists refer to canonical memory.
The shims read them there and copy bytes to their guest destinations.
Receipt inputs and Cranelift slices use the same checked staging cursor.
Cranelift writes back into the original guest buffers.

Threaded cores share memory 0. They reserve only one fixed 112-byte
host return record per worker when a canonical window is needed.
The worker entry selects its record by one-based worker index. Each
instance owns memory 1 and its allocation cursor. Payloads start at
the same offset after the records in each private memory. Growth in
one instance therefore cannot consume another worker's capacity.
This removes the former 1 GiB main and 64 MiB worker payload partitions.
The 4 GiB canonical address space and runtime memory limits still apply.

## Host authority

A standalone program can declare `linear effect Stdin { fn read_byte() -> i64; }`
and use `Stdin::read_byte()` in an entry with `eff [Stdin]`. It returns a
byte in 0–255, −1 at end of input or −2 on a stream failure. Package code
can use `@vesper-std/process` and call
`read_wait(stdin_handle(), inout buf, -1)`. A blocking read may be short.
End of input returns zero bytes. A nonnegative timeout in milliseconds
polls the input stream and a monotonic timer together. Input wins when
both are ready. Timeout returns `Ok(-1)`, stream failure returns an I/O
error and an empty buffer returns immediately. On Preview 2 both
pollables are dropped before their parent stream, including on timeout.
A failed read also drops its WASI error resource.

The package CLI checks the resolved entry effects against an explicit
`[package].capability_ceiling`. Copying stdin to a file through the standard
libraries requires `Ffi[StdProcess]` and `Ffi[StdFs]`. An omitted ceiling
keeps the existing default. The existing WASI filesystem adapter also
needs a directory grant at runtime. For example,
`wasmtime run --dir ./scratch::. app.wasm` grants the guest access to
`./scratch` as its current directory. The compiler does not add a preopen.
When two WASI instances choose the same temporary filename, the filesystem
adapter retries exclusive creation with the next counter value. It stops
after 64 attempts and leaves the other writer's file alone.

## Continuations and loops

`--target wasm32-wasip3` (also `--target wasip3`) exports the asynchronous
`wasi:cli/run@0.3.0` command for a nullary entry. Standard library I/O
uses the Preview 3 CLI, clock and filesystem interfaces. The Vesper call
still returns its result directly. When the guest may wait on a stream,
the generated WIT also declares `main` async so that the host can suspend
it while waiting. Pure entry functions retain their synchronous signatures.
Run a command with Wasmtime 51.0.1 using
`wasmtime run -W stack-switching=y -W component-model-async=y -S p3 app.wasm`.

Reads and writes exchange bytes through streams and take the final
operation result from a future. A timed read waits for either the stream
or a monotonic-clock subtask. The adapter detaches the waitables, cancels
the losing operation and releases the handles. If cancellation finds
bytes already transferred, the caller receives those bytes.

An active clause can resume through an alias, a closure, a helper taking
`sink f: linear fn(sink i64) -> i64`, or a nested handler. The
compiler stores the WasmFX reference in a private typed table. A callable
holds the table index and handler frame, clears the slot before resuming,
and returns through the handler's runner. Clause exit also clears dropped
continuations. All aliases use the same handle. The portable
lowering still rejects captures. These are one-shot continuations scoped
to the clause. They cannot be resumed after the clause exits.

Loop back edges reclaim scratch allocations and evacuate live, copyable
aggregate roots. Each loop has its own mark. Bindings introduced below
the header, including names in tuple and constructor patterns, are
initialized afresh. Assignments to outer places remain roots. For a
copyable `inout` record or a tail handler's aggregate state, the adapter
updates the original cell after moving every live payload. Scalar-element
buffers and slices keep their addresses except for one candidate
local buffer. The compiler first pins every other buffer and view.
It moves the candidate only if its header is strictly above that
boundary, it has no cell or handler-state alias, no aggregate awaits
evacuation and no region free list exists. A surviving interior view
raises the boundary above the candidate header and blocks the move.
An overlapping copy moves the header and capacity together and
updates the local. When a buffer grows across
the mark, its full capacity stays live. Each back edge starts from the
original loop mark and raises the rewind boundary to the furthest
aligned end among surviving buffers and views. Replacing a buffer with
an empty one releases its old storage on the next back edge unless
another live root still pins that range. Scratch below a surviving
buffer remains pinned because moving it would invalidate interior views.
A scratch word prevents an
older string from growing in place across the mark.

Loops inside a handler can reclaim after a suspension when the dominated
blocks contain only local operations. The compiler checks for calls,
captures and hidden writes and records which places are assigned. A
borrowed generator frame can stay in its cell when the loop cannot
advance or replace it. Pre-existing region and continuation roots
remain below the loop mark.

The same proof covers a parked operation clause if all paths back
to the header have only scalar writes and local operations. Fresh
sequence allocation and read-only queries are allowed. A writable
element alias disqualifies the loop. A resume on a one-way exit does
not carry scratch back into the loop. The portable CPS backend adds
restoration branches to the dominator graph. It rejects a restored
suffix on a cycle, but permits a later loop that acquires its own mark.

Under a 66-page limit, the earlier compiler trapped on a replaced
buffer with a live borrowed slice and on a scratch sequence allocated
after resumption. Both targets now return 1,000,000 and 1,000,001
respectively. A third case keeps the continuation parked for a million
iterations before resuming. It returns 1,000,001 using either portable
CPS or WasmFX. The portable backend previously refused this case at
site 54.

Shared heaps, explicit heap movement and unknown live references still
prevent a rewind. Extending this to loops that suspend or write into
regions requires tracking references held by suspended frames and
region slots across each back edge. Moving pinned allocations would
also require relocating all surviving interior views.
The bounded-memory claim applies to the proven cases below.

## Corpus and differences

The focused Stage 2 gate runs the same Wasm corpus as
`cli_front_answers_as_recorded`. Its minimum is the number of distinct
inputs. A decline now fails the test. The 40 earlier declines break down
as follows.

| Cases | Evidence |
| ---: | --- |
| 23 | The component matched the current Rust compiler byte for byte. This includes concrete trait methods, derived hash, bounded generics, telemetry, and generated frames. |
| 14 | The compiler returned the recorded diagnostic, including tensor validation and missing entry errors. |
| 2 | Both generator components returned 42 under Wasmtime, matching the evaluator and the current Rust build. |
| 1 | `bounded_generics/sorted.ves` returned 12152021, matching the evaluator. The Rust backend refuses the insertion operation. |

The CLI lowers generator shells before optimization. It uses the checked
world to fold expressions and records the resolver's selected method and
receiver pass at the call span. Box programs whose optimizer declines
can still send their checked IR to the backend.

The answer file has 32 reviewed changes relative to the base. Adding
Stdin to the capability diagnostic accounts for 21. Loop reclamation
changes two components. `loops/count.ves` returns 170 in both builds and
`ergonomics/or_patterns.ves` returns 15486243038747119066 in both builds.
Seven stale generator answers were replaced with the current byte-identical
builds. The last two differ from the current Rust bytes. The following
were checked by running
`vesper run FILE` and calling `wasmtime run --invoke 'main()' FILE.wasm`
on both builds, with each compiler invoked as
`vesper build FILE --target wasm32-wasip2 -o FILE.wasm`.

| Fixture under `tests/fixtures` | Evaluator and both components |
| --- | ---: |
| `bounded_generics/generator_scoped_pair.ves` | 42 |
| `bounded_generics/generator_scoped_rows.ves` | 42 |
| `bounded_generics/generator_scoped_shadow.ves` | 42 |
| `lean_extract/generator_captured_callback.ves` | 42 |
| `lean_extract/generator_narrowing.ves` | 11 |
| `lean_extract/generator_overflow.ves` | 6 |
| `lean_extract/generator_residual_callback.ves` | 42 |
| `lean_extract/generator_residual_helper.ves` | 42 |
| `lean_extract/linear_generator.ves` | 42 |

### Generator encoder differences

The direct encoder differential passes both inputs to the same Vesper
backend. Setting `WASM_INPUT_DUMP` to a writable directory produces Place
IR dumps for comparison. The first run found eight differences across
the two newly supported generators, one per optimization and effect
lowering combination.

- In `generator_scoped_rows.ves`, Vesper calls the specialized
  `_generator_frame_readings::next` directly. Rust inserts a forwarding
  `EffStream::next` implementation. Both select the same captured label
  on the frame. The module has 34 functions from the Vesper input and
  35 from the Rust input.
- In `linear_generator.ves`, the Vesper lowering constructs the owned
  stream loop in Place IR. It binds the `Some` payload to a temporary
  before binding the pattern. Rust first rewrites the loop as a match,
  binding the pattern in that arm. Both consume the stream on exhaustion.
  Their 16-function cores differ by five bytes when built by the same
  backend. The CLI comparison with the legacy emitter also reflects
  the new loop evacuation and heap rewind.

For each of the eight pairs, `tests/self_host_wasm_input.rs` checks a
BLAKE3 digest covering both function counts, lengths and all core bytes,
requires identical WIT and handler facts, and runs both components under
Wasmtime against the evaluator. All other encoder comparisons retain
direct equality. A new decline in the single-file corpus fails the test.

### Independent byte comparison

Before the Preview 3 and memory64 follow-up, the reference and the
seed-built CLI each built all 159
sources whose recorded command exits successfully. Direct `cmp` of the
component files found 142 byte-identical pairs. The four new differences
are the two changed loops and two generators above. All four pairs agree
in Wasmtime and with the evaluator. The ten-million-iteration loop
exceeds the evaluator's default budget. Running
`vesper run --fuel 500000000 tests/fixtures/loops/count.ves` returned 170.
The other 13 are the gate's existing
`WASM_RUN_EQUAL_SOURCES`. For these, the current Rust components trap.
Stage 2 agrees with the evaluator on each value or fault. The three
deliberate failures test a bound or stale handle. The worker case uses
sequence and atomic operations on the single-threaded Wasm target.

| Fixture under `tests/fixtures` | Stage 2 and evaluator |
| --- | --- |
| `regions/accounting.ves` | 56 |
| `regions/aggregates.ves` | 39 |
| `regions/commit_reclaim.ves` | 17 |
| `regions/fault_bound.ves` | Capacity exceeded |
| `regions/fault_stale.ves` | Stale handle |
| `regions/linear_take.ves` | 8 |
| `regions/nested_functions.ves` | 32 |
| `regions/recursion.ves` | 165 |
| `scoped_workers/parallel_sum.ves` | 7998000 |
| `verified_codegen/region_exhausted.ves` | Capacity exceeded |
| `verified_codegen/region_fail.ves` | (−1, 8, −1, 8) |
| `verified_codegen/regions.ves` | (4, {x: 11, y: 2}, 10, (true, false), 48, 12, 7) |
| `verified_codegen/syntax_pages.ves` | (30, 990, 0, true) |

## Verification

Use Rust 1.100.0, the checked-in LFS seed and `WASMTIME_BIN` pointing to
Wasmtime 51.0.1, the repository pin. The Rust test environment used two
or three build jobs, disabled incremental compilation and disabled debug symbols.
For the self-hosted suites `VESPER_PORT_COMPILER` pointed to the absolute
path of the workspace's `target/debug/vesper`.

### Preview 3 and memory64 checks

The Stage 2 package driver accepts `VESPER_STAGE2_WASIP3=1` alongside
`VESPER_STAGE2_HEAP_PAGES=262144`. The combined test resumes a non-tail
clause, reads stdin and checks a borrowed byte slice after window reuse.
`wasm-tools print` showed a memory64 heap, a memory32 export and
`cont.new`, `suspend` and `resume`. The component imported only CLI
types and stdin at 0.3.0. Under an 8 MiB per-memory limit, the combined
case returned 42 and a separate scalar-only Preview 2 stdin entry returned
1 for the byte 0x01. Both previously required a 1 GiB reservation.

The same limit now covers both targets with filesystem and environment
imports. The wide test reads a UTF-8 path from `TEST_PATH`, writes
`[0, 255, 42]`, removes a nested directory tree, and reads back three
bytes. The host verifies the exact file contents. Without a preopen the
write returned the fixture's error sentinel 100. Separate 200,000-byte
round trips returned 200,000 on both targets. Before the directory fix,
Preview 3 copied stale descriptor slots back after reading an entry and
trapped on handle 4294967295. The shim now reads the completed entry
directly in canonical memory.

The wide echo test repeats 256 calls containing a 256 KiB string under
an 8 MiB per-memory limit. Its bare core also exposes `cabi_realloc`.
Reserving 1,073,807,360 bytes returned address 16. A request for
4,294,967,295 bytes trapped before narrowing. The buffer-growth fixture
uses 40,000 bytes of temporary storage after each push. It trapped under
the 66-page limit before the aligned-end change and returned 512 after
it. The additional replacement fixture alternates a push and a fresh
empty sequence. Keeping the empty header pinned trapped under the same
66-page limit. With the move, both memory32 and memory64 returned
1,000,000. The loop after a non-tail resume returned 1,000,001 under both
effect lowerings at the same limit.

The expanded Stage 2 gate passed in 488.95 seconds. Its seed-built CLI
answered all 553 Wasm build cases with no mismatches. The run used
`WASMTIME_BIN` and the following command, with recording disabled.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front wasm_component_targets -- --ignored --nocapture
```

The memory64 tests compile a 17-flat-value signature ending with a
string list and a separate nested integer-list entry. The first returned
`["λ", ""]` and the second returned `[[1, -2], [], [3]]`. An additional
entry read an environment variable between lifting its parameters and
returning its result. Given `main(["λ",""],[0,255])` with
`--env TEST_VALUE=β`, it returned `["λ", "", "β"]` on both a memory64
build and a Preview 3 build. The entry reads the second byte after
the host call, so this checks that the slice survived window reuse.

The full backend rerun passed 39 tests in 5,508.75 seconds. Only the
timing and census tests were ignored. All 1,744 differential comparisons
passed, including 60 sequence execution comparisons. The separate hybrid
hook answered 530 cases and declined 54. Both input encoder tests passed
in 2,014.56 seconds. The 832 corpus comparisons included 824 identical
pairs and the same eight reviewed generator pairs. The separate ten
programs retained the two erased-stream declines described below.

```text
cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_backend --test self_host_wasm_input --test self_host_wit_component --test wasm_seed_rust_differential --test wasm_backend --test wasm_backend_cli --no-fail-fast -- --nocapture --test-threads=1
```

The earlier focused `self_host_wasm_backend` rerun passed all four tests in
320.45 seconds. It included both generator regressions,
`loop_lifetimes_match_the_evaluator` and `loops_run_like_the_evaluator`.
The latter checked 48 compilations. The first run caught a change in
the generated code for borrowed generator frames. Keeping those frames
in place restored the original byte checks without changing their hashes.

The four `self_host_wit_component` tests passed again in 1,953.71 seconds.
At the default sampling interval the Vesper encoder matched Rust
byte-for-byte on all 575 components, declined none and agreed on the
117 runtime comparisons. The other tests covered environment and
filesystem imports, custom-section size boundaries and unsupported WIT.

```text
cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wit_component --quiet -- --nocapture --test-threads=1 std_env_and_std_fs_match_rust declines_outside_the_subset custom_section_size_boundaries_match_rust port_matches_wit_component
```

### Earlier comparison runs

- `cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front wasm_component_targets -- --ignored --nocapture`
  passed in 574.18 seconds on `ae16813fa`. The CLI built from the seed answered 553 of
  553 cases with no mismatches. This run used the checked-in comparison
  rules and no recording or blessing environment variable.
- `cargo +1.100.0 test --locked -p vesper --test self_host_wasm_backend --quiet -- --nocapture list_entry_parameters_run_like_the_evaluator loops_run_like_the_evaluator loop_lifetimes_match_the_evaluator wasmfx_captured_continuations_match_the_evaluator port_matches_rust --test-threads=1`
  passed all five tests in 5018.98 seconds on `6a091156d`. The backend
  differential made 1,744 comparisons, with zero differences, zero
  unported cases and zero encoding failures. Its counters recorded
  1,328 identical or region-checked modules, 128 matching errors, 60
  sequence or loop execution comparisons and 212 modules for operations
  the reference refuses. Another 16 were refused by both backends.
- `cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_backend --quiet -- --nocapture --test-threads=3 --skip hook_artifact_matches_rust --skip port_matches_rust`
  on `ae16813fa` passed 35 tests, ignored the census and timing tests and exposed two
  generator byte differences. This run excluded the two corpus walks.
- `cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_backend --quiet -- --nocapture --test-threads=2 generator_preserves_narrow_integers_across_yields generator_checked_narrowing_fuses_on_overflow`
  passed both regressions after the fix. A borrowed frame held through
  a mutable cell no longer emits an unused heap mark. Its core matches
  Rust. The owned `widths` loop in
  `generator_preserves_narrow_integers_across_yields` needs to move its
  generator frame before the rewind.
  Its copier and back edge add 545 bytes under all four configurations.
  This test checks the digest of the core pair, WIT, handlers, execution
  and evaluator agreement. The other generator tests still compare core
  bytes directly. The final seed-built CLI compiled both standalone sources
  and both returned `true`, matching the evaluator. The focused gate
  includes a smaller reproducer returning 42 after an overflow.
- `WASM_INPUT_LIST=1 cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_input --quiet -- --nocapture --test-threads=1`
  tests the lower-level source-to-input encoder, independently of the
  CLI's generator, AST optimization and package passes. An initial
  unoptimized run overlapped the compiler build and was killed by the
  16 GiB memory limit. The retry used two Cargo jobs and the same inputs.
  Both tests passed in 3044.97 seconds on `ae16813fa`. All 208 corpus
  programs ran under four configurations, yielding 824 direct matches,
  eight reviewed generator pairs and zero declines. The separate ten
  handwritten programs yielded 32 direct matches. The raw checker
  declined the two erased-stream examples in all four configurations
  with status 1 and code 0.

The CLI uses the full package checker for the two handwritten
`dynamic_streams` and `dynamic_stream_generics` examples in
`tests/self_host_wasm_input.rs`. I saved each as a single source file,
ran `vesper run FILE` and built it with
`vesper build FILE --target TARGET -o app.wasm` and then with
`--no-opt`. Under both `wasm32-wasip2` and `wasm32-wasip3`,
`wasmtime run --invoke 'main()' app.wasm` (with the Preview 3 flags
above when applicable) returned 42 on both Wasmtime 50.0.0 and 51.0.1.
The same matrix returned 12152021 on `bounded_generics/sorted.ves`.
All three matched the evaluator.

The focused gate runs the thirteen initial million-iteration cases and
the new loop after a suspended call on both CLI targets with
`-W max-memory-size=4325376` (66 pages, one above the initial size).
These include nested loops, caller-owned scalar and record cells,
destructured scratch, a growing buffer, a borrowed slice, a string,
and loops around and within a handler with scalar or record state. On one
instance limited to the same size, 256 calls round-tripped owned
string lists containing an empty string, a non-ASCII character and a
2 KiB payload. Without reclamation the payloads alone exceed the
available scratch space. The gate also tests a 17-flat-value entry,
mutable element views, function and effect-row specialization, a
reentrant resume, rejection of double use, and competing writers.

The new non-tail handler test enables stack switching on both CLI targets.
The separate Stage 2 package build also ran the same loop with portable
lowering. Timed stdin tests repeat five idle reads in one instance and
read 15 bytes through a 12-byte buffer before observing EOF.

The `check_components` part of that gate has the following assertions.

| Check | Observed result |
| --- | --- |
| WASI stdin | A byte of `0xff` returned 255 and EOF returned −1. A three-byte input in a 12-byte buffer returned 3 with both blocking and timed reads. An open, idle pipe returned −1 for a 25 ms timeout. |
| Filesystem | Without a preopen, the copy program returned its error value 100 and created no file. With `--dir .`, the same component wrote and read back 12 bytes including a NUL, then two bytes, then zero at EOF. |
| Capability ceiling | Removing `Ffi[StdFs]` from the ceiling produced a nonzero build exit and `capability_ceiling: entry requires Ffi[StdFs]`. The prior component was unchanged. |
| Output publication | A pre-existing staging file kept its contents. Two concurrent builds to the same output both succeeded. The published bytes matched one complete build, with no staging files left. |
| WasmFX | Aliases, closure captures, helper calls and a nested handler each returned 42. Reentry returned 83 and state threading returned 3. Calling the same capturing closure twice failed at compile time with `E0303`. |
| Specialization | Applying `id[fn(i64) -> i64]` and `apply[eff [Ask]]` each returned 42. |

For the Preview 3 audit, `wasm-tools component wit` on the timed-read
package showed only `wasi:cli/{types,stdin}` and
`wasi:clocks/{types,monotonic-clock}` at 0.3.0. The copy package also
uses the 0.3.0 filesystem and system clock. Wasmtime 51.0.1 ran the
copy and a 200,000-byte write and read on both targets. A separate
Preview 3 environment lookup returned the supplied UTF-8 value.

Wasmtime 50.0.0 also ran timed reads, nested lists, the stateful
continuation and a million-iteration stateful loop. A copy package with
both standard library effects returned 100 on denied file access and
12 with a preopen under both targets on both runtimes. A forced output
rename over a directory failed without leaving a staging file.
The memory32 and memory64 versions of the timed stdin package returned
12 for a full buffer, zero on EOF, −1 for idle input and the fixture's
error sentinel −9 for a directory used as stdin.

## Bootstrap and repository checks

For a fixed-point check, create a writable output directory named
`scratch` and run the following commands separately from the repository
root. The first compiler comes from Git LFS.

```text
wasmtime run --dir . --dir scratch::/out --env VESPER_STAGE2_SYMS=1 --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 bootstrap/stage2-seed/stage2.wasm packages/vesper-stage2 /out/a.wasm main
wasmtime run --dir . --dir scratch::/out --env VESPER_STAGE2_SYMS=1 --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 scratch/a.wasm packages/vesper-stage2 /out/b.wasm main
wasmtime run --dir . --dir scratch::/out --env VESPER_STAGE2_SYMS=1 --env VESPER_STAGE2_HEAP_PAGES=262144 --argv0 stage2 scratch/b.wasm packages/vesper-stage2 /out/c.wasm main
cmp scratch/b.wasm scratch/c.wasm
```

On `ae16813fa`, Stage A came from the checked-in bootstrap seed.
Stages B and C matched at 18,941,039 bytes with SHA-256
`52db098fd102438aa987e98a096b3a4035424e3f26e85bc72342f3132b479db1`.
The seed file was left unchanged.

After the stdio and loop changes on top of `27a836435`, a fresh run
with the same commands produced identical B and C files of 19,026,571
bytes with SHA-256
`06002d67c58d5ae6313296f5b2d278e235180eb5eef35cdca1f406fcb869e345`.
An earlier run spanned an edit to the loop lowering and produced
different binaries. The clean run used unchanged sources throughout.

The focused `wasm_component_targets` command above passed in 483.52 s
with 554 of 554 Wasm builds answered. This rerun included the two
limited stdio cases and the buffer replacement loop. The WIT and
backend corpus figures are from the earlier full runs.

With direct canonical host transfers, the seed bootstrap above produced
byte-identical Stage B and C files of 19,008,086 bytes with SHA-256
`c37a1e9488e6b651ad6c8abdb6f13b6e3bc8de95fdbb2cf0a9cdc08c4f071be9`.
The `load_package_graph` heap mark in the stage log dropped from 1,028
MiB to 4 MiB. These are allocator positions, not resident memory.
All four touched backend files passed formatting and syntax-only lint.
The backend package type check passed separately.

The direct-transfer rerun of `wasm_component_targets` passed 554 of 554
builds in 539.82 s. A concurrent Rust build had exhausted the memory
budget during the preceding attempt. The retry ran after compilation.
The following focused checks also passed, with three threaded tests
and one WIT comparison test.

```text
cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_backend --quiet -- wide_threaded --test-threads=1
cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wit_component --quiet -- std_env_and_std_fs_match_rust --test-threads=1
```

The following checks passed.

The worker allocation follow-up reran the `wide_threaded` command above.
All four tests passed in 252.21 seconds. The new test instantiates two
copies of a threaded core against the same shared heap. Both canonical
memories start at most two pages long. Growing the first past 64 MiB and
writing its last allocated byte leaves the second at its original size.
An additional request for 4,294,967,295 bytes traps. The existing pool
test still checks 25 independent runs against the evaluator.

The worker revision also reproduced identical Stage B and C binaries
of 19,003,980 bytes, SHA-256
`56f320dcac5e6f39581d6125186ad5b3c40ad91f9e075189e330f41863913e8f`.
The backend package type check passed. The three changed Vesper files
received syntax-only lint with no findings.

- `cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test wasm_backend_cli --test wasm_backend --quiet -- --test-threads=1` ran 42 reference tests.
- `cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test wasm_seed_rust_differential --quiet -- --test-threads=1`
  passed both tests in 313.74 seconds. The two-thread rerun passed in
  213.24 seconds. The parser's file outputs matched
  the native run. The backend ran under the seed runner and reproduced
  its native output on its own IR.
- `target/debug/vesper check` covered `packages/vesper-check-lower-input`,
  `packages/vesper-wasm-backend` and `packages/vesper-wit-component`.
- `vesper fmt --check FILE` and Stage 2 `vesper lint FILE --json` covered all
  30 changed Vesper files. All 30 lint results were syntax-only, with no findings.
  The Stage 2 file linter falls back to syntax analysis for package-dependent
  inputs outside its checked subset. Directory lint is unavailable in
  this CLI. The package lint follow-up below adds resolved facts for
  individual authored files.
- `rustfmt +1.100.0 --edition 2024 --check crates/vesper-stage2-gate/tests/cli_front.rs tests/common/wasm_words.rs tests/self_host_wasm_backend.rs tests/self_host_wasm_input.rs`
- `cargo +1.100.0 fmt --all -- --check`
- `cargo +1.100.0 clippy --locked -p vesper --test self_host_wasm_backend --test self_host_wasm_input --test wasm_seed_rust_differential -p vesper-stage2-gate --test cli_front --quiet -- -D warnings`
- `aspect ci check-automation-policy -- --base origin/main`
- `aspect maintenance bazel sync-build-files -- --check`
- `aspect maintenance bazel sync-loom-files -- --check`
- `git diff --check`

These are targeted compiler and component checks. The workspace-wide
suite and platform workflows were not run.

### Suspended roots and package lint follow-up

The backend package check, all four evaluator comparisons and all 554
Stage 2 CLI cases passed.
The bootstrap produced byte-identical Stage B and C binaries of
19,025,846 bytes each, SHA-256
`2e4c20e4f60048f162f2d0091964357bf47f4e839f9f09a5830eae7e04e96d40`.

```text
cargo +1.100.0 test --config profile.dev.package.vesper.opt-level=1 --locked -p vesper --test self_host_wasm_backend --quiet -- loop_lifetimes_match_the_evaluator wasmfx_captured_continuations_match_the_evaluator scoped_generator_rows_preserve_handler_identity generator_preserves_narrow_integers_across_yields --test-threads=1
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front wasm_component_targets -- --ignored --nocapture
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front typed_package_lint -- --ignored --nocapture
```

The typed catalog uses the checked package graph and reports spans
relative to the requested file. The regression uses a dependency and
9,000 comment lines to exercise an L0601 diagnostic beyond byte 65,535.
It checks that the dependency's unrelated definition stays out of the
report. The second input is an unchanged copy of the backend's
`enc.ves` imported by a small package. Both reached the typed catalog.
The encoder reported no diagnostics.

With the full backend graph, `vesper lint packages/vesper-wasm-backend/src/cfg.ves --json`
reported syntax-only analysis. The `threads.ves` probe also failed to
confirm typed coverage. Neither counts as a clean typed result. The
next step is to expose the individual graph-check and lowering decline
reasons through the CLI and use those to isolate the failing phase.

Coverage remains partial. The catalog requires a clean graph and an
exact match to the authored bytes. Expanded sources need an origin map
before diagnostics can be projected safely. Interprocedural effects,
modes and shorthand still need package-aware analysis. The CLI lists
these omissions in the report.
