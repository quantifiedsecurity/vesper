# @vesper/lsp-session

The `vesper lsp` session: the diagnostics and request answers for open
documents, over the Vesper checker. [`@vesper/lsp-server`](../vesper-lsp-server/README.md)
reaches it through the session seam of `@vesper/driver-engines`
(`lsp_publish_diagnostics`, `lsp_session_request`), which the CLI's override
answers. Each answer is a result, an error object, or a decline, which the
server answers without ending the session.

## Diagnostics

`publish_diagnostics` (`snapshot.ves`, `publish.ves`) builds the
`textDocument/publishDiagnostics` params of a document. It answers a document
that parses cleanly, passes the editor guards (`@vesper/editor-guard`), fits
the analysis bound and whose diagnostics pass the budgets: `checked` when it
has none, and otherwise the rendered diagnostics
([`@vesper/lsp-publish`](../vesper-lsp-publish/README.md)).

A document past the editor's budgets still publishes `checked` when the checker
finds nothing in it and checking it cannot grow a type exponentially
(`cannot_double` of `@vesper/editor-guard`). Such a document is bounded by the
lexer's and parser's limits. The checker reads one file alone, so it publishes
no diagnostics for such a document: they could name what its package supplies.

For any other document, `publish_unanalyzed` builds one
`VESPER_ANALYSIS_UNAVAILABLE` warning, so the document never reads as clean.

A document past the editor's budgets still publishes `checked` when the checker
finds nothing in it and checking it cannot grow a type exponentially
(`cannot_double` of `@vesper/editor-guard`). Such a document is bounded by the
lexer's and parser's limits. The checker reads one file alone, so it publishes
no diagnostics for such a document: they could name what its package supplies.

For any other document, `publish_unanalyzed` builds one
`VESPER_ANALYSIS_UNAVAILABLE` warning, so the document never reads as clean.

- `lsp_diagnostics_budget` (`budget.ves`): the count, byte, related-label and
  span budgets of a diagnostic list, with the resource reason. It declines on
  `E0143` and `E0144`, which need the sugar expansion's origins.
- `lsp_analysis_fits`: whether the metadata and type-node budgets provably
  hold for a document. The session declines a larger document rather than
  guess.
- `lsp_source_blake3`: the `source_blake3` of the `vesper` metadata object.

A document that fails to parse publishes `parse_error` with the syntax
diagnostics, followed by the semantic diagnostics of every function that
parsed intact (`scoped.ves`). The `recovery` metadata names
`analyzed_functions` and the `unavailable` spans (`damaged_function`,
`invalid_context`, ...). The recovery gate of `@vesper/lsp-features` decides
whether the damage is isolated; each intact function is then checked against
the validated context items (types, enums, effects). The recovery parser's
work allowance is counted exactly (a document that exhausts it gets
`complete_item_parse_unavailable`), while budgets over serialized values are
bounded from above by tokens and bytes, so a document that could reach them
is declined.

### `sys module` documents

A `.vsys` document is read by the `.vsys` reader (`@vesper/vsys`), not the
Vesper checker, unless it opens as a `sys library`. `publish_sys_module`
(`sys_module.ves`) reports the refusal the compiler would report for the file
on the host's target, or `checked` when the compiler accepts it. A refusal the
manuscript does not number has the code `E0115`.

`sys_module_request` (`sys_requests.ves`) answers these requests over the
declarations `@vesper/vsys` reads from a file (`module_outline.ves`):

- `textDocument/documentSymbol` lists the top-level declarations and the
  methods of `dynload` tables and interfaces, of every `@cfg`.
- `textDocument/hover` shows the declaration a name declares or refers to, its
  `///` comment, and what the reader computes for the host's target: the value
  of a constant or variant, the size and alignment of a `c struct`, or the
  offset of a field.
- `textDocument/definition` answers the name of the declaration in the same
  file that the word under the cursor refers to, or `null`.
- `workspace/symbol`, while a `sys module` document is open, lists the matching
  declarations of every open document: those `documentSymbol` lists for a
  `sys module` document, and the checker's for a `.ves` document.

A file the compiler refuses answers each with the `ANALYSIS_UNAVAILABLE` error
and its diagnostic. The other request methods below do not read `sys module`
documents.

### Definitions from `.ves` into `sys module` files

In the live `vesper lsp` loop, `textDocument/definition` on a name that a `.ves`
document imports from a `sys module` answers the declaration in the `.vsys`
file (`sys_imports.ves`). It reads the `use` declarations and the word under
the cursor, not the checker's result, so it answers while the package does not
check. The path is `sys::<module>` (after any `self`, `super` or `crate`), or
`@<package>::sys::<module>` for a dependency that the manifest names with a
`path`. The server finds the nearest `Loom.toml` above the document and reads
the file that `[vsys.<module>]` names, or the editor's text when that file is
open. A mapping's view type `MView` answers the mapping `M`. A name that a
`pub use` re-exports is not followed.

## Requests

`session_request` (`request.ves`) answers the requests the loop passed through
its gates:

| Request | Module |
| --- | --- |
| `textDocument/formatting`, `textDocument/rangeFormatting` | `formatting.ves`, over `@vesper/lsp-format` |
| `textDocument/documentSymbol`, `textDocument/definition`, `workspace/symbol` | `navigation.ves`; for a rejected document, the `ANALYSIS_UNAVAILABLE` error with the diagnostics (`unavailable.ves`) |
| `textDocument/hover` | `hover.ves` |
| `textDocument/completion`, `textDocument/inlayHint` | `lens.ves`, over the Lens request layer of `@vesper/lsp-features` |
| `textDocument/codeLens` | `lenses.ves` |
| `textDocument/codeAction` | `actions.ves` |
| `vesper/macroPreview` | `preview.ves` |
| `vesper/recoveryStatus` | `recovery_status.ves` |
| `vesper/signatureSearch` | `search.ves`, `query.ves`, `snapshot.ves` |
| `workspace/executeCommand` (`vesper.proofAudit`) | `command.ves`, `ledger.ves` |

Completion and inlay hints work on a document the checker rejects: the module
is typed with its diagnostics kept, and the Lens request layer runs over that
partial world. A document whose typing is skipped, or that leaves a type
unknown, is declined.

`vesper.proofAudit` answers every outcome that needs no Lean run (a document
that is not open or changed since the argument's version, a buffer the checker
rejects, a semantic model that is not available, a function the extraction
does not define, a failed extraction) and records it in the proof ledger. A
command that would start a Lean job is declined.
