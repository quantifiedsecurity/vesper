# Lens: incremental rechecking, editor breadth, cancellation and Chroma semantic tokens (§21, §43.2)

> Retained work context for open issues, unmerged branches, or their dependencies.
> The [manuscript](../manuscript/README.md) is the sole specification; use the
> [section map](../section-map.md) for earlier numbering. Confirm live ownership before acting.

Wave-nine lane 17, issue #594. This report covers the issue's four items and
says which are done. Only the semantic tokens have landed so far.

## Status

| Item | Status |
| --- | --- |
| 1. Incremental rechecking under a 2 ms median on the 4.5-22 KB fixtures | Not started. No budget gate exists. |
| 2. Generics, methods, closures, indexing and traits in the editor profile | Partly covered: closure `sink` parameters only (`src/lsp/lens_tests.rs`). |
| 3. Cancellation inside a running check | Not started. Cancel tokens and the debouncer exist at query boundaries (`crates/vesper-lsp/src/lens.rs`, ported to `lens_state.ves`). |
| 4. LSP semantic tokens from Chroma | Computed in Vesper and tested. Not advertised or routed by the server yet. |

## Where the work goes now

When the issue was written, the language server was Rust (`src/lsp`,
`crates/vesper-lsp`). Since then #1828 has ported most of it to Vesper. The
`vesper lsp` loop runs in `@vesper/lsp-server`, which answers the request
and notification gates itself and passes everything else to the Rust
`vesper::lsp::Engine` over the `hc_lsp_engine_*` seam. Rust-exit policy puts
new editor features in the Vesper packages. That is why the semantic tokens
are in `@vesper/lsp-features` and not in `src/lsp`.

## 4. Semantic tokens

`packages/vesper-lsp-features/src/semantic_tokens.ves` builds the
`textDocument/semanticTokens/full` result (`{"data":[...]}`) from the Tier 0
CST classes of `@vesper/highlight` (`tier0`).

- **Legend.** Token type `i` is the `VesperTokenClass` with discriminant `i`,
  named as `VesperTokenClass::name` names it (the `class` field of
  `vesper highlight --json`). Modifier bit `i` is bit `i` of the
  `ChromaTokenSpanWire` `semantic_flags`: `linear-underline`,
  `mutated-leaf`, `ligature`, `recovered`. A token's modifiers are its wire
  flags, unchanged. Whitespace (17) gets no token and is left out of the
  legend.
- **Positions.** Columns count UTF-16 code units, the encoding the session
  negotiates. Lines break at `\n`, `\r\n` and a lone `\r`, the same rule as
  `vesper_span::LineIndex`. A span that crosses a line break is emitted as
  one token per line. The terminator belongs to no token, and empty pieces
  are dropped. Tokens are delta-encoded as LSP 3.16 specifies.
- **Refusal.** The classifier refuses a source past `@vesper/front`'s lexer
  ceilings (262,144 tokens, or more than 128 lexer diagnostics). The entry
  then answers `D`, meaning deferred to Rust, the same way the Chroma port
  hands such sources back to the Rust classifier.
- **Entries.** `lsp_semantic_tokens` takes `rounds`, the source length and
  the source. `lsp_semantic_tokens_legend` takes no input. The legend is the
  object the server will put under `semanticTokensProvider.legend`.

### Checks

`tests/self_host_lsp_features.rs` adds these tests:

- `semantic_tokens_match_chroma_tier0` covers every `.ves` file under
  `tests/fixtures/highlight`, `src/lsp/fixtures` (the large Lens fixtures),
  `examples` and `tests/fixtures`, every prefix of the `wal_txn` Chroma
  fixture, and hand-written sources for CRLF, lone CR, multi-line block
  comments and strings, characters outside the BMP, and lexer errors. The
  reference is the Rust Tier 0 spans (`vesper_highlight::highlight_tier0`,
  what `vesper highlight --json` prints at tier 0), positioned with
  `vesper_span::LineIndex` and delta-encoded on the Rust side. Every answer
  must match byte for byte. Result: 1,596 sources, 163,460 tokens, 0
  differences.
- `semantic_tokens_defer_past_the_token_ceiling` checks that a source of
  280,000 tokens answers `D`.
- `semantic_tokens_legend_names_the_chroma_classes` checks the legend
  against `VesperTokenClass::ALL` and `vesper_highlight::flags`.

### Gaps

- **Wiring.** Nothing yet advertises `semanticTokensProvider` or answers
  `textDocument/semanticTokens/full`. The capability list is in the Vesper
  initialize result (`packages/vesper-lsp/src/commands.ves`), but
  `server_loop_matches_rust` compares that result byte for byte with Rust
  `Session::request` (`src/lsp/session.rs`). Changing only the Vesper side
  breaks that differential. The open documents also live in the Rust engine,
  so the Vesper loop has no text to classify. Wiring needs a decision on
  #1828: either add the capability to both sides until the Rust session is
  deleted, or wait for #1828 to move the document store into the Vesper
  loop.
- **Tier 1.** For a source that checks, `vesper highlight --json` prints
  Tier 1 classes (linear bindings, mutated leaves, effect kinds). Tier 1
  facts and their classifier are still Rust only, so these tokens are always
  Tier 0, which is also what `vesper highlight` falls back to for a source
  that does not check.
- **Range and delta requests.** `semanticTokens/range` and
  `semanticTokens/full/delta` are not implemented.

## 1-3. Remaining items

- **Incremental rechecking.** The session reparses incrementally: a change
  inside one body reparses only that body (`vesper_syntax::incremental`,
  `UpdateKind::BodyReparse`). Checking is still per file: salsa memoizes
  `src/database.rs` queries by whole source text. The checker is still Rust, so
  item-level invalidation means Rust changes in the module that #1828 is
  replacing. A measured gate (median and p99 diagnostics latency on
  `src/lsp/fixtures/kv.ves` and `warp_ack_full.ves` after one-item edits)
  should come before any invalidation work, so the gain can be shown.
- **Editor breadth.** Generic functions and methods, indexing and traits
  need Lens tests like the closure `sink` one in `src/lsp/lens_tests.rs`,
  and support wherever the editor profile still rejects them.
- **Cancellation inside a check.** `$/cancelRequest` cancels at query
  boundaries only. Cooperative checkpoints inside a running check, plus an
  edit-storm test, are still missing.
