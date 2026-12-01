//! SplitMix64 in Vesper (`vesper/src/pool_rng.ves`), behind the same API.
use crate::port::pool_rng as port;

pub struct Rng(port::Rng);
impl Rng {
    pub fn new(seed: u64, stream: u64) -> Self {
        Rng(port::rng_new(seed, stream))
    }
    // The pool draws only bounded values; the differential draws raw ones.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn next(&mut self) -> u64 {
        port::rng_next(&mut self.0)
    }
    pub fn below(&mut self, n: usize) -> usize {
        port::rng_below(&mut self.0, n as u64) as usize
    }
}
