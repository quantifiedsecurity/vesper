# Record and replay

Vesper packages replay library and command-line tests from golden files.
Most recordings use the Rust tests at the `rust-compiler-final` tag.
The provenance header in a recording identifies its source.
`aspect acceptance test-goldens` runs every replay and checks that each one
can fail.

| Kind | Golden | Replayed by |
| --- | --- | --- |
| Library tests of a port crate | every call the tests made into the Vesper package, with its result | `crates/<name>/replay`, or `tests/goldens/<name>` and `tests/replay/<name>` for a library with no crate left |
| Library whose package links native objects | the same | `tests/executable/<name>`, built into an executable |
| Engines that run whole worlds (`@vesper/kinetic`) | scenes: the words that built an engine, the operations applied to it and the bytes it produced | `tests/executable/kinetic-engines` and `tests/executable/kinetic-diff`, built into executables |
| Parser tests | the digest of the rows each parser entry gave for every source the tests fed it; the update kind of each incremental update; the digest of each sugar expansion; the digest of the module of each parse | `tests/replay/syntax-1`, `syntax-2`, `syntax-3` and `syntax-4`, through `tests/replay/syntax-glue` |
| Devicetree reading (`@vesper/silicon-host`) | the digest of the text that each fixture blob, and each blob with patched bytes, reads as; the blobs themselves | `tests/executable/silicon-devicetree`, built into an executable |
| RISC-V interrupt controllers (`@vesper/silicon-host`): PLIC, APLIC, IMSIC and CLINT routing, delivery and guest files | the digest and length of the transcript of each seeded run over a devicetree fixture; the fixtures | `tests/executable/silicon-intc`, built into an executable |
| RISC-V interrupt controllers against QEMU (`@vesper/silicon-host`) | register scripts and what QEMU 8.2.2 printed for them; the devicetrees of the three boards; the bare-metal interpreter that runs a script on QEMU | `tests/executable/silicon-aia`, built into an executable |
| Accessor generator and register hazard checker (`@vesper/silicon-host`) | the generated accessor modules of four RP2040 peripherals; the digest and length of the findings of a trace over every register of the device; the vendor SVD | `tests/executable/silicon-pac`, built into an executable |
| Hardware models (`@vesper/silicon-host`): SVD registers, SPI typestate, DMA, caches, page frames and interrupt masking | the digest and length of the transcript of each scripted section; the SVD files and devicetree the scripts read | `tests/executable/silicon-models`, built into an executable |
| Quarry storage (`@vesper/quarry-store` and the catalog, store log, tree and transaction table packages under it) | scripts for each package's probe, the store's opening with crash images written in by `poke` lines, and the transcript of each | `tests/executable/quarry-store`, built into an executable that builds the probes with `$VESPER` |
| Quarry SQL (`@vesper/quarry`): front end, optimizer, executors, access planner and slotted pages | each call's entry point, inputs and results, as words and bytes | `tests/executable/quarry-sql`, built into an executable |
| Quarry record store (`@vesper/quarry-device`, `quarry-wal`, `quarry-pool` and `quarry-durable`) | scripts for each package's probe and the output of each | `tests/executable/quarry-storage`, built into an executable that builds the probes with `$VESPER` |
| Command-line tests | every `vesper` invocation: arguments, input files, exit status and output | `tests/cli/<name>`, built into an executable that runs `$VESPER` |

## The golden format: `calls v1`

A golden is text with one record per line, sorted, so a change shows as a
small diff and two recordings merge by union.
`packages/vesper-test-golden/src/lib.ves` reads it.

```
#golden calls v1 span
#provenance rust-compiler-final 37b28997 2026-12-14
@07fb044f8d5fdf27 w20000,8001,100000,200000,100,40000,100,400,100,20000
position s61f09fa680 w0,5 @09b8a1e136e155e7 n1 -> ok w1,0
position s61f09fa680 w0,5 @09b8a1e136e155e7 n9 -> err w4,0
```

- A call is the function name, its arguments, `->`, `ok` or `err`, and the
  result. `ok` is a return and `err` a raised `Fail`. Calls with the same
  arguments and result are one row.
- A token is `n<hex>` (one word: a scalar or a one-word value),
  `w<hex>,<hex>,...` (words: a struct or enum in its export-ABI layout, or a
  `Slice[u64]`), `s<hex>` (the bytes of a string or byte slice),
  `z<len>[,<offset>:<hex>]...` (a byte slice of `len` bytes that is zero
  outside the runs listed, all numbers in hex, so a guest memory image fits in a
  golden), or `@<id>`.
- A token longer than 48 characters is a blob, `@<FNV-1a 64 of the token>`,
  defined once on an `@` line.
- The words are the export ABI's (see [porting a crate](porting-a-crate.md)),
  so a recorded value is exactly what the Rust binding passed to the Vesper
  object.

### Sessions

A handle type that an exported function takes by reference (`vesper-serde`'s
`Doc`) is a session. The calls on one handle are rows of one session:

```
~3f7c9a4e1b2d5a60.000000 doc_new -> ok $0 w n0 n0
~3f7c9a4e1b2d5a60.000001 doc_parse $0 @72ff782a25933aef w100000,40,10000,40000,100000,1000000,400000 -> ok w0,105,1,3,c1,1,0 n105 n20a
```

- The first token is `~`, the session id (the FNV-1a hash of its rows, so
  equal sessions of two tests are one) and the step. The function name and
  arguments follow, so a replay of plain calls skips these rows.
- `$<n>` is a handle, numbered in the order its session made it. A call that
  returns a handle writes `$<n>` and then the tokens of the handle's `pub`
  fields. A call that takes the handle `inout` writes the same tokens after its
  result, as the handle was left.
- `repr::` mirror structs are recorded as the value they mirror.

The replay keeps one table of handles per session and makes each call with
the handle it finds by its number.

## Replaying a library

`tests/goldens/span` is the template: `Loom.toml`, `src/main.ves`,
`data/span.calls` and `mutants.json`. The package depends on the crate's
Vesper package and on `@vesper-test/golden` (`packages/vesper-test-golden`:
`index`, `call`, `arg`, `result`, the decoders `decode_word(s)` and
`decode_bytes`, the writers `push_word(s)`, `push_bytes` and `push_buffer`,
and `matches`). `push_buffer` writes a buffer a call left behind, and compares it
with the recorded `z` token where the recording has one.
`include_str("data/<name>.calls")` embeds the golden, so a replay test reads
no files.

For each exported function the glue decodes the arguments, calls the function
under a `handle Fail[...]`, encodes the result as the same tokens, and
`matches` compares them with the recording. Each function has a floor on the
number of rows it must replay, so an emptied golden cannot pass. Run a replay
with:

```sh
vesper test crates/<name>/replay --fuel 400000000
```

The replay must fit that fuel with room to spare.

`vesper test` cannot run a package whose closure has a `[package] objects`
entry, because the test engine has no object linker. Such a replay is a
program under `tests/executable/<name>`: `pub fn main() -> u64` returns a bit
for each function that did not replay, so 0 means all passed. The task builds
it with `vesper build` and runs it.

A package's sources and the files it embeds with `include_str` are limited to
1 MiB together. A larger golden is split across packages that share a glue
library, as `tests/executable/fmt-glue` does for `fmt` and `fmt-large-1` to
`fmt-large-4`.

A golden larger than that stays one package when its `main` reads it from `$VESPER_REPO` at run
time instead of embedding it: `tests/cli/sim-scenarios` holds the 1,892 `vesper sim` rows of the
scenario decode, validation and fiber suites that way, and the `sim-record*` and `sim-replay*` packages
its 706 record and replay session rows.

## Libraries joined from fragments

The Warp connection-shard, TCP and timing-wheel libraries under
`packages/vesper-warp-{shard,tcp,wheel}/src` are each written as several files
that are joined as one text (`vesper fmt` formats a bounded number of tokens
per file), so the files are no package a replay can depend on. A replay of such
a library holds:

- `join.txt`, the files to join in order, one repository path a line;
- `glue/main.ves`, the replay glue, which calls the library's functions and
  types by name, as if they were in its own file;
- `mutants.json`, as for any library replay.

`aspect acceptance test-goldens` writes the files of `join.txt` and then
`glue/main.ves` to `src/main.ves` (a file Git ignores) before each run of the
package, and again after it restores a mutated file. A change to a listed
file selects the replay on a pull request.

The Warp replays, `tests/executable/warp-*`, are written by hand instead of
recorded. Each is built into an executable whose exit status is the number of
the first check that fails, carries a `data/<name>.live` marker, and lists in
`mutants.json` edits that must make the program exit non-zero. A file that
several of them share is named in each `join.txt`
(`tests/executable/warp-common/splitmix.ves`,
`tests/executable/warp-tcp-common/peer.ves`).

`aspect acceptance test-warp-alloc` checks that the three warmed libraries
allocate nothing. It joins each `tests/native/warp-alloc/<name>` the same way,
builds it as a library with `--alloc-stats`, and links it into the driver
package beside them, which compares the allocations of a run that only warms up
with those of a run with many more rounds.

## Re-recording the Ignis replay

`crates/vesper-ignis/replay` depends on `@vesper/ignis` like any other replay. Its recording and
glue come from the Rust crate and its tests at the `rust-compiler-final` tag, where the library is
several files joined as one text. The recorder reads the library's types for the replay of a
session, so a library whose handles hold copy structs or sequences of `bool` needs
`tools/goldens/rust-ignis-recorder.patch` as well as `rust-recorder.patch`. It adds `&[repr::T]`
arguments, handles whose accessors return `crate::port::ffi` types, and glue for such fields. At
that tag, the Ignis recording is
`cargo test -p vesper-ignis --features vesper-port-abi/record --tests` with
`VESPER_PORT_RECORD=ignis`, merged without trimming (`vesper-glue merge out.calls raw.calls`; a
trimmed recording leaves five of the eight mutants alive), and the glue comes from `vesper-glue` run
on a copy of the crate whose library is the joined files as one `vesper/src/lib.ves` with every type
and field `pub`.

## Mutants

A replay that no change can fail proves nothing. `mutants.json` beside a
replay lists edits to the Vesper source: the `file`, a `from` text that occurs
once, the replacement `to`, and the tests that must then fail (`fails`). An edit to a file that one
architecture builds, such as `stat-linux-x86_64.vsys`, names it in `arch` (`x86_64` or `aarch64`),
and other hosts skip it.
`aspect acceptance test-goldens` applies each edit, runs the named tests, and
restores the file. A mutant counts as caught only when the failure is a
mismatch, not exhausted fuel. The task kills a build, replay or mutant run that
does not finish in half an hour and reports it as an error, so a test program
ends with a failing status when it cannot go on, and never retries without
a bound.

## Float replays

`tests/replay/core-float` replays the sine and cosine tests of `vesper-core`.
The float prelude (`vesper.float.ieee754/1`) is Vesper text that the checker
splices into every program that calls `sin_f64`, `cos_f64`, `sin_f32` or
`cos_f32`: the functions, the fdlibm kernels and the Payne-Hanek reduction by
pi/2. The package defines that text itself, as the last bytes of
`src/main.ves`, and runs it:

- `data/trig.calls` holds rows of an argument, its reference sine and its
  reference cosine (patterns of bits), each with the result `n0`, no mismatches: small and medium angles, the
  Cody-Waite to Payne-Hanek threshold, large and extreme values, worst cases
  near multiples of pi/2 (references from a 1984-bit reduction), every power
  of two from 2^20 to 2^1023, and `f32` values. Every row is checked for the
  argument and for its negation, within one ulp.
- `prelude_is_the_checker_source` holds the text at the end of `src/main.ves`
  byte for byte to what `@vesper/check-collect` `float_source_masks` returns,
  so the text that runs is the text that ships. `src/main.ves` is excluded
  from `vesper fmt` for the same reason.
- `test_rem_pio2_constants` looks for the 21 words of 2/pi and the three parts
  of pi/2 in the reduction, as the 1344-bit and 1984-bit computations give
  them. `test_rem_pio2_uses_only_total_shifts` requires every shift of the
  reduction to be total (`<<%`, `>>%`) or by a literal below 64, so it cannot
  fail with an arithmetic overflow.
- `test_special_values` covers the signed zeros, NaN and the infinities.

- `test_transcendental_closures` holds the sources the checker writes for each
  transcendental (`float_source_masks`) to begin with the function itself,
  declare it once, and for sine and cosine carry the two kernels and the
  reduction once each.

The rows are the answers of the Rust standard library's `sin` and `cos`,
recorded once from the Rust crate.

The reference semantics of the other float intrinsics are Vesper programs, run
by `vesper test --engines all`: `tests/vesper/float_reference` holds the nine
math operations on signed zeros, NaN payloads, infinities and subnormals, the
single rounding of `fma`, narrowing and widening, the checked and saturating
float to integer conversions at their bounds, and integers converted with ties
to even; `tests/vesper/integer_reference` holds checked narrowing, wrapping
and widening conversions and the byte order functions.

## Diagnostic replays

`tests/replay/core-diagnostics` replays the JSON that `serde_json` wrote for the
`Diagnostic` of `vesper-core`. A call is `diagnostics_json` of `@vesper/driver`
on a record stream (the layout its source describes: count, then per
diagnostic the code, the message, the span, the related labels and the help),
and its result is the compact JSON bytes:

```
diagnostics_json s0000000000000000 -> ok s5b5d
```

The rows cover the legacy shape (no `related` or `help` key), related labels
and help each on their own, an empty help, every control character, the
escapes of quote and backslash, two-, three- and four-byte UTF-8, the largest
span, and several diagnostics in one array. The decoding of JSON into a
`Diagnostic` has no Vesper counterpart: the driver only writes diagnostics.

## Syntax replays

The parser tests are replays of parse digests recorded from the Rust parser,
not assertions on a Rust syntax tree. `tests/replay/syntax-1` and
`tests/replay/syntax-2` hold the sources the tests fed to the parser entries,
with the limits they passed, and for each the digest of the rows that the Rust
parser's table twin gave: `parse_core_cst`, `parse_surface_cst`,
`parse_template_cst`, `parse_recovery` and `macro_source::parse`. A call is the
`@vesper/front` entry, the source and the packed limit words it takes:

```
parse_tables s20efbbbf666e206d61696e2829207b7d -> ok n813a07f40d967f2b
parse_surface_tables s2020666e206628297b28320a297d n100800000 n8000040000 -> ok n8c648f1f09207536
```

- The result is `n<hex>`: the fold `acc * 1099511628211 + word` from the seed 7
  over the words that the entry returns (the layouts are in
  `packages/vesper-front/src/lib.ves`). A replay makes the call again and
  compares the digest, so every token kind, node range, diagnostic and
  recovery row of a source counts.
- A source is an `s` token, or an `r` token for a source that repeats one
  unit: `r<prefix hex>.<unit hex>.<count hex>.<suffix hex>`. The glue builds
  the text from whole pieces, because `String::from_utf8` of a megabyte costs
  many times its size in memory.
- A test must fit the fuel of one run (`--fuel 400000000`). `replay_shard`
  replays every n-th call of a function, so `parse_tables` is 16 tests and the
  limited core parse 4.
- The lexer is replayed through the parse of the sources that the lexer tests
  lexed (the token rows of a table are the lexer's tokens). A call named
  `parse_tables_with_depth` also passes the parse depth that a test chose;
  a depth outside `1..=128` is the Configuration limit that Rust returns.
- `tests/replay/syntax-3` replays the incremental parse and the sugar
  expansion. `incremental_update <old> <new>` and `incremental_open <source>`
  are answered by `recovery_mirror` of `@vesper/lsp-session`; the digest is the
  fold of the bytes it writes (the tag of an opened, unchanged, body reparse or
  full reparse, or an unavailable document and its reason). Only documents with
  the default limits are recorded. `sugar_expand <input> n<include_tests>` is
  answered by `sugar_expand_scoped_words` of `@vesper/sugar`, whose input text
  holds the source, the imports, their scopes and the names visible; the digest
  folds the words of the expansion (the source, its fresh prefix, each region's
  spans, holes, places and passes, call, rule and import, and the source
  mappings) or of the diagnostic (code, message, span and labels). The
  effects of a region's `emits` row are not folded, because the Rust code keeps
  them parsed. Three rows hold the digest of `@vesper/sugar`'s own answer,
  which differs from the Rust code's: the two expansions of a `defer` scope
  capture (`$..r:scope`), whose exit-aware scope it lowers differently, and
  the refused use of an imported rule, which it does not label in the calling
  module.
- Not recorded: the sources of the repository's own `.ves` files (they change
  with the repository), a surface parse with a depth other than the hard one,
  editor or macro limits that the packed words cannot hold, and incremental
  documents with limits other than the default.
- `tests/replay/syntax-4` replays the `Module` that `parse` returns. Each
  `ast_dump <source>` row holds the digest of the canonical dump of the Rust
  module (one line per node, in preorder; the format of
  `packages/vesper-ast/src/dump.ves`), and the replay folds the words of
  `ast_dump` of `@vesper/ast` for the same source (the dump's byte length, the
  count of tokens the lowering consumed out of step with the front end, which
  must be 0, then the dump packed eight bytes to a word). Only parses with the
  default limits are recorded. An `ast_package_dump <source> n<mode>` row does
  the same for the package parses: mode 0 is `parse_for_package` and mode 1 is
  `parse_expanded_package`, which keep constant array lengths and value enums
  as the package resolver binds them, where `parse` leaves array lengths
  symbolic and `ast_dump` expands them. A `declined_ast_dump` row is a source
  whose Rust module the standalone Vesper AST does not give; the replay
  requires its digest to differ, and fails when it starts to match: rename the
  row. The sources are the ten with constants, value enums or array lengths
  (their package rows match), four with generators (the lowered constructors
  are named and numbered differently) and one with repeated region parameters
  (the Vesper AST holds the specialised function); issue 8769.
- Not replayed: what a test asserted about the sharing of green nodes between
  two syntax trees.
- The unit tests of the pieces around the parser are `test` blocks of the
  Vesper packages: the test attributes in `packages/vesper-test-runner/src/attrs.ves`,
  the usage-mode migration in `packages/vesper-front/src/usage_modes.ves`, and the
  sugar matcher, template renderer and scope abort channels in
  `packages/vesper-sugar/src/lib.ves`.

## Command-line replays

Most packages under `tests/cli/` hold `data/cli.calls` and a `main` that calls
`replay_all($VESPER, $VESPER_REPO, include_str("data/cli.calls"), least)` from
`@vesper-test/cli` (`packages/vesper-test-cli`). A row holds one invocation
(the compiler, a C compiler or archiver, or a program the build produced) with
the files the run wrote. Behaviour that a row cannot hold, such as an answer
that depends on the host, is checked by a driver that runs the compiler and
asserts on what it says. The packages `tests/cli/tools-1` to `tools-12` replay the Vesper tool executables
(`vesper-attest`, `vesper-audit`, `vesper-cas`, `vesper-fuzz`, `vesper-grammar`,
`vesper-highlight`, `vesper-json`, `vesper-migrate`, `vesper-publish`, `vesper-refute`,
`vesper-replay`, `vesper-resolve`, `vesper-sbom`, `vesper-semver`, `vesper-shot`,
`vesper-simd`, `vesper-tee`, `vesper-top`, `vesper-traceparent`): a session builds the
tool with `$VESPER build $R/packages/vesper-tool-<name>`, and each case is one `exec` row in a
directory of its own, holding the case's files, whose status, output and written files are the
answers of the Rust tool. A tool whose rows do not fit one package starts a session in each.
The rows of `top` mask the digits of the host banner.

The verified-codegen replay
checks the RV64 ELF header on every host. On Linux it also runs the binary
when `qemu-riscv64` or `qemu-riscv64-static` is available on `PATH`.
On x86-64 and AArch64 Linux it builds and runs the multi-module token runner and the
tagged-stream fixture with the default optimizations and with `--no-opt`.
The token runner checks both boolean payloads after a lookahead call
reuses the outgoing area and a second call consumes the next token.

Some tests assert a property of the output directly through
`@vesper-test/blackbox`. For example, `tests/cli/lean-borrows` emits Lean
for `data/inc.golden` and checks that the receiver read precedes the
update in the extracted definition. A Rust test file can be removed when
the Vesper suite covers all of its invocations, outputs and assertions.

`tests/cli/compiler-output` checks array diagnostics, formatting, a package
whose array length names an enum member, and bounds checks in emitted CLIF.
On POSIX systems it also replaces a lockfile and an interface with 255-byte
names, parses both outputs as JSON and checks for leftover temporary files.

`tests/cli/check-fixtures` reads the capability-effect and tensor fixtures
from the repository. It checks the accepted filenames, diagnostic codes
and spans, and the tensor messages and source fragments. The evaluator and
JIT must both print each accepted capability program's recorded result.
The replay checks the source of `lean/CapabilityEffects.lean` and runs Lean
when `VESPER_LEAN` names the absolute path to the executable.

`tests/cli/checker-language` checks the shipped compiler's full diagnostics
and execution results for type aliases, index typestate, patterns, enums,
loops and tuples. The 86 typestate calls check which control-flow joins
preserve an index and which transitions the checker rejects or declines.
The 42 alias calls and 53 language calls include multi-package fixtures.
The value enum import uses a relative path to a sibling package so the
replay can restore both packages in one scratch directory.

`tests/cli/silicon-linear` checks what the compiler says to packages that use
`@vesper/silicon-host`. One program that consumes every guard, frame and
transfer must be accepted. A dropped or reused one, and an operation that a
register or SPI handle does not have, must be rejected.

`tests/cli/regions` checks allocation and rewind, region arguments,
payload ownership and sequence growth. It also checks capability names
in documentation and interfaces, lint spans and file contents after
`--fix`, and the source locations of unsupported storage operations.
Failed extraction and verified builds must leave no partial output.
Set `VESPER_REPO` and either `VESPER` for the native compiler or both
`WASMTIME_BIN` and `VESPER_REGIONS_CWASM` for a locally precompiled Wasm
compiler. Use absolute paths for these variables.

`tests/cli/region-backends` checks region escape and rewind diagnostics
and runs two programs that exhaust their regions. On Unix, both native
executables must exit with status 70 and report the region fault. The
suite also compares displaced sequence growth with the evaluator, runs
a package entry and checks that rejecting an entry with parameters
leaves no executable.

`tests/cli/stage2-exe-1` builds each fixture package of `tests/fixtures/stage2_executable` for
the Linux host ("Replaying on AArch64 Linux") with `vesper build` and runs the executable; its rows hold the exit status and output
that the Rust compiler's executables gave (a Unit `main` leaves its status undefined, so `unit` has
no run row). It also links the object of `box_fail_exit` with its allocation counter and runs it.
`tests/cli/stage2-exe-2` holds the other command-line cases of that test: the `build` argument errors,
`run` options and refusals, `emit` of objects for several `main` shapes, split optimizer flags
and bare-metal triples, `check --json` on a package with thousands of names, `migrate --usage-modes`,
single-file builds, and `build --lib` with its interface and binding.
`tests/cli/stage2-exe-3` replays the native corpus on Linux: each source is emitted as an object, linked with `tests/fixtures/stage2_executable/entry.c` (which prints the result words of `main`) and run; a source whose Rust object needs the handler runtime is built with `vesper build` and run instead. The recorded object keeps its ELF header and the names `main` and `fmod`; the other symbol names belong to the backend that emitted them. The sources under `tests/fixtures/regions` and `verified_codegen` that need region operations are not recorded.
`tests/cli/stage2-exe-4` replays the script launcher (`vesper [--aot|--jit] SCRIPT.ves`, `run`, loom fences, dependency and lock forms), `vesper jit` of source files and `vesper resolve --embed` (each run twice, with the rewritten script recorded). The sandbox tier and the standard-import scripts need a host and an environment that a row cannot hold and are not recorded.
`tests/cli/stage2-exe-5` replays `vesper ebpf check --load` (the rejected and malformed inputs; an accepted program prints a line about the running kernel, which depends on the host), `vesper verify --extract` where Lean is missing or the source is refused, and `vesper sim-host` over its request streams (read from standard input).
`tests/cli/stage2-exe-6` replays the `option_required_surface` fixture through every optimizer flag (emit an object, link it with the C compiler, run it) and as one `--no-opt` build; object outputs record only the `main` and `fmod` symbol names because the backend names the other symbols itself.
`tests/cli/stage2-exe-7` replays `vesper check --json` and `vesper run` of the continuation fission example and its 28 variants (rejected loans, reapers and projections, forwarded and stateful handlers). No Rust compiler answers these sources, so the rows come from the Stage 2 compiler of bootstrap release 1; an image build of the three valid ones is not recorded.
`tests/cli/cross-vsys` is not a recording either: it builds each `.vsys` fixture of `tests/fixtures/stage2_executable` for `x86_64`, `aarch64` and `riscv64` Linux and for `aarch64` macOS, which the host's `cc` cannot link, with the test program itself as the `--linker`. `data/links.golden` holds, per build, the arguments of every compile and of the link (directories dropped) and the first 20 bytes of the linked object, which name its format and machine.
`tests/cli/windows-unwind` is not a recording: it emits each `tests/fixtures/stage2_executable` fixture as an `x86_64-pc-windows-msvc` object with the compiler under test and checks the Win64 exception metadata of the object (every `.pdata` row and `.xdata` unwind record must describe the prologue bytes it covers, every global function must be covered, every indirect call must go through a local cell), then requires hand-damaged copies of one object to be refused. `goldens.axl` runs it with the other command-line packages because `data/fixtures.golden` lists the fixtures.
`tests/cli/tempest` builds the Tempest coordinator and replica packages and runs the live swarm for
3, 5 and 7 nodes with seeds 0 to 63 and `u64::MAX`; a row holds the report on standard output and
the hash of the history file.
`tests/cli/std-driver` is not a recording: it runs the sample I/O driver (`src/driver.ves`) over `@vesper-std/fs`, `process` and `env` on the sources under `data/tree`, with the test program itself as the compiler the driver spawns, and compares the report with `data/report.golden`. The Platforms macOS and Windows jobs run it too.

`tests/cli/fuzz-serve` covers the compiler session of vesper-fuzz and vesper-refute (`vesper tool-facts fuzz-serve`): it feeds each `data/*.jsonl` campaign to `$VESPER` on standard input and compares the replies byte for byte with the `.golden` file of the same name. A change that moves a reply, such as a new coverage edge numbering, is re-recorded by running the same command with the changed compiler.
`tests/cli/fuzz-lost` covers a compiler session that stops answering: it builds vesper-fuzz, vesper-refute and a stand-in service (`stub`) with `$VESPER`, and checks that a service lost before any counterexample is a tool error (exit 2) and that one lost while shrinking keeps the counterexample already found. It is not a recording.
The packages `tests/cli/extra-1`, `extra-2`, `extra-3`, `extra-4` and
`exec-1` hold the rows that the other packages lack. A test whose rows change
from run to run (a measured `vesper bench`), depend on the host (a PMU, a C
compiler, a missing tool) or need what a row cannot hold (a sparse file, a
symlink, a full stdout, the content of a built executable) stays Rust. A row is:

```
vesper <argv> <files> <stdin> <cwd> -> ok n<status> s<stdout> s<stderr>
```

The files are the test's scratch directory as it was before the run. Its path
is written `$S` and the repository `$R`, in the arguments and in the output.
The replay makes a fresh scratch directory, writes the files, runs `$VESPER`
there with the same arguments and working directory, and requires the same
status, stdout and stderr. A row that differs is named on standard error
(`cli row 7 differs`). The replay sets `VESPER_NO_TEST_CACHE=1`, so a
`vesper test` row neither reads nor writes the verdict cache under the home
directory, which every replay shares. The `tests/cli/anvil-cache` executable
uses `@vesper-test/blackbox` directly. Each case gives the compiler a fresh
home directory and shares it across that case's steps. The replay checks
the reported engine and verdict after edits to selected models, reachable
functions and type declarations.

### Programs and output files

A row may run something other than the compiler, and may record the files
that a run wrote.

```
exec <argv> <files> <stdin> <cwd> c<id>.<step> -> ok n<status> s<stdout> s<stderr> o<outputs>
```

- `exec` runs `argv[0]`: a `$S/...` path (a program the build produced) or a
  bare tool name such as `cc` or `ar`, found on `PATH`. Leading
  `NAME=value` words set environment variables for the program. A tool row
  compares the exit status only, because toolchains word their messages
  differently.
- `c<id>.<step>` chains the rows of one test. The rows share one scratch
  directory and replay in step order, and each row's `files` holds only what
  changed since the previous row ended.
- `cwd` is `$R` for the repository, `$S` for the scratch directory and
  `$S/<dir>` for a directory below it.
- `o<outputs>` lists the files the run created or changed: for each, its
  path, a kind letter, a decimal length and the content, ended by NUL bytes.
  Kind `t` is text (or any bytes) and must equal the recording. Kind `h` is
  a file kept as the FNV-1a hash of its bytes, sixteen hexadecimal digits, for
  one too large to keep whole: it must hash the same. Kind `d` is text whose
  digit runs are masked (`#`) in the recording and in the run, for a file with
  timings in it. Kind `b` is a binary (an
  object, an executable, an archive) and must begin with the recorded magic
  (for an ELF file through `e_machine`, for a Mach-O file through its CPU
  type, so a wrong target fails) and hold each recorded name: the symbols and strings of the file, not
  the compiler's version notes. Kind `x` is a file that must exist and whose
  content is not kept (a built program). Interfaces, lock files and manifests
  are text. A row with an `o` token, empty or not, also requires that no other
  file in the scratch directory was created or changed, so a lock file that
  must stay as it was, or must not appear, is checked.

An `exec` row runs with `VESPER_COMPILER` set to the compiler under test, as
`vesper <tool>` sets it, and with `HOME` set to `$S/.home/<leaf>`, where `<leaf>` is the
last component of the row's directory (`root` for `$S`). A cache or store the
program keeps in its home is then part of the run and is listed in the row's
outputs. `$L` in an argument is the directory named by `VESPER_CRYPTO_SYS_DIR`
(`libvesper_crypto_sys.a`), which the tools that check signatures link.

A result token `m<key>` marks a row whose output holds a measurement or a name
that differs every run (a time, a process id). After each occurrence of the key
the run of lowercase hexadecimal digits and hyphens is compared as one `#`; the
recorded output already holds the `#`. An empty key masks every run of digits.

A recording that `vesper sim record` writes holds the SHA-256 digest of the
executable that wrote it (`"executable_sha256": "<64 hex digits>"`), which is
different for every build. A row keeps it as `$X`. Before a row runs, each `$X`
in a file it writes becomes the digest the recordings already in the directory
hold (the first row of a session records one); after it runs, that digest in the
output, in a written file or in a recorded file reads as `$X` again.
The packages `tests/cli/sim-record*` and `tests/cli/sim-replay*` replay the record and
replay suites of `vesper sim` this way, one package for each scenario family so that they run
in parallel.

A file whose recorded content is `NUL pad NUL head NUL fill NUL count NUL tail`
is written as the head, the fill byte `count` times and the tail: the input of
a limit test, too large to keep whole.

A run that did not exit by itself (a signal, a timeout) never matches a
recorded status. A session whose steps are not consecutive from 1 fails the
replay.

A program that a build produced is recorded as a stub that runs the real
program, so a test that builds an executable and runs it yields a session:
the build row, then one `exec` row for the executable.

### Live checks

A command-line test whose answer cannot be recorded (a run measures time or reads hardware
counters, a session drives the server frame by frame, or a command is run twice against the
state it left) is a package that runs `$VESPER` itself and checks the answer. It uses
`@vesper-test/live` (`packages/vesper-test-live`): `run_words` runs the compiler in a scratch
directory with arguments and environment words, `printed` reads the JSON it printed, and
`at`, `is_str`, `is_u64`, `has`, `length` and `same_value` check fields by path (keys and array
positions separated by `.`). A measured value is checked for being present and positive, not for
its value; a test that depends on the host takes either branch the host allows. The package has
a marker file `data/<name>.live` so `aspect acceptance test-goldens` runs it like a replay.
`build_tool` builds a tool of the repository (`bench`, `fuzz`) into the scratch directory, which
the runs put first on `PATH`, so `vesper <tool>` works without a tool beside the compiler under
test. A run has `vesper test`'s verdict cache off; `run_cached_words` turns it on, with the scratch
directory as `HOME`. `tests/cli/bench-live` checks `vesper bench` and its code lens this way,
`tests/cli/sim-fibers-live` checks `vesper test --sim` and the `vesper fuzz --mpk` shadow, which
needs protection-key hardware and otherwise must say so, and `tests/cli/anvil-live` checks that
`vesper test` serves property and `expect_error` verdicts from the cache only while the source
they depend on is unchanged, and that a failing property seals a `.vchrono` replay capsule that
`vesper replay` opens.

### Fixture directories

Some tests run every file of a fixture directory. `tests/cli/fixtures` holds
their rows and lists the directories. `fixtures_have_rows` fails with
`fixture has no row` when a `.ves` file in a listed directory is named by no
row, so a new fixture must come with a recorded row.

These packages are built into executables rather than run by `vesper test`,
because a unit test has no environment, file or process host. The task builds
and runs every package under `tests/cli/` with `VESPER` and `VESPER_REPO`
set.

### Replaying on AArch64 Linux

The rows describe x86-64 Linux: programs are built for `x86_64-unknown-linux-gnu`, and outputs name
that target. On an AArch64 Linux host, `@vesper-test/cli` runs the same rows for the host:

- A row that builds a program, or belongs to a session with an `exec` row, has the argument
  `x86_64-unknown-linux-gnu` replaced by `aarch64-unknown-linux-gnu`. The program is then linked and
  run natively, and must give the recorded status and output.
- In those rows, and in rows that pass no `--target`, the AArch64 target triple, the `target:` line
  of the banner and the machine field of an ELF header are read as the recorded x86-64 ones.
- Any other row that passes `--target` is compared as recorded.

Some answers depend on the CPU: the instruction set flags in `vesper simd --json`, the frame sizes in
`vesper doc --wcsd-stack`, and the sign of the NaN that `inf - inf` gives. Such a row ends with a
result token `h<arch>-<os>` (`hx86_64-linux` or `haarch64-linux`) and runs only on that host. Record
one row for each of the two; in a session, the second is the next step.

A row cannot hold an object file or an archive that a later build links, because it would fit one
machine. Compile it from its C source in earlier `exec` rows of the session.

Bazel ships no compiler for AArch64 Linux. Set `VESPER_GOLDEN_BINARY` to a compiler built there; the
task builds the `vesper-<tool>` programs that are not beside it.

### Expected declines

Some recorded answers are ones the shipped `vesper` does not give. Two forms
mark them:

- A row that ends with a fourth result token `d<issue>` must differ. When the
  compiler starts to answer it, the replay fails with `cli row N matches now`;
  remove the token.
- A package may hold `data/declines.calls`. `replay_declined` requires every
  row there to differ, and names a row that starts to match
  (`cli declined row 7 now matches the recording: move it to cli.calls`).

A row that cannot run at all (no scratch directory, fixture files not written,
compiler not started) is not a decline: it fails the replay.

A fixture whose files embed an absolute path cannot replay on another host,
because the replay restores file contents verbatim and expands `$R` and `$S`
only in arguments. Check a new recording for the hex of `/home/`
(`2f686f6d652f`) and `/tmp/` (`2f746d702f`).

## Nexus kernel replays

`tests/executable/nexus-kernels` checks four kernels of `@vesper/nexus`: the WIT resource table, the fuel
charge, the ring geometry and the runnable queue. It is an executable, because the table runs hundreds of
thousands of operations; `main` returns a bit for each part that fails.

- `data/kernels.calls` is a `calls v1` golden of `fuel_charge` and `ring_geometry_pages`: ordinary cases,
  then rows at the top of the word, around a page and around the 32-bit address space. Each row carries the
  answer of the reference implementation at the tag `rust-compiler-final`. A result is
  `w<ok>,<remaining>,<consumed>,<exhausted>` or `w<ok>,<pages>`.
- `data/table.seq` holds sessions of table operations. `init CAPACITY MAX_GENERATION ISSUER` opens a table;
  each row is `OPERATION => ANSWER | LIVE RETIRED`, in the vocabulary of `lean/NexusHandles/Fixture.lean`
  (`insert`, `lookup`, `borrow`, `unborrow`, `drop`, `transfer`, `reclaim`; answers `ok`, `ok V`,
  `ok IDX GEN`, `ok N`, `err NAME`). The answers and counts are those of the resource table at
  `rust-compiler-final`. Eight sessions of 600 operations are random sequences under a low generation
  ceiling; three more cover transitions, reclaim order and the generation ceiling. A row outside the
  vocabulary answers `unknown`.
- `aspect ci check-nexus-lean-models` audits `lean/NexusHandles.lean` (model identity, theorems, axioms,
  no proof escape hatch), compiles it, and replays every row of `data/table.seq` through the Lean fixture,
  so the Lean model, the recorded answers and the Vesper table agree on every operation.
- `src/main.ves` also defines reference models and compares the kernels with them: 64 seeds of 2,000
  table operations against a model of live handles, lends and owners, and every sequence of six queue
  actions at four capacities against a first-in first-out queue. It checks table limits, issuer checks
  and a fuel overrun against literal answers.

## Recording more rows

The recorders are patches to the tag, not part of main:

- `tools/goldens/rust-recorder.patch` adds a `record` feature to
  `vesper-port-abi`, makes `vesper-port-harness` instrument a library's
  generated binding so every `pub fn` reports its arguments and result, and
  adds `vesper-glue`, which trims, merges and generates replay glue.
- `tools/goldens/rust-recorder-fail-rows.patch` applies on top of it for a
  library whose functions raise several `Fail` rows. The recorder keeps the
  user row of a generated error enum and drops the builtin `RuntimeError` and
  `ArithOverflow` rows, and `vesper-glue` lets a builtin row escape to a
  handler that fails the replay, so a recorded call that starts to raise one
  is a mismatch.
- `tools/goldens/rust-cli-recorder.patch` adds `vesper-cli-shim`, which stands
  in for the compiler, for `cc` and `ar`, and for the programs a build
  produces, and appends one row per run, and `vesper-cli-record`, which runs
  every test with the shim, groups the rows of a test into a session and keeps
  the rows of tests that pass. Give both tools absolute paths: at the tag the
  tests run in `crates/vesper-cli-tests`.
- `tools/goldens/rust-nexus-recorder.patch` applies on top of
  `rust-recorder.patch`, applied without `vesper-port-harness/src/lib.rs`,
  to a checkout of commit `639c2b3a`, which holds the `vesper-nexus` crate. It
  records that crate, whose calls take slices of `repr::` mirrors and run on
  host and job handles.

To record a library at the tag:

```sh
git worktree add ../tag rust-compiler-final && cd ../tag
git apply /path/to/tools/goldens/rust-recorder.patch
git lfs pull --include bootstrap/stage2-seed/stage2.wasm
cargo build --release -p vesper --bin vesper
export VESPER_PORT_COMPILER=$PWD/target/release/vesper VESPER_PORT_RECORD=span
export VESPER_RECORD_OUT=/path/to/span.calls
export VESPER_RECORD_PROVENANCE="rust-compiler-final $(git rev-parse --short HEAD) $(date +%F)"
cargo test -p vesper-span --features vesper-port-abi/record --test span --test port_memory
git checkout crates/*/port/binding.rs
```

`VESPER_PORT_RECORD=<library>` makes the harness write the instrumented
binding of that library instead of checking it, so run it in a scratch
worktree. A function the recorder cannot record is named in a build warning.
Recording is repeatable.

Then trim the recording and generate the glue:

```sh
cargo build -p vesper-port-harness --bin vesper-glue
target/debug/vesper-glue trim raw.calls <name>.calls 12
target/debug/vesper-glue crates/<name> <name>.calls /path/to/vesper/crates/<name>/replay
```

`trim` keeps at most the given number of rows per function, spread over the
recording, plus the rows with the smallest arguments, which are the edge
cases a mutant flips. It also keeps the cheapest sessions that between them
call every function and fail in every way a call fails. `vesper-glue merge
<out> <in>...` joins recordings, keeping each session and blob once.
`vesper-glue drop <in> <out> <N>` removes a command-line row.

When the Rust tests never reach an edge, add a test at the tag that calls the
exports at that edge and merge its trimmed rows. The recorder patch carries
such tests, for example `vesper-ebpf`'s `tests/record_depth.rs` and a
`vesper-serde` test that reads the float boundaries in
`tools/goldens/serde-float-boundaries.txt`. `tools/goldens/kinetic-record-depth.patch`
adds `vesper-kinetic`'s `tests/record_depth.rs`, which calls the exports the
Rust engine never reaches (it makes the crate's `port` module public).
`tools/goldens/kinetic-engine-record.patch` records the engine scenes: each differential
test of `vesper-kinetic` that builds a Vesper engine next to its Rust twin writes a tape of the
construction words, the operations and the bytes the Rust engine produced, and the finite-difference
tests write their calls into the tapes of the flat exports. A scene replay builds the engine
from the words, applies the operations and compares every header, hash and call status.

A result or handle with private fields records nothing the replay can read.
Make the fields `pub` in the library when the replay must check them.

## Pull requests

With `BASE_SHA` set, as in pull request CI, the task runs a library replay
only when a file it depends on changed since the merge base: its own package,
the packages its `Loom.toml` reaches, or `.aspect/goldens.axl`. The
command-line replays always run. Without `BASE_SHA` every replay runs. Keep
the rows per function low: each replayed row is CI time.
