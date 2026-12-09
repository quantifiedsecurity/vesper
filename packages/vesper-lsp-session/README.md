# @vesper/lsp-session

The gates the Rust-free `vesper lsp` session applies to an analysis
(#6625, slice 2a), ported from `src/tooling/frontend.rs`:

- `lsp_diagnostics_budget`: the count, byte, related-label and span budgets of
  a diagnostic list, with the reason `AnalysisFailure::Resource` carries. It
  declines on `E0143`/`E0144`, which need the sugar expansion's origins.
- `lsp_analysis_fits`: whether the metadata and type-node budgets provably
  hold for a document (up to 4,096 bytes). The session declines a larger
  document rather than guess.
- `lsp_source_blake3`: the `source_blake3` of the `vesper` metadata object.

The differential is `tests/self_host_lsp_session.rs`.
