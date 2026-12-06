//! The differential and ABBA benchmark for the SNP collateral checks of
//! [`super::verify_snp_collateral`] that moved to the port
//! (`amd_check_report_product`, `amd_check_signing_key` and
//! `amd_check_cert_binding` in `vesper/src/amd_policy.ves`): the Rust they
//! replaced, kept here as the reference, against the port on every
//! processor code, every low flag byte and a sweep of certificate bindings.

use super::*;
use crate::snp::{
    PRODUCT_GENOA, PRODUCT_MILAN, PRODUCT_TURIN, SNP_REPORT_VERSION_CPUID, SNP_REPORT_VERSION_ETCB,
    SNP_REPORT_VERSION_MIT_VECTORS,
};
use std::hint::black_box;
use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

/// The verdicts the catch-all arms of the adapters stand for.
const SNP_PRODUCT_UNKNOWN: u64 = 3;
const SNP_KEY_MISMATCH: u64 = 2;
const SNP_BIND_HW_ID_MISMATCH: u64 = 4;

const SNP_FLAGS_SIGNING_KEY_SHIFT: u32 = 2;
const SNP_FLAGS_SIGNING_KEY_MASK: u32 = 7;
const FAMILY_19H: u8 = 0x19;
const FAMILY_1AH: u8 = 0x1A;
const MILAN_MODEL: u8 = 0x01;
const GENOA_MODEL: u8 = 0x11;
const EXTENDED_MODEL_SHIFT: u32 = 4;
const TURIN_MAX_EXTENDED_MODEL: u8 = 1;
const VENICE_MODELS_A_FIRST: u8 = 0x50;
const VENICE_MODELS_A_LAST: u8 = 0x5F;
const VENICE_MODELS_B_FIRST: u8 = 0xC0;
const VENICE_MODELS_B_LAST: u8 = 0xCF;
const CHIP_ID_LEN: usize = 64;
const TURIN_HW_ID_LEN: usize = 8;
const ALL_PRODUCTS: [AmdProduct; 3] = [AmdProduct::Milan, AmdProduct::Genoa, AmdProduct::Turin];
const ALL_KEYS: [AmdSigningKey; 2] = [AmdSigningKey::Vcek, AmdSigningKey::Vlek];

fn rust_product(version: u32, family: u8, model: u8) -> Option<u64> {
    if version < SNP_REPORT_VERSION_CPUID {
        return None;
    }
    match (family, model) {
        (FAMILY_19H, MILAN_MODEL) => Some(PRODUCT_MILAN),
        (FAMILY_19H, GENOA_MODEL) => Some(PRODUCT_GENOA),
        (FAMILY_1AH, m) if m >> EXTENDED_MODEL_SHIFT <= TURIN_MAX_EXTENDED_MODEL => {
            Some(PRODUCT_TURIN)
        }
        _ => None,
    }
}

fn rust_is_venice(version: u32, family: u8, model: u8) -> bool {
    version >= SNP_REPORT_VERSION_CPUID
        && family == FAMILY_1AH
        && matches!(
            model,
            VENICE_MODELS_A_FIRST..=VENICE_MODELS_A_LAST
                | VENICE_MODELS_B_FIRST..=VENICE_MODELS_B_LAST
        )
}

fn rust_report_product(version: u32, family: u8, model: u8, collateral: u64) -> u64 {
    if version < SNP_REPORT_VERSION_CPUID {
        return SNP_PRODUCT_OK;
    }
    match rust_product(version, family, model) {
        Some(p) if p == collateral => SNP_PRODUCT_OK,
        Some(_) => SNP_PRODUCT_MISMATCH,
        None if rust_is_venice(version, family, model) => SNP_PRODUCT_VENICE,
        None => SNP_PRODUCT_UNKNOWN,
    }
}

fn rust_signing_key(flags: u32, collateral: AmdSigningKey) -> u64 {
    let key = match (flags >> SNP_FLAGS_SIGNING_KEY_SHIFT) & SNP_FLAGS_SIGNING_KEY_MASK {
        SNP_SIGNING_KEY_VCEK => AmdSigningKey::Vcek,
        SNP_SIGNING_KEY_VLEK => AmdSigningKey::Vlek,
        _ => return SNP_KEY_UNSUPPORTED,
    };
    if key != collateral {
        return SNP_KEY_MISMATCH;
    }
    SNP_KEY_OK
}

fn rust_cert_binding(
    cert: AmdTcb,
    reported: AmdTcb,
    key: AmdSigningKey,
    flags: u32,
    hw_id: Option<&[u8]>,
    chip_id: &[u8; CHIP_ID_LEN],
) -> u64 {
    if cert != reported {
        return SNP_BIND_TCB_MISMATCH;
    }
    match key {
        AmdSigningKey::Vcek => {
            if flags & SNP_FLAG_MASK_CHIP_ID != 0 {
                return SNP_BIND_MASK_CHIP_ID;
            }
            let Some(id) = hw_id else {
                return SNP_BIND_VCEK_NO_HW_ID;
            };
            if chip_id[..id.len()] != *id || chip_id[id.len()..].iter().any(|&b| b != 0) {
                return SNP_BIND_HW_ID_MISMATCH;
            }
            SNP_BIND_OK
        }
        AmdSigningKey::Vlek => {
            if hw_id.is_some() {
                return SNP_BIND_VLEK_HW_ID;
            }
            SNP_BIND_OK
        }
    }
}

fn port_cert_binding(
    product: AmdProduct,
    cert: AmdTcb,
    reported_raw: u64,
    key: AmdSigningKey,
    flags: u32,
    hw_id: Option<&[u8]>,
    chip_id: &[u8; CHIP_ID_LEN],
) -> u64 {
    crate::port_binding::amd_check_cert_binding(
        cert.to_raw(product),
        reported_raw,
        signing_key_code(key),
        u64::from(flags),
        hw_id.is_some(),
        hw_id.unwrap_or_default(),
        chip_id,
    )
}

/// A xorshift64 stream.
fn xorshift(state: &mut u64) -> u64 {
    *state ^= *state << 13;
    *state ^= *state >> 7;
    *state ^= *state << 17;
    *state
}

fn random_tcb(product: AmdProduct, state: &mut u64) -> AmdTcb {
    let [fmc, bootloader, tee, snp, microcode, ..] = xorshift(state).to_le_bytes();
    AmdTcb {
        fmc: (product == AmdProduct::Turin).then_some(fmc),
        bootloader,
        tee,
        snp,
        microcode,
    }
}

/// A chip ID of `hw_id` zero-extended, then (by `variant`) left alone, with
/// one hwID byte flipped, or with one tail byte set.
fn chip_id_for(hw_id: &[u8], variant: u64, state: &mut u64) -> [u8; CHIP_ID_LEN] {
    let mut chip_id = [0u8; CHIP_ID_LEN];
    chip_id[..hw_id.len()].copy_from_slice(hw_id);
    let pick = xorshift(state) as usize;
    match variant % 3 {
        1 if !hw_id.is_empty() => chip_id[pick % hw_id.len()] ^= 1,
        2 if hw_id.len() < CHIP_ID_LEN => {
            chip_id[hw_id.len() + pick % (CHIP_ID_LEN - hw_id.len())] = 1;
        }
        _ => {}
    }
    chip_id
}

#[test]
fn report_product_and_key_match_rust_reference() {
    for version in [
        SNP_REPORT_VERSION_CPUID - 1,
        SNP_REPORT_VERSION_CPUID,
        SNP_REPORT_VERSION_MIT_VECTORS,
        SNP_REPORT_VERSION_ETCB,
    ] {
        for family in [0x00u8, 0x18, FAMILY_19H, FAMILY_1AH, 0x1B, 0xFF] {
            for model in 0..=u8::MAX {
                for product in ALL_PRODUCTS {
                    let code = product_code(product);
                    assert_eq!(
                        crate::port_binding::amd_check_report_product(
                            u64::from(version),
                            u64::from(family),
                            u64::from(model),
                            code,
                        ),
                        rust_report_product(version, family, model, code),
                        "version {version} family {family:#x} model {model:#x} {product:?}"
                    );
                }
            }
        }
    }
    for flags in 0..=u32::from(u8::MAX) {
        for key in ALL_KEYS {
            assert_eq!(
                crate::port_binding::amd_check_signing_key(u64::from(flags), signing_key_code(key)),
                rust_signing_key(flags, key),
                "flags {flags:#x} {key:?}"
            );
        }
    }
}

#[test]
fn cert_binding_matches_rust_reference() {
    let mut state = 0x9e37_79b9_7f4a_7c15u64;
    for product in ALL_PRODUCTS {
        let hw_len = if product == AmdProduct::Turin {
            TURIN_HW_ID_LEN
        } else {
            CHIP_ID_LEN
        };
        for case in 0..4_000u64 {
            let cert = random_tcb(product, &mut state);
            let reported = if case % 5 == 0 {
                random_tcb(product, &mut state)
            } else {
                cert
            };
            let key = ALL_KEYS[(case % 2) as usize];
            let flags = (xorshift(&mut state) as u32) & u32::from(u8::MAX);
            let hw_id: Vec<u8> = (0..hw_len).map(|_| xorshift(&mut state) as u8).collect();
            let chip_id = chip_id_for(&hw_id, case / 2, &mut state);
            let hw_id = (case % 7 != 0).then_some(hw_id.as_slice());
            assert_eq!(
                port_cert_binding(
                    product,
                    cert,
                    reported.to_raw(product),
                    key,
                    flags,
                    hw_id,
                    &chip_id,
                ),
                rust_cert_binding(cert, reported, key, flags, hw_id, &chip_id),
                "{product:?} case {case}"
            );
        }
    }
}

struct Arm<F: FnMut() -> u64>(F);

impl<F: FnMut() -> u64> BenchCase for Arm<F> {
    type Input = ();
    type Output = u64;
    type Error = ();
    fn setup(&mut self, _: Invocation) -> Result<(), ()> {
        Ok(())
    }
    fn run(&mut self, (): ()) -> Result<u64, ()> {
        Ok((self.0)())
    }
}

#[test]
#[ignore = "benchmark; run in release with --ignored --nocapture"]
fn abba_amd_binding() {
    let rounds = 1_000u64;
    let product = AmdProduct::Genoa;
    let tcb = AmdTcb {
        fmc: None,
        bootloader: 3,
        tee: 0,
        snp: 8,
        microcode: 115,
    };
    let hw_id: Vec<u8> = (0..CHIP_ID_LEN as u8).collect();
    let mut chip_id = [0u8; CHIP_ID_LEN];
    chip_id.copy_from_slice(&hw_id);
    let version = SNP_REPORT_VERSION_ETCB;
    let family = FAMILY_19H;
    let reported_raw = tcb.to_raw(product);
    // Every input goes through black_box each round, so neither arm can
    // hoist the loop-invariant checks out of the loop.
    let rust_cycle = || {
        let mut acc = 0u64;
        for i in 0..rounds {
            let model = i as u8;
            acc ^= rust_report_product(black_box(version), black_box(family), model, PRODUCT_GENOA);
            acc ^= rust_signing_key(
                (i as u32) << SNP_FLAGS_SIGNING_KEY_SHIFT,
                AmdSigningKey::Vcek,
            );
            acc ^= rust_cert_binding(
                black_box(tcb),
                black_box(tcb),
                AmdSigningKey::Vcek,
                black_box(0),
                Some(black_box(hw_id.as_slice())),
                black_box(&chip_id),
            );
        }
        acc
    };
    let port_cycle = || {
        let mut acc = 0u64;
        for i in 0..rounds {
            let model = i as u8;
            acc ^= crate::port_binding::amd_check_report_product(
                u64::from(black_box(version)),
                u64::from(black_box(family)),
                u64::from(model),
                PRODUCT_GENOA,
            );
            acc ^= crate::port_binding::amd_check_signing_key(
                i << SNP_FLAGS_SIGNING_KEY_SHIFT,
                signing_key_code(AmdSigningKey::Vcek),
            );
            acc ^= port_cert_binding(
                product,
                black_box(tcb),
                black_box(reported_raw),
                AmdSigningKey::Vcek,
                black_box(0),
                Some(black_box(hw_id.as_slice())),
                black_box(&chip_id),
            );
        }
        acc
    };
    assert_eq!(rust_cycle(), port_cycle());
    let run = RunConfig {
        epochs: 30,
        warmup_epochs: 2,
        operations_per_window: 8,
        max_total_calls: 100_000,
        max_elapsed_nanos: 600_000_000_000,
        layout_seed: 1,
    };
    let report = run_abba(
        run,
        &mut Arm(|| black_box(rust_cycle())),
        &mut Arm(|| black_box(port_cycle())),
    )
    .expect("ABBA run");
    let pairs = report.pairs();
    let analysis = analyze_pairs(pairs, 5_000).expect("analysis");
    if let Some(i) = analysis.interval {
        println!(
            "amd_binding: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
            i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
            i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
            analysis.decision
        );
    }
}
