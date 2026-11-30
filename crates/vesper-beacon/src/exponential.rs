//! A bounded base-2 exponential histogram (the OTLP
//! `ExponentialHistogramDataPoint` bucket layout) over `u64` observations.
//!
//! Bucket `i` at scale `s` holds values in `(2^(i / 2^s), 2^((i + 1) / 2^s)]`;
//! zero goes to the zero bucket (threshold 0). At most
//! [`EXP_HISTOGRAM_BUCKETS`] buckets are kept, in a fixed array (no heap).
//! When an observation would need more, the histogram halves its
//! resolution (scale minus one, merging adjacent bucket pairs) as often as
//! needed, as the OpenTelemetry SDK aggregator does. It starts at
//! [`EXP_HISTOGRAM_MAX_SCALE`].
//!
//! Index mapping: exact for scale <= 0 and for powers of two at every
//! scale. For positive scales the fractional part of `log2(v)` is computed
//! with a 63-bit fixed-point squaring loop rather than floating point (no
//! `std` here), so a value within about 2^-60 (relative) of a bucket
//! boundary may land in the neighbouring bucket; integers are never exactly
//! on such a boundary except at powers of two.

use crate::HistogramError;

/// Buckets kept (the OpenTelemetry SDK default maximum size).
pub const EXP_HISTOGRAM_BUCKETS: usize = 160;
/// Starting (finest) scale.
pub const EXP_HISTOGRAM_MAX_SCALE: i32 = 20;
/// Coarsest scale; at -10 every `u64` maps to bucket 0 or -1.
pub const EXP_HISTOGRAM_MIN_SCALE: i32 = -10;

/// The port build keeps the counts array and the scalars in one `ExpState`
/// mirror (the sum as two words); Vesper updates it in place.
#[derive(Clone, Debug, PartialEq)]
pub struct ExponentialHistogram {
    state: crate::port::repr::ExpState,
}
impl Eq for ExponentialHistogram {}
impl Default for ExponentialHistogram {
    fn default() -> Self {
        use vesper_port_abi::Word;
        Self {
            state: crate::port::repr::ExpState {
                scale: Word::new(EXP_HISTOGRAM_MAX_SCALE),
                offset: Word::new(0),
                len: 0,
                zero_count: 0,
                total_count: 0,
                sum_lo: 0,
                sum_hi: 0,
                min: u64::MAX,
                max: 0,
                counts: [0; EXP_HISTOGRAM_BUCKETS],
            },
        }
    }
}

/// Bucket index of `v >= 1` at `scale`.
pub fn exp_bucket_index(v: u64, scale: i32) -> i32 {
    debug_assert!(v >= 1);
    debug_assert!((EXP_HISTOGRAM_MIN_SCALE..=EXP_HISTOGRAM_MAX_SCALE).contains(&scale));
    crate::port::exp_bucket_index(v, scale)
}

impl ExponentialHistogram {
    pub const FOOTPRINT_BYTES: usize = core::mem::size_of::<Self>();
    pub fn scale(&self) -> i32 {
        self.state.scale.get()
    }
    /// Index of the first positive bucket in [`Self::positive_counts`].
    pub fn offset(&self) -> i32 {
        self.state.offset.get()
    }
    pub fn positive_counts(&self) -> &[u64] {
        &self.state.counts[..self.state.len]
    }
    pub fn zero_count(&self) -> u64 {
        self.state.zero_count
    }
    pub fn total_count(&self) -> u64 {
        self.state.total_count
    }
    pub fn sum(&self) -> u128 {
        crate::port::join_u128(self.state.sum_hi, self.state.sum_lo)
    }
    pub fn min(&self) -> Option<u64> {
        (self.state.total_count != 0).then_some(self.state.min)
    }
    pub fn max(&self) -> Option<u64> {
        (self.state.total_count != 0).then_some(self.state.max)
    }
    /// Records one observation. All checks precede mutation: on error the
    /// histogram is unchanged.
    pub fn record(&mut self, value: u64) -> Result<(), HistogramError> {
        crate::port::exp_record(&mut self.state, value)
    }
}
