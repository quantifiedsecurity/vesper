# @vesper/lsp-server

The LSP session loop in Vesper (#1828 part 15a). `serve` reads frames,
answers refused bodies, the request gate and the notification gate with
`@vesper/lsp`, and hands everything else to the engine seam
`lsp_engine_*` of `@vesper/driver-engines` (the `hc_lsp_engine_*`
functions of its `HybridCommands` import):

- `lsp_engine_frame(body)` runs one body and reports continue, clean
  exit, unclean exit or failure.
- `lsp_engine_take(inout buf, n)` appends the next `n` bytes of answer frames to `buf`.
- `lsp_engine_exit()` and `lsp_engine_error(buf)` report the outcome.
- `lsp_engine_deadline()` and `lsp_engine_tick()` run the debounce timers
  and background proof runs while the loop waits for the client.

`serve_live` (part 15b) reads its `Client` as bytes arrive and writes
its frames there itself (part 16a) with `read_wait` (`poll` on Unix,
`PeekNamedPipe` on Windows) and `write_all` of @vesper-std/process. `serve_stdio` serves standard input and output.

`serve_stdio` is `vesper lsp` in the hybrid compiler (part 15c), whose
host is crates/vesper-hybrid/src/lsp_engine.rs. Today the engine is the
hidden Rust `vesper::lsp::Engine`. The
differential `server_loop_matches_rust` in tests/self_host_lsp_core.rs
binds it from the host and compares whole sessions with Rust `serve`;
`live_loop_matches_rust` feeds the same sessions to `serve_live` down a
pipe, read in pieces, and `live_loop_runs_timers` checks a background proof run.

Gaps: `vesper.proofAudit` blocks the loop until its job finishes,
and work that is already running is not cancelled. See
docs/parallel-results/self-host-lsp-features.md.
