# Recorded answers

What a command printed, recorded once from the Rust compiler and compared
with the Rust-free `vesper` by the gate tests, so a gate no longer builds or
runs Rust (#6801; plan: project file stage2-deletion/
test-differentials-plan-2026-12-09.md).

One directory per suite (`cli_test_engine/`, later `cli_front/`), one
`<family>.answers` file per command family, one tab-separated row per case:
`case`, exit status, stdout, stderr. A stream is `=<escaped text>` when it is
UTF-8 of at most 1,024 bytes (diagnostics and usage text, readable in a
diff), else `blake3:<hex>:<length>`. Rows are sorted by case, so changes to
different cases merge cleanly. `#` lines are provenance: `#recorded-by rust
<commit> <date>` names the compiler the answers first came from. The code is
tests/support/goldens.rs; tests/goldens.rs tests it.

## Change an answer on purpose

Run the suite's test with `VESPER_GOLDEN_BLESS=1` (cargo, locally; Bazel runs
in a copy). It rewrites the rows whose answers changed, adds the rows of new
cases, drops the rows of removed cases, and prints the counts. Commit the file:
the diff is the review. Without bless a case with no row fails, and so does a
row whose case is gone.

## Re-record from the Rust compiler

Only while the Rust compiler exists, and from the tag `rust-compiler-final`
(the last commit that holds it). Build `vesper` there, then run the suite's
`record_*_goldens` test with `VESPER_GOLDEN_RECORD=<path to that vesper>` and
`VESPER_GOLDEN_PROVENANCE="rust <commit> <date>"`. The record test runs every
case twice in different scratch directories and fails if an answer is not
repeatable. The record path and the reference helpers are deleted with the
Rust compiler.
