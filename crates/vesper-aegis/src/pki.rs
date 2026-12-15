//! Adapter over the Vesper X.509 path validator (`pki_*` modules of the
//! `@vesper/aegis` package): it lays the certificates and lists out in one
//! buffer, runs the validator and turns its error words back into names.

use crate::port::vesper;

/// What the validator reports (`KIND_*` of `pki_path.ves`).
const KIND_OK: u64 = 0;
const KIND_ANCHOR: u64 = 1;
const KIND_LEAF: u64 = 2;
const KIND_CRL: u64 = 3;
const KIND_MISSING_CRL: u64 = 4;
const KIND_MISSING_ROOT_CRL: u64 = 5;
const KIND_PATH: u64 = 6;

/// `meta` layout (`M_*` of `pki_path.ves`): clock, scope, counts, then the
/// `(start, end)` spans of the leaf, the root, the intermediates and the lists.
const META_HEADER_WORDS: usize = 8;
const META_NOW: usize = 0;
const META_SCOPE: usize = 1;
const META_INTERMEDIATES: usize = 2;
const META_CRLS: usize = 3;
const META_LEAF: usize = 4;
const META_ROOT: usize = 6;

/// `out` layout.
const OUT_ERR: usize = 0;
const OUT_LEAF_SPKI_START: usize = 2;
const OUT_LEAF_SPKI_END: usize = 3;
const OUT_WORDS: usize = 4;

/// An error word is the variant code in its low byte and the payload above.
const ERROR_CODE_MASK: u64 = 0xff;
const ERROR_PAYLOAD_SHIFT: u32 = 8;

/// Variant codes the glue branches on (`E_*` of `pki_der.ves`).
pub(crate) const E_CERT_NOT_VALID_YET: u64 = 3;
pub(crate) const E_CERT_EXPIRED: u64 = 4;
pub(crate) const E_CERT_REVOKED: u64 = 25;
pub(crate) const E_UNKNOWN_REVOCATION_STATUS: u64 = 26;
pub(crate) const E_CRL_EXPIRED: u64 = 27;
const E_TRAILING_DATA: u64 = 13;

/// How lists apply to a path (`SCOPE_*` of `pki_path.ves`).
pub(crate) const SCOPE_NONE: u64 = 0;
pub(crate) const SCOPE_EVERY_CERTIFICATE: u64 = 1;
pub(crate) const SCOPE_ISSUED_BY_ROOT: u64 = 2;

/// Names of the error variants by code (index 0 is "no error"), in webpki's
/// `Debug` spelling.
const ERROR_NAMES: [&str; 45] = [
    "Ok",
    "BadDer",
    "BadDerTime",
    "CertNotValidYet",
    "CertExpired",
    "InvalidCertValidity",
    "UnknownIssuer",
    "CertDistrusted",
    "UnsupportedCertVersion",
    "UnsupportedCriticalExtension",
    "ExtensionValueInvalid",
    "MalformedExtensions",
    "SignatureAlgorithmMismatch",
    "TrailingData",
    "EmptyEkuExtension",
    "RequiredEkuNotFound",
    "CaUsedAsEndEntity",
    "EndEntityUsedAsCa",
    "PathLenConstraintViolated",
    "MaximumPathDepthExceeded",
    "UnsupportedSignatureAlgorithm",
    "UnsupportedSignatureAlgorithmForPublicKey",
    "InvalidSignatureForPublicKey",
    "MaximumSignatureChecksExceeded",
    "MaximumPathBuildCallsExceeded",
    "CertRevoked",
    "UnknownRevocationStatus",
    "CrlExpired",
    "IssuerNotCrlSigner",
    "InvalidCrlSignatureForPublicKey",
    "UnsupportedCrlSignatureAlgorithm",
    "UnsupportedCrlSignatureAlgorithmForPublicKey",
    "UnsupportedCrlVersion",
    "UnsupportedDeltaCrl",
    "UnsupportedIndirectCrl",
    "UnsupportedRevocationReason",
    "UnsupportedRevocationReasonsPartitioning",
    "UnsupportedCrlIssuingDistributionPoint",
    "InvalidCrlNumber",
    "InvalidSerialNumber",
    "NameConstraintViolation",
    "MalformedDnsIdentifier",
    "MalformedNameConstraint",
    "InvalidNetworkMaskConstraint",
    "MaximumNameConstraintComparisonsExceeded",
];

/// Names of the `TrailingData` payloads (`TD_*` of `pki_der.ves`, from 1).
const TRAILING_NAMES: [&str; 19] = [
    "Certificate",
    "SignedData",
    "CertificateTbsCertificate",
    "CertificateExtensions",
    "Extension",
    "Bool",
    "BitString",
    "Time",
    "SubjectPublicKeyInfo",
    "CertRevocationList",
    "CertRevocationListExtension",
    "RevokedCertEntry",
    "RevokedCertificateExtension",
    "IssuingDistributionPoint",
    "RevocationReason",
    "TrustAnchorV1",
    "TrustAnchorV1TbsCertificate",
    "RevokedCertificate",
    "GeneralName",
];

/// The variant code of an error word.
pub(crate) fn code(err: u64) -> u64 {
    err & ERROR_CODE_MASK
}

/// The variant's name as webpki's `Debug` spells it (without the payloads
/// of the `...Context` variants).
pub(crate) fn name(err: u64) -> String {
    let base = ERROR_NAMES
        .get(code(err) as usize)
        .copied()
        .unwrap_or("Unknown");
    if code(err) == E_TRAILING_DATA {
        let payload = (err >> ERROR_PAYLOAD_SHIFT) as usize;
        let detail = payload
            .checked_sub(1)
            .and_then(|i| TRAILING_NAMES.get(i))
            .copied()
            .unwrap_or("Unknown");
        return format!("{base}({detail})");
    }
    base.to_string()
}

/// Why a path was refused.
pub(crate) enum Failure {
    /// The trust anchor does not parse.
    Anchor(u64),
    /// The end-entity certificate does not parse.
    Leaf(u64),
    /// A list does not parse.
    Crl(u64),
    /// Revocation was asked for and no list was given.
    MissingCrl,
    /// No given list is issued by the root.
    MissingRootCrl,
    /// No path to the anchor.
    Path(u64),
}

/// Appends `bytes` to `blob` and records their span in `meta[slot..slot + 2]`.
fn set_span(blob: &mut Vec<u8>, meta: &mut [u64], slot: usize, bytes: &[u8]) {
    meta[slot] = blob.len() as u64;
    blob.extend_from_slice(bytes);
    meta[slot + 1] = blob.len() as u64;
}

/// Appends `bytes` to `blob` and their span to the end of `meta`.
fn push_span(blob: &mut Vec<u8>, meta: &mut Vec<u64>, bytes: &[u8]) {
    meta.push(blob.len() as u64);
    blob.extend_from_slice(bytes);
    meta.push(blob.len() as u64);
}

/// Validates the path from `leaf` through `intermediates` to `root` at
/// `now_secs`, with revocation by `crls` under `scope`. On success returns
/// the byte range of the leaf's `SubjectPublicKeyInfo` in `leaf`.
pub(crate) fn verify_path(
    leaf: &[u8],
    intermediates: &[Vec<u8>],
    root: &[u8],
    now_secs: u64,
    crls: &[&[u8]],
    scope: u64,
) -> Result<(usize, usize), Failure> {
    let mut blob = Vec::with_capacity(
        leaf.len()
            + root.len()
            + intermediates.iter().map(Vec::len).sum::<usize>()
            + crls.iter().map(|c| c.len()).sum::<usize>(),
    );
    let mut meta = vec![0u64; META_HEADER_WORDS];
    meta[META_NOW] = now_secs;
    meta[META_SCOPE] = scope;
    meta[META_INTERMEDIATES] = intermediates.len() as u64;
    meta[META_CRLS] = crls.len() as u64;
    set_span(&mut blob, &mut meta, META_LEAF, leaf);
    set_span(&mut blob, &mut meta, META_ROOT, root);
    for der in intermediates {
        push_span(&mut blob, &mut meta, der);
    }
    for der in crls {
        push_span(&mut blob, &mut meta, der);
    }
    let words = vesper::pki_work_words(intermediates.len() as u64, crls.len() as u64);
    let mut work = vec![0u64; words as usize];
    let mut out = [0u64; OUT_WORDS];
    match vesper::pki_verify_path(&blob, &meta, &mut work, &mut out) {
        KIND_OK => Ok((
            out[OUT_LEAF_SPKI_START] as usize,
            out[OUT_LEAF_SPKI_END] as usize,
        )),
        KIND_ANCHOR => Err(Failure::Anchor(out[OUT_ERR])),
        KIND_LEAF => Err(Failure::Leaf(out[OUT_ERR])),
        KIND_CRL => Err(Failure::Crl(out[OUT_ERR])),
        KIND_MISSING_CRL => Err(Failure::MissingCrl),
        KIND_MISSING_ROOT_CRL => Err(Failure::MissingRootCrl),
        KIND_PATH => Err(Failure::Path(out[OUT_ERR])),
        _ => Err(Failure::Path(0)),
    }
}

/// Parses `der` as a trust anchor; the error word when it does not.
pub(crate) fn check_anchor(der: &[u8]) -> Result<(), u64> {
    let mut work = vec![0u64; vesper::pki_work_words(0, 0) as usize];
    match vesper::pki_anchor_check(der, &mut work) {
        0 => Ok(()),
        err => Err(err),
    }
}

/// The range of the `SubjectPublicKeyInfo` TLV of the end-entity
/// certificate `der`.
pub(crate) fn leaf_spki(der: &[u8]) -> Result<(usize, usize), u64> {
    let mut work = vec![0u64; vesper::pki_work_words(0, 0) as usize];
    let mut out = [0u64; 2];
    match vesper::pki_leaf_spki(der, &mut work, &mut out) {
        0 => Ok((out[0] as usize, out[1] as usize)),
        err => Err(err),
    }
}

/// `SIG_*` results of `pki_sig_verify`.
const SIG_OK: u64 = 0;
const SIG_UNSUPPORTED: u64 = 1;

/// How a raw signature check ended.
pub(crate) enum SigCheck {
    Valid,
    Unsupported,
    Bad,
}

/// Checks `sig` over `msg` under `key` (public key bits) with the path
/// algorithm named by the AlgorithmIdentifier contents `sig_alg` and
/// `key_alg`.
pub(crate) fn sig_verify(
    sig_alg: &[u8],
    key_alg: &[u8],
    key: &[u8],
    msg: &[u8],
    sig: &[u8],
) -> SigCheck {
    let mut blob = Vec::new();
    let mut spans = [0u64; 10];
    for (i, part) in [sig_alg, key_alg, key, msg, sig].into_iter().enumerate() {
        spans[2 * i] = blob.len() as u64;
        blob.extend_from_slice(part);
        spans[2 * i + 1] = blob.len() as u64;
    }
    let [sa_s, sa_e, ka_s, ka_e, k_s, k_e, m_s, m_e, g_s, g_e] = spans;
    match vesper::pki_sig_verify(&blob, sa_s, sa_e, ka_s, ka_e, k_s, k_e, m_s, m_e, g_s, g_e) {
        SIG_OK => SigCheck::Valid,
        SIG_UNSUPPORTED => SigCheck::Unsupported,
        _ => SigCheck::Bad,
    }
}
