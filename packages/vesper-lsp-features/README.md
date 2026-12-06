# @vesper/lsp-features

The editor features of `vesper lsp` (`src/lsp/**`) in Vesper: self-hosting
wave SH5, lane 17 (#1340). Rust stays the default: the language server still
runs `src/lsp`, and this package is checked against it by
`tests/self_host_lsp_features.rs`.

Part 1 ports navigation (`src/lsp/navigation.rs`); part 1b (#1828) brings it
under the 1.5x bar, and part 2 adds hover and the documentation links:

- `textDocument/documentSymbol`, in both the hierarchical and the legacy
  (`SymbolInformation`) shape;
- `workspace/symbol`;
- `textDocument/definition` by lexical resolution. A cursor inside a `///`
  or `//!` comment with no lexical target is the documentation-link
  fallback (`navigation/doc_links.rs` over `vesper_doc::links`), in
  `doc_links.ves`, `links.ves` and `markdown.ves`. It needs the
  declaration facts, so the single entry reports it as deferred;
- `lsp_definitions`, many definition requests on one document with the
  parse kept, as the server keeps its checked snapshot, with the doc facts;
- `textDocument/hover` (`lsp_hovers`, `hover.ves`) over the checker's facts
  in the `@vesper/check-data` harness layout;
- the proof-lens models (`lsp_proof_models`, `proof.ves`, `proof_types.ves`,
  `lean.ves`): `src/lsp/proof_model.rs`, part 3 (#1828);
- the Lens ownership facts and live linear obligations (`lsp_lens_facts`,
  `ownership.ves`): the `facts` walker, `live` and `resolve` of
  `src/lsp/lens.rs`, part 4 (#1828);
- the repaired Lens view of syntax-damaged source (`lsp_lens_repair`,
  `repair.ves`): `repair`, `candidates` and `open_at` of `src/lsp/lens.rs`,
  part 5 (#1828);
- the Lens views of semantic-error and repaired text and their queries
  (`lsp_lens_view`, `ownership.ves`): `View::from_text`, `outstanding` at
  the cut, `poisoned`, `binding`, `complete_member`, `signature` and
  `rank_methods_within`, part 6 (#1828);
- the Lens request layer of the server (`lsp_lens_requests`,
  `ownership.ves`): poison notices and Lens metadata, completion items,
  obligation hover text and inlay hints of
  `src/lsp/session/lens_requests.rs`, part 7 (#1828);
- the proof code lenses, proof ledgers, `vesper.proofAudit` results and
  background `vesper/proofStatus` notices (`lsp_proof_lenses`,
  `proof_lenses.ves`): `code_lenses_of`, `record_of`, `proof_result_of`
  and `proof_status_of` of `src/lsp/session/lens_requests.rs` and
  `ProofLedger` of `crates/vesper-lsp/src/lens.rs`, part 9 (#1828);
- the Lens request bookkeeping (`lsp_lens_state`, `lens_state.ves`):
  `Debouncer`, `PendingRequests` and `CancelToken` of
  `crates/vesper-lsp/src/lens.rs`, part 10a (#1828);
- the Vesper Anvil code actions (`lsp_anvil_actions`, `anvil.ves`):
  `anvil_code_actions` of `src/lsp/anvil_actions.rs`, part 11b (#1828);
- the macro preview (`lsp_macro_preview`, `macro_preview.ves`):
  `Document::new` and `render` of `src/lsp/macro_preview.rs` over the
  compiler snapshot words of `macro_preview::port_words`, part 11c (#1828);
- the recovery gate (`lsp_recovery_gate`, `recovery.ves`): the checks of
  `src/tooling/recovery.rs` `analyze` before any complete item is parsed
  (limits, source identity, syntax diagnostic bound, declaration, site and
  token census), over the words of `recovery::gate_words`, part 12a (#1828);
- the checked signature snapshot (`lsp_signature`, `signature.ves`):
  `signature_snapshot` and `extract_signature` of `src/database.rs` over the
  world headers of `database::signature_words`, part 12b (#1828);
- the lint preflight (`lsp_lint_preflight`, `lint_preflight.ves`): the
  lexical budgets of `src/tooling/lint.rs` `preflight` over the source
  words of `lint::preflight_words`, part 13a (#1828);
- the semantic tokens (`lsp_semantic_tokens` and
  `lsp_semantic_tokens_legend`, `semantic_tokens.ves`): the
  `textDocument/semanticTokens/full` result from the Chroma Tier 0 classes
  of `@vesper/highlight`, with Chroma's classes and wire flags as the
  legend (#594). This one is new rather than a port: the Rust server has no
  semantic tokens, so the test compares it with the Rust Tier 0 spans of
  `vesper highlight`. The server does not advertise or route it yet.

The session's parameter checks (`validate_input`, `cancel_params` and the
`vesper.proofAudit` arguments, part 10b of #1828) read the JSON-RPC token
tape, so they live in `@vesper/lsp` (`packages/vesper-lsp/src/commands.ves`).

The formatting action (`textDocument/formatting`, part 11a of #1828) lives
in `@vesper/lsp-format` (`packages/vesper-lsp-format`), because the
formatter port links C BLAKE3, which this package must not need under
Stage 2.

The publishDiagnostics payload (part 13b of #1828) lives in
`@vesper/lsp-publish` (`packages/vesper-lsp-publish`), because
`@vesper/diagnostics` declares the same `Resource` variants as
`@vesper/span`, which this package uses.

The source is parsed with `@vesper/front` and `@vesper/ast`, positions use
`@vesper/span`, and the JSON is written byte for byte as serde_json writes
it. The package does not depend on `@vesper/serde` (see the lane 16 report,
compiler gap 1).

See docs/parallel-results/self-host-lsp-features.md.
