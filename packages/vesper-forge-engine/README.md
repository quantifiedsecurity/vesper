# Stage 2 Forge

The Stage 2 driver in `@vesper/driver-commands` dispatches `forge check`,
`expand`, `migrate` and `lean` directly to `run_forge` in
`@vesper/cli-engine-commands`. That command calls `forge_source` without
a host callback. The engine returns the command output,
the error bytes and any provenance manifest. The CLI creates the
requested manifest exclusively before printing the dependent Lean
module. An existing file survives a failed command.

## From source to evidence

1. Read bounded, regular input files, validate the policy and expand
   local sugars. Keep the original bytes for source digests.
2. Bind the package namespace and grants. Resolve quotation names,
   assign fresh local names and render the expansion. Compose the
   quotation and sugar maps before reporting locations in the input.
   Carry each sugar's introduced ranges and capture modes through that
   composition. Check the resulting places and substituted effect rows
   against the declaration at the call site.
3. Run the source checker and derive the authority graph from checked
   calls and operations. Each set of direct or transitive requirements
   grows independently as the checker resolves effects and generic
   substitutions. A denied grant stops emission.
4. Charge the type tables, function and data headers, and binding maps
   against the metadata limit. Reuse the checked types and lowered AST
   when constructing evidence for JSON, source output and Lean provenance.
   Migration lists the distinct effects introduced by an invocation in
   declaration order and validates the new sugar declarations.

Ordinary compilation still diagnoses legacy expression macros with
`E0145`. It does not implicitly opt a package into Forge.

## Rejections and internal failures

A language rejection has a stage and an explanation. For example,
the authority walk returns the unsupported verdict for a closure or
a handler, and the resource checks identify the limit that was crossed.
The strict source parser runs before binding. A failed parse stops there.

The following internal failures are distinct from language rejections.
The CLI stops without producing a successful artifact or trying a Rust
implementation. The differential harness counts each one as a decline.

| Signal | What to investigate |
| --- | --- |
| `V_UNKNOWN` | An item or expression the strict parser and the binding walk disagree about, missing checked types, or a header that could not be encoded. |
| `FoundUnknown` | The underlying checker declined, or its diagnostic fields exceeded the metadata budget. |
| `declined_run` | The signals above, invalid internal text or maps, a failed reparse, or incomplete lowering, authority, migration or Lean evidence. |

When adding a new source form, compare both a well-typed case and a
rejection against the reference. Check the two streams and exit status
for each verb. A matching exit status alone can hide a failed check.

## Validation and migration

The `cli_front_answers_as_recorded` test in `vesper-stage2-gate`
bootstraps the compiler and builds the CLI. It compares the Forge
commands with recorded Rust answers, including failure status and
diagnostic spans. It also checks mixed sources and manifest creation.
Set `VESPER_FORGE_BENCH_REFERENCE` to an optimized Rust CLI executable
to collect paired timings during the test. Measurements include command
startup and exclude compiler builds.

Run the integration tests with the repository toolchain.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front cli_front_answers_as_recorded -- --nocapture
cargo +1.100.0 test --locked -p vesper-stage2-gate --test seed_runner stage2_runs_imported_catalog
cargo +1.100.0 test --locked -p vesper-stage2-gate --test seed_runner stage2_expands_hygienic_call_sugar_with_lazy_syntax
```

The second test builds packages using standard library imports, executes
the resulting Wasm, and checks invalid channel transitions, register
capabilities, proof obligations and destination writes. It also verifies
that importing an initializer under an alias preserves the `out` marker.
The third test exercises public helper resolution in sibling modules.
An import from the same package starts at `self::`. A dependency import
starts at the defining package. An existing import, alias or caller
declaration cannot change which public helper an expansion calls.

For standalone tests, discover the cases after expansion and check the
shared module with the `expect_error` cases removed. Restore one selected
negative case at a time with its original sugar effect ceiling. Report
the case location in the input file even when expansion moves the
declaration. The `forge_cli` integration test checks this with both
ordinary type errors and authority violations, including filtered runs.

The recorded corpus covers 6,109 Forge comparisons. The same test
generates additional cases for resource limits, rejected quotations,
mixed sugar and macro inputs, handler selection, shadowed identifiers,
concrete and generic effect instances, and authority graphs spanning
multiple machine words. Set
`VESPER_FORGE_BENCH_REFERENCE` to enable live comparisons for these
cases as well as timings. A decline fails the Forge differential test.

The #7361 bootstrap matched 6,109 recorded and 896 live Forge
comparisons with zero declines. The sugar flip gate passed all 4,056
comparisons. The table gives the ratio of Vesper time to Rust time
over 12 ABBA epochs. The interval for the median uses the binomial
order statistics from `.aspect/lib/flip-statistics.axl`.

| Workload | Median | Interval |
| --- | ---: | ---: |
| 16 Forge commands, fresh Rust process and prepared Stage 2 component | 5.275× | 5.045–5.974× |
| Sugar expansion, 1,519 programs with and without tests | 1.702× | 1.655–1.747× |

The CLI timings include startup. The Vesper engine shares parsed syntax
and checked types between passes and constructs empty grants directly
when no policy was supplied. The sugar driver avoids copying its pending
queue and repeated syntax kind lookups. A separate phase measurement
spent 1.1 ms encoding, 213.7 ms in the Vesper call and 1.7 ms decoding.
The expansion interval includes the earlier 1.720× median and is below
1.827×. The CLI median rose from 4.937×. These runs shared a worker with
other validation jobs and include changes from main. They cannot isolate
the cost of a single pass. Speed follow-up #6319 remains open.

The shipped Stage 2 commands do not launch a Rust frontend. A failed
internal check stops the command. Do not count it as a language
diagnostic in a comparison. The hybrid macro row decoder and the
registration hooks for expansion and macro inputs have been removed.
The remaining Rust callers have distinct retirement conditions.

| Caller | Dependency and retirement |
| --- | --- |
| Rust compiler and package loader | `src/packages/sugar.rs` uses `expand_sugar_with_scopes_for_execution`. Package and script diagnostics translate original spans with `SugarSourceSpan`. The sugar flip gate assigns these compiler dependencies to SH6 lane 2. |
| Rust CLI and differential tests | `src/forge_commands.rs` uses `src/forge_frontend` for expansion, policy, authority and lowering. The live CLI comparisons use this executable as their reference. Keep that reference until the comparison harness has an independent replacement. |
| Editor | `src/lsp/macro_preview.rs` consumes the checked expansion, invocation audit and source map. Retire this dependency with the editor preview migration and its unsaved-buffer tests. |

The committed Wasm bootstrap seed is separate from these Rust callers.
The compiler builds the Stage 2 CLI from Vesper sources without linking
any of the three callers above.
