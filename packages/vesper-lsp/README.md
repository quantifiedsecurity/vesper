# @vesper/lsp

The JSON-RPC transport and the transport half of the stdio loop of the
language server, in Vesper (self-hosting wave SH5 lane 16, #1339). The Rust
`crates/vesper-lsp` it was ported from was retired in #7780; its sources are in
the git history before that. `vesper-cli-tests` (`lsp_cli`) checks the
server's framed output.

- `src/limits.ves`: `ProtocolLimits` and `ProtocolErrorKind` (`Perr`, each
  variant prefixed `P` because variant names share one namespace).
- `src/frame.ves`: `read_frame`, bounded headers and the body.
- `src/envelope.ves`: `parse_envelope` over the serde port's token tape
  (`@vesper/serde`), with the Rust preflight's check order and
  serde_json's number rules.
- `src/encode.ves`: `encode_frame`: the output budget, serde_json's compact
  writer write by write (the output limit is checked per write, as Rust's
  `Output` does) and ryu's float text.
- `src/commands.ves`: the session's parameter checks over the tape:
  `validate_input`, `cancel_params` and the `vesper.proofAudit` arguments
  (#1828 part 10b), and the request gate of `Session::request`: the
  lifecycle checks, `initialize` capability negotiation and its result,
  and `shutdown` (part 14a), and the notification gate of
  `Session::notification`: `exit` and the `didOpen`, `didChange` and
  `didClose` parameters (part 14b; see
  docs/parallel-results/self-host-lsp-features.md).
- `src/lib.ves`: the JIT entries the differential calls (`lsp_frames`,
  `lsp_envelope`, `lsp_encode`, `lsp_serve`, `lsp_commands`).

The document store is the sibling package [`documents/`](documents/): a
world that contains `@vesper/serde` cannot name the builtin `String`
(serde's `Kind::String` takes the name), and the store needs it.

The session loop that uses these pieces is
[`@vesper/lsp-server`](../vesper-lsp-server/) (part 15a).

See docs/parallel-results/self-host-lsp-core.md for the numbers and gaps.
