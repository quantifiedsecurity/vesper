//! AMD SEV-SNP collateral: VCEK/VLEK certificate extensions, the ARK →
//! ASK/ASVK → VCEK/VLEK chain (AMD's RSA-PSS encoding), the ARK's CRL,
//! binding of the certificate to the report (chip ID and TCB), and TCB
//! status against a relying-party baseline.
//!
//! AMD publishes no signed TCB-status collateral comparable to Intel's TCB
//! info: a VCEK is issued per chip *and per TCB*, so the report's
//! `REPORTED_TCB` must equal the TCB in the VCEK's extensions, and whether
//! that TCB is current is the relying party's call. [`SnpTcbBaseline`]
//! carries that decision and maps it to [`TcbStatus`]: `UpToDate` at or
//! above the baseline, `OutOfDate` below it. `Revoked` comes from the CRL
//! (a revoked ASK/ASVK is an [`AttestError::Revoked`]).
//!
//! Report versions 2–5 are accepted (see [`crate::snp`]). From version 3
//! the report names its processor (CPUID family/model), which must be the
//! collateral's product: a Genoa report cannot be checked against a Milan
//! chain even if a certificate happened to verify.
//!
//! Anti-rollback: [`VerifiedSnpReport::crl_this_update`] records the ARK
//! CRL's `thisUpdate`; [`check_snp_crl_floor`] rejects a CRL older than
//! one already accepted ([`AttestError::CollateralDowngrade`]).

use crate::chain::{
    Curve, RevocationScope, TrustRoot, crl_this_update, pem_certificates, verify_chain,
    verify_chain_with_crls,
};
#[cfg(test)]
use crate::claims::{
    TCB_BOOTLOADER_BYTE, TCB_MICROCODE_BYTE, TCB_RESERVED_BYTES, TCB_SNP_BYTE, TCB_TEE_BYTE,
};
use crate::error::AttestError;
use crate::intel::TcbStatus;
use crate::roots::{AmdProduct, AmdSigningKey, amd_intermediate};
use crate::snp::{
    CPUID_FAMILY, CPUID_MODEL, SNP_SIGNING_KEY_VCEK, SNP_SIGNING_KEY_VLEK, SnpReport, product_code,
};

/// AMD's arc for VCEK/VLEK extensions.
pub const AMD_EXT_ARC: &str = "1.3.6.1.4.1.3704.1";

/// Report flag bit 1: `MASK_CHIP_ID` (chip ID reported as zero).
pub const SNP_FLAG_MASK_CHIP_ID: u32 = 1 << 1;

/// A decoded SEV-SNP `TCB_VERSION`. Milan and Genoa: bootloader, TEE,
/// 4 reserved bytes, SNP, microcode. Turin: FMC, bootloader, TEE, SNP,
/// 3 reserved bytes, microcode.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct AmdTcb {
    /// Turin only.
    pub fmc: Option<u8>,
    pub bootloader: u8,
    pub tee: u8,
    pub snp: u8,
    pub microcode: u8,
}

/// Byte positions of the Turin `TCB_VERSION` components; Milan and Genoa
/// use the `claims::SnpTcbVersion` positions.
#[cfg(test)]
const TURIN_TCB_FMC_BYTE: usize = 0;
#[cfg(test)]
const TURIN_TCB_BOOTLOADER_BYTE: usize = 1;
#[cfg(test)]
const TURIN_TCB_TEE_BYTE: usize = 2;
#[cfg(test)]
const TURIN_TCB_SNP_BYTE: usize = 3;
#[cfg(test)]
const TURIN_TCB_RESERVED_BYTES: std::ops::Range<usize> = 4..7;
#[cfg(test)]
const TURIN_TCB_MICROCODE_BYTE: usize = 7;

const CRL_FLOOR_MISSING: u64 = 1;
const CRL_FLOOR_DOWNGRADE: u64 = 2;

/// The port's verdicts on the report's processor (`amd_check_report_product`).
const SNP_PRODUCT_OK: u64 = 0;
const SNP_PRODUCT_MISMATCH: u64 = 1;
const SNP_PRODUCT_VENICE: u64 = 2;
/// The port's verdicts on the report's signing key (`amd_check_signing_key`).
const SNP_KEY_OK: u64 = 0;
const SNP_KEY_UNSUPPORTED: u64 = 1;
/// The port's verdicts on the certificate binding (`amd_check_cert_binding`).
const SNP_BIND_OK: u64 = 0;
const SNP_BIND_TCB_MISMATCH: u64 = 1;
const SNP_BIND_MASK_CHIP_ID: u64 = 2;
const SNP_BIND_VCEK_NO_HW_ID: u64 = 3;
const SNP_BIND_VLEK_HW_ID: u64 = 5;

impl AmdTcb {
    /// Decode a raw `TCB_VERSION`; reserved bytes must be zero.
    pub fn from_raw(product: AmdProduct, raw: u64) -> Result<Self, AttestError> {
        let is_turin = product == AmdProduct::Turin;
        let decoded = crate::port_binding::amd_tcb_from_raw(is_turin, raw);
        if !decoded.ok {
            return Err(AttestError::Collateral {
                what: "TCB_VERSION",
                reason: "reserved bytes are not zero".into(),
            });
        }
        Ok(AmdTcb {
            fmc: is_turin.then_some(decoded.fmc as u8),
            bootloader: decoded.bootloader as u8,
            tee: decoded.tee as u8,
            snp: decoded.snp as u8,
            microcode: decoded.microcode as u8,
        })
    }

    pub fn to_raw(self, product: AmdProduct) -> u64 {
        crate::port_binding::amd_tcb_to_raw(
            product == AmdProduct::Turin,
            u64::from(self.fmc.unwrap_or(0)),
            u64::from(self.bootloader),
            u64::from(self.tee),
            u64::from(self.snp),
            u64::from(self.microcode),
        )
    }

    /// Every component at least `floor`'s.
    pub fn at_least(&self, floor: &AmdTcb) -> bool {
        crate::port_binding::amd_tcb_at_least(
            u64::from(self.fmc.unwrap_or(0)),
            u64::from(self.bootloader),
            u64::from(self.tee),
            u64::from(self.snp),
            u64::from(self.microcode),
            u64::from(floor.fmc.unwrap_or(0)),
            u64::from(floor.bootloader),
            u64::from(floor.tee),
            u64::from(floor.snp),
            u64::from(floor.microcode),
        )
    }
}

/// The relying party's view of the current AMD TCB for a product (for
/// example from AMD security bulletins).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SnpTcbBaseline {
    pub latest: AmdTcb,
}

impl SnpTcbBaseline {
    pub fn status(&self, reported: &AmdTcb) -> TcbStatus {
        if reported.at_least(&self.latest) {
            TcbStatus::UpToDate
        } else {
            TcbStatus::OutOfDate
        }
    }
}

/// Values from a VCEK or VLEK certificate's AMD extensions.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AmdCertExtensions {
    /// For example `Milan-B0`.
    pub product_name: String,
    pub tcb: AmdTcb,
    /// VCEK only: the chip ID (64 bytes on Milan/Genoa, 8 on Turin).
    pub hw_id: Option<Vec<u8>>,
    /// VLEK only: the cloud service provider ID.
    pub csp_id: Option<String>,
}

fn ext_err(reason: impl Into<String>) -> AttestError {
    AttestError::Collateral {
        what: "AMD certificate extension",
        reason: reason.into(),
    }
}

/// The KDS `hwID` length: 8 bytes on Turin, the 64-byte chip ID before.
#[cfg(test)]
const TURIN_HW_ID_LEN: usize = 8;
#[cfg(test)]
const HW_ID_LEN: usize = 64;

fn hw_id_len(product: AmdProduct) -> usize {
    crate::port_binding::amd_hw_id_len(product == AmdProduct::Turin) as usize
}

const AMD_OUT_FLAGS: usize = 0;
const AMD_OUT_BL: usize = 1;
const AMD_OUT_TEE: usize = 2;
const AMD_OUT_SNP: usize = 3;
const AMD_OUT_UCODE: usize = 4;
const AMD_OUT_FMC: usize = 5;
const AMD_OUT_PROD_START: usize = 6;
const AMD_OUT_PROD_END: usize = 7;
const AMD_OUT_HWID_START: usize = 8;
const AMD_OUT_HWID_END: usize = 9;
const AMD_OUT_CSP_START: usize = 10;
const AMD_OUT_CSP_END: usize = 11;
const AMD_OUT_LEN: usize = 12;

const AMD_FLAG_PROD: u64 = 1;
const AMD_FLAG_BL: u64 = 2;
const AMD_FLAG_TEE: u64 = 4;
const AMD_FLAG_SNP: u64 = 8;
const AMD_FLAG_UCODE: u64 = 16;
const AMD_FLAG_FMC: u64 = 32;
const AMD_FLAG_HWID: u64 = 64;
const AMD_FLAG_CSP: u64 = 128;

const AMD_ERR_OK: u64 = 0;
const AMD_ERR_TRAILING: u64 = 2;
const AMD_ERR_RESERVED_SPL: u64 = 4;
const AMD_ERR_UNKNOWN_EXT: u64 = 5;
const AMD_ERR_DUP_EXT: u64 = 6;

/// Parse the AMD extensions of a VCEK/VLEK certificate (DER).
pub fn parse_amd_cert_extensions(
    cert_der: &[u8],
    product: AmdProduct,
) -> Result<AmdCertExtensions, AttestError> {
    let want_hwid = hw_id_len(product);
    let mut out = [0u64; AMD_OUT_LEN];
    match crate::port::vesper::parse_amd_cert_ext(cert_der, want_hwid as u64, &mut out) {
        AMD_ERR_OK => {}
        AMD_ERR_TRAILING => return Err(ext_err("certificate: trailing bytes")),
        AMD_ERR_RESERVED_SPL => return Err(ext_err("reserved SPL is not zero")),
        AMD_ERR_UNKNOWN_EXT => return Err(ext_err("unknown AMD extension")),
        AMD_ERR_DUP_EXT => return Err(ext_err("duplicated AMD extension")),
        _ => return Err(ext_err("certificate: malformed DER")),
    }
    let flags = out[AMD_OUT_FLAGS];
    if (flags & AMD_FLAG_PROD) == 0 {
        return Err(ext_err("missing productName"));
    }
    let product_name = std::str::from_utf8(
        &cert_der[out[AMD_OUT_PROD_START] as usize..out[AMD_OUT_PROD_END] as usize],
    )
    .map_err(|_| ext_err("productName: invalid UTF-8"))?
    .to_owned();
    let family = product_name.split('-').next().unwrap_or("");
    if family != product.name() {
        return Err(AttestError::CollateralMismatch {
            what: "AMD certificate product name",
        });
    }
    let has_fmc = (flags & AMD_FLAG_FMC) != 0;
    let fmc = match (product, has_fmc) {
        (AmdProduct::Turin, true) => Some(out[AMD_OUT_FMC] as u8),
        (AmdProduct::Turin, false) => return Err(ext_err("missing fmcSPL")),
        (_, true) => return Err(ext_err("fmcSPL outside Turin")),
        (_, false) => None,
    };
    let hw_id = if (flags & AMD_FLAG_HWID) != 0 {
        let slice = &cert_der[out[AMD_OUT_HWID_START] as usize..out[AMD_OUT_HWID_END] as usize];
        if slice.len() != want_hwid {
            return Err(ext_err(format!(
                "hwID is {} bytes, expected {want_hwid}",
                slice.len()
            )));
        }
        Some(slice.to_vec())
    } else {
        None
    };
    let csp_id = if (flags & AMD_FLAG_CSP) != 0 {
        Some(
            std::str::from_utf8(
                &cert_der[out[AMD_OUT_CSP_START] as usize..out[AMD_OUT_CSP_END] as usize],
            )
            .map_err(|_| ext_err("cspID: invalid UTF-8"))?
            .to_owned(),
        )
    } else {
        None
    };
    if (flags & AMD_FLAG_BL) == 0 {
        return Err(ext_err("missing blSPL"));
    }
    if (flags & AMD_FLAG_TEE) == 0 {
        return Err(ext_err("missing teeSPL"));
    }
    if (flags & AMD_FLAG_SNP) == 0 {
        return Err(ext_err("missing snpSPL"));
    }
    if (flags & AMD_FLAG_UCODE) == 0 {
        return Err(ext_err("missing ucodeSPL"));
    }
    Ok(AmdCertExtensions {
        product_name,
        tcb: AmdTcb {
            fmc,
            bootloader: out[AMD_OUT_BL] as u8,
            tee: out[AMD_OUT_TEE] as u8,
            snp: out[AMD_OUT_SNP] as u8,
            microcode: out[AMD_OUT_UCODE] as u8,
        },
        hw_id,
        csp_id,
    })
}

/// Collateral for one SEV-SNP report.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnpCollateral {
    pub product: AmdProduct,
    pub signing_key: AmdSigningKey,
    /// The VCEK or VLEK (DER).
    pub leaf_der: Vec<u8>,
    /// The ASK/ASVK (DER); `None` uses the pinned one for
    /// `(product, signing_key)`.
    pub intermediate_der: Option<Vec<u8>>,
    /// The ARK's CRL for the product (DER). `None` skips revocation, which
    /// [`VerifiedSnpReport::revocation_checked`] records.
    pub crl_der: Option<Vec<u8>>,
}

impl SnpCollateral {
    /// Collateral from a KDS `cert_chain` response (`ASK` or `ASVK`, then
    /// `ARK`, PEM): the chain must hold exactly two certificates, and the
    /// ARK must be byte-identical to the pinned ARK for `product` (KDS
    /// serves a copy of the root that path building would otherwise
    /// ignore). The intermediate is used as served.
    pub fn from_kds_cert_chain(
        product: AmdProduct,
        signing_key: AmdSigningKey,
        leaf_der: Vec<u8>,
        cert_chain_pem: &[u8],
        crl_der: Option<Vec<u8>>,
    ) -> Result<Self, AttestError> {
        let certs = pem_certificates(cert_chain_pem)?;
        let [intermediate, ark] = <[Vec<u8>; 2]>::try_from(certs).map_err(|_| {
            AttestError::CertificateChain("KDS cert_chain must hold ASK/ASVK and ARK".into())
        })?;
        if ark.as_slice() != crate::roots::amd_ark(product).der()? {
            return Err(AttestError::CertificateChain(
                "KDS cert_chain ARK is not the pinned ARK".into(),
            ));
        }
        Ok(SnpCollateral {
            product,
            signing_key,
            leaf_der,
            intermediate_der: Some(intermediate),
            crl_der,
        })
    }
}

/// An SEV-SNP report whose chain, signature and certificate binding
/// verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedSnpReport {
    pub report: SnpReport,
    pub product: AmdProduct,
    pub signing_key: AmdSigningKey,
    pub certificate: AmdCertExtensions,
    pub reported_tcb: AmdTcb,
    /// `None` when no baseline was supplied.
    pub status: Option<TcbStatus>,
    pub revocation_checked: bool,
    /// The ARK CRL's `thisUpdate` (Unix seconds), when a CRL was checked.
    pub crl_this_update: Option<u64>,
}

/// Reject an ARK CRL older than one the verifier already accepted: `floor`
/// is the latest `thisUpdate` (Unix seconds) seen for the product. A
/// verification without a CRL passes only when `floor` is `None`.
pub fn check_snp_crl_floor(
    verified: &VerifiedSnpReport,
    floor: Option<u64>,
) -> Result<(), AttestError> {
    match crate::port_binding::amd_check_crl_floor(
        floor.is_some(),
        floor.unwrap_or(0),
        verified.crl_this_update.is_some(),
        verified.crl_this_update.unwrap_or(0),
    ) {
        CRL_FLOOR_MISSING => Err(AttestError::MissingCollateral {
            what: "ARK CRL (a newer one was accepted before)",
        }),
        CRL_FLOOR_DOWNGRADE => Err(AttestError::CollateralDowngrade {
            what: "ARK CRL thisUpdate",
            have: verified.crl_this_update.unwrap_or(0),
            floor: floor.unwrap_or(0),
        }),
        _ => Ok(()),
    }
}

/// Verify an SEV-SNP report against its VCEK/VLEK, the ASK/ASVK and the
/// product's ARK (`root`):
///
/// - the report's `SIGNING_KEY` matches the collateral (VCEK or VLEK);
/// - the chain verifies to `root` at `now_ns` (AMD's RSA-PSS encoding),
///   and, with a CRL, the ASK/ASVK is not revoked and the CRL is current
///   and signed by the ARK;
/// - the certificate's product name matches, its TCB equals the report's
///   `REPORTED_TCB`, and (VCEK) its hwID equals the report's `CHIP_ID`;
/// - the ECDSA P-384 signature over report bytes `0..0x2A0` verifies.
///
/// With a `baseline`, the reported TCB is mapped to a [`TcbStatus`].
/// Report data is not interpreted here.
pub fn verify_snp_collateral(
    bytes: &[u8],
    collateral: &SnpCollateral,
    root: &TrustRoot,
    now_ns: u64,
    baseline: Option<&SnpTcbBaseline>,
) -> Result<VerifiedSnpReport, AttestError> {
    let report = SnpReport::parse(bytes)?;
    check_report_product(&report, collateral.product)?;
    let key = check_signing_key(&report, collateral.signing_key)?;
    let intermediate = match &collateral.intermediate_der {
        Some(d) => d.clone(),
        None => amd_intermediate(collateral.product, key).der()?.to_vec(),
    };
    let chain = [intermediate];
    let leaf_key = match &collateral.crl_der {
        Some(crl) => verify_chain_with_crls(
            &collateral.leaf_der,
            &chain,
            root,
            now_ns,
            Curve::P384,
            &[crl.as_slice()],
            RevocationScope::IssuedByRoot,
        )?,
        None => verify_chain(&collateral.leaf_der, &chain, root, now_ns, Curve::P384)?,
    };
    let crl_this_update = collateral
        .crl_der
        .as_deref()
        .map(crl_this_update)
        .transpose()?;
    let certificate = parse_amd_cert_extensions(&collateral.leaf_der, collateral.product)?;
    let reported_tcb = AmdTcb::from_raw(collateral.product, report.reported_tcb)?;
    check_certificate_binding(&report, collateral.product, key, &certificate)?;
    leaf_key.verify_fixed(
        &report.signed_bytes(),
        &report.signature_r_s,
        "SNP report (VCEK/VLEK)",
    )?;
    Ok(VerifiedSnpReport {
        status: baseline.map(|b| b.status(&reported_tcb)),
        report,
        product: collateral.product,
        signing_key: key,
        certificate,
        reported_tcb,
        revocation_checked: collateral.crl_der.is_some(),
        crl_this_update,
    })
}

/// From version 3 the report's CPUID must name the collateral's product
/// (`amd_check_report_product` of the port).
fn check_report_product(report: &SnpReport, product: AmdProduct) -> Result<(), AttestError> {
    match crate::port_binding::amd_check_report_product(
        u64::from(report.version),
        u64::from(report.cpuid[CPUID_FAMILY]),
        u64::from(report.cpuid[CPUID_MODEL]),
        product_code(product),
    ) {
        SNP_PRODUCT_OK => Ok(()),
        SNP_PRODUCT_MISMATCH => Err(AttestError::CollateralMismatch {
            what: "report CPUID product vs collateral product",
        }),
        // AMD has not published a Venice ARK/ASK (VirTEE `sev` 7.x panics
        // "Venice SNP CA chain is not yet implemented"), and the Venice
        // TCB_VERSION layout drops the bootloader and microcode SVNs, so
        // there is nothing to pin or bind.
        SNP_PRODUCT_VENICE => Err(AttestError::MissingCollateral {
            what: "pinned AMD Venice ARK and VCEK TCB layout (not published)",
        }),
        _ => Err(AttestError::Collateral {
            what: "SNP report CPUID",
            reason: format!(
                "unknown processor family {:#04x} model {:#04x}",
                report.cpuid[CPUID_FAMILY], report.cpuid[CPUID_MODEL]
            ),
        }),
    }
}

/// The report's `SIGNING_KEY` is a VCEK or VLEK and the collateral's
/// (`amd_check_signing_key` of the port).
fn check_signing_key(
    report: &SnpReport,
    collateral_key: AmdSigningKey,
) -> Result<AmdSigningKey, AttestError> {
    match crate::port_binding::amd_check_signing_key(
        u64::from(report.flags),
        signing_key_code(collateral_key),
    ) {
        SNP_KEY_OK => Ok(collateral_key),
        SNP_KEY_UNSUPPORTED => Err(AttestError::UnsupportedAlgorithm {
            what: "SNP signing key",
            value: report.signing_key().into(),
        }),
        _ => Err(AttestError::CollateralMismatch {
            what: "report SIGNING_KEY vs collateral (VCEK/VLEK)",
        }),
    }
}

/// The certificate's TCB is `REPORTED_TCB`; a VCEK's hwID is `CHIP_ID`
/// (with chip ID masking off) and a VLEK has none
/// (`amd_check_cert_binding` of the port).
fn check_certificate_binding(
    report: &SnpReport,
    product: AmdProduct,
    key: AmdSigningKey,
    certificate: &AmdCertExtensions,
) -> Result<(), AttestError> {
    let hw_id = certificate.hw_id.as_deref();
    match crate::port_binding::amd_check_cert_binding(
        certificate.tcb.to_raw(product),
        report.reported_tcb,
        signing_key_code(key),
        u64::from(report.flags),
        hw_id.is_some(),
        hw_id.unwrap_or_default(),
        &report.chip_id,
    ) {
        SNP_BIND_OK => Ok(()),
        SNP_BIND_TCB_MISMATCH => Err(AttestError::CollateralMismatch {
            what: "certificate TCB vs REPORTED_TCB",
        }),
        SNP_BIND_MASK_CHIP_ID => Err(AttestError::CollateralMismatch {
            what: "MASK_CHIP_ID set: a VCEK cannot be bound to the report",
        }),
        SNP_BIND_VCEK_NO_HW_ID => Err(ext_err("VCEK without hwID")),
        SNP_BIND_VLEK_HW_ID => Err(ext_err("VLEK with hwID")),
        _ => Err(AttestError::CollateralMismatch {
            what: "VCEK hwID vs CHIP_ID",
        }),
    }
}

/// The report's `SIGNING_KEY` value for `key`.
fn signing_key_code(key: AmdSigningKey) -> u64 {
    u64::from(match key {
        AmdSigningKey::Vcek => SNP_SIGNING_KEY_VCEK,
        AmdSigningKey::Vlek => SNP_SIGNING_KEY_VLEK,
    })
}

#[cfg(test)]
mod binding_differential;

#[cfg(test)]
mod port_differential {
    use super::*;
    use std::hint::black_box;
    use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

    fn rust_from_raw(product: AmdProduct, raw: u64) -> Option<AmdTcb> {
        let b = raw.to_le_bytes();
        let (tcb, reserved) = match product {
            AmdProduct::Milan | AmdProduct::Genoa => (
                AmdTcb {
                    fmc: None,
                    bootloader: b[TCB_BOOTLOADER_BYTE],
                    tee: b[TCB_TEE_BYTE],
                    snp: b[TCB_SNP_BYTE],
                    microcode: b[TCB_MICROCODE_BYTE],
                },
                &b[TCB_RESERVED_BYTES],
            ),
            AmdProduct::Turin => (
                AmdTcb {
                    fmc: Some(b[TURIN_TCB_FMC_BYTE]),
                    bootloader: b[TURIN_TCB_BOOTLOADER_BYTE],
                    tee: b[TURIN_TCB_TEE_BYTE],
                    snp: b[TURIN_TCB_SNP_BYTE],
                    microcode: b[TURIN_TCB_MICROCODE_BYTE],
                },
                &b[TURIN_TCB_RESERVED_BYTES],
            ),
        };
        if reserved.iter().any(|&x| x != 0) {
            return None;
        }
        Some(tcb)
    }

    fn rust_to_raw(tcb: AmdTcb, product: AmdProduct) -> u64 {
        let mut b = [0u8; size_of::<u64>()];
        match product {
            AmdProduct::Milan | AmdProduct::Genoa => {
                b[TCB_BOOTLOADER_BYTE] = tcb.bootloader;
                b[TCB_TEE_BYTE] = tcb.tee;
                b[TCB_SNP_BYTE] = tcb.snp;
                b[TCB_MICROCODE_BYTE] = tcb.microcode;
            }
            AmdProduct::Turin => {
                b[TURIN_TCB_FMC_BYTE] = tcb.fmc.unwrap_or(0);
                b[TURIN_TCB_BOOTLOADER_BYTE] = tcb.bootloader;
                b[TURIN_TCB_TEE_BYTE] = tcb.tee;
                b[TURIN_TCB_SNP_BYTE] = tcb.snp;
                b[TURIN_TCB_MICROCODE_BYTE] = tcb.microcode;
            }
        }
        u64::from_le_bytes(b)
    }

    fn rust_at_least(a: &AmdTcb, b: &AmdTcb) -> bool {
        a.fmc.unwrap_or(0) >= b.fmc.unwrap_or(0)
            && a.bootloader >= b.bootloader
            && a.tee >= b.tee
            && a.snp >= b.snp
            && a.microcode >= b.microcode
    }

    fn rust_hw_id_len(product: AmdProduct) -> usize {
        if product == AmdProduct::Turin {
            TURIN_HW_ID_LEN
        } else {
            HW_ID_LEN
        }
    }

    fn rust_crl_floor(floor: Option<u64>, have: Option<u64>) -> u64 {
        match (floor, have) {
            (None, _) => 0,
            (Some(_), None) => CRL_FLOOR_MISSING,
            (Some(f), Some(h)) if h < f => CRL_FLOOR_DOWNGRADE,
            _ => 0,
        }
    }

    #[test]
    fn amd_policy_matches_rust_reference() {
        let mut state = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            state
        };
        for product in [AmdProduct::Milan, AmdProduct::Genoa, AmdProduct::Turin] {
            assert_eq!(hw_id_len(product), rust_hw_id_len(product));
            for i in 0..5_000u64 {
                let raw = if i % 2 == 0 {
                    // Valid reserved-zero TCB_VERSION
                    let tcb = AmdTcb {
                        fmc: (product == AmdProduct::Turin).then_some((next() & 0xff) as u8),
                        bootloader: (next() & 0xff) as u8,
                        tee: (next() & 0xff) as u8,
                        snp: (next() & 0xff) as u8,
                        microcode: (next() & 0xff) as u8,
                    };
                    rust_to_raw(tcb, product)
                } else {
                    next()
                };
                assert_eq!(
                    AmdTcb::from_raw(product, raw).ok(),
                    rust_from_raw(product, raw),
                    "from_raw({product:?}, {raw:#x})"
                );
                let t1 = AmdTcb {
                    fmc: (product == AmdProduct::Turin).then_some((next() & 0xff) as u8),
                    bootloader: (next() & 0xff) as u8,
                    tee: (next() & 0xff) as u8,
                    snp: (next() & 0xff) as u8,
                    microcode: (next() & 0xff) as u8,
                };
                let t2 = AmdTcb {
                    fmc: (product == AmdProduct::Turin).then_some((next() & 0xff) as u8),
                    bootloader: (next() & 0xff) as u8,
                    tee: (next() & 0xff) as u8,
                    snp: (next() & 0xff) as u8,
                    microcode: (next() & 0xff) as u8,
                };
                assert_eq!(t1.to_raw(product), rust_to_raw(t1, product));
                assert_eq!(t1.at_least(&t2), rust_at_least(&t1, &t2));
            }
        }
        let opts = [None, Some(0), Some(100), Some(200), Some(u64::MAX)];
        for floor in opts {
            for have in opts {
                assert_eq!(
                    crate::port_binding::amd_check_crl_floor(
                        floor.is_some(),
                        floor.unwrap_or(0),
                        have.is_some(),
                        have.unwrap_or(0),
                    ),
                    rust_crl_floor(floor, have),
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
    fn abba_amd_policy() {
        let rounds = 1_000u64;
        let rust_cycle = || {
            let mut acc = 0u64;
            for i in 0..rounds {
                let p = if i % 3 == 0 {
                    AmdProduct::Turin
                } else {
                    AmdProduct::Genoa
                };
                let t = AmdTcb {
                    fmc: (p == AmdProduct::Turin).then_some((i & 0xff) as u8),
                    bootloader: (i & 0xff) as u8,
                    tee: ((i >> 1) & 0xff) as u8,
                    snp: ((i >> 2) & 0xff) as u8,
                    microcode: ((i >> 3) & 0xff) as u8,
                };
                let raw = rust_to_raw(t, p);
                acc ^= raw;
                if let Some(d) = rust_from_raw(p, raw) {
                    acc ^= u64::from(rust_at_least(&d, &t));
                }
                acc ^= rust_hw_id_len(p) as u64;
                acc ^= rust_crl_floor(Some(i), Some(i ^ 1));
            }
            acc
        };
        let port_cycle = || {
            let mut acc = 0u64;
            for i in 0..rounds {
                let p = if i % 3 == 0 {
                    AmdProduct::Turin
                } else {
                    AmdProduct::Genoa
                };
                let t = AmdTcb {
                    fmc: (p == AmdProduct::Turin).then_some((i & 0xff) as u8),
                    bootloader: (i & 0xff) as u8,
                    tee: ((i >> 1) & 0xff) as u8,
                    snp: ((i >> 2) & 0xff) as u8,
                    microcode: ((i >> 3) & 0xff) as u8,
                };
                let raw = t.to_raw(p);
                acc ^= raw;
                if let Ok(d) = AmdTcb::from_raw(p, raw) {
                    acc ^= u64::from(d.at_least(&t));
                }
                acc ^= hw_id_len(p) as u64;
                acc ^= crate::port_binding::amd_check_crl_floor(true, i, true, i ^ 1);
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
                "amd_policy: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
                i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
                i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
                analysis.decision
            );
        }
    }
}
