# Aether Linux KVM host

`@vesper/aether-kvm` runs on Linux x86-64. It uses the `Ffi[KvmHost]`
capability and the Linux ABI in `kvm-linux.vsys`. The procfs probes also
use `Ffi[StdFs]`. Import it from a sibling package with this Loom dependency.

```toml
[dependencies]
"@vesper/aether-kvm" = { version = "^0.1", path = "../host" }
```

## Guest lifecycle

`probe_kvm()` returns `Result[KvmHostLimits, KvmError]`. A successful
probe reports the number of memory slots, read-only memory support and
the conservative guest physical address width. It creates no VM.
An unsupported API version stops the probe before extension queries.
The Vesper `capabilities` decoder matches `kvm-ioctls` for nonpositive
extension results, including ioctl errors. A nonpositive slot count
uses the 32-slot legacy limit. Read-only support requires a positive
result, so the protected data guest still refuses to run without it.
The ABI test issues extension queries against `/dev/null` to compare
the actual negative results through both decoders without creating a VM.

`run_port_write_guest(value: u8)` boots a one-vCPU real-mode guest with
a read-only data page. `run_pvh_guest()` boots the built-in Xen PVH ELF
in 2 MiB of guest RAM. `run_block_guest(replay: bool)` uses a PVH guest
that issues reads, a write and a flush to a two-sector VirtIO disk. Pass
`false` for live KVM or `true` to replay its straight-line instructions
from the loaded guest RAM. Each returns `Result[GuestRun, KvmError]`.
For example, this function runs the same guest as the Rust port test.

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

The Rust adapter returns `PlanError::TooManyRegions` for a slot limit
and preserves the `kvm-ioctls` operation names. That API reports a
run-size query failure under `KVM_CREATE_VM` and a failed vCPU mapping
under `KVM_CREATE_VCPU`. The Vesper API distinguishes those failures
with `Operation::GetRunSize` and `Operation::MapCpu`.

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
The test compares the page order for MINOR and MISSING and checks
that the reader excludes the prefetched page.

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

The [CLI](../kvm/README.md) uses these APIs for real hardware. Its
`--replay-host` queries call `replay_probe`, `replay_port_write_guest`
and `replay_pvh_guest` to exercise the same setup, exit handling and
teardown on deterministic ioctl replies. `smoke()` also checks refusal
paths, typed errors, device interactions and resource release order.
Run `vesper test crates/vesper-aether/vesper/host` for the pure tests.

## Linux memory probes

`probe_userfaultfd()` reads the unprivileged-userfaultfd sysctl and
effective CAP_SYS_PTRACE flag. It opens a userfaultfd, negotiates
UFFDIO_API, checks REGISTER and UNREGISTER support and closes the file.
The returned `UffdProbe` includes a typed route or the kernel refusal.
`free_huge_pages()` reads HugePages_Free from /proc/meminfo. An
unreadable field is distinct from a pool containing zero free pages.

`frame_number(address)` reads the current process’s pagemap entry for the
containing 4 KiB page. It returns `None` for absent pages, an unreadable
pagemap or a kernel-masked frame number. The Rust adapter uses this
observation to compare shared pages before and after a private write.

`ready_uffd(features, kernel_faults)` returns an open descriptor on
success. The caller must close it. It tries userfaultfd(2), retries
with UFFD_USER_MODE_ONLY for user-mode sessions and finally tries
USERFAULTFD_IOC_NEW on /dev/userfaultfd. Kernel-mode sessions skip the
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
operation and errno. The `vesper-port,uffd` adapter uses these calls
for `SealedMemfd`, with Rust retaining the page source.

For an immutable resident source, `SealedMemfd::from_source` calls
`snapshot_resident` with one borrowed address per page. The Vesper
host allocates the ordinary memfd, writes nonzero entries directly
from their source pages, then applies and verifies the seals. A zero
address leaves the corresponding preallocated page zeroed. The host
closes the new descriptor on any write or seal error.

`SealedSnapshot::seal` and `seal_preferring_huge` pass frozen
`SnapshotImage` pages to the same function. A preferred huge-page
allocation uses a writable shared mapping for population and drops
it before sealing. If the allocation falls back to ordinary pages,
the host uses the regular page writer. The frozen view is private
to sealing. Mapped clones still require reseeding before serving.

`snapshot_preferred` chooses huge pages only for an aligned capacity.
A huge-page creation or allocation refusal retries on ordinary shmem
before the first page-source callback. Truncation, population and sealing
failures propagate. `snapshot_try_write` probes an already sealed file
with a one-byte write and reports its errno.

`snapshot_write_page` and `snapshot_read_page` use a whole 4 KiB
slice and a page index. Both retry interrupted and short transfers at
the next byte of the same page. The Rust adapter uses them for ordinary
memfd population and sealed page reads. Huge-page snapshots use a shared
writable mapping because hugetlbfs does not support write(2).
`snapshot_copy_page` checks the source length and the destination slot
before copying. The Rust writer calls `unmap_guest` on drop, including
when the page source fails. Linux requires this mapping to be gone before
the host can apply F_SEAL_WRITE.

`map_guest(fd, capacity, kind)` creates a fresh read/write mapping.
Use `GuestMapping::SharedWriter` before sealing and `PrivateCopy` for
a private snapshot. `LazyAnonymous` and `LazyCopy` defer reservations
for missing and minor faults on ordinary pages. The Rust adapter
uses `PrivateCopy` for hugetlbfs to reserve copy-on-write pages
up front. The caller must unmap the returned address after the last
access. The Rust adapter does this on drop.

## Rust consumers

On Linux x86-64, selecting both Cargo features `kvm` and `vesper-port`
routes the existing `host::probe_kvm`, `host::run_port_write_guest` and
`host::run_pvh_guest` functions through the [native ABI](../kvm-abi/src/lib.ves).
With only `kvm`, Cargo uses the original Rust implementation. The ABI
is a separately built object. Bazel exposes it through
`//crates/vesper-aether:aether_kvm` on Linux x86-64.

The built-in guest functions accept caller-owned output slices.
They check capacities before boot and return counts, limits and typed
errors. The Rust adapter reconstructs a verified slot plan from the
returned regions. As in the Rust implementation, the addresses describe
the completed run and the mappings have already been released.

With the same features, `host::PvhBoot` accepts a trusted guest ELF,
command line, RAM size, backing and IRQ preference. Its `load` method
copies the complete initialized image into a caller buffer and returns
the entry address without opening KVM. The buffer size must equal
`ram_bytes`. Its `run` method boots with the default devices and no
disk image. It returns the verified plan, exit count and combined
test-port and console output. Use an external timeout for a live run.

Use `boot.run_configured(&devices, &mut disk, &mut flushed)` for a guest
with custom VirtIO devices. Start with `host::PvhDevices::default()` for
network loopback. To exchange frames with the host, supply one connected
Unix datagram socket per queue pair in `frames`. The optional vsock
`control` socket must be a separate connected Unix datagram socket.
Reserve each socket for the duration of the call. Rust borrows the
descriptors and Vesper checks their type and rejects repeated descriptor
numbers before starting the guest. The caller keeps ownership.

Pass two empty slices to omit the block device. Otherwise give `disk`
and `flushed` the same sector-aligned length up to 256 MiB. The guest
starts with the contents of `disk`. On a successful halt, `disk` holds
the final image and `flushed` holds the image at the last FLUSH, or the
initial contents if the guest never flushed. An empty `disk_id` selects
the default identifier. Longer identifiers use the first 20 bytes.

`boot.run_with_counters(&devices, &mut disk, &mut flushed)` returns a
`host::PvhReport` with the same guest result in `guest` and a snapshot
of the device and MMIO counters in `devices`. These include per-queue
block counts, frame delivery errors, accepted and rejected vsock controls
and interrupt counts. The snapshot owns its data after guest teardown.
The disk replay compares both complete images and all block and transport
counters with the Rust reference block device on the common ring driver.
The same test repeats the read-only and writable disk traces with a
threaded reader. It collects an initially cold page order, builds an
AHS1 hot set, then checks that a second replay has zero demand faults.
The test compares slot size, exit count, output bytes, device counters
and both disk images across direct, MINOR and MISSING runs. The page
faults are real Linux user-mode faults. The KVM exits are recorded.

Direct backings are `PvhBacking::Anonymous`, `PvhBacking::Sealed` and
`PvhBacking::RequireHuge`. Choose `PvhBacking::DemandMinor` or
`PvhBacking::DemandCopy` for 4 KiB faults served by the reader thread.
`load` copies the full image through a user-mode fault registration.
By default demand restore prefetches page zero. Pass a `hotset::HotSet`
to `boot.load_with_hotset(&set, &mut ram)` or
`boot.run_with_hotset(&set, &devices, &mut disk, &mut flushed)` to
override that selection. The set must match the number of 4 KiB pages
in the guest. An empty set leaves all pages cold. Full coverage avoids
starting a reader. The run returns a `PvhReport` with device counters.
Its `faults.prefetch` and `faults.served` count the two phases separately.
`fault_order` lists the 4 KiB pages in resolution order, including
races and excluding prefetched pages. Pass this list to
`HotSet::from_fault_order(page_count, &report.fault_order, limit)`
to select the first distinct cold pages for the next run. The order
comes from the joined reader. Direct runs return an empty list.

Guest runs require a userfaultfd that permits kernel-originated faults.
The host returns `PvhBootError::RestoreUnavailable` if the required fault
mode or huge-page allocation is unavailable. The single-threaded
[runner](../kvm/README.md) retains its fork-based helper.

Selecting `vesper-port,uffd` also routes `host::probe_userfaultfd`,
`host::free_huge_pages` and `LazyRegion` and `MinorRegion` setup through
Vesper. This path works without the `kvm` feature. Rust adopts the
registered mapping and userfaultfd on success. On drop, it calls
`unmap_guest` before closing the descriptor.

On this path `Toucher` passes the live mapping's address and byte length
to Vesper. The [ABI](../kvm-abi/src/lib.ves) checks the entire range before
any access, including page-index multiplication and address overflow. It
uses byte-wide acquire loads and release stores from
[libatomic](../kvm-abi/atomic-linux.vsys). A page read is a sequence of
atomic byte accesses. Concurrent writers can change later bytes during
the read. No Rust byte slice aliases the mapped memory. The Linux x86-64
host object links with `-latomic`, also when only `vesper-port,kvm` is
enabled. The standalone runner uses the original Linux host package.

The Vesper host checks that each range supports the required operations
and issues COPY, ZEROPAGE, CONTINUE, WAKE and UNREGISTER. It checks
the mapped byte count for each fault and prefetch run. COPY borrows the
Rust page or batch until the synchronous ioctl returns.

`resolve_page` serves one demand fault. The guest helper and Rust adapter
use its result to distinguish copies, zero fills, continuations and races.
When another resolver has already populated the page, the host wakes the
blocked waiter and preserves the existing bytes. On cancellation or a
panicking page source, the Rust session calls `cancel_faults` to unregister
the range and explicitly wake any remaining MINOR waiters.

`stage_copy_page` prepares a contiguous COPY run of up to 512 pages.
Supply pages in order starting at position zero. An empty slice clears
that page in the reusable buffer. Only the final call returns the destination
and length to submit. Discard the incomplete batch if a page source fails.

`prefetch_range` tries the entire range first. On EEXIST or EAGAIN,
it retries one granule at a time, preserving already mapped pages.
The result counts newly populated 4 KiB pages and already present
granules. A repeated prefetch can therefore report zero new pages.
Both the guest helper and the Rust adapter use this path.
`prefetch_minor` accepts sorted page indices and validates the entire hot
set before issuing any operation. It widens each requested page to the
containing granule and coalesces adjacent or overlapping ranges. The
Rust adapter supplies one batch of indices for the whole mapping.

`prefetch_resident` borrows the same source table as the MISSING
reader. It validates all hot indices, groups adjacent pages into
runs of at most 512 pages and stages COPY requests in a reusable
2 MiB mapping. Each zero page clears its slot before each request.
The host releases the temporary mapping on both success and failure.

`wait_faults` uses ppoll for both the guest helper and the Rust-owned
server thread. It waits for the helper’s pipe to close or the server’s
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

For `vesper-port,uffd`, `MinorRegion` and resident `LazyRegion` sources
start a [Vesper reader thread](src/reader.ves) with `start_reader`.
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
the record pages. Pass an empty slice to discard the records. The Rust
adapter follows this sequence before propagating a panic in the touching
closure. If pthread_join itself fails, the adapter aborts the process
because it cannot safely release memory the worker may still access.

Reseeded `ForkClone` sources supply a borrowed page table through
`PageSource::resident_pages`. Private pages override shared pages,
including the clone's own generation block. The table contains no
page contents. The kernel copies a page only on demand. An unseeded
clone still returns `NotReseeded` on the first attempted fill.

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

For dynamic fills the Rust adapter owns the page source and serving thread. The
Vesper host creates the nonblocking eventfd with `new_stop`. The Rust
session guard calls `notify_stop` when dropped, including on unwind.
That function writes a single event counter and retries on EINTR.
With only `uffd`, Cargo uses the Rust implementation.

Under `vesper-port`, `SnapshotMap::kvm_slot_plan` preserves input order for
the selected VM. The constructor checks the 4,096-region limit and sets
dirty logging only on private slots. A missing VM is distinct from an empty
explicit region list. The resulting plan still needs host verification.

The Vesper KVM runner and `build_test_pvh_elf` under `vesper-port` use the
same ELF encoder, including the Xen entry note. The default Cargo build
retains the Rust encoder for comparison.

Under `vesper-port`, `load_pvh` initializes reusable guest RAM from a
parsed ELF, clears segment BSS and returns the initial vCPU registers.
The KVM host and portable loader share command-line validation, the GDT,
Xen start info and memory map encoding. The portable loader also handles
noncontiguous layouts. Both loaders reject a caller-supplied segment with
more file bytes than memory bytes before writing that segment.

`GuestMemory` with `vesper-port` shares an immutable Vesper `GuestLayout`
across clones. It holds the validated region table and PVH memory map.
Clones have independent RAM. Vesper resolves each whole guest access
before copying or clearing any bytes and decodes little-endian words
directly from RAM. Reads, writes and zero fills cannot cross regions,
even if adjacent. The VM generation device lends the resolved
range to Vesper. Its owned `VmGenIdState` keeps the current identifier,
all published epoch and authority pairs, and the notification state.
Increasing epochs append to the history. An out-of-order publication
uses binary search and shifts later entries. Zero and reused IDs fail
before a missing guest mapping is reported. Only a successful restore
publication raises a notification, after writing all 16 bytes. A boot
publication leaves the notification state unchanged.

The portable `vesper-port` implementation also issues fork epochs and
96-bit nonces and checks snapshot layout and resume tickets. The
in-memory and mapped clones both validate the ticket before writing
their generation block. An exhausted epoch or counter stays exhausted
on retry. Vesper validates each clone read or write before copying any
bytes. On a first write it keeps the untouched prefix and suffix of
the frozen page. Later writes preserve the clone’s private bytes. Rust
owns the page allocations, clone lifetimes and root-key derivation.

[Snapshot metadata](../snapshot/README.md) validation, lookup and page
address calculations also use Vesper under `vesper-port`, as do manifest
encoding and hot-set bundle validation. Vesper owns two sorted indexes
for binary search by slot ID or fault address within each VM. Queries
return the original slot index. Vesper stores one descriptor for each
shared span and a sparse list of private copy-on-write pages per slot.
The Rust page source borrows that slot for subsequent fills and returns
a zero fill without allocating a page. On Linux x86-64 the
[artifact reader](../artifact/README.md) opens and verifies the whole
blob before it copies one page.

The portable hot-set constructors and AHS1 encoder use
[@vesper/aether-hotset](../hotset/src/lib.ves) with `vesper-port`.
For each batch of faults, `hotset_record` keeps the first distinct
pages up to the requested limit and emits them in ascending order.
The caller can prepend that result to the next batch. A bitmap tracks
dense ranges. For sparse ranges the recorder sorts fault positions by
page and visit order, keeping scratch storage proportional to batch size
even for a large guest. It checks the first fault after reaching the
limit, as the Rust constructor does. `hotset_encode` validates the full
set and output capacity before writing a byte. Decoded sets retain their
64-bit page counts. Both builds already use Vesper for decoding and run
coalescing.

Run the ABI tests with a configured port compiler.

```
cargo +1.100.0 test -p vesper-aether --features vesper-port,kvm --lib kvm_port::
cargo +1.100.0 test -p vesper-aether --features vesper-port,uffd --lib linux_host::uffd
VESPER_REQUIRE_UFFD=1 cargo +1.100.0 test -p vesper-aether --features vesper-port,uffd --test uffd --test shared_memfd
```

On Linux x86-64, the Bazel `:host_port_tests` suite builds the shipped
Vesper runner and links the KVM, device, artifact, entropy and RNG objects into five
integration tests. It supplies `VESPER_AETHER_KVM` and includes the
runner tests normally ignored by Cargo. Its `:host_port` test library
enables `vesper-port`, `kvm` and `uffd` without the Rust KVM crates.
Both this suite and the `:port` library use the [clone entropy
package](../entropy/README.md). The default crate keeps the Rust mixer.

```
bazel test --config=stage2-ports //crates/vesper-aether:host_port_tests
```

Add `--test_env=VESPER_REQUIRE_UFFD=1` to require live user-mode fault
handling. Use `--test_env=VESPER_REQUIRE_KVM=1` to require a guest run
and `--test_env=VESPER_REQUIRE_HUGEPAGES=1` for live huge-page checks.
Set `VESPER_AETHER_REQUIRE_DEMAND=1` to require kernel-originated guest
faults for both demand backings.
Without those options, the tests also accept supported refusal paths.

The ignored `abba_uffd_resolution` test measures userfaultfd resolution
only. Each timed window populates 256 anonymous pages with alternating
4 KiB COPY and ZEROPAGE requests, then retries each page with the opposite
action to exercise EEXIST and WAKE. Registration, cancellation, checking
all page bytes and teardown occur outside the timed windows. This runs
without a guest or a fault-serving thread.

The ignored `abba_minor_sessions` test measures a complete user-mode
session on a private mapping of a sealed memfd. Both arms handle 256
first touches and stop through an eventfd. The Rust arm uses a scoped
thread and the reference poll, drain and CONTINUE operations. The Vesper
arm starts a pthread and returns its recorded fault order. Mapping setup,
teardown and checks of the fault order, counts and sampled bytes take
place outside each timed window.

`abba_missing_sessions` uses the same setup on fresh anonymous RAM.
The page source alternates zero fills with copies from borrowed and
owned buffers. Both arms check the same 256 bytes and page indices,
128 copies and 128 zero fills.

`abba_atomic_page` writes a 4 KiB page and reads it into a fresh buffer
over already resident atomic bytes. It compares the complete contents
against Rust `AtomicU8` accesses before timing. This test uses no
userfaultfd registration.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm,uffd --lib abba_atomic_page -- --ignored --nocapture --test-threads=1
VESPER_REQUIRE_UFFD=1 taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_uffd_resolution -- --ignored --nocapture
VESPER_REQUIRE_UFFD=1 taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm,uffd --lib abba_minor_sessions -- --ignored --nocapture
VESPER_REQUIRE_UFFD=1 taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm,uffd --lib abba_missing_sessions -- --ignored --nocapture
VESPER_REQUIRE_UFFD=1 taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm,uffd --lib abba_resident_sessions -- --ignored --nocapture
VESPER_REQUIRE_UFFD=1 taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm,uffd --lib resident_bench -- --ignored --nocapture --test-threads=1
```

The ABI tests compare the live result or refusal against the Rust host, exercise
all 256 port values and the PVH boot through deterministic replay, check
short-buffer rejection and verify unused output capacity is untouched.
The separate CLI tests also work with the Rust host selected and compare
the process boundary independently.

## ABBA measurements

On 2026-12-15 the release tests ran on logical CPU 6 of an AMD EPYC
4344P under Linux 7.0.0-44-generic. Each row shows the upper median
of 30 paired Vesper/Rust time ratios and the harness's 95% median
interval. Smaller ratios are faster. The Vesper code was built with
the shipped native Stage 2 compiler except for the second userfaultfd
run, which used the Rust reference compiler. The Rust baseline used
Rust 1.100.0 throughout.

| Workload | Vesper/Rust | 95% interval |
| --- | ---: | ---: |
| Live userfaultfd resolution | 1.059 | 1.011–1.112 |
| Live userfaultfd resolution, reference compiler | 1.046 | 1.037–1.049 |
| Live MINOR reader thread, 256 first touches | 0.998 | 0.992–1.004 |
| Live dynamic MISSING session, 256 first touches | 1.046 | 1.035–1.050 |
| Live resident MISSING reader thread, 256 first touches | 1.009 | 1.003–1.012 |
| Seal a resident 2 MiB memfd | 1.010 | 0.999–1.015 |
| Prefetch a resident 2 MiB batch | 2.796 | 2.733–2.871 |
| Write and read 4 KiB through atomic bytes | 9.91 | 9.82–9.97 |
| Stage a 2 MiB COPY batch | 1.25 | 1.21–1.30 |
| Clone entropy mixing | 20.61 | 19.18–29.05 |
| Fork epochs and nonces | 10.92 | 10.15–11.37 |
| Write and read a 16-page clone overlay | 1.00 | 0.99–1.00 |
| Snapshot map validation and index construction | 1.82 | 1.80–1.85 |
| Snapshot fault lookup, 256 shuffled slots across four VMs | 1.74 | 1.73–1.75 |
| Snapshot manifest encoding | 8.04 | 7.96–8.10 |
| Hot-set bundle validation | 2.27 | 2.25–2.29 |
| Record and encode a hot set | 0.51 | 0.45–0.53 |
| Read one page from a verified 64 KiB artifact | 0.99 | 0.98–1.00 |
| PVH parse | 8.442 | 8.233–8.564 |
| PVH load into reusable RAM | 1.66 | 1.64–1.69 |
| PVH boot image with fresh RAM and full 2 MiB copy | 7.43 | 7.19–7.66 |
| Build a PVH ELF | 0.71 | 0.69–1.34 |
| Slot plan | 11.316 | 10.492–11.588 |
| Construct slot plans from a snapshot | 4.58 | 4.48–4.66 |
| Guest memory lookup | 5.43 | 5.39–5.48 |
| Guest memory transfers | 2.41 | 2.38–2.42 |
| VMGenID wire format | 27.63 | 26.83–28.07 |
| VMGenID publication, 256 increasing epochs with notification acknowledgement | 1.37 | 1.34–1.39 |
| Vsock wire format | 31.26 | 30.80–31.63 |
| Virtqueue | 1.358 | 1.319–6.039 |
| Hot set | 2.888 | 2.778–2.986 |
| Packed capture | 2.595 | 2.528–2.694 |
| Seccomp compile | 1.765 | 1.744–1.776 |
| Seccomp evaluate | 5.080 | 3.255–5.233 |
| Block device | 1.068 | 1.035–1.102 |
| MMIO transport | 1.013 | 1.007–1.019 |
| Net device | 0.969 | 0.268–1.284 |
| Vsock device | 1.024 | 1.015–1.039 |

The host was also running builds. The wide intervals for virtqueue,
seccomp evaluation and net reflect timing variability. No guest ran
during these benchmarks. The host refused access to `/dev/kvm`.
Both MISSING cases alternate copies and zero pages. The dynamic
case mixes owned and borrowed pages. The resident case borrows all
copy sources and includes table creation in the timing. All three
session benchmarks include starting and joining the serving thread.
The 2 MiB snapshot and prefetch cases alternate zero pages with
borrowed data. The snapshot timing includes allocation and sealing.
The prefetch timing includes staging space and a live COPY ioctl.
The fork counter workload issues 256 epochs and 16 nonces per epoch.
The overlay workload writes and reads a 16-page clone, preserving the
first and last bytes. It starts each iteration without private pages.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_fork_ -- --ignored --nocapture --test-threads=1
```

The ELF benchmark builds 256 PVH guests with 4 KiB of code each. The
construction benchmark selects each of four VMs from 128 mixed private
and read-only slots, once with dirty logging and once without it.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib -- --ignored --nocapture --test-threads=1 abba_slot_construction abba_build_pvh
```

The PVH workload loads a parsed image 64 times into the same five RAM
regions. Each load copies 4 KiB of code and clears 4 KiB of BSS.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_load_pvh -- --ignored --nocapture --test-threads=1
```

The transfer workload writes, reads and clears 256 KiB of guest memory
in 1 KiB chunks. The publication workload regenerates 256 distinct IDs,
taking the interrupt after each write.
The PVH boot image workload creates 2 MiB of fresh anonymous RAM, parses
and loads a relocated guest, copies the whole image to a reusable buffer
and releases RAM in each timed operation. Both arms compare the entry
address and every output byte before timing.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_guest_transfer -- --ignored --nocapture --test-threads=1
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_vmgenid_publish -- --ignored --nocapture --test-threads=1
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,kvm --lib abba_pvh_boot_image -- --ignored --nocapture --test-threads=1
```

The COPY workload stages 512 alternating zero and borrowed pages into
a reusable 2 MiB buffer without issuing an ioctl.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_copy_batch -- --ignored --nocapture --test-threads=1
```

The hot-set recording workload keeps the first 1,024 distinct pages
from 2,048 faults over 65,536 pages, then encodes the set as AHS1.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_recording -- --ignored --nocapture --test-threads=1
```

Use the userfaultfd command above and the instructions for
[entropy](../entropy/README.md), [snapshot metadata](../snapshot/README.md)
and [verified artifact reads](../artifact/README.md). Run the remaining
workloads with the same port compiler and CPU affinity.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib --test abba_pvh --test abba_slot_plan -- --ignored --nocapture --test-threads=1 --skip abba_uffd_resolution --skip abba_entropy_mix --skip abba_fork_ --skip abba_snapshot_map --skip abba_snapshot_manifest --skip abba_artifact_page --skip abba_bundle_children --skip abba_recording --skip abba_copy_batch --skip abba_guest_transfer --skip abba_vmgenid_publish --skip abba_load_pvh --skip abba_slot_construction --skip abba_build_pvh
```

## Port coverage and remaining work

| Surface | Current coverage | What still needs a host |
| --- | --- | --- |
| KVM probe and built-in guests | [kvm.rs](../../tests/kvm.rs) covers the probe, port bytes, PVH boot and the PVH block driver in replay. The [ABI tests](../../src/port/kvm.rs) cover the probe and the first two guests. | Run all three guests on accessible Linux x86-64 KVM. |
| Caller-provided PVH images and VirtIO | [boot.rs](../../tests/boot.rs) compares initialized RAM and exercises user-mode demand replay. The host CLI replays MMIO, queue completion and interrupt paths. | Run the guest drivers with KVM and check their output and device reports. Guest kernel faults require an unrestricted userfaultfd. |
| Lazy restore and snapshots | [uffd.rs](../../tests/uffd.rs) and [shared_memfd.rs](../../tests/shared_memfd.rs) cover user-mode faults, races, errors, concurrent touches and private writes. [huge_memfd.rs](../../tests/huge_memfd.rs) covers allocation refusals and fallback. | Successful 2 MiB faults require a populated huge-page pool and COW reservations. Proving frame sharing directly requires visible pagemap entries. |

The [integration tests](../../tests/) compare the following APIs. A
successful device-model comparison does not exercise the KVM run loop.
`replay` below means the compiled Vesper runner's no-argument ioctl
fixture, which runs before the live probe.

| API or path | Test targets and replay | Remaining work |
| --- | --- | --- |
| Guest memory, PVH construction and slot plans | `guest_mem::transfers`, `guest_mem_port`, `pvh_port`, `slot_plan`, `slot_plan_port`, `boot`, `abba_pvh`, `abba_slot_plan` | Rust retains the RAM backing for borrowed views. The standalone runner handles the x86-64 PVH layout. |
| Probe, guest execution and shutdown | `kvm`, `boot`, replay setup and teardown failures | Live port, PVH, IRQ and demand-paged guest tests require access to KVM. |
| MMIO and split and packed virtqueues | `mmio_port`, `virtqueue`, `virtio_packed`, `ring_reset`, `devices`, `device_features`, replay | Guest-driven checks on KVM remain. The Vesper runner bounds each notification to 1 MiB. |
| Block | `block_port`, `device_features`, `boot`, `kvm` PVH guest read/write/flush/readback, replay queue 7 in both ring formats, read-only error and missing MQ negotiation | Validate the disk probe and per-queue completions with a real guest driver. |
| Network | `net_port`, `device_features`, replay loopback, split-frame retry, invalid mergeable chains, multiqueue control and real local datagrams in both directions | Live guest-driver coverage remains. The host polls local frames at vCPU exits. |
| Vsock and VM generation | `vsock_port`, `vmgenid_port`, replay stream and packet traffic with default and custom CIDs and ports, local host requests, shutdown and transport reset | Validate host controls with a live guest driver. VM generation updates are tested separately from KVM boot. |
| Snapshot, fork and restore | `fork`, `fork_wire_port`, `snapshot`, `hotset`, `hotset_store`, `shared_memfd`, `huge_memfd`, `uffd`, host unit tests | Rust owns the CAS and fork orchestration. Hardware limits for restore are listed above. |
| Sandbox and proof checks | `seccomp`, `lean_model` | The filter model and proof checks run separately from the Rust VMM thread's filter installation. |

The existing [PVH benchmark](../../tests/abba_pvh.rs) parses the same
ten-byte guest used by the replay and every truncated input. The
[slot benchmark](../../tests/abba_slot_plan.rs) compares single-VM and
cross-VM checks. Neither measures a running guest. The other existing
ABBA workloads exercise device models, guest memory, codecs and seccomp
independently of KVM.

The generated bindings and Rust reference implementations support
comparison during the transition. The Rust API still owns descriptors,
the lifetime of mapped memory, worker scheduling for dynamic fills, unwind guards,
page sources and callback buffers. It translates results and
reconstructs verified plans. These adapters remain necessary for current
Rust callers. They do not establish a Vesper-only consumer path.

The default Linux implementation still uses `kvm-ioctls` and
`kvm-bindings`. Linux AArch64 userfaultfd and the separate Windows
WHPX backend remain Rust. The Vesper hardware RNG packages cover
RDRAND and RNDR on their supported targets. The Linux x86-64 Vesper port
also gathers OS entropy and mixes both sources. Other platforms still
use Rust for that step. Fork and CAS orchestration, VMM thread setup
and seccomp installation still involve Rust. These production paths need separate
migration and qualification before their dependencies can be removed.

The [crate flip gate](../../flip-gate.json) selects the queue and device
reference suites for its differential run. Its ABBA list excludes the
Linux host. Before switching the host default, add the host differential
suites and runner to the gate, qualify the remaining hardware paths,
link the host ABI in the default crate and check downstream builds.
