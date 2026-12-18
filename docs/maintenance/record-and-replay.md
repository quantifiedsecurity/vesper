# Record and replay: Rust tests as goldens

Matt decided on 2026-12-14 that the Rust tests (344k lines) are not ported one by
one. Each crate's cases are recorded once, from the Rust tests at the
`rust-compiler-final` tag, stored as goldens, and replayed from a Vesper test.
No Rust test crate is kept. Issue #7782; first crate: `vesper-span`.

Two kinds of Rust test, two recipes:

| Kind | Where | What is recorded | Replayed by |
|---|---|---|---|
| Library tests of a port crate | `crates/<name>/tests` | every call the tests make into the Vesper package, with its result | `crates/<name>/replay`, a Vesper package |
| Command-line tests | `crates/vesper-cli-tests` | every `vesper` invocation: arguments, input files, exit status and output | `tests/cli/<name>`, a Vesper package that runs `$VESPER` through the Anvil black box |

`aspect acceptance test-goldens` runs every replay package (any package with a
`data/*.calls` file) with `vesper test`, and the mutants below.

## The golden: "calls v1"

Text, one record per line, sorted, so a change shows as a small diff and two
recordings merge by union (`packages/vesper-test-golden/src/lib.ves` reads it):

```
#golden calls v1 span
#provenance rust-compiler-final 37b28997 2026-12-14
@07fb044f8d5fdf27 w20000,8001,100000,200000,100,40000,100,400,100,20000
position s61f09fa680 w0,5 @09b8a1e136e155e7 n1 -> ok w1,0
position s61f09fa680 w0,5 @09b8a1e136e155e7 n9 -> err w4,0
```

- A call is the function name, its arguments, `->`, `ok` or `err`, and the result.
- A token is `n<hex>` (one word: a scalar, or a one-word value), `w<hex>,<hex>,...`
  (words: a struct or enum in its export-ABI layout, or a `Slice[u64]`), `s<hex>`
  (the bytes of a string or byte slice), or `@<id>`.
- A token longer than 48 characters is a blob, `@<fnv1a-64 of the token>`, defined once
  on an `@` line. The same text or line table appears in hundreds of calls.
- `ok` is a return, `err` a raised `Fail`. Calls with the same arguments and result are
  one row.
- Command-line rows: `<command> <arg>... -> ok <stdout>` for exit status 0, and
  `-> err n<status> <stdout> <stderr>` otherwise (`result_at` reads token `k`). A row the Rust-free `vesper` does not answer yet ends with `d<issue>`, a fourth result token (below).

The words are the export ABI's, so a recorded value is exactly what the Rust binding
passed to the Vesper object: `Abi::put` of each argument, the bytes of each `&str`.

### Sessions: handles that later calls take

A handle type that some exported function takes as `&H` or `&mut H` (`vesper-serde`'s
`Doc`) is a session. The recorder follows each such handle by the words it has after each
call (and by the thread that made it; a call on a handle only another thread made may be a
handle that moved, so that other session is dropped), and writes the calls on it as rows of one session:

```
~3f7c9a4e1b2d5a60.000000 doc_new -> ok $0 w n0 n0
~3f7c9a4e1b2d5a60.000001 doc_parse $0 @72ff782a25933aef w100000,40,10000,40000,100000,1000000,400000 -> ok w0,105,1,3,c1,1,0 n105 n20a
```

- The first token is `~`, the session id (the FNV-1a hash of its rows, so equal sessions
  of two tests are one) and the step. The function name is the second token, and the
  arguments follow it, so an ordinary replay of a function skips these rows.
- `$<n>` is a handle by the number it was made with in its session. A call that returns
  a handle writes `$<n>` and then the tokens of the handle's `pub` fields; a call that
  takes `&mut H` writes the same tokens after its result, as the handle was left.
- `repr::` mirrors (`#[repr(C)]` word structs such as `repr::Limits`) are recorded
  through `to_value`, as the `Abi` value they mirror, as an argument or a result.
- A session whose two handles had the same words at a call, so that they could not be told
  apart, and a call that takes handles of two sessions, are left out (the recorder says so).
  A call on a handle it never saw made is dropped.

The replay holds one `Tables` per session (a table of handles per type and the recorded
number of each), starts fresh at each session id, and makes each call with the handle it
finds by its number.

## Recording a library crate (once, at the tag)

The Rust tests of a port crate call a generated binding (`port/binding.rs`), which calls
the Vesper object. The recorder is a patch to the tag, `tools/goldens/rust-recorder.patch`:
`vesper-port-abi` gets a `record` feature (the runtime that writes the golden), and
`vesper-port-harness` rewrites the binding the compiler generates so that every `pub fn`
reports its arguments and result. It handles the flat export ABI: scalars and `Abi`
values, `&str`, `&[u8]`, `&[T]`, `&T`, `&mut T` and `&mut [T]` (recorded before the call,
and again after the result as the call left it), and `()`, scalar, `Abi`, `String` and
`Vec<T>` results, alone or under `Result`. An owned handle result (a struct of
`words: [u64; N]` such as semver's `Q` and `R`) is read out through its borrowed view
(`QRef`) and recorded as the tokens of the Vesper struct's `pub` fields, in declaration
order: a scalar as `n`, a `ChunkSeq[u64]` as `w` words, a `ChunkSeq[u8]` as `s` bytes.
The other fields are scratch state and are not recorded. The generator reads the same
`pub` fields and writes `put_<handle>` to match; a handle with any other public field
type is skipped with its reason in the header.
A handle whose content is read by the Rust caller through its accessors (silicon's `Fdt` and `SvdParsed`, which
`dtb_parse` returns and the Rust `DeviceTree` is built from) has no later call that shows its
content: declare its fields `pub` in the library, so the replay compares them. Visibility only:
the binding does not change. The recorder patch carries the same edit for the tag's copy.

```sh
git worktree add ../tag rust-compiler-final && cd ../tag
git apply /path/to/tools/goldens/rust-recorder.patch
git lfs pull --include bootstrap/stage2-seed/stage2.wasm
cargo build --release -p vesper --bin vesper        # 8 minutes on 4 cores
export VESPER_PORT_COMPILER=$PWD/target/release/vesper VESPER_PORT_RECORD=span
export VESPER_RECORD_OUT=/path/to/span.calls
export VESPER_RECORD_PROVENANCE="rust-compiler-final $(git rev-parse --short HEAD) $(date +%F)"
cargo test -p vesper-span --features vesper-port-abi/record --test span --test port_memory
git checkout crates/*/port/binding.rs               # the instrumented bindings
```

`VESPER_PORT_RECORD=<library>` makes the harness write the instrumented binding of that
library (and only that one) instead of checking it, so run it in a scratch worktree. A
function the recorder cannot record is left as it is and named in a build warning. The recording is repeatable: running it
again gives the same file. Copy it to `crates/<name>/replay/data/<name>.calls`.

When the Rust tests do not reach a boundary, record more inputs the same way. A test that reads its
inputs from a file named by an environment variable (`tools/goldens/serde-float-boundaries.txt`, read
by `crates/vesper-serde/tests/float_boundaries.rs` in `rust-recorder.patch`) makes the calls; `vesper-glue
trim <in> <out> 100000 60000` keeps all its rows, and `vesper-glue merge <out> <in>...` joins it to
the library's other trimmed recording (one header, each blob once). The serde float file has halfway
cases of every shape (an exact tie that rounds to even at scale -4 to 23, a tie with a lone `1` far past
the 19th digit), the subnormal edges (the shift reaches 63, 64 and 65 bits), the largest and smallest
values, digit-count and exponent edges, and the bit patterns of doubles Grisu gives up on (Dragon decides).

## Replaying (the Vesper side)

`crates/vesper-span/replay` is the template (`Loom.toml`, `src/main.ves`, `data/span.calls`,
`mutants.json`). The package depends on the crate's Vesper package and on
`@vesper-test/golden` (`packages/vesper-test-golden`: `index`, `call`, `arg`, `result`,
the decoders `decode_word(s)` and `decode_bytes`, the writers `push_word(s)` and
`push_bytes`, and `matches`). `include_str("data/<name>.calls")` embeds the golden, so a
replay test is pure (no file access); only `data/` files are package assets for Bazel.

For each exported function the glue decodes the arguments from the words, calls the
function under a `handle Fail[...]`, encodes the result as the same tokens, and `matches`
compares them with the recorded ones. One `@test` per function, with a floor on the
number of rows (`LEAST_*`) so an emptied golden cannot pass. Run it with
`vesper test crates/<name>/replay --fuel 400000000`; the span replay needs under 30M
steps per test, the bench replay under 400M.

The glue is the part that costs when written by hand: about 75 lines of Vesper per exported
function (span: 8 functions and 7 types in 590 lines). It is regular, so it is generated
(next section).

### Generating the glue (`vesper-glue`)

`tools/goldens/rust-recorder.patch` also adds `vesper-glue`, a std-only Rust binary in
`vesper-port-harness` (it runs at the tag, next to the recorder; the glue it writes is kept
by hand afterwards). It reads the library's `pub` structs, enums and functions from
`crates/<name>/vesper/src/*.ves`, keeps the functions `port/binding.rs` exports, and writes
`Loom.toml` and `src/main.ves` of the replay package (no `BUCK`: `sync-loom-files` manages only `packages/*` and the `vesper`/`port` directories of a crate, so a generated one there is stale):

```sh
cd ../tag && cargo build -p vesper-port-harness --bin vesper-glue
# keep at most 12 rows per function, spread over the recording, plus the 2 with the smallest
# arguments (the edge cases a mutant flips; a golden is read whole by include_str, which stops
# at 1 MiB, and a replay costs 10 to 100 ms a call, so rows are CI minutes):
target/debug/vesper-glue trim /tmp/bench.raw.calls /tmp/bench/bench.calls 12   # [max row bytes]
target/debug/vesper-glue crates/vesper-bench /tmp/bench/bench.calls ../vesper/crates/vesper-bench/replay
mkdir ../vesper/crates/vesper-bench/replay/data && cp /tmp/bench/bench.calls $_
```

It supports scalars (`u8` to `u64`, `usize`, `i64`, `f32`, `f64`, `bool`), `Str` and
`Slice[scalar or struct]` arguments including `inout` slices and `inout` scalars (their end
state is compared too), `Unit`, scalar, `String`, `Option[scalar]`, `ChunkSeq[scalar or struct]`,
struct and enum results (enums with tuple or named payloads), session handles as arguments
(`in`, `inout`) and results, and `eff [Fail[E]]`. A replay generated now is one `test_replay`
that goes through the golden once (indexing a 200 KB golden costs seconds in the evaluator,
so a test per function, as `vesper-span`, `vesper-bench` and `vesper-kinetic` have, repeats
that): it makes every plain call, and every session on fresh handles, and holds each function
to its floor. A word layout comes from the
declarations and is checked against the binding's `WORDS` assertions. It lists every function
it does not replay in the file header and on stderr: `Option` of a struct as an argument,
widths other than `i32`, `i64` and the unsigned ones, arrays, other effects. An `inout` copy
struct (serde's `NdCursor`) is passed and its words after the call compared; an `Option` of a
struct result is its tag then the struct, a `None` padded with zero words. `trim` cuts every session to its first 150 rows (a prefix of a session is a session;
`trim <in> <out> <cap> [max row bytes] [session rows] [max session bytes] [extra sessions] [function]`) and keeps the
cheapest sessions that between them call every function and fail in every way a call fails
(fabric sessions of the silicon tests run to 450,000 rows); a failing plain row is kept for each
kind of error too. `extra sessions` adds that many more, spread from the shortest to the longest
(only sessions that call `function`, when given): a fuzzer's mutation phase starts after
`initial_random` runs, which is past the first 150 rows, and the DPOR branches that a mutant flips
need runs of several conflicting fibers, so the covering sessions alone leave mutants alive. When
the Rust tests never reach a branch, record it with a test of its own (`vesper-crucible`'s
`tests/record_depth.rs`, in `rust-recorder.patch`) and `merge` its trimmed rows. A `Vec<T>` or
`sink ChunkSeq[T]` argument is recorded and replayed like a slice.

Measured:

| Crate | Exports | Replayed | Rows | Result | Mutants |
|---|--:|--:|--:|---|---|
| `vesper-span` | 10 | 8 | 1,555 | 8 of 8 pass | 3 of 3 caught |
| `vesper-bench` | 40 | 38 | 499 (of 56,563) | 38 of 38 pass, 1.4 min | 2 of 2 caught |
| `vesper-kinetic` | 76 | 46 | 495 (of 5.2 million) | 46 of 46 pass, 2.5 min | 1 of 1 caught |
| `vesper-serde` | 40 | 35 (4 have no test calling them) | 1,082 (of 1.8 million), 201 in sessions; 413 `number_decode` and 89 `value_write` rows (and 89 `value_size`) are float boundaries | 1 test, 36 s, passes | 8 of 8 caught |
| `vesper-silicon` | 106 | 92 | 1,371 (of 1.9 million), 877 in sessions | 1 test, 43 s, passes | 8 of 8 caught |
| `vesper-crucible` | 39 | 36 (3 have no test calling them) | 7,320 (of 3.7 million), nearly all in sessions, kept under the 400M test fuel; the explorer and fuzzer sessions come from `tests/record_depth.rs` | 1 test, 85 s on the tag's compiler, passes | 5 of 5 caught (an unbounded-DPOR mutant no recorded call can see was dropped) |
| `vesper-alloc` | 25 | 25 | 2,643 session rows (of 17 million), 47 `config_check` rows trimmed to 12 | 1 test, 44 s on the tag's compiler, passes | 5 of 5 caught |
| `vesper-ebpf` | 136 | 135 (`verifier_refine_jmp` returns a pair) | 3,345 rows (of 5 million) from the corpus tests, the small hand-written test files and `tests/record_depth.rs` | 1 test, 87 s on the tag's compiler, passes | 13 of 13 caught |

`vesper-bench` has `i64`, slices of structs and struct-payload enums; `vesper-kinetic` has
floats and `&mut [T]` buffers. The glue type-checked on the first run for each. Functions not
replayed are ones with no recorded calls (a row over 6,000 bytes is dropped by `trim`) and
the types above. Replaying exposed one gap in `@vesper-test/golden`, now fixed: `matches`
compared only the first result token, which a function with `&mut` arguments does not have.

### A package that links native objects: `tests/executable/<name>`

`vesper test` refuses a package whose closure has a `[package] objects` entry (`@vesper-std/hash-sys`
for BLAKE3, so `@vesper/fmt`): the unit-test engine has no object linker. Its replay is a program
instead, in `tests/executable/<name>`: `pub fn main() -> u64` returns a bit per function that did not
replay (0 when all did). `aspect acceptance test-goldens` builds it with `vesper build` and runs it; a
mutant is caught when it exits non-zero. Host calls such as `blake3` replay there too
(`capability_ceiling` lists `Ffi[Blake3]`).

A package's sources and the files it embeds with `include_str` are limited to 1 MiB together, so a
golden over 1 MiB is split across packages. The glue is a library (`tests/executable/fmt-glue`:
`rows`, `mismatches`) and each golden file is an executable of ten lines beside it
(`fmt`, `fmt-large-1` to `fmt-large-4`; the large ones hold the 40 `format` rows whose source is over
40 KB). Mutants go in the package that exercises them.

`vesper-fmt` (`tests/executable/fmt*`) and `vesper-lean-syntax` (`tests/replay/lean-syntax`, a unit-test
replay) were retired this way (#7776); a crate whose Rust is gone has no `crates/<name>/replay`, so its
replay lives under `tests/`.

An owned handle result (`RecoveryFormat`) is not recordable by the flat recorder. For `vesper-fmt` the
recording at the tag had one row per accessor (`recovery_ok`, `recovery_edits`, ...) written from the
Rust wrapper that called the port, and the glue makes the `format_recovery` call again for each row.

## Adequacy: mutants

A replay that no change can fail proves nothing. `replay/mutants.json` lists edits to the
Vesper source (`file`, the text `from` that occurs once, `to`) and the tests that must
then fail (`fails`). `aspect acceptance test-goldens` applies each, runs the replay, and
restores the file. The span mutants are the three divergence edits the Rust tests used
to catch (`EDITS` in `crates/vesper-span/build.rs`); each fails exactly one replay test.
A crate's replay is not done until the Rust tests' own divergence edits fail it.

`vesper-serde`'s float rows were checked against 48 edits of `lemire.ves`, `grisu.ves` and
`dragon.ves` (rounding and tie conditions, subnormal shift, Clinger and digit limits, Grisu's
acceptance window, Dragon's rounding, the layout boundaries of the text): the rows fail 32 of them. The
other 16 are an inequality flipped at a value that a 64-bit remainder equals only by chance (`<` for `<=`
on `plus1rem < delta1`), a branch no input reaches (`lo <= 0` for `lo <= 1` in the halfway test; none of 60,000
exact ties had `lo` of 1) or an edit with the same output; `mutants.json` holds three of the 32.

## Command-line tests (Anvil black box)

`crates/vesper-cli-tests` has 146 files that spawn `$VESPER` and assert on status, stdout
and stderr. They are recorded and replayed with no per-test glue:

1. Record (at the tag, `tools/goldens/rust-cli-recorder.patch`). `vesper-cli-shim` stands
   in for the compiler: it runs the real one with the same arguments, directory, stdin and
   environment, passes everything through, and appends one row per run,
   `vesper <argv> <files> <stdin> <cwd> -> ok n<status> s<stdout> s<stderr>`. The files are
   the test's scratch directory (the first directory under the temp directory that an
   argument names) as it was before the run; its path is written `$S` and the repository
   `$R`, in the arguments and in the output. `vesper-cli-record` runs every test of every
   test binary on its own with the shim, and keeps a test's rows only if the test passed.
   ```sh
   cargo test -p vesper-cli-tests --no-run          # prints the test binaries
   vesper-cli-record <shim> <real vesper> <repo> out.calls <test binary>...
   vesper-glue trim out.calls tests/cli/<name>/data/cli.calls 250   # vesper-glue: PR #7812
   ```
2. Replay. `@vesper-test/cli` (`packages/vesper-test-cli`) makes a fresh scratch directory,
   writes the files, runs `$VESPER` there through the black box with the arguments (`$S`
   and `$R` put back, and the working directory as recorded), and requires the same status,
   stdout and stderr. A package is a golden and a `main` that calls
   `replay_all($VESPER, $VESPER_REPO, include_str("data/cli.calls"), least)` and exits 0 or 1
   (`tests/cli/recorded`). It is built into an executable, not run by `vesper test`: a unit
   test gets no environment, file or process host in the Stage 2 test engine, and
   `aspect acceptance test-goldens` builds and runs every package under `tests/cli/` with
   `VESPER` and `VESPER_REPO` set. A row that differs is named on stderr (`cli row 7 differs`);
   `vesper-glue drop in out 7` removes it.
3. Delete the Rust files and their `BUILD` entries.

Measured at the tag: 714 tests in 145 binaries, 433 pass on the tag's Rust compiler
(2,065 rows), 281 fail or time out there because they were written against the Stage 2
compiler. Record with `<real vesper>` set to the shipped Stage 2 compiler instead: a test
that passes there has validated every row it recorded. `tests/cli/recorded` replays 242 of
the 2,057 rows (check, run, emit, build, forge, jit, lint, verify, lsp, fmt, test, graph).
Rows that cannot replay faithfully, about 2%, are dropped: output that depends on a
build cache (`--ui=ansi` progress), on the name of the scratch directory (the default
library name comes from it), or on which tools are installed (a `vesper-attest` "was not
found next to the executable" answer, or Lean missing): the shipped installation has them.
The shim also records nothing for a scratch directory with a symlink or a read-only file.

### Expected declines (#7324)

A cli package may hold a second golden, `data/declines.calls`: rows recorded from a Rust test
that passed on the compiler at the tag, which the Stage 2 `vesper` does not yet answer the
same way (a decline, a different diagnostic, a different output). Its `main` replays both:
`replay_all` over `cli.calls` must match, and `replay_declined` over `declines.calls` must
differ on every row (`@vesper-test/cli`). A declined row that starts to match is named on
standard error (`cli declined row 7 now matches the recording: move it to cli.calls`), so the
replay turns red when the engine lands, as the `#[should_panic(expected = ...)]` of the Rust tests did.
A row that cannot be run at all (no scratch directory, fixture files not written, compiler not started)
is not a decline: it fails the replay.
Moving a row is a move between the two files: the replay says which index.

`tests/cli/check-conformance*` hold the check, checker, conformance and converted cases of
`crates/vesper-cli-tests` (22 files at the tag, 208 tests, 421 rows at the tag; the
`#[should_panic(expected = "not yet in the Rust-free vesper (#2922)")]` markers were removed from
the tag's copy first, so those tests ran against the Rust compiler and recorded its answers):

| Package | Rows | Recorded on | Replayed on Stage 2 |
|---|--:|---|---|
| `tests/cli/check-conformance` | 332 + 21 expected declines | the Rust `vesper` at the tag | 332 match, 21 differ (check, run and one `emit --emit lean`) |
| `tests/cli/check-conformance-native` | 55 + 3 expected declines (`build` and `emit` other than lean; the declines are a `define_function` decline, a different `emit` output and a body-hook refusal) | the Rust `vesper` at the tag | 55 match, 3 differ on the native shipped compiler |
| `tests/cli/check-conformance-stage2` | 244 | the Stage 2 `cli_wasm` (rows of tests that passed there) | all match |

`check-conformance-stage2` covers what the tag does not have (`chapter3_conformance`,
`chapter4_*`, `checker_type_aliases`, and the newer tests of `converted_capability_effects`,
`converted_regions`, `converted_regions_backends`, `converted_trace_effects`): those tests
only exist for Stage 2, and a test that passed there has validated its rows. The other 31 tests of
those files fail on the Stage 2 CLI, so they leave no rows. Rows with a repository or
`/tmp` path inside a recorded file, and rows over 17,000 bytes, are dropped. A package's sources
and its goldens together stay under 1 MiB (`include_str`).

All three packages pass on the native shipped compiler (`bazel build //:vesper_shipped_stage2`, which
needs a 24 GB swapfile on a 15 GB box and takes about 100 minutes there: the exe builder's `inline`
phase passes 14 GB). The `cli_wasm` build (2 minutes, run by Wasmtime as `$VESPER`) declines every
`build`, so it replays only the packages without native rows; the replay executable is built by the
exe builder (`vesper-port-build --stage2-exe`).

Part 2 of the cli tests (build, native, verify, ffi, vsys, wasm; #8344) was recorded this way
from main's versions of 53 files (205 tests), run at the tag with `--include-ignored` (the recorder
passes it: main marks the tests the Rust-free `vesper` declines `#[ignore]`, and the tag's Rust
answers them). Main's tests are newer than the tag, so the tag's `vesper` cannot run some of them
(`--alloc-stats`, lent places, the nonzero niche): record those against the shipped Stage 2 `vesper`
with its tools beside it (`bazel build //:shipped_tool_fuzz` and the others; the shipped build
needs a 24 GB swapfile on a 15 GB box) and add only the rows whose input the tag did not record.
Result: 112 tests pass on both compilers, 39 only on Stage 2 (written after the tag), 27 only at the tag (the ones main marks `#[ignore]`); 24 pass on neither (the 14 Lean tests below, `ffi_bridge` 5, `ffi_vsys_imports` 1, `verify_extract_cli` 4) and have no rows. The tag's run gave 403 rows, Stage 2's 400, and 547 rows after the union
and `vesper-glue trim <in> <out> 100000 400000`, in eight packages under `tests/cli/` (`build`,
`verify-1` to `verify-5`, `ffi-1`, `ffi-2`): a golden is limited to 1 MiB, and a row holds the
scratch files and the hex of both streams, so `split` the merged golden at about 880 KB. Replaying
all eight on Stage 2 takes under 20 seconds.

An answer the Rust-free `vesper` does not give yet is an expected decline (#7324): the replay
of the row differs, so the row ends with a fourth result token `d<issue>` (`d7324`). A row
with the token must still differ: when the compiler starts to answer it, the replay says
`cli row N matches now` and fails, and the token goes. 184 of the 547 rows are marked
(139 of ffi-1: `#6504`, `.vsys` check and run). To mark rows: replay, then append ` d7324` to
the rows named `cli row N differs` (N counts rows from 0, not lines).

Not recorded: the 13 `lean4lean_*42` files and `resource_model42` (14 tests) run `lean` directly
and need a Lean toolchain, which the recording box did not have; they stay Rust tests until the
Lean replay lane takes them.

A fixture whose files embed absolute paths (the dependency path of a `Loom.toml`, a temporary file name inside a source) cannot replay on another host: the replay restores file contents verbatim and expands `$R` and `$S` only in arguments. Five `vsys_packages` rows had them and were dropped; check a new recording with `grep 2f686f6d652f` (the hex of `/home/`) and `2f746d702f` (`/tmp/`).


Part 3 of the command-line tests (#8342) was recorded on the Stage 2 `vesper` built from main
(`bazel build //:vesper_shipped_stage2`, about two hours on a 15 GB box with a 24 GB swap file; the
CLI exe step peaks near 11 GB), with the main test sources compiled in the tag worktree and the tool
exes built by that compiler (`vesper build packages/vesper-tool-<name>`). 1,832 rows from 60 test
binaries, trimmed to the replay packages `tests/cli/{tools,bench,tool-kits,forge,lint,doc,test-runner,
package,lsp,capability,sim,misc}` (each under 1 MiB of golden), each replayed clean on that compiler.
Rows whose output cannot repeat are dropped: a timing field (`render_us`), a working directory the shim
recorded as the scratch directory though the test ran in the repository, and a pid in a path. The tests of
`cas_cli`, `highlight_cli` and `attestation_import_cli` are replaced by their rows, and `vesper-chrono`,
`vesper-ebpf` objects the other tests built in process are now fixtures (`tests/fixtures/chrono_bundles`,
`tests/fixtures/ebpf_cli`), so `vesper-cli-tests` no longer depends on `vesper-bench`, `vesper-chrono`,
`vesper-ebpf`, `vesper-ffi`, `vesper-highlight` or `vesper-loom-cas`.

Tests that inspect more than output (files the command wrote, a long-running server, a
signal) need the interactive half of the black box (`start_piped`, `poll`); they are a
small share of the 146 files (`lsp_cli`, `anvil_cli`, `*_serve`).

## Cost per crate

Measured on the 25 crates of lanes R9 and R10 (`crates/*/port/binding.rs` at main). An
export is "recordable" when the recorder handles its arguments and result: scalars and
`Abi` values, `&str`, `&[T]`, and `&T`, `&mut T` and `&mut [T]` (a `&mut` argument is
recorded before the call and again, after the result, as the call left it). What it cannot
record is an owned handle (`&mut Book`, a `Q` or `R` result), a `repr::` mirror struct
(raw words of a Vesper copy struct, not an `Abi` value), and a callback.

| Crate | Rust test lines | Exports | Recordable | Not recordable |
|---|--:|--:|--:|--:|
| ebpf | 10,713 | 163 | 157 | 6 |
| alloc | 9,499 | 25 | 2 | 23 |
| kinetic | 8,253 | 76 | 76 | 0 |
| serde | 7,760 | 39 | 10 | 29 |
| quarry | 7,221 | 123 | 122 | 1 |
| grammar | 7,138 | 36 | 36 | 0 |
| silicon | 6,977 | 106 | 18 | 88 |
| chorus | 5,736 | 96 | 18 | 78 |
| tensor | 5,407 | 59 | 59 | 0 |
| ignis | 4,184 | 56 | 22 | 34 |
| crucible | 3,623 | 39 | 4 | 35 |
| warp-tcp | 3,097 | 62 | 41 | 21 |
| resonance | 3,014 | 36 | 32 | 4 |
| bench | 2,848 | 40 | 40 | 0 |
| fusion | 2,542 | 31 | 31 | 0 |
| vault | 1,771 | 22 | 15 | 7 |
| aura | 1,565 | 40 | 5 | 35 |
| warp-bbr | 1,519 | 42 | 16 | 26 |
| semver | 1,493 | 3 | 3 | 0 |
| warp-shard | 1,375 | 29 | 6 | 23 |
| warp-crypto | 1,244 | 49 | 17 | 32 |
| warp-wheel | 1,149 | 34 | 5 | 29 |
| beacon | 903 | 16 | 4 | 12 |
| simpulse | 817 | 25 | 3 | 22 |
| simd | 787 | 17 | 17 | 0 |
| **Total** | **100,635** | **1,264** | **759** | **505** |

(Whole tree, 62 port crates: 2,516 exports, 1,606 recordable, 29 crates entirely
recordable.) The glue generator reads the same declarations, so it covers an export when the
recorder does and its types are scalars, `Str`, slices, and structs and enums of those;
arrays and handles by value are listed as not replayed.

Sizing (measured on span, bench and kinetic): one record run per crate (minutes, plus a
`trim`), one `vesper-glue` run (seconds), and 1 to 3 mutants written by hand; the replay
glue is generated (span 590 lines, bench 2,600, kinetic about 2,000). Time goes to
`vesper test` (bench 1.4 minutes, kinetic 2.5 minutes in the evaluator at 12 rows per
function; `aspect acceptance test-goldens` reruns only the tests a mutant must fail, with
`--filter`, about 5 seconds each) and to the exports the generator skips. On a pull request (`BASE_SHA` set by `linux-checks.yml`) the task skips a replay unless a file
in its closure changed since the merge base: its own package, the packages its Loom.toml
reaches (the replayed library, `@vesper-test/golden`), or `.aspect/goldens.axl`. The
command-line replays under `tests/cli/` always run (seconds, and the compiler is their
subject); the scheduled run has no base and runs everything. A replay is CI
time: keep the rows per function low and rely on the smallest-input rows and mutants for
adequacy, not volume.

- Recordable exports (759 of 1,264 in R9/R10, 1,606 of 2,516 in the tree): record, trim,
  generate, run, write mutants. About a lane-day per large crate, a few hours per small one.
- Recordable now also: functions that return an owned handle by value (semver `compare`
  and `release`, pilot: the semver replay, `tests/goldens/semver` in the semver deletion PR, 126 rows, 4 mutants, 12 seconds).
- Recordable now also: handles that later calls take (sessions) and `repr::` mirrors that
  are one value (not slices of them). Pilot: `vesper-serde`'s `Doc`, `crates/vesper-serde/replay`
  (27 functions, 5 mutants). Not yet: `repr::` slices, callbacks, a handle passed by value
  into a call, calls that take two handles of one type or of two sessions.

What a golden does not cover: assertions about the Rust wrapper types themselves
(budgets surfaced as Rust errors, `Debug` text, `Send` bounds), which die with the Rust
crate; and outputs the Rust tests never looked at are recorded as what the Vesper port
returned, so they pin behaviour rather than prove it.

## Not built yet

- A recorder and replay for callbacks, `repr::` slices, and calls that join two sessions.
- Arrays and `Option` arguments in the glue generator.
- A per-function row cap in the recorder (kinetic's raw recording is 856 MB before `trim`).
- Recording the rest of the cli tests (parts 1 and 3 of the cli-tests plan: #8343, #8342) against the shipped Stage 2 compiler. Part 2 is done (above).
- The Stage 2 `vesper test` has not run these replays (the box that built them had only
  the tag's compiler): `aspect acceptance test-goldens` in the acceptance job is their
  first Stage 2 run.

## Mutant checks must tell fuel from a mismatch

`vesper test` prints `FAIL ... (execution fuel exhausted)` when a mutant makes the replay slower,
which looks like a catch. The replay itself must fit the 400M test fuel of `.aspect/goldens.axl`
with room to spare (the crucible replay at 130 s did not), and a mutant counts as caught only when the
failure is a mismatch (`assertion failed`), not fuel.

## Depth for a golden, learned on `vesper-ebpf`

- A sample of millions of corpus calls rarely holds the edge values a mutant flips. Record the small
  hand-written test files on their own (`cargo test --test a --test b`), trim them with a high cap, and
  merge them with the trimmed corpus; add a `tests/record_depth.rs` that calls the exports at the edges.
- `vesper-glue merge` keeps one copy of a session id and of a plain row that an earlier input holds.
- A result or handle with private fields records nothing the replay can read: make the fields `pub`
  in the library (as `Outcome` is) when the replay must check them. The binding names a type with its
  module path (`vesper__ebpf__verifier__Pools`), the sources without it.
- A mutant that only changes a private result (`RunResult`) cannot be caught from outside; the
  `byte-before-data-readable` mutant was dropped for that reason.
