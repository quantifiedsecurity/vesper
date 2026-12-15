//! Normalized attestation claims (design §33.2) and the evidence-independent
//! bindings every format shares: report-data derivation and runtime
//! measurement register replay.

use crate::error::ParseError;

pub const ENCLAVE_FLAG_DEBUG_DISABLED: u32 = 1 << 0;
pub const ENCLAVE_FLAG_SMT_MITIGATED: u32 = 1 << 1;
pub const ENCLAVE_FLAG_LEAN_VERIFIED: u32 = 1 << 2;

/// Size of [`AegisAttestationClaimsWire`]: 2+2+4+48+32+32+8 = 128, as the
/// design states; the fields are consistent with the stated size.
pub const CLAIMS_WIRE_LEN: usize = 128;

/// Domain separator for the report-data binding (`report_data[0..48]`).
pub const REPORT_DATA_DOMAIN: &[u8] = b"vesper-aegis/report-data/v1\0";

/// Digest lengths of SHA-256, SHA-384 and SHA-512.
pub(crate) const SHA256_LEN: usize = 32;
pub(crate) const SHA384_LEN: usize = 48;
const SHA512_LEN: usize = 64;

/// The report data a guest requests from hardware: a SHA-384 binding,
/// zero-padded.
pub(crate) const REPORT_DATA_LEN: usize = 64;

/// Bytes of the channel binding the wire struct carries.
const CHAN_BINDING_PREFIX_LEN: usize = 8;

/// Field offsets of [`AegisAttestationClaimsWire`]; each field ends where
/// the next begins, and the last ends at [`CLAIMS_WIRE_LEN`].
const WIRE_ARCH_TAG: usize = 0;
const WIRE_TCB_SVN: usize = 2;
const WIRE_ENCLAVE_FLAGS: usize = 4;
const WIRE_MR_ENCLAVE: usize = 8;
const WIRE_LOOM_LOCK: usize = 56;
const WIRE_OLEAN_MIF: usize = 88;
const WIRE_CHAN_BINDING_PREFIX: usize = 120;

/// Byte positions of the SEV-SNP `TCB_VERSION` components in the
/// Milan/Genoa layout (bytes 2..6 are reserved).
pub(crate) const TCB_BOOTLOADER_BYTE: usize = 0;
pub(crate) const TCB_TEE_BYTE: usize = 1;
#[cfg(test)]
pub(crate) const TCB_RESERVED_BYTES: std::ops::Range<usize> = 2..6;
pub(crate) const TCB_SNP_BYTE: usize = 6;
pub(crate) const TCB_MICROCODE_BYTE: usize = 7;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u16)]
pub enum TeeArch {
    IntelTdx15 = 1,
    AmdSevSnp = 2,
    ArmCcaRealm = 3,
}

impl TeeArch {
    const TAG_TDX: u16 = TeeArch::IntelTdx15 as u16;
    const TAG_SNP: u16 = TeeArch::AmdSevSnp as u16;
    const TAG_CCA: u16 = TeeArch::ArmCcaRealm as u16;

    pub fn from_tag(tag: u16) -> Option<Self> {
        match tag {
            Self::TAG_TDX => Some(TeeArch::IntelTdx15),
            Self::TAG_SNP => Some(TeeArch::AmdSevSnp),
            Self::TAG_CCA => Some(TeeArch::ArmCcaRealm),
            _ => None,
        }
    }
}

/// How the Loom.lock and `.olean` digests reached the verifier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SupplyChainEvidence {
    /// Hardware runtime measurement registers (TDX RTMR[2]/RTMR[3], CCA
    /// REM[2]/REM[3]) replayed to the claimed digests, *and* report data.
    RegisterReplay,
    /// Only the signed report data commits to the digests (SEV-SNP has no
    /// runtime measurement registers). The commitment is made by the
    /// measured guest software, not by hardware extend operations.
    ReportDataOnly,
}

/// Digests a Vesper guest claims about its own build. They are untrusted
/// until a format verifier checks them against signed evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GuestRuntimeClaims {
    /// SHA-384 of the RA-TLS channel material (TLS key or handshake
    /// transcript) the relying party will compare against.
    pub channel_binding: [u8; 48],
    /// Loom.lock Merkle digest (BLAKE3).
    pub loom_lock_blake3: [u8; 32],
    /// Lean theorem-interface fingerprint of the shipped `.olean` files.
    pub olean_spec_mif: [u8; 32],
}

impl GuestRuntimeClaims {
    /// The 64-byte report data a Vesper guest requests from hardware:
    /// `SHA-384(REPORT_DATA_DOMAIN || channel_binding || loom || olean) || 0^16`.
    pub fn report_data(&self) -> [u8; REPORT_DATA_LEN] {
        let digest = crate::port::crypto::digest(
            crate::port::crypto::SHA384,
            &[
                REPORT_DATA_DOMAIN,
                &self.channel_binding,
                &self.loom_lock_blake3,
                &self.olean_spec_mif,
            ],
        );
        let mut out = [0u8; REPORT_DATA_LEN];
        out[..SHA384_LEN].copy_from_slice(&digest);
        out
    }
}

/// Loom.lock and theorem-interface digests computed with the Loom CAS
/// object identities (`vesper-loom-cas`), so the values match what Loom
/// stores for the same bytes.
pub fn supply_chain_digests(loom_lock: &[u8], theorem_interface: &[u8]) -> ([u8; 32], [u8; 32]) {
    use vesper_loom_cas::{Domain, blob_id};
    (
        blob_id(Domain::Artifact, loom_lock).digest.0,
        blob_id(Domain::Interface, theorem_interface).digest.0,
    )
}

/// Hash algorithm of a runtime measurement register bank.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RegisterHash {
    Sha256,
    Sha384,
    Sha512,
}

impl RegisterHash {
    pub fn len(self) -> usize {
        match self {
            RegisterHash::Sha256 => SHA256_LEN,
            RegisterHash::Sha384 => SHA384_LEN,
            RegisterHash::Sha512 => SHA512_LEN,
        }
    }

    pub fn is_empty(self) -> bool {
        false
    }

    /// The `@vesper/crypto` hash code.
    pub(crate) fn hash_code(self) -> u32 {
        match self {
            RegisterHash::Sha256 => crate::port::crypto::SHA256,
            RegisterHash::Sha384 => crate::port::crypto::SHA384,
            RegisterHash::Sha512 => crate::port::crypto::SHA512,
        }
    }
}

/// One extend of a zero-initialised register with a 32-byte digest:
/// `H(0^n || digest || 0^(pad - 32))`, where the extend data is padded to
/// 48 bytes for TDX RTMRs and to 64 bytes for CCA REMs. The result has
/// length `hash.len()`; the caller compares it with the reported register.
pub fn single_extend(hash: RegisterHash, pad_to: usize, data: &[u8; 32]) -> Vec<u8> {
    crate::port::crypto::digest(
        hash.hash_code(),
        &[
            &vec![0u8; hash.len()],
            data,
            &vec![0u8; pad_to.saturating_sub(data.len())],
        ],
    )
}

/// Constant-time byte equality.
pub(crate) fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    use subtle::ConstantTimeEq;
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// Raw AMD SEV-SNP TCB_VERSION components (Milan/Genoa layout).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct SnpTcbVersion {
    pub bootloader: u8,
    pub tee: u8,
    pub snp: u8,
    pub microcode: u8,
}

impl SnpTcbVersion {
    pub fn from_u64(raw: u64) -> Self {
        let b = raw.to_le_bytes();
        SnpTcbVersion {
            bootloader: b[TCB_BOOTLOADER_BYTE],
            tee: b[TCB_TEE_BYTE],
            snp: b[TCB_SNP_BYTE],
            microcode: b[TCB_MICROCODE_BYTE],
        }
    }

    pub fn to_u64(self) -> u64 {
        let mut b = [0u8; size_of::<u64>()];
        b[TCB_BOOTLOADER_BYTE] = self.bootloader;
        b[TCB_TEE_BYTE] = self.tee;
        b[TCB_SNP_BYTE] = self.snp;
        b[TCB_MICROCODE_BYTE] = self.microcode;
        u64::from_le_bytes(b)
    }
}

/// Normalized claims from any of the three formats (design §33.5), after
/// signature, chain, report-data and register checks have passed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AttestationClaims {
    pub arch: TeeArch,
    /// TDX: `TEE_TCB_SVN[1] << 8 | TEE_TCB_SVN[0]` (TDX module major/minor).
    /// SNP: `snp_fw << 8 | tee` of the reported TCB. CCA: 0 (the token has no
    /// single security version; see the report).
    pub tcb_svn: u16,
    pub enclave_flags: u32,
    /// TDX MRTD, SNP launch measurement, or for CCA
    /// [`cca_rim_measurement`](crate::cca::cca_rim_measurement) of the RIM.
    pub mr_enclave_sha384: [u8; 48],
    pub loom_lock_blake3: [u8; 32],
    pub olean_spec_mif: [u8; 32],
    pub chan_binding_prefix: [u8; 8],
    /// Full channel binding (the wire struct carries only its prefix).
    pub channel_binding: [u8; 48],
    pub supply_chain_evidence: SupplyChainEvidence,
    /// SEV-SNP only: raw reported TCB and VMPL.
    pub snp_reported_tcb: Option<SnpTcbVersion>,
    pub snp_vmpl: Option<u32>,
}

impl AttestationClaims {
    pub(crate) fn from_runtime(
        arch: TeeArch,
        tcb_svn: u16,
        mut enclave_flags: u32,
        mr_enclave_sha384: [u8; 48],
        runtime: &GuestRuntimeClaims,
        supply_chain_evidence: SupplyChainEvidence,
    ) -> Self {
        if runtime.olean_spec_mif != [0u8; 32] {
            enclave_flags |= ENCLAVE_FLAG_LEAN_VERIFIED;
        }
        let mut chan_binding_prefix = [0u8; CHAN_BINDING_PREFIX_LEN];
        chan_binding_prefix.copy_from_slice(&runtime.channel_binding[..CHAN_BINDING_PREFIX_LEN]);
        AttestationClaims {
            arch,
            tcb_svn,
            enclave_flags,
            mr_enclave_sha384,
            loom_lock_blake3: runtime.loom_lock_blake3,
            olean_spec_mif: runtime.olean_spec_mif,
            chan_binding_prefix,
            channel_binding: runtime.channel_binding,
            supply_chain_evidence,
            snp_reported_tcb: None,
            snp_vmpl: None,
        }
    }

    pub fn to_wire(&self) -> AegisAttestationClaimsWire {
        AegisAttestationClaimsWire {
            tee_arch_tag: self.arch as u16,
            tcb_svn: self.tcb_svn,
            enclave_flags: self.enclave_flags,
            mr_enclave_sha384: self.mr_enclave_sha384,
            loom_lock_blake3: self.loom_lock_blake3,
            olean_spec_mif: self.olean_spec_mif,
            chan_binding_prefix: self.chan_binding_prefix,
        }
    }
}

/// The padding-free 128-byte claim header of design §33.2.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AegisAttestationClaimsWire {
    pub tee_arch_tag: u16,
    pub tcb_svn: u16,
    pub enclave_flags: u32,
    pub mr_enclave_sha384: [u8; 48],
    pub loom_lock_blake3: [u8; 32],
    pub olean_spec_mif: [u8; 32],
    pub chan_binding_prefix: [u8; 8],
}

impl AegisAttestationClaimsWire {
    pub fn encode(&self) -> [u8; CLAIMS_WIRE_LEN] {
        let mut out = [0u8; CLAIMS_WIRE_LEN];
        out[WIRE_ARCH_TAG..WIRE_TCB_SVN].copy_from_slice(&self.tee_arch_tag.to_le_bytes());
        out[WIRE_TCB_SVN..WIRE_ENCLAVE_FLAGS].copy_from_slice(&self.tcb_svn.to_le_bytes());
        out[WIRE_ENCLAVE_FLAGS..WIRE_MR_ENCLAVE].copy_from_slice(&self.enclave_flags.to_le_bytes());
        out[WIRE_MR_ENCLAVE..WIRE_LOOM_LOCK].copy_from_slice(&self.mr_enclave_sha384);
        out[WIRE_LOOM_LOCK..WIRE_OLEAN_MIF].copy_from_slice(&self.loom_lock_blake3);
        out[WIRE_OLEAN_MIF..WIRE_CHAN_BINDING_PREFIX].copy_from_slice(&self.olean_spec_mif);
        out[WIRE_CHAN_BINDING_PREFIX..CLAIMS_WIRE_LEN].copy_from_slice(&self.chan_binding_prefix);
        out
    }

    /// Decode exactly 128 bytes. Unknown architecture tags and flag bits
    /// are rejected rather than ignored.
    pub fn decode(bytes: &[u8]) -> Result<Self, ParseError> {
        let ((), p) = crate::port::parse(bytes, |w, _| {
            crate::port::vesper::claims_wire_decode(bytes, w)
        })?;
        let mut f = p.fields();
        Ok(AegisAttestationClaimsWire {
            tee_arch_tag: f.u16(),
            tcb_svn: f.u16(),
            enclave_flags: f.u32(),
            mr_enclave_sha384: f.array(),
            loom_lock_blake3: f.array(),
            olean_spec_mif: f.array(),
            chan_binding_prefix: f.array(),
        })
    }
}
