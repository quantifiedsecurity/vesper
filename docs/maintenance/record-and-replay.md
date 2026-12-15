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
  `-> err n<status> <stdout> <stderr>` otherwise (`result_at` reads token `k`).

The words are the export ABI's, so a recorded value is exactly what the Rust binding
passed to the Vesper object: `Abi::put` of each argument, the bytes of each `&str`.

## Recording a library crate (once, at the tag)

The Rust tests of a port crate call a generated binding (`port/binding.rs`), which calls
the Vesper object. The recorder is a patch to the tag, `tools/goldens/rust-recorder.patch`:
`vesper-port-abi` gets a `record` feature (the runtime that writes the golden), and
`vesper-port-harness` rewrites the binding the compiler generates so that every `pub fn`
reports its arguments and result. It handles the flat export ABI: scalars and `Abi`
values, `&str`, `&[u8]`, `&[T]`, `&T`, `&mut T` and `&mut [T]` (recorded before the call,
and again after the result as the call left it), and `()`, scalar, `Abi`, `String` and
`Vec<T>` results, alone or under `Result`.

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
`Slice[scalar or struct]` arguments including `inout` slices (their end state is compared
too), `Unit`, scalar, `String`, `ChunkSeq[scalar or struct]`, struct and enum results (enums
with tuple or named payloads), and `eff [Fail[E]]`. A word layout comes from the
declarations and is checked against the binding's `WORDS` assertions. It lists every function
it does not replay in the file header and on stderr: `inout` struct values, `Option[T]`,
`i32` and other widths, arrays, other effects.

Measured:

| Crate | Exports | Replayed | Rows | Result | Mutants |
|---|--:|--:|--:|---|---|
| `vesper-span` | 10 | 8 | 1,555 | 8 of 8 pass | 3 of 3 caught |
| `vesper-bench` | 40 | 38 | 499 (of 56,563) | 38 of 38 pass, 1.4 min | 2 of 2 caught |
| `vesper-kinetic` | 76 | 46 | 495 (of 5.2 million) | 46 of 46 pass, 2.5 min | 1 of 1 caught |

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
`Option[T]`, `i32`, arrays and handles are listed as not replayed.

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
- Not recordable (505 in R9/R10): owned handles (`alloc`'s `Book`, `silicon`, `chorus`,
  `quarry`), `repr::` mirror structs (`beacon`, `aura`), callbacks. The recorder has to
  log a handle as a session (the `new`, the calls that take it, the accessors the tests
  read) and the replay has to rebuild it; that is a design of its own, and the largest
  part of what is left.

What a golden does not cover: assertions about the Rust wrapper types themselves
(budgets surfaced as Rust errors, `Debug` text, `Send` bounds), which die with the Rust
crate; and outputs the Rust tests never looked at are recorded as what the Vesper port
returned, so they pin behaviour rather than prove it.

## Not built yet

- A recorder and replay for owned handles, `repr::` mirrors and callbacks (505 of 1,264
  exports in R9/R10): a session per handle.
- `Option[T]`, `i32`, arrays and `inout` struct values in the glue generator.
- A per-function row cap in the recorder (kinetic's raw recording is 856 MB before `trim`).
- Recording the cli tests against the shipped Stage 2 compiler, and dropping the rows
  that do not replay (needs a Stage 2 `vesper`; this box had only the tag's).
- The Stage 2 `vesper test` has not run these replays (the box that built them had only
  the tag's compiler): `aspect acceptance test-goldens` in the acceptance job is their
  first Stage 2 run.
