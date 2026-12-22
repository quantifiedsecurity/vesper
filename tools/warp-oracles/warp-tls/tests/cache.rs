//! Allocation oracle for Vesper's raw packet loop. Each invocation owns
//! both peers, including key expansion, scratch allocation and cleanup.
#![cfg(target_os = "linux")]

mod allocation;

use oracle_warp_tls::raw_cache::{Mode, run, vesper__warp_2crypto__Cipher as Cipher};

const CIPHERS: [Cipher; 3] = [
    Cipher::Aes128Gcm,
    Cipher::Aes256Gcm,
    Cipher::ChaCha20Poly1305,
];
const WARMUP: u64 = 100;
const SAMPLES: u64 = 1_200;
const PACKETS: u64 = 3; // request, echo and ACK
const OPERATIONS: u64 = 2; // seal and open

fn count(cipher: Cipher, mode: Mode, rounds: u64) -> u64 {
    let initial = allocation::frees();
    let (outcome, allocations) = allocation::measure(|| run(cipher, rounds, mode));
    let freed = allocation::frees().wrapping_sub(initial);
    assert!(
        matches!(outcome, Ok(true)),
        "{cipher:?} {mode:?} {outcome:?}"
    );
    assert_eq!(allocations, freed, "{cipher:?} {mode:?} unbalanced cleanup");
    allocations
}

#[test]
fn warmed_packets_allocate_nothing() {
    for cipher in CIPHERS {
        let setup = count(cipher, Mode::PreparedKeys, WARMUP);
        assert!(setup > 0, "allocation probe did not detect setup");
        let full = count(cipher, Mode::PreparedKeys, WARMUP + SAMPLES);
        let baseline = count(cipher, Mode::OneShot, WARMUP);
        let control = count(cipher, Mode::OneShot, WARMUP + SAMPLES);
        eprintln!("{cipher:?} prepared {setup}/{full}, one-shot {baseline}/{control}");
        assert_eq!(full, setup, "{cipher:?} steady-state allocations");
        // The one-shot path constructs one AEAD per operation and one
        // additional header-protection block key when using AES.
        let handles = 1 + u64::from(cipher != Cipher::ChaCha20Poly1305);
        assert_eq!(control - baseline, SAMPLES * PACKETS * OPERATIONS * handles);
    }
}

#[test]
fn interoperability_updates_and_authenticated_delivery() {
    for cipher in CIPHERS {
        for mode in [Mode::Mixed, Mode::Rotate, Mode::Damaged] {
            count(cipher, mode, WARMUP);
        }
    }
}
