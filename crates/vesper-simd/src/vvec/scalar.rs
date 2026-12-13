//! The portable scalar arm of each [`VVec`](super::VVec) and
//! [`VMask`](super::VMask) operation. [`reference`] is the Rust version;
//! with the `vesper-port` feature the arms run the Vesper port
//! (`vesper/src/vvec.ves`, #1969), which takes the lane and mask buffers in
//! place.
#[cfg(feature = "vesper-port")]
use super::{BinOp, CmpOp, MASK_WORDS, MAX_LANES, MaskOp};

#[cfg(not(feature = "vesper-port"))]
pub(super) use reference::*;

/// Operation indices shared with the Vesper port's FOLD constants.
#[repr(u64)]
#[derive(Clone, Copy, Debug)]
pub(super) enum Fold {
    Add,
    And,
    Or,
    Min,
    Max,
}

#[cfg(feature = "vesper-port")]
pub(super) fn fold(op: Fold, lanes: &[u8]) -> u8 {
    crate::port::vvec_fold(op as u64, lanes.len() as u64, lanes)
}

#[cfg(feature = "vesper-port")]
pub(super) fn mask_count(bits: &[u64; MASK_WORDS]) -> usize {
    let [a, b, c, d] = *bits;
    crate::port::vvec_mask_count(a, b, c, d) as usize
}

#[cfg(feature = "vesper-port")]
const SUMMARY_FIELD_MASK: u64 = 0xffff;
#[cfg(feature = "vesper-port")]
const SUMMARY_FIRST_SHIFT: u32 = 16;
#[cfg(feature = "vesper-port")]
const SUMMARY_LAST_SHIFT: u32 = 32;

#[cfg(feature = "vesper-port")]
pub(super) fn mask_edge(bits: &[u64; MASK_WORDS], last: bool) -> Option<usize> {
    let [a, b, c, d] = *bits;
    (crate::port::vvec_mask_edge(a, b, c, d, last) as usize).checked_sub(1)
}

#[cfg(feature = "vesper-port")]
#[allow(dead_code)]
pub(super) fn mask_summary(bits: &[u64; MASK_WORDS]) -> (usize, Option<usize>, Option<usize>) {
    let [a, b, c, d] = *bits;
    let packed = crate::port::vvec_mask_summary(a, b, c, d);
    let count = (packed & SUMMARY_FIELD_MASK) as usize;
    let first = (((packed >> SUMMARY_FIRST_SHIFT) & SUMMARY_FIELD_MASK) as usize).checked_sub(1);
    let last = (((packed >> SUMMARY_LAST_SHIFT) & SUMMARY_FIELD_MASK) as usize).checked_sub(1);
    (count, first, last)
}

#[cfg(feature = "vesper-port")]
pub(super) fn prefix_bits(n: usize, bits: &mut [u64; MASK_WORDS]) {
    crate::port::vvec_prefix_bits(n as u64, bits);
}

#[cfg(feature = "vesper-port")]
pub(super) fn mask_zip(op: MaskOp, lanes: usize, a: &mut [u64; MASK_WORDS], b: &[u64; MASK_WORDS]) {
    crate::port::vvec_mask_zip(op as u64, lanes as u64, a, b);
}

#[cfg(feature = "vesper-port")]
pub(super) fn splat(value: u8, n: usize, lanes: &mut [u8; MAX_LANES]) {
    crate::port::vvec_splat(value, n as u64, lanes);
}

#[cfg(feature = "vesper-port")]
pub(super) fn load_masked(
    src: &[u8],
    bits: &[u64; MASK_WORDS],
    passthru: u8,
    n: usize,
    lanes: &mut [u8; MAX_LANES],
) {
    crate::port::vvec_load_masked(src, bits, passthru, n as u64, lanes);
}

#[cfg(feature = "vesper-port")]
pub(super) fn store_masked(
    dst: &mut [u8],
    bits: &[u64; MASK_WORDS],
    n: usize,
    lanes: &[u8; MAX_LANES],
) {
    crate::port::vvec_store_masked(dst, bits, n as u64, lanes);
}

#[cfg(feature = "vesper-port")]
pub(super) fn compare(
    op: CmpOp,
    n: usize,
    a: &[u8; MAX_LANES],
    b: &[u8; MAX_LANES],
    bits: &mut [u64; MASK_WORDS],
) {
    crate::port::vvec_compare(op as u64, n as u64, a, b, bits);
}

#[cfg(feature = "vesper-port")]
pub(super) fn binary(
    op: BinOp,
    n: usize,
    a: &[u8; MAX_LANES],
    b: &[u8; MAX_LANES],
    out: &mut [u8; MAX_LANES],
) {
    crate::port::vvec_binary(op as u64, n as u64, a, b, out);
}

#[cfg(feature = "vesper-port")]
pub(super) fn reduce_xor(n: usize, a: &[u8; MAX_LANES]) -> u8 {
    crate::port::vvec_reduce_xor(n as u64, a)
}

#[cfg(feature = "vesper-port")]
pub(super) fn scan(data: &[u8], delim: u8) -> (u64, u8) {
    let counts = crate::port::vvec_scan(data, delim);
    (counts.matches, counts.xor)
}

/// The seed's scalar operations and the port tests' reference.
#[cfg(any(not(feature = "vesper-port"), test))]
pub(super) mod reference {
    use super::super::{BinOp, CmpOp, MASK_WORDS, MAX_LANES, MaskOp, WORD_BITS, mask_bit};
    use super::Fold;

    impl CmpOp {
        fn eval(self, a: u8, b: u8) -> bool {
            match self {
                CmpOp::Eq => a == b,
                CmpOp::LtU => a < b,
            }
        }
    }

    impl BinOp {
        fn eval(self, a: u8, b: u8) -> u8 {
            match self {
                BinOp::Xor => a ^ b,
                BinOp::And => a & b,
                BinOp::Or => a | b,
                BinOp::Add => a.wrapping_add(b),
            }
        }
    }

    impl MaskOp {
        fn eval(self, a: u64, b: u64) -> u64 {
            match self {
                MaskOp::And => a & b,
                MaskOp::Or => a | b,
                MaskOp::Xor => a ^ b,
                MaskOp::AndNot => a & !b,
            }
        }
    }

    pub(in crate::vvec) fn fold(op: Fold, lanes: &[u8]) -> u8 {
        lanes
            .iter()
            .copied()
            .reduce(|x, y| match op {
                Fold::Add => x.wrapping_add(y),
                Fold::And => x & y,
                Fold::Or => x | y,
                Fold::Min => x.min(y),
                Fold::Max => x.max(y),
            })
            .expect("profiles have a nonzero vector length")
    }

    pub(in crate::vvec) fn mask_count(bits: &[u64; MASK_WORDS]) -> usize {
        bits.iter().map(|w| w.count_ones() as usize).sum()
    }

    pub(in crate::vvec) fn mask_edge(bits: &[u64; MASK_WORDS], last: bool) -> Option<usize> {
        let mut words = bits.iter().enumerate().filter(|(_, w)| **w != 0);
        if last {
            words
                .next_back()
                .map(|(i, w)| (i + 1) * WORD_BITS - 1 - w.leading_zeros() as usize)
        } else {
            words
                .next()
                .map(|(i, w)| i * WORD_BITS + w.trailing_zeros() as usize)
        }
    }

    #[allow(dead_code)]
    pub(in crate::vvec) fn mask_summary(
        bits: &[u64; MASK_WORDS],
    ) -> (usize, Option<usize>, Option<usize>) {
        (
            mask_count(bits),
            mask_edge(bits, false),
            mask_edge(bits, true),
        )
    }

    pub(in crate::vvec) fn prefix_bits(n: usize, bits: &mut [u64; MASK_WORDS]) {
        for (i, w) in bits.iter_mut().enumerate() {
            let lo = i * WORD_BITS;
            *w = if n >= lo + WORD_BITS {
                u64::MAX
            } else if n > lo {
                (1u64 << (n - lo)) - 1
            } else {
                0
            };
        }
    }

    pub(in crate::vvec) fn mask_zip(
        op: MaskOp,
        lanes: usize,
        a: &mut [u64; MASK_WORDS],
        b: &[u64; MASK_WORDS],
    ) {
        let mut keep = [0u64; MASK_WORDS];
        prefix_bits(lanes, &mut keep);
        for ((x, y), k) in a.iter_mut().zip(b).zip(keep) {
            *x = op.eval(*x, *y) & k;
        }
    }

    pub(in crate::vvec) fn splat(value: u8, n: usize, lanes: &mut [u8; MAX_LANES]) {
        lanes[..n].fill(value);
    }

    pub(in crate::vvec) fn load_masked(
        src: &[u8],
        bits: &[u64; MASK_WORDS],
        passthru: u8,
        n: usize,
        lanes: &mut [u8; MAX_LANES],
    ) {
        for (i, lane) in lanes[..n].iter_mut().enumerate() {
            *lane = if mask_bit(bits, i) { src[i] } else { passthru };
        }
    }

    pub(in crate::vvec) fn store_masked(
        dst: &mut [u8],
        bits: &[u64; MASK_WORDS],
        n: usize,
        lanes: &[u8; MAX_LANES],
    ) {
        for (i, lane) in lanes[..n].iter().enumerate() {
            if mask_bit(bits, i) {
                dst[i] = *lane;
            }
        }
    }

    pub(in crate::vvec) fn compare(
        op: CmpOp,
        n: usize,
        a: &[u8; MAX_LANES],
        b: &[u8; MAX_LANES],
        bits: &mut [u64; MASK_WORDS],
    ) {
        *bits = [0; MASK_WORDS];
        for i in 0..n {
            if op.eval(a[i], b[i]) {
                bits[i / WORD_BITS] |= 1 << (i % WORD_BITS);
            }
        }
    }

    pub(in crate::vvec) fn binary(
        op: BinOp,
        n: usize,
        a: &[u8; MAX_LANES],
        b: &[u8; MAX_LANES],
        out: &mut [u8; MAX_LANES],
    ) {
        for i in 0..n {
            out[i] = op.eval(a[i], b[i]);
        }
    }

    pub(in crate::vvec) fn reduce_xor(n: usize, a: &[u8; MAX_LANES]) -> u8 {
        a[..n].iter().fold(0, |x, b| x ^ b)
    }

    pub(in crate::vvec) fn scan(data: &[u8], delim: u8) -> (u64, u8) {
        data.iter().fold((0, 0), |(count, xor), byte| {
            (count + u64::from(*byte == delim), xor ^ byte)
        })
    }
}

#[cfg(all(test, feature = "vesper-port"))]
mod tests {
    use super::super::{BinOp, CmpOp, MASK_WORDS, MAX_LANES, MaskOp, mask_bit};
    use super::Fold;
    use super::reference as rust;
    use std::hint::black_box;
    use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

    const INPUT_SEED: u64 = 0x9e37_79b9_7f4a_7c15;

    struct Arm<F>(F);

    impl<F: FnMut() -> u64> BenchCase for Arm<F> {
        type Input = ();
        type Output = u64;
        type Error = ();

        fn setup(&mut self, _: Invocation) -> Result<(), ()> {
            Ok(())
        }

        fn run(&mut self, (): ()) -> Result<u64, ()> {
            Ok(black_box((self.0)()))
        }
    }

    fn abba(name: &str, mut baseline: impl FnMut() -> u64, mut port: impl FnMut() -> u64) {
        const MAX_REGRESSION_BP: i64 = 5_000;
        assert_eq!(baseline(), port());
        let config = RunConfig {
            epochs: 30,
            warmup_epochs: 2,
            operations_per_window: 8,
            max_total_calls: 100_000,
            max_elapsed_nanos: 600_000_000_000,
            layout_seed: 1,
        };
        let run = run_abba(config, &mut Arm(baseline), &mut Arm(port)).expect("ABBA");
        let stats = analyze_pairs(run.pairs(), MAX_REGRESSION_BP).expect("paired samples");
        let interval = stats.interval.expect("median interval");
        let pairs: Vec<_> = run
            .pairs()
            .iter()
            .map(|p| format!("{}:{}", p.baseline_total(), p.candidate_total()))
            .collect();
        println!("flip-gate pairs {name} {}", pairs.join(" "));
        println!(
            "{name} Vesper/Rust median interval [{:.3}, {:.3}]",
            interval.lower.candidate_total() as f64 / interval.lower.baseline_total() as f64,
            interval.upper.candidate_total() as f64 / interval.upper.baseline_total() as f64
        );
    }

    #[test]
    #[ignore = "release-mode ABBA measurement"]
    fn abba_vvec_scan() {
        let _guard = crate::port_test_lock();
        const BUFFER_BYTES: usize = 64 * 1024;
        let mut rng = Rng(INPUT_SEED);
        let data: [u8; BUFFER_BYTES] = rng.bytes(16);
        let scan = |f: fn(&[u8], u8) -> (u64, u8)| {
            let (count, checksum) = f(black_box(&data), 0);
            (count << u8::BITS) | u64::from(checksum)
        };
        abba("scan", || scan(rust::scan), || scan(super::scan));
    }

    #[test]
    #[ignore = "release-mode ABBA measurement"]
    fn abba_vvec_masks() {
        let _guard = crate::port_test_lock();
        const MASKS: usize = 4096;
        let mut rng = Rng(INPUT_SEED);
        let masks: Vec<_> = (0..MASKS).map(|i| rng.mask(i % MAX_LANES + 1)).collect();
        type MaskSummaryFn = fn(&[u64; MASK_WORDS]) -> (usize, Option<usize>, Option<usize>);
        let predicates = |summary: MaskSummaryFn| {
            black_box(&masks)
                .iter()
                .map(|m| {
                    let (count, first, last) = summary(m);
                    (count + first.unwrap_or_default() + last.unwrap_or_default()) as u64
                })
                .sum()
        };
        abba(
            "masks",
            || predicates(rust::mask_summary),
            || predicates(super::mask_summary),
        );
    }

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 7;
            self.0 ^= self.0 << 17;
            self.0
        }
        fn bytes<const N: usize>(&mut self, alphabet: u8) -> [u8; N] {
            std::array::from_fn(|_| (self.next() % u64::from(alphabet)) as u8)
        }
        fn mask(&mut self, n: usize) -> [u64; MASK_WORDS] {
            let mut keep = [0; MASK_WORDS];
            rust::prefix_bits(n, &mut keep);
            let mut bits: [u64; MASK_WORDS] = std::array::from_fn(|_| self.next());
            // Some all-active and all-inactive words, for the word paths.
            match self.next() % 4 {
                0 => bits = [u64::MAX; MASK_WORDS],
                1 => bits[(self.next() % 4) as usize] = 0,
                _ => {}
            }
            for (b, k) in bits.iter_mut().zip(keep) {
                *b &= k;
            }
            bits
        }
    }

    #[test]
    fn vesper_port_vvec_scalar_arms_match_rust() {
        let _guard = crate::port_test_lock();
        const TRIALS_PER_WIDTH: usize = 8;
        let mut rng = Rng(INPUT_SEED);
        let mut cases = 0;
        for n in 1..=MAX_LANES {
            for _ in 0..TRIALS_PER_WIDTH {
                let (mut want, mut got) = ([0; MASK_WORDS], [0; MASK_WORDS]);
                rust::prefix_bits(n, &mut want);
                super::prefix_bits(n, &mut got);
                assert_eq!(got, want, "prefix {n}");

                let (a, b) = (rng.mask(MAX_LANES), rng.mask(MAX_LANES));
                for bits in [a, b, got, [0; MASK_WORDS]] {
                    assert_eq!(super::mask_count(&bits), rust::mask_count(&bits));
                    for last in [false, true] {
                        assert_eq!(super::mask_edge(&bits, last), rust::mask_edge(&bits, last));
                    }
                    assert_eq!(super::mask_summary(&bits), rust::mask_summary(&bits));
                }
                for op in [MaskOp::And, MaskOp::Or, MaskOp::Xor, MaskOp::AndNot] {
                    let (mut want, mut got) = (a, a);
                    rust::mask_zip(op, n, &mut want, &b);
                    super::mask_zip(op, n, &mut got, &b);
                    assert_eq!(got, want, "{op:?} {n}");
                }

                let x: [u8; MAX_LANES] = rng.bytes(4);
                let y: [u8; MAX_LANES] = rng.bytes(4);
                for op in [CmpOp::Eq, CmpOp::LtU] {
                    let (mut want, mut got) = ([0; MASK_WORDS], [u64::MAX; MASK_WORDS]);
                    rust::compare(op, n, &x, &y, &mut want);
                    super::compare(op, n, &x, &y, &mut got);
                    assert_eq!(got, want, "{op:?} {n}");
                }
                for op in [BinOp::Xor, BinOp::And, BinOp::Or, BinOp::Add] {
                    let (mut want, mut got) = ([0; MAX_LANES], [0; MAX_LANES]);
                    rust::binary(op, n, &x, &y, &mut want);
                    super::binary(op, n, &x, &y, &mut got);
                    assert_eq!(got, want, "{op:?} {n}");
                }
                assert_eq!(super::reduce_xor(n, &x), rust::reduce_xor(n, &x), "{n}");
                for op in [Fold::Add, Fold::And, Fold::Or, Fold::Min, Fold::Max] {
                    assert_eq!(
                        super::fold(op, &x[..n]),
                        rust::fold(op, &x[..n]),
                        "{op:?}, {n}"
                    );
                }
                let (mut want, mut got) = (x, x);
                rust::splat(0xa5, n, &mut want);
                super::splat(0xa5, n, &mut got);
                assert_eq!(got, want, "splat {n}");

                // The source is exactly as long as the last active lane
                // needs, so a read of an inactive lane past it would fail.
                let bits = rng.mask(n);
                let last = (0..n).rev().find(|&i| mask_bit(&bits, i));
                let src = &x[..last.map_or(0, |l| l + 1)];
                let (mut want, mut got) = (y, y);
                rust::load_masked(src, &bits, 7, n, &mut want);
                super::load_masked(src, &bits, 7, n, &mut got);
                assert_eq!(got, want, "load {n}");
                let mut want = y[..src.len()].to_vec();
                let mut got = want.clone();
                rust::store_masked(&mut want, &bits, n, &x);
                super::store_masked(&mut got, &bits, n, &x);
                assert_eq!(got, want, "store {n}");
                cases += 1;
            }
        }
        for len in (0..300).chain([4096, 65_537]) {
            let data: Vec<u8> = (0..len).map(|_| (rng.next() % 5) as u8).collect();
            for start in 0..3.min(len + 1) {
                for delim in [0, 1, 4, 0xff] {
                    let d = &data[start..];
                    assert_eq!(super::scan(d, delim), rust::scan(d, delim), "{len} {start}");
                    cases += 1;
                }
            }
        }
        assert_eq!(crate::port::live_allocations(), 0);
        println!("flip-gate differential differences=0 cases={cases}");
    }
}
