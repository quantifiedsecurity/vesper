# Bridge executable builds and hardware isolation

Work for [#611](https://github.com/robot-head/vesper/issues/611) and SYS-03 started at `47507c6917115c4d99cdb496e7f91c8cebf5bcd2`. The language reference is [manuscript chapter 16](../manuscript/content.typ). This report describes the supported Linux build path and the limits of the evidence.

## Using Bridge

List the descriptor in the package's `vsys` field, grant `Ffi[Edges]` in the capability ceiling and put `// @export vsys Edges isolated(mpk)` in the root module. Supply the directory containing the pinned `libedges.a` with `vesper build <package> --link-search <dir> -o <path>`. Without a handler directive the package uses the direct tier. See [the descriptor](../../tests/fixtures/ffi_lowering/edges.vsys), [Vesper caller](../../tests/fixtures/ffi_lowering/edges.ves), [C implementation](../../tests/fixtures/ffi_lowering/edges.c) and [the build test that fills in the digest](../../tests/ffi_lowering.rs).

The baseline already checked `linear extern type` obligations, `sink` parameters and integer widths. The executable test acquires a non-null linear handle and consumes it once. It checks signed and unsigned limits, arguments passed on the stack, a mutable 16-bit pointee, narrow signed returns and the callee's `errno`. The existing handle suite covers invalid declarations, leaks, double consumption and handle identity.

`ForeignVal[Ptr[T]]` and `ForeignVal[NullablePtr[T]]` produce `Result[u64, ForeignInvalid]`. This choice follows the descriptor's alignment and nullability checks. Zero is valid only for a nullable pointer. Errors preserve the original word, and success grants no dereference or ownership rights. Address arguments continue to use typed `nocapture in`, `out` and `inout` borrows, with `Option[T]` for a nullable pointee. The compiler still rejects untracked raw-pointer parameters.

## Enforcement

* The executable linker requires a static input from the link search path, verifies its BLAKE3 pin and scans executable sections of every archive member before linking a snapshot. The scanner rejects WRPKRU, memory forms of XRSTOR and XRSTORS, and Arm writes to POR_EL0. It checks x86 at every byte offset. The compiler's separately built switch is the only allowed instruction site. There is no descriptor exemption. The supported archive format is ordinary GNU ar with little-endian ELF64 target objects. Thin archives, LTO and uninspectable code are refused.
* Both compiler implementations generate typed C gates using [one Linux runtime](../../packages/vesper-cli/data/bridge_linux.c). The C compiler handles integer, pointer, floating-point and stack arguments. The switch moves to a fresh 1 MiB guarded stack, restricts PKRU or POR_EL0, invokes the thunk, restores rights and switches back. Cleanup preserves the foreign error code.
* A standalone `ForeignObject` host must call `verify_artifact` on the actual link input and compile `isolation_source` alongside the object. Use the suffix `vesper.o` for the caller and `.bridge.<index>.a` for each verified archive. Supply `isolation::WRAP`, `-pthread` and the [GNU linker script](../../packages/vesper-cli/data/bridge_linux.ld) with `-T`, as in the [host test](../../tests/ffi_lowering.rs). Both executable linkers do this automatically.
* A constructor reserves three process-wide protection keys before worker creation. The unkeyed domain stays accessible. The optional `vesper_bridge_pkru_revoke_<Library>` mask uses PKRU's two-bit convention on both architectures to revoke additional host pages. A mask touching key zero or the reserved foreign key traps. The gate requires the CPU feature, kernel support, free keys and access to `/proc/self/smaps`. An isolated call cannot fall back to the direct tier. Evaluation, JIT and standalone library export decline isolated calls.

### The three domains

| Domain | Contents and access |
| --- | --- |
| Vesper | The caller's and linked Vesper dependencies' writable data, the main stack, stacks started with the wrapped pthread API, the active fiber mapping below TLS and the host allocator's mappings. The switch disables both read and write access to the host key. |
| Shared | The argument frame and explicit loans. A complete registered allocation keeps its address. A read-only loan uses a key with writes disabled in the guest. Concurrent readers share that restriction until the final return. A writable loan requires exclusive access. Only dedicated external pages can also be lent directly. |
| Foreign | The verified archives' writable data, the foreign allocator's mappings and each guarded call stack. Host code cannot access the foreign key. The switch enables it only for the call. |

The link wraps `malloc`, `calloc`, `realloc`, `free`, `aligned_alloc`, `posix_memalign` and `pthread_create`. The two heaps keep separate lists. Each allocation occupies its own pages and keeps metadata on a separate page under the owner's key. This allows whole-allocation lending without exposing an adjacent object. Stack arguments and partial or unregistered sub-page loans use copies. Only writable copies go back. External whole-page read-only loans use temporary page permissions that affect the process. Re-entry traps and a guest cannot start a worker through the wrapped API. Isolated callbacks, variadic calls, mapped handles, pinned arguments and C string arguments remain unsupported.

## Evidence and remaining work

The host's `pkey_alloc` was unavailable. Native tests exercised the direct calls, target lowering, build and inspection refusals, and failure to enter an isolated call on that host.

* With GCC 14.2, QEMU 10.0.13 TCG and a Linux 6.12.117 x86-64 guest, the executable returned success. A separate stack probe confirmed the pivot, mutable copy-back and exact rights restoration. The C host caught protection-key faults for writes to a tagged host page, the old stack and a read-only loan. The invalid mask trapped. A pthread probe passed a whole page at its original address and wrote to it again after return. The five `vesper-ffi` isolation tests exercised the guest's emulated PKU.
* AArch64 GCC 14.2 compiled the generated gates and host fixture. Disassembly showed POR_EL0 reads, writes and ISB. In a QEMU AArch64 Linux 6.12.117 guest all 60 mask conversions matched the expected R/X/W permissions for the four bit patterns on keys 1 through 15. The guest reported no `HWCAP2_POE`. Both the stack probe and the Stage 2 gate printed the hardware-domain error and trapped before entry. Physical PKU and successful POE execution remain unverified.
* Wasmtime 51.0.1 ran the repository's pinned seed, then Stage A, then Stage B. Stages B and C were byte-identical, with SHA-256 `b48d7404f384c40e68b961b7e1f0e8b1601d8d4ef1cc53862171b52b193a4857`. The resulting compiler built the executable builder and the CLI Wasm component. The builder and Wasm CLI emitted identical x86-64 objects for Edges. The linked object passed in the guest. The AArch64 build reached the expected missing-POE trap. The Wasm CLI refused newly pinned archives containing unused WRPKRU and MSR POR_EL0 members on their respective targets. WASI cannot start the C linker.
* `vesper-link-record` captured the Rust compiler's objects for both Linux targets. The repository's [ELF comparison](../../crates/vesper-port-harness/src/stage2/elf_compare.rs) found zero discrepancies in code and relocations against the Stage 2 objects. Rust emits a text section per function and Stage 2 places the functions in one text section.
* The [three-domain probe](../../tests/fixtures/ffi_lowering/domains.c) exercised concurrent read-only borrowers, exclusive in-place mutation, restoration, nested-call refusal and cross-thread stack denial in the x86 guest. Separate children faulted on reads of host heap and global data, writes to the foreign heap and globals from the host, and a write through a registered read-only loan. An attempted read of a returned loan from a subsequent foreign call also faulted.

### Self-hosted native CLI

The native Stage 2 build completed on the 16 GiB VM. The build used the repo's original Git LFS seed (`b9e69f7a5f9290d1a1b1ccc3fd747c57a0c8349ccf0caa2dc03e35045e2ed2d3`), Wasmtime 51.0.1 with the 262,144-page heap, WAC 0.8.1, the Cranelift component built for wasm32-wasip2 and the native `vesper-cranelift-sys` archive. I ran the repository's `vesper-port-build --stage2-exe` driver directly with these inputs. The equivalent Bazel target is `//:vesper_shipped_stage2`. The local compiler snapshot predates a lint-only pair of parentheses around a bitwise operation in the scalar emitter.

The resulting native CLI built the direct and isolated Edges programs for both architectures. The x86-64 direct program ran locally. The isolated one refused entry on the VM and passed in the PKU guest. The native CLI cross-linked both AArch64 programs with GCC 14.2 and the Debian arm64 runtime libraries. In the Arm guest the direct program passed and the isolated one rejected the missing hardware. The native CLI refused the missing archive, wrong digest and repinned forbidden members before producing a binary. Its recorded objects matched the executable builder's bytes on both targets.

Local build products are in `target/bridge-611/`, outside version control. From the workspace root, `target/bridge-611/vesper build target/bridge-611/examples/isolated --link-search target/bridge-611/examples/isolated -o target/bridge-611/isolated --simple` rebuilds the isolated x86-64 example. The corresponding direct package is under `examples/direct` in the same directory. The `evidence` directory includes the bootstrap outputs, guest logs, recorded objects, comparison results and a checksum list for `sha256sum -c target/bridge-611/evidence/SHA256SUMS`.

### Reproducing the hardware checks

On Linux with `cc`, `ar`, a GNU-compatible linker and protection keys enabled, run `env VESPER_REQUIRE_BRIDGE_HARDWARE=1 cargo +1.100.0 test --locked -p vesper --test ffi_lowering -- --nocapture`. The variable turns missing hardware into a test failure. Without the variable an unsupported host still checks section placement and refusal before calling C. The strict probe failed as expected on the local VM. Run the strict command on both x86-64 and AArch64. Record CPU and kernel versions with each result.

The [probe](../../tests/fixtures/ffi_lowering/domains.c) times 10,000 ordered permission writes and 10,000 empty round trips on an already mapped stack. It also measures 128 complete calls each for a registered 4 KiB buffer and a stack copy. It checks pointer identity on every call. This compares the two whole paths, including page management.

| Measurement | QEMU TCG x86-64 sample |
| --- | ---: |
| One ordered permission write | 1,253.7 ns |
| Stack switch, empty call and return | 4,912.9 ns |
| Registered buffer, same pointer | 308,614.2 ns |
| Copied stack buffer | 328,823.7 ns |

These are emulator timings. Physical x86-64 PKRU, Arm POE, and the manuscript's 1.5 ns target remain open. No physical machine exposing those features was available.

### Local checks

| Check | Result |
| --- | --- |
| `cargo +1.100.0 test --locked -p vesper-ffi` | 83 tests passed on the host, including the unavailable-hardware path. |
| `cargo +1.100.0 test --locked -p vesper --lib ffi_lowering::` | 3 unit tests passed. |
| `cargo +1.100.0 test --locked -p vesper` with the `ffi_affine_drops`, `ffi_callbacks`, `ffi_floats`, `ffi_handles`, `ffi_lowering`, `ffi_runtime_imports` and `ffi_threads` targets | 47 passed. One timing test was ignored. |
| `native_export_v2`, `vsys_package_imports`, `vsys_packages`, `vsys_variadic`, `vsys_cstr_list` and `vsys_cstr_result` | 31 passed. |
| `self_host_ffi_drops` and `self_host_ffi_lowering` | Drop comparisons passed. All 565 plan cases and 72 CPU symbol and target pairs agreed. |
| `self_host_ffi_lowering_rewrite` | 5 passed, 2 timing tests ignored. Zero differences on 246 FFI cases, 20 drop cases, 32 buffer checks and 4,365 repository files (13,164,109 lines on the final rerun). Both implementations reject callbacks that name a local binding or return an unsupported pointer type. |
| `vesper check` | Passed for the lowering, FFI emitter, scalar code generator, scalar emitter and evaluator packages. The release Rust compiler also checked `@vesper/export-build`. The self-hosted CLI declined that standalone check under #2922 and compiled it as part of the full CLI dependency graph. |
| Stage 2 `vesper lint <file> --json` | 12 package sources with zero findings, all syntax-only. The existing `tests/` exclusion covers the two `.vsys`-dependent fixtures, which were exercised as programs. |
| `vesper fmt --check`, `rustfmt +1.100.0 --edition 2024 --check`, `cargo +1.100.0 fmt --all -- --check` | Passed. |
| `cargo +1.100.0 clippy --locked -p vesper --lib --bin vesper --test ffi_lowering -p vesper-ffi -- -D warnings` | Passed. Cargo separately warns about the workspace's unused `crossbeam-deque` entry. |
| Strict Clippy for `vesper-ffi --all-targets` and `vesper --test self_host_ffi_lowering_rewrite` | Passed. |
| `aspect ci check-automation-policy -- --base origin/main` and `aspect maintenance bazel` checks for `sync-build-files` and `sync-loom-files` | Passed. The policy check also passed with an explicit snapshot of the working changes as its head. |

### Scope

This is fault containment for the linked program. The foreign domain is shared by isolated libraries in one executable. Runtime bookkeeping, TLS, the C library's internal allocations, read-only literals, custom allocators, independently created mappings and threads started outside the wrapped interface do not automatically become private. Callers must respect borrow lifetimes and return normally. Use an unkeyed alternate signal stack for a host fault handler. Inspection cannot enforce control-flow integrity or constrain syscalls, signals, dependencies or hostile native code. No general zero-copy or physical latency guarantee is established. The entire workspace suite was not run.
