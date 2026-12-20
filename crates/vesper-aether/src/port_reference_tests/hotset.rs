//! Compare the default Vesper hot-set algorithms with Rust test references.

use crate::hotset::HotSet;

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: u64) -> u64 {
        self.next() % n
    }
}

fn random_set(rng: &mut Rng) -> HotSet {
    let count = 1 + rng.below(4096) as usize;
    let n = rng.below(300) as usize;
    // Clustered indices so runs are long and split at the batch size.
    let mut at = rng.below(count as u64) as usize;
    let indices: Vec<usize> = (0..n)
        .map(|_| {
            at = if rng.below(8) == 0 {
                rng.below(count as u64) as usize
            } else {
                (at + 1) % count
            };
            at
        })
        .collect();
    HotSet::new(count, &indices).unwrap()
}

#[test]
fn runs_match() {
    let mut rng = Rng(0x0ddb_1a5e_5ca1_ab1d);
    for case in 0..5_000 {
        let h = random_set(&mut rng);
        let batch = [0usize, 1, 2, 3, 7, 64, 512][rng.below(7) as usize];
        assert_eq!(h.runs(batch), h.runs_reference(batch), "case {case}");
    }
}

#[test]
fn decode_matches_on_valid_and_mutated_encodings() {
    let mut rng = Rng(0x005e_ed0f_ca5e);
    for case in 0..5_000 {
        let h = random_set(&mut rng);
        let mut e = h.encode();
        let expected = if rng.below(10) == 0 {
            h.page_count() + 1
        } else {
            h.page_count()
        };
        match rng.below(6) {
            0 => e.truncate(rng.below(e.len() as u64 + 1) as usize),
            1 => e.push(rng.next() as u8),
            2 | 3 => {
                let i = rng.below(e.len() as u64) as usize;
                e[i] ^= 1 << rng.below(8);
            }
            // Duplicate or reorder two indices.
            4 if e.len() >= 24 => {
                let a = 16 + 4 * rng.below(((e.len() - 16) / 4) as u64) as usize;
                let b = 16 + 4 * rng.below(((e.len() - 16) / 4) as u64) as usize;
                let v: [u8; 4] = e[a..a + 4].try_into().unwrap();
                e[b..b + 4].copy_from_slice(&v);
            }
            _ => {}
        }
        assert_eq!(
            HotSet::decode(&e, expected),
            HotSet::decode_reference(&e, expected),
            "case {case}"
        );
    }
}

#[test]
fn recording_construction_and_encoding_match() {
    use crate::hotset::MAX_HOT_PAGES;

    let mut rng = Rng(0x6972_b9a0_9e3c_30cb);
    let mut cases = 0;
    for case in 0..2000 {
        cases += 1;
        let count = if case % 2 == 0 {
            rng.below(512) as usize
        } else {
            u32::MAX as usize
        };
        let mut order: Vec<_> = (0..rng.below(320))
            .map(|_| rng.below(count.max(1) as u64) as usize)
            .collect();
        if case % 5 == 0 {
            order.push(count);
        }
        let limit = rng.below(128) as usize;
        assert_eq!(
            HotSet::new(count, &order),
            HotSet::new_reference(count, &order)
        );
        let actual = HotSet::from_fault_order(count, &order, limit);
        assert_eq!(
            actual,
            HotSet::from_fault_order_reference(count, &order, limit)
        );
        if let Ok(set) = actual {
            assert_eq!(set.encode(), set.encode_reference());
        }
    }
    // The reference checks the first fault after reaching the limit, and
    // ignores the rest. An invalid count loses to an earlier invalid fault.
    for count in [0, 8, u32::MAX as usize, usize::MAX] {
        for limit in [0, 1, 2, usize::MAX] {
            for order in [
                &[3, 7, count][..],
                &[3, 3, count],
                &[3, count],
                &[count],
                &[],
            ] {
                cases += 1;
                assert_eq!(
                    HotSet::from_fault_order(count, order, limit),
                    HotSet::from_fault_order_reference(count, order, limit)
                );
            }
        }
    }
    // A recording may span multiple bounded batches, even when the set
    // itself is small. The raw constructor has a strict input limit.
    let mut long = vec![7; MAX_HOT_PAGES];
    long.extend([7, 3, 0, usize::MAX]);
    for limit in [2, 3] {
        cases += 1;
        assert_eq!(
            HotSet::from_fault_order(8, &long, limit),
            HotSet::from_fault_order_reference(8, &long, limit)
        );
    }
    assert_eq!(HotSet::new(8, &long), HotSet::new_reference(8, &long));
    cases += 1;

    // Fill a complete batch, then check the very next fault even when
    // the caller's requested limit exceeds the recording ceiling.
    let mut full: Vec<_> = (0..MAX_HOT_PAGES).rev().collect();
    let set = HotSet::new(MAX_HOT_PAGES, &full).unwrap();
    let reference = HotSet::new_reference(MAX_HOT_PAGES, &full).unwrap();
    assert_eq!(set, reference);
    assert_eq!(set.encode(), reference.encode_reference());
    cases += 1;
    for next in [0, MAX_HOT_PAGES] {
        full.push(next);
        assert_eq!(
            HotSet::from_fault_order(MAX_HOT_PAGES, &full, usize::MAX),
            HotSet::from_fault_order_reference(MAX_HOT_PAGES, &full, usize::MAX)
        );
        full.pop();
        cases += 1;
    }
    assert_eq!(cases, 2_086);
    println!("\nflip-gate differential differences=0 cases={cases}");
}

#[cfg(target_pointer_width = "64")]
#[test]
fn decoded_large_page_count_reencodes_without_narrowing() {
    let mut bytes = b"AHS1".to_vec();
    bytes.extend_from_slice(&u64::MAX.to_le_bytes());
    bytes.extend_from_slice(&1u32.to_le_bytes());
    bytes.extend_from_slice(&u32::MAX.to_le_bytes());
    let set = HotSet::decode(&bytes, usize::MAX).unwrap();
    assert_eq!(set.encode(), bytes);
    assert_eq!(set.encode(), set.encode_reference());
}

#[cfg(feature = "vesper-port")]
#[test]
#[ignore = "benchmark, run in release with --ignored --nocapture"]
fn abba_recording() {
    use std::hint::black_box;
    const PAGES: usize = 65_536;
    const LIMIT: usize = 1024;

    let mut rng = Rng(0xabc1_2345_df13_50d0);
    let order: Vec<_> = (0..2048)
        .map(|_| rng.below(PAGES as u64) as usize)
        .collect();
    let rust = || {
        HotSet::from_fault_order_reference(PAGES, black_box(&order), LIMIT)
            .unwrap()
            .encode_reference()
    };
    let port = || {
        HotSet::from_fault_order(PAGES, black_box(&order), LIMIT)
            .unwrap()
            .encode()
    };
    assert_eq!(rust(), port());
    crate::port_abba::gate(
        "recording",
        || black_box(rust()).len() as u64,
        || black_box(port()).len() as u64,
    );
}
