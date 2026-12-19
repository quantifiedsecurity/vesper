# @vesper/lsp-proof-run

The proof-lens runner of `vesper lsp`. `proof_run(job_path, out_path)` reads a
prepared job from a file and runs it:

- it finds Lean through the launcher (`--print-prefix`);
- it compiles the extraction module and each semantic model into a private
  staging directory, reusing `.olean` files from the content-keyed cache;
- when `omega` fails on a model it runs the `bv_decide` rendering, which
  either finds no counterexample (cached as `checked_native`) or renders one
  as source values (cached as `refuted`);
- it replays every compiled theorem through one `vesper proof-audit` run and
  reads its JSON report.

Children run in their own process group with both streams captured (8 MiB
each) and are killed with their tree at the deadline. The outcome rows go to
`out_path`. `proof_run` returns 0, 1 when the job cannot be read, or 2 when
the rows cannot be written. `job_obligations` counts a job's extraction
functions and semantic models.

Modules:

- `lib.ves`: the job, files, children, cache, stages and the entries.
- `source.ves`: verifies the editor's UTF-8 snapshot and reports source spans
  in LSP UTF-16 units.
- `source_documents.ves`: replays accepted notifications into the bounded
  UTF-16 document store.
- `text.ves`: lossy UTF-8, trimming, `first_error`, and error and exit-status
  displays.

JSON reading is `@vesper/json-doc`'s, and the number range check is
`@vesper/lsp`'s. The sub-package [`integration/`](integration)
(`@vesper/lsp-proof-run-integration`) drives the source lenses over the
document store.

The session ([`@vesper/lsp-session`](../vesper-lsp-session/README.md))
declines a `vesper.proofAudit` command that would start a Lean job, so the
language server does not run this package; cancellation of a running job is
not supported.
