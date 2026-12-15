//! Intel DCAP collateral for TDX quotes: PCK certificate SGX extensions,
//! signed TCB info (v3, `id = "TDX"`) and QE identity (v2, `id = "TD_QE"`),
//! PCK and root CA CRLs, and TCB status evaluation.
//!
//! The evaluation follows Intel's published algorithm for TDX TCB info
//! (PCS API v4, "TDX TCB Info" and "Enclave Identity" sections):
//!
//! 1. The first TCB level (levels are sorted, newest first) whose 16 SGX
//!    component SVNs are all `<=` the PCK certificate's, whose PCESVN is
//!    `<=` the PCK's, and whose TDX component SVNs are all `<=` the TD
//!    report's `TEE_TCB_SVN` gives the platform status. TDX components are
//!    compared from index 2 when the TCB info has `tdxModuleIdentities` and
//!    `TEE_TCB_SVN[1] > 0` (the module's own levels cover indexes 0 and 1),
//!    otherwise from index 0, and then the selected level's component 1
//!    must equal `TEE_TCB_SVN[1]`.
//! 2. The QE report must match the QE identity (MRSIGNER, ISVPRODID,
//!    masked MISCSELECT and ATTRIBUTES); the first QE level with
//!    `isvsvn <=` the QE's ISVSVN gives the QE status.
//! 3. The TDX module must match `tdxModule` (or, for `TEE_TCB_SVN[1] > 0`,
//!    the `TDX_<major>` entry of `tdxModuleIdentities`, whose levels give a
//!    module status).
//! 4. Statuses converge as in Intel's QVL: a `Revoked` QE or module makes
//!    the result `Revoked`; an `OutOfDate` QE or module turns `UpToDate`/
//!    `SWHardeningNeeded` into `OutOfDate` and `ConfigurationNeeded`/
//!    `ConfigurationAndSWHardeningNeeded` into `OutOfDateConfigurationNeeded`.
//!
//! Every input here is untrusted until its signature and chain are checked;
//! malformed, duplicated or unsupported fields are typed errors.

use crate::chain::{
    Curve, RevocationScope, TrustRoot, pem_certificates, verify_by_certificate,
    verify_chain_with_crls,
};
use crate::error::AttestError;
use crate::tdx::{QeReportBody, TEE_TCB_SVN_MAJOR, TEE_TCB_SVN_MINOR, TdxQuote};
use crate::time::{iso8601_utc_to_unix, unix_seconds};

/// Intel SGX extension in PCK certificates.
pub const SGX_EXTENSION_OID: &str = "1.2.840.113741.1.13.1";
/// SGX and TDX TCBs have sixteen one-byte SVN components.
pub(crate) const TCB_COMPONENTS: usize = 16;
/// Intel PCS collateral formats this crate reads: TCB info version 3 with
/// `tcbType` 0, and QE identity version 2.
pub(crate) const TCB_INFO_VERSION: u32 = 3;
pub(crate) const TCB_TYPE: u32 = 0;
pub(crate) const QE_IDENTITY_VERSION: u32 = 2;

/// A TCB status as Intel publishes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum TcbStatus {
    UpToDate,
    SWHardeningNeeded,
    ConfigurationNeeded,
    ConfigurationAndSWHardeningNeeded,
    OutOfDate,
    OutOfDateConfigurationNeeded,
    Revoked,
}

impl TcbStatus {
    pub fn parse(s: &str) -> Result<Self, AttestError> {
        Ok(match s {
            "UpToDate" => TcbStatus::UpToDate,
            "SWHardeningNeeded" => TcbStatus::SWHardeningNeeded,
            "ConfigurationNeeded" => TcbStatus::ConfigurationNeeded,
            "ConfigurationAndSWHardeningNeeded" => TcbStatus::ConfigurationAndSWHardeningNeeded,
            "OutOfDate" => TcbStatus::OutOfDate,
            "OutOfDateConfigurationNeeded" => TcbStatus::OutOfDateConfigurationNeeded,
            "Revoked" => TcbStatus::Revoked,
            other => {
                return Err(collateral("tcbStatus", format!("unknown status {other:?}")));
            }
        })
    }

    pub fn as_str(self) -> &'static str {
        match self {
            TcbStatus::UpToDate => "UpToDate",
            TcbStatus::SWHardeningNeeded => "SWHardeningNeeded",
            TcbStatus::ConfigurationNeeded => "ConfigurationNeeded",
            TcbStatus::ConfigurationAndSWHardeningNeeded => "ConfigurationAndSWHardeningNeeded",
            TcbStatus::OutOfDate => "OutOfDate",
            TcbStatus::OutOfDateConfigurationNeeded => "OutOfDateConfigurationNeeded",
            TcbStatus::Revoked => "Revoked",
        }
    }

    /// Combine a platform status with an `OutOfDate`/`Revoked` QE or TDX
    /// module status (Intel QVL convergence).
    pub fn converge(self, other: TcbStatus) -> TcbStatus {
        Self::from_code(crate::port_binding::intel_tcb_converge(
            self.to_code(),
            other.to_code(),
        ))
    }

    fn to_code(self) -> u64 {
        match self {
            TcbStatus::UpToDate => 0,
            TcbStatus::SWHardeningNeeded => 1,
            TcbStatus::ConfigurationNeeded => 2,
            TcbStatus::ConfigurationAndSWHardeningNeeded => 3,
            TcbStatus::OutOfDate => 4,
            TcbStatus::OutOfDateConfigurationNeeded => 5,
            TcbStatus::Revoked => 6,
        }
    }

    fn from_code(code: u64) -> Self {
        match code {
            0 => TcbStatus::UpToDate,
            1 => TcbStatus::SWHardeningNeeded,
            2 => TcbStatus::ConfigurationNeeded,
            3 => TcbStatus::ConfigurationAndSWHardeningNeeded,
            4 => TcbStatus::OutOfDate,
            5 => TcbStatus::OutOfDateConfigurationNeeded,
            _ => TcbStatus::Revoked,
        }
    }
}

/// Which TCB statuses a relying party accepts. `Revoked` is never accepted,
/// whatever the list says.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TcbAcceptance {
    pub accept: Vec<TcbStatus>,
}

impl Default for TcbAcceptance {
    /// Only `UpToDate`.
    fn default() -> Self {
        TcbAcceptance {
            accept: vec![TcbStatus::UpToDate],
        }
    }
}

impl TcbAcceptance {
    pub fn check(&self, status: TcbStatus) -> Result<(), crate::error::AegisVerifyError> {
        let accepted: Vec<u64> = self.accept.iter().map(|s| s.to_code()).collect();
        if crate::port_binding::intel_tcb_acceptance_allows(status.to_code(), &accepted) {
            Ok(())
        } else {
            Err(crate::error::AegisVerifyError::TcbStatusNotAccepted(status))
        }
    }
}

/// A signed JSON collateral body (TCB info or enclave identity): the exact
/// bytes Intel signed, and the ECDSA P-256 `r || s` signature.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignedCollateral {
    pub body: Vec<u8>,
    pub signature: [u8; 64],
}

const PCS_FIELD_TCB_INFO: u64 = 0;
const PCS_FIELD_ENCLAVE_IDENTITY: u64 = 1;

const PCS_OUT_BODY_START: usize = 0;
const PCS_OUT_BODY_END: usize = 1;
const PCS_OUT_LEN: usize = 2;

const PCS_ERR_OK: u64 = 0;
const PCS_ERR_MISSING_FIELD: u64 = 2;
const PCS_ERR_BOTH_FIELDS: u64 = 3;
const PCS_ERR_BAD_SIG: u64 = 4;

impl SignedCollateral {
    /// From the signed body and the hex signature (as in Intel's
    /// `sgx_ql_qve_collateral_t` and PCCS caches).
    pub fn new(body: impl Into<Vec<u8>>, signature_hex: &str) -> Result<Self, AttestError> {
        let signature = hex_array::<64>(signature_hex, "collateral signature")?;
        Ok(SignedCollateral {
            body: body.into(),
            signature,
        })
    }

    /// From a PCS/PCCS response body `{"<field>": {...}, "signature": "<hex>"}`
    /// (`field` is `tcbInfo` or `enclaveIdentity`). The signed bytes are the
    /// field's JSON value exactly as it appears in the response.
    pub fn from_pcs_response(response: &[u8], field: &'static str) -> Result<Self, AttestError> {
        let field_kind = match field {
            PCS_TCB_INFO => PCS_FIELD_TCB_INFO,
            PCS_ENCLAVE_IDENTITY => PCS_FIELD_ENCLAVE_IDENTITY,
            _ => return Err(collateral("PCS response", format!("missing {field}"))),
        };
        let mut out = [0u64; PCS_OUT_LEN];
        let mut signature = [0u8; 64];
        match crate::port::vesper::parse_pcs_envelope(
            response,
            field_kind,
            &mut out,
            &mut signature,
        ) {
            PCS_ERR_OK => Ok(SignedCollateral {
                body: response[out[PCS_OUT_BODY_START] as usize..out[PCS_OUT_BODY_END] as usize]
                    .to_vec(),
                signature,
            }),
            PCS_ERR_MISSING_FIELD => Err(collateral("PCS response", format!("missing {field}"))),
            PCS_ERR_BOTH_FIELDS => Err(collateral(
                "PCS response",
                "both tcbInfo and enclaveIdentity".into(),
            )),
            PCS_ERR_BAD_SIG => Err(collateral(
                "collateral signature",
                "invalid hex signature".into(),
            )),
            _ => Err(collateral("PCS response", "malformed JSON envelope".into())),
        }
    }
}

/// Everything needed to evaluate a TDX quote offline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdxCollateral {
    pub tcb_info: SignedCollateral,
    /// PEM chain of the TCB-signing certificate (leaf first).
    pub tcb_info_issuer_chain_pem: Vec<u8>,
    pub qe_identity: SignedCollateral,
    pub qe_identity_issuer_chain_pem: Vec<u8>,
    /// DER CRL issued by the PCK's CA (Platform or Processor CA).
    pub pck_crl_der: Vec<u8>,
    /// DER CRL issued by the Intel SGX Root CA.
    pub root_ca_crl_der: Vec<u8>,
}

/// Values from the PCK certificate's SGX extension.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PckExtensions {
    pub ppid: [u8; 16],
    /// SGX TCB component SVNs 1..=16.
    pub sgx_components: [u8; 16],
    pub pce_svn: u16,
    pub cpu_svn: [u8; 16],
    pub pce_id: [u8; 2],
    pub fmspc: [u8; 6],
    /// 0 = Standard, 1 = Scalable, 2 = Scalable with integrity.
    pub sgx_type: u32,
    /// Which Intel CA issued the PCK (from the issuer common name).
    pub issuer: PckIssuer,
    /// Platform-instance data: present exactly in certificates issued by
    /// the PCK Platform CA (multi-package platforms registered with
    /// Intel's registration service).
    pub platform_instance: Option<PckPlatformInstance>,
}

/// The Intel CA that issued a PCK certificate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PckIssuer {
    /// `Intel SGX PCK Processor CA`: single-package platforms.
    Processor,
    /// `Intel SGX PCK Platform CA`: multi-package (platform-instance)
    /// certificates.
    Platform,
}

/// `PlatformInstanceID` (SGX extension entry 6) and `Configuration`
/// (entry 7) of a Platform CA PCK certificate.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PckPlatformInstance {
    pub platform_instance_id: [u8; 16],
    /// `None` when the certificate has no `Configuration` entry.
    pub configuration: Option<PckPlatformConfiguration>,
}

/// `Configuration` sub-entries (each optional in Intel's specification).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct PckPlatformConfiguration {
    /// Platform can be extended with additional packages (via package add).
    pub dynamic_platform: Option<bool>,
    /// Platform root keys are cached by the registration service.
    pub cached_keys: Option<bool>,
    /// SMT (hyper-threading) is enabled on the platform.
    pub smt_enabled: Option<bool>,
}

/// One platform TCB level of a TDX TCB info.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdxTcbLevel {
    pub sgx_components: [u8; 16],
    pub pce_svn: u16,
    pub tdx_components: [u8; 16],
    pub tcb_date: u64,
    pub status: TcbStatus,
    pub advisory_ids: Vec<String>,
}

/// A level keyed by ISVSVN (QE identity and TDX module identities).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IsvTcbLevel {
    pub isv_svn: u16,
    pub tcb_date: u64,
    pub status: TcbStatus,
    pub advisory_ids: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdxModuleIdentity {
    /// `TDX_<major, two hex digits>`, or empty for the legacy `tdxModule`.
    pub id: String,
    pub mr_signer: [u8; 48],
    pub attributes: [u8; 8],
    pub attributes_mask: [u8; 8],
    pub levels: Vec<IsvTcbLevel>,
}

/// A parsed TDX TCB info (version 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdxTcbInfo {
    pub fmspc: [u8; 6],
    pub pce_id: [u8; 2],
    /// Unix seconds.
    pub issue_date: u64,
    pub next_update: u64,
    pub tcb_evaluation_data_number: u32,
    pub tdx_module: Option<TdxModuleIdentity>,
    pub tdx_module_identities: Vec<TdxModuleIdentity>,
    pub levels: Vec<TdxTcbLevel>,
}

/// A parsed TD QE identity (version 2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QeIdentity {
    pub issue_date: u64,
    pub next_update: u64,
    pub tcb_evaluation_data_number: u32,
    /// MISCSELECT value and mask (hex in the JSON, read as a big-endian
    /// `u32` value).
    pub misc_select: u32,
    pub misc_select_mask: u32,
    /// ATTRIBUTES bytes and mask, in report byte order.
    pub attributes: [u8; 16],
    pub attributes_mask: [u8; 16],
    pub mr_signer: [u8; 32],
    pub isv_prod_id: u16,
    pub levels: Vec<IsvTcbLevel>,
}

/// The outcome of TCB evaluation.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TdxTcbEvaluation {
    /// Converged status.
    pub status: TcbStatus,
    pub platform_status: TcbStatus,
    pub qe_status: TcbStatus,
    pub module_status: Option<TcbStatus>,
    /// Advisories of the matched platform, QE and module levels (deduplicated,
    /// in that order).
    pub advisory_ids: Vec<String>,
    /// `tcbDate` of the matched platform level (Unix seconds).
    pub tcb_date: u64,
    pub tcb_evaluation_data_number: u32,
    pub fmspc: [u8; 6],
}

/// A TDX quote whose signatures, PCK chain, revocation and collateral all
/// verified.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct VerifiedTdxQuote {
    pub quote: TdxQuote,
    pub pck: PckExtensions,
    pub tcb_info: TdxTcbInfo,
    pub qe_identity: QeIdentity,
    /// Evaluation of `TEE_TCB_SVN` (launch TCB).
    pub evaluation: TdxTcbEvaluation,
    /// TD 1.5 bodies: evaluation of `TEE_TCB_SVN_2` (current TCB), which
    /// must also find a level. `None` for TD 1.0 bodies.
    pub current_evaluation: Option<TdxTcbEvaluation>,
}

// ---------------------------------------------------------------- JSON --

const TDX_OUT_ID_START: usize = 0;
const TDX_OUT_ID_END: usize = 1;
const TDX_OUT_VERSION: usize = 2;
const TDX_OUT_ISSUE_DATE_START: usize = 3;
const TDX_OUT_ISSUE_DATE_END: usize = 4;
const TDX_OUT_NEXT_UPDATE_START: usize = 5;
const TDX_OUT_NEXT_UPDATE_END: usize = 6;
const TDX_OUT_TCB_TYPE: usize = 7;
const TDX_OUT_TCB_EVAL_NUM: usize = 8;
const TDX_OUT_LEVEL_COUNT: usize = 9;
const TDX_OUT_HAS_MOD: usize = 10;
const TDX_OUT_MOD_ID_COUNT: usize = 11;
const TDX_OUT_LEN: usize = 12;

const TDX_BYTES_FMSPC_OFF: usize = 0;
const TDX_BYTES_FMSPC_LEN: usize = 6;
const TDX_BYTES_PCEID_OFF: usize = 6;
const TDX_BYTES_PCEID_LEN: usize = 2;
const TDX_BYTES_MOD_MRSIGNER_OFF: usize = 8;
const TDX_BYTES_MOD_ATTR_OFF: usize = 56;
const TDX_BYTES_MOD_ATTR_MASK_OFF: usize = 64;
const TDX_BYTES_TOTAL: usize = 72;

const TDX_MOD_MRSIGNER_LEN: usize = 48;
const TDX_MOD_ATTR_LEN: usize = 8;
const TDX_MOD_BYTES_STRIDE: usize = 64;
const TDX_MOD_BYTES_ATTR_OFF: usize = 48;
const TDX_MOD_BYTES_MASK_OFF: usize = 56;

const TDX_MOD_STRIDE: usize = 4;
const TDX_MOD_ID_START: usize = 0;
const TDX_MOD_ID_END: usize = 1;
const TDX_MOD_LVL_START: usize = 2;
const TDX_MOD_LVL_COUNT: usize = 3;

const TDX_COMPS_STRIDE: usize = 32;
const TDX_COMPS_TDX_OFF: usize = 16;

const TDX_STACK_MAX_LEVELS: usize = 32;
const TDX_STACK_MAX_MODS: usize = 8;
const TDX_STACK_MAX_MOD_LVLS: usize = 32;
const TDX_STACK_MAX_ADVS: usize = 128;

const QE_OUT_ID_START: usize = 0;
const QE_OUT_ID_END: usize = 1;
const QE_OUT_VERSION: usize = 2;
const QE_OUT_ISSUE_DATE_START: usize = 3;
const QE_OUT_ISSUE_DATE_END: usize = 4;
const QE_OUT_NEXT_UPDATE_START: usize = 5;
const QE_OUT_NEXT_UPDATE_END: usize = 6;
const QE_OUT_TCB_EVAL_NUM: usize = 7;
const QE_OUT_ISV_PROD_ID: usize = 8;
const QE_OUT_LEVEL_COUNT: usize = 9;
const QE_OUT_LEN: usize = 10;

const QE_BYTES_MISC_OFF: usize = 0;
const QE_BYTES_MISC_MASK_OFF: usize = 4;
const QE_BYTES_ATTR_OFF: usize = 8;
const QE_BYTES_ATTR_MASK_OFF: usize = 24;
const QE_BYTES_MRSIGNER_OFF: usize = 40;
const QE_BYTES_TOTAL: usize = 72;

const QE_LVL_STRIDE: usize = 7;
const QE_LVL_ISVSVN: usize = 0;
const QE_LVL_DATE_START: usize = 1;
const QE_LVL_DATE_END: usize = 2;
const QE_LVL_STATUS_START: usize = 3;
const QE_LVL_STATUS_END: usize = 4;
const QE_LVL_ADV_START: usize = 5;
const QE_LVL_ADV_COUNT: usize = 6;

const QE_ERR_OK: u64 = 0;
const QE_ERR_HEX: u64 = 2;
const QE_ERR_CAPACITY: u64 = 3;

const QE_STACK_MAX_LEVELS: usize = 32;
const QE_STACK_MAX_ADVS: usize = 64;

/// Sizes of the QE identity's MISCSELECT (and mask), ATTRIBUTES (and mask)
/// and MRSIGNER in the parser's byte output.
const QE_MISC_LEN: usize = 4;
const QE_ATTR_LEN: usize = 16;
const QE_MRSIGNER_LEN: usize = 32;

/// Words per advisory ID in the parsers' advisory output: its start and
/// end offset.
pub(crate) const ADV_SPAN_WORDS: usize = 2;

/// The `id` of each collateral document this crate reads: TDX TCB info,
/// the TD QE identity, SGX TCB info and the SGX QE identity.
const TDX_TCB_INFO_ID: &str = "TDX";
const TD_QE_IDENTITY_ID: &str = "TD_QE";
pub(crate) const SGX_TCB_INFO_ID: &str = "SGX";
pub(crate) const SGX_QE_IDENTITY_ID: &str = "QE";

/// TDX components 0 and 1 are covered by the module identity's own levels
/// when `tdxModuleIdentities` is used.
const TDX_MODULE_COMPONENTS: usize = 2;

/// The fields of a PCS/PCCS response that carry a signed body.
const PCS_TCB_INFO: &str = "tcbInfo";
const PCS_ENCLAVE_IDENTITY: &str = "enclaveIdentity";

/// Two hexadecimal digits per byte, four bits each.
pub(crate) const HEX_DIGITS_PER_BYTE: usize = 2;
pub(crate) const NIBBLE_BITS: u32 = 4;

pub(crate) fn collateral(what: &'static str, reason: String) -> AttestError {
    AttestError::Collateral { what, reason }
}

pub(crate) fn hex_array<const N: usize>(
    s: &str,
    what: &'static str,
) -> Result<[u8; N], AttestError> {
    const HEX_OK: u64 = 0;
    const HEX_ERR_LEN: u64 = 1;
    let b = s.as_bytes();
    let mut out = [0u8; N];
    match crate::port_binding::intel_hex_decode(b, &mut out) {
        HEX_OK => Ok(out),
        HEX_ERR_LEN => Err(collateral(
            what,
            format!(
                "expected {} hex digits, got {}",
                HEX_DIGITS_PER_BYTE * N,
                b.len()
            ),
        )),
        _ => Err(collateral(what, "non-hex digit".into())),
    }
}

pub(crate) fn date(s: &str, what: &'static str) -> Result<u64, AttestError> {
    iso8601_utc_to_unix(s).ok_or_else(|| collateral(what, format!("bad UTC timestamp {s:?}")))
}

impl TdxTcbInfo {
    /// Parse a TCB info JSON body (the signed bytes). Only TDX version 3 is
    /// accepted.
    pub fn parse(json: &[u8]) -> Result<Self, AttestError> {
        let mut out = [0u64; TDX_OUT_LEN];
        let mut bytes = [0u8; TDX_BYTES_TOTAL];
        let mut stack_levels = [0u64; TDX_STACK_MAX_LEVELS * QE_LVL_STRIDE];
        let mut stack_comps = [0u8; TDX_STACK_MAX_LEVELS * TDX_COMPS_STRIDE];
        let mut stack_mods = [0u64; TDX_STACK_MAX_MODS * TDX_MOD_STRIDE];
        let mut stack_mod_bytes = [0u8; TDX_STACK_MAX_MODS * TDX_MOD_BYTES_STRIDE];
        let mut stack_mod_lvls = [0u64; TDX_STACK_MAX_MOD_LVLS * QE_LVL_STRIDE];
        let mut stack_advs = [0u64; TDX_STACK_MAX_ADVS * ADV_SPAN_WORDS];

        let mut heap_levels = Vec::new();
        let mut heap_comps = Vec::new();
        let mut heap_mods = Vec::new();
        let mut heap_mod_bytes = Vec::new();
        let mut heap_mod_lvls = Vec::new();
        let mut heap_advs = Vec::new();

        let rc = crate::port::vesper::parse_tdx_tcb_info(
            json,
            &mut out,
            &mut bytes,
            &mut stack_levels,
            &mut stack_comps,
            &mut stack_mods,
            &mut stack_mod_bytes,
            &mut stack_mod_lvls,
            &mut stack_advs,
        );
        let (levels_buf, comps_buf, mods_buf, mod_bytes_buf, mod_lvls_buf, advs_buf) =
            if rc == QE_ERR_CAPACITY {
                let mut lvl_cap = TDX_STACK_MAX_LEVELS * 2;
                let mut mod_cap = TDX_STACK_MAX_MODS * 2;
                let mut mlvl_cap = TDX_STACK_MAX_MOD_LVLS * 2;
                let mut adv_cap = TDX_STACK_MAX_ADVS * 2;
                loop {
                    heap_levels.resize(lvl_cap * QE_LVL_STRIDE, 0);
                    heap_comps.resize(lvl_cap * TDX_COMPS_STRIDE, 0);
                    heap_mods.resize(mod_cap * TDX_MOD_STRIDE, 0);
                    heap_mod_bytes.resize(mod_cap * TDX_MOD_BYTES_STRIDE, 0);
                    heap_mod_lvls.resize(mlvl_cap * QE_LVL_STRIDE, 0);
                    heap_advs.resize(adv_cap * ADV_SPAN_WORDS, 0);
                    let retry_rc = crate::port::vesper::parse_tdx_tcb_info(
                        json,
                        &mut out,
                        &mut bytes,
                        &mut heap_levels,
                        &mut heap_comps,
                        &mut heap_mods,
                        &mut heap_mod_bytes,
                        &mut heap_mod_lvls,
                        &mut heap_advs,
                    );
                    if retry_rc == QE_ERR_OK {
                        break (
                            heap_levels.as_slice(),
                            heap_comps.as_slice(),
                            heap_mods.as_slice(),
                            heap_mod_bytes.as_slice(),
                            heap_mod_lvls.as_slice(),
                            heap_advs.as_slice(),
                        );
                    }
                    if retry_rc != QE_ERR_CAPACITY {
                        return Err(collateral(
                            "tcbInfo",
                            if retry_rc == QE_ERR_HEX {
                                "invalid hex field".into()
                            } else {
                                "malformed JSON".into()
                            },
                        ));
                    }
                    lvl_cap *= 2;
                    mod_cap *= 2;
                    mlvl_cap *= 2;
                    adv_cap *= 2;
                }
            } else if rc == QE_ERR_OK {
                (
                    stack_levels.as_slice(),
                    stack_comps.as_slice(),
                    stack_mods.as_slice(),
                    stack_mod_bytes.as_slice(),
                    stack_mod_lvls.as_slice(),
                    stack_advs.as_slice(),
                )
            } else {
                return Err(collateral(
                    "tcbInfo",
                    if rc == QE_ERR_HEX {
                        "invalid hex field".into()
                    } else {
                        "malformed JSON".into()
                    },
                ));
            };

        let span_str = |s: u64, e: u64, what: &'static str| -> Result<&str, AttestError> {
            std::str::from_utf8(&json[s as usize..e as usize])
                .map_err(|err| collateral(what, err.to_string()))
        };

        let id = span_str(out[TDX_OUT_ID_START], out[TDX_OUT_ID_END], "tcbInfo.id")?;
        if id != TDX_TCB_INFO_ID {
            return Err(collateral("tcbInfo.id", format!("{id:?}, expected TDX")));
        }
        let version = out[TDX_OUT_VERSION] as u32;
        if version != TCB_INFO_VERSION {
            return Err(collateral(
                "tcbInfo.version",
                format!("{version}, expected {TCB_INFO_VERSION}"),
            ));
        }
        let tcb_type = out[TDX_OUT_TCB_TYPE] as u32;
        if tcb_type != TCB_TYPE {
            return Err(collateral("tcbInfo.tcbType", format!("{tcb_type}")));
        }
        let lvl_count = out[TDX_OUT_LEVEL_COUNT] as usize;
        if lvl_count == 0 {
            return Err(collateral("tcbInfo.tcbLevels", "empty".into()));
        }

        let tdx_module = if out[TDX_OUT_HAS_MOD] != 0 {
            let mut mr_signer = [0u8; TDX_MOD_MRSIGNER_LEN];
            mr_signer.copy_from_slice(
                &bytes
                    [TDX_BYTES_MOD_MRSIGNER_OFF..TDX_BYTES_MOD_MRSIGNER_OFF + TDX_MOD_MRSIGNER_LEN],
            );
            let mut attributes = [0u8; TDX_MOD_ATTR_LEN];
            attributes.copy_from_slice(
                &bytes[TDX_BYTES_MOD_ATTR_OFF..TDX_BYTES_MOD_ATTR_OFF + TDX_MOD_ATTR_LEN],
            );
            let mut attributes_mask = [0u8; TDX_MOD_ATTR_LEN];
            attributes_mask.copy_from_slice(
                &bytes[TDX_BYTES_MOD_ATTR_MASK_OFF..TDX_BYTES_MOD_ATTR_MASK_OFF + TDX_MOD_ATTR_LEN],
            );
            Some(TdxModuleIdentity {
                id: String::new(),
                mr_signer,
                attributes,
                attributes_mask,
                levels: Vec::new(),
            })
        } else {
            None
        };

        let mod_count = out[TDX_OUT_MOD_ID_COUNT] as usize;
        let mut ids = Vec::with_capacity(mod_count);
        for m in 0..mod_count {
            let mbase = m * TDX_MOD_STRIDE;
            let mid = span_str(
                mods_buf[mbase + TDX_MOD_ID_START],
                mods_buf[mbase + TDX_MOD_ID_END],
                "tcbInfo.tdxModuleIdentities",
            )?;
            if ids.iter().any(|x: &TdxModuleIdentity| x.id == mid) {
                return Err(collateral(
                    "tcbInfo.tdxModuleIdentities",
                    format!("duplicate id {mid:?}"),
                ));
            }
            let mlvl_start = mods_buf[mbase + TDX_MOD_LVL_START] as usize;
            let mlvl_count = mods_buf[mbase + TDX_MOD_LVL_COUNT] as usize;
            if mlvl_count == 0 {
                return Err(collateral(
                    "tdxModuleIdentities.tcbLevels",
                    "no TCB levels".into(),
                ));
            }
            let mut mlevels = Vec::with_capacity(mlvl_count);
            for k in 0..mlvl_count {
                let lbase = (mlvl_start + k) * QE_LVL_STRIDE;
                let status = TcbStatus::parse(span_str(
                    mod_lvls_buf[lbase + QE_LVL_STATUS_START],
                    mod_lvls_buf[lbase + QE_LVL_STATUS_END],
                    "tdxModuleIdentities.tcbLevels",
                )?)?;
                if !matches!(
                    status,
                    TcbStatus::UpToDate | TcbStatus::OutOfDate | TcbStatus::Revoked
                ) {
                    return Err(collateral(
                        "tdxModuleIdentities.tcbLevels",
                        format!("status {} is not valid for an ISV level", status.as_str()),
                    ));
                }
                let tcb_date = date(
                    span_str(
                        mod_lvls_buf[lbase + QE_LVL_DATE_START],
                        mod_lvls_buf[lbase + QE_LVL_DATE_END],
                        "tdxModuleIdentities.tcbLevels",
                    )?,
                    "tdxModuleIdentities.tcbLevels",
                )?;
                let adv_start = mod_lvls_buf[lbase + QE_LVL_ADV_START] as usize;
                let adv_count = mod_lvls_buf[lbase + QE_LVL_ADV_COUNT] as usize;
                let mut advisory_ids = Vec::with_capacity(adv_count);
                for a in 0..adv_count {
                    let aoff = (adv_start + a) * ADV_SPAN_WORDS;
                    advisory_ids.push(
                        span_str(
                            advs_buf[aoff],
                            advs_buf[aoff + 1],
                            "tdxModuleIdentities.tcbLevels",
                        )?
                        .to_owned(),
                    );
                }
                mlevels.push(IsvTcbLevel {
                    isv_svn: mod_lvls_buf[lbase + QE_LVL_ISVSVN] as u16,
                    tcb_date,
                    status,
                    advisory_ids,
                });
            }
            let mbbase = m * TDX_MOD_BYTES_STRIDE;
            let mut mr_signer = [0u8; TDX_MOD_MRSIGNER_LEN];
            mr_signer.copy_from_slice(&mod_bytes_buf[mbbase..mbbase + TDX_MOD_MRSIGNER_LEN]);
            let mut attributes = [0u8; TDX_MOD_ATTR_LEN];
            attributes.copy_from_slice(
                &mod_bytes_buf[mbbase + TDX_MOD_BYTES_ATTR_OFF
                    ..mbbase + TDX_MOD_BYTES_ATTR_OFF + TDX_MOD_ATTR_LEN],
            );
            let mut attributes_mask = [0u8; TDX_MOD_ATTR_LEN];
            attributes_mask.copy_from_slice(
                &mod_bytes_buf[mbbase + TDX_MOD_BYTES_MASK_OFF
                    ..mbbase + TDX_MOD_BYTES_MASK_OFF + TDX_MOD_ATTR_LEN],
            );
            ids.push(TdxModuleIdentity {
                id: mid.to_owned(),
                mr_signer,
                attributes,
                attributes_mask,
                levels: mlevels,
            });
        }

        let mut levels = Vec::with_capacity(lvl_count);
        for k in 0..lvl_count {
            let base = k * QE_LVL_STRIDE;
            let cbase = k * TDX_COMPS_STRIDE;
            let mut sgx_components = [0u8; TCB_COMPONENTS];
            sgx_components.copy_from_slice(&comps_buf[cbase..cbase + TCB_COMPONENTS]);
            let mut tdx_components = [0u8; TCB_COMPONENTS];
            tdx_components.copy_from_slice(
                &comps_buf[cbase + TDX_COMPS_TDX_OFF..cbase + TDX_COMPS_TDX_OFF + TCB_COMPONENTS],
            );
            let tcb_date = date(
                span_str(
                    levels_buf[base + QE_LVL_DATE_START],
                    levels_buf[base + QE_LVL_DATE_END],
                    "tcbLevels.tcbDate",
                )?,
                "tcbLevels.tcbDate",
            )?;
            let status = TcbStatus::parse(span_str(
                levels_buf[base + QE_LVL_STATUS_START],
                levels_buf[base + QE_LVL_STATUS_END],
                "tcbStatus",
            )?)?;
            let adv_start = levels_buf[base + QE_LVL_ADV_START] as usize;
            let adv_count = levels_buf[base + QE_LVL_ADV_COUNT] as usize;
            let mut advisory_ids = Vec::with_capacity(adv_count);
            for a in 0..adv_count {
                let aoff = (adv_start + a) * ADV_SPAN_WORDS;
                advisory_ids
                    .push(span_str(advs_buf[aoff], advs_buf[aoff + 1], "tcbLevels")?.to_owned());
            }
            levels.push(TdxTcbLevel {
                sgx_components,
                pce_svn: levels_buf[base + QE_LVL_ISVSVN] as u16,
                tdx_components,
                tcb_date,
                status,
                advisory_ids,
            });
        }

        let mut fmspc = [0u8; TDX_BYTES_FMSPC_LEN];
        fmspc.copy_from_slice(
            &bytes[TDX_BYTES_FMSPC_OFF..TDX_BYTES_FMSPC_OFF + TDX_BYTES_FMSPC_LEN],
        );
        let mut pce_id = [0u8; TDX_BYTES_PCEID_LEN];
        pce_id.copy_from_slice(
            &bytes[TDX_BYTES_PCEID_OFF..TDX_BYTES_PCEID_OFF + TDX_BYTES_PCEID_LEN],
        );

        Ok(TdxTcbInfo {
            fmspc,
            pce_id,
            issue_date: date(
                span_str(
                    out[TDX_OUT_ISSUE_DATE_START],
                    out[TDX_OUT_ISSUE_DATE_END],
                    "tcbInfo.issueDate",
                )?,
                "tcbInfo.issueDate",
            )?,
            next_update: date(
                span_str(
                    out[TDX_OUT_NEXT_UPDATE_START],
                    out[TDX_OUT_NEXT_UPDATE_END],
                    "tcbInfo.nextUpdate",
                )?,
                "tcbInfo.nextUpdate",
            )?,
            tcb_evaluation_data_number: out[TDX_OUT_TCB_EVAL_NUM] as u32,
            tdx_module,
            tdx_module_identities: ids,
            levels,
        })
    }
}

impl QeIdentity {
    /// Parse a QE identity JSON body. Only `TD_QE` version 2 is accepted.
    pub fn parse(json: &[u8]) -> Result<Self, AttestError> {
        Self::parse_with_id(json, TD_QE_IDENTITY_ID)
    }

    /// Parse an enclave identity JSON body (version 2) whose `id` must be
    /// `expected_id` (`TD_QE` for TDX, `QE` for the SGX quoting enclave).
    pub fn parse_with_id(json: &[u8], expected_id: &str) -> Result<Self, AttestError> {
        let mut out = [0u64; QE_OUT_LEN];
        let mut bytes = [0u8; QE_BYTES_TOTAL];
        let mut stack_levels = [0u64; QE_STACK_MAX_LEVELS * QE_LVL_STRIDE];
        let mut stack_advs = [0u64; QE_STACK_MAX_ADVS * ADV_SPAN_WORDS];
        let mut heap_levels = Vec::new();
        let mut heap_advs = Vec::new();

        let rc = crate::port::vesper::parse_qe_identity(
            json,
            &mut out,
            &mut bytes,
            &mut stack_levels,
            &mut stack_advs,
        );
        let (levels_buf, advs_buf): (&[u64], &[u64]) = if rc == QE_ERR_CAPACITY {
            let mut lvl_cap = QE_STACK_MAX_LEVELS * 2;
            let mut adv_cap = QE_STACK_MAX_ADVS * 2;
            loop {
                heap_levels.resize(lvl_cap * QE_LVL_STRIDE, 0);
                heap_advs.resize(adv_cap * ADV_SPAN_WORDS, 0);
                let retry_rc = crate::port::vesper::parse_qe_identity(
                    json,
                    &mut out,
                    &mut bytes,
                    &mut heap_levels,
                    &mut heap_advs,
                );
                if retry_rc == QE_ERR_OK {
                    break (&heap_levels, &heap_advs);
                }
                if retry_rc != QE_ERR_CAPACITY {
                    return Err(collateral(
                        "enclaveIdentity",
                        if retry_rc == QE_ERR_HEX {
                            "invalid hex field".into()
                        } else {
                            "malformed JSON".into()
                        },
                    ));
                }
                lvl_cap *= 2;
                adv_cap *= 2;
            }
        } else if rc == QE_ERR_OK {
            (&stack_levels, &stack_advs)
        } else {
            return Err(collateral(
                "enclaveIdentity",
                if rc == QE_ERR_HEX {
                    "invalid hex field".into()
                } else {
                    "malformed JSON".into()
                },
            ));
        };

        let span_str = |s: u64, e: u64, what: &'static str| -> Result<&str, AttestError> {
            std::str::from_utf8(&json[s as usize..e as usize])
                .map_err(|err| collateral(what, err.to_string()))
        };

        let id = span_str(
            out[QE_OUT_ID_START],
            out[QE_OUT_ID_END],
            "enclaveIdentity.id",
        )?;
        if id != expected_id {
            return Err(collateral(
                "enclaveIdentity.id",
                format!("{id:?}, expected {expected_id}"),
            ));
        }
        let version = out[QE_OUT_VERSION] as u32;
        if version != QE_IDENTITY_VERSION {
            return Err(collateral(
                "enclaveIdentity.version",
                format!("{version}, expected {QE_IDENTITY_VERSION}"),
            ));
        }

        let issue_date = date(
            span_str(
                out[QE_OUT_ISSUE_DATE_START],
                out[QE_OUT_ISSUE_DATE_END],
                "enclaveIdentity.issueDate",
            )?,
            "enclaveIdentity.issueDate",
        )?;
        let next_update = date(
            span_str(
                out[QE_OUT_NEXT_UPDATE_START],
                out[QE_OUT_NEXT_UPDATE_END],
                "enclaveIdentity.nextUpdate",
            )?,
            "enclaveIdentity.nextUpdate",
        )?;

        let lvl_count = out[QE_OUT_LEVEL_COUNT] as usize;
        let mut levels = Vec::with_capacity(lvl_count);
        for k in 0..lvl_count {
            let base = k * QE_LVL_STRIDE;
            let tcb_date = date(
                span_str(
                    levels_buf[base + QE_LVL_DATE_START],
                    levels_buf[base + QE_LVL_DATE_END],
                    "enclaveIdentity.tcbLevels",
                )?,
                "enclaveIdentity.tcbLevels",
            )?;
            let status = TcbStatus::parse(span_str(
                levels_buf[base + QE_LVL_STATUS_START],
                levels_buf[base + QE_LVL_STATUS_END],
                "enclaveIdentity.tcbLevels",
            )?)?;
            let adv_start = levels_buf[base + QE_LVL_ADV_START] as usize;
            let adv_count = levels_buf[base + QE_LVL_ADV_COUNT] as usize;
            let mut advisory_ids = Vec::with_capacity(adv_count);
            for a in 0..adv_count {
                let aoff = (adv_start + a) * ADV_SPAN_WORDS;
                advisory_ids.push(
                    span_str(
                        advs_buf[aoff],
                        advs_buf[aoff + 1],
                        "enclaveIdentity.tcbLevels",
                    )?
                    .to_owned(),
                );
            }
            levels.push(IsvTcbLevel {
                isv_svn: levels_buf[base + QE_LVL_ISVSVN] as u16,
                tcb_date,
                status,
                advisory_ids,
            });
        }

        let mut misc = [0u8; QE_MISC_LEN];
        misc.copy_from_slice(&bytes[QE_BYTES_MISC_OFF..QE_BYTES_MISC_OFF + QE_MISC_LEN]);
        let mut misc_mask = [0u8; QE_MISC_LEN];
        misc_mask
            .copy_from_slice(&bytes[QE_BYTES_MISC_MASK_OFF..QE_BYTES_MISC_MASK_OFF + QE_MISC_LEN]);
        let mut attributes = [0u8; QE_ATTR_LEN];
        attributes.copy_from_slice(&bytes[QE_BYTES_ATTR_OFF..QE_BYTES_ATTR_OFF + QE_ATTR_LEN]);
        let mut attributes_mask = [0u8; QE_ATTR_LEN];
        attributes_mask
            .copy_from_slice(&bytes[QE_BYTES_ATTR_MASK_OFF..QE_BYTES_ATTR_MASK_OFF + QE_ATTR_LEN]);
        let mut mr_signer = [0u8; QE_MRSIGNER_LEN];
        mr_signer.copy_from_slice(
            &bytes[QE_BYTES_MRSIGNER_OFF..QE_BYTES_MRSIGNER_OFF + QE_MRSIGNER_LEN],
        );

        Ok(QeIdentity {
            issue_date,
            next_update,
            tcb_evaluation_data_number: out[QE_OUT_TCB_EVAL_NUM] as u32,
            misc_select: u32::from_be_bytes(misc),
            misc_select_mask: u32::from_be_bytes(misc_mask),
            attributes,
            attributes_mask,
            mr_signer,
            isv_prod_id: out[QE_OUT_ISV_PROD_ID] as u16,
            levels,
        })
    }
}

// ------------------------------------------------------ PCK extension --

fn ext_err(reason: &str) -> AttestError {
    collateral("PCK SGX extension", reason.into())
}

const PCK_OUT_FLAGS: usize = 0;
const PCK_OUT_PCE_SVN: usize = 1;
const PCK_OUT_SGX_TYPE: usize = 2;
const PCK_OUT_CN_START: usize = 3;
const PCK_OUT_CN_END: usize = 4;
const PCK_OUT_PPID_START: usize = 5;
const PCK_OUT_PPID_END: usize = 6;
const PCK_OUT_PCEID_START: usize = 7;
const PCK_OUT_PCEID_END: usize = 8;
const PCK_OUT_FMSPC_START: usize = 9;
const PCK_OUT_FMSPC_END: usize = 10;
const PCK_OUT_CPUSVN_START: usize = 11;
const PCK_OUT_CPUSVN_END: usize = 12;
const PCK_OUT_INST_START: usize = 13;
const PCK_OUT_INST_END: usize = 14;
const PCK_OUT_LEN: usize = 15;

const PCK_FLAG_PPID: u64 = 1;
const PCK_FLAG_TCB: u64 = 2;
const PCK_FLAG_PCE_ID: u64 = 4;
const PCK_FLAG_FMSPC: u64 = 8;
const PCK_FLAG_SGX_TYPE: u64 = 16;
const PCK_FLAG_INSTANCE_ID: u64 = 32;
const PCK_FLAG_CONFIG: u64 = 64;
const PCK_FLAG_DYN_SET: u64 = 128;
const PCK_FLAG_DYN_VAL: u64 = 256;
const PCK_FLAG_CACHED_SET: u64 = 512;
const PCK_FLAG_CACHED_VAL: u64 = 1024;
const PCK_FLAG_SMT_SET: u64 = 2048;
const PCK_FLAG_SMT_VAL: u64 = 4096;

const PCK_ERR_OK: u64 = 0;
const PCK_ERR_TRAILING: u64 = 2;
const PCK_ERR_MISSING_EXT: u64 = 3;
const PCK_ERR_DUP_EXT: u64 = 4;
const PCK_ERR_BAD_EXT: u64 = 5;
const PCK_ERR_NO_CN: u64 = 6;

fn copy_span<const N: usize>(der: &[u8], start: u64, end: u64) -> [u8; N] {
    let mut out = [0u8; N];
    out.copy_from_slice(&der[start as usize..end as usize]);
    out
}

/// Parse the SGX extension of a PCK certificate (DER).
pub fn parse_pck_extensions(cert_der: &[u8]) -> Result<PckExtensions, AttestError> {
    let mut out = [0u64; PCK_OUT_LEN];
    let mut sgx_components = [0u8; TCB_COMPONENTS];
    match crate::port::vesper::parse_pck_ext(cert_der, &mut out, &mut sgx_components) {
        PCK_ERR_OK => {}
        PCK_ERR_TRAILING => return Err(collateral("PCK certificate", "trailing bytes".into())),
        PCK_ERR_MISSING_EXT => return Err(ext_err("missing")),
        PCK_ERR_DUP_EXT => return Err(ext_err("duplicated")),
        PCK_ERR_BAD_EXT => return Err(ext_err("malformed DER")),
        PCK_ERR_NO_CN => {
            return Err(collateral(
                "PCK certificate",
                "issuer has no common name".into(),
            ));
        }
        _ => return Err(collateral("PCK certificate", "malformed DER".into())),
    }
    let issuer_cn = std::str::from_utf8(
        &cert_der[out[PCK_OUT_CN_START] as usize..out[PCK_OUT_CN_END] as usize],
    )
    .map_err(|_| collateral("PCK certificate", "issuer has no common name".into()))?;
    let issuer = match issuer_cn {
        "Intel SGX PCK Processor CA" => PckIssuer::Processor,
        "Intel SGX PCK Platform CA" => PckIssuer::Platform,
        other => {
            return Err(collateral(
                "PCK certificate",
                format!("unknown issuer {other:?}"),
            ));
        }
    };
    let flags = out[PCK_OUT_FLAGS];
    if (flags & PCK_FLAG_TCB) == 0 {
        return Err(ext_err("missing TCB"));
    }
    if (flags & PCK_FLAG_PPID) == 0 {
        return Err(ext_err("missing PPID"));
    }
    if (flags & PCK_FLAG_PCE_ID) == 0 {
        return Err(ext_err("missing PCE-ID"));
    }
    if (flags & PCK_FLAG_FMSPC) == 0 {
        return Err(ext_err("missing FMSPC"));
    }
    if (flags & PCK_FLAG_SGX_TYPE) == 0 {
        return Err(ext_err("missing SGX type"));
    }
    let instance_id = if (flags & PCK_FLAG_INSTANCE_ID) != 0 {
        Some(copy_span(
            cert_der,
            out[PCK_OUT_INST_START],
            out[PCK_OUT_INST_END],
        ))
    } else {
        None
    };
    let configuration = if (flags & PCK_FLAG_CONFIG) != 0 {
        Some(PckPlatformConfiguration {
            dynamic_platform: ((flags & PCK_FLAG_DYN_SET) != 0)
                .then_some((flags & PCK_FLAG_DYN_VAL) != 0),
            cached_keys: ((flags & PCK_FLAG_CACHED_SET) != 0)
                .then_some((flags & PCK_FLAG_CACHED_VAL) != 0),
            smt_enabled: ((flags & PCK_FLAG_SMT_SET) != 0)
                .then_some((flags & PCK_FLAG_SMT_VAL) != 0),
        })
    } else {
        None
    };
    let platform_instance = match (issuer, instance_id, configuration) {
        (PckIssuer::Platform, Some(platform_instance_id), configuration) => {
            Some(PckPlatformInstance {
                platform_instance_id,
                configuration,
            })
        }
        (PckIssuer::Platform, None, _) => {
            return Err(ext_err(
                "Platform CA certificate without PlatformInstanceID",
            ));
        }
        (PckIssuer::Processor, None, None) => None,
        (PckIssuer::Processor, _, _) => {
            return Err(ext_err(
                "Processor CA certificate with platform-instance entries",
            ));
        }
    };
    Ok(PckExtensions {
        issuer,
        platform_instance,
        ppid: copy_span(cert_der, out[PCK_OUT_PPID_START], out[PCK_OUT_PPID_END]),
        sgx_components,
        pce_svn: out[PCK_OUT_PCE_SVN] as u16,
        cpu_svn: copy_span(cert_der, out[PCK_OUT_CPUSVN_START], out[PCK_OUT_CPUSVN_END]),
        pce_id: copy_span(cert_der, out[PCK_OUT_PCEID_START], out[PCK_OUT_PCEID_END]),
        fmspc: copy_span(cert_der, out[PCK_OUT_FMSPC_START], out[PCK_OUT_FMSPC_END]),
        sgx_type: out[PCK_OUT_SGX_TYPE] as u32,
    })
}

// ---------------------------------------------------------- evaluation --

pub(crate) fn push_unique(out: &mut Vec<String>, ids: &[String]) {
    for id in ids {
        if !out.contains(id) {
            out.push(id.clone());
        }
    }
}

/// Check the QE report against the QE identity and return its level.
/// Verdicts of `@vesper/aegis::intel_policy::intel_collateral_match`.
const COLLATERAL_OK: u64 = 0;
const COLLATERAL_FMSPC_MISMATCH: u64 = 1;

/// The TCB info must be for the PCK certificate's own platform (FMSPC, then
/// PCE-ID), decided by Vesper.
pub(crate) fn check_collateral_match(
    pck: &PckExtensions,
    fmspc: &[u8; TDX_BYTES_FMSPC_LEN],
    pce_id: &[u8; TDX_BYTES_PCEID_LEN],
) -> Result<(), AttestError> {
    match crate::port_binding::intel_collateral_match(&pck.fmspc, fmspc, &pck.pce_id, pce_id) {
        COLLATERAL_OK => Ok(()),
        COLLATERAL_FMSPC_MISMATCH => Err(AttestError::CollateralMismatch {
            what: "FMSPC (PCK certificate vs TCB info)",
        }),
        _ => Err(AttestError::CollateralMismatch {
            what: "PCE-ID (PCK certificate vs TCB info)",
        }),
    }
}

pub fn evaluate_qe(qe: &QeReportBody, identity: &QeIdentity) -> Result<IsvTcbLevel, AttestError> {
    const QE_OK: u64 = 0;
    const QE_ERR_MRSIGNER: u64 = 1;
    const QE_ERR_ISVPRODID: u64 = 2;
    const QE_ERR_MISCSELECT: u64 = 3;
    const QE_ERR_ATTRIBUTES: u64 = 4;
    let svns: Vec<u64> = identity
        .levels
        .iter()
        .map(|l| u64::from(l.isv_svn))
        .collect();
    let res = crate::port_binding::intel_evaluate_qe(
        &qe.mr_signer,
        &identity.mr_signer,
        u64::from(qe.isv_prod_id),
        u64::from(identity.isv_prod_id),
        u64::from(qe.misc_select),
        u64::from(identity.misc_select),
        u64::from(identity.misc_select_mask),
        &qe.attributes,
        &identity.attributes,
        &identity.attributes_mask,
        &svns,
        u64::from(qe.isv_svn),
    );
    match res.status {
        QE_OK => Ok(identity.levels[res.level_idx as usize].clone()),
        QE_ERR_MRSIGNER => Err(AttestError::CollateralMismatch {
            what: "QE MRSIGNER",
        }),
        QE_ERR_ISVPRODID => Err(AttestError::CollateralMismatch {
            what: "QE ISVPRODID",
        }),
        QE_ERR_MISCSELECT => Err(AttestError::CollateralMismatch {
            what: "QE MISCSELECT",
        }),
        QE_ERR_ATTRIBUTES => Err(AttestError::CollateralMismatch {
            what: "QE ATTRIBUTES",
        }),
        _ => Err(AttestError::TcbLevelNotFound {
            what: "QE identity level for the QE ISVSVN",
        }),
    }
}

/// Evaluate the TCB status of `quote` (already signature-checked) against
/// parsed collateral and the PCK certificate's extension, using the TD
/// report's `TEE_TCB_SVN` (the TCB the TD was launched on).
pub fn evaluate_tdx_tcb(
    quote: &TdxQuote,
    pck: &PckExtensions,
    tcb_info: &TdxTcbInfo,
    qe_identity: &QeIdentity,
) -> Result<TdxTcbEvaluation, AttestError> {
    evaluate_tdx_tcb_svn(quote, &quote.body.tee_tcb_svn, pck, tcb_info, qe_identity)
}

/// For a TD 1.5 report (quote v5 body type 3 or 4): the same evaluation
/// with `TEE_TCB_SVN_2`, the TCB currently running after TD-preserving
/// module updates. Intel's QVL requires it to be appraisable too. `None`
/// for TD 1.0 bodies.
pub fn evaluate_tdx_current_tcb(
    quote: &TdxQuote,
    pck: &PckExtensions,
    tcb_info: &TdxTcbInfo,
    qe_identity: &QeIdentity,
) -> Result<Option<TdxTcbEvaluation>, AttestError> {
    quote
        .td15
        .as_ref()
        .map(|t| evaluate_tdx_tcb_svn(quote, &t.tee_tcb_svn2, pck, tcb_info, qe_identity))
        .transpose()
}

fn evaluate_tdx_tcb_svn(
    quote: &TdxQuote,
    tee: &[u8; 16],
    pck: &PckExtensions,
    tcb_info: &TdxTcbInfo,
    qe_identity: &QeIdentity,
) -> Result<TdxTcbEvaluation, AttestError> {
    check_collateral_match(pck, &tcb_info.fmspc, &tcb_info.pce_id)?;
    let major = tee[TEE_TCB_SVN_MAJOR];
    let use_identities = crate::port_binding::intel_tdx_use_identities(
        u64::from(major),
        tcb_info.tdx_module_identities.len() as u64,
    );

    // TDX module identity.
    let seam_attributes = quote.body.seam_attributes.to_le_bytes();
    let module_status;
    let mut module_advisories: &[String] = &[];
    const QE_OK: u64 = 0;
    const QE_ERR_MRSIGNER: u64 = 1;
    const QE_ERR_ATTRIBUTES: u64 = 4;
    if use_identities {
        let m = tcb_info
            .tdx_module_identities
            .iter()
            .find(|m| {
                crate::port_binding::intel_module_id_matches(m.id.as_bytes(), u64::from(major))
            })
            .ok_or(AttestError::TcbLevelNotFound {
                what: "TDX module identity for TEE_TCB_SVN[1]",
            })?;
        let svns: Vec<u64> = m.levels.iter().map(|l| u64::from(l.isv_svn)).collect();
        let res = crate::port_binding::intel_evaluate_tdx_module(
            true,
            &m.mr_signer,
            &quote.body.mr_signer_seam,
            &seam_attributes,
            &m.attributes,
            &m.attributes_mask,
            &svns,
            u64::from(tee[TEE_TCB_SVN_MINOR]),
        );
        match res.status {
            QE_OK => {
                let level = &m.levels[res.level_idx as usize];
                module_status = Some(level.status);
                module_advisories = &level.advisory_ids;
            }
            QE_ERR_MRSIGNER => {
                return Err(AttestError::CollateralMismatch {
                    what: "TDX module MRSIGNER",
                });
            }
            QE_ERR_ATTRIBUTES => {
                return Err(AttestError::CollateralMismatch {
                    what: "TDX module attributes",
                });
            }
            _ => {
                return Err(AttestError::TcbLevelNotFound {
                    what: "TDX module level for TEE_TCB_SVN[0]",
                });
            }
        }
    } else {
        let m = tcb_info
            .tdx_module
            .as_ref()
            .ok_or_else(|| collateral("tcbInfo.tdxModule", "missing".into()))?;
        let res = crate::port_binding::intel_evaluate_tdx_module(
            false,
            &m.mr_signer,
            &quote.body.mr_signer_seam,
            &seam_attributes,
            &m.attributes,
            &m.attributes_mask,
            &[],
            0,
        );
        match res.status {
            QE_OK => {
                module_status = None;
            }
            QE_ERR_MRSIGNER => {
                return Err(AttestError::CollateralMismatch {
                    what: "TDX module MRSIGNER",
                });
            }
            _ => {
                return Err(AttestError::CollateralMismatch {
                    what: "TDX module attributes",
                });
            }
        }
    }

    // Platform level.
    let start = if use_identities {
        TDX_MODULE_COMPONENTS
    } else {
        0
    };
    let level = tcb_info
        .levels
        .iter()
        .find(|l| {
            crate::port_binding::intel_tdx_platform_level_matches(
                &pck.sgx_components,
                &l.sgx_components,
                u64::from(pck.pce_svn),
                u64::from(l.pce_svn),
                tee,
                &l.tdx_components,
                start as u64,
            )
        })
        .ok_or(AttestError::TcbLevelNotFound {
            what: "TDX platform TCB level",
        })?;
    if !crate::port_binding::intel_tdx_major_ok(
        use_identities,
        u64::from(level.tdx_components[TEE_TCB_SVN_MAJOR]),
        u64::from(tee[TEE_TCB_SVN_MAJOR]),
    ) {
        return Err(AttestError::CollateralMismatch {
            what: "TDX module major version (tdxtcbcomponents[1] vs TEE_TCB_SVN[1])",
        });
    }

    let qe = evaluate_qe(&quote.qe_report, qe_identity)?;

    let mut status = level.status.converge(qe.status);
    if let Some(m) = module_status {
        status = status.converge(m);
    }
    let mut advisory_ids = Vec::new();
    push_unique(&mut advisory_ids, &level.advisory_ids);
    push_unique(&mut advisory_ids, &qe.advisory_ids);
    push_unique(&mut advisory_ids, module_advisories);
    Ok(TdxTcbEvaluation {
        status,
        platform_status: level.status,
        qe_status: qe.status,
        module_status,
        advisory_ids,
        tcb_date: level.tcb_date,
        tcb_evaluation_data_number: tcb_info.tcb_evaluation_data_number,
        fmspc: tcb_info.fmspc,
    })
}

/// Anti-rollback floor for Intel collateral: the newest values a verifier
/// has already accepted for this FMSPC. Collateral below the floor is an
/// [`AttestError::CollateralDowngrade`], even if it is signed and inside
/// its own validity window (old, validly signed collateral stays valid
/// until its `nextUpdate`, which is exactly what a rollback replays).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TdxCollateralFloor {
    /// Lowest acceptable TCB info `tcbEvaluationDataNumber`.
    pub min_tcb_info_evaluation_data_number: u32,
    /// Lowest acceptable QE identity `tcbEvaluationDataNumber`. Kept apart
    /// from the TCB info number: the two documents are fetched separately
    /// and may carry different numbers without either moving backwards.
    pub min_qe_identity_evaluation_data_number: u32,
    /// Lowest acceptable TCB info `issueDate` (Unix seconds).
    pub min_tcb_info_issue_date: u64,
    /// Lowest acceptable QE identity `issueDate` (Unix seconds).
    pub min_qe_identity_issue_date: u64,
}

impl TdxCollateralFloor {
    /// The floor after accepting `verified`: the componentwise maximum of
    /// `self` and its collateral, so the floor never moves down.
    pub fn raised_by(&self, verified: &VerifiedTdxQuote) -> TdxCollateralFloor {
        let raised = crate::port_binding::intel_raise_collateral_floor(
            u64::from(self.min_tcb_info_evaluation_data_number),
            u64::from(self.min_qe_identity_evaluation_data_number),
            self.min_tcb_info_issue_date,
            self.min_qe_identity_issue_date,
            u64::from(verified.tcb_info.tcb_evaluation_data_number),
            u64::from(verified.qe_identity.tcb_evaluation_data_number),
            verified.tcb_info.issue_date,
            verified.qe_identity.issue_date,
        );
        TdxCollateralFloor {
            min_tcb_info_evaluation_data_number: raised.tcb_eval as u32,
            min_qe_identity_evaluation_data_number: raised.qe_eval as u32,
            min_tcb_info_issue_date: raised.tcb_issue,
            min_qe_identity_issue_date: raised.qe_issue,
        }
    }
}

const FLOOR_ERR_TCB_EVAL_NUM: u64 = 1;
const FLOOR_ERR_QE_EVAL_NUM: u64 = 2;
const FLOOR_ERR_TCB_ISSUE_DATE: u64 = 3;
const FLOOR_ERR_QE_ISSUE_DATE: u64 = 4;

/// Reject collateral of `verified` below `floor` (see
/// [`TdxCollateralFloor`]).
pub fn check_tdx_collateral_floor(
    verified: &VerifiedTdxQuote,
    floor: &TdxCollateralFloor,
) -> Result<(), AttestError> {
    match crate::port_binding::intel_check_collateral_floor(
        u64::from(verified.tcb_info.tcb_evaluation_data_number),
        u64::from(verified.qe_identity.tcb_evaluation_data_number),
        verified.tcb_info.issue_date,
        verified.qe_identity.issue_date,
        u64::from(floor.min_tcb_info_evaluation_data_number),
        u64::from(floor.min_qe_identity_evaluation_data_number),
        floor.min_tcb_info_issue_date,
        floor.min_qe_identity_issue_date,
    ) {
        FLOOR_ERR_TCB_EVAL_NUM => Err(AttestError::CollateralDowngrade {
            what: "TCB info tcbEvaluationDataNumber",
            have: u64::from(verified.tcb_info.tcb_evaluation_data_number),
            floor: u64::from(floor.min_tcb_info_evaluation_data_number),
        }),
        FLOOR_ERR_QE_EVAL_NUM => Err(AttestError::CollateralDowngrade {
            what: "QE identity tcbEvaluationDataNumber",
            have: u64::from(verified.qe_identity.tcb_evaluation_data_number),
            floor: u64::from(floor.min_qe_identity_evaluation_data_number),
        }),
        FLOOR_ERR_TCB_ISSUE_DATE => Err(AttestError::CollateralDowngrade {
            what: "TCB info issueDate",
            have: verified.tcb_info.issue_date,
            floor: floor.min_tcb_info_issue_date,
        }),
        FLOOR_ERR_QE_ISSUE_DATE => Err(AttestError::CollateralDowngrade {
            what: "QE identity issueDate",
            have: verified.qe_identity.issue_date,
            floor: floor.min_qe_identity_issue_date,
        }),
        _ => Ok(()),
    }
}

pub(crate) fn check_window(
    issue: u64,
    next_update: u64,
    now_ns: u64,
    what: &'static str,
) -> Result<(), AttestError> {
    let now = unix_seconds(now_ns);
    if !crate::port_binding::intel_check_window(issue, next_update, now) {
        return Err(AttestError::CollateralExpired { what });
    }
    Ok(())
}

/// A chain that embeds the root holds at least the leaf and that copy.
const MIN_EMBEDDED_ROOT_CHAIN_LEN: usize = 2;

/// Intel's chains (PCK certification data, collateral issuer chains) end
/// with a copy of the root. webpki ignores that copy (the pinned anchor is
/// used), so a corrupted copy would otherwise pass unnoticed; require it to
/// be byte-identical to the anchor.
pub(crate) fn check_embedded_root(certs: &[Vec<u8>], root: &TrustRoot) -> Result<(), AttestError> {
    match certs.last() {
        Some(last)
            if certs.len() >= MIN_EMBEDDED_ROOT_CHAIN_LEN && last.as_slice() == root.der() =>
        {
            Ok(())
        }
        _ => Err(AttestError::CertificateChain(
            "chain does not end with the configured root".into(),
        )),
    }
}

/// Verify a signed collateral body: issuer chain to `root` (with the root
/// CA CRL) and the ECDSA P-256 signature over the exact body bytes.
pub(crate) fn verify_signed(
    signed: &SignedCollateral,
    issuer_chain_pem: &[u8],
    root: &TrustRoot,
    root_ca_crl: &[u8],
    now_ns: u64,
    what: &'static str,
) -> Result<(), AttestError> {
    let certs = pem_certificates(issuer_chain_pem)?;
    check_embedded_root(&certs, root)?;
    let (leaf, rest) = certs
        .split_first()
        .ok_or(crate::error::ParseError::Pem("no certificates"))?;
    verify_chain_with_crls(
        leaf,
        rest,
        root,
        now_ns,
        Curve::P256,
        &[root_ca_crl],
        RevocationScope::EveryCertificate,
    )?;
    verify_by_certificate(leaf, Curve::P256, &signed.body, &signed.signature, what)
}

/// Verify a TDX quote (v4, or v5 with a TD 1.0, 1.5 or 1.5-ex body)
/// against Intel collateral, end to end:
///
/// - the PCK chain to `root`, with the PCK CRL and the root CA CRL (every
///   certificate below the root must be covered, CRLs must be current);
/// - the PCK signature over the QE report, the QE report data binding of
///   the attestation key, and the attestation-key signature over the quote;
/// - TCB info and QE identity signatures by the TCB-signing certificate
///   (chained to `root`, checked against the root CA CRL) and their
///   `issueDate ≤ now < nextUpdate` windows;
/// - FMSPC/PCE-ID, QE identity and TDX module identity matches, and the TCB
///   status ([`evaluate_tdx_tcb`]), and for TD 1.5 bodies also the
///   current TCB ([`evaluate_tdx_current_tcb`]), which must find a level.
///
/// The PCK and issuer chains must end with a byte-identical copy of `root`.
/// Zero padding after the quote's declared length is accepted (DCAP quote
/// buffers are fixed size); any other trailing byte is an error. Report
/// data and RTMRs are not interpreted here (see
/// [`crate::tdx::verify_tdx_quote_with_collateral`] for the Vesper binding).
pub fn verify_tdx_collateral(
    bytes: &[u8],
    collateral: &TdxCollateral,
    root: &TrustRoot,
    now_ns: u64,
) -> Result<VerifiedTdxQuote, AttestError> {
    let quote = TdxQuote::parse_padded(bytes)?;
    let certs = pem_certificates(&quote.pck_chain_pem)?;
    check_embedded_root(&certs, root)?;
    let (leaf, rest) = certs
        .split_first()
        .ok_or(crate::error::ParseError::Pem("no certificates"))?;
    let crls: [&[u8]; 2] = [&collateral.pck_crl_der, &collateral.root_ca_crl_der];
    let pck_key = verify_chain_with_crls(
        leaf,
        rest,
        root,
        now_ns,
        Curve::P256,
        &crls,
        RevocationScope::EveryCertificate,
    )?;
    crate::tdx::verify_quote_signatures(&quote, &pck_key)?;
    let pck = parse_pck_extensions(leaf)?;

    verify_signed(
        &collateral.tcb_info,
        &collateral.tcb_info_issuer_chain_pem,
        root,
        &collateral.root_ca_crl_der,
        now_ns,
        "TCB info (TCB signing key)",
    )?;
    let tcb_info = TdxTcbInfo::parse(&collateral.tcb_info.body)?;
    check_window(
        tcb_info.issue_date,
        tcb_info.next_update,
        now_ns,
        "TCB info",
    )?;

    verify_signed(
        &collateral.qe_identity,
        &collateral.qe_identity_issuer_chain_pem,
        root,
        &collateral.root_ca_crl_der,
        now_ns,
        "QE identity (TCB signing key)",
    )?;
    let qe_identity = QeIdentity::parse(&collateral.qe_identity.body)?;
    check_window(
        qe_identity.issue_date,
        qe_identity.next_update,
        now_ns,
        "QE identity",
    )?;

    let evaluation = evaluate_tdx_tcb(&quote, &pck, &tcb_info, &qe_identity)?;
    let current_evaluation = evaluate_tdx_current_tcb(&quote, &pck, &tcb_info, &qe_identity)?;
    Ok(VerifiedTdxQuote {
        quote,
        pck,
        tcb_info,
        qe_identity,
        evaluation,
        current_evaluation,
    })
}

#[cfg(test)]
mod port_differential {
    use super::*;
    use std::hint::black_box;
    use vesper_bench::{BenchCase, Invocation, RunConfig, analyze_pairs, run_abba};

    const ALL_STATUSES: [TcbStatus; 7] = [
        TcbStatus::UpToDate,
        TcbStatus::SWHardeningNeeded,
        TcbStatus::ConfigurationNeeded,
        TcbStatus::ConfigurationAndSWHardeningNeeded,
        TcbStatus::OutOfDate,
        TcbStatus::OutOfDateConfigurationNeeded,
        TcbStatus::Revoked,
    ];

    fn rust_converge(platform: TcbStatus, other: TcbStatus) -> TcbStatus {
        match (platform, other) {
            (TcbStatus::Revoked, _) | (_, TcbStatus::Revoked) => TcbStatus::Revoked,
            (TcbStatus::UpToDate | TcbStatus::SWHardeningNeeded, TcbStatus::OutOfDate) => {
                TcbStatus::OutOfDate
            }
            (
                TcbStatus::ConfigurationNeeded | TcbStatus::ConfigurationAndSWHardeningNeeded,
                TcbStatus::OutOfDate,
            ) => TcbStatus::OutOfDateConfigurationNeeded,
            (p, _) => p,
        }
    }

    fn rust_check_floor(have: [u64; 4], min: [u64; 4]) -> u64 {
        for i in 0..4 {
            if have[i] < min[i] {
                return (i + 1) as u64;
            }
        }
        0
    }

    #[test]
    fn intel_policy_matches_rust_reference() {
        for p in ALL_STATUSES {
            for o in ALL_STATUSES {
                assert_eq!(p.converge(o), rust_converge(p, o), "{p:?}.converge({o:?})");
            }
        }
        let vals = [0u64, 1, 5, 100, u32::MAX as u64, u64::MAX];
        for &a in &vals {
            for &b in &vals {
                let raised =
                    crate::port_binding::intel_raise_collateral_floor(a, b, a, b, b, a, b, a);
                assert_eq!(raised.tcb_eval, a.max(b));
                assert_eq!(raised.qe_eval, b.max(a));
                assert_eq!(raised.tcb_issue, a.max(b));
                assert_eq!(raised.qe_issue, b.max(a));

                let got = crate::port_binding::intel_check_collateral_floor(a, b, a, b, b, a, b, a);
                assert_eq!(got, rust_check_floor([a, b, a, b], [b, a, b, a]));
            }
        }
        let times = [0u64, 99, 100, 101, 199, 200, 201];
        for &issue in &[100u64, 200] {
            for &next in &[100u64, 200] {
                for &now in &times {
                    assert_eq!(
                        crate::port_binding::intel_check_window(issue, next, now),
                        now >= issue && now < next,
                    );
                }
            }
        }

        let mask = [0xFFu8, 0x0F, 0xF0, 0x00, 0xAA, 0x55, 0x01, 0x80];
        let a = [0x12u8, 0x34, 0x56, 0x78, 0xAA, 0x55, 0x01, 0x80];
        for bit in 0..8usize {
            let mut b = a;
            b[bit] ^= 0x0F;
            let rust_me = a.iter().zip(b).zip(mask).all(|((x, y), m)| x & m == y & m);
            assert_eq!(crate::port_binding::intel_masked_eq(&a, &b, &mask), rust_me);

            let rust_ge = a.iter().zip(b).all(|(x, y)| *x >= y);
            assert_eq!(crate::port_binding::intel_all_ge(&a, &b), rust_ge);
        }
        assert!(!crate::port_binding::intel_masked_eq(&a[..4], &a, &mask));
        assert!(!crate::port_binding::intel_all_ge(&a[..4], &a));

        let level_svns = [10u64, 7, 4, 1];
        for svn in 0..=12u64 {
            let rust_idx = level_svns
                .iter()
                .position(|&s| s <= svn)
                .unwrap_or(level_svns.len()) as u64;
            assert_eq!(
                crate::port_binding::intel_isv_level_match(&level_svns, svn),
                rust_idx
            );
        }

        let pck_sgx = [5u8; 16];
        let tee_tdx = [3u8; 16];
        for start in [0usize, 2usize] {
            for delta in [-1i16, 0, 1] {
                let mut lvl_sgx = [5u8; 16];
                let mut lvl_tdx = [3u8; 16];
                if delta < 0 {
                    lvl_tdx[start] = 4;
                } else if delta > 0 {
                    lvl_sgx[0] = 6;
                }
                let pck_pce = 10u64;
                let lvl_pce = if delta == 0 { 10u64 } else { 11u64 };
                let rust_match = pck_sgx.iter().zip(lvl_sgx).all(|(h, n)| *h >= n)
                    && pck_pce >= lvl_pce
                    && tee_tdx[start..]
                        .iter()
                        .zip(&lvl_tdx[start..])
                        .all(|(h, n)| h >= n);
                assert_eq!(
                    crate::port_binding::intel_tdx_platform_level_matches(
                        &pck_sgx,
                        &lvl_sgx,
                        pck_pce,
                        lvl_pce,
                        &tee_tdx,
                        &lvl_tdx,
                        start as u64,
                    ),
                    rust_match
                );
            }
        }

        let accept_sets: [&[TcbStatus]; 3] = [
            &[],
            &[TcbStatus::UpToDate, TcbStatus::SWHardeningNeeded],
            &ALL_STATUSES,
        ];
        for set in accept_sets {
            let policy = TcbAcceptance {
                accept: set.to_vec(),
            };
            for status in ALL_STATUSES {
                let rust_ok = status != TcbStatus::Revoked && set.contains(&status);
                assert_eq!(policy.check(status).is_ok(), rust_ok);
            }
        }

        assert_eq!(
            hex_array::<4>("0a1B2cFf", "test").unwrap(),
            [0x0A, 0x1B, 0x2C, 0xFF]
        );
        assert!(hex_array::<4>("0a1b2c", "test").is_err());
        assert!(hex_array::<4>("0a1b2cZZ", "test").is_err());

        let base_id = QeIdentity {
            issue_date: 0,
            next_update: 100,
            tcb_evaluation_data_number: 1,
            misc_select: 0x01,
            misc_select_mask: 0x0F,
            attributes: [0x11; 16],
            attributes_mask: [0xFF; 16],
            mr_signer: [0x22; 32],
            isv_prod_id: 3,
            levels: vec![IsvTcbLevel {
                isv_svn: 5,
                tcb_date: 0,
                status: TcbStatus::UpToDate,
                advisory_ids: vec![],
            }],
        };
        let base_qe = QeReportBody {
            cpu_svn: [0; 16],
            misc_select: 0x11,
            attributes: [0x11; 16],
            mr_enclave: [0; 32],
            mr_signer: [0x22; 32],
            isv_prod_id: 3,
            isv_svn: 5,
            report_data: [0; 64],
        };
        assert_eq!(
            evaluate_qe(&base_qe, &base_id).unwrap().status,
            TcbStatus::UpToDate
        );
        let mut qe_bad_signer = base_qe.clone();
        qe_bad_signer.mr_signer[0] ^= 1;
        assert!(evaluate_qe(&qe_bad_signer, &base_id).is_err());
        let mut qe_bad_prod = base_qe.clone();
        qe_bad_prod.isv_prod_id = 4;
        assert!(evaluate_qe(&qe_bad_prod, &base_id).is_err());
        let mut qe_bad_misc = base_qe.clone();
        qe_bad_misc.misc_select = 0x02;
        assert!(evaluate_qe(&qe_bad_misc, &base_id).is_err());
        let mut qe_bad_attr = base_qe.clone();
        qe_bad_attr.attributes[15] ^= 1;
        assert!(evaluate_qe(&qe_bad_attr, &base_id).is_err());
        let mut qe_low_svn = base_qe;
        qe_low_svn.isv_svn = 4;
        assert!(evaluate_qe(&qe_low_svn, &base_id).is_err());

        let m_mrsigner = [0x33u8; 48];
        let mut q_mrsigner = m_mrsigner;
        let seam_attrs = [0x12u8; 8];
        let m_attrs = [0x12u8; 8];
        let m_mask = [0xFFu8; 8];
        let mod_svns = [5u64, 2];
        let ok = crate::port_binding::intel_evaluate_tdx_module(
            true,
            &m_mrsigner,
            &q_mrsigner,
            &seam_attrs,
            &m_attrs,
            &m_mask,
            &mod_svns,
            3,
        );
        assert_eq!(ok.status, 0);
        assert_eq!(ok.level_idx, 1);
        let no_id = crate::port_binding::intel_evaluate_tdx_module(
            false,
            &m_mrsigner,
            &q_mrsigner,
            &seam_attrs,
            &m_attrs,
            &m_mask,
            &[],
            0,
        );
        assert_eq!(no_id.status, 0);
        q_mrsigner[0] ^= 1;
        assert_eq!(
            crate::port_binding::intel_evaluate_tdx_module(
                true,
                &m_mrsigner,
                &q_mrsigner,
                &seam_attrs,
                &m_attrs,
                &m_mask,
                &mod_svns,
                3,
            )
            .status,
            1
        );
        let bad_attrs = [0x13u8; 8];
        assert_eq!(
            crate::port_binding::intel_evaluate_tdx_module(
                false,
                &m_mrsigner,
                &m_mrsigner,
                &bad_attrs,
                &m_attrs,
                &m_mask,
                &[],
                0,
            )
            .status,
            4
        );
        assert_eq!(
            crate::port_binding::intel_evaluate_tdx_module(
                true,
                &m_mrsigner,
                &m_mrsigner,
                &seam_attrs,
                &m_attrs,
                &m_mask,
                &mod_svns,
                1,
            )
            .status,
            5
        );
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
    fn abba_intel_policy() {
        let rounds = 1_000u64;
        let sgx_a = [5u8; 16];
        let sgx_b = [4u8; 16];
        let mask = [0xFFu8; 16];
        let svns = [10u64, 7, 4, 1];
        let accepted = [
            TcbStatus::UpToDate.to_code(),
            TcbStatus::SWHardeningNeeded.to_code(),
            TcbStatus::ConfigurationNeeded.to_code(),
        ];
        let rust_cycle = || {
            let mut acc = 0u64;
            for i in 0..rounds {
                let p = ALL_STATUSES[(i % 7) as usize];
                let o = ALL_STATUSES[((i + 3) % 7) as usize];
                acc ^= rust_converge(p, o).to_code();
                acc ^= rust_check_floor([i, i + 1, i + 2, i + 3], [i, i, i + 2, i + 4]);
                acc ^= u64::from((100..800).contains(&i));
                acc ^= u64::from(
                    sgx_a
                        .iter()
                        .zip(sgx_b)
                        .zip(mask)
                        .all(|((x, y), m)| *x & m == y & m),
                );
                acc ^= u64::from(
                    sgx_a.iter().zip(sgx_b).all(|(h, n)| *h >= n)
                        && (i % 12) >= 4
                        && sgx_a[2..].iter().zip(&sgx_b[2..]).all(|(h, n)| h >= n),
                );
                acc ^= svns
                    .iter()
                    .position(|&s| s <= (i % 12))
                    .unwrap_or(svns.len()) as u64;
                acc ^= u64::from(p != TcbStatus::Revoked && accepted.contains(&p.to_code()));
            }
            acc
        };
        let port_cycle = || {
            let mut acc = 0u64;
            for i in 0..rounds {
                let p = ALL_STATUSES[(i % 7) as usize];
                let o = ALL_STATUSES[((i + 3) % 7) as usize];
                acc ^= p.converge(o).to_code();
                acc ^= crate::port_binding::intel_check_collateral_floor(
                    i,
                    i + 1,
                    i + 2,
                    i + 3,
                    i,
                    i,
                    i + 2,
                    i + 4,
                );
                acc ^= u64::from(crate::port_binding::intel_check_window(100, 800, i));
                acc ^= u64::from(crate::port_binding::intel_masked_eq(&sgx_a, &sgx_b, &mask));
                acc ^= u64::from(crate::port_binding::intel_tdx_platform_level_matches(
                    &sgx_a,
                    &sgx_b,
                    i % 12,
                    4,
                    &sgx_a,
                    &sgx_b,
                    2,
                ));
                acc ^= crate::port_binding::intel_isv_level_match(&svns, i % 12);
                acc ^= u64::from(crate::port_binding::intel_tcb_acceptance_allows(
                    p.to_code(),
                    &accepted,
                ));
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
                "intel_policy: 95% median interval of Vesper/Rust [{:.3}, {:.3}], {:?}",
                i.lower.candidate_total() as f64 / i.lower.baseline_total() as f64,
                i.upper.candidate_total() as f64 / i.upper.baseline_total() as f64,
                analysis.decision
            );
        }
    }
}
