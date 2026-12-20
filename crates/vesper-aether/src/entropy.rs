//! Clone entropy for `reseed_after_fork` (§37.1.2): hardware RNG output
//! (`RDRAND` on x86_64, `RNDR` on AArch64) mixed with the operating system's
//! generator.
//!
//! A forked clone's key is derived from the root key, its generation id, its
//! fork epoch *and* 32 bytes of fresh entropy gathered after the fork, so two
//! clones of one snapshot get unrelated keys even if the generation id or
//! epoch bookkeeping were wrong. Nonce uniqueness does not depend on this (it
//! comes from distinct epochs, see [`crate::fork`]). Hardware output is never
//! used alone when the OS generator is available: both are absorbed into one
//! BLAKE3 `derive_key` context, so a biased or backdoored instruction cannot
//! make the result weaker than the OS source.
#![forbid(unsafe_code)]

use crate::hw_rng;

/// Bytes of [`CloneEntropy`] (one BLAKE3 output).
pub const CLONE_ENTROPY_BYTES: usize = blake3::OUT_LEN;

/// Which sources contributed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EntropySources {
    /// `Some("RDRAND")`/`Some("RNDR")` if the instruction produced output.
    pub hardware: Option<&'static str>,
    /// The OS generator (`/dev/urandom`) produced output.
    pub os: bool,
    /// Caller-supplied bytes (deterministic tests only).
    pub supplied: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntropyError {
    /// Neither a hardware nor an OS source was available.
    NoSource,
}

/// 32 bytes of clone entropy. Not `Clone` (use once) and never printed.
pub struct CloneEntropy {
    bytes: [u8; CLONE_ENTROPY_BYTES],
    sources: EntropySources,
}
impl std::fmt::Debug for CloneEntropy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CloneEntropy")
            .field("sources", &self.sources)
            .finish_non_exhaustive()
    }
}
impl Drop for CloneEntropy {
    fn drop(&mut self) {
        self.bytes = [0; CLONE_ENTROPY_BYTES];
        std::hint::black_box(&self.bytes);
    }
}

#[cfg(any(test, not(all(target_os = "linux", target_arch = "x86_64"))))]
mod reference {
    use super::*;
    const CONTEXT: &str = "vesper.aether.clone-entropy/1";
    /// Bytes read from each source: four hardware words, or the OS generator.
    pub(super) const SOURCE_BYTES: usize = 32;

    fn os_entropy() -> Option<[u8; SOURCE_BYTES]> {
        #[cfg(unix)]
        {
            use std::io::Read;
            let mut b = [0u8; SOURCE_BYTES];
            let mut f = std::fs::File::open("/dev/urandom").ok()?;
            f.read_exact(&mut b).ok()?;
            Some(b)
        }
        #[cfg(not(unix))]
        {
            None
        }
    }

    pub(super) fn derive(
        hw: &[u8; SOURCE_BYTES],
        have_hw: bool,
        os: Option<[u8; SOURCE_BYTES]>,
    ) -> Result<[u8; CLONE_ENTROPY_BYTES], EntropyError> {
        if !have_hw && os.is_none() {
            return Err(EntropyError::NoSource);
        }
        let mut h = blake3::Hasher::new_derive_key(CONTEXT);
        h.update(&[u8::from(have_hw)]);
        if have_hw {
            h.update(hw);
        }
        h.update(&[u8::from(os.is_some())]);
        if let Some(os) = os {
            h.update(&os);
        }
        Ok(*h.finalize().as_bytes())
    }

    pub(super) fn gather(
        output: &mut [u8; CLONE_ENTROPY_BYTES],
    ) -> Result<(bool, bool), EntropyError> {
        let mut hw = [0u8; SOURCE_BYTES];
        let mut have_hw = hw_rng::instruction().is_some();
        if have_hw {
            for chunk in hw.as_chunks_mut::<{ size_of::<u64>() }>().0 {
                match hw_rng::word() {
                    Some(w) => chunk.copy_from_slice(&w.to_le_bytes()),
                    None => {
                        have_hw = false;
                        break;
                    }
                }
            }
        }
        let os = os_entropy();
        let derived = derive(&hw, have_hw, os);
        hw = [0; SOURCE_BYTES];
        std::hint::black_box(&hw);
        *output = derived?;
        Ok((have_hw, os.is_some()))
    }
}

impl CloneEntropy {
    /// Gathers 4 hardware words and 32 OS bytes and mixes them. Fails only if
    /// both sources are unavailable.
    pub fn gather() -> Result<Self, EntropyError> {
        let mut bytes = [0; CLONE_ENTROPY_BYTES];
        #[cfg(all(target_os = "linux", target_arch = "x86_64"))]
        let (have_hw, os) =
            crate::entropy_binding::gather_entropy(&mut bytes).ok_or(EntropyError::NoSource)?;
        #[cfg(not(all(target_os = "linux", target_arch = "x86_64")))]
        let (have_hw, os) = reference::gather(&mut bytes)?;
        Ok(Self {
            bytes,
            sources: EntropySources {
                hardware: if have_hw { hw_rng::instruction() } else { None },
                os,
                supplied: false,
            },
        })
    }
    /// Fixed bytes, for deterministic tests. Marked `supplied` in the sources.
    pub fn supplied(bytes: [u8; CLONE_ENTROPY_BYTES]) -> Self {
        Self {
            bytes,
            sources: EntropySources {
                hardware: None,
                os: false,
                supplied: true,
            },
        }
    }
    pub fn sources(&self) -> EntropySources {
        self.sources
    }
    pub(crate) fn bytes(&self) -> &[u8; CLONE_ENTROPY_BYTES] {
        &self.bytes
    }
}

#[cfg(all(test, target_os = "linux", target_arch = "x86_64"))]
mod tests {
    use super::reference::{SOURCE_BYTES, derive};
    use super::*;
    use crate::entropy_binding::{gather_entropy, mix_entropy};

    type Source = [u8; SOURCE_BYTES];

    fn sources(seed: u8) -> (Source, Source) {
        (
            std::array::from_fn(|i| seed.wrapping_add(i as u8)),
            std::array::from_fn(|i| seed.wrapping_sub(i as u8)),
        )
    }

    #[test]
    fn source_order_and_presence_match_blake3_reference() {
        let mut cases = 0;
        for seed in u8::MIN..=u8::MAX {
            let (hw, os) = sources(seed);
            for have_hw in [false, true] {
                for have_os in [false, true] {
                    cases += 1;
                    let mut out = [0xa5; CLONE_ENTROPY_BYTES];
                    let mixed = mix_entropy(
                        if have_hw { &hw } else { &[] },
                        if have_os { &os } else { &[] },
                        &mut out,
                    );
                    match derive(&hw, have_hw, have_os.then_some(os)) {
                        Ok(expected) => {
                            assert!(mixed);
                            assert_eq!(out, expected);
                        }
                        Err(EntropyError::NoSource) => {
                            assert!(!mixed);
                            assert_eq!(out, [0xa5; CLONE_ENTROPY_BYTES]);
                        }
                    }
                }
            }
        }
        assert_eq!(cases, 1_024);
        println!("\nflip-gate differential differences=0 cases={cases}");
    }

    #[test]
    fn partial_sources_or_wrong_output_lengths_leave_the_buffer_untouched() {
        let valid = [0x5a; SOURCE_BYTES];
        for size in [1, SOURCE_BYTES - 1, SOURCE_BYTES + 1] {
            let partial = vec![0; size];
            let mut out = [0xa5; CLONE_ENTROPY_BYTES];
            assert!(!mix_entropy(&partial, &valid, &mut out));
            assert!(!mix_entropy(&valid, &partial, &mut out));
            assert_eq!(out, [0xa5; CLONE_ENTROPY_BYTES]);
        }
        for size in [0, CLONE_ENTROPY_BYTES - 1, CLONE_ENTROPY_BYTES + 1] {
            let mut wrong = vec![0xa5; size];
            assert!(!mix_entropy(&valid, &valid, &mut wrong));
            assert_eq!(gather_entropy(&mut wrong), None);
            assert_eq!(wrong, vec![0xa5; size]);
        }
    }

    #[test]
    fn live_os_source_matches_reference() {
        let mut rust = [0; CLONE_ENTROPY_BYTES];
        let (_, os) = reference::gather(&mut rust).unwrap();
        rust.fill(0);
        std::hint::black_box(&rust);
        let first = CloneEntropy::gather().unwrap();
        let second = CloneEntropy::gather().unwrap();
        assert_eq!(first.sources().os, os);
        assert_eq!(second.sources().os, os);
        assert!(first.bytes() != second.bytes());
    }

    #[test]
    #[ignore = "benchmark, run in release with --ignored --nocapture"]
    #[cfg(feature = "vesper-port")]
    fn abba_entropy_mix() {
        use std::hint::black_box;

        // Exclude device reads and source preparation from both windows.
        let pairs: Vec<_> = (u8::MIN..=u8::MAX).map(sources).collect();
        let run = |mix: fn(&Source, &Source) -> [u8; CLONE_ENTROPY_BYTES]| {
            let mut sum = 0u64;
            for (hw, os) in black_box(&pairs) {
                sum += u64::from(black_box(mix(hw, os))[0]);
            }
            sum
        };
        let rust = || run(|hw, os| derive(hw, true, Some(*os)).unwrap());
        let vesper = || {
            run(|hw, os| {
                let mut output = [0; CLONE_ENTROPY_BYTES];
                assert!(mix_entropy(hw, os, &mut output));
                output
            })
        };
        assert_eq!(rust(), vesper());
        crate::port_abba::gate("entropy_mix", rust, vesper);
    }
}
