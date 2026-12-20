# Snapshot metadata and fault addresses

`@vesper/aether-snapshot` checks 4 KiB guest page metadata before the
caller builds page mappings or reads any content. All ranges use an
exclusive end that must fit in `u64`.

## Validation order

1. Pass the slot count, requested limits and application ceilings to
   `snapshot_limits`. Reject any error before allocating slot storage.
2. Start with zero total bytes. For each input slot call `snapshot_slot`
   and use the returned total for the next slot. A private slot has
   `shared = Option::None`. A shared read-only slot records the entire
   object ID, object length and starting offset.
3. Before advancing to the next slot, feed all its mappings to
   `snapshot_pages` in contiguous, nonoverlapping batches. The first
   index is zero. The final batch must end at the slot's page count.
   A shared page must name the **same artifact blob**, length and
   exact expected offset. A private page is either zero or copy-on-write.
4. Create an index with `snapshot_index_empty`. Call `snapshot_index_build`
   with those checked slots in the same order. It checks overlaps before
   replacing the index. Within one VM, IDs must be unique and guest ranges
   disjoint. Host ranges may coincide only for identical shared read-only
   spans. Adjacent ranges may touch. Callers that only need validation
   can use `snapshot_overlaps` directly.

`snapshot_index_query` uses binary search within the VM and returns the
original input index. `SnapshotQuery::SlotId` selects the slot's first
page. `SnapshotQuery::Fault` also returns the page index and aligned
guest address for a byte address. The search checks that the predecessor
belongs to the requested VM and contains the exact slot ID or byte. A
missing VM, hole or exclusive end returns `None`.

Each immutable row holds the VM ID, slot ID, guest start and exclusive
guest end in four `u64` words. The two sorted offset arrays add one word
each per slot. The lower-level `snapshot_locate` accepts a table of rows
without these arrays and rejects a partial row.

Use `snapshot_gpa` to convert a page index to an address within a
validated slot. It rejects the exclusive end and reports multiplication
and addition overflow. `snapshot_end` checks standalone ranges.

## Page mappings

After **all** validation steps succeed, call `snapshot_mappings_new`
for each slot. For a shared span the validated object descriptor covers
every page. For a private span pass the same immutable batches from
step 3 to `snapshot_mappings_append` in order. Vesper stores only the
positions and identities of private copy-on-write pages. A rejected
batch leaves the cursor unchanged.

`snapshot_mapping_at` rejects incomplete mappings and out-of-range
indices. For a shared page it computes the offset from the validated
base. For a private page it uses binary search on the stored positions.
Only an in-range private page absent from this list resolves to zero.

## Portable hot-set manifests

The public snapshot manifest encoder and hot-set bundle checks use Vesper
in both Cargo configurations. Rust retains CAS reads and writes. The
manifest identifies the guest layout independently of the restore address.
Run `aspect ci flip-gate -- aether-bundle --portable` to compare the
encoder and metadata checks against their Rust test oracles.

After validating the map, emit one `snapshot_manifest_header` followed
by a `snapshot_manifest_slot` and one or more `snapshot_manifest_pages`
batches for each slot. Append the returned byte count from each call
to the output. A refusal leaves the caller's buffer unchanged. Use
`snapshot_manifest_capacity` to size page batches for the available
output space. The canonical AMF1 format includes every page identity,
slot ID, guest interval and permission. It omits the VM ID and host
address, allowing a restore at a different location.

`snapshot_hotset_entry` accepts only the canonical `hotset-` prefix
followed by a decimal `u32` slot ID with no leading zeros.

Build a table of `u64` pairs containing the slot ID and page count in
snapshot order. If several VMs use the same slot ID, the first match
determines its page count. Before saving a bundle, call
`snapshot_hotset_record` for each recording to check both values.

On restore, `snapshot_same_object` compares the manifest's artifact
domain, blob kind, length and full digest. Page offsets are separate
from object identity. For each remaining child, `snapshot_hotset_child`
checks the canonical name and blob kind, looks up the slot's page count
and checks the byte limit before the store opens the blob.

## Rust adapter and tests

Both Cargo configurations use Vesper for snapshot validation, slot
selection and fault lookup. The adapter converts metadata in batches of up to
256 pages. Vesper builds the index once, storing 48 bytes per slot,
and owns the page mappings. `CasSlotSource` borrows the selected slot
and queries page indices directly. A zero fill needs no page allocation.
Every other fill rechecks the artifact. Linux x86-64 with `vesper-port` uses the [Vesper
artifact reader](../artifact/README.md) for verified CAS access. Other
platforms and the default build retain the Rust reader.

The Linux integration test records faults, persists the hot set, reopens
the store and restores the same snapshot under a different VM ID and
host address. It checks that a private write stays private and verifies
which pages still fault after prefetch in both COPY and CONTINUE modes.

```
vesper test crates/vesper-aether/vesper/snapshot
aspect ci flip-gate -- aether-snapshot-map --portable
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --lib snapshot_port::
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --test snapshot --test hotset_store
VESPER_REQUIRE_UFFD=1 cargo +1.100.0 test --locked -p vesper-aether --features vesper-port,uffd --test shared_memfd recorded_bundle_prefetches_a_relocated_snapshot
bazel test --config=stage2-ports //crates/vesper-aether:port_snapshot_test //crates/vesper-aether:port_hotset_store_test
```

The map ABBA workload validates and materializes 64 VM slots of 64 pages
each, all sharing one immutable host span. The fault workload queries the
last byte of each of 256 shuffled slots across four VMs, with validation
outside the timed windows. The manifest workload encodes
one 1,024-page private slot and one 1,024-page shared slot, with the
validation pass outside the timed windows. The bundle workload builds
the slot table and validates 256 hot-set children without disk I/O.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_snapshot_ -- --ignored --nocapture --test-threads=1
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_bundle_children -- --ignored --nocapture --test-threads=1
```
