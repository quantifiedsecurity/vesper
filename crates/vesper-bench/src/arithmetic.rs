use crate::Error;
/// Computes a residue, not hardware evidence. Values must fit the explicitly
/// supplied width (1..=64). This equals the true increment only if that increment
/// is strictly below 2^width; multiple wraps are not detectable from two reads.
/// Requires the same continuously-running counter with no reset/reconfiguration.
/// It does not validate register metadata, permissions, multiplexing or scaling.
pub fn modular_counter_delta(start: u64, end: u64, width_bits: u8) -> Result<u64, Error> {
    crate::port::modular_counter_delta(start, end, width_bits).map_err(crate::port::error)
}
/// Deterministic SplitMix-style generator of 64-byte offsets in [0,4096).
/// Explicit wrapping here is the generator's modular definition. This function
/// changes no executable code, entry padding, stack, linker, cache or scheduling.
pub fn layout_offset_bytes(seed: u64, epoch: u64) -> u32 {
    crate::port::layout_offset_bytes(seed, epoch)
}
