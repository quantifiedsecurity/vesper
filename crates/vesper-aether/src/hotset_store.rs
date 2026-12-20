//! Hot sets persisted next to the CAS snapshot (§37.1.3).
//!
//! A CAS snapshot is a set of [`SlotSnapshot`]s whose pages are Loom CAS
//! objects. [`persist_hot_sets`] stores, in the same store:
//!
//! - the snapshot *manifest*: a canonical encoding of every slot's guest
//!   layout, permission and page identities (not its host virtual address or
//!   VM id, which differ between restores of the same snapshot), and
//! - one encoded [`HotSet`] per slot that has one,
//!
//! and binds them in a CAS tree (`manifest`, `hotset-<slot_id>`), the
//! *bundle*, whose identity names "this snapshot with these hot sets". A new
//! recording makes a new bundle; nothing is overwritten.
//!
//! [`load_hot_sets`] treats the bundle as untrusted input: it must be an
//! artifact tree with exactly a manifest and well-formed `hotset-<n>`
//! entries, the manifest must be byte-for-byte the manifest of the snapshot
//! the caller is restoring (a hot set recorded for another snapshot is
//! [`HotSetStoreError::ForeignSnapshot`]), every slot named must exist, sizes
//! are bounded before any blob is read, every blob is verified by the store,
//! and every hot set is fully validated against its slot's page count.
#![forbid(unsafe_code)]

use crate::hotset::{HEADER_BYTES, HotSet, HotSetError, INDEX_BYTES, MAX_HOT_PAGES};
use crate::port_types::BundleFault;
use crate::{Limits, SlotSnapshot, SnapshotMap};
use std::collections::BTreeMap;
use vesper_loom_cas::{CasError, Domain, ObjectId, ObjectKind, Store, Tree, TreeError, blob_id};

/// The bundle entry holding the snapshot manifest.
pub const MANIFEST_ENTRY: &str = "manifest";
const HOTSET_PREFIX: &str = "hotset-";
/// Largest encoded hot set accepted (16-byte header, 4 bytes per page).
const MAX_HOTSET_BYTES: u64 = (HEADER_BYTES + INDEX_BYTES * MAX_HOT_PAGES) as u64;

#[derive(Debug)]
pub enum HotSetStoreError {
    /// The slots are not a valid snapshot.
    Snapshot(crate::Error),
    Cas(CasError),
    Tree(TreeError),
    HotSet {
        slot_id: u32,
        error: HotSetError,
    },
    /// A hot set for a slot the snapshot does not have.
    UnknownSlot(u32),
    /// A hot set whose page count differs from its slot's.
    PageCount {
        slot_id: u32,
    },
    /// The bundle id is not an artifact-domain tree.
    NotABundle,
    MissingManifest,
    /// The bundle's manifest is not this snapshot's.
    ForeignSnapshot,
    /// An entry that is not `manifest` or a canonical `hotset-<slot_id>` file.
    UnexpectedEntry(String),
    /// An entry larger than any valid manifest or hot set.
    Oversized(String),
}
impl From<CasError> for HotSetStoreError {
    fn from(value: CasError) -> Self {
        Self::Cas(value)
    }
}
impl From<TreeError> for HotSetStoreError {
    fn from(value: TreeError) -> Self {
        Self::Tree(value)
    }
}

/// The bundle and manifest identities a persist produced.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PersistedHotSets {
    pub bundle: ObjectId,
    pub manifest: ObjectId,
}

#[cfg(test)]
fn put_str(out: &mut Vec<u8>, s: &str) {
    out.push(s.len() as u8);
    out.extend_from_slice(s.as_bytes());
}
#[cfg(test)]
fn put_object(out: &mut Vec<u8>, id: &ObjectId) {
    put_str(out, id.domain.as_str());
    put_str(out, id.kind.as_str());
    out.extend_from_slice(id.digest.as_bytes());
}

/// The canonical manifest of a snapshot: for every slot (in the given order)
/// its id, guest range, permission and page identities. Validates the slots
/// as a [`SnapshotMap`] first.
pub fn snapshot_manifest(slots: &[SlotSnapshot]) -> Result<Vec<u8>, HotSetStoreError> {
    SnapshotMap::validate(slots, Limits::default()).map_err(HotSetStoreError::Snapshot)?;
    encode_manifest(slots).ok_or(HotSetStoreError::Snapshot(crate::Error::Budget))
}

// The snapshot map was validated above. Reuse a page of staging space
// across all slots and append each record only after it was fully encoded.
fn encode_manifest(slots: &[SlotSnapshot]) -> Option<Vec<u8>> {
    use crate::binding::{
        snapshot_manifest_capacity, snapshot_manifest_header, snapshot_manifest_pages,
        snapshot_manifest_slot,
    };
    use crate::port_types::{SnapshotPage, SnapshotSlot};

    let mut bytes = [0; crate::PAGE_BYTES];
    let capacity = snapshot_manifest_capacity(bytes.len() as u64) as usize;
    let mut batch = Vec::with_capacity(capacity);
    let mut out = Vec::new();
    let n = snapshot_manifest_header(slots.len() as u32, &mut bytes)?;
    out.extend_from_slice(bytes.get(..n as usize)?);
    for slot in slots {
        let n = snapshot_manifest_slot(SnapshotSlot::from(slot), &mut bytes)?;
        out.extend_from_slice(bytes.get(..n as usize)?);
        for chunk in slot.pages.chunks(capacity) {
            batch.clear();
            batch.extend(chunk.iter().copied().map(SnapshotPage::from));
            let n = snapshot_manifest_pages(&batch, &mut bytes)?;
            out.extend_from_slice(bytes.get(..n as usize)?);
        }
    }
    Some(out)
}

#[cfg(test)]
fn rust_manifest(slots: &[SlotSnapshot]) -> Vec<u8> {
    use crate::{PageMapping, Permission};
    const MANIFEST_MAGIC: &[u8; 4] = b"AMF1";
    // Manifest tags of a slot's permission.
    const PERMISSION_PRIVATE: u8 = 0;
    const PERMISSION_READ_ONLY_CAS: u8 = 1;
    // Manifest tags of a page mapping.
    const PAGE_ZERO: u8 = 0;
    const PAGE_READ_ONLY_CAS: u8 = 1;
    const PAGE_PRIVATE_COW: u8 = 2;

    let mut out = Vec::new();
    out.extend_from_slice(MANIFEST_MAGIC);
    out.extend_from_slice(&(slots.len() as u32).to_le_bytes());
    for s in slots {
        out.extend_from_slice(&s.slot.slot_id.to_le_bytes());
        out.extend_from_slice(&s.slot.guest_start.to_le_bytes());
        out.extend_from_slice(&s.slot.byte_len.to_le_bytes());
        match s.slot.permission {
            Permission::Private => out.push(PERMISSION_PRIVATE),
            Permission::ReadOnlyCas {
                object,
                object_len,
                offset,
            } => {
                out.push(PERMISSION_READ_ONLY_CAS);
                put_object(&mut out, &object);
                out.extend_from_slice(&object_len.to_le_bytes());
                out.extend_from_slice(&offset.to_le_bytes());
            }
        }
        out.extend_from_slice(&(s.pages.len() as u32).to_le_bytes());
        for p in &s.pages {
            let (tag, page) = match p {
                PageMapping::Zero => (PAGE_ZERO, None),
                PageMapping::ReadOnlyCas(c) => (PAGE_READ_ONLY_CAS, Some(c)),
                PageMapping::PrivateCow(c) => (PAGE_PRIVATE_COW, Some(c)),
            };
            out.push(tag);
            if let Some(c) = page {
                put_object(&mut out, &c.object);
                out.extend_from_slice(&c.object_len.to_le_bytes());
                out.extend_from_slice(&c.offset.to_le_bytes());
            }
        }
    }
    out
}

impl BundleFault {
    fn into_store_error(self, name: &str) -> HotSetStoreError {
        match self {
            Self::UnknownSlot(id) => HotSetStoreError::UnknownSlot(id),
            Self::PageCount(slot_id) => HotSetStoreError::PageCount { slot_id },
            Self::UnexpectedEntry => HotSetStoreError::UnexpectedEntry(name.to_owned()),
            Self::Oversized => HotSetStoreError::Oversized(name.to_owned()),
        }
    }
}

#[cfg(test)]
struct RustSlots<'a>(&'a [SlotSnapshot]);

#[cfg(test)]
impl<'a> RustSlots<'a> {
    fn new(slots: &'a [SlotSnapshot]) -> Self {
        Self(slots)
    }

    fn pages(&self, slot_id: u32) -> Result<usize, BundleFault> {
        self.0
            .iter()
            .find(|s| s.slot.slot_id == slot_id)
            .map(|s| s.pages.len())
            .ok_or(BundleFault::UnknownSlot(slot_id))
    }

    fn record(&self, id: u32, count: usize) -> Result<(), BundleFault> {
        if self.pages(id)? != count {
            return Err(BundleFault::PageCount(id));
        }
        Ok(())
    }

    fn child(&self, name: &str, blob: bool, length: u64) -> Result<(u32, usize), BundleFault> {
        let id = rust_entry(name)
            .filter(|_| blob)
            .ok_or(BundleFault::UnexpectedEntry)?;
        let pages = self.pages(id)?;
        if length > MAX_HOTSET_BYTES {
            return Err(BundleFault::Oversized);
        }
        Ok((id, pages))
    }
}

struct BundleSlots(Vec<u64>);

impl BundleSlots {
    // Keep input order to preserve first-match semantics across VMs.
    fn new(slots: &[SlotSnapshot]) -> Self {
        Self(
            slots
                .iter()
                .flat_map(|s| [u64::from(s.slot.slot_id), s.pages.len() as u64])
                .collect(),
        )
    }

    fn record(&self, id: u32, count: usize) -> Result<(), BundleFault> {
        match crate::binding::snapshot_hotset_record(&self.0, id, count as u64) {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    fn child(&self, name: &str, blob: bool, length: u64) -> Result<(u32, usize), BundleFault> {
        let (id, pages) = crate::binding::snapshot_hotset_child(
            &self.0,
            name.as_bytes(),
            blob,
            length,
            MAX_HOTSET_BYTES,
        )?;
        Ok((id, pages as usize))
    }
}

#[cfg(test)]
fn rust_manifest_matches(want: ObjectId, expected: u64, actual: ObjectId, size: u64) -> bool {
    actual.kind == ObjectKind::Blob && size == expected && actual == want
}

fn manifest_matches(want: ObjectId, expected: u64, actual: ObjectId, size: u64) -> bool {
    use crate::{CasPage, port_types::SnapshotBlob};
    let blob = |object, object_len| {
        SnapshotBlob::from(CasPage {
            object,
            object_len,
            offset: 0,
        })
    };
    crate::binding::snapshot_same_object(blob(want, expected), blob(actual, size))
}

/// Stores the snapshot manifest and `hot` (slot id -> hot set) and returns
/// the bundle binding them.
pub fn persist_hot_sets(
    store: &Store,
    slots: &[SlotSnapshot],
    hot: &BTreeMap<u32, HotSet>,
) -> Result<PersistedHotSets, HotSetStoreError> {
    let manifest = snapshot_manifest(slots)?;
    let sizes = BundleSlots::new(slots);
    for (&slot_id, set) in hot {
        sizes
            .record(slot_id, set.page_count())
            .map_err(|e| e.into_store_error(&format!("{HOTSET_PREFIX}{slot_id}")))?;
    }
    let mut tree = Tree::new(Domain::Artifact);
    let m = store.put_blob(Domain::Artifact, &manifest)?;
    tree.insert_file(MANIFEST_ENTRY, m.id, m.size, false)?;
    for (slot_id, set) in hot {
        let blob = store.put_blob(Domain::Artifact, &set.encode())?;
        tree.insert_file(
            &format!("{HOTSET_PREFIX}{slot_id}"),
            blob.id,
            blob.size,
            false,
        )?;
    }
    let bundle = store.put_tree(&tree)?;
    Ok(PersistedHotSets {
        bundle: bundle.id,
        manifest: m.id,
    })
}

/// `hotset-<n>` with `n` in canonical decimal form, or `None`.
#[cfg(test)]
fn rust_entry(name: &str) -> Option<u32> {
    let n: u32 = name.strip_prefix(HOTSET_PREFIX)?.parse().ok()?;
    (format!("{HOTSET_PREFIX}{n}") == name).then_some(n)
}

/// Reads the hot sets of `bundle` for the snapshot `slots` (see the module
/// docs for what is checked).
pub fn load_hot_sets(
    store: &Store,
    bundle: &ObjectId,
    slots: &[SlotSnapshot],
) -> Result<BTreeMap<u32, HotSet>, HotSetStoreError> {
    if bundle.domain != Domain::Artifact || bundle.kind != ObjectKind::Tree {
        return Err(HotSetStoreError::NotABundle);
    }
    let expected = snapshot_manifest(slots)?;
    let tree = store.read_tree(bundle)?;
    let entry = tree
        .get(MANIFEST_ENTRY)
        .ok_or(HotSetStoreError::MissingManifest)?;
    let want = blob_id(Domain::Artifact, &expected);
    if !manifest_matches(
        want,
        expected.len() as u64,
        tree.child_id(entry),
        entry.size,
    ) {
        return Err(HotSetStoreError::ForeignSnapshot);
    }
    let sizes = BundleSlots::new(slots);
    let mut out = BTreeMap::new();
    for (name, entry) in tree.entries() {
        if name == MANIFEST_ENTRY {
            continue;
        }
        let (slot_id, pages) = sizes
            .child(
                name,
                entry.kind.object_kind() == ObjectKind::Blob,
                entry.size,
            )
            .map_err(|e| e.into_store_error(name))?;
        let bytes = store.read_blob(&tree.child_id(entry))?;
        let set = HotSet::decode(&bytes, pages)
            .map_err(|error| HotSetStoreError::HotSet { slot_id, error })?;
        out.insert(slot_id, set);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{CasPage, MemorySlot, PAGE_SIZE_4K, PageMapping, Permission};
    #[cfg(feature = "vesper-port")]
    use std::hint::black_box;

    fn entries(count: usize) -> Vec<SlotSnapshot> {
        let object = blob_id(Domain::Artifact, b"manifest differential");
        let length = count as u64 * PAGE_SIZE_4K;
        let object_len = length + PAGE_SIZE_4K;
        let mut slots = Vec::new();
        for shared in [false, true] {
            let permission = if shared {
                Permission::ReadOnlyCas {
                    object,
                    object_len,
                    offset: PAGE_SIZE_4K,
                }
            } else {
                Permission::Private
            };
            let pages = (0..count)
                .map(|index| {
                    let p = CasPage {
                        object,
                        object_len,
                        offset: (index as u64 + 1) * PAGE_SIZE_4K,
                    };
                    if shared {
                        PageMapping::ReadOnlyCas(p)
                    } else if index % 2 == 0 {
                        PageMapping::Zero
                    } else {
                        PageMapping::PrivateCow(p)
                    }
                })
                .collect();
            slots.push(SlotSnapshot {
                slot: MemorySlot {
                    vm_id: 17,
                    slot_id: if shared { u32::MAX } else { 0 },
                    guest_start: if shared { length } else { 0 },
                    host_virtual_start: if shared { 0 } else { length },
                    byte_len: length,
                    permission,
                },
                pages,
            });
        }
        slots
    }

    #[test]
    fn bundle_differential() {
        let mut cases = 0;
        let capacity = crate::binding::snapshot_manifest_capacity(crate::PAGE_SIZE_4K) as usize;
        for count in 1..=capacity * 3 {
            let mut slots = entries(count);
            for _ in 0..2 {
                assert_eq!(snapshot_manifest(&slots).unwrap(), rust_manifest(&slots));
                cases += 1;
                slots.reverse();
            }
        }
        let mut slots = entries(3);
        let mut duplicate = entries(9).remove(0);
        duplicate.slot.vm_id = 1;
        slots.push(duplicate);
        for _ in 0..2 {
            let rust = RustSlots::new(&slots);
            let port = BundleSlots::new(&slots);
            for id in (0..=255).chain([u32::MAX - 1, u32::MAX]) {
                for size in [0, 1, 3, 9, usize::MAX] {
                    assert_eq!(port.record(id, size), rust.record(id, size));
                    cases += 1;
                }
                for suffix in ["", "0", "+", " ", "é", "\0"] {
                    let name = format!("{HOTSET_PREFIX}{id}{suffix}");
                    assert_eq!(
                        crate::binding::snapshot_hotset_entry(name.as_bytes()),
                        rust_entry(&name)
                    );
                    cases += 1;
                    for blob in [false, true] {
                        for bytes in [0, MAX_HOTSET_BYTES, MAX_HOTSET_BYTES + 1, u64::MAX] {
                            assert_eq!(
                                port.child(&name, blob, bytes),
                                rust.child(&name, blob, bytes)
                            );
                            cases += 1;
                        }
                    }
                }
            }
            slots.reverse();
        }
        assert_eq!(cases, 30_444 + 6 * capacity);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn manifests_match_across_batches_slot_orders_and_permissions() {
        let n = crate::binding::snapshot_manifest_capacity(crate::PAGE_SIZE_4K) as usize;
        for count in [1, n - 1, n, n + 1, 2 * n + 1, 4095] {
            let mut slots = entries(count);
            assert_eq!(snapshot_manifest(&slots).unwrap(), rust_manifest(&slots));
            slots.reverse();
            assert_eq!(snapshot_manifest(&slots).unwrap(), rust_manifest(&slots));
        }
    }

    #[test]
    fn canonical_names_match_for_malformed_suffixes_and_overflow() {
        for value in [0, 1, 9, 10, 100, u32::MAX - 1, u32::MAX] {
            for suffix in ["", "0", "!", " ", "é", "\0"] {
                let name = format!("{HOTSET_PREFIX}{value}{suffix}");
                assert_eq!(
                    crate::binding::snapshot_hotset_entry(name.as_bytes()),
                    rust_entry(&name)
                );
            }
            for prefix in [
                "",
                HOTSET_PREFIX,
                "hotset-+",
                "hotset-0",
                "hotset--",
                "hotset- ",
            ] {
                let name = format!("{prefix}{value}");
                assert_eq!(
                    crate::binding::snapshot_hotset_entry(name.as_bytes()),
                    rust_entry(&name)
                );
            }
        }
    }

    #[test]
    #[cfg(feature = "vesper-port")]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_snapshot_manifest() {
        let slots = entries(1024);
        assert_eq!(snapshot_manifest(&slots).unwrap(), rust_manifest(&slots));
        crate::port_abba::gate(
            "snapshot_manifest",
            || black_box(rust_manifest(black_box(&slots))).len() as u64,
            || black_box(encode_manifest(black_box(&slots)).unwrap()).len() as u64,
        );
    }
    #[test]
    fn metadata_checks_match_for_nested_entries_and_unknown_slots() {
        let mut slots = entries(3);
        let mut duplicate = entries(9).remove(0);
        duplicate.slot.vm_id = 1;
        slots.push(duplicate);
        for _ in 0..2 {
            let rust = RustSlots::new(&slots);
            let port = BundleSlots::new(&slots);
            for id in [0, 1, u32::MAX] {
                for count in [0, 1, 3, 9, usize::MAX] {
                    assert_eq!(port.record(id, count), rust.record(id, count));
                }
                for name in [
                    format!("{HOTSET_PREFIX}{id}"),
                    format!("{HOTSET_PREFIX}0{id}"),
                    format!("{id}"),
                ] {
                    for is_blob in [true, false] {
                        for len in [0, MAX_HOTSET_BYTES, MAX_HOTSET_BYTES + 1, u64::MAX] {
                            assert_eq!(
                                port.child(&name, is_blob, len),
                                rust.child(&name, is_blob, len)
                            );
                        }
                    }
                }
            }
            slots.reverse();
        }
    }

    #[test]
    fn manifest_identity_compares_domain_kind_length_and_every_digest_byte() {
        use vesper_loom_cas::Digest;
        let want = blob_id(Domain::Artifact, b"manifest");
        let expected = 1024;
        for i in 0..want.digest.as_bytes().len() {
            let mut digest = *want.digest.as_bytes();
            digest[i] ^= 1;
            for actual in [
                want,
                ObjectId {
                    digest: Digest(digest),
                    ..want
                },
                ObjectId {
                    kind: ObjectKind::Tree,
                    ..want
                },
                ObjectId {
                    domain: Domain::Source,
                    ..want
                },
            ] {
                for length in [0, expected - 1, expected, expected + 1, u64::MAX] {
                    assert_eq!(
                        manifest_matches(want, expected, actual, length),
                        rust_manifest_matches(want, expected, actual, length)
                    );
                }
            }
        }
    }

    #[test]
    #[cfg(feature = "vesper-port")]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_bundle_children() {
        let base = entries(1).remove(0);
        let mut slots = Vec::new();
        let mut names = Vec::new();
        for id in 0..256 {
            let mut slot = base.clone();
            slot.slot.slot_id = id;
            let address = u64::from(id) * PAGE_SIZE_4K;
            slot.slot.guest_start = address;
            slot.slot.host_virtual_start = address;
            slots.push(slot);
            names.push(format!("{HOTSET_PREFIX}{id}"));
        }
        SnapshotMap::validate(&slots, Limits::default()).unwrap();
        let rust = || {
            let check = RustSlots::new(black_box(&slots));
            names
                .iter()
                .map(|name| {
                    let (id, pages) = check
                        .child(black_box(name), true, MAX_HOTSET_BYTES)
                        .unwrap();
                    u64::from(id) + pages as u64
                })
                .sum::<u64>()
        };
        let port = || {
            let check = BundleSlots::new(black_box(&slots));
            names
                .iter()
                .map(|name| {
                    let (id, pages) = check
                        .child(black_box(name), true, MAX_HOTSET_BYTES)
                        .unwrap();
                    u64::from(id) + pages as u64
                })
                .sum::<u64>()
        };
        assert_eq!(rust(), port());
        crate::port_abba::gate("bundle_children", rust, port);
    }
}
