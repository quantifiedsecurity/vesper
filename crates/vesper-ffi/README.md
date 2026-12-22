# Isolation domains

This crate holds the isolation domains of [manuscript §16.4](../../docs/manuscript/README.md). The
rest of Vesper Bridge is in Vesper: [`@vesper/bridge`](../../packages/vesper-bridge) and
[`@vesper/vsys`](../../packages/vesper-vsys).

The domains also exist in Vesper as [`@vesper/isolation`](../../packages/vesper-isolation), which the
Vesper compiler cannot build ([#9497](https://github.com/robot-head/vesper/issues/9497)).

`isolation::IsolationDomain` allocates a protection key (`pkey_alloc`), maps page-aligned anonymous
regions tagged with it (`pkey_mprotect`), and `with_revoked(Revoke::Write | Revoke::Access, f)` runs
`f` with the current thread's rights to those regions removed: `WRPKRU` on x86_64 Linux (Intel/AMD
PKU) and `MSR POR_EL0` on AArch64 Linux (Arm POE, `HWCAP2_POE`). The previous register value is
restored on every exit, including unwinding panics. Region bytes are only copied through raw
pointers (`read`/`write`), never exposed as Rust references. `isolation::contain` runs work in a
forked child with a `SIGSEGV`/`SIGBUS` handler so a protection-key fault (`SEGV_PKUERR`) is reported
as `ChildExit::Fault` with its address instead of killing the caller. Without PKU/POE (or on other
targets) every constructor returns `Unavailable` with the reason. This is a same-address-space
tripwire for stray writes, not a security boundary against code that can rewrite PKRU/POR_EL0
itself, and it does not pivot stacks or separate a foreign heap.

```sh
cargo test -p vesper-ffi
```
