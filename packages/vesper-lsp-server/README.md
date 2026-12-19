# @vesper/lsp-server

The session loop of `vesper lsp`. It reads frames, answers refused bodies,
the request gate and the notification gate with
[`@vesper/lsp`](../vesper-lsp/README.md), and hands everything else to the
session seam of `@vesper/driver-engines`:

- `lsp_publish_diagnostics` answers the `textDocument/publishDiagnostics`
  params of an opened or changed document;
- `lsp_session_request` answers a request over the open documents with a
  result, an error object or a decline.

The CLI's override of `@vesper/driver-engines` answers both with
[`@vesper/lsp-session`](../vesper-lsp-session/README.md). A decline ends the
session with the refusal text `lsp_declined()`.

`serve_live` reads its `Client` as bytes arrive and writes its frames itself,
with `read_wait` (`poll` on Unix, `PeekNamedPipe` on Windows) and `write_all`
of `@vesper-std/process`. `serve_stdio_native` serves standard input and
output, and is `vesper lsp`.

`src/mirrors.ves` keeps, for each open document, the recovery record the
session computes, packed with the documents the session reads.

The proof ledger keeps at most 4,096 `vesper.proofAudit` records; a session
that runs more commands ends with its decline.
