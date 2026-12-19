# @vesper/lsp-format

The `textDocument/formatting` action of `vesper lsp`. The session
(`@vesper/lsp-session`, `formatting.ves`) answers formatting requests with it.

`lsp_formatting` runs the action:

- it checks the action document (the line table, a URI of 1 to 4,096
  bytes, at most 128 KiB of source) and the expected version and BLAKE3
  source digest;
- it formats the document with `@vesper/fmt` and proposes one
  whole-document edit when the text changed;
- on a syntax error or an opaque macro it proposes the recovery
  formatter's edits to the complete declarations instead;
- it writes the edits, the workspace edit and the provenance as JSON.

It is its own package because `@vesper/fmt` links C BLAKE3
(`@vesper-std/hash-sys`), which a Wasm entry does not have, and
`@vesper/lsp-features` must build without it. The source digest
uses the portable BLAKE3 of `@vesper-std/hash`, so the entry never reaches
a foreign call.

Modules:

- `lib.ves`: the input reader and the entry.
- `formatting.ves`: the checks, the formatter calls and the JSON.
