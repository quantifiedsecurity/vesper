# Anvil integration tests

The native Stage 2 CLI finds `vesper-anvil` beside `vesper` or on `PATH`.
The shipped Bazel tools include it. For a local build, use
`vesper build packages/vesper-anvil/runner -o /absolute/bin/vesper-anvil`.

| Command | Selection |
| --- | --- |
| `vesper test PROJECT` | Package tests, then consumer suites when the project has `tests/` and Anvil configuration |
| `vesper test --integration PROJECT` | Consumer suites only, including projects without a configuration file |
| `vesper test --integration --require-all-capabilities PROJECT` | Consumer suites, with unavailable capabilities treated as failures |
| `vesper test PROJECT --filter NAME` | Filtered unit tests |

Both integration forms accept `--engines unit` or `--engines all`. The short
form `vesper test --require-all-capabilities PROJECT` also selects strict
integration. Unit-specific options such as `--json`, `--fuel` and `--no-cache`
stay with the test engine. Anvil uses that path to test staged packages
without recursively discovering consumers. The CLI forwards the running
compiler to the companion and propagates its status, including local skips
(77). Consumers must be supported by the selected compiler's test engine.

Use either `tests/Anvil.toml` or root test tables in `Loom.toml`.
Anvil recognizes `dev-dependencies`, `test-sandbox`, `test-containers` and
`test-artifacts`. A consumer imports only the production package's public API.
Set `ANVIL_JUNIT` to retain case results and `ANVIL_CONTAINER_LOG` for
failure diagnostics.

## Snapshot-forked containers on Linux

The `aether_microvm` provider uses a Firecracker-compatible KVM monitor with
the Full snapshot API and the private, copy-on-write File memory backend.
It needs an explicit host configuration. Use an actual image digest from
the local OCI layout in place of the placeholder below.

```toml
[test-sandbox]
network_policy = "hermetic_netns"

[test-containers.db]
backend_preference = ["aether_microvm"]
reuse_scope = "aether_snapshot_fork"
oci_image = "registry.example.org/db@sha256:<64 lowercase hex digits>"
memory_limit_mib = 1024
expose_ports = [{ name = "sql", container_port = 5432 }]
readiness_probe = { kind = "tcp_banner", port = "sql", timeout_ms = 30000 }
```

All services must admit the same backend. The snapshot scope requires an
actual fork even when other backends are listed. A preference with a
compatible reuse scope can fall back before startup. Once capture starts,
a failed capture or restore fails the run. Each service needs a distinct
TCP port. CPU quotas and mutation mode are unsupported on this provider.

Supply absolute paths for these host settings.

| Variable | Resource |
| --- | --- |
| `ANVIL_AETHER_VMM` | Trusted Firecracker executable with `--api-sock`, `/snapshot/create` and `/snapshot/load` |
| `ANVIL_AETHER_KERNEL` | Matching Linux guest kernel image |
| `ANVIL_AETHER_INITRD` | Trusted initramfs described below |
| `ANVIL_OCI_LAYOUT` | Local layout containing the pinned manifest, config and layer blobs |
| `ANVIL_NETNS` | Executable built from `packages/vesper-anvil/runner/netns` |
| `ANVIL_POD_RUNNER` | Executable built from `packages/vesper-anvil/runner/pod` |
| `ANVIL_TCP_PROBE` | Executable built from `packages/vesper-anvil/containers/tcp-probe` |

The non-root host user needs access to KVM and TUN, unprivileged user,
PID and network namespaces, Bubblewrap, iproute2, util-linux, sysctl,
iptables with NAT, GNU tar and curl with Unix socket support. Run
`vesper-anvil --prewarm PROJECT` to verify local image pins without KVM.

### Guest image

Build the initramfs for the host architecture. The repository supplies
the guest entry points as Vesper sources. The kernel, monitor, userland
and assembled initramfs are operator inputs. The kernel needs initramfs,
devtmpfs, procfs, sysfs, cgroup v2 memory accounting, namespaces, virtio
MMIO block and network drivers, IPv4 NAT, and VM generation ID support.
Include the required drivers in the kernel.

| Guest path | Contents |
| --- | --- |
| `/init` | The same netns executable, as a regular executable at this path |
| `/usr/bin/vesper-anvil-pod`, `/usr/bin/vesper-anvil-tcp-probe` | The matching supervisor and probe |
| `/usr/bin` | `bwrap`, `umoci`, `mount`, `setpriv`, `chown`, `tar`, `sleep` |
| `/usr/sbin` | `ip`, `sysctl`, `iptables` and its NAT extensions |
| `/dev`, `/proc`, `/sys`, `/run`, `/tmp`, `/etc` | Mount points, writable scratch, console device and userland configuration |

Include the dynamic loader and libraries for all binaries. Size the guest
for the initramfs, image expansion, service memory and kernel overhead.
The VM receives the sum of the declared service memory limits. Guest PID 1
configures a single private link and delegates cgroup control, then extracts
the read-only `/dev/vda` tar archive and runs the supervisor as UID 1000.
The guest rechecks the pins and runs the OCI services in rootless bundles.
The guest has no default route. A test connects to the usual loopback port.
Services should complete any seeding before signaling readiness. Use
test-only credentials and fork-safe services that handle duplicated state,
clocks and entropy after a VM restore.

### Lifetime and verification

Anvil validates consumers, captures one ready VM, stops it, then restores
one VM per fresh case in a new PID and network namespace. RAM is named by
its BLAKE3 digest. The parent retains the digests of RAM, machine state and
the read-only disk, and verifies all three before each restore. Artifacts
live in a private, leased workspace for one invocation. A restore rechecks
readiness, runs exactly one selected case and stops the monitor. Normal
cleanup removes the workspace. The native reclaimer can retry abandoned
workspaces. There is no cross-run snapshot reuse or reset latency guarantee.
When the monotonic clock is available, each successful restore reports
`Anvil Aether reset_ms=…` on stderr. Timing starts before digest verification
and ends after the monitor loads the snapshot and all services pass readiness.
It excludes namespace setup, seed capture, test execution and teardown.

- `aspect ci tests anvil-stage2` exercises the shipped CLI, Anvil companion
  and resolver. It compares actual lock bytes and `vesper graph` projections
  before and after test metadata edits and checks a production ceiling violation.
- `aspect ci tests anvil-aether` checks image pins and reclamation without
  KVM. Its native Unix socket fixture records the actual monitor requests,
  writes sparse test RAM and exercises capture, restore, failed readiness,
  altered state, child exit status and monitor cleanup. To also run the
  hardware regression, set all three Aether host inputs and
  `ANVIL_BUSYBOX_STATIC` to a static BusyBox with CGI-enabled httpd and wget.
  Rebuild the initramfs with the current guest binaries first. The fixture
  uses `ldd` and GNU `cp` to package a native CGI program. In each restored
  case, both services must start with no marker on their private tmpfs,
  write one on the first request and return its contents on the second.
- `aspect ci tests anvil` runs the wider regression. With `ANVIL_BUSYBOX_STATIC`,
  the native OCI prerequisites and the three Aether host inputs configured,
  it also requires two successful restores on KVM.

## Proof boundaries

`aspect ci verify-anvil-loom-test-table` extracts the production decoder's
test-table predicate and the solver's missing-capability predicate. Lean
checks the linked entry walk, UTF-8 key lookup, root schema, JSON defaults,
propagation over active dependency edges and equality of published bits
when two work queues drain. The model proves that a finite capability
matrix admits a completed run and that an empty queue has no outstanding
propagation. Entry offsets can differ between the two documents. Parsing
must succeed and the trees must be related by the specified test-only
edits. The byte parser, nested value decoder, feature resolver and the
implementation of the queue in mutable arrays remain outside the proof.
Decoder tests exercise real TOML input, including dotted keys, inline
tables and malformed fields.

`aspect ci verify-anvil-service-gate` checks the service policy and extracts
the owner, recovery and release decisions. The lease proofs distinguish
PID reuse from a live owner, preserve unknown owners and account for failed
cleanup on both normal return and abort. Zero pending leases requires
successful releases or successful retries. Kernel process observations,
filesystem locks and acknowledgements from the host runtime are trusted.

The separate `CapabilityBytes.lean` suite uses nested slices that the
Stage 2 ownership checker declines, so the shipped compiler cannot run it.
Run it with `aspect ci verify-anvil-capability-bytes -- --compiler COMPILER`
and a compiler that accepts them.
