# @vesper/lsp

The JSON-RPC transport and the request and notification gates of the
`vesper lsp` language server. The session loop that uses these pieces is
[`@vesper/lsp-server`](../vesper-lsp-server/README.md). The package `tests/cli/lsp`
replays recorded framed sessions of the server.

- `src/envelope.ves`: `parse_envelope` over `@vesper/serde`'s token tape,
  with serde_json's number rules.
- `src/encode.ves`: `encode_frame`: the output budget, a compact JSON writer
  that checks the output limit on every write, and shortest float text.
- `src/commands.ves`: the session's parameter checks over the tape
  (`validate_input`, `cancel_params`, the `vesper.proofAudit` arguments); the
  request gate (lifecycle checks, `initialize` capability negotiation and its
  result, `shutdown`); and the notification gate (`exit` and the `didOpen`,
  `didChange` and `didClose` parameters).
- `src/numbers.ves`: the JSON number range checks, shared with
  `@vesper/json-doc`.
- `src/lib.ves`: the entries `lsp_frames`, `lsp_envelope`, `lsp_encode`,
  `lsp_serve` and `lsp_commands`.

Two sub-packages:

- [`framing/`](framing) (`@vesper/lsp-framing`): `read_frame` with bounded
  CRLF header lines, the header fields and the body, and the protocol limits
  and error kinds (`Plimits`, `Perr`; each variant is prefixed `P` because
  variant names share one namespace).
- [`documents/`](documents/README.md) (`@vesper/lsp-documents`): the document
  store. It is a separate package because a world that contains
  `@vesper/serde` cannot name the builtin `String` (serde's `Kind::String`
  takes the name), and the store needs it.
