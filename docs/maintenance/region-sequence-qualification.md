# Bounded region sequences

This is the engineering record for #8144 on base
`52984163bd5f8ec415fcc20b0e3e9ff41ad46fff`. The manuscript delta requires
owner review. The feature, worklist migrations and repository lint cleanup
have separate acceptance criteria.

## Compatibility

The constructor occupies region operation 18, after all existing operations.
The lexical label and element type travel together in the checked type.
Ordinary sequences keep their original ABI. A region sequence has a stable
descriptor while its buffer can move. The native descriptor stores length,
capacity, data address, region state and bound. Evaluator site 13 retains
declaration order for explicit multi-parameter calls in programs constructing
region sequences. This prevents a sorted bound table from swapping a pair
of types when no value argument identifies the element.

The checked loader reads dependency bodies into one compilation unit.
Rewind checks follow reachable calls and reject unknown branded calls when
their possible actions conflict with a live owner or mark. A SemVer manifest
alone cannot certify these effects. The dependency regression changes only
the body, checks E0796 and the caller's byte range, then restores the body
and compares component bytes. There is no independently consumable binary
interface for these summaries. Retain source dependencies when rebuilding.

## Reproduction

Run from the repository root with Rust 1.100.0 and the repository Wasmtime.
Use a fresh output directory for each stage. The fixed point compares the
second and third builds. A difference between the seed and first rebuild
does not establish divergence.

```text
bazel build //:cli_wasm
cargo +1.100.0 test --locked -p vesper-stage2-gate --test seed_runner
cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_native_objects
cargo +1.100.0 test --locked -p vesper-stage2-gate --test fixed_point stage2_self_compilation_fixed_point
bazel build //:vesper_shipped
VESPER_PORT_COMPILER=$PWD/bazel-bin/shipped/vesper VESPER=$PWD/bazel-bin/shipped/vesper cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_regions --test converted_regions_backends --test lint_cli
$WASMTIME_BIN compile bazel-bin/vesper-cli.wasm -o target/regions.cwasm
VESPER_PORT_COMPILER=$PWD/bazel-bin/shipped/vesper VESPER_REGIONS_CWASM=$PWD/target/regions.cwasm cargo +1.100.0 test --locked -p vesper-cli-tests --test converted_regions
```

The seed runner prepares one compiler per process. Every invocation has its
own Wasmtime store, fuel, WASI context and guest memory. The native corpus
requires object generation for every target. Only linked Linux x86-64 results
count as native execution in this record.

| Check | Observed result |
| --- | --- |
| Committed seed SHA-256 | `b9e69f7a5f9290d1a1b1ccc3fd747c57a0c8349ccf0caa2dc03e35045e2ed2d3` |
| Stage A SHA-256 in the expanded matrix | `026ffeb8a5b3243ad9eda33cafb610e354c3b6c39276ccdbe24d36c0252fbcea` |
| Stage B and C SHA-256 in the expanded matrix | `56aa07e7fcf7d059384c1aa477a01e4fcf0fd79252175df8aa3f7893b76f1805` |
| Stage A and B Wasm programs | 60/60 executions, 30/30 matching component pairs and 60/60 width controls |
| Bootstrap package comparison | 72/72 packages matched on the final rerun |
| Bazel production build | `//:cli_wasm` and `//:vesper_shipped` completed together in 2,818 seconds including companion tools |
| Composed Wasm CLI SHA-256 | `0d97c3acb5861f3a5cc6e6483c2e3518bc784bdef0f788b5ecc054b11cc32f8b` |
| Composed Wasm CLI | 46/46 converted region tests using the Wasmtime command adapter. Package lint regression suite passed |
| Shipped Linux x86-64 CLI SHA-256 | `c1ce9f4a0bf7395aae6b21bac75613d7a137f92ff40b3acfeb1befbab43b6cd6` |
| Shipped CLI suites | 46/46 converted regions, 12/12 backend tests and 37/37 lint tests. No ignored cases |
| Hosted storage | Independently compiled Rust sequence objects for all five targets. The standalone ABI test and the native corpus with VESPER_NATIVE_STORAGE_ROOT set both passed |
| Committed seed | 45/45 tests. The differential test compared 284 runs (9 traps), zero differences. Two more exceeded fuel, 13 used other imports and 134 could not be built by Stage A |
| Native compiler with direct recursion and retained-body checks SHA-256 | `b42d066703662b68c624bd94f415fd1c43a03fa6033d2c809a534cb5db6cfbd1` |
| Recursive append | Eight nested pushes used 32 bytes, returned length 8 and preserved the first element 8. Evaluator, both Wasm widths and Linux x86-64 returned 48 |
| Native compiler with indexed storage SHA-256 | `c1bef20b6fed738db0ab78b7c02b4237b67e8a7b73fae6167ecbb76fec48b4c5` |
| Linux x86-64 and evaluator mixed indexed storage | Both returned 135. One byte, seven bytes of padding, two 40-byte collections and a two-byte replacement exhaust a 90-byte budget |
| Linux x86-64 and AArch64, Darwin x86-64 and AArch64, Windows x86-64 | 166 of 166 objects per target |
| Linux x86-64 early return | Returned 4 before the caller's increment. Linker wrappers counted 1,000 allocations and 1,000 matching frees |
| Linux x86-64 mixed-width growth | Triple record relocation, failed and successful replacement, pop and prefix read returned 96 |
| Linux x86-64 record limit | Accepted 1,048,576 byte buffers and rejected the next reservation with usage unchanged |
| Linux x86-64 bound fault | Status 70 and the ordinary region exhaustion diagnostic |
| Independent generated traces | Four byte budgets, 12 requests per budget. Compared each result, cursor and initialized fields against a Rust range log |

The [Wasm matrix](region-sequence-wasm.md) records the input sources,
memory constraints, compiler hashes and outputs. The
[numeric emitter probe](region-sequence-numeric.md) exercises the retained
builder API with counters enabled and disabled. The
[migration pilots](region-sequence-pilots.md) document why the measured
sites retain their original storage. No successful reservation is assumed by
the proof tools. Unsupported extraction must report its source location.

The committed seed differs from Stage A. The fixed point test reported
17,688,707 bytes for the seed and 26,889,867 for Stage A. A seed refresh
requires separate review.

## Compiler memory

The executable builder ran out of memory while decoding a large function
in `clif::read_func`. Avoiding eager SSA defaults, flushing large plans and
replacing two reserved compiler arenas with measured copies reduced memory
pressure. These changes alone still exceeded 16 GiB. The
[compaction regression](../../packages/vesper-native-clif-opt/README.md)
checks all 1,199,999 edit words after 480 passes over a 600,000-block
input. The retained heap delta fell from 203,103,168 to 135,612,736 bytes.
This is a compiler measurement, independent of the worklist pilots.

Only the single-threaded executable builder requests the 524,288-page
memory64 profile. It reserves up to 32 GiB of virtual address space and
uses 35 address bits internally. A diagnostic replay exceeded 19 GiB.
Its inline view length switches to an extended descriptor at 536,870,911
elements. The region generation tag moves with the address mask. Ordinary
programs and the CLI retain their previous page limits and view formats.

The CLI's `test` command is unavailable in the Rust-free compiler (#1996).
Two heap-profile tests and eleven focused lint unit tests were invoked
through separately compiled Stage 2 probes. Six object batches matched
byte for byte under the standard and private builder profiles.

The CLI executable path previously sent built-in region handlers to a
module emitter that refused their shape. Eligible hosted entry points
now use the region-aware native entry compiler. The CLI retains front-end
checks and normal linking. The composed Wasm CLI can produce the object
on this host, but WASI cannot start the linker. Standalone link checks
covered ordinary output, packages, a displaced buffer and both bound faults.

## Release limits

The native compiler accepts only the layouts and control flow it can lower.
For example, repeated construction requires a local receiver whose uses
cannot carry the descriptor across the loop edge. Indexed collections sharing
the cursor require a single execution per site and space for the static
generation table and payload in the frame. The dynamic cursor charges one
record for each payload and one for the table, matching the evaluator.
The active front end rejects unsupported verification. Keep production
migrations independent until allocation failure, resource usage and proof
obligations are demonstrated for each site.

## Source coverage and warning comparison

The repository gate uses package-aware analysis. In a separate scratch
probe with a package manifest and a local lint policy, the shipped native
CLI reported a missing checked source map for an individual `src/lib.ves`
path. The same native CLI checked the package directory fully, and the
composed Wasm CLI checked the file directly. The diagnostic native build
also showed this difference. The coverage figures below apply to the
recorded package scans. They do not guarantee equivalent behavior for
arbitrary single-file invocations.

The integration checkout contains the earlier package-aware lint changes on
`96e6905dc4546096ce233420ca72417f3eb20656`. Its feature snapshot and the
implementation on the newer base have separate build and lint results.
Use the same package-aware compiler to compare the original 2,499 paths.
The precompiled integration CLI used for the comparison had SHA-256
`84bde8d00680eabb70762c3020be9b4d60733d40b91ac9a1de5822ac0e32c02c`.

| Check | Prior cleanup | Integration |
| --- | ---: | ---: |
| Fully analyzed files | 2,499 | 2,499 |
| Partial files | 0 | 0 |
| Body skips | 0 | 0 |
| Isolated inputs | 46 | 46 |
| L0101 | 6 | 0 |
| L0204 | 4,206 | 4,583 |

Both scans returned a failing lint status. The integration gate checked
the same paths, including the staged CLI override, with no analysis errors.
The allocation proof used to consume one shared budget for the file. It
could stop visiting later declarations while reporting the file as checked.
Each function now starts with its own budget. The package regression went
from 352 of 1,536 expected sites to 1,536. The repository inventory gained
377 candidates across 214 functions. No function had a lower count.
Counts alone cannot prove identity after an edit. The inventory retains
the original and current byte spans, severities and fixability for review.

Run `aspect ci region-inventory -- before.json after.json inventory.json`
on reports saved with `VESPER_LINT_REPORT`. The comparator rejects any
errors, partial files, body skips or changes to the source or isolated
input sets. The allocation findings require individual lifetime, bound
and failure-behavior review before migration. The pilot measurements do
not establish those conditions.

### Newer base

The newer checkout has 271 more in-scope files and does not include the
earlier repository-wide source cleanup. A separate validation checkout
combined the final edited production Vesper files with the source mapping tasks and prerequisite
source repairs. With the same integration CLI it fully analyzed 2,770 of
2,770 files, including 45 isolated inputs. No body skips, partial files
or analysis errors remained. The gate failed on 62,551 diagnostics,
including 5,850 allocation candidates. The earlier snapshot of these same
paths had 62,569 diagnostics. The comparison showed 12 fewer L0623, four
fewer L0104 and two fewer L0615 findings. The two L0204 sites previously
under `effect_entries` now belong to `effect_site`. Every other function
retained its count. This is a different source inventory
and cannot be used to measure a warning delta against the earlier cleanup.

The validation-only repairs include choosing the macOS PMU root alongside
the Linux override, checking Pulse's shared sources, and removing an invalid
GTK slice-returning accessor in favor of a direct borrow of the public
pixel buffer. Review that API change before integrating those repairs.
The feature branch does not depend on the GTK change.
