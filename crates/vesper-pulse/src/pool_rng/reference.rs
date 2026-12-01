//! SplitMix64 in Rust.
const STREAM_MIX: u64 = 0xA076_1D64_78BD_642F;
const GAMMA: u64 = 0x9E37_79B9_7F4A_7C15;
const MIX1: u64 = 0xBF58_476D_1CE4_E5B9;
const MIX2: u64 = 0x94D0_49BB_1331_11EB;
const FIRST_SHIFT: u32 = 30;
const SECOND_SHIFT: u32 = 27;
const FINAL_SHIFT: u32 = 31;

pub struct Rng(u64);
impl Rng {
    pub fn new(seed: u64, stream: u64) -> Self {
        let mut r = Rng(seed ^ stream.wrapping_mul(STREAM_MIX));
        r.next();
        r
    }
    pub fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(GAMMA);
        let mut z = self.0;
        z = (z ^ (z >> FIRST_SHIFT)).wrapping_mul(MIX1);
        z = (z ^ (z >> SECOND_SHIFT)).wrapping_mul(MIX2);
        z ^ (z >> FINAL_SHIFT)
    }
    pub fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}
