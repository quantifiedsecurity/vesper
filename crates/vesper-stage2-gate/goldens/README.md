# Recorded answers

What a command printed, recorded from a reference compiler and compared with
`vesper` by the gate tests, so the gate needs no second compiler to run.

One directory per suite (`cli_test_engine/`, `cli_front/`), one
`<family>.answers` file per command family, one tab-separated row per case:
`case`, exit status, stdout, stderr. A stream is `=<escaped text>` when it is
UTF-8 of at most 1,024 bytes (diagnostics and usage text, readable in a
diff), else `blake3:<hex>:<length>`. Rows are sorted by case, so changes to
different cases merge cleanly. `#` lines are provenance: `#recorded-by rust
<commit> <date>` names the compiler the answers came from. The code is
tests/support/goldens.rs; tests/goldens.rs tests it.

## Change an answer on purpose

Run the suite's test with `VESPER_GOLDEN_BLESS=1` (cargo, locally; Bazel runs
in a copy). It rewrites the rows whose answers changed, adds the rows of new
cases, drops the rows of removed cases, and prints the counts. Commit the file:
the diff is the review. Without bless a case with no row fails, and so does a
row whose case is gone.

## Re-record from the reference compiler

The answers come from the Rust compiler at the tag `rust-compiler-final`.
Build `vesper` there, then run the suite's `record_*_goldens` test with
`VESPER_GOLDEN_RECORD=<path to that vesper>` and
`VESPER_GOLDEN_PROVENANCE="rust <commit> <date>"`. The record test runs every
case twice in different scratch directories and fails if an answer is not
repeatable.

## `wasm_seed/`: what the wasm builds of the compiler's packages answer

`tests/wasm_seed_package_io.rs` compares two things with recorded answers:

- `front-parse-tables.digests`: for each file of the front end's corpus
  (`examples`, `packages/vesper-front/src`), the digest of the parse tables
  `@vesper/front` writes. A row is `<path>\t<blake3:hex:len of the source>\t
  <blake3:hex:len of the tables>`. The corpus changes with every edit of an
  example, so a row binds only a file whose source still has the recorded
  digest; the test fails if fewer than `MIN_FRONT_TABLES_BOUND` files still
  match. `VESPER_GOLDEN_BLESS=1` records every file's tables from the build
  under test.
- `backend-target-42.request` and `.response`: the encoded request for
  `fn main() -> u64 { 42 }` and the words (little-endian) the native build of
  `@vesper/wasm-backend` answered. The wasm build of the backend, run in the
  seed's C runner, must answer the same bytes; the module in the answer must
  run and return 42.
