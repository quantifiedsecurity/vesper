# Linux x86-64 KVM guest tests

Run `aspect acceptance test-host-packages --compiler /path/to/vesper`
from the repository root. The task requires the replay marker even when
the device is unavailable. To run the standalone compiler, use
`aspect acceptance test-host-packages --stage2 bazel-bin/vesper-cli.wasm`
with Wasmtime on PATH. Run the pure request and exit-boundary unit tests
with `vesper test crates/vesper-aether/vesper/host` and
`vesper test crates/vesper-aether/vesper/kvm`.

The runner uses the public [Vesper KVM host](../host/README.md) for
both guests from `../../src/linux_host.rs`.
The real-mode program at guest physical address 0x1000 reads the
read-only byte 0xa5 at 0x2000, writes it to port 0x10 and halts.
The protected-mode PVH guest runs in a separate VM with 2 MiB of RAM.
Its built-in ELF loads at 1 MiB. The guest follows EBX to Xen's
`hvm_start_info`, writes the low bytes of its magic and version to
port 0x10 in order and halts.

Both paths verify the complete memory-slot plan before creating the VM.
The shared `@vesper/aether-boot` package contains the existing Aether
slot verifier, PVH ELF parser and their common helpers. Cargo and Bazel
use the same source for the library and its differential tests.
The PVH loader writes the GDT, start info, RAM map and command line.
It installs the cached segments, descriptor table, control registers,
entry address and EBX before the first run.

## Host queries

`--host probe` opens KVM and reads the API version, memory slot limit
and read-only support. `--host port BYTE` runs the real-mode guest with
any decimal byte from 0 through 255. `--host pvh` runs the built-in PVH
guest. `--host block` boots a second PVH guest that negotiates VirtIO
block, prepares a split queue, reads sector one, writes a new word,
flushes, clears its buffer and reads the sector back. The runner checks
the queue counters, disk and durable copy before reporting success.

Use `--replay-host` with the same arguments to exercise the driver on
synthetic file descriptors without opening KVM. Replay inserts one
interrupted run before I/O. Port and PVH probes allow 16 calls including
interruptions and HLT. The block guest uses the device run loop with a
65,536-call limit. Its replay decodes the loaded guest's memory writes,
port output and halt, checking 19 MMIO exits, 10 byte outputs, one HLT
and the interrupted run. Only this built-in image uses the decoder.

The runner writes an AKV1 record to stdout on success (exit 0) and
unavailability (exit 77). An invalid command or failed run exits 1.
The 24-byte header uses little-endian fields.

| Offset | Type | Meaning |
| --- | --- | --- |
| 0 | 4 bytes | `AKV1` |
| 4 | u8 | Probe 0, port 1, PVH 2, block 3 |
| 5 | u8 | Replay flag |
| 6 | u8 | Read-only slot support |
| 7 | u8 | Guest physical address width |
| 8 | u32 | Maximum memory slots |
| 12 | u32 | Errno if opening KVM failed, otherwise zero |
| 16 | u32 | KVM_RUN call count |
| 20 | u16 | Output port, zero when no guest ran |
| 22 | u8 | Number of output bytes |
| 23 | u8 | Number of memory regions |

Each region follows in plan order as slot and flags (two u32 values),
guest physical address and byte length (two u64 values). The output
bytes follow the last region. The runner checks host virtual addresses
during plan verification and keeps those addresses private.

Set `VESPER_AETHER_KVM` to the absolute path of the compiled runner.
Run the host differential with

```
cargo +1.100.0 test --offline -p vesper-aether --test kvm -- --include-ignored --nocapture
```

The test checks all 256 values in replay, PVH output, plans against the
Rust verifier, and invalid requests. Block results include each status
and used index, plus the first data byte on each read. The test compares
those results with the split-ring driver in `tests/common`. The unit test
`pvh_block_guest_matches_rust_device` also runs that driver against the
Rust reference block device and compares the complete disk, durable
copy and counters. The live tests compare host results with
`probe_kvm`, `run_port_write_guest` and `run_pvh_guest` on KVM hosts.
Set `VESPER_REQUIRE_KVM=1` to require live execution.

## Caller-supplied PVH guests

`--load-pvh FILE [CMDLINE [MIB]]` parses a Xen PVH ELF64 image and writes
the initialized RAM to stdout. It never opens KVM. One fresh anonymous
mapping holds 1 to 1,024 MiB, with 2 MiB as the default. Files are
limited to 64 MiB and the command line must fit in 4,096 bytes including
its terminator. The parser validates every segment, entry point and
reserved range before any writes. PT_LOAD segments receive their file
bytes and a zeroed remainder.

`--pvh FILE [CMDLINE [MIB [DISK]]]` boots a trusted image in the same RAM
layout. The vCPU starts at its Xen physical entry. Guest port 0x10
accepts 1-, 2- and 4-byte output elements, including repeated writes.
After HLT, stdout receives the collected bytes in order. The run loop
limits the console to 1 MiB and the guest to 65,536 exits. Neither
bound interrupts a guest that never exits. Use an external timeout for
guest execution. Unrecognized exits and malformed I/O are errors.

To compare the full memory image against the Rust loader, set
`VESPER_AETHER_KVM` to the absolute path of the compiled Vesper runner
and run

```
cargo +1.100.0 test --offline -p vesper-aether --test boot -- --include-ignored --nocapture
```

The test compares 15 MiB across five successful loads for each of four
memory modes. It covers anonymous RAM, sealed RAM, minor faults and
missing-page restore. The images include a relocated entry, a second
segment with a zeroed tail, pure BSS, a maximum length command line,
a 3 MiB image and a guest with a console interrupt handler. It checks
malformed images and memory sizes, then tries to run the guests. Set
`VESPER_REQUIRE_UFFD=1` to require userfaultfd coverage and
`VESPER_AETHER_REQUIRE_KVM=1` to require live boots.

## Sealed guest memory

Use `--shared-pvh` or `--shared-pvh-irq` in place of `--pvh` or
`--pvh-irq` for private copy-on-write RAM over an immutable memfd.
The runner reserves every page with `fallocate`, initializes the ELF and
PVH data in a shared mapping, then unmaps that writable view. It seals
the file against writes, resizing and further seals and checks the
reported seal mask. The private mapping keeps its backing alive after
the descriptor closes.

`--load-shared-pvh` accepts the same arguments as `--load-pvh`. Before
dumping the initialized RAM it checks that the kernel rejects growth,
shrinkage and shared writable mappings. It also changes the first and
last words in a second private mapping and checks that the original
mapping stays unchanged.

Whole multiples of 2 MiB try huge pages first, falling back to 4 KiB
pages if allocation or mapping fails. `--load-huge-pvh` requires a
multiple of 2 MiB and exits 77 if the huge-page backing is unavailable.
On this host the huge-page pool was empty. The kernel returned ENOSPC
during allocation, then the ordinary memfd received all four seals
and passed the isolation checks.

## Userfaultfd restore

`--load-uffd-pvh` uses a private mapping of a sealed memfd and resolves
minor faults with `UFFDIO_CONTINUE`. `--load-copy-pvh` restores an
anonymous mapping from that image, using `UFFDIO_COPY` for nonzero
pages and `UFFDIO_ZEROPAGE` for zero pages. These modes accept the same
arguments as `--load-pvh`. Use `--uffd-pvh` and `--copy-pvh` to run a
guest instead of dumping memory.

Each mode uses 4 KiB pages. The host tries userfaultfd(2), retries
with `UFFD_USER_MODE_ONLY` and finally tries /dev/userfaultfd. By
default the runner prefetches the first page, forks a helper and touches
each remaining page once in ascending order. The helper checks the address,
fault type and expected page of every event. Its descriptor is the
last open reference, so exiting after an error releases any blocked
fault. The parent closes the writer of a control pipe and waits for the
helper to finish before dumping RAM or starting a fully populated guest.

For demand paging during guest execution, use `--demand-uffd-pvh` or
`--demand-copy-pvh`. These modes require userfaultfd support for faults
originating in the kernel. A refusal returns 77. After prefetch, the
helper polls the userfaultfd and the control pipe together throughout
KVM setup, execution and teardown. The helper exits when the parent
closes the pipe, including on parent death. The runner checks its exit
status before returning any guest output. Use an external timeout for
the whole command. A blocked KVM_RUN may never return to the exit loop.

`--replay-demand-uffd-pvh` and `--replay-demand-copy-pvh` run the
built-in PVH, packed console, packed block and network traces with real
user-mode faults. Each helper requires at least one fault and fewer
faults than RAM pages. An x86-64 Linux trace showed 23 CONTINUE calls
for the minor mapping and 5 COPY plus 18 ZEROPAGE calls for the missing
mapping, including the first prefetched page. Both helpers observed
POLLHUP and exited successfully. The kernel rejected unrestricted
userfaultfd with EPERM, so kernel-originated KVM faults remain untested
on this machine. Set `VESPER_REQUIRE_UFFD=1` to require both live
user-mode replays and `VESPER_AETHER_REQUIRE_DEMAND=1` to require
kernel-fault KVM boots in the Rust loader comparison.

Prefix either userfaultfd command with `--hotset PATH` to specify an
AHS1 file produced by `HotSet::encode`. For example, run
`vesper-kvm --hotset pages.ahs --load-uffd-pvh guest.elf "" 4`
with the compiled binary named `vesper-kvm`. The shared
`@vesper/aether-hotset` decoder checks that page counts match RAM,
indices are strictly increasing and the file length is exact. Minor
faults prefetch contiguous runs of up to 512 pages with a single
`UFFDIO_CONTINUE`. Copy mode uses one `UFFDIO_COPY` per run, including
zero-filled holes, and checks individual cold pages for zeros. Both
modes retry a partially successful batch or a batch that encounters
an existing page one page at a time.
The helper skips prefetched pages. A fully prefetched image needs no
helper.

The native Stage 2 boot test with `VESPER_REQUIRE_UFFD=1` performed 18
registrations. Each mode handled five image dumps, three additional
4 MiB images with empty, sparse and full hot sets, and one 2 MiB boot
attempt. A syscall trace recorded 5,703 continues for 7,424 pages,
38 copies for 1,759 pages and 5,665 zero-page operations. Each fully
prefetched 4 MiB mapping used two 512-page operations. Both modes matched the
Rust loader. The live KVM probe remained unavailable.

### Record fault order

Run `--record-uffd-pvh FILE CMDLINE MIB ORDER` for a minor mapping or
`--record-copy-pvh FILE CMDLINE MIB ORDER` for anonymous restore. The
ORDER file contains little-endian u32 page indices in access order,
including any repeats. These commands accept the same optional
`--hotset PATH` prefix and otherwise start cold. Use `--repeat-hotset PATH`
instead to prefetch twice and measure the second pass. These commands
never open KVM.

`--concurrent-uffd-pvh` and `--concurrent-copy-pvh` take the same four
arguments and an optional `--hotset PATH` prefix. Each starts four
workers that read overlapping pages. Their reply records the actual
kernel event order, which can differ between runs.

The AFR1 reply starts with the four ASCII bytes `AFR1`, then prefetch
and demand-fault counters. Each group contains six little-endian u64
fields in Rust `UffdStats` order (faults, copied, zeroed, raced,
continued, prefetched). Little-endian u32 page indices follow in kernel
event order. Their count equals the demand-fault count.

With `VESPER_AETHER_KVM` set and `VESPER_REQUIRE_UFFD=1`, run

```
cargo +1.100.0 test --offline -p vesper-aether --test uffd -- --include-ignored --nocapture
```

The Vesper differential compares both groups and exact fault order
with Rust `MinorRegion` and `LazyRegion` using the same PVH image. Each
runner matched twelve real userfaultfd sessions covering cold, sparse,
fully prefetched, repeated and no-touch cases. Six malformed requests
failed. With both COPY and CONTINUE, the second prefetch reported 703
already-present pages on the sparse image and 1,024 on the full one.
A syscall trace confirmed EEXIST on both the batch and per-page retries.
Ten more sessions per runner compared the four-worker versions with
Rust threads, including a permutation of all 1,024 pages. The test checks
the exact set of cold pages, prefetch and resolution counts, and the
accounting of any duplicate faults. A native Stage 2 syscall trace
confirmed four CLONE_THREAD calls and the eventfd semaphore. The test
does not require a duplicate fault because scheduling can coalesce them.

## VirtIO console transport

Caller-supplied guests can access the VirtIO MMIO console register file
at guest address 0xf0000000. Transport registers take aligned four-byte
accesses. Within each device's 512-byte window the read-only configuration
space starts at offset 0x100. Block, network and vsock configuration reads
accept 1, 2, 4 or 8 bytes, including unaligned reads within the device's
configuration length. The runner decodes the raw exit fields,
delegates register reads and writes to `@vesper/aether-mmio` and places
read data in the mapping before resuming the vCPU. The transport offers
VERSION_1 and two queues of up to 128 entries. Queue 1 transmits
console data to the same bounded output used by port 0x10. The host
validates the ring areas and walks direct and indirect descriptor chains with
`@vesper/aether-virtqueue`. It publishes used entries and then the used
index only after validating the entire notification. A malformed
notification produces no partial output. Posted receive buffers on queue
0 remain pending because the host has no console input. Guests poll used
indices and interrupt status in the default `--pvh` mode.

All four transports offer `RING_PACKED`, `EVENT_IDX`, `NOTIFICATION_DATA`,
`RING_RESET`, `INDIRECT_DESC` and `IN_ORDER`. A negotiated notification announces its queue in the
low half and the next available index in the high half. A transmit kick
servicing a blocked receive queue retains the last receive bound. With
event indices enabled, a split ring writes `avail_event` and uses the
driver's `used_event` threshold across 16-bit index wrap. Resetting one
queue clears its layout and cursor while keeping the device active.

The stopped vCPU keeps an indirect table stable as the host copies it
into a bounded snapshot. An indirect descriptor occupies one ring slot
and references at most one queue's worth of entries. The entire batch
is rejected if any response aliases any table. With `IN_ORDER`, the
last completed buffer's id and length go into the first used slot of
its batch. The used index still advances by the number completed.
A partial response ends its batch immediately.

Packed queues track descriptor slots and wrap bits separately from
buffer ids. A packed notification supplies the next offset and wrap bit.
The host validates both four-byte event areas and checks the offset
against the queue size, which need not be a power of two. It writes the
length and buffer id before returning ownership through the packed
descriptor flags. The driver can enable or disable interrupts, or set
an event threshold with `EVENT_IDX`.

## Interrupt delivery

`--pvh-irq FILE [CMDLINE [MIB [DISK]]]` enables a direct x86 interrupt
vector for each MMIO transport. Guests must set up a protected-mode IDT
and stack before enabling interrupts. Console uses 0x40, block 0x41,
network 0x42 and vsock 0x43. These are fixed vectors delivered with
`KVM_INTERRUPT` on the vCPU. This mode uses no in-kernel PIC or IOAPIC.

The host injects once while the device's interrupt status is nonzero.
Acknowledging all pending status bits rearms delivery. If KVM cannot
accept an interrupt immediately, the runner requests an interrupt window.
It checks pending lines again on each exit, so a guest acknowledgement
can cancel deferred delivery. A failed injection stops the run. The
optional live test submits a byte with interrupts disabled, enables them
and checks the handler's status read, acknowledgement and return. It
also runs the same guest in polling mode.

## VirtIO block device

An optional raw disk image enables the MMIO device at 0xf0001000.
The image must be nonempty, a multiple of 512 bytes and at most 64 MiB.
The device works on a private copy. FLUSH updates only the in-memory
copy, and the input file is never modified. After the image path,
`--disk-read-only` rejects guest writes and `--disk-queues N` configures
1 through 8 queues. Each flag may appear once in either order. The
defaults are one queue and a writable private copy. A guest must
negotiate `VIRTIO_BLK_F_MQ` before notifying a nonzero queue. Each queue
supports 256 direct descriptors and a combined 1 MiB of requests and
replies per notification. The shared `@vesper/aether-block` model
handles reads, writes, flushes, ID requests and error statuses. The
transport stages the completions before scattering response bytes and
publishing the used index. The Rust loader comparison includes a
511-byte invalid disk, invalid queue counts and guests that probe sector
count, queue count and the read-only feature. Replay checks split and
packed requests on queue 7, refusal without MQ, and a read-only write
that returns an I/O error and leaves both disk copies unchanged.

## VirtIO network

The CLI exposes one queue pair at MMIO address 0xf0002000 with a
1,500-byte MTU and MAC address 02:00:00:00:00:01. This is an in-memory loopback
with no host network access. Queue 1 transmits a frame to the device.
Queue 0 receives it with a new 12-byte header.
The `@vesper/aether-net` model validates transmit headers and accounts
for up to 256 pending frames. A transmit notification also checks for
posted receive buffers. If none are ready the frame waits for an RX
notification. Without mergeable buffers, a short receive chain completes
with zero used bytes and leaves the frame queued. With `MRG_RXBUF`,
the first buffer must hold the header. The runner waits until enough
writable chains are posted for the whole frame and puts the chain count
in `num_buffers`. Replay checks a delayed second chain, preservation of
unused bytes, a short header and a malformed continuation. Reset drops
the backlog. The guest can also negotiate MAC, link status and MTU.
Callers of `run_configured_image` can set the MAC, MTU and up to eight
pairs. Each queue allows up to 256 descriptors. The control queue sits
after the configured pairs with `MQ`, or at index 2 with `CTRL_VQ`
alone. Replay probes a custom 9000-byte MTU and MAC, sends an invalid
then valid pair count to queue 16 and loops a frame from queue 3 to 2.
The [typed host API](../host/README.md#caller-supplied-guests) can
also exchange frames over a caller-provided local datagram socket for
each pair. The CLI keeps the loopback default.

## VirtIO vsock

The CLI exposes guest CID 3 at MMIO address 0xf0003000. It registers two
local echo listeners on host CID 2. Port 7 uses streams and port 8 uses
sequenced packets after feature negotiation. The typed boot API can
select another guest CID and listener ports or disable either listener.
Replay also uses CID 0xfffffffe, a stream on port 44 and a sequenced
packet listener on port 7. Neither listener opens a host socket. The RX and TX queues each allow 256 entries, and the
event queue allows 64. The shared `@vesper/aether-vsock` model
handles connection state, packetization, credit and events. Pending
echoes use up to 64 KiB per connection and preserve message boundaries
and end-of-record flags. After the peer grants credit or the outbox
drains, the service retries queued replies. A transport reset clears
connections and signals the event queue. The [typed host
API](../host/README.md) accepts an optional connected local datagram
descriptor for host-initiated connections, shutdown and transport reset.
The CLI uses the built-in listeners and no control descriptor.

## Replay

Before opening the device, the binary runs 89 deterministic traces
through the same setup, register initialization, exit loop and cleanup as
the live path. The fixtures model the Linux x86-64 UAPI with synthetic
file descriptors. They use real anonymous mappings and never send
synthetic descriptors to the kernel.

The real-mode success trace checks API and feature queries, VM creation,
the run-size query on the KVM descriptor, both memory slots, vCPU
creation, mapping, register reads and writes, then
three KVM_RUN calls returning EINTR, I/O and HLT. The replay checks
request order, arguments, descriptor ownership and cleanup. It inspects
the actual serialized 32-byte memory region, 312-byte special registers
and 144-byte general registers at offsets from `linux/kvm.h` and
`asm/kvm.h`. The exit fixture writes raw bytes into the mapping so
the normal reader must decode the 48-byte header and follow data_offset.

The refusal and failure traces cover API and extension errors,
missing read-only support, too few slots, both limits together,
a failed run-size query, a short run mapping,
VM creation, memory registration, vCPU creation, mapping and both
register reads and writes. They also cover a fatal run error, an offset
outside the mapping, a count crossing the boundary, halt before output,
wrong output and interrupt budget exhaustion. Each must stop at its
expected request with the expected status.

The five PVH traces verify the one-slot mapping, guest bytes, GDT, start
info, memory map, command line, all flat segment registers, TSS and vCPU
entry state. They cover a successful boot without read-only slot support,
a missing second byte, reversed order, excess output and a rejected
register write. Three additional traces verify complete multi-element
console output, invalid output width and an unmapped I/O port.

Five MMIO traces exercise a fifteen-access negotiation and reset,
an invalid width, a register outside the window, a write to a read-only
register and a premature DRIVER_OK. Readbacks must replace only the
low four bytes of a poisoned payload. Four more traces check configuration
reads of the MAC address, link state, MTU, guest CID and sector count,
including preservation of unused bytes. They reject an unsupported width,
an overrun and a write. The separate Rust transport
differential compares 23,757 notifications and 15,116 completed chains
against the same register package.

Seven transmit traces check chained output, a repeated notification,
descriptor reuse, used indices, interrupt acknowledgement and suppression.
The negative cases cover loops, reusing a pending descriptor, an available
index overrun, a writable transmit buffer, a buffer beyond guest RAM and
overlapping queue areas. Three additional traces negotiate the ring
features together, reset and reuse a queue, and reject queue reset or
notification data when the corresponding feature was declined.
Five indirect console traces cover two tables with batched publication,
an unnegotiated table, a nested descriptor, a cycle and a table extending
beyond RAM. The network trace checks separate used entries for short
responses under `IN_ORDER`.

Six packed traces include a three-slot console ring with two wrap
crossings and a block read with an indirect table. They verify batched
publication, notification bounds, event suppression, the writable
length and the device's wrap bit. They reject an invalid offset,
duplicate ids, an incomplete chain and a misaligned event area.

Four block traces exercise capacity and block-size reads, a sector
read, a write followed by a scattered readback, flush, out-of-range
and unsupported requests, device identification and used-ring wrap.
A final write after FLUSH checks that the working image returned to the
library caller differs from the flushed copy. Replay checks per-device
counters for block, console, network and vsock traffic.
The negative cases reject access without an image, a missing status buffer and
a destination overlapping queue memory. Two more traces repeat the block
round trip through indirect tables and reject an earlier response that
would overwrite a later request's table. Multiqueue and read-only
fixtures check the custom ID, queue 7 counters, refusal without MQ
and unchanged disk contents on a rejected write.

A separate network trace checks that a transmit kick cannot consume
a posted receive chain beyond its advertised bound. The next receive
notification extends that bound and delivers the waiting frame.
Three network traces check the MAC, link status and MTU, preposted
receive buffers, chained transmit and receive, invalid GSO drops,
a short chain followed by successful delivery, interrupt status
and untouched bytes beyond the used length. A writable TX descriptor
and an RX destination inside its own ring must fail. Mergeable RX
fixtures check retry, the minimum header and invalid continuation
buffers. Multiqueue replay checks control ACKs and pair isolation.
Two more traces use real Linux socket pairs with replayed KVM ioctls.
One checks a received datagram distinct from guest TX, rejects short
and over-MTU frames and verifies TX at the peer. The other rejects a
stream socket, closes a datagram peer and checks the guest-visible
link status, configuration interrupt and delivery error count.

Five vsock traces check the CID and feature bits, connection
establishment, stream output delayed until credit arrives, a fragmented
sequenced packet ending a record, credit returns, shutdown, the event
queue size and a rejected receive buffer smaller than the 44-byte
header. The two additional configurations check a high guest CID and
nondefault stream and sequenced-packet ports. A sixth trace issues
host controls over a real local datagram pair. It checks REQUEST and
SHUTDOWN delivery to posted RX descriptors, the reset event and the
rejected duplicate and oversized datagrams. The optional live PVH
tests read each device ID and the first
configuration byte of each device.

Four interrupt traces cover immediate delivery, an interrupted wait
followed by an open window, acknowledgement before the window opens
and a refused injection. The block, network and vsock traces also
check their interrupt vectors. Replay verifies the vCPU descriptor,
request number and size, vector, interrupt count and which guest exit
triggered each injection. It checks that changing the interrupt window
request preserves the neighboring bytes in the run mapping.

## Test inventory

The Rust `boot`, `pvh_port`, `slot_plan`, `slot_plan_port` and `kvm`
suites passed 17 tests with `--features vesper-port,kvm`. The last two
hardware cases checked unavailability. The additional loader comparison
passed against both native and standalone Vesper executables.
The four KVM tests including both command tests passed on all three
runner builds. The live queries matched Rust's refusal at open.
The CLI returns a generic failure after guest setup errors. Replay
checks the host library's typed errors, including the operation and
errno for failed ioctls. The separate UFFD tests cover concurrent
workers. Seccomp installation remains outside this coverage. Linux
x86-64 Rust users can opt into the [native Vesper host](../host/README.md#rust-consumers)
with the `kvm` and `vesper-port` Cargo features together.

Release ABBA with the native Stage 2 object measured the shared PVH ELF
parser at 7.779× Rust (95% median interval 7.747–7.898) and the slot-plan
workload at 10.697× (10.598–10.722) on this shared Linux host. These are CPU workloads.
There is no guest performance result. Reproduce with

```
cargo +1.100.0 test --release -p vesper-aether --features vesper-port --test abba_pvh --test abba_slot_plan -- --ignored --nocapture
```

## Live result

After all traces pass the program prints `Aether KVM_RUN replay passed`.
Exit 0 requires both live guests to pass. Exit 77 means that opening
`/dev/kvm` or probing the required features failed. Exit 1 indicates a
failed trace, allocation, output or live run. A successful replay alone
gives no evidence that the host permits virtualization.

The original three-build comparison passed its 67 traces on an unprivileged Linux
x86-64 host and returned 77 on the live probe. The Rust probe reported
permission denied opening `/dev/kvm` (errno 13). No permissions were
changed. The twenty-two pure unit tests passed in the evaluator.
