# Aether Linux KVM host

`@vesper/aether-kvm` runs on Linux x86-64. It uses the `Ffi[KvmHost]`
capability and the Linux ABI in `sys/kvm_host.vsys`. The procfs probes also
use `Ffi[StdFs]`. Import it from a sibling package with this Loom dependency.

```toml
[dependencies]
"@vesper/aether-kvm" = { version = "^0.1", path = "../vesper-aether-kvm" }
```

## Guest lifecycle

`probe_kvm()` returns `Result[KvmHostLimits, KvmError]`. A successful
probe reports the number of memory slots, read-only memory support and
the conservative guest physical address width. It creates no VM.
An unsupported API version stops the probe before extension queries.
A nonpositive extension result, including an ioctl error, counts as
absent. A nonpositive slot count uses the 32-slot legacy limit.
Read-only support requires a positive result, so the protected data guest
refuses to run without it.

`run_port_write_guest(value: u8)` boots a one-vCPU real-mode guest with
a read-only data page. `run_pvh_guest()` boots the built-in Xen PVH ELF
in 2 MiB of guest RAM. `run_block_guest(replay: bool)` uses a PVH guest
that issues reads, a write and a flush to a two-sector VirtIO disk. Pass
`false` for live KVM or `true` to replay its straight-line instructions
from the loaded guest RAM. Each returns `Result[GuestRun, KvmError]`.
For example:

```vesper
use @vesper/aether-kvm::{GuestRun, KvmError, run_port_write_guest};

pub fn write_byte(value: u8) -> Result[GuestRun, KvmError] eff [Ffi[KvmHost]] {
    run_port_write_guest(value)
}
```

Each run checks its memory-slot plan before creating the VM. It closes
the run mapping, vCPU, VM, guest mappings and KVM descriptor before
returning. After creating the VM the host queries the run mapping size
on the KVM descriptor. A failed ioctl or a mapping shorter than the
48-byte exit header closes the VM before any memory registration.
`GuestRun` contains `limits`, `regions`, `exits`, `port` and
`port_bytes`. The regions describe the plan used for that run. Their
userspace addresses are historical values and must never be dereferenced.
The exit count includes interrupted calls and HLT.

`KvmError::HostUnavailable` carries a `Refusal` for an absent device,
open failure with errno, unsupported API, insufficient slots, missing
read-only support or unavailable run mapping. Other failures include
slot-plan errors, operations and their errno, unexpected exit reasons,
exit-budget exhaustion, loading failures, unavailable snapshot support
and replay mismatches. See [error.ves](src/error.ves) for the variants.

A run-size query failure reports `Operation::GetRunSize` and a failed
vCPU mapping reports `Operation::MapCpu`.

## Caller-supplied guests

`run_image(options, in elf, in cmdline, in hotset, sink disk)` returns
the same typed result. Pass a trusted PVH ELF, its command line and
optional AHS1 hot set as byte slices and the initial disk contents as a
`ChunkSeq[u8]`. Empty hot set and disk arguments use the default prefetch
and omit the block device. Set these fields on `BootOptions`.

| Field | Meaning |
| --- | --- |
| `capacity` | RAM bytes, aligned to 4 KiB, at most 1 GiB |
| `shared` | Create a private mapping of a sealed memfd |
| `irq` | Deliver userspace interrupts for VirtIO devices |
| `huge` | Require 2 MiB huge pages on a shared direct mapping |
| `fault_mode` | `Restore::Direct`, `Restore::Minor` or `Restore::Missing` |

Minor and missing fault modes require a shared 4 KiB mapping.
`run_image` finishes every user-mode fault before entering KVM.
`run_demand_image` takes the same arguments and keeps the helper
running from registration through KVM teardown. Choose `Restore::Minor`
or `Restore::Missing`. The helper uses a userfaultfd capable of handling
kernel-originated faults. The call returns `KvmError::RestoreUnavailable`
if the host denies that capability. Both modes fork the helper before
opening KVM. Call them from a single-threaded process. Closing a control
pipe stops the helper, and the caller checks its status before returning
the guest result.

`replay_demand(mode)` exercises PVH boot, console, block and network
ioctl replay with the same helper and live user-mode faults. It returns
0 on success, 77 for unavailable restore support or 1 on failure.

Use `run_threaded_image` from a library or a process with other threads.
It accepts the same device options as `run_configured_image`. The
backing selects direct or demand restore. No fork occurs on this path.
The reader starts after registration and prefetch, before guest setup.
It continues MINOR faults in place or resolves MISSING faults against
the contiguous private snapshot. The host closes the VM and vCPU,
signals the eventfd, joins the reader and then releases both mappings.
If joining itself fails, the call fails and leaves the reader's mappings
and descriptors live to avoid releasing memory it may still use.
`replay_threaded_demand` exercises the same device replay with a
user-mode reader. Both replay variants require cold faults on a nonempty
proper subset of the image.
`replay_threaded_record` returns the fault record from this replay.
The page order is the same for MINOR and MISSING and excludes the
prefetched page.

Use an external timeout for guest execution because the exit budget
only counts returned calls.
By default the disk, network and socket backends run in memory.
The guest output combines writes to port 0x10 and VirtIO console data.

Use `run_configured_image(options, devices, demand, in elf, in cmdline,
in hotset, sink disk)` to set device options. Start with
`let mut devices = default_devices();`. A mounted disk supports one
through eight request queues (`devices.disk_queues`) with up to 256
descriptors each. The typed API accepts an image up to 256 MiB. The CLI
retains its 64 MiB input limit. Set `devices.disk_read_only` to reject
writes. Use `devices.disk_id = disk_id(in name);` for an application ID.
GET_ID returns the first 20 bytes, zero-padded for shorter names.
The default remains one writable queue. A guest must negotiate
`VIRTIO_BLK_F_MQ` before kicking a nonzero queue. Both split and packed
completions update the selected queue's counter. Passing a nondefault
disk configuration without an image returns `KvmError::LoadFailed`
before KVM opens. Set `demand` to select the same restore behavior as
`run_demand_image`.

The `devices.network` field contains a `NetworkOptions` value. Set its
six-byte `mac`, `mtu` from 68 through 9000, and `pairs` from 1 through 8.
The default is 02:00:00:00:00:01, 1500 and one pair. Each pair has
its own RX backlog. With multiple pairs the driver can negotiate
`CTRL_VQ` and `MQ`, then send a control command to enable additional
pairs. Shrinking the count discards queued frames on disabled pairs.
A TX kick services only the associated RX queue. The default
`NetworkBackend::Loopback` loops frames back within that pair.

To exchange Ethernet frames with a local peer, set the backend before
calling `run_configured_image`. For example, a single queue pair can use
one end of a connected Linux `AF_UNIX`, `SOCK_DGRAM` socket pair.

```vesper
let mut devices = default_devices();
devices.network.backend = NetworkBackend::LocalFrames([fd, -1, -1, -1, -1, -1, -1, -1]);
```

The first `pairs` entries identify the sockets in queue order. The host
checks that each is connected and rejects repeated descriptor numbers,
streams and nonlocal peers before loading the guest. The caller owns
the descriptors, must keep them open and must reserve them for the
host until the run returns. Each datagram carries one Ethernet frame
without the VirtIO header. No interface or listener is created.

The host polls active, ready receive queues before interrupt delivery
at each console, MMIO or interrupt-window exit. A datagram cannot wake
a running vCPU. Each poll reads at most 256 datagrams per pair and
stops at a full backlog. The host discards truncated and undersized
packets. A nonblocking send failure increments `network_delivery_errors`.
A permanent socket failure takes the network device offline for the
rest of the run and raises a configuration-change interrupt.

Set `devices.vsock` to a `SocketOptions` value to select the guest CID
and local echo listeners. The default CID is 3 and valid CIDs run from 3
through 4,294,967,294. The `stream_port` and `packet_port` fields each
take an `Option[u32]`. Port 7 handles streams and port 8 handles sequenced
packets by default. Use `Option::None` to disable either listener. Two
enabled listeners cannot share a port. The device rejects invalid
options before the host allocates memory for the guest.

For host-initiated connections, set `devices.vsock.control` to
`Option::Some(fd)`. Use a dedicated connected Linux `AF_UNIX`,
`SOCK_DGRAM` descriptor distinct from the network sockets. The caller
owns this descriptor and must keep it open throughout the run. The
default is `Option::None`. The host takes one command per vCPU exit
when the RX or event queue is ready. A command cannot wake KVM_RUN.

Send one of these little-endian records per datagram from the peer.

| Record | Operation |
| --- | --- |
| 44-byte VirtIO vsock header with REQUEST and zero flags | Initiate a stream or a negotiated sequenced-packet connection |
| 44-byte header with SHUTDOWN and both shutdown flags | Shut down an existing connection of the specified type |
| Four-byte TRANSPORT_RESET event with value zero | Clear connections and pending replies and signal the event queue |

Set the header source CID to 2 and destination CID to the configured
guest CID. Use the host and guest ports as source and destination.
Leave length, buffer allocation and forwarding count zero. The model
owns credit accounting. The host rejects malformed or truncated records,
unsupported types, duplicate requests and commands for a full outbox.
The local control channel carries no guest data. The echo service
continues to handle guest payloads.

On an orderly halt, all three entry points return `GuestRun.devices` as
`Option::Some(DeviceReport)`. The built-in port and PVH probes return
`Option::None` because they use no MMIO backends. The report owns the
following values after guest RAM has been released.

| Field | Contents |
| --- | --- |
| `disk` | Final working image including writes since the last FLUSH |
| `flushed` | Contents at the last FLUSH, or the original image before the first FLUSH |
| `block`, `network`, `vsock` | Device counters from the shared VirtIO models |
| `network_delivery_errors` | Accepted transmissions that failed to reach the local socket |
| `vsock_commands`, `vsock_rejected` | Accepted local controls and rejected records. A permanent read error counts as one rejection and disables polling. |
| `console_bus`, `block_bus`, `network_bus`, `vsock_bus` | MMIO notifications, captured and completed chains, interrupt and feature counters |

Both images are empty when no disk was attached. The block backend
takes ownership of the input buffer and makes one copy for the flush
boundary. Pass either returned buffer into the next `run_image` call to
reuse that state. A FLUSH never writes a host file.

`dump_image(options, in elf, in cmdline, in hotset)` streams initialized
RAM to stdout without opening KVM. Its process status is 0 on success,
77 when the requested memory backend is unavailable and 1 on failure.

## Userfaultfd recording

Use `record_image(options, in elf, in cmdline, in hotset, in touches, repeat_prefetch)`
to compare demand faults against expected page accesses before entering
KVM. Set `shared` and choose `Restore::Minor` or `Restore::Missing`.
Pass a slice of up to 1,048,576 page indices (`u64`). They may arrive
out of order and repeat. An empty hot set argument starts cold here.
An empty touch list performs only prefetch. To measure already-present
pages, set `repeat_prefetch` to true. The host primes the mapping with
the same hot set and reports counters from the second pass.

The result is `Result[FaultRecord, KvmError]`. Its `prefetch` and `served`
fields hold separate `UffdStats` for those phases. The `order` field
contains the page index of each kernel fault as observed by the helper.
It records one word per distinct cold page in a shared anonymous
mapping. The parent checks each entry against the first-touch order
after `waitpid` succeeds. An incomplete record or out-of-bounds page
fails the call. A session with no cold accesses needs no fault helper.

`record_concurrent(options, in elf, in cmdline, in hotset, in touches)`
returns the same record type. Four pthread workers visit the same touch
list with staggered starting indices. The parent creates them after
forking the fault helper and opens an eventfd semaphore once the group
is ready. All workers join before the parent releases their context or
the guest mapping. Faults can arrive in any order. The parent checks
that every requested cold page appears once plus any reported races.

## Validation

The [runner](../vesper-aether-kvm-check/README.md) uses these APIs for real hardware. Its
`--replay-host` queries call `replay_probe`, `replay_port_write_guest`
and `replay_pvh_guest` to exercise the same setup, exit handling and
teardown on deterministic ioctl replies. `smoke()` also checks refusal
paths, typed errors, device interactions and resource release order.
Run `vesper test packages/vesper-aether-kvm` for the pure tests.

## Linux memory probes

`probe_userfaultfd()` reads the unprivileged-userfaultfd sysctl and
effective CAP_SYS_PTRACE flag. It opens a userfaultfd, negotiates
UFFDIO_API, checks REGISTER and UNREGISTER support and closes the file.
The returned `UffdProbe` includes a typed route or the kernel refusal.
`free_huge_pages()` reads HugePages_Free from /proc/meminfo. An
unreadable field is distinct from a pool containing zero free pages.

`frame_number(address)` reads the current process’s pagemap entry for the
containing 4 KiB page. It returns `None` for absent pages, an unreadable
pagemap or a kernel-masked frame number. Comparing it before and after a
private write shows whether two mappings share the page.

`ready_uffd(features, kernel_faults)` returns an open descriptor on
success. The caller must close it. It tries userfaultfd(2), retries
with UFFD_USER_MODE_ONLY for user-mode sessions and finally tries
USERFAULTFD_IOC_NEW on /dev/userfaultfd. The system call number follows
the running architecture, x86-64 or AArch64. Kernel-mode sessions skip the
user-only route. Feature negotiation distinguishes missing minor-fault
support for shmem and hugetlbfs.

`register_memory(capacity, backing, kind)` sets up user-mode faults.
Pass `LazyAnonymous` with descriptor -1 for MISSING, `LazyCopy` with
a shmem snapshot for 4 KiB MINOR or `PrivateCopy` with a hugetlbfs
snapshot for 2 MiB MINOR. It checks the capacity and mapping kind before
opening a userfaultfd, then negotiates features, maps the memory and
registers the range. Failed setup releases any new mapping and descriptor.
The backing descriptor remains the caller’s. On success, finish all
fault handling and touches before calling `release_memory(sink region)`.

## Sealed snapshots

`snapshot_allocate(capacity, huge)` creates a snapshot memfd,
sizes it to the requested byte count and preallocates every page so
first access can generate a MINOR fault. Capacity must be a multiple
of 4 KiB, or 2 MiB for huge pages, up to 1 GiB. The caller owns the
descriptor on success. After filling the file and removing writable
shared mappings, call `snapshot_seal(fd)` to apply and verify the four
seals, or `snapshot_seals(fd)` to query them. Errors identify the
operation and errno.

For an immutable resident source, `snapshot_resident` takes one borrowed
address per page. The host allocates the ordinary memfd, writes nonzero entries directly
from their source pages, then applies and verifies the seals. A zero
address leaves the corresponding preallocated page zeroed. The host
closes the new descriptor on any write or seal error.

[`@vesper/aether-mapped`](../vesper-aether-mapped/src/lib.ves) seals a
frozen snapshot this way and maps it into each clone. A preferred
huge-page allocation is populated through a writable shared mapping,
dropped before sealing. If the allocation falls back to ordinary pages,
the host uses the page writer. Mapped clones require reseeding before
serving.

`snapshot_preferred` chooses huge pages only for an aligned capacity.
A huge-page creation or allocation refusal retries on ordinary shmem
before the first page-source callback. Truncation, population and sealing
failures propagate. `snapshot_try_write` probes an already sealed file
with a one-byte write and reports its errno.

`snapshot_write_page` and `snapshot_read_page` use a whole 4 KiB
slice and a page index. Both retry interrupted and short transfers at
the next byte of the same page. Huge-page snapshots use a shared writable
mapping because hugetlbfs does not support write(2). `snapshot_copy_page`
checks the source length and the destination slot before copying. Linux
requires the writable mapping to be gone before the host can apply
F_SEAL_WRITE, so call `unmap_guest` first, also when the page source
fails.

`map_guest(fd, capacity, kind)` creates a fresh read/write mapping.
Use `GuestMapping::SharedWriter` before sealing and `PrivateCopy` for
a private snapshot. `LazyAnonymous` and `LazyCopy` defer reservations
for missing and minor faults on ordinary pages. Use `PrivateCopy` for
hugetlbfs to reserve copy-on-write pages up front. The caller must unmap
the returned address after the last access.

## Fault serving

The Vesper host checks that each range supports the required operations
and issues COPY, ZEROPAGE, CONTINUE, WAKE and UNREGISTER. It checks
the mapped byte count for each fault and prefetch run. COPY borrows the
source page or batch until the synchronous ioctl returns.

`resolve_page` serves one demand fault. Callers use its result to distinguish copies, zero fills, continuations and races.
When another resolver has already populated the page, the host wakes the
blocked waiter and preserves the existing bytes. To abandon a session,
call `cancel_faults`, which unregisters the range and wakes any remaining
MINOR waiters.

`stage_copy_page` prepares a contiguous COPY run of up to 512 pages.
Supply pages in order starting at position zero. An empty slice clears
that page in the reusable buffer. Only the final call returns the destination
and length to submit. Discard the incomplete batch if a page source fails.

`prefetch_range` tries the entire range first. On EEXIST or EAGAIN,
it retries one granule at a time, preserving already mapped pages.
The result counts newly populated 4 KiB pages and already present
granules. A repeated prefetch can therefore report zero new pages.
`prefetch_minor` accepts sorted page indices and validates the entire hot
set before issuing any operation. It widens each requested page to the
containing granule and coalesces adjacent or overlapping ranges.

`prefetch_resident` borrows the same source table as the MISSING
reader. It validates all hot indices, groups adjacent pages into
runs of at most 512 pages and stages COPY requests in a reusable
2 MiB mapping. Each zero page clears its slot before each request.
The host releases the temporary mapping on both success and failure.

`wait_faults` uses ppoll for both a forked helper and a server thread.
It waits for the helper’s pipe to close or the server’s
eventfd to become readable. Both paths handle pending faults before
stopping. `read_fault` checks the 32-byte Linux message, distinguishes
retryable reads and rejects unexpected events or a mismatched fault
mode. `fault_target` checks the serving budget before accepting an
address, rejects addresses outside the registered mapping, and returns
both the 4 KiB source index and the aligned 4 KiB or 2 MiB destination.

`next_fault(session, phase, served)` combines these steps for a nonblocking
userfaultfd and a stop eventfd. Begin with `FaultPhase::Waiting`. Each
`PendingPage` returns the page index, destination and the phase to pass
on the next call. A simultaneous stop moves the session to `Stopping`
until the last queued fault is delivered. An empty queue at shutdown
returns `Stopped` even when the budget has been exhausted.

`serve_minor` handles polling, draining, CONTINUE and wakeups for a
registered MINOR session. Pass a nonempty slice to record the source
page indices. `MorePages` fills that slice and returns the next phase
and the number of races in this batch. Increase the cumulative served
count by the slice length before calling again. `EndSession` returns
the final count and races for the last, possibly empty batch.
The synchronous batch API also serves as the oracle for synthetic
event and simultaneous-stop tests.

MINOR sessions and resident MISSING sessions run on a
[reader thread](src/reader.ves), started with `start_reader`.
Pass live userfaultfd and eventfd descriptors, both nonblocking.
MINOR takes a null table and a count of zero. For MISSING, pass a
table of 64-bit addresses with one entry per 4 KiB page. The thread
uses ZEROPAGE for a zero entry and COPY for a readable page address.
Keep the table and referenced pages immutable, and keep the mapping
and descriptors live until calling `join_reader` exactly once.
The callback uses wire records and scalar operations, which the compiler
can check for use on a fresh thread. It records page indices in private
4 KiB mappings, allocating another page only when the current one fills.
A failure unregisters the range and wakes blocked touchers before the
reader exits.

`join_reader` signals the stop descriptor and waits for the reader.
Call `collect_reader` once after joining to copy the order and release
the record pages. Pass an empty slice to discard the records. If
pthread_join fails, abort the process: the worker may still access the
mapping.

For sources with fallible or dynamic reads, including CAS pages
verified on access, start a MISSING session with `missing_begin`.
Pass the same session and
state to `serve_missing`, initially with no fill. A `NeedFill` result
returns the requested page index. The state retains the destination and
the poll or drain phase. Supply one `ZeroPage` or `CopyFrom` action. A
`Delivered` result updates the counters and releases the source buffer
before the next poll. Copies and zero fills racing with another resolver
wake the waiter and count as raced. The session rejects an unsolicited
fill and a second poll while a fill is pending. A terminal event or
resolution failure closes the state.

For dynamic fills the caller owns the page source and the serving thread.
`new_stop` creates the nonblocking eventfd, and `notify_stop` writes one
event counter to it, retrying on EINTR.

## Related packages

| Package | What it holds |
| --- | --- |
| [`aether-mapped`](../vesper-aether-mapped/src/lib.ves) | Seals a snapshot into a memfd and maps it into each clone, whose pages are served in place with `serve_minor`. |
| [`aether-lazy`](../vesper-aether-lazy/src/lib.ves) | Serves a region whose pages are produced on demand by a forked process that runs `serve_missing` against the caller's source. |
| [`aether-fork`](../vesper-aether-fork/src/lib.ves) | Fork epochs, nonces, snapshot images, clones and reseeding. |
| [`aether-cas`](../vesper-aether-cas/src/lib.ves) | Snapshot and hot-set persistence in the artifact store. |
| [`aether-snapshot`](../vesper-aether-snapshot/README.md) | Snapshot metadata, fault addresses and page mappings. |
| [`aether-artifact`](../vesper-aether-artifact/README.md) | Verified artifact page reads. |
| [`aether-hotset`](../vesper-aether-hotset/src/lib.ves) | Hot-set construction, fault recording and the AHS1 encoding. |
| [`aether-memory`](../vesper-aether-memory/src/lib.ves) | Guest RAM. |
| [`aether-devices`](../vesper-aether-devices/src/lib.ves) | VirtIO devices for caller-owned guests. |
| [`aether-entropy`](../vesper-aether-entropy/README.md) | Clone entropy on x86-64 and AArch64. |
| [`aether-seccomp`](../vesper-aether-seccomp/src/lib.ves) | The VMM seccomp profile on Linux: install it, and run work on a thread under it. |
| [`aether-whpx`](../vesper-aether-whpx/src/lib.ves) | The port-write guest on the Windows Hypervisor Platform. |

## Test coverage and known gaps

The [runner](../vesper-aether-kvm-check/README.md) replays its ioctl traces
without `/dev/kvm`, and [`tests/cli/aether-kvm`](../../tests/cli/aether-kvm/src/main.ves)
checks its PVH loads, hot set prefetch and fault records through its command
line. [`tests/executable`](../../tests/executable) holds the
`aether-*` checks that run on a live host, including user-mode fault
serving in `aether-lazy` and `aether-mapped`.
[`tests/goldens`](../../tests/goldens) replays recorded answers of the
device models, codecs, boot and snapshot metadata. A successful device
model comparison does not exercise the KVM run loop.

These need a live host.

- KVM guests, IRQ delivery and demand-paged boot need an accessible
  `/dev/kvm` on Linux x86-64.
- Block, network and vsock behaviour under a real guest driver is not
  covered.
- Kernel-originated guest faults need an unrestricted userfaultfd.
- 2 MiB faults need a reserved huge-page pool. Without one only the
  fallback and refusal paths run.
