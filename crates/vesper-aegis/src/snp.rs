//! AMD SEV-SNP `ATTESTATION_REPORT` (1184 bytes), signed with ECDSA
//! P-384/SHA-384 by the VCEK or VLEK.
//!
//! Supported versions (SEV-SNP firmware ABI):
//!
//! - 2: the original layout;
//! - 3 and 4: add CPUID family/model/stepping at `0x188..0x18B` (version 4
//!   has the version-3 layout, as in AMD's firmware and VirTEE `sev`);
//! - 5: adds `LAUNCH_MIT_VECTOR` (`0x1F8`) and `CURRENT_MIT_VECTOR`
//!   (`0x200`);
//! - 6: adds the extended TCBs `CURRENT_ETCB` (`0x220`), `LAUNCH_ETCB`
//!   (`0x240`) and `COMMITTED_ETCB` (`0x260`), 32 bytes each, which only
//!   "Venice" processors (family `1Ah`, models `50h..5Fh` and `C0h..CFh`)
//!   report; on every other processor they must be zero. Each ETCB holds
//!   fourteen one-byte SVNs (bits 111:0); bits 255:112 are reserved. The
//!   layout follows AMD's SEV-SNP firmware ABI and VirTEE `sev` 7.x
//!   (`EtcbVersion`, `ReportVariant::V6`).
//!
//! Versions above 6 and below 2 are rejected with
//! [`ParseError::UnsupportedValue`]. Every reserved byte of the version's
//! layout must be zero.

use crate::amd::{SnpCollateral, SnpTcbBaseline, VerifiedSnpReport, verify_snp_collateral};
use crate::chain::{Curve, TrustRoot, verify_chain};
use crate::claims::{
    AttestationClaims, ENCLAVE_FLAG_DEBUG_DISABLED, ENCLAVE_FLAG_SMT_MITIGATED, GuestRuntimeClaims,
    SnpTcbVersion, SupplyChainEvidence, TeeArch, ct_eq,
};
use crate::error::{AttestError, ParseError};

pub const SNP_REPORT_LEN: usize = 0x4A0;
pub const SNP_SIGNED_LEN: usize = 0x2A0;
pub const SNP_SIG_ALGO_ECDSA_P384_SHA384: u32 = 1;
/// Lowest and highest supported report versions.
pub const SNP_REPORT_MIN_VERSION: u32 = 2;
pub const SNP_REPORT_MAX_VERSION: u32 = 6;
/// First version with the mitigation vectors.
pub const SNP_REPORT_VERSION_MIT_VECTORS: u32 = 5;
/// First version with the extended TCBs.
pub const SNP_REPORT_VERSION_ETCB: u32 = 6;
/// First version with the CPUID family, model and stepping fields.
pub const SNP_REPORT_VERSION_CPUID: u32 = 3;
/// A signature component: a 72-byte little-endian field holding a 48-byte
/// P-384 scalar, zero-extended.
const SIG_COMPONENT_LE_LEN: usize = 72;
const P384_SCALAR_LEN: usize = 48;
/// Length of one `ETCB_VERSION` field.
pub const SNP_ETCB_LEN: usize = 32;
/// Guest policy bit 16: SMT allowed.
pub const SNP_POLICY_SMT: u64 = 1 << 16;
/// Guest policy bit 19: debugging allowed.
pub const SNP_POLICY_DEBUG: u64 = 1 << 19;
/// The SVNs of one `ETCB_VERSION` (bits 111:0); the rest is reserved.
const SNP_ETCB_SVNS: usize = 14;
/// `SIGNING_KEY` values: the VCEK and the VLEK.
pub(crate) const SNP_SIGNING_KEY_VCEK: u32 = 0;
pub(crate) const SNP_SIGNING_KEY_VLEK: u32 = 1;
/// Reserved fields of the signed bytes (named as in the parser's field
/// table): `0x04C..0x050`, `0x18B..0x1A0`, `0x1EB`, `0x1EF`,
/// `0x208..0x220` and `0x280..0x2A0`.
const RESERVED0_LEN: usize = 4;
const RESERVED1_LEN: usize = 21;
const RESERVED2_LEN: usize = 1;
const RESERVED3_LEN: usize = 1;
const RESERVED5_LEN: usize = 24;
const RESERVED7_LEN: usize = 32;
/// The signature's reserved tail, `0x330..0x4A0`.
const SIG_RESERVED_LEN: usize = 368;
/// Indexes of the CPUID family and model in [`SnpReport::cpuid`].
pub(crate) const CPUID_FAMILY: usize = 0;
pub(crate) const CPUID_MODEL: usize = 1;
/// The port's processor codes (`amd_cpuid_product`, and the collateral
/// product `amd_check_report_product` takes).
pub(crate) const PRODUCT_MILAN: u64 = 1;
pub(crate) const PRODUCT_GENOA: u64 = 2;
pub(crate) const PRODUCT_TURIN: u64 = 3;

/// The port's code for `product`.
pub(crate) fn product_code(product: crate::roots::AmdProduct) -> u64 {
    use crate::roots::AmdProduct;
    match product {
        AmdProduct::Milan => PRODUCT_MILAN,
        AmdProduct::Genoa => PRODUCT_GENOA,
        AmdProduct::Turin => PRODUCT_TURIN,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SnpReport {
    pub version: u32,
    pub guest_svn: u32,
    pub policy: u64,
    pub family_id: [u8; 16],
    pub image_id: [u8; 16],
    pub vmpl: u32,
    pub signature_algo: u32,
    pub current_tcb: u64,
    pub platform_info: u64,
    /// Bit 0 AUTHOR_KEY_EN, bit 1 MASK_CHIP_KEY, bits 2..=4 SIGNING_KEY.
    pub flags: u32,
    pub report_data: [u8; 64],
    pub measurement: [u8; 48],
    pub host_data: [u8; 32],
    pub id_key_digest: [u8; 48],
    pub author_key_digest: [u8; 48],
    pub report_id: [u8; 32],
    pub report_id_ma: [u8; 32],
    pub reported_tcb: u64,
    /// Version 3 only (zero in version 2): CPUID family, model, stepping.
    pub cpuid: [u8; 3],
    pub chip_id: [u8; 64],
    pub committed_tcb: u64,
    pub current_version: [u8; 3],
    pub committed_version: [u8; 3],
    pub launch_tcb: u64,
    /// Version 5 and later (zero before): mitigation vector at launch and
    /// now.
    pub launch_mit_vector: u64,
    pub current_mit_vector: u64,
    /// Version 6 on Venice only (`None` otherwise, where the bytes are
    /// zero): extended TCB now, at launch, and committed.
    pub current_etcb: Option<SnpEtcb>,
    pub launch_etcb: Option<SnpEtcb>,
    pub committed_etcb: Option<SnpEtcb>,
    /// Big-endian `r || s` (converted from the report's little-endian,
    /// zero-extended 72-byte components).
    pub signature_r_s: [u8; 96],
}

impl SnpReport {
    pub fn parse(bytes: &[u8]) -> Result<Self, ParseError> {
        let ((), p) =
            crate::port::parse(bytes, |w, d| crate::port::vesper::snp_parse(bytes, w, d))?;
        let mut f = p.fields();
        let version = f.u32();
        let guest_svn = f.u32();
        let policy = f.word();
        let family_id = f.array();
        let image_id = f.array();
        let vmpl = f.u32();
        let signature_algo = f.u32();
        let current_tcb = f.word();
        let platform_info = f.word();
        let flags = f.u32();
        let report_data = f.array();
        let measurement = f.array();
        let host_data = f.array();
        let id_key_digest = f.array();
        let author_key_digest = f.array();
        let report_id = f.array();
        let report_id_ma = f.array();
        let reported_tcb = f.word();
        let cpuid = f.array();
        let chip_id = f.array();
        let committed_tcb = f.word();
        let current_version = f.array();
        let committed_version = f.array();
        let launch_tcb = f.word();
        let launch_mit_vector = f.word();
        let current_mit_vector = f.word();
        let (current_etcb, launch_etcb, committed_etcb) = if f.word() == 1 {
            (
                Some(SnpEtcb::from_svns(f.array())),
                Some(SnpEtcb::from_svns(f.array())),
                Some(SnpEtcb::from_svns(f.array())),
            )
        } else {
            (None, None, None)
        };
        Ok(SnpReport {
            version,
            guest_svn,
            policy,
            family_id,
            image_id,
            vmpl,
            signature_algo,
            current_tcb,
            platform_info,
            flags,
            report_data,
            measurement,
            host_data,
            id_key_digest,
            author_key_digest,
            report_id,
            report_id_ma,
            reported_tcb,
            cpuid,
            chip_id,
            committed_tcb,
            current_version,
            committed_version,
            launch_tcb,
            launch_mit_vector,
            current_mit_vector,
            current_etcb,
            launch_etcb,
            committed_etcb,
            signature_r_s: f.derived(),
        })
    }

    /// Bytes `0x000..0x2A0`, which the VCEK signs.
    pub fn signed_bytes(&self) -> Vec<u8> {
        let mut o = Vec::with_capacity(SNP_SIGNED_LEN);
        o.extend_from_slice(&self.version.to_le_bytes());
        o.extend_from_slice(&self.guest_svn.to_le_bytes());
        o.extend_from_slice(&self.policy.to_le_bytes());
        o.extend_from_slice(&self.family_id);
        o.extend_from_slice(&self.image_id);
        o.extend_from_slice(&self.vmpl.to_le_bytes());
        o.extend_from_slice(&self.signature_algo.to_le_bytes());
        o.extend_from_slice(&self.current_tcb.to_le_bytes());
        o.extend_from_slice(&self.platform_info.to_le_bytes());
        o.extend_from_slice(&self.flags.to_le_bytes());
        o.extend_from_slice(&[0; RESERVED0_LEN]);
        o.extend_from_slice(&self.report_data);
        o.extend_from_slice(&self.measurement);
        o.extend_from_slice(&self.host_data);
        o.extend_from_slice(&self.id_key_digest);
        o.extend_from_slice(&self.author_key_digest);
        o.extend_from_slice(&self.report_id);
        o.extend_from_slice(&self.report_id_ma);
        o.extend_from_slice(&self.reported_tcb.to_le_bytes());
        o.extend_from_slice(&self.cpuid);
        o.extend_from_slice(&[0; RESERVED1_LEN]);
        o.extend_from_slice(&self.chip_id);
        o.extend_from_slice(&self.committed_tcb.to_le_bytes());
        o.extend_from_slice(&self.current_version);
        o.extend_from_slice(&[0; RESERVED2_LEN]);
        o.extend_from_slice(&self.committed_version);
        o.extend_from_slice(&[0; RESERVED3_LEN]);
        o.extend_from_slice(&self.launch_tcb.to_le_bytes());
        o.extend_from_slice(&self.launch_mit_vector.to_le_bytes());
        o.extend_from_slice(&self.current_mit_vector.to_le_bytes());
        o.extend_from_slice(&[0; RESERVED5_LEN]);
        for etcb in [&self.current_etcb, &self.launch_etcb, &self.committed_etcb] {
            o.extend_from_slice(&etcb.map(SnpEtcb::to_bytes).unwrap_or([0; SNP_ETCB_LEN]));
        }
        o.extend_from_slice(&[0; RESERVED7_LEN]);
        o
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut o = self.signed_bytes();
        for half in [
            &self.signature_r_s[..P384_SCALAR_LEN],
            &self.signature_r_s[P384_SCALAR_LEN..],
        ] {
            o.extend(half.iter().rev());
            o.extend_from_slice(&[0; SIG_COMPONENT_LE_LEN - P384_SCALAR_LEN]);
        }
        o.extend_from_slice(&[0; SIG_RESERVED_LEN]);
        o
    }

    /// Whether the CPUID fields (version 3 and later) name a "Venice"
    /// processor (family `1Ah`, model `50h..5Fh` or `C0h..CFh`, as in VirTEE
    /// `sev`'s `Generation::identify_cpu`).
    pub fn is_venice(&self) -> bool {
        crate::port_binding::amd_is_venice(
            u64::from(self.version),
            u64::from(self.cpuid[CPUID_FAMILY]),
            u64::from(self.cpuid[CPUID_MODEL]),
        )
    }

    /// `SIGNING_KEY` field: 0 = VCEK, 1 = VLEK, 7 = none.
    pub fn signing_key(&self) -> u32 {
        crate::port_binding::amd_signing_key(u64::from(self.flags)) as u32
    }

    /// The processor family named by the report's CPUID fields (version 3
    /// and later), following AMD's KDS "Determining the Product Name":
    /// family `19h` model `01h` is Milan and model `11h` Genoa; family `1Ah`
    /// with extended model 0 or 1 is Turin. `None` for version 2 (no CPUID)
    /// and for any other processor.
    pub fn product(&self) -> Option<crate::roots::AmdProduct> {
        use crate::roots::AmdProduct;
        match crate::port_binding::amd_cpuid_product(
            u64::from(self.version),
            u64::from(self.cpuid[CPUID_FAMILY]),
            u64::from(self.cpuid[CPUID_MODEL]),
        ) {
            PRODUCT_MILAN => Some(AmdProduct::Milan),
            PRODUCT_GENOA => Some(AmdProduct::Genoa),
            PRODUCT_TURIN => Some(AmdProduct::Turin),
            _ => None,
        }
    }
}

/// Verify an SEV-SNP report end to end and normalize it.
///
/// `vcek_chain` is `[VCEK, ASK]` (DER); the ARK is the configured `root`.
/// Checks: chain to `root` at `now_ns`; VCEK P-384 signature over bytes
/// `0..0x2A0`; report data equals the Vesper binding of `runtime`. SNP has
/// no runtime measurement registers, so the supply-chain digests are bound
/// by report data only. Not checked: VLEK-signed reports (rejected), AMD
/// KDS TCB collateral and CRLs; use [`verify_snp_report_with_collateral`].
pub fn verify_snp_report(
    bytes: &[u8],
    vcek_chain: &[Vec<u8>],
    root: &TrustRoot,
    now_ns: u64,
    runtime: &GuestRuntimeClaims,
) -> Result<AttestationClaims, AttestError> {
    let report = SnpReport::parse(bytes)?;
    if report.signing_key() != SNP_SIGNING_KEY_VCEK {
        return Err(AttestError::UnsupportedAlgorithm {
            what: "SNP signing key (only VCEK supported)",
            value: report.signing_key().into(),
        });
    }
    let (leaf, rest) = vcek_chain
        .split_first()
        .ok_or(AttestError::CertificateChain("empty VCEK chain".into()))?;
    let vcek = verify_chain(leaf, rest, root, now_ns, Curve::P384)?;
    vcek.verify_fixed(
        &report.signed_bytes(),
        &report.signature_r_s,
        "SNP report (VCEK)",
    )?;
    snp_vesper_claims(&report, runtime)
}

/// Check the Vesper report-data binding of a signature-verified report and
/// normalize it. SNP has no runtime measurement registers, so the
/// supply-chain digests are bound by report data only.
pub fn snp_vesper_claims(
    report: &SnpReport,
    runtime: &GuestRuntimeClaims,
) -> Result<AttestationClaims, AttestError> {
    if !ct_eq(&report.report_data, &runtime.report_data()) {
        return Err(AttestError::BindingMismatch {
            what: "SNP report data does not match runtime claims",
        });
    }
    let mut flags = 0;
    if report.policy & SNP_POLICY_DEBUG == 0 {
        flags |= ENCLAVE_FLAG_DEBUG_DISABLED;
    }
    if report.policy & SNP_POLICY_SMT == 0 {
        flags |= ENCLAVE_FLAG_SMT_MITIGATED;
    }
    let tcb = SnpTcbVersion::from_u64(report.reported_tcb);
    let mut claims = AttestationClaims::from_runtime(
        TeeArch::AmdSevSnp,
        u16::from_le_bytes([tcb.tee, tcb.snp]),
        flags,
        report.measurement,
        runtime,
        SupplyChainEvidence::ReportDataOnly,
    );
    claims.snp_reported_tcb = Some(tcb);
    claims.snp_vmpl = Some(report.vmpl);
    Ok(claims)
}

/// [`crate::amd::verify_snp_collateral`] (VCEK or VLEK chain, optional
/// CRL, certificate-to-report binding, optional TCB baseline) followed by
/// the Vesper binding of [`snp_vesper_claims`].
pub fn verify_snp_report_with_collateral(
    bytes: &[u8],
    collateral: &SnpCollateral,
    root: &TrustRoot,
    now_ns: u64,
    baseline: Option<&SnpTcbBaseline>,
    runtime: &GuestRuntimeClaims,
) -> Result<(AttestationClaims, VerifiedSnpReport), AttestError> {
    let verified = verify_snp_collateral(bytes, collateral, root, now_ns, baseline)?;
    let claims = snp_vesper_claims(&verified.report, runtime)?;
    Ok((claims, verified))
}

/// An `ETCB_VERSION` (version-6 reports on Venice): fourteen one-byte SVNs,
/// little-endian from bit 0, in AMD's order. Bytes 14..32 are reserved and
/// must be zero.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Hash)]
pub struct SnpEtcb {
    /// Bits 7:0, IP Key Manager (ASP) firmware.
    pub ip_key_manager: u8,
    /// Bits 15:8, MP1 (power management) firmware.
    pub mp1: u8,
    /// Bits 23:16, AMD Root of Trust FMC.
    pub art_fmc: u8,
    /// Bits 31:24, AMD Root of Trust runtime.
    pub art_rt: u8,
    /// Bits 39:32, High Availability and Debuggability firmware.
    pub had_driver: u8,
    /// Bits 47:40, boot driver (ASP).
    pub boot_driver: u8,
    /// Bits 55:48, PreEsid driver (ASP).
    pub pre_esid: u8,
    /// Bits 63:56, TMPM firmware.
    pub tmpm: u8,
    /// Bits 71:64, lowest microcode patch level of all cores.
    pub microcode: u8,
    /// Bits 79:72, SoC driver (ASP).
    pub soc_driver: u8,
    /// Bits 87:80, ASP OS driver.
    pub asp_os_driver: u8,
    /// Bits 95:88, FHP driver (ASP).
    pub fhp_driver: u8,
    /// Bits 103:96, DPE driver (ASP).
    pub dpe_driver: u8,
    /// Bits 111:104, AMD Root Guest.
    pub arg: u8,
}

impl SnpEtcb {
    pub fn parse(b: [u8; SNP_ETCB_LEN]) -> Result<Self, ParseError> {
        let ((), p) = crate::port::parse(&b, |w, _| crate::port::vesper::snp_etcb_parse(&b, w))?;
        Ok(SnpEtcb::from_svns(p.fields().array()))
    }

    /// The SVNs in wire order (the inverse of [`SnpEtcb::svns`]).
    fn from_svns(b: [u8; SNP_ETCB_SVNS]) -> Self {
        SnpEtcb {
            ip_key_manager: b[0],
            mp1: b[1],
            art_fmc: b[2],
            art_rt: b[3],
            had_driver: b[4],
            boot_driver: b[5],
            pre_esid: b[6],
            tmpm: b[7],
            microcode: b[8],
            soc_driver: b[9],
            asp_os_driver: b[10],
            fhp_driver: b[11],
            dpe_driver: b[12],
            arg: b[13],
        }
    }

    pub fn to_bytes(self) -> [u8; SNP_ETCB_LEN] {
        let mut b = [0u8; SNP_ETCB_LEN];
        b[..SNP_ETCB_SVNS].copy_from_slice(&self.svns());
        b
    }

    /// The fourteen SVNs in wire order (byte 0 first).
    pub fn svns(&self) -> [u8; SNP_ETCB_SVNS] {
        [
            self.ip_key_manager,
            self.mp1,
            self.art_fmc,
            self.art_rt,
            self.had_driver,
            self.boot_driver,
            self.pre_esid,
            self.tmpm,
            self.microcode,
            self.soc_driver,
            self.asp_os_driver,
            self.fhp_driver,
            self.dpe_driver,
            self.arg,
        ]
    }

    /// Every component at least `floor`'s (a component-wise, not
    /// lexicographic, comparison).
    pub fn at_least(&self, floor: &SnpEtcb) -> bool {
        crate::port_binding::amd_etcb_at_least(&self.svns(), &floor.svns())
    }
}

#[cfg(test)]
mod port_differential {
    use super::*;
    use crate::roots::AmdProduct;
    use std::hint::black_box;
    use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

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

    fn rust_is_venice(version: u32, cpuid: [u8; 3]) -> bool {
        version >= SNP_REPORT_VERSION_CPUID
            && cpuid[CPUID_FAMILY] == FAMILY_1AH
            && matches!(
                cpuid[CPUID_MODEL],
                VENICE_MODELS_A_FIRST..=VENICE_MODELS_A_LAST
                    | VENICE_MODELS_B_FIRST..=VENICE_MODELS_B_LAST
            )
    }

    fn rust_product(version: u32, cpuid: [u8; 3]) -> Option<AmdProduct> {
        if version < SNP_REPORT_VERSION_CPUID {
            return None;
        }
        match (cpuid[CPUID_FAMILY], cpuid[CPUID_MODEL]) {
            (FAMILY_19H, MILAN_MODEL) => Some(AmdProduct::Milan),
            (FAMILY_19H, GENOA_MODEL) => Some(AmdProduct::Genoa),
            (FAMILY_1AH, m) if m >> EXTENDED_MODEL_SHIFT <= TURIN_MAX_EXTENDED_MODEL => {
                Some(AmdProduct::Turin)
            }
            _ => None,
        }
    }

    fn dummy_report(version: u32, flags: u32, cpuid: [u8; 3]) -> SnpReport {
        SnpReport {
            version,
            guest_svn: 0,
            policy: 0,
            family_id: [0u8; 16],
            image_id: [0u8; 16],
            vmpl: 0,
            signature_algo: 0,
            current_tcb: 0,
            platform_info: 0,
            flags,
            report_data: [0u8; 64],
            measurement: [0u8; 48],
            host_data: [0u8; 32],
            id_key_digest: [0u8; 48],
            author_key_digest: [0u8; 48],
            report_id: [0u8; 32],
            report_id_ma: [0u8; 32],
            reported_tcb: 0,
            cpuid,
            chip_id: [0u8; 64],
            committed_tcb: 0,
            current_version: [0u8; 3],
            committed_version: [0u8; 3],
            launch_tcb: 0,
            launch_mit_vector: 0,
            current_mit_vector: 0,
            current_etcb: None,
            launch_etcb: None,
            committed_etcb: None,
            signature_r_s: [0u8; 96],
        }
    }

    #[test]
    fn snp_policy_matches_rust_reference() {
        for version in [2u32, 3, 5, 6] {
            for family in [0x18u8, 0x19, 0x1A, 0x1B] {
                for model in [
                    0x00u8, 0x01, 0x10, 0x11, 0x1F, 0x20, 0x4F, 0x50, 0x5F, 0x60, 0xBF, 0xC0, 0xCF,
                    0xD0,
                ] {
                    let cpuid = [family, model, 0];
                    let report = dummy_report(version, 0, cpuid);
                    assert_eq!(report.is_venice(), rust_is_venice(version, cpuid));
                    assert_eq!(report.product(), rust_product(version, cpuid));
                }
            }
        }
        for bits in 0u32..32 {
            let flags = bits << 1;
            let report = dummy_report(3, flags, [0; 3]);
            assert_eq!(
                report.signing_key(),
                (flags >> SNP_FLAGS_SIGNING_KEY_SHIFT) & SNP_FLAGS_SIGNING_KEY_MASK
            );
        }

        let base = SnpEtcb::default();
        for idx in 0..SNP_ETCB_SVNS {
            let mut svns = [5u8; SNP_ETCB_SVNS];
            let have = SnpEtcb::from_svns(svns);
            svns[idx] = 6;
            let higher = SnpEtcb::from_svns(svns);
            assert!(have.at_least(&base));
            assert!(!have.at_least(&higher));
            assert!(higher.at_least(&have));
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
    fn abba_snp_policy() {
        let rounds = 1_000u64;
        let have = SnpEtcb::from_svns([5u8; SNP_ETCB_SVNS]);
        let floor = SnpEtcb::from_svns([4u8; SNP_ETCB_SVNS]);
        let report = dummy_report(5, 1 << 2, [FAMILY_1AH, 0x55, 0]);
        let rust_cycle = || {
            let mut acc = 0u64;
            for _ in 0..rounds {
                acc ^= u64::from(rust_is_venice(report.version, report.cpuid));
                acc ^= u64::from(
                    (report.flags >> SNP_FLAGS_SIGNING_KEY_SHIFT) & SNP_FLAGS_SIGNING_KEY_MASK,
                );
                acc ^= rust_product(report.version, report.cpuid).map_or(0, |p| p as u64 + 1);
                acc ^= u64::from(have.svns().iter().zip(floor.svns()).all(|(h, f)| *h >= f));
            }
            acc
        };
        let port_cycle = || {
            let mut acc = 0u64;
            for _ in 0..rounds {
                acc ^= u64::from(report.is_venice());
                acc ^= u64::from(report.signing_key());
                acc ^= report.product().map_or(0, |p| p as u64 + 1);
                acc ^= u64::from(have.at_least(&floor));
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
        let bench = run_abba(
            run,
            &mut Arm(|| black_box(rust_cycle())),
            &mut Arm(|| black_box(port_cycle())),
        )
        .expect("ABBA run");
        let pairs = bench.pairs();
        let analysis = analyze_pairs(pairs, 5_000).expect("analysis");
        if let Some(i) = analysis.interval {
            println!(
                "snp_policy: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
                i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
                i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
                analysis.decision
            );
        }
    }
}
