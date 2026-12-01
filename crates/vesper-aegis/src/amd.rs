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
use crate::claims::{
    TCB_BOOTLOADER_BYTE, TCB_MICROCODE_BYTE, TCB_RESERVED_BYTES, TCB_SNP_BYTE, TCB_TEE_BYTE,
};
use crate::error::AttestError;
use crate::intel::TcbStatus;
use crate::roots::{AmdProduct, AmdSigningKey, amd_intermediate};
use crate::snp::{
    CPUID_FAMILY, CPUID_MODEL, SNP_SIGNING_KEY_VCEK, SNP_SIGNING_KEY_VLEK, SnpReport,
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
const TURIN_TCB_FMC_BYTE: usize = 0;
const TURIN_TCB_BOOTLOADER_BYTE: usize = 1;
const TURIN_TCB_TEE_BYTE: usize = 2;
const TURIN_TCB_SNP_BYTE: usize = 3;
const TURIN_TCB_RESERVED_BYTES: std::ops::Range<usize> = 4..7;
const TURIN_TCB_MICROCODE_BYTE: usize = 7;

impl AmdTcb {
    /// Decode a raw `TCB_VERSION`; reserved bytes must be zero.
    pub fn from_raw(product: AmdProduct, raw: u64) -> Result<Self, AttestError> {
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
            return Err(AttestError::Collateral {
                what: "TCB_VERSION",
                reason: "reserved bytes are not zero".into(),
            });
        }
        Ok(tcb)
    }

    pub fn to_raw(self, product: AmdProduct) -> u64 {
        let mut b = [0u8; size_of::<u64>()];
        match product {
            AmdProduct::Milan | AmdProduct::Genoa => {
                b[TCB_BOOTLOADER_BYTE] = self.bootloader;
                b[TCB_TEE_BYTE] = self.tee;
                b[TCB_SNP_BYTE] = self.snp;
                b[TCB_MICROCODE_BYTE] = self.microcode;
            }
            AmdProduct::Turin => {
                b[TURIN_TCB_FMC_BYTE] = self.fmc.unwrap_or(0);
                b[TURIN_TCB_BOOTLOADER_BYTE] = self.bootloader;
                b[TURIN_TCB_TEE_BYTE] = self.tee;
                b[TURIN_TCB_SNP_BYTE] = self.snp;
                b[TURIN_TCB_MICROCODE_BYTE] = self.microcode;
            }
        }
        u64::from_le_bytes(b)
    }

    /// Every component at least `floor`'s.
    pub fn at_least(&self, floor: &AmdTcb) -> bool {
        self.fmc.unwrap_or(0) >= floor.fmc.unwrap_or(0)
            && self.bootloader >= floor.bootloader
            && self.tee >= floor.tee
            && self.snp >= floor.snp
            && self.microcode >= floor.microcode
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
const TURIN_HW_ID_LEN: usize = 8;
const HW_ID_LEN: usize = 64;

fn hw_id_len(product: AmdProduct) -> usize {
    if product == AmdProduct::Turin {
        TURIN_HW_ID_LEN
    } else {
        HW_ID_LEN
    }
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
    match (floor, verified.crl_this_update) {
        (None, _) => Ok(()),
        (Some(_), None) => Err(AttestError::MissingCollateral {
            what: "ARK CRL (a newer one was accepted before)",
        }),
        (Some(floor), Some(have)) if have < floor => Err(AttestError::CollateralDowngrade {
            what: "ARK CRL thisUpdate",
            have,
            floor,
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
    if report.version >= crate::snp::SNP_REPORT_VERSION_CPUID {
        match report.product() {
            Some(p) if p == collateral.product => {}
            Some(_) => {
                return Err(AttestError::CollateralMismatch {
                    what: "report CPUID product vs collateral product",
                });
            }
            None if report.is_venice() => {
                // AMD has not published a Venice ARK/ASK (VirTEE `sev`
                // 7.x panics "Venice SNP CA chain is not yet implemented"),
                // and the Venice TCB_VERSION layout drops the bootloader
                // and microcode SVNs, so there is nothing to pin or bind.
                return Err(AttestError::MissingCollateral {
                    what: "pinned AMD Venice ARK and VCEK TCB layout (not published)",
                });
            }
            None => {
                return Err(AttestError::Collateral {
                    what: "SNP report CPUID",
                    reason: format!(
                        "unknown processor family {:#04x} model {:#04x}",
                        report.cpuid[CPUID_FAMILY], report.cpuid[CPUID_MODEL]
                    ),
                });
            }
        }
    }
    let key = match report.signing_key() {
        SNP_SIGNING_KEY_VCEK => AmdSigningKey::Vcek,
        SNP_SIGNING_KEY_VLEK => AmdSigningKey::Vlek,
        other => {
            return Err(AttestError::UnsupportedAlgorithm {
                what: "SNP signing key",
                value: other.into(),
            });
        }
    };
    if key != collateral.signing_key {
        return Err(AttestError::CollateralMismatch {
            what: "report SIGNING_KEY vs collateral (VCEK/VLEK)",
        });
    }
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
    if certificate.tcb != reported_tcb {
        return Err(AttestError::CollateralMismatch {
            what: "certificate TCB vs REPORTED_TCB",
        });
    }
    match key {
        AmdSigningKey::Vcek => {
            if report.flags & SNP_FLAG_MASK_CHIP_ID != 0 {
                return Err(AttestError::CollateralMismatch {
                    what: "MASK_CHIP_ID set: a VCEK cannot be bound to the report",
                });
            }
            let id = certificate
                .hw_id
                .as_deref()
                .ok_or_else(|| ext_err("VCEK without hwID"))?;
            if report.chip_id[..id.len()] != *id
                || report.chip_id[id.len()..].iter().any(|&b| b != 0)
            {
                return Err(AttestError::CollateralMismatch {
                    what: "VCEK hwID vs CHIP_ID",
                });
            }
        }
        AmdSigningKey::Vlek => {
            if certificate.hw_id.is_some() {
                return Err(ext_err("VLEK with hwID"));
            }
        }
    }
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
