//! Snapshot metadata adapter. Keep the ABI conversion bounded, including
//! for a private slot with one million zero pages. Do not read any CAS files
//! or materialize mappings until both validation passes succeed.
#[cfg(test)]
use crate::Permission;
use crate::binding::{
    snapshot_index_build, snapshot_index_empty, snapshot_index_query, snapshot_limits,
    snapshot_mapping_at, snapshot_mappings_append, snapshot_mappings_new, snapshot_pages,
    snapshot_slot,
};
use crate::port_types::{SnapshotBlob, SnapshotLimits, SnapshotPage, SnapshotSlot};
use crate::{CasPage, Error, Limits, PageMapping, SlotSnapshot};
use vesper_loom_cas::{Domain, ObjectKind};

const BATCH_PAGES: usize = 256;
const CEILING: SnapshotLimits = SnapshotLimits {
    slots: Limits::MAX_SLOTS as u64,
    pages: Limits::MAX_PAGES as u64,
    guest_bytes: Limits::MAX_GUEST_BYTES,
    blob_bytes: Limits::MAX_BLOB_BYTES,
    pair_checks: Limits::MAX_PAIR_CHECKS as u64,
};

impl From<Limits> for SnapshotLimits {
    fn from(limits: Limits) -> Self {
        Self {
            slots: limits.slots as u64,
            pages: limits.pages as u64,
            guest_bytes: limits.guest_bytes,
            blob_bytes: limits.blob_bytes,
            pair_checks: limits.pair_checks as u64,
        }
    }
}

impl TryFrom<SnapshotBlob> for CasPage {
    type Error = Error;

    fn try_from(blob: SnapshotBlob) -> Result<Self, Error> {
        if !blob.artifact_blob {
            return Err(Error::InvalidIdentity);
        }
        let words = [blob.digest0, blob.digest1, blob.digest2, blob.digest3].map(u64::to_le_bytes);
        let digest = words
            .as_flattened()
            .try_into()
            .expect("BLAKE3 identity has four words");
        Ok(Self {
            object: vesper_loom_cas::ObjectId {
                domain: Domain::Artifact,
                kind: ObjectKind::Blob,
                digest: vesper_loom_cas::Digest(digest),
            },
            object_len: blob.length,
            offset: blob.offset,
        })
    }
}

pub(super) fn validate(
    input: &[SlotSnapshot],
    requested: Limits,
) -> Result<crate::SnapshotMap, Error> {
    let limits = SnapshotLimits::from(requested);
    if let Some(error) = snapshot_limits(input.len() as u64, limits, CEILING) {
        return Err(error.into());
    }
    let mut slots = Vec::with_capacity(input.len());
    let mut batch = Vec::with_capacity(BATCH_PAGES);
    let mut total = 0;
    for entry in input {
        let slot = SnapshotSlot::from(entry);
        total = snapshot_slot(slot, limits, total)?;
        for (i, chunk) in entry.pages.chunks(BATCH_PAGES).enumerate() {
            batch.clear();
            batch.extend(chunk.iter().copied().map(SnapshotPage::from));
            let first = (i * BATCH_PAGES) as u64;
            if let Some(error) = snapshot_pages(slot, first, &batch, limits.blob_bytes) {
                return Err(error.into());
            }
        }
        slots.push(slot);
    }
    let mut index = snapshot_index_empty();
    if let Some(error) = snapshot_index_build(&slots, &mut index) {
        return Err(error.into());
    }
    let mut checked = Vec::with_capacity(input.len());
    for (entry, metadata) in input.iter().zip(slots) {
        let mut pages = snapshot_mappings_new(metadata);
        if metadata.shared.is_none() {
            for chunk in entry.pages.chunks(BATCH_PAGES) {
                batch.clear();
                batch.extend(chunk.iter().copied().map(SnapshotPage::from));
                if let Some(error) = snapshot_mappings_append(&mut pages, &batch) {
                    return Err(error.into());
                }
            }
        }
        let slot = entry.slot;
        checked.push(crate::ValidatedSlot {
            slot,
            guest: crate::PageRange::new(slot.guest_start, slot.byte_len)?,
            host: crate::PageRange::new(slot.host_virtual_start, slot.byte_len)?,
            pages,
        });
    }
    Ok(crate::SnapshotMap {
        slots: checked,
        lookup: index,
        limits: requested,
    })
}

impl crate::ValidatedSlot {
    pub(super) fn mapping(&self, index: usize) -> Result<PageMapping, Error> {
        Ok(match snapshot_mapping_at(&self.pages, index as u64)? {
            SnapshotPage::Zero => PageMapping::Zero,
            SnapshotPage::ReadOnly(blob) => PageMapping::ReadOnlyCas(blob.try_into()?),
            SnapshotPage::PrivateCow(blob) => PageMapping::PrivateCow(blob.try_into()?),
        })
    }
}

impl crate::SnapshotMap {
    pub(super) fn locate(
        &self,
        vm: u64,
        query: crate::port_types::SnapshotQuery,
    ) -> Result<(&crate::ValidatedSlot, usize, u64), Error> {
        let (slot, page, aligned) =
            snapshot_index_query(&self.lookup, vm, query).ok_or(Error::UnknownFault)?;
        let index = usize::try_from(slot).map_err(|_| Error::Overflow)?;
        let slot = self.slots.get(index).ok_or(Error::UnknownFault)?;
        Ok((
            slot,
            usize::try_from(page).map_err(|_| Error::Overflow)?,
            aligned,
        ))
    }
}

#[cfg(test)]
mod tests {
    #[cfg(feature = "vesper-port")]
    use std::hint::black_box;

    use super::*;
    use crate::port_types::SnapshotQuery;
    use crate::{MemorySlot, PAGE_SIZE_4K, PageRange, SnapshotMap};
    use vesper_loom_cas::{Digest, ObjectId, blob_id};

    fn slot(object: Option<ObjectId>, count: usize) -> SlotSnapshot {
        let length = count as u64 * PAGE_SIZE_4K;
        let permission = match object {
            Some(object) => Permission::ReadOnlyCas {
                object,
                object_len: length,
                offset: 0,
            },
            None => Permission::Private,
        };
        let pages = (0..count)
            .map(|i| match object {
                None => PageMapping::Zero,
                Some(object) => PageMapping::ReadOnlyCas(CasPage {
                    object,
                    object_len: length,
                    offset: i as u64 * PAGE_SIZE_4K,
                }),
            })
            .collect();
        SlotSnapshot {
            slot: MemorySlot {
                vm_id: 0,
                slot_id: 0,
                guest_start: 0,
                host_virtual_start: 0,
                byte_len: length,
                permission,
            },
            pages,
        }
    }

    fn compare(slots: &[SlotSnapshot], limits: Limits) {
        let rust = SnapshotMap::rust_validate(slots, limits);
        let port = SnapshotMap::validate(slots, limits);
        assert_eq!(rust.as_ref().err(), port.as_ref().err(), "{limits:?}");
        if let (Ok(rust), Ok(port)) = (rust, port) {
            assert_eq!(rust.len(), port.slot_count());
            for (a, b) in rust.iter().zip(port.slots.iter()) {
                assert_eq!(a.slot, b.slot);
                assert_eq!(a.guest, b.guest);
                assert_eq!(a.host, b.host);
                assert_eq!(a.pages.len() as u64, b.pages.as_ref().received());
                for (i, &mapping) in a.pages.iter().enumerate() {
                    assert_eq!(b.mapping(i), Ok(mapping));
                }
                assert_eq!(b.mapping(a.pages.len()), Err(Error::UnknownFault));
            }
        }
    }

    #[test]
    fn half_open_ranges_and_cas_page_arithmetic_match() {
        let max_aligned = u64::MAX - (PAGE_SIZE_4K - 1);
        let values = [
            0,
            1,
            PAGE_SIZE_4K - 1,
            PAGE_SIZE_4K,
            PAGE_SIZE_4K + 1,
            max_aligned - PAGE_SIZE_4K,
            max_aligned,
            u64::MAX,
        ];
        for start in values {
            for length in values {
                assert_eq!(
                    PageRange::new(start, length),
                    PageRange::rust_new(start, length)
                );
                for index in values {
                    let expected = if index >= length {
                        Err(Error::UnknownFault)
                    } else {
                        index
                            .checked_mul(PAGE_SIZE_4K)
                            .and_then(|delta| start.checked_add(delta))
                            .ok_or(Error::Overflow)
                    };
                    assert_eq!(
                        crate::binding::snapshot_gpa(start, length, index).map_err(Error::from),
                        expected
                    );
                }
            }
        }
    }

    #[test]
    fn bounded_batches_check_the_last_mapping_before_overlap_and_copy() {
        let count = BATCH_PAGES + 1;
        let good = slot(Some(blob_id(Domain::Artifact, b"test")), count);
        compare(std::slice::from_ref(&good), Limits::default());
        let mut bad = good.clone();
        for i in [0, BATCH_PAGES - 1, BATCH_PAGES] {
            for mapping in [PageMapping::Zero, good.pages[(i + 1) % count]] {
                bad.pages[i] = mapping;
                compare(&[good.clone(), bad.clone()], Limits::default());
                bad.pages[i] = good.pages[i];
            }
        }
        bad.pages.push(PageMapping::Zero);
        compare(&[bad], Limits::default());
    }

    #[test]
    fn sharing_requires_every_identity_bit_and_an_exact_range() {
        let object = blob_id(Domain::Artifact, b"test");
        let a = slot(Some(object), 1);
        for byte in 0..object.digest.as_bytes().len() {
            let mut changed = *object.digest.as_bytes();
            changed[byte] ^= 1;
            let other = ObjectId {
                digest: Digest(changed),
                ..object
            };
            let mut b = slot(Some(other), 1);
            b.slot.vm_id = 1;
            compare(&[a.clone(), b.clone()], Limits::default());
            b.pages = a.pages.clone();
            compare(&[b], Limits::default());
        }
    }

    #[test]
    fn slot_and_fault_lookup_cover_holes_and_duplicate_ids_across_vms() {
        let mut slots = Vec::new();
        for vm in [0, u64::MAX] {
            for id in [0, 1, u32::MAX] {
                let mut entry = slot(None, 2);
                entry.slot.vm_id = vm;
                entry.slot.slot_id = id;
                entry.slot.guest_start = u64::from(id) * 3 * PAGE_SIZE_4K;
                entry.slot.host_virtual_start = slots.len() as u64 * entry.slot.byte_len;
                slots.push(entry);
            }
        }
        let limits = Limits::default();
        let map = SnapshotMap::validate(&slots, limits).unwrap();
        let rust = SnapshotMap::rust_validate(&slots, limits).unwrap();
        for vm in [0, 1, u64::MAX] {
            for id in [0, 1, 2, u32::MAX] {
                let expected = rust
                    .iter()
                    .find(|s| s.slot.vm_id == vm && s.slot.slot_id == id);
                let selected = map.locate(vm, SnapshotQuery::SlotId(id));
                assert_eq!(
                    selected.map(|(s, _, _)| s.slot),
                    expected.map(|s| s.slot).ok_or(Error::UnknownFault)
                );
            }
            for entry in &rust {
                let start = entry.guest.start();
                let end = entry.guest.end();
                for addr in [
                    start.wrapping_sub(1),
                    start,
                    start + 1,
                    start + PAGE_SIZE_4K,
                    end - 1,
                    end,
                    u64::MAX,
                ] {
                    let expected = rust
                        .iter()
                        .find(|s| s.slot.vm_id == vm && s.guest.contains(addr))
                        .map(|s| {
                            (
                                s.slot,
                                (addr - s.guest.start()) / PAGE_SIZE_4K,
                                addr - addr % PAGE_SIZE_4K,
                            )
                        })
                        .ok_or(Error::UnknownFault);
                    let actual = map
                        .locate(vm, SnapshotQuery::Fault(addr))
                        .map(|(s, page, gpa)| (s.slot, page as u64, gpa));
                    assert_eq!(actual, expected);
                }
            }
        }
        assert_eq!(
            crate::binding::snapshot_locate(&[0], 0, SnapshotQuery::SlotId(0)),
            None
        );
    }

    fn shuffled_slots() -> Vec<SlotSnapshot> {
        const VMS: u32 = 4;
        const PER_VM: u32 = 64;
        const COUNT: u32 = VMS * PER_VM;
        // Independent odd strides permute input and guest order modulo powers of two.
        const INPUT_STRIDE: u32 = 239;
        const ADDRESS_STRIDE: u32 = 41;
        (0..COUNT)
            .map(|n| {
                let permuted = (n * INPUT_STRIDE) % COUNT;
                let mut entry = slot(None, 2);
                entry.slot.vm_id = u64::from(permuted % VMS);
                entry.slot.slot_id = permuted / VMS;
                let position = (entry.slot.slot_id * ADDRESS_STRIDE) % PER_VM;
                // Leave a single page hole after each slot.
                entry.slot.guest_start = u64::from(position) * (entry.slot.byte_len + PAGE_SIZE_4K);
                entry.slot.host_virtual_start = u64::from(n) * entry.slot.byte_len;
                entry
            })
            .collect()
    }

    #[test]
    fn snapshot_differential() {
        let limits = Limits::default();
        let mut cases = 0;
        let object = blob_id(Domain::Artifact, b"snapshot gate");
        for count in [1, 2, BATCH_PAGES - 1, BATCH_PAGES, BATCH_PAGES + 1] {
            for backing in [None, Some(object)] {
                let base = slot(backing, count);
                let last = base.slot.byte_len - PAGE_SIZE_4K;
                let aligned_max = u64::MAX - (PAGE_SIZE_4K - 1);
                for guest in [0, 1, PAGE_SIZE_4K, aligned_max - last, u64::MAX] {
                    for host in [0, 1, last, aligned_max, u64::MAX] {
                        for length in [0, 1, base.slot.byte_len, last, u64::MAX] {
                            let mut current = base.clone();
                            current.slot.guest_start = guest;
                            current.slot.host_virtual_start = host;
                            current.slot.byte_len = length;
                            compare(&[current], limits);
                            cases += 1;
                        }
                    }
                }
            }
        }
        let slots = shuffled_slots();
        let rust = SnapshotMap::rust_validate(&slots, limits).unwrap();
        let map = SnapshotMap::validate(&slots, limits).unwrap();
        for vm in [0, 1, 2, 3, 4, u64::MAX] {
            for entry in &rust {
                let id = entry.slot.slot_id;
                let expected = rust
                    .iter()
                    .find(|row| row.slot.vm_id == vm && row.slot.slot_id == id);
                let got = map.locate(vm, SnapshotQuery::SlotId(id));
                assert_eq!(
                    got.map(|(row, _, _)| row.slot),
                    expected.map(|row| row.slot).ok_or(Error::UnknownFault)
                );
                cases += 1;
                for addr in [
                    entry.guest.start().wrapping_sub(1),
                    entry.guest.start(),
                    entry.guest.start() + PAGE_SIZE_4K,
                    entry.guest.end() - 1,
                    entry.guest.end(),
                    u64::MAX,
                ] {
                    let expected = rust
                        .iter()
                        .find(|row| row.slot.vm_id == vm && row.guest.contains(addr))
                        .map(|row| {
                            let index = ((addr - row.guest.start()) / PAGE_SIZE_4K) as usize;
                            (
                                row.slot,
                                index,
                                addr - addr % PAGE_SIZE_4K,
                                row.pages[index],
                            )
                        })
                        .ok_or(Error::UnknownFault);
                    let got = map.locate(vm, SnapshotQuery::Fault(addr)).and_then(
                        |(row, index, aligned)| Ok((row.slot, index, aligned, row.mapping(index)?)),
                    );
                    assert_eq!(got, expected);
                    cases += 1;
                }
            }
        }
        assert_eq!(cases, 12_002);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn shuffled_index_preserves_original_rows_for_both_queries() {
        let slots = shuffled_slots();
        let limits = Limits::default();
        let map = SnapshotMap::validate(&slots, limits).unwrap();
        let rust = SnapshotMap::rust_validate(&slots, limits).unwrap();
        for (i, entry) in rust.iter().enumerate() {
            let vm = entry.slot.vm_id;
            let id = SnapshotQuery::SlotId(entry.slot.slot_id);
            assert_eq!(
                snapshot_index_query(&map.lookup, vm, id),
                Some((i as u64, 0, entry.guest.start()))
            );
            let last = entry.guest.end() - 1;
            assert_eq!(
                snapshot_index_query(&map.lookup, vm, SnapshotQuery::Fault(last)),
                Some((i as u64, 1, entry.guest.start() + PAGE_SIZE_4K))
            );
            assert_eq!(
                snapshot_index_query(&map.lookup, vm, SnapshotQuery::Fault(entry.guest.end())),
                None
            );
        }
    }

    #[test]
    fn compare_overlaps_permissions_and_budget_precedence() {
        let good = Some(blob_id(Domain::Artifact, b"test"));
        let bad = Some(blob_id(Domain::Source, b"test"));
        let defaults = Limits::default();
        for first in [None, good] {
            let a = slot(first, 2);
            for second in [None, good, bad] {
                for vm in [0, 1] {
                    for id in [0, 1] {
                        for guest in [0, 1, PAGE_SIZE_4K, a.slot.byte_len] {
                            for host in [
                                0,
                                PAGE_SIZE_4K,
                                a.slot.byte_len,
                                u64::MAX - (PAGE_SIZE_4K - 1),
                            ] {
                                let mut b = slot(second, 2);
                                b.slot.vm_id = vm;
                                b.slot.slot_id = id;
                                b.slot.guest_start = guest;
                                b.slot.host_virtual_start = host;
                                let slots = [a.clone(), b];
                                for limits in [
                                    defaults,
                                    Limits {
                                        pages: 3,
                                        ..defaults
                                    },
                                    Limits {
                                        pair_checks: 0,
                                        ..defaults
                                    },
                                    Limits {
                                        blob_bytes: PAGE_SIZE_4K,
                                        ..defaults
                                    },
                                ] {
                                    compare(&slots, limits);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_snapshot_fault_lookup() {
        let slots = shuffled_slots();
        let limits = Limits::default();
        let map = SnapshotMap::validate(&slots, limits).unwrap();
        let rust = SnapshotMap::rust_validate(&slots, limits).unwrap();
        let faults: Vec<_> = rust
            .iter()
            .map(|s| (s.slot.vm_id, s.guest.end() - 1))
            .collect();
        let baseline = |vm, addr| {
            let entry = rust
                .iter()
                .find(|s| s.slot.vm_id == vm && s.guest.contains(addr))
                .unwrap();
            (
                entry.slot.slot_id,
                (addr - entry.guest.start()) / PAGE_SIZE_4K,
                addr - addr % PAGE_SIZE_4K,
            )
        };
        let candidate = |vm, addr| {
            let (entry, page, aligned) = map.locate(vm, SnapshotQuery::Fault(addr)).unwrap();
            (entry.slot.slot_id, page as u64, aligned)
        };
        for &(vm, addr) in &faults {
            assert_eq!(baseline(vm, addr), candidate(vm, addr));
        }
        let run = |lookup: &dyn Fn(u64, u64) -> (u32, u64, u64)| {
            black_box(&faults).iter().fold(0, |sum, &(vm, addr)| {
                let (slot, page, aligned) = lookup(vm, addr);
                sum ^ u64::from(slot) ^ page ^ aligned
            })
        };
        crate::port_abba::gate(
            "snapshot_fault_lookup",
            || run(&baseline),
            || run(&candidate),
        );
    }

    #[cfg(feature = "vesper-port")]
    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    fn abba_snapshot_map() {
        let shared = slot(Some(blob_id(Domain::Artifact, b"test")), 64);
        let slots: Vec<_> = (0..64)
            .map(|id| {
                let mut entry = shared.clone();
                entry.slot.vm_id = id;
                entry
            })
            .collect();
        let limits = Limits::default();
        compare(&slots, limits);
        crate::port_abba::gate(
            "snapshot_map",
            || {
                SnapshotMap::rust_validate(black_box(&slots), limits)
                    .unwrap()
                    .len() as u64
            },
            || {
                SnapshotMap::validate(black_box(&slots), limits)
                    .unwrap()
                    .slot_count() as u64
            },
        );
    }
}
