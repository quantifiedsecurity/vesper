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
[`@vesper/lsp-session`](../vesper-lsp-session/README.md). The server stays up
when the session declines: a document it cannot analyze publishes a
`VESPER_ANALYSIS_UNAVAILABLE` warning, and a request is answered with error
`-32003`, "Checked source analysis is unavailable". Notifications for a
`Loom.toml` manifest are ignored.

`serve_live` reads its `Client` as bytes arrive and writes its frames itself,
with `read_wait` (`poll` on Unix, `PeekNamedPipe` on Windows) and `write_all`
of `@vesper-std/process`. `serve_stdio_native` serves standard input and
output, and is `vesper lsp`.

Hosts can register generated schema previews with `schema::register_view`
and pass the views to `serve_native_with_views` or `serve_stdio_with_views`.
The server returns empty lists for formatting, range formatting and code
actions on registered preview URIs. The input schema remains editable.
Definition requests preserve string and integer request IDs. A registered
preview returns `null` if the requested version, preview text or open input
does not match the snapshot, or if no mapping covers the cursor. The editor
controls whether the virtual document accepts typing.

`src/mirrors.ves` keeps, for each open document, the recovery record the
session computes, packed with the documents the session reads.

The proof ledger keeps at most 4,096 `vesper.proofAudit` records; a command
past them is declined.
