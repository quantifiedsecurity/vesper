# @vesper/lsp-features

The editor features of `vesper lsp`. [`@vesper/lsp-session`](../vesper-lsp-session/README.md)
answers requests with them. The source is parsed with `@vesper/front` and
`@vesper/ast`, positions use `@vesper/span`, and JSON is written by a small
compact writer (`json.ves`) rather than `@vesper/serde`.

| Feature | Entry | Modules |
| --- | --- | --- |
| `textDocument/documentSymbol` (hierarchical and `SymbolInformation` shapes), `workspace/symbol`, `textDocument/definition` by lexical resolution | `lsp_document_symbols`, `lsp_workspace_symbols`, `lsp_definition`, `lsp_definitions` | `nav.ves` |
| Documentation links: a cursor inside a `///` or `//!` comment with no lexical target resolves the comment's link | (through `lsp_definitions`) | `doc_links.ves`, `links.ves`, `markdown.ves` |
| `textDocument/hover` over the checker's facts | `lsp_hovers` | `hover.ves` |
| Proof-lens models | `lsp_proof_models` | `proof.ves`, `proof_types.ves`, `lean.ves` |
| Lens ownership facts and live linear obligations | `lsp_lens_facts` | `ownership.ves` |
| The repaired Lens view of syntax-damaged source | `lsp_lens_repair` | `repair.ves` |
| Lens views of semantic-error and repaired text and their queries (outstanding obligations at the cut, poisoned bindings, member completion, signatures, method ranking) | `lsp_lens_view` | `ownership.ves` |
| The Lens request layer: poison notices and Lens metadata, completion items, obligation hover text, inlay hints | `lsp_lens_requests` | `ownership.ves` |
| Proof code lenses, proof ledgers, `vesper.proofAudit` results and `vesper/proofStatus` notices | `lsp_proof_lenses` | `proof_lenses.ves` |
| Lens request bookkeeping: debouncer, pending requests, cancel tokens | `lsp_lens_state` | `lens_state.ves` |
| Anvil code actions | `lsp_anvil_actions` | `anvil.ves` |
| Benchmark code lenses and `vesper.runBenchmark` | `run_benchmark` | `benchmark.ves` |
| Macro preview | `lsp_macro_preview` | `macro_preview.ves` |
| The recovery gate: limits, source identity, syntax diagnostic bound, declaration, site and token census, checked before any complete item is parsed | `lsp_recovery_gate` | `recovery.ves` |
| The checked signature snapshot | `lsp_signature` | `signature.ves` |
| The lint preflight's lexical budgets | `lsp_lint_preflight` | `lint_preflight.ves` |
| `textDocument/semanticTokens/full` from the Chroma Tier 0 classes of `@vesper/highlight`, with Chroma's classes and wire flags as the legend | `lsp_semantic_tokens`, `lsp_semantic_tokens_legend` | `semantic_tokens.ves` |

The server does not advertise or route semantic tokens.

Three related pieces live in other packages:

- The session's parameter checks (`validate_input`, `cancel_params` and the
  `vesper.proofAudit` arguments) read the JSON-RPC token tape, so they are in
  [`@vesper/lsp`](../vesper-lsp/README.md) (`src/commands.ves`).
- `textDocument/formatting` is in
  [`@vesper/lsp-format`](../vesper-lsp-format/README.md), because the
  formatter links C BLAKE3, which this package must not need.
- The `publishDiagnostics` payload is in
  [`@vesper/lsp-publish`](../vesper-lsp-publish/README.md), because
  `@vesper/diagnostics` declares the same `Resource` variants as
  `@vesper/span`, which this package uses.
