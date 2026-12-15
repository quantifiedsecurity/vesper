# @vesper/lsp-session

The Rust-free `vesper lsp` session (#6625), ported from `src/tooling/frontend.rs`
and `src/lsp/session.rs`.

Slice 2a, the gates over an analysis:

- `lsp_diagnostics_budget`: the count, byte, related-label and span budgets of
  a diagnostic list, with the reason `AnalysisFailure::Resource` carries. It
  declines on `E0143`/`E0144`, which need the sugar expansion's origins.
- `lsp_analysis_fits`: whether the metadata and type-node budgets provably
  hold for a document (up to 4,096 bytes). The session declines a larger
  document rather than guess.
- `lsp_source_blake3`: the `source_blake3` of the `vesper` metadata object.

Slice 2b, `publish_diagnostics` (publish.ves): the params of the
`textDocument/publishDiagnostics` notification for a document, over the Vesper
checker. It answers a document that parses cleanly, passes the editor guards
(@vesper/editor-guard), fits the bound and whose diagnostics pass the budgets:
"checked" when it has none, the rendered diagnostics (@vesper/lsp-publish)
otherwise. A parse failure (the recovery payload, slice 3), a guard trip or a
budget refusal (the "analysis unavailable" warning and the Lens re-check) is
declined. @vesper/lsp-server reaches it through `lsp_publish_diagnostics` of
@vesper/driver-engines, which only @vesper/cli's override answers.

The differentials are `tests/self_host_lsp_session.rs` (the params against the
Rust server's frames) and `tests/self_host_lsp_core.rs` (recorded sessions
through the loop).

Slices 4 to 8, `session_request` (request.ves): the answer to a request the
loop passed its gates, through `lsp_session_request` of
@vesper/driver-engines (the frame body, the open documents, the negotiated
capability bits; a result, an error object or a decline):

- `textDocument/formatting` (formatting.ves) over @vesper/lsp-format.
- `textDocument/documentSymbol`, `textDocument/definition` and
  `workspace/symbol` (navigation.ves) for a document the checker rejects: the
  `ANALYSIS_UNAVAILABLE` error with the diagnostics (unavailable.ves), and the
  parameter errors Rust answers with. The loop answers these requests for
  checked documents itself.
- Everything else is declined, which ends the session with the loop's decline.

`lsp_request_run` is the harness entry; `tests/self_host_lsp_session.rs`
compares it with the Rust server's responses.

Completion and inlay hints (lens.ves) over a document the checker rejects:
`editor_lens_partial_of` (@vesper/check-lower-input) types the module with
its diagnostics kept, the partial world `check::check` leaves, and the Lens
request layer runs over it as a `semantic_error_partial` view. A document the
typing skips or leaves a type unknown in (an unknown method, say) is
declined. Syntax-damaged buffers (parse recovery regions) are still declined.

Independent-function diagnostics (scoped.ves, #7864 slice 3): a document that
fails to parse publishes `parse_error` with the syntax diagnostics followed by
the semantic diagnostics of every function that parsed intact, and the
`recovery` metadata names `analyzed_functions` and the `unavailable` spans
(`damaged_function`, `invalid_context`, ...), as `src/tooling/recovery.rs` of
the Rust compiler did. The recovery gate (@vesper/lsp-features) decides whether
the damage is isolated; each intact function is then checked against the
validated context items (types, enums, effects). Large documents are answered
too: the recovery parser's work allowance is counted exactly (a document that
exhausts it gets Rust's `complete_item_parse_unavailable`), while the budgets
Rust measures over serialized values are bounded from above by tokens and bytes,
so a document that could reach them is declined. The poison notices and `lens`
metadata (slice 4) are not answered yet.
