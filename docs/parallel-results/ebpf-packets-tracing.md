# Wave nine lane 14: eBPF packets and tracing (in progress)

> Retained work context for open issues, unmerged branches, or their dependencies.
> The [manuscript](../manuscript/README.md) is the sole specification; use the
> [section map](../section-map.md) for earlier numbering. Confirm live ownership before acting.

Part of #591 ([lane prompt](../agent-prompts/wave-nine/14-ebpf-packets-tracing.md)).
This report grows with each slice; the lane is not complete.

## Where the backend lives

The compiler's eBPF target has two implementations that a differential
keeps in step (`tests/self_host_ebpf_backend.rs`, 0 diffs required):

- `packages/vesper-ebpf-backend` (Vesper, on the `@vesper/ebpf` port): the
  hybrid driver's backend since #3237.
- `src/ebpf_backend.rs` and `src/ebpf_backend/{surface,lower}.rs` (Rust):
  the reference for the differential and the plain `vesper build --target
  bpf` path. It links the frozen `vesper-ebpf` seed
  (`crates/vesper-ebpf/seed`), so a backend feature that needs a new
  library helper or verifier rule cannot reach the Rust side without a seed
  change.

A backend change therefore lands in both, with the same rule ids and
message text.

## Slice 1: signed division

`i64` `/`, `%`, `/=` and `%=` now lower to the ISA v4 `sdiv`/`smod`
instructions (`BPF_ALU64 | BPF_DIV/BPF_MOD | BPF_X` with `off = 1`) instead
of being rejected with `ebpf.operation`. Both truncate toward zero and give
the remainder the dividend's sign, as Vesper does. The two cases where BPF
and Vesper differ, a zero divisor and `i64::MIN / -1`, are already refused
by the checker: the instruction is marked `fallible` and the backend
rejects it with `ebpf.fallible`, as it does for unsigned division.

- Rust: `Lower::arith` in `src/ebpf_backend/lower.rs`.
- Vesper: `arith` in `packages/vesper-ebpf-backend/src/backend.ves`.
- The library already modelled `sdiv`/`smod` in the encoder, the verifier
  (result an unknown scalar) and the interpreter, in both the port and the
  seed; no library change was needed.

`sdiv`/`smod` need Linux 6.6 or later at `BPF_PROG_LOAD`. Programs that do
not use `i64` division are unchanged.

### Tests

- `tests/ebpf_backend.rs`, `signed_division_truncates_toward_zero`: the
  program carries `sdiv` and `smod`, passes the verifier model, and the
  interpreter returns the expected verdicts for dividends -7 and 7
  (`-7 / 2 == -3`, `-7 % 2 == -1`, `-7 / -3 == 2`, and the mirror cases).
  Unsigned division of `-7` would give neither verdict.
- `out_of_subset_programs_get_typed_errors`: `x / -1` on `i64` is
  `ebpf.fallible` (the old signed-division `ebpf.operation` case is gone).
- `tests/self_host_ebpf_backend.rs`: both programs added to the
  differential bodies. Linux AArch64, Cargo debug build: cases 0 of 246
  differ (174 accepted by Rust); corpus 0 of 505 differ (3 accepted by
  Rust). The corpus test overflowed the default 2 MiB test-thread stack in
  the debug build and passed with `RUST_MIN_STACK=268435456`.

Programs were not loaded into a kernel: this host does not permit `bpf()`.

## Remaining gaps

Still open on #591, none started in this slice:

- `wire struct` packet views (`ctx.view_wire_at[W](offset)` in the
  manuscript) with verifier-accepted bounds checks; the current surface has
  no context parameter, so the source shape needs a decision.
- `Packet::len` without `data_end - data` arithmetic on
  `PTR_TO_PACKET_END` (for example `skb->len` for tc and
  `bpf_xdp_get_buff_len` for XDP; the latter is a new library helper).
- Packet writes.
- `XDP_TX` and redirect end to end (`bpf_redirect`, `bpf_redirect_map`
  helpers are not in the library's helper set).
- Tracepoint and kprobe source entries (the library's verifier, interpreter
  and ELF layer support both program types; the backend has no entry shape
  for them).
- `bpf_loop` lowering and kernel-side map pre-population from the loader.
- Library: `bpf_skb_*` helpers, tc ingress/egress differences, more kfuncs,
  and a Lean model of packet bounds with branches and loops.
- The linear `BpfRingSlot`/`BpfSocketRef` API stays excluded (PR #165).
