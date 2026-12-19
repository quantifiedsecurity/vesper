# @vesper/lsp-documents

The language server's document store: open, change (ranged and full edits,
`rangeLength`, UTF-16 positions through `@vesper/span`), close and get, with
limits, refusals and revision rules for every operation.

The store is flat: one `String` arena holds every URI and text, with offsets
per document, and is compacted once the dead bytes pass both 64 KiB and the
live bytes.

It is its own package because a world with `@vesper/serde` (which
`@vesper/lsp` needs) cannot use the builtin `String`. `src/document.ves` is
the store and `src/lib.ves` holds the `lsp_documents` entry.
