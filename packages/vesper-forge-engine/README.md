# @vesper/forge-engine

Forge is the source macro and sugar engine behind `vesper forge`. The driver in `@vesper/driver-commands` dispatches `forge check`,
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

Ordinary compilation diagnoses legacy expression macros with
`E0145`. It does not implicitly opt a package into Forge.

## Rejections and internal failures

A language rejection has a stage and an explanation. For example,
the authority walk returns the unsupported verdict for a closure or
a handler, and the resource checks identify the limit that was crossed.
The strict source parser runs before binding. A failed parse stops there.

The following internal failures are distinct from language rejections.
The CLI stops without producing a successful artifact. The comparison
tests count each one as a decline.

| Signal | What to investigate |
| --- | --- |
| `V_UNKNOWN` | An item or expression the strict parser and the binding walk disagree about, missing checked types, or a header that could not be encoded. |
| `FoundUnknown` | The underlying checker declined, or its diagnostic fields exceeded the metadata budget. |
| `declined_run` | The signals above, invalid internal text or maps, a failed reparse, or incomplete lowering, authority, migration or Lean evidence. |

When adding a new source form, record both a well-typed case and a
rejection. Check the two streams and exit status
for each verb. A matching exit status alone can hide a failed check.

## Tests

`cli_front_answers_as_recorded` in `crates/vesper-stage2-gate`
(`tests/cli_front.rs`) bootstraps the compiler, builds the CLI and compares
the Forge commands with recorded answers, including failure status and
diagnostic spans. It also checks mixed sources and manifest creation, and
generates cases for resource limits, rejected quotations, mixed sugar and
macro inputs, handler selection, shadowed identifiers, concrete and generic
effect instances, and authority graphs spanning multiple machine words. A
decline fails the test. Set `VESPER_FORGE_BENCH_REFERENCE` to a reference CLI
executable to compare these cases live and collect paired timings; the
timings include command startup and exclude compiler builds.

```text
cargo +1.100.0 test --locked -p vesper-stage2-gate --test cli_front cli_front_answers_as_recorded -- --nocapture
```

The wasm probes in
[`tests/wasm-probes/seed-runner`](../../tests/wasm-probes/README.md) cover
Forge under Stage 2 (`aspect acceptance test-wasm-probes`):

- `stage2_runs_imported_catalog` builds packages that use standard library
  imports, runs the resulting Wasm, and checks invalid channel transitions,
  register capabilities, proof obligations and destination writes. It also
  checks that importing an initializer under an alias keeps the `out` marker.
- `stage2_expands_hygienic_call_sugar_with_lazy_syntax` covers public helper
  resolution in sibling modules. An import from the same package starts at
  `self::`. A dependency import starts at the defining package. An existing
  import, alias or caller declaration cannot change which public helper an
  expansion calls.

For standalone tests, discover the cases after expansion and check the
shared module with the `expect_error` cases removed. Restore one selected
negative case at a time with its original sugar effect ceiling. Report
the case location in the input file even when expansion moves the
declaration. The `forge_cli` integration test (`crates/vesper-cli-tests`)
checks this with both ordinary type errors and authority violations,
including filtered runs.
