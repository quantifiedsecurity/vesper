//! Real userfaultfd lazy restore (§37.5) where the host permits it.
//!
//! Each test probes first. Where userfaultfd is refused (non-Linux, sysctl
//! `vm.unprivileged_userfaultfd=0` without `CAP_SYS_PTRACE`, seccomp) the test
//! prints the typed reason and passes without claiming the kernel path ran.
//! Set `VESPER_REQUIRE_UFFD=1` to turn that skip into a failure.
use vesper_aether::entropy::CloneEntropy;
use vesper_aether::fork::*;
use vesper_aether::host::*;
use vesper_aether::page_source::{PageFill, PageSource};
use vesper_aether::*;
use vesper_loom_cas::{Domain, Store};

fn available(test: &str) -> bool {
    let probe = probe_userfaultfd();
    match &probe.route {
        Ok(route) => {
            eprintln!("{test}: userfaultfd available via {route:?} ({probe:?})");
            true
        }
        Err(reason) => {
            assert!(
                std::env::var_os("VESPER_REQUIRE_UFFD").is_none(),
                "{test}: VESPER_REQUIRE_UFFD set but userfaultfd unavailable: {reason:?}"
            );
            eprintln!("{test}: userfaultfd UNAVAILABLE, kernel path not exercised: {probe:?}");
            false
        }
    }
}

fn patterned(seed: u8) -> Box<[u8; PAGE_BYTES]> {
    let mut b = Box::new([0u8; PAGE_BYTES]);
    for (i, v) in b.iter_mut().enumerate() {
        *v = seed.wrapping_add((i % 251) as u8);
    }
    b
}

#[test]
fn probe_is_typed_everywhere() {
    let probe = probe_userfaultfd();
    if cfg!(not(target_os = "linux")) {
        assert_eq!(probe.route, Err(Unavailable::UnsupportedPlatform));
    }
    if let Err(Unavailable::UserfaultfdDenied { errno, .. }) = &probe.route {
        assert_ne!(*errno, 0);
    }
    available("probe_is_typed_everywhere");
}

#[test]
fn restores_cas_snapshot_pages_on_first_touch() {
    if !available("restores_cas_snapshot_pages_on_first_touch") {
        return;
    }
    let temp = tempfile::tempdir().unwrap();
    let store = Store::open(temp.path()).unwrap();
    let mut blob = Vec::new();
    for seed in [10u8, 20, 30] {
        blob.extend_from_slice(&*patterned(seed));
    }
    let id = store.put_blob(Domain::Artifact, &blob).unwrap().id;
    let page = |n: u64| CasPage {
        object: id,
        object_len: 3 * PAGE_SIZE_4K,
        offset: n * PAGE_SIZE_4K,
    };
    let entries = [SlotSnapshot {
        slot: MemorySlot {
            vm_id: 1,
            slot_id: 0,
            guest_start: 0x10_0000,
            host_virtual_start: 0x7000_0000,
            byte_len: 4 * PAGE_SIZE_4K,
            permission: Permission::Private,
        },
        pages: vec![
            PageMapping::PrivateCow(page(2)),
            PageMapping::Zero,
            PageMapping::PrivateCow(page(0)),
            PageMapping::PrivateCow(page(1)),
        ],
    }];
    let map = SnapshotMap::validate(&entries, Limits::default()).unwrap();
    let source = map.slot_source(&store, 1, 0).unwrap();
    let region = LazyRegion::new(4).unwrap();
    let (pages, stats) = region
        .serve(&source, 64, |t| {
            // Touch out of order; the write fault on page 1 is served first.
            assert!(t.write_u8(PAGE_BYTES + 5, 0xee));
            let pages: Vec<_> = [3, 0, 2, 1].map(|i| t.read_page(i).unwrap()).into();
            assert_eq!(t.read_page(4), None);
            assert_eq!(t.read_u8(4 * PAGE_BYTES), None);
            pages
        })
        .unwrap();
    assert_eq!(pages[0], patterned(20));
    assert_eq!(pages[1], patterned(30));
    assert_eq!(pages[2], patterned(10));
    let mut expected_zero = Box::new([0u8; PAGE_BYTES]);
    expected_zero[5] = 0xee;
    assert_eq!(pages[3], expected_zero);
    assert_eq!(stats.faults, 4);
    assert_eq!(stats.copied, 3);
    assert_eq!(stats.zeroed, 1);
    eprintln!("CAS lazy restore served {stats:?} via {:?}", region.route());
}

struct Counting {
    pages: usize,
}
impl PageSource for Counting {
    fn page_count(&self) -> usize {
        self.pages
    }
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
        if index % 5 == 4 {
            return Ok(PageFill::Zero);
        }
        Ok(PageFill::Owned(patterned(index as u8)))
    }
}

#[test]
fn concurrent_touchers_see_each_page_once() {
    if !available("concurrent_touchers_see_each_page_once") {
        return;
    }
    let pages = 64;
    let region = LazyRegion::new(pages).unwrap();
    let source = Counting { pages };
    let ((), stats) = region
        .serve(&source, 4 * pages as u64, |t| {
            std::thread::scope(|s| {
                for worker in 0..4 {
                    s.spawn(move || {
                        for k in 0..pages {
                            let i = (k * 7 + worker * 13) % pages;
                            let got = t.read_page(i).unwrap();
                            if i % 5 == 4 {
                                assert_eq!(*got, [0; PAGE_BYTES]);
                            } else {
                                assert_eq!(got, patterned(i as u8));
                            }
                        }
                    });
                }
            });
        })
        .unwrap();
    assert_eq!(stats.copied + stats.zeroed, pages as u64);
    assert_eq!(stats.faults, stats.copied + stats.zeroed + stats.raced);
}

struct Failing;
impl PageSource for Failing {
    fn page_count(&self) -> usize {
        3
    }
    fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
        if index == 1 {
            Err(Error::CorruptObject)
        } else {
            Ok(PageFill::Zero)
        }
    }
}

#[test]
fn source_errors_and_budget_overruns_fail_without_hanging() {
    if !available("source_errors_and_budget_overruns_fail_without_hanging") {
        return;
    }
    let region = LazyRegion::new(3).unwrap();
    let err = region
        .serve(&Failing, 8, |t| t.read_u8(PAGE_BYTES).unwrap())
        .unwrap_err();
    assert_eq!(
        err,
        UffdError::Source {
            index: 1,
            error: Error::CorruptObject
        }
    );
    // The region was unregistered to release the toucher; it is now refused.
    assert_eq!(
        region.serve(&Failing, 8, |_| ()).unwrap_err(),
        UffdError::InvalidRegion
    );
    let region = LazyRegion::new(3).unwrap();
    let err = region
        .serve(&Counting { pages: 3 }, 1, |t| {
            t.read_u8(0);
            t.read_u8(2 * PAGE_BYTES);
        })
        .unwrap_err();
    assert_eq!(err, UffdError::FaultBudget);
    let region = LazyRegion::new(2).unwrap();
    assert_eq!(
        region.serve(&Counting { pages: 3 }, 8, |_| ()).unwrap_err(),
        UffdError::InvalidRegion
    );
    assert_eq!(LazyRegion::new(0).unwrap_err(), UffdError::InvalidRegion);
}

/// Snapshot fork in the UFFD model: two reseeded clones of one golden image are
/// lazily restored into separate regions; each guest view sees its own
/// generation block and private writes, and an un-reseeded clone is refused.
#[test]
fn forked_clones_restore_with_their_own_generation() {
    if !available("forked_clones_restore_with_their_own_generation") {
        return;
    }
    let genid = VmGenIdLocation {
        page: 2,
        offset: 128,
    };
    let root = RootKey::new([0x5a; 32]);
    let mut auth = ForkAuthority::new(0x1234_5678);
    let sealer = auth.boot_sealer(&root).unwrap();
    let image = quiesce_and_snapshot(
        sealer,
        QuiescedMemory {
            pages: vec![
                Some(patterned(1)),
                None,
                Some(patterned(3)),
                Some(patterned(4)),
            ],
            genid,
            host_tsc_khz: 1_000_000,
            virtio_mmio_count: 2,
        },
    )
    .unwrap();
    let mut views = Vec::new();
    for marker in [0xa1u8, 0xb2] {
        let (mut clone, ticket) = image.fork(&mut auth).unwrap();
        clone.write(3 * PAGE_BYTES + 9, &[marker]).unwrap();
        let unseeded = LazyRegion::new(4).unwrap();
        #[cfg(all(
            feature = "vesper-port",
            feature = "uffd",
            target_os = "linux",
            target_arch = "x86_64"
        ))]
        assert!(clone.resident_pages().is_none());
        assert_eq!(
            unseeded.serve(&clone, 8, |t| t.read_u8(0)).unwrap_err(),
            UffdError::Source {
                index: 0,
                error: Error::NotReseeded
            }
        );
        let epoch = ticket
            .reseed_after_fork(&root, &mut clone, CloneEntropy::gather().unwrap())
            .unwrap();
        let region = LazyRegion::new(4).unwrap();
        let (view, stats, order) = region
            .serve_recording(&clone, 8, |t| {
                (0..4).map(|i| t.read_page(i).unwrap()).collect::<Vec<_>>()
            })
            .unwrap();
        assert_eq!(order, [0, 1, 2, 3]);
        assert_eq!((stats.copied, stats.zeroed), (3, 1));
        #[cfg(all(
            feature = "vesper-port",
            feature = "uffd",
            target_os = "linux",
            target_arch = "x86_64"
        ))]
        {
            // Force the callback path on exactly the same source. Both
            // sessions must observe the private writes and the zero page.
            struct Dynamic<'a>(&'a ForkClone);
            impl PageSource for Dynamic<'_> {
                fn page_count(&self) -> usize {
                    self.0.page_count()
                }
                fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
                    self.0.fill(index)
                }
            }
            assert_eq!(clone.resident_pages().unwrap().len(), clone.page_count());
            let (other, counters, indices) = LazyRegion::new(clone.page_count())
                .unwrap()
                .serve_recording(&Dynamic(&clone), 8, |t| {
                    (0..4).map(|i| t.read_page(i).unwrap()).collect::<Vec<_>>()
                })
                .unwrap();
            assert_eq!(view, other);
            assert_eq!(stats, counters);
            assert_eq!(order, indices);
        }
        let wire = VmGenIdWire::decode(&view[2][128..128 + VMGENID_WIRE_BYTES]).unwrap();
        assert_eq!(wire.vm_gen_lo, epoch.fork_epoch_id);
        assert_eq!(wire.vm_gen_hi, 0x1234_5678);
        assert_eq!(view[3][9], marker);
        assert_eq!(view[0], patterned(1));
        // Only the generation page and the written page left the shared image.
        assert_eq!(clone.private_page_count(), 2);
        assert!(clone.is_shared(0));
        views.push((wire, epoch.fresh_sealer));
    }
    assert_ne!(views[0].0, views[1].0);
    for (_, s) in views {
        s.retire();
    }
}

#[cfg(all(
    feature = "vesper-port",
    feature = "uffd",
    target_os = "linux",
    target_arch = "x86_64"
))]
#[test]
fn resident_reader_validates_table_and_joins_before_unwind() {
    if !available("resident_reader_validates_table_and_joins_before_unwind") {
        return;
    }
    struct Resident {
        page: Box<[u8; PAGE_BYTES]>,
        entries: usize,
    }
    impl PageSource for Resident {
        fn page_count(&self) -> usize {
            3
        }
        fn fill(&self, _: usize) -> Result<PageFill<'_>, Error> {
            panic!("resident reader requested a dynamic fill")
        }
        fn resident_pages(&self) -> Option<Vec<Option<&[u8; PAGE_BYTES]>>> {
            let mut table = vec![None; self.entries];
            table[1] = Some(self.page.as_ref());
            Some(table)
        }
    }
    let mut source = Resident {
        page: patterned(7),
        entries: 2,
    };
    let region = LazyRegion::new(source.page_count()).unwrap();
    assert_eq!(
        region
            .serve(&source, 3, |_| panic!("invalid source accepted"))
            .unwrap_err(),
        UffdError::InvalidRegion
    );
    source.entries = source.page_count();
    let panic = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        region.serve(&source, 1, |t| {
            assert_eq!(t.read_page(1).as_ref(), Some(&source.page));
            panic!("after resident copy")
        })
    }));
    assert_eq!(
        panic.unwrap_err().downcast_ref::<&str>(),
        Some(&"after resident copy")
    );
    let (value, stats, order) = region
        .serve_recording(&source, 1, |t| {
            assert_eq!(t.read_u8(PAGE_BYTES), Some(7));
            t.read_u8(2 * PAGE_BYTES)
        })
        .unwrap();
    assert_eq!(value, Some(0));
    assert_eq!(
        stats,
        UffdStats {
            faults: 1,
            zeroed: 1,
            ..UffdStats::default()
        }
    );
    assert_eq!(order, [2]);
    assert_eq!(
        region.serve(&source, 0, |t| t.read_u8(0)).unwrap_err(),
        UffdError::FaultBudget
    );
    assert_eq!(
        region.serve(&source, 3, |_| ()).unwrap_err(),
        UffdError::InvalidRegion
    );
}

#[cfg(all(
    feature = "vesper-port",
    feature = "uffd",
    target_os = "linux",
    target_arch = "x86_64"
))]
#[test]
fn resident_snapshot_and_prefetch_match_the_dynamic_source_across_batch_boundaries() {
    use vesper_aether::hotset::{HotSet, PREFETCH_BATCH_PAGES};

    const PAGES: usize = PREFETCH_BATCH_PAGES + 4;
    struct Source {
        page: Box<[u8; PAGE_BYTES]>,
        resident: bool,
    }
    impl Source {
        fn at(&self, i: usize) -> Option<&[u8; PAGE_BYTES]> {
            i.is_multiple_of(3).then_some(self.page.as_ref())
        }
    }
    impl PageSource for Source {
        fn page_count(&self) -> usize {
            PAGES
        }
        fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
            assert!(!self.resident, "resident source requested dynamic fill");
            Ok(self.at(index).map_or(PageFill::Zero, PageFill::Borrowed))
        }
        fn resident_pages(&self) -> Option<Vec<Option<&[u8; PAGE_BYTES]>>> {
            self.resident
                .then(|| (0..PAGES).map(|i| self.at(i)).collect())
        }
    }
    let direct = Source {
        page: patterned(9),
        resident: true,
    };
    let dynamic = Source {
        page: patterned(9),
        resident: false,
    };
    let file = SealedMemfd::from_source(&direct).unwrap();
    let expected = SealedMemfd::from_source(&dynamic).unwrap();
    assert_eq!(file.seals().unwrap(), expected.seals().unwrap());
    assert_eq!(file.try_write(), expected.try_write());
    for i in 0..PAGES {
        assert_eq!(file.read_page(i).unwrap(), expected.read_page(i).unwrap());
    }
    if !available("resident_snapshot_and_prefetch_match_the_dynamic_source_across_batch_boundaries")
    {
        return;
    }
    let cold = PAGES - 2;
    let pages: Vec<_> = (0..PAGES).filter(|i| *i != cold).collect();
    let hot = HotSet::new(PAGES, &pages).unwrap();
    let run = |source: &Source| {
        let region = LazyRegion::new(PAGES).unwrap();
        let prefetched = region.prefetch(source, &hot).unwrap();
        let repeated = region.prefetch(source, &hot).unwrap();
        assert_eq!(prefetched.copied, pages.len() as u64);
        assert_eq!(prefetched.prefetched, pages.len() as u64);
        assert_eq!(repeated.raced, pages.len() as u64);
        assert_eq!(repeated.prefetched, 0);
        let ((), stats, order) = region
            .serve_recording(source, 1, |memory| {
                for i in 0..PAGES {
                    assert_eq!(memory.read_page(i).unwrap(), expected.read_page(i).unwrap());
                }
            })
            .unwrap();
        assert_eq!(order, [cold]);
        (prefetched, repeated, stats)
    };
    assert_eq!(run(&direct), run(&dynamic));
}

struct Panicking;
impl PageSource for Panicking {
    fn page_count(&self) -> usize {
        2
    }
    fn fill(&self, _index: usize) -> Result<PageFill<'_>, Error> {
        panic!("page source exploded");
    }
}

#[test]
fn panicking_source_releases_the_toucher_and_propagates() {
    if !available("panicking_source_releases_the_toucher_and_propagates") {
        return;
    }
    let region = LazyRegion::new(2).unwrap();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        region.serve(&Panicking, 8, |t| t.read_u8(0))
    }));
    let panic = outcome.unwrap_err();
    assert_eq!(panic.downcast_ref::<&str>(), Some(&"page source exploded"));
    assert_eq!(
        region.serve(&Counting { pages: 2 }, 8, |_| ()).unwrap_err(),
        UffdError::InvalidRegion
    );
}

#[test]
fn concurrent_sessions_on_one_region_are_refused() {
    if !available("concurrent_sessions_on_one_region_are_refused") {
        return;
    }
    let region = LazyRegion::new(2).unwrap();
    let source = Counting { pages: 2 };
    let inside = std::sync::Barrier::new(2);
    let done = std::sync::Barrier::new(2);
    std::thread::scope(|s| {
        let first = s.spawn(|| {
            region.serve(&source, 8, |t| {
                inside.wait();
                done.wait();
                t.read_u8(0)
            })
        });
        inside.wait();
        assert_eq!(
            region.serve(&source, 8, |_| ()).unwrap_err(),
            UffdError::Busy
        );
        done.wait();
        let (byte, stats) = first.join().unwrap().unwrap();
        assert_eq!(byte, Some(0));
        assert_eq!(stats.copied, 1);
    });
    // The session ended, so the region can serve again.
    let (byte, _) = region
        .serve(&source, 8, |t| t.read_u8(PAGE_BYTES + 1))
        .unwrap();
    assert_eq!(byte, Some(2));
}

#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
mod vesper_recording {
    use super::*;
    use std::fs;
    use std::process::Command;
    use std::sync::Arc;
    use vesper_aether::guest_mem::GuestMemory;
    use vesper_aether::hotset::HotSet;
    use vesper_aether::pvh::{build_test_pvh_elf, load_pvh, parse_pvh_elf};

    const MINOR_CONCURRENT: &str = "--concurrent-uffd-pvh";
    const COPY_CONCURRENT: &str = "--concurrent-copy-pvh";
    const WORKERS: usize = 4;
    const MINOR: &str = "--record-uffd-pvh";
    const COPY: &str = "--record-copy-pvh";
    const HOTSET: &str = "--hotset";
    const REPEAT_HOTSET: &str = "--repeat-hotset";
    const UNAVAILABLE: i32 = 77;
    const MIB: usize = 1 << 20;
    const CAPACITY: usize = 4 * MIB;
    const PAGES: usize = CAPACITY / PAGE_BYTES;
    const ENTRY: u32 = MIB as u32;
    const CMDLINE: &str = "console=none";

    struct Ram<'a>(&'a [u8]);

    impl PageSource for Ram<'_> {
        fn page_count(&self) -> usize {
            self.0.len() / PAGE_BYTES
        }
        fn fill(&self, index: usize) -> Result<PageFill<'_>, Error> {
            if index >= self.page_count() {
                return Err(Error::InvalidPageRange);
            }
            let page = &self.0[index * PAGE_BYTES..(index + 1) * PAGE_BYTES];
            if page.iter().all(|b| *b == 0) {
                Ok(PageFill::Zero)
            } else {
                Ok(PageFill::Borrowed(page.try_into().unwrap()))
            }
        }
    }

    fn indices(pages: &[usize]) -> Vec<u8> {
        pages
            .iter()
            .flat_map(|page| u32::try_from(*page).unwrap().to_le_bytes())
            .collect()
    }

    fn reference(
        mode: &str,
        ram: &Ram<'_>,
        hot: &HotSet,
        pages: &[usize],
        repeat: bool,
    ) -> Vec<u8> {
        let concurrent = matches!(mode, MINOR_CONCURRENT | COPY_CONCURRENT);
        let budget = (pages.len() * WORKERS) as u64;
        let touch = |t: &Toucher<'_>| {
            let read = |page: usize| {
                let offset = page * PAGE_BYTES;
                assert_eq!(t.read_u8(offset), Some(ram.0[offset]));
            };
            if concurrent {
                let gate = std::sync::Barrier::new(WORKERS);
                std::thread::scope(|scope| {
                    for worker in 0..WORKERS {
                        let gate = &gate;
                        scope.spawn(move || {
                            gate.wait();
                            let shift = worker * pages.len() / WORKERS;
                            for i in 0..pages.len() {
                                read(pages[(shift + i) % pages.len()]);
                            }
                        });
                    }
                });
            } else {
                pages.iter().copied().for_each(read);
            }
        };
        let (prefetch, ((), served, order)) = match mode {
            MINOR | MINOR_CONCURRENT => {
                let snapshot = Arc::new(SealedMemfd::from_source(ram).unwrap());
                let region = MinorRegion::map_private(&snapshot).unwrap();
                if repeat {
                    assert_eq!(region.prefetch(hot).unwrap().prefetched, hot.len() as u64);
                }
                (
                    region.prefetch(hot).unwrap(),
                    region.serve_recording(budget, touch).unwrap(),
                )
            }
            COPY | COPY_CONCURRENT => {
                let region = LazyRegion::new(PAGES).unwrap();
                if repeat {
                    assert_eq!(
                        region.prefetch(ram, hot).unwrap().prefetched,
                        hot.len() as u64
                    );
                }
                (
                    region.prefetch(ram, hot).unwrap(),
                    region.serve_recording(ram, budget, touch).unwrap(),
                )
            }
            _ => unreachable!(),
        };
        if repeat {
            assert_eq!(prefetch.raced, hot.len() as u64);
            assert_eq!(prefetch.prefetched, 0);
        }
        let mut bytes = b"AFR1".to_vec();
        for s in [prefetch, served] {
            for n in [
                s.faults,
                s.copied,
                s.zeroed,
                s.raced,
                s.continued,
                s.prefetched,
            ] {
                bytes.extend(n.to_le_bytes());
            }
        }
        assert_eq!(order.len() as u64, served.faults);
        bytes.extend(indices(&order));
        bytes
    }

    // Arrival order and racing faults depend on scheduling. Check each
    // record's accounting before comparing all resolved page counts and
    // the complete set of observed cold pages.
    fn normalized(bytes: &[u8]) -> (Vec<u8>, Vec<u32>) {
        const MAGIC: &[u8] = b"AFR1";
        const COUNTERS: usize = 6;
        const STATS: usize = COUNTERS * size_of::<u64>();
        const DEMAND: usize = MAGIC.len() + STATS;
        const ORDER: usize = DEMAND + STATS;
        const RACES: usize = 3 * size_of::<u64>();
        assert!(bytes.starts_with(MAGIC));
        assert!((bytes.len() - ORDER).is_multiple_of(size_of::<u32>()));
        let mut order = bytes[ORDER..]
            .as_chunks::<{ size_of::<u32>() }>()
            .0
            .iter()
            .copied()
            .map(u32::from_le_bytes)
            .collect::<Vec<_>>();
        let demand: [u64; COUNTERS] = std::array::from_fn(|i| {
            let start = DEMAND + i * size_of::<u64>();
            u64::from_le_bytes(bytes[start..start + size_of::<u64>()].try_into().unwrap())
        });
        let [faults, copied, zeroed, raced, continued, prefetched] = demand;
        assert_eq!(faults, order.len() as u64);
        assert_eq!(faults, copied + zeroed + continued + raced);
        assert_eq!(prefetched, 0);
        order.sort_unstable();
        order.dedup();
        assert_eq!(faults - raced, order.len() as u64);
        let mut header = bytes[..ORDER].to_vec();
        for at in [DEMAND, DEMAND + RACES] {
            header[at..at + size_of::<u64>()].fill(0);
        }
        (header, order)
    }

    #[test]
    #[ignore = "requires VESPER_AETHER_KVM pointing to the Vesper runner"]
    fn prefetch_and_fault_order_match_linux() {
        if !available("prefetch_and_fault_order_match_linux") {
            return;
        }
        let runner = std::env::var_os("VESPER_AETHER_KVM").expect("missing Vesper KVM runner");
        let dir = tempfile::tempdir().unwrap();
        let guest = dir.path().join("guest.elf");
        let hotset = dir.path().join("hot.ahs");
        let order = dir.path().join("touch.u32");
        let elf = build_test_pvh_elf(ENTRY, &[0xf4]);
        fs::write(&guest, &elf).unwrap();
        let mut memory = GuestMemory::new(&[(0, CAPACITY as u64)]).unwrap();
        let image = parse_pvh_elf(&elf, &memory).unwrap();
        load_pvh(&image, &elf, &mut memory, CMDLINE).unwrap();
        let ram = Ram(memory.region_bytes(0).unwrap().1);
        let invoke = |mode: &str, hot: &HotSet, raw: &[u8], repeat: bool| {
            fs::write(&hotset, hot.encode()).unwrap();
            fs::write(&order, raw).unwrap();
            Command::new(&runner)
                .arg(if repeat { REPEAT_HOTSET } else { HOTSET })
                .arg(&hotset)
                .arg(mode)
                .arg(&guest)
                .arg(CMDLINE)
                .arg((CAPACITY / MIB).to_string())
                .arg(&order)
                .output()
                .unwrap()
        };
        let empty = HotSet::new(PAGES, &[]).unwrap();
        let sparse = HotSet::new(PAGES, &(0..701).chain([712, 714]).collect::<Vec<_>>()).unwrap();
        let full = HotSet::new(PAGES, &(0..PAGES).collect::<Vec<_>>()).unwrap();
        let touches = [1023, 256, 0, 7, 1, 256, 999, 701, 714, 6, 32, 0, 712];
        let shuffled = (0..PAGES).map(|i| (i * 37) % PAGES).collect::<Vec<_>>();
        for mode in [MINOR, COPY, MINOR_CONCURRENT, COPY_CONCURRENT] {
            let concurrent = matches!(mode, MINOR_CONCURRENT | COPY_CONCURRENT);
            for (hot, pages, repeat) in [
                (&empty, &touches[..], false),
                (&sparse, &touches, false),
                (&full, &touches, false),
                (&empty, &[], false),
                (&sparse, &touches, true),
                (&full, &touches, true),
                (&empty, &shuffled, false),
            ] {
                if (concurrent && repeat) || (!concurrent && pages.len() == PAGES) {
                    continue;
                }
                let result = invoke(mode, hot, &indices(pages), repeat);
                if result.status.code() == Some(UNAVAILABLE)
                    && std::env::var_os("VESPER_REQUIRE_UFFD").is_none()
                {
                    eprintln!("skipped {mode}, userfaultfd unavailable");
                    continue;
                }
                assert!(result.status.success(), "{mode}: {:?}", result.status);
                let expected = reference(mode, &ram, hot, pages, repeat);
                if concurrent {
                    assert_eq!(normalized(&result.stdout), normalized(&expected), "{mode}");
                } else {
                    assert_eq!(result.stdout, expected, "{mode}");
                }
            }
            for invalid in [
                vec![0],
                indices(&[PAGES]),
                indices(&[1, 2, u32::MAX as usize]),
            ] {
                let result = invoke(mode, &full, &invalid, false);
                assert_eq!(result.status.code(), Some(1));
                assert!(result.stdout.is_empty());
            }
        }
    }
}
