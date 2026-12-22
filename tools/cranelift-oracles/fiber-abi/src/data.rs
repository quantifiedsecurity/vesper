//! Relocatable data frames: the movable part of a suspended continuation.
//!
//! Invariant (ABI v1, "base-relative data"): the frame contains no absolute
//! addresses of itself, and generated code holds its base address only between
//! a (re)entry and the next park. Every park returns the current base in
//! [`crate::abi::ResumeSignal::data_base`]; code must reload it. Under that
//! invariant the frame may be copied to any 8-aligned allocation while the
//! fiber is parked.
use crate::abi::WORD_BYTES;

/// Poison written into a retired allocation after relocation. Generated code
/// that (incorrectly) kept a stale base across a park reads this pattern.
pub const POISON: u64 = 0xDEAD_5EED_DEAD_5EED;

pub struct DataFrame {
    words: Box<[u64]>,
    /// Previous allocations kept poisoned until the fiber next stops running,
    /// so a stale-base access is observable instead of a use-after-free.
    retired: Vec<Box<[u64]>>,
    relocations: u64,
}

impl DataFrame {
    pub fn new(bytes: usize) -> Self {
        let words = bytes.div_ceil(WORD_BYTES).max(1);
        Self {
            words: vec![0; words].into_boxed_slice(),
            retired: vec![],
            relocations: 0,
        }
    }
    pub fn base(&self) -> u64 {
        self.words.as_ptr() as u64
    }
    pub fn len(&self) -> usize {
        self.words.len() * WORD_BYTES
    }
    pub fn is_empty(&self) -> bool {
        false
    }
    pub fn relocations(&self) -> u64 {
        self.relocations
    }
    pub fn bytes(&self) -> &[u8] {
        // SAFETY: u64 storage reinterpreted as initialized bytes.
        unsafe { std::slice::from_raw_parts(self.words.as_ptr().cast(), self.len()) }
    }
    pub fn bytes_mut(&mut self) -> &mut [u8] {
        // SAFETY: as above, exclusively borrowed.
        unsafe { std::slice::from_raw_parts_mut(self.words.as_mut_ptr().cast(), self.len()) }
    }
    pub fn word(&self, index: usize) -> Option<u64> {
        self.words.get(index).copied()
    }
    fn install(&mut self, words: Box<[u64]>) {
        let mut old = std::mem::replace(&mut self.words, words);
        old.fill(POISON);
        self.retired.push(old);
        self.relocations += 1;
    }
    /// Copy the frame into a fresh allocation. The new allocation is created
    /// while the old one is still live, so the addresses always differ.
    pub fn relocate(&mut self) {
        let fresh: Box<[u64]> = self.words.to_vec().into_boxed_slice();
        self.install(fresh);
    }
    /// Free retired allocations. Called once the fiber has run past the
    /// reload point (it parked again or exited).
    pub fn release_retired(&mut self) {
        self.retired.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn relocation_moves_and_poisons() {
        let mut d = DataFrame::new(20);
        assert_eq!(d.len(), 24);
        d.bytes_mut()[..8].copy_from_slice(&41u64.to_le_bytes());
        let before = d.base();
        d.relocate();
        assert_ne!(before, d.base());
        assert_eq!(d.word(0), Some(41));
        assert_eq!(d.retired[0][0], POISON);
        assert_eq!(d.relocations(), 1);
        d.release_retired();
        assert!(d.retired.is_empty());
    }
}
