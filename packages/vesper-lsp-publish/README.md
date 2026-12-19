# @vesper/lsp-publish

The `textDocument/publishDiagnostics` payload of `vesper lsp` for a failed
analysis: the diagnostic payload, the analysis-unavailable warning and the
publication filter. `@vesper/lsp-session` publishes through it.

- a parse or semantic failure is rendered by `@vesper/diagnostics`
  (`prepare_check`, then `lsp`), and its status is
  `parse_error` or `semantic_error`;
- a rendering error publishes one analysis-unavailable warning at the
  document origin, with the kind `invalid_compiler_span` for a span error
  and `diagnostic_metadata` for any other, and the error's `Display` text;
- a resource or unsupported failure publishes the same warning with its
  reason;
- the fields the client did not negotiate are removed: `relatedInformation`
  without related-information support, and `data` with help without
  help-data support.

`lsp_diagnostic_payload` reads the failure as words and answers the JSON
object; `publish_params` and `checked_params` build the notification params.
The package is separate from
`@vesper/lsp-features` because `@vesper/diagnostics` and `@vesper/span`
both declare the variants of `Resource`, and enum variants share one
namespace across a program's packages.

With no fixes, a passing `prepare_check` implies every check that building
the diagnostics would run (the same span checks, a stronger work bound and
twice the metadata bound), so they are not repeated.
