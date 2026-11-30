/// Exact bins for 0..=15, followed by eight bins per power-of-two octave,
/// through u64::MAX. No clamping, collision across octaves, or out-of-range input.
pub const HISTOGRAM_BINS: usize = 496;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HistogramError {
    BinOverflow { index: usize },
    TotalOverflow,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BinRange {
    pub lower: u64,
    pub upper: u64,
}
impl BinRange {
    /// Lower endpoint estimate. Zero is exact; for nonzero observations v in this bin,
    /// (v - lower) / v < 1/8. This is a conservative 12.5%, not a <2% claim.
    pub const fn estimate(self) -> u64 {
        self.lower
    }
}
/// Two 496-element u64 arrays (exemplar 0 means none) and the scalars in the
/// port's `HistogramStats` mirror, with the sum as two words: 7,976 bytes, no
/// heap. Vesper updates them in place. Exemplar IDs are caller-supplied opaque
/// nonzero span IDs, not context owners.
#[derive(Debug)]
pub struct FastLogHistogram {
    stats: crate::port::repr::HistogramStats,
}
impl Default for FastLogHistogram {
    fn default() -> Self {
        Self {
            stats: crate::port::repr::HistogramStats {
                total_count: 0,
                sum_lo: 0,
                sum_hi: 0,
                min: u64::MAX,
                max: 0,
                buckets: [0; HISTOGRAM_BINS],
                exemplars: [0; HISTOGRAM_BINS],
            },
        }
    }
}
impl FastLogHistogram {
    pub const FOOTPRINT_BYTES: usize = core::mem::size_of::<Self>();
    pub fn bucket_index(value: u64) -> usize {
        crate::port::bucket_index(value)
    }
    pub fn bin_range(index: usize) -> Option<BinRange> {
        crate::port::no_overflow(crate::port::bin_range(index))
    }
    /// All checks precede mutation: a failed record leaves counters/exemplars unchanged.
    pub fn record_with_exemplar(
        &mut self,
        value: u64,
        span_id: core::num::NonZeroU64,
    ) -> Result<(), HistogramError> {
        crate::port::histogram_record(&mut self.stats, value, span_id.get())
    }
    /// Exact sum of all recorded values.
    pub const fn sum(&self) -> u128 {
        crate::port::join_u128(self.stats.sum_hi, self.stats.sum_lo)
    }
    /// Smallest recorded value, if any.
    pub const fn min(&self) -> Option<u64> {
        if self.stats.total_count == 0 {
            None
        } else {
            Some(self.stats.min)
        }
    }
    /// Largest recorded value, if any.
    pub const fn max(&self) -> Option<u64> {
        if self.stats.total_count == 0 {
            None
        } else {
            Some(self.stats.max)
        }
    }
    pub const fn total_count(&self) -> u64 {
        self.stats.total_count
    }
    pub fn count(&self, index: usize) -> Option<u64> {
        self.stats.buckets.get(index).copied()
    }
    pub fn exemplar(&self, index: usize) -> Option<core::num::NonZeroU64> {
        self.stats
            .exemplars
            .get(index)
            .copied()
            .and_then(core::num::NonZeroU64::new)
    }
}

// The translated `checked_counters_are_transactional` for the port build:
// the same overflows, set up in the port's arrays and stats mirror.
#[cfg(test)]
mod port_tests {
    use super::*;
    #[test]
    fn footprint_is_two_arrays_and_five_words() {
        assert_eq!(FastLogHistogram::FOOTPRINT_BYTES, 7976);
    }
    #[test]
    fn checked_counters_are_transactional() {
        let id = core::num::NonZeroU64::new(7).unwrap();
        let mut h = FastLogHistogram::default();
        h.record_with_exemplar(u64::MAX, id).unwrap();
        assert_eq!(h.exemplar(495), Some(id));
        assert_eq!(
            (h.sum(), h.min(), h.max()),
            (u128::from(u64::MAX), Some(u64::MAX), Some(u64::MAX))
        );
        h.stats.total_count = u64::MAX;
        assert_eq!(
            h.record_with_exemplar(0, id),
            Err(HistogramError::TotalOverflow)
        );
        assert_eq!(h.count(0), Some(0));
        assert_eq!(h.exemplar(0), None);
        h.stats.total_count = 0;
        h.stats.buckets[1] = u64::MAX;
        assert_eq!(
            h.record_with_exemplar(1, id),
            Err(HistogramError::BinOverflow { index: 1 })
        );
        assert_eq!(h.total_count(), 0);
        assert_eq!(h.exemplar(1), None);
        // Failed records leave sum, min and max unchanged too.
        assert_eq!(h.sum(), u128::from(u64::MAX));
    }
}
