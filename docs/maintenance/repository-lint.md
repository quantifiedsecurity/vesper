# Repository lint

Run `aspect acceptance test-lint` from the repository root to analyze the
tracked Vesper sources with the Stage 2 CLI. The task reads working-tree
contents for paths listed by Git. Add new sources to Git before checking
coverage. Intentional fixtures are listed in `scripts/lint-exclude.txt`.
An exclusion that matches nothing fails the check.

To save the per-file results, run
`VESPER_LINT_REPORT=/tmp/vesper-lint.json aspect acceptance test-lint`.
The task writes the report even when findings make it exit with status 1.

## Reading the results

- **Checked** counts files that reached typed analysis. Check the body
  skip count as well. A checked file can still contain unresolved calls.
- **Fully analyzed** requires a checked report with no skipped bodies or
  file errors. **Clean** also requires zero diagnostics. The gate fails on
  any diagnostic, partial report, skipped body or analysis error.
- **Isolated** counts files that required a separate compiler invocation.
  They have the same coverage requirements as package members. A successful
  isolated run cannot clear a package failure.

In the JSON report, `files` maps source paths to reports, `errors` records
analysis failures by path or compilation unit, and `isolated` lists the
individual inputs. Diagnostic offsets are byte positions in the original
file. For an assembled program, reproduce findings in its package or build
context so that imports and sibling declarations are available.

## Resource use and troubleshooting

The task runs one package at a time by default. On a host with enough
memory, set `VESPER_LINT_JOBS` to a positive integer to run independent
packages concurrently. The two largest CLI graphs always run serially.
Loose files use a separate pool. If a process exits with 137, the task
drains that batch and retries the affected input on its own up to twice.
If the last attempt fails, the gate reports an error.

For a local Stage 2 build, run
`aspect acceptance check-lint -- --cli bazel-bin/vesper-cli.wasm`.
Use `aspect ci test-lint-contexts` to check the assembled test programs and
native libraries, and `aspect ci tests native-cli` to check the gate's
handling of diagnostics, skipped bodies and process failures.

## Language-feature guidance

Both human developers and automated agents can query Vesper's language-feature,
lint-rule, and compiler-diagnostic guidance directly from the CLI:

- `vesper lint --list-rules [--json]` lists every lint rule code, name, feature
  slug, autofix status, and summary.
- `vesper lint --features [--json]` lists core Vesper language features with
  their associated lint and compiler diagnostic codes.
- `vesper lint --explain <CODE|RULE|FEATURE> [--json]` prints a concise
  before/after idiomatic Vesper rewrite and agent-actionable hint.
- `vesper check --features [--json]` and `vesper check --explain <CODE|FEATURE> [--json]`
  expose the same `@vesper/driver::guidance` catalog from the check command
  without modifying `vesper --help`.

Frontend syntax diagnostics in `@vesper/driver-front` also attach targeted
`help` notes when foreign-language syntax appears near a parse error span (for
example `<T>` generics, `::<T>` turbofish, `&T`/`&mut T` references, scalar
`as` casts, or `fn f(mut x: T)` parameter mutability). `L0621` covers
redundant boolean `if`/`else` returns and boolean `match` expressions.
