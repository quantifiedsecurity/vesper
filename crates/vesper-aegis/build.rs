//! Link the Vesper port in vesper/ and set cfg(vesper_port); see "Crates
//! the compiler links" in docs/maintenance/porting-a-crate.md. The seed
//! package (seed/) has no build script, so it builds the Rust code.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("aegis", "vesper").binding("port/binding.rs");
    #[cfg(feature = "vesper-port-divergent")]
    let port = {
        // One module at a time (`VESPER_AEGIS_DIVERGE=snp`), or all.
        println!("cargo:rerun-if-env-changed=VESPER_AEGIS_DIVERGE");
        let only = std::env::var("VESPER_AEGIS_DIVERGE").ok();
        DIVERGENT
            .iter()
            .filter(|(module, _, _)| only.as_deref().is_none_or(|m| m == *module))
            .fold(port, |port, (_, from, to)| port.edit(from, to))
    };
    port.build();
}

/// The divergence check: one wrong line per ported module (mirrored in
/// BUILD.bazel). Each must make the tests port/check.sh names fail.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT: &[(&str, &str, &str)] = &[
    // reader.rs: reserved fields are never checked (they read as zero).
    (
        "reader",
        "all_zero(in b[start..end])",
        "all_zero(in b[start..start])",
    ),
    // cca::decode_value: one level less nesting than ciborium allows.
    (
        "cbor",
        "const MAX_DEPTH: u64 = 256;",
        "const MAX_DEPTH: u64 = 255;",
    ),
    // cca.rs: TBB RoTPK index 5 is refused.
    (
        "cca",
        "const ROTPK_MAX_INDEX: u64 = 5;",
        "const ROTPK_MAX_INDEX: u64 = 4;",
    ),
    // snp.rs: report version 7 is accepted.
    (
        "snp",
        "const SNP_REPORT_MAX_VERSION: u64 = 6;",
        "const SNP_REPORT_MAX_VERSION: u64 = 7;",
    ),
    // tdx.rs: a TD 1.5 "ex" body is one byte shorter (the vendor's v5
    // type-4 sample no longer parses).
    (
        "tdx",
        "const TDX_BODY_TD15_EX_LEN: u64 = 885;",
        "const TDX_BODY_TD15_EX_LEN: u64 = 884;",
    ),
    // sgx.rs: the PCK chain must be certification data type 6, not 5.
    (
        "sgx",
        "if cert_type != CERT_DATA_PCK_CHAIN_PEM {",
        "if cert_type != 6 {",
    ),
    // claims.rs: the CCA architecture tag is refused on the wire.
    (
        "wire",
        "if tag < ARCH_TDX || tag > ARCH_CCA {",
        "if tag < ARCH_TDX || tag > ARCH_SNP {",
    ),
    // policy.rs: a TCB SVN equal to the floor is stale.
    ("policy", "if tcb_svn < floor {", "if tcb_svn <= floor {"),
    // time.rs: a timestamp without a fraction must end in "Y".
    (
        "time",
        "        byte(in s, 19) == UPPER_Z\n",
        "        byte(in s, 19) == 89\n",
    ),
    // cose: tagged COSE_Sign1 expects tag 19 instead of 18.
    (
        "cose",
        "const COSE_SIGN1_TAG: u64 = 18;",
        "const COSE_SIGN1_TAG: u64 = 19;",
    ),
    // corim: CoRIM expects tag 502 instead of 501.
    (
        "corim",
        "const CORIM_TAG: u64 = 501;",
        "const CORIM_TAG: u64 = 502;",
    ),
    // corim_cca: CCA platform implementation ID must be 31 bytes instead of 32.
    (
        "corim_cca",
        "const CCA_IMPLEMENTATION_ID_LEN: u64 = 32;",
        "const CCA_IMPLEMENTATION_ID_LEN: u64 = 31;",
    ),
    // gpa: first_gap always reports a gap at `s`.
    (
        "gpa",
        "if idx >= count || iv_start(in iv, idx) > s {",
        "if true {",
    ),
    // gate: a frame holding only the header is refused as too short.
    (
        "gate_len",
        "if len < FRAME_HEADER_LEN {",
        "if len <= FRAME_HEADER_LEN {",
    ),
    // gate: a request replaying the last sequence number is admitted.
    (
        "gate_replay",
        "if has_last != 0 && seq <= last {",
        "if has_last != 0 && seq < last {",
    ),
    // host: clock validator ignores max_step jumps.
    (
        "host",
        "if wrapping_sub(reported, prev) > max_step {",
        "if false {",
    ),
    // aperture_grant: aperture check weakened.
    (
        "aperture_grant",
        "if cell != SLOT_FREE {\n                return GRANT_BAD_SLOT;",
        "if false {\n                return GRANT_BAD_SLOT;",
    ),
    // aperture_len: aperture check weakened.
    (
        "aperture_len",
        "if reported > limit {",
        "if reported >= limit {",
    ),
    // aperture_region: aperture check weakened.
    (
        "aperture_region",
        "if used > cap || len > free {",
        "if used > cap || len >= free {",
    ),
    // aperture_flush: aperture check weakened.
    (
        "aperture_flush",
        "if total < head_len || total > cap {",
        "if total < head_len || total >= cap {",
    ),
    // aperture_issuer: aperture check weakened.
    (
        "aperture_issuer",
        "if issuer == ledger_issuer {",
        "if true {",
    ),
    // tcb_fmspc: TCB precondition weakened.
    (
        "tcb_fmspc",
        "if !bytes_equal(in pck_fmspc, in info_fmspc) {",
        "if false {",
    ),
    // tcb_pce: TCB precondition weakened.
    (
        "tcb_pce",
        "if !bytes_equal(in pck_pce_id, in info_pce_id) {",
        "if false {",
    ),
    // tcb_identities: TCB precondition weakened.
    (
        "tcb_identities",
        "major > 0 && identity_count > 0",
        "identity_count > 0",
    ),
    // tcb_module_id: TCB precondition weakened.
    (
        "tcb_module_id",
        "hi == (major >> NIBBLE_BITS) && lo == (major & LOW_NIBBLE_MASK)",
        "hi == (major >> NIBBLE_BITS)",
    ),
    // tcb_major: TCB precondition weakened.
    (
        "tcb_major",
        "use_identities || level_major == tee_major",
        "true",
    ),
    // sigs: ECDSA verdicts are inverted.
    (
        "sigs",
        "if ecdsa_verify(alg, in pk, in msg, in sig) {",
        "if !ecdsa_verify(alg, in pk, in msg, in sig) {",
    ),
    // pki_revoked: a revoked serial is reported for every other certificate.
    (
        "pki_revoked",
        "    if hit {\n        return E_CERT_REVOKED;",
        "    if !hit {\n        return E_CERT_REVOKED;",
    ),
    // pki_expiry: a CRL is expired exactly while it is current.
    (
        "pki_expiry",
        "if now >= crl_next_update(in w, kb) {",
        "if now < crl_next_update(in w, kb) {",
    ),
    // pki_time: every X.509 time is a year late.
    (
        "pki_time",
        "const DAYS_BEFORE_UNIX_EPOCH_AD: u64 = 719_162;",
        "const DAYS_BEFORE_UNIX_EPOCH_AD: u64 = 718_797;",
    ),
    // pki_ca: an end entity may be a CA.
    ("pki_ca", "if !is_issuer && is_ca {", "if false {"),
    // pki_names: a name outside every permitted subtree is accepted.
    (
        "pki_nc_permit",
        "if has_mismatch && !has_match {",
        "if has_mismatch && has_match {",
    ),
    // pki_names: an IP constraint's address bits are never compared.
    (
        "pki_nc_ip",
        "if (name_byte & mask_byte) != (addr_byte & mask_byte) {",
        "if false {",
    ),
];
