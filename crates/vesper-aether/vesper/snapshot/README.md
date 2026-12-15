# Snapshot metadata and fault addresses

`@vesper/aether-snapshot` checks 4 KiB guest page metadata before the
caller clones page vectors or reads any content. All ranges use an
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
4. Call `snapshot_overlaps` once with those checked slots in the same
   order. Within one VM, IDs must be unique and guest ranges disjoint.
   Host ranges may coincide only for identical shared read-only spans.
   Adjacent ranges may touch. On success the caller can retain the
   immutable map for resolution.

For repeated lookups, keep one immutable row per validated slot in
input order. Each row has four `u64` words holding the VM ID, slot ID,
guest start and exclusive guest end. `snapshot_locate` takes this table
and a VM ID. With `SnapshotQuery::SlotId` it returns the slot index and
the first page. With `SnapshotQuery::Fault` it returns the slot index,
page index and aligned guest address for a byte address. A missing VM,
hole, exclusive end or partial row returns `None`.

Use `snapshot_gpa` to convert a page index to an address within a
validated slot. It rejects the exclusive end and reports multiplication
and addition overflow. `snapshot_end` checks standalone ranges.

## Portable hot-set manifests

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

The Cargo `vesper-port` adapter converts metadata in batches of up to
256 pages. It builds the lookup table once, using 32 bytes per slot.
The Rust host owns the page vectors. Linux x86-64 uses the [Vesper
artifact reader](../artifact/README.md) for verified CAS access. Other
platforms and the default build retain the Rust reader.

The Linux integration test records faults, persists the hot set, reopens
the store and restores the same snapshot under a different VM ID and
host address. It checks that a private write stays private and verifies
which pages still fault after prefetch in both COPY and CONTINUE modes.

```
vesper test crates/vesper-aether/vesper/snapshot
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --lib snapshot_port::
cargo +1.100.0 test --locked -p vesper-aether --features vesper-port --test snapshot --test hotset_store
VESPER_REQUIRE_UFFD=1 cargo +1.100.0 test --locked -p vesper-aether --features vesper-port,uffd --test shared_memfd recorded_bundle_prefetches_a_relocated_snapshot
bazel test --config=stage2-ports //crates/vesper-aether:port_snapshot_test //crates/vesper-aether:port_hotset_store_test
```

The map ABBA workload validates and materializes 64 VM slots of 64 pages
each, all sharing one immutable host span. The manifest workload encodes
one 1,024-page private slot and one 1,024-page shared slot, with the
validation pass outside the timed windows. The bundle workload builds
the slot table and validates 256 hot-set children without disk I/O.

```
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_snapshot_ -- --ignored --nocapture --test-threads=1
taskset -c 6 cargo +1.100.0 test --release --locked -p vesper-aether --features vesper-port,uffd --lib abba_bundle_children -- --ignored --nocapture --test-threads=1
```
