# Linux x86-64 KVM guest smoke test

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
from the repository root. The task requires the replay marker even when
the device is unavailable. To run the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. Run the pure request and exit-boundary unit tests
with `vesper test crates/vesper-aether/vesper/kvm`.

The runner follows `linux_host::run_port_write_guest` in
`../../src/linux_host.rs`. It places the six-byte real-mode program at
guest physical address 0x1000 and the read-only byte 0xa5 at 0x2000. A
successful run sees an OUT to port 0x10 followed by HLT.

## Replay

Before opening the device, the binary runs twelve deterministic traces
through the same setup, register initialization, exit loop and cleanup as
the live path. The fixtures model the Linux x86-64 UAPI with synthetic
file descriptors. They use real anonymous mappings and never send
synthetic descriptors to the kernel.

The success trace checks API and feature queries, VM creation, both
memory slots, vCPU creation, mapping, register reads and writes, then
three KVM_RUN calls returning EINTR, I/O and HLT. The replay checks
request order, arguments, descriptor ownership and cleanup. It inspects
the actual serialized 32-byte memory region, 312-byte special registers
and 144-byte general registers at offsets from `linux/kvm.h` and
`asm/kvm.h`. The exit fixture writes raw bytes into the mapping so
the normal reader must decode the 48-byte header and follow data_offset.

The eleven failures cover missing read-only support, VM, memory,
mapping and register setup failures, a fatal run error, an offset
outside the mapping, a count crossing the boundary, halt before output,
wrong output and interrupt budget exhaustion. Each must stop at its
expected request with the expected status.

## Live result

After all traces pass the program prints `Aether KVM_RUN replay passed`.
Exit 0 requires the live guest to pass. Exit 77 means that opening
`/dev/kvm` or probing the required features failed. Exit 1 indicates a
failed trace, allocation, output or live run. A successful replay alone
gives no evidence that the host permits virtualization.

Both compiler paths passed the twelve traces on an unprivileged Linux
x86-64 host and returned 77 on the live probe. The three pure unit tests
passed in the evaluator.
